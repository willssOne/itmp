// Contact Sheet: strips of 35 mm film on a light table, every frame a different crop of the cover, marked up in grease
// pencil. Helpers are prefixed contact_. Sheet space: a strip is 1 unit (35 mm) tall, x runs along the film, y up;
// frame (0, 0) is the chosen one. fs_contact_state keeps measurements, fs_contact_sharp draws the sheet all in focus,
// fs_contact is the lens: shallow focus, motion blur, the loupe and the words.

struct ContactView {
    c: vec2<f32>,      // the sheet point in the middle of the frame
    k: f32,            // sheet units per frame height
    roll: f32,
    tilt: vec2<f32>,   // the sheet leans away along this
    sharp: f32,        // where the focus lies along the tilt
    words: vec2<f32>,  // centre of the lettering on the sheet
    wk: f32,           // sheet units per frame height for the lettering
    blank: i32,        // which film is unexposed: 0 none, 1 right of the frame, 2 left of it, 3 the whole row
    run: f32,          // frames of film gone by
    speed: f32,
    neg: bool,
    loupe: f32,
    kind: i32,
}

const contact_PITCH: f32 = 1.0857;
const contact_ROW: f32 = 1.08;

// --- measurements --- //

fn contact_st(i: i32) -> vec4<f32> {
    return flow_at(vec2<f32>((f32(i) + 0.5) / 8.0, 0.5));
}

fn contact_lum(uv: vec2<f32>) -> f32 {
    return luma(encoded(quick_image(uv)));
}

fn contact_quantile(q: f32) -> f32 {
    var lo = 0.0;
    var hi = 1.0;
    for (var it = 0; it < 8; it++) {
        let mid = 0.5 * (lo + hi);
        var n = 0.0;
        for (var j = 0; j < 14; j++) {
            for (var i = 0; i < 14; i++) {
                n += step(contact_lum((vec2<f32>(f32(i), f32(j)) + 0.5) / 14.0), mid);
            }
        }
        if n / 196.0 < q {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    return 0.5 * (lo + hi);
}

// The busiest spot of the cover near its middle, away from `a`.
fn contact_point(a: vec2<f32>) -> vec2<f32> {
    var best = vec2<f32>(0.5);
    var score = -1.0;
    for (var j = 0; j < 14; j++) {
        for (var i = 0; i < 14; i++) {
            let uv = vec2<f32>(0.18) + vec2<f32>(f32(i), f32(j)) / 13.0 * 0.64;
            if distance(uv, a) < 0.26 {
                continue;
            }
            let c = contact_lum(uv);
            let v = abs(contact_lum(uv + vec2<f32>(0.03, 0.0)) - c) + abs(contact_lum(uv - vec2<f32>(0.03, 0.0)) - c)
                + abs(contact_lum(uv + vec2<f32>(0.0, 0.03)) - c) + abs(contact_lum(uv - vec2<f32>(0.0, 0.03)) - c);
            let off = uv - vec2<f32>(0.5, 0.42);
            let s = (v + 0.04) * exp(-dot(off, off) * 9.0);
            if s > score {
                score = s;
                best = uv;
            }
        }
    }
    return best;
}

// 0 verse, 1 hook, 2 nothing sung, 3 title.
fn contact_mode() -> f32 {
    let l = b_layer[0];
    if l.extra.z > 0.5 {
        return 3.0;
    }
    if l.focus > 0.55 && l.cut.z > 50.0 {
        return 2.0;
    }
    return select(0.0, 1.0, l.cut.w > 0.5);
}

@fragment
fn fs_contact_state(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let i = i32(v.uv.x * 8.0);
    if i < 2 && contact_st(4).w > 5.0 {
        // the cover hasn't changed: keep what was measured
        return contact_st(i);
    }
    if i == 4 {
        let was = contact_st(4);
        let sig = vec3<f32>(contact_lum(vec2<f32>(0.31, 0.27)) + l.image_px.x * 0.001, contact_lum(vec2<f32>(0.62, 0.44)), contact_lum(vec2<f32>(0.45, 0.78)) + l.has_image);
        return vec4<f32>(sig, select(0.0, min(was.w + 1.0, 9.0), l.extra.x > 1.5 && distance(sig, was.xyz) < 0.004));
    }
    if i == 0 {
        let lo = contact_quantile(0.03);
        let hi = max(contact_quantile(0.965), lo + 0.12);
        return vec4<f32>(lo, contact_quantile(0.5), hi, 1.0);
    }
    if i == 1 {
        return vec4<f32>(contact_point(vec2<f32>(9.0)), contact_point(contact_st(1).xy));
    }
    if i == 2 {
        // mode, seconds and beats since this set-up began, and where the beat clock was
        let was = contact_st(2);
        let mode = contact_mode();
        let phase = fract(l.pace.y);
        if l.extra.x < 1.5 || abs(mode - was.x) > 0.5 || l.cut.y < l.extra.w * 0.75 {
            return vec4<f32>(mode, 0.0, 0.0, phase);
        }
        var d = fract(phase - was.w + 1.0);
        if d > 0.6 {
            d = 0.0;
        }
        return vec4<f32>(mode, min(was.y + l.extra.w, 90.0), min(was.z + d, 200.0), phase);
    }
    if i == 3 {
        var left = 1.0;
        var right = 0.0;
        for (var k = 0; k < 64; k++) {
            let x = (f32(k) + 0.5) / 64.0;
            for (var j = 0; j < 4; j++) {
                if textureSampleLevel(t_words, s_linear, vec2<f32>(x, 0.885 + 0.014 * f32(j)), 3.0).a > 0.16 {
                    left = min(left, x);
                    right = max(right, x);
                }
            }
        }
        return vec4<f32>(left, right, 0.0, 1.0);
    }
    return vec4<f32>(0.0);
}

fn contact_sat(c: vec3<f32>) -> vec3<f32> {
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

// --- the camera --- //

fn contact_view() -> ContactView {
    let l = b_layer[0];
    let st = contact_st(2);
    let mode = i32(st.x + 0.5);
    let shot = i32(l.cut.x);
    let age = st.y;
    let beats = st.z;
    let fit = min(1.0, aspect() / 1.62);
    let wide = max(fit, aspect() / 1.78);
    let snug = mix(0.72, 1.0, sat((aspect() - 1.0) / 0.62));
    var v: ContactView;
    v.c = vec2<f32>(0.0);
    v.k = 1.0;
    v.roll = 0.0;
    v.tilt = vec2<f32>(0.0);
    v.sharp = 0.0;
    v.words = vec2<f32>(0.0, -50.0);
    v.wk = 1.0;
    v.blank = 0;
    v.run = 0.0;
    v.speed = 0.0;
    v.loupe = 0.0;
    v.neg = mode == 1;
    v.kind = 0;
    let ease = 1.0 - exp(-age * 0.16);
    if mode == 1 {
        // the film runs: one frame every other beat, pulled down fast like in a gate
        let b = beats * 0.5;
        let u = sat(fract(b) * 3.4);
        v.run = floor(b) + u * u * (3.0 - 2.0 * u);
        v.speed = u * (1.0 - u) * 4.0;
        v.kind = 10 + shot % 2;
        if v.kind == 10 {
            v.k = 0.88 - 0.05 * ease;
            v.roll = 0.018;
        } else {
            v.k = 1.75 - 0.1 * ease;
            v.roll = -0.15;
            v.tilt = vec2<f32>(0.12, 0.1);
        }
        v.k *= 1.0 - 0.012 * l.beat;
        return v;
    }
    if mode == 2 {
        v.kind = 20 + (shot + 1) % 3;
        if v.kind == 20 {
            // the whole sheet, leaning away
            v.k = 2.75 - 0.35 * ease;
            v.roll = 0.13;
            v.tilt = vec2<f32>(0.22, 0.42);
            v.sharp = -0.02;
            v.c = vec2<f32>(0.5 - 0.5 * ease, 0.25 + 0.2 * ease);
        } else if v.kind == 21 {
            v.k = 2.2 - 0.12 * ease;
            v.roll = -0.06;
            v.c = vec2<f32>(0.4 + 0.45 * ease, 0.1);
            v.loupe = 1.0;
        } else {
            // close on the chosen frame while the pencil rings it
            v.k = 1.42 - 0.2 * ease;
            v.roll = 0.05 - 0.03 * ease;
            v.tilt = vec2<f32>(-0.26, 0.1);
            v.c = vec2<f32>(0.12 * ease, 0.0);
        }
        v.k /= fit;
        return v;
    }
    let s = select((shot + 2) % 3, 2, mode == 3);
    v.kind = s;
    let push = 1.0 - 0.05 * ease;
    if s == 0 {
        v.k = 1.44 / fit;
        v.c = vec2<f32>(0.50 * wide * v.k, 0.0);
        v.words = v.c + vec2<f32>(0.355 * wide * v.k, 0.0);
        v.roll = 0.028;
        v.wk = v.k * snug;
        v.blank = 1;
        v.tilt = vec2<f32>(-0.13, 0.03);
        v.sharp = 0.02;
        v.c += vec2<f32>(0.05 * ease, 0.015);
    } else if s == 1 {
        v.k = 1.44 / fit;
        v.c = vec2<f32>(-0.50 * wide * v.k, 0.0);
        v.words = v.c - vec2<f32>(0.355 * wide * v.k, 0.0);
        v.roll = -0.05;
        v.wk = v.k * snug;
        v.blank = 2;
        v.tilt = vec2<f32>(0.15, 0.06);
        v.sharp = -0.02;
        v.c -= vec2<f32>(0.05 * ease, 0.0);
    } else {
        // low over the table: the clean strip in front, the pictures going away behind it
        v.k = 2.08 / fit;
        v.tilt = vec2<f32>(0.05, 0.62);
        v.sharp = 0.0;
        v.roll = 0.03;
        let at = vec2<f32>(0.0, -0.205);
        let w = 1.0 - dot(v.tilt, at);
        v.c = vec2<f32>(0.0, -contact_ROW) - at * v.k / w;
        v.words = vec2<f32>(0.0, -contact_ROW - 0.012);
        v.wk = v.k / w * 0.93;
        v.blank = 3;
        v.c += vec2<f32>(0.10 * ease - 0.05, 0.02 * ease);
    }
    v.k *= push * (1.0 - 0.006 * l.beat);
    return v;
}

fn contact_onto(v: ContactView, p: vec2<f32>) -> vec2<f32> {
    let q = turn(p, v.roll);
    return v.c + q * v.k / max(1.0 - dot(v.tilt, q), 0.2);
}

fn contact_ramp(d: f32, px: f32) -> f32 {
    return sat(0.5 - d / px);
}

fn contact_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + r;
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn contact_seg(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    let e = b - a;
    let h = sat(dot(p - a, e) / dot(e, e));
    return vec2<f32>(length(p - a - e * h), h);
}

// --- edge print --- //

// A letter from fourteen strokes, `p` in a cell 0.6 wide and 1 tall; distance to the strokes.
fn contact_glyph(p: vec2<f32>, bits: u32) -> f32 {
    var ends = array<vec4<f32>, 14>(
        vec4<f32>(0.0, 1.0, 0.6, 1.0), vec4<f32>(0.6, 1.0, 0.6, 0.5), vec4<f32>(0.6, 0.5, 0.6, 0.0), vec4<f32>(0.0, 0.0, 0.6, 0.0),
        vec4<f32>(0.0, 0.0, 0.0, 0.5), vec4<f32>(0.0, 0.5, 0.0, 1.0), vec4<f32>(0.0, 0.5, 0.3, 0.5), vec4<f32>(0.3, 0.5, 0.6, 0.5),
        vec4<f32>(0.0, 1.0, 0.3, 0.5), vec4<f32>(0.3, 1.0, 0.3, 0.5), vec4<f32>(0.6, 1.0, 0.3, 0.5), vec4<f32>(0.0, 0.0, 0.3, 0.5),
        vec4<f32>(0.3, 0.0, 0.3, 0.5), vec4<f32>(0.6, 0.0, 0.3, 0.5));
    var d = 9.0;
    if bits == 247u {
        // an A with a point
        d = min(contact_seg(p, vec2<f32>(0.0), vec2<f32>(0.3, 1.0)).x, contact_seg(p, vec2<f32>(0.6, 0.0), vec2<f32>(0.3, 1.0)).x);
        return min(d, contact_seg(p, vec2<f32>(0.11, 0.33), vec2<f32>(0.49, 0.33)).x);
    }
    for (var i = 0; i < 14; i++) {
        if ((bits >> u32(i)) & 1u) == 1u {
            let e = ends[i];
            d = min(d, contact_seg(p, e.xy, e.zw).x);
        }
    }
    return d;
}

fn contact_digit(n: i32) -> u32 {
    var d = array<u32, 10>(63u, 6u, 219u, 207u, 230u, 237u, 253u, 7u, 255u, 239u);
    return d[clamp(n, 0, 9)];
}

// Letters `size` tall starting at x = 0: 0 = the film's name, 1 = a frame number, 2 = the number with an A.
fn contact_text(p: vec2<f32>, size: f32, what: i32, n: i32, px: f32) -> f32 {
    let q = p / size;
    if q.y < -0.15 || q.y > 1.15 || q.x < -0.15 {
        return 0.0;
    }
    let i = i32(floor((q.x + 0.14) / 0.88));
    var bits = 0u;
    if what == 0 {
        // NOCTA 400  SAFETY FILM
        var name = array<u32, 22>(8502u, 63u, 57u, 4609u, 247u, 0u, 230u, 63u, 63u, 0u, 0u, 237u, 247u, 241u, 249u, 4609u, 5376u, 0u, 241u, 4608u, 56u, 1334u);
        if i > 21 {
            return 0.0;
        }
        bits = name[i];
    } else {
        let two = n > 9;
        if i == 0 {
            bits = contact_digit(select(n, n / 10, two));
        } else if i == 1 && two {
            bits = contact_digit(n % 10);
        } else if i == select(1, 2, two) && what == 2 {
            bits = 247u;
        }
    }
    if bits == 0u {
        return 0.0;
    }
    let d = contact_glyph(vec2<f32>(q.x - f32(i) * 0.88, q.y), bits);
    return contact_ramp((d - 0.085) * size, px);
}

// --- pictures --- //

struct ContactShot {
    uv: vec2<f32>,
    ev: f32,
    kind: i32,   // 0 plain, 1 double exposure, 2 blown out, 3 hardly exposed
}

fn contact_shot(cell: vec2<i32>, q: vec2<f32>, hook: bool) -> ContactShot {
    // q: -1..1 inside the frame. Frames of one strip are one sitting: the framing wanders from shot to shot.
    let l = b_layer[0];
    let roll = i32(l.cut.x) * 7;
    let r = rand23(cell + vec2<i32>(311 + roll, 97));
    let r2 = rand23(cell * 3 + vec2<i32>(17, 501 + roll));
    let sitting = rand23(vec2<i32>(cell.y * 7 + 3, 29 + roll));
    let st = contact_st(1);
    var at = mix(vec2<f32>(0.5, 0.46), st.xy, 0.35 + 0.4 * sitting.x);
    var zoom = 1.02 + 0.35 * sitting.y + 0.3 * r.x;
    if r.y > 0.62 {
        at = st.xy;
        zoom = 1.9 + 1.5 * r.x;
    } else if r.y > 0.5 {
        at = st.zw;
        zoom = 1.6 + 1.2 * r.x;
    }
    var out: ContactShot;
    out.kind = 0;
    out.ev = mix(0.82, 1.22, r.z);
    if all(cell == vec2<i32>(0, 0)) {
        // the chosen one: the whole subject, well exposed
        let pick = i32(l.cut.x) % 4;
        at = mix(vec2<f32>(0.5, 0.46), st.xy, select(0.55, 0.9, pick == 3));
        zoom = select(select(1.15, 1.5, pick == 0), 1.95, pick == 3);
        out.ev = 1.05;
    } else {
        at += (r2.xy - 0.5) * 0.12;
        if r2.z > 0.90 {
            out.kind = 1;
        } else if r2.z > 0.86 {
            out.kind = 2;
        } else if r2.z < 0.05 {
            out.kind = 3;
        }
        if hook && out.kind > 1 {
            out.kind = 0;
        }
    }
    let ia = l.image_px.x / max(l.image_px.y, 1.0);
    let h = vec2<f32>(0.5 * min(1.0, 1.5 / ia), 0.5 * min(1.0, ia / 1.5)) / zoom;
    let mid = clamp(at, h, vec2<f32>(1.0) - h);
    out.uv = mid + turn(vec2<f32>(q.x, -q.y), (r2.x - 0.5) * 0.07 * step(1.15, zoom)) * h;
    return out;
}

// The cover through this film stock: linear light, 0..about 1.1.
fn contact_expose(uv: vec2<f32>, ev: f32, grain: f32, neg: bool) -> vec3<f32> {
    let st = contact_st(0);
    let c = encoded(image_at(uv));
    let film = i32(b_layer[0].knobs.x);
    let mid = clamp((st.y - st.x) / (st.z - st.x), 0.08, 0.92);
    let g = clamp(log(0.40) / log(mid), 0.5, 1.5);
    let y = luma(c);
    var n = pow(sat((y - st.x) / (st.z - st.x)), g) * ev;
    n = n + grain * (0.05 + 0.10 * n * (1.0 - n) * 4.0);
    n = sat(n);
    n = mix(n, n * n * (3.0 - 2.0 * n), 0.55);
    var col: vec3<f32>;
    if film == 1 || film == 2 {
        // colour stock: the cover's own colours, lifted by the same curve
        // no channel may clip, or reds turn magenta
        let top = max(max(c.r, c.g), max(c.b, 0.02));
        col = contact_sat(c * min(n / max(y, 0.03), mix(1.0, 0.97 / top, 0.9)));
        col = contact_sat(mix(vec3<f32>(luma(col)), col, 1.25));
        let out = select(col, vec3<f32>(1.0) - col, neg);
        col = linear(out);
        if neg {
            // the orange mask of a colour negative
            col = col * vec3<f32>(1.0, 0.56, 0.27) * 1.15 + vec3<f32>(0.02, 0.006, 0.0);
        }
        return col;
    }
    if neg {
        n = pow(1.0 - n, 0.62);
    }
    if film == 3 {
        let a = mix(vec3<f32>(0.012, 0.0, 0.0), vec3<f32>(0.60, 0.018, 0.006), smoothstep(0.0, 0.42, n));
        let b = mix(a, vec3<f32>(1.0, 0.24, 0.015), smoothstep(0.32, 0.72, n));
        return mix(b, vec3<f32>(1.1, 0.80, 0.22), smoothstep(0.68, 1.0, n));
    }
    return pow(n, 2.2) * vec3<f32>(1.06, 1.02, 0.95);
}


fn contact_pencil() -> vec3<f32> {
    let k = i32(b_layer[0].knobs.y);
    if k == 1 {
        return vec3<f32>(1.25, 0.78, 0.03);
    }
    if k == 2 {
        return vec3<f32>(1.05, 1.04, 0.98);
    }
    return vec3<f32>(1.02, 0.035, 0.02);
}

// Wax dragged over film: `d` from the middle of a stroke `w` wide to each side.
fn contact_wax(d: f32, w: f32, s: vec2<f32>, px: f32) -> f32 {
    if d > w * 1.5 {
        return 0.0;
    }
    let rough = (noise2(s * 75.0) - 0.5) * w * 0.55 + (noise2(s * 210.0 + 5.0) - 0.5) * w * 0.35;
    let body = contact_ramp(d - w + rough, max(px, w * 0.1));
    let tooth = noise2(s * 250.0) * 0.55 + noise2(turn(s, 0.6) * vec2<f32>(60.0, 330.0)) * 0.45;
    let press = 0.72 - 0.42 * d / w;
    return body * smoothstep(0.0, 0.22, tooth - 0.5 + press * 0.62) ;
}

// The marks drawn on one frame. `q` from the middle of the frame, `beats` since this set-up began.
fn contact_marks(q: vec2<f32>, cell: vec2<i32>, s: vec2<f32>, beats: f32, px: f32) -> f32 {
    if all(cell == vec2<i32>(0, 0)) {
        // the ring round the chosen one: two and a half turns, never quite on top of each other
        let e = q / vec2<f32>(0.545, 0.405);
        let n4 = pow(pow(abs(e.x), 3.0) + pow(abs(e.y), 3.0), 1.0 / 3.0);
        var th = atan2(e.y, e.x) - 2.1;
        th = -th / TAU;
        th = fract(th);
        let done = 2.45 * sat((beats - 0.6) / 2.6);
        var cov = 0.0;
        for (var k = 0; k < 3; k++) {
            let t = th + f32(k);
            if t > done {
                break;
            }
            let r = 0.985 + 0.045 * f32(k) - 0.02 * f32(k * k) + 0.035 * sin(t * 5.1 + 0.6) + 0.02 * sin(t * 11.0);
            let d = abs(n4 - r) * length(q) / max(n4, 0.001);
            let w = 0.0125 * (0.8 + 0.35 * sin(t * 7.0 + 1.0)) * smoothstep(0.0, 0.03, min(t, done - t) + 0.012);
            cov = max(cov, contact_wax(d, w, s, px));
        }
        return cov;
    }
    let r = rand23(cell * 5 + vec2<i32>(71, 13 + i32(b_layer[0].cut.x) * 3));
    if r.x > 0.44 {
        return 0.0;
    }
    let u = sat((beats + 3.0 - r.y * 14.0) / 0.7);
    if u <= 0.0 {
        return 0.0;
    }
    let w = 0.011;
    var cov = 0.0;
    if r.x < 0.17 {
        // crossed out
        let h = vec2<f32>(0.40, 0.27) * (0.85 + 0.3 * r.z);
        let a = contact_seg(q + vec2<f32>(0.0, 0.02 * sin(q.x * 9.0)), -h, h * vec2<f32>(1.05, 0.9));
        let b = contact_seg(q + vec2<f32>(0.0, 0.018 * sin(q.x * 7.0 + 1.0)), h * vec2<f32>(-1.0, 1.0), h * vec2<f32>(0.95, -1.05));
        if a.y < u * 2.0 {
            cov = contact_wax(a.x, w, s, px);
        }
        if b.y < u * 2.0 - 1.0 {
            cov = max(cov, contact_wax(b.x, w, s, px));
        }
    } else if r.x < 0.32 {
        // boxed in, the corners overshooting
        let h = vec2<f32>(0.50, 0.33);
        var from_ = array<vec2<f32>, 4>(vec2<f32>(-1.03, 1.0), vec2<f32>(1.0, 1.08), vec2<f32>(1.04, -1.0), vec2<f32>(-1.0, -1.08));
        var to_ = array<vec2<f32>, 4>(vec2<f32>(1.05, 1.03), vec2<f32>(1.02, -1.06), vec2<f32>(-1.03, -0.97), vec2<f32>(-0.98, 1.07));
        for (var i = 0; i < 4; i++) {
            let a = contact_seg(q + (noise2(q * 5.0 + 3.0) - 0.5) * 0.012, from_[i] * h, to_[i] * h);
            if a.y < u * 4.0 - f32(i) {
                cov = max(cov, contact_wax(a.x, w, s, px));
            }
        }
    } else {
        // a tick
        let a = contact_seg(q, vec2<f32>(0.20, -0.10), vec2<f32>(0.27, -0.21));
        let b = contact_seg(q, vec2<f32>(0.27, -0.21), vec2<f32>(0.43, 0.10));
        if a.y < u * 3.0 {
            cov = contact_wax(a.x, w, s, px);
        }
        if b.y < u * 1.5 - 0.5 {
            cov = max(cov, contact_wax(b.x, w * 1.1, s, px));
        }
    }
    return cov;
}

// --- the sheet --- //

fn contact_blank(v: ContactView, cell: vec2<i32>) -> bool {
    if v.blank == 3 {
        return cell.y == -1;
    }
    return cell.y == 0 && ((v.blank == 1 && cell.x > 0) || (v.blank == 2 && cell.x < 0));
}

// Light coming from the sheet at `s`; `px` is one screen pixel in sheet units.
fn contact_sheet(v: ContactView, s0: vec2<f32>, px: f32) -> vec3<f32> {
    let l = b_layer[0];
    let lit = l.knobs.z < 0.5;
    let film_kind = i32(l.knobs.x);
    let neg = (film_kind == 2) != v.neg;
    let row = floor(s0.y / contact_ROW + 0.5);
    let ri = i32(row);
    let rr = rand23(vec2<i32>(ri * 13 + 5, 211));
    // each strip lies a hair crooked and shifted
    var s = vec2<f32>(s0.x, s0.y - row * contact_ROW);
    if ri != 0 {
        s.x += (rr.x - 0.5) * 0.7;
        s.y += (s0.x) * (rr.y - 0.5) * 0.012 + (rr.z - 0.5) * 0.02;
    }
    let dir = select(1.0, -1.0, v.kind == 11 && (ri & 1) == 1);
    s.x += v.run * contact_PITCH * dir;
    let y = s.y;
    let pulse = 1.0 + 0.10 * l.beat;
    var table = vec3<f32>(1.75, 1.70, 1.58) * pulse;
    var base = vec3<f32>(0.0085, 0.0085, 0.0095);
    var print = vec3<f32>(0.80, 0.78, 0.70);
    if film_kind == 1 || film_kind == 3 {
        print = vec3<f32>(0.98, 0.50, 0.08);
    }
    if !lit {
        table = vec3<f32>(0.010, 0.010, 0.011);
    }
    if neg {
        // everything turns over: the film goes clear, the light goes out
        table = vec3<f32>(0.010, 0.010, 0.012);
        base = vec3<f32>(0.86, 0.85, 0.82) * pulse;
        print = vec3<f32>(0.03);
        if film_kind == 1 || film_kind == 2 {
            base = vec3<f32>(0.95, 0.47, 0.19) * pulse;
        } else if film_kind == 3 {
            base = vec3<f32>(1.0, 0.66, 0.16) * pulse;
        }
        if !lit {
            table = vec3<f32>(0.10, 0.10, 0.10);
        }
    }
    let edge = abs(y) - 0.5;
    // the gap: bare light table, darker close to the film
    let gap = table * select(1.0, 1.0 - 0.45 * exp(-max(edge, 0.0) * 60.0), lit);
    if edge > px {
        return gap;
    }
    // the picture grid
    let col_i = floor(s.x / contact_PITCH + 0.5);
    let cell = vec2<i32>(i32(col_i), ri);
    let q = vec2<f32>(s.x - col_i * contact_PITCH, y);
    var col = base * (1.0 + 0.25 * (noise2(s * 3.0) - 0.5));
    let fine = noise2(s * 330.0) + noise2(s * 610.0 + 9.0) - 1.0;
    let fb = contact_box(q, vec2<f32>(0.5143, 0.3429), 0.006);
    let blank = contact_blank(v, cell);
    if fb < px * 2.0 && !blank {
        let u = q / vec2<f32>(0.5143, 0.3429);
        let sh = contact_shot(cell, u, v.neg);
        var pic: vec3<f32>;
        if sh.kind == 2 {
            pic = contact_expose(sh.uv, 2.6, fine, neg);
            pic = mix(pic, select(vec3<f32>(1.0, 0.98, 0.92), vec3<f32>(0.02), neg), 0.35);
        } else if sh.kind == 3 {
            pic = contact_expose(sh.uv, 0.34, fine, neg);
        } else {
            pic = contact_expose(sh.uv, sh.ev, fine, neg);
            if sh.kind == 1 {
                let other = contact_shot(cell + vec2<i32>(40, 0), u, v.neg);
                let two = contact_expose(other.uv + vec2<f32>(0.06, 0.0), 0.85, fine, neg);
                pic = select(vec3<f32>(1.1) - (vec3<f32>(1.1) - pic * 0.8) * (vec3<f32>(1.1) - two * 0.8) / 1.1, pic * two * 1.15, neg);
            }
        }
        // light leaks in at the frame ends of the first shots on a strip
        let leak = rand2(cell + vec2<i32>(3, 77));
        if leak > 0.86 && !neg && any(cell != vec2<i32>(0, 0)) {
            let g = exp(-(1.0 - u.x) * 3.0 * (1.0 + noise1(u.y * 3.0 + leak * 40.0)));
            pic += g * select(vec3<f32>(0.75, 0.72, 0.66), vec3<f32>(1.1, 0.28, 0.05), film_kind != 0);
        }
        pic *= 1.0 - 0.16 * dot(u, u) * 0.5;
        col = mix(col, pic, contact_ramp(fb, px));
    }
    // scratches run along the film
    let line = floor(y * 210.0);
    let sr = rand23(vec2<i32>(i32(line), ri * 31 + 9));
    if sr.x > 0.955 {
        let on = smoothstep(0.52, 0.62, noise1(s.x * 1.7 + sr.y * 90.0));
        let d = abs(y * 210.0 - line - 0.5) / 210.0;
        col = mix(col, select(vec3<f32>(0.55), vec3<f32>(0.08), neg), on * 0.42 * sr.z * contact_ramp(d - 0.0007, max(px, 0.0008)) * sat(0.0014 / px));
    }
    // sprocket holes
    let hx = s.x / 0.135714;
    let hq = vec2<f32>((fract(hx) - 0.5) * 0.135714, abs(y) - 0.4026);
    let hd = contact_box(hq, vec2<f32>(0.0283, 0.0400), 0.0125);
    if hd < 0.012 {
        let rim = contact_ramp(abs(hd) - 0.0016, max(px, 0.002));
        var hole = table * select(1.0, 1.0 - 0.35 * exp(min(hd, 0.0) * 160.0), lit);
        if !lit {
            hole = mix(vec3<f32>(0.03), table, 0.5);
        }
        col = mix(col, vec3<f32>(0.16, 0.16, 0.17), rim * 0.7);
        col = mix(col, hole, contact_ramp(hd, px));
    }
    // edge print: numbers under the frames, the maker's name over them
    let num = ((cell.x + 11 + ri * 6 + i32(l.cut.x) * 5) % 37 + 37) % 37;
    if y < -0.445 {
        var t = contact_text(q - vec2<f32>(-0.46, -0.4885), 0.031, 1, num, px);
        t = max(t, contact_text(q - vec2<f32>(0.08, -0.4885), 0.031, 2, num, px));
        // the maker's two dashes between them, and an arrow
        let half_x = q.x - select(-0.16, 0.36, q.x > 0.1);
        t = max(t, contact_ramp(contact_box(vec2<f32>(half_x + 0.035, y + 0.4735), vec2<f32>(0.034, 0.0052), 0.0), px) * step(-0.36, q.x));
        t = max(t, contact_ramp(contact_box(vec2<f32>(half_x - 0.045, y + 0.4735), vec2<f32>(0.017, 0.0052), 0.0), px) * step(-0.36, q.x));
        let tri = max(abs(y + 0.473) * 1.7 + (q.x - 0.045), -(q.x - 0.012));
        t = max(t, contact_ramp(tri, px) * step(q.x, 0.07));
        col = mix(col, print, t);
    } else if y > 0.445 {
        let period = contact_PITCH * 2.0;
        let x = s.x - floor(s.x / period) * period;
        col = mix(col, print, contact_text(vec2<f32>(x - 0.35, y - 0.4575), 0.029, 0, 0, px));
    }
    // the film's cut edges catch the light
    col += vec3<f32>(0.10) * contact_ramp(abs(edge + 0.004) - 0.002, max(px, 0.003)) * select(1.0, 0.0, neg);
    // dust and hairs lie on top
    let dc = floor(s * 9.0);
    let dr = rand23(vec2<i32>(dc) + vec2<i32>(5, ri * 19));
    if dr.x > 0.72 {
        let dq = turn(s - (dc + 0.2 + 0.6 * dr.yz) / 9.0, dr.y * 6.0);
        var d = length(dq * vec2<f32>(1.0, 1.0 + dr.z)) - 0.0022 * (0.4 + dr.z);
        if dr.x > 0.985 {
            d = max(abs(dq.y - dq.x * dq.x * 14.0 * (dr.z - 0.3)) - 0.0009, abs(dq.x) - 0.035);
        }
        col = mix(col, select(vec3<f32>(0.75, 0.73, 0.68), vec3<f32>(0.05), neg), contact_ramp(d, max(px, 0.001)) * 0.75);
    }
    // a thumb was here: ridges that only show in the sheen
    let sheen_at = dot(s0 - v.c, vec2<f32>(0.42, 0.9)) / v.k + 0.18 - 0.05 * sin(l.time * 0.11);
    var sheen = exp(-sheen_at * sheen_at * 26.0) * 0.022;
    let tc = floor(vec2<f32>(s.x * 0.7, f32(ri)));
    let tr = rand23(vec2<i32>(tc) + vec2<i32>(91, 7));
    if tr.x > 0.35 {
        let tq = turn(vec2<f32>(s.x - (tc.x + 0.5) / 0.7 - (tr.y - 0.5) * 0.5, y - (tr.z - 0.5) * 0.4), tr.y * 3.0) / vec2<f32>(0.10, 0.14);
        let r = length(tq);
        if r < 1.0 {
            let ridge = 0.5 + 0.5 * sin(length(tq * vec2<f32>(1.0, 0.8) + vec2<f32>(0.0, 0.35)) * 58.0 + 5.0 * noise2(tq * 3.0));
            sheen += (1.0 - smoothstep(0.6, 1.0, r)) * smoothstep(0.35, 0.8, ridge) * (0.008 + sheen * 0.7) * smoothstep(0.25, 0.6, noise2(tq * 6.0));
        }
    }
    if !neg {
        col += vec3<f32>(0.85, 0.93, 1.0) * sheen;
    }
    // the grease pencil
    if l.knobs.y < 2.5 && !blank && !v.neg {
        let ink = contact_marks(q, cell, s, contact_st(2).z, px);
        col = mix(col, contact_pencil() * select(1.0, 0.85, neg), ink);
    }
    return mix(gap, col, contact_ramp(edge, px));
}

@fragment
fn fs_contact_sharp(f: Full) -> @location(0) vec4<f32> {
    let v = contact_view();
    let p = centred(f.uv);
    let s = contact_onto(v, p);
    let q = turn(p, v.roll);
    let px = v.k / max(1.0 - dot(v.tilt, q), 0.2) / b_layer[0].res.y;
    return vec4<f32>(contact_sheet(v, s, px * 1.1), 1.0);
}

// --- the lens --- //

fn contact_lens(v: ContactView, uv: vec2<f32>, p: vec2<f32>) -> vec3<f32> {
    let q = turn(p, v.roll);
    let depth = dot(v.tilt, q) - v.sharp;
    let pull = exp(-contact_st(2).y * 5.0) * 0.004;
    var r = max(abs(depth) - 0.055, 0.0) * 0.034 + pull;
    if v.loupe > 0.5 {
        r = 0.0065;
    }
    r = min(r, 0.016);
    let along = turn(vec2<f32>(1.0, 0.0), -v.roll) * v.speed * 0.045 / v.k;
    if r < 0.0006 && v.speed < 0.02 {
        return dye_at(uv).rgb;
    }
    var sum = vec3<f32>(0.0);
    let spin = jitter(uv * b_layer[0].res) * 0.9;
    for (var i = 0; i < 40; i++) {
        let fi = f32(i) + 0.5;
        let a = fi * 2.399963 + spin;
        var o = vec2<f32>(cos(a), sin(a)) * sqrt(fi / 40.0) * r;
        o += along * (fract(fi * 0.618034 + spin) - 0.5) * 2.0;
        sum += dye_at(uv + vec2<f32>(o.x / aspect(), -o.y)).rgb;
    }
    return sum / 40.0;
}

fn contact_word(uv: vec2<f32>) -> vec2<f32> {
    if uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 0.855 {
        return vec2<f32>(0.0);
    }
    let w = textureSampleLevel(t_words, s_linear, uv, 0.0);
    return vec2<f32>(w.a, step(0.45, (w.r - w.g) / max(w.a, 0.001)));
}

@fragment
fn fs_contact(f: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let v = contact_view();
    let p = centred(f.uv);
    let mode = i32(contact_st(2).x + 0.5);
    let film_kind = i32(l.knobs.x);
    let neg = (film_kind == 2) != v.neg;
    var col = contact_lens(v, f.uv, p);

    if v.loupe > 0.5 {
        // the loupe: a heavy black ring sliding over the strip, everything under it sharp and near
        let t = contact_st(2).y;
        let at = vec2<f32>(-0.16 + 0.022 * t, 0.02 + 0.02 * sin(t * 0.5)) * vec2<f32>(min(aspect() / 1.7, 1.0), 1.0);
        let R = 0.36;
        let d = p - at;
        let r = length(d);
        let sd = p - at - vec2<f32>(0.035, -0.05);
        col *= 1.0 - 0.8 * (1.0 - smoothstep(R + 0.03, R + 0.16, length(sd)));
        if r < R {
            let u = r / R;
            let bend = 0.50 * (1.0 + 0.26 * u * u * u * u);
            let pp = at + d * bend;
            let s = contact_onto(v, pp);
            col = contact_sheet(v, s, v.k * bend / l.res.y * 1.1);
            col *= 1.08 - 0.55 * smoothstep(0.78, 1.0, u);
            // the window on the glass
            let g = turn(d / R, 0.5);
            let win = smoothstep(0.80, 0.83, length(g * vec2<f32>(1.0, 1.0))) * (1.0 - smoothstep(0.90, 0.93, length(g))) * smoothstep(0.55, 0.75, g.y);
            col += vec3<f32>(0.75, 0.85, 1.0) * 0.35 * win;
        }
        let ring = abs(r - R - 0.030) - 0.030;
        if ring < 0.004 {
            let a = atan2(d.y, d.x);
            let k = sat((r - R) / 0.06);
            let up = 0.5 + 0.5 * dot(d / r, normalize(vec2<f32>(-0.5, 0.86)));
            var m = vec3<f32>(0.012) + vec3<f32>(0.16, 0.165, 0.18) * pow(up, 3.0) * exp(-pow((k - 0.34) * 5.0, 2.0));
            m += vec3<f32>(0.5) * pow(up, 8.0) * exp(-pow((k - 0.10) * 22.0, 2.0));
            // knurling on the outer half
            m *= 1.0 - 0.6 * step(0.55, k) * step(0.5, fract(a * 38.0));
            m += vec3<f32>(0.05) * (1.0 - up) * exp(-pow((k - 0.9) * 9.0, 2.0));
            col = mix(col, m, contact_ramp(ring, pixel()));
        }
    }

    // ---- the words ----
    if mode == 1 {
        // big black letters exposed into the clear film; the emulsion is scraped off round them
        let sc = 1.0 + 0.03 * l.beat + 0.08 * exp(-l.cut.z * 14.0);
        let m = vec2<f32>(0.0, 0.03);
        let suv = uncentred((p - m) / sc + m);
        let w = contact_word(suv);
        let near = textureSampleLevel(t_words, s_linear, suv, 4.0).a * 0.55 + textureSampleLevel(t_words, s_linear, suv, 5.0).a * 0.9;
        let s = contact_onto(v, p);
        let ragged = noise2(p * vec2<f32>(26.0, 90.0)) * 0.22 + noise2(p * 190.0) * 0.1;
        let clear = smoothstep(0.17, 0.30, near + ragged - 0.12) * step(f.uv.y, 0.86);
        var light = vec3<f32>(1.12, 1.10, 1.05);
        var ink = vec3<f32>(0.006);
        var hot = contact_pencil() * vec3<f32>(0.85, 0.5, 0.5);
        if !neg {
            light = vec3<f32>(0.008);
            ink = vec3<f32>(1.25, 1.22, 1.14);
            hot = contact_pencil();
        }
        col = mix(col, light, clear * 0.93);
        if l.knobs.y < 2.5 && l.cut.z < 50.0 {
            // the whole line boxed in, twice round, by a hand in a hurry
            let tb = l.text_box;
            let mid = centred(vec2<f32>(tb.x + tb.z, tb.y + tb.w) * 0.5);
            let h = vec2<f32>((tb.z - tb.x) * 0.5 * aspect() + 0.045, (tb.w - tb.y) * 0.5 + 0.035);
            let bq = p - mid;
            let e = bq / h;
            let done = 1.85 * sat((l.cut.z - 0.05) / 0.75);
            var wax = 0.0;
            for (var k = 0; k < 8; k++) {
                let side = k % 4;
                let fk = f32(k);
                let along = select(select(e.x, -e.y, side == 1), select(-e.x, e.y, side == 3), side >= 2) * 0.5 + 0.5;
                let off = select(select(bq.y - h.y, bq.x - h.x, side == 1), select(-bq.y - h.y, -bq.x - h.x, side == 3), side >= 2);
                let own = rand23(vec2<i32>(k + 3, i32(l.hit.x) * 0 + 5));
                let slant = (own.x - 0.5) * 0.035 * (along - 0.5) + (own.y - 0.5) * 0.02 + 0.006 * sin(along * 5.0 + fk);
                if along > -0.03 - 0.03 * own.z && along < min(1.04 + 0.04 * own.x, (done * 4.0 - fk) * 1.08) {
                    wax = max(wax, contact_wax(abs(off - slant), 0.0085, p, pixel()));
                }
            }
            col = mix(col, contact_pencil(), wax);
        }
        if l.knobs.y > 1.5 {
            hot = ink;
        }
        col = mix(col, mix(ink, hot, w.y), sat((w.x - 0.4) * 2.2));
    } else if mode != 2 {
        // written on the clean film with a paint pen, the accent in grease pencil
        let s = contact_onto(v, p);
        let local = (s - v.words) / v.wk;
        let m = vec2<f32>(0.0, select(0.03, 0.0, mode == 3));
        let suv = uncentred(local + m);
        let w = contact_word(suv);
        if w.x > 0.004 {
            let tooth = noise2(s * 170.0) * 0.6 + noise2(turn(s, 0.7) * vec2<f32>(40.0, 240.0)) * 0.4;
            let edge = (noise2(s * 95.0 + 7.0) - 0.5) * 0.3;
            let body = sat((w.x - 0.42 + edge * (1.0 - sat(w.x * 1.2 - 0.3))) * 2.6);
            var pen = vec3<f32>(1.7, 1.66, 1.55) * (0.86 + 0.2 * noise2(s * 30.0));
            if neg {
                pen = vec3<f32>(0.012);
            }
            if w.y > 0.5 && l.knobs.y < 1.5 {
                pen = contact_pencil() * vec3<f32>(1.5, 1.3, 1.3);
                if neg {
                    pen *= vec3<f32>(0.75, 0.55, 0.5);
                }
            }
            let cov = body * (1.0 - 0.45 * smoothstep(0.62, 0.8, tooth));
            col = mix(col, pen, cov);
        }
    }
    // backing vocals: typed on a bit of masking tape
    let tape = contact_st(3);
    if f.uv.y > 0.84 && tape.y > tape.x {
        let c = vec2<f32>(((tape.x + tape.y) * 0.5 - 0.5) * aspect(), 0.5 - 0.899);
        let q = turn(p - c, -0.008);
        let b = vec2<f32>((tape.y - tape.x) * 0.5 * aspect() + 0.035, 0.036);
        let torn = (noise2(vec2<f32>(p.y * 120.0, 3.0)) - 0.5) * 0.012;
        let d = max(abs(q.x) - b.x + torn, abs(q.y) - b.y);
        col *= 1.0 - 0.5 * (1.0 - smoothstep(0.0, 0.02, d));
        let paper = vec3<f32>(0.72, 0.66, 0.50) * (0.9 + 0.14 * noise2(p * vec2<f32>(300.0, 40.0)));
        col = mix(col, paper, contact_ramp(d, pixel()));
        let a = textureSampleLevel(t_words, s_linear, f.uv, 0.0).a;
        col = mix(col, vec3<f32>(0.015), sat((a - 0.3) * 2.6));
    }
    return vec4<f32>(col, 1.0);
}
