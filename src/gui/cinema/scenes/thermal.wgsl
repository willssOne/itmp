// Heat Vision: the picture of a cooled infrared camera. Everything is a temperature first (0 = cold night, 1 = as hot as the
// range goes) and only gets its colours at the very end. Memory: t_dye the wind (hot air rises), t_sim2 the hot air itself,
// t_sim3 the skin of the wall (letters and hands leave heat in it that spreads and cools), t_flow the cover as body heat.

struct ThermalView {
    // The cover's middle on screen (centred), its height, its roll.
    at: vec2<f32>,
    tall: f32,
    roll: f32,
    floor_y: f32,
    // 0..1 how far the lens is out of focus (while it changes zoom).
    miss: f32,
    odd: f32,
}

fn thermal_rest() -> f32 {
    let l = b_layer[0];
    return smoothstep(0.4, 0.95, l.focus) * (1.0 - l.extra.z);
}

fn thermal_view() -> ThermalView {
    let l = b_layer[0];
    var o: ThermalView;
    let k = i32(l.cut.x) % 3;
    let wide = aspect() / 1.7778;
    var a = vec3<f32>(0.40 * wide, 0.05, 1.22);
    if k == 1 {
        a = vec3<f32>(0.44 * wide, -0.02, 1.62);
    }
    if k == 2 {
        a = vec3<f32>(0.36 * wide, 0.10, 1.02);
    }
    // The hook: dead centre and close.
    a = mix(a, vec3<f32>(0.0, -0.04, select(1.32, 1.6, k == 1)), l.cut.w);
    let rest = thermal_rest();
    a = mix(a, vec3<f32>(0.0, 0.05, 1.18), rest);
    a = mix(a, vec3<f32>(0.0, 0.05, 1.35), l.extra.z);
    // The lens racks in steps: a jump in zoom a moment into each shot.
    let t = l.cut.y;
    let rack = smoothstep(1.3, 1.55, t) * 0.10 + smoothstep(3.6, 3.85, t) * 0.12;
    o.miss = exp(-t * 5.0) + 0.7 * exp(-pow((t - 1.42) / 0.12, 2.0)) + 0.7 * exp(-pow((t - 3.72) / 0.12, 2.0));
    o.tall = a.z * (1.0 + rack);
    // Whatever the zoom, the top of the picture (heads) stays in the frame.
    a.y = max(0.47 - 0.41 * o.tall, -0.5) + 0.02 * a.y;
    // The gimbal never quite holds still.
    let s = l.time;
    o.at = a.xy + vec2<f32>(noise1(s * 0.31) - 0.5, noise1(s * 0.27 + 50.0) - 0.5) * 0.05 + vec2<f32>(sin(s * 0.9), sin(s * 1.13)) * 0.003;
    o.roll = 0.03 * (noise1(s * 0.17 + 9.0) - 0.5);
    o.floor_y = -0.355 + (o.at.y - a.y) * 0.5;
    o.odd = f32(k);
    return o;
}

// Where a place on screen lies on the cover.
fn thermal_onto(p: vec2<f32>, w: ThermalView) -> vec2<f32> {
    let q = turn(p - w.at, -w.roll) / w.tall;
    let ia = b_layer[0].image_px.x / max(b_layer[0].image_px.y, 1.0);
    return vec2<f32>(0.5 + q.x / max(ia, 0.1), 0.5 - q.y);
}

// How warm the cover's body is there: 0 outside.
fn thermal_body(uv: vec2<f32>) -> vec2<f32> {
    if uv.x <= 0.0 || uv.x >= 1.0 || uv.y <= 0.0 || uv.y >= 1.0 {
        return vec2<f32>(0.0);
    }
    return textureSampleLevel(t_flow, s_linear, uv, 0.0).xy;
}

// The cover as heat. What stands out from the picture's border is warm, whatever its colour.
@fragment
fn fs_thermal_body(v: Full) -> @location(0) vec4<f32> {
    var edge = vec3<f32>(0.0);
    for (var i = 0; i < 8; i++) {
        let a = (f32(i) + 0.5) / 8.0;
        edge += soft_at(vec2<f32>(a, 0.03)) + soft_at(vec2<f32>(0.03, a)) + soft_at(vec2<f32>(0.97, a));
    }
    let ground = encoded(edge / 24.0);
    var most = 0.12;
    for (var j = 0; j < 5; j++) {
        for (var i = 0; i < 5; i++) {
            let c = encoded(soft_at((vec2<f32>(f32(i), f32(j)) + 0.5) / 5.0)) - ground;
            most = max(most, length(c * vec3<f32>(0.6, 0.75, 0.45)));
        }
    }
    let c = encoded(quick_image(v.uv));
    let s = encoded(soft_at(v.uv));
    let apart = length((c - ground) * vec3<f32>(0.6, 0.75, 0.45)) / most;
    let near = length((s - ground) * vec3<f32>(0.6, 0.75, 0.45)) / most;
    // Mostly how much it stands out, partly plain brightness, plus the fine detail either way.
    let detail = luma(c) - luma(s);
    var h = 0.52 * smoothstep(0.04, 1.3, apart) + 0.10 * smoothstep(0.1, 1.0, near) + 0.30 * smoothstep(0.02, 1.0, luma(c)) + 0.45 * detail;
    // No edges: the picture sinks into the cold.
    let q = abs(v.uv - 0.5) * 2.0;
    let r = 0.03 * (fbm(v.uv * 7.0, 3) - 0.5);
    let mask = smoothstep(1.0, 0.70, q.x + r) * smoothstep(1.0, 0.80, q.y + r);
    return vec4<f32>(sat(h) * mask, mask, 0.0, 1.0);
}

// Heat given off at a place, for the air above it.
fn thermal_source(uv: vec2<f32>) -> f32 {
    let l = b_layer[0];
    let w = thermal_view();
    let b = thermal_body(thermal_onto(centred(uv), w)).x;
    let words = words_lod(uv, 3.0).a;
    return max(smoothstep(0.38, 0.95, b) * (0.75 + 0.25 * l.bass), words);
}

@fragment
fn fs_thermal_wind(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let px = 1.0 / l.res;
    let dt = 0.15;
    var c = textureSampleLevel(t_dye, s_linear, v.uv, 0.0);
    let r = textureSampleLevel(t_dye, s_linear, v.uv + vec2<f32>(px.x, 0.0), 0.0);
    let k = textureSampleLevel(t_dye, s_linear, v.uv - vec2<f32>(px.x, 0.0), 0.0);
    let d = textureSampleLevel(t_dye, s_linear, v.uv + vec2<f32>(0.0, px.y), 0.0);
    let u = textureSampleLevel(t_dye, s_linear, v.uv - vec2<f32>(0.0, px.y), 0.0);
    if c.z < 0.3 {
        return vec4<f32>(0.0, 0.0, 1.0, 0.0);
    }
    let dx = (r.xyz - k.xyz) * 0.5;
    let dy = (d.xyz - u.xyz) * 0.5;
    let grad = vec2<f32>(dx.z, dy.z);
    c.z -= dt * dot(vec3<f32>(grad, dx.x + dy.y), c.xyz);
    let lap = r.xy + k.xy + d.xy + u.xy - 4.0 * c.xy;
    let moved = textureSampleLevel(t_dye, s_linear, v.uv - dt * c.xy * px, 0.0);
    var vel = moved.xy + dt * (0.34 * lap - (0.36 / dt) * grad);
    // Hot air rises (y points down); it carries its own heat along (w).
    var heat = moved.w * 0.985;
    heat += (1.0 - heat) * thermal_source(v.uv) * 0.05;
    let gust = noise3(vec3<f32>(v.uv * vec2<f32>(11.0, 5.0) + vec2<f32>(0.0, l.time * 0.7), l.time * 0.6)) - 0.5;
    let small = noise3(vec3<f32>(v.uv * vec2<f32>(31.0, 13.0) + vec2<f32>(5.0, l.time * 1.6), l.time * 1.3)) - 0.5;
    vel += dt * vec2<f32>((gust * 2.6 + small * 3.2) * heat, -(0.42 + 0.25 * l.knobs.z + 0.35 * l.bass) * heat);
    vel *= 0.992;
    let rim = smoothstep(0.0, 0.03, v.uv.x) * smoothstep(1.0, 0.97, v.uv.x) * smoothstep(1.0, 0.97, v.uv.y);
    return vec4<f32>(clamp(vel, vec2<f32>(-9.0), vec2<f32>(9.0)) * rim, clamp(mix(1.0, c.z, 0.995), 0.5, 2.5), heat);
}

@fragment
fn fs_thermal_air(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let dt = clamp(l.extra.w, 0.0, 0.05);
    let a = textureSampleLevel(t_dye, s_linear, v.uv, 0.0).xy;
    let back = v.uv - a * 0.45 * 0.5 / vec2<f32>(256.0, 144.0);
    let b = textureSampleLevel(t_dye, s_linear, back, 0.0).xy;
    // Fine curls the wind's own grid is too coarse for.
    let q = centred(v.uv) * 15.0 + vec2<f32>(0.0, -l.time * 2.4);
    let n0 = noise3(vec3<f32>(q, l.time * 1.1));
    let swirl = vec2<f32>(noise3(vec3<f32>(q + vec2<f32>(0.0, 0.2), l.time * 1.1)) - n0, noise3(vec3<f32>(q + vec2<f32>(0.2, 0.0), l.time * 1.1)) - n0) * 5.0;
    let carried = b * 0.45 + swirl * (0.10 + 0.13 * min(length(b), 4.0));
    let was = v.uv - carried / vec2<f32>(256.0, 144.0);
    var h = textureSampleLevel(t_sim2, s_linear, was, 0.0).x;
    h *= exp(-dt * mix(1.25, 0.8, l.knobs.z));
    let s = thermal_source(v.uv);
    // It leaves the surface in tufts, not as a sheet.
    let tuft = smoothstep(0.45, 0.72, noise3(vec3<f32>(centred(v.uv) * vec2<f32>(24.0, 13.0) + vec2<f32>(0.0, -l.time * 0.8), l.time * 1.3)));
    h += (1.0 - h) * s * tuft * (1.0 - exp(-dt * (5.0 + 6.0 * l.beat)));
    return vec4<f32>(h, 0.0, 0.0, 1.0);
}

fn thermal_capsule(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, r0: f32, r1: f32) -> f32 {
    let ba = b - a;
    let k = sat(dot(p - a, ba) / dot(ba, ba));
    return length(p - a - ba * k) - mix(r0, r1, k);
}

// A hand laid flat, about one unit tall, fingers up.
fn thermal_hand(p: vec2<f32>) -> f32 {
    var d = thermal_capsule(p, vec2<f32>(-0.10, -0.20), vec2<f32>(0.10, -0.24), 0.145, 0.12);
    d = smin(d, thermal_capsule(p, vec2<f32>(-0.13, -0.10), vec2<f32>(0.14, -0.10), 0.09, 0.09), 0.09);
    d = min(d, thermal_capsule(p, vec2<f32>(-0.175, 0.03), vec2<f32>(-0.26, 0.30), 0.048, 0.040));
    d = min(d, thermal_capsule(p, vec2<f32>(-0.06, 0.05), vec2<f32>(-0.09, 0.43), 0.052, 0.043));
    d = min(d, thermal_capsule(p, vec2<f32>(0.06, 0.05), vec2<f32>(0.07, 0.47), 0.053, 0.044));
    d = min(d, thermal_capsule(p, vec2<f32>(0.17, 0.02), vec2<f32>(0.22, 0.38), 0.050, 0.042));
    d = min(d, thermal_capsule(p, vec2<f32>(0.18, -0.20), vec2<f32>(0.40, 0.06), 0.062, 0.048));
    return d;
}

// The wall: x how hot its skin is.
@fragment
fn fs_thermal_skin(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let dt = clamp(l.extra.w, 0.0, 0.05);
    let e = 1.6 / l.res;
    let c = textureSampleLevel(t_sim3, s_linear, v.uv, 0.0);
    var around = textureSampleLevel(t_sim3, s_linear, v.uv + vec2<f32>(e.x, 0.0), 0.0).x + textureSampleLevel(t_sim3, s_linear, v.uv - vec2<f32>(e.x, 0.0), 0.0).x;
    around += textureSampleLevel(t_sim3, s_linear, v.uv + vec2<f32>(0.0, e.y), 0.0).x + textureSampleLevel(t_sim3, s_linear, v.uv - vec2<f32>(0.0, e.y), 0.0).x;
    var h = mix(c.x, around * 0.25, 1.0 - exp(-dt * 7.0));
    h *= exp(-dt * mix(0.75, 0.42, l.knobs.z));
    h = max(h - dt * 0.012, 0.0);
    let words = words_lod(v.uv, 1.5).a;
    h += (1.0 - h) * words * (1.0 - exp(-dt * 5.0));
    // Every few beats somebody's hand touches the wall, away from the words.
    let slot = floor(l.pace.y / 4.0);
    let in_slot = fract(l.pace.y / 4.0);
    let r = rand23(vec2<i32>(i32(slot), 31));
    let p = centred(v.uv);
    let side = select(-1.0, 1.0, r.x > 0.5);
    let hw = aspect() * 0.5;
    let at = vec2<f32>(side * hw * (0.60 + 0.16 * r.y), 0.02 + 0.34 * (r.z - 0.35));
    var q = turn(p - at, (r.y - 0.5) * 0.9 - side * 0.2) / 0.36;
    q.x *= side;
    let press = smoothstep(0.0, 0.03, in_slot) * smoothstep(0.17, 0.12, in_slot) * step(0.5, r.z + 0.35);
    if press > 0.0 {
        let d = thermal_hand(q);
        let skin = smoothstep(0.012, -0.05, d) * (0.62 + 0.38 * noise2(q * 9.0));
        let off = step(0.05, max(max(l.text_box.x - v.uv.x, v.uv.x - l.text_box.z), 0.05 + 0.0 * v.uv.y));
        h += max(0.85 * skin - h, 0.0) * press * off * (1.0 - exp(-dt * 11.0));
    }
    return vec4<f32>(h, 0.0, 0.0, 1.0);
}

// --- colours --- //

fn thermal_ramp(x: f32, a: vec3<f32>, b: vec3<f32>, c: vec3<f32>, d: vec3<f32>, e: vec3<f32>, f: vec3<f32>) -> vec3<f32> {
    let k = sat(x) * 5.0;
    var o = mix(a, b, sat(k));
    o = mix(o, c, sat(k - 1.0));
    o = mix(o, d, sat(k - 2.0));
    o = mix(o, e, sat(k - 3.0));
    return mix(o, f, sat(k - 4.0));
}

// A temperature as light. Above 1 the detector is flooded.
fn thermal_colour(x: f32, kind: i32) -> vec3<f32> {
    let over = max(x - 1.0, 0.0);
    var c: vec3<f32>;
    if kind == 1 {
        c = vec3<f32>(pow(sat(x), 2.1)) * vec3<f32>(0.96, 1.0, 0.99) * 1.5 + 0.0015;
    } else if kind == 2 {
        c = vec3<f32>(pow(1.0 - sat(x), 1.9)) * vec3<f32>(0.97, 1.0, 0.99) * 0.62 + 0.0015;
        return c;
    } else if kind == 3 {
        c = thermal_ramp(x, vec3<f32>(0.0, 0.0, 0.03), vec3<f32>(0.0, 0.015, 0.55), vec3<f32>(0.0, 0.42, 0.30), vec3<f32>(0.55, 0.75, 0.0), vec3<f32>(1.25, 0.10, 0.02), vec3<f32>(2.0, 1.75, 1.8));
    } else if kind == 4 {
        let a = lamp(0);
        let b = lamp(1);
        c = thermal_ramp(x, vec3<f32>(0.001), lamp(3) * 0.035, mix(lamp(3), b, 0.5) * 0.20, b * 0.65, mix(a, vec3<f32>(1.0), 0.18) * 1.2, vec3<f32>(2.0));
    } else if kind == 5 {
        // The hook's own film: black, blood, white.
        c = thermal_ramp(x, vec3<f32>(0.001, 0.0, 0.0), vec3<f32>(0.035, 0.0, 0.001), vec3<f32>(0.24, 0.001, 0.003), vec3<f32>(0.95, 0.012, 0.012), vec3<f32>(1.5, 0.42, 0.28), vec3<f32>(2.1, 2.0, 1.95));
    } else {
        c = thermal_ramp(x, vec3<f32>(0.0006, 0.0003, 0.003), vec3<f32>(0.020, 0.001, 0.13), vec3<f32>(0.25, 0.004, 0.30), vec3<f32>(0.90, 0.075, 0.035), vec3<f32>(1.45, 0.62, 0.015), vec3<f32>(2.0, 1.85, 1.30));
    }
    return c * (1.0 + 1.6 * over) + vec3<f32>(over * 0.5);
}

// --- the camera's print --- //

fn thermal_glyph(p: vec2<f32>, bits: u32) -> f32 {
    // 3 x 5 cells, p in 0..1 from the top left.
    if p.x < 0.0 || p.x >= 1.0 || p.y < 0.0 || p.y >= 1.0 {
        return 0.0;
    }
    let i = u32(floor(p.y * 5.0)) * 3u + u32(floor(p.x * 3.0));
    return f32((bits >> (14u - i)) & 1u);
}

fn thermal_digit(n: i32) -> u32 {
    switch n {
        case 0: { return 31599u; }
        case 1: { return 11415u; }
        case 2: { return 29671u; }
        case 3: { return 29647u; }
        case 4: { return 23497u; }
        case 5: { return 31183u; }
        case 6: { return 31215u; }
        case 7: { return 29257u; }
        case 8: { return 31727u; }
        case 9: { return 31695u; }
        // Minus, degree mark, dot, colon, N, W.
        case 10: { return 448u; }
        case 11: { return 10880u; }
        case 12: { return 2u; }
        case 13: { return 1040u; }
        case 14: { return 24429u; }
        default: { return 0u; }
    }
}

// `count` digits of a whole number, right aligned at `at`, letters `size` tall.
fn thermal_number(p: vec2<f32>, at: vec2<f32>, size: f32, value: i32, count: i32) -> f32 {
    let q = vec2<f32>((at.x - p.x) / (size * 0.78), (at.y - p.y) / size);
    if q.x < 0.0 || q.x >= f32(count) || q.y < 0.0 || q.y >= 1.0 {
        return 0.0;
    }
    let i = i32(floor(q.x));
    var n = value;
    for (var k = 0; k < 6; k++) {
        if k < i {
            n = n / 10;
        }
    }
    return thermal_glyph(vec2<f32>((1.0 - fract(q.x)) * 1.3 - 0.15, q.y), thermal_digit(n % 10));
}

fn thermal_box(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let e = pixel() * 0.6;
    return smoothstep(a.x - e, a.x + e, p.x) * smoothstep(b.x + e, b.x - e, p.x) * smoothstep(a.y - e, a.y + e, p.y) * smoothstep(b.y + e, b.y - e, p.y);
}

fn thermal_print(p: vec2<f32>, w: ThermalView) -> f32 {
    let l = b_layer[0];
    let hx = aspect() * 0.5;
    let t = 0.0011;
    var o = 0.0;
    // Corners of the field of view.
    let q = abs(p) - vec2<f32>(hx - 0.045, 0.455);
    o = max(o, thermal_box(q, vec2<f32>(-0.07, -t), vec2<f32>(0.0, t)));
    o = max(o, thermal_box(q, vec2<f32>(-t, -0.05), vec2<f32>(t, 0.0)));
    // The cross, following the subject; it steps back while there are words.
    let c = p - (w.at + vec2<f32>(0.0, 0.03)) * 0.8;
    let room = 1.0 - 0.85 * l.extra.y;
    let ac = abs(c);
    var x = thermal_box(ac, vec2<f32>(0.03, -t), vec2<f32>(0.085, t)) + thermal_box(ac, vec2<f32>(-t, 0.03), vec2<f32>(t, 0.085));
    let track = 0.17 + 0.05 * exp(-l.cut.y * 3.0) + 0.006 * l.beat;
    let cc = ac - vec2<f32>(track);
    x += thermal_box(cc, vec2<f32>(-0.035, -t), vec2<f32>(0.0, t)) + thermal_box(cc, vec2<f32>(-t, -0.035), vec2<f32>(t, 0.0));
    o = max(o, x * room);
    // Readings.
    let deg = 300 + i32(80.0 * l.energy + 40.0 * l.bass);
    let s = 0.022;
    let top = 0.435;
    o = max(o, thermal_number(p, vec2<f32>(-hx + 0.115, top), s, deg / 10, 2));
    o = max(o, thermal_glyph(vec2<f32>((p.x + hx - 0.116) / (s * 0.5), (top - p.y) / s), thermal_digit(12)));
    o = max(o, thermal_number(p, vec2<f32>(-hx + 0.138, top), s, deg % 10, 1));
    o = max(o, thermal_glyph(vec2<f32>((p.x + hx - 0.142) / (s * 0.6), (top - p.y) / s), thermal_digit(11)));
    let secs = i32(l.time);
    o = max(o, thermal_number(p, vec2<f32>(-hx + 0.095, -0.418), s, secs / 60, 2));
    o = max(o, thermal_glyph(vec2<f32>((p.x + hx - 0.0965) / (s * 0.55), (-0.418 - p.y) / s), thermal_digit(13)));
    o = max(o, thermal_number(p, vec2<f32>(-hx + 0.138, -0.418), s, secs % 60, 2));
    // Zoom, as a small ladder at the bottom right.
    let z = p - vec2<f32>(hx - 0.21, -0.43);
    o = max(o, thermal_box(z, vec2<f32>(0.0, -t), vec2<f32>(0.14, t)));
    o = max(o, thermal_box(z, vec2<f32>((w.tall - 1.0) * 0.12, -0.007), vec2<f32>((w.tall - 1.0) * 0.12 + 0.005, 0.007)));
    return o;
}

// --- the picture --- //

// Everything on the wall and in front of it but the words, as a temperature.
fn thermal_wall(uv: vec2<f32>, w: ThermalView, cell: f32) -> f32 {
    let l = b_layer[0];
    let p = centred(uv);
    // Hot air bends what is behind it.
    let e = vec2<f32>(0.006 / aspect(), 0.006);
    let a0 = textureSampleLevel(t_sim2, s_linear, uv, 0.0).x;
    let ax = textureSampleLevel(t_sim2, s_linear, uv + vec2<f32>(e.x, 0.0), 0.0).x - a0;
    let ay = textureSampleLevel(t_sim2, s_linear, uv + vec2<f32>(0.0, e.y), 0.0).x - a0;
    let q = p + vec2<f32>(ax, -ay) * 0.035;
    let at = thermal_onto(q, w);
    // Out of focus while the lens moves.
    let m = 0.0015 + 0.022 * w.miss;
    var b = thermal_body(at) * 0.36;
    b += (thermal_body(at + vec2<f32>(m, m * 0.4)) + thermal_body(at + vec2<f32>(-m * 0.4, m)) + thermal_body(at - vec2<f32>(m, m * 0.4)) + thermal_body(at - vec2<f32>(-m * 0.4, m))) * 0.16;
    // Relief: warm things bulge towards the lens.
    let r = 0.007;
    let slope = thermal_body(at + vec2<f32>(r, r)).x - thermal_body(at - vec2<f32>(r, r)).x;
    let bt = b.x + 0.32 * slope * b.y;
    // The cold wall: slabs with leaking joints, a warm pipe across it.
    let g = turn(q - w.at * 0.6, -w.roll) / (0.6 + 0.3 * w.tall);
    let slab = abs(fract(g * vec2<f32>(1.35, 1.9) + 0.25) - 0.5);
    let id = rand23(vec2<i32>(floor(g * vec2<f32>(1.35, 1.9) + 0.25)));
    let joint = max(smoothstep(0.492, 0.499, slab.x), smoothstep(0.490, 0.498, slab.y));
    var t = 0.085 + 0.035 * id.x + 0.05 * fbm(g * 3.0, 3) + 0.045 * joint;
    let pipe = abs(g.y - 0.30 - 0.012 * smoothstep(0.0, 0.04, abs(fract(g.x * 0.9) - 0.5) - 0.44));
    t += (0.16 * smoothstep(0.018, 0.004, pipe) + 0.07 * exp(-pipe * 26.0)) * (1.0 - 0.8 * b.y);
    t += bt * (0.80 + 0.10 * l.bass);
    // Marks on the wall, then the air in front of everything.
    let skin = textureSampleLevel(t_sim3, s_linear, uv, 0.0).x;
    t = max(t, skin * 0.74) + 0.18 * min(skin, t);
    let air = smoothstep(0.02, 1.0, a0);
    t += air * (0.42 + 0.2 * l.knobs.z) * (1.0 - 0.45 * sat(t));
    return t;
}

@fragment
fn fs_thermal(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let w = thermal_view();
    let p = centred(v.uv);
    // The detector: a coarser grid than the screen.
    let cell = 1.0 / 420.0;
    let grid = floor(p / cell);
    let own = (grid + 0.5) * cell;
    // A little of the grid shows, most of it is interpolated away.
    let uv = uncentred(mix(p, own, 0.55));
    var t = 0.0;
    let fy = w.floor_y;
    let q = centred(uv);
    if q.y > fy {
        t = thermal_wall(uv, w, cell);
        t *= 1.0 - 0.45 * smoothstep(0.05, 0.0, q.y - fy);
    } else {
        // The floor is polished enough to mirror heat, softer the nearer it is.
        let deep = fy - q.y;
        var sum = 0.0;
        for (var i = 0; i < 4; i++) {
            let o = f32(i) - 1.5;
            let at = vec2<f32>(q.x + 0.05 * deep * o, fy + deep * (1.25 + 0.22 * o));
            let h = thermal_wall(uncentred(at), w, cell);
            sum += h + 0.8 * words_lod(uncentred(at), 3.0 + deep * 6.0).a;
        }
        t = 0.07 + sum * 0.25 * 0.52 * exp(-deep * 2.2) + 0.03 * noise2(vec2<f32>(q.x * 5.0 / (deep + 0.25), 2.0 / (deep + 0.06)));
    }
    // Hands' warm breath on the lens: one slow cloud in the breaks.
    // Automatic gain: the range closes on the beat and everything runs hotter.
    let hook = l.cut.w;
    let push = 1.0 + 0.10 * l.beat + 0.10 * hook + 0.22 * l.knobs.z + 0.10 * l.bass * hook;
    t = (t - 0.045) * 1.06 * push;
    // The words: solid hot metal, sharp. The gain digs a cold moat around them so they always stand clear.
    let tw = sat(words_at(v.uv).a * 1.8);
    let near = words_lod(v.uv, 2.5).a;
    let wide = sat(max(words_lod(v.uv, 4.5).a, words_lod(v.uv, 5.5).a) * 1.5);
    let moat = sat(luma(halo_at(v.uv)) * 2.2);
    let mid = (l.text_box.xy + l.text_box.zw) * 0.5;
    let half = max((l.text_box.zw - l.text_box.xy) * 0.5, vec2<f32>(0.02));
    let out = length(max(abs(v.uv - mid) - half * 0.9, vec2<f32>(0.0)) * vec2<f32>(aspect(), 1.0));
    let field = smoothstep(0.24, 0.0, out) * l.extra.y * (1.0 - 0.18 * l.cut.w);
    let calm = max(max(wide, moat), field);
    // Under the words the range is squeezed: shapes stay, but only in the cold half of the palette.
    // In the hook only the words may burn white: the rest of the picture stops a step below.
    let top = mix(1.4, 0.66, l.extra.y * hook);
    t = select(t, top - 0.12 + 0.12 * (1.0 - exp(-(t - top + 0.12) / 0.12)), t > top - 0.12);
    t = mix(t, 0.36 * (1.0 - exp(-t * 1.35)) + 0.02, calm);
    let rise = smoothstep(0.03, 0.85, textureSampleLevel(t_sim2, s_linear, uv, 0.0).x);
    t += calm * rise * (0.20 + 0.10 * l.knobs.z) * step(fy, q.y);
    t += near * 0.20 * (1.0 - tw) * (0.8 + 0.4 * l.beat);
    let flow = fbm(p * 9.0 + vec2<f32>(0.0, -l.time * 0.35), 3) - 0.5;
    let core = words_lod(v.uv, 3.0).a;
    let metal = 0.80 + 0.17 * core + 0.42 * flow + 0.12 * hook + 0.10 * l.beat + 0.15 * l.knobs.z;
    t = mix(t, metal, tw);
    // Sensor noise, stripes of the columns, bad pixels.
    let frame = i32(floor(l.time * 24.0));
    let n = rand2(vec2<i32>(grid) + vec2<i32>(frame * 37, frame * 91)) - 0.5;
    let column = rand2(vec2<i32>(i32(grid.x), 5)) - 0.5;
    let row = rand2(vec2<i32>(i32(grid.y), 77 + frame / 3)) - 0.5;
    t += (n * 0.045 + column * 0.020 + row * 0.010) * (1.0 - 0.7 * tw);
    var kind = i32(l.knobs.x + 0.5);
    if hook > 0.5 && i32(l.cut.x) % 2 == 1 {
        // The hook flips the palette on every other shot.
        if kind == 0 {
            kind = 5;
        } else if kind == 1 {
            kind = 2;
        } else if kind == 2 {
            kind = 1;
        }
    }
    var c = thermal_colour(t, kind);
    if l.knobs.y < 0.5 {
        let ink = thermal_print(p, w);
        // The scale on the right, in the palette itself.
        let hx = aspect() * 0.5;
        let s = p - vec2<f32>(hx - 0.075, 0.0);
        if abs(s.x) < 0.011 && abs(s.y) < 0.19 {
            c = vec3<f32>(0.6);
            if abs(s.x) < 0.0095 && abs(s.y) < 0.1885 {
                c = min(thermal_colour((s.y + 0.1885) / 0.377, kind), vec3<f32>(1.2)) * 0.8;
            }
        }
        let dark = kind == 2;
        c = mix(c, select(vec3<f32>(0.85), vec3<f32>(0.0), dark), ink * 0.85);
    }
    return vec4<f32>(c, 0.0);
}
