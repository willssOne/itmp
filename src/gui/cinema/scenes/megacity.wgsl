// Megacity: a rain-soaked future metropolis with the words as light signs. Everything is prefixed megacity_.
// Metres; the city is a grid of blocks, every block one tower of two stacked boxes, with an avenue along z.
// Options: knobs.x weather (rain, clear, snow), .y city light (cover, orange, teal, red), .z camera (changing, high, street).

const MEGACITY_CELL: f32 = 64.0;

struct megacity_Set {
    eye: vec3<f32>,
    look: vec3<f32>,
    lens: f32,
    side: f32,
    kind: i32,        // 0 rooftop, 1 high above, 2 street
    screen: vec4<f32>, // the great screen: middle x, y, z in the world, half its height
    base: vec3<f32>,  // where the camera began this shot
    pan: vec2<f32>,
    zoom: f32,
    big: f32,
    floor_: f32,      // height of the wet ground under the camera
}

struct megacity_Tint {
    haze: vec3<f32>,
    deep: vec3<f32>,
    lamp_: vec3<f32>,
    spark: vec3<f32>,
}

struct megacity_Hit {
    t: f32,
    n: vec3<f32>,
    cell: vec2<i32>,
    top: f32,
    half_: f32,
    mid: vec2<f32>,
    kind: i32,        // 0 nothing, 1 tower, 2 the screen
}

fn megacity_accent(other: bool) -> vec3<f32> {
    var best = vec3<f32>(1.0);
    var score = -1.0;
    for (var i = 0; i < 5; i++) {
        let c = paint(i);
        let mx = max(max(c.r, c.g), c.b);
        let mn = min(min(c.r, c.g), c.b);
        let s = (mx - mn) / (mx + 0.03) * sqrt(mx);
        if s > score { score = s; best = lamp(i); }
    }
    if !other { return best; }
    var far = best;
    var d = 0.0;
    for (var i = 0; i < 5; i++) {
        let c = lamp(i);
        let k = length(c - best) * (0.15 + sqrt(luma(paint(i))));
        if k > d { d = k; far = c; }
    }
    return far;
}

fn megacity_tint() -> megacity_Tint {
    let which = i32(b_layer[0].knobs.y + 0.5);
    var a = megacity_accent(true);
    var b = megacity_accent(false);
    if which == 1 { a = vec3<f32>(1.0, 0.36, 0.06); b = vec3<f32>(1.0, 0.72, 0.36); }
    if which == 2 { a = vec3<f32>(0.05, 0.62, 0.72); b = vec3<f32>(1.0, 0.5, 0.2); }
    if which == 3 { a = vec3<f32>(1.0, 0.06, 0.05); b = vec3<f32>(1.0, 0.45, 0.35); }
    var o: megacity_Tint;
    // The haze takes the cooler, second colour; lamps and lights the strong one.
    let cold = mix(vivid(a, 0.8), vec3<f32>(0.2, 0.42, 0.62) * luma(a) * 2.2, select(0.0, 0.3, which == 0));
    o.haze = cold * clamp(0.17 / max(luma(cold), 0.03), 0.3, 1.4);
    o.deep = a * 0.012 + vec3<f32>(0.002, 0.003, 0.005);
    o.lamp_ = mix(b, vec3<f32>(1.0, 0.86, 0.7), 0.35);
    o.spark = b;
    return o;
}

fn megacity_set() -> megacity_Set {
    let l = b_layer[0];
    let n = i32(l.cut.x + 0.5);
    let shot = n % 4;
    let cam = i32(l.knobs.z + 0.5);
    let big = smoothstep(0.1, 0.9, l.cut.w);
    let t = 60.0 * (1.0 - exp(-l.cut.y / 60.0));
    var s: megacity_Set;
    s.big = big;
    s.side = select(1.0, -1.0, (n & 1) == 1);
    s.kind = array<i32, 4>(0, 1, 2, 0)[shot];
    if cam == 1 { s.kind = 1; }
    if cam == 2 { s.kind = 2; }
    let block = f32(n) * 17.0 * MEGACITY_CELL;
    s.pan = vec2<f32>(0.0);
    s.zoom = 1.0;
    let fit = min(1.0, aspect() / 1.78);
    if s.kind == 0 {
        s.base = vec3<f32>(-6.0 * s.side, 148.0, block);
        s.look = vec3<f32>(0.02 * s.side, 0.02, 1.0);
        s.lens = 1.2;
        s.eye = s.base + vec3<f32>(s.side * (t * 0.35 - 3.0), 0.0, 0.0);
        s.screen = vec4<f32>(s.side * 176.0 * fit, 176.0, 400.0, 92.0);
        s.floor_ = 145.6;
    } else if s.kind == 1 {
        s.base = vec3<f32>(-20.0 * s.side, 405.0, block);
        s.look = vec3<f32>(0.05 * s.side, -0.3, 1.0);
        s.lens = 1.15;
        s.eye = s.base + vec3<f32>(s.side * t * 1.5, -t * 0.5, t * mix(5.0, 11.0, big));
        s.screen = vec4<f32>(s.side * 250.0 * fit, 235.0, 540.0, 120.0);
        s.floor_ = 0.0;
    } else {
        s.base = vec3<f32>(-16.0 * s.side, 9.0, block);
        s.look = vec3<f32>(0.03 * s.side, 0.17, 1.0);
        s.lens = 1.0;
        s.eye = s.base + vec3<f32>(0.0, t * 0.1, t * mix(1.6, 4.0, big));
        s.screen = vec4<f32>(s.side * 128.0 * fit, 100.0, 270.0, 68.0);
        s.floor_ = 0.0;
    }
    // Seen along +z, the picture's right is -x.
    s.screen.x = -s.screen.x;
    s.look.x = -s.look.x;
    s.screen.z += block;
    // No words: closer to the great screen.
    let alone = smoothstep(0.3, 1.0, l.focus) * (1.0 - l.extra.z) * (1.0 - l.extra.y);
    let e = alone * alone * (3.0 - 2.0 * alone);
    s.zoom = 1.0 + 0.3 * e;
    let q = project(s.screen.xyz, s.eye, s.eye + s.look, 0.0, s.lens);
    s.pan = q.xy * 0.45 * e;
    return s;
}

// The tower on a block: half its width, height of the lower box, height of the upper one, and what it's like.
fn megacity_tower(c: vec2<i32>, s: megacity_Set) -> vec4<f32> {
    if c.x == 0 || c.x == -1 { return vec4<f32>(0.0); }
    let r = rand23(c);
    var h = 70.0 + 190.0 * r.x * r.x + 330.0 * step(0.86, r.y) * r.z;
    let m = (vec2<f32>(c) + 0.5) * MEGACITY_CELL;
    // Nothing tall between the camera and the great screen.
    let v = m - s.base.xz;
    let w = s.screen.xz - s.base.xz;
    if v.y < w.y + 70.0 && v.y > -40.0 {
        let off = abs(v.x - w.x * clamp(v.y / w.y, 0.0, 1.0));
        if off < 40.0 + (s.screen.w + 22.0) * clamp(v.y / w.y, 0.0, 1.0) {
            h = min(h, max(select(s.base.y - 40.0, 26.0, s.kind == 2) * 0.75, 8.0) * (0.6 + 0.4 * r.x));
            if s.kind == 1 { h = min(h, 105.0 * (0.5 + 0.5 * r.x)); }
        }
    }
    // Towers next to a rooftop camera would fill the frame.
    if s.kind == 0 && abs(v.x) < 90.0 && v.y < 60.0 { h = min(h, 120.0); }
    return vec4<f32>(20.0 + 9.0 * r.y, h * (0.45 + 0.4 * r.z), h, r.z);
}

fn megacity_box(ro: vec3<f32>, inv: vec3<f32>, m: vec2<f32>, h: vec2<f32>, y0: f32, y1: f32) -> vec2<f32> {
    let c = vec3<f32>(m.x, (y0 + y1) * 0.5, m.y);
    let n = inv * (ro - c);
    let k = abs(inv) * vec3<f32>(h.x, (y1 - y0) * 0.5, h.y);
    let t1 = -n - k;
    let t2 = -n + k;
    return vec2<f32>(max(max(t1.x, t1.y), t1.z), min(min(t2.x, t2.y), t2.z));
}

fn megacity_trace(ro: vec3<f32>, rd: vec3<f32>, s: megacity_Set, steps: i32) -> megacity_Hit {
    var o: megacity_Hit;
    o.t = 1e5;
    let inv = 1.0 / (rd + vec3<f32>(1e-5));
    // The great screen first.
    let sc = megacity_box(ro, inv, s.screen.xz + vec2<f32>(0.0, 12.0), vec2<f32>(s.screen.w * 1.06, 12.0), 0.0, s.screen.y + s.screen.w * 1.06);
    if sc.x < sc.y && sc.x > 0.0 { o.t = sc.x; o.kind = 2; }
    var c = vec2<i32>(floor(ro.xz / MEGACITY_CELL));
    let way = vec2<i32>(sign(rd.xz));
    let d = abs(inv.xz) * MEGACITY_CELL;
    var next = (select(ro.xz / MEGACITY_CELL - floor(ro.xz / MEGACITY_CELL), 1.0 - ro.xz / MEGACITY_CELL + floor(ro.xz / MEGACITY_CELL), rd.xz > vec2<f32>(0.0))) * d;
    var t = 0.0;
    for (var i = 0; i < 52; i++) {
        if i >= steps || t > o.t { break; }
        let y = ro.y + rd.y * t;
        if (rd.y > 0.0 && y > 600.0) { break; }
        let b = megacity_tower(c, s);
        if b.z > 0.0 && min(y, ro.y + rd.y * min(next.x, next.y)) < b.z {
            let m = (vec2<f32>(c) + 0.5) * MEGACITY_CELL;
            let lo = megacity_box(ro, inv, m, vec2<f32>(b.x), 0.0, b.y);
            // Two setbacks: a middle part and a slimmer head, each off to its own side.
            let y2 = mix(b.y, b.z, 0.62);
            let off = (vec2<f32>(b.w, fract(b.w * 7.3)) - 0.5) * b.x * 0.3;
            let hi = megacity_box(ro, inv, m + off, vec2<f32>(b.x * 0.76), b.y, y2);
            let head = megacity_box(ro, inv, m + off * 1.6, vec2<f32>(b.x * 0.48), y2, b.z);
            if head.x < head.y && head.x > 0.0 && head.x < o.t { o.t = head.x; o.kind = 1; o.cell = c; o.top = b.z; o.half_ = b.x * 0.48; o.mid = m + off * 1.6; }
            if lo.x < lo.y && lo.x > 0.0 && lo.x < o.t { o.t = lo.x; o.kind = 1; o.cell = c; o.top = b.y; o.half_ = b.x; o.mid = m; }
            if hi.x < hi.y && hi.x > 0.0 && hi.x < o.t { o.t = hi.x; o.kind = 1; o.cell = c; o.top = y2; o.half_ = b.x * 0.76; o.mid = m + off; }
            if o.kind == 1 && o.cell.x == c.x && o.cell.y == c.y { break; }
        }
        if next.x < next.y { t = next.x; next.x += d.x; c.x += way.x; } else { t = next.y; next.y += d.y; c.y += way.y; }
    }
    if o.kind == 1 {
        let p = ro + rd * o.t;
        let q = abs(p.xz - o.mid) / o.half_;
        if p.y > o.top - 0.05 { o.n = vec3<f32>(0.0, 1.0, 0.0); }
        else if q.x > q.y { o.n = vec3<f32>(sign(p.x - o.mid.x), 0.0, 0.0); }
        else { o.n = vec3<f32>(0.0, 0.0, sign(p.z - o.mid.y)); }
    }
    return o;
}

// The picture on the great screen as an array of lamps.
fn megacity_screen(u: vec2<f32>, fp: f32) -> vec3<f32> {
    let l = b_layer[0];
    let n = 132.0;
    var at = u;
    // A torn row now and then, on the snare.
    let row = floor(u.y * 24.0);
    at.x += (rand2(vec2<i32>(i32(row), i32(l.hit.x))) - 0.5) * 0.09 * l.hit.w * step(0.8, rand2(vec2<i32>(i32(row) + 9, i32(l.hit.x))));
    let g = at * n;
    let near = smoothstep(0.55, 0.2, fp * n);
    let c = mix(image_at(at), quick_image((floor(g) + 0.5) / n), near);
    let f = fract(g) - 0.5;
    let dot_ = smoothstep(0.5, 0.24, length(f));
    // Panels, and a slow bright bar like a camera sees on a screen.
    let pg = fract(u * vec2<f32>(8.0, 8.0));
    let seam = smoothstep(0.0, 0.012 + fp * 8.0, min(min(pg.x, 1.0 - pg.x), min(pg.y, 1.0 - pg.y)));
    let gain = 0.62 / clamp(luma(soft_at(vec2<f32>(0.5))), 0.12, 0.6);
    let bar = 1.0 + 0.16 * smoothstep(0.12, 0.0, abs(fract(u.y + l.time * 0.09) - 0.5));
    return (c * gain + 0.012) * mix(1.0, dot_ * 2.1, near) * (0.75 + 0.25 * seam) * bar * (1.0 + 0.25 * l.beat);
}

fn megacity_glow() -> vec3<f32> {
    let m = (soft_at(vec2<f32>(0.5)) + soft_at(vec2<f32>(0.3, 0.35)) + soft_at(vec2<f32>(0.7, 0.65))) / 3.0;
    return m * 0.55 / clamp(luma(m), 0.07, 0.6);
}

fn megacity_wall(p: vec3<f32>, h: megacity_Hit, rd: vec3<f32>, fp: f32, s: megacity_Set, k: megacity_Tint) -> vec3<f32> {
    let l = b_layer[0];
    let r = rand23(h.cell + vec2<i32>(77, 13));
    let up = h.n.y > 0.5;
    var c = vec3<f32>(0.0);
    // Light of the great screen and of the streets on concrete.
    let to = s.screen.xyz - p;
    let d2 = dot(to, to);
    let fall = max(dot(h.n, to) / sqrt(d2), 0.0) * s.screen.w * s.screen.w * 0.9 / (d2 + 3000.0) * step(p.z, s.screen.z);
    let concrete = 0.05 + 0.05 * noise2(vec2<f32>(p.x + p.z, p.y * 0.15) * 0.2);
    c += megacity_glow() * fall * concrete * 9.0;
    c += k.haze * concrete * 0.9 * exp(-p.y / 45.0);
    if up {
        let e = max(abs(p.x - h.mid.x), abs(p.z - h.mid.y));
        let q = floor(p.xz / 7.0);
        let boxy = step(0.72, rand2(vec2<i32>(q)));
        c += k.haze * (0.035 + 0.04 * boxy);
        c += k.lamp_ * 0.3 * smoothstep(0.9 + fp, 0.2, abs(e - h.half_ + 1.0)) * step(0.93, r.z);
        return c;
    }
    let u = select(p.x - h.mid.x, p.z - h.mid.y, abs(h.n.x) > 0.5) + h.half_;
    let face = i32(h.n.x * 2.0 + h.n.z);
    let graze = max(abs(dot(rd, h.n)), 0.04);
    let fu = fp / graze;
    // Every tower has its own kind of windows.
    var size = vec2<f32>(3.2, 4.0);
    var glass = vec2<f32>(0.62, 0.42);
    var many = 0.16 + 0.2 * r.y;
    let style = i32(r.x * 4.0);
    // Ledges and shafts: the big shapes of the front.
    let bay = abs(fract(u / 13.0 + r.x) - 0.5) * 2.0;
    let ledge = abs(fract(p.y / (22.0 + 20.0 * r.y)) - 0.5) * 2.0;
    let blank = max(smoothstep(0.12, 0.12 - fu / 13.0 - 0.01, bay), smoothstep(0.1, 0.1 - fp / 20.0 - 0.01, ledge));
    c *= 1.0 + 0.7 * blank;
    // Piers stand out from the wall: one flank catches light, the other lies in shadow; so do the corners.
    let side_ = fract(u / 13.0 + r.x) - 0.5;
    let near_ = smoothstep(1.4, 0.5, fu);
    let lit_ = smoothstep(0.06, 0.075, abs(side_)) * smoothstep(0.1, 0.085, abs(side_)) * near_;
    let faceon = select(0.35, 1.0, abs(h.n.x) > 0.5);
    let tone_ = k.haze * 0.16 + megacity_glow() * 0.03;
    c += tone_ * faceon * (0.35 + 0.65 * exp(-p.y / 160.0)) * (0.35 + 0.5 * noise2(vec2<f32>(u * 0.7, p.y * 0.06)));
    c += tone_ * lit_ * select(0.0, 1.3, side_ > 0.0);
    c *= 1.0 - 0.8 * lit_ * select(1.0, 0.0, side_ > 0.0);
    c += tone_ * 2.0 * smoothstep(1.0 + fu, 0.0, min(u, 2.0 * h.half_ - u)) * min(1.0, 1.0 / fu);
    c += tone_ * 1.6 * smoothstep(1.3 + fp, 0.0, h.top - p.y) * min(1.0, 1.3 / fp);
    if style == 1 { size = vec2<f32>(5.5, 3.6); glass = vec2<f32>(0.86, 0.3); many = 0.22; }
    if style == 2 { size = vec2<f32>(4.6, 3.0); glass = vec2<f32>(0.2, 0.55); many = 0.62; }
    if style == 3 { size = vec2<f32>(2.4, 6.4); glass = vec2<f32>(0.4, 0.7); many = 0.07; }
    size *= 0.6;
    let g = vec2<f32>(u, p.y) / size;
    let id = vec2<i32>(floor(g)) + h.cell * vec2<i32>(131, 57) + face * 1009;
    let w = rand23(id);
    let zone = rand2(vec2<i32>(id.x / 4, id.y / 7) + 501);
    let floor_ = rand2(vec2<i32>(h.cell.x * 31 + face, id.y));
    var on = step(1.0 - many * (0.35 + 1.3 * zone), w.x);
    on = max(on, step(0.93, floor_) * step(0.15, w.x));
    if style == 2 { on = step(1.0 - many, rand2(vec2<i32>(id.x, id.y / 9))) * (0.4 + 0.6 * w.y); }
    let f = abs(fract(g) - 0.5) * 2.0;
    let soft = vec2<f32>(fu, fp) / size * 1.6 + 0.04;
    let pane = smoothstep(glass + soft, glass - soft, f);
    let share = glass.x * glass.y;
    let blur = smoothstep(0.35, 1.1, max(fu / size.x, fp / size.y));
    let see = mix(on * pane.x * pane.y, mix(on, many, smoothstep(0.8, 2.5, fu / size.x)) * share * 1.2, blur);
    let warm = mix(vec3<f32>(1.0, 0.74, 0.46), vec3<f32>(0.72, 0.88, 1.0), step(0.55, w.z + 0.35 * (r.z - 0.5)));
    var hue = mix(warm, k.lamp_, 0.45);
    if style == 2 { hue = mix(vec3<f32>(0.75, 0.9, 1.0), k.haze / max(luma(k.haze), 0.05) * 0.5, 0.35); }
    // The hook: light runs through the city on the beat.
    let dist = length(p - s.eye);
    let wave = pow(0.5 + 0.5 * cos(TAU * (l.pace.y - dist / 700.0)), 4.0);
    let pulse = 0.85 + 0.35 * l.beat + s.big * (1.9 * wave - 0.2);
    // Mullions, blinds half down, a lamp nearer the ceiling.
    let fine = smoothstep(0.5, 0.15, max(fu, fp));
    let in_ = fract(g);
    let pane_ = mix(1.0, (0.45 + 0.9 * in_.y) * smoothstep(0.03, 0.06, abs(in_.x - 0.5)) * (0.5 + 0.5 * step(in_.y, 0.35 + w.z)), fine);
    c += hue * see * pane_ * 1.25 * (1.0 - blank) * (0.3 + 2.4 * w.y * w.y * w.y) * pulse;
    // Strips of light up the corners and along the crown, played by the music.
    if r.z > 0.93 {
        let col = select(k.spark, k.lamp_, r.y > 0.5);
        let e = min(u, 2.0 * h.half_ - u);
        let level = band(fract(r.x * 7.0)) * 0.9 + 0.35;
        let run = smoothstep(level + 0.04, level, p.y / h.top);
        c += col * smoothstep(0.6 + fu, 0.2, abs(e - 1.3)) * min(1.0, 0.6 / fu) * (0.12 + 1.5 * run) * (0.7 + 0.8 * s.big);
        c += col * smoothstep(0.8 + fp, 0.2, abs(h.top - p.y - 1.4)) * min(1.0, 0.8 / fp) * 0.8;
    }
    // A few big adverts in the cover's colours.
    if r.y > 0.84 && style != 2 {
        let a = (vec2<f32>(u, h.top - p.y) - vec2<f32>(h.half_ * (0.5 + r.z), 36.0)) / vec2<f32>(h.half_ * 0.27, 25.0);
        let e = max(abs(a.x), abs(a.y));
        if e < 1.0 {
            let scroll = fract(r.z * 5.0 + l.time * 0.01);
            let art = soft_at(vec2<f32>(0.5 + a.x * 0.22 + scroll, 0.5 - a.y * 0.3));
            let lines = 0.7 + 0.3 * step(0.5, fract(p.y * 0.8)) * step(fp, 0.5);
            c = (art * 0.7 / clamp(luma(art), 0.1, 0.5) + k.spark * 0.1) * lines * (0.7 + 0.5 * band(r.x));
        }
    }
    return c;
}

// Light hanging in wet air between the camera and `p`.
fn megacity_air(col: vec3<f32>, ro: vec3<f32>, rd: vec3<f32>, t: f32, s: megacity_Set, k: megacity_Tint) -> vec3<f32> {
    let clear = f32(i32(b_layer[0].knobs.x + 0.5) == 1);
    let dense = mix(1.0, 0.5, clear) / 640.0;
    let H = 120.0;
    let dy = rd.y * t;
    let e = select((1.0 - exp(-dy / H)) * H / dy, 1.0, abs(dy) < 0.5);
    let tau = dense * t * (0.28 + exp(-ro.y / H) * clamp(e, 0.0, 9.0));
    let f = 1.0 - exp(-tau);
    let y = ro.y + rd.y * min(t, 1400.0);
    let low = exp(-max(y, 0.0) / 95.0);
    let patch_ = 0.55 + 0.9 * noise2(vec2<f32>((ro.x + rd.x * min(t, 1600.0)) / 240.0, (ro.z + rd.z * min(t, 1600.0)) / 330.0));
    let c = mix(k.deep + k.haze * 0.1, (k.haze * 1.0 + k.lamp_ * 0.1) * patch_, low);
    return mix(col, c, f);
}

fn megacity_world(ro: vec3<f32>, rd: vec3<f32>, s: megacity_Set, k: megacity_Tint, px: f32, steps: i32) -> vec4<f32> {
    let h = megacity_trace(ro, rd, s, steps);
    var c = vec3<f32>(0.0);
    var t = h.t;
    if h.kind == 1 {
        c = megacity_wall(ro + rd * t, h, rd, px * t, s, k);
    } else if h.kind == 2 {
        let p = ro + rd * t;
        let u = vec2<f32>((s.screen.x - p.x) / s.screen.w, (s.screen.y - p.y) / s.screen.w) * 0.5 + 0.5;
        c = vec3<f32>(0.004);
        if p.z < s.screen.z + 0.1 {
            let e = min(min(u.x, 1.0 - u.x), min(u.y, 1.0 - u.y));
            c = mix(vec3<f32>(0.006), megacity_screen(u, px * t / (2.0 * s.screen.w)) * (1.0 - 0.6 * s.big), smoothstep(0.0, 0.004, e));
            if u.y > 1.04 {
                let g = vec2<f32>(p.x / 4.6, p.y / 3.0);
                let f = abs(fract(g) - 0.5) * 2.0;
                c = mix(vec3<f32>(0.8, 0.9, 1.0), k.lamp_, 0.4) * step(f.x, 0.25) * step(f.y, 0.55) * step(0.5, rand2(vec2<i32>(i32(floor(g.x)), i32(floor(g.y / 9.0)))));
            }
        }
    } else if rd.y < 0.0 {
        t = min(-ro.y / rd.y, 4000.0);
        // The streets: rivers of light far below.
        let p = ro + rd * t;
        let street = exp(-pow(abs(p.x) / 34.0, 2.0));
        c = k.lamp_ * (0.05 + 0.5 * street);
    } else {
        t = 4000.0;
        c = k.deep;
    }
    let through = megacity_air(c, ro, rd, t, s, k);
    // The screen burns through the haze.
    return vec4<f32>(mix(through, c, select(0.0, 0.55, h.kind == 2)), t);
}

// Cars in the air, in lanes along the avenue.
fn megacity_cars(p: vec2<f32>, ro: vec3<f32>, rd: vec3<f32>, depth: f32, s: megacity_Set, k: megacity_Tint) -> vec3<f32> {
    let l = b_layer[0];
    var c = vec3<f32>(0.0);
    for (var i = 0; i < 9; i++) {
        let f = f32(i);
        let out_ = f32(i & 1) * 2.0 - 1.0;
        let lane = vec2<f32>(out_ * (15.0 + 9.0 * f32((i / 2) % 3)), array<f32, 9>(62.0, 74.0, 112.0, 96.0, 168.0, 186.0, 34.0, 46.0, 232.0)[i]);
        let o = lane - ro.xy;
        let t = dot(o, rd.xy) / max(dot(rd.xy, rd.xy), 1e-5);
        if t < 25.0 || t > 1900.0 { continue; }
        let gap = 34.0 + 9.0 * f32(i % 4);
        let run = -out_ * l.time * (26.0 + 3.0 * f) - out_ * l.travel * 6.0;
        let z = ro.z + rd.z * t;
        let n = floor((z - run) / gap);
        let r = rand23(vec2<i32>(i32(n), i + 60));
        if r.x > 0.8 { continue; }
        let at = vec3<f32>(lane + (r.yz - 0.5) * vec2<f32>(5.0, 5.0), (n + 0.3 + 0.4 * r.y) * gap + run);
        let q = project(at, ro, ro + s.look, 0.0, s.lens);
        if q.z < 20.0 || q.z > depth { continue; }
        let size = max(min(0.9 / q.z, 0.008), 0.85 * pixel());
        let d = (p - q.xy) / size;
        let pair = min(length(d - vec2<f32>(0.9, 0.0)), length(d + vec2<f32>(0.9, 0.0)));
        let coming = out_ > 0.0;
        let col = select(vec3<f32>(1.0, 0.05, 0.02) * 2.4, vec3<f32>(0.85, 0.93, 1.0) * 5.0, coming);
        c += col * (exp(-pair * pair * 1.6) + 0.05 / (1.0 + dot(d, d) * 0.35)) * exp(-q.z / 900.0);
    }
    return c;
}

fn megacity_beams(p: vec2<f32>, s: megacity_Set, k: megacity_Tint) -> vec3<f32> {
    let l = b_layer[0];
    var c = 0.0;
    for (var i = 0; i < 3; i++) {
        let f = f32(i);
        let foot = s.base + vec3<f32>((f - 1.0) * 250.0 - 60.0 * s.side, 40.0 - s.base.y + 60.0 * f, 900.0);
        let q = project(foot, s.eye, s.eye + s.look, 0.0, s.lens);
        let a = 0.55 * sin(l.time * (0.11 + 0.03 * f) + f * 2.3) + 0.12 * (f - 1.0);
        let d = turn(p - q.xy, a);
        if d.y > 0.0 {
            let w = 0.004 + d.y * 0.035;
            c += exp(-d.x * d.x / (w * w)) * 0.012 / (0.02 + w) * exp(-d.y * 1.3);
        }
    }
    return mix(vec3<f32>(0.8, 0.92, 1.0), k.lamp_, 0.3) * c * (0.16 + 0.2 * l.bass);
}

fn megacity_seg(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, ra: f32, rb: f32) -> f32 {
    let q = b - a;
    let h = sat(dot(p - a, q) / dot(q, q));
    return length(p - a - q * h) - mix(ra, rb, h);
}

// Someone in a long coat, from behind; metres, feet at 0.
fn megacity_figure(p: vec2<f32>) -> f32 {
    var d = length((p - vec2<f32>(0.005, 1.665)) * vec2<f32>(1.2, 0.95)) - 0.122;
    d = min(d, megacity_seg(p, vec2<f32>(0.0, 1.45), vec2<f32>(0.0, 1.58), 0.1, 0.075));
    let x = abs(p.x);
    d = smin(d, megacity_seg(vec2<f32>(x, p.y), vec2<f32>(0.0, 1.43), vec2<f32>(0.2, 1.35), 0.09, 0.085), 0.06);
    d = min(d, megacity_seg(vec2<f32>(x, p.y), vec2<f32>(0.225, 1.33), vec2<f32>(0.245, 0.86), 0.075, 0.06));
    let y = clamp(p.y, 0.3, 1.42);
    let wide = mix(0.275, 0.2, smoothstep(0.3, 1.0, y)) + 0.045 * smoothstep(1.05, 1.4, y) + 0.012 * sin(b_layer[0].time * 1.4 + p.y * 5.0) * (1.42 - y);
    d = min(d, max(x - wide, abs(p.y - 0.86 - 0.03 * sin(p.x * 14.0 + 1.0)) - 0.54));
    d = min(d, megacity_seg(vec2<f32>(x, p.y), vec2<f32>(0.085, 0.4), vec2<f32>(0.1, 0.03), 0.07, 0.045));
    return d;
}

fn megacity_words(p: vec2<f32>, s: megacity_Set, lod: f32) -> vec4<f32> {
    let l = b_layer[0];
    // The sign comes closer all the time.
    let near = 1.0 + (0.035 + 0.02 * s.big) * (1.0 - exp(-l.cut.y / 5.0)) + 0.01 * s.big * l.beat;
    var uv = uncentred(p / near);
    let away = select(0.0, 0.33, s.side < 0.0) * (1.0 - s.big);
    uv.x -= away;
    let w = words_lod(uv, lod);
    return vec4<f32>(w.rgb, min(w.a * 1.36, 1.0) * smoothstep(0.915, 0.9, uv.y));
}

fn megacity_rain(p: vec2<f32>, t: f32) -> f32 {
    var c = 0.0;
    for (var i = 0; i < 4; i++) {
        let f = f32(i);
        let q = turn(p, 0.06 + 0.015 * f) * vec2<f32>(26.0 + 22.0 * f, 1.9 + 0.9 * f);
        let col = floor(q.x);
        let r = rand2(vec2<i32>(i32(col), i + 7));
        let y = q.y + t * (4.4 + 0.5 * f + 1.4 * r) + r * 19.0;
        let k = rand2(vec2<i32>(i32(col), i32(floor(y)) * 5 + i));
        let x = fract(q.x) - 0.5 - (k - 0.5) * 0.5;
        let fy = fract(y);
        c += step(0.72, k) * smoothstep(0.075 + 0.02 * f, 0.0, abs(x)) * smoothstep(0.0, 0.4, fy) * smoothstep(0.62, 0.5, fy) * (0.9 - 0.17 * f);
    }
    return c;
}

fn megacity_snow(p: vec2<f32>, t: f32) -> f32 {
    var c = 0.0;
    for (var i = 0; i < 5; i++) {
        let f = f32(i);
        let q = (p + vec2<f32>(0.05 * sin(t * 0.4 + f) + t * 0.03, t * (0.16 - 0.018 * f))) * (5.0 + 6.0 * f) + f * 17.3;
        let r = rand23(vec2<i32>(floor(q)) + i * 91);
        let d = length(fract(q) - 0.25 - 0.5 * r.xy);
        let w = 0.075 + 0.05 * r.z;
        c += step(0.45, r.z) * smoothstep(w, w * select(0.2, 0.75, i == 0), d) * select(0.8 - 0.1 * f, 0.22, i == 0);
    }
    return c;
}

@fragment
fn fs_megacity(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let s = megacity_set();
    let k = megacity_tint();
    let p0 = centred(v.uv);
    let p = p0 / s.zoom + s.pan;
    let weather = i32(l.knobs.x + 0.5);
    let rd = ray(p, s.eye, s.eye + s.look, 0.0, s.lens);
    let px = pixel() / s.lens / s.zoom;
    let glow = megacity_glow();
    let sc = project(s.screen.xyz, s.eye, s.eye + s.look, 0.0, s.lens);
    let sr = s.screen.w * s.lens / sc.z;
    // The wet roof or street under the camera.
    var col = vec3<f32>(0.0);
    var depth = 4000.0;
    var ground = false;
    let gt = (s.floor_ - s.eye.y) / min(rd.y, -1e-4);
    let gp = s.eye + rd * gt;
    let edge = 8.0;
    if rd.y < 0.0 && s.kind != 1 {
        ground = select(gt < 900.0 && abs(gp.x) < 64.0, gp.z - s.eye.z < edge, s.kind == 0);
    }
    if ground {
        let rough = select(1.0, 7.0, s.kind == 2);
        let g = gp.xz / rough;
        let puddle = smoothstep(0.38, 0.6, fbm(g * vec2<f32>(0.55, 0.35) + 3.0, 4));
        let calm = 1.0 / (1.0 + gt * 0.05);
        let t = l.time * 1.6;
        let rip = (vec2<f32>(noise2(g * 7.0 + t), noise2(g * 7.0 + 40.0 - t)) - 0.5) * calm * select(0.07, 0.02, weather == 1);
        let grit = (vec2<f32>(noise2(g * 60.0), noise2(g * 60.0 + 9.0)) - 0.5) * mix(0.07, 0.008, puddle) * calm;
        let n = normalize(vec3<f32>(rip.x + grit.x, 1.0, rip.y + grit.y));
        let r = reflect(rd, n);
        let back = megacity_world(gp + vec3<f32>(0.0, 0.05, 0.0), vec3<f32>(r.x, max(r.y, 0.004), r.z), s, k, px * mix(9.0, 2.5, puddle), 30);
        let q = project(s.eye + r * 400.0, s.eye, s.eye + s.look, 0.0, s.lens);
        // Smeared upright, as wet concrete does.
        var sign_ = vec4<f32>(0.0);
        for (var i = 0; i < 5; i++) { sign_ += megacity_words(q.xy + vec2<f32>(0.0, (f32(i) - 2.0) * mix(0.05, 0.012, puddle)), s, mix(5.0, 2.5, puddle)) * 0.2; }
        let fres = 0.12 + 0.88 * pow(1.0 - sat(dot(-rd, n)), 4.0);
        let refl = back.rgb + mix(vec3<f32>(1.0), k.lamp_, 0.25) * sign_.a * 0.95;
        col = refl * mix(0.3, 0.95, puddle) * mix(0.35, 1.0, fres) + k.haze * 0.012 * noise2(g * 9.0);
        if weather == 2 { col = mix(col, (k.haze * 0.5 + glow * 0.25) * (0.5 + 0.3 * noise2(g * 4.0)), (1.0 - puddle) * 0.8); }
        if s.kind == 2 {
            // Lane marks on the wet street.
            let m = smoothstep(0.25, 0.1, abs(abs(gp.x) - 13.0) - 0.05) * step(0.5, fract(gp.z / 14.0));
            col += k.lamp_ * 0.09 * m;
            col = megacity_air(col, s.eye, rd, gt, s, k);
        }
        depth = gt;
    } else {
        let w = megacity_world(s.eye, rd, s, k, px, 52);
        col = w.rgb;
        depth = w.w;
    }
    // The great screen lights the wet air around it.
    let away = max(abs(p - sc.xy) - vec2<f32>(sr), vec2<f32>(0.0));
    let da = length(away);
    if !ground { col += glow * (0.14 * exp(-da * 5.0) + 0.05 * exp(-da * 1.7)) * smoothstep(-0.02, 0.04, da + 0.02) * (0.9 + 0.3 * l.beat); }
    if !ground {
        col += megacity_beams(p, s, k) * smoothstep(300.0, 1500.0, depth);
        col += megacity_cars(p, s.eye, rd, depth, s, k);
    }
    // The sign: letters of light in dark cases on a frame, with the city dimmed behind them.
    if l.extra.y > 0.001 {
        let w = megacity_words(p, s, 0.0);
        // (the blurred words know nothing of my shift)
        let near_ = 1.0 + (0.035 + 0.02 * s.big) * (1.0 - exp(-l.cut.y / 5.0));
        let hv = uncentred(p / near_) - vec2<f32>(select(0.0, 0.33, s.side < 0.0) * (1.0 - s.big), 0.0);
        let wide = sat(luma(halo_at(hv)) * step(0.0, hv.x));
        let near = wide;
        col *= 1.0 - 0.72 * smoothstep(0.0, 0.35, wide);
        let white = mix(vec3<f32>(1.0, 0.97, 0.93), k.spark, 0.07);
        let tone = mix(white, w.rgb, 0.55 * smoothstep(0.03, 0.3, 1.0 - min(min(w.r, w.g), w.b)));
        // The case: its underside and flanks run back towards the vanishing point.
        let vp = project(s.eye + vec3<f32>(s.look.x, 0.0, 1.0) * 9000.0, s.eye, s.eye + s.look, 0.0, s.lens).xy;
        var back = 0.0;
        for (var i = 1; i <= 6; i++) { back = max(back, megacity_words(p + (p - vp) * 0.03 * f32(i) / 6.0, s, 0.0).a); }
        // Rails and struts behind the letters.
        let g = p * 34.0;
        let bar = min(abs(fract(g.y * 0.5) - 0.5) * 2.0, abs(fract((g.x + g.y) * 0.25) - 0.5) * 4.0);
        let truss = smoothstep(0.1, 0.04, bar) * smoothstep(0.25, 0.5, near);
        col = mix(col, k.haze * 0.05 + white * 0.03, truss * 0.6);
        col = mix(col, tone * 0.1 + k.spark * 0.02, back);
        let core = megacity_words(p, s, 2.2).a;
        let hot = 1.65 + 0.6 * smoothstep(0.45, 0.95, core);
        // The hook: the sign's light streams through the wet air.
        if s.big > 0.01 {
            var rays = 0.0;
            let j = jitter(v.position.xy);
            let c = vp + vec2<f32>(0.0, 0.12);
            for (var i = 0; i < 10; i++) { rays += megacity_words(c + (p - c) * (1.0 - 0.055 * (f32(i) + j)), s, 2.0).a * (1.0 - 0.08 * f32(i)); }
            col += k.spark * rays * 0.011 * s.big * (1.0 - w.a) * (0.7 + 0.8 * l.beat);
        }
        col = mix(col, tone * hot * (0.97 + 0.1 * l.beat), w.a);
        col += tone * 0.05 * wide * (1.0 - w.a) * (0.9 + 0.3 * l.beat);
    }
    // The rooftop's edge and whoever stands there.
    if s.kind == 0 {
        let z = edge - 0.6;
        let m = z / s.lens;
        let o = project(vec3<f32>(s.eye.x, s.floor_, s.eye.z + z), s.eye, s.eye + s.look, 0.0, s.lens);
        let a = (p - o.xy) * m;
        let aa = px * z;
        let world = a.x + s.eye.x - s.side * 1.9 * s.big;
        var d = abs(a.y - 0.98) - 0.03;
        d = min(d, abs(a.y - 0.55) - 0.013);
        d = min(d, max(abs((fract(world / 2.3) - 0.5) * 2.3) - 0.022, max(a.y - 0.98, -a.y)));
        d = min(d, max(a.y - 0.16, -a.y - 0.05));
        let at = s.side * 2.75 * min(1.0, aspect() / 1.78);
        let f = megacity_figure(vec2<f32>(world - at - s.base.x + s.side * 3.0, a.y));
        let words = megacity_words(p, s, 0.0).a;
        let lit = k.haze * 0.05 + glow * 0.02;
        col = mix(col, lit + glow * 0.5 * smoothstep(0.012, 0.0, abs(a.y - 1.005)), smoothstep(aa, -aa, d) * (1.0 - words));
        let rim = smoothstep(-0.03, 0.0, f) * smoothstep(0.7, 1.7, a.y);
        col = mix(col, vec3<f32>(0.002) + glow * 0.4 * rim, smoothstep(aa, -aa, f));
    }
    // Weather, lit by whatever burns behind it.
    let light = k.haze * 0.35 + glow * (0.1 + 0.7 * exp(-da * 4.0)) + halo_at(uncentred(p)) * 0.25;
    let clean = 1.0 - 0.85 * megacity_words(p, s, 1.0).a;
    if weather == 0 { col += light * megacity_rain(p0, l.time) * 0.5 * clean; }
    if weather == 2 { col += (light + 0.05) * megacity_snow(p0, l.time) * 1.1 * clean; }
    let low = words_at(v.uv);
    let back_ = low.a * smoothstep(0.9, 0.915, v.uv.y);
    col = mix(col * (1.0 - 0.7 * sat(words_lod(v.uv, 4.0).a * 1.5) * smoothstep(0.86, 0.915, v.uv.y)), mix(vec3<f32>(1.0), k.lamp_, 0.35) * 1.9, back_);
    return vec4<f32>(max(col, vec3<f32>(0.0)), 0.0);
}
