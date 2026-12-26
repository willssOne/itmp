//! Drawing on paper: the small canvas the pasted-up scenes print their sheets on, off the UI
//! thread. A printed sheet is then moved around by the GPU, so nothing is painted per frame.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, OnceLock};

use rustybuzz::ttf_parser::{self, GlyphId, OutlineBuilder};
use tiny_skia::{BlendMode, FillRule, FilterQuality, GradientStop, LineCap, LineJoin, LinearGradient, Paint, PathBuilder, Pattern, Pixmap, PixmapPaint, Point, Rect, Shader, SpreadMode, Stroke, Transform};

pub use tiny_skia::{Path, Pixmap as Pixels};

// --- colour --- //

/// An opaque or see-through ink: sRGB 0..=255 and alpha 0..=1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink(pub u8, pub u8, pub u8, pub f32);

pub const fn hex(rgb: u32) -> Ink {
    Ink((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 1.)
}

impl Ink {
    /// Linear luminance, 0..=1.
    pub fn light(self) -> f32 {
        let f = |v: u8| (v as f32 / 255.).powf(2.2);
        0.2126 * f(self.0) + 0.7152 * f(self.1) + 0.0722 * f(self.2)
    }

    fn color(self, alpha: f32) -> tiny_skia::Color {
        tiny_skia::Color::from_rgba8(self.0, self.1, self.2, ((self.3 * alpha).clamp(0., 1.) * 255.).round() as u8)
    }
}

/// `h` in degrees.
pub fn hsl(h: f32, s: f32, l: f32) -> Ink {
    let a = s * l.min(1. - l);
    let f = |n: f32| {
        let k = (n + h / 30.).rem_euclid(12.);
        (255. * (l - a * (k - 3.).min(9. - k).clamp(-1., 1.))).round() as u8
    };
    Ink(f(0.), f(8.), f(4.), 1.)
}

// --- chance --- //

/// The same dice the shaders and the prototypes throw: a number in 0..=1 for every pair.
pub fn hash(a: i64, b: i64) -> f32 {
    let mut h = (a as i32).wrapping_mul(0x9E37_79B1u32 as i32) as u32 ^ (b as i32).wrapping_add(77).wrapping_mul(0x85EB_CA77u32 as i32) as u32;
    h ^= h >> 15;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^= h >> 13;
    (h & 0xff_ffff) as f32 / 0xff_ffff as f32
}

/// Smooth noise in 0..=1.
pub fn noise(x: f32, y: f32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let (f, g) = (x - i, y - j);
    let (u, v) = (f * f * (3. - 2. * f), g * g * (3. - 2. * g));
    let (i, j) = (i as i64, j as i64);
    let (a, b, c, d) = (hash(i, j), hash(i + 1, j), hash(i, j + 1), hash(i + 1, j + 1));
    a + (b - a) * u + (c - a) * v + (a - b - c + d) * u * v
}

// --- type --- //

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    /// Poppins ExtraBold.
    Bold,
    /// DM Serif Display Italic.
    Serif,
    /// Space Mono Bold.
    Mono,
    /// Anton: tall and narrow, for posters.
    Anton,
    /// Pirata One: blackletter.
    Black,
    /// Permanent Marker.
    Marker,
}

const FACES: [Face; 6] = [Face::Bold, Face::Serif, Face::Mono, Face::Anton, Face::Black, Face::Marker];

impl Face {
    pub fn data(self) -> &'static [u8] {
        match self {
            Face::Bold => include_bytes!("../../../assets/fonts/Poppins-ExtraBold.ttf"),
            Face::Serif => include_bytes!("../../../assets/fonts/DMSerifDisplay-Italic.ttf"),
            Face::Mono => include_bytes!("../../../assets/fonts/SpaceMono-Bold.ttf"),
            Face::Anton => include_bytes!("../../../assets/fonts/Anton-Regular.ttf"),
            Face::Black => include_bytes!("../../../assets/fonts/PirataOne-Regular.ttf"),
            Face::Marker => include_bytes!("../../../assets/fonts/PermanentMarker.ttf"),
        }
    }

    fn font(self) -> &'static rustybuzz::Face<'static> {
        static FONTS: OnceLock<HashMap<Face, rustybuzz::Face<'static>>> = OnceLock::new();
        &FONTS.get_or_init(|| {
            FACES
                .into_iter()
                .filter_map(|f| rustybuzz::Face::from_slice(f.data(), 0).map(|font| (f, font)))
                .collect()
        })[&self]
    }

    /// Whether the font itself has every letter of `text`.
    pub fn draws(self, text: &str) -> bool {
        text.chars().all(|c| c.is_whitespace() || self.font().glyph_index(c).is_some())
    }
}

/// A font of this computer that has a letter ours don't, loaded once.
fn stand_in(letter: char) -> Option<&'static rustybuzz::Face<'static>> {
    type Found = HashMap<char, Option<&'static rustybuzz::Face<'static>>>;
    static STATE: OnceLock<Mutex<(fontdb::Database, Vec<(fontdb::ID, &'static rustybuzz::Face<'static>)>, Found)>> = OnceLock::new();
    let state = STATE.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        Mutex::new((db, Vec::new(), HashMap::new()))
    });
    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
    let (db, open, found) = &mut *state;
    if let Some(hit) = found.get(&letter) {
        return *hit;
    }
    let has = |face: &ttf_parser::Face| face.glyph_index(letter).is_some_and(|g| face.glyph_bounding_box(g).is_some());
    let mut hit = open.iter().find(|(_, f)| has(f)).map(|(_, f)| *f);
    if hit.is_none() {
        // The boldest upright one: it stands next to heavy type.
        let mut ids: Vec<_> = db.faces().map(|f| ((f.style != fontdb::Style::Normal) as u32 * 1000 + f.weight.0.abs_diff(700) as u32 + f.monospaced as u32 * 50, f.id)).collect();
        ids.sort_by_key(|(k, _)| *k);
        for (_, id) in ids {
            let ok = db.with_face_data(id, |data, index| ttf_parser::Face::parse(data, index).is_ok_and(|f| has(&f)));
            if ok != Some(true) {
                continue;
            }
            // Fonts stay open for as long as the app runs, there are never more than a few.
            let face = db.with_face_data(id, |data, index| (data.to_vec(), index)).and_then(|(data, index)| rustybuzz::Face::from_slice(Box::leak(data.into_boxed_slice()), index));
            if let Some(face) = face {
                let face: &'static _ = Box::leak(Box::new(face));
                open.push((id, face));
                hit = Some(face);
                break;
            }
        }
    }
    found.insert(letter, hit);
    hit
}

/// Whether every letter of `text` is in our own fonts, or has been looked for in this computer's.
/// The first search reads all of them, so do that ([`look_up`]) off the UI thread.
pub fn is_known(text: &str) -> bool {
    text.chars().filter(|c| !c.is_whitespace()).all(|c| FACES.iter().all(|f| f.font().glyph_index(c).is_some()) || KNOWN.lock().is_ok_and(|k| k.contains(&c)))
}

pub fn look_up(text: &str) {
    let mut seen: HashSet<char> = HashSet::new();
    for c in text.chars().filter(|c| !c.is_whitespace()) {
        if seen.insert(c) && FACES.iter().any(|f| f.font().glyph_index(c).is_none()) {
            stand_in(c);
            KNOWN.lock().unwrap_or_else(|e| e.into_inner()).insert(c);
        }
    }
}

static KNOWN: LazyLock<Mutex<HashSet<char>>> = LazyLock::new(Default::default);

/// Text cut into stretches of one font each.
fn runs(face: Face, text: &str) -> Vec<(&'static rustybuzz::Face<'static>, String)> {
    let own = face.font();
    let mut out: Vec<(&'static rustybuzz::Face<'static>, String)> = Vec::new();
    for ch in text.chars() {
        let known = ch.is_whitespace() || own.glyph_index(ch).is_some();
        // Letters nobody can draw (emoji, mostly) are left out.
        let Some(font) = (if known { Some(own) } else { stand_in(ch) }) else { continue };
        // Spaces and marks stay with the letters before them.
        match out.last_mut() {
            Some((f, s)) if std::ptr::eq(*f, font) || ch.is_whitespace() || (f.glyph_index(ch).is_some() && !std::ptr::eq(font, own)) => s.push(ch),
            _ => out.push((font, ch.to_string())),
        }
    }
    out
}

/// Width of `text` in ems.
pub fn width(face: Face, text: &str) -> f32 {
    static KNOWN: OnceLock<Mutex<HashMap<(Face, String), f32>>> = OnceLock::new();
    let known = KNOWN.get_or_init(Default::default);
    let key = (face, text.to_string());
    if let Some(w) = known.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return *w;
    }
    let w = set(face, text, |_, _, _, _| {});
    let mut known = known.lock().unwrap_or_else(|e| e.into_inner());
    if known.len() > 4000 {
        known.clear();
    }
    known.insert(key, w);
    w
}

/// Height of a capital H in ems.
pub fn cap(face: Face) -> f32 {
    let font = face.font();
    let high = font.glyph_index('H').and_then(|g| font.glyph_bounding_box(g)).map_or(700, |b| b.y_max);
    high as f32 / font.units_per_em() as f32
}

/// Walks the glyphs of `text`: font, glyph, where it starts in ems and its scale. Returns the width in ems.
fn set(face: Face, text: &str, mut each: impl FnMut(&'static rustybuzz::Face<'static>, GlyphId, (f32, f32), f32)) -> f32 {
    let mut x = 0.;
    for (font, part) in runs(face, text) {
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(&part);
        let scale = 1. / font.units_per_em() as f32;
        let glyphs = rustybuzz::shape(font, &[], buffer);
        for (info, at) in glyphs.glyph_infos().iter().zip(glyphs.glyph_positions()) {
            each(font, GlyphId(info.glyph_id as u16), (x + at.x_offset as f32 * scale, at.y_offset as f32 * scale), scale);
            x += at.x_advance as f32 * scale;
        }
    }
    x
}

struct Outline<'a> {
    path: &'a mut PathBuilder,
    x: f32,
    y: f32,
    k: f32,
}

impl OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(self.x + x * self.k, self.y - y * self.k);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(self.x + x * self.k, self.y - y * self.k);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.path.quad_to(self.x + x1 * self.k, self.y - y1 * self.k, self.x + x * self.k, self.y - y * self.k);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (ox, oy, k) = (self.x, self.y, self.k);
        self.path.cubic_to(ox + x1 * k, oy - y1 * k, ox + x2 * k, oy - y2 * k, ox + x * k, oy - y * k);
    }
    fn close(&mut self) {
        self.path.close();
    }
}

/// `text` as shapes, its baseline starting at (0, 0).
pub fn letters(face: Face, size: f32, text: &str) -> Option<Path> {
    let mut path = PathBuilder::new();
    set(face, text, |font, glyph, (x, y), scale| {
        font.outline_glyph(glyph, &mut Outline { path: &mut path, x: x * size, y: -y * size, k: scale * size });
    });
    path.finish()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// What `y` is of a line of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Baseline,
    Middle,
}

/// How a line of text is set.
#[derive(Clone, Copy, Debug)]
pub struct Type {
    pub face: Face,
    pub size: f32,
    pub ink: Ink,
    pub align: Align,
    pub line: Line,
    /// Longer text is squeezed to this width.
    pub max: Option<f32>,
}

impl Type {
    pub fn new(face: Face, size: f32, ink: Ink) -> Self {
        Self { face, size, ink, align: Align::Left, line: Line::Baseline, max: None }
    }
    pub fn align(self, align: Align) -> Self {
        Self { align, ..self }
    }
    pub fn middle(self) -> Self {
        Self { line: Line::Middle, ..self }
    }
    pub fn max(self, w: f32) -> Self {
        Self { max: Some(w), ..self }
    }
}

// --- shapes --- //

/// A closed shape through `points`.
pub fn shape(points: &[(f32, f32)]) -> Option<Path> {
    let mut path = PathBuilder::new();
    for (i, (x, y)) in points.iter().enumerate() {
        if i == 0 { path.move_to(*x, *y) } else { path.line_to(*x, *y) }
    }
    path.close();
    path.finish()
}

/// A line through `points`.
pub fn track(points: &[(f32, f32)]) -> Option<Path> {
    let mut path = PathBuilder::new();
    for (i, (x, y)) in points.iter().enumerate() {
        if i == 0 { path.move_to(*x, *y) } else { path.line_to(*x, *y) }
    }
    path.finish()
}

pub fn circle(x: f32, y: f32, r: f32) -> Option<Path> {
    PathBuilder::from_circle(x, y, r)
}

// --- the canvas --- //

/// What a new layer does with what is already there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mix {
    /// Paint on top.
    Over,
    /// Paint only where there is paper.
    Atop,
    /// Cut away.
    Cut,
}

#[derive(Clone, Copy)]
struct State {
    at: Transform,
    alpha: f32,
    mix: Mix,
}

/// Works like a browser's 2D canvas: y down, transforms stack, colours are sRGB.
pub struct Canvas {
    px: Pixmap,
    now: State,
    stack: Vec<State>,
}

impl Canvas {
    pub fn new(w: f32, h: f32) -> Self {
        let (w, h) = ((w.round() as u32).clamp(1, 8192), (h.round() as u32).clamp(1, 8192));
        Self::on(Pixmap::new(w, h).expect("a size above zero"))
    }

    /// Goes on painting on `px`.
    pub fn on(px: Pixmap) -> Self {
        Self { px, now: State { at: Transform::identity(), alpha: 1., mix: Mix::Over }, stack: Vec::new() }
    }

    pub fn done(self) -> Pixmap {
        self.px
    }

    pub fn pixels(&self) -> &Pixmap {
        &self.px
    }

    pub fn w(&self) -> f32 {
        self.px.width() as f32
    }

    pub fn h(&self) -> f32 {
        self.px.height() as f32
    }

    pub fn save(&mut self) {
        self.stack.push(self.now);
    }

    pub fn restore(&mut self) {
        if let Some(state) = self.stack.pop() {
            self.now = state;
        }
    }

    pub fn translate(&mut self, x: f32, y: f32) {
        self.now.at = self.now.at.pre_translate(x, y);
    }

    /// Clockwise, in radians.
    pub fn rotate(&mut self, angle: f32) {
        self.now.at = self.now.at.pre_concat(Transform::from_rotate(angle.to_degrees()));
    }

    pub fn scale(&mut self, x: f32, y: f32) {
        self.now.at = self.now.at.pre_scale(x, y);
    }

    pub fn alpha(&mut self, alpha: f32) {
        self.now.alpha = alpha.clamp(0., 1.);
    }

    pub fn mix(&mut self, mix: Mix) {
        self.now.mix = mix;
    }

    fn paint(&self, shader: Shader<'static>) -> Paint<'static> {
        Paint {
            shader,
            blend_mode: match self.now.mix {
                Mix::Over => BlendMode::SourceOver,
                Mix::Atop => BlendMode::SourceAtop,
                Mix::Cut => BlendMode::DestinationOut,
            },
            anti_alias: true,
            force_hq_pipeline: false,
        }
    }

    pub fn fill(&mut self, path: Option<Path>, ink: Ink) {
        if let Some(path) = path {
            let paint = self.paint(Shader::SolidColor(ink.color(self.now.alpha)));
            self.px.fill_path(&path, &paint, FillRule::Winding, self.now.at, None);
        }
    }

    /// Fills with a run of colours from `a` to `b`.
    pub fn fill_gradient(&mut self, path: Option<Path>, a: (f32, f32), b: (f32, f32), stops: &[(f32, Ink)]) {
        let stops = stops.iter().map(|(at, ink)| GradientStop::new(*at, ink.color(self.now.alpha))).collect();
        let shader = LinearGradient::new(Point::from_xy(a.0, a.1), Point::from_xy(b.0, b.1), stops, SpreadMode::Pad, Transform::identity());
        if let (Some(path), Some(shader)) = (path, shader) {
            let paint = self.paint(shader);
            self.px.fill_path(&path, &paint, FillRule::Winding, self.now.at, None);
        }
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, ink: Ink) {
        if let Some(rect) = Rect::from_xywh(x, y, w, h) {
            let paint = self.paint(Shader::SolidColor(ink.color(self.now.alpha)));
            self.px.fill_path(&PathBuilder::from_rect(rect), &paint, FillRule::Winding, self.now.at, None);
        }
    }

    /// `round` rounds the ends and corners.
    pub fn stroke(&mut self, path: Option<Path>, ink: Ink, width: f32, round: bool) {
        if let Some(path) = path {
            let paint = self.paint(Shader::SolidColor(ink.color(self.now.alpha)));
            let (line_cap, line_join) = if round { (LineCap::Round, LineJoin::Round) } else { (LineCap::Butt, LineJoin::Miter) };
            self.px.stroke_path(&path, &paint, &Stroke { width, line_cap, line_join, ..Default::default() }, self.now.at, None);
        }
    }

    pub fn stroke_rect(&mut self, x: f32, y: f32, w: f32, h: f32, ink: Ink, width: f32) {
        self.stroke(Rect::from_xywh(x, y, w, h).map(PathBuilder::from_rect), ink, width, false);
    }

    pub fn text(&mut self, text: &str, x: f32, y: f32, t: Type) {
        let Some(path) = letters(t.face, t.size, text) else { return };
        let wide = width(t.face, text) * t.size;
        let squeeze = t.max.map_or(1., |m| (m / wide.max(0.01)).min(1.));
        let x = match t.align {
            Align::Left => x,
            Align::Center => x - wide * squeeze / 2.,
            Align::Right => x - wide * squeeze,
        };
        let y = match t.line {
            Line::Baseline => y,
            Line::Middle => {
                let font = t.face.font();
                let (up, down) = match font.tables().os2 {
                    Some(os2) => (os2.typographic_ascender() as f32, -os2.typographic_descender() as f32),
                    None => (font.ascender() as f32, -font.descender() as f32),
                };
                y + t.size * (up - down) / (up + down) / 2.
            }
        };
        let paint = self.paint(Shader::SolidColor(t.ink.color(self.now.alpha)));
        let at = self.now.at.pre_translate(x, y).pre_scale(squeeze, 1.);
        self.px.fill_path(&path, &paint, FillRule::Winding, at, None);
    }

    /// `img` scaled to `w` x `h` at (x, y), of which only what lies inside `within` (x, y, w, h) is painted.
    pub fn image_within(&mut self, img: &Pixmap, x: f32, y: f32, w: f32, h: f32, within: (f32, f32, f32, f32)) {
        // Far smaller copies are made in halves first, so dots and lines don't shimmer.
        let mut small: Option<Pixmap> = None;
        let device = (self.now.at.sx * self.now.at.sx + self.now.at.ky * self.now.at.ky).sqrt();
        while small.as_ref().unwrap_or(img).width() as f32 > w * device * 1.9 && small.as_ref().unwrap_or(img).width() > 8 {
            small = Some(half(small.as_ref().unwrap_or(img)));
        }
        let from = small.as_ref().unwrap_or(img);
        let at = Transform::from_row(w / from.width() as f32, 0., 0., h / from.height() as f32, x, y);
        let shader = Pattern::new(from.as_ref(), SpreadMode::Pad, FilterQuality::Bilinear, self.now.alpha, at);
        let Some(rect) = Rect::from_xywh(within.0, within.1, within.2, within.3) else { return };
        let blend_mode = self.paint(Shader::SolidColor(tiny_skia::Color::BLACK)).blend_mode;
        let paint = Paint { shader, blend_mode, anti_alias: true, force_hq_pipeline: false };
        // tiny-skia panics on some rectangles thinner than a pixel, but not on the same shape as a path.
        if within.2.min(within.3) * device > 2. {
            self.px.fill_rect(rect, &paint, self.now.at, None);
        } else {
            self.px.fill_path(&PathBuilder::from_rect(rect), &paint, FillRule::Winding, self.now.at, None);
        }
    }

    pub fn image(&mut self, img: &Pixmap, x: f32, y: f32, w: f32, h: f32) {
        self.image_within(img, x, y, w, h, (x, y, w, h));
    }

    /// Lays `img` down pixel for pixel, its corner at a whole (x, y); ignores the transform.
    pub fn stamp(&mut self, img: &Pixmap, x: i32, y: i32) {
        self.px.draw_pixmap(x, y, img.as_ref(), &PixmapPaint { opacity: self.now.alpha, ..Default::default() }, Transform::identity(), None);
    }

    /// The shadow `path` throws: `blur` as in CSS, (dx, dy) in whole-canvas directions whatever the transform.
    pub fn shadow(&mut self, path: Option<Path>, ink: Ink, blur: f32, dx: f32, dy: f32) {
        let Some(path) = path.and_then(|p| p.transform(self.now.at.post_translate(dx, dy))) else { return };
        let k = (blur / 8.).clamp(1., 16.);
        let reach = blur * 1.6 + 2.;
        let b = path.bounds();
        let (x0, y0) = ((b.left() - reach).max(-reach), (b.top() - reach).max(-reach));
        let (x1, y1) = ((b.right() + reach).min(self.w() + reach), (b.bottom() + reach).min(self.h() + reach));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let mut c = Canvas::new((x1 - x0) / k, (y1 - y0) / k);
        c.scale(1. / k, 1. / k);
        c.translate(-x0, -y0);
        c.fill(Some(path), ink);
        let soft = blurred(c.done(), blur / 2. / k);
        self.save();
        self.now.at = Transform::identity();
        self.image(&soft, x0, y0, soft.width() as f32 * k, soft.height() as f32 * k);
        self.restore();
    }
}

/// Half the size, every pixel the mean of four.
fn half(img: &Pixmap) -> Pixmap {
    let (w, h) = ((img.width() / 2).max(1), (img.height() / 2).max(1));
    let mut out = Pixmap::new(w, h).expect("a size above zero");
    let (src, row) = (img.data(), img.width() as usize * 4);
    for (y, line) in out.data_mut().chunks_exact_mut(w as usize * 4).enumerate() {
        let y0 = (y * 2).min(img.height() as usize - 1) * row;
        let y1 = (y * 2 + 1).min(img.height() as usize - 1) * row;
        for (x, px) in line.chunks_exact_mut(4).enumerate() {
            let (a, b) = ((x * 2).min(img.width() as usize - 1) * 4, (x * 2 + 1).min(img.width() as usize - 1) * 4);
            for c in 0..4 {
                px[c] = ((src[y0 + a + c] as u32 + src[y0 + b + c] as u32 + src[y1 + a + c] as u32 + src[y1 + b + c] as u32 + 2) / 4) as u8;
            }
        }
    }
    out
}

/// Three box blurs: a Gaussian to the eye.
pub fn blurred(mut img: Pixmap, sigma: f32) -> Pixmap {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let r = ((sigma * 0.94).round() as usize).max(if sigma > 0.3 { 1 } else { 0 });
    if r == 0 {
        return img;
    }
    let mut other = vec![0u8; w * h * 4];
    let pass = |src: &[u8], dst: &mut [u8], n: usize, lines: usize, step: usize, next: usize| {
        let span = (2 * r + 1) as u32;
        for line in 0..lines {
            let base = line * next;
            for c in 0..4 {
                let get = |i: isize| if i < 0 || i as usize >= n { 0 } else { src[base + i as usize * step + c] as u32 };
                let mut sum: u32 = (0..=r as isize).map(get).sum();
                for i in 0..n {
                    dst[base + i * step + c] = ((sum + span / 2) / span) as u8;
                    sum = sum + get(i as isize + r as isize + 1) - get(i as isize - r as isize);
                }
            }
        }
    };
    for _ in 0..3 {
        pass(img.data(), &mut other, w, h, 4, w * 4);
        pass(&other, img.data_mut(), h, w, w * 4, 4);
    }
    img
}

// --- prints --- //

/// A finished sheet and the shadows it throws, ready for the GPU.
pub struct Print {
    pub id: u64,
    /// The sheet's size in its own pixels, the unit of a [`Piece`]'s matrix.
    pub w: f32,
    pub h: f32,
    layers: Mutex<[Option<Pixmap>; 3]>,
    /// Where each layer lies, in sheet pixels: x, y, w, h.
    places: [[f32; 4]; 3],
}

/// Which layer of a print.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layer {
    Sheet = 0,
    /// Its shadow while it lies on the wall, and while it is up in the air.
    Near = 1,
    Far = 2,
}

/// How soft the two shadows of a print are: CSS blur in sheet pixels. 0 leaves one out.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shade {
    pub near: f32,
    pub far: f32,
}

impl Print {
    pub fn new(sheet: Pixmap, shade: Shade) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let (w, h) = (sheet.width() as f32, sheet.height() as f32);
        let (near, near_at) = Self::shadow(&sheet, shade.near);
        let (far, far_at) = Self::shadow(&sheet, shade.far);
        Self { id: NEXT.fetch_add(1, Ordering::Relaxed), w, h, places: [[0., 0., w, h], near_at, far_at], layers: Mutex::new([Some(sheet), near, far]) }
    }

    fn shadow(sheet: &Pixmap, blur: f32) -> (Option<Pixmap>, [f32; 4]) {
        if blur <= 0. {
            return (None, [0.; 4]);
        }
        let k = (blur / 5.).clamp(1., 24.);
        let pad = blur * 1.6 + 2.;
        let (w, h) = (sheet.width() as f32, sheet.height() as f32);
        let mut c = Canvas::new((w + pad * 2.) / k, (h + pad * 2.) / k);
        c.scale(1. / k, 1. / k);
        c.translate(pad, pad);
        c.image(sheet, 0., 0., w, h);
        let mut soft = c.done();
        for px in soft.data_mut().chunks_exact_mut(4) {
            (px[0], px[1], px[2]) = (0, 0, 0);
        }
        let soft = blurred(soft, blur / 2. / k);
        let at = [-pad, -pad, soft.width() as f32 * k, soft.height() as f32 * k];
        (Some(soft), at)
    }

    /// Where a layer lies, in sheet pixels.
    pub fn place(&self, layer: Layer) -> [f32; 4] {
        self.places[layer as usize]
    }

    /// Takes a layer's pixels (premultiplied RGBA), once.
    pub fn take(&self, layer: Layer) -> Option<Pixmap> {
        self.layers.lock().unwrap_or_else(|e| e.into_inner())[layer as usize].take()
    }

    /// Looks at a layer's pixels while they are still here.
    pub fn with<R>(&self, layer: Layer, f: impl FnOnce(&Pixmap) -> R) -> Option<R> {
        self.layers.lock().unwrap_or_else(|e| e.into_inner())[layer as usize].as_ref().map(f)
    }
}

/// A print on the picture: `at` takes sheet pixels to picture pixels (a, b, c, d, e, f as in a canvas transform).
#[derive(Clone)]
pub struct Piece {
    pub print: Arc<Print>,
    pub layer: Layer,
    pub at: [f32; 6],
    pub alpha: f32,
}

/// A movement like a canvas transform's: x' = a x + c y + e, y' = b x + d y + f.
#[derive(Clone, Copy, Debug)]
pub struct Move(pub [f32; 6]);

impl Move {
    pub const NONE: Self = Self([1., 0., 0., 1., 0., 0.]);

    /// This movement after `inner`, as when transforms are stacked on a canvas.
    pub fn then(self, inner: Self) -> Self {
        let ([a, b, c, d, e, f], [p, q, r, s, t, u]) = (self.0, inner.0);
        Self([a * p + c * q, b * p + d * q, a * r + c * s, b * r + d * s, a * t + c * u + e, b * t + d * u + f])
    }
    pub fn translate(self, x: f32, y: f32) -> Self {
        self.then(Self([1., 0., 0., 1., x, y]))
    }
    pub fn rotate(self, angle: f32) -> Self {
        let (s, c) = angle.sin_cos();
        self.then(Self([c, s, -s, c, 0., 0.]))
    }
    pub fn scale(self, x: f32, y: f32) -> Self {
        self.then(Self([x, 0., 0., y, 0., 0.]))
    }
    pub fn point(self, x: f32, y: f32) -> (f32, f32) {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }
}

/// Lays a print down with its corner where `at` puts (0, 0).
pub fn lay(out: &mut Vec<Piece>, print: &Arc<Print>, at: Move, alpha: f32) {
    out.push(Piece { print: print.clone(), layer: Layer::Sheet, at: at.0, alpha });
}

/// The shadow for a print laid down with `at`, moved by (dx, dy) picture pixels.
pub fn cast(out: &mut Vec<Piece>, print: &Arc<Print>, layer: Layer, at: Move, dx: f32, dy: f32, alpha: f32) {
    if alpha > 0.004 && print.place(layer)[2] > 0. {
        let [a, b, c, d, e, f] = at.0;
        out.push(Piece { print: print.clone(), layer, at: [a, b, c, d, e + dx, f + dy], alpha });
    }
}

// --- the press --- //

type Job = (String, Box<dyn FnOnce() -> Print + Send>);

#[derive(Default)]
struct Desk {
    jobs: VecDeque<Job>,
    done: Vec<(String, Arc<Print>)>,
    closed: bool,
}

/// Prints sheets on other threads and keeps them while they are used.
pub struct Press {
    desk: Arc<(Mutex<Desk>, Condvar)>,
    prints: HashMap<String, (Arc<Print>, u64)>,
    busy: HashSet<String>,
    now: u64,
    hands: usize,
}

impl Press {
    /// Turns of [`Press::turn`] a print is kept after its last use.
    const KEEP: u64 = 36;

    /// `hands` threads; none prints right away, on the caller's.
    pub fn new(hands: usize) -> Self {
        Self { desk: Default::default(), prints: HashMap::new(), busy: HashSet::new(), now: 0, hands }
    }

    /// The print called `key`; starts making it the first time it's asked for. Ask early for what comes next.
    pub fn get(&mut self, key: &str, make: impl FnOnce() -> Print + Send + 'static) -> Option<Arc<Print>> {
        if let Some((print, used)) = self.prints.get_mut(key) {
            *used = self.now;
            return Some(print.clone());
        }
        if self.hands == 0 {
            let print = Arc::new(make());
            self.prints.insert(key.to_string(), (print.clone(), self.now));
            return Some(print);
        }
        if self.busy.insert(key.to_string()) {
            if self.now == 0 || self.busy.len() == 1 {
                self.staff();
            }
            let (desk, bell) = &*self.desk;
            desk.lock().unwrap_or_else(|e| e.into_inner()).jobs.push_back((key.to_string(), Box::new(make)));
            bell.notify_one();
        }
        None
    }

    /// Makes sure the threads are there; they leave after a while without work.
    fn staff(&mut self) {
        while Arc::strong_count(&self.desk) <= self.hands {
            let desk = self.desk.clone();
            let work = move || {
                let (desk, bell) = &*desk;
                loop {
                    let mut open = desk.lock().unwrap_or_else(|e| e.into_inner());
                    let job = loop {
                        if open.closed {
                            return;
                        }
                        if let Some(job) = open.jobs.pop_front() {
                            break job;
                        }
                        let (next, late) = bell.wait_timeout(open, std::time::Duration::from_secs(20)).unwrap_or_else(|e| e.into_inner());
                        open = next;
                        if late.timed_out() && open.jobs.is_empty() {
                            return;
                        }
                    };
                    drop(open);
                    let print = Arc::new((job.1)());
                    desk.lock().unwrap_or_else(|e| e.into_inner()).done.push((job.0, print));
                }
            };
            if std::thread::Builder::new().name("cinema press".into()).spawn(work).is_err() {
                return;
            }
        }
    }

    /// Once per pose: takes in finished prints and lets go of unused ones. True when something new arrived.
    pub fn turn(&mut self) -> bool {
        self.now += 1;
        let done = std::mem::take(&mut self.desk.0.lock().unwrap_or_else(|e| e.into_inner()).done);
        let fresh = !done.is_empty();
        for (key, print) in done {
            self.busy.remove(&key);
            self.prints.insert(key, (print, self.now));
        }
        if !self.busy.is_empty() {
            self.staff();
        }
        let now = self.now;
        self.prints.retain(|_, (_, used)| now - *used < Self::KEEP);
        fresh
    }

    pub fn is_busy(&self) -> bool {
        !self.busy.is_empty()
    }
}

impl Drop for Press {
    fn drop(&mut self) {
        let mut desk = self.desk.0.lock().unwrap_or_else(|e| e.into_inner());
        desk.closed = true;
        desk.jobs.clear();
        drop(desk);
        self.desk.1.notify_all();
    }
}

// --- what is being sung --- //

/// The song as the painters see it. Times are in seconds.
#[derive(Clone, Debug, Default)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub len: f64,
    pub lines: Vec<Sung>,
    pub backing: Vec<Sung>,
}

#[derive(Clone, Debug, Default)]
pub struct Sung {
    pub start: f64,
    /// When it leaves the screen.
    pub out: f64,
    pub hook: bool,
    pub words: Vec<Said>,
}

#[derive(Clone, Debug, Default)]
pub struct Said {
    pub text: String,
    pub accent: bool,
    pub start: f64,
    pub end: f64,
}

/// The cover, for painters: square and opaque.
pub struct Cover {
    /// Tells covers apart in the keys of prints.
    pub id: u64,
    pub image: Pixmap,
    /// Linear light, most important first.
    pub palette: [[f32; 3]; 5],
}

/// One moment of the show.
pub struct Moment<'a> {
    /// The picture's size in the pixels painters work in.
    pub w: f32,
    pub h: f32,
    pub t: f64,
    pub song: &'a Song,
    pub cover: &'a Arc<Cover>,
    /// The line on screen, the one that just left and how long ago, and the backing vocals, by number.
    pub line: Option<usize>,
    pub leaving: Option<(usize, f64)>,
    pub backing: Vec<usize>,
    /// During the title card: seconds it has been up.
    pub title: Option<f64>,
    /// Number of the camera's shot.
    pub shot: i64,
    /// The scene's own options, by number.
    pub knobs: [f32; 4],
}

/// What a painter made of a moment.
#[derive(Clone, Default)]
pub struct Paste {
    /// Bottom to top.
    pub pieces: Vec<Piece>,
    /// Where the words are: left, top, right, bottom in 0..=1.
    pub text_box: Option<[f32; 4]>,
    /// What the scene's shader needs to know.
    pub notes: [f32; 16],
}
