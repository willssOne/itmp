// 3D GPU Compute Shader for itmp Cinema Mode (WGSL)
// Runs one GPU thread per terminal cell on Vulkan/Metal via wgpu 30:
// - True 3D perspective camera (full 180° turn-arounds & 360° 3D orbits!)
// - Real 3D ray-plane word intersection with 3D extruded depth + Z-buffer
// - 6 lyric-adaptive TextFX shaders: Extrude3D, ChromeShine, GlitchSlice, NeonOutline, FireFlicker, LiquidWave
// - GPU letter explosion / shatter VFX on line transitions
// - 3D spinning wireframe ASCII/Braille props (Chanel bag, Diamond, Supercar, Saturn, Crown, etc.)
// - 3D spherical parallax starfield so 180°/360° camera whips feel unmistakably 3D
// - Ordered 4x4 Bayer ANSI-256 steady backdrop for zero ConHost screen tearing

struct Uniforms {
    cols: u32,
    rows: u32,
    word_count: u32,
    shock_count: u32,

    part_count: u32,
    edge_count: u32,
    backdrop_w: u32,
    backdrop_h: u32,

    mood_id: u32,
    // flags bit0=has_backdrop, bit1=mono_studio, bit2=rainbow, bit3=hyper_style
    flags: u32,
    _pad0: u32,
    _pad1: u32,

    fov_scale: f32,
    time: f32,
    bass: f32,
    glitch: f32,

    motion: f32,
    cut_flash: f32,
    kb_zoom: f32,
    kb_pan_x: f32,

    kb_pan_y: f32,
    bright_scale: f32,
    glitch_px: f32,
    letterbox: f32,

    // 3D camera basis
    cam_pos: vec4<f32>,
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,   // points downward in screen Y
    cam_fwd: vec4<f32>,

    // Theme & mood color grading
    mood_grade: vec4<f32>,
    col_bg: vec4<f32>,
    col_accent: vec4<f32>,
    col_gold: vec4<f32>,
    col_bright: vec4<f32>,
    col_faint: vec4<f32>,
    // (ray_origin_x_px, ray_origin_y_px, light_rays, vhs)
    fx_a: vec4<f32>,
    // (mirror, vignette_pulse, chroma_split, film_grain)
    fx_b: vec4<f32>,
    // (duotone, contrast, grid_n, invert)
    fx_c: vec4<f32>,
    col_duo_a: vec4<f32>,
    col_duo_b: vec4<f32>,
    // (beat cut-out freeze, build-up progress, -, -)
    fx_d: vec4<f32>,
};

struct GpuWord {
    // xyz = 3D world center, w = px_w (word width in 5x7 glyph units)
    pos_pxw: vec4<f32>,
    // xyz = right axis scaled by inv_world_scale, w = sung_u_cut
    right_sung: vec4<f32>,
    // xyz = down axis scaled by inv_world_scale, w = explode_t (0..1)
    down_exp: vec4<f32>,
    // xyz = unit plane normal facing camera, w = wave_amp
    norm_wave: vec4<f32>,
    // Screen-space AABB in Braille pixels: (min_x, max_x, min_y, max_y)
    bounds: vec4<f32>,

    char_offset: u32,
    char_len: u32,
    fg_lit: u32,    // 0x00RRGGBB
    fg_unsung: u32, // 0x00RRGGBB

    // wflags: bit0=active_line, bit1=is_singing, bit2=do_glitch, bit3=bold, bits8..15=prio
    wflags: u32,
    // text_fx: 0=Extrude3D, 1=ChromeShine, 2=GlitchSlice, 3=NeonOutline, 4=FireFlicker, 5=LiquidWave
    text_fx: u32,
    seed: u32,
    _pad: u32,
};

struct GpuShockwave {
    scx: f32,
    scy: f32,
    r_scr: f32,
    progress: f32,
};

struct GpuParticle {
    sx: f32,
    sy: f32,
    life: f32,
    color_rgb: u32,
    glyph: u32,   // 0 = Braille spark dot; otherwise exact ASCII/CP437 glyph ('$', '*', '/', '♥', etc.)
    depth: f32,
    _pad0: u32,
    _pad1: u32,
};

struct GpuEdge {
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,

    min_x: f32,
    max_x: f32,
    min_y: f32,
    max_y: f32,

    depth: f32,
    thick: f32,
    color_rgb: u32,
    flags: u32, // bit0=highlight/bold
};

struct GpuCell {
    codepoint: u32,
    fg_rgb: u32,
    bg_rgb: u32,
    flags: u32, // bit0=bold
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var<storage, read> words: array<GpuWord>;
@group(0) @binding(2) var<storage, read> glyphs: array<u32>;
@group(0) @binding(3) var<storage, read> shockwaves: array<GpuShockwave>;
@group(0) @binding(4) var<storage, read> particles: array<GpuParticle>;
@group(0) @binding(5) var<storage, read> backdrop_px: array<u32>;
@group(0) @binding(6) var<storage, read_write> out_cells: array<GpuCell>;
@group(0) @binding(7) var<storage, read> edges: array<GpuEdge>;

const PI: f32 = 3.14159265359;
const TAU: f32 = 6.28318530718;

fn unpack_rgb(packed: u32) -> vec3<f32> {
    let r = f32((packed >> 16u) & 255u) / 255.0;
    let g = f32((packed >> 8u) & 255u) / 255.0;
    let b = f32(packed & 255u) / 255.0;
    return vec3<f32>(r, g, b);
}

fn pack_rgb(c: vec3<f32>) -> u32 {
    let cl = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let r = u32(round(cl.x * 255.0));
    let g = u32(round(cl.y * 255.0));
    let b = u32(round(cl.z * 255.0));
    return (r << 16u) | (g << 8u) | b;
}

fn bayer4(x: u32, y: u32) -> f32 {
    let bx = x & 3u;
    let by = y & 3u;
    let idx = by * 4u + bx;
    var m: f32 = 0.0;
    if (idx == 0u) { m = 0.0; }
    else if (idx == 1u) { m = 8.0; }
    else if (idx == 2u) { m = 2.0; }
    else if (idx == 3u) { m = 10.0; }
    else if (idx == 4u) { m = 12.0; }
    else if (idx == 5u) { m = 4.0; }
    else if (idx == 6u) { m = 14.0; }
    else if (idx == 7u) { m = 6.0; }
    else if (idx == 8u) { m = 3.0; }
    else if (idx == 9u) { m = 11.0; }
    else if (idx == 10u) { m = 1.0; }
    else if (idx == 11u) { m = 9.0; }
    else if (idx == 12u) { m = 15.0; }
    else if (idx == 13u) { m = 7.0; }
    else if (idx == 14u) { m = 13.0; }
    else { m = 5.0; }
    return (m / 16.0) - 0.5;
}

fn pack_bg_ansi256(c: vec3<f32>, cx: u32, cy: u32) -> u32 {
    let cl = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let d = bayer4(cx, cy);

    let luma = dot(cl, vec3<f32>(0.299, 0.587, 0.114));
    let gray_f = clamp((luma * 255.0 - 8.0) / 10.0 + d * 0.7, 0.0, 23.0);
    let gray_i = u32(round(gray_f));
    let gray_v = (8.0 + f32(gray_i) * 10.0) / 255.0;
    let gray_col = vec3<f32>(gray_v);
    let gray_idx = select(232u + gray_i, 16u, luma < 0.022);
    let d_gray = dot(cl - gray_col, cl - gray_col);

    let cr = clamp(cl * 255.0 + vec3<f32>(d * 22.0), vec3<f32>(0.0), vec3<f32>(255.0));
    let ri = u32(select(0.0, clamp(floor((cr.x - 35.0) / 40.0), 1.0, 5.0), cr.x >= 55.0));
    let gi = u32(select(0.0, clamp(floor((cr.y - 35.0) / 40.0), 1.0, 5.0), cr.y >= 55.0));
    let bi = u32(select(0.0, clamp(floor((cr.z - 35.0) / 40.0), 1.0, 5.0), cr.z >= 55.0));
    let rv = select(0.0, (55.0 + f32(ri) * 40.0) / 255.0, ri > 0u);
    let gv = select(0.0, (55.0 + f32(gi) * 40.0) / 255.0, gi > 0u);
    let bv = select(0.0, (55.0 + f32(bi) * 40.0) / 255.0, bi > 0u);
    let cube_col = vec3<f32>(rv, gv, bv);
    let d_cube = dot(cl - cube_col, cl - cube_col);

    if (d_gray <= d_cube * 1.08) {
        return gray_idx;
    }
    return 16u + 36u * ri + 6u * gi + bi;
}

fn sample_backdrop_raw(uv: vec2<f32>) -> vec3<f32> {
    let bw = f32(u.backdrop_w);
    let bh = f32(u.backdrop_h);
    let fx = clamp(uv.x, 0.0, 0.9999) * (bw - 1.0);
    let fy = clamp(uv.y, 0.0, 0.9999) * (bh - 1.0);
    let x0 = u32(floor(fx));
    let y0 = u32(floor(fy));
    let x1 = min(x0 + 1u, u.backdrop_w - 1u);
    let y1 = min(y0 + 1u, u.backdrop_h - 1u);
    let tx = fx - f32(x0);
    let ty = fy - f32(y0);

    let c00 = unpack_rgb(backdrop_px[y0 * u.backdrop_w + x0]);
    let c10 = unpack_rgb(backdrop_px[y0 * u.backdrop_w + x1]);
    let c01 = unpack_rgb(backdrop_px[y1 * u.backdrop_w + x0]);
    let c11 = unpack_rgb(backdrop_px[y1 * u.backdrop_w + x1]);

    return mix(mix(c00, c10, tx), mix(c01, c11, tx), ty);
}

fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(123.34, 456.21));
    q += dot(q, q + 45.32);
    return fract(q.x * q.y);
}

fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}

fn fbm(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var v = 0.0;
    var a = 0.5;
    for (var i = 0; i < 3; i++) {
        v += a * vnoise(p);
        p = p * 2.03 + vec2<f32>(17.1, 31.7);
        a *= 0.5;
    }
    return v;
}

// Steady ambient procedural mood backdrop (no full-screen temporal thrashing in ConHost!)
fn procedural_mood_bg(uv: vec2<f32>, ndc: vec2<f32>) -> vec3<f32> {
    let base = u.col_bg.xyz;
    let acc = u.col_accent.xyz;
    let gld = u.col_gold.xyz;

    if (u.mood_id == 0u) {
        let horizon = 0.45;
        let glow = exp(-abs(uv.y - horizon) * 10.0) * 0.24;
        return base + acc * glow * 0.45 + vec3<f32>(0.24, 0.05, 0.14) * glow;
    } else if (u.mood_id == 1u) {
        let w = sin(ndc.x * 4.5 + sin(ndc.y * 3.5)) * 0.5 + 0.5;
        return base + gld * (w * w * 0.14);
    } else if (u.mood_id == 2u) {
        let r = length(ndc);
        let neb = fbm(uv * 3.2);
        return base + mix(vec3<f32>(0.05, 0.09, 0.22), acc, neb) * 0.22 * (1.0 - r * 0.35);
    } else if (u.mood_id == 3u) {
        let n = fbm(uv * 4.0);
        let heat = pow(clamp((1.1 - uv.y) * n, 0.0, 1.0), 1.5);
        return base + mix(vec3<f32>(0.26, 0.03, 0.04), vec3<f32>(0.78, 0.22, 0.05), heat) * 0.28;
    } else if (u.mood_id == 4u) {
        let mist = fbm(uv * 3.0);
        return base + vec3<f32>(0.06, 0.11, 0.19) * mist;
    } else if (u.mood_id == 5u) {
        let n = fbm(uv * vec2<f32>(4.0, 5.5));
        return base + vec3<f32>(0.03, 0.17, 0.26) * n * 0.72;
    } else if (u.mood_id == 6u) {
        let band = exp(-abs(ndc.y + sin(ndc.x * 2.5) * 0.20) * 3.8);
        return base + mix(vec3<f32>(0.24, 0.08, 0.14), gld, band) * band * 0.24;
    } else if (u.mood_id == 7u) {
        let fog = fbm(uv * 3.0);
        return base + vec3<f32>(0.05, 0.15, 0.10) * fog * 0.7;
    } else if (u.mood_id == 8u) {
        let n = fbm(uv * 3.5);
        return base + mix(vec3<f32>(0.16, 0.04, 0.20), acc, n) * 0.22;
    } else if (u.mood_id == 9u) {
        // Desert Mirage: warm canyon sunset glow
        let dune = smoothstep(0.35, 0.85, uv.y + sin(uv.x * 5.0) * 0.08);
        return base + mix(vec3<f32>(0.34, 0.14, 0.06), vec3<f32>(0.16, 0.07, 0.04), dune) * 0.55;
    } else if (u.mood_id == 10u) {
        // Arctic Ice: aurora ribbon shimmer
        let aur = exp(-abs(ndc.y + sin(ndc.x * 3.2) * 0.24) * 4.5);
        return base + mix(vec3<f32>(0.06, 0.22, 0.30), vec3<f32>(0.12, 0.36, 0.28), uv.x) * aur * 0.55;
    } else if (u.mood_id == 11u) {
        // Club Laser: hazy purple/blue stage spotlights
        let b1 = exp(-abs(ndc.x + ndc.y * 0.6) * 5.0);
        let b2 = exp(-abs(ndc.x - ndc.y * 0.6) * 5.0);
        return base + vec3<f32>(0.24, 0.06, 0.32) * b1 * 0.5 + vec3<f32>(0.06, 0.20, 0.34) * b2 * 0.5;
    } else if (u.mood_id == 12u) {
        // Tokyo Drift: crimson-magenta neon rain reflection
        let n = fbm(uv * vec2<f32>(5.0, 2.5));
        return base + mix(vec3<f32>(0.28, 0.04, 0.14), vec3<f32>(0.06, 0.18, 0.28), n) * 0.45;
    } else if (u.mood_id == 13u) {
        // Gothic Cathedral: deep crimson candlelight vault
        let arch = abs(sin(uv.x * 9.0));
        return base + vec3<f32>(0.18, 0.05, 0.08) * (1.0 - arch * 0.6) * (1.0 - uv.y * 0.4) * 0.55;
    } else if (u.mood_id == 14u) {
        // Retro VHS: magenta-cyan vaporwave horizon
        let glow = exp(-abs(uv.y - 0.52) * 8.0);
        return base + mix(vec3<f32>(0.32, 0.08, 0.24), vec3<f32>(0.06, 0.26, 0.32), uv.y) * (0.28 + glow * 0.45);
    } else if (u.mood_id == 15u) {
        // Volcanic Ash: glowing dark magma veins
        let n = fbm(uv * 5.2);
        let vein = smoothstep(0.55, 0.78, n);
        return base + vec3<f32>(0.42, 0.08, 0.02) * vein * 0.65;
    } else if (u.mood_id == 16u) {
        // Cloud Heaven: silver-gold twilight cloudbank
        let cl = fbm(uv * vec2<f32>(3.0, 4.5));
        return base + mix(vec3<f32>(0.10, 0.12, 0.22), vec3<f32>(0.28, 0.22, 0.18), cl) * 0.50;
    } else {
        // Underground Subway: moody slate concrete & sodium tunnel light
        let beam = exp(-abs(ndc.x) * 3.5) * (1.0 - uv.y * 0.5);
        return base + vec3<f32>(0.18, 0.16, 0.12) * beam * 0.55;
    }
}

fn glyph_bit(char_idx: u32, row: u32, col: u32) -> bool {
    let base_i = char_idx * 2u;
    var row_byte: u32 = 0u;
    if (row < 4u) {
        row_byte = (glyphs[base_i] >> (row * 8u)) & 0xFFu;
    } else {
        row_byte = (glyphs[base_i + 1u] >> ((row - 4u) * 8u)) & 0xFFu;
    }
    return ((row_byte >> (4u - col)) & 1u) != 0u;
}

fn sample_word_glyph(w: GpuWord, u_loc: f32, v_loc: f32) -> bool {
    let px_w = w.pos_pxw.w;
    if (u_loc < 0.0 || u_loc >= px_w || v_loc < 0.0 || v_loc >= 7.0) {
        return false;
    }
    let ui = u32(u_loc);
    let vi = u32(v_loc);
    let ci = ui / 6u;
    let cx_px = ui % 6u;
    if (cx_px < 5u && ci < w.char_len) {
        return glyph_bit(w.char_offset + ci, vi, cx_px);
    }
    return false;
}

// Neon outline helper: true if on the outer perimeter of a glyph stroke (hollow cyber text!)
fn sample_word_outline(w: GpuWord, u_loc: f32, v_loc: f32) -> bool {
    let center = sample_word_glyph(w, u_loc, v_loc);
    if (!center) {
        return false;
    }
    let l = sample_word_glyph(w, u_loc - 0.65, v_loc);
    let r = sample_word_glyph(w, u_loc + 0.65, v_loc);
    let t = sample_word_glyph(w, u_loc, v_loc - 0.65);
    let b = sample_word_glyph(w, u_loc, v_loc + 0.65);
    return !(l && r && t && b);
}

fn dist_to_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let ab = b - a;
    let len2 = dot(ab, ab);
    if (len2 < 1e-4) {
        return length(p - a);
    }
    let t = clamp(dot(p - a, ab) / len2, 0.0, 1.0);
    return length(p - (a + ab * t));
}

fn braille_bit_for(sub_x: u32, sub_y: u32) -> u32 {
    if (sub_x == 0u) {
        if (sub_y == 0u) { return 0x01u; }
        if (sub_y == 1u) { return 0x02u; }
        if (sub_y == 2u) { return 0x04u; }
        return 0x40u;
    } else {
        if (sub_y == 0u) { return 0x08u; }
        if (sub_y == 1u) { return 0x10u; }
        if (sub_y == 2u) { return 0x20u; }
        return 0x80u;
    }
}

@compute @workgroup_size(16, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let cell_x = gid.x;
    let cell_y = gid.y;
    if (cell_x >= u.cols || cell_y >= u.rows) {
        return;
    }

    let pw = f32(u.cols * 2u);
    let ph = f32(u.rows * 4u);
    let cx = pw * 0.5;
    let cy = ph * 0.5;
    let inv_half_min = 2.0 / max(min(pw, ph), 1.0);

    // Cinematic letterbox bars
    let bar_rows = u.letterbox * f32(u.rows) * 0.11;
    if (bar_rows > 0.25 && (f32(cell_y) + 0.5 < bar_rows || f32(u.rows - cell_y) - 0.5 < bar_rows)) {
        let bar_bg = select(pack_bg_ansi256(vec3<f32>(0.0), cell_x, cell_y), 0u, (u.flags & 16u) != 0u);
        out_cells[cell_y * u.cols + cell_x] = GpuCell(32u, 0u, bar_bg, 0u);
        return;
    }

    let uv = vec2<f32>(
        (f32(cell_x) + 0.5) / max(f32(u.cols), 1.0),
        (f32(cell_y) + 0.5) / max(f32(u.rows), 1.0)
    );
    let ndc = uv * 2.0 - vec2<f32>(1.0);

    // 1. Shockwave localized UV refraction & glow
    let cell_px = vec2<f32>(f32(cell_x) * 2.0 + 1.0, f32(cell_y) * 4.0 + 2.0);
    var refract_uv = vec2<f32>(0.0);
    var shock_glow = 0.0;
    for (var s = 0u; s < u.shock_count; s++) {
        let sw = shockwaves[s];
        let dvec = cell_px - vec2<f32>(sw.scx, sw.scy);
        let dist = length(dvec);
        let band = abs(dist - sw.r_scr);
        if (band < 12.0 && dist > 1.0) {
            let fade = (1.0 - sw.progress);
            let k = (1.0 - band / 12.0) * fade;
            refract_uv += (dvec / dist) * (k * 0.020);
            shock_glow += k * k * 0.26;
        }
    }

    // 2. Rock-steady mood edit photo or procedural backdrop
    let vig_base = clamp((1.0 - ndc.y * ndc.y * 0.36) * (1.0 - ndc.x * ndc.x * 0.26), 0.22, 1.0);
    // Bass-pumped vignette: edges breathe darker on kicks
    let edge = clamp(length(ndc) * 0.75, 0.0, 1.0);
    let vig = vig_base * (1.0 - u.fx_b.y * u.bass * edge * edge * 0.55);
    let has_backdrop = (u.flags & 1u) != 0u;
    let mono_studio = (u.flags & 2u) != 0u;
    var bg_col: vec3<f32>;

    if (has_backdrop && u.backdrop_w > 1u && u.backdrop_h > 1u) {
        var nx = ndc.x;
        // Kaleidoscope mirror edit: left half reflects the right half
        if (u.fx_b.x > 0.5) {
            nx = abs(nx);
        }
        var base_uv = vec2<f32>(
            0.5 + (nx * 0.5) / u.kb_zoom + u.kb_pan_x,
            0.5 + (ndc.y * 0.5) / u.kb_zoom + u.kb_pan_y
        ) + refract_uv;
        // VHS: per-row horizontal wobble + tracking tear
        if (u.fx_a.w > 0.01) {
            let row_j = sin(f32(cell_y) * 0.9 + u.time * 23.0) * 0.004;
            let tear_y = fract(u.time * 0.11);
            let tear = select(0.0, 0.03, abs(uv.y - tear_y) < 0.025);
            base_uv.x += (row_j + tear) * u.fx_a.w;
        }
        // Split-screen grid edit (drops / peak choruses): the backdrop repeats in N x N tiles,
        // every other tile mirrored, each pulsing on the bass
        if (u.fx_c.z >= 2.0) {
            let g = u.fx_c.z;
            let tile = floor(uv * g);
            var tuv = fract(uv * g);
            if ((u32(tile.x + tile.y) & 1u) == 1u) {
                tuv.x = 1.0 - tuv.x;
            }
            let z = 1.0 + u.bass * 0.08;
            base_uv = vec2<f32>(0.5) + (tuv - vec2<f32>(0.5)) / (u.kb_zoom * z) + refract_uv;
        }
        var img_rgb = sample_backdrop_raw(base_uv);
        // RGB channel split on hits / cuts
        let chroma = u.fx_b.z * max(u.glitch, u.cut_flash);
        if (chroma > 0.03) {
            let o = vec2<f32>(0.012 * chroma, 0.0);
            img_rgb = vec3<f32>(sample_backdrop_raw(base_uv + o).r, img_rgb.g, sample_backdrop_raw(base_uv - o).b);
        }
        bg_col = img_rgb * u.mood_grade.xyz * (u.bright_scale * vig);
        if ((cell_y & 1u) == 0u && (u.flags & 16u) == 0u) {
            bg_col *= 0.94;
        }
    } else {
        bg_col = procedural_mood_bg(uv + refract_uv, ndc) * vig;
    }
    // Song look: duotone grade + contrast, optional negative flip on hype downbeats
    if (u.fx_c.x > 0.01) {
        let luma = clamp(dot(bg_col, vec3<f32>(0.299, 0.587, 0.114)) * 2.2, 0.0, 1.0);
        let duo = mix(u.col_duo_a.xyz, u.col_duo_b.xyz, luma) * 0.55;
        bg_col = mix(bg_col, duo, u.fx_c.x);
    }
    if (abs(u.fx_c.y - 1.0) > 0.01) {
        bg_col = clamp((bg_col - vec3<f32>(0.12)) * u.fx_c.y + vec3<f32>(0.12), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    if (u.fx_c.w > 0.5) {
        bg_col = vec3<f32>(0.62) - min(bg_col, vec3<f32>(0.62));
    }
    // Beat cut-out: the world drains to grey and dims while the beat is gone
    if (u.fx_d.x > 0.01) {
        let lg = dot(bg_col, vec3<f32>(0.299, 0.587, 0.114));
        bg_col = mix(bg_col, vec3<f32>(lg) * 0.45, u.fx_d.x);
    }
    // Build-up: edges glow brighter as it climbs
    if (u.fx_d.y > 0.01) {
        bg_col += u.col_accent.xyz * (u.fx_d.y * u.fx_d.y) * 0.22 * clamp(length(ndc) - 0.3, 0.0, 1.0);
    }
    if (shock_glow > 0.01) {
        bg_col += u.col_accent.xyz * shock_glow;
    }
    // TikTok cut flash (backdrop only; letters get a dark plate below so they stay readable)
    // Volumetric light rays fanning out from behind the lyric
    if (u.fx_a.z > 0.01) {
        let dv = cell_px - u.fx_a.xy;
        let ang = atan2(dv.y, dv.x * 0.5);
        let beams = pow(max(0.0, sin(ang * 9.0 + u.time * 0.45) * sin(ang * 4.0 - u.time * 0.3)), 3.0);
        let fall = 1.0 / (1.0 + length(dv) * 0.012);
        bg_col += mix(u.col_accent.xyz, u.col_gold.xyz, 0.35) * beams * fall * u.fx_a.z * (0.35 + u.bass * 0.55);
    }
    // VHS scanlines + rolling bright band
    if (u.fx_a.w > 0.01) {
        let band = smoothstep(0.0, 0.06, abs(fract(uv.y * 0.6 - u.time * 0.18) - 0.5) - 0.44);
        bg_col *= 1.0 - u.fx_a.w * (select(0.0, 0.18, (cell_y & 1u) == 1u));
        bg_col += vec3<f32>(0.05, 0.04, 0.07) * u.fx_a.w * (1.0 - band);
    }
    // Film grain shimmer
    if (u.fx_b.w > 0.01) {
        let g = hash21(vec2<f32>(f32(cell_x), f32(cell_y)) + vec2<f32>(floor(u.time * 24.0) * 1.7, 0.0)) - 0.5;
        // (true-colour cells are big once scaled up, so per-cell grain reads as a mesh)
        bg_col += vec3<f32>(g * select(0.06, 0.012, (u.flags & 16u) != 0u) * u.fx_b.w);
    }
    let flash = clamp(u.cut_flash, 0.0, 1.0);
    if (flash > 0.01) {
        bg_col = mix(bg_col, mix(u.col_bright.xyz, vec3<f32>(1.0), 0.5), flash * 0.6);
    }

    // Readability: dim the backdrop under/around any visible lyric box so text pops.
    var near_text = false;
    for (var wi0 = 0u; wi0 < u.word_count; wi0++) {
        let wb = words[wi0].bounds;
        if (((words[wi0].wflags >> 8u) & 0xFFu) >= 5u
            && cell_px.x >= wb.x && cell_px.x <= wb.y && cell_px.y >= wb.z && cell_px.y <= wb.w) {
            near_text = true;
            break;
        }
    }

    // 3. Evaluate all 8 Braille subpixels (2x4) in true 3D perspective space!
    var braille_mask: u32 = 0u;
    // Subpixels that are the FRONT face of a lyric letter. In any cell that has letter
    // strokes, ONLY those dots are drawn, so extrusion / glitch ghosts / stars / sparks
    // can't fill in the gaps of letters and smear them.
    var front_mask: u32 = 0u;
    var front_prio: u32 = 0u;
    var front_fg: vec3<f32> = u.col_bright.xyz;
    var front_bold: bool = false;
    var best_prio: u32 = 0u;
    var best_fg: vec3<f32> = u.col_faint.xyz;
    var is_bold: bool = false;
    var text_shadow: f32 = 0.0;

    let star_col = mix(u.col_bg.xyz, u.col_faint.xyz, 0.70 + u.bass * 0.25);
    let streak_col = mix(u.col_faint.xyz, u.col_accent.xyz, clamp((u.motion - 0.35) * 0.7, 0.15, 0.85));
    let glitch_cyan = vec3<f32>(0.27, 0.92, 1.0);
    let glitch_red = vec3<f32>(1.0, 0.29, 0.45);
    let outer_r = max(pw, ph) * 0.54;
    let streak_len = min(10.0 + u.motion * 18.0, 34.0);
    let streak_n = select(14.0, 22.0, (u.flags & 8u) != 0u);

    for (var sub_y = 0u; sub_y < 4u; sub_y++) {
        let py = f32(cell_y * 4u + sub_y) + 0.5;
        let sy_ray = (py - cy) * inv_half_min;
        for (var sub_x = 0u; sub_x < 2u; sub_x++) {
            let px = f32(cell_x * 2u + sub_x) + 0.5;
            let sx_ray = (px - cx) * inv_half_min;
            let bit = braille_bit_for(sub_x, sub_y);

            // True 3D camera ray for this Braille subpixel!
            let ray_dir = normalize(
                u.cam_fwd.xyz * u.fov_scale + u.cam_right.xyz * sx_ray + u.cam_up.xyz * sy_ray
            );

            var hit = false;
            var p_prio: u32 = 0u;
            var p_z: f32 = 1e6;
            var p_col: vec3<f32> = star_col;
            var p_bold = false;
            var p_front = false;

            // (a) True 3D spherical starfield / parallax dust (rushes across screen during 180°/360° camera turns!)
            let yaw_s = atan2(ray_dir.x, ray_dir.z);
            let pitch_s = asin(clamp(ray_dir.y, -1.0, 1.0));
            let sg = vec2<f32>(yaw_s * 14.0, pitch_s * 14.0);
            let s_cell = floor(sg);
            let s_frac = fract(sg);
            let s_rnd = hash21(s_cell);
            if (s_rnd > 0.84) {
                let s_off = vec2<f32>(hash21(s_cell + vec2<f32>(7.1, 2.3)), hash21(s_cell + vec2<f32>(1.9, 9.7)));
                let sd = length(s_frac - (0.2 + s_off * 0.6));
                if (sd < 0.095) {
                    hit = true;
                    p_prio = 1u;
                    p_z = 900.0;
                    p_col = star_col;
                }
            }

            // (b) Velocity-driven radial speed lines during 180°/360° whips & zoom punches
            if (u.motion > 0.42) {
                let sv = vec2<f32>(px - cx, (py - cy) * (pw / max(ph, 1.0)));
                let rad = length(sv);
                if (rad > outer_r - streak_len * 1.15 && rad < outer_r + 2.0) {
                    let ang = atan2(sv.y, sv.x) - u.time * 0.25;
                    let sector = ang / TAU * streak_n;
                    let sf = abs(fract(sector + 0.5) - 0.5);
                    let ang_px = sf * TAU / streak_n * rad;
                    if (ang_px < 0.95) {
                        let sid = floor(sector + 0.5);
                        let r0 = outer_r - streak_len * (0.6 + 0.4 * (sin(sid * 2.1 + u.time * 3.0) * 0.5 + 0.5));
                        if (rad >= r0) {
                            hit = true;
                            if (2u >= p_prio) {
                                p_prio = 2u;
                                p_col = streak_col;
                            }
                        }
                    }
                }
            }

            // (c) 3D Wireframe ASCII/Braille Props (Chanel Bag, Diamond, Whip, Saturn, Crown, etc.)
            let p2 = vec2<f32>(px, py);
            for (var ei = 0u; ei < u.edge_count; ei++) {
                let ed = edges[ei];
                if (px < ed.min_x || px > ed.max_x || py < ed.min_y || py > ed.max_y) {
                    continue;
                }
                let d_seg = dist_to_segment(p2, vec2<f32>(ed.ax, ed.ay), vec2<f32>(ed.bx, ed.by));
                if (d_seg <= ed.thick) {
                    let ep = select(3u, 4u, (ed.flags & 1u) != 0u);
                    if (ed.depth < p_z || ep > p_prio) {
                        hit = true;
                        p_z = min(p_z, ed.depth);
                        p_prio = max(p_prio, ep);
                        p_col = unpack_rgb(ed.color_rgb);
                        p_bold = (ed.flags & 1u) != 0u;
                    }
                }
            }

            // (d) Expanding 808 shockwave rings
            for (var s = 0u; s < u.shock_count; s++) {
                let sw = shockwaves[s];
                let d = length(vec2<f32>(px - sw.scx, py - sw.scy));
                if (abs(d - sw.r_scr) < 1.15) {
                    let fade = 1.0 - sw.progress;
                    hit = true;
                    if (3u >= p_prio) {
                        p_prio = 3u;
                        p_col = mix(u.col_bg.xyz, mix(u.col_accent.xyz, u.col_bright.xyz, fade * 0.6), fade * 0.90);
                    }
                }
            }

            // (e) Spark / explosion shard particles (glyph == 0 -> crisp Braille spark dot)
            for (var p = 0u; p < u.part_count; p++) {
                let pt = particles[p];
                if (pt.glyph != 0u) {
                    continue;
                }
                let dxp = abs(px - pt.sx);
                let dyp = abs(py - pt.sy);
                let rad_p = select(0.85, 1.35, pt.life > 0.45);
                if (dxp < rad_p && dyp < 0.95) {
                    hit = true;
                    if (5u >= p_prio) {
                        p_prio = 5u;
                        p_col = unpack_rgb(pt.color_rgb);
                    }
                }
            }

            // (f) True 3D Ray-Plane Kinetic ASCII/Braille Lyrics + 3D Extrusion + 6 TextFX + Explosions!
            for (var wi = 0u; wi < u.word_count; wi++) {
                let w = words[wi];
                if (px < w.bounds.x || px > w.bounds.y || py < w.bounds.z || py > w.bounds.w) {
                    continue;
                }
                let nrm = w.norm_wave.xyz;
                let denom = dot(ray_dir, nrm);
                if (abs(denom) < 0.04) {
                    continue;
                }
                let w_pos = w.pos_pxw.xyz;
                let px_w = w.pos_pxw.w;
                let t_hit = dot(w_pos - u.cam_pos.xyz, nrm) / denom;
                if (t_hit <= 2.0 || t_hit > p_z + 18.0) {
                    continue;
                }

                let rel = (u.cam_pos.xyz + ray_dir * t_hit) - w_pos;
                var u_loc = dot(rel, w.right_sung.xyz) + px_w * 0.5;
                var v_loc = dot(rel, w.down_exp.xyz) + 3.5;
                let explode_t = w.down_exp.w;
                let wave_amp = w.norm_wave.w;

                // GPU Word Explosion / Shatter when a finished line blasts apart!
                if (explode_t > 0.001) {
                    let et = clamp(explode_t, 0.0, 1.0);
                    let half_w = px_w * 0.5;
                    let rad_u = u_loc - half_w;
                    let rad_v = (v_loc - 3.5) - et * et * 7.5;
                    let exp_scale = 1.0 + et * 2.15;
                    let base_u = half_w + rad_u / exp_scale;
                    let base_v = 3.5 + rad_v / exp_scale;
                    let chunk = floor(vec2<f32>(base_u, base_v) / 2.2);
                    let sf = f32(w.seed & 1023u);
                    let h1 = hash21(chunk + vec2<f32>(sf * 0.13, 3.7));
                    let h2 = hash21(chunk + vec2<f32>(19.1, sf * 0.29));
                    let h3 = hash21(chunk + vec2<f32>(sf * 0.41, 41.3));
                    if (h3 < et * 0.86) {
                        continue;
                    }
                    let src_u = base_u - (h1 - 0.5) * et * 8.5;
                    let src_v = base_v - (h2 - 0.5) * et * 7.0;
                    if (sample_word_glyph(w, src_u, src_v)) {
                        hit = true;
                        let shard_c = mix(
                            mix(u.col_bright.xyz, u.col_gold.xyz, min(et * 2.0, 1.0)),
                            u.col_accent.xyz,
                            clamp((et - 0.35) * 1.5, 0.0, 1.0)
                        ) * (1.0 - et * 0.55);
                        if (t_hit < p_z || 6u >= p_prio) {
                            p_z = min(p_z, t_hit);
                            p_prio = 6u;
                            p_col = shard_c;
                            p_bold = et < 0.45;
                        }
                    }
                    continue;
                }

                // TextFX-specific coordinate warps
                // 2 = GlitchSlice (horizontal scanline slices tear left/right)
                if (w.text_fx == 2u) {
                    let slice_row = floor(v_loc);
                    let sr = hash21(vec2<f32>(slice_row + f32(w.seed & 63u), floor(u.time * 12.0)));
                    if (sr > 0.80 && u.bass > 0.35) {
                        u_loc += (sr - 0.90) * 4.0 * u.bass;
                    }
                }
                // 5 = LiquidWave (silky underwater ripple)
                if (w.text_fx == 5u) {
                    u_loc += sin(v_loc * 0.9 + u.time * 4.0) * 0.32;
                    v_loc += cos(u_loc * 0.35 - u.time * 3.4) * 0.26;
                }
                // 4 = FireFlicker (heat shimmer near letter tops)
                if (w.text_fx == 4u && v_loc < 3.5) {
                    u_loc += sin(v_loc * 2.2 + u.time * 14.0 + f32(w.seed & 31u)) * 0.25 * (1.0 - v_loc / 3.5);
                }
                // 6 = StrobeSplit (top & bottom halves shear apart on bass kicks!)
                if (w.text_fx == 6u) {
                    let shear = (u.bass * u.bass) * 0.85;
                    u_loc += select(-shear, shear, v_loc < 3.5);
                }
                // Per-character elastic fly-in wave cascade
                if (wave_amp > 0.01 && u_loc >= 0.0 && u_loc < px_w) {
                    let ci_f = floor(u_loc / 6.0);
                    v_loc += sin(ci_f * 1.15 - u.time * 16.0) * wave_amp;
                }

                let is_singing = (w.wflags & 2u) != 0u;
                let do_glitch = (w.wflags & 4u) != 0u;
                let w_bold = (w.wflags & 8u) != 0u;
                let w_prio = (w.wflags >> 8u) & 0xFFu;
                let sung_u_cut = w.right_sung.w;

                // True 3D Extruded Back-Face Depth Layer!
                // Cast the same 3D ray onto a plane recessed 2.8 world units behind the front face
                // so as the camera orbits 360°/180°, you see real 3D block letter thickness!
                let back_pos = w_pos - nrm * 2.8;
                let t_back = dot(back_pos - u.cam_pos.xyz, nrm) / denom;
                if (t_back > 2.0 && (w.wflags & 16u) == 0u) {
                    let rel_b = (u.cam_pos.xyz + ray_dir * t_back) - back_pos;
                    let ub = dot(rel_b, w.right_sung.xyz) + px_w * 0.5;
                    let vb = dot(rel_b, w.down_exp.xyz) + 3.5;
                    if (sample_word_glyph(w, ub, vb)) {
                        text_shadow = 1.0;
                        // Draw 3D extruded depth block behind front strokes!
                        let ext_prio = max(w_prio, 4u) - 2u;
                        if (t_back < p_z && ext_prio >= p_prio) {
                            hit = true;
                            p_z = t_back;
                            p_prio = ext_prio;
                            p_col = mix(u.col_bg.xyz, unpack_rgb(w.fg_lit), 0.30);
                            p_bold = false;
                            p_front = false;
                        }
                    }
                }

                // RGB chromatic aberration ghost split on punch words, kicks & GlitchSlice
                if (do_glitch && u.glitch_px > 0.2) {
                    let g_off = u.glitch_px * 0.40;
                    if (sample_word_glyph(w, u_loc + g_off, v_loc) && (u_loc + g_off) <= sung_u_cut) {
                        hit = true;
                        if (t_hit <= p_z + 1.0 && 5u >= p_prio) {
                            p_prio = 5u;
                            p_col = glitch_cyan;
                            p_front = false;
                        }
                    }
                    if (sample_word_glyph(w, u_loc - g_off, v_loc) && (u_loc - g_off) <= sung_u_cut) {
                        hit = true;
                        if (t_hit <= p_z + 1.0 && 5u >= p_prio) {
                            p_prio = 5u;
                            p_col = glitch_red;
                            p_front = false;
                        }
                    }
                }

                // Sample front 3D face (NeonOutline uses hollow perimeter; others use solid crisp 5x7)
                let front_hit = select(
                    sample_word_glyph(w, u_loc, v_loc),
                    sample_word_outline(w, u_loc, v_loc),
                    w.text_fx == 3u
                );
                if (front_hit) {
                    hit = true;
                    text_shadow = 1.0;
                    if (t_hit <= p_z + 0.5 || w_prio > p_prio) {
                        p_z = min(p_z, t_hit);
                        p_prio = max(p_prio, w_prio);
                        p_bold = w_bold;
                        var col_f = select(
                            unpack_rgb(w.fg_lit),
                            unpack_rgb(w.fg_unsung),
                            is_singing && u_loc > sung_u_cut
                        );
                        // Apply lyric-adaptive GPU TextFX shading on lit face!
                        if (!(is_singing && u_loc > sung_u_cut)) {
                            if (w.text_fx == 1u) {
                                // ChromeShine: sweeping diagonal metallic specular glint
                                let shine = pow(max(0.0, sin((u_loc - v_loc * 1.4) * 0.34 - u.time * 5.2)), 6.0);
                                col_f = mix(mix(col_f, u.col_gold.xyz, 0.35), vec3<f32>(1.0, 1.0, 1.0), shine * 0.85);
                            } else if (w.text_fx == 3u) {
                                // NeonOutline: electric cyan/accent cyber glow
                                col_f = mix(col_f, vec3<f32>(0.45, 0.95, 1.0), 0.55);
                            } else if (w.text_fx == 4u) {
                                // FireFlicker: molten bottom -> blazing orange-crimson top
                                let fv = clamp(v_loc / 7.0, 0.0, 1.0);
                                let fire_c = mix(vec3<f32>(1.0, 0.24, 0.08), vec3<f32>(1.0, 0.95, 0.55), fv);
                                col_f = mix(col_f, fire_c, 0.78);
                            } else if (w.text_fx == 5u) {
                                // LiquidWave: cool iridescent aqua/lavender sheen
                                let sh = sin(u_loc * 0.4 + u.time * 4.0) * 0.5 + 0.5;
                                col_f = mix(col_f, mix(vec3<f32>(0.35, 0.85, 1.0), vec3<f32>(0.72, 0.58, 1.0), sh), 0.52);
                            } else if (w.text_fx == 6u) {
                                // StrobeSplit: crisp high-contrast strobe flash on kicks
                                let flash = smoothstep(0.45, 0.90, u.bass);
                                col_f = mix(col_f, vec3<f32>(1.0, 1.0, 1.0), flash * 0.85);
                            } else if (w.text_fx == 7u) {
                                // MatrixRain: cascading neon emerald/cyan digital rain columns
                                let col_p = sin(v_loc * 1.35 - u.time * 11.5 + floor(u_loc) * 2.7) * 0.5 + 0.5;
                                let m_col = mix(vec3<f32>(0.12, 0.78, 0.42), vec3<f32>(0.72, 1.0, 0.88), pow(col_p, 3.0));
                                col_f = mix(col_f, m_col, 0.78);
                            } else if (w.text_fx == 8u) {
                                // GoldHalo: warm royal gold metallic sheen
                                let glow_g = sin(u_loc * 0.25 + u.time * 3.8) * 0.5 + 0.5;
                                col_f = mix(vec3<f32>(0.96, 0.74, 0.24), vec3<f32>(1.0, 0.97, 0.80), glow_g * 0.75);
                            } else if (w.text_fx == 9u) {
                                // VaporPrism: retro vaporwave pink -> cyan -> violet vertical gradient
                                let vp = clamp(v_loc / 7.0, 0.0, 1.0);
                                let c1 = vec3<f32>(1.0, 0.36, 0.78);
                                let c2 = vec3<f32>(0.25, 0.92, 1.0);
                                col_f = mix(c1, c2, vp);
                            } else if (w.text_fx == 10u) {
                                // IceCrystal: frosted glacier-white & electric ice-blue sparkle
                                let glint = pow(max(0.0, sin(u_loc * 1.1 + v_loc * 1.7 + u.time * 6.0)), 5.0);
                                col_f = mix(vec3<f32>(0.48, 0.88, 1.0), vec3<f32>(1.0, 1.0, 1.0), 0.35 + glint * 0.65);
                            } else if (w.text_fx == 11u) {
                                // RadarPulse: concentric energy wave sweeping outward from word center
                                let d_c = abs(u_loc - px_w * 0.5);
                                let ring = pow(sin(d_c * 0.55 - u.time * 9.5) * 0.5 + 0.5, 4.0);
                                col_f = mix(col_f, vec3<f32>(1.0, 0.96, 0.72), ring * 0.85);
                            } else if (w.text_fx == 12u) {
                                // ShadowEcho: crisp high-contrast ivory face with deep kinetic trail
                                col_f = mix(col_f, vec3<f32>(0.96, 0.96, 1.0), 0.55);
                            }
                        }
                        p_col = col_f;
                        p_front = true;
                    }
                } else if (w.text_fx == 12u && !(is_singing && u_loc > sung_u_cut)) {
                    // ShadowEcho double-depth trailing ghost offset behind each letter
                    if (sample_word_glyph(w, u_loc - 1.5, v_loc - 0.9) && t_hit <= p_z + 1.0 && 4u >= p_prio) {
                        hit = true;
                        p_prio = 4u;
                        p_col = mix(u.col_accent.xyz, u.col_gold.xyz, 0.45) * 0.65;
                    }
                } else if (w.text_fx == 8u && !(is_singing && u_loc > sung_u_cut)) {
                    // GoldHalo outer golden aura ring around letter perimeter
                    let halo = sample_word_glyph(w, u_loc - 0.85, v_loc)
                        || sample_word_glyph(w, u_loc + 0.85, v_loc)
                        || sample_word_glyph(w, u_loc, v_loc - 0.85)
                        || sample_word_glyph(w, u_loc, v_loc + 0.85);
                    if (halo && t_hit <= p_z + 0.8 && 4u >= p_prio) {
                        hit = true;
                        p_prio = 4u;
                        p_col = vec3<f32>(0.92, 0.68, 0.18) * (0.55 + u.bass * 0.40);
                    }
                }
            }

            if (hit && p_front && p_prio >= 5u) {
                front_mask |= bit;
                if (p_prio >= front_prio) {
                    front_prio = p_prio;
                    front_fg = p_col;
                    front_bold = p_bold;
                }
            }
            if (hit) {
                braille_mask |= bit;
                if (p_prio >= best_prio) {
                    best_prio = p_prio;
                    best_fg = p_col;
                    is_bold = p_bold;
                }
            }
        }
    }

    if (front_mask != 0u) {
        braille_mask = front_mask;
        best_fg = front_fg;
        is_bold = front_bold;
        best_prio = max(best_prio, front_prio);
    }
    if (text_shadow > 0.5) {
        bg_col *= 0.32;
    } else if (near_text) {
        bg_col *= 0.55;
    }
    if (mono_studio) {
        let luma = dot(bg_col, vec3<f32>(0.299, 0.587, 0.114));
        bg_col = vec3<f32>(luma);
    }

    let out_idx = cell_y * u.cols + cell_x;
    var codepoint: u32 = 32u;
    var fg_packed: u32 = pack_rgb(best_fg);
    var bold_out: bool = is_bold;
    if (braille_mask != 0u) {
        codepoint = 0x2800u + braille_mask;
    }
    // 3D world-space ASCII environmental particles ('$', '*', '/', '♥', '^', '♪', etc.)
    // Draw whenever no foreground 3D lyric or wireframe prop occupies this cell (prio <= 2)!
    if (best_prio <= 2u) {
        var best_part_z: f32 = 1e6;
        for (var p = 0u; p < u.part_count; p++) {
            let pt = particles[p];
            if (pt.glyph == 0u) {
                continue;
            }
            let pcx = u32(max(floor(pt.sx * 0.5), 0.0));
            let pcy = u32(max(floor(pt.sy * 0.25), 0.0));
            if (pcx == cell_x && pcy == cell_y && pt.depth < best_part_z) {
                best_part_z = pt.depth;
                codepoint = pt.glyph;
                fg_packed = pt.color_rgb;
                bold_out = pt.life > 0.55;
            }
        }
    }

    // True-colour mode (native app renderer): no dithering, no glyphs. Ambient dots that
    // only live in the shader (stars, rays) are folded into the colour by coverage.
    if ((u.flags & 16u) != 0u) {
        var tc = bg_col;
        if (braille_mask != 0u && best_prio <= 2u) {
            tc = mix(tc, best_fg, f32(countOneBits(braille_mask)) / 8.0 * 0.7);
        }
        out_cells[out_idx] = GpuCell(32u, 0u, pack_rgb(tc), 0u);
        return;
    }
    out_cells[out_idx] = GpuCell(
        codepoint,
        fg_packed,
        pack_bg_ansi256(bg_col, cell_x, cell_y),
        select(0u, 1u, bold_out)
    );
}
