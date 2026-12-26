// Xerox v2: a photocopied zine page, shot on twos (12 poses a second, so 24 fps stop motion). Helpers are prefixed xr_.
// Paper stays white (1.95 linear), blacks are black. The hook inverts the page at once (no grey in between).
// Layout: fs_xerox_table (a sim pass, t_flow, 23 texels by 4 rows) works out where every sheet, the cover and the
// crops sit each frame. Rows 0-1 are this page, rows 2-3 the page before it (it is torn away or slapped over on a cut).
// The words are pasted up by the canvas painter in xerox.rs (not drawn here).
const xr_NP: i32 = 12;
const xr_TW: f32 = 23.0;
// Columns 18-21: the stand-ins that fill the text zone while nothing is sung. Column 22: the copier drag's start pose.
const xr_FILL: i32 = 18;
var<private> xr_drag: f32 = 0.0;
const xr_TH: f32 = 4.0;
// The layout is worked out in a sim pass, whose `res` is the table's size, so it uses this aspect and stores uv positions.
const xr_A: f32 = 1.7777778;

fn xr_toUV(c: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(c.x / xr_A + 0.5, 0.5 - c.y);
}

// Table uv back to centred coordinates, with the real frame's aspect.
fn xr_fromUV(u: vec2<f32>) -> vec2<f32> {
    return vec2<f32>((u.x - 0.5) * aspect(), 0.5 - u.y);
}

struct XrSheet {
    c: vec2<f32>,
    h: vec2<f32>,
    a: f32,
    kind: i32,
    seed: f32,
    z: f32,
    lift: f32,
    edge: f32,
}

struct XrOut {
    c: vec3<f32>,
    a: f32,
    s: f32,
}

fn xr_ss(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn xr_box(p: vec2<f32>, b: vec2<f32>) -> f32 {
    let q = abs(p) - b;
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0);
}

// A box with ragged, torn edges.
fn xr_torn(p: vec2<f32>, b: vec2<f32>, seed: f32) -> f32 {
    let r = (noise2(p * 34.0 + vec2<f32>(seed, seed * 0.7)) - 0.5) * 0.012 + (noise2(p * 190.0 + vec2<f32>(seed, 3.0)) - 0.5) * 0.0035;
    return xr_box(p, b) + r;
}

// The paper in the tray: white, black (and white in the hook), kraft, or the cover's colour.
fn xr_paper(m0: f32) -> vec3<f32> {
    let k = i32(b_layer[0].knobs.x);
    let m = select(m0, 1.0 - m0, k == 1);
    var sheet = vec3<f32>(1.95, 1.95, 1.92);
    if k == 2 { sheet = vec3<f32>(0.80, 0.50, 0.27); }
    if k == 3 { sheet = mix(vec3<f32>(0.75), lamp(0) * 1.2, 0.8) + 0.12; }
    return mix(sheet, vec3<f32>(0.004, 0.004, 0.005), m);
}

fn xr_ink(m0: f32) -> vec3<f32> {
    let m = select(m0, 1.0 - m0, b_layer[0].knobs.x == 1.0);
    return mix(vec3<f32>(0.004, 0.004, 0.005), vec3<f32>(1.45, 1.42, 1.34), m);
}

fn xr_spot(i: i32) -> vec3<f32> {
    return lamp(i) * 1.45;
}

fn xr_tab(col: i32, row: i32) -> vec4<f32> {
    return flow_at(vec2<f32>((f32(col) + 0.5) / xr_TW, (f32(row) + 0.5) / xr_TH));
}

// The picture as the copier sees it. While the snare hits, the copier is dragged: bands of the cover smear sideways,
// a new set on every pose.
fn xr_src(uv: vec2<f32>) -> vec3<f32> {
    let l = b_layer[0];
    if xr_drag < 0.5 {
        return image_at(uv);
    }
    let pz = floor(l.time * 6.0 + 0.001);
    let band = floor(uv.y * 30.0);
    let shift = (rand1(band * 1.37 + pz * 7.1) - 0.5) * 0.06;
    let sx = select(-1.0, 1.0, shift > 0.0);
    var acc = vec3<f32>(0.0);
    for (var k = 0; k < 4; k++) {
        acc += image_at(uv + vec2<f32>(shift + f32(k) * 0.014 * sx, 0.0));
    }
    return acc * 0.25;
}

// The cover photocopied at uv: x = black toner 0..1, y = spot-colour plate 0..1.
fn xr_copy(uv: vec2<f32>, p: vec2<f32>, cell0: f32, seed: f32) -> vec2<f32> {
    // the copier's screen: as it is, coarse or fine
    let screen = b_layer[0].knobs.y;
    let cell = cell0 * select(1.0, select(1.9, 0.62, screen > 1.5), screen > 0.5);
    let l = luma(encoded(xr_src(uv)));
    // The cover is night-dark (median luma about 0.24): centre the toner cut there so the picture holds.
    let dark = 1.0 - xr_ss(0.12, 0.36, l);
    let q = turn(p, 0.7853982) / cell;
    let d = length(fract(q) - vec2<f32>(0.5));
    let r = sqrt(dark) * 0.7;
    let dots = 1.0 - xr_ss(r - 0.06, r + 0.06, d);
    let gd = noise2(p * 260.0 + vec2<f32>(seed, 2.0));
    let streak = xr_ss(0.7, 0.95, noise2(vec2<f32>(p.x * 700.0, p.y * 6.0) + vec2<f32>(seed, 1.0)));
    let ink = clamp(dots * (0.92 + 0.12 * gd) + streak * 0.1 * dark, 0.0, 1.0);
    let sl = luma(encoded(xr_src(uv + vec2<f32>(0.006, -0.004))));
    // The spot plate: a second screen at another angle, on the mid tones only.
    let sm = xr_ss(0.1, 0.2, sl) * (1.0 - xr_ss(0.36, 0.5, sl));
    let q2 = turn(p, 0.4537856) / (cell * 1.7);
    let d2 = length(fract(q2) - vec2<f32>(0.5));
    let r2 = sqrt(sm) * 0.42;
    let spot_dot = 1.0 - xr_ss(r2 - 0.07, r2 + 0.07, d2);
    return vec2<f32>(ink, spot_dot);
}

fn xr_cover(uv: vec2<f32>, p: vec2<f32>, cell: f32, seed: f32, m: f32) -> vec3<f32> {
    let k = xr_copy(uv, p, cell, seed);
    let base = mix(xr_paper(m), xr_ink(m), k.x);
    return mix(base, xr_spot(0), k.y * (1.0 - k.x));
}

// One sheet, piece or mark in the layout: its colour, coverage and shadow. `lift` 1 = in the air (big soft shadow).
fn xr_piece(p: vec2<f32>, sh: XrSheet, m: f32) -> XrOut {
    var o: XrOut;
    o.c = vec3<f32>(0.0);
    o.a = 0.0;
    o.s = 0.0;
    let q = turn(p - sh.c, sh.a);
    let lf = sh.lift;
    let qs = q - vec2<f32>(0.012 + 0.05 * lf, -0.018 - 0.07 * lf);
    let sd = sh.seed + sh.edge;
    let k = sh.kind;
    if k == 4 {
        // a star in the spot colour
        let th = atan2(q.y, q.x);
        let rs = sh.h.x * mix(0.42, 1.0, pow(0.5 + 0.5 * cos(5.0 * th), 4.0));
        o.a = 1.0 - xr_ss(rs - 0.003, rs + 0.003, length(q));
        o.c = xr_spot(i32(sh.seed) % 5) * 0.95;
        let ths = atan2(qs.y, qs.x);
        let rss = sh.h.x * mix(0.42, 1.0, pow(0.5 + 0.5 * cos(5.0 * ths), 4.0));
        o.s = 1.0 - xr_ss(rss - 0.01, rss + 0.02 + 0.03 * lf, length(qs));
        return o;
    }
    if k == 5 {
        // an arrow in ink: a bar and a bounded head
        let hh = sh.h.x;
        let bar = xr_box(q - vec2<f32>(-hh * 0.3, 0.0), vec2<f32>(hh * 0.7, sh.h.y * 0.16));
        let head = max(abs(q.y) - (hh - q.x) * 0.9, max(q.x - hh * 0.95, hh * 0.25 - q.x));
        o.a = 1.0 - xr_ss(-0.002, 0.004, min(bar, head));
        o.c = xr_ink(m);
        let bars = xr_box(qs - vec2<f32>(-hh * 0.3, 0.0), vec2<f32>(hh * 0.7, sh.h.y * 0.16));
        let heads = max(abs(qs.y) - (hh - qs.x) * 0.9, max(qs.x - hh * 0.95, hh * 0.25 - qs.x));
        o.s = 1.0 - xr_ss(-0.01, 0.02 + 0.03 * lf, min(bars, heads));
        return o;
    }
    if k == 6 {
        // marker: a scribbled ring or a crossed-out X
        let r = length(q);
        let th = atan2(q.y, q.x);
        let ring = abs(r - sh.h.x * (0.9 + 0.08 * sin(th * 7.0 + sh.seed)));
        let x1 = abs(q.x * 0.7071 - q.y * 0.7071);
        let x2 = abs(q.x * 0.7071 + q.y * 0.7071);
        let mark = min(x1, x2);
        let isring = fract(sh.seed * 0.37) > 0.5;
        let ex = select(mark, ring, isring);
        let inside = select(abs(q.x) < sh.h.x && abs(q.y) < sh.h.y, true, isring);
        let wob = (noise2(q * 40.0 + sh.seed) - 0.5) * 0.004;
        o.a = (1.0 - xr_ss(0.005, 0.0095, ex + wob)) * select(0.0, 1.0, inside);
        o.c = mix(xr_ink(m), xr_spot(1), 0.5 + 0.5 * sign(sh.seed - 1.0));
        return o;
    }
    if k == 10 {
        // a sticker: spot colour with a bitten edge, a white ring and a black dot
        let r = length(q);
        let R = sh.h.x * (1.0 + 0.05 * sin(atan2(q.y, q.x) * 9.0 + sh.seed));
        o.a = 1.0 - xr_ss(R - 0.002, R + 0.002, r);
        o.s = 1.0 - xr_ss(R - 0.01, R + 0.02 + 0.03 * lf, length(qs));
        o.c = xr_spot(i32(sh.seed) % 5) * 0.95;
        if r < R * 0.66 {
            o.c = xr_paper(m);
        }
        if r < R * 0.3 {
            o.c = xr_ink(m);
        }
        return o;
    }
    if k == 12 {
        // an ink blot with a ragged rim
        let R = sh.h.x * (0.7 + 0.5 * noise1(atan2(q.y, q.x) * 1.6 + sh.seed));
        o.a = 1.0 - xr_ss(R - 0.002, R + 0.002, length(q));
        o.c = xr_ink(m);
        o.s = 1.0 - xr_ss(R - 0.01, R + 0.03 + 0.03 * lf, length(qs));
        return o;
    }
    // Paper pieces: torn edges and a shadow.
    let body = xr_torn(q, sh.h, sd);
    let shadow = xr_torn(qs, sh.h, sd);
    o.a = 1.0 - xr_ss(-0.002, 0.002, body);
    o.s = 1.0 - xr_ss(-0.01 - 0.02 * lf, 0.025 + 0.05 * lf, shadow);
    var c = xr_paper(m);
    if k == 0 {
        // grid paper
        let g = 0.045;
        let gx = abs(fract(q.x / g + 0.5) - 0.5) * g;
        let gy = abs(fract(q.y / g + 0.5) - 0.5) * g;
        let line = 1.0 - xr_ss(0.0009, 0.0026, min(gx, gy));
        c = mix(xr_paper(m), mix(vec3<f32>(0.42), vec3<f32>(0.2), m), line);
    } else if k == 1 {
        // a lined sheet, with a margin
        let g = 0.034;
        let ly = abs(fract(q.y / g + 0.5) - 0.5) * g;
        let line = 1.0 - xr_ss(0.0009, 0.0026, ly);
        let margin = 1.0 - xr_ss(0.0016, 0.0034, abs(q.x + sh.h.x * 0.7));
        c = mix(xr_paper(m), mix(vec3<f32>(0.5, 0.6, 0.85), vec3<f32>(0.2, 0.25, 0.4), m), max(line * 0.8, margin * 0.8));
    } else if k == 2 {
        // a tight crop of the cover, photocopied; a tight crop (z > 1) stays on its middle, where the subject is
        let oo = (vec2<f32>(fract(sh.seed * 0.37), fract(sh.seed * 0.61)) - vec2<f32>(0.5)) * 0.5 * step(sh.z, 1.0);
        let uvc = vec2<f32>(0.5, 0.5) + vec2<f32>(q.x, -q.y) / (2.0 * sh.h.y) * (0.9 / sh.z) + oo;
        c = xr_cover(uvc, p, 0.0075, sh.seed, m);
    } else if k == 7 {
        // a plain strip of paper (under the words)
        c = xr_paper(m) * 0.97;
    } else if k == 8 {
        // ripped halves of the cover, put back together wrong: the bottom half comes from elsewhere, with a white seam
        let seam = (noise2(vec2<f32>(q.x * 22.0, sh.seed)) - 0.5) * 0.03;
        var uq = q;
        if q.y < seam {
            uq = q + vec2<f32>(0.1, -0.01);
        }
        let oo = (vec2<f32>(fract(sh.seed * 0.37), fract(sh.seed * 0.61)) - vec2<f32>(0.5)) * 0.3;
        let uvc = vec2<f32>(0.5, 0.5) + vec2<f32>(uq.x, -uq.y) / (2.0 * sh.h.y) * 0.9 + oo;
        c = xr_cover(uvc, p, 0.0075, sh.seed, m);
        if abs(q.y - seam) < 0.0025 {
            c = xr_paper(m);
        }
    } else if k == 9 {
        // a strip of film: four frames of the cover, black gaps and sprocket holes
        let n = 4.0;
        let ux = clamp(q.x / (2.0 * sh.h.x) + 0.5, 0.0, 0.999);
        let cell_i = floor(ux * n);
        let cu = fract(ux * n);
        let uvc = vec2<f32>(0.22 + 0.16 * cell_i + 0.05 * cu, 0.28 + 0.08 * (q.y / (2.0 * sh.h.y) + 0.5));
        let gap = 1.0 - xr_ss(0.44, 0.48, abs(cu - 0.5));
        let hole = step(0.5, fract(ux * n * 4.0)) * step(0.72 * sh.h.y, abs(q.y));
        let cc = xr_cover(uvc, p, 0.0068, sh.seed + cell_i, m);
        c = mix(xr_ink(m), cc, gap * (1.0 - hole));
    } else if k == 11 {
        // newsprint: grey paper, dashes of text and a headline block
        let g = 0.02;
        let row_i = floor(q.y / g);
        let rr = rand1(row_i * 2.7 + sh.seed);
        let ln = 0.35 + 0.5 * rand1(row_i * 4.1 + sh.seed * 1.3);
        let x01 = q.x / (2.0 * sh.h.x) + 0.5;
        let dash = step(fract(q.y / g), 0.42) * step(x01, ln) * step(0.25, rr);
        let head = step(sh.h.y * 0.32, q.y) * step(q.y, sh.h.y * 0.62) * step(x01, 0.72);
        c = mix(xr_paper(m) * 0.82, xr_ink(m) * 0.6, max(dash * 0.6, head));
    } else {
        // a barcode label
        let n = 26.0;
        let ix = floor((q.x / (2.0 * sh.h.x) + 0.5) * n);
        let bar = step(0.5, rand1(ix + sh.seed * 13.0));
        let inside = 1.0 - xr_ss(0.0, 0.004, abs(q.y) - sh.h.y * 0.7);
        c = mix(xr_paper(m), xr_ink(m), bar * inside);
    }
    if k != 3 && k != 9 && fract(sh.seed * 0.53) > 0.45 {
        // a strip of tape across the top edge
        let tq = turn(q - vec2<f32>(sh.h.x * 0.15, sh.h.y + 0.004), 0.12);
        let tape = 1.0 - xr_ss(0.0, 0.002, xr_box(tq, vec2<f32>(sh.h.x * 0.32, 0.024)));
        c = mix(c, vec3<f32>(1.7, 1.7, 1.62), tape * 0.6);
        o.a = max(o.a, tape * 0.85);
    }
    if fract(sh.seed * 0.91) > 0.7 && (k == 0 || k == 1 || k == 2 || k == 7 || k == 8 || k == 11) {
        // two staples through the top edge
        let s1 = xr_box(q - vec2<f32>(-sh.h.x * 0.55, sh.h.y), vec2<f32>(0.011, 0.0035));
        let s2 = xr_box(q - vec2<f32>(sh.h.x * 0.55, sh.h.y), vec2<f32>(0.011, 0.0035));
        let sd2 = 1.0 - xr_ss(0.0, 0.0015, min(s1, s2));
        c = mix(c, vec3<f32>(0.5, 0.5, 0.52), sd2);
        o.a = max(o.a, sd2);
    }
    o.c = c;
    return o;
}

// The kind of sheet a random number picks: cover crops and halves most often, marks and scraps less.
fn xr_kind(x: f32) -> i32 {
    var kinds = array<i32, 14>(0, 1, 2, 8, 2, 9, 3, 10, 11, 0, 4, 5, 6, 12);
    return kinds[i32(floor(x * 14.0))];
}

// How many sheets are on the desk: the layout changes with each cut.
fn xr_count(shot: f32) -> i32 {
    return 5 + i32(rand1(shot * 5.0 + 2.0) * 4.0);
}

// The five compositions by cut (COMP in xerox.rs): cover right, cover left, cover huge behind a
// paper strip, a row of crops, a tight crop with big words.
fn xr_comp(shot: f32) -> i32 {
    return (i32(shot) + 4) % 5;
}

// The text zone of a composition as a uv box (x0, y0, x1, y1; y down). The painter uses the same numbers.
fn xr_compbox(comp: i32, hk: f32) -> vec4<f32> {
    if hk > 0.5 {
        return vec4<f32>(0.01, 0.03, 0.99, 0.83);
    }
    if comp == 0 {
        return vec4<f32>(0.05, 0.14, 0.55, 0.82);
    }
    if comp == 1 {
        return vec4<f32>(0.45, 0.14, 0.95, 0.82);
    }
    if comp == 2 {
        return vec4<f32>(0.04, 0.36, 0.84, 0.64);
    }
    if comp == 3 {
        return vec4<f32>(0.05, 0.42, 0.95, 0.92);
    }
    return vec4<f32>(0.42, 0.1, 0.96, 0.9);
}

// A uv box (y down) as centred coordinates (y up).
fn xr_uvbox(b: vec4<f32>) -> vec4<f32> {
    let a = xr_A;
    return vec4<f32>((b.x - 0.5) * a, 0.5 - b.w, (b.z - 0.5) * a, 0.5 - b.y);
}

// Would a sheet (centre c, half size h) sit on the words (box b, centred)?
fn xr_blocked(c: vec2<f32>, h: vec2<f32>, b: vec4<f32>) -> bool {
    return c.x + h.x > b.x && c.x - h.x < b.z && c.y + h.y > b.y && c.y - h.y < b.w;
}

// Where sheet i of a page goes: the first of eight random spots that keeps off the words. kind -1 = none.
fn xr_place(i: i32, shot: f32, page: i32, hk: f32, box: vec4<f32>) -> XrSheet {
    var sh: XrSheet;
    sh.c = vec2<f32>(0.0);
    sh.h = vec2<f32>(0.1);
    sh.a = 0.0;
    sh.kind = -1;
    sh.seed = 1.0;
    sh.z = 1.0;
    sh.lift = 0.0;
    sh.edge = 0.0;
    if i >= xr_count(shot) {
        return sh;
    }
    let asp = xr_A;
    for (var j = 0; j < 16; j++) {
        let r = rand23(vec2<i32>(i * 31 + j * 17 + i32(shot) * 7 + page * 101, 23 + i32(hk) * 5));
        let kind = xr_kind(r.x);
        var size = 0.12 + 0.12 * r.z;
        if kind == 0 {
            size = 0.13 + 0.12 * r.y;
        } else if kind == 2 {
            size = 0.1 + 0.08 * r.y;
        } else if kind == 3 {
            size = 0.09 + 0.04 * r.y;
        } else if kind == 4 {
            size = 0.07 + 0.05 * r.y;
        } else if kind == 5 {
            size = 0.1 + 0.08 * r.x;
        } else if kind == 6 {
            size = 0.1 + 0.06 * r.y;
        } else if kind == 8 {
            size = 0.11 + 0.07 * r.y;
        } else if kind == 10 {
            size = 0.055 + 0.03 * r.y;
        } else if kind == 11 {
            size = 0.12 + 0.05 * r.z;
        } else if kind == 12 {
            size = 0.05 + 0.04 * r.y;
        }
        var hh = vec2<f32>(size, size * (0.7 + 0.5 * r.x));
        if kind == 4 || kind == 6 || kind == 10 || kind == 12 {
            hh = vec2<f32>(size, size);
        }
        if kind == 9 {
            hh = vec2<f32>(size * 1.6, size * 0.3);
        }
        var c = vec2<f32>((r.y - 0.5) * (asp - 0.12), (r.z - 0.5) * 0.9);
        if j >= 8 {
            // the last tries go to the margins: a top edge, a bottom edge or a side
            if r.x < 0.33 {
                c.y = 0.44 - r.z * 0.1;
            } else if r.x < 0.66 {
                c.y = -0.44 + r.z * 0.1;
            } else {
                c.x = select(-asp * 0.5 + 0.08 + r.y * 0.1, asp * 0.5 - 0.08 - r.y * 0.1, r.y > 0.5);
            }
        }
        if hk > 0.5 {
            c.y = -0.43 + (r.z - 0.5) * 0.05;
        }
        if !xr_blocked(c, hh * 1.05 + vec2<f32>(0.012), box) {
            sh.c = c;
            sh.h = hh;
            sh.kind = kind;
            sh.a = (r.x - 0.5) * 0.7;
            sh.seed = shot * 3.1 + f32(i) * 7.3 + f32(j) * 0.9 + 1.0;
            return sh;
        }
    }
    return sh;
}

const xr_TW_LAST: i32 = 22;

// The pose number, wrapped so a 16-bit float holds it exactly, and the poses since such a number.
fn xr_pose10(t: f32) -> f32 {
    let n = floor(t * 12.0 + 0.001);
    return n - 1000.0 * floor(n / 1000.0) + 1.0;
}

fn xr_since(t: f32, start: f32) -> f32 {
    let d = xr_pose10(t) - start;
    return select(d, d + 1000.0, d < 0.0);
}

// While nothing is sung for a while, the text zone is filled: two crops of the cover, a strip of film and a mark are
// slapped down one after another, and lifted off when the next line starts. Sub-row 1 holds (angle, kind, start pose or
// minus the leaving pose, seed).
fn xr_filler(j: i32, col: i32, page: i32, sub: i32, shot: f32, comp: i32, hk: f32, b: vec4<f32>) -> vec4<f32> {
    let l = b_layer[0];
    let new_shot = l.cut.y < l.extra.w * 0.5;
    if page == 1 {
        // the page before keeps what lay on it when it was torn away
        return xr_tab(col, select(2, 0, new_shot) + sub);
    }
    var none = vec4<f32>(0.0);
    if sub == 1 {
        none.y = -1.0;
    }
    if l.extra.x < 1.5 || new_shot || hk > 0.5 || comp == 2 {
        return none;
    }
    let old = xr_tab(col, sub);
    let info = xr_tab(col, 1);
    let on = info.y > -0.5;
    let quiet = l.cut.z > 99.0 && l.extra.z < 0.5;
    if on && info.z > 0.0 {
        if quiet || sub == 0 {
            return old;
        }
        return vec4<f32>(old.xy, -xr_pose10(l.time), old.w);
    }
    if on {
        if xr_since(l.time, -info.z) >= 1.0 + f32(j / 2) {
            return none;
        }
        return old;
    }
    if !(quiet && l.cut.z > 100.25 && l.extra.y < 0.6) {
        return none;
    }
    let s = vec2<f32>(b.z - b.x, b.w - b.y);
    let r = rand23(vec2<i32>(j * 13 + i32(shot) * 7, 61));
    var at = vec2<f32>(0.34, 0.56);
    var h = vec2<f32>(min(s.x * 0.29, s.y * 0.62), s.y * 0.4);
    var kind = 2.0;
    var a = (r.x - 0.5) * 0.12;
    if j == 1 {
        at = vec2<f32>(0.77, 0.36);
        h = vec2<f32>(min(s.x * 0.21, s.y * 0.4), s.y * 0.31);
        a = 0.05 + 0.1 * r.x;
    } else if j == 2 {
        at = vec2<f32>(0.5, 0.05);
        h = vec2<f32>(min(s.x * 0.46, 0.5), 0.065);
        kind = 9.0;
        a = -0.03 - 0.04 * r.x;
    } else if j == 3 {
        at = vec2<f32>(0.76, 0.86);
        kind = select(select(4.0, 10.0, r.y > 0.33), 5.0, r.y > 0.66);
        h = vec2<f32>(0.085 + 0.02 * r.z, 0.09);
        a = select(0.3 * (r.x - 0.5), 2.6 + 0.4 * r.x, kind > 4.5 && kind < 5.5);
    }
    if sub == 0 {
        return vec4<f32>(xr_toUV(b.xy + s * at), h);
    }
    return vec4<f32>(a, kind, xr_pose10(l.time), 5.0 * (shot * 2.0 + f32(j) + 1.0));
}

// The layout table (a sim pass). Texel (col, row): cols 0-11 sheets, 12 the cover, 13-17 the crop row.
// Sub-row 0 holds centre and half size, sub-row 1 holds (angle, kind, delay in poses or the cover's zoom, seed).
@fragment
fn fs_xerox_table(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let cell = floor(v.uv * vec2<f32>(xr_TW, xr_TH));
    let col = i32(clamp(cell.x, 0.0, xr_TW - 1.0));
    let row = i32(clamp(cell.y, 0.0, xr_TH - 1.0));
    let page = row / 2;
    let sub = row - page * 2;
    let shot = l.cut.x - f32(page);
    let hk = step(0.5, l.cut.w) * f32(1 - page);
    var comp = xr_comp(shot);
    if page == 0 && l.extra.z > 0.5 {
        comp = 0;
    }
    let box = xr_uvbox(xr_compbox(comp, hk));
    if col < xr_NP {
        let sh = xr_place(col, shot, page, hk, box);
        let delay = floor(rand1(shot * 3.0 + f32(col) * 5.0 + f32(page) * 40.0) * 4.0);
        if sub == 0 {
            return vec4<f32>(xr_toUV(sh.c), sh.h);
        }
        return vec4<f32>(sh.a, f32(sh.kind), delay, sh.seed);
    }
    let bt = floor(l.hit.x);
    if col == 12 {
        // The main cover, cut out. In the hook it jumps each beat, behind or partly in front of the words.
        let jump = rand23(vec2<i32>(i32(bt) * 3 + 1 + page * 50, 9));
        var mc = vec2<f32>(0.42, -0.02);
        var mh = vec2<f32>(0.27, 0.38);
        var mz = 1.0;
        var show = 1.0;
        if comp == 1 {
            mc.x = -0.42;
        } else if comp == 2 {
            mc = vec2<f32>(0.0, 0.0);
            mh = vec2<f32>(0.5, 0.5);
        } else if comp == 3 {
            show = 0.0;
        } else if comp == 4 {
            mc = vec2<f32>(-0.55, 0.02);
            mh = vec2<f32>(0.36, 0.42);
            mz = 2.6;
        }
        if hk > 0.5 {
            mc = vec2<f32>((jump.x - 0.5) * 0.5, -0.05 + (jump.y - 0.5) * 0.2);
            mh = vec2<f32>(0.5, 0.5);
            mz = 1.0;
            show = 1.0;
        }
        let pz = floor(l.time * 12.0 + 0.001);
        mc += (rand23(vec2<i32>(i32(pz), 40)) - vec3<f32>(0.5)).xy * 0.004;
        if sub == 0 {
            return vec4<f32>(xr_toUV(mc), mh);
        }
        let ma = select(-0.035 + (rand1(bt * 2.0 + 3.0) - 0.5) * 0.04, (jump.z - 0.5) * 0.08, hk > 0.5);
        return vec4<f32>(ma, select(-1.0, 2.0, show > 0.5), mz, 11.0);
    }
    if col == xr_TW_LAST {
        // The snare drags the copier for two whole poses, at most every fourth pose.
        let was = xr_tab(col, 0).x;
        let since = xr_since(l.time, was);
        if page == 0 && sub == 0 {
            return vec4<f32>(select(was, xr_pose10(l.time), l.hit.w > 0.6 && since >= 4.0), 0.0, 0.0, 0.0);
        }
        return vec4<f32>(0.0);
    }
    if col >= xr_FILL {
        return xr_filler(col - xr_FILL, col, page, sub, shot, comp, hk, box);
    }
    // The crop row of composition 3: five crops across the top, placed one after another.
    let j = col - 13;
    if comp == 3 && hk < 0.5 {
        let fj = f32(j);
        if sub == 0 {
            return vec4<f32>(xr_toUV(vec2<f32>(-0.7 + 0.35 * fj, 0.31)), 0.15, 0.13);
        }
        return vec4<f32>((rand1(fj * 7.0 + shot) - 0.5) * 0.12, 2.0, f32(j % 4), 31.0 + fj * 3.0 + shot);
    }
    if sub == 0 {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(0.0, -1.0, 0.0, 0.0);
}

// Draws every piece of one page over `col0`. row0 0 = this page (pieces land, in poses after the cut: k = poses since
// its landing began), row0 2 = the page before (all settled). Returns the colour, and the words' visibility (hook cover).
fn xr_pieces(col0: vec3<f32>, p: vec2<f32>, row0: i32, ncut: i32, pose: f32, hk: f32, front: f32) -> vec4<f32> {
    var col = col0;
    var alpha = 1.0;
    for (var i = 0; i < 22; i++) {
        let s0 = xr_tab(i, row0);
        let s1 = xr_tab(i, row0 + 1);
        let kind = i32(floor(s1.y + 0.5));
        if kind < 0 {
            continue;
        }
        var sh: XrSheet;
        sh.c = xr_fromUV(s0.xy);
        sh.h = s0.zw;
        sh.a = s1.x;
        sh.kind = kind;
        sh.seed = s1.w;
        sh.z = 1.0;
        sh.lift = 0.0;
        sh.edge = 0.0;
        var delay = i32(floor(s1.z + 0.5));
        let isMain = i == 12;
        if isMain {
            delay = 0;
            sh.z = s1.z;
        }
        var k: i32 = 99;
        let fill = i >= xr_FILL;
        if fill {
            sh.z = select(1.9, 3.4, i == xr_FILL + 1);
            if row0 == 0 {
                if s1.z < 0.0 {
                    // lifted off: up and turned for a pose, then it is gone
                    sh.c.y += 0.12;
                    sh.a += 0.16;
                    sh.lift = 1.0;
                    k = 50;
                } else {
                    k = i32(xr_since(b_layer[0].time, s1.z)) - (i - xr_FILL) * 2;
                    if k < 0 {
                        continue;
                    }
                }
            }
        } else if row0 == 0 {
            k = ncut - delay;
            if k < 0 {
                continue;
            }
        }
        // Landing in poses: in the air (high, turned, big soft shadow), touching down, overshooting, settled.
        let live = row0 == 0 && !(isMain && hk > 0.5);
        if live {
            let sg = select(-1.0, 1.0, fract(sh.seed * 0.37) > 0.5);
            if k == 0 {
                sh.c.y += 0.26;
                sh.a += 0.42 * sg;
                sh.lift = 1.0;
            } else if k == 1 {
                sh.a += 0.03 * sg;
                sh.lift = 0.35;
            } else if k == 2 {
                sh.a -= 0.025 * sg;
                sh.lift = 0.1;
            }
        }
        // Resting pieces boil: a hair of shift and turn, and the torn edge changes, every 2 or 3 poses.
        if (k >= 3 && k != 50) || row0 == 2 {
            let per = 2.0 + step(0.5, fract(sh.seed * 0.61));
            let bp = floor(pose / per);
            let fi = f32(i);
            sh.c += (vec2<f32>(rand1(bp * 3.0 + fi * 17.0), rand1(bp * 5.0 + fi * 29.0 + 3.0)) - vec2<f32>(0.5)) * 0.006;
            sh.a += (rand1(bp * 7.0 + fi * 13.0 + 5.0) - 0.5) * 0.024;
            sh.edge = fract(bp * 0.1373) * 0.9;
        }
        if length(p - sh.c) > length(sh.h) * 1.6 + 0.12 {
            continue;
        }
        let pc = xr_piece(p, sh, hk);
        if isMain {
            alpha = 1.0 - pc.a * front * step(p.y, sh.c.y);
        }
        col = col * (1.0 - 0.45 * pc.s * (1.0 - pc.a));
        col = mix(col, pc.c, pc.a);
    }
    return vec4<f32>(col, alpha);
}

// The page's paper: copier white, fibres, a dark copier edge.
fn xr_base(p: vec2<f32>, shot: f32, m: f32) -> vec3<f32> {
    var col = xr_paper(m) * (0.98 + 0.02 * noise2(p * 60.0 + vec2<f32>(3.0)));
    col *= 0.97 + 0.03 * noise2(vec2<f32>(p.x * 500.0, p.y * 14.0) + vec2<f32>(7.0, 1.0));
    col *= 1.0 - 0.16 * dot(p, p);
    col *= 1.0 - 0.1 * xr_ss(0.3, 0.6, noise2(p * 9.0 + vec2<f32>(shot, 1.0)));
    let edge = max(abs(p.x) / (aspect() * 0.5), abs(p.y) / 0.5);
    col *= 1.0 - 0.35 * xr_ss(0.84, 1.0, edge);
    return col;
}

// On a cut, a new sheet is slapped over the page (even shots): its edge comes down from above in four poses.
fn xr_slap(n: i32) -> f32 {
    if n <= 0 {
        return 0.42;
    }
    if n == 1 {
        return 0.04;
    }
    if n == 2 {
        return -0.62;
    }
    return -0.7;
}

// On the other cuts the page is torn away to the right in four poses and the next one lies under it.
fn xr_tear(n: i32) -> f32 {
    if n <= 0 {
        return -0.9;
    }
    if n == 1 {
        return -0.05;
    }
    if n == 2 {
        return 0.5;
    }
    return 1.0;
}

@fragment
fn fs_xerox(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let p = centred(v.uv);
    let hk = step(0.5, l.cut.w);
    let intro = l.extra.z;
    let brk = step(0.875, l.progress) * (1.0 - intro);
    let shot = l.cut.x;
    // Poses: the picture changes only on the 12 pose times a second (on twos at 24 fps).
    let pose = floor(l.time * 12.0 + 0.001);
    let ncut = i32(pose - floor((l.time - l.cut.y) * 12.0 + 0.001));
    let bt = floor(l.hit.x);
    let front = hk * step(0.8, rand1(bt * 5.0 + 1.0));
    let base = xr_base(p, shot, hk);
    var col = base;
    var alpha = 1.0;
    xr_drag = step(xr_since(l.time, xr_tab(xr_TW_LAST, 0).x), 1.5);
    if brk < 0.5 {
        let fresh = xr_pieces(base, p, 0, ncut, pose, hk, front);
        col = fresh.rgb;
        alpha = fresh.a;
        if ncut < 4 && hk < 0.5 && intro < 0.5 && shot >= 1.0 {
            let old = xr_pieces(base, p, 2, 99, pose, 0.0, 0.0).rgb;
            if i32(shot) % 2 == 0 {
                let edge = xr_slap(ncut);
                let k = xr_ss(-0.003, 0.003, p.y - edge);
                let under = 1.0 - 0.4 * (1.0 - k) * exp(-max(edge - p.y, 0.0) * 30.0);
                col = mix(old * under, col, k);
            } else {
                let tx = xr_tear(ncut) + (noise1(p.y * 16.0 + shot * 3.0) - 0.5) * 0.08;
                let k = xr_ss(-0.003, 0.003, p.x - tx);
                let shade = 1.0 - 0.35 * exp(-abs(p.x - tx) * 35.0) * (1.0 - k);
                col = mix(col * shade, old, k);
            }
            alpha = 1.0;
        }
    } else {
        // The break: the full cover photocopy, zooming in steps.
        let steps = floor((l.progress - 0.875) * 25.6 / 0.8);
        let zoom = 1.0 + steps * 0.45;
        let uv = vec2<f32>(0.5 + p.x / zoom, 0.5 - p.y / zoom);
        col = xr_cover(uv, p / zoom, 0.012 / zoom, 5.0, 0.0);
    }
    // The lamp over the animation table flickers a little between poses.
    col *= 1.0 + 0.03 * (2.0 * rand1(pose * 1.7 + 7.0) - 1.0);
    // The copier's light bar, moving in poses, now and then.
    let bar_y = mix(-0.66, 0.66, fract(pose / 12.0 * 0.11));
    // now and then, all the time, or never
    let bar_on = select(step(0.7, rand1(floor(pose / 108.0) * 3.0 + 1.0)), 2.0 - l.knobs.z, l.knobs.z > 0.5);
    let bar = exp(-pow((p.y - bar_y) / 0.035, 2.0)) * bar_on;
    col *= 1.0 + 0.8 * bar;
    return vec4<f32>(col, alpha);
}
