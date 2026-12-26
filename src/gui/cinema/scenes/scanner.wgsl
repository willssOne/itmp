// Scanner: the cover and the words on a flatbed scanner, dragged while the lamp runs.
// It really scans: two memory plates keep the picture, and only the rows the lamp passed since the last frame are exposed
// again, each from where the page lay at that moment. New compositions therefore arrive with the lamp instead of a cut.
// All names are prefixed scanner_.

struct ScannerHand {
    row: f32,        // which row of the page lies over the lamp
    dx: f32,         // how far the page has slipped sideways
    fast: f32,       // how fast it is being moved: the colours come apart there
    still: f32,      // 1 where the page moves along with the lamp (long streaks)
}

fn scanner_state(i: i32) -> vec4<f32> {
    return textureSampleLevel(t_flow, s_linear, vec2<f32>((f32(i) + 0.5) / 4.0, 0.5), 0.0);
}

fn scanner_amount() -> f32 {
    let l = b_layer[0];
    let k = l.knobs.y;
    let own = select(select(1.0, 0.32, k > 0.5), 1.75, k > 1.5);
    return own * mix(0.6, 1.0, smoothstep(0.2, 0.7, l.pace.x));
}

// The hand's movement during one pass, as a function of the row the lamp is at: a chain of short gestures
// (held still, carried along with the lamp, shaken, jerked), so rows are stretched, squeezed, waved and torn.
fn scanner_hand(y: f32, pass_no: f32, amount: f32) -> ScannerHand {
    var out: ScannerHand;
    let n = 9;
    var acc = 0.0;
    var total = 0.0;
    var top = -0.02;
    var dx = 0.0;
    var fast = 0.0;
    var still = 0.0;
    var at = 0.0;
    for (var i = 0; i < n; i++) {
        let r = rand23(vec2<i32>(i * 7 + 3, i32(pass_no) * 13 + 5));
        let q = rand23(vec2<i32>(i * 11 + 1, i32(pass_no) * 17 + 9));
        let len = 0.035 + 0.17 * r.x * r.x;
        var speed = 1.0;
        let kind = r.y;
        let mild = sat(amount);
        if kind < 0.33 {
            speed = mix(1.0, 0.05, mild);
        } else if kind < 0.45 {
            speed = mix(1.0, 2.3, mild);
        }
        let inside = sat((y - top) / len);
        acc += inside * len * speed;
        total += len * speed;
        if y >= top && y < top + len {
            let f = inside;
            still = step(speed, 0.5);
            fast = abs(speed - 1.0) * 0.5;
            if kind > 0.45 && kind < 0.68 {
                // shaken: a zigzag that swells and dies
                let turns = 1.5 + floor(q.x * 4.0);
                let w = f * turns;
                let tri = abs(fract(w) * 2.0 - 1.0) * 2.0 - 1.0;
                let wave = mix(sin(w * TAU), tri, 0.35);
                dx += wave * sin(f * PI) * 0.055 * amount * (0.5 + q.y);
                fast = 0.9;
            } else if kind > 0.84 {
                // jerked aside and put back
                dx += (q.y - 0.5) * 0.34 * amount;
                fast = 0.35;
            }
            at = f;
        }
        top += len;
    }
    // past the last gesture the page lies still
    let rest = max(y - top, 0.0);
    acc += rest;
    total += max(1.02 - top, 0.0);
    out.row = (acc / max(total, 0.1)) * 1.04 - 0.02;
    // the slow drift of a hand that can't hold still
    dx += (noise1(y * 2.6 + pass_no * 5.3) - 0.5) * 0.14 * amount;
    dx += (noise1(y * 14.0 + pass_no * 3.1) - 0.5) * 0.014 * amount;
    out.dx = dx;
    out.fast = fast;
    out.still = still;
    return out;
}

// The lamp: where it is now (0 top .. 1 bottom), where it was a frame ago, the number of the pass, the picture it takes.
@fragment
fn fs_scanner_state(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let i = i32(v.uv.x * 4.0);
    let a = scanner_state(0);
    let b = scanner_state(1);
    let beats = select(4.0, 8.0, l.pace.x > 0.75);
    // it moves in time: a little push on every beat
    let c = l.pace.y - 0.11 * sin(TAU * l.pace.y);
    // the phase is summed up, so the lamp never leaps when the song changes pace
    let old = scanner_state(2);
    let first = b.w < 0.5;
    let step_by = c - old.y;
    var p = old.x + select(0.0, step_by / beats, step_by > 0.0 && step_by < 2.0);
    if first {
        p = c / beats;
    }
    p = p % 512.0;
    let no = floor(p);
    let f = fract(p);
    let down = abs(no - 2.0 * floor(no * 0.5)) < 0.5;
    let y = select(1.0 - f, f, down) * 1.12 - 0.06;
    let fresh = b.w < 0.5;
    if i == 0 {
        return vec4<f32>(y, select(a.x, y, fresh), no, select(0.0, 1.0, fresh));
    }
    if i == 1 {
        // the composition is chosen when a pass begins
        let shot = select(b.x, l.cut.x, fresh || abs(no - a.z) > 0.5);
        return vec4<f32>(shot, l.beat, b.y, 1.0);
    }
    if i == 2 {
        return vec4<f32>(p, c, 0.0, 1.0);
    }
    return vec4<f32>(0.0);
}

// Share of this row that the lamp has just passed.
fn scanner_lit(y: f32) -> bool {
    let s = scanner_state(0);
    if s.w > 0.5 {
        return true;
    }
    if abs(s.x - s.y) > 0.4 {
        return abs(y - s.x) < 0.02;
    }
    let e = 0.75 * pixel();
    return y >= min(s.x, s.y) - e && y <= max(s.x, s.y) + e;
}

// The kick knocks against the table while the row is read.
fn scanner_knock(y: f32) -> f32 {
    let s = scanner_state(0);
    let b = scanner_state(1);
    let f = sat((y - s.y) / select(s.x - s.y, 1.0e-4, abs(s.x - s.y) < 1.0e-4));
    let side = select(-1.0, 1.0, lucky(b_layer[0].hit.x, 5.0) > 0.5);
    return mix(b.z, b.y, f) * side * 0.03 * scanner_amount();
}

// One print of the cover: colour, and how much of the spot it covers. `q` in frame heights from its middle.
fn scanner_print(q0: vec2<f32>, size: f32, tilt: f32) -> vec4<f32> {
    let l = b_layer[0];
    let q = turn(q0, tilt) / size;
    let ia = select(1.0, clamp(l.image_px.x / max(l.image_px.y, 1.0), 0.5, 2.0), l.has_image > 0.5);
    let half_size = vec2<f32>(0.5 * ia, 0.5);
    let e = 1.5 * pixel() / size;
    // paper with a slightly uneven cut edge
    let rough = (noise1(q.y * 46.0 + 3.0) - 0.5) * 0.004;
    let d = half_size + 0.022 + rough - abs(q);
    let cov = sat(min(d.x, d.y) / e + 0.5);
    if cov <= 0.0 {
        return vec4<f32>(0.0);
    }
    let uv = vec2<f32>(q.x / ia + 0.5, 0.5 - q.y);
    let m = half_size - abs(q);
    let inked = sat(min(m.x, m.y) / e + 0.5);
    var c = image_at(clamp(uv, vec2<f32>(0.002), vec2<f32>(0.998)));
    c = mix(vec3<f32>(0.74, 0.73, 0.7), c, inked);
    return vec4<f32>(c, cov);
}

// What lies on the glass at `p` (centred, y up).
fn scanner_table(p: vec2<f32>, shot: f32, hook: f32) -> vec3<f32> {
    let l = b_layer[0];
    let lid = i32(l.knobs.x + 0.5);
    let asp = aspect();
    // the lid: black felt that swallows light, white foam, or the cover itself blown up
    var col = vec3<f32>(0.0035, 0.0037, 0.0045) * (0.6 + 0.8 * noise2(p * vec2<f32>(7.0, 3.0)));
    if lid == 1 {
        col = vec3<f32>(0.78, 0.785, 0.77) * (0.96 + 0.05 * noise2(p * 3.0));
    } else if lid == 2 {
        let big = soft_at(vec2<f32>(p.x / asp + 0.5, 0.5 - p.y / asp));
        col = vivid(big, 1.25) * 0.42 + wheel(0.1) * 0.015;
    }
    let k = i32(shot) % 4;
    let free = smoothstep(0.3, 0.9, l.focus);
    let right = mix(0.27 * asp, 0.0, free);
    var pr = vec4<f32>(0.0);
    if hook > 0.5 {
        pr = scanner_print(p - vec2<f32>(select(-0.1, 0.12, k % 2 == 0) * asp, 0.0), 1.16, select(0.05, -0.07, k % 2 == 0));
    } else if k == 0 {
        pr = scanner_print(p - vec2<f32>(right, 0.0), 0.84, -0.045);
    } else if k == 1 {
        pr = scanner_print(p - vec2<f32>(right * 0.72, -0.1), 1.5, 0.05);
    } else if k == 2 {
        // put down three times on the way across
        for (var i = 0; i < 3; i++) {
            let fi = f32(i) - 1.0;
            let one = scanner_print(p - vec2<f32>(right + fi * mix(0.2, 0.52, free), -fi * 0.25), 0.52, 0.03 * fi);
            pr = mix(pr, one, one.a);
        }
    } else {
        pr = scanner_print(p - vec2<f32>(right, 0.03), 1.06, 0.16);
    }
    // the print lifts at its edge: a soft shadow on a light lid
    col = mix(col, pr.rgb, pr.a);
    return col;
}

// Memory: the page, as scanned.
@fragment
fn fs_scanner_page(v: Full) -> @location(0) vec4<f32> {
    let keep = dye_at(v.uv);
    if !scanner_lit(v.uv.y) {
        return keep;
    }
    let l = b_layer[0];
    let s = scanner_state(0);
    let b = scanner_state(1);
    let amount = scanner_amount() * mix(1.0, 1.35, l.cut.w);
    let hook = step(0.5, l.cut.w);
    let h = scanner_hand(v.uv.y, s.z, amount);
    let knock = scanner_knock(v.uv.y);
    var col = vec3<f32>(0.0);
    let p = centred(v.uv);
    // the three colours are read one after the other, so a moving page puts them out of register
    let gap = 0.0012 + 0.0065 * h.fast * sat(amount);
    for (var c = 0; c < 3; c++) {
        let fc = f32(c) - 1.0;
        let q = vec2<f32>(p.x - h.dx - knock - fc * gap * 0.8, 0.5 - h.row - fc * gap);
        let t = scanner_table(q, b.x, hook);
        col[c] = t[c];
    }
    // the sensor: fine columns, and a little noise in the rows
    let column = rand1(v.uv.x * l.res.x * 0.5 + 9.0);
    col *= 0.985 + 0.03 * column;
    return vec4<f32>(col, h.still);
}

// Memory: the type, as scanned; how much ink each of the three colours saw.
@fragment
fn fs_scanner_type(v: Full) -> @location(0) vec4<f32> {
    let keep = textureSampleLevel(t_sim2, s_linear, v.uv, 0.0);
    if !scanner_lit(v.uv.y) {
        return keep;
    }
    let l = b_layer[0];
    let s = scanner_state(0);
    let tb = l.text_box;
    let y = v.uv.y;
    let amount = scanner_amount();
    let hook = l.cut.w;
    let tall = max(tb.w - tb.y, 0.05);
    let h = scanner_hand(y, s.z + 40.0, amount);
    let knock = scanner_knock(y);
    var cov = vec3<f32>(0.0);
    // distance outside the lines, up (-) or down (+)
    let out = select(select(0.0, y - tb.w, y > tb.w), y - tb.y, y < tb.y);
    let goes = select(-1.0, 1.0, rand1(s.z + 77.0) > 0.35);
    let reach = mix(0.42 + 0.5 * rand1(s.z + 31.0), 2.0, step(0.5, hook)) * mix(0.55, 1.0, sat(amount));
    var on = 1.0;
    if hook < 0.5 && out * goes < 0.0 {
        on = 0.0;
    }
    if abs(out) > reach {
        on = 0.0;
    }
    if on <= 0.0 || l.extra.y < 0.02 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    // outside the lines the page travels with the lamp: bands of rows held for a long time, letters pulled into columns
    let cell = floor(y * 7.0 + 0.6 * sin(y * 9.0 + s.z));
    let r = rand23(vec2<i32>(i32(cell) + 50, i32(s.z) * 3 + 1));
    let f = fract(y * 7.0 + 0.6 * sin(y * 9.0 + s.z));
    var row = y;
    if out != 0.0 {
        let edge = select(tb.y, tb.w, out > 0.0);
        let into = select(1.0, -1.0, out > 0.0);
        if hook > 0.5 {
            row = tb.y + tall * (0.12 + 0.76 * pow(r.x, 1.8)) + (f - 0.5) * tall * mix(0.02, 0.3, r.y * r.y);
        } else {
            row = edge + into * min(tall * 0.3, 0.085) - into * abs(out) * (0.03 + 0.1 * r.y);
        }
    }
    let gap = 0.0012 + 0.006 * h.fast * sat(amount);
    let wide = h.dx * select(0.75, 0.4, hook > 0.5) * smoothstep(0.0, 0.08, abs(out)) + knock;
    for (var c = 0; c < 3; c++) {
        let fc = f32(c) - 1.0;
        cov[c] = words_at(vec2<f32>(v.uv.x - (wide + fc * gap) / aspect(), row - fc * gap)).a;
    }
    // the ink thins out along the streak
    let thin = mix(1.0 - 0.6 * abs(out) / reach, 1.0, step(0.5, hook));
    return vec4<f32>(cov * thin, 1.0);
}

// Dust, a hair or two, greasy fingers: things on the glass, seen when light rakes over them. x: specks and hair, y: smears
fn scanner_dirt(p: vec2<f32>) -> vec2<f32> {
    var speck = 0.0;
    for (var i = 0; i < 2; i++) {
        let sc = select(9.0, 27.0, i == 1);
        let q = p * sc + f32(i) * 7.7;
        let r = rand23(vec2<i32>(floor(q)) + i * 91);
        if r.x > 0.8 + 0.17 * noise2(p * 2.3 + 4.0) {
            let d = length((fract(q) - 0.2 - 0.6 * r.yz) * vec2<f32>(1.0, 0.7 + r.y));
            let size = select(0.018, 0.045, i == 1) * (0.4 + 1.2 * r.z * r.z);
            speck += smoothstep(size, size * 0.4, d) * (0.3 + 0.7 * r.y);
        }
    }
    // hairs: short pieces of bent circles
    for (var i = 0; i < 4; i++) {
        let r = rand23(vec2<i32>(i * 5 + 2, 640));
        let c = vec2<f32>((r.x - 0.5) * aspect() * 1.1, r.y - 0.5);
        let rad = 0.03 + 0.05 * r.z;
        let d = p - c;
        let a = atan2(d.y, d.x) / TAU + 0.5;
        let bend = rad * (1.0 + 0.5 * sin(a * 7.0 + r.x * 20.0) + 0.5 * a);
        let on = smoothstep(0.0, 0.02, fract(a + r.x)) * smoothstep(0.3, 0.27, fract(a + r.x));
        speck += sat(1.2 - abs(length(d) - bend) / (pixel() * 1.1)) * on * 0.75;
    }
    var smear = 0.0;
    for (var i = 0; i < 4; i++) {
        let r = rand23(vec2<i32>(i * 9 + 4, 77));
        let c = vec2<f32>((r.x - 0.5) * aspect(), (r.y - 0.5) * 0.85);
        let q = turn(p - c, (r.z - 0.5) * 1.6) / vec2<f32>(0.036, 0.052);
        let d = length(q);
        if d < 1.3 {
            let n = noise2(q * 2.1 + r.xy * 30.0);
            let ridge = sin((length(q - vec2<f32>(0.0, -0.35)) + n * 0.35) * 34.0) * 0.5 + 0.5;
            smear += ridge * smoothstep(1.05, 0.7, d) * (0.35 + 0.65 * noise2(q * 3.0 + 9.0));
        }
    }
    smear += 0.22 * smoothstep(0.55, 0.85, noise2(turn(p, 0.5) * vec2<f32>(1.3, 9.0)));
    return vec2<f32>(speck, smear);
}

// Which inks the page is printed with.
fn scanner_ink(c: vec3<f32>, kind: i32, lid: i32) -> vec3<f32> {
    if kind == 0 {
        // a scanner's punchy colours
        let y = luma(c);
        let k = smoothstep(0.0, 0.55, y);
        return vivid(c, 1.2) * mix(0.8, 1.7, k);
    }
    let g = pow(sat(luma(c)), 0.4545);
    let hard = smoothstep(0.1, 0.8, g);
    if kind == 1 {
        return vec3<f32>(hard * hard * 0.95 + 0.002);
    }
    let ink = lamp(0);
    if lid == 1 {
        return mix(ink * vec3<f32>(0.62), vec3<f32>(0.8), hard);
    }
    return ink * hard * hard * 0.85 + vec3<f32>(0.65) * smoothstep(0.72, 1.0, hard) * hard;
}

@fragment
fn fs_scanner(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let lid = i32(l.knobs.x + 0.5);
    let ink = i32(l.knobs.z + 0.5);
    let light = lid == 1;
    let s = scanner_state(0);
    let p = centred(v.uv);
    let tb = l.text_box;

    var col = scanner_ink(dye_at(v.uv).rgb, ink, lid);
    let hook = l.cut.w;
    // quiet round the words that are being sung
    let bx = max(abs(v.uv - 0.5 * (tb.xy + tb.zw)) - 0.5 * (tb.zw - tb.xy), vec2<f32>(0.0)) * vec2<f32>(aspect(), 1.0);
    let calm = sat(l.extra.y * 2.0) * (1.0 - smoothstep(0.0, 0.16, length(bx)));
    let near = words_lod(v.uv, 5.0).a;
    // the page was wiped off the glass right behind them, a few rows at a time: strips with torn ends that hug the words
    let rows = v.uv.y * 34.0 + 0.6 * sin(v.uv.y * 19.0);
    let cell = floor(rows);
    let nick = (rand2(vec2<i32>(i32(cell), i32(l.cut.x) + 5)) - 0.5) * 0.05 / aspect();
    let coarse = 5.4 + log2(max(l.res.y, 100.0) / 1080.0);
    let mid = v.uv.y + (cell + 0.5 - rows) / 34.0;
    let hug = words_lod(vec2<f32>(v.uv.x + nick, mid), coarse).a;
    let wiped = smoothstep(0.008, 0.016, hug);
    let hush = max(calm * select(0.35, 0.0, light), wiped);
    if light {
        col = mix(col, scanner_ink(vec3<f32>(0.78, 0.785, 0.77), ink, lid), wiped);
    } else {
        col = mix(col * (1.0 - 0.35 * calm), vec3<f32>(0.0035, 0.0037, 0.0045), wiped);
    }

    // the scanned type: streaks and older copies
    let ty = textureSampleLevel(t_sim2, s_linear, v.uv, 0.0).rgb * (1.0 - 0.5 * calm) * (1.0 - 0.94 * sat(l.extra.y * 2.0) * smoothstep(0.03, 0.01, length(bx))) * (1.0 - wiped);
    var tone = vec3<f32>(1.0);
    if ink == 2 {
        tone = mix(lamp(0), vec3<f32>(1.0), 0.15);
    }
    if light {
        col *= vec3<f32>(1.0) - ty * 0.97 * select(vec3<f32>(1.0), vec3<f32>(1.0) - tone * 0.8, ink == 2);
    } else {
        col = mix(col, tone * mix(0.62, 0.95, hook), ty);
    }

    // the lamp under the glass
    let dy = v.uv.y - s.x;
    let ahead = select(-1.0, 1.0, s.x >= s.y);
    let side = dy * ahead;
    let hush_lamp = 1.0 - 0.75 * sat(near * 2.0 + calm * 0.6);
    let ends = smoothstep(0.62, 0.42, abs(p.x) / aspect());
    let kick = 0.75 + 0.6 * l.beat;
    let bar = exp(-dy * dy / (0.0085 * 0.0085));
    let glare = exp(-abs(dy) / 0.035) * 0.34 + exp(-abs(dy) / 0.17) * 0.075;
    let tube = vec3<f32>(0.93, 1.0, 0.97);
    // the three colours of the lamp come apart at its edge
    let fringe = vec3<f32>(exp(-pow((side - 0.02) / 0.006, 2.0)), exp(-pow((side - 0.014) / 0.006, 2.0)), exp(-pow((side + 0.02) / 0.006, 2.0)));
    let dirt = scanner_dirt(p);
    let raking = exp(-abs(dy) / 0.1);
    if light {
        col *= 1.0 - 0.35 * exp(-pow((side - 0.035) / 0.022, 2.0)) * hush_lamp;
        col *= 1.0 - dirt.x * 0.5 * (1.0 - hush);
    }
    let soft_lid = select(1.0, 0.22, light);
    col += col * glare * 5.0 * hush_lamp * kick * soft_lid;
    col += tube * (bar * 5.5 + glare * 0.6 * soft_lid) * ends * kick * hush_lamp;
    col += fringe * vec3<f32>(0.3, 0.12, 0.3) * ends * kick * hush_lamp;
    if !light {
        col += tube * (dirt.x * (0.035 + 1.5 * raking) + dirt.y * (0.004 + 0.24 * raking)) * (1.0 - hush) * kick;
    }

    // --- the words being sung lie still on the glass --- //
    let jolt = exp(-l.hit.z * 24.0) * step(l.hit.z, 0.5);
    let strip = floor(v.uv.y * 24.0 + 0.8 * sin(v.uv.y * 21.0));
    let rs = rand2(vec2<i32>(i32(strip), i32(l.hit.y)));
    let pass_by = exp(-abs(dy) / 0.02) * 0.004 * sin(dy * 220.0) * sat(scanner_amount());
    let slip = (rs - 0.5) * 0.024 * jolt * step(0.55, rand2(vec2<i32>(i32(strip) + 9, i32(l.hit.y)))) + pass_by;
    let at = vec2<f32>(v.uv.x - slip / aspect(), v.uv.y);
    let wide = 0.0011 + 0.004 * jolt;
    let g = words_at(at);
    let cov = vec3<f32>(words_at(at - vec2<f32>(0.0, wide)).a, g.a, words_at(at + vec2<f32>(0.0, wide)).a);
    if light {
        var dark = vec3<f32>(0.004);
        if ink == 2 {
            dark = vec3<f32>(0.006);
        }
        col = mix(col, dark, cov);
    } else {
        col = mix(col, mix(g.rgb / max(max(g.r, g.g), max(g.b, 0.05)), vec3<f32>(1.0), 0.6) * 2.4, cov);
    }
    return vec4<f32>(col, 0.0);
}
