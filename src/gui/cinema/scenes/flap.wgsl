// Departures: a split-flap station board. Everything is prefixed flap_.
// The board is the plane z = 0; a point on it is q (centred, the frame seen straight on is exactly the words' frame).
// Sims: t_flow = one texel per tile (clock, how much lettering it shows, what it shows, what comes next + 4 * how many flips);
// t_dye = the lettering as it now stands on the flaps (coverage, colour flag): a tile takes over new words when it lands.
// A tile's clock: seconds into its flips; 100 in the frame it lands; above that, 100 + seconds at rest.
// What a tile shows: 0 the bare board, 1 the poster at the side, 2 the cover's colour, 3 the cover over the whole board.
// Options: knobs.x letters (white, yellow, cover), .y board (black, blue, green), .z size (normal, large, small).

fn flap_tile() -> vec2<f32> {
    let k = i32(b_layer[0].knobs.z + 0.5);
    if k == 1 { return vec2<f32>(0.112, 0.16); }
    if k == 2 { return vec2<f32>(0.0465, 0.0667); }
    return vec2<f32>(0.0735, 0.105);
}

// The frame's own shape, also inside the tile pass (whose buffer has another one).
fn flap_aspect() -> f32 {
    let d = vec2<f32>(textureDimensions(t_words, 0));
    return d.x / max(d.y, 1.0);
}

fn flap_uv(q: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(q.x / flap_aspect() + 0.5, 0.5 - q.y);
}

fn flap_step() -> f32 {
    return mix(0.085, 0.055, b_layer[0].pace.x);
}

fn flap_accent() -> vec3<f32> {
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

fn flap_state(id: vec2<i32>) -> vec4<f32> {
    return textureLoad(t_flow, clamp(id + vec2<i32>(40, 24), vec2<i32>(0), vec2<i32>(79, 47)), 0);
}

// The poster beside the words, in whole tiles: centre and half its size.
fn flap_poster() -> vec4<f32> {
    let T = flap_tile();
    let n = max(floor(vec2<f32>(0.6) / T + 0.5), vec2<f32>(1.0));
    let right = floor((flap_aspect() * 0.5 - 0.03) / T.x) * T.x;
    let low = floor(-0.5 * n.y + 0.5) * T.y;
    let half_ = n * T * 0.5;
    return vec4<f32>(right - half_.x, low + half_.y, half_);
}

fn flap_want(c: vec2<f32>, live: f32) -> f32 {
    let l = b_layer[0];
    let A = flap_aspect();
    let away = length(c * vec2<f32>(0.75, 1.0));
    let title = l.extra.z > 0.5;
    if title {
        let uv = flap_uv(c);
        return select(3.0, 0.0, uv.y > l.text_box.y - 0.12 && uv.y < l.text_box.w + 0.05);
    }
    if l.cut.w > 0.12 + away * 0.7 {
        // The hook: bars of colour, bars of black, rolling out from the middle.
        let bar = i32(floor((l.pace.y - away * 1.2) / 8.0));
        return select(0.0, 2.0, (bar & 1) == 0);
    }
    if l.focus > 0.3 + 0.6 * sat(away) {
        return 3.0;
    }
    let po = flap_poster();
    let d = abs(c - po.xy);
    if d.x < po.z && d.y < po.w && A > 1.3 && live < 0.01 {
        return 1.0;
    }
    return 0.0;
}

@fragment
fn fs_flap_tiles(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let at = vec2<i32>(floor(v.position.xy));
    let id = at - vec2<i32>(40, 24);
    let T = flap_tile();
    let c = (vec2<f32>(id) + 0.5) * T;
    var s = textureLoad(t_flow, at, 0);
    let dt = min(l.extra.w, 0.1);
    var live = 0.0;
    for (var y = 0; y < 6; y++) {
        for (var x = 0; x < 4; x++) {
            let o = (vec2<f32>(f32(x), f32(y)) + 0.5) / vec2<f32>(4.0, 6.0) - 0.5;
            live += words_lod(flap_uv(c + o * T), 3.7).a / 24.0;
        }
    }
    let want = flap_want(c, live);
    if l.extra.x < 2.0 {
        return vec4<f32>(150.0, 0.0, want, want);
    }
    let n = floor(s.a / 4.0);
    if s.x < 99.0 {
        s.x += dt;
        if s.x >= n * flap_step() {
            // Lands: from now on it shows the new thing.
            return vec4<f32>(100.0, live, s.a - 4.0 * n, s.a - 4.0 * n);
        }
        return s;
    }
    s.x = min(s.x + dt, 190.0);
    let r = rand23(id + vec2<i32>(i32(l.extra.x) * 7, 3));
    // A word fades in within a few frames; a tile that landed early takes the rest over quietly.
    if s.x < 100.35 {
        s.y = max(s.y, live);
    }
    let still_ = select(select(0.012, 0.06, l.extra.z > 0.5), 0.0025, s.y < 0.0025);
    let news = abs(live - s.y) > still_ || (live < 0.002 && s.y >= 0.0025);
    // On the beat a ring runs over the picture; and now and then a bare tile just turns.
    let away = length(c * vec2<f32>(0.75, 1.0));
    let ring = fract(l.pace.y * 0.25) * 1.5;
    let wave = l.focus > 0.8 && abs(away - ring) < 0.035 && l.dance.z > 0.15 && s.x > 100.4;
    let idle = live < 0.004 && s.b < 0.5 && r.y < dt * 0.05 * (0.3 + 3.0 * l.beat) && s.x > 100.6;
    if news || abs(want - s.b) > 0.5 || wave || idle {
        var flips = 2.0 + floor(r.x * 2.99);
        if !news { flips = 1.0 + floor(r.x * 2.99); }
        if wave { flips = 1.0; }
        // A change of the whole board rolls over it instead of flashing.
        let wait = select(0.0, away * 0.45 + r.z * 0.12, abs(want - s.b) > 0.5 && !news);
        return vec4<f32>(-r.z * 0.05 - wait, s.y, s.b, want + 4.0 * flips);
    }
    return s;
}

@fragment
fn fs_flap_print(v: Full) -> @location(0) vec4<f32> {
    let q = centred(v.uv);
    let s = flap_state(vec2<i32>(floor(q / flap_tile())));
    let old = dye_at(v.uv);
    if s.x >= 100.0 && s.x < 100.35 {
        let w = words_at(v.uv);
        let chroma = max(max(w.r, w.g), w.b) - min(min(w.r, w.g), w.b);
        let had = select(old.r, 0.0, s.x == 100.0);
        return vec4<f32>(max(w.a, had), select(0.0, 1.0, chroma > 0.1 && w.a > 0.3), 0.0, 1.0);
    }
    return old;
}

// ------------------------------------------------------------------------------------------------ faces

struct flap_Face {
    base: vec3<f32>,
    ink: f32,
    inkc: vec3<f32>,
}

// What is printed at `q`, for the face number `k` of `n` (0 = what stood there, n = what comes).
fn flap_face(q: vec2<f32>, id: vec2<i32>, k: f32, n: f32, s: vec4<f32>, board: vec3<f32>, ink: array<vec3<f32>, 2>, accent: vec3<f32>) -> flap_Face {
    let l = b_layer[0];
    var f: flap_Face;
    f.base = board;
    f.inkc = ink[0];
    let uv = flap_uv(q);
    var what = s.b;
    var w = vec2<f32>(0.0);
    if k > 0.5 && k > n - 0.5 {
        what = s.a - 4.0 * floor(s.a / 4.0);
        let ww = words_at(uv);
        let chroma = max(max(ww.r, ww.g), ww.b) - min(min(ww.r, ww.g), ww.b);
        w = vec2<f32>(ww.a, select(0.0, 1.0, chroma > 0.1));
    } else if k > 0.5 {
        // The faces in between: bare, a colour, a piece of some letter.
        let r = rand23(id * 3 + vec2<i32>(i32(k) * 13 + i32(l.hit.y) * 5, 77));
        what = 0.0;
        if r.x < 0.4 {
            f.base = mix(paint(i32(r.y * 4.99)), accent, 0.2) * select(0.1, 0.5, abs(s.a - 4.0 * n - s.b) < 0.5) + 0.01;
            return f;
        }
        if r.x < 0.85 && abs(s.a - 4.0 * n - s.b) < 0.5 {
            let b = l.text_box;
            let at = mix(b.xy, b.zw, r.yz) ;
            let T = flap_tile();
            let o = q - (vec2<f32>(id) + 0.5) * T;
            w = vec2<f32>(words_at(at + vec2<f32>(o.x / flap_aspect(), -o.y)).a, 0.0);
        }
    } else {
        w = dye_at(uv).rg;
        let inside = step(0.0, uv.x) * step(uv.x, 1.0) * step(0.0, uv.y) * step(uv.y, 1.0);
        w *= inside;
    }
    if what > 2.5 {
        let A = max(flap_aspect(), 1.0);
        f.base = image_at(vec2<f32>(q.x / A + 0.5, 0.5 - q.y / A)) * 0.85 + 0.006;
    } else if what > 1.5 {
        // Deep enough for white letters.
        // Every flap a slightly other shade, taken from the cover behind it.
        let T = flap_tile();
        let cell = floor(q / T * vec2<f32>(1.0, 2.0)) + 0.5;
        let near = quick_image(vec2<f32>(cell.x * T.x / flap_aspect() + 0.5, 0.5 - cell.y * T.y * 0.5 / flap_aspect()));
        let tone = mix(accent, near / max(max(near.r, near.g), max(near.b, 0.15)), 0.38) * (0.75 + 0.5 * rand2(vec2<i32>(cell) + vec2<i32>(900, 5)));
        let y = max(luma(tone), 0.04);
        f.base = tone * min(0.4, 0.085 / max(y, 0.05));
    } else if what > 0.5 {
        let po = flap_poster();
        let o = (q - po.xy) / (max(po.z, po.w) * 2.0);
        f.base = image_at(vec2<f32>(o.x + 0.5, 0.5 - o.y)) * 0.85 + 0.006;
    }
    f.ink = smoothstep(0.25, 0.75, w.x);
    f.inkc = select(ink[0], ink[1], w.y > 0.5);
    if what > 1.5 && what < 2.5 {
        f.inkc = mix(f.inkc, vec3<f32>(1.75, 1.72, 1.64), 0.65);
    }
    return f;
}

// The hall mirrored in the flaps: rows of lamps under a dark roof.
fn flap_hall(d: vec3<f32>, accent: vec3<f32>) -> vec3<f32> {
    let up = d.y / max(d.z, 0.15);
    let side = d.x / max(d.z, 0.15);
    var c = vec3<f32>(0.0);
    for (var i = 0; i < 3; i++) {
        let y = 0.55 + 0.5 * f32(i);
        let row = exp(-pow((up - y) * 7.0, 2.0));
        let lamps = smoothstep(0.35, 0.1, abs(fract(side * 0.8 + 0.31 * f32(i)) - 0.5));
        c += vec3<f32>(1.0, 0.9, 0.74) * row * lamps * (1.2 - 0.3 * f32(i));
    }
    c += vec3<f32>(0.1, 0.12, 0.15) * smoothstep(-0.4, 0.9, up);
    c += accent * 0.12 * smoothstep(0.3, -0.7, up);
    return c;
}

// One half flap, lit. `n` its normal, `g` = -1..1 across, 0..1 away from the hinge.
fn flap_lit(f: flap_Face, q: vec2<f32>, g: vec2<f32>, n0: vec3<f32>, rd: vec3<f32>, r: vec3<f32>, accent: vec3<f32>, power: f32) -> vec3<f32> {
    // Old plastic: scuffs, dust, a slight bow.
    let sc = turn(q, 0.5 + r.y);
    let scuff = smoothstep(0.74, 0.9, noise2(vec2<f32>(sc.x * 90.0, sc.y * 900.0) + r.z * 40.0)) * smoothstep(0.35, 0.8, noise2(q * 23.0));
    let dust = noise2(q * 420.0);
    let n = normalize(n0 + vec3<f32>((r.x - 0.5) * 0.05 + g.x * 0.035, (r.y - 0.5) * 0.09, 0.0));
    let key = normalize(vec3<f32>(-0.25, 0.85, 0.75));
    let d = max(dot(n, key), 0.0) * 1.25;
    let fade = 0.72 + 0.42 * r.z + 0.16 * noise2(q * 30.0);
    let alb = f.base * fade * (0.9 + 0.2 * dust) + vec3<f32>(0.018) * scuff + vec3<f32>(0.004) * dust;
    var c = alb * (vec3<f32>(1.0, 0.94, 0.85) * d * power + vec3<f32>(0.10, 0.11, 0.13));
    let inkc = f.inkc * (0.84 + 0.16 * r.z + 0.1 * dust - 0.3 * scuff);
    c = mix(c, inkc * (vec3<f32>(1.0, 0.97, 0.92) * d * (0.55 + 0.45 * power) + 0.12), f.ink);
    let rf = reflect(rd, n);
    let fres = 0.075 + 0.5 * pow(1.0 - sat(-dot(rd, n)), 5.0);
    c += flap_hall(rf, accent) * fres * (0.65 + 0.5 * r.z) * (1.0 - 0.6 * f.ink) * (0.8 + 0.4 * dust);
    return c;
}

struct flap_Cam {
    eye: vec3<f32>,
    look: vec3<f32>,
    roll: f32,
    lens: f32,
}

fn flap_camera() -> flap_Cam {
    let l = b_layer[0];
    let t = min(l.cut.y, 14.0);
    let shot = i32(l.cut.x + 0.5) % 4;
    let brk = smoothstep(0.45, 1.0, l.focus) * (1.0 - l.extra.z) * (1.0 - l.extra.y);
    let big = sat(l.cut.w);
    var yaw = 0.05 - 0.006 * t + 0.42 * brk;
    var pitch = 0.05 - 0.2 * brk;
    var D = 2.15 - 0.006 * t;
    var c: flap_Cam;
    c.look = vec3<f32>(0.0);
    c.roll = 0.0;
    c.lens = 2.2;
    if shot == 1 {
        // Raking along the rows.
        yaw = -0.44 + 0.008 * t + brk * -0.42; pitch = 0.07; D = 2.05 - 0.35 * brk; c.lens = 2.05;
        c.look = vec3<f32>(-0.03 + 0.2 * brk, 0.0, 0.0);
    } else if shot == 2 {
        // From the floor of the hall, the whole board hanging above.
        yaw = 0.16 - 0.007 * t; pitch = -0.4 - 0.12 * brk; D = 2.55; c.lens = 2.3;
        c.look = vec3<f32>(0.0, 0.015, 0.0);
    } else if shot == 3 {
        yaw = 0.34 - 0.006 * t + brk * 0.3; pitch = -0.12; D = 2.15 - 0.2 * brk;
        c.look = vec3<f32>(0.02, 0.0, 0.0);
    }
    if l.extra.z > 0.5 {
        yaw = 0.12 - 0.02 * t; pitch = -0.1; D = 2.2 - 0.02 * t; c.lens = 2.2; c.look = vec3<f32>(0.0);
    }
    yaw *= 1.0 - 0.45 * big;
    pitch *= 1.0 - 0.3 * big;
    c.eye = c.look + vec3<f32>(sin(yaw) * cos(pitch), sin(pitch), cos(yaw) * cos(pitch)) * D;
    return c;
}

// The dark hall round the board: roof beams, lamps far away and out of focus.
fn flap_room(eye: vec3<f32>, rd: vec3<f32>, accent: vec3<f32>) -> vec3<f32> {
    var c = vec3<f32>(0.0035, 0.004, 0.005);
    // A flat roof 1.1 above the middle of the board: rows of tubes run away into the dark between the beams.
    if rd.y > 0.01 {
        let run = (1.1 - eye.y) / rd.y;
        let at = eye + rd * run;
        let far = exp(-run * 0.2);
        let blur = 0.02 + 0.012 * run;
        let gx = abs(fract(at.x / 0.75) - 0.5) * 0.75;
        let gz = abs(fract(at.z / 1.1 + 0.2) - 0.5) * 1.1;
        let tube = smoothstep(0.025 + blur, 0.025 - blur * 0.5, gx) * smoothstep(0.42 + blur, 0.42 - blur, gz);
        let on = step(0.2, rand2(vec2<i32>(i32(floor(at.x / 0.75)), i32(floor(at.z / 1.1 + 0.2)))));
        let beam = smoothstep(0.5, 0.53, gz);
        c += vec3<f32>(0.035, 0.036, 0.04) * far * (0.25 + 0.75 * exp(-gx * 7.0)) * (1.0 - 0.7 * beam);
        c += mix(vec3<f32>(1.0, 0.86, 0.66), accent, 0.12) * tube * on * far * 1.3;
    }
    return c;
}

@fragment
fn fs_flap(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let A = flap_aspect();
    let p = centred(v.uv);
    let cam = flap_camera();
    let rd = ray(p, cam.eye, cam.look, cam.roll, cam.lens);
    let accent = flap_accent();
    let run = cam.eye.z / max(-rd.z, 0.02);
    let q = cam.eye.xy + rd.xy * run;
    let px = pixel() * run / cam.lens;
    let T = flap_tile();

    // The board ends on whole tiles; a steel frame goes round it.
    let ext = (ceil(vec2<f32>(A * 0.5, 0.5) / T - 0.5) + vec2<f32>(0.0, 0.0)) * T;
    let out_ = max(abs(q.x) - ext.x, abs(q.y) - ext.y);
    if out_ > 0.075 || rd.z > -0.02 {
        var room = flap_room(cam.eye, rd, accent);
        // The rods it hangs from.
        let rod = min(abs(q.x - ext.x * 0.62), abs(q.x + ext.x * 0.62));
        if q.y > 0.0 {
            room = mix(room, vec3<f32>(0.05) * smoothstep(0.012, 0.0, rod) + 0.004, smoothstep(0.012 + px, 0.012, rod));
        }
        return vec4<f32>(room, 1.0);
    }

    // Light: lamps above the board, brighter in the middle, bars of shade from the roof's beams crossing it.
    let e0 = (q - vec2<f32>(-0.1, 0.1)) * vec2<f32>(0.62, 0.9);
    let beam = (q.x * 0.8 + q.y * 0.62 - l.time * 0.012) * 1.15;
    let shade = smoothstep(0.06, 0.12, abs(fract(beam) - 0.5));
    let power = (0.3 + 1.1 * exp(-dot(e0, e0) * 1.7)) * (0.62 + 0.38 * shade) * (1.0 + 0.12 * l.beat);

    let kind = i32(l.knobs.y + 0.5);
    var board = vec3<f32>(0.017, 0.017, 0.0185);
    if kind == 1 { board = vec3<f32>(0.007, 0.02, 0.075); }
    if kind == 2 { board = vec3<f32>(0.006, 0.036, 0.021); }
    var ink = array<vec3<f32>, 2>(vec3<f32>(1.75, 1.72, 1.64), mix(accent, vec3<f32>(1.0), 0.25) * 1.5);
    let which = i32(l.knobs.x + 0.5);
    if which == 1 {
        ink = array<vec3<f32>, 2>(vec3<f32>(1.75, 1.18, 0.12), vec3<f32>(1.7, 1.66, 1.55));
    } else if which == 2 {
        let y = luma(accent);
        ink = array<vec3<f32>, 2>(mix(accent, vec3<f32>(1.0), sat((0.5 - y) * 1.1)) * 1.75, vec3<f32>(1.7, 1.66, 1.55));
    }
    let steel = mix(vec3<f32>(0.02, 0.021, 0.023), board, 0.55);

    if out_ > 0.0 {
        // The frame: a bevelled steel profile.
        let w = out_ / 0.075;
        let side = select(vec2<f32>(0.0, sign(q.y)), vec2<f32>(sign(q.x), 0.0), abs(q.x) - ext.x > abs(q.y) - ext.y);
        let slope = select(0.0, -0.8, w < 0.18) + select(0.0, 0.8, w > 0.86);
        let n = normalize(vec3<f32>(side * slope, 1.0));
        let brushed = noise2(vec2<f32>(dot(q, side.yx) * 6.0, dot(q, side) * 900.0));
        var c = vec3<f32>(0.05, 0.051, 0.054) * (0.8 + 0.4 * brushed) * max(dot(n, normalize(vec3<f32>(-0.2, 0.9, 0.7))), 0.0) * power;
        c += flap_hall(reflect(rd, n), accent) * 0.12 * (0.7 + 0.6 * brushed);
        c *= smoothstep(0.0, 0.05, w);
        return vec4<f32>(c, 1.0);
    }

    let g0 = q / T;
    let id = vec2<i32>(floor(g0));
    let g = (fract(g0) - 0.5) * 2.0;                 // -1..1 in the tile
    let s = flap_state(id);
    let r = rand23(id + vec2<i32>(500, 11));
    // The opening: flaps sit back in the housing, packed edges of the others show under them.
    let gap = vec2<f32>(0.0015, 0.0025);
    let inx = (1.0 - abs(g.x)) * 0.5 * T.x;
    let iny = (1.0 - abs(g.y)) * 0.5 * T.y;
    let edge = min(smoothstep(gap.x - px, gap.x + px, inx), smoothstep(gap.y - px, gap.y + px, iny));

    var col = vec3<f32>(0.0);
    let top = g.y > 0.0;
    let ay = abs(g.y);
    let n = floor(s.a / 4.0);
    let flips = s.x < 99.0 && s.x > 0.0;
    let ph = select(0.0, s.x / flap_step(), flips);
    let k = min(floor(ph), max(n - 1.0, 0.0));
    let x = ph - k;
    let up = vec3<f32>(0.0, 0.0, 1.0);
    let hr = rand23(id * 2 + vec2<i32>(select(0, 1, top), 90 + i32(k)));
    if !flips {
        let f = flap_face(q, id, 0.0, 9.0, s, board, ink, accent);
        // A landing flap bounces once.
        let rest = s.x - 100.0;
        let since = clamp(rest, 0.0, 1.0);
        let kick = select(0.0, 0.35 * exp(-since * 26.0) * sin(since * 60.0), !top && rest > 0.0 && rest < 0.25);
        col = flap_lit(f, q, vec2<f32>(g.x, ay), normalize(vec3<f32>(0.0, kick, 1.0)), rd, hr, accent, power);
    } else {
        // Behind: above the next face, below the one before.
        let f0 = flap_face(q, id, select(k, k + 1.0, top), n, s, board, ink, accent);
        col = flap_lit(f0, q, vec2<f32>(g.x, ay), up, rd, hr, accent, power);
        let th = PI * sat(x * x * 0.55 + x * 0.45);
        let sn = sin(th);
        let cs = abs(cos(th));
        // The shadow the falling flap throws down.
        if !top {
            col *= 1.0 - 0.75 * smoothstep(sn * 1.25 + 0.02, sn * 0.5, ay) * step(0.02, sn);
        } else {
            col *= 0.55 + 0.45 * smoothstep(0.0, 0.5, th);
        }
        let falling = (th < PI * 0.5) == top;
        if falling {
            // Undo the perspective of a flap that swings towards us.
            let u = ay / max(cs + 0.32 * ay * sn, 0.001);
            if u < 0.985 {
                let gx = g.x * (1.0 - 0.32 * u * sn * 0.5);
                let at = (vec2<f32>(id) + 0.5 + vec2<f32>(gx, u * sign(g.y)) * 0.5) * T;
                let f1 = flap_face(at, id, select(k + 1.0, k, top), n, s, board, ink, accent);
                let nn = normalize(vec3<f32>(0.0, select(sn, -sn, top), cs + 0.05));
                col = flap_lit(f1, at, vec2<f32>(gx, u), nn, rd, hr, accent, power * (1.0 + 0.5 * sn));
                // Its edge catches the light.
                col += vec3<f32>(0.10, 0.095, 0.085) * smoothstep(0.93, 0.975, u) * power;
            }
        }
    }
    // Shade under the rail above, and in the corners of the opening.
    col *= 0.5 + 0.5 * smoothstep(0.0, 0.2, 1.0 - g.y);
    col *= 0.72 + 0.28 * smoothstep(0.0, 0.05, 1.0 - abs(g.x));
    // The hinge: a dark slit, a thin light on the lip under it, a metal clip at each end.
    let hy = g.y * 0.5 * T.y;
    let slit = smoothstep(0.0006 + px, 0.0006 - px * 0.4, abs(hy));
    col *= 1.0 - 0.85 * slit;
    // The lower flap bows out a little under the hinge; the upper one dives into it.
    col *= select(1.1 - 0.3 * ay, 0.8 + 0.28 * smoothstep(0.0, 0.5, ay), top);
    col += vec3<f32>(0.05, 0.048, 0.044) * smoothstep(0.0009 + px, 0.0, abs(hy + 0.0019)) * power * 0.7;
    let cx = abs(abs(g.x) - 0.86) * 0.5 * T.x;
    let clip = smoothstep(0.0011 + px, 0.0011 - px * 0.4, cx) * smoothstep(0.0085 + px, 0.0085, abs(hy));
    col = mix(col, vec3<f32>(0.006), clip * select(0.9, 0.45, luma(col) > 0.5));
    col += vec3<f32>(0.16, 0.15, 0.135) * smoothstep(0.0009 + px, 0.0, abs(cx - 0.0011)) * smoothstep(0.005, 0.0, abs(hy - 0.003)) * power * 0.8;

    // The housing between the tiles: steel, lit on its upper edge, dusty.
    let dusty = noise2(q * vec2<f32>(60.0, 500.0)) * 0.6 + noise2(q * 40.0) * 0.4;
    var rail = steel * (0.35 + 0.5 * dusty) * power;
    rail += vec3<f32>(0.055, 0.05, 0.044) * dusty * smoothstep(0.0, 1.0, -g.y) * step(inx, 9.0) * smoothstep(gap.y, 0.0, iny) * power;
    col = mix(rail, col, edge);

    col *= 1.0 - 0.3 * smoothstep(0.4, 0.95, length(p * vec2<f32>(1.3 / A, 1.0)));
    return vec4<f32>(col, 1.0);
}
