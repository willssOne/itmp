// Stitch: macro machine embroidery on a jacket. Words are satin-stitched by a racing needle (chenille on the hook),
// the cover is a fill-stitched patch with a merrowed border. Everything is prefixed stitch_.
// The word plane is the cloth: screen -> cloth point q (the camera), words and memory are looked up at uncentred(q).
// Sims: t_flow = stitch memory (coverage, seconds since the needle passed, accent), t_dye = blur across,
// t_sim2 = blurred coverage (tight, wide), t_sim3 = thread direction tensor, t_sim4 = where the needle is.
// Options: knobs.x cloth (denim, fleece, satin, varsity), .y thread (white, gold, cover), .z stitch (satin, chenille, cross).
const stitch_P: f32 = 0.0074;

struct stitch_Cam {
    anchor: vec2<f32>,
    zoom: f32,
    rot: f32,
    shift: vec2<f32>,
    patch_c: vec2<f32>,
    patch_s: f32,
    patch_r: f32,
    az: f32,
    seam_a: vec4<f32>,
    seam_b: vec4<f32>,
}

fn stitch_clock() -> f32 {
    return floor(b_layer[0].time * 12.0 + 0.001) / 12.0;
}

fn stitch_camera() -> stitch_Cam {
    let l = b_layer[0];
    let A = aspect();
    let hook = step(0.5, l.cut.w);
    let title = step(0.5, l.extra.z);
    let shot = i32(l.cut.x + 0.5) % 4;
    let in_shot = min(floor(l.cut.y * 12.0) / 12.0, 9.0);
    var c: stitch_Cam;
    c.anchor = vec2<f32>(-0.13 * A, 0.0);
    c.shift = vec2<f32>(0.0);
    let right = 0.5 * A - 0.27;
    if shot == 0 {
        c.zoom = 1.0; c.rot = 0.0; c.patch_c = vec2<f32>(right, 0.03); c.patch_s = 0.215; c.patch_r = -0.045; c.az = 2.45;
        c.seam_a = vec4<f32>(right - 0.32, 0.0, 1.0, 0.06); c.seam_b = vec4<f32>(0.0, 0.405, -0.035, 1.0);
    } else if shot == 1 {
        c.zoom = 1.1; c.rot = -0.042; c.patch_c = vec2<f32>(right + 0.02, -0.13); c.patch_s = 0.25; c.patch_r = 0.07; c.az = 2.0;
        c.seam_a = vec4<f32>(0.0, 0.33, -0.09, 1.0); c.seam_b = vec4<f32>(right - 0.36, 0.0, 1.0, -0.16);
    } else if shot == 2 {
        c.zoom = 1.04; c.rot = 0.036; c.patch_c = vec2<f32>(right - 0.03, 0.14); c.patch_s = 0.2; c.patch_r = 0.035; c.az = 0.75;
        c.seam_a = vec4<f32>(0.0, -0.33, 0.06, 1.0); c.seam_b = vec4<f32>(right + 0.3, 0.0, 1.0, 0.1);
    } else {
        c.zoom = 1.11; c.rot = -0.018; c.patch_c = vec2<f32>(right + 0.11, 0.02); c.patch_s = 0.34; c.patch_r = -0.02; c.az = 2.75;
        c.seam_a = vec4<f32>(0.0, -0.37, -0.04, 1.0); c.seam_b = vec4<f32>(0.0, 0.41, 0.03, 1.0);
    }
    if hook > 0.5 {
        c.anchor = vec2<f32>(0.0);
        c.zoom = 1.0 + 0.035 * f32(shot % 2);
        c.rot = (f32(shot) - 1.5) * 0.013;
        c.patch_s = 0.21;
        let side = select(-1.0, 1.0, shot % 2 == 0);
        c.patch_c = vec2<f32>(side * (0.5 * A - 0.04), select(0.36, -0.36, shot < 2));
        c.patch_r = side * 0.12;
    }
    if title > 0.5 {
        c.anchor = vec2<f32>(0.0);
        c.zoom = 1.0; c.rot = -0.012;
        c.patch_c = vec2<f32>(0.0, 0.17); c.patch_s = 0.215; c.patch_r = -0.035;
    }
    // A slow push in, one pose at a time.
    c.zoom *= 1.0 + 0.004 * in_shot;
    // The break: the camera goes to the patch.
    let br = smoothstep(0.15, 0.95, l.focus) * (1.0 - title);
    let around = vec2<f32>(sin(stitch_clock() * 0.21) * 0.05, cos(stitch_clock() * 0.17) * 0.035);
    c.anchor = mix(c.anchor, c.patch_c + around * c.patch_s * 3.0, br);
    c.shift = (c.anchor - vec2<f32>(0.0)) * br;
    c.zoom = mix(c.zoom, 0.34 / c.patch_s * 1.0 + 0.012 * min(l.cut.y, 8.0), br);
    c.rot = mix(c.rot, c.patch_r * 0.5, br);
    // A narrow window: the patch moves down out of the way of the words.
    if A < 1.45 && hook < 0.5 && title < 0.5 && l.focus < 0.5 {
        c.patch_s *= 0.72;
        c.patch_c = vec2<f32>(0.5 * A - 0.22, -0.27);
    }
    return c;
}

// Screen (centred) to the cloth.
fn stitch_to_cloth(p: vec2<f32>, c: stitch_Cam) -> vec2<f32> {
    return c.anchor + turn(p - (c.anchor - c.shift), c.rot) / c.zoom;
}

fn stitch_to_screen(q: vec2<f32>, c: stitch_Cam) -> vec2<f32> {
    return turn((q - c.anchor) * c.zoom, -c.rot) + (c.anchor - c.shift);
}

fn stitch_accent() -> vec3<f32> {
    var best = lamp(0);
    var score = -1.0;
    for (var i = 0; i < 5; i++) {
        let c = paint(i);
        let mx = max(max(c.r, c.g), c.b);
        let mn = min(min(c.r, c.g), c.b);
        let s = (mx - mn) / (mx + 0.04) * sqrt(mx);
        if s > score {
            score = s;
            best = lamp(i);
        }
    }
    // Keep it bright enough to be thread.
    let y = luma(best);
    return mix(best, vec3<f32>(1.0), sat((0.16 - y) * 2.2));
}

// A second cover colour, of another hue than the first where there is one.
fn stitch_second(first: vec3<f32>) -> vec3<f32> {
    var best = first;
    var score = 0.02;
    let a = first / max(length(first), 0.01);
    for (var i = 0; i < 5; i++) {
        let c = paint(i);
        let mx = max(max(c.r, c.g), c.b);
        let mn = min(min(c.r, c.g), c.b);
        let n = c / max(length(c), 0.01);
        let s = (mx - mn) / (mx + 0.04) * sqrt(mx) * sat(length(a - n) * 2.2);
        if s > score {
            score = s;
            best = lamp(i);
        }
    }
    return mix(best, vec3<f32>(1.0), sat((0.14 - luma(best)) * 2.0));
}

// ------------------------------------------------------------------------------------------------ sims

@fragment
fn fs_stitch_mem(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let uv = v.uv;
    let w = words_at(uv);
    let prev = textureSampleLevel(t_flow, s_linear, uv, 0.0);
    let dt = min(l.extra.w, 0.15);
    let chroma = max(max(w.r, w.g), w.b) - min(min(w.r, w.g), w.b);
    var accent = select(prev.b * step(0.02, prev.r), select(0.0, 1.0, chroma > 0.12), w.a > 0.4);
    var age = 30.0;
    if w.a > 0.02 {
        if prev.r > 0.02 {
            age = min(prev.g + dt, 30.0);
        } else {
            // New thread: the needle starts at the left end of what just appeared and runs along it.
            var last = uv.x;
            var gap = 0;
            for (var k = 1; k < 56; k++) {
                let x = uv.x - f32(k) * 0.0068;
                if x < 0.0 {
                    break;
                }
                let at = vec2<f32>(x, uv.y);
                let a = words_lod(at, 3.0).a;
                let old = textureSampleLevel(t_flow, s_linear, at, 0.0).r;
                if a > 0.06 && old < 0.08 {
                    last = x;
                    gap = 0;
                } else {
                    gap += 1;
                    if gap >= 3 {
                        break;
                    }
                }
            }
            let speed = 1.3 + 0.9 * l.pace.x;
            age = -min((uv.x - last) / speed, 0.2);
            if l.extra.z > 0.5 || l.extra.x < 3.0 {
                age = 2.0;
            }
        }
    } else {
        var near = -100.0;
        let o = vec2<f32>(0.004 / aspect(), 0.004);
        for (var k = 0; k < 4; k++) {
            let d = vec2<f32>(select(-1.0, 1.0, (k & 1) == 0), select(-1.0, 1.0, (k & 2) == 0)) * o;
            let n = textureSampleLevel(t_flow, s_linear, uv + d, 0.0);
            if n.r > 0.3 {
                near = max(near, n.g);
                accent = n.b;
            }
        }
        if near > -100.0 {
            age = near;
        }
    }
    return vec4<f32>(w.a, age, accent, 1.0);
}

fn stitch_gauss(k: f32) -> f32 {
    return exp(-k * k * 0.18);
}

@fragment
fn fs_stitch_blurx(v: Full) -> @location(0) vec4<f32> {
    let A = aspect();
    var t = 0.0;
    var wide = 0.0;
    var total = 0.0;
    for (var i = -6; i <= 6; i++) {
        let k = f32(i);
        let g = stitch_gauss(k);
        t += words_lod(v.uv + vec2<f32>(k * 0.0022 / A, 0.0), 0.5).a * g;
        wide += words_lod(v.uv + vec2<f32>(k * 0.0075 / A, 0.0), 2.6).a * g;
        total += g;
    }
    return vec4<f32>(t / total, wide / total, 0.0, 1.0);
}

@fragment
fn fs_stitch_blury(v: Full) -> @location(0) vec4<f32> {
    var t = 0.0;
    var wide = 0.0;
    var total = 0.0;
    for (var i = -6; i <= 6; i++) {
        let k = f32(i);
        let g = stitch_gauss(k);
        t += textureSampleLevel(t_dye, s_linear, v.uv + vec2<f32>(0.0, k * 0.0022), 0.0).r * g;
        wide += textureSampleLevel(t_dye, s_linear, v.uv + vec2<f32>(0.0, k * 0.0075), 0.0).g * g;
        total += g;
    }
    return vec4<f32>(t / total, wide / total, 0.0, 1.0);
}

fn stitch_soft(uv: vec2<f32>) -> vec2<f32> {
    return textureSampleLevel(t_sim2, s_linear, uv, 0.0).rg;
}

// The stroke's across direction, as a double angle so that opposite edges agree.
@fragment
fn fs_stitch_grain(v: Full) -> @location(0) vec4<f32> {
    let A = aspect();
    let e = 0.005;
    var acc = vec2<f32>(0.0);
    var mag = 0.0;
    for (var j = -2; j <= 2; j++) {
        for (var i = -2; i <= 2; i++) {
            let o = vec2<f32>(f32(i) / A, f32(j)) * 0.0075;
            let at = v.uv + o;
            let gx = stitch_soft(at + vec2<f32>(e / A, 0.0)).r - stitch_soft(at - vec2<f32>(e / A, 0.0)).r;
            let gy = stitch_soft(at - vec2<f32>(0.0, e)).r - stitch_soft(at + vec2<f32>(0.0, e)).r;
            let wt = exp(-f32(i * i + j * j) * 0.22);
            acc += vec2<f32>(gx * gx - gy * gy, 2.0 * gx * gy) * wt;
            mag += (gx * gx + gy * gy) * wt;
        }
    }
    return vec4<f32>(acc, mag, 1.0);
}

// Where the needle is: the middle of what is being sewn this moment.
@fragment
fn fs_stitch_head(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let i = i32(v.uv.x * 4.0);
    let prev = textureSampleLevel(t_sim4, s_linear, vec2<f32>(0.125, 0.5), 0.0);
    var sum = vec2<f32>(0.0);
    var total = 0.0;
    var next = vec2<f32>(0.0);
    var ahead = 0.0;
    var low = 0.0;
    if i == 0 {
        for (var y = 0; y < 36; y++) {
            for (var x = 0; x < 64; x++) {
                let uv = (vec2<f32>(f32(x), f32(y)) + 0.5) / vec2<f32>(64.0, 36.0);
                let s = textureSampleLevel(t_flow, s_linear, uv, 0.0);
                if s.r > 0.25 {
                    if s.g > -0.04 && s.g < 0.09 {
                        sum += uv;
                        total += 1.0;
                        low = max(low, uv.y);
                    } else if s.g <= -0.04 {
                        next += uv;
                        ahead += 1.0;
                        low = max(low, uv.y);
                    }
                }
            }
        }
    }
    var pos = prev.xy;
    var on = max(prev.z - l.extra.w * 2.4, 0.0);
    if total > 0.5 {
        let t = vec2<f32>(sum.x / total, low + 0.012);
        pos = select(t, mix(prev.xy, t, 0.75), prev.z > 0.05);
        on = 1.0;
    } else if ahead > 0.5 {
        pos = vec2<f32>(next.x / ahead, low + 0.012);
        on = 1.0;
    }
    return vec4<f32>(pos, on, 1.0);
}

// ------------------------------------------------------------------------------------------------ cloth

struct stitch_Surf {
    albedo: vec3<f32>,
    n: vec3<f32>,
    gloss: f32,
    sharp: f32,
    spec: vec3<f32>,
}

// Slow folds of the garment, as slopes.
fn stitch_folds(q: vec2<f32>, amount: f32) -> vec2<f32> {
    let a = vec2<f32>(q.x * 1.3 + q.y * 0.9, q.y * 3.2 - q.x * 1.1);
    let b = vec2<f32>(q.x * 3.1 - q.y * 2.2, q.x * 0.8 + q.y * 1.4) + 17.0;
    let e = 0.05;
    let h0 = noise2(a) + 0.55 * noise2(b);
    let hx = noise2(a + vec2<f32>(1.3, -1.1) * e) + 0.55 * noise2(b + vec2<f32>(3.1, 0.8) * e);
    let hy = noise2(a + vec2<f32>(0.9, 3.2) * e) + 0.55 * noise2(b + vec2<f32>(-2.2, 1.4) * e);
    return vec2<f32>(h0 - hx, h0 - hy) / e * 0.1 * amount;
}

fn stitch_cloth(q: vec2<f32>, kind: i32, accent: vec3<f32>) -> stitch_Surf {
    var s: stitch_Surf;
    let tint = mix(accent, paint(0), 0.35);
    let tintn = tint / max(max(tint.r, tint.g), max(tint.b, 0.05));
    let bass = b_layer[0].bass;
    var fold = stitch_folds(q, 1.0 + 0.45 * bass);
    var slope = vec2<f32>(0.0);
    if kind == 0 {
        // Black denim: steep twill ribs, each a row of twisted yarns, with the pale weft peeping in the valleys.
        let dir = vec2<f32>(0.87, -0.49);
        let tan_ = vec2<f32>(-dir.y, dir.x);
        let slub = noise2(vec2<f32>(dot(q, dir) * 26.0, dot(q, tan_) * 11.0)) - 0.5;
        let r = dot(q, dir) / 0.0094 + slub * 0.75;
        let rib = floor(r);
        let fr = fract(r) - 0.5;
        let along = dot(q, tan_) / 0.0062 + rib * 0.41;
        let fa = fract(along) - 0.5;
        let h = rand23(vec2<i32>(i32(rib), i32(floor(along))));
        let yarn = sat(1.0 - fr * fr * 3.6);
        let twist = 0.82 + 0.18 * sin((along * 0.8 + fr * 2.2) * TAU);
        slope = dir * fr * 2.1 + tan_ * fa * 0.35;
        // Long streaks where the yarn is thicker or has worn pale.
        let streak = noise2(vec2<f32>(q.x * 70.0, q.y * 3.5)) * 0.6 + noise2(vec2<f32>(q.x * 4.0, q.y * 90.0)) * 0.4;
        let wear = noise2(q * 3.2 + 3.0);
        let valley = smoothstep(0.26, 0.48, abs(fr));
        let fleck = valley * step(0.45, h.x) * sat(1.0 - fa * fa * 5.0);
        let tone = mix(vec3<f32>(0.017, 0.022, 0.034), tintn * 0.026, 0.18);
        s.albedo = tone * (0.3 + 0.85 * yarn) * twist * (0.86 + 0.28 * h.y) * (0.55 + 0.9 * wear) * (0.65 + 0.7 * streak);
        s.albedo += vec3<f32>(0.075, 0.085, 0.11) * fleck * (0.25 + 1.0 * wear * streak);
        s.gloss = 0.03; s.sharp = 11.0; s.spec = vec3<f32>(0.75, 0.82, 1.0);
    } else if kind == 1 {
        // Hoodie jersey: columns of little V loops, heathered, with a fuzz over it.
        let g = q / vec2<f32>(0.0125, 0.0105);
        let col = floor(g.x);
        let f = vec2<f32>(fract(g.x) - 0.5, fract(g.y + abs(fract(g.x) - 0.5) * 1.3) - 0.5);
        let row = floor(g.y + abs(fract(g.x) - 0.5) * 1.3);
        let h = rand23(vec2<i32>(i32(col) * 2 + i32(step(0.5, fract(g.x))), i32(row)));
        let side = sign(f.x);
        let ax = (abs(f.x) - 0.24) / 0.2;
        let loop_h = sat(1.0 - ax * ax - f.y * f.y * 2.6);
        slope = vec2<f32>(side * ax * 1.1, f.y * 1.6) * 0.8;
        let fuzz = noise2(q * 520.0) * 0.6 + noise2(q * 230.0 + 9.0) * 0.4;
        s.albedo = mix(vec3<f32>(0.03), tintn * 0.045, 0.65) * (0.35 + 1.0 * loop_h) * (0.6 + 0.8 * h.x) * (0.55 + 0.9 * fuzz);
        s.albedo += vec3<f32>(0.12) * step(0.965, h.y) * loop_h + tintn * 0.06 * smoothstep(0.72, 0.95, fuzz);
        fold *= 1.35;
        s.gloss = 0.012; s.sharp = 4.0; s.spec = tintn;
    } else if kind == 2 {
        // Bomber satin: deep soft creases, a tight weave, long bright highlights.
        let w = vec2<f32>(noise2(q * 2.1 + 5.0), noise2(q * 2.4 + 31.0)) - 0.5;
        fold = stitch_folds(q * 1.25 + w * 0.5, 2.6 + 1.0 * bass);
        let crease = vec2<f32>(q.x * 2.6 + q.y * 5.5 + w.x * 3.0, q.x * 1.2 - q.y * 0.7);
        let c0 = noise2(crease);
        let ridge = 1.0 - abs(c0 - 0.5) * 2.0;
        let cx = noise2(crease + vec2<f32>(2.6, 1.2) * 0.04);
        let cy = noise2(crease + vec2<f32>(5.5, -0.7) * 0.04);
        slope = vec2<f32>(abs(cx - 0.5) - abs(c0 - 0.5), abs(cy - 0.5) - abs(c0 - 0.5)) * 9.0 * ridge * ridge;
        let weave = sin((q.x + q.y) * 1500.0) * sin((q.x - q.y) * 1500.0);
        s.albedo = tintn * 0.014 + 0.004;
        s.albedo *= 1.0 + 0.25 * weave;
        s.gloss = 0.42 * (1.0 + 0.1 * weave); s.sharp = 22.0; s.spec = mix(tintn, vec3<f32>(1.0), 0.25);
    } else {
        // Varsity wool: matted felt in the cover's colour.
        let a = noise2(q * 380.0);
        let b = noise2(vec2<f32>(q.x * 0.6 + q.y, q.y - q.x * 0.6) * 150.0 + 13.0);
        let m = noise2(q * 38.0);
        let h = noise2(q * 900.0);
        slope = vec2<f32>(a - 0.5, b - 0.5) * 1.6;
        s.albedo = mix(tintn * tintn, tintn * 0.35, 0.4) * 0.036 * (0.55 + 0.55 * a + 0.45 * m) + vec3<f32>(0.004);
        s.albedo += (tintn * 0.055 + 0.03) * smoothstep(0.78, 0.97, b * 0.6 + h * 0.4);
        s.gloss = 0.01; s.sharp = 3.0; s.spec = tintn;
    }
    s.n = normalize(vec3<f32>(fold + slope * 0.55, 1.0));
    return s;
}

struct stitch_Light {
    key: vec3<f32>,
    keyc: vec3<f32>,
    rim: vec3<f32>,
    rimc: vec3<f32>,
    amb: vec3<f32>,
}

fn stitch_shade(s: stitch_Surf, li: stitch_Light) -> vec3<f32> {
    let d1 = max(dot(s.n, li.key), 0.0);
    let d2 = max(dot(s.n, li.rim), 0.0);
    let h1 = normalize(li.key + vec3<f32>(0.0, 0.0, 1.0));
    let h2 = normalize(li.rim + vec3<f32>(0.0, 0.0, 1.0));
    var c = s.albedo * (li.amb + li.keyc * d1 + li.rimc * d2);
    c += s.spec * s.gloss * (li.keyc * pow(max(dot(s.n, h1), 0.0), s.sharp) * d1 + li.rimc * pow(max(dot(s.n, h2), 0.0), s.sharp * 0.6) * 0.8);
    return c;
}

// A thread lying along x: coverage of a rounded run from 0 to `len`, `w` half as wide; returns (mask, across -1..1).
fn stitch_dash(x: f32, y: f32, len: f32, w: f32) -> vec2<f32> {
    let dx = x - clamp(x, w, len - w);
    let d = length(vec2<f32>(dx, y));
    return vec2<f32>(smoothstep(w, w - 0.0014, d), clamp(y / w, -1.0, 1.0));
}

// A felled seam: the panel edge as a ridge, with two rows of contrast topstitching beside it.
fn stitch_seam(base: vec3<f32>, q: vec2<f32>, seam: vec4<f32>, li: stitch_Light, thread: vec3<f32>, under: stitch_Surf) -> vec3<f32> {
    let dir = normalize(seam.zw);
    let across = vec2<f32>(dir.x, dir.y);
    let along = vec2<f32>(-dir.y, dir.x);
    let wob = (noise1(dot(q, along) * 7.0 + seam.x * 3.0) - 0.5) * 0.006;
    let d = dot(q - seam.xy, across) + wob;
    let u = dot(q - seam.xy, along);
    if abs(d) > 0.075 {
        return base;
    }
    var col = base;
    // The folded band stands up a little: lit on one side, dark in the groove.
    var s = under;
    let ridge = d / 0.038;
    let inband = smoothstep(1.0, 0.82, abs(ridge));
    let tilt = sign(ridge) * pow(abs(ridge), 3.0) * 1.1;
    let pull = sin(u * 190.0 + noise1(u * 31.0) * 4.0) * 0.14 * smoothstep(0.5, 0.0, abs(abs(d) - 0.02) * 30.0);
    s.n = normalize(vec3<f32>(under.n.xy + across * tilt + along * pull, under.n.z));
    s.albedo = under.albedo * 1.5;
    col = mix(col, stitch_shade(s, li), inband);
    col *= 1.0 - 0.75 * smoothstep(0.007, 0.0, abs(abs(d) - 0.04)) - 0.5 * smoothstep(0.004, 0.0, abs(d + 0.002));
    for (var i = 0; i < 2; i++) {
        let off = select(-0.026, 0.02, i == 0);
        let per = 0.021;
        let phase = u + f32(i) * 0.008;
        let cell = floor(phase / per);
        let jit = (rand2(vec2<i32>(i32(cell), 5 + i)) - 0.5) * 0.0012;
        let t = stitch_dash(phase - cell * per - 0.0012, d - off - jit, per - 0.0022, 0.0038);
        // The needle hole shadow, then the thread over it.
        let sh = stitch_dash(phase - cell * per - 0.0012, d - off - jit + dot(li.key.xy, across) * 0.004, per - 0.0022, 0.0046);
        col *= 1.0 - 0.7 * sh.x;
        let n = normalize(vec3<f32>(across * t.y * 0.9 + under.n.xy, 1.0));
        let tw = 0.8 + 0.2 * sin((phase - d * 0.8) * 1900.0);
        let lit = thread * (li.amb + li.keyc * max(dot(n, li.key), 0.0) * 0.75 + li.rimc * max(dot(n, li.rim), 0.0) * 0.6) * tw;
        col = mix(col, lit, t.x);
    }
    return col;
}

// ------------------------------------------------------------------------------------------------ thread

// One satin or fill thread as a surface: `t` its direction, `a` across it (-1..1), `lean` the slope along it.
fn stitch_thread(albedo: vec3<f32>, t: vec2<f32>, a: f32, lean: f32, li: stitch_Light, metal: f32, rnd: f32) -> vec3<f32> {
    let perp = vec2<f32>(-t.y, t.x);
    let n = normalize(vec3<f32>(perp * a * 0.85 - t * lean, 1.0));
    let tg = normalize(vec3<f32>(t, lean + (rnd - 0.5) * 0.3));
    let d1 = max(dot(n, li.key), 0.0);
    let d2 = max(dot(n, li.rim), 0.0);
    let h1 = normalize(li.key + vec3<f32>(0.0, 0.0, 1.0));
    let h2 = normalize(li.rim + vec3<f32>(0.0, 0.0, 1.0));
    let th1 = dot(tg, h1);
    let th2 = dot(tg, h2);
    let s1 = pow(max(1.0 - th1 * th1, 0.0), 34.0);
    let s2 = pow(max(1.0 - th2 * th2, 0.0), 22.0);
    let round_ = sqrt(max(1.0 - a * a * 0.85, 0.0));
    var c = albedo * (li.amb * 1.6 + li.keyc * (0.12 + 0.62 * d1) + li.rimc * d2 * 0.5);
    let tone = mix(mix(albedo * 1.8 + 0.012, vec3<f32>(1.0), 0.55 * sat(luma(albedo) * 1.6)), albedo * 1.5, metal);
    c += tone * (li.keyc * s1 * d1 * (0.55 + 0.9 * metal) + li.rimc * s2 * d2 * (0.5 + 0.5 * metal)) * round_;
    return c * (0.2 + 0.8 * round_);
}

struct stitch_Out {
    col: vec3<f32>,
    mask: f32,
}

fn stitch_thread_colors(accent: vec3<f32>, which: i32, is_accent: bool, hook: bool) -> array<vec3<f32>, 3> {
    let second = stitch_second(accent);
    // fill, outline / satin border, felt
    var fill = vec3<f32>(0.9, 0.885, 0.85);
    var line = second * 0.07;
    var felt = accent * 0.2 + vec3<f32>(0.004);
    let gold = vec3<f32>(0.78, 0.5, 0.13);
    if which == 0 {
        if is_accent {
            fill = mix(accent, vec3<f32>(1.0), 0.1) * 0.95;
            line = second * 0.06;
        }
        if hook {
            fill *= 0.74;
            line = vec3<f32>(0.007, 0.007, 0.009);
            felt = select(accent, second, is_accent) * 0.15 + vec3<f32>(0.004);
        }
    } else if which == 1 {
        fill = gold;
        line = vec3<f32>(0.035, 0.022, 0.012);
        felt = vec3<f32>(0.14, 0.08, 0.022);
        if is_accent {
            fill = vec3<f32>(0.7, 0.68, 0.63);
            line = gold * 0.35;
        }
    } else {
        fill = mix(accent, vec3<f32>(1.0), sat((0.3 - luma(accent)) * 2.0)) * 0.95;
        line = vec3<f32>(0.55, 0.54, 0.5);
        felt = vec3<f32>(0.006, 0.006, 0.008);
        if is_accent {
            fill = vec3<f32>(0.84, 0.82, 0.78);
            line = accent * 0.6;
        }
    }
    return array<vec3<f32>, 3>(fill, line, felt);
}

// Satin-stitched letters over `under`.
fn stitch_satin(under: vec3<f32>, q: vec2<f32>, wuv: vec2<f32>, li: stitch_Light, accent: vec3<f32>, which: i32) -> vec3<f32> {
    let soft = stitch_soft(wuv);
    if soft.x < 0.012 {
        return under;
    }
    let A = aspect();
    var col = under;
    let ten = textureSampleLevel(t_sim3, s_linear, wuv, 0.0);
    // Thread direction, in eight steps: the letter is sewn in straight columns that meet in seams.
    var ang = 0.5 * atan2(ten.y, ten.x + 1e-7);
    if ten.z < 0.0004 {
        ang = 0.0;
    }
    ang = floor(ang / (PI / 8.0) + 0.5) * (PI / 8.0);
    let d = vec2<f32>(cos(ang), sin(ang));
    let perp = vec2<f32>(-d.y, d.x);
    let s = dot(q, perp) / stitch_P;
    let k = floor(s);
    let f = fract(s) * 2.0 - 1.0;
    let rnd = rand23(vec2<i32>(i32(k), i32(floor(ang * 3.0 + 9.0))));
    // Uneven thread lengths: each thread looks a little further or less far along itself.
    let duv = vec2<f32>(d.x / A, -d.y);
    let jig = (rnd.x - 0.5) * 0.0052;
    var cov = words_at(wuv + duv * jig).a;
    let mem_uv = wuv - vec2<f32>(perp.x / A, -perp.y) * f * 0.5 * stitch_P;
    let mem = textureSampleLevel(t_flow, s_linear, mem_uv, 0.0);
    let age = mem.g;
    // A word still fading in is sewn at full strength from its first pose.
    let young = 1.0 + 5.0 * smoothstep(0.16, 0.02, age);
    cov = sat(cov * young);
    let is_accent = mem.b > 0.5;
    let pal = stitch_thread_colors(accent, which, is_accent, false);
    let metal = select(0.0, 1.0, (which == 1 && !is_accent));
    let done = step(0.0, age);
    let grad = vec2<f32>(stitch_soft(wuv + vec2<f32>(0.004 / A, 0.0)).x - stitch_soft(wuv - vec2<f32>(0.004 / A, 0.0)).x,
                         stitch_soft(wuv - vec2<f32>(0.0, 0.004)).x - stitch_soft(wuv + vec2<f32>(0.0, 0.004)).x);
    let here = sat(words_at(wuv).a * young);
    // Cloth pushed up around the stitching: a soft shadow away from the light.
    let lu = normalize(li.key.xy);
    let drop = stitch_soft(wuv + vec2<f32>(lu.x / A, -lu.y) * 0.011).x;
    col *= 1.0 - 0.82 * smoothstep(0.08, 0.6, drop) * done;
    // Not yet sewn: the design is drawn on the cloth in washable chalk.
    let chalk = here * (1.0 - done);
    if chalk > 0.01 {
        col = mix(col, pal[0] * (0.35 + 0.25 * step(0.3, abs(f))) * (li.amb + li.keyc * 0.6), chalk);
    }
    // Underlay: the first loose layer, so no bare cloth shows through the letter.
    col = mix(col, pal[0] * 0.3 * (li.amb + li.keyc * 0.5), smoothstep(0.45, 0.75, here) * done);
    // The satin itself. Threads are round, so near the letter's edge the gaps between them show.
    let deep = smoothstep(0.42, 0.9, soft.x);
    var m = smoothstep(0.34, 0.62, cov);
    m *= mix(smoothstep(1.12, 0.6, abs(f)), 1.0, smoothstep(0.55, 0.85, cov) * smoothstep(0.3, 0.7, soft.x));
    let gn = grad / max(length(grad), 0.02);
    // The stroke is a padded roll: its slope comes from the wide blur, so it is round all the way across.
    let ow = 0.007;
    let gw = vec2<f32>(stitch_soft(wuv + vec2<f32>(ow / A, 0.0)).y - stitch_soft(wuv - vec2<f32>(ow / A, 0.0)).y,
                       stitch_soft(wuv - vec2<f32>(0.0, ow)).y - stitch_soft(wuv + vec2<f32>(0.0, ow)).y);
    let lean = clamp(dot(gw, d) * 3.4, -1.3, 1.3) + (1.0 - deep) * dot(gn, d) * 0.5 + (rnd.y - 0.5) * 0.1;
    var th = stitch_thread(pal[0] * (0.84 + 0.22 * rnd.z), d, f, lean, li, metal, rnd.y);
    // Gloss: a band of light that lies across the threads and wanders over the word as the lamp moves.
    let run = dot(q, normalize(vec2<f32>(1.0, 0.45))) - (fract(stitch_clock() * 0.17) * 2.6 - 1.3);
    let band_ = exp(-run * run * 60.0);
    let glint = exp(-pow((lean - 0.35 * dot(d, lu)) * 3.4, 2.0));
    th += mix(vec3<f32>(1.0), pal[0], 0.55) * glint * (0.3 + 1.5 * band_) * (1.0 - f * f) * (0.7 + 0.6 * rnd.x) * li.keyc * 0.5;
    th *= mix(0.6, 1.0, smoothstep(0.3, 0.75, soft.x));
    // The dark cleft between one thread and the next.
    th *= 0.34 + 0.66 * sqrt(max(1.0 - f * f * 0.98, 0.0));
    // The twist of the yarn.
    th *= 0.93 + 0.14 * sin((dot(q, d) + f * 0.0015 + rnd.x) * 2400.0);
    if metal > 0.5 {
        let cell = vec2<i32>(i32(k), i32(floor(dot(q, d) / 0.009 + rnd.x * 7.0)));
        let g = rand2(cell + vec2<i32>(i32(stitch_clock() * 6.0) * 17, 0));
        th += vec3<f32>(3.5, 2.6, 1.2) * step(0.975, g) * (1.0 - abs(f));
    }
    // Fresh stitches still stand proud and catch the light.
    th *= 1.0 + 0.7 * exp(-max(age, 0.0) * 9.0);
    col = mix(col, th, m * done);
    // The outline: a darker cord twisted along the edge.
    let ring = smoothstep(0.1, 0.16, soft.x) * (1.0 - smoothstep(0.55, 0.85, here));
    if ring > 0.002 && done > 0.0 {
        let glen = length(grad);
        let nrm = select(vec2<f32>(0.0, 1.0), grad / max(glen, 1e-5), glen > 1e-4);
        let tg = vec2<f32>(-nrm.y, nrm.x);
        let cross_ = clamp((soft.x - 0.27) / 0.19, -1.0, 1.0);
        let ph = (dot(q, tg) + dot(q, nrm) * 1.3) / 0.0075;
        let tw = fract(ph) * 2.0 - 1.0;
        let tdir = normalize(tg + nrm * 0.75);
        let oc = stitch_thread(pal[1], tdir, mix(tw, cross_, 0.45), cross_ * 0.5, li, metal * 0.5, fract(ph * 0.37));
        col = mix(col, oc * (0.6 + 0.4 * sqrt(max(1.0 - cross_ * cross_, 0.0))), ring);
    }
    return col;
}

// ------------------------------------------------------------------------------------------------ chenille

fn stitch_chenille(under: vec3<f32>, q: vec2<f32>, wuv: vec2<f32>, li: stitch_Light, accent: vec3<f32>, which: i32) -> vec3<f32> {
    let soft = stitch_soft(wuv);
    if soft.y < 0.012 && soft.x < 0.012 {
        return under;
    }
    let A = aspect();
    var col = under;
    let mem = textureSampleLevel(t_flow, s_linear, wuv, 0.0);
    let is_accent = mem.b > 0.5;
    let pal = stitch_thread_colors(accent, which, is_accent, true);
    let lu = normalize(li.key.xy);
    let ludv = vec2<f32>(lu.x / A, -lu.y);
    // The felt backing: a wider cut shape with a fuzzy, speckled edge, lifted off the jacket.
    let fz = (noise2(q * 420.0) - 0.5) * 0.035;
    let felt = smoothstep(0.07, 0.105, soft.y + fz);
    let fsh = stitch_soft(wuv + ludv * 0.016).y;
    col *= 1.0 - 0.7 * smoothstep(0.03, 0.2, fsh) * (1.0 - felt);
    if felt > 0.001 {
        let a = noise2(q * 300.0);
        let b = noise2(q * 130.0 + 7.0);
        let n = normalize(vec3<f32>((vec2<f32>(a, b) - 0.5) * 1.2, 1.0));
        var fc = pal[2] * (0.65 + 0.5 * a + 0.3 * b) + 0.018 * step(0.8, noise2(q * 600.0));
        fc *= li.amb * 2.0 + li.keyc * max(dot(n, li.key), 0.0) * 0.9 + li.rimc * 0.4;
        col = mix(col, fc, felt);
    }
    let here = sat(words_at(wuv).a * (1.0 + 5.0 * smoothstep(0.16, 0.02, mem.g)));
    let age = mem.g;
    let done = step(0.0, age);
    let grad = vec2<f32>(stitch_soft(wuv + vec2<f32>(0.004 / A, 0.0)).x - stitch_soft(wuv - vec2<f32>(0.004 / A, 0.0)).x,
                         stitch_soft(wuv - vec2<f32>(0.0, 0.004)).x - stitch_soft(wuv + vec2<f32>(0.0, 0.004)).x);
    let drop = stitch_soft(wuv + ludv * 0.012).x;
    col *= 1.0 - 0.7 * smoothstep(0.15, 0.65, drop) * done;
    col = mix(col, pal[0] * (0.4 + 0.35 * noise2(q * 420.0)) * (li.amb + li.keyc * 0.6), here * (1.0 - done));
    // Satin border hugging the pile: threads lying across it.
    let ring = smoothstep(0.02, 0.05, soft.x) * (1.0 - smoothstep(0.55, 0.85, here));
    if ring > 0.002 {
        let glen = length(grad);
        let nrm = select(vec2<f32>(0.0, 1.0), grad / max(glen, 1e-5), glen > 1e-4);
        let ang = floor(atan2(nrm.y, nrm.x) / (PI / 12.0) + 0.5) * (PI / 12.0);
        let dd = vec2<f32>(cos(ang), sin(ang));
        let s = dot(q, vec2<f32>(-dd.y, dd.x)) / (stitch_P * 0.9);
        let cr = clamp((soft.x - 0.22) / 0.23, -1.0, 1.0);
        let oc = stitch_thread(pal[1], dd, fract(s) * 2.0 - 1.0, cr * 0.8, li, select(0.0, 0.6, which == 1 && is_accent), rand1(s));
        col = mix(col, oc * (0.55 + 0.45 * sqrt(max(1.0 - cr * cr, 0.0))), ring);
    }
    // The pile: curly loops of fat yarn, each one a little ring with its own tilt and height.
    let K = 0.0148;
    let g = q / K;
    let gi = floor(g);
    var best = 0.0;
    var nrm = vec2<f32>(0.0);
    var at = vec2<f32>(0.0);
    var tone = 0.5;
    var across = 0.0;
    // Two layers of loops, one over the gaps of the other.
    for (var j = 0; j < 18; j++) {
        let second_ = j >= 9;
        let m = j % 9;
        let shifted = select(g, g + vec2<f32>(0.5, 0.47), second_);
        let cell = floor(shifted) + vec2<f32>(f32(m % 3) - 1.0, f32(m / 3) - 1.0);
        let r = rand23(vec2<i32>(cell) + select(vec2<i32>(0), vec2<i32>(311, -173), second_));
        let ce = cell + 0.5 + (r.xy - 0.5) * 0.75;
        let dv = shifted - ce;
        let dist = length(dv);
        let R = 0.3 + 0.2 * r.z;
        let tube = 0.34;
        let off = dist - R;
        if abs(off) < tube && dist < 1.3 {
            let dir = dv / max(dist, 0.001);
            let an = r.z * 37.0;
            let open = dot(dir, vec2<f32>(cos(an), sin(an)));
            if open > -0.6 {
                let hh = sqrt(tube * tube - off * off) / tube;
                // The loop leans: one side stands higher than the other.
                let h = hh * 0.5 + r.x * 0.45 + open * 0.2 + select(0.08, 0.0, second_);
                if h > best {
                    best = h;
                    nrm = dir * (off / tube) / max(hh, 0.35);
                    at = -dv * K;
                    tone = fract(r.y * 7.0 + r.z);
                    across = off / tube;
                }
            }
        }
    }
    // A loop belongs to the letter if its middle is inside it, so the edge of the pile is ragged.
    let cuv = wuv + vec2<f32>(at.x / A, -at.y) * select(0.0, 1.0, best > 0.0);
    let inc = smoothstep(0.3, 0.6, words_at(cuv).a);
    let gloop = textureSampleLevel(t_flow, s_linear, cuv, 0.0).g;
    let pile = max(inc * step(0.0, gloop) * step(0.001, best), smoothstep(0.55, 0.8, here) * done);
    // Between the loops, the deep of the pile.
    col = mix(col, pal[0] * (0.1 + 0.3 * noise2(q * 420.0)), smoothstep(0.5, 0.75, here) * done);
    if pile > 0.001 {
        let n = normalize(vec3<f32>(nrm * 1.25 + (noise2(q * 700.0) - 0.5) * 0.6, 1.0));
        let d1 = dot(n, li.key);
        let ao = 0.22 + 0.78 * smoothstep(0.0, 0.95, best);
        let plies = 0.84 + 0.32 * smoothstep(0.2, 0.8, 0.5 + 0.5 * sin((across * 2.2 + (g.x * nrm.y - g.y * nrm.x) * 3.2) * 3.0));
        var c = pal[0] * (li.amb * 1.4 + li.keyc * sat(d1 * 0.95 - 0.02) * 0.9 + li.rimc * max(dot(n, li.rim), 0.0) * 0.7);
        c *= ao * plies * (0.82 + 0.3 * tone) * (0.8 + 0.4 * noise2(q * 560.0 + tone * 9.0));
        if which == 1 && !is_accent {
            c += pal[0] * pow(max(dot(n, normalize(li.key + vec3<f32>(0.0, 0.0, 1.0))), 0.0), 18.0) * li.keyc * 0.9 * ao;
        }
        // The dome of the whole letter.
        c *= mix(0.6, 1.08, smoothstep(0.4, 0.95, soft.x));
        col = mix(col, c, pile);
    }
    return col;
}

// ------------------------------------------------------------------------------------------------ cross stitch

fn stitch_cross(under: vec3<f32>, q: vec2<f32>, wuv: vec2<f32>, li: stitch_Light, accent: vec3<f32>, which: i32) -> vec3<f32> {
    let soft = stitch_soft(wuv);
    if soft.y < 0.008 && soft.x < 0.008 {
        return under;
    }
    let A = aspect();
    var col = under;
    // Finer cloth for the smaller letters of a verse, so their counters stay open.
    let C = mix(0.0062, 0.0094, step(0.5, b_layer[0].cut.w));
    let g = q / C;
    let id = floor(g);
    let f = (g - id) * 2.0 - 1.0;
    let cq = (id + 0.5) * C;
    let back = cq - q;
    let cuv = wuv + vec2<f32>(back.x / A, -back.y);
    let cov = words_lod(cuv, mix(0.6, 1.3, step(0.5, b_layer[0].cut.w))).a;
    let mem = textureSampleLevel(t_flow, s_linear, cuv, 0.0);
    let pal = stitch_thread_colors(accent, which, mem.b > 0.5, false);
    let metal = select(0.0, 1.0, (which == 1 && mem.b < 0.5));
    let near = smoothstep(0.02, 0.1, soft.x);
    // The holes of the backing cloth show around the work.
    col *= 1.0 - 0.45 * near * smoothstep(0.5, 0.0, length(abs(f) - 1.0));
    if cov < 0.42 {
        return col;
    }
    if mem.g < 0.0 {
        let x = min(abs(f.x - f.y), abs(f.x + f.y)) * 0.707;
        return mix(col * 0.5, pal[0] * 0.55, smoothstep(0.4, 0.2, x));
    }
    let rnd = rand23(vec2<i32>(id));
    col *= 0.45;
    for (var i = 0; i < 2; i++) {
        // The lower leg first, then the upper one over it.
        let dir = select(vec2<f32>(0.707, -0.707), vec2<f32>(0.707, 0.707), i == 1);
        let perp = vec2<f32>(-dir.y, dir.x);
        let u = dot(f, dir);
        let v = dot(f, perp) + (rnd.x - 0.5) * 0.1;
        let w = 0.44 * sqrt(max(1.0 - pow(abs(u) / 1.3, 4.0), 0.25));
        let m = smoothstep(w, w - 0.14, abs(v)) * smoothstep(1.34, 1.18, abs(u));
        // The upper leg shades the lower.
        if i == 1 {
            col *= 1.0 - 0.5 * smoothstep(w + 0.3, w, abs(v)) * (1.0 - m);
        }
        if m > 0.001 {
            let a = clamp(v / w, -1.0, 1.0);
            let plies = 0.85 + 0.3 * smoothstep(0.3, 0.6, abs(fract((v * 1.6 + u * 0.5) * 1.1) - 0.5));
            var t = stitch_thread(pal[0] * (0.9 + 0.16 * rnd.y), dir, a, -u * abs(u) * 0.55, li, metal, rnd.z) * plies;
            t *= 1.0 + 0.6 * exp(-max(mem.g, 0.0) * 9.0);
            col = mix(col, t, m);
        }
    }
    return col;
}

// Small lettering (the artist, backing vocals): thin slanted satin in one bright thread, nothing around it but a shadow.
fn stitch_small(under: vec3<f32>, q: vec2<f32>, wuv: vec2<f32>, li: stitch_Light, accent: vec3<f32>, which: i32) -> vec3<f32> {
    let cov = words_at(wuv).a;
    let lu = normalize(li.key.xy);
    let sh = words_lod(wuv + vec2<f32>(lu.x / aspect(), -lu.y) * 0.005, 1.5).a;
    let col = under * (1.0 - 0.85 * smoothstep(0.02, 0.4, max(sh, stitch_soft(wuv).x * 1.4)));
    if cov < 0.01 {
        return col;
    }
    var tone = mix(accent, vec3<f32>(1.0), 0.62);
    if which == 1 {
        tone = vec3<f32>(0.85, 0.66, 0.3);
    }
    let d = vec2<f32>(0.94, 0.34);
    let s = dot(q, vec2<f32>(-d.y, d.x)) / 0.0042;
    let f = fract(s) * 2.0 - 1.0;
    let rnd = rand1(floor(s) + 300.0);
    let th = stitch_thread(tone * (0.9 + 0.2 * rnd), d, f * 0.7, 0.0, li, 0.0, rnd);
    return mix(col, th * 0.8 + tone * 0.42, smoothstep(0.2, 0.75, cov));
}

// ------------------------------------------------------------------------------------------------ patch

// The cover's colour at a place in the patch, rounded to what a box of thread spools would give.
fn stitch_spool(uv: vec2<f32>) -> vec4<f32> {
    let r = 0.007;
    var c = quick_image(uv) * 2.0;
    c += quick_image(uv + vec2<f32>(r, r * 0.4));
    c += quick_image(uv + vec2<f32>(-r, -r * 0.4));
    c += quick_image(uv + vec2<f32>(-r * 0.4, r));
    c += quick_image(uv + vec2<f32>(r * 0.4, -r));
    let e = pow(encoded(c / 6.0), vec3<f32>(0.87));
    let y = dot(e, vec3<f32>(0.3, 0.55, 0.15));
    let yq = (floor(y * 6.0) + 0.5) / 6.0;
    let chroma = e - y;
    let cq = floor(chroma / 0.13 + 0.5) * 0.13;
    let out_ = clamp(vec3<f32>(yq) + cq * 1.18 + (chroma - cq) * 0.35 + (y - yq) * 0.35, vec3<f32>(0.03), vec3<f32>(0.95));
    let id = floor(y * 6.0) * 1.0 + floor(chroma.r / 0.13 + 0.5) * 2.3 + floor(chroma.b / 0.13 + 0.5) * 3.7;
    return vec4<f32>(linear(out_) * 1.2, id);
}

fn stitch_box(u: vec2<f32>, r: f32) -> f32 {
    let d = abs(u) - vec2<f32>(1.0 - r);
    return length(max(d, vec2<f32>(0.0))) + min(max(d.x, d.y), 0.0) - r;
}

fn stitch_patch(under: vec3<f32>, q: vec2<f32>, cam: stitch_Cam, li: stitch_Light, accent: vec3<f32>, which: i32) -> vec3<f32> {
    let S = cam.patch_s;
    let local = turn(q - cam.patch_c, -cam.patch_r);
    let u = local / S;
    if max(abs(u.x), abs(u.y)) > 1.45 {
        return under;
    }
    var col = under;
    let rc = 0.13;
    let bw = 0.03 / S * 0.95;
    let d = stitch_box(u, rc);
    let lu = turn(normalize(li.key.xy), -cam.patch_r);
    // Its shadow on the jacket.
    let dsh = stitch_box(u + lu * 0.022 / S, rc);
    col *= 1.0 - 0.85 * smoothstep(bw + 0.09, bw - 0.05, dsh) * step(bw, d);
    var lk = li;
    lk.key = vec3<f32>(turn(li.key.xy, -cam.patch_r), li.key.z);
    lk.rim = vec3<f32>(turn(li.rim.xy, -cam.patch_r), li.rim.z);
    if d < 0.02 {
        // Fill stitching: each colour is sewn at its own angle, in short runs laid like bricks.
        let here = stitch_spool(vec2<f32>(u.x * 0.5 + 0.5, 0.5 - u.y * 0.5));
        let ang = floor(fract(here.w * 0.381) * 8.0) * (PI / 8.0);
        let dir = vec2<f32>(cos(ang), sin(ang));
        let perp = vec2<f32>(-dir.y, dir.x);
        let P = 0.0047;
        let across = dot(local, perp) / P;
        let row = floor(across);
        let a = fract(across) * 2.0 - 1.0;
        let len = 0.027;
        let along = dot(local, dir) / len + fract(row * 0.381) + rand1(row) * 0.2;
        let run = floor(along);
        let fa = fract(along);
        let rnd = rand23(vec2<i32>(i32(row), i32(run)));
        // The thread takes its colour from the middle of its run, so borders between colours are stitched, not cut.
        let mid = local + dir * (0.5 - fa) * len * 0.55 - perp * a * 0.5 * P;
        let c = stitch_spool(vec2<f32>(mid.x / S * 0.5 + 0.5, 0.5 - mid.y / S * 0.5));
        let lean = (fa - 0.5) * (fa - 0.5) * (fa - 0.5) * 4.5;
        var t = stitch_thread(c.rgb * (0.86 + 0.26 * rnd.x) * 0.9 + 0.003, dir, a, lean, lk, 0.0, rnd.y);
        // The needle holes at the ends of each run.
        t *= 0.7 + 0.3 * smoothstep(0.0, 0.11, min(fa, 1.0 - fa));
        col = mix(col, t, smoothstep(0.015, -0.01, d));
        // A sewn line where the picture changes sharply.
        let o = 0.018;
        let ya = luma(quick_image(vec2<f32>(u.x * 0.5 + 0.5 - o * 0.5, 0.5 - u.y * 0.5)));
        let yb = luma(quick_image(vec2<f32>(u.x * 0.5 + 0.5 + o * 0.5, 0.5 - u.y * 0.5)));
        let yc = luma(quick_image(vec2<f32>(u.x * 0.5 + 0.5, 0.5 - u.y * 0.5 - o * 0.5)));
        let yd = luma(quick_image(vec2<f32>(u.x * 0.5 + 0.5, 0.5 - u.y * 0.5 + o * 0.5)));
        let ed = length(vec2<f32>(sqrt(yb) - sqrt(ya), sqrt(yc) - sqrt(yd)));
        col *= 1.0 - 0.45 * smoothstep(0.17, 0.4, ed) * step(d, -0.03);
        // The fill sinks a little at the border.
        col *= 0.6 + 0.4 * smoothstep(0.0, -0.09, d);
    }
    // Merrowed border: a fat rope of thread wrapped round the edge.
    let r = d / bw;
    if r > -0.35 && r < 1.25 {
        let horiz = abs(u.x) > abs(u.y);
        let peri = select(local.x * sign(u.y), -local.y * sign(u.x), horiz);
        let wob = (noise1(peri * 90.0 + select(0.0, 7.0, horiz)) - 0.5) * 0.1;
        let t = clamp((r - 0.45 + wob) / 0.6, -1.0, 1.0);
        let ph = (peri + r * bw * S * 0.9) / 0.0066;
        let w = fract(ph) * 2.0 - 1.0;
        let outn = select(vec2<f32>(0.0, sign(u.y)), vec2<f32>(sign(u.x), 0.0), horiz);
        let tang = vec2<f32>(-outn.y, outn.x);
        let tdir = normalize(outn + tang * 0.6);
        let pal = stitch_thread_colors(accent, which, false, false);
        var bc = select(accent * 0.75, vec3<f32>(0.66, 0.44, 0.12), which == 1);
        if which == 0 {
            bc = vec3<f32>(0.7, 0.68, 0.63);
        }
        var bt = stitch_thread(bc * (0.86 + 0.25 * rand1(ph)), tdir, w, t * 0.9, lk, select(0.0, 1.0, which == 1), fract(ph * 0.31));
        bt *= (0.45 + 0.55 * sqrt(max(1.0 - t * t, 0.0))) * (0.45 + 0.55 * sqrt(max(1.0 - w * w, 0.0)));
        col = mix(col, bt, smoothstep(1.12, 0.96, r + wob) * smoothstep(-0.28, -0.12, r));
    }
    return col;
}

// A loose end of thread: a curve through three points.
fn stitch_loose(col: vec3<f32>, q: vec2<f32>, a: vec2<f32>, b: vec2<f32>, c: vec2<f32>, tone: vec3<f32>, li: stitch_Light, w: f32) -> vec3<f32> {
    let lo = min(a, min(b, c)) - 0.03;
    let hi = max(a, max(b, c)) + 0.03;
    if q.x < lo.x || q.y < lo.y || q.x > hi.x || q.y > hi.y {
        return col;
    }
    var best = 1.0;
    var side = 0.0;
    var bt = 0.0;
    var shade = 1.0;
    var prev = a;
    let off = normalize(li.key.xy) * 0.009;
    for (var i = 1; i <= 12; i++) {
        let t = f32(i) / 12.0;
        let p = mix(mix(a, b, t), mix(b, c, t), t);
        let e = p - prev;
        let h = sat(dot(q - prev, e) / max(dot(e, e), 1e-7));
        let dv = q - prev - e * h;
        let d = length(dv);
        if d < best {
            best = d;
            side = (dv.x * -e.y + dv.y * e.x) / max(length(e), 1e-5);
            bt = t;
        }
        let ds = q + off - prev;
        let hs = sat(dot(ds, e) / max(dot(e, e), 1e-7));
        shade = min(shade, length(ds - e * hs));
        prev = p;
    }
    var out_ = col * (1.0 - 0.6 * smoothstep(0.005, 0.0012, shade));
    let v = side / w;
    let tw = 0.7 + 0.3 * sin(bt * 420.0 * length(c - a) + v * 2.2);
    let lit = tone * (li.amb * 2.0 + li.keyc * (0.3 + 0.55 * sat(0.5 + 0.6 * v * dot(normalize(li.key.xy), vec2<f32>(0.7, 0.7)))) + li.rimc * 0.2) * tw * (1.0 - 0.45 * v * v);
    return mix(out_, lit, smoothstep(w, w - 0.0012, best));
}

// ------------------------------------------------------------------------------------------------ needle

// A machine needle coming down at `tip` (screen space), lifted by `lift`; its thread runs back off the frame.
fn stitch_needle(col: vec3<f32>, p: vec2<f32>, tip: vec2<f32>, lift: f32, tone: vec3<f32>, li: stitch_Light, scale: f32, sway: f32) -> vec3<f32> {
    let axis = normalize(vec2<f32>(0.42 + sway * 0.03, 1.0));
    let side = vec2<f32>(axis.y, -axis.x);
    let lu = normalize(li.key.xy);
    var out_ = col;
    // Shadow on the cloth: it meets the needle at the point.
    let sdir = normalize(-lu + vec2<f32>(0.25, 0.0));
    let sp = p - (tip + vec2<f32>(0.0, -lift * 0.15) - lu * lift * 0.7);
    let st = dot(sp, sdir);
    let sd = length(sp - sdir * clamp(st, 0.0, 0.42 * scale));
    let sw = 0.012 + max(st, 0.0) * 0.05 + lift * 0.1;
    out_ *= 1.0 - 0.6 * (1.0 - smoothstep(0.0, sw, sd)) * (1.0 - smoothstep(0.1, 0.45 * scale, st)) * smoothstep(-0.02, 0.0, st);
    // Where it bites, a little dimple.
    out_ *= 1.0 - 0.7 * smoothstep(0.016, 0.0, length((p - tip) * vec2<f32>(1.0, 1.6))) * step(lift, 0.01);
    let base = tip + vec2<f32>(0.0, lift);
    let rel = p - base;
    let h = dot(rel, axis) / scale;
    let x = dot(rel, side) / scale;
    // The thread: from off the top left, through the eye.
    let eye = base + axis * 0.066 * scale;
    let far = vec2<f32>(tip.x - 0.42, 0.66);
    let mid = vec2<f32>(mix(eye.x, far.x, 0.2) - 0.04, mix(eye.y, far.y, 0.62) + sway * 0.02);
    let thr = stitch_loose(out_, p, eye, mid, far, tone, li, 0.0042 * scale * 0.66);
    out_ = thr;
    if h > -0.002 && h < 1.3 && abs(x) < 0.06 {
        // Point, eye, blade, then the thick shank.
        var r = 0.0105 * smoothstep(-0.004, 0.07, h) + 0.0012;
        r = mix(r, 0.0098, smoothstep(0.1, 0.16, h));
        r = mix(r, 0.021, smoothstep(0.34, 0.37, h));
        r *= 1.0 + 0.35 * smoothstep(0.022, 0.0, abs(h - 0.066));
        let e = abs(x) - r;
        let soft = 0.0009 + 0.006 * smoothstep(0.25, 0.9, h);
        let m = smoothstep(soft, -soft, e * scale);
        if m > 0.001 {
            let c = clamp(x / r, -1.0, 1.0);
            let n = vec3<f32>(side * c, sqrt(max(1.0 - c * c, 0.0)));
            let rf = reflect(vec3<f32>(0.0, 0.0, -1.0), n);
            // Polished steel: a dark room with two long lamps and the cloth below.
            var env = vec3<f32>(0.035) + vec3<f32>(0.2, 0.21, 0.23) * sat(rf.y * 0.5 + 0.5);
            env += li.keyc * 1.9 * pow(max(dot(rf, normalize(li.key + vec3<f32>(0.0, 0.0, 0.6))), 0.0), 26.0);
            env += li.rimc * 0.55 * pow(max(dot(rf, normalize(li.rim + vec3<f32>(0.0, 0.0, 0.2))), 0.0), 8.0);
            env += vec3<f32>(0.9) * exp(-pow((c + 0.38) * 7.0, 2.0)) * (0.6 + 0.4 * noise1(h * 60.0));
            env *= 1.0 - 0.75 * pow(abs(c), 6.0);
            if h > 0.37 {
                env *= 0.8 + 0.2 * step(0.5, fract(h * 7.0));
            }
            // The eye, with the thread in it.
            let eh = (h - 0.066) / 0.03;
            let ex = x / 0.0042;
            let ed = length(vec2<f32>(ex, max(abs(eh) - 0.6, 0.0) * 2.6));
            let hole = smoothstep(1.0, 0.75, ed);
            env = mix(env, out_ * 0.3, hole);
            env = mix(env, tone * 0.8, hole * smoothstep(0.45, 0.2, abs(eh + 0.35)));
            // The long groove above the eye.
            env *= 1.0 - 0.45 * smoothstep(0.22, 0.05, abs(c - 0.05)) * step(0.11, h) * step(h, 0.33);
            out_ = mix(out_, env, m);
        }
    }
    return out_;
}

// A row of needle bars hanging from a steel beam, close to the lens and a little soft.
fn stitch_bar(col: vec3<f32>, p: vec2<f32>, frame_: i32, hookk: f32, li: stitch_Light) -> vec3<f32> {
    let lift = (1.0 - hookk) * 0.25;
    if p.y < 0.3 + lift * 0.6 {
        return col;
    }
    let A = aspect();
    let sp = A / 9.0;
    let i = floor(p.x / sp + 4.5);
    var out_ = col;
    let beam = 0.455 + lift;
    // Each needle bar slides up and down out of the beam.
    let x = p.x - (i - 4.0) * sp;
    let ph = (frame_ + i32(i + 9.0) * 3) % 4;
    let drop_ = select(select(0.012, 0.028, ph == 1), 0.0, ph == 3) + 0.006 * sin(i * 2.1);
    let y = p.y - (beam - 0.022 - drop_);
    let spool = vivid(wheel(i / 9.0 + 0.07), 1.7) * 0.85 + 0.03;
    // The beam's shadow on the work.
    out_ *= 1.0 - 0.55 * smoothstep(beam - 0.14, beam, p.y) * hookk;
    // Thread running down to the needle.
    let tx = x - 0.012 - 0.008 * sin(p.y * 30.0 + i);
    if y > -0.062 {
        out_ = mix(out_, spool * (0.4 + 0.5 * li.keyc.x * 0.6), smoothstep(0.0034, 0.0016, abs(tx)));
    }
    // Needle: a thin bright blade under its clamp.
    if y < -0.03 && y > -0.085 {
        let r = 0.0042 * smoothstep(-0.085, -0.055, y) + 0.0006;
        let c = x / r;
        let m = smoothstep(1.25, 0.75, abs(c));
        let steel = vec3<f32>(0.08) + vec3<f32>(1.5, 1.5, 1.55) * exp(-pow((c + 0.3) * 2.6, 2.0)) + li.rimc * 0.5 * smoothstep(0.2, 0.9, c);
        out_ = mix(out_, steel, m);
    }
    // Bar and clamp: turned steel, a screw on the side.
    if y >= -0.032 {
        let r = select(0.0125, 0.021, y < 0.0);
        let c = x / r;
        let m = smoothstep(1.06, 0.94, abs(c));
        var steel = vec3<f32>(0.025) + vec3<f32>(0.9, 0.92, 0.98) * exp(-pow((c + 0.42) * 3.4, 2.0)) + vec3<f32>(0.25) * exp(-pow((c - 0.5) * 2.0, 2.0)) + li.rimc * 0.6 * smoothstep(0.55, 1.0, c);
        steel *= 0.85 + 0.3 * noise1(y * 500.0 + i * 7.0) * step(y, 0.0);
        let screw = length(vec2<f32>(x - 0.004, y + 0.016));
        steel = mix(steel, vec3<f32>(0.5, 0.5, 0.52) * smoothstep(0.0004, 0.002, abs(y + 0.016 + (x - 0.004) * 0.6)), smoothstep(0.0065, 0.005, screw));
        out_ = mix(out_, steel, m);
    }
    // The beam: black enamel with a chrome lip.
    if p.y > beam - 0.004 {
        let v = p.y - beam;
        var enamel = vec3<f32>(0.006, 0.007, 0.009) + vec3<f32>(0.05) * exp(-pow((v - 0.035) * 60.0, 2.0));
        enamel += (vec3<f32>(0.7, 0.72, 0.78) * (0.35 + 0.65 * noise1(p.x * 2.3 + 4.0)) + li.rimc * 0.3) * exp(-pow((v - 0.005) * 260.0, 2.0));
        out_ = mix(out_, enamel, smoothstep(-0.004, 0.001, v));
    }
    return out_;
}

// A wooden embroidery hoop: `d` is the distance outward from its middle line.
fn stitch_hoop(col: vec3<f32>, q: vec2<f32>, c: vec2<f32>, R: f32, li: stitch_Light, amount: f32) -> vec3<f32> {
    let rel = q - c;
    let dist = length(rel);
    let d = dist - R;
    if d < -0.11 || amount < 0.01 {
        return col;
    }
    let out2 = rel / max(dist, 0.001);
    var k = col;
    // Outside the hoop the cloth hangs slack and out of the light.
    k *= 1.0 - 0.55 * smoothstep(0.02, 0.09, d) * amount;
    let lu = normalize(li.key.xy);
    let sh = length(rel + lu * 0.03) - R;
    k *= 1.0 - 0.75 * smoothstep(0.075, 0.02, abs(sh)) * amount;
    let w = 0.034;
    if abs(d) < w {
        let x = d / w;
        // Two rings of wood, the outer one standing proud.
        let ringx = select(fract((x + 1.0) / 0.9) * 2.0 - 1.0, (x + 1.0 - 0.9) / 1.1 * 2.0 - 1.0, x > -0.1);
        let n = normalize(vec3<f32>(out2 * ringx * 1.2, sqrt(max(1.0 - ringx * ringx * 0.8, 0.05))));
        let ang = atan2(rel.y, rel.x);
        let grain = noise2(vec2<f32>(ang * R * 9.0, d * 420.0 + noise1(ang * 23.0) * 4.0));
        let wood = mix(vec3<f32>(0.2, 0.09, 0.03), vec3<f32>(0.55, 0.33, 0.14), grain);
        var wc = wood * (li.amb * 1.5 + li.keyc * max(dot(n, li.key), 0.0) * 0.75 + li.rimc * max(dot(n, li.rim), 0.0) * 0.6);
        wc += li.keyc * 0.22 * pow(max(dot(n, normalize(li.key + vec3<f32>(0.0, 0.0, 1.0))), 0.0), 30.0);
        wc *= 0.25 + 0.75 * smoothstep(1.0, 0.55, abs(ringx));
        k = mix(k, wc, smoothstep(w, w - 0.0025, abs(d)) * amount);
    }
    // The tension screw: two brass lugs and a threaded bolt, at the lower left.
    let sd = vec2<f32>(-0.766, -0.643);
    let at = c + sd * (R + 0.05);
    let rl = q - at;
    let u = dot(rl, vec2<f32>(-sd.y, sd.x));
    let h = dot(rl, sd);
    if abs(u) < 0.085 && abs(h) < 0.035 {
        let bolt = smoothstep(0.009, 0.0075, abs(h)) * smoothstep(0.078, 0.074, abs(u));
        let lug = smoothstep(0.024, 0.02, abs(abs(u) - 0.022)) * smoothstep(0.03, 0.026, abs(h));
        let nut = smoothstep(0.011, 0.008, abs(abs(u) - 0.066)) * smoothstep(0.018, 0.015, abs(h));
        let bh = h / 0.009;
        let brass = vec3<f32>(0.6, 0.42, 0.14);
        var m = brass * (li.amb * 1.5 + li.keyc * (0.2 + 0.7 * exp(-pow((bh - 0.35) * 2.2, 2.0)))) * (0.75 + 0.25 * step(0.4, fract(u * 260.0)));
        k = mix(k, m, bolt * amount);
        let lh = h / 0.028;
        m = brass * (li.amb * 1.5 + li.keyc * (0.25 + 0.8 * exp(-pow((lh - 0.4) * 2.0, 2.0)))) * (1.0 - 0.6 * pow(abs(lh), 3.0));
        k = mix(k, m, max(lug, nut) * amount);
    }
    return k;
}

// ------------------------------------------------------------------------------------------------ main

@fragment
fn fs_stitch(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let A = aspect();
    let p = centred(v.uv);
    let t = stitch_clock();
    let cam = stitch_camera();
    let pose = rand23(vec2<i32>(i32(t * 12.0 + 0.5), 3));
    // Stop motion: nothing is quite where it was in the last pose.
    let q = stitch_to_cloth(p + (pose.xy - 0.5) * 0.0011, cam);
    let wuv = uncentred(q);
    let kind = i32(l.knobs.x + 0.5);
    let which = i32(l.knobs.y + 0.5);
    let style = i32(l.knobs.z + 0.5);
    let accent = stitch_accent();
    let second = stitch_second(accent);
    let hookk = sat(l.cut.w);

    var li: stitch_Light;
    let az = cam.az + 0.3 * sin(t * 0.55) + (pose.z - 0.5) * 0.02;
    li.key = normalize(vec3<f32>(cos(az), sin(az), 0.62 - 0.14 * hookk));
    let e = (q - cam.anchor - vec2<f32>(0.05, 0.08)) * vec2<f32>(0.66, 1.05);
    let spot = 0.16 + 1.12 * exp(-dot(e, e) * 1.55);
    let pulse = 1.0 + 0.16 * l.beat + 0.08 * l.bass;
    li.keyc = vec3<f32>(1.62, 1.55, 1.45) * spot * pulse;
    let ra = -0.25 + 0.2 * sin(t * 0.31);
    let rsign = select(1.0, -1.0, cos(az) > 0.0);
    li.rim = normalize(vec3<f32>(rsign * cos(ra), sin(ra), 0.3));
    li.rimc = mix(second, vec3<f32>(1.0), 0.1) * (0.75 + 1.1 * l.bass * (0.4 + 0.6 * hookk));
    li.amb = vec3<f32>(0.2, 0.21, 0.24) * (0.5 + 0.5 * spot);

    var s = stitch_cloth(q, kind, accent);
    // The cloth puckers where the stitching pulls it.
    let soft = stitch_soft(wuv);
    if soft.y > 0.004 {
        let o = 0.009;
        let gw = vec2<f32>(stitch_soft(wuv + vec2<f32>(o / A, 0.0)).y - stitch_soft(wuv - vec2<f32>(o / A, 0.0)).y,
                           stitch_soft(wuv - vec2<f32>(0.0, o)).y - stitch_soft(wuv + vec2<f32>(0.0, o)).y);
        let wr = noise2(q * 75.0) - 0.5;
        let band_ = smoothstep(0.0, 0.08, soft.y) * smoothstep(0.55, 0.2, soft.y);
        s.n = normalize(vec3<f32>(s.n.xy - gw * (0.9 + 9.0 * wr * band_), s.n.z));
    }
    var col = stitch_shade(s, li);

    // Seams of the jacket.
    var topstitch = vec3<f32>(0.55, 0.3, 0.07);
    if kind == 1 { topstitch = vec3<f32>(0.16); }
    if kind == 2 { topstitch = accent * 0.12; }
    if kind == 3 { topstitch = vec3<f32>(0.6, 0.57, 0.5); }
    if which == 2 { topstitch = accent * 0.4; }
    col = stitch_seam(col, q, cam.seam_a, li, topstitch, s);
    col = stitch_seam(col, q, cam.seam_b, li, topstitch, s);
    // Varsity jackets have a knitted band with stripes along the hem.
    if kind == 3 {
        let hem = -0.43 - q.y + 0.012 * sin(q.x * 3.0);
        if hem > 0.0 {
            let rib = fract(q.x / 0.022) * 2.0 - 1.0;
            let knit = 0.75 + 0.25 * step(0.4, fract(q.y / 0.008 + abs(fract(q.x / 0.022) - 0.5) * 1.6));
            var rc = vec3<f32>(0.012);
            if (hem > 0.022 && hem < 0.043) || (hem > 0.058 && hem < 0.079) {
                rc = vec3<f32>(0.55, 0.52, 0.46);
                if which == 1 { rc = vec3<f32>(0.55, 0.36, 0.09); }
            }
            let n = normalize(vec3<f32>(rib * 1.3, 0.0, 1.0));
            col = rc * knit * (li.amb * 2.0 + li.keyc * max(dot(n, li.key), 0.0)) * (0.3 + 0.7 * sqrt(max(1.0 - rib * rib, 0.0)));
            col *= smoothstep(0.0, 0.012, hem) * 0.6 + 0.4;
        }
    }
    // Stray fibres catching the light.
    let fg = q / 0.034;
    let fr = rand23(vec2<i32>(floor(fg)));
    if fr.x > 0.62 {
        let fp = fract(fg) - 0.5;
        let fa = fr.y * TAU;
        let fd = vec2<f32>(cos(fa), sin(fa));
        let along = clamp(dot(fp, fd), -0.3, 0.3);
        let bend = (fr.z - 0.5) * along * along * 2.2;
        let dist = length(fp - fd * along - vec2<f32>(-fd.y, fd.x) * bend) * 0.034;
        col += mix(vec3<f32>(0.5), accent, 0.35) * li.keyc * 0.05 * smoothstep(0.0011, 0.0002, dist) * fr.z;
    }

    let hem_s = cam.patch_s;
    col = stitch_patch(col, q, cam, li, accent, which);
    // Loose ends trailing from the patch.
    let pc = cam.patch_c;
    let trim = select(vec3<f32>(0.5, 0.48, 0.44), vec3<f32>(0.6, 0.4, 0.1), which == 1);
    let sway = sin(t * 2.0) * 0.006 * (0.4 + l.bass);
    col = stitch_loose(col, q, pc + vec2<f32>(-0.6, -1.08) * hem_s, pc + vec2<f32>(-1.1 + sway * 4.0, -1.55) * hem_s, pc + vec2<f32>(-1.55, -1.3 + sway * 6.0) * hem_s, accent * 0.6, li, 0.0034);
    col = stitch_loose(col, q, pc + vec2<f32>(0.7, 1.09) * hem_s, pc + vec2<f32>(0.55 - sway * 5.0, 1.6) * hem_s, pc + vec2<f32>(1.1, 1.75) * hem_s, trim, li, 0.0034);

    let br_ = smoothstep(0.3, 0.9, l.focus) * (1.0 - step(0.5, l.extra.z));
    if br_ > 0.01 {
        col = stitch_hoop(col, q, cam.patch_c, cam.patch_s * 1.66, li, br_);
    }
    let shot = i32(l.cut.x + 0.5) % 4;
    if br_ < 0.5 && hookk < 0.5 && l.extra.z < 0.5 {
        if shot == 1 {
            col = stitch_hoop(col, q, vec2<f32>(0.3, 0.56), 1.5, li, 1.0 - br_ * 2.0);
        } else if shot == 3 {
            col = stitch_hoop(col, q, vec2<f32>(0.3, -0.56), 1.5, li, 1.0 - br_ * 2.0);
        }
    }

    // The words.
    // Slow songs are set in a thin italic, which loops would swallow.
    let big = step(0.5, l.cut.w) * step(0.35, l.pace.x);
    let small = select(wuv.y > max(l.text_box.w - 0.008, 0.8), wuv.y < l.text_box.y - 0.005, l.extra.z > 0.5);
    if small {
        col = stitch_small(col, q, wuv, li, accent, which);
    } else if style == 2 {
        col = stitch_cross(col, q, wuv, li, accent, which);
    } else if style == 1 || big > 0.5 {
        col = stitch_chenille(col, q, wuv, li, accent, which);
    } else {
        col = stitch_satin(col, q, wuv, li, accent, which);
    }

    // The needle: on the newest stitches, or working round the patch border in a break.
    let head = textureSampleLevel(t_sim4, s_linear, vec2<f32>(0.125, 0.5), 0.0);
    let frame_ = i32(t * 12.0 + 0.5);
    let down = (frame_ & 1) == 0;
    let br = smoothstep(0.55, 0.95, l.focus) * (1.0 - step(0.5, l.extra.z));
    var tip = stitch_to_screen(centred(head.xy), cam);
    var away = (1.0 - head.z);
    var on = step(0.02, head.z);
    if br > 0.01 || l.extra.z > 0.5 {
        let speed = select(0.09, 0.14, l.extra.z > 0.5);
        let k = fract(t * speed + 0.12) * 4.0;
        let side = i32(k);
        let f = fract(k) * 2.0 - 1.0;
        var b = vec2<f32>(f, 1.04);
        if side == 1 { b = vec2<f32>(1.04, -f); }
        if side == 2 { b = vec2<f32>(-f, -1.04); }
        if side == 3 { b = vec2<f32>(-1.04, f); }
        let at = cam.patch_c + turn(b * cam.patch_s, cam.patch_r);
        tip = stitch_to_screen(at, cam);
        away = 0.0;
        on = 1.0;
    }
    let thread_tone = stitch_thread_colors(accent, which, false, false)[0];
    if on > 0.5 {
        let lift = select(0.042, 0.0, down) + away * away * 0.9;
        // While words are sewn the needle works from below the word, so it never lies across the letters.
        let from_below = select(-1.0, 1.0, br > 0.01 || l.extra.z > 0.5);
        let fl = vec2<f32>(1.0, from_below);
        var ln = li;
        ln.key = vec3<f32>(li.key.xy * fl, li.key.z);
        ln.rim = vec3<f32>(li.rim.xy * fl, li.rim.z);
        col = stitch_needle(col, p * fl, tip * fl, lift, thread_tone, ln, 1.5 + 0.25 * br, sin(t * 7.0));
    }
    // The hook: the head of the machine comes down over the frame, its needles hammering in turns.
    if hookk > 0.03 {
        col = stitch_bar(col, p, frame_, hookk, li);
    }

    // A dim band where the light does not reach keeps real blacks in the corners.
    let v2 = p * vec2<f32>(1.0 / A, 1.0);
    col *= 1.0 - 0.45 * smoothstep(0.34, 0.68, length(v2));
    return vec4<f32>(col, 1.0);
}
