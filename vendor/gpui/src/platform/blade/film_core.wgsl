// Shared by every scene of crate::film: what a scene is handed each frame, and the tools scenes are made of. A scene's
// own WGSL is added after this. Colours are linear light, HDR; film.wgsl does bloom, tone mapping and grading.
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
    // Camera cut: number of the shot, seconds since it began, seconds since the current line
    // began (100 = no line), 1 while the hook plays (eased).
    cut: vec4<f32>,
    // Beats so far (whole number), words sung so far, seconds since the last word began, snare envelope 1..0.
    hit: vec4<f32>,
    // Where the words are: left, top, right, bottom in 0..1 (eased); all 0.5 when there are none.
    text_box: vec4<f32>,
    // Frame counter, how much text there is 0..1 (eased), 1 during the title card, seconds this frame took.
    extra: vec4<f32>,
    // The song's pace: heat 0 (a ballad) .. 1 (rage), the beat clock (in beats, runs smoothly and evenly: sin(TAU * pace.y)
    // is a sway locked to the tempo), the shot number eased (glides from one shot to the next over seconds), and what is
    // left of a dissolve 1..0.
    pace: vec4<f32>,
    // For bodies that move to the music: seconds one jump lasts (always a tempo people can jump to), the jump clock (a
    // whole number exactly on every beat), how hard the drums go 0..1 (eased over a second or so, 0 when they stop).
    dance: vec4<f32>,
    // How many times the words' height doubles 1080, the sharpest level of the words this pass can show, 0, 0.
    fine: vec4<f32>,
    // Whatever the scene's painter wants its shader to know.
    notes: array<vec4<f32>, 4>,
    // What the listener picked for this scene: the number of the choice (0 = the first) of each of its options, in order.
    knobs: vec4<f32>,
}

var<storage, read> b_layer: array<LayerParams, 1>;
var t_image: texture_2d<f32>;
var t_soft: texture_2d<f32>;
// The words of this frame, laid out for the whole frame (0..1), with mipmaps.
var t_words: texture_2d<f32>;
// The same words as light: widely blurred, linear.
var t_halo: texture_2d<f32>;
// What the scene keeps between frames: the textures its `memory` passes draw, in order, 16-bit float, any use. A pass
// sees its own last picture and what the passes before it have drawn this frame.
var t_flow: texture_2d<f32>;
var t_dye: texture_2d<f32>;
var t_sim2: texture_2d<f32>;
var t_sim3: texture_2d<f32>;
var t_sim4: texture_2d<f32>;
// The scene's own table of numbers, if it has one.
var t_model: texture_2d<f32>;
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

// --- words, light and cameras --- //

// The words as painted: sRGB, premultiplied. `lod` halves the detail of a 1080 pixel tall frame that many times.
fn words_raw(uv: vec2<f32>, lod: f32) -> vec4<f32> {
    let fine = b_layer[0].fine;
    return textureSampleLevel(t_words, s_linear, uv, max(fine.y, select(0.0, lod + fine.x, lod > 0.0)));
}

// The words at `uv`: linear colour (not premultiplied) and coverage. `lod` > 0 blurs them.
fn words_lod(uv: vec2<f32>, lod: f32) -> vec4<f32> {
    let inside = step(0.0, uv.x) * step(uv.x, 1.0) * step(0.0, uv.y) * step(uv.y, 1.0);
    let s = words_raw(uv, lod);
    return vec4<f32>(linear(s.rgb / max(s.a, 0.001)), s.a * inside);
}

fn words_at(uv: vec2<f32>) -> vec4<f32> {
    return words_lod(uv, 0.0);
}

// The words as soft light around them, linear; about a twelfth of the frame wide.
fn halo_at(uv: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(t_halo, s_linear, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0).rgb;
}

fn flow_at(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t_flow, s_linear, uv, 0.0);
}

fn dye_at(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(t_dye, s_linear, uv, 0.0);
}

// From `centred` space (y up, frame one unit tall) back to 0..1.
fn uncentred(p: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(p.x * b_layer[0].res.y / b_layer[0].res.x + 0.5, 0.5 - p.y);
}

// Noise for jittering ray starts: even over the frame and different every frame.
fn jitter(at: vec2<f32>) -> f32 {
    let q = at + 5.588238 * (b_layer[0].extra.x % 64.0);
    return fract(52.9829189 * fract(dot(q, vec2<f32>(0.06711056, 0.00583715))));
}

// Direction through `p` (centred) for a camera at `eye` looking at `target`. `lens` 1 = 53 degrees tall, larger = longer lens.
fn ray(p: vec2<f32>, eye: vec3<f32>, look: vec3<f32>, roll: f32, lens: f32) -> vec3<f32> {
    let f = normalize(look - eye);
    let r = normalize(cross(f, vec3<f32>(sin(roll), cos(roll), 0.0)));
    let u = cross(r, f);
    return normalize(f * lens + r * p.x + u * p.y);
}

// Where `at` lands on screen (centred) for the same camera; z is the distance along the view, <= 0 behind it.
fn project(at: vec3<f32>, eye: vec3<f32>, look: vec3<f32>, roll: f32, lens: f32) -> vec3<f32> {
    let f = normalize(look - eye);
    let r = normalize(cross(f, vec3<f32>(sin(roll), cos(roll), 0.0)));
    let u = cross(r, f);
    let d = at - eye;
    let z = dot(d, f);
    return vec3<f32>(vec2<f32>(dot(d, r), dot(d, u)) * lens / max(z, 0.0001), z);
}

fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = max(k - abs(a - b), 0.0) / k;
    return min(a, b) - h * h * k * 0.25;
}

fn rot3(axis: vec3<f32>, a: f32) -> mat3x3<f32> {
    let c = cos(a);
    let s = sin(a);
    let t = 1.0 - c;
    let n = normalize(axis);
    return mat3x3<f32>(
        vec3<f32>(t * n.x * n.x + c, t * n.x * n.y + s * n.z, t * n.x * n.z - s * n.y),
        vec3<f32>(t * n.x * n.y - s * n.z, t * n.y * n.y + c, t * n.y * n.z + s * n.x),
        vec3<f32>(t * n.x * n.z + s * n.y, t * n.y * n.z - s * n.x, t * n.z * n.z + c));
}

// A random number that holds for one beat (or one word, shot, ...): `lucky(beats, 3.0)`.
fn lucky(n: f32, salt: f32) -> f32 {
    return rand2(vec2<i32>(i32(n), i32(salt) + 401));
}

// A strong, saturated version of a palette colour for lamps and lasers; brightness 1.
fn lamp(i: i32) -> vec3<f32> {
    let c = vivid(paint(i), 1.7);
    return c / max(max(c.r, c.g), max(c.b, 0.001));
}

