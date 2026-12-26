//! Fly Poster: a street wall of old bills, and on it a new sheet slapped up for every line, torn off for the
//! next one. A port of the approved prototype (poster.js). Poses run at 12 a second; everything that needs
//! drawing is a print made once, and [`paint`] only says where the prints lie.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use tiny_skia::PathBuilder;

use super::canvas::*;
use super::words::right_to_left;

const POSES: f64 = 12.;
const BLACK: Ink = hex(0x0c0b0c);
const WHITE: Ink = hex(0xf2efe6);
const FIBRE: Ink = hex(0xece7da);
const YELLOW: Ink = hex(0xf4e400);
const DATE: &str = "FRI 13";
/// The margin round a sheet, for the curled corners.
const PAD: f32 = 30.;
/// A break longer than this gets a new sheet.
const ROUND: f64 = 14.;
/// Seconds of a song that open with the title sheet when nobody sings yet.
const OPENING: f64 = 6.;

fn pose(t: f64) -> i64 {
    (t * POSES + 1e-3).floor() as i64
}

fn r(a: i64, b: i64) -> f32 {
    hash(a.wrapping_mul(131).wrapping_add(7), b.wrapping_mul(37).wrapping_add(3))
}

// --- inks --- //

/// What reads on `bg`.
fn on(bg: Ink) -> Ink {
    if bg.light() > 0.2 { BLACK } else { WHITE }
}

#[derive(Clone, Copy)]
struct Inks {
    a: Ink,
    b: Ink,
}

/// The cover's own hue, pushed to a screen-print ink of that family.
fn inks_of(palette: &[[f32; 3]; 5]) -> Inks {
    let hue = palette.iter().find_map(|p| {
        let s = p.map(|v| v.max(0.).powf(1. / 2.2));
        let (mx, mn) = (s[0].max(s[1]).max(s[2]), s[0].min(s[1]).min(s[2]));
        let d = mx - mn;
        if d < 0.12 || d / mx < 0.45 {
            return None;
        }
        let h = if mx == s[0] { ((s[1] - s[2]) / d + 6.) % 6. } else if mx == s[1] { (s[2] - s[0]) / d + 2. } else { (s[0] - s[1]) / d + 4. };
        Some(h * 60.)
    });
    let h = hue.unwrap_or(4.);
    let a = hex(match h {
        h if !(18. ..340.).contains(&h) => 0xd8150f,
        h if h < 45. => 0xff5a0a,
        h if h < 75. => 0xf7e000,
        h if h < 160. => 0x19c24a,
        h if h < 200. => 0x00b7c9,
        h if h < 260. => 0x1a3fd4,
        h if h < 300. => 0x6a2bd9,
        _ => 0xff2a86,
    });
    let pool = [YELLOW, hex(0xff2a86), hex(0x1a3fd4), hex(0xd8150f)];
    let b = if a == hex(0xf7e000) { hex(0xd8150f) } else { pool.into_iter().find(|c| *c != a).unwrap_or(YELLOW) };
    Inks { a, b }
}

/// The inks picked for the scene: the cover's, or a printer's favourites.
fn inks_for(palette: &[[f32; 3]; 5], pick: f32) -> Inks {
    match pick as i64 {
        1 => Inks { a: hex(0xd8150f), b: BLACK },
        2 => Inks { a: hex(0xc6f000), b: hex(0xff2a86) },
        3 => Inks { a: hex(0x1a3fd4), b: hex(0xff5a0a) },
        4 => Inks { a: hex(0xb9b6ae), b: BLACK },
        _ => inks_of(palette),
    }
}

/// Paper, print and the second plate.
#[derive(Clone, Copy)]
struct Scheme {
    paper: Ink,
    ink: Ink,
    spot: Option<Ink>,
    /// The cover in two inks of its own: (paper, dots).
    pic: Option<(Ink, Ink)>,
}

fn scheme(inks: Inks, i: i64) -> Scheme {
    let flat = |c: Ink| Scheme { paper: c, ink: on(c), spot: None, pic: Some((if on(c) == WHITE { WHITE } else { c }, BLACK)) };
    match i.rem_euclid(4) {
        0 => Scheme { paper: WHITE, ink: BLACK, spot: Some(inks.a), pic: None },
        1 => flat(inks.a),
        2 => Scheme { paper: BLACK, ink: WHITE, spot: Some(inks.a), pic: None },
        _ => flat(inks.b),
    }
}

impl Scheme {
    /// The block behind an accented word.
    fn accent(&self) -> Ink {
        match self.spot {
            Some(spot) if self.paper == WHITE || self.paper == BLACK => spot,
            _ => self.ink,
        }
    }
}

/// What every print is made from.
#[derive(Clone)]
struct Art {
    cover: Arc<Cover>,
    inks: Inks,
    title: Arc<str>,
    artist: Arc<str>,
    w: f32,
    h: f32,
}

impl Art {
    /// The part of every key that names the cover, the picture and the song.
    fn tag(&self) -> String {
        format!("{}:{:?}{:?}:{}x{}:{}\u{1}{}", self.cover.id, self.inks.a, self.inks.b, self.w.round(), self.h.round(), self.title, self.artist)
    }
}

// --- the cover as a screen print --- //

type Cache<K, V> = OnceLock<Mutex<HashMap<K, Arc<V>>>>;
/// A cover's plate: its number, paper, ink, the second ink and the size of the dots.
type Plate = (u64, [u8; 3], [u8; 3], Option<[u8; 3]>, u32);

static GREYS: Cache<u64, Vec<f32>> = OnceLock::new();
static TONES: Cache<Plate, Pixels> = OnceLock::new();
static SHEETS: Cache<String, Pixels> = OnceLock::new();

/// Lets go of the pictures kept for the next prints.
pub fn forget() {
    fn clear<K, V>(cache: &Cache<K, V>) {
        if let Some(cache) = cache.get() {
            cache.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
    }
    clear(&GREYS);
    clear(&TONES);
    clear(&SHEETS);
}

/// Shares what takes long between the print closures; only a few are kept.
fn shared<K: std::hash::Hash + Eq, V>(cache: &Cache<K, V>, key: K, keep: usize, make: impl FnOnce() -> V) -> Arc<V> {
    let cache = cache.get_or_init(Default::default);
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return hit.clone();
    }
    let made = Arc::new(make());
    let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
    if cache.len() >= keep {
        cache.clear();
    }
    cache.insert(key, made.clone());
    made
}

/// The side of the plates.
const PLATE: usize = 800;

fn grey(cover: &Cover) -> Arc<Vec<f32>> {
    shared(&GREYS, cover.id, 2, || {
        let n = PLATE as f32;
        let mut c = Canvas::new(n, n);
        let (w, h) = (cover.image.width() as f32, cover.image.height() as f32);
        let k = n / w.min(h);
        c.image(&cover.image, (n - w * k) / 2., (n - h * k) / 2., w * k, h * k);
        let mut hist = [0usize; 256];
        let mut light: Vec<f32> = c.pixels().data().chunks_exact(4).map(|d| {
            let (r, g, b) = (d[0] as f32, d[1] as f32, d[2] as f32);
            let v = (0.3 * r + 0.55 * g + 0.15 * b).max(0.72 * r.max(g).max(b));
            hist[(v as usize).min(255)] += 1;
            v
        }).collect();
        let at = |q: f32| {
            let mut sum = 0;
            for (i, count) in hist.iter().enumerate() {
                sum += count;
                if sum as f32 >= q * n * n {
                    return i as f32;
                }
            }
            255.
        };
        let lo = at(0.05);
        let hi = at(0.96).max(lo + 30.);
        let mid = ((at(0.5) - lo) / (hi - lo)).clamp(0.2, 0.75);
        let g = 0.52f32.ln() / mid.ln();
        for v in &mut light {
            let x = ((*v - lo) / (hi - lo)).clamp(0., 1.).powf(g);
            *v = ((x - 0.5) * 1.55 + 0.5).clamp(0., 1.);
        }
        light
    })
}

/// Halftone of the cover: `ink` dots on `paper`, a second plate in `spot` slightly out of register on the middle tones.
fn tone(cover: &Cover, paper: Ink, ink: Ink, spot: Option<Ink>, cell: f32) -> Arc<Pixels> {
    let rgb = |i: Ink| [i.0, i.1, i.2];
    shared(&TONES, (cover.id, rgb(paper), rgb(ink), spot.map(rgb), cell as u32), 10, || {
        let n = PLATE;
        let light_tones = grey(cover);
        let mut c = Canvas::new(n as f32, n as f32).done();
        let light = ink.light() > paper.light();
        let (sa, ca) = 0.55f32.sin_cos();
        let at = |x: usize, y: usize| light_tones.get(y * n + x).copied().unwrap_or(0.);
        for (i, d) in c.data_mut().chunks_exact_mut(4).enumerate() {
            let (x, y) = (i % n, i / n);
            let v = at(x, y);
            let cov = if light { v } else { 1. - v };
            let mut col = rgb(paper);
            if let Some(spot) = spot {
                let v2 = at(x.saturating_sub(9), (y + 7).min(n - 1));
                if (if light { v2 } else { 1. - v2 }) > 0.28 {
                    col = rgb(spot);
                }
            }
            let (px, py) = (x as f32, y as f32);
            let (u, w) = ((ca * px - sa * py) / cell, (sa * px + ca * py) / cell);
            let (du, dv) = (u - u.floor() - 0.5, w - w.floor() - 0.5);
            let rad = if cov > 0.92 { 1. } else if cov < 0.07 { -1. } else { cov.sqrt() * 0.66 };
            let k = ((rad - du.hypot(dv)) * cell * 0.8 + 0.5).clamp(0., 1.);
            // Roller texture: the solid ink is a little starved in streaks.
            let starve = if k > 0. {
                let pits = if hash(x as i64 * 3, y as i64 * 7) < 0.008 { 0.8 } else { 0. };
                (noise(px * 0.05, py * 0.012) - 0.76).max(0.) * 0.5 + (noise(px * 0.04, py * 0.04) - 0.75).max(0.) * 0.5 + pits
            } else {
                0.
            };
            let a = k * (1. - starve);
            let dots = rgb(ink);
            for j in 0..3 {
                d[j] = (col[j] as f32 + (dots[j] as f32 - col[j] as f32) * a).round().clamp(0., 255.) as u8;
            }
            d[3] = 255;
        }
        c
    })
}

fn cover_in(art: &Art, s: &Scheme, cell: f32) -> Arc<Pixels> {
    match s.pic {
        Some((paper, ink)) => tone(&art.cover, paper, ink, None, cell),
        None => tone(&art.cover, WHITE, BLACK, s.spot, cell),
    }
}

/// The plate filling a rectangle (cropped, a little above its middle).
fn picture(c: &mut Canvas, img: &Pixels, (rx, ry, rw, rh): (f32, f32, f32, f32), zoom: f32, fx: f32, fy: f32) {
    let s = rw.max(rh) * zoom;
    c.image_within(img, rx - (s - rw) * fx, ry - (s - rh) * fy, s, s, (rx, ry, rw, rh));
}

/// A filled rectangle, as a path: the kit's `rect` can panic on slivers as thin as a barcode's.
fn block(c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, ink: Ink) {
    if w > 0. && h > 0. {
        c.fill(shape(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)]), ink);
    }
}

// --- type --- //

fn em(text: &str) -> f32 {
    width(Face::Anton, text)
}

fn cap_h() -> f32 {
    cap(Face::Anton)
}

fn clean(text: &str) -> String {
    text.to_uppercase().trim_end_matches([',', '.', ';', ':']).to_string()
}

fn anton(size: f32, ink: Ink) -> Type {
    Type::new(Face::Anton, size, ink)
}

fn mono(size: f32, ink: Ink) -> Type {
    Type::new(Face::Mono, size, ink)
}

/// The box words are set in, and how.
#[derive(Clone, Copy)]
struct Frame {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    align: f32,
    valign: f32,
    rows: usize,
    min_rows: usize,
    ghost: bool,
    ink: Ink,
    bar: Option<Ink>,
    accent: Ink,
}

/// One row of set words.
#[derive(Clone)]
struct Row {
    /// First word and the one after the last.
    a: usize,
    b: usize,
    size: f32,
    /// Its top.
    y: f32,
    /// Left edge and width of every word.
    words: Vec<(f32, f32)>,
}

/// Words into rows that fill the frame: every split into up to `rows` rows is tried, each row set as large as it fits.
fn set_type(words: &[String], f: &Frame) -> Arc<Vec<Row>> {
    static SET: Cache<(String, [u32; 5], usize, usize), Vec<Row>> = OnceLock::new();
    let key = (words.join(" "), [f.x, f.y, f.w, f.h, f.align].map(f32::to_bits), f.rows, f.min_rows);
    shared(&SET, key, 64, || {
        let n = words.len();
        let ws: Vec<f32> = words.iter().map(|t| em(t).max(0.05)).collect();
        let (gap, lead) = (0.2, cap_h() + 0.13);
        // Only a line no song has would take long with four rows.
        let max = if n > 40 { f.rows.min(3) } else { f.rows };
        // The score, the rows as (first, after last, ems, size) and their height.
        let mut best: Option<(f32, Vec<(usize, usize, f32, f32)>, f32)> = None;
        let mut try_rows = |cuts: &[usize]| {
            if n == 0 || cuts.len() + 1 < f.min_rows.min(n) {
                return;
            }
            let mut rows = Vec::with_capacity(cuts.len() + 1);
            let mut a = 0;
            for &b in cuts.iter().chain([&n]) {
                let e: f32 = ws.get(a..b).map_or(0., |w| w.iter().sum::<f32>() + gap * w.len().saturating_sub(1) as f32);
                rows.push((a, b, e, 0.));
                a = b;
            }
            let small = rows.iter().map(|r| f.w / r.2).fold(f32::MAX, f32::min);
            for row in &mut rows {
                row.3 = (f.w / row.2).min(small * 1.7);
            }
            let tall: f32 = rows.iter().map(|r| r.3 * lead).sum();
            let k = (f.h / tall).min(1.);
            for row in &mut rows {
                row.3 *= k;
            }
            let area: f32 = rows.iter().map(|r| r.2 * r.3 * r.3).sum();
            let (lo, hi) = rows.iter().fold((f32::MAX, 0f32), |(lo, hi), r| (lo.min(r.3), hi.max(r.3)));
            let score = if f.min_rows > 1 { lo * (0.8 + 0.2 * lo / hi) } else { area * (0.35 + 0.65 * lo / hi) * lo.sqrt() };
            if best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((score, rows, tall * k));
            }
        };
        fn rec(from: usize, n: usize, max: usize, cuts: &mut Vec<usize>, each: &mut impl FnMut(&[usize])) {
            each(cuts);
            if cuts.len() + 1 >= max {
                return;
            }
            for c in from..n {
                cuts.push(c);
                rec(c + 1, n, max, cuts, each);
                cuts.pop();
            }
        }
        rec(1, n, max, &mut Vec::new(), &mut try_rows);
        let Some((_, rows, tall)) = best else { return Vec::new() };
        let mut y = f.y + (f.h - tall) * f.valign;
        let rtl = right_to_left(&words.join(" "));
        rows.into_iter().map(|(a, b, e, size)| {
            let x = f.x + (f.w - e * size) * f.align;
            let mut cx = x;
            let words = (a..b).map(|i| {
                let ww = ws.get(i).copied().unwrap_or(0.) * size;
                let at = (if rtl { 2. * x + e * size - cx - ww } else { cx }, ww);
                cx += ww + size * gap;
                at
            }).collect();
            let row = Row { a, b, size, y, words };
            y += size * lead;
            row
        }).collect()
    })
}

/// The bar under the words from `left`, `wide` without its margins.
fn bar(c: &mut Canvas, row: &Row, ink: Ink, left: f32, wide: f32) {
    let s = row.size;
    block(c, left - s * 0.11, row.y - s * 0.11, wide + s * 0.22, s * (cap_h() + 0.21), ink);
}

/// A sung word, with its block if it is accented.
fn sung_word(c: &mut Canvas, f: &Frame, row: &Row, (x, ww): (f32, f32), word: &str, accent: bool) {
    let s = row.size;
    let mut ink = f.ink;
    if accent {
        block(c, x - s * 0.06, row.y - s * 0.03, ww + s * 0.12, s * (cap_h() + 0.1), f.accent);
        ink = on(f.accent);
    }
    c.text(word, x, row.y + s * (cap_h() + 0.02), anton(s, ink));
}

/// The first `shown` words as sung, the rest as ghosts where the frame has them.
fn draw_type(c: &mut Canvas, f: &Frame, words: &[String], acc: &[bool], shown: usize) {
    for row in set_type(words, f).iter() {
        let last = row.words.get(shown.min(row.b).saturating_sub(row.a + 1));
        if let (Some(ink), Some(&(first, fw)), Some(&(last, lw))) = (f.bar.filter(|_| row.a < shown), row.words.first(), last) {
            let left = first.min(last);
            bar(c, row, ink, left, (first + fw).max(last + lw) - left);
        }
        for (i, (&at, word)) in (row.a..row.b).zip(row.words.iter().zip(words.iter().skip(row.a))) {
            if i < shown {
                sung_word(c, f, row, at, word, acc.get(i) == Some(&true));
            } else if f.ghost {
                c.alpha(0.09);
                c.text(word, at.0, row.y + row.size * (cap_h() + 0.02), anton(row.size, f.ink));
                c.alpha(1.);
            }
        }
    }
}

fn barcode(c: &mut Canvas, bx: f32, by: f32, w: f32, h: f32, seed: i64) {
    block(c, bx - 6., by - 6., w + 12., h + 20., WHITE);
    let (mut p, mut i) = (0., 0);
    while p < w - 4. {
        let bw = 1.5 + (r(seed, i) * 3.).floor() * 1.6;
        if i % 2 == 0 {
            block(c, bx + p, by, bw, h, BLACK);
        }
        p += bw;
        i += 1;
    }
    let number = format!("0 {} {}", 100000 + (r(seed, 999) as f64 * 899999.) as i64, 10000 + (r(seed, 998) as f64 * 89999.) as i64);
    c.text(&number, bx, by + h + 11., mono(11., BLACK));
}

fn stamp(c: &mut Canvas, x: f32, y: f32, rad: f32, ink: Ink, text: &str, rot: f32) {
    c.save();
    c.translate(x, y);
    c.rotate(rot);
    c.stroke(circle(0., 0., rad), ink, rad * 0.07, false);
    c.stroke(circle(0., 0., rad * 0.84), ink, rad * 0.025, false);
    c.text(text, 0., rad * 0.03, anton(rad * 0.46, ink).align(Align::Center).middle().max(rad * 1.45));
    let t = mono(rad * 0.15, ink).align(Align::Center).middle();
    c.text("PEAR HALL", 0., -rad * 0.5, t);
    c.text("* LIVE *", 0., rad * 0.53, t);
    c.restore();
}

// --- paper --- //

/// A jagged line from a to b: points with large and small teeth.
fn jag((ax, ay): (f32, f32), (bx, by): (f32, f32), seed: f32, amp: f32, n: usize) -> Vec<(f32, f32)> {
    let (dx, dy) = (bx - ax, by - ay);
    let len = dx.hypot(dy).max(0.001);
    let (nx, ny) = (-dy / len, dx / len);
    (0..=n).map(|i| {
        let t = i as f32 / n as f32;
        let o = (noise(t * 7. + seed, seed * 3.1) - 0.5) * amp * 2.4 + (r(seed.floor() as i64, i as i64) - 0.5) * amp * 0.7;
        (ax + dx * t + nx * o, ay + dy * t + ny * o)
    }).collect()
}

/// Rips off the part beyond the jagged line a->b (to its left when walking), leaving white fibre.
fn rip(c: &mut Canvas, a: (f32, f32), b: (f32, f32), seed: i64, amp: f32, wide: f32) {
    let pts = jag(a, b, seed as f32, amp, 46);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx.hypot(dy).max(0.001);
    let (nx, ny) = (dy / len, -dx / len);
    let far = 4000.;
    let band = pts.iter().enumerate().map(|(i, &(p, q))| {
        let w = wide * (0.25 + 1.1 * noise(i as f32 * 0.35 + seed as f32, 5.) + 0.4 * r(seed + 9, i as i64));
        (p - nx * w, q - ny * w)
    });
    let mut fibre = pts.clone();
    fibre.extend(band.rev());
    c.mix(Mix::Atop);
    c.fill(shape(&fibre), FIBRE);
    let mut gone = pts;
    gone.extend([(b.0 + nx * far, b.1 + ny * far), (a.0 + nx * far, a.1 + ny * far)]);
    c.mix(Mix::Cut);
    c.fill(shape(&gone), BLACK);
    c.mix(Mix::Over);
}

/// The corner of a sheet lifting and curling back: what is cut away, the flap, and where the flap's shading runs.
struct Curl {
    cut: Option<Path>,
    flap: Option<Path>,
    fold: (f32, f32),
    tip: (f32, f32),
    sx: f32,
    sy: f32,
}

/// Corner `k` (0 tl, 1 tr, 2 br, 3 bl) of the rect, folded in by `d` pixels.
fn curl_of((rx, ry, rw, rh): (f32, f32, f32, f32), k: i64, d: f32) -> Curl {
    let (right, low) = (k == 1 || k == 2, k >= 2);
    let (cx, cy) = (if right { rx + rw } else { rx }, if low { ry + rh } else { ry });
    let (sx, sy): (f32, f32) = (if right { -1. } else { 1. }, if low { -1. } else { 1. });
    let (a, b) = ((cx + sx * d, cy), (cx, cy + sy * d));
    // The corner mirrored over the fold line a-b.
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let t = ((cx - a.0) * vx + (cy - a.1) * vy) / (vx * vx + vy * vy).max(0.001);
    let m = (2. * (a.0 + vx * t) - cx, 2. * (a.1 + vy * t) - cy);
    let cut = shape(&[(cx - sx * 4., cy - sy * 4.), (a.0, cy - sy * 4.), a, b, (cx - sx * 4., b.1)]);
    let mut flap = PathBuilder::new();
    flap.move_to(a.0, a.1);
    flap.quad_to((a.0 + m.0) / 2. + sx * d * 0.03, (a.1 + m.1) / 2. - sy * d * 0.12, m.0, m.1);
    flap.quad_to((b.0 + m.0) / 2. - sx * d * 0.12, (b.1 + m.1) / 2. + sy * d * 0.03, b.0, b.1);
    flap.close();
    Curl { cut, flap: flap.finish(), fold: ((a.0 + b.0) / 2., (a.1 + b.1) / 2.), tip: m, sx, sy }
}

fn curl(c: &mut Canvas, rect: (f32, f32, f32, f32), k: i64, d: f32) {
    let q = curl_of(rect, k, d);
    c.mix(Mix::Cut);
    c.fill(q.cut, BLACK);
    c.mix(Mix::Over);
    c.shadow(q.flap.clone(), Ink(0, 0, 0, 0.6), d * 0.14, q.sx * d * 0.1, q.sy * d * 0.12 + 4.);
    c.fill(q.flap.clone(), WHITE);
    c.fill_gradient(q.flap, q.fold, q.tip, &[(0., hex(0x6f6b62)), (0.14, hex(0xcfcabd)), (0.45, hex(0xf6f3ea)), (1., hex(0xd4cfc3))]);
}

/// Sticky tape centred at (0, 0).
fn draw_tape(c: &mut Canvas, w: f32, h: f32) {
    let mut pts = jag((-w / 2., h / 2.), (-w / 2., -h / 2.), w, 3., 6);
    pts.extend(jag((w / 2., -h / 2.), (w / 2., h / 2.), w + 3., 3., 6));
    c.fill(shape(&pts), Ink(214, 200, 150, 0.78));
    block(c, -w / 2. + 3., -h / 2. + 2., w - 6., h * 0.2, Ink(255, 255, 255, 0.16));
}

fn spray(c: &mut Canvas, pts: &[(f32, f32)], col: Ink, wide: f32, seed: i64) {
    let (Some(&first), Some(&last)) = (pts.first(), pts.last()) else { return };
    let mut path = PathBuilder::new();
    path.move_to(first.0, first.1);
    for pair in pts.windows(2).skip(1) {
        if let [p, q] = pair {
            path.quad_to(p.0, p.1, (p.0 + q.0) / 2., (p.1 + q.1) / 2.);
        }
    }
    path.line_to(last.0, last.1);
    let path = path.finish();
    for (w, a) in [(wide * 2.1, 0.12), (wide * 1.35, 0.35), (wide, 1.)] {
        c.alpha(a);
        c.stroke(path.clone(), col, w, true);
    }
    c.alpha(0.9);
    for i in 0..160 {
        let p = pts.get((r(seed, i) * pts.len() as f32) as usize).unwrap_or(&last);
        let (away, an) = (wide * (0.6 + 1.8 * r(seed + 1, i)), r(seed + 2, i) * 7.);
        c.fill(circle(p.0 + an.cos() * away, p.1 + an.sin() * away, 1. + r(seed + 3, i) * 1.8), col);
    }
    c.alpha(1.);
    for (i, p) in pts.iter().enumerate().skip(1).step_by(2) {
        if r(seed + 4, i as i64) > 0.4 {
            c.stroke(track(&[*p, (p.0, p.1 + 30. + 90. * r(seed + 5, i as i64))]), col, wide * 0.28, true);
        }
    }
}

// --- the sheets --- //

/// What one verse sheet (or the title's) says.
#[derive(Clone)]
struct Spec {
    id: i64,
    words: Vec<String>,
    acc: Vec<bool>,
    starts: Vec<f64>,
    scheme: i64,
    layout: i64,
    begin: f64,
}

impl Spec {
    fn size(art: &Art) -> (f32, f32) {
        ((art.w * 0.83).round(), (art.h * 0.82).round())
    }

    fn key(&self, art: &Art) -> String {
        format!("{}:{}:{}:{}:{:?}:{}", self.id, self.scheme, self.layout, self.words.join(" "), self.acc, art.tag())
    }

    /// The scheme it is printed in: white bars never go on a black sheet.
    fn colours(&self, art: &Art) -> Scheme {
        scheme(art.inks, if self.layout == 2 && self.scheme == 2 { 0 } else { self.scheme })
    }

    /// Where its words go, in sheet pixels.
    fn frame(&self, art: &Art) -> Frame {
        let (w, h) = Self::size(art);
        let (u, s) = (h / 720., self.colours(art));
        let m = 26. * u;
        let base = Frame { x: 0., y: 0., w: 0., h: 0., align: 0.5, valign: 0.5, rows: 3, min_rows: 1, ghost: true, ink: s.ink, bar: None, accent: s.accent() };
        match self.layout {
            0 | 1 => {
                let pw = (h * 0.82).min(w * 0.46);
                let x = if self.layout == 0 { pw + m * 1.4 } else { m * 1.4 };
                Frame { x, y: m + 66. * u, w: w - pw - m * 2.8, h: h - m - 66. * u - 122. * u, align: 0., rows: 4, ..base }
            }
            2 => {
                let min_rows = if self.words.len() > 4 { 2 } else { 1 };
                Frame { x: m * 3., y: h * 0.64, w: w - m * 6., h: h * 0.32, valign: 1., min_rows, ghost: false, ink: on(s.paper), bar: Some(s.paper), ..base }
            }
            _ => Frame { x: m * 1.4, y: m + 58. * u, w: w - m * 2.8, h: h - h * 0.34 - m - 76. * u, ..base },
        }
    }

    /// The curled corners: which, and how far.
    fn curls(&self, art: &Art) -> [(i64, f32); 2] {
        let (i, u) = ((self.id + 4).rem_euclid(4) as usize, art.h / 900.);
        [([1, 2, 3, 2][i], (64. + 46. * r(self.id + 3, 4)) * u), ([3, 0, 1, 0][i], 30. * u)]
    }
}

/// What lies over the words: the stamp and the dirt along the edges.
fn overprint(c: &mut Canvas, art: &Art, spec: &Spec) {
    let (w, h) = Spec::size(art);
    let (u, s, seed) = (h / 720., spec.colours(art), spec.id * 17 + 3);
    if spec.layout == 0 || spec.layout == 1 {
        let pw = (h * 0.82).min(w * 0.46);
        let x = if spec.layout == 0 { pw - 24. * u } else { w - pw + 24. * u };
        stamp(c, x, h - 118. * u, 62. * u, s.spot.filter(|_| s.paper == WHITE).unwrap_or(WHITE), "SOLD OUT", -0.28);
    } else if spec.layout != 2 {
        stamp(c, w - 96. * u, h - 82. * u, 58. * u, s.ink, "TONIGHT", 0.25);
    }
    for i in 0..260 {
        let side = i % 4;
        let (t, d) = (r(seed + 5, i), r(seed + 6, i).powi(3) * 24. * u);
        let x = if side < 2 { t * w } else if side == 2 { d } else { w - d };
        let y = if side >= 2 { t * h } else if side == 0 { d } else { h - d };
        block(c, x, y, 1. + 3. * r(seed + 8, i), 1. + 3. * r(seed + 9, i), Ink(52, 40, 26, 0.12 + 0.3 * r(seed + 7, i)));
    }
}

/// A gig poster: picture left (0) or right (1), picture all over with the words in bars (2), or words above a wide crop (3).
fn gig(c: &mut Canvas, art: &Art, spec: &Spec, shown: usize) {
    let (w, h) = Spec::size(art);
    let (u, s, seed, layout) = (h / 720., spec.colours(art), spec.id * 17 + 3, spec.layout);
    let m = 26. * u;
    let (title, artist) = (&*art.title, &*art.artist);
    block(c, 0., 0., w, h, s.paper);
    let img = cover_in(art, &s, 10.);
    let head = |c: &mut Canvas, fx: f32, fw: f32| {
        block(c, fx, m, fw, 40. * u, s.ink);
        c.text("PEAR PRESENTS", fx + 12. * u, m + 28. * u, mono(19. * u, s.paper).max(fw * 0.5));
        c.text("TONIGHT", fx + fw - 12. * u, m + 33. * u, anton(33. * u, s.paper).align(Align::Right));
    };
    let frame = spec.frame(art);
    let words = |c: &mut Canvas| draw_type(c, &frame, &spec.words, &spec.acc, shown);
    if layout == 0 || layout == 1 {
        let pw = (h * 0.82).min(w * 0.46);
        let (px, tx, tw) = (if layout == 0 { 0. } else { w - pw }, frame.x, frame.w);
        picture(c, &img, (px, 0., pw, h), 1., 0.5, 0.42);
        block(c, if layout == 0 { pw } else { px - 7. * u }, 0., 7. * u, h, BLACK);
        head(c, tx, tw);
        block(c, tx, h - 92. * u, tw, 4. * u, s.ink);
        c.text(artist, tx, h - 50. * u, anton(40. * u, s.ink).max(tw - 190. * u));
        c.text(&format!("{title}  /  {DATE}"), tx, h - 24. * u, mono(16. * u, s.ink).max(tw - 190. * u));
        barcode(c, tx + tw - 158. * u, h - 74. * u, 152. * u, 40. * u, seed);
        words(c);
    } else if layout == 2 {
        picture(c, &cover_in(art, &s, 8.), (0., 0., w, h), 1.06, 0.5, 0.47);
        block(c, 0., 0., w, 76. * u, s.paper);
        c.text(&format!("{artist}  -  {title}"), m, 54. * u, anton(40. * u, s.ink).max(w - 300. * u));
        c.text(DATE, w - m, 50. * u, mono(22. * u, s.ink).align(Align::Right));
        words(c);
        barcode(c, w - 190. * u, 100. * u, 150. * u, 38. * u, seed);
    } else {
        let ph = h * 0.34;
        head(c, m, w - m * 2.);
        words(c);
        picture(c, &img, (0., h - ph, w * 0.6, ph), 1., 0.5, 0.4);
        block(c, 0., h - ph - 7. * u, w, 7. * u, BLACK);
        block(c, w * 0.6, h - ph, 7. * u, ph, BLACK);
        let (fx, fw) = (w * 0.6 + 30. * u, w * 0.4 - 56. * u);
        c.text(artist, fx, h - ph + 66. * u, anton(56. * u, s.ink).max(fw));
        c.text(title, fx, h - ph + 110. * u, anton(34. * u, s.spot.filter(|spot| *spot != s.paper).unwrap_or(s.ink)).max(fw));
        c.text(&format!("{DATE}  DOORS 9PM"), fx, h - ph + 144. * u, mono(17. * u, s.ink).max(fw));
        barcode(c, fx + 6. * u, h - 72. * u, 170. * u, 40. * u, seed);
    }
    overprint(c, art, spec);
}

/// A sheet of w x h with its margin and edge, painted by `paint`.
fn sheet(w: f32, h: f32, paint: impl FnOnce(&mut Canvas)) -> Canvas {
    let mut inner = Canvas::new(w, h);
    paint(&mut inner);
    let mut c = Canvas::new(w + PAD * 2., h + PAD * 2.);
    c.stamp(inner.pixels(), PAD as i32, PAD as i32);
    c.stroke_rect(PAD + 0.7, PAD + 0.7, w - 1.4, h - 1.4, Ink(0, 0, 0, 0.3), 1.5);
    c
}

/// A verse sheet with the first `shown` words on it, curls and all.
fn verse_sheet(art: &Art, spec: &Spec, shown: usize) -> Canvas {
    let (w, h) = Spec::size(art);
    let mut c = sheet(w, h, |c| gig(c, art, spec, shown));
    for (k, d) in spec.curls(art) {
        curl(&mut c, (PAD, PAD, w, h), k, d);
    }
    c
}

/// Word `i` of a verse sheet, cropped, and where its corner goes on the sheet's canvas.
fn word_print(press: &mut Press, art: &Art, spec: &Spec, key: &str, i: usize) -> Option<(Arc<Print>, f32, f32)> {
    let frame = spec.frame(art);
    let rows = set_type(&spec.words, &frame);
    let row = rows.iter().find(|row| (row.a..row.b).contains(&i))?.clone();
    let at = *row.words.get(i - row.a)?;
    let s = row.size;
    let (x0, x1) = ((at.0 - s * 0.16 + PAD).floor(), (at.0 + at.1 + s * 0.16 + PAD).ceil());
    let (y0, y1) = ((row.y - s * 0.3 + PAD).floor(), (row.y + s * (cap_h() + 0.4) + PAD).ceil());
    let (art, spec) = (art.clone(), spec.clone());
    let print = press.get(&format!("pw:{i}:{key}"), move || {
        let (w, h) = Spec::size(&art);
        let mut c = Canvas::new(x1 - x0, y1 - y0);
        c.translate(PAD - x0, PAD - y0);
        if let Some(ink) = frame.bar {
            bar(&mut c, &row, ink, at.0, at.1);
        }
        sung_word(&mut c, &frame, &row, at, spec.words.get(i).map_or("", |w| w), spec.acc.get(i) == Some(&true));
        c.mix(Mix::Atop);
        overprint(&mut c, &art, &spec);
        // The curls of the sheet lie over the word.
        c.mix(Mix::Cut);
        for (k, d) in spec.curls(&art) {
            let q = curl_of((0., 0., w, h), k, d);
            c.fill(q.cut, BLACK);
            c.fill(q.flap, BLACK);
        }
        Print::new(c.done(), Shade::default())
    })?;
    Some((print, x0, y0))
}

/// The verse sheet before anything is sung on it.
fn verse_body(press: &mut Press, art: &Art, spec: &Spec, key: &str) -> Option<Arc<Print>> {
    let (art, spec) = (art.clone(), spec.clone());
    press.get(&format!("ps:{key}"), move || {
        let u = art.h / 900.;
        Print::new(verse_sheet(&art, &spec, 0).done(), Shade { near: 7. * u, far: 57. * u })
    })
}

/// What is left of an old sheet on the wall, or (`part`) the piece torn off it.
fn torn(press: &mut Press, art: &Art, spec: &Spec, part: bool) -> Option<Arc<Print>> {
    let (key, art, spec) = (format!("p{}:{}", if part { 'p' } else { 'r' }, spec.key(art)), art.clone(), spec.clone());
    press.get(&key, move || {
        let mut c = verse_sheet(&art, &spec, spec.words.len());
        let (w, h, u, i) = (c.w(), c.h(), art.h / 900., spec.id);
        let (a, b) = if i % 2 != 0 { ((-30., h * 0.75), (w + 30., h * 0.15)) } else { ((-30., h * (0.2 + 0.3 * r(i + 5, 1))), (w + 30., h * (0.62 + 0.3 * r(i + 5, 2)))) };
        if part {
            rip(&mut c, b, a, i + 3, 34. * u, 20. * u);
        } else {
            rip(&mut c, a, b, i + 3, 34. * u, 30. * u);
        }
        Print::new(c.done(), Shade { near: 7. * u, far: if part { 57. * u } else { 0. } })
    })
}

// --- the wall --- //

const WORDBITS: [&str; 18] = [
    "LOUD", "LATE", "LIVE", "ONE NIGHT", "NO SLEEP", "ALL AGES", "SOLD OUT", "TONIGHT", "ENCORE",
    "00:00", "NEW ALBUM", "AFTER DARK", "PEAR", "NO PHONES", "FRIDAY", "RAGE", "OUT NOW", "DOORS 9",
];

fn wordbit(x: f32) -> &'static str {
    WORDBITS[(x * WORDBITS.len() as f32) as usize % WORDBITS.len()]
}

/// `text` stretched to fill the box.
fn big(c: &mut Canvas, text: &str, bx: f32, by: f32, bw: f32, bh: f32, ink: Ink) {
    let e = em(text);
    if e <= 0.01 {
        return;
    }
    let s = (bw / e).min(bh / cap_h());
    c.save();
    c.translate(bx, by + bh);
    c.scale(bw / (e * s), bh / (cap_h() * s));
    c.text(text, 0., 0., anton(s, ink));
    c.restore();
}

/// One of the old bills.
fn flyer(art: &Art, w: f32, h: f32, seed: i64) -> Canvas {
    let mut c = Canvas::new(w, h);
    let s = scheme(art.inks, (r(seed, 1) * 4.) as i64);
    let kind = (r(seed, 2) * 4.) as i64;
    let m = w * 0.05;
    let word = wordbit(r(seed, 3));
    let word2: &str = if r(seed, 4) > 0.75 { &art.artist } else if r(seed, 4) > 0.55 { &art.title } else { wordbit(r(seed, 14)) };
    block(&mut c, 0., 0., w, h, s.paper);
    let room = w - 2. * m;
    match kind {
        0 => {
            picture(&mut c, &cover_in(art, &s, 10.), (0., 0., w, h * 0.68), 1. + r(seed, 5), r(seed, 6), r(seed, 7));
            big(&mut c, word, m, h * 0.72, room, h * 0.17, s.ink);
            c.text(&format!("{word2}  /  PEAR HALL"), m, h * 0.95, mono(w * 0.038, s.ink).max(room));
        }
        1 => {
            big(&mut c, word, m, m, room, h * 0.4, s.ink);
            big(&mut c, word2, m, h * 0.47, room, h * 0.24, s.spot.unwrap_or(s.ink));
            block(&mut c, m, h * 0.75, room, h * 0.012, s.ink);
            for (i, line) in ["FRI 13  DOORS 9PM  ALL AGES", "WITH SPECIAL GUESTS", "TICKETS AT THE DOOR $20"].iter().enumerate() {
                c.text(line, m, h * (0.82 + i as f32 * 0.06), mono(w * 0.04, s.ink).max(room));
            }
        }
        2 => {
            picture(&mut c, &cover_in(art, &s, 10.), (0., 0., w, h), 1.2 + r(seed, 5) * 1.6, r(seed, 6), r(seed, 7));
            block(&mut c, 0., h * 0.64, w, h * 0.24, s.paper);
            big(&mut c, word, m, h * 0.67, room, h * 0.18, s.ink);
        }
        _ => {
            for i in 0..4 {
                let ink = s.spot.filter(|_| i == 2).unwrap_or(s.ink);
                big(&mut c, if i % 2 == 1 { word2 } else { word }, m, h * (0.04 + i as f32 * 0.235), room, h * 0.21, ink);
            }
        }
    }
    barcode(&mut c, w - 92., h - 40., 78., 22., seed);
    c
}

fn wall_canvas(art: &Art, spot: i64) -> Canvas {
    let (w, h) = (art.w, art.h);
    let mut c = Canvas::new(w, h);
    let (u, seed) = (h / 900., spot * 57 + 11);
    // Concrete and brick, seen only in the gaps.
    block(&mut c, 0., 0., w, h, hex(0x3a3733));
    let mut row = 0i64;
    while (row as f32) * 42. * u < h && row < 100 {
        let mut i = -1i64;
        while (i as f32) * 120. * u < w && i < 100 {
            if noise(i as f32 * 0.3 + spot as f32 * 3., row as f32 * 0.3) > 0.45 {
                block(&mut c, (i as f32 + (row % 2) as f32 * 0.5) * 120. * u, row as f32 * 42. * u, 114. * u, 36. * u, hsl(12., 0.45, 0.12 + 0.12 * r(row + seed, i)));
            }
            i += 1;
        }
        row += 1;
    }
    for i in 0..2500 {
        let ink = if r(seed + 1, i) > 0.5 { Ink(0, 0, 0, 0.3) } else { Ink(255, 255, 255, 0.1) };
        block(&mut c, r(seed + 2, i) * w, r(seed + 3, i) * h, 2. + 3. * r(seed + 4, i), 2. + 3. * r(seed + 5, i), ink);
    }
    for n in 0..34i64 {
        let (col, row, loose) = (n % 6, (n / 6) % 3, n >= 18);
        let fw = (270. + 210. * r(seed + 6, n)) * u;
        let fh = fw * if r(seed + 7, n) > 0.25 { 1.3 } else { 0.75 };
        let cx = if loose { r(seed + 8, n) * w } else { (col as f32 + 0.2 + 0.6 * r(seed + 8, n)) / 6. * w };
        let cy = if loose { r(seed + 9, n) * h } else { (row as f32 + 0.2 + 0.6 * r(seed + 9, n)) / 3. * h };
        let f = flyer(art, fw, fh, seed * 7 + n * 13);
        let mut g = Canvas::new(fw + PAD * 2., fh + PAD * 2.);
        g.stamp(f.pixels(), PAD as i32, PAD as i32);
        let (tear, ts) = (r(seed + 10, n), seed + n);
        let (gw, gh) = (g.w(), g.h());
        if tear > 0.35 {
            let (ya, yb) = (PAD + fh * (0.15 + 0.6 * r(ts, 1)), PAD + fh * (0.1 + 0.75 * r(ts, 2)));
            if r(ts, 3) > 0.5 {
                rip(&mut g, (-20., ya), (gw + 20., yb), ts, 17. * u, 14. * u);
            } else {
                rip(&mut g, (gw + 20., yb), (-20., ya), ts, 17. * u, 14. * u);
            }
        }
        if tear > 0.7 {
            rip(&mut g, (PAD + fw * r(ts, 4), -20.), (PAD + fw * r(ts, 5), gh + 20.), ts + 40, 20. * u, 16. * u);
        } else if r(ts, 6) > 0.5 {
            curl(&mut g, (PAD, PAD, fw, fh), (r(ts, 7) * 4.) as i64, (26. + 40. * r(ts, 8)) * u);
        }
        let laid = Print::new(g.done(), Shade { near: 7. * u, far: 0. });
        let tilt = (r(seed + 11, n) - 0.5) * 0.16;
        let [sx, sy, sw, sh] = laid.place(Layer::Near);
        // The shadow falls straight down and right, whatever the bill's tilt.
        for (layer, dx, dy, alpha) in [(Layer::Near, 6. * u, 8. * u, 0.75), (Layer::Sheet, 0., 0., 1.)] {
            c.save();
            c.translate(cx + dx, cy + dy);
            c.rotate(tilt);
            c.translate(-laid.w / 2., -laid.h / 2.);
            c.alpha(alpha);
            let (x, y, pw, ph) = if layer == Layer::Near { (sx, sy, sw, sh) } else { (0., 0., laid.w, laid.h) };
            laid.with(layer, |p| c.image(p, x, y, pw, ph));
            c.restore();
        }
        if r(seed + 12, n) > 0.72 {
            c.save();
            c.translate(cx + (r(ts, 9) - 0.5) * fw * 0.6, cy - fh * 0.46);
            c.rotate((r(ts, 10) - 0.5) * 0.7);
            draw_tape(&mut c, 120. * u, 34. * u);
            c.restore();
        }
    }
    // Stickers, tags, scrawls.
    for i in 0..9i64 {
        let (sx, sy, rad) = (r(seed + 20, i) * w, r(seed + 21, i) * h, (26. + 26. * r(seed + 22, i)) * u);
        let col = [art.inks.a, art.inks.b, WHITE, BLACK][(i % 4) as usize];
        if i % 2 == 1 {
            let ink = if i % 4 == 1 { art.inks.b } else { WHITE };
            stamp(&mut c, sx, sy, rad * 1.5, ink, WORDBITS[(i + spot).rem_euclid(18) as usize], r(seed, i) - 0.5);
        } else {
            c.save();
            c.translate(sx, sy);
            c.rotate((r(seed + 23, i) - 0.5) * 0.8);
            block(&mut c, -rad * 1.8, -rad * 0.6, rad * 3.6, rad * 1.2, col);
            c.text(WORDBITS[(i * 3 + spot).rem_euclid(18) as usize], 0., rad * 0.38, anton(rad * 1.05, on(col)).align(Align::Center).max(rad * 3.3));
            c.restore();
        }
    }
    for i in 0..4i64 {
        let sx = r(seed + 30, i) * w * 0.9;
        let sy = if i % 2 == 1 { 0.03 + 0.1 * r(seed + 31, i) } else { 0.82 + 0.14 * r(seed + 31, i) } * h;
        let pts: Vec<(f32, f32)> = (0..8i64)
            .map(|k| (sx + k as f32 * 48. * u + (r(seed + 32 + i, k) - 0.5) * 80. * u, sy + if k % 2 == 1 { -1. } else { 1. } * (26. + 44. * r(seed + 36 + i, k)) * u))
            .collect();
        spray(&mut c, &pts, [art.inks.a, BLACK, WHITE, art.inks.b][i as usize], (9. + 5. * r(seed, i)) * u, seed + i);
    }
    c.save();
    c.translate(if spot % 2 != 0 { 0.02 } else { 0.9 } * w, h * (0.3 + 0.4 * r(seed, 40)));
    c.rotate(-0.12);
    c.text(art.artist.rsplit(' ').next().unwrap_or(""), 0., 0., Type::new(Face::Marker, 64. * u, WHITE));
    c.restore();
    // The old layers sit back.
    block(&mut c, 0., 0., w, h, Ink(8, 7, 10, 0.44));
    c
}

fn wall(press: &mut Press, art: &Art, spot: i64) -> Option<Arc<Print>> {
    let (key, art) = (format!("pwall:{spot}:{}", art.tag()), art.clone());
    press.get(&key, move || Print::new(wall_canvas(&art, spot).done(), Shade::default()))
}

// --- the hook --- //

/// The words of one poster of the montage.
#[derive(Clone)]
struct Chunk {
    start: f64,
    words: Vec<String>,
    acc: Vec<bool>,
}

/// Words of a hook line gathered into posters of one or two words, none shorter than a third of a second.
fn chunks(line: &Sung) -> Vec<Chunk> {
    let mut out: Vec<Chunk> = Vec::new();
    for w in &line.words {
        let text = clean(&w.text);
        if text.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(c) if w.start - c.start < 0.45 || (c.words.len() < 2 && c.words.concat().chars().count() + w.text.chars().count() <= 9 && w.start - c.start < 0.8) => {
                c.words.push(text);
                c.acc.push(w.accent);
            }
            _ => out.push(Chunk { start: w.start, words: vec![text], acc: vec![w.accent] }),
        }
    }
    out
}

/// A full-bleed poster for the montage: one or two words, giant. `low` leaves room for a backing strip.
fn bleed(c: &mut Canvas, art: &Art, v: i64, chunk: &Chunk, seed: i64, low: bool) {
    let (w, h) = (art.w, art.h);
    let (u, keep) = (h / 900., if low { h * 0.13 } else { 0. });
    let m = 34. * u;
    let v = v.rem_euclid(4);
    let s = scheme(art.inks, [1, 3, 2, 0][v as usize]);
    let (title, artist) = (&*art.title, &*art.artist);
    block(c, 0., 0., w, h, s.paper);
    let (cx, cw) = [(m, w - 2. * m), (w * 0.43, w * 0.57 - m), (m, w - 2. * m), (m, w * 0.57 - m)][v as usize];
    let img = cover_in(art, &s, 10.);
    match v {
        1 => {
            picture(c, &img, (0., 0., w * 0.4, h), 1.05, 0.5, 0.42);
            block(c, w * 0.4, 0., 10. * u, h, BLACK);
        }
        3 => {
            picture(c, &img, (w * 0.6, 0., w * 0.4, h), 1.05, 0.5, 0.42);
            block(c, w * 0.6 - 10. * u, 0., 10. * u, h, BLACK);
        }
        2 => picture(c, &cover_in(art, &s, 7.), (0., 0., w, h), 1.12, 0.5, 0.47),
        _ => {}
    }
    block(c, cx, m, cw, 58. * u, s.ink);
    c.text(artist, cx + 16. * u, m + 45. * u, anton(42. * u, s.paper).max(cw * 0.5));
    c.text("TONIGHT", cx + cw - 16. * u, m + 45. * u, anton(42. * u, s.paper).align(Align::Right));
    block(c, cx, h - m - 8. * u, cw, 8. * u, s.ink);
    c.text(&format!("{title}  /  {DATE}  /  PEAR HALL  /  DOORS 9PM"), cx + 80. * u, h - m - 24. * u, mono(24. * u, s.ink).max(cw - 300. * u));
    let base = Frame { x: 0., y: 0., w: 0., h: 0., align: 0.5, valign: 0.5, rows: 2, min_rows: 1, ghost: false, ink: s.ink, bar: None, accent: s.accent() };
    let shown = chunk.words.len();
    if v == 2 {
        block(c, cx, h - m - 62. * u, cw, 62. * u, s.paper);
        c.text(&format!("{title}  /  {DATE}  /  PEAR HALL"), cx + 80. * u, h - m - 22. * u, mono(28. * u, s.ink).max(cw - 100. * u));
        let f = Frame { x: m * 2., y: h * 0.59, w: w - m * 4., h: h * 0.33 - keep, valign: 1., rows: 1, bar: Some(s.paper), ..base };
        draw_type(c, &f, &chunk.words, &chunk.acc, shown);
    } else {
        let f = Frame { x: cx + 6. * u, y: m + 90. * u, w: cw - 12. * u, h: h - 2. * m - 180. * u - keep, ..base };
        draw_type(c, &f, &chunk.words, &chunk.acc, shown);
        barcode(c, cx + cw - 186. * u, h - m - 72. * u, 178. * u, 36. * u, seed);
    }
    if v == 0 {
        stamp(c, w - 130. * u, h - 190. * u, 80. * u, s.ink, "SOLD OUT", -0.3);
    }
}

/// How the posters of one hook line are made.
#[derive(Clone, Copy)]
struct Hook {
    line: usize,
    /// Hook lines before it.
    no: usize,
    /// One poster the shader repeats along the wall, not the montage.
    rows: bool,
}

/// Poster `i` of a hook line.
fn hook_print(press: &mut Press, art: &Art, song: &Song, hook: Hook, i: usize, chunk: &Chunk) -> Option<Arc<Print>> {
    let low = song.backing.iter().any(|b| b.start < chunk.start + 0.8 && b.out > chunk.start);
    let (li, n, rows) = (hook.line as i64, i as i64, hook.rows);
    // The lines before count as three posters each, so the schemes go on turning.
    let v = if rows { [0, 2, 1, 3][(i + hook.no / 2) % 4] } else { n + hook.no as i64 * 3 };
    let seed = if rows { li * 11 + n } else { li * 9 + n };
    let key = format!("ph:{rows}:{li}:{i}:{v}:{low}:{}:{:?}:{}", chunk.words.join(" "), chunk.acc, art.tag());
    let (art, chunk) = (art.clone(), chunk.clone());
    press.get(&key, move || {
        let (w, h, u) = (art.w, art.h, art.h / 900.);
        let mut c = Canvas::new(w, h);
        bleed(&mut c, &art, v, &chunk, seed, low);
        if rows {
            c.stroke_rect(1.5, 1.5, w - 3., h - 3., Ink(0, 0, 0, 0.5), 3.);
            return Print::new(c.done(), Shade::default());
        }
        curl(&mut c, (0., 0., w, h), if (n + li) % 2 != 0 { 2 } else { 3 }, 90. * u);
        Print::new(c.done(), Shade { near: 7. * u, far: 47. * u })
    })
}

// --- the break --- //

/// The cover alone on a big sheet: its size.
fn break_size(art: &Art) -> (f32, f32) {
    let h = 0.9 * art.h;
    (h * 0.92, h)
}

/// The whole big sheet in scheme `turn`, before any corner lifts.
fn break_sheet(art: &Art, turn: i64) -> Arc<Pixels> {
    shared(&SHEETS, format!("{turn}:{}", art.tag()), 2, || {
        let (sw, sh) = break_size(art);
        let u = art.h / 900.;
        sheet(sw, sh, |c| {
            let s = scheme(art.inks, turn);
            block(c, 0., 0., sw, sh, s.paper);
            picture(c, &cover_in(art, &s, 10.), (24. * u, 24. * u, sw - 48. * u, sh - 190. * u), 1., 0.5, 0.4);
            c.text(&art.artist, 24. * u, sh - 80. * u, anton(82. * u, s.ink).max(sw - 230. * u));
            c.text(&format!("{}  /  {DATE}  /  PEAR HALL", art.title), 90. * u, sh - 34. * u, mono(24. * u, s.ink).max(sw - 300. * u));
            barcode(c, sw - 196. * u, sh - 118. * u, 170. * u, 56. * u, 5);
        })
        .done()
    })
}

/// The squares that hold the two moving corners (top right, bottom left) on the sheet's canvas.
fn corner_squares(art: &Art) -> [(f32, f32, f32, f32); 2] {
    let (sw, sh) = break_size(art);
    let (cw, ch, u) = ((sw + PAD * 2.).round(), (sh + PAD * 2.).round(), art.h / 900.);
    // Room for the deepest fold with the shadow it throws.
    let (q1, q3) = (((90. + 150. + 90.) * u * 1.3 + 10.).ceil(), ((34. + 24.) * u * 1.3 + 10.).ceil());
    let a = (PAD + q1).min(cw);
    [(cw - a, 0., a, (PAD + q1).min(ch)), (0., (ch - PAD - q3).floor().max(0.), (PAD + q3).min(cw), (PAD + q3).ceil().min(ch))]
}

/// The big sheet without its moving corners.
fn break_body(press: &mut Press, art: &Art, turn: i64) -> Option<Arc<Print>> {
    let (key, art) = (format!("pk:{turn}:{}", art.tag()), art.clone());
    press.get(&key, move || {
        let u = art.h / 900.;
        let mut c = Canvas::on(Pixels::clone(&break_sheet(&art, turn)));
        c.mix(Mix::Cut);
        for (x, y, w, h) in corner_squares(&art) {
            block(&mut c, x, y, w, h, BLACK);
        }
        Print::new(c.done(), Shade { near: 7. * u, far: 57. * u })
    })
}

/// One corner in one state of the wind: the print and where its corner goes on the sheet's canvas.
fn break_corner(press: &mut Press, art: &Art, turn: i64, which: usize, d: f32) -> Option<(Arc<Print>, f32, f32)> {
    let (x, y, w, h) = *corner_squares(art).get(which)?;
    // Two pixels more towards the middle, so no seam shows.
    let (x, y, w, h) = if which == 0 { (x - 2., y, w + 2., h + 2.) } else { (x, y - 2., w + 2., h + 2.) };
    let (key, art) = (format!("pc:{turn}:{which}:{}:{}", d.round(), art.tag()), art.clone());
    let print = press.get(&key, move || {
        let (sw, sh) = break_size(&art);
        let u = art.h / 900.;
        let full = break_sheet(&art, turn);
        let mut c = Canvas::new(w, h);
        c.stamp(&full, -x as i32, -y as i32);
        c.translate(-x, -y);
        curl(&mut c, (PAD, PAD, sw, sh), if which == 0 { 1 } else { 3 }, d);
        Print::new(c.done(), Shade { near: 7. * u, far: 57. * u })
    })?;
    Some((print, x, y))
}

/// The scheme of the big sheet in a break's round.
fn turn_of(round: i64) -> i64 {
    [0, 2, 1][round.rem_euclid(3) as usize]
}

/// The see-through dark film over the wall in a break: one colour, stretched.
fn dim_print(press: &mut Press) -> Option<Arc<Print>> {
    press.get("pdim", || {
        let mut c = Canvas::new(8., 8.);
        block(&mut c, 0., 0., 8., 8., Ink(8, 7, 10, 0.35));
        Print::new(c.done(), Shade::default())
    })
}

/// Asks for what a round of a break opens with, a little before it does.
fn prepare_break(press: &mut Press, art: &Art, spot: i64, round: i64, opens: i64) {
    let turn = turn_of(round);
    wall(press, art, spot + 7 + round);
    break_body(press, art, turn);
    for n in [0, 1] {
        for (which, depth) in folds(art, opens + n, n).into_iter().enumerate() {
            break_corner(press, art, turn, which, depth);
        }
    }
    dim_print(press);
    tape_print(press, 170. * art.h / 900., 46. * art.h / 900.);
}

fn wind(pi: i64) -> f32 {
    [0., 0.35, 0.8, 1., 0.75, 0.9, 0.45, 0.15][pi.div_euclid(2).rem_euclid(8) as usize]
}

/// How deep the two folds are, by the wind and how far the top one has grown (in five steps).
fn folds(art: &Art, pi: i64, n: i64) -> [f32; 2] {
    let grow = ((n as f32 / 30.).clamp(0., 1.) * 4.).round() / 4.;
    let u = art.h / 900.;
    [(90. + 150. * grow + 90. * wind(pi)) * u, (34. + 24. * wind(pi)) * u]
}

// --- small pieces --- //

/// The shadow of a print that is `lift` off the wall (1 = in the air).
fn drop_shadow(out: &mut Vec<Piece>, print: &Arc<Print>, at: Move, lift: f32, u: f32) {
    let (alpha, dx, dy) = (0.75 - 0.25 * lift, (6. + 34. * lift) * u, (8. + 52. * lift) * u);
    let far = if print.place(Layer::Far)[2] > 0. { ((lift - 0.1) / 0.6).clamp(0., 1.) } else { 0. };
    cast(out, print, Layer::Near, at, dx, dy, alpha * (1. - far));
    cast(out, print, Layer::Far, at, dx, dy, alpha * far);
}

fn place(out: &mut Vec<Piece>, print: &Arc<Print>, at: Move, lift: f32, u: f32) {
    drop_shadow(out, print, at, lift, u);
    lay(out, print, at, 1.);
}

/// The middle of a print at (x, y), turned and scaled about it.
fn centred(cam: Move, print: &Print, x: f32, y: f32, rot: f32, scale: f32) -> Move {
    cam.translate(x, y).rotate(rot).scale(scale, scale).translate(-print.w / 2., -print.h / 2.)
}

fn tape_print(press: &mut Press, w: f32, h: f32) -> Option<Arc<Print>> {
    let (w, h) = (w.round(), h.round());
    press.get(&format!("pt:{w}x{h}"), move || {
        let mut c = Canvas::new(w + 16., h + 16.);
        c.translate(c.w() / 2., c.h() / 2.);
        draw_tape(&mut c, w, h);
        Print::new(c.done(), Shade::default())
    })
}

/// Sticky tape of w x h, its middle where `at` puts (0, 0).
fn tape(press: &mut Press, out: &mut Vec<Piece>, at: Move, w: f32, h: f32) {
    if let Some(p) = tape_print(press, w, h) {
        lay(out, &p, at.translate(-p.w / 2., -p.h / 2.), 1.);
    }
}

/// The strip a backing vocal is pasted on.
fn strip(press: &mut Press, art: &Art, text: String) -> Option<Arc<Print>> {
    let (key, art) = (format!("pb:{text}:{}", art.tag()), art.clone());
    press.get(&key, move || {
        let u = art.h / 900.;
        let fs = 66. * u;
        let wd = (em(&text) * fs + 70. * u).min(6000.);
        let col = if art.inks.a == hex(0xf7e000) || art.inks.b == YELLOW { YELLOW } else { WHITE };
        let mut c = Canvas::new(wd + 40. * u, fs * 1.36 + 40. * u);
        c.translate(c.w() / 2., c.h() / 2.);
        let mut pts = jag((-wd / 2., fs * 0.68), (-wd / 2., -fs * 0.68), 3., 6. * u, 8);
        pts.extend(jag((wd / 2., -fs * 0.68), (wd / 2., fs * 0.68), 8., 6. * u, 8));
        c.fill(shape(&pts), col);
        c.text(&text, -wd / 2. + 35. * u, fs * cap_h() / 2., anton(fs, BLACK));
        Print::new(c.done(), Shade { near: 8. * u, far: 30. * u })
    })
}

// --- the frame --- //

/// What a verse line's sheet says; before the first line, the title's.
fn spec(art: &Art, song: &Song, i: i64) -> Spec {
    let line = usize::try_from(i).ok().and_then(|i| song.lines.get(i));
    let Some(l) = line else {
        let words: Vec<String> = art.title.split_whitespace().map(str::to_string).collect();
        let starts = (0..words.len()).map(|k| 0.2 + k as f64 * 0.14).collect();
        return Spec { id: -1, acc: vec![false; words.len()], words, starts, scheme: 0, layout: 1, begin: 0. };
    };
    let said: Vec<(String, &Said)> = l.words.iter().map(|w| (clean(&w.text), w)).filter(|(t, _)| !t.is_empty()).collect();
    Spec {
        id: i,
        acc: said.iter().map(|(_, w)| w.accent).collect(),
        starts: said.iter().map(|(_, w)| w.start).collect(),
        words: said.into_iter().map(|(t, _)| t).collect(),
        scheme: [1, 0, 2, 3][(i % 4) as usize],
        layout: [2, 0, 3, 1][(i % 4) as usize],
        begin: l.start - 0.12,
    }
}

fn hook_of(song: &Song, line: usize) -> Hook {
    let no = song.lines.iter().take(line).filter(|l| l.hook).count();
    Hook { line, no, rows: no % 2 == 1 }
}

/// Asks for the prints of line `j` while the one before it is still up.
fn prepare(press: &mut Press, art: &Art, song: &Song, j: usize) {
    let Some(line) = song.lines.get(j) else { return };
    let spot = (j as i64 + 1) / 3;
    let parts = if line.hook { chunks(line) } else { Vec::new() };
    if !parts.is_empty() {
        let hook = hook_of(song, j);
        if !hook.rows {
            wall(press, art, spot);
        }
        for (i, chunk) in parts.iter().enumerate() {
            hook_print(press, art, song, hook, i, chunk);
        }
        return;
    }
    wall(press, art, spot);
    let j = j as i64;
    let cur = spec(art, song, j);
    let key = cur.key(art);
    verse_body(press, art, &cur, &key);
    for i in 0..cur.words.len() {
        word_print(press, art, &cur, &key, i);
    }
    let before = spec(art, song, j - 1);
    torn(press, art, &before, false);
    torn(press, art, &before, true);
    if j >= 2 {
        torn(press, art, &spec(art, song, j - 2), false);
    }
}

pub fn paint(m: &Moment, press: &mut Press) -> Paste {
    let (w, h, t, song) = (m.w, m.h, m.t, m.song);
    let u = h / 900.;
    let upper = |s: &str, or: &str| -> Arc<str> {
        let s = s.trim();
        if s.is_empty() { or.into() } else { s.to_uppercase().into() }
    };
    let art = Art { cover: m.cover.clone(), inks: inks_for(&m.cover.palette, m.knobs[0]), title: upper(&song.title, "UNTITLED"), artist: upper(&song.artist, "PEAR"), w, h };
    let pi = pose(t);
    // Which line is up, and where we are in the song.
    let li = song.lines.iter().rposition(|l| pose(l.start - 0.12) <= pi);
    let line = li.and_then(|i| song.lines.get(i));
    let li_n = li.map_or(-1, |i| i as i64);
    let next_i = li.map_or(0, |i| i + 1);
    let next = song.lines.get(next_i);
    // When a break follows what is up now, or followed it.
    let coming = match line {
        Some(l) => {
            let from = l.words.last().map_or(l.out, |w| w.end + 1.2).max(l.out + 0.1);
            Some(from).filter(|&from| next.is_none_or(|n| n.start - from > 1.4))
        }
        // Nobody has sung yet: the title has its time, then the cover.
        None => Some(OPENING).filter(|&from| next.is_none_or(|n| n.start - from > 1.4)),
    };
    let quiet_from = coming.filter(|&from| if line.is_some() { t > from } else { t >= from });
    let parts = match line {
        Some(l) if l.hook && quiet_from.is_none() => chunks(l),
        _ => Vec::new(),
    };
    let hook = (!parts.is_empty()).then(|| hook_of(song, next_i.saturating_sub(1)));
    let spot = (li_n + 1).max(0) / 3;

    let mut out = Vec::new();
    let mut text_box = [0.1, 0.1, 0.9, 0.9];
    let mut d: [f32; 9];
    // Stop motion boil: what rests still moves a hair every third pose.
    let bp = pi.div_euclid(3);
    let (bx, by, br) = ((r(bp, 71) - 0.5) * 3.4 * u, (r(bp, 72) - 0.5) * 3.4 * u, (r(bp, 73) - 0.5) * 0.0036);

    if let Some(hook) = hook {
        let (li, start) = (hook.line, line.map_or(0., |l| l.start));
        let k = parts.iter().rposition(|c| pose(c.start) <= pi).unwrap_or(0);
        let n = pi - parts.get(k).map_or(0, |c| pose(c.start)).max(pose(start - 0.08));
        // The line's posters are all made ahead, in the order they come.
        let prints: Vec<_> = parts.iter().enumerate().map(|(i, c)| hook_print(press, &art, song, hook, i, c)).collect();
        let cur = prints.get(k).cloned().flatten();
        if hook.rows {
            if let Some(p) = cur {
                lay(&mut out, &p, Move::NONE.translate(bx - 4. * u, by - 4. * u).scale((w + 8. * u) / w, (h + 8. * u) / h), 1.);
            }
            d = [2., 0.5, 0.5, 0.5, 0.5, 0., (li * 5 + 1) as f32, n as f32, ((pi as f64 / POSES - start) / 4.) as f32];
        } else {
            // Montage: full-bleed posters, slapped one over the other.
            let under = match k.checked_sub(1).and_then(|i| prints.get(i).cloned().flatten()) {
                Some(p) => Some(p),
                None => wall(press, &art, spot),
            };
            if let Some(p) = under {
                lay(&mut out, &p, Move::NONE, 1.);
            }
            let sc = if n <= 0 { 1.045 } else if n == 1 { 0.992 } else { 1. + ((n - 1) as f32 * 0.0015).min(0.02) };
            let side = if k % 2 == 1 { 1. } else { -1. };
            let rot = if n <= 0 { 0.022 * side } else if n == 1 { -0.004 * side } else { 0. };
            if let Some(p) = cur {
                let at = centred(Move::NONE, &p, w / 2. + bx, h / 2. - if n <= 0 { 22. * u } else { 0. } + by, rot + br, sc * 1.006);
                place(&mut out, &p, at, if n <= 0 { 0.8 } else { 0. }, u);
            }
            d = [1., 0.5, 0.5, 0.6, 0.6, rot, (li * 7 + k) as f32, n as f32, 0.];
        }
        prepare(press, &art, song, li + 1);
    } else if let Some(from) = quiet_from {
        // The break: the cover alone on a big sheet, peeling in the wind.
        let round = ((t - from) / ROUND).floor().max(0.) as i64;
        let turn = turn_of(round);
        let n = pi - pose(from + round as f64 * ROUND);
        let push = 1. + (n.max(0) as f32 * 0.0016).min(0.07);
        let cam = Move::NONE.translate(w / 2., h / 2.).scale(push, push).translate(-w / 2., -h / 2.);
        if let Some(p) = wall(press, &art, spot + 7 + round) {
            lay(&mut out, &p, cam, 1.);
        }
        let dim = dim_print(press);
        if let Some(p) = dim {
            lay(&mut out, &p, Move::NONE.translate(-w * 0.1, -h * 0.1).scale(w * 1.2 / p.w, h * 1.2 / p.h), 1.);
        }
        let (sw, sh) = break_size(&art);
        let rot = -0.025 + 0.004 * wind(pi);
        let lift = if n <= 0 { 1. } else if n == 1 { 0.3 } else { 0. };
        let cx = w * 0.5 + bx + if n <= 0 { 80. * u } else { 0. };
        let cy = h * 0.5 + by - if n <= 0 { 160. * u } else { 0. };
        let body = break_body(press, &art, turn);
        let [top, low] = folds(&art, pi, n);
        let corners = [break_corner(press, &art, turn, 0, top), break_corner(press, &art, turn, 1, low)];
        // The corners of the wind's next step.
        for (which, depth) in folds(&art, pi + 2, n + 2).into_iter().enumerate() {
            break_corner(press, &art, turn, which, depth);
        }
        if let Some(body) = body {
            let at = centred(cam, &body, cx, cy, rot + if n <= 0 { 0.14 } else { 0. }, 1.);
            drop_shadow(&mut out, &body, at, lift, u);
            for (p, x, y) in corners.iter().flatten() {
                drop_shadow(&mut out, p, at.translate(*x, *y), lift, u);
            }
            lay(&mut out, &body, at, 1.);
            for (p, x, y) in corners.iter().flatten() {
                lay(&mut out, p, at.translate(*x, *y), 1.);
            }
        }
        tape(press, &mut out, cam.translate(w * 0.5 - sw * 0.44, h * 0.5 - sh * 0.5 + 6. * u).rotate(-0.7), 170. * u, 46. * u);
        d = [0., 0.5 + (cx / w - 0.5) * push, 0.5 + (cy / h - 0.5) * push, sw * push / 2. / w, sh * push / 2. / h, rot, 3., n as f32, 0.];
        // The next round's sheet, if the break lasts that long.
        let renew = from + (round + 1) as f64 * ROUND;
        if renew - t < 4. && next.is_none_or(|n| n.start > renew) {
            prepare_break(press, &art, spot, round + 1, pose(renew));
        }
        prepare(press, &art, song, next_i);
    } else {
        // The verse: a sheet per line, slapped over the torn rest of the one before.
        let (sw, sh) = Spec::size(&art);
        let geo = |i: i64| (w * (0.5 + (r(i + 9, 1) - 0.5) * 0.04), h * (0.49 + (r(i + 9, 2) - 0.5) * 0.03), (r(i + 9, 3) - 0.5) * 0.045);
        let cur = spec(&art, song, li_n);
        let n = pi - pose(cur.begin);
        let (gx, gy, g_rot) = geo(li_n);
        // Drift of the camera, on the poses: a slow push towards the sheet.
        let age = (pi as f64 / POSES - cur.begin).max(0.) as f32;
        let quarter = li.map_or(0, |i| i % 4);
        let far = if li.is_none() { 1. } else { [1.04, 0.93, 1.1, 0.98][quarter] };
        let push = far * (1. + (age * 0.009).min(0.035));
        let lean = if li.is_none() { 0. } else { [0.012, -0.02, 0., 0.022][quarter] };
        let cam = Move::NONE.translate(w / 2., h / 2.).rotate(lean).scale(push, push).translate(-w / 2., -h / 2.);
        if let Some(p) = wall(press, &art, spot) {
            lay(&mut out, &p, cam.translate(-w * 0.07, -h * 0.07).scale(1.14, 1.14), 1.);
        }
        // What is left of the two sheets before: their lower or side parts, torn.
        for back in [2, 1] {
            let i = li_n - back;
            if i < -1 || (back == 2 && i < 0) {
                continue;
            }
            let old = spec(&art, song, i);
            let (ox, oy, o_rot) = geo(i);
            let side = if i % 2 != 0 { 1. } else { -1. };
            let off = if back == 1 { 1. } else { 1.7 };
            if let Some(p) = torn(press, &art, &old, false) {
                let at = centred(cam, &p, ox + side * 30. * u * off, oy + 16. * u * off, o_rot * 2. * off, 1.);
                place(&mut out, &p, at, 0., u);
            }
            if back == 1 {
                // Being ripped off: the part above the tear is pulled away in a few poses.
                let part = torn(press, &art, &old, true);
                if let Some(p) = part.filter(|_| n < 4) {
                    let dir = if i % 2 != 0 { -1. } else { 1. };
                    let f = [0.05, 0.16, 0.42, 0.85][n.clamp(0, 3) as usize];
                    let at = centred(cam, &p, ox + dir * f * w * 0.55, oy - f * h * 0.32, o_rot + dir * f * 0.5, 1.);
                    place(&mut out, &p, at, 0.5 + f, u);
                }
            }
        }
        // The new one: in the air, hits, overshoots, settles. The old sheet rips first; the new one comes in over it.
        let land: [f32; 5] = match n {
            ..=0 if li.is_some() => [-0.03, -1.1, 0.14, 1.08, 1.],
            1 => [-0.02, -0.4, 0.11, 1.07, 1.],
            2 => [0., -0.06, 0.035, 1.03, 0.45],
            3 => [0., 0.012, -0.012, 0.992, 0.],
            4 => [0., -0.004, 0.004, 1.003, 0.],
            _ => [0., 0., 0., 1., 0.],
        };
        let dir = if li_n % 2 != 0 { -1. } else { 1. };
        let (cx, cy, rot) = (gx + land[0] * w * dir, gy + land[1] * h, g_rot + land[2] * dir);
        let settled = li.is_none() && pi < 2;
        let key = cur.key(&art);
        if let Some(body) = verse_body(press, &art, &cur, &key) {
            let at = if settled { centred(cam, &body, gx, gy, g_rot, 1.) } else { centred(cam, &body, cx + bx, cy + by, rot + br, land[3]) };
            place(&mut out, &body, at, if settled { 0. } else { land[4] }, u);
            for (i, start) in cur.starts.iter().enumerate() {
                let word = word_print(press, &art, &cur, &key, i);
                if let Some((p, x, y)) = word.filter(|_| settled || pose(*start) <= pi) {
                    lay(&mut out, &p, at.translate(x, y), 1.);
                }
            }
        }
        // Tape across the top corners once it is down.
        if n < 4 {
            tape_print(press, 190. * u, 46. * u);
        } else {
            let turn = if li_n % 2 != 0 { 1. } else { -1. };
            let (x, y) = Move::NONE.translate(cx, cy).rotate(rot).point(turn * sw * 0.47, -sh * 0.49);
            tape(press, &mut out, cam.translate(x, y).rotate(rot + turn * 0.75), 190. * u, 46. * u);
        }
        let (qx, qy) = cam.point(cx, cy);
        let since = if li.is_none() { 40 } else { (n - 2).max(0) };
        d = [0., qx / w, qy / h, sw * push / 2. / w, sh * push / 2. / h, rot + lean, (li_n + 2) as f32, since as f32, 0.];
        text_box = [0.5 - sw / w / 2., 0.5 - sh / h / 2., 0.5 + sw / w / 2., 0.5 + sh / h / 2.];
        prepare(press, &art, song, next_i);
    }

    if let Some(from) = coming.filter(|&from| quiet_from.is_none() && from - t < 4.) {
        prepare_break(press, &art, spot, 0, pose(from));
    }

    // Backing vocals: a strip pasted across the bottom. Only the newest: two strips would lie on each other.
    let text = |b: &Sung, shown: usize| b.words.iter().take(shown).map(|w| w.text.to_uppercase()).collect::<Vec<_>>().join(" ");
    // The first word of a strip that is about to come.
    if let Some(b) = song.backing.iter().find(|b| b.start > t && b.start - t < 2. && !b.words.is_empty()) {
        strip(press, &art, text(b, 1));
    }
    let backing = m.backing.iter().filter_map(|&i| song.backing.get(i)).rfind(|b| pose(b.start) <= pi);
    if let Some(b) = backing {
        let n = pi - pose(b.start);
        let shown = b.words.iter().filter(|w| pose(w.start) <= pi).count();
        if shown > 0 {
            if shown < b.words.len() {
                strip(press, &art, text(b, shown + 1));
            }
            if let Some(p) = strip(press, &art, text(b, shown)) {
                let turn = -0.05 + if n <= 0 { 0.12 } else if n == 1 { 0.015 } else { 0. };
                let at = centred(Move::NONE, &p, w * if hook.is_some() { 0.66 } else { 0.64 }, h * 0.915 + if n <= 0 { -34. * u } else { 0. }, turn, 1.);
                cast(&mut out, &p, if n <= 0 { Layer::Far } else { Layer::Near }, at, 7. * u, 10. * u, 0.7);
                lay(&mut out, &p, at, 1.);
            }
        }
    }

    let mut notes = [0f32; 16];
    d[6] = d[6].rem_euclid(64.);
    for (note, v) in notes.iter_mut().zip(d) {
        *note = v;
    }
    Paste { pieces: out, text_box: Some(text_box), notes }
}
