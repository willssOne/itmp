//! Lyrics as moving type. Every line is shaped and laid out once; each frame only decides where
//! its letters are, how big and how bright, and draws them straight onto the picture.

use std::rc::Rc;

use gpui::{point, px, App, Bounds, FontStyle, FontWeight, Hsla, Pixels, ShapedLine, SharedString, TransformationMatrix, Window};

use super::canvas;
use super::director::Style;
use super::words::{hash, Lead, Token};
use super::super::glyphs::{CINE_FONT, CINE_SERIF};

/// Sizes letters are drawn at, in device pixels; everything between is scaled, so growing and
/// fitted text doesn't fill the glyph atlas with copies.
const RASTER: [f32; 12] = [24., 32., 44., 60., 80., 108., 144., 192., 256., 340., 460., 640.];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    Bold,
    Serif,
    Mono,
}

impl Face {
    fn font(self) -> gpui::Font {
        let mut font = match self {
            Face::Bold => gpui::font(CINE_FONT),
            Face::Serif => gpui::font(CINE_SERIF),
            Face::Mono => gpui::font(super::super::style::font_mono()),
        };
        match self {
            Face::Bold => font.weight = FontWeight::EXTRA_BOLD,
            Face::Serif => font.style = FontStyle::Italic,
            Face::Mono => font.weight = FontWeight::BOLD,
        }
        font
    }
}

/// Shaped text, drawn at any size from one set of letters.
pub struct Word {
    line: ShapedLine,
    /// The size it was shaped at.
    raster: f32,
    /// Width in ems.
    pub em: f32,
    /// Every glyph's centre as a fraction of the width, and where its letter starts in the text.
    letters: Vec<f32>,
}

pub fn shape(window: &Window, text: &str, face: Face, size: f32) -> Word {
    let device = size * window.scale_factor();
    let raster = RASTER.iter().copied().find(|r| *r >= device * 0.96).unwrap_or(RASTER[RASTER.len() - 1]) / window.scale_factor();
    let text = SharedString::from(text.replace('\n', " "));
    // An italic has no stand-in for scripts it lacks: Korean, say, would come out as boxes.
    let face = if face == Face::Serif && !canvas::Face::Serif.draws(&text) { Face::Bold } else { face };
    let run = gpui::TextRun { len: text.len(), font: face.font(), color: gpui::white(), background_color: None, underline: None, strikethrough: None };
    let line = window.text_system().shape_line(text, px(raster), &[run], None);
    let width = f32::from(line.width).max(0.01);
    let mut starts: Vec<f32> = line.runs.iter().flat_map(|r| &r.glyphs).map(|g| f32::from(g.position.x)).collect();
    starts.push(width);
    let letters = (0..starts.len() - 1).map(|i| (starts[i] + starts[i + 1].max(starts[i])) / 2. / width).collect();
    Word { em: width / raster, raster, letters, line }
}

/// How one letter differs from the word it's in.
#[derive(Clone, Copy)]
pub struct Letter {
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
    pub roll: f32,
    pub color: Hsla,
}

impl Letter {
    pub fn plain(color: Hsla) -> Self {
        Self { dx: 0., dy: 0., scale: 1., roll: 0., color }
    }
}

/// Where a word is: its baseline's left end, its size, and a move around its middle.
#[derive(Clone, Copy)]
pub struct Pose {
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
    pub roll: f32,
}

impl Pose {
    pub fn at(x: f32, y: f32, size: f32) -> Self {
        Self { x, y, size, dx: 0., dy: 0., scale: 1., roll: 0. }
    }
}

/// Scale and turn around a point, then shift, in device pixels.
fn matrix(around: (f32, f32), scale: f32, roll: f32, by: (f32, f32), device: f32) -> TransformationMatrix {
    let (s, c) = roll.sin_cos();
    let (a, b) = (c * scale, s * scale);
    let (x, y) = around;
    TransformationMatrix {
        rotation_scale: [[a, -b], [b, a]],
        translation: [(x - a * x + b * y + by.0) * device, (y - b * x - a * y + by.1) * device],
    }
}

impl Word {
    /// Draws the word; `letter` is asked about each glyph by index and place (0..=1) in the word.
    pub fn paint(&self, pose: Pose, window: &mut Window, _: &mut App, mut letter: impl FnMut(usize, f32) -> Option<Letter>) {
        let device = window.scale_factor();
        let k = pose.size / self.raster;
        let middle = (pose.x + self.em * pose.size / 2., pose.y - pose.size * 0.34);
        let whole = matrix(middle, pose.scale, pose.roll, (pose.dx, pose.dy), device);
        // From the shaped size at the origin to this size at the baseline.
        let place = TransformationMatrix { rotation_scale: [[k, 0.], [0., k]], translation: [pose.x * device, pose.y * device] };
        let whole = whole.compose(place);
        let mut i = 0;
        for run in &self.line.runs {
            for glyph in &run.glyphs {
                let at = self.letters.get(i).copied().unwrap_or(0.5);
                let drawn = letter(i, at);
                i += 1;
                let Some(l) = drawn.filter(|l| l.color.a > 0.004 && l.scale > 0.01) else { continue };
                let origin = point(glyph.position.x, glyph.position.y);
                let own = (l.scale != 1. || l.roll != 0. || l.dx != 0. || l.dy != 0.).then(|| {
                    let around = (at * self.em * self.raster, -self.raster * 0.34);
                    matrix(around, l.scale, l.roll, (l.dx / k, l.dy / k), device)
                });
                let m = own.map_or(whole, |own| whole.compose(own));
                window.with_text_transform(m, |window| {
                    let _ = if glyph.is_emoji {
                        window.paint_emoji(origin, run.font_id, glyph.id, px(self.raster))
                    } else {
                        window.paint_glyph(origin, run.font_id, glyph.id, px(self.raster), l.color)
                    };
                });
            }
        }
    }

    pub fn paint_flat(&self, pose: Pose, color: Hsla, window: &mut Window, cx: &mut App) {
        self.paint(pose, window, cx, |_, _| Some(Letter::plain(color)));
    }

    pub fn letters(&self) -> usize {
        self.letters.len()
    }
}

// --- layout --- //

/// A word in its place, relative to the middle of its block.
pub struct Placed {
    pub word: Rc<Word>,
    pub x: f32,
    /// Baseline.
    pub y: f32,
    pub size: f32,
    pub row: usize,
    pub accent: bool,
}

/// A laid out line.
pub struct Block {
    pub words: Vec<Placed>,
    pub w: f32,
    pub h: f32,
    pub rows: usize,
    /// It starts at its left edge instead of being centred.
    pub left: bool,
}

/// Splits `widths` into `rows` rows so that the widest is as narrow as it can be. `gap(i)` is
/// the space before word `i` when it isn't first in its row. Returns each row's first word.
fn balance(widths: &[f32], gap: &dyn Fn(usize) -> f32, rows: usize) -> (f32, Vec<usize>) {
    let n = widths.len();
    let widest = widths.iter().copied().fold(0., f32::max);
    let total: f32 = (0..n).map(|i| widths[i] + gap(i)).sum();
    let fill = |limit: f32| {
        let mut starts = vec![0];
        let mut used = widths.first().copied().unwrap_or(0.);
        for i in 1..n {
            let next = used + gap(i) + widths[i];
            // A glued word would rather stay with the one before it, but it may wrap.
            if next > limit {
                starts.push(i);
                used = widths[i];
            } else {
                used = next;
            }
        }
        starts
    };
    let (mut lo, mut hi) = (widest, total.max(widest));
    for _ in 0..22 {
        let mid = (lo + hi) / 2.;
        if fill(mid).len() <= rows {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    (hi, fill(hi * 1.0001))
}

/// The size and rows that show `widths` (in ems) largest in a `w` by `h` box, up to `largest`.
/// Fewer rows win unless more make the text clearly bigger.
fn fit(widths: &[f32], gap: &dyn Fn(usize) -> f32, leading: f32, w: f32, h: f32, largest: f32) -> (f32, Vec<usize>) {
    let mut best = (0., vec![0]);
    for rows in 1..=widths.len().clamp(1, 6) {
        let (widest, starts) = balance(widths, gap, rows);
        let size = largest.min(w / widest.max(0.01)).min(h / (starts.len() as f32 * leading));
        if size > best.0 * 1.14 {
            best = (size, starts);
        }
    }
    best
}

/// What a line's block depends on besides its words.
#[derive(Clone, Copy, PartialEq)]
pub struct Room {
    pub w: f32,
    pub h: f32,
    pub scale: f32,
}

/// Upper, lower or as it was written.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Case {
    Upper,
    Lower,
    Own,
}

/// How a line is set. Lengths are in pixels, spaces and leading in ems.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setting {
    /// The box it has to fit in, and the largest its letters may get.
    pub w: f32,
    pub h: f32,
    pub largest: f32,
    pub leading: f32,
    pub space: f32,
    pub face: Face,
    pub case: Case,
    /// Sets the line's accent apart in the serif.
    pub accent: bool,
    /// Rows start at one left edge instead of being centred.
    pub left: bool,
    /// Every row as wide as the others.
    pub stretch: bool,
}

/// The largest type for a line of this many letters, for a frame 900 px high.
fn largest(lead: &Lead, steps: [(usize, f32); 3], last: f32) -> f32 {
    let chars: usize = lead.words.iter().map(|w| w.text.chars().count() + 1).sum();
    steps.iter().find(|(n, _)| chars < *n).map_or(last, |s| s.1)
}

impl Setting {
    /// A style's own setting in the whole of `room`.
    pub fn of(style: Style, lead: &Lead, room: Room) -> Self {
        let set = |w: f32, h: f32, size: f32, leading: f32, space: f32, face: Face, case: Case| Self {
            w: room.w * w,
            h: room.h * h,
            largest: size * room.scale,
            leading,
            space,
            face,
            case,
            accent: false,
            left: false,
            stretch: false,
        };
        match style {
            Style::Slam => Self { stretch: true, ..set(0.84, 0.68, 320., 0.86, 0.22, Face::Bold, Case::Upper) },
            Style::Flow => Self { left: true, ..set(0.74, 0.36, 74., 1.16, 0.26, Face::Bold, Case::Own) },
            Style::Type => set(0.7, 0.3, 40., 1.5, 0.6, Face::Mono, Case::Upper),
            Style::Pop | Style::Float | Style::Still => {
                let size = largest(lead, [(15, 176.), (27, 138.), (43, 106.)], 84.);
                Self { accent: true, ..set(0.8, 0.56, size, 1.1, 0.25, Face::Bold, Case::Lower) }
            }
        }
    }
}

/// Where and how a film's scene wants its words. Positions and sizes are shares of the frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lettering {
    pub verse: Style,
    pub hook: Style,
    /// The middle of a line (its left edge if `left`), and the box it has to fit in.
    pub at: [f32; 2],
    pub room: [f32; 2],
    pub hook_at: [f32; 2],
    pub hook_room: [f32; 2],
    pub hook_leading: f32,
    pub scale: f32,
    pub upper: bool,
    pub left: bool,
    /// The middle of the title card.
    pub title: [f32; 2],
    /// The baseline of backing vocals.
    pub backing: f32,
    pub white: u32,
    /// The words belong where they are, so they don't move out of the controls' way.
    pub fixed: bool,
}

impl Lettering {
    pub const PLAIN: Self = Self {
        verse: Style::Pop,
        hook: Style::Slam,
        at: [0.5, 0.47],
        room: [0.8, 0.56],
        hook_at: [0.5, 0.47],
        hook_room: [0.84, 0.68],
        hook_leading: 0.86,
        scale: 1.,
        upper: false,
        left: false,
        title: [0.5, 0.5],
        backing: 0.87,
        white: 0xffffff,
        fixed: false,
    };

    /// The style of a line; ballads never shout.
    pub fn style(&self, hook: bool, calm: bool) -> Style {
        match if hook && !calm { self.hook } else { self.verse } {
            Style::Pop if calm => Style::Float,
            style => style,
        }
    }

    /// How a line is set in a frame like `frame`. Calm songs are set in the serif.
    pub fn setting(&self, style: Style, lead: &Lead, calm: bool, frame: Room) -> Setting {
        let own = Setting::of(style, lead, frame);
        let shout = style == Style::Slam || (style == Style::Still && lead.hook && !calm);
        let box_of = |[w, h]: [f32; 2], own: Setting| Setting { w: frame.w * w, h: frame.h * h, left: self.left, ..own };
        if shout {
            let own = Setting::of(Style::Slam, lead, frame);
            return Setting { largest: own.largest * self.scale, leading: self.hook_leading, ..box_of(self.hook_room, own) };
        }
        match style {
            Style::Flow => own,
            Style::Type => Setting { left: self.left, w: own.w.min(frame.w * self.room[0]), h: own.h.min(frame.h * self.room[1]), ..own },
            _ => Setting {
                largest: own.largest * self.scale * if calm { 1.12 } else { 1. },
                face: if calm { Face::Serif } else { Face::Bold },
                case: if self.upper { Case::Upper } else { Case::Lower },
                ..box_of(self.room, own)
            },
        }
    }

    /// Where a line's middle (or left edge) is, in shares of the frame.
    pub fn place(&self, style: Style, hook: bool, calm: bool) -> [f32; 2] {
        match style {
            Style::Slam => self.hook_at,
            Style::Still if hook && !calm => self.hook_at,
            _ => self.at,
        }
    }
}

impl Block {
    pub fn new(window: &Window, lead: &Lead, set: &Setting) -> Self {
        if set.stretch { Self::slam(window, lead, set) } else { Self::rows(window, lead, set) }
    }

    fn rows(window: &Window, lead: &Lead, how: &Setting) -> Self {
        let Setting { w, h, largest, leading, space, .. } = *how;
        let set = |i: usize, t: &Token| {
            let accent = how.accent && lead.accent == Some(i);
            let face = if accent { Face::Serif } else { how.face };
            let text = match how.case {
                Case::Upper => t.text.trim_end_matches([',', '.', ';', ':']).to_uppercase(),
                Case::Lower => t.text.to_lowercase(),
                Case::Own => t.text.clone(),
            };
            (accent, face, if text.is_empty() { t.text.clone() } else { text })
        };
        // The serif runs small next to the sans.
        let grow = |accent: bool| if accent { 1.2 } else { 1. };
        let rough: Vec<f32> = lead
            .words
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let (accent, face, text) = set(i, t);
                shape(window, &text, face, 60.).em * grow(accent)
            })
            .collect();
        let gap = |i: usize| if lead.words[i].glued { 0. } else { space };
        let (size, starts) = fit(&rough, &gap, leading, w, h, largest);
        let mut words = Vec::with_capacity(lead.words.len());
        let mut wide = 0f32;
        for (row, &from) in starts.iter().enumerate() {
            let to = starts.get(row + 1).copied().unwrap_or(rough.len());
            let width: f32 = (from..to).map(|i| rough[i] + if i > from { gap(i) } else { 0. }).sum::<f32>() * size;
            wide = wide.max(width);
            let mut x = if how.left { 0. } else { -width / 2. };
            for i in from..to {
                if i > from {
                    x += gap(i) * size;
                }
                let (accent, face, text) = set(i, &lead.words[i]);
                let s = size * grow(accent);
                let word = Rc::new(shape(window, &text, face, s));
                let w = word.em * s;
                words.push(Placed { word, x, y: row as f32 * size * leading, size: s, row, accent });
                x += w;
            }
        }
        let rows = starts.len();
        let h = rows as f32 * size * leading;
        let shift = -h / 2. + size * 0.86;
        for p in &mut words {
            p.y += shift;
        }
        if lead.rtl {
            for p in &mut words {
                p.x = if how.left { wide - p.x - p.word.em * p.size } else { -p.x - p.word.em * p.size };
            }
        }
        Self { words, w: wide, h, rows, left: how.left }
    }

    /// Rows of capitals, each stretched to the same width: short rows shout.
    fn slam(window: &Window, lead: &Lead, how: &Setting) -> Self {
        let (space, tight) = (how.space, how.leading);
        let texts: Vec<String> = lead.words.iter().map(|t| t.text.trim_matches([',', '.', ';', ':']).to_uppercase()).collect();
        let em: Vec<f32> = texts.iter().map(|t| shape(window, t, Face::Bold, 108.).em).collect();
        let gap = |i: usize| if lead.words[i].glued { 0. } else { space };
        let n = texts.len();
        // The number of rows whose stretched block fills the box best.
        let mut best: (f32, Vec<usize>, Vec<f32>, f32) = (0., vec![0], vec![1.], 1.);
        for rows in 1..=n.min(6) {
            let (_, starts) = balance(&em, &gap, rows);
            let ems: Vec<f32> = (0..starts.len())
                .map(|r| {
                    let to = starts.get(r + 1).copied().unwrap_or(n);
                    (starts[r]..to).map(|i| em[i] + if i > starts[r] { gap(i) } else { 0. }).sum::<f32>()
                })
                .collect();
            // Rows this narrow would turn into towers, so they stay smaller than the full width.
            let widest = ems.iter().copied().fold(0., f32::max);
            let share: Vec<f32> = ems.iter().map(|e| 1. / e.max(widest * 0.42)).collect();
            let tall: f32 = share.iter().sum::<f32>() * tight;
            let w = how.w.min(how.h / tall).min(how.largest * 1.6 / share.iter().copied().fold(0., f32::max));
            let area: f32 = ems.iter().zip(&share).map(|(e, s)| e * s * s).sum::<f32>() * w * w;
            if area > best.0 * 1.08 {
                best = (area, starts, share.iter().map(|s| s * w).collect(), w);
            }
        }
        let (_, starts, sizes, w) = best;
        let h: f32 = sizes.iter().sum::<f32>() * tight;
        let mut words = Vec::with_capacity(n);
        let mut top = -h / 2.;
        for (row, &from) in starts.iter().enumerate() {
            let to = starts.get(row + 1).copied().unwrap_or(n);
            let size = sizes[row];
            let width: f32 = (from..to).map(|i| em[i] + if i > from { gap(i) } else { 0. }).sum::<f32>() * size;
            let mut x = if how.left { 0. } else { -width / 2. };
            for i in from..to {
                if i > from {
                    x += gap(i) * size;
                }
                let word = Rc::new(shape(window, &texts[i], Face::Bold, size));
                let step = word.em * size;
                let x0 = match lead.rtl {
                    true if how.left => w - x - step,
                    true => -x - step,
                    false => x,
                };
                words.push(Placed { word, x: x0, y: top + size * 0.79, size, row, accent: false });
                x += step;
            }
            top += size * tight;
        }
        Self { words, w, h, rows: starts.len(), left: how.left }
    }
}

// --- motion --- //

pub fn smooth(t: f64) -> f32 {
    let t = t.clamp(0., 1.) as f32;
    t * t * (3. - 2. * t)
}

fn over(t: f32) -> f32 {
    let t = t.clamp(0., 1.) - 1.;
    1. + 2.6 * t.powi(3) + 1.6 * t.powi(2)
}

fn out(t: f32) -> f32 {
    1. - (1. - t.clamp(0., 1.)).powi(4)
}

/// A steady random number in -1..=1.
fn dice(a: usize, b: usize, c: u32) -> f32 {
    let h = hash(&format!("{a}.{b}.{c}"));
    (h % 2001) as f32 / 1000. - 1.
}

/// What moving type needs to know about this frame.
#[derive(Clone, Copy)]
pub struct Beat {
    pub pos: f64,
    /// The scene's clock.
    pub time: f32,
    pub beat: f32,
    pub bass: f32,
    pub white: Hsla,
    pub tint: Hsla,
    /// How much of a line that is being replaced has left, 0..=1.
    pub leaving: Option<f32>,
    /// No bounces, spins or shards.
    pub still: bool,
    /// The words go into a scene, which has its own ideas about colour fringes and echoes.
    pub filmed: bool,
}

/// How long a replaced line takes to leave.
pub const LEAVE: f32 = 0.34;
/// The same when the next one is already there, in a film: gone by the time its first word is up, so the two are never
/// read on top of each other.
pub const HURRY: f32 = 0.1;

/// Draws a lead line around `(cx0, cy0)`.
pub fn paint_line(block: &Block, tokens: &[Token], id: usize, style: Style, at: (f32, f32), b: Beat, window: &mut Window, cx: &mut App) {
    let gone = b.leaving.unwrap_or(0.).clamp(0., 1.);
    if gone >= 1. {
        return;
    }
    match style {
        Style::Pop => pop(block, tokens, id, at, b, gone, window, cx),
        Style::Slam => slam(block, tokens, id, at, b, gone, window, cx),
        Style::Float => float(block, tokens, id, at, b, gone, window, cx),
        Style::Type => typed(block, tokens, at, b, gone, window, cx),
        Style::Still => still(block, tokens, at, b, gone, window, cx),
        Style::Flow => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn pop(block: &Block, tokens: &[Token], id: usize, at: (f32, f32), b: Beat, gone: f32, window: &mut Window, cx: &mut App) {
    let left = out(gone);
    for (k, (p, t)) in block.words.iter().zip(tokens).enumerate() {
        let shown = ((b.pos - (t.start - 0.07)) / 0.2).clamp(0., 1.) as f32;
        if shown <= 0. {
            continue;
        }
        let e = if b.still { 1. } else { over(shown) };
        // Sung words glow and swell a little, then step back for the next one.
        let focus = (1. - ((b.pos - t.end - 0.08) / 0.4) as f32).clamp(0., 1.);
        let mut pose = Pose::at(at.0 + p.x, at.1 + p.y, p.size);
        pose.dy = (1. - e) * p.size * 0.3 - left * p.size * 0.35;
        pose.scale = (0.7 + 0.3 * e) * (1. + 0.045 * focus * b.beat) * (1. - 0.12 * left);
        pose.roll = if b.still { 0. } else { (1. - out(shown)) * dice(id, k, 1) * 0.14 };
        let color = if p.accent { b.tint } else { b.white };
        let alpha = smooth(shown as f64 * 1.7) * (0.7 + 0.3 * focus) * (1. - left);
        // Long notes ripple.
        let held = ((t.end - t.start) as f32 - 0.7).clamp(0., 1.) * focus * if b.still { 0. } else { 1. };
        let split = if b.still || b.filmed { 0. } else { (1. - shown) + b.beat * focus * 0.12 };
        if split > 0.02 {
            let off = p.size * 0.075 * split;
            for (side, hue) in [(-1f32, 0.98f32), (1., 0.52)] {
                let mut ghost = pose;
                ghost.dx += side * off;
                p.word.paint_flat(ghost, gpui::hsla(hue, 0.95, 0.6, alpha * 0.5 * split.min(1.)), window, cx);
            }
        }
        let n = p.word.letters().max(1) as f32;
        p.word.paint(pose, window, cx, |i, _| {
            let mut l = Letter::plain(color.opacity(alpha));
            if p.accent && !b.still {
                // The accent rises letter by letter.
                let own = smooth((b.pos - t.start + 0.09) / 0.3 * 1.5 - i as f64 / n as f64 * 0.5);
                l.dy = (1. - own) * p.size * 0.34;
                l.color.a *= own;
            }
            if held > 0. {
                l.dy += (b.time * 7. - i as f32 * 0.75).sin() * p.size * 0.03 * held;
            }
            Some(l)
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn slam(block: &Block, tokens: &[Token], id: usize, at: (f32, f32), b: Beat, gone: f32, window: &mut Window, cx: &mut App) {
    // The row being sung is lit in the song's colour.
    let now = tokens.iter().rposition(|t| t.start <= b.pos + 0.05).and_then(|k| block.words.get(k)).map(|p| p.row);
    let breathe = 1. + if b.still { 0. } else { 0.018 * b.beat + 0.01 * b.bass };
    let away = gone * gone;
    for (k, (p, t)) in block.words.iter().zip(tokens).enumerate() {
        let shown = ((b.pos - (t.start - 0.05)) / 0.16).clamp(0., 1.) as f32;
        if shown <= 0. {
            continue;
        }
        let e = out(shown);
        // The whole block breathes around its middle.
        let mut pose = Pose::at(at.0 + p.x, at.1 + p.y, p.size);
        let middle = (p.x + p.word.em * p.size / 2., p.y - p.size * 0.34);
        if !b.still {
            pose.scale = breathe * (1.9 - 0.9 * e);
            pose.dx = middle.0 * (breathe - 1.);
            pose.dy = middle.1 * (breathe - 1.);
            pose.roll = (1. - e) * dice(id, k, 2) * 0.1;
        }
        let lit = now == Some(p.row) && gone == 0.;
        let color = if lit && block.rows > 1 { b.tint } else { b.white };
        let settled = if lit { 1. } else { 0.9 };
        let alpha = smooth(shown as f64 * 2.2) * settled * (1. - smooth(gone as f64 * 1.15));
        let mut echo = |scale: f32, a: f32| {
            let mut ghost = pose;
            ghost.scale *= scale;
            p.word.paint_flat(ghost, b.tint.opacity(a), window, cx);
        };
        if shown < 1. && !b.still && !b.filmed {
            echo(1.12 + 0.3 * (1. - e), 0.28 * alpha * (1. - shown));
        }
        if lit && b.beat > 0.08 && !b.still && gone == 0. {
            echo(1. + 0.10 * (1. - b.beat), 0.2 * b.beat);
        }
        // It leaves in pieces.
        p.word.paint(pose, window, cx, |i, _| {
            let mut l = Letter::plain(color.opacity(alpha));
            if away > 0. && !b.still {
                l.dx = (dice(id + i, k, 3) * 0.9 + middle.0.signum() * 0.35) * p.size * away;
                l.dy = (dice(id + i, k, 4) - 0.25) * p.size * 0.8 * away;
                l.roll = dice(id + i, k, 5) * 1.4 * away;
                l.scale = 1. + dice(id + i, k, 6) * 0.5 * away;
            }
            Some(l)
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn float(block: &Block, tokens: &[Token], id: usize, at: (f32, f32), b: Beat, gone: f32, window: &mut Window, cx: &mut App) {
    for (k, (p, t)) in block.words.iter().zip(tokens).enumerate() {
        if b.pos < t.start - 0.3 {
            continue;
        }
        let n = p.word.letters().max(1) as f64;
        let span = (t.end - t.start).clamp(0.12, 0.9);
        let color = if p.accent { b.tint } else { b.white };
        let focus = (1. - ((b.pos - t.end - 0.1) / 0.5) as f32).clamp(0., 1.);
        p.word.paint(Pose::at(at.0 + p.x, at.1 + p.y, p.size), window, cx, |i, _| {
            let born = t.start - 0.12 + span * 0.6 * i as f64 / n;
            let own = ((b.pos - born) / 0.45).clamp(0., 1.) as f32;
            if own <= 0. {
                return None;
            }
            let e = out(own);
            let leave = (gone * 1.5 - 0.5 * i as f32 / n as f32).clamp(0., 1.);
            let phase = b.time * 1.9 + i as f32 * 0.55 + k as f32 * 1.1;
            let bob = if b.still { 0. } else { phase.sin() * 0.022 + b.beat * 0.03 * (phase * 2.).cos() };
            let mut l = Letter::plain(color.opacity(smooth(own as f64 * 1.3) * (0.72 + 0.28 * focus) * (1. - smooth(leave as f64))));
            l.dy = ((1. - e) * 0.55 + bob - leave * leave * 0.7) * p.size;
            if !b.still {
                l.roll = (1. - e) * dice(id + k, i, 7) * 0.7 + (phase * 0.7).sin() * 0.015 + leave * dice(id + k, i, 8) * 0.5;
                l.scale = 0.6 + 0.4 * e;
                l.dx = leave * dice(id + k, i, 9) * p.size * 0.35;
            }
            Some(l)
        });
    }
}

/// Just there, for scenes that move the words themselves.
fn still(block: &Block, tokens: &[Token], at: (f32, f32), b: Beat, gone: f32, window: &mut Window, cx: &mut App) {
    for (p, t) in block.words.iter().zip(tokens) {
        let alpha = smooth((b.pos - t.start + 0.06) / 0.12) * (1. - smooth(gone as f64));
        if alpha > 0. {
            let color = if p.accent { b.tint } else { b.white };
            p.word.paint_flat(Pose::at(at.0 + p.x, at.1 + p.y, p.size), color.opacity(alpha), window, cx);
        }
    }
}

fn typed(block: &Block, tokens: &[Token], at: (f32, f32), b: Beat, gone: f32, window: &mut Window, cx: &mut App) {
    let mut cursor = None;
    for (p, t) in block.words.iter().zip(tokens) {
        let n = p.word.letters().max(1) as f64;
        // Keys fall a little faster than the voice.
        let span = (t.end - t.start).clamp(0.08, 0.5) * 0.8;
        let typed = ((b.pos - t.start + 0.06) / span * n).floor();
        if typed < 0. {
            continue;
        }
        let typed = typed.min(n) as usize;
        let step = p.word.em * p.size / n as f32;
        cursor = Some((at.0 + p.x + step * typed as f32, at.1 + p.y, p.size));
        let alpha = 1. - smooth(gone as f64);
        p.word.paint(Pose::at(at.0 + p.x, at.1 + p.y, p.size), window, cx, |i, _| {
            (i < typed).then(|| {
                let fresh = i + 1 == typed && typed < n as usize;
                Letter::plain(if fresh { b.tint } else { b.white }.opacity(alpha * 0.95))
            })
        });
    }
    if let Some((x, y, size)) = cursor.filter(|_| gone == 0.) {
        let on = b.still || (b.time * 2.4).fract() < 0.6;
        if on {
            let bar = Bounds { origin: point(px(x + size * 0.1), px(y - size * 0.8)), size: gpui::size(px(size * 0.52), px(size * 1.02)) };
            window.paint_quad(gpui::fill(bar, b.tint.opacity(0.9)));
        }
    }
}

/// Flow: one line of the scroll, `near` 1 while it's the current one and 0 when it isn't.
#[allow(clippy::too_many_arguments)]
pub fn flow_line(block: &Block, tokens: &[Token], left: f32, middle: f32, near: f32, fade: f32, b: Beat, window: &mut Window, cx: &mut App) {
    let scale = 0.8 + 0.2 * near;
    for (p, t) in block.words.iter().zip(tokens) {
        // Lines shrink toward the left edge, so the column stays straight.
        let mut pose = Pose::at(left + p.x * scale, middle + p.y * scale, p.size * scale);
        let span = (t.end - t.start).max(0.05);
        let sung = ((b.pos - t.start + 0.04) / span).clamp(0., 1.2) as f32;
        let active = near * smooth(sung as f64 * 6.) * (1. - smooth((b.pos - t.end - 0.05) / 0.35));
        if !b.still {
            pose.dy = -p.size * 0.045 * active;
        }
        let base = 0.42 + 0.04 * near;
        p.word.paint(pose, window, cx, |i, at| {
            // The voice sweeps over the letters with a soft edge.
            let lit = near * smooth(((sung * 1.12 - at) / 0.12 + 0.5) as f64);
            let mut l = Letter::plain(b.white.opacity((base + (1. - base) * lit) * fade));
            let held = ((t.end - t.start) as f32 - 0.8).clamp(0., 1.) * active;
            if held > 0. && !b.still {
                l.dy = (b.time * 6. - i as f32 * 0.7).sin() * p.size * 0.022 * held;
            }
            Some(l)
        });
    }
}

/// A backing phrase, or a title: words rise in letter by letter.
#[allow(clippy::too_many_arguments)]
pub fn rise(row: &Row, left: f32, y: f32, color: Hsla, fade: f32, b: Beat, window: &mut Window, cx: &mut App) {
    let size = row.size;
    for (word, x, start) in &row.words {
        let n = word.letters().max(1) as f64;
        word.paint(Pose::at(left + x, y, size), window, cx, |i, _| {
            let own = smooth((b.pos - start + 0.12) / 0.4 - i as f64 / n * 0.35);
            let mut l = Letter::plain(color.opacity(own * fade));
            if !b.still {
                l.dy = (1. - own) * size * 0.32;
                l.roll = (1. - own) * 0.12;
            }
            (own > 0.).then_some(l)
        });
    }
}

/// Words on one line, no wider than `room` and no larger than `size`.
pub struct Row {
    /// Each word, its left edge and its start.
    pub words: Vec<(Rc<Word>, f32, f64)>,
    pub size: f32,
    pub w: f32,
}

pub fn row(window: &Window, words: &[Token], face: Face, size: f32, room: f32, lower: bool) -> Row {
    let text = |t: &Token| if lower { t.text.to_lowercase() } else { t.text.clone() };
    let gap = |i: usize| if i == 0 || words[i].glued { 0. } else { 0.28 };
    let em: f32 = words.iter().enumerate().map(|(i, t)| shape(window, &text(t), face, size).em + gap(i)).sum();
    let size = size.min(room / em.max(0.01));
    let mut x = 0.;
    let mut out: Vec<(Rc<Word>, f32, f64)> = Vec::with_capacity(words.len());
    for (i, t) in words.iter().enumerate() {
        x += gap(i) * size;
        let word = Rc::new(shape(window, &text(t), face, size));
        let w = word.em * size;
        out.push((word, x, t.start));
        x += w;
    }
    Row { words: out, size, w: x }
}

/// A soft dark cloud behind text, so it reads on any picture.
pub fn shade(at: (f32, f32), w: f32, h: f32, strength: f32, window: &mut Window) {
    if strength <= 0.01 {
        return;
    }
    let core = (w.min(h) * 0.5).max(1.);
    let bounds: Bounds<Pixels> = Bounds {
        origin: point(px(at.0 - w * 0.42), px(at.1 - h * 0.42)),
        size: gpui::size(px(w * 0.84), px(h * 0.84)),
    };
    window.paint_shadows(
        bounds,
        gpui::Corners::all(px(core * 0.8)),
        &[gpui::BoxShadow { color: gpui::hsla(0., 0., 0., strength), offset: point(px(0.), px(0.)), blur_radius: px((h * 0.5).clamp(40., 220.)), spread_radius: px(0.) }],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blank_title_has_no_words_to_fit() {
        let (size, starts) = fit(&[], &|_| 0.25, 1.1, 800., 400., 176.);
        assert!(size.is_finite());
        assert_eq!(starts, [0]);
    }

    #[test]
    fn rows_are_balanced_instead_of_leaving_a_word_alone() {
        let gap = |_: usize| 0.25;
        // Six equal words in two rows: three and three.
        let (_, starts) = balance(&[2.; 6], &gap, 2);
        assert_eq!(starts, [0, 3]);
        // A long last word never stretches the first row past it.
        let (w, starts) = balance(&[1., 1., 1., 5.], &gap, 2);
        assert_eq!(starts, [0, 3]);
        assert!((w - 5.).abs() < 0.01);
    }

    #[test]
    fn text_fits_its_box_and_shrinks_as_far_as_it_must() {
        let gap = |_: usize| 0.25;
        for widths in [vec![4.; 12], vec![20.], vec![0.6; 40], vec![90.]] {
            let (size, starts) = fit(&widths, &gap, 1.1, 500., 160., 80.);
            assert!(size > 0. && size * 1.1 * starts.len() as f32 <= 160.1);
            for (r, &from) in starts.iter().enumerate() {
                let to = starts.get(r + 1).copied().unwrap_or(widths.len());
                let w: f32 = (from..to).map(|i| widths[i] + if i > from { gap(i) } else { 0. }).sum();
                assert!(w * size <= 500.5, "{widths:?}");
            }
        }
        assert_eq!(fit(&[2., 3.], &gap, 1.1, 800., 400., 80.), (80., vec![0]));
    }

    #[test]
    fn transforms_keep_their_middle() {
        let m = matrix((30., 40.), 2., 0.7, (5., -3.), 1.5);
        let r = m.rotation_scale;
        let p = [30. * 1.5, 40. * 1.5];
        let x = r[0][0] * p[0] + r[0][1] * p[1] + m.translation[0];
        let y = r[1][0] * p[0] + r[1][1] * p[1] + m.translation[1];
        assert!((x - 35. * 1.5).abs() < 0.001 && (y - 37. * 1.5).abs() < 0.001);
    }
}
