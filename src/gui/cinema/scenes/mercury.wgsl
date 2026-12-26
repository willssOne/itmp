// MERCURY: the lyric is liquid chrome. Letters swell out of a distance field made from the words themselves, run
// together with drops of mercury and drip; the hook grows a chrome sigil behind them; in the breaks the cover
// floats in as an inflated foil balloon. No ray marching: every shape is a distance field with a rounded profile.


const mercury_SUITORS: i32 = 8;

fn mercury_sigma(l: LayerParams) -> f32 {
    return mix(0.0044, 0.0080, l.cut.w);
}

fn mercury_blur(uv: vec2<f32>, dir: vec2<f32>, first: bool) -> vec4<f32> {
    let l = b_layer[0];
    let s = mercury_sigma(l) * l.res.y;
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var i = -10; i <= 10; i++) {
        let k = f32(i);
        let w = exp(-0.5 * k * k / (s * s));
        let at = uv + dir * k / l.res;
        if first {
            sum += words_raw(at, 1.0) * w;
        } else {
            sum += textureSampleLevel(t_flow, s_linear, at, 0.0) * w;
        }
        total += w;
    }
    return sum / total;
}

@fragment
fn fs_mercury_a(v: Full) -> @location(0) vec4<f32> {
    return mercury_blur(v.uv, vec2<f32>(1.0, 0.0), true);
}

@fragment
fn fs_mercury_w(v: Full) -> @location(0) vec4<f32> {
    return mercury_blur(v.uv, vec2<f32>(0.0, 1.0), false);
}

// A suitor's cycle: x its number, y how far through it is.
fn mercury_cycle(i: i32, l: LayerParams) -> vec2<f32> {
    let k = l.pace.y / (4.0 + f32(i % 3)) + f32(i) * 0.381;
    return vec2<f32>(floor(k) % 512.0, fract(k));
}

// Where each suitor drop lands: walk from outside the words towards them until the first ink, so the place is
// always on the outside of a letter, never in a counter. xy the place, z the side it comes from (0 none), w the cycle.
@fragment
fn fs_mercury_c(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let i = i32(v.uv.x * f32(mercury_SUITORS));
    let cy = mercury_cycle(i, l);
    let prev = textureSampleLevel(t_sim2, s_linear, v.uv, 0.0);
    let lo = centred(l.text_box.xw);
    let hi = centred(l.text_box.zy);
    let r = rand23(vec2<i32>(i32(cy.x), i + 90));
    // sides: 1 above, 2 below, 3 left, 4 right. A ray that finds nothing (a word not sung yet) tries other places.
    var side = array<i32, 8>(2, 1, 3, 2, 2, 2, 4, 2)[i];
    var hit = vec3<f32>(prev.xy, 0.0);
    let n = 48;
    for (var go = 0; go < 4; go++) {
        let x = fract(r.x + 0.29 * f32(go));
        var from_ = vec2<f32>(mix(lo.x, hi.x, 0.02 + 0.96 * x), hi.y + 0.03);
        var dir = vec2<f32>(0.0, -1.0);
        var reach = (hi.y - lo.y) + 0.06;
        if side == 2 {
            from_.y = lo.y - 0.03;
            dir.y = 1.0;
        } else if side >= 3 {
            let right = side == 4;
            from_ = vec2<f32>(select(lo.x - 0.03, hi.x + 0.03, right), mix(lo.y, hi.y, 0.15 + 0.7 * x));
            dir = vec2<f32>(select(1.0, -1.0, right), 0.0);
            reach = (hi.x - lo.x) * 0.5 + 0.03;
        }
        for (var j = 0; j < n; j++) {
            let q = from_ + dir * reach * f32(j) / f32(n - 1);
            if textureSampleLevel(t_dye, s_linear, uncentred(q), 0.0).a > 0.45 {
                hit = vec3<f32>(q, f32(side));
                break;
            }
        }
        if hit.z > 0.0 {
            break;
        }
        if go == 1 {
            side = 2;
        }
    }
    // the place glides while the words move, and is taken as it is when a new suitor sets out
    if hit.z > 0.0 && prev.z > 0.0 && abs(prev.w - cy.x) < 0.5 && distance(prev.xy, hit.xy) < 0.09 {
        hit = vec3<f32>(mix(prev.xy, hit.xy, 1.0 - exp(-l.extra.w * 14.0)), hit.z);
    }
    return vec4<f32>(hit, cy.x);
}

// Letters that vanish don't fade: what they lose stays behind as liquid that sags in runs and breaks into beads.
@fragment
fn fs_mercury_m(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let p = centred(v.uv);
    let dt = l.extra.w;
    let now = textureSampleLevel(t_dye, s_linear, v.uv, 0.0).a;
    let was = textureSampleLevel(t_sim3, s_linear, v.uv, 0.0).r;
    let run = noise1(p.x * 55.0 + 7.0);
    let fall = (0.012 + 0.22 * run * run) * dt;
    let wobble = (noise2(p * 38.0 + vec2<f32>(0.0, l.time * 2.0)) - 0.5) * 0.05 * dt;
    let old = textureSampleLevel(t_sim3, s_linear, v.uv + vec2<f32>(wobble, -fall), 0.0).g;
    var melt = old - dt * (0.45 + 1.7 * noise2(p * 52.0)) * (1.0 + 1.2 * (1.0 - smoothstep(0.5, 1.0, l.cut.z)) + 1.3 * l.cut.w);
    melt += max(was - now, 0.0);
    // it gets out of the way of words that are there
    melt -= dt * 9.0 * smoothstep(mix(0.30, 0.10, l.cut.w), mix(0.58, 0.34, l.cut.w), words_lod(v.uv, 3.6).a);
    // a slamming hook word trails beads: they go at once beside letters that stand
    melt -= dt * 6.0 * l.cut.w * smoothstep(0.10, 0.30, words_lod(v.uv, 4.6).a);
    return vec4<f32>(now, clamp(melt, 0.0, 1.0), 0.0, 1.0);
}

// A thread of liquid from a to b, ra and rb thick at its ends, waisted in the middle.
fn mercury_neck(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, ra: f32, rb: f32, waist: f32) -> vec2<f32> {
    let ab = b - a;
    let h = clamp(dot(p - a, ab) / max(dot(ab, ab), 1e-6), 0.0, 1.0);
    let r = mix(ra, rb, h) * (1.0 - waist * 4.0 * h * (1.0 - h));
    return vec2<f32>(length(p - a - ab * h) - r, max(r, 0.003));
}

// Two rounded shapes run together: x distance (below 0 inside), y how far in the rounding reaches.
fn mercury_join(a: vec2<f32>, b: vec2<f32>, k: f32) -> vec2<f32> {
    let h = clamp(0.5 + 0.5 * (b.x - a.x) / k, 0.0, 1.0);
    return vec2<f32>(mix(b.x, a.x, h) - k * h * (1.0 - h), mix(b.y, a.y, h));
}

fn mercury_ball(p: vec2<f32>, c: vec2<f32>, r: f32) -> vec2<f32> {
    return vec2<f32>(length(p - c) - r, max(r, 0.002));
}

// A curved blade from `a` (thick) over `b` to its razor tip `c`: distance and local thickness.
fn mercury_thorn(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, c: vec2<f32>, r: f32) -> vec2<f32> {
    // nearest point on the curve: a coarse walk, then two Newton steps
    var best = 1e9;
    var t = 0.0;
    for (var i = 0; i <= 6; i++) {
        let s = f32(i) / 6.0;
        let q = mix(mix(a, b, s), mix(b, c, s), s) - p;
        let d = dot(q, q);
        if d < best {
            best = d;
            t = s;
        }
    }
    let e = a - 2.0 * b + c;
    for (var i = 0; i < 3; i++) {
        let q = mix(mix(a, b, t), mix(b, c, t), t) - p;
        let g = 2.0 * mix(b - a, c - b, t);
        t = clamp(t - dot(q, g) / max(dot(g, g) + dot(q, 2.0 * e), 1e-4), 0.0, 1.0);
    }
    let q = mix(mix(a, b, t), mix(b, c, t), t) - p;
    let w = r * (1.0 - t) * (0.42 + 2.6 * t * (1.0 - t));
    return vec2<f32>(length(q) - w, max(w, 0.0015));
}

// The sigil: a mirrored emblem of thorns. `grow` 0..1 draws it out of its middle.
fn mercury_sigil(p0: vec2<f32>, grow: f32, pump: f32, kind: f32) -> vec2<f32> {
    let p = vec2<f32>(abs(p0.x), p0.y);
    let g = grow;
    let s = 1.0 + 0.10 * pump;
    let k = 0.016;
    var d = mercury_thorn(p, vec2<f32>(0.0, 0.05), vec2<f32>(0.0, -0.2), vec2<f32>(0.0, -0.52 * s) * g, 0.066);
    d = mercury_join(d, mercury_thorn(p, vec2<f32>(0.0, -0.04), vec2<f32>(0.0, 0.2) * g, vec2<f32>(0.0, 0.47 * s) * g, 0.055), k);
    if kind < 0.5 {
        d = mercury_join(d, mercury_thorn(p, vec2<f32>(0.0, 0.0), vec2<f32>(0.40, 0.36) * g, vec2<f32>(0.98 * s, 0.07) * g, 0.088), k);
        d = mercury_join(d, mercury_thorn(p, vec2<f32>(0.02, -0.03), vec2<f32>(0.42, 0.03) * g, vec2<f32>(0.68, -0.46 * s) * g, 0.074), k);
        d = mercury_join(d, mercury_thorn(p, vec2<f32>(0.02, 0.05), vec2<f32>(0.08, 0.36) * g, vec2<f32>(0.50 * s, 0.47) * g, 0.052), k);
        d = mercury_join(d, mercury_thorn(p, vec2<f32>(0.44, 0.19) * g, vec2<f32>(0.64, 0.08) * g, vec2<f32>(0.84, -0.22 * s) * g, 0.046 * g), k);
        d = mercury_join(d, mercury_thorn(p, vec2<f32>(0.545, 0.195) * g, vec2<f32>(0.70, 0.20) * g, vec2<f32>(0.86 * s, 0.38) * g, 0.040 * g), k);
        d = mercury_join(d, mercury_thorn(p, vec2<f32>(0.03, -0.08), vec2<f32>(0.26, -0.18) * g, vec2<f32>(0.20, -0.50 * s) * g, 0.044), k);
    } else {
        d = mercury_join(d, mercury_thorn(p, vec2<f32>(0.0, 0.02), vec2<f32>(0.30, -0.30) * g, vec2<f32>(0.98 * s, 0.22) * g, 0.086), k);
        d = mercury_join(d, mercury_thorn(p, vec2<f32>(0.01, 0.0), vec2<f32>(0.36, 0.10) * g, vec2<f32>(0.52, 0.49 * s) * g, 0.074), k);
        d = mercury_join(d, mercury_thorn(p, vec2<f32>(0.02, -0.05), vec2<f32>(0.10, -0.36) * g, vec2<f32>(0.52 * s, -0.47) * g, 0.052), k);
        d = mercury_join(d, mercury_thorn(p, vec2<f32>(0.44, -0.08) * g, vec2<f32>(0.68, -0.08) * g, vec2<f32>(0.86, -0.34 * s) * g, 0.046 * g), k);
        d = mercury_join(d, mercury_thorn(p, vec2<f32>(0.34, 0.20) * g, vec2<f32>(0.52, 0.22) * g, vec2<f32>(0.80 * s, 0.44) * g, 0.042 * g), k);
        d = mercury_join(d, mercury_thorn(p, vec2<f32>(0.03, 0.08), vec2<f32>(0.24, 0.16) * g, vec2<f32>(0.20, 0.48 * s) * g, 0.044), k);
    }
    return d;
}

// The metal it is made of: chrome, gold, rose gold, blue steel or the cover's own colour.
fn mercury_metal(l: LayerParams) -> vec3<f32> {
    let k = i32(l.knobs.x);
    if k == 1 { return vec3<f32>(1.25, 0.70, 0.16); }
    if k == 2 { return vec3<f32>(1.22, 0.58, 0.46); }
    if k == 3 { return vec3<f32>(0.30, 0.60, 1.25); }
    if k == 4 { return mix(vec3<f32>(0.5), lamp(0) * 1.15, 0.85); }
    return vec3<f32>(1.0);
}

fn mercury_grow(l: LayerParams) -> f32 {
    if l.knobs.y > 0.5 {
        // always there, or never
        return select(1.0 - 0.25 * l.focus, 0.0, l.knobs.y > 1.5);
    }
    let x = smoothstep(0.12, 1.0, max(l.cut.w, l.focus * (1.0 - l.extra.z)));
    return 1.0 - pow(1.0 - x, 3.0);
}

@fragment
fn fs_mercury_f(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let p = centred(v.uv);
    let t = l.time;
    let k = i32(l.cut.x) % 4;
    let hook = l.cut.w;
    let calm = l.focus;

    // the letters: for a straight edge the blur of its coverage gives the distance back
    let sg = mercury_sigma(l);
    let melt = textureSampleLevel(t_sim3, s_linear, v.uv, 0.0).g;
    let a = clamp(textureSampleLevel(t_dye, s_linear, v.uv, 0.0).a + melt, 0.003, 0.997);
    // while words arrive or leave, the liquid swells out past them, so letters flow in and melt away;
    // a new line swells the same way as it lands (cut.z is 100 when there is no line)
    let bulge = 0.012 * max(1.0 - l.extra.y, 0.9 * (1.0 - smoothstep(0.0, 0.35, l.cut.z)));
    let letters = vec2<f32>(-log(a / (1.0 - a)) * 0.6 * sg - bulge, sg * 2.3);

    // drops circling the words, close enough to touch them now and then
    let lo = centred(l.text_box.xw);
    let hi = centred(l.text_box.zy);
    let mid = (lo + hi) * 0.5;
    let half = max((hi - lo) * 0.5, vec2<f32>(0.10, 0.07));
    // no drops, or heavy ones
    let wet = select(1.0, select(1.7, 0.0, l.knobs.z > 1.5), l.knobs.z > 0.5);
    var blobs = vec2<f32>(9.0, 0.05);
    for (var i = 0; i < 4; i++) {
        let f = f32(i) * 1.75;
        let r0 = rand23(vec2<i32>(i, 11));
        let turnp = f * 0.8976 + l.travel * (0.10 + 0.08 * r0.x) * select(1.0, -1.0, r0.y > 0.6);
        let ring = half + vec2<f32>(0.060, 0.064) + vec2<f32>(0.02, 0.012) * sin(t * (0.5 + r0.z) + f);
        let c = mid + vec2<f32>(cos(turnp), sin(turnp)) * mix(ring * vec2<f32>(1.04, 1.28), vec2<f32>(0.62, 0.42), calm);
        let r = min((0.012 + 0.036 * r0.y * r0.y) * (1.0 + 0.30 * l.bass), 0.03) * wet;
        // a drop may touch the outside of the words, but never sits on ink or in a counter: it shrinks to nothing there
        let free = 1.0 - smoothstep(0.35, 0.7, words_raw(uncentred(c), 2.0).a);
        blobs = mercury_join(blobs, mercury_ball(p, c, r * free), 0.016);
    }
    // suitors: each swims in, fuses with the outside of a letter, then pulls a thread and lets go
    var suit = vec2<f32>(9.0, 0.05);
    for (var i = 0; i < mercury_SUITORS; i++) {
        let c = textureSampleLevel(t_sim2, s_linear, vec2<f32>((f32(i) + 0.5) / f32(mercury_SUITORS), 0.5), 0.0);
        let side = i32(c.z + 0.5);
        if side == 0 {
            continue;
        }
        let ph = mercury_cycle(i, l).y;
        let q = rand23(vec2<i32>(i32(c.w + 0.5), i + 130));
        var n = array<vec2<f32>, 5>(vec2<f32>(0.0), vec2<f32>(0.0, 1.0), vec2<f32>(0.0, -1.0), vec2<f32>(-1.0, 0.0), vec2<f32>(1.0, 0.0))[side];
        n = turn(n, (q.y - 0.5) * 0.9);
        // the ones that hang from a letter's foot are the heavy ones
        let big = (0.0125 + 0.0085 * q.z) * mix(1.0, 1.35, hook) * select(1.0, 1.55, side == 2);
        let in_ = smoothstep(0.0, 0.27, ph);
        let out_ = smoothstep(0.60, 0.92, ph);
        let size = wet * big * smoothstep(0.0, 0.10, ph) * (1.0 - smoothstep(0.88, 1.0, ph)) * (1.0 + 0.20 * l.bass);
        let far = mix(0.075 * (1.0 - in_ * in_), 0.078, out_ * out_ * (3.0 - 2.0 * out_));
        let at = c.xy + n * (size * select(1.55, 1.95, side >= 3) + far) + vec2<f32>(-n.y, n.x) * (q.x - 0.5) * 0.06 * (1.0 - in_ + out_);
        if size < 0.002 || distance(p, at) > 0.17 {
            continue;
        }
        suit = mercury_join(suit, mercury_ball(p, at, size), 0.010);
        // the neck as they meet, and the thread as they part
        let meet = smoothstep(0.18, 0.28, ph);
        let snap = smoothstep(0.76, 0.85, ph);
        let thick = min(wet, 1.0) * big * meet * (1.0 - 0.55 * out_) * (1.0 - snap);
        if thick > 0.001 {
            suit = mercury_join(suit, mercury_neck(p, c.xy - n * 0.003, at, thick * 0.60, thick * 0.50, 0.55 + 0.25 * out_), 0.010);
        }
        // a bead left on the letter after the thread breaks
        let bead = min(wet, 1.0) * big * 0.55 * snap * (1.0 - smoothstep(0.86, 0.98, ph));
        if bead > 0.001 {
            suit = mercury_join(suit, mercury_ball(p, c.xy + n * bead * (0.7 + 2.0 * snap * (1.0 - smoothstep(0.80, 0.95, ph))), bead), 0.012);
        }
    }
    // drops falling from the letters
    var drips = vec2<f32>(9.0, 0.05);
    let bottom = lo.y;
    for (var i = 0; i < 5; i++) {
        let f = f32(i);
        let span = 1.7 + 0.5 * f * 0.6;
        let n = floor(t / span + f * 0.37);
        let ph = fract(t / span + f * 0.37);
        let x = mix(lo.x, hi.x, 0.06 + 0.88 * rand2(vec2<i32>(i32(n), i + 40)));
        // where the letter's foot is: the lowest covered place in this column
        var foot = -9.0;
        for (var j = 0; j < 4; j++) {
            let y = bottom + 0.012 + 0.02 * f32(j);
            let c = textureSampleLevel(t_dye, s_linear, uncentred(vec2<f32>(x, y)), 0.0).a;
            if c > 0.45 && foot < -8.0 {
                foot = y - 0.006;
            }
        }
        if foot > -8.0 && wet > 0.0 {
            let grow = smoothstep(0.0, 0.35, ph);
            let fall = max(ph - 0.35, 0.0);
            let y = foot - 0.046 * grow - 2.4 * fall * fall;
            let r = 0.0135 * wet * (0.45 + 0.55 * grow);
            drips = mercury_join(drips, mercury_ball(p, vec2<f32>(x, y), r), 0.012);
            // the thread it hangs on
            let up = clamp((p.y - y) / max(foot - y, 1e-3), 0.0, 1.0);
            let thread = 0.0062 * (1.0 - smoothstep(0.30, 0.45, ph));
            if thread > 0.0006 {
                drips = mercury_join(drips, vec2<f32>(length(p - vec2<f32>(x, mix(y, foot, up))) - thread, 0.006), 0.014);
            }
        }
    }
    // one big body per shot
    let push = 0.02 * l.beat + 0.03 * l.bass;
    let sway = vec2<f32>(sin(t * 0.31), cos(t * 0.27)) * 0.025;
    let verse = (1.0 - hook) * (1.0 - calm);
    var body = vec2<f32>(9.0, 0.3);
    if k == 0 {
        let c = vec2<f32>(-0.66, -0.52) + sway;
        body = mercury_ball(p, c, 0.33 * verse + push * verse);
        body = mercury_join(body, mercury_ball(p, c + vec2<f32>(0.42 + 0.05 * sin(t * 0.7), 0.0 + 0.04 * sin(t * 0.9)), 0.12 * verse), 0.12);
    } else if k == 1 {
        let c = vec2<f32>(0.72, 0.42) + sway;
        body = mercury_ball(p, c, 0.30 * verse + push * verse);
        body = mercury_join(body, mercury_ball(p, c + vec2<f32>(-0.34 + 0.05 * sin(t * 0.8), 0.08), 0.10 * verse), 0.12);
    } else if k == 2 {
        // a pool
        let wave = 0.022 * sin(p.x * 5.0 + l.travel * 1.1) + 0.014 * sin(p.x * 9.0 - l.travel * 1.7) + 0.020 * l.bass * sin(p.x * 14.0 + t * 5.0);
        body = vec2<f32>((p.y + 0.36 + 0.4 * (1.0 - verse) - wave) * 0.94, 0.14);
    } else {
        let c = vec2<f32>(0.62, -0.50) + sway;
        body = mercury_ball(p, c, 0.24 * verse + push * verse);
        body = mercury_join(body, mercury_ball(p, vec2<f32>(-0.80, 0.46) - sway, 0.20 * verse + push * verse), 0.05);
    }
    // drops and bodies give way to the words: they may touch a letter's edge, never cover it
    let near = smoothstep(0.03, 0.42, words_raw(v.uv, 5.2).a);
    body.x += 0.16 * near;
    var liquid = mercury_join(mercury_join(letters, drips, 0.022), blobs, 0.030);
    liquid = mercury_join(liquid, suit, 0.013);
    if verse > 0.02 {
        liquid = mercury_join(liquid, body, 0.06);
    }

    var sigil = vec2<f32>(9.0, 0.05);
    let grow = mercury_grow(l);
    if grow > 0.02 {
        let q = turn(p / (1.0 + 0.06 * sin(t * 0.4)), 0.05 * sin(t * 0.33));
        sigil = mercury_sigil(q, grow, l.bass, f32(i32(l.cut.x) % 2));
    }
    return vec4<f32>(liquid, sigil);
}

// The studio the metal reflects. `r` is the mirrored direction: x right, y up, z towards the viewer.
fn mercury_room(r: vec3<f32>, p: vec2<f32>, l: LayerParams) -> vec3<f32> {
    let e = r.y + 0.10 * sin(r.x * 3.0 + p.x * 2.0 + l.travel * 0.25);
    // floor: black, a little light far below; sky: bright at the horizon, falling to black above
    var c = mix(vec3<f32>(0.012), vec3<f32>(0.30), smoothstep(-0.55, -1.0, e));
    let sky = mix(1.15, 0.05, smoothstep(-0.28, 0.55, e));
    c = mix(c, vec3<f32>(0.96, 0.98, 1.02) * sky, smoothstep(-0.36, -0.29, e));
    // a softbox above and two tall strips
    c += vec3<f32>(1.0, 0.98, 0.95) * 4.5 * smoothstep(0.62, 0.68, r.y) * smoothstep(0.90, 0.80, r.y) * smoothstep(0.62, 0.45, abs(r.x + 0.1));
    let az = atan2(r.x, r.z);
    c += vec3<f32>(1.0) * 3.0 * smoothstep(0.10, 0.05, abs(az - 1.25)) * smoothstep(0.8, 0.4, abs(r.y));
    c += vec3<f32>(1.0) * 2.0 * smoothstep(0.07, 0.03, abs(az + 1.05)) * smoothstep(0.8, 0.4, abs(r.y));
    // the cover's colours as lamps from the sides
    c += lamp(0) * 3.2 * exp(-pow((az - 1.9) / 0.32, 2.0)) + lamp(2) * 3.0 * exp(-pow((az + 1.75) / 0.30, 2.0));
    c += lamp(3) * 1.6 * exp(-pow((r.y + 0.75) / 0.16, 2.0)) * smoothstep(0.1, 0.7, r.z + 0.4);
    return c;
}

// Surface normal of a rounded shape from the gradient of its distance.
fn mercury_normal(g: vec2<f32>, d: f32, round_: f32) -> vec3<f32> {
    let edge = 1.0 - clamp(-d / max(round_, 1e-3), 0.0, 1.0);
    let xy = g / max(length(g), 0.6) * edge * 0.985;
    return vec3<f32>(xy, sqrt(max(1.0 - dot(xy, xy), 0.0)));
}

// Slow swell over large faces so they never look flat.
fn mercury_swell(p: vec2<f32>, t: f32) -> vec2<f32> {
    let a = sin(p.x * 7.0 + 1.6 * sin(p.y * 5.0 + t * 0.5) + t * 0.7);
    let b = sin(p.y * 9.0 + 1.4 * sin(p.x * 6.0 - t * 0.4) - t * 0.6);
    let c = sin((p.x + p.y) * 13.0 + 2.0 * a + t * 0.9);
    return vec2<f32>(a + 0.5 * c, b - 0.5 * c);
}

// The cover as a foil balloon: `q` is -1..1 over its face. Returns light and coverage.
fn mercury_balloon(p: vec2<f32>, c: vec2<f32>, size: f32, roll: f32, yaw: f32, soft: f32, l: LayerParams) -> vec4<f32> {
    var q = turn(p - c, roll) / size;
    q.x /= cos(yaw);
    if abs(q.x) > 1.25 || abs(q.y) > 1.25 {
        return vec4<f32>(0.0);
    }
    // seams pulled in between the corners, like a real foil balloon
    let pinch = 0.055;
    let w = vec2<f32>(1.0 - pinch * (1.0 - q.y * q.y), 1.0 - pinch * (1.0 - q.x * q.x));
    let e = abs(q) / w;
    let d2 = max(e - vec2<f32>(0.90), vec2<f32>(0.0));
    let edge = length(d2) + min(max(e.x, e.y), 0.90);
    let aa = max(soft, 1.5 * pixel() / size);
    let cover_ = smoothstep(1.0 + aa, 1.0 - aa, edge);
    if cover_ <= 0.0 {
        return vec4<f32>(0.0);
    }
    // the belly, and wrinkles that run in from the seams
    let f = clamp(e, vec2<f32>(0.0), vec2<f32>(1.0));
    let steep = pow(f, vec2<f32>(4.0));
    let ax = q.y * 15.0 + 1.3 * sin(q.y * 7.0);
    let ay = q.x * 15.0 + 1.3 * sin(q.x * 6.0 + 1.0);
    let wx = sin(ax) * smoothstep(0.55, 1.0, f.x) * (1.0 - steep.x * 0.6);
    let wy = sin(ay) * smoothstep(0.55, 1.0, f.y) * (1.0 - steep.y * 0.6);
    let ripple = 0.05 * mercury_swell(q * 0.35, l.time * 0.6);
    var n2 = sign(q) * steep * 0.80 + vec2<f32>(wy, wx) * 0.26 + ripple + vec2<f32>(sin(yaw), 0.0);
    n2 = turn(n2, -roll);
    n2 *= min(1.0, 0.98 / max(length(n2), 1e-3));
    let n = vec3<f32>(n2, sqrt(max(1.0 - dot(n2, n2), 0.0)));
    let r = reflect(normalize(vec3<f32>(p * 0.5, -1.0)), n);
    let at = on_disc(q * 0.97 - n2 * 0.015);
    // a dark cover is printed brighter, so it can be made out on the metal
    let mean = luma(soft_at(vec2<f32>(0.3, 0.3)) + soft_at(vec2<f32>(0.7, 0.3)) + soft_at(vec2<f32>(0.5, 0.5)) + soft_at(vec2<f32>(0.3, 0.7)) + soft_at(vec2<f32>(0.7, 0.7))) * 0.2;
    let ink = select(image_at(at), soft_at(at), soft > 0.03) * clamp(0.2 / max(mean, 0.01), 1.0, 2.6);
    let room = mercury_room(r, p, l);
    let fres = 0.05 + 0.9 * pow(1.0 - n.z, 3.0);
    let key = 0.30 + 1.05 * sat(dot(n, normalize(vec3<f32>(-0.35, 0.65, 0.75))));
    // printed foil: the print takes the light, and tints what it mirrors
    // the foil mirrors the room and the print only takes part of it, so a nearly black cover still reads as metal
    let inkl = luma(ink);
    var col = ink * key * 1.15 + room * (ink * 0.55 + 0.035) * 0.75 + room * fres * 0.8 + room * 0.14 * (1.0 - sat(inkl * 1.6)) * (0.45 + 0.55 * key);
    col += vec3<f32>(1.0, 0.97, 0.92) * 1.4 * pow(sat(dot(r, normalize(vec3<f32>(-0.35, 0.65, 0.75)))), 28.0);
    col *= (0.45 + 0.55 * smoothstep(1.0, 0.93, edge)) * (1.0 - 0.85 * smoothstep(0.80, 0.95, f.x * f.y));
    return vec4<f32>(col, cover_);
}

@fragment
fn fs_mercury(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let p = centred(v.uv);
    let t = l.time;
    let hook = l.cut.w;
    let calm = l.focus;
    let k = i32(l.cut.x) % 4;

    let mid_y = 0.5 - 0.5 * (l.text_box.y + l.text_box.w);

    // the room behind: black, one slow beam, the light of the words on the haze
    let sx = sin(l.travel * 0.06 + 1.0) * 0.9;
    let beam = exp(-pow((p.x - sx - p.y * 0.35) / 0.34, 2.0)) * smoothstep(-0.7, 0.5, p.y);
    var col = vec3<f32>(0.0015, 0.0015, 0.002) + mix(vec3<f32>(0.8, 0.85, 1.0), lamp(0), 0.45) * beam * 0.05;
    col += halo_at(v.uv) * 0.035;
    // words darken the room behind them, so they stand clear (the metal near them gets its own moat below)
    col *= 1.0 - 0.80 * smoothstep(0.02, 0.45, words_lod(v.uv + vec2<f32>(0.0, -0.006), 5.0).a);

    // the cover balloon: off to the side and a little out of focus in the verse, centre stage in the break
    let away = select(vec2<f32>(0.62, 0.235), vec2<f32>(-0.62, 0.235), k == 1);
    let c = mix(away + vec2<f32>(0.03 * sin(t * 0.23), 0.02 * sin(t * 0.31)), vec2<f32>(0.0, 0.012 * sin(t * 0.8)), calm);
    let size = mix(0.185, 0.335 + 0.012 * l.beat, calm);
    let there = (1.0 - hook * (1.0 - calm)) * select(1.0, 0.0, l.knobs.w > 0.5);
    let metal = mercury_metal(l);

    let texel = 1.0 / vec2<f32>(textureDimensions(t_sim4));
    let f0 = textureSampleLevel(t_sim4, s_linear, v.uv, 0.0);
    let e = texel * 1.25;
    let fx = textureSampleLevel(t_sim4, s_linear, v.uv + vec2<f32>(e.x, 0.0), 0.0) - textureSampleLevel(t_sim4, s_linear, v.uv - vec2<f32>(e.x, 0.0), 0.0);
    let fy = textureSampleLevel(t_sim4, s_linear, v.uv - vec2<f32>(0.0, e.y), 0.0) - textureSampleLevel(t_sim4, s_linear, v.uv + vec2<f32>(0.0, e.y), 0.0);
    let step_ = 2.0 * e.y;
    let eye = normalize(vec3<f32>(p * 0.45, -1.0));
    let px = pixel();

    // the sigil
    let sd = f0.z;
    if sd < 0.02 {
        let n = mercury_normal(vec2<f32>(fx.z, fy.z) / step_, sd, f0.w);
        var m = mercury_room(reflect(eye, n), p, l);
        // held back, and gone at the razor tips, where it would only flicker
        m = min(m * 0.8, vec3<f32>(2.2)) * smoothstep(0.0012, 0.006, f0.w) * metal;
        // thorns that stand behind a verse keep quiet
        m *= mix(1.0, 0.22, step(0.5, l.knobs.y) * (1.0 - hook) * l.extra.y);
        // a thin, soft contact shadow hugging the words: the metal stays bright, only its edge dips
        m *= 1.0 - 0.9 * smoothstep(0.16, 0.55, words_lod(v.uv, 2.0).a);
        // and a wider, softer shade around the words, so the letters stay the brightest thing in the frame
        m *= 1.0 - 0.74 * smoothstep(0.06, 0.32, words_lod(v.uv, 4.6).a);
        // the whole block of lines stands on dimmer metal, so letter and thorn never match
        let bq = abs(v.uv - (l.text_box.xy + l.text_box.zw) * 0.5) - (l.text_box.zw - l.text_box.xy) * 0.5;
        m *= 1.0 - 0.5 * smoothstep(0.05, -0.05, max(bq.x, bq.y)) * smoothstep(0.02, 0.2, l.text_box.z - l.text_box.x);
        col = mix(col, m, smoothstep(px, -px, sd));
    }
    if there > 0.01 {
        let b = mercury_balloon(p, c, size * 1.0, mix(0.16, 0.05 * sin(t * 0.4), calm) * select(1.0, -1.0, k == 1), mix(0.35, 0.22 * sin(t * 0.5), calm), mix(0.028, 0.0, smoothstep(0.3, 0.9, calm)), l);
        // it dips where words cross it
        let dip = 1.0 - 0.8 * smoothstep(0.03, 0.35, words_lod(v.uv, 4.4).a);
        col = mix(col, b.rgb * mix(0.55, 1.0, calm) * dip, b.a * there);
    }

    // words shade what is behind them, so they always stand clear
    let w = textureSampleLevel(t_dye, s_linear, v.uv, 0.0);

    // the liquid
    let d = f0.x;
    let crisp = words_at(v.uv);
    let solid = smoothstep(0.25, 0.85, crisp.a);
    if d < 0.02 || solid > 0.0 {
        let g = vec2<f32>(fx.x, fy.x) / step_;
        let letter = smoothstep(0.35, 0.75, w.a + textureSampleLevel(t_sim3, s_linear, v.uv, 0.0).g);
        var n = mercury_normal(g, d, f0.y);
        let swell = mercury_swell(p, l.travel * 0.5) * mix(0.10, 0.12, letter) * n.z;
        n = normalize(vec3<f32>(n.xy + swell, n.z));
        // letter faces are chrome: the normal tilts across each face, so the reflection sweeps the room
        // (floor, horizon, softbox) and a horizon line drifts through the words
        let face_in = letter * smoothstep(0.004, 0.02, -d);
        let hz = (p.y - mid_y) * 8.5 + l.pace.y * 0.45;
        let tilt = vec2<f32>(0.28 * sin(p.x * 6.0 - l.pace.y * 0.3 + 0.8), 0.64 * sin(hz));
        n = normalize(vec3<f32>(n.xy + tilt * face_in, n.z));
        let r = reflect(eye, n);
        var m = mercury_room(r, p, l);
        // drops carry the cover on their face
        let tq = r.xy / max(r.z, 0.05) * 0.62;
        // what has run off the letters is bright quicksilver, not a dark hole
        let ran = textureSampleLevel(t_sim3, s_linear, v.uv, 0.0).g;
        let molten = sat(ran * 5.0) * (1.0 - smoothstep(0.6, 0.9, w.a));
        let on = smoothstep(1.0, 0.86, max(abs(tq.x), abs(tq.y))) * step(0.05, r.z) * (1.0 - letter) * (1.0 - molten) * (1.0 - sat((w.a + ran) * 3.0));
        let pool = k == 2 && p.y < -0.2;
        let print = mix(soft_at(on_disc(tq)), image_at(on_disc(tq)), smoothstep(0.08, 0.2, f0.y));
        m = mix(m, select(print, soft_at(on_disc(tq)) * 0.6, pool) * 1.5 + 0.01, on);
        // letters: a lit face inside the chrome rim, and a gleam that runs along the line
        // melted metal has no print of its own
        let ink = mix(vec3<f32>(0.8), linear(w.rgb / max(w.a, 0.02)), smoothstep(0.05, 0.4, w.a));
        let gleam = exp(-pow((p.x + p.y * 0.5 - (fract(l.travel * 0.10) * 3.6 - 1.8)) / 0.10, 2.0));
        let face = smoothstep(0.45, 0.95, n.z);
        let chrome = min(m, vec3<f32>(3.2));
        // dark accents just inside the bevel keep every outline sharp
        let bevel = mix(0.55, 1.0, smoothstep(0.0, 0.012, -d));
        let lit = (chrome * (0.60 + 0.40 * ink) + ink * (0.42 + 0.22 * face) + vec3<f32>(1.3) * gleam * face) * bevel;
        m = mix(m, lit, max(letter, solid));
        m = mix(m, min(m, vec3<f32>(2.5)) * 0.8 + vec3<f32>(0.34, 0.35, 0.37) * (0.35 + 0.65 * sat(0.55 + n.y)), molten);
        // Coloured metal burns out to a pale highlight, so letters stay as bright as chrome.
        m = mix(pow(max(m, vec3<f32>(0.0)), vec3<f32>(select(1.35, 1.0, l.knobs.x < 0.5))) * metal, m, smoothstep(2.4, 5.0, luma(m)) * 0.5);
        col = mix(col, m, max(smoothstep(px, -px, d), solid));
    }
    return vec4<f32>(col, 1.0);
}
