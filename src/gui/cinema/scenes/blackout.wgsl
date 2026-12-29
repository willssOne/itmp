// Blackout: a fan edit cut to the song. With footage (notes[0] = 1, its middle grey, its near-white) the shots are pieces of
// the song's music video: whole, from close up, photocopied and cut out, or beside a record. Without, they
// are of the cover, cut out or from close up, of a record and of a car in a garage. All are crushed to black and cold silver.
// The shot is filmed into a memory, its lamps are poured into tall pillars of light, and the last pass cuts: a new shot
// arrives highlights first, torn into stretched rows, through scratched metal, or spun.
// All names are prefixed blackout_.

const BLACKOUT_VIDEO: i32 = 0;
const BLACKOUT_PUNCH: i32 = 1;
const BLACKOUT_CUTOUT: i32 = 2;
const BLACKOUT_GARAGE: i32 = 3;
const BLACKOUT_RECORD: i32 = 4;
const BLACKOUT_CLOSE: i32 = 5;

// Whether the picture is a video instead of the cover.
fn blackout_filmed() -> bool {
    return b_layer[0].notes[0].x > 0.5;
}

// Which shot is on.
fn blackout_shot() -> i32 {
    let l = b_layer[0];
    let n = i32(l.cut.x);
    let pick = i32(l.knobs.x + 0.5);
    if pick == 1 {
        return select(BLACKOUT_CLOSE, BLACKOUT_CUTOUT, n % 2 == 1);
    }
    if pick == 2 {
        return BLACKOUT_GARAGE;
    }
    if pick == 3 {
        return BLACKOUT_RECORD;
    }
    if blackout_filmed() {
        var reel = array<i32, 8>(BLACKOUT_VIDEO, BLACKOUT_PUNCH, BLACKOUT_VIDEO, BLACKOUT_CUTOUT, BLACKOUT_VIDEO, BLACKOUT_PUNCH, BLACKOUT_RECORD, BLACKOUT_VIDEO);
        return reel[n % 8];
    }
    if b_layer[0].has_image < 0.5 {
        // no cover either
        return select(BLACKOUT_GARAGE, BLACKOUT_RECORD, n % 2 == 1);
    }
    var order = array<i32, 6>(BLACKOUT_CLOSE, BLACKOUT_CUTOUT, BLACKOUT_GARAGE, BLACKOUT_CLOSE, BLACKOUT_RECORD, BLACKOUT_CUTOUT);
    return order[(n + i32(l.seed)) % 6];
}

// How hard the cuts hit: nothing tears or flashes in a calm song, or with reduced motion.
fn blackout_hard() -> f32 {
    return smoothstep(0.04, 0.3, b_layer[0].dance.z);
}

// Which way the subject makes room for the words: -1 left, 1 right, 0 when there are none or they are in the middle.
fn blackout_side() -> f32 {
    let l = b_layer[0];
    let at = 0.5 * (l.text_box.x + l.text_box.z) - 0.5;
    return clamp(-at * 6.0, -1.0, 1.0) * l.extra.y;
}

// Scratched, stained metal, 0..1.
fn blackout_metal(p: vec2<f32>) -> f32 {
    let stain = fbm(p * 2.7 + 3.0, 5);
    let pits = noise2(p * 95.0) * noise2(p * 41.0 + 9.0);
    var lines = 0.0;
    for (var i = 0; i < 4; i++) {
        let fi = f32(i);
        let q = turn(p + fi * 1.7, 0.45 * fi - 0.6);
        let hair = noise2(q * vec2<f32>(2.2, 120.0 - 15.0 * fi));
        lines += smoothstep(0.8, 0.98, hair) * smoothstep(0.42, 0.75, noise2(q * vec2<f32>(3.0, 5.0) + 20.0));
    }
    return sat(stain * stain * 0.75 + pits * 0.38 + lines * 0.42);
}

// --- the shots --- //

// Vertex `i` of the scissors' way round a picture.
fn blackout_snip(i: i32, n: f32, count: i32) -> vec2<f32> {
    let k = (i + count) % count;
    let r = rand23(vec2<i32>(k * 7 + 3, i32(n) * 5 + 17));
    let a = (f32(k) + 0.6 * r.x) / f32(count) * TAU;
    return vec2<f32>(cos(a), sin(a)) * vec2<f32>(0.44, 0.4) * (0.86 + 0.26 * r.y);
}

// The music video, filling the frame, with its blacks crushed and its lights burnt out.
fn blackout_video(p: vec2<f32>, age: f32, n: f32, close: bool) -> vec3<f32> {
    let l = b_layer[0];
    let hard = blackout_hard();
    let r = vec3<f32>(lucky(n, 71.0), lucky(n, 72.0), lucky(n, 73.0));
    // it is pushed in slowly, and kicked by every beat
    let zoom = (select(1.05 + 0.1 * r.z, 1.65 + 0.6 * r.z, close) + 0.022 * min(age, 5.0)) * (1.0 + 0.045 * l.beat * hard);
    let held = vec2<f32>(noise1(l.time * 1.7) - 0.5, noise1(l.time * 1.5 + 9.0) - 0.5) * 0.02 * hard;
    let q = turn(p, (r.x - 0.5) * 0.05 * hard) + held;
    let ia = l.image_px.x / max(l.image_px.y, 1.0);
    let tall = max(aspect() / ia, 1.0) * zoom;
    // the frame never leaves the picture; faces are in its upper half
    let half = 0.5 * vec2<f32>(aspect() / ia, 1.0) / tall;
    var at = select(vec2<f32>(0.5, 0.46), vec2<f32>(0.5 + (r.x - 0.5) * 0.24 + blackout_side() * -0.08, 0.38 + 0.12 * r.y), close);
    at = clamp(at, half, 1.0 - half);
    let c0 = image_at(at + vec2<f32>(q.x / ia, -q.y) / tall);
    let y = luma(c0);
    let white = clamp(l.notes[0].z, 0.34, 1.0);
    let grey = min(l.notes[0].y / white, 0.8);
    let level = sat((pow(y, 0.4545) / white - 0.45 * grey - 0.04) / (0.96 - 0.45 * grey));
    let light = pow(level, 1.55) * 0.66 + smoothstep(0.82, 1.08, level) * (0.75 + 0.9 * l.beat);
    return mix(vec3<f32>(0.88, 1.0, 0.95), min(c0 / max(y, 0.004), vec3<f32>(2.6)), 0.3) * light;
}

// The cover, photocopied until only black and white are left: 0..1.
fn blackout_copy(uv: vec2<f32>, p: vec2<f32>) -> f32 {
    let g = pow(sat(luma(quick_image(uv))), 0.4545);
    let mean = pow(sat(luma(soft_at(uv))), 0.4545);
    let dust = (noise2(p * 170.0) - 0.5) * 0.34 + (noise2(p * 60.0) - 0.5) * 0.16;
    let cut = select(mix(0.42, mean, 0.55), mix(0.36, b_layer[0].notes[0].y, 0.75) + 0.04, blackout_filmed());
    return smoothstep(-0.03, 0.05, g - cut + dust * 0.62);
}

// The cover cut out with scissors, on scratched metal with a lamp behind it.
fn blackout_cutout(p: vec2<f32>, age: f32, n: f32) -> vec3<f32> {
    let l = b_layer[0];
    let metal = blackout_metal(p + n * 0.7);
    let side = blackout_side();
    let at = vec2<f32>(side * 0.22 * aspect(), 0.0);
    let off = p - at;
    let light = exp(-dot(off, off) * 5.2);
    var c = vec3<f32>(0.74, 0.86, 0.82) * metal * (0.02 + 1.05 * light * (0.85 + 0.5 * l.beat));
    // it is put down anew on every other beat, like stop motion
    let pose = floor(l.pace.y * 0.5);
    let r = vec3<f32>(lucky(pose + n, 31.0), lucky(pose + n, 32.0), lucky(pose + n, 33.0)) - 0.5;
    let size = 1.0 + 0.05 * min(age, 3.0) * 0.4 + 0.05 * r.z;
    let q = turn(off - r.xy * vec2<f32>(0.05, 0.03), r.z * 0.13) / size;
    var inside = 1.0e3;
    var clock = -1.0;
    let count = 13;
    for (var i = 0; i < count; i++) {
        let a = blackout_snip(i, n + pose, count);
        let b = blackout_snip(i + 1, n + pose, count);
        let e = b - a;
        let w = q - a;
        let t = sat(dot(w, e) / dot(e, e));
        inside = min(inside, length(w - e * t));
        // crossing number
        if (a.y > q.y) != (b.y > q.y) && q.x < (b.x - a.x) * (q.y - a.y) / (b.y - a.y) + a.x {
            clock = -clock;
        }
    }
    let d = inside * clock;
    c *= 1.0 - 0.75 * smoothstep(-0.045, 0.0, d) * step(d, 0.0);
    let paper = vec3<f32>(0.78, 0.84, 0.82) * (0.8 + 0.35 * noise2(q * 9.0));
    let ink = blackout_copy(on_disc(q * 2.15), p);
    let hook = l.cut.w;
    // hooks turn it into its own negative now and then
    let turned = step(0.5, hook) * step(0.62, lucky(l.hit.x, 8.0)) * blackout_hard();
    let shown = mix(ink, 1.0 - ink, turned);
    let print = mix(paper, paper * max(shown, 0.008), smoothstep(0.007, 0.0095, d));
    c = mix(c, print * 0.82, smoothstep(-0.0008, 0.0012, d));
    return c;
}

// The front of a big dark saloon, its wheels on y = 0 and about 0.44 tall: rgb light, a = covered.
fn blackout_car(p0: vec2<f32>, lamps: f32) -> vec4<f32> {
    let p = vec2<f32>(abs(p0.x), p0.y);
    let silver = vec3<f32>(0.8, 0.92, 0.9);
    // cabin, then the body with its shoulders, then tyres
    let cabin = max(p.x - mix(0.33, 0.215, smoothstep(0.24, 0.44, p.y)), max(p.y - 0.435 + p.x * p.x * 0.35, 0.2 - p.y));
    let body = max(p.x - mix(0.4, 0.375, smoothstep(0.08, 0.3, p.y)) + 0.05 * smoothstep(0.23, 0.33, p.y), max(p.y - 0.305 + p.x * p.x * 0.28, 0.045 - p.y));
    let tyre = max(abs(p.x - 0.335) - 0.052, max(p.y - 0.13, -p.y));
    let e = 0.002;
    let cov = max(max(smoothstep(e, -e, cabin), smoothstep(e, -e, body)), smoothstep(e, -e, tyre));
    if cov <= 0.0 {
        return vec4<f32>(0.0);
    }
    var c = vec3<f32>(0.003);
    // windscreen: a strip of the ceiling's tubes in it
    if cabin < 0.0 {
        let glass = smoothstep(-0.012, -0.02, cabin);
        c += silver * glass * (0.012 + 0.09 * smoothstep(0.02, 0.0, abs(p0.y - 0.375 - 0.12 * p0.x)));
        c += silver * 0.12 * (1.0 - glass);
    }
    if body < 0.0 {
        // bonnet: two long creases with light along them
        let hood = smoothstep(0.235, 0.3, p.y);
        c = mix(c, silver * (0.015 + 0.07 * smoothstep(0.24, 0.31, p.y)), hood);
        c += silver * hood * 0.35 * smoothstep(0.006, 0.0, abs(p.x - 0.12 - (p.y - 0.235) * 0.35));
        c += silver * 0.4 * smoothstep(0.0055, 0.0, abs(body + 0.005)) * smoothstep(0.16, 0.28, p.y);
        c += silver * 0.05 * smoothstep(0.03, 0.0, abs(p.y - 0.115)) * smoothstep(0.1, 0.3, p.x);
        // the grille: upright chrome bars in a rounded frame
        let g = vec2<f32>(p.x, p.y - 0.17);
        let frame = length(max(abs(g) - vec2<f32>(0.135 + 0.16 * g.y, 0.05), vec2<f32>(0.0))) - 0.014;
        if frame < 0.0 {
            let bar = abs(fract(p0.x * 58.0) - 0.5) * 2.0;
            let shine = 0.3 + 0.7 * smoothstep(-0.06, 0.06, g.y + 0.3 * sin(p0.x * 9.0) * 0.1);
            c = mix(vec3<f32>(0.002), silver * 0.55 * shine, smoothstep(0.62, 0.2, bar));
        }
        c += silver * 0.75 * smoothstep(0.0045, 0.001, abs(frame));
        // lower intake
        c *= 1.0 - 0.85 * smoothstep(0.003, -0.003, max(p.x - 0.27, abs(p.y - 0.075) - 0.016));
        // headlamps: a slanted glass with a white-hot brow
        let h = turn(p - vec2<f32>(0.283, 0.2), -0.2);
        let box = length(max(abs(h) - vec2<f32>(0.062, 0.021), vec2<f32>(0.0))) - 0.007;
        let brow = max(abs(h.y - 0.017) - 0.0045, abs(h.x) - 0.06);
        let eye = min(length(h - vec2<f32>(-0.024, -0.007)), length(h - vec2<f32>(0.026, -0.007))) - 0.0095;
        c = mix(c, vec3<f32>(0.01), smoothstep(0.002, -0.002, box));
        c += vec3<f32>(0.9, 1.0, 0.98) * lamps * (smoothstep(0.002, -0.001, brow) * 9.0 + smoothstep(0.003, -0.003, eye) * 14.0);
        c += vec3<f32>(0.75, 0.95, 0.95) * lamps * exp(-max(box, 0.0) * 46.0) * 0.14;
    }
    return vec4<f32>(c, cov);
}

fn blackout_garage_at(p: vec2<f32>, side: f32) -> vec3<f32> {
    let l = b_layer[0];
    let asp = aspect();
    let x = p.x - side * 0.17 * asp;
    // tubes standing against the back wall, further apart at the sides
    var c = vec3<f32>(0.006, 0.008, 0.009) * (0.5 + noise2(p * 7.0));
    let lane = abs(x) - 0.47;
    for (var i = 0; i < 4; i++) {
        let fi = f32(i);
        let at = 0.035 + fi * (0.13 + 0.03 * fi);
        let wide = 0.007 + 0.011 * fi;
        let on = 0.55 + 0.45 * band(0.15 + 0.2 * fi) + 0.5 * l.beat * step(0.5, lucky(l.hit.x + fi, 3.0));
        let d = abs(lane - at) - wide;
        let tall = smoothstep(0.02, 0.05, p.y) * smoothstep(0.62, 0.3, p.y - 0.05 * fi);
        c += vec3<f32>(0.78, 0.94, 0.9) * (smoothstep(0.003, -0.003, d) * 1.5 + exp(-max(d, 0.0) * 34.0) * 0.12) * tall * on * step(0.0, lane + 0.1);
    }
    // the ceiling's pipes
    c += vec3<f32>(0.02, 0.025, 0.026) * smoothstep(0.012, 0.0, abs(p.y - 0.56 - 0.03 * sin(floor(x * 3.0)))) * step(0.45, p.y);
    let lamps = 0.62 + 0.75 * l.beat;
    let car = blackout_car(vec2<f32>(x, p.y) / 1.32, lamps);
    c = mix(c, car.rgb, car.a);
    return c;
}

// A car at the back of a wet garage.
fn blackout_garage(p: vec2<f32>, age: f32, n: f32) -> vec3<f32> {
    let l = b_layer[0];
    let side = blackout_side();
    let push = 1.0 - 0.03 * min(age, 5.0);
    let q = p * push + vec2<f32>(0.0, 0.355);
    if q.y > 0.0 {
        return blackout_garage_at(q, side);
    }
    // the floor: a rough mirror, rougher towards the camera
    let deep = -q.y;
    let rough = (noise2(vec2<f32>(q.x * 9.0, deep * 60.0)) - 0.5) * (0.012 + deep * 0.16);
    var c = vec3<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let k = (f32(i) + jitter(q * 900.0)) * 0.25;
        c += blackout_garage_at(vec2<f32>(q.x + rough, deep * (1.05 + 0.75 * k)), side);
    }
    let puddle = smoothstep(0.42, 0.6, fbm(vec2<f32>(q.x * 2.0, deep * 7.0) + n, 3));
    c *= 0.25 * mix(0.13, 0.5, puddle) * smoothstep(0.34, 0.0, deep);
    let beam = exp(-abs(abs(q.x - side * 0.17 * aspect()) - 0.37) * 6.0) * exp(-deep * 9.0);
    c += vec3<f32>(0.7, 0.85, 0.83) * beam * 0.09 * (0.5 + l.beat) * (0.6 + 0.8 * noise2(q * vec2<f32>(40.0, 120.0)));
    return c;
}

// Part of the cover on the left, a record on the right, and hairlines through the words.
fn blackout_record(p: vec2<f32>, age: f32, n: f32) -> vec3<f32> {
    let l = b_layer[0];
    let asp = aspect();
    let tb = l.text_box;
    let cross = mix(vec2<f32>(0.0, 0.0), vec2<f32>((tb.z - 0.5) * asp + 0.012, 0.5 - tb.w - 0.022), l.extra.y);
    var c = vec3<f32>(0.003, 0.004, 0.004);
    // the cover, hard and grey, like printed on sackcloth
    let q = (p - vec2<f32>(-0.25 * asp, 0.0)) / (1.12 + 0.02 * min(age, 5.0));
    let uv = on_disc(q * 2.0);
    let edge = abs(q) - vec2<f32>(0.5);
    if max(edge.x, edge.y) < 0.0 {
        let g = luma(quick_image(uv));
        let weave = 0.72 + 0.28 * sin(p.x * 620.0 + sin(p.y * 90.0)) * sin(p.y * 620.0 + sin(p.x * 80.0));
        let hard = smoothstep(0.03, 0.6, pow(g, 0.6));
        let off = smoothstep(0.5, 0.18, q.x);
        c += vec3<f32>(0.72, 0.82, 0.76) * hard * weave * 0.5 * off;
    }
    // the record
    let o = p - vec2<f32>(0.46 * asp, -0.03);
    let r = length(o);
    let a = atan2(o.y, o.x);
    let spin = l.travel * 1.9 + l.time * 1.2;
    let radius = 0.83;
    if r < radius {
        let groove = 0.6 + 0.4 * noise1(r * 520.0) - 0.35 * smoothstep(0.86, 1.0, noise1(r * 46.0));
        // two fans of light stand still while it turns
        let fan = pow(abs(cos(a - 2.75)), 26.0) + 0.55 * pow(abs(cos(a - 2.1)), 60.0);
        let wobble = 0.9 + 0.1 * sin(a * 3.0 + spin);
        var v = vec3<f32>(0.75, 0.88, 0.82) * groove * (0.012 + 0.34 * fan * wobble) * smoothstep(radius, radius - 0.02, r);
        if r < 0.285 {
            // its label: a bright ring round the turning cover
            let s = turn(o, spin) / 0.25;
            let print = pow(luma(quick_image(on_disc(s))), 0.85);
            v = mix(vec3<f32>(0.62, 0.68, 0.65), vec3<f32>(0.6, 0.68, 0.64) * print * 0.55, smoothstep(0.252, 0.249, r));
            v *= smoothstep(0.012, 0.014, r) * (0.75 + 0.35 * fan);
        }
        let seam = smoothstep(-0.1 * asp, 0.02 * asp, p.x + 0.02 * sin(p.y * 4.0));
        c = mix(c, v, seam);
    }
    // the hairlines draw themselves out from where they cross
    let grown = smoothstep(0.0, 0.5, age) * 2.0;
    let w = pixel() * 0.8;
    let line = max(smoothstep(w * 1.6, w * 0.6, abs(p.x - cross.x)) * step(abs(p.y - cross.y), grown), smoothstep(w * 1.6, w * 0.6, abs(p.y - cross.y)) * step(abs(p.x - cross.x), grown));
    c = mix(c, vec3<f32>(0.55, 0.62, 0.6), line * 0.75);
    let off = p - cross;
    c += vec3<f32>(0.85, 1.0, 0.94) * exp(-length(off * vec2<f32>(1.0, 2.6)) * 26.0) * (0.9 + 1.3 * l.beat);
    return c;
}

// The cover from very close, crushed, with a hard light passing over it.
fn blackout_close(p: vec2<f32>, age: f32, n: f32) -> vec3<f32> {
    let l = b_layer[0];
    let asp = aspect();
    let r = vec2<f32>(lucky(n, 51.0), lucky(n, 52.0)) - 0.5;
    let side = blackout_side();
    let zoom = 0.46 - 0.018 * min(age, 5.0) + 0.14 * lucky(n, 53.0);
    // the middle of the cover stays on the free side of the words
    var at = vec2<f32>(0.5 + r.x * 0.14, 0.45 + r.y * 0.16);
    at += turn(p - vec2<f32>(side * 0.21 * asp, 0.0), r.x * 0.12) * vec2<f32>(1.0, -1.0) * zoom;
    let c0 = image_at(at);
    let g = luma(c0);
    let mean = max(luma(soft_at(vec2<f32>(0.5))), 0.02);
    // blacks fall away, lights burn out
    let level = g / (mean * 1.5 + 0.12);
    let hard = pow(level, 1.75) * 0.62;
    let sweep = fract(l.pace.y * 0.125 + lucky(n, 54.0));
    let lx = (sweep * 1.6 - 0.8) * asp;
    let lamp_on = 0.35 + 1.5 * exp(-abs(p.x + p.y * 0.35 - lx) * 3.4);
    let own = mix(vec3<f32>(0.86, 1.0, 0.95), c0 / max(g, 0.02), 0.13);
    var c = own * hard * lamp_on;
    // past the cover's edge there is nothing
    let out = max(abs(at - 0.5) - 0.5, vec2<f32>(0.0));
    c *= smoothstep(0.07, 0.0, max(out.x, out.y));
    // out into the dark at the far side
    c *= mix(1.0, smoothstep(-0.62, 0.05, p.x / asp * sign(side + 0.001)), min(abs(side), 1.0) * 0.92);
    return c;
}

// --- memories --- //

// The shot as the camera sees it.
@fragment
fn fs_blackout_take(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let p = centred(v.uv);
    let n = l.cut.x + floor(l.seed);
    let age = l.cut.y;
    var c = vec3<f32>(0.0);
    switch blackout_shot() {
        case 1: { c = blackout_video(p, age, n, true); }
        case 2: { c = blackout_cutout(p, age, n); }
        case 3: { c = blackout_garage(p, age, n); }
        case 4: { c = blackout_record(p, age, n); }
        case 5: { c = blackout_close(p, age, n); }
        default: { c = blackout_video(p, age, n, false); }
    }
    if blackout_filmed() {
        // on the beats of a hook the last pictures stay burnt in, and grow
        let echo = step(0.5, l.cut.w) * smoothstep(0.15, 0.7, l.beat) * blackout_hard();
        c = max(c, flow_at(uncentred(p * 0.985)).rgb * 0.84 * echo);
    }
    return vec4<f32>(min(c, vec3<f32>(24.0)), 1.0);
}

// How far a column's light runs up (x) and down (y), in frame heights: every column its own, in bundles.
fn blackout_run(x: f32) -> vec2<f32> {
    let l = b_layer[0];
    let a = noise1(x * 34.0 + floor(l.cut.x) * 7.0);
    let b = noise1(x * 11.0 + 40.0 + floor(l.cut.x) * 3.0);
    let long = mix(0.12, 0.62, a * a) * (0.45 + 0.9 * b) * (0.8 + 0.5 * l.beat);
    return vec2<f32>(long, long * 0.35);
}

// What is bright enough in the shot to run.
fn blackout_spill(uv: vec2<f32>) -> vec3<f32> {
    let c = min(flow_at(uv).rgb, vec3<f32>(8.0));
    return c * smoothstep(0.55, 1.9, luma(c));
}

// The lamps, smeared up and down: first in small steps, then those steps in large ones.
@fragment
fn fs_blackout_pour(v: Full) -> @location(0) vec4<f32> {
    if v.uv.y < 0.0 {
        return vec4<f32>(0.0);
    }
    var c = vec3<f32>(0.0);
    let run = blackout_run(v.uv.x);
    // twice as far as one large step, so that no steps are left to be seen
    for (var i = -7; i < 8; i++) {
        c += blackout_spill(vec2<f32>(v.uv.x, v.uv.y + f32(i) / 7.0 * run.x / 9.0));
    }
    return vec4<f32>(c / 15.0, 1.0);
}

@fragment
fn fs_blackout_fall(v: Full) -> @location(0) vec4<f32> {
    let run = blackout_run(v.uv.x);
    var c = vec3<f32>(0.0);
    var total = 0.0;
    for (var i = -9; i < 10; i++) {
        let k = f32(i) / 9.0;
        // light above comes from lamps below, and the other way round
        let reach = select(run.y, run.x, k > 0.0);
        let y = v.uv.y + k * reach;
        let w = 1.0 - 0.75 * abs(k);
        if y > 0.0 && y < 1.0 {
            c += dye_at(vec2<f32>(v.uv.x, y)).rgb * w;
        }
        total += w;
    }
    return vec4<f32>(c / total, 1.0);
}

// --- the edit --- //

// The shot with its pillars of light.
fn blackout_seen(uv: vec2<f32>) -> vec3<f32> {
    let m = clamp(uv, vec2<f32>(0.001), vec2<f32>(0.999));
    return flow_at(m).rgb + textureSampleLevel(t_sim2, s_linear, m, 0.0).rgb * 1.35;
}

@fragment
fn fs_blackout(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let asp = aspect();
    let shot = blackout_shot();
    let n = l.cut.x + floor(l.seed);
    let age = l.cut.y;
    let hard = blackout_hard() * step(0.5, l.cut.x);
    let hook = l.cut.w;
    let tears = select(select(1.0, 1.7, l.knobs.z > 0.5), 0.0, l.knobs.z > 1.5);
    // how this shot came in: 0 highlights first, 1 torn, 2 through metal, 3 spun, 4 whipped
    let kind = i32(lucky(n, 61.0) * 4.99);
    let p = centred(v.uv);
    var uv = v.uv;

    // rows pulled out of the picture: on a torn cut, and in hooks on some of the beats
    let since = l.hit.z;
    let kick = step(0.5, hook) * step(0.55, lucky(l.hit.x, 13.0)) * smoothstep(0.35, 0.9, l.beat);
    let torn = max(select(0.0, smoothstep(0.26, 0.05, age), kind == 1), kick * 0.55) * hard * tears;
    var burnt = 0.0;
    if torn > 0.01 {
        let tick = floor(age * 24.0) + l.hit.x;
        let row = v.uv.y * 11.0 + 1.3 * noise1(v.uv.y * 7.0 + tick);
        let r = rand23(vec2<i32>(i32(floor(row)) * 3 + 1, i32(tick) * 7 + i32(n)));
        if r.x < torn * 0.75 {
            if r.y < 0.55 {
                // one column held across the row
                let hold = 0.5 + (r.z - 0.5) * 0.5 + blackout_side() * 0.18;
                uv.x = hold + (v.uv.x - hold) * 0.018;
                burnt = 0.55;
            } else {
                uv.x += (r.z - 0.5) * 0.3 * torn;
            }
        }
        let fine = rand2(vec2<i32>(i32(v.uv.y * 150.0), i32(tick)));
        uv.x += (fine - 0.5) * 0.035 * torn * step(0.6, fine);
    }

    // a spin or a whip leaves its blur on the first frames
    var c = vec3<f32>(0.0);
    let moving = smoothstep(0.32, 0.0, age) * hard;
    if moving > 0.01 && kind >= 3 {
        let grain = jitter(v.position.xy);
        for (var i = 0; i < 12; i++) {
            let k = ((f32(i) + grain) / 12.0 - 0.5) * moving * moving;
            var at = uv;
            if kind == 3 {
                at = uncentred(turn(p, k * 1.5 + moving * moving * 0.5) * (1.0 - 0.12 * moving));
            } else {
                at.x += k * 0.55;
            }
            c += blackout_seen(mirrored(at));
        }
        c /= 12.0;
    } else {
        c = blackout_seen(uv);
    }
    c *= 1.0 + burnt * 1.6;

    // highlights first: the dark parts of the shot are let in last
    if kind == 0 || shot == BLACKOUT_GARAGE {
        let gate = mix(1.0, 0.0, smoothstep(0.03, 0.62, age)) * hard;
        let y = pow(luma(c), 0.5);
        c *= mix(1.0, smoothstep(gate * 1.15 - 0.12, gate * 1.15 + 0.14, y), step(0.002, gate));
    }

    // scratched metal: flashed on a cut, or all over the film
    let scratchy = i32(l.knobs.w + 0.5);
    var plate = select(0.0, smoothstep(0.34, 0.02, age), kind == 2) * hard;
    if scratchy == 2 {
        plate = 0.0;
    }
    if plate > 0.01 || scratchy == 1 {
        let frame = floor(age * 15.0);
        let m = blackout_metal(p * 1.3 + vec2<f32>(frame * 3.7, n));
        let holes = smoothstep(1.0 - plate, 1.25 - plate, m + 0.32);
        c = mix(c, vec3<f32>(0.62, 0.7, 0.68) * m * 1.5, holes * plate);
        if scratchy == 1 {
            let still = blackout_metal(p * 1.1 + floor(l.time * 8.0) * 2.3);
            c = c * (0.72 + 0.45 * still) + vec3<f32>(0.5, 0.58, 0.55) * smoothstep(0.62, 0.95, still) * 0.09;
        }
    }

    // everything ends up one cold silver
    let tint = i32(l.knobs.y + 0.5);
    let y = luma(c);
    var cast_ = vec3<f32>(0.87, 1.04, 0.97);
    if tint == 1 {
        cast_ = vec3<f32>(0.5, 0.95, 1.12);
    } else if tint == 2 {
        cast_ = mix(vec3<f32>(1.0), lamp(0), 0.8) * 1.1;
    } else if tint == 3 {
        cast_ = vec3<f32>(1.5, 0.16, 0.13);
    }
    // lights burn out to white whatever the tint
    c = mix(c, y * cast_, select(0.78, 0.94, tint > 0) * (1.0 - 0.7 * smoothstep(1.2, 4.0, y)));
    c = max(c - 0.0035, vec3<f32>(0.0));

    // --- the words --- //
    let jolt = exp(-since * 45.0) * step(since, 0.12) * hard * tears;
    let strip = floor(v.uv.y * 40.0);
    let sr = rand2(vec2<i32>(i32(strip), i32(l.hit.y) + 3));
    let slip = (sr - 0.5) * 0.05 * jolt * step(0.55, rand2(vec2<i32>(i32(strip) + 70, i32(l.hit.y))));
    let w = words_at(vec2<f32>(v.uv.x + slip / asp, v.uv.y));
    let near = words_lod(v.uv, 5.2).a;
    let halo = luma(halo_at(v.uv));
    // the picture steps back behind them
    let wide = words_lod(v.uv, 6.0).a;
    let calm = smoothstep(0.0, 0.95, near * 0.9 + wide * 1.5 + halo * 0.9);
    c = mix(c, c / (1.0 + luma(c) * 34.0) * 0.8, calm);
    c += vec3<f32>(0.75, 0.9, 0.86) * halo * 0.05;
    c = mix(c, w.rgb * 1.55, w.a);
    return vec4<f32>(c, 0.0);
}
