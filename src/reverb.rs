//! Procedural studio impulse-response (IR) synthesizer and FFmpeg `afir`
//! convolution reverb graph builder.
//!
//! Replaces discrete multi-tap `aecho` slapback with true partitioned-FFT
//! convolution using cached 48 kHz 32-bit float `WAVE_FORMAT_EXTENSIBLE`
//! stereo and 5.1(side) impulse responses:
//! - Acoustic pre-delay so dry vocals and transients cut through cleanly
//! - Asymmetric Schroeder-diffused early reflections for realistic room geometry
//! - 3-band frequency-dependent RT60 diffuse tail (warm mids, fast-damped highs)
//! - Progressive air-absorption low-pass damping over time (no sibilant hiss)
//! - Clean 2nd-order Butterworth high-pass so kicks & 808s stay tight and punchy
//! - Frequency-dependent stereo decorrelation (grounded low-mids, wide 3D highs)
//! - Energy-normalized wet level + transparent lookahead peak limiter (zero clipping)

use crate::{cache::audio_dir, dsp::ReverbMode};
use std::{
    f64::consts::{FRAC_1_SQRT_2, PI, TAU},
    fs,
    path::{Path, PathBuf},
};

const IR_SAMPLE_RATE: u32 = 48_000;
const IR_VERSION: &str = "v1";
/// `-ln(0.001)` — amplitude decay constant for exact `-60 dB` at `t = RT60`.
const LN_1000: f64 = 6.907_755_278_982_137;

/// Acoustic design parameters for one reverb preset.
#[derive(Debug, Clone, Copy)]
struct ReverbSpec {
    slug: &'static str,
    length_sec: f64,
    pre_delay_ms: f64,
    early_end_ms: f64,
    early_taps: usize,
    early_mix: f64,
    late_attack_ms: f64,
    rt60_low: f64,
    rt60_mid: f64,
    rt60_high: f64,
    highpass_hz: f64,
    lowpass_hz: f64,
    air_start_hz: f64,
    air_end_hz: f64,
    stereo_cross: f64,
    dry_weight: f64,
    wet_weight: f64,
    seed: u64,
}

impl ReverbSpec {
    fn for_mode(mode: ReverbMode) -> Option<Self> {
        match mode {
            ReverbMode::Off => None,
            ReverbMode::Room => Some(Self {
                slug: "room",
                length_sec: 1.15,
                pre_delay_ms: 10.0,
                early_end_ms: 52.0,
                early_taps: 16,
                early_mix: 0.42,
                late_attack_ms: 18.0,
                rt60_low: 0.62,
                rt60_mid: 0.56,
                rt60_high: 0.26,
                highpass_hz: 175.0,
                lowpass_hz: 8_800.0,
                air_start_hz: 9_200.0,
                air_end_hz: 3_000.0,
                stereo_cross: 0.20,
                dry_weight: 0.92,
                wet_weight: 0.30,
                seed: 0x524F_4F4D_0001_u64,
            }),
            ReverbMode::Hall => Some(Self {
                slug: "hall",
                length_sec: 2.45,
                pre_delay_ms: 22.0,
                early_end_ms: 90.0,
                early_taps: 20,
                early_mix: 0.34,
                late_attack_ms: 42.0,
                rt60_low: 1.68,
                rt60_mid: 1.52,
                rt60_high: 0.62,
                highpass_hz: 170.0,
                lowpass_hz: 7_400.0,
                air_start_hz: 7_800.0,
                air_end_hz: 2_100.0,
                stereo_cross: 0.26,
                dry_weight: 0.87,
                wet_weight: 0.45,
                seed: 0x4841_4C4C_0002_u64,
            }),
            ReverbMode::Cathedral => Some(Self {
                slug: "cathedral",
                length_sec: 4.00,
                pre_delay_ms: 36.0,
                early_end_ms: 130.0,
                early_taps: 24,
                early_mix: 0.28,
                late_attack_ms: 78.0,
                rt60_low: 3.15,
                rt60_mid: 2.80,
                rt60_high: 1.05,
                highpass_hz: 210.0,
                lowpass_hz: 6_000.0,
                air_start_hz: 6_400.0,
                air_end_hz: 1_550.0,
                stereo_cross: 0.32,
                dry_weight: 0.80,
                wet_weight: 0.58,
                seed: 0x4341_5448_0003_u64,
            }),
        }
    }
}

/// Deterministic SplitMix64 PRNG with Box-Muller Gaussian sampling.
struct Rng {
    state: u64,
    spare: Option<f64>,
}

impl Rng {
    fn new(seed: u64) -> Self {
        Self {
            state: seed.wrapping_add(0x9E37_79B9_7F4A_7C15),
            spare: None,
        }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform float in `(0, 1)`.
    fn next_f64(&mut self) -> f64 {
        // 53-bit mantissa precision, strictly positive for `ln()`.
        (((self.next_u64() >> 11) as f64) + 0.5) / ((1u64 << 53) as f64)
    }

    /// Standard normal `N(0, 1)`.
    fn next_gaussian(&mut self) -> f64 {
        if let Some(s) = self.spare.take() {
            return s;
        }
        let u1 = self.next_f64().max(1e-12);
        let u2 = self.next_f64();
        let r = (-2.0 * u1.ln()).sqrt();
        let theta = TAU * u2;
        self.spare = Some(r * theta.sin());
        r * theta.cos()
    }
}

/// 2nd-order biquad filter (Direct Form II Transposed).
#[derive(Clone, Copy)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    fn highpass(fs: f64, fc: f64, q: f64) -> Self {
        let w0 = TAU * (fc / fs).clamp(0.0001, 0.49);
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: (1.0 + cos_w0) * 0.5 / a0,
            b1: -(1.0 + cos_w0) / a0,
            b2: (1.0 + cos_w0) * 0.5 / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn lowpass(fs: f64, fc: f64, q: f64) -> Self {
        let w0 = TAU * (fc / fs).clamp(0.0001, 0.49);
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: (1.0 - cos_w0) * 0.5 / a0,
            b1: (1.0 - cos_w0) / a0,
            b2: (1.0 - cos_w0) * 0.5 / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// Simple 1-pole low-pass filter used for complementary crossover splitting
/// and time-varying air-absorption damping.
#[derive(Clone, Copy)]
struct OnePoleLp {
    y: f64,
}

impl OnePoleLp {
    fn new() -> Self {
        Self { y: 0.0 }
    }

    #[inline]
    fn process_with_alpha(&mut self, x: f64, alpha: f64) -> f64 {
        self.y += alpha * (x - self.y);
        self.y
    }

    #[inline]
    fn alpha_for_hz(fs: f64, fc: f64) -> f64 {
        let w = TAU * (fc / fs).clamp(0.0001, 0.49);
        1.0 - (-w).exp()
    }
}

/// Short Schroeder allpass diffuser to smooth discrete early reflections into
/// a natural, non-metallic acoustic cluster.
struct Allpass {
    buf: Vec<f64>,
    idx: usize,
    g: f64,
}

impl Allpass {
    fn new(delay_samples: usize, g: f64) -> Self {
        Self {
            buf: vec![0.0; delay_samples.max(1)],
            idx: 0,
            g,
        }
    }

    #[inline]
    fn process(&mut self, x: f64) -> f64 {
        let d = self.buf[self.idx];
        let v = x + self.g * d;
        self.buf[self.idx] = v;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        d - self.g * v
    }
}

/// Synthesizes one acoustic channel's unnormalized impulse response.
fn synthesize_channel(
    spec: ReverbSpec,
    n_samples: usize,
    ch_idx: usize,
    extra_pre_delay_ms: f64,
    common_low: &[f64],
) -> Vec<f64> {
    let fs = IR_SAMPLE_RATE as f64;
    let mut rng = Rng::new(spec.seed ^ ((ch_idx as u64 + 1).wrapping_mul(0xD1B5_4A32_D192_ED03)));

    let pre_delay_samples = (((spec.pre_delay_ms + extra_pre_delay_ms) * 0.001) * fs).round() as usize;
    let early_end_samples = (((spec.early_end_ms + extra_pre_delay_ms) * 0.001) * fs)
        .round()
        .min((n_samples - 1) as f64) as usize;

    // 1. Early reflections: image-source inspired cluster with quadratic density growth
    //    and alternating polarities, passed through 3 channel-unique prime Schroeder allpasses.
    let mut early = vec![0.0_f64; n_samples];
    let early_span = early_end_samples.saturating_sub(pre_delay_samples).max(1);
    for k in 0..spec.early_taps {
        // Density increases over time (more room reflections at larger radii).
        let u = (k as f64 + 0.35 + 0.55 * rng.next_f64()) / (spec.early_taps as f64);
        let frac = u.powf(1.35).clamp(0.0, 1.0);
        let pos = pre_delay_samples + (frac * early_span as f64).round() as usize;
        if pos < n_samples {
            let t_rel = (pos - pre_delay_samples) as f64 / fs;
            let amp = (-LN_1000 * t_rel / (spec.rt60_mid * 0.75)).exp()
                * (0.65 + 0.35 * rng.next_f64());
            let sign = if (k + ch_idx) % 2 == 0 { 1.0 } else { -1.0 };
            early[pos] += sign * amp;
        }
    }

    // Channel-distinct prime-ish allpass delays (in samples at 48 kHz: ~2.9–11.5 ms)
    let ap_base = [139usize, 263, 419];
    let ap_off = [0usize, 17, 29, 41, 53, 67][ch_idx % 6];
    let mut ap1 = Allpass::new(ap_base[0] + ap_off, 0.52);
    let mut ap2 = Allpass::new(ap_base[1] + ap_off * 2, 0.55);
    let mut ap3 = Allpass::new(ap_base[2] + ap_off * 3, 0.50);
    let mut early_lp = Biquad::lowpass(fs, spec.lowpass_hz * 1.15, FRAC_1_SQRT_2);
    for s in &mut early {
        let d = ap3.process(ap2.process(ap1.process(*s)));
        *s = early_lp.process(d);
    }

    // 2. Late diffuse tail: exact complementary 3-band Gaussian noise with per-band RT60
    //    and smooth onset bloom so the tail swells seamlessly behind the early cluster.
    let alpha_lo = OnePoleLp::alpha_for_hz(fs, 620.0);
    let alpha_mid = OnePoleLp::alpha_for_hz(fs, 3_400.0);
    let mut lp_lo = OnePoleLp::new();
    let mut lp_mid = OnePoleLp::new();
    let mut air_lp = OnePoleLp::new();

    let late_start = pre_delay_samples + ((spec.pre_delay_ms * 0.35 * 0.001) * fs) as usize;
    let attack_sec = (spec.late_attack_ms * 0.001).max(0.004);
    let tail_dur = ((n_samples.saturating_sub(late_start)) as f64 / fs).max(0.1);

    let mut late = vec![0.0_f64; n_samples];
    for i in late_start..n_samples {
        let t = (i - late_start) as f64 / fs;
        let bloom = 1.0 - (-t / attack_sec).exp();

        let w = rng.next_gaussian();
        let b_lo = lp_lo.process_with_alpha(w, alpha_lo);
        let b_up = lp_mid.process_with_alpha(w, alpha_mid);
        let b_mid = b_up - b_lo;
        let b_hi = w - b_up;

        let e_lo = (-LN_1000 * t / spec.rt60_low).exp();
        let e_mid = (-LN_1000 * t / spec.rt60_mid).exp();
        let e_hi = (-LN_1000 * t / spec.rt60_high).exp();

        // Blend subtle shared low-mid warmth (~30% below 260 Hz) for natural IACC on headphones
        let sample = bloom * (b_lo * e_lo + b_mid * e_mid + b_hi * e_hi) + 0.30 * common_low[i];

        // Progressive air absorption: tail smoothly darkens as sound bounces further
        let progress = (t / tail_dur).clamp(0.0, 1.0);
        let air_hz = spec.air_start_hz * (spec.air_end_hz / spec.air_start_hz).powf(progress);
        let air_alpha = OnePoleLp::alpha_for_hz(fs, air_hz);
        late[i] = air_lp.process_with_alpha(sample, air_alpha);
    }

    // Balance early vs late by RMS before combining so `early_mix` is predictable
    let early_rms = (early.iter().map(|v| v * v).sum::<f64>()).sqrt().max(1e-12);
    let late_rms = (late.iter().map(|v| v * v).sum::<f64>()).sqrt().max(1e-12);

    let mut out = vec![0.0_f64; n_samples];
    let late_mix = (1.0 - spec.early_mix * spec.early_mix).max(0.1).sqrt();
    for i in 0..n_samples {
        out[i] = spec.early_mix * (early[i] / early_rms) + late_mix * (late[i] / late_rms);
    }

    // 3. Master tonal conditioning: clean Butterworth HPF (no muddy sub-bass bloom)
    //    + gentle LPF (no harsh treble/sibilance).
    let mut hp = Biquad::highpass(fs, spec.highpass_hz, FRAC_1_SQRT_2);
    let mut lp = Biquad::lowpass(fs, spec.lowpass_hz, FRAC_1_SQRT_2);
    for s in &mut out {
        *s = lp.process(hp.process(*s));
    }

    // 4. Clean cosine fade-out on the last 10% of the buffer + exact zero before pre-delay
    let fade_len = (n_samples / 10).max(64);
    let fade_start = n_samples.saturating_sub(fade_len);
    for i in fade_start..n_samples {
        let p = (i - fade_start) as f64 / fade_len as f64;
        out[i] *= 0.5 * (1.0 + (PI * p).cos());
    }
    for s in out.iter_mut().take(pre_delay_samples.min(n_samples)) {
        *s = 0.0;
    }

    // 5. Remove any residual DC offset across active samples
    let active = n_samples.saturating_sub(pre_delay_samples).max(1);
    let mean = out[pre_delay_samples.min(n_samples)..].iter().sum::<f64>() / active as f64;
    for s in out.iter_mut().skip(pre_delay_samples.min(n_samples)) {
        *s -= mean;
    }

    out
}

/// Generates the shared low-frequency room warmth component (<260 Hz) for natural IACC.
fn synthesize_common_low(spec: ReverbSpec, n_samples: usize) -> Vec<f64> {
    let fs = IR_SAMPLE_RATE as f64;
    let mut rng = Rng::new(spec.seed ^ 0xA076_1D64_78BD_642F);
    let mut lp = Biquad::lowpass(fs, 260.0, FRAC_1_SQRT_2);
    let late_start = ((spec.pre_delay_ms * 1.35 * 0.001) * fs).round() as usize;
    let attack_sec = (spec.late_attack_ms * 0.001).max(0.004);
    let mut buf = vec![0.0_f64; n_samples];
    for (i, slot) in buf.iter_mut().enumerate().skip(late_start.min(n_samples)) {
        let t = (i - late_start) as f64 / fs;
        let bloom = 1.0 - (-t / attack_sec).exp();
        let env = (-LN_1000 * t / spec.rt60_low).exp();
        *slot = lp.process(rng.next_gaussian()) * bloom * env;
    }
    buf
}

/// Synthesizes energy-normalized interleaved 32-bit float IR samples for stereo (2ch)
/// or 5.1(side) (6ch: FL, FR, FC, LFE=0, SL, SR).
fn synthesize_ir(spec: ReverbSpec, surround_51: bool) -> (u16, u32, Vec<f32>) {
    let n_samples = ((spec.length_sec * IR_SAMPLE_RATE as f64).round() as usize).max(1024);
    let common_low = synthesize_common_low(spec, n_samples);

    let (channels, channel_mask, mut tracks): (u16, u32, Vec<Vec<f64>>) = if surround_51 {
        // 5.1(side): FL, FR, FC, LFE (silent), SL, SR
        let fl = synthesize_channel(spec, n_samples, 0, 0.0, &common_low);
        let fr = synthesize_channel(spec, n_samples, 1, 0.0, &common_low);
        let mut fc = synthesize_channel(spec, n_samples, 2, 0.0, &common_low);
        let lfe = vec![0.0_f64; n_samples];
        let mut sl = synthesize_channel(spec, n_samples, 4, 6.0, &common_low);
        let mut sr = synthesize_channel(spec, n_samples, 5, 6.0, &common_low);

        // Keep center vocals clearer and surround channels slightly more enveloping.
        for s in &mut fc {
            *s *= 0.76;
        }
        for s in &mut sl {
            *s *= 1.12;
        }
        for s in &mut sr {
            *s *= 1.12;
        }
        (6, 0x060F, vec![fl, fr, fc, lfe, sl, sr])
    } else {
        let l = synthesize_channel(spec, n_samples, 0, 0.0, &common_low);
        let r = synthesize_channel(spec, n_samples, 1, 0.0, &common_low);
        (2, 0x0003, vec![l, r])
    };

    // Broadband Parseval RMS normalization across active (non-LFE) channels so
    // convolving unity-RMS audio produces unity-RMS wet output across all modes.
    let active_channels = if surround_51 { 5.0 } else { 2.0 };
    let total_energy: f64 = tracks
        .iter()
        .enumerate()
        .filter(|(idx, _)| !(surround_51 && *idx == 3))
        .map(|(_, ch)| ch.iter().map(|v| v * v).sum::<f64>())
        .sum();
    let mean_rms = (total_energy / active_channels).sqrt().max(1e-12);
    let norm = 1.0 / mean_rms;

    for ch in &mut tracks {
        for s in ch.iter_mut() {
            *s *= norm;
        }
    }

    let mut interleaved = Vec::with_capacity(n_samples * channels as usize);
    for i in 0..n_samples {
        for ch in &tracks {
            interleaved.push(ch[i] as f32);
        }
    }
    (channels, channel_mask, interleaved)
}

/// Writes an IEEE-754 32-bit float `WAVE_FORMAT_EXTENSIBLE` WAV file with explicit
/// speaker mask so FFmpeg reads the exact channel layout with zero warnings.
fn write_wav_extensible_f32(
    path: &Path,
    channels: u16,
    sample_rate: u32,
    channel_mask: u32,
    samples: &[f32],
) -> std::io::Result<()> {
    let data_bytes = (samples.len() * 4) as u32;
    let fmt_size: u32 = 40; // 16 base + 2 cbSize + 22 extension
    let riff_size: u32 = 4 + (8 + fmt_size) + (8 + data_bytes);
    let block_align: u16 = channels * 4;
    let byte_rate: u32 = sample_rate * block_align as u32;

    let mut buf = Vec::with_capacity((riff_size + 8) as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&riff_size.to_le_bytes());
    buf.extend_from_slice(b"WAVE");

    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&fmt_size.to_le_bytes());
    buf.extend_from_slice(&0xFFFEu16.to_le_bytes()); // WAVE_FORMAT_EXTENSIBLE
    buf.extend_from_slice(&channels.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&block_align.to_le_bytes());
    buf.extend_from_slice(&32u16.to_le_bytes()); // bits per sample
    buf.extend_from_slice(&22u16.to_le_bytes()); // cbSize
    buf.extend_from_slice(&32u16.to_le_bytes()); // wValidBitsPerSample
    buf.extend_from_slice(&channel_mask.to_le_bytes());
    // KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: 00000003-0000-0010-8000-00aa00389b71
    buf.extend_from_slice(&[
        0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b,
        0x71,
    ]);

    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        buf.extend_from_slice(&s.to_le_bytes());
    }

    // Atomic write via PID-unique temp file so concurrent itmp instances never collide.
    let tmp = path.with_extension(format!("wav.tmp.{}", std::process::id()));
    fs::write(&tmp, &buf)?;
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(&tmp);
        // Another instance may have raced and finished writing the exact same IR.
        if !path.is_file() {
            fs::write(path, &buf)?;
        }
    }
    Ok(())
}

/// Ensures the requested IR WAV exists on disk in `<audio_dir>/.reverb-ir/` and returns its path.
pub fn ensure_ir_file(mode: ReverbMode, surround_51: bool) -> Option<PathBuf> {
    let spec = ReverbSpec::for_mode(mode)?;
    let dir = audio_dir().join(".reverb-ir");
    let layout = if surround_51 { "51" } else { "stereo" };
    let path = dir.join(format!("{}-{layout}-{IR_VERSION}.wav", spec.slug));
    if path.is_file() && fs::metadata(&path).map(|m| m.len() > 1024).unwrap_or(false) {
        return Some(path);
    }
    fs::create_dir_all(&dir).ok()?;
    let (channels, mask, samples) = synthesize_ir(spec, surround_51);
    write_wav_extensible_f32(&path, channels, IR_SAMPLE_RATE, mask, &samples).ok()?;
    Some(path)
}

/// Escapes a filesystem path for FFmpeg's two-level `lavfi` filtergraph + `amovie` option parser.
fn escape_amovie_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut out = String::with_capacity(raw.len() + 8);
    out.push('\'');
    for ch in raw.chars() {
        match ch {
            // Forward slashes work cleanly on Windows and Unix in FFmpeg `amovie`.
            '\\' => out.push('/'),
            // Level-2 option separator escape inside Level-1 single quotes.
            ':' => out.push_str("\\:"),
            // Exit quote, insert escaped single quote, re-enter quote.
            '\'' => out.push_str("'\\\\\\''"),
            _ => out.push(ch),
        }
    }
    out.push('\'');
    out
}

/// Builds the standalone FFmpeg `lavfi` filter graph for `mode`, using real FFT convolution
/// (`amovie` + `afir`) with a graceful pure-filter fallback if IR caching is unavailable.
pub fn build_filter_graph(mode: ReverbMode, surround_51: bool) -> Option<String> {
    let spec = ReverbSpec::for_mode(mode)?;

    if let Some(ir_path) = ensure_ir_file(mode, surround_51) {
        let escaped = escape_amovie_path(&ir_path);
        let dry = spec.dry_weight;
        let wet = spec.wet_weight;
        let limiter = "alimiter=limit=0.96:attack=4:release=50:asc=true:level=false";

        if surround_51 {
            // Lightly bleed front-center vocals into FL/FR/SL/SR wet sends so voices bloom
            // naturally around the room while LFE (c3) stays 100% dry & tight.
            return Some(format!(
                "aformat=sample_fmts=fltp:channel_layouts=5.1(side),asplit[rdry][rw];\
                 [rw]pan=5.1(side)|c0=0.78*c0+0.14*c1+0.20*c2|c1=0.14*c0+0.78*c1+0.20*c2|c2=0.72*c2+0.12*c0+0.12*c1|c3=0*c3|c4=0.65*c4+0.24*c0+0.18*c2|c5=0.65*c5+0.24*c1+0.18*c2[rsend];\
                 amovie=filename={escaped}[rir];\
                 [rsend][rir]afir=dry=1:wet=1:irnorm=-1:minp=1024:maxp=8192[rwet];\
                 [rdry][rwet]amix=inputs=2:weights={dry:.2} {wet:.2}:normalize=0,{limiter},aformat=sample_fmts=fltp"
            ));
        }

        let keep = 1.0 - spec.stereo_cross;
        let cross = spec.stereo_cross;
        return Some(format!(
            "aformat=sample_fmts=fltp:channel_layouts=stereo,asplit[rdry][rw];\
             [rw]pan=stereo|c0={keep:.2}*c0+{cross:.2}*c1|c1={cross:.2}*c0+{keep:.2}*c1[rsend];\
             amovie=filename={escaped}[rir];\
             [rsend][rir]afir=dry=1:wet=1:irnorm=-1:minp=1024:maxp=8192[rwet];\
             [rdry][rwet]amix=inputs=2:weights={dry:.2} {wet:.2}:normalize=0,{limiter},aformat=sample_fmts=fltp"
        ));
    }

    // Fallback if cache dir is unwritable: damped, band-limited parallel echo + limiter
    // (still far cleaner than unfiltered raw aecho).
    let (delays, decays, dry, wet) = match mode {
        ReverbMode::Off => return None,
        ReverbMode::Room => ("29|47|71", "0.26|0.19|0.12", 0.88, 0.30),
        ReverbMode::Hall => ("43|79|127|181", "0.34|0.25|0.18|0.12", 0.82, 0.42),
        ReverbMode::Cathedral => ("61|113|179|257", "0.42|0.33|0.24|0.16", 0.76, 0.52),
    };
    Some(format!(
        "asplit[rdry][rw];\
         [rw]highpass=f=180,lowpass=f=5500,aecho=0.8:0.8:{delays}:{decays}[rwet];\
         [rdry][rwet]amix=inputs=2:weights={dry:.2} {wet:.2}:normalize=0,\
         alimiter=limit=0.96:attack=4:release=50:asc=true:level=false"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ir_synthesis_has_unit_rms_pre_delay_and_stereo_decorrelation() {
        for mode in [ReverbMode::Room, ReverbMode::Hall, ReverbMode::Cathedral] {
            let spec = ReverbSpec::for_mode(mode).unwrap();
            let (ch, mask, samples) = synthesize_ir(spec, false);
            assert_eq!(ch, 2);
            assert_eq!(mask, 0x0003);
            let n = samples.len() / 2;

            // Pre-delay silence check
            let pre = ((spec.pre_delay_ms * 0.001) * IR_SAMPLE_RATE as f64).round() as usize;
            assert!(samples[..pre * 2].iter().all(|&s| s == 0.0));

            // Unity RMS normalization check
            let e_l: f64 = samples.iter().step_by(2).map(|&s| (s as f64).powi(2)).sum();
            let e_r: f64 = samples
                .iter()
                .skip(1)
                .step_by(2)
                .map(|&s| (s as f64).powi(2))
                .sum();
            let mean_rms = ((e_l + e_r) * 0.5).sqrt();
            assert!(
                (mean_rms - 1.0).abs() < 1e-3,
                "{mode:?} mean_rms={mean_rms}"
            );

            // Stereo decorrelation: |corr(L, R)| should be low (< 0.25) so image is wide & lush
            let dot: f64 = (0..n)
                .map(|i| samples[i * 2] as f64 * samples[i * 2 + 1] as f64)
                .sum();
            let corr = dot / (e_l * e_r).sqrt();
            assert!(
                corr.abs() < 0.25,
                "{mode:?} stereo correlation too high: {corr}"
            );

            // Tail decays smoothly to near-zero by the end of the IR
            let tail_rms = (samples[(n - 480) * 2..]
                .iter()
                .map(|&s| (s as f64).powi(2))
                .sum::<f64>()
                / 960.0)
                .sqrt();
            assert!(tail_rms < 1e-3, "{mode:?} tail didn't fade out: {tail_rms}");
        }
    }

    #[test]
    fn surround_ir_keeps_lfe_completely_silent() {
        let spec = ReverbSpec::for_mode(ReverbMode::Hall).unwrap();
        let (ch, mask, samples) = synthesize_ir(spec, true);
        assert_eq!(ch, 6);
        assert_eq!(mask, 0x060F);
        let n = samples.len() / 6;
        let lfe_energy: f64 = (0..n).map(|i| (samples[i * 6 + 3] as f64).powi(2)).sum();
        assert_eq!(lfe_energy, 0.0);
        let sl_energy: f64 = (0..n).map(|i| (samples[i * 6 + 4] as f64).powi(2)).sum();
        assert!(sl_energy > 0.5);
    }

    #[test]
    fn amovie_path_escaping_handles_spaces_colons_and_backslashes() {
        let p = Path::new(r"C:\Users\my name\itmp\hall-stereo-v1.wav");
        assert_eq!(
            escape_amovie_path(p),
            r"'C\:/Users/my name/itmp/hall-stereo-v1.wav'"
        );
    }
}
