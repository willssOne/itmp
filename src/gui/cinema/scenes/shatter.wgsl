// SHATTER: a printed pane that breaks into real pieces (they share their corners, so they fit back together).
const shatter_SPOKES: i32 = 18;
const shatter_RINGS: i32 = 8;
const shatter_COUNT: i32 = 144;
const shatter_HIT: vec2<f32> = vec2<f32>(0.05, 0.04);
const shatter_HALF: f32 = 0.53;
const shatter_THICK: f32 = 0.014;

struct shatter_Cam {
    eye: vec3<f32>,
    right: vec3<f32>,
    up: vec3<f32>,
    fwd: vec3<f32>,
    lens: f32,
    at: vec2<f32>,
}

struct shatter_Piece {
    a: vec2<f32>,
    b: vec2<f32>,
    c: vec2<f32>,
    d: vec2<f32>,
    mid: vec2<f32>,
    pos: vec3<f32>,
    m: mat3x3<f32>,
    h: vec3<f32>,
}

fn shatter_memo(i: i32) -> vec4<f32> {
    return textureSampleLevel(t_flow, s_linear, vec2<f32>((f32(i) + 0.5) / 4.0, 0.5), 0.0);
}

// How far the burst is (0 = whole, 1 = wide open) and how far the cracks reach.
fn shatter_state() -> vec2<f32> {
    let m = shatter_memo(0);
    return vec2<f32>(m.x + m.y / 256.0, m.z);
}

fn shatter_wild() -> f32 {
    let l = b_layer[0];
    let free = l.focus * (1.0 - l.extra.z) * step(l.knobs.z, 0.5);
    return max(l.cut.w, smoothstep(0.35, 0.7, free));
}

@fragment
fn fs_shatter_clock(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let i = i32(floor(v.uv.x * 4.0));
    let m = shatter_memo(0);
    let k = shatter_memo(1);
    let dt = min(l.extra.w, 0.05);
    var x = m.x + m.y / 256.0;
    var crack = m.z;
    var goal = k.w;
    var jolt = k.y;
    let cut = l.cut.x % 512.0;
    let beat = l.hit.x % 512.0;
    let turned = abs(cut - m.w) > 0.5;
    let struck = abs(beat - k.x) > 0.5 && l.hit.x > 0.5;
    let wild = shatter_wild() > 0.5;
    if struck {
        jolt = 1.0;
    }
    jolt *= exp(-dt * 3.2);
    var fly = k.z;
    if wild {
        if turned && x > 0.75 {
            x = 0.10;
        }
        goal = 3.0;
        var rate = 3.4 * exp(-x * 4.2) + 0.035 + 0.30 * l.beat * l.beat / (1.0 + x * x);
        // Time holds its breath on a fresh word.
        rate *= mix(1.0, 0.45, exp(-l.hit.z * 5.0) * step(0.3, x));
        if l.knobs.y > 1.5 {
            rate = rate * 1.8 + 0.25;
        }
        // In the breaks it hangs half open, so the cover still reads across the pieces.
        let most = mix(0.13, 0.98, l.cut.w);
        if x > most {
            rate = mix(rate * 0.06, (most - x) * 2.2, smoothstep(0.0, 0.12, x - most));
        }
        if l.knobs.y > 0.5 && l.knobs.y < 1.5 {
            rate = (mix(0.15, 0.55, l.cut.w) - x) * 7.0;
        }
        x += rate * dt;
        fly = 0.0;
    } else {
        // Backwards: slowly at first, then it snaps shut.
        fly = min(fly + dt * 3.0, 2.6);
        if x > 0.0 {
            goal = 0.55;
        }
        x = max(x - fly * dt * (0.25 + x), 0.0);
        if turned && x < 0.01 {
            goal = 0.22;
        }
        if struck {
            goal = min(goal + 0.11, 1.15);
        }
        if l.knobs.z > 0.5 {
            goal = min(goal, 0.0);
        }
    }
    crack += (goal - crack) * (1.0 - exp(-dt * select(3.0, 16.0, goal > crack)));
    if i == 0 {
        let hi = floor(x * 256.0) / 256.0;
        return vec4<f32>(hi, (x - hi) * 256.0, crack, cut);
    }
    return vec4<f32>(beat, jolt, fly, goal);
}

fn shatter_cam() -> shatter_Cam {
    let l = b_layer[0];
    let shot = i32(l.cut.x) % 3;
    let ease = 1.0 - exp(-l.cut.y * 0.16);
    var az = 0.62 - 0.22 * ease;
    var el = 0.10;
    var d = 2.95 - 0.15 * ease;
    if shot == 1 {
        az = -0.42 + 0.20 * ease;
        el = -0.20 + 0.06 * ease;
        d = 2.8;
    } else if shot == 2 {
        az = 0.30 - 0.34 * ease;
        el = 0.30 - 0.12 * ease;
        d = 2.85;
    }
    let big = l.cut.w * l.cut.w * (3.0 - 2.0 * l.cut.w);
    let free = l.focus;
    let calm = 1.0 - smoothstep(0.33, 0.37, l.pace.x);
    let hook = big * (1.0 - calm);
    az = mix(az, az * 0.75, hook);
    d = mix(d, 2.05 - 0.15 * ease, max(hook, free * 0.85 * (1.0 - l.extra.z)));
    let side = (1.0 - max(max(hook, free), l.extra.z));
    let tall = min(aspect() / 1.6, 1.0);
    d /= tall;
    let at = vec2<f32>(-0.255 * aspect() * side, 0.155 * l.extra.z);
    d = mix(d, d * 1.32, l.extra.z);
    let eye = vec3<f32>(sin(az) * cos(el), sin(el), cos(az) * cos(el)) * d;
    let f = -normalize(eye);
    let roll = 0.05 * sin(l.cut.x * 2.4);
    let r = normalize(cross(f, vec3<f32>(sin(roll), cos(roll), 0.0)));
    return shatter_Cam(eye, r, cross(r, f), f, 2.0, at);
}

fn shatter_corner(ring: i32, spoke0: i32) -> vec2<f32> {
    if ring == 0 {
        return shatter_HIT;
    }
    let spoke = spoke0 % shatter_SPOKES;
    let h = rand23(vec2<i32>(ring + 40, spoke * 7 + 3));
    let g = rand23(vec2<i32>(3, spoke + 900));
    let k = f32(ring);
    var r = 0.038 * k + 0.0128 * k * k;
    r *= 1.0 + 0.42 * (h.x - 0.5);
    if ring == shatter_RINGS {
        r = 1.6;
    }
    // One long spoke, a little bent, never evenly spaced.
    let a = (f32(spoke) + 0.95 * (g.x - 0.5) + 0.24 * (h.y - 0.5)) / f32(shatter_SPOKES) * TAU;
    return shatter_HIT + r * vec2<f32>(cos(a), sin(a));
}

fn shatter_piece(id: i32, x: f32, crack: f32) -> shatter_Piece {
    let ring = id / shatter_SPOKES;
    let spoke = id % shatter_SPOKES;
    var p: shatter_Piece;
    p.a = shatter_corner(ring, spoke);
    p.b = shatter_corner(ring + 1, spoke);
    p.c = shatter_corner(ring + 1, spoke + 1);
    p.d = shatter_corner(ring, spoke + 1);
    let lim = vec2<f32>(shatter_HALF);
    p.mid = 0.25 * (clamp(p.a, -lim, lim) + clamp(p.b, -lim, lim) + clamp(p.c, -lim, lim) + clamp(p.d, -lim, lim));
    p.h = rand23(vec2<i32>(id + 11, 77));
    let g = rand23(vec2<i32>(id + 500, 78));
    let away = p.mid - shatter_HIT;
    let far = length(away);
    let out = away / max(far, 0.001);
    let near = exp(-far * 3.6);
    var s = vec3<f32>(out * (0.20 + 0.42 * p.h.x * p.h.x + 0.24 * near) * vec2<f32>(1.55, 0.95), (0.12 + 0.95 * near) * (g.x * 1.35 - 0.35));
    s.y -= 0.05 * x;
    p.pos = vec3<f32>(p.mid, 0.0) + s * x;
    let tilt = 0.020 * (p.h.y - 0.5) * smoothstep(0.0, 0.1, crack - far);
    let turnby = tilt + x * (0.5 + 2.6 * g.y * (0.5 + near)) * select(-1.0, 1.0, g.z > 0.5);
    p.m = rot3(vec3<f32>(-out.y + 0.8 * (p.h.z - 0.5), out.x + 0.8 * (g.x - 0.5), 0.5 * (p.h.y - 0.5)) + 0.001, turnby);
    return p;
}

// Signed distance to a piece's outline; yz is the direction to its nearest edge.
fn shatter_outline(q: vec2<f32>, p: shatter_Piece) -> vec3<f32> {
    var v = array<vec2<f32>, 4>(p.a, p.b, p.c, p.d);
    var best = 1e9;
    var way = vec2<f32>(0.0, 1.0);
    var s = 1.0;
    var j = 3;
    for (var i = 0; i < 4; i++) {
        let e = v[j] - v[i];
        let w = q - v[i];
        let o = w - e * clamp(dot(w, e) / max(dot(e, e), 1e-9), 0.0, 1.0);
        let d2 = dot(o, o);
        if d2 < best {
            best = d2;
            way = o;
        }
        let up = q.y >= v[i].y;
        let below = q.y < v[j].y;
        let left = e.x * w.y > e.y * w.x;
        if (up && below && left) || (!up && !below && !left) {
            s = -s;
        }
        j = i;
    }
    let d = sqrt(best);
    var out = vec3<f32>(s * d, s * way / max(d, 1e-6));
    let b = abs(q) - vec2<f32>(shatter_HALF);
    let rim = max(b.x, b.y);
    if rim > out.x {
        out = vec3<f32>(rim, select(vec2<f32>(0.0, sign(q.y)), vec2<f32>(sign(q.x), 0.0), b.x > b.y));
    }
    return out;
}

fn shatter_blur(t: f32, cam: shatter_Cam) -> f32 {
    let focus = length(cam.eye);
    return abs(1.0 / max(t, 0.05) - 1.0 / focus) * 0.030 * t;
}

// The twelve pieces nearest the camera that may show in this tile.
fn shatter_tile(uv: vec2<f32>, part: i32) -> vec4<f32> {
    let st = shatter_state();
    let jolt = shatter_memo(1).y;
    let x = st.x + shatter_jolt(jolt);
    let cam = shatter_cam();
    let p = centred(uv) - cam.at;
    let rd = normalize(cam.fwd * cam.lens + cam.right * p.x + cam.up * p.y);
    let tile = 0.86 / b_layer[0].res.y;
    var ids = array<f32, 12>(-1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0);
    var ds = array<f32, 12>(1e9, 1e9, 1e9, 1e9, 1e9, 1e9, 1e9, 1e9, 1e9, 1e9, 1e9, 1e9);
    for (var id = 0; id < shatter_COUNT; id++) {
        let s = shatter_piece(id, x, st.y);
        let o = (cam.eye - s.pos) * s.m;
        let r = rd * s.m;
        // Nearest the ray comes to the piece's middle, against the piece's size.
        let far = length(o);
        let lim = vec2<f32>(shatter_HALF);
        let size = max(max(length(clamp(s.a, -lim, lim) - s.mid), length(clamp(s.b, -lim, lim) - s.mid)), max(length(clamp(s.c, -lim, lim) - s.mid), length(clamp(s.d, -lim, lim) - s.mid)));
        let tc = -dot(o, r);
        let extra = tile * far / cam.lens + shatter_blur(max(far - size, 0.12), cam) + shatter_THICK + 0.008;
        if tc < 0.15 || length(o + r * tc) > size * 1.45 + extra {
            continue;
        }
        let rz = select(-1.0, 1.0, r.z > 0.0) * max(abs(r.z), 0.08);
        let t = -o.z / rz;
        if abs(r.z) > 0.08 {
            let q = o.xy + r.xy * t + s.mid;
            if shatter_outline(q, s).x > (extra * 1.3) / max(abs(r.z), 0.08) {
                continue;
            }
        }
        var d = clamp(t, tc - size, tc + size);
        var who = f32(id);
        for (var k = 0; k < 12; k++) {
            if d < ds[k] {
                let dd = ds[k];
                let ii = ids[k];
                ds[k] = d;
                ids[k] = who;
                d = dd;
                who = ii;
            }
        }
    }
    return vec4<f32>(ids[part * 4], ids[part * 4 + 1], ids[part * 4 + 2], ids[part * 4 + 3]);
}

fn shatter_jolt(j: f32) -> f32 {
    let l = b_layer[0];
    return select(0.011, 0.0, l.knobs.z > 0.5) * j * j * (0.4 + 0.6 * l.dance.z);
}

@fragment
fn fs_shatter_near(v: Full) -> @location(0) vec4<f32> {
    return shatter_tile(v.uv, 0);
}

@fragment
fn fs_shatter_next(v: Full) -> @location(0) vec4<f32> {
    return shatter_tile(v.uv, 1);
}

@fragment
fn fs_shatter_last(v: Full) -> @location(0) vec4<f32> {
    return shatter_tile(v.uv, 2);
}

fn shatter_gel(i: i32) -> vec3<f32> {
    let c = vivid(paint(i), 1.25) + 0.003;
    return c / max(c.r, max(c.g, c.b));
}

fn shatter_soft(q: vec2<f32>, size: vec2<f32>, e: f32) -> f32 {
    let d = abs(q) - size;
    return smoothstep(e, -e, max(d.x, d.y));
}

// The studio around the glass: what it reflects.
fn shatter_room(d: vec3<f32>) -> vec3<f32> {
    var c = mix(vec3<f32>(0.004), shatter_gel(1) * 0.05, smoothstep(-0.6, 0.8, d.x));
    let a = d.xy / (abs(d.z) + 0.35);
    // A big window light up left, a tall strip on the right, a coloured one low.
    c += vec3<f32>(1.0, 0.98, 0.95) * 3.2 * shatter_soft(a - vec2<f32>(-0.95, 0.85), vec2<f32>(0.55, 0.34), 0.05);
    c += vec3<f32>(0.92, 0.96, 1.0) * 2.4 * shatter_soft(turn(a - vec2<f32>(1.15, 0.1), 0.12), vec2<f32>(0.10, 0.9), 0.03);
    c += shatter_gel(0) * 1.3 * shatter_soft(a - vec2<f32>(0.1, -1.25), vec2<f32>(0.9, 0.22), 0.10);
    return c;
}

// The black studio: one pool of gelled light on the far wall, and a polished floor that mirrors it and the pane.
fn shatter_wall(x: f32, cam: shatter_Cam, rd0: vec3<f32>) -> vec3<f32> {
    let l = b_layer[0];
    var rd = rd0;
    var o = cam.eye;
    var dim = 1.0;
    var pic = vec3<f32>(0.0);
    if rd.y < -0.001 {
        let t = (-0.62 - o.y) / rd.y;
        let hit = o + rd * t;
        if t > 0.0 && hit.z > -2.6 {
            let fres = 0.10 + 0.9 * pow(1.0 - abs(rd.y), 5.0);
            o = hit;
            rd = vec3<f32>(rd.x, -rd.y, rd.z);
            dim = fres * 0.9;
            let u = -o.z / rd.z;
            let q = (o + rd * u).xy;
            let off = 0.012 + 0.05 * u;
            if u > 0.0 && x < 0.3 {
                let m = max(abs(q.x), abs(q.y));
                pic = soft_at(vec2<f32>(q.x + 0.5, 0.5 - q.y)) * smoothstep(0.53 + off, 0.53 - off, m) * (1.0 - x / 0.3) * fres * 1.6;
            }
        }
    }
    let far = o + rd * ((-2.6 - o.z) / min(rd.z, -0.05));
    let mid = cam.eye + cam.fwd * ((-2.6 - cam.eye.z) / min(cam.fwd.z, -0.05));
    let q = far.xy - mid.xy - vec2<f32>(0.95 - 0.5 * cam.at.x, 0.45);
    let d = length(q * vec2<f32>(0.55, 0.9));
    let spot = exp(-d * d * 1.9);
    let flash = exp(-x * 7.0) * smoothstep(0.0, 0.04, x);
    let col = mix(shatter_gel(0), vec3<f32>(1.0), 0.15);
    return pic + col * dim * spot * spot * (0.12 + 0.04 * l.bass + 0.5 * flash) + 0.0015;
}

// Glitter hanging in the light, carried outwards by the burst.
fn shatter_dust(p: vec2<f32>, x: f32, st: f32) -> vec3<f32> {
    let l = b_layer[0];
    var c = vec3<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let k = f32(i);
        let q = (p - vec2<f32>(0.04, 0.03)) / (0.35 + x * (0.8 + 0.45 * k)) * (7.0 + 5.0 * k) + k * 13.7;
        let id = vec2<i32>(floor(q)) + i * 97;
        let r = rand23(id);
        let size = (0.05 + 0.10 * r.z * r.z) * select(1.0, 2.4, i == 0);
        // Splinters, not snow: slivers that turn and flash.
        let w = turn(fract(q) - 0.25 - 0.5 * r.xy, r.y * 40.0 + (x * 3.0 + l.time * 0.25) * (r.x - 0.5) * 4.0);
        let e = max(abs(w.x) + 0.5 * abs(w.y), abs(w.y) * 3.4 + 0.3 * w.x);
        let wink = pow(0.5 + 0.5 * sin(l.time * (0.8 + 2.0 * r.x) + x * 14.0 + r.y * 40.0), 6.0);
        c += smoothstep(size, size * 0.3, e) * step(r.z, 0.50) * (0.05 + 2.8 * wink) * select(1.0, 0.16, i == 0) * mix(vec3<f32>(1.0), shatter_gel(i32(r.x * 3.0)), 0.35);
    }
    return c * st;
}

fn shatter_print(q: vec2<f32>, blur: f32) -> vec3<f32> {
    let uv = vec2<f32>(q.x + 0.5, 0.5 - q.y);
    if blur > 0.012 {
        return mix(quick_image(uv), soft_at(uv), smoothstep(0.012, 0.03, blur));
    }
    return image_at(uv);
}

@fragment
fn fs_shatter(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let st = shatter_state();
    let x = st.x + shatter_jolt(shatter_memo(1).y);
    let cam = shatter_cam();
    let p = centred(v.uv);
    let ps = p - cam.at;
    let rd = normalize(cam.fwd * cam.lens + cam.right * ps.x + cam.up * ps.y);
    // The tile pass's real size, however the frame's was rounded.
    let grid = vec2<f32>(textureDimensions(t_dye));
    let tile = (floor(v.uv * grid) + 0.5) / grid;
    let ia = textureSampleLevel(t_dye, s_linear, tile, 0.0);
    let ib = textureSampleLevel(t_sim2, s_linear, tile, 0.0);
    let ic = textureSampleLevel(t_sim3, s_linear, tile, 0.0);
    let kind = l.knobs.x;
    let loose = smoothstep(0.0, 0.10, x);
    let sun = normalize(vec3<f32>(-0.55, 0.62, 0.56));
    var c = vec3<f32>(0.0);
    var open = 1.0;
    var bend = vec2<f32>(0.0);
    for (var i = 0; i < 12; i++) {
        var id = -1.0;
        if i < 4 {
            id = ia[i];
        } else if i < 8 {
            id = ib[i - 4];
        } else {
            id = ic[i - 8];
        }
        if id < -0.5 || open < 0.01 {
            break;
        }
        let s = shatter_piece(i32(id + 0.5), x, st.y);
        let o = (cam.eye - s.pos) * s.m;
        let r = rd * s.m;
        let face = select(-1.0, 1.0, r.z < 0.0);
        let rz = max(abs(r.z), 0.02);
        let tf = (abs(o.z) - 0.5 * shatter_THICK) / rz;
        let tb = (abs(o.z) + 0.5 * shatter_THICK) / rz;
        if tb < 0.12 {
            continue;
        }
        let qf = o.xy + r.xy * tf + s.mid;
        let qb = o.xy + r.xy * tb + s.mid;
        // Glass never breaks along a ruler; the same wander on both sides keeps the pieces fitting.
        let wander = 0.016 * (vec2<f32>(noise2(qf * 9.0), noise2(qf * 9.0 + 31.0)) - 0.5) + 0.004 * (vec2<f32>(noise2(qf * 47.0), noise2(qf * 47.0 + 17.0)) - 0.5);
        let df = shatter_outline(qf + wander * (1.0 - smoothstep(0.49, 0.53, max(abs(qf.x), abs(qf.y)))), s);
        let db = shatter_outline(qb + wander * (1.0 - smoothstep(0.49, 0.53, max(abs(qb.x), abs(qb.y)))), s);
        let blur = shatter_blur(tf, cam);
        let aa = (0.75 * pixel() * tf / cam.lens + blur) / mix(1.0, max(rz, 0.2), 0.7);
        let grow = aa * (1.0 - loose);
        let on_f = smoothstep(aa, -aa, df.x - grow);
        let on_b = smoothstep(aa, -aa, db.x - grow);
        // In the whole pane the sides of a crack lie hidden under the print.
        let on = max(on_f, on_b * smoothstep(0.004, 0.07, x));
        if on < 0.003 {
            continue;
        }
        let reach = length(qf - shatter_HIT);
        let broke = max(smoothstep(0.0, 0.03, st.y * (0.55 + 0.7 * s.h.x) - reach), loose);
        var n = s.m * vec3<f32>(0.0, 0.0, face);
        // Float glass is never quite flat.
        n = normalize(n + 0.010 * vec3<f32>(noise2(qf * 5.0) - 0.5, noise2(qf * 5.0 + 9.0) - 0.5, 0.0));
        let back = reflect(rd, n);
        let fres = 0.045 + 0.955 * pow(1.0 - sat(-dot(rd, n)), 5.0);
        let room = shatter_room(back);
        let lit = 0.40 + 1.25 * sat(dot(n, sun)) + 0.15 * l.beat;
        let inside = max(abs(qf.x), abs(qf.y));
        let printed = smoothstep(0.5015, 0.4985, inside);
        var col = room * fres;
        var hide = 0.10;
        if kind < 0.5 {
            let pic = shatter_print(qf, blur);
            col += (pic * lit * select(0.32, 1.0, face > 0.0) + 0.004) * printed;
            col += room * 0.05;
            hide = mix(0.12, 0.965, printed);
        } else if kind < 1.5 {
            let pic = shatter_print(qf, blur);
            col += pic * lit * 0.40 * printed + vec3<f32>(0.012, 0.034, 0.027) + room * 0.08;
            hide = mix(0.10, 0.12 + 0.25 * sat(luma(pic) * 2.5), printed);
        } else if kind < 2.5 {
            // Silvered: the room, and the cover lit up behind the camera.
            let e = back.xy / (abs(back.z) + 0.1);
            let seen = shatter_soft(e, vec2<f32>(0.85), 0.01) * step(0.0, back.z);
            let sky = mix(shatter_gel(1) * 0.05, vec3<f32>(0.42, 0.45, 0.48), smoothstep(-0.5, 0.9, back.y + 0.35 * back.x));
            col = room * 0.9 + mix(sky, shatter_print(e * vec2<f32>(-0.588, 0.588), blur) * 1.1, seen);
            hide = 1.0;
        } else {
            let pic = shatter_print(qf, blur);
            col = room * (fres * 1.6 + 0.07) + pic * lit * 0.20 * printed + 0.002;
            hide = 0.985;
        }
        // Edges: a ground bevel that catches the lamps, and the green of the glass seen through its side.
        let wn = s.m * vec3<f32>(df.yz, 0.55 * face);
        let glint = pow(sat(dot(normalize(wn), sun)), 3.0) + 0.8 * pow(sat(dot(normalize(wn), normalize(vec3<f32>(0.9, -0.1, 0.4)))), 5.0);
        // Fans of fine cracks run on through some of the pieces.
        let ray0 = qf - shatter_HIT;
        let ang = atan2(ray0.y, ray0.x) / TAU;
        let fan = ang * 84.0 + 1.3 * (noise2(vec2<f32>(ang * 40.0 + 60.0, reach * 5.0)) - 0.5);
        let fd = abs(fract(fan) - 0.5) / 84.0 * TAU * reach;
        let some = step(0.52, s.h.z) * step(rand1(floor(fan) + 300.0), 0.7) * smoothstep(0.035, 0.07, reach);
        let thin = some * smoothstep(0.0005 + aa, 0.0, fd) * broke * printed;
        let wide = mix(0.0014, 0.0030, loose) + blur;
        let line = smoothstep(wide + aa, 0.0, -df.x) * on_f;
        let tint = mix(vec3<f32>(0.62, 1.0, 0.90), shatter_gel(0), 0.35);
        let chip = smoothstep(0.42, 0.62, noise2(qf * 390.0) * noise2(qf * 230.0 + 5.0)) * smoothstep(0.009, 0.0, -df.x) * smoothstep(0.42, 0.0, reach) * (1.0 - loose);
        let sharp = 0.0045 / (0.0045 + blur);
        let edge = tint * (0.03 + 3.4 * glint) * sharp;
        // Unmoved cracks are thin and dark with a bright lip; in the air whole edges light up.
        let hair = smoothstep(0.0012 + aa, 0.0, -df.x);
        col = mix(col, col * 0.12, hair * broke * (1.0 - loose));
        col = mix(col, col * 0.3 + tint * 0.10 * step(0.5, fract(fan)), thin * 0.75);
        col += edge * line * broke * mix(0.34, 1.0, loose) * mix(pow(noise2(qf * 17.0), 2.0) * 3.0, 0.7 + 0.6 * noise2(qf * 17.0), loose) + vec3<f32>(2.2) * chip * broke;
        let side_n = normalize(s.m * vec3<f32>(db.yz, 0.0));
        let ribs = 0.6 + 0.8 * noise2(vec2<f32>(dot(qb, vec2<f32>(-db.z, db.y)) * 90.0, 3.0));
        let side = tint * (0.05 + 1.5 * pow(sat(dot(side_n, sun) * 0.6 + 0.4), 3.0) * ribs) + shatter_room(reflect(rd, side_n)) * 0.35;
        let is_side = sat(on - on_f);
        col = (col * on_f + side * is_side) / max(on, 0.001);
        hide = mix(hide, 0.9, sat(is_side + line * broke * loose * 0.8));
        c += open * on * col;
        open *= 1.0 - on * hide;
        bend += (n.xy - vec2<f32>(0.0)) * 0.05 * on * (1.0 - hide);
    }
    let near = max(words_lod(v.uv, 4.0).a, words_lod(v.uv, 5.5).a);
    if x < 0.08 {
        // Where the pieces are too small to tell apart: the crushed white eye of the crack.
        let t = -cam.eye.z / rd.z;
        let q = (cam.eye + rd * t).xy;
        let reach = length(q - shatter_HIT);
        let eyed = smoothstep(0.002, -0.002, max(abs(q.x), abs(q.y)) - shatter_HALF) * smoothstep(0.24, 0.20, reach) * (1.0 - smoothstep(0.02, 0.08, x));
        let grit = noise2(q * 160.0) * noise2(q * 330.0 + 7.0);
        let white = smoothstep(0.045, 0.0, reach) * smoothstep(0.0, 0.05, st.y);
        c += open * eyed * (shatter_print(q, 0.0) * mix(1.1, 0.5, white) + white * (0.10 + 2.2 * smoothstep(0.35, 0.7, grit)));
        open *= 1.0 - eyed;
    }
    c += open * shatter_wall(st.x, cam, normalize(rd + vec3<f32>(bend, 0.0)));
    c += shatter_dust(ps, st.x, smoothstep(0.02, 0.25, st.x));
    c *= 1.0 - 0.88 * smoothstep(0.0, 0.42, near);
    // The words: thick glass letters, white-hot faces, their sides seen from below.
    let e = 1.5 * pixel();
    var side = 0.0;
    let lean = vec2<f32>(0.35 * sign(cam.eye.x + 0.01), -1.0) * 0.0021;
    for (var i = 1; i < 8; i++) {
        side = max(side, words_at(uncentred(p - lean * f32(i))).a * (1.0 - 0.08 * f32(i)));
    }
    let w = words_at(v.uv);
    let gx = words_lod(uncentred(p + vec2<f32>(e, 0.0)), 1.0).a - words_lod(uncentred(p - vec2<f32>(e, 0.0)), 1.0).a;
    let gy = words_lod(uncentred(p + vec2<f32>(0.0, e)), 1.0).a - words_lod(uncentred(p - vec2<f32>(0.0, e)), 1.0).a;
    let glassy = mix(vec3<f32>(0.55, 0.95, 0.85), shatter_gel(0), 0.5);
    c = mix(c, glassy * (0.10 + 0.30 * side * side), side * 0.95);
    let rim = dot(vec2<f32>(gx, gy), normalize(vec2<f32>(0.6, -0.8)));
    let ink = mix(vec3<f32>(1.0), w.rgb, 0.35) * 2.0 * (1.0 - 0.5 * sat(-rim * 1.5)) + sat(rim * 1.5) * 2.0;
    c = mix(c, ink, w.a);
    return vec4<f32>(c, 1.0);
}
