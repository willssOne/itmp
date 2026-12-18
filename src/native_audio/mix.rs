//! The deck(s) feeding the output: one song normally, two while a crossfade overlaps them.
//!
//! A crossfade is sample-accurate: the incoming song is decoded ahead and starts exactly at
//! the cue. Beatmatched mixes run both songs on one shared tempo that glides from the old
//! song's to the new one's (time-stretched, so the key stays), and hand the bass over halfway.

use super::*;
use crate::dna::{Automation, Echo};

/// The time-stretcher works in segments of `SEG` frames joined by `OVL`-frame overlaps, each
/// placed within `SEEK` frames of its nominal spot where the waveforms line up best.
const SEG: usize = 2880; // 60 ms
const OVL: usize = 480; // 10 ms
const SEEK: usize = 600; // 12.5 ms
/// Below this the bass is handed over in one go instead of being cross-faded.
const BASS_HZ: f64 = 170.0;
/// Butterworth Q for the transition filters (high-pass sweep, low-pass opening).
const BUTTER_Q: f64 = std::f64::consts::FRAC_1_SQRT_2;
/// The longest echo loop, and how much of the outgoing song is kept for it (1.5 s).
const MAX_ECHO: usize = 72_000;

/// Changes tempo without changing pitch (WSOLA). Only exists while a deck needs it.
struct Stretch {
    ch: usize,
    /// Input not yet consumed, interleaved.
    buf: Vec<f32>,
    /// Where in `buf` (frames) the next segment nominally starts.
    at: f64,
    /// Where in `buf` the last segment would simply have continued.
    cont: Option<usize>,
    out: Vec<f32>,
    out_at: usize,
    /// Tempo of the last segment.
    tempo: f64,
}

impl Stretch {
    fn new(ch: usize) -> Self {
        Self { ch, buf: Vec::new(), at: 0.0, cont: None, out: Vec::new(), out_at: 0, tempo: 1.0 }
    }

    fn ready(&self) -> usize {
        self.out.len() / self.ch - self.out_at
    }

    /// Input frames taken in but not heard yet.
    fn lag(&self) -> f64 {
        (self.buf.len() / self.ch) as f64 - self.at + self.ready() as f64 * self.tempo
    }

    /// Input frames `step` needs in `buf`.
    fn need(&self) -> usize {
        self.at as usize + SEEK + SEG + OVL + 2
    }

    fn mono(&self, frame: usize) -> f32 {
        self.buf[frame * self.ch..(frame + 1) * self.ch].iter().sum()
    }

    /// The start near `at` whose first `OVL` frames look most like the ones at `cont`.
    fn best_start(&self, cont: usize) -> usize {
        let nominal = self.at.round() as usize;
        let (lo, hi) = (nominal.saturating_sub(SEEK), nominal + SEEK);
        let want: Vec<f32> = (0..OVL).map(|i| self.mono(cont + i)).collect();
        let region: Vec<f32> = (lo..hi + OVL).map(|i| self.mono(i)).collect();
        let score = |start: usize, stride: usize| -> f32 {
            let (mut xy, mut yy) = (0.0f32, 1e-6f32);
            let mut i = 0;
            while i < OVL {
                let y = region[start - lo + i];
                xy += want[i] * y;
                yy += y * y;
                i += stride;
            }
            // Slightly prefer staying on time, so beats don't wander.
            let off = (start as f32 - nominal as f32) / SEEK as f32;
            let s = xy / yy.sqrt();
            s - s.abs() * 0.15 * off * off
        };
        let coarse = (lo..=hi).step_by(6).max_by(|a, b| score(*a, 4).total_cmp(&score(*b, 4))).unwrap_or(nominal);
        (coarse.saturating_sub(6).max(lo)..=(coarse + 6).min(hi))
            .max_by(|a, b| score(*a, 1).total_cmp(&score(*b, 1)))
            .unwrap_or(nominal)
    }

    /// Produces the next segment at `tempo` (input frames per output frame).
    fn step(&mut self, tempo: f64) {
        let ch = self.ch;
        if self.out_at > 0 {
            self.out.drain(..self.out_at * ch);
            self.out_at = 0;
        }
        let start = match self.cont {
            Some(c) => self.best_start(c),
            None => self.at.round() as usize,
        };
        if let Some(c) = self.cont {
            for i in 0..OVL {
                let g = (i as f32 + 0.5) / OVL as f32;
                for k in 0..ch {
                    let (a, b) = (self.buf[(c + i) * ch + k], self.buf[(start + i) * ch + k]);
                    self.out.push(a + (b - a) * g);
                }
            }
            self.out.extend_from_slice(&self.buf[(start + OVL) * ch..(start + SEG) * ch]);
        } else {
            self.out.extend_from_slice(&self.buf[start * ch..(start + SEG) * ch]);
        }
        self.at += SEG as f64 * tempo;
        self.tempo = tempo;
        self.cont = Some(start + SEG);
        // Keep what the next search may look at.
        let drop = (self.at as usize).saturating_sub(SEEK + 2).min(start + SEG);
        self.buf.drain(..drop * ch);
        self.at -= drop as f64;
        self.cont = Some(start + SEG - drop);
    }

    /// Back to plain playback: everything after the last segment follows as it is.
    fn release(&mut self) {
        let cont = self.cont.take().unwrap_or(self.at as usize).min(self.buf.len() / self.ch);
        self.out.extend_from_slice(&self.buf[cont * self.ch..]);
        self.buf.clear();
        (self.at, self.tempo) = (0.0, 1.0);
    }
}

/// One song being played: decoder -> 48 kHz (and speed) -> tempo -> censor.
pub(super) struct Deck {
    dec: Box<dyn AudioDecoder>,
    resampler: CubicResampler,
    stretch: Option<Stretch>,
    released: bool,
    censor: CensorFx,
    pub(super) ch: usize,
    sr: f64,
    pub(super) dur: f64,
    /// Song position (seconds) of the next frame `render` gives out.
    pub(super) pos: f64,
    /// Song position of the next frame `pull` gives out (ahead of `pos` while stretching).
    head: f64,
}

impl Deck {
    pub(super) fn new(dec: Box<dyn AudioDecoder>, pos: f64, censor: CensorFx) -> Self {
        let ch = dec.channels();
        let mut resampler = CubicResampler::new();
        resampler.set_channels(ch);
        Self {
            ch,
            sr: dec.sample_rate().max(1) as f64,
            dur: dec.duration_sec(),
            pos,
            head: pos,
            dec,
            resampler,
            stretch: None,
            released: false,
            censor,
        }
    }

    pub(super) fn seek(&mut self, t: f64) -> bool {
        if self.dec.seek(t).is_err() {
            return false;
        }
        self.resampler.reset();
        self.stretch = None;
        self.released = false;
        self.censor.reset();
        self.pos = self.dec.position_sec();
        self.head = self.pos;
        true
    }

    /// Decodes and resamples up to `frames` frames onto `out`; fewer only at the end.
    fn pull(&mut self, speed: f64, frames: usize, out: &mut Vec<f32>, scratch: &mut Vec<f32>) -> usize {
        let ratio = (self.sr / OUT_RATE_F64) * speed;
        let need = (frames as f64 * ratio).ceil() as usize + 8;
        while self.resampler.available_frames() < need {
            scratch.clear();
            match self.dec.decode_frames(scratch) {
                Ok(true) => self.resampler.push_frames(scratch),
                Ok(false) | Err(_) => break,
            }
        }
        let n = self.resampler.process(ratio, frames, out).0;
        self.head += n as f64 * speed / OUT_RATE_F64;
        n
    }

    /// Appends up to `frames` frames to `out` and returns how many; fewer only at the end.
    /// `speed` also moves the pitch (like a record), `tempo` doesn't.
    fn render(&mut self, speed: f64, tempo: f64, frames: usize, out: &mut Vec<f32>, scratch: &mut Vec<f32>) -> usize {
        let from = out.len();
        let start = self.pos;
        let stretching = (tempo - 1.0).abs() > 1e-5;
        if stretching && self.stretch.is_none() {
            self.stretch = Some(Stretch::new(self.ch));
        }
        let mut rate = speed;
        let n = if let Some(mut st) = self.stretch.take() {
            if stretching {
                rate *= tempo;
            } else if !self.released {
                st.release();
                self.released = true;
            }
            while stretching && st.ready() < frames {
                let have = st.buf.len() / self.ch;
                if have < st.need() && self.pull(speed, st.need() - have, &mut st.buf, scratch) > 0 {
                    continue;
                }
                if st.buf.len() / self.ch < st.need() {
                    // End of the song: give out what is left as it is.
                    st.release();
                    break;
                }
                st.step(tempo);
            }
            let n = st.ready().min(frames);
            out.extend_from_slice(&st.out[st.out_at * self.ch..(st.out_at + n) * self.ch]);
            st.out_at += n;
            if n == frames || stretching {
                self.stretch = Some(st);
                n
            } else {
                self.released = false;
                n + self.pull(speed, frames - n, out, scratch)
            }
        } else {
            self.pull(speed, frames, out, scratch)
        };
        self.pos = self.head - self.stretch.as_ref().map_or(0.0, |s| s.lag()) * speed / OUT_RATE_F64;
        self.censor.process(&mut out[from..], self.ch, start, rate);
        if self.dur <= 0.0 {
            self.dur = self.dec.duration_sec();
        }
        n
    }
}

/// The incoming song of a crossfade that has not reached its cue yet.
pub(super) struct PendingFade {
    pub(super) deck: Deck,
    /// Position in the outgoing song where this one starts.
    pub(super) fire_at: f64,
    /// Overlap in song seconds.
    pub(super) overlap: f64,
    /// Beatmatch: (outgoing BPM, incoming BPM).
    pub(super) tempo: Option<(f64, f64)>,
    pub(super) bass_swap: bool,
    /// Gain and filter automation of the style (default: a plain fade).
    pub(super) auto: Automation,
}

/// Echo out: the outgoing song's last beat loops, each repeat quieter by the feedback.
struct EchoLine {
    buf: Vec<f32>,
    /// Frames in one loop.
    len: usize,
    pos: usize,
    feedback: f32,
}

impl EchoLine {
    /// `recent` is the outgoing song's latest output (interleaved), so the loop starts on its
    /// last beat. `speed` is the playback speed: the delay is in song time.
    fn new(e: &Echo, ch: usize, recent: &[f32], speed: f64) -> Self {
        let len = ((e.delay / speed * OUT_RATE_F64).round() as usize).clamp(1, MAX_ECHO);
        let mut buf = vec![0.0f32; len * ch];
        let have = (recent.len() / ch).min(len);
        buf[(len - have) * ch..].copy_from_slice(&recent[recent.len() - have * ch..]);
        Self { buf, len, pos: 0, feedback: e.feedback.clamp(0.0, 0.95) }
    }

    /// Adds the next echo frame to `out` (scaled by `wet`) and moves the loop on.
    fn frame(&mut self, out: &mut [f32], wet: f32) {
        let at = self.pos * out.len();
        for (c, o) in out.iter_mut().enumerate() {
            let e = self.buf[at + c];
            *o += e * wet;
            self.buf[at + c] = e * self.feedback;
        }
        self.pos = (self.pos + 1) % self.len;
    }
}

/// Keeps the last `MAX_ECHO` frames of the playing song, for an echo to repeat from.
fn remember(recent: &mut Vec<f32>, ch: usize, block: &[f32]) {
    recent.extend_from_slice(block);
    let keep = MAX_ECHO * ch;
    if recent.len() > 2 * keep {
        recent.drain(..recent.len() - keep);
    }
}

/// A running crossfade; the incoming song already is the main deck.
struct Fade {
    old: Deck,
    total: f64,
    done: f64,
    tempo: Option<(f64, f64)>,
    /// A bass shelf per side (old, new), so the bass can be handed over separately.
    bass: Option<[MultiBiquad; 2]>,
    auto: Automation,
    /// The outgoing side's high-pass sweep, when the style has one.
    hp: Option<MultiBiquad>,
    /// The incoming side's low-pass opening, when the style has one.
    lp: Option<MultiBiquad>,
    echo: Option<EchoLine>,
}

impl Fade {
    /// (old, new) gain at `t` 0..1 of the overlap: the style's curve, else equal power.
    fn gains(&self, t: f64) -> (f32, f32) {
        let (a, b) = blend(t);
        let t = t as f32;
        (self.auto.out_gain.at(t, a), self.auto.in_gain.at(t, b))
    }
}

/// (old, new) gain of everything but the bass, at `t` 0..1 of the overlap: equal power.
fn blend(t: f64) -> (f32, f32) {
    let a = t.clamp(0.0, 1.0) * std::f64::consts::FRAC_PI_2;
    (a.cos() as f32, a.sin() as f32)
}

/// (old, new) gain of the bass when it is swapped: one song has it at any time.
fn bass_blend(t: f64) -> (f32, f32) {
    blend((t - 0.42) / 0.16)
}

/// Sets a side's shelf so that, on top of its fade `gain`, its bass sounds at `bass`.
fn set_shelf(f: &mut MultiBiquad, gain: f32, bass: f32) {
    let db = 20.0 * (bass as f64 / gain.max(1e-3) as f64).clamp(0.04, 1.6).log10();
    f.set_low_shelf(BASS_HZ, OUT_RATE_F64, db, 0.8);
}

#[derive(Default)]
pub(super) struct Mixer {
    pub(super) deck: Option<Deck>,
    pub(super) pending: Option<PendingFade>,
    fade: Option<Fade>,
    tail: Vec<f32>,
    scratch: Vec<f32>,
    /// The playing song's latest output, for an echo out to repeat.
    recent: Vec<f32>,
}

impl Mixer {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn load(&mut self, deck: Deck) {
        self.clear();
        self.deck = Some(deck);
    }

    /// The song the app thinks is playing (the incoming one as soon as it is cued).
    pub(super) fn current(&mut self) -> Option<&mut Deck> {
        match &mut self.pending {
            Some(p) => Some(&mut p.deck),
            None => self.deck.as_mut(),
        }
    }

    /// Song position and duration to show. Before the cue it counts up to the cue point.
    pub(super) fn clock(&self) -> (f64, f64) {
        match (&self.pending, &self.deck) {
            (Some(p), Some(d)) => (p.deck.pos - (p.fire_at - d.pos).max(0.0), p.deck.dur),
            (_, Some(d)) => (d.pos, d.dur),
            _ => (0.0, 0.0),
        }
    }

    pub(super) fn set_censored(&mut self, ranges: Vec<(f64, f64)>, style: CensorStyle) {
        if let Some(d) = self.current() {
            d.censor.set(ranges, style);
        }
    }

    /// Seeks the current song; a crossfade in progress ends right there.
    pub(super) fn seek(&mut self, t: f64) -> bool {
        let ok = self.current().is_some_and(|d| d.seek(t));
        if ok {
            self.fade = None;
            self.recent.clear();
            if let Some(p) = self.pending.take() {
                self.deck = Some(p.deck);
            }
        }
        ok
    }

    pub(super) fn cue(&mut self, p: PendingFade) {
        // A cue during a running fade: the older song has had its time.
        self.fade = None;
        self.pending = Some(p);
    }

    fn start_fade(&mut self, speed: f64) {
        let Some(PendingFade { deck, overlap, tempo, bass_swap, auto, .. }) = self.pending.take() else {
            return;
        };
        let ch = deck.ch;
        let bass = bass_swap.then(|| [MultiBiquad { active: true, ..MultiBiquad::default() }; 2]);
        let hp = (!auto.out_hp.0.is_empty()).then(MultiBiquad::default);
        let lp = (!auto.in_lp.0.is_empty()).then(MultiBiquad::default);
        let echo = auto.echo.as_ref().map(|e| EchoLine::new(e, ch, &self.recent, speed));
        if let Some(old) = self.deck.replace(deck) {
            self.fade = Some(Fade {
                old,
                total: (overlap / speed * OUT_RATE_F64).max(1.0),
                done: 0.0,
                tempo,
                bass,
                auto,
                hp,
                lp,
                echo,
            });
        }
    }

    /// Renders the next block (at most `BLOCK_FRAMES`) into `out`; false at the end.
    pub(super) fn render(&mut self, speed: f64, out: &mut Vec<f32>) -> bool {
        out.clear();
        let mut frames = BLOCK_FRAMES;
        if let (Some(p), Some(d)) = (&self.pending, &self.deck) {
            // Stop this block exactly at the cue, so the new song starts on the sample.
            let left = ((p.fire_at - d.pos) / speed * OUT_RATE_F64).round();
            if left < 1.0 {
                self.start_fade(speed);
            } else {
                frames = frames.min(left as usize);
            }
        }
        let Some(deck) = self.deck.as_mut() else { return false };
        let Some(f) = self.fade.as_mut() else {
            if deck.render(speed, 1.0, frames, out, &mut self.scratch) > 0 {
                remember(&mut self.recent, deck.ch, out);
                return true;
            }
            // Ended before the cue: the next song starts now.
            if self.pending.is_some() {
                self.start_fade(speed);
                self.fade = None;
                return self.render(speed, out);
            }
            return false;
        };

        let ch = deck.ch;
        let (t0, t1) = (f.done / f.total, (f.done + frames as f64) / f.total);
        // One shared tempo, gliding from the old song's to the new one's.
        let (ta, tb) = match f.tempo {
            Some((a, b)) if t1 < 1.0 => {
                let now = a + (b - a) * smooth(t0);
                (now / a, now / b)
            }
            _ => (1.0, 1.0),
        };
        let got = deck.render(speed, tb, frames, out, &mut self.scratch);
        self.tail.clear();
        // Stretched for the whole mix even where the tempo is momentarily its own, so the
        // stretcher doesn't stop and start.
        let ta = if f.tempo.is_some() && (ta - 1.0).abs() < 2e-5 { 1.0 + 2e-5 } else { ta };
        f.old.render(speed, ta, frames, &mut self.tail, &mut self.scratch);
        self.tail.resize(frames * ch, 0.0);
        out.resize(frames * ch, 0.0);

        let mid = 0.5 * (t0 + t1);
        let ((a0, b0), (a1, b1)) = (f.gains(t0), f.gains(t1));
        let ((ga_mid, gb_mid), (la, lb)) = (f.gains(mid), bass_blend(mid));
        if let Some([fa, fb]) = &mut f.bass {
            set_shelf(fa, ga_mid, la);
            set_shelf(fb, gb_mid, if t1 >= 1.0 { gb_mid } else { lb });
            for (filter, buf) in [(fa, &mut self.tail), (fb, &mut *out)] {
                for s in buf.chunks_exact_mut(ch) {
                    for (x, f) in s.iter_mut().zip(filter.ch.iter_mut()) {
                        *x = f.process(*x);
                    }
                }
            }
        }
        if let Some(hp) = f.hp.as_mut() {
            hp.set_highpass(f.auto.out_hp.at(mid as f32, 20.0).clamp(20.0, 18_000.0) as f64, OUT_RATE_F64, BUTTER_Q);
            for s in self.tail.chunks_exact_mut(ch) {
                for (x, bq) in s.iter_mut().zip(hp.ch.iter_mut()) {
                    *x = bq.process(*x);
                }
            }
        }
        if let Some(lp) = f.lp.as_mut() {
            lp.set_lowpass(f.auto.in_lp.at(mid as f32, 20_000.0).clamp(20.0, 20_000.0) as f64, OUT_RATE_F64, BUTTER_Q);
            for s in out.chunks_exact_mut(ch) {
                for (x, bq) in s.iter_mut().zip(lp.ch.iter_mut()) {
                    *x = bq.process(*x);
                }
            }
        }
        for (i, (o, s)) in out.chunks_exact_mut(ch).zip(self.tail.chunks_exact(ch)).enumerate() {
            let k = i as f32 / frames as f32;
            let (ga, gb) = (a0 + (a1 - a0) * k, b0 + (b1 - b0) * k);
            for c in 0..ch {
                o[c] = s[c] * ga + o[c] * gb;
            }
            // The echo fades out with the overlap, while the outgoing dry signal has already gone.
            if let Some(e) = f.echo.as_mut() {
                e.frame(o, blend((f.done + i as f64) / f.total).0);
            }
        }
        f.done += frames as f64;
        if f.done >= f.total {
            self.fade = None;
            self.tail = Vec::new();
        }
        if got == 0 {
            // The new song ended inside its own fade-in (a very short file).
            self.fade = None;
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transitions::Curve;

    /// Plays a buffer of stereo 48 kHz samples.
    struct Mem {
        pcm: Vec<f32>,
        at: usize,
    }

    impl AudioDecoder for Mem {
        fn sample_rate(&self) -> u32 {
            OUT_RATE
        }
        fn duration_sec(&self) -> f64 {
            self.pcm.len() as f64 / 2.0 / OUT_RATE_F64
        }
        fn position_sec(&self) -> f64 {
            self.at as f64 / 2.0 / OUT_RATE_F64
        }
        fn decode_stereo(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
            let n = 2000.min(self.pcm.len() - self.at);
            out.extend_from_slice(&self.pcm[self.at..self.at + n]);
            self.at += n;
            Ok(n > 0)
        }
        fn seek(&mut self, t: f64) -> Result<(), String> {
            self.at = ((t * OUT_RATE_F64) as usize * 2).min(self.pcm.len());
            Ok(())
        }
    }

    fn deck(pcm: Vec<f32>, pos: f64) -> Deck {
        let mut dec = Mem { pcm, at: 0 };
        dec.seek(pos).unwrap();
        Deck::new(Box::new(dec), pos, CensorFx::new(Vec::new(), CensorStyle::default()))
    }

    fn tone(hz: f32, secs: f64, amp: f32) -> Vec<f32> {
        (0..(secs * OUT_RATE_F64) as usize)
            .flat_map(|i| {
                let s = (2.0 * std::f32::consts::PI * hz * i as f32 / OUT_RATE as f32).sin() * amp;
                [s, s]
            })
            .collect()
    }

    /// Short clicks at `bpm`, the first at `first` seconds.
    fn clicks(hz: f32, bpm: f64, first: f64, secs: f64) -> Vec<f32> {
        let mut v = vec![0.0f32; (secs * OUT_RATE_F64) as usize * 2];
        let mut t = first;
        while t < secs - 0.1 {
            let s = (t * OUT_RATE_F64).round() as usize;
            for i in 0..1500 {
                let x = (-(i as f32) / 250.0).exp() * (2.0 * std::f32::consts::PI * hz * i as f32 / OUT_RATE as f32).cos() * 0.5;
                v[(s + i) * 2] += x;
                v[(s + i) * 2 + 1] += x;
            }
            t += 60.0 / bpm;
        }
        v
    }

    fn play(m: &mut Mixer, speed: f64) -> Vec<f32> {
        let (mut all, mut b) = (Vec::new(), Vec::new());
        while m.render(speed, &mut b) {
            all.extend(b.chunks_exact(2).map(|s| s[0]));
        }
        all
    }

    /// Strength of `hz` in a window around `at` seconds.
    fn level(x: &[f32], hz: f32, at: f64) -> f32 {
        let s = (at * OUT_RATE_F64) as usize;
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for i in 0..4800 {
            let p = 2.0 * std::f32::consts::PI * hz * i as f32 / OUT_RATE as f32;
            re += x[s + i] * p.cos();
            im += x[s + i] * p.sin();
        }
        (re * re + im * im).sqrt() / 2400.0
    }

    /// Attack times: the first sample over the threshold after a quiet stretch.
    fn onsets(x: &[f32], thr: f32) -> Vec<f64> {
        let mut out: Vec<f64> = Vec::new();
        let mut last = -1.0;
        for (i, v) in x.iter().enumerate() {
            let t = i as f64 / OUT_RATE_F64;
            if v.abs() > thr {
                if t - last > 0.08 {
                    out.push(t);
                }
                last = t;
            }
        }
        out
    }

    #[test]
    fn plain_crossfade_keeps_level_and_timing() {
        let mut m = Mixer::default();
        m.load(deck(tone(1000.0, 10.0, 0.4), 0.0));
        m.cue(PendingFade { deck: deck(tone(2000.0, 10.0, 0.4), 1.0), fire_at: 7.0, overlap: 2.0, tempo: None, bass_swap: false, auto: Automation::default() });
        assert!(m.clock().0 < -5.0 && (m.clock().1 - 10.0).abs() < 1e-6);
        let x = play(&mut m, 1.0);
        // 7 s of A, then B from 1 s on.
        assert!((x.len() as f64 / OUT_RATE_F64 - 16.0).abs() < 0.001, "{}", x.len());
        assert!((level(&x, 1000.0, 5.0) - 0.4).abs() < 0.01 && level(&x, 2000.0, 5.0) < 0.01);
        assert!((level(&x, 1000.0, 7.95) - 0.283).abs() < 0.02 && (level(&x, 2000.0, 7.95) - 0.283).abs() < 0.02);
        assert!((level(&x, 2000.0, 9.5) - 0.4).abs() < 0.01 && level(&x, 1000.0, 9.5) < 0.01);
        // No clicks: a 2 kHz + 1 kHz mix never steps faster than its own slope.
        let step = x.windows(2).map(|w| (w[0] - w[1]).abs()).fold(0.0, f32::max);
        assert!(step < 0.13, "{step}");
    }

    #[test]
    fn beatmatched_songs_stay_on_the_beat() {
        // A: 120 BPM clicks, B: 128 BPM clicks with its first beat at 1.0 s.
        let (a, b) = (clicks(3000.0, 120.0, 0.0, 30.0), clicks(1500.0, 128.0, 1.0, 30.0));
        let mut m = Mixer::default();
        m.load(deck(a, 0.0));
        m.cue(PendingFade { deck: deck(b, 1.0), fire_at: 20.0, overlap: 8.0, tempo: Some((120.0, 128.0)), bass_swap: true, auto: Automation::default() });
        let x = play(&mut m, 1.0);
        let on = onsets(&x, 0.1);
        let mix: Vec<f64> = on.iter().copied().filter(|t| *t > 19.8 && *t < 28.5).collect();
        // Apart by more than ~15 ms the two clicks would show up as uneven or extra onsets.
        let gaps: Vec<f64> = mix.windows(2).map(|w| w[1] - w[0]).collect();
        for (i, g) in gaps.iter().enumerate() {
            assert!(*g > 60.0 / 128.0 - 0.02 && *g < 0.5 + 0.02, "gap {i} at {:.2}s: {g:.3}", mix[i]);
        }
        // Afterwards B plays at its own tempo.
        let after: Vec<f64> = on.iter().copied().filter(|t| *t > 29.0 && *t < 34.0).collect();
        let mean = (after[after.len() - 1] - after[0]) / (after.len() - 1) as f64;
        assert!((mean - 60.0 / 128.0).abs() < 0.001, "{mean}");
    }

    #[test]
    fn stretching_keeps_the_pitch_and_position() {
        let mut d = deck(tone(440.0, 20.0, 0.4), 0.0);
        let (mut x, mut scratch) = (Vec::new(), Vec::new());
        for _ in 0..500 {
            assert_eq!(d.render(1.0, 1.08, BLOCK_FRAMES, &mut x, &mut scratch), BLOCK_FRAMES);
        }
        assert!((d.pos - 500.0 * 512.0 * 1.08 / OUT_RATE_F64).abs() < 1e-4, "{}", d.pos);
        for _ in 0..100 {
            d.render(1.0, 1.0, BLOCK_FRAMES, &mut x, &mut scratch);
        }
        assert!(d.stretch.is_none(), "goes back to plain playback");
        let l: Vec<f32> = x.chunks_exact(2).map(|s| s[0]).collect();
        for at in [1.0, 3.0, 5.0, 6.0] {
            assert!((level(&l, 440.0, at) - 0.4).abs() < 0.03, "{at}: {}", level(&l, 440.0, at));
        }
        let step = l.windows(2).map(|w| (w[0] - w[1]).abs()).fold(0.0, f32::max);
        assert!(step < 0.4 * 0.0576 * 1.3, "{step}");
        // The reported position matches what is heard: compare phase with the source.
        let i = l.len() - 2000;
        let t = d.pos - 2000.0 / OUT_RATE_F64;
        let want = (2.0 * std::f64::consts::PI * 440.0 * t).sin() as f32 * 0.4;
        assert!((l[i] - want).abs() < 0.03, "{} vs {want}", l[i]);
    }

    #[test]
    fn bass_is_swapped_not_doubled() {
        let mut m = Mixer::default();
        m.load(deck(tone(50.0, 20.0, 0.4), 0.0));
        m.cue(PendingFade { deck: deck(tone(70.0, 20.0, 0.4), 0.0), fire_at: 10.0, overlap: 8.0, tempo: None, bass_swap: true, auto: Automation::default() });
        let x = play(&mut m, 1.0);
        assert!(level(&x, 50.0, 12.0) > 0.36 && level(&x, 70.0, 12.0) < 0.06);
        assert!(level(&x, 50.0, 16.0) < 0.06 && level(&x, 70.0, 16.0) > 0.36);
    }

    #[test]
    fn seeking_or_an_early_end_finishes_the_crossfade() {
        let cue = |fire_at| PendingFade { deck: deck(tone(2000.0, 10.0, 0.4), 0.0), fire_at, overlap: 2.0, tempo: None, bass_swap: false, auto: Automation::default() };
        let mut m = Mixer::default();
        m.load(deck(tone(1000.0, 10.0, 0.4), 0.0));
        m.cue(cue(8.0));
        assert!(m.seek(5.0));
        let x = play(&mut m, 1.0);
        assert!((x.len() as f64 / OUT_RATE_F64 - 5.0).abs() < 0.001 && level(&x, 1000.0, 0.5) < 0.01);
        // The old song is shorter than its cue says.
        m.load(deck(tone(1000.0, 3.0, 0.4), 0.0));
        m.cue(cue(8.0));
        let x = play(&mut m, 1.0);
        assert!((x.len() as f64 / OUT_RATE_F64 - 13.0).abs() < 0.001);
    }

    fn auto_cue(pcm: Vec<f32>, fire_at: f64, overlap: f64, auto: Automation) -> PendingFade {
        PendingFade { deck: deck(pcm, 0.0), fire_at, overlap, tempo: None, bass_swap: false, auto }
    }

    #[test]
    fn automation_curves_set_both_gains() {
        let mut m = Mixer::default();
        m.load(deck(tone(1000.0, 10.0, 0.4), 0.0));
        let auto = Automation {
            out_gain: Curve(vec![(0.0, 0.5), (1.0, 0.5)]),
            in_gain: Curve(vec![(0.0, 0.25), (1.0, 0.25)]),
            ..Automation::default()
        };
        m.cue(PendingFade { deck: deck(tone(2000.0, 10.0, 0.4), 1.0), fire_at: 7.0, overlap: 2.0, tempo: None, bass_swap: false, auto });
        let x = play(&mut m, 1.0);
        assert!((level(&x, 1000.0, 7.9) - 0.2).abs() < 0.02, "{}", level(&x, 1000.0, 7.9));
        assert!((level(&x, 2000.0, 7.9) - 0.1).abs() < 0.02, "{}", level(&x, 2000.0, 7.9));
    }

    #[test]
    fn high_pass_sweep_thins_the_outgoing_song() {
        let auto = Automation { out_hp: Curve(vec![(0.0, 2000.0), (1.0, 2000.0)]), ..Automation::default() };
        let mut m = Mixer::default();
        m.load(deck(tone(100.0, 20.0, 0.4), 0.0));
        m.cue(auto_cue(tone(5000.0, 20.0, 0.0), 10.0, 8.0, auto));
        let x = play(&mut m, 1.0);
        assert!(level(&x, 100.0, 5.0) > 0.36, "untouched before the overlap");
        assert!(level(&x, 100.0, 12.0) < 0.02, "{}", level(&x, 100.0, 12.0));
    }

    #[test]
    fn low_pass_opening_hides_the_incoming_highs() {
        // The incoming gain is pinned to 1 so the level read is the filter's alone.
        let auto = || Automation {
            in_gain: Curve(vec![(0.0, 1.0), (1.0, 1.0)]),
            in_lp: Curve(vec![(0.0, 300.0), (1.0, 300.0)]),
            ..Automation::default()
        };
        let mut m = Mixer::default();
        m.load(deck(tone(100.0, 20.0, 0.0), 0.0));
        m.cue(auto_cue(tone(3000.0, 20.0, 0.4), 10.0, 8.0, auto()));
        let x = play(&mut m, 1.0);
        assert!(level(&x, 3000.0, 12.0) < 0.02, "{}", level(&x, 3000.0, 12.0));
        let mut m = Mixer::default();
        m.load(deck(tone(100.0, 20.0, 0.0), 0.0));
        m.cue(auto_cue(tone(150.0, 20.0, 0.4), 10.0, 8.0, auto()));
        let x = play(&mut m, 1.0);
        assert!(level(&x, 150.0, 12.0) > 0.3, "{}", level(&x, 150.0, 12.0));
    }

    #[test]
    fn echo_out_repeats_the_last_beat_and_decays() {
        // Clicks every half second (120 BPM); the outgoing song drops out at the cue (10 s).
        let style = |echo: Option<Echo>| Automation {
            out_gain: Curve(vec![(0.0, 1.0), (0.02, 0.0), (1.0, 0.0)]),
            echo,
            ..Automation::default()
        };
        let run = |auto: Automation| {
            let mut m = Mixer::default();
            m.load(deck(clicks(3000.0, 120.0, 0.0, 30.0), 0.0));
            m.cue(auto_cue(vec![0.0; 30 * OUT_RATE as usize * 2], 10.0, 6.0, auto));
            let x = play(&mut m, 1.0);
            onsets(&x, 0.1).into_iter().filter(|t| *t > 10.2 && *t < 15.5).collect::<Vec<f64>>()
        };
        let without = run(style(None));
        let with = run(style(Some(Echo { delay: 0.5, feedback: 0.75 })));
        assert!(without.is_empty(), "{without:?}");
        assert!(with.len() >= 3, "{with:?}");
        for w in with.windows(2) {
            assert!(((w[1] - w[0]) - 0.5).abs() < 0.03, "{with:?}");
        }
    }
}
