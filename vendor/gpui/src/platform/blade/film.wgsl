// The camera of crate::film: puts the words together, then bloom in HDR, tone mapping, the look and grain on the
// scene's own light, and the finished picture into the window.
struct FilmParams {
    res: vec2<f32>,
    time: f32,
    exposure: f32,
    shake: vec2<f32>,
    zoom: f32,
    roll: f32,
    aberration: f32,
    bloom: f32,
    streak: f32,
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
    words: f32,
    halation: f32,
    frame: f32,
}
struct GlowParams {
    texel: vec2<f32>,
    amount: f32,
    kind: f32,
}
// A picture laid onto the words: `turn` and `move_` take its pixels to the frame's, `at` is where it lies in its own
// pixels, `uv` where it is in its texture.
struct CardParams {
    turn: vec4<f32>,
    // The shift, then the frame's size.
    move_: vec4<f32>,
    at: vec4<f32>,
    uv: vec4<f32>,
}
var<uniform> film: FilmParams;
var<uniform> glow: GlowParams;
var<uniform> card: CardParams;
var t_source: texture_2d<f32>;
var t_glow: texture_2d<f32>;
var t_streak: texture_2d<f32>;
var t_words: texture_2d<f32>;
var s_linear: sampler;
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
fn sat(x: f32) -> f32 { return clamp(x, 0.0, 1.0); }
fn luma(c: vec3<f32>) -> f32 { return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)); }
fn linear(c: vec3<f32>) -> vec3<f32> { return pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2)); }
fn encoded(c: vec3<f32>) -> vec3<f32> { return pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2)); }
fn hash(p: vec2<f32>) -> f32 {
    var q = fract(vec3<f32>(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}
fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2<f32>(1.0, 0.0)), u.x), mix(hash(i + vec2<f32>(0.0, 1.0)), hash(i + vec2<f32>(1.0, 1.0)), u.x), u.y);
}
fn src(uv: vec2<f32>) -> vec3<f32> { return min(textureSampleLevel(t_source, s_linear, uv, 0.0).rgb, vec3<f32>(60.0)); }

// --- the words --- //

struct Card {
    @builtin(position) position: vec4<f32>,
    @location(0) at: vec2<f32>,
}

@vertex
fn vs_card(@builtin(vertex_index) index: u32) -> Card {
    let corner = vec2<f32>(f32(index & 1u), 0.5 * f32(index & 2u));
    // One pixel wider all round, so that turned edges have room to be smooth.
    let grow = 1.0 / max(sqrt(abs(card.turn.x * card.turn.w - card.turn.y * card.turn.z)), 0.0001);
    let at = card.at.xy - grow + corner * (card.at.zw + 2.0 * grow);
    let p = vec2<f32>(card.turn.x * at.x + card.turn.z * at.y, card.turn.y * at.x + card.turn.w * at.y) + card.move_.xy;
    var out: Card;
    out.position = vec4<f32>(p / card.move_.zw * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
    out.at = at - card.at.xy;
    return out;
}

// The pictures are premultiplied RGBA in a BGRA texture.
@fragment
fn fs_card(v: Card) -> @location(0) vec4<f32> {
    let size = card.at.zw;
    let scale = sqrt(abs(card.turn.x * card.turn.w - card.turn.y * card.turn.z));
    let edge = min(min(v.at.x, size.x - v.at.x), min(v.at.y, size.y - v.at.y)) * scale;
    // Not past the middle of its last pixels: next to them in the atlas lies something else.
    let half = 0.5 / vec2<f32>(textureDimensions(t_source, 0));
    let uv = clamp(card.uv.xy + v.at / size * card.uv.zw, card.uv.xy + half, card.uv.xy + card.uv.zw - half);
    return textureSampleLevel(t_source, s_linear, uv, 0.0).bgra * (sat(edge + 0.5) * glow.amount);
}

// The next smaller copy of the words.
@fragment
fn fs_half(v: Full) -> @location(0) vec4<f32> {
    return textureSampleLevel(t_source, s_linear, v.uv, 0.0);
}

// --- glow --- //

// Thirteen taps; the first pass also tames single hot pixels.
@fragment
fn fs_glow_down(v: Full) -> @location(0) vec4<f32> {
    let e = glow.texel;
    let a = src(v.uv + e * vec2<f32>(-2.0, -2.0));
    let b = src(v.uv + e * vec2<f32>(0.0, -2.0));
    let c = src(v.uv + e * vec2<f32>(2.0, -2.0));
    let d = src(v.uv + e * vec2<f32>(-2.0, 0.0));
    let m = src(v.uv);
    let f = src(v.uv + e * vec2<f32>(2.0, 0.0));
    let g = src(v.uv + e * vec2<f32>(-2.0, 2.0));
    let h = src(v.uv + e * vec2<f32>(0.0, 2.0));
    let i = src(v.uv + e * vec2<f32>(2.0, 2.0));
    let j = src(v.uv + e * vec2<f32>(-1.0, -1.0));
    let k = src(v.uv + e * vec2<f32>(1.0, -1.0));
    let l = src(v.uv + e * vec2<f32>(-1.0, 1.0));
    let n = src(v.uv + e * vec2<f32>(1.0, 1.0));
    if glow.kind > 0.5 {
        let q0 = (j + k + l + n) * 0.25;
        let q1 = (a + b + d + m) * 0.25;
        let q2 = (b + c + m + f) * 0.25;
        let q3 = (d + m + g + h) * 0.25;
        let q4 = (m + f + h + i) * 0.25;
        let w0 = 0.5 / (1.0 + luma(q0));
        let w1 = 0.125 / (1.0 + luma(q1));
        let w2 = 0.125 / (1.0 + luma(q2));
        let w3 = 0.125 / (1.0 + luma(q3));
        let w4 = 0.125 / (1.0 + luma(q4));
        return vec4<f32>((q0 * w0 + q1 * w1 + q2 * w2 + q3 * w3 + q4 * w4) / (w0 + w1 + w2 + w3 + w4), 1.0);
    }
    return vec4<f32>(m * 0.125 + (a + c + g + i) * 0.03125 + (b + d + f + h) * 0.0625 + (j + k + l + n) * 0.125, 1.0);
}

@fragment
fn fs_glow_up(v: Full) -> @location(0) vec4<f32> {
    let e = glow.texel;
    var c = src(v.uv) * 4.0;
    c += 2.0 * (src(v.uv + e * vec2<f32>(1.0, 0.0)) + src(v.uv - e * vec2<f32>(1.0, 0.0)) + src(v.uv + e * vec2<f32>(0.0, 1.0)) + src(v.uv - e * vec2<f32>(0.0, 1.0)));
    c += src(v.uv + e) + src(v.uv - e) + src(v.uv + e * vec2<f32>(1.0, -1.0)) + src(v.uv + e * vec2<f32>(-1.0, 1.0));
    return vec4<f32>(c / 16.0 * glow.amount, 1.0);
}

// The long blue-ish lines an anamorphic lens draws through bright lamps.
@fragment
fn fs_streak(v: Full) -> @location(0) vec4<f32> {
    var c = vec3<f32>(0.0);
    var total = 0.0;
    for (var i = -10; i <= 10; i++) {
        let k = f32(i);
        let w = exp(-abs(k) * 0.22);
        let s = src(v.uv + vec2<f32>(glow.texel.x * k * glow.amount, 0.0));
        c += select(s, max(s - 1.6, vec3<f32>(0.0)), glow.kind > 0.5) * w;
        total += w;
    }
    return vec4<f32>(c / total, 1.0);
}

// Gaussian blur along `texel`, for the light around words. `kind` 1 reads the words themselves, at the level `amount`.
@fragment
fn fs_blur(v: Full) -> @location(0) vec4<f32> {
    var c = vec3<f32>(0.0);
    var total = 0.0;
    for (var i = -8; i <= 8; i++) {
        let k = f32(i);
        let w = exp(-k * k / 26.0);
        let s = textureSampleLevel(t_source, s_linear, v.uv + glow.texel * k, select(0.0, glow.amount, glow.kind > 0.5));
        c += select(s.rgb, linear(s.rgb / max(s.a, 0.001)) * s.a, glow.kind > 0.5) * w;
        total += w;
    }
    return vec4<f32>(c / total, 1.0);
}

fn curve(x: vec3<f32>) -> vec3<f32> {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

// Filmic: strong lights keep their colour a while, then burn out to white.
fn developed(c0: vec3<f32>) -> vec3<f32> {
    let c = c0 * 0.72;
    let peak = max(max(c.r, c.g), max(c.b, 1e-5));
    let kept = c / peak * curve(vec3<f32>(peak)).x;
    let each = curve(c + max(peak - 2.0, 0.0) * 0.07);
    return mix(each, kept, 0.35);
}

fn scene_at(uv: vec2<f32>) -> vec3<f32> {
    let s = textureSampleLevel(t_source, s_linear, uv, 0.0);
    var c = s.rgb;
    if film.words > 0.0 {
        let w = textureSampleLevel(t_words, s_linear, uv, 0.0);
        c = mix(c, linear(w.rgb / max(w.a, 0.001)) * film.words, w.a * sat(s.a));
    }
    return c;
}

// The same with the words dimmed, for their trail in a rush.
fn trail_at(uv: vec2<f32>) -> vec3<f32> {
    let s = textureSampleLevel(t_source, s_linear, uv, 0.0);
    var c = s.rgb;
    if film.words > 0.0 {
        let w = textureSampleLevel(t_words, s_linear, uv, 0.0);
        c = mix(c, linear(w.rgb / max(w.a, 0.001)) * film.words * 0.10, w.a * sat(s.a) * 0.8);
    }
    return c;
}

@fragment
fn fs_film(v: Full) -> @location(0) vec4<f32> {
    let asp = film.res.x / film.res.y;
    let t = film.time;
    var p = (v.uv - 0.5) * vec2<f32>(asp, 1.0);
    let centre = p;
    let r2 = dot(p, p);
    let c0 = cos(film.roll);
    let s0 = sin(film.roll);
    p = vec2<f32>(c0 * p.x - s0 * p.y, s0 * p.x + c0 * p.y) / film.zoom;
    var uv = p / vec2<f32>(asp, 1.0) + 0.5 - film.shake;
    var fringe = (v.uv - 0.5) * (0.2 + r2 * 1.9) * film.aberration * 2.0;
    var tape = 0.0;
    if film.vhs > 0.0 {
        let row = floor(v.uv.y * 270.0);
        let tick = floor(t * 24.0);
        let band_d = abs(fract(v.uv.y - fract(t * 0.11) + 0.5) - 0.5);
        let torn = smoothstep(0.045, 0.0, band_d);
        let j = hash(vec2<f32>(row, tick)) - 0.5;
        let wave = noise(vec2<f32>(v.uv.y * 9.0, t * 2.6)) - 0.5;
        uv.x += film.vhs * (j * 0.0011 + wave * 0.0022 + torn * (j * 0.03 + 0.008));
        fringe += vec2<f32>(0.0028, 0.0) * film.vhs;
        tape = torn * step(0.93, hash(vec2<f32>(floor(v.uv.x * 420.0) + tick * 3.1, row))) * 0.3 * film.vhs;
    }
    var c = scene_at(uv);
    if dot(fringe, fringe) > 1e-9 {
        let r = scene_at(uv + fringe);
        let b = scene_at(uv - fringe);
        let r1 = scene_at(uv + fringe * 0.5);
        let b1 = scene_at(uv - fringe * 0.5);
        c = vec3<f32>(mix(r.r, r1.r, 0.45), (c.g * 2.0 + r1.g + b1.g) * 0.25, mix(b.b, b1.b, 0.45));
    }
    if film.radial > 0.003 {
        var smear = trail_at(uv);
        let away = (uv - 0.5) * film.radial * 0.16;
        let start = hash(v.position.xy + film.frame * 7.0) - 0.5;
        for (var i = 1; i < 9; i++) {
            smear += trail_at(uv - away * ((f32(i) + start) / 9.0));
        }
        // The rush pulls the picture; the letters stay sharp in front of their own trail.
        var keep = 0.0;
        if film.words > 0.0 {
            keep = textureSampleLevel(t_words, s_linear, uv, 0.0).a * sat(textureSampleLevel(t_source, s_linear, uv, 0.0).a);
            let around = textureSampleLevel(t_words, s_linear, uv, 3.0 + max(log2(film.res.y / 1080.0), 0.0)).a;
            keep = max(keep, 0.72 * smoothstep(0.02, 0.5, around));
        }
        c = mix(c, smear / 9.0, sat(film.radial * 2.0) * smoothstep(0.01, 0.35, r2) * (1.0 - keep));
    }
    // The glow is the sum of six sizes of blur.
    let light = textureSampleLevel(t_glow, s_linear, uv, 0.0).rgb / 6.0;
    c = c * (1.0 - 0.05 * film.bloom) + light * film.bloom * 0.13;
    c += light * vec3<f32>(1.0, 0.25, 0.08) * film.halation * 0.03;
    c += textureSampleLevel(t_streak, s_linear, uv, 0.0).rgb * vec3<f32>(0.75, 0.9, 1.25) * film.streak;
    c = c * film.exposure * (1.0 + 3.0 * film.flash) + vec3<f32>(1.0, 0.97, 0.92) * film.flash * film.flash * 0.35;
    c = developed(c);
    let y = luma(c);
    c = max(mix(vec3<f32>(y), c, film.saturation), vec3<f32>(0.0));
    let tone = mix(vec3<f32>(0.90, 1.0, 1.14), vec3<f32>(1.10, 1.01, 0.86), smoothstep(0.02, 0.4, y));
    c *= mix(vec3<f32>(1.0), tone, film.warmth);
    c = encoded(c);
    c = mix(vec3<f32>(0.42), c, film.contrast);
    if film.vhs > 0.0 {
        c *= 1.0 - film.vhs * 0.13 * (0.5 + 0.5 * cos(v.uv.y * 270.0 * 6.2831853));
        c += tape;
        c = mix(c, c * vec3<f32>(1.02, 1.0, 1.05) + vec3<f32>(0.012, 0.008, 0.02), film.vhs);
    }
    let q = centre * vec2<f32>(0.82, 1.18);
    c *= 1.0 - film.vignette * smoothstep(0.18, 1.15, dot(q, q) * 1.55);
    if film.grain > 0.0 {
        let size = max(film.res.y / 1080.0, 0.6) * 1.3;
        let at = v.position.xy / size + vec2<f32>(hash(vec2<f32>(floor(t * 24.0), 3.0)), hash(vec2<f32>(floor(t * 24.0), 9.0))) * 511.0;
        let g = noise(at) + noise(at.yx * 1.9 + 40.0) - 1.0;
        c += g * film.grain * 0.17 * (0.25 + 1.5 * sat(luma(c)) * (1.0 - 0.55 * sat(luma(c))));
    }
    c += (hash(v.position.xy + film.frame * 3.7) - 0.5) / 255.0;
    let bar = smoothstep(0.0, 1.5 / film.res.y, min(v.uv.y, 1.0 - v.uv.y) - film.letterbox);
    c *= select(1.0, bar, film.letterbox > 0.0) * (1.0 - sat(film.fade));
    return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

// A dissolve: the old shot (t_glow) over the new one, `amount` of it.
@fragment
fn fs_mix(v: Full) -> @location(0) vec4<f32> {
    return mix(textureSampleLevel(t_source, s_linear, v.uv, 0.0), textureSampleLevel(t_glow, s_linear, v.uv, 0.0), glow.amount);
}

// The finished picture in the window: `kind` is its opacity, `amount` how much of the one before is still there, `texel.x`
// its brightness.
@fragment
fn fs_show(v: Full) -> @location(0) vec4<f32> {
    var c = textureSampleLevel(t_source, s_linear, v.uv, 0.0).rgb;
    if glow.amount > 0.0 {
        c = mix(c, textureSampleLevel(t_glow, s_linear, v.uv, 0.0).rgb, glow.amount);
    }
    return vec4<f32>(c * glow.texel.x, 1.0) * glow.kind;
}
