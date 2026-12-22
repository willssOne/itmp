// TIDE, round 3: a real full moon over a dusk sea. The cover is printed on the square sail of a lone boat; under
// water it is a Polaroid-style print drifting through the moonlight. One unbroken shot: the camera glides between
// four places (wide with the moon, under the waves, high up, low to one side) and a hero place for the break.
// Lanterns rise in the chorus. A ballad never pulses: only a rage moves with the beat.


const TIDE_UNDER: f32 = -1.2;     // camera height under water (the mean sea is at 0)
const TIDE_SAIL_W: f32 = 3.0;     // the square sail: its width (= height)
const TIDE_SAIL_FOOT: f32 = 0.9;  // its foot above the deck
const TIDE_DECK: f32 = 0.22;      // the deck above the waterline

// The cover cut to a square in the middle of the picture, so that it is never squashed.
fn tide_square(uv: vec2<f32>) -> vec3<f32> {
    let px = b_layer[0].image_px;
    let ia = px.x / max(px.y, 1.0);
    var q = uv;
    if ia > 1.0 {
        q.x = 0.5 + (uv.x - 0.5) / ia;
    } else {
        q.y = 0.5 + (uv.y - 0.5) * ia;
    }
    return image_at(q);
}

// Sea height at `p`, 0..1: many crossing wave trains, each pushed along by the ones before it.
fn tide_sea(p0: vec2<f32>, t: f32, trains: i32) -> f32 {
    var p = p0;
    var angle = 0.6;
    var freq = 0.62;
    var speed = 1.15;
    var weight = 1.0;
    var sum = 0.0;
    var total = 0.0;
    for (var i = 0; i < trains; i++) {
        let d = vec2<f32>(sin(angle), cos(angle));
        let x = dot(d, p) * freq + t * speed + f32(i) * 1.7;
        let w = exp(sin(x) - 1.0);
        p -= d * w * cos(x) * weight * 0.34;
        sum += w * weight;
        total += weight;
        weight *= 0.80;
        freq *= 1.21;
        speed *= 1.075;
        angle += 2.399;
    }
    return sum / total;
}

fn tide_normal(p: vec2<f32>, t: f32, tall: f32, e: f32, trains: i32) -> vec3<f32> {
    let h = tide_sea(p, t, trains) * tall;
    let hx = tide_sea(p + vec2<f32>(e, 0.0), t, trains) * tall;
    let hz = tide_sea(p + vec2<f32>(0.0, e), t, trains) * tall;
    return normalize(vec3<f32>(h - hx, e, h - hz));
}

// The surface height relative to the mean sea.
fn tide_surf(p: vec2<f32>, t: f32, tall: f32, trains: i32) -> f32 {
    return tall * (tide_sea(p, t, trains) - 0.5);
}

// Craters on a grid of cells over the disc: a lit rim on the side that faces the light, a shadowed floor opposite.
fn tide_craters(p: vec2<f32>, cells: f32, light: vec2<f32>) -> f32 {
    let g = p * cells;
    let i = floor(g);
    var relief = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let c = i + vec2<f32>(f32(x), f32(y));
            let r = rand23(vec2<i32>(c) + vec2<i32>(131, 17));
            if r.x < 0.42 {
                continue;
            }
            let dv = g - (c + vec2<f32>(0.2, 0.2) + 0.6 * r.yz);
            let dl = length(dv);
            let d = dl / (0.28 + 0.34 * r.x);
            if d > 1.6 {
                continue;
            }
            let facing = dot(dv / max(dl, 0.0001), light) * 0.5 + 0.5;
            let rim = exp(-(d - 0.92) * (d - 0.92) * 18.0);
            let floor_ = 1.0 - smoothstep(0.0, 1.0, d);
            relief += (rim * (0.25 + 0.75 * facing) - floor_ * 0.28 * (1.0 - facing)) * (0.45 + 0.55 * r.z);
        }
    }
    return relief;
}

// The face of the moon at the unit sphere normal `n`: grey maria, lighter highlands, craters with fine relief.
fn tide_moon_face(n: vec3<f32>) -> vec3<f32> {
    let light = normalize(vec2<f32>(-0.35, 0.25));
    let mare = smoothstep(0.52, 0.43, fbm3(n * 1.6 + vec3<f32>(2.7, 1.1, 0.4), 4));
    let land = fbm3(n * 3.5 + vec3<f32>(9.1, 3.3, 1.7), 3);
    let face = mix(0.34 + 0.34 * land, 0.085 + 0.12 * land, mare);
    let p = n.xy * 0.5 + vec2<f32>(0.5);
    let relief = tide_craters(p, 9.0, light) * 0.42 + tide_craters(p + vec2<f32>(0.37, 0.61), 19.0, light) * 0.30;
    let ty = n.xy - vec2<f32>(0.12, -0.58);
    let tr = length(ty);
    let spokes = pow(noise2(vec2<f32>(atan2(ty.y, ty.x) * 7.0, 3.0)), 3.0);
    let young = 0.55 * exp(-tr * tr * 500.0) + 0.45 * spokes * exp(-tr * 2.2) * smoothstep(0.04, 0.10, tr);
    let grain = 0.90 + 0.20 * fbm3(n * 17.0, 2);
    return vec3<f32>(max(face * (1.0 + relief * 1.7) * grain + young * 0.30, 0.0));
}

// The moon along `d` (forward is +z): colour and coverage. `at` and `size` are in tan space; `blur` softens the
// edge for mirrors.
fn tide_moon(d: vec3<f32>, at: vec2<f32>, size: f32, blur: f32) -> vec4<f32> {
    if d.z <= 0.02 {
        return vec4<f32>(0.0);
    }
    let q = (d.xy / d.z - at) / size;
    let r = length(q);
    let aa = 0.003 / size;
    let cover = smoothstep(1.0 + blur + aa, 1.0 - blur - aa, r);
    if cover <= 0.0 {
        return vec4<f32>(0.0);
    }
    let n = vec3<f32>(q.x, q.y, sqrt(max(1.0 - r * r, 0.0)));
    let pc = paint(0);
    let tint = mix(vec3<f32>(1.0), pc / max(max(pc.r, pc.g), max(pc.b, 0.001)), 0.10);
    let limb = 0.38 + 0.62 * pow(n.z, 0.5);
    return vec4<f32>(tide_moon_face(n) * limb * tint * 0.98, cover);
}

// Dusk: ink blue overhead, a warm afterglow at the horizon, the moon with its halo, stars, and clouds that cross it.
// `blur` 0..1 how rough the mirror is; `sharp` adds stars.
fn tide_sky(d: vec3<f32>, at: vec2<f32>, size: f32, blur: f32, power: f32, sharp: bool) -> vec3<f32> {
    let l = b_layer[0];
    let z = max(d.z, 0.05);
    let tn = d.xy / z;
    let r = length((tn - at) / size);
    let up = d.y;
    let halo = max(r - 1.0, 0.0);
    let pc = paint(1);
    let warm = mix(vec3<f32>(1.0, 0.50, 0.22), pc / max(max(pc.r, pc.g), max(pc.b, 0.001)), 0.30);
    let rose = mix(vec3<f32>(0.55, 0.22, 0.24), warm, 0.35);
    let h = max(up, 0.0);
    // blue hour: navy overhead, a clear blue belt, a dusty rose and then the last warm light on the sea's edge
    var c = mix(vec3<f32>(0.030, 0.060, 0.135), vec3<f32>(0.0045, 0.011, 0.038), smoothstep(0.04, 0.62, h));
    c = mix(c, rose * 0.135, exp(-h * 9.0) * 0.85);
    c += warm * 0.23 * power * exp(-h * 20.0) * (0.55 + 0.45 * exp(-abs(tn.x + 0.25) * 1.2));
    c += vec3<f32>(1.0, 0.92, 0.80) * power * (0.055 * exp(-halo * 6.0) + 0.022 * exp(-halo * 1.4)) * (1.0 - 0.5 * blur);
    if sharp && up > 0.06 {
        let g = tn * 85.0;
        let id = floor(g);
        let k = rand23(vec2<i32>(id));
        let s = length(fract(g) - 0.5 - 0.3 * (k.yz - 0.5));
        c += vec3<f32>(0.80, 0.88, 1.0) * step(0.982, k.x) * smoothstep(0.12, 0.0, s) * 0.55 * sat(up * 5.0) * (0.6 + 0.4 * noise1(l.time * 0.6 + k.y * 50.0));
    }
    let m = tide_moon(d, at, size, blur);
    c = mix(c, m.rgb * power, m.a);
    // Clouds: long flat bands drifting across, dark against the dusk, silver at the rim where the moon is behind them.
    let cp = vec2<f32>(tn.x * 1.25 + l.time * 0.014, tn.y * 7.0 + 3.0);
    let dens = fbm(cp, 5) + 0.18 * (fbm(cp * vec2<f32>(0.45, 0.35) + 7.0, 3) - 0.5);
    let body = smoothstep(0.52, 0.76, dens) * smoothstep(0.015, 0.12, up) * (1.0 - smoothstep(0.45, 0.8, up));
    let thin = smoothstep(0.46, 0.56, dens) * (1.0 - smoothstep(0.56, 0.70, dens)) * smoothstep(0.015, 0.12, up);
    let moonlit = exp(-halo * 1.3);
    let dark = mix(vec3<f32>(0.012, 0.018, 0.042), vec3<f32>(0.10, 0.042, 0.040), exp(-h * 11.0));
    let cloud = dark + vec3<f32>(0.20, 0.24, 0.33) * moonlit * 0.45;
    c = mix(c, cloud, body * mix(0.82, 0.45, exp(-halo * 2.0)));
    return c + vec3<f32>(0.82, 0.86, 0.95) * thin * (0.02 + 0.22 * moonlit * moonlit) * power * (1.0 - 0.6 * blur);
}

// Paper lanterns on planes at seven distances, seen from `o` along `d` (camera-relative). The near ones are big and
// out of focus, the far ones tiny. `sea` is the height of the water. `blur` 0..1 how rough the mirror is.
fn tide_lanterns(o: vec3<f32>, d: vec3<f32>, blur: f32, sea: f32, hide: f32, beyond: f32, clear: f32) -> vec3<f32> {
    let l = b_layer[0];
    let m = textureLoad(t_flow, vec2<i32>(0), 0);
    var sum = vec3<f32>(0.0);
    if m.x < 0.02 || d.z < 0.08 {
        return sum;
    }
    for (var i = 0; i < 7; i++) {
        let fi = f32(i);
        let depth = 2.6 * pow(1.5, fi);
        if depth < o.z + 0.3 {
            continue;
        }
        let at = o + d * ((depth - o.z) / d.z);
        let up = at.y - sea;
        if up < -0.2 || up > m.x + 1.0 {
            continue;
        }
        let cell = vec2<f32>(1.75, 1.95) * (1.0 + 0.12 * fi);
        let g = vec2<f32>(at.x + fi * 0.77, up - l.time * 0.34 * (1.0 - 0.05 * fi)) / cell;
        let id = floor(g);
        let r = rand23(vec2<i32>(id) + vec2<i32>(i * 71, i * 29));
        if r.x > mix(0.10, 0.52, fi / 6.0) {
            continue;
        }
        let sway = vec2<f32>(0.10 * sin(l.time * 0.7 + r.y * 40.0), 0.05 * sin(l.time * 0.9 + r.z * 40.0));
        let mid = 0.5 + (r.yz - 0.5) * 0.44;
        let q = (g - id - mid) * cell - sway;
        let centre = up - q.y;
        let here = smoothstep(m.x + 0.2, m.x - 0.9, centre) * smoothstep(m.y - 0.2, m.y + 0.9, centre) * smoothstep(0.0, 0.9, centre);
        if here <= 0.0 {
            continue;
        }
        let size = mix(0.15, 0.21, r.z) * mix(2.2, 1.0, fi / 6.0);
        let tilt = 0.10 * sin(l.time * 0.8 + r.z * 50.0);
        let kk = vec2<f32>(q.x + q.y * tilt, q.y - q.x * tilt) / size;
        // A paper bag, narrower at its open foot, with the flame low inside it.
        let wide = 0.86 + 0.20 * kk.y - 0.10 * kk.y * kk.y;
        let e = max(abs(kk.x) - wide, abs(kk.y) - 1.25);
        let bl = blur + max(0.0, 0.55 - 0.2 * fi);
        let edge = min(0.05 + bl * 1.1 + 2.0 * depth * pixel() / size, 0.8);
        let body = smoothstep(edge, -edge * 0.6, e) * smoothstep(0.28, 0.21, length(q / cell));
        let flame = exp(-dot(kk - vec2<f32>(0.0, -0.75), kk - vec2<f32>(0.0, -0.75)) * 0.95);
        let ribs = 1.0 - 0.16 * smoothstep(0.75, 1.0, abs(cos(kk.x * 4.2)));
        let warm = mix(vec3<f32>(1.0, 0.44, 0.13), vec3<f32>(1.0, 0.66, 0.34), r.y);
        let flicker = 0.88 + 0.12 * noise1(l.time * 3.0 + r.y * 90.0);
        let shade = 0.55 + 0.45 * smoothstep(1.3, -0.5, kk.y) - 0.18 * sat(abs(kk.x) / wide - 0.5);
        let near = mix(0.55, 1.0, sat((fi - 0.5) / 2.5));
        let paper = (warm * (0.22 + 1.9 * flame) * ribs * shade + vec3<f32>(1.0, 0.82, 0.55) * pow(flame, 6.0) * 1.3) * near;
        let glow = warm * 0.060 * exp(-length(kk) * 0.9) * smoothstep(0.27, 0.02, length(q / cell));
        sum += (paper * body / (1.0 + bl * 1.9) + glow) * here * flicker * exp(-depth * 0.018) * (1.0 - hide * step(beyond, depth)) * mix(clear, 1.0, step(beyond, depth));
    }
    return sum;
}

fn tide_capsule(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let k = sat(dot(p - a, b - a) / dot(b - a, b - a));
    return length(p - a - (b - a) * k) - r;
}

// The hull from the side, `p.x` along the keel (bow positive), `p.y` up from the water: distance to its outline.
fn tide_boat_profile(p: vec2<f32>) -> f32 {
    let k = p.x / 1.32;
    let rim = 0.20 + 0.26 * k * k + 0.10 * k * k * k * k;
    let keel = -0.34 + 0.52 * k * k * k * k;
    let d = max(max(p.y - rim, keel - p.y) * 0.9, abs(p.x) - 1.36);
    return d;
}

// The cloth: how far it bulges toward the camera at (u across, v up from the deck) on the sail.
fn tide_billow(u: f32, v: f32, t: f32) -> f32 {
    let x = clamp(u / TIDE_SAIL_W + 0.5, 0.0, 1.0);
    let y = clamp((v - TIDE_SAIL_FOOT) / TIDE_SAIL_W, 0.0, 1.0);
    let swell = 0.90 + 0.14 * sin(t * 0.55 + 1.3);
    let bulge = 0.55 * sin(PI * (0.08 + 0.84 * x)) * pow(sin(PI * (0.06 + 0.86 * y)), 0.7) * swell;
    let fold = 0.075 * sin(x * 13.0 + t * 0.6 + 2.2 * sin(y * 2.6 + t * 0.33)) * (0.3 + 0.7 * y)
        + 0.035 * sin((x - y * 0.8) * 17.0 - t * 0.45) * (1.0 - y) * x;
    return bulge + fold;
}

// The boat seen from `o` along `d` (both camera-relative). `c` is its keel's midpoint on the water, `yaw` the keel's
// heading, `lean` its roll, `edge` the edge softness in world units, `mdir` the direction of the moon. Returns the
// colour and coverage. With `sail` false only the dark hull shows (seen from below, through the water).
fn tide_boat_at(o: vec3<f32>, d: vec3<f32>, c: vec3<f32>, yaw: f32, lean: f32, edge: f32, sail: bool, mdir: vec3<f32>, power: f32, t: f32) -> vec4<f32> {
    let k = vec3<f32>(cos(yaw), 0.0, sin(yaw));
    let up = normalize(vec3<f32>(lean * -sin(yaw), 1.0, lean * cos(yaw)));
    let across = normalize(cross(up, k));
    let warm = vec3<f32>(1.0, 0.52, 0.18);
    let lamp_at = c + up * (TIDE_DECK + 0.36) + k * 0.62;
    var hull_rgb = vec3<f32>(0.0);
    var hull_cov = 0.0;
    var hull_t = 1.0e9;
    let dn = dot(d, across);
    if abs(dn) > 0.005 {
        let th = dot(c - o, across) / dn;
        if th > 0.0 {
            let x = o + d * th - c;
            let cov = smoothstep(edge, -edge, tide_boat_profile(vec2<f32>(dot(x, k), dot(x, up))));
            if cov > 0.0 {
                let near = length(x - (lamp_at - c));
                let hp = vec2<f32>(dot(x, k), dot(x, up));
                let hx = hp.x / 1.32;
                let rim = 0.20 + 0.26 * hx * hx + 0.10 * hx * hx * hx * hx;
                let plank = 1.0 - 0.45 * smoothstep(0.16, 0.02, abs(fract((rim - hp.y) * 7.5) - 0.5));
                hull_rgb = (vec3<f32>(0.010, 0.008, 0.008) * power + warm * 0.035 / (0.3 + near * near * 4.0)) * plank;
                if abs(hp.x) < 1.34 {
                    hull_rgb += vec3<f32>(0.20, 0.23, 0.30) * power * smoothstep(0.045, 0.0, abs(rim - hp.y - 0.025)) * (0.35 + 0.65 * sat(hx * 0.8 + 0.5));
                }
                hull_cov = cov;
                hull_t = th;
            }
        }
    }
    var sail_rgb = vec3<f32>(0.0);
    var sail_cov = 0.0;
    var sail_t = 1.0e9;
    // the sail is braced round to face the lens, whatever way the hull points
    let sk = normalize(vec3<f32>(0.20 + 0.05 * sin(t * 0.23), 0.0, 1.0));
    let sa = normalize(cross(up, sk));
    let dk = dot(d, sk);
    if sail && abs(dk) > 0.005 {
        let M = c + up * TIDE_DECK;
        let base = dot(M - o, sk);
        let ts0 = base / dk;
        if ts0 > 0.0 {
            // two steps to find where the billowing cloth really is
            let p0 = o + d * ts0 - M;
            let h0 = tide_billow(dot(p0, sa), dot(p0, up), t);
            let p05 = o + d * ((base + h0) / dk) - M;
            let h1 = tide_billow(dot(p05, sa), dot(p05, up), t);
            let ts1 = (base + h1) / dk;
            let p1 = o + d * ts1 - M;
            let u = dot(p1, sa);
            let v = dot(p1, up);
            let ee = 0.04;
            let hu = (tide_billow(u + ee, v, t) - tide_billow(u - ee, v, t)) / (2.0 * ee);
            let hv = (tide_billow(u, v + ee, t) - tide_billow(u, v - ee, t)) / (2.0 * ee);
            var nrm = normalize(sk - sa * hu - up * hv);
            if dot(nrm, d) > 0.0 {
                nrm = -nrm;
            }
            // the cut of the sail: the leeches bow out, the foot arches up between its corners
            let top = TIDE_SAIL_FOOT + TIDE_SAIL_W;
            let yy = sat((v - TIDE_SAIL_FOOT) / TIDE_SAIL_W);
            let halfw = TIDE_SAIL_W * 0.5 * (1.0 + 0.055 * sin(PI * yy));
            let xx = sat(u / halfw * 0.5 + 0.5);
            let foot = TIDE_SAIL_FOOT + 0.17 * sin(PI * xx);
            let ex = max(abs(u) - halfw, max(foot - v, v - top));
            let scov = smoothstep(edge, -edge, ex);
            // the cover, printed on the canvas with a plain margin round it
            let sx = (u / halfw * 0.5) * 1.075 + 0.5;
            let sy = ((top - v) / (top - foot) - 0.5) * 1.075 + 0.5;
            let weave = 0.90 + 0.20 * noise2(vec2<f32>(u * 9.0, v * 34.0)) * noise2(vec2<f32>(u * 34.0, v * 9.0) + 5.0) * 2.0;
            var cloth = vec3<f32>(0.42, 0.34, 0.23);
            let pe = max(abs(sx - 0.5), abs(sy - 0.5)) - 0.5;
            if pe < 0.0 {
                let pic = tide_square(vec2<f32>(sx, sy));
                cloth = mix(cloth, mix(pic, vec3<f32>(luma(pic)), 0.08) * vec3<f32>(1.0, 0.95, 0.85), smoothstep(0.0, -0.006, pe));
            }
            cloth = cloth * weave + 0.006;
            // lit by the lantern on deck from in front, and by the moon through the canvas from behind
            let to_l = lamp_at + sk * -0.9 - (o + d * ts1);
            let dl2 = dot(to_l, to_l);
            let lantern = warm * (2.6 / (1.2 + 1.1 * dl2));
            let graze = sat(dot(nrm, normalize(to_l)));
            let moon_side = normalize(vec3<f32>(0.55, 0.45, -0.70));
            let shape = sat(dot(nrm, moon_side) * 0.5 + 0.5);
            let fill = vec3<f32>(0.55, 0.64, 0.85) * 0.34 * power * (0.25 + 1.3 * shape * shape);
            let through = vec3<f32>(0.95, 0.93, 0.88) * 0.22 * power * exp(-dot(vec2<f32>(u - 0.8, v - top + 0.7), vec2<f32>(u - 0.8, v - top + 0.7)) * 0.45);
            var sc = cloth * (fill + lantern * (0.25 + 0.75 * graze) * 0.85 + through);
            // the folds and the belly of the canvas, read by the raking light
            sc *= 0.62 + 0.70 * sat(0.55 - hu * 0.85 + hv * 0.35);
            // panels sewn side by side
            let pu = (u + TIDE_SAIL_W * 0.5) / 0.75;
            let seam = abs(fract(pu) - 0.5);
            sc *= 1.0 - 0.22 * smoothstep(0.47, 0.497, seam) + 0.10 * smoothstep(0.44, 0.47, seam) * (1.0 - smoothstep(0.47, 0.497, seam));
            // the rope sewn round the edge, catching the light
            let bolt = smoothstep(0.045, 0.02, abs(ex + 0.035));
            sc = mix(sc, vec3<f32>(0.30, 0.20, 0.10) * (fill + lantern * 0.6), bolt * 0.75);
            // mast, yard and the stays, dark against the sky with a warm side
            let wood = vec3<f32>(0.010, 0.007, 0.006) + vec3<f32>(0.11, 0.06, 0.025) * lantern * 0.35;
            let yard = smoothstep(edge, -edge, tide_capsule(vec2<f32>(u, v), vec2<f32>(-1.78, top + 0.05), vec2<f32>(1.78, top + 0.05), 0.055));
            let mast = smoothstep(edge, -edge, tide_capsule(vec2<f32>(u, v), vec2<f32>(0.0, -0.1), vec2<f32>(0.0, top + 0.55), 0.048));
            let au = vec2<f32>(abs(u), v);
            var line = tide_capsule(au, vec2<f32>(0.0, top + 0.5), vec2<f32>(1.72, top + 0.06), 0.012);
            line = min(line, tide_capsule(au, vec2<f32>(halfw - 0.02, TIDE_SAIL_FOOT + 0.04), vec2<f32>(1.05, 0.05), 0.012));
            line = min(line, tide_capsule(vec2<f32>(u, v), vec2<f32>(0.0, top + 0.5), vec2<f32>(-2.05, 0.10), 0.011));
            let rig = smoothstep(edge, -edge * 0.3, line) * 0.85;
            // the mast stands behind the cloth, the yard in front of it
            let spar = max(yard, max(mast, rig) * (1.0 - scov));
            sail_cov = max(scov, spar);
            sail_rgb = mix(sc, wood, spar);
            if sail_cov > 0.0 {
                sail_t = ts1;
            }
        }
    }
    // the lantern on deck: a small warm flame and its glow
    if sail {
        let lv = lamp_at - o;
        let along = dot(lv, d);
        if along > 0.0 {
            let off = length(lv - d * along);
            let flame = smoothstep(0.085 + edge, 0.05 - edge, off);
            let glow = exp(-off * 7.0) * 0.30 + exp(-off * 2.2) * 0.05;
            let lit_rgb = vec3<f32>(1.0, 0.62, 0.24) * (flame * 3.6 + glow);
            if sail_cov > 0.0 && sail_t < along {
            } else {
                hull_rgb += lit_rgb / max(max(hull_cov, flame), 0.35);
                hull_cov = max(hull_cov, max(flame, sat(glow * 3.0) * 0.35));
                hull_t = min(hull_t, along);
            }
        }
    }
    // the nearer one is in front
    if hull_cov > 0.0 && sail_cov > 0.0 {
        if sail_t < hull_t {
            return vec4<f32>(mix(hull_rgb, sail_rgb, sail_cov), max(hull_cov, sail_cov));
        }
        return vec4<f32>(mix(sail_rgb, hull_rgb, hull_cov), max(hull_cov, sail_cov));
    }
    if sail_cov > 0.0 {
        return vec4<f32>(sail_rgb, sail_cov);
    }
    return vec4<f32>(hull_rgb, hull_cov);
}

// Caustics: the light the waves focus on what lies under them. `p0` in units of the print, `t` in seconds.
fn tide_caustic(p0: vec2<f32>, t: f32) -> f32 {
    let p = (p0 * TAU) % TAU - vec2<f32>(250.0);
    var i = p;
    var c = 1.0;
    for (var n = 0; n < 4; n++) {
        let tt = t * (1.0 - 3.5 / f32(n + 1));
        i = p + vec2<f32>(cos(tt - i.x) + sin(tt + i.y), sin(tt - i.y) + cos(tt + i.x));
        c += 1.0 / length(vec2<f32>(p.x / (sin(i.x + tt) / 0.005), p.y / (cos(i.y + tt) / 0.005)));
    }
    c /= 4.0;
    c = 1.17 - pow(c, 1.4);
    return min(pow(abs(c), 6.0), 3.0);
}

// A printed photograph with a white Polaroid border: `c` its centre, `nrm` which way it faces, `size` the half width
// of the picture. Returns the lit print and its coverage; `lit` how much the caustics light it.
fn tide_print(o: vec3<f32>, d: vec3<f32>, c: vec3<f32>, nrm: vec3<f32>, size: f32, edge: f32, t: f32, lit: f32, spin: f32) -> vec4<f32> {
    let dn = dot(d, nrm);
    if abs(dn) < 0.001 {
        return vec4<f32>(0.0);
    }
    let tp = dot(c - o, nrm) / dn;
    if tp <= 0.0 {
        return vec4<f32>(0.0);
    }
    let x = o + d * tp - c;
    let ex = normalize(cross(nrm, vec3<f32>(0.0, 1.0, 0.0)));
    let ey = cross(ex, nrm);
    let uv_ = turn(vec2<f32>(dot(x, ex), dot(x, ey)), spin);
    let ux = uv_.x;
    let uy = uv_.y;
    let side = 0.08;
    let bottom = 0.26;
    let cy = (side - bottom) * 0.5;
    let hy = (2.0 * size + side + bottom) * 0.5;
    let e = max(abs(ux) - (size + side), abs(uy - cy) - hy);
    let cov = smoothstep(edge, -edge, e);
    if cov <= 0.0 {
        return vec4<f32>(0.0);
    }
    var col = vec3<f32>(0.80, 0.77, 0.68);
    if max(abs(ux), abs(uy)) < size {
        col = tide_square(vec2<f32>(ux / (2.0 * size) + 0.5, 0.5 - uy / (2.0 * size)));
        col = mix(col, vec3<f32>(luma(col)), 0.20) * vec3<f32>(1.0, 0.92, 0.80);
    }
    let cau = tide_caustic(vec2<f32>(ux, uy) * 1.3 + vec2<f32>(0.0, t * 0.05), t * 0.6);
    col *= 0.45 + 0.75 * lit * cau;
    return vec4<f32>(col, cov);
}

// The memory: the flock of lanterns rises as long as the chorus lasts, then its end lets go of the water too.
@fragment
fn fs_tide_mind(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let dt = min(l.extra.w, 0.1);
    if v.position.x > 1.0 {
        // The dive: (how deep 0..1, going down 1 or up 0, seconds since it arrived, dives so far). A rare, slow event:
        // down in a verse, a long stay under water, and up again with the chorus. Never more than once a minute.
        var s = textureLoad(t_flow, vec2<i32>(1, 0), 0);
        let slow = dt / select(mix(8.0, 5.0, l.pace.x), mix(12.0, 7.0, l.pace.x), s.y > 0.5);
        s.x = sat(s.x + select(-slow, slow, s.y > 0.5));
        if s.x <= 0.0 || s.x >= 1.0 {
            s.z += dt;
        }
        if s.y < 0.5 && s.z > select(50.0, 9.0, s.w < 0.5) && l.cut.w < 0.1 {
            s = vec4<f32>(s.x, 1.0, 0.0, s.w + 1.0);
        } else if s.y > 0.5 && (s.z > 26.0 || (s.z > 9.0 && l.cut.w > 0.3)) {
            s = vec4<f32>(s.x, 0.0, 0.0, s.w);
        }
        return s;
    }
    var m = textureLoad(t_flow, vec2<i32>(0), 0);
    let rise = dt * mix(0.95, 2.2, l.pace.x);
    if l.cut.w > 0.5 {
        m.x = min(m.x + rise, 26.0);
        m.y = max(m.y - rise * 2.0, 0.0);
    } else if m.x > 0.0 {
        m.y += rise * 1.4;
        m.x += rise * 0.5;
        if m.y > min(m.x, 14.0) {
            m = vec4<f32>(0.0, 0.0, m.zw);
        }
    }
    let open = smoothstep(0.25, 1.0, l.focus) * (1.0 - l.extra.y);
    m.z += (open - m.z) * (1.0 - exp(-dt * mix(0.8, 2.6, l.pace.x)));
    return m;
}

// Where the camera stands, what it looks at, how far the boat is. Screen positions are centred units (frame 1 high).
struct TidePlace {
    moon: vec2<f32>,
    moon_r: f32,
    boat: f32,
    dist: f32,
    up: f32,
    tilt: f32,
    lens: f32,
    under: f32,
    pitch: f32,
}

fn tide_place(n: i32) -> TidePlace {
    if n == 1 { return TidePlace(vec2<f32>(-0.24, 0.34), 0.13, 0.24, 9.0, 0.0, 0.06, 0.92, 1.0, 0.50); }      // under the waves
    if n == 2 { return TidePlace(vec2<f32>(0.68, 0.36), 0.09, 0.22, 12.5, 6.0, -0.04, 0.95, 0.0, 0.0); }     // high up, the boat alone on the water
    if n == 3 { return TidePlace(vec2<f32>(0.76, 0.14), 0.14, 0.40, 7.4, 0.25, 0.33, 1.02, 0.0, 0.0); }      // low in the water, the sail towering
    if n == 4 { return TidePlace(vec2<f32>(0.60, 0.32), 0.16, 0.30, 8.6, 1.0, 0.24, 0.95, 0.0, 0.0); }       // the hero: the moon behind the sail
    return TidePlace(vec2<f32>(0.46, 0.27), 0.11, 0.30, 17.0, 1.5, 0.31, 0.85, 0.0, 0.0);                    // wide, far off
}

// The places above the water, in order: wide, low beside the boat, high up.
fn tide_stop(i: i32) -> TidePlace {
    return tide_place(select(select(2, 3, i == 1), 0, i == 0));
}

fn tide_mix(a: TidePlace, b: TidePlace, k: f32) -> TidePlace {
    return TidePlace(mix(a.moon, b.moon, k), mix(a.moon_r, b.moon_r, k), mix(a.boat, b.boat, k), mix(a.dist, b.dist, k), mix(a.up, b.up, k), mix(a.tilt, b.tilt, k), mix(a.lens, b.lens, k), mix(a.under, b.under, k), mix(a.pitch, b.pitch, k));
}

@fragment
fn fs_tide(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let hook = l.cut.w;
    let heat = l.pace.x;
    let rage = smoothstep(0.55, 0.9, heat);
    let mind = textureLoad(t_flow, vec2<i32>(0), 0);
    let open = mind.z;
    let p = centred(v.uv);
    let t = l.time * mix(0.42, 0.62, heat) + l.travel * 0.08 * heat;
    let power = (1.02 + 0.10 * l.energy * heat + 0.12 * rage * l.beat) * mix(1.0, 1.12, open);
    let tall = mix(0.55, 1.0, heat) + 0.10 * hook * heat;

    // One long move between three places above the water, on the clock: a few seconds of rest, then a slow glide.
    // The break goes to the hero place; the dive takes the camera under the waves and stays there.
    let leg = l.time / 17.0;
    let k = smoothstep(0.2, 1.0, fract(leg));
    let base = tide_mix(tide_stop(i32(floor(leg)) % 3), tide_stop((i32(floor(leg)) + 1) % 3), k);
    let dive = smoothstep(0.0, 1.0, textureLoad(t_flow, vec2<i32>(1, 0), 0).x);
    let P = tide_mix(tide_mix(base, tide_place(4), open), tide_place(1), dive);
    let lens = P.lens;
    let under = P.under;
    // The waterline climbs the lens as the camera sinks.
    let lap = 0.030 * sin(p.x * 4.1 + l.time * 1.5) + 0.018 * sin(p.x * 9.7 - l.time * 2.3) + 0.050 * (noise1(p.x * 1.8 + l.time * 0.8) - 0.5);
    let line = mix(-0.66, 0.66, sat((under - 0.08) / 0.86)) + lap;
    let lip = p.y - line;
    let film_ = exp(-lip * lip * 9000.0) * step(0.02, under) * step(under, 0.98);
    // Each half of the split picture is seen from its own side of the surface: the upper one never dips into the
    // waves, the lower one never rises out of them.
    let sunk = lip < 0.0 && under > 0.02;
    let want_y = mix(P.up, TIDE_UNDER, under);
    let low = 0.5 * tall + 0.10;
    let cam_y = select(low + 0.12 * log(1.0 + exp((want_y - low) / 0.12)), min(want_y, -0.5 * tall - 0.15), sunk);
    let eye = vec3<f32>(0.04 * sin(l.time * 0.11), cam_y, l.time * mix(0.20, 0.30, heat));
    let roll = 0.012 * sin(l.time * 0.31);
    let q = turn(p, roll);
    let words = l.extra.y * (1.0 - smoothstep(-0.03, 0.20, max(max(l.text_box.x - v.uv.x, v.uv.x - l.text_box.z), max(l.text_box.y - v.uv.y, v.uv.y - l.text_box.w))));
    // The moon in the sky, as a direction (tan space), and its size.
    let at = vec2<f32>(P.moon.x / lens, P.moon.y / lens + P.tilt);
    let size = P.moon_r / lens;
    let mdir = normalize(vec3<f32>(at, 1.0));
    let sea_rel = -eye.y;   // the mean sea, measured from the camera

    if sunk {
        // Under the surface: the camera looks up through the water at the moon and at the boat's hull.
        let pitch = P.pitch;
        let look = normalize(vec3<f32>(q.x, sin(pitch) + q.y * cos(pitch), cos(pitch) - q.y * sin(pitch)));
        let ds = sea_rel / max(look.y, 0.02);
        let xs = eye + look * ds;
        let nn = tide_normal(xs.xz, t, tall, 0.02 + ds * 0.004, 13);
        let slope = nn.xz / nn.y;
        let through = refract(look, -nn, 1.33);
        let tone0 = vivid(tide_tone(), 1.2);
        let has_through = dot(through, through) > 0.01 && through.z > 0.05;
        let yaw = 0.22 + 0.06 * sin(l.time * 0.09);
        let boat_rel = vec3<f32>(-0.2 * P.dist, tide_surf(vec2<f32>(-0.2 * P.dist, P.dist) + eye.xz, t, tall, 7) + 0.02 - eye.y, P.dist);
        let lean = 0.0;

        let deep = mix(vec3<f32>(0.10, 0.36, 0.55), tone0 / max(max(tone0.r, tone0.g), max(tone0.b, 0.001)), 0.18);
        var col = deep * (0.010 + 0.042 * pow(sat(look.y), 1.6));
        // The window in the surface: the sky, with the moon, bent and shimmering.
        if has_through {
            let through_n = normalize(through);
            let sky = tide_sky(through_n, vec2<f32>(0.0, 4.0), size, 0.0, power * 0.75, false);
            col = mix(col, sky * vec3<f32>(0.45, 0.85, 1.05), 0.80 * smoothstep(0.0, 0.14, look.y) * smoothstep(0.10, 0.55, through_n.y));
        }
        // The surface overhead: the moon is a shivering patch of light in it, the boat a dark hull.
        let sink = (1.0 - smoothstep(0.55, 1.0, under)) * 0.35;
        let shiver = vec2<f32>(noise2(q * vec2<f32>(7.0, 16.0) + l.time * 0.9) - 0.5, noise2(q * vec2<f32>(9.0, 21.0) - l.time * 0.8 + 4.0) - 0.5);
        let mq = (q + shiver * vec2<f32>(0.11, 0.07) - vec2<f32>(0.18, 0.39 + sink)) * vec2<f32>(1.0, 2.3);
        let patch_ = exp(-dot(mq, mq) * 55.0) * (0.45 + 1.1 * sat(fbm(turn(q, 0.12) * vec2<f32>(13.0, 46.0) + shiver * 2.5 + vec2<f32>(l.time * 0.7, l.time * 1.3), 3) * 3.2 - 1.3)) + 0.22 * exp(-dot(mq, mq) * 7.0);
        col += vec3<f32>(0.75, 0.90, 0.95) * patch_ * 0.9 * power;
        let hq = turn(q + shiver * vec2<f32>(0.022, 0.012) - vec2<f32>(0.50, 0.33 + sink), 0.05 * sin(l.time * 0.4));
        let hk = hq.x / 0.27;
        let belly = -0.085 * (1.0 - hk * hk * hk * hk);
        let hull = smoothstep(0.006, -0.006, max(belly - hq.y, max(hq.y - 0.004 - 0.040 * hk * hk * hk * hk, abs(hq.x) - 0.27)));
        let ripple = exp(-abs(hq.y - 0.02) * 30.0) * smoothstep(1.7, 0.8, abs(hk)) * (0.5 + 0.5 * sin(q.y * 260.0 + 6.0 * noise2(q * 9.0 + l.time * 0.4) - l.time * 3.0)) * noise2(vec2<f32>(q.x * 11.0, l.time));
        col += vec3<f32>(0.20, 0.40, 0.50) * ripple * 0.7;
        let keel_glow = exp(-abs(belly - hq.y) * 70.0) * smoothstep(1.1, 0.6, abs(hk));
        col = mix(col, vec3<f32>(0.0012, 0.003, 0.006), hull * 0.96) + vec3<f32>(0.14, 0.30, 0.40) * keel_glow * (1.0 - hull);
        // Shafts of moonlight, cut by the waves.
        let source = q - vec2<f32>(0.25, 0.62);
        let a = atan2(source.x, -source.y);
        let rays = pow(noise2(vec2<f32>(a * 7.0, l.time * 0.22)) * 0.6 + noise2(vec2<f32>(a * 17.0 + 5.0, l.time * 0.4)) * 0.4, 2.6);
        col += mix(deep, vec3<f32>(0.6, 0.8, 0.9), 0.4) * rays * exp(-length(source) * 1.2) * 0.34 * power;
        // The print: a Polaroid of the cover drifting down, turning a little, with the caustics sliding over it.
        let lit = 0.9 + 0.4 * sin(l.time * 0.05);
        // it comes up into view only as the camera goes right under, so it never doubles the sail at the waterline
        let come = 1.0 - smoothstep(0.50, 0.86, under);
        let card_c = vec3<f32>(1.22 + 0.12 * sin(l.time * 0.05), 0.92 + 0.16 * sin(l.time * 0.07) - 0.7 * come, 3.7);
        let card_n = normalize(vec3<f32>(0.22 * sin(l.time * 0.09), 0.10 * cos(l.time * 0.13), -1.0));
        let cp = tide_print(vec3<f32>(0.0), look, card_c, card_n, 0.6, 0.004, l.time, lit, 0.11 * sin(l.time * 0.21 + 0.6));
        let absorb = exp(-(sea_rel - card_c.y) * vec3<f32>(0.55, 0.20, 0.10));
        // Nothing that floats farther off, and no speck, is drawn over the print.
        let print_a = cp.a * smoothstep(0.52, 0.72, under);
        col = mix(col, cp.rgb * absorb, print_a);
        // A few smaller old prints far off in the dark.
        for (var i = 0; i < 3; i++) {
            let fi = f32(i);
            let c2 = vec3<f32>(select(select(1.5, -1.9, i == 1), -0.1, i == 0) + 0.2 * sin(l.time * 0.1 + fi), select(select(0.1, 0.2, i == 1), -0.25, i == 0) + 0.1 * sin(l.time * 0.13 + fi * 2.0), 6.0 + 2.5 * fi);
            let n2 = normalize(vec3<f32>(0.5 * sin(l.time * 0.17 + fi * 2.1), 0.4 * cos(l.time * 0.11 + fi), -1.0));
            let ph = tide_print(vec3<f32>(0.0), look, c2, n2, 0.24, 0.015, l.time + fi * 7.0, 0.7, fi * 2.3 + 0.5 + l.time * 0.05 * (fi - 1.0));
            col = mix(col, ph.rgb * exp(-c2.z * vec3<f32>(0.32, 0.20, 0.16)) * 0.55, ph.a * 0.75 * (1.0 - print_a) * smoothstep(0.35, 0.75, under));
        }
        // A thread of bubbles climbing beside the print.
        for (var i = 0; i < 9; i++) {
            let r = rand23(vec2<i32>(i, 57));
            let ph = fract(r.x + l.time * (0.035 + 0.03 * r.y));
            let bc = vec2<f32>(0.62 + 0.10 * r.z + 0.022 * sin(l.time * 1.3 + r.y * 30.0) - 0.9 * step(0.7, r.y), -0.55 + 1.0 * ph);
            let br = 0.004 + 0.011 * r.z * r.z;
            let bd = length(q - bc) / br;
            let ring = smoothstep(1.15, 0.9, bd) * (0.15 + 0.85 * smoothstep(0.35, 0.95, bd)) + 0.9 * smoothstep(0.35, 0.0, length((q - bc) / br - vec2<f32>(-0.35, 0.4)));
            col += vec3<f32>(0.35, 0.62, 0.75) * ring * 0.35 * power * (1.0 - print_a) * smoothstep(0.0, 0.1, ph) * smoothstep(1.0, 0.8, ph);
        }
        // Specks.
        col += vec3<f32>(0.10, 0.22, 0.30) * (motes(p, l.time * 0.5, 7.0, 0.10, 0.5) + 0.7 * motes(p + 3.0, l.time * 0.7, 15.0, 0.12, 0.45)) * 0.9 * exp(-length(source) * 0.8) * (1.0 - print_a);
        // The words float in the water and sway with it.
        let sway = vec2<f32>(noise2(p * 3.0 + l.time * 0.5) - 0.5, noise2(p * 3.0 - l.time * 0.45 + 9.0) - 0.5) * 0.010;
        col *= 1.0 - 0.50 * words;
        col += mix(deep, vec3<f32>(0.6), 0.3) * film_ * 0.5;
        let w = words_at(v.uv + sway);
        col += halo_at(v.uv) * 0.10;
        col = mix(col, w.rgb * 2.5, w.a);
        return vec4<f32>(col, 0.0);
    }

    // Above the water. The camera comes down to the waves first.
    let dir = normalize(vec3<f32>(q.x, q.y + P.tilt * lens, lens));
    let pix = pixel() / lens;
    let bx = P.boat * P.dist / lens;
    let bw = eye.xz + vec2<f32>(bx, P.dist);
    let surf_b = tide_surf(bw, t, tall, 7);
    let boat_rel = vec3<f32>(bx, surf_b + 0.02 - eye.y, P.dist);
    let yaw = 0.22 + 0.06 * sin(l.time * 0.09);
    let lean = clamp(0.5 * (tide_surf(bw + vec2<f32>(0.8, 0.0), t, tall, 5) - tide_surf(bw - vec2<f32>(0.8, 0.0), t, tall, 5)), -0.12, 0.12) + 0.01 * sin(l.time * 0.7);

    var col = vec3<f32>(0.0);
    // March down to the waves.
    var hit = -1.0;
    if dir.y < -0.0005 {
        var s = max(eye.y - 0.5 * tall, 0.0) / (-dir.y);
        for (var i = 0; i < 34; i++) {
            let at3 = eye + dir * s;
            let gap = at3.y - tide_surf(at3.xz, t, tall, 9);
            if gap < 0.004 * s + 0.002 {
                hit = s;
                break;
            }
            s += max(gap * 0.95, 0.01 * s + 0.02);
            if s > 120.0 {
                break;
            }
        }
        if hit < 0.0 {
            hit = min(max(eye.y, 0.0) / (-dir.y), 400.0);
        }
    }
    if hit > 0.0 {
        let at3 = eye + dir * hit;
        let foot = max(hit * pix * 1.5, 0.004);
        let trains = 24 - i32(clamp(hit * 0.22, 0.0, 12.0));
        var nn = tide_normal(at3.xz, t, tall, foot, trains);
        let calm = (1.0 - sat(1.0 - 1.0 / (1.0 + hit * 0.030)) * 0.80) * mix(0.72, 1.0, heat);
        nn = normalize(vec3<f32>(nn.x * calm, nn.y, nn.z * calm));
        let facing = sat(dot(-dir, nn));
        let mirror = 0.02 + 0.98 * pow(1.0 - facing, 5.0);
        var r = reflect(dir, nn);
        r.y = abs(r.y) + 0.004;
        r = normalize(r);
        let rough = mix(0.04, 0.08, heat) + 0.25 * sat(hit / 40.0);
        var sky = tide_sky(r, at, size, rough, power, false);
        let from_ = dir * hit;
        sky += tide_lanterns(from_, r, 0.22 + rough, sea_rel + 0.3 * tall, 0.0, 0.0, 1.0) * 1.5;
        let twin = tide_boat_at(from_, r, boat_rel, yaw, lean, 0.10, true, mdir, power, t);
        sky = mix(sky, twin.rgb * 1.2, twin.a);
        let h = tide_sea(at3.xz, t, 9);
        // Light that enters the backs of the waves and comes out in the crests.
        let inner = vivid(tide_tone() + paint(1) * 0.25, 1.4) * pow(sat(h * 1.5 - 0.25), 3.0) * (0.10 + 0.05 * rage * l.bass) * power * exp(-hit * 0.05);
        col = sky * (mirror * 1.35 + 0.06) + inner + vec3<f32>(0.0004, 0.0008, 0.0016);
        // The moon's road: every wave that tips the right way throws it back, narrow far off and breaking up near.
        let side = atan2(r.x, r.z) - atan2(mdir.x, mdir.z);
        let wide = 0.050 + 0.10 * P.moon_r + 0.10 * exp(-hit * 0.09);
        let road = exp(-side * side / (wide * wide));
        let lift = r.y - mdir.y;
        let glint = exp(-lift * lift * 26.0) * (0.20 + 2.6 * pow(sat(noise2(at3.xz * vec2<f32>(3.1, 7.0) + vec2<f32>(0.0, t * 1.6)) * 1.5 - 0.35), 3.0) + 1.4 * pow(sat(h * 1.6 - 0.55), 2.0));
        col += vec3<f32>(1.0, 0.94, 0.82) * road * glint * (0.14 + 0.9 * mirror) * 0.95 * power;
        // Foam on the tallest crests.
        let froth = smoothstep(0.62 - 0.08 * hook * heat, 0.86, h + 0.12 * (noise2(at3.xz * 7.0) - 0.5)) * noise2(at3.xz * 23.0 + 3.0) * exp(-hit * 0.06);
        col += tide_tone() * froth * (0.06 + 0.30 * hook * heat);
        // The words, mirrored in the waves under them and broken up by them.
        let horizon = 0.5 + P.tilt * lens;
        let depth = max(v.uv.y - horizon, 0.0);
        let sw = vec2<f32>(nn.x * (0.05 + depth * 0.35), nn.z * (0.06 + depth * 0.55));
        let m = vec2<f32>(v.uv.x, horizon - depth * 1.06 - 0.005) + sw;
        let blur = 2.2 + depth * 6.0;
        let tall_blur = vec2<f32>(0.0, 0.010 + depth * 0.10);
        let wa = words_lod(m, blur);
        let wb = words_lod(m + tall_blur, blur);
        let wc = words_lod(m - tall_blur, blur);
        let w = (wa.rgb * wa.a * 0.44 + wb.rgb * wb.a * 0.28 + wc.rgb * wc.a * 0.28);
        let g = halo_at(m);
        col += w * mix(vec3<f32>(1.0), vivid(tide_tone(), 1.2) * 1.6, 0.4) * (0.012 + 0.50 * mirror) * exp(-depth * 3.4);
        col += g * 0.20 * (0.15 + mirror) + halo_at(vec2<f32>(v.uv.x + sw.x, horizon - depth * 0.5)) * 0.06 * mirror;
        // Haze over the far water.
        let haze = 1.0 - exp(-hit * 0.012);
        let level_sky = tide_sky(normalize(vec3<f32>(dir.x, 0.012, dir.z)), at, size, 0.3, power, false);
        col = mix(col, level_sky * 0.42, haze * 0.75);
    } else {
        col = tide_sky(dir, at, size, 0.0, power, true);
    }
    // The boat, and the lanterns where no wave stands before them.
    let b = tide_boat_at(vec3<f32>(0.0), dir, boat_rel, yaw, lean, 1.4 * P.dist * pix, true, mdir, power, t);
    col = mix(col, b.rgb, b.a);
    // a near lantern never drifts across the cover
    let sail_at = vec2<f32>(P.boat, (2.0 - cam_y) * lens / P.dist - P.tilt * lens);
    let clear = smoothstep(2.0, 3.6, length(q - sail_at) * P.dist / lens);
    if hit < 0.0 || hit > 2.2 {
        col += tide_lanterns(vec3<f32>(0.0), dir, 0.0, sea_rel + 0.3 * tall, b.a, P.dist, clear) * (1.0 - 0.45 * words);
    }
    // A bank of mist on the horizon, and the moon steps back behind the words.
    let line_at = 0.5 + P.tilt * lens - v.uv.y;
    col += tide_tone() * exp(-line_at * line_at * 900.0) * 0.10 * power * exp(-abs(q.x) * 1.1);
    col *= 1.0 - words * 0.46;
    col += halo_at(v.uv) * 0.05 + vivid(tide_tone(), 1.2) * film_ * 0.9;
    return vec4<f32>(col, 1.0);
}

fn tide_tone() -> vec3<f32> {
    return soft_at(vec2<f32>(0.5, 0.5)) * 0.7 + soft_at(vec2<f32>(0.25, 0.7)) * 0.3 + soft_at(vec2<f32>(0.75, 0.3)) * 0.3 + paint(0) * 0.12 + 0.012;
}
