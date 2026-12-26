// CATHEDRAL: the cover cut into hand-made pieces of coloured glass, leaded into a gothic window in a black stone wall.
// The pieces are found once per cover by clustering it (pieces follow its contours), then drawn as glass: uneven,
// streaked, painted, held by rounded lead came with solder joints. Light behind it falls through dusty air onto the floor.

const glass_N: i32 = 24;       // table columns (the most pieces across the picture)
const glass_RAD: i32 = 12;     // how far the lead's distance field reaches, in label texels
const glass_SETTLE: f32 = 16.0;

fn glass_tab(i: i32, row: i32) -> vec4<f32> {
    return textureSampleLevel(t_flow, s_linear, vec2<f32>((f32(i) + 0.5) / 24.0, (f32(row) + 0.5) / 80.0), 0.0);
}

fn glass_count(l: LayerParams) -> f32 {
    return select(15.0, 10.0, l.knobs.z > 0.5);
}

// The cover, a touch blurred, square cropped.
fn glass_pic(q: vec2<f32>) -> vec3<f32> {
    let px = b_layer[0].image_px;
    let ia = px.x / max(px.y, 1.0);
    var c = vec2<f32>(0.5) + (clamp(q, vec2<f32>(0.0), vec2<f32>(1.0)) - 0.5) * vec2<f32>(min(1.0, 1.0 / max(ia, 0.01)), min(1.0, ia));
    return quick_image(c);
}

fn glass_pic_soft(q: vec2<f32>, r: f32) -> vec3<f32> {
    return (glass_pic(q) * 2.0 + glass_pic(q + vec2<f32>(r, r * 0.3)) + glass_pic(q - vec2<f32>(r, r * 0.3))
        + glass_pic(q + vec2<f32>(-r * 0.3, r)) + glass_pic(q - vec2<f32>(-r * 0.3, r))) / 6.0;
}

// What tells one cover (and one piece size) from another.
fn glass_mark(l: LayerParams) -> f32 {
    var s = 0.0;
    for (var i = 0; i < 6; i++) {
        let k = f32(i);
        let c = glass_pic(vec2<f32>(0.11 + 0.16 * k, fract(0.23 + 0.37 * k)));
        s += dot(c, vec3<f32>(0.9, 0.55, 0.3)) * (0.13 + 0.05 * k);
    }
    return fract(s * 3.1) * 0.8 + 0.1;
}

// The table: rows 0.. seeds, 24.. colours, 48.. light on each piece, row 72 the state (mark, frames, seconds, count).
@fragment
fn fs_glass_seed(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let at = vec2<i32>(v.position.xy);
    let G = glass_count(l);
    let was = glass_tab(0, 72);
    let mark = glass_mark(l);
    let fresh = abs(was.x - mark) > 0.004 || abs(was.w - G) > 0.5;
    let n = select(was.y, 0.0, fresh);
    let age = select(was.z, 0.0, fresh);
    if at.y >= 72 {
        if at.x == 1 {
            // How light the cover is, and how far apart its darks and lights are.
            var m1 = 0.0;
            var m2 = 0.0;
            for (var j = 0; j < 10; j++) {
                for (var i = 0; i < 10; i++) {
                    let v = sqrt(luma(glass_pic((vec2<f32>(f32(i), f32(j)) + 0.5) / 10.0)));
                    m1 += v;
                    m2 += v * v;
                }
            }
            m1 /= 100.0;
            return vec4<f32>(m1, sqrt(max(m2 / 100.0 - m1 * m1, 0.0)), 0.0, 0.0);
        }
        if at.x == 2 {
            // Is the hook on? Its eased switch tells by the way it moves, so the set-up changes on the cut itself.
            let last = glass_tab(2, 72);
            var on = select(0.0, 1.0, l.cut.w > 0.5);
            if last.w > 0.5 {
                on = select(select(last.y, 0.0, l.cut.w < last.x - 0.0005), 1.0, l.cut.w > last.x + 0.0005);
            }
            return vec4<f32>(l.cut.w, on, 0.0, 1.0);
        }
        return vec4<f32>(mark, min(n + 1.0, 1000.0), min(age + l.extra.w, 100.0), G);
    }
    let block = at.y / 24;
    let cell = vec2<i32>(at.x, at.y - block * 24);
    if f32(cell.x) >= G || f32(cell.y) >= G {
        return vec4<f32>(0.0);
    }
    let r = rand23(cell + vec2<i32>(13, 7));
    let home = (vec2<f32>(cell) + 0.5 + (r.xy - 0.5) * 0.75) / G;
    if block == 2 {
        // The light on this piece: comes on from the bottom up, then rides the music.
        let p = glass_tab(cell.x, cell.y).xy;
        let turn_on = 0.15 + (1.0 - p.y) * 1.7 + r.z * 0.7;
        let on = smoothstep(turn_on, turn_on + 0.45, age);
        let beat = floor(l.hit.x);
        let flare = step(0.72, rand2(cell * 31 + vec2<i32>(i32(beat) * 7, i32(beat))));
        let level = band(sat(1.0 - p.y) * 0.75 + 0.05);
        let goal = on * (0.82 + 0.5 * level + flare * (0.25 + 0.55 * l.energy) * (0.3 + 0.7 * l.beat));
        let prev = select(glass_tab(cell.x, cell.y + 48).x, 0.0, fresh);
        let rate = select(3.5, 14.0, goal > prev);
        return vec4<f32>(mix(prev, goal, 1.0 - exp(-l.extra.w * rate)), 0.0, 0.0, 0.0);
    }
    if n < 0.5 {
        if block == 0 {
            return vec4<f32>(home, 0.0, 1.0);
        }
        let c = glass_pic_soft(home, 0.3 / G);
        return vec4<f32>(c, luma(c));
    }
    let old = glass_tab(cell.x, at.y);
    if n > glass_SETTLE - 2.0 {
        return old;
    }
    // Move the seed to the middle of its pixels and take their mean colour.
    let p = glass_tab(cell.x, cell.y).xy;
    var sum = vec4<f32>(0.0);
    var col = vec4<f32>(0.0);
    for (var j = 0; j < 14; j++) {
        for (var i = 0; i < 14; i++) {
            let q = p + (vec2<f32>(f32(i), f32(j)) / 13.0 - 0.5) * 2.7 / G;
            if q.x < 0.0 || q.x > 1.0 || q.y < 0.0 || q.y > 1.0 {
                continue;
            }
            let id = textureSampleLevel(t_dye, s_linear, (floor(q * 512.0) + 0.5) / 512.0, 0.0);
            if i32(id.x + 0.5) == cell.x && i32(id.y + 0.5) == cell.y {
                sum += vec4<f32>(q, 0.0, 1.0);
                col += vec4<f32>(glass_pic(q), 1.0);
            }
        }
    }
    if block == 0 {
        if sum.w < 0.5 {
            return old;
        }
        let c = sum.xy / sum.w;
        let lim = (vec2<f32>(cell) + 0.5) / G;
        return vec4<f32>(clamp(mix(p, c, 0.8), lim - 0.8 / G, lim + 0.8 / G), 0.0, 1.0);
    }
    if col.w < 0.5 {
        return old;
    }
    let m = col.rgb / col.w;
    return vec4<f32>(m, luma(m));
}

// Which piece each point of the picture belongs to: near its seed, and of its colour.
@fragment
fn fs_glass_label(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let st = glass_tab(0, 72);
    if st.y > glass_SETTLE {
        return textureSampleLevel(t_dye, s_linear, v.uv, 0.0);
    }
    let G = st.w;
    // Hand-cut edges: never quite straight.
    let q = v.uv + (vec2<f32>(noise2(v.uv * G * 1.6), noise2(v.uv * G * 1.6 + 19.0)) - 0.5) * 0.34 / G;
    let c = sqrt(glass_pic_soft(v.uv, 0.013));
    let weigh = 0.75 / max(glass_tab(1, 72).y * glass_tab(1, 72).y, 0.012);
    let base = vec2<i32>(floor(q * G));
    var best = 1e9;
    var id = vec2<i32>(0, 0);
    for (var j = -2; j <= 2; j++) {
        for (var i = -2; i <= 2; i++) {
            let k = base + vec2<i32>(i, j);
            if k.x < 0 || k.y < 0 || f32(k.x) >= G || f32(k.y) >= G {
                continue;
            }
            let p = glass_tab(k.x, k.y).xy;
            let m = sqrt(glass_tab(k.x, k.y + 24).rgb);
            let d = (q - p) * G;
            let e = c - m;
            let score = dot(d, d) + min(weigh, 40.0) * dot(e, e);
            if score < best {
                best = score;
                id = k;
            }
        }
    }
    return vec4<f32>(vec2<f32>(id), 0.0, 1.0);
}

fn glass_id(t: vec2<i32>) -> vec2<f32> {
    let c = clamp(t, vec2<i32>(0), vec2<i32>(511));
    return textureSampleLevel(t_dye, s_linear, (vec2<f32>(c) + 0.5) / 512.0, 0.0).xy;
}

// Distance to the nearest other piece, across...
@fragment
fn fs_glass_h(v: Full) -> @location(0) vec4<f32> {
    let st = glass_tab(0, 72);
    if st.y > glass_SETTLE + 2.0 {
        return textureSampleLevel(t_sim2, s_linear, v.uv, 0.0);
    }
    let t = vec2<i32>(v.position.xy);
    let me = glass_id(t);
    var d = f32(glass_RAD);
    for (var k = -glass_RAD; k <= glass_RAD; k++) {
        let o = glass_id(t + vec2<i32>(k, 0));
        if any(abs(o - me) > vec2<f32>(0.5)) {
            d = min(d, abs(f32(k)) - 0.5);
        }
    }
    return vec4<f32>(d, 0.0, 0.0, 1.0);
}

// ...then down, which makes it the true distance. g marks where three pieces meet: a solder joint.
@fragment
fn fs_glass_d(v: Full) -> @location(0) vec4<f32> {
    let st = glass_tab(0, 72);
    if st.y > glass_SETTLE + 3.0 {
        return textureSampleLevel(t_sim3, s_linear, v.uv, 0.0);
    }
    let t = vec2<i32>(v.position.xy);
    let me = glass_id(t);
    var d = f32(glass_RAD);
    for (var k = -glass_RAD; k <= glass_RAD; k++) {
        let at = t + vec2<i32>(0, k);
        let o = glass_id(at);
        let f = abs(f32(k));
        if any(abs(o - me) > vec2<f32>(0.5)) {
            d = min(d, f - 0.5);
        } else {
            let h = textureSampleLevel(t_sim2, s_linear, (vec2<f32>(clamp(at, vec2<i32>(0), vec2<i32>(511))) + 0.5) / 512.0, 0.0).x;
            d = min(d, length(vec2<f32>(f, h)));
        }
    }
    var a = me;
    var b = me;
    var kinds = 1;
    for (var i = 0; i < 8; i++) {
        let an = f32(i) * TAU / 8.0;
        let o = glass_id(t + vec2<i32>(i32(round(cos(an) * 3.0)), i32(round(sin(an) * 3.0))));
        if any(abs(o - me) > vec2<f32>(0.5)) {
            if kinds == 1 {
                a = o;
                kinds = 2;
            } else if any(abs(o - a) > vec2<f32>(0.5)) {
                kinds = 3;
            }
        }
    }
    return vec4<f32>(d, select(0.0, 1.0, kinds == 3), 0.0, 1.0);
}

// --- the building --- //

struct glass_Cam {
    eye: vec3<f32>,
    look: vec3<f32>,
    lens: f32,
    words: vec2<f32>,
    h: f32,
    rose: f32,
    nave: f32,        // half the width of the nave's arches in this shot
}

const glass_SILL: f32 = 0.36;

fn glass_kind(l: LayerParams) -> i32 {
    return i32(l.knobs.x + 0.5);
}

// The picture's square on the wall: centre and half side.
fn glass_square(k: i32) -> vec4<f32> {
    // centre, then half the width and height the whole cover would take: the window shows its middle, a little drawn out,
    // the way gothic figures are.
    if k == 1 {
        return vec4<f32>(0.0, 1.70, 1.10, 1.34);
    }
    if k == 2 {
        return vec4<f32>(0.0, 1.5, 0.66, 0.66);
    }
    return vec4<f32>(0.0, 1.62, 1.07, 1.27);
}

// The rose high in the wall that the hook looks up at (the Rose window is its own).
fn glass_rose_at(k: i32) -> vec3<f32> {
    if k == 2 {
        return vec3<f32>(0.0, 1.5, 1.14);
    }
    return vec3<f32>(0.0, 5.45, 1.3);
}

fn glass_shot(sx: f32, sy: f32, h: f32, mid: f32, off: f32, eye_y: f32, nave: f32, rose: f32) -> glass_Cam {
    let asp = aspect();
    var c: glass_Cam;
    c.look = vec3<f32>(-(sx - 0.5) * asp * h, mid + (sy - 0.5) * h, 0.0);
    c.eye = vec3<f32>(c.look.x + off, eye_y, 5.2);
    c.lens = length(c.eye - c.look) / h;
    c.words = vec2<f32>(select(0.0, 0.41, rose < 0.0), 0.0);
    c.h = h;
    c.rose = max(rose, 0.0);
    c.nave = nave;
    return c;
}

fn glass_camera(l: LayerParams) -> glass_Cam {
    let k = glass_kind(l);
    let asp = aspect();
    let sq = glass_square(k);
    let wide = select(select(1.95, 2.2, k == 1), 2.4, k == 2);
    let mid = select(select(1.62, 1.66, k == 1), 1.5, k == 2);
    let n = i32(l.cut.x);
    let s = l.cut.y;
    let ease = 1.0 - exp(-s / 6.0);
    let hook = step(0.5, glass_tab(2, 72).y) * step(0.35, l.pace.x);
    var c: glass_Cam;
    let turn3 = ((n - 1) % 3 + 3) % 3;
    if n == 0 || turn3 == 0 {
        // From the aisle: the window tall on the right, its colours lying on the floor.
        let h = max(3.05, wide / (0.42 * asp)) * (1.03 - 0.06 * ease);
        c = glass_shot(0.76, 0.525, h, mid, -1.25 + 0.4 * ease, 1.25, 3.0, 0.0);
    } else if turn3 == 1 {
        // Low, from the other side: looking up at it on the left.
        let h = max(2.75, wide / (0.42 * asp)) * (0.985 + 0.03 * ease);
        c = glass_shot(0.24, 0.5, h, mid + 0.06, 2.1 - 0.5 * ease, 0.22 + 0.12 * ease, 3.0, -1.0);
    } else {
        // Close on the glass.
        let h = max(2.05, wide / (0.45 * asp)) * (1.0 - 0.07 * ease);
        c = glass_shot(0.77, 0.5, h, sq.y - 0.02 + 0.16 * ease, -0.7 + 0.25 * ease, sq.y - 0.3, 3.0, 0.0);
    }
    if hook > 0.5 {
        let r = glass_rose_at(k);
        let h = max(select(4.45, 3.9, k == 2), 3.2 / asp) * (1.02 - 0.05 * ease);
        let side = select(-0.7, 0.7, n % 2 == 0);
        c = glass_shot(0.5, 0.335, h, r.y, side * (1.0 - 0.45 * ease), select(3.0, 1.3, k == 2), 2.5, 1.0);
    }
    if l.extra.z > 0.5 {
        let h = max(4.25, wide / (0.6 * asp)) * (1.04 - 0.05 * sat(l.age / 4.0));
        c = glass_shot(0.5, 0.345, h, mid, -0.5, 0.7, 2.0, 0.0);
    }
    // In the breaks the picture is the star: the camera comes round to face it and walks in.
    let f = smoothstep(0.15, 0.95, l.focus) * (1.0 - l.extra.z);
    if f > 0.001 {
        let h = max(3.0, wide / (0.8 * asp)) * (1.0 - 0.1 * (1.0 - exp(-s / 7.0)));
        var b = glass_shot(0.5, 0.5, h, mid, 0.7 * sin(l.time * 0.21), 0.9, 1.85, 0.0);
        c.eye = mix(c.eye, b.eye, f);
        c.look = mix(c.look, b.look, f);
        c.lens = mix(c.lens, b.lens, f);
        c.h = mix(c.h, b.h, f);
        c.nave = mix(c.nave, b.nave, f);
    }
    c.eye.x += 0.035 * sin(l.time * 0.37);
    c.eye.y += 0.02 * sin(l.time * 0.29 + 2.0);
    return c;
}

// Pointed arch: negative inside. `a` half width, `y0` sill, `sp` springing, `k` how pointed (radius as a multiple of the width).
fn glass_arch(p: vec2<f32>, a: f32, y0: f32, sp: f32, k: f32) -> f32 {
    let r = 2.0 * a * k;
    var d = abs(p.x) - a;
    if p.y > sp {
        d = length(vec2<f32>(abs(p.x) + r - a, p.y - sp)) - r;
    }
    return max(d, y0 - p.y);
}

// The opening(s) of the main window.
fn glass_open(p: vec2<f32>, k: i32) -> f32 {
    if k == 1 {
        let side = glass_arch(vec2<f32>(abs(p.x) - 0.645, p.y), 0.285, glass_SILL, 2.2, 0.9);
        let mid = glass_arch(p, 0.285, glass_SILL, 2.46, 0.9);
        return min(side, mid);
    }
    if k == 2 {
        return length(p - vec2<f32>(0.0, 1.5)) - 1.14;
    }
    return glass_arch(p, 0.9, glass_SILL, 1.7, 0.69);
}

// The wall's openings, with the high rose.
fn glass_holes(p: vec2<f32>, k: i32) -> f32 {
    var d = glass_open(p, k);
    if k != 2 {
        let r = glass_rose_at(k);
        d = min(d, length(p - r.xy) - r.z);
    }
    return d;
}

// --- glass --- //

struct glass_Piece {
    col: vec3<f32>,   // what the glass lets through (its colour)
    lead: f32,        // distance to the nearest came, in wall units (< 0 none)
    lit: f32,         // light behind this piece
    solder: f32,
    id: f32,
    stone: f32,       // stone tracery: distance into the stone (> 0 inside stone)
}

// A jewel colour for ornament glass.
fn glass_jewel(n: i32) -> vec3<f32> {
    let k = ((n % 6) + 6) % 6;
    if k == 5 {
        return mix(vec3<f32>(0.75, 0.68, 0.5), paint(1), 0.3);
    }
    let c = vivid(paint(k % 5), 2.1);
    let top = max(max(c.r, c.g), max(c.b, 0.02));
    let hue = c / top;
    let depth = select(0.085, 0.27, k % 2 == 0);
    let base = max(hue * hue, vec3<f32>(0.012)) * depth;
    // A cathedral's blues and rubies among the cover's own colours.
    let guest = select(vec3<f32>(0.012, 0.022, 0.17), vec3<f32>(0.17, 0.004, 0.012), k == 3);
    return select(base, mix(guest, base, 0.3), k == 1 || k == 3);
}

// The deep glass that stands in for black.
fn glass_deep(n: f32) -> vec3<f32> {
    let a = lamp(i32(n * 5.0) % 5);
    let b = mix(vec3<f32>(0.02, 0.025, 0.12), vec3<f32>(0.09, 0.006, 0.02), step(0.62, fract(n * 7.3)));
    return mix(b, a * a * 0.11, 0.45);
}

// Perceived lightness `v` of the cover, spread so its own range fills the glass.
fn glass_level(v: f32, tone: vec4<f32>) -> f32 {
    let spread = clamp(0.38 / max(tone.y, 0.05), 1.0, 2.5);
    let mid = mix(tone.x, 0.48, 0.42);
    return clamp(mid + (v - tone.x) * spread, 0.02, 1.0);
}

// The picture as leaded glass at `q` in 0..1 (y down), for a square `side` wide on the wall.
fn glass_picture(q: vec2<f32>, side: f32) -> glass_Piece {
    var o: glass_Piece;
    let G = glass_tab(0, 72).w;
    let id = textureSampleLevel(t_dye, s_linear, (floor(clamp(q, vec2<f32>(0.0), vec2<f32>(0.999)) * 512.0) + 0.5) / 512.0, 0.0);
    let cell = vec2<i32>(i32(id.x + 0.5), i32(id.y + 0.5));
    let m = glass_tab(cell.x, cell.y + 24).rgb;
    let n = rand2(cell * 7 + vec2<i32>(3, 11));
    o.id = n;
    o.lit = glass_tab(cell.x, cell.y + 48).x;
    let df = textureSampleLevel(t_sim3, s_linear, q, 0.0);
    o.lead = df.x / 512.0 * side;
    o.solder = df.y;
    o.stone = -1.0;
    // Glass comes in strong colours. The cover's darks and lights are first spread out to fill the glass's range.
    let tone = glass_tab(1, 72);
    // (with a push away from its own neighbourhood, so shapes stand out)
    let here = glass_tab(cell.x, cell.y).xy;
    let local = sqrt(max(luma(m), 0.0)) - sqrt(max(luma(soft_at(here)), 0.0));
    let vm = clamp(glass_level(sqrt(max(luma(m), 0.0)), tone) + local * 0.8, 0.02, 1.0);
    var hue = m / max(max(m.r, m.g), max(m.b, 0.0005));
    hue = vivid(mix(vec3<f32>(1.0), hue, sat((max(m.r, m.g) + m.b) * 30.0)), 1.45);
    let chroma = (max(m.r, max(m.g, m.b)) - min(m.r, min(m.g, m.b))) / max(max(m.r, max(m.g, m.b)), 0.004);
    var c = hue * pow(vm, 2.3) * (0.86 + 0.28 * fract(n * 13.7)) * 1.05;
    // Black cover, deep jewel; white cover, milky glass.
    c = mix(glass_deep(n) * (0.42 + 2.0 * vm), c, smoothstep(0.1, 0.34, vm));
    c = mix(c, c * (vec3<f32>(1.0) + (lamp(i32(n * 4.0)) - 0.6) * 0.45), 1.0 - sat(chroma * 1.6));
    c = min(c, vec3<f32>(0.85));
    // Painted detail: trace lines and matting where the picture is darker than the piece, picked lights where lighter.
    // (drawn from a soft copy, so the lines are a brush's and not every window of a city)
    let e = 0.008;
    let gx = sqrt(luma(soft_at(q + vec2<f32>(e, 0.0)))) - sqrt(luma(soft_at(q - vec2<f32>(e, 0.0))));
    let gy = sqrt(luma(soft_at(q + vec2<f32>(0.0, e)))) - sqrt(luma(soft_at(q - vec2<f32>(0.0, e))));
    let r = 0.0045;
    let px = (glass_pic(q) * 2.0 + glass_pic(q + vec2<f32>(r, r * 0.4)) + glass_pic(q - vec2<f32>(r, r * 0.4))
        + glass_pic(q + vec2<f32>(-r * 0.4, r)) + glass_pic(q - vec2<f32>(-r * 0.4, r))) / 6.0;
    let vp = clamp(glass_level(sqrt(luma(px)), tone) + local * 0.8, 0.02, 1.0);
    let rel = vp - vm;
    let stip = noise2(q * 260.0) - 0.5;
    let matt = smoothstep(0.025, 0.32, -rel + stip * 0.09);
    let pick = smoothstep(0.06, 0.36, rel + stip * 0.05) * smoothstep(0.08, 0.42, vm);
    let trace = smoothstep(0.17, 0.46, length(vec2<f32>(gx, gy)) / max(tone.y * 3.0, 0.4));
    c *= 1.0 - 0.9 * matt;
    c *= 1.0 - 0.8 * trace * (1.0 - pick);
    c = mix(c, hue * pow(vp, 2.3) * 1.15, pick * 0.9);
    o.col = c * 1.3;
    return o;
}

fn glass_beat() -> f32 {
    return b_layer[0].beat;
}

// A rose window of radius `rr` around the origin: the picture in its heart, twelve petals and a ring of roundels.
fn glass_rose(p: vec2<f32>, rr: f32, spin: f32) -> glass_Piece {
    let r = length(p);
    let heart = rr * 0.63;
    if r < heart {
        let q = vec2<f32>(p.x, -p.y) / (heart * 2.0) * 1.04 + 0.5;
        var o = glass_picture(q, heart * 2.0 / 1.04);
        o.lead = min(o.lead, abs(r - (heart - 0.02)));
        o.stone = r - (heart - 0.012);
        return o;
    }
    let n = 12.0;
    let an = atan2(p.y, p.x) + spin;
    let sec = floor(an / TAU * n);
    let fa = fract(an / TAU * n) - 0.5;
    let x = fa * TAU / n * r;
    let inner = heart + 0.045;
    let outer = rr * 0.83;
    let half = TAU / n * r * 0.5 - 0.02;
    // Petal: straight sides, pointed head.
    let tip = outer - (abs(x) / max(TAU / n * outer * 0.5, 0.01)) * (abs(x) / max(TAU / n * outer * 0.5, 0.01)) * rr * 0.14;
    var d = max(max(abs(x) - half, r - tip), inner - r);
    var o: glass_Piece;
    let i = ((i32(sec) % 12) + 12) % 12;
    if d < 0.0 {
        let part = floor((r - inner) / (rr * 0.092) + 0.25 * abs(x) / max(half, 0.01));
        let fr = fract((r - inner) / (rr * 0.092) + 0.25 * abs(x) / max(half, 0.01));
        let core_w = half * 0.42;
        let mid = abs(x) < core_w;
        let rn = rand23(vec2<i32>(i * 5 + i32(part), select(3, 9, mid) + select(0, 1, x > 0.0)));
        o.col = glass_jewel(select((i % 2) * 2 + i32(part) % 2 + 1, i % 2 * 3 + 2 * (i32(part) % 2), mid)) * (0.65 + 0.7 * rn.x);
        o.lead = min(min(abs(abs(x) - core_w), -d), min(fr, 1.0 - fr) * rr * 0.092);
        if mid {
            o.lead = min(o.lead, abs(x) + select(0.0, 1.0, part < 1.5));
        }
        o.id = rn.y;
        o.lit = 0.75 + 0.75 * band(f32(i) / 12.0) + 0.25 * glass_beat() * step(0.6, rn.z);
        o.stone = -1.0;
        return o;
    }
    // Roundels between the petal tips.
    let fa2 = fract(an / TAU * n + 0.5) - 0.5;
    let at = vec2<f32>(fa2 * TAU / n * r, r - rr * 0.885);
    let rad = rr * 0.082;
    let dr = length(at) - rad;
    if dr < 0.0 {
        let j = ((i32(floor(an / TAU * n + 0.5)) % 12) + 12) % 12;
        let inner_r = length(at);
        let q4 = abs(abs(atan2(at.y, at.x)) - PI * 0.5);
        o.col = glass_jewel(select(j * 2 + 1, 5, inner_r < rad * 0.4));
        o.lead = min(min(-dr, abs(inner_r - rad * 0.4)), select(q4 * inner_r, 1.0, inner_r < rad * 0.4));
        o.id = rand1(f32(j) * 3.7);
        o.lit = 0.8 + 0.8 * band(fract(f32(j) / 12.0 + 0.3));
        o.stone = -1.0;
        return o;
    }
    o.col = vec3<f32>(0.0);
    o.stone = min(min(d, dr), r - heart);
    return o;
}

// The main window: what is at wall point `p`.
fn glass_window(p: vec2<f32>, k: i32) -> glass_Piece {
    if k == 2 {
        return glass_rose(p - vec2<f32>(0.0, 1.5), 1.14, 0.0);
    }
    let open = glass_open(p, k);
    let sq = glass_square(k);
    var o: glass_Piece;
    let local = (p - sq.xy) / sq.zw;
    let border = 0.066;
    if open > -border {
        // A border of little pieces all round.
        let sp = select(1.7, 2.2, k == 1);
        var s = p.y;
        if p.y > sp {
            s = sp + atan2(p.y - sp, abs(p.x) + select(0.342, 0.0, k == 1)) * select(1.24, 0.5, k == 1);
        }
        if p.y < glass_SILL + border {
            s = p.x + 10.0;
        }
        let cell = floor(s / 0.095);
        let f = fract(s / 0.095);
        o.col = glass_jewel(select(i32(cell) % 4, 5, i32(cell) % 4 == 3)) * (0.45 + 0.4 * rand1(cell * 1.7));
        o.lead = min(min(f, 1.0 - f) * 0.095, min(-open, open + border));
        o.id = rand1(cell * 3.1);
        o.lit = 0.55 + 0.5 * band(fract(cell * 0.071));
        o.stone = -1.0;
        return o;
    }
    o = glass_picture(vec2<f32>(local.x, -local.y) * 0.5 + 0.5, sq.z + sq.w);
    o.lead = min(o.lead, abs(open + border));
    return o;
}

// --- light --- //

struct glass_Sky {
    dir: vec3<f32>,     // the way the light travels
    col: vec3<f32>,     // light behind the glass
    front: vec3<f32>,   // light on this side: candles, or nothing much
    shaft: f32,
}

// The hook's light: it comes on with the hook's camera (which switches half way), never on the shot before.
fn glass_full(l: LayerParams) -> f32 {
    return glass_tab(2, 72).y * (0.35 + 0.65 * l.cut.w) * smoothstep(0.3, 0.4, l.pace.x);
}

fn glass_sky(l: LayerParams) -> glass_Sky {
    var s: glass_Sky;
    let k = i32(l.knobs.y + 0.5);
    let hook = glass_full(l);
    if k == 1 {
        s.dir = normalize(vec3<f32>(-0.62, -0.42, 1.0));
        s.col = vec3<f32>(1.75, 1.18, 0.78);
        s.front = vec3<f32>(0.035, 0.022, 0.02);
        s.shaft = 1.35;
    } else if k == 2 {
        s.dir = normalize(vec3<f32>(0.15, -0.6, 1.0));
        s.col = vec3<f32>(0.5, 0.55, 0.75);
        s.front = vec3<f32>(0.5, 0.24, 0.08);
        s.shaft = 0.45;
    } else {
        s.dir = normalize(vec3<f32>(-0.28, -0.6, 1.0));
        s.col = vec3<f32>(1.08, 1.17, 1.38);
        s.front = vec3<f32>(0.012, 0.018, 0.035);
        s.shaft = 0.9;
    }
    s.dir = normalize(s.dir + vec3<f32>(0.3 * sin(l.time * 0.16), 0.06 * sin(l.time * 0.11), 0.0) * (0.35 + 0.65 * hook));
    s.col = mix(s.col, vec3<f32>(2.2, 1.95, 1.6), hook * 0.7);
    s.shaft *= 1.0 + 0.7 * hook;
    let breathe = 0.5 - 0.5 * cos(TAU * l.pace.y);
    s.col *= 0.93 + 0.07 * breathe * l.dance.z + 0.1 * l.beat * l.energy;
    return s;
}

// The sun (or moon) seen through the glass: a soft hot spot in the sky behind.
fn glass_behind(p: vec2<f32>, l: LayerParams) -> f32 {
    let k = i32(l.knobs.y + 0.5);
    let r = glass_rose_at(glass_kind(l));
    let sun = select(vec2<f32>(0.22, 1.42), vec2<f32>(0.5, 1.05), k == 1);
    let at = mix(sun, r.xy + vec2<f32>(0.05, 0.12), glass_full(l));
    let d = p - at;
    let strength = select(select(0.75, 1.3, k == 1), 0.35, k == 2) * (1.0 + 2.2 * glass_full(l));
    let cloud = 0.82 + 0.36 * fbm(p * 1.1 + vec2<f32>(l.time * 0.035, 0.0), 3);
    return (0.62 + strength * exp(-dot(d, d) * 1.5)) * cloud;
}

// The window as a soft coloured lamp: for the floor, the air and reflections.
fn glass_lamp(p: vec2<f32>, l: LayerParams) -> vec3<f32> {
    let k = glass_kind(l);
    let d = glass_holes(p, k);
    let on = sat(glass_tab(0, 72).z / 2.6);
    if d > 0.04 {
        return vec3<f32>(0.0);
    }
    var c: vec3<f32>;
    var sq = glass_square(k);
    var q = (p - sq.xy) / (sq.zw * 2.0) * vec2<f32>(1.0, -1.0) + 0.5;
    var half = 1.0;
    if k != 2 {
        let r = glass_rose_at(k);
        if p.y > r.y - r.z - 0.05 {
            q = (p - r.xy) / (r.z * 1.12) * vec2<f32>(1.0, -1.0) + 0.5;
        }
    }
    c = wheel(p.x * 0.23 + p.y * 0.17) * 0.12;
    let inside = min(min(q.x, 1.0 - q.x), min(q.y, 1.0 - q.y));
    if inside > 0.0 {
        var g = vivid(soft_at(q), 1.8);
        g = mix(glass_deep(fract(q.x * 2.3 + q.y * 1.7)), g, smoothstep(0.004, 0.08, luma(g)));
        c = mix(c, g, smoothstep(0.0, 0.16, inside));
    }
    if k == 1 {
        half = smoothstep(0.02, 0.06, abs(abs(p.x) - 0.322));
    }
    return c * half * on * smoothstep(0.04, -0.04, d);
}

// Dusty air: march towards the wall, asking at each step what the window sends through here.
@fragment
fn fs_glass_air(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let cam = glass_camera(l);
    let sky = glass_sky(l);
    let rd = ray(centred(v.uv), cam.eye, cam.look, 0.0, cam.lens);
    var far = -cam.eye.z / min(rd.z, -0.05);
    if rd.y < 0.0 {
        far = min(far, -cam.eye.y / rd.y);
    }
    let near = 1.4;
    let n = 26;
    let dt = (far - near) / f32(n);
    let j = jitter(v.position.xy);
    var sum = vec3<f32>(0.0);
    let drift = vec3<f32>(l.time * 0.05, -l.time * 0.035, l.time * 0.02);
    for (var i = 0; i < n; i++) {
        let t = near + (f32(i) + j) * dt;
        let p = cam.eye + rd * t;
        if p.z < 0.02 || p.y < 0.0 {
            continue;
        }
        let back = p.z / sky.dir.z;
        let w = p.xy - sky.dir.xy * back;
        let c = glass_lamp(w, l);
        if c.r + c.g + c.b < 0.001 {
            continue;
        }
        let dust = smoothstep(0.25, 0.85, noise3(p * vec3<f32>(2.1, 2.1, 1.6) + drift));
        // The beam's own stripes: the same all the way along the light.
        let gobo = noise2(w * vec2<f32>(5.5, 3.6) + vec2<f32>(l.time * 0.03, 0.0)) * 0.65 + noise2(w * 13.0 + 7.0) * 0.35;
        let beam = smoothstep(0.46, 0.72, gobo);
        sum += c * (0.04 + beam * (0.6 + 2.4 * dust)) * exp(-back * 0.34) * dt;
    }
    let out = sum * sky.col * sky.shaft * 0.2;
    return vec4<f32>(out, 1.0);
}

fn glass_air_at(uv: vec2<f32>) -> vec3<f32> {
    let e = 2.2 / (b_layer[0].res * 0.34);
    var c = textureSampleLevel(t_sim4, s_linear, uv, 0.0).rgb * 2.0;
    c += textureSampleLevel(t_sim4, s_linear, uv + e * vec2<f32>(1.0, 0.4), 0.0).rgb;
    c += textureSampleLevel(t_sim4, s_linear, uv - e * vec2<f32>(1.0, 0.4), 0.0).rgb;
    c += textureSampleLevel(t_sim4, s_linear, uv + e * vec2<f32>(-0.4, 1.0), 0.0).rgb;
    c += textureSampleLevel(t_sim4, s_linear, uv - e * vec2<f32>(-0.4, 1.0), 0.0).rgb;
    return c / 6.0;
}

// The windows across the nave throw their glass onto this side: slanting lancets of coloured light that slide over
// walls and pillars alike.
fn glass_thrown(pos: vec3<f32>, l: LayerParams) -> vec3<f32> {
    var q = pos.xy + vec2<f32>(0.62, 0.3) * pos.z;
    q.x += 0.42 * q.y + 0.18 * sin(l.time * 0.09) + 0.35;
    let wide = 1.5;
    let cell = floor(q.x / wide);
    let u = (q.x / wide - cell - 0.5) * wide;
    let d = glass_arch(vec2<f32>(u, q.y), 0.5, 0.42, 1.9, 0.8);
    let m = smoothstep(0.05, -0.07, d) * (0.35 + 0.65 * smoothstep(0.03, 0.07, abs(u)));
    if m <= 0.0 {
        return vec3<f32>(0.0);
    }
    let r = lucky(cell + 40.0, 5.0);
    let at = vec2<f32>(0.22 + 0.28 * r + (u + 0.5) * 0.46, (2.75 - q.y) / 2.35);
    var c = vec3<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let o = vec2<f32>(f32(i % 2) - 0.5, f32(i / 2) - 0.5) * 0.02;
        let g = clamp(at + o, vec2<f32>(0.0), vec2<f32>(0.999));
        let id = textureSampleLevel(t_dye, s_linear, (floor(g * 512.0) + 0.5) / 512.0, 0.0);
        let k = vec2<i32>(i32(id.x + 0.5), i32(id.y + 0.5));
        let m0 = glass_tab(k.x, k.y + 24).rgb;
        let v = glass_level(sqrt(max(luma(m0), 0.0)), glass_tab(1, 72));
        let top = max(max(m0.r, m0.g), max(m0.b, 0.0005));
        var hue = vivid(m0 / top, 1.7);
        hue = mix(hue, lamp(i32(rand2(k) * 4.0)), 0.35 * (1.0 - sat((top - min(m0.r, min(m0.g, m0.b))) / top * 2.0)));
        let lead = smoothstep(1.0, 7.0, textureSampleLevel(t_sim3, s_linear, g, 0.0).x);
        c += hue * (0.1 + v * v) * (0.3 + 0.7 * lead) * (0.35 + 0.65 * glass_tab(k.x, k.y + 48).x);
    }
    return c * 0.25 * m;
}

fn glass_throw_gain(l: LayerParams) -> f32 {
    let k = i32(l.knobs.y + 0.5);
    return select(select(0.34, 0.6, k == 1), 0.2, k == 2) * (1.0 + 0.4 * glass_full(l));
}

// --- stone --- //

fn glass_ashlar(p: vec2<f32>) -> vec2<f32> {
    let row = floor(p.y / 0.34);
    let x = p.x / 0.62 + rand1(row * 3.3 + 50.0);
    let f = vec2<f32>(fract(x), fract(p.y / 0.34));
    let joint = min(min(f.x, 1.0 - f.x) * 0.62, min(f.y, 1.0 - f.y) * 0.34);
    return vec2<f32>(joint, rand2(vec2<i32>(i32(floor(x)), i32(row))));
}

// Colour the stone catches from the window: sampled a little way inside the nearest opening.
fn glass_spill(p: vec2<f32>, k: i32, l: LayerParams) -> vec3<f32> {
    let c = glass_square(k).xy;
    var low = glass_lamp(mix(c, p, 0.45), l) + glass_lamp(mix(c, p, 0.2), l) * 0.6;
    if k == 2 {
        return low;
    }
    let up = smoothstep(2.55, 3.45, p.y);
    if up > 0.0 {
        let r = glass_rose_at(k).xy;
        low = mix(low, glass_lamp(mix(r, p, 0.45), l) + glass_lamp(mix(r, p, 0.2), l) * 0.6, up);
    }
    return low;
}

fn glass_stone(p: vec2<f32>, d: f32, sky: glass_Sky, l: LayerParams) -> vec3<f32> {
    let k = glass_kind(l);
    // The moulding round each opening: three rolls stepping back, then plain ashlar.
    let e = 0.004;
    let grad = vec2<f32>(glass_holes(p + vec2<f32>(e, 0.0), k) - glass_holes(p - vec2<f32>(e, 0.0), k),
        glass_holes(p + vec2<f32>(0.0, e), k) - glass_holes(p - vec2<f32>(0.0, e), k));
    let out = normalize(grad + vec2<f32>(1e-5, 0.0));
    var slope = 0.0;
    var groove = 1.0;
    if d < 0.3 {
        let u = d / 0.1;
        let f = fract(u) * 2.0 - 1.0;
        slope = f * 1.6 + 0.5;
        groove = smoothstep(0.0, 0.28, 1.0 - abs(f));
    }
    let rp = turn(p, 0.6);
    let tooth = fbm(rp * 17.0, 4);
    let grain = vec2<f32>(fbm(rp * 31.0, 3) - 0.5, fbm(turn(p, -0.9) * 29.0 + 9.0, 3) - 0.5);
    var n = normalize(vec3<f32>(out * slope + grain * 0.55, 1.0));
    var alb = 0.55 + 0.9 * tooth * tooth;
    var joint = 1.0;
    if d >= 0.3 {
        let a = glass_ashlar(p);
        joint = 0.25 + 0.75 * smoothstep(0.002, 0.012, a.x);
        alb *= 0.6 + 0.8 * a.y;
    }
    // Blind arcading carved along the wall either side.
    let ax = abs(p.x) - 1.62;
    if d >= 0.3 && ax > 0.0 && p.y < 3.4 {
        let u = (fract(ax / 0.92) - 0.5) * 0.92;
        let niche = glass_arch(vec2<f32>(u, p.y), 0.34, 0.3, 2.0, 1.0);
        let roll = abs(niche - 0.025);
        if roll < 0.04 {
            let side = select(-1.0, 1.0, niche > 0.025);
            slope = side * (1.0 - roll / 0.04) * 1.8;
            groove = 1.35;
        }
        if niche < -0.015 {
            groove = 0.42 + 0.5 * smoothstep(-0.015, -0.16, niche);
        }
        n = normalize(vec3<f32>(grain.x * 0.55 + slope * sign(u) * 0.8, grain.y * 0.55 + slope * step(2.1, p.y) * 0.8, 1.0));
    }
    let spill = glass_spill(p, k, l) * sky.col;
    let to_light = normalize(vec3<f32>(-out * 1.0, 0.55));
    let lit = sat(dot(n, to_light));
    let near = exp(-d * 4.6);
    var c = spill * (near * 0.75 * (0.15 + lit * lit * 1.7) + exp(-d * 0.9) * 0.085 * (0.3 + lit));
    c += sky.front * (0.03 + 0.14 * sat(dot(n, normalize(vec3<f32>(0.0, -0.8, 0.6))))) * exp(-max(p.y, 0.0) * 0.8);
    c += vec3<f32>(0.0042, 0.005, 0.0085) * (0.35 + 1.3 * sat(n.y * 0.7 - n.x * 0.3 + 0.35));
    c += glass_thrown(vec3<f32>(p, 0.0), l) * sky.col * glass_throw_gain(l) * sat(0.35 + 0.75 * dot(n, normalize(vec3<f32>(-0.6, 0.5, 0.8))));
    c *= alb * groove * joint * 0.8;
    // The lip against the glass catches its light.
    c += spill * smoothstep(0.022, 0.006, d) * smoothstep(0.0, 0.006, d) * 0.45;
    return c;
}

// Glass, lead and tracery inside an opening.
fn glass_glaze(p: vec2<f32>, pc: glass_Piece, d: f32, sky: glass_Sky, l: LayerParams, px: f32) -> vec3<f32> {
    let gilt = l.knobs.w > 0.5;
    // Uneven hand-blown glass: thick and thin, streaked, with seeds of air in it.
    let ang = pc.id * TAU;
    let along = turn(p, ang);
    let ream = noise2(along * vec2<f32>(7.0, 55.0) + pc.id * 90.0);
    let thick = fbm(p * 13.0 + pc.id * 57.0, 3);
    var tr = 0.5 + 1.0 * thick;
    tr *= 0.8 + 0.4 * ream;
    var bubble = 0.0;
    let bq = p * 46.0 + pc.id * 17.0;
    let bc = vec2<i32>(floor(bq));
    let br = rand23(bc);
    if br.x < 0.13 {
        let off = fract(bq) - 0.5 - (br.yz - 0.5) * 0.4;
        let rad = 0.07 + 0.17 * br.y;
        let bd = length(off * vec2<f32>(1.0, 0.8 + 0.4 * br.z)) / rad;
        bubble = smoothstep(1.0, 0.75, bd) * (bd * bd * 1.5 - 0.5);
    }
    tr *= 1.0 - 0.55 * bubble;
    // Paint pooled by the came: edges darker than the middle of each piece.
    let edge = smoothstep(0.0, 0.03, pc.lead);
    tr *= 0.42 + 0.58 * edge;
    let sun = glass_behind(p + (vec2<f32>(thick, ream) - 0.5) * 0.09, l);
    var c = pc.col * sky.col * sun * tr * (0.16 + 0.84 * pc.lit);
    // Its own face catches the light in the room.
    let nrm = vec2<f32>(noise2(p * 17.0 + pc.id * 40.0) - 0.5, noise2(p * 17.0 + 7.0 + pc.id * 40.0) - 0.5);
    let gloss = pow(sat(0.5 + nrm.x * 0.9 + nrm.y * 1.3), 9.0);
    c += (sky.front * 2.0 + vec3<f32>(0.01, 0.012, 0.018)) * (pc.col * 0.6 + gloss * 0.25);
    // The hot middle of the sun whitens the thin glass.
    c += sky.col * pc.col * max(sun - 1.3, 0.0) * 0.5 + sky.col * max(sun - 1.7, 0.0) * 0.12 * pc.lit;

    // Lead came: a rounded black strip with a lit shoulder; solder where it meets.
    let wide = select(0.0062, 0.0092, l.knobs.z > 0.5);
    let half = wide * (0.92 + 0.16 * noise2(p * 30.0)) * (1.0 + 0.4 * smoothstep(0.5, 1.0, pc.solder));
    let cover = smoothstep(half + px, half - px, pc.lead);
    if cover > 0.0 {
        let h = sat(pc.lead / half);
        let dome = sqrt(max(1.0 - h * h, 0.0));
        let spec = pow(sat(1.0 - abs(h - 0.55) * 2.4), 2.0);
        var metal = vec3<f32>(0.0035, 0.004, 0.0055) + dome * 0.006;
        let glint = 0.4 + 0.9 * noise2(p * 70.0);
        metal += (vec3<f32>(0.02, 0.024, 0.035) + sky.front * 0.25) * spec * glint;
        metal += c * smoothstep(0.55, 1.0, h) * 0.22;
        metal += vec3<f32>(0.012, 0.015, 0.02) * pc.solder * dome;
        if gilt {
            let gold = vec3<f32>(1.0, 0.66, 0.25);
            let sheen = 0.05 + 0.5 * pow(sat(0.5 + 0.5 * sin(p.x * 4.0 - p.y * 7.0 + l.time * 0.5)), 6.0);
            metal = gold * (0.015 + spec * glint * (0.12 + sheen) + dome * 0.035 + pc.solder * dome * 0.08);
        }
        c = mix(c, metal, cover);
    }
    // Stone tracery over the glass.
    if pc.stone > 0.0 {
        let t = smoothstep(0.0, 0.035, pc.stone);
        let lip = smoothstep(0.016, 0.0, pc.stone);
        let st = vec3<f32>(0.0022, 0.0024, 0.0033) * (0.5 + fbm(p * 30.0, 3)) + sky.col * pc.col * 0.03 * (1.0 - t);
        c = mix(c, st + sky.col * vec3<f32>(0.035) * lip, smoothstep(0.0, px * 2.0, pc.stone));
    }
    // The stone's own edge shades the glass it holds.
    c *= smoothstep(0.004, -0.045, d) * 0.7 + 0.3;
    return c;
}

// Iron saddle bars across the glass.
fn glass_bars(p: vec2<f32>, k: i32, px: f32) -> f32 {
    if k == 2 {
        return 0.0;
    }
    let sq = glass_square(k);
    let step_y = 0.62;
    let f = abs(fract((p.y - glass_SILL) / step_y + 0.5) - 0.5) * step_y;
    return smoothstep(0.0085 + px, 0.0085 - px, f);
}

fn glass_wall(p: vec2<f32>, sky: glass_Sky, l: LayerParams, px: f32) -> vec3<f32> {
    let k = glass_kind(l);
    let dm = glass_open(p, k);
    var d = dm;
    var high = false;
    if k != 2 {
        let r = glass_rose_at(k);
        let dr = length(p - r.xy) - r.z;
        if dr < d {
            d = dr;
            high = true;
        }
    }
    if d < 0.0 {
        var pc: glass_Piece;
        if high {
            let r = glass_rose_at(k);
            pc = glass_rose(p - r.xy, r.z, 0.0);
        } else {
            pc = glass_window(p, k);
        }
        var c = glass_glaze(p, pc, d, sky, l, px);
        if !high {
            c *= 1.0 - 0.94 * glass_bars(p, k, px);
        }
        // A heavy came all round the opening.
        c = mix(vec3<f32>(0.0025, 0.0028, 0.004), c, smoothstep(0.004, 0.014, -d));
        return c;
    }
    return glass_stone(p, d, sky, l);
}

fn glass_floor(at: vec3<f32>, rd: vec3<f32>, sky: glass_Sky, l: LayerParams) -> vec3<f32> {
    let q = vec2<f32>(at.x, at.z);
    let cell = floor(q / 0.55);
    let f = q / 0.55 - cell;
    let joint = min(min(f.x, 1.0 - f.x), min(f.y, 1.0 - f.y)) * 0.55;
    let j = smoothstep(0.002, 0.011, joint);
    let rn = rand2(vec2<i32>(cell));
    let tooth = fbm(q * 7.0, 4);
    let alb = (0.5 + 0.9 * tooth * tooth + 0.3 * rn) * (0.3 + 0.7 * j);
    // The coloured patches the window throws.
    let w = at.xy - sky.dir.xy * (at.z / sky.dir.z);
    let wob = (vec2<f32>(noise2(q * 9.0), noise2(q * 9.0 + 5.0)) - 0.5) * 0.05;
    let thrown = glass_lamp(w + wob, l);
    var c = thrown * sky.col * alb * 0.22 * exp(-at.z * 0.18);
    // Polished: it mirrors the window, broken at every slab.
    let tilt = (vec2<f32>(noise2(q * 3.0), noise2(q * 3.0 + 9.0)) - 0.5) * 0.06 + (rn - 0.5) * 0.015;
    let up = vec3<f32>(rd.x + tilt.x, -rd.y, rd.z + tilt.y);
    let t = -at.z / min(up.z, -0.05);
    let hit = at.xy + up.xy * t;
    let refl = glass_lamp(hit, l) + glass_lamp(hit + vec2<f32>(0.0, 0.12), l);
    let fres = 0.06 + 0.5 * pow(1.0 - sat(-rd.y), 6.0);
    c += refl * sky.col * fres * 0.22 * j * (0.55 + 0.8 * tooth);
    c += vec3<f32>(0.0018, 0.002, 0.003) * alb + sky.front * alb * 0.05 * exp(-abs(at.z - 0.6));
    if i32(l.knobs.y + 0.5) == 2 {
        let near = abs(abs(at.x) - 1.1);
        c += sky.front * alb * 0.16 * exp(-near * near * 2.0 - (at.z - 0.65) * (at.z - 0.65) * 2.0) * (0.92 + 0.16 * noise1(l.time * 5.0));
    }
    return c;
}

// --- the foreground --- //

// One of the nave's arches: clustered shafts that run up past their capitals into the ribs. `a` half its opening.
fn glass_nave(eye: vec3<f32>, rd: vec3<f32>, z: f32, a: f32, sp: f32, sky: glass_Sky, l: LayerParams, dim: f32) -> vec4<f32> {
    let t = (z - eye.z) / min(rd.z, -0.05);
    let p = eye.xy + rd.xy * t;
    if p.y < 0.0 {
        return vec4<f32>(0.0);
    }
    let soft = 0.004 + 0.004 * z;
    let base = 0.05 * smoothstep(0.42, 0.3, p.y) + 0.05 * smoothstep(0.07, 0.0, abs(p.y - sp));
    let d = glass_arch(p, a, -1.0, sp, 0.75) + base;
    let cover = smoothstep(-soft, soft, d);
    if cover <= 0.0 {
        return vec4<f32>(0.0);
    }
    let toward = select(vec2<f32>(-sign(p.x), 0.0), normalize(vec2<f32>(-sign(p.x) * (abs(p.x) + a * 0.5), -(p.y - sp))), p.y > sp);
    // Shafts of three sizes, side by side.
    var u = 0.0;
    var gap = 1.0;
    if d < 0.13 {
        u = d / 0.13 * 2.0 - 1.0;
    } else if d < 0.2 {
        u = (d - 0.13) / 0.07 * 2.0 - 1.0;
        gap = 0.8;
    } else if d < 0.42 {
        u = (d - 0.2) / 0.22 * 2.0 - 1.0;
    } else {
        u = fract((d - 0.42) / 0.1) * 2.0 - 1.0;
        gap = 0.7;
    }
    u = clamp(u, -1.0, 1.0);
    let nz = sqrt(max(1.0 - u * u, 0.0));
    let side = -u;             // > 0 looks into the opening, at the window
    let tooth = fbm(p * 15.0 + z, 3);
    let alb = 0.5 + 1.0 * tooth * tooth;
    let grain = (noise2(p * 60.0) - 0.5) * 0.25;
    let glow = glass_lamp(vec2<f32>(clamp(p.x, -0.6, 0.6) * 0.8, clamp(p.y, 0.7, 2.3)), l) * 0.7
        + glass_lamp(vec2<f32>(clamp(p.x, -0.3, 0.3), 1.4), l) * 0.5;
    var hot = glow;
    if glass_kind(l) != 2 && p.y > 2.8 {
        let r = glass_rose_at(0);
        hot = mix(glow, glass_lamp(r.xy + normalize(p - r.xy) * r.z * 0.5, l) + glass_lamp(r.xy + normalize(p - r.xy) * r.z * 0.8, l) * 0.7, smoothstep(2.8, 4.0, p.y));
    }
    let rim = pow(sat(side + grain), 2.2);
    var c = vec3<f32>(0.0022, 0.0026, 0.004) * (0.2 + nz);
    c += hot * sky.col * rim * exp(-d * 3.2) * 0.75;
    let pos = vec3<f32>(p.x, p.y, z + nz * 0.08);
    c += glass_thrown(pos, l) * sky.col * glass_throw_gain(l) * sat(nz * 0.8 + u * 0.3 * sign(p.x) + grain) * 0.95;
    c += sky.front * 0.05 * nz * exp(-p.y * 0.7);
    c *= alb * gap * (0.3 + 0.7 * smoothstep(0.0, 0.35, nz));
    // Courses, and the shadow under each capital.
    let course = abs(fract(p.y / 0.62 + 0.3) - 0.5);
    c *= select(1.0, 0.45 + 0.55 * smoothstep(0.0, 0.012, 0.5 - course), p.y < sp - 0.1);
    c *= 1.0 - 0.6 * smoothstep(0.12, 0.03, abs(p.y - sp + 0.12)) * step(p.y, sp - 0.04);
    return vec4<f32>(c * dim, cover);
}

// Candle flames on an iron stand near the wall, drawn where they land on screen.
fn glass_candles(p: vec2<f32>, cam: glass_Cam, l: LayerParams) -> vec4<f32> {
    var c = vec3<f32>(0.0);
    var cover = 0.0;
    for (var i = 0; i < 18; i++) {
        let fi = f32(i);
        let r = rand23(vec2<i32>(i * 17 + 3, 29));
        let side = select(-1.0, 1.0, i % 2 == 0);
        let x = side * (0.66 + 0.95 * r.x);
        let z = 0.25 + 0.8 * r.y;
        let y = 0.22 + 0.28 * r.z;
        let s = project(vec3<f32>(x, y, z), cam.eye, cam.look, 0.0, cam.lens);
        if s.z < 0.2 {
            continue;
        }
        let k = cam.lens / s.z;
        let q = (p - s.xy) / k;
        if abs(q.x) > 0.3 || q.y > 0.3 || q.y < -0.5 {
            continue;
        }
        // Iron stem and saucer, a stub of wax on top.
        let stem = glass_box(q + vec2<f32>(0.0, y * 0.5 + 0.05), vec2<f32>(0.0045, y * 0.5 - 0.05));
        let dish = glass_box(q + vec2<f32>(0.0, 0.095), vec2<f32>(0.036, 0.006));
        let foot = glass_box(q + vec2<f32>(0.0, y - 0.008), vec2<f32>(0.04, 0.008));
        if min(stem, min(dish, foot)) < 0.0 {
            c = vec3<f32>(0.006, 0.004, 0.004) + vec3<f32>(0.16, 0.06, 0.015) * exp((q.y + 0.09) * 14.0);
            cover = 1.0;
        }
        let wax = glass_box(q + vec2<f32>(0.0, 0.045), vec2<f32>(0.017, 0.045));
        if wax < 0.0 {
            let lit = 0.12 + 0.9 * exp(q.y * 26.0);
            c = vec3<f32>(0.75, 0.4, 0.15) * lit * (0.45 + 0.55 * (1.0 - abs(q.x) / 0.017));
            cover = 1.0;
        }
        let sway = (noise1(l.time * 3.0 + fi * 7.3) - 0.5) * 0.012 * (1.0 + 2.0 * l.beat);
        let flame = vec2<f32>(q.x - sway * sat(q.y / 0.08), q.y - 0.04);
        let fh = 0.036 * (0.85 + 0.3 * noise1(l.time * 6.0 + fi * 3.0) + 0.3 * l.bass);
        let body = length(flame * vec2<f32>(1.0 + 1.4 * sat(flame.y / fh), 0.55 * 0.042 / fh)) - 0.013;
        c += vec3<f32>(9.0, 4.2, 1.1) * smoothstep(0.004, -0.004, body);
        cover = max(cover, smoothstep(0.004, -0.004, body));
        c += vec3<f32>(1.0, 0.42, 0.1) * 0.12 * exp(-length(q - vec2<f32>(0.0, 0.04)) * 28.0);
    }
    return vec4<f32>(c, cover);
}

fn glass_box(p: vec2<f32>, b: vec2<f32>) -> f32 {
    let d = abs(p) - b;
    return length(max(d, vec2<f32>(0.0))) + min(max(d.x, d.y), 0.0);
}

// --- words --- //

fn glass_cov(uv: vec2<f32>) -> f32 {
    return words_at(uv).a;
}

// The cuts in a letter's glass: long slanting ones, never upright (an upright lead turns an m into r and n).
// x = distance to the nearest, y and z = numbers for the piece.
fn glass_cuts(q: vec2<f32>) -> vec3<f32> {
    let t = q.y + q.x * 0.34 + 0.10 * sin(q.x * 1.7 + 0.6);
    let i = floor(t);
    let at = 0.5 + 0.22 * (rand1(i * 3.7) - 0.5);
    let f = t - i - at;
    let n = i + step(0.0, f);
    let cell = vec2<i32>(i32(n), 5);
    return vec3<f32>(abs(f) * 0.93, rand2(cell), rand2(cell + 9));
}

// Letters of milky glass, each cut from a few pieces, held in deep lead and hung a little off the wall with the light
// behind them. Lays them over `c`.
fn glass_letters(c0: vec3<f32>, uv: vec2<f32>, sky: glass_Sky, l: LayerParams) -> vec3<f32> {
    var c = c0;
    let asp = aspect();
    let one = vec2<f32>(1.0 / asp, 1.0);
    let gilt = l.knobs.w > 0.5;
    let near = words_lod(uv, 4.0).a;
    let around = words_lod(uv, 5.5).a;
    let shade = words_lod(uv + vec2<f32>(0.02, -0.045) * one, 4.6).a;
    // Their own light on the stone behind, and the stone's shade right under them.
    c *= 1.0 - 0.45 * smoothstep(0.0, 0.35, around);
    if near + around + shade < 0.002 {
        return c;
    }
    c += (c0 * 2.2 + vec3<f32>(0.022, 0.021, 0.019)) * shade;
    let w = words_at(uv);
    let a = glass_on(w.a);
    let big = select(1.0, 1.35, glass_tab(2, 72).y > 0.5);
    let r1 = 0.0088 * big;
    var ring = a;
    var half = a;
    var inner = 1.0;
    var lift = vec2<f32>(0.0);
    for (var i = 0; i < 14; i++) {
        let an = f32(i) * TAU / 14.0 + 0.13;
        let e = vec2<f32>(cos(an), sin(an));
        ring = max(ring, glass_on(glass_cov(uv + e * one * r1)));
        half = max(half, glass_on(glass_cov(uv + e * one * r1 * 0.5)));
        let s = glass_on(glass_cov(uv + e * one * 0.005 * big));
        inner = min(inner, s);
        lift += e * s;
    }
    // The depth of the lead, seen from a little above.
    var side = 0.0;
    for (var i = 1; i <= 6; i++) {
        let o = vec2<f32>(0.0007, -0.0021) * f32(i) * big;
        for (var j = 0; j < 9; j++) {
            let an = f32(j) * TAU / 9.0 + 0.4;
            side = max(side, glass_on(glass_cov(uv + (o + vec2<f32>(cos(an), sin(an)) * r1 * 0.85) * one)));
        }
    }
    let p = uv * vec2<f32>(asp, 1.0);
    var came = vec3<f32>(0.004, 0.0046, 0.0062);
    var shine = vec3<f32>(0.10, 0.115, 0.14) + sky.front * 0.5 + c0 * 0.8;
    if gilt {
        came = vec3<f32>(0.10, 0.058, 0.016);
        shine = vec3<f32>(1.0, 0.64, 0.24);
    }
    if side > 0.001 {
        c = mix(c, came * 0.35 + c0 * 0.12, side);
    }
    let cut = glass_cuts(p * select(9.0, 7.0, glass_tab(2, 72).y > 0.5));
    if ring > 0.001 {
        // Round backed lead: a lit upper shoulder, hammer marks, a dull lower one.
        let up = dot(lift / max(length(lift), 0.001), vec2<f32>(0.35, 0.94));
        let crown = 4.0 * half * (1.0 - half) + sat(ring - half) * 0.5;
        let mark = 0.35 + 1.1 * noise2(p * 85.0);
        var metal = came + shine * crown * sat(0.25 + 0.75 * up) * mark * select(0.55, 0.8, gilt);
        // Solder where a cut in the glass runs into it.
        let blob = smoothstep(0.075, 0.03, cut.x);
        metal += shine * blob * (0.25 + 0.5 * sat(up)) * 0.55;
        c = mix(c, metal, ring);
    }
    if a > 0.001 {
        let pale = smoothstep(0.5, 0.95, min(w.r, min(w.g, w.b)));
        // White, cream and ice, piece by piece.
        var glass = mix(vec3<f32>(1.0, 0.97, 0.92), vec3<f32>(1.0, 0.89, 0.72), step(0.72, cut.y));
        glass = mix(glass, mix(vec3<f32>(0.9, 0.97, 1.0), lamp(0), 0.12), step(cut.y, 0.3));
        if pale < 0.999 {
            let t = vivid(w.rgb, 1.5);
            glass = mix(mix(t / max(max(t.r, t.g), max(t.b, 0.05)), vec3<f32>(1.0), 0.2), glass, pale);
        }
        // Milk drawn through it, and the lamp of the sky behind.
        let warp = fbm(p * 6.0, 3);
        let flow = fbm(vec2<f32>(p.x * 7.0 + p.y * 4.0 + warp * 3.0, p.y * 24.0 - p.x * 9.0) + cut.z * 30.0, 3);
        var t = 0.72 + 0.56 * flow;
        t *= 0.9 + 0.2 * cut.y;
        let gl = 1.0 - inner;
        let n = -lift / max(length(lift), 0.001);
        let facing = dot(n, vec2<f32>(-0.45, -0.89));
        t *= 1.0 - 0.26 * gl + gl * facing * 0.34;
        let sweep = exp(-pow((fract(l.pace.y / 8.0) * 3.0 - 0.6 - uv.x - uv.y * 0.3) * 5.0, 2.0));
        var face = glass * t * select(2.1, 2.5, glass_tab(2, 72).y > 0.5) * (1.0 + 0.1 * l.beat + 0.3 * sweep);
        face += vec3<f32>(1.2) * gl * pow(sat(facing), 6.0);
        // The leads that join the pieces.
        let lw = select(0.013, 0.012, glass_tab(2, 72).y > 0.5);
        let line = smoothstep(lw + 0.008, lw, cut.x);
        let ridge = smoothstep(lw * 0.6, 0.0, abs(cut.x - lw * 0.35));
        face = mix(face, came + shine * ridge * 0.35 + face * 0.05, line * 0.9);
        c = mix(c, face, a);
    }
    return c;
}

// A word comes on like a lamp: solid at once.
fn glass_on(a: f32) -> f32 {
    return smoothstep(0.1, 0.62, a);
}

@fragment
fn fs_glass(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let k = glass_kind(l);
    let cam = glass_camera(l);
    let sky = glass_sky(l);
    let p = centred(v.uv);
    let rd = ray(p, cam.eye, cam.look, 0.0, cam.lens);
    let tw = -cam.eye.z / min(rd.z, -0.05);
    var tf = 1e9;
    if rd.y < 0.0 {
        tf = -cam.eye.y / rd.y;
    }
    let px = pixel() * cam.h;
    var c: vec3<f32>;
    var depth = tw;
    if tf < tw {
        depth = tf;
        c = glass_floor(cam.eye + rd * tf, rd, sky, l);
    } else {
        let hit = cam.eye + rd * tw;
        c = glass_wall(hit.xy, sky, l, px * 0.7);
    }
    // Dusty light in the air, and motes turning in it.
    var air = glass_air_at(v.uv);
    // Less of it over the glass itself, which would turn milky.
    if tf >= tw {
        let hit = cam.eye + rd * tw;
        air *= 1.0 - 0.6 * smoothstep(0.02, -0.05, glass_holes(hit.xy, k));
    }
    let soft_words = smoothstep(0.0, 0.25, words_lod(v.uv - cam.words, 5.0).a);
    c += air * (1.0 - 0.6 * soft_words);
    let lum = luma(air);
    let dust = motes(p, l.time * 0.6, 24.0, 0.055, 0.22) + motes(p + 3.7, l.time * 0.4, 11.0, 0.06, 0.12) * 0.7;
    c += air * dust * 16.0 * (1.0 - 0.8 * soft_words) + vec3<f32>(0.01) * dust * lum;
    if cam.rose > 0.5 {
        // Full sun behind the rose: its rays spill past the tracery.
        let r = glass_rose_at(k);
        let at = project(vec3<f32>(r.x, r.y, 0.0), cam.eye, cam.look, 0.0, cam.lens);
        let rad = r.z * cam.lens / at.z;
        let d = p - at.xy - vec2<f32>(0.02, 0.03);
        let dist = length(d) / rad;
        let an = atan2(d.y, d.x);
        let ray_n = noise2(vec2<f32>(an * 9.0 + l.time * 0.11, 3.0)) * noise2(vec2<f32>(an * 23.0 - l.time * 0.07, 9.0));
        let beams = smoothstep(0.2, 0.7, ray_n) * smoothstep(0.6, 1.3, dist) * exp(-(dist - 1.0) * 1.5);
        let flare = exp(-dist * dist * 1.1) * 0.05;
        let tint = mix(wheel(an / TAU * 2.0 + 0.1), vec3<f32>(1.0), 0.4);
        c += sky.col * tint * (beams * 0.2 + flare * 0.6) * (0.8 + 0.35 * l.beat) * glass_full(l) * (1.0 - 0.8 * soft_words);
    }
    // The nave's arches in front of it, one behind the other.
    let far_arch = glass_nave(cam.eye, rd, 0.75, cam.nave, 3.1, sky, l, 1.0);
    c = mix(c, far_arch.rgb + air * 0.6, far_arch.a);
    let near_arch = glass_nave(cam.eye, rd, 2.3, cam.nave * 0.86, 2.9, sky, l, 0.55);
    c = mix(c, near_arch.rgb + air * 0.35, near_arch.a);
    if i32(l.knobs.y + 0.5) == 2 {
        let cd = glass_candles(p, cam, l);
        c = c * (1.0 - cd.a) + cd.rgb;
    }
    // Deepen the corners towards black.
    c = max(c - vec3<f32>(0.0004), vec3<f32>(0.0));
    let wuv = v.uv - cam.words;
    c = glass_letters(c, wuv, sky, l);
    return vec4<f32>(c, 1.0);
}
