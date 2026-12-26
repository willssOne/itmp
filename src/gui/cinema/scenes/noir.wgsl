// NOIR: a corner of an office at night. The back wall is z = 0, the wall with the window is x = noir_SIDE. Every light is
// a point outside that window, and its light is followed through the glass and the slats, so shadows move the way they must.
// The words are thrown on the walls by a projector that stands beside the camera: they bend where the room does.

const noir_SIDE: f32 = 0.80;
const noir_DESK: f32 = -0.17;
const noir_TIP: vec3<f32> = vec3<f32>(0.123, -0.112, 0.62);     // the cigarette's glowing end

fn noir_state(i: i32) -> vec4<f32> {
    return textureSampleLevel(t_flow, s_linear, vec2<f32>((f32(i) + 0.5) / 4.0, 0.5), 0.0);
}

// x: seconds the hook has lasted; y: seconds since the last lightning; z: the beat that threw it; w: hook a moment ago.
// second: x the headlights' place 0..1 (beyond 1 = gone), y seconds till the next car.
@fragment
fn fs_noir_state(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let dt = min(l.extra.w, 0.1);
    let i = i32(v.uv.x * 4.0);
    if l.extra.x < 2.0 {
        return select(vec4<f32>(0.0, 50.0, 0.0, 0.0), vec4<f32>(0.0, 0.0, 0.0, 0.0), i == 1);
    }
    let a = noir_state(0);
    if i == 0 {
        var s = a;
        s.x += dt;
        s.y += dt;
        if l.cut.w > 0.3 && a.w <= 0.3 {
            s.x = 0.0;
            s.y = 0.0;
            s.z = l.hit.x;
        } else if l.cut.w > 0.5 && l.hit.x >= a.z + 8.0 && a.y > 6.0 {
            s.y = 0.0;
            s.z = l.hit.x;
        }
        s.w = l.cut.w;
        return s;
    }
    if i == 1 {
        var s = noir_state(1);
        let often = l.knobs.y > 1.5;
        s.x += dt / select(4.6, 5.4, often);
        if s.x > select(2.9, 1.1, often) {
            s.x = 0.0;
            s.y += 1.0;
        }
        return s;
    }
    return vec4<f32>(0.0);
}

// --- the window --- //

// How much of a row of bars (open share `d`) shows through at x when blurred by +-w. Exact, so it never shimmers.
fn noir_bars(x: f32, d: f32, w: f32) -> f32 {
    let a = x - w;
    let b = x + w;
    let ia = floor(a) * d + min(fract(a), d);
    let ib = floor(b) * d + min(fract(b), d);
    return (ib - ia) / (2.0 * w);
}

fn noir_box(x: f32, lo: f32, hi: f32, w: f32) -> f32 {
    return sat((x - lo) / (2.0 * w) + 0.5) * sat((hi - x) / (2.0 * w) + 0.5);
}

// Water on the glass: x how thick (a lens), y how much of a drop.
fn noir_water(g: vec2<f32>, t: f32) -> f32 {
    var sum = 0.0;
    for (var k = 0; k < 2; k++) {
        let s = 19.0 + 15.0 * f32(k);
        let x = g.x * s + f32(k) * 5.3;
        let c = floor(x);
        let r = rand23(vec2<i32>(i32(c), 31 + k));
        let speed = 0.10 + 0.22 * r.y;
        let y = g.y + t * speed;
        let bend = (noise1(g.y * 14.0 + r.x * 90.0) - 0.5) * 0.55 + (noise1(g.y * 41.0 + r.z * 50.0) - 0.5) * 0.2;
        let d = abs(fract(x) - 0.5 - bend * 0.8);
        // runs: a heavy head and a thinning tail, broken into beads
        let run = fract(y * (0.7 + 0.5 * r.z) + r.x);
        let bead = 0.55 + 0.45 * noise1(g.y * 70.0 + r.y * 40.0);
        let wide = mix(0.05, 0.17, smoothstep(0.24, 0.0, run)) * bead;
        sum += smoothstep(wide, wide * 0.25, d) * smoothstep(1.0, 0.0, run) * step(0.25, r.z);
    }
    return sum;
}

// What part of the light gets through the window at g = (z, y).
fn noir_gate(g: vec2<f32>, w: f32, wet: f32) -> f32 {
    let l = b_layer[0];
    if l.knobs.y > 0.5 && l.knobs.y < 1.5 {
        // an extractor fan in a round hole
        let q = g - vec2<f32>(0.56, 0.17);
        let r = length(q);
        if r > 0.6 {
            return 0.0;
        }
        let a = atan2(q.y, q.x) - l.travel * 0.55;
        let n = a / TAU * 5.0 + r * 0.6;
        let blade = 1.0 - noir_bars(n, 0.52, max(w * 5.0 / (TAU * max(r, 0.05)), 0.004));
        let hole = sat((0.44 - r) / (2.0 * w) + 0.5);
        let hub = sat((r - 0.085) / (2.0 * w) + 0.5);
        let ring = 1.0 - sat((0.012 + w - abs(r - 0.27)) / (2.0 * w)) * min(1.0, 0.012 / w);
        return hole * hub * ring * mix(1.0, blade, 1.0);
    }
    // the blinds hang a little crooked and one slat is bent
    let y = g.y + (g.x - 0.5) * 0.012 + 0.008 * smoothstep(0.35, 0.0, abs(g.x - 0.62)) * smoothstep(0.05, 0.0, abs(g.y - 0.21));
    let pitch = 0.046;
    let slats = noir_bars(y / pitch, 0.56, max(w / pitch, 0.01));
    let hole = noir_box(g.x, 0.12, 0.98, w) * noir_box(g.y, -0.26, 0.56, w);
    let bar = 1.0 - noir_box(g.x, 0.535, 0.565, w) * min(1.0, 0.03 / (2.0 * w) + 0.3);
    let cord = 1.0 - 0.75 * (noir_box(g.x, 0.262, 0.267, w) + noir_box(g.x, 0.828, 0.833, w)) * min(1.0, 0.005 / w);
    return hole * bar * cord * slats;
}

// Light arriving at `p` from `s` outside, 0..1. `size` is how big the source is.
fn noir_through(p: vec3<f32>, s: vec3<f32>, size: f32, least: f32) -> f32 {
    let t = (noir_SIDE - p.x) / (s.x - p.x);
    if t <= 0.0 {
        return 0.0;
    }
    let g = p + (s - p) * t;
    return noir_gate(g.zy, max(size * t, least), 0.0);
}

struct noir_Light {
    street: vec3<f32>,
    car: vec3<f32>,
    street_i: f32,
    car_i: f32,
    bolt: f32,
    colour: vec3<f32>,
    hue: f32,       // 1 when there is a colour at all
    hook: f32,
}

fn noir_flash(t: f32) -> f32 {
    // two strokes, then the sky fades
    return smoothstep(0.0, 0.03, t) * (exp(-t * 7.0) + 0.8 * smoothstep(0.32, 0.36, t) * exp(-max(t - 0.36, 0.0) * 3.2));
}

fn noir_light() -> noir_Light {
    let l = b_layer[0];
    var o: noir_Light;
    let a = noir_state(0);
    let c = noir_state(1);
    let sway = 0.05 * sin(l.time * 0.21);
    o.street = vec3<f32>(3.2, 0.62 + 0.5 * sway, 1.75 + sway * 2.0);
    let k = sat(c.x);
    o.car = vec3<f32>(3.4, 0.30, mix(-0.4, 6.5, k * k * (3.0 - 2.0 * k)));
    o.car_i = smoothstep(0.0, 0.18, c.x) * smoothstep(1.0, 0.72, c.x) * 1.5;
    o.street_i = 1.0;
    if l.knobs.y > 1.5 {
        o.street_i = 0.28;
        o.car_i *= 1.35;
    } else if l.knobs.y > 0.5 {
        o.car_i = 0.0;
        o.street_i = 1.25;
    }
    o.street_i *= 0.86 + 0.24 * l.bass;
    o.bolt = noir_flash(a.y) * step(a.y, 4.0);
    o.hook = smoothstep(0.0, 1.0, l.cut.w);
    var best = lamp(0);
    var most = -1.0;
    for (var i = 0; i < 5; i++) {
        let p = paint(i);
        let hi = max(p.r, max(p.g, p.b));
        let s = (hi - min(p.r, min(p.g, p.b))) * (0.25 + 0.75 * hi / (hi + 0.05));
        if s > most {
            most = s;
            best = p;
        }
    }
    best = vivid(best, 2.2);
    best /= max(max(best.r, max(best.g, best.b)), 0.001);
    o.colour = mix(vec3<f32>(0.95, 0.06, 0.05), best, step(0.03, most));
    o.hue = 1.0;
    if l.knobs.x > 1.5 {
        o.colour = vec3<f32>(0.8);
        o.hue = 0.0;
    } else if l.knobs.x > 0.5 {
        o.colour = vec3<f32>(1.0, 0.018, 0.03);
    }
    return o;
}

// --- the smoke --- //
// It lives on an upright sheet through the ashtray: x -1..1, y from -0.2 to 0.9.

fn noir_sheet(uv: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(uv.x * 2.0 - 1.0, 0.9 - uv.y * 1.1);
}

fn noir_unsheet(p: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(p.x * 0.5 + 0.5, (0.9 - p.y) / 1.1);
}

fn noir_stream(p: vec2<f32>, t: f32) -> f32 {
    let h = max(p.y - noir_TIP.y, 0.0);
    let q = vec2<f32>(p.x, p.y - t * 0.13);
    let a = noise3(vec3<f32>(q * 3.6, t * 0.16)) - 0.5;
    let b = noise3(vec3<f32>(q * 9.0 + 7.0, t * 0.30)) - 0.5;
    let c = noise3(vec3<f32>(q * 21.0 + 3.0, t * 0.5)) - 0.5;
    return a * 0.115 * smoothstep(0.02, 0.45, h) + b * 0.052 * smoothstep(0.08, 0.34, h) + c * 0.013 * smoothstep(0.14, 0.4, h);
}

@fragment
fn fs_noir_wind(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let p = noir_sheet(v.uv);
    let t = l.time;
    let e = 0.006;
    let dx = noir_stream(p + vec2<f32>(e, 0.0), t) - noir_stream(p - vec2<f32>(e, 0.0), t);
    let dy = noir_stream(p + vec2<f32>(0.0, e), t) - noir_stream(p - vec2<f32>(0.0, e), t);
    var u = vec2<f32>(dy, -dx) / (2.0 * e);
    u += vec2<f32>(-0.012, 0.15 + 0.05 * l.energy);
    return vec4<f32>(u * (0.85 + 0.5 * l.bass), 0.0, 1.0);
}

fn noir_smoke(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t_sim2, s_linear, uv, 0.0);
}

fn noir_cubic(uv: vec2<f32>) -> vec4<f32> {
    let size = vec2<f32>(960.0, 528.0);
    let at = uv * size;
    let base = floor(at - 0.5) + 0.5;
    let f = at - base;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w12 = w1 + w2;
    let a = (base - 1.0) / size;
    let b = (base + w2 / w12) / size;
    let c = (base + 2.0) / size;
    var s = noir_smoke(b) * w12.x * w12.y;
    s += noir_smoke(vec2<f32>(a.x, b.y)) * w0.x * w12.y + noir_smoke(vec2<f32>(c.x, b.y)) * w3.x * w12.y;
    s += noir_smoke(vec2<f32>(b.x, a.y)) * w12.x * w0.y + noir_smoke(vec2<f32>(b.x, c.y)) * w12.x * w3.y;
    return max(s / (w12.x * w12.y + (w0.x + w3.x) * w12.y + w12.x * (w0.y + w3.y)), vec4<f32>(0.0));
}

fn noir_wind(p: vec2<f32>) -> vec2<f32> {
    return dye_at(noir_unsheet(p)).xy;
}

@fragment
fn fs_noir_smoke(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let dt = min(l.extra.w, 0.05);
    let p = noir_sheet(v.uv);
    let m = p - noir_wind(p) * dt * 0.5;
    let was = p - noir_wind(m) * dt;
    var d = noir_cubic(noir_unsheet(was)).x;
    let h = p.y - noir_TIP.y;
    d *= exp(-dt * (0.10 + 0.55 * smoothstep(0.25, 0.95, h)));
    // two threads leave the ember, never quite steady
    let breathe = 0.7 + 0.5 * noise1(l.time * 1.7);
    for (var i = 0; i < 2; i++) {
        let s = f32(i) * 2.0 - 1.0;
        let c = noir_TIP.xy + vec2<f32>(s * 0.0035 + 0.002 * sin(l.time * 2.3 + s), 0.006);
        let q = (p - c) / vec2<f32>(0.0024, 0.008);
        d += exp(-dot(q, q)) * dt * 26.0 * breathe;
    }
    return vec4<f32>(min(d, 2.0), 0.0, 0.0, 1.0);
}

// --- things on the desk --- //

fn noir_disc(p: vec3<f32>, r: f32, h: f32, round: f32) -> f32 {
    let d = vec2<f32>(length(p.xz) - r, abs(p.y) - h) + round;
    return min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0))) - round;
}

const noir_BOTTLE: vec3<f32> = vec3<f32>(0.53, 0.0, 0.52);
const noir_GLASS: vec3<f32> = vec3<f32>(0.385, 0.0, 0.70);
const noir_TRAY: vec3<f32> = vec3<f32>(0.17, 0.0, 0.62);
const noir_HAT: vec3<f32> = vec3<f32>(-0.40, 0.0, 0.62);

fn noir_bottle(p0: vec3<f32>) -> f32 {
    let p = p0 - vec3<f32>(noir_BOTTLE.x, noir_DESK, noir_BOTTLE.z);
    let r = length(p.xz);
    // a square-shouldered whisky bottle
    let q = abs(p.xz) - vec2<f32>(0.036, 0.022);
    let sq = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - 0.012;
    let body = max(sq, abs(p.y - 0.075) - 0.072);
    let neck = max(r - 0.0135, abs(p.y - 0.18) - 0.045);
    let lip = max(r - 0.0175, abs(p.y - 0.214) - 0.012);
    return min(smin(body, neck, 0.045), lip) - 0.002;
}

fn noir_glass(p0: vec3<f32>) -> f32 {
    let p = p0 - vec3<f32>(noir_GLASS.x, noir_DESK, noir_GLASS.z);
    let r = length(p.xz);
    let a = atan2(p.z, p.x);
    let facet = 0.0016 * abs(sin(a * 5.0)) * smoothstep(0.06, 0.04, p.y);
    let wall = r - 0.036 - p.y * 0.05 + facet;
    let outer = max(wall, abs(p.y - 0.043) - 0.042);
    return max(outer, -max(wall + 0.004, 0.016 - p.y));
}

fn noir_tray(p0: vec3<f32>) -> f32 {
    let p = p0 - vec3<f32>(noir_TRAY.x, noir_DESK, noir_TRAY.z);
    let bowl = noir_disc(p - vec3<f32>(0.0, 0.017, 0.0), 0.068, 0.017, 0.006);
    let hollow = length((p - vec3<f32>(0.0, 0.055, 0.0)) * vec3<f32>(1.0, 1.35, 1.0)) - 0.066;
    let notch = length(vec2<f32>(p.y - 0.040, p.z)) - 0.008;
    return max(max(bowl, -hollow * 0.8), -notch);
}

fn noir_cig(p: vec3<f32>) -> vec2<f32> {
    let a = noir_TIP;
    let b = vec3<f32>(0.205, -0.147, 0.635);
    let k = sat(dot(p - a, b - a) / dot(b - a, b - a));
    return vec2<f32>(length(p - a - (b - a) * k) - 0.0050, k);
}

fn noir_hat(p0: vec3<f32>) -> f32 {
    var p = p0 - vec3<f32>(noir_HAT.x, noir_DESK, noir_HAT.z);
    p = vec3<f32>(turn(p.xz, 0.45), p.y).xzy;
    let r = length(p.xz * vec2<f32>(0.86, 1.0));
    // the brim dips in front and curls up at the back
    let lift = 0.010 + 0.016 * smoothstep(0.08, 0.17, r) * (0.55 - p.x * 3.2);
    let brim = (max(r - 0.150, abs(p.y - lift) - 0.0035)) * 0.8;
    let h = sat(p.y / 0.12);
    let wide = 0.088 - 0.016 * h * h;
    var crown = length(p.xz * vec2<f32>(0.84, 1.0)) - wide;
    // pinched at the front, creased along the top
    crown += 0.020 * smoothstep(0.03, 0.10, p.y) * smoothstep(0.02, 0.09, p.x) * smoothstep(0.06, 0.0, abs(abs(p.z) - 0.045));
    let top = p.y - 0.122 + 0.030 * exp(-p.z * p.z / 0.0006) * smoothstep(-0.13, -0.02, p.x) + 0.35 * p.x * p.x;
    let k = 0.022;
    let hh = max(k - abs(crown - top), 0.0) / k;
    crown = max(crown, top) + hh * hh * k * 0.25;
    crown = max(crown, -p.y);
    return smin(brim, crown, 0.012) * 0.8;
}

// Distance and which thing: 1 bottle, 2 glass, 3 ashtray, 4 cigarette, 5 hat.
fn noir_map(p: vec3<f32>) -> vec2<f32> {
    var d = vec2<f32>(noir_bottle(p), 1.0);
    let g = noir_glass(p);
    if g < d.x {
        d = vec2<f32>(g, 2.0);
    }
    let a = noir_tray(p);
    if a < d.x {
        d = vec2<f32>(a, 3.0);
    }
    let c = noir_cig(p).x;
    if c < d.x {
        d = vec2<f32>(c, 4.0);
    }
    let h = noir_hat(p);
    if h < d.x {
        d = vec2<f32>(h, 5.0);
    }
    return d;
}

fn noir_normal(p: vec3<f32>) -> vec3<f32> {
    let e = vec2<f32>(1.0, -1.0) * 0.0009;
    return normalize(e.xyy * noir_map(p + e.xyy).x + e.yyx * noir_map(p + e.yyx).x + e.yxy * noir_map(p + e.yxy).x + e.xxx * noir_map(p + e.xxx).x);
}

fn noir_slab(ro: vec3<f32>, rd: vec3<f32>, lo: vec3<f32>, hi: vec3<f32>) -> vec2<f32> {
    let a = (lo - ro) / rd;
    let b = (hi - ro) / rd;
    let n = min(a, b);
    let f = max(a, b);
    return vec2<f32>(max(max(n.x, n.y), n.z), min(min(f.x, f.y), f.z));
}

fn noir_join(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    if b.x > b.y || b.y < 0.0 {
        return a;
    }
    return vec2<f32>(min(a.x, max(b.x, 0.0)), max(a.y, b.y));
}

// Where a ray meets the things: distance (or -1) and which.
fn noir_march(ro: vec3<f32>, rd: vec3<f32>, start: f32) -> vec2<f32> {
    var span = vec2<f32>(1e5, -1.0);
    let y0 = noir_DESK - 0.001;
    span = noir_join(span, noir_slab(ro, rd, vec3<f32>(0.47, y0, 0.47), vec3<f32>(0.59, 0.065, 0.57)));
    span = noir_join(span, noir_slab(ro, rd, vec3<f32>(0.34, y0, 0.655), vec3<f32>(0.43, -0.08, 0.745)));
    span = noir_join(span, noir_slab(ro, rd, vec3<f32>(0.09, y0, 0.54), vec3<f32>(0.25, -0.10, 0.70)));
    span = noir_join(span, noir_slab(ro, rd, vec3<f32>(-0.59, y0, 0.43), vec3<f32>(-0.21, -0.03, 0.81)));
    if span.y < span.x {
        return vec2<f32>(-1.0, 1.0);
    }
    var t = span.x + start * 0.002;
    var near = 1.0;
    for (var i = 0; i < 44; i++) {
        let d = noir_map(ro + rd * t);
        if d.x < 0.0004 {
            return vec2<f32>(t, d.y);
        }
        near = min(near, d.x / t);
        t += d.x;
        if t > span.y {
            break;
        }
    }
    return vec2<f32>(-1.0, near);
}

// --- walls --- //

const noir_PIC: vec2<f32> = vec2<f32>(0.505, 0.185);   // the framed cover
const noir_PICR: f32 = 0.175;

struct noir_Cam {
    eye: vec3<f32>,
    look: vec3<f32>,
    roll: f32,
    lens: f32,
    beam: vec3<f32>,      // where the words are thrown from
}

fn noir_cam() -> noir_Cam {
    let l = b_layer[0];
    var c: noir_Cam;
    let k = i32(l.cut.x) % 3;
    let t = l.cut.y;
    let ease = 1.0 - exp(-t * 0.16);
    if k == 1 {
        c.eye = vec3<f32>(mix(-0.02, 0.05, ease), 0.10, 1.90);
        c.look = vec3<f32>(mix(-0.02, 0.05, ease), 0.11, 0.0);
        c.lens = mix(1.88, 2.0, ease);
    } else if k == 2 {
        c.eye = vec3<f32>(mix(-0.16, -0.24, ease), 0.05, 1.90);
        c.look = vec3<f32>(mix(0.24, 0.20, ease), 0.125, 0.0);
        c.lens = mix(1.92, 1.80, ease);
    } else {
        c.eye = vec3<f32>(mix(0.34, 0.26, ease), 0.02, 1.72);
        c.look = vec3<f32>(mix(0.02, 0.05, ease), 0.13, 0.0);
        c.lens = 1.76;
        c.roll = -0.018;
    }
    // no words: walk up to the picture on the wall
    let f = smoothstep(0.25, 1.0, l.focus) * (1.0 - l.extra.z);
    c.eye = mix(c.eye, vec3<f32>(0.02 + 0.05 * sin(t * 0.2), 0.06, 1.74), f);
    c.look = mix(c.look, vec3<f32>(0.155, 0.135, 0.0), f);
    c.lens = mix(c.lens, 1.92, f);
    let h = smoothstep(0.0, 1.0, l.cut.w);
    c.eye = mix(c.eye, vec3<f32>(c.eye.x * 0.7, 0.03, c.eye.z), h);
    c.look = mix(c.look, vec3<f32>(c.look.x * 0.7, 0.15, 0.0), h);
    c.roll *= 1.0 - f;
    // in a narrow window, stand further right so the picture stays in view
    let shy = clamp(1.7 - aspect(), 0.0, 0.7) * 0.30 * (1.0 - f);
    c.eye.x += shy;
    c.look.x += shy;
    c.beam = c.eye + vec3<f32>(-0.10, 0.07, 0.03);
    return c;
}

// The words' texture coordinates where the projector's light through `p` would be.
fn noir_word_uv(p: vec3<f32>, c: noir_Cam) -> vec2<f32> {
    let q = project(p, c.beam, c.look, 0.0, c.lens * length(c.beam - c.look) / length(c.eye - c.look));
    return uncentred(q.xy);
}

fn noir_unwall(p: vec2<f32>) -> vec2<f32> {
    return vec2<f32>((p.x + 1.2) * 0.5, (0.8 - p.y) / 1.11);
}

// The plaster, trowelled and a little stained, worked out once: x its slope across, y its tone.
@fragment
fn fs_noir_plaster(v: Full) -> @location(0) vec4<f32> {
    let was = textureSampleLevel(t_sim3, s_linear, v.uv, 0.0);
    if was.w > 0.5 {
        return was;
    }
    let p = vec2<f32>(v.uv.x * 2.0 - 1.2, 0.8 - v.uv.y * 1.11);
    let q = turn(p, 0.6) * 24.0;
    let e = turn(vec2<f32>(0.0022, 0.0009), 0.6) * 24.0;
    let h = fbm(q, 6);
    let tone = (0.72 + 0.5 * smoothstep(0.25, 0.75, fbm(p * vec2<f32>(3.1, 2.0) + 4.0, 4))) * (0.9 + 0.2 * h);
    return vec4<f32>((h - fbm(q + e, 6)) * 3.6, tone, 0.0, 1.0);
}

fn noir_grey(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.30, 0.55, 0.15));
}

fn noir_words(p: vec3<f32>, c: noir_Cam, li: noir_Light, lod: f32) -> vec4<f32> {
    let uv = noir_word_uv(p, c);
    let w = words_lod(uv, lod);
    // red text = the accent word
    let acc = sat((w.r - w.g) * 1.4) * li.hue;
    let tone = mix(vec3<f32>(1.0), mix(li.colour, vec3<f32>(1.0), 0.10) * 1.25, acc * (1.0 - 0.85 * li.hook));
    return vec4<f32>(tone, w.a);
}

// A man in a hat and a raised collar, as the shadow he throws.
fn noir_man(p: vec2<f32>) -> f32 {
    let l = b_layer[0];
    let sway = 0.006 * sin(l.time * 0.7);
    var q = (p - vec2<f32>(-0.30 + sway + 0.03 * sin(l.time * 0.13), 0.20)) / 0.92;
    q.x += (q.y + 0.1) * 0.10;
    let w = turn(q, 0.10 + 0.02 * sin(l.time * 0.5));
    // hat: the brim seen from the side, snapped down in front (left), a low pinched crown
    let dip = w.y - 0.040 - 0.030 * smoothstep(0.02, 0.17, w.x) + 0.034 * smoothstep(-0.02, -0.17, w.x);
    let brim = max(abs(dip) - 0.0095, abs(w.x + 0.006) - 0.158) * 0.9;
    let ck = w.y - 0.040;
    let crown = max(max(abs(w.x - 0.008 - ck * 0.10) - 0.096 + ck * 0.20, -ck), ck - 0.092 + 0.20 * max(-w.x, 0.0) + 0.016 * exp(-pow((w.x - 0.012) / 0.034, 2.0)) + 2.0 * w.x * w.x);
    // face in profile looking left
    let f = w - vec2<f32>(0.010, -0.012);
    var head = length(f * vec2<f32>(1.0, 0.82)) - 0.076;
    head = smin(head, length(f - vec2<f32>(-0.034, -0.066)) - 0.034, 0.05);
    head = smin(head, length((f - vec2<f32>(-0.082, -0.022)) * vec2<f32>(0.7, 1.2)) - 0.011, 0.020);
    head = smin(head, length(f - vec2<f32>(-0.070, -0.054)) - 0.007, 0.012);
    let neck = max(abs(q.x - 0.045) - 0.050, abs(q.y + 0.10) - 0.08);
    // coat: collar up, sloping shoulders
    let sh = q.y + 0.140 + 1.25 * pow(abs(q.x - 0.05), 1.5);
    let coat = max(sh, abs(q.x - 0.05) - 0.245 - 0.05 * smoothstep(-0.2, -0.5, q.y));
    let collar = max(max(-(q.x + 0.042 - (q.y + 0.13) * 0.40), q.x - 0.135 - (q.y + 0.13) * 0.20), q.y + 0.075 - 0.45 * (q.x - 0.05));
    let d = min(smin(min(brim, crown), head, 0.008), smin(smin(neck, coat, 0.02), collar, 0.012));
    return smoothstep(0.012, -0.010, d);
}

fn noir_back(p: vec3<f32>, cam: noir_Cam, li: noir_Light, fine: bool, px: f32) -> vec3<f32> {
    let l = b_layer[0];
    // plaster: trowelled, a little stained
    var bump = vec2<f32>(0.0);
    var tone = 1.0;
    if fine {
        let k = textureSampleLevel(t_sim3, s_linear, noir_unwall(p.xy), 0.0);
        bump = vec2<f32>(k.x, 0.0);
        tone = k.y;
    }
    let to = normalize(li.street - p);
    let q = p.xy - noir_PIC;
    let inside = max(abs(q.x), abs(q.y)) - noir_PICR;
    // light through the window
    var street = noir_through(p, li.street, 0.045, px) * li.street_i;
    var car = 0.0;
    if li.car_i > 0.01 {
        car = noir_through(p, li.car, 0.075, px) * li.car_i;
    }
    if l.knobs.z < 0.5 {
        let t = (noir_SIDE - p.x) / (li.street.x - p.x);
        let g = p + (li.street - p) * t;
        let wet = noir_water(g.zy, l.time);
        street *= 1.0 - 0.62 * min(wet, 1.0) + 0.25 * noise2(g.zy * vec2<f32>(60.0, 16.0) + vec2<f32>(0.0, l.time * 1.5));
    }
    // the frame stands proud of the wall and throws its own shadow away from the window
    let sq = q + vec2<f32>(0.030, 0.008);
    let sh = max(abs(sq.x), abs(sq.y)) - noir_PICR;
    let frame_shadow = smoothstep(-0.004, 0.010, sh);
    var grey = tone * max(to.z + bump.x, 0.05) * 1.7;
    let wuv = noir_word_uv(p, cam);
    // the lit letters need a dark wall
    let b = l.text_box;
    let bw = vec2<f32>(b.z - b.x, b.w - b.y);
    let far = max(max(b.x - wuv.x, wuv.x - b.z), max(b.y - wuv.y, wuv.y - b.w));
    let quiet = (1.0 - smoothstep(-0.02, 0.24, far)) * step(0.02, bw.x) * l.extra.y;
    let man = noir_man(p.xy) * smoothstep(0.3, 0.9, l.focus) * (1.0 - l.extra.z);
    street *= 1.0 - man;
    let pool = 0.30 + 0.70 * smoothstep(1.25, 0.15, length((p.xy - vec2<f32>(0.42, 0.10)) * vec2<f32>(0.72, 1.35)));
    let bright = (street * 0.36 + car * 0.34) * pool;
    var c = vec3<f32>(grey * (bright * mix(1.0, 0.10, quiet) + 0.006));
    // lightning and the colour
    let flat_ = 0.16 + 0.84 * noir_through(p, vec3<f32>(2.7, 1.05, 1.9), 0.012, px);
    let fall = 0.10 + 0.90 * smoothstep(1.25, 0.1, length((p.xy - vec2<f32>(0.40, 0.12)) * vec2<f32>(0.75, 1.2)));
    let flood = li.hook * (0.34 + 0.05 * l.bass) * mix(1.0, 0.72, quiet);
    c = mix(c, li.colour * grey * flat_ * fall * flood * 2.1, li.hook);
    c += mix(vec3<f32>(1.0), li.colour, 0.35 * li.hue) * grey * flat_ * li.bolt * mix(1.0, 0.35, quiet) * 1.5;
    c *= frame_shadow;
    if inside < 0.0 {
        let u = q / noir_PICR;
        let m = max(abs(u.x), abs(u.y));
        let lit = (bright * 1.3 + 0.10 + li.bolt * 0.8) * mix(1.0, 0.25, quiet * li.hook) + li.hook * 0.12;
        if m > 0.93 {
            // black lacquered moulding, its bevels catching the window
            let side = select(sign(u.y) * vec2<f32>(0.0, 1.0), sign(u.x) * vec2<f32>(1.0, 0.0), abs(u.x) > abs(u.y));
            let cut = smoothstep(0.93, 0.965, m) * smoothstep(1.0, 0.965, m);
            c = vec3<f32>(0.004 + (0.03 + 0.5 * max(side.x, 0.0) + 0.16 * max(side.y, 0.0)) * cut * lit);
        } else if m > 0.74 {
            let edge = smoothstep(0.755, 0.74, m);
            c = vec3<f32>(0.62 * lit * (1.0 - 0.7 * edge));
        } else {
            let pic = image_at(vec2<f32>(0.5) + vec2<f32>(u.x, -u.y) / 1.48);
            let g = noir_grey(pic);
            // everything silver but what has the colour of the night
            let sat_ = max(pic.r, max(pic.g, pic.b)) + 0.002;
            let near = sat(dot(normalize(pic + 0.0005), normalize(li.colour + 0.0005)) * 4.0 - 2.9) * sat((sat_ - min(pic.r, min(pic.g, pic.b))) / sat_ * 1.6 - 0.3);
            var photo = vec3<f32>(pow(g, 0.86) * 1.25);
            photo = mix(photo, li.colour * sat_ * 1.2, near * li.hue);
            c = photo * (lit * 1.25 + 0.05) + 0.02 * bright;
        }
        // the glass over it
        c += vec3<f32>(0.02 * bright);
    }
    // the words, as light
    let w = noir_words(p, cam, li, select(3.4, 0.0, fine));
    let soft = words_lod(wuv, 2.6).a;
    let grain = 0.90 + 0.10 * tone;
    let power = mix(2.5, 3.1, li.hook) * grain;
    c = mix(c * (1.0 - 0.55 * soft), w.rgb * power, w.a);
    c += halo_at(wuv).rrr * 0.045 * (1.0 - w.a) * tone;
    return c;
}

// The wall with the window, seen from inside.
fn noir_window(p: vec3<f32>, rd: vec3<f32>, cam: noir_Cam, li: noir_Light, px: f32) -> vec3<f32> {
    let l = b_layer[0];
    let g = p.zy;
    let tone = 0.7 + 0.5 * fbm(g * vec2<f32>(4.0, 3.0), 3);
    var c = vec3<f32>(0.010 * tone);
    c = mix(c, li.colour * 0.05 * tone, li.hook * 0.9);
    let fan = l.knobs.y > 0.5 && l.knobs.y < 1.5;
    let hole = noir_box(g.x, 0.12, 0.98, 0.001) * noir_box(g.y, -0.26, 0.56, 0.001);
    if fan || hole > 0.0 {
        // the street behind the glass: lamps out of focus, wet
        let far = p + rd * 1.6;
        var q = far.zy * vec2<f32>(1.0, 1.0);
        if l.knobs.z < 0.5 {
            q += vec2<f32>(noir_water(g, l.time) * 0.10, -noir_water(g + vec2<f32>(0.004, 0.0), l.time) * 0.08);
        }
        var sky = vec3<f32>(0.07 + 0.12 * smoothstep(-0.4, 0.6, q.y));
        for (var i = 0; i < 7; i++) {
            let r = rand23(vec2<i32>(i, 77));
            let at = vec2<f32>(-1.6 + 2.6 * r.x, -0.15 + 0.6 * r.y);
            let d = length(q - at);
            sky += vec3<f32>(1.3 * smoothstep(0.075 + 0.05 * r.z, 0.055 + 0.05 * r.z, d) * (0.4 + r.z));
        }
        sky += li.car_i * 2.0 * exp(-3.0 * abs(q.y + 0.1)) ;
        sky += vec3<f32>(3.5 * li.bolt) + li.colour * li.hook * 0.8;
        sky *= mix(vec3<f32>(1.0), li.colour * 0.55 + 0.05, li.hook);
        let open = noir_gate(g, max(px * 1.6, 0.0012), 0.0);
        // slats: their upper faces catch the street light
        let k = fract((g.y + (g.x - 0.5) * 0.012) / 0.046);
        let slat = vec3<f32>(0.02 + 0.30 * smoothstep(0.56, 0.60, k) * smoothstep(0.80, 0.60, k)) * (0.6 + li.street_i * 0.5) + li.colour * li.hook * 0.06;
        c = mix(select(slat, vec3<f32>(0.012), fan), sky, open) ;
        if !fan {
            let trim = min(min(g.x - 0.12, 0.98 - g.x), min(g.y + 0.26, 0.56 - g.y));
            c = mix(vec3<f32>(0.05), c, smoothstep(0.0, 0.012, trim));
        } else if length(g - vec2<f32>(0.56, 0.17)) > 0.46 {
            c = vec3<f32>(0.010 * tone) + li.colour * 0.04 * li.hook;
        }
    }
    let w = noir_words(p, cam, li, 0.0);
    let soft = words_lod(noir_word_uv(p, cam), 3.0).a;
    c = mix(c * (1.0 - 0.6 * soft), w.rgb * 2.6, w.a);
    return c;
}

// The room without the desk's things, along a ray.
fn noir_room(ro: vec3<f32>, rd: vec3<f32>, cam: noir_Cam, li: noir_Light, fine: bool) -> vec4<f32> {
    let tb = select(1e5, -ro.z / rd.z, rd.z < -0.0001);
    let ts = select(1e5, (noir_SIDE - ro.x) / rd.x, rd.x > 0.0001);
    if min(tb, ts) > 1e4 {
        return vec4<f32>(0.0, 0.0, 0.0, 9.0);
    }
    if tb < ts {
        let p = ro + rd * tb;
        let near = 1.0 - 0.75 * exp(-(noir_SIDE - p.x) * 16.0);
        return vec4<f32>(noir_back(p, cam, li, fine, select(0.012, 0.0009, fine)) * near, tb);
    }
    let p = ro + rd * ts;
    return vec4<f32>(noir_window(p, rd, cam, li, select(0.01, 0.0009, fine)), ts);
}

// What polished things mirror: a dark room with a bright striped window.
fn noir_mirror(p: vec3<f32>, d: vec3<f32>, li: noir_Light) -> vec3<f32> {
    var c = vec3<f32>(0.010 + 0.02 * smoothstep(-0.2, 1.0, d.y));
    if d.x > 0.001 {
        let g = p + d * ((noir_SIDE - p.x) / d.x);
        c += (mix(vec3<f32>(1.0), li.colour, li.hook * 0.8 * li.hue) * 2.6 * li.street_i + 5.0 * li.bolt) * noir_gate(g.zy, 0.02, 0.0);
    } else if d.z < -0.001 {
        // the wall and its light
        let g = p + d * (-p.z / d.z);
        c += mix(vec3<f32>(0.20), li.colour * 0.45, li.hook) * smoothstep(1.2, 0.0, length(g.xy - vec2<f32>(0.0, 0.1)));
    }
    return c;
}

@fragment
fn fs_noir(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let p2 = centred(v.uv);
    let cam = noir_cam();
    let li = noir_light();
    let ro = cam.eye;
    let rd = ray(p2, cam.eye, cam.look, cam.roll, cam.lens);
    let room = noir_room(ro, rd, cam, li, true);
    var c = room.rgb;
    var depth = room.w;
    let noise = jitter(v.position.xy);
    // the desk: dark varnished wood that mirrors the wall and the words
    let td = select(1e5, (noir_DESK - ro.y) / rd.y, rd.y < -0.0001);
    let hit = noir_march(ro, rd, noise);
    if td < depth && ro.z + rd.z * td > 0.22 {
        let p = ro + rd * td;
        depth = td;
        let grain = fbm(vec2<f32>(p.x * 5.0, p.z * 90.0) + fbm(p.xz * 6.0, 2) * 2.0, 3);
        let wear = fbm(p.xz * 9.0, 3);
        let n = normalize(vec3<f32>((grain - 0.5) * 0.007, 1.0, (wear - 0.5) * 0.04 + (noise - 0.5) * 0.004));
        let r = reflect(rd, n);
        let back = noir_room(p, r, cam, li, false).rgb;
        let f = 0.10 + 0.75 * pow(1.0 - max(dot(-rd, n), 0.0), 3.0);
        // lit straight from the window, with the shadows of what stands on it
        let to = normalize(li.street - p);
        var sun = noir_through(p, li.street, 0.045, 0.0015) * li.street_i;
        var car = 0.0;
        if li.car_i > 0.01 {
            car = noir_through(p, li.car, 0.03, 0.0015) * li.car_i;
        }
        var open = 1.0;
        if sun + li.hook > 0.01 {
            var t = 0.012;
            for (var i = 0; i < 7; i++) {
                let d = noir_map(p + to * t).x;
                open = min(open, sat(0.35 + 8.0 * d / t));
                t += clamp(d, 0.018, 0.09);
            }
        }
        let wood = 0.10 + 0.16 * grain;
        c = vec3<f32>(wood * (sun * 0.9 * open + car * 0.8 + 0.012) * max(to.y + 0.25, 0.0) * 1.8);
        c += li.colour * wood * li.hook * 0.18 * open;
        c += back * f * (0.75 + 0.25 * wear);
        let edge = p.z - 0.22;
        c *= smoothstep(0.0, 0.02, edge);
        c += 0.10 * smoothstep(0.008, 0.0, abs(edge - 0.004)) * (sun + 0.1);
        // contact shadows
        c *= 0.30 + 0.70 * smoothstep(0.0, 0.03, noir_map(p + vec3<f32>(0.0, 0.006, 0.0)).x);
    }
    if hit.x > 0.0 && hit.x < depth {
        let p = ro + rd * hit.x;
        let n = noir_normal(p);
        depth = hit.x;
        let to = normalize(li.street - p);
        let sun = noir_through(p, li.street, 0.045, 0.0015) * li.street_i;
        var car = 0.0;
        if li.car_i > 0.01 {
            car = noir_through(p, li.car, 0.03, 0.0015) * li.car_i * max(dot(n, normalize(li.car - p)), 0.0);
        }
        let k = max(dot(n, to), 0.0) * sun + car;
        let f = 0.04 + 0.96 * pow(1.0 - max(dot(-rd, n), 0.0), 5.0);
        let r = reflect(rd, n);
        let bolt = (li.bolt * 0.8 + li.hook * 0.25) * mix(vec3<f32>(1.0), li.colour, li.hue * 0.8) * max(dot(n, normalize(vec3<f32>(0.8, 0.5, 0.3))), 0.0);
        if hit.y < 2.5 {
            // glass: bends the bright wall behind it, whisky below the line
            let bent = refract(rd, n, 0.72);
            let q = noir_room(p + bent * 0.03, normalize(bent + vec3<f32>(-n.x * 0.5, 0.0, 0.0)), cam, li, false).rgb;
            let y = p.y - noir_DESK;
            let base = select(vec2<f32>(0.092, 0.55), vec2<f32>(0.034, 0.75), hit.y > 1.5);
            let drink = smoothstep(base.x + 0.001, base.x - 0.001, y) * step(0.008, y);
            c = q * mix(0.62, 0.20, drink) * (1.0 - 0.6 * pow(1.0 - abs(dot(rd, n)), 2.0));
            c += vec3<f32>(0.5 * drink * smoothstep(base.x - 0.004, base.x, y)) * (0.1 + sun * 0.5);
            if hit.y < 1.5 && y > 0.018 && y < 0.082 && abs(p.x - noir_BOTTLE.x) < 0.040 && n.z > 0.8 {
                // a paper label with two rules and a crest
                let u = vec2<f32>((p.x - noir_BOTTLE.x) / 0.040, (y - 0.05) / 0.032);
                let row = floor(u.y * 9.0);
                let text = step(abs(u.y + 0.30), 0.33) * step(abs(u.x), 0.55 + 0.2 * rand1(row + 40.0)) * step(0.30, noise2(vec2<f32>(u.x * 34.0, row * 7.0))) * step(0.35, fract(u.y * 9.0));
                let ink = smoothstep(0.03, 0.0, abs(max(abs(u.x), abs(u.y)) - 0.90)) + text + smoothstep(0.06, 0.0, abs(length((u - vec2<f32>(0.0, 0.42)) * vec2<f32>(1.0, 0.8)) - 0.22));
                c = vec3<f32>(0.55 * (1.0 - 0.9 * sat(ink)) * (0.05 + k * 0.6 + 0.10 * sun)) + bolt * 0.4;
            }
            c += noir_mirror(p, r, li) * (f + 0.05);
        } else if hit.y < 3.5 {
            c = vec3<f32>(0.03 * k) + bolt * 0.05 + noir_mirror(p, r, li) * (f + 0.12);
        } else if hit.y < 4.5 {
            let along = noir_cig(p).y;
            c = vec3<f32>(0.75 * (k * 0.8 + 0.10)) + bolt * 0.5;
            c = mix(c, vec3<f32>(0.25 * (k + 0.1)), smoothstep(0.20, 0.16, along));
            let ember = smoothstep(0.17, 0.02, along) * (0.6 + 0.6 * noise3(p * 400.0 + l.time)) * (0.6 + 0.8 * l.bass);
            c += mix(vec3<f32>(1.6), li.colour * 5.0, li.hue) * ember;
        } else {
            // felt: soft, with a bright fuzzy rim and a silk band
            let q = p.y - noir_DESK;
            let band = smoothstep(0.018, 0.021, q) * smoothstep(0.052, 0.049, q) * step(length(p.xz - noir_HAT.xz), 0.115);
            let fuzz = 0.85 + 0.3 * noise2(p.xy * 700.0);
            let rim = pow(1.0 - max(dot(-rd, n), 0.0), 3.0);
            c = vec3<f32>(mix(0.085, 0.02, band) * (k * 1.5 + 0.03) * fuzz) + bolt * 0.10;
            c += vec3<f32>(rim * (0.05 + 0.30 * max(n.x, 0.0)) * (0.3 + sun)) * fuzz + li.colour * li.hook * rim * 0.25;
            c += noir_mirror(p, r, li) * f * band * 0.6;
        }
    }
    if hit.x < 0.0 {
        c *= mix(0.45, 1.0, smoothstep(0.0, 1.3 * pixel() / cam.lens, hit.y));
    }
    // the projector's light falls on whatever stands in it
    if depth < room.w {
        let w = noir_words(ro + rd * depth, cam, li, 0.0);
        c = mix(c, w.rgb * mix(1.7, 2.6, li.hook), w.a * 0.94);
    }
    // smoke in the slats of light
    let ts = (noir_TIP.z - ro.z) / rd.z;
    if ts < depth + 0.2 {
        let p = ro + rd * ts;
        let uv = noir_unsheet(p.xy);
        if uv.x > 0.0 && uv.x < 1.0 && uv.y > 0.0 && uv.y < 1.0 {
            let e = vec2<f32>(1.5 / 960.0, 0.0);
            let d = noir_smoke(uv).x;
            let gx = noir_smoke(uv + e).x - noir_smoke(uv - e).x;
            let k = 1.0 - exp(-d * 0.9 - abs(gx) * 1.6);
            let lit = noir_through(p, li.street, 0.045, 0.002) * li.street_i + noir_through(p, li.car, 0.03, 0.002) * li.car_i;
            let tone = vec3<f32>(0.05 + 0.75 * lit + li.bolt) + li.colour * li.hook * 0.4;
            let over_ = 1.0 - 0.75 * words_lod(v.uv, 2.5).a;
            c = mix(c, tone * 0.85, k * 0.72 * over_);
        }
    }
    // the light itself, in the room's haze
    var air = 0.0;
    let reach = min(depth, 2.4);
    for (var i = 0; i < 4; i++) {
        let t = reach * mix(0.35, 1.0, (f32(i) + noise) / 4.0);
        let p = ro + rd * t;
        air += noir_through(p, li.street, 0.05, 0.01) * li.street_i * smoothstep(-0.9, 0.7, p.x) + noir_through(p, li.car, 0.05, 0.01) * li.car_i;
    }
    c += mix(vec3<f32>(1.0), li.colour * 0.6, li.hook) * air / 4.0 * 0.05;
    return vec4<f32>(c, 1.0);
}
