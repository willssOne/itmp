//! Song DNA: what a song's beginning and end look like (tempo, beat grid, intro and
//! outro energy, key), and the planner that uses it to overlap two songs cleanly.
//!
//! Everything comes from one streaming decode, cached as `<song>.dna.json`.

use crate::transitions::{CustomTransition, Curve, Style};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    f32::consts::PI,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
};

const SR: usize = 22_050;
const FFT_N: usize = 1024;
const HOP: usize = 512;
const HOP_SEC: f64 = HOP as f64 / SR as f64;
/// A flux frame is stamped with its start, but the onset it reports sits near its centre.
const ONSET_DELAY: f64 = FFT_N as f64 / 2.0 / SR as f64;
/// Pitch needs finer frequency steps than rhythm: a longer window, taken less often.
const KEY_N: usize = 8192;
const KEY_EVERY: usize = 8;
const DNA_VERSION: u32 = 4;
/// Energy and vocal presence are kept per segment of about half a second.
const SEG_HOPS: usize = 22;
const SEG_SEC: f64 = SEG_HOPS as f64 * HOP_SEC;
/// Where a voice's energy mostly sits, against the band that counts as the whole mix.
const VOICE_HZ: (f32, f32) = (300.0, 3000.0);
const FULL_HZ: (f32, f32) = (50.0, 5000.0);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SongDna {
    pub version: u32,
    pub dur: f64,
    pub bpm: Option<f64>,
    /// Beat times in seconds.
    pub beats: Vec<f64>,
    /// Index into `beats` of a bar start (every 4th beat from there is a downbeat).
    pub downbeat_offset: Option<usize>,
    pub beat_conf: f32,
    /// First moment the music is clearly audible.
    pub lead_in: f64,
    /// How long after `lead_in` it takes to reach full body level.
    pub intro_ramp: f64,
    /// Last moment the music is clearly audible.
    pub music_end: f64,
    /// Where the level falls away for good before `music_end`.
    pub outro_start: f64,
    /// Tonic pitch class 0..12 (C = 0) and whether it is a minor key.
    pub key: Option<(u8, bool)>,
    /// Loudness per segment of `SEG_SEC` seconds; 1.0 is a typical loud part, capped at 1.5.
    #[serde(default)]
    pub energy: Vec<f32>,
    /// Vocal presence per segment, 0..1: the share of the mix in the voice band, weighted by
    /// how tonal it is (sung lines are tonal; drums and hiss are not).
    #[serde(default)]
    pub vocal: Vec<f32>,
    /// Phrase starts in seconds: every 8 bars from the first downbeat, moved to a bar where
    /// the energy changes.
    #[serde(default)]
    pub phrases: Vec<f64>,
    /// How far the beats stand out: the change in sound on them against the song's mean. About
    /// 1 without drums, 3 and more with hard ones. Songs analyzed before this was kept lack it.
    #[serde(default)]
    pub drive: Option<f32>,
}

impl SongDna {
    pub fn outro_len(&self) -> f64 {
        (self.music_end - self.outro_start).max(0.0)
    }

    fn is_downbeat(&self, i: usize) -> bool {
        self.downbeat_offset
            .is_some_and(|o| i >= o && (i - o) % 4 == 0 || i < o && (o - i) % 4 == 0)
    }

    /// Bar lines (the downbeats) in seconds.
    pub fn downbeats(&self) -> Vec<f64> {
        self.beats.iter().enumerate().filter(|(i, _)| self.is_downbeat(*i)).map(|(_, t)| *t).collect()
    }

    /// Length of a bar in seconds (a 4/4 guess when the tempo is unknown).
    pub fn bar(&self) -> f64 {
        self.bpm.map_or(2.0, |b| 240.0 / b)
    }

    /// Mean loudness over `from..to` seconds.
    pub fn energy_between(&self, from: f64, to: f64) -> f32 {
        seg_mean(&self.energy, from, to)
    }

    /// Mean vocal presence over `from..to` seconds (0 when the song has no estimate).
    pub fn vocal_between(&self, from: f64, to: f64) -> f32 {
        seg_mean(&self.vocal, from, to)
    }
}

/// Mean of a per-segment track over `from..to` seconds; 0 when the track has no such span.
fn seg_mean(track: &[f32], from: f64, to: f64) -> f32 {
    let a = (from.max(0.0) / SEG_SEC) as usize;
    let b = ((to.max(0.0) / SEG_SEC).ceil() as usize).min(track.len());
    if b <= a {
        return 0.0;
    }
    track[a..b].iter().sum::<f32>() / (b - a) as f32
}

fn dna_path(dir: &Path, filename: &str) -> Option<PathBuf> {
    let stem = Path::new(filename).file_stem()?.to_str()?;
    Some(dir.join(format!("{stem}.dna.json")))
}

/// The cached DNA, if the song was analyzed before. Never decodes audio.
pub fn load_cached(dir: &Path, filename: &str) -> Option<SongDna> {
    let path = dna_path(dir, filename)?;
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<SongDna>(&raw).ok())
        .filter(|d| d.version == DNA_VERSION)
}

/// Loads the cached DNA or analyzes the song (a few hundred ms to a few seconds).
pub fn load_or_analyze(dir: &Path, filename: &str) -> Option<SongDna> {
    if let Some(d) = load_cached(dir, filename) {
        return Some(d);
    }
    let path = dna_path(dir, filename)?;
    let mut an = Analyzer::default();
    decode(&dir.join(filename), &mut |pcm| an.push(pcm))?;
    let dna = an.finish()?;
    if let Ok(raw) = serde_json::to_string(&dna) {
        let _ = std::fs::write(&path, raw);
    }
    Some(dna)
}

/// [`load_or_analyze`], but with [`SongDna::drive`], which older caches lack.
pub fn load_with_drive(dir: &Path, filename: &str) -> Option<SongDna> {
    let known = load_or_analyze(dir, filename)?;
    if known.drive.is_some() || known.beats.is_empty() {
        return Some(known);
    }
    let _ = std::fs::remove_file(dna_path(dir, filename)?);
    load_or_analyze(dir, filename)
}

/// Streams the song as mono at `SR`, so a whole song is never held in memory.
fn decode(path: &Path, sink: &mut dyn FnMut(&[f32])) -> Option<()> {
    #[cfg(target_os = "linux")]
    if crate::native_audio::decode_mono(path, SR as f64, sink).is_ok() {
        return Some(());
    }
    use std::{
        io::Read,
        process::Stdio,
    };
    let mut child = crate::proc::cmd("ffmpeg")
        .args(["-v", "error", "-i", path.to_str()?, "-ac", "1", "-ar"])
        .arg(SR.to_string())
        .args(["-f", "f32le", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let mut raw = vec![0u8; 1 << 16];
    let mut have = 0;
    while let Ok(n) = out.read(&mut raw[have..]) {
        if n == 0 {
            break;
        }
        have += n;
        let whole = have / 4 * 4;
        let pcm: Vec<f32> = raw[..whole].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        sink(&pcm);
        raw.copy_within(whole..have, 0);
        have -= whole;
    }
    child.wait().ok()?.success().then_some(())
}

// ---------------------------------------------------------------------------------------
// Analysis

fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * PI / len as f32;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let nr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = nr;
            }
        }
        len <<= 1;
    }
}

/// Takes the song in pieces and keeps only per-frame features.
struct Analyzer {
    pending: Vec<f32>,
    samples: usize,
    window: Vec<f32>,
    key_window: Vec<f32>,
    /// (FFT bin, pitch class) pairs the chroma sums over, 65 Hz..2 kHz.
    chroma_bins: Vec<(usize, usize)>,
    prev: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
    env: Vec<f32>,
    flux: Vec<f32>,
    /// Onsets of the bass alone.
    low: Vec<f32>,
    /// Per frame: voice-band share of the mix times how tonal the voice band is.
    vox: Vec<f32>,
    chroma: [f64; 12],
}

impl Default for Analyzer {
    fn default() -> Self {
        let bin_hz = SR as f32 / KEY_N as f32;
        let hann = |n: usize| (0..n).map(|i| 0.5 * (1.0 - (2.0 * PI * i as f32 / (n - 1) as f32).cos())).collect();
        Self {
            pending: Vec::new(),
            samples: 0,
            window: hann(FFT_N),
            key_window: hann(KEY_N),
            chroma_bins: ((65.0 / bin_hz).ceil() as usize..(2000.0 / bin_hz) as usize)
                .map(|b| {
                    let midi = 69.0 + 12.0 * (b as f32 * bin_hz / 440.0).log2();
                    (b, (midi.round() as i32).rem_euclid(12) as usize)
                })
                .collect(),
            prev: vec![0.0; FFT_N / 2],
            re: Vec::new(),
            im: Vec::new(),
            env: Vec::new(),
            flux: Vec::new(),
            low: Vec::new(),
            vox: Vec::new(),
            chroma: [0.0; 12],
        }
    }
}

impl Analyzer {
    fn push(&mut self, pcm: &[f32]) {
        self.samples += pcm.len();
        self.pending.extend_from_slice(pcm);
        let mut at = 0;
        while self.pending.len() - at >= KEY_N {
            self.frame(at);
            at += HOP;
        }
        self.pending.drain(..at);
    }

    fn frame(&mut self, at: usize) {
        // Onset flux over ~50 Hz..5 kHz.
        let bin_hz = SR as f32 / FFT_N as f32;
        let (flux_lo, flux_hi) = ((50.0 / bin_hz) as usize, (5000.0 / bin_hz) as usize);
        let (voice_lo, voice_hi) = ((VOICE_HZ.0 / bin_hz) as usize, (VOICE_HZ.1 / bin_hz) as usize);
        let (full_lo, full_hi) = ((FULL_HZ.0 / bin_hz) as usize, (FULL_HZ.1 / bin_hz) as usize);
        let seg = &self.pending[at..at + FFT_N];
        let rms = (seg.iter().map(|s| s * s).sum::<f32>() / FFT_N as f32).sqrt();
        self.env.push(rms);
        load(&mut self.re, &mut self.im, seg, &self.window);
        fft(&mut self.re, &mut self.im);
        let (mut fl, mut low) = (0.0f32, 0.0f32);
        let (mut voice_p, mut full_p, mut voice_ln, mut voice_lin) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for b in 0..FFT_N / 2 {
            let power = self.re[b] * self.re[b] + self.im[b] * self.im[b];
            let mag = (1.0 + 20.0 * power.sqrt()).ln();
            if (flux_lo..flux_hi).contains(&b) {
                fl += (mag - self.prev[b]).max(0.0);
            }
            if (2..8).contains(&b) {
                low += (mag - self.prev[b]).max(0.0);
            }
            if (voice_lo..voice_hi).contains(&b) {
                voice_p += power;
                voice_ln += (mag + 1e-3).ln();
                voice_lin += mag + 1e-3;
            }
            if (full_lo..full_hi).contains(&b) {
                full_p += power;
            }
            self.prev[b] = mag;
        }
        // Tonal = the voice band is peaky (flatness well below 1); noise and drums are flat.
        let n = (voice_hi - voice_lo).max(1) as f32;
        let tonal = (1.0 - (voice_ln / n).exp() / (voice_lin / n).max(1e-9)).clamp(0.0, 1.0);
        self.vox.push(if full_p > 1e-9 { (voice_p / full_p).min(1.0) * tonal } else { 0.0 });
        self.flux.push(fl);
        self.low.push(low);
        if (self.flux.len() - 1) % KEY_EVERY == 0 && rms > 0.01 && self.pending.len() >= at + KEY_N {
            load(&mut self.re, &mut self.im, &self.pending[at..at + KEY_N], &self.key_window);
            fft(&mut self.re, &mut self.im);
            for &(b, pc) in &self.chroma_bins {
                // Between magnitude and its log: loud partials lead without drowning the rest.
                self.chroma[pc] += (self.re[b] * self.re[b] + self.im[b] * self.im[b]).powf(0.25) as f64;
            }
        }
    }

    fn finish(mut self) -> Option<SongDna> {
        // The last frames, where the long window no longer fits.
        for at in (0..self.pending.len().saturating_sub(FFT_N)).step_by(HOP) {
            self.frame(at);
        }
        self.describe()
    }

    fn describe(&self) -> Option<SongDna> {
        let dur = self.samples as f64 / SR as f64;
        let (env, flux) = (&self.env, &self.flux);
        let frames = env.len();
        // --- Envelope: intro and outro --------------------------------------------------
        let smooth = smooth_env(env, 10);
        let mut sorted: Vec<f32> = smooth.iter().copied().filter(|v| *v > 1e-4).collect();
        if sorted.len() < 50 {
            return None;
        }
        sorted.sort_by(|a, b| a.total_cmp(b));
        let body = sorted[sorted.len() * 3 / 4];
        let at = |i: usize| i as f64 * HOP_SEC;
        let audible = body * 0.10;
        let first = smooth.iter().position(|v| *v >= audible).unwrap_or(0);
        let last = smooth.iter().rposition(|v| *v >= audible).unwrap_or(frames - 1);
        let full_in = smooth[first..]
            .iter()
            .position(|v| *v >= body * 0.55)
            .map_or(first, |p| first + p);
        let full_out = smooth[..=last]
            .iter()
            .rposition(|v| *v >= body * 0.60)
            .unwrap_or(last);
        let lead_in = at(first);
        let music_end = (at(last) + 0.25).min(dur);

        // --- Tempo and beat grid --------------------------------------------------------
        let (bpm, beats, conf) = beat_grid(flux, first, last);

        let downbeat_offset = self.downbeat(&beats);

        // --- Energy and vocals per segment ----------------------------------------------
        let segs = frames.div_ceil(SEG_HOPS);
        let (mut energy, mut vocal) = (Vec::with_capacity(segs), Vec::with_capacity(segs));
        for k in 0..segs {
            let r = k * SEG_HOPS..((k + 1) * SEG_HOPS).min(frames);
            let w: f32 = env[r.clone()].iter().sum();
            energy.push(w / r.len() as f32);
            let v = if w > 1e-6 {
                env[r.clone()].iter().zip(&self.vox[r]).map(|(e, v)| e * v).sum::<f32>() / w
            } else {
                0.0
            };
            vocal.push(v);
        }
        let loud = p90(&energy);
        for e in &mut energy {
            *e = (*e / loud).min(1.5);
        }
        let phrases = phrase_points(&beats, downbeat_offset, &energy);
        let drive = drive(flux, &beats);

        Some(SongDna {
            version: DNA_VERSION,
            dur,
            bpm,
            beats,
            downbeat_offset,
            beat_conf: conf,
            lead_in,
            intro_ramp: (at(full_in) - lead_in).max(0.0),
            music_end,
            outro_start: at(full_out).min(music_end),
            key: detect_key(&self.chroma),
            energy,
            vocal,
            phrases,
            drive,
        })
    }

    /// Which beat of four most likely starts the bar: the bass tends to land there. (Right
    /// about twice as often as a guess; a wrong one still lands on a beat.)
    fn downbeat(&self, beats: &[f64]) -> Option<usize> {
        if beats.len() < 32 {
            return None;
        }
        let mut low = [0.0f32; 4];
        for (i, t) in beats.iter().enumerate() {
            let f = ((t - ONSET_DELAY) / HOP_SEC).round().max(0.0) as usize;
            low[i % 4] += (f.saturating_sub(1)..=f + 1).filter_map(|f| self.low.get(f)).fold(0.0, |m: f32, v| m.max(*v));
        }
        let mut order = [0, 1, 2, 3];
        order.sort_by(|a, b| low[*b].total_cmp(&low[*a]));
        (low[order[0]] > low[order[1]] * 1.02).then_some(order[0])
    }
}

fn load(re: &mut Vec<f32>, im: &mut Vec<f32>, pcm: &[f32], window: &[f32]) {
    re.clear();
    re.extend(pcm.iter().zip(window).map(|(x, w)| x * w));
    im.clear();
    im.resize(pcm.len(), 0.0);
}

fn smooth_env(env: &[f32], half: usize) -> Vec<f32> {
    let n = env.len();
    let mut pre = vec![0.0f64; n + 1];
    for i in 0..n {
        pre[i + 1] = pre[i] + env[i] as f64;
    }
    (0..n)
        .map(|i| {
            let (a, b) = (i.saturating_sub(half), (i + half + 1).min(n));
            ((pre[b] - pre[a]) / (b - a) as f64) as f32
        })
        .collect()
}

/// The 90th percentile of the non-silent values (1.0 when there are none): a song's loud level.
fn p90(v: &[f32]) -> f32 {
    let mut s: Vec<f32> = v.iter().copied().filter(|x| *x > 1e-4).collect();
    if s.is_empty() {
        return 1.0;
    }
    s.sort_by(f32::total_cmp);
    s[s.len() * 9 / 10]
}

/// See [`SongDna::drive`].
fn drive(flux: &[f32], beats: &[f64]) -> Option<f32> {
    let on = |t: f64| {
        let i = ((t - ONSET_DELAY) / HOP_SEC).round() as usize;
        flux.get(i.saturating_sub(1)..(i + 2).min(flux.len())).map(|near| near.iter().copied().fold(0.0, f32::max))
    };
    let mean = flux.iter().sum::<f32>() / flux.len().max(1) as f32;
    let hits: Vec<f32> = beats.iter().filter_map(|t| on(*t)).collect();
    (mean > 1e-6 && !hits.is_empty()).then(|| hits.iter().sum::<f32>() / hits.len() as f32 / mean)
}

/// Phrase starts: every 8 bars from the first downbeat, each moved by up to a bar to the bar
/// where the energy changes most (phrases tend to start where the level steps up or down).
fn phrase_points(beats: &[f64], offset: Option<usize>, energy: &[f32]) -> Vec<f64> {
    let Some(o) = offset else { return Vec::new() };
    let downs: Vec<f64> = beats.iter().skip(o % 4).step_by(4).copied().collect();
    if downs.len() < 2 || downs[1] <= downs[0] {
        return Vec::new();
    }
    let bar = downs[1] - downs[0];
    let change = |j: usize| -> f32 {
        let t = downs[j];
        (seg_mean(energy, t, t + bar) - seg_mean(energy, t - bar, t)).abs()
    };
    (0..downs.len())
        .step_by(8)
        .map(|k| {
            let score = |j: usize| change(j) - 0.02 * j.abs_diff(k) as f32;
            let best = (k.saturating_sub(1)..=(k + 1).min(downs.len() - 1))
                .max_by(|x, y| score(*x).total_cmp(&score(*y)))
                .unwrap_or(k);
            downs[best]
        })
        .collect()
}

/// Returns (bpm, beat times, confidence 0..1).
fn beat_grid(flux: &[f32], first: usize, last: usize) -> (Option<f64>, Vec<f64>, f32) {
    if last <= first + 400 {
        return (None, Vec::new(), 0.0);
    }
    let seg = &flux[first..=last.min(flux.len() - 1)];
    let mean = seg.iter().sum::<f32>() / seg.len() as f32;
    let f: Vec<f32> = seg.iter().map(|v| (v - mean * 1.1).max(0.0)).collect();
    let at = |t: f64| -> f32 {
        // Linear interpolation of flux at a fractional frame.
        let i = t.floor();
        if i < 0.0 || i as usize + 1 >= f.len() {
            return 0.0;
        }
        let fr = (t - i) as f32;
        f[i as usize] * (1.0 - fr) + f[i as usize + 1] * fr
    };
    // Comb score of a tempo (period in frames) at its best phase.
    let comb = |period: f64| -> (f32, f64) {
        let mut best = (0.0f32, 0.0f64);
        let steps = (period * 6.0).ceil() as usize;
        for s in 0..steps {
            let phase = period * s as f64 / steps as f64;
            let mut sum = 0.0f32;
            let mut k = 0.0;
            while phase + k * period < f.len() as f64 - 1.0 {
                sum += at(phase + k * period);
                k += 1.0;
            }
            let score = sum / k.max(1.0) as f32;
            if score > best.0 {
                best = (score, phase);
            }
        }
        best
    };
    let mut best = (0.0f32, 0.0f64, 0.0f64);
    let mut sum_scores = 0.0f32;
    let mut count = 0;
    let mut bpm = 68.0;
    while bpm <= 180.0 {
        let period = 60.0 / bpm / HOP_SEC;
        let (s, p) = comb(period);
        // Mild prior toward common tempos so half/double ties resolve sensibly.
        let s = s * (1.0 - (((bpm - 120.0) / 120.0) as f32).powi(2) * 0.1);
        sum_scores += s;
        count += 1;
        if s > best.0 {
            best = (s, bpm, p);
        }
        bpm += 1.0;
    }
    if best.0 <= 1e-4 {
        return (None, Vec::new(), 0.0);
    }
    // Refine around the winner on a fine grid.
    let mut fine = (0.0f32, best.1, best.2);
    let mut b = best.1 - 1.0;
    while b <= best.1 + 1.0 {
        let (s, p) = comb(60.0 / b / HOP_SEC);
        if s > fine.0 {
            fine = (s, b, p);
        }
        b += 0.02;
    }
    let avg = sum_scores / count.max(1) as f32;
    let conf = ((fine.0 / avg.max(1e-6) - 1.0) / 1.5).clamp(0.0, 1.0);
    let period = 60.0 / fine.1 / HOP_SEC;
    let mut grid = Vec::new();
    let mut k = 0.0;
    while fine.2 + k * period < f.len() as f64 {
        grid.push(fine.2 + k * period);
        k += 1.0;
    }
    // Follow slow tempo drift: re-fit each block of 8 beats around the global grid, so the
    // beat times stay accurate at the very end of the song, where the crossfade happens.
    let mut beats = Vec::with_capacity(grid.len());
    for block in grid.chunks(8) {
        let mut best_shift = (f32::MIN, 0.0f64);
        let mut shift = -period * 0.3;
        while shift <= period * 0.3 {
            let score: f32 = block.iter().map(|t| at(t + shift)).sum();
            // Prefer small corrections when scores tie.
            let score = score - (shift.abs() / period) as f32 * 0.02 * block.len() as f32 * mean;
            if score > best_shift.0 {
                best_shift = (score, shift);
            }
            shift += 0.1;
        }
        for t in block {
            beats.push((first as f64 + t + best_shift.1) * HOP_SEC + ONSET_DELAY);
        }
    }
    (Some(fine.1), beats, conf)
}

fn detect_key(chroma: &[f64; 12]) -> Option<(u8, bool)> {
    const MAJOR: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
    const MINOR: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
    let total: f64 = chroma.iter().sum();
    if total <= 0.0 {
        return None;
    }
    let corr = |profile: &[f64; 12], tonic: usize| -> f64 {
        let xs: Vec<f64> = (0..12).map(|i| chroma[(i + tonic) % 12]).collect();
        let (mx, my) = (xs.iter().sum::<f64>() / 12.0, profile.iter().sum::<f64>() / 12.0);
        let (mut num, mut dx, mut dy) = (0.0, 0.0, 0.0);
        for i in 0..12 {
            num += (xs[i] - mx) * (profile[i] - my);
            dx += (xs[i] - mx).powi(2);
            dy += (profile[i] - my).powi(2);
        }
        num / (dx * dy).sqrt().max(1e-12)
    };
    let mut best = (f64::MIN, 0u8, false);
    for t in 0..12 {
        for (minor, prof) in [(false, &MAJOR), (true, &MINOR)] {
            let c = corr(prof, t);
            if c > best.0 {
                best = (c, t as u8, minor);
            }
        }
    }
    (best.0 > 0.25).then_some((best.1, best.2))
}

/// How alike two songs sound, 0..=1: tempo (double and half time count as the same), key,
/// average loudness and vocal presence. Missing parts count as neutral.
pub fn similarity(a: &SongDna, b: &SongDna) -> f32 {
    let tempo = match fold_ratio(a, b) {
        // Within about 3% is the same tempo; the score falls to zero at about 18% off.
        Some(r) => (1.0 - (r.ln().abs() - 0.03) / 0.15).clamp(0.0, 1.0) as f32,
        None => 0.5,
    };
    let key = key_compat(a.key, b.key);
    let mean = |v: &[f32]| if v.is_empty() { None } else { Some(v.iter().sum::<f32>() / v.len() as f32) };
    let close = |x: Option<f32>, y: Option<f32>, span: f32| match (x, y) {
        (Some(x), Some(y)) => (1.0 - (x - y).abs() / span).clamp(0.0, 1.0),
        _ => 0.5,
    };
    let energy = close(mean(&a.energy), mean(&b.energy), 0.6);
    let vocal = close(mean(&a.vocal), mean(&b.vocal), 0.4);
    0.35 * tempo + 0.25 * key + 0.25 * energy + 0.15 * vocal
}

/// 1.0 = same key / relative / neighbouring on the circle of fifths, 0.0 = clash.
pub fn key_compat(a: Option<(u8, bool)>, b: Option<(u8, bool)>) -> f32 {
    let (Some((ta, ma)), Some((tb, mb))) = (a, b) else {
        return 0.6; // unknown: assume it is fine
    };
    // Put both on the major wheel (a minor key shares notes with the major 3 semitones up).
    let ra = if ma { (ta + 3) % 12 } else { ta } as i32;
    let rb = if mb { (tb + 3) % 12 } else { tb } as i32;
    let d = (ra - rb).rem_euclid(12);
    match d {
        0 => 1.0,
        5 | 7 => 0.85,
        2 | 10 => 0.45,
        _ => 0.15,
    }
}

// ---------------------------------------------------------------------------------------
// Store: DNA analyzed on background threads, shared with the UI thread.

#[derive(Clone, Default)]
pub struct Store {
    done: Arc<Mutex<HashMap<String, Option<Arc<SongDna>>>>>,
    busy: Arc<Mutex<HashSet<String>>>,
}

impl Store {
    /// The song's DNA once it has been analyzed; starts the analysis the first time.
    pub fn get(&self, dir: &Path, filename: &str) -> Option<Arc<SongDna>> {
        if let Some(found) = self.done.lock().ok()?.get(filename) {
            return found.clone();
        }
        let mut busy = self.busy.lock().ok()?;
        if busy.len() < 2 && busy.insert(filename.to_string()) {
            let (store, dir, name) = (self.clone(), dir.to_path_buf(), filename.to_string());
            thread::spawn(move || {
                let dna = load_or_analyze(&dir, &name).map(Arc::new);
                if let Ok(mut d) = store.done.lock() {
                    d.insert(name.clone(), dna);
                }
                if let Ok(mut b) = store.busy.lock() {
                    b.remove(&name);
                }
            });
        }
        None
    }

    /// True when the song was analyzed (or failed to be); false while still working.
    pub fn settled(&self, filename: &str) -> bool {
        self.done.lock().is_ok_and(|d| d.contains_key(filename))
    }
}

// ---------------------------------------------------------------------------------------
// Planner

#[derive(Debug, Clone, PartialEq)]
pub struct Transition {
    /// Position in the outgoing song (media seconds) where the incoming one starts.
    pub fire_at: f64,
    /// Length of the overlap in media seconds.
    pub overlap: f64,
    /// Where in the incoming song to start.
    pub b_start: f64,
    /// Beatmatch: (outgoing BPM, incoming BPM folded next to it). Both songs are time-stretched
    /// onto a shared tempo that glides from the first to the second over the overlap.
    pub tempo: Option<(f64, f64)>,
    /// Swap the bass between the songs (incoming bass held back, then handed over).
    pub bass_swap: bool,
    pub note: String,
    /// The style the mix was planned as (a plain fade or a bass swap from `plan`).
    pub style: Style,
    /// Gain and filter automation over the overlap, for the styles that need more than a fade.
    pub auto: Automation,
}

/// What a style does over the overlap beyond the bass handover: curves are in overlap time
/// (0..1) and empty curves mean the style's default.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Automation {
    /// Outgoing gain (empty = equal-power fade out).
    pub out_gain: Curve,
    /// Incoming gain (empty = equal-power fade in).
    pub in_gain: Curve,
    /// Outgoing high-pass cutoff in Hz (empty = none).
    pub out_hp: Curve,
    /// Incoming low-pass cutoff in Hz (empty = none).
    pub in_lp: Curve,
    /// Echo out: the outgoing song's last beat keeps repeating under the incoming one.
    pub echo: Option<Echo>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Echo {
    /// Repeat time in song seconds (one beat).
    pub delay: f64,
    /// How much of each repeat is fed back into the next (0..1).
    pub feedback: f32,
}

/// `secs` is the user's crossfade length (like Spotify's slider); `smart` lets the songs'
/// DNA shorten it, snap it to the beat and skip silent intros.
/// `beatmatch` additionally lets it change the songs' tempo (up to ~10 %) so they lock together.
pub fn plan(
    a_dur: f64,
    a: Option<&SongDna>,
    b: Option<&SongDna>,
    secs: f64,
    smart: bool,
    beatmatch: bool,
) -> Transition {
    let plain = |note: &str| {
        let l = secs.min(a_dur / 3.0).max(0.5);
        Transition {
            fire_at: (a_dur - l).max(0.0),
            overlap: l,
            b_start: 0.0,
            tempo: None,
            bass_swap: false,
            note: note.into(),
            style: Style::Crossfade,
            auto: Automation::default(),
        }
    };
    let (true, Some(a), Some(b)) = (smart, a, b) else {
        return plain("plain");
    };
    let end_a = a.music_end.min(a_dur).max(a_dur * 0.5);
    let mut l = secs.min(end_a / 3.0);
    let mut why = Vec::new();

    // Tempo: fold half/double time, then see how close the songs are.
    let tempo = match (a.bpm, b.bpm) {
        (Some(x), Some(y)) if a.beat_conf >= 0.25 && b.beat_conf >= 0.25 => {
            let mut r = y / x;
            while r > 1.41 {
                r /= 2.0;
            }
            while r < 0.707 {
                r *= 2.0;
            }
            Some(r)
        }
        _ => None,
    };
    let diff = tempo.map(|r| (r - 1.0).abs());
    let matched = diff.is_some_and(|d| d <= if beatmatch { 0.10 } else { 0.06 });
    let mut tempo_sync = None;
    let mut bass_swap = false;
    let kc = key_compat(a.key, b.key);
    if !matched {
        l = l.min(if diff.is_some() { 4.0 } else { 5.0 });
        why.push("tempos differ: short mix");
    }
    if kc < 0.3 {
        l = l.min((secs * 0.6).max(4.0));
        why.push("keys clash: shorter mix");
    }
    // Two full-level songs on top of each other only work when they lock together.
    if !(matched && kc >= 0.45) && b.intro_ramp < 0.5 && a.outro_len() < 0.5 {
        l = l.min(3.0);
        why.push("hard in, hard out");
    }
    l = l.max(1.0).min(secs.max(1.0));

    let mut fire = end_a - l;
    let mut b_start = (b.lead_in - 0.05).max(0.0);
    if matched && !a.beats.is_empty() && !b.beats.is_empty() {
        // Land the incoming song's first beat on one of the outgoing song's beats.
        let beat_a = a.bpm.map_or(0.5, |x| 60.0 / x);
        let near = |beats: &[f64], t: f64| -> usize {
            beats
                .iter()
                .enumerate()
                .min_by(|x, y| (x.1 - t).abs().total_cmp(&(y.1 - t).abs()))
                .map_or(0, |(i, _)| i)
        };
        let mut ia = near(&a.beats, fire);
        // Prefer a bar line within one bar of the target.
        if let Some(k) = (0..4).filter_map(|d| ia.checked_sub(d)).find(|&i| a.is_downbeat(i)) {
            if a.beats[ia] - a.beats[k] < beat_a * 3.5 {
                ia = k;
            }
        }
        let first_b = b.beats.iter().position(|t| *t >= b.lead_in - 0.1).unwrap_or(0);
        let ib = (first_b..(first_b + 8).min(b.beats.len()))
            .find(|&i| b.is_downbeat(i))
            .unwrap_or(first_b);
        if a.beats[ia] > l * 0.5 && ib < b.beats.len() {
            fire = a.beats[ia];
            b_start = b.beats[ib];
            // Two grids that are not exactly the same tempo drift apart; keep the overlap
            // short enough that the drift stays under ~50 ms.
            let d = diff.unwrap_or(0.0);
            if beatmatch {
                // Both songs run at one tempo that glides from A's to B's, so they stay locked.
                bass_swap = true;
                if let (Some(x), Some(r)) = (a.bpm, tempo) {
                    if d > 0.004 {
                        tempo_sync = Some((x, x * r));
                        why.push("tempo-synced");
                    }
                }
            } else if d > 0.001 {
                l = l.min((0.05 / d).max(2.0));
            }
            why.push("beat-matched");
        }
    }
    // The fade has to fit before the song ends.
    let overlap = l.min((a_dur - fire).max(0.5));
    Transition {
        fire_at: fire.max(0.0),
        overlap,
        b_start,
        tempo: tempo_sync,
        bass_swap,
        note: why.join(", "),
        style: if bass_swap { Style::BassSwap } else { Style::Crossfade },
        auto: Automation::default(),
    }
}

/// The transition for one pair, in order of precedence: the user's own transition for the
/// pair (`custom`), the AI planner when `ai` is on and both songs have DNA, else `plan`.
/// With `ai` off and no custom transition this is exactly `plan`.
pub fn plan_pair(
    a_dur: f64,
    a: Option<&SongDna>,
    b: Option<&SongDna>,
    secs: f64,
    smart: bool,
    beatmatch: bool,
    ai: bool,
    custom: Option<&CustomTransition>,
) -> Transition {
    if let Some(t) = custom {
        return from_custom(t, a_dur, a, b, beatmatch);
    }
    if let (true, Some(a), Some(b)) = (ai, a, b) {
        return ai_plan(a_dur, a, b, secs, beatmatch);
    }
    plan(a_dur, a, b, secs, smart, beatmatch)
}

/// The user's transition for a pair. Its times are used as they are; the style supplies the
/// automation unless the user drew their own gain curves. `Auto` lets the DNA pick the style.
pub fn from_custom(t: &CustomTransition, a_dur: f64, a: Option<&SongDna>, b: Option<&SongDna>, beatmatch: bool) -> Transition {
    let style = match (t.style, a, b) {
        (Style::Auto, Some(a), Some(b)) => pick(&facts(a, b, beatmatch), beatmatch, beat_sync(a, b)),
        (Style::Auto, _, _) => Style::Crossfade,
        (s, _, _) => s,
    };
    let fire = t.out_at.max(0.0);
    let room = if a_dur > 0.0 { (a_dur - fire).max(0.5) } else { f64::INFINITY };
    let overlap = if style == Style::Cut { 0.0 } else { t.length.max(0.0).min(room) };
    // The two songs share a tempo only when the user asked for it and both tempos are known.
    let tempo = match (t.beatmatch, a, b) {
        (true, Some(a), Some(b)) => match (a.bpm, b.bpm, fold_ratio(a, b)) {
            (Some(x), Some(_), Some(r)) if (r - 1.0).abs() > 0.004 => Some((x, x * r)),
            _ => None,
        },
        _ => None,
    };
    let bass_swap = style == Style::BassSwap || (tempo.is_some() && style == Style::Crossfade);
    let mut auto = automation(style, overlap, beat_of(a));
    if !t.out_gain.0.is_empty() {
        auto.out_gain = t.out_gain.clone();
    }
    if !t.in_gain.0.is_empty() {
        auto.in_gain = t.in_gain.clone();
    }
    Transition {
        fire_at: fire,
        overlap,
        b_start: t.in_at.max(0.0),
        tempo,
        bass_swap,
        note: format!("Custom: {}", style.label()),
        style,
        auto,
    }
}

fn beat_of(a: Option<&SongDna>) -> f64 {
    a.and_then(|a| a.bpm).map_or(0.5, |bpm| 60.0 / bpm)
}

fn beat_sync(a: &SongDna, b: &SongDna) -> bool {
    !a.beats.is_empty() && !b.beats.is_empty()
}

/// The tempo ratio of `b` against `a`, folded so half and double time count as the same.
fn fold_ratio(a: &SongDna, b: &SongDna) -> Option<f64> {
    match (a.bpm, b.bpm) {
        (Some(x), Some(y)) if a.beat_conf >= 0.25 && b.beat_conf >= 0.25 => {
            let mut r = y / x;
            while r > 1.41 {
                r /= 2.0;
            }
            while r < 0.707 {
                r *= 2.0;
            }
            Some(r)
        }
        _ => None,
    }
}

/// The signals the style rules read, all from the two songs' DNA.
struct Facts {
    /// Beat-matchable: tempos within the beatmatch tolerance.
    matched: bool,
    /// Tempos too far apart to match by stretching.
    clash: bool,
    /// Key compatibility, 0..1 (see `key_compat`).
    kc: f32,
    /// The outgoing song stops at full level, with no fade.
    abrupt: bool,
    /// The incoming song starts at full level.
    hard_in: bool,
    /// The incoming song's first bars are loud.
    hot_in: bool,
    /// A long fade-out or a long fade-in: the mix should be slow and filtered.
    ambient: bool,
    /// The outgoing song ends loud on a bar line.
    strong_end: bool,
    beats: bool,
}

fn facts(a: &SongDna, b: &SongDna, beatmatch: bool) -> Facts {
    let ratio = fold_ratio(a, b);
    let end = a.music_end;
    let tol = if beatmatch { 0.10 } else { 0.06 };
    let loud_end = a.energy_between(end - 2.0, end) >= 0.6;
    Facts {
        matched: ratio.is_some_and(|r| (r - 1.0).abs() <= tol),
        clash: ratio.is_some_and(|r| (r - 1.0).abs() > 0.12),
        kc: key_compat(a.key, b.key),
        abrupt: a.outro_len() < 0.5 && loud_end,
        hard_in: b.intro_ramp < 0.5,
        hot_in: b.energy_between(b.lead_in, b.lead_in + 4.0) >= 0.75,
        ambient: a.outro_len() >= 6.0 || b.intro_ramp >= 4.0,
        strong_end: loud_end && ends_on_bar(a),
        beats: beat_sync(a, b),
    }
}

/// The style rules, first match wins:
/// Cut (abrupt ending at full level into a hard start), Rise (a loud hard start),
/// FilterSweep (long ambient fade), BassSwap (matched tempo and key), EchoOut (tempos or
/// keys clash, or the outgoing ends loud on a bar), else a plain Crossfade.
fn pick(f: &Facts, beatmatch: bool, beats: bool) -> Style {
    if f.abrupt && f.hard_in {
        Style::Cut
    } else if f.hard_in && f.hot_in {
        Style::Rise
    } else if f.ambient {
        Style::FilterSweep
    } else if beatmatch && f.matched && f.kc >= 0.45 && beats {
        Style::BassSwap
    } else if f.clash || f.kc < 0.3 || f.strong_end {
        Style::EchoOut
    } else {
        Style::Crossfade
    }
}

/// Whether the outgoing song's last beat is a bar line.
fn ends_on_bar(a: &SongDna) -> bool {
    let end = a.music_end;
    a.beats
        .iter()
        .enumerate()
        .min_by(|x, y| (x.1 - end).abs().total_cmp(&(y.1 - end).abs()))
        .is_some_and(|(i, t)| a.is_downbeat(i) && (t - end).abs() < a.bar() / 4.0)
}

/// The bar line nearest `t` (within half a bar), preferring a phrase start within a bar.
fn snap_bar(a: &SongDna, t: f64) -> f64 {
    let bar = a.bar();
    let near = a
        .downbeats()
        .into_iter()
        .filter(|d| (d - t).abs() <= bar / 2.0)
        .min_by(|x, y| (x - t).abs().total_cmp(&(y - t).abs()));
    let Some(best) = near else { return t };
    a.phrases
        .iter()
        .copied()
        .filter(|p| (p - t).abs() <= bar)
        .min_by(|x, y| (x - t).abs().total_cmp(&(y - t).abs()))
        .unwrap_or(best)
}

/// The first bar line of the incoming song at or after its lead-in (within 8 beats), as the
/// classic planner picks it.
fn first_bar(b: &SongDna) -> f64 {
    if b.beats.is_empty() {
        return (b.lead_in - 0.05).max(0.0);
    }
    let first = b.beats.iter().position(|t| *t >= b.lead_in - 0.1).unwrap_or(0);
    let i = (first..(first + 8).min(b.beats.len())).find(|&i| b.is_downbeat(i)).unwrap_or(first);
    b.beats[i]
}

/// How much the two songs' voices sit on top of each other over the overlap (0..1).
fn vocal_clash(a: &SongDna, fire: f64, b: &SongDna, start: f64, ov: f64) -> f32 {
    let n = ((ov / SEG_SEC).ceil() as usize).max(1);
    (0..n)
        .map(|k| {
            let t = k as f64 * SEG_SEC;
            a.vocal_between(fire + t, fire + t + SEG_SEC).min(b.vocal_between(start + t, start + t + SEG_SEC))
        })
        .sum::<f32>()
        / n as f32
}

/// The automation a style needs over an overlap of `ov` seconds at tempo `beat` seconds.
fn automation(style: Style, ov: f64, beat: f64) -> Automation {
    let ov = ov.max(0.5);
    match style {
        Style::EchoOut => Automation {
            // The dry signal is gone within a beat; the echo of its last beat carries on.
            out_gain: Curve(vec![(0.0, 1.0), ((beat / ov).clamp(0.02, 0.3) as f32, 0.0), (1.0, 0.0)]),
            in_gain: Curve(vec![(0.0, 0.0), (0.35, 0.2), (1.0, 1.0)]),
            echo: Some(Echo { delay: beat.clamp(0.2, 1.5), feedback: 0.55 }),
            ..Automation::default()
        },
        Style::FilterSweep => Automation {
            out_hp: Curve(vec![(0.0, 30.0), (0.7, 1500.0), (1.0, 4000.0)]),
            in_lp: Curve(vec![(0.0, 400.0), (0.5, 2500.0), (1.0, 20000.0)]),
            ..Automation::default()
        },
        Style::Rise => Automation {
            // The outgoing song builds (thins out and swells); the incoming drops in at the end.
            out_gain: Curve(vec![(0.0, 1.0), (0.9, 1.15), (0.96, 0.0), (1.0, 0.0)]),
            out_hp: Curve(vec![(0.0, 40.0), (1.0, 2000.0)]),
            in_gain: Curve(vec![(0.0, 0.0), (0.96, 0.0), (1.0, 1.0)]),
            ..Automation::default()
        },
        _ => Automation::default(),
    }
}

/// The AI planner: picks the style from both songs' DNA, then the points to mix at. The
/// classic planner's timing is the starting point; mixes are placed on bar lines and phrase
/// starts, and moved so that the two songs' voices never sing over each other.
pub fn ai_plan(a_dur: f64, a: &SongDna, b: &SongDna, secs: f64, beatmatch: bool) -> Transition {
    let base = plan(a_dur, Some(a), Some(b), secs, true, beatmatch);
    let f = facts(a, b, beatmatch);
    let mut style = pick(&f, beatmatch, f.beats);
    let beat_a = beat_of(Some(a));
    let end = a.music_end.min(a_dur);
    let b_down = first_bar(b);
    let mut ov = match style {
        Style::Cut => 0.0,
        Style::Rise => (8.0 * beat_a).clamp(2.0, 8.0).min(b_down),
        Style::EchoOut => (8.0 * beat_a).clamp(2.0, secs.max(2.0)),
        Style::FilterSweep => secs.max(3.0),
        _ => base.overlap,
    };
    if style == Style::Rise && ov < 1.0 {
        // Not enough of the incoming song before its first bar line to build into.
        style = Style::Crossfade;
        ov = base.overlap;
    }
    let (mut fire, mut b_start) = match style {
        Style::Cut => {
            let last = a.downbeats().into_iter().filter(|d| *d <= end).last().unwrap_or(end);
            (last, b_down)
        }
        Style::Rise => (snap_bar(a, end - ov), b_down - ov),
        _ => (snap_bar(a, end - ov), b_down),
    };
    fire = fire.clamp(0.0, (a_dur - ov).max(0.0));
    let mut note_vocals = false;
    let refinable = !matches!(style, Style::Cut | Style::Rise);
    if refinable && ov > 0.0 && !a.vocal.is_empty() && !b.vocal.is_empty() && vocal_clash(a, fire, b, b_start, ov) > 0.15 {
        // Try the bar lines around the outgoing end, and the incoming song's bar lines after
        // its lead-in, and keep the pair where the voices overlap least (nearest the plan).
        let fires: Vec<f64> = a
            .downbeats()
            .into_iter()
            .filter(|t| *t >= (end - ov - 24.0).max(0.0) && *t <= end && *t + ov <= a_dur)
            .collect();
        let starts: Vec<f64> = b.downbeats().into_iter().filter(|t| *t >= b_down && *t <= b_down + 24.0).collect();
        let mut best = (vocal_clash(a, fire, b, b_start, ov), fire, b_start, f64::MAX);
        for &fc in &fires {
            for &sc in &starts {
                let c = vocal_clash(a, fc, b, sc, ov);
                let d = (fc - fire).abs() + 0.1 * (sc - b_start).abs();
                if c < best.0 - 0.01 || (c <= best.0 + 0.01 && d < best.3) {
                    best = (c, fc, sc, d);
                }
            }
        }
        if best.1 != fire || best.2 != b_start {
            (fire, b_start) = (best.1, best.2);
            note_vocals = true;
        }
        if best.0 > 0.15 {
            // No pair keeps the voices apart: at least keep the vocal overlap brief.
            ov = ov.min(1.5);
            note_vocals = true;
        }
    }

    let tempo = if style == Style::BassSwap { base.tempo } else { None };
    let overlap = if style == Style::Cut { 0.0 } else { ov.min((a_dur - fire).max(0.5)) };
    let bpm = |x: Option<f64>| x.map_or("?".to_string(), |v| format!("{v:.0}"));
    let mut note = match style {
        Style::BassSwap => format!("Bass swap: beat-matched at {}", bpm(a.bpm)),
        Style::EchoOut if f.clash => format!("Echo out: tempos {} → {}", bpm(a.bpm), bpm(b.bpm)),
        Style::EchoOut if f.kc < 0.3 => "Echo out: keys clash".to_string(),
        Style::EchoOut => "Echo out: outgoing ends on the bar".to_string(),
        Style::FilterSweep if a.outro_len() >= 6.0 => "Filter sweep: long outro".to_string(),
        Style::FilterSweep => "Filter sweep: long intro".to_string(),
        Style::Rise => "Rise: builds into the drop".to_string(),
        Style::Cut => "Cut on the bar: abrupt ending, hard start".to_string(),
        _ => base.note.clone(),
    };
    if note_vocals {
        note.push_str(", vocals kept apart");
    }
    Transition {
        fire_at: fire.max(0.0),
        overlap,
        b_start: b_start.max(0.0),
        tempo,
        bass_swap: style == Style::BassSwap,
        note,
        style,
        auto: automation(style, overlap, beat_a),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analyze(pcm: &[f32]) -> Option<SongDna> {
        let mut an = Analyzer::default();
        for piece in pcm.chunks(5000) {
            an.push(piece);
        }
        an.finish()
    }

    /// A click track at `bpm` with a silent head and a fading tail.
    fn clicks(bpm: f64, secs: f64, silent_head: f64, fade_tail: f64) -> Vec<f32> {
        let n = (secs * SR as f64) as usize;
        let mut v = vec![0.0f32; n];
        let period = 60.0 / bpm;
        let mut t = silent_head;
        while t < secs {
            let s = (t * SR as f64) as usize;
            for i in 0..2000.min(n.saturating_sub(s)) {
                let env = (-(i as f32) / 300.0).exp();
                v[s + i] += env * (2.0 * PI * 90.0 * i as f32 / SR as f32).sin() * 0.8
                    + env * (2.0 * PI * 1800.0 * i as f32 / SR as f32).sin() * 0.2;
            }
            t += period;
        }
        for (i, s) in v.iter_mut().enumerate() {
            let tt = i as f64 / SR as f64;
            let tail = ((secs - tt) / fade_tail).clamp(0.0, 1.0) as f32;
            *s *= tail;
        }
        v
    }

    #[test]
    fn finds_tempo_phase_and_silence() {
        let dna = analyze(&clicks(124.0, 60.0, 3.0, 8.0)).unwrap();
        let bpm = dna.bpm.unwrap();
        assert!((bpm - 124.0).abs() < 1.0, "bpm {bpm}");
        assert!((dna.lead_in - 3.0).abs() < 0.3, "lead_in {}", dna.lead_in);
        assert!(dna.outro_len() > 3.0, "outro {}", dna.outro_len());
        // Every detected beat sits on the click grid (3.0 + k * period).
        let period = 60.0 / 124.0;
        let n = dna.beats.len();
        for t in dna.beats.iter().skip(4).take(20).chain(dna.beats[n - 12..n - 4].iter()) {
            let off = ((t - 3.0) / period).rem_euclid(1.0);
            let off = off.min(1.0 - off) * period;
            assert!(off < 0.02, "beat {t} is {off}s off the grid");
        }
    }

    #[test]
    fn plan_lines_up_beats() {
        let a = analyze(&clicks(120.0, 60.0, 0.0, 6.0)).unwrap();
        let b = analyze(&clicks(121.0, 60.0, 2.0, 6.0)).unwrap();
        let t = plan(60.0, Some(&a), Some(&b), 8.0, true, false);
        assert!(t.note.contains("beat-matched"), "{t:?}");
        // fire is on A's grid; b_start on B's grid
        let off_a = (t.fire_at / 0.5).rem_euclid(1.0);
        assert!(off_a.min(1.0 - off_a) * 0.5 < 0.05, "{t:?}");
        assert!(((t.b_start - 2.0) / (60.0 / 121.0)).rem_euclid(1.0) < 0.1
            || ((t.b_start - 2.0) / (60.0 / 121.0)).rem_euclid(1.0) > 0.9, "{t:?}");
        assert!(t.overlap <= 6.01, "{t:?}"); // 0.8% apart: drift limits the overlap
    }

    #[test]
    fn close_tempos_are_synced_not_drift_limited() {
        let a = analyze(&clicks(120.0, 60.0, 0.0, 6.0)).unwrap();
        let b = analyze(&clicks(128.0, 60.0, 2.0, 6.0)).unwrap();
        let t = plan(60.0, Some(&a), Some(&b), 8.0, true, true);
        let (x, y) = t.tempo.expect("tempo sync");
        assert!((x - 120.0).abs() < 1.5 && (y - 128.0).abs() < 2.0, "{t:?}");
        assert!(t.bass_swap && t.overlap > 6.0, "{t:?}");
        // without beatmatch the same pair is a short mix
        let t = plan(60.0, Some(&a), Some(&b), 8.0, true, false);
        assert!(t.tempo.is_none() && t.overlap <= 4.01, "{t:?}");
    }

    #[test]
    fn mismatched_tempos_mix_short() {
        let a = analyze(&clicks(100.0, 60.0, 0.0, 1.0)).unwrap();
        let b = analyze(&clicks(150.0, 60.0, 0.0, 1.0)).unwrap();
        let t = plan(60.0, Some(&a), Some(&b), 10.0, true, true);
        assert!(t.overlap <= 4.01, "{t:?}");
    }

    #[test]
    fn plain_mode_is_a_straight_overlap() {
        let t = plan(200.0, None, None, 6.0, true, true);
        assert_eq!((t.fire_at, t.overlap, t.b_start), (194.0, 6.0, 0.0));
    }

    /// A song without audio: a straight beat grid, steady loud energy, no vocals, a 2 s fade.
    fn song(bpm: Option<f64>, dur: f64) -> SongDna {
        let beats: Vec<f64> = bpm.map_or(Vec::new(), |b| (0usize..).map(|k| k as f64 * 60.0 / b).take_while(|t| *t < dur).collect());
        let segs = (dur / SEG_SEC).ceil() as usize;
        let mut s = SongDna {
            version: DNA_VERSION,
            dur,
            bpm,
            beats,
            downbeat_offset: bpm.map(|_| 0),
            beat_conf: 0.9,
            lead_in: 0.0,
            intro_ramp: 2.0,
            music_end: dur,
            outro_start: dur - 2.0,
            key: Some((0, false)),
            energy: vec![1.0; segs],
            vocal: vec![0.0; segs],
            phrases: Vec::new(),
            drive: None,
        };
        s.phrases = phrase_points(&s.beats, s.downbeat_offset, &s.energy);
        s
    }

    /// Sets a per-segment track to `v` over `from..to` seconds.
    fn span(track: &mut [f32], from: f64, to: f64, v: f32) {
        for (i, x) in track.iter_mut().enumerate() {
            let t = i as f64 * SEG_SEC;
            if t >= from && t < to {
                *x = v;
            }
        }
    }

    #[test]
    fn matched_tempo_and_key_bass_swap() {
        let (a, b) = (song(Some(120.0), 60.0), song(Some(122.0), 60.0));
        let t = ai_plan(60.0, &a, &b, 8.0, true);
        assert_eq!(t.style, Style::BassSwap, "{t:?}");
        assert!(t.bass_swap && t.overlap > 4.0, "{t:?}");
        assert!(t.note.starts_with("Bass swap"), "{}", t.note);
    }

    #[test]
    fn clashing_tempos_echo_out() {
        let (a, b) = (song(Some(92.0), 60.0), song(Some(140.0), 60.0));
        let t = ai_plan(60.0, &a, &b, 8.0, true);
        assert_eq!(t.style, Style::EchoOut, "{t:?}");
        assert!(t.auto.echo.is_some() && t.overlap >= 2.0, "{t:?}");
        assert!(t.note.contains("tempos 92 → 140"), "{}", t.note);
    }

    #[test]
    fn abrupt_end_into_a_hard_start_cuts_on_the_bar() {
        let mut a = song(Some(120.0), 60.0);
        a.outro_start = 59.9; // stops at full level, no fade
        let mut b = song(Some(120.0), 60.0);
        b.intro_ramp = 0.0;
        let t = ai_plan(60.0, &a, &b, 8.0, true);
        assert_eq!(t.style, Style::Cut, "{t:?}");
        assert_eq!(t.overlap, 0.0);
        let bars = t.fire_at / 2.0; // 2 s bars at 120 BPM
        assert!((bars - bars.round()).abs() < 1e-6, "cut on a bar line: {}", t.fire_at);
    }

    #[test]
    fn long_fade_out_gets_a_filter_sweep() {
        let mut a = song(Some(120.0), 60.0);
        a.outro_start = 54.0; // a six-second fade
        let b = song(Some(122.0), 60.0);
        let t = ai_plan(60.0, &a, &b, 8.0, true);
        assert_eq!(t.style, Style::FilterSweep, "{t:?}");
        assert!(!t.auto.out_hp.0.is_empty() && !t.auto.in_lp.0.is_empty(), "{t:?}");
    }

    #[test]
    fn loud_hard_start_rises_into_the_drop() {
        let a = song(Some(120.0), 60.0);
        let mut b = song(Some(120.0), 60.0);
        b.lead_in = 6.0;
        b.intro_ramp = 0.0; // full level from the first bar
        let t = ai_plan(60.0, &a, &b, 8.0, true);
        assert_eq!(t.style, Style::Rise, "{t:?}");
        // The incoming song is cued so its first bar line lands exactly at the end of the overlap.
        assert!((t.b_start + t.overlap - 6.0).abs() < 1e-6, "{t:?}");
        assert!(t.auto.in_gain.0.last().is_some_and(|p| p.1 == 1.0), "{t:?}");
    }

    #[test]
    fn overlap_moves_off_the_voices() {
        // A sings over its last 6 s; B sings over its first 20 s. Same tempo: a beat-matched mix.
        let mut a = song(Some(120.0), 80.0);
        span(&mut a.vocal, 74.0, 80.0, 0.9);
        let mut b = song(Some(120.0), 60.0);
        span(&mut b.vocal, 0.0, 20.0, 0.9);
        let t = ai_plan(80.0, &a, &b, 6.0, true);
        assert!(t.note.contains("vocals kept apart"), "{t:?}");
        assert!(t.fire_at + t.overlap <= 80.0 + 1e-9, "{t:?}");
        let mut x = 0.0;
        while x < t.overlap {
            let va = a.vocal_between(t.fire_at + x, t.fire_at + x + 0.1);
            let vb = b.vocal_between(t.b_start + x, t.b_start + x + 0.1);
            assert!(va.min(vb) < 0.5, "both sing at {x:.1} s into the overlap: {va} {vb} {t:?}");
            x += 0.1;
        }
    }

    #[test]
    fn plan_pair_is_plan_when_nothing_is_on() {
        let (a, b) = (song(Some(120.0), 60.0), song(Some(128.0), 60.0));
        for (secs, smart, beatmatch) in [(8.0, true, true), (6.0, true, false), (4.0, false, true)] {
            let x = plan_pair(60.0, Some(&a), Some(&b), secs, smart, beatmatch, false, None);
            assert_eq!(x, plan(60.0, Some(&a), Some(&b), secs, smart, beatmatch));
        }
        assert_eq!(plan_pair(200.0, None, None, 6.0, true, true, false, None), plan(200.0, None, None, 6.0, true, true));
    }

    #[test]
    fn a_custom_transition_overrides_the_planner() {
        let (a, b) = (song(Some(120.0), 60.0), song(Some(122.0), 60.0));
        let mut t = CustomTransition {
            from: "a.flac".into(),
            to: "b.flac".into(),
            style: Style::EchoOut,
            out_at: 40.0,
            in_at: 3.0,
            length: 5.0,
            out_gain: Curve::default(),
            in_gain: Curve(vec![(0.0, 0.0), (1.0, 1.0)]),
            beatmatch: true,
        };
        // Even with AI on, the user's times win; their curve replaces the style's.
        let x = plan_pair(60.0, Some(&a), Some(&b), 8.0, true, true, true, Some(&t));
        assert_eq!((x.fire_at, x.overlap, x.b_start), (40.0, 5.0, 3.0), "{x:?}");
        assert_eq!(x.style, Style::EchoOut);
        assert!(x.auto.echo.is_some());
        assert_eq!(x.auto.in_gain, t.in_gain);
        assert!(x.note.starts_with("Custom"), "{}", x.note);
        // Without DNA the custom transition still plays its times.
        let plain = plan_pair(60.0, None, None, 8.0, false, false, false, Some(&t));
        assert_eq!((plain.fire_at, plain.overlap, plain.tempo), (40.0, 5.0, None));
        // A cut has no overlap; a beat-matched bass swap shares one tempo.
        t.style = Style::Cut;
        assert_eq!(plan_pair(60.0, None, None, 8.0, false, false, false, Some(&t)).overlap, 0.0);
        t.style = Style::BassSwap;
        let m = plan_pair(60.0, Some(&a), Some(&b), 8.0, true, true, false, Some(&t));
        assert!(m.tempo.is_some() && m.bass_swap, "{m:?}");
    }

    #[test]
    fn phrases_are_every_eight_bars_and_move_to_energy_changes() {
        let beats: Vec<f64> = (0..200).map(|i| i as f64 * 0.5).collect(); // 120 BPM
        // Quiet until 18 s: the nominal phrase start (16 s) is a bar early.
        let energy: Vec<f32> = (0..196).map(|k| if k as f64 * SEG_SEC < 18.0 { 0.2 } else { 1.0 }).collect();
        let phrases = phrase_points(&beats, Some(0), &energy);
        assert!(phrases.len() >= 6, "{phrases:?}");
        assert_eq!(phrases[0], 0.0);
        assert!((phrases[1] - 18.0).abs() < 1e-9, "{phrases:?}");
    }

    #[test]
    fn analysis_measures_energy_and_the_voice_band() {
        let tone = |hz: f32| -> Vec<f32> { (0..12 * SR).map(|i| (2.0 * PI * hz * i as f32 / SR as f32).sin() * 0.5).collect() };
        let voice = analyze(&tone(1000.0)).unwrap();
        let bass = analyze(&tone(60.0)).unwrap();
        let mid = voice.vocal.len() / 2;
        assert!(voice.vocal[mid] > bass.vocal[mid] + 0.4, "voice {} vs bass {}", voice.vocal[mid], bass.vocal[mid]);
        assert!((voice.energy[mid] - 1.0).abs() < 0.05, "{}", voice.energy[mid]);
        assert!((voice.energy.len() as f64 * SEG_SEC - 12.0).abs() < 0.6, "{}", voice.energy.len());
    }

    /// Compares fresh analysis with the cached one of real songs.
    /// `PEAR_AUDIO_DIR=... cargo test --release dna::tests::real -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_songs_agree_with_their_cached_dna() {
        let Some(dir) = std::env::var_os("PEAR_AUDIO_DIR").map(PathBuf::from) else { return };
        for e in std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".dna.json")).take(25) {
            let old: SongDna = serde_json::from_str(&std::fs::read_to_string(e.path()).unwrap()).unwrap();
            let name = e.file_name().to_string_lossy().replace(".dna.json", "");
            let Some(song) = ["webm", "m4a", "opus", "mp3", "flac"].iter().map(|x| dir.join(format!("{name}.{x}"))).find(|p| p.is_file()) else { continue };
            let t = std::time::Instant::now();
            let mut an = Analyzer::default();
            decode(&song, &mut |p| an.push(p)).unwrap();
            let new = an.finish().unwrap();
            let shift = new.beats.iter().zip(&old.beats).map(|(a, b)| (a - b).abs()).sum::<f64>() / new.beats.len().max(1) as f64;
            println!(
                "{:4} ms  drive {:.2}  bpm {:.2}/{:.2} conf {:.2}/{:.2} beats off {:.0} ms  lead {:.2}/{:.2} end {:.1}/{:.1} of {:.1} key {:?}/{:?}  {name}",
                t.elapsed().as_millis(), new.drive.unwrap_or(0.), new.bpm.unwrap_or(0.), old.bpm.unwrap_or(0.), new.beat_conf, old.beat_conf, shift * 1000.,
                new.lead_in, old.lead_in, new.music_end, old.music_end, new.dur, new.key, old.key
            );
        }
    }
}
