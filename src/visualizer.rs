//! Real audio-reactive spectrum analyzer and multi-mode terminal visualizer.
//!
//! Decodes each track in the background with `ffmpeg` into 22.05 kHz mono PCM,
//! computes a 512-point radix-2 FFT every 33 ms (~30 Hz), and bins the spectrum
//! into 24 logarithmic frequency bands. At render time (60 fps), frames are
//! smoothly interpolated with snappy attack, smooth decay, and gravity peak caps.

use crate::{
    eq::Equalizer,
    theme::{mix, Theme},
};
use ratatui::{
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};
use serde::{Deserialize, Serialize};
use std::{
    f32::consts::PI,
    path::Path,
    process::{Command, Stdio},
};

pub const SPECTRUM_BANDS: usize = 24;
const SAMPLE_RATE: usize = 22_050;
const FFT_SIZE: usize = 512;
const HOP_SIZE: usize = 735; // 33.33 ms per frame (30 fps)
const FRAME_SEC: f64 = HOP_SIZE as f64 / SAMPLE_RATE as f64;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VizMode {
    #[default]
    Bars,
    Mirror,
    Wave,
    Pulse,
}

impl VizMode {
    pub const ALL: [VizMode; 4] = [VizMode::Bars, VizMode::Mirror, VizMode::Wave, VizMode::Pulse];

    pub fn next(self) -> Self {
        match self {
            VizMode::Bars => VizMode::Mirror,
            VizMode::Mirror => VizMode::Wave,
            VizMode::Wave => VizMode::Pulse,
            VizMode::Pulse => VizMode::Bars,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            VizMode::Bars => "Bars",
            VizMode::Mirror => "Mirror",
            VizMode::Wave => "Wave",
            VizMode::Pulse => "Pulse",
        }
    }
}

#[derive(Debug, Clone)]
pub struct AudioSpectrum {
    pub frame_sec: f64,
    pub frames: Vec<[u8; SPECTRUM_BANDS]>,
    pub bass_energy: Vec<u8>,
}

impl AudioSpectrum {
    pub fn extract(audio_path: &Path) -> Option<Self> {
        let out = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-i",
                audio_path.to_str()?,
                "-ac",
                "1",
                "-ar",
                "22050",
                "-f",
                "s16le",
                "-",
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;

        if !out.status.success() || out.stdout.len() < FFT_SIZE * 2 {
            return None;
        }

        let sample_count = out.stdout.len() / 2;
        let mut samples = Vec::with_capacity(sample_count);
        for chunk in out.stdout.chunks_exact(2) {
            samples.push(i16::from_le_bytes([chunk[0], chunk[1]]) as f32 / 32768.0);
        }
        Some(Self::from_pcm(&samples))
    }

    pub fn from_pcm(samples: &[f32]) -> Self {
        if samples.len() < FFT_SIZE {
            return Self {
                frame_sec: FRAME_SEC,
                frames: Vec::new(),
                bass_energy: Vec::new(),
            };
        }

        // Hann window
        let window: Vec<f32> = (0..FFT_SIZE)
            .map(|i| 0.5 * (1.0 - (2.0 * PI * i as f32 / (FFT_SIZE - 1) as f32).cos()))
            .collect();

        // Logarithmic bin edges from 35 Hz to 9.8 kHz
        let f_min = 35.0f32;
        let f_max = 9800.0f32;
        let bin_hz = SAMPLE_RATE as f32 / FFT_SIZE as f32;
        let mut edges = [0usize; SPECTRUM_BANDS + 1];
        for i in 0..=SPECTRUM_BANDS {
            let t = i as f32 / SPECTRUM_BANDS as f32;
            let hz = f_min * (f_max / f_min).powf(t);
            let mut bin = (hz / bin_hz).round() as usize;
            bin = bin.clamp(1, FFT_SIZE / 2 - 1);
            if i > 0 && bin <= edges[i - 1] {
                bin = (edges[i - 1] + 1).min(FFT_SIZE / 2 - 1);
            }
            edges[i] = bin;
        }

        let frame_count = (samples.len() - FFT_SIZE) / HOP_SIZE + 1;
        let mut raw_frames: Vec<[f32; SPECTRUM_BANDS]> = Vec::with_capacity(frame_count);
        let mut raw_bass: Vec<f32> = Vec::with_capacity(frame_count);
        let mut re = [0.0f32; FFT_SIZE];
        let mut im = [0.0f32; FFT_SIZE];

        let mut band_peaks = [1e-4f32; SPECTRUM_BANDS];
        let mut bass_peak = 1e-4f32;

        for f in 0..frame_count {
            let start = f * HOP_SIZE;
            for i in 0..FFT_SIZE {
                re[i] = samples[start + i] * window[i];
                im[i] = 0.0;
            }
            fft_in_place(&mut re, &mut im);

            let mut bands = [0.0f32; SPECTRUM_BANDS];
            for b in 0..SPECTRUM_BANDS {
                let lo = edges[b];
                let hi = edges[b + 1].max(lo + 1).min(FFT_SIZE / 2);
                let mut sum_sq = 0.0f32;
                for k in lo..hi {
                    sum_sq += re[k] * re[k] + im[k] * im[k];
                }
                let rms = (sum_sq / (hi - lo) as f32).sqrt() / (FFT_SIZE as f32 * 0.25);
                // Gentle spectral tilt so treble & hi-hats dance alongside sub-bass.
                let tilt = 1.0 + (b as f32 / SPECTRUM_BANDS as f32).powf(1.2) * 2.4;
                let v = (1.0 + rms * tilt * 14.0).ln();
                bands[b] = v;
                if v > band_peaks[b] {
                    band_peaks[b] = v;
                }
            }
            let bass = (bands[0] + bands[1] + bands[2] + bands[3]) * 0.25;
            if bass > bass_peak {
                bass_peak = bass;
            }
            raw_frames.push(bands);
            raw_bass.push(bass);
        }

        // Normalize per-band using robust 96th-ish ceiling so quiet songs still pop
        // while preserving real dynamics between intros, verses, and drops.
        let mut scales = [1.0f32; SPECTRUM_BANDS];
        for b in 0..SPECTRUM_BANDS {
            let mut vals: Vec<f32> = raw_frames.iter().map(|fr| fr[b]).collect();
            vals.sort_by(|a, b| a.total_cmp(b));
            let p97 = vals[(vals.len() * 97 / 100).min(vals.len() - 1)];
            scales[b] = (p97 * 1.06).max(band_peaks[b] * 0.55).max(0.15);
        }
        let bass_scale = (bass_peak * 0.90).max(0.15);

        let frames = raw_frames
            .into_iter()
            .map(|fr| {
                let mut out = [0u8; SPECTRUM_BANDS];
                for b in 0..SPECTRUM_BANDS {
                    let norm = (fr[b] / scales[b]).clamp(0.0, 1.0).powf(0.88);
                    out[b] = (norm * 255.0).round() as u8;
                }
                out
            })
            .collect();
        let bass_energy = raw_bass
            .into_iter()
            .map(|v| ((v / bass_scale).clamp(0.0, 1.0).powf(1.1) * 255.0).round() as u8)
            .collect();

        Self {
            frame_sec: FRAME_SEC,
            frames,
            bass_energy,
        }
    }

    pub fn sample_at(&self, t_sec: f64) -> ([f32; SPECTRUM_BANDS], f32) {
        if self.frames.is_empty() {
            return ([0.0; SPECTRUM_BANDS], 0.0);
        }
        let fpos = (t_sec.max(0.0) / self.frame_sec) as f32;
        let i0 = (fpos.floor() as usize).min(self.frames.len() - 1);
        let i1 = (i0 + 1).min(self.frames.len() - 1);
        let frac = (fpos - i0 as f32).clamp(0.0, 1.0);
        let mut out = [0.0f32; SPECTRUM_BANDS];
        for b in 0..SPECTRUM_BANDS {
            let a = self.frames[i0][b] as f32 / 255.0;
            let c = self.frames[i1][b] as f32 / 255.0;
            out[b] = a + (c - a) * frac;
        }
        let b0 = self.bass_energy[i0] as f32 / 255.0;
        let b1 = self.bass_energy[i1] as f32 / 255.0;
        (out, b0 + (b1 - b0) * frac)
    }
}

/// Iterative Cooley-Tukey radix-2 FFT (power-of-two length).
fn fft_in_place(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0usize;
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
    let mut len = 2usize;
    while len <= n {
        let half = len >> 1;
        let ang = -2.0 * PI / len as f32;
        let wlen_re = ang.cos();
        let wlen_im = ang.sin();
        let mut i = 0;
        while i < n {
            let (mut w_re, mut w_im) = (1.0f32, 0.0f32);
            for k in 0..half {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let v_re = re[i + k + half] * w_re - im[i + k + half] * w_im;
                let v_im = re[i + k + half] * w_im + im[i + k + half] * w_re;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + half] = u_re - v_re;
                im[i + k + half] = u_im - v_im;
                let next_re = w_re * wlen_re - w_im * wlen_im;
                let next_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_re;
                w_im = next_im;
            }
            i += len;
        }
        len <<= 1;
    }
}

/// Live smoothed animation state updated every frame (60 fps).
pub struct VisualizerState {
    pub spectrum: Option<AudioSpectrum>,
    pub spectrum_file: Option<String>,
    pub levels: [f32; SPECTRUM_BANDS],
    pub peaks: [f32; SPECTRUM_BANDS],
    pub peak_vel: [f32; SPECTRUM_BANDS],
    pub bass: f32,
    pub phase: f32,
}

impl Default for VisualizerState {
    fn default() -> Self {
        Self {
            spectrum: None,
            spectrum_file: None,
            levels: [0.0; SPECTRUM_BANDS],
            peaks: [0.0; SPECTRUM_BANDS],
            peak_vel: [0.0; SPECTRUM_BANDS],
            bass: 0.0,
            phase: 0.0,
        }
    }
}

impl VisualizerState {
    pub fn tick(&mut self, dt: f32, pos_sec: f64, playing: bool, eq: &Equalizer) {
        let dt = dt.clamp(0.001, 0.08);
        self.phase = (self.phase + dt * if playing { 3.6 } else { 0.8 }) % (2.0 * PI * 100.0);

        let (targets, target_bass) = if playing {
            if let Some(spec) = &self.spectrum {
                let (mut raw, bass) = spec.sample_at(pos_sec);
                for (i, v) in raw.iter_mut().enumerate() {
                    let u = i as f64 / (SPECTRUM_BANDS - 1) as f64;
                    *v = (*v * eq.visual_gain(u)).clamp(0.0, 1.0);
                }
                (raw, (bass * eq.visual_gain(0.08)).clamp(0.0, 1.0))
            } else {
                // Brief gentle ripple during the ~0.2s while ffmpeg decodes a new track.
                let mut idle = [0.0f32; SPECTRUM_BANDS];
                for (i, v) in idle.iter_mut().enumerate() {
                    let u = i as f32 / SPECTRUM_BANDS as f32;
                    let w = ((self.phase * 1.6 - u * 5.0).sin() * 0.5 + 0.5) * 0.28 + 0.06;
                    *v = w * (1.0 - (u - 0.35).abs() * 0.6);
                }
                (idle, 0.22)
            }
        } else {
            ([0.0; SPECTRUM_BANDS], 0.0)
        };

        let attack = (1.0 - (-dt * 34.0).exp()).clamp(0.0, 1.0);
        let decay = (1.0 - (-dt * 9.5).exp()).clamp(0.0, 1.0);
        for i in 0..SPECTRUM_BANDS {
            let cur = self.levels[i];
            let tgt = targets[i];
            let next = if tgt > cur {
                cur + (tgt - cur) * attack
            } else {
                cur + (tgt - cur) * decay
            };
            self.levels[i] = next.clamp(0.0, 1.0);

            if self.levels[i] >= self.peaks[i] {
                self.peaks[i] = self.levels[i];
                self.peak_vel[i] = 0.0;
            } else {
                self.peak_vel[i] += dt * 1.45;
                self.peaks[i] = (self.peaks[i] - self.peak_vel[i] * dt).max(self.levels[i]);
            }
        }
        let bass_k = if target_bass > self.bass { attack } else { decay };
        self.bass = (self.bass + (target_bass - self.bass) * bass_k).clamp(0.0, 1.0);
    }

    /// Interpolates the 24 bands smoothly across any requested column count.
    fn sample_columns(&self, count: usize) -> (Vec<f32>, Vec<f32>) {
        if count == 0 {
            return (Vec::new(), Vec::new());
        }
        let mut vals = Vec::with_capacity(count);
        let mut pks = Vec::with_capacity(count);
        for i in 0..count {
            let u = if count == 1 {
                0.0
            } else {
                i as f32 / (count - 1) as f32
            };
            let pos = u * (SPECTRUM_BANDS - 1) as f32;
            let lo = pos.floor() as usize;
            let hi = (lo + 1).min(SPECTRUM_BANDS - 1);
            let frac = pos - lo as f32;
            let v = self.levels[lo] * (1.0 - frac) + self.levels[hi] * frac;
            let p = self.peaks[lo] * (1.0 - frac) + self.peaks[hi] * frac;
            vals.push(v);
            pks.push(p);
        }
        (vals, pks)
    }
}

fn bar_color(t: &Theme, frac: f32) -> Color {
    let f = frac.clamp(0.0, 1.0) as f64;
    if f < 0.45 {
        mix(t.accent, t.gold, f / 0.45)
    } else if f < 0.80 {
        mix(t.gold, t.warm, (f - 0.45) / 0.35)
    } else {
        mix(t.warm, t.red, (f - 0.80) / 0.20)
    }
}

const BLOCKS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

/// Renders the chosen visualizer mode directly into `area`.
pub fn render(f: &mut Frame, viz: &VisualizerState, mode: VizMode, t: &Theme, area: Rect) {
    if area.width < 8 || area.height < 2 {
        return;
    }
    match mode {
        VizMode::Bars => render_bars(f, viz, t, area),
        VizMode::Mirror => render_mirror(f, viz, t, area),
        VizMode::Wave => render_wave(f, viz, t, area),
        VizMode::Pulse => render_pulse(f, viz, t, area),
    }
}

fn render_bars(f: &mut Frame, viz: &VisualizerState, t: &Theme, area: Rect) {
    let w = area.width as usize;
    let h = area.height as usize;
    // Choose bar width + gap so wide screens get chunky readable bars with clean spacing.
    let (bar_w, gap) = if w >= 72 {
        (2usize, 1usize)
    } else if w >= 36 {
        (1, 1)
    } else {
        (1, 0)
    };
    let stride = bar_w + gap;
    let count = ((w + gap) / stride).max(4);
    let total_w = count * stride - gap;
    let left_pad = (w.saturating_sub(total_w)) / 2;
    let (vals, peaks) = viz.sample_columns(count);

    for row in 0..h {
        let from_bottom = h - 1 - row;
        let row_frac = (from_bottom as f32 + 0.5) / h as f32;
        let color = bar_color(t, row_frac);
        let peak_color = mix(color, t.bright, 0.55);

        let mut spans: Vec<Span<'static>> = Vec::with_capacity(count * 2 + 1);
        if left_pad > 0 {
            spans.push(Span::raw(" ".repeat(left_pad)));
        }
        for i in 0..count {
            let level = vals[i] * h as f32;
            let peak_row = ((peaks[i] * h as f32).floor() as usize).min(h - 1);
            let fill = (level - from_bottom as f32).clamp(0.0, 1.0);
            let idx = (fill * 8.0).round() as usize;
            let ch = if idx > 0 {
                BLOCKS[idx.min(8)]
            } else if peaks[i] > 0.04 && peak_row == from_bottom {
                '▔'
            } else {
                ' '
            };
            let style = if idx > 0 {
                Style::default().fg(color)
            } else if ch == '▔' {
                Style::default().fg(peak_color).add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            let s: String = std::iter::repeat_n(ch, bar_w).collect();
            spans.push(Span::styled(s, style));
            if gap > 0 && i + 1 < count {
                spans.push(Span::raw(" ".repeat(gap)));
            }
        }
        f.render_widget(
            Paragraph::new(Line::from(spans)),
            Rect::new(area.x, area.y + row as u16, area.width, 1),
        );
    }
}

fn render_mirror(f: &mut Frame, viz: &VisualizerState, t: &Theme, area: Rect) {
    let w = area.width as usize;
    let h = area.height as usize;
    let mid = h / 2;
    let half_h = mid.max(1) as f32;
    let (bar_w, gap) = if w >= 64 { (2, 1) } else { (1, 0) };
    let stride = bar_w + gap;
    let count = ((w + gap) / stride).max(6);
    let total_w = count * stride - gap;
    let left_pad = (w.saturating_sub(total_w)) / 2;

    // Symmetrical center-out spectrum: bass in the middle, highs out to the edges!
    let half_cols = (count + 1) / 2;
    let (half_vals, half_peaks) = viz.sample_columns(half_cols);

    for row in 0..h {
        let is_top = row < mid;
        let dist = if is_top { mid - 1 - row } else { row - mid };
        let frac = ((dist as f32 + 0.5) / half_h).clamp(0.0, 1.0);
        let base_c = bar_color(t, frac);
        let color = if is_top {
            base_c
        } else {
            mix(t.bg, base_c, 0.58)
        };

        let mut spans: Vec<Span<'static>> = Vec::with_capacity(count * 2 + 1);
        if left_pad > 0 {
            spans.push(Span::raw(" ".repeat(left_pad)));
        }
        for i in 0..count {
            let center_dist = if i < half_cols {
                half_cols - 1 - i
            } else {
                (i - half_cols).min(half_cols - 1)
            };
            let v = half_vals[center_dist];
            let p = half_peaks[center_dist];
            let height_cells = v * half_h;
            let fill = (height_cells - dist as f32).clamp(0.0, 1.0);
            let idx = (fill * 8.0).round() as usize;

            let ch = if is_top {
                if idx > 0 {
                    BLOCKS[idx.min(8)]
                } else if p > 0.05 && ((p * half_h).floor() as usize) == dist {
                    '·'
                } else {
                    ' '
                }
            } else if dist == 0 && idx == 0 {
                '─'
            } else if idx >= 6 {
                '█'
            } else if idx >= 3 {
                '▀'
            } else if idx >= 1 {
                '▔'
            } else {
                ' '
            };
            let style = if ch == '─' {
                Style::default().fg(t.faint)
            } else if ch == '·' {
                Style::default().fg(t.bright)
            } else {
                Style::default().fg(color)
            };
            let s: String = std::iter::repeat_n(ch, bar_w).collect();
            spans.push(Span::styled(s, style));
            if gap > 0 && i + 1 < count {
                spans.push(Span::raw(" ".repeat(gap)));
            }
        }
        f.render_widget(
            Paragraph::new(Line::from(spans)),
            Rect::new(area.x, area.y + row as u16, area.width, 1),
        );
    }
}

struct BrailleCanvas {
    cols: usize,
    rows: usize,
    bits: Vec<u8>,
    heat: Vec<f32>,
}

impl BrailleCanvas {
    fn new(cols: usize, rows: usize) -> Self {
        Self {
            cols,
            rows,
            bits: vec![0; cols * rows],
            heat: vec![0.0; cols * rows],
        }
    }

    fn px_w(&self) -> usize {
        self.cols * 2
    }

    fn px_h(&self) -> usize {
        self.rows * 4
    }

    fn set(&mut self, px: isize, py: isize, intensity: f32) {
        if px < 0 || py < 0 {
            return;
        }
        let (px, py) = (px as usize, py as usize);
        if px >= self.px_w() || py >= self.px_h() {
            return;
        }
        let cx = px / 2;
        let cy = py / 4;
        let dx = px % 2;
        let dy = py % 4;
        let bit = match (dx, dy) {
            (0, 0) => 0x01,
            (0, 1) => 0x02,
            (0, 2) => 0x04,
            (0, 3) => 0x40,
            (1, 0) => 0x08,
            (1, 1) => 0x10,
            (1, 2) => 0x20,
            (1, 3) => 0x80,
            _ => 0,
        };
        let idx = cy * self.cols + cx;
        self.bits[idx] |= bit;
        if intensity > self.heat[idx] {
            self.heat[idx] = intensity;
        }
    }

    fn draw_to(&self, f: &mut Frame, t: &Theme, area: Rect) {
        for r in 0..self.rows {
            let mut spans = Vec::with_capacity(self.cols);
            for c in 0..self.cols {
                let idx = r * self.cols + c;
                let mask = self.bits[idx];
                if mask == 0 {
                    spans.push(Span::raw(" "));
                } else {
                    let ch = char::from_u32(0x2800 + mask as u32).unwrap_or(' ');
                    let color = bar_color(t, self.heat[idx]);
                    spans.push(Span::styled(ch.to_string(), Style::default().fg(color)));
                }
            }
            f.render_widget(
                Paragraph::new(Line::from(spans)),
                Rect::new(area.x, area.y + r as u16, area.width, 1),
            );
        }
    }
}

fn render_wave(f: &mut Frame, viz: &VisualizerState, t: &Theme, area: Rect) {
    let mut canvas = BrailleCanvas::new(area.width as usize, area.height as usize);
    let pw = canvas.px_w();
    let ph = canvas.px_h();
    let mid_y = ph as f32 * 0.5;
    let max_amp = (ph as f32 * 0.44).max(1.0);
    let (cols, _) = viz.sample_columns(pw);

    // Draw 3 layered harmonic ribbons driven by sub-bass, mids, and highs
    let bass = viz.bass;
    let mids: f32 = viz.levels[6..14].iter().sum::<f32>() / 8.0;
    let highs: f32 = viz.levels[15..24].iter().sum::<f32>() / 9.0;

    for x in 0..pw {
        let u = x as f32 / (pw.max(1) as f32);
        let env = (u * PI).sin().powf(0.45);
        let local = cols[x];

        // Primary ribbon
        let y1 = mid_y
            + (u * 8.0 * PI + viz.phase * 1.6).sin() * (0.18 + bass * 0.65 + local * 0.45) * max_amp * env
            + (u * 18.0 * PI - viz.phase * 2.4).cos() * (mids * 0.28 + highs * 0.20) * max_amp * env;
        let py1 = y1.round() as isize;
        let heat1 = (local * 0.75 + bass * 0.35).clamp(0.05, 1.0);
        canvas.set(x as isize, py1, heat1);
        canvas.set(x as isize, py1 - 1, heat1 * 0.85);

        // Counter-phase echo ribbon
        let y2 = mid_y
            - (u * 6.0 * PI - viz.phase * 1.1).sin() * (0.12 + mids * 0.55 + local * 0.30) * max_amp * env;
        let py2 = y2.round() as isize;
        canvas.set(x as isize, py2, (mids * 0.6 + 0.15).clamp(0.0, 0.75));

        // Subtle center baseline
        if x % 3 == 0 {
            canvas.set(x as isize, mid_y.round() as isize, 0.08);
        }
    }

    canvas.draw_to(f, t, area);
}

fn render_pulse(f: &mut Frame, viz: &VisualizerState, t: &Theme, area: Rect) {
    let mut canvas = BrailleCanvas::new(area.width as usize, area.height as usize);
    let pw = canvas.px_w() as f32;
    let ph = canvas.px_h() as f32;
    let cx = pw * 0.5;
    let cy = ph * 0.5;
    // Aspect ratio compensation: terminal cells are ~1:2, Braille dots are 2x4 -> roughly square!
    let rx_max = (pw * 0.46).max(2.0);
    let ry_max = (ph * 0.46).max(2.0);
    let r_scale = rx_max.min(ry_max);

    let ring_count = 4usize;
    let steps = 96usize;
    for ring in 0..ring_count {
        let base_t = (ring as f32 + 0.65) / ring_count as f32;
        let band_lo = ring * (SPECTRUM_BANDS / ring_count);
        let band_hi = ((ring + 1) * (SPECTRUM_BANDS / ring_count)).min(SPECTRUM_BANDS);
        let energy: f32 =
            viz.levels[band_lo..band_hi].iter().sum::<f32>() / (band_hi - band_lo).max(1) as f32;

        let spin = viz.phase * if ring % 2 == 0 { 0.7 } else { -0.55 };
        for s in 0..steps {
            let theta = (s as f32 / steps as f32) * 2.0 * PI;
            let b_idx = ((s * SPECTRUM_BANDS) / steps) % SPECTRUM_BANDS;
            let ripple = (theta * (3.0 + ring as f32) + spin).sin() * 0.08 * (0.2 + energy);
            let band_kick = viz.levels[b_idx] * 0.24;
            let rad = r_scale * (base_t * (0.48 + viz.bass * 0.36 + energy * 0.24) + ripple + band_kick);
            let px = (cx + theta.cos() * rad * 1.18).round() as isize;
            let py = (cy + theta.sin() * rad).round() as isize;
            let heat = (energy * 0.65 + viz.levels[b_idx] * 0.45).clamp(0.1, 1.0);
            canvas.set(px, py, heat);
        }
    }

    // Center core dot pulsing with bass
    let core_r = (1.0 + viz.bass * 3.5).round() as isize;
    for dy in -core_r..=core_r {
        for dx in -core_r..=core_r {
            if dx * dx + dy * dy <= core_r * core_r {
                canvas.set(cx.round() as isize + dx, cy.round() as isize + dy, 0.85);
            }
        }
    }

    canvas.draw_to(f, t, area);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_detects_sine_wave_in_expected_band() {
        // Generate 0.1s of 1 kHz sine wave at 22050 Hz
        let n = 2048;
        let pcm: Vec<f32> = (0..n)
            .map(|i| (2.0 * PI * 1000.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.8)
            .collect();
        let spec = AudioSpectrum::from_pcm(&pcm);
        assert!(!spec.frames.is_empty());
        let (bands, _) = spec.sample_at(0.02);
        let max_band = bands
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .unwrap();
        // 1 kHz sits in the middle of the 35 Hz..9.8 kHz log scale (bands ~12..16)
        assert!(
            (11..=17).contains(&max_band),
            "expected 1kHz peak near mid bands, got band {max_band}: {bands:?}"
        );
    }
}
