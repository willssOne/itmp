//! Equalizer, effects rack and volume, with every change gliding instead of jumping:
//! EQ gains move live, a new effects setup is cross-faded with the old one, volume ramps.

use super::*;

const Q: f64 = std::f64::consts::FRAC_1_SQRT_2;
const TWO_PI: f64 = 2.0 * std::f64::consts::PI;

pub(super) fn smooth(p: f64) -> f64 {
    let p = p.clamp(0.0, 1.0);
    p * p * (3.0 - 2.0 * p)
}

// ---------------------------------------------------------------------------------------
// Censor (belongs to one song, so each side of a crossfade has its own)

pub(super) struct CensorFx {
    ranges: Vec<(f64, f64)>,
    style: CensorStyle,
    lp1: MultiBiquad,
    lp2: MultiBiquad,
    side_eq: Biquad,
}

impl CensorFx {
    pub(super) fn new(ranges: Vec<(f64, f64)>, style: CensorStyle) -> Self {
        let mut me = Self {
            ranges,
            style,
            lp1: MultiBiquad::default(),
            lp2: MultiBiquad::default(),
            side_eq: Biquad::bypass(),
        };
        me.lp1.set_lowpass(550.0, OUT_RATE_F64, Q);
        me.lp1.active = true;
        me.lp2.set_lowpass(550.0, OUT_RATE_F64, Q);
        me.lp2.active = true;
        me.side_eq.set_peaking(1300.0, OUT_RATE_F64, 2.6, -12.0);
        me
    }

    pub(super) fn set(&mut self, ranges: Vec<(f64, f64)>, style: CensorStyle) {
        self.ranges = ranges;
        self.style = style;
    }

    pub(super) fn reset(&mut self) {
        self.lp1.reset();
        self.lp2.reset();
        self.side_eq.reset();
    }

    #[inline]
    fn amount(&self, t: f64) -> f32 {
        const FADE_IN: f64 = 0.10;
        const FADE_OUT: f64 = 0.12;
        let idx = self.ranges.partition_point(|&(_, end)| end + FADE_OUT < t);
        let mut amt = 0.0f64;
        for &(a, b) in self.ranges.get(idx..).unwrap_or(&[]) {
            if a - FADE_IN > t {
                break;
            }
            let r = ((t - (a - FADE_IN)) / FADE_IN).min(((b + FADE_OUT) - t) / FADE_OUT).clamp(0.0, 1.0);
            amt = amt.max(r);
        }
        amt as f32
    }

    /// `start` is the song position of the first frame, `rate` song seconds per second.
    pub(super) fn process(&mut self, buf: &mut [f32], ch: usize, start: f64, rate: f64) {
        let dt = rate / OUT_RATE_F64;
        let end = start + (buf.len() / ch) as f64 * dt;
        let near = |&(a, b): &(f64, f64)| a - 0.2 <= end && b + 0.2 >= start;
        if !self.ranges.iter().any(near) {
            return;
        }
        for (f, s) in buf.chunks_exact_mut(ch).enumerate() {
            let amt = self.amount(start + f as f64 * dt);
            if amt <= 1e-4 {
                continue;
            }
            match self.style {
                CensorStyle::VocalDip => {
                    let mid = 0.5 * (s[0] + s[1]);
                    let side = 0.5 * (s[0] - s[1]);
                    let mid_f = self.lp2.ch[0].process(self.lp1.ch[0].process(mid));
                    let side_f = self.side_eq.process(side);
                    s[0] += (mid_f + side_f - s[0]) * amt;
                    s[1] += (mid_f - side_f - s[1]) * amt;
                    if ch == 6 {
                        // The centre channel carries the vocals in 5.1.
                        let fc = self.lp2.ch[2].process(self.lp1.ch[2].process(s[2]));
                        s[2] += (fc - s[2]) * amt;
                    }
                }
                CensorStyle::Underwater => {
                    for (c, x) in s.iter_mut().enumerate() {
                        let w = self.lp2.ch[c].process(self.lp1.ch[c].process(*x));
                        if c != 3 {
                            *x += (w - *x) * amt;
                        }
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------
// Equalizer

struct EqStage {
    bands: [MultiBiquad; EQ_BANDS],
    preamp: f32,
    /// Gains (dB) right now, where they came from and where they are going.
    cur: [f64; EQ_BANDS],
    from: [f64; EQ_BANDS],
    to: [f64; EQ_BANDS],
    /// Progress of the glide, 1 = arrived.
    t: f64,
    on: bool,
}

impl EqStage {
    fn new() -> Self {
        Self {
            bands: [MultiBiquad::default(); EQ_BANDS],
            preamp: 1.0,
            cur: [0.0; EQ_BANDS],
            from: [0.0; EQ_BANDS],
            to: [0.0; EQ_BANDS],
            t: 1.0,
            on: false,
        }
    }

    fn set(&mut self, eq: &Equalizer) {
        let to = eq.target_gains();
        if to != self.to {
            self.to = to;
            self.from = self.cur;
            self.t = 0.0;
        }
    }

    fn advance(&mut self, frames: usize, fade_ms: u32) {
        if self.t >= 1.0 {
            return;
        }
        self.t = if fade_ms == 0 { 1.0 } else { (self.t + frames as f64 / (fade_ms as f64 * 48.0)).min(1.0) };
        let p = smooth(self.t);
        for i in 0..EQ_BANDS {
            self.cur[i] = self.from[i] + (self.to[i] - self.from[i]) * p;
        }
        self.apply();
    }

    fn snap(&mut self) {
        self.t = 1.0;
        self.cur = self.to;
        self.apply();
    }

    fn apply(&mut self) {
        self.preamp = 10.0f64.powf(Equalizer::preamp_db(&self.cur) / 20.0) as f32;
        self.on = false;
        for (i, b) in self.bands.iter_mut().enumerate() {
            let active = self.cur[i].abs() >= 0.05;
            if active {
                b.set_peaking(EQ_FREQS[i] as f64, OUT_RATE_F64, 1.0, self.cur[i]);
            } else if b.active {
                b.reset();
            }
            b.active = active;
            self.on |= active;
        }
    }

    fn process(&mut self, buf: &mut [f32], ch: usize) {
        if !self.on {
            return;
        }
        for x in buf.iter_mut() {
            *x *= self.preamp;
        }
        for band in self.bands.iter_mut().filter(|b| b.active) {
            for s in buf.chunks_exact_mut(ch) {
                for (x, f) in s.iter_mut().zip(band.ch.iter_mut()) {
                    *x = f.process(*x);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------
// Effects rack

#[derive(Clone)]
struct FxRack {
    dsp: AudioDsp,
    tone_f1: MultiBiquad,
    tone_f2: MultiBiquad,
    tone_gain: f32,
    tone_comp: Option<Compressor>,
    reverb_echo: Option<EchoLine>,
    pan_phase: f64,
    norm: LoudnessNorm,
    /// Underwater cutoff (Hz) and warmth (dB) as heard now; they glide to the settings.
    uw: (f64, f64),
}

impl FxRack {
    fn new() -> Self {
        Self {
            dsp: AudioDsp::default(),
            tone_f1: MultiBiquad::default(),
            tone_f2: MultiBiquad::default(),
            tone_gain: 1.0,
            tone_comp: None,
            reverb_echo: None,
            pan_phase: 0.0,
            norm: LoudnessNorm::default(),
            uw: (0.0, 0.0),
        }
    }

    fn uw_target(dsp: &AudioDsp) -> (f64, f64) {
        (dsp.uw_cutoff_hz as f64, dsp.uw_warmth_db as f64)
    }

    /// Switches to other settings, rebuilding only the parts that differ.
    fn set(&mut self, dsp: AudioDsp) {
        let tone_changed = dsp.tone != self.dsp.tone;
        let rev_changed = dsp.reverb != self.dsp.reverb;
        self.dsp = dsp;
        if tone_changed {
            self.tone_f1 = MultiBiquad::default();
            self.tone_f2 = MultiBiquad::default();
            self.tone_gain = 1.0;
            self.tone_comp = None;
            match dsp.tone {
                ToneFilter::Clean => {}
                ToneFilter::LoFi => {
                    self.tone_f1.set_highpass(140.0, OUT_RATE_F64, Q);
                    self.tone_f1.active = true;
                    self.tone_f2.set_lowpass(3600.0, OUT_RATE_F64, Q);
                    self.tone_f2.active = true;
                    self.tone_comp = Some(Compressor::new(-18.0, 2.8));
                }
                ToneFilter::Underwater => {
                    self.uw = Self::uw_target(&dsp);
                    self.apply_uw();
                }
                ToneFilter::ClubBass => {
                    self.tone_gain = 10.0f32.powf(-3.5 / 20.0);
                    self.tone_f1.set_low_shelf(72.0, OUT_RATE_F64, 6.5, 0.65);
                    self.tone_f1.active = true;
                    self.tone_comp = Some(Compressor::new(-16.0, 2.5));
                }
                ToneFilter::Radio => {
                    self.tone_f1.set_highpass(420.0, OUT_RATE_F64, Q);
                    self.tone_f1.active = true;
                    self.tone_f2.set_lowpass(2400.0, OUT_RATE_F64, Q);
                    self.tone_f2.active = true;
                    self.tone_comp = Some(Compressor::new(-20.0, 4.0));
                }
            }
        }
        if rev_changed {
            self.reverb_echo = match dsp.reverb {
                ReverbMode::Off => None,
                ReverbMode::Room => Some(EchoLine::new(0.85, 0.86, &[(45, 0.30), (75, 0.20)])),
                ReverbMode::Hall => Some(EchoLine::new(0.82, 0.88, &[(85, 0.40), (145, 0.28), (210, 0.18)])),
                ReverbMode::Cathedral => {
                    Some(EchoLine::new(0.80, 0.90, &[(120, 0.46), (220, 0.34), (360, 0.24)]))
                }
            };
        }
    }

    fn apply_uw(&mut self) {
        self.tone_f1.set_lowpass(self.uw.0, OUT_RATE_F64, Q);
        self.tone_f1.active = true;
        self.tone_f2.set_peaking(180.0, OUT_RATE_F64, 1.2, self.uw.1);
        self.tone_f2.active = true;
    }

    /// Moves the Underwater controls a little closer to their settings.
    fn advance(&mut self, frames: usize) {
        if self.dsp.tone != ToneFilter::Underwater {
            return;
        }
        let to = Self::uw_target(&self.dsp);
        if self.uw == to {
            return;
        }
        // ~80 ms time constant; the cutoff moves evenly in pitch.
        let k = 1.0 - (-(frames as f64) / (0.08 * OUT_RATE_F64)).exp();
        self.uw.0 *= (to.0 / self.uw.0.max(1.0)).powf(k);
        self.uw.1 += (to.1 - self.uw.1) * k;
        if (self.uw.0 / to.0 - 1.0).abs() < 0.002 && (self.uw.1 - to.1).abs() < 0.02 {
            self.uw = to;
        }
        self.apply_uw();
    }

    fn reset(&mut self) {
        self.tone_f1.reset();
        self.tone_f2.reset();
        if let Some(c) = &mut self.tone_comp {
            c.reset();
        }
        if let Some(e) = &mut self.reverb_echo {
            e.reset();
        }
        self.norm.reset();
    }

    fn process(&mut self, buf: &mut [f32], ch: usize) {
        if !self.dsp.is_active() {
            return;
        }
        self.advance(buf.len() / ch);
        if ch == 6 {
            for s in buf.chunks_exact_mut(6) {
                self.frame_6ch(s.try_into().unwrap());
            }
        } else if ch > 2 {
            // Other surround layouts: effects on the front pair only, never across speakers.
            for s in buf.chunks_exact_mut(ch) {
                (s[0], s[1]) = self.frame_2ch(s[0], s[1]);
            }
        } else {
            for s in buf.chunks_exact_mut(2) {
                (s[0], s[1]) = self.frame_2ch(s[0], s[1]);
            }
        }
    }

    fn step_pan(&mut self) -> f64 {
        let p = self.pan_phase;
        self.pan_phase += TWO_PI * 0.14 / OUT_RATE_F64;
        if self.pan_phase > TWO_PI {
            self.pan_phase -= TWO_PI;
        }
        p
    }

    /// Same order as `AudioDsp::filter_graph_for_channels`.
    #[inline(always)]
    fn frame_2ch(&mut self, mut l: f32, mut r: f32) -> (f32, f32) {
        if self.dsp.vocal_cut {
            let mid = 0.5 * (l + r) * 0.05;
            let side = 0.5 * (l - r);
            l = mid + side;
            r = mid - side;
        }
        if self.dsp.tone != ToneFilter::Clean {
            l *= self.tone_gain;
            r *= self.tone_gain;
            (l, r) = self.tone_f1.process_stereo(l, r);
            (l, r) = self.tone_f2.process_stereo(l, r);
            if let Some(c) = &mut self.tone_comp {
                (l, r) = c.process(l, r);
            }
        }
        match self.dsp.stereo {
            StereoMode::Normal => {}
            StereoMode::Wide => {
                let m = 0.5 * (l + r);
                let s = 0.5 * (l - r) * 1.65;
                l = m + s;
                r = m - s;
            }
            StereoMode::Mono => {
                let m = 0.5 * (l + r);
                l = m;
                r = m;
            }
        }
        if let Some(rev) = &mut self.reverb_echo {
            (l, r) = rev.process(l, r);
        }
        if self.dsp.spatial_8d {
            // 0.14 Hz sine auto-pan (amount = 0.85)
            let s = self.step_pan().sin() as f32;
            l *= (1.0 - 0.85 * (0.5 + 0.5 * s)).max(0.12);
            r *= (1.0 - 0.85 * (0.5 - 0.5 * s)).max(0.12);
        }
        if self.dsp.normalize {
            (l, r) = self.norm.process(l, r);
        }
        (l, r)
    }

    /// Discrete 5.1 `[FL, FR, FC, LFE, BL, BR]`.
    #[inline(always)]
    fn frame_6ch(&mut self, s: &mut [f32; 6]) {
        if self.dsp.vocal_cut {
            s[2] *= 0.05; // the centre channel holds the isolated lead vocals in 5.1
            let mid = 0.5 * (s[0] + s[1]) * 0.25;
            let side = 0.5 * (s[0] - s[1]);
            s[0] = mid + side;
            s[1] = mid - side;
        }
        if self.dsp.tone != ToneFilter::Clean {
            for x in s.iter_mut() {
                *x *= self.tone_gain;
            }
            self.tone_f1.process_6ch(s);
            self.tone_f2.process_6ch(s);
            if let Some(c) = &mut self.tone_comp {
                let (fl, fr) = c.process(s[0], s[1]);
                let before = s[0].abs().max(s[1].abs());
                let g = if before > 1e-5 { (fl.abs().max(fr.abs()) / before).clamp(0.1, 1.0) } else { 1.0 };
                s[0] = fl;
                s[1] = fr;
                s[2] *= g;
                s[4] *= g;
                s[5] *= g;
            }
        }
        match self.dsp.stereo {
            StereoMode::Normal => {}
            StereoMode::Wide => {
                let m = 0.5 * (s[0] + s[1]);
                let side = 0.5 * (s[0] - s[1]) * 1.45;
                s[0] = m + side;
                s[1] = m - side;
                s[4] *= 1.25;
                s[5] *= 1.25;
            }
            StereoMode::Mono => {
                let m = 0.4 * (s[0] + s[1]) + 0.4 * s[2] + 0.1 * (s[4] + s[5]);
                s[0] = m;
                s[1] = m;
                s[2] = m;
                s[4] = m * 0.5;
                s[5] = m * 0.5;
            }
        }
        if let Some(rev) = &mut self.reverb_echo {
            let (rl, rr) = rev.process(s[0] + 0.5 * s[2], s[1] + 0.5 * s[2]);
            s[0] = 0.7 * s[0] + 0.3 * rl;
            s[1] = 0.7 * s[1] + 0.3 * rr;
            // Diffused reverb energy goes to the rear for hall ambience.
            s[4] = 0.75 * s[4] + 0.35 * rl;
            s[5] = 0.75 * s[5] + 0.35 * rr;
        }
        if self.dsp.spatial_8d {
            // Orbit across FL -> FR -> BR -> BL.
            let (sin_p, cos_p) = self.step_pan().sin_cos();
            let (sx, cy) = (sin_p as f32, cos_p as f32);
            let g_l = (0.55 - 0.45 * sx).max(0.12);
            let g_r = (0.55 + 0.45 * sx).max(0.12);
            let g_f = (0.60 + 0.40 * cy).max(0.18);
            let g_b = (0.60 - 0.40 * cy).max(0.18);
            s[0] *= g_l * g_f;
            s[1] *= g_r * g_f;
            s[2] *= g_f;
            s[4] *= g_l * g_b;
            s[5] *= g_r * g_b;
        }
        if self.dsp.normalize {
            (s[0], s[1]) = self.norm.process(s[0], s[1]);
            let g = self.norm.gain;
            for c in 2..6 {
                s[c] *= g;
            }
        }
    }
}

// ---------------------------------------------------------------------------------------
// The whole chain: EQ -> effects -> volume

pub(super) struct DspChain {
    eq: EqStage,
    fx: FxRack,
    /// The setup being faded out, and how far the fade is.
    fx_old: Option<Box<FxRack>>,
    fx_t: f64,
    /// Asked for while a fade was running; faded to next.
    fx_next: Option<AudioDsp>,
    scratch: Vec<f32>,
    vol: f32,
    vol_to: f32,
    pub(super) eq_fade_ms: u32,
    pub(super) fx_fade_ms: u32,
}

impl DspChain {
    pub(super) fn new() -> Self {
        let vol = vol_to_gain(65);
        Self {
            eq: EqStage::new(),
            fx: FxRack::new(),
            fx_old: None,
            fx_t: 1.0,
            fx_next: None,
            scratch: Vec::new(),
            vol,
            vol_to: vol,
            eq_fade_ms: 0,
            fx_fade_ms: 0,
        }
    }

    pub(super) fn set_volume(&mut self, vol: i32) {
        self.vol_to = vol_to_gain(vol);
    }

    pub(super) fn volume_gain(&self) -> f32 {
        self.vol
    }

    pub(super) fn set_eq(&mut self, eq: Equalizer) {
        self.eq.set(&eq);
    }

    pub(super) fn set_dsp(&mut self, dsp: AudioDsp) {
        if self.fx_old.is_some() {
            self.fx_next = Some(dsp);
            return;
        }
        self.fade_fx_to(dsp);
    }

    fn fade_fx_to(&mut self, dsp: AudioDsp) {
        let same_shape = AudioDsp { uw_cutoff_hz: 0, uw_warmth_db: 0, ..dsp }
            == AudioDsp { uw_cutoff_hz: 0, uw_warmth_db: 0, ..self.fx.dsp };
        if same_shape || self.fx_fade_ms == 0 {
            self.fx.set(dsp);
            return;
        }
        // The clone carries filter and reverb tails over, so only what changed sounds new.
        self.fx_old = Some(Box::new(self.fx.clone()));
        self.fx_t = 0.0;
        self.fx.set(dsp);
    }

    /// Jumps to the latest settings and forgets the audio so far (another song, a seek).
    pub(super) fn reset(&mut self) {
        self.eq.snap();
        for b in &mut self.eq.bands {
            b.reset();
        }
        self.fx_old = None;
        if let Some(d) = self.fx_next.take() {
            self.fx.set(d);
        }
        if self.fx.dsp.tone == ToneFilter::Underwater {
            self.fx.uw = FxRack::uw_target(&self.fx.dsp);
            self.fx.apply_uw();
        }
        self.fx.reset();
        self.vol = self.vol_to;
    }

    pub(super) fn process(&mut self, buf: &mut [f32], ch: usize) {
        let frames = buf.len() / ch;
        if frames == 0 {
            return;
        }
        self.eq.advance(frames, self.eq_fade_ms);
        self.eq.process(buf, ch);

        if let Some(old) = &mut self.fx_old {
            self.scratch.clear();
            self.scratch.extend_from_slice(buf);
            old.process(&mut self.scratch, ch);
            self.fx.process(buf, ch);
            let step = 1.0 / (self.fx_fade_ms.max(1) as f64 * 48.0);
            for (f, s) in buf.chunks_exact_mut(ch).enumerate() {
                let g = smooth(self.fx_t + f as f64 * step) as f32;
                for (c, x) in s.iter_mut().enumerate() {
                    let o = self.scratch[f * ch + c];
                    *x = o + (*x - o) * g;
                }
            }
            self.fx_t += frames as f64 * step;
            if self.fx_t >= 1.0 {
                self.fx_old = None;
                self.scratch = Vec::new();
                if let Some(d) = self.fx_next.take() {
                    self.fade_fx_to(d);
                }
            }
        } else {
            self.fx.process(buf, ch);
        }

        if self.vol == self.vol_to {
            let v = self.vol;
            for x in buf.iter_mut() {
                *x = soft_clip(*x * v);
            }
        } else {
            let step = (self.vol_to - self.vol) / frames as f32;
            for (f, s) in buf.chunks_exact_mut(ch).enumerate() {
                let v = self.vol + step * (f + 1) as f32;
                for x in s {
                    *x = soft_clip(*x * v);
                }
            }
            self.vol = self.vol_to;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(frames: usize, at: usize, hz: f32) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let s = (2.0 * std::f32::consts::PI * hz * (at + i) as f32 / OUT_RATE as f32).sin() * 0.3;
                [s, s]
            })
            .collect()
    }

    /// Runs `secs` of a 220 Hz tone through the chain, calling `at` before each block.
    fn run(chain: &mut DspChain, blocks: usize, mut at: impl FnMut(usize, &mut DspChain)) -> Vec<f32> {
        let mut out = Vec::new();
        for b in 0..blocks {
            at(b, chain);
            let mut buf = sine(BLOCK_FRAMES, b * BLOCK_FRAMES, 220.0);
            chain.process(&mut buf, 2);
            out.extend_from_slice(&buf);
        }
        out
    }

    fn max_step(x: &[f32]) -> f32 {
        x.chunks_exact(2).zip(x.chunks_exact(2).skip(1)).map(|(a, b)| (a[0] - b[0]).abs()).fold(0.0, f32::max)
    }

    fn boosted() -> Equalizer {
        let mut eq = Equalizer::default();
        eq.apply_preset(1);
        eq
    }

    #[test]
    fn eq_glide_arrives_where_an_instant_change_does() {
        let (mut slow, mut fast) = (DspChain::new(), DspChain::new());
        slow.eq_fade_ms = 300;
        for c in [&mut slow, &mut fast] {
            c.set_volume(100);
            c.reset();
        }
        let a = run(&mut slow, 60, |b, c| if b == 10 { c.set_eq(boosted()) });
        let b = run(&mut fast, 60, |b, c| if b == 10 { c.set_eq(boosted()) });
        let n = a.len();
        for i in n - 400..n {
            assert!((a[i] - b[i]).abs() < 1e-3);
        }
        // Halfway it is between flat and boosted, and it never clicks.
        assert!((a[2 * 20 * BLOCK_FRAMES] - b[2 * 20 * BLOCK_FRAMES]).abs() < 0.3);
        assert!(max_step(&a) < 0.3 * 0.06, "{}", max_step(&a));
    }

    #[test]
    fn fx_changes_fade_without_clicks_and_latest_request_wins() {
        let mut c = DspChain::new();
        c.set_volume(100);
        c.fx_fade_ms = 200;
        c.reset();
        let hall = AudioDsp { reverb: ReverbMode::Hall, spatial_8d: true, ..AudioDsp::default() };
        let radio = AudioDsp { tone: ToneFilter::Radio, ..AudioDsp::default() };
        let out = run(&mut c, 80, |b, c| match b {
            10 => c.set_dsp(hall),
            15 => c.set_dsp(AudioDsp::default()),
            16 => c.set_dsp(radio),
            _ => {}
        });
        assert!(max_step(&out) < 0.02, "{}", max_step(&out));
        assert_eq!(c.fx.dsp, radio);
        assert!(c.fx_old.is_none() && c.fx_next.is_none());
    }

    #[test]
    fn underwater_controls_glide_in_place() {
        let mut c = DspChain::new();
        c.fx_fade_ms = 500;
        let mut d = AudioDsp { tone: ToneFilter::Underwater, ..AudioDsp::default() };
        c.set_dsp(d);
        c.reset();
        d.uw_cutoff_hz = 1200;
        c.set_dsp(d);
        assert!(c.fx_old.is_none(), "same effect, so no cross-fade");
        run(&mut c, 5, |_, _| {});
        assert!(c.fx.uw.0 > 470.0 && c.fx.uw.0 < 1190.0);
        run(&mut c, 100, |_, _| {});
        assert_eq!(c.fx.uw.0, 1200.0);
    }
}
