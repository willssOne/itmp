// EVENT HORIZON: light bent around a black hole (Schwarzschild, horizon radius 1), its disk, and the cover falling in.
struct horizon_Cam {
    eye: vec3<f32>,
    lens: f32,
    at: vec2<f32>,
    roll: f32,
}

fn horizon_place(az: f32, el: f32, d: f32, lens: f32, at: vec2<f32>, roll: f32) -> horizon_Cam {
    return horizon_Cam(vec3<f32>(sin(az) * cos(el), sin(el), -cos(az) * cos(el)) * d, lens, at, roll);
}

// How much of the big hook set-up holds: ballads keep the wide shot, as their words stay below.
fn horizon_fall() -> f32 {
    let l = b_layer[0];
    return l.cut.w * smoothstep(0.33, 0.37, l.pace.x);
}

fn horizon_cam() -> horizon_Cam {
    let l = b_layer[0];
    let shot = i32(l.cut.x) % 3;
    let into = l.cut.y;
    let ease = 1.0 - exp(-into * 0.12);
    let free = l.focus * (1.0 - l.extra.z);
    let tall = min(aspect() / 1.6, 1.0);
    var az = 0.0;
    var el = 0.0;
    var d = 0.0;
    var roll = 0.0;
    var at = vec2<f32>(0.0, 0.17);
    if shot == 0 {
        el = 0.12 - 0.03 * ease;
        d = 23.0 - 4.0 * ease;
        az = 0.35 + 0.012 * into;
        roll = -0.10;
    } else if shot == 1 {
        el = 0.27 - 0.06 * ease;
        d = 21.0 - 3.0 * ease;
        az = 2.3 - 0.014 * into;
        roll = 0.16;
        at.x = 0.16 * tall;
    } else {
        el = -0.10 + 0.03 * ease;
        d = 18.0 - 2.0 * ease;
        az = 4.1 + 0.016 * into;
        roll = 0.05;
        at.x = -0.14 * tall;
    }
    let view = l.knobs.y;
    if view > 1.5 {
        el = 1.12 + 0.05 * sin(into * 0.1) - 0.06 * ease;
        d *= 1.12;
    } else if view > 0.5 {
        el = 0.045;
        roll *= 0.5;
    }
    // No words: the hole takes the middle, nearer.
    at = mix(at, vec2<f32>(0.0, 0.02), free);
    d = mix(d, 19.0 - 2.5 * ease, free);
    if view < 0.5 {
        el = mix(el, 0.40 - 0.10 * ease, free);
    }
    let big = horizon_fall();
    var hel = 0.30 - 0.05 * ease;
    if view > 1.5 {
        hel = 1.2;
    } else if view > 0.5 {
        hel = 0.13;
    }
    let hd = 7.9 - 0.8 * ease;
    let k = big * big * (3.0 - 2.0 * big);
    return horizon_place(az, mix(el, hel, k), (mix(d, hd, k)) / tall, 1.25, mix(at, vec2<f32>(0.0, 0.07), k), roll * (1.0 - 0.4 * k));
}

// Streaks around the disk: `a` in turns, wraps after `n` cells.
fn horizon_ring(r: f32, a: f32, n: i32, salt: i32) -> f32 {
    let q = vec2<f32>(r, fract(a) * f32(n));
    let i = floor(q);
    let f = fade2(q - i);
    let x = i32(i.x) + salt * 57;
    let y0 = i32(i.y) % n;
    let y1 = (y0 + 1) % n;
    let p = mix(rand2(vec2<i32>(x, y0)), rand2(vec2<i32>(x + 1, y0)), f.x);
    let q1 = mix(rand2(vec2<i32>(x, y1)), rand2(vec2<i32>(x + 1, y1)), f.x);
    return mix(p, q1, f.y);
}

fn horizon_comb(r: f32, a: f32, salt: i32, foot: f32) -> f32 {
    var s = 0.36 * horizon_ring(r * 1.3, a + r * 0.03, 5, salt);
    var w = 0.36;
    var f = 3.1;
    var n = 7;
    var amp = 0.30;
    for (var i = 0; i < 4; i++) {
        let keep = amp * smoothstep(1.3, 0.45, foot * f);
        if keep < 0.004 {
            break;
        }
        s += keep * horizon_ring(r * f + f32(i) * 7.3, a + 0.21 * f32(i), n, salt + i * 3 + 1);
        w += keep;
        f *= 3.2;
        n = n * 2 - 1;
        amp *= 0.86;
    }
    return s / w;
}

// A palette colour as glowing gas: brightness 1, not neon.
fn horizon_soft(i: i32) -> vec3<f32> {
    let c = vivid(paint(i), 1.15) + 0.004;
    return c / max(c.r, max(c.g, c.b));
}

fn horizon_tint(x: f32, a: f32, r: f32) -> vec3<f32> {
    let k = b_layer[0].knobs.x;
    var hot = vec3<f32>(1.0, 0.93, 0.84);
    var mid = vec3<f32>(1.0, 0.44, 0.10);
    var low = vec3<f32>(0.62, 0.09, 0.015);
    if k < 0.5 {
        // The cover itself, wound up into bands.
        let c = soft_at(vec2<f32>(a * 2.0 + 0.11 * r, r * 0.13));
        let own = vivid(c, 1.1) / max(max(c.r, c.g), max(c.b, 0.02));
        let bands = mix(horizon_soft(0), horizon_soft(1), smoothstep(3.0, 9.0, r));
        mid = mix(bands, own, 0.6);
        hot = mix(vec3<f32>(1.0, 0.95, 0.9), mid, 0.2);
        low = mix(horizon_soft(1), horizon_soft(2), 0.35) * 0.4;
    } else if k > 2.5 {
        hot = vec3<f32>(1.0);
        mid = vec3<f32>(0.80, 0.83, 0.88);
        low = vec3<f32>(0.30, 0.32, 0.36);
    } else if k > 1.5 {
        hot = vec3<f32>(0.90, 0.96, 1.0);
        mid = vec3<f32>(0.16, 0.46, 1.0);
        low = vec3<f32>(0.03, 0.08, 0.55);
    }
    return mix(mix(low, mid, smoothstep(0.0, 0.45, x)), hot, smoothstep(0.45, 1.0, x));
}

// The disk where the light crosses it. rgb and how much it hides.
fn horizon_disk(p: vec3<f32>, v: vec3<f32>, foot: f32, eye: vec3<f32>) -> vec4<f32> {
    let l = b_layer[0];
    let r = length(p.xz);
    if r < 2.3 || r > 27.0 {
        return vec4<f32>(0.0);
    }
    let phi = atan2(p.z, p.x);
    let a = phi / TAU;
    var out = vec4<f32>(0.0);
    if r < 13.5 {
        let t = l.time * 0.55 + l.travel * 0.5;
        let speed = 3.4 / (r * sqrt(r)) / TAU * 2.2;
        let cycle = t / 9.0;
        var n = 0.0;
        for (var i = 0; i < 2; i++) {
            let c = cycle + 0.5 * f32(i);
            let g = fract(c);
            let w = 1.0 - abs(2.0 * g - 1.0);
            n += w * horizon_comb(r, a + speed * (g - 0.5) * 9.0, i32(floor(c)) % 97 * 5 + i * 31, foot);
        }
        // Two patterns averaged lose contrast; give it back.
        n = sat((n - 0.5) * 2.3 + 0.47);
        let heat = pow(sat((13.5 - r) / 11.0), 1.7) * smoothstep(2.3, 2.75, r);
        let thin = mix(0.20, 0.62, smoothstep(4.0, 13.0, r));
        let gas = smoothstep(thin, thin + 0.34, n + 0.12 * heat);
        // A shock runs outwards with every beat.
        let k = fract(l.pace.y);
        let front = 2.6 + 11.0 * k;
        let shock = exp(-pow((r - front) / (0.35 + 1.2 * k), 2.0)) * (1.0 - k) * smoothstep(0.0, 0.16, k) * l.dance.z;
        // Towards us it is brighter, away from us dimmer.
        let whirl = normalize(vec3<f32>(p.z, 0.0, -p.x));
        let beta = 0.62 / sqrt(max(r - 1.0, 1.0));
        let g = 1.0 / (1.0 + beta * dot(whirl, v));
        let dop = pow(g, 2.4);
        let lit = pow(heat, 0.8) * (0.12 + 1.1 * n * n) * mix(1.0, dop, 0.6);
        let c = horizon_tint(sat(lit * 1.25 + 0.25 * shock), a, r);
        let power = (0.10 + 2.6 * pow(heat, 1.5)) * (0.05 + 1.9 * n * n * n) * dop * (1.0 - 0.6 * l.cut.w);
        let flare = 1.0 + (0.35 + 0.35 * l.cut.w) * l.beat + 1.8 * shock;
        let glow = power * flare;
        out = vec4<f32>(c * glow / (1.0 + 0.22 * glow) * gas, gas * mix(0.75, 0.97, heat));
    }
    // The cover comes in as a ribbon of pictures along a spiral that keeps every picture square.
    let u = log(r);
    let sb = 0.36;
    let cb = 0.933;
    let turnlen = TAU * sb;

    let rel = atan2(p.z * eye.x - p.x * eye.z, p.x * eye.x + p.z * eye.z);
    let c0 = cb * u + sb * (rel + 1.0 + 0.6 * l.focus * (1.0 - l.extra.z)) - 2.6;
    let turns = floor(c0 / turnlen + 0.5);
    let c1 = c0 - turns * turnlen;
    let half_w = 0.19;
    if abs(c1) < half_w && r > 7.0 && r < 27.0 {
        let along = -sb * u + cb * (rel - turns * TAU) + l.time * 0.018 + l.travel * 0.012;
        let q = vec2<f32>(along / (2.0 * half_w), 0.5 + c1 / (2.0 * half_w));
        let fall = smoothstep(13.5, 7.6, r);
        // It frays along its length, into threads.
        let flow = along * 1.1 + 40.0;
        let thread = 0.55 * noise2(vec2<f32>(flow, q.y * 46.0)) + 0.45 * noise2(vec2<f32>(flow * 2.3, q.y * 130.0));
        let shred = sat((thread - 0.5) * 1.9 + 0.5);
        let hem = sat((0.5 - abs(q.y - 0.5)) * 5.0);
        let hold = smoothstep(-0.14, 0.02, shred - fall * 1.1 + 0.25 * (hem - 1.0) * (0.35 + fall)) * smoothstep(27.0, 22.0, r) * smoothstep(7.0, 8.5, r);
        let cell = vec2<f32>(fract(select(q.x, -q.x, v.y < 0.0)), q.y);
        let edge = min(min(cell.x, 1.0 - cell.x) * 1.0, min(cell.y, 1.0 - cell.y));
        let fw = foot / r / (2.0 * half_w) + 0.002;
        let frame = smoothstep(0.03 - fw, 0.03 + fw, edge);
        let pic = quick_image(vec2<f32>((cell.x - 0.03) / 0.94 + 0.35 * fall * (shred - 0.5), (cell.y - 0.03) / 0.94));
        let burn = horizon_tint(0.6, a, r) * fall * 1.1;
        let rib = (pic * (1.0 + 0.4 * l.beat) * (0.75 + 0.5 * shred) + 0.004) * frame + burn * pow(shred, 2.0) * 0.8;
        out = vec4<f32>(mix(out.rgb, rib, hold), max(out.a, hold * 0.96));
    }
    return out;
}

fn horizon_stars(d: vec3<f32>) -> vec3<f32> {
    let l = b_layer[0];
    if l.knobs.z > 1.5 {
        return vec3<f32>(0.0);
    }
    let many = select(0.0, 1.0, l.knobs.z > 0.5);
    let m = abs(d);
    var f = vec3<f32>(d.y, d.z, d.x);
    var face = 0;
    if m.y > m.x && m.y > m.z {
        f = vec3<f32>(d.x, d.z, d.y);
        face = 2;
    } else if m.z > m.x {
        f = vec3<f32>(d.x, d.y, d.z);
        face = 4;
    }
    if f.z < 0.0 {
        face += 1;
    }
    let q = f.xy / abs(f.z);
    var c = vec3<f32>(0.0);
    let dense = fbm(q * 2.3 + f32(face) * 9.0, 3);
    for (var i = 0; i < 3; i++) {
        let s = 26.0 * pow(1.9, f32(i));
        let g = q * s;
        let id = vec2<i32>(floor(g)) + vec2<i32>(face * 400, i * 300);
        let r = rand23(id);
        let on = step(r.z, 0.10 + 0.30 * many + 0.35 * smoothstep(0.45, 0.75, dense) * (0.4 + many));
        let at = 0.2 + 0.6 * r.xy;
        let e = length(fract(g) - at) / s;
        let big = fract(r.z * 97.0 + r.x * 13.0);
        let size = 0.0004 + 0.0005 * big * big;
        let hue = mix(vec3<f32>(0.75, 0.86, 1.0), vec3<f32>(1.0, 0.82, 0.62), r.y);
        c += on * hue * exp(-e * e / (size * size)) * (0.10 + 7.0 * pow(big, 9.0));
    }
    let veil = pow(smoothstep(0.42, 0.85, dense), 2.0) * mix(lamp(1), lamp(2), dense);
    return c + veil * 0.018 * (1.0 + many);
}

// A wheel-shaped ship, for scale. Its nearest surface in its own space.
fn horizon_hull(p: vec3<f32>) -> f32 {
    let a = atan2(p.y, p.x);
    let k = TAU / 12.0;
    let i = floor(a / k + 0.5);
    let q = turn(p.xy, -i * k);
    let e = abs(vec3<f32>(q.x - 1.0, q.y, p.z)) - vec3<f32>(0.13, 0.17, 0.15);
    var d = length(max(e, vec3<f32>(0.0))) + min(max(e.x, max(e.y, e.z)), 0.0);
    d = min(d, length(vec2<f32>(length(p.xy) - 1.0, p.z)) - 0.06);
    let h = abs(p) - vec3<f32>(0.2, 0.2, 0.32);
    d = min(d, length(max(h, vec3<f32>(0.0))) + min(max(h.x, max(h.y, h.z)), 0.0));
    return min(d, min(max(length(p.xz) - 0.04, abs(p.y) - 1.0), max(length(p.yz) - 0.04, abs(p.x) - 1.0)));
}

fn horizon_ship(p: vec2<f32>) -> vec4<f32> {
    let l = b_layer[0];
    let place = vec2<f32>(-0.47 * min(aspect() / 1.78, 1.2) + 0.006 * l.cut.y, 0.23 - 0.003 * l.cut.y);
    let size = 0.027;
    let q = (p - place) / size;
    if dot(q, q) > 2.2 || horizon_fall() > 0.5 {
        return vec4<f32>(0.0);
    }
    let m = rot3(vec3<f32>(0.3, 1.0, 0.1), 0.95) * rot3(vec3<f32>(0.0, 0.0, 1.0), l.time * 0.35);
    let rd = transpose(m) * vec3<f32>(0.0, 0.0, -1.0);
    var o = transpose(m) * vec3<f32>(q, 2.0);
    var d = 0.0;
    var near = 1.0;
    for (var i = 0; i < 26; i++) {
        d = horizon_hull(o);
        near = min(near, d);
        if d < 0.004 {
            break;
        }
        o += rd * d;
    }
    let cover = smoothstep(1.4 * pixel() / size, 0.0, near);
    let e = 0.03;
    let n = normalize(vec3<f32>(horizon_hull(o + vec3<f32>(e, 0.0, 0.0)) - d, horizon_hull(o + vec3<f32>(0.0, e, 0.0)) - d, horizon_hull(o + vec3<f32>(0.0, 0.0, e)) - d) + 1e-5);
    let sun = normalize(vec3<f32>(0.8, -0.1, -0.25));
    let lit = sat(dot(m * n, sun));
    let c = mix(horizon_tint(0.6, 0.0, 4.0), vec3<f32>(1.0), 0.4) * (0.015 + 1.5 * lit * lit);
    return vec4<f32>(c, cover);
}

// Light left behind by words that have gone: r falls into the hole, g is the coverage of the last frame.
@fragment
fn fs_horizon_pull(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let cam = horizon_cam();
    let p = centred(v.uv);
    let dt = min(l.extra.w, 0.05);
    var light = 0.0;
    for (var i = 0; i < 4; i++) {
        let k = (f32(i) + 0.5) * 0.25;
        var q = p - cam.at;
        for (var j = 0; j < 2; j++) {
            let r = max(length(q), 0.03);
            let speed = 0.10 + 0.05 / r;
            q += (q / r * speed * 2.3 + vec2<f32>(-q.y, q.x) / r * speed * 0.7) * dt * k;
        }
        light += 0.25 * flow_at(uncentred(q + cam.at)).r;
    }
    let was = flow_at(v.uv).g;
    let now = words_lod(v.uv, 1.0).a;
    light = light * exp(-dt * 1.7) + max(was - now - 0.004, 0.0);
    return vec4<f32>(min(light, 1.6), now, 0.0, 1.0);
}

@fragment
fn fs_horizon(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let cam = horizon_cam();
    let p = centred(v.uv);
    let q = p - cam.at;
    var pos = cam.eye;
    var vel = ray(q, cam.eye, vec3<f32>(0.0), cam.roll, cam.lens);
    let cr = cross(pos, vel);
    let h2 = dot(cr, cr);
    let px = pixel() / cam.lens;
    var c = vec3<f32>(0.0);
    var open = 1.0;
    var path = 0.0;
    var gone = 0.0;
    var times = 0;
    var haze = 0.0;
    var acc = -1.5 * h2 * pos / pow(dot(pos, pos), 2.5);
    for (var i = 0; i < 80; i++) {
        let r2 = dot(pos, pos);
        let r = sqrt(r2);
        if r < 1.02 {
            gone = 1.0;
            break;
        }
        if (r > 28.0 && dot(pos, vel) > 0.0) || open < 0.01 {
            break;
        }
        let dt = clamp(0.15 * r - 0.08, 0.06, 3.0);
        let mid = vel + acc * dt * 0.5;
        let next = pos + mid * dt;
        let nr2 = dot(next, next);
        acc = -1.5 * h2 * next / (nr2 * nr2 * sqrt(nr2));
        vel = mid + acc * dt * 0.5;
        if pos.y * next.y < 0.0 && times < 2 {
            times += 1;
            let k = pos.y / (pos.y - next.y);
            let hit = mix(pos, next, k);
            let dir = normalize(mid);
            // How wide one pixel lies on the disk, across the streaks.
            let slant = max(abs(dir.y), 0.03);
            let along = abs(dot(normalize(hit.xz), normalize(dir.xz + 1e-5)));
            let foot = (path + k * dt) * px * mix(1.0, 1.0 / slant, along) * select(1.0, 4.0, times > 1);
            let s = horizon_disk(hit, dir, foot, cam.eye);
            c += open * s.rgb;
            open *= 1.0 - s.a;
        }
        let flat_r = length(next.xz);
        haze += open * dt * exp(-abs(next.y) * 3.2 / (0.25 + 0.08 * flat_r)) * smoothstep(2.4, 3.2, flat_r) * exp(-flat_r * 0.42);
        path += dt;
        pos = next;
    }
    c += horizon_tint(0.42, 0.13, 5.0) * haze * 0.2 * (1.0 + 0.5 * l.beat);
    if gone < 0.5 && open > 0.03 {
        c += open * horizon_stars(normalize(vel));
    }
    // The light that circled the hole: a hairline, drawn from how far the ray misses the hole by.
    let far = length(cam.eye);
    let miss = sqrt(h2 / (1.0 - 1.0 / far));
    let line = max(px * far * 0.8, 0.009);
    let around = q / max(length(q), 0.001);
    let ring = exp(-pow((miss - 2.603) / line, 2.0)) * min(0.014 / line, 1.0);
    c += open * horizon_tint(0.7, 0.2, 3.0) * ring * 4.5 * (0.55 - 0.4 * around.x) * (1.0 + 0.5 * l.beat);
    let ship = horizon_ship(p);
    c = mix(c, ship.rgb, ship.a);
    // The words: clear air around them, white faces, edges lit by the disk.
    let near = max(words_lod(v.uv, 4.0).a, words_lod(v.uv, 5.5).a);
    c *= 1.0 - 0.80 * smoothstep(0.0, 0.45, near);
    // Drawn out into threads on the way in.
    let ang = atan2(q.y, q.x) / TAU + 0.10 * log(max(length(q), 0.02));
    let ply = 0.5 * horizon_ring(length(q) * 0.5, ang, 211, 71) + 0.5 * horizon_ring(length(q) * 0.7, ang, 733, 72);
    let pull = flow_at(v.uv).r * (0.35 + smoothstep(0.25, 0.8, ply));
    c += pull * mix(vec3<f32>(1.0), horizon_tint(0.6, 0.0, 4.0), sat(1.1 - pull)) * 2.0 * (1.0 - 0.7 * smoothstep(0.0, 0.45, near));
    let w = words_at(v.uv);
    let e = 2.0 * pixel();
    let gx = words_lod(uncentred(p + vec2<f32>(e, 0.0)), 1.0).a - words_lod(uncentred(p - vec2<f32>(e, 0.0)), 1.0).a;
    let gy = words_lod(uncentred(p + vec2<f32>(0.0, e)), 1.0).a - words_lod(uncentred(p - vec2<f32>(0.0, e)), 1.0).a;
    let to = normalize(cam.at + vec2<f32>(0.0, -0.1) * horizon_fall() - p + 1e-4);
    let rim = -dot(vec2<f32>(gx, gy), to);
    let face = mix(vec3<f32>(1.0), w.rgb, 0.35) * 2.1;
    let edge = horizon_tint(0.55, 0.0, 4.0);
    var ink = face * (1.0 - 0.55 * sat(-rim * 1.6) ) + edge * sat(rim * 1.6) * 2.6 * (1.0 + l.beat);
    c = mix(c, ink, w.a);
    return vec4<f32>(c, 1.0);
}
