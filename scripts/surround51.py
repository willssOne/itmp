#!/usr/bin/env python3
"""AI-powered stereo -> surround encoder for ITMP ("AI Surround").

Uses Meta's 6-stem Hybrid Transformer Demucs (`htdemucs_6s`) on the GPU (NVIDIA CUDA or AMD ROCm,
which PyTorch both exposes as the "cuda" device) with a CPU fallback
to separate any song into vocals, drums, bass, guitar, piano, and other, then performs
dynamic per-stem spatial localization (Mid/Side diffuseness, real-time stereo panning,
zero-phase Linkwitz-Riley LFE crossover, Haas depth cues) and renders the speaker layout
given with --layout (pactl channel names, default 5.1 order FL FR FC LFE RL RR):

- 5.1 -> 6 discrete channels encoded as Dolby Digital AC-3 640 kbps 48 kHz (`.ac3` output).
- any other layout -> 24-bit 48 kHz FLAC (`.flac` output) with the channels in --layout order.

Progress lines (`{"progress": 0.0-1.0, "stage": "..."}`) go to stdout with --progress; the
final result is the last JSON line without a "progress" key.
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
from typing import Dict, List, Optional, Sequence, Tuple

import numpy as np
from scipy.ndimage import uniform_filter1d
from scipy.signal import butter, oaconvolve, resample_poly, sosfiltfilt


TARGET_SR = 48000
LFE_CROSSOVER_HZ = 90.0
REAR_LPF_HZ = 14500.0
AC3_BITRATE = "640k"
FLAC_LABEL = "flac 24-bit"
TOP_HPF_HZ = 2000.0
DECOR_TAPS = 480  # ~10 ms all-pass kernels, used to decorrelate ambience between speakers
FIVE_ONE_LAYOUT = ["front-left", "front-right", "front-center", "lfe", "rear-left", "rear-right"]
# Short names for the result JSON (5.1 keys are unchanged).
SHORT_NAMES = {
    "front-left": "FL",
    "front-right": "FR",
    "front-center": "FC",
    "lfe": "LFE",
    "rear-left": "RL",
    "rear-right": "RR",
    "rear-center": "RC",
    "side-left": "SL",
    "side-right": "SR",
    "top-front-left": "TFL",
    "top-front-right": "TFR",
    "top-rear-left": "TRL",
    "top-rear-right": "TRR",
    "top-center": "TC",
    "top-front-center": "TFC",
    "top-rear-center": "TRC",
}
KNOWN_POSITIONS = set(SHORT_NAMES)

# Progress reporting: `base`/`span` place this job inside a batch.
_PROGRESS = {"on": False, "base": 0.0, "span": 1.0}
# Callback the patched Demucs progress iterator reports to while separating stems.
_DEMUCS_CB: Dict[str, object] = {"fn": None, "installed": False}


def report(stage: str, frac: float) -> None:
    """Prints a progress line for the app; `frac` is 0-1 within the current job."""
    if not _PROGRESS["on"]:
        return
    overall = _PROGRESS["base"] + _PROGRESS["span"] * min(max(frac, 0.0), 1.0)
    print(json.dumps({"progress": round(overall, 4), "stage": stage}), flush=True)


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


def encode_flac(channels: np.ndarray, out_path: Path, sr: int = TARGET_SR) -> None:
    """Encodes (N, samples) float32 PCM to 24-bit FLAC; channel i is written as file channel i.

    No channel layout is passed, so FFmpeg neither remaps nor mixes: the order is exactly the
    --layout order. (A FLAC file has no speaker mask, so other tools use FLAC's default names.)
    """
    n_ch = channels.shape[0]
    out_path.parent.mkdir(parents=True, exist_ok=True)
    tmp_path = out_path.with_name(f".{out_path.name}.{os.getpid()}.tmp.flac")

    interleaved = np.ascontiguousarray(channels.T, dtype=np.float32)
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
        str(n_ch),
        "-i",
        "pipe:0",
        "-c:a",
        "flac",
        "-sample_fmt",
        "s32",
        "-ar",
        str(sr),
        "-f",
        "flac",
        str(tmp_path),
    ]
    proc = subprocess.run(cmd, input=interleaved.tobytes(), stderr=subprocess.PIPE)
    if proc.returncode != 0 or not tmp_path.is_file() or tmp_path.stat().st_size == 0:
        tmp_path.unlink(missing_ok=True)
        err = proc.stderr.decode("utf-8", errors="replace").strip()
        raise RuntimeError(f"ffmpeg FLAC encode failed: {err or proc.returncode}")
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


_ALLPASS: Dict[int, np.ndarray] = {}


def decorrelate(sig: np.ndarray, seed: int) -> np.ndarray:
    """Re-times a channel with a fixed random-phase all-pass kernel (same spectrum, new phase),
    so ambience sent to several speakers doesn't sum into one comb-filtered image."""
    if seed not in _ALLPASS:
        rng = np.random.default_rng(seed)
        phase = rng.uniform(-np.pi, np.pi, DECOR_TAPS // 2 + 1)
        phase[0] = 0.0
        _ALLPASS[seed] = np.fft.irfft(np.exp(1j * phase), n=DECOR_TAPS).astype(np.float64)
    return oaconvolve(sig, _ALLPASS[seed], mode="full")[: sig.shape[-1]].astype(np.float32, copy=False)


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


def _install_demucs_progress() -> None:
    """Routes Demucs' per-segment loop through `_DEMUCS_CB` (no-op if Demucs differs)."""
    if _DEMUCS_CB["installed"]:
        return
    _DEMUCS_CB["installed"] = True
    try:
        import demucs.apply as dapply
    except Exception:
        return
    holder = getattr(dapply, "tqdm", None)
    if holder is None:
        return
    real = holder.tqdm if hasattr(holder, "tqdm") else holder

    def wrapped(iterable=None, *args, **kwargs):
        cb = _DEMUCS_CB["fn"]
        if iterable is None:
            return real(*args, **kwargs)
        if cb is None or not hasattr(iterable, "__len__"):
            return real(iterable, *args, **kwargs)
        return _progress_iter(iterable, cb)

    if hasattr(holder, "tqdm"):
        holder.tqdm = wrapped
    else:
        dapply.tqdm = wrapped


def _progress_iter(items, cb):
    total = len(items)
    for i, item in enumerate(items):
        cb(i / total)
        yield item
    cb(1.0)


_GPU = {"failed": False}


def _torch_device(torch) -> str:
    """"cuda" for NVIDIA and AMD (ROCm builds of PyTorch use the same device name), else "cpu"."""
    if _GPU["failed"]:
        return "cpu"
    return "cuda" if torch.cuda.is_available() else "cpu"


def _device_label(torch, device: str) -> str:
    """Device name for the result JSON: "rocm" on AMD, "cuda" on NVIDIA, "cpu"."""
    if device == "cuda" and getattr(torch.version, "hip", None):
        return "rocm"
    return device


def separate_stems_ai(
    stereo_48k: np.ndarray,
    model_cache: dict,
    model_name: str = "htdemucs_6s",
    on_progress=None,
) -> Tuple[Dict[str, np.ndarray], str]:
    """Runs Meta HTDemucs neural source separation on GPU (CUDA/ROCm) or CPU.

    `on_progress(frac)` is called as Demucs works through the song (0-1)."""
    import torch
    from demucs.apply import apply_model
    from demucs.pretrained import get_model

    device = _torch_device(torch)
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

    _install_demucs_progress()
    _DEMUCS_CB["fn"] = on_progress
    try:
        try:
            with torch.no_grad():
                wav_t = torch.from_numpy(work).unsqueeze(0).to(device)  # (1, 2, T)
                est = apply_model(
                    model,
                    wav_t,
                    shifts=1,
                    split=True,
                    overlap=0.25,
                    progress=on_progress is not None,
                    device=device,
                )[0]  # (S, 2, T)
        except RuntimeError as e:
            # A GPU PyTorch has no kernels for (e.g. an unsupported Radeon), a driver
            # problem or out of VRAM: finish this and later songs on the CPU instead.
            if device == "cpu":
                raise
            print(f"GPU separation failed, using the CPU: {e}", file=sys.stderr, flush=True)
            _GPU["failed"] = True
            model_cache.pop(key, None)
            torch.cuda.empty_cache()
            return separate_stems_ai(stereo_48k, model_cache, model_name, on_progress)
    finally:
        _DEMUCS_CB["fn"] = None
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

    return stems, _device_label(torch, device)


def _mix_bed(orig_48k: np.ndarray, stems: Dict[str, np.ndarray], sr: int = TARGET_SR) -> np.ndarray:
    """The 5.1 bed before loudness matching: [FL, FR, FC, LFE, RL, RR], shape (6, samples)."""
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

    return np.stack([fl, fr, fc, lfe, rl, rr], axis=0)


def _finalize(out: np.ndarray, names: Sequence[str], orig_48k: np.ndarray) -> np.ndarray:
    """Loudness-matches the render to the stereo original and applies the output limiter.

    Total power of the non-LFE channels is matched to the original (the LFE is excluded, as
    before), so toggling surround keeps the level. Then a soft knee keeps every channel under
    -1 dBFS so nothing clips in the encoder."""
    orig_energy = float(np.mean(orig_48k * orig_48k))
    out_energy = float(sum(np.mean(out[i] * out[i]) for i, nm in enumerate(names) if nm != "lfe") / 2.0)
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


def mix_stems_to_51(orig_48k: np.ndarray, stems: Dict[str, np.ndarray], sr: int = TARGET_SR) -> np.ndarray:
    """Places each AI-separated stem in 3D 5.1 space [FL, FR, FC, LFE, BL, BR]."""
    return _finalize(_mix_bed(orig_48k, stems, sr), FIVE_ONE_LAYOUT, orig_48k)


def render_layout(
    orig_48k: np.ndarray,
    stems: Dict[str, np.ndarray],
    names: Sequence[str],
    sr: int = TARGET_SR,
) -> np.ndarray:
    """Renders the stems to the speakers in `names` (pactl names), shape (len(names), samples).

    5.1 is exactly `mix_stems_to_51`. Other layouts are built from the same 5.1 bed:
    - fronts, centre and LFE as in 5.1; with no centre speaker the centre folds into L/R at -3 dB;
    - rears carry the surround ambience; with neither rears nor sides (2.1) it folds into the
      fronts at -6 dB;
    - rear centre = mono of the rears;
    - sides = a blend of front-wide content and decorrelated rear ambience;
    - top pairs = high-passed (2 kHz) decorrelated ambience with a little of the 'other' stem;
      top centre = mono of the top pair.
    """
    names = list(names)
    unknown = [nm for nm in names if nm not in KNOWN_POSITIONS]
    if unknown:
        raise ValueError(f"unsupported speaker position(s): {', '.join(unknown)}")
    if names == FIVE_ONE_LAYOUT:
        return mix_stems_to_51(orig_48k, stems, sr)

    fl, fr, fc, lfe, rl, rr = _mix_bed(orig_48k, stems, sr)
    n = orig_48k.shape[-1]
    oth = stems.get("other", np.zeros((2, n), dtype=np.float32))
    has = set(names)
    has_centre = "front-center" in has
    has_rear = bool(has & {"rear-left", "rear-right", "rear-center"})
    has_side = bool(has & {"side-left", "side-right"})
    centre_fold = 0.0 if has_centre else 0.7071
    rear_fold = 0.0 if (has_rear or has_side) else 0.5

    cache: Dict[str, np.ndarray] = {}
    rear_ref = float(np.sqrt(np.mean((0.5 * (rl + rr)) ** 2))) + 1e-9

    def get(key: str) -> np.ndarray:
        if key not in cache:
            cache[key] = build(key)
        return cache[key]

    def top(amb: np.ndarray, other: np.ndarray, seed: int, gain: float) -> np.ndarray:
        x = highpass_zero_phase(decorrelate(0.75 * amb + 0.25 * other, seed), TOP_HPF_HZ, sr)
        # Height sits about 6 dB under the rears whatever the material's high-frequency content.
        level = float(np.sqrt(np.mean(x * x))) + 1e-9
        return gain * min(max(0.5 * rear_ref / level, 0.25), 8.0) * x

    def build(key: str) -> np.ndarray:
        if key == "front-left":
            return fl + centre_fold * fc + rear_fold * rl
        if key == "front-right":
            return fr + centre_fold * fc + rear_fold * rr
        if key == "front-center":
            return fc
        if key == "lfe":
            return lfe
        if key == "rear-left":
            return rl
        if key == "rear-right":
            return rr
        if key == "rear-center":
            return 0.5 * (rl + rr)
        if key == "side-left":
            return 0.35 * fl + 0.6 * decorrelate(rl, 21)
        if key == "side-right":
            return 0.35 * fr + 0.6 * decorrelate(rr, 22)
        if key == "top-front-left":
            return top(rl, oth[0], 31, 1.0)
        if key == "top-front-right":
            return top(rr, oth[1], 32, 1.0)
        if key == "top-rear-left":
            return top(rl, oth[0], 33, 0.8)
        if key == "top-rear-right":
            return top(rr, oth[1], 34, 0.8)
        # top-center, top-front-center, top-rear-center: mono of the top pair
        return 0.5 * (get("top-front-left") + get("top-front-right"))

    out = np.stack([get(nm) for nm in names], axis=0).astype(np.float32, copy=False)
    return _finalize(out, names, orig_48k)


def channel_rms_db(ch: np.ndarray) -> float:
    rms = float(np.sqrt(np.mean(ch * ch) + 1e-12))
    return round(20.0 * math.log10(rms), 1)


def process_one(
    audio_path: Path,
    out_path: Path,
    model_cache: dict,
    names: Optional[Sequence[str]] = None,
) -> dict:
    names = list(names) if names else list(FIVE_ONE_LAYOUT)
    t0 = time.perf_counter()
    report("Decoding", 0.0)
    orig = decode_stereo_f32(audio_path, sr=TARGET_SR)
    report("Separating stems", 0.02)
    on_progress = (lambda f: report("Separating stems", 0.02 + 0.73 * f)) if _PROGRESS["on"] else None
    stems, device = separate_stems_ai(orig, model_cache, on_progress=on_progress)
    report("Mixing", 0.76)
    mix = render_layout(orig, stems, names, sr=TARGET_SR)
    report("Encoding", 0.9)
    if out_path.suffix == ".ac3":
        if names != FIVE_ONE_LAYOUT:
            raise ValueError("AC-3 output is 5.1 only; use a .flac output for other layouts")
        encode_ac3_51(mix, out_path, sr=TARGET_SR)
        bitrate = AC3_BITRATE
    else:
        encode_flac(mix, out_path, sr=TARGET_SR)
        bitrate = FLAC_LABEL
    report("Encoding", 1.0)
    elapsed = round(time.perf_counter() - t0, 2)
    rms_db = {SHORT_NAMES.get(nm, nm): channel_rms_db(mix[i]) for i, nm in enumerate(names)}
    return {
        "input": str(audio_path),
        "output": str(out_path),
        "device": device,
        "bitrate": bitrate,
        "sample_rate": TARGET_SR,
        "channels": len(names),
        "elapsed_sec": elapsed,
        "channel_rms_db": rms_db,
    }


def parse_layout(text: str) -> List[str]:
    names = [t.strip() for t in text.split(",") if t.strip()]
    unknown = [nm for nm in names if nm not in KNOWN_POSITIONS]
    if not names or unknown:
        raise ValueError(f"unknown speaker position(s): {', '.join(unknown) or text!r}")
    return names


def main() -> int:
    parser = argparse.ArgumentParser(description="ITMP AI Surround encoder (5.1 AC-3 or FLAC per layout)")
    parser.add_argument("audio", nargs="?", help="Input stereo audio file")
    parser.add_argument("output", nargs="?", help="Output .ac3 (5.1) or .flac file")
    parser.add_argument("--batch", help="JSON manifest of [{audio, out, name}] jobs")
    parser.add_argument("--warmup", action="store_true", help="Pre-download the HTDemucs 6-stem AI model")
    parser.add_argument(
        "--layout",
        default=",".join(FIVE_ONE_LAYOUT),
        help="Output channels in file order, as pactl channel names (default: 5.1)",
    )
    parser.add_argument("--progress", action="store_true", help="Print progress JSON lines on stdout")
    args = parser.parse_args()

    try:
        names = parse_layout(args.layout)
    except ValueError as e:
        parser.error(str(e))
    _PROGRESS["on"] = bool(args.progress)
    model_cache: dict = {}

    if args.warmup:
        import torch
        from demucs.pretrained import get_model

        device = _torch_device(torch)
        get_model("htdemucs_6s")
        print(json.dumps({"status": "ready", "model": "htdemucs_6s", "device": _device_label(torch, device)}))
        return 0

    if args.batch:
        jobs = json.loads(Path(args.batch).read_text(encoding="utf-8"))
        total = len(jobs)
        kind = "AI 5.1 AC-3" if names == FIVE_ONE_LAYOUT else "AI Surround"
        for idx, job in enumerate(jobs, 1):
            src = Path(job["audio"])
            dst = Path(job["out"])
            label = job.get("name", src.name)
            _PROGRESS.update(base=(idx - 1) / total, span=1.0 / total)
            print(f"[{idx}/{total}] {kind}: {label} ...", flush=True)
            info = process_one(src, dst, model_cache, names)
            rms = info["channel_rms_db"]
            print(
                f"  -> {dst.name} ({info['device']}, {info['elapsed_sec']}s, "
                f"FL {rms.get('FL', '-')} / FC {rms.get('FC', '-')} / "
                f"LFE {rms.get('LFE', '-')} / RL {rms.get('RL', '-')} dB)",
                flush=True,
            )
        return 0

    if not args.audio or not args.output:
        parser.error("Provide <audio> <output>, --batch <manifest.json>, or --warmup")

    info = process_one(Path(args.audio), Path(args.output), model_cache, names)
    print(json.dumps(info))
    return 0


if __name__ == "__main__":
    sys.exit(main())
