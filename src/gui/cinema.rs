//! Cinema kinetic lyrics inside the app window, styled like a high-impact TikTok edit.
//!
//! The Cinema engine (`src/cinema.rs`) runs the velocity 3D camera, choreography, beat grid
//! and Hyper-Analyze edit (`Cinema::prepare_scene`), while `src/cinema.wgsl` renders a crisp
//! high-res true-colour backdrop with After Effects–style Motion Tile, camera-locked rotation
//! & shake, radial zoom blur, Dark Aura S-curve CC, anamorphic flares and B&W impact frames.
//!
//! Everything on top is painted natively in GPUI with vector graphics & GPU-cached glyph sprites:
//! * Dual TikTok typography pairing: ultra-bold condensed Impact/Display headlines + glowing
//!   editorial italic serif (`Georgia`) for adlibs and sustained melodic phrases;
//! * True Gaussian-blurred multi-pass Deep Glow aura bloom, thick jet-black stroke backing,
//!   3D sculpted extrusion, aggressive RGB chromatic aberration split & impact-frame inversion;
//! * Crisp vector manga/anime radial speed lines, anamorphic lens streaks, 808 shockwaves,
//!   glowing 3D wireframe props, floating world particles, razor-sharp 2.39:1 letterbox bars
//!   painted over the entire composition, viewfinder crop marks & floating glass HUD.

use std::{cell::Cell, cell::RefCell, collections::HashMap, rc::Rc, sync::Arc};

use gpui::{
    canvas, div, fill, hsla, point, prelude::*, px, size, AnyElement, Bounds, Context, Font,
    FontStyle, FontWeight, Hsla, PathBuilder, Pixels, Point, RenderImage, Rgba, SharedString,
    TransformationMatrix, Window,
};

use super::{bar::bounds_probe, style::*, Player};
use crate::cinema_gpu::{GpuUniforms, GpuWord};
use crate::ButtonAction;

/// Logical projection cell size used by `prepare_scene` for 3D word & prop coordinates.
const CELL_W: f32 = 5.;
const CELL_H: f32 = 10.;

/// High-res true-colour backdrop width cap (square pixels matching canvas aspect, e.g. 480×270).
const BACKDROP_MAX_W: f32 = 480.;
const BACKDROP_MAX_H: f32 = 300.;

/// Fonts for advance-width measurement in GPUI (paired with the SVG display/serif stacks).
#[cfg(target_os = "windows")]
const CINE_DISPLAY_FONT: &str = "Impact";
#[cfg(target_os = "macos")]
const CINE_DISPLAY_FONT: &str = "Impact";
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const CINE_DISPLAY_FONT: &str = "DejaVu Sans";

#[cfg(target_os = "windows")]
const CINE_SERIF_FONT: &str = "Georgia";
#[cfg(target_os = "macos")]
const CINE_SERIF_FONT: &str = "Georgia";
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const CINE_SERIF_FONT: &str = "DejaVu Serif";

/// Font stacks inside generated glyph SVGs (tall bold TikTok display + editorial italic serif).
const SVG_DISPLAY_FONTS: &str =
    "'Impact','Arial Black','Segoe UI Black','Bahnschrift','Helvetica Neue',sans-serif";
const SVG_SERIF_FONTS: &str = "'Georgia','Times New Roman','DejaVu Serif',serif";

/// Em box of a glyph sprite in SVG units (100 = 1 em; extra room prevents Gaussian blur clipping).
const SPRITE_BOX: f32 = 190.;
/// Letter em size in engine word units (a word is 7 units tall in the engine's layout).
const LETTER_EM: f32 = 9.4;

/// Raster sizes (device px) a glyph sprite can be cached at.
const BUCKETS: [f32; 11] = [24., 32., 48., 64., 96., 128., 192., 256., 320., 384., 448.];

#[derive(Clone, Copy, PartialEq, Eq)]
enum GlyphStyle {
    /// Ultra-bold condensed Impact / display fill
    DisplayFill,
    /// Hollow neon / chrome outline (for giant background echoes & NeonOutline FX)
    DisplayOutline,
    /// Thick jet-black stroke backing for razor contrast over bright flashes
    DisplayStroke,
    /// True Gaussian-blurred Deep Glow bloom halo
    DisplayGlow,
    /// Editorial dark-aura italic serif fill (for adlibs & sustained melodic words)
    SerifFill,
    /// Thick black stroke backing for italic serif
    SerifStroke,
    /// True Gaussian-blurred Deep Glow halo for italic serif
    SerifGlow,
}

impl GlyphStyle {
    fn tag(self) -> &'static str {
        match self {
            GlyphStyle::DisplayFill => "f",
            GlyphStyle::DisplayOutline => "o",
            GlyphStyle::DisplayStroke => "s",
            GlyphStyle::DisplayGlow => "g",
            GlyphStyle::SerifFill => "i",
            GlyphStyle::SerifStroke => "is",
            GlyphStyle::SerifGlow => "ig",
        }
    }
}

/// SVG for one glyph sprite (`cine/<style>/<hex>.svg`).
pub fn glyph_svg(path: &str) -> Option<Vec<u8>> {
    let rest = path.strip_prefix("cine/")?;
    let (style, hex) = rest.split_once('/')?;
    let code = u32::from_str_radix(hex.strip_suffix(".svg")?, 16).ok()?;
    let ch = char::from_u32(code)?;
    if ch.is_control() {
        return None;
    }
    let b = SPRITE_BOX;
    let cx = b / 2.;
    let cy = b / 2. + 35.;

    let svg = match style {
        "o" => format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{b}" height="{b}" viewBox="0 0 {b} {b}"><text x="{cx}" y="{cy}" text-anchor="middle" font-family="{SVG_DISPLAY_FONTS}" font-weight="900" font-size="100" fill="none" stroke="#000" stroke-width="5.5" stroke-linejoin="round">&#x{code:X};</text></svg>"##
        ),
        "s" => format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{b}" height="{b}" viewBox="0 0 {b} {b}"><text x="{cx}" y="{cy}" text-anchor="middle" font-family="{SVG_DISPLAY_FONTS}" font-weight="900" font-size="100" fill="#000" stroke="#000" stroke-width="15" stroke-linejoin="round">&#x{code:X};</text></svg>"##
        ),
        "g" => format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{b}" height="{b}" viewBox="0 0 {b} {b}"><defs><filter id="b" x="-60%" y="-60%" width="220%" height="220%"><feGaussianBlur stdDeviation="8.5"/></filter></defs><text x="{cx}" y="{cy}" text-anchor="middle" font-family="{SVG_DISPLAY_FONTS}" font-weight="900" font-size="100" fill="#000" filter="url(#b)">&#x{code:X};</text></svg>"##
        ),
        "i" => format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{b}" height="{b}" viewBox="0 0 {b} {b}"><text x="{cx}" y="{cy}" text-anchor="middle" font-family="{SVG_SERIF_FONTS}" font-style="italic" font-weight="700" font-size="100" fill="#000">&#x{code:X};</text></svg>"##
        ),
        "is" => format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{b}" height="{b}" viewBox="0 0 {b} {b}"><text x="{cx}" y="{cy}" text-anchor="middle" font-family="{SVG_SERIF_FONTS}" font-style="italic" font-weight="700" font-size="100" fill="#000" stroke="#000" stroke-width="12" stroke-linejoin="round">&#x{code:X};</text></svg>"##
        ),
        "ig" => format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{b}" height="{b}" viewBox="0 0 {b} {b}"><defs><filter id="b" x="-60%" y="-60%" width="220%" height="220%"><feGaussianBlur stdDeviation="7.5"/></filter></defs><text x="{cx}" y="{cy}" text-anchor="middle" font-family="{SVG_SERIF_FONTS}" font-style="italic" font-weight="700" font-size="100" fill="#000" filter="url(#b)">&#x{code:X};</text></svg>"##
        ),
        _ => format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{b}" height="{b}" viewBox="0 0 {b} {b}"><text x="{cx}" y="{cy}" text-anchor="middle" font-family="{SVG_DISPLAY_FONTS}" font-weight="900" font-size="100" fill="#000">&#x{code:X};</text></svg>"##
        ),
    };
    Some(svg.into_bytes())
}

pub struct Surface {
    bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Advance widths per (character, is_serif), in ems
    adv: HashMap<(char, bool), f32>,
    rgb: Vec<u32>,
    /// Backdrop images handed to the painter; all but the newest get evicted from the atlas
    images: Rc<RefCell<Vec<Arc<RenderImage>>>>,
}

impl Surface {
    pub fn new() -> Self {
        Self {
            bounds: Rc::new(Cell::new(Bounds::default())),
            adv: HashMap::new(),
            rgb: Vec::new(),
            images: Rc::new(RefCell::new(Vec::new())),
        }
    }

    /// Frees per-session buffers when leaving Cinema.
    pub fn reset(&mut self) {
        self.rgb = Vec::new();
    }
}

// ── small vector helpers ─────────────────────────────────────────────────────

type V3 = [f32; 3];

fn v3(a: [f32; 4]) -> V3 {
    [a[0], a[1], a[2]]
}
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn mix3(a: V3, b: V3, t: f32) -> V3 {
    let t = t.clamp(0., 1.);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}
fn unpack(c: u32) -> V3 {
    [((c >> 16) & 255) as f32 / 255., ((c >> 8) & 255) as f32 / 255., (c & 255) as f32 / 255.]
}
fn color(c: V3, a: f32) -> Hsla {
    Hsla::from(Rgba {
        r: c[0].clamp(0., 1.),
        g: c[1].clamp(0., 1.),
        b: c[2].clamp(0., 1.),
        a: a.clamp(0., 1.),
    })
}
fn hash(a: u32, b: u32) -> f32 {
    let mut h = a.wrapping_mul(0x9E37_79B1) ^ b.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.
}
fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// The engine's camera projection, mapped seamlessly across the exact full canvas bounds.
struct Proj {
    cam: V3,
    right: V3,
    down: V3,
    fwd: V3,
    focal: f32,
    cx: f32,
    cy: f32,
    ox: f32,
    oy: f32,
    sx_px: f32,
    sy_px: f32,
    w: f32,
    h: f32,
}

impl Proj {
    fn new(u: &GpuUniforms, bounds: Bounds<Pixels>) -> Self {
        let (pw, ph) = ((u.cols * 2).max(1) as f32, (u.rows * 4).max(1) as f32);
        let w = f32::from(bounds.size.width).max(1.);
        let h = f32::from(bounds.size.height).max(1.);
        Self {
            cam: v3(u.cam_pos),
            right: v3(u.cam_right),
            down: v3(u.cam_up),
            fwd: v3(u.cam_fwd),
            focal: u.fov_scale * pw.min(ph) * 0.5,
            cx: pw * 0.5,
            cy: ph * 0.5,
            ox: f32::from(bounds.origin.x),
            oy: f32::from(bounds.origin.y),
            sx_px: w / pw,
            sy_px: h / ph,
            w,
            h,
        }
    }
    /// World point → (screen x, screen y, depth)
    fn project(&self, p: V3) -> Option<(f32, f32, f32)> {
        let d = sub(p, self.cam);
        let z = dot(d, self.fwd);
        if z <= 2.0 {
            return None;
        }
        let sx = self.cx + dot(d, self.right) / z * self.focal;
        let sy = self.cy + dot(d, self.down) / z * self.focal;
        Some((self.ox + sx * self.sx_px, self.oy + sy * self.sy_px, z))
    }
    /// Scene-pixel point (as the engine stores particles / edges) → screen
    fn scene(&self, x: f32, y: f32) -> Point<Pixels> {
        point(px(self.ox + x * self.sx_px), px(self.oy + y * self.sy_px))
    }
    fn scene_scale(&self) -> f32 {
        (self.sx_px + self.sy_px) * 0.5
    }
}

/// One thing to paint, in back-to-front order.
enum Op {
    /// A glyph sprite centred at `at`; `m` maps sprite pixels to screen pixels.
    Glyph {
        ch: char,
        style: GlyphStyle,
        at: Point<Pixels>,
        m: [[f32; 2]; 2],
        bucket: f32,
        color: Hsla,
    },
    Line {
        a: Point<Pixels>,
        b: Point<Pixels>,
        width: f32,
        color: Hsla,
    },
    Ring {
        c: Point<Pixels>,
        r: f32,
        width: f32,
        color: Hsla,
    },
    Dot {
        c: Point<Pixels>,
        r: f32,
        color: Hsla,
    },
    Rect {
        bounds: Bounds<Pixels>,
        color: Hsla,
    },
}

struct Frame {
    image: Option<(Arc<RenderImage>, Bounds<Pixels>)>,
    ops: Vec<Op>,
}

fn paint_frame(
    frame: &Frame,
    images: &Rc<RefCell<Vec<Arc<RenderImage>>>>,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    // Evict every backdrop frame but the current one from the sprite atlas.
    {
        let mut imgs = images.borrow_mut();
        let keep = frame.image.as_ref().map(|(i, _)| i.id);
        imgs.retain(|img| {
            if Some(img.id) == keep {
                true
            } else {
                let _ = window.drop_image(img.clone());
                false
            }
        });
    }
    if let Some((img, b)) = &frame.image {
        let _ = window.paint_image(*b, Default::default(), img.clone(), 0, false);
    }
    let sf = window.scale_factor();
    for op in &frame.ops {
        match op {
            Op::Glyph { ch, style, at, m, bucket, color } => {
                let path = SharedString::from(format!("cine/{}/{:X}.svg", style.tag(), *ch as u32));
                let b = Bounds::centered_at(*at, size(px(*bucket), px(*bucket)));
                // Transform in device pixels about the sprite centre: p' = c + M·(p − c)
                let (cxd, cyd) = (f32::from(at.x) * sf, f32::from(at.y) * sf);
                let t = TransformationMatrix {
                    rotation_scale: *m,
                    translation: [
                        cxd - (m[0][0] * cxd + m[0][1] * cyd),
                        cyd - (m[1][0] * cxd + m[1][1] * cyd),
                    ],
                };
                let _ = window.paint_svg(b, path, t, *color, cx);
            }
            Op::Line { a, b, width, color } => {
                let mut pb = PathBuilder::stroke(px(*width));
                pb.move_to(*a);
                pb.line_to(*b);
                if let Ok(p) = pb.build() {
                    window.paint_path(p, *color);
                }
            }
            Op::Ring { c, r, width, color } => {
                let mut pb = PathBuilder::stroke(px(*width));
                let n = ((*r * 0.6) as usize).clamp(24, 96);
                for i in 0..=n {
                    let a = i as f32 / n as f32 * std::f32::consts::TAU;
                    let p = point(c.x + px(a.cos() * r), c.y + px(a.sin() * r));
                    if i == 0 {
                        pb.move_to(p);
                    } else {
                        pb.line_to(p);
                    }
                }
                if let Ok(p) = pb.build() {
                    window.paint_path(p, *color);
                }
            }
            Op::Dot { c, r, color } => {
                window.paint_quad(
                    fill(Bounds::centered_at(*c, size(px(r * 2.), px(r * 2.))), *color)
                        .corner_radii(px(*r)),
                );
            }
            Op::Rect { bounds, color } => {
                window.paint_quad(fill(*bounds, *color));
            }
        }
    }
}

/// Colour of a lit letter under the line's text effect (upgraded for high-contrast TikTok edits).
fn fx_color(fx: u32, base: V3, ui: f32, vi: f32, px_w: f32, time: f32, bass: f32, gold: V3) -> V3 {
    let white = [1., 1., 1.];
    match fx {
        1 => {
            // ChromeShine: liquid silver-white with sharp sweeping specular bar
            let shine = ((ui - vi * 1.4) * 0.34 - time * 5.8).sin().max(0.).powi(5);
            mix3(mix3(base, [0.84, 0.89, 0.96], 0.50), white, 0.25 + shine * 0.75)
        }
        3 => mix3(base, [0.42, 0.96, 1.0], 0.65),
        4 => {
            let f = (time * 15. + ui * 0.7).sin() * 0.5 + 0.5;
            mix3(base, mix3([1.0, 0.22, 0.06], [1.0, 0.95, 0.58], 0.40 + f * 0.55), 0.82)
        }
        5 => {
            let sh = (ui * 0.4 + time * 4.2).sin() * 0.5 + 0.5;
            mix3(base, mix3([0.38, 0.88, 1.0], [0.76, 0.60, 1.0], sh), 0.55)
        }
        6 => mix3(base, white, smoothstep(0.35, 0.82, bass) * 0.92),
        7 => {
            let p = (vi * 1.35 - time * 11.5 + ui.floor() * 2.7).sin() * 0.5 + 0.5;
            mix3(base, mix3([0.14, 0.86, 0.48], [0.82, 1.0, 0.92], p.powi(3)), 0.82)
        }
        8 => {
            let g = (ui * 0.25 + time * 4.0).sin() * 0.5 + 0.5;
            mix3(mix3(gold, [0.98, 0.78, 0.28], 0.55), [1.0, 0.98, 0.85], 0.25 + g * 0.75)
        }
        9 => mix3([1.0, 0.34, 0.78], [0.24, 0.94, 1.0], ui / px_w.max(1.)),
        10 => {
            let glint = (ui * 1.1 + vi * 1.7 + time * 6.5).sin().max(0.).powi(5);
            mix3([0.55, 0.92, 1.0], white, 0.42 + glint * 0.58)
        }
        11 => {
            let d = (ui - px_w * 0.5).abs();
            let ring = ((d * 0.55 - time * 10.0).sin() * 0.5 + 0.5).powi(4);
            mix3(base, [1.0, 0.97, 0.78], ring * 0.88)
        }
        12 => mix3(base, [0.98, 0.98, 1.0], 0.68),
        _ => mix3(base, white, 0.28),
    }
}

/// Everything needed to lay out one word's letters.
struct Letter {
    ch: char,
    u: f32,
    /// left / right edge in word units (for the karaoke sweep)
    l: f32,
    r: f32,
}

impl Player {
    fn advance(&mut self, ch: char, serif: bool, window: &mut Window) -> f32 {
        if let Some(a) = self.cinema.adv.get(&(ch, serif)) {
            return *a;
        }
        let ts = window.text_system();
        let font = if serif {
            Font {
                weight: FontWeight::BOLD,
                style: FontStyle::Italic,
                ..gpui::font(CINE_SERIF_FONT)
            }
        } else {
            Font { weight: FontWeight::BLACK, ..gpui::font(CINE_DISPLAY_FONT) }
        };
        let id = ts.resolve_font(&font);
        let a = ts
            .advance(id, px(100.), ch)
            .map(|s| f32::from(s.width) / 100.)
            .unwrap_or(if serif { 0.56 } else { 0.52 });
        let a = if ch == ' ' { a.max(0.26) } else { a.max(0.18) };
        self.cinema.adv.insert((ch, serif), a);
        a
    }

    /// Runs one Cinema frame and turns it into paint ops.
    fn cinema_frame(&mut self, window: &mut Window) -> Option<Frame> {
        let b = self.cinema.bounds.get();
        let bw_px = f32::from(b.size.width);
        let bh_px = f32::from(b.size.height);
        let cols = (bw_px / CELL_W).floor().max(0.) as usize;
        let rows = (bh_px / CELL_H).floor().max(0.) as usize;
        if cols < 24 || rows < 12 {
            return None;
        }

        // High-res square-pixel backdrop size matching canvas aspect ratio (e.g. 480×270).
        let aspect = (bw_px / bh_px.max(1.)).clamp(0.5, 3.0);
        let (bg_w, bg_h) = if aspect >= BACKDROP_MAX_W / BACKDROP_MAX_H {
            let w = BACKDROP_MAX_W.min(bw_px).round().max(64.) as u32;
            let h = (w as f32 / aspect).round().clamp(48., BACKDROP_MAX_H) as u32;
            (w, h)
        } else {
            let h = BACKDROP_MAX_H.min(bh_px).round().max(48.) as u32;
            let w = (h as f32 * aspect).round().clamp(64., BACKDROP_MAX_W) as u32;
            (w, h)
        };

        let pos = self.eng.lyric_position();
        let (u, words, chars, parts, edges, shocks) = {
            let crate::App { cinema, theme, lib, viz, .. } = &mut self.eng;
            let u = cinema.prepare_scene(theme, &lib.effects, pos, viz.bass, viz.phase, cols, rows)?;
            if !cinema.render_backdrop_rgb_sized(&u, bg_w, bg_h, &mut self.cinema.rgb) {
                self.cinema.rgb.clear();
            }
            let s = cinema.scene();
            (
                u,
                s.words.to_vec(),
                s.chars.to_vec(),
                s.parts.to_vec(),
                s.edges.to_vec(),
                s.shocks.to_vec(),
            )
        };

        // Backdrop image (BGRA), stretched smoothly over the EXACT full canvas bounds `b` (no gap!).
        let image = (self.cinema.rgb.len() == (bg_w * bg_h) as usize).then(|| {
            let mut data = Vec::with_capacity((bg_w * bg_h * 4) as usize);
            for c in &self.cinema.rgb {
                data.extend_from_slice(&[
                    (c & 255) as u8,
                    ((c >> 8) & 255) as u8,
                    ((c >> 16) & 255) as u8,
                    255,
                ]);
            }
            image::RgbaImage::from_raw(bg_w, bg_h, data).map(|buf| {
                let img = Arc::new(RenderImage::new(vec![image::Frame::new(buf)]));
                self.cinema.images.borrow_mut().push(img.clone());
                (img, b)
            })
        });
        let image = image.flatten();

        let proj = Proj::new(&u, b);
        let sc = proj.scene_scale();
        let sf = window.scale_factor();
        let time = u.time;
        let bass = u.bass;
        let motion = u.motion;
        let zoom_blur = u.fx_d[2].clamp(0., 1.);
        let impact = u.fx_d[3].clamp(0., 1.);
        let flare = u.fx_e[3].clamp(0., 1.);
        let riser = u.fx_d[1].clamp(0., 1.);
        let gold = v3(u.col_gold);
        let accent = v3(u.col_accent);
        let bright = v3(u.col_bright);
        let bg = v3(u.col_bg);
        let mut ops = Vec::with_capacity(512);

        // Fallback dark-aura ambient glow if wgpu backdrop is unavailable
        if image.is_none() {
            let glow_r = proj.w.min(proj.h) * (0.38 + bass * 0.14);
            let center = point(px(proj.ox + proj.w * 0.5), px(proj.oy + proj.h * 0.5));
            ops.push(Op::Dot { c: center, r: glow_r, color: color(accent, 0.14 + bass * 0.14) });
            ops.push(Op::Dot { c: center, r: glow_r * 0.55, color: color(gold, 0.10 + bass * 0.12) });
        }

        // Words sorted far → near; giant background echo words (prio ≤ 3) render first.
        let mut order: Vec<(f32, usize)> = words
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let z = dot(sub(v3(w.pos_pxw), proj.cam), proj.fwd);
                let prio = (w.wflags >> 8) & 0xFF;
                (if prio <= 3 { 1e9 + z } else { z }, i)
            })
            .collect();
        order.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (back, front): (Vec<_>, Vec<_>) = order.into_iter().partition(|(z, _)| *z >= 1e9);

        for (_, i) in &back {
            self.word_ops(
                &words[*i],
                &chars,
                &proj,
                sf,
                &u,
                [gold, accent, bright, bg],
                window,
                &mut ops,
            );
        }

        // 808 shockwave rings (dual glow + crisp core)
        for s in &shocks {
            let fade = 1. - s.progress;
            if fade > 0.02 {
                let c = mix3(accent, bright, fade * 0.65);
                let center = proj.scene(s.scx, s.scy);
                let r = s.r_scr * sc;
                ops.push(Op::Ring {
                    c: center,
                    r,
                    width: (4.5 + fade * 7.5),
                    color: color(c, fade * 0.24),
                });
                ops.push(Op::Ring {
                    c: center,
                    r,
                    width: 1.6 + fade * 2.8,
                    color: color(mix3(c, [1., 1., 1.], 0.45), fade * 0.85),
                });
            }
        }

        // Wireframe 3D models / tunnel portals / lasers: wide neon aura + crisp core lines
        let mut es: Vec<_> = edges.iter().collect();
        es.sort_by(|a, b| b.depth.total_cmp(&a.depth));
        for e in &es {
            let hi = e.flags & 1 != 0;
            let c = if impact > 0.55 { [0.05, 0.05, 0.06] } else { unpack(e.color_rgb) };
            let (a, bp) = (proj.scene(e.ax, e.ay), proj.scene(e.bx, e.by));
            ops.push(Op::Line {
                a,
                b: bp,
                width: e.thick * sc * 3.8,
                color: color(c, if hi { 0.26 } else { 0.14 }),
            });
        }
        for e in &es {
            let hi = e.flags & 1 != 0;
            let c = if impact > 0.55 {
                [0.02, 0.02, 0.03]
            } else if hi {
                mix3(unpack(e.color_rgb), [1., 1., 1.], 0.38)
            } else {
                unpack(e.color_rgb)
            };
            let (a, bp) = (proj.scene(e.ax, e.ay), proj.scene(e.bx, e.by));
            ops.push(Op::Line {
                a,
                b: bp,
                width: (e.thick * sc * 0.95).max(1.3),
                color: color(c, 0.96),
            });
        }

        // Particles: glowing world symbols & soft bokeh/sparks
        let focal = proj.focal * sc;
        let bar_h = u.letterbox * proj.h * 0.105;
        let (top_y, bot_y) = (proj.oy + bar_h, proj.oy + proj.h - bar_h);
        for p in &parts {
            let c = unpack(p.color_rgb);
            let at = proj.scene(p.sx, p.sy);
            if f32::from(at.y) < top_y || f32::from(at.y) > bot_y {
                continue;
            }
            let alpha = (0.35 + p.life * 0.9).min(1.);
            match char::from_u32(p.glyph).filter(|_| p.glyph != 0) {
                Some(ch) => {
                    let em = (focal * 6.8 / p.depth.max(8.)).clamp(11., 44.);
                    let m = [[em / 100., 0.], [0., em / 100.]];
                    ops.push(glyph_op(ch, GlyphStyle::DisplayGlow, at, scale_m(m, 1.15), sf, color(c, alpha * 0.45)));
                    ops.push(glyph_op(ch, GlyphStyle::DisplayFill, at, m, sf, color(mix3(c, [1., 1., 1.], 0.25), alpha)));
                }
                None => {
                    let r = if p.life > 0.45 { 2.8 } else { 1.7 };
                    ops.push(Op::Dot { c: at, r: r * 3.0, color: color(c, alpha * 0.22) });
                    ops.push(Op::Dot { c: at, r, color: color(mix3(c, [1., 1., 1.], 0.45), alpha) });
                }
            }
        }

        // Crisp vector anime/manga radial speed lines on camera whips, drops, build-ups & impacts!
        let speed_k = ((motion - 0.45) * 0.85)
            .max(zoom_blur * 0.95)
            .max(riser * 0.80)
            .max(impact * 1.15)
            .clamp(0., 1.);
        if speed_k > 0.08 {
            let line_n = 28usize;
            let cx_s = proj.ox + proj.w * 0.5;
            let cy_s = proj.oy + proj.h * 0.5;
            let max_r = (proj.w * 0.5).hypot(proj.h * 0.5) + 12.;
            let tick_seed = (time * 24.) as u32;
            let line_col = if impact > 0.55 {
                [0.03, 0.03, 0.04]
            } else {
                mix3(accent, [1., 1., 1.], 0.62)
            };
            for i in 0..line_n {
                let h1 = hash(i as u32 * 13 + 7, tick_seed);
                if h1 < 1.0 - speed_k * 0.88 {
                    continue;
                }
                let ang = (i as f32 / line_n as f32) * std::f32::consts::TAU
                    + (hash(i as u32, tick_seed ^ 0x55) - 0.5) * 0.14;
                let inner_f = 0.54 + hash(i as u32 + 99, tick_seed) * 0.26 - speed_k * 0.16;
                let r0 = max_r * inner_f.clamp(0.32, 0.88);
                let (ca, sa) = (ang.cos(), ang.sin());
                let a = point(px(cx_s + ca * r0), px(cy_s + sa * r0));
                let bp = point(px(cx_s + ca * max_r), px(cy_s + sa * max_r));
                let w = 1.0 + hash(i as u32 + 31, tick_seed) * 2.2 * speed_k;
                ops.push(Op::Line {
                    a,
                    b: bp,
                    width: w,
                    color: color(line_col, (0.28 + speed_k * 0.52).min(0.85)),
                });
            }
        }

        // Foreground hero kinetic typography (Deep Glow + 3D extrusion + black stroke + RGB split!)
        for (_, i) in &front {
            self.word_ops(
                &words[*i],
                &chars,
                &proj,
                sf,
                &u,
                [gold, accent, bright, bg],
                window,
                &mut ops,
            );
        }

        // Anamorphic horizontal cinema lens flare slicing across the active focal point on hits!
        if flare > 0.06 && impact < 0.5 {
            let fy = proj.oy + (u.fx_a[1] * proj.sy_px).clamp(bar_h + 20., proj.h - bar_h - 20.);
            let fx_c = proj.ox + (u.fx_a[0] * proj.sx_px).clamp(40., proj.w - 40.);
            let streak_w = proj.w * (0.45 + flare * 0.55);
            let flare_c = mix3(accent, [1., 1., 1.], 0.55);
            // Soft outer horizontal beam
            ops.push(Op::Rect {
                bounds: Bounds::centered_at(point(px(fx_c), px(fy)), size(px(streak_w), px(10. + flare * 16.))),
                color: color(flare_c, flare * 0.13),
            });
            // Razor-hot white inner laser streak
            ops.push(Op::Rect {
                bounds: Bounds::centered_at(point(px(fx_c), px(fy)), size(px(streak_w * 0.82), px(2.0 + flare * 2.5))),
                color: color([1., 1., 1.], flare * 0.55),
            });
            // Hot core bloom diamond
            ops.push(Op::Dot {
                c: point(px(fx_c), px(fy)),
                r: 14. + flare * 24.,
                color: color(flare_c, flare * 0.22),
            });
        }

        // Subtle screen-wide white/aura exposure flash pulse right on heavy cuts (keeps text electric!)
        let flash = u.cut_flash.clamp(0., 1.);
        if flash > 0.14 && impact < 0.45 {
            let fc = mix3([1., 1., 1.], accent, 0.20);
            ops.push(Op::Rect {
                bounds: b,
                color: color(fc, (flash - 0.14) * 0.22),
            });
        }

        // Razor-sharp jet-black 2.39:1 cinema letterbox bars painted ON TOP of the entire edit!
        if bar_h > 1.0 {
            let black = hsla(0., 0., 0., 1.);
            ops.push(Op::Rect {
                bounds: Bounds::new(b.origin, size(b.size.width, px(bar_h))),
                color: black,
            });
            ops.push(Op::Rect {
                bounds: Bounds::new(
                    point(b.origin.x, b.origin.y + b.size.height - px(bar_h)),
                    size(b.size.width, px(bar_h)),
                ),
                color: black,
            });
            // Subtle razor hairline along inner cinema bar edges (gives that crisp luxury edit frame!)
            let rim = color(mix3(accent, [1., 1., 1.], 0.45), 0.16 + bass * 0.18);
            ops.push(Op::Rect {
                bounds: Bounds::new(point(b.origin.x, b.origin.y + px(bar_h)), size(b.size.width, px(1.))),
                color: rim,
            });
            ops.push(Op::Rect {
                bounds: Bounds::new(
                    point(b.origin.x, b.origin.y + b.size.height - px(bar_h) - px(1.)),
                    size(b.size.width, px(1.)),
                ),
                color: rim,
            });
        }

        // Minimalist edit viewfinder corner L-brackets just inside the widescreen frame
        let pad = 18.0f32;
        let arm = 14.0f32;
        let thick = 1.5f32;
        let vc = hsla(0., 0., 1., 0.26 + bass * 0.18);
        let (x0, x1) = (proj.ox + pad, proj.ox + proj.w - pad);
        let (y0, y1) = (proj.oy + bar_h + pad, proj.oy + proj.h - bar_h - pad);
        if y1 - y0 > 80. && x1 - x0 > 120. {
            // Top-left
            ops.push(Op::Rect { bounds: Bounds::new(point(px(x0), px(y0)), size(px(arm), px(thick))), color: vc });
            ops.push(Op::Rect { bounds: Bounds::new(point(px(x0), px(y0)), size(px(thick), px(arm))), color: vc });
            // Top-right
            ops.push(Op::Rect { bounds: Bounds::new(point(px(x1 - arm), px(y0)), size(px(arm), px(thick))), color: vc });
            ops.push(Op::Rect { bounds: Bounds::new(point(px(x1 - thick), px(y0)), size(px(thick), px(arm))), color: vc });
            // Bottom-left
            ops.push(Op::Rect { bounds: Bounds::new(point(px(x0), px(y1 - thick)), size(px(arm), px(thick))), color: vc });
            ops.push(Op::Rect { bounds: Bounds::new(point(px(x0), px(y1 - arm)), size(px(thick), px(arm))), color: vc });
            // Bottom-right
            ops.push(Op::Rect { bounds: Bounds::new(point(px(x1 - arm), px(y1 - thick)), size(px(arm), px(thick))), color: vc });
            ops.push(Op::Rect { bounds: Bounds::new(point(px(x1 - thick), px(y1 - arm)), size(px(thick), px(arm))), color: vc });
        }

        Some(Frame { image, ops })
    }

    /// Lays out one engine word as high-impact TikTok typography with Deep Glow, stroke,
    /// 3D extrusion, RGB chromatic split & impact-frame inversion.
    #[allow(clippy::too_many_arguments)]
    fn word_ops(
        &mut self,
        w: &GpuWord,
        chars: &[char],
        proj: &Proj,
        sf: f32,
        u: &GpuUniforms,
        pal: [V3; 4],
        window: &mut Window,
        ops: &mut Vec<Op>,
    ) {
        let [gold, accent, bright, bg] = pal;
        let time = u.time;
        let bass = u.bass;
        let impact = u.fx_d[3].clamp(0., 1.);
        let motion = u.motion;
        let off = w.char_offset as usize;
        let Some(text) = chars.get(off..off + w.char_len as usize) else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let cleaned: Vec<char>;
        let text: &[char] = if self.eng.lib.censor {
            cleaned = self.clean(text.iter().collect()).chars().collect();
            &cleaned
        } else {
            text
        };
        let p = v3(w.pos_pxw);
        let px_w = w.pos_pxw[3];
        let (r, d, nrm) = (v3(w.right_sung), v3(w.down_exp), v3(w.norm_wave));
        let (rl, dl) = (dot(r, r), dot(d, d));
        if rl < 1e-8 || dl < 1e-8 {
            return;
        }
        // World vector per word unit along u / v
        let (ru, du) = (mul(r, 1. / rl), mul(d, 1. / dl));
        let cut = w.right_sung[3];
        let et = w.down_exp[3].clamp(0., 1.);
        let wave = w.norm_wave[3];
        let prio = (w.wflags >> 8) & 0xFF;
        let singing = w.wflags & 2 != 0;
        let glitch = w.wflags & 4 != 0;
        let extrude = w.wflags & 16 == 0;
        let is_adlib = w.wflags & 32 != 0;
        let is_punch = w.wflags & 64 != 0;
        let is_held = w.wflags & 128 != 0;
        let is_echo = prio <= 3;
        let lit = unpack(w.fg_lit);
        let unsung = unpack(w.fg_unsung);
        let fx = w.text_fx;

        // Editorial dark-aura contrast: adlibs & sustained melodic words render in italic serif;
        // hero lyrics & punch words slam in ultra-bold condensed Impact!
        let use_serif = !is_echo && !is_punch && (is_adlib || is_held);
        let layer_a = if is_echo { 0.42 } else { 1.0 };

        // Proportional layout centered in the engine's word box (with sleek tight TikTok tracking!)
        let advs: Vec<f32> = text.iter().map(|&c| self.advance(c, use_serif, window)).collect();
        let total: f32 = advs.iter().sum();
        let mut em = if is_punch { LETTER_EM * 1.08 } else { LETTER_EM };
        if total * em > px_w * 1.16 {
            em = px_w * 1.16 / total.max(0.01);
        }
        let mut x = (px_w - total * em) * 0.5;
        let letters: Vec<Letter> = text
            .iter()
            .zip(&advs)
            .map(|(&ch, &a)| {
                let l = x;
                x += a * em;
                Letter { ch, u: l + a * em * 0.5, l, r: x }
            })
            .collect();

        let world = |u_: f32, v_: f32| add(p, add(mul(ru, u_ - px_w * 0.5), mul(du, v_ - 3.5)));
        let back = mul(nrm, -2.8);
        let half_w = px_w * 0.5;

        let (fill_st, stroke_st, glow_st) = if is_echo {
            let st = if fx == 3 { GlyphStyle::DisplayOutline } else { GlyphStyle::DisplayFill };
            (st, GlyphStyle::DisplayStroke, GlyphStyle::DisplayGlow)
        } else if use_serif {
            (GlyphStyle::SerifFill, GlyphStyle::SerifStroke, GlyphStyle::SerifGlow)
        } else if fx == 3 {
            (GlyphStyle::DisplayOutline, GlyphStyle::DisplayStroke, GlyphStyle::DisplayGlow)
        } else {
            (GlyphStyle::DisplayFill, GlyphStyle::DisplayStroke, GlyphStyle::DisplayGlow)
        };

        for (i, lt) in letters.iter().enumerate() {
            if lt.ch == ' ' {
                continue;
            }
            let (mut uc, mut vc) = (lt.u, 3.5f32);
            let mut spin = 0.0f32;
            let mut grow = 1.0f32;
            let mut alpha = layer_a;

            // Line explosion: shards fly outward and fade
            if et > 0.001 {
                let h1 = hash(w.seed, i as u32 * 3 + 1);
                let h2 = hash(w.seed, i as u32 * 3 + 2);
                let h3 = hash(w.seed, i as u32 * 3 + 3);
                if h3 < et * 0.86 - 0.1 {
                    continue;
                }
                let k = 1. + et * 2.15;
                uc = half_w + (uc - half_w + (h1 - 0.5) * et * 8.5) * k;
                vc = 3.5 + (vc - 3.5 + (h2 - 0.5) * et * 7.0) * k + et * et * 7.5;
                spin = (h1 - 0.5) * et * 3.0;
                grow = 1. + et * 0.6;
                alpha = 1. - et * 0.72;
            }
            match fx {
                2 => {
                    let h = hash(w.seed ^ i as u32, (time * 14.) as u32);
                    if h > 0.78 && bass > 0.32 {
                        uc += (h - 0.89) * 4.5 * bass;
                    }
                }
                5 => {
                    uc += (vc * 0.9 + time * 4.).sin() * 0.32;
                    vc += (uc * 0.35 - time * 3.4).cos() * 0.26;
                }
                _ => {}
            }
            if wave > 0.01 {
                vc += (i as f32 * 1.15 - time * 16.).sin() * wave;
            }

            // Screen placement: centre + local 3D axes (one word unit along u / v)
            let c3 = world(uc, vc);
            let (Some(c), Some(ux), Some(vy)) = (
                proj.project(c3),
                proj.project(world(uc + 1., vc)),
                proj.project(world(uc, vc + 1.)),
            ) else {
                continue;
            };
            let (mut ax, mut ay) = ([ux.0 - c.0, ux.1 - c.1], [vy.0 - c.0, vy.1 - c.1]);
            if spin != 0. {
                let (s, co) = spin.sin_cos();
                ax = [ax[0] * co - ax[1] * s, ax[0] * s + ax[1] * co];
                ay = [ay[0] * co - ay[1] * s, ay[0] * s + ay[1] * co];
            }
            let k = em * grow / 100.;
            let m = [[ax[0] * k, ay[0] * k], [ax[1] * k, ay[1] * k]];
            let at = point(px(c.0), px(c.1));

            // Karaoke sweep fills each letter as the voice crosses it
            let fill_t = if !singing {
                1.
            } else {
                ((cut - lt.l) / (lt.r - lt.l).max(0.01)).clamp(0., 1.)
            };
            let lit_c = if et > 0.001 {
                mix3(
                    mix3(bright, gold, (et * 2.).min(1.)),
                    accent,
                    ((et - 0.35) * 1.5).clamp(0., 1.),
                )
            } else {
                fx_color(fx, lit, uc, vc, px_w, time, bass, gold)
            };
            let mut face_col = mix3(unsung, lit_c, fill_t);

            // Glow aura color keyed to FX / punch / accent
            let glow_col = if is_punch {
                mix3(accent, gold, 0.45)
            } else if fx == 4 {
                [1.0, 0.32, 0.08]
            } else if fx == 7 {
                [0.12, 0.95, 0.52]
            } else if fx == 8 {
                [1.0, 0.76, 0.22]
            } else if fx == 9 {
                [1.0, 0.24, 0.80]
            } else if fx == 10 {
                [0.35, 0.88, 1.0]
            } else {
                mix3(accent, lit_c, 0.40)
            };

            // ── GIANT BACKGROUND ECHO WORD: sleek translucent outline + soft aura ──
            if is_echo {
                if impact < 0.55 {
                    ops.push(glyph_op(
                        lt.ch,
                        glow_st,
                        at,
                        scale_m(m, 1.06),
                        sf,
                        color(accent, (0.22 + bass * 0.16) * alpha),
                    ));
                }
                let echo_c = if impact > 0.55 { [0.08, 0.08, 0.10] } else { face_col };
                ops.push(glyph_op(lt.ch, fill_st, at, m, sf, color(echo_c, alpha)));
                continue;
            }

            // ── IMPACT FRAME OVERRIDE: stark B&W high-contrast manga shock! ──
            let in_impact = impact > 0.52;
            if in_impact {
                face_col = [0.02, 0.02, 0.03];
            }

            // 1. TRUE AFTER EFFECTS DEEP GLOW (dual-radius Gaussian bloom halo!)
            if fill_t > 0.15 && !in_impact {
                let glow_boost = if is_punch { 1.35 } else if singing { 1.15 } else { 0.85 };
                let wide_a = ((0.30 + bass * 0.34) * glow_boost * fill_t * alpha).min(0.88);
                let tight_a = ((0.42 + bass * 0.28) * glow_boost * fill_t * alpha).min(0.92);
                // Wide saturated aura bloom
                ops.push(glyph_op(
                    lt.ch,
                    glow_st,
                    at,
                    scale_m(m, if is_punch { 1.24 } else { 1.16 }),
                    sf,
                    color(glow_col, wide_a),
                ));
                // Tight hot core bloom
                ops.push(glyph_op(
                    lt.ch,
                    glow_st,
                    at,
                    scale_m(m, 1.04),
                    sf,
                    color(mix3(glow_col, [1., 1., 1.], 0.55), tight_a),
                ));
            } else if in_impact {
                // Blinding white halo around pure ink-black impact letters
                ops.push(glyph_op(
                    lt.ch,
                    glow_st,
                    at,
                    scale_m(m, 1.14),
                    sf,
                    color([1., 1., 1.], 0.85 * alpha),
                ));
            }

            // 2. Sculpted 3D extruded depth block stepping back along the word's normal
            if extrude && et < 0.5 && !in_impact {
                if let Some(bk) = proj.project(add(c3, back)) {
                    let ext = mix3([0.02, 0.02, 0.04], mix3(bg, glow_col, 0.35), 0.45);
                    for s in (1..=4).rev() {
                        let f = s as f32 / 4.;
                        let q = point(px(c.0 + (bk.0 - c.0) * f), px(c.1 + (bk.1 - c.1) * f));
                        ops.push(glyph_op(
                            lt.ch,
                            fill_st,
                            q,
                            m,
                            sf,
                            color(mix3(ext, [0., 0., 0.], f * 0.55), 0.92 * alpha),
                        ));
                    }
                }
            }

            // 3. Hard cinema drop shadow + thick jet-black stroke backing (razor readability!)
            let sh = point(at.x + px(3.0), at.y + px(4.5));
            ops.push(glyph_op(
                lt.ch,
                fill_st,
                sh,
                scale_m(m, 1.03),
                sf,
                color(if in_impact { [1., 1., 1.] } else { [0., 0., 0.] }, 0.62 * alpha),
            ));
            if fx != 3 {
                ops.push(glyph_op(
                    lt.ch,
                    stroke_st,
                    at,
                    m,
                    sf,
                    color(if in_impact { [1., 1., 1.] } else { [0.01, 0.01, 0.02] }, 0.92 * alpha),
                ));
            }

            // 4. ShadowEcho trailing ghost
            if fx == 12 && fill_t > 0.4 && !in_impact {
                if let Some(g) = proj.project(world(uc - 1.6, vc - 1.0)) {
                    ops.push(glyph_op(
                        lt.ch,
                        fill_st,
                        point(px(g.0), px(g.1)),
                        m,
                        sf,
                        color(mul(mix3(accent, gold, 0.45), 0.72), 0.75 * alpha),
                    ));
                }
            }

            // 5. Aggressive TikTok RGB Chromatic Aberration Split on punches, kicks & whips!
            let do_rgb = !in_impact
                && fill_t > 0.05
                && (glitch || (is_punch && bass > 0.36) || motion > 0.72 || bass > 0.68);
            if do_rgb {
                let g_off = ((bass * 0.95 + motion * 0.35 + if glitch { 0.55 } else { 0.15 }).min(1.65))
                    * if is_punch { 1.15 } else { 0.85 };
                for (du_, dv_, col) in [
                    (g_off, -g_off * 0.18, [0.05, 0.95, 1.0]),
                    (-g_off, g_off * 0.18, [1.0, 0.12, 0.38]),
                ] {
                    if let Some(g) = proj.project(world(uc + du_, vc + dv_)) {
                        ops.push(glyph_op(
                            lt.ch,
                            fill_st,
                            point(px(g.0), px(g.1)),
                            m,
                            sf,
                            color(col, 0.78 * alpha),
                        ));
                    }
                }
            }

            // 6. Crisp bright core front face!
            ops.push(glyph_op(lt.ch, fill_st, at, m, sf, color(face_col, alpha)));
        }
    }
}

fn scale_m(m: [[f32; 2]; 2], s: f32) -> [[f32; 2]; 2] {
    [[m[0][0] * s, m[0][1] * s], [m[1][0] * s, m[1][1] * s]]
}

/// A glyph sprite op. `m` maps em-box units (100 per em) to screen pixels; the sprite is
/// rasterised at the smallest cached size that keeps it sharp.
fn glyph_op(
    ch: char,
    style: GlyphStyle,
    at: Point<Pixels>,
    m: [[f32; 2]; 2],
    sf: f32,
    color: Hsla,
) -> Op {
    // Screen size of the sprite box in device px
    let sx = (m[0][0].hypot(m[1][0])).max(m[0][1].hypot(m[1][1])) * SPRITE_BOX * sf;
    let dev = BUCKETS
        .iter()
        .copied()
        .find(|b| *b >= sx)
        .unwrap_or(BUCKETS[BUCKETS.len() - 1]);
    let bucket = dev / sf;
    // Sprite px → screen px
    let k = SPRITE_BOX / bucket;
    Op::Glyph { ch, style, at, m: scale_m(m, k), bucket, color }
}

/// Formats playback seconds into a sleek cinema edit timecode (`MM:SS:FF` at 30fps).
fn format_timecode(sec: f64) -> String {
    let s = sec.max(0.0);
    let mins = (s / 60.0).floor() as u64;
    let secs = (s % 60.0).floor() as u64;
    let frames = ((s.fract()) * 30.0).floor() as u64;
    format!("{mins:02}:{secs:02}:{frames:02}")
}

impl Player {
    pub(super) fn render_cinema(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let has_lyrics = !self.eng.lrc_lines.is_empty();
        let playing = self.eng.player.current_file.is_some();
        let hud = self.eng.cinema.show_hud;

        let title = self
            .eng
            .current_track_entry()
            .map(|e| {
                if e.artist.is_empty() {
                    e.title.clone()
                } else {
                    format!("{} — {}", e.title, e.artist)
                }
            })
            .unwrap_or_else(|| "Cinema".into());
        let (sync_label, sync_c) = match &self.eng.player.current_file {
            Some(f) if has_lyrics => {
                if self.eng.lrc_lines.iter().any(|l| l.aligned) {
                    ("SYNCED", accent_h())
                } else if self.eng.aligner.is_pending(f) {
                    ("SYNCING…", gold())
                } else if self.eng.lrc_lines.iter().any(|l| l.audio_matched) {
                    ("AUDIO-SYNC", accent_h())
                } else {
                    ("ESTIMATED", text3())
                }
            }
            _ => ("", text3()),
        };

        let exit = soft_button("cine-exit", Some("chevron-left"), "Exit")
            .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::Home, cx)));

        let body: AnyElement = if !has_lyrics {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .child(icon("film").size(px(44.)).text_color(text3()))
                .child(
                    div()
                        .font_family(FONT_DISPLAY)
                        .text_size(px(22.))
                        .font_weight(FontWeight::BOLD)
                        .child(if playing {
                            "No synced lyrics for this song"
                        } else {
                            "Cinema Kinetic Lyrics"
                        }),
                )
                .child(div().text_size(px(13.)).text_color(text2()).child(if playing {
                    "Cinema needs time-synced lyrics. Try Re-sync from the playback menu, or pick another song."
                } else {
                    "Play a song with synced lyrics and the lyrics become a music video."
                }))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .pt(px(8.))
                        .child(exit)
                        .child(
                            soft_button("cine-viz", Some("sliders"), "Visualizer").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.act(ButtonAction::OpenVisualizer, cx)
                                }),
                            ),
                        ),
                )
                .into_any_element()
        } else {
            let frame = self.cinema_frame(window);
            let images = self.cinema.images.clone();
            let probe = self.cinema.bounds.clone();
            let pos = self.eng.lyric_position();
            let tc = format_timecode(pos);
            let bpm_tag = self
                .eng
                .cinema
                .hyper
                .as_ref()
                .map(|p| format!("{} BPM", p.bpm.round() as u32))
                .unwrap_or_default();
            let sec_tag = self
                .eng
                .cinema
                .hyper_now()
                .map(|(s, _)| s.to_ascii_uppercase())
                .unwrap_or_default();
            let rec_on = ((pos * 2.0) as i64) % 2 == 0;

            let surface = div()
                .relative()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .bg(gpui::rgb(0x000000))
                .child(bounds_probe(probe))
                .when_some(frame, |d, fr| {
                    d.child(
                        canvas(|_, _, _| (), move |_, _, window, cx| {
                            paint_frame(&fr, &images, window, cx)
                        })
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                });

            // Floating minimal dark-glass HUD layered cleanly over the top letterbox bar
            let top = hud.then(|| {
                let mood = self.eng.cinema.active_mood.label();
                let backdrops = self.eng.lib.effects.edit_backdrops;
                let sec = self
                    .eng
                    .cinema
                    .hyper_now()
                    .map(|(s, _)| format!("⚡ {s} · "))
                    .unwrap_or_default();
                let amb = self
                    .eng
                    .cinema
                    .active_ambient
                    .map(|a| format!("{} · ", a.label()))
                    .unwrap_or_default();
                let model = self
                    .eng
                    .cinema
                    .active_model_name
                    .clone()
                    .unwrap_or_else(|| "Aura Stage".into());
                let info = format!(
                    "{sec}{amb}{model} · {} · {}°",
                    self.eng.cinema.active_fx.label(),
                    self.eng.cinema.angle_degrees()
                );
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(42.))
                    .px(px(14.))
                    .bg(hsla(0., 0., 0., 0.58))
                    .child(exit)
                    .child(
                        chip(
                            "cine-cam",
                            SharedString::from(format!("Camera: {}", self.eng.cinema.auto_vibe_name)),
                            true,
                        )
                        .on_click(
                            cx.listener(|this, _, _, cx| {
                                this.act(ButtonAction::CycleCinemaStyle, cx)
                            }),
                        ),
                    )
                    .child(
                        chip(
                            "cine-bg",
                            SharedString::from(format!(
                                "{}: {mood}",
                                if backdrops { "Scene" } else { "Aura Shader" }
                            )),
                            backdrops,
                        )
                        .on_click(
                            cx.listener(|this, _, _, cx| {
                                this.act(ButtonAction::ToggleEditBackdrops, cx)
                            }),
                        ),
                    )
                    .child(
                        chip("cine-hyper", "Hyper-Analyze", self.eng.show_hyper_info).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.act(ButtonAction::ToggleHyperInfo, cx)
                            }),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(FONT_MONO)
                            .text_size(px(11.))
                            .text_color(hsla(0., 0., 0.72, 0.85))
                            .text_right()
                            .child(SharedString::from(info)),
                    )
                    .child(icon_button("cine-hud", "eye", 14., text2()).on_click(cx.listener(
                        |this, _, _, cx| this.act(ButtonAction::ToggleCinemaHud, cx),
                    )))
            });

            // Floating minimal edit status strip over the bottom letterbox bar
            let bottom = hud.then(|| {
                let line = self
                    .eng
                    .lrc_lines
                    .iter()
                    .rposition(|l| l.time_sec <= pos)
                    .map(|i| self.eng.lrc_lines[i].text.clone())
                    .unwrap_or_default();
                let line = self.clean(line);
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .h(px(36.))
                    .px(px(16.))
                    .bg(hsla(0., 0., 0., 0.58))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .font_family(FONT_MONO)
                            .text_size(px(11.))
                            .child(
                                div()
                                    .size(px(6.))
                                    .rounded_full()
                                    .bg(if rec_on {
                                        gpui::rgb(0xff1e42)
                                    } else {
                                        gpui::rgb(0x4a0c16)
                                    }),
                            )
                            .child(
                                div()
                                    .text_color(hsla(0., 0., 0.92, 0.9))
                                    .child(SharedString::from(tc.clone())),
                            ),
                    )
                    .when(!sec_tag.is_empty(), |d| {
                        d.child(
                            div()
                                .font_family(FONT_MONO)
                                .text_size(px(10.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(accent_h())
                                .child(SharedString::from(sec_tag.clone())),
                        )
                    })
                    .when(!bpm_tag.is_empty(), |d| {
                        d.child(
                            div()
                                .font_family(FONT_MONO)
                                .text_size(px(10.5))
                                .text_color(hsla(0., 0., 0.65, 0.85))
                                .child(SharedString::from(bpm_tag.clone())),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(hsla(0., 0., 0.94, 0.95))
                            .child(SharedString::from(title.clone())),
                    )
                    .when(!sync_label.is_empty(), |d| {
                        d.child(
                            div()
                                .font_family(FONT_MONO)
                                .text_size(px(10.5))
                                .text_color(sync_c)
                                .child(sync_label),
                        )
                    })
                    .child(
                        div()
                            .max_w(px(340.))
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(hsla(0., 0., 0.70, 0.85))
                            .child(SharedString::from(line)),
                    )
                    .child(
                        div()
                            .font_family(FONT_MONO)
                            .text_size(px(10.5))
                            .text_color(hsla(0., 0., 0.50, 0.85))
                            .child("C cam · I scene · H HUD · Esc"),
                    )
            });

            // Even with HUD hidden, show a tiny ultra-clean camcorder REC timecode stamp in the top-left bar
            let clean_stamp = (!hud).then(|| {
                div()
                    .absolute()
                    .top(px(10.))
                    .left(px(16.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .font_family(FONT_MONO)
                    .text_size(px(10.5))
                    .child(
                        div()
                            .size(px(6.))
                            .rounded_full()
                            .bg(if rec_on {
                                gpui::rgb(0xff1e42)
                            } else {
                                gpui::rgb(0x4a0c16)
                            }),
                    )
                    .child(
                        div()
                            .text_color(hsla(0., 0., 0.86, 0.72))
                            .child(SharedString::from(if bpm_tag.is_empty() {
                                tc
                            } else {
                                format!("{tc}  ·  {bpm_tag}")
                            })),
                    )
            });

            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(surface)
                .children(top)
                .children(bottom)
                .children(clean_stamp)
                .when(!hud, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(6.))
                            .right(px(10.))
                            .child(
                                icon_button("cine-hud-on", "eye", 14., hsla(0., 0., 1., 0.45))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.act(ButtonAction::ToggleCinemaHud, cx)
                                    })),
                            ),
                    )
                })
                .into_any_element()
        };

        div()
            .id("cinema")
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(gpui::rgb(0x000000))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_tiktok_glyph_svg_styles_generate_valid_xml() {
        for tag in ["f", "o", "s", "g", "i", "is", "ig"] {
            let bytes = glyph_svg(&format!("cine/{tag}/41.svg")).expect("valid svg");
            let s = std::str::from_utf8(&bytes).unwrap();
            assert!(s.starts_with("<svg ") && s.ends_with("</svg>"), "bad svg for {tag}: {s}");
            assert!(s.contains("&#x41;"), "missing glyph entity for {tag}");
        }
        // Control characters must be rejected cleanly
        assert!(glyph_svg("cine/f/0A.svg").is_none());
    }
}
