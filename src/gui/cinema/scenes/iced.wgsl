// ICED: the lyrics as custom jewellery. The words' distance field gives a polished, bevelled bezel; inside it round
// brilliants push each other about until they are packed (pavé). One brilliant is ray traced for real (57 facets, up to
// seven bounces) into a small table that says where light seen through each point of a stone comes from; every stone looks
// that up, turned its own way, and asks the jeweller's lamps. The cover hangs from a Cuban link chain as a square pendant
// framed in baguettes, on a pendulum.

const iced_REACH: i32 = 14;       // how far the words' distance field looks, in texels
const iced_ROW: f32 = 0.8660254;
const iced_CX: i32 = 120;         // the stone table's middle
const iced_CY: i32 = 56;

struct iced_Look {
    metal: vec3<f32>,
    deep: vec3<f32>,      // the metal where it sees nothing
    stone: i32,
    chain: bool,
    glass: bool,
    lamp: vec2<f32>,      // how far the lights (or the piece) have turned
    pitch: f32,           // from stone to stone, the frame is 1 tall
    sweep: f32,
}

fn iced_tab(i: i32) -> vec4<f32> {
    return textureSampleLevel(t_flow, s_linear, vec2<f32>((f32(i) + 0.5) / 4.0, 0.5), 0.0);
}

fn iced_pitch(l: LayerParams) -> f32 {
    return select(0.0152, 0.0205, iced_tab(3).y > 0.5 && l.pace.x > 0.35);
}

fn iced_look(l: LayerParams) -> iced_Look {
    var o: iced_Look;
    let m = i32(l.knobs.x + 0.5);
    o.metal = vec3<f32>(0.93, 0.95, 1.0);
    if m == 1 {
        o.metal = vec3<f32>(1.0, 0.69, 0.27);
    } else if m == 2 {
        o.metal = vec3<f32>(1.0, 0.60, 0.46);
    } else if m == 3 {
        o.metal = vec3<f32>(0.20, 0.21, 0.24);
    }
    o.deep = o.metal * o.metal * 0.035;
    o.stone = i32(l.knobs.y + 0.5);
    o.chain = l.knobs.z < 0.5;
    o.glass = l.knobs.w > 0.5;
    let st = iced_tab(0);
    o.lamp = vec2<f32>(0.30 * sin(l.time * 0.31) + 0.16 * sin(l.time * 0.73 + 1.0), 0.22 * cos(l.time * 0.27) + 0.10 * sin(l.time * 0.61))
        + vec2<f32>(st.x * 0.5, st.z * 0.2);
    o.pitch = iced_pitch(l);
    // A glint runs over everything once every four beats.
    o.sweep = fract(l.pace.y / 4.0);
    return o;
}

// --- memory --- //

// Texel 0: the pendant on its chain (angle, its speed, twist, its speed). Texel 1: beats and cuts last seen.
// Texel 2: the big foreground chain (sway, speed). Pushed by drums and by the camera's moves, slowed by the air.
@fragment
fn fs_iced_swing(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let i = i32(v.position.x);
    let dt = min(l.extra.w, 0.05);
    let seen = iced_tab(1);
    let hit = seen.w > 0.5 && abs(l.hit.x - seen.x) > 0.5;
    let moved = seen.w > 0.5 && abs(l.cut.x - seen.y) > 0.5;
    if i == 1 {
        return vec4<f32>(l.hit.x, l.cut.x, 0.0, 1.0);
    }
    let way = select(-1.0, 1.0, i32(l.hit.x) % 2 == 0);
    if i == 0 {
        var s = iced_tab(0);
        if seen.w < 0.5 {
            s = vec4<f32>(0.16, 0.0, 0.25, 0.0);
        }
        if hit {
            s.y += way * (0.05 + 0.17 * l.energy);
            s.w += (lucky(l.hit.x, 2.0) - 0.5) * 1.1 * (0.3 + l.energy);
        }
        if moved {
            s.y += select(-0.55, 0.55, i32(l.cut.x) % 2 == 0);
            s.w += 0.9;
        }
        s.y += (-7.5 * sin(s.x) - 0.42 * s.y + 0.10 * sin(l.time * 0.8)) * dt;
        s.x = clamp(s.x + s.y * dt, -0.4, 0.4);
        s.w += (-4.6 * s.z - 0.55 * s.w + 0.35 * sin(l.time * 0.53)) * dt;
        s.z = clamp(s.z + s.w * dt, -0.75, 0.75);
        return s;
    }
    if i == 2 {
        var s = iced_tab(2);
        if hit {
            s.y += way * 0.09 * (0.3 + l.energy);
        }
        s.y += (-3.2 * s.x - 0.5 * s.y) * dt;
        s.x += s.y * dt;
        return s;
    }
    // Texel 3: is the hook on? Its eased switch tells by the way it moves, so the set changes on the cut itself.
    let last = iced_tab(3);
    var on = select(0.0, 1.0, l.cut.w > 0.5);
    if last.w > 0.5 {
        on = select(select(last.y, 0.0, l.cut.w < last.x - 0.0005), 1.0, l.cut.w > last.x + 0.0005);
    }
    return vec4<f32>(l.cut.w, on, 0.0, 1.0);
}

fn iced_cov(t: vec2<i32>) -> f32 {
    let res = b_layer[0].res;
    let uv = (vec2<f32>(t) + 0.5) / res;
    if uv.x < 0.0 || uv.y < 0.0 || uv.x > 1.0 || uv.y > 1.0 {
        return 0.0;
    }
    return textureSampleLevel(t_words, s_linear, uv, 0.8).a;
}

// Distance along the row to where the letter begins or ends, in texels with fractions.
@fragment
fn fs_iced_h(v: Full) -> @location(0) vec4<f32> {
    let t = vec2<i32>(v.position.xy);
    let me = iced_cov(t);
    let inside = me > 0.5;
    var d = f32(iced_REACH);
    var a = me;
    var b = me;
    for (var k = 1; k <= iced_REACH; k++) {
        let na = iced_cov(t + vec2<i32>(k, 0));
        let nb = iced_cov(t - vec2<i32>(k, 0));
        if (na > 0.5) != inside {
            d = min(d, f32(k) - 1.0 + (0.5 - a) / (na - a));
        }
        if (nb > 0.5) != inside {
            d = min(d, f32(k) - 1.0 + (0.5 - b) / (nb - b));
        }
        if d < f32(k) {
            break;
        }
        a = na;
        b = nb;
    }
    return vec4<f32>(d, me, 0.0, 1.0);
}

fn iced_row(t: vec2<i32>) -> vec2<f32> {
    let c = clamp(t, vec2<i32>(0), vec2<i32>(b_layer[0].res) - 1);
    return textureSampleLevel(t_dye, s_linear, (vec2<f32>(c) + 0.5) / b_layer[0].res, 0.0).xy;
}

// ...then over the column: signed distance to the letters' edge, > 0 inside, the frame is 1 tall.
@fragment
fn fs_iced_d(v: Full) -> @location(0) vec4<f32> {
    let t = vec2<i32>(v.position.xy);
    let me = iced_row(t);
    let inside = me.y > 0.5;
    var d = me.x;
    for (var way = -1; way <= 1; way += 2) {
        var last = me.y;
        for (var k = 1; k <= iced_REACH; k++) {
            if f32(k) - 1.0 > d {
                break;
            }
            let o = iced_row(t + vec2<i32>(0, k * way));
            if (o.y > 0.5) != inside {
                d = min(d, f32(k) - 1.0 + (0.5 - last) / (o.y - last));
                break;
            }
            d = min(d, length(vec2<f32>(f32(k), o.x)));
            last = o.y;
        }
    }
    return vec4<f32>(select(-d, d, inside) / b_layer[0].res.y, b_layer[0].res.x / b_layer[0].res.y, 0.0, 1.0);
}

fn iced_dist(p: vec2<f32>) -> f32 {
    // (the frame's shape comes with the field: the stone table that also asks has a shape of its own)
    let asp = max(textureSampleLevel(t_sim2, s_linear, vec2<f32>(0.5), 0.0).y, 0.1);
    let uv = vec2<f32>(p.x / asp + 0.5, 0.5 - p.y);
    if uv.x < 0.0 || uv.y < 0.0 || uv.x > 1.0 || uv.y > 1.0 {
        return -0.026;
    }
    return textureSampleLevel(t_sim2, s_linear, uv, 0.0).x;
}

fn iced_slope(p: vec2<f32>) -> vec2<f32> {
    let e = 0.0016;
    return vec2<f32>(iced_dist(p + vec2<f32>(e, 0.0)) - iced_dist(p - vec2<f32>(e, 0.0)),
        iced_dist(p + vec2<f32>(0.0, e)) - iced_dist(p - vec2<f32>(0.0, e))) / (2.0 * e);
}

fn iced_home(k: vec2<i32>) -> vec2<f32> {
    let c = k - vec2<i32>(iced_CX, iced_CY);
    return vec2<f32>(f32(c.x) + 0.5 * f32(((c.y % 2) + 2) % 2), f32(c.y) * iced_ROW);
}

fn iced_gem(k: vec2<i32>) -> vec4<f32> {
    return textureSampleLevel(t_sim3, s_linear, (vec2<f32>(k) + 0.5) / vec2<f32>(240.0, 112.0), 0.0);
}

fn iced_bezel(l: LayerParams) -> f32 {
    return 0.0032;
}

// The stones: each starts on a honeycomb and is pushed by the bezel and its neighbours until it sits.
// xy = moved from home, z = radius (both in pitches), w = seconds since it was set (0 = none, < 0 = no room for it).
@fragment
fn fs_iced_pack(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let k = vec2<i32>(v.position.xy);
    let was = iced_gem(k);
    let pitch = iced_pitch(l);
    let home = iced_home(k);
    let dh = iced_dist(home * pitch) / pitch;
    if dh < -0.42 {
        return vec4<f32>(0.0);
    }
    if was.w < -0.5 {
        // No room was found for it. Look again: its neighbours may have moved on.
        if dh < iced_bezel(l) / pitch + 0.3 {
            return was;
        }
        for (var j = -2; j <= 2; j++) {
            for (var i = -2; i <= 2; i++) {
                let g = iced_gem(k + vec2<i32>(i, j));
                if g.w > 0.0 && distance(iced_home(k + vec2<i32>(i, j)) + g.xy, home) < 0.80 {
                    return was;
                }
            }
        }
        return vec4<f32>(0.0, 0.0, 0.0, 0.002);
    }
    var s = was;
    let wall = iced_bezel(l) / pitch;
    var at = home + s.xy;
    let mine = rand2(k + 77);
    var room = 0.5;
    var push = vec2<f32>(0.0);
    var weak = false;
    for (var j = -2; j <= 2; j++) {
        for (var i = -2; i <= 2; i++) {
            if i == 0 && j == 0 {
                continue;
            }
            let o = k + vec2<i32>(i, j);
            let g = iced_gem(o);
            if g.w <= 0.0 {
                continue;
            }
            let to = at - (iced_home(o) + g.xy);
            let d = max(length(to), 0.02);
            if d < 0.96 {
                push += to / d * (0.96 - d) * 0.4;
                room = min(room, d * 0.5);
                if d < 0.62 && rand2(o + 77) > mine && s.w > 0.12 {
                    weak = true;
                }
            }
        }
    }
    if weak {
        return vec4<f32>(0.0, 0.0, 0.0, -1.0);
    }
    let p = at * pitch;
    let d = iced_dist(p) / pitch;
    let need = wall + 0.46;
    if d < need {
        push += iced_slope(p) * min(need - d, 0.3) * 0.6;
    }
    s = vec4<f32>(clamp(s.xy + clamp(push, vec2<f32>(-0.2), vec2<f32>(0.2)), vec2<f32>(-0.95), vec2<f32>(0.95)), 0.0, 0.0);
    at = home + s.xy;
    let d2 = iced_dist(at * pitch) / pitch;
    let r = min(min(room, d2 - wall), 0.49);
    if r < 0.2 && was.w > 0.3 {
        return vec4<f32>(0.0, 0.0, 0.0, -1.0);
    }
    s.z = max(mix(was.z, r, 0.4), 0.0);
    s.w = min(was.w + max(l.extra.w, 0.002), 50.0);
    return s;
}

// --- one round brilliant, ray traced --- //

fn iced_plane(i: i32) -> vec4<f32> {
    if i == 0 {
        return vec4<f32>(0.0, 0.0, 1.0, 0.302);
    }
    var az = 0.0;
    var tilt = 0.0;
    var off = 0.0;
    var up = 1.0;
    if i < 9 {
        az = f32(i - 1) * 0.7853982;            // kites
        tilt = 0.6021;
        off = 0.5664;
    } else if i < 17 {
        az = (f32(i - 9) + 0.5) * 0.7853982;    // stars
        tilt = 0.384;
        off = 0.4738;
    } else if i < 33 {
        az = (f32(i - 17) + 0.5) * 0.3926991;   // upper girdle halves
        tilt = 0.735;
        off = 0.6578;
    } else if i < 41 {
        az = f32(i - 33) * 0.7853982;           // pavilion mains
        tilt = 0.7156;
        off = 0.6561;
        up = -1.0;
    } else {
        az = (f32(i - 41) + 0.5) * 0.3926991;   // lower halves
        tilt = 0.7383;
        off = 0.6600;
        up = -1.0;
    }
    let s = sin(tilt);
    return vec4<f32>(s * cos(az), s * sin(az), up * cos(tilt), off);
}

// Left half: where the light seen at each point comes from (xy), how much of it (z). Right half: the crown facet there.
@fragment
fn fs_iced_cut(v: Full) -> @location(0) vec4<f32> {
    let old = textureSampleLevel(t_sim4, s_linear, v.uv, 0.0);
    if old.a > 0.5 {
        return old;
    }
    let right = v.uv.x > 0.5;
    let q = (vec2<f32>(fract(v.uv.x * 2.0), v.uv.y) * 2.0 - 1.0) * vec2<f32>(1.0, -1.0);
    if dot(q, q) > 1.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    // In through the crown.
    var z = 9.0;
    var second = 9.0;
    var n = vec3<f32>(0.0, 0.0, 1.0);
    for (var i = 0; i < 33; i++) {
        let f = iced_plane(i);
        let h = (f.w - dot(f.xy, q)) / f.z;
        if h < z {
            second = z;
            z = h;
            n = f.xyz;
        } else if h < second {
            second = h;
        }
    }
    if right {
        return vec4<f32>(n.xy, second - z, 1.0);
    }
    var p = vec3<f32>(q, z);
    var d = refract(vec3<f32>(0.0, 0.0, -1.0), n, 1.0 / 2.42);
    var weight = 0.83;
    for (var b = 0; b < 8; b++) {
        var t = 99.0;
        var m = vec3<f32>(0.0, 0.0, 1.0);
        for (var i = 0; i < 57; i++) {
            let f = iced_plane(i);
            let away = dot(f.xyz, d);
            if away > 0.0001 {
                let h = (f.w - dot(f.xyz, p)) / away;
                if h < t && h > -0.001 {
                    t = max(h, 0.0);
                    m = f.xyz;
                }
            }
        }
        p += d * t;
        let out = refract(d, -m, 2.42);
        if dot(out, out) > 0.1 {
            if out.z > 0.0 {
                return vec4<f32>(out.xy, weight, 1.0);
            }
            weight *= 0.22;
        }
        d = reflect(d, m);
    }
    return vec4<f32>(d.xy, weight * 0.4, 1.0);
}

// --- light --- //

fn iced_soft(x: f32, a: f32, b: f32, w: f32) -> f32 {
    return smoothstep(a - w, a + w, x) * smoothstep(b + w, b - w, x);
}

// A jeweller's cabinet as polished metal sees it: black, one long softbox above, a thin strip left, small hard lamps.
fn iced_room(d: vec3<f32>, turned: vec2<f32>) -> f32 {
    let e = d.xy + turned * 0.35;
    var c = 0.025 + 0.10 * sat(d.y * 0.6 + 0.3);
    c += 1.7 * iced_soft(e.y, 0.34, 0.74, 0.05) * iced_soft(e.x, -0.75, 0.6, 0.10);
    c += 1.3 * iced_soft(e.x, -0.95, -0.80, 0.03) * iced_soft(e.y, -0.6, 0.45, 0.1);
    c += 0.34 * iced_soft(e.y, -0.88, -0.70, 0.05) * iced_soft(e.x, -0.3, 0.8, 0.1);
    let h = e - vec2<f32>(0.62, 0.18);
    c += 7.0 * exp(-dot(h, h) * 160.0);
    let g = e - vec2<f32>(-0.35, 0.05);
    c += 4.0 * exp(-dot(g, g) * 220.0);
    return c;
}

// The lamps as the inside of a stone sees them: a bright tray above, and a field of hard little LEDs.
fn iced_leds(e: vec2<f32>) -> f32 {
    let tray = 0.16 + 1.15 * smoothstep(-0.25, 0.65, e.y + 0.25 * e.x) * smoothstep(0.14, 0.34, length(e));
    let g = e * 2.6 + vec2<f32>(0.0, 0.5 * floor(e.x * 2.6));
    let c = fract(g) - 0.5;
    let on = exp(-dot(c, c) * 42.0);
    return tray + on * 9.0;
}

fn iced_dye(stone: i32, at: vec2<f32>, seed: f32) -> vec3<f32> {
    if stone == 1 {
        return vec3<f32>(1.3, 0.022, 0.045);
    }
    if stone == 2 {
        return vec3<f32>(0.02, 0.95, 0.30);
    }
    if stone == 3 {
        // The cover, stone by stone.
        let c = vivid(quick_image(at), 1.5);
        let top = max(max(c.r, c.g), max(c.b, 0.003));
        let hue = c / top;
        return mix(hue, vec3<f32>(1.0), 0.10) * (0.55 + 0.75 * pow(top, 0.4));
    }
    return mix(vec3<f32>(0.95, 0.98, 1.06), vec3<f32>(1.03, 1.0, 0.95), seed);
}

// A brilliant at `q` (-1..1, y up), turned `spin`, seen a little from the side: `lean`.
fn iced_stone(q: vec2<f32>, spin: f32, lean: vec2<f32>, dye: vec3<f32>, plain: bool) -> vec3<f32> {
    let u = turn(q, -spin);
    let uv = vec2<f32>(u.x * 0.5 + 0.5, 0.5 - u.y * 0.5);
    let t = clamp(uv, vec2<f32>(0.01), vec2<f32>(0.99));
    let ray = textureSampleLevel(t_sim4, s_linear, vec2<f32>(t.x * 0.5, t.y), 0.0);
    let top = textureSampleLevel(t_sim4, s_linear, vec2<f32>(t.x * 0.5 + 0.5, t.y), 0.0);
    let e = turn(ray.xy, spin);
    // White light comes back split: red bends least, blue most.
    let c = vec3<f32>(iced_leds(e * 0.955 + lean), iced_leds(e + lean), iced_leds(e * 1.05 + lean)) * ray.z;
    let tint = select(dye, vec3<f32>(1.0), plain);
    var col = c * mix(tint, vec3<f32>(1.0), 0.10 * sat(c.g * 0.25));
    // The crown's own shine.
    let n = turn(top.xy, spin);
    let r = n * 1.6 + lean * 1.4;
    let g = r - vec2<f32>(0.45, 0.62);
    col += vec3<f32>(3.2) * exp(-dot(g, g) * 26.0);
    col += tint * 0.05;
    // Thin dark lines where facets meet.
    return col * (0.72 + 0.28 * smoothstep(0.0, 0.05, top.z));
}

fn iced_metal(n: vec3<f32>, k: iced_Look) -> vec3<f32> {
    let r = reflect(vec3<f32>(0.0, 0.0, -1.0), n);
    let v = iced_room(r, k.lamp);
    let hot = max(v - 1.6, 0.0);
    return k.metal * min(v, 1.6) + mix(k.metal, vec3<f32>(1.0), 0.6) * hot + k.deep;
}

// Pavé on a flat of its own (chain, bail): `p` in pitches.
fn iced_pave(p: vec2<f32>, n: vec3<f32>, k: iced_Look, at: vec2<f32>, salt: i32) -> vec3<f32> {
    let j = floor(p.y / iced_ROW + 0.5);
    var best = 9.0;
    var q = vec2<f32>(0.0);
    var id = vec2<i32>(0);
    for (var o = -1; o <= 1; o++) {
        let row = j + f32(o);
        let shift = 0.5 * f32(((i32(row) % 2) + 2) % 2);
        let col = floor(p.x - shift + 0.5);
        let c = p - vec2<f32>(col + shift, row * iced_ROW);
        let d = dot(c, c);
        if d < best {
            best = d;
            q = c;
            id = vec2<i32>(i32(col), i32(row) + salt * 57);
        }
    }
    let r = sqrt(best);
    let rn = rand23(id);
    let lean = n.xy * 1.5 + (rn.xy - 0.5) * 0.5 + k.lamp;
    if r < 0.47 {
        return iced_stone(q / 0.47, rn.z * TAU, lean, iced_dye(k.stone, at, rn.x), false);
    }
    return iced_metal(normalize(vec3<f32>(n.xy + q * 0.9, n.z)), k) * 0.5;
}

// --- cuban links --- //

struct iced_Hit {
    col: vec3<f32>,
    a: f32,
}

fn iced_slab(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let d = abs(p) - b + r;
    return length(max(d, vec2<f32>(0.0))) + min(max(d.x, d.y), 0.0) - r;
}

// `s` along and `t` across, in chain widths. `blur` in chain widths; `flat_` drops the stones.
fn iced_chain(s: f32, t: f32, blur: f32, k: iced_Look, salt: i32, way: vec2<f32>, stones: bool) -> iced_Hit {
    var o: iced_Hit;
    o.col = vec3<f32>(0.0);
    o.a = 0.0;
    let L = 0.56;
    let i0 = floor(s / L + 0.5);
    var shade = 1.0;
    for (var j = 2; j >= -2; j--) {
        let i = i0 + f32(j);
        let q = turn(vec2<f32>(s - i * L, t), 0.74);
        let hb = vec2<f32>(0.60, 0.30);
        let d = iced_slab(q, hb, 0.29);
        let a = smoothstep(blur, -blur, d) * (1.0 - o.a);
        if a > 0.002 {
            // A fat rounded bar, its ends diving under the next one.
            let y = clamp(q.y / hb.y, -1.0, 1.0);
            let x = clamp(q.x / hb.x, -1.0, 1.0);
            let sl = vec2<f32>(0.75 * x * x * x, 1.15 * y * y * y + 0.35 * y);
            let nq = turn(sl, -0.74);
            let nw = nq.x * way + nq.y * vec2<f32>(-way.y, way.x);
            let n = normalize(vec3<f32>(nw, 1.0));
            var c = iced_metal(n, k);
            let rim = -d;
            if stones {
                if rim > 0.055 {
                    c = iced_pave(q / 0.15, n, k, vec2<f32>(0.5) + q * 0.4, salt + i32(i));
                    c *= 0.35 + 0.65 * smoothstep(0.055, 0.10, rim);
                }
            } else if blur > 0.1 {
                // Far out of focus: only the round of each link and where the softbox falls on it.
                let up = sat(n.y * 0.8 + n.x * 0.25 + 0.22);
                c = mix(k.metal, iced_dye(k.stone, vec2<f32>(0.5) + q * 0.3, 0.5), 0.35) * (0.015 + 1.9 * up * up * up);
            }
            c *= shade * (0.35 + 0.65 * n.z);
            o.col += c * a;
            o.a += a;
        }
        shade *= 0.25 + 0.75 * smoothstep(-0.02, 0.24, d);
        if o.a > 0.995 {
            break;
        }
    }
    return o;
}

// --- shots --- //

struct iced_Cam {
    hang: vec2<f32>,     // the pendant's middle at rest
    size: f32,           // half its side
    soft: f32,           // how far out of focus it is, 0..1
    shift: vec2<f32>,    // moves the words
    near: vec4<f32>,     // the foreground chain: a point on it, its angle, its width
    dim: f32,
}

fn iced_cam(l: LayerParams) -> iced_Cam {
    var c: iced_Cam;
    let asp = aspect();
    let n = i32(l.cut.x);
    let k_chain = l.knobs.z < 0.5;
    let e = 1.0 - exp(-l.cut.y / 7.0);
    let which = ((n - 1) % 3 + 3) % 3;
    let size = min(0.275, 0.148 * asp);
    c.dim = 1.0;
    c.soft = 0.0;
    c.shift = vec2<f32>(0.0);
    if which == 0 {
        c.hang = vec2<f32>(asp * 0.297, -0.05);
        c.size = size * (0.98 + 0.06 * e);
        c.near = vec4<f32>(-asp * 0.5 + 0.10, -0.53, 0.12, 0.26);
    } else if which == 1 {
        c.hang = vec2<f32>(-asp * 0.297, -0.04);
        c.size = size * (1.05 - 0.05 * e);
        c.shift = vec2<f32>(0.34, 0.0);
        c.near = vec4<f32>(asp * 0.5 - 0.06, -0.54, -0.14, 0.28);
    } else {
        // Macro: the pendant fills the right side.
        c.hang = vec2<f32>(asp * 0.40, -0.10 - 0.04 * e);
        c.size = size * 1.55;
        c.near = vec4<f32>(-asp * 0.5 + 0.12, 0.52, 0.16, 0.26);
    }
    let hook = step(0.5, iced_tab(3).y) * step(0.35, l.pace.x);
    if hook > 0.5 {
        c.hang = vec2<f32>(select(-0.12, 0.12, n % 2 == 0) * asp, -0.02);
        c.size = min(0.44, 0.27 * asp) * (1.0 + 0.05 * e);
        c.soft = 1.0;
        c.dim = select(0.17, 0.0, k_chain && n % 2 == 1);
        c.shift = vec2<f32>(0.0);
        c.near = vec4<f32>(0.0, -0.56, 0.07 * select(-1.0, 1.0, n % 2 == 0), 0.26);
    }
    if l.extra.z > 0.5 {
        c.hang = vec2<f32>(0.0, 0.265);
        c.size = min(0.195, 0.2 * asp);
        c.near = vec4<f32>(-asp * 0.5 + 0.05, 0.50, 0.35, 0.28);
        c.shift = vec2<f32>(0.0);
        c.soft = 0.0;
        c.dim = 1.0;
    }
    // (squared: it leaves gently and takes its time to arrive)
    let f = l.focus * l.focus * smoothstep(0.02, 0.5, l.focus) * (1.0 - l.extra.z);
    if f > 0.001 {
        c.hang = mix(c.hang, vec2<f32>(0.0, -0.07), f);
        c.size = mix(c.size, min(0.335, 0.30 * asp) * (1.0 + 0.10 * e), f);
        c.soft *= 1.0 - f;
        c.dim = mix(c.dim, 1.0, f);
        c.near = mix(c.near, vec4<f32>(asp * 0.5 - 0.10, -0.46, 0.62, 0.36), f);
        // The near chain sinks out of the frame while it changes sides.
        c.near.y -= 1.6 * f * (1.0 - f);
    }
    return c;
}

// --- the bed --- //

fn iced_bed(p: vec2<f32>, l: LayerParams, k: iced_Look) -> vec3<f32> {
    let hue = vivid(mix(paint(0), paint(1), 0.25), 1.7);
    let h = hue / max(max(hue.r, hue.g), max(hue.b, 0.02));
    let ink = mix(vec3<f32>(0.16, 0.19, 0.30), h, smoothstep(0.004, 0.05, luma(paint(0))));
    if k.glass {
        // Black glass: a dull gleam of the softbox, and dust.
        let g = iced_soft(p.y + 0.12 * p.x, 0.16, 0.40, 0.16) * 0.012 + 0.0025;
        let d = noise2(p * 420.0);
        return vec3<f32>(0.9, 0.95, 1.1) * (g + 0.02 * pow(d, 40.0)) + ink * 0.006 * exp(-dot(p, p) * 1.5);
    }
    // Velvet: long soft folds; the pile shines where it turns away from you.
    let q = turn(p, 0.5);
    let warp = fbm(q * vec2<f32>(0.9, 1.6) + 3.0, 3);
    let e = 0.03;
    let f0 = sin((q.y * 5.0 + warp * 5.5) + 0.6);
    let w1 = fbm((q + vec2<f32>(0.0, e)) * vec2<f32>(0.9, 1.6) + 3.0, 3);
    let f1 = sin(((q.y + e) * 5.0 + w1 * 5.5) + 0.6);
    let slope = (f1 - f0) / e * 0.16;
    let nap = 0.7 + 0.6 * noise2(turn(p, 0.9) * vec2<f32>(260.0, 90.0)) * (0.6 + 0.8 * noise2(p * 31.0));
    let sheen = pow(sat(0.5 + slope * 0.55), 3.0) + 0.35 * pow(sat(0.45 - slope * 0.5), 4.0);
    let pool = exp(-dot(p - vec2<f32>(k.lamp.x * 0.5, 0.18), p - vec2<f32>(k.lamp.x * 0.5, 0.18)) * 1.3);
    return ink * nap * sheen * (0.012 + 0.085 * pool);
}

// --- the pendant --- //

fn iced_pendant(p: vec2<f32>, c: iced_Cam, l: LayerParams, k: iced_Look, px: f32) -> iced_Hit {
    var o: iced_Hit;
    o.a = 0.0;
    o.col = vec3<f32>(0.0);
    let st = iced_tab(0);
    let S = c.size;
    let hook = vec2<f32>(c.hang.x, c.hang.y + S * 1.0 + 0.62);       // where it swings from
    let len = hook.y - c.hang.y;
    let th = st.x * 0.55;
    let m0 = turn(p - hook, -th) + vec2<f32>(0.0, len);
    let tw = st.z;
    let near = 1.0 + m0.x * sin(tw) * 0.30 / max(S, 0.01) * 0.3;
    let m = vec2<f32>(m0.x / cos(tw), m0.y) * near / S;
    let soft = px / S + c.soft * 0.05;
    // Chain: two runs up from the bail.
    if k.chain && m.y > 1.1 {
        let wide = select(0.24, 0.20, c.soft > 0.5);
        for (var i = 0; i < 2; i++) {
            let side = f32(i) * 2.0 - 1.0;
            let dir = normalize(vec2<f32>(0.46 * side, 1.0));
            let r = m - vec2<f32>(side * 0.07, 1.30);
            let bow = 0.14 * side;
            let s = dot(r, dir);
            let t = dot(r, vec2<f32>(-dir.y, dir.x)) + bow * s * (s - 2.4) * 0.35;
            if abs(t) < wide * 0.75 && s > -0.18 {
                let h = iced_chain(s / wide, t / wide * -side, max(soft / wide, 0.012), k, i * 31 + 5, dir, c.soft < 0.5);
                o.col = mix(o.col, h.col / max(h.a, 0.001), h.a);
                o.a = max(o.a, h.a);
            }
        }
    }
    // Bail.
    let bq = m - vec2<f32>(0.0, 1.20);
    let bd = iced_slab(bq, vec2<f32>(0.115, 0.23), 0.07);
    if bd < soft {
        let a = smoothstep(soft, -soft, bd);
        let n = normalize(vec3<f32>(bq.x * 7.0, bq.y * 1.6, 1.0));
        var b = iced_metal(n, k);
        if bd < -0.025 {
            b = iced_pave(bq / 0.062, n, k, vec2<f32>(0.5, 0.1), 91);
        }
        o.col = mix(o.col, b, a);
        o.a = max(o.a, a);
    }
    // Its side, seen as it twists.
    let edge = iced_slab(m - vec2<f32>(-0.075 * sin(tw) * 1.4, -0.03), vec2<f32>(1.0), 0.09);
    let ae = smoothstep(soft, -soft, edge);
    o.col = mix(o.col, k.metal * (0.05 + 0.5 * pow(sat(0.5 + 0.5 * sin(m.y * 2.0 + tw * 5.0)), 5.0)), ae);
    o.a = max(o.a, ae);
    let d = iced_slab(m, vec2<f32>(1.0), 0.09);
    let a = smoothstep(soft, -soft, d);
    if a < 0.001 {
        return o;
    }
    let lean = k.lamp + vec2<f32>(tw * 0.9, 0.0) + m * 0.10;
    let e = -d;
    let ax = abs(m.x);
    let ay = abs(m.y);
    let tall = ax > ay;                                  // on the left or right side
    let out = select(vec2<f32>(0.0, sign(m.y)), vec2<f32>(sign(m.x), 0.0), tall);
    let along = select(m.x, m.y, tall);
    var kt = k;
    kt.lamp = lean;
    var col: vec3<f32>;
    if e < 0.035 {
        let t = e / 0.035;
        col = iced_metal(normalize(vec3<f32>(out * (1.3 - 1.5 * t), 1.0)), kt);
    } else if e < 0.125 {
        // One row of round stones all the way round.
        let mid = 1.0 - 0.080;
        let n = 21.0;
        let pitch = 2.0 * mid / n;
        let s = along / pitch + 0.5 * n;
        let i = clamp(floor(s + 0.5), 0.0, n);
        let q = vec2<f32>((s - i) * pitch, e - 0.080);
        let r = length(q);
        let rn = rand23(vec2<i32>(i32(i) + 40, i32(out.x * 3.0 + out.y * 7.0)));
        let w = select(vec2<f32>(q.x, -q.y * out.y), vec2<f32>(-q.y * out.x, q.x), tall);
        if c.soft > 0.5 {
            col = vec3<f32>(0.45) * iced_dye(k.stone, m * vec2<f32>(0.5, -0.5) + 0.5, rn.x) * (0.5 + rn.y) * smoothstep(0.06, 0.02, r);
        } else if r < 0.043 {
            col = iced_stone(w / 0.043, rn.z * TAU, lean + (rn.xy - 0.5) * 0.45, iced_dye(k.stone, m * vec2<f32>(0.5, -0.5) + 0.5, rn.x), false);
        } else {
            col = iced_metal(normalize(vec3<f32>(w * 14.0, 1.0)), kt) * 0.55;
        }
    } else if e < 0.150 {
        let t = (e - 0.125) / 0.025;
        col = iced_metal(normalize(vec3<f32>(out * (t * 2.0 - 1.0), 1.0)), kt);
    } else if e < 0.325 {
        // Baguettes in a channel, step cut: long flat facets.
        let v = (e - 0.150) / 0.175;
        let n = 17.0;
        let mid = 0.85;
        let pitch = 2.0 * mid / n;
        let s = (along + mid) / pitch;
        let i = floor(s);
        let u = s - i;
        let rn = rand23(vec2<i32>(i32(i) + 90, i32(out.x * 3.0 + out.y * 7.0)));
        let du = min(u, 1.0 - u) * pitch;
        let dv = min(v, 1.0 - v) * 0.175;
        let b = min(du, dv);
        if c.soft > 0.5 {
            col = iced_dye(k.stone, m * vec2<f32>(0.5, -0.5) + 0.5, rn.x) * (0.12 + 1.1 * rn.y * rn.y) * smoothstep(0.0, 0.05, b);
        } else if b < 0.006 {
            col = iced_metal(normalize(vec3<f32>(out * 0.4, 1.0)), kt) * 0.4;
        } else {
            let su = select(-1.0, 1.0, u > 0.5);
            let sv = select(1.0, -1.0, v > 0.5);
            let dirn = select(out * sv, vec2<f32>(-out.y, out.x) * su, du < dv);
            let step_ = min(floor((b - 0.006) / 0.0125), 2.0);
            // Hall of mirrors: each step sends you to another lamp.
            let f = dirn * (0.72 - 0.22 * step_) * select(1.0, -1.0, i32(step_) % 2 == 1) + (rn.xy - 0.5) * 0.5 + lean;
            let c3 = vec3<f32>(iced_leds(f * 0.96), iced_leds(f), iced_leds(f * 1.045));
            col = c3 * iced_dye(k.stone, m * vec2<f32>(0.5, -0.5) + 0.5, rn.x) * 0.8 + 0.04;
            let w = b - 0.006 - step_ * 0.0125;
            col *= 0.6 + 0.4 * smoothstep(0.0, 0.003, w);
        }
    } else if e < 0.365 {
        let t = (e - 0.325) / 0.04;
        col = iced_metal(normalize(vec3<f32>(-out * (1.2 - 1.0 * t), 1.0)), kt);
    } else {
        // The cover under a sheet of crystal.
        let q = m / 0.635;
        let img = image_at(on_disc(q));
        col = mix(img, soft_at(on_disc(q)), c.soft * 0.9) * 1.25;
        let edge2 = smoothstep(0.365, 0.45, e);
        col *= 0.45 + 0.55 * edge2;
        let n = normalize(vec3<f32>(q * 0.10 + vec2<f32>(sin(tw), st.x) * 0.5, 1.0));
        let band_ = q.x * 0.8 + q.y * 0.55 + tw * 3.0 - 0.75;
        col += vec3<f32>(0.10) * iced_soft(band_, -0.20, 0.18, 0.02) + vec3<f32>(0.05) * iced_soft(band_, 0.27, 0.33, 0.012);
        col += vec3<f32>(0.5) * smoothstep(0.020, 0.0, abs(e - 0.385)) * sat(dot(out, vec2<f32>(-0.4, 0.9)));
    }
    o.col = mix(o.col, col, a);
    o.a = max(o.a, a);
    o.col *= c.dim;
    return o;
}

// --- the letters --- //

fn iced_letters(under: vec3<f32>, p: vec2<f32>, l: LayerParams, k: iced_Look, bed: vec3<f32>) -> vec3<f32> {
    var c = under;
    let uv = uncentred(p);
    let big = k.pitch / 0.0152;
    let around = words_lod(uv, 5.0).a;
    if around < 0.001 && words_lod(uv - vec2<f32>(0.0, 0.03), 4.0).a < 0.001 {
        return c;
    }
    let px = pixel();
    // They lie on the cloth: a deep contact shadow below, their sparkle spilt around them.
    let shade = words_lod(uv + vec2<f32>(0.004, -0.018), 4.2).a;
    c *= 1.0 - 0.82 * sat(shade * 1.6 + around * 0.7);
    if k.glass {
        let flip = words_lod(uv - vec2<f32>(0.0, 0.040), 2.6).a;
        c += k.metal * flip * 0.05;
    } else {
        c += bed * around * 0.9;
    }
    // Backing vocals are small: thin polished wire, no depth.
    let tiny = select(uv.y > 0.905, uv.y < l.text_box.y, l.extra.z > 0.5);
    let bo = select(0.0021 * big, 0.0012, tiny);
    let bi = iced_bezel(l);
    let d = iced_dist(p);
    // How thick the piece is: its polished side, below.
    var side = 0.0;
    var depth = 0.0;
    for (var i = 1; i <= 7; i++) {
        let s = f32(i) * select(0.0012 * big, 0.0004, tiny);
        let ds = iced_dist(p + vec2<f32>(-0.12, 1.0) * s) + bo;
        let a = smoothstep(-px * 0.6, px * 0.6, ds);
        if a > side {
            side = a;
            depth = f32(i) / 7.0;
        }
    }
    if side > 0.001 {
        let streak = 0.5 + 0.5 * sin(p.x * 34.0 + k.lamp.x * 9.0);
        let m = k.metal * (0.03 + 0.22 * pow(streak, 4.0) * (1.0 - depth * 0.7) + 0.16 * smoothstep(0.75, 1.0, depth));
        c = mix(c, m, side);
    }
    let a = smoothstep(-px * 0.7, px * 0.7, d + bo);
    if a < 0.001 {
        return c;
    }
    let glint = exp(-pow((k.sweep * 3.4 - 1.0 - uv.x - (0.5 - uv.y) * 0.35) * 7.0, 2.0)) * (0.35 + 0.65 * l.energy);
    let g = iced_slope(p);
    let gn = g / max(length(g), 0.2);
    var kt = k;
    kt.lamp += p * 0.30;
    var col = vec3<f32>(0.0);
    let t = (d + bo) / (bo + bi);
    // Bezel: a round polished wire, brighter where it meets the lights.
    let slope = cos(sat(t) * PI);
    let wire = iced_metal(normalize(vec3<f32>(-gn * slope * 1.25, 1.0)), kt) + k.metal * (0.30 + 0.9 * glint);
    if t < 1.0 {
        col = wire;
    }
    if tiny {
        return mix(c, wire * 0.7 + max(k.metal, vec3<f32>(0.75)) * 0.65, a);
    }
    let ins = smoothstep(bi - px * 0.5, bi + px * 0.5, d);
    if ins > 0.0 {
        let h = p / k.pitch;
        let row = i32(floor(h.y / iced_ROW + 0.5));
        let odd = 0.5 * f32(((row % 2) + 2) % 2);
        let cell = vec2<i32>(i32(floor(h.x - odd + 0.5)) + iced_CX, row + iced_CY);
        var best = 9.0;
        var q = vec2<f32>(0.0);
        var gem = vec4<f32>(0.0);
        var id = vec2<i32>(0);
        for (var j = -2; j <= 2; j++) {
            for (var i = -2; i <= 2; i++) {
                let o = cell + vec2<i32>(i, j);
                let s = iced_gem(o);
                if s.w <= 0.0 || s.z < 0.1 {
                    continue;
                }
                let r = h - iced_home(o) - s.xy;
                let e = length(r) - s.z;
                if e < best {
                    best = e;
                    q = r;
                    gem = s;
                    id = o;
                }
            }
        }
        // Between the stones: bright-cut metal, raised into beads that hold them.
        let gap = smoothstep(0.0, 0.16, best);
        var floor_ = k.metal * (0.035 + 0.75 * gap * gap + 0.25 * glint) + k.deep;
        if gem.z > 0.0 {
            let sp = px / k.pitch;
            let on = smoothstep(sp * 0.6, -sp * 0.6, best);
            if on > 0.0 {
                let rn = rand23(id + 5);
                let dye = iced_dye(k.stone, vec2<f32>(sat(0.5 + (uv.x - 0.5) * 1.15), sat(0.5 + (uv.y - 0.5) * 1.15)), rn.x);
                let lean = kt.lamp + (rn.xy - 0.5) * 0.62 + vec2<f32>(glint * 0.25, 0.0);
                let spin = rn.z * TAU;
                var s = vec3<f32>(0.0);
                let step_ = sp * 0.25 / gem.z;
                let u = q / gem.z;
                s += iced_stone(u + vec2<f32>(step_, step_ * 0.4), spin, lean, dye, false);
                s += iced_stone(u + vec2<f32>(-step_ * 0.4, step_), spin, lean, dye, false);
                s += iced_stone(u + vec2<f32>(-step_, -step_ * 0.4), spin, lean, dye, false);
                s += iced_stone(u + vec2<f32>(step_ * 0.4, -step_), spin, lean, dye, false);
                s *= 0.25;
                // Just set: it catches the light once as it drops into place.
                s *= 1.0 + 1.6 * exp(-gem.w * 7.0) + 1.5 * glint;
                floor_ = mix(floor_, s * (1.0 - 0.35 * smoothstep(0.75, 1.0, length(u))), on);
            }
        } else {
            floor_ = wire * 0.9 + k.metal * 0.12;
        }
        col = mix(wire, floor_, ins);
    }
    // One hard lamp wanders over the piece; away from it the metal falls into the dark.
    let spot = p - vec2<f32>(k.lamp.x * 1.3, 0.10 + k.lamp.y * 0.6);
    let round = spot * vec2<f32>(min(1.0, 1.78 / aspect()), 1.0);
    col *= 0.80 + 0.80 * exp(-dot(round, round) * 3.0);
    return mix(c, col, a);
}

// Four-pointed stars on single stones, on the hats.
fn iced_stars(p: vec2<f32>, l: LayerParams, k: iced_Look) -> vec3<f32> {
    let S = 0.13;
    let base = floor(p / S);
    var c = vec3<f32>(0.0);
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let b = vec2<i32>(base) + vec2<i32>(i, j);
            let own = rand23(b + 300);
            let clock = l.pace.y * 1.0 + own.x * 5.0;
            let n = floor(clock);
            let f = clock - n;
            let r = rand23(b * 13 + vec2<i32>(i32(n) * 3, i32(n) + 900));
            if r.z > 0.30 + 0.35 * l.energy {
                continue;
            }
            let want = (vec2<f32>(b) + r.xy) * S / k.pitch;
            let row = i32(floor(want.y / iced_ROW + 0.5));
            let cell = vec2<i32>(i32(floor(want.x + 0.5)) + iced_CX, row + iced_CY);
            let g = iced_gem(cell);
            if g.w <= 0.0 || g.z < 0.28 {
                continue;
            }
            let q = p - (iced_home(cell) + g.xy) * k.pitch;
            let live = smoothstep(0.0, 0.10, f) * exp(-f * 4.5) * (0.35 + 1.0 * l.high + 0.4 * l.energy);
            c += iced_star(q, 0.045 + 0.05 * r.x * l.energy) * live * iced_fire(r.x);
        }
    }
    return c;
}

fn iced_fire(x: f32) -> vec3<f32> {
    return mix(vec3<f32>(1.0), 0.5 + 0.8 * cos(TAU * (x * 3.0 + vec3<f32>(0.0, 0.33, 0.67))), 0.22);
}

fn iced_star(q0: vec2<f32>, size: f32) -> f32 {
    let q = abs(turn(q0, 0.22)) / size;
    if max(q.x, q.y) > 1.0 {
        return 0.0;
    }
    let fade = (1.0 - q.x) * (1.0 - q.y);
    let a = exp(-q.y * 70.0 * (0.4 + q.x)) * pow(1.0 - q.x, 2.0) + exp(-q.x * 70.0 * (0.4 + q.y)) * pow(1.0 - q.y, 2.0);
    return (a * 3.0 + 4.0 * exp(-dot(q, q) * 420.0)) * fade;
}

@fragment
fn fs_iced(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let k = iced_look(l);
    let cam = iced_cam(l);
    let px = pixel();
    let p = centred(v.uv);
    let bed = iced_bed(p, l, k);
    var c = bed;
    let st = iced_tab(0);
    // The pendant's shadow on the cloth, thrown down and right.
    let sh = iced_slab(turn(p - cam.hang - vec2<f32>(0.03 + st.x * 0.3, -0.06), -st.x * 0.55), vec2<f32>(cam.size), 0.03);
    c *= 1.0 - 0.75 * smoothstep(0.12, -0.06, sh) * smoothstep(0.0, 0.1, cam.dim);
    let pen = iced_pendant(p, cam, l, k, px);
    c = mix(c, pen.col, pen.a * smoothstep(0.0, 0.1, cam.dim));
    if k.chain && cam.dim < 0.1 {
        // The hook's other set: two heavy chains running behind the words.
        for (var i = 0; i < 2; i++) {
            let fi = f32(i);
            let an = select(0.30, -0.24, i == 1) + iced_tab(2).x * 0.3;
            let dir = vec2<f32>(cos(an), sin(an));
            let r = p - vec2<f32>(0.0, 0.24 - 0.50 * fi);
            let w = 0.30;
            let s = dot(r, dir);
            let t = dot(r, vec2<f32>(-dir.y, dir.x)) - 0.10 * s * s * (1.0 - 2.0 * fi);
            c *= 0.35 + 0.65 * smoothstep(0.5, 0.95, abs(t + 0.05) / w);
            if abs(t) < w * 0.85 {
                let run = s / w + (l.travel * 0.10 + iced_tab(2).x) * (1.0 - 2.0 * fi);
                let h = iced_chain(run, t / w, 0.02, k, 40 + i * 90, dir, false);
                c = mix(c, h.col / max(h.a, 0.001) * 0.26, h.a);
            }
        }
    }
    // Out of focus lights far behind and in front.
    var wp = p - vec2<f32>(cam.shift.x * aspect(), -cam.shift.y);
    let kz = 1.0 + 0.012 * sin(l.time * 0.4);
    wp /= kz;
    c = iced_letters(c, wp, l, k, bed);
    c += iced_stars(wp, l, k) * 1.5;
    if k.chain {
        // The big chain passing in front of the lens.
        let sway = iced_tab(2);
        let dir = vec2<f32>(cos(cam.near.z), sin(cam.near.z));
        let r = p - cam.near.xy - vec2<f32>(0.0, sway.x * 0.25);
        let w = cam.near.w;
        let s = dot(r, dir);
        let t = dot(r, vec2<f32>(-dir.y, dir.x)) + 0.16 * s * s;
        let run = s / w + l.travel * 0.05 + sway.x;
        if abs(t) < w * 0.85 {
            let h = iced_chain(run, t / w, 0.22, k, 3, dir, false);
            let clear = 1.0 - smoothstep(0.02, 0.25, words_lod(uncentred(wp), 5.0).a);
            c = mix(c, h.col / max(h.a, 0.001) * 0.34, h.a * 0.97 * clear);
            // Its stones have melted into discs of light.
            let g = vec2<f32>(run, t / w) / 0.24;
            var glow = vec3<f32>(0.0);
            for (var j = -1; j <= 1; j++) {
                for (var i = -1; i <= 1; i++) {
                    let id = vec2<i32>(floor(g)) + vec2<i32>(i, j);
                    let rn = rand23(id + 611);
                    if rn.x > 0.55 {
                        continue;
                    }
                    let q = g - vec2<f32>(id) - 0.2 - 0.6 * rn.yz;
                    let rad = 0.30 + 0.5 * rn.y;
                    let live = pow(0.5 + 0.5 * sin(rn.z * TAU + l.time * (0.7 + rn.x) + k.lamp.x * 9.0), 3.0) * (0.6 + 0.8 * l.high);
                    let dq = length(q) / rad;
                    glow += mix(vec3<f32>(1.0), iced_fire(rn.y), 0.5) * iced_dye(k.stone, rn.yz, 0.5) * live * smoothstep(1.0, 0.86, dq) * (0.55 + 0.45 * dq * dq);
                }
            }
            c += glow * 0.62 * smoothstep(0.62, 0.40, abs(t / w)) * clear;
        }
    }
    return vec4<f32>(max(c, vec3<f32>(0.0)), 1.0);
}
