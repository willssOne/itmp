#!/usr/bin/env python3
"""High-precision GPU-accelerated forced aligner for itmp.

usage:
  align.py <audio> <lyrics.lrc> <out.json> [model]
  align.py --batch <manifest.json> [model]

Features:
- Automatic NVIDIA CUDA (float16) acceleration with seamless CPU (int8) fallback.
- Vocal-band isolation + two-pass alignment (Pass 1: main vocals; Pass 2: batched
  per-chunk adlibs against a Side-boosted stereo mix — zero per-line re-encoding!).
- 10ms acoustic consonant-onset refinement for crisp, zero-lag word highlights.
- Batch mode loads the Whisper model ONCE and decodes upcoming tracks in parallel
  via ffmpeg while the GPU aligns the current track.
"""
import concurrent.futures
import difflib
import glob
import json
import os
import re
import statistics
import subprocess
import sys
import time

SR = 16000
CHUNK = 29.0
PAD = 0.6
STAMP = re.compile(r"\[(\d+):(\d+(?:\.\d+)?)\]")

_DLL_HANDLES = []


def register_cuda_dlls():
    """Makes pip-installed nvidia-cublas-cu12 / nvidia-cudnn-cu12 DLLs visible to CTranslate2."""
    venv_root = os.path.dirname(os.path.dirname(sys.executable))
    patterns = [
        os.path.join(venv_root, "Lib", "site-packages", "nvidia", "*", "bin"),
        os.path.join(venv_root, "lib", "python*", "site-packages", "nvidia", "*", "lib"),
    ]
    dirs = []
    for pat in patterns:
        dirs.extend(d for d in glob.glob(pat) if os.path.isdir(d))
    if not dirs:
        return
    os.environ["PATH"] = os.pathsep.join(dirs) + os.pathsep + os.environ.get("PATH", "")
    if hasattr(os, "add_dll_directory"):
        for d in dirs:
            try:
                _DLL_HANDLES.append(os.add_dll_directory(d))
            except OSError:
                pass


def load_model(name):
    """Loads WhisperModel on CUDA float16 when available, otherwise CPU int8."""
    register_cuda_dlls()
    import ctranslate2
    import numpy as np
    from faster_whisper import WhisperModel
    from faster_whisper.audio import pad_or_trim
    from faster_whisper.tokenizer import Tokenizer

    force_cpu = os.environ.get("ITMP_ALIGN_DEVICE", "").lower() == "cpu"
    if not force_cpu and ctranslate2.get_cuda_device_count() > 0:
        for compute in ("float16", "int8_float16", "float32"):
            try:
                model = WhisperModel(name, device="cuda", compute_type=compute)
                # Verify cuBLAS + cuDNN actually work with a tiny 0.1s forward pass
                probe = model.feature_extractor(np.zeros(1600, dtype=np.float32))
                model.encode(pad_or_trim(probe))
                tok = Tokenizer(model.hf_tokenizer, model.model.is_multilingual, task="transcribe", language="en")
                return model, tok, f"cuda/{compute}"
            except Exception:
                continue

    threads = max(2, (os.cpu_count() or 4) // 2)
    model = WhisperModel(name, device="cpu", compute_type="int8", cpu_threads=threads)
    tok = Tokenizer(model.hf_tokenizer, model.model.is_multilingual, task="transcribe", language="en")
    return model, tok, "cpu/int8"


def read_lrc(path):
    events = []
    with open(path, encoding="utf-8", errors="replace") as fh:
        for raw in fh:
            rest = raw.strip()
            times = []
            while True:
                m = STAMP.match(rest)
                if not m:
                    break
                times.append(int(m[1]) * 60 + float(m[2]))
                rest = rest[m.end():].lstrip()
            text = re.sub(r"<\d+:\d+(?:\.\d+)?>", "", rest).strip()
            events.extend((t, text) for t in times)
    events.sort(key=lambda e: e[0])
    lines = []
    for i, (t, text) in enumerate(events):
        if text:
            end = events[i + 1][0] if i + 1 < len(events) else t + 6.0
            lines.append({"t": t, "end": end, "text": text})
    return lines


def decode(path):
    """Decodes vocal-focused Mid mix, Side-boosted adlib mix, and 10ms onset curves."""
    import numpy as np

    raw = subprocess.run(
        [
            "ffmpeg", "-v", "error", "-nostdin", "-i", path,
            "-ac", "2", "-ar", str(SR),
            "-af", "highpass=f=110,lowpass=f=7600",
            "-f", "f32le", "-",
        ],
        check=True, stdout=subprocess.PIPE,
    ).stdout
    stereo = np.frombuffer(raw, dtype=np.float32).reshape(-1, 2)
    mono = (0.5 * (stereo[:, 0] + stereo[:, 1])).astype(np.float32)
    side = (0.5 * (stereo[:, 0] - stereo[:, 1])).astype(np.float32)

    rms = float(np.sqrt(np.mean(mono * mono)) + 1e-6)
    gain = min(4.0, 0.14 / rms)
    lead_audio = np.clip(mono * gain, -1.0, 1.0).astype(np.float32)
    adlib_audio = np.clip((0.45 * mono + 1.20 * side) * gain, -1.0, 1.0).astype(np.float32)

    hop = 160

    def onset_curve(sig):
        n_frames = len(sig) // hop
        if n_frames < 4:
            return np.zeros(1, dtype=np.float32)
        trimmed = sig[: n_frames * hop].reshape(n_frames, hop)
        diff = np.diff(trimmed, axis=1)
        env = np.sqrt(np.mean(trimmed * trimmed, axis=1)) + 0.55 * np.sqrt(np.mean(diff * diff, axis=1))
        kernel = np.array([0.2, 0.6, 0.2], dtype=np.float32)
        smooth = np.convolve(env, kernel, mode="same")
        ons = np.maximum(0.0, np.diff(smooth, prepend=smooth[0]))
        return ons.astype(np.float32)

    return lead_audio, adlib_audio, onset_curve(lead_audio), onset_curve(adlib_audio)


def snap_word_onset(t_sec, onset, lo_sec, hi_sec):
    """Refines a Whisper word start onto the actual consonant onset within [-45ms, +140ms].
    Prefers trimming forward silence over pulling backward so words never light up early!"""
    hop_sec = 0.01
    i_lo = max(0, int(max(lo_sec, t_sec - 0.045) / hop_sec))
    i_hi = min(len(onset) - 1, int(min(hi_sec, t_sec + 0.14) / hop_sec))
    if i_hi <= i_lo + 1:
        return t_sec
    window = onset[i_lo: i_hi + 1]
    peak_rel = int(window.argmax())
    peak_val = float(window[peak_rel])
    mean_val = float(window.mean()) + 1e-6
    if peak_val > mean_val * 1.65 and peak_val > 0.004:
        snapped = (i_lo + peak_rel) * hop_sec
        return max(lo_sec, min(hi_sec, snapped))
    return t_sec


def norm(word):
    return "".join(c for c in word.lower() if c.isalnum())


def chunks(lines, offset, duration):
    group = []
    for line in lines:
        if group:
            start = group[0]["t"] + offset - PAD
            end = min(line["end"], line["t"] + 8.0) + offset + PAD
            if end - start > CHUNK:
                yield group
                group = []
        group.append(line)
    if group:
        yield group


def split_line_tokens(text):
    """Returns list of (word_str, is_adlib) matching Rust split_main_and_adlibs."""
    raw = text.split()
    tokens = []
    in_paren = False
    has_main = False
    for w in raw:
        starts_p = w.startswith("(")
        ends_p = w.endswith((")", "),", ").", ")?", ")!"))
        if starts_p and not in_paren:
            in_paren = not ends_p
            tokens.append((w, True))
        elif in_paren:
            if ends_p:
                in_paren = False
            tokens.append((w, True))
        else:
            has_main = True
            tokens.append((w, False))
    if not has_main:
        return [(w, False) for w in raw]
    return tokens


def align_words_on_encoded(model, tokenizer, encoded, num_frames, start_sec, words):
    """Runs Whisper forced alignment against an already-encoded chunk tensor (fast!)."""
    if not words:
        return []
    tokens = tokenizer.encode(" " + " ".join(words))[:440]
    if not tokens:
        return [None] * len(words)
    pieces = model.find_alignment(tokenizer, [tokens], encoded, num_frames)[0]

    spans = []
    pos = 0
    for p in pieces:
        n = len(norm(p["word"]))
        if n:
            spans.append((pos, pos + n, float(p["start"]), float(p["end"]), float(p["probability"])))
        pos += n
    pos = 0
    timed = []
    for w in words:
        n = len(norm(w))
        hit = [s for s in spans if s[0] < pos + n and s[1] > pos] if n else []
        if hit:
            timed.append((start_sec + hit[0][2], start_sec + hit[-1][3], sum(h[4] for h in hit) / len(hit)))
        else:
            timed.append(None)
        pos += n
    return timed


def align_pass(model, tokenizer, audio, adlib_audio, lines, offset):
    from faster_whisper.audio import pad_or_trim

    duration = len(audio) / SR
    results = {}
    for group in chunks(lines, offset, duration):
        start = max(0.0, group[0]["t"] + offset - PAD)
        last = group[-1]
        end = min(duration, min(last["end"], last["t"] + 8.0) + offset + PAD, start + CHUNK)
        if end - start < 0.5:
            continue
        i0, i1 = int(start * SR), int(end * SR)
        clip = audio[i0:i1]
        features = model.feature_extractor(clip)
        num_frames = min(features.shape[-1], model.feature_extractor.nb_max_frames)
        encoded = model.encode(pad_or_trim(features))

        # Pass 1: align ONLY main vocal words across the entire 29s chunk in ONE encoder call.
        tokenized = [split_line_tokens(line["text"]) for line in group]
        main_words = [w for toks in tokenized for (w, is_ad) in toks if not is_ad]
        main_timed = align_words_on_encoded(model, tokenizer, encoded, num_frames, start, main_words)

        # Pass 2: batch ALL adlib words in this 29s chunk into ONE single side-boosted encoder call!
        adlib_words = [w.strip("()") for toks in tokenized for (w, is_ad) in toks if is_ad]
        adlib_timed = []
        if adlib_words:
            a_clip = adlib_audio[i0:i1]
            a_feat = model.feature_extractor(a_clip)
            a_frames = min(a_feat.shape[-1], model.feature_extractor.nb_max_frames)
            a_enc = model.encode(pad_or_trim(a_feat))
            adlib_timed = align_words_on_encoded(model, tokenizer, a_enc, a_frames, start, adlib_words)

        mi, ai = 0, 0
        for line, toks in zip(group, tokenized):
            line_slots = []
            for _, is_ad in toks:
                if is_ad:
                    line_slots.append(adlib_timed[ai] if ai < len(adlib_timed) else None)
                    ai += 1
                else:
                    line_slots.append(main_timed[mi] if mi < len(main_timed) else None)
                    mi += 1
            results[line["t"]] = (toks, line_slots)
    return results


def spread(words, limit):
    """Evens out runs of words the model stacked onto the same instant."""
    i = 0
    while i < len(words):
        j = i
        while j + 1 < len(words) and words[j + 1][0] - words[j][0] < 0.06:
            j += 1
        if j - i >= 2:
            start = words[i][0]
            stop = words[j + 1][0] if j + 1 < len(words) else limit
            stop = min(max(stop, words[j][1]), start + 0.28 * (j - i + 1))
            step = (stop - start) / (j - i + 1)
            if step > 0.02:
                for k in range(i, j + 1):
                    words[k] = [round(start + step * (k - i), 3), round(start + step * (k - i + 1), 3)]
        i = j + 1


def judge(lines, results, offset, lead_onset, adlib_onset):
    """Returns {line_time: [[start, end], ...]} refined to consonant onsets."""
    good, probs = {}, []
    previous = 0.0
    for line in lines:
        entry = results.get(line["t"])
        if not entry:
            continue
        toks, timed = entry
        main_known = [t for (_, is_ad), t in zip(toks, timed) if not is_ad and t]
        if not main_known:
            continue
        prob = sum(k[2] for k in main_known) / len(main_known)
        probs.append(prob)
        first, last = main_known[0][0], main_known[-1][1]
        expected = line["t"] + offset
        if prob < 0.06 or abs(first - expected) > 2.2 or last > line["end"] + offset + 1.8:
            continue
        if last - first < 0.035 * len(main_known) or first < previous - 0.35:
            continue

        main_words, m_cursor = [], max(0.0, first - 0.12)
        line_hi = min(line["end"] + offset + 0.4, last + 0.4)
        for (_, is_ad), t in zip(toks, timed):
            if not is_ad:
                raw_s, raw_e = (t[0], t[1]) if t else (m_cursor, m_cursor + 0.12)
                s = snap_word_onset(raw_s, lead_onset, m_cursor, max(m_cursor, line_hi - 0.06))
                s = max(s, m_cursor)
                e = max(raw_e, s + 0.06)
                main_words.append([round(s, 3), round(e, 3)])
                m_cursor = s + 0.025
        spread(main_words, min(line["end"] + offset, main_words[-1][1] + 0.9))

        adlib_words = []
        a_lo_bound = max(0.0, first - 0.20)
        a_hi_bound = line["end"] + offset + 0.40
        a_cursor = a_lo_bound
        for (_, is_ad), t in zip(toks, timed):
            if is_ad:
                # Only trust Whisper's adlib timestamp if it lands inside this line's window
                if t and a_lo_bound <= t[0] <= a_hi_bound:
                    raw_s, raw_e = t[0], t[1]
                else:
                    fallback_s = max(a_cursor, main_words[-1][0])
                    raw_s, raw_e = fallback_s, fallback_s + 0.25
                s = snap_word_onset(raw_s, adlib_onset, a_cursor, max(a_cursor, a_hi_bound))
                s = max(s, a_cursor)
                e = max(raw_e, s + 0.06)
                adlib_words.append([round(s, 3), round(e, 3)])
                a_cursor = s + 0.025

        mi, ai = 0, 0
        merged = []
        for _, is_ad in toks:
            if is_ad:
                merged.append(adlib_words[ai])
                ai += 1
            else:
                merged.append(main_words[mi])
                mi += 1
        previous = main_words[-1][0]
        good[line["t"]] = merged
    score = (len(good) / len(lines)) * (statistics.mean(probs) if probs else 0.0)
    return good, score


def estimate_offset(model, audio, lines):
    """Finds a whole-song shift (different intro/master) from a free transcription."""
    segments, _ = model.transcribe(
        audio, language="en", beam_size=1, word_timestamps=True,
        condition_on_previous_text=False, vad_filter=False,
    )
    heard = [(norm(w.word), w.start) for s in segments for w in (s.words or []) if norm(w.word)]
    wanted = []
    for line in lines:
        for i, w in enumerate(line["text"].split()):
            if norm(w):
                wanted.append((norm(w), line["t"] if i == 0 else None))
    matcher = difflib.SequenceMatcher(None, [w for w, _ in wanted], [w for w, _ in heard], autojunk=False)
    deltas = []
    for a, b, size in matcher.get_matching_blocks():
        if size >= 3 and wanted[a][1] is not None:
            deltas.append(heard[b][1] - wanted[a][1])
    if len(deltas) < 3:
        return None
    mid = statistics.median(deltas)
    close = [d for d in deltas if abs(d - mid) < 0.8]
    return statistics.median(close) if len(close) >= max(3, len(deltas) // 2) else None


def align_one(model, tokenizer, decoded_data, lines, out_path):
    audio, adlib_audio, lead_onset, adlib_onset = decoded_data
    offset = 0.0
    good, score = judge(
        lines, align_pass(model, tokenizer, audio, adlib_audio, lines, offset),
        offset, lead_onset, adlib_onset,
    )
    if len(good) < 0.85 * len(lines):
        shift = estimate_offset(model, audio, lines)
        if shift is not None and abs(shift) >= 0.15:
            other, other_score = judge(
                lines, align_pass(model, tokenizer, audio, adlib_audio, lines, shift),
                shift, lead_onset, adlib_onset,
            )
            if other_score > score:
                good, offset = other, shift

    if len(good) >= 6:
        drifts = [words[0][0] - t for t, words in good.items() if words]
        med_drift = statistics.median(drifts)
        if abs(med_drift - offset) >= 0.25 and abs(med_drift) <= 2.5:
            refined, ref_score = judge(
                lines, align_pass(model, tokenizer, audio, adlib_audio, lines, med_drift),
                med_drift, lead_onset, adlib_onset,
            )
            if ref_score > score * 1.03:
                good, offset = refined, med_drift

    trusted = len(good) >= max(3, int(0.32 * len(lines)))
    payload = {
        "version": 2,
        "offset": round(offset, 3) if trusted else 0.0,
        "matched": len(good) if trusted else 0,
        "total": len(lines),
        "lines": [{"t": t, "words": w} for t, w in sorted(good.items())] if trusted else [],
    }
    tmp = out_path + ".tmp"
    with open(tmp, "w", encoding="utf-8") as fh:
        json.dump(payload, fh)
    os.replace(tmp, out_path)
    return payload


def run_batch(manifest_path, model_name):
    with open(manifest_path, encoding="utf-8") as fh:
        jobs = json.load(fh)
    if not jobs:
        return
    t_load = time.perf_counter()
    model, tokenizer, device_label = load_model(model_name)
    print(f"Loaded Whisper '{model_name}' on {device_label} in {time.perf_counter() - t_load:.1f}s ({len(jobs)} tracks)", flush=True)

    # Prefetch ffmpeg decodes in parallel so the GPU never sits idle waiting on audio I/O!
    def prep(job):
        lines = read_lrc(job["lrc"])
        if not lines:
            return None, None
        return lines, decode(job["audio"])

    total = len(jobs)
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        futures = [pool.submit(prep, j) for j in jobs]
        for idx, (job, fut) in enumerate(zip(jobs, futures), 1):
            name = job.get("name") or os.path.basename(job["audio"])
            t0 = time.perf_counter()
            try:
                lines, decoded = fut.result()
                if not lines:
                    print(f"[{idx}/{total}] {name}: no timed lyrics", flush=True)
                    continue
                payload = align_one(model, tokenizer, decoded, lines, job["out"])
                dt = time.perf_counter() - t0
                print(
                    f"[{idx}/{total}] {name}: {payload['matched']}/{payload['total']} lines "
                    f"(offset {payload['offset']:+.2f}s, {dt:.1f}s on {device_label})",
                    flush=True,
                )
            except Exception as exc:
                print(f"[{idx}/{total}] {name}: error: {exc}", flush=True)


def main():
    if len(sys.argv) >= 3 and sys.argv[1] == "--batch":
        model_name = sys.argv[3] if len(sys.argv) >= 4 else "small.en"
        run_batch(sys.argv[2], model_name)
        return

    if len(sys.argv) < 4:
        sys.exit(__doc__)
    audio_path, lrc_path, out_path = sys.argv[1:4]
    name = sys.argv[4] if len(sys.argv) > 4 else "small.en"
    lines = read_lrc(lrc_path)
    if not lines:
        sys.exit("no timed lyrics")

    model, tokenizer, device_label = load_model(name)
    decoded = decode(audio_path)
    payload = align_one(model, tokenizer, decoded, lines, out_path)
    print(f"aligned {payload['matched']}/{payload['total']} lines, offset {payload['offset']:+.2f}s ({device_label})")


if __name__ == "__main__":
    main()
