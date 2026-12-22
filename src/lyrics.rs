use std::{
    fs,
    io::{BufReader, Read},
    path::Path,
    process::Stdio,
};

#[derive(Debug, Clone)]
pub struct LrcWord {
    pub text: String,
    pub start: f64,
    pub end: f64,
    pub is_adlib: bool,
}

#[derive(Debug, Clone)]
pub struct LrcLine {
    pub time_sec: f64,
    pub text: String,
    pub words: Vec<LrcWord>,
    /// True when the word times were measured from the audio by Whisper forced alignment.
    pub aligned: bool,
    /// True when the word and adlib times were matched against the song's real audio envelope.
    pub audio_matched: bool,
}

/// Compact 15ms (~66.7 Hz) dual-channel acoustic vocal & adlib analyzer.
/// - `vox` / `onset`: Mid-isolated lead vocals (350–3200 Hz) + consonant onset flux.
/// - `adlib_vox` / `adlib_onset`: Stereo Side vocal band (450–4500 Hz) + vocal pocket bursts,
///   capturing panned, echoed, and call-and-response adlibs directly from the audio.
#[derive(Debug, Clone)]
pub struct AudioEnvelope {
    pub frame_sec: f64,
    pub vox: Vec<f32>,
    pub onset: Vec<f32>,
    pub adlib_vox: Vec<f32>,
    pub adlib_onset: Vec<f32>,
}

impl AudioEnvelope {
    pub fn extract(audio_path: &Path) -> Option<Self> {
        // Fast zero-subprocess in-process extraction on Linux (~200 KB RAM vs 50 MB ffmpeg!).
        #[cfg(target_os = "linux")]
        let native = crate::native_audio::extract_vocal_envelope_native(audio_path);
        #[cfg(not(target_os = "linux"))]
        let native: Option<(Vec<f32>, Vec<f32>, Vec<f32>)> = None;

        let (mid_rms, side_rms, hf_rms) = if let Some(triple) = native {
            triple
        } else {
            // Streaming ffmpeg fallback: reads 15ms (960-byte) chunks without buffering the whole track.
            let mut child = crate::proc::cmd("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-i",
                    audio_path.to_str()?,
                    "-ar",
                    "16000",
                    "-af",
                    "pan=stereo|c0=0.5*c0+0.5*c1|c1=0.5*c0-0.5*c1,highpass=f=350,lowpass=f=4200",
                    "-f",
                    "s16le",
                    "-",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .ok()?;

            let stdout = child.stdout.take()?;
            let mut reader = BufReader::with_capacity(16 * 1024, stdout);
            const SAMPLES_PER_FRAME: usize = 240;
            const BYTES_PER_FRAME: usize = SAMPLES_PER_FRAME * 4;
            let mut frame_buf = [0u8; BYTES_PER_FRAME];
            let mut mid_rms = Vec::with_capacity(16_000);
            let mut side_rms = Vec::with_capacity(16_000);
            let mut hf_rms = Vec::with_capacity(16_000);

            while reader.read_exact(&mut frame_buf).is_ok() {
                let mut m_sq = 0.0f64;
                let mut s_sq = 0.0f64;
                let mut diff_sq = 0.0f64;
                let mut prev_m = 0.0f64;
                for s in 0..SAMPLES_PER_FRAME {
                    let idx = s * 4;
                    let m =
                        i16::from_le_bytes([frame_buf[idx], frame_buf[idx + 1]]) as f64 / 32768.0;
                    let si = i16::from_le_bytes([frame_buf[idx + 2], frame_buf[idx + 3]]) as f64
                        / 32768.0;
                    m_sq += m * m;
                    s_sq += si * si;
                    let dm = m - prev_m;
                    diff_sq += dm * dm;
                    prev_m = m;
                }
                mid_rms.push((m_sq / SAMPLES_PER_FRAME as f64).sqrt() as f32);
                side_rms.push((s_sq / SAMPLES_PER_FRAME as f64).sqrt() as f32);
                hf_rms.push((diff_sq / SAMPLES_PER_FRAME as f64).sqrt() as f32);
            }
            let ok = child.wait().map(|s| s.success()).unwrap_or(false);
            if !ok || mid_rms.len() < 12 {
                return None;
            }
            (mid_rms, side_rms, hf_rms)
        };

        let frame_count = mid_rms.len();
        if frame_count < 12 {
            return None;
        }
        let total_mid: f64 = mid_rms.iter().map(|&v| v as f64).sum();
        let total_side: f64 = side_rms.iter().map(|&v| v as f64).sum();

        // If track is stereo, subtract side bleed from mid to isolate centered lead vocals,
        // and keep side vocal energy + excess vocal pockets for panned/reverbed adlibs.
        let use_mid_side = total_mid > 0.0 && (total_side / total_mid) > 0.12;
        let mut raw_vox = Vec::with_capacity(frame_count);
        let mut raw_adlib = Vec::with_capacity(frame_count);
        for i in 0..frame_count {
            let v = if use_mid_side {
                (mid_rms[i] - 0.95 * side_rms[i]).max(0.0) + 0.35 * hf_rms[i]
            } else {
                mid_rms[i] + 0.35 * hf_rms[i]
            };
            // Adlibs pop in the Side vocal channel (panned/widened/echoed) AND in high-consonant vocal bursts.
            let a = if use_mid_side {
                side_rms[i] + 0.45 * hf_rms[i] + 0.25 * (mid_rms[i] - side_rms[i]).max(0.0)
            } else {
                mid_rms[i] + 0.50 * hf_rms[i]
            };
            raw_vox.push(v);
            raw_adlib.push(a);
        }

        // Smooth over 5 frames (~75ms) to reject snare clicks while preserving syllable envelopes
        let smooth = |src: &[f32]| -> Vec<f32> {
            let n = src.len();
            let mut dst = Vec::with_capacity(n);
            for i in 0..n {
                let a = src[i.saturating_sub(2)];
                let b = src[i.saturating_sub(1)];
                let c = src[i];
                let d = src[(i + 1).min(n - 1)];
                let e = src[(i + 2).min(n - 1)];
                dst.push(0.10 * a + 0.20 * b + 0.40 * c + 0.20 * d + 0.10 * e);
            }
            dst
        };

        let vox = smooth(&raw_vox);
        let adlib_vox = smooth(&raw_adlib);

        let compute_onset = |src: &[f32]| -> Vec<f32> {
            let mut ons = Vec::with_capacity(src.len());
            ons.push(0.0);
            for i in 1..src.len() {
                ons.push((src[i] - src[i - 1]).max(0.0));
            }
            ons
        };

        let onset = compute_onset(&vox);
        let adlib_onset = compute_onset(&adlib_vox);

        Some(Self {
            frame_sec: 0.015,
            vox,
            onset,
            adlib_vox,
            adlib_onset,
        })
    }

    /// Estimates whole-song LRC timestamp shift (e.g. YouTube intro difference vs Spotify master)
    /// by cross-correlating LRC line starts against real vocal onset & activity rises.
    pub fn estimate_global_offset(&self, events: &[(f64, String)]) -> f64 {
        let starts: Vec<(f64, f64)> = events
            .iter()
            .enumerate()
            .filter(|(_, (_, text))| !text.is_empty())
            .map(|(i, (t, _))| {
                let prev_gap = if i > 0 { t - events[i - 1].0 } else { 2.0 };
                (*t, prev_gap)
            })
            .collect();
        if starts.len() < 4 || self.vox.len() < 100 {
            return 0.0;
        }

        let score_shift = |shift: f64| -> f64 {
            let mut total = 0.0f64;
            let mut count = 0usize;
            for &(t, prev_gap) in &starts {
                let at = t + shift;
                if at < 0.2 || at + 0.6 > self.vox.len() as f64 * self.frame_sec {
                    continue;
                }
                let i_at = self.time_to_idx(at);
                let i_after = self.time_to_idx(at + 0.45);
                let i_before = self.time_to_idx((at - 0.35).max(0.0));
                if i_after <= i_at {
                    continue;
                }
                let after_vox: f64 = self.vox[i_at..=i_after]
                    .iter()
                    .map(|&v| v as f64)
                    .sum::<f64>()
                    / (i_after - i_at + 1) as f64;
                let before_vox: f64 = if i_at > i_before {
                    self.vox[i_before..i_at]
                        .iter()
                        .map(|&v| v as f64)
                        .sum::<f64>()
                        / (i_at - i_before) as f64
                } else {
                    0.0
                };
                // Onset spike right around line start [at - 0.06, at + 0.18]
                let o0 = self.time_to_idx((at - 0.06).max(0.0));
                let o1 = self.time_to_idx(at + 0.18);
                let peak_ons = self.onset[o0..=o1]
                    .iter()
                    .copied()
                    .fold(0.0f32, f32::max) as f64;
                // Lines following a pause are the strongest anchors for global offset
                let weight = if prev_gap >= 2.2 { 1.8 } else { 1.0 };
                total += weight * (after_vox - 0.65 * before_vox + 2.2 * peak_ons);
                count += 1;
            }
            if count == 0 {
                0.0
            } else {
                total / count as f64
            }
        };

        let zero_score = score_shift(0.0);
        let mut best_shift = 0.0f64;
        let mut best_score = zero_score;
        // Scan -1.20s .. +1.20s in 30ms steps
        for step in -40i32..=40i32 {
            let s = step as f64 * 0.03;
            let sc = score_shift(s);
            if sc > best_score {
                best_score = sc;
                best_shift = s;
            }
        }
        // Only apply a non-zero global shift if it clearly improves alignment over 0.0
        if best_shift.abs() >= 0.09 && best_score > zero_score * 1.18 + 0.008 {
            best_shift
        } else {
            0.0
        }
    }

    /// Locates the strongest real acoustic vocal/adlib burst inside `[search_start, search_end]`.
    fn detect_adlib_window(
        &self,
        search_start: f64,
        search_end: f64,
        v_end: f64,
        nat_dur: f64,
        is_trailing: bool,
    ) -> Option<(f64, f64)> {
        let dur = nat_dur.clamp(0.24, 2.2);
        let i_lo = self.time_to_idx(search_start);
        let i_hi = self.time_to_idx(search_end);
        let win_frames = ((dur / self.frame_sec).round() as usize).max(8);
        if i_hi <= i_lo + win_frames + 2 {
            return None;
        }
        let (a_floor, a_peak) = slice_floor_peak(&self.adlib_vox[i_lo..=i_hi]);
        let a_range = (a_peak - a_floor).max(1e-4);
        let (v_floor, v_peak) = slice_floor_peak(&self.vox[i_lo..=i_hi]);
        let v_range = (v_peak - v_floor).max(1e-4);

        let v_end_idx = self.time_to_idx(v_end);
        let mut best_idx = i_lo;
        let mut best_score = -1.0f64;

        for start in i_lo..=(i_hi - win_frames) {
            let end = start + win_frames;
            // Measure Side/adlib vocal activity over the candidate window
            let mut a_sum = 0.0f64;
            let mut v_sum = 0.0f64;
            for k in start..end {
                a_sum += ((self.adlib_vox[k] - a_floor) / a_range).clamp(0.0, 1.0) as f64;
                v_sum += ((self.vox[k] - v_floor) / v_range).clamp(0.0, 1.0) as f64;
            }
            let a_mean = a_sum / win_frames as f64;
            let v_mean = v_sum / win_frames as f64;

            // Sharp attack right at the start of the adlib window [start-1 .. start+3]
            let o0 = start.saturating_sub(1);
            let o1 = (start + 3).min(i_hi);
            let attack = self.adlib_onset[o0..=o1]
                .iter()
                .copied()
                .fold(0.0f32, f32::max) as f64
                / a_range as f64;

            // If this is a trailing adlib after the main vocal ends, reward vocal pockets
            // right around/after v_end where call-and-response adlibs naturally hit.
            let pocket_bonus = if is_trailing && start + 4 >= v_end_idx {
                0.35 * v_mean
            } else {
                0.0
            };
            let score = 0.58 * a_mean + 0.22 * attack.min(1.5) + pocket_bonus + 0.15 * v_mean;
            if score > best_score {
                best_score = score;
                best_idx = start;
            }
        }

        if best_score < 0.16 {
            return None;
        }

        // Trim leading silence inside the winning window so highlight snaps onto the first syllable
        let thresh = a_floor + 0.22 * a_range;
        let mut snapped = best_idx;
        for k in best_idx..(best_idx + (win_frames / 3).max(1)).min(i_hi) {
            if self.adlib_vox[k] >= thresh {
                snapped = k.saturating_sub(1);
                break;
            }
        }
        let a_s = snapped as f64 * self.frame_sec;
        let a_e = (a_s + dur).min(search_end).max(a_s + 0.22);
        Some((a_s, a_e))
    }

    fn time_to_idx(&self, t: f64) -> usize {
        if self.vox.is_empty() {
            return 0;
        }
        ((t.max(0.0) / self.frame_sec).floor() as usize).min(self.vox.len() - 1)
    }

    fn local_floor_and_peak(&self, i0: usize, i1: usize) -> (f32, f32) {
        slice_floor_peak(&self.vox[i0..=i1])
    }

    /// Detects the true vocal start, main vocal end, and trailing adlib end inside `[t_start, t_end]`.
    /// Because Mid-Side subtraction drops pure instrumental beats to ~0, we can accurately snap
    /// late vocal entries (up to +1.15s) and strip trailing instrumental gaps without beat interference!
    fn detect_vocal_bounds(
        &self,
        t_start: f64,
        t_end: f64,
        nat_min: f64,
        nat_max: f64,
    ) -> (f64, f64, f64) {
        let i0 = self.time_to_idx(t_start);
        let i1 = self.time_to_idx((t_end - 0.03).max(t_start + 0.25));
        if i1 <= i0 + 5 {
            let ve = (t_start + nat_max).min(t_end - 0.04).max(t_start + 0.25);
            return (t_start, ve, ve);
        }

        let (floor, peak) = self.local_floor_and_peak(i0, i1);
        let range = (peak - floor).max(1e-4);
        let slice = &self.vox[i0..=i1];

        // 1. Lead-in trim: only advance if the voice is genuinely silent at t_start!
        //    Allows snapping up to +1.15s (capped at 42% of bar) when an LRC line precedes an instrumental drop.
        let lead_thresh = floor + 0.22 * range;
        let max_lead_sec = ((t_end - t_start) * 0.42).min(1.15);
        let max_lead_frames = ((max_lead_sec / self.frame_sec) as usize).min(slice.len() / 2);
        let mut lead_off = 0usize;
        if slice[0] < lead_thresh {
            for (k, &v) in slice.iter().take(max_lead_frames).enumerate() {
                if v >= lead_thresh {
                    lead_off = k.saturating_sub(2); // include 30ms consonant attack
                    break;
                }
            }
        }
        let v_start = t_start + (lead_off as f64) * self.frame_sec;

        // 2. Full vocal tail (captures trailing adlibs)
        let tail_thresh = floor + 0.16 * range;
        let mut last_active_full = slice.len() - 1;
        for k in (lead_off..slice.len()).rev() {
            if slice[k] >= tail_thresh {
                last_active_full = k;
                break;
            }
        }
        let vocal_tail_end = (t_start + (last_active_full as f64 + 1.0) * self.frame_sec)
            .min(t_end - 0.03)
            .max(v_start + 0.25);

        // 3. Main vocal end: natural vocal pace bounded by actual Mid-Side vocal drop-off
        let cap_end = (v_start + nat_max).min(vocal_tail_end);
        let cap_rel = ((cap_end - t_start) / self.frame_sec)
            .floor()
            .clamp(lead_off as f64, (slice.len() - 1) as f64) as usize;
        let main_thresh = floor + 0.20 * range;
        let mut last_main = cap_rel;
        for k in (lead_off..=cap_rel).rev() {
            if slice[k] >= main_thresh {
                last_main = k;
                break;
            }
        }
        let detected_main_end = t_start + (last_main as f64 + 1.0) * self.frame_sec;
        let min_end = (v_start + nat_min).min(t_end - 0.04);
        let v_end = detected_main_end
            .max(min_end)
            .min(cap_end.max(min_end))
            .min(t_end - 0.04);

        (v_start, v_end, vocal_tail_end.max(v_end))
    }

    fn build_cdf(&self, start_t: f64, end_t: f64) -> Option<(usize, Vec<f64>)> {
        let i0 = self.time_to_idx(start_t);
        let i1 = self.time_to_idx(end_t);
        if i1 <= i0 + 3 {
            return None;
        }
        let n = i1 - i0 + 1;
        let (floor, peak) = self.local_floor_and_peak(i0, i1);
        let range = (peak - floor).max(1e-4);

        let mut max_ons = 1e-4f32;
        for i in i0..=i1 {
            max_ons = max_ons.max(self.onset[i]);
        }

        let mut cdf = Vec::with_capacity(n + 1);
        cdf.push(0.0);
        let mut acc = 0.0f64;
        for i in i0..=i1 {
            let excess = ((self.vox[i] - floor) / range).clamp(0.0, 1.0) as f64;
            let no = (self.onset[i] / max_ons) as f64;
            let act = 0.12 + 0.64 * excess.powf(1.25) + 0.24 * no;
            acc += act;
            cdf.push(acc);
        }
        if acc <= 1e-6 {
            return None;
        }
        for v in &mut cdf {
            *v /= acc;
        }
        Some((i0, cdf))
    }

    fn warp_time(
        &self,
        start_t: f64,
        end_t: f64,
        cdf_opt: Option<&(usize, Vec<f64>)>,
        u: f64,
    ) -> f64 {
        let u = u.clamp(0.0, 1.0);
        let lin = start_t + u * (end_t - start_t);
        let Some((i0, cdf)) = cdf_opt else {
            return lin;
        };
        let n = cdf.len().saturating_sub(1);
        if n == 0 {
            return lin;
        }
        let pos = match cdf.binary_search_by(|v| v.total_cmp(&u)) {
            Ok(idx) => idx as f64,
            Err(idx) => {
                if idx == 0 {
                    0.0
                } else if idx >= cdf.len() {
                    n as f64
                } else {
                    let lo = cdf[idx - 1];
                    let hi = cdf[idx];
                    let frac = if hi > lo { (u - lo) / (hi - lo) } else { 0.0 };
                    (idx - 1) as f64 + frac
                }
            }
        };
        let audio_t = ((*i0 as f64) + pos) * self.frame_sec;
        let audio_clamped = audio_t.clamp(start_t, end_t);
        // Trust real vocal activity strongly (82%) while keeping 18% monotonicity regularization
        0.18 * lin + 0.82 * audio_clamped
    }

    /// Snaps a predicted word start onto the strongest local vocal onset peak within ±90ms.
    fn snap_to_onset(&self, t: f64, lo: f64, hi: f64, use_adlib: bool) -> f64 {
        let i0 = self.time_to_idx((t - 0.09).max(lo));
        let i1 = self.time_to_idx((t + 0.09).min(hi));
        if i1 <= i0 + 1 {
            return t;
        }
        let ons = if use_adlib { &self.adlib_onset } else { &self.onset };
        let mut best_i = i0;
        let mut best_v = 0.0f32;
        let mut sum_v = 0.0f32;
        for i in i0..=i1 {
            sum_v += ons[i];
            if ons[i] > best_v {
                best_v = ons[i];
                best_i = i;
            }
        }
        let mean_v = sum_v / (i1 - i0 + 1) as f32;
        if best_v > mean_v * 1.45 && best_v > 0.002 {
            (best_i as f64 * self.frame_sec).clamp(lo, hi)
        } else {
            t
        }
    }

    fn build_adlib_cdf(&self, start_t: f64, end_t: f64) -> Option<(usize, Vec<f64>)> {
        let i0 = self.time_to_idx(start_t);
        let i1 = self.time_to_idx(end_t);
        if i1 <= i0 + 3 {
            return None;
        }
        let n = i1 - i0 + 1;
        let (floor, peak) = slice_floor_peak(&self.adlib_vox[i0..=i1]);
        let range = (peak - floor).max(1e-4);
        let mut max_ons = 1e-4f32;
        for i in i0..=i1 {
            max_ons = max_ons.max(self.adlib_onset[i]);
        }
        let mut cdf = Vec::with_capacity(n + 1);
        cdf.push(0.0);
        let mut acc = 0.0f64;
        for i in i0..=i1 {
            let excess = ((self.adlib_vox[i] - floor) / range).clamp(0.0, 1.0) as f64;
            let no = (self.adlib_onset[i] / max_ons) as f64;
            let act = 0.10 + 0.62 * excess.powf(1.2) + 0.28 * no;
            acc += act;
            cdf.push(acc);
        }
        if acc <= 1e-6 {
            return None;
        }
        for v in &mut cdf {
            *v /= acc;
        }
        Some((i0, cdf))
    }
}

fn slice_floor_peak(slice: &[f32]) -> (f32, f32) {
    if slice.is_empty() {
        return (0.0, 1e-4);
    }
    let mut sorted: Vec<f32> = slice.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let floor = sorted[sorted.len() / 5];
    let peak = sorted[(sorted.len() * 92) / 100].max(floor + 1e-4);
    (floor, peak)
}

#[derive(Debug, Clone)]
enum LineToken {
    Main(String),
    Adlib { text: String, group_id: usize },
}

struct AdlibGroup {
    anchor_main_idx: Option<usize>,
    is_trailing: bool,
    word_indices: Vec<usize>,
}

fn count_syllables(word: &str) -> usize {
    let clean: String = word
        .chars()
        .filter(|c| c.is_ascii_alphabetic() || *c == 'ë' || *c == 'Ë')
        .map(|c| match c {
            'ë' | 'Ë' => 'e',
            other => other.to_ascii_lowercase(),
        })
        .collect();
    if clean.is_empty() {
        return 1;
    }
    let is_vowel = |b: u8| matches!(b, b'a' | b'e' | b'i' | b'o' | b'u' | b'y');
    let bytes = clean.as_bytes();
    let mut cnt = 0usize;
    let mut prev_v = false;
    for &b in bytes {
        let v = is_vowel(b);
        if v && !prev_v {
            cnt += 1;
        }
        prev_v = v;
    }
    if clean.ends_with('e') && cnt > 1 && !clean.ends_with("le") && !clean.ends_with("ye") {
        cnt -= 1;
    }
    cnt.max(1)
}

fn split_main_and_adlibs(line_text: &str) -> Vec<LineToken> {
    let raw: Vec<&str> = line_text.split_whitespace().collect();
    let mut tokens = Vec::with_capacity(raw.len());
    let mut in_paren = false;
    let mut group_id = 0usize;
    let mut has_main = false;

    for w in &raw {
        let starts_p = w.starts_with('(');
        let ends_p = w.ends_with(')')
            || w.ends_with("),")
            || w.ends_with(").")
            || w.ends_with(")?")
            || w.ends_with(")!");
        if starts_p && !in_paren {
            in_paren = true;
            tokens.push(LineToken::Adlib {
                text: (*w).to_string(),
                group_id,
            });
            if ends_p {
                in_paren = false;
                group_id += 1;
            }
        } else if in_paren {
            tokens.push(LineToken::Adlib {
                text: (*w).to_string(),
                group_id,
            });
            if ends_p {
                in_paren = false;
                group_id += 1;
            }
        } else {
            has_main = true;
            tokens.push(LineToken::Main((*w).to_string()));
        }
    }

    if !has_main {
        return raw
            .into_iter()
            .map(|w| LineToken::Main(w.to_string()))
            .collect();
    }
    tokens
}

fn word_weight_and_pause(w: &str, is_last: bool) -> (f64, f64, usize) {
    let syl = count_syllables(w);
    let alpha_len = w
        .chars()
        .filter(|c| c.is_alphanumeric())
        .count()
        .max(1) as f64;
    let wt = 0.68 * (syl as f64) + 0.32 * (alpha_len / 3.6).max(0.9);
    let pause = if is_last {
        0.0
    } else if w.ends_with(',') || w.ends_with(';') {
        0.42
    } else if w.ends_with('.') || w.ends_with('!') || w.ends_with('?') {
        0.58
    } else {
        0.06
    };
    (wt, pause, syl)
}

fn assign_sequence_timings(
    words: &[String],
    start_t: f64,
    end_t: f64,
    env: Option<&AudioEnvelope>,
    use_adlib_channel: bool,
) -> Vec<(f64, f64)> {
    let n = words.len();
    if n == 0 {
        return Vec::new();
    }
    let span = (end_t - start_t).max(0.18);
    let mut weights = Vec::with_capacity(n);
    let mut pauses = Vec::with_capacity(n);
    for (i, w) in words.iter().enumerate() {
        let (wt, p, _) = word_weight_and_pause(w, i + 1 == n);
        weights.push(wt);
        pauses.push(p);
    }
    let total: f64 = (weights.iter().sum::<f64>() + pauses.iter().sum::<f64>()).max(1e-4);

    let cdf_opt = env.and_then(|e| {
        if use_adlib_channel {
            e.build_adlib_cdf(start_t, start_t + span)
        } else {
            e.build_cdf(start_t, start_t + span)
        }
    });

    let mut out = Vec::with_capacity(n);
    let mut acc = 0.0f64;
    let mut prev_end = start_t;
    for i in 0..n {
        let u0 = acc / total;
        let u1 = (acc + weights[i]) / total;
        acc += weights[i] + pauses[i];

        let mut ws = match env {
            Some(e) => {
                let raw = e.warp_time(start_t, start_t + span, cdf_opt.as_ref(), u0);
                e.snap_to_onset(raw, prev_end, start_t + span - 0.07, use_adlib_channel)
            }
            None => start_t + u0 * span,
        };
        let mut we = match env {
            Some(e) => e.warp_time(start_t, start_t + span, cdf_opt.as_ref(), u1),
            None => start_t + u1 * span,
        };
        ws = ws.max(prev_end);
        we = we.max(ws + 0.07).min(start_t + span);
        if we <= ws {
            we = ws + 0.07;
        }
        out.push((ws, we));
        prev_end = we;
    }
    out
}

fn parse_enhanced_lrc_words(text: &str, t_end: f64) -> Option<Vec<LrcWord>> {
    if !text.contains('<') || !text.contains('>') {
        return None;
    }
    let mut tagged: Vec<(f64, String)> = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('>') else {
            break;
        };
        let ts = &after[..close];
        let after_tag = &after[close + 1..];
        let next_open = after_tag.find('<').unwrap_or(after_tag.len());
        let chunk = after_tag[..next_open].trim();
        if let Some((mm, ss)) = ts.split_once(':') {
            if let (Ok(m), Ok(sec)) = (mm.parse::<u64>(), ss.parse::<f64>()) {
                let t = (m as f64) * 60.0 + sec;
                for w in chunk.split_whitespace() {
                    tagged.push((t, w.to_string()));
                }
            }
        }
        rest = &after_tag[next_open..];
    }
    if tagged.is_empty() {
        return None;
    }
    let mut in_paren = false;
    let mut out = Vec::with_capacity(tagged.len());
    for i in 0..tagged.len() {
        let (t0, ref w) = tagged[i];
        let t1 = if i + 1 < tagged.len() {
            tagged[i + 1].0.max(t0 + 0.08)
        } else {
            t_end.max(t0 + 0.25)
        };
        let is_adlib = if w.starts_with('(') {
            in_paren = !w.ends_with(')');
            true
        } else if in_paren {
            if w.ends_with(')') {
                in_paren = false;
            }
            true
        } else {
            false
        };
        out.push(LrcWord {
            text: w.clone(),
            start: t0,
            end: t1,
            is_adlib,
        });
    }
    Some(out)
}

fn build_word_timings(
    line_text: &str,
    t_start: f64,
    t_end: f64,
    env: Option<&AudioEnvelope>,
) -> Vec<LrcWord> {
    if let Some(enhanced) = parse_enhanced_lrc_words(line_text, t_end) {
        return enhanced;
    }

    let tokens = split_main_and_adlibs(line_text);
    if tokens.is_empty() {
        return Vec::new();
    }

    let mut main_texts: Vec<String> = Vec::new();
    let mut main_word_slots: Vec<usize> = Vec::new();
    let mut groups: Vec<AdlibGroup> = Vec::new();
    let mut group_map: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();

    let mut out: Vec<LrcWord> = Vec::with_capacity(tokens.len());

    for tok in &tokens {
        match tok {
            LineToken::Main(w) => {
                let slot = out.len();
                main_texts.push(w.clone());
                main_word_slots.push(slot);
                out.push(LrcWord {
                    text: w.clone(),
                    start: t_start,
                    end: t_start + 0.15,
                    is_adlib: false,
                });
            }
            LineToken::Adlib { text, group_id } => {
                let slot = out.len();
                let anchor = if main_texts.is_empty() {
                    None
                } else {
                    Some(main_texts.len() - 1)
                };
                let gi = *group_map.entry(*group_id).or_insert_with(|| {
                    let id = groups.len();
                    groups.push(AdlibGroup {
                        anchor_main_idx: anchor,
                        is_trailing: false,
                        word_indices: Vec::new(),
                    });
                    id
                });
                groups[gi].word_indices.push(slot);
                out.push(LrcWord {
                    text: text.clone(),
                    start: t_start,
                    end: t_start + 0.15,
                    is_adlib: true,
                });
            }
        }
    }

    let total_main = main_texts.len();
    for g in &mut groups {
        g.is_trailing = g.anchor_main_idx.map(|a| a + 1 >= total_main).unwrap_or(false);
    }

    let main_syls: usize = main_texts.iter().map(|w| count_syllables(w)).sum();
    let main_pauses: f64 = main_texts
        .iter()
        .enumerate()
        .map(|(i, w)| word_weight_and_pause(w, i + 1 == total_main).1)
        .sum();
    let span = (t_end - t_start).clamp(0.30, 8.5);
    let nat_min = ((main_syls as f64) * 0.11 + main_pauses * 0.12)
        .clamp(0.28, (span * 0.85).max(0.28));
    let nat_max = ((main_syls as f64) * 0.30 + main_pauses * 0.25 + 0.22)
        .clamp(nat_min + 0.15, (span * 0.94).max(nat_min + 0.15));

    let (v_start, v_end, vocal_tail_end) = match env {
        Some(e) => e.detect_vocal_bounds(t_start, t_start + span, nat_min, nat_max),
        None => {
            let vs = t_start + (span * 0.05).min(0.10);
            let ve = (vs + nat_max.min(span * 0.86)).max(vs + nat_min);
            (vs, ve, (t_start + span * 0.92).max(ve))
        }
    };

    let main_timings = assign_sequence_timings(&main_texts, v_start, v_end, env, false);
    for (&slot, &(ws, we)) in main_word_slots.iter().zip(main_timings.iter()) {
        out[slot].start = ws;
        out[slot].end = we;
    }

    for g in &groups {
        let adlib_texts: Vec<String> = g
            .word_indices
            .iter()
            .map(|&idx| out[idx].text.clone())
            .collect();
        let adlib_syls: usize = adlib_texts.iter().map(|w| count_syllables(w)).sum();
        let adlib_pauses: f64 = adlib_texts
            .iter()
            .enumerate()
            .map(|(i, w)| word_weight_and_pause(w, i + 1 == adlib_texts.len()).1)
            .sum();
        let nat_adlib_dur = ((adlib_syls as f64) * 0.20 + adlib_pauses * 0.16 + 0.14).clamp(0.30, 2.2);

        let fallback = || {
            if g.is_trailing {
                let overlap_words = if adlib_texts.len() >= 3 { 3 } else { 2 };
                let overlap_idx = total_main.saturating_sub(overlap_words);
                let overlap_t = main_timings
                    .get(overlap_idx)
                    .map(|&(s, _)| s)
                    .unwrap_or(v_start);
                let min_start = (v_start + (v_end - v_start) * 0.45).min(v_end - 0.15);
                let a_s = overlap_t.max(min_start).max(v_start);
                let target_end =
                    (a_s + nat_adlib_dur).max(vocal_tail_end.min(a_s + nat_adlib_dur * 1.30));
                let a_e = target_end.min(t_start + span - 0.03).max(a_s + 0.26);
                (a_s, a_e)
            } else if let Some(anchor) = g.anchor_main_idx {
                let anchor_end = main_timings
                    .get(anchor)
                    .map(|&(_, e)| e)
                    .unwrap_or(v_start);
                let a_s = (anchor_end - 0.06).max(v_start);
                let a_e = (a_s + nat_adlib_dur)
                    .min(t_start + span - 0.03)
                    .max(a_s + 0.26);
                (a_s, a_e)
            } else {
                let a_s = v_start;
                let a_e = (a_s + nat_adlib_dur).min(v_end).max(a_s + 0.26);
                (a_s, a_e)
            }
        };

        // Match adlib timing against the REAL stereo/side vocal channel & post-main audio pocket!
        let (a_start, a_end) = if let Some(e) = env {
            let (s_lo, s_hi) = if g.is_trailing {
                let lo = (v_start + (v_end - v_start) * 0.35).max(v_start);
                let hi = (t_end - 0.03).min(t_start + span + 0.45);
                (lo, hi)
            } else if let Some(anchor) = g.anchor_main_idx {
                let anchor_start = main_timings.get(anchor).map(|&(s, _)| s).unwrap_or(v_start);
                let anchor_end = main_timings.get(anchor).map(|&(_, e)| e).unwrap_or(v_end);
                (
                    (anchor_start - 0.10).max(t_start),
                    (anchor_end + nat_adlib_dur + 0.65).min(t_end - 0.03),
                )
            } else {
                (t_start, (t_start + span).min(t_end - 0.03))
            };
            e.detect_adlib_window(s_lo, s_hi, v_end, nat_adlib_dur, g.is_trailing)
                .unwrap_or_else(fallback)
        } else {
            fallback()
        };

        let a_timings = assign_sequence_timings(&adlib_texts, a_start, a_end, env, true);
        for (&slot, &(ws, we)) in g.word_indices.iter().zip(a_timings.iter()) {
            out[slot].start = ws;
            out[slot].end = we;
        }
    }

    out
}

pub fn load_lrc(dir: &Path, filename: &str, env: Option<&AudioEnvelope>) -> Vec<LrcLine> {
    let Some(stem) = Path::new(filename).file_stem().and_then(|s| s.to_str()) else {
        return Vec::new();
    };
    let Ok(raw) = fs::read_to_string(dir.join(format!("{stem}.lrc"))) else {
        return Vec::new();
    };
    parse_lrc(dir, filename, env, &raw)
}

fn parse_lrc(dir: &Path, filename: &str, env: Option<&AudioEnvelope>, raw: &str) -> Vec<LrcLine> {
    // Keep empty-text timestamp markers (e.g. `[00:09.94] `) as end-boundaries for the previous line!
    let mut raw_events: Vec<(f64, String)> = Vec::new();
    for line in raw.trim_start_matches('\u{feff}').lines() {
        let s = line.trim();
        if !s.starts_with('[') {
            continue;
        }
        let mut cursor = s;
        let mut timestamps = Vec::new();
        while cursor.starts_with('[') {
            let Some(end_br) = cursor.find(']') else {
                break;
            };
            let ts = &cursor[1..end_br];
            if let Some((mm, ss)) = ts.split_once(':') {
                if let (Ok(m), Ok(sec)) = (mm.parse::<u64>(), ss.parse::<f64>()) {
                    if sec.is_finite() && sec >= 0. { timestamps.push((m as f64) * 60.0 + sec); }
                }
            }
            cursor = &cursor[end_br + 1..];
        }
        if timestamps.is_empty() {
            continue;
        }
        let text = cursor.trim().to_string();
        for t in timestamps {
            raw_events.push((t, text.clone()));
        }
    }
    raw_events.sort_by(|a, b| a.0.total_cmp(&b.0));

    // Auto-correct whole-song LRC drift against the actual audio envelope when no Whisper file exists yet.
    let words_file = crate::sync::words_path(dir, filename);
    let global_shift = if !words_file.is_file() {
        env.map(|e| e.estimate_global_offset(&raw_events)).unwrap_or(0.0)
    } else {
        0.0
    };

    let mut out = Vec::with_capacity(raw_events.len());
    for i in 0..raw_events.len() {
        let (raw_start, ref text) = raw_events[i];
        if text.is_empty() {
            continue;
        }
        let t_start = (raw_start + global_shift).max(0.0);
        // Backing vocals often share the lead line's timestamp; they don't cut it short.
        let t_end = match raw_events[i + 1..].iter().find(|e| e.0 > raw_start + 0.01) {
            Some(next) => (next.0 + global_shift).max(t_start + 0.25),
            None => t_start + 3.5,
        };
        let words = build_word_timings(text, t_start, t_end, env);
        let clean_text = if text.contains('<') && text.contains('>') {
            words
                .iter()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            text.clone()
        };
        out.push(LrcLine {
            time_sec: t_start,
            text: clean_text,
            words,
            aligned: false,
            audio_matched: env.is_some(),
        });
    }
    apply_alignment(&mut out, &words_file);
    if let Some(e) = env {
        trim_leading_word_silence(&mut out, e);
        apply_vocal_drags(&mut out, e);
    }
    out
}

/// Trims leading silent/instrumental pauses that Whisper DTW or LRC estimation often
/// absorbs into `word.start`, so words wait until the voice actually starts speaking.
pub fn trim_leading_word_silence(lines: &mut [LrcLine], env: &AudioEnvelope) {
    if lines.is_empty() || env.vox.is_empty() {
        return;
    }
    let line_starts: Vec<f64> = lines.iter().map(|l| l.time_sec).collect();

    for (li, line) in lines.iter_mut().enumerate() {
        if line.words.is_empty() {
            continue;
        }
        let next_line_t = line_starts
            .get(li + 1)
            .copied()
            .unwrap_or_else(|| line.words.last().map(|w| w.end + 1.5).unwrap_or(line.time_sec + 3.5));
        let line_lo = env.time_to_idx((line.time_sec - 0.8).max(0.0));
        let line_hi = env.time_to_idx((next_line_t + 0.5).max(line.time_sec + 0.8));
        if line_hi <= line_lo + 4 {
            continue;
        }
        let (main_floor, main_peak) = slice_floor_peak(&env.vox[line_lo..=line_hi]);
        let main_range = (main_peak - main_floor).max(1e-4);
        let (adlib_floor, adlib_peak) = slice_floor_peak(&env.adlib_vox[line_lo..=line_hi]);
        let adlib_range = (adlib_peak - adlib_floor).max(1e-4);

        for w in &mut line.words {
            let dur = w.end - w.start;
            // Tight short words (< 220ms) are already crisp; only trim words with room for leading pause
            if dur < 0.22 {
                continue;
            }
            let (sig, floor, range) = if w.is_adlib {
                (&env.adlib_vox, adlib_floor, adlib_range)
            } else {
                (&env.vox, main_floor, main_range)
            };

            let i_start = env.time_to_idx(w.start);
            let i_end = env.time_to_idx(w.end);
            if i_end <= i_start + 4 {
                continue;
            }

            // Measure the word's own real vocal peak inside [w.start .. w.end]
            let mut word_peak = 0.0f32;
            for k in i_start..=i_end {
                if sig[k] > word_peak {
                    word_peak = sig[k];
                }
            }
            // Don't touch very quiet / unvoiced / whispered words
            if word_peak < floor + 0.20 * range {
                continue;
            }

            // Voice onset threshold: 30% of this word's own loudness above the local beat floor
            let voice_thresh = floor + (word_peak - floor) * 0.30;
            // Only trim if the very start of the word is genuinely silent (beat-only)
            if sig[i_start] >= voice_thresh {
                continue;
            }

            // Always preserve enough duration at the end for the actual spoken syllables
            let syl = count_syllables(&w.text);
            let min_spoken = (0.11 + 0.055 * syl as f64).min(dur * 0.65);
            let max_start = (w.end - min_spoken).max(w.start);
            let i_max = env.time_to_idx(max_start).min(i_end);
            if i_max <= i_start + 2 {
                continue;
            }

            // Find the first frame where the voice actually enters
            let mut found = None;
            for k in (i_start + 1)..=i_max {
                if sig[k] >= voice_thresh {
                    found = Some(k);
                    break;
                }
            }
            if let Some(first_voiced) = found {
                // Only adjust if there was at least 45ms (3 frames) of genuine leading silence
                if first_voiced >= i_start + 3 {
                    // Back up 1 frame (15ms) so we catch the crisp initial consonant attack
                    let snapped_idx = first_voiced.saturating_sub(1);
                    let new_start = (snapped_idx as f64 * env.frame_sec).clamp(w.start, max_start);
                    w.start = new_start;
                }
            }
        }

        // Keep line.time_sec anchored cleanly right at its first main word
        if let Some(first_main_s) = line
            .words
            .iter()
            .filter(|w| !w.is_adlib)
            .map(|w| w.start)
            .min_by(|a, b| a.total_cmp(b))
        {
            if first_main_s > line.time_sec + 0.08 {
                line.time_sec = (first_main_s - 0.04).max(line.time_sec);
            }
        }
    }
}

/// Stretches a purposefully held/dragged word by inserting `extra` copies of its held vowel
/// while preserving casing, capitalization, punctuation, and adlib parentheses.
/// Examples: `"space"` -> `"spaceeeeeeee"`, `"Space!"` -> `"Spaceeeeeeee!"`,
/// `"yeah"` -> `"yeaaaaah"`, `"night"` -> `"niiiiight"`, `"dream"` -> `"dreeeeeam"`.
pub fn stretch_word_text(word: &str, extra: usize) -> String {
    if extra == 0 {
        return word.to_string();
    }
    let chars: Vec<char> = word.chars().collect();
    let Some(first_alpha) = chars.iter().position(|c| c.is_alphabetic()) else {
        return word.to_string();
    };
    let Some(last_alpha) = chars.iter().rposition(|c| c.is_alphabetic()) else {
        return word.to_string();
    };
    let core = &chars[first_alpha..=last_alpha];
    let alpha_count = core.iter().filter(|c| c.is_alphabetic()).count();
    if alpha_count < 2 {
        return word.to_string();
    }
    // Skip words that are already stretched (3+ identical consecutive letters)
    let mut run = 1usize;
    for i in 1..core.len() {
        if core[i].to_ascii_lowercase() == core[i - 1].to_ascii_lowercase() {
            run += 1;
            if run >= 3 {
                return word.to_string();
            }
        } else {
            run = 1;
        }
    }

    let is_vowel = |c: char| {
        matches!(
            c.to_ascii_lowercase(),
            'a' | 'e' | 'i' | 'o' | 'u' | 'y' | 'á' | 'é' | 'í' | 'ó' | 'ú' | 'ë'
        )
    };
    let all_caps = core
        .iter()
        .filter(|c| c.is_alphabetic())
        .all(|c| c.is_uppercase());

    // Pick the natural sustain target inside `core`:
    // 1) Trailing vowel ("space" -> 'e', "go" -> 'o', "stay" -> 'y', "me" -> 'e')
    // 2) Vowel right before trailing 'h' ("yeah" -> 'a', "oh" -> 'o')
    // 3) Start of the last vowel cluster ("night" -> 'i', "dream" -> 'e', "down" -> 'o')
    // 4) Fallback: last alphabetic letter ("hmm" -> 'm')
    let core_len = core.len();
    let target_rel = if is_vowel(core[core_len - 1]) {
        core_len - 1
    } else if core_len >= 2
        && core[core_len - 1].eq_ignore_ascii_case(&'h')
        && is_vowel(core[core_len - 2])
    {
        core_len - 2
    } else if let Some(mut v_idx) = core.iter().rposition(|&c| is_vowel(c)) {
        // Walk back to the primary vowel of a digraph (e.g. "ea" in "dream", "ou" in "loud")
        if v_idx > 0 && is_vowel(core[v_idx - 1]) {
            let pair = (
                core[v_idx - 1].to_ascii_lowercase(),
                core[v_idx].to_ascii_lowercase(),
            );
            if matches!(pair, ('e', 'a') | ('a', 'i') | ('o', 'u') | ('o', 'a') | ('e', 'e') | ('o', 'o')) {
                v_idx -= 1;
            }
        }
        v_idx
    } else {
        core_len - 1
    };

    let insert_at = first_alpha + target_rel;
    let base_ch = chars[insert_at];
    let repeat_ch = if all_caps {
        base_ch.to_ascii_uppercase()
    } else {
        base_ch.to_ascii_lowercase()
    };

    let mut out = String::with_capacity(word.len() + extra);
    for (i, &c) in chars.iter().enumerate() {
        out.push(c);
        if i == insert_at {
            for _ in 0..extra {
                out.push(repeat_ch);
            }
        }
    }
    out
}

/// Analyzes real vocal sustain in `env` and stretches only words that are genuinely
/// dragged/held for a long time (high threshold so normal short words are never touched).
pub fn apply_vocal_drags(lines: &mut [LrcLine], env: &AudioEnvelope) {
    if lines.is_empty() || env.vox.is_empty() {
        return;
    }
    let line_starts: Vec<f64> = lines.iter().map(|l| l.time_sec).collect();

    for (li, line) in lines.iter_mut().enumerate() {
        if line.words.is_empty() {
            continue;
        }
        let next_line_t = line_starts
            .get(li + 1)
            .copied()
            .unwrap_or_else(|| line.words.last().map(|w| w.end + 2.5).unwrap_or(line.time_sec + 4.0));
        let line_lo = env.time_to_idx((line.time_sec - 1.0).max(0.0));
        let line_hi = env.time_to_idx((next_line_t + 0.8).max(line.time_sec + 1.0));
        if line_hi <= line_lo + 4 {
            continue;
        }
        let (main_floor, main_peak) = slice_floor_peak(&env.vox[line_lo..=line_hi]);
        let main_range = (main_peak - main_floor).max(1e-4);
        let (adlib_floor, adlib_peak) = slice_floor_peak(&env.adlib_vox[line_lo..=line_hi]);
        let adlib_range = (adlib_peak - adlib_floor).max(1e-4);

        let mut any_stretched = false;
        let n_words = line.words.len();

        for wi in 0..n_words {
            let is_adlib = line.words[wi].is_adlib;
            let w_start = line.words[wi].start;
            let w_end = line.words[wi].end;

            // Find upper boundary before the next word on the same vocal track
            let next_word_start = ((wi + 1)..n_words)
                .find(|&j| line.words[j].is_adlib == is_adlib)
                .map(|j| line.words[j].start)
                .unwrap_or(next_line_t);
            let window_end = (next_word_start - 0.06).min(w_start + 4.2).max(w_end);

            // Fast reject: cannot possibly pass the high drag threshold
            if window_end - w_start < 1.02 {
                continue;
            }
            // Skip single-letter function words ("I", "a")
            let alpha_len = line.words[wi]
                .text
                .chars()
                .filter(|c| c.is_alphabetic())
                .count();
            if alpha_len < 2 {
                continue;
            }

            let (sig, ons, floor, range) = if is_adlib {
                (&env.adlib_vox, &env.adlib_onset, adlib_floor, adlib_range)
            } else {
                (&env.vox, &env.onset, main_floor, main_range)
            };

            let i_start = env.time_to_idx(w_start);
            let i_win_end = env.time_to_idx(window_end);
            let i_peak_hi = env
                .time_to_idx(w_end.max(w_start + 0.30).min(window_end))
                .min(i_win_end);
            if i_win_end <= i_start + 12 || i_peak_hi < i_start {
                continue;
            }

            // Locate the word's main vocal energy peak
            let mut peak_idx = i_start;
            let mut word_peak = 0.0f32;
            for k in i_start..=i_peak_hi {
                if sig[k] > word_peak {
                    word_peak = sig[k];
                    peak_idx = k;
                }
            }
            // Must be clearly voiced (not quiet background or silence)
            if word_peak < floor + 0.32 * range {
                continue;
            }

            // Measure contiguous sustained vocal hold from the peak forward
            let sustain_thresh = floor + (word_peak - floor) * 0.42;
            let onset_break = (word_peak - floor) * 0.55;
            let mut held_idx = peak_idx;
            let mut gap_run = 0usize;
            for k in (peak_idx + 1)..=i_win_end {
                // Stop if a sharp brand-new syllable/consonant onset occurs after the initial attack
                if k > peak_idx + 6 && ons[k] > onset_break && sig[k] > sig[k.saturating_sub(2)] * 1.45 {
                    break;
                }
                if sig[k] >= sustain_thresh {
                    held_idx = k;
                    gap_run = 0;
                } else {
                    gap_run += 1;
                    // Allow at most 2 frames (30ms) of vibrato dip; any longer gap ends the hold
                    if gap_run > 2 {
                        break;
                    }
                }
            }

            // Verify high continuous vocal coverage across the whole held span (no silent middle)
            let span_frames = (held_idx - i_start + 1).max(1);
            let active_frames = (i_start..=held_idx)
                .filter(|&k| sig[k] >= sustain_thresh)
                .count();
            if (active_frames as f64 / span_frames as f64) < 0.80 {
                continue;
            }

            let held_end = ((held_idx as f64 + 1.0) * env.frame_sec).min(window_end);
            let voiced_dur = held_end - w_start;
            let post_peak_hold = held_end - (peak_idx as f64 * env.frame_sec);

            // High threshold so normal words are NEVER dragged:
            // 1-syllable word ("space"): requires >= 1.10s continuous voiced hold
            // 2-syllable word: >= 1.34s; 3-syllable word: >= 1.58s
            let syl = count_syllables(&line.words[wi].text);
            let normal_max = 0.38 + (syl as f64) * 0.24;
            let excess = voiced_dur - normal_max;

            if voiced_dur < 1.02 || excess < 0.48 || post_peak_hold < 0.46 {
                continue;
            }

            let extra = (((excess - 0.34) / 0.13).round() as usize).clamp(2, 12);
            let stretched = stretch_word_text(&line.words[wi].text, extra);
            if stretched != line.words[wi].text {
                line.words[wi].text = stretched;
                line.words[wi].end = line.words[wi].end.max(held_end);
                any_stretched = true;
            }
        }

        if any_stretched {
            line.text = line
                .words
                .iter()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
        }
    }
}

/// Replaces estimated word times with the measured ones from `<stem>.words.json`.
fn apply_alignment(lines: &mut [LrcLine], path: &Path) {
    let Some(doc) = fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
    else {
        return;
    };
    let Some(measured) = doc["lines"].as_array().filter(|a| !a.is_empty()) else {
        return;
    };
    let offset = doc["offset"].as_f64().unwrap_or(0.0);
    let mut previous = 0.0f64;
    for line in lines.iter_mut() {
        let stamp = line.time_sec;
        let hit = measured
            .iter()
            .filter(|m| (m["t"].as_f64().unwrap_or(-9.0) - stamp).abs() < 0.005)
            .filter_map(|m| m["words"].as_array())
            // Backing vocals can share the lead line's stamp.
            .find(|w| w.len() == line.words.len());
        if let Some(times) = hit {
            for (word, t) in line.words.iter_mut().zip(times) {
                word.start = t[0].as_f64().unwrap_or(word.start);
                word.end = t[1].as_f64().unwrap_or(word.end);
            }
            line.aligned = true;
            // Show the line a beat before its first word so the eye can get there.
            line.time_sec = line.words.first().map(|w| w.start - 0.15).unwrap_or(stamp);
        } else {
            for word in &mut line.words {
                word.start += offset;
                word.end += offset;
            }
            line.time_sec = stamp + offset;
        }
        line.time_sec = line.time_sec.max(previous + 0.01).max(0.0);
        previous = line.time_sec;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trailing_and_midline_adlibs_overlap_main_vocals_on_same_line() {
        let trailing = build_word_timings(
            "Go up, go up, go up, go down (fuck that, pop out)",
            33.33,
            36.69,
            None,
        );
        let last_main = trailing.iter().filter(|w| !w.is_adlib).last().unwrap();
        let first_adlib = trailing.iter().find(|w| w.is_adlib).unwrap();
        assert!(
            first_adlib.start < last_main.end,
            "trailing adlib should overlap main vocal: adlib_start={} main_end={}",
            first_adlib.start,
            last_main.end
        );

        let midline = build_word_timings(
            "I can't choose (can't choose), I can't decide with these bitches",
            45.87,
            48.96,
            None,
        );
        let adlib_words: Vec<&LrcWord> = midline.iter().filter(|w| w.is_adlib).collect();
        let after_choose = midline.iter().find(|w| w.text == "I" && w.start > 46.0).unwrap();
        assert!(!adlib_words.is_empty());
        assert!(
            adlib_words[0].start < after_choose.end
                && adlib_words.last().unwrap().end > after_choose.start,
            "mid-line adlib should play simultaneously with following main words"
        );
    }

    #[test]
    fn acoustic_adlib_matcher_locks_onto_real_side_burst() {
        // 5 seconds of silence at 15ms/frame, with a strong Side/adlib vocal burst at 2.40s..2.85s
        let frames = 340;
        let mut vox = vec![0.01f32; frames];
        let mut adlib_vox = vec![0.01f32; frames];
        // Main vocal energy at 0.3s..1.8s
        for i in 20..120 {
            vox[i] = 0.6;
        }
        // Adlib burst specifically at 2.40s..2.85s (frames 160..190)
        for i in 160..190 {
            adlib_vox[i] = 0.85;
        }
        let onset = |src: &[f32]| -> Vec<f32> {
            let mut o = vec![0.0; src.len()];
            for i in 1..src.len() {
                o[i] = (src[i] - src[i - 1]).max(0.0);
            }
            o
        };
        let env = AudioEnvelope {
            frame_sec: 0.015,
            onset: onset(&vox),
            adlib_onset: onset(&adlib_vox),
            vox,
            adlib_vox,
        };
        let words = build_word_timings("You ruin everything you touch (Yeah, yeah)", 0.2, 3.4, Some(&env));
        let first_adlib = words.iter().find(|w| w.is_adlib).unwrap();
        assert!(
            (first_adlib.start - 2.40).abs() < 0.22,
            "expected adlib to snap near 2.40s acoustic burst, got {:.2}s",
            first_adlib.start
        );
    }

    #[test]
    fn short_line_does_not_crawl_across_long_beat_gap() {
        let words = build_word_timings("Pull up, who that is? (Errt, errt)", 41.22, 44.73, None);
        let main_end = words.iter().filter(|w| !w.is_adlib).last().unwrap().end;
        assert!(
            main_end - 41.22 < 2.5,
            "short line stretched too slow: dur={:.2}s",
            main_end - 41.22
        );
    }

    #[test]
    fn stretch_word_targets_natural_vowels_and_preserves_style() {
        assert_eq!(stretch_word_text("space", 6), "spaceeeeeee");
        assert_eq!(stretch_word_text("Space!", 4), "Spaceeeee!");
        assert_eq!(stretch_word_text("SPACE", 3), "SPACEEEE");
        assert_eq!(stretch_word_text("yeah", 4), "yeaaaaah");
        assert_eq!(stretch_word_text("night", 4), "niiiiight");
        assert_eq!(stretch_word_text("dream", 4), "dreeeeeam");
        assert_eq!(stretch_word_text("(go)", 4), "(gooooo)");
        // Never double-stretch or stretch 1-letter words
        assert_eq!(stretch_word_text("I", 5), "I");
        assert_eq!(stretch_word_text("yeeeah", 5), "yeeeah");
    }

    #[test]
    fn vocal_drag_only_stretches_long_sustained_words_not_short_or_silent() {
        let frames = 400; // 6.0s at 15ms/frame
        let mut vox = vec![0.02f32; frames];
        // Short word "lost" at 0.30s..0.60s (frames 20..40) followed by silence until 1.80s
        for i in 20..40 {
            vox[i] = 0.80;
        }
        // Normal word "in" at 1.80s..2.05s (frames 120..137)
        for i in 120..137 {
            vox[i] = 0.78;
        }
        // Purposefully dragged word "space" continuously held from 2.10s..3.90s (1.80s = frames 140..260)
        for i in 140..260 {
            vox[i] = 0.85;
        }
        let mut onset = vec![0.0f32; frames];
        for i in 1..frames {
            onset[i] = (vox[i] - vox[i - 1]).max(0.0);
        }
        let env = AudioEnvelope {
            frame_sec: 0.015,
            adlib_vox: vec![0.01; frames],
            adlib_onset: vec![0.0; frames],
            vox,
            onset,
        };

        let mut lines = vec![LrcLine {
            time_sec: 0.30,
            text: "lost in space".into(),
            words: vec![
                LrcWord { text: "lost".into(), start: 0.30, end: 0.60, is_adlib: false },
                LrcWord { text: "in".into(), start: 1.80, end: 2.05, is_adlib: false },
                LrcWord { text: "space".into(), start: 2.10, end: 2.85, is_adlib: false },
            ],
            aligned: true,
            audio_matched: true,
        }];

        apply_vocal_drags(&mut lines, &env);

        // Short word followed by a 1.2s silent gap MUST NOT be dragged!
        assert_eq!(lines[0].words[0].text, "lost");
        assert_eq!(lines[0].words[1].text, "in");
        // Continuously held "space" (1.80s voiced) MUST be stretched ("spaceeeeeeeee...")!
        assert!(
            lines[0].words[2].text.starts_with("spaceeeee"),
            "expected dragged 'space', got {:?}",
            lines[0].words[2].text
        );
        assert!(
            lines[0].words[2].end >= 3.75,
            "expected word end extended across vocal hold, got {:.2}s",
            lines[0].words[2].end
        );
    }

    #[test]
    fn leading_word_silence_is_trimmed_so_words_wait_until_voice_starts() {
        let frames = 220; // 3.3s at 15ms/frame
        let mut vox = vec![0.02f32; frames];
        // Whisper assigned "down" to [0.50s .. 1.90s], but audio is pure silence until 1.35s!
        // Actual voice speaks "down" at 1.35s..1.85s (frames 90..124).
        for i in 90..124 {
            vox[i] = 0.85;
        }
        let env = AudioEnvelope {
            frame_sec: 0.015,
            onset: vec![0.0; frames],
            adlib_vox: vec![0.01; frames],
            adlib_onset: vec![0.0; frames],
            vox,
        };
        let mut lines = vec![LrcLine {
            time_sec: 0.45,
            text: "down".into(),
            words: vec![LrcWord {
                text: "down".into(),
                start: 0.50,
                end: 1.90,
                is_adlib: false,
            }],
            aligned: true,
            audio_matched: true,
        }];
        trim_leading_word_silence(&mut lines, &env);
        assert!(
            lines[0].words[0].start >= 1.28 && lines[0].words[0].start <= 1.38,
            "expected leading 0.85s pause trimmed so word waits until ~1.35s, got {:.3}s",
            lines[0].words[0].start
        );
    }
}

/// Validate before replacing the sidecar. A bad import must leave existing lyrics intact.
pub fn install_lrc(dir: &Path, filename: &str, raw: &str) -> Result<(), String> {
    if raw.len() > 1024 * 1024 || !parse_lrc(dir, filename, None, raw).iter().any(|l| !l.text.trim().is_empty()) {
        return Err("Choose a timed .lrc file under 1 MB".into());
    }
    let path = dir.join(filename).with_extension("lrc");
    let temp = path.with_extension("lrc.import");
    fs::write(&temp, raw).and_then(|_| fs::rename(&temp, path)).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(crate::sync::words_path(dir, filename));
    Ok(())
}

#[test]
fn import_validates_before_replacing() {
    let dir = std::env::temp_dir().join(format!("pear-lyrics-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let song = "a.b.opus";
    install_lrc(&dir, song, "\u{feff}[00:01.00]First line\n[00:04.00]Second line").unwrap();
    assert!(install_lrc(&dir, song, "No timestamps").is_err());
    let lines = load_lrc(&dir, song, None);
    assert_eq!(lines[0].text, "First line");
    assert_eq!(lines.len(), 2);
    fs::remove_file(dir.join("a.b.lrc")).unwrap();
    fs::remove_dir(dir).unwrap();
}

/// Developer check: how far estimated word times are from the measured ones. `LYRIC_LIB` holds songs
/// with `.words.json`, `LYRIC_BARE` the same songs without them.
#[cfg(test)]
#[test]
#[ignore]
fn accuracy_against_measured_words() {
    let (Ok(real), Ok(bare)) = (std::env::var("LYRIC_LIB"), std::env::var("LYRIC_BARE")) else { return };
    let (real, bare) = (std::path::PathBuf::from(real), std::path::PathBuf::from(bare));
    let mut songs: Vec<String> = fs::read_dir(&bare).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.ends_with(".lrc") && !n.ends_with(".json")).collect();
    songs.sort();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let rows = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(f) = songs.get(i) else { break };
                let Some(env) = AudioEnvelope::extract(&bare.join(f)) else { continue };
                let truth = load_lrc(&real, f, Some(&env));
                if let Ok(to) = std::env::var("LYRIC_DUMP") {
                    let lines: Vec<_> = truth.iter().map(|l| serde_json::json!({"a": l.aligned, "w": l.words.iter().map(|w| (w.text.clone(), w.start, w.end)).collect::<Vec<_>>()})).collect();
                    let raw: Vec<_> = load_lrc(&bare, f, None).iter().map(|l| l.time_sec).collect();
                    let _ = fs::write(std::path::Path::new(&to).join(format!("{f}.dump")), serde_json::json!({"vox": env.vox, "ons": env.onset, "adl": env.adlib_vox, "lines": lines, "raw": raw}).to_string());
                }
                let mut row = vec![];
                for est in [load_lrc(&bare, f, None), load_lrc(&bare, f, Some(&env))] {
                    let mut words = vec![];
                    let mut starts = vec![];
                    if est.len() != truth.len() { continue; }
                    for (a, b) in est.iter().zip(&truth) {
                        if !b.aligned || a.words.len() != b.words.len() { continue; }
                        starts.push(a.words[0].start - b.words[0].start);
                        for (x, y) in a.words.iter().zip(&b.words) { words.push(x.start - y.start); }
                    }
                    row.push((words, starts));
                }
                rows.lock().unwrap().push((f.clone(), row));
            });
        }
    });
    let rows = rows.into_inner().unwrap();
    for (k, name) in ["no audio check", "audio check"].iter().enumerate() {
        for (what, pick) in [("words", 0usize), ("line starts", 1)] {
            let mut all: Vec<f64> = rows.iter().filter(|r| r.1.len() > k).flat_map(|r| if pick == 0 { r.1[k].0.clone() } else { r.1[k].1.clone() }).collect();
            let within = |t: f64| 100. * all.iter().filter(|e| e.abs() <= t).count() as f64 / all.len() as f64;
            let (a, b, c) = (within(0.15), within(0.3), within(0.6));
            let signed = { all.sort_by(f64::total_cmp); all[all.len() / 2] };
            all.iter_mut().for_each(|e| *e = e.abs());
            all.sort_by(f64::total_cmp);
            println!("{name:>15} {what:>12}: median {:.3}s p90 {:.3}s bias {signed:+.3}  within .15: {a:.0}% .3: {b:.0}% .6: {c:.0}%  n={}", all[all.len() / 2], all[all.len() * 9 / 10], all.len());
        }
    }
    let mut out = String::new();
    for (f, r) in &rows {
        out.push_str(&serde_json::json!({"song": f, "rows": r}).to_string());
        out.push('\n');
    }
    let _ = fs::write(bare.join("accuracy.json"), out);
}
