// Manga: the song as a printed manga page come alive. Everything is composed in print space (display colours: paper,
// ink, one spot colour) and turned into light only at the very end. Helpers are prefixed manga_.
// A sim pass (t_flow, 8 texels) measures the cover once a frame: the tone thresholds that give every cover a balanced
// page, three points of interest to crop on, and a count of lines so panels know when to take a new drawing.

struct MangaPanel {
    a: vec2<f32>,
    b: vec2<f32>,
    c: vec2<f32>,
    d: vec2<f32>,
    kind: i32,
}

// What kind of drawing a panel holds.
const manga_WIDE: i32 = 0;
const manga_CLOSE: i32 = 1;
const manga_MID: i32 = 2;
const manga_DETAIL: i32 = 3;
const manga_SPEED: i32 = 4;
const manga_FOCUS: i32 = 5;
const manga_DARK: i32 = 6;

var<private> manga_t1: f32 = 0.16;
var<private> manga_t2: f32 = 0.34;
var<private> manga_t3: f32 = 0.56;
var<private> manga_pa: vec2<f32> = vec2<f32>(0.5, 0.45);
var<private> manga_pb: vec2<f32> = vec2<f32>(0.35, 0.6);
var<private> manga_pc: vec2<f32> = vec2<f32>(0.65, 0.35);
var<private> manga_night: f32 = 0.0;
var<private> manga_tonekind: i32 = 0;
var<private> manga_pose: f32 = 0.0;

// --- the cover's measurements --- //

fn manga_lum(uv: vec2<f32>) -> f32 {
    return pow(max(luma(quick_image(uv)), 0.0), 0.4545);
}

// The value below which a share `q` of the cover lies.
fn manga_quantile(q: f32) -> f32 {
    var lo = 0.0;
    var hi = 1.0;
    for (var it = 0; it < 7; it++) {
        let mid = 0.5 * (lo + hi);
        var n = 0.0;
        for (var j = 0; j < 12; j++) {
            for (var i = 0; i < 12; i++) {
                let uv = (vec2<f32>(f32(i), f32(j)) + 0.5) / 12.0;
                n += step(manga_lum(uv), mid);
            }
        }
        if n / 144.0 < q {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    return 0.5 * (lo + hi);
}

fn manga_interest(uv: vec2<f32>) -> f32 {
    let d = 0.03;
    let c = manga_lum(uv);
    let e = manga_lum(uv + vec2<f32>(d, 0.0));
    let w = manga_lum(uv - vec2<f32>(d, 0.0));
    let n = manga_lum(uv - vec2<f32>(0.0, d));
    let s = manga_lum(uv + vec2<f32>(0.0, d));
    let v = abs(e - c) + abs(w - c) + abs(n - c) + abs(s - c);
    let off = uv - vec2<f32>(0.5, 0.42);
    return (v + 0.04) * exp(-dot(off, off) * 9.0);
}

fn manga_point(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    var best = vec2<f32>(0.5);
    var score = -1.0;
    for (var j = 0; j < 14; j++) {
        for (var i = 0; i < 14; i++) {
            let uv = vec2<f32>(0.14) + vec2<f32>(f32(i), f32(j)) / 13.0 * 0.72;
            if distance(uv, a) < 0.26 || distance(uv, b) < 0.22 {
                continue;
            }
            let s = manga_interest(uv);
            if s > score {
                score = s;
                best = uv;
            }
        }
    }
    return best;
}

fn manga_st(i: i32) -> vec4<f32> {
    return flow_at(vec2<f32>((f32(i) + 0.5) / 10.0, 0.5));
}

// What is on: 0 verse, 1 hook, 2 nothing sung, 3 title.
fn manga_mode() -> f32 {
    let l = b_layer[0];
    if l.extra.z > 0.5 {
        return 3.0;
    }
    if l.focus > 0.55 && l.cut.z > 50.0 {
        return 2.0;
    }
    return select(0.0, 1.0, l.cut.w > 0.5);
}

@fragment
fn fs_manga_state(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let i = i32(v.uv.x * 10.0);
    if i < 4 && manga_st(6).w > 5.0 && manga_st(i).a > 0.5 {
        // the cover hasn't changed: keep what was measured
        return manga_st(i);
    }
    if i == 0 {
        // Black, dark tone and light tone, kept apart and away from the ends, whatever the cover.
        let a = clamp(manga_quantile(0.32), 0.125, 0.36);
        let b = clamp(manga_quantile(0.47), a + 0.085, 0.50);
        let c = clamp(manga_quantile(0.63), b + 0.09, 0.70);
        return vec4<f32>(a, b, c, 1.0);
    }
    if i == 1 {
        return vec4<f32>(manga_point(vec2<f32>(9.0), vec2<f32>(9.0)), 0.0, 1.0);
    }
    if i == 2 {
        return vec4<f32>(manga_point(manga_st(1).xy, vec2<f32>(9.0)), 0.0, 1.0);
    }
    if i == 3 {
        return vec4<f32>(manga_point(manga_st(1).xy, manga_st(2).xy), 0.0, 1.0);
    }
    if i == 4 {
        // lines so far, and the line's age last frame
        let was = manga_st(4);
        var n = was.x;
        if l.extra.x < 1.5 {
            n = 0.0;
        } else if l.cut.z < was.y - 0.3 {
            n = n + 1.0;
            if n >= 840.0 {
                n = 0.0;
            }
        }
        return vec4<f32>(n, min(l.cut.z, 100.0), 0.0, 1.0);
    }
    if i == 5 {
        // what is on: 0 verse, 1 hook, 2 nothing sung, 3 title; and for how long
        let was = manga_st(5);
        let mode = manga_mode();
        var age = was.y + l.extra.w;
        if abs(mode - was.x) > 0.5 {
            age = 0.0;
        }
        if l.extra.x < 1.5 {
            age = 9.0;
        }
        return vec4<f32>(mode, min(age, 60.0), 0.0, 1.0);
    }
    if i == 6 {
        // a fingerprint of the cover, and how many frames ago it changed: the slow drawing passes only run then
        let was = manga_st(6);
        let sig = vec3<f32>(manga_lum(vec2<f32>(0.31, 0.27)) + l.image_px.x * 0.01, manga_lum(vec2<f32>(0.62, 0.44)), manga_lum(vec2<f32>(0.45, 0.78)) + l.has_image);
        let same = distance(sig, was.xyz) < 0.004;
        return vec4<f32>(sig, select(0.0, min(was.w + 1.0, 9.0), same));
    }
    if i == 7 {
        // how far down the words sung so far reach: the balloon grows with them, row by row. y: a backing line is up
        var foot = 0.0;
        for (var j = 0; j < 44; j++) {
            let y = 0.02 + f32(j) * 0.019;
            for (var k = 0; k < 24; k++) {
                if textureSampleLevel(t_words, s_linear, vec2<f32>(mix(l.text_box.x, l.text_box.z, (f32(k) + 0.5) / 24.0), y), 3.0).a > 0.3 {
                    foot = y;
                    break;
                }
            }
        }
        let low = foot + 0.012;
        var left = 1.0;
        var right = 0.0;
        for (var k = 0; k < 64; k++) {
            let x = (f32(k) + 0.5) / 64.0;
            for (var j = 0; j < 4; j++) {
                if textureSampleLevel(t_words, s_linear, vec2<f32>(x, 0.885 + 0.014 * f32(j)), 3.0).a > 0.16 {
                    left = min(left, x);
                    right = max(right, x);
                }
            }
        }
        return vec4<f32>(low, left, right, 1.0);
    }
    if i == 8 {
        // the page on show (shot, mode) and the one before it, which lies underneath while the new panels fly in
        let was = manga_st(8);
        let now = vec2<f32>(l.cut.x, manga_mode());
        if l.extra.x < 1.5 {
            return vec4<f32>(now, now);
        }
        return vec4<f32>(now, select(was.zw, was.xy, distance(now, was.xy) > 0.5));
    }
    return vec4<f32>(0.0);
}

// --- the pen: the cover is inked once, in cover space, and kept --- //

// Patches of even tone with firm edges (a Kuwahara filter), and which way the shapes run.
@fragment
fn fs_manga_flat(v: Full) -> @location(0) vec4<f32> {
    let kept = textureSampleLevel(t_sim3, s_linear, v.uv, 0.0);
    if manga_st(6).w > 3.0 && kept.r > 0.0 {
        return kept;
    }
    let h = 1.0 / b_layer[0].res;
    var sum = 0.0;
    var total = 0.0;
    for (var k = 0; k < 8; k++) {
        var m = 0.0;
        var q = 0.0;
        for (var a = 0; a < 3; a++) {
            let th = (f32(k) + (f32(a) - 1.0) * 0.36) * TAU / 8.0;
            let dir = vec2<f32>(cos(th), sin(th));
            for (var r = 0; r < 3; r++) {
                let y = manga_lum(v.uv + dir * h * (0.8 + 2.0 * f32(r)));
                m += y;
                q += y * y;
            }
        }
        m /= 9.0;
        let dev = max(q / 9.0 - m * m, 0.0);
        let w = 1.0 / (1.0 + pow(dev * 2600.0, 3.0));
        sum += m * w;
        total += w;
    }
    var t = vec3<f32>(0.0);
    for (var j = -2; j <= 2; j++) {
        for (var i = -2; i <= 2; i++) {
            let o = vec2<f32>(f32(i), f32(j)) * 1.7;
            let gx = manga_lum(v.uv + (o + vec2<f32>(1.2, 0.0)) * h) - manga_lum(v.uv + (o - vec2<f32>(1.2, 0.0)) * h);
            let gy = manga_lum(v.uv + (o + vec2<f32>(0.0, 1.2)) * h) - manga_lum(v.uv + (o - vec2<f32>(0.0, 1.2)) * h);
            t += vec3<f32>(gx * gx, gy * gy, gx * gy) * exp(-dot(o, o) * 0.09);
        }
    }
    return vec4<f32>(max(sum / total, 0.0001), t);
}

fn manga_run(uv: vec2<f32>) -> vec2<f32> {
    let t = textureSampleLevel(t_sim3, s_linear, uv, 0.0).yzw;
    let a = 0.5 * atan2(2.0 * t.z, t.x - t.y);
    return vec2<f32>(-sin(a), cos(a));
}

// Pen lines: each spot looks along the shape it is on, so lines run on and specks drown.
// x: fine line, y: heavy contour (both > 0 where darker than round it), z: the tone, smoothed along the shape.
@fragment
fn fs_manga_ink(v: Full) -> @location(0) vec4<f32> {
    let kept = textureSampleLevel(t_sim4, s_linear, v.uv, 0.0);
    if manga_st(6).w > 3.0 && kept.a > 0.5 {
        return kept;
    }
    let h = 1.0 / b_layer[0].res;
    var fine = 0.0;
    var bold = 0.0;
    var tone = 0.0;
    var total = 0.0;
    for (var side = 0; side < 2; side++) {
        var at = v.uv;
        var dir = manga_run(at) * select(1.0, -1.0, side == 1);
        for (var k = 0; k < 9; k++) {
            if k > 0 || side == 0 {
                let across = vec2<f32>(-dir.y, dir.x);
                let w = exp(-f32(k * k) * 0.028);
                var g = vec4<f32>(0.0);
                var n = vec4<f32>(0.0);
                for (var i = -5; i <= 5; i++) {
                    let x = f32(i);
                    let y = textureSampleLevel(t_sim3, s_linear, at + across * h * x * 1.3, 0.0).x;
                    let e = exp(vec4<f32>(-x * x) * vec4<f32>(0.75, 0.24, 0.17, 0.05));
                    g += e * y;
                    n += e;
                }
                g /= n;
                fine += (g.y - g.x) * w;
                bold += (g.w - g.z) * w;
                tone += g.y * w;
                total += w;
            }
            at += dir * h * 1.5;
            let next = manga_run(at);
            dir = next * select(-1.0, 1.0, dot(next, dir) >= 0.0);
        }
    }
    return vec4<f32>(fine / total, bold / total, tone / total, 1.0);
}

// The inked cover, enlarged with a smooth cubic so contours stay round at any size.
fn manga_field(uv0: vec2<f32>) -> vec3<f32> {
    let size = 1000.0;
    let at = clamp(mirrored(uv0), vec2<f32>(0.002), vec2<f32>(0.998)) * size - 0.5;
    let i = floor(at);
    let f = at - i;
    let w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
    let w1 = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0;
    let w3 = f * f * f / 6.0;
    let w2 = 1.0 - w0 - w1 - w3;
    let a = (i - 0.5 + w1 / (w0 + w1)) / size;
    let b = (i + 1.5 + w3 / (w2 + w3)) / size;
    let ga = w0 + w1;
    let gb = w2 + w3;
    return textureSampleLevel(t_sim4, s_linear, vec2<f32>(a.x, a.y), 0.0).xyz * ga.x * ga.y
        + textureSampleLevel(t_sim4, s_linear, vec2<f32>(b.x, a.y), 0.0).xyz * gb.x * ga.y
        + textureSampleLevel(t_sim4, s_linear, vec2<f32>(a.x, b.y), 0.0).xyz * ga.x * gb.y
        + textureSampleLevel(t_sim4, s_linear, vec2<f32>(b.x, b.y), 0.0).xyz * gb.x * gb.y;
}

// --- print --- //

fn manga_expose(c: vec3<f32>) -> vec3<f32> {
    // Undoes the film's tone curve, so a print colour comes out as it is.
    let y = clamp(pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2)), vec3<f32>(0.0), vec3<f32>(0.985));
    let qa = 2.43 * y - 2.51;
    let qb = 0.59 * y - 0.03;
    let qc = 0.14 * y;
    let x = (-qb - sqrt(max(qb * qb - 4.0 * qa * qc, vec3<f32>(0.0)))) / (2.0 * qa);
    return max(x, vec3<f32>(0.0)) / 0.72;
}

// The spot colour: the cover's strongest, printed bright; red if the cover has none.
fn manga_spot() -> vec3<f32> {
    let k = i32(b_layer[0].knobs.x);
    if k == 2 {
        return vec3<f32>(0.90, 0.13, 0.10);
    }
    var best = vec3<f32>(0.9, 0.16, 0.12);
    var score = 0.16;
    for (var i = 0; i < 5; i++) {
        let c = pow(max(paint(i), vec3<f32>(0.0)), vec3<f32>(0.4545));
        let hi = max(c.r, max(c.g, c.b));
        let lo = min(c.r, min(c.g, c.b));
        let y = dot(c, vec3<f32>(0.3, 0.59, 0.11));
        let s = (hi - lo) * (0.4 + 0.6 * hi) * (1.0 - 0.85 * smoothstep(0.55, 0.8, y));
        if s > score {
            score = s;
            // push it to a clean printing ink of the same hue
            let pure = (c - vec3<f32>(lo)) / max(hi - lo, 0.001);
            best = mix(vec3<f32>(0.08), vec3<f32>(0.95), pure);
        }
    }
    let lum = dot(best, vec3<f32>(0.3, 0.59, 0.11));
    if lum < 0.34 {
        best = mix(best, vec3<f32>(1.0), (0.34 - lum) * 0.8);
    }
    return best;
}

// How much of a pixel is inked by a screen of strength `k` (0 = bare, 1 = solid). `q` is on the page.
fn manga_screen(q: vec2<f32>, k: f32) -> f32 {
    if k <= 0.004 {
        return 0.0;
    }
    if k >= 0.996 {
        return 1.0;
    }
    let px = pixel();
    if manga_tonekind == 1 {
        // a line screen
        let cell = max(6.0 * px, 0.0062);
        let u = dot(q, vec2<f32>(-0.5, 0.8660254)) / cell;
        let d = abs(fract(u) - 0.5) * cell;
        return sat((k * 0.5 * cell - d) / px + 0.5);
    }
    if manga_tonekind == 2 {
        // pen hatching: strokes that start and stop, a second direction for the darks
        var cov = 0.0;
        for (var n = 0; n < 2; n++) {
            if n == 1 && k < 0.38 {
                break;
            }
            let dir = select(vec2<f32>(-0.6, 0.8), vec2<f32>(0.8, 0.6), n == 1);
            let cell = max(7.0 * px, 0.0074);
            let along = dot(q, vec2<f32>(dir.y, -dir.x));
            let wob = (noise2(q * 46.0 + f32(n) * 7.0) - 0.5) * 0.5;
            let u = dot(q, dir) / cell + wob;
            let row = floor(u);
            let seg = noise2(vec2<f32>(along * 26.0 + row * 3.7, row * 1.31 + f32(n) * 9.0));
            let w = select(min(k * 1.15, 0.62), min((k - 0.3) * 1.0, 0.55), n == 1) * smoothstep(0.12, 0.45, seg + k * 0.35);
            let d = abs(fract(u) - 0.5) * cell;
            cov = max(cov, sat((w * 0.5 * cell - d) / px + 0.5));
        }
        return cov;
    }
    let cell = max(7.4 * px, 0.0076);
    let r = vec2<f32>(q.x * 0.7071 - q.y * 0.7071, q.x * 0.7071 + q.y * 0.7071) / cell;
    if k < 0.56 {
        let d = length(fract(r) - 0.5) * cell;
        return sat((sqrt(k / PI) * cell - d) / px + 0.5);
    }
    let d = length(fract(r + 0.5) - 0.5) * cell;
    return 1.0 - sat((sqrt((1.0 - k) / PI) * cell - d) / px + 0.5);
}

// The cover redrawn with a pen at `uv`; `du` is one screen pixel in cover uv, `q` the place on the page.
// Returns (black ink coverage, white line coverage, pen line coverage, tone value).
fn manga_draw(uv: vec2<f32>, du: f32, q: vec2<f32>, lift: f32) -> vec4<f32> {
    let c = manga_field(uv);
    let ex = manga_field(uv + vec2<f32>(du * 1.5, 0.0)) - c;
    let ey = manga_field(uv + vec2<f32>(0.0, du * 1.5)) - c;
    // how much each value changes over one screen pixel: every edge is exactly one pixel soft
    let per = max(sqrt(ex * ex + ey * ey) / 1.5, vec3<f32>(0.00008));
    let span = manga_t3 - manga_t1;
    let v = c.z + lift;
    let t1 = manga_t1 + manga_night * 0.06;
    let t2 = manga_t2 + manga_night * 0.08;
    let black = sat((t1 - v) / per.z + 0.5);
    let dark = sat((t2 - v) / per.z + 0.5);
    let light = sat((manga_t3 - v) / per.z + 0.5);
    // tone areas, cut like sheets of screentone: white, light screen, heavy screen, solid black
    var ink = max(manga_screen(q, mix(0.15 * light, 0.42, dark)), black);
    // pen strokes feather the blacks out into the dark tone, thick at the root and thinning to nothing
    let root = sat(1.0 - (v - t1) / ((t2 - t1) * 0.95));
    if root > 0.0 && dark > 0.0 {
        let cell = max(6.6 * pixel(), 0.0072);
        let dir = vec2<f32>(0.62, 0.785);
        let u = dot(q, dir) / cell + (noise2(q * 17.0) - 0.5) * 0.7;
        let own = rand2(vec2<i32>(i32(floor(u)), 13));
        let wf = sat(root * 1.25 - 0.45 * own) * 0.86;
        ink = max(ink, dark * sat((wf * 0.5 * cell - abs(fract(u) - 0.5) * cell) / pixel() + 0.5));
    }
    // the pen: fine lines, and a heavier contour that swells with the contrast; the pressure wanders
    let press = 0.75 + 0.5 * noise2(q * 19.0 + manga_pose * 0.21);
    let th = (0.0042 + span * 0.010) / press;
    let fine = sat((c.x - th) / per.x + 0.5);
    let bold = sat((c.y - th * 2.6) / per.y + 0.5);
    let drawn = max(fine, bold);
    ink = max(ink, drawn);
    // inside the blacks the light edges are left out as white lines
    let white = max(sat((-c.x - th * 1.1) / per.x + 0.5), sat((-c.y - th * 3.2) / per.y + 0.5)) * black;
    return vec4<f32>(ink, white, drawn, v);
}

// Lines rushing into a point: wedges thick at the outside, needle thin towards the middle, in uneven clumps.
fn manga_focus(q: vec2<f32>, at: vec2<f32>, inner: vec2<f32>, count: f32, seed: f32, weight: f32) -> f32 {
    let d = (q - at) / inner;
    let r = length(d);
    if r < 0.75 {
        return 0.0;
    }
    let th = atan2(d.y, d.x);
    let a = (th / TAU + 0.5) * count;
    let base = floor(a);
    let len = length(q - at);
    var cov = 0.0;
    for (var k = -1; k <= 1; k++) {
        let idx = base + f32(k);
        let wrapped = idx - count * floor(idx / count);
        let rn = rand23(vec2<i32>(i32(wrapped), i32(seed)));
        let clump = noise1(wrapped * 0.21 + seed * 3.1);
        if rn.x > 0.25 + clump * 0.85 {
            continue;
        }
        let tip = 1.0 + rn.y * rn.y * 0.75 + (clump - 0.5) * 0.2;
        if r < tip {
            continue;
        }
        let mid = idx + 0.5 + (rn.z - 0.5) * 0.9;
        let arc = abs(a - mid) * TAU / count * len;
        let grow = sat((r - tip) / 1.7);
        let w = weight * (0.12 + 0.88 * rn.z * rn.z) * grow * len * TAU / count;
        cov = max(cov, sat((w - arc) / pixel() + 0.5) * sat(w / pixel() * 1.3));
    }
    return cov;
}

// Speed lines along `dir`: hairlines and a few heavy strokes, tapered at both ends.
fn manga_speed(q: vec2<f32>, dir: vec2<f32>, seed: f32, density: f32, slide: f32) -> f32 {
    let s = dot(q, dir) - slide;
    let t = dot(q, vec2<f32>(-dir.y, dir.x));
    let h = 0.011;
    let base = floor(t / h);
    let cluster = noise1(t * 11.0 + seed * 5.3);
    var cov = 0.0;
    for (var k = -1; k <= 1; k++) {
        let j = base + f32(k);
        let rn = rand23(vec2<i32>(i32(j), i32(seed) + 77));
        if rn.x > density * (0.2 + cluster * cluster * 1.9) {
            continue;
        }
        let period = 0.7 + rn.z * 0.9;
        let u = fract(s / period + rn.y * 7.0);
        let len = 0.45 + 0.5 * fract(rn.z * 13.7);
        if u > len {
            continue;
        }
        let v = u / len;
        let taper = sat(min(v * 1.6, (1.0 - v) * 4.0));
        let heavy = select(0.16, 0.5, fract(rn.x * 37.0) > 0.86);
        let w = h * heavy * taper;
        let d = abs(t - (j + 0.5 + (rn.y - 0.5) * 0.7) * h);
        cov = max(cov, sat((w - d) / pixel() + 0.5) * sat(w / pixel()));
    }
    return cov;
}

// A splat of white ink: a ragged pool with spikes and thrown drops.
fn manga_splat(q: vec2<f32>, size: f32, seed: f32) -> f32 {
    let r = length(q);
    if r > size * 3.0 {
        return 0.0;
    }
    let th = atan2(q.y, q.x);
    let turns = th / TAU + 0.5;
    let n1 = noise1(turns * 11.0 + seed);
    let n2 = noise1(turns * 37.0 + seed * 2.0);
    let spike = pow(max(noise1(turns * 29.0 + seed * 7.0), 0.0), 5.0);
    let rim = size * (0.5 + 0.28 * n1 + 0.12 * n2 + 0.9 * spike);
    var cov = sat((rim - r) / pixel() + 0.5);
    for (var i = 0; i < 9; i++) {
        let rn = rand23(vec2<i32>(i, i32(seed * 13.0) + 5));
        let a = rn.x * TAU;
        let dist = size * (0.9 + 1.7 * rn.y);
        let rad = size * (0.03 + 0.12 * rn.z * rn.z);
        let p = q - vec2<f32>(cos(a), sin(a)) * dist;
        let along = vec2<f32>(dot(p, vec2<f32>(cos(a), sin(a))) * 0.6, dot(p, vec2<f32>(-sin(a), cos(a))));
        cov = max(cov, sat((rad - length(along)) / pixel() + 0.5));
    }
    return cov;
}

fn manga_seg(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, wa: f32, wb: f32) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = sat(dot(pa, ba) / dot(ba, ba));
    return length(pa - ba * h) - mix(wa, wb, h);
}

// The two sound effects everyone knows, brushed: go (which 0) and do (which 1). `p` in a unit box, y up.
fn manga_kana(p: vec2<f32>, which: i32) -> f32 {
    var d = 9.0;
    if which == 0 {
        d = min(d, manga_seg(p, vec2<f32>(-0.34, 0.22), vec2<f32>(0.24, 0.28), 0.062, 0.085));
        d = min(d, manga_seg(p, vec2<f32>(0.24, 0.28), vec2<f32>(0.20, -0.30), 0.092, 0.074));
        d = min(d, manga_seg(p, vec2<f32>(-0.38, -0.29), vec2<f32>(0.27, -0.25), 0.075, 0.09));
    } else {
        d = min(d, manga_seg(p, vec2<f32>(-0.20, 0.42), vec2<f32>(-0.17, -0.40), 0.10, 0.075));
        d = min(d, manga_seg(p, vec2<f32>(-0.16, 0.08), vec2<f32>(0.08, -0.02), 0.085, 0.075));
        d = min(d, manga_seg(p, vec2<f32>(0.08, -0.02), vec2<f32>(0.26, -0.17), 0.075, 0.03));
    }
    d = min(d, manga_seg(p, vec2<f32>(0.24, 0.47), vec2<f32>(0.34, 0.32), 0.062, 0.03));
    d = min(d, manga_seg(p, vec2<f32>(0.40, 0.53), vec2<f32>(0.50, 0.39), 0.062, 0.03));
    return d;
}

// --- the page --- //

fn manga_p(a: vec2<f32>, b: vec2<f32>, c: vec2<f32>, d: vec2<f32>, kind: i32) -> MangaPanel {
    return MangaPanel(a, b, c, d, kind);
}

// Page layouts: corners clockwise from the top left, in half frames (-1..1).
fn manga_count(lay: i32) -> i32 {
    var n = array<i32, 10>(3, 4, 3, 3, 3, 3, 2, 1, 3, 1);
    return n[lay];
}

fn manga_panel(lay: i32, i: i32) -> MangaPanel {
    switch lay * 8 + i {
        // 0: a tall close-up and two on the right
        case 0: { return manga_p(vec2<f32>(-1.0, 1.0), vec2<f32>(0.16, 1.0), vec2<f32>(-0.14, -1.0), vec2<f32>(-1.0, -1.0), manga_CLOSE); }
        case 1: { return manga_p(vec2<f32>(0.16, 1.0), vec2<f32>(1.0, 1.0), vec2<f32>(1.0, -0.04), vec2<f32>(0.046, 0.24), manga_WIDE); }
        case 2: { return manga_p(vec2<f32>(0.046, 0.24), vec2<f32>(1.0, -0.04), vec2<f32>(1.0, -1.0), vec2<f32>(-0.14, -1.0), manga_SPEED); }
        // 1: a wide strip of eyes over three
        case 8: { return manga_p(vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, 1.0), vec2<f32>(1.0, 0.04), vec2<f32>(-1.0, 0.36), manga_CLOSE); }
        case 9: { return manga_p(vec2<f32>(-1.0, 0.36), vec2<f32>(-0.34, 0.2544), vec2<f32>(-0.48, -1.0), vec2<f32>(-1.0, -1.0), manga_MID); }
        case 10: { return manga_p(vec2<f32>(-0.34, 0.2544), vec2<f32>(0.46, 0.1264), vec2<f32>(0.56, -1.0), vec2<f32>(-0.48, -1.0), manga_FOCUS); }
        case 11: { return manga_p(vec2<f32>(0.46, 0.1264), vec2<f32>(1.0, 0.04), vec2<f32>(1.0, -1.0), vec2<f32>(0.56, -1.0), manga_DARK); }
        // 2: three leaning columns
        case 16: { return manga_p(vec2<f32>(-1.0, 1.0), vec2<f32>(-0.22, 1.0), vec2<f32>(-0.46, -1.0), vec2<f32>(-1.0, -1.0), manga_DARK); }
        case 17: { return manga_p(vec2<f32>(-0.22, 1.0), vec2<f32>(0.52, 1.0), vec2<f32>(0.26, -1.0), vec2<f32>(-0.46, -1.0), manga_CLOSE); }
        case 18: { return manga_p(vec2<f32>(0.52, 1.0), vec2<f32>(1.0, 1.0), vec2<f32>(1.0, -1.0), vec2<f32>(0.26, -1.0), manga_SPEED); }
        // 3: one full drawing with two insets
        case 24: { return manga_p(vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, 1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, -1.0), manga_WIDE); }
        case 25: { return manga_p(vec2<f32>(-0.95, 0.91), vec2<f32>(-0.30, 0.93), vec2<f32>(-0.38, 0.20), vec2<f32>(-0.95, 0.14), manga_CLOSE); }
        case 26: { return manga_p(vec2<f32>(0.50, -0.22), vec2<f32>(0.95, -0.14), vec2<f32>(0.95, -0.91), vec2<f32>(0.40, -0.91), manga_DETAIL); }
        // 4: a slash across the page and a small cut-in
        case 32: { return manga_p(vec2<f32>(-1.0, 1.0), vec2<f32>(0.50, 1.0), vec2<f32>(-0.36, -1.0), vec2<f32>(-1.0, -1.0), manga_MID); }
        case 33: { return manga_p(vec2<f32>(0.50, 1.0), vec2<f32>(1.0, 1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-0.36, -1.0), manga_SPEED); }
        case 34: { return manga_p(vec2<f32>(-0.62, -0.36), vec2<f32>(-0.02, -0.28), vec2<f32>(-0.10, -0.90), vec2<f32>(-0.70, -0.92), manga_DETAIL); }
        // 5: three wide strips
        case 40: { return manga_p(vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, 1.0), vec2<f32>(1.0, 0.44), vec2<f32>(-1.0, 0.28), manga_DETAIL); }
        case 41: { return manga_p(vec2<f32>(-1.0, 0.28), vec2<f32>(1.0, 0.44), vec2<f32>(1.0, -0.40), vec2<f32>(-1.0, -0.20), manga_CLOSE); }
        case 42: { return manga_p(vec2<f32>(-1.0, -0.20), vec2<f32>(1.0, -0.40), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, -1.0), manga_SPEED); }
        // 6: two tall halves, one of them small
        case 48: { return manga_p(vec2<f32>(-1.0, 1.0), vec2<f32>(0.42, 1.0), vec2<f32>(0.28, -1.0), vec2<f32>(-1.0, -1.0), manga_FOCUS); }
        case 49: { return manga_p(vec2<f32>(0.42, 1.0), vec2<f32>(1.0, 1.0), vec2<f32>(1.0, -1.0), vec2<f32>(0.28, -1.0), manga_CLOSE); }
        // 7: the hook's splash, with two slivers of face
        case 56: { return manga_p(vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, 1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, -1.0), manga_WIDE); }
        case 57: { return manga_p(vec2<f32>(0.34, 0.96), vec2<f32>(0.97, 0.96), vec2<f32>(0.97, 0.46), vec2<f32>(0.44, 0.62), manga_CLOSE); }
        case 58: { return manga_p(vec2<f32>(-0.97, -0.46), vec2<f32>(-0.40, -0.66), vec2<f32>(-0.34, -0.96), vec2<f32>(-0.97, -0.96), manga_DETAIL); }
        // 8: strips the other way
        case 64: { return manga_p(vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, 1.0), vec2<f32>(1.0, 0.10), vec2<f32>(-1.0, 0.30), manga_CLOSE); }
        case 65: { return manga_p(vec2<f32>(-1.0, 0.30), vec2<f32>(1.0, 0.10), vec2<f32>(1.0, -0.46), vec2<f32>(-1.0, -0.46), manga_SPEED); }
        case 66: { return manga_p(vec2<f32>(-1.0, -0.46), vec2<f32>(1.0, -0.46), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, -1.0), manga_MID); }
        // 9: one drawing, the whole page
        default: { return manga_p(vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, 1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, -1.0), manga_WIDE); }
    }
}

// Which page a shot shows.
fn manga_layout(shot: f32, mode: i32) -> i32 {
    if mode == 3 {
        return 9;
    }
    if mode == 1 {
        return 7;
    }
    let s = i32(shot);
    let choice = i32(b_layer[0].knobs.z);
    if mode == 2 {
        return 3;
    }
    if choice == 1 {
        var a = array<i32, 4>(3, 6, 9, 4);
        return a[s % 4];
    }
    if choice == 2 {
        var a = array<i32, 4>(5, 8, 1, 8);
        return a[s % 4];
    }
    var a = array<i32, 7>(0, 1, 2, 3, 4, 6, 5);
    return a[(s + 6) % 7];
}

fn manga_mirror(shot: f32, lay: i32) -> bool {
    return lay != 9 && (i32(shot) / 3) % 2 == 1;
}

// A panel in page units (y up, the frame one tall), flipped left to right on mirrored pages.
fn manga_placed(lay: i32, i: i32, mirror: bool) -> MangaPanel {
    var p = manga_panel(lay, i);
    let h = vec2<f32>(aspect() * 0.5, 0.5);
    if mirror {
        let m = vec2<f32>(-1.0, 1.0);
        p = MangaPanel(p.b * m, p.a * m, p.d * m, p.c * m, p.kind);
    }
    p.a *= h;
    p.b *= h;
    p.c *= h;
    p.d *= h;
    return p;
}

fn manga_edge(q: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let e = b - a;
    let n = normalize(vec2<f32>(-e.y, e.x));
    let h = vec2<f32>(aspect() * 0.5, 0.5);
    let outer = (abs(a.x - b.x) < 0.001 && abs(abs(a.x) - h.x) < 0.001) || (abs(a.y - b.y) < 0.001 && abs(abs(a.y) - h.y) < 0.001);
    let inset = select(0.0085, 0.024, outer);
    return dot(q - a, n) + inset;
}

fn manga_sdf(q: vec2<f32>, p: MangaPanel) -> f32 {
    return max(max(manga_edge(q, p.a, p.b), manga_edge(q, p.b, p.c)), max(manga_edge(q, p.c, p.d), manga_edge(q, p.d, p.a)));
}

// Where panel i is on its way in: it slides along its own slant and overshoots a hair.
fn manga_slide(p: MangaPanel, i: i32, age: f32) -> vec2<f32> {
    let u = sat((age - f32(i) * 0.075) / 0.25);
    if u >= 1.0 {
        return vec2<f32>(0.0);
    }
    var dir = p.a - p.d;
    let top = p.b - p.a;
    if abs(top.y) > 0.02 && abs(dir.x) < 0.02 {
        dir = top;
    }
    dir = normalize(dir);
    if i % 2 == 1 {
        dir = -dir;
    }
    let k = 1.0 - u;
    let ease = k * k * k - 0.14 * sin(u * PI) * k;
    let far = select(1.15, 2.0, abs(dir.x) > 0.7);
    return dir * ease * far;
}

// The drawing inside a panel at page point `q`: print colour.
fn manga_art(p: MangaPanel, i: i32, lay: i32, q: vec2<f32>, shot: f32, gen: f32, shot_age: f32, mode: i32, paper: vec3<f32>, ink: vec3<f32>) -> vec3<f32> {
    let l = b_layer[0];
    let lo = min(min(p.a, p.b), min(p.c, p.d));
    let hi = max(max(p.a, p.b), max(p.c, p.d));
    let cen = (lo + hi) * 0.5;
    let size = hi - lo;
    let kind = p.kind;
    let seed = shot * 17.0 + f32(i) * 5.0 + gen * 3.0;
    let r = rand23(vec2<i32>(i32(seed), 19));
    // which part of the cover, how close
    let turnn = i32(gen + shot) % 3;
    var f = vec2<f32>(0.5, 0.47);
    var zoom = 1.04;
    if kind == manga_CLOSE {
        f = manga_pa;
        zoom = 2.3 + 0.7 * r.x;
    } else if kind == manga_MID {
        f = select(manga_pb, manga_pa, turnn == 1);
        zoom = 1.55 + 0.45 * r.x;
    } else if kind == manga_DETAIL {
        f = select(manga_pc, manga_pb, turnn == 2);
        zoom = 2.7 + 1.2 * r.x;
    } else if kind == manga_DARK {
        f = select(manga_pa, manga_pc, turnn == 0);
        zoom = 1.8 + 0.8 * r.x;
    } else if kind == manga_SPEED {
        f = select(manga_pa, manga_pb, turnn == 2);
        zoom = 1.25 + 0.4 * r.x;
    } else if kind == manga_FOCUS {
        f = manga_pa;
        zoom = 1.7 + 0.5 * r.x;
    }
    if mode == 1 && i == 0 {
        // the splash alternates between the whole picture and a face
        let view = i32(gen) % 4;
        f = select(vec2<f32>(0.5, 0.47), manga_pa, view == 1);
        zoom = select(1.06, 2.0, view == 1);
        if view == 3 {
            f = mix(manga_pb, manga_pa, 0.35);
            zoom = 1.5;
        }
    } else if kind == manga_WIDE && gen > 0.5 && lay != 9 {
        zoom = 1.04 + 0.5 * r.y;
        f = mix(f, manga_pa, 0.6);
    }
    // a slow push in, and a kick on the beat for the close ones
    zoom *= 1.0 + 0.05 * sat(shot_age / 9.0);
    if kind == manga_CLOSE || mode == 1 {
        zoom *= 1.0 + 0.03 * l.beat;
    }
    // The picture covers the panel: its longer side is one cover wide at zoom 1.
    let span = max(size.x, size.y);
    // a small cover must not be blown up into mush
    zoom = min(zoom, max(1.8, l.image_px.x * 5.5 * pixel() / span));
    let ia = l.image_px.x / max(l.image_px.y, 1.0);
    let half_uv = size * 0.5 / span / zoom;
    // in a wide strip the subject stands to one side, clear of the balloon
    var aim = f;
    if size.x > size.y * 1.7 {
        aim.x -= (f32((i + i32(shot)) % 2) - 0.5) * size.x * 0.4 / span / zoom;
    }
    var fc = clamp(aim, min(half_uv, vec2<f32>(0.5)), max(vec2<f32>(1.0) - half_uv, vec2<f32>(0.5)));
    let tall = select(1.0, ia, ia > 1.0);
    let wide = select(1.0, 1.0 / max(ia, 0.01), ia < 1.0);
    // re-inked: the hand is never quite in the same place twice
    let boil = (vec2<f32>(noise2(q * 26.0 + manga_pose * vec2<f32>(7.3, 3.1)), noise2(q * 26.0 + manga_pose * vec2<f32>(2.9, 8.7) + 40.0)) - 0.5) * 0.0032;
    let rel = q + boil - cen;
    let uv = fc + vec2<f32>(rel.x * wide, -rel.y * tall) / span / zoom;
    let du = pixel() / span / zoom;
    var lift = 0.0;
    if kind == manga_DETAIL {
        lift = -0.045;
    }
    if kind == manga_DARK {
        lift = -0.09;
    }
    if kind == manga_FOCUS || kind == manga_CLOSE {
        lift = 0.035;
    }
    let d = manga_draw(uv, du, q, lift);
    var cov = d.x;
    let edge_in = -manga_sdf(q, p);
    // a gradation of tone falling from the top, only in the bare areas
    if (kind == manga_WIDE || kind == manga_MID || kind == manga_DETAIL) && (r.z > 0.2 || lay == 3) {
        let g = sat((q.y - lo.y) / size.y * 2.1 - 1.05);
        cov = max(cov, manga_screen(q, g * g * 1.05) * sat((d.w - manga_t3) * 900.0) * (1.0 - d.z));
    }
    var white = d.y;
    var col: vec3<f32>;
    if manga_night > 0.5 {
        // white ink on black: the light parts are what is drawn
        let lit = sat((d.w - manga_t1) / max(manga_t3 - manga_t1, 0.05));
        var glow = manga_screen(q, sat((lit - 0.4) * 0.55));
        glow = max(glow, smoothstep(manga_t3 + 0.1, manga_t3 + 0.125, d.w));
        // the pen line turns white wherever it runs through the dark
        glow = select(max(glow, d.z), glow * (1.0 - d.z), d.w > manga_t2 + 0.04);
        glow = max(glow, d.y);
        cov = 1.0 - glow;
        white = 0.0;
        col = mix(ink, paper, glow);
    } else {
        col = mix(paper, ink, cov);
    }
    let fg = select(ink, paper, manga_night > 0.5);
    let bg = select(paper, ink, manga_night > 0.5);
    col = mix(col, fg, white * (1.0 - manga_night));
    // the spot plate: one small panel of the page is printed in two inks, its greys in the colour
    let small = size.x * size.y < aspect() * 0.55;
    if i32(l.knobs.x) != 1 && lay != 7 && lay != 9 && small && i == (i32(shot) + 1) % manga_count(lay) {
        let sl = manga_field(uv + vec2<f32>(4.0 * du, -3.0 * du)).z + lift;
        let m = smoothstep(manga_t1, manga_t1 + 0.006, sl) * (1.0 - smoothstep(manga_t3 - 0.004, manga_t3 + 0.004, sl));
        let spot = manga_spot();
        if manga_night > 0.5 {
            col *= mix(vec3<f32>(1.0), spot * 1.1, 0.9);
        } else {
            let dark_ink = step(0.5, d.x) * step(d.w, manga_t2);
            col = mix(col, col * mix(vec3<f32>(1.0), spot, 0.7), m * (1.0 - dark_ink * 0.5));
            // the dots themselves take the colour
            col = mix(col, spot * 0.55, d.x * smoothstep(manga_t1 + 0.02, manga_t1 + 0.07, d.w) * 0.6);
        }
    }
    // effects over the drawing
    let lines_age = floor(manga_pose * 0.5);
    if kind == manga_SPEED {
        let dir = normalize(select(vec2<f32>(1.0, 0.16), vec2<f32>(0.8, -0.6), r.x > 0.6));
        // the lines fly behind the subject: they keep off the middle of the drawing
        let away = (q - cen) / size;
        let hole = smoothstep(0.16, 0.5, abs(dot(away, vec2<f32>(-dir.y, dir.x))) + abs(dot(away, dir)) * 0.25 + (d.x - 0.5) * 0.05);
        let white_under = manga_speed(q, dir, floor(manga_pose / 3.0) * 0.0 + seed, 0.8 * hole + 0.05, l.travel * 2.2);
        let bare = sat((d.w - manga_t3) * 900.0) * (1.0 - d.z);
        // white lines cut through the drawing, black ones run over the bare paper
        let cut = manga_speed(q, dir, seed + 40.0, 0.7 * hole, l.travel * 2.2 + 0.3);
        col = mix(col, bg, sat(cut * 1.5) * (1.0 - bare) * step(0.12, hole));
        col = mix(col, fg, white_under * step(0.02, hole));
    } else if kind == manga_FOCUS && mode != 1 {
        let inner = size * vec2<f32>(0.30, 0.30) * (1.0 - 0.07 * l.beat);
        let away = length((q - cen) / inner);
        let spikes = max(manga_focus(q, cen, inner * 0.92, 120.0, seed + lines_age, 1.2), manga_focus(q, cen, inner * 1.02, 300.0, seed + lines_age + 3.0, 0.75));
        col = mix(col, ink, max(spikes, sat((away - 1.95) * 40.0)) * sat((away - 0.8) * 30.0));
    } else if kind == manga_DARK {
        // a black mood: ink pours down from the top, the sound effect rumbles up the side
        let g = sat((q.y - lo.y) / size.y);
        let pour = smoothstep(0.55, 1.0, g + (noise2(vec2<f32>(q.x * 55.0, seed)) - 0.5) * 0.5 * noise2(vec2<f32>(q.x * 9.0, seed + 3.0)));
        col = mix(col, ink, manga_screen(q, pour * 1.02));
        let streak = manga_speed(q, vec2<f32>(0.0, 1.0), seed, 0.55, 0.0);
        col = mix(col, ink, streak * smoothstep(0.35, 0.75, g));
    }
    if kind == manga_DARK || kind == manga_FOCUS || (mode == 2 && i == 0) {
        // go go go: menace, climbing one side of the panel
        let side = select(-1.0, 1.0, r.y > 0.5);
        for (var k = 0; k < 4; k++) {
            let fk = f32(k);
            var sz = min(size.x * 0.24, 0.1) * (1.0 + 0.17 * fk) * (1.0 + 0.1 * l.bass);
            var at = vec2<f32>(cen.x + side * (size.x * 0.28 - 0.012 * sin(fk * 2.3)), lo.y + 0.1 + fk * sz * 1.18);
            if mode != 2 {
                // hug the slanted side of the panel, wherever it is at this height
                var x0 = mix(p.d.x, p.a.x, sat((at.y - p.d.y) / max(p.a.y - p.d.y, 0.001)));
                var x1 = mix(p.c.x, p.b.x, sat((at.y - p.c.y) / max(p.b.y - p.c.y, 0.001)));
                sz = min(sz, (x1 - x0) * 0.3);
                at.x = select(x0 + sz * 0.72 + 0.014, x1 - sz * 0.72 - 0.014, side > 0.0);
            }
            if mode == 2 {
                sz *= 1.5;
                let m = select(1.0, -1.0, manga_mirror(shot, lay));
                at = vec2<f32>(m * (-aspect() * 0.5 + 0.13 + 0.125 * fk * (1.0 + 0.12 * fk)), -0.36 + fk * 0.035 + 0.012 * sin(fk * 2.0));
            }
            at += (vec2<f32>(rand1(manga_pose * 0.5 + fk * 9.0), rand1(manga_pose * 0.5 + fk * 9.0 + 4.0)) - 0.5) * 0.006;
            if distance(q, at) > sz * 1.2 {
                continue;
            }
            let kp = turn(q - at, 0.18 * side + 0.06 * sin(fk * 4.0)) / sz;
            let rough = (noise2(kp * 14.0 + fk * 9.0 + manga_pose * 0.61) - 0.5) * 0.0045;
            let kd = manga_kana(kp, 0) * sz + rough;
            if i32(l.knobs.x) != 1 {
                let kd2 = manga_kana(turn(q - at - vec2<f32>(0.011, -0.012), 0.18 * side + 0.06 * sin(fk * 4.0)) / sz, 0) * sz + rough;
                col = mix(col, manga_spot(), sat((0.004 - kd2) / pixel() + 0.5));
            }
            col = mix(col, paper, sat((0.0085 - kd) / pixel() + 0.5));
            col = mix(col, ink, sat(-kd / pixel() + 0.5));
        }
    }
    if kind == manga_CLOSE && mode != 1 {
        // the bare paper behind a face fills with lines rushing at it
        let face = cen + (manga_pa - fc) * vec2<f32>(1.0, -1.0) * span * zoom;
        let bare = sat((d.w - manga_t3) * 900.0) * (1.0 - d.z);
        let inner = vec2<f32>(0.30, 0.25) * (1.0 - 0.06 * l.beat);
        let rush = max(manga_focus(q, face, inner, 130.0, seed + floor(manga_pose / 3.0), 1.05), manga_focus(q, face, inner * 1.1, 340.0, seed + 5.0 + floor(manga_pose / 3.0), 0.5));
        col = mix(col, ink, rush * bare);
    }
    // white ink thrown over the black panels
    if (kind == manga_DARK || kind == manga_CLOSE) && r.y > 0.3 {
        let corner = vec2<f32>(select(lo.x + size.x * 0.12, hi.x - size.x * 0.12, r.x > 0.5), select(lo.y + size.y * 0.1, hi.y - size.y * 0.14, r.z > 0.5));
        let sp = manga_splat(q - corner, 0.03 + 0.025 * r.z + 0.008 * l.hit.w, seed);
        col = mix(col, paper, sp);
    }
    // the pen's last pass: a thin white breath inside the border
    col = mix(col, bg, sat((0.0075 - edge_in) / pixel()) * step(0.004, edge_in) * 0.0);
    return col;
}

// --- words --- //

fn manga_word(uv: vec2<f32>) -> vec4<f32> {
    let s = textureSampleLevel(t_words, s_linear, uv, 0.0);
    let inside = step(0.0, uv.x) * step(uv.x, 1.0) * step(0.0, uv.y) * step(uv.y, 0.85);
    let c = s.rgb / max(s.a, 0.001);
    // a word that is still fading in or out counts as there or not there, never as a ghost
    let whole = textureSampleLevel(t_sim2, s_linear, uv, 0.0).y;
    if whole < 0.5 {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(sat(s.a / whole) * inside, step(0.45, c.r - c.g), whole, 0.0);
}

// How far `uv` is from the nearest letter, in frame heights (from the two sim passes; far = 1).
fn manga_far(uv: vec2<f32>) -> f32 {
    if uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 0.86 {
        return 1.0;
    }
    return textureSampleLevel(t_sim2, s_linear, uv, 0.0).x;
}

// The words swollen by `r` (frame heights), for outlines.
fn manga_fat(uv: vec2<f32>, r: f32) -> f32 {
    return sat((r - manga_far(uv)) / pixel() + 0.5);
}

const manga_REACH: i32 = 22;

// Distance along x to the nearest letter, in texels of this half-size pass.
@fragment
fn fs_manga_near_x(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    var best = 99.0;
    var most = 0.0;
    if textureSampleLevel(t_words, s_linear, v.uv, 6.0).a > 0.0005 || textureSampleLevel(t_words, s_linear, v.uv, 4.0).a > 0.0005 {
        for (var i = -manga_REACH; i <= manga_REACH; i++) {
            let a = textureSampleLevel(t_words, s_linear, v.uv + vec2<f32>(f32(i) / l.res.x, 0.0), 1.0).a;
            if abs(i) < 7 {
                most = max(most, a);
            }
            if a > 0.45 {
                best = min(best, max(abs(f32(i)) + 0.5 - a, 0.0));
            }
        }
    }
    return vec4<f32>(best, most, 0.0, 1.0);
}

// Then down the columns: the true distance, in frame heights.
@fragment
fn fs_manga_near(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    var best = 99.0;
    var most = 0.0;
    if textureSampleLevel(t_words, s_linear, v.uv, 6.0).a < 0.0002 && textureSampleLevel(t_words, s_linear, v.uv, 5.0).a < 0.0002 {
        return vec4<f32>(1.0, 0.0, 0.0, 1.0);
    }
    for (var i = -manga_REACH; i <= manga_REACH; i++) {
        let got = textureSampleLevel(t_dye, s_linear, v.uv + vec2<f32>(0.0, f32(i) / l.res.y), 0.0);
        let h = got.x;
        if abs(i) < 7 {
            most = max(most, got.y);
        }
        if h < 98.0 {
            best = min(best, sqrt(h * h + f32(i * i)));
        }
    }
    return vec4<f32>(select(best / l.res.y, 1.0, best > 98.0), most, 0.0, 1.0);
}

// Is the accent word the letter next to here?
fn manga_accent_near(uv: vec2<f32>) -> bool {
    let k = vec2<f32>(1.0 / aspect(), 1.0) * 0.008;
    var hit = 0.0;
    for (var i = 0; i < 8; i++) {
        let t = f32(i) / 8.0 * TAU;
        let w = manga_word(uv + vec2<f32>(cos(t), sin(t)) * k);
        hit = max(hit, w.x * w.y);
    }
    return hit > 0.3;
}

fn manga_over(t: f32) -> f32 {
    let u = sat(t) - 1.0;
    return 1.0 + 2.7 * u * u * u + 1.7 * u * u;
}

// --- the frame --- //

@fragment
fn fs_manga(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let st = manga_st(0);
    if st.a > 0.5 {
        manga_t1 = st.x;
        manga_t2 = st.y;
        manga_t3 = st.z;
    }
    manga_pa = manga_st(1).xy;
    manga_pb = manga_st(2).xy;
    manga_pc = manga_st(3).xy;
    let lines = manga_st(4).x;
    let mode_now = manga_st(5);
    let mode = i32(mode_now.x + 0.5);
    let ink_choice = i32(l.knobs.x);
    manga_night = select(0.0, 1.0, ink_choice == 3);
    manga_tonekind = i32(l.knobs.y);
    manga_pose = floor(l.time * 12.0 + 0.001);
    let step24 = 1.0 / 24.0;
    let shot = l.cut.x;
    let shot_age = floor(l.cut.y * 24.0) * step24;
    let page_age = floor(min(l.cut.y, mode_now.y) * 24.0) * step24;
    let line_age = l.cut.z;
    let p = centred(v.uv);
    let px = pixel();

    // newsprint and ink
    let fibre = noise2(p * 310.0) * 0.6 + noise2(vec2<f32>(p.x * 900.0, p.y * 130.0)) * 0.4;
    let blotch = fbm(p * 5.0 + 3.0, 3);
    var paper = vec3<f32>(0.930, 0.905, 0.830) * (1.0 - 0.045 * (fibre - 0.5) - 0.04 * (blotch - 0.5));
    let edge_far = max(abs(p.x) / (aspect() * 0.5), abs(p.y) * 2.0);
    paper *= mix(vec3<f32>(1.0), vec3<f32>(0.955, 0.93, 0.875), smoothstep(0.72, 1.05, edge_far + (blotch - 0.5) * 0.2));
    var ink = vec3<f32>(0.072, 0.064, 0.072) + vec3<f32>(0.03, 0.028, 0.026) * sat(noise2(p * 170.0 + 9.0) * noise2(p * 23.0) * 1.7 - 0.45);
    if manga_night > 0.5 {
        paper = vec3<f32>(0.88, 0.87, 0.84) * (1.0 - 0.05 * (fibre - 0.5));
    }
    // every third page is printed on black, its gutters solid ink
    let black_page = mode == 0 && (i32(shot) + 1) % 3 == 0;
    let gut = select(paper, ink, manga_night > 0.5 || black_page);
    let rule = select(ink, paper, manga_night > 0.5 || black_page);

    // the camera over the page
    let cam_r = (rand1(shot * 3.0 + 1.0) - 0.5) * 0.012;
    let push = 1.004 + 0.022 * sat(l.cut.y / 8.0) + 0.006 * l.beat * select(0.3, 1.0, mode == 1);
    let pan = vec2<f32>(rand1(shot * 7.0) - 0.5, rand1(shot * 11.0) - 0.5) * 0.008 * sat(l.cut.y / 6.0);
    let q = turn(p, cam_r) / push + pan;

    let lay = manga_layout(shot, mode);
    let mir = manga_mirror(shot, lay);
    let n = manga_count(lay);
    // one panel takes a new drawing with each new line
    let active_ = i32(lines) % n;
    let resl = mode != 3 && line_age < 0.6 && page_age > line_age + 0.15;
    let la = floor(line_age * 24.0) * step24;

    var col = gut;
    var found = false;
    var moving = false;
    for (var k = 0; k < 4; k++) {
        let i = n - 1 - k;
        if i < 0 {
            break;
        }
        let pan_ = manga_placed(lay, i, mir);
        var off = manga_slide(pan_, i, page_age);
        let again = resl && i == active_ && mode != 1;
        if again {
            off = manga_slide(pan_, i % 2, la);
        }
        if dot(off, off) > 0.0 {
            moving = true;
        }
        let qq = q - off;
        let d = manga_sdf(qq, pan_);
        if d > 0.019 {
            continue;
        }
        if d > 0.0 {
            // the panel's own gutter, carried with it
            col = gut;
            found = true;
            break;
        }
        let gen = floor((lines + f32(n - 1 - i)) / f32(n));
        col = manga_art(pan_, i, lay, qq, shot, gen, shot_age, mode, paper, ink);
        // the ruled border, a little uneven, like a loaded pen
        let bw = 0.0052 + 0.0016 * noise2(qq * 24.0 + manga_pose * 0.7);
        col = mix(col, rule, sat((d + bw) / px + 0.5));
        found = true;
        break;
    }
    if !found && moving {
        // what was there before shows until the new panels arrive
        let before = manga_st(8);
        let oshot = floor(before.z + 0.5);
        let omode = i32(before.w + 0.5);
        let olay = manga_layout(oshot, omode);
        let omir = manga_mirror(oshot, olay);
        let on_ = manga_count(olay);
        {
            for (var k = 0; k < 4; k++) {
                let i = on_ - 1 - k;
                if i < 0 {
                    break;
                }
                let pan_ = manga_placed(olay, i, omir);
                let d = manga_sdf(q, pan_);
                if d > 0.0 {
                    continue;
                }
                let gen = floor((lines - 1.0 + f32(on_ - 1 - i)) / f32(on_));
                col = manga_art(pan_, i, olay, q, oshot, max(gen, 0.0), 6.0, omode, paper, ink);
                col = mix(col, rule, sat((d + 0.0055) / px + 0.5));
                break;
            }
        }
    }

    // ---- the hook: the whole page bursts ----
    let spot = manga_spot();
    let tb = l.text_box;
    let box_half = vec2<f32>((tb.z - tb.x) * 0.5 * aspect(), (tb.w - tb.y) * 0.5);
    let box_mid = centred(vec2<f32>((tb.x + tb.z) * 0.5, (tb.y + tb.w) * 0.5));
    let singing = line_age < 50.0 && mode != 3;
    if mode == 1 && box_half.y > 0.02 {
        let at = vec2<f32>(0.0, 0.03);
        let hit = exp(-l.hit.z * 9.0);
        let inner = clamp(box_half * vec2<f32>(0.82, 1.3), vec2<f32>(0.42, 0.22), vec2<f32>(0.66, 0.34)) * (1.0 - 0.07 * l.beat);
        let flash = i32(lines) % 2 == 1;
        let lseed = floor(manga_pose * 0.5) + lines * 7.0;
        let away = length((q - at) / inner);
        let burst = sat(mode_now.y / 0.12) * sat(line_age / 0.1 + 0.3);
        if flash && manga_night < 0.5 {
            // black flash: the page goes to ink and the light breaks out of the middle
            let spikes = max(manga_focus(q, at, inner * 0.95, 110.0, lseed, 1.3), manga_focus(q, at, inner * 1.05, 330.0, lseed + 3.0, 0.7));
            let dark = sat(manga_screen(q, smoothstep(1.5, 2.1, away)) + spikes);
            col = mix(col, ink, dark * burst);
        } else {
            let heavy = manga_focus(q, at, inner * (1.06 - 0.1 * hit), 130.0, lseed, 0.75 + 0.45 * l.bass);
            let hair = manga_focus(q, at, inner * (0.95 - 0.08 * hit), 360.0, lseed + 5.0, 0.3);
            col = mix(col, rule, max(heavy, hair) * burst);
        }
    }

    // ---- the words ----
    let text_on = box_half.y > 0.015 && box_half.x > 0.02;
    if mode == 1 {
        if singing && text_on {
            let flash_line = i32(lines) % 2 == 1;
            let hit = exp(-floor(l.hit.z * 24.0) * step24 * 14.0);
            let sc = 1.0 + 0.035 * l.beat + 0.09 * hit + 0.14 * (1.0 - sat(line_age / 0.14));
            let tilt = select(0.035, -0.035, i32(lines) % 2 == 1);
            let src_c = vec2<f32>(0.0, 0.03);
            let sq = turn(p - src_c, tilt) / sc + src_c;
            let suv = uncentred(sq);
            let w = manga_word(suv);
            let far = manga_far(suv);
            // a slab of spot colour thrown behind, a black rim, a white rim, a black skin
            let drop = vec2<f32>(-0.016 / aspect(), -0.018);
            let slab = manga_fat(suv + drop, 0.024);
            col = mix(col, select(spot, ink, ink_choice == 1), slab);
            col = mix(col, ink, sat((0.029 - far) * sc / px + 0.5));
            col = mix(col, paper, sat((0.019 - far) * sc / px + 0.5));
            // one line shouts in black ink, the next in white with a black skin
            let solid = !flash_line;
            let skin = sat((0.0062 - far) * sc / px + 0.5);
            var fill = select(paper, ink, solid);
            if !solid {
                col = mix(col, ink, skin);
            }
            if w.y > 0.5 && ink_choice != 1 {
                fill = spot;
                if solid {
                    col = mix(col, ink, skin);
                }
            } else if !solid {
                // a screentone falls into the foot of each letter
                let foot = sat((suv.y - tb.y) / max(tb.w - tb.y, 0.05) * 2.2 - 1.2);
                fill = mix(fill, ink, manga_screen(q, foot * 0.13));
            }
            col = mix(col, fill, sat((w.x - 0.5) * 1.6 + 0.5));
        }
    } else if singing && text_on {
        // a balloon or a caption box that belongs to the page
        var want = vec2<f32>(0.70, 0.62);
        if lay == 0 {
            want = vec2<f32>(0.70, 0.62);
        } else if lay == 1 {
            want = vec2<f32>(0.50, 0.73);
        } else if lay == 2 {
            want = vec2<f32>(0.62, 0.72);
        } else if lay == 3 {
            want = vec2<f32>(0.34, 0.69);
        } else if lay == 4 {
            want = vec2<f32>(0.66, 0.36);
        } else if lay == 5 {
            want = vec2<f32>(0.68, 0.30);
        } else if lay == 6 {
            want = vec2<f32>(0.34, 0.60);
        } else if lay == 8 {
            want = vec2<f32>(0.33, 0.62);
        } else {
            want = vec2<f32>(0.50, 0.70);
        }
        if mir {
            want.x = 1.0 - want.x;
        }
        // lines take turns: a little to one side, then the other
        let sway = (rand23(vec2<i32>(i32(lines), 5)) - 0.5).xy;
        want += sway * vec2<f32>(0.05, 0.07);
        let style = select(i32(lines + shot) % 3, 1, lay == 5 || lay == 8);
        let pad = select(vec2<f32>(select(0.062, 0.085, style == 2), 0.055), vec2<f32>(0.046, 0.044), style == 1);
        let grow = select(select(1.12, 1.0, style == 1), 1.04, style == 2);
        // only as tall as the rows sung so far; the rest of the line makes it swell
        let row_foot = clamp(manga_st(7).x, tb.y + 0.09, tb.w);
        let cutoff = (tb.w - row_foot) * 0.5;
        let full = box_half * grow + pad;
        let ax = vec2<f32>(full.x, (box_half.y - cutoff) * grow + pad.y);
        let reach = select(1.0, 1.18, style == 2);
        let half_uv = vec2<f32>(full.x * reach / aspect(), full.y * reach) + vec2<f32>(0.012, 0.018);
        let mid_uv = clamp(want, min(half_uv, vec2<f32>(0.5)), max(vec2<f32>(1.0, 0.875) - half_uv, vec2<f32>(0.5, min(half_uv.y, 0.5))));
        let home = centred(mid_uv);
        let mid = home + vec2<f32>(0.0, cutoff * grow);
        let pop = floor(line_age * 24.0) * step24;
        let sc = max(0.55 + 0.45 * manga_over(pop / 0.2), 0.01);
        let bq = (q - mid) / sc;
        var d: f32;
        var tail = 9.0;
        if style == 1 {
            let e = abs(bq) - ax;
            d = max(e.x, e.y);
        } else {
            let k = abs(bq) / ax;
            let square = mix(5.0, 3.2, sat((ax.y / ax.x - 0.3) * 3.0));
            let nn = pow(pow(k.x, square) + pow(k.y, square), 1.0 / square);
            if style == 2 {
                // a shout: spikes all round
                let th = atan2(bq.y / ax.y, bq.x / ax.x) / TAU + 0.5;
                let cells = 22.0;
                let c = th * cells + rand1(lines) * 3.0;
                let tri = abs(fract(c) - 0.5) * 2.0;
                let tall = 0.07 + 0.13 * rand1(floor(c + 0.5) + lines * 31.0);
                d = (nn - 1.0 - tall * pow(1.0 - tri, 1.6) + 0.03) * min(ax.x, ax.y);
            } else {
                d = (nn - 1.0) * min(ax.x, ax.y);
                // the tail points back into the picture
                let sx = select(1.0, -1.0, mid.x > 0.0);
                let sy = select(1.0, -1.0, mid.y > 0.12);
                let base = vec2<f32>(sx * ax.x * 0.55, sy * ax.y * 0.82);
                let tip = base + vec2<f32>(sx * 0.085, sy * 0.095);
                let ab = tip - base;
                let h = sat(dot(bq - base, ab) / dot(ab, ab));
                tail = length(bq - base - ab * h) - 0.036 * (1.0 - h);
                d = min(d, tail);
            }
        }
        let wob = (noise2(bq * 38.0 + manga_pose * 1.7) - 0.5) * 0.0026;
        d = (d + wob) * sc;
        let night = manga_night > 0.5;
        let skin = select(paper, ink, night);
        let pen = select(ink, paper, night);
        // a thin ring of gutter round it, so it sits on top of the drawing
        if style == 1 {
            // caption: a hard shadow and a double rule
            let sq = (q - mid - vec2<f32>(0.014, -0.016)) / sc;
            let se = abs(sq) - ax;
            col = mix(col, ink, sat(-max(se.x, se.y) / px + 0.5) * step(0.0, d));
            col = mix(col, skin, sat(-d / px + 0.5));
            col = mix(col, pen, sat((0.0042 - abs(d + 0.0042)) / px + 0.5));
            col = mix(col, pen, sat((0.0012 - abs(d + 0.0145)) / px + 0.5));
        } else {
            col = mix(col, skin, sat(-d / px + 0.5));
            let thick = select(0.0036, 0.0052, style == 2) * (1.0 + 0.5 * sat(-bq.y / ax.y));
            col = mix(col, pen, sat((thick - abs(d)) / px + 0.5));
        }
        let suv = uncentred((q - mid) / sc + vec2<f32>(0.0, 0.03 + cutoff * grow));
        let w = manga_word(suv);
        if w.x > 0.0 && d < 0.02 {
            var tc = pen;
            if w.y > 0.5 && ink_choice != 1 {
                tc = spot;
            }
            col = mix(col, tc, sat((w.x - 0.5) * 1.5 + 0.5));
        }
        if ink_choice != 1 && d < 0.0 {
            // the accent word gets a heavy key line, so any spot colour reads
            let far = manga_far(suv);
            if far < 0.02 && far > 0.0 && manga_accent_near(suv) {
                col = mix(col, select(ink, ink, night), sat((0.0065 - far) / px + 0.5) * (1.0 - sat((w.x - 0.5) * 1.5 + 0.5)));
            }
        }
    } else if mode == 3 && text_on {
        // the chapter title: a slab of paper across the foot of the splash
        let ax = vec2<f32>(box_half.x + 0.09, box_half.y + 0.075);
        let mid = box_mid + vec2<f32>(0.0, 0.035);
        let slant = (q.y - mid.y) * 0.22;
        let e = abs(q - mid - vec2<f32>(slant, 0.0)) - ax;
        let d = max(e.x, e.y);
        let es = abs(q - mid - vec2<f32>(slant + 0.018, -0.02)) - ax;
        col = mix(col, ink, sat(-max(es.x, es.y) / px + 0.5) * step(0.0, d));
        col = mix(col, paper, sat(-d / px + 0.5));
        col = mix(col, ink, sat((0.0048 - abs(d + 0.005)) / px + 0.5));
        col = mix(col, ink, sat((0.0012 - abs(d + 0.017)) / px + 0.5));
        let w = manga_word(v.uv);
        col = mix(col, ink, sat(w.x * 1.45));
    }
    // backing vocals: a small aside on its own torn strip of paper at the foot
    let aside = manga_st(7);
    if v.uv.y > 0.84 && aside.z > aside.y {
        let c = vec2<f32>(((aside.y + aside.z) * 0.5 - 0.5) * aspect(), 0.5 - 0.899);
        let e = abs(p - c - vec2<f32>((p.y - c.y) * 0.2, 0.0)) - vec2<f32>((aside.z - aside.y) * 0.5 * aspect() + 0.03, 0.037);
        let rough = (noise2(p * 60.0 + manga_pose * 1.3) - 0.5) * 0.002;
        let d = max(e.x, e.y) + rough;
        let skin = select(paper, ink, manga_night > 0.5);
        let pen = select(ink, paper, manga_night > 0.5);
        col = mix(col, pen, sat((0.004 - d) / px + 0.5));
        col = mix(col, skin, sat(-d / px + 0.5));
        let s = textureSampleLevel(t_words, s_linear, v.uv, 0.0).a;
        col = mix(col, pen, sat((s - 0.32) * 3.0));
    }

    // print: ink spreads unevenly, a few flecks
    let fleck = rand2(vec2<i32>(v.position.xy / max(l.res.y / 700.0, 1.0)) + vec2<i32>(i32(floor(l.time * 3.0)) * 0, 3));
    if fleck > 0.9992 {
        col = mix(col, vec3<f32>(0.2), 0.6);
    }
    col *= 1.0 - 0.02 * (noise2(p * 700.0 + manga_pose * 0.0) - 0.5);
    return vec4<f32>(manga_expose(col), 1.0);
}
