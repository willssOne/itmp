//! Xerox: the words pasted up by hand, shot on twos (12 poses a second). A torn strip lands in four poses (in the air,
//! touching down, overshooting, settled), then boils by a hair every 2 or 3 poses. Nothing fades: a strip is there or it
//! is not, and a leaving line is lifted off in poses. The word zones and the spots for the receipt, labels and tags are
//! the same numbers as the scene's shader uses.

use std::cell::RefCell;
use std::f32::consts::TAU;
use std::rc::Rc;
use std::sync::Arc;

use super::canvas::*;
use super::words::right_to_left;

const PAPER: Ink = hex(0xfbfbf7);
const BLACKP: Ink = hex(0x0a0a0a);
const INKW: Ink = hex(0xf7f5ee);
const INK: Ink = hex(0x000000);
const TAPE: Ink = hex(0xefeee4);
const SLIP: Ink = hex(0xf4f3ea);
const POSES: f64 = 12.;
/// Seconds a line that left is still being lifted off.
const LEAVE: f64 = 0.34;

/// Where the words sit per composition (x, y, w, h in 0..1, y down).
const COMP: [[f32; 4]; 5] = [[0.05, 0.14, 0.5, 0.68], [0.45, 0.14, 0.5, 0.68], [0.04, 0.36, 0.8, 0.28], [0.05, 0.42, 0.9, 0.5], [0.42, 0.1, 0.54, 0.8]];
const HOOKB: [f32; 4] = [0.01, 0.03, 0.98, 0.8];
const TITLEB: [f32; 4] = [0.03, 0.2, 0.5, 0.42];
/// Spots (centres) for the receipt (with its turn), a backing-vocal label, a price tag and a struck-out word.
const RECEIPT: [(f32, f32, f32); 5] = [(0.86, 0.8, 0.05), (0.13, 0.8, -0.05), (0.88, 0.82, 0.04), (0.1, 0.84, -0.04), (0.14, 0.82, -0.05)];
const BACK: [(f32, f32); 5] = [(0.22, 0.9), (0.74, 0.9), (0.5, 0.2), (0.84, 0.06), (0.2, 0.92)];
const TAG: [(f32, f32); 5] = [(0.82, 0.14), (0.2, 0.14), (0.16, 0.8), (0.3, 0.06), (0.82, 0.2)];
const STRIKE: [(f32, f32); 5] = [(0.7, 0.06), (0.3, 0.92), (0.12, 0.42), (0.94, 0.4), (0.6, 0.9)];
const TAGS: [&str; 8] = ["$9.99", "2 FOR 1", "NO CAP", "SOLD OUT", "AS IS", "NEW", "$4.20", "FREE"];
const STRIKES: [&str; 6] = ["not", "so", "sorry", "stop", "never", "wait"];

fn pose_of(t: f64) -> i64 {
    (t * POSES + 1e-3).floor() as i64
}

fn rnd(a: i64, b: i64, c: i64) -> f32 {
    hash(a * 97 + c * 13 + 5, b * 31 + 7)
}

/// The accent, the cover's main colour or a clearly stronger one: darkened to read on white paper, and bright for
/// hook strips.
fn spots(palette: &[[f32; 3]; 5]) -> (Ink, Ink) {
    let light = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let top = |c: [f32; 3]| c[0].max(c[1]).max(c[2]);
    let (mut best, mut score) = (palette[0], -9.);
    for (i, p) in palette.iter().enumerate() {
        let (mx, mn) = (top(*p), p[0].min(p[1]).min(p[2]));
        let d = mx - mn;
        let sat = if mx > 1e-3 { d / mx } else { 0. };
        let hue = if d < 1e-5 {
            -1.
        } else {
            let h = if mx == p[0] { ((p[1] - p[2]) / d) % 6. } else if mx == p[1] { (p[2] - p[0]) / d + 2. } else { (p[0] - p[1]) / d + 4. };
            (h * 60. + 360.) % 360.
        };
        // Yellows darken to olive on paper, so they are passed over when another colour will do.
        let main = if i == 0 { 0.3 } else { 0. };
        let sc = sat + main + 0.5 * light(*p).min(0.5) - if (35. ..=110.).contains(&hue) { 1. } else { 0. };
        if sc > score {
            (best, score) = (*p, sc);
        }
    }
    // Pushed away from its grey first, so the darkened accent keeps its chroma.
    let grey = light(best);
    let vivid = best.map(|v| (grey + (v - grey) * 1.8).max(0.));
    let mx = top(vivid).max(1e-3);
    let full = vivid.map(|v| v / mx);
    let l = light(full);
    let deep = full.map(|v| v * (0.085 / l.max(1e-3)).min(1.));
    let ink = |c: [f32; 3]| {
        let e = |v: f32| (255. * v.clamp(0., 1.).powf(1. / 2.2)).round() as u8;
        Ink(e(c[0]), e(c[1]), e(c[2]), 1.)
    };
    (ink(deep), ink(full))
}

/// One face per word. Blackletter only for short words that still read in it.
fn face_for(i: usize, raw: &str, accent: bool, hook: bool) -> Face {
    if accent {
        return Face::Serif;
    }
    let black = ["AS", "ME", "SO", "GO", "BE", "OH", "THE", "WE"].contains(&raw.to_uppercase().as_str());
    if hook {
        return if black { Face::Black } else if i % 2 == 1 { Face::Anton } else { Face::Bold };
    }
    if black && i % 3 == 1 {
        return Face::Black;
    }
    [Face::Bold, Face::Anton, Face::Bold, Face::Marker, Face::Bold][i % 5]
}

/// One laid-out word: its centre, the width of its strip, its size and turn.
struct Word {
    i: usize,
    text: String,
    face: Face,
    acc: bool,
    x: f32,
    y: f32,
    w: f32,
    fs: f32,
    rot: f32,
}

/// Greedy rows of at most `limit` wide, as ranges of the widths.
fn wrap(widths: &[f32], limit: f32, gap: f32) -> Vec<(usize, usize, f32)> {
    let mut rows: Vec<(usize, usize, f32)> = Vec::new();
    for (i, w) in widths.iter().enumerate() {
        match rows.last_mut() {
            Some(row) if row.2 + gap + w <= limit => (row.1, row.2) = (i + 1, row.2 + gap + w),
            _ => rows.push((i, i + 1, *w)),
        }
    }
    rows
}

/// Lays the words out in rows that fill `area`: the largest size whose balanced rows fit.
fn set_out(words: &[(&str, bool)], area: [f32; 4], w: f32, h: f32, hook: bool) -> Vec<Word> {
    let (max_w, max_h) = (area[2] * w, area[3] * h);
    let items: Vec<(String, Face, bool, f32)> = words
        .iter()
        .enumerate()
        .map(|(i, (text, acc))| {
            let raw = text.trim_end_matches([',', '.', ';', ':', '!', '?']);
            let face = face_for(i, raw, *acc, hook);
            let text = if face == Face::Serif { text.to_lowercase() } else { raw.to_uppercase() };
            let em = width(face, &text) * if *acc { 1.1 } else { 1. } + 0.24;
            (text, face, *acc, em)
        })
        .collect();
    if items.is_empty() {
        return Vec::new();
    }
    let mut size = max_h.min(max_w / 1.6);
    let mut widths = vec![0.; items.len()];
    while size > 8. {
        let (s, gap) = (size, size * 0.18);
        size *= 0.98;
        let most = (max_h / (s * 1.04)).floor();
        for (to, item) in widths.iter_mut().zip(&items) {
            *to = item.3 * s;
        }
        if most < 1. || wrap(&widths, max_w, gap).len() > most as usize {
            continue;
        }
        let (mut lo, mut hi) = (0., max_w);
        for _ in 0..16 {
            let mid = (lo + hi) / 2.;
            if wrap(&widths, mid, gap).len() <= most as usize { hi = mid } else { lo = mid }
        }
        let rows = wrap(&widths, hi, gap);
        if rows.iter().any(|r| r.2 > max_w) {
            continue;
        }
        let top = area[1] * h + (max_h - rows.len() as f32 * s * 1.04) / 2.;
        let mut out = Vec::with_capacity(items.len());
        let rtl = words.iter().filter(|(text, _)| right_to_left(text)).count() * 2 > words.len();
        for (ri, (from, to, wide)) in rows.into_iter().enumerate() {
            let left = area[0] * w + (max_w - wide) / 2.;
            let mut x = left;
            let y = top + ri as f32 * s * 1.04 + s * 0.52;
            for i in from..to {
                let (Some((text, face, acc, _)), Some(&pw)) = (items.get(i), widths.get(i)) else { continue };
                let rot = (rnd(ri as i64, i as i64, 3) - 0.5) * if hook { 0.06 } else { 0.08 };
                let middle = if rtl { left + wide - (x - left) - pw / 2. } else { x + pw / 2. };
                out.push(Word { i, text: text.clone(), face: *face, acc: *acc, x: middle, y, w: pw, fs: s * if *acc { 1.1 } else { 1. }, rot });
                x += pw + gap;
            }
        }
        return out;
    }
    Vec::new()
}

/// The last few layouts, newest last: a line is asked for on every pose.
type Layouts = Vec<(String, Rc<Vec<Word>>)>;

fn layout(words: &[(&str, bool)], area: [f32; 4], w: f32, h: f32, hook: bool) -> Rc<Vec<Word>> {
    thread_local!(static KEPT: RefCell<Layouts> = const { RefCell::new(Vec::new()) });
    let key = format!("{words:?} {area:?} {w} {h} {hook}");
    KEPT.with(|kept| {
        if let Some(hit) = kept.borrow().iter().find(|(k, _)| *k == key) {
            return hit.1.clone();
        }
        let set = Rc::new(set_out(words, area, w, h, hook));
        let mut kept = kept.borrow_mut();
        if kept.len() >= 12 {
            kept.remove(0);
        }
        kept.push((key, set.clone()));
        set
    })
}

/// How a piece is held: offset and turn on top of its own, scale, height (0 flat .. 1 in the air), and whether it rests.
#[derive(Clone, Copy)]
struct Pose {
    dy: f32,
    rot: f32,
    sc: f32,
    sh: f32,
    rest: bool,
}

const REST: Pose = Pose { dy: 0., rot: 0., sc: 1., sh: 0.15, rest: true };

/// Where a piece is in its landing, `n` poses after it began; None before that.
fn landing(n: i64, seed: i64) -> Option<Pose> {
    let side = if rnd(seed, 13, 0) < 0.5 { -1. } else { 1. };
    Some(match n {
        i64::MIN..=-1 => return None,
        0 => Pose { dy: -0.9, rot: 0.42 * side, sc: 1.12, sh: 1., rest: false },
        1 => Pose { dy: 0., rot: 0.03 * side, sc: 1., sh: 0.35, rest: false },
        2 => Pose { dy: 0., rot: -0.025 * side, sc: 1.015, sh: 0.2, rest: false },
        _ => REST,
    })
}

/// Lifted off: up, turned, a bigger shadow for one pose.
fn lift_off(seed: i64) -> Pose {
    Pose { dy: -0.24, rot: if rnd(seed, 14, 0) < 0.5 { -0.14 } else { 0.14 }, sc: 1.05, sh: 1., rest: false }
}

/// A leaving piece: at rest before its turn `q`, lifted on it, gone after.
fn leaving_pose(q: i64, seed: i64) -> Option<Pose> {
    match q {
        i64::MIN..=-1 => Some(REST),
        0 => Some(lift_off(seed)),
        _ => None,
    }
}

/// A piece of paper with ragged edges, centred on (0, 0).
fn torn(w: f32, h: f32, seed: i64) -> Option<Path> {
    let corners = [(-w / 2., -h / 2.), (w / 2., -h / 2.), (w / 2., h / 2.), (-w / 2., h / 2.), (-w / 2., -h / 2.)];
    let mut points = Vec::with_capacity(20);
    for (c, side) in corners.windows(2).enumerate() {
        let &[(x0, y0), (x1, y1)] = side else { continue };
        for k in 0..5 {
            let (t, n) = (k as f32 / 5., c as i64 * 5 + k);
            points.push((x0 + (x1 - x0) * t + (rnd(seed, n, 1) - 0.5) * w * 0.012, y0 + (y1 - y0) * t + (rnd(seed, n, 2) - 0.5) * h * 0.07));
        }
    }
    shape(&points)
}

/// A card: where it lies, its size, its unit for offsets and shadows, its turn, its paper (none: only what is on it)
/// and the number its dice are thrown with.
struct Card {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    u: f32,
    rot: f32,
    fill: Option<Ink>,
    seed: i64,
}

/// Asks for the card's prints (both torn edges) and, when it is held somewhere, lays it and its shadow down.
/// `name` tells what `inner` draws, centred on the card.
fn card(out: &mut Vec<Piece>, press: &mut Press, c: Card, held: Option<Pose>, pi: i64, name: &str, inner: impl Fn(&mut Canvas) + Clone + Send + 'static) {
    let Card { x, y, w, h, u, rot, fill, seed } = c;
    // The boil: a hair of shift and turn, and the other torn edge, every 2 or 3 poses.
    let (mut dx, mut dy, mut dr, mut edge) = (0., 0., 0., 0);
    if held.is_some_and(|l| l.rest) {
        let bp = pi.div_euclid(if rnd(seed, 21, 0) > 0.5 { 3 } else { 2 });
        dx = (hash(bp * 3 + seed, 31) - 0.5) * 0.012;
        dy = (hash(bp * 5 + seed, 32) - 0.5) * 0.012;
        dr = (hash(bp * 7 + seed, 33) - 0.5) * 0.02;
        edge = ((bp as f64 * 0.37).floor() as i64).rem_euclid(2);
    }
    let mut print = None;
    for v in 0..if fill.is_some() { 2 } else { 1 } {
        let key = format!("xerox {name} {w:.1} {h:.1} {u:.1} {fill:?} {seed} {v}");
        let inner = inner.clone();
        let got = press.get(&key, move || {
            let pad = u * 0.25 + w * 0.02 + 4.;
            let mut cv = Canvas::new(w + pad * 2., h + pad * 2.);
            cv.translate(cv.w() / 2., cv.h() / 2.);
            if let Some(ink) = fill {
                cv.fill(torn(w, h, seed + v), ink);
            }
            inner(&mut cv);
            let shade = if fill.is_some() { Shade { near: u * 0.085, far: u * 0.34 } } else { Shade::default() };
            Print::new(cv.done(), shade)
        });
        if v == edge || fill.is_none() && v == 0 {
            print = got;
        }
    }
    let (Some(l), Some(print)) = (held, print) else { return };
    let at = Move::NONE.translate(x + dx * u, y + (l.dy + dy) * u).rotate(rot + l.rot + dr).scale(l.sc, l.sc).translate(-print.w / 2., -print.h / 2.);
    let layer = if l.sh > 0.5 { Layer::Far } else { Layer::Near };
    cast(out, &print, layer, at, u * 0.03 * (1. + l.sh), u * (0.03 + 0.1 * l.sh), 0.2 + 0.4 * l.sh);
    lay(out, &print, at, 1.);
}

/// What every piece of a moment shares.
struct Sheet<'a> {
    out: Vec<Piece>,
    press: &'a mut Press,
    w: f32,
    h: f32,
    k: f32,
    pi: i64,
    deep: Ink,
    lamp: Ink,
}

impl Sheet<'_> {
    /// One laid-out word on its strip.
    fn paste(&mut self, p: &Word, hook: bool, held: Option<Pose>, key: i64) {
        let h = p.fs * 0.9;
        let seed = p.i as i64 + 3 + key * 13;
        let fill = if !hook { PAPER } else if p.acc { self.lamp } else { BLACKP };
        let ink = if hook { if p.acc { BLACKP } else { INKW } } else if p.acc { self.deep } else { INK };
        let c = Card { x: p.x, y: p.y, w: p.w, h, u: p.fs, rot: p.rot, fill: Some(fill), seed };
        let (text, face, fs, pw) = (p.text.clone(), p.face, p.fs, p.w);
        let name = format!("word {face:?} {fs:.1} {ink:?} {text}");
        card(&mut self.out, self.press, c, held, self.pi, &name, move |cv| {
            if rnd(seed, 9, 2) > 0.55 {
                cv.rect(-pw * 0.18, -h / 2. - fs * 0.06, pw * 0.36, fs * 0.12, TAPE);
            }
            cv.text(&text, 0., fs * 0.05, Type::new(face, fs, ink).align(Align::Center).middle());
        });
    }

    /// A marker ring round a word.
    fn ring(&mut self, p: &Word, ink: Ink, key: i64, show: bool) {
        let (i, w, fs) = (p.i as i64, p.w, p.fs);
        let name = format!("xerox ring {i} {key} {w:.1} {fs:.1} {ink:?}");
        let got = self.press.get(&name, move || {
            let mut cv = Canvas::new((w + fs * 0.7) * 1.04 + 8., fs * 1.6 + 8.);
            cv.translate(cv.w() / 2., cv.h() / 2.);
            for k in 0..2 {
                let kf = k as f32;
                let (rx, ry) = (w / 2. + fs * (0.22 + 0.04 * kf), fs * (0.62 + 0.05 * kf));
                let points: Vec<(f32, f32)> = (0..=28)
                    .map(|n| {
                        let t = n as f32 / 28. * TAU * (1. + 0.04 * kf);
                        (t.cos() * rx * (1. + (rnd(i, n, 11 + k + key) - 0.5) * 0.03), t.sin() * ry)
                    })
                    .collect();
                cv.stroke(track(&points), ink, fs * 0.075, true);
            }
            Print::new(cv.done(), Shade::default())
        });
        if let (true, Some(print)) = (show, got) {
            lay(&mut self.out, &print, Move::NONE.translate(p.x, p.y).rotate(p.rot).translate(-print.w / 2., -print.h / 2.), 1.);
        }
    }

    /// A quick stroke under a line's last word.
    fn underline(&mut self, p: &Word, ink: Ink, show: bool) {
        let (w, fs) = (p.w, p.fs);
        let pad = fs * 0.08 + 2.;
        let name = format!("xerox under {w:.1} {fs:.1} {ink:?}");
        let got = self.press.get(&name, move || {
            let mut cv = Canvas::new(w * 0.82 + pad * 2., fs * 0.03 + pad * 2.);
            cv.stroke(track(&[(pad, pad + fs * 0.02), (pad + w * 0.82, pad + fs * 0.01 + fs * 0.02)]), ink, fs * 0.07, true);
            Print::new(cv.done(), Shade::default())
        });
        if let (true, Some(print)) = (show, got) {
            lay(&mut self.out, &print, Move::NONE.translate(p.x - w * 0.4 - pad, p.y + fs * 0.6 - pad), 1.);
        }
    }

    /// A thermal receipt: the song and its running time.
    fn receipt(&mut self, song: &Song, comp: usize, held: Option<Pose>) {
        let (k, deep) = (self.k, self.deep);
        let (rx, ry, rot) = RECEIPT[comp % 5];
        let (w, h) = (250. * k, 360. * k);
        let time = if song.len > 0. { format!("{}:{:02}", (song.len / 60.).floor() as i64, (song.len % 60.).floor() as i64) } else { "3:12".into() };
        let short = |s: &str| s.to_uppercase().chars().take(24).collect::<String>().trim_end().to_string();
        let rows: [(String, String); 7] = [
            ("RECEIPT".into(), String::new()),
            (short(&song.title), String::new()),
            (short(&song.artist), String::new()),
            (String::new(), String::new()),
            ("RUN TIME".into(), time.clone()),
            ("TOTAL".into(), time),
            ("THANK YOU".into(), String::new()),
        ];
        let name = format!("receipt {deep:?} {rows:?}");
        let c = Card { x: rx * self.w, y: ry * self.h, w, h, u: h * 0.5, rot, fill: Some(SLIP), seed: 77 };
        card(&mut self.out, self.press, c, held, self.pi, &name, move |cv| {
            let t = Type::new(Face::Mono, 21. * k, INK).middle();
            for (i, (a, b)) in rows.iter().enumerate() {
                let y = -h / 2. + (44. + i as f32 * 36.) * k;
                cv.text(a, -w / 2. + 20. * k, y, t.max(w - 40. * k));
                if !b.is_empty() {
                    cv.text(b, w / 2. - 20. * k, y, t.align(Align::Right));
                }
            }
            cv.rect(-w / 2. + 20. * k, -h / 2. + 300. * k, w - 40. * k, 5. * k, deep);
        });
    }

    /// The small paper thing a verse line brings: a price tag on even lines, a struck-out word on odd ones.
    fn extra(&mut self, line: usize, comp: usize, held: Option<Pose>) {
        let (k, deep) = (self.k, self.deep);
        let seed = 300 + line as i64 * 7;
        let rot = (rnd(seed, 7, 0) - 0.5) * 0.22;
        let tag = line % 2 == 0;
        let ((ax, ay), text) = if tag { (TAG[comp % 5], TAGS[line % TAGS.len()]) } else { (STRIKE[comp % 5], STRIKES[line % STRIKES.len()]) };
        let (w, h) = if tag { (210. * k, 100. * k) } else { ((text.len() as f32 * 34. + 70.) * k, 84. * k) };
        let c = Card { x: ax * self.w, y: ay * self.h, w, h, u: h, rot, fill: Some(PAPER), seed };
        let name = format!("extra {tag} {deep:?} {text}");
        card(&mut self.out, self.press, c, held, self.pi, &name, move |cv| {
            if tag {
                cv.fill(circle(-w / 2. + 22. * k, 0., 9. * k), deep);
                cv.text(text, 14. * k, 3. * k, Type::new(Face::Anton, 50. * k, INK).align(Align::Center).middle());
            } else {
                cv.text(text, 0., 3. * k, Type::new(Face::Serif, 54. * k, INK).align(Align::Center).middle());
                cv.stroke(track(&[(-w * 0.46, h * 0.12), (w * 0.46, -h * 0.12)]), deep, 7. * k, true);
            }
        });
    }

    /// A backing vocal's small label, where the page has room.
    fn label(&mut self, b: &Sung, comp: usize, hook: bool) {
        let n = self.pi - pose_of(b.start);
        let text = b.words.iter().map(|w| w.text.to_lowercase()).collect::<Vec<_>>().join(" ");
        if text.trim().is_empty() {
            return;
        }
        let tenth = (b.start * 10. + 0.5).floor() as i64;
        let (ax, ay) = if hook { (0.5, 0.9) } else { BACK[comp % 5] };
        let fs = 58. * self.k;
        let (w, h) = (width(Face::Serif, &text) * fs + fs * 0.8, fs * 1.5);
        let (fill, ink) = if hook { (None, INKW) } else { (Some(self.lamp), INK) };
        let c = Card { x: ax * self.w, y: ay * self.h, w, h, u: h, rot: if hook { 0. } else { -0.035 }, fill, seed: tenth + 40 };
        let name = format!("label {fs:.1} {ink:?} {text}");
        card(&mut self.out, self.press, c, landing(n, tenth), self.pi, &name, move |cv| {
            cv.text(&text, 0., fs * 0.05, Type::new(Face::Serif, fs, ink).align(Align::Center).middle());
        });
    }

    /// The title pasted on word by word, the artist on a strip above it.
    /// The title card, `since` seconds after it was called for.
    fn title(&mut self, song: &Song, since: f64) {
        let pi = pose_of(since);
        let words: Vec<(&str, bool)> = song.title.split_whitespace().map(|w| (w, false)).collect();
        let pieces = layout(&words, TITLEB, self.w, self.h, false);
        for p in pieces.iter() {
            let n = pi - pose_of(0.35 + p.i as f64 * 0.13);
            self.paste(p, false, landing(n, p.i as i64 + 90), 90);
        }
        let Some(first) = pieces.first() else { return };
        let aw = song.artist.to_uppercase();
        if aw.trim().is_empty() {
            return;
        }
        let top = pieces.iter().map(|p| p.y - p.fs * 0.5).fold(f32::MAX, f32::min);
        let left = pieces.iter().map(|p| p.x - p.w / 2.).fold(f32::MAX, f32::min);
        let size = (30. * self.k).max(first.fs * 0.5);
        let (w, h) = (width(Face::Marker, &aw) * size + size * 0.7, size * 1.5);
        let c = Card { x: left + w / 2., y: top - h * 0.45, w, h, u: h, rot: -0.035, fill: Some(self.lamp), seed: 91 };
        let name = format!("artist {size:.1} {aw}");
        card(&mut self.out, self.press, c, landing(pi - pose_of(0.9), 91), self.pi, &name, move |cv| {
            cv.text(&aw, 0., size * 0.05, Type::new(Face::Marker, size, INK).align(Align::Center).middle());
        });
    }
}

fn words_of(line: &Sung) -> Vec<(&str, bool)> {
    line.words.iter().map(|w| (w.text.as_str(), w.accent)).collect()
}

/// The pasted-up page at this moment.
pub fn paint(m: &Moment, press: &mut Press) -> Paste {
    let cover = Arc::clone(m.cover);
    let (deep, lamp) = spots(&cover.palette);
    let line = m.line.and_then(|i| m.song.lines.get(i).map(|l| (i, l)));
    let hook = line.is_some_and(|(_, l)| l.hook);
    let comp = (m.shot + 4).rem_euclid(5) as usize;
    let area = if hook { HOOKB } else { COMP[comp] };
    let pi = pose_of(m.t);
    let mut s = Sheet { out: Vec::new(), press, w: m.w, h: m.h, k: (m.w / 1600.).min(m.h / 900.), pi, deep, lamp };
    let mut text_box = None;

    // The receipt is pasted on after the title and stays, except in the hook. Before that it is only printed.
    if !hook {
        let held = if m.t >= 1.0 { landing(pi - pose_of(1.0), 77) } else { None };
        s.receipt(m.song, comp, held);
    }
    // A leaving line: its words and extra lift off two at a time, then they are gone.
    if let Some((id, age)) = m.leaving.filter(|l| l.1 < LEAVE) {
        if let Some(old) = m.song.lines.get(id) {
            let area = if old.hook { HOOKB } else { area };
            let (lp, key) = (pi - pose_of(m.t - age), id as i64);
            let pieces = layout(&words_of(old), area, m.w, m.h, old.hook);
            for p in pieces.iter() {
                let held = leaving_pose(lp - p.i as i64 / 2, p.i as i64 + key);
                if held.is_some() {
                    s.paste(p, old.hook, held, key);
                }
            }
            if !old.hook {
                let held = leaving_pose(lp - pieces.len() as i64 / 2, key + 5);
                if held.is_some() {
                    s.extra(id, comp, held);
                }
            }
        }
    }
    // The lead line: each word lands on the pose its start falls in.
    if let Some((id, now)) = line {
        let key = id as i64;
        let pieces = layout(&words_of(now), area, m.w, m.h, hook);
        let since = |i: usize| now.words.get(i).map(|w| pi - pose_of(w.start));
        // The ring goes under the strips, and only on lines sparse enough to take it.
        if now.words.len() <= 5 {
            let ink = if hook { lamp } else { deep };
            match pieces.iter().find(|p| p.acc && since(p.i).is_some_and(|n| n >= 3)) {
                Some(p) => s.ring(p, ink, key, true),
                None => pieces.iter().filter(|p| p.acc).take(1).for_each(|p| s.ring(p, ink, key, false)),
            }
        }
        for p in pieces.iter() {
            let held = since(p.i).and_then(|n| landing(n, p.i as i64 + key * 3));
            s.paste(p, hook, held, key);
        }
        if let Some(last) = pieces.last() {
            if pieces.len() > 2 && rnd(key, 8, 0) > 0.6 {
                s.underline(last, if hook { INKW } else { INK }, since(last.i).is_some_and(|n| n >= 4));
            }
        }
        if !hook {
            s.extra(id, comp, landing(pi - pose_of(now.start), key + 9));
        }
        text_box = Some([area[0], area[1], area[0] + area[2], area[1] + area[3]]);
    }
    for b in m.backing.iter().filter_map(|&i| m.song.backing.get(i)) {
        s.label(b, comp, hook);
    }
    if let Some(since) = m.title {
        s.title(m.song, since);
        text_box = Some([TITLEB[0], TITLEB[1], TITLEB[0] + TITLEB[2], TITLEB[1] + TITLEB[3]]);
    }

    // What comes next is printed early. The camera may or may not cut with it, so for both pages.
    let next = m.line.map_or_else(|| m.song.lines.iter().position(|l| l.start > m.t), |i| i.checked_add(1));
    if let Some((id, soon)) = next.and_then(|i| m.song.lines.get(i).map(|l| (i, l))) {
        let words = words_of(soon);
        for page in [comp, (comp + 1) % 5] {
            let area = if soon.hook { HOOKB } else { COMP[page] };
            let pieces = layout(&words, area, m.w, m.h, soon.hook);
            for p in pieces.iter() {
                s.paste(p, soon.hook, None, id as i64);
            }
            if !soon.hook {
                s.extra(id, page, None);
                s.receipt(m.song, page, None);
            }
        }
    }
    if let Some(b) = m.song.backing.iter().find(|b| pose_of(b.start) > pi && b.start < m.t + 2.) {
        // Its pose is before its start, so this only prints it.
        s.label(b, comp, hook);
    }

    Paste { pieces: s.out, text_box, notes: [0.; 16] }
}
