// Scenes and camera effects for `crate::stage`. Colours are linear light until `fs_place`.

struct LayerParams {
    res: vec2<f32>,
    time: f32,
    travel: f32,
    beat: f32,
    bass: f32,
    mid: f32,
    high: f32,
    energy: f32,
    seed: f32,
    age: f32,
    progress: f32,
    focus: f32,
    alpha: f32,
    has_image: f32,
    has_soft: f32,
    shot: vec4<f32>,
    image_uv: vec4<f32>,
    image_px: vec4<f32>,
    soft_uv: vec4<f32>,
    soft_px: vec4<f32>,
    palette: array<vec4<f32>, 5>,
    bands: array<vec4<f32>, 6>,
}

struct PlaceParams {
    viewport: vec2<f32>,
    opacity: f32,
    dim: f32,
    bounds: vec4<f32>,
    radii: vec4<f32>,
    frame: f32,
    pad_a: f32,
    pad_b: f32,
    pad_c: f32,
}

struct GlowParams {
    texel: vec2<f32>,
    threshold: f32,
    strength: f32,
}

struct LensParams {
    res: vec2<f32>,
    time: f32,
    aberration: f32,
    shake: vec2<f32>,
    zoom: f32,
    roll: f32,
    bloom: f32,
    grain: f32,
    vignette: f32,
    letterbox: f32,
    flash: f32,
    vhs: f32,
    saturation: f32,
    contrast: f32,
    warmth: f32,
    radial: f32,
    fade: f32,
    pad: f32,
}

var<storage, read> b_layer: array<LayerParams>;
var<uniform> place: PlaceParams;
var<uniform> glow: GlowParams;
var<uniform> lens: LensParams;
var t_image: texture_2d<f32>;
var t_soft: texture_2d<f32>;
var t_source: texture_2d<f32>;
var t_glow: texture_2d<f32>;
var s_linear: sampler;

const TAU: f32 = 6.2831853;
const PI: f32 = 3.1415927;

struct Full {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_full(@builtin(vertex_index) index: u32) -> Full {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var out: Full;
    out.position = vec4<f32>(corner * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
    out.uv = corner;
    return out;
}

// --- tools --- //

fn sat(x: f32) -> f32 {
    return clamp(x, 0.0, 1.0);
}

fn turn(p: vec2<f32>, a: f32) -> vec2<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec2<f32>(c * p.x - s * p.y, s * p.x + c * p.y);
}

fn scramble(x: u32) -> u32 {
    var h = x;
    h ^= h >> 15u;
    h *= 0xC2B2AE35u;
    h ^= h >> 13u;
    h *= 0x27D4EB2Fu;
    return h ^ (h >> 16u);
}

fn seed2(p: vec2<i32>) -> u32 {
    return (bitcast<u32>(p.x) * 0x9E3779B1u) ^ (bitcast<u32>(p.y) * 0x85EBCA77u);
}

fn unit(h: u32) -> f32 {
    return f32(h & 0xFFFFFFu) / 16777215.0;
}

fn rand2(p: vec2<i32>) -> f32 {
    return unit(scramble(seed2(p)));
}

// Three independent random numbers per cell.
fn rand23(p: vec2<i32>) -> vec3<f32> {
    let h = scramble(seed2(p));
    let k = scramble(h + 0x6C8E9CF5u);
    return vec3<f32>(unit(h), unit(k), unit(scramble(k + 0x3C6EF372u)));
}

fn rand1(x: f32) -> f32 {
    return rand2(vec2<i32>(i32(floor(x)), 71));
}

fn fade2(f: vec2<f32>) -> vec2<f32> {
    return f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
}

fn noise1(x: f32) -> f32 {
    let i = floor(x);
    let f = x - i;
    return mix(rand1(i), rand1(i + 1.0), f * f * (3.0 - 2.0 * f));
}

fn noise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fade2(p - i);
    let c = vec2<i32>(i);
    let a = mix(rand2(c), rand2(c + vec2<i32>(1, 0)), f.x);
    let b = mix(rand2(c + vec2<i32>(0, 1)), rand2(c + vec2<i32>(1, 1)), f.x);
    return mix(a, b, f.y);
}

fn noise3(p: vec3<f32>) -> f32 {
    let z = floor(p.z);
    let f = p.z - z;
    let a = noise2(p.xy + z * vec2<f32>(37.17, 91.43));
    let b = noise2(p.xy + (z + 1.0) * vec2<f32>(37.17, 91.43));
    return mix(a, b, f * f * (3.0 - 2.0 * f));
}

fn fbm(p0: vec2<f32>, octaves: i32) -> f32 {
    var p = p0;
    var amp = 0.5;
    var sum = 0.0;
    var total = 0.0;
    for (var i = 0; i < octaves; i++) {
        sum += amp * noise2(p);
        total += amp;
        p = vec2<f32>(1.62 * p.x + 1.18 * p.y, -1.18 * p.x + 1.62 * p.y) + 11.3;
        amp *= 0.5;
    }
    return sum / total;
}

fn fbm3(p0: vec3<f32>, octaves: i32) -> f32 {
    var p = p0;
    var amp = 0.5;
    var sum = 0.0;
    var total = 0.0;
    for (var i = 0; i < octaves; i++) {
        sum += amp * noise3(p);
        total += amp;
        p = vec3<f32>(1.62 * p.x + 1.18 * p.y, -1.18 * p.x + 1.62 * p.y, p.z * 1.9) + 7.7;
        amp *= 0.5;
    }
    return sum / total;
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn linear(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2));
}

fn encoded(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
}

// Pushes a colour away from grey.
fn vivid(c: vec3<f32>, k: f32) -> vec3<f32> {
    return max(mix(vec3<f32>(luma(c)), c, k), vec3<f32>(0.0));
}

fn paint(i: i32) -> vec3<f32> {
    return b_layer[0].palette[clamp(i, 0, 4)].rgb;
}

// The palette as a closed loop, `x` in turns.
fn wheel(x: f32) -> vec3<f32> {
    let k = fract(x) * 5.0;
    let i = i32(floor(k)) % 5;
    let f = fract(k);
    return mix(paint(i), paint((i + 1) % 5), f * f * (3.0 - 2.0 * f));
}

fn band_at(i: i32) -> f32 {
    let k = clamp(i, 0, 23);
    return b_layer[0].bands[k / 4][k % 4];
}

// The spectrum at `x` in 0..1, low to high.
fn band(x: f32) -> f32 {
    let k = sat(x) * 23.0;
    let i = i32(floor(k));
    let f = fract(k);
    return mix(band_at(i), band_at(i + 1), f * f * (3.0 - 2.0 * f));
}

fn mirrored(uv: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(1.0) - abs(fract(uv * 0.5) * 2.0 - vec2<f32>(1.0));
}

fn soft_at(uv: vec2<f32>) -> vec3<f32> {
    let l = b_layer[0];
    if l.has_soft < 0.5 {
        return wheel(uv.x * 0.3 + uv.y * 0.2) * 0.5;
    }
    let inset = 1.0 / l.soft_px.xy;
    let m = clamp(mirrored(uv), inset, vec2<f32>(1.0) - inset);
    return linear(textureSampleLevel(t_soft, s_linear, l.soft_uv.xy + m * l.soft_uv.zw, 0.0).rgb);
}

fn tap(texel: vec2<f32>) -> vec3<f32> {
    let px = b_layer[0].image_px;
    let uv = b_layer[0].image_uv;
    let m = clamp(mirrored(texel / px.xy) * px.xy, vec2<f32>(0.5), px.xy - vec2<f32>(0.5));
    return textureSampleLevel(t_image, s_linear, uv.xy + m / px.zw, 0.0).rgb;
}

// The picture, enlarged with a cubic filter so covers stay crisp at any size.
fn image_at(uv: vec2<f32>) -> vec3<f32> {
    if b_layer[0].has_image < 0.5 {
        return soft_at(uv);
    }
    let at = uv * b_layer[0].image_px.xy;
    let base = floor(at - 0.5) + 0.5;
    let f = at - base;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w12 = w1 + w2;
    let t0 = base - 1.0;
    let t3 = base + 2.0;
    let t12 = base + w2 / w12;
    var c = tap(vec2<f32>(t12.x, t12.y)) * w12.x * w12.y;
    c += tap(vec2<f32>(t0.x, t12.y)) * w0.x * w12.y;
    c += tap(vec2<f32>(t3.x, t12.y)) * w3.x * w12.y;
    c += tap(vec2<f32>(t12.x, t0.y)) * w12.x * w0.y;
    c += tap(vec2<f32>(t12.x, t3.y)) * w12.x * w3.y;
    let total = w12.x * w12.y + (w0.x + w3.x) * w12.y + w12.x * (w0.y + w3.y);
    return linear(c / total);
}

fn quick_image(uv: vec2<f32>) -> vec3<f32> {
    if b_layer[0].has_image < 0.5 {
        return soft_at(uv);
    }
    return linear(tap(uv * b_layer[0].image_px.xy));
}

// The picture's middle as a disc, `q` in -1..1 and y up; covers that aren't square keep their shape.
fn on_disc(q: vec2<f32>) -> vec2<f32> {
    let ia = b_layer[0].image_px.x / max(b_layer[0].image_px.y, 1.0);
    let fit = select(vec2<f32>(1.0, ia), vec2<f32>(1.0 / max(ia, 0.01), 1.0), ia > 1.0);
    return vec2<f32>(0.5) + vec2<f32>(q.x, -q.y) * 0.5 * fit;
}

// Centred, y up, the frame is one unit tall.
fn centred(uv: vec2<f32>) -> vec2<f32> {
    let res = b_layer[0].res;
    return vec2<f32>((uv.x - 0.5) * res.x / res.y, 0.5 - uv.y);
}

fn aspect() -> f32 {
    return b_layer[0].res.x / b_layer[0].res.y;
}

fn pixel() -> f32 {
    return 1.0 / b_layer[0].res.y;
}

// Out-of-focus specks drifting through the light.
fn motes(p: vec2<f32>, t: f32, scale: f32, size: f32, amount: f32) -> f32 {
    let q = p * scale + vec2<f32>(t * 0.11, -t * 0.17);
    let i = floor(q);
    let r = rand23(vec2<i32>(i));
    if r.x > amount {
        return 0.0;
    }
    let sway = vec2<f32>(sin(t * (0.3 + r.y) + r.z * TAU), cos(t * (0.25 + r.z) + r.y * TAU)) * 0.16;
    let d = length(fract(q) - 0.5 - sway);
    let radius = size * (0.35 + 0.65 * r.z);
    let blink = 0.35 + 0.65 * noise1(t * 0.8 + r.y * 40.0);
    return smoothstep(radius, radius * 0.55, d) * blink * (0.3 + 0.7 * r.y);
}

// The last step of every scene: the layer's alpha, dissolving through drifting ink.
fn shown(color: vec3<f32>, uv: vec2<f32>) -> vec4<f32> {
    let a = b_layer[0].alpha;
    if a >= 0.999 {
        return vec4<f32>(max(color, vec3<f32>(0.0)), 1.0);
    }
    let n = fbm(centred(uv) * 2.6 + b_layer[0].seed * 3.1, 3);
    let edge = smoothstep(n - 0.16, n + 0.16, a * 1.32 - 0.16);
    // The front of the ink glows.
    let front = 4.0 * edge * (1.0 - edge);
    return vec4<f32>(max(color, vec3<f32>(0.0)) + paint(0) * front * 0.35, edge);
}

// --- footage --- //

@fragment
fn fs_footage(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let frame = centred(v.uv);
    let t = l.time;
    // A hand-held camera: slow sway, never quite still.
    let sway = vec2<f32>(noise1(t * 0.31 + 3.0) - 0.5, noise1(t * 0.27 + 17.0) - 0.5);
    let push = 1.0 + 0.035 * min(l.age, 12.0) / 12.0 + 0.018 * l.bass;
    let zoom = max(l.shot.z, 1.0) * push;
    var p = turn(frame, l.shot.w + (noise1(t * 0.23 + 31.0) - 0.5) * 0.018) / zoom;
    p.y = -p.y;
    let ia = l.image_px.x / l.image_px.y;
    let asp = aspect();
    let s = max(asp / ia, 1.0);
    let span = vec2<f32>(ia * s, s);
    let half_view = 0.5 * vec2<f32>(asp, 1.0) / span / zoom;
    let centre = clamp(l.shot.xy, min(half_view, vec2<f32>(0.5)), max(vec2<f32>(1.0) - half_view, vec2<f32>(0.5)));
    var uv = p / span + centre + sway * 0.03 / zoom;

    // Bright areas sit closer, so the picture gains depth as the camera sways.
    let near = luma(soft_at(uv));
    let lean = vec2<f32>(sin(t * 0.37), cos(t * 0.29)) * 0.014 + sway * 0.05;
    uv += (sqrt(near) - 0.45) * lean;

    let sharp = image_at(uv);
    let soft = soft_at(uv);
    let crisp = max(sharp + (sharp - soft) * 0.22, vec3<f32>(0.0));
    // Shallow focus: the edges melt, and more of the frame does while words are on it.
    let away = length(frame * vec2<f32>(0.75, 1.0));
    let melt = mix(smoothstep(0.12, 0.72, away) * 0.55 + 0.3, smoothstep(0.35, 0.95, away) * 0.6, l.focus);
    var c = mix(crisp, soft, melt);
    c = vivid(c, 1.18);
    c *= mix(0.54, 1.05, l.focus) * (0.92 + 0.3 * l.bass * l.energy + 0.12 * l.beat);

    // Light leaks roll in from the edges.
    let lt = t * 0.13 + l.seed * 7.0;
    let side = vec2<f32>(asp * 0.5 * sin(lt), 0.42 * cos(lt * 1.31));
    let leak = pow(sat(1.0 - length((frame - side) * vec2<f32>(0.72, 1.1))), 3.0);
    let other = pow(sat(1.0 - length((frame + side * vec2<f32>(1.1, 0.8)) * vec2<f32>(0.8, 1.2))), 3.0);
    c += vivid(paint(0), 1.35) * leak * (0.16 + 0.4 * l.energy + 0.2 * l.beat);
    c += vivid(paint(2), 1.35) * other * (0.10 + 0.3 * l.energy);

    var dust = motes(frame, t, 5.0, 0.055, 0.4) * 0.5 + motes(frame + 3.7, t * 1.3, 9.0, 0.06, 0.45) * 0.35;
    dust += motes(frame + 9.1, t * 0.7, 2.6, 0.12, 0.35) * 0.18;
    c += (soft * 1.4 + paint(1) * 0.5 + 0.12) * dust * (0.35 + 0.9 * l.high + 0.35 * l.energy);
    return shown(c, v.uv);
}

// --- liquid --- //

// How far the silk is folded at `p`, and where that point of the picture went.
fn silk(p: vec2<f32>, t: f32) -> vec3<f32> {
    let a = vec2<f32>(fbm(p * 1.1 + vec2<f32>(t, -t * 0.7), 3), fbm(p * 1.1 + vec2<f32>(5.2 - t * 0.8, 1.3 + t), 3));
    let q = p + (a - 0.5) * 2.1;
    let b = vec2<f32>(fbm(q * 1.35 + vec2<f32>(-t * 0.6, 8.1), 3), fbm(q * 1.35 + vec2<f32>(2.8, 3.4 + t * 0.9), 3));
    let h = fbm(p * 0.9 + (b - 0.5) * 3.0, 3);
    return vec3<f32>(b, h);
}

@fragment
fn fs_liquid(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let p = centred(v.uv);
    let t = l.travel * 0.075;
    let at = p * (1.05 - 0.05 * l.bass) + l.seed * 4.0;
    let s = silk(at, t);
    let e = 0.012;
    let sx = silk(at + vec2<f32>(e, 0.0), t).z;
    let sy = silk(at + vec2<f32>(0.0, e), t).z;
    let slope = vec2<f32>(sx - s.z, sy - s.z) / e;
    let normal = normalize(vec3<f32>(-slope * 0.85, 1.0));

    let uv = vec2<f32>(0.5, 0.5) + vec2<f32>(p.x, -p.y) * 0.32 + (s.xy - 0.5) * 1.25;
    var base = soft_at(uv);
    let ink = wheel(s.z * 1.1 + s.x * 0.5 + t * 0.12 + l.seed);
    base = mix(base, ink, 0.35) * 1.15;
    base = vivid(base, 1.3);

    let sun = normalize(vec3<f32>(cos(t * 1.7), 0.65, 0.55));
    let lit = sat(dot(normal, sun));
    let gloss = pow(sat(dot(normal, normalize(sun + vec3<f32>(0.0, 0.0, 1.0)))), 42.0);
    let rim = pow(1.0 - normal.z, 2.0);
    var c = base * (0.28 + 0.95 * lit);
    c += (base * 0.7 + 0.25) * gloss * (0.35 + 0.8 * l.high + 0.45 * l.beat);
    c += vivid(paint(1), 1.3) * rim * (0.5 + 0.6 * l.mid);
    // Thin veins of light run along the folds with the bass.
    let vein = pow(1.0 - abs(sin(s.z * 15.0 + t * 1.5)), 9.0);
    c += vivid(ink, 1.35) * vein * (0.08 + 0.75 * l.bass * l.energy);
    c *= mix(0.62, 1.0, l.focus);
    return shown(c, v.uv);
}

// --- aurora --- //

fn stars(p: vec2<f32>, t: f32, density: f32) -> f32 {
    var sum = 0.0;
    var q = p * 26.0;
    for (var i = 0; i < 3; i++) {
        let cell = floor(q);
        let r = rand23(vec2<i32>(cell) + vec2<i32>(i * 57, 13));
        let at = fract(q) - 0.5 - (r.yz - 0.5) * 0.7;
        let size = pixel() * 26.0 * (1.0 + f32(i) * 0.4);
        let on = step(r.x, density);
        let twinkle = 0.55 + 0.45 * sin(t * (1.0 + 3.0 * r.y) + r.z * TAU);
        sum += on * smoothstep(size * 1.6, size * 0.2, length(at)) * twinkle * (0.3 + 1.2 * r.z * r.z);
        q = turn(q, 0.7) * 1.55 + 19.0;
    }
    return sum;
}

fn curtain(p: vec2<f32>, t: f32, k: f32) -> vec3<f32> {
    let l = b_layer[0];
    let far = 1.0 - k * 0.2;
    let x = p.x * (0.8 + k * 0.32) + k * 13.7 + l.seed * 9.0;
    // The ribbon folds back on itself: where it bunches up, it shines brighter.
    let fold = 0.42 * (fbm(vec2<f32>(x * 0.9 - t * 0.08, t * 0.09 + k * 3.0), 3) - 0.5);
    let along = x + fold * 1.9;
    let foot = 0.02 + 0.085 * k + 0.2 * (fbm(vec2<f32>(along * 0.95, t * 0.06 + k * 5.0), 3) - 0.35);
    let loud = band(0.12 + 0.76 * fract(along * 0.23 + k * 0.19));
    let tall = (0.2 + 0.2 * noise2(vec2<f32>(along * 1.7, t * 0.21 + k)) + 0.26 * loud) * (0.75 + 0.7 * l.energy) * far;
    let h = (p.y - foot) / max(tall, 0.03);
    let body = smoothstep(-0.045, 0.05, h) * exp(-max(h, 0.0) * 2.3);
    let rays = 0.42 + 0.9 * pow(noise2(vec2<f32>(along * 21.0 + 1.2 * sin(along * 3.0), t * 0.55 + k * 9.0)), 2.0)
        + 0.4 * noise2(vec2<f32>(along * 62.0, t * 0.9));
    let hem = exp(-pow(h * 9.0, 2.0));
    let low = mix(vivid(paint(0), 1.5), vec3<f32>(0.10, 0.95, 0.45), 0.28);
    let high = mix(vivid(paint(2), 1.5), vec3<f32>(0.42, 0.12, 0.95), 0.28);
    let tint = mix(low, mix(vivid(paint(1), 1.45), high, sat(h * 0.8 - 0.4)), sat(h * 1.5));
    return (tint * body * rays + (low * 0.7 + 0.25) * hem * 0.32) * far;
}

fn moon(p: vec2<f32>) -> vec4<f32> {
    let l = b_layer[0];
    // It crosses the sky once per song.
    let a = mix(0.86, 0.14, l.progress) * PI;
    let at = vec2<f32>(cos(a) * aspect() * 0.42, 0.02 + sin(a) * 0.3);
    let r = 0.068;
    let d = length(p - at);
    let q = (p - at) / r;
    var disc = image_at(on_disc(q));
    let z = sqrt(max(1.0 - dot(q, q), 0.0));
    disc = (disc * 1.5 + 0.10) * (0.35 + 0.75 * z);
    let mask = smoothstep(r + pixel(), r - pixel(), d);
    let halo = (exp(-d * 9.0) * 0.34 + exp(-d * 30.0) * 0.6) * (0.75 + 0.5 * l.bass);
    return vec4<f32>(mix((paint(0) * 0.7 + 0.3) * halo, disc, mask), mask);
}

fn sky(p: vec2<f32>, t: f32) -> vec3<f32> {
    let l = b_layer[0];
    let up = sat(p.y + 0.18);
    var c = mix(paint(1) * 0.10 + paint(3) * 0.05 + vec3<f32>(0.004, 0.008, 0.02), vec3<f32>(0.0015, 0.003, 0.010), pow(up, 0.55));
    let m = moon(p);
    let milk = fbm(turn(p, 0.6) * vec2<f32>(1.3, 4.2) + 4.0, 4);
    c += (vec3<f32>(0.016, 0.018, 0.034) + paint(2) * 0.02) * pow(milk, 2.5) * 2.0;
    c += vec3<f32>(0.85, 0.92, 1.0) * stars(p, t, 0.34) * smoothstep(-0.12, 0.2, p.y) * (0.55 + 0.5 * l.high) * (1.0 - m.a);
    c = mix(c + m.rgb, m.rgb, m.a);
    var glow = vec3<f32>(0.0);
    for (var k = 0; k < 4; k++) {
        glow += curtain(p, t, f32(k));
    }
    return c + glow * (0.42 + 0.35 * l.energy + 0.4 * l.bass * l.energy);
}

fn ridge(x: f32, k: f32) -> f32 {
    var h = 0.0;
    var amp = 0.5;
    var q = x * (1.1 + k * 0.7) + k * 31.7 + 5.0;
    for (var i = 0; i < 6; i++) {
        h += amp * (1.0 - abs(2.0 * noise1(q) - 1.0));
        q = q * 2.07 + 3.1;
        amp *= 0.47;
    }
    return h;
}

@fragment
fn fs_aurora(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let t = l.time;
    var p = centred(v.uv);
    let shore = -0.235;
    let water = p.y < shore;
    let depth = max(shore - p.y, 0.0);
    var q = p;
    if water {
        // The lake: a rippled mirror.
        let z = 1.0 / (depth + 0.035);
        let ripple = noise2(vec2<f32>(p.x * z * 0.9 + t * 0.25, z * 5.0 - t * 1.1)) - 0.5;
        let fine = noise2(vec2<f32>(p.x * z * 3.1 - t * 0.5, z * 13.0 - t * 2.3)) - 0.5;
        q.y = 2.0 * shore - p.y + (ripple * 0.055 + fine * 0.02) * (0.4 + depth * 5.0) * (1.0 + 0.9 * l.bass);
        q.x += (ripple * 0.03 + fine * 0.012) * (0.3 + depth * 3.0);
    }
    var c = sky(q, t);
    // Three ranges of mountains, the far ones lost in the glow.
    let haze = paint(1) * 0.05 + paint(0) * 0.03 + vec3<f32>(0.003, 0.006, 0.013);
    for (var k = 0; k < 3; k++) {
        let f = f32(k);
        let top = shore + 0.012 + (0.19 - f * 0.052) * pow(ridge(q.x + f * 0.4 + l.seed * 6.0, f), 1.7);
        let m = smoothstep(top + pixel() * 1.2, top - pixel() * 1.2, q.y);
        let snow = smoothstep(0.05, 0.0, top - q.y) * 0.22 * (1.0 - f * 0.4);
        c = mix(c, haze * (1.0 - f * 0.42) * (1.0 + snow * 5.0), m);
    }
    if water {
        c *= mix(0.72, 0.4, sat(depth * 3.0));
        let glint = pow(noise2(vec2<f32>(p.x * 90.0, (depth + 0.02) * 420.0 - t * 1.5)), 14.0);
        c += (paint(0) * 0.6 + 0.3) * glint * (0.15 + 0.8 * l.high);
        c += haze * 0.5;
    } else {
        // Mist over the shore.
        c += haze * 1.6 * exp(-(p.y - shore) * 16.0) * (0.5 + 0.8 * noise2(vec2<f32>(p.x * 3.0 - t * 0.07, t * 0.05)));
    }
    c += haze * 1.2 * exp(-abs(p.y - shore) * 90.0);
    c *= mix(0.8, 1.05, l.focus);
    return shown(c, v.uv);
}

// --- warp --- //

@fragment
fn fs_warp(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let t = l.time;
    var p = centred(v.uv);
    let eye = vec2<f32>(sin(t * 0.21) * 0.11, cos(t * 0.17) * 0.07);
    p -= eye;
    p = turn(p, 0.12 * sin(t * 0.11) + t * 0.025);
    let r = length(p) + 1e-4;
    let dir = p / r;
    let way = l.travel;

    // Clouds rushing past on the tunnel's wall.
    let deep = log(r);
    let spin = turn(dir, deep * 0.55 + way * 0.06);
    let wall = vec3<f32>(spin * 1.7, deep * 1.5 - way * 0.55);
    let cloud = fbm3(wall, 4);
    let streaks = noise3(vec3<f32>(spin * 7.0, deep * 0.9 - way * 0.9));
    let tint = wheel(cloud * 0.9 + deep * 0.10 + t * 0.012 + l.seed);
    var c = vivid(tint, 1.45) * pow(cloud, 3.2) * 3.4 * smoothstep(0.02, 0.55, r) * (0.45 + 0.7 * l.energy);
    c += vivid(paint(1), 1.4) * pow(streaks, 5.0) * smoothstep(0.1, 0.9, r) * (0.35 + 1.1 * l.mid);

    // Stars stretch into lines the faster it goes.
    let speed = 0.35 + 0.8 * l.energy + 0.9 * l.beat;
    for (var i = 0; i < 7; i++) {
        let k = f32(i);
        let z = fract(k / 7.0 + way * 0.085);
        let lane = floor(k / 7.0 + way * 0.085);
        let scale = mix(15.0, 0.55, pow(z, 0.62));
        let q = p * scale + vec2<f32>(k * 7.13, lane * 3.71 + k * 1.9);
        let base = floor(q);
        for (var n = 0; n < 4; n++) {
            let cell = base + vec2<f32>(f32(n & 1), f32(n >> 1u)) - step(fract(q), vec2<f32>(0.5));
            let rnd = rand23(vec2<i32>(cell) + vec2<i32>(i * 91, 7));
            if rnd.x > 0.42 {
                continue;
            }
            let at = q - cell - 0.5 - (rnd.yz - 0.5) * 0.8;
            let along = dot(at, dir);
            let across = abs(at.x * dir.y - at.y * dir.x);
            let len = 0.05 + speed * 0.42 * z;
            let thin = 0.006 + 0.022 * rnd.y * (1.0 - z * 0.5) + pixel() * scale * 0.7;
            let body = smoothstep(thin, 0.0, across) * smoothstep(-len, 0.0, along) * smoothstep(thin * 1.6, 0.0, along);
            let fade = smoothstep(0.0, 0.25, z) * smoothstep(1.0, 0.8, z);
            let color = mix(vec3<f32>(1.0), vivid(wheel(rnd.z), 1.5), 0.62);
            c += color * body * fade * (1.3 + 2.0 * l.high + 1.2 * l.beat) * (0.5 + rnd.y);
        }
    }

    // The far end, breathing with the bass, and a ring of light thrown out on every beat.
    let core = vivid(paint(0), 1.35) * 0.7 + 0.3;
    c += core * (0.0028 / (r * r + 0.0035)) * (0.45 + 1.1 * l.bass + 0.6 * l.beat);
    c += core * exp(-r * 5.0) * (0.10 + 0.35 * l.energy);
    let ring = (1.0 - l.beat) * 1.25;
    c += vivid(paint(2), 1.5) * exp(-pow((r - ring) * (18.0 - 9.0 * ring), 2.0)) * l.beat * 1.1 * smoothstep(0.02, 0.3, ring);
    c *= mix(0.72, 1.05, l.focus);
    return shown(c, v.uv);
}

// --- halo --- //

@fragment
fn fs_halo(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let t = l.time;
    let p = centred(v.uv);
    let px = pixel();
    let r = length(p) + 1e-5;
    let a = atan2(p.x, p.y);
    let ring = mix(0.365, 0.305, l.focus) * (1.0 + 0.022 * l.bass + 0.012 * l.beat);
    // 0 at the bottom, 1 at the top, the same on both sides.
    let around = 1.0 - abs(a) / PI;

    // A dark room lit by the cover.
    var c = soft_at(vec2<f32>(0.5 + p.x * 0.4, 0.5 - p.y * 0.4) + 0.05 * vec2<f32>(sin(t * 0.1), cos(t * 0.13))) * 0.16;
    c *= smoothstep(1.25, 0.2, r);
    let beam = fbm3(vec3<f32>(p / r * 2.3, t * 0.16), 3);
    let fine = noise3(vec3<f32>(p / r * 9.0, t * 0.35));
    let rays = pow(beam, 2.6) * (0.5 + fine) * exp(-max(r - ring, 0.0) * 2.7);
    c += vivid(wheel(around * 0.5 + t * 0.02), 1.4) * rays * (0.35 + 1.5 * l.energy * (0.4 + l.bass)) * step(ring, r);

    // The spectrum around the record.
    let bars = 156.0;
    let turnx = (a / TAU + 0.5) * bars;
    let id = floor(turnx);
    let mid_a = ((id + 0.5) / bars - 0.5) * TAU;
    let low = 1.0 - abs(mid_a) / PI;
    let level = band(1.0 - low);
    let tall = 0.006 + 0.17 * pow(level, 1.25) * (0.75 + 0.5 * l.energy);
    let across = abs(fract(turnx) - 0.5) * TAU / bars * r;
    let half_w = TAU / bars * ring * 0.29;
    let start = ring * 1.035;
    let bar = smoothstep(half_w + px, half_w - px, across) * smoothstep(start - px, start + px, r) * smoothstep(start + tall + px, start + tall - px, r);
    let hue = vivid(wheel((1.0 - low) * 0.8 + t * 0.015), 1.45);
    let up = sat((r - start) / max(tall, 0.001));
    c += mix(hue, hue + 0.55, up * up) * bar * (0.85 + 0.9 * level);
    c += hue * exp(-max(r - start - tall * 0.5, 0.0) * 26.0) * step(start, r) * level * 0.42;
    // Its echo inside.
    let inner = ring * 0.985;
    let dip = tall * 0.28;
    c += hue * smoothstep(half_w + px, half_w - px, across) * smoothstep(inner - dip - px, inner - dip + px, r) * smoothstep(inner + px, inner - px, r) * 0.3;
    c += (hue + 0.4) * smoothstep(px * 1.8, 0.0, abs(r - ring * 1.01)) * (0.55 + 0.8 * l.beat);

    // Sparks orbiting the ring.
    for (var i = 0; i < 3; i++) {
        let k = f32(i);
        let orbit = vec2<f32>((a / TAU + t * (0.012 + 0.008 * k) * select(1.0, -1.0, i == 1)) * (34.0 + 13.0 * k), (r - ring) * 17.0 - t * 0.12 * (1.0 + k * 0.4) + k * 4.0);
        let wrap = 34.0 + 13.0 * k;
        let cell = floor(orbit);
        let rnd = rand23(vec2<i32>(i32(cell.x) - i32(floor(cell.x / wrap) * wrap), i32(cell.y)) + vec2<i32>(0, i * 40));
        let d = length((fract(orbit) - 0.5 - (rnd.yz - 0.5) * 0.6) * vec2<f32>(r * TAU / wrap * 17.0, 1.0));
        let spark = step(rnd.x, 0.3) * smoothstep(0.09, 0.0, d) * smoothstep(0.0, 0.05, r - ring) * exp(-(r - ring) * 5.0);
        c += (vivid(wheel(rnd.y), 1.4) + 0.3) * spark * (0.5 + 1.6 * l.high + 0.6 * l.beat);
    }

    // The light steps back from the lines of words across it.
    c *= 1.0 - 0.62 * (1.0 - l.focus) * smoothstep(0.27, 0.08, abs(p.y - 0.02));

    // The record: the cover, edge to edge in vinyl.
    let disc = ring * 0.955;
    let label = disc * 0.74;
    let spin = turn(p, t * 0.42);
    let picture = image_at(on_disc(spin / label));
    let groove = 0.5 + 0.5 * sin(r * 900.0) * smoothstep(0.004, 0.0015, px);
    let gaps = smoothstep(0.35, 0.6, noise1(r * 130.0));
    var glint = pow(abs(cos(a + 0.6 + 0.10 * sin(t * 0.3))), 22.0) + 0.6 * pow(abs(cos(a - 0.9)), 34.0);
    glint *= 0.55 + 0.45 * groove;
    var vinyl = vec3<f32>(0.006) + (paint(0) * 0.35 + 0.10) * glint * (0.35 + 0.65 * gaps);
    vinyl += hue * 0.25 * smoothstep(disc - 0.02, disc, r) * (0.3 + l.bass);
    let sheen = 1.0 + 0.4 * pow(abs(cos(a + 0.6)), 14.0);
    var record = mix(vinyl, picture * sheen * (0.95 + 0.18 * l.beat), smoothstep(label + px, label - px, r));
    record *= 1.0 - 0.75 * smoothstep(0.012, 0.0, abs(r - label)) * 0.5;
    let hole = disc * 0.030;
    record = mix(record, vec3<f32>(0.0), smoothstep(hole + px, hole - px, r) * l.focus);
    // Words need a calm middle.
    record *= mix(0.17 + 0.10 * smoothstep(0.1, disc, r), 1.0, l.focus);
    c = mix(c, record, smoothstep(disc + px, disc - px, r));
    return shown(c, v.uv);
}

// --- neon --- //

fn sunset(p: vec2<f32>, t: f32) -> vec3<f32> {
    let l = b_layer[0];
    let hot = vivid(mix(paint(0), vec3<f32>(1.0, 0.18, 0.42), 0.35), 1.5);
    let cool = vivid(mix(paint(2), vec3<f32>(0.16, 0.10, 0.75), 0.4), 1.4);
    let h = sat(p.y * 1.9);
    var c = mix(hot * 0.42, cool * 0.13, smoothstep(0.0, 0.32, h));
    c = mix(c, vec3<f32>(0.004, 0.003, 0.016), smoothstep(0.2, 1.0, h));
    c += vec3<f32>(1.0, 0.92, 0.98) * stars(p + 2.0, t, 0.3) * smoothstep(0.12, 0.5, p.y) * 0.8;

    // The sun is the cover, sliced by the haze.
    let at = vec2<f32>(0.0, 0.205);
    let radius = 0.2 * (1.0 + 0.035 * l.bass + 0.02 * l.beat);
    let q = (p - at) / radius;
    let d = length(q);
    let warm = mix(vec3<f32>(1.0, 0.16, 0.38), vec3<f32>(1.0, 0.78, 0.25), sat(q.y * 0.5 + 0.5));
    let face = image_at(on_disc(q));
    let body = mix(mix(warm, hot + 0.15, 0.3) * 1.5, face * 1.7 + warm * 0.22, 0.62);
    let slit = q.y * 7.5 - t * 0.22;
    let gap = sat(0.42 - q.y * 0.55);
    let cut = smoothstep(gap - 0.03, gap + 0.03, abs(fract(slit) - 0.5) * 2.0);
    let open = mix(1.0, cut, smoothstep(0.35, 0.15, q.y));
    let e = pixel() / radius;
    let disc = smoothstep(1.0 + e, 1.0 - e, d);
    c = mix(c, body, disc * open);
    c += (hot * 0.8 + warm * 0.3) * exp(-max(d - 1.0, 0.0) * 2.6) * (0.35 + 0.5 * l.bass + 0.3 * l.beat) * (1.0 - disc * 0.7);
    return c;
}

@fragment
fn fs_neon(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let t = l.time;
    let px = pixel();
    let shore = -0.09;
    var p = centred(v.uv);
    p.x += 0.02 * sin(t * 0.21);
    let y = p.y - shore;
    let hot = vivid(mix(paint(0), vec3<f32>(1.0, 0.18, 0.55), 0.3), 1.6);
    let line_c = vivid(mix(paint(1), vec3<f32>(0.15, 0.75, 1.0), 0.35), 1.6);
    var c: vec3<f32>;
    if y > 0.0 {
        c = sunset(vec2<f32>(p.x, y), t);
        // Mountains drawn by the spectrum, highest at the sides.
        for (var k = 0; k < 2; k++) {
            let f = f32(k);
            let x = p.x * (1.0 + f * 0.35) + f * 0.13;
            let grid = 26.0 - f * 6.0;
            let g = x * grid;
            let i = floor(g);
            let side0 = sat((abs(i / grid) - 0.16) * 2.1);
            let side1 = sat((abs((i + 1.0) / grid) - 0.16) * 2.1);
            let b0 = band(abs(i / grid) * 1.05);
            let b1 = band(abs((i + 1.0) / grid) * 1.05);
            let peak0 = side0 * (0.035 + 0.10 * rand1(i + 50.0 + f * 77.0) + 0.20 * b0) * (1.0 - f * 0.35);
            let peak1 = side1 * (0.035 + 0.10 * rand1(i + 51.0 + f * 77.0) + 0.20 * b1) * (1.0 - f * 0.35);
            let fx = fract(g);
            let top = mix(peak0, peak1, fx);
            let steep = sqrt(1.0 + pow((peak1 - peak0) * grid, 2.0));
            let inside = smoothstep(top + px, top - px, y);
            let shade = vec3<f32>(0.004, 0.003, 0.014) + line_c * 0.03 * sat(y * 6.0);
            c = mix(c, shade, inside);
            let edge = exp(-pow((y - top) / (px * 1.6 * steep), 2.0));
            let rib = exp(-pow(min(fx, 1.0 - fx) / (grid * px * 1.1), 2.0)) * inside * 0.4;
            let mesh_a = abs(fract(y / max(top, 0.002) * 3.0) - 0.5);
            let mesh = smoothstep(0.42, 0.5, mesh_a) * inside * 0.22;
            c += line_c * (edge * 1.3 + rib + mesh) * (0.55 + 0.8 * l.mid) * step(0.0015, top);
        }
        c += hot * exp(-y * 34.0) * 0.6;
    } else {
        // The endless grid, wet enough to mirror the sky.
        let depth = -y + 1e-4;
        let z = 0.115 / depth;
        let gx = p.x * z * 7.0;
        let gz = z * 3.1 + l.travel * 1.35;
        let wx = px * z * 7.0 * 1.1;
        let wz = px * z * z * 3.1 / 0.115 * 1.1;
        let lx = abs(fract(gx + 0.5) - 0.5);
        let lz = abs(fract(gz + 0.5) - 0.5);
        let far = exp(-z * 0.34);
        let vline = exp(-pow(lx / max(wx, 0.012), 2.0)) * min(1.0, 0.012 / max(wx, 1e-5) + 0.35);
        let hline = exp(-pow(lz / max(wz, 0.012), 2.0)) * min(1.0, 0.012 / max(wz, 1e-5) + 0.2);
        let halo = exp(-lx * 11.0) * 0.16 + exp(-lz * 11.0) * 0.16;
        // Every beat sends a wave of light toward the viewer.
        let wave = exp(-pow((depth - pow(1.0 - l.beat, 1.6) * 0.5) * 15.0, 2.0)) * l.beat;
        let wobble = (noise2(vec2<f32>(p.x * z * 5.0, gz * 2.0)) - 0.5) * 0.02;
        let mirror = sunset(vec2<f32>(p.x + wobble, depth * 1.15 + wobble), t);
        c = mirror * 0.24 * exp(-depth * 2.2) + vec3<f32>(0.003, 0.002, 0.010);
        c += line_c * (vline + hline) * far * (0.75 + 0.9 * l.bass + 0.5 * l.beat);
        c += line_c * halo * far * (0.35 + 0.6 * l.bass);
        c += (hot + 0.15) * wave * (0.25 + 1.6 * (vline + hline));
        c += hot * exp(-depth * 26.0) * (0.75 + 0.6 * l.bass);
    }
    c *= mix(0.74, 1.05, l.focus);
    return shown(c, v.uv);
}

// --- rain --- //

// City lights, out of focus.
fn city(p: vec2<f32>, t: f32, blur: f32) -> vec3<f32> {
    let l = b_layer[0];
    var c = soft_at(vec2<f32>(0.5 + p.x * 0.42, 0.5 - p.y * 0.55)) * 0.24;
    c += vivid(paint(1), 1.2) * 0.035 * smoothstep(0.35, -0.5, p.y);
    for (var i = 0; i < 4; i++) {
        let k = f32(i);
        let scale = 2.2 + k * 1.0;
        let q = p * scale + vec2<f32>(t * (0.018 + 0.014 * k) + k * 5.3, k * 2.7);
        let base = floor(q);
        let rnd = rand23(vec2<i32>(base) + vec2<i32>(i * 31, 5));
        // Fewer lights up high, like a street.
        let height = (base.y + 0.5 - k * 2.7) / scale;
        if rnd.x > mix(0.62, 0.16, sat(height * 1.5 + 0.5)) {
            continue;
        }
        // Offset, radius and blur together stay inside the light's own cell.
        let d = length(fract(q) - 0.5 - (rnd.yz - 0.5) * 0.15);
        let radius = 0.14 + 0.11 * rnd.y;
        let soft_edge = 0.02 + blur * 0.12;
        let disc = smoothstep(radius + soft_edge, radius - soft_edge, d);
        let rim = 0.72 + 0.5 * smoothstep(radius * 0.55, radius, d) * (1.0 - blur * 0.7);
        let beat = 0.45 + 1.15 * band(rnd.z) + 0.2 * sin(t * (0.7 + rnd.y) + rnd.z * TAU);
        let warm = mix(vec3<f32>(1.0, 0.50, 0.17), vec3<f32>(1.0, 0.12, 0.09), step(0.72, rnd.y));
        let color = mix(warm, vivid(wheel(rnd.z + k * 0.2), 1.6), 0.58);
        c += color * disc * rim * beat * (0.36 - 0.05 * k);
    }
    return c;
}

// One layer of drops sliding down the glass: which way it bends the view, how much water is
// there, and how clear its trail has wiped the glass.
fn drops(p: vec2<f32>, t: f32, scale: f32, id0: i32) -> vec4<f32> {
    let grid = vec2<f32>(scale, scale * 0.24);
    var q = p * grid;
    let column = floor(q.x);
    let shift = rand2(vec2<i32>(i32(column), id0));
    // Drops stick, swell, and then run.
    let clock = t * (0.075 + 0.07 * shift) + shift * 17.0;
    q.y += floor(clock) * 1.37 + shift * 3.0;
    let run = fract(clock);
    let cell = vec2<f32>(column, floor(q.y));
    let r = rand23(vec2<i32>(cell) + vec2<i32>(id0 * 17, id0));
    let f = fract(q) - vec2<f32>(0.5, 0.0);
    if r.x > 0.72 {
        return vec4<f32>(0.0);
    }
    let slide = run * run * (3.0 - 2.0 * run);
    let y = mix(0.96, 0.06, mix(run * 0.18, slide, smoothstep(0.35, 1.0, run)));
    let sway = (r.y - 0.5) * 0.5;
    let wander = sway + 0.10 * sin(f.y * 21.0 + r.z * 9.0) * (0.5 - abs(sway));
    let ratio = grid.x / grid.y;
    let to = vec2<f32>(f.x - (sway + 0.10 * sin(y * 21.0 + r.z * 9.0) * (0.5 - abs(sway))), (f.y - y) * ratio);
    let size = 0.13 + 0.12 * r.z;
    let life = smoothstep(0.0, 0.08, run) * smoothstep(1.0, 0.9, run);
    // Fuller at the bottom.
    let shape = length(to * vec2<f32>(1.0, select(0.72, 1.0, to.y < 0.0)));
    let head = smoothstep(size, size * 0.55, shape) * life;
    var bend = to / size * head;
    // The trail breaks into beads.
    let above = smoothstep(y, y + 0.03, f.y) * smoothstep(0.98, 0.6, f.y);
    let track = smoothstep(size * 0.8, size * 0.35, abs(f.x - wander)) * above * life;
    let bead_y = (fract(f.y * 13.0 + r.z) - 0.5) * ratio / 13.0;
    let bead_to = vec2<f32>(f.x - wander, bead_y);
    let bead_r = size * 0.42 * (0.4 + 0.6 * rand1(floor(f.y * 13.0 + r.z) + r.y * 90.0));
    let bead = smoothstep(bead_r, bead_r * 0.5, length(bead_to)) * above * life;
    bend += bead_to / max(bead_r, 0.001) * bead * (1.0 - head);
    return vec4<f32>(bend, max(head, bead), track);
}

fn specks(p: vec2<f32>, t: f32, scale: f32) -> vec3<f32> {
    let q = p * scale;
    let r = rand23(vec2<i32>(floor(q)) + vec2<i32>(3, 77));
    let to = fract(q) - 0.5 - (r.xy - 0.5) * 0.6;
    let age = fract(t * 0.035 + r.z * 7.0);
    let size = 0.22 * r.z * smoothstep(0.0, 0.15, age) * smoothstep(1.0, 0.7, age);
    let m = smoothstep(size, size * 0.4, length(to)) * step(0.25, r.x);
    return vec3<f32>(to / max(size, 0.02) * m, m);
}

@fragment
fn fs_rain(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let t = l.travel;
    let p = centred(v.uv) + vec2<f32>(0.012 * sin(l.time * 0.2), 0.0);
    let near = drops(p, t, 6.5, 1);
    let mid = drops(p + vec2<f32>(3.33, 0.41), t * 1.15, 11.0, 2);
    let far = drops(p + vec2<f32>(7.77, 0.13), t * 1.3, 18.0, 3) * vec4<f32>(0.8, 0.8, 1.0, 0.7);
    let still = specks(p, t, 34.0);
    let tiny = specks(p + 4.0, t * 1.4, 61.0);
    var bend = near.xy + mid.xy * (1.0 - near.z) + far.xy * (1.0 - max(near.z, mid.z));
    let run = max(max(near.z, mid.z), far.z);
    bend += (still.xy * 0.8 + tiny.xy * 0.6) * (1.0 - run);
    let water = max(run, max(still.z * 0.8, tiny.z * 0.6));
    let clear = max(max(near.w, mid.w), max(far.w, water));

    // Through a drop the street hangs upside down.
    let view = p - bend * vec2<f32>(0.26, 0.34) * water;
    var c = city(view, l.time, mix(1.0, 0.12, clear));
    // Breath on the glass, wiped away by the drops.
    let fog = 0.55 + 0.45 * fbm(p * 3.0 + l.seed, 3);
    c = mix(c * 0.86 + soft_at(vec2<f32>(0.5 + p.x * 0.3, 0.5 - p.y * 0.3)) * 0.10 * fog + vec3<f32>(0.004, 0.005, 0.008), c * 1.12, clear);
    let shine = pow(sat(dot(normalize(vec3<f32>(bend, 0.75)), normalize(vec3<f32>(-0.45, 0.62, 0.55)))), 18.0) * water;
    c += (paint(0) * 0.4 + 0.42) * shine * 0.55;
    c *= 1.0 - 0.38 * water * smoothstep(0.35, 1.0, length(bend));

    // Far-off lightning on the hardest hits.
    let strike = l.beat * l.beat * smoothstep(0.55, 0.95, l.bass * l.energy * 1.25);
    let bolt = 0.4 + 0.6 * noise2(vec2<f32>(p.x * 1.4 + floor(l.time * 0.5) * 7.0, p.y * 0.8));
    c += (vec3<f32>(0.50, 0.60, 0.95) * 0.13 + paint(2) * 0.06) * strike * bolt * bolt * smoothstep(-0.35, 0.5, p.y);
    c *= mix(0.85, 1.12, l.focus);
    return shown(c, v.uv);
}

// --- kaleido --- //

@fragment
fn fs_kaleido(v: Full) -> @location(0) vec4<f32> {
    let l = b_layer[0];
    let t = l.travel;
    var p = centred(v.uv);
    let r0 = length(p);
    p = turn(p, t * 0.055 + 0.18 * l.beat * r0);
    let folds = 8.0;
    var glow_line = 0.0;
    var q = p * (1.5 - 0.10 * l.bass);
    for (var i = 0; i < 3; i++) {
        let a = atan2(q.y, q.x) / TAU * folds + 0.25 * sin(t * 0.09 + f32(i));
        let r = length(q);
        let f = abs(fract(a) - 0.5);
        let ang = f / folds * TAU;
        glow_line += exp(-f * r * 26.0) * 0.30 + exp(-(0.5 - f) * r * 26.0) * 0.18;
        q = vec2<f32>(cos(ang), sin(ang)) * r;
        q = turn(q - vec2<f32>(0.46 + 0.12 * sin(t * 0.13), 0.10 + 0.05 * cos(t * 0.17)), t * 0.07 + f32(i) * 1.1) * 1.32;
    }
    let uv = vec2<f32>(0.5) + q * 0.34 + vec2<f32>(sin(t * 0.045), cos(t * 0.037)) * 0.25;
    let glass = quick_image(uv);
    let soft = soft_at(uv * 0.8 + 0.1);
    var c = mix(soft, glass, mix(0.55, 0.92, l.focus)) * 1.15;
    c = vivid(c, 1.35);
    let facet = 0.72 + 0.4 * sin(q.x * 9.0 + q.y * 7.0 + t * 0.5);
    c *= facet;
    let shine = vivid(wheel(r0 * 0.8 - t * 0.05 + l.seed), 1.5);
    c += shine * glow_line * (0.10 + 0.6 * l.mid * l.energy + 0.35 * l.beat);
    // Rings of light pulse out from the middle.
    let ring = pow(0.5 + 0.5 * cos(r0 * 21.0 - t * 1.5), 14.0);
    c += shine * ring * (0.03 + 0.4 * l.bass * l.energy);
    c += (shine + 0.3) * 0.004 / (r0 * r0 + 0.012) * (0.3 + 0.8 * l.bass);
    c *= smoothstep(1.35, 0.25, r0) * mix(0.5, 0.82, l.focus);
    return shown(c, v.uv);
}

// --- putting the stage into the window --- //

struct Placed {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) at: vec2<f32>,
}

@vertex
fn vs_place(@builtin(vertex_index) index: u32) -> Placed {
    let corner = vec2<f32>(f32(index & 1u), 0.5 * f32(index & 2u));
    let at = place.bounds.xy + corner * place.bounds.zw;
    var out: Placed;
    out.position = vec4<f32>(at / place.viewport * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
    out.uv = corner;
    out.at = at;
    return out;
}

@fragment
fn fs_place(v: Placed) -> @location(0) vec4<f32> {
    var c = textureSampleLevel(t_source, s_linear, v.uv, 0.0).rgb;
    c *= 1.0 - sat(place.dim);
    // Highlights roll off instead of clipping, and keep some of their colour.
    let peak = max(max(c.r, c.g), max(c.b, 1e-5));
    let rolled = c * ((1.0 - exp(-1.3 * peak)) / peak);
    let each = vec3<f32>(1.0) - exp(-1.3 * c);
    c = encoded(mix(each, rolled, 0.45));
    // Half a step of noise hides the bands of smooth gradients.
    let n = rand23(vec2<i32>(v.position.xy) + vec2<i32>(i32(place.frame) * 37, i32(place.frame) * 101));
    c += (n - 0.5) / 255.0;
    let half_size = place.bounds.zw * 0.5;
    let rel = v.at - place.bounds.xy - half_size;
    let left = select(place.radii.y, place.radii.x, rel.x < 0.0);
    let below = select(place.radii.z, place.radii.w, rel.x < 0.0);
    let radius = min(select(below, left, rel.y < 0.0), min(half_size.x, half_size.y));
    let q = abs(rel) - half_size + radius;
    let d = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
    let a = place.opacity * select(1.0, sat(0.5 - d), radius > 0.0);
    // Both blend modes agree when the picture is opaque; premultiply for the edges.
    return vec4<f32>(c, a);
}

// --- glow --- //

fn from_source(uv: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(t_source, s_linear, uv, 0.0).rgb;
}

@fragment
fn fs_glow_first(v: Full) -> @location(0) vec4<f32> {
    let e = glow.texel;
    var c = vec3<f32>(0.0);
    var total = 0.0;
    for (var i = 0; i < 4; i++) {
        let at = vec2<f32>(f32(i & 1) * 2.0 - 1.0, f32(i >> 1u) * 2.0 - 1.0);
        let s = linear(from_source(v.uv + at * e));
        // Single hot pixels don't get to flicker.
        let w = 1.0 / (1.0 + luma(s));
        c += s * w;
        total += w;
    }
    c /= total;
    let peak = max(c.r, max(c.g, c.b));
    let knee = glow.threshold * 0.6;
    let soft = clamp(peak - glow.threshold + knee, 0.0, 2.0 * knee);
    let keep = max(soft * soft / (4.0 * knee + 1e-4), peak - glow.threshold) / max(peak, 1e-4);
    return vec4<f32>(c * keep, 1.0);
}

@fragment
fn fs_glow_down(v: Full) -> @location(0) vec4<f32> {
    let e = glow.texel;
    var c = from_source(v.uv) * 4.0;
    c += from_source(v.uv + e * vec2<f32>(1.0, 1.0)) + from_source(v.uv + e * vec2<f32>(-1.0, 1.0));
    c += from_source(v.uv + e * vec2<f32>(1.0, -1.0)) + from_source(v.uv + e * vec2<f32>(-1.0, -1.0));
    return vec4<f32>(c / 8.0, 1.0);
}

@fragment
fn fs_glow_up(v: Full) -> @location(0) vec4<f32> {
    let e = glow.texel * 0.5;
    var c = from_source(v.uv + e * vec2<f32>(2.0, 0.0)) + from_source(v.uv - e * vec2<f32>(2.0, 0.0));
    c += from_source(v.uv + e * vec2<f32>(0.0, 2.0)) + from_source(v.uv - e * vec2<f32>(0.0, 2.0));
    c += 2.0 * (from_source(v.uv + e) + from_source(v.uv - e));
    c += 2.0 * (from_source(v.uv + e * vec2<f32>(1.0, -1.0)) + from_source(v.uv + e * vec2<f32>(-1.0, 1.0)));
    return vec4<f32>(c / 12.0 * glow.strength, 1.0);
}

// --- lens --- //

fn film_at(uv: vec2<f32>, fringe: vec2<f32>) -> vec3<f32> {
    if dot(fringe, fringe) < 1e-9 {
        return linear(from_source(uv));
    }
    let r = from_source(uv + fringe).r;
    let g = from_source(uv).g;
    let b = from_source(uv - fringe).b;
    // The half-way samples keep the fringe a smear instead of three copies.
    let rg = from_source(uv + fringe * 0.5).rg;
    let gb = from_source(uv - fringe * 0.5).gb;
    return linear(vec3<f32>(mix(r, rg.x, 0.45), (g * 2.0 + rg.y + gb.x) * 0.25, mix(b, gb.y, 0.45)));
}

@fragment
fn fs_lens(v: Full) -> @location(0) vec4<f32> {
    let asp = lens.res.x / lens.res.y;
    let t = lens.time;
    var p = (v.uv - 0.5) * vec2<f32>(asp, 1.0);
    let r2 = dot(p, p);
    let from_centre = p;
    p = turn(p, lens.roll) / lens.zoom;
    var uv = p / vec2<f32>(asp, 1.0) + 0.5 - lens.shake;

    var fringe = (v.uv - 0.5) * (0.25 + r2 * 1.9) * lens.aberration * 2.0;
    var tape = 0.0;
    if lens.vhs > 0.0 {
        let line = floor(v.uv.y * 270.0);
        let tick = floor(t * 24.0);
        // A torn band rolls up the picture and every line jitters a little.
        let roll_y = fract(t * 0.11);
        let band_d = abs(fract(v.uv.y - roll_y + 0.5) - 0.5);
        let torn = smoothstep(0.045, 0.0, band_d);
        let jitter = rand2(vec2<i32>(i32(line), i32(tick))) - 0.5;
        let wave = noise2(vec2<f32>(v.uv.y * 9.0, t * 2.6)) - 0.5;
        uv.x += lens.vhs * (jitter * 0.0011 + wave * 0.0022 + torn * (jitter * 0.03 + 0.008));
        fringe += vec2<f32>(0.0028, 0.0) * lens.vhs;
        let speck = rand2(vec2<i32>(i32(v.uv.x * 420.0), i32(line)) + vec2<i32>(i32(tick) * 131, i32(tick) * 17));
        tape = torn * step(0.93, speck) * 0.30 * lens.vhs;
    }

    var c = film_at(uv, fringe);
    if lens.radial > 0.003 {
        var streak = c;
        let away = (uv - 0.5) * lens.radial * 0.16;
        let start = rand2(vec2<i32>(v.position.xy)) - 0.5;
        for (var i = 1; i < 9; i++) {
            let k = (f32(i) + start) / 9.0;
            streak += film_at(uv - away * k, fringe) * (1.0 + 0.5 * k);
        }
        c = mix(c, streak / 11.9, sat(lens.radial * 2.0) * smoothstep(0.01, 0.35, r2));
    }
    if lens.bloom > 0.0 {
        let light = textureSampleLevel(t_glow, s_linear, uv, 0.0).rgb;
        // Film halation: the widest part of the glow turns red.
        let warm = vec3<f32>(light.r * 1.16, light.g * 0.98, light.b * 0.94);
        c += warm * lens.bloom * (vec3<f32>(1.0) - min(c, vec3<f32>(1.0)) * 0.55);
    }
    // A flash overexposes what is there; it doesn't cover the frame in white.
    c = c * (1.0 + 4.0 * lens.flash) + vec3<f32>(1.0, 0.97, 0.92) * lens.flash * lens.flash * 0.3;

    let y = luma(c);
    c = max(mix(vec3<f32>(y), c, lens.saturation), vec3<f32>(0.0));
    if lens.warmth > 0.0 {
        let lights = vec3<f32>(1.10, 1.01, 0.86);
        let darks = vec3<f32>(0.90, 1.00, 1.14);
        c *= mix(vec3<f32>(1.0), mix(darks, lights, smoothstep(0.02, 0.4, y)), lens.warmth);
    }
    c = encoded(c);
    c = mix(vec3<f32>(0.42), c, lens.contrast);

    if lens.vhs > 0.0 {
        let scan = 0.5 + 0.5 * cos(v.uv.y * 270.0 * TAU);
        c *= 1.0 - lens.vhs * 0.13 * scan;
        c += tape;
        c = mix(c, c * vec3<f32>(1.02, 1.0, 1.05) + vec3<f32>(0.012, 0.008, 0.02), lens.vhs);
    }
    let corner = smoothstep(0.18, 1.15, dot(from_centre * vec2<f32>(0.82, 1.18), from_centre * vec2<f32>(0.82, 1.18)) * 1.55);
    c *= 1.0 - lens.vignette * corner;
    if lens.grain > 0.0 {
        // Grain about a pixel and a half wide, strongest in the mid tones, 24 times a second.
        let size = max(lens.res.y / 1080.0, 1.0) * 1.25;
        let at = v.position.xy / size;
        let frame = floor(t * 24.0);
        let shift = vec2<f32>(rand1(frame) * 511.0, rand1(frame + 0.5 + 900.0) * 509.0);
        let g = noise2(at + shift) + noise2(at * 1.9 + shift.yx + 40.0) - 1.0;
        let tone = 0.25 + 1.5 * sat(luma(c)) * (1.0 - 0.55 * sat(luma(c)));
        c += g * lens.grain * 0.17 * tone;
    }
    let bar = smoothstep(0.0, 1.5 / lens.res.y, min(v.uv.y, 1.0 - v.uv.y) - lens.letterbox);
    c *= select(1.0, bar, lens.letterbox > 0.0) * (1.0 - sat(lens.fade));
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
