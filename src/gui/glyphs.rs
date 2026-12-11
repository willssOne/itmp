//! Vector glyph outlines for Cinema's sprite SVGs.
//!
//! GPUI rasterises SVGs with resvg, whose font database only sees system fonts and maps the
//! generic `sans-serif` family to "Arial". On systems without Impact / Arial / DejaVu that
//! made every `<text>` sprite render empty. Instead, glyphs are emitted as `<path>` outlines
//! from fonts bundled with the app (Anton for the display face, DM Serif Display Italic for
//! the editorial italic), falling back to installed system faces for characters the bundled
//! fonts do not cover. Advance widths come from the same faces, so layout matches the sprites.

use std::{collections::HashMap, fmt::Write as _, sync::Mutex, sync::OnceLock};

use ttf_parser::{Face, GlyphId, OutlineBuilder};

pub(super) static ANTON: &[u8] = include_bytes!("../../assets/fonts/Anton-Regular.ttf");
pub(super) static POPPINS_XB: &[u8] = include_bytes!("../../assets/fonts/Poppins-ExtraBold.ttf");
pub(super) static SERIF_ITALIC: &[u8] = include_bytes!("../../assets/fonts/DMSerifDisplay-Italic.ttf");

/// System families tried, in order, for characters the bundled faces lack.
const FALLBACK_FAMILIES: &[&str] = &[
    "Noto Sans",
    "Liberation Sans",
    "Adwaita Sans",
    "DejaVu Sans",
    "Arial",
    "Segoe UI",
    "Helvetica Neue",
    "Noto Sans CJK JP",
    "Noto Sans CJK SC",
    "Noto Sans Arabic",
    "Noto Sans Hebrew",
    "Noto Sans Devanagari",
    "Noto Sans Thai",
    "Noto Sans Symbols",
    "Noto Sans Symbols 2",
    "Noto Music",
];

struct Faces {
    display: Face<'static>,
    serif: Face<'static>,
    fallback: Vec<Face<'static>>,
}

fn faces() -> &'static Faces {
    static FACES: OnceLock<Faces> = OnceLock::new();
    FACES.get_or_init(|| {
        let display = Face::parse(ANTON, 0).expect("bundled Anton font");
        let serif = Face::parse(SERIF_ITALIC, 0).expect("bundled serif font");
        Faces { display, serif, fallback: load_fallbacks() }
    })
}

fn load_fallbacks() -> Vec<Face<'static>> {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let mut out = Vec::new();
    for fam in FALLBACK_FAMILIES {
        let q = fontdb::Query {
            families: &[fontdb::Family::Name(fam)],
            weight: fontdb::Weight::BOLD,
            ..Default::default()
        };
        let Some(id) = db.query(&q) else { continue };
        let Some((data, index)) = db.with_face_data(id, |d, i| (d.to_vec(), i)) else { continue };
        // A handful of faces, loaded once for the life of the app.
        let data: &'static [u8] = Box::leak(data.into_boxed_slice());
        if let Ok(f) = Face::parse(data, index) {
            out.push(f);
        }
    }
    out
}

/// One glyph as an SVG path in em units (1.0 = font size), y pointing down, origin at the
/// baseline on the left edge, plus its advance width in ems.
#[derive(Clone)]
pub struct Glyph {
    pub path: String,
    pub advance: f32,
}

struct PathSink {
    d: String,
    s: f32,
}

impl OutlineBuilder for PathSink {
    fn move_to(&mut self, x: f32, y: f32) {
        let _ = write!(self.d, "M{:.4} {:.4}", x * self.s, -y * self.s);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let _ = write!(self.d, "L{:.4} {:.4}", x * self.s, -y * self.s);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let _ = write!(self.d, "Q{:.4} {:.4} {:.4} {:.4}", x1 * self.s, -y1 * self.s, x * self.s, -y * self.s);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let _ = write!(
            self.d,
            "C{:.4} {:.4} {:.4} {:.4} {:.4} {:.4}",
            x1 * self.s,
            -y1 * self.s,
            x2 * self.s,
            -y2 * self.s,
            x * self.s,
            -y * self.s
        );
    }
    fn close(&mut self) {
        self.d.push('Z');
    }
}

fn from_face(face: &Face<'static>, ch: char) -> Option<Glyph> {
    let gid: GlyphId = face.glyph_index(ch)?;
    let s = 1. / face.units_per_em() as f32;
    let advance = face.glyph_hor_advance(gid).unwrap_or(0) as f32 * s;
    let mut sink = PathSink { d: String::new(), s };
    face.outline_glyph(gid, &mut sink);
    Some(Glyph { path: sink.d, advance })
}

/// The outline of `ch` in the display (`serif == false`) or italic serif face.
pub fn glyph(ch: char, serif: bool) -> Option<Glyph> {
    static CACHE: OnceLock<Mutex<HashMap<(char, bool), Option<Glyph>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(g) = cache.lock().ok().and_then(|c| c.get(&(ch, serif)).cloned()) {
        return g;
    }
    let f = faces();
    let primary = if serif { &f.serif } else { &f.display };
    let secondary = if serif { &f.display } else { &f.serif };
    let g = from_face(primary, ch)
        .or_else(|| from_face(secondary, ch))
        .or_else(|| f.fallback.iter().find_map(|face| from_face(face, ch)));
    if let Ok(mut c) = cache.lock() {
        c.insert((ch, serif), g.clone());
    }
    g
}

/// Advance width of `ch` in ems (font size = 1).
pub fn advance(ch: char, serif: bool) -> f32 {
    if ch == ' ' {
        return if serif { 0.24 } else { 0.22 };
    }
    glyph(ch, serif).map(|g| g.advance).unwrap_or(if serif { 0.5 } else { 0.45 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_faces_cover_latin_and_diacritics() {
        for ch in "AbcXyz0123ëÉ?!'".chars() {
            let g = glyph(ch, false).expect("display glyph");
            assert!(!g.path.is_empty() || ch == ' ', "{ch} has an outline");
            assert!(g.advance > 0.05);
            assert!(glyph(ch, true).is_some());
        }
    }
}
