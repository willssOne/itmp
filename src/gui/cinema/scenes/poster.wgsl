// Fly Poster: the wall and its sheets are painted in poster.rs (into the words texture). Here they become
// physical: fine sharp creases, trapped bubbles, vertical glue wrinkles, the wet paste right after a slap, a hard flash
// with quick falloff, and in the hook's second lines one poster pasted edge to edge along a wall seen at a steep angle.
// Helpers are prefixed po_. po_note has the frame's numbers.

// What the painter says about the frame: the kind of picture (0 sheet, 1 montage, 2 rows), the sheet's middle and half
// size, its turn, a number per sheet, poses since it landed, and how far the rows have run.
fn po_note(i: i32) -> f32 {
    return b_layer[0].notes[i / 4][i % 4];
}

// The painting at uv, as the display should show it (linear).
fn po_art(uv: vec2<f32>, lod: f32) -> vec3<f32> {
    let res = b_layer[0].res;
    let q = clamp(uv, vec2<f32>(0.5) / res, vec2<f32>(1.0) - vec2<f32>(0.5) / res);
    return words_lod(q, lod).rgb;
}

// Undoes the film pass's tone curve, so the inks arrive on screen as printed.
fn po_film(c: vec3<f32>) -> vec3<f32> {
    let y = min(c, vec3<f32>(0.93));
    let a = 2.43 * y - 2.51;
    let b = 0.59 * y - 0.03;
    let d = sqrt(max(b * b - 4.0 * a * 0.14 * y, vec3<f32>(0.0)));
    return max((-b - d) / (2.0 * a), vec3<f32>(0.0)) / 0.72;
}

// The relief of pasted paper at q (frame units): x = shade (light from the upper left), y = gloss on ridges.
fn po_relief(q: vec2<f32>, seed: f32) -> vec2<f32> {
    var shade = 0.0;
    var gloss = 0.0;
    let wig = noise2(q * 11.0 + seed) - 0.5;
    let fine = noise2(q * 47.0 + seed * 3.0) - 0.5;
    // sharp creases: short straight folds, one side lit, one in shadow
    for (var i = 0; i < 9; i++) {
        let r = rand23(vec2<i32>(i * 13 + 1, i32(seed * 7.0) + 5));
        let r2 = rand23(vec2<i32>(i * 29 + 3, i32(seed * 11.0) + 9));
        let c = vec2<f32>((r.x - 0.5) * 1.6, (r.y - 0.5) * 0.9);
        let a = r.z * PI;
        let o = turn(q - c, a);
        let len = 0.05 + 0.2 * r2.x;
        let along = 1.0 - smoothstep(len * 0.3, len, abs(o.x));
        if along <= 0.0 {
            continue;
        }
        let d = o.y + wig * 0.012 + fine * 0.004;
        let w = 0.003 + 0.006 * r2.y;
        let k = along * along * exp(-abs(d) / w);
        shade += sign(d) * k * (0.5 + 0.5 * r2.z) * select(-1.0, 1.0, turn(vec2<f32>(0.0, 1.0), -a).y > 0.0);
        gloss += exp(-abs(d) / 0.0016) * along;
    }
    // glue wrinkles: long vertical ridges where the brush pushed the paper
    for (var i = 0; i < 4; i++) {
        let r = rand23(vec2<i32>(i * 17 + 2, i32(seed * 5.0) + 31));
        let x = (r.x - 0.5) * 1.6;
        let dx = q.x - x + wig * 0.03 + (noise1(q.y * 9.0 + r.y * 40.0) - 0.5) * 0.018;
        let span = 1.0 - smoothstep(0.1, 0.25, abs(q.y - (r.y - 0.5) * 0.8));
        let w = 0.006 + 0.008 * r.z;
        let k = dx / w;
        shade += -k * exp(-k * k) * 1.1 * span;
        gloss += exp(-k * k * 6.0) * span * 0.5;
    }
    // trapped bubbles: small domes
    let cell = q / 0.14 + vec2<f32>(seed * 3.7, seed);
    let ci = floor(cell);
    let h = rand23(vec2<i32>(ci));
    if h.x > 0.72 {
        let o = (fract(cell) - 0.5 - (h.yz - 0.5) * 0.45) * vec2<f32>(1.0, 0.75);
        let rad = 0.07 + 0.11 * fract(h.x * 17.0);
        let d = length(o) / rad;
        if d < 1.3 {
            let dome = 1.0 - smoothstep(0.75, 1.3, d);
            shade += dot(o / rad, vec2<f32>(-0.7, -0.7)) * dome * 1.0;
            gloss += exp(-dot(o / rad - vec2<f32>(-0.35, -0.35), o / rad - vec2<f32>(-0.35, -0.35)) * 18.0) * 1.6;
        }
    }
    return vec2<f32>(shade, gloss);
}

// Printed colour under the light: creases shade it, gloss lifts even the blacks, fibre speckles it.
fn po_paper(c: vec3<f32>, q: vec2<f32>, seed: f32, amount: f32, px: vec2<f32>) -> vec3<f32> {
    // creased, badly creased or smooth
    let worn = b_layer[0].knobs.z;
    let r = po_relief(q, seed) * select(1.0, select(2.3, 0.0, worn > 1.5), worn > 0.5);
    var out = c * (1.0 + clamp(r.x, -1.0, 1.0) * 0.11 * amount);
    out += vec3<f32>(0.009 * max(r.x, 0.0) + 0.022 * r.y) * amount;
    let fib = rand2(vec2<i32>(px * 0.75)) - 0.5 + (noise2(px * vec2<f32>(0.09, 0.5)) - 0.5) * 0.7;
    out *= 1.0 + 0.045 * fib;
    return out;
}

@fragment
fn fs_poster(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let asp = aspect();
    let mode = i32(po_note(0) + 0.5);
    let centre = vec2<f32>(po_note(1), po_note(2));
    let half = vec2<f32>(po_note(3), po_note(4));
    let rot = po_note(5);
    let seed = floor(po_note(6) + 0.5);
    let n = po_note(7);
    let p = centred(v.uv);
    var col: vec3<f32>;
    if mode == 2 {
        // the wall in steep perspective: a plane turned about its upright axis, seen by a camera at distance D
        let run = po_note(8);
        let side = select(-1.0, 1.0, fract(seed * 0.5) > 0.25);
        let ang = side * (0.56 - 0.1 * run);
        let ca = cos(ang);
        let sa = sin(ang);
        let D = 1.6;
        // the ray (p.x, p.y, -D) from (0, 0, D) meets the plane z = x * tan(ang)
        let t = D / (D + p.x * sa / ca);
        let X = p.x * t / ca * 1.0;
        let Y = p.y * t;
        let tw = asp * 0.86;
        let th = 0.86;
        let at = vec2<f32>(X / tw + 0.5 + side * 0.04 * run, 0.5 - Y / th);
        let id = floor(at);
        let f = fract(at);
        let k = rand23(vec2<i32>(id) + vec2<i32>(50, 50));
        // each sheet is a hair crooked against its neighbours
        var local = (f - 0.5) * vec2<f32>(tw, th);
        local = turn(local, (k.x - 0.5) * 0.025 * step(0.5, abs(id.x) + abs(id.y)));
        let uvt = local / vec2<f32>(tw * 0.992, th * 0.99) + 0.5;
        let lod = max(log2(max(t / min(ca, 1.0) / 0.86, 1.0)), 0.0);
        col = po_art(uvt, lod);
        col = po_paper(col, local, seed + id.x * 3.0 + id.y * 7.0, 0.85, v.position.xy);
        let edge = min(min(uvt.x, 1.0 - uvt.x) * tw, min(uvt.y, 1.0 - uvt.y) * th);
        let gap = 1.0 - smoothstep(-0.001, 0.0015 * t, edge);
        col = mix(col, vec3<f32>(0.035, 0.03, 0.028), gap);
        col *= 1.0 - 0.45 * (1.0 - smoothstep(0.0, 0.025, edge)) * step(0.5, abs(id.y));
        // the flash sits on the middle sheet; the wall falls away into the dark
        let d = vec2<f32>(p.x * 0.72, p.y);
        col *= (1.06 - 0.55 * smoothstep(0.25, 1.0, length(d))) / (1.0 + 0.9 * max(t - 1.0, 0.0));
        col *= 1.0 - 0.45 * step(0.5, abs(id.y));
    } else {
        col = po_art(v.uv, 0.0);
        // sheet space, y up
        let o = turn((v.uv - centre) * vec2<f32>(asp, 1.0), -rot) * vec2<f32>(1.0, -1.0);
        let e = half * vec2<f32>(asp, 1.0);
        let inside = step(abs(o.x), e.x) * step(abs(o.y), e.y);
        if mode == 1 {
            col = po_paper(col, p, seed, 0.9, v.position.xy);
        } else if inside > 0.5 {
            col = po_paper(col, o, seed, 1.0, v.position.xy);
        } else {
            col = po_paper(col, p * 1.3 + vec2<f32>(0.3, 0.1), seed + 20.0, 1.3, v.position.xy);
        }
        // the wet paste just after the slap: broad, soft brush marks that shine and dry
        if n < 8.0 && (inside > 0.5 || mode == 1) {
            let wet = 1.0 - n / 8.0;
            let s = turn(p, 0.12 + (rand1(seed) - 0.5) * 0.3);
            let broad = smoothstep(0.5, 0.8, noise2(vec2<f32>(s.x * 9.0 + seed, s.y * 1.3)));
            let bristle = noise2(vec2<f32>(s.x * 110.0 + seed, s.y * 5.0));
            col += (vec3<f32>(0.004) + col * 0.07) * broad * smoothstep(0.35, 0.9, bristle) * wet;
            col *= 1.0 - 0.05 * broad * wet;
        }
        // drips of paste under the bottom edge
        if mode == 0 && o.y < -e.y && o.y > -e.y - 0.1 {
            let k = floor(o.x / 0.09 + seed);
            let r = rand23(vec2<i32>(i32(k), i32(seed)));
            if r.x > 0.55 {
                let x = (fract(o.x / 0.09 + seed) - 0.3 - 0.4 * r.y) * 0.09;
                let len = (0.015 + 0.06 * r.z) * clamp(n / 14.0, 0.2, 1.0);
                let y = -e.y - o.y;
                let wid = 0.0035 + 0.002 * r.y;
                let dd = length(vec2<f32>(x, max(y - len, 0.0))) - wid * (0.8 + 0.5 * smoothstep(len - 0.01, len, y));
                let m = 1.0 - smoothstep(-0.001, 0.001, dd);
                let lit = exp(-pow((x + wid * 0.35) / (wid * 0.3), 2.0));
                col = mix(col, col * 0.55 + vec3<f32>(0.04, 0.036, 0.028) + vec3<f32>(0.3) * lit, m * 0.85);
            }
        }
        // the flash: hard and bright in the middle, falling off quickly, a little warmer to the upper left
        let d = (p - vec2<f32>(-0.18, 0.1)) * vec2<f32>(0.75, 1.0);
        let r2 = dot(d, d);
        var light = 0.5 + 0.56 * exp(-r2 * 1.7);
        if inside > 0.5 || mode == 1 {
            light = 0.74 + 0.32 * exp(-r2 * 1.5);
        }
        col *= light;
    }
    // the light in the street: a flash, a sodium lamp, or dusk
    if l.knobs.y == 1.0 {
        col = luma(col) * vec3<f32>(1.45, 0.72, 0.16) * 0.75 + col * vec3<f32>(0.42, 0.24, 0.10);
    } else if l.knobs.y == 2.0 {
        col = col * vec3<f32>(0.42, 0.62, 1.05);
    }
    col *= 1.0 + 0.025 * l.beat;
    return vec4<f32>(po_film(col), 1.0);
}
