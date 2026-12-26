// Last Train: a wet night platform, a steel subway train rolling through it, and the words painted across its side.
// World in metres: x along the track, y up from the platform floor, z away from the camera; the train's side is z = 0.
// The train rolls towards -x. Everything is flat planes with filtered patterns, so motion blur is exact and cheap.
const TRAIN_TOP: f32 = 3.12;
const TRAIN_CEIL: f32 = 3.72;
const TRAIN_TUBE: f32 = -0.95;
const TRAIN_WALL: f32 = 3.4;

struct TrainCam {
    eye: vec3<f32>,
    look: vec3<f32>,
    f: vec3<f32>,
    r: vec3<f32>,
    u: vec3<f32>,
    lens: f32,
    // Height of the frame in metres where it meets the train.
    tall: f32,
}

struct TrainRun {
    pos: f32,
    speed: f32,
    // The train's front: there is a train at x > front.
    front: f32,
    blur: f32,
    car: f32,
}

fn train_pause() -> f32 {
    let l = b_layer[0];
    return smoothstep(0.45, 0.95, l.focus) * (1.0 - l.extra.z);
}

fn train_cam() -> TrainCam {
    let l = b_layer[0];
    let k = i32(l.cut.x) % 3;
    let hook = l.cut.w;
    let rest = train_pause();
    let t = l.cut.y;
    var yaw = -0.40;
    var high = 1.45;
    var tall = 4.7;
    var lens = 1.0;
    var lift = 1.62;
    if k == 1 {
        yaw = 0.34;
        high = 0.42;
        lens = 0.85;
        lift = 1.45;
    }
    if k == 2 {
        yaw = -0.17;
        high = 1.15;
        lens = 1.35;
        tall = 4.3;
        lift = 1.36;
    }
    let go = 1.0 - exp(-t * 0.09);
    yaw += sign(yaw) * (-0.10 * go + 0.06 * hook);
    tall = mix(tall, 4.35, hook) * (1.0 - 0.07 * go);
    // Between the lines the camera moves in on the windows.
    yaw = mix(yaw, sign(yaw) * 0.34, rest);
    tall = mix(tall, 3.35, rest);
    lift = mix(lift, 1.38, rest);
    high = mix(high, 0.75, rest);
    // A wide frame sees more to the sides, a narrow one steps back a little.
    tall *= mix(1.0, 1.12, sat((1.5 - aspect()) * 2.5));
    lift += 0.012 * sin(l.time * 0.7);
    let away = tall * lens;
    var c: TrainCam;
    c.look = vec3<f32>(0.0, lift, 0.0);
    let flat_away = sqrt(max(away * away - (high - lift) * (high - lift), 0.1));
    c.eye = vec3<f32>(sin(yaw) * flat_away, high + 0.01 * sin(l.time * 0.9), -cos(yaw) * flat_away);
    c.f = normalize(c.look - c.eye);
    c.r = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), c.f));
    c.u = cross(c.f, c.r);
    c.lens = lens;
    c.tall = tall;
    return c;
}

fn train_cell(i: f32) -> vec4<f32> {
    return textureSampleLevel(t_flow, s_linear, vec2<f32>((i + 0.5) / 4.0, 0.5), 0.0);
}

fn train_run() -> TrainRun {
    let a = train_cell(0.0);
    let b = train_cell(1.0);
    var r: TrainRun;
    r.pos = a.x + a.y;
    r.speed = a.z;
    r.car = a.w;
    r.front = -60.0 + 100.0 * b.x;
    r.blur = a.z / 26.0;
    return r;
}

// Texel 0: position in the car (16 m, split in two so that 16-bit floats hold it), speed, car number. Texel 1: how far off the train still is.
@fragment
fn fs_train_state(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let dt = clamp(l.extra.w, 0.0, 0.05);
    let a = train_cell(0.0);
    let b = train_cell(1.0);
    var away = b.x;
    if l.extra.z > 0.5 {
        away = 1.0;
    } else {
        away = max(away - dt * 1.0, 0.0);
    }
    if v.position.x > 1.0 {
        return vec4<f32>(away, 0.0, 0.0, 0.0);
    }
    let hot = smoothstep(0.2, 0.6, l.pace.x);
    let rest = train_pause();
    let fast = mix(9.0, 23.0, hot) * (0.75 + 0.25 * l.energy);
    var goal = mix(0.5, 1.3, hot) + 1.3 * l.bass * hot;
    goal = mix(goal, fast, max(l.cut.w, rest * 0.9));
    if l.cut.z < 90.0 {
        // Every new line comes with a surge that carries the old one off.
        goal += mix(13.0, 22.0, hot) * exp(-l.cut.z * mix(2.4, 4.0, hot)) * (1.0 - 0.6 * l.cut.w);
    }
    if l.knobs.z > 0.5 && l.knobs.z < 1.5 {
        goal = 0.4 + goal * 0.16;
    }
    if l.knobs.z > 1.5 {
        goal = 21.0 + 5.0 * l.cut.w;
    }
    if away > 0.05 {
        goal = 26.0;
    }
    let rate = select(1.9, 9.0, goal > a.z);
    let speed = a.z + (goal - a.z) * (1.0 - exp(-dt * rate));
    var pos = a.x + a.y + speed * dt;
    var car = a.w;
    if pos >= 16.0 {
        pos -= 16.0;
        car = (car + 1.0) % 64.0;
    }
    let hi = floor(pos * 64.0) / 64.0;
    return vec4<f32>(hi, pos - hi, speed, car);
}

// --- the words as distances --- //

// Distance to the nearest letter (x) and, inside one, to its edge (y), in frame heights; first along rows, then columns.
@fragment
fn fs_train_h(v: Full) -> @location(0) vec4<f32> {
    let res = b_layer[0].res;
    let s = 1.0 / 450.0;
    var o = 0.05;
    var n = 0.05;
    for (var i = -22; i <= 22; i++) {
        let c = words_lod(v.uv + vec2<f32>(f32(i) * s * res.y / res.x, 0.0), 1.0).a;
        let d = abs(f32(i)) * s;
        if c > 0.12 {
            o = min(o, d + max(0.5 - c, 0.0) * s);
        }
        if c < 0.88 {
            n = min(n, d + max(c - 0.5, 0.0) * s);
        }
    }
    return vec4<f32>(o, n, 0.0, 1.0);
}

@fragment
fn fs_train_d(v: Full) -> @location(0) vec4<f32> {
    let s = 1.0 / 450.0;
    var o = 0.05;
    var n = 0.05;
    for (var i = -22; i <= 22; i++) {
        let y = f32(i) * s;
        let c = textureSampleLevel(t_dye, s_linear, v.uv + vec2<f32>(0.0, y), 0.0).xy;
        o = min(o, length(vec2<f32>(c.x, y)));
        n = min(n, length(vec2<f32>(c.y, y)));
    }
    return vec4<f32>(o, n, 0.0, 1.0);
}

// Lines that have been sung stay on the steel and roll away with it: x their paint, y what is on now, z fresh spray mist.
@fragment
fn fs_train_gone(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let dt = clamp(l.extra.w, 0.0, 0.05);
    let run = train_run();
    let step = run.speed * dt / (train_cam().tall * aspect());
    let old = textureSampleLevel(t_sim3, s_linear, v.uv, 0.0);
    let start = v.uv + vec2<f32>(step, 0.0);
    var gone = 0.0;
    if start.x < 1.0 {
        gone = textureSampleLevel(t_sim3, s_linear, start, 0.0).x * exp(-dt * 0.12);
    }
    let now = words_lod(v.uv, 2.0).a;
    // y > 0: the most there has been; once it starts to fade it goes over to the steel in one piece, and y < 0 waits for new paint.
    var held = max(old.y, now);
    if old.y < 0.0 {
        held = select(min(-now, -0.001), now, now > 0.03 - old.y);
    } else if now < held * 0.92 - 0.01 {
        gone = max(gone, held);
        held = min(-now, -0.001);
    }
    let wide = words_lod(v.uv, 5.0).a;
    let mist = max(old.z * exp(-dt * 1.6), sat((wide - old.w) * 6.0) * train_on(l.cut.z));
    return vec4<f32>(gone, held, mist, mix(old.w, wide, 1.0 - exp(-dt * 5.0)));
}

fn train_on(x: f32) -> f32 {
    return select(0.0, 1.0, x < 90.0);
}

// --- filtered patterns --- //

fn train_sum(x: f32, period: f32, middle: f32, half: f32) -> f32 {
    let y = x - middle + period * 0.5;
    let k = floor(y / period);
    return k * 2.0 * half + clamp(y - k * period - (period * 0.5 - half), 0.0, 2.0 * half);
}

// Boxes of half width `half` every `period`, seen through a shutter that is `wide` long.
fn train_box(x: f32, period: f32, middle: f32, half: f32, wide: f32) -> f32 {
    if half <= 0.0 {
        return 0.0;
    }
    let w = max(wide, 0.0005);
    return sat((train_sum(x + w * 0.5, period, middle, half) - train_sum(x - w * 0.5, period, middle, half)) / w);
}

fn train_edge(d: f32, w: f32) -> f32 {
    return smoothstep(-w, w, d);
}

fn train_span(y: f32, a: f32, b: f32, w: f32) -> f32 {
    return train_edge(y - a, w) * train_edge(b - y, w);
}

// Half width of a window with round corners at height y.
fn train_round(y: f32, middle: f32, tall: f32, half: f32, r: f32) -> f32 {
    let d = abs(y - middle) - (tall - r);
    if d > r {
        return -1.0;
    }
    let k = max(d, 0.0);
    return half - r + sqrt(max(r * r - k * k, 0.0));
}

// --- light --- //

// The tubes over the platform: how much of them falls on a height of the train, with a soft pool under each.
fn train_light(x: f32, y: f32) -> f32 {
    let pool = 0.80 + 0.20 * cos(x * TAU / 2.6);
    return (0.34 + 0.66 * smoothstep(-0.4, 3.0, y)) * pool;
}

fn train_white() -> vec3<f32> {
    return vec3<f32>(0.92, 1.0, 0.97);
}

// What polished metal sees looking up (e = 1) or down (-1).
fn train_env(e: f32) -> f32 {
    let up = smoothstep(0.05, 0.9, e);
    return 0.035 + 0.10 * smoothstep(-0.2, -0.9, e) + 0.26 * up + 2.1 * exp(-pow((e - 0.55) / 0.11, 2.0)) + 0.5 * exp(-pow((e - 0.1) / 0.06, 2.0));
}

// --- paint --- //

struct TrainPaint {
    c: vec3<f32>,
    a: f32,
}

fn train_dist(uv: vec2<f32>) -> vec2<f32> {
    return textureSampleLevel(t_sim2, s_linear, uv, 0.0).xy;
}

// The painted piece at a place on the words' frame. `fw` is a pixel's size in frame heights.
fn train_piece(uv0: vec2<f32>, fw: f32, relief: f32, rolling: f32) -> TrainPaint {
    let l = b_layer[0];
    var o: TrainPaint;
    o.c = vec3<f32>(0.0);
    o.a = 0.0;
    if uv0.x < 0.0 || uv0.x > 1.0 || uv0.y < 0.0 || uv0.y > 1.0 {
        return o;
    }
    let asp = aspect();
    let q = vec2<f32>(uv0.x * asp, uv0.y);
    // A hand did this: lines wander a little.
    let hand = (vec2<f32>(noise2(q * 9.0 + 3.1), noise2(q * 9.0 + 41.7)) - 0.5) * 0.006;
    let uv = uv0 + hand / vec2<f32>(asp, 1.0);
    var gone = textureSampleLevel(t_sim3, s_linear, uv0, 0.0);
    gone.x *= rolling;
    let one = lamp(0);
    let two = lamp(1);
    let three = lamp(2);
    let kind = l.knobs.y;
    // Lines rolling away: flat fill and outline.
    if gone.x > 0.02 {
        let off = select(1.0, 1.0 - smoothstep(0.35, 1.1, l.cut.z), l.cut.z < 90.0);
        o.c = mix(vivid(three, 1.2) * 0.08, mix(vec3<f32>(0.9), one, 0.45) * 0.8, smoothstep(0.30, 0.55, gone.x));
        o.a = smoothstep(0.12, 0.34, gone.x) * off;
    }
    let h2 = vec2<f32>(0.0012 / asp, 0.0012);
    let d2 = (train_dist(uv + h2) + train_dist(uv - h2) + train_dist(uv + vec2<f32>(h2.x, -h2.y)) + train_dist(uv + vec2<f32>(-h2.x, h2.y))) * 0.25;
    let thin = 1.0 - smoothstep(0.3, 0.4, l.pace.x);
    let grow = mix(0.0030, 0.0050, thin);
    // Crisp near the edge: the coverage itself, further out the distances.
    let d = d2.x - d2.y - grow;
    let e = max(fw * 0.8, 0.0006);
    // The mist of the can around fresh letters.
    let grain = rand2(vec2<i32>(floor(q * 520.0)));
    let soft = sat(1.0 - d2.x / 0.05);
    let mist = gone.z * soft;
    let dust = mist * 0.45 + mist * step(0.86, grain) * 0.5;
    o.c = mix(o.c, mix(two, vec3<f32>(1.0), 0.2) * 0.45, dust * (1.0 - o.a * 0.6));
    o.a = max(o.a, dust * 0.8);
    if d2.x > 0.0499 {
        return o;
    }
    // Clouds of flat colour behind the piece.
    let puff = (noise2(q * 13.0 + 7.0) - 0.5) * 0.022 + (abs(sin(q.x * 41.0 + 2.0 * noise2(q * 3.0))) - 0.5) * 0.007;
    let cloud = 0.040 - d + puff;
    let in_cloud = train_edge(cloud, max(e, 0.0012));
    let rim = train_edge(cloud - 0.0045, max(e, 0.0012));
    var back = mix(vivid(three, 1.2) * 0.05, vivid(three, 1.2) * 0.13, sat((uv.y - l.text_box.y) / max(l.text_box.w - l.text_box.y, 0.05)));
    back *= 0.8 + 0.4 * noise2(q * 21.0);
    if kind > 1.5 {
        back = vivid(one, 1.3) * 0.16;
    }
    if kind > 0.5 && kind < 1.5 {
        back = vec3<f32>(0.012) + vivid(one, 1.2) * 0.05;
    }
    let shown = smoothstep(0.0, 0.02, 0.05 - d2.x);
    o.c = mix(o.c, mix(vec3<f32>(0.85) * mix(vec3<f32>(1.0), one, 0.25), back, rim), in_cloud * shown);
    o.a = max(o.a, in_cloud * shown);
    // The letters' block, thrown down and to the right.
    var block = d;
    for (var i = 1; i <= 5; i++) {
        let s = f32(i) / 5.0 * 0.017;
        let k = train_dist(uv - vec2<f32>(s / asp, s * 0.9));
        block = min(block, k.x - k.y - grow);
    }
    let line = 0.0052;
    o.c = mix(o.c, vec3<f32>(0.004), train_edge(line - block, e));
    var side = vivid(two, 1.3) * 0.42;
    if kind > 0.5 {
        side = vivid(one, 1.3) * 0.40;
    }
    o.c = mix(o.c, side, train_edge(-block - 0.0008, e));
    o.c = mix(o.c, vec3<f32>(0.004), train_edge(line - d, e));
    // Drips run from the lower edges.
    let col = floor(q.x * 62.0);
    let r = rand23(vec2<i32>(i32(col), 9 + i32(l.hit.x / 16.0)));
    let mid = (col + 0.3 + 0.4 * r.y) / 62.0;
    let long = 0.022 + 0.05 * r.z * r.z;
    if r.x > 0.84 {
        let wide = 0.0013 + 0.0011 * r.y;
        for (var i = 1; i <= 5; i++) {
            let s = f32(i) / 5.0 * long;
            let k = train_dist(vec2<f32>(mid / asp, uv0.y - s));
            let on = train_edge(-(k.x - k.y) , 0.001) * train_edge(wide * (1.0 + 0.6 * smoothstep(0.6, 1.0, s / long)) - abs(q.x - mid), e) * step(0.0, d);
            o.c = mix(o.c, mix(vec3<f32>(1.0), one, 0.15 + 0.6 * sat((uv.y - l.text_box.y) / max(l.text_box.w - l.text_box.y, 0.05))) * 1.3, on);
        }
    }
    // The fill.
    let row = sat((uv.y - l.text_box.y) / max(l.text_box.w - l.text_box.y, 0.05));
    let wave = row + 0.05 * sin(q.x * 9.0 + 1.0) + 0.04 * (noise2(q * 12.0) - 0.5);
    var fill = mix(mix(vec3<f32>(1.0), one, 0.10) * 2.1, mix(vec3<f32>(1.0), one, 0.80) * 1.7, smoothstep(0.15, 0.95, wave));
    if kind > 0.5 && kind < 1.5 {
        // Chrome: sky, horizon, ground, one row at a time.
        let h = sat(d2.y / 0.022);
        let up = train_dist(uv - vec2<f32>(0.0, 0.006)).y - train_dist(uv + vec2<f32>(0.0, 0.006)).y;
        let tilt = clamp(up / 0.010, -1.0, 1.0);
        // Bright bevels, a dark horizon through the middle of each stroke, sky above it.
        let level = tilt * 0.5 + 0.5 + 0.10 * sin(q.x * 23.0 + q.y * 9.0);
        fill = mix(vec3<f32>(0.55, 0.60, 0.66), vec3<f32>(1.5, 1.62, 1.7), smoothstep(0.10, 0.46, level));
        fill = mix(fill, vec3<f32>(0.42, 0.48, 0.55) + one * 0.18, exp(-pow((level - 0.50) / 0.075, 2.0)) * smoothstep(0.1, 0.5, h));
        fill = mix(fill, vec3<f32>(2.8), smoothstep(0.60, 0.92, level));
    }
    if kind > 1.5 {
        fill = vec3<f32>(2.1);
    }
    // Spray is never quite even, and shines near the upper left edges.
    fill *= 0.93 + 0.10 * noise2(q * 60.0) + 0.05 * relief;
    let lit = train_dist(uv + vec2<f32>(-0.0055 / asp, -0.0055));
    let shine = train_edge(d2.y - 0.0045, 0.0008) * train_edge(0.0045 - lit.y, 0.0008) * step(lit.x, 0.001);
    fill = mix(fill, vec3<f32>(3.2), shine * 0.75);
    o.c = mix(o.c, fill, train_edge(-d, e));
    return o;
}

// --- the train --- //

// Its windows: the cover, one frame in each. Slow, the frames roll by with the windows; fast, they stand still like a zoetrope's.
fn train_glass(x: f32, y: f32, run: TrainRun, low: f32) -> vec3<f32> {
    let l = b_layer[0];
    let pitch = 1.6;
    let still = smoothstep(4.0, 11.0, run.speed);
    let u = x + run.pos;
    let a = (fract(u / pitch) - 0.5) * pitch;
    let b = (fract(x / pitch + 0.5) - 0.5) * pitch;
    let at = vec2<f32>(mix(a, b, step(0.5, still)), y - 1.93) / 1.42;
    let ia = l.image_px.x / max(l.image_px.y, 1.0);
    let uv = vec2<f32>(0.5 + at.x / max(ia, 1.0), 0.5 - at.y * min(ia, 1.0) - 0.02);
    var c = soft_at(uv);
    if low < 0.5 {
        c = quick_image(uv);
    }
    // Lit from behind; dark covers get the light of the carriage around them.
    let inside = mix(vec3<f32>(1.0, 0.93, 0.8), lamp(0), 0.4) * (0.05 + 0.16 * smoothstep(1.5, 2.6, y));
    let swap = 1.0 - 0.55 * exp(-pow((still - 0.5) / 0.25, 2.0));
    // Fast, the frames of a film strip: dark between the pictures.
    let bars = 1.0 - 0.80 * still * smoothstep(0.66, 0.79, abs(b));
    return (c * 1.8 + inside) * swap * bars;
}

fn train_side(x: f32, y: f32, fx: f32, fy: f32, rd: vec3<f32>, run: TrainRun, cam: TrainCam, low: f32) -> vec3<f32> {
    let l = b_layer[0];
    let u = x + run.pos;
    let b = max(run.blur, fx * 1.4);
    let calm = 1.0 / (1.0 + run.blur * 14.0);
    let e = max(fy, 0.002);
    let kind = l.knobs.x;
    let light = train_light(x, y);
    // Fluted panels: the metal's slope across the grooves.
    let flutes = train_span(y, 0.16, 1.06, 0.01) + train_span(y, 2.72, 2.92, 0.01);
    let groove = sin(y * TAU / 0.075);
    let seen = sat(1.0 - fy / 0.03);
    // The side leans back at the top: the roof's curve.
    let roof = smoothstep(2.66, TRAIN_TOP, y);
    let door = train_box(u, 4.8, 0.0, 0.70, b);
    let flat_door = 1.0 - door;
    var slope = 0.30 * groove * flutes * seen * flat_door + roof * roof * 1.25 + 0.05 * (noise2(vec2<f32>(u * 0.8, y * 2.0)) - 0.5) * calm;
    // Brushed along its length.
    let brush = noise2(vec2<f32>(u * 0.7, y * 170.0)) - 0.5;
    slope += 0.10 * brush * sat(1.0 - fy / 0.006);
    let look = clamp(0.05 + rd.y * -1.0 + 1.5 * slope, -1.0, 1.0);
    var steel = train_env(look) * vec3<f32>(0.90, 0.97, 1.0);
    steel += 0.09 * light;
    // Slabs of light and dark that slide along as it rolls, and tubes mirrored in the flat plates.
    steel *= 0.72 + 0.56 * mix(0.5, noise2(vec2<f32>(u * 0.55, 3.0)), calm);
    let mirror_x = x + rd.x / max(rd.z, 0.2) * (0.0 - TRAIN_TUBE);
    let hot = pow(0.5 + 0.5 * cos(mirror_x * TAU / 2.6 + 1.6 * (noise2(vec2<f32>(u * 1.3, y * 0.4)) - 0.5) * calm), 16.0) * (0.35 + 0.65 * smoothstep(0.0, 2.9, y));
    steel = steel * 0.62 + vec3<f32>(0.95, 1.05, 1.05) * hot * (0.8 + 0.9 * groove * flutes * seen * flat_door + 0.5 * brush * sat(1.0 - fy / 0.006));
    var c = steel * train_white() * light;
    if kind > 0.5 && kind < 1.5 {
        c = steel * vec3<f32>(0.10, 0.11, 0.13) * light + vec3<f32>(0.004);
        c += 0.10 * pow(max(look, 0.0), 6.0) * train_white();
    } else if kind > 1.5 && kind < 2.5 {
        c = vec3<f32>(0.42, 0.010, 0.012) * light * (0.55 + 0.5 * steel) + 0.05 * steel;
    } else if kind > 2.5 {
        // A vinyl wrap of the cover, one picture to every two windows.
        let w = fract(u / 3.2) - 0.5;
        let still = fract(x / 3.2 + 0.5) - 0.5;
        let at = vec2<f32>(mix(w, still, step(8.0, run.speed)) + 0.5, 1.0 - (y + 0.03) / 3.2);
        var pic = soft_at(at);
        if low < 0.5 {
            pic = quick_image(at);
        }
        c = pic * light * 1.7 * (0.8 + 0.4 * steel) + 0.05 * steel;
    }
    // The painted belt.
    let belt = train_span(y, 1.12, 1.27, e);
    if kind < 0.5 {
        c = mix(c, vivid(lamp(0), 1.1) * 0.20 * light + 0.04 * steel, belt * 0.92);
    } else if kind < 2.5 {
        c = mix(c, vec3<f32>(0.62) * light, belt * 0.8);
    }
    // Plate seams with rivets, door cracks, the rail over the doors.
    let seam = train_box(u, 2.4, 1.2, 0.008, b) * flat_door;
    c *= 1.0 - 0.7 * seam * step(y, 2.7);
    let rivet = train_box(u, 0.12, 0.0, 0.011, b) * (train_span(y, 1.075, 1.10, e) + train_span(y, 2.655, 2.68, e));
    c += rivet * light * 0.25 - c * rivet * 0.2;
    let crack = train_box(u, 4.8, 0.0, 0.010, b) + train_box(u, 4.8, -0.71, 0.012, b) + train_box(u, 4.8, 0.71, 0.012, b);
    c *= 1.0 - 0.88 * sat(crack) * train_span(y, 0.05, 2.62, e);
    c *= 1.0 - 0.75 * train_span(y, 2.62, 2.645, e);
    c *= 1.0 - 0.35 * smoothstep(0.35, 0.0, y);
    // Soot running down from the roof and the window corners.
    let soot = noise2(vec2<f32>(u * 7.0, y * 0.7 + 9.0));
    c *= 1.0 - 0.42 * calm * smoothstep(0.5, 0.9, soot) * (0.4 + 0.6 * smoothstep(0.4, 2.4, y));
    // Windows between the doors (every 1.6 m, the third falls on a door and is narrower).
    let hw = train_round(y, 1.93, 0.50, 0.62, 0.13);
    let fr = train_round(y, 1.93, 0.555, 0.675, 0.17);
    let dw = train_round(y, 1.86, 0.48, 0.23, 0.10);
    let df = train_round(y, 1.86, 0.52, 0.27, 0.13);
    let on = train_box(u, 4.8, 1.6, hw, b) + train_box(u, 4.8, 3.2, hw, b) + train_box(u, 4.8, -0.35, dw, b) + train_box(u, 4.8, 0.35, dw, b);
    let rubber = train_box(u, 4.8, 1.6, fr, b) + train_box(u, 4.8, 3.2, fr, b) + train_box(u, 4.8, -0.35, df, b) + train_box(u, 4.8, 0.35, df, b);
    c = mix(c, vec3<f32>(0.012) + 0.05 * steel, sat(rubber));
    if on > 0.002 {
        var g = train_glass(x, y, run, low);
        // The platform's tubes in the glass.
        g += vec3<f32>(0.20) * train_white() * train_span(y, 2.20 + 0.03 * sin(x * 2.0), 2.235 + 0.03 * sin(x * 2.0), 0.012);
        c = mix(c, g, sat(on));
    }
    // Between two cars.
    let gap = train_box(u, 16.0, 7.6, 0.17, b);
    c *= 1.0 - 0.97 * gap;
    c *= train_edge(TRAIN_TOP - y, e);
    // The piece.
    // In the hook the frame's near side is close: the piece shrinks a little so that all of it stays in.
    let fit = cam.tall * mix(1.0, 0.92, l.cut.w);
    let uv = vec2<f32>(0.5 + x / (fit * aspect()) - 0.012 * l.cut.w * sign(cam.eye.x), 0.5 - (y - cam.look.y) / fit);
    let paint = train_piece(uv, fy / cam.tall, groove * flutes * seen * calm, 1.0);
    let shade = mix(1.0, light * 1.25, 0.4);
    c = mix(c, paint.c * shade * (1.0 - 0.35 * sat(crack) * calm) + 0.012 * steel, paint.a * step(y, TRAIN_TOP));
    return c;
}

// The tiled wall across the tracks, seen when there is no train.
fn train_far(eye: vec3<f32>, rd: vec3<f32>, run: TrainRun, cam: TrainCam) -> vec3<f32> {
    let t = (TRAIN_WALL - eye.z) / max(rd.z, 0.01);
    let p = eye + rd * t;
    let fw = t * pixel() / cam.lens;
    if p.y < -0.5 {
        // The track bed: two rails catching the light.
        let k = (-1.0 - eye.y) / min(rd.y, -0.001);
        let z = eye.z + rd.z * k;
        let rail = train_span(z, 0.55, 0.63, 0.02) + train_span(z, 2.0, 2.08, 0.02);
        return vec3<f32>(0.006) + 0.5 * rail * train_white();
    }
    let tile = vec2<f32>(p.x / 0.30, p.y / 0.15);
    let shift = vec2<f32>(tile.x + 0.5 * (floor(tile.y) % 2.0), tile.y);
    let id = rand23(vec2<i32>(floor(shift)));
    let f = abs(fract(shift) - 0.5) * vec2<f32>(0.30, 0.15);
    let grout = max(train_edge(f.x - 0.145, 0.003 + fw), train_edge(f.y - 0.070, 0.003 + fw));
    var base = vec3<f32>(0.50, 0.54, 0.52) * (0.86 + 0.2 * id.x);
    let band = train_span(p.y, 2.55, 3.0, 0.004);
    base = mix(base, vivid(lamp(0), 1.1) * 0.34 * (0.75 + 0.5 * id.y), band);
    let grime = fbm(vec2<f32>(p.x * 1.7, p.y * 0.6), 4);
    base *= 1.0 - 0.75 * smoothstep(0.48, 0.78, grime);
    base *= 1.0 - 0.75 * grout;
    // Light from the tubes on this side, and the train's headlamps coming up the tunnel.
    let near = smoothstep(26.0, 2.0, run.front) * step(-20.0, run.front);
    var c = base * train_white() * (0.20 + 0.16 * smoothstep(0.0, 3.0, p.y)) * (0.8 + 0.2 * cos(p.x * TAU / 2.6));
    c += base * vec3<f32>(1.0, 0.92, 0.75) * near * 2.4 * smoothstep(-6.0, 5.0, p.x);
    c += vec3<f32>(0.25) * train_white() * pow(sat(1.0 - abs(fract(shift.y) - 0.7) * 4.0), 3.0) * (1.0 - grout) * step(0.55, id.z) * exp(-pow((p.y - 2.2) / 0.6, 2.0));
    c *= smoothstep(4.4, 3.2, p.y);
    // Posters: the cover, in lit frames.
    let px = (fract(p.x / 7.4 + 0.94) - 0.5) * 7.4;
    let q = vec2<f32>(px, p.y - 1.5) / 1.8;
    let out = max(abs(q.x), abs(q.y));
    if out < 0.57 {
        var ad = vec3<f32>(0.012);
        if out < 0.51 {
            ad = mix(ad, image_at(vec2<f32>(q.x + 0.5, 0.5 - q.y)) * 0.75 + 0.004, train_edge(0.5 - out, fw * 0.6));
        }
        c = mix(c, ad, train_edge(0.56 - out, fw * 0.6));
    }
    // The title is painted straight on the tiles.
    let uv = uncentred(vec2<f32>(dot(rd, cam.r), dot(rd, cam.u)) / dot(rd, cam.f) * cam.lens);
    let paint = train_piece(uv, pixel(), 0.0, 0.0);
    return mix(c, paint.c * (1.0 - 0.3 * grout), paint.a);
}

fn train_ceiling(p: vec3<f32>, fw: f32) -> vec3<f32> {
    let l = b_layer[0];
    let beam = train_box(p.x, 2.6, 1.3, 0.16, max(fw, 0.02));
    var c = vec3<f32>(0.022, 0.024, 0.025) * (0.5 + 0.8 * noise2(p.xz * 3.0)) * (1.0 - 0.8 * beam);
    let away = abs(p.z - TRAIN_TUBE);
    c += train_white() * 0.10 * exp(-away * 2.2);
    // Pipes along the platform.
    for (var i = 0; i < 3; i++) {
        let z = p.z + 1.45 + f32(i) * 0.16;
        c = mix(c, vec3<f32>(0.035) * (0.4 + 1.6 * smoothstep(0.05, -0.05, z)), train_edge(0.055 - abs(z), 0.01 + fw));
    }
    let seg = train_box(p.x, 2.6, 0.0, 1.10, max(fw, 0.01));
    let n = floor(p.x / 2.6 + 0.5);
    var on = 1.0;
    if i32(n) == 1 {
        // One of them is dying.
        on = 0.45 + 0.55 * smoothstep(0.35, 0.5, noise1(l.time * 5.0));
    }
    c = mix(c, vec3<f32>(0.10), seg * train_edge(0.15 - away, 0.01 + fw));
    c = mix(c, train_white() * 11.0 * on, seg * train_edge(0.045 - away, 0.008 + fw));
    return c;
}

// Everything but the floor along a ray.
fn train_world(eye: vec3<f32>, rd: vec3<f32>, run: TrainRun, cam: TrainCam, extra: f32, low: f32) -> vec3<f32> {
    let t = -eye.z / max(rd.z, 0.02);
    let p = eye + rd * t;
    if p.y > TRAIN_CEIL {
        let k = (TRAIN_CEIL - eye.y) / max(rd.y, 0.001);
        return train_ceiling(eye + rd * k, k * pixel() / cam.lens / max(rd.y, 0.1) + extra);
    }
    let size = t * pixel() / cam.lens;
    let here = train_edge(p.x - run.front, 0.02 + run.blur * 0.5 * step(-50.0, run.front));
    var c = vec3<f32>(0.0);
    if here < 0.999 {
        c = train_far(eye, rd, run, cam);
    }
    if here > 0.001 {
        var s = train_side(p.x, p.y, size / max(rd.z, 0.1) + extra, size + extra, rd, run, cam, low);
        if p.y > TRAIN_TOP - 0.01 {
            // Over the roof: the dark tunnel, a last glint on the vents.
            s = max(s, vec3<f32>(0.004) + 0.02 * train_white() * exp(-(p.y - TRAIN_TOP) * 9.0));
        }
        c = mix(c, s, here);
    }
    return c;
}

fn train_floor(eye: vec3<f32>, rd: vec3<f32>, run: TrainRun, cam: TrainCam) -> vec3<f32> {
    let l = b_layer[0];
    let t = -eye.y / min(rd.y, -0.001);
    let p = eye + rd * t;
    let fw = t * pixel() / cam.lens;
    let fz = fw / max(-rd.y, 0.05);
    let wear = fbm(p.xz * 1.3 + 4.0, 4);
    let grit = noise2(p.xz * 42.0);
    var base = vec3<f32>(0.055, 0.058, 0.060) * (0.55 + 0.9 * wear) * (0.8 + 0.4 * grit);
    // The strip along the edge: studs, worn paint.
    let strip = train_span(p.z, -0.78, -0.20, 0.006 + fz);
    let stud = length(fract(p.xz / 0.062) - 0.5);
    let studs = smoothstep(0.34, 0.22, stud) * sat(1.0 - fz / 0.05);
    let coat = mix(vec3<f32>(0.62, 0.40, 0.03), vivid(lamp(0), 1.1) * 0.5, 0.18);
    base = mix(base, coat * (0.22 + 0.45 * studs) * (0.35 + 0.9 * smoothstep(0.28, 0.6, wear)), strip);
    base = mix(base, vec3<f32>(0.09), train_edge(p.z + 0.19, 0.004 + fz));
    var c = base * train_white() * (0.55 + 0.6 * exp(-pow((p.z - TRAIN_TUBE) / 1.3, 2.0)));
    // The windows' light thrown across the platform, sliding with the train.
    let there = train_edge(p.x - run.front, 1.0);
    let u = p.x + run.pos;
    let throw_b = 0.35 + run.blur - p.z * 0.25;
    let pools = train_box(u, 1.6, 0.0, 0.55, throw_b) * exp(p.z * 0.55) * there;
    c += base * mix(vec3<f32>(1.0), soft_at(vec2<f32>(0.5, 0.5)) * 2.5 + lamp(0) * 0.4, 0.75) * pools * (2.6 + 2.0 * l.beat);
    // Water: standing in the hollows, a film everywhere else.
    let wet = smoothstep(0.44, 0.56, fbm(p.xz * vec2<f32>(0.75, 1.1) + 17.0, 3) + 0.06 * (grit - 0.5)) * (1.0 - 0.75 * strip);
    let shake = (noise2(p.xz * 5.0 + l.time * 0.6) - 0.5) * (0.004 + 0.018 * l.bass) + (grit - 0.5) * 0.05 * (1.0 - wet);
    let shake2 = (noise2(p.xz * 5.0 - l.time * 0.5 + 40.0) - 0.5) * (0.004 + 0.018 * l.bass) + (noise2(p.xz * 37.0) - 0.5) * 0.09 * (1.0 - wet);
    let away = normalize(vec3<f32>(rd.x + shake, -rd.y + shake2, max(rd.z, 0.05)));
    let glance = pow(1.0 - sat(-rd.y), 4.0);
    let mirror = mix(0.24 + 0.35 * glance, 0.66 + 0.34 * glance, wet);
    let r = train_world(vec3<f32>(p.x, 0.0, min(p.z, -0.02)), away, run, cam, mix(0.03, 0.004, wet), 1.0);
    return mix(c, min(r, vec3<f32>(6.0)), mirror * (1.0 - 0.55 * strip));
}

// Sparks thrown up from the rail when the train goes fast, on some of the beats.
fn train_sparks(p: vec2<f32>, run: TrainRun, cam: TrainCam) -> vec3<f32> {
    let l = b_layer[0];
    let n = floor(l.pace.y);
    let go = smoothstep(9.0, 16.0, run.speed) * step(0.35, lucky(n, 5.0)) * step(run.front, -5.0);
    if go < 0.01 {
        return vec3<f32>(0.0);
    }
    let age = fract(l.pace.y);
    let start = (lucky(n, 2.0) - 0.5) * 5.0;
    var c = vec3<f32>(0.0);
    for (var i = 0; i < 34; i++) {
        let r = rand23(vec2<i32>(i, i32(n)));
        let q = rand23(vec2<i32>(i + 50, i32(n)));
        let life = 0.45 + 0.55 * q.x;
        let a = age / life;
        if a >= 1.0 {
            continue;
        }
        let vel = vec3<f32>(-3.8 - 4.0 * r.x, 1.0 + 3.2 * r.y, -0.4 - 1.8 * r.z);
        let s = age * 0.75;
        let at = vec3<f32>(start, 0.02, -0.12) + vel * s + vec3<f32>(0.0, -4.4 * s * s, 0.0);
        let s0 = max(s - 0.028, 0.0);
        let was = vec3<f32>(start, 0.02, -0.12) + vel * s0 + vec3<f32>(0.0, -4.4 * s0 * s0, 0.0);
        if at.y < 0.0 {
            continue;
        }
        let d1 = at - cam.eye;
        let d0 = was - cam.eye;
        let h = vec2<f32>(dot(d1, cam.r), dot(d1, cam.u)) * cam.lens / max(dot(d1, cam.f), 0.2);
        let g = vec2<f32>(dot(d0, cam.r), dot(d0, cam.u)) * cam.lens / max(dot(d0, cam.f), 0.2);
        let ba = g - h;
        let k = sat(dot(p - h, ba) / max(dot(ba, ba), 1e-6));
        let w = length(p - h - ba * k);
        let width = 0.0012 + 0.0008 * q.y;
        c += vec3<f32>(1.0, 0.62 + 0.3 * (1.0 - a), 0.25 + 0.6 * (1.0 - a)) * 20.0 * smoothstep(width, width * 0.3, w) * (1.0 - a) * (1.0 - 0.7 * k);
    }
    let d = vec3<f32>(start, 0.0, -0.05) - cam.eye;
    let at = vec2<f32>(dot(d, cam.r), dot(d, cam.u)) * cam.lens / max(dot(d, cam.f), 0.2);
    let far = (p - at) * vec2<f32>(0.55, 1.0);
    c += vec3<f32>(0.75, 0.88, 1.0) * exp(-age * 7.0) * (0.0014 / (dot(far, far) + 0.0008));
    return c * go;
}

@fragment
fn fs_train(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let cam = train_cam();
    let run = train_run();
    let p = centred(v.uv);
    let rd = normalize(cam.f * cam.lens + cam.r * p.x + cam.u * p.y);
    let down = -cam.eye.y / min(rd.y, -0.0001);
    var c: vec3<f32>;
    if rd.y < 0.0 && cam.eye.z + rd.z * down < -0.12 {
        c = train_floor(cam.eye, rd, run, cam);
    } else {
        c = train_world(cam.eye, rd, run, cam, 0.0, 0.0);
    }
    c += train_sparks(p, run, cam);
    // A column close by, out of focus, at the edge of the frame.
    let k = i32(l.cut.x) % 3;
    var side = select(1.0, -1.0, k == 0);
    let edge = aspect() * 0.5 * side;
    let slide = 0.02 * sin(l.cut.y * 0.12) ;
    let x = (p.x - edge) * side + 0.055 + slide;
    if k != 2 {
        let on = smoothstep(-0.006, 0.006, x);
        var post = vec3<f32>(0.010, 0.011, 0.012) + vivid(paint(3), 1.2) * 0.030;
        post *= 0.5 + 1.6 * smoothstep(0.03, 0.0, x);
        post += train_white() * 0.16 * exp(-pow((x - 0.006) / 0.005, 2.0));
        let bolt = length(vec2<f32>(x - 0.032, (fract(p.y / 0.075) - 0.5) * 0.075));
        post += 0.05 * smoothstep(0.010, 0.004, bolt);
        c = mix(c, post, on);
    }
    // Backing vocals, small under the train.
    return vec4<f32>(c, 0.0);
}
