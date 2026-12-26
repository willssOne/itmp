// STORM, round 3: one unbroken flight forward through a canyon of thundercloud. The cover hangs in the sky at its
// end. The walls never move; the camera only goes forward and drifts between four set-ups on the clock, no cuts.
// Lightning is light inside and behind the clouds: each strike is a 3D channel that lights the cloud around it
// with a steep falloff and self-shadowing, and its visible channel sits behind the walls. Nothing lights the words:
// a calm dark zone sits behind them and no bolt crosses them.


const storm_floor: f32 = -1.2;
const storm_gap: f32 = 3.0;
const storm_sky: vec3<f32> = vec3<f32>(26.0, 10.0, 4.6);
const storm_core: vec3<f32> = vec3<f32>(0.92, 0.95, 1.0);

// Memory (sim fs_storm_mind, 32 x 1 half-float pixels):
// 0: strike A (newest): (age s, beat number = seed, power, eye.z when struck)
// 1: strike B (the one before): the same
// 2: (kind of A, kind of B, sheet power, sheet eye.z); kinds: 1 crawler along the ceiling, 2 strike, 3 huge
// 3: (sheet age, sheet seed, last sheet slot, last beat number)
// 4: (hook, slow 0..1, settle 0..1 on long breaks, huge strike pending)
// 5: (distance flown while hooked, whole and fraction, last hook value, -)
// 6..17: the channel of A, in world space relative to its eye.z: trunk 0..5, branches 6..11
// 18..29: the channel of B, the same; 30: the sheet glow
fn storm_mem(i: i32) -> vec4<f32> {
    return textureLoad(t_flow, vec2<i32>(i, 0), 0);
}

// How far apart the walls stand, how fast the flight is and how much it strikes: the listener's to pick.
fn storm_width() -> f32 {
    let k = b_layer[0].knobs.z;
    return select(select(storm_gap, 7.0, k == 1.0), 1.5, k == 2.0);
}

fn storm_pace() -> f32 {
    let k = b_layer[0].knobs.y;
    return select(select(1.0, 3.2, k == 1.0), 0.3, k == 2.0);
}

// The shape of the clouds: towers left and right of the flight, a rolling deck below. >0 is inside.
fn storm_shape(p: vec3<f32>, gap: f32) -> f32 {
    let bend = sin(p.z * 0.11) * 1.1;
    let a = noise3(vec3<f32>(p.x * 0.23, p.y * 0.16, p.z * 0.23) + vec3<f32>(3.0, 7.0, 1.0));
    let b = noise3(p * vec3<f32>(0.62, 0.52, 0.62) + vec3<f32>(11.0, 0.0, 5.0));
    let side = abs(p.x - bend);
    let wall = smoothstep(gap * 0.45, gap * 1.75, side);
    let height = storm_floor + 1.0 + 8.2 * wall * smoothstep(0.34, 0.72, a) + 1.3 * b;
    return (height - p.y) * 0.42 + (b - 0.5) * 0.9 - 0.25;
}

// Billows eat into the shape: rounded lumps in several sizes, finer ones near the camera only.
fn storm_density(p: vec3<f32>, gap: f32, t: f32, octaves: i32) -> f32 {
    let base = storm_shape(p, gap);
    if base < -0.55 {
        return 0.0;
    }
    var q = p * 0.95 + vec3<f32>(0.0, -t * 0.10, t * 0.05);
    var lumps = 0.0;
    var k = 0.58;
    for (var i = 0; i < octaves; i++) {
        lumps += min(abs(noise3(q) * 2.0 - 1.0) * 1.7, 1.0) * k;
        q = q.yzx * 2.13 + vec3<f32>(1.7, 5.3, 2.9);
        k *= 0.50;
    }
    return sat((base - (0.92 - lumps * 0.98) * 0.86) * 2.9);
}

// The colour of the clouds is the cover's own, never a fixed one: `side` -1..1 and `high` 0..1 pick the part of the
// cover that hangs next to them, so a wall beside the red half of a cover is red. A black cover still gets light.
fn storm_tone(side: f32, high: f32) -> vec3<f32> {
    let whole = soft_at(vec2<f32>(0.5, 0.42)) + paint(0) * 0.15;
    let part = soft_at(vec2<f32>(0.5 + 0.36 * side, 0.72 - 0.5 * high));
    let c = vivid(mix(whole, part, 0.45) + lamp(0) * 0.006, 1.3);
    let y = max(luma(c), 0.004);
    return c * clamp(y, 0.10, 0.34) / y;
}

// The colour a strike leaves in the cloud around it: white, leaning to the cover's brightest colour.
fn storm_glow() -> vec3<f32> {
    let c = vivid(storm_tone(0.0, 0.5), 1.25);
    return mix(c / max(max(c.r, c.g), max(c.b, 0.001)), lamp(1), 0.25);
}

// The picture in the sky as seen along `d` from `o`: colour and how much of it is there.
fn storm_picture(o: vec3<f32>, d: vec3<f32>, seen: f32) -> vec4<f32> {
    if d.z < 0.05 {
        return vec4<f32>(0.0);
    }
    let at = o + d * (storm_sky.x / d.z);
    let ia = b_layer[0].image_px.x / max(b_layer[0].image_px.y, 1.0);
    let q = vec2<f32>(at.x / max(ia, 1.0), at.y - storm_sky.z) / storm_sky.y;
    let e = max(abs(q.x), abs(q.y));
    if e > 1.35 {
        return vec4<f32>(0.0);
    }
    let uv = vec2<f32>(0.5 + q.x * 0.5, 0.5 - q.y * 0.5);
    let fray = fbm(q * 2.2 + b_layer[0].time * 0.02, 4) - 0.5;
    let here = smoothstep(1.06, 0.80, e + fray * 0.42);
    let c = vivid(image_at(clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0))), 1.15);
    // A white cover stays a picture, not a lamp; a small light in the picture (far brighter than what is round it) shines.
    let shine = 1.0 + 2.2 * smoothstep(0.40, 0.80, luma(c) - luma(soft_at(uv)));
    return vec4<f32>(c * shine * (1.45 + 1.4 * luma(c)) / (1.0 + 1.3 * luma(c) * luma(c)) * seen, here);
}

// --- the flight --- //

// Forward only: the clock, the music's travel and the distance flown while hooked. Memory keeps `dist` exact.
fn storm_flight(t: f32, travel: f32, dist: f32) -> f32 {
    return 4.0 + (t * 0.95 + travel * 0.12 + dist) * storm_pace();
}

struct StormSet {
    up: f32,
    tilt: f32,
    lens: f32,
    aim: f32,
    roll: f32,
}

// Four set-ups for the camera, drifted between, never cut. The walls stay where they are.
fn storm_set(n: i32) -> StormSet {
    if n == 1 {
        return StormSet(0.80, 0.15, 0.89, -0.22, -0.04);
    }
    if n == 2 {
        return StormSet(1.45, 0.04, 0.92, 0.20, 0.03);
    }
    if n == 3 {
        return StormSet(0.92, 0.12, 0.95, 0.05, 0.0);
    }
    return StormSet(1.08, 0.08, 0.90, 0.0, 0.03);
}

struct StormView {
    eye: vec3<f32>,
    dir: vec3<f32>,
    gap: f32,
    words: f32,
    bend: f32,
    lens: f32,
    tilt: f32,
    roll: f32,
    ox: f32,
    hook: f32,
    settle: f32,
}

fn storm_view(uv: vec2<f32>) -> StormView {
    let l = b_layer[0];
    let m4 = storm_mem(4);
    let m5 = storm_mem(5);
    let t = l.time;
    // Set-ups drift into each other on the clock alone, over many seconds: nothing in the song can jerk the camera.
    let leg = t / 8.0;
    let n0 = i32(floor(leg));
    let f = smoothstep(0.0, 1.0, fract(leg));
    let a = storm_set(n0 % 4);
    let b = storm_set((n0 + 1) % 4);
    // The long-break settle lifts the view to the cover: at most a quarter a second through memory.
    let up = mix(a.up, b.up, f) + 0.7 * m4.y;
    let tilt = mix(a.tilt, b.tilt, f) + 0.10 * m4.y;
    let lens = mix(a.lens, b.lens, f) * (1.0 + 0.008 * sin(t * 0.13)) + 0.05 * m4.y;
    let aim = mix(a.aim, b.aim, f);
    let roll = mix(a.roll, b.roll, f) + 0.012 * sin(t * 0.3);
    let z = storm_flight(t, l.travel, m5.x + m5.y);
    let bend = sin(z * 0.11) * 1.1;
    let ox = 0.05 * cos(z * 0.11);
    let p = turn(centred(uv), roll);
    let box = l.text_box;
    let words = l.extra.y * (1.0 - smoothstep(-0.02, 0.20, max(max(box.x - uv.x, uv.x - box.z), max(box.y - uv.y, uv.y - box.w))));
    let dir = normalize(vec3<f32>(p.x + ox, p.y + tilt, lens));
    return StormView(vec3<f32>(bend + aim, up + 0.10 * sin(t * 0.5), z), dir, storm_width(), words, bend, lens, tilt, roll, ox, m4.x, m4.y);
}

// Where world point `at` lands on screen (centred) for the camera `c`: the inverse of the ray in storm_view.
fn storm_project(at: vec3<f32>, c: StormView) -> vec2<f32> {
    let d = at - c.eye;
    let z = max(d.z, 0.05);
    let q = vec2<f32>(d.x / z * c.lens - c.ox, d.y / z * c.lens - c.tilt);
    return turn(q, -c.roll);
}

// --- strikes --- //

// Trunk vertex `i` (0 top .. 5 bottom) of a strike, world space. Crawlers climb through the upper banks instead.
fn storm_trunk(s: f32, zE: f32, i: i32, kind: f32) -> vec3<f32> {
    let key = i32(s) * 13 + i32(kind) * 101;
    let r = rand23(vec2<i32>(key, 611));
    let rv = rand23(vec2<i32>(key + i * 3 + 1, 617));
    let side = select(-1.0, 1.0, r.z < 0.5);
    let zd = zE + mix(8.0, 16.0, r.x);
    let bd = sin(zd * 0.11) * 1.1;
    let lt = mix(3.0, 6.2, r.y);
    var top = vec3<f32>(bd + side * (lt + mix(-0.5, 1.2, rv.x)), 8.0, zd);
    var bot = vec3<f32>(bd + side * (lt - mix(0.4, 1.4, r.x)), mix(-0.3, 1.8, r.z), zd + mix(-0.6, 0.6, r.y));
    if kind > 2.5 {
        // The big one comes down close beside the opening, in full view.
        top = vec3<f32>(bd + side * (2.2 + rv.x), 7.4, zd);
        bot = vec3<f32>(bd + side * 2.6, -0.6, zd);
    }
    if kind < 1.5 {
        top = vec3<f32>(bd + side * mix(3.0, 4.2, r.y), mix(4.2, 5.8, r.x), zd);
        bot = vec3<f32>(bd + side * mix(2.2, 4.8, r.z), top.y + mix(0.6, 1.8, r.y), zd + 3.0);
    }
    let u = f32(i) / 5.0;
    let amp = select(0.70, 0.90, kind < 1.5) * sin(3.14159265 * u);
    let jit = (rv - 0.5) * vec3<f32>(amp * 1.6, amp * 0.5, amp * 0.8);
    return mix(top, bot, u) + jit;
}

// Vertex `j` (0..2) of branch `b` (0..1), starting at trunk vertex 1 or 3.
fn storm_branch(s: f32, zE: f32, b: i32, j: i32, kind: f32) -> vec3<f32> {
    let key = i32(s) * 13 + i32(kind) * 101;
    let r = rand23(vec2<i32>(key + 7 + b * 11, 619));
    let rv = rand23(vec2<i32>(key + 9 + b * 11 + j, 621));
    let root = storm_trunk(s, zE, 1 + 2 * b, kind);
    let side = select(-1.0, 1.0, r.x < 0.5);
    let dv = normalize(vec3<f32>(side * (0.6 + 0.6 * r.y), -0.8 - 0.4 * r.z, (r.z - 0.5) * 0.8));
    let len = mix(0.9, 2.0, r.y) * select(1.0, 1.4, kind > 2.5);
    let u = f32(j) / 2.0;
    return root + dv * len * u + (rv - 0.5) * 0.22 * sin(3.14159265 * u + 0.4);
}

// One pixel of the channel memory: vertex k (0..11) of a strike.
fn storm_vertex(k: i32, s: f32, zE: f32, kind: f32) -> vec4<f32> {
    var p: vec3<f32>;
    if k < 6 {
        p = storm_trunk(s, zE, k, kind);
    } else {
        let q = k - 6;
        p = storm_branch(s, zE, q / 3, q % 3, kind);
    }
    return vec4<f32>(p.x, p.y, p.z - zE, 1.0);
}

// Where a sheet glow sits: deep inside a far bank.
fn storm_sheet_at(s: f32, zE: f32) -> vec3<f32> {
    let r = rand23(vec2<i32>(i32(s), 701));
    let zd = zE + mix(11.0, 20.0, r.x);
    let side = select(-1.0, 1.0, r.y < 0.5);
    return vec3<f32>(sin(zd * 0.11) * 1.1 + side * mix(2.0, 5.5, r.z), mix(0.5, 4.5, r.y), zd);
}

// A vertex of the channel memory in world space.
fn storm_world(ix: i32, zE: f32) -> vec3<f32> {
    let v = storm_mem(ix);
    return vec3<f32>(v.x, v.y, zE + v.z);
}

// Light for a strike's channel at age `a`, as (channel, afterglow): a stuttering leader, one main stroke,
// two or three weaker restrikes, then an afterglow in the cloud for half a second or so.
fn storm_strike_light(a: f32, pw: f32, kind: f32) -> vec2<f32> {
    if kind < 0.5 || a > 1.4 {
        return vec2<f32>(0.0);
    }
    let big = select(1.0, 1.5, kind > 2.5);
    let re = select(1.0, 0.4, kind < 1.5);
    let lead = (exp(-((a - 0.012) / 0.006) * ((a - 0.012) / 0.006)) * 0.7 + exp(-((a - 0.032) / 0.008) * ((a - 0.032) / 0.008)) * 0.55) * step(a, 0.05);
    let main = smoothstep(0.04, 0.056, a) * exp(-max(a - 0.056, 0.0) * 10.0);
    let r1 = 0.42 * re * smoothstep(0.15, 0.165, a) * exp(-max(a - 0.165, 0.0) * 24.0);
    let r2 = 0.30 * re * smoothstep(0.26, 0.275, a) * exp(-max(a - 0.275, 0.0) * 20.0);
    let r3 = 0.18 * re * smoothstep(0.35, 0.365, a) * exp(-max(a - 0.365, 0.0) * 18.0);
    let channel = (lead + main + r1 + r2 + r3) * pw * big;
    let after = 0.30 * smoothstep(0.0, 0.03, a) * exp(-a * 3.6) * pw * big;
    return vec2<f32>(channel, after);
}

// Sheet lightning in a far bank: two soft flickers, no channel.
fn storm_sheet_light(a: f32, pw: f32) -> f32 {
    if a > 0.9 {
        return 0.0;
    }
    return pw * (smoothstep(0.0, 0.03, a) * exp(-a * 8.0) + 0.45 * smoothstep(0.10, 0.13, a) * exp(-max(a - 0.13, 0.0) * 9.0));
}

struct StormLive {
    flash: vec3<f32>,   // light now of strike A, strike B and the sheet (channel plus afterglow)
    stroke: vec2<f32>,  // the visible channel of A and B
    kind: vec2<f32>,
    age: vec2<f32>,
    zeye: vec3<f32>,    // eye.z when A, B and the sheet were struck
}

fn storm_live() -> StormLive {
    let m0 = storm_mem(0);
    let m1 = storm_mem(1);
    let m2 = storm_mem(2);
    let m3 = storm_mem(3);
    let ca = storm_strike_light(m0.x, m0.z, m2.x);
    let cb = storm_strike_light(m1.x, m1.z, m2.y);
    let cs = storm_sheet_light(m3.x, m2.z);
    return StormLive(vec3<f32>(ca.x + ca.y, cb.x + cb.y, cs), vec2<f32>(ca.x, cb.x), vec2<f32>(m2.x, m2.y), vec2<f32>(m0.x, m1.x), vec3<f32>(m0.w, m1.w, m2.w));
}

// The light of a channel and the points that light the cloud: three on the channel, and its middle again.
fn storm_points(base: i32, zE: f32) -> array<vec3<f32>, 4> {
    return array<vec3<f32>, 4>(storm_world(base + 1, zE), storm_world(base + 3, zE), storm_world(base + 5, zE), storm_world(base + 3, zE));
}

// The strike's light at `at`: steep falloff with distance from its points; lumps facing the channel blaze,
// their far sides and the crevices stay dark.
fn storm_lit(at: vec3<f32>, pts: array<vec3<f32>, 4>, power: f32, t: f32, gap: f32) -> f32 {
    if power < 0.003 {
        return 0.0;
    }
    var sum = 0.0;
    for (var k = 0; k < 3; k++) {
        let v = pts[k] - at;
        let r2 = dot(v, v);
        sum += exp(-sqrt(r2) * 0.30) / (0.65 + 0.6 * r2);
    }
    if sum * power < 0.015 {
        return sum * power * 0.3;
    }
    let to = pts[3] - at;
    let la = storm_density(at + normalize(to + vec3<f32>(0.0, 0.0001, 0.0)) * 0.38, gap, t, 2);
    return sum * power * (0.10 * exp(-0.7 * la) + 0.90 * exp(-3.4 * la));
}

// How much of the channel at depth `z` shows through the cloud in front of it.
fn storm_through(c: StormView, z: f32, t: f32, noise: f32) -> f32 {
    let far = min((z - c.eye.z) / max(c.dir.z, 0.2), 20.0);
    let ds = (far - 2.0) / 7.0;
    var sum = 0.0;
    for (var i = 0; i < 7; i++) {
        sum += storm_density(c.eye + c.dir * (2.0 + ds * (f32(i) + noise)), c.gap, t, 2);
    }
    return exp(-sum * ds * 0.8);
}

// The light of the channel as seen from the camera: core and glow, for pixel `p` (centred). `grow` 0..1 reveals it.
fn storm_stroke(p: vec2<f32>, c: StormView, base: i32, zE: f32, kind: f32, grow: f32) -> vec2<f32> {
    var core = 0.0;
    var glow = 0.0;
    let radius = select(0.038, 0.062, kind > 2.5);
    // Kinks in several sizes, fixed to the channel: the distance is measured from a shaken point.
    let top = storm_world(base, zE);
    let z = max(top.z - c.eye.z, 2.0);
    let q = (p - storm_project(top, c)) * z / c.lens;
    var warp = vec2<f32>(0.0);
    var f = 1.3;
    var amp = 0.50;
    for (var o = 0; o < 4; o++) {
        warp += (vec2<f32>(noise2(q * f + top.x * 7.0), noise2(q * f + 31.0 + top.x * 3.0)) - 0.5) * amp;
        f *= 2.3;
        amp *= 0.44;
    }
    let pk = p + warp * vec2<f32>(1.0, 0.55) * c.lens / z;
    for (var i = 0; i < 5; i++) {
        if f32(i) / 5.0 < grow {
            let a = storm_project(storm_world(base + i, zE), c);
            let b = storm_project(storm_world(base + i + 1, zE), c);
            let g = storm_seg(pk, a, b, c, storm_world(base + i, zE).z, radius * (1.25 - 0.13 * f32(i)));
            core = max(core, exp(-(g.x * g.x) / (g.y * g.y)));
            glow = max(glow, pow(g.y * 7.0 / (g.x + g.y * 7.0), 2.0));
        }
    }
    if grow > 0.5 {
        for (var b = 0; b < 2; b++) {
            for (var j = 0; j < 2; j++) {
                let i0 = base + 6 + b * 3 + j;
                let a = storm_project(storm_world(i0, zE), c);
                let bb = storm_project(storm_world(i0 + 1, zE), c);
                let g = storm_seg(pk, a, bb, c, storm_world(i0, zE).z, radius * (0.55 - 0.2 * f32(j)));
                let tip = 1.0 - 0.35 * f32(j);
                core = max(core, 0.6 * tip * exp(-(g.x * g.x) / (g.y * g.y)));
                glow = max(glow, 0.45 * tip * pow(g.y * 5.0 / (g.x + g.y * 5.0), 2.0));
            }
        }
    }
    return vec2<f32>(core, glow);
}

// Distance from `p` to the projected segment a..b, and the segment's width on screen at its depth.
fn storm_seg(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, c: StormView, depth: f32, radius: f32) -> vec2<f32> {
    let ab = b - a;
    let h = clamp(dot(p - a, ab) / max(dot(ab, ab), 1e-8), 0.0, 1.0);
    let d = length(p - a - ab * h);
    let z = max(depth - c.eye.z, 0.5);
    return vec2<f32>(d, max(radius * c.lens / z, 0.0005));
}

// --- the memory pass --- //

// Every frame: the strikes, the sheet lightning, the slow hook, the settle on long breaks and the flight distance.
@fragment
fn fs_storm_mind(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let ix = i32(v.position.x);
    let dt = clamp(l.extra.w, 0.0, 0.1);
    let m0 = storm_mem(0);
    let m1 = storm_mem(1);
    let m2 = storm_mem(2);
    let m3 = storm_mem(3);
    let m4 = storm_mem(4);
    let m5 = storm_mem(5);
    let hk = l.cut.w;
    // 0 as the song asks, 1 all the time, 2 only the big ones, 3 none.
    let often = l.knobs.x;
    let quiet = select(0.0, 1.0, l.focus > 0.85 && l.extra.y < 0.2);

    // The hook eases over seconds, never a step; the flight is a little faster while it lasts.
    let hook = m4.x + (hk - m4.x) * (1.0 - exp(-dt * 1.6));
    // Long breaks: four seconds without words and the view settles up on the cover, at most a quarter a second.
    let brk = min(select(0.0, m4.z + dt, quiet > 0.5), 30.0);
    let want = smoothstep(4.0, 7.0, brk);
    let settle = clamp(m4.y + clamp((want - m4.y) * dt * 1.0, -0.10 * dt, 0.25 * dt), 0.0, 1.0);

    var dhi = m5.x;
    var dlo = m5.y + dt * 0.5 * hook;
    if dlo >= 1.0 {
        let w = floor(dlo);
        dhi += w;
        dlo -= w;
    }
    let zE = storm_flight(l.time, l.travel, dhi + dlo);

    // Beats: a strike on most hooked beats, on the strong ones in verses; the first beat of a hook is a huge one.
    let hit = floor(l.hit.x);
    let fresh = hit > m3.w + 0.5;
    var pend = m4.w;
    if hk > 0.5 && m5.z <= 0.5 {
        pend = 1.0;
    }
    var kind = 0.0;
    var pw = 0.0;
    if fresh && m0.x > 0.40 && often < 2.5 {
        let r = rand23(vec2<i32>(i32(hit), 911));
        let strong = smoothstep(0.30, 0.65, l.bass);
        if hk > 0.5 {
            if pend > 0.5 {
                kind = 3.0;
                pw = 1.0;
                pend = 0.0;
            } else if r.x < select(0.80, 0.0, often > 1.5) || often == 1.0 {
                kind = select(2.0, 1.0, r.y < 0.22);
                pw = mix(0.70, 1.00, r.z);
            }
        } else if often == 1.0 || (often < 0.5 && quiet < 0.5 && (r.x < 0.34 + 0.40 * strong || m0.x > 1.6)) {
            kind = select(select(2.0, 1.0, r.y < 0.30), 3.0, often == 1.0 && r.x > 0.8);
            pw = mix(0.60, 0.95, r.z);
        }
    }
    var A = vec4<f32>(m0.x + dt, m0.y, m0.z, m0.w);
    var B = vec4<f32>(m1.x + dt, m1.y, m1.z, m1.w);
    var kA = m2.x;
    var kB = m2.y;
    if kind > 0.0 {
        B = A;
        kB = kA;
        A = vec4<f32>(0.0, hit, pw, zE);
        kA = kind;
        if kind > 2.5 {
            B = vec4<f32>(-0.30, hit + 977.0, 0.7, zE);
            kB = 2.0;
        }
    }
    A.x = min(A.x, 2.0);
    B.x = min(B.x, 2.0);

    // Sheet lightning: a few times a second at most, more in hooks, rarely in breaks.
    let slot = floor(l.time * 2.3);
    var lastSlot = m3.z;
    var sA = m3.x + dt;
    var sSeed = m3.y;
    var sPow = m2.z;
    var sZ = m2.w;
    if slot != lastSlot {
        let q = rand23(vec2<i32>(i32(slot), 133));
        let chance = select(select(0.40, 0.55, hk > 0.5), 0.15, quiet > 0.5);
        if q.x < chance * select(1.0, select(1.5, 0.0, often > 1.5), often > 0.5) {
            sA = 0.0;
            sSeed = slot;
            sPow = mix(0.6, 1.3, q.y);
            sZ = zE;
        }
        lastSlot = slot;
    }
    sA = min(sA, 2.0);

    if ix == 0 {
        return A;
    }
    if ix == 1 {
        return B;
    }
    if ix == 2 {
        return vec4<f32>(kA, kB, sPow, sZ);
    }
    if ix == 3 {
        return vec4<f32>(sA, sSeed, lastSlot, hit);
    }
    if ix == 4 {
        return vec4<f32>(hook, settle, brk, pend);
    }
    if ix == 5 {
        return vec4<f32>(dhi, dlo, hk, 0.0);
    }
    if ix == 30 {
        let q = storm_sheet_at(sSeed, sZ);
        return vec4<f32>(q.x, q.y, q.z - sZ, 1.0);
    }
    if ix >= 6 && ix < 18 {
        return storm_vertex(ix - 6, A.y, A.w, kA);
    }
    if ix >= 18 && ix < 30 {
        return storm_vertex(ix - 18, B.y, B.w, kB);
    }
    return vec4<f32>(0.0);
}

// --- the clouds --- //

// The clouds: their own light from the cover and the lamps, and the strikes from inside and behind.
@fragment
fn fs_storm_cloud(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let t = l.time;
    let c = storm_view(v.uv);
    let eye = c.eye;
    let dir = c.dir;
    let gap = c.gap;
    let seen = 0.80 + 0.25 * l.energy;
    let live = storm_live();
    let light_c = storm_glow();
    let pa = storm_points(6, live.zeye.x);
    let pb = storm_points(18, live.zeye.y);
    let ps = array<vec3<f32>, 4>(storm_world(30, live.zeye.z), storm_world(30, live.zeye.z), storm_world(30, live.zeye.z), storm_world(30, live.zeye.z));
    let warm = lamp(0) * (0.16 + 0.22 * l.bass * l.bass);

    var through = 1.0;
    var light = vec3<f32>(0.0);
    var s = 0.25 + 0.30 * rand2(vec2<i32>(v.position.xy) + vec2<i32>(i32(l.extra.x) * 37, i32(l.extra.x) * 91));
    // The cover's light comes from above and in front, raking the lumps.
    let toward = normalize(vec3<f32>(0.0, storm_sky.z + 3.0, 12.0));
    var fine = false;
    var last = 0.0;
    for (var i = 0; i < 46; i++) {
        let at3 = eye + dir * s;
        if at3.y > 10.5 || s > 25.0 {
            break;
        }
        let octaves = select(select(2, 3, s < 12.0), 4, s < 5.0);
        var d = storm_density(at3, gap, t, octaves);
        // The lane the words hang in stays clear, but wisps reach into it.
        if s * dir.z < 3.7 {
            d *= 1.0 - 0.88 * c.words;
        }
        d *= smoothstep(0.15, 1.1, s);
        // Coming out of clear air: go back and enter the cloud with small steps, so its edge is clean.
        if d > 0.012 && !fine {
            fine = true;
            s -= last * 0.85;
            last = 0.0;
            continue;
        }
        fine = d > 0.012;
        let step_ = select(0.20 + s * 0.085, 0.075 + s * 0.040, fine);
        if d > 0.012 {
            let la = storm_density(at3 + toward * 0.32, gap, t, 2);
            let lb = storm_density(at3 + toward * 1.0, gap, t, 1);
            let sun = exp(-(la * 2.0 + lb * 2.4 + d * 0.4));
            let powder = 1.0 - exp(-d * 5.0);
            let ahead = pow(sat(dot(dir, toward)), 6.0);
            let above = sat((at3.y - storm_floor) * 0.14);
            let tone = storm_tone(clamp((at3.x - c.bend) * 0.22, -1.0, 1.0), sat(above * 1.4));
            var lit = tone * seen * sun * (1.1 + 5.5 * ahead) * powder * 1.35;
            lit += (tone * 0.075 + paint(3) * 0.012) * (0.12 + above) * (1.0 - la * 0.75);
            lit *= 0.20 + 0.80 * smoothstep(0.8, 5.5, s);
            // The strikes light the cloud from inside, with a steep falloff and shadows.
            let bolt = storm_lit(at3, pa, live.flash.x, t, gap) + storm_lit(at3, pb, live.flash.y, t, gap) + storm_lit(at3, ps, live.flash.z, t, gap);
            lit += mix(light_c, storm_core, 0.75 * sat(bolt * 0.9 - 0.2)) * bolt * (0.3 + 0.7 * powder) * 36.0 * (1.0 - 0.35 * c.words) / (1.0 + bolt * 1.1);
            // The warm glow of the lights in the picture, low at the far end of the canyon.
            let ed = (at3 - vec3<f32>(c.bend, 0.2, eye.z + 10.0)) * vec3<f32>(0.8, 1.2, 0.6);
            lit += warm * 3.0 / (1.5 + dot(ed, ed)) * (1.0 - 0.75 * la) * powder;
            let a = 1.0 - exp(-d * step_ * 6.5);
            let haze = exp(-s * 0.050);
            light += through * a * mix(tone * seen * 0.030, lit, haze);
            through *= 1.0 - a;
            if through < 0.025 {
                through = 0.0;
                break;
            }
        }
        s += step_;
        last = step_;
    }
    var out = vec4<f32>(light, through);
    // Settles over a few frames, which smooths the grain of the march.
    if l.extra.x > 1.5 {
        let flash = live.flash.x + live.flash.y + live.flash.z;
        out = mix(textureSampleLevel(t_dye, s_linear, v.uv, 0.0), out, 0.34 + 0.3 * smoothstep(0.1, 0.6, flash));
    }
    return out;
}

@fragment
fn fs_storm(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let p = centred(v.uv);
    let c = storm_view(v.uv);
    let dir = c.dir;
    let seen = 0.80 + 0.25 * l.energy;
    let tone = storm_tone(0.0, 0.6);
    let live = storm_live();
    let light_c = storm_glow();
    let flash = live.flash.x + live.flash.y + live.flash.z;

    // The sky behind everything, and the picture in it.
    var back = (tone * 0.014 + paint(3) * 0.008) * (1.0 + 1.6 * exp(-abs(dir.y) * 5.0));
    let sky_eye = vec3<f32>(c.eye.x * 0.15 - c.bend * 0.15, c.eye.y, 0.0);
    let pic = storm_picture(sky_eye, dir, seen);
    let at = sky_eye.xy + dir.xy * (storm_sky.x / max(dir.z, 0.05));
    let off = max(length((at - vec2<f32>(0.0, storm_sky.z)) / storm_sky.y) - 0.7, 0.0);
    back += tone * seen * 0.20 * exp(-off * 1.9);
    back = mix(back, pic.rgb, pic.a);
    back *= 1.0 + 0.12 * min(flash, 1.5);

    // The channels, behind the walls: the walls hide them where they are thick.
    var channel = vec3<f32>(0.0);
    // Five taps take the last speckle off the march.
    let px = 1.1 / vec2<f32>(textureDimensions(t_dye, 0));
    let cloud = textureSampleLevel(t_dye, s_linear, v.uv, 0.0) * 0.28
        + (textureSampleLevel(t_dye, s_linear, v.uv + vec2<f32>(px.x, px.y * 0.4), 0.0) + textureSampleLevel(t_dye, s_linear, v.uv + vec2<f32>(-px.x * 0.4, px.y), 0.0)
        + textureSampleLevel(t_dye, s_linear, v.uv - vec2<f32>(px.x, px.y * 0.4), 0.0) + textureSampleLevel(t_dye, s_linear, v.uv - vec2<f32>(-px.x * 0.4, px.y), 0.0)) * 0.18;
    var col = back * (1.0 - 0.45 * c.words) * cloud.a + cloud.rgb;
    // The sky's light catches the thin edges of the silhouette.
    let edge = cloud.a * (1.0 - cloud.a) * 4.0;
    col += tone * seen * 0.11 * edge * exp(-off * 1.3) * (1.0 - c.words);

    let near_words = words_lod(v.uv, 4.6).a;
    // The channels, in the depth of the cloud: what is in front of them hides or veils them.
    let noise = rand2(vec2<i32>(v.position.xy));
    // Behind the words a channel is only a faint ghost.
    let calm = (1.0 - 0.55 * c.words) * (1.0 - smoothstep(0.0, 0.25, near_words));
    for (var k = 0; k < 2; k++) {
        let stroke = select(live.stroke.x, live.stroke.y, k == 1);
        if stroke < 0.003 {
            continue;
        }
        let base = select(6, 18, k == 1);
        let zE = select(live.zeye.x, live.zeye.y, k == 1);
        let g = storm_stroke(p, c, base, zE, select(live.kind.x, live.kind.y, k == 1), clamp(select(live.age.x, live.age.y, k == 1) / 0.05, 0.0, 1.0));
        if g.x + g.y < 0.035 {
            continue;
        }
        let shows = storm_through(c, storm_world(base + 3, zE).z, l.time, noise);
        channel += (storm_core * g.x * 30.0 * (0.035 + 0.965 * shows) + light_c * max(g.y - 0.035, 0.0) * 1.5 * (0.3 + 0.7 * shows)) * stroke * calm;
    }

    // The words in the gap: a calm, dark zone behind them, nothing of the flash on them.
    col *= 1.0 - 0.35 * c.words;
    // Whatever flashes behind the words is held down to a soft level.
    col /= 1.0 + 2.2 * c.words * luma(col);
    let near = near_words;
    col *= 1.0 - 0.60 * smoothstep(0.02, 0.40, near);
    col += halo_at(v.uv) * (0.05 + 0.18 * (1.0 - cloud.a));
    // The channel itself stays white-hot next to the words; it is gone where a letter is.
    col += channel;
    // Nothing passes in front of the words: they keep one brightness.
    return vec4<f32>(col, 1.0);
}
