//! Cinema "Edit" look: a lyric edit in the style of the good TikTok edits. The song's own
//! cover is the footage (blurred plate + slow Ken Burns on the softened art, graded with its
//! accent colour), lyrics pop in word by word in one clean typeface with a single serif
//! italic accent word, and the beat drives short zoom punches instead of camera shake.
//!
//! Text is laid out once per line at a fixed size; only opacity, a vertical nudge and a
//! soft bloom behind the sung word animate, so nothing re-wraps or jitters.

use std::time::Instant;

use gpui::{
    div, hsla, img, point, prelude::*, px, relative, AnyElement, BoxShadow, Context, FontStyle, FontWeight, Hsla, ObjectFit,
    SharedString, Window,
};

use super::{style::*, Player};
use crate::ButtonAction;

pub const EDIT_FONT: &str = "Poppins";
pub const EDIT_SERIF: &str = "DM Serif Display";

/// Per-frame motion state for the Edit look.
pub struct EditFx {
    last: Instant,
    paused_t: f32,
    letter_rise: bool,
    bass_avg: f32,
    punch: f32,
    last_punch: Instant,
    line: Option<usize>,
    flash: f32,
    frame: u64,
    pub grain: Option<std::path::PathBuf>,
    /// Cached precomputed backing vocal schedule for `(lrc_file, line_count, aligned_count)`.
    backing_cache: Option<(Option<String>, usize, usize, Vec<(usize, Phrase)>)>,
    /// Cached active lead line measurements `(lrc_file, line_idx, words, accent_idx, widths_em)`.
    lead_cache: Option<(Option<String>, usize, Vec<TimedWord>, Option<usize>, Vec<f32>)>,
}

impl EditFx {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            last: now,
            paused_t: 0.,
            letter_rise: true,
            bass_avg: 0.,
            punch: 0.,
            last_punch: now,
            line: None,
            flash: 0.,
            frame: 0,
            grain: None,
            backing_cache: None,
            lead_cache: None,
        }
    }
}

const STOP: &[&str] = &[
    "the", "and", "that", "this", "with", "your", "you're", "it's", "i'm", "just", "they", "them", "what", "when", "then", "from",
    "like", "have", "been", "were", "where", "there", "their", "gonna", "wanna", "into", "ain't", "don't", "can't", "yeah",
];

// Use playback time so seeking straight into a break never shows the intro.
fn intro_opacity(pos: f64, first: f64) -> f32 {
    if first < 0.8 {
        return 0.;
    }
    ((first - pos - 0.06) / 0.42).clamp(0., 1.) as f32 * 0.9
}

#[test]
fn title_only_precedes_the_first_lyric() {
    assert_eq!(intro_opacity(0., 0.3), 0.);
    assert_eq!(intro_opacity(0., 4.), 0.9);
    assert!((0.1..0.8).contains(&intro_opacity(3.75, 4.)));
    assert_eq!(intro_opacity(3.96, 4.), 0.);
    assert_eq!(intro_opacity(38., 4.), 0.);
}

/// Words of a line with timings; lines without word timings get an even spread.
fn timed_words(lines: &[crate::lyrics::LrcLine], i: usize) -> Vec<(String, f64, f64, bool)> {
    let l = &lines[i];
    let next = lines.get(i + 1).map(|n| n.time_sec);
    if !l.words.is_empty() {
        return l.words.iter().map(|w| (w.text.clone(), w.start, w.end, w.is_adlib)).collect();
    }
    let parts: Vec<&str> = l.text.split_whitespace().collect();
    let span = (next.unwrap_or(l.time_sec + 3.5) - l.time_sec).clamp(0.6, 6.) * 0.82;
    let step = span / parts.len().max(1) as f64;
    parts
        .iter()
        .enumerate()
        .map(|(k, p)| (p.to_string(), l.time_sec + k as f64 * step, l.time_sec + (k + 1) as f64 * step, false))
        .collect()
}

type TimedWord = (String, f64, f64, bool);

fn backing_line(line: &crate::lyrics::LrcLine) -> bool {
    let text = line.text.trim();
    (text.starts_with('(') && text.trim_end_matches([',', '.', '!', '?']).ends_with(')'))
        || (!line.words.is_empty() && line.words.iter().all(|w| w.is_adlib))
}

// Main phrases replace one another. Backing vocals can start early or continue
// across that cut, including parenthesized lines with the same timestamp.
#[cfg_attr(not(test), allow(dead_code))]
fn vocals(lines: &[crate::lyrics::LrcLine], pos: f64) -> (Option<usize>, Vec<TimedWord>) {
    let main = lines.iter().rposition(|l| l.time_sec <= pos + 0.04 && !backing_line(l));
    let mut words = main.map(|i| timed_words(lines, i)).unwrap_or_default();
    words.retain(|w| !w.3);
    if !words.iter().any(|w| pos < w.2 + 1.6) {
        words.clear();
    }
    let active = main.filter(|_| !words.is_empty());
    (active, words)
}

#[derive(Debug, Clone)]
struct Phrase {
    line: usize,
    range: std::ops::Range<usize>,
    start: f64,
    finish: f64,
    lane: usize,
}

/// Precomputes all backing-vocal phrases and their overlap-group lane counts once per track,
/// avoiding O(song) scans and sorts on every frame of Cinema mode.
fn build_backing_schedule(lines: &[crate::lyrics::LrcLine]) -> Vec<(usize, Phrase)> {
    let mut phrases = Vec::new();
    for (line, l) in lines.iter().enumerate() {
        let all = backing_line(l);
        if all && l.words.is_empty() {
            let words = timed_words(lines, line);
            if let Some(last) = words.last() {
                phrases.push(Phrase {
                    line,
                    range: 0..words.len(),
                    start: l.time_sec - 0.12,
                    finish: last.2 + 0.55,
                    lane: 0,
                });
            }
        }
        let mut i = 0;
        while i < l.words.len() {
            let first = &l.words[i];
            if !all && !first.is_adlib {
                i += 1;
                continue;
            }
            let begin = i;
            let mut end = first.end.max(first.start + 0.15);
            i += 1;
            while i < l.words.len()
                && (all || l.words[i].is_adlib)
                && l.words[i].start <= end + 0.45
                && !l.words[i].text.starts_with('(')
            {
                end = end.max(l.words[i].end).max(l.words[i].start + 0.15);
                i += 1;
            }
            phrases.push(Phrase {
                line,
                range: begin..i,
                start: first.start - 0.12,
                finish: end + 0.55,
                lane: 0,
            });
        }
    }
    phrases.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut out: Vec<(usize, Phrase)> = Vec::with_capacity(phrases.len());
    let mut ends: Vec<f64> = Vec::new();
    let mut group_start = 0usize;
    for phrase in &mut phrases {
        if ends.iter().all(|&end| end <= phrase.start) {
            let lanes = ends.len();
            for item in &mut out[group_start..] {
                item.0 = lanes;
            }
            group_start = out.len();
            ends.clear();
        }
        phrase.lane = ends.iter().position(|&end| end <= phrase.start).unwrap_or(ends.len());
        if phrase.lane == ends.len() {
            ends.push(phrase.finish);
        } else {
            ends[phrase.lane] = phrase.finish;
        }
        out.push((0, phrase.clone()));
    }
    let lanes = ends.len();
    for item in &mut out[group_start..] {
        item.0 = lanes;
    }
    out
}

fn active_backing_from_schedule(schedule: &[(usize, Phrase)], pos: f64) -> (usize, Vec<Phrase>) {
    let mut lanes = 0usize;
    let mut visible = Vec::new();
    for (group_lanes, p) in schedule {
        if p.start > pos {
            break;
        }
        if pos < p.finish {
            lanes = lanes.max(*group_lanes);
            visible.push(p.clone());
        }
    }
    (lanes, visible)
}

// Schedule whole phrases, including their fades. Allocate from the start of
// the overlap group so seeking and expiring neighbours never move a phrase.
#[cfg_attr(not(test), allow(dead_code))]
fn backing_phrases(lines: &[crate::lyrics::LrcLine], pos: f64) -> (usize, Vec<Phrase>) {
    let schedule = build_backing_schedule(lines);
    active_backing_from_schedule(&schedule, pos)
}

fn fit_lead(widths: &[f32], preferred: f32, width: f32, height: f32) -> f32 {
    let mut size = preferred.min(width / widths.iter().copied().fold(1., f32::max));
    for _ in 0..24 {
        let mut rows = 1;
        let mut used = 0.;
        for &em in widths {
            if used > 0. && used + em * size > width {
                rows += 1;
                used = 0.;
            }
            used += (em + 0.24) * size;
        }
        if size * (rows as f32 * 1.52 + 0.42) <= height {
            break;
        }
        size *= 0.9;
    }
    size
}

#[test]
fn short_windows_and_long_words_fit_the_lead_band() {
    assert!(fit_lead(&[4.; 12], 80., 500., 160.) < 40.);
    assert!(fit_lead(&[20.], 80., 500., 160.) <= 25.);
    assert_eq!(fit_lead(&[2., 3.], 80., 800., 400.), 80.);
}

#[test]
fn multiword_backing_phrase_keeps_its_layout_during_reveal() {
    let line = crate::lyrics::LrcLine {
        time_sec: 1., text: "(oh yeah)".into(), aligned: false, audio_matched: false,
        words: vec![],
    };
    let lines = [line];
    for pos in [0.89, 1.5, 3.5] {
        let (count, phrases) = backing_phrases(&lines, pos);
        assert_eq!(count, 1);
        assert_eq!(phrases[0].range, 0..2);
    }
    assert_eq!(smooth(0.), 0.);
    assert_eq!(smooth(0.5), 0.5);
    assert_eq!(smooth(1.), 1.);
}

// Reserve the shaped word's width throughout the reveal. Only the entering
// letters need separate elements. Keep combining marks with their bases.
fn rising_word(window: &Window, text: SharedString, font: gpui::Font, size: f32,
               color: gpui::Hsla, progress: f64) -> gpui::Div {
    use unicode_segmentation::UnicodeSegmentation;
    let mut layer = div().relative();
    if progress >= 1. {
        return layer.child(text);
    }
    layer = layer.child(div().opacity(0.).child(text.clone()));
    if progress <= 0. { return layer; }
    let run = gpui::TextRun { len: text.len(), font, color, background_color: None,
        underline: None, strikethrough: None };
    let line = window.text_system().shape_line(text.clone(), px(size), &[run], None);
    let count = text.graphemes(true).count();
    for (i, (byte, letter)) in text.grapheme_indices(true).enumerate() {
        let delay = 0.42 * i as f64 / count.saturating_sub(1).max(1) as f64;
        let t = smooth((progress - delay) / 0.58);
        if t > 0. {
            layer = layer.child(div().absolute().left(line.x_for_index(byte))
                .top(px(size * 0.29 * (1. - t))).opacity(t)
                .child(SharedString::from(letter.to_owned())));
        }
    }
    layer
}

fn smooth(t: f64) -> f32 {
    let t = t.clamp(0., 1.) as f32;
    t * t * (3. - 2. * t)
}

#[test]
fn backing_vocals_survive_a_main_line_cut() {
    use crate::lyrics::{LrcLine, LrcWord};
    let line = |text: &str, start| LrcLine {
        time_sec: start, text: text.into(), aligned: false, audio_matched: false,
        words: vec![LrcWord { text: text.into(), start, end: start + 1., is_adlib: false }],
    };
    let mut first = line("one", 0.);
    first.words.push(LrcWord { text: "(hey)".into(), start: 0.95, end: 1.35, is_adlib: true });
    let lines = [first, line("two", 1.), line("(yeah)", 1.)];
    let (main, words) = vocals(&lines, 1.2);
    assert_eq!(main, Some(1));
    assert_eq!(words.len(), 1);
    let (lanes, phrases) = backing_phrases(&lines, 1.2);
    assert_eq!(lanes, 2);
    assert_eq!(phrases.len(), 2);
    assert_ne!(phrases[0].lane, phrases[1].lane);
    let (later_lanes, later) = backing_phrases(&lines, 2.1);
    assert_eq!(later_lanes, lanes);
    assert_eq!(later[0].lane, phrases[1].lane);
    assert!(backing_phrases(&lines, 5.).1.is_empty());
    assert!(vocals(&lines, 5.).1.is_empty());
}

/// Stable choice of one word per line to set in serif italic.
fn accent_word(words: &[(String, f64, f64, bool)], text: &str) -> Option<usize> {
    let main: Vec<usize> = (0..words.len()).filter(|&k| !words[k].3).collect();
    if main.len() < 3 {
        return None;
    }
    let h = text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    if h % 5 == 0 {
        return None; // some lines stay all-sans so the accent keeps its punch
    }
    main.iter()
        .copied()
        .filter(|&k| {
            let w = clean_word(&words[k].0);
            w.chars().count() >= 4 && !STOP.contains(&w.as_str())
        })
        .max_by_key(|&k| (clean_word(&words[k].0).chars().count(), (h >> (k % 32)) & 7))
}

fn clean_word(w: &str) -> String {
    w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_lowercase()
}

fn ease_out_back(t: f32) -> f32 {
    let c1 = 1.5;
    let c3 = c1 + 1.;
    1. + c3 * (t - 1.).powi(3) + c1 * (t - 1.).powi(2)
}

fn lighten(c: Hsla, k: f32) -> Hsla {
    hsla(c.h, (c.s * 0.9).min(0.85), c.l + (0.97 - c.l) * k, 1.)
}

/// A tileable film-grain sprite (white / black specks in alpha), made once.
fn ensure_grain(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    let p = dir.join(".thumbs").join("edit-grain-v3.png");
    if p.is_file() {
        return Some(p);
    }
    let n = 384u32;
    let mut im = image::RgbaImage::new(n, n);
    let mut s: u32 = 0x2545_f491;
    for px in im.pixels_mut() {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        let v = (s & 0xff) as f32 / 255.;
        let a = ((v - 0.5).abs() * 2.).powf(2.2) * 70.;
        let c = if v > 0.5 { 255 } else { 0 };
        *px = image::Rgba([c, c, c, a as u8]);
    }
    std::fs::create_dir_all(p.parent()?).ok()?;
    im.save(&p).ok()?;
    Some(p)
}

impl Player {
    pub(super) fn render_cinema_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let now = Instant::now();
        let dt = now.duration_since(self.edit.last).as_secs_f32().min(0.1);
        self.edit.last = now;
        self.edit.frame += 1;
        let still = reduced_motion();
        let letters = self.edit.letter_rise && !still;
        let vp = window.viewport_size();
        let (vw, vh) = (f32::from(vp.width), f32::from(vp.height));
        let scale = (vw / 1600.).min(vh / 1000.).clamp(0.55, 1.6);

        // ---- beat punch (zoom, never translation) --------------------------------
        let bass = self.eng.viz.bass.clamp(0., 1.);
        let rise = bass - self.edit.bass_avg;
        self.edit.bass_avg += (bass - self.edit.bass_avg) * ease_k(dt, 3.5);
        if !still && self.is_playing() && rise > 0.14 && bass > 0.38 && self.edit.last_punch.elapsed().as_secs_f32() > 0.3 {
            self.edit.punch = 1.;
            self.edit.last_punch = now;
        }
        self.edit.punch *= (-dt * 11.).exp();
        self.edit.flash *= (-dt * 16.).exp();

        // ---- which line --------------------------------------------------------------
        let pos = self.eng.lyric_position();
        let aligned_n = self.eng.lrc_lines.iter().filter(|l| l.aligned).count();
        let lrc_key = (self.eng.lrc_file.clone(), self.eng.lrc_lines.len(), aligned_n);
        if !self.edit.backing_cache.as_ref().is_some_and(|c| c.0 == lrc_key.0 && c.1 == lrc_key.1 && c.2 == lrc_key.2) {
            let sched = build_backing_schedule(&self.eng.lrc_lines);
            self.edit.backing_cache = Some((lrc_key.0.clone(), lrc_key.1, lrc_key.2, sched));
            self.edit.lead_cache = None;
        }
        let (lanes, phrases) = self
            .edit
            .backing_cache
            .as_ref()
            .map(|c| active_backing_from_schedule(&c.3, pos))
            .unwrap_or((0, Vec::new()));
        let lines = &self.eng.lrc_lines;
        let intro = lines.first().map_or(0., |l| intro_opacity(pos, l.time_sec));
        let main_idx = lines.iter().rposition(|l| l.time_sec <= pos + 0.04 && !backing_line(l));
        let accent = accent_h();
        let tint = lighten(accent, 0.45);
        // Reuse cached word timings + shaped em-widths when the active line hasn't changed.
        let (cur, words, acc, widths) = if let Some(idx) = main_idx {
            let cache_hit = self
                .edit
                .lead_cache
                .as_ref()
                .is_some_and(|c| c.0 == lrc_key.0 && c.1 == idx);
            if !cache_hit {
                let mut w = timed_words(lines, idx);
                w.retain(|x| !x.3);
                let a = accent_word(&w, lines[idx].text.as_str());
                let widths: Vec<f32> = w
                    .iter()
                    .enumerate()
                    .map(|(i, wd)| {
                        let serif = a == Some(i);
                        let mut font = gpui::font(if serif { EDIT_SERIF } else { EDIT_FONT });
                        if serif {
                            font.style = FontStyle::Italic;
                        } else {
                            font.weight = FontWeight::EXTRA_BOLD;
                        }
                        let word = SharedString::from(wd.0.to_lowercase());
                        let run = gpui::TextRun {
                            len: word.len(),
                            font,
                            color: tint,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let width = window.text_system().shape_line(word, px(64.), &[run], None).width;
                        f32::from(width) / 64. * if serif { 1.14 } else { 1. }
                    })
                    .collect();
                self.edit.lead_cache = Some((lrc_key.0.clone(), idx, w, a, widths));
            }
            let c = self.edit.lead_cache.as_ref().unwrap();
            if c.2.iter().any(|w| pos < w.2 + 1.6) {
                (Some(idx), c.2.clone(), c.3, c.4.clone())
            } else {
                (None, Vec::new(), None, Vec::new())
            }
        } else {
            (None, Vec::new(), None, Vec::new())
        };
        let height = (vh - 64.).max(1.);
        if cur != self.edit.line {
            if cur.is_some() {
                // Line change: brief zoom kick, and a soft flash on hard-hitting lines.
                if !still {
                    self.edit.punch = self.edit.punch.max(0.55);
                    if bass > 0.55 {
                        self.edit.flash = 1.;
                    }
                }
            }
            self.edit.line = cur;
        }

        let file = self.eng.player.current_file.clone().unwrap_or_default();

        // ---- background: the cover is the footage --------------------------------
        let cover = self.thumbs.cinema(&self.eng, &file);
        let soft = self.thumbs.backdrop(&self.eng, &file);
        if self.edit.grain.is_none() {
            self.edit.grain = ensure_grain(&self.eng.dir);
        }
        // Freeze time cleanly when paused so Cinema sleeps at 0 Hz instead of spinning VSync.
        let t = if self.is_playing() {
            let now_t = self.elapsed();
            self.edit.paused_t = now_t;
            now_t
        } else {
            self.edit.paused_t
        };
        let kb = if still { 0.0 } else { (t * 0.035).sin() * 0.5 + 0.5 };
        let zoom = 1.08 + 0.07 * kb + 0.035 * self.edit.punch;
        let drift = if still { (0., 0.) } else { ((t * 0.021).sin() * 0.018, (t * 0.017).cos() * 0.012) };
        let plate = |src: std::path::PathBuf, z: f32, op: f32| {
            let gx = vw * (z - 1.) / 2.;
            let gy = vh * (z - 1.) / 2.;
            let (dx, dy) = (drift.0 * vw, drift.1 * vh);
            div()
                .absolute()
                .left(px(-gx + dx))
                .right(px(-gx - dx))
                .top(px(-gy + dy))
                .bottom(px(-gy - dy))
                .child(img(src).size_full().object_fit(ObjectFit::Cover).opacity(op))
        };
        let mut bg = div().absolute().top_0().left_0().size_full().bg(gpui::rgb(0x050506)).overflow_hidden();
        if let Some(s) = soft {
            bg = bg.child(plate(s, zoom + 0.06, 1.));
        }
        if let Some(c) = cover {
            // Contain uses the actual Cinema bounds below the player bar.
            bg = bg.child(div().absolute().top_0().left_0().size_full()
                .child(img(c).size_full().object_fit(ObjectFit::Contain).opacity(0.82)));
        }
        bg = bg
            // grade: darken for legibility, then pull the whole frame toward the cover colour
            .child(div().absolute().top_0().left_0().size_full().bg(gpui::linear_gradient(
                180.,
                gpui::linear_color_stop(hsla(0., 0., 0., 0.30), 0.),
                gpui::linear_color_stop(hsla(0., 0., 0., 0.58), 1.),
            )))
            .child(div().absolute().top_0().left_0().size_full().bg(gpui::linear_gradient(
                135.,
                gpui::linear_color_stop(accent.opacity(0.22), 0.),
                gpui::linear_color_stop(accent.opacity(0.), 0.7),
            )))
            .child(super::cinema::vignette(0., true));
        if let Some(g) = self.edit.grain.clone() {
            let j = if still { 0. } else { ((self.edit.frame.wrapping_mul(2654435761) >> 7) % 97) as f32 };
            let k = if still { 0. } else { ((self.edit.frame.wrapping_mul(40503) >> 5) % 89) as f32 };
            bg = bg.child(
                div()
                    .absolute()
                    .left(px(-j))
                    .top(px(-k))
                    .w(px(vw + 120.))
                    .h(px(vh + 120.))
                    .opacity(0.3)
                    .child(img(g).size_full().object_fit(ObjectFit::Cover)),
            );
        }

        // ---- text -------------------------------------------------------------------
        let text_layer = || -> gpui::Div {
            let chars: usize = words.iter().filter(|w| !w.3).map(|w| w.0.chars().count() + 1).sum();
            let base = match chars {
                0..=14 => 148.,
                15..=26 => 116.,
                27..=42 => 88.,
                _ => 68.,
            } * scale;
            // Quantize to whole pixels so the glyph atlas doesn't cache fractional giant sizes.
            let base = fit_lead(&widths, base, vw * 0.81, height * 0.55).round().max(18.);
            let mut row = div()
                .flex()
                .flex_wrap()
                .justify_center()
                .items_baseline()
                .max_w(relative(0.84))
                .gap_x(px(base * 0.24))
                .gap_y(px(base * 0.14));
            for (k, (w, start, end, _)) in words.iter().enumerate() {
                let shown = ((pos - (start - 0.06)) / 0.16).clamp(0., 1.) as f32;
                let pop = if still { shown } else { ease_out_back(shown) };
                let dy = if still { 0. } else { (1. - pop) * base * 0.22 };
                // Let finished words recede as the vocal moves on, without changing layout.
                let focus = (1. - ((pos - end - 0.08) / 0.36) as f32).clamp(0., 1.);
                let glow = focus * shown;
                let is_acc = acc == Some(k);
                let word = w.to_lowercase();
                let (family, style, weight, size, color) = if is_acc {
                    (EDIT_SERIF, FontStyle::Italic, FontWeight::NORMAL, (base * 1.14).round(), tint)
                } else {
                    (EDIT_FONT, FontStyle::Normal, FontWeight::EXTRA_BOLD, base, hsla(0., 0., 1., 1.))
                };
                let progress = (pos - start + 0.09) / 0.27;
                if is_acc && letters && progress < 1. {
                    let mut font = gpui::font(family);
                    font.weight = weight;
                    font.style = style;
                    row = row.child(div().relative().flex_shrink_0().font_family(family)
                        .font_weight(weight).when(is_acc, |d| d.italic())
                        .text_size(px(size)).line_height(px(size * 1.18))
                        .whitespace_nowrap().text_color(color)
                        .child(rising_word(window, word.into(), font, size, color, progress)));
                    continue;
                }
                let glyphs = |c: Hsla| {
                    div()
                        .font_family(family)
                        .font_weight(weight)
                        .when(style == FontStyle::Italic, |d| d.italic())
                        .text_size(px(size))
                        .line_height(px(size * 1.18))
                        .whitespace_nowrap()
                        .text_color(c)
                        .child(SharedString::from(word.clone()))
                };
                let bloom_c = if is_acc { accent } else { tint };
                let cell = div()
                        .flex_shrink_0()
                        .relative()
                        .top(px(dy))
                        .opacity(shown * (0.72 + 0.28 * focus))
                        // soft bloom behind the word being sung
                        .child(
                            div()
                                .absolute()
                                .top(px(size * 0.25))
                                .bottom(px(size * 0.2))
                                .left(px(size * 0.1))
                                .right(px(size * 0.1))
                                .rounded(px(size))
                                .opacity(glow * 0.9)
                                .shadow(vec![BoxShadow {
                                    color: bloom_c.opacity(if is_acc { 0.5 } else { 0.28 }),
                                    offset: point(px(0.), px(0.)),
                                    blur_radius: px(size * 0.75),
                                    spread_radius: px(size * 0.05),
                                }]),
                        )
                        // A short colour trail resolves into the sharp glyph on the beat.
                        .when(!still && shown > 0. && shown < 1., |d| {
                            let lag = 1. - shown;
                            d.child(div().absolute().top(px(size * 0.14 * lag))
                                .left(px(-size * 0.045 * lag)).opacity(0.65 * lag)
                                .child(glyphs(tint)))
                        })
                        // one soft drop shadow, then the word
                        .child(div().absolute().top(px(size * 0.03)).left(px(0.)).child(glyphs(hsla(0., 0., 0., 0.42))))
                        .child(div().relative().child(glyphs(color)));
                row = row.child(cell);
            }
            div().flex().justify_center().w_full().child(row)
        };

        let mut stage = div().absolute().top_0().left_0().size_full().flex().items_center().justify_center();
        // dark halo so text reads on any cover
        stage = stage.child(
            div()
                .absolute()
                .left(relative(0.2))
                .right(relative(0.2))
                .top(relative(0.38))
                .bottom(relative(0.38))
                .rounded(px(400.))
                .shadow(vec![BoxShadow {
                    color: hsla(0., 0., 0., 0.42),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(220. * scale),
                    spread_radius: px(40. * scale),
                }]),
        );
        if !words.is_empty() {
            stage = stage.child(div().absolute().left_0().w_full()
                .top(relative(0.08)).h(relative(0.55)).overflow_hidden()
                .flex().items_center().child(text_layer()));
        } else if let Some(e) = self.eng.current_track_entry().filter(|_| intro > 0. && phrases.is_empty()) {
            stage = stage.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6. * scale))
                    .opacity(intro)
                    .child(div().font_family(EDIT_SERIF).italic().text_size(px(30. * scale)).text_color(tint).child(SharedString::from(e.artist.to_lowercase())))
                    .child(div().font_family(EDIT_FONT).font_weight(FontWeight::EXTRA_BOLD).text_size(px(64. * scale)).text_color(hsla(0., 0., 1., 1.)).child(SharedString::from(e.title.to_lowercase()))),
            );
        }

        // A separate band keeps backing vocals clear of wrapped lead lyrics.
        // Measure the entire phrase once per layout, even its silent words.
        for phrase in phrases {
            let timed = timed_words(lines, phrase.line);
            let mut font = gpui::font(EDIT_SERIF);
            font.style = FontStyle::Italic;
            let parts: Vec<_> = timed[phrase.range].iter().map(|(text, start, _, _)| {
                let text = SharedString::from(text.to_lowercase());
                let run = gpui::TextRun { len: text.len(), font: font.clone(), color: tint,
                    background_color: None, underline: None, strikethrough: None };
                let width = window.text_system().shape_line(text.clone(), px(64.), &[run], None).width;
                (text, *start, f32::from(width) / 64.)
            }).collect();
            let ems = parts.iter().map(|p| p.2 + 0.32).sum::<f32>();
            let band = 0.30 / lanes.max(1) as f32;
            let size = (58. * scale).min(height * band * 0.59).min(vw * 0.82 / ems).round().max(14.);
            let fade = smooth((phrase.finish - pos) / 0.28);
            let mut row = div().absolute().left_0().w_full().overflow_hidden()
                .top(relative(0.65 + band * phrase.lane as f32)).h(relative(band))
                .flex().justify_center().items_center().gap_x(px(size * 0.32));
            for (text, start, _) in parts {
                let progress = (pos - start + 0.12) / 0.30;
                let enter = if letters { 1. } else { smooth(progress) };
                let lift = if still { 0. } else { (1. - enter) * size * 0.18 };
                row = row.child(div().relative().flex_shrink_0().top(px(lift))
                    .opacity(enter * fade).font_family(EDIT_SERIF).italic()
                    .font_weight(FontWeight::NORMAL).text_size(px(size)).line_height(px(size * 1.25))
                    .whitespace_nowrap().text_color(tint)
                    .when_else(letters, |d| d.child(rising_word(window, text.clone(), font.clone(), size, tint, progress)),
                        |d| d.child(text.clone())));
            }
            stage = stage.child(row);
        }

        let flash = (!still && self.edit.flash > 0.02).then(|| div().absolute().top_0().left_0().size_full().bg(hsla(0., 0., 1., self.edit.flash * 0.16)));

        // ---- chrome: shows on hover (always with the HUD on) -------------------------
        let hud = self.eng.cinema.show_hud;
        let title = self.eng.current_track_entry().map(|e| format!("{} — {}", e.title, e.artist)).unwrap_or_default();
        // When the app bar slides down over Cinema, this row slides down below it so Exit stays reachable.
        let below_bar = super::cinema::BAR_H * self.cine_bar_reveal();
        let chrome = div()
            .id("edit-chrome")
            .absolute()
            .top(px(below_bar))
            .left_0()
            .right_0()
            .h(px(56.))
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(14.))
            .bg(gpui::linear_gradient(180., gpui::linear_color_stop(hsla(0., 0., 0., 0.55), 0.), gpui::linear_color_stop(hsla(0., 0., 0., 0.), 1.)))
            .opacity(if hud { 1. } else { 0. })
            .hover(|s| s.opacity(1.))
            .child(soft_button("edit-exit", Some("chevron-left"), "Exit").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::Home, cx))))
            .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(hsla(0., 0., 1., 0.7)).child(SharedString::from(title)))
            .when(!still, |d| d.child(soft_button("letter-rise", None,
                if letters { "Letter rise · On" } else { "Letter rise · Off" })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.edit.letter_rise = !this.edit.letter_rise;
                    cx.notify();
                }))))
            .child(icon_button("edit-hud", "eye", 14., hsla(0., 0., 1., 0.7)).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleCinemaHud, cx))));

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(gpui::rgb(0x000000))
            .child(bg)
            .child(stage)
            .children(flash)
            .child(chrome)
            .into_any_element()
    }
}
