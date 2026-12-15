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
    /// Per line: (window y of top, height, column width the height was measured at).
    tops: Rc<RefCell<Vec<(f32, f32, f32)>>>,
    col_top: Rc<Cell<f32>>,
    col_w: Rc<Cell<f32>>,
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
            col_w: Rc::new(Cell::new(0.)),
            viewport: Rc::new(Cell::new(500.)),
            emph: Vec::new(),
            file: None,
            manual: None,
            settled: false,
        }
    }

    fn line_center(&self, i: usize) -> Option<f32> {
        let tops = self.tops.borrow();
        let (top, h, _) = *tops.get(i)?;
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

/// Seconds from `pos` until the active line changes or its word sweep starts.
pub(super) fn next_change(eng: &Engine, pos: f64) -> Option<f64> {
    let next_line = eng.lrc_lines.iter().map(|l| l.time_sec).filter(|t| *t > pos);
    let sweep = active_line(eng, pos)
        .and_then(|i| eng.lrc_lines[i].words.first())
        .map(|w| w.start - 0.3)
        .filter(|t| *t > pos);
    next_line.chain(sweep).min_by(f64::total_cmp).map(|t| t - pos)
}

/// True while the line being sung has a word-by-word fill that is still moving.
pub(super) fn karaoke_moving(eng: &Engine, pos: f64) -> bool {
    let Some(line) = active_line(eng, pos).and_then(|i| eng.lrc_lines.get(i)) else { return false };
    match (line.words.first(), line.words.last()) {
        (Some(first), Some(last)) => pos >= first.start - 0.3 && pos <= last.end + 0.5,
        _ => false,
    }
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

/// Width of the soft edge of the karaoke fill, in characters. A wide feather fades letters
/// in instead of switching them on one by one, which also hides small timing errors.
const FEATHER: f32 = 3.2;
/// How far (in characters) the fill runs ahead of the exact timing.
const LEAD: f32 = 0.6;

/// Character position of the "voice" inside the line at time `pos`: interpolated through each
/// word's timing, and across the gap between words, so the fill moves continuously.
fn sung_chars(line: &crate::lyrics::LrcLine, spans: &[(usize, usize)], pos: f64) -> f32 {
    let mut p = 0f32;
    for (i, (w, &(c0, c1))) in line.words.iter().zip(spans).enumerate() {
        if pos < w.start {
            // Inside the pause before this word: glide over the spaces / punctuation.
            let prev_end = if i > 0 { line.words[i - 1].end } else { w.start - 0.12 };
            let gap = (w.start - prev_end).max(0.001);
            let t = (((pos - prev_end) / gap.min(0.18)).clamp(0., 1.)) as f32;
            let from = if i > 0 { spans[i - 1].1 as f32 } else { c0 as f32 };
            return from + (c0 as f32 - from) * t;
        }
        if pos < w.end {
            let frac = ((pos - w.start) / (w.end - w.start).max(0.05)).clamp(0., 1.) as f32;
            return c0 as f32 + (c1 - c0) as f32 * frac;
        }
        p = c1 as f32;
    }
    p + FEATHER
}

/// Highlight runs for the line being sung: a smooth gradient several letters wide travels
/// along the text instead of a hard per-letter edge.
fn feathered_fill(
    s: &str,
    line: &crate::lyrics::LrcLine,
    ranges: &[std::ops::Range<usize>],
    pos: f64,
    sung: Hsla,
    waiting: Hsla,
) -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
    // Byte ranges -> char ranges.
    let byte_to_char: Vec<usize> = {
        let mut v = vec![0usize; s.len() + 1];
        let mut ci = 0;
        for (b, ch) in s.char_indices() {
            for k in b..b + ch.len_utf8() {
                v[k] = ci;
            }
            ci += 1;
        }
        v[s.len()] = ci;
        v
    };
    let spans: Vec<(usize, usize)> = ranges
        .iter()
        .map(|r| (byte_to_char[r.start.min(s.len())], byte_to_char[r.end.min(s.len())]))
        .collect();
    let adlib_at = |ci: usize| -> bool {
        line.words.iter().zip(&spans).any(|(w, &(a, b))| w.is_adlib && ci >= a && ci < b)
    };
    let p = sung_chars(line, &spans, pos) + LEAD;
    const LEVELS: f32 = 24.;
    let mut hl = Vec::new();
    let mut run: Option<(usize, usize, u32, bool)> = None;
    for (ci, (b, ch)) in s.char_indices().enumerate() {
        let x = ((p - ci as f32) / FEATHER + 0.5).clamp(0., 1.);
        let t = x * x * (3. - 2. * x);
        let q = (t * LEVELS).round() as u32;
        let it = adlib_at(ci);
        let (b0, b1) = (b, b + ch.len_utf8());
        match run.as_mut() {
            Some((_, e, rq, ri)) if *rq == q && *ri == it => *e = b1,
            _ => {
                if let Some((s0, e0, rq, ri)) = run.take() {
                    hl.push((s0..e0, fill_style(waiting, sung, rq as f32 / LEVELS, ri)));
                }
                run = Some((b0, b1, q, it));
            }
        }
    }
    if let Some((s0, e0, rq, ri)) = run {
        hl.push((s0..e0, fill_style(waiting, sung, rq as f32 / LEVELS, ri)));
    }
    hl
}

fn fill_style(waiting: Hsla, sung: Hsla, t: f32, italic: bool) -> HighlightStyle {
    HighlightStyle {
        color: Some(lerp_a(waiting, sung, t)),
        font_style: italic.then_some(FontStyle::Italic),
        ..Default::default()
    }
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

    /// Which lyric lines have a Genius annotation. Annotations are fetched once per song in
    /// the background; lines get a "?" button once they are known.
    fn refresh_genius_marks(&mut self) {
        if self.eng.lrc_lines.is_empty() {
            return;
        }
        let Some(file) = self.eng.lrc_file.as_deref() else { return };
        let Some(cur) = self.eng.current_track_entry() else { return };
        let key = format!("{}|{}", cur.artist, cur.title);
        let have = self.eng.meta_cache.get_genius(&key).is_some();
        let n = self.eng.lrc_lines.len();
        // Fast check BEFORE cloning GeniusSongAnnotations or TrackEntry!
        if self.genius_marks.as_ref().is_some_and(|m| m.0 == file && m.1 == have && m.2.len() == n) {
            return;
        }
        let file = file.to_string();
        let (title, artist) = (cur.title.clone(), cur.artist.clone());
        let marks = match self.eng.meta_cache.get_genius(&key) {
            Some(song) => self
                .eng
                .lrc_lines
                .iter()
                .map(|l| !l.text.trim().is_empty() && crate::genius::match_lyric_annotation(song, &l.text).is_some())
                .collect(),
            None => {
                if self.genius_requested.insert(key.clone()) {
                    let tx = self.eng.tx.clone();
                    std::thread::spawn(move || {
                        let res = crate::genius::fetch_song_annotations(&title, &artist);
                        let _ = tx.send(crate::WorkerMsg::GeniusLoaded(key, String::new(), res));
                    });
                }
                vec![false; n]
            }
        };
        self.genius_marks = Some((file, have, marks));
    }

    pub(super) fn render_lyrics_body(&mut self, full: bool, cx: &mut Context<Self>) -> AnyElement {
        let pos = self.eng.lyric_position();
        let nudge = self
            .eng
            .current_track_entry()
            .map(|e| e.lrc_offset_ms as f64 / 1000.)
            .unwrap_or(0.);
        if self.eng.lrc_lines.is_empty() {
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

        self.refresh_genius_marks();
        let marks = self.genius_marks.as_ref().map(|m| m.2.clone()).unwrap_or_default();
        let anim = if full { &self.full_lyr } else { &self.lyr };
        let lines = &self.eng.lrc_lines;
        let active = active_line(&self.eng, pos);
        let font_px = if full { 34. } else { 23. };
        let tops = anim.tops.clone();
        {
            let mut t = tops.borrow_mut();
            t.resize(lines.len(), (0., 0., 0.));
        }
        // Lines well outside the viewport are laid out as empty boxes of their measured height:
        // the panel redraws every frame while a line is being sung, and laying out every line of
        // the song each time was most of its cost.
        let measured = tops.borrow().clone();
        let (vp, ctop, cw) = (anim.viewport.get(), anim.col_top.get(), anim.col_w.get());
        let offscreen = |i: usize| -> Option<f32> {
            let (top, h, w) = *measured.get(i)?;
            let y = top - ctop - anim.offset;
            // Positions are relative to the column, and the offset is this frame's: a small margin will do.
            let far = y + h < -60. || y > vp + 60.;
            (h > 0. && w == cw && far && active != Some(i) && anim.emph.get(i).copied().unwrap_or(0.) == 0.).then_some(h)
        };
        let col_top = anim.col_top.clone();
        let col_w = anim.col_w.clone();
        let offset = anim.offset;
        let manual = anim.manual.is_some();

        let gap_px = if full { 10. } else { 6. };
        let mut col = div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(-offset))
            .flex()
            .flex_col()
            .gap(px(gap_px))
            .pb(px(400.))
            .child(
                canvas(
                    move |b, _, _| {
                        col_top.set(f32::from(b.origin.y));
                        col_w.set(f32::from(b.size.width));
                    },
                    |_, _, _, _| {},
                )
                .h(px(0.))
                .w_full(),
            );

        // Collapse contiguous offscreen runs into single spacer divs (instead of 80+ offscreen
        // divs + canvases per karaoke frame) while keeping exact vertical layout.
        let mut spacer_h = 0.0f32;
        let mut spacer_n = 0usize;
        let flush_spacer = |col: gpui::Div, spacer_h: &mut f32, spacer_n: &mut usize| -> gpui::Div {
            if *spacer_n == 0 {
                return col;
            }
            // Account for the flex gaps between the collapsed items (`n - 1` internal gaps).
            let total = *spacer_h + (*spacer_n - 1) as f32 * gap_px;
            *spacer_h = 0.0;
            *spacer_n = 0;
            col.child(div().flex_none().h(px(total)))
        };

        for (i, line) in lines.iter().enumerate() {
            if let Some(h) = offscreen(i) {
                spacer_h += h;
                spacer_n += 1;
                continue;
            }
            col = flush_spacer(col, &mut spacer_h, &mut spacer_n);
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
                let hl = feathered_fill(&s, line, &ranges, pos, sung, waiting);
                div()
                    .text_color(waiting)
                    .child(StyledText::new(SharedString::from(s)).with_highlights(hl))
                    .into_any_element()
            };
            let tops_i = tops.clone();
            let seek_t = (line.time_sec - nudge).max(0.);
            let annotated = marks.get(i).copied().unwrap_or(false);
            let group = SharedString::from(format!("lyrg{}{i}", if full { "f" } else { "p" }));
            let q_size = if full { 18. } else { 14. };
            let text_el = div()
                .flex()
                .items_start()
                .gap(px(10.))
                .child(div().flex_1().min_w_0().child(text_el))
                .when(annotated, |d| {
                    d.child(
                        div()
                            .id(("lyr-q", i))
                            .flex_none()
                            .mt(px(font_px * 0.22))
                            .size(px(q_size + 10.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(white(0.10))
                            .opacity(if active == Some(i) { 0.85 } else { 0. })
                            .group_hover(group.clone(), |s| s.opacity(1.))
                            .hover(|s| s.bg(white(0.22)))
                            .cursor_pointer()
                            .child(div().text_size(px(q_size * 0.8)).font_weight(gpui::FontWeight::BOLD).text_color(gold()).child("?"))
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.eng.open_genius_for_lyric(i);
                                cx.notify();
                            })),
                    )
                });
            col = col.child(
                div()
                    .id(("lyr", i))
                    .group(group)
                    .relative()
                    .px(px(if full { 18. } else { 14. }))
                    .py(px(if full { 8. } else { 6. }))
                    .rounded(px(12.))
                    .cursor_pointer()
                    .hover(|s| s.bg(white(0.06)))
                    .font_family(font_display())
                    .text_size(px(font_px))
                    .line_height(px(font_px * 1.22))
                    .font_weight(gpui::FontWeight::BOLD)
                    .child(
                        canvas(
                            move |b, _, _| {
                                if let Some(slot) = tops_i.borrow_mut().get_mut(i) {
                                    *slot = (f32::from(b.origin.y), f32::from(b.size.height), f32::from(b.size.width));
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
        col = flush_spacer(col, &mut spacer_h, &mut spacer_n);

        let viewport = anim.viewport.clone();
        div()
            .id(if full { "lyrics-full" } else { "lyrics-panel" })
            .relative()
            .size_full()
            .overflow_hidden()
            .on_scroll_wheel(cx.listener(move |this, ev: &ScrollWheelEvent, _, cx| {
                if full {
                    this.full_lyr.wheel(ev);
                    this.notify_root(cx);
                } else {
                    this.lyr.wheel(ev);
                    this.notify_pane(super::panes::PaneKind::Panel, cx);
                }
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
