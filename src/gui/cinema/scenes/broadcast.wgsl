// BROADCAST: a room-high installation of old tube televisions in a dark hall with a wet floor. A curved wall of sets
// (a grid on a cylinder), two towers, a plinth of small sets, and on it one giant set whose tube carries the words.
// Every set is an analytic box with rounded corners; a ray only tests the few cells it can reach. Helpers: bc_.

const BC_R: f32 = 9.4;             // the wall: a cylinder round the axis (0, *, BC_ZC)
const BC_ZC: f32 = 7.6;
const BC_CW: f32 = 1.34;           // cell width along the arc
const BC_CH: f32 = 1.04;           // cell height
const BC_FY: f32 = -2.2;           // the floor
const BC_TC: vec2<f32> = vec2<f32>(0.0, 0.92);   // middle of the giant tube (its glass is near z = 0)
const BC_TH: vec2<f32> = vec2<f32>(3.0, 1.76);   // half size of the giant tube

struct BcG {
    time: f32,
    beats: f32,
    beat: f32,
    bass: f32,
    snare: f32,
    hook: f32,
    brk: f32,
    intro: f32,
    text: f32,
    px: f32,       // size of a pixel at distance 1
    gain: f32,     // lifts dark covers so their sets still light the hall
}

struct BcSet {
    c: vec3<f32>,
    hs: vec3<f32>,
    yaw: f32,
    roll: f32,
    id: vec2<i32>,     // for its model and picture
    kind: i32,         // 1 wall, 2 plinth or tower, 3 the giant
}

struct BcHit {
    t: f32,
    q: vec3<f32>,      // hit in the set's own space
    nl: vec3<f32>,     // face normal there
    s: BcSet,
}

fn bc_ss(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn bc_box2(p: vec2<f32>, h: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - h + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

// World direction into a set's space (yaw about y, then roll about its own front axis).
fn bc_into(d: vec3<f32>, s: BcSet) -> vec3<f32> {
    let cy = cos(s.yaw);
    let sy = sin(s.yaw);
    let a = vec3<f32>(cy * d.x - sy * d.z, d.y, sy * d.x + cy * d.z);
    let cr = cos(s.roll);
    let sr = sin(s.roll);
    return vec3<f32>(cr * a.x + sr * a.y, cr * a.y - sr * a.x, a.z);
}

fn bc_out(d: vec3<f32>, s: BcSet) -> vec3<f32> {
    let cr = cos(s.roll);
    let sr = sin(s.roll);
    let a = vec3<f32>(cr * d.x - sr * d.y, cr * d.y + sr * d.x, d.z);
    let cy = cos(s.yaw);
    let sy = sin(s.yaw);
    return vec3<f32>(cy * a.x + sy * a.z, a.y, -sy * a.x + cy * a.z);
}

// Ray against one set; keeps it if it is the nearest so far.
fn bc_try(ro: vec3<f32>, rd: vec3<f32>, s: BcSet, best: ptr<function, BcHit>) {
    let o = bc_into(ro - s.c, s);
    var d = bc_into(rd, s);
    d = select(d, vec3<f32>(1e-6), abs(d) < vec3<f32>(1e-6));
    let inv = 1.0 / d;
    let a = (-s.hs - o) * inv;
    let b = (s.hs - o) * inv;
    let lo = min(a, b);
    let hi = max(a, b);
    let tn = max(max(lo.x, lo.y), lo.z);
    let tf = min(min(hi.x, hi.y), hi.z);
    if tn > tf || tn <= 0.0 || tn >= (*best).t {
        return;
    }
    let q = o + d * tn;
    var n = vec3<f32>(0.0);
    let r = min(s.hs.x, s.hs.y) * 0.16;
    if tn == lo.z {
        n.z = -sign(d.z);
        if bc_box2(q.xy, s.hs.xy, r) > 0.0 { return; }
    } else if tn == lo.x {
        n.x = -sign(d.x);
        if bc_box2(q.yz, s.hs.yz, r * 0.6) > 0.0 { return; }
    } else {
        n.y = -sign(d.y);
        if bc_box2(q.xz, s.hs.xz, r * 0.6) > 0.0 { return; }
    }
    (*best).t = tn;
    (*best).q = q;
    (*best).nl = n;
    (*best).s = s;
}

// How many sets are stacked in a column of the wall.
fn bc_rows(i: i32) -> i32 {
    let r = rand2(vec2<i32>(i, 17));
    let tower = select(0.0, 1.6, abs(f32(i) + 0.5) > 2.0 && abs(f32(i) + 0.5) < 5.0);
    return 4 + i32(r * 2.6 + tower);
}

fn bc_wall_set(i: i32, j: i32) -> BcSet {
    var s: BcSet;
    s.id = vec2<i32>(i, j);
    s.kind = 1;
    let r = rand23(vec2<i32>(i * 7 + 3, j * 13 + 5));
    let q = rand23(vec2<i32>(i * 11 + 91, j * 5 + 47));
    let w = BC_CW * (0.78 + 0.2 * r.x);
    let h = min(w * (0.68 + 0.16 * r.y), BC_CH * 0.99);
    let dp = 0.42 + 0.4 * q.x;
    let a = ((f32(i) + 0.5) * BC_CW + (r.z - 0.5) * 0.12) / BC_R;
    let rad = BC_R - dp * 0.5 - q.y * 0.3;
    s.c = vec3<f32>(rad * sin(a), BC_FY + f32(j) * BC_CH + h * 0.5, BC_ZC - rad * cos(a));
    s.hs = vec3<f32>(w, h, dp) * 0.5;
    s.yaw = -a + (q.z - 0.5) * 0.34;
    s.roll = (r.y - 0.5) * 0.09;
    return s;
}

fn bc_giant() -> BcSet {
    var s: BcSet;
    s.c = vec3<f32>(0.0, 0.66, -0.72);
    s.hs = vec3<f32>(BC_TH.x + 0.34, 2.28, 0.72);
    s.yaw = 0.0;
    s.roll = 0.0;
    s.id = vec2<i32>(0, 0);
    s.kind = 3;
    return s;
}

// The small sets the giant stands on (k 0..6) and the two crooked towers beside it (k 7..14).
fn bc_prop(k: i32) -> BcSet {
    var s: BcSet;
    s.kind = 2;
    s.id = vec2<i32>(100 + k, 3);
    let r = rand23(vec2<i32>(k * 19 + 7, 61));
    if k < 7 {
        let w = 0.96;
        s.hs = vec3<f32>(w * 0.5 - 0.03 * r.x, 0.31, 0.42);
        s.c = vec3<f32>((f32(k) - 3.0) * w, BC_FY + 0.31, -0.42 + r.y * 0.22);
        s.yaw = (r.z - 0.5) * 0.2;
        s.roll = 0.0;
    } else {
        let side = select(-1.0, 1.0, k >= 11);
        let j = (k - 7) % 4;
        let h = 0.47 - 0.035 * f32(j);
        s.hs = vec3<f32>(h * (1.25 + 0.2 * r.x), h, 0.4);
        s.c = vec3<f32>(side * (4.35 + (r.y - 0.5) * 0.28), BC_FY + 0.44 + f32(j) * 0.86 - 0.02 * f32(j * j), 0.05 + (r.z - 0.5) * 0.3);
        s.yaw = -side * (0.28 + (r.x - 0.5) * 0.5);
        s.roll = (r.y - 0.5) * 0.14;
    }
    return s;
}

fn bc_trace(ro: vec3<f32>, rd: vec3<f32>, lite: bool) -> BcHit {
    var h: BcHit;
    h.t = 1e9;
    h.s.kind = 0;
    bc_try(ro, rd, bc_giant(), &h);
    // the plinth
    if rd.z < -1e-4 || ro.z < 0.0 {
        let t = (0.0 - ro.z) / rd.z;
        let q = ro + rd * t;
        if q.y < BC_FY + 1.1 {
            let k = i32(floor(q.x / 0.96 + 3.5));
            for (var a = -1; a <= 1; a++) {
                if k + a >= 0 && k + a < 7 {
                    bc_try(ro, rd, bc_prop(k + a), &h);
                }
            }
        }
        // the towers
        if abs(abs(q.x) - 4.35) < 1.5 {
            let base = select(7, 11, q.x > 0.0);
            for (var a = 0; a < 4; a++) {
                bc_try(ro, rd, bc_prop(base + a), &h);
            }
        }
    }
    // the wall
    let o = vec2<f32>(ro.x, ro.z - BC_ZC);
    let d = vec2<f32>(rd.x, rd.z);
    let aa = max(dot(d, d), 1e-5);
    let bb = dot(o, d);
    let oo = dot(o, o);
    let layers = select(3, 2, lite);
    for (var k = 0; k < layers; k++) {
        let rad = BC_R - 0.95 + f32(k) * select(0.42, 0.75, lite);
        let disc = bb * bb - aa * (oo - rad * rad);
        if disc < 0.0 { continue; }
        let t = (-bb + sqrt(disc)) / aa;
        if t <= 0.0 || t - 1.6 > h.t { continue; }
        let q = ro + rd * t;
        let u = atan2(q.x, BC_ZC - q.z) * BC_R / BC_CW - 0.5;
        let v = (q.y - BC_FY) / BC_CH - 0.5;
        let i0 = i32(floor(u));
        let j0 = i32(floor(v));
        for (var a = 0; a < 2; a++) {
            for (var b = 0; b < 2; b++) {
                let i = i0 + a;
                let j = j0 + b;
                if j < 0 || i < -10 || i > 9 || j >= bc_rows(i) { continue; }
                bc_try(ro, rd, bc_wall_set(i, j), &h);
            }
        }
    }
    return h;
}

// --- what the screens show --- //

// The cover over the whole installation (for the break).
fn bc_whole(w: vec2<f32>) -> vec3<f32> {
    // one picture as tall as the installation, mirrored out along the wall's far ends
    let uv = vec2<f32>(0.5 + w.x / 10.0, 0.5 - (w.y - 0.65) / 8.6);
    let c = image_at(uv);
    return c * 1.25 / (1.0 + 1.3 * luma(c));
}

fn bc_snow(sc: vec2<f32>, id: vec2<i32>, t: f32) -> vec3<f32> {
    let n = rand2(vec2<i32>(i32(floor(sc.x * 70.0)) + id.x * 131, i32(floor(sc.y * 55.0)) + i32(floor(t * 20.0)) * 57 + id.y * 17));
    return vec3<f32>(0.02 + n * n * 0.55);
}

fn bc_scope(sc: vec2<f32>, t: f32) -> f32 {
    let x = sc.x * 0.5 + 0.5;
    let y = (band(x) - 0.45) * 1.1 * sin(x * 23.0 - t * 5.0);
    return exp(-pow((sc.y - y) / 0.07, 2.0)) + 0.35 * exp(-abs(sc.y - y) / 0.22);
}

fn bc_bars(sc: vec2<f32>) -> vec3<f32> {
    let x = sat(sc.x * 0.5 + 0.5);
    if sc.y < -0.45 {
        return vec3<f32>(floor(x * 6.0) / 5.0) * 0.55;
    }
    let i = i32(floor(x * 6.99));
    var c = array<vec3<f32>, 7>(vec3<f32>(0.6, 0.6, 0.6), vec3<f32>(0.6, 0.55, 0.06), vec3<f32>(0.05, 0.55, 0.6), vec3<f32>(0.05, 0.5, 0.07), vec3<f32>(0.55, 0.06, 0.5), vec3<f32>(0.55, 0.04, 0.03), vec3<f32>(0.04, 0.07, 0.55));
    return c[clamp(i, 0, 6)];
}

// Which channel a place in the wall is on: changes sweep outward from the giant on the beat.
fn bc_channel(w: vec2<f32>, g: BcG) -> vec2<f32> {
    let d = length((w - BC_TC) * vec2<f32>(1.0, 1.4));
    let x = (g.beats - d * 0.34) / mix(8.0, 4.0, g.hook);
    return vec2<f32>(floor(x), fract(x) * mix(8.0, 4.0, g.hook));
}

// The picture on one set of the wall: `sc` -1..1 on its glass, `w` = its place (arc length, height).
fn bc_picture(s: BcSet, sc: vec2<f32>, w: vec2<f32>, g: BcG) -> vec3<f32> {
    let ch = bc_channel(w, g);
    let st = i32(ch.x);
    let r = bc_dice(s.id, st);
    let fix = rand23(s.id * 3 + vec2<i32>(5, 9));
    let flip = vec2<f32>(sc.x, -sc.y) * 0.5;
    let whole = vec2<f32>(0.5) + flip * vec2<f32>(1.0, 0.98);
    var c: vec3<f32>;
    // video walls: a block of 3 by 2 sets shows one picture between them
    let bk = vec2<i32>(i32(floor(f32(s.id.x + 30) / 3.0)), (s.id.y + 1) / 2);
    var br = rand23(bk * 5 + vec2<i32>(st * 13, 2));
    br.x = select(br.x, 1.0, b_layer[0].knobs.x > 1.5);
    if s.kind == 1 && br.x < 0.46 {
        let cell = vec2<f32>(f32(s.id.x + 30 - bk.x * 3), f32(s.id.y - (bk.y * 2 - 1)));
        let u = (cell.x + 0.5 + flip.x) / 3.0;
        let v = 1.0 - (cell.y + 0.5 - flip.y) / 2.0;
        c = image_at(vec2<f32>(u, v * 0.7 + 0.15));
        if br.y > 0.66 {
            c = mix(lamp(0) * 0.015, lamp(2), sat(luma(c) * 1.7));
        }
    } else if r.x < 0.2 {
        c = image_at(whole);
    } else if r.x < 0.33 {
        c = image_at(vec2<f32>(0.3) + r.yz * 0.4 + flip * 0.32) * 1.1;
    } else if r.x < 0.47 {
        // a black and white set
        c = vec3<f32>(pow(luma(image_at(whole)), 0.9) * 1.25) * vec3<f32>(0.92, 0.97, 1.05);
    } else if r.x < 0.57 {
        // an amber or a cool monitor
        let t = select(vec3<f32>(1.6, 0.78, 0.22), vec3<f32>(0.35, 0.75, 1.7), r.y > 0.55);
        c = t * luma(image_at(vec2<f32>(0.5) + flip * 0.7));
    } else if r.x < 0.66 {
        c = mix(paint(0) * 0.02, lamp(i32(r.y * 5.0) % 5), sat(luma(image_at(whole)) * 1.8));
    } else if r.x < 0.75 {
        let k = select(lamp(1), vec3<f32>(0.75, 0.9, 0.8), r.y > 0.5);
        c = k * (bc_scope(sc, g.time + r.z * 9.0) * 0.9 + 0.012);
    } else if r.x < 0.79 {
        c = bc_bars(sc) * 0.7;
    } else if r.x < 0.86 {
        c = bc_snow(sc, s.id, g.time) * 0.7;
    } else if r.x < 0.93 {
        c = vivid(image_at(vec2<f32>(0.5, 0.42) + flip * 0.55), 1.5) * vec3<f32>(1.15, 0.9, 1.1);
    } else {
        // dark: a set that is off but for a faint raster
        c = vec3<f32>(0.006, 0.008, 0.009);
    }
    let tube = r.x >= 0.66 && r.x < 0.86 && !(s.kind == 1 && br.x < 0.46);
    if !tube {
        c = c * g.gain / (1.0 + (g.gain - 1.0) * luma(c));
        // a dark cover: the raster itself glows, a little differently on each set
        let glow = mix(lamp(i32(fix.y * 5.0) % 5), vec3<f32>(0.6, 0.7, 0.85), 0.45);
        c += glow * (g.gain - 1.0) * 0.022 * fix.z * fix.z * (1.3 - 0.5 * dot(sc, sc));
    }
    // the channel change rolls through
    let fresh = max(1.0 - bc_ss(0.0, 0.45, ch.y), bc_ss(mix(8.0, 4.0, g.hook) - 0.3, mix(8.0, 4.0, g.hook), ch.y));
    c = mix(c, bc_snow(sc, s.id, g.time) * 0.6, fresh * 0.7);
    // the wave of light on the beat
    let d = length(w - BC_TC);
    let wave = bc_wave(g.beats - d * mix(0.16, 0.26, g.hook));
    let level = select(0.5 + 0.3 * fix.x, 1.0, s.kind == 1 && br.x < 0.46);
    c *= level * (1.0 + mix(0.35, 0.75, g.hook) * wave) * (1.0 + 0.65 * g.hook);
    return c;
}

// The wave of light: swells in and dies away, never snaps.
fn bc_wave(beats: f32) -> f32 {
    let f = fract(beats);
    return exp(-3.0 * f) * bc_ss(0.0, 0.22, f) * 1.5;
}

// What is on a set: all kinds of channels, the cover on every one, static, or test cards and scopes.
fn bc_dice(id: vec2<i32>, st: i32) -> vec3<f32> {
    var r = rand23(id + vec2<i32>(st * 31, st * 7));
    let k = i32(b_layer[0].knobs.x);
    if k == 1 { r.x *= 0.33; }
    if k == 2 { r.x = mix(0.795, 0.95, r.x); }
    if k == 3 { r.x = mix(0.67, 0.785, r.x); }
    return r;
}

// A set's light in one colour, for its neighbours, the floor and the air.
fn bc_tone(id: vec2<i32>, w: vec2<f32>, g: BcG) -> vec3<f32> {
    let st = i32(bc_channel(w, g).x);
    let r = bc_dice(id, st);
    var c = soft_at(r.yz);
    if r.x > 0.93 { c = vec3<f32>(0.01); } else if r.x > 0.47 && r.x < 0.57 { c = select(vec3<f32>(0.5, 0.25, 0.07), vec3<f32>(0.1, 0.22, 0.5), r.y > 0.55); } else if r.x > 0.57 { c = mix(c, lamp(i32(r.y * 5.0) % 5) * 0.3, 0.6); } else { c = mix(c, vec3<f32>(0.22), 0.3); }
    let wave = bc_wave(g.beats - length(w - BC_TC) * mix(0.16, 0.26, g.hook));
    c *= (1.0 + 0.6 * wave * (0.4 + g.hook)) * (1.0 + 0.8 * g.hook);
    return mix(c * g.gain, bc_whole(w) * 0.7 * g.gain, g.brk);
}

// The light the giant tube throws.
fn bc_key(g: BcG) -> vec3<f32> {
    let c = mix(soft_at(vec2<f32>(0.5)), lamp(1) * 0.35, 0.45) + vec3<f32>(0.12);
    return c * (0.7 + 0.25 * g.beat + 0.8 * g.hook + 0.4 * g.brk);
}

// --- the glass --- //

// The room as a glass mirrors it: rows of lit screens opposite, and a strip lamp high up.
fn bc_env(d: vec3<f32>) -> vec3<f32> {
    let u = vec2<f32>(atan2(d.x, d.z) * 5.0, d.y * 7.0);
    let cell = floor(u);
    let f = abs(u - cell - 0.5);
    let r = rand23(vec2<i32>(cell) + vec2<i32>(40, 90));
    let sq = bc_ss(0.42, 0.22, max(f.x, f.y)) * step(0.5, r.x) * bc_ss(0.55, 0.1, d.y) * bc_ss(-0.6, -0.1, d.y);
    var c = soft_at(r.yz) * sq * 0.5;
    c += vec3<f32>(0.7, 0.8, 1.0) * bc_ss(0.35, 0.0, length(vec2<f32>(d.x + 0.45, (d.y - 0.6) * 2.5))) * 0.35;
    return c;
}

// The curved glass: where the ray meets it (on the -1..1 screen) for a tube of half size `h` bulging `bulge`.
fn bc_bulge(q: vec2<f32>, dl: vec3<f32>, h: vec2<f32>, bulge: f32) -> vec2<f32> {
    var sc = q / h;
    for (var i = 0; i < 2; i++) {
        let up = bulge * (1.0 - 0.5 * dot(sc, sc));
        sc = (q + dl.xy / max(-dl.z, 0.25) * -up) / h;
    }
    return sc;
}

// Phosphor stripes and scanlines, only where the pixels are small enough to show them.
fn bc_phosphor(at: vec2<f32>, foot: f32, pitch: f32) -> vec3<f32> {
    let k = bc_ss(0.55, 0.22, foot / pitch);
    let x = at.x / pitch * TAU;
    let m = vec3<f32>(cos(x), cos(x - TAU / 3.0), cos(x + TAU / 3.0));
    let lines = 1.0 + 0.3 * cos(at.y / pitch * TAU) * bc_ss(0.6, 0.3, foot / pitch);
    return (vec3<f32>(1.0) + m * 0.75 * k) * lines;
}

// --- the giant --- //

fn bc_words_uv(sc: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(0.5 + sc.x * 0.43, 0.5 - sc.y * 0.45);
}

fn bc_giant_screen(sc: vec2<f32>, foot: f32, g: BcG) -> vec3<f32> {
    let w = BC_TC + sc * BC_TH;
    let uv = bc_words_uv(sc);
    // behind the words the tube is nearly black: a ghost of the cover and the wave along the bottom
    let ghost = image_at(vec2<f32>(0.5) + vec2<f32>(sc.x * 0.5, -sc.y * 0.3));
    var c = ghost * (0.022 + 0.012 * g.beat + 0.02 * g.hook) + vec3<f32>(0.002, 0.003, 0.004);
    c += lamp(1) * bc_scope((sc - vec2<f32>(0.0, -0.93)) * vec2<f32>(1.0, 8.0), g.time) * 0.05;
    // no words: the cover, whole, then the whole wall's picture
    let tb = b_layer[0].text_box;
    let quiet = (1.0 - bc_ss(0.01, 0.12, tb.z - tb.x)) * (1.0 - g.intro);
    let own = image_at(vec2<f32>(0.5) + vec2<f32>(sc.x * 0.5 * BC_TH.x / BC_TH.y, -sc.y * 0.5));
    let side = abs(sc.x) * BC_TH.x / BC_TH.y;
    c = mix(c, mix(own, ghost * 0.1, bc_ss(0.99, 1.01, side)) * 0.85, quiet);
    c = mix(c, bc_whole(w) * (0.5 + 0.4 * g.gain), g.brk);
    if g.intro > 0.5 {
        c += bc_snow(sc, vec2<i32>(9, 9), g.time) * 0.035;
    }
    // the words, white hot phosphor, a little colour at their edges
    let lod = max(log2(foot / (BC_TH.y * 2.0) * 800.0), 0.0);
    let wl = words_lod(uv, lod);
    let near_ = words_lod(uv, 4.0).a;
    c *= 1.0 - 0.7 * bc_ss(0.0, 0.25, near_);
    let ar = words_lod(uv + vec2<f32>(0.0016, 0.0), lod).a;
    let ab = words_lod(uv - vec2<f32>(0.0016, 0.0), lod).a;
    // white, green or amber phosphor
    let glow_k = i32(b_layer[0].knobs.z);
    let ink = mix(wl.rgb, luma(wl.rgb) * select(vec3<f32>(1.35, 0.78, 0.2), vec3<f32>(0.3, 1.25, 0.42), glow_k == 1), select(0.0, 0.92, glow_k > 0));
    let scan = 0.9 + 0.1 * cos(sc.y * 150.0 * PI);
    c = mix(c, ink * 2.5 * scan, wl.a);
    c += vec3<f32>(1.2 * max(ar - wl.a, 0.0), 0.0, 0.0) + vec3<f32>(0.0, 0.15, 1.4) * max(ab - wl.a, 0.0);
    c += halo_at(uv) * 0.16 + lamp(1) * near_ * 0.06 * (1.0 - wl.a);
    return c;
}

// --- shading --- //

fn bc_body(m0: i32, r: f32) -> vec3<f32> {
    let pick = i32(b_layer[0].knobs.y);
    // all kinds, wood, black plastic, or the orange ones
    let m = select(m0, array<i32, 4>(0, 0, 2, 4)[clamp(pick, 0, 3)], pick > 0);
    if pick == 3 { return vec3<f32>(0.42, 0.07, 0.012) * (0.8 + 0.4 * r); }
    if m == 0 { return vec3<f32>(0.11, 0.045, 0.016); }        // walnut
    if m == 1 { return vec3<f32>(0.15, 0.155, 0.165); }        // grey monitor
    if m == 2 { return vec3<f32>(0.022, 0.022, 0.026); }       // black portable
    if m == 3 { return vec3<f32>(0.36, 0.29, 0.18); }          // beige
    return select(vec3<f32>(0.22, 0.03, 0.01), vec3<f32>(0.4, 0.38, 0.33), r > 0.5);   // 70s orange or cream
}

fn bc_shade(h: BcHit, ro: vec3<f32>, rd: vec3<f32>, g: BcG) -> vec3<f32> {
    let s = h.s;
    let q = h.q;
    let pw = ro + rd * h.t;
    let dl = bc_into(rd, s);
    let n = bc_out(h.nl, s);
    let rr = rand23(s.id * 9 + vec2<i32>(3, 1));
    var m = i32(rr.x * 5.0) % 5;
    if s.kind == 3 { m = 0; }
    let foot = h.t * g.px;
    let arc = atan2(s.c.x, BC_ZC - s.c.z) * BC_R;
    let wp = vec2<f32>(select(s.c.x, arc, s.kind == 1), s.c.y);
    var front = h.nl.z > 0.5;
    // where the glass sits on the face, and the controls' place
    var sh = vec2<f32>(0.0);       // half size of the glass
    var sm = vec2<f32>(0.0);       // its middle
    let side_panel = s.kind != 3 && (m == 0 || m == 3);
    if s.kind == 3 {
        sh = BC_TH;
        sm = vec2<f32>(0.0, BC_TC.y - s.c.y);
    } else if side_panel {
        sh = vec2<f32>(s.hs.x * 0.7, s.hs.y * 0.82);
        sm = vec2<f32>(-s.hs.x * 0.2, 0.0);
    } else if m == 4 {
        sh = vec2<f32>(s.hs.x * 0.84, s.hs.y * 0.78);
        sm = vec2<f32>(0.0, s.hs.y * 0.08);
    } else {
        sh = vec2<f32>(s.hs.x * 0.86, s.hs.y * 0.72);
        sm = vec2<f32>(0.0, s.hs.y * 0.16);
    }
    let rad = min(sh.x, sh.y) * select(0.28, 0.12, s.kind == 3);
    let d = bc_box2(q.xy - sm, sh, rad);
    // light on the case: its neighbours' pictures, its own, the giant's, and a cold lamp from high up
    let to = vec3<f32>(BC_TC.x, BC_TC.y, 0.5) - pw;
    let dist = length(to);
    let key = bc_key(g) * max(dot(n, to / dist) * 0.8 + 0.2, 0.0) * 2.4 / (1.0 + 0.16 * dist * dist);
    var spill = vec3<f32>(0.0);
    if s.kind == 1 {
        // from the sets beside, above and below, by which way the face looks
        let step_ = vec2<i32>(i32(sign(q.x)), 0);
        let stepv = vec2<i32>(0, i32(sign(q.y)));
        let fx = sat(abs(q.x) / s.hs.x);
        let fy = sat(abs(q.y) / s.hs.y);
        spill = bc_tone(s.id + step_, wp + vec2<f32>(sign(q.x) * BC_CW, 0.0), g) * fx * fx;
        spill += bc_tone(s.id + stepv, wp + vec2<f32>(0.0, sign(q.y) * BC_CH), g) * fy * fy;
    } else {
        spill = soft_at(rr.yz) * 0.4;
    }
    let tone = select(bc_tone(s.id, wp, g), bc_key(g), s.kind == 3);
    let top = vec3<f32>(0.22, 0.26, 0.34) * max(n.y * 0.8 + n.z * 0.12 + 0.12, 0.0);
    var body = bc_body(m, rr.y);
    // rounded edges catch the light
    let ex = s.hs.x - abs(q.x);
    let ey = s.hs.y - abs(q.y);
    let bev = select(0.0, 1.0, front) * (1.0 - bc_ss(0.0, 0.07, min(ex, ey)));
    if m == 0 {
        let gr = noise2(vec2<f32>(q.x * 3.0 + q.z * 3.0, (q.y + q.z) * 46.0) + rr.yz * 30.0);
        body *= 0.55 + 0.9 * gr;
    } else {
        body *= 0.85 + 0.3 * noise2(q.xy * 24.0 + q.z * 17.0 + rr.yz * 9.0);
    }
    var light = spill * 0.55 + key + top + vec3<f32>(0.012);
    var c = body * light;
    let v = reflect(rd, n);
    let gloss = select(0.025, 0.06, m == 0 || m == 2);
    c += bc_env(v) * gloss + (spill * 0.3 + key * 0.3 + top * 0.5) * bev * select(0.12, 0.3, q.y > 0.0);
    if front && d < 0.0 {
        // --- the tube --- //
        let lq = q.xy - sm;
        let sc = bc_bulge(lq, dl, sh, min(sh.x, sh.y) * select(0.16, 0.12, s.kind == 3));
        let dg = bc_box2(sc * sh, sh, rad);
        var pic: vec3<f32>;
        if s.kind == 3 {
            pic = bc_giant_screen(sc, foot, g);
        } else {
            let in_ = sc * vec2<f32>(1.04, 1.06);
            pic = bc_picture(s, in_, wp, g);
            pic = mix(pic, (bc_whole(wp + lq * 1.15) * g.gain + vec3<f32>(0.005, 0.007, 0.01) * (g.gain - 1.0)) * (1.0 + 0.35 * bc_wave(g.beats - length(wp - BC_TC) * 0.2)), g.brk);
            // the title card: sets warm up one by one, outward
            let on = bc_ss(rr.z * 2.2, rr.z * 2.2 + 0.35, b_layer[0].age - 0.1);
            pic = mix(vec3<f32>(0.004), pic, mix(1.0, on, g.intro));
            // a slow rolling bar
            let rb = fract(sc.y * 0.35 - g.time * 0.11 + rr.z);
            pic *= 1.0 + 0.18 * bc_ss(0.18, 0.0, abs(rb - 0.5)) - 0.08;
        }
        let pitch = select(0.016, 0.026, s.kind == 3);
        var mask = bc_phosphor(sc * sh, foot, pitch);
        if s.kind == 3 {
            // the letters stay solid
            let ink = words_lod(bc_words_uv(sc), 1.0).a;
            mask = mix(mask, vec3<f32>(1.0), ink * 0.55);
        }
        if s.kind != 3 {
            pic *= 1.0 - 0.16 * g.brk * (0.5 + 0.5 * cos(sc.y * 14.0 * PI)) * bc_ss(0.4, 0.15, foot / (sh.y / 7.0));
        }
        pic *= mask * (1.0 - mix(0.55, 0.42, g.brk) * bc_ss(0.55, 1.05, max(abs(sc.x), abs(sc.y))));
        // the curved glass mirrors the hall
        let nl = normalize(vec3<f32>(sc * vec2<f32>(0.3, 0.34), 1.0));
        let refl = bc_out(reflect(dl, nl), s);
        let fres = 0.05 + 0.95 * pow(1.0 - sat(dot(-dl, nl)), 4.0);
        pic += bc_env(refl) * fres * select(1.0, 0.45, s.kind == 3) + vec3<f32>(0.0035, 0.004, 0.005);
        let sheen = bc_ss(0.5, 0.0, length((sc - vec2<f32>(-0.62, 0.66)) * vec2<f32>(1.0, 2.2)));
        pic += (vec3<f32>(0.5, 0.6, 0.75) + tone) * sheen * sheen * select(0.085, 0.03, s.kind == 3);
        let arcl = bc_ss(0.09, 0.0, abs(length(sc - vec2<f32>(0.25, -0.3)) - 1.08)) * bc_ss(0.0, 0.5, sc.y - sc.x * 0.4);
        pic += vec3<f32>(0.6, 0.7, 0.85) * arcl * select(0.035, 0.008, s.kind == 3);
        c = mix(pic, vec3<f32>(0.003), bc_ss(-0.02, 0.0, dg));
    } else if front {
        // --- the face --- //
        // a lip round the glass: dark inside, a bright edge outside
        let lip = select(0.07, 0.2, s.kind == 3);
        if d < lip {
            let k = d / lip;
            c = vec3<f32>(0.01, 0.01, 0.012) * (light * 2.0) + tone * 0.09 * (1.0 - k) * (1.0 - k);
            c += (key + top + spill * 0.5) * 0.09 * bc_ss(0.6, 0.95, k) * (1.0 - bc_ss(0.95, 1.0, k));
        } else {
            c += tone * body * 1.2 * exp(-(d - lip) * 9.0);
            let low = select(q.y < sm.y - sh.y - lip, q.x > sm.x + sh.x + lip, side_panel);
            if low {
                var kq = q.xy;
                var k0: vec2<f32>;
                var k1: vec2<f32>;
                var kr: f32;
                var grille: f32;
                if s.kind == 3 {
                    let y = (sm.y - sh.y - lip - s.hs.y * -1.0) * 0.5;
                    let cy = -s.hs.y + y;
                    k0 = vec2<f32>(2.45, cy);
                    k1 = vec2<f32>(2.92, cy);
                    kr = min(y * 0.75, 0.15);
                    grille = step(abs(q.y - cy), y * 0.7) * step(q.x, 1.7) * step(-3.1, q.x) * step(0.5, fract(q.x * 14.0));
                } else if side_panel {
                    let px = (sm.x + sh.x + lip + s.hs.x) * 0.5;
                    kr = max((s.hs.x - (sm.x + sh.x + lip)) * 0.32, 0.02);
                    k0 = vec2<f32>(px, s.hs.y * 0.55);
                    k1 = vec2<f32>(px, s.hs.y * 0.08);
                    grille = step(q.y, -s.hs.y * 0.2) * step(-s.hs.y * 0.8, q.y) * step(abs(q.x - px), kr * 1.3) * step(0.45, fract(q.y * 22.0));
                } else {
                    let py = (-s.hs.y + sm.y - sh.y - lip) * 0.5;
                    kr = max((sm.y - sh.y - lip + s.hs.y) * 0.3, 0.015);
                    k0 = vec2<f32>(s.hs.x * 0.55, py);
                    k1 = vec2<f32>(s.hs.x * 0.78, py);
                    grille = step(q.x, s.hs.x * 0.1) * step(-s.hs.x * 0.8, q.x) * step(abs(q.y - py), kr) * step(0.5, fract(q.x * 24.0));
                }
                c *= 1.0 - 0.85 * grille;
                for (var i = 0; i < 2; i++) {
                    let kc = select(k0, k1, i == 1);
                    let e = kq - kc;
                    let le = length(e);
                    c *= 1.0 - 0.6 * bc_ss(kr * 1.6, kr, length(e + vec2<f32>(-0.2, 0.35) * kr)) * step(kr, le);
                    if le < kr {
                        let kn = normalize(vec3<f32>(e / kr * bc_ss(0.55, 1.0, le / kr), 0.55));
                        let metal = select(vec3<f32>(0.02), vec3<f32>(0.32, 0.31, 0.29), m == 0 || m == 2 || m == 1);
                        c = metal * (light + vec3<f32>(0.05)) * (0.5 + 0.8 * max(dot(kn, normalize(vec3<f32>(-0.3, 0.7, 0.6))), 0.0));
                        c += (top + spill * 0.4 + key * 0.3) * pow(max(dot(kn, normalize(vec3<f32>(-0.2, 0.6, 0.75))), 0.0), 24.0) * 0.7;
                        // the pointer
                        let a = rr.z * 4.0 + f32(i) * 2.0;
                        let dir = vec2<f32>(cos(a), sin(a));
                        let off = abs(e.x * dir.y - e.y * dir.x);
                        c *= 1.0 - 0.7 * step(off, kr * 0.14) * step(0.0, dot(e, dir));
                    }
                }
                // the pilot lamp
                let lp = select(vec2<f32>(s.hs.x * 0.9, -s.hs.y * 0.86), vec2<f32>(2.0, k0.y), s.kind == 3);
                c += lamp(2 + 2 * (m % 2)) * bc_ss(0.022, 0.008, length(q.xy - lp)) * 2.5;
            }
        }
    } else {
        // sides and tops: vents toward the back
        if s.kind != 3 && q.z < s.hs.z * 0.3 {
            let slot = step(0.55, fract(q.z * 17.0)) * step(abs(select(q.x, q.y, abs(h.nl.x) > 0.5)), select(s.hs.x, s.hs.y, abs(h.nl.x) > 0.5) * 0.6) * step(q.z, s.hs.z * 0.15);
            c *= 1.0 - 0.75 * slot;
        }
        c += tone * body * 0.6 * exp(-(s.hs.z - q.z) * 7.0);
    }
    return c;
}

// --- the camera --- //

struct BcCam {
    eye: vec3<f32>,
    look: vec3<f32>,
    lens: f32,
}

fn bc_pose(k: i32) -> BcCam {
    switch (k % 4) {
        case 1: {
            // low and wide, the floor full of light
            return BcCam(vec3<f32>(-2.9, -1.45, 9.6), vec3<f32>(0.1, -0.1, 0.0), 1.16);
        }
        case 2: {
            // close to the glass
            return BcCam(vec3<f32>(2.5, 0.35, 4.7), vec3<f32>(0.25, 0.86, 0.0), 1.16);
        }
        case 3: {
            // high from the left
            return BcCam(vec3<f32>(-4.2, 2.6, 7.6), vec3<f32>(0.1, 0.15, 0.0), 1.26);
        }
        default: {
            return BcCam(vec3<f32>(1.1, 0.35, 9.4), vec3<f32>(0.0, 0.14, 0.0), 1.36);
        }
    }
}

fn bc_camera(g: BcG) -> BcCam {
    // Moving from place to place, or staying in front, or close.
    let stay = i32(b_layer[0].knobs.w);
    let z = select(max(b_layer[0].pace.z, 0.0), select(1.0, 3.0, stay == 2), stay > 0);
    let k = i32(floor(z));
    let f = bc_ss(0.0, 1.0, fract(z));
    let a = bc_pose(k + 3);
    let b = bc_pose(k + 4);
    var c = BcCam(mix(a.eye, b.eye, f), mix(a.look, b.look, f), mix(a.lens, b.lens, f));
    let t = g.time;
    c.eye += vec3<f32>(sin(t * 0.23) * 0.55, sin(t * 0.17) * 0.12, sin(t * 0.13 + 1.0) * 0.4);
    // the hook pushes in
    c.eye = mix(c.eye, c.look + (c.eye - c.look) * 0.93, g.hook);
    // the break: the whole installation
    let wide = vec3<f32>(sin(t * 0.19) * 2.6, 0.5, 10.6);
    c.eye = mix(c.eye, wide, g.brk);
    c.look = mix(c.look, vec3<f32>(0.0, 0.9, -1.0), g.brk);
    c.lens = mix(c.lens, 1.08, g.brk);
    return c;
}

// --- air, floor, foreground --- //

// Light scattered by the haze from a lamp at `at`, along the ray up to `far`.
fn bc_air(ro: vec3<f32>, rd: vec3<f32>, far: f32, at: vec3<f32>) -> f32 {
    let o = ro - at;
    let b = dot(o, rd);
    let h = sqrt(max(dot(o, o) - b * b, 0.0) + 0.6);
    return (atan((far + b) / h) - atan(b / h)) / h;
}

fn bc_haze(ro: vec3<f32>, rd: vec3<f32>, far: f32, g: BcG) -> vec3<f32> {
    let drift = 0.6 + 0.8 * noise2(vec2<f32>(rd.x * 3.0 + g.time * 0.07, rd.y * 5.0 - g.time * 0.04));
    var c = bc_key(g) * bc_air(ro, rd, far, vec3<f32>(0.0, 1.0, 0.6)) * 0.016;
    c += lamp(0) * bc_air(ro, rd, far, vec3<f32>(-6.0, 2.4, 0.5)) * (0.007 + 0.04 * g.hook);
    c += lamp(2) * bc_air(ro, rd, far, vec3<f32>(6.0, 2.4, 0.5)) * (0.007 + 0.04 * g.hook);
    c += vec3<f32>(0.5, 0.6, 0.8) * bc_air(ro, rd, far, vec3<f32>(0.0, 6.5, 0.0)) * 0.006;
    return c * drift * (1.0 + 0.6 * g.hook + 0.25 * g.beat * g.hook);
}

// Sets thrown down in the foreground, out of focus: soft shapes with their pictures and their light.
fn bc_near(col: vec3<f32>, ro: vec3<f32>, rd: vec3<f32>, far: f32, g: BcG) -> vec3<f32> {
    var c = col;
    for (var i = 0; i < 4; i++) {
        var at = array<vec4<f32>, 4>(vec4<f32>(-3.4, -1.8, 3.4, 0.45), vec4<f32>(3.6, -1.85, 2.9, -0.6), vec4<f32>(-1.2, -2.02, 4.4, 0.15), vec4<f32>(5.0, -1.75, 4.2, -0.85));
        var s: BcSet;
        s.c = at[i].xyz;
        s.hs = vec3<f32>(0.6, 0.43, 0.4);
        if i == 2 { s.hs *= 0.7; }
        s.yaw = at[i].w;
        s.roll = select(-0.16, 0.12, i % 2 == 0);
        let o = bc_into(ro - s.c, s);
        let d = bc_into(rd, s);
        let id = vec2<i32>(200 + i, 5);
        let tone = bc_tone(id, s.c.xy, g);
        let soft = 0.014 + abs(length(ro - s.c) - 8.0) * 0.012;
        let case_ = mix(bc_body((i + 1) % 5, 0.3), vec3<f32>(0.12), 0.35);
        // the top and one side give it its depth
        for (var f = 0; f < 2; f++) {
            var t = -1.0;
            var q2 = vec2<f32>(0.0);
            var h2 = vec2<f32>(0.0);
            if f == 0 && abs(d.y) > 0.02 && o.y > s.hs.y {
                t = (s.hs.y - o.y) / d.y;
                q2 = (o + d * t).xz;
                h2 = s.hs.xz;
            } else if f == 1 && abs(d.x) > 0.02 && abs(o.x) > s.hs.x {
                t = (sign(o.x) * s.hs.x - o.x) / d.x;
                q2 = (o + d * t).zy;
                h2 = s.hs.zy;
            }
            if t <= 0.0 || t > far { continue; }
            let cov = bc_ss(soft, -soft, bc_box2(q2, h2, 0.08));
            let lit = select(vec3<f32>(0.1, 0.12, 0.16) + tone * 0.25, tone * 0.14 + 0.015, f == 1);
            c = mix(c, case_ * lit * 1.4, cov);
        }
        if d.z > -0.05 { continue; }
        let t = (s.hs.z - o.z) / d.z;
        if t <= 0.0 || t > far { continue; }
        let q = o + d * t;
        let body = bc_box2(q.xy, s.hs.xy, 0.1);
        let cov = bc_ss(soft, -soft, body);
        // its light on the air around it
        c += tone * exp(-max(body, 0.0) * 9.0) * 0.03 * (1.0 - cov);
        if cov <= 0.0 { continue; }
        let sh = s.hs.xy * vec2<f32>(0.74, 0.74);
        let sq = q.xy - vec2<f32>(-s.hs.x * 0.16, 0.0);
        let sd = bc_box2(sq, sh, 0.11);
        let sc = sq / sh;
        var pic = soft_at(vec2<f32>(0.5) + vec2<f32>(sc.x, -sc.y) * 0.4 + vec2<f32>(f32(i) * 0.11, 0.0)) * 0.8 * min(g.gain, 2.5);
        pic = mix(pic, tone, 0.3) * max(1.0 - 0.4 * dot(sc, sc), 0.1) + vec3<f32>(0.006);
        pic += vec3<f32>(0.5, 0.6, 0.75) * bc_ss(0.7, 0.0, length((sc - vec2<f32>(-0.5, 0.55)) * vec2<f32>(1.0, 2.0))) * 0.05;
        var face = case_ * (vec3<f32>(0.03, 0.035, 0.05) + tone * 0.12 + vec3<f32>(0.1, 0.12, 0.16) * bc_ss(0.15, 0.42, q.y));
        face = mix(face, vec3<f32>(0.002), bc_ss(0.06 + soft, 0.06 - soft, sd));
        face = mix(face, pic, bc_ss(soft, -soft, sd));
        for (var k = 0; k < 2; k++) {
            let e = length(q.xy - vec2<f32>(s.hs.x * 0.79, s.hs.y * (0.45 - 0.45 * f32(k))));
            face = mix(face, vec3<f32>(0.06, 0.065, 0.075) + tone * 0.08, bc_ss(soft, -soft, e - 0.05));
        }
        c = mix(c, face, cov);
    }
    return c;
}

fn bc_floor(ro: vec3<f32>, rd: vec3<f32>, t: f32, g: BcG) -> vec3<f32> {
    let p = ro + rd * t;
    let wet = bc_ss(0.35, 0.65, fbm(p.xz * 0.55 + 3.0, 3));
    // ripples so the mirror breaks a little
    let nx = (noise2(p.xz * vec2<f32>(2.2, 5.0) + vec2<f32>(0.0, g.time * 0.3)) - 0.5) * mix(0.07, 0.012, wet);
    let ny = (noise2(p.xz * vec2<f32>(9.0, 14.0)) - 0.5) * mix(0.12, 0.012, wet);
    let rr = normalize(vec3<f32>(rd.x + nx, -rd.y + ny, rd.z + nx * 0.5));
    let h = bc_trace(p, rr, true);
    var r = vec3<f32>(0.0);
    if h.s.kind == 3 {
        let pw = p + rr * h.t;
        let sc = (pw.xy - BC_TC) / BC_TH;
        if max(abs(sc.x), abs(sc.y)) < 1.0 && h.nl.z > 0.5 {
            let uv = bc_words_uv(sc);
            let wl = words_lod(uv, 2.0 + 2.0 * (1.0 - wet));
            r = image_at(vec2<f32>(0.5) + vec2<f32>(sc.x * 0.5, -sc.y * 0.3)) * 0.04 + wl.rgb * wl.a * 1.8;
            r = mix(r, bc_whole(pw.xy) * 0.9, g.brk);
        } else {
            r = vec3<f32>(0.04, 0.018, 0.008) * bc_key(g);
        }
    } else if h.s.kind > 0 {
        let s = h.s;
        let arc = atan2(s.c.x, BC_ZC - s.c.z) * BC_R;
        let wp = vec2<f32>(select(s.c.x, arc, s.kind == 1), s.c.y);
        let tone = bc_tone(s.id, wp, g);
        let lit = select(0.0, 1.0, h.nl.z > 0.5) * bc_ss(0.06, -0.09, bc_box2(h.q.xy, s.hs.xy * 0.78, 0.12));
        let pic = soft_at(vec2<f32>(0.5) + h.q.xy / s.hs.xy * vec2<f32>(0.42, -0.42));
        r = mix(tone * 0.07, mix(pic * 1.4, tone, 0.45), lit);
    }
    r += bc_haze(p, rr, min(h.t, 30.0), g);
    let fres = 0.16 + 0.84 * pow(1.0 - sat(-rd.y), 4.0);
    var c = vec3<f32>(0.0025, 0.0027, 0.0035);
    let to = vec2<f32>(p.x, p.z - 0.6);
    c += bc_key(g) * 0.014 / (1.0 + 0.12 * dot(to, to)) * (1.0 - wet * 0.6);
    return c + r * fres * mix(0.55, 1.5, wet);
}

@fragment
fn fs_broadcast(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let p = centred(v.uv);
    var g: BcG;
    g.time = l.time;
    g.beats = l.pace.y;
    g.beat = l.beat;
    g.bass = l.bass;
    g.snare = l.hit.w;
    g.hook = smoothstep(0.0, 1.0, l.cut.w);
    g.intro = l.extra.z;
    g.text = sat(l.extra.y);
    g.brk = smoothstep(0.55, 0.95, l.focus) * (1.0 - l.extra.z);
    let avg = luma(soft_at(vec2<f32>(0.5)) + soft_at(vec2<f32>(0.2, 0.25)) + soft_at(vec2<f32>(0.8, 0.3)) + soft_at(vec2<f32>(0.5, 0.8))) * 0.25;
    g.gain = clamp(0.11 / max(avg, 0.005), 1.0, 6.0);
    let cam = bc_camera(g);
    g.px = 1.0 / (cam.lens * l.res.y);
    let rd = ray(p, cam.eye, cam.look, 0.008 * sin(g.time * 0.31), cam.lens);
    let h = bc_trace(cam.eye, rd, false);
    var far = h.t;
    var col = vec3<f32>(0.0015, 0.0018, 0.0026);
    var tf = 1e9;
    if rd.y < -1e-4 {
        tf = (BC_FY - cam.eye.y) / rd.y;
    }
    if tf < h.t {
        far = tf;
        col = bc_floor(cam.eye, rd, tf, g);
    } else if h.s.kind > 0 {
        col = bc_shade(h, cam.eye, rd, g);
    }
    // distance swallows the wall's far ends
    let pw = cam.eye + rd * min(far, 40.0);
    col *= 1.0 - 0.8 * bc_ss(5.5, 10.5, abs(pw.x));
    far = min(far, 30.0);
    col += bc_haze(cam.eye, rd, far, g) * select(1.0, 0.35, h.s.kind == 3 && far == h.t);
    col = bc_near(col, cam.eye, rd, far, g);
    col += vec3<f32>(0.9, 0.85, 0.8) * motes(p, g.time, 6.0, 0.05, 0.3) * 0.045 * (0.5 + g.bass);
    // each line of a hook lands with the film's exposure flash: most of it is taken back, so it hits without blinking
    col /= 1.0 + 0.55 * bc_ss(0.0, 0.1, l.cut.w) * exp(-9.0 * l.cut.z);
    return vec4<f32>(col, 1.0);
}
