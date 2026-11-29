//! Hyper-Analyze: a slow, multi-pass "music supervisor" pass that studies a song's audio
//! AND lyrics before planning the Cinema edit line by line.
//!
//! Passes:
//!  1. Decode the full track and measure loudness, bass, brightness and onsets (hits) at ~23ms.
//!  2. Lock a beat grid: tempo from onset autocorrelation, phase from onset alignment,
//!     downbeats from where the bass lands.
//!  3. Per-line features: energy, peak, bass weight, hit density, vocal pace.
//!  4. Song structure: repeated lyrics -> chorus blocks; energy contour -> intro, verse,
//!     pre-chorus (build), bridge, breakdown, outro; sudden energy jumps -> drops.
//!  5. Direct the edit: every line gets an intensity, a camera move, framing, effects
//!     (echo word, flash, letterbox, light rays, mirror) and a punch word that lands on the
//!     strongest hit. Repeated choruses get matching choreography, like a real editor.
//!
//! The plan is cached next to the audio as `<song>.hyper.json`.

use crate::lyrics::LrcLine;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const SR: usize = 22_050;
const HOP: usize = 512;
const HOP_SEC: f64 = HOP as f64 / SR as f64;
pub const PLAN_VERSION: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Section {
    Intro,
    Verse,
    PreChorus,
    Chorus,
    Drop,
    Bridge,
    Breakdown,
    Outro,
}

impl Section {
    pub fn label(self) -> &'static str {
        match self {
            Section::Intro => "Intro",
            Section::Verse => "Verse",
            Section::PreChorus => "Build",
            Section::Chorus => "Chorus",
            Section::Drop => "Drop",
            Section::Bridge => "Bridge",
            Section::Breakdown => "Breakdown",
            Section::Outro => "Outro",
        }
    }
}

/// Camera move the director picked for a line (mapped onto the Cinema's own moves).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CamMove {
    Slide,
    Roll90,
    Dive,
    Turn180,
    Orbit,
    Diagonal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinePlan {
    pub section: Section,
    /// 0..1 how hard this line should hit (scales flashes, shake, zoom kicks, beat pulses)
    pub intensity: f32,
    pub camera: CamMove,
    /// Index (into the line's words) of the word that lands on the strongest hit
    pub punch_word: Option<usize>,
    pub echo: bool,
    pub bars: bool,
    pub rays: bool,
    pub mirror: bool,
    pub flash: bool,
    // ── Deep pass (v2) ──
    #[serde(default)]
    pub flow: Flow,
    /// Syllables per second of the vocal
    #[serde(default)]
    pub syllables_per_sec: f32,
    /// 0..1 share of words that start on the beat grid
    #[serde(default)]
    pub on_beat: f32,
    #[serde(default)]
    pub triplet: bool,
    /// How early (s) the camera starts moving to this line, chosen so the move starts ON a beat
    #[serde(default = "default_lead")]
    pub cam_lead: f32,
    /// Camera spring snappiness multiplier (0.6 floaty .. 1.4 whip-snap)
    #[serde(default = "one")]
    pub snap: f32,
    /// Beat-shake multiplier for this line
    #[serde(default = "one")]
    pub shake: f32,
    /// Text-shader override picked for the section + flow (TextFx id)
    #[serde(default)]
    pub text_fx: Option<u8>,
    /// Per-word plan (same indices as the line's words)
    #[serde(default)]
    pub words: Vec<WordPlan>,
    /// One-line director's note (shown live in the Cinema HUD / info panel)
    #[serde(default)]
    pub note: String,
    /// Generated / imported 3D model (name in the models folder) + the word that triggers it
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub model_word: Option<usize>,
    /// Repeated chorus lines alternate sides (call & response framing)
    #[serde(default)]
    pub call_response: bool,
    /// Audio-structure letter of the part this line sits in (A, B, C...)
    #[serde(default)]
    pub part: Option<char>,
}

/// The song's visual identity: palette, background grade, camera feel and edit tricks.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SongLook {
    pub name: String,
    /// "hyper" | "whip" | "drift"
    pub style: String,
    pub accent: [u8; 3],
    pub gold: [u8; 3],
    pub bright: [u8; 3],
    /// Backdrop duotone: shadows -> highlights
    pub duo_a: [u8; 3],
    pub duo_b: [u8; 3],
    pub duotone: f32,
    pub contrast: f32,
    pub grain: f32,
    pub vhs: bool,
    /// White strobe burst as a drop hits
    pub strobe_drops: bool,
    /// Background flips negative on hype downbeats
    pub invert_downbeats: bool,
    /// Split-screen grid of the backdrop on drops / peak choruses
    pub grid_drops: bool,
    /// Ambient particles for choruses ("money", "snow", "embers", "rain", "hearts", "stars", "notes", "ash")
    pub ambient: Option<String>,
    pub why: String,
}

fn default_lead() -> f32 {
    0.30
}
fn one() -> f32 {
    1.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Flow {
    /// Rapid-fire syllables
    Chopper,
    Fast,
    #[default]
    Steady,
    /// Sung / stretched notes
    Melodic,
    /// The same short words over and over
    Chant,
}

impl Flow {
    pub fn label(self) -> &'static str {
        match self {
            Flow::Chopper => "chopper",
            Flow::Fast => "fast",
            Flow::Steady => "steady",
            Flow::Melodic => "melodic",
            Flow::Chant => "chant",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WordPlan {
    /// 0 = normal, 1 = accent (bigger + sparks), 2 = the line's punch
    pub emph: u8,
    /// Sustained note -> shimmer while it's held
    pub held: bool,
    /// End-rhyme with a neighbouring line -> gold
    pub rhyme: bool,
    /// The song's hook word
    pub hook: bool,
    pub on_beat: bool,
    pub downbeat: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HyperPlan {
    pub version: u32,
    /// Fingerprint of the lyrics this plan was made for (invalidates on lyric edits)
    pub lyrics_sig: u64,
    pub bpm: f32,
    /// Beat times in seconds; every 4th starting at `downbeat_offset` is a downbeat
    pub beats: Vec<f64>,
    pub downbeat_offset: usize,
    pub lines: Vec<LinePlan>,
    /// Human-readable report shown in the Cinema info panel
    pub summary: Vec<String>,
    /// The song's hook (most repeated meaningful word in its choruses)
    #[serde(default)]
    pub hook: Option<String>,
    /// Instrumental stretches with no vocals: (start, end) seconds
    #[serde(default)]
    pub gaps: Vec<(f64, f64)>,
    #[serde(default)]
    pub look: Option<SongLook>,
    /// Names of 3D models built (or imported) for this song
    #[serde(default)]
    pub models: Vec<String>,
    /// Build-ups (start, end): the camera creeps in, shake & speed lines grow, then BOOM
    #[serde(default)]
    pub risers: Vec<(f64, f64)>,
    /// Moments the beat cuts out (start, end): freeze, dim... then slam back in
    #[serde(default)]
    pub cutouts: Vec<(f64, f64)>,
    /// Beat switches: the instrumental changes pattern
    #[serde(default)]
    pub switches: Vec<f64>,
    #[serde(default)]
    pub beat_confidence: f32,
    /// Audio form, e.g. "A B A C B A"
    #[serde(default)]
    pub form: String,
}

/// Fingerprint of the lyric TIMING (line + word times, word counts). Deliberately ignores
/// the text so the censor filter (which stars words out) doesn't invalidate a plan.
pub fn lyrics_sig(lines: &[LrcLine]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |v: u64| {
        h ^= v;
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    for l in lines {
        mix((l.time_sec * 100.0) as u64);
        mix(l.words.len() as u64);
        for w in &l.words {
            mix((w.start * 100.0) as u64);
        }
    }
    h
}

pub fn plan_path(dir: &Path, filename: &str) -> Option<PathBuf> {
    let stem = Path::new(filename).file_stem()?.to_str()?;
    Some(dir.join(format!("{stem}.hyper.json")))
}

pub fn load(dir: &Path, filename: &str, lines: &[LrcLine]) -> Option<HyperPlan> {
    let raw = std::fs::read_to_string(plan_path(dir, filename)?).ok()?;
    let plan: HyperPlan = serde_json::from_str(&raw).ok()?;
    (plan.version == PLAN_VERSION && plan.lyrics_sig == lyrics_sig(lines) && plan.lines.len() == lines.len())
        .then_some(plan)
}

pub fn save(dir: &Path, filename: &str, plan: &HyperPlan, lines: &[LrcLine]) -> Result<(), String> {
    let p = plan_path(dir, filename).ok_or("bad file name")?;
    let json = serde_json::to_string_pretty(plan).map_err(|e| e.to_string())?;
    std::fs::write(&p, json).map_err(|e| e.to_string())?;
    let _ = std::fs::write(p.with_extension("txt"), shot_list(plan, lines));
    Ok(())
}

// ── Pass 1: spectral features ──────────────────────────────────────────────

const NFFT: usize = 1024;

struct Features {
    rms: Vec<f32>,
    /// < 150 Hz energy (808s / kicks)
    bass: Vec<f32>,
    /// > 4 kHz energy (hats, risers, noise sweeps)
    high: Vec<f32>,
    /// Multi-band log spectral flux, detrended & normalized (~0..1): every hit
    onset: Vec<f32>,
    /// Low-band flux (kick drum)
    kick: Vec<f32>,
    /// 12 pitch classes (harmony) per frame, max-normalized
    chroma: Vec<[f32; 12]>,
    /// 8 log bands (tone colour) per frame, sum-normalized
    timbre: Vec<[f32; 8]>,
}

fn decode(audio: &Path) -> Result<Vec<f32>, String> {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(audio)
        .args(["-ac", "1", "-ar", &SR.to_string(), "-f", "s16le", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("couldn't run ffmpeg: {e}"))?;
    if !out.status.success() || out.stdout.len() < SR * 2 {
        return Err("ffmpeg couldn't decode the audio".into());
    }
    Ok(out
        .stdout
        .chunks_exact(2)
        .map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)
        .collect())
}

fn features(pcm: &[f32]) -> Features {
    let n = if pcm.len() > NFFT { (pcm.len() - NFFT) / HOP + 1 } else { 0 };
    let window: Vec<f32> = (0..NFFT)
        .map(|i| 0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / (NFFT - 1) as f32).cos()))
        .collect();
    let bin_hz = SR as f32 / NFFT as f32;
    let half = NFFT / 2;
    // Per-bin lookups
    let mut pc_of = vec![usize::MAX; half];
    let mut tb_of = vec![usize::MAX; half];
    for (k, (pc, tb)) in pc_of.iter_mut().zip(tb_of.iter_mut()).enumerate().skip(1) {
        let f = k as f32 * bin_hz;
        if (80.0..2000.0).contains(&f) {
            let midi = 69.0 + 12.0 * (f / 440.0).log2();
            *pc = (midi.round() as i64).rem_euclid(12) as usize;
        }
        if (40.0..11000.0).contains(&f) {
            *tb = (((f / 40.0).ln() / (11000.0f32 / 40.0).ln()) * 8.0).floor().clamp(0.0, 7.0) as usize;
        }
    }
    let (mut rms, mut bass, mut high) = (Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n));
    let (mut flux, mut kick) = (vec![0.0f32; n], vec![0.0f32; n]);
    let mut chroma = Vec::with_capacity(n);
    let mut timbre = Vec::with_capacity(n);
    let mut prev_lm = vec![0.0f32; half];
    let (mut re, mut im) = (vec![0.0f32; NFFT], vec![0.0f32; NFFT]);
    for t in 0..n {
        let seg = &pcm[t * HOP..t * HOP + NFFT];
        rms.push((seg[..HOP].iter().map(|x| x * x).sum::<f32>() / HOP as f32).sqrt());
        for i in 0..NFFT {
            re[i] = seg[i] * window[i];
            im[i] = 0.0;
        }
        crate::visualizer::fft_in_place(&mut re, &mut im);
        let (mut eb, mut eh, mut fl, mut fk) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let mut ch = [0.0f32; 12];
        let mut tb = [0.0f32; 8];
        for k in 1..half {
            let mag = (re[k] * re[k] + im[k] * im[k]).sqrt() / NFFT as f32;
            let f = k as f32 * bin_hz;
            if f < 150.0 {
                eb += mag * mag;
            } else if f > 4000.0 {
                eh += mag * mag;
            }
            let lm = (1.0 + 1000.0 * mag).ln();
            let d = (lm - prev_lm[k]).max(0.0);
            prev_lm[k] = lm;
            if (30.0..9000.0).contains(&f) {
                fl += d;
            }
            if f < 200.0 {
                fk += d;
            }
            if pc_of[k] != usize::MAX {
                ch[pc_of[k]] += mag;
            }
            if tb_of[k] != usize::MAX {
                tb[tb_of[k]] += mag * mag;
            }
        }
        bass.push(eb.sqrt());
        high.push(eh.sqrt());
        flux[t] = fl;
        kick[t] = fk;
        let mx = ch.iter().cloned().fold(1e-9, f32::max);
        chroma.push(ch.map(|v| v / mx));
        let tl: [f32; 8] = tb.map(|v| (1.0 + 1e4 * v).ln());
        let ts = tl.iter().sum::<f32>().max(1e-6);
        timbre.push(tl.map(|v| v / ts));
    }
    let detrend = |v: &[f32]| -> Vec<f32> {
        let m = v.len();
        let w = 8usize;
        let mut out = vec![0.0f32; m];
        let mut acc = 0.0f32;
        let mut cnt = 0usize;
        let mut lo = 0usize;
        let mut hi = 0usize;
        for i in 0..m {
            while hi < (i + w + 1).min(m) {
                acc += v[hi];
                hi += 1;
                cnt += 1;
            }
            while lo + w < i {
                acc -= v[lo];
                lo += 1;
                cnt -= 1;
            }
            out[i] = (v[i] - acc / cnt.max(1) as f32).max(0.0);
        }
        let p = percentile(&out, 0.95).max(1e-6);
        out.iter_mut().for_each(|x| *x = (*x / p).min(2.0));
        out
    };
    Features { rms, bass, high, onset: detrend(&flux), kick: detrend(&kick), chroma, timbre }
}

// ── Pass 2: tempo + dynamic-programming beat tracking ──────────────────────

struct BeatInfo {
    bpm: f32,
    beats: Vec<f64>,
    downbeat_offset: usize,
    /// How strongly the onsets line up with the tracked beats (0..1)
    confidence: f32,
}

fn autocorr(v: &[f32], lag: usize) -> f32 {
    if lag >= v.len() {
        return 0.0;
    }
    v[lag..].iter().zip(v).map(|(a, b)| a * b).sum::<f32>() / (v.len() - lag) as f32
}

fn track_beats(f: &Features) -> BeatInfo {
    let n = f.onset.len();
    let lag_of = |bpm: f32| (60.0 / bpm as f64 / HOP_SEC).round() as usize;
    let (min_lag, max_lag) = (lag_of(190.0).max(2), lag_of(60.0).min(n / 2).max(3));
    // Harmonic-summed autocorrelation with a log-tempo prior (centred ~125 BPM)
    let mut best = (f32::MIN, lag_of(120.0));
    for lag in min_lag..=max_lag {
        let s = autocorr(&f.onset, lag) + 0.5 * autocorr(&f.onset, lag * 2) + 0.25 * autocorr(&f.onset, lag * 4);
        let bpm = 60.0 / (lag as f64 * HOP_SEC);
        let prior = (-0.5 * ((bpm / 125.0).log2() / 0.9).powi(2)).exp() as f32;
        let sc = s * (0.4 + 0.6 * prior);
        if sc > best.0 {
            best = (sc, lag);
        }
    }
    let mut lag = best.1.max(2);
    if 60.0 / (lag as f64 * HOP_SEC) < 95.0 && lag / 2 >= min_lag && autocorr(&f.onset, lag / 2) >= autocorr(&f.onset, lag) * 0.5 {
        lag /= 2; // rap & trap are felt double-time (70 -> 140)
    }
    // Refine period with a fractional search around the integer lag
    let mut period = lag as f32;
    let mut best_p = f32::MIN;
    for k in -8..=8 {
        let p = lag as f32 + k as f32 * 0.125;
        let s: f32 = (0..4).map(|m| {
            let l = (p * (m + 1) as f32).round() as usize;
            autocorr(&f.onset, l) / (m + 1) as f32
        }).sum();
        if s > best_p {
            best_p = s;
            period = p;
        }
    }

    // Ellis-style DP: each beat = onset strength + best predecessor ~one period earlier
    let sigma = (period / 32.0).max(1.0);
    let local: Vec<f32> = (0..n)
        .map(|i| {
            let r = (sigma * 2.0) as isize;
            (-r..=r)
                .map(|d| {
                    let j = i as isize + d;
                    if j < 0 || j >= n as isize {
                        0.0
                    } else {
                        f.onset[j as usize] * (-0.5 * (d as f32 / sigma).powi(2)).exp()
                    }
                })
                .sum()
        })
        .collect();
    let tight = 6.0f32;
    let mut score = vec![0.0f32; n];
    let mut back = vec![usize::MAX; n];
    for t in 0..n {
        let lo = (t as f32 - 2.0 * period).max(0.0) as usize;
        let hi = (t as f32 - period / 2.0).max(0.0) as usize;
        let mut bst = 0.0f32;
        let mut arg = usize::MAX;
        for p in lo..hi.min(t) {
            let r = ((t - p) as f32 / period).ln();
            let s = score[p] - tight * r * r;
            if arg == usize::MAX || s > bst {
                bst = s;
                arg = p;
            }
        }
        score[t] = local[t] + if arg == usize::MAX { 0.0 } else { bst.max(0.0) };
        back[t] = if arg != usize::MAX && bst > 0.0 { arg } else { usize::MAX };
    }
    let tail = (n as f32 - period).max(0.0) as usize;
    let mut t = (tail..n).max_by(|&a, &b| score[a].partial_cmp(&score[b]).unwrap_or(std::cmp::Ordering::Equal)).unwrap_or(0);
    let mut idx = vec![t];
    while back[t] != usize::MAX {
        t = back[t];
        idx.push(t);
    }
    idx.reverse();
    let beats: Vec<f64> = idx.iter().map(|&i| i as f64 * HOP_SEC).collect();
    let bpm = (60.0 / (period as f64 * HOP_SEC)) as f32;

    // Downbeat: where kicks land AND harmony changes, every 4th beat
    let around = |v: &[f32], i: usize| -> f32 { v[i.saturating_sub(2)..(i + 3).min(v.len())].iter().cloned().fold(0.0, f32::max) };
    let chroma_change = |i: usize| -> f32 {
        let span = period.round() as usize;
        if i < span || i + span >= n {
            return 0.0;
        }
        let mean = |a: usize, b: usize| -> [f32; 12] {
            let mut m = [0.0f32; 12];
            for c in &f.chroma[a..b] {
                for k in 0..12 {
                    m[k] += c[k];
                }
            }
            m
        };
        1.0 - cosine(&mean(i - span, i), &mean(i, i + span))
    };
    let mut db = (f32::MIN, 0usize);
    for o in 0..4 {
        let s: f32 = idx.iter().skip(o).step_by(4).map(|&i| around(&f.kick, i) + 3.0 * chroma_change(i)).sum();
        if s > db.0 {
            db = (s, o);
        }
    }
    // Share of tracked beats that actually have a hit on them
    let hit_beats = idx.iter().filter(|&&i| around(&f.onset, i) > 0.25).count();
    let confidence = (hit_beats as f32 / idx.len().max(1) as f32).clamp(0.0, 1.0);
    BeatInfo { bpm, beats, downbeat_offset: db.1, confidence }
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let (mut d, mut na, mut nb) = (0.0f32, 0.0f32, 0.0f32);
    for (x, y) in a.iter().zip(b) {
        d += x * y;
        na += x * x;
        nb += y * y;
    }
    d / (na.sqrt() * nb.sqrt()).max(1e-9)
}

// ── Pass 2b: audio structure (bars, self-similarity, segments) ─────────────

struct AudioStructure {
    /// Bar start times
    bars: Vec<f64>,
    /// Segment (first bar, last bar exclusive, label)
    segments: Vec<(usize, usize, u8)>,
    /// Label of the repeated, high-energy part (the chorus by ear)
    chorus_label: Option<u8>,
    risers: Vec<(f64, f64)>,
    cutouts: Vec<(f64, f64)>,
    switches: Vec<f64>,
    drops: Vec<f64>,
}

fn audio_structure(f: &Features, bi: &BeatInfo) -> AudioStructure {
    let n = f.rms.len();
    let fr = |t: f64| ((t / HOP_SEC) as usize).min(n.saturating_sub(1));
    let bar_starts: Vec<f64> = bi.beats.iter().skip(bi.downbeat_offset).step_by(4).copied().collect();
    let nb = bar_starts.len().saturating_sub(1);
    // Bar feature: harmony + tone colour; bar energy / bass / highs / hit density
    let mut feat: Vec<Vec<f32>> = Vec::with_capacity(nb);
    let (mut be, mut bb, mut bh, mut bo) = (vec![0.0f32; nb], vec![0.0f32; nb], vec![0.0f32; nb], vec![0.0f32; nb]);
    for k in 0..nb {
        let (a, b) = (fr(bar_starts[k]), fr(bar_starts[k + 1]).max(fr(bar_starts[k]) + 1));
        let len = (b - a) as f32;
        let mut v = vec![0.0f32; 20];
        for t in a..b {
            for c in 0..12 {
                v[c] += f.chroma[t][c];
            }
            for c in 0..8 {
                v[12 + c] += f.timbre[t][c] * 6.0;
            }
        }
        feat.push(v);
        be[k] = f.rms[a..b].iter().sum::<f32>() / len;
        bb[k] = f.bass[a..b].iter().sum::<f32>() / len;
        bh[k] = f.high[a..b].iter().sum::<f32>() / len;
        bo[k] = f.onset[a..b].iter().filter(|&&o| o > 0.4).count() as f32 / len;
    }
    // Self-similarity + checkerboard novelty -> section boundaries
    let ssm = |i: usize, j: usize| cosine(&feat[i], &feat[j]);
    let kk = 4usize;
    let mut novelty = vec![0.0f32; nb];
    for i in kk..nb.saturating_sub(kk) {
        let mut s = 0.0f32;
        for a in 0..kk {
            for b in 0..kk {
                let w = (-0.5 * ((a as f32 + b as f32) / kk as f32).powi(2)).exp();
                s += w * (ssm(i - 1 - a, i - 1 - b) + ssm(i + a, i + b) - ssm(i - 1 - a, i + b) - ssm(i + a, i - 1 - b));
            }
        }
        // Energy changes count as boundaries too (beats drop in/out)
        let lo = be[i.saturating_sub(2)..i].iter().sum::<f32>() / 2.0;
        let hi = be[i..(i + 2).min(nb)].iter().sum::<f32>() / 2.0;
        s += ((hi.max(1e-6) / lo.max(1e-6)).ln().abs()) * 2.0;
        novelty[i] = s.max(0.0);
    }
    let nmean = novelty.iter().sum::<f32>() / nb.max(1) as f32;
    let nstd = (novelty.iter().map(|x| (x - nmean).powi(2)).sum::<f32>() / nb.max(1) as f32).sqrt();
    let mut bounds = vec![0usize];
    for i in 1..nb {
        let peak = (i.saturating_sub(2)..(i + 3).min(nb)).all(|j| novelty[j] <= novelty[i]);
        let phrase_bonus = if i % 4 == 0 { 0.3 * nstd } else { 0.0 };
        if peak && novelty[i] + phrase_bonus > nmean + 0.6 * nstd && i - *bounds.last().unwrap() >= 4 {
            bounds.push(i);
        }
    }
    bounds.push(nb);
    bounds.dedup();
    // Label segments by bar-aligned similarity (same part = same letter)
    let segs: Vec<(usize, usize)> = bounds.windows(2).filter(|w| w[1] > w[0]).map(|w| (w[0], w[1])).collect();
    let seg_sim = |a: (usize, usize), b: (usize, usize)| -> f32 {
        let l = (a.1 - a.0).min(b.1 - b.0);
        if l == 0 {
            return 0.0;
        }
        (0..l).map(|j| ssm(a.0 + j, b.0 + j)).sum::<f32>() / l as f32
    };
    let mut pair_sims = Vec::new();
    for i in 0..segs.len() {
        for j in i + 1..segs.len() {
            pair_sims.push(seg_sim(segs[i], segs[j]));
        }
    }
    let thr = percentile(&pair_sims, 0.75).max(0.88);
    let mut labels: Vec<u8> = vec![u8::MAX; segs.len()];
    let mut next = 0u8;
    for i in 0..segs.len() {
        if labels[i] != u8::MAX {
            continue;
        }
        labels[i] = next;
        for j in i + 1..segs.len() {
            if labels[j] == u8::MAX && seg_sim(segs[i], segs[j]) >= thr {
                labels[j] = next;
            }
        }
        next = next.saturating_add(1);
    }
    let seg_energy = |s: (usize, usize)| be[s.0..s.1].iter().sum::<f32>() / (s.1 - s.0).max(1) as f32;
    let e_med = percentile(&be, 0.5);
    let mut chorus_label = None;
    let mut best = 0.0f32;
    for l in 0..next {
        let mine: Vec<usize> = (0..segs.len()).filter(|&i| labels[i] == l).collect();
        if mine.len() < 2 {
            continue;
        }
        let e = mine.iter().map(|&i| seg_energy(segs[i])).sum::<f32>() / mine.len() as f32;
        if e < e_med {
            continue;
        }
        let sc = mine.len() as f32 * (e / e_med.max(1e-6));
        if sc > best {
            best = sc;
            chorus_label = Some(l);
        }
    }

    // Drops & risers at boundaries into a bigger section
    let mut drops = Vec::new();
    let mut risers = Vec::new();
    let mut switches = Vec::new();
    for w in segs.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (ea, eb) = (seg_energy(a), seg_energy(b));
        let bass_a = bb[a.0..a.1].iter().sum::<f32>() / (a.1 - a.0) as f32;
        let bass_b = bb[b.0..b.1].iter().sum::<f32>() / (b.1 - b.0) as f32;
        let t = bar_starts[b.0];
        if eb > ea * 1.3 && bass_b > bass_a * 1.25 && eb >= percentile(&be, 0.6) {
            drops.push(t);
        }
        if eb > ea * 1.12 {
            // Rising highs / hit density over the last 2-4 bars = a build-up
            let r0 = b.0.saturating_sub(4).max(a.0);
            if b.0 - r0 >= 2 {
                let first = (bh[r0] + bo[r0] * 0.05, be[r0]);
                let last = (bh[b.0 - 1] + bo[b.0 - 1] * 0.05, be[b.0 - 1]);
                if last.0 > first.0 * 1.25 || last.1 > first.1 * 1.2 {
                    risers.push((bar_starts[r0], t));
                }
            }
        }
        // Beat switch: the kick pattern inside the bar changes character
        let pattern = |s: (usize, usize)| -> Vec<f32> {
            let mut p = vec![0.0f32; 16];
            for k in s.0..s.1 {
                let (fa, fb) = (fr(bar_starts[k]), fr(bar_starts[k + 1]));
                let len = (fb - fa).max(16);
                for (i, slot) in p.iter_mut().enumerate() {
                    let t0 = fa + i * len / 16;
                    *slot += f.kick[t0..(t0 + len / 16).min(n)].iter().cloned().fold(0.0, f32::max);
                }
            }
            p
        };
        if (a.1 - a.0) >= 4 && (b.1 - b.0) >= 4 && cosine(&pattern(a), &pattern(b)) < 0.72 && ea > e_med * 0.6 && eb > e_med * 0.6 {
            switches.push(t);
        }
    }

    // Beat cut-outs: the track suddenly drops near-silent for a moment, then slams back
    let mut cutouts: Vec<(f64, f64, f32)> = Vec::new();
    let beat_sec = 60.0 / bi.bpm.max(40.0) as f64;
    // Track the low end: in trap the 808 & kick drop out while the vocal keeps going
    let sm: Vec<f32> = (0..n).map(|i| f.bass[i.saturating_sub(2)..(i + 3).min(n)].iter().sum::<f32>() / 5.0).collect();
    let win = (3.0 / HOP_SEC) as usize;
    let mut i = 0usize;
    while i < n {
        let lo = i.saturating_sub(win);
        let hi = (i + win).min(n);
        let med = percentile(&sm[lo..hi].iter().step_by(4).copied().collect::<Vec<_>>(), 0.5);
        if med > 1e-4 && sm[i] < med * 0.12 {
            let start = i;
            while i < n && sm[i] < med * 0.20 {
                i += 1;
            }
            let dur = (i - start) as f64 * HOP_SEC;
            // ...and it must come back HARD for the next second
            let after = (i..(i + (1.0 / HOP_SEC) as usize).min(n)).map(|k| sm[k]).sum::<f32>()
                / ((1.0 / HOP_SEC) as f32);
            let before = (start.saturating_sub((1.0 / HOP_SEC) as usize)..start).map(|k| sm[k]).sum::<f32>()
                / ((1.0 / HOP_SEC) as f32);
            // The whole beat drops (hats too), not just a gap between 808 notes
            let lo_h = start.saturating_sub(win);
            let hi_h = (i + win).min(n);
            let med_h = percentile(&f.high[lo_h..hi_h].iter().step_by(4).copied().collect::<Vec<_>>(), 0.5);
            let in_h = f.high[start..i.max(start + 1).min(n)].iter().sum::<f32>() / (i - start).max(1) as f32;
            if dur >= (beat_sec * 0.95).max(0.35)
                && in_h < med_h * 0.35
                && dur <= 2.6
                && after > med * 0.85
                && before > med * 0.5
                && start as f64 * HOP_SEC > 2.0
            {
                cutouts.push((start as f64 * HOP_SEC, i as f64 * HOP_SEC, after / med.max(1e-6)));
            }
        }
        i += 1;
    }

    AudioStructure {
        bars: bar_starts.clone(),
        segments: segs.iter().zip(&labels).map(|(&(a, b), &l)| (a, b, l)).collect(),
        chorus_label,
        risers,
        cutouts: {
            // Keep the 6 most dramatic (strongest return), in time order
            cutouts.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
            cutouts.truncate(6);
            cutouts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            cutouts.into_iter().map(|c| (c.0, c.1)).collect()
        },
        switches,
        drops,
    }
}

// ── Pass 3: per-line features ──────────────────────────────────────────────

#[derive(Clone, Copy, Default)]
struct LineFx {
    energy: f32,
    bass: f32,
    hits: f32,
    pace: f32,
}

fn frame_range(t0: f64, t1: f64, n: usize) -> std::ops::Range<usize> {
    let a = ((t0 / HOP_SEC) as usize).min(n);
    let b = ((t1 / HOP_SEC) as usize).clamp(a + 1, n.max(a + 1));
    a..b.min(n).max(a)
}

fn line_features(f: &Features, lines: &[LrcLine]) -> Vec<LineFx> {
    let n = f.rms.len();
    (0..lines.len())
        .map(|i| {
            let t0 = lines[i].time_sec;
            let t1 = lines
                .get(i + 1)
                .map(|l| l.time_sec)
                .unwrap_or(t0 + 4.0)
                .min(t0 + 8.0)
                .max(t0 + 0.5);
            let r = frame_range(t0, t1, n);
            if r.is_empty() {
                return LineFx::default();
            }
            let len = r.len() as f32;
            let energy = f.rms[r.clone()].iter().sum::<f32>() / len;
            let bass = f.bass[r.clone()].iter().sum::<f32>() / len;
            let hits = f.onset[r.clone()].iter().filter(|&&o| o > 0.35).count() as f32 / (t1 - t0) as f32;
            let words = lines[i].words.iter().filter(|w| !w.is_adlib).count() as f32;
            LineFx { energy, bass, hits, pace: words / (t1 - t0) as f32 }
        })
        .collect()
}

fn percentile(v: &[f32], p: f32) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    s[((s.len() - 1) as f32 * p).round() as usize]
}

fn norm_text(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn mmss(t: f64) -> String {
    format!("{}:{:02}", (t / 60.0) as u32, (t % 60.0) as u32)
}

// ── Pass 4 + 5: structure & direction ──────────────────────────────────────

pub fn analyze(audio: &Path, lines: &[LrcLine]) -> Result<HyperPlan, String> {
    if lines.is_empty() {
        return Err("this song has no synced lyrics to plan around".into());
    }
    let pcm = decode(audio)?;
    let f = features(&pcm);
    let bi = track_beats(&f);
    let st = audio_structure(&f, &bi);
    let (bpm, beats, downbeat_offset) = (bi.bpm, bi.beats.clone(), bi.downbeat_offset);
    let lf = line_features(&f, lines);
    let n = lines.len();
    // Which audio part (segment letter) each line sits in
    let seg_of_time = |t: f64| -> Option<(usize, u8)> {
        let bar = st.bars.partition_point(|&b| b <= t).checked_sub(1)?;
        st.segments.iter().enumerate().find(|(_, s)| bar >= s.0 && bar < s.1).map(|(i, s)| (i, s.2))
    };
    let line_seg: Vec<Option<(usize, u8)>> = lines.iter().map(|l| seg_of_time(l.time_sec + 0.05)).collect();
    let line_part: Vec<Option<char>> = line_seg.iter().map(|s| s.map(|(_, l)| (b'A' + l.min(25)) as char)).collect();

    let energies: Vec<f32> = lf.iter().map(|x| x.energy).collect();
    let (e_lo, e_med, e_hi) = (percentile(&energies, 0.2), percentile(&energies, 0.5), percentile(&energies, 0.8));
    let hit_hi = percentile(&lf.iter().map(|x| x.hits).collect::<Vec<_>>(), 0.85).max(0.1);
    let pace_hi = percentile(&lf.iter().map(|x| x.pace).collect::<Vec<_>>(), 0.85).max(0.5);
    let bass_med = percentile(&lf.iter().map(|x| x.bass).collect::<Vec<_>>(), 0.5).max(1e-4);
    let span = (e_hi - e_lo).max(1e-4);
    let e_norm = |e: f32| ((e - e_lo) / span).clamp(0.0, 1.0);

    // Smoothed energy + song-relative rank (robust to mixing/mastering loudness)
    let e_s: Vec<f32> = (0..n)
        .map(|i| {
            let a = lf[i.saturating_sub(1)].energy;
            let b = lf[(i + 1).min(n - 1)].energy;
            a * 0.25 + lf[i].energy * 0.5 + b * 0.25
        })
        .collect();
    let rank_of = |v: &[f32]| -> Vec<f32> {
        let mut idx: Vec<usize> = (0..v.len()).collect();
        idx.sort_by(|&a, &b| v[a].partial_cmp(&v[b]).unwrap_or(std::cmp::Ordering::Equal));
        let mut r = vec![0.0f32; v.len()];
        for (k, &i) in idx.iter().enumerate() {
            r[i] = if v.len() > 1 { k as f32 / (v.len() - 1) as f32 } else { 0.5 };
        }
        r
    };
    let r_e = rank_of(&e_s);
    let r_hits = rank_of(&lf.iter().map(|x| x.hits).collect::<Vec<_>>());
    let r_pace = rank_of(&lf.iter().map(|x| x.pace).collect::<Vec<_>>());

    // Repeated lyric lines -> chorus candidates
    let keys: Vec<String> = lines.iter().map(|l| norm_text(&l.text)).collect();
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for k in &keys {
        if k.split(' ').count() >= 2 {
            *counts.entry(k.as_str()).or_insert(0) += 1;
        }
    }
    let repeated: Vec<bool> = keys.iter().map(|k| counts.get(k.as_str()).copied().unwrap_or(0) >= 2).collect();

    let lyric_repeats = repeated.iter().filter(|&&r| r).count();
    // Sections
    let mut sec = vec![Section::Verse; n];
    for i in 0..n {
        let neigh = (i.saturating_sub(1)..(i + 2).min(n)).filter(|&j| repeated[j]).count();
        // Rap verses & hooks often share one beat, so only trust "by ear" choruses when the
        // lyrics themselves don't repeat enough to tell us
        let by_ear = lyric_repeats < 4
            && st.chorus_label.is_some()
            && line_seg[i].map(|s| s.1) == st.chorus_label
            && r_e[i] >= 0.35;
        if (repeated[i] && neigh >= 2 && r_e[i] >= 0.30) || by_ear {
            sec[i] = Section::Chorus;
        }
    }
    // Breakdowns: runs (>= 2 lines) of the quietest part of the song
    for i in 0..n {
        let quiet = |j: usize| r_e[j] < 0.18;
        if quiet(i) && ((i > 0 && quiet(i - 1)) || (i + 1 < n && quiet(i + 1))) && sec[i] != Section::Chorus {
            sec[i] = Section::Breakdown;
        }
    }
    // Drops: a real jump in energy into the loud part, at most one per ~8 lines
    let mut drops = Vec::new();
    let mut last_drop: Option<usize> = None;
    // Drops heard in the audio land on the first line at/after them
    for &t in &st.drops {
        if let Some(i) = (0..n).find(|&i| lines[i].time_sec >= t - 0.6 && lines[i].time_sec <= t + 4.0) {
            if last_drop.is_none_or(|d| i >= d + 4) {
                sec[i] = Section::Drop;
                drops.push(i);
                last_drop = Some(i);
            }
        }
    }
    for i in (1..n).filter(|_| st.drops.is_empty()) {
        let lo = i.saturating_sub(3);
        let prev = e_s[lo..i].iter().sum::<f32>() / (i - lo) as f32;
        let jump = lf[i].energy > prev * 1.25 && r_e[i] >= 0.70 && lf[i].bass > bass_med;
        if jump && last_drop.is_none_or(|d| i - d >= 8) {
            sec[i] = Section::Drop;
            drops.push(i);
            last_drop = Some(i);
        }
    }
    let _ = (e_lo, e_med, hit_hi, pace_hi, e_norm);
    for &(r0, r1) in &st.risers {
        for i in 0..n {
            if lines[i].time_sec >= r0 - 0.2 && lines[i].time_sec < r1 && matches!(sec[i], Section::Verse | Section::Breakdown) {
                sec[i] = Section::PreChorus;
            }
        }
    }
    // Smooth one-line blips (A B A -> A A A) so sections read like real song parts
    for i in 1..n.saturating_sub(1) {
        if sec[i - 1] == sec[i + 1]
            && sec[i] != sec[i - 1]
            && sec[i - 1] != Section::Drop
            && matches!(sec[i], Section::Verse | Section::Breakdown | Section::Bridge)
        {
            sec[i] = sec[i - 1];
        }
    }

    // Direction
    let mut chorus_memory: HashMap<String, LinePlan> = HashMap::new();
    let mut plans: Vec<LinePlan> = Vec::with_capacity(n);
    let mut prev_cam = CamMove::Slide;
    for i in 0..n {
        let x = lf[i];
        let base = r_e[i] * 0.60 + r_hits[i] * 0.20 + r_pace[i] * 0.20;
        let block_pos = (0..i).rev().take_while(|&j| sec[j] == sec[i]).count();
        let ramp = if matches!(sec[i], Section::Chorus | Section::Drop | Section::PreChorus) {
            (block_pos as f32 * 0.04).min(0.16)
        } else {
            0.0
        };
        let intensity = (base + ramp
            + match sec[i] {
                Section::Drop => 0.30,
                Section::Chorus => 0.15,
                Section::PreChorus => 0.05,
                Section::Intro | Section::Outro | Section::Breakdown => -0.20,
                _ => 0.0,
            })
        .clamp(0.05, 1.0);

        // Punch word: the main word starting nearest the strongest hit in the line
        let punch_word = {
            let mut best: Option<(usize, f32)> = None;
            let last_main = lines[i].words.iter().rposition(|w| !w.is_adlib);
            for (wi, w) in lines[i].words.iter().enumerate() {
                let nw = norm_text(&w.text);
                if w.is_adlib || nw.len() < 3 || STOP.contains(&nw.as_str()) {
                    continue;
                }
                let r = frame_range(w.start - 0.04, w.start + 0.10, f.onset.len());
                let s = f.onset[r].iter().cloned().fold(0.0, f32::max)
                    + if beats.iter().any(|&b| (b - w.start).abs() < 0.06) { 0.25 } else { 0.0 }
                    + if Some(wi) == last_main { 0.20 } else { 0.0 }
                    + (nw.len().min(8) as f32) * 0.03;
                if best.is_none_or(|(_, bs)| s > bs) {
                    best = Some((wi, s));
                }
            }
            best.map(|b| b.0)
        };

        // Repeated chorus lines replay the same choreography (with the same punch)
        if repeated[i] {
            if let Some(p) = chorus_memory.get(&keys[i]) {
                let mut p = p.clone();
                p.punch_word = punch_word.or(p.punch_word);
                let seen = keys[..i].iter().filter(|k| **k == keys[i]).count();
                p.call_response = seen % 2 == 1;
                p.part = line_part[i];
                p.intensity = (p.intensity + 0.05 * seen as f32).min(1.0);
                prev_cam = p.camera;
                plans.push(p);
                continue;
            }
        }

        let h = (i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (x.energy.to_bits() as u64);
        // Position inside this section block: moves cycle through a pool (never the same
        // twice in a row) and escalate as the section goes on
        let block_pos = (0..i).rev().take_while(|&j| sec[j] == sec[i]).count();
        let pick = |opts: &[CamMove]| opts[(block_pos + (h % 2) as usize) % opts.len()];
        let mut camera = match sec[i] {
            Section::Drop => pick(&[CamMove::Turn180, CamMove::Dive, CamMove::Roll90]),
            Section::PreChorus => CamMove::Dive,
            Section::Chorus if intensity > 0.6 => pick(&[CamMove::Turn180, CamMove::Roll90, CamMove::Orbit, CamMove::Diagonal]),
            Section::Chorus => pick(&[CamMove::Orbit, CamMove::Diagonal, CamMove::Roll90]),
            Section::Intro | Section::Outro | Section::Breakdown => pick(&[CamMove::Slide, CamMove::Orbit]),
            Section::Bridge => pick(&[CamMove::Orbit, CamMove::Dive, CamMove::Slide]),
            Section::Verse if intensity > 0.65 => pick(&[CamMove::Roll90, CamMove::Diagonal, CamMove::Turn180, CamMove::Slide]),
            Section::Verse => pick(&[CamMove::Slide, CamMove::Diagonal, CamMove::Slide, CamMove::Orbit]),
        };
        if camera == prev_cam && i > 0 {
            camera = match camera {
                CamMove::Slide => CamMove::Diagonal,
                CamMove::Diagonal => CamMove::Slide,
                CamMove::Roll90 => CamMove::Orbit,
                CamMove::Orbit => CamMove::Slide,
                CamMove::Turn180 => CamMove::Roll90,
                CamMove::Dive => CamMove::Orbit,
            };
        }
        if i == 0 {
            camera = CamMove::Slide;
        }
        prev_cam = camera;

        let calm = matches!(sec[i], Section::Intro | Section::Outro | Section::Breakdown | Section::Bridge);
        let plan = LinePlan {
            flow: Flow::Steady,
            syllables_per_sec: 0.0,
            on_beat: 0.0,
            triplet: false,
            cam_lead: 0.30,
            snap: 1.0,
            shake: 1.0,
            text_fx: None,
            words: Vec::new(),
            note: String::new(),
            model: None,
            model_word: None,
            call_response: false,
            part: line_part[i],
            section: sec[i],
            intensity,
            camera,
            punch_word,
            echo: matches!(sec[i], Section::Chorus | Section::Drop) || (intensity > 0.7 && h % 3 == 0),
            bars: calm,
            rays: matches!(sec[i], Section::Chorus | Section::Bridge | Section::Intro) || (calm && h % 2 == 0),
            mirror: sec[i] == Section::Drop,
            flash: intensity > 0.45 || matches!(sec[i], Section::Chorus | Section::Drop),
        };
        if repeated[i] {
            chorus_memory.insert(keys[i].clone(), plan.clone());
        }
        plans.push(plan);
    }

    let deep = deep_pass(&mut plans, lines, &f, &beats, downbeat_offset, bpm);

    // Lyric-driven 3D models: anything the built-in library lacks gets generated (or
    // imported from a user .obj) and saved to the models folder.
    let builtin = crate::props3d::analyze_song_props(lines);
    let objs = crate::modelgen::user_objs();
    let mut models: Vec<String> = Vec::new();
    let mut model_errors = 0usize;
    for (i, l) in lines.iter().enumerate() {
        if builtin[i].is_some() {
            continue;
        }
        if let Some((name, wi)) = crate::modelgen::find_in_line(&l.words, &objs) {
            match crate::modelgen::ensure_model(&name) {
                Ok(true) => {
                    plans[i].model = Some(name.clone());
                    plans[i].model_word = Some(wi);
                    plans[i].note.push_str(&format!(" · model \"{}\"", name));
                    if !models.contains(&name) {
                        models.push(name);
                    }
                }
                Ok(false) => {}
                Err(_) => model_errors += 1,
            }
        }
    }
    let look = pick_look(&plans, lines, &builtin, bpm);

    // Report
    let mut timeline: Vec<String> = Vec::new();
    for (i, p) in plans.iter().enumerate() {
        if i == 0 || plans[i - 1].section != p.section {
            timeline.push(format!("{} {}", p.section.label(), mmss(lines[i].time_sec)));
        }
    }
    let hype = plans.iter().filter(|p| p.intensity > 0.66).count();
    let calm = plans.iter().filter(|p| p.intensity < 0.33).count();
    let peak_i = (0..n).max_by(|&a, &b| e_s[a].partial_cmp(&e_s[b]).unwrap_or(std::cmp::Ordering::Equal)).unwrap_or(0);
    let props = crate::props3d::analyze_song_props(lines);
    let mut prop_counts: HashMap<&'static str, usize> = HashMap::new();
    for (k, _) in props.iter().flatten() {
        *prop_counts.entry(k.label()).or_insert(0) += 1;
    }
    let mut prop_list: Vec<(&str, usize)> = prop_counts.into_iter().collect();
    prop_list.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let form: String = {
        let mut v: Vec<char> = st.segments.iter().map(|s| (b'A' + s.2.min(25)) as char).collect();
        v.dedup();
        v.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(" ")
    };
    let mut summary = vec![
        format!(
            "Tempo ≈ {:.0} BPM · {} beats tracked ({:.0}% lock) · camera pulses on every beat",
            bpm,
            beats.len(),
            bi.confidence * 100.0
        ),
        format!(
            "Heard form: {}{}",
            if form.is_empty() { "—".to_string() } else { form.clone() },
            st.chorus_label
                .map(|l| format!(" · part {} is the chorus by ear", (b'A' + l.min(25)) as char))
                .unwrap_or_default()
        ),
        format!("Structure: {}", timeline.join(" → ")),
        if drops.is_empty() {
            "No hard drops found — energy builds gradually".into()
        } else {
            format!(
                "{} drop{} at {} → 180° turns, mirror edits & big flashes",
                drops.len(),
                if drops.len() == 1 { "" } else { "s" },
                drops.iter().map(|&i| mmss(lines[i].time_sec)).collect::<Vec<_>>().join(", ")
            )
        },
        format!("Loudest moment: {} — \"{}\"", mmss(lines[peak_i].time_sec), lines[peak_i].text.trim()),
        format!(
            "{} build-up{} (camera creeps in, then BOOM) · {} beat cut-out{} (freeze → slam back) · {} beat switch{}",
            st.risers.len(),
            if st.risers.len() == 1 { "" } else { "s" },
            st.cutouts.len(),
            if st.cutouts.len() == 1 { "" } else { "s" },
            st.switches.len(),
            if st.switches.len() == 1 { "" } else { "es" }
        ),
        format!("Edit pacing: {hype} hype lines · {} mid · {calm} calm (letterbox + light rays)", n - hype - calm),
        format!(
            "Punch words locked to the strongest hit in {} of {} lines",
            plans.iter().filter(|p| p.punch_word.is_some()).count(),
            n
        ),
    ];
    summary.insert(0, format!("Look: {} — {}", look.name, look.why));
    summary.extend(deep.summary);
    if !models.is_empty() {
        summary.push(format!(
            "Built {} new 3D model{} from the lyrics: {} (saved in {})",
            models.len(),
            if models.len() == 1 { "" } else { "s" },
            models.join(", "),
            crate::modelgen::models_dir().display()
        ));
    }
    if model_errors > 0 {
        summary.push(format!("{model_errors} model(s) couldn't be saved"));
    }
    if !prop_list.is_empty() {
        summary.push(format!(
            "3D models: {}",
            prop_list.iter().take(8).map(|(l, c)| format!("{l} ×{c}")).collect::<Vec<_>>().join(", ")
        ));
    }

    Ok(HyperPlan {
        version: PLAN_VERSION,
        lyrics_sig: lyrics_sig(lines),
        bpm,
        beats,
        downbeat_offset,
        lines: plans,
        summary,
        hook: deep.hook,
        gaps: deep.gaps,
        look: Some(look),
        models,
        risers: st.risers.clone(),
        cutouts: st.cutouts.clone(),
        switches: st.switches.clone(),
        beat_confidence: bi.confidence,
        form,
    })
}

#[allow(clippy::too_many_arguments)]
fn look(
    name: &str, style: &str, accent: [u8; 3], gold: [u8; 3], bright: [u8; 3], duo_a: [u8; 3], duo_b: [u8; 3],
    duotone: f32, contrast: f32, grain: f32, flags: (bool, bool, bool, bool), ambient: Option<&str>,
) -> SongLook {
    SongLook {
        name: name.into(),
        style: style.into(),
        accent,
        gold,
        bright,
        duo_a,
        duo_b,
        duotone,
        contrast,
        grain,
        vhs: flags.0,
        strobe_drops: flags.1,
        invert_downbeats: flags.2,
        grid_drops: flags.3,
        ambient: ambient.map(String::from),
        why: String::new(),
    }
}

/// Chooses the song's visual identity from what the lyrics talk about AND how it sounds.
fn pick_look(
    plans: &[LinePlan],
    lines: &[LrcLine],
    props: &[Option<(crate::props3d::PropKind, usize)>],
    bpm: f32,
) -> SongLook {
    use crate::props3d::PropKind as P;
    let n = plans.len().max(1) as f32;
    let hype = plans.iter().filter(|p| p.intensity > 0.66).count() as f32 / n;
    let fast = plans.iter().filter(|p| matches!(p.flow, Flow::Fast | Flow::Chopper | Flow::Chant)).count() as f32 / n;
    let melodic = plans.iter().filter(|p| p.flow == Flow::Melodic).count() as f32 / n;
    let drops = plans.iter().filter(|p| p.section == Section::Drop).count() as f32;
    let text: String = lines.iter().map(|l| l.text.to_lowercase()).collect::<Vec<_>>().join(" ");
    let count_words = |ws: &[&str]| -> f32 {
        text.split(|c: char| !c.is_alphanumeric()).filter(|t| ws.contains(t)).count() as f32
    };
    // Share of lines (x10) that mention a theme, so a long rap verse full of flexes doesn't
    // automatically outvote how the song actually sounds
    let theme = |ks: &[P]| -> f32 {
        props.iter().flatten().filter(|(k, _)| ks.contains(k)).count() as f32 / n * 10.0
    };
    let per = |c: f32| c / n * 10.0;

    let sad_raw = count_words(&["cry", "crying", "tears", "alone", "lonely", "sad", "pain", "hurt", "miss", "broken", "lost", "empty", "depressed", "regret"]);
    let sad = per(sad_raw);
    let love_raw = count_words(&["love", "baby", "kiss", "heart", "forever", "darling", "girl", "beautiful"]);
    let love = per(love_raw);
    let dark_raw = count_words(&["dead", "death", "kill", "demon", "devil", "dark", "darkness", "grave", "evil", "blood", "opps"]);
    let dark = per(dark_raw);
    let party_raw = count_words(&["party", "club", "dance", "turn", "turnt", "lit", "drink", "drunk", "vibe", "vibes"]);

    let party = per(party_raw);
    let mut scored: Vec<(f32, SongLook, String)> = vec![
        (
            theme(&[P::Flame, P::Skull, P::Lightning, P::Bomb, P::Sword]) * 1.2 + dark * 0.8 + fast * 0.5 + drops * 0.35
                + if bpm >= 155.0 { 0.4 } else { 0.0 },
            look("Rage Strobe", "hyper", [255, 60, 70], [255, 170, 60], [255, 240, 235], [10, 0, 2], [255, 40, 60], 0.85, 1.45, 0.35, (false, true, true, true), Some("embers")),
            "loud, fast & aggressive".into(),
        ),
        (
            theme(&[P::CashStack, P::Diamond, P::WatchRolex, P::ChanelBag, P::Crown, P::SportsCar, P::MoneyBag, P::Ring, P::ChampagneBottle, P::PrivateJet, P::Yacht, P::Trophy]) * 0.7 + 0.3,
            look("Luxury Gold", "whip", [240, 190, 90], [255, 215, 120], [255, 248, 230], [18, 10, 2], [250, 205, 120], 0.75, 1.15, 0.3, (false, false, false, true), Some("money")),
            "the lyrics keep flexing money, cars & jewelry".into(),
        ),
        (
            theme(&[P::Ghost, P::MoonCrescent, P::Skull, P::Handcuffs, P::Eye]) * 1.4 + dark * 0.9 + (1.0 - hype) * 0.6,
            look("Midnight Noir", "whip", [150, 175, 210], [210, 220, 235], [245, 248, 255], [4, 6, 12], [180, 195, 220], 0.95, 1.35, 0.7, (false, false, true, false), Some("rain")),
            "dark, nocturnal lyrics".into(),
        ),
        (
            theme(&[P::Heart, P::Rose, P::Butterfly, P::Wings, P::Ring]) * 1.2 + love * 0.5 + melodic * 4.0,
            look("Dream Haze", "drift", [255, 140, 200], [255, 200, 170], [255, 240, 250], [40, 10, 50], [255, 190, 210], 0.7, 0.85, 0.25, (false, false, false, false), Some("hearts")),
            "melodic & romantic".into(),
        ),
        (
            theme(&[P::BrokenHeart, P::Cloud, P::OceanWave, P::Hourglass, P::Phone]) * 1.3 + sad * 0.9 + melodic * 2.5 + if bpm < 100.0 { 0.8 } else { 0.0 },
            look("Heartbreak Blue", "drift", [110, 160, 255], [170, 200, 255], [235, 242, 255], [2, 6, 25], [130, 170, 240], 0.85, 1.0, 0.45, (false, false, false, false), Some("rain")),
            "sad, reflective lyrics".into(),
        ),
        (
            theme(&[P::PlanetSaturn, P::AlienHead, P::Rocket, P::EarthGlobe, P::Pill, P::Eye, P::BladeStar]) * 1.4,
            look("Cosmic Trip", "hyper", [170, 110, 255], [90, 230, 255], [240, 235, 255], [12, 0, 30], [80, 220, 255], 0.8, 1.2, 0.3, (false, true, false, true), Some("stars")),
            "spacey, out-of-this-world lyrics".into(),
        ),
        (
            theme(&[P::Diamond, P::Snowflake, P::CrystalPrism]) * 1.6,
            look("Ice Out", "whip", [120, 225, 255], [210, 245, 255], [250, 254, 255], [2, 10, 22], [200, 245, 255], 0.85, 1.25, 0.2, (false, true, false, false), Some("snow")),
            "ice, diamonds & cold".into(),
        ),
        (
            theme(&[P::ChampagneBottle, P::Headphones, P::MusicNote, P::Dice, P::Microphone]) * 1.2 + party * 0.9 + fast * 0.4,
            look("Neon Club", "hyper", [255, 60, 220], [120, 255, 140], [250, 245, 255], [20, 0, 30], [80, 255, 160], 0.7, 1.3, 0.2, (false, true, false, true), Some("notes")),
            "party energy".into(),
        ),
        (
            theme(&[P::Guitar, P::Sunglasses, P::SunBurst, P::CitySkyline]) * 1.4 + if (85.0..120.0).contains(&bpm) { 0.9 } else { 0.0 },
            look("Retro VHS", "whip", [255, 150, 80], [90, 220, 210], [255, 245, 225], [20, 8, 30], [255, 170, 110], 0.6, 1.05, 0.8, (true, false, false, false), None),
            "retro, sunny, rock-tinged".into(),
        ),
    ];
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let (score, mut chosen, why) = scored.swap_remove(0);
    chosen.why = format!("{why} (score {score:.1}, {:.0}% hype lines, {:.0} BPM)", hype * 100.0, bpm);
    chosen
}

/// Text file shot list: every line's section, energy, camera, flow, punch & note.
pub fn shot_list(plan: &HyperPlan, lines: &[LrcLine]) -> String {
    let mut out = String::new();
    out.push_str("HYPER-ANALYZE SHOT LIST\n=======================\n");
    for s in &plan.summary {
        out.push_str(&format!("* {s}\n"));
    }
    out.push('\n');
    for (l, p) in lines.iter().zip(&plan.lines) {
        let bar = "█".repeat((p.intensity * 8.0).round() as usize);
        out.push_str(&format!(
            "{:>5}  {:<9} {:<8} {:<9} {:<8} | {}\n         {}\n",
            mmss(l.time_sec),
            p.section.label(),
            bar,
            format!("{:?}", p.camera),
            p.flow.label(),
            l.text.trim(),
            p.note
        ));
    }
    out
}

struct DeepOut {
    summary: Vec<String>,
    hook: Option<String>,
    gaps: Vec<(f64, f64)>,
}

fn syllables(word: &str) -> usize {
    let w: Vec<char> = word.to_lowercase().chars().filter(|c| c.is_alphabetic()).collect();
    if w.is_empty() {
        return 0;
    }
    let vowel = |c: char| "aeiouy".contains(c);
    let mut n: usize = 0;
    let mut prev = false;
    for &c in &w {
        let v = vowel(c);
        if v && !prev {
            n += 1;
        }
        prev = v;
    }
    if w.len() > 3 && w.ends_with(&['e']) && !w.ends_with(&['l', 'e']) && n > 1 {
        n = n.saturating_sub(1);
    }
    n.max(1)
}

/// Rhyme key: the last vowel group + everything after it ("stack" -> "ack", "money" -> "ey").
fn rhyme_key(word: &str) -> Option<String> {
    let w: Vec<char> = word.to_lowercase().chars().filter(|c| c.is_alphabetic()).collect();
    if w.len() < 2 {
        return None;
    }
    let vowel = |c: char| "aeiouy".contains(c);
    let mut i = w.len();
    while i > 0 && !vowel(w[i - 1]) {
        i -= 1;
    }
    while i > 1 && vowel(w[i - 2]) {
        i -= 1;
    }
    if i == 0 {
        return None;
    }
    let key: String = w[i - 1..].iter().collect();
    (key.len() >= 2).then_some(key)
}

const STOP: &[&str] = &[
    "the", "and", "you", "that", "this", "with", "for", "but", "not", "are", "was", "she", "her", "his",
    "him", "they", "them", "what", "when", "just", "like", "yeah", "got", "get", "all", "can", "don",
    "its", "it's", "i'm", "im", "your", "out", "now", "say", "one", "know", "too", "how", "who", "uh",
    "huh", "ooh", "woah", "oh", "ayy", "hey", "gon", "gonna", "wanna", "aint", "ain't",
    "done", "been", "bout", "cause", "cuz", "really", "still", "even", "some", "from", "have",
    "had", "will", "would", "could", "then", "than", "there", "their", "where", "here", "into",
    "onto", "off", "our", "ours", "mine", "these", "those", "who", "why", "did", "does", "doing",
    "cant", "dont", "wont", "didnt", "imma", "lil", "aye", "nah", "yuh", "yea", "yah", "let",
    "lets", "make", "made", "see", "way", "back", "too", "just", "only", "very", "much", "more",
];

fn deep_pass(
    plans: &mut [LinePlan],
    lines: &[LrcLine],
    f: &Features,
    beats: &[f64],
    downbeat_offset: usize,
    bpm: f32,
) -> DeepOut {
    let n = lines.len();
    let beat_len = 60.0 / bpm.max(30.0) as f64;
    let near_beat = |t: f64| -> Option<(usize, f64)> {
        let i = beats.partition_point(|&b| b < t);
        [i.checked_sub(1), Some(i)]
            .into_iter()
            .flatten()
            .filter_map(|k| beats.get(k).map(|&b| (k, (b - t).abs())))
            .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
    };
    let onset_hi = percentile(&f.onset, 0.92).max(1e-4);
    let durs: Vec<f32> = lines
        .iter()
        .flat_map(|l| l.words.iter().filter(|w| !w.is_adlib).map(|w| (w.end - w.start) as f32))
        .collect();
    let dur_med = percentile(&durs, 0.5).max(0.08);

    // Hook: most repeated meaningful word across chorus lines (or the whole song)
    let mut freq: HashMap<String, usize> = HashMap::new();
    for (l, p) in lines.iter().zip(plans.iter()) {
        let w = if matches!(p.section, Section::Chorus | Section::Drop) { 3 } else { 1 };
        for word in l.words.iter().filter(|w| !w.is_adlib) {
            let k = norm_text(&word.text);
            if k.len() >= 3 && !STOP.contains(&k.as_str()) {
                *freq.entry(k).or_insert(0) += w;
            }
        }
    }
    let hook = freq
        .iter()
        .filter(|(_, &c)| c >= 6)
        .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
        .map(|(k, _)| k.clone());

    // End-rhymes: last main word of each line vs. its neighbours
    let last_word: Vec<Option<(usize, String)>> = lines
        .iter()
        .map(|l| {
            l.words
                .iter()
                .enumerate()
                .rev()
                .find(|(_, w)| !w.is_adlib && w.text.chars().any(|c| c.is_alphabetic()))
                .map(|(i, w)| (i, norm_text(&w.text)))
        })
        .collect();
    let mut rhymes = vec![false; n];
    for i in 0..n {
        let Some((_, wi)) = &last_word[i] else { continue };
        let Some(ki) = rhyme_key(wi) else { continue };
        for j in [i.wrapping_sub(1), i + 1, i.wrapping_sub(2), i + 2] {
            if let Some(Some((_, wj))) = last_word.get(j) {
                if wj != wi && rhyme_key(wj).as_deref() == Some(ki.as_str()) {
                    rhymes[i] = true;
                }
            }
        }
    }

    let mut flow_counts: HashMap<Flow, usize> = HashMap::new();
    let mut held_total = 0usize;
    let mut on_beat_sum = 0.0f32;
    let mut triplet_lines = 0usize;
    for i in 0..n {
        let l = &lines[i];
        let main: Vec<usize> = (0..l.words.len()).filter(|&k| !l.words[k].is_adlib).collect();
        let p = &mut plans[i];
        // Flow
        let (t0, t1) = match (main.first(), main.last()) {
            (Some(&a), Some(&b)) => (l.words[a].start, l.words[b].end.max(l.words[a].start + 0.3)),
            _ => (l.time_sec, l.time_sec + 1.0),
        };
        let syl: usize = main.iter().map(|&k| syllables(&l.words[k].text)).sum();
        let sps = syl as f32 / (t1 - t0).max(0.3) as f32;
        let uniq: std::collections::HashSet<String> = main.iter().map(|&k| norm_text(&l.words[k].text)).collect();
        let held: Vec<bool> = (0..l.words.len())
            .map(|k| {
                let w = &l.words[k];
                !w.is_adlib && (w.end - w.start) as f32 > (dur_med * 2.8).max(0.6)
            })
            .collect();
        let n_held = held.iter().filter(|&&h| h).count();
        held_total += n_held;
        let flow = if main.len() >= 4 && (uniq.len() as f32) / (main.len() as f32) <= 0.5 {
            Flow::Chant
        } else if sps >= 6.3 {
            Flow::Chopper
        } else if sps >= 4.4 {
            Flow::Fast
        } else if n_held * 3 >= main.len().max(1) || sps < 2.0 {
            Flow::Melodic
        } else {
            Flow::Steady
        };
        *flow_counts.entry(flow).or_insert(0) += 1;

        // Beat alignment + triplets (inter-onset gaps near 1/3 or 2/3 of a beat)
        let mut on = 0usize;
        let mut trip = 0usize;
        let mut words = Vec::with_capacity(l.words.len());
        for (k, w) in l.words.iter().enumerate() {
            let nb = near_beat(w.start);
            let on_beat = nb.is_some_and(|(_, d)| d < 0.07);
            let downbeat = nb.is_some_and(|(bi, d)| d < 0.08 && bi % 4 == downbeat_offset % 4);
            if on_beat && !w.is_adlib {
                on += 1;
            }
            if k > 0 && !w.is_adlib {
                let ioi = (w.start - l.words[k - 1].start) / beat_len;
                let fr = ioi.fract();
                if (0.2..2.0).contains(&ioi) && ((fr - 0.333).abs() < 0.045 || (fr - 0.667).abs() < 0.045) {
                    trip += 1;
                }
            }
            let r = frame_range(w.start - 0.03, w.start + 0.08, f.onset.len());
            let hit = f.onset[r].iter().cloned().fold(0.0, f32::max) / onset_hi;
            let is_rhyme = rhymes[i] && last_word[i].as_ref().is_some_and(|(li, _)| *li == k);
            let is_hook = hook.as_deref().is_some_and(|h| norm_text(&w.text) == h);
            let emph = if p.punch_word == Some(k) {
                2
            } else if !w.is_adlib && (hit > 0.75 || downbeat || is_rhyme || held[k] || is_hook) {
                1
            } else {
                0
            };
            words.push(WordPlan { emph, held: held[k], rhyme: is_rhyme, hook: is_hook, on_beat, downbeat });
        }
        let triplet = main.len() >= 6 && trip * 2 >= main.len();
        if triplet {
            triplet_lines += 1;
        }
        let on_beat = on as f32 / main.len().max(1) as f32;
        on_beat_sum += on_beat;

        // Camera lead: start the move ON a beat (prefer the downbeat) 0.15-0.6s before the line
        let start = l.words.first().map(|w| w.start).unwrap_or(l.time_sec);
        let mut lead = 0.30f32;
        let mut best = f32::MAX;
        let bi = beats.partition_point(|&b| b < start);
        for k in bi.saturating_sub(4)..bi {
            let d = (start - beats[k]) as f32;
            if (0.15..=0.62).contains(&d) {
                let score = (d - 0.32).abs() - if k % 4 == downbeat_offset % 4 { 0.12 } else { 0.0 };
                if score < best {
                    best = score;
                    lead = d;
                }
            }
        }

        let calm = matches!(p.section, Section::Intro | Section::Outro | Section::Breakdown | Section::Bridge);
        let snap = match flow {
            Flow::Chopper => 1.35,
            Flow::Fast | Flow::Chant => 1.2,
            Flow::Melodic => 0.7,
            Flow::Steady => 1.0,
        } * (0.8 + p.intensity * 0.4);
        let shake = match p.section {
            Section::Drop => 1.7,
            Section::Chorus => 1.25,
            Section::PreChorus => 1.1,
            Section::Verse => 0.9,
            _ => 0.4,
        } + if matches!(flow, Flow::Chopper | Flow::Chant) { 0.25 } else { 0.0 };
        let text_fx = match (p.section, flow) {
            (Section::Drop, _) => Some(if i % 2 == 0 { 6 } else { 2 }),
            (Section::Chorus, Flow::Melodic) => Some(8),
            (Section::Chorus, _) => Some(if i % 2 == 0 { 8 } else { 1 }),
            (_, Flow::Chopper) => Some(if i % 2 == 0 { 7 } else { 11 }),
            (_, Flow::Melodic) => Some(if i % 2 == 0 { 5 } else { 3 }),
            _ if calm => Some(if i % 2 == 0 { 10 } else { 12 }),
            _ => None,
        };

        let punch = p.punch_word.and_then(|k| l.words.get(k)).map(|w| w.text.trim().to_uppercase());
        let mut note = format!("{} · {} flow", p.section.label(), flow.label());
        if triplet {
            note.push_str(" (triplets)");
        }
        note.push_str(&format!(" · {:.0}% on beat · {:?} lands on a beat", on_beat * 100.0, p.camera));
        if let Some(pw) = punch {
            note.push_str(&format!(" · punch \"{pw}\""));
        }
        if rhymes[i] {
            if let Some((_, w)) = &last_word[i] {
                note.push_str(&format!(" · rhyme \"{w}\""));
            }
        }
        if n_held > 0 {
            note.push_str(&format!(" · {n_held} held note{}", if n_held == 1 { "" } else { "s" }));
        }

        p.flow = flow;
        p.syllables_per_sec = sps;
        p.on_beat = on_beat;
        p.triplet = triplet;
        p.cam_lead = lead;
        p.snap = snap;
        p.shake = shake;
        p.text_fx = text_fx;
        p.words = words;
        p.note = note;
        // Hook lines in choruses always get the giant echo word
        if hook.is_some() && p.words.iter().any(|w| w.hook) && matches!(p.section, Section::Chorus | Section::Drop) {
            p.echo = true;
        }
    }

    // Instrumental breaks (no vocals for > 2.5s)
    let mut gaps = Vec::new();
    for i in 0..n.saturating_sub(1) {
        let end = lines[i].words.last().map(|w| w.end).unwrap_or(lines[i].time_sec + 1.0);
        let next = lines[i + 1].words.first().map(|w| w.start).unwrap_or(lines[i + 1].time_sec);
        if next - end > 2.5 {
            gaps.push((end + 0.2, next - 0.35));
        }
    }

    let mut flows: Vec<(Flow, usize)> = flow_counts.into_iter().collect();
    flows.sort_by(|a, b| b.1.cmp(&a.1));
    let mut summary = vec![
        format!(
            "Vocal flow: {}{}",
            flows.iter().map(|(f, c)| format!("{} ×{c}", f.label())).collect::<Vec<_>>().join(", "),
            if triplet_lines > 0 { format!(" · triplet flow in {triplet_lines} line{}", if triplet_lines == 1 { "" } else { "s" }) } else { String::new() }
        ),
        format!(
            "{:.0}% of words land on the beat · every camera move is timed to start on a beat",
            on_beat_sum / n.max(1) as f32 * 100.0
        ),
        format!(
            "{} end-rhymes glow gold · {} held notes shimmer · repeated words refill in place",
            rhymes.iter().filter(|&&r| r).count(),
            held_total
        ),
    ];
    if let Some(h) = &hook {
        summary.push(format!("Hook: \"{}\" — becomes the giant echo word in choruses", h.to_uppercase()));
    }
    if !gaps.is_empty() {
        summary.push(format!(
            "{} instrumental break{} ({}) → camera orbits & hits on the beat",
            gaps.len(),
            if gaps.len() == 1 { "" } else { "s" },
            gaps.iter().map(|g| mmss(g.0)).collect::<Vec<_>>().join(", ")
        ));
    }
    DeepOut { summary, hook, gaps }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::LrcWord;

    #[test]
    fn finds_tempo_and_structure_on_synthetic_song() {
        // 120 BPM kick track: quiet first 8s, loud after (a "drop")
        let secs = 24usize;
        let mut pcm = vec![0.0f32; SR * secs];
        let beat = SR / 2;
        for (i, s) in pcm.iter_mut().enumerate() {
            let t_in = i % beat;
            let loud = if i > SR * 8 { 0.9 } else { 0.15 };
            let env = (-(t_in as f32) / 900.0).exp();
            *s = (2.0 * std::f32::consts::PI * 55.0 * i as f32 / SR as f32).sin() * env * loud;
        }
        let f = features(&pcm);
        let bi = track_beats(&f);
        let (bpm, beats) = (bi.bpm, bi.beats.clone());
        let st = audio_structure(&f, &bi);
        assert!(!st.bars.is_empty());
        assert!((bpm - 120.0).abs() < 4.0 || (bpm - 60.0).abs() < 3.0 || (bpm - 240.0).abs() < 8.0, "bpm {bpm}");
        assert!(beats.len() > 10);

        let mk = |t: f64, txt: &str| LrcLine {
            time_sec: t,
            text: txt.into(),
            words: txt
                .split(' ')
                .enumerate()
                .map(|(k, w)| LrcWord { text: w.into(), start: t + k as f64 * 0.3, end: t + k as f64 * 0.3 + 0.25, is_adlib: false })
                .collect(),
            aligned: true,
            audio_matched: true,
        };
        let lines = vec![
            mk(1.0, "quiet start here"),
            mk(4.5, "slowly coming up"),
            mk(9.0, "we go up now"),
            mk(12.0, "hands in the air"),
            mk(15.0, "we go up now"),
            mk(18.0, "hands in the air"),
        ];
        let lf = line_features(&f, &lines);
        assert!(lf[3].energy > lf[0].energy * 2.0);
        let keys: Vec<String> = lines.iter().map(|l| norm_text(&l.text)).collect();
        assert_eq!(keys[2], keys[4]);
    }
}
