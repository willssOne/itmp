// Burn: the cover on heavy old paper, eaten by fire. Everything is prefixed burn_.
// All of it lives in paper space q (the frame seen straight on); the camera only looks at it.
// Sims, each reading only itself and those before it: t_flow = the burning front (distance to it, > 0 not burnt yet;
// seconds since it burnt), its first two texels hold which sheet it is, how much is left and where it burns;
// t_dye = the brand (coverage, its age, glow left over), t_sim2 = flames (heat, thread, smoke), t_sim3 = firelight (heat spread wide),
// t_sim4 = the slopes of this sheet (xy) and the next (zw).
// Options: knobs.x fire (orange, blue, green, cover), .y paper (cover, black, letter), .z sparks (some, many, none).

fn burn_front(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t_flow, s_linear, uv, 0.0);
}

fn burn_brand(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t_dye, s_linear, uv, 0.0);
}

fn burn_heat(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t_sim2, s_linear, uv, 0.0);
}

fn burn_lit(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t_sim3, s_linear, uv, 0.0);
}

fn burn_state() -> vec4<f32> {
    return textureLoad(t_flow, vec2<i32>(0, 0), 0);
}

fn burn_accent() -> vec3<f32> {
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
    return best;
}

// The colour of something glowing, `h` from 0 (just red) to 1 (white-hot); brightness grows with it.
fn burn_glow(h: f32) -> vec3<f32> {
    let which = i32(b_layer[0].knobs.x + 0.5);
    let x = sat(h);
    var deep = vec3<f32>(1.0, 0.07, 0.004);
    var mid = vec3<f32>(1.0, 0.21, 0.014);
    var hot = vec3<f32>(1.0, 0.5, 0.11);
    if which == 1 {
        deep = vec3<f32>(0.02, 0.07, 1.0); mid = vec3<f32>(0.05, 0.32, 1.0); hot = vec3<f32>(0.42, 0.78, 1.0);
    } else if which == 2 {
        deep = vec3<f32>(0.0, 0.4, 0.09); mid = vec3<f32>(0.06, 0.9, 0.2); hot = vec3<f32>(0.6, 1.0, 0.5);
    } else if which == 3 {
        let a = burn_accent();
        deep = vivid(a, 1.4) * vec3<f32>(0.75); mid = a; hot = mix(a, vec3<f32>(1.0), 0.28);
    }
    var c = mix(deep, mid, smoothstep(0.1, 0.5, x));
    c = mix(c, hot, smoothstep(0.4, 0.8, x));
    c = mix(c, vec3<f32>(1.0, 0.96, 0.88), smoothstep(0.75, 1.0, x));
    return c * (0.25 + 3.6 * x * x);
}

struct burn_Cam {
    at: vec2<f32>,
    zoom: f32,
    rot: f32,
    tilt: vec2<f32>,
}

fn burn_camera() -> burn_Cam {
    let l = b_layer[0];
    let shot = i32(l.cut.x + 0.5) % 4;
    let t = min(l.cut.y, 14.0);
    let st = burn_state();
    var c: burn_Cam;
    c.at = vec2<f32>(0.0, 0.0);
    c.zoom = 1.03 + 0.004 * t;
    c.rot = 0.0;
    c.tilt = vec2<f32>(0.0, 0.05);
    if shot == 1 {
        c.zoom = 1.12 - 0.004 * t; c.rot = 0.045; c.tilt = vec2<f32>(0.16, 0.05);
    } else if shot == 2 {
        c.zoom = 1.09 + 0.003 * t; c.rot = -0.035; c.tilt = vec2<f32>(-0.13, 0.12);
    } else if shot == 3 {
        c.zoom = 1.1; c.rot = 0.02; c.tilt = vec2<f32>(0.0, -0.16);
    }
    // Huge letters need the frame: the hook is seen nearly straight on.
    let big = sat(l.cut.w);
    c.zoom = mix(c.zoom, 1.045, big);
    c.tilt *= 1.0 - 0.6 * big;
    c.rot *= 1.0 - 0.3 * big;
    // Without words the camera goes in close, to where it burns.
    let near = smoothstep(0.35, 1.0, l.focus) * (1.0 - l.extra.z) * (1.0 - l.extra.y);
    c.zoom += near * 0.42;
    c.at += near * clamp((st.zw - 0.5) * vec2<f32>(aspect(), -1.0) + vec2<f32>(0.0, 0.05), vec2<f32>(-0.2, -0.14), vec2<f32>(0.2, 0.14));
    return c;
}

fn burn_to_paper(p: vec2<f32>, c: burn_Cam) -> vec2<f32> {
    let w = 1.0 + dot(p, c.tilt);
    return turn(p / (c.zoom * w), c.rot) + c.at;
}

// ------------------------------------------------------------------------------------------------ sims

// Heat, spread very wide: the light the fire throws on the paper, and what draws the flames together.
@fragment
fn fs_burn_light(v: Full) -> @location(0) vec4<f32> {
    let e = vec2<f32>(3.0) / b_layer[0].res;
    let d = burn_heat(v.uv);
    let k = burn_brand(v.uv);
    let near = d.r * d.r * 1.6 + 0.5 * k.b;
    var s = burn_lit(v.uv + vec2<f32>(e.x, 0.0)).rg + burn_lit(v.uv - vec2<f32>(e.x, 0.0)).rg
          + burn_lit(v.uv + vec2<f32>(0.0, e.y)).rg + burn_lit(v.uv - vec2<f32>(0.0, e.y)).rg;
    s *= 0.25;
    return vec4<f32>(mix(s.x, near, 0.05), mix(s.y, d.r, 0.22), 0.0, 1.0);
}

fn burn_curl(q: vec2<f32>, t: f32) -> vec2<f32> {
    let e = 0.02;
    let at = vec3<f32>(q.x, q.y - t * 0.55, t * 0.7);
    let n0 = noise3(at * vec3<f32>(4.5, 3.2, 1.0));
    let nx = noise3((at + vec3<f32>(e, 0.0, 0.0)) * vec3<f32>(4.5, 3.2, 1.0));
    let ny = noise3((at + vec3<f32>(0.0, e, 0.0)) * vec3<f32>(4.5, 3.2, 1.0));
    let b = vec3<f32>(q.x + 7.0, q.y - t * 0.8, t * 1.1 + 5.0);
    let m0 = noise3(b * vec3<f32>(13.0, 8.0, 1.0));
    let mx = noise3((b + vec3<f32>(e * 0.4, 0.0, 0.0)) * vec3<f32>(13.0, 8.0, 1.0));
    let my = noise3((b + vec3<f32>(0.0, e * 0.4, 0.0)) * vec3<f32>(13.0, 8.0, 1.0));
    return vec2<f32>(ny - n0, n0 - nx) / e * 0.13 + vec2<f32>(my - m0, m0 - mx) / (e * 0.4) * 0.022;
}

@fragment
fn fs_burn_flame(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let A = aspect();
    let q = centred(v.uv);
    let t = l.time;
    let dt = min(l.extra.w, 0.05);
    let big = sat(l.cut.w);
    // Air: up, swirling, drawn in towards what is hot.
    var pull = 0.0;
    for (var i = 1; i < 5; i++) {
        let o = vec2<f32>(0.014 * f32(i) / A, 0.0);
        pull += burn_heat(v.uv + o).r - burn_heat(v.uv - o).r;
    }
    var vel = vec2<f32>(clamp(pull * 0.28, -0.3, 0.3), 0.5 + 0.35 * big) + burn_curl(q, t) * (0.9 + 0.5 * big);
    let origin = uncentred(q - vel * dt);
    // Looks half a step apart along the draught: evens out the rungs that whole steps would leave.
    let half_ = uncentred(q - vel * dt * 0.5) - v.uv;
    let old = burn_heat(origin) * 0.24 + (burn_heat(origin + half_) + burn_heat(origin - half_)) * 0.2
        + (burn_heat(origin + half_ * 2.0) + burn_heat(origin - half_ * 2.0)) * 0.12 + (burn_heat(origin + half_ * 3.5) + burn_heat(origin - half_ * 3.5)) * 0.06;
    let ragged = noise2(vec2<f32>(q.x * 9.0, q.y * 5.0 - t * 3.0));
    var h = max(old.r - dt * (0.75 + 0.9 * ragged), 0.0);
    var thread = old.g;
    var smoke = old.b * exp(-dt * 0.5);
    // Fuel: the burning edge, in patches that wander along it.
    // (Looked up along the way the air came, so that a frame's step leaves no gaps.)
    var edge = 0.0;
    var puff = 0.0;
    for (var i = 0; i < 5; i++) {
        let at = uncentred(q - vel * dt * f32(i) * 0.25);
        edge = max(edge, smoothstep(0.016, 0.003, abs(burn_front(at).r + 0.003)));
        let b = burn_brand(at);
        puff = max(puff, b.b * smoothstep(0.3, 0.0, b.r) * smoothstep(0.35, 0.8, b.b));
    }
    let patch_ = noise3(vec3<f32>(q * 5.0, t * 0.35));
    let alive = smoothstep(0.42, 0.72, patch_ + 0.14 * big);
    let kick = 1.0 + 0.45 * l.beat + 0.3 * l.bass;
    let flick = 0.7 + 0.6 * noise3(vec3<f32>(q.x * 24.0, q.y * 6.0, t * 2.5));
    var src = edge * alive * (0.27 + 0.1 * l.pace.x + 0.42 * big) * kick * flick;
    // The brand: a puff when the iron touches, and the old words go up in flames.
    let k = burn_brand(v.uv);
    let gone = puff;
    src = max(src, gone * (0.32 - 0.1 * big) * flick);
    src = max(src, smoothstep(0.4, 0.8, k.r) * smoothstep(0.22, 0.05, k.g) * 0.26 * flick);
    // The hook: the whole foot of the sheet is on fire.
    let foot = smoothstep(-0.44, -0.5, q.y) * smoothstep(0.15, 0.8, big);
    src = max(src, foot * (0.5 + 0.55 * noise2(vec2<f32>(q.x * 3.2 + 3.0, t * 0.9))) * (0.72 + 0.4 * l.beat) * flick);
    if src > h {
        h = src;
        thread = mix(thread, noise3(vec3<f32>(q.x * 26.0, q.y * 7.0, t * 1.2)), 0.85);
    }
    smoke = max(smoke, edge * 0.5 * patch_ + gone * 0.7);
    if l.extra.x < 2.0 {
        return vec4<f32>(0.0, 0.5, 0.0, 1.0);
    }
    return vec4<f32>(min(h, 1.4), thread, smoke, 1.0);
}

// How far it is to the nearest place a sheet catches fire.
fn burn_seed(q: vec2<f32>, sheet: f32) -> f32 {
    let A = aspect();
    let r = rand23(vec2<i32>(i32(sheet), 51));
    let side = select(-1.0, 1.0, r.x > 0.5);
    let a = vec2<f32>(side * A * 0.5, -0.42 + 0.2 * r.y);
    let b = vec2<f32>(-side * A * (0.2 + 0.25 * r.z), 0.56);
    let c = vec2<f32>(-side * A * 0.46, -0.5);
    let wob = (fbm(q * 4.0 + sheet * 7.3, 3) - 0.5) * 0.22;
    return min(length(q - a) + 0.02, min(length(q - b) + 0.06, length(q - c) + 0.17)) + wob;
}

// The first two texels: (sheet, share left, where it burns) and (1 for the one frame in which a new sheet begins).
fn burn_count(old: vec4<f32>, was: vec4<f32>, second: bool) -> vec4<f32> {
    let l = b_layer[0];
    var left = 0.0;
    var at = vec2<f32>(0.0);
    var n = 0.0;
    for (var y = 0; y < 14; y++) {
        for (var x = 0; x < 24; x++) {
            let uv = (vec2<f32>(f32(x), f32(y)) + 0.5) / vec2<f32>(24.0, 14.0);
            let d = burn_front(uv).r;
            left += step(0.0, d) / 336.0;
            let w = exp(-d * d * 900.0);
            at += uv * w;
            n += w;
        }
    }
    let flip = select(0.0, 1.0, left < 0.07 && was.r < 0.5 && l.extra.x > 8.0);
    if second {
        return vec4<f32>(flip, left, 0.0, 1.0);
    }
    if l.extra.x < 2.0 {
        return vec4<f32>(0.0, 1.0, 0.5, 0.5);
    }
    let to = select(old.zw, at / max(n, 0.001), n > 0.05);
    return vec4<f32>(old.r + flip, left, mix(old.zw, to, 1.0 - exp(-l.extra.w * 0.5)));
}

@fragment
fn fs_burn_front(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let q = centred(v.uv);
    let dt = min(l.extra.w, 0.05);
    let st = burn_state();
    let was = textureLoad(t_flow, vec2<i32>(1, 0), 0);
    if v.position.x < 2.0 && v.position.y < 1.0 {
        return burn_count(st, was, v.position.x > 1.0);
    }
    let old = burn_front(v.uv);
    if l.extra.x < 2.0 {
        return vec4<f32>(burn_seed(q, 0.0) - 0.2, select(60.0, 0.0, burn_seed(q, 0.0) < 0.2), 0.0, 1.0);
    }
    if was.r > 0.5 {
        // Burnt down: the sheet below is the one that burns now.
        return vec4<f32>(burn_seed(q, st.r) + 0.03, old.g, 0.0, 1.0);
    }
    let e = 1.0 / l.res;
    let r = burn_front(v.uv + vec2<f32>(e.x, 0.0)).r;
    let le = burn_front(v.uv - vec2<f32>(e.x, 0.0)).r;
    let u = burn_front(v.uv - vec2<f32>(0.0, e.y)).r;
    let d = burn_front(v.uv + vec2<f32>(0.0, e.y)).r;
    let c = old.r;
    // The front moves one way only: into the paper.
    let gx = vec2<f32>(max(c - le, 0.0), max(c - r, 0.0)) * l.res.y;
    let gy = vec2<f32>(max(c - d, 0.0), max(c - u, 0.0)) * l.res.y;
    let g = length(vec2<f32>(max(gx.x, gx.y), max(gy.x, gy.y)));
    let grain = noise2(q * 11.0 + st.r * 3.0) * 0.6 + noise2(q * 31.0) * 0.4;
    let lick = noise3(vec3<f32>(q * 5.0, l.time * 0.35));
    let climb = 1.0 + 0.6 * sat(gy.x / max(g, 0.01));
    var speed = (0.007 + 0.018 * l.pace.x + 0.035 * sat(l.cut.w)) * (0.25 + 1.5 * grain) * (0.45 + 1.1 * lick) * climb;
    speed *= 1.0 + 0.8 * l.beat;
    // Far ahead of the fire the distance just shrinks evenly; the raggedness belongs to the edge.
    speed = mix((0.007 + 0.018 * l.pace.x + 0.035 * sat(l.cut.w)) * 0.95, speed, smoothstep(0.16, 0.03, c));
    let now = c - speed * dt * clamp(g, 0.0, 1.6) + 0.12 * (0.25 * (r + le + u + d) - c);
    var age = old.g + dt;
    if now < 0.0 && c >= 0.0 {
        age = 0.0;
    }
    return vec4<f32>(now, min(age, 60.0), 0.0, 1.0);
}

@fragment
fn fs_burn_brand(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let dt = min(l.extra.w, 0.1);
    let w = words_at(v.uv);
    let old = burn_brand(v.uv);
    let chroma = max(max(w.r, w.g), w.b) - min(min(w.r, w.g), w.b);
    var age = 0.0;
    if w.a > 0.03 {
        age = min(old.g + dt, 30.0);
    }
    let left = old.b - dt * (0.5 + 0.8 * noise2(centred(v.uv) * 40.0)) * (1.0 + 1.2 * l.cut.w);
    return vec4<f32>(w.a, age, max(w.a, max(left, 0.0)), select(old.a * step(0.03, w.a), chroma, w.a > 0.5));
}

// ------------------------------------------------------------------------------------------------ paper

// The printed sheet: its colour, before light.
fn burn_print(q: vec2<f32>, sheet: f32) -> vec3<f32> {
    let l = b_layer[0];
    let kind = i32(l.knobs.y + 0.5);
    let A = aspect();
    let r = rand23(vec2<i32>(i32(sheet), 77));
    let n = (i32(sheet) + 1) % 3;
    let mott = fbm(q * 5.0 + sheet * 3.1, 3);
    let fib = noise2(vec2<f32>(q.x * 260.0 + q.y * 70.0, q.y * 420.0)) * 0.5 + noise2(q * 520.0) * 0.5;
    var paper = vec3<f32>(0.62, 0.5, 0.34) * (0.72 + 0.4 * mott) * (0.86 + 0.24 * fib);
    let foxing = smoothstep(0.62, 0.72, fbm(turn(q, 0.6) * 24.0 + sheet * 9.0, 3)) * 0.6;
    paper = mix(paper, vec3<f32>(0.3, 0.16, 0.06), foxing * 0.5);
    if kind == 2 {
        // A letter: ruled lines of old ink too faint to read.
        // (loops of a slanted hand: a pen that swings up and down while it runs on, one loop per letter.)
        let line_ = floor(q.y * 17.0 + 0.3);
        let row = fract(q.y * 17.0 + 0.3);
        let x = q.x - row * 0.022 + 0.004 * noise1(line_ * 9.0 + q.x * 20.0);
        let word = noise1(x * 11.0 + line_ * 37.0);
        let swing = x * 330.0 + 5.0 * noise1(x * 60.0 + line_ * 11.0);
        let tall = 0.07 + 0.3 * pow(noise1(floor(swing / TAU) * 3.7 + line_ * 5.0), 3.0);
        let up_ = 0.3 + tall * (0.5 - 0.5 * cos(swing));
        let back_ = 0.3 + tall * (0.5 - 0.5 * cos(swing + 1.1));
        let slope_ = 1.0 + tall * 9.0 * abs(sin(swing));
        let slope2 = 1.0 + tall * 9.0 * abs(sin(swing + 1.1));
        let stroke = max(smoothstep(0.05, 0.02, abs(row - up_) / slope_), 0.6 * smoothstep(0.045, 0.02, abs(row - back_) / slope2));
        let gaps = smoothstep(0.3, 0.34, word);
        let within = step(abs(q.x + 0.05), A * 0.5 - 0.2 - 0.16 * rand1(line_ + 40.0));
        paper = mix(paper * 1.1, vec3<f32>(0.05, 0.03, 0.035), stroke * gaps * within * 0.5);
        // The cover is stuck on it as a photograph.
        let s = 0.5;
        let c = vec2<f32>(A * 0.5 - 0.4, 0.05);
        let o = turn(q - c, -0.07) / s;
        if max(abs(o.x), abs(o.y)) < 0.53 {
            paper = select(vec3<f32>(0.6, 0.57, 0.5), image_at(vec2<f32>(o.x, -o.y) + 0.5) * 0.9 + 0.012, max(abs(o.x), abs(o.y)) < 0.5);
        }
        return paper;
    }
    var pic: vec3<f32>;
    var ink = 1.0;
    if n == 1 {
        // The whole cover, with the paper's own margin round it.
        let o = (q - vec2<f32>(0.0, 0.0)) / 0.86;
        pic = image_at(vec2<f32>(o.x, -o.y) + 0.5);
        let b = max(abs(o.x), abs(o.y));
        ink = smoothstep(0.502, 0.498, b + (fib - 0.5) * 0.003);
    } else {
        let s = select(A * 1.3, A * 1.0, n == 0);
        let off = select(vec2<f32>((r.y - 0.5) * 0.2, (r.z - 0.5) * 0.4), vec2<f32>(0.0, 0.04), n == 0);
        pic = image_at(vec2<f32>(q.x, -q.y) / s + 0.5 + off);
    }
    if kind == 1 {
        // Black paper, printed in one pale ink.
        let y = pow(luma(pic), 0.8);
        let black = vec3<f32>(0.016, 0.015, 0.015) * (0.6 + 0.8 * mott) * (0.7 + 0.6 * fib);
        return mix(black, vec3<f32>(0.42, 0.38, 0.33) * (0.7 + 0.4 * fib), y * ink * 0.85);
    }
    // Ink soaks into the paper: blacks are never quite black, whites are the paper.
    let pr = (pic * 0.88 + 0.016) * mix(vec3<f32>(1.0), paper * 1.75, 0.5) * (0.9 + 0.2 * fib);
    return mix(paper, pr, ink);
}

// Slopes of the sheet: long creases, folds, tooth.
fn burn_relief(q: vec2<f32>, sheet: f32) -> vec2<f32> {
    let s = q + sheet * 5.7;
    let e = 0.012;
    let a = fbm(s * 3.0, 3);
    let b = vec2<f32>(fbm((s + vec2<f32>(e, 0.0)) * 3.0, 3), fbm((s + vec2<f32>(0.0, e)) * 3.0, 3));
    var n = (b - a) / e * 0.10;
    // Two old folds.
    let f1 = q.x - 0.31 * sin(sheet * 2.1) - q.y * 0.03;
    let f2 = q.y - 0.12 * cos(sheet * 1.7) + q.x * 0.02;
    n.x += -sign(f1) * exp(-abs(f1) * 60.0) * 0.35;
    n.y += -sign(f2) * exp(-abs(f2) * 60.0) * 0.35;
    // Crumpled once and smoothed out again: flat facets that meet in sharp creases.
    let m = turn(s, 0.7) * 3.1 + vec2<f32>(noise2(s * 9.0), noise2(s * 9.0 + 40.0)) * 0.18;
    let c = floor(m);
    var d1 = 9.0;
    var d2 = 9.0;
    var r1 = vec3<f32>(0.5);
    var r2 = vec3<f32>(0.5);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let o = c + vec2<f32>(f32(x), f32(y));
            let r = rand23(vec2<i32>(o));
            let g = length(o + r.xy - m);
            if g < d1 {
                d2 = d1; r2 = r1; d1 = g; r1 = r;
            } else if g < d2 {
                d2 = g; r2 = r;
            }
        }
    }
    let k = 0.5 + 0.5 * smoothstep(0.0, 0.09, d2 - d1);
    let tip = mix(r2.zx, r1.zx, k) - 0.5;
    n += tip * 0.34;
    return n;
}

@fragment
fn fs_burn_relief(v: Full) -> @location(0) vec4<f32> {
    let q = centred(v.uv);
    let sheet = burn_state().r;
    return vec4<f32>(burn_relief(q, sheet), burn_relief(q, sheet + 1.0));
}

fn burn_sheet(q: vec2<f32>, sheet: f32, slope: vec2<f32>, fire: vec3<f32>, fdir: vec2<f32>, key: vec3<f32>, power: f32) -> vec3<f32> {
    let tooth = (noise2(q * 330.0) - 0.5) * 0.2;
    let n = normalize(vec3<f32>(-slope + vec2<f32>(tooth, -tooth), 1.0));
    let d = max(dot(n, key), 0.0);
    let f = max(dot(n, normalize(vec3<f32>(fdir, 0.55))), 0.0);
    let alb = burn_print(q, sheet);
    return alb * (vec3<f32>(1.0, 0.93, 0.84) * d * power + fire * f);
}

// ------------------------------------------------------------------------------------------------ air

// Sparks: short curved streaks torn up by the draught.
fn burn_sparks(p: vec2<f32>, t: f32, scale: f32, speed: f32, amount: f32, salt: f32) -> f32 {
    let sway = 0.05 * sin(p.y * 5.0 - t * 1.3 + salt) + 0.02 * sin(p.y * 13.0 - t * 2.9 + salt * 2.0);
    let q = vec2<f32>(p.x + sway, p.y - t * speed) * scale;
    let g = vec2<f32>(q.x * 1.6, q.y * 0.6);
    let i = floor(g);
    let r = rand23(vec2<i32>(i) + vec2<i32>(i32(salt) * 31, 0));
    if r.x > amount {
        return 0.0;
    }
    let f = (fract(g) - 0.5) / vec2<f32>(1.6, 0.6);
    let c = vec2<f32>(r.y - 0.5, r.z - 0.5) * vec2<f32>(0.4, 0.9) + vec2<f32>(0.08 * sin(t * (3.0 + 4.0 * r.y) + r.z * 30.0), 0.0);
    let lean = 0.35 * cos(p.y * 5.0 - t * 1.3 + salt) + (r.y - 0.5) * 0.7;
    var o = f - c;
    o.x -= o.y * lean + o.y * o.y * (r.z - 0.5) * 3.0;
    let len = 0.05 + 0.13 * r.y;
    let w = 0.011 + 0.012 * r.z;
    let life = 0.45 + 0.55 * sin(t * (5.0 + 9.0 * r.z) + r.x * 90.0);
    let d = length(vec2<f32>(o.x, max(abs(o.y) - len, 0.0)));
    return smoothstep(w, w * 0.25, d) * life * (0.35 + 0.65 * smoothstep(-len, len, o.y));
}

@fragment
fn fs_burn(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let A = aspect();
    let p = centred(v.uv);
    let cam = burn_camera();
    let q = burn_to_paper(p, cam);
    let uv = uncentred(q);
    let t = l.time;
    let big = sat(l.cut.w);
    let st = burn_state();

    // Light: a cool lamp from the top left, dim, and the fire itself.
    let key = normalize(vec3<f32>(-0.45, 0.6, 0.75));
    let lo = burn_lit(uv);
    let le = 0.03;
    let fdir = vec2<f32>(burn_lit(uv + vec2<f32>(le / A, 0.0)).r - burn_lit(uv - vec2<f32>(le / A, 0.0)).r,
                         burn_lit(uv - vec2<f32>(0.0, le)).r - burn_lit(uv + vec2<f32>(0.0, le)).r) / (0.03 + lo.r) * 1.6;
    let breath = 0.85 + 0.3 * noise1(t * 6.0) + 0.25 * l.beat;
    let warm = burn_glow(0.5);
    let fire = warm / max(max(warm.r, warm.g), warm.b) * lo.r * 8.0 / (1.0 + 3.5 * lo.r) * breath;
    let e0 = (q - vec2<f32>(-0.12, 0.08)) * vec2<f32>(0.75, 1.1);
    let lampy = (0.14 + 0.95 * exp(-dot(e0, e0) * 2.2)) * (1.0 - 0.45 * big);

    // The front, crumbled: distance in frame heights, > 0 is paper.
    let fr = burn_front(uv);
    let e = 0.004;
    let gr = vec2<f32>(burn_front(uv + vec2<f32>(e / A, 0.0)).r - burn_front(uv - vec2<f32>(e / A, 0.0)).r,
                       burn_front(uv - vec2<f32>(0.0, e)).r - burn_front(uv + vec2<f32>(0.0, e)).r) / (2.0 * e);
    let gl = length(gr);
    let away = gr / max(gl, 0.05);
    let crumb = fbm(q * 55.0, 3) - 0.5;
    let rag = fbm(q * 14.0 + 9.0, 2) - 0.5;
    let d = fr.r / clamp(gl, 0.45, 3.0) + crumb * 0.011 + rag * 0.012;

    let relief = textureSampleLevel(t_sim4, s_linear, uv, 0.0);
    let halo = halo_at(uv);
    let hb = max(max(halo.r, halo.g), halo.b);
    let scorch = smoothstep(0.02, 0.13, hb + rag * 0.05 + crumb * 0.03);
    let singe = smoothstep(0.008, 0.07, hb + rag * 0.02);
    let bare = scorch < 0.995;
    var col = vec3<f32>(0.0);
    if d > -0.002 {
        // Paper, scorched towards the front, then black and curling up.
        let shown = smoothstep(2.0, 11.0, fr.g);
        if bare {
            col = burn_sheet(q, st.r, relief.xy, fire, fdir, key, lampy) * shown;
        }
        let stain = d + rag * 0.05;
        let tan_ = smoothstep(0.13, 0.03, stain);
        col *= mix(vec3<f32>(1.0), vec3<f32>(0.62, 0.36, 0.17), tan_);
        let black = smoothstep(0.05, 0.02, stain);
        // Charred paper: cracked, scaly, silvery where it catches light.
        let curl = smoothstep(0.034, 0.0, d);
        let scale_ = noise2(q * 90.0 + rag * 8.0);
        let cn = normalize(vec3<f32>(away * curl * 1.8 + vec2<f32>(scale_ - 0.5, noise2(q * 90.0 + 31.0) - 0.5) * 1.1, 0.8));
        let sheen = pow(max(dot(cn, normalize(key + vec3<f32>(0.0, 0.0, 1.0))), 0.0), 14.0);
        let warmth = max(dot(cn, normalize(vec3<f32>(-away, 0.35))), 0.0);
        let charred = vec3<f32>(0.008, 0.0075, 0.008) * (0.4 + scale_) + vec3<f32>(0.06, 0.066, 0.075) * sheen * lampy + fire * 0.02 * warmth;
        col = mix(col, charred, black);
        // Glowing crumbs left in the char.
        let cg = q * 190.0;
        let cr = rand23(vec2<i32>(floor(cg)));
        let dot_ = smoothstep(0.5, 0.15, length(fract(cg) - 0.5 - (cr.yz - 0.5) * 0.4));
        let pulse = 0.4 + 0.6 * noise1(t * (1.5 + 3.0 * cr.y) + cr.z * 50.0);
        col += burn_glow(0.42 + 0.3 * cr.z) * dot_ * step(0.86, cr.x + 0.1 * curl) * smoothstep(0.024, 0.004, d) * pulse * 0.8;
        // The ember line itself: thin, broken, brighter where the draught finds it.
        let hot = smoothstep(0.28, 0.72, noise3(vec3<f32>(q * 17.0, t * 0.8)) + 0.18 * l.beat);
        let line_ = smoothstep(0.0055, 0.0008, abs(d - 0.0012));
        let wide = exp(-max(d, 0.0) * 210.0);
        col += burn_glow(0.45 + 0.42 * hot) * line_ * (0.3 + 1.0 * hot) + burn_glow(0.2) * wide * 0.5 * (0.3 + hot);
    } else {
        // Through the hole: dark, then the next sheet, in the shadow of the burnt edge.
        let shown = smoothstep(2.0, 11.0, fr.g);
        if shown > 0.001 && bare {
            let shade = 1.0 - 0.75 * exp(d * 16.0);
            col = burn_sheet(q, st.r + 1.0, relief.zw, fire, fdir, key, lampy) * shown * shade;
        }
        col += burn_glow(0.2) * exp(d * 130.0) * 0.25;
    }

    // Scorched ground under the words: the iron chars the paper round each letter.
    col *= mix(vec3<f32>(1.0), vec3<f32>(0.5, 0.29, 0.14), singe);
    let ash = vec3<f32>(0.009, 0.008, 0.008) * (0.4 + 1.2 * noise2(q * 90.0)) + fire * 0.006;
    col = mix(col, ash, scorch * 0.96);

    col += burn_glow(0.36) * smoothstep(0.05, 0.75, hb) * (0.3 - 0.17 * big) * (0.8 + 0.4 * noise1(t * 5.0));
    // Flames: smooth sheets, thin in the middle and bright along their folds.
    let fx = 0.0035;
    let h0 = burn_heat(uv);
    let hx = burn_heat(uv + vec2<f32>(fx / A, 0.0)).rg - burn_heat(uv - vec2<f32>(fx / A, 0.0)).rg;
    let hy = burn_heat(uv + vec2<f32>(0.0, fx)).rg - burn_heat(uv - vec2<f32>(0.0, fx)).rg;
    let slope = length(vec2<f32>(hx.x, hy.x)) / (2.0 * fx);
    let body = smoothstep(0.015, 0.16, h0.r);
    let fold = 1.0 - exp(-slope * 0.32);
    let threads = 1.0 - exp(-length(vec2<f32>(hx.y, hy.y)) / (2.0 * fx) * 0.1);
    let sheet = body * (0.16 + 0.75 * fold + 0.22 * threads);
    // They pass behind the letters: thinner over the words.
    let clear_ = 1.0 - 0.86 * smoothstep(0.03, 0.22, hb);
    col *= 1.0 - 0.45 * sat(sheet) * clear_;
    col += burn_glow(0.24 + 0.3 * sat(h0.r) + 0.17 * fold) * sheet * (1.35 - 0.35 * big) * clear_;
    // Smoke in the light.
    let sm = h0.b * (0.35 + 0.9 * fbm(q * 5.0 - vec2<f32>(0.0, t * 0.35), 3));
    col += (vec3<f32>(0.03, 0.033, 0.04) * lampy + fire * 0.012) * sm * clear_;

    // The words, branded.
    let w = words_at(uv);
    let k = burn_brand(uv);
    let accent = k.a > 0.12;
    // What is left of the old ones: embers breaking up.
    let gone = k.b * (1.0 - smoothstep(0.02, 0.2, w.a));
    if gone > 0.01 {
        let bits = smoothstep(0.7, 0.3, fbm(turn(q, 0.5) * 60.0, 4) + (0.75 - k.b) * 0.9);
        col = mix(col, burn_glow(0.12 + 0.36 * k.b) * 0.8, sat(gone * 1.5) * bits * (1.0 - scorch * 0.7));
    }
    if w.a > 0.004 {
        let cool = smoothstep(0.1, 1.6, k.g);
        let grain = noise2(q * 75.0) * 0.6 + noise2(q * 170.0) * 0.4;
        let vein = smoothstep(0.12, 0.0, abs(fbm(turn(q, 0.8) * 30.0 + 5.0, 2) - 0.5));
        var hot = mix(1.0, 0.84, cool) - 0.07 * cool * grain - 0.09 * cool * vein;
        if accent {
            hot -= 0.17 * cool;
        }
        hot += 0.05 * l.beat;
        let young = 1.0 + 6.0 * smoothstep(0.2, 0.04, k.g);
        let a = smoothstep(0.3, 0.62, sat(w.a * young) + (grain - 0.5) * 0.1);
        let rim = smoothstep(0.95, 0.5, words_lod(uv, 1.2).a);
        col = mix(col, burn_glow(hot - 0.1 * rim * cool) * 1.05, a);
    }

    // Sparks and ash in the air, in front of everything but never thick over the words.
    let many = i32(l.knobs.z + 0.5);
    if many < 2 {
        let amt = select(0.1, 0.42, many == 1) * (0.55 + 0.35 * l.pace.x + 0.9 * big + 0.4 * l.bass);
        let from_fire = 0.25 + 0.75 * smoothstep(0.0, 0.05, lo.r);
        var s = burn_sparks(p, t, 5.0, 0.42 + 0.0 * big, amt, 1.0) * 1.0;
        s += burn_sparks(p * 1.0 + 3.0, t, 9.0, 0.3, amt * 1.1, 2.0) * 0.8;
        s += burn_sparks(p * 1.0 + 8.0, t, 16.0, 0.2, amt * 1.2, 3.0) * 0.55;
        col += burn_glow(0.62) * s * from_fire * (1.0 - 0.7 * smoothstep(0.03, 0.2, hb)) * 1.6;
        // Flakes of ash, turning.
        let aq = vec2<f32>(p.x + 0.06 * sin(p.y * 4.0 + t * 0.6), p.y - t * 0.12) * 6.0;
        let ai = floor(aq);
        let ar = rand23(vec2<i32>(ai) + vec2<i32>(400, 9));
        if ar.x < amt * 0.8 {
            let af = turn(fract(aq) - 0.5 - (ar.yz - 0.5) * 0.5, t * (ar.y - 0.5) * 3.0);
            let flat_ = 0.35 + 0.65 * abs(sin(t * (0.8 + ar.z) + ar.y * 20.0));
            let ad = length(af * vec2<f32>(1.0, 1.0 / flat_)) + (noise2(af * 30.0 + ar.x * 50.0) - 0.5) * 0.06;
            let am = smoothstep(0.06, 0.045, ad) * (1.0 - smoothstep(0.03, 0.15, hb));
            col = mix(col, vec3<f32>(0.03) * lampy + fire * 0.05 + 0.004, am * 0.85);
        }
    }
    let vq = p * vec2<f32>(1.0 / A, 1.0);
    col *= 1.0 - 0.4 * smoothstep(0.36, 0.7, length(vq));
    return vec4<f32>(col, 1.0);
}
