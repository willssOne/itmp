#!/usr/bin/env python3
"""AI-powered stereo -> Dolby Digital 5.1 (AC-3) spatial surround encoder for ITMP.

Uses Meta's 6-stem Hybrid Transformer Demucs (`htdemucs_6s`) on CUDA (or CPU fallback)
to separate any song into vocals, drums, bass, guitar, piano, and other, then performs
dynamic per-stem spatial localization (Mid/Side diffuseness, real-time stereo panning,
zero-phase Linkwitz-Riley LFE crossover, Haas depth cues) and encodes 6 discrete channels
(FL, FR, FC, LFE, BL, BR) at 48 kHz / 640 kbps Dolby Digital AC-3.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import subprocess
import sys
import time
from pathlib import Path
from typing import Dict, Tuple

import numpy as np
from scipy.ndimage import uniform_filter1d
from scipy.signal import butter, resample_poly, sosfiltfilt


TARGET_SR = 48000
LFE_CROSSOVER_HZ = 90.0
REAR_LPF_HZ = 14500.0
AC3_BITRATE = "640k"


def decode_stereo_f32(audio_path: Path, sr: int = TARGET_SR) -> np.ndarray:
    """Decodes any audio file to float32 stereo array of shape (2, samples)."""
    cmd = [
        "ffmpeg",
        "-v",
        "error",
        "-i",
        str(audio_path),
        "-vn",
        "-ac",
        "2",
        "-ar",
        str(sr),
        "-f",
        "f32le",
        "pipe:1",
    ]
    proc = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    if proc.returncode != 0 or not proc.stdout:
        err = proc.stderr.decode("utf-8", errors="replace").strip()
        raise RuntimeError(f"ffmpeg decode failed: {err or proc.returncode}")
    pcm = np.frombuffer(proc.stdout, dtype=np.float32)
    frames = len(pcm) // 2
    if frames == 0:
        raise RuntimeError("decoded audio is empty")
    return pcm[: frames * 2].reshape(frames, 2).T.copy()


def encode_ac3_51(channels_6: np.ndarray, out_path: Path, sr: int = TARGET_SR) -> None:
    """Encodes (6, samples) float32 PCM [FL, FR, FC, LFE, BL, BR] to 640k 5.1 AC-3."""
    if channels_6.shape[0] != 6:
        raise ValueError(f"expected 6 channels, got {channels_6.shape}")
    out_path.parent.mkdir(parents=True, exist_ok=True)
    tmp_path = out_path.with_name(f".{out_path.name}.{os.getpid()}.tmp.ac3")

    interleaved = np.ascontiguousarray(channels_6.T, dtype=np.float32)
    cmd = [
        "ffmpeg",
        "-v",
        "error",
        "-y",
        "-f",
        "f32le",
        "-ar",
        str(sr),
        "-ac",
        "6",
        "-channel_layout",
        "5.1",
        "-i",
        "pipe:0",
        "-c:a",
        "ac3",
        "-b:a",
        AC3_BITRATE,
        "-ar",
        str(sr),
        "-dialnorm",
        "-31",
        "-f",
        "ac3",
        str(tmp_path),
    ]
    proc = subprocess.run(cmd, input=interleaved.tobytes(), stderr=subprocess.PIPE)
    if proc.returncode != 0 or not tmp_path.is_file() or tmp_path.stat().st_size == 0:
        tmp_path.unlink(missing_ok=True)
        err = proc.stderr.decode("utf-8", errors="replace").strip()
        raise RuntimeError(f"ffmpeg AC-3 encode failed: {err or proc.returncode}")
    os.replace(tmp_path, out_path)


def lr4_split(audio: np.ndarray, cutoff_hz: float, sr: int) -> Tuple[np.ndarray, np.ndarray]:
    """Zero-phase 4th-order Linkwitz-Riley low/high split (flat magnitude sum)."""
    nyq = 0.5 * sr
    norm = min(max(cutoff_hz / nyq, 1e-4), 0.99)
    sos_lp = butter(2, norm, btype="lowpass", output="sos")
    sos_hp = butter(2, norm, btype="highpass", output="sos")
    low = sosfiltfilt(sos_lp, audio, axis=-1).astype(np.float32, copy=False)
    high = sosfiltfilt(sos_hp, audio, axis=-1).astype(np.float32, copy=False)
    return low, high


def lowpass_zero_phase(audio: np.ndarray, cutoff_hz: float, sr: int) -> np.ndarray:
    nyq = 0.5 * sr
    norm = min(max(cutoff_hz / nyq, 1e-4), 0.99)
    sos = butter(2, norm, btype="lowpass", output="sos")
    return sosfiltfilt(sos, audio, axis=-1).astype(np.float32, copy=False)


def highpass_zero_phase(audio: np.ndarray, cutoff_hz: float, sr: int) -> np.ndarray:
    nyq = 0.5 * sr
    norm = min(max(cutoff_hz / nyq, 1e-4), 0.99)
    sos = butter(2, norm, btype="highpass", output="sos")
    return sosfiltfilt(sos, audio, axis=-1).astype(np.float32, copy=False)


def delay_signal(sig: np.ndarray, delay_ms: float, sr: int) -> np.ndarray:
    """Applies a subtle Haas-zone micro-delay in milliseconds."""
    shift = int(round(delay_ms * sr / 1000.0))
    if shift <= 0 or shift >= sig.shape[-1]:
        return sig
    out = np.zeros_like(sig)
    out[..., shift:] = sig[..., :-shift]
    return out


def mid_side(stereo: np.ndarray) -> Tuple[np.ndarray, np.ndarray]:
    mid = 0.5 * (stereo[0] + stereo[1])
    side = 0.5 * (stereo[0] - stereo[1])
    return mid, side


def spatial_envelopes(stereo: np.ndarray, sr: int, win_ms: float = 80.0) -> Tuple[np.ndarray, np.ndarray]:
    """Computes smooth time-varying stereo diffuseness [0,1] and L/R pan [-1,1]."""
    win = max(64, int(round(win_ms * sr / 1000.0)))
    mid, side = mid_side(stereo)
    m_rms = np.sqrt(np.maximum(uniform_filter1d(mid * mid, size=win, mode="nearest"), 0.0))
    s_rms = np.sqrt(np.maximum(uniform_filter1d(side * side, size=win, mode="nearest"), 0.0))
    l_rms = np.sqrt(np.maximum(uniform_filter1d(stereo[0] * stereo[0], size=win, mode="nearest"), 0.0))
    r_rms = np.sqrt(np.maximum(uniform_filter1d(stereo[1] * stereo[1], size=win, mode="nearest"), 0.0))

    eps = 1e-6
    diffuseness = np.clip(s_rms / (m_rms + s_rms + eps), 0.0, 1.0).astype(np.float32)
    pan = np.clip((r_rms - l_rms) / (r_rms + l_rms + eps), -1.0, 1.0).astype(np.float32)
    return diffuseness, pan


def separate_stems_ai(
    stereo_48k: np.ndarray,
    model_cache: dict,
    model_name: str = "htdemucs_6s",
) -> Tuple[Dict[str, np.ndarray], str]:
    """Runs Meta HTDemucs neural source separation on GPU (CUDA) or CPU."""
    import torch
    from demucs.apply import apply_model
    from demucs.pretrained import get_model

    device = "cuda" if torch.cuda.is_available() else "cpu"
    key = (model_name, device)
    if key not in model_cache:
        model = get_model(model_name)
        model.eval()
        model.to(device)
        model_cache[key] = model
    model = model_cache[key]
    model_sr = int(getattr(model, "samplerate", 44100))

    # Polyphase rational resample 48000 -> 44100 (147 / 160) for Demucs
    if model_sr != TARGET_SR:
        g = math.gcd(model_sr, TARGET_SR)
        up, down = model_sr // g, TARGET_SR // g
        work = resample_poly(stereo_48k, up, down, axis=-1).astype(np.float32, copy=False)
    else:
        work = stereo_48k

    wav_t = torch.from_numpy(work).unsqueeze(0).to(device)  # (1, 2, T)
    with torch.no_grad():
        est = apply_model(
            model,
            wav_t,
            shifts=1,
            split=True,
            overlap=0.25,
            progress=False,
            device=device,
        )[0]  # (S, 2, T)
    est_np = est.detach().cpu().numpy().astype(np.float32, copy=False)
    del wav_t, est
    if device == "cuda":
        torch.cuda.empty_cache()

    n_target = stereo_48k.shape[-1]
    stems: Dict[str, np.ndarray] = {}
    for idx, name in enumerate(model.sources):
        stem = est_np[idx]
        if model_sr != TARGET_SR:
            g = math.gcd(TARGET_SR, model_sr)
            up, down = TARGET_SR // g, model_sr // g
            stem = resample_poly(stem, up, down, axis=-1).astype(np.float32, copy=False)
        if stem.shape[-1] > n_target:
            stem = stem[:, :n_target]
        elif stem.shape[-1] < n_target:
            pad = np.zeros((2, n_target - stem.shape[-1]), dtype=np.float32)
            stem = np.concatenate([stem, pad], axis=-1)
        stems[name] = stem

    return stems, device


def mix_stems_to_51(orig_48k: np.ndarray, stems: Dict[str, np.ndarray], sr: int = TARGET_SR) -> np.ndarray:
    """Places each AI-separated stem in 3D 5.1 space [FL, FR, FC, LFE, BL, BR]."""
    n = orig_48k.shape[-1]
    fl = np.zeros(n, dtype=np.float32)
    fr = np.zeros(n, dtype=np.float32)
    fc = np.zeros(n, dtype=np.float32)
    lfe = np.zeros(n, dtype=np.float32)
    rl = np.zeros(n, dtype=np.float32)
    rr = np.zeros(n, dtype=np.float32)

    zero_stem = np.zeros((2, n), dtype=np.float32)
    vocals = stems.get("vocals", zero_stem)
    drums = stems.get("drums", zero_stem)
    bass = stems.get("bass", zero_stem)
    guitar = stems.get("guitar", zero_stem)
    piano = stems.get("piano", zero_stem)
    other = stems.get("other", zero_stem)

    # Preserve any tiny residual energy not captured by the 6 stems so micro-detail stays intact.
    stem_sum = vocals + drums + bass + guitar + piano + other
    residual = orig_48k - stem_sum

    # 1. VOCALS -> Lead center-anchored in FC; backing harmonies, doubles & vocal reverb bloom to FL/FR + RL/RR.
    v_clean = highpass_zero_phase(vocals, 75.0, sr)
    v_mid, v_side = mid_side(v_clean)
    v_diff, _ = spatial_envelopes(v_clean, sr, win_ms=70.0)
    # Center voice anchored solidly upfront with natural front-stage blend.
    fc += 0.96 * v_mid
    fl += 0.25 * v_mid + 0.72 * v_side
    fr += 0.25 * v_mid - 0.72 * v_side
    # Wide vocal harmonies, ad-libs, and reverb tails wrap smoothly into the rear surrounds.
    v_rear_gain = 0.62 + 0.42 * v_diff
    rl += delay_signal(v_rear_gain * v_side, 14.0, sr)
    rr += delay_signal(-v_rear_gain * v_side, 15.0, sr)

    # 2. BASS -> Dedicated sub-90 Hz LFE (.1, calibrated for Dolby Digital +10 dB LFE gain) + upper bass in FL/FR.
    b_low, b_high = lr4_split(bass, LFE_CROSSOVER_HZ, sr)
    b_low_mono = 0.5 * (b_low[0] + b_low[1])
    lfe += 0.42 * b_low_mono
    fl += 0.35 * b_low[0] + 0.88 * b_high[0]
    fr += 0.35 * b_low[1] + 0.88 * b_high[1]
    b_mid, b_side = mid_side(b_high)
    fc += 0.16 * b_mid
    rl += delay_signal(0.24 * b_side, 12.0, sr)
    rr += delay_signal(-0.24 * b_side, 13.0, sr)

    # 3. DRUMS -> Tight kick sub in LFE, crisp kit punch upfront (FL/FR + subtle snare center), stereo overheads in RL/RR.
    d_low, d_high = lr4_split(drums, LFE_CROSSOVER_HZ, sr)
    d_low_mono = 0.5 * (d_low[0] + d_low[1])
    lfe += 0.36 * d_low_mono
    fl += 0.52 * d_low[0] + 0.92 * d_high[0]
    fr += 0.52 * d_low[1] + 0.92 * d_high[1]
    d_mid, d_side = mid_side(d_high)
    fc += 0.22 * d_mid
    d_overhead = highpass_zero_phase(np.stack([d_side, -d_side], axis=0), 260.0, sr)
    rl += delay_signal(0.50 * d_overhead[0], 15.0, sr)
    rr += delay_signal(0.50 * d_overhead[1], 16.0, sr)

    # 4. GUITAR -> Dynamic stereo localization: direct picking upfront, wide stereo/panned guitars wrap into RL/RR.
    g_clean = highpass_zero_phase(guitar, 85.0, sr)
    g_diff, g_pan = spatial_envelopes(g_clean, sr, win_ms=90.0)
    g_rear_w = 0.44 + 0.52 * g_diff + 0.22 * np.abs(g_pan)
    g_front_w = np.clip(0.92 - 0.24 * g_diff, 0.62, 0.92)
    fl += g_front_w * g_clean[0]
    fr += g_front_w * g_clean[1]
    g_mid, _ = mid_side(g_clean)
    fc += 0.14 * (1.0 - g_diff) * g_mid
    rl += delay_signal(g_rear_w * g_clean[0], 12.0, sr)
    rr += delay_signal(g_rear_w * g_clean[1], 13.0, sr)

    # 5. PIANO / KEYS -> Rich front width + lush side-to-rear harmonic envelopment.
    p_clean = highpass_zero_phase(piano, 75.0, sr)
    p_diff, _ = spatial_envelopes(p_clean, sr, win_ms=100.0)
    p_rear_w = 0.46 + 0.50 * p_diff
    fl += 0.84 * p_clean[0]
    fr += 0.84 * p_clean[1]
    p_mid, _ = mid_side(p_clean)
    fc += 0.15 * (1.0 - p_diff) * p_mid
    rl += delay_signal(p_rear_w * p_clean[0], 13.5, sr)
    rr += delay_signal(p_rear_w * p_clean[1], 14.5, sr)

    # 6. OTHER (Synths, Pads, Strings, Atmosphere, FX) -> Primary 360-degree surround immersion!
    o_low, o_high = lr4_split(other, LFE_CROSSOVER_HZ, sr)
    lfe += 0.12 * (0.5 * (o_low[0] + o_low[1]))
    o_diff, o_pan = spatial_envelopes(o_high, sr, win_ms=90.0)
    # Wide ambient pads/FX expand strongly into RL/RR while preserving exact L/R panning trajectories.
    o_rear_w = 0.66 + 0.54 * o_diff + 0.20 * np.abs(o_pan)
    o_front_w = np.clip(0.84 - 0.30 * o_diff, 0.48, 0.84)
    fl += 0.40 * o_low[0] + o_front_w * o_high[0]
    fr += 0.40 * o_low[1] + o_front_w * o_high[1]
    o_mid, _ = mid_side(o_high)
    fc += 0.14 * (1.0 - o_diff) * o_mid
    rl += delay_signal(o_rear_w * o_high[0], 11.5, sr)
    rr += delay_signal(o_rear_w * o_high[1], 12.5, sr)

    # Fold residual cleanly so nothing from the original master disappears.
    fl += 0.70 * residual[0]
    fr += 0.70 * residual[1]
    r_mid, r_side = mid_side(residual)
    fc += 0.20 * r_mid
    rl += delay_signal(0.35 * r_side, 12.0, sr)
    rr += delay_signal(-0.35 * r_side, 13.0, sr)

    # Gentle acoustic air shaping on surrounds & strict 120 Hz cap on LFE per Dolby Digital spec.
    rl = lowpass_zero_phase(highpass_zero_phase(rl, 70.0, sr), REAR_LPF_HZ, sr)
    rr = lowpass_zero_phase(highpass_zero_phase(rr, 70.0, sr), REAR_LPF_HZ, sr)
    lfe = lowpass_zero_phase(lfe, 115.0, sr)

    out = np.stack([fl, fr, fc, lfe, rl, rr], axis=0)

    # Loudness-match total acoustic power to the original stereo track so toggling 5.1 stays level-matched.
    orig_energy = float(np.mean(orig_48k * orig_48k))
    # Weight the 5 full-range channels (exclude LFE from broadband loudness matching).
    out_energy = float(np.mean(out[:3] * out[:3]) * 3.0 + np.mean(out[4:] * out[4:]) * 2.0) / 2.0
    if orig_energy > 1e-10 and out_energy > 1e-10:
        gain = math.sqrt(orig_energy / out_energy)
        gain = min(max(gain, 0.5), 1.4)
        out *= gain

    # Smooth true-peak soft-knee limiter at -1.0 dBFS ceiling so AC-3 never clips.
    ceiling = 0.89125  # -1.0 dBFS
    peak = float(np.max(np.abs(out)))
    if peak > ceiling:
        # Soft-clip only peaks above 0.78 using tanh knee while preserving dynamics below.
        knee = 0.78
        headroom = ceiling - knee
        mag = np.abs(out)
        over = mag > knee
        if np.any(over):
            excess = (mag[over] - knee) / max(headroom, 1e-6)
            limited = knee + headroom * np.tanh(excess)
            out[over] = np.sign(out[over]) * limited
        # Safety hard cap
        final_peak = float(np.max(np.abs(out)))
        if final_peak > ceiling:
            out *= ceiling / final_peak

    return out.astype(np.float32, copy=False)


def channel_rms_db(ch: np.ndarray) -> float:
    rms = float(np.sqrt(np.mean(ch * ch) + 1e-12))
    return round(20.0 * math.log10(rms), 1)


def process_one(audio_path: Path, out_path: Path, model_cache: dict) -> dict:
    t0 = time.perf_counter()
    orig = decode_stereo_f32(audio_path, sr=TARGET_SR)
    stems, device = separate_stems_ai(orig, model_cache)
    mix_51 = mix_stems_to_51(orig, stems, sr=TARGET_SR)
    encode_ac3_51(mix_51, out_path, sr=TARGET_SR)
    elapsed = round(time.perf_counter() - t0, 2)
    names = ["FL", "FR", "FC", "LFE", "RL", "RR"]
    rms_db = {name: channel_rms_db(mix_51[i]) for i, name in enumerate(names)}
    return {
        "input": str(audio_path),
        "output": str(out_path),
        "device": device,
        "bitrate": AC3_BITRATE,
        "sample_rate": TARGET_SR,
        "elapsed_sec": elapsed,
        "channel_rms_db": rms_db,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="ITMP AI Spatial 5.1 AC-3 Encoder")
    parser.add_argument("audio", nargs="?", help="Input stereo audio file")
    parser.add_argument("output", nargs="?", help="Output 5.1 .ac3 file")
    parser.add_argument("--batch", help="JSON manifest of [{audio, out, name}] jobs")
    parser.add_argument("--warmup", action="store_true", help="Pre-download the HTDemucs 6-stem AI model")
    args = parser.parse_args()

    model_cache: dict = {}

    if args.warmup:
        import torch
        from demucs.pretrained import get_model

        device = "cuda" if torch.cuda.is_available() else "cpu"
        get_model("htdemucs_6s")
        print(json.dumps({"status": "ready", "model": "htdemucs_6s", "device": device}))
        return 0

    if args.batch:
        jobs = json.loads(Path(args.batch).read_text(encoding="utf-8"))
        total = len(jobs)
        for idx, job in enumerate(jobs, 1):
            src = Path(job["audio"])
            dst = Path(job["out"])
            label = job.get("name", src.name)
            print(f"[{idx}/{total}] AI 5.1 AC-3: {label} ...", flush=True)
            info = process_one(src, dst, model_cache)
            print(
                f"  -> {dst.name} ({info['device']}, {info['elapsed_sec']}s, "
                f"FL {info['channel_rms_db']['FL']} / FC {info['channel_rms_db']['FC']} / "
                f"LFE {info['channel_rms_db']['LFE']} / RL {info['channel_rms_db']['RL']} dB)",
                flush=True,
            )
        return 0

    if not args.audio or not args.output:
        parser.error("Provide <audio> <output>, --batch <manifest.json>, or --warmup")

    info = process_one(Path(args.audio), Path(args.output), model_cache)
    print(json.dumps(info))
    return 0


if __name__ == "__main__":
    sys.exit(main())
