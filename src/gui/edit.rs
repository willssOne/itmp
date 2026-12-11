//! Cinema "Edit" look: a lyric edit in the style of the good TikTok edits. The song's own
//! cover is the footage (blurred plate + slow Ken Burns on the sharp art, graded with its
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
    bass_avg: f32,
    punch: f32,
    last_punch: Instant,
    line: Option<usize>,
    line_at: Instant,
    prev_line: Option<usize>,
    flash: f32,
    frame: u64,
    pub grain: Option<std::path::PathBuf>,
}

impl EditFx {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            last: now,
            bass_avg: 0.,
            punch: 0.,
            last_punch: now,
            line: None,
            line_at: now,
            prev_line: None,
            flash: 0.,
            frame: 0,
            grain: None,
        }
    }
}

const STOP: &[&str] = &[
    "the", "and", "that", "this", "with", "your", "you're", "it's", "i'm", "just", "they", "them", "what", "when", "then", "from",
    "like", "have", "been", "were", "where", "there", "their", "gonna", "wanna", "into", "ain't", "don't", "can't", "yeah",
];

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

fn line_end(lines: &[crate::lyrics::LrcLine], i: usize) -> f64 {
    let words = timed_words(lines, i);
    let sung = words.last().map(|w| w.2).unwrap_or(lines[i].time_sec + 2.);
    let next = lines.get(i + 1).map(|n| n.time_sec).unwrap_or(f64::MAX);
    (sung + 1.6).min(next)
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
    let p = dir.join(".thumbs").join("edit-grain-v2.png");
    if p.is_file() {
        return Some(p);
    }
    let n = 1280u32;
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
        let lines = &self.eng.lrc_lines;
        let cur = lines.iter().rposition(|l| l.time_sec <= pos + 0.04).filter(|&i| pos < line_end(lines, i));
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
            self.edit.prev_line = self.edit.line;
            self.edit.line = cur;
            self.edit.line_at = now;
        }
        let since_line = self.edit.line_at.elapsed().as_secs_f32();

        let accent = accent_h();
        let tint = lighten(accent, 0.45);
        let file = self.eng.player.current_file.clone().unwrap_or_default();

        // ---- background: the cover is the footage --------------------------------
        let cover = self.eng.cover_path_for(&file);
        let soft = self.thumbs.backdrop(&self.eng, &file);
        if self.edit.grain.is_none() {
            self.edit.grain = ensure_grain(&self.eng.dir);
        }
        let t = self.elapsed();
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
            bg = bg.child(plate(c, zoom, 0.72));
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
        let text_layer = |this: &Self, li: usize, exiting: f32| -> gpui::Div {
            let lines = &this.eng.lrc_lines;
            let words = timed_words(lines, li);
            let text = &lines[li].text;
            let chars: usize = words.iter().filter(|w| !w.3).map(|w| w.0.chars().count() + 1).sum();
            let base = match chars {
                0..=14 => 148.,
                15..=26 => 116.,
                27..=42 => 88.,
                _ => 68.,
            } * scale;
            let acc = accent_word(&words, text);
            let mut row = div()
                .flex()
                .flex_wrap()
                .justify_center()
                .items_baseline()
                .max_w(relative(0.84))
                .gap_x(px(base * 0.24))
                .gap_y(px(base * 0.02));
            // Adlibs sit on their own line underneath, small and italic.
            let mut adl = div().flex().flex_wrap().justify_center().gap_x(px(base * 0.18)).max_w(relative(0.7));
            let mut n_adl = 0;
            for (k, (w, start, end, adlib)) in words.iter().enumerate() {
                let shown = if exiting > 0. { 1. } else { ((pos - (start - 0.06)) / 0.16).clamp(0., 1.) as f32 };
                let pop = if still { shown } else { ease_out_back(shown) };
                let dy = (1. - pop) * base * 0.22;
                let singing = exiting == 0. && pos >= *start - 0.03 && pos < end + 0.25;
                let glow = if singing { 1. } else if exiting == 0. && pos >= *end { (1. - ((pos - end - 0.25) / 0.45) as f32).clamp(0., 1.) } else { 0. };
                let is_acc = acc == Some(k);
                let word = w.to_lowercase();
                let (family, style, weight, size, color) = if *adlib {
                    (EDIT_SERIF, FontStyle::Italic, FontWeight::NORMAL, base * 0.56, tint.opacity(0.85))
                } else if is_acc {
                    (EDIT_SERIF, FontStyle::Italic, FontWeight::NORMAL, base * 1.14, tint)
                } else {
                    (EDIT_FONT, FontStyle::Normal, FontWeight::EXTRA_BOLD, base, hsla(0., 0., 1., 1.))
                };
                let glyphs = |c: Hsla| {
                    div()
                        .font_family(family)
                        .font_weight(weight)
                        .when(style == FontStyle::Italic, |d| d.italic())
                        .text_size(px(size))
                        .line_height(px(size * 1.08))
                        .whitespace_nowrap()
                        .text_color(c)
                        .child(SharedString::from(word.clone()))
                };
                let bloom_c = if is_acc || *adlib { accent } else { hsla(0., 0., 1., 1.) };
                let cell = div()
                        .relative()
                        .top(px(dy))
                        .opacity(shown)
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
                        // one soft drop shadow, then the word
                        .child(div().absolute().top(px(size * 0.03)).left(px(0.)).child(glyphs(hsla(0., 0., 0., 0.42))))
                        .child(div().relative().child(glyphs(color)));
                if *adlib {
                    adl = adl.child(cell);
                    n_adl += 1;
                } else {
                    row = row.child(cell);
                }
            }
            div().flex().flex_col().items_center().w_full().gap(px(base * 0.08)).child(row).when(n_adl > 0, |d| d.child(adl))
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
        if let Some(prev) = self.edit.prev_line.filter(|_| since_line < 0.16 && !still) {
            if prev < self.eng.lrc_lines.len() {
                let k = (since_line / 0.16).clamp(0., 1.);
                stage = stage.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(1. - k)
                        .child(div().relative().w_full().top(px(-k * 70. * scale)).child(text_layer(self, prev, 1.))),
                );
            }
        }
        if let Some(li) = self.edit.line {
            let zoom_txt = 1. + 0.0; // size stays fixed; the plate carries the punch
            let _ = zoom_txt;
            stage = stage.child(div().w_full().child(text_layer(self, li, 0.)));
        } else if let Some(e) = self.eng.current_track_entry().cloned() {
            // Instrumental / intro: a quiet title card.
            stage = stage.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(6. * scale))
                    .opacity(0.9)
                    .child(div().font_family(EDIT_SERIF).italic().text_size(px(30. * scale)).text_color(tint).child(SharedString::from(e.artist.to_lowercase())))
                    .child(div().font_family(EDIT_FONT).font_weight(FontWeight::EXTRA_BOLD).text_size(px(64. * scale)).text_color(hsla(0., 0., 1., 1.)).child(SharedString::from(e.title.to_lowercase()))),
            );
        }

        let flash = (!still && self.edit.flash > 0.02).then(|| div().absolute().top_0().left_0().size_full().bg(hsla(0., 0., 1., self.edit.flash * 0.16)));

        // ---- chrome: shows on hover (always with the HUD on) -------------------------
        let hud = self.eng.cinema.show_hud;
        let title = self.eng.current_track_entry().map(|e| format!("{} — {}", e.title, e.artist)).unwrap_or_default();
        let chrome = div()
            .id("edit-chrome")
            .absolute()
            .top_0()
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
            .child(chip("edit-look", "Look: Edit", true).on_click(cx.listener(|this, _, _, cx| {
                this.eng.edit(|lib| lib.ui.cinema_classic = true);
                cx.notify();
            })))
            .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(hsla(0., 0., 1., 0.7)).child(SharedString::from(title)))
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
