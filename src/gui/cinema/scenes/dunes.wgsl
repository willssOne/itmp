// Dunes: words as monuments in a colossal desert. Everything is prefixed dunes_.
// Metres; x right, y up, z into the picture. The lens is shifted, not tilted, so uprights stay upright; the horizon lies at DUNES_HOR.
// t_flow: three smooth noises, made once (the marches read them). t_dye (half size): distance to the sand, sun reaching it, sand smoking off the crests. t_sim2 (half size): light shafts, storm front (cover, light).
// Options: knobs.x time (sunset, noon, moonlight, eclipse), .y sand (cover, gold, red, white), .z wind (some, storm, still).

const DUNES_HOR: f32 = -0.17;
const DUNES_FOOT: f32 = -0.3;
const DUNES_LENS: f32 = 1.4;
const DUNES_EYE: f32 = 78.0;
const DUNES_WALL: f32 = 840.0;
const DUNES_FAR: f32 = 9000.0;

struct dunes_Set {
    side: f32,       // which side the slab stands on, 1 right
    eye: vec2<f32>,  // x, z in the desert
    zoom: f32,
    pan: vec2<f32>,
    sun: vec2<f32>,  // on screen
    disc: f32,
    slab: vec3<f32>, // x, z, half its width
    turn: f32,
    big: f32,
    gale: f32,
}

struct dunes_Light {
    sun: vec3<f32>,
    low: vec3<f32>,
    high: vec3<f32>,
    sand: vec3<f32>,
    pale: f32,       // 1 = light letters on a dark sky
}

fn dunes_accent(other: bool) -> vec3<f32> {
    var best = vec3<f32>(1.0);
    var score = -1.0;
    for (var i = 0; i < 5; i++) {
        let c = paint(i);
        let mx = max(max(c.r, c.g), c.b);
        let mn = min(min(c.r, c.g), c.b);
        let s = (mx - mn) / (mx + 0.03) * sqrt(mx);
        if s > score { score = s; best = lamp(i); }
    }
    if !other { return best; }
    var far = best;
    var d = 0.0;
    for (var i = 0; i < 5; i++) {
        let c = lamp(i);
        let k = length(c - best) * (0.15 + sqrt(luma(paint(i))));
        if k > d { d = k; far = c; }
    }
    return far;
}

fn dunes_light() -> dunes_Light {
    let l = b_layer[0];
    let time = i32(l.knobs.x + 0.5);
    let sand = i32(l.knobs.y + 0.5);
    let a = dunes_accent(false);
    let b = dunes_accent(true);
    var o: dunes_Light;
    // Sunset: the cover's strongest colour burns at the horizon.
    let warm = mix(a * vec3<f32>(1.0, 0.68, 1.0), vec3<f32>(1.0, 0.42, 0.16), 0.38);
    o.sun = mix(warm, vec3<f32>(1.0, 0.72, 0.45), 0.35);
    o.sun /= max(max(o.sun.r, o.sun.g), o.sun.b);
    o.low = vivid(warm, 0.85);
    o.low *= clamp(0.36 / max(luma(o.low), 0.05), 0.4, 2.2);
    o.high = mix(vec3<f32>(luma(b)), b, 0.75) + warm * 0.03;
    o.high *= 0.12 / max(luma(o.high), 0.03);
    o.pale = 0.0;
    if time == 1 {
        o.sun = vec3<f32>(1.0, 0.95, 0.86); o.low = mix(vec3<f32>(0.62, 0.66, 0.66), a * 0.8, 0.12); o.high = mix(vec3<f32>(0.06, 0.2, 0.42), b * 0.2, 0.2);
    } else if time == 2 {
        o.sun = mix(vec3<f32>(0.62, 0.76, 1.0), a, 0.15); o.low = mix(vec3<f32>(0.035, 0.06, 0.11), a * 0.09, 0.4); o.high = vec3<f32>(0.003, 0.006, 0.016) + b * 0.004; o.pale = 1.0;
    } else if time == 3 {
        o.sun = mix(a, vec3<f32>(1.0, 0.9, 0.8), 0.45); o.low = a * 0.1 + 0.004; o.high = b * 0.006 + 0.002; o.pale = 1.0;
    }
    o.sand = mix(vec3<f32>(0.62, 0.42, 0.27), vivid(a, 0.8), 0.28);
    if sand == 1 { o.sand = vec3<f32>(0.72, 0.42, 0.13); }
    if sand == 2 { o.sand = vec3<f32>(0.62, 0.13, 0.035); }
    if sand == 3 { o.sand = vec3<f32>(0.86, 0.83, 0.79); }
    return o;
}

fn dunes_set() -> dunes_Set {
    let l = b_layer[0];
    let n = i32(l.cut.x + 0.5);
    let shot = n % 4;
    let t = 40.0 * (1.0 - exp(-l.cut.y / 40.0));
    let big = smoothstep(0.1, 0.9, l.cut.w);
    let time = i32(l.knobs.x + 0.5);
    let wind = i32(l.knobs.z + 0.5);
    var s: dunes_Set;
    s.big = big;
    s.side = 1.0;
    s.zoom = 1.0 + 0.0016 * t;
    s.pan = vec2<f32>(0.0);
    s.sun = vec2<f32>(0.27, DUNES_HOR + 0.105);
    s.disc = 0.062;
    s.slab = vec3<f32>(0.56, 1150.0, 176.0);
    s.turn = -0.3;
    var at = vec2<f32>(310.0, 90.0);
    if shot == 1 {
        s.side = -1.0; at = vec2<f32>(2480.0, 700.0); s.slab = vec3<f32>(0.6, 1500.0, 236.0); s.turn = -0.42; s.sun = vec2<f32>(0.24, DUNES_HOR + 0.07);
    } else if shot == 2 {
        at = vec2<f32>(5230.0, 1900.0); s.slab = vec3<f32>(0.61, 1020.0, 168.0); s.turn = -0.5; s.sun = vec2<f32>(0.33, DUNES_HOR + 0.15); s.disc = 0.05;
    } else if shot == 3 {
        s.side = -1.0; at = vec2<f32>(7790.0, 3300.0); s.slab = vec3<f32>(0.55, 1250.0, 170.0); s.turn = -0.2; s.sun = vec2<f32>(0.2, DUNES_HOR + 0.12); s.disc = 0.075;
    }
    // Narrow frames keep the slab in the picture.
    let fit = min(1.0, aspect() / 1.78);
    s.slab.x *= fit;
    s.slab.z *= mix(1.0, fit, 0.6);
    s.sun.x *= fit;
    // The hook: a giant sun straight behind the letters.
    s.sun = mix(s.sun, vec2<f32>(0.12 * sin(f32(n) * 2.4), DUNES_HOR + 0.27), big);
    s.disc = mix(s.disc, 0.17, big);
    if time == 1 { s.disc *= 0.55; s.sun.y += 0.24; }
    if time == 2 { s.disc = mix(0.085, 0.24, big); s.sun.y += 0.13; }
    if time == 3 { s.disc = mix(0.1, 0.21, big); s.sun.y += 0.14; }
    s.sun.x *= s.side;
    s.slab.x *= s.side;
    s.turn *= s.side;
    s.eye = at + vec2<f32>(s.side * t * 2.6, t * 1.2);
    // No words: the long lens finds the slab.
    let alone = smoothstep(0.3, 1.0, l.focus) * (1.0 - l.extra.z) * (1.0 - l.extra.y);
    let ez = alone * alone * (3.0 - 2.0 * alone);
    s.zoom *= 1.0 + 0.42 * ez;
    s.pan = vec2<f32>(s.slab.x * 0.62, -0.03) * ez;
    s.gale = 0.35 + 0.65 * big;
    if wind == 1 { s.gale = 1.0; }
    if wind == 2 { s.gale = 0.0; }
    return s;
}

// From the frame to the scene's picture plane, before any zoom.
fn dunes_plane(uv: vec2<f32>, s: dunes_Set) -> vec2<f32> {
    let c = vec2<f32>(0.0, DUNES_HOR);
    return (centred(uv) - c) / s.zoom + c + s.pan;
}

fn dunes_ray(q: vec2<f32>) -> vec3<f32> {
    return normalize(vec3<f32>(q.x, q.y - DUNES_HOR, DUNES_LENS));
}

// The words, moved so that their lowest row stands on the sand, on the side away from the slab.
fn dunes_words(q: vec2<f32>, s: dunes_Set, lod: f32) -> vec4<f32> {
    let l = b_layer[0];
    var uv = uncentred(q);
    let foot = 0.5 - DUNES_FOOT;
    let away = select(0.0, 0.33, s.side < 0.0) * (1.0 - s.big);
    uv += vec2<f32>(-away, l.text_box.w - foot - 0.02);
    let top = smoothstep(0.915, 0.9, uv.y);
    let w = words_lod(uv, lod);
    return vec4<f32>(w.rgb, min(w.a * 1.36, 1.0) * top);
}

fn dunes_profile(u: f32) -> f32 {
    let f = fract(u);
    let a = f / 0.7;
    let b = (1.0 - f) / 0.3;
    return select(b * b * (1.7 - 0.7 * b), a * a * (1.55 - 0.55 * a), f < 0.7);
}

fn dunes_air_at(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t_sim2, s_linear, uv, 0.0);
}

// The desert repeats, mirrored, every 32 cells of its noise.
fn dunes_fold(p: vec2<f32>) -> vec2<f32> {
    return abs(fract(p / 64.0) * 2.0 - 1.0) * 32.0;
}

@fragment
fn fs_dunes_noise(v: Full) -> @location(0) vec4<f32> {
    let old = textureLoad(t_flow, vec2<i32>(v.position.xy), 0);
    if old.a > 0.5 { return old; }
    let c = v.uv * 32.0;
    return vec4<f32>(noise2(c), noise2(c + 131.0), noise2(c + 257.0), 1.0);
}

fn dunes_where(p: vec2<f32>, eye: vec2<f32>) -> vec2<f32> {
    // Beyond the letters the dunes are three times as large: mountains of sand.
    let big = select(1.0, 0.3, p.y > DUNES_WALL + 60.0);
    let w = (p + eye) * big;
    return w;
}

// Height of the sand; `p.y` counts from the camera, `eye` is where in the desert it stands.
fn dunes_h(p: vec2<f32>, eye: vec2<f32>, side: f32) -> f32 {
    let w = dunes_where(p, eye);
    return dunes_shape(p, eye, side, w, noise2(dunes_fold(w / 390.0)), noise2(dunes_fold(w / 610.0) + 131.0), noise2(dunes_fold(w / 130.0) + 257.0));
}

// The same from the stored noise: cheaper, a little faceted, good enough to find the way.
fn dunes_f(p: vec2<f32>, eye: vec2<f32>, side: f32) -> f32 {
    let w = dunes_where(p, eye);
    return dunes_shape(p, eye, side, w, textureSampleLevel(t_flow, s_linear, dunes_fold(w / 390.0) / 32.0, 0.0).r,
        textureSampleLevel(t_flow, s_linear, dunes_fold(w / 610.0) / 32.0, 0.0).g, textureSampleLevel(t_flow, s_linear, dunes_fold(w / 130.0) / 32.0, 0.0).b);
}

fn dunes_shape(p: vec2<f32>, eye: vec2<f32>, side: f32, w: vec2<f32>, n: f32, m: f32, k: f32) -> f32 {
    var h = 74.0 * (0.35 + 0.95 * m) * dunes_profile((w.x * 0.62 * side + w.y * 0.78) / 560.0 + n * 1.5 + 0.1 * k);
    h += 17.0 * (0.2 + n) * dunes_profile((-w.x * 0.45 * side + w.y * 0.9) / 175.0 + m * 2.6 + k * 0.35);
    // Low where the view to the letters' feet passes, mountains beyond.
    let sight = DUNES_EYE * (1.0 - p.y / DUNES_WALL);
    let near = clamp((sight - 2.0) / 92.0, 0.02, 0.75);
    let far = 0.06 + 0.55 * smoothstep(900.0, 1700.0, p.y) + 2.9 * smoothstep(1500.0, 4300.0, p.y);
    h *= select(far, near, p.y < DUNES_WALL) + 0.0;
    // Big dune close by, climbing out of the frame.
    let z0 = 175.0 + 0.35 * side * p.x + 16.0 * sin(p.x * 0.021 + eye.x);
    let top = 27.0 + 0.36 * side * p.x + 6.0 * k;
    let u = (p.y - z0) / 150.0;
    let hump = select(max(1.0 - u * 1.9, 0.0), max(1.0 + u * 1.25, 0.0), u < 0.0);
    return max(h, smin(top, 95.0, 20.0) * hump * hump * (1.6 - 0.6 * hump));
}

fn dunes_sundir(s: dunes_Set) -> vec3<f32> {
    return dunes_ray(s.sun);
}

// Where the ray meets the sand. Starts at `lo`; if it gets past `hop.x` it goes on at `hop.y`.
// Returns the distance, and the nearest miss on the way: how many pixels wide of a crest, and how far off that crest is.
fn dunes_march(rd: vec3<f32>, lo: f32, hop: vec2<f32>, px: f32, eye: vec2<f32>, side: f32) -> vec3<f32> {
    var t = lo;
    var was = lo;
    var miss = vec2<f32>(9.0, 0.0);
    var hopped = false;
    for (var i = 0; i < 58; i++) {
        let p = rd * t;
        let gap = DUNES_EYE + p.y - dunes_f(p.xz, eye, side);
        if gap < 0.0 {
            var a = was;
            var b = t;
            for (var j = 0; j < 5; j++) {
                let c = (a + b) * 0.5;
                let q = rd * c;
                if DUNES_EYE + q.y < dunes_f(q.xz, eye, side) { b = c; } else { a = c; }
            }
            return vec3<f32>(b, miss);
        }
        let wide = gap / (px * t);
        if wide < miss.x && t < 6000.0 { miss = vec2<f32>(wide, t); }
        was = t;
        t += max(gap * 0.75, select(0.0028, 0.008, t > 900.0) * t);
        if t > hop.x && !hopped { hopped = true; if hop.y > t { t = hop.y; was = t; } }
        if t > DUNES_FAR || (rd.y > 0.0 && p.y > 330.0) { return vec3<f32>(DUNES_FAR, miss); }
    }
    return vec3<f32>(select(t, DUNES_FAR, rd.y > 0.0), miss);
}

@fragment
fn fs_dunes_land(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let s = dunes_set();
    let rd = dunes_ray(dunes_plane(v.uv, s));
    if rd.y > 0.2 { return vec4<f32>(DUNES_FAR, 1.0, 0.0, 1.0); }
    // Sand in the air: gathered where the ray skims a crest.
    var t = 40.0;
    var was = t;
    var hit = DUNES_FAR;
    var smoke = 0.0;
    let blow = l.travel * 1.0 + l.time * 0.6;
    for (var i = 0; i < 76; i++) {
        let p = rd * t;
        let ground = dunes_f(p.xz, s.eye, s.side);
        let gap = DUNES_EYE + p.y - ground;
        if gap < 0.0004 * t {
            var a = was;
            var b = t;
            for (var j = 0; j < 5; j++) {
                let c = (a + b) * 0.5;
                let q = rd * c;
                if DUNES_EYE + q.y < dunes_f(q.xz, s.eye, s.side) { b = c; } else { a = c; }
            }
            hit = b;
            break;
        }
        let step_ = max(gap * 0.85, select(0.0035, 0.011, t > 900.0) * t);
        let tall = 4.0 + 0.006 * t;
        if gap < tall * 5.0 && s.gale > 0.0 {
            let up = p.y + DUNES_EYE;
            // Only what stands clear of the sand behind it smokes.
            let lee = dunes_f(p.xz + vec2<f32>(-s.side * 16.0, 24.0) * (1.0 + t * 0.001), s.eye, s.side);
            let crest = smoothstep(2.0, 14.0, up - lee);
            let wisps = noise2(vec2<f32>(p.x * 0.035 * s.side - blow * 1.5, gap * 0.22 + p.z * 0.02));
            smoke += crest * exp(-gap / tall) * smoothstep(0.3, 0.85, wisps) * min(step_, 60.0) * 0.022;
        }
        was = t;
        t += step_;
        if t > DUNES_FAR || (rd.y > 0.0 && p.y > 330.0) { break; }
    }
    // Out of steps while skimming the sand: that is sand.
    if hit >= DUNES_FAR && t < DUNES_FAR * 0.98 && rd.y < 0.0 { hit = t; }
    var lit = 1.0;
    if hit < DUNES_FAR {
        let sd = dunes_sundir(s);
        let q = rd * hit + vec3<f32>(0.0, DUNES_EYE + 0.4 + hit * 0.0012, 0.0);
        var d = 5.0 + hit * 0.006;
        for (var i = 0; i < 22; i++) {
            let r = q + sd * d;
            let g = r.y - dunes_f(r.xz, s.eye, s.side);
            lit = min(lit, 0.5 + 26.0 * g / d);
            if lit < 0.0 { break; }
            d += max(g * 0.8, d * 0.13);
        }
    }
    return vec4<f32>(hit, sat(lit), min(smoke * s.gale * (0.8 + 0.7 * l.bass), 1.5), 1.0);
}

@fragment
fn fs_dunes_air(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let s = dunes_set();
    let q = dunes_plane(v.uv, s);
    let j = jitter(v.position.xy);
    // Light between the letters.
    var open = 0.0;
    var total = 0.0;
    let way = (s.sun - q) * min(1.0, 0.62 / max(length(s.sun - q), 0.01));
    for (var i = 0; i < 12; i++) {
        let f = (f32(i) + j) / 12.0;
        let w = 1.0 - 0.6 * f;
        open += w * (1.0 - dunes_words(q + way * f, s, 2.0).a);
        total += w;
    }
    // The storm: a wall of dust rolling in from both sides.
    var wall = 0.0;
    var glow = 0.0;
    let storm = select(s.big, 1.0, i32(l.knobs.z + 0.5) == 1) * step(0.01, s.gale);
    if storm > 0.01 {
        let t = l.time * 0.05 + l.travel * 0.03;
        let c = vec2<f32>(abs(q.x - s.sun.x * 0.6), q.y - DUNES_HOR);
        let n = fbm(vec2<f32>(q.x * 4.2, q.y * 4.2 - t) + fbm(q * 2.3 + vec2<f32>(t, -t), 2) * 0.6, 4);
        let e = fbm(vec2<f32>(q.x * 4.2, q.y * 4.2 - t) + (s.sun - q) * 0.12 + fbm(q * 2.3 + vec2<f32>(t, -t), 2) * 0.6, 3);
        let top = (0.03 + 0.62 * smoothstep(0.2, 0.95, c.x) * (0.6 + 0.4 * aspect() / 1.78)) * storm;
        wall = smoothstep(-0.05, 0.05, top + (n - 0.5) * 0.42 * storm - c.y);
        glow = sat(0.42 + (n - e) * 3.4);
    }
    return vec4<f32>(open / total, wall * storm, glow, 1.0);
}

fn dunes_sky(q: vec2<f32>, s: dunes_Set, o: dunes_Light, far: bool) -> vec3<f32> {
    let l = b_layer[0];
    let time = i32(l.knobs.x + 0.5);
    let up = max(q.y - DUNES_HOR, 0.0);
    let d = length(q - s.sun);
    var c = mix(o.low, o.high, 1.0 - exp(-up * up * 3.2 - up * 0.9));
    let k = select(1.0, 0.16, o.pale > 0.5);
    c += o.sun * k * (0.6 * exp(-d * 3.4) + 0.5 * exp(-d * 9.0)) * (0.9 + 0.2 * l.bass);
    if far { return c; }
    // Thin high cloud, drawn out along the wind.
    let cl = fbm(vec2<f32>(q.x * 1.1 + q.y * 0.9 + s.eye.x, q.y * 7.0 / (0.35 + up * 1.4)), 4);
    let streak = smoothstep(0.5, 0.85, cl) * smoothstep(0.02, 0.2, up);
    c += streak * o.sun * k * (0.04 + 0.35 * exp(-d * 2.6));
    if time >= 2 {
        let g = q * 95.0;
        let r = rand23(vec2<i32>(floor(g)));
        let star = smoothstep(0.16, 0.02, length(fract(g) - 0.3 - 0.4 * r.xy)) * step(0.95, r.z);
        c += star * (0.2 + 1.2 * r.x * r.x) * smoothstep(0.1, 0.4, up) * smoothstep(s.disc, s.disc * 1.6, d);
    }
    let aa = 1.2 * pixel();
    if time == 3 {
        let a = atan2(q.y - s.sun.y, q.x - s.sun.x);
        let rays = 0.55 + 0.9 * noise1((a / TAU + 0.5) * 22.0 + 3.0) * noise1((a / TAU + 0.5) * 57.0);
        let out_ = max(d - s.disc, 0.0) / s.disc;
        c += o.sun * step(s.disc, d) * (3.4 * exp(-out_ * 10.0) + 0.4 * rays * exp(-out_ * 2.1)) * (0.85 + 0.35 * l.beat);
        c *= smoothstep(s.disc - aa, s.disc + aa, d);
        let bead = length(q - s.sun - s.disc * vec2<f32>(0.71, 0.71));
        c += o.sun * 9.0 * exp(-bead * bead / (s.disc * s.disc * 0.006));
    } else if time == 2 {
        let m = (q - s.sun) / s.disc;
        let r2 = dot(m, m);
        if r2 < 1.1 {
            let z = sqrt(max(1.0 - r2, 0.0));
            let seas = smoothstep(0.42, 0.62, fbm(m * 1.7 + 4.0, 4));
            let crater = fbm(m * 7.0, 3);
            c = mix(c, o.sun * (0.75 - 0.42 * seas + 0.3 * (crater - 0.5)) * (0.55 + 0.45 * z), smoothstep(1.0 + aa / s.disc, 1.0 - aa / s.disc, sqrt(r2)));
        }
    } else {
        let edge = smoothstep(s.disc + aa, s.disc - aa, d);
        let sunk = mix(vec3<f32>(1.0), o.sun, 0.35 + 0.4 * smoothstep(0.0, -s.disc, q.y - s.sun.y));
        c = mix(c, sunk * mix(4.5, 2.3, s.big), edge);
    }
    return c;
}

fn dunes_cap(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = b - a;
    return length(p - a - q * sat(dot(p - a, q) / dot(q, q))) - r;
}

// A camel with its load, one unit tall, feet at 0, walking to the right.
fn dunes_camel(p: vec2<f32>, step_: f32) -> f32 {
    var d = dunes_cap(p, vec2<f32>(-0.28, 0.6), vec2<f32>(0.26, 0.6), 0.13);
    d = min(d, dunes_cap(p, vec2<f32>(-0.04, 0.72), vec2<f32>(0.04, 0.86), 0.12));
    d = min(d, dunes_cap(p, vec2<f32>(0.32, 0.6), vec2<f32>(0.55, 0.92), 0.045));
    d = min(d, dunes_cap(p, vec2<f32>(0.55, 0.94), vec2<f32>(0.7, 0.9), 0.045));
    for (var i = 0; i < 4; i++) {
        let f = f32(i);
        let x = select(-0.26, 0.24, i > 1);
        d = min(d, dunes_cap(p, vec2<f32>(x, 0.55), vec2<f32>(x + 0.13 * sin(step_ + f * 2.2), 0.0), 0.032));
    }
    return d;
}

fn dunes_slab_hit(rd: vec3<f32>, s: dunes_Set) -> vec4<f32> {
    // returns distance, face u, v (0..1), 1 for the front and 2 for a side; 0 if missed
    let c = vec3<f32>(s.slab.x * s.slab.y / DUNES_LENS, s.slab.z * 0.93 - 12.0, s.slab.y);
    let o = vec3<f32>(0.0, DUNES_EYE, 0.0) - c;
    let a = turn(o.xz, s.turn);
    let b = turn(rd.xz, s.turn);
    let ro = vec3<f32>(a.x, o.y, a.y);
    let r = vec3<f32>(b.x, rd.y, b.y);
    let h = vec3<f32>(s.slab.z, s.slab.z, s.slab.z * 0.13);
    let m = 1.0 / r;
    let n = m * ro;
    let k = abs(m) * h;
    let t1 = -n - k;
    let t2 = -n + k;
    let near = max(max(t1.x, t1.y), t1.z);
    let far = min(min(t2.x, t2.y), t2.z);
    if near > far || near < 0.0 { return vec4<f32>(0.0); }
    let p = ro + r * near;
    if near == t1.z { return vec4<f32>(near, p.x / h.x * 0.5 + 0.5, 0.5 - p.y / h.y * 0.5, 1.0); }
    return vec4<f32>(near, p.z / h.z, 0.5 - p.y / h.y * 0.5, 2.0);
}

fn dunes_sand(rd: vec3<f32>, t: f32, q: vec2<f32>, s: dunes_Set, o: dunes_Light, lit: f32, haze_len: f32) -> vec3<f32> {
    let time = i32(b_layer[0].knobs.x + 0.5);
    let sd = dunes_sundir(s);
    let p = rd * t;
    let ep = 0.6 + t * 0.0022 + 0.004 * max(t - 900.0, 0.0);
    let h0 = dunes_h(p.xz, s.eye, s.side);
    var n = vec3<f32>(h0 - dunes_h(p.xz + vec2<f32>(ep, 0.0), s.eye, s.side), ep, h0 - dunes_h(p.xz + vec2<f32>(0.0, ep), s.eye, s.side));
    n = normalize(n);
    // Ripples: long wavy lines across the wind, forking, finer in the distance until they melt.
    let w = p.xz + s.eye;
    let bend = noise2(w * 0.035) * 3.0 + noise2(w * 0.13) * 0.8;
    let foot = t * pixel() / DUNES_LENS / max(-rd.y * 0.0 + abs(dot(rd, n)), 0.06);
    var bump = 0.0;
    for (var i = 0; i < 3; i++) {
        let f = array<f32, 3>(0.9, 0.31, 0.1)[i];
        let ph = (w.x * 0.55 * s.side + w.y * 0.83) * f + bend * (0.4 + f);
        bump += cos(ph * TAU) * smoothstep(0.45, 0.12, foot * f) * array<f32, 3>(0.13, 0.08, 0.035)[i];
    }
    n = normalize(n + vec3<f32>(0.55 * s.side, 0.0, 0.83) * bump * smoothstep(0.55, 0.95, n.y));
    // Shadows of the letters and the slab fall towards us.
    var open = 1.0;
    if p.z < DUNES_WALL && time != 1 {
        let k = (DUNES_WALL - p.z) / sd.z;
        let r = vec3<f32>(0.0, DUNES_EYE, 0.0) + p + sd * k;
        let at = vec2<f32>(r.x, r.y - DUNES_EYE) * DUNES_LENS / DUNES_WALL + vec2<f32>(0.0, DUNES_HOR);
        open = 1.0 - 0.93 * dunes_words(at, s, clamp(k / 260.0, 0.0, 4.0)).a;
    }
    if p.z < s.slab.y {
        let r = vec3<f32>(0.0, DUNES_EYE, 0.0) + p;
        let k = (s.slab.y - p.z) / sd.z;
        let at = r + sd * k - vec3<f32>(s.slab.x * s.slab.y / DUNES_LENS, s.slab.z, 0.0);
        let soft = 2.0 + k * 0.02;
        open *= 1.0 - 0.93 * smoothstep(soft, -soft, max(abs(at.x) - s.slab.z, abs(at.y) - s.slab.z));
    }
    var key = sd;
    if time == 1 { key = normalize(vec3<f32>(sd.x * 2.0 - 0.5 * s.side, 0.62, -0.25)); }
    let raw = dot(n, key);
    let sun = sat(raw * 1.15 + 0.03) * mix(lit, 1.0, f32(time == 1)) * open;
    let power = array<f32, 4>(4.6, 1.15, 0.55, 0.85)[clamp(time, 0, 3)];
    let skylight = (o.low * 0.05 + o.high * 0.26) * (0.4 + 0.6 * n.y);
    let grain = 0.93 + 0.14 * noise2(w * 3.0) * smoothstep(500.0, 60.0, t) + 0.1 * (noise2(w * 0.03) - 0.5);
    var c = o.sand * grain * (o.sun * sun * power + skylight);
    // Low light glances off the grains towards the lens.
    let half_ = normalize(sd - rd);
    c += o.sun * open * lit * pow(sat(dot(n, half_)), 28.0) * 0.32 * power * 0.4;
    // Beyond the letters the air is bright (or dark, by night), so that they stand out.
    let fog = max(1.0 - exp(-max(t - 250.0, 0.0) / haze_len), 0.5 * smoothstep(850.0, 1300.0, t));
    return mix(c, dunes_sky(vec2<f32>(q.x, DUNES_HOR + 0.02), s, o, true) * 0.8, fog * 0.72);
}

@fragment
fn fs_dunes(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let s = dunes_set();
    let o = dunes_light();
    let q = dunes_plane(v.uv, s);
    let rd = dunes_ray(q);
    let sd = dunes_sundir(s);
    let time = i32(l.knobs.x + 0.5);
    let air = dunes_air_at(v.uv);
    let e = 1.0 / l.res;
    // Distance to the sand, sharpened from the half-size march.
    let c0 = dye_at(v.uv);
    var lo = c0.x;
    var hi = c0.x;
    for (var i = 0; i < 4; i++) {
        let d = dye_at(v.uv + 3.0 * e * vec2<f32>(f32(i & 1) * 2.0 - 1.0, f32(i >> 1u) * 2.0 - 1.0)).x;
        lo = min(lo, d);
        hi = max(hi, d);
    }
    var t = DUNES_FAR;
    var miss = vec2<f32>(9.0, 0.0);
    if lo < DUNES_FAR {
        let m = dunes_march(rd, lo * 0.95, vec2<f32>(lo * 1.12, min(hi * 0.92, 7600.0)), pixel() / DUNES_LENS / s.zoom, s.eye, s.side);
        t = m.x;
        miss = m.yz;
    }
    let haze_len = mix(7500.0, 3000.0, s.gale);
    var sky = dunes_sky(q, s, o, false);
    let dust = mix(o.low, o.sun, 0.35) * select(0.85, 0.42, o.pale > 0.5);
    // The storm front, lit through from behind.
    let ds = length(q - s.sun);
    let front = dust * (0.12 + 1.35 * air.z * air.z) * (0.65 + 1.1 * exp(-ds * 2.2));
    sky = mix(sky, front, air.y * 0.92);
    var col = sky;
    var depth = DUNES_FAR;
    // The slab with the cover cut into it.
    let sl = dunes_slab_hit(rd, s);
    let veil = 1.0 - exp(-s.slab.y / haze_len * 0.8);
    if sl.w > 0.5 {
        depth = sl.x;
        let px = pixel() * s.slab.y / DUNES_LENS / (2.0 * s.slab.z);
        var c = o.sand * 0.1;
        if sl.w < 1.5 {
            let u = vec2<f32>(sl.y, sl.z);
            let m = 0.045;
            let i = (u - m) / (1.0 - 2.0 * m);
            let inside = min(min(i.x, 1.0 - i.x), min(i.y, 1.0 - i.y));
            let stone = fbm(u * vec2<f32>(9.0, 34.0), 4);
            // Blocks: joints between them, corners knocked off.
            let g = fract(u * vec2<f32>(3.0, 5.0) + vec2<f32>(0.5 * f32(i32(floor(u.y * 5.0)) & 1), 0.0));
            let joint = min(min(g.x, 1.0 - g.x) / 3.0, min(g.y, 1.0 - g.y) / 5.0);
            var pic = image_at(i);
            pic = mix(pic, o.sand * (0.25 + luma(pic)) * 1.3, 0.12 + 0.25 * smoothstep(0.55, 0.72, fbm(u * vec2<f32>(4.0, 9.0) + 3.0, 4)));
            let ed = 0.006;
            let relief = clamp((luma(quick_image(i + vec2<f32>(ed, ed))) - luma(quick_image(i - vec2<f32>(ed, ed)))) * 1.3, -0.35, 0.5);
            let gain = 0.42 / clamp(luma(soft_at(vec2<f32>(0.5))), 0.16, 0.5);
            c = pic * gain * (0.78 + 0.44 * stone) * (1.0 + relief) + 0.012 * o.low;
            c *= 0.25 + 0.75 * smoothstep(0.0, 0.003 + px, joint + 0.003 * (stone - 0.5));
            let crack = abs(fbm(u * 3.1 + 7.0, 4) - 0.5);
            c *= 0.35 + 0.65 * smoothstep(0.0, 0.007, crack + 0.02 * smoothstep(0.45, 0.6, noise2(u * 2.3)));
            let rim = o.sand * mix(0.06, 0.3, o.pale) * (0.6 + 0.8 * stone);
            c = mix(rim, c, smoothstep(-px, px, inside));
            c *= 1.0 - 0.6 * smoothstep(0.012, 0.0, inside) * step(0.0, inside);
            // Wind-blown sand has eaten the foot.
            let worn = smoothstep(0.8, 1.0, u.y + (stone - 0.5) * 0.25);
            c = mix(c, o.sand * 0.25 * luma(o.low + 0.2), worn * 0.7);
        } else {
            c = o.sand * o.sun * (0.25 + 0.75 * fbm(vec2<f32>(sl.y * 2.0, sl.z * 40.0), 3)) * (1.1 - 0.7 * sl.z);
        }
        col = mix(c, dunes_sky(q, s, o, true) * 0.8, veil * 0.45);
    }
    // The sand.
    let ground = t < DUNES_FAR && t < depth;
    var behind = col;
    if ground {
        col = dunes_sand(rd, t, q, s, o, c0.y, haze_len);
        depth = t;
    }
    // The crest the ray just cleared: its share of this pixel.
    if miss.x < 1.0 && miss.y < 1600.0 && t > miss.y * 1.15 && miss.y < depth + 1.0 {
        col = mix(dunes_sand(rd, miss.y, q, s, o, 0.6, haze_len), col, 0.5 + 0.5 * miss.x);
        if miss.y < DUNES_WALL { depth = min(depth, mix(miss.y, depth, step(0.0, miss.x))); }
    }
    // The letters: blocks of stone, their depth running towards the middle of the horizon.
    let here = depth > DUNES_WALL;
    if here && l.extra.y > 0.001 {
        let face = dunes_words(q, s, 0.0);
        let vp = vec2<f32>(0.0, DUNES_HOR);
        var flank = 0.0;
        var deep = 1.0;
        for (var i = 1; i <= 8; i++) {
            let f = f32(i) / 8.0;
            let a = dunes_words(vp + (q - vp) * (1.0 + 0.045 * f), s, 0.0).a;
            if a > flank { flank = a; deep = f; }
        }
        if max(flank, face.a) > 0.002 {
        let up = q.y - DUNES_FOOT;
        let strata = fbm(vec2<f32>(q.x * 5.0, q.y * 46.0 + 1.5 * noise2(q * 5.0)), 3);
        let pit = noise2(q * 160.0);
        let glare = exp(-ds * 3.0);
        var side_col = o.sand * o.sun * (0.1 + 0.75 * glare) * (0.8 + 0.4 * strata) * (1.0 - 0.45 * deep);
        var front_col = (o.sand * 0.02 + o.high * 0.02) * (0.6 + 0.8 * strata);
        if o.pale > 0.5 {
            side_col = o.sand * (o.low * 0.25 + o.sun * 0.03) * (0.7 + 0.5 * strata);
            let lit = array<f32, 4>(1.0, 1.9, 1.25, 1.35)[clamp(time, 0, 3)];
            front_col = mix(vec3<f32>(0.92, 0.89, 0.84), o.sun, 0.3) * lit * (0.8 + 0.3 * strata + 0.08 * pit);
        } else {
            // Bounce from the sand at the foot.
            if time == 1 { front_col = o.sand * 0.035 * (0.5 + strata); side_col = o.sand * 0.45 * (0.7 + 0.5 * strata) * (1.0 - 0.4 * deep); }
            front_col += o.sand * o.low * 0.05 * exp(-max(up, 0.0) * 14.0);
        }
        col = mix(col, side_col, flank * (1.0 - 0.0 * deep));
        col = mix(col, front_col, face.a);
        }
    }
    // Sand smoking off the crests, light between the letters.
    let shaft = pow(air.x, 2.2) * exp(-ds * 1.9) * select(1.0, 0.3, o.pale > 0.5);
    let word = select(0.0, dunes_words(q, s, 0.0).a, here);
    col += o.sun * shaft * (0.05 + 0.3 * s.big * s.gale) * (1.0 - 0.9 * word) * (0.85 + 0.4 * l.beat);
    let sm = c0.z * (1.0 - word) * smoothstep(0.0, 0.05, abs(1.0 - word));
    col = mix(col, dust * (0.7 + 2.2 * exp(-ds * 4.0)), 1.0 - exp(-sm * 1.1));
    // The caravan.
    let stepz = 560.0;
    let sizem = 8.5;
    let px = stepz / DUNES_LENS;
    let wx = q.x * px;
    let going = -s.side;
    let walk = fract(l.cut.y * 0.009) * 420.0;
    for (var i = 0; i < 6; i++) {
        let x = s.side * 75.0 + going * walk - going * f32(i) * 13.0 + 3.0 * rand1(f32(i) + 3.0);
        if abs(wx - x) < 10.0 {
            let gy = dunes_h(vec2<f32>(x, stepz), s.eye, s.side);
            let gq = DUNES_HOR + (gy - DUNES_EYE) / px;
            let a = vec2<f32>((wx - x) * going, (q.y - gq) * px) / sizem;
            let ph = l.time * 3.0 + f32(i) * 1.7;
            var d = dunes_camel(a, ph);
            if i == 0 { d = min(dunes_cap(a, vec2<f32>(0.0, 0.0), vec2<f32>(0.0, 0.4), 0.07), length(a - vec2<f32>(0.0, 0.52)) - 0.055); }
            let aa = pixel() * px / sizem;
            if t > stepz * 0.8 { col = mix(col, o.sand * o.high * 0.05, smoothstep(aa, -aa, d)); }
        }
    }
    // Backing vocals, written small across the dark sand in front.
    let low = words_at(v.uv);
    col = mix(col, mix(vec3<f32>(1.0), o.sun, 0.3) * 1.7, low.a * smoothstep(0.9, 0.915, v.uv.y));
    // Grains flying past the lens.
    if s.gale > 0.3 {
        let g = turn(centred(v.uv), 0.1 * s.side) + vec2<f32>(s.side * (l.travel * 0.9 + l.time * 0.4), 0.0);
        let c = g * vec2<f32>(5.0, 60.0);
        let r = rand23(vec2<i32>(floor(c)));
        let f = fract(c) - 0.5;
        let streak = smoothstep(0.5, 0.0, abs(f.x)) * smoothstep(0.3, 0.0, abs(f.y + (r.y - 0.5) * 0.4)) * step(0.965, r.x);
        col += dust * streak * 0.5 * (s.gale - 0.3) * (1.0 - word);
    }
    return vec4<f32>(max(col, vec3<f32>(0.0)), 0.0);
}
