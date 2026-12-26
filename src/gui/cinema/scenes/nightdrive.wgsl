// Night Drive: a black coupe on a night expressway. Everything is traced analytically against one bent road
// (lateral curve k.x * z^2, hill k.y * z^2), so the lines, barriers, lamps and billboards stay crisp; only the car is
// ray marched inside its own box. A tiny memory pass integrates the distance driven (never time * speed) and decides
// where the tunnel starts and ends. All names are prefixed nightdrive_.
const nightdrive_P: f32 = 1680.0;      // the road repeats after this many metres (every pattern length divides it)
const nightdrive_W: f32 = 5.7;         // half width, barrier to barrier
const nightdrive_CEIL: f32 = 5.3;      // tunnel height
const nightdrive_FAR: f32 = 1.0e7;

struct NightdriveWorld {
    s: f32,          // metres driven (mod P)
    v: f32,          // speed, m/s
    k: vec2<f32>,    // bend, hill
    tin: f32,        // tunnel mouth, metres ahead
    tout: f32,       // tunnel end, metres ahead
    blur: f32,       // metres of motion blur
    pa: f32,         // radians per pixel
    carz: f32,       // rear bumper of our car
    carx: f32,
    front: f32,      // where the headlights are
    route: i32,
    weather: i32,
    lamp: vec3<f32>,  // street and tunnel light
    lamp2: vec3<f32>, // the second colour
    hook: f32,
}

var<private> nightdrive: NightdriveWorld;
// What must stay dark for the words: this pixel lies behind them (x); the camera, so things can tell whether they do.
var<private> nightdrive_calm: f32;
var<private> nightdrive_mirror: f32; // 1 while we look at a reflection in paint
var<private> nightdrive_seat: f32; // from the driver's seat: where the bonnet begins, 0 from outside
var<private> nightdrive_eye: vec3<f32>;
var<private> nightdrive_look: vec3<f32>;
var<private> nightdrive_lens: vec2<f32>;

// 0..1: how much a thing at `at` (road space), `half_size` metres large, gets in the way of the words.
fn nightdrive_hides(at: vec3<f32>, half_size: vec2<f32>) -> f32 {
    let l = b_layer[0];
    if l.extra.y < 0.01 || at.z < 0.8 {
        return 0.0;
    }
    let w = vec3<f32>(at.x + nightdrive.k.x * at.z * at.z, at.y + nightdrive.k.y * at.z * at.z, at.z);
    let c = project(w, nightdrive_eye, nightdrive_look, nightdrive_lens.x, nightdrive_lens.y);
    let h = half_size * nightdrive_lens.y / max(c.z, 0.3);
    let a = centred(l.text_box.xy);
    let b = centred(l.text_box.zw);
    let gap = max(abs(c.xy - 0.5 * (a + b)) - 0.5 * abs(a - b) - h, vec2<f32>(-1.0));
    return l.extra.y * (1.0 - smoothstep(0.0, 0.07, max(gap.x, gap.y)));
}

// --- small helpers --- //

fn nightdrive_box(x: f32, half_w: f32, fw: f32) -> f32 {
    // coverage of |x| < half_w seen through a filter fw wide
    let w = max(fw, 0.0001);
    return clamp((min(x + 0.5 * w, half_w) - max(x - 0.5 * w, -half_w)) / w, 0.0, 1.0);
}

fn nightdrive_span(x: f32, a: f32, b: f32, fw: f32) -> f32 {
    return nightdrive_box(x - 0.5 * (a + b), 0.5 * (b - a), fw);
}

// Coverage of dashes `on` long every `period`, through a filter fw wide (exact, so it never shimmers).
fn nightdrive_dash(z: f32, period: f32, on: f32, fw: f32) -> f32 {
    let w = max(fw, 0.001);
    let a = (z - 0.5 * w) / period;
    let b = (z + 0.5 * w) / period;
    let d = on / period;
    let fa = floor(a) * d + min(fract(a), d);
    let fb = floor(b) * d + min(fract(b), d);
    return clamp((fb - fa) * period / w, 0.0, 1.0);
}

fn nightdrive_rbox(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + r;
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

// Where the ray crosses the bent surface `coordinate - k z^2 = at`.
fn nightdrive_cross(u0: f32, du: f32, k: f32, z0: f32, dz: f32, at: f32) -> f32 {
    let a = k * dz * dz;
    let b = du - 2.0 * k * z0 * dz;
    let d = at - (u0 - k * z0 * z0);
    let disc = b * b - 4.0 * a * d;
    if disc < 0.0 {
        return nightdrive_FAR;
    }
    let den = b + select(-1.0, 1.0, d >= 0.0) * sqrt(disc);
    if abs(den) < 1.0e-7 {
        return nightdrive_FAR;
    }
    let t = 2.0 * d / den;
    return select(nightdrive_FAR, t, t > 0.001);
}

fn nightdrive_in_tunnel(z: f32) -> f32 {
    return smoothstep(nightdrive.tin - 3.0, nightdrive.tin + 9.0, z) * (1.0 - smoothstep(nightdrive.tout - 9.0, nightdrive.tout + 3.0, z));
}

fn nightdrive_inside(z: f32) -> bool {
    return z > nightdrive.tin && z < nightdrive.tout;
}

// Next repeat of something that stands every `period` metres (offset `off`): metres ahead, and its number.
fn nightdrive_next(period: f32, off: f32, behind: f32) -> vec2<f32> {
    let n = ceil((nightdrive.s + off - behind) / period);
    return vec2<f32>(n * period - off - nightdrive.s, n);
}

// --- the road's light --- //

// Light that reaches a point of the road, wall or car from the street or tunnel lamps.
fn nightdrive_street(x: f32, y: f32, z: f32) -> vec3<f32> {
    let zw = z + nightdrive.s;
    let tun = nightdrive_in_tunnel(z);
    var open = vec3<f32>(0.0);
    if nightdrive.route != 2 {
        for (var i = 0; i < 2; i++) {
            let side = select(-1.0, 1.0, i == 1);
            let off = select(0.0, 20.0, i == 1);
            let dz = (fract((zw - off) / 40.0 + 0.5) - 0.5) * 40.0;
            let dx = x - side * 4.3;
            let h = max(7.2 - y, 1.0);
            let d2 = dx * dx * 0.8 + dz * dz * 0.55 + h * h;
            let e = h * h * h / (d2 * sqrt(d2));
            open += e * e * 1.7 + e * 0.25;
        }
        open = mix(nightdrive.lamp, vec3<f32>(max(luma(nightdrive.lamp), 0.4)), 0.45) * (open + 0.012);
    } else {
        // the mountain has no lamps: a little moon
        open = vec3<f32>(0.035, 0.05, 0.085);
    }
    // the tunnel: two rows of fittings, one every 7 m, so light and dark bands rush over everything
    let band7 = 0.5 + 0.5 * cos(TAU * zw / 7.0);
    let inner = mix(nightdrive.lamp, vec3<f32>(max(luma(nightdrive.lamp), 0.4)), 0.35) * (0.24 + 0.5 * band7 * band7);
    return mix(open, inner, tun);
}

// Our own low beams.
fn nightdrive_head(x: f32, y: f32, z: f32) -> f32 {
    let dz = z - nightdrive.front;
    if dz < 0.0 {
        return 0.0;
    }
    let w = 0.75 + dz * 0.13;
    let dx = x - nightdrive.carx;
    let a = (dx + 0.62) / w;
    let b = (dx - 0.62) / w;
    let lobes = exp(-a * a * a * a) + exp(-b * b * b * b);
    let reach = smoothstep(0.3, 4.0, dz) / (1.0 + (dz * dz) / 900.0) * (1.0 - smoothstep(55.0, 90.0, dz));
    let low = 1.0 - smoothstep(0.9, 1.8, y);
    return lobes * reach * low;
}

// --- lamps (points of light that streak) --- //

fn nightdrive_point(ro: vec3<f32>, rd: vec3<f32>, at: vec3<f32>, radius: f32, len: f32, tmax: f32) -> vec2<f32> {
    // x: the hot core, y: the glare around it
    let w0 = at - ro;
    let e = vec3<f32>(0.0, 0.0, len);
    let ed = e.z * rd.z;
    let den = e.z * e.z - ed * ed;
    var u = 0.0;
    if den > 0.000001 {
        u = sat(-(w0.z * e.z - dot(w0, rd) * ed) / den);
    }
    let q = w0 + e * u;
    let tc = dot(q, rd);
    if tc < 0.05 || tc > tmax + radius {
        return vec2<f32>(0.0);
    }
    let d2 = max(dot(q, q) - tc * tc, 0.0);
    let fp = tc * nightdrive.pa * 1.1;
    let rr = sqrt(radius * radius + fp * fp);
    let k = radius * radius / (rr * rr);
    let core = exp(-d2 / (rr * rr)) * k / (1.0 + len * 0.35 / max(radius * 4.0, 0.1));
    let ang = d2 / (tc * tc);
    let glare = 1.0 / (1.0 + ang * 5200.0) / (1.0 + tc * 0.022);
    return vec2<f32>(core, glare);
}

// Street lamps with their poles, and the LED boards' glow. `far` limits them to what the ray didn't hit.
fn nightdrive_lamps(ro: vec3<f32>, rd: vec3<f32>, tmax: f32, poles: bool, col: vec3<f32>) -> vec3<f32> {
    var c = col;
    if nightdrive.route == 2 {
        return c;
    }
    let fog = select(1.0, 3.2, nightdrive.weather == 2);
    for (var i = 0; i < 14; i++) {
        let side = select(-1.0, 1.0, (i & 1) == 1);
        let off = select(0.0, 20.0, (i & 1) == 1);
        let n = nightdrive_next(40.0, -off, 6.0);
        let z = n.x + f32(i / 2) * 40.0;
        if z > 275.0 || nightdrive_inside(z) || (z > nightdrive.tin - 16.0 && z < nightdrive.tout + 6.0) {
            continue;
        }
        let bx = nightdrive.k.x * z * z;
        let by = nightdrive.k.y * z * z;
        let head = vec3<f32>(side * 4.3 + bx, 7.2 + by, z);
        let fade = 1.0 - smoothstep(200.0, 275.0, z);
        if poles && rd.z > 0.05 {
            let t = z / rd.z;
            if t < tmax {
                let h = ro + rd * t;
                let lx = h.x - bx;
                let ly = h.y - by;
                let fw = t * nightdrive.pa;
                let post = nightdrive_box(lx - side * 6.05, 0.085, fw) * nightdrive_span(ly, 0.0, 7.45, fw);
                let arm = nightdrive_box(ly - 7.38, 0.06, fw) * nightdrive_span(lx * side, 4.45, 6.05, fw);
                let m = max(post, arm) * fade;
                if m > 0.0 {
                    let lit = vec3<f32>(0.006) + nightdrive.lamp * 0.05 * smoothstep(1.0, 7.2, ly);
                    c = mix(c, lit, m);
                }
            }
        }
        var p = nightdrive_point(ro, rd, head, 0.24, nightdrive.blur * 1.6, tmax);
        if poles {
            p *= 1.0 - 0.96 * nightdrive_hides(vec3<f32>(side * 4.3, 7.2, z), vec2<f32>(0.3, 0.3));
        }
        c += mix(nightdrive.lamp, vec3<f32>(1.0), 0.45) * p.x * 26.0 * fade;
        c += nightdrive.lamp * p.y * 0.34 * fog * fade;
    }
    return c;
}

// --- surfaces --- //

fn nightdrive_asphalt(x: f32, z: f32, t: f32, rd: vec3<f32>) -> vec3<f32> {
    let zw = z + nightdrive.s;
    let fx = t * nightdrive.pa;
    let fz = fx / max(abs(rd.y), 0.012);
    let blur = max(fz, nightdrive.blur);
    let lc = x - 3.5 * floor(x / 3.5 + 0.5);
    // tyre polish: two darker, smoother bands in every lane
    let tr = (abs(lc) - 0.8) / 0.3;
    let track = exp(-tr * tr);
    // grain, stretched along the way of travel as a moving camera sees it
    let g1 = noise2(vec2<f32>(x * 34.0, zw * 5.0 / (1.0 + nightdrive.blur * 2.5))) - 0.5;
    let g2 = noise2(vec2<f32>(x * 11.0, zw * 1.9) + 17.0) - 0.5;
    let g3 = noise2(vec2<f32>(x * 2.3, zw * 0.4) + 5.0) - 0.5;
    let a1 = sat(1.35 - fx * 34.0);
    let a2 = sat(1.35 - fx * 11.0) * sat(1.3 - fz * 0.9);
    var alb = 0.06 * (1.0 + g1 * 0.8 * a1 + g2 * 0.55 * a2 + g3 * 0.4);
    // bright chips of stone
    let chip = smoothstep(0.82, 0.95, noise2(vec2<f32>(x * 27.0, zw * 7.0) + 41.0)) * a1;
    alb += chip * 0.04;
    alb *= 1.0 - 0.42 * track;
    // repair patches
    let cell = floor(zw / 24.0);
    let r = rand23(vec2<i32>(i32(cell), 11));
    if r.x < 0.45 {
        let px = (floor(r.y * 3.0) - 1.0) * 3.5;
        let pm = nightdrive_box(x - px, 1.35, fx) * nightdrive_box(fract(zw / 24.0) * 24.0 - 12.0, 3.0 + 6.0 * r.z, blur);
        alb = mix(alb, alb * 0.55, pm);
    }
    var col = vec3<f32>(alb) * vec3<f32>(1.0, 0.99, 0.985);
    // paint
    let wear = 0.78 + 0.22 * sat(noise2(vec2<f32>(x * 40.0, zw * 2.0)) * 1.6);
    let dash = nightdrive_box(abs(x) - 1.75, 0.085, fx) * nightdrive_dash(zw, 10.0, 4.6, blur);
    let edge = nightdrive_box(abs(x) - 5.08, 0.1, fx);
    let paintm = max(dash, edge) * wear;
    var pcol = vec3<f32>(0.62, 0.64, 0.66);
    if x > 3.0 {
        pcol = vec3<f32>(0.7, 0.45, 0.07);
    }
    col = mix(col, pcol, paintm);
    // rumble ribs outside the edge line
    let rib = nightdrive_span(abs(x), 5.28, 5.5, fx) * nightdrive_dash(zw, 0.6, 0.3, blur);
    col = mix(col, vec3<f32>(0.12), rib * 0.7);
    // expansion joints of the viaduct
    let jz = fract(zw / 30.0) * 30.0 - 15.0;
    let jm = nightdrive_box(jz, 0.16, max(fz, nightdrive.blur * 0.5));
    col = mix(col, vec3<f32>(0.014), jm * 0.8);
    col = mix(col, vec3<f32>(0.17), 0.7 * nightdrive_box(abs(jz) - 0.26, 0.035, max(fz, nightdrive.blur * 0.5)));
    let light = nightdrive_street(x, 0.0, z);
    let head = nightdrive_head(x, 0.0, z);
    let headc = vec3<f32>(1.0, 0.91, 0.76) * head;
    // Paint shines back at its own lamps far more than the road does.
    var out = col * (light * 1.5 + headc * (2.6 + 3.4 * paintm) + vec3<f32>(0.035, 0.045, 0.07));
    // sheen of the polished tracks towards a low light
    out += light * track * 0.012 * pow(1.0 - sat(-rd.y * 3.0), 3.0);
    // cat's eyes on the lane lines
    let ez = fract((zw - 7.3) / 10.0) * 10.0 - 5.0;
    let eye = nightdrive_box(abs(x) - 1.75, 0.075, fx * 1.4) * nightdrive_box(ez, 0.11, max(fz, nightdrive.blur * 1.3));
    if eye > 0.0 {
        let back = sat(head * 2.5 + 0.12);
        out = mix(out, vec3<f32>(0.9, 0.93, 1.0) * (0.25 + 9.0 * back), eye);
    }
    // our tail lights paint the road behind and beside the car
    let bz = nightdrive.carz - z;
    let tx = x - nightdrive.carx;
    if bz > -0.6 && nightdrive.carz > 0.0 {
        let red = exp(-tx * tx * 0.75) * exp(-max(bz, 0.0) * 0.6) * smoothstep(-0.6, 0.1, bz);
        out += (col + 0.03) * vec3<f32>(1.0, 0.012, 0.004) * red * 3.2;
    }
    // shadow and ambient occlusion under the car
    if nightdrive.carz > 0.0 {
        let sh = nightdrive_rbox(vec2<f32>(tx, z - nightdrive.carz - 2.2), vec2<f32>(0.86, 2.2), 0.3);
        out *= 0.1 + 0.9 * smoothstep(-0.25, 0.45, sh);
    }
    return out;
}

// The concrete barrier of the expressway, the tunnel wall, or the mountain's guard rail.
fn nightdrive_wall(x: f32, y: f32, z: f32, t: f32, side: f32, tun: bool) -> vec4<f32> {
    let zw = z + nightdrive.s;
    let fy = t * nightdrive.pa;
    let fz = max(fy * t / max(abs(x), 1.0), nightdrive.blur * 0.7);
    let light = nightdrive_street(side * (nightdrive_W - 0.4), y, z);
    let head = nightdrive_head(side * (nightdrive_W - 0.4), min(y, 1.0), z);
    let lit = light * 1.4 + vec3<f32>(1.0, 0.91, 0.76) * head * 1.1 + 0.022;
    var col = vec3<f32>(0.0);
    var cover = 1.0;
    if nightdrive.route == 2 && !tun {
        // W-beam guard rail on posts: open above, between and below
        let beam = nightdrive_span(y, 0.46, 0.9, fy);
        let post = nightdrive_box(fract(zw / 2.4) * 2.4 - 1.2, 0.07, fz) * nightdrive_span(y, 0.0, 0.72, fy);
        cover = max(beam, post * 0.95);
        let ridge = 0.45 + 0.55 * abs(sin((y - 0.46) / 0.44 * TAU));
        col = vec3<f32>(0.32, 0.34, 0.36) * ridge * lit * (0.7 + 0.3 * noise2(vec2<f32>(zw * 1.7, y * 20.0)));
        col += vec3<f32>(0.5) * head * pow(ridge, 6.0) * 0.6;
    } else {
        let joint = nightdrive_box(fract(zw / 5.0) * 5.0 - 2.5, 0.025, fz);
        let grime = 0.75 + 0.5 * noise2(vec2<f32>(zw * 0.8, y * 2.6));
        var alb = 0.13 * grime;
        // the foot of the barrier flares out and catches more light
        alb *= mix(1.35, 1.0, smoothstep(0.22, 0.34, y));
        alb *= 1.0 - 0.6 * joint;
        col = vec3<f32>(alb) * lit;
        col *= 1.0 - 0.5 * nightdrive_box(y - 0.3, 0.012, fy);
        // dark steel rail on top
        let cap = nightdrive_span(y, 1.02, 1.1, fy);
        col = mix(col, vec3<f32>(0.3) * lit + light * 0.06, cap);
        if tun {
            // tiled tunnel lining above the kerb
            let tile = nightdrive_span(y, 1.1, 3.6, fy);
            let gx = nightdrive_dash(zw, 0.9, 0.86, fz);
            let gy = nightdrive_dash(y, 0.45, 0.425, fy);
            let wcol = vec3<f32>(0.3, 0.29, 0.26) * (0.45 + 0.55 * gx * gy) * (0.8 + 0.35 * noise2(vec2<f32>(zw * 0.35, y * 1.3)));
            // lit from the fittings above: brightest under the ledge, falling away towards the road
            let fall = 0.4 + 0.75 * smoothstep(0.9, 3.5, y);
            col = mix(col, wcol * light * 0.8 * fall, tile);
            let dark = smoothstep(3.55, 3.65, y);
            col = mix(col, vec3<f32>(0.016) * light, dark);
            // the long LED line along the wall
            let strip = nightdrive_box(y - 3.6, 0.045, fy) * nightdrive_dash(zw, 14.0, 12.4, fz);
            col += nightdrive.lamp2 * strip * (2.2 + 2.6 * nightdrive.hook) * (1.0 - 0.95 * nightdrive_calm);
            // emergency bays: a lit green box now and then
            let ez = fract(zw / 56.0) * 56.0 - 28.0;
            let bay = nightdrive_box(ez, 0.55, fz) * nightdrive_span(y, 1.5, 2.05, fy);
            col = mix(col, vec3<f32>(0.05, 1.4, 0.5), bay);
        } else {
            cover = nightdrive_span(y, -0.2, 1.1, fy);
        }
    }
    // reflectors: the little squares that rush past
    let rz = fract(zw / 8.0) * 8.0 - 4.0;
    let refl = nightdrive_box(rz, 0.09, max(fz, nightdrive.blur * 1.5)) * nightdrive_box(y - 0.74, 0.085, fy * 1.2);
    if refl > 0.0 {
        let rc = select(vec3<f32>(1.0, 0.42, 0.02), vec3<f32>(0.85, 0.92, 1.0), side < 0.0);
        let near = 1.0 / (1.0 + max(z - 4.0, 0.0) * 0.03);
        col = mix(col, rc * (1.2 + 7.0 * near), refl);
        cover = max(cover, refl);
    }
    return vec4<f32>(col, cover);
}

// The tunnel's roof: two rows of fittings, exit signs, ribs.
fn nightdrive_roof(x: f32, z: f32, t: f32, rd: vec3<f32>) -> vec3<f32> {
    let zw = z + nightdrive.s;
    let fx = t * nightdrive.pa;
    let fz = max(fx / max(abs(rd.y), 0.012), nightdrive.blur);
    var col = vec3<f32>(0.0035) * (1.0 + noise2(vec2<f32>(x * 1.3, zw * 0.35)));
    col += nightdrive.lamp * 0.006;
    let rib = nightdrive_box(fract(zw / 14.0) * 14.0 - 7.0, 0.18, fz);
    col += nightdrive.lamp * 0.02 * rib * (1.0 - nightdrive_mirror);
    // spill round each fitting
    let row = abs(x) - 3.9;
    col += nightdrive.lamp * 0.05 * exp(-row * row * 2.0) * (0.4 + 0.6 * nightdrive_dash(zw - 0.2, 7.0, 2.6, fz + 1.0));
    let fit = nightdrive_box(row, 0.2, fx) * nightdrive_dash(zw, 7.0, 2.2, fz);
    col = mix(col, mix(nightdrive.lamp, vec3<f32>(1.0, 0.97, 0.9), 0.5) * 6.5 * (1.0 - 0.985 * nightdrive_calm), fit);
    // in the hook a centre line of the second colour lights up
    let mid = nightdrive_box(x, 0.06, fx) * nightdrive_dash(zw, 3.5, 2.0, fz);
    col += nightdrive.lamp2 * mid * 3.0 * nightdrive.hook * (1.0 - 0.99 * nightdrive_calm);
    // daylight of the street lamps creeping in at the end
    let end = max(nightdrive.tout - z, 0.0);
    let beams = 0.35 + 0.65 * nightdrive_box(fract(end / 2.4) * 2.4 - 1.2, 0.35, fz);
    col += mix(nightdrive.lamp, vec3<f32>(0.8), 0.3) * 0.1 * exp(-end * 0.16) * beams;
    return col;
}

// --- beside and above the road --- //

fn nightdrive_sky(rd: vec3<f32>) -> vec3<f32> {
    let el = rd.y;
    let az = atan2(rd.x, rd.z) - nightdrive.k.x * 120.0;
    let city = nightdrive.route != 2;
    let glow = exp(-max(el, 0.0) * 9.0);
    var col = vec3<f32>(0.0022, 0.0028, 0.0055) + (vec3<f32>(0.018, 0.022, 0.04) + nightdrive.lamp * 0.02) * exp(-max(el, 0.0) * 3.5) * step(0.5, f32(nightdrive.route != 2))
        + mix(vec3<f32>(0.006, 0.008, 0.016), nightdrive.lamp * 0.028 + wheel(0.6) * 0.008, select(0.25, 1.0, city)) * glow;
    let px = max(nightdrive.pa * 1.2, 0.0006);
    if city {
        // two ranks of towers far off
        for (var i = 0; i < 2; i++) {
            let fi = f32(i);
            let q = az * (34.0 - fi * 13.0) + fi * 7.3;
            let cell = floor(q);
            let r = rand23(vec2<i32>(i32(cell), 29 + i));
            var h = 0.008 + r.x * r.x * (0.07 + 0.06 * fi);
            h *= 0.45 + 0.55 * smoothstep(0.08, 0.7, abs(az));
            let inx = nightdrive_box(fract(q) - 0.5, 0.46, px * 34.0);
            let body = sat((h - el) / px + 0.5) * inx * step(0.0, el + 0.01);
            if body > 0.0 {
                let w = vec2<f32>(q * 7.0, el * 260.0 - fi * 40.0);
                let wr = rand23(vec2<i32>(floor(w)) + vec2<i32>(i32(cell) * 31, i));
                let win = nightdrive_box(fract(w.x) - 0.5, 0.27, px * 240.0) * nightdrive_box(fract(w.y) - 0.5, 0.22, px * 260.0);
                var wc = mix(vec3<f32>(1.0, 0.72, 0.4), lamp(i32(wr.y * 5.0)), 0.6);
                if r.y < 0.3 {
                    wc = vec3<f32>(0.6, 0.8, 1.0);
                }
                var b = vec3<f32>(0.0035, 0.0042, 0.0075) + nightdrive.lamp * 0.012 * exp(-el * 60.0);
                b += wc * win * step(0.66, wr.x) * (0.22 + 0.5 * wr.z);
                // red aviation lamps
                if r.z > 0.7 {
                    let ap = vec2<f32>((fract(q) - 0.5) / (34.0 - fi * 13.0), el - h + 0.004);
                    b += vec3<f32>(1.0, 0.03, 0.01) * 5.0 * sat(1.0 - length(ap) / (px * 1.6));
                }
                col = mix(col, b, body);
            }
        }
    } else {
        // mountains against a moonlit sky, a town far below, a few stars
        col = vec3<f32>(0.004, 0.007, 0.016) + vec3<f32>(0.01, 0.016, 0.03) * glow;
        let st = vec2<f32>(az * 190.0, el * 190.0);
        let sr = rand23(vec2<i32>(floor(st)) + 900);
        if sr.x > 0.985 && el > 0.05 && nightdrive_mirror < 0.5 {
            let d = length(fract(st) - 0.3 - 0.4 * sr.yz);
            col += vec3<f32>(0.7, 0.8, 1.0) * sat(1.0 - d / (px * 190.0 * 1.2)) * sr.y * 0.9;
        }
        let moon = length(vec2<f32>(az - 0.52, el - 0.2));
        col += vec3<f32>(0.9, 0.95, 1.05) * sat((0.014 - moon) / px + 0.5) * 2.6;
        col += vec3<f32>(0.05, 0.07, 0.11) * exp(-moon * 16.0);
        for (var i = 0; i < 2; i++) {
            let fi = f32(i);
            let h = 0.015 + fi * 0.004 + (fbm(vec2<f32>(az * (3.0 + fi * 2.0) + fi * 9.0, fi), 4) - 0.35) * (0.19 - fi * 0.07);
            let body = sat((h - el) / px + 0.5);
            col = mix(col, mix(vec3<f32>(0.0035, 0.006, 0.012), vec3<f32>(0.0012, 0.0018, 0.003), fi), body);
        }
        let tw = vec2<f32>(az * 230.0, el * 420.0);
        let tr = rand23(vec2<i32>(floor(tw)) + 55);
        let band_y = exp(-pow((el - 0.004) / 0.012, 2.0)) * smoothstep(0.1, 0.35, abs(az));
        if tr.x > 0.8 && nightdrive_mirror < 0.5 {
            let d = length((fract(tw) - 0.5) * vec2<f32>(1.0, 0.6));
            col += mix(vec3<f32>(1.0, 0.6, 0.25), lamp(i32(tr.z * 5.0)), 0.35) * sat(1.0 - d / (px * 260.0)) * band_y * 3.0 * tr.y;
        }
    }
    return col;
}

// The city: solid towers along the road, which stands high above the streets.
fn nightdrive_tower(ro: vec3<f32>, rd: vec3<f32>, side: f32, row: i32, behind: vec4<f32>) -> vec4<f32> {
    let near = select(11.5, 31.0, row == 1);
    let deep = select(13.0, 17.0, row == 1);
    let w = select(19.0, 27.0, row == 1);
    let t0 = nightdrive_cross(ro.x, rd.x, nightdrive.k.x, ro.z, rd.z, side * near);
    if t0 >= behind.a || rd.z <= 0.0 {
        return behind;
    }
    let first = floor((ro.z + rd.z * t0 + nightdrive.s) / w);
    var t = behind.a;
    var lo = vec3<f32>(0.0);
    var hi = vec3<f32>(0.0);
    var o = ro;
    var id = vec3<f32>(0.0);
    var seed = 0;
    for (var i = -1; i < 6; i++) {
        let cell = first + f32(i);
        let z0 = cell * w - nightdrive.s;
        if z0 > 430.0 || z0 > ro.z + rd.z * t {
            break;
        }
        let r = rand23(vec2<i32>(i32(cell), 211 + row * 17 + i32(side) * 5));
        if r.x < 0.1 {
            continue;
        }
        let zc = z0 + w * 0.5;
        let shift = vec3<f32>(nightdrive.k.x * zc * zc, nightdrive.k.y * zc * zc, 0.0);
        let inner = near + r.y * 4.0;
        let h = select(2.0 + r.z * r.z * 24.0, 12.0 + r.z * r.z * 58.0, row == 1);
        let z1 = z0 + 0.8 + r.y * 2.0;
        let z2 = z0 + w * (0.62 + 0.34 * r.x);
        let a = vec3<f32>(select(-inner - deep * (0.6 + 0.4 * r.z), inner, side > 0.0), -16.0, z1);
        let b = vec3<f32>(select(-inner, inner + deep * (0.6 + 0.4 * r.z), side > 0.0), h, z2);
        let oo = ro - shift;
        let s = nightdrive_slab(oo, rd, a, b);
        var found = false;
        if s.x < s.y && s.x > 0.0 && s.x < t {
            t = s.x;
            lo = a;
            hi = b;
            found = true;
        }
        // a set-back upper part on many
        if r.y > 0.45 {
            let a2 = a + vec3<f32>(2.0, h + 16.0, 2.2);
            let b2 = vec3<f32>(b.x - 2.0, h + 3.0 + r.x * 9.0, b.z - 2.2);
            let s2 = nightdrive_slab(oo, rd, a2, b2);
            if s2.x < s2.y && s2.x > 0.0 && s2.x < t {
                t = s2.x;
                lo = a2;
                hi = b2;
                found = true;
            }
        }
        if found {
            o = oo;
            id = r;
            seed = i32(cell) * 131 + row * 71 + i32(side) * 29;
        }
    }
    if t >= behind.a {
        return behind;
    }
    let p = o + rd * t;
    // which face, and the coordinates on it
    let ex = abs(p.x - select(hi.x, lo.x, side > 0.0));
    let ez = abs(p.z - lo.z);
    let front = ez < ex;
    let u = select(p.z - lo.z, abs(p.x) - near, front);
    let width = select(hi.z - lo.z, abs(hi.x - lo.x), front);
    let y = p.y;
    let facing = max(select(abs(rd.x), abs(rd.z), front), 0.12);
    let fu = t * nightdrive.pa / facing + select(nightdrive.blur * 0.35, 0.0, front);
    let fy = t * nightdrive.pa;
    let style = i32(id.z * 37.0) % 3;
    let bay = select(select(1.25, 2.3, style == 1), 0.8, style == 2);
    let floorh = select(3.1, 2.8, style == 1);
    let iu = floor(u / bay);
    let iy = floor((y + 16.0) / floorh);
    let flo = rand23(vec2<i32>(i32(iy), seed + select(0, 7, front)));
    let room = rand23(vec2<i32>(i32(floor(u / (bay * select(4.0, 1.0, style == 1)))) * 17 + i32(iy), seed + 3));
    let warm = vec3<f32>(1.0, 0.68, 0.36);
    let cool = vec3<f32>(0.72, 0.86, 1.0);
    var tone = mix(warm, cool, step(0.55, id.y));
    tone = mix(tone, vec3<f32>(1.0, 0.93, 0.82), step(0.6, room.z));
    tone = mix(tone, lamp(i32(id.x * 5.0)), 0.08 + 0.6 * step(0.93, room.z));
    let share = select(select(0.5, 0.52, style == 1), 0.34, style == 2);
    var on = step(1.0 - share, room.x);
    if flo.x > 0.9 {
        on = 1.0;
    }
    if flo.y > 0.82 {
        on = 0.0;
    }
    // the window: its glass within the frame
    let fx = u - iu * bay;
    let fz = (y + 16.0) - iy * floorh;
    let mull = select(select(0.06, 0.45, style == 1), 0.04, style == 2);
    let glass = nightdrive_span(fx, mull, bay - mull, fu) * nightdrive_span(fz, select(0.75, 0.9, style == 1), floorh - 0.3, fy);
    // inside: ceiling lamps at the top, furniture dark below, blinds on some
    var inside = (0.35 + 0.65 * smoothstep(0.9, floorh - 0.4, fz)) * (0.7 + 0.6 * room.y);
    inside *= 1.0 - 0.45 * step(0.7, room.z) * nightdrive_dash(fz, 0.22, 0.11, fy) * sat(1.0 - fy * 6.0);
    inside += 0.9 * nightdrive_box(fz - floorh + 0.48, 0.07, fy) * step(0.4, room.y);
    let street = nightdrive.lamp * exp(-max(y + 2.0, 0.0) * 0.11);
    let graze = 1.0 - facing;
    let skyline = vec3<f32>(0.007, 0.011, 0.022) + nightdrive.lamp * 0.012;
    let mirror = skyline * (0.35 + 1.5 * graze * graze) * (0.7 + 0.5 * smoothstep(-10.0, 30.0, y + noise2(vec2<f32>(u * 0.12, y * 0.05 + f32(seed))) * 18.0));
    let wall = select(vec3<f32>(0.0042, 0.005, 0.007), vec3<f32>(0.011, 0.01, 0.0095), style == 1) + street * 0.035;
    let pane = mirror + tone * on * inside * (0.16 + 0.85 * room.y * room.y);
    var col = mix(wall, pane, glass);
    // floor slabs catch the light from the street
    col += (street * 0.04 + skyline * 0.6) * nightdrive_box(fz - 0.12, 0.09, fy) * select(0.5, 1.4, style == 1);
    // far off, windows melt into their average
    let fine = sat((0.62 - fu / bay) * 3.0) * sat((0.55 - fy / floorh) * 3.0);
    let flat_ = mix(wall, mirror + tone * share * 0.36, 0.62);
    col = mix(flat_, col, fine);
    // corners, parapet, crown lights
    let edge = min(u, width - u);
    col += (skyline * 1.6 + street * 0.03) * sat(1.0 - edge / max(fu * 1.5, 0.12));
    let top = hi.y - y;
    col *= 1.0 - 0.6 * nightdrive_box(top - 0.9, 0.5, fy);
    col += skyline * 2.2 * sat(1.0 - top / max(fy * 1.5, 0.14));
    if id.x > 0.8 && row == 1 {
        col += lamp(i32(id.y * 7.0)) * 1.4 * nightdrive_box(top - 1.7, 0.16, fy);
    }
    if row == 1 && id.z > 0.7 && top < 0.7 && edge < 0.7 {
        col += vec3<f32>(2.6, 0.03, 0.01);
    }
    // a tall neon sign down a near corner
    if row == 0 && front == false && id.x > 0.82 {
        let su = u - 1.5;
        let sm = nightdrive_box(su, 0.42, fu) * nightdrive_span(y, 1.0, hi.y - 1.5, fy);
        let blocks = nightdrive_dash(y + 0.1, 1.15, 0.85, fy) * (0.5 + 0.5 * step(0.45, noise2(vec2<f32>(su * 5.0, y * 4.3 + id.y * 70.0))));
        col = mix(col, lamp(i32(id.y * 9.0)) * (0.12 + 2.0 * blocks), sm);
    }
    // lit signs over the road, strips of shop light below the deck
    let board = rand23(vec2<i32>(seed, 4099));
    if row == 0 && board.x > 0.45 {
        let at = vec2<f32>(u - width * (0.25 + 0.5 * board.y), y - min(hi.y - 1.8, 3.0 + 9.0 * board.z));
        let half = vec2<f32>(1.6 + 2.4 * board.z, 0.75 + 0.7 * board.y);
        let inb = nightdrive_box(at.x, half.x, fu) * nightdrive_box(at.y, half.y, fy);
        let pick = i32(board.y * 23.0) % 4;
        var hue = array<vec3<f32>, 4>(vec3<f32>(0.9, 0.08, 0.05), vec3<f32>(0.04, 0.22, 0.75), vec3<f32>(0.85, 0.82, 0.74), lamp(i32(board.z * 5.0)))[pick];
        // a row of characters, each a small block of strokes like the signs over there
        let size = half.y * 1.0;
        let ch = vec2<f32>(at.x / size + 8.0, at.y / size + 0.5);
        let k = i32(floor(ch.x));
        let gp = vec2<f32>(fract(ch.x) * 9.0, ch.y * 9.0);
        let px = vec2<i32>(floor(gp));
        let bar = rand23(vec2<i32>(px.y + k * 11 + seed, k * 5));
        let post = rand23(vec2<i32>(px.x + k * 7 + seed, k * 13 + 3));
        // thin strokes: a few bars across and a few down
        let across = (px.y % 2) == 1 && bar.x > 0.35 && abs(f32(px.x) - 4.0) < 2.0 + 2.0 * bar.y;
        let down = (px.x % 3) == 1 && post.x > 0.4 && abs(f32(px.y) - 4.0) < 1.0 + 3.0 * post.y;
        let ink = f32(px.x > 0 && px.x < 8 && ch.y > 0.0 && ch.y < 1.0 && (across || down))
            * step(abs(at.x), half.x - 0.45);
        let glyph = mix(ink, 0.2, sat(fu * 9.0 / size - 0.7));
        let lit = mix(hue * 0.55, select(vec3<f32>(1.1), vec3<f32>(0.01), pick == 2), glyph);
        col = mix(col, lit, inb);
    }
    col += mix(warm, lamp(i32(board.x * 5.0)), 0.3) * 0.35 * nightdrive_box(y + 4.0, 1.2, fy) * nightdrive_dash(u, 4.6, 3.4, fu) * step(0.4, board.y);
    // shaded sides, haze with distance, the glow of the streets at their feet
    col *= select(1.0, 0.7, front);
    col += nightdrive.lamp * 0.02 * exp(-max(y + 14.0, 0.0) * 0.12);
    let haze = 1.0 - exp(-max(p.z - 25.0, 0.0) * 0.0055);
    col = mix(col, nightdrive.lamp * 0.024 + vec3<f32>(0.007, 0.01, 0.018), haze);
    return vec4<f32>(col, t);
}

// Facades (or a cut rock face) standing along the road at `at` metres to the side.
fn nightdrive_block(ro: vec3<f32>, rd: vec3<f32>, at: f32, row: i32, behind: vec4<f32>) -> vec4<f32> {
    let t = nightdrive_cross(ro.x, rd.x, nightdrive.k.x, ro.z, rd.z, at);
    if t >= behind.a || rd.z <= 0.0 {
        return behind;
    }
    let p = ro + rd * t;
    let z = p.z;
    let y = p.y - nightdrive.k.y * z * z;
    if z > 420.0 || y < -0.3 {
        return behind;
    }
    let zw = z + nightdrive.s;
    let fy = t * nightdrive.pa;
    let fz = max(fy * t / max(abs(at), 1.0), nightdrive.blur * 0.6);
    var col = vec3<f32>(0.0);
    var cover = 0.0;
    let fade = exp(-z * 0.0055);
    if nightdrive.route == 2 {
        // the hill on the left: rock, netting and pines; the right side is the drop
        if at > 0.0 {
            return behind;
        }
        let h = 2.2 + 4.5 * noise2(vec2<f32>(zw * 0.07, f32(row))) + 2.4 * noise2(vec2<f32>(zw * 0.55, 3.0)) * f32(row + 1);
        let pine = abs(fract(zw / 2.7) - 0.5) * 2.0;
        let top = h + f32(row) * 2.2 * (1.0 - pine);
        cover = sat((top - y) / max(fy, 0.001) + 0.5);
        let rock = noise2(vec2<f32>(zw * 0.9 / (1.0 + nightdrive.blur), y * 1.7)) * 0.7 + noise2(vec2<f32>(zw * 2.6, y * 4.3)) * 0.3;
        let strata = 0.6 + 0.4 * noise2(vec2<f32>(zw * 0.05, y * 3.1 + noise2(vec2<f32>(zw * 0.3, 0.0))));
        let lit = nightdrive_head(-4.0, 0.5, z * 1.25) * exp(-max(y - 1.5, 0.0) * 0.5);
        col = vec3<f32>(0.05, 0.046, 0.042) * (0.25 + 1.5 * rock * rock) * strata * (vec3<f32>(1.0, 0.9, 0.75) * lit * 3.4 + vec3<f32>(0.08, 0.13, 0.24));
        if row == 1 {
            col = vec3<f32>(0.0016, 0.003, 0.004) * (1.0 + 2.0 * noise2(vec2<f32>(zw * 3.0, y * 3.0)));
        }
    } else {
        let w = select(17.0, 24.0, row == 1);
        let cell = floor(zw / w);
        let r = rand23(vec2<i32>(i32(cell), 61 + row * 7 + i32(sign(at))));
        if r.x < 0.3 {
            return behind;
        }
        let u = zw - cell * w;
        let wide = w * (0.55 + 0.4 * r.z);
        let h = select(3.0 + r.y * r.y * 11.0, 9.0 + r.y * r.y * 34.0, row == 1);
        cover = nightdrive_span(u, 0.8, wide, fz) * sat((h - y) / max(fy, 0.001) + 0.5);
        if cover <= 0.0 {
            return behind;
        }
        col = vec3<f32>(0.0045, 0.005, 0.0072) * (0.7 + 0.6 * r.y) + nightdrive.lamp * 0.014 * exp(-y * 0.28);
        // office floors: long lit strips and single windows
        let wx = u / select(1.5, 2.4, r.z > 0.5);
        let wy = y / 1.15;
        let wr = rand23(vec2<i32>(i32(floor(wx)) + i32(cell) * 97, i32(floor(wy)) + row * 50));
        let fr = rand2(vec2<i32>(i32(floor(wy)) + i32(cell) * 13, 3 + row));
        let win = nightdrive_dash(u + 0.2, select(1.5, 2.4, r.z > 0.5), select(1.05, 1.9, r.z > 0.5), fz) * nightdrive_dash(y, 1.15, 0.6, fy);
        var on = step(0.8, wr.x);
        if fr > 0.84 {
            on = 1.0;
        }
        var wc = mix(vec3<f32>(0.75, 0.9, 1.0), lamp(i32(r.z * 5.0)), 0.55);
        if r.y > 0.55 {
            wc = vec3<f32>(1.0, 0.66, 0.34);
        }
        col += wc * win * on * (0.14 + 0.42 * wr.y) * select(1.0, 0.6, row == 1);
        // a vertical neon sign on some
        if row == 0 && r.z < 0.22 && r.x > 0.55 {
            let su = u - 1.6;
            let sm = nightdrive_box(su, 0.45, fz) * nightdrive_span(y, 2.0, h - 0.6, fy);
            let blocks = nightdrive_dash(y + 0.1, 1.1, 0.8, fy) * (0.55 + 0.45 * step(0.45, noise2(vec2<f32>(su * 5.0, y * 4.3 + cell * 7.0))));
            col = mix(col, lamp(i32(r.y * 9.0)) * (0.25 + 2.6 * blocks), sm);
        }
    }
    if cover <= 0.0 {
        return behind;
    }
    col *= fade;
    return vec4<f32>(mix(behind.rgb, col, cover), select(behind.a, t, cover > 0.5));
}

// An LED board showing the cover, on two legs beside the road (or, every third one, hung from a gantry).
fn nightdrive_board(ro: vec3<f32>, rd: vec3<f32>, z: f32, num: i32, behind: vec4<f32>) -> vec4<f32> {
    if rd.z < 0.05 || z < 1.0 || z > 300.0 || (z > nightdrive.tin - 20.0 && z < nightdrive.tout + 8.0) {
        return behind;
    }
    let t = (z - ro.z) / rd.z;
    if t <= 0.0 || t >= behind.a {
        return behind;
    }
    let p = ro + rd * t;
    let x = p.x - nightdrive.k.x * z * z;
    let y = p.y - nightdrive.k.y * z * z;
    let side = select(-1.0, 1.0, (num & 1) == 0);
    let cx = side * 8.9;
    let cy = 4.7;
    let half_s = 3.0;
    let q = vec2<f32>(x - cx, y - cy);
    let fw = t * nightdrive.pa;
    let d = max(abs(q.x), abs(q.y)) - half_s;
    var col = behind.rgb;
    var dist = behind.a;
    let lit = 1.0 - 0.97 * nightdrive_hides(vec3<f32>(cx, cy, z), vec2<f32>(half_s));
    // legs
    let leg = max(nightdrive_box(q.x - 1.9, 0.14, fw), nightdrive_box(q.x + 1.9, 0.14, fw)) * nightdrive_span(y, 0.0, cy - half_s, fw);
    if leg > 0.0 {
        col = mix(col, vec3<f32>(0.01), leg);
    }
    let frame = sat((0.22 - d) / max(fw, 0.001) + 0.5);
    if frame > 0.0 {
        var face = vec3<f32>(0.006, 0.007, 0.009);
        if d < 0.0 {
            let uv = vec2<f32>(q.x, -q.y) / (2.0 * half_s) + 0.5;
            face = image_at(uv) * 1.55 + 0.004;
            // the LEDs show as dots when it is close
            let pitch = 0.085;
            let near = sat(1.6 - fw / pitch * 2.2);
            let cellv = fract(q / pitch) - 0.5;
            let dotm = 1.0 - smoothstep(0.22, 0.5, length(cellv));
            face *= mix(1.0, dotm * 2.0, near * 0.75);
        }
        col = mix(col, face * lit, frame);
        // a thin lit edge in the cover's colour
        col += lamp(0) * nightdrive_box(d - 0.2, 0.035, fw) * 2.2 * lit;
        if frame > 0.5 {
            dist = t;
        }
    }
    // its light in the air
    let halo = exp(-max(d, 0.0) * 1.5) * step(0.0, d);
    col += soft_at(vec2<f32>(0.5) + q / (4.0 * half_s)) * halo * lit * 0.09 * select(1.0, 3.0, nightdrive.weather == 2);
    return vec4<f32>(col, dist);
}

// Green expressway signs on a gantry.
fn nightdrive_gantry(ro: vec3<f32>, rd: vec3<f32>, z: f32, num: i32, behind: vec4<f32>) -> vec4<f32> {
    if rd.z < 0.05 || z < 0.6 || z > 320.0 || (z > nightdrive.tin - 20.0 && z < nightdrive.tout + 8.0) || nightdrive.route == 2 {
        return behind;
    }
    let t = (z - ro.z) / rd.z;
    if t <= 0.0 || t >= behind.a {
        return behind;
    }
    let p = ro + rd * t;
    let x = p.x - nightdrive.k.x * z * z;
    let y = p.y - nightdrive.k.y * z * z;
    let fw = t * nightdrive.pa;
    var col = behind.rgb;
    var dist = behind.a;
    // truss beam and posts
    let chord = max(nightdrive_box(y - 6.45, 0.07, fw), nightdrive_box(y - 5.75, 0.07, fw));
    let lace = nightdrive_box(fract(x * 1.4 + (y - 5.75) * 1.4) - 0.5, 0.06, fw * 1.4) * nightdrive_span(y, 5.75, 6.45, fw);
    let beam = max(chord, lace) * nightdrive_box(x, 6.4, fw);
    let posts = nightdrive_box(abs(x) - 6.3, 0.14, fw) * nightdrive_span(y, 0.0, 6.5, fw);
    let steel = max(beam, posts);
    if steel > 0.0 {
        col = mix(col, vec3<f32>(0.018, 0.02, 0.022) + nightdrive.lamp * 0.02, steel);
        if steel > 0.5 {
            dist = t;
        }
    }
    // two boards
    for (var i = 0; i < 2; i++) {
        let c = select(vec2<f32>(-3.3, 6.0), vec2<f32>(2.6, 6.1), i == 1);
        let h = select(vec2<f32>(1.9, 0.95), vec2<f32>(1.55, 0.85), i == 1);
        let q = vec2<f32>(x, y) - c;
        let d = nightdrive_rbox(q, h, 0.12);
        let m = sat(-d / max(fw, 0.001) + 0.5);
        if m <= 0.0 {
            continue;
        }
        var face = select(vec3<f32>(0.006, 0.19, 0.09), vec3<f32>(0.008, 0.07, 0.3), ((num + i) & 3) == 0);
        var ink = nightdrive_box(d + 0.09, 0.028, fw);
        // lettering: rows of square characters, built from strokes
        let gq = vec2<f32>(q.x + h.x - 0.28, q.y - 0.12);
        let ch = vec2<f32>(floor(gq.x / 0.52), floor(gq.y / 0.62));
        if ch.x >= 0.0 && ch.x < floor((h.x * 2.0 - 0.5) / 0.52) - 1.0 && ch.y == 0.0 {
            let f = vec2<f32>(fract(gq.x / 0.52) * 0.52, gq.y) - vec2<f32>(0.23, 0.22);
            let kr = rand23(vec2<i32>(i32(ch.x) + num * 17 + i * 5, 4));
            let bars = max(nightdrive_box(f.y - 0.17, 0.025, fw), max(nightdrive_box(f.y - (kr.x - 0.5) * 0.2, 0.025, fw), nightdrive_box(f.y + 0.17, 0.025, fw) * step(0.4, kr.y))) * nightdrive_box(f.x, 0.19, fw);
            let stems = max(nightdrive_box(f.x - (kr.z - 0.5) * 0.24, 0.025, fw), nightdrive_box(abs(f.x) - 0.17, 0.022, fw) * step(0.55, kr.x)) * nightdrive_box(f.y, 0.2, fw);
            ink = max(ink, max(bars, stems));
        }
        // small latin line and an arrow
        let small = nightdrive_box(q.y + 0.28, 0.07, fw) * nightdrive_box(q.x + h.x * 0.28, h.x * 0.55, fw) * step(0.35, noise2(vec2<f32>(q.x * 11.0, f32(num))));
        let aq = q - vec2<f32>(h.x - 0.5, -0.05);
        let arrow = max(nightdrive_box(aq.x, 0.065, fw) * nightdrive_span(aq.y, -0.55, 0.15, fw), sat((0.0 - max(abs(aq.x) * 1.3 + aq.y - 0.5, 0.12 - aq.y)) / max(fw, 0.001) + 0.5));
        ink = max(ink, max(small * 0.8, arrow));
        face = mix(face, vec3<f32>(0.85), ink);
        face *= 0.6 + 0.35 * sat(1.0 - abs(q.y) / h.y * 0.5) + 0.8 * nightdrive_head(0.0, 0.5, z);
        face *= 1.0 - 0.96 * nightdrive_hides(vec3<f32>(c, z), h);
        col = mix(col, face, m);
        if m > 0.5 {
            dist = t;
        }
    }
    return vec4<f32>(col, dist);
}

// A road bridge passing over.
fn nightdrive_bridge(ro: vec3<f32>, rd: vec3<f32>, z0: f32, behind: vec4<f32>) -> vec4<f32> {
    if (z0 > nightdrive.tin - 40.0 && z0 < nightdrive.tout + 20.0) || nightdrive.route == 2 || z0 > 340.0 {
        return behind;
    }
    var col = behind.rgb;
    var dist = behind.a;
    // underside, with girders
    let tu = nightdrive_cross(ro.y, rd.y, nightdrive.k.y, ro.z, rd.z, 6.9);
    if tu < dist {
        let p = ro + rd * tu;
        let dz = p.z - z0;
        if dz > 0.0 && dz < 16.0 {
            let x = p.x - nightdrive.k.x * p.z * p.z;
            let fx = tu * nightdrive.pa;
            let girder = nightdrive_box(fract(x / 2.2) * 2.2 - 1.1, 0.22, fx);
            let cross_beam = nightdrive_box(fract(dz / 5.3) * 5.3 - 2.6, 0.25, fx * 3.0);
            var c = vec3<f32>(0.006) + nightdrive.lamp * (0.02 + 0.075 * girder + 0.05 * cross_beam) * (0.6 + 0.4 * noise2(vec2<f32>(x * 0.5, dz)));
            col = c;
            dist = tu;
        }
    }
    if rd.z > 0.05 && z0 > 0.3 {
        let t = (z0 - ro.z) / rd.z;
        if t > 0.0 && t < dist {
            let p = ro + rd * t;
            let x = p.x - nightdrive.k.x * z0 * z0;
            let y = p.y - nightdrive.k.y * z0 * z0;
            let fw = t * nightdrive.pa;
            let deck = nightdrive_span(y, 6.9, 8.7, fw);
            let pier = nightdrive_box(abs(x) - 7.4, 0.55, fw) * nightdrive_span(y, 0.0, 6.9, fw);
            let m = max(deck, pier);
            if m > 0.0 {
                var c = vec3<f32>(0.022, 0.023, 0.026) * (0.7 + 0.5 * noise2(vec2<f32>(x * 0.9, y * 2.0)));
                c += nightdrive.lamp * 0.07 * exp(-abs(y - 6.9) * 2.0) * deck;
                c += nightdrive.lamp * 0.06 * exp(-max(y, 0.0) * 0.6) * pier;
                c = mix(c, vec3<f32>(0.004), nightdrive_box(y - 7.7, 0.03, fw) * deck);
                // height limit sign and hazard stripes
                let hz = nightdrive_span(y, 6.9, 7.15, fw) * nightdrive_box(x, 5.7, fw);
                let stripe = nightdrive_dash(x + y, 0.9, 0.45, fw * 1.4);
                c = mix(c, mix(vec3<f32>(0.008), vec3<f32>(0.75, 0.5, 0.03), stripe), hz);
                col = mix(col, c, m);
                if m > 0.5 {
                    dist = t;
                }
            }
        }
    }
    return vec4<f32>(col, dist);
}

// The mouth of the tunnel: a concrete face with a lit rim.
fn nightdrive_portal(ro: vec3<f32>, rd: vec3<f32>, behind: vec4<f32>) -> vec4<f32> {
    let z = nightdrive.tin;
    if rd.z < 0.05 || z < 0.3 || z > 300.0 || nightdrive.route == 1 {
        return behind;
    }
    let t = (z - ro.z) / rd.z;
    if t <= 0.0 || t >= behind.a {
        return behind;
    }
    let p = ro + rd * t;
    let x = p.x - nightdrive.k.x * z * z;
    let y = p.y - nightdrive.k.y * z * z;
    let fw = t * nightdrive.pa;
    let open = max(abs(x) - nightdrive_W, y - nightdrive_CEIL);
    let m = sat(open / max(fw, 0.001) + 0.5) * sat((8.6 - y) / max(fw, 0.001) + 0.5) * sat((14.0 - abs(x)) / max(fw, 0.001) + 0.5) * step(0.0, y);
    var col = behind.rgb;
    var dist = behind.a;
    if m > 0.0 {
        var c = vec3<f32>(0.035, 0.035, 0.037) * (0.6 + 0.7 * noise2(vec2<f32>(x * 0.7, y * 1.9)));
        c *= 1.0 - 0.5 * nightdrive_box(fract(x / 2.4) * 2.4 - 1.2, 0.02, fw);
        c *= 0.4 + nightdrive.lamp * 0.8 * exp(-max(open, 0.0) * 1.1) + 0.5 * nightdrive_head(0.0, 0.5, z);
        // lit rim round the mouth
        c += nightdrive.lamp2 * nightdrive_box(open - 0.12, 0.07, fw) * 4.0;
        // name plate
        let plate = nightdrive_box(x, 1.7, fw) * nightdrive_box(y - 6.6, 0.42, fw);
        let glyph = nightdrive_dash(x + 0.1, 0.55, 0.4, fw) * nightdrive_box(y - 6.6, 0.24, fw) * step(0.4, noise2(vec2<f32>(x * 9.0, y * 9.0)));
        c = mix(c, mix(vec3<f32>(0.008, 0.16, 0.08), vec3<f32>(0.8), glyph * nightdrive_box(x, 1.4, fw)), plate);
        col = mix(col, c, m);
        if m > 0.5 {
            dist = t;
        }
    }
    return vec4<f32>(col, dist);
}

// The way out, seen from inside: a concrete collar, washed by the lamps outside.
fn nightdrive_exit(ro: vec3<f32>, rd: vec3<f32>, behind: vec4<f32>) -> vec4<f32> {
    let z = nightdrive.tout;
    if rd.z < 0.05 || z < 0.3 || z > 300.0 || nightdrive.route == 1 {
        return behind;
    }
    let t = (z - ro.z) / rd.z;
    if t <= 0.0 || t >= behind.a {
        return behind;
    }
    let p = ro + rd * t;
    let x = p.x - nightdrive.k.x * z * z;
    let y = p.y - nightdrive.k.y * z * z;
    let fw = t * nightdrive.pa;
    // the opening has cut corners, as bored tunnels do
    let ox = nightdrive_W - 0.42 - abs(x);
    let oy = nightdrive_CEIL - 0.55 - y;
    let inner = min(min(ox, oy), (ox + oy - 1.1) * 0.7071);
    let m = sat(0.5 - inner / max(fw, 0.001)) * step(0.0, y);
    var col = behind.rgb;
    // night air glowing in the mouth: bright at the top edge, gone at the road
    col += mix(nightdrive.lamp, vec3<f32>(0.7), 0.35) * 0.05 * exp(-max(inner, 0.0) * 0.55) * (1.0 - m) * smoothstep(0.0, 4.0, y);
    if m > 0.0 {
        var c = vec3<f32>(0.03) * (0.6 + 0.6 * noise2(vec2<f32>(x * 1.1, y * 2.3)));
        c *= mix(nightdrive.lamp, vec3<f32>(1.0), 0.4) * (0.5 + 2.6 * exp(inner * 5.0));
        // reflective edge of the collar
        c += mix(nightdrive.lamp, vec3<f32>(1.0), 0.6) * 0.45 * nightdrive_box(inner + 0.05, 0.03, fw);
        // chevrons where a car could hit it
        let foot = nightdrive_span(y, 0.35, 1.7, fw) * step(ox, 0.0);
        c = mix(c, mix(vec3<f32>(0.01), vec3<f32>(0.85, 0.55, 0.05) * 0.5, nightdrive_dash(y + abs(x), 0.5, 0.25, fw)), foot);
        col = mix(col, c, m);
    }
    return vec4<f32>(col, select(behind.a, t, m > 0.5));
}

// Other cars ahead: a body, a cabin and two tail lamps.
fn nightdrive_slab(ro: vec3<f32>, rd: vec3<f32>, lo: vec3<f32>, hi: vec3<f32>) -> vec2<f32> {
    let inv = 1.0 / (rd + vec3<f32>(1.0e-6));
    let a = (lo - ro) * inv;
    let b = (hi - ro) * inv;
    let n = min(a, b);
    let f = max(a, b);
    return vec2<f32>(max(max(n.x, n.y), n.z), min(min(f.x, f.y), f.z));
}

fn nightdrive_traffic(ro: vec3<f32>, rd: vec3<f32>, behind: vec4<f32>) -> vec4<f32> {
    var col = behind.rgb;
    var dist = behind.a;
    var glow = vec3<f32>(0.0);
    for (var i = 0; i < 3; i++) {
        let fi = f32(i);
        let span = 280.0;
        // they drive too, only slower: we gain on them
        let raw = 46.0 + fi * 97.0 - nightdrive.s * 0.5;
        let z = 3.0 + raw - floor(raw / span) * span;
        let lane = select(3.5, -3.5, i == 1);
        let cx = lane + nightdrive.k.x * z * z;
        let cy = nightdrive.k.y * z * z;
        let o = ro - vec3<f32>(cx, cy, z);
        // the same coupe a touch taller or longer, each in its own paint
        let size = vec3<f32>(1.0, 1.0 + 0.1 * f32(i % 2), 1.0 + 0.04 * fi);
        let t = nightdrive_find(o / size, rd / size, 44, 0.0);
        if t > 0.0 && t < dist {
            let q = o / size + rd / size * t;
            let skin = nightdrive_skin(q);
            let m = skin.map;
            let fw = t * nightdrive.pa;
            let n = normalize(skin.n / size);
            let light = nightdrive_street(lane, 1.2, z + q.z);
            let ndv = sat(dot(n, -rd));
            let fres = 0.05 + 0.95 * pow(1.0 - ndv, 5.0);
            let paints = array<vec3<f32>, 3>(vec3<f32>(0.16, 0.17, 0.18), vec3<f32>(0.1, 0.012, 0.01), vec3<f32>(0.012, 0.02, 0.045));
            let own = paints[i] * m.kind[1] + vec3<f32>(0.003) * (m.kind[2] + m.kind[4] + m.kind[6]) + vec3<f32>(0.08) * (m.kind[5] + m.kind[7]) + vec3<f32>(0.03, 0.001, 0.001) * m.kind[3];
            let rr = reflect(rd, n);
            // headlights of whoever follows (us) on its back, lamps and sky on its top
            let ours = nightdrive_head(cx, 0.6, z) * sat(-n.z);
            var c = own * (light * (0.25 + 0.75 * sat(n.y)) + vec3<f32>(1.0, 0.92, 0.8) * ours * 1.2) * m.ao;
            c += (light * 0.5 + nightdrive.lamp * 0.03) * fres * smoothstep(-0.1, 0.8, rr.y) * m.ao * m.ao * (m.kind[1] + m.kind[2] + 0.3 * m.kind[4]);
            // its paint mirrors the lit barriers as a band at the horizon, and lamps as bars sliding over the roof
            let shine = m.ao * m.ao * (m.kind[1] + m.kind[2] + 0.8 * m.kind[7]);
            let band = smoothstep(-0.03, 0.03, rr.y) * smoothstep(0.24, 0.08, rr.y);
            let slide = pow(0.5 + 0.5 * cos(TAU * (q.z + z + nightdrive.s + rr.z / max(rr.y, 0.15) * 6.0) / 20.0), 8.0);
            c += (light * 0.9 * band + nightdrive.lamp * slide * 0.8 * smoothstep(0.1, 0.5, rr.y)) * (0.07 + fres) * shine;
            let near = vec2<f32>(abs(q.x) - 0.6, q.y - 0.83);
            c += vec3<f32>(0.07, 0.001, 0.0005) * exp(-dot(near, near) * 9.0) * smoothstep(0.6, 0.0, q.z) * m.kind[1];
            c += nightdrive_taillight(q, fw) * m.kind[3] * 0.8;
            c = mix(c, vec3<f32>(0.16, 0.16, 0.14), m.kind[8]);
            col = c;
            dist = t;
        }
        // the glare of the two lamps, streaked a little
        for (var k = 0; k < 2; k++) {
            let at = vec3<f32>(cx + select(-0.6, 0.6, k == 1), cy + 0.84, z + 0.12);
            let q = nightdrive_point(ro, rd, at, 0.11, 0.0, dist + 0.2);
            glow += vec3<f32>(1.0, 0.025, 0.012) * (q.x * 3.0 + q.y * 0.09);
        }
    }
    return vec4<f32>(col + glow, dist);
}

// Everything except our own car: colour, and how far the first solid thing is.
fn nightdrive_env(ro: vec3<f32>, rd: vec3<f32>, detail: bool) -> vec4<f32> {
    var hit = vec4<f32>(0.0, 0.0, 0.0, nightdrive_FAR);
    let k = nightdrive.k;
    var tg = nightdrive_FAR;
    if rd.y < 0.2 {
        tg = nightdrive_cross(ro.y, rd.y, k.y, ro.z, rd.z, 0.0);
    }
    if tg < 700.0 {
        let p = ro + rd * tg;
        let x = p.x - k.x * p.z * p.z;
        if abs(x) <= nightdrive_W + 0.05 {
            hit = vec4<f32>(nightdrive_asphalt(x, p.z, tg, rd), tg);
        }
    }
    // beyond the edges and above: sky, then what stands beside the road
    if hit.a >= nightdrive_FAR {
        hit = vec4<f32>(nightdrive_sky(rd), 650.0);
        if nightdrive.route == 2 {
            hit = nightdrive_block(ro, rd, -11.5, 1, hit);
            hit = nightdrive_block(ro, rd, -7.4, 0, hit);
        } else {
            for (var i = 0; i < 4; i++) {
                hit = nightdrive_tower(ro, rd, select(-1.0, 1.0, (i & 1) == 1), 1 - i / 2, hit);
            }
        }
    }
    // barriers, tunnel walls
    for (var i = 0; i < 2; i++) {
        let side = select(-1.0, 1.0, i == 1);
        let t = nightdrive_cross(ro.x, rd.x, k.x, ro.z, rd.z, side * nightdrive_W);
        if t >= hit.a + 0.02 || t > 520.0 {
            continue;
        }
        let p = ro + rd * t;
        let y = p.y - k.y * p.z * p.z;
        let tun = nightdrive_inside(p.z);
        let top = select(1.12, nightdrive_CEIL, tun);
        if y < -0.05 || y > top {
            continue;
        }
        let w = nightdrive_wall(p.x - k.x * p.z * p.z, y, p.z, t, side, tun);
        hit = vec4<f32>(mix(hit.rgb, w.rgb, w.a), select(hit.a, t, w.a > 0.5));
    }
    // tunnel roof
    if rd.y > 0.005 {
        let t = nightdrive_cross(ro.y, rd.y, k.y, ro.z, rd.z, nightdrive_CEIL);
        if t < hit.a {
            let p = ro + rd * t;
            let x = p.x - k.x * p.z * p.z;
            if nightdrive_inside(p.z) && abs(x) <= nightdrive_W {
                hit = vec4<f32>(nightdrive_roof(x, p.z, t, rd), t);
            }
        }
    }
    hit = nightdrive_exit(ro, rd, hit);
    hit = nightdrive_portal(ro, rd, hit);
    let g = nightdrive_next(168.0, 40.0, 0.5);
    hit = nightdrive_gantry(ro, rd, g.x + 168.0, i32(g.y) + 1, hit);
    hit = nightdrive_gantry(ro, rd, g.x, i32(g.y), hit);
    let br = nightdrive_next(240.0, -40.0, 16.0);
    hit = nightdrive_bridge(ro, rd, br.x, hit);
    let b = nightdrive_next(112.0, 70.0, 0.5);
    hit = nightdrive_board(ro, rd, b.x + 112.0, i32(b.y) + 1, hit);
    hit = nightdrive_board(ro, rd, b.x, i32(b.y), hit);
    if detail {
        hit = nightdrive_traffic(ro, rd, hit);
    }
    return vec4<f32>(nightdrive_lamps(ro, rd, hit.a, detail, hit.rgb), hit.a);
}

// --- the cars: one real coupe, baked into three height maps (from behind, from the side, from above) with its
// normals, materials and occlusion; the car is what all three agree on. Rear bumper at z = 0, nose at 4.4 --- //

struct NightdriveTexel {
    n: vec2<f32>,
    ao: f32,
    kind: array<f32, 10>,
}

fn nightdrive_depth(px: vec2<f32>, lo: vec2<f32>, hi: vec2<f32>) -> f32 {
    return textureSampleLevel(t_model, s_linear, clamp(px, lo + 0.5, hi - 0.5) / vec2<f32>(1024.0, 832.0), 0.0).r;
}

// Which map says what about q: behind the rear (x), beside the flank (y), above the top (z). Inside if all are below 0.
fn nightdrive_hull(q: vec3<f32>) -> vec3<f32> {
    let col = q.z * 232.727;
    let x = abs(q.x);
    return vec3<f32>(
        nightdrive_depth(vec2<f32>(q.y * 275.862, 576.0 + x * 256.0), vec2<f32>(0.0, 576.0), vec2<f32>(400.0, 832.0)) * 4.4 - q.z,
        x - nightdrive_depth(vec2<f32>(col, q.y * 242.759), vec2<f32>(0.0), vec2<f32>(1024.0, 352.0)),
        q.y - nightdrive_depth(vec2<f32>(col, 352.0 + x * 224.0), vec2<f32>(0.0, 352.0), vec2<f32>(1024.0, 576.0)) * 1.45);
}

// What a map holds at a pixel, its materials weighted, so that their borders stay smooth.
fn nightdrive_texel(px: vec2<f32>, lo: vec2<f32>, hi: vec2<f32>) -> NightdriveTexel {
    var out: NightdriveTexel;
    let c = clamp(px, lo + 0.5, hi - 0.5) - 0.5;
    let f = fract(c);
    var total = 0.0;
    for (var i = 0; i < 4; i++) {
        let o = vec2<f32>(f32(i & 1), f32(i >> 1u));
        let at = clamp(floor(c) + o, lo, hi - 1.0);
        let s = textureLoad(t_model, vec2<i32>(at), 0);
        let m = s.a * 16.0;
        let id = i32(m);
        if id == 0 {
            continue;
        }
        let w = mix(1.0 - f.x, f.x, o.x) * mix(1.0 - f.y, f.y, o.y) + 1.0e-4;
        out.n += (s.gb * 2.0 - 1.0) * w;
        out.ao += sat((fract(m) - 0.02) / 0.9) * w;
        out.kind[min(id, 9)] += w;
        total += w;
    }
    total = max(total, 1.0e-4);
    out.n /= total;
    out.ao /= total;
    for (var i = 1; i < 10; i++) {
        out.kind[i] /= total;
    }
    return out;
}

// The way to the car along a ray through its own space; -1 if it misses.
fn nightdrive_find(o: vec3<f32>, rd: vec3<f32>, steps: i32, start: f32) -> f32 {
    let inside = nightdrive_seat;
    let box = nightdrive_slab(o, rd, vec3<f32>(-0.965, 0.0, 0.0), vec3<f32>(0.965, 1.44, 4.39));
    if box.x > box.y || box.y < 0.0 {
        return -1.0;
    }
    var t = max(max(box.x, 0.0) + 0.001, start);
    if inside > 0.0 {
        t = max(t, (inside - o.z) / max(rd.z, 0.05));
    }
    var last = t;
    for (var i = 0; i < steps; i++) {
        let h = nightdrive_hull(o + rd * t);
        let d = max(h.x, max(h.y, h.z));
        if d < 0.0 {
            // halve the last step down to the paint
            for (var k = 0; k < 7; k++) {
                let mid = 0.5 * (last + t);
                let g = nightdrive_hull(o + rd * mid);
                if max(g.x, max(g.y, g.z)) < 0.0 {
                    t = mid;
                } else {
                    last = mid;
                }
            }
            return t;
        }
        last = t;
        t += clamp(d * 0.45, 0.012, select(0.16, 0.05, abs(o.x + rd.x * t) > 0.86));
        if t > box.y {
            break;
        }
    }
    return -1.0;
}

struct NightdriveSkin {
    n: vec3<f32>,
    rear: f32,
    map: NightdriveTexel,
}

fn nightdrive_blend(out: ptr<function, NightdriveSkin>, m: NightdriveTexel, n: vec3<f32>, w: f32) {
    (*out).n += n * w;
    (*out).map.ao += m.ao * w;
    for (var i = 1; i < 10; i++) {
        (*out).map.kind[i] += m.kind[i] * w;
    }
}

// The surface at q: from the maps that see it, each counting for as much as the surface faces it.
fn nightdrive_skin(q: vec3<f32>) -> NightdriveSkin {
    var out: NightdriveSkin;
    let h = nightdrive_hull(q);
    let x = abs(q.x);
    let col = q.z * 232.727;
    let top = max(h.x, max(h.y, h.z));
    var total = 0.0;
    if h.x > top - 0.03 {
        let m = nightdrive_texel(vec2<f32>(q.y * 275.862, 576.0 + x * 256.0), vec2<f32>(0.0, 576.0), vec2<f32>(400.0, 832.0));
        let c = sqrt(max(1.0 - dot(m.n, m.n), 0.0));
        let w = (pow(c, 7.0) + 1.0e-5) * exp((h.x - top) * 100.0);
        nightdrive_blend(&out, m, vec3<f32>(m.n, -c), w);
        out.rear = w;
        total += w;
    }
    if h.y > top - 0.03 {
        var m = nightdrive_texel(vec2<f32>(col, q.y * 242.759), vec2<f32>(0.0), vec2<f32>(1024.0, 352.0));
        let c = sqrt(max(1.0 - dot(m.n, m.n), 0.0));
        let w = (pow(c, 7.0) + 1.0e-5) * exp((h.y - top) * 100.0);
        // the drop from a wheel into its arch isn't seen by any map: rubber
        let lo = vec2<f32>(0.0);
        let hi = vec2<f32>(1024.0, 352.0);
        let at = vec2<f32>(col, q.y * 242.759);
        let drop = abs(nightdrive_depth(at + vec2<f32>(3.0, 0.0), lo, hi) - nightdrive_depth(at - vec2<f32>(3.0, 0.0), lo, hi))
            + abs(nightdrive_depth(at + vec2<f32>(0.0, 3.0), lo, hi) - nightdrive_depth(at - vec2<f32>(0.0, 3.0), lo, hi));
        let gone = smoothstep(0.07, 0.12, drop) * step(q.y, 0.78);
        for (var i = 1; i < 10; i++) {
            m.kind[i] *= 1.0 - gone;
        }
        m.kind[6] += gone;
        m.ao *= 1.0 - 0.6 * gone;
        nightdrive_blend(&out, m, vec3<f32>(c, m.n.y, m.n.x), w);
        total += w;
    }
    if h.z > top - 0.03 {
        let m = nightdrive_texel(vec2<f32>(col, 352.0 + x * 224.0), vec2<f32>(0.0, 352.0), vec2<f32>(1024.0, 576.0));
        let c = sqrt(max(1.0 - dot(m.n, m.n), 0.0));
        let w = (pow(c, 7.0) + 1.0e-5) * exp((h.z - top) * 100.0);
        nightdrive_blend(&out, m, vec3<f32>(m.n.x, c, m.n.y), w);
        total += w;
    }
    out.map.ao /= total;
    for (var i = 1; i < 10; i++) {
        out.map.kind[i] /= total;
    }
    out.rear /= total;
    out.n.x *= select(-1.0, 1.0, q.x >= 0.0);
    out.n = normalize(out.n);
    return out;
}

// The tail lamps: a hot light guide round each lens, ribs of red glass inside it.
fn nightdrive_taillight(q: vec3<f32>, fw: f32) -> vec3<f32> {
    let x = abs(q.x);
    var c = vec3<f32>(0.5, 0.008, 0.005);
    c += vec3<f32>(5.5, 0.09, 0.035) * nightdrive_box(q.y - 0.865 + (x - 0.6) * 0.03, 0.011, fw);
    c += vec3<f32>(5.5, 0.09, 0.035) * nightdrive_box(q.y - 0.805 + (x - 0.6) * 0.02, 0.011, fw);
    c += vec3<f32>(1.1, 0.012, 0.006) * nightdrive_dash(x, 0.03, 0.018, fw);
    return c * (1.0 + 0.35 * b_layer[0].beat);
}

// The number plate: letters of three by five.
fn nightdrive_plate(p: vec2<f32>, fw: f32) -> f32 {
    let rows = array<u32, 7>(5103u, 29391u, 23535u, 23275u, 0u, 31599u, 31727u);
    let c = vec2<f32>(p.x / 0.043 + 3.5, 0.5 - p.y / 0.076);
    let i = i32(floor(c.x));
    if i < 0 || i > 6 || c.y < 0.0 || c.y > 1.0 {
        return 0.0;
    }
    var sum = 0.0;
    for (var k = 0; k < 4; k++) {
        let o = vec2<f32>(f32(k & 1) - 0.5, f32(k >> 1u) - 0.5) * fw * 0.6;
        let g = vec2<f32>((fract(c.x) + o.x / 0.043) * 4.0 - 0.5, (c.y + o.y / 0.076) * 5.0);
        if g.x >= 0.0 && g.x < 3.0 && g.y >= 0.0 && g.y < 5.0 {
            sum += f32((rows[i] >> u32(i32(g.y) * 3 + i32(g.x))) & 1u) * 0.25;
        }
    }
    return sum;
}

// The words seen in glossy paint: only their light, pulled out into long soft streaks by the curve of the metal.
fn nightdrive_mirror_light(uv: vec2<f32>, axis: f32, bend: vec2<f32>) -> vec3<f32> {
    let tb = b_layer[0].text_box;
    let y = axis - (uv.y - axis) * 0.8 + bend.y;
    let x = uv.x + bend.x;
    var sum = vec3<f32>(0.0);
    for (var i = 0; i < 5; i++) {
        let at = vec2<f32>(x, mix(tb.y, tb.w, (f32(i) + 0.5) / 5.0));
        let w = words_lod(at, 5.0);
        sum += w.rgb * w.a;
    }
    let mid = 0.5 * (tb.y + tb.w);
    let reach = (y - mid) / max(tb.w - tb.y, 0.12);
    return sum / 5.0 * exp(-reach * reach * 1.6) * b_layer[0].extra.y;
}

struct NightdriveCar {
    col: vec3<f32>,
    a: f32,
}

fn nightdrive_car(ro: vec3<f32>, rd: vec3<f32>, uv: vec2<f32>, tmax: f32) -> NightdriveCar {
    var out: NightdriveCar;
    out.col = vec3<f32>(0.0);
    out.a = 0.0;
    let origin = vec3<f32>(nightdrive.carx, 0.0, nightdrive.carz);
    // the body squats and nods on its springs, a little
    let nod = b_layer[0].bass * 0.012;
    let o = ro - origin - vec3<f32>(0.0, nod * 0.4, 0.0);
    let box = nightdrive_slab(o, rd, vec3<f32>(-1.0, -0.02, -0.04), vec3<f32>(1.0, 1.47, 4.45));
    if box.x > box.y || box.y < 0.0 || box.x > tmax {
        return out;
    }
    // four looks per pixel for the outline, one of them shaded
    let side = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), rd));
    let up = cross(rd, side);
    var t = -1.0;
    var dir = rd;
    var n = vec3<f32>(0.0);
    var m: NightdriveTexel;
    var rear = 0.0;
    for (var i = 0; i < 4; i++) {
        let j = vec2<f32>(select(-0.375, 0.375, (i & 1) == 1) + select(-0.125, 0.125, i > 1), select(-0.375, 0.375, i > 1) + select(0.125, -0.125, (i & 1) == 1)) * nightdrive.pa * 1.15;
        let r = normalize(rd + side * j.x + up * j.y);
        let f = nightdrive_find(o, r, 72, t - 0.12);
        if f > 0.0 {
            out.a += 0.25;
            let s = nightdrive_skin(o + r * f);
            n += s.n;
            m.ao += s.map.ao;
            for (var k = 1; k < 10; k++) {
                m.kind[k] += s.map.kind[k];
            }
            rear = max(rear, s.rear);
            if t < 0.0 {
                t = f;
                dir = r;
            }
        }
    }
    if t < 0.0 {
        return out;
    }
    let q = o + dir * t;
    let hits = out.a * 4.0;
    m.ao /= hits;
    for (var k = 1; k < 10; k++) {
        m.kind[k] /= hits;
    }
    // where the looks disagree there is a crease: it mirrors a blur, not sparks
    let spread = sqrt(max(2.0 - 2.0 * length(n) / hits, 0.0));
    let agree = smoothstep(0.2, 0.02, spread);
    n = normalize(n);
    if dot(n, dir) > 0.0 {
        n = normalize(n - dir * dot(n, dir) * 1.02);
    }
    let p = origin + q;
    let fw = t * nightdrive.pa;
    let ndv = sat(dot(n, -dir));
    let street = nightdrive_street(nightdrive.carx + q.x, 1.3, nightdrive.carz + q.z);
    let x = abs(q.x);
    let paint = m.kind[1];
    let glass = m.kind[2];
    let lens = m.kind[3];
    let trim = m.kind[4] + m.kind[9];
    let chrome = m.kind[5];
    let tyre = m.kind[6];
    let rim = m.kind[7];
    let plate = m.kind[8];
    // what each is made of: its own colour, how much it mirrors head on, how clearly
    let body = mix(vec3<f32>(0.0045, 0.005, 0.0065), nightdrive.lamp2 * 0.012, 0.35);
    let own = body * paint + vec3<f32>(0.0012, 0.0016, 0.0022) * glass + vec3<f32>(0.0035) * trim
        + vec3<f32>(0.05) * chrome + vec3<f32>(0.004) * tyre + vec3<f32>(0.05, 0.05, 0.055) * rim + vec3<f32>(0.03, 0.001, 0.001) * lens;
    let f0 = 0.055 * paint + 0.05 * glass + 0.02 * trim + 0.6 * chrome + 0.01 * tyre + 0.32 * rim + 0.05 * lens + 0.03 * plate;
    let gloss = paint + glass * 1.15 + trim * 0.22 + chrome + tyre * 0.1 + rim * 0.75 + lens * 0.8 + plate * 0.2;
    let fres = f0 + (1.0 - f0) * pow(1.0 - ndv, 5.0);
    let ao = m.ao;
    // light from the lamps overhead, the walls and the sky
    let over = sat(n.y * 0.6 + 0.4);
    var col = own * (street * 2.2 * over + vec3<f32>(0.25, 0.3, 0.4) * 0.12 * over) * ao;
    if rim > 0.01 {
        // spokes blur into rings while it rolls
        let zc = select(3.6, 0.95, q.z < 2.2);
        let rad = length(q.yz - vec2<f32>(0.33, zc));
        col += street * rim * (0.05 + 0.12 * smoothstep(0.2, 0.3, rad)) * ao;
    }
    // reflections: the road, the walls, every lamp that goes by
    var rr = reflect(dir, n);
    rr.y = max(rr.y, -0.35);
    nightdrive_mirror = 1.0;
    let blur = clamp(3.0 * spread / nightdrive.pa, 7.0, 400.0);
    nightdrive.pa *= blur;
    let env = nightdrive_env(p + n * 0.02, rr, false);
    nightdrive.pa /= blur;
    nightdrive_mirror = 0.0;
    let open = mix(ao * ao, 1.0, 0.06);
    col += min(env.rgb, vec3<f32>(mix(0.12, 4.0, agree * agree))) * fres * gloss * open * 1.7;
    // the glow of the city above: a broad gradient over everything that faces up
    let dome = nightdrive.lamp * 0.028 + vec3<f32>(0.008, 0.01, 0.017);
    col += dome * smoothstep(-0.05, 0.9, rr.y) * (fres * 2.2 + 0.03) * gloss * open;
    // every lamp we pass under pours one long bar of light over roof, glass and shoulders
    let zw = q.z + nightdrive.s + rr.z / max(rr.y, 0.12) * 6.0;
    let pour = 0.5 + 0.5 * cos(TAU * zw / mix(20.0, 7.0, nightdrive_in_tunnel(nightdrive.carz)));
    let off = q.x + rr.x / max(rr.y, 0.12) * 5.0;
    let bar = 1.0 / (1.0 + off * off * 0.5);
    col += mix(nightdrive.lamp, vec3<f32>(1.0), 0.35) * pow(pour, 7.0) * bar * sat(rr.y * 1.4) * gloss * open * select(0.55, 0.0, nightdrive.route == 2) * (0.12 + fres * 2.0);
    // rim light from the lit road ahead draws the outline
    col += (nightdrive.lamp * 0.6 + 0.3) * pow(1.0 - ndv, 4.0) * sat(n.y + 0.35) * 0.16 * min(gloss, 1.0) * ao;
    // red of its own lamps on the lid, the bumper and the road side
    let red = vec3<f32>(1.0, 0.012, 0.006);
    let away = vec2<f32>(x - 0.6, q.y - 0.83);
    col += red * 0.05 * exp(-dot(away, away) * 9.0) * smoothstep(0.7, 0.0, q.z) * (paint + trim * 0.5) * (1.0 - lens) * (0.5 + 0.5 * ao);
    col += red * 0.03 * sat(-n.y + 0.2) * smoothstep(0.7, 0.2, q.y) * smoothstep(0.6, 0.0, q.z) * ao;
    // lamps
    var emit = vec3<f32>(0.0);
    if rear > 0.5 || q.z < 0.6 {
        emit += nightdrive_taillight(q, fw) * lens * mix(ao, 1.0, 0.6);
        // third brake lamp under the rear glass's top edge
        emit += red * 2.4 * nightdrive_box(q.x, 0.15, fw) * nightdrive_box(q.y - 1.27, 0.009, fw) * glass;
    }
    if plate > 0.01 {
        let c = vec2<f32>(q.x, q.y - 0.79);
        var pc = vec3<f32>(0.62, 0.62, 0.56) * (0.45 + 0.8 * sat((q.y - 0.72) * 8.0));
        let digits = nightdrive_plate(vec2<f32>(-c.x, c.y), fw);
        pc = mix(pc, vec3<f32>(0.012, 0.03, 0.06), digits);
        col = mix(col, pc * 0.32, plate);
    }
    // the words fall on the paint and the glass as soft light
    let tb = b_layer[0].text_box;
    let wm = nightdrive_mirror_light(uv, 0.56, n.xz * vec2<f32>(0.22, 0.05));
    col += wm * sat(n.y * 1.6 - 0.1) * 0.14 * min(gloss, 1.0) * ao;
    let halo = halo_at(vec2<f32>(uv.x, 0.5 * (tb.y + tb.w)));
    col += halo * (0.015 + 0.3 * fres) * sat(n.y + 0.2) * gloss * 0.6 * ao;
    out.col = col + emit;
    return out;
}

// --- weather --- //

// Rain or snow coming at us: drops live on tubes round the road's axis, so they stream out from where we're heading.
fn nightdrive_fall(rd: vec3<f32>, snow: bool) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let ahead = max(rd.z, 0.05);
    let r = length(rd.xy) / ahead;
    if r < 0.02 {
        return sum;
    }
    let ang = atan2(rd.y, rd.x) / TAU + 0.5;
    let px = nightdrive.pa;
    let layers = select(2, 3, snow);
    for (var i = 0; i < layers; i++) {
        let fi = f32(i);
        let radius = 1.3 + fi * 1.7;
        let z = radius / r;
        let cells = floor(select(130.0, 46.0 + 30.0 * fi, snow));
        let a = ang * cells + select(0.0, sin(z * 0.6 + b_layer[0].time + fi) * 0.35, snow);
        let col_i = floor(a);
        let ca = col_i - cells * floor(col_i / cells);
        let h = rand23(vec2<i32>(i32(ca), 300 + i));
        let len = select(3.2, 6.0, snow);
        let w = z + nightdrive.s * select(1.0, 0.85, snow) + h.x * len;
        let along = fract(w / len) * len;
        let id = rand23(vec2<i32>(i32(floor(w / len)) % 500, i32(ca) + 900 + i * 131));
        if id.x > select(0.5, 0.62, snow) {
            continue;
        }
        // distance across the streak, in radians
        let off = (fract(a) - 0.25 - 0.5 * id.y) * TAU / cells * r;
        let near = sat((z - 1.0) / 2.0) * (1.0 - smoothstep(18.0, 40.0, z));
        if snow {
            let sz = 0.014 / z;
            let dz = (along - len * 0.5) * r / z;
            let streak = max(abs(dz) - 0.09 / z * r * (1.0 + nightdrive.v * 0.04), 0.0);
            let d = length(vec2<f32>(off, streak));
            sum += vec3<f32>(0.75, 0.8, 0.9) * sat(1.0 - d / max(sz, px * 1.1)) * near * (0.25 + 0.8 * id.z) * min(1.0, sz / px + 0.35);
        } else {
            let body = nightdrive_box(along - len * 0.5, 0.18 + nightdrive.v * 0.006, 0.15);
            let m = sat(1.0 - abs(off) / (px * 1.1));
            sum += vec3<f32>(0.55, 0.65, 0.85) * m * body * near * 0.14 * (0.4 + id.z);
        }
    }
    return sum;
}

// --- the picture --- //

@fragment
fn fs_nightdrive(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let st0 = flow_at(vec2<f32>(0.125, 0.5));
    let st1 = flow_at(vec2<f32>(0.375, 0.5));
    var w: NightdriveWorld;
    w.s = st0.x + st0.y;
    w.v = st0.z;
    w.route = i32(l.knobs.x + 0.5);
    w.weather = i32(l.knobs.y + 0.5);
    let view = i32(l.knobs.z + 0.5);
    let lights = i32(l.knobs.w + 0.5);
    let ph = w.s / nightdrive_P * TAU;
    let bend = 0.00085 * sin(ph * 2.0) + 0.0006 * sin(ph * 5.0 + 1.3);
    let hill = 0.00022 * sin(ph * 3.0 + 0.4);
    w.k = vec2<f32>(bend, hill);
    if w.route == 2 {
        w.k = vec2<f32>(bend * 1.9 + 0.0009 * sin(ph * 13.0), hill * 1.4);
    }
    // the tunnel
    let rel_in = (fract((st1.x - w.s) / nightdrive_P + 0.5) - 0.5) * nightdrive_P;
    let rel_out = (fract((st1.y - w.s) / nightdrive_P + 0.5) - 0.5) * nightdrive_P;
    let mode = i32(st1.z + 0.5);
    w.tin = 9000.0;
    w.tout = 9500.0;
    if mode >= 1 {
        w.tin = rel_in;
        w.tout = select(9000.0, rel_out, mode == 2);
    }
    if w.route == 1 {
        w.tin = -200.0;
        w.tout = 9000.0;
    }
    w.hook = l.cut.w;
    w.pa = 1.0 / (l.res.y * 1.25);
    w.blur = w.v * (0.012 + 0.012 * l.cut.w);
    // colours of the light
    let sodium = vec3<f32>(1.0, 0.43, 0.07);
    var c1 = mix(lamp(0), sodium, 0.18);
    var c2 = lamp(1);
    if luma(c1) < 0.12 {
        c1 = c1 + vec3<f32>(0.12);
    }
    if lights == 1 {
        c1 = sodium;
        c2 = vec3<f32>(0.15, 0.85, 0.7);
    } else if lights == 2 {
        c1 = vec3<f32>(0.62, 0.78, 1.0);
        c2 = vec3<f32>(0.1, 0.35, 1.0);
    }
    w.lamp = c1;
    w.lamp2 = c2;

    // --- camera: which set-up this shot is --- //
    let shot = i32(l.cut.x + 0.5);
    var setup = 0;
    if view == 0 {
        let order = shot % 5;
        setup = select(select(select(select(0, 3, order == 2), 1, order == 3), 2, order == 4), 0, order <= 1);
        if order == 2 {
            setup = 3;
        }
    } else if view == 1 {
        let order = shot % 4;
        setup = select(select(0, 1, order == 2), 2, order == 3);
    } else {
        setup = 3;
    }
    let age = l.cut.y;
    let drift = age / (age + 6.0);
    // the car drifts in its lane and leans into the bends
    w.carx = 0.32 * sin(ph * 17.0) + 0.14 * sin(ph * 41.0) - w.k.x * 180.0;
    var eye = vec3<f32>(0.0, 1.66, 0.0);
    var look = vec3<f32>(0.0, 2.3, 20.0);
    var lens = 1.25;
    w.carz = 5.5 - 0.5 * drift;
    if setup == 0 {
        eye = vec3<f32>(w.carx * 0.55 - 0.25 + 0.5 * drift, 1.68 - 0.1 * drift, 0.0);
        look = vec3<f32>(eye.x * 0.55 + w.k.x * 400.0, eye.y + 0.66, 20.0);
    } else if setup == 1 {
        eye = vec3<f32>(w.carx - 0.65 + 0.35 * drift, 0.74, 0.0);
        look = vec3<f32>(eye.x * 0.8 + w.k.x * 400.0, 0.74 + 1.42, 20.0);
        w.carz = 4.3 - 0.35 * drift;
    } else if setup == 2 {
        let s = select(-1.0, 1.0, (shot / 4) % 2 == 0);
        eye = vec3<f32>(w.carx + s * (2.75 - 0.35 * drift), 1.05, 0.0);
        look = vec3<f32>(eye.x - s * (4.1 - 0.8 * drift), 1.05 + 1.0, 20.0);
        lens = 1.3;
        w.carz = 4.9;
    } else {
        eye = vec3<f32>(w.carx + 0.05 * sin(age * 0.35), 1.1 - 0.02 * drift, 0.0);
        look = vec3<f32>(eye.x + w.k.x * 380.0 + 0.3 * sin(age * 0.21), eye.y + 0.3, 20.0);
        lens = 1.15;
        w.carz = -2.95;
    }
    // road shake and a thump on the kick
    eye.y += (noise1(w.s * 0.7) - 0.5) * 0.012 + l.beat * 0.008;
    w.pa = 1.0 / (l.res.y * lens);
    w.front = select(w.carz + 4.3, 2.7, setup == 3);
    nightdrive = w;
    nightdrive_eye = eye;
    nightdrive_look = look;
    nightdrive_lens = vec2<f32>(0.0, lens);
    // the picture steps back behind the words
    let bx = max(abs(v.uv - 0.5 * (l.text_box.xy + l.text_box.zw)) - 0.5 * (l.text_box.zw - l.text_box.xy), vec2<f32>(0.0)) * vec2<f32>(aspect(), 1.0);
    nightdrive_calm = l.extra.y * (1.0 - smoothstep(0.0, 0.17, length(bx)));

    let p = centred(v.uv);
    let roll = w.k.x * 14.0 + select(0.0, 0.012 * sin(age * 0.3), setup == 2);
    let rd = ray(p, eye, look, roll, lens);

    let env = nightdrive_env(eye, rd, true);
    var col = env.rgb;
    var depth = env.a;
    let calm = nightdrive_calm;
    nightdrive_calm = 0.0;

    // atmosphere
    let far = min(depth, 600.0);
    let tunk = nightdrive_in_tunnel(min(far * rd.z, 200.0));
    if nightdrive.weather == 2 {
        // fog from a few car lengths out: the near road stays sharp
        let f = 1.0 - exp(-max(far - 9.0, 0.0) * 0.017);
        let fc = nightdrive.lamp * mix(0.05, 0.035, tunk) * (1.0 - 0.6 * sat(rd.y * 2.2)) + vec3<f32>(0.004, 0.005, 0.008);
        col = mix(col, fc, f * 0.9);
        col = nightdrive_lamps(eye, rd, min(depth, 130.0), false, col * 1.0);
    } else {
        let f = 1.0 - exp(-max(far - 30.0, 0.0) * 0.0022);
        let fc = nightdrive.lamp * 0.014 + vec3<f32>(0.003, 0.004, 0.007);
        col = mix(col, fc, f * step(depth, 600.0) * (1.0 - tunk * 0.5));
    }

    // our car
    if setup != 3 {
        let car = nightdrive_car(eye, rd, v.uv, depth);
        col = mix(col, car.col, car.a);
        if car.a > 0.5 {
            depth = 4.0;
        }
        // glare of the tail lamps, with a thin horizontal flare
        var glow = vec3<f32>(0.0);
        for (var i = 0; i < 4; i++) {
            let sx = select(-1.0, 1.0, i >= 2);
            let lx = select(0.5, 0.68, (i & 1) == 1);
            let at = vec3<f32>(w.carx + sx * lx, 0.835, w.carz + 0.12);
            let pr = project(at, eye, look, roll, lens);
            if pr.z > 0.1 {
                let d = p - pr.xy;
                let r = 0.075 * lens / pr.z;
                let d2 = dot(d, d) / (r * r);
                glow += vec3<f32>(1.0, 0.028, 0.012) * (0.34 / (1.0 + d2 * 0.9) / (1.0 + d2 * 0.05)
                    + 0.13 * exp(-abs(d.y) / (r * 0.16)) * exp(-abs(d.x) / (r * 5.5)));
            }
        }
        col += glow * (0.8 + 0.5 * l.beat) * select(1.0, 1.7, w.weather == 1 || w.weather == 2);
    }

    // --- rain makes the road damp: short broken smears under every light --- //
    if w.weather == 1 && rd.y < 0.0 && depth < 140.0 && depth != 4.0 {
        let t = nightdrive_cross(eye.y, rd.y, w.k.y, eye.z, rd.z, 0.0);
        if t < depth + 0.3 {
            let q = eye + rd * t;
            let x = q.x - w.k.x * q.z * q.z;
            let zw = q.z + w.s;
            let grain = noise2(vec2<f32>(x * 17.0, zw * 2.6));
            let grain2 = noise2(vec2<f32>(x * 6.0 + 11.0, zw * 1.1));
            let damp = 0.35 + 0.65 * smoothstep(0.3, 0.75, noise2(vec2<f32>(x * 0.55, zw * 0.11)));
            var sm = vec3<f32>(0.0);
            let dry = 1.0 - 0.92 * nightdrive_in_tunnel(q.z);
            nightdrive.pa *= 14.0;
            nightdrive_mirror = 1.0;
            for (var i = 0; i < 3; i++) {
                let tilt = (f32(i) - 1.0 + grain - 0.5) * 0.028 + (grain2 - 0.5) * 0.02;
                let n = normalize(vec3<f32>((grain - 0.5) * 0.008, 1.0, tilt));
                let rr = reflect(rd, n);
                sm += nightdrive_env(q + vec3<f32>(0.0, 0.01, 0.0), rr, false).rgb;
            }
            nightdrive.pa /= 14.0;
            nightdrive_mirror = 0.0;
            let fr = (0.03 + 0.5 * pow(1.0 - sat(-rd.y), 6.0)) * dry;
            col += min(sm / 3.0, vec3<f32>(6.0)) * damp * (0.25 + 1.5 * grain * grain) * fr * 0.85;
        }
    }
    // snow lies on the road outside the tyre tracks
    if w.weather == 3 && rd.y < 0.0 && depth < 200.0 && depth != 4.0 {
        let t = nightdrive_cross(eye.y, rd.y, w.k.y, eye.z, rd.z, 0.0);
        if t < depth + 0.3 {
            let q = eye + rd * t;
            let x = q.x - w.k.x * q.z * q.z;
            if nightdrive_inside(q.z) == false {
                let lc = x - 3.5 * floor(x / 3.5 + 0.5);
                let tr = (abs(lc) - 0.8) / (0.2 + 0.12 * noise2(vec2<f32>(x * 3.0, (q.z + w.s) * 0.7)));
                let fz = t * w.pa / max(abs(rd.y), 0.012);
                let nz = noise2(vec2<f32>(x * 5.0, (q.z + w.s) * 1.3 / (1.0 + w.blur * 2.0)));
                let amount = sat((1.0 - exp(-tr * tr)) * (0.35 + 0.9 * nz) + smoothstep(5.2, 5.6, abs(x)));
                let light = nightdrive_street(x, 0.0, q.z) * 1.6 + vec3<f32>(1.0, 0.92, 0.8) * nightdrive_head(x, 0.0, q.z) * 1.8 + vec3<f32>(0.035, 0.045, 0.07);
                col = mix(col, vec3<f32>(0.4, 0.42, 0.47) * light * (0.85 + 0.3 * nz), amount * 0.8 * sat(2.0 - fz * 0.25));
            }
        }
    }
    // our own bonnet lies over whatever the weather does to the road
    if setup == 3 {
        nightdrive_seat = 3.05;
        let car = nightdrive_car(eye, rd, v.uv, 100.0);
        nightdrive_seat = 0.0;
        col = mix(col, car.col * 0.72, car.a);
    }
    let under = nightdrive_in_tunnel(8.0);
    if w.weather == 1 && under < 0.99 {
        col += nightdrive_fall(rd, false) * (1.0 - under) * (0.6 + nightdrive.lamp);
    }
    if w.weather == 3 && under < 0.99 {
        col += nightdrive_fall(rd, true) * (1.0 - under) * (0.55 + 0.45 * nightdrive.lamp) * 0.9;
    }

    // --- the words hang in the dark above the road and light it --- //
    let tb = l.text_box;
    let texty = 0.5 * (tb.y + tb.w);
    var wd = words_at(v.uv);
    // drop the faint echo the slam style leaves round its letters
    wd.a = sat((wd.a - 0.22) / 0.78);
    let halo = halo_at(v.uv);
    // calm what is behind the letters
    let behind = sat(luma(halo_at(v.uv)) * 5.0);
    let soft = words_lod(v.uv, 5.0).a + words_lod(v.uv, 3.5).a;
    let boxed = nightdrive_in_tunnel(min(env.a * rd.z, 200.0));
    col *= 1.0 - calm * mix(0.72, 0.84, boxed) * step(depth, 4.0001 + 1000.0 * step(4.0001, depth));
    // a lamp that swings behind the line goes out altogether, no grey disc is left
    col = min(col, vec3<f32>(mix(12.0, 0.035, smoothstep(0.35, 1.0, calm) * step(4.0001, depth))));
    col *= 1.0 - 0.6 * sat(behind * 0.5 + soft * 1.3);
    // light falling from the words on the road, walls and barriers below them
    if v.uv.y > tb.w && depth < 90.0 && setup != 3 {
        let spill = halo_at(vec2<f32>(v.uv.x, texty));
        let reach = exp(-max(depth - 6.0, 0.0) * 0.045);
        col += spill * (col * 1.7 + 0.006) * reach;
    }
    // drop shadow, then the letters
    let sh = words_lod(v.uv - vec2<f32>(0.0035, -0.0065), 1.0).a;
    col *= 1.0 - 0.55 * sh * (1.0 - wd.a);
    // the sung row keeps its colour, but as light: always brighter than anything behind it
    let peak = max(max(wd.r, wd.g), max(wd.b, 0.05));
    let tint = mix(wd.rgb / peak, vec3<f32>(1.0), 0.3 + 0.3 * (1.0 - luma(wd.rgb / peak)));
    col = mix(col, tint * 3.0, wd.a);
    col += halo * 0.09 * (1.0 - wd.a);
    return vec4<f32>(col, 0.0);
}

// --- memory: how far we've driven, how fast, and where the tunnel is --- //

@fragment
fn fs_nightdrive_state(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let i = i32(v.uv.x * 4.0);
    var a = flow_at(vec2<f32>(0.125, 0.5));
    var b = flow_at(vec2<f32>(0.375, 0.5));
    let heat = l.pace.x;
    let hook = step(0.5, l.cut.w);
    // metres a second: a ballad cruises, rage flies, the hook floors it
    let target_v = mix(15.0, 31.0, smoothstep(0.15, 0.85, heat)) * (1.0 + 0.55 * l.cut.w) * (0.86 + 0.14 * l.energy + 0.16 * l.bass);
    let dt = min(l.extra.w, 0.1);
    let fresh = a.w < 0.5;
    if fresh {
        let start = l.time * target_v * 0.8 + 3.0;
        a = vec4<f32>(floor(start) % nightdrive_P, fract(start), target_v, 1.0);
        b = vec4<f32>(0.0);
    }
    var vel = a.z + (target_v - a.z) * (1.0 - exp(-dt * 1.6));
    var f = a.y + vel * dt;
    var whole = (a.x + floor(f)) % nightdrive_P;
    f = fract(f);
    let s = whole + f;
    var tin = b.x;
    var tout = b.y;
    var mode = i32(b.z + 0.5);
    let rel_in = (fract((tin - s) / nightdrive_P + 0.5) - 0.5) * nightdrive_P;
    let rel_out = (fract((tout - s) / nightdrive_P + 0.5) - 0.5) * nightdrive_P;
    let wrap = nightdrive_P;
    if fresh && hook > 0.5 {
        mode = 1;
        tin = (floor(s) - 60.0 + wrap) % wrap;
    } else if mode == 0 && hook > 0.5 {
        mode = 1;
        tin = (floor(s) + 34.0) % wrap;
    } else if mode == 1 && hook < 0.5 {
        mode = 2;
        tout = (floor(max(s + 55.0, s + rel_in + 40.0)) + wrap) % wrap;
    } else if mode == 2 && hook > 0.5 {
        mode = 1;
        if rel_out < 0.0 {
            tin = (floor(s) + 34.0) % wrap;
        }
    } else if mode == 2 && rel_out < -40.0 {
        mode = 0;
    }
    if mode >= 1 {
        let ri = (fract((tin - s) / wrap + 0.5) - 0.5) * wrap;
        if ri < -200.0 {
            tin = (floor(s) - 100.0 + wrap) % wrap;
        }
    }
    if i == 0 {
        return vec4<f32>(whole, f, vel, 1.0);
    }
    return vec4<f32>(tin, tout, f32(mode), 1.0);
}
