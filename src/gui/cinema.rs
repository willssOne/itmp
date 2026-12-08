//! Cinema kinetic lyrics inside the app window, drawn natively.
//!
//! The Cinema engine still runs the camera, the choreography and the Hyper-Analyze edit
//! (`Cinema::prepare_scene`), and its GPU shader still renders the moody backdrop, but in
//! true colour, as a small image the GPU scales up smoothly. Everything on top is painted
//! here with real vector graphics instead of terminal characters:
//!
//! * every lyric letter is a real font glyph (SVG sprite), placed and oriented with the
//!   same 3D camera projection the shader uses, so words tilt, spin, shrink into the
//!   distance and mirror when the camera orbits behind them;
//! * extruded depth, drop shadows, karaoke fill, RGB glitch ghosts, explosions and the
//!   per-line text effects (chrome, neon, fire, gold, …);
//! * particles are real symbols (♥ ♪ $ ★ …) or soft sparks, wireframe models are
//!   anti-aliased lines, 808 shockwaves are rings.

use std::{cell::Cell, cell::RefCell, collections::HashMap, rc::Rc, sync::Arc};

use gpui::{
    canvas, div, fill, hsla, point, prelude::*, px, size, AnyElement, Bounds, Context, Font, FontWeight,
    Hsla, PathBuilder, Pixels, Point, RenderImage, Rgba, SharedString, TransformationMatrix, Window,
};

use super::{bar::bounds_probe, style::*, Player};
use crate::cinema_gpu::{GpuUniforms, GpuWord};
use crate::ButtonAction;

/// Shader grid cell in logical pixels. Every cell is 2×4 square scene pixels, so one scene
/// pixel is `SCENE_PX` logical pixels.
const CELL_W: f32 = 5.;
const CELL_H: f32 = 10.;
const SCENE_PX: f32 = CELL_W / 2.;

/// Font for the lyric letters (measured with GPUI, rasterised by the SVG renderer).
#[cfg(target_os = "windows")]
const CINE_FONT: &str = "Segoe UI";
#[cfg(target_os = "macos")]
const CINE_FONT: &str = "Helvetica Neue";
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const CINE_FONT: &str = "DejaVu Sans";

/// Font stack inside the generated glyph SVGs.
const SVG_FONTS: &str = "'Segoe UI Black','Segoe UI','Arial Black','Helvetica Neue','DejaVu Sans',sans-serif";

/// Em box of a glyph sprite, in SVG units (the em is 100).
const SPRITE_BOX: f32 = 140.;
/// Letter size in word units (a word is 7 units tall in the engine's layout).
const LETTER_EM: f32 = 10.;

/// Raster sizes (device px) a glyph sprite can be cached at. Sprites are scaled from the
/// nearest size up, so the glyph atlas holds a handful of sizes per character instead of
/// one per animation frame.
const BUCKETS: [f32; 11] = [16., 24., 32., 48., 64., 96., 128., 192., 256., 320., 384.];

/// SVG for one glyph sprite (`cine/f/<hex>.svg` filled, `cine/o/<hex>.svg` outlined).
pub fn glyph_svg(path: &str) -> Option<Vec<u8>> {
    let rest = path.strip_prefix("cine/")?;
    let (style, hex) = rest.split_once('/')?;
    let code = u32::from_str_radix(hex.strip_suffix(".svg")?, 16).ok()?;
    let ch = char::from_u32(code)?;
    let paint = if style == "o" { r##"fill="none" stroke="#000" stroke-width="7" stroke-linejoin="round""## } else { r##"fill="#000""## };
    let b = SPRITE_BOX;
    Some(
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{b}" height="{b}" viewBox="0 0 {b} {b}"><text x="{x}" y="{y}" text-anchor="middle" font-family="{SVG_FONTS}" font-weight="900" font-size="100" {paint}>&#x{code:X};</text></svg>"#,
            x = b / 2.,
            y = b / 2. + 36.,
        )
        .into_bytes(),
    )
    .filter(|_| !ch.is_control())
}

pub struct Surface {
    bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Advance widths per character, in ems
    adv: HashMap<char, f32>,
    rgb: Vec<u32>,
    /// Backdrop images handed to the painter; all but the newest get evicted from the atlas
    images: Rc<RefCell<Vec<Arc<RenderImage>>>>,
}

impl Surface {
    pub fn new() -> Self {
        Self { bounds: Rc::new(Cell::new(Bounds::default())), adv: HashMap::new(), rgb: Vec::new(), images: Rc::new(RefCell::new(Vec::new())) }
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
    Hsla::from(Rgba { r: c[0].clamp(0., 1.), g: c[1].clamp(0., 1.), b: c[2].clamp(0., 1.), a: a.clamp(0., 1.) })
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

/// The engine's camera projection, mapped onto the canvas (logical px).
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
}

impl Proj {
    fn new(u: &GpuUniforms, origin: Point<Pixels>) -> Self {
        let (pw, ph) = ((u.cols * 2) as f32, (u.rows * 4) as f32);
        Self {
            cam: v3(u.cam_pos),
            right: v3(u.cam_right),
            down: v3(u.cam_up),
            fwd: v3(u.cam_fwd),
            focal: u.fov_scale * pw.min(ph) * 0.5,
            cx: pw * 0.5,
            cy: ph * 0.5,
            ox: f32::from(origin.x),
            oy: f32::from(origin.y),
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
        Some((self.ox + sx * SCENE_PX, self.oy + sy * SCENE_PX, z))
    }
    /// Scene-pixel point (as the engine stores particles / edges) → screen
    fn scene(&self, x: f32, y: f32) -> Point<Pixels> {
        point(px(self.ox + x * SCENE_PX), px(self.oy + y * SCENE_PX))
    }
}

/// One thing to paint, in back-to-front order.
enum Op {
    /// A glyph sprite centred at `at`; `m` maps sprite pixels to screen pixels (it carries
    /// rotation, scale, perspective shear and mirroring).
    Glyph { ch: char, outline: bool, at: Point<Pixels>, m: [[f32; 2]; 2], bucket: f32, color: Hsla },
    Line { a: Point<Pixels>, b: Point<Pixels>, width: f32, color: Hsla },
    Ring { c: Point<Pixels>, r: f32, width: f32, color: Hsla },
    Dot { c: Point<Pixels>, r: f32, color: Hsla },
}

struct Frame {
    image: Option<(Arc<RenderImage>, Bounds<Pixels>)>,
    ops: Vec<Op>,
}

fn paint_frame(frame: &Frame, images: &Rc<RefCell<Vec<Arc<RenderImage>>>>, window: &mut Window, cx: &mut gpui::App) {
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
            Op::Glyph { ch, outline, at, m, bucket, color } => {
                let path = SharedString::from(format!("cine/{}/{:X}.svg", if *outline { "o" } else { "f" }, *ch as u32));
                let b = Bounds::centered_at(*at, size(px(*bucket), px(*bucket)));
                // Transform in device pixels about the sprite centre: p' = c + M·(p − c)
                let (cxd, cyd) = (f32::from(at.x) * sf, f32::from(at.y) * sf);
                let t = TransformationMatrix {
                    rotation_scale: *m,
                    translation: [cxd - (m[0][0] * cxd + m[0][1] * cyd), cyd - (m[1][0] * cxd + m[1][1] * cyd)],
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
                window.paint_quad(fill(Bounds::centered_at(*c, size(px(r * 2.), px(r * 2.))), *color).corner_radii(px(*r)));
            }
        }
    }
}

/// Colour of a lit letter under the line's text effect (mirrors the shader's TextFX).
fn fx_color(fx: u32, base: V3, ui: f32, vi: f32, px_w: f32, time: f32, bass: f32, gold: V3) -> V3 {
    let white = [1., 1., 1.];
    match fx {
        1 => {
            let shine = ((ui - vi * 1.4) * 0.34 - time * 5.2).sin().max(0.).powi(6);
            mix3(mix3(base, gold, 0.35), white, shine * 0.85)
        }
        3 => mix3(base, [0.45, 0.95, 1.0], 0.55),
        4 => {
            let f = (time * 14. + ui * 0.7).sin() * 0.5 + 0.5;
            mix3(base, mix3([1.0, 0.24, 0.08], [1.0, 0.95, 0.55], 0.35 + f * 0.5), 0.78)
        }
        5 => {
            let sh = (ui * 0.4 + time * 4.).sin() * 0.5 + 0.5;
            mix3(base, mix3([0.35, 0.85, 1.0], [0.72, 0.58, 1.0], sh), 0.52)
        }
        6 => mix3(base, white, smoothstep(0.45, 0.90, bass) * 0.85),
        7 => {
            let p = (vi * 1.35 - time * 11.5 + ui.floor() * 2.7).sin() * 0.5 + 0.5;
            mix3(base, mix3([0.12, 0.78, 0.42], [0.72, 1.0, 0.88], p.powi(3)), 0.78)
        }
        8 => {
            let g = (ui * 0.25 + time * 3.8).sin() * 0.5 + 0.5;
            mix3([0.96, 0.74, 0.24], [1.0, 0.97, 0.80], g * 0.75)
        }
        9 => mix3([1.0, 0.36, 0.78], [0.25, 0.92, 1.0], ui / px_w.max(1.)),
        10 => {
            let glint = (ui * 1.1 + vi * 1.7 + time * 6.).sin().max(0.).powi(5);
            mix3([0.48, 0.88, 1.0], white, 0.35 + glint * 0.65)
        }
        11 => {
            let d = (ui - px_w * 0.5).abs();
            let ring = ((d * 0.55 - time * 9.5).sin() * 0.5 + 0.5).powi(4);
            mix3(base, [1.0, 0.96, 0.72], ring * 0.85)
        }
        12 => mix3(base, [0.96, 0.96, 1.0], 0.55),
        _ => base,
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
    fn advance(&mut self, ch: char, window: &mut Window) -> f32 {
        if let Some(a) = self.cinema.adv.get(&ch) {
            return *a;
        }
        let ts = window.text_system();
        let id = ts.resolve_font(&Font { weight: FontWeight::BLACK, ..gpui::font(CINE_FONT) });
        let a = ts.advance(id, px(100.), ch).map(|s| f32::from(s.width) / 100.).unwrap_or(0.6);
        let a = if ch == ' ' { a.max(0.28) } else { a.max(0.18) };
        self.cinema.adv.insert(ch, a);
        a
    }

    /// Runs one Cinema frame and turns it into paint ops.
    fn cinema_frame(&mut self, window: &mut Window) -> Option<Frame> {
        let b = self.cinema.bounds.get();
        let cols = (f32::from(b.size.width) / CELL_W).floor().max(0.) as usize;
        let rows = (f32::from(b.size.height) / CELL_H).floor().max(0.) as usize;
        if cols < 24 || rows < 12 {
            return None;
        }
        let pos = self.eng.lyric_position();
        let (u, words, chars, parts, edges, shocks) = {
            let crate::App { cinema, theme, lib, viz, .. } = &mut self.eng;
            let u = cinema.prepare_scene(theme, &lib.effects, pos, viz.bass, viz.phase, cols, rows)?;
            if !cinema.render_backdrop_rgb(&u, &mut self.cinema.rgb) {
                self.cinema.rgb.clear();
            }
            let s = cinema.scene();
            (u, s.words.to_vec(), s.chars.to_vec(), s.parts.to_vec(), s.edges.to_vec(), s.shocks.to_vec())
        };

        // Backdrop image (BGRA), one texel per shader cell; the GPU sampler smooths it.
        let image = (self.cinema.rgb.len() == cols * rows).then(|| {
            let mut data = Vec::with_capacity(cols * rows * 4);
            for c in &self.cinema.rgb {
                data.extend_from_slice(&[(c & 255) as u8, ((c >> 8) & 255) as u8, ((c >> 16) & 255) as u8, 255]);
            }
            image::RgbaImage::from_raw(cols as u32, rows as u32, data).map(|buf| {
                let img = Arc::new(RenderImage::new(vec![image::Frame::new(buf)]));
                self.cinema.images.borrow_mut().push(img.clone());
                (img, Bounds::new(b.origin, size(px(cols as f32 * CELL_W), px(rows as f32 * CELL_H))))
            })
        });
        let image = image.flatten();

        let proj = Proj::new(&u, b.origin);
        let sf = window.scale_factor();
        let time = u.time;
        let bass = u.bass;
        let gold = v3(u.col_gold);
        let accent = v3(u.col_accent);
        let bright = v3(u.col_bright);
        let bg = v3(u.col_bg);
        let mut ops = Vec::new();

        // Words sorted far → near; the giant background echo words (prio ≤ 3) go first.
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
            self.word_ops(&words[*i], &chars, &proj, sf, time, bass, [gold, accent, bright, bg], window, &mut ops);
        }

        // 808 shockwave rings
        for s in &shocks {
            let fade = 1. - s.progress;
            if fade > 0.02 {
                let c = mix3(accent, bright, fade * 0.6);
                ops.push(Op::Ring { c: proj.scene(s.scx, s.scy), r: s.r_scr * SCENE_PX, width: 1.5 + fade * 2.5, color: color(c, fade * 0.75) });
            }
        }

        // Wireframe models / tunnel rings / lasers: a soft glow pass, then the crisp lines
        let mut es: Vec<_> = edges.iter().collect();
        es.sort_by(|a, b| b.depth.total_cmp(&a.depth));
        for e in &es {
            let hi = e.flags & 1 != 0;
            let c = unpack(e.color_rgb);
            let (a, bp) = (proj.scene(e.ax, e.ay), proj.scene(e.bx, e.by));
            ops.push(Op::Line { a, b: bp, width: e.thick * SCENE_PX * 2.6, color: color(c, if hi { 0.22 } else { 0.12 }) });
        }
        for e in &es {
            let hi = e.flags & 1 != 0;
            let c = unpack(e.color_rgb);
            let (a, bp) = (proj.scene(e.ax, e.ay), proj.scene(e.bx, e.by));
            ops.push(Op::Line { a, b: bp, width: (e.thick * SCENE_PX * 0.85).max(1.2), color: color(if hi { mix3(c, [1., 1., 1.], 0.25) } else { c }, 0.95) });
        }

        // Particles: symbols as real glyphs, sparks as soft dots
        let focal = proj.focal * SCENE_PX;
        let bar = u.letterbox * rows as f32 * 0.11 * CELL_H;
        let (top, bottom) = (f32::from(b.origin.y) + bar, f32::from(b.origin.y) + rows as f32 * CELL_H - bar);
        for p in &parts {
            let c = unpack(p.color_rgb);
            let at = proj.scene(p.sx, p.sy);
            // Nothing floats over the letterbox bars
            if f32::from(at.y) < top || f32::from(at.y) > bottom {
                continue;
            }
            let alpha = (0.35 + p.life * 0.9).min(1.);
            match char::from_u32(p.glyph).filter(|_| p.glyph != 0) {
                Some(ch) => {
                    let em = (focal * 7.0 / p.depth.max(8.)).clamp(10., 46.);
                    ops.push(glyph_op(ch, false, at, [[em / 100., 0.], [0., em / 100.]], sf, color(c, alpha)));
                }
                None => {
                    let r = if p.life > 0.45 { 2.6 } else { 1.6 };
                    ops.push(Op::Dot { c: at, r: r * 2.2, color: color(c, alpha * 0.22) });
                    ops.push(Op::Dot { c: at, r, color: color(mix3(c, [1., 1., 1.], 0.3), alpha) });
                }
            }
        }

        for (_, i) in &front {
            self.word_ops(&words[*i], &chars, &proj, sf, time, bass, [gold, accent, bright, bg], window, &mut ops);
        }
        Some(Frame { image, ops })
    }

    /// Lays out one engine word as real letters in 3D and appends its paint ops.
    #[allow(clippy::too_many_arguments)]
    fn word_ops(&mut self, w: &GpuWord, chars: &[char], proj: &Proj, sf: f32, time: f32, bass: f32, pal: [V3; 4], window: &mut Window, ops: &mut Vec<Op>) {
        let [gold, accent, bright, bg] = pal;
        let off = w.char_offset as usize;
        let Some(text) = chars.get(off..off + w.char_len as usize) else { return };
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
        let lit = unpack(w.fg_lit);
        let unsung = unpack(w.fg_unsung);
        let fx = w.text_fx;
        // The giant background echo is scenery: keep it translucent
        let layer_a = if prio <= 3 { 0.55 } else { 1.0 };

        // Real proportional layout, centred in the engine's box
        let advs: Vec<f32> = text.iter().map(|&c| self.advance(c, window)).collect();
        let total: f32 = advs.iter().sum();
        let mut em = LETTER_EM;
        if total * em > px_w * 1.12 {
            em = px_w * 1.12 / total.max(0.01);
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

        let world = |u: f32, v: f32| add(p, add(mul(ru, u - px_w * 0.5), mul(du, v - 3.5)));
        let back = mul(nrm, -2.8);
        let half_w = px_w * 0.5;

        for (i, lt) in letters.iter().enumerate() {
            if lt.ch == ' ' {
                continue;
            }
            let (mut uc, mut vc) = (lt.u, 3.5f32);
            let mut spin = 0.0f32;
            let mut grow = 1.0f32;
            let mut alpha = layer_a;
            // Line explosion: letters blast outward and fade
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
                alpha = 1. - et * 0.7;
            }
            match fx {
                2 => {
                    let h = hash(w.seed ^ i as u32, (time * 12.) as u32);
                    if h > 0.8 && bass > 0.35 {
                        uc += (h - 0.9) * 4. * bass;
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

            // Screen placement: centre + local axes (one word unit along u / v)
            let c3 = world(uc, vc);
            let (Some(c), Some(ux), Some(vy)) = (proj.project(c3), proj.project(world(uc + 1., vc)), proj.project(world(uc, vc + 1.))) else {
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

            // Karaoke: the sweep fills each letter as the voice crosses it
            let fill_t = if !singing { 1. } else { ((cut - lt.l) / (lt.r - lt.l).max(0.01)).clamp(0., 1.) };
            let base = if et > 0.001 {
                mix3(mix3(bright, gold, (et * 2.).min(1.)), accent, ((et - 0.35) * 1.5).clamp(0., 1.))
            } else {
                mix3(unsung, fx_color(fx, lit, uc, vc, px_w, time, bass, gold), fill_t)
            };
            let outline = fx == 3;

            // Soft drop shadow so letters read on any backdrop
            if prio >= 4 {
                let sh = point(at.x + px(2.0), at.y + px(3.0));
                ops.push(glyph_op(lt.ch, outline, sh, scale_m(m, 1.03), sf, color([0., 0., 0.], 0.45 * alpha)));
            }
            // Extruded depth: copies stepping back along the word's normal
            if extrude && et < 0.5 {
                if let Some(bk) = proj.project(add(c3, back)) {
                    let ext = mix3(bg, lit, 0.30);
                    for s in (1..=4).rev() {
                        let f = s as f32 / 4.;
                        let q = point(px(c.0 + (bk.0 - c.0) * f), px(c.1 + (bk.1 - c.1) * f));
                        ops.push(glyph_op(lt.ch, outline, q, m, sf, color(mix3(ext, [0., 0., 0.], f * 0.35), alpha)));
                    }
                }
            }
            // Gold halo / shadow-echo ghosts behind the face
            if fx == 8 && fill_t > 0.5 {
                ops.push(glyph_op(lt.ch, outline, at, scale_m(m, 1.14), sf, color([0.92, 0.68, 0.18], (0.35 + bass * 0.3) * alpha)));
            }
            if fx == 12 && fill_t > 0.5 {
                if let Some(g) = proj.project(world(uc - 1.5, vc - 0.9)) {
                    ops.push(glyph_op(lt.ch, outline, point(px(g.0), px(g.1)), m, sf, color(mul(mix3(accent, gold, 0.45), 0.65), alpha)));
                }
            }
            // RGB split on punches / kicks
            if glitch && fill_t > 0.0 {
                let g_off = (bass * 0.9 + 0.5).min(1.4);
                for (du_, col) in [(g_off, [0.27, 0.92, 1.0]), (-g_off, [1.0, 0.29, 0.45])] {
                    if let Some(g) = proj.project(world(uc + du_, vc)) {
                        ops.push(glyph_op(lt.ch, outline, point(px(g.0), px(g.1)), m, sf, color(col, 0.7 * alpha)));
                    }
                }
            }
            ops.push(glyph_op(lt.ch, outline, at, m, sf, color(base, alpha)));
        }
    }
}

fn scale_m(m: [[f32; 2]; 2], s: f32) -> [[f32; 2]; 2] {
    [[m[0][0] * s, m[0][1] * s], [m[1][0] * s, m[1][1] * s]]
}

/// A glyph sprite op. `m` maps em-box units (100 per em) to screen pixels; the sprite is
/// rasterised at the smallest cached size that keeps it sharp.
fn glyph_op(ch: char, outline: bool, at: Point<Pixels>, m: [[f32; 2]; 2], sf: f32, color: Hsla) -> Op {
    // Screen size of the sprite box in device px
    let sx = (m[0][0].hypot(m[1][0])).max(m[0][1].hypot(m[1][1])) * SPRITE_BOX * sf;
    let dev = BUCKETS.iter().copied().find(|b| *b >= sx).unwrap_or(BUCKETS[BUCKETS.len() - 1]);
    let bucket = dev / sf;
    // Sprite px → screen px
    let k = SPRITE_BOX / bucket;
    Op::Glyph { ch, outline, at, m: scale_m(m, k), bucket, color }
}

impl Player {
    pub(super) fn render_cinema(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_lyrics = !self.eng.lrc_lines.is_empty();
        let playing = self.eng.player.current_file.is_some();
        let hud = self.eng.cinema.show_hud;

        let title = self
            .eng
            .current_track_entry()
            .map(|e| if e.artist.is_empty() { e.title.clone() } else { format!("{} — {}", e.title, e.artist) })
            .unwrap_or_else(|| "Cinema".into());
        let (sync_label, sync_c) = match &self.eng.player.current_file {
            Some(f) if has_lyrics => {
                if self.eng.lrc_lines.iter().any(|l| l.aligned) {
                    ("synced", accent_h())
                } else if self.eng.aligner.is_pending(f) {
                    ("syncing…", gold())
                } else if self.eng.lrc_lines.iter().any(|l| l.audio_matched) {
                    ("audio-matched", accent_h())
                } else {
                    ("estimated", text3())
                }
            }
            _ => ("", text3()),
        };

        let exit = soft_button("cine-exit", Some("chevron-left"), "Exit").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::Home, cx)));

        let body: AnyElement = if !has_lyrics {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .child(icon("film").size(px(44.)).text_color(text3()))
                .child(div().font_family(FONT_DISPLAY).text_size(px(22.)).font_weight(FontWeight::BOLD).child(if playing { "No synced lyrics for this song" } else { "Cinema Kinetic Lyrics" }))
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
                        .child(soft_button("cine-viz", Some("sliders"), "Visualizer").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::OpenVisualizer, cx)))),
                )
                .into_any_element()
        } else {
            let frame = self.cinema_frame(window);
            let images = self.cinema.images.clone();
            let probe = self.cinema.bounds.clone();
            let surface = div()
                .relative()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .bg(gpui::rgb(0x000000))
                .child(bounds_probe(probe))
                .when_some(frame, |d, fr| {
                    d.child(canvas(|_, _, _| (), move |_, _, window, cx| paint_frame(&fr, &images, window, cx)).absolute().top_0().left_0().size_full())
                });

            let top = hud.then(|| {
                let mood = self.eng.cinema.active_mood.label();
                let backdrops = self.eng.lib.effects.edit_backdrops;
                let sec = self.eng.cinema.hyper_now().map(|(s, _)| format!("⚡ {s} · ")).unwrap_or_default();
                let amb = self.eng.cinema.active_ambient.map(|a| format!("{} · ", a.label())).unwrap_or_default();
                let model = self.eng.cinema.active_model_name.clone().unwrap_or_else(|| "No model".into());
                let info = format!("{sec}{amb}{model} · {} · {} · {}°", self.eng.cinema.active_fx.label(), self.eng.cinema.gpu_label(), self.eng.cinema.angle_degrees());
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(44.))
                    .px(px(14.))
                    .bg(hsla(0., 0., 0.06, 1.))
                    .border_b_1()
                    .border_color(separator())
                    .child(exit)
                    .child(chip("cine-cam", SharedString::from(format!("Camera: {}", self.eng.cinema.auto_vibe_name)), true).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::CycleCinemaStyle, cx))))
                    .child(chip("cine-bg", SharedString::from(format!("{}: {mood}", if backdrops { "Scene" } else { "Shader" })), backdrops).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleEditBackdrops, cx))))
                    .child(chip("cine-hyper", "Hyper-Analyze", self.eng.show_hyper_info).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleHyperInfo, cx))))
                    .child(div().flex_1().min_w_0().truncate().text_size(px(11.5)).text_color(text3()).text_right().child(SharedString::from(info)))
                    .child(icon_button("cine-hud", "eye", 14., text2()).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleCinemaHud, cx))))
            });

            let bottom = hud.then(|| {
                let pos = self.eng.lyric_position();
                let line = self.eng.lrc_lines.iter().rposition(|l| l.time_sec <= pos).map(|i| self.eng.lrc_lines[i].text.clone()).unwrap_or_default();
                let line = self.clean(line);
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .h(px(40.))
                    .px(px(16.))
                    .bg(hsla(0., 0., 0.06, 1.))
                    .border_t_1()
                    .border_color(separator())
                    .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(SharedString::from(title.clone())))
                    .when(!sync_label.is_empty(), |d| d.child(div().text_size(px(11.5)).text_color(sync_c).child(sync_label)))
                    .child(div().max_w(px(420.)).truncate().text_size(px(12.)).text_color(text2()).child(SharedString::from(line)))
                    .child(div().text_size(px(11.)).text_color(text3()).child("C camera · I backdrops · H HUD · Esc exit"))
            });

            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .children(top)
                .child(surface)
                .children(bottom)
                .when(!hud, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(10.))
                            .right(px(10.))
                            .child(icon_button("cine-hud-on", "eye", 14., hsla(0., 0., 1., 0.5)).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleCinemaHud, cx)))),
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
