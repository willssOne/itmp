// MARBLE: a slab in a museum at night. The front of the slab is z = 0, measured in slab units (one unit about the
// height of the frame). The cover is a bas-relief sunk into it; its height comes from the picture. The stone's cracks are a
// fixed map (cells and their edges); drums open them outwards from where they strike, gold runs in hot and sets. In the hook
// the same cells come apart.
//
// t_sim4 is one wide sheet, worked out once: 0..700 the cover's relief, 700..2100 the cracks, 2100..3500 the stone.

const marble_W: f32 = 3500.0;
const marble_HALF: vec2<f32> = vec2<f32>(1.3, 0.65);      // the part of the plane the maps cover
const marble_EDGE: vec4<f32> = vec4<f32>(-1.05, -0.50, 0.90, 0.475);   // the slab: left, bottom, right, top
const marble_PIC: vec2<f32> = vec2<f32>(0.505, 0.02);
const marble_PICR: f32 = 0.305;
const marble_REACH: i32 = 14;

// --- state --- //
// 0: the last strike: beat number, seconds since, place. 1: the one before. 2: how far apart the slab is, hook seconds, shot, 1 = new shot.

fn marble_state(i: i32) -> vec4<f32> {
    return textureSampleLevel(t_flow, s_linear, vec2<f32>((f32(i) + 0.5) / 8.0, 0.5), 0.0);
}

@fragment
fn fs_marble_state(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let i = i32(v.uv.x * 8.0);
    let dt = min(l.extra.w, 0.1);
    let first = l.extra.x < 2.0;
    if i < 2 {
        let a = marble_state(0);
        if first {
            return vec4<f32>(l.hit.x, 50.0, 0.0, 0.0);
        }
        let gap = select(2.0, 1.0, l.knobs.z > 0.5);
        if l.hit.x >= a.x + gap || l.hit.x < a.x {
            if i == 1 {
                return vec4<f32>(a.x, a.y + dt, a.zw);
            }
            // strikes land around the words and the relief, never in the same place twice
            let r = rand23(vec2<i32>(i32(l.hit.x), 17));
            let turn_ = l.hit.x * 2.39996 + r.x;
            let at = vec2<f32>(0.05 + cos(turn_) * (0.55 + 0.30 * r.y), sin(turn_) * (0.28 + 0.14 * r.z));
            return vec4<f32>(l.hit.x, 0.0, at);
        }
        let s = marble_state(i);
        return vec4<f32>(s.x, s.y + dt, s.zw);
    }
    if i == 2 {
        if first {
            return vec4<f32>(0.0, 0.0, l.cut.x, 1.0);
        }
        var s = marble_state(2);
        let on = l.cut.w > 0.45 && l.knobs.z < 1.5;
        s.y = select(0.0, s.y + dt, on);
        // thrown open, then drifting in slow motion; closes when the hook is over
        let goal = select(0.0, 0.62 + 0.38 * (1.0 - exp(-s.y * 0.35)), on);
        let rate = select(2.4, 5.0, on);
        s.x += (goal - s.x) * (1.0 - exp(-dt * rate));
        s.w = select(0.0, 1.0, abs(l.cut.x - s.z) > 0.5);
        s.z = l.cut.x;
        return s;
    }
    return vec4<f32>(0.0);
}

fn marble_in(p: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(p.x, -p.y) / marble_HALF * 0.5 + 0.5;
}

fn marble_out(uv: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(uv.x - 0.5, 0.5 - uv.y) * 2.0 * marble_HALF;
}

// Seconds since a crack opened here (0 = still whole).
@fragment
fn fs_marble_heat(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let p = marble_out(v.uv);
    let s = marble_state(2);
    var age = dye_at(v.uv).x;
    let rough = fbm(p * 5.0 + l.cut.x * 3.7, 3);
    if s.w > 0.5 || l.extra.x < 2.0 {
        // a new place on the stone: some old, long set repairs
        let old = smoothstep(0.02, 0.0, abs(p.y - 0.30 * sin(p.x * 1.7 + l.cut.x * 2.1) + (rough - 0.5) * 0.7) - 0.05 - 0.4 * step(0.5, l.knobs.z));
        age = select(0.0, 9.0, old > 0.5);
    }
    if l.knobs.z > 1.5 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    if age > 0.0 {
        age = min(age + l.extra.w, 60.0);
    } else {
        for (var i = 0; i < 2; i++) {
            let k = marble_state(i);
            let r = (0.24 + 0.22 * l.energy + 0.35 * l.cut.w) * (1.0 - exp(-k.y * 5.0)) * step(k.y, 3.0);
            let d = length((p - k.zw) * vec2<f32>(0.8, 1.25)) + (rough - 0.5) * 0.45;
            if d < r {
                age = 0.001 + l.extra.w;
            }
        }
    }
    // the warmth spreads into the stone around, without an edge
    let e = 2.5 / l.res;
    let warm = max(exp(-max(age - 0.3, 0.0) * 0.75), select(0.0, 0.6, l.knobs.y > 1.5)) * smoothstep(0.0, 0.3, age);
    let round_ = 0.25 * (dye_at(v.uv + vec2<f32>(e.x, 0.0)).y + dye_at(v.uv - vec2<f32>(e.x, 0.0)).y + dye_at(v.uv + vec2<f32>(0.0, e.y)).y + dye_at(v.uv - vec2<f32>(0.0, e.y)).y);
    return vec4<f32>(age, mix(round_, warm, 0.07), 0.0, 1.0);
}

// --- the letters' distance field, half resolution --- //

fn marble_cov(t: vec2<i32>) -> f32 {
    return words_lod((vec2<f32>(t) + 0.5) / b_layer[0].res, 1.0).a;
}

@fragment
fn fs_marble_h(v: Full) -> @location(0) vec4<f32> {
    let t = vec2<i32>(v.position.xy);
    let me = marble_cov(t);
    let b = b_layer[0].text_box;
    let inside = me > 0.5;
    var d = f32(marble_REACH);
    var a = me;
    var c = me;
    for (var k = 1; k <= marble_REACH; k++) {
        let na = marble_cov(t + vec2<i32>(k, 0));
        let nb = marble_cov(t - vec2<i32>(k, 0));
        if (na > 0.5) != inside {
            d = min(d, f32(k) - 1.0 + (0.5 - a) / (na - a));
        }
        if (nb > 0.5) != inside {
            d = min(d, f32(k) - 1.0 + (0.5 - c) / (nb - c));
        }
        if d < f32(k) {
            break;
        }
        a = na;
        c = nb;
    }
    return vec4<f32>(d, me, 0.0, 1.0);
}

fn marble_row(t: vec2<i32>) -> vec2<f32> {
    return textureSampleLevel(t_sim2, s_linear, (vec2<f32>(t) + 0.5) / b_layer[0].res, 0.0).xy;
}

@fragment
fn fs_marble_d(v: Full) -> @location(0) vec4<f32> {
    let t = vec2<i32>(v.position.xy);
    let me = marble_row(t);
    let inside = me.y > 0.5;
    var d = me.x;
    for (var way = -1; way <= 1; way += 2) {
        var last = me.y;
        for (var k = 1; k <= marble_REACH; k++) {
            if f32(k) - 1.0 > d {
                break;
            }
            let o = marble_row(t + vec2<i32>(0, k * way));
            if (o.y > 0.5) != inside {
                d = min(d, f32(k) - 1.0 + (0.5 - last) / (o.y - last));
                break;
            }
            d = min(d, length(vec2<f32>(f32(k), o.x)));
            last = o.y;
        }
    }
    return vec4<f32>(select(-d, d, inside) / b_layer[0].res.y, me.y, 0.0, 1.0);
}

// Distance into the letters at a place on screen, in frame heights; negative outside.
fn marble_dist(uv: vec2<f32>) -> f32 {
    return textureSampleLevel(t_sim3, s_linear, uv, 0.0).x;
}

// --- the sheet --- //

fn marble_tone(uv: vec2<f32>) -> f32 {
    return pow(luma(quick_image(clamp(uv, vec2<f32>(0.002), vec2<f32>(0.998)))) + 0.0005, 0.42);
}

// Distance to the nearest edge between cells and the cell's middle.
fn marble_cells(p: vec2<f32>, salt: i32) -> vec4<f32> {
    let n = floor(p);
    let f = p - n;
    var best = 9.0;
    var mr = vec2<f32>(0.0);
    var mg = vec2<f32>(0.0);
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let g = vec2<f32>(f32(i), f32(j));
            let o = rand23(vec2<i32>(n + g) + vec2<i32>(salt, salt * 3)).xy * 0.84 + 0.08;
            let r = g + o - f;
            let d = dot(r, r);
            if d < best {
                best = d;
                mr = r;
                mg = g;
            }
        }
    }
    var edge = 9.0;
    var pair = 0.0;
    for (var j = -2; j <= 2; j++) {
        for (var i = -2; i <= 2; i++) {
            let g = mg + vec2<f32>(f32(i), f32(j));
            let o = rand23(vec2<i32>(n + g) + vec2<i32>(salt, salt * 3)).xy * 0.84 + 0.08;
            let r = g + o - f;
            if dot(mr - r, mr - r) > 0.00001 {
                let d = dot(0.5 * (mr + r), normalize(r - mr));
                if d < edge {
                    edge = d;
                    let both = 2.0 * n + mg + g;
                    pair = rand2(vec2<i32>(both) + vec2<i32>(salt * 7, 5));
                }
            }
        }
    }
    return vec4<f32>(edge, pair, p + mr);
}

fn marble_warp(p: vec2<f32>) -> vec2<f32> {
    return p + (vec2<f32>(fbm(p * 5.0, 4), fbm(p * 5.0 + 31.0, 4)) - 0.5) * 0.12 + (vec2<f32>(noise2(p * 42.0), noise2(p * 42.0 + 9.0)) - 0.5) * 0.010;
}

@fragment
fn fs_marble_carve(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let was = textureSampleLevel(t_sim4, s_linear, v.uv, 0.0);
    let x = v.uv.x * marble_W;
    let done = was.x > 0.0 && l.extra.x > 1.5;
    if x < 700.0 {
        // the cover's relief, renewed a sixteenth at a time so that a new cover is carved as it comes in
        let at = vec2<i32>(v.position.xy);
        if done && ((at.x + at.y * 5) & 15) != (i32(l.extra.x) & 15) {
            return was;
        }
        let uv = vec2<f32>(x / 700.0, v.uv.y);
        var wide = 0.0;
        var sq = 0.0;
        var near = 0.0;
        var tight = 0.0;
        for (var i = 0; i < 28; i++) {
            let a = f32(i) * 2.39996;
            let r = sqrt((f32(i) + 0.5) / 28.0);
            let o = vec2<f32>(cos(a), sin(a)) * r;
            let t = marble_tone(uv + o * 0.085);
            wide += t;
            sq += t * t;
            near += marble_tone(uv + o * 0.018);
            tight += marble_tone(uv + o * 0.0045);
        }
        wide /= 28.0;
        sq /= 28.0;
        near /= 28.0;
        tight /= 28.0;
        let fine = marble_tone(uv);
        let spread = sqrt(max(sq - wide * wide, 0.0));
        let form = (near - wide) / (spread + 0.07);
        let detail = (tight - near) / (spread + 0.06);
        let h = 0.5 + 0.21 * form / (1.0 + 0.35 * abs(form)) + 0.10 * detail / (1.0 + abs(detail)) + 0.20 * (wide - 0.4);
        return vec4<f32>(clamp(h, 0.01, 1.0), form, fine, 1.0);
    }
    if done {
        return was;
    }
    if x < 2100.0 {
        let p = marble_out(vec2<f32>((x - 700.0) / 1400.0, v.uv.y));
        let q = marble_warp(p);
        let big = marble_cells(q * 2.9, 11);
        let small = marble_cells(q * 7.5 + 3.0, 23);
        let hair = small.x / 7.5 + step(0.40, small.y) * 0.5;
        return vec4<f32>(max(big.x / 2.9, 0.00002), hair, big.zw / 2.9);
    }
    // the stone
    let p = marble_out(vec2<f32>((x - 2100.0) / 1400.0, v.uv.y));
    let w = p + (vec2<f32>(fbm(p * 2.3 + 5.0, 5), fbm(p * 2.3 + 40.0, 5)) - 0.5) * 0.62;
    let r1 = 1.0 - abs(fbm(turn(w, 0.65) * vec2<f32>(1.5, 3.6), 5) * 2.0 - 1.0);
    let r2 = 1.0 - abs(fbm(turn(w, 0.50) * vec2<f32>(3.5, 8.0) + 20.0, 5) * 2.0 - 1.0);
    let broad = smoothstep(0.80, 1.0, r1) * (0.4 + 0.6 * fbm(p * 7.0, 3));
    let thin = smoothstep(0.945, 1.0, r1) * 0.8 + smoothstep(0.955, 1.0, r2) * 0.6 * smoothstep(0.35, 0.65, fbm(p * 2.0 + 9.0, 2));
    let cloud = fbm(w * 3.0, 5);
    // the black stone's net: long flat cells, some of their joints swollen into patches
    let nq = (p + (vec2<f32>(fbm(p * 9.0, 4), fbm(p * 9.0 + 17.0, 4)) - 0.5) * 0.15) * vec2<f32>(6.0, 13.0);
    let net = marble_cells(nq, 41);
    let swell = smoothstep(0.52, 0.74, fbm(p * vec2<f32>(2.2, 3.8) + 3.0, 4));
    let line = smoothstep(0.035 + 0.30 * swell * noise2(nq * 0.7), 0.0, net.x) * (0.25 + 0.75 * swell) + 0.5 * smoothstep(0.020, 0.0, abs(fbm(turn(p, 1.2) * vec2<f32>(1.2, 5.0) + 60.0, 5) - 0.5)) * smoothstep(0.4, 0.6, noise2(p * 3.0));
    return vec4<f32>(broad + 0.01, thin, cloud, line);
}

fn marble_sheet(x: f32, y: f32, lo: f32, hi: f32) -> vec4<f32> {
    return textureSampleLevel(t_sim4, s_linear, vec2<f32>(clamp(x, lo + 0.5, hi - 0.5) / marble_W, clamp(y, 0.0008, 0.9992)), 0.0);
}

// Edge distance and hairline distance, smooth.
fn marble_crack(p: vec2<f32>) -> vec2<f32> {
    let uv = marble_in(p);
    return marble_sheet(700.0 + uv.x * 1400.0, uv.y, 700.0, 2100.0).xy;
}

// The middle of the piece at p (taken from the nearest texel: middles must not be mixed).
fn marble_piece(p: vec2<f32>) -> vec2<f32> {
    let uv = marble_in(p);
    return marble_sheet(floor(700.0 + uv.x * 1400.0) + 0.5, (floor(uv.y * 700.0) + 0.5) / 700.0, 700.0, 2100.0).zw;
}

fn marble_stone(p: vec2<f32>) -> vec4<f32> {
    let uv = marble_in(p);
    return marble_sheet(2100.0 + uv.x * 1400.0, uv.y, 2100.0, 3500.0);
}

fn marble_relief(u: vec2<f32>) -> vec4<f32> {
    return marble_sheet((u.x * 0.5 + 0.5) * 700.0, 0.5 - u.y * 0.5, 0.0, 700.0);
}

// --- colours --- //

struct marble_Look {
    gold: vec3<f32>,
    deep: vec3<f32>,
    hot: vec3<f32>,
    lamp_: vec3<f32>,
    to: vec3<f32>,
    apart: f32,
    hook: f32,
}

fn marble_look() -> marble_Look {
    let l = b_layer[0];
    var o: marble_Look;
    o.gold = vec3<f32>(1.0, 0.61, 0.17);
    o.deep = vec3<f32>(0.16, 0.050, 0.006);
    o.hot = vec3<f32>(1.0, 0.29, 0.032);
    if l.knobs.y > 1.5 {
        o.gold = vec3<f32>(1.0, 0.58, 0.18);
        o.deep = vec3<f32>(0.40, 0.09, 0.01);
        o.hot = vec3<f32>(1.0, 0.33, 0.045);
    } else if l.knobs.y > 0.5 {
        o.gold = vec3<f32>(0.90, 0.94, 1.0);
        o.deep = vec3<f32>(0.05, 0.06, 0.08);
        o.hot = vec3<f32>(0.62, 0.80, 1.0);
    }
    o.lamp_ = vec3<f32>(1.0, 0.94, 0.85);
    // one lamp, high on the left, wandering slowly along its rail
    let a = 0.35 * sin(l.time * 0.17 + l.cut.x * 1.7);
    o.to = normalize(vec3<f32>(-0.86 + 0.25 * a, 0.52 + 0.45 * a, 0.40));
    o.apart = marble_state(2).x;
    o.hook = smoothstep(0.0, 1.0, l.cut.w);
    return o;
}

// The hall as polished metal sees it: long bright skylights, warm walls, a dark floor.
fn marble_hall(d: vec3<f32>, drift: f32, blur: f32) -> f32 {
    let a = d.x * 1.15 + d.y * 0.75 + drift;
    var e = 0.10 + 0.42 * smoothstep(-0.8, 0.9, d.y);
    e += 1.9 * smoothstep(0.20 + blur, 0.02 - blur * 0.2, abs(a - 0.34)) * (1.0 - 0.45 * sat(blur * 3.0));
    e += 1.2 * smoothstep(0.07, 0.02, abs(a - 0.66)) * (1.0 - sat(blur * 5.0));
    e += 1.1 * smoothstep(0.26 + blur, 0.04, abs(a + 0.62));
    return e;
}

fn marble_metal(n: vec3<f32>, rd: vec3<f32>, k: marble_Look, drift: f32, blur: f32) -> vec3<f32> {
    let r = reflect(rd, n);
    let e = marble_hall(r, drift, blur);
    let spec = pow(max(dot(r, k.to), 0.0), 24.0) * 3.0;
    return mix(k.deep, k.gold, sat(e * 0.95)) * (0.16 + e) + mix(k.gold, vec3<f32>(1.0), 0.5) * spec;
}

struct marble_Cam {
    eye: vec3<f32>,
    look: vec3<f32>,
    lens: f32,
    roll: f32,
}

fn marble_cam(k: marble_Look) -> marble_Cam {
    let l = b_layer[0];
    var c: marble_Cam;
    let t = l.cut.y;
    let ease = 1.0 - exp(-t * 0.15);
    let shot = i32(l.cut.x) % 3;
    c.lens = 1.9;
    if shot == 0 {
        c.eye = vec3<f32>(mix(0.42, 0.30, ease), 0.06, 2.10);
        c.look = vec3<f32>(0.04, 0.0, 0.0);
    } else if shot == 1 {
        c.eye = vec3<f32>(mix(-0.50, -0.36, ease), -0.16, 1.98);
        c.look = vec3<f32>(0.02, 0.0, 0.0);
        c.roll = 0.012;
    } else {
        c.eye = vec3<f32>(mix(0.62, 0.72, ease), 0.20, mix(1.96, 1.84, ease));
        c.look = vec3<f32>(0.10, -0.01, 0.0);
        c.roll = -0.015;
    }
    let f = smoothstep(0.25, 1.0, l.focus) * (1.0 - l.extra.z);
    c.eye = mix(c.eye, vec3<f32>(0.46 + 0.42 * sin(t * 0.16 + 2.2), -0.10 + 0.06 * sin(t * 0.21), 1.42), f);
    c.look = mix(c.look, vec3<f32>(0.40, 0.0, 0.0), f);
    let h = k.hook;
    c.eye = mix(c.eye, vec3<f32>(c.eye.x * 0.55, c.eye.y * 0.6, 2.15 - 0.12 * ease), h);
    c.look = mix(c.look, vec3<f32>(0.0, 0.0, 0.0), h);
    c.roll *= 1.0 - f;
    return c;
}

// Slab place -> the words' texture.
fn marble_words_uv(p: vec2<f32>, c: marble_Cam) -> vec2<f32> {
    return uncentred((p - c.look.xy) * c.lens / length(c.eye - c.look));
}

// Outside distance of the slab's broken outline.
fn marble_outline(p: vec2<f32>) -> f32 {
    let mid = (marble_EDGE.xy + marble_EDGE.zw) * 0.5;
    let half_ = (marble_EDGE.zw - marble_EDGE.xy) * 0.5;
    let q = abs(p - mid) - half_;
    var d = max(q.x, q.y);
    // a corner lost long ago, and bruised edges
    let n = fbm(p * 7.0, 4) - 0.5;
    d = max(d, dot(p - vec2<f32>(0.80, 0.415), normalize(vec2<f32>(0.75, 0.66))) + n * 0.13);
    return d + smoothstep(0.05, 0.0, abs(d)) * (n * 0.022 + max(noise2(p * 31.0) - 0.62, 0.0) * 0.03);
}

// Height of the carved front.
fn marble_height(p: vec2<f32>) -> f32 {
    let u = (p - marble_PIC) / marble_PICR;
    let m = max(abs(u.x), abs(u.y));
    if m > 1.12 {
        return 0.0;
    }
    if m > 1.0 {
        // a rounded moulding around the panel
        let k = (m - 1.0) / 0.12;
        return 0.010 * sin(k * PI) - 0.012 * smoothstep(0.35, 0.0, k);
    }
    return (marble_relief(u).x - 0.72) * 0.052 * smoothstep(1.0, 0.96, m) - 0.012 * smoothstep(0.96, 1.0, m);
}

fn marble_colour(p: vec2<f32>) -> vec3<f32> {
    let l = b_layer[0];
    let s = marble_stone(p);
    let kind = i32(l.knobs.x + 0.5);
    if kind == 1 {
        let vein = mix(vec3<f32>(0.62, 0.36, 0.14), vec3<f32>(0.72, 0.68, 0.60), smoothstep(0.42, 0.60, s.z));
        return mix(vec3<f32>(0.022, 0.023, 0.028) * (0.6 + 0.9 * s.z), vein, sat(s.w) * 0.85);
    }
    if kind == 2 {
        let base = mix(vec3<f32>(0.010, 0.060, 0.038), vec3<f32>(0.040, 0.190, 0.115), smoothstep(0.3, 0.7, s.z));
        return mix(base, vec3<f32>(0.52, 0.70, 0.56), sat(s.w * 0.45 + s.y * 0.55));
    }
    if kind == 3 {
        var c = paint(0);
        for (var i = 1; i < 4; i++) {
            c = select(c, paint(i), max(paint(i).r, max(paint(i).g, paint(i).b)) - min(paint(i).r, min(paint(i).g, paint(i).b)) > max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b)));
        }
        c = vivid(c, 1.15);
        c = c / max(max(c.r, max(c.g, c.b)), 0.02) * 0.42 + 0.02;
        c *= 0.45 + 1.0 * s.z;
        return mix(mix(c, c * 0.25, sat(s.x) * 0.8), vec3<f32>(0.85), sat(s.y) * 0.6);
    }
    let base = mix(vec3<f32>(0.74, 0.735, 0.72), vec3<f32>(0.90, 0.885, 0.85), smoothstep(0.32, 0.62, s.z));
    return mix(base, vec3<f32>(0.23, 0.245, 0.27), sat(s.x * 0.55 + s.y * 0.75));
}

// The hall behind the slab.
fn marble_far(ro: vec3<f32>, rd: vec3<f32>, k: marble_Look) -> vec3<f32> {
    let l = b_layer[0];
    var c = vec3<f32>(0.004, 0.0045, 0.006);
    var d = rd;
    var o = ro;
    var gloss = 1.0;
    let floor_ = -0.56;
    let tf = (floor_ - ro.y) / rd.y;
    if rd.y < 0.0 && tf < 6.0 {
        o = ro + rd * tf;
        d = vec3<f32>(rd.x, -rd.y, rd.z);
        gloss = 0.35;
    }
    // columns with a lamp at the foot of each, out of focus
    let t = (-3.4 - o.z) / d.z;
    let p = o + d * t;
    let x = p.x / 0.95 + 0.25;
    let f = abs(fract(x) - 0.5);
    let col = smoothstep(0.34, 0.06, f);
    let up = p.y + 0.56;
    let glow = exp(-max(up, 0.0) * 1.1) * (0.4 + 0.6 * rand1(floor(x) + 90.0));
    let round = 0.35 + 0.65 * smoothstep(0.2, -0.16, fract(x) - 0.5);
    c += k.lamp_ * vec3<f32>(1.0, 0.72, 0.45) * col * glow * round * 0.55 * gloss;
    c += vec3<f32>(0.10, 0.12, 0.17) * (1.0 - col) * 0.16 * exp(-abs(up - 1.0)) * gloss;
    return c;
}

// Chips blown off the slab, hanging and turning in the light.
fn marble_chips(p: vec2<f32>, k: marble_Look, b: f32, quiet: f32) -> vec4<f32> {
    let l = b_layer[0];
    let t = marble_state(2).y;
    var c = vec4<f32>(0.0);
    for (var i = 0; i < 2; i++) {
        let far = f32(i);
        let out = 0.55 + 0.75 * (1.0 - exp(-t * 2.2)) + t * (0.035 + 0.05 * far);
        let q = p / out * (5.2 - 1.2 * far) + far * 9.3;
        let n = floor(q);
        let r = rand23(vec2<i32>(n) + vec2<i32>(i * 57, 9));
        if r.x > 0.42 {
            continue;
        }
        let f = q - n - 0.5 - (r.yz - 0.5) * 0.5;
        let a = r.y * TAU + t * (0.5 + 1.2 * r.z) * sign(r.z - 0.5);
        let u = turn(f, a);
        let size = (0.035 + 0.075 * r.y * r.y) * smoothstep(0.0, 0.3, b);
        let squash = 0.45 + 0.55 * abs(cos(t * (0.4 + r.x) + r.y * 6.0));
        let w = vec2<f32>(u.x, u.y / squash);
        var d = max(dot(w, vec2<f32>(0.0, 1.0)), max(dot(w, vec2<f32>(0.90, -0.42)), dot(w, vec2<f32>(-0.75, -0.62)))) - size;
        d = max(d, dot(w, normalize(vec2<f32>(0.6, 0.9))) - size * 0.8);
        let soft = 0.007;
        let cover = smoothstep(soft, -soft, d);
        // two broken faces, one towards the light
        let ridge = dot(w, vec2<f32>(0.5, -0.86)) + 0.1 * size;
        let warm = sat(0.5 - 0.5 * dot(normalize(p + 0.001), normalize(turn(vec2<f32>(0.5, -0.86) * sign(ridge), -a))));
        let col = marble_colour(p * 0.3) * (k.lamp_ * (0.03 + 0.10 * r.z) + k.hot * warm * warm * 1.6 * squash);
        c = mix(c, vec4<f32>(col, 1.0), cover * mix(1.0, 0.0, quiet));
    }
    return vec4<f32>(c.rgb / max(c.a, 0.001), c.a);
}

@fragment
fn fs_marble(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let k = marble_look();
    let cam = marble_cam(k);
    let sp = centred(v.uv);
    let ro = cam.eye;
    let rd = ray(sp, cam.eye, cam.look, cam.roll, cam.lens);
    let noise = jitter(v.position.xy);
    let side = rd.xy / max(-rd.z, 0.05);
    let p = ro.xy + side * ro.z;
    let px = pixel() * length(cam.eye - cam.look) / cam.lens;
    let wuv = marble_words_uv(p, cam);
    let b = k.apart;

    // --- which piece, and where on it --- //
    let grow = 0.13 * b;
    let m = p / (1.0 + grow);
    let mid = marble_piece(m);
    let r = rand23(vec2<i32>(floor(mid * 700.0)));
    let slow = l.cut.y * 0.012;
    let shift = mid * grow + (r.xy - 0.5) * (0.030 + slow * 0.4) * b;
    let q = p - shift;
    let cr = marble_crack(q);
    var solid = 1.0;
    if b > 0.004 {
        solid = step(length(marble_piece(q) - mid), 0.02) * smoothstep(0.0, 0.0022, cr.x);
    }
    let out = marble_outline(q);
    solid *= smoothstep(px, -px, out);

    // the letters keep a dark, quiet stone around them
    let t = l.text_box;
    let away = max(max(t.x - wuv.x, wuv.x - t.z), max(t.y - wuv.y, wuv.y - t.w));
    let quiet = (1.0 - smoothstep(-0.05, 0.12, away)) * step(0.02, t.z - t.x) * l.extra.y;

    // --- behind and between --- //
    var c = marble_far(ro, rd, k);
    let pulse = 0.75 + 0.35 * l.beat + 0.2 * l.bass;
    if b > 0.004 {
        // the light that pushes the stone apart
        let far = length(p * vec2<f32>(0.75, 1.1));
        let fire = 0.65 + 0.7 * fbm(p * 3.0 + vec2<f32>(0.0, -l.time * 0.25), 3);
        let core = mix(k.hot * vec3<f32>(1.0, 0.72, 0.6), mix(k.hot, k.gold, 0.45), smoothstep(0.75, 0.05, far));
        let within = mix(0.22, 1.0, smoothstep(0.03, -0.03, marble_outline(m)));
        let heart = exp(-marble_crack(m).x / (0.004 + 0.030 * grow / 0.13 * 0.5));
        c += core * within * (exp(-far * far * 2.6) + 0.05) * (0.9 + 9.0 * heart * heart) * fire * pulse * b * mix(1.0, 0.42, quiet);
    }

    // --- broken sides of the stone, seen into the depth --- //
    if solid < 0.99 {
        for (var i = 1; i <= 6; i++) {
            let z = (f32(i) - 1.0 + noise) * 0.024;
            let pz = p + side * z;
            var qz = pz;
            var inside = 1.0;
            if b > 0.004 {
                let mz = marble_piece(pz / (1.0 + grow));
                let rz = rand23(vec2<i32>(floor(mz * 700.0)));
                qz = pz - mz * grow - (rz.xy - 0.5) * (0.030 + slow * 0.4) * b;
                inside = step(length(marble_piece(qz) - mz), 0.02);
            }
            if inside > 0.5 && marble_outline(qz) < 0.0 {
                let rock = 0.35 + 0.9 * fbm(vec2<f32>(qz.x * 30.0 + qz.y * 30.0, z * 60.0), 3);
                let stone = marble_colour(qz) * rock;
                let deep = z / 0.15;
                let face = 0.10 + 0.25 * step(out, 0.2) * max(k.to.y, 0.0);
                var w = stone * k.lamp_ * face * (1.0 - quiet * 0.6);
                w += k.hot * (0.25 + 0.75 * stone) * b * pulse * (0.25 + 2.2 * deep * deep) * mix(1.0, 0.35, quiet);
                c = w;
                break;
            }
        }
    }

    // --- the front --- //
    if solid > 0.0 {
        let e = 0.0011;
        let h = marble_height(q);
        let g = vec2<f32>(marble_height(q + vec2<f32>(e, 0.0)) - marble_height(q - vec2<f32>(e, 0.0)), marble_height(q + vec2<f32>(0.0, e)) - marble_height(q - vec2<f32>(0.0, e))) / (2.0 * e);
        let u = (q - marble_PIC) / marble_PICR;
        let mm = max(abs(u.x), abs(u.y));
        let carved = smoothstep(1.0, 0.97, mm);
        var stone = marble_colour(q);
        let rel = marble_relief(u);
        // dark stones turn pale where the chisel has been
        if l.knobs.x > 0.5 && l.knobs.x < 2.5 {
            let honed = select(vec3<f32>(0.15, 0.30, 0.22), vec3<f32>(0.26, 0.26, 0.275), l.knobs.x < 1.5);
            stone = mix(stone, honed, carved * (0.45 + 0.5 * smoothstep(0.1, 0.8, rel.z)));
        }
        // tooth chisel in the sunk ground, a fine skin everywhere
        let ground = carved * smoothstep(0.52, 0.34, rel.x);
        let tq = turn(q, 0.7 + 0.25 * (noise2(q * 6.0) - 0.5));
        let tooth = sin(tq.x * 620.0 + 3.0 * noise2(q * 30.0)) * (0.4 + 0.6 * noise2(tq * vec2<f32>(20.0, 60.0)));
        let skin = vec2<f32>(noise2(q * 260.0), noise2(q * 260.0 + 50.0)) - 0.5;
        var slope = g + turn(vec2<f32>(tooth, 0.0), -0.7) * 0.10 * ground + skin * (0.05 + 0.07 * carved);
        // pieces lean as they float
        let lean = (r.xy - 0.5) * 1.5 * b;
        // broken rim: a small bevel along open edges
        let open = b * smoothstep(0.012, 0.0, cr.x);
        let n = normalize(vec3<f32>(-slope + lean, 1.0));
        // light: raking, with the shadows of the carving
        var shade = 1.0;
        if carved > 0.0 {
            let dir = k.to.xy / k.to.z;
            for (var i = 1; i <= 9; i++) {
                let z = (f32(i) - 0.5 + noise) * 0.0032;
                let hh = marble_height(q + dir * z * 1.15);
                shade = min(shade, 1.0 - sat((hh - h - z) * 260.0));
            }
        }
        let spot = p - vec2<f32>(0.42, 0.05);
        let pool = 0.05 + 0.95 * exp(-dot(spot, spot) * vec2<f32>(2.1, 2.1).x);
        let nl = dot(n, k.to);
        // light goes into marble and comes out again a little further: soft, warm ends to shadows
        let wrap = vec3<f32>(0.10, 0.065, 0.045);
        let lit = max((vec3<f32>(nl) + wrap) / (1.0 + wrap), vec3<f32>(0.0)) * mix(wrap * 1.3, vec3<f32>(1.0), shade);
        let patina = mix(1.0, mix(0.20, 1.10, smoothstep(0.08, 0.80, rel.z)) * mix(0.70, 1.0, smoothstep(0.25, 0.55, rel.x)), carved);
        let dim = pool * mix(1.0, mix(0.08, 0.24, k.hook), quiet) * mix(1.0, 0.46, k.hook);
        var s = stone * patina * (lit * k.lamp_ * 2.7 * dim + vec3<f32>(0.020, 0.024, 0.034) * (0.5 + 0.5 * n.y));
        // polish
        let rr = reflect(rd, n);
        let fres = 0.035 + 0.5 * pow(1.0 - max(dot(-rd, n), 0.0), 5.0);
        let sheen = pow(max(dot(rr, k.to), 0.0), 40.0) * 0.9 * shade + marble_hall(rr, 0.1 * sin(l.time * 0.1), 0.15) * fres;
        s += k.lamp_ * sheen * (1.0 - 0.7 * carved) * mix(0.55, 0.10, quiet) * (0.25 + 0.75 * pool);

        // cracks: dark for an instant, then full of running gold that cools
        let burn = dye_at(marble_in(q));
        let age = burn.x;
        let opened = smoothstep(0.0, 0.12, age);
        let filled = smoothstep(0.08, 0.40, age);
        let heat = filled * exp(-max(age - 0.3, 0.0) * 0.75) * step(0.0005, age);
        let glowing = max(heat, select(0.0, 0.55 + 0.25 * l.bass, l.knobs.y > 1.5) * filled);
        let wide = (0.0030 + 0.0022 * noise2(q * 14.0)) * opened * (1.0 - 0.6 * carved);
        let thin = 0.0013 * opened * (1.0 - 0.5 * carved);
        let d = min(cr.x / max(wide, 0.0001), cr.y / max(thin, 0.0001));
        let aa = px / max(wide, 0.0008);
        let line = (1.0 - smoothstep(1.0 - aa * 0.5, 1.0 + aa, d)) * step(0.0005, age) * (1.0 - sat(b * 3.0));
        let near = cr.x;
        s += (stone * 0.8 + 0.2) * k.hot * burn.y * (exp(-cr.x * 42.0) * 0.55 + exp(-cr.x * 150.0) * 1.1) * mix(1.0, 0.30, quiet) * (1.0 - sat(b * 2.0));
        s += stone * k.hot * glowing * exp(-cr.y * 260.0) * 0.6 * opened * mix(1.0, 0.4, quiet) * (1.0 - sat(b * 2.0));
        if line > 0.0 {
            let ce = 0.0016;
            let cg = vec2<f32>(marble_crack(q + vec2<f32>(ce, 0.0)).x - cr.x, marble_crack(q + vec2<f32>(0.0, ce)).x - cr.x) / ce;
            let cn = normalize(vec3<f32>(-cg * 0.75 * sat(d) + skin * 0.35, 1.0));
            var gold = marble_metal(cn, rd, k, 0.25 * sin(l.time * 0.23) + q.x, 0.0) * (0.25 + 0.75 * pool) * mix(0.9, 0.55, quiet);
            let flow_ = 0.7 + 0.6 * noise2(q * 38.0 - vec2<f32>(0.0, l.time * 0.7));
            gold += mix(k.hot, k.gold, heat * 0.5) * glowing * flow_ * mix(5.0, 1.8, quiet);
            s = mix(s * (1.0 - 0.7 * line), gold, line * filled);
        }
        // the light behind shines through thin stone at the broken rims
        s += (stone * 0.7 + 0.3) * k.hot * b * pulse * (exp(-cr.x * 75.0) * 1.1 + exp(-cr.x * 16.0) * 0.05) * mix(1.0, 0.40, quiet);
        s += k.lamp_ * open * 0.10 * pool;
        // worn outer edge of the slab
        let rim = smoothstep(0.012, 0.0, -out);
        s = mix(s, stone * k.lamp_ * (0.10 + 0.5 * max(-k.to.x, 0.0) * step(q.x, 0.0) + 0.45 * k.to.y * step(0.3, q.y)) * pool, rim * 0.7);
        c = mix(c, s, solid);
    }

    // --- rays and dust in the lamp's beam --- //
    if b > 0.01 {
        var rays = 0.0;
        for (var i = 0; i < 6; i++) {
            let o = p * (1.0 - (f32(i) + noise) / 6.0 * 0.42);
            let mz = marble_piece(o / (1.0 + grow));
            rays += 1.0 - smoothstep(0.0, 0.020, marble_crack(o - mz * grow).x);
        }
        c += k.hot * rays / 6.0 * 0.26 * b * pulse * mix(1.0, 0.25, quiet);
    }
    let beam = sp - vec2<f32>(0.25, 0.1);
    let along = dot(beam, normalize(vec2<f32>(0.80, -0.55)));
    let across = dot(beam, normalize(vec2<f32>(0.55, 0.80)));
    let shaft = exp(-across * across / (0.030 + 0.05 * (along + 1.0) * (along + 1.0))) * smoothstep(0.9, -0.9, along);
    c += k.lamp_ * shaft * 0.018 * (0.6 + 0.6 * fbm(sp * 2.2 + vec2<f32>(l.time * 0.03, -l.time * 0.02), 3)) * (1.0 - 0.5 * quiet);
    let dust = motes(sp, l.travel * 0.25, 9.0, 0.045, 0.35) + 0.6 * motes(sp + 3.0, l.travel * 0.2, 19.0, 0.05, 0.25);
    c += mix(k.lamp_, k.hot * 2.0, b) * dust * (0.10 + 1.2 * shaft) * 0.22 * (1.0 - quiet);

    if b > 0.02 {
        let chips = marble_chips(p, k, b, quiet);
        c = mix(c, chips.rgb, chips.a);
    }

    // --- the letters: cast metal, standing on the stone --- //
    let ld = marble_dist(wuv);
    let size = mix(0.0085, 0.0105, k.hook);
    if ld > -0.034 && l.extra.y > 0.01 {
        let near = words_lod(wuv, 2.2).a;
        // contact shadow and the shadow thrown away from the lamp
        let cast_ = words_lod(wuv + vec2<f32>(k.to.x * 0.010 / aspect(), -k.to.y * 0.016), 2.0).a;
        c *= 1.0 - mix(0.80, 0.92, k.hook) * max(cast_, near * 0.85);
        let cov = words_at(wuv);
        if cov.a > 0.002 {
            let ee = 2.6 / l.res.y;
            let as_ = aspect();
            let ex = vec2<f32>(ee / as_, 0.0);
            let ey = vec2<f32>(0.0, ee);
            let c0 = marble_dist(wuv - ex - ey);
            let c1 = marble_dist(wuv + ex - ey);
            let c2 = marble_dist(wuv - ex + ey);
            let c3 = marble_dist(wuv + ex + ey);
            let gx = (c1 + c3 - c0 - c2 + 2.0 * (marble_dist(wuv + ex) - marble_dist(wuv - ex))) * 0.25;
            let gy = (c0 + c1 - c2 - c3 + 2.0 * (marble_dist(wuv - ey) - marble_dist(wuv + ey))) * 0.25;
            let gr = vec2<f32>(gx, gy) / (2.0 * ee);
            let slim = 1.0 - smoothstep(0.45, 0.85, near);
            let z = sat((ld * 2.0 + (c0 + c1 + c2 + c3) * 0.5) * 0.25 / mix(size, 0.0035, slim));
            let bevel = (1.0 - z) * (1.0 + z) * 1.25;
            let hand = vec2<f32>(fbm(p * 11.0, 3), fbm(p * 11.0 + 30.0, 3)) - 0.5;
            let n = normalize(vec3<f32>(-gr * bevel + hand * mix(0.10, 0.20, z) + marble_skin(p), 1.0));
            let drift = 0.32 * sin(l.time * 0.31) + p.x * 0.55 - 0.35 * p.y + 0.10 * l.beat;
            var gold = marble_metal(n, rd, k, drift, 0.42 * smoothstep(0.7, 1.0, z));
            // the face is never darker than a lit page
            let face = max(smoothstep(0.35, 1.0, z), 0.8 * slim);
            gold = max(gold, k.gold * mix(0.12, 0.88, face));
            gold *= 1.45 + 0.45 * k.hook;
            if l.knobs.y > 1.5 {
                gold = mix(vec3<f32>(1.0, 0.42, 0.08) * 1.6, vec3<f32>(1.0, 0.78, 0.42) * 2.6, face) * (0.85 + 0.25 * fbm(p * 14.0 + vec2<f32>(0.0, l.time * 0.3), 3));
            }
            c = mix(c, gold, cov.a);
        }
    }
    return vec4<f32>(c, 1.0);
}

fn marble_skin(p: vec2<f32>) -> vec2<f32> {
    return (vec2<f32>(noise2(p * 170.0), noise2(p * 170.0 + 50.0)) - 0.5) * 0.025;
}
