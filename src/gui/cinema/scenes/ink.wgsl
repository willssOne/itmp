// INK: the cover is wet paint. Kicks stir it, the letters press into it, and between the lines it pulls
// itself back together. Lines that are over are carried off by the paint like everything else.

const ink_grid: vec2<f32> = vec2<f32>(480.0, 270.0);

// The liquid as a landscape: z is its height, and the paint runs along the contours, so it never tears
// or piles up. xy: the speed that follows from it, in cells per step (y down).
@fragment
fn fs_ink_flow(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let cell = 1.0 / l.res;
    let r = flow_at(v.uv + vec2<f32>(cell.x, 0.0)).z;
    let a = flow_at(v.uv - vec2<f32>(cell.x, 0.0)).z;
    let d = flow_at(v.uv + vec2<f32>(0.0, cell.y)).z;
    let u = flow_at(v.uv - vec2<f32>(0.0, cell.y)).z;

    let p = centred(v.uv);
    let hook = l.cut.w;
    let open = smoothstep(0.25, 1.0, l.focus) * (1.0 - l.extra.y);
    let k = l.extra.w * 60.0;
    // How hard it is stirred.
    let arm = select(1.0, select(1.9, 0.35, l.knobs.x > 1.5), l.knobs.x > 0.5);
    // Always a slow stir.
    let q = p * 1.7 + vec2<f32>(l.travel * 0.05, l.time * 0.05);
    var add = (noise2(q) + 0.45 * noise2(q * 2.3 + 7.0) - 0.72) * (1.1 + 1.7 * l.energy);
    // Kicks: a pair of whirls that turn against each other, somewhere new each time.
    for (var i = 0; i < 2; i++) {
        let s = 11.0 + f32(i) * 7.0;
        let at = vec2<f32>((lucky(l.hit.x, s) - 0.5) * aspect() * 0.95, (lucky(l.hit.x, s + 1.0) - 0.5) * 0.85);
        let o = p - at;
        let way = select(-1.0, 1.0, (i32(l.hit.x) + i) % 2 == 0);
        let size = mix(8.0, 26.0, lucky(l.hit.x, s + 2.0));
        add += way * exp(-dot(o, o) * size) * pow(l.beat, 3.0) * (17.0 + 20.0 * hook) * (0.4 + 0.9 * l.energy);
    }
    // A new line wipes the old one away in one stroke.
    let stroke = select(-1.0, 1.0, i32(l.cut.x) % 2 == 0);
    let bow = p.y - 0.12 * sin(p.x * 2.4 + l.cut.x * 2.0);
    add += stroke * tanh(bow * 4.5) * exp(-l.cut.z * 9.0) * 17.0 * l.extra.y;
    // Snares drag a brush across.
    let row = p.y - (lucky(l.hit.x, 31.0) - 0.5) * 0.8;
    add += select(-1.0, 1.0, lucky(l.hit.x, 33.0) > 0.5) * tanh(row * 11.0) * pow(l.hit.w, 2.0) * (2.0 + 7.0 * hook);
    // Words stir it where they land.
    add += (halo_at(v.uv).g - 0.05) * sin(p.x * 9.0 + l.hit.y * 2.0) * exp(-l.hit.z * 8.0) * 8.0;

    let here = flow_at(v.uv).z;
    var high = mix(here, (r + a + d + u) * 0.25, 0.25) * (1.0 - (0.014 + 0.016 * open) * k) + add * arm * k * (1.0 - 0.75 * open);
    var vel = vec2<f32>(d - u, a - r) * 0.5;
    vel *= min(1.0, 4.0 / max(length(vel), 0.001));
    return vec4<f32>(vel, high, 1.0);
}

// How far the paint at `uv` moves in one frame. Fast streams curl up along the way.
fn ink_step(uv: vec2<f32>) -> vec2<f32> {
    let l = b_layer[0];
    let vel = flow_at(uv).xy;
    let q = centred(uv) * 5.0 + vec2<f32>(0.0, l.travel * 0.06);
    let e = 0.08;
    let n0 = noise2(q) + 0.5 * noise2(q * 2.7);
    let nx = noise2(q + vec2<f32>(e, 0.0)) + 0.5 * noise2((q + vec2<f32>(e, 0.0)) * 2.7);
    let ny = noise2(q + vec2<f32>(0.0, e)) + 0.5 * noise2((q + vec2<f32>(0.0, e)) * 2.7);
    let curl = vec2<f32>(ny - n0, nx - n0) / e;
    return (vel + curl * length(vel) * 0.30) * 2.0 / ink_grid;
}

// Where the paint came from.
@fragment
fn fs_ink_melt(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    if l.extra.x < 1.5 {
        return vec4<f32>(0.0);
    }
    let open = smoothstep(0.25, 1.0, l.focus) * (1.0 - l.extra.y);
    let step_ = ink_step(v.uv);
    var far = textureSampleLevel(t_dye, s_linear, v.uv - step_, 0.0).xy - step_;
    // It flows home: slowly in the lines, surely in the breaks, and with a snap when a line starts.
    let p = centred(v.uv);
    let middle = smoothstep(0.80, 0.42, abs(p.x));
    let snap = 11.0 * exp(-l.cut.y * 8.0);
    let home = 0.48 + snap + open * (0.25 + 1.9 * middle);
    far *= exp(-l.extra.w * home);
    return vec4<f32>(far, 0.0, 1.0);
}

// Words stay in the paint where they were and drift away once they are gone.
@fragment
fn fs_ink_trail(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let step_ = ink_step(v.uv);
    let old = textureSampleLevel(t_sim2, s_linear, v.uv - step_, 0.0) * exp(-l.extra.w * mix(1.3, 12.0, smoothstep(0.35, 0.8, l.cut.z) * l.extra.y));
    let w = words_lod(v.uv, 0.6);
    let fresh = vec4<f32>(w.rgb, 1.0) * w.a;
    return fresh + old * (1.0 - w.a);
}

struct InkPaint {
    color: vec3<f32>,
    high: f32,
}

// The cover under the frame, framed by this shot; whole and centred in a break.
fn ink_frame(uv: vec2<f32>, open: f32) -> vec2<f32> {
    let l = b_layer[0];
    let p = centred(uv);
    let ia = l.image_px.x / max(l.image_px.y, 1.0);
    let zoom = 1.0 / max(aspect(), ia) / l.shot.z / (1.0 + 0.012 * min(l.cut.y, 10.0));
    let near = turn(p, l.shot.w) * zoom * vec2<f32>(1.0, -ia) + mix(vec2<f32>(0.5), l.shot.xy, 0.55);
    let whole = p * 1.0 * vec2<f32>(1.0, -ia) + 0.5;
    return mix(near, whole, open);
}

fn ink_paint(uv: vec2<f32>, open: f32, sharp: bool) -> InkPaint {
    let far = textureSampleLevel(t_dye, s_linear, uv, 0.0).xy;
    let at = ink_frame(uv + far, open);
    var c = vec3<f32>(0.0);
    if sharp {
        c = image_at(at);
    } else {
        c = quick_image(at);
    }
    let w = textureSampleLevel(t_sim2, s_linear, uv, 0.0);
    c = mix(c, w.rgb / max(w.a, 0.001), sat(w.a) * 0.62);
    // Bristle marks that stretch with the paint.
    let b = uv + far;
    let marks = noise2(b * vec2<f32>(420.0, 236.0)) * 0.6 + noise2(b * vec2<f32>(170.0, 96.0) + 9.0) * 0.4;
    let worked = sat(length(far * vec2<f32>(1.78, 1.0)) * 9.0);
    return InkPaint(c, sqrt(luma(c)) * 0.55 + marks * (0.03 + 0.17 * worked) + w.a * 0.10);
}

@fragment
fn fs_ink(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let hook = l.cut.w;
    let open = smoothstep(0.25, 1.0, l.focus) * (1.0 - l.extra.y);
    let p = centred(v.uv);
    let px = vec2<f32>(1.0 / l.res.x, 1.0 / l.res.y) * 1.5;
    let c = ink_paint(v.uv, open, true);
    let r = ink_paint(v.uv + vec2<f32>(px.x, 0.0), open, false);
    let d = ink_paint(v.uv + vec2<f32>(0.0, px.y), open, false);
    let f = flow_at(v.uv);

    // Thick and glossy: a low lamp rakes over it.
    let slope = vec2<f32>(r.high - c.high, c.high - d.high) * l.res.y / 1080.0 * select(9.5, select(22.0, 3.0, l.knobs.y > 1.5), l.knobs.y > 0.5);
    let n = normalize(vec3<f32>(-slope, 1.0));
    let turnn = 2.2 + f32(i32(l.cut.x) % 4) * 0.9 + 0.25 * sin(l.time * 0.3);
    let lamp_at = normalize(vec3<f32>(cos(turnn), 0.55 + 0.35 * sin(turnn), 0.75) - vec3<f32>(p * 0.5, 0.0));
    let lit = sat(dot(n, lamp_at));
    let half_way = normalize(lamp_at + vec3<f32>(-p * 0.25, 1.0));
    let gloss = pow(sat(dot(n, half_way)), 90.0);
    let sheen = pow(sat(dot(n, half_way)), 14.0);

    let box = l.text_box;
    let near = l.extra.y * (1.0 - smoothstep(-0.03, 0.24, max(max(box.x - v.uv.x, v.uv.x - box.z), max(box.y - v.uv.y, v.uv.y - box.w))));
    let base = vivid(c.color, 1.22);
    let glow = luma(base);
    let calm = mix(1.0, 0.36 / (1.0 + 2.2 * glow), near);
    var col = base * (0.20 + 1.45 * lit * lit) * (1.0 + 1.1 * glow * glow) * calm;
    let wet = select(1.0, select(0.06, 2.6, l.knobs.z > 1.5), l.knobs.z > 0.5);
    col += (base * 0.6 + 0.05) * wet * (gloss * 2.3 + sheen * 0.16) * mix(1.0, 0.5, near) * (0.7 + 0.5 * l.high);
    // Pools: slow deep shade so it never reads as a flat picture.
    let pool = smoothstep(0.25, 0.75, noise2(p * 1.3 + vec2<f32>(l.time * 0.03, 4.0)));
    col *= mix(1.0, 0.45 + 0.75 * pool, 0.75 * (1.0 - open));
    col *= mix(1.0, smoothstep(0.80, 0.42, abs(p.x)) * 0.90 + 0.10, open);
    // Kicks light the crests of the swirls.
    col += lamp(i32(l.hit.x) % 3) * sat(length(f.xy) * 0.35 - 0.25) * l.beat * (0.02 + 0.08 * hook) * (0.3 + glow) * calm;
    col += halo_at(v.uv) * 0.05 * base;
    return vec4<f32>(col, 1.0);
}
