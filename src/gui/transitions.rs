//! The Mix editor: a sheet for designing the transition from one song into the next (where the
//! outgoing song starts mixing out, where the incoming one starts, how long the overlap is, the
//! style and the volume curves). Opened from a song's menu ("Edit transition to next song") or
//! from the queue's transition chip (`transition_chip`). Saves a `CustomTransition` into the
//! library, which the planner then plays instead of its own pick.
//!
//! Both strips share one clock: the mix point sits on the centre line, each strip shows 20 s of
//! its song either side of it, so the overlap band lines up between the two songs.

use std::{
    cell::Cell,
    collections::HashMap,
    f32::consts::{FRAC_PI_2, TAU},
    path::Path,
    process::Stdio,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use gpui::{
    canvas, div, fill, hsla, img, point, prelude::*, px, Animation, AnimationExt as _, AnyElement, Bounds, Context, Div,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, Pixels, SharedString, Stateful, Window,
};

use super::{pop_in, style::*, Player};
use crate::{
    dna::SongDna,
    transitions::{self as model, Curve, CustomTransition, Style},
    View,
};

/// Seconds of each song shown on either side of its mix point.
const HALF: f64 = 20.0;
const WIN: f64 = HALF * 2.0;
/// Longest overlap the length slider allows.
const MAX_LEN: f64 = 20.0;
const DEFAULT_LEN: f64 = 8.0;
/// The default mix point is this many seconds before the end of the outgoing song.
const DEFAULT_TAIL: f64 = 8.0;
/// Envelope decode rate, and how many envelope values there are per second of song.
const SR: u32 = 2000;
const BINS: f64 = 50.0;
const STRIP_H: f32 = 72.0;
const SHEET_W: f32 = 640.0;
/// Horizontal distance between two waveform bars, in px.
const BAR_PITCH: f32 = 3.0;

/// Peak envelope of a song: `BINS` values per second, each normalized to 0..1.
pub struct Wave {
    dur: f64,
    peaks: Vec<f32>,
}

impl Wave {
    /// The largest peak between media times `t0` and `t1`.
    fn peak(&self, t0: f64, t1: f64) -> f32 {
        let i0 = (t0 * BINS).floor().max(0.) as usize;
        let i1 = ((t1 * BINS).ceil().max(0.) as usize).max(i0 + 1);
        self.peaks
            .get(i0..i1.min(self.peaks.len()))
            .map_or(0., |s| s.iter().copied().fold(0., f32::max))
    }
}

/// A background job's result: `Busy` until it lands, then `None` when it failed.
pub enum Load<T> {
    Busy,
    Done(Option<T>),
}

/// Envelopes and beat grids the editor has loaded, kept while the app runs.
#[derive(Default)]
pub struct MixCache {
    waves: HashMap<String, Load<Arc<Wave>>>,
    dna: HashMap<String, Load<Arc<SongDna>>>,
}

/// Something being dragged inside the editor.
#[derive(Clone, Copy)]
enum Drag {
    /// The mix point of song `which` (0 outgoing, 1 incoming); `x0` and `t0` are where it began.
    Mark { which: usize, x0: f32, t0: f64 },
    Length,
}

/// The open Mix editor.
pub struct MixEditor {
    from: String,
    to: String,
    draft: CustomTransition,
    /// The pair had a saved transition when the editor opened.
    saved: bool,
    /// The draft was changed, so the default mix point stops following the song length.
    touched: bool,
    epoch: usize,
    drag: Option<Drag>,
    /// Measured bounds of the two strips and the length slider, written by their canvases.
    strips: [Rc<Cell<Bounds<Pixels>>>; 2],
    slider: Rc<Cell<Bounds<Pixels>>>,
}

/// Volume-curve presets for the overlap. `Default` leaves the curve empty (the style decides).
#[derive(Clone, Copy, PartialEq)]
enum Preset {
    Default,
    Linear,
    Smooth,
    Late,
    Early,
}

const PRESETS: [(Preset, &str); 5] = [
    (Preset::Default, "Default"),
    (Preset::Linear, "Linear"),
    (Preset::Smooth, "Smooth"),
    (Preset::Late, "Late"),
    (Preset::Early, "Early"),
];

/// One waveform strip and what it shows.
struct Strip {
    which: usize,
    title: String,
    label: &'static str,
    at: f64,
    len: f64,
    gain: Curve,
    probe: Rc<Cell<Bounds<Pixels>>>,
    wave: Option<Arc<Wave>>,
    dna: Option<Arc<SongDna>>,
    failed: bool,
}

fn fresh_bounds() -> Rc<Cell<Bounds<Pixels>>> {
    Rc::new(Cell::new(Bounds::new(point(px(0.), px(0.)), gpui::size(px(560.), px(STRIP_H)))))
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), gpui::size(px(w.max(0.)), px(h.max(0.))))
}

/// The draft a pair starts from when nothing is saved for it: the AI style, the overlap eight
/// seconds before the end of the outgoing song.
fn default_draft(from: &str, to: &str, dur: f64) -> CustomTransition {
    CustomTransition {
        from: from.to_string(),
        to: to.to_string(),
        style: Style::Auto,
        out_at: (dur - DEFAULT_TAIL).max(0.),
        in_at: 0.,
        length: DEFAULT_LEN,
        out_gain: Curve::default(),
        in_gain: Curve::default(),
        beatmatch: true,
    }
}

/// What gets saved and previewed: Cut never overlaps, and every time stays in range.
fn tidy(mut t: CustomTransition) -> CustomTransition {
    t.out_at = t.out_at.max(0.);
    t.in_at = t.in_at.max(0.);
    t.length = if t.style == Style::Cut { 0. } else { t.length.clamp(0., MAX_LEN) };
    t
}

/// The beat nearest `t` when it's close enough to lock onto; `t` itself otherwise.
fn snap_mark(d: Option<&SongDna>, t: f64) -> f64 {
    let Some(d) = d.filter(|d| d.bpm.is_some()) else { return t };
    d.beats
        .iter()
        .copied()
        .filter(|b| (*b - t).abs() < 0.2)
        .min_by(|a, b| (*a - t).abs().total_cmp(&(*b - t).abs()))
        .unwrap_or(t)
}

/// Overlap lengths step by a beat when the song has a tempo, else by half a second.
fn snap_len(l: f64, bpm: Option<f64>) -> f64 {
    let step = bpm.filter(|b| *b > 30.).map_or(0.5, |b| 60. / b);
    ((l / step).round() * step).clamp(0., MAX_LEN)
}

fn is_down(d: &SongDna, i: usize) -> bool {
    d.downbeat_offset.is_some_and(|o| if i >= o { (i - o) % 4 == 0 } else { (o - i) % 4 == 0 })
}

/// `m:ss.s` for a media time.
fn fmt_mark(t: f64) -> String {
    let t = t.max(0.);
    let m = (t / 60.).floor();
    format!("{}:{:04.1}", m as u64, t - m * 60.)
}

/// Short label for a saved transition: "Fade 6s", "Echo out 8s", "Cut".
fn chip_text(t: &CustomTransition) -> String {
    let name = if t.style == Style::Auto { "Custom".to_string() } else { t.style.label().to_string() };
    if t.style == Style::Cut || t.length < 0.05 {
        name
    } else {
        format!("{name} {:.0}s", t.length)
    }
}

fn preset_curve(p: Preset, out: bool) -> Curve {
    let pts: Vec<(f32, f32)> = match (p, out) {
        (Preset::Default, _) => return Curve::default(),
        (Preset::Linear, true) => vec![(0., 1.), (1., 0.)],
        (Preset::Linear, false) => vec![(0., 0.), (1., 1.)],
        // Equal power: the two gains cross at about 0.7 so the loudness holds through the mix.
        (Preset::Smooth, _) => (0..=8)
            .map(|i| {
                let t = i as f32 / 8.;
                let g = if out { (t * FRAC_PI_2).cos() } else { (t * FRAC_PI_2).sin() };
                (t, g)
            })
            .collect(),
        (Preset::Late, true) => vec![(0., 1.), (0.6, 1.), (1., 0.)],
        (Preset::Late, false) => vec![(0., 0.), (0.5, 0.), (1., 1.)],
        (Preset::Early, true) => vec![(0., 1.), (0.4, 0.), (1., 0.)],
        (Preset::Early, false) => vec![(0., 0.), (0.4, 1.), (1., 1.)],
    };
    Curve(pts)
}

/// Which preset a curve matches (`None` for a hand-made curve).
fn preset_of(c: &Curve, out: bool) -> Option<Preset> {
    if c.0.is_empty() {
        return Some(Preset::Default);
    }
    [Preset::Linear, Preset::Smooth, Preset::Late, Preset::Early].into_iter().find(|p| {
        let r = preset_curve(*p, out);
        r.0.len() == c.0.len() && r.0.iter().zip(&c.0).all(|(a, b)| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01)
    })
}

/// Decodes a song to a mono 2 kHz envelope with ffmpeg. Runs off the UI thread.
fn decode_wave(path: &Path) -> Option<Wave> {
    let out = crate::proc::cmd("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-ac", "1", "-ar"])
        .arg(SR.to_string())
        .args(["-f", "f32le", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let pcm: Vec<f32> = out.stdout.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    let per = (SR as f64 / BINS) as usize;
    let mut peaks: Vec<f32> = pcm.chunks(per).map(|c| c.iter().fold(0f32, |m, s| m.max(s.abs()))).collect();
    let top = peaks.iter().copied().fold(1e-6f32, f32::max);
    for p in &mut peaks {
        *p = (*p / top).sqrt();
    }
    Some(Wave { dur: pcm.len() as f64 / SR as f64, peaks })
}

/// Paints one strip: the envelope around the centre line, the beat ticks, the overlap band
/// and the volume curve across it.
fn paint_strip(
    b: Bounds<Pixels>,
    wave: Option<&Wave>,
    dna: Option<&SongDna>,
    at: f64,
    len: f64,
    outgoing: bool,
    gain: &Curve,
    window: &mut Window,
) {
    let (ox, oy) = (f32::from(b.origin.x), f32::from(b.origin.y));
    let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
    if w < 2. || h < 2. {
        return;
    }
    let ws = at - HALF;
    let x_of = |t: f64| ((t - ws) / WIN * w as f64) as f32;
    let (bx0, bx1) = (x_of(at).clamp(0., w), x_of(at + len).clamp(0., w));
    if bx1 > bx0 {
        window.paint_quad(fill(rect(ox + bx0, oy, bx1 - bx0, h), accent_h().opacity(0.16)));
    }

    // Bars: one per BAR_PITCH px, each the largest peak in its slice of song time. The part of
    // the outgoing song after the overlap, and the incoming song before it, aren't heard.
    let mid = oy + h / 2.;
    let mut x = 0.;
    while x + 2. <= w {
        let t0 = ws + x as f64 / w as f64 * WIN;
        let t1 = ws + (x + BAR_PITCH) as f64 / w as f64 * WIN;
        let p = wave.map_or(0., |wv| wv.peak(t0, t1));
        let bh = (p * (h - 8.)).max(2.);
        let tm = (t0 + t1) / 2.;
        let region = if tm < at {
            0
        } else if tm <= at + len {
            1
        } else {
            2
        };
        let color = match (outgoing, region) {
            (_, 1) => accent_h(),
            (true, 0) | (false, 2) => hsla(0., 0., 1., 0.6),
            _ => hsla(0., 0., 1., 0.22),
        };
        window.paint_quad(fill(rect(ox + x, mid - bh / 2., BAR_PITCH - 1., bh), color).corner_radii(px(1.)));
        x += BAR_PITCH;
    }

    if let Some(d) = dna {
        for (i, &bt) in d.beats.iter().enumerate() {
            if bt < ws || bt > ws + WIN {
                continue;
            }
            let (th, a) = if is_down(d, i) { (h * 0.55, 0.5) } else { (h * 0.22, 0.22) };
            window.paint_quad(fill(rect(ox + x_of(bt), oy + h - th, 1., th), hsla(0., 0., 1., a)));
        }
    }

    // The volume curve across the overlap (linear stand-in when the curve is the style's own).
    if bx1 > bx0 {
        let n = 24;
        for k in 0..=n {
            let f = k as f32 / n as f32;
            let g = gain.at(f, if outgoing { 1. - f } else { f });
            let x = bx0 + f * (bx1 - bx0);
            let y = oy + 6. + (h - 12.) * (1. - g.clamp(0., 1.));
            window.paint_quad(fill(rect(ox + x - 1.5, y - 1.5, 3., 3.), hsla(0., 0., 1., 0.9)).corner_radii(px(1.5)));
        }
    }

    // The mix point: a centre line with a knob at each end.
    let cxp = ox + x_of(at).clamp(0., w);
    window.paint_quad(fill(rect(cxp - 1., oy, 2., h), hsla(0., 0., 1., 0.95)));
    window.paint_quad(fill(rect(cxp - 4., oy - 0.5, 8., 8.), hsla(0., 0., 1., 1.)).corner_radii(px(4.)));
    window.paint_quad(fill(rect(cxp - 4., oy + h - 7.5, 8., 8.), hsla(0., 0., 1., 1.)).corner_radii(px(4.)));
}

/// Placeholder bars that pulse while a song's envelope is still decoding.
fn shimmer(id: impl Into<gpui::ElementId>) -> impl IntoElement {
    let bars = (0..72).map(|i| {
        let h = 12. + ((i * 37 + 11) % 41) as f32;
        div().flex_1().h(px(h)).rounded(px(1.5)).bg(hsla(0., 0., 1., 0.14))
    });
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .gap(px(2.))
        .px(px(6.))
        .children(bars)
        .with_animation(
            id,
            Animation::new(Duration::from_millis(1400)).repeat(),
            |el, t| el.opacity(0.45 + 0.35 * (t * TAU).sin().abs()),
        )
}

impl Player {
    /// Opens the Mix editor for the pair `from` then `to`, loading their waveforms and beats.
    pub(super) fn open_mix(&mut self, from: String, to: String, cx: &mut Context<Self>) {
        let saved = model::find(&self.eng.lib.transitions, &from, &to).cloned();
        let is_saved = saved.is_some();
        let draft = saved.unwrap_or_else(|| default_draft(&from, &to, self.mix_dur(&from)));
        self.ctx_menu = None;
        self.popover = None;
        clear_sole_hover();
        self.modal_epoch += 1;
        self.mix = Some(MixEditor {
            from: from.clone(),
            to: to.clone(),
            draft,
            saved: is_saved,
            touched: false,
            epoch: self.modal_epoch,
            drag: None,
            strips: [fresh_bounds(), fresh_bounds()],
            slider: fresh_bounds(),
        });
        self.mix_load(&from, cx);
        self.mix_load(&to, cx);
        cx.notify();
    }

    /// `mixedit` (PEAR_TEST): the editor for the first two songs of the Songs list.
    pub(super) fn mix_test_open(&mut self, cx: &mut Context<Self>) {
        self.go(View::AllTracks, cx);
        let first = self.eng.track_list.first().cloned();
        let second = self.eng.track_list.get(1).cloned();
        if let (Some(a), Some(b)) = (first, second) {
            self.open_mix(a, b, cx);
        }
    }

    /// The song after `file` in the list on screen, or in the play order when no list shows it.
    pub(super) fn next_in_context(&self, file: &str) -> Option<String> {
        let listed = matches!(self.eng.view, View::AllTracks | View::Liked | View::Playlist(_) | View::Queue);
        if listed {
            if let Some(i) = self.eng.track_list.iter().position(|f| f == file) {
                return self.eng.track_list.get(i + 1).cloned().filter(|n| n != file);
            }
        }
        let mut order: Vec<String> = self.eng.player.current_file.iter().cloned().collect();
        order.extend(self.eng.queue.iter().cloned());
        order.extend(self.eng.upcoming.iter().cloned());
        let i = order.iter().position(|f| f == file)?;
        order.get(i + 1).cloned().filter(|n| n != file)
    }

    /// A small chip between two songs in the queue: "AI" or the saved transition. Click opens
    /// the editor for the pair.
    pub(super) fn transition_chip(&self, from: &str, to: &str, id: impl Into<gpui::ElementId>, cx: &mut Context<Self>) -> Stateful<Div> {
        let custom = model::find(&self.eng.lib.transitions, from, to).map(chip_text);
        let on = custom.is_some();
        let label = custom.unwrap_or_else(|| "AI".to_string());
        let (f, t) = (from.to_string(), to.to_string());
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .h(px(18.))
            .px(px(7.))
            .rounded_full()
            .cursor_pointer()
            .text_size(px(10.5))
            .font_weight(gpui::FontWeight::MEDIUM)
            .when(on, |d| d.bg(accent_h().opacity(0.18)).text_color(accent_h()))
            .when(!on, |d| {
                d.bg(hsla(0., 0., 1., 0.06))
                    .text_color(text2())
                    .hover(|s| s.bg(hsla(0., 0., 1., 0.12)).text_color(text()))
            })
            .child(icon("wave").size(px(9.)).text_color(if on { accent_h() } else { text3() }))
            .child(SharedString::from(label))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.open_mix(f.clone(), t.clone(), cx);
            }))
    }

    /// Duration of a song in seconds: the decoded length when known, else the library's.
    fn mix_dur(&self, file: &str) -> f64 {
        match self.mix_cache.waves.get(file) {
            Some(Load::Done(Some(w))) => w.dur,
            _ => self.eng.lib.entries.get(file).map_or(0., |e| e.duration_sec as f64),
        }
    }

    /// Latest mix point allowed in a song.
    fn mix_cap(&self, file: &str) -> f64 {
        let d = self.mix_dur(file);
        if d > 0. { d - 0.5 } else { 7200. }
    }

    fn mix_wave(&self, file: &str) -> Option<Arc<Wave>> {
        match self.mix_cache.waves.get(file) {
            Some(Load::Done(Some(w))) => Some(w.clone()),
            _ => None,
        }
    }

    fn mix_dna(&self, file: &str) -> Option<Arc<SongDna>> {
        match self.mix_cache.dna.get(file) {
            Some(Load::Done(Some(d))) => Some(d.clone()),
            _ => None,
        }
    }

    fn mix_failed(&self, file: &str) -> bool {
        matches!(self.mix_cache.waves.get(file), Some(Load::Done(None)))
    }

    fn mix_title(&self, file: &str) -> String {
        self.eng.lib.entries.get(file).map_or_else(|| file.to_string(), |e| e.title.clone())
    }

    fn mix_cover(&mut self, file: &str, size: f32) -> AnyElement {
        match self.thumbs.get(&self.eng, file) {
            Some(p) => img(p).size(px(size)).rounded(px(5.)).object_fit(ObjectFit::Cover).flex_none().into_any_element(),
            None => art_placeholder(size, 5.).into_any_element(),
        }
    }

    /// Starts the envelope and beat-grid jobs for a song, unless they are done or running.
    fn mix_load(&mut self, file: &str, cx: &mut Context<Self>) {
        let dir = self.eng.dir.clone();
        if !self.mix_cache.waves.contains_key(file) {
            self.mix_cache.waves.insert(file.to_string(), Load::Busy);
            let (key, path) = (file.to_string(), dir.join(file));
            let bg = cx.background_executor().clone();
            cx.spawn(async move |this, cx| {
                let wave = bg.spawn(async move { decode_wave(&path) }).await;
                let _ = this.update(cx, |p, cx| {
                    p.mix_cache.waves.insert(key.clone(), Load::Done(wave.map(Arc::new)));
                    p.mix_retarget(&key);
                    cx.notify();
                });
            })
            .detach();
        }
        if !self.mix_cache.dna.contains_key(file) {
            self.mix_cache.dna.insert(file.to_string(), Load::Busy);
            let (key, job_dir) = (file.to_string(), dir.clone());
            let bg = cx.background_executor().clone();
            cx.spawn(async move |this, cx| {
                let (job_key, job_dir2) = (key.clone(), job_dir.clone());
                let dna = bg.spawn(async move { crate::dna::load_or_analyze(&job_dir2, &job_key) }).await;
                let _ = this.update(cx, |p, cx| {
                    p.mix_cache.dna.insert(key, Load::Done(dna.map(Arc::new)));
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// A song's envelope just arrived: the default mix point follows its real length, as long
    /// as the user hasn't set a point or saved a transition for the pair.
    fn mix_retarget(&mut self, file: &str) {
        let dur = match self.mix_cache.waves.get(file) {
            Some(Load::Done(Some(w))) => w.dur,
            _ => return,
        };
        if let Some(m) = self.mix.as_mut() {
            if !m.saved && !m.touched && m.from == file {
                m.draft.out_at = (dur - DEFAULT_TAIL).max(0.);
            }
        }
    }

    /// Changes the draft and marks it touched.
    fn mix_update(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut CustomTransition)) {
        if let Some(m) = self.mix.as_mut() {
            f(&mut m.draft);
            m.touched = true;
        }
        cx.notify();
    }

    fn mix_set_style(&mut self, s: Style, cx: &mut Context<Self>) {
        self.mix_update(cx, move |t| {
            t.style = s;
            if s == Style::Cut {
                t.length = 0.;
            } else if t.length < 0.05 {
                t.length = DEFAULT_LEN;
            }
        });
    }

    fn mix_set_curve(&mut self, out: bool, p: Preset, cx: &mut Context<Self>) {
        self.mix_update(cx, move |t| {
            if out {
                t.out_gain = preset_curve(p, true);
            } else {
                t.in_gain = preset_curve(p, false);
            }
        });
    }

    /// Moves a mix point by `dir` beats (a second when the song has no tempo).
    fn mix_nudge(&mut self, which: usize, dir: f64, cx: &mut Context<Self>) {
        let Some(m) = self.mix.as_ref() else { return };
        let file = if which == 0 { m.from.clone() } else { m.to.clone() };
        let step = self.mix_dna(&file).and_then(|d| d.bpm).filter(|b| *b > 30.).map_or(1., |b| 60. / b);
        let cap = self.mix_cap(&file);
        self.mix_update(cx, move |t| {
            let v = if which == 0 { &mut t.out_at } else { &mut t.in_at };
            *v = (*v + dir * step).clamp(0., cap.max(0.));
        });
    }

    fn mix_begin_mark(&mut self, which: usize, x0: f32, cx: &mut Context<Self>) {
        if let Some(m) = self.mix.as_mut() {
            let t0 = if which == 0 { m.draft.out_at } else { m.draft.in_at };
            m.drag = Some(Drag::Mark { which, x0, t0 });
        }
        cx.notify();
    }

    fn mix_begin_length(&mut self, x: f32, cx: &mut Context<Self>) {
        if let Some(m) = self.mix.as_mut() {
            m.drag = Some(Drag::Length);
        }
        self.mix_length_at(x, cx);
    }

    /// Sets the overlap length from a horizontal position on the slider.
    fn mix_length_at(&mut self, x: f32, cx: &mut Context<Self>) {
        let Some(m) = self.mix.as_ref() else { return };
        let b = m.slider.get();
        let w = f32::from(b.size.width);
        if w <= 1. {
            return;
        }
        let f = ((x - f32::from(b.origin.x)) / w).clamp(0., 1.) as f64;
        let from = m.from.clone();
        let bpm = self.mix_dna(&from).and_then(|d| d.bpm);
        self.mix_update(cx, move |t| {
            if t.style != Style::Cut {
                t.length = snap_len(f * MAX_LEN, bpm);
            }
        });
    }

    pub(super) fn mix_drag_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(m) = self.mix.as_ref() else { return };
        let Some(drag) = m.drag else { return };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.mix_drag_end(cx);
            return;
        }
        let x = f32::from(ev.position.x);
        match drag {
            Drag::Length => self.mix_length_at(x, cx),
            Drag::Mark { which, x0, t0 } => {
                let w = f32::from(m.strips[which].get().size.width);
                if w <= 1. {
                    return;
                }
                let file = if which == 0 { m.from.clone() } else { m.to.clone() };
                let raw = t0 + (x - x0) as f64 / w as f64 * WIN;
                let cap = self.mix_cap(&file);
                let t = snap_mark(self.mix_dna(&file).as_deref(), raw).clamp(0., cap.max(0.));
                self.mix_update(cx, move |d| {
                    if which == 0 {
                        d.out_at = t;
                    } else {
                        d.in_at = t;
                    }
                });
            }
        }
    }

    pub(super) fn mix_drag_end(&mut self, cx: &mut Context<Self>) {
        if let Some(m) = self.mix.as_mut() {
            if m.drag.take().is_some() {
                cx.notify();
            }
        }
    }

    pub(super) fn mix_close(&mut self, cx: &mut Context<Self>) {
        self.mix = None;
        cx.notify();
    }

    /// Saves the draft as the pair's transition (replacing any earlier one) and closes.
    fn mix_save(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.mix.take() else { return };
        let t = tidy(m.draft);
        let (from, to) = (t.from.clone(), t.to.clone());
        self.eng.edit(|lib| {
            lib.transitions.retain(|x| !(x.from == from && x.to == to));
            lib.transitions.push(t);
        });
        self.eng.set_notice("Transition saved");
        cx.notify();
    }

    /// Removes the pair's saved transition, so the planner picks again.
    fn mix_reset(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.mix.as_ref() else { return };
        let (from, to) = (m.from.clone(), m.to.clone());
        let dur = self.mix_dur(&from);
        self.eng.edit(|lib| lib.transitions.retain(|t| !(t.from == from && t.to == to)));
        if let Some(m) = self.mix.as_mut() {
            m.draft = default_draft(&from, &to, dur);
            m.saved = false;
            m.touched = false;
        }
        self.eng.set_notice("Back to the AI transition");
        cx.notify();
    }

    fn mix_preview(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.mix.as_ref() else { return };
        let t = tidy(m.draft.clone());
        self.eng.preview_transition(&t);
        cx.notify();
    }

    fn mix_strip(&self, s: Strip, cx: &mut Context<Self>) -> Div {
        let which = s.which;
        let outgoing = which == 0;
        let (at, len) = (s.at, s.len);
        let loading = s.wave.is_none() && !s.failed;
        let body = div()
            .relative()
            .h(px(STRIP_H))
            .w_full()
            .rounded(px(9.))
            .overflow_hidden()
            .bg(hsla(0., 0., 1., 0.035))
            .border_1()
            .border_color(separator())
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.mix_begin_mark(which, f32::from(ev.position.x), cx);
            }))
            .child(
                canvas(
                    move |b, _, _| s.probe.set(b),
                    move |b, _, window, _| {
                        paint_strip(b, s.wave.as_deref(), s.dna.as_deref(), at, len, outgoing, &s.gain, window);
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .when(loading, |d| d.child(shimmer(("mix-shim", which))))
            .when(s.failed, |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.))
                        .text_color(text3())
                        .child("Couldn't read this song"),
                )
            });
        let (mark_word, mark_at) = (if outgoing { "out" } else { "in" }, at);
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .pb(px(5.))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.5))
                    .text_color(text2())
                    .child(SharedString::from(format!("{} · {}", s.label, s.title))),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(2.))
                    .child(div().text_size(px(11.5)).text_color(text()).child(SharedString::from(format!("Mix {mark_word} at {}", fmt_mark(mark_at)))))
                    .child(
                        icon_button(("mix-nudge-l", which), "chevron-left", 8., text2())
                            .on_click(cx.listener(move |this, _, _, cx| this.mix_nudge(which, -1., cx))),
                    )
                    .child(
                        icon_button(("mix-nudge-r", which), "chevron-right", 8., text2())
                            .on_click(cx.listener(move |this, _, _, cx| this.mix_nudge(which, 1., cx))),
                    ),
            );
        div().flex().flex_col().child(head).child(body)
    }

    fn mix_header(&self, cov_a: AnyElement, cov_b: AnyElement, title_a: String, title_b: String, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.))
            .px(px(18.))
            .pt(px(16.))
            .pb(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .min_w_0()
                    .child(div().text_size(px(16.)).font_weight(gpui::FontWeight::BOLD).child("Transition"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .min_w_0()
                            .child(cov_a)
                            .child(div().min_w_0().truncate().text_size(px(12.)).child(SharedString::from(title_a)))
                            .child(icon("chevron-right").size(px(12.)).text_color(text3()))
                            .child(cov_b)
                            .child(div().min_w_0().truncate().text_size(px(12.)).child(SharedString::from(title_b))),
                    ),
            )
            .child(
                icon_button("mix-close", "x", 10., text2())
                    .flex_none()
                    .on_click(cx.listener(|this, _, _, cx| this.mix_close(cx))),
            )
    }

    fn mix_curve_row(&self, label: &'static str, out: bool, cur: &Curve, cx: &mut Context<Self>) -> Div {
        let now = preset_of(cur, out);
        let mut row = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(div().w(px(64.)).text_size(px(12.)).text_color(text2()).child(label));
        for (i, (p, name)) in PRESETS.into_iter().enumerate() {
            let id = (if out { "mix-out-curve" } else { "mix-in-curve" }, i);
            row = row.child(
                chip(id, name, now == Some(p))
                    .on_click(cx.listener(move |this, _, _, cx| this.mix_set_curve(out, p, cx))),
            );
        }
        row
    }

    fn mix_controls(&self, d: &CustomTransition, bpm: Option<f64>, slider: Rc<Cell<Bounds<Pixels>>>, cx: &mut Context<Self>) -> Div {
        let cut = d.style == Style::Cut;

        let mut styles = div().flex().flex_wrap().gap(px(6.));
        for (i, s) in Style::ALL.into_iter().enumerate() {
            styles = styles.child(
                chip(("mix-style", i), s.label(), d.style == s)
                    .on_click(cx.listener(move |this, _, _, cx| this.mix_set_style(s, cx))),
            );
        }

        let frac = (d.length / MAX_LEN).clamp(0., 1.) as f32;
        let beat = bpm.filter(|b| *b > 30.).map(|b| 60. / b);
        let beats_txt = beat.map(|b| format!(" · {:.0} beats", d.length / b)).unwrap_or_default();
        let len_txt = if cut { "No overlap".to_string() } else { format!("{:.1} s{beats_txt}", d.length) };
        let slider_el = div()
            .id("mix-len")
            .relative()
            .flex_1()
            .h(px(20.))
            .cursor_pointer()
            .when(cut, |x| x.opacity(0.35))
            .child(canvas(move |b, _, _| slider.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
            .child(div().absolute().left_0().right_0().top(px(8.)).h(px(4.)).rounded_full().bg(hsla(0., 0., 1., 0.12)))
            .child(div().absolute().left_0().top(px(8.)).h(px(4.)).w(gpui::relative(frac)).rounded_full().bg(accent_h()))
            .child(
                div()
                    .absolute()
                    .top(px(3.))
                    .left(gpui::relative(frac))
                    .ml(px(-7.))
                    .size(px(14.))
                    .rounded_full()
                    .bg(hsla(0., 0., 1., 1.))
                    .shadow_sm(),
            )
            .when(!cut, |x| {
                x.on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.mix_begin_length(f32::from(ev.position.x), cx);
                }))
            });
        let length_row = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(div().w(px(64.)).text_size(px(12.)).text_color(text2()).child("Length"))
            .child(slider_el)
            .child(div().w(px(132.)).text_size(px(12.)).child(SharedString::from(len_txt)));

        let bpm_txt = bpm.map(|b| format!("{:.0} BPM", b)).unwrap_or_else(|| "No tempo found".to_string());
        let beatmatch = div()
            .id("mix-beatmatch")
            .flex()
            .items_center()
            .gap(px(10.))
            .cursor_pointer()
            .child(div().text_size(px(12.)).text_color(text2()).child("Beatmatch"))
            .child(switch(d.beatmatch))
            .child(div().text_size(px(11.5)).text_color(text3()).child(SharedString::from(bpm_txt)))
            .on_click(cx.listener(|this, _, _, cx| this.mix_update(cx, |t| t.beatmatch = !t.beatmatch)));

        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(styles)
            .child(length_row)
            .child(beatmatch)
            .child(self.mix_curve_row("Fade out", true, &d.out_gain, cx))
            .child(self.mix_curve_row("Fade in", false, &d.in_gain, cx))
    }

    fn mix_footer(&self, saved: bool, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                soft_button("mix-reset", Some("refresh"), "Reset to AI")
                    .when(!saved, |d| d.opacity(0.5))
                    .on_click(cx.listener(|this, _, _, cx| this.mix_reset(cx))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(soft_button("mix-cancel", None, "Cancel").on_click(cx.listener(|this, _, _, cx| this.mix_close(cx))))
                    .child(soft_button("mix-preview", Some("play"), "Preview").on_click(cx.listener(|this, _, _, cx| this.mix_preview(cx))))
                    .child(pill_button("mix-save", "check", "Save", true).on_click(cx.listener(|this, _, _, cx| this.mix_save(cx)))),
            )
    }

    /// The Mix editor sheet, layered over the window like the other modals.
    pub(super) fn render_mix(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(m) = self.mix.as_ref() else { return div().into_any_element() };
        let (from, to, epoch, saved) = (m.from.clone(), m.to.clone(), m.epoch, m.saved);
        let d = m.draft.clone();
        let (probe_a, probe_b) = (m.strips[0].clone(), m.strips[1].clone());
        let slider = m.slider.clone();

        let bpm = self.mix_dna(&from).and_then(|x| x.bpm);
        let cov_a = self.mix_cover(&from, 26.);
        let cov_b = self.mix_cover(&to, 26.);
        let (title_a, title_b) = (self.mix_title(&from), self.mix_title(&to));
        let strip_a = Strip {
            which: 0,
            title: title_a.clone(),
            label: "Outgoing",
            at: d.out_at,
            len: d.length,
            gain: d.out_gain.clone(),
            probe: probe_a,
            wave: self.mix_wave(&from),
            dna: self.mix_dna(&from),
            failed: self.mix_failed(&from),
        };
        let strip_b = Strip {
            which: 1,
            title: title_b.clone(),
            label: "Incoming",
            at: d.in_at,
            len: d.length,
            gain: d.in_gain.clone(),
            probe: probe_b,
            wave: self.mix_wave(&to),
            dna: self.mix_dna(&to),
            failed: self.mix_failed(&to),
        };

        let header = self.mix_header(cov_a, cov_b, title_a, title_b, cx);
        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .px(px(18.))
            .pb(px(16.))
            .child(self.mix_strip(strip_a, cx))
            .child(self.mix_strip(strip_b, cx))
            .child(self.mix_controls(&d, bpm, slider, cx));
        let footer = div()
            .px(px(18.))
            .py(px(12.))
            .border_t_1()
            .border_color(separator())
            .child(self.mix_footer(saved, cx));
        let sheet = Self::sheet(SHEET_W).child(header).child(body).child(footer);

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| this.mix_drag_move(ev, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.mix_drag_end(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _, cx| this.mix_drag_end(cx)))
            .child(self.scrim("mix-scrim", cx, |p, _| p.mix = None))
            .child(self.centered(pop_in(sheet, ("mix-in", epoch), 240), "mix-sheet"))
            .into_any_element()
    }
}
