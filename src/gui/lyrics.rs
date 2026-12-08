//! Apple Music–style synced lyrics: big bold lines, word-by-word fill, a smooth glide to
//! the current line, and click-a-line-to-seek.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    canvas, div, hsla, prelude::*, px, Animation, AnimationExt as _, AnyElement, Context,
    FontStyle, HighlightStyle, Hsla, ScrollDelta, ScrollWheelEvent, SharedString, StyledText,
};

use super::{bar::bounds_probe_h, queue, style::*, Panel, Player};
use crate::App as Engine;

/// Where the current line sits, as a fraction of the lyrics viewport height.
const ANCHOR: f32 = 0.34;

pub struct LyricsAnim {
    offset: f32,
    /// Per line: (window y of top, height), measured after layout.
    tops: Rc<RefCell<Vec<(f32, f32)>>>,
    col_top: Rc<Cell<f32>>,
    viewport: Rc<Cell<f32>>,
    emph: Vec<f32>,
    file: Option<String>,
    manual: Option<Instant>,
    settled: bool,
}

impl LyricsAnim {
    pub fn new() -> Self {
        Self {
            offset: 0.,
            tops: Rc::new(RefCell::new(Vec::new())),
            col_top: Rc::new(Cell::new(0.)),
            viewport: Rc::new(Cell::new(500.)),
            emph: Vec::new(),
            file: None,
            manual: None,
            settled: false,
        }
    }

    fn line_center(&self, i: usize) -> Option<f32> {
        let tops = self.tops.borrow();
        let (top, h) = *tops.get(i)?;
        if h <= 0. {
            return None;
        }
        Some(top - self.col_top.get() + h / 2.)
    }

    /// Advances fades and the glide. Returns true while anything is still moving.
    pub fn step(&mut self, dt: f32, eng: &Engine, pos: f64) -> bool {
        let n = eng.lrc_lines.len();
        if self.file != eng.lrc_file || self.emph.len() != n {
            self.file = eng.lrc_file.clone();
            self.emph = vec![0.; n];
            self.settled = false;
            self.manual = None;
        }
        let active = active_line(eng, pos);
        let mut moving = false;
        let k = ease_k(dt, 9.);
        for (i, e) in self.emph.iter_mut().enumerate() {
            let target = if Some(i) == active { 1. } else { 0. };
            *e += (target - *e) * k;
            if (target - *e).abs() > 0.004 {
                moving = true;
            } else {
                *e = target;
            }
        }
        if self.manual.is_some_and(|t| t.elapsed() > Duration::from_millis(3200)) {
            self.manual = None;
        }
        if self.manual.is_none() && n > 0 {
            let anchor = self.viewport.get() * ANCHOR;
            if let Some(c) = self.line_center(active.unwrap_or(0)) {
                let target = c - anchor;
                if !self.settled {
                    self.offset = target;
                    self.settled = true;
                } else {
                    let diff = target - self.offset;
                    if diff.abs() > 0.3 {
                        self.offset += diff * ease_k(dt, 6.);
                        moving = true;
                    } else {
                        self.offset = target;
                    }
                }
            } else {
                // Not measured yet: draw once more.
                moving = true;
            }
        }
        moving
    }

    fn wheel(&mut self, ev: &ScrollWheelEvent) {
        let dy = match ev.delta {
            ScrollDelta::Pixels(p) => f32::from(p.y),
            ScrollDelta::Lines(l) => l.y * 30.,
        };
        self.offset -= dy;
        self.manual = Some(Instant::now());
    }
}

fn active_line(eng: &Engine, pos: f64) -> Option<usize> {
    eng.lrc_lines.iter().rposition(|l| l.time_sec <= pos)
}

fn lerp_a(a: Hsla, b: Hsla, t: f32) -> Hsla {
    Hsla { a: a.a + (b.a - a.a) * t.clamp(0., 1.), ..b }
}

/// The line as it should read on screen: the original lyric text when there is one,
/// otherwise its words.
fn display_text(line: &crate::lyrics::LrcLine) -> String {
    if !line.text.trim().is_empty() {
        line.text.trim().to_string()
    } else {
        line.words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
    }
}

/// Byte ranges of each timed word inside the displayed line. Words are located in order in
/// the original text (case-insensitive); if any can't be found, the words are joined with
/// spaces instead and the ranges point into that.
fn word_ranges(line: &crate::lyrics::LrcLine) -> (String, Vec<std::ops::Range<usize>>) {
    let text = line.text.trim();
    let lower = text.to_lowercase();
    // Lower-casing must not shift byte offsets for the mapping to be valid
    if lower.len() == text.len() && !text.is_empty() {
        let mut cursor = 0usize;
        let mut out = Vec::with_capacity(line.words.len());
        for w in &line.words {
            let needle = w.text.trim().to_lowercase();
            if needle.is_empty() {
                out.push(cursor..cursor);
                continue;
            }
            match lower[cursor..].find(&needle) {
                // Only spaces / punctuation may sit between two timed words
                Some(off) if !lower[cursor..cursor + off].chars().any(char::is_alphanumeric) => {
                    let st = cursor + off;
                    out.push(st..st + needle.len());
                    cursor = st + needle.len();
                }
                _ => {
                    out.clear();
                    break;
                }
            }
        }
        if out.len() == line.words.len() {
            return (text.to_string(), out);
        }
    }
    let mut s = String::new();
    let mut out = Vec::with_capacity(line.words.len());
    for (wi, w) in line.words.iter().enumerate() {
        if wi > 0 {
            s.push(' ');
        }
        let st = s.len();
        s.push_str(&w.text);
        out.push(st..s.len());
    }
    (s, out)
}

fn white(a: f32) -> Hsla {
    hsla(0., 0., 1., a.clamp(0., 1.))
}

impl Player {
    /// Lyric text as it should be shown: explicit words starred out when Clean lyrics is on.
    pub(super) fn clean(&self, text: String) -> String {
        if self.eng.lib.censor {
            self.eng.censor.scrub_str(&text)
        } else {
            text
        }
    }

    pub(super) fn render_lyrics_body(&mut self, full: bool, cx: &mut Context<Self>) -> AnyElement {
        let pos = self.eng.lyric_position();
        let nudge = self
            .eng
            .current_track_entry()
            .map(|e| e.lrc_offset_ms as f64 / 1000.)
            .unwrap_or(0.);
        let anim = if full { &self.full_lyr } else { &self.lyr };
        let lines = &self.eng.lrc_lines;

        if lines.is_empty() {
            let (head, sub) = if self.eng.player.current_file.is_some() {
                ("Lyrics aren't available", "Synced lyrics are fetched automatically when they exist.")
            } else {
                ("Nothing playing", "Play a song to see its lyrics here.")
            };
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .px(px(24.))
                .child(icon("lyrics").size(px(34.)).text_color(white(0.3)))
                .child(div().text_size(px(15.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(white(0.75)).child(head))
                .child(div().text_size(px(12.5)).text_color(white(0.4)).text_center().child(sub))
                .into_any_element();
        }

        let active = active_line(&self.eng, pos);
        let font_px = if full { 34. } else { 23. };
        let tops = anim.tops.clone();
        {
            let mut t = tops.borrow_mut();
            t.resize(lines.len(), (0., 0.));
        }
        let col_top = anim.col_top.clone();
        let offset = anim.offset;
        let manual = anim.manual.is_some();

        let mut col = div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(-offset))
            .flex()
            .flex_col()
            .gap(px(if full { 10. } else { 6. }))
            .pb(px(400.))
            .child(canvas(move |b, _, _| col_top.set(f32::from(b.origin.y)), |_, _, _, _| {}).h(px(0.)).w_full());

        for (i, line) in lines.iter().enumerate() {
            let e = anim.emph.get(i).copied().unwrap_or(0.);
            // While scrolling by hand everything stays readable.
            // Lines fade a little more the further they are from the one being sung
            let dist = active.map(|a| (a as f32 - i as f32).abs().min(5.)).unwrap_or(0.);
            let base = if manual { 0.55_f32.max(0.3 + 0.7 * e) } else { (0.27 - dist * 0.025) + (0.73 + dist * 0.025) * e };
            let text_el: AnyElement = if line.words.is_empty() || active != Some(i) {
                let text = self.clean(display_text(line));
                let text = if text.trim().is_empty() { "♪".to_string() } else { text };
                div().text_color(white(base)).child(SharedString::from(text)).into_any_element()
            } else {
                let sung = white(0.30 + 0.70 * e);
                let waiting = white(0.30 + 0.22 * e);
                // Highlight the words where they sit in the original line, so contractions,
                // quotes and punctuation read exactly as written ("doesn't", not "doesn 't").
                let (s, ranges) = word_ranges(line);
                let s = self.clean(s);
                let mut hl: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
                let mut prev_end = 0usize;
                let mut prev_lit = true;
                for (w, r) in line.words.iter().zip(&ranges) {
                    let (start, end) = (r.start, r.end);
                    // Gap before this word (spaces, punctuation) follows the previous word
                    if start > prev_end {
                        hl.push((prev_end..start, HighlightStyle { color: Some(if prev_lit { sung } else { waiting }), ..Default::default() }));
                    }
                    let style = |c: Hsla| HighlightStyle {
                        color: Some(c),
                        font_style: w.is_adlib.then_some(FontStyle::Italic),
                        ..Default::default()
                    };
                    let wt = &s[start..end];
                    if pos >= w.end {
                        hl.push((start..end, style(sung)));
                    } else if pos < w.start {
                        hl.push((start..end, style(waiting)));
                    } else {
                        // Smooth sweep: fully lit, one or two part-lit letters, then waiting
                        let frac = ((pos - w.start) / (w.end - w.start).max(0.06)).clamp(0., 1.) as f32;
                        let sweep = wt.chars().count() as f32 * frac;
                        let mut run: Option<(usize, usize, u32)> = None;
                        for (k, (b, ch)) in wt.char_indices().enumerate() {
                            let t = (sweep - k as f32).clamp(0., 1.);
                            let q = (t * 16.).round() as u32;
                            let (b0, b1) = (start + b, start + b + ch.len_utf8());
                            match run.as_mut() {
                                Some((_, e, rq)) if *rq == q => *e = b1,
                                _ => {
                                    if let Some((s0, e0, rq)) = run.take() {
                                        hl.push((s0..e0, style(lerp_a(waiting, sung, rq as f32 / 16.))));
                                    }
                                    run = Some((b0, b1, q));
                                }
                            }
                        }
                        if let Some((s0, e0, rq)) = run {
                            hl.push((s0..e0, style(lerp_a(waiting, sung, rq as f32 / 16.))));
                        }
                    }
                    prev_end = end;
                    prev_lit = pos >= w.end;
                }
                if s.len() > prev_end {
                    hl.push((prev_end..s.len(), HighlightStyle { color: Some(if prev_lit { sung } else { waiting }), ..Default::default() }));
                }
                div()
                    .text_color(waiting)
                    .child(StyledText::new(SharedString::from(s)).with_highlights(hl))
                    .into_any_element()
            };
            let tops_i = tops.clone();
            let seek_t = (line.time_sec - nudge).max(0.);
            col = col.child(
                div()
                    .id(("lyr", i))
                    .relative()
                    .px(px(if full { 18. } else { 14. }))
                    .py(px(if full { 8. } else { 6. }))
                    .rounded(px(12.))
                    .cursor_pointer()
                    .hover(|s| s.bg(white(0.06)))
                    .font_family(FONT_DISPLAY)
                    .text_size(px(font_px))
                    .line_height(px(font_px * 1.22))
                    .font_weight(gpui::FontWeight::BOLD)
                    .child(
                        canvas(
                            move |b, _, _| {
                                if let Some(slot) = tops_i.borrow_mut().get_mut(i) {
                                    *slot = (f32::from(b.origin.y), f32::from(b.size.height));
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .child(text_el)
                    .on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.eng.open_genius_for_lyric(i);
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.seek_to(seek_t);
                        this.lyr.manual = None;
                        this.full_lyr.manual = None;
                        cx.notify();
                    })),
            );
        }

        let viewport = anim.viewport.clone();
        div()
            .id(if full { "lyrics-full" } else { "lyrics-panel" })
            .relative()
            .size_full()
            .overflow_hidden()
            .on_scroll_wheel(cx.listener(move |this, ev: &ScrollWheelEvent, _, cx| {
                if full {
                    this.full_lyr.wheel(ev);
                } else {
                    this.lyr.wheel(ev);
                }
                cx.notify();
            }))
            .child(bounds_probe_h(viewport))
            .child(col)
            .into_any_element()
    }

    /// Right-hand panel (Lyrics or Playing Next) that slides in from the edge.
    pub(super) fn render_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tint: Option<Hsla> = match self.eng.cover_accent {
            Some(ratatui::style::Color::Rgb(r, g, b)) => {
                let c: Hsla = gpui::rgb(((r as u32) << 16) | ((g as u32) << 8) | b as u32).into();
                Some(hsla(c.h, (c.s * 0.8).min(0.65), c.l.clamp(0.16, 0.30), 1.))
            }
            _ => None,
        };
        let panel_bg = match (self.panel(), tint) {
            (Panel::Lyrics, Some(t)) => gpui::linear_gradient(
                180.,
                gpui::linear_color_stop(t, 0.),
                gpui::linear_color_stop(Hsla::from(panel()), 1.),
            ),
            _ => Hsla::from(panel()).into(),
        };
        let title = match self.panel() {
            Panel::Queue => "Playing Next",
            _ => "Lyrics",
        };
        let body: AnyElement = match self.panel() {
            Panel::Queue => queue::render_queue(self, cx).into_any_element(),
            _ => self.render_lyrics_body(false, cx),
        };
        let expand = self.eng.player.current_file.is_some() && self.panel() == Panel::Lyrics;
        let has_lyrics = expand && !self.eng.lrc_lines.is_empty();
        let pending = self.eng.player.current_file.as_deref().is_some_and(|f| self.eng.aligner.is_pending(f));
        let p = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(372.))
            .h_full()
            .bg(panel_bg)
            .border_l_1()
            .border_color(separator())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(46.))
                    .px(px(18.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().text_size(px(15.)).font_weight(gpui::FontWeight::BOLD).child(title))
                            .when(pending, |d| d.child(div().text_size(px(11.)).text_color(accent_h()).child("syncing…"))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .when(has_lyrics, |d| {
                                d.child(
                                    icon_button("lyrics-explain", "help", 14., white(0.7)).on_click(cx.listener(|this, _, _, cx| {
                                        let pos = this.eng.lyric_position();
                                        if let Some(idx) = this.eng.lrc_lines.iter().rposition(|l| l.time_sec <= pos) {
                                            this.eng.open_genius_for_lyric(idx);
                                        }
                                        cx.notify();
                                    })),
                                )
                            })
                            .when(expand, |d| {
                                d.child(
                                    icon_button("lyrics-expand", "expand", 14., white(0.7))
                                        .on_click(cx.listener(|this, _, _, cx| this.open_full_player(true, cx))),
                                )
                            }),
                    ),
            )
            .when(self.panel() == Panel::Queue, |d| d.child(queue::queue_header(self, cx)))
            .child(div().flex_1().min_h_0().child(body));

        p.with_animation(
            ("panel-in", self.panel_epoch),
            Animation::new(Duration::from_millis(300)).with_easing(gpui::ease_out_quint()),
            |el, d| el.opacity(d).ml(px((1. - d) * 28.)),
        )
    }
}
