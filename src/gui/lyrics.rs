//! Apple Music–style synced lyrics: big bold lines, word-by-word fill, a smooth glide to
//! the current line, and click-a-line-to-seek.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::Focusable as _;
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
    /// Where a hand scroll is heading; `offset` eases towards it while `manual`.
    scroll_target: f32,
    /// Per line: (column-relative top, height, column width the height was measured at).
    tops: Rc<RefCell<Vec<(f32, f32, f32)>>>,
    col_top: Rc<Cell<f32>>,
    col_w: Rc<Cell<f32>>,
    viewport: Rc<Cell<f32>>,
    emph: Vec<f32>,
    file: Option<String>,
    /// Set while the user scrolls by hand. Cleared by the Sync button, a line click or a new song.
    manual: bool,
    settled: bool,
    /// When the lyrics started coming in; their letters fade in from here (see `reveal_since`).
    reveal_at: Option<Instant>,
    /// The panel / full-player epoch the lyrics were last drawn for. A new one means they were just opened.
    drawn_epoch: Option<usize>,
}

impl LyricsAnim {
    pub fn new() -> Self {
        Self {
            offset: 0.,
            scroll_target: 0.,
            tops: Rc::new(RefCell::new(Vec::new())),
            col_top: Rc::new(Cell::new(0.)),
            col_w: Rc::new(Cell::new(0.)),
            viewport: Rc::new(Cell::new(500.)),
            emph: Vec::new(),
            file: None,
            manual: false,
            settled: false,
            reveal_at: None,
            drawn_epoch: None,
        }
    }

    fn line_center(&self, i: usize) -> Option<f32> {
        let tops = self.tops.borrow();
        let (top, h, _) = *tops.get(i)?;
        if h <= 0. {
            return None;
        }
        Some(top + h / 2.)
    }

    /// Restarts the letters coming in. Nothing comes in under Reduced Motion.
    fn start_reveal(&mut self) {
        self.reveal_at = (!reduced_motion()).then(Instant::now);
    }

    /// Seconds since the lyrics started coming in, while that is still going on.
    fn reveal_since(&self) -> Option<f32> {
        let t = self.reveal_at?.elapsed().as_secs_f32();
        (t < REVEAL_SECS && !reduced_motion()).then_some(t)
    }

    /// Advances fades and the glide. Returns true while anything is still moving.
    pub fn step(&mut self, dt: f32, eng: &Engine, pos: f64) -> bool {
        let n = eng.lrc_lines.len();
        if self.file != eng.lrc_file || self.emph.len() != n {
            self.file = eng.lrc_file.clone();
            self.emph = vec![0.; n];
            self.tops.borrow_mut().clear();
            self.settled = false;
            self.manual = false;
            if n > 0 {
                self.start_reveal();
            }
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
        if self.manual {
            let diff = self.scroll_target - self.offset;
            if diff.abs() > 0.3 {
                self.offset += diff * ease_k(dt, 14.);
                moving = true;
            } else {
                self.offset = self.scroll_target;
            }
        } else if n > 0 {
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
        // Letters are still coming in.
        moving |= self.reveal_since().is_some();
        moving
    }

    /// Range a hand scroll may reach: the first line may come down to the anchor and the last
    /// line may rise up to it. `None` until the lines have been measured.
    fn scroll_bounds(&self) -> Option<(f32, f32)> {
        let tops = self.tops.borrow();
        let &(first, _, _) = tops.first()?;
        let &(last, last_h, _) = tops.last()?;
        if last_h <= 0. {
            return None;
        }
        let anchor = self.viewport.get() * ANCHOR;
        let lo = first - anchor;
        Some((lo, (last + last_h - anchor).max(lo)))
    }

    fn wheel(&mut self, ev: &ScrollWheelEvent) {
        let dy = match ev.delta {
            ScrollDelta::Pixels(p) => f32::from(p.y),
            ScrollDelta::Lines(l) => l.y * 30.,
        };
        if dy == 0. {
            return;
        }
        if !self.manual {
            self.scroll_target = self.offset;
        }
        self.scroll_target -= dy;
        if let Some((lo, hi)) = self.scroll_bounds() {
            self.scroll_target = self.scroll_target.clamp(lo, hi);
        }
        self.manual = true;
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
    // Passed lines' adlibs change when they stop ringing and when they have faded out.
    let ring = eng
        .lrc_lines
        .iter()
        .filter(|l| l.time_sec <= pos)
        .flat_map(|l| l.words.iter())
        .filter(|w| w.is_adlib)
        .flat_map(|w| [w.end + ADLIB_HOLD, w.end + ADLIB_HOLD + ADLIB_FADE])
        .filter(|t| *t > pos);
    next_line.chain(sweep).chain(ring).min_by(f64::total_cmp).map(|t| t - pos)
}

/// True while the line being sung has a word-by-word fill that is still moving, or a passed
/// line's adlib is still ringing out.
pub(super) fn karaoke_moving(eng: &Engine, pos: f64) -> bool {
    if eng.lrc_lines.iter().any(|l| adlib_ringing(l, pos)) {
        return true;
    }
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
const FEATHER: f32 = 6.5;
/// How far (in characters) the fill runs ahead of the exact timing.
const LEAD: f32 = 1.2;
/// The soft light behind the letters being sung: opacity at its brightest, and its size and
/// blur relative to the font size.
const GLOW_ALPHA: f32 = 0.28;
const GLOW_W: f32 = 2.2;
const GLOW_BLUR: f32 = 0.75;
/// Steps of colour that highlight runs are built from.
const LEVELS: f32 = 64.;
/// Adlibs keep ringing for `ADLIB_HOLD` seconds after they end, then fade out over `ADLIB_FADE`.
const ADLIB_HOLD: f64 = 1.0;
const ADLIB_FADE: f64 = 0.5;
/// Opacity of a passed line's adlib letters that are sung / not yet sung (the line being sung is 1.0 / 0.52).
const ADLIB_SUNG: f32 = 0.95;
const ADLIB_WAITING: f32 = 0.42;
/// Lyrics coming in: each letter starts 12 ms after the one before it and takes `LETTER_FADE` to
/// fade in. Nothing is still moving after `REVEAL_SECS`.
const REVEAL_SECS: f32 = 0.7;
const LETTER_FADE: f32 = 0.25;
const LETTER_STAGGER: f32 = 0.012;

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
    // Past the last word the fill finishes its feather over a moment, so it never jumps.
    let end = line.words.last().map_or(0., |w| w.end);
    let done = ((pos - end) / 0.35).clamp(0., 1.) as f32;
    p + FEATHER * done
}

/// How strong the glow behind the voice is at `pos`: it swells in as the first word starts and
/// fades once the last one ends, so it never pops.
fn glow_strength(line: &crate::lyrics::LrcLine, pos: f64) -> f32 {
    let (Some(first), Some(last)) = (line.words.first(), line.words.last()) else { return 0. };
    let rise = ((pos - (first.start - 0.25)) / 0.25).clamp(0., 1.) as f32;
    let fall = 1. - ((pos - last.end) / 0.45).clamp(0., 1.) as f32;
    let x = rise.min(fall);
    x * x * (3. - 2. * x)
}

/// A soft blurred light painted behind the letters around char position `at` of a laid-out line.
fn paint_glow(layout: &gpui::TextLayout, s: &str, at: f32, font_px: f32, strength: f32, window: &mut gpui::Window) {
    let bytes: Vec<usize> = s.char_indices().map(|(b, _)| b).chain([s.len()]).collect();
    let n = bytes.len() - 1;
    if n == 0 || strength <= 0.01 {
        return;
    }
    let at = at.clamp(0., n as f32);
    let ci = (at.floor() as usize).min(n);
    let Some(a) = layout.position_for_index(bytes[ci]) else { return };
    // Slide between this letter and the next while they sit on the same wrapped row.
    let x = match layout.position_for_index(bytes[(ci + 1).min(n)]) {
        Some(b) if b.y == a.y => a.x + (b.x - a.x) * (at - ci as f32),
        _ => a.x,
    };
    let lh = f32::from(layout.line_height());
    let (w, h) = (font_px * GLOW_W, lh * 0.6);
    let bounds = gpui::Bounds::new(gpui::point(x - px(w / 2.), a.y + px((lh - h) / 2.)), gpui::size(px(w), px(h)));
    window.paint_shadows(
        bounds,
        gpui::Corners::all(px(h / 2.)),
        &[gpui::BoxShadow {
            color: white(GLOW_ALPHA * strength),
            offset: gpui::point(px(0.), px(0.)),
            blur_radius: px(font_px * GLOW_BLUR),
            spread_radius: px(0.),
        }],
    );
}

/// Rounds a 0..1 level to one of the steps highlight runs are built from, so letters that look
/// the same share a run.
fn quant(x: f32) -> f32 {
    (x.clamp(0., 1.) * LEVELS).round() / LEVELS
}

/// Weight (0..1) of the feathered fill at char index `ci`, when its edge sits at `p`.
fn feather(p: f32, ci: usize) -> f32 {
    let x = ((p - ci as f32) / FEATHER + 0.5).clamp(0., 1.);
    x * x * (3. - 2. * x)
}

/// Char index span of each byte range in `ranges` (which are offsets into `s`).
fn char_spans(s: &str, ranges: &[std::ops::Range<usize>]) -> Vec<(usize, usize)> {
    let mut byte_to_char = vec![0usize; s.len() + 1];
    let mut ci = 0;
    for (b, ch) in s.char_indices() {
        for k in b..b + ch.len_utf8() {
            byte_to_char[k] = ci;
        }
        ci += 1;
    }
    byte_to_char[s.len()] = ci;
    ranges
        .iter()
        .map(|r| (byte_to_char[r.start.min(s.len())], byte_to_char[r.end.min(s.len())]))
        .collect()
}

/// The timed word that char `ci` belongs to, if it is part of one.
fn word_at<'a>(
    line: &'a crate::lyrics::LrcLine,
    spans: &[(usize, usize)],
    ci: usize,
) -> Option<&'a crate::lyrics::LrcWord> {
    line.words.iter().zip(spans).find(|&(_, &(a, b))| ci >= a && ci < b).map(|(w, _)| w)
}

/// Highlight runs over `s`, one per stretch of chars that share a style. `style` gives the style
/// of char `ci`; `None` leaves that char in the line's own colour.
fn char_runs(
    s: &str,
    mut style: impl FnMut(usize) -> Option<HighlightStyle>,
) -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
    let mut hl: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
    let mut open = false;
    for (ci, (b, ch)) in s.char_indices().enumerate() {
        let Some(st) = style(ci) else {
            open = false;
            continue;
        };
        let end = b + ch.len_utf8();
        match hl.last_mut() {
            Some((r, last)) if open && *last == st => r.end = end,
            _ => hl.push((b..end, st)),
        }
        open = true;
    }
    hl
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
    since: Option<f32>,
) -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
    let spans = char_spans(s, ranges);
    let p = sung_chars(line, &spans, pos) + LEAD;
    char_runs(s, |ci| {
        let italic = word_at(line, &spans, ci).is_some_and(|w| w.is_adlib);
        Some(fill_style(waiting, sung, feather(p, ci), italic, reveal_alpha(since, ci)))
    })
}

/// Highlight runs for a passed line whose adlibs are still ringing: its words keep the `dim`
/// colour, while each adlib fills by its own timing and fades out once it has rung on.
fn adlib_ring(
    s: &str,
    line: &crate::lyrics::LrcLine,
    ranges: &[std::ops::Range<usize>],
    pos: f64,
    dim: Hsla,
    since: Option<f32>,
) -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
    let spans = char_spans(s, ranges);
    let p = sung_chars(line, &spans, pos) + LEAD;
    char_runs(s, |ci| {
        let rv = reveal_alpha(since, ci);
        Some(match word_at(line, &spans, ci) {
            // As the adlib fades, its colours settle back onto `dim`, so the hand-over to the
            // plain line when it ends is seamless.
            Some(w) if w.is_adlib => {
                let f = adlib_fade(w, pos);
                fill_style(
                    lerp_a(dim, white(ADLIB_WAITING), f),
                    lerp_a(dim, white(ADLIB_SUNG), f),
                    feather(p, ci),
                    false,
                    rv,
                )
            }
            _ => fill_style(dim, dim, 0., false, rv),
        })
    })
}

/// The colour `t` of the way from `waiting` to `sung`, at `alpha` of its own opacity.
fn fill_style(waiting: Hsla, sung: Hsla, t: f32, italic: bool, alpha: f32) -> HighlightStyle {
    let c = lerp_a(waiting, sung, quant(t));
    HighlightStyle {
        color: Some(Hsla { a: c.a * quant(alpha), ..c }),
        font_style: italic.then_some(FontStyle::Italic),
        ..Default::default()
    }
}

/// How audible a passed line's adlib still is at `pos`: full while it rings on, then fading to
/// nothing over `ADLIB_FADE`.
fn adlib_fade(w: &crate::lyrics::LrcWord, pos: f64) -> f32 {
    let x = ((pos - (w.end + ADLIB_HOLD)) / ADLIB_FADE).clamp(0., 1.) as f32;
    1. - x * x * (3. - 2. * x)
}

/// True while a line that has started still has an adlib audible.
fn adlib_ringing(line: &crate::lyrics::LrcLine, pos: f64) -> bool {
    line.time_sec <= pos && line.words.iter().any(|w| w.is_adlib && adlib_fade(w, pos) > 0.)
}

/// Opacity of the letter at char index `ci` while the lyrics come in: each letter fades in a
/// little after the one before it.
fn reveal_alpha(since: Option<f32>, ci: usize) -> f32 {
    let Some(t) = since else { return 1. };
    let delay = (ci as f32 * LETTER_STAGGER).min(REVEAL_SECS - LETTER_FADE);
    let x = ((t - delay) / LETTER_FADE).clamp(0., 1.);
    x * x * (3. - 2. * x)
}

/// How far the lyrics still sit below their place while they come in, in px.
fn reveal_lift(since: Option<f32>) -> f32 {
    since.map_or(0., |t| 8. * (1. - t / REVEAL_SECS).powi(2))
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

    /// Starts an LRCLIB search for the box's text (Enter or the Search button).
    pub(super) fn start_lyric_search(&mut self, query: &str, cx: &mut Context<Self>) {
        let q = query.trim();
        if q.is_empty() {
            self.eng.set_notice("Type an artist and song name to search lyrics");
        } else {
            self.eng.search_lyrics_manual(q.to_string());
        }
        cx.notify();
    }

    /// Leaves the lyric search (Close, Escape) and drops its results.
    pub(super) fn close_lyric_search(&mut self, cx: &mut Context<Self>) {
        self.lyrics_search_open = false;
        self.eng.clear_lyric_search();
        cx.notify();
    }

    /// The lyric search: a box that searches LRCLIB, its matches (a click imports one into the
    /// song) and the .lrc file import. Shown while the song has no lyrics, or when it was opened
    /// over them.
    fn render_lyric_search(&mut self, file: String, full: bool, cx: &mut Context<Self>) -> AnyElement {
        // The box is prefilled once per song. A search left over from another song no longer applies.
        if self.lyrics_q_file.as_deref() != Some(file.as_str()) {
            if self.lyrics_q_file.replace(file.clone()).is_some() {
                self.eng.clear_lyric_search();
            }
            let q = self
                .eng
                .current_track_entry()
                .map(|e| format!("{} {}", e.artist, e.title).trim().to_string())
                .unwrap_or_default();
            self.lyrics_q.update(cx, |i, cx| i.set_text(q, cx));
        }
        let has_lyrics = !self.eng.lrc_lines.is_empty();
        let pad = if full { 28. } else { 18. };
        let results = &self.eng.lyric_results;
        let busy = self.eng.lyric_search_busy;
        let error = self.eng.lyric_search_error.clone();

        let header = if has_lyrics {
            div()
                .flex()
                .items_center()
                .justify_between()
                .flex_none()
                .child(div().text_size(px(15.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(white(0.75)).child("Search lyrics"))
                .child(
                    soft_button("lyrics-search-close", None, "Close")
                        .on_click(cx.listener(|this, _, _, cx| this.close_lyric_search(cx))),
                )
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .flex_none()
                .child(icon("lyrics").size(px(30.)).text_color(white(0.3)))
                .child(div().text_size(px(15.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(white(0.75)).child("Lyrics aren't available"))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(white(0.4))
                        .text_center()
                        .child("Search for synced lyrics below, or import an .lrc file."),
                )
                .into_any_element()
        };

        // The full player draws the same box, and one entity can't be drawn twice: the panel
        // beneath the full player shows a plain field instead.
        let box_text: AnyElement = if !full && self.full_player {
            div().text_color(text3()).child("Search in the full player").into_any_element()
        } else {
            self.lyrics_q.clone().into_any_element()
        };
        let field = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .h(px(36.))
            .px(px(12.))
            .rounded(px(8.))
            .bg(hsla(0., 0., 1., 0.07))
            .border_1()
            .border_color(separator())
            .cursor_text()
            // The whole box takes the click, not just the line of text in it.
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, window, cx| {
                if !window.default_prevented() {
                    window.focus(&this.lyrics_q.focus_handle(cx));
                    window.prevent_default();
                }
            }))
            .child(div().flex_1().min_w_0().text_size(px(14.)).child(box_text));
        let input_row = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .flex_none()
            .child(field)
            .child(pill_button("lyrics-search-go", "search", "Search", true).on_click(cx.listener(|this, _, _, cx| {
                let q = this.lyrics_q.read(cx).text();
                this.start_lyric_search(&q, cx);
            })));

        let body: AnyElement = if busy {
            div().flex_none().text_size(px(12.5)).text_color(text2()).child("Searching…").into_any_element()
        } else if let Some(err) = error {
            div().flex_none().text_size(px(12.5)).text_color(text2()).child(SharedString::from(err)).into_any_element()
        } else if results.is_empty() {
            div()
                .flex_none()
                .text_size(px(12.))
                .text_color(text3())
                .child("Search LRCLIB for synced lyrics, then click a match to use it.")
                .into_any_element()
        } else {
            let mut list = div().id("lyrics-results").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap(px(2.));
            // Only synced matches are listed; `i` stays the index `import_lyric_candidate` takes.
            for (i, c) in results.iter().enumerate().filter(|(_, c)| c.synced) {
                let file = file.clone();
                // Album and length on one line; the lyrics' first lines in a dimmer third.
                let mut meta = c.album.trim().to_string();
                if c.duration > 0. {
                    if !meta.is_empty() {
                        meta.push_str(" · ");
                    }
                    meta.push_str(&fmt_time(c.duration));
                }
                list = list.child(
                    div()
                        .id(("lyr-cand", i))
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .px(px(10.))
                        .py(px(8.))
                        .rounded(px(8.))
                        .cursor_pointer()
                        .hover(|s| s.bg(hover()))
                        .child(
                            div()
                                .flex()
                                .min_w_0()
                                .text_size(px(13.5))
                                .child(
                                    div()
                                        .flex_shrink()
                                        .min_w_0()
                                        .truncate()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(white(0.92))
                                        .child(SharedString::from(c.title.clone())),
                                )
                                .child(
                                    div()
                                        .flex_shrink()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(text2())
                                        .child(SharedString::from(format!("  —  {}", c.artist))),
                                ),
                        )
                        .when(!meta.is_empty(), |d| {
                            d.child(div().truncate().text_size(px(12.)).text_color(text2()).child(SharedString::from(meta)))
                        })
                        .when(!c.preview.is_empty(), |d| {
                            d.child(div().truncate().text_size(px(11.5)).text_color(text3()).child(SharedString::from(c.preview.clone())))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.eng.import_lyric_candidate(&file, i);
                            this.lyrics_search_open = false;
                            cx.notify();
                        })),
                );
            }
            list.into_any_element()
        };

        let song = file.clone();
        let mut footer = div().flex().items_center().gap(px(8.)).flex_none();
        if !has_lyrics {
            footer = footer.child(soft_button("lyrics-wider", Some("search"), "Search more lyrics").on_click(cx.listener(
                move |this, _, _, cx| {
                    this.eng.manual_lyrics(&song, false);
                    cx.notify();
                },
            )));
        }
        footer = footer.child(soft_button("lyrics-import", Some("plus"), "Import .lrc file…").on_click(cx.listener(
            move |this, _, _, cx| {
                this.eng.manual_lyrics(&file, true);
                cx.notify();
            },
        )));

        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(10.))
            .px(px(pad))
            .pt(px(if has_lyrics { 14. } else { 22. }))
            .pb(px(16.))
            .child(header)
            .child(input_row)
            .child(body)
            .child(footer)
            .into_any_element()
    }

    pub(super) fn render_lyrics_body(&mut self, full: bool, cx: &mut Context<Self>) -> AnyElement {
        // The search stands in for the lyric lines when the song has none, and when it was opened over them.
        let searching = self.lyrics_search_open || self.eng.lrc_lines.is_empty();
        if let Some(file) = self.eng.player.current_file.clone().filter(|_| searching) {
            return self.render_lyric_search(file, full, cx);
        }
        if self.eng.lrc_lines.is_empty() {
            // Nothing is playing.
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .px(px(24.))
                .child(icon("lyrics").size(px(34.)).text_color(white(0.3)))
                .child(div().text_size(px(15.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(white(0.75)).child("Nothing playing"))
                .child(div().text_size(px(12.5)).text_color(white(0.4)).text_center().child("Play a song to see its lyrics here."))
                .into_any_element();
        }
        let pos = self.eng.lyric_position();
        let nudge = self
            .eng
            .current_track_entry()
            .map(|e| e.lrc_offset_ms as f64 / 1000.)
            .unwrap_or(0.);

        self.refresh_genius_marks();
        let marks = self.genius_marks.as_ref().map(|m| m.2.clone()).unwrap_or_default();
        // A panel or full player that has just been opened lets its letters come in again.
        let epoch = if full { self.full_epoch } else { self.panel_epoch };
        let anim_mut = if full { &mut self.full_lyr } else { &mut self.lyr };
        if anim_mut.drawn_epoch != Some(epoch) {
            anim_mut.drawn_epoch = Some(epoch);
            anim_mut.start_reveal();
        }
        let anim = if full { &self.full_lyr } else { &self.lyr };
        let since = anim.reveal_since();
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
        let (vp, cw) = (anim.viewport.get(), anim.col_w.get());
        let offscreen = |i: usize| -> Option<f32> {
            let (top, h, w) = *measured.get(i)?;
            let y = top - anim.offset;
            // Positions are relative to the column, and the offset is this frame's: a small margin will do.
            let far = y + h < -60. || y > vp + 60.;
            (h > 0. && w == cw && far && active != Some(i) && anim.emph.get(i).copied().unwrap_or(0.) == 0.).then_some(h)
        };
        let col_top = anim.col_top.clone();
        let col_w = anim.col_w.clone();
        let offset = anim.offset;
        let manual = anim.manual;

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
            let text_el: AnyElement = if active == Some(i) && !line.words.is_empty() {
                let sung = white(0.30 + 0.70 * e);
                let waiting = white(0.30 + 0.22 * e);
                // Highlight the words where they sit in the original line, so contractions,
                // quotes and punctuation read exactly as written ("doesn't", not "doesn 't").
                let (s, ranges) = word_ranges(line);
                let s = self.clean(s);
                let hl = feathered_fill(&s, line, &ranges, pos, sung, waiting, since);
                // A soft light follows the voice behind the letters, so the fill reads as a glow
                // passing over several letters rather than one letter switching on.
                let glow_at = sung_chars(line, &char_spans(&s, &ranges), pos) + LEAD - 1.0;
                let strength = glow_strength(line, pos) * e * reveal_alpha(since, glow_at.max(0.) as usize);
                let text = StyledText::new(SharedString::from(s.clone())).with_highlights(hl);
                let layout = text.layout().clone();
                div()
                    .relative()
                    .text_color(waiting)
                    .child(
                        canvas(|_, _, _| {}, move |_, _, window, _| paint_glow(&layout, &s, glow_at, font_px, strength, window))
                            .absolute()
                            .size_full(),
                    )
                    .child(text)
                    .into_any_element()
            } else if adlib_ringing(line, pos) && word_ranges(line).0 == display_text(line) {
                // Passed, but an adlib is still audible: it keeps filling and fades out. (Lines whose
                // words can't be placed in their text stay plain, so the text never changes.)
                let (s, ranges) = word_ranges(line);
                let s = self.clean(s);
                let hl = adlib_ring(&s, line, &ranges, pos, white(base), since);
                div()
                    .text_color(white(base))
                    .child(StyledText::new(SharedString::from(s)).with_highlights(hl))
                    .into_any_element()
            } else {
                let text = self.clean(display_text(line));
                let text = if text.trim().is_empty() { "♪".to_string() } else { text };
                // While the lyrics come in, each letter fades in on its own delay.
                let hl = since.map(|_| {
                    char_runs(&text, |ci| Some(fill_style(white(base), white(base), 0., false, reveal_alpha(since, ci))))
                });
                let el = div().text_color(white(base));
                match hl {
                    Some(hl) => el.child(StyledText::new(SharedString::from(text)).with_highlights(hl)).into_any_element(),
                    None => el.child(SharedString::from(text)).into_any_element(),
                }
            };
            let tops_i = tops.clone();
            let origin = anim.col_top.clone();
            let seek_t = (line.time_sec - nudge).max(0.);
            let annotated = marks.get(i).copied().unwrap_or(false);
            let group = SharedString::from(format!("lyrg{}{i}", if full { "f" } else { "p" }));
            let q_size = if full { 18. } else { 14. };
            let lift = reveal_lift(since);
            let text_el = div()
                .flex()
                .items_start()
                .gap(px(10.))
                .child(div().flex_1().min_w_0().relative().top(px(lift)).child(text_el))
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
                                    // Virtualized rows retain their measurements while the column scrolls.
                                    *slot = (f32::from(b.origin.y) - origin.get(), f32::from(b.size.height), f32::from(b.size.width));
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
                        this.lyr.manual = false;
                        this.full_lyr.manual = false;
                        cx.notify();
                    })),
            );
        }
        col = flush_spacer(col, &mut spacer_h, &mut spacer_n);

        let viewport = anim.viewport.clone();
        let sync_id = if full { "lyrics-sync-full" } else { "lyrics-sync-panel" };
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
            // Hand-scrolling is shown with a Sync pill that hands the view back to the song.
            .when(manual, |d| {
                d.child(
                    div()
                        .absolute()
                        .bottom(px(24.))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(
                            pill_button(sync_id, "refresh", "Sync", true)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    if full {
                                        this.full_lyr.manual = false;
                                        this.notify_root(cx);
                                    } else {
                                        this.lyr.manual = false;
                                        this.notify_pane(super::panes::PaneKind::Panel, cx);
                                    }
                                }))
                                .with_animation(
                                    sync_id,
                                    Animation::new(Duration::from_millis(anim_ms(180))).with_easing(gpui::ease_out_quint()),
                                    |el, d| el.opacity(d),
                                ),
                        ),
                )
            })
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
            .w(px(self.panel_w()))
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
                                // Wrong song matched (e.g. two songs with the same title): search and pick other lyrics.
                                d.child(
                                    icon_button("lyrics-wrong", "search", 14., white(0.7)).on_click(cx.listener(|this, _, window, cx| {
                                        this.lyrics_search_open = true;
                                        window.focus(&this.lyrics_q.focus_handle(cx));
                                        this.notify_pane(super::panes::PaneKind::Panel, cx);
                                        this.notify_root(cx);
                                    })),
                                )
                            })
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

