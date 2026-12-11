//! 3D Procedural Kinetic Typography, 3D Wireframe Props & World-Space VFX Stage ("Cinema Mode").
//!
//! Renders on the GPU via `src/cinema.wgsl` (`wgpu 30`):
//! - Full 3D virtual camera with damped springs: 180° turn-arounds, 360° orbits, 90° rolls & zoom dives
//! - True 3D ray-plane ASCII/Braille lyrics with 3D block extrusion, word fly-ins & GPU letter explosions
//! - 6 lyric-adaptive GPU TextFX shaders (Extrude3D, ChromeShine, GlitchSlice, NeonOutline, FireFlicker, LiquidWave)
//! - 16 procedural 3D spinning wireframe ASCII/Braille props (Chanel bag, Diamond, Whip, Saturn, Crown, etc.)
//! - 10 persistent 3D world-space environmental particle systems (falling '$' bills, diamond snow, rising
//!   embers, midnight rain, floating hearts, etc.) anchored in 3D space as the camera moves!

use crate::{
    cinema_gpu::{
        color_to_u32, color_to_vec4, pack_glyph_5x7, CinemaGpu, GpuEdge, GpuParticle, GpuShockwave,
        GpuUniforms, GpuWord, MAX_GPU_EDGES, MAX_GPU_GLYPHS, MAX_GPU_PARTS, MAX_GPU_SHOCKS,
        MAX_GPU_WORDS,
    },
    effects::Effects,
    hyper::{CamMove, HyperPlan},
    lyrics::LrcLine,
    mood::{build_storyboard, BackdropImage, Mood, SongStoryboard},
    props3d::{analyze_song_props, build_prop_edges, Edge3D, PropKind},
    theme::{mix, Theme},
};
use ratatui::{
    layout::Rect,
    style::Color,
    Frame,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    f32::consts::{FRAC_PI_2, PI},
};

/// How far ahead of the next line's first word the camera starts moving to it, so the
/// big whip/turn mostly lands before the text appears (keeps the jumps, keeps it readable).
const CAM_LEAD: f64 = 0.30;
/// Fraction of each word's in-line offset the camera pans to (non-CenterStack layouts).
const CAM_FOLLOW: f32 = 0.85;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CinemaStyle {
    /// 3D TikTok edit: dramatic 180° turn-arounds, 90° whips, fly-in words & explosions.
    #[default]
    Whip90,
    /// Smooth 360° 3D orbital camera floating around extruded lyrics & spinning 3D props.
    Drift,
    /// High-energy 360° orbits + rapid 180° snaps, heavy glitch, shockwaves & explosions.
    Hyper,
}

impl CinemaStyle {
    pub const ALL: [CinemaStyle; 3] = [CinemaStyle::Whip90, CinemaStyle::Drift, CinemaStyle::Hyper];

    pub fn next(self) -> Self {
        match self {
            CinemaStyle::Whip90 => CinemaStyle::Drift,
            CinemaStyle::Drift => CinemaStyle::Hyper,
            CinemaStyle::Hyper => CinemaStyle::Whip90,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CinemaStyle::Whip90 => "3D 180°",
            CinemaStyle::Drift => "3D Orbit",
            CinemaStyle::Hyper => "3D 360°",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WordEntrance {
    SlideSlam,
    DropBounce,
    ZoomSlam,
    SpinWhip,
    WaveCascade,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextFx {
    Extrude3D = 0,
    ChromeShine = 1,
    GlitchSlice = 2,
    NeonOutline = 3,
    FireFlicker = 4,
    LiquidWave = 5,
    StrobeSplit = 6,
    MatrixRain = 7,
    GoldHalo = 8,
    VaporPrism = 9,
    IceCrystal = 10,
    RadarPulse = 11,
    ShadowEcho = 12,
}

impl TextFx {
    fn from_id(id: u8) -> Option<Self> {
        use TextFx::*;
        [Extrude3D, ChromeShine, GlitchSlice, NeonOutline, FireFlicker, LiquidWave, StrobeSplit,
         MatrixRain, GoldHalo, VaporPrism, IceCrystal, RadarPulse, ShadowEcho]
            .get(id as usize)
            .copied()
    }

    pub fn label(self) -> &'static str {
        match self {
            TextFx::Extrude3D => "3D Block",
            TextFx::ChromeShine => "Chrome",
            TextFx::GlitchSlice => "Glitch",
            TextFx::NeonOutline => "Neon",
            TextFx::FireFlicker => "Flame",
            TextFx::LiquidWave => "Liquid",
            TextFx::StrobeSplit => "Strobe",
            TextFx::MatrixRain => "Matrix",
            TextFx::GoldHalo => "Gold Halo",
            TextFx::VaporPrism => "Vapor",
            TextFx::IceCrystal => "Ice Crystal",
            TextFx::RadarPulse => "Radar",
            TextFx::ShadowEcho => "Echo 3D",
        }
    }
}

/// 6 diverse procedural lyric layouts so text flows left->right, top->down, diagonally,
/// zig-zag, along an arc, or centered — with the camera smoothly following the text!
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineLayout {
    HorizontalTrack,
    VerticalCascade,
    DiagonalStairs,
    ZigZagBounce,
    ArcSweep,
    CenterStack,
}

/// Mix of 2D spatial moves & 3D spatial camera transitions chosen procedurally per song!
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MoveKind {
    Pan2DSlide,
    Roll90_2D,
    DiveZoom3D,
    Turn180_3D,
    Orbit360_3D,
    DiagonalWhip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmbientFx {
    MoneyRain,
    DiamondSnow,
    EmberRise,
    MidnightRain,
    HeartFloat,
    StarDrift,
    OceanBubbles,
    SpeedSparks,
    MusicFloats,
    SkullAsh,
}

impl AmbientFx {
    pub fn label(self) -> &'static str {
        match self {
            AmbientFx::MoneyRain => "$ Money Rain",
            AmbientFx::DiamondSnow => "* Ice Snow",
            AmbientFx::EmberRise => "^ Fire Embers",
            AmbientFx::MidnightRain => "/ Rain",
            AmbientFx::HeartFloat => "♥ Hearts",
            AmbientFx::StarDrift => "+ Starfield",
            AmbientFx::OceanBubbles => "o Wave Mist",
            AmbientFx::SpeedSparks => "= Speed Trails",
            AmbientFx::MusicFloats => "♪ Sound Notes",
            AmbientFx::SkullAsh => "x Dark Ash",
        }
    }
}

#[derive(Debug, Clone)]
struct WorldWord {
    line_idx: usize,
    word_idx: usize,
    chars: Vec<char>,
    start: f64,
    end: f64,
    is_adlib: bool,
    /// Offset along the line's 3D right & down axes (in world units)
    local_x: f32,
    local_y: f32,
    /// Extra tilt in radians on the line plane (e.g. angled adlibs)
    local_rot: f32,
    scale: f32,
    px_w: f32,
    punch: bool,
    /// Every time this word is sung: runs of the same word ("go go go") collapse into one
    /// on-screen word that re-fills on each repeat instead of laying out new copies.
    reps: Vec<(f64, f64)>,
    /// Hyper plan: 1 = accent, 2 = punch
    emph: u8,
    held: bool,
    rhyme: bool,
    /// Show the "×N" counter on repeats (single-word runs, last word of a repeated phrase/line)
    badge: bool,
    /// For repeat k: when this word goes back to blank (the moment its phrase starts again),
    /// so the whole repeated phrase empties and refills word by word
    blank_from: Vec<f64>,
}

#[derive(Debug, Clone)]
struct WorldLine {
    /// 3D world center of this lyric plane
    center: [f32; 3],
    /// Exact 3D camera anchor facing `center` at `STAGE_DIST` (works for BOTH 2D slides & 3D turns!)
    cam_anchor: [f32; 3],
    /// Facing yaw (radians around world Y)
    yaw: f32,
    /// Subtle vertical pitch (radians)
    pitch: f32,
    /// Bank/roll on the plane (includes 2D ±90° TikTok flips!)
    roll: f32,
    /// Relative zoom multiplier (multiplied by exact window auto-fit FOV in `render`)
    zoom: f32,
    /// Stable per-line camera framing extents (constant for the whole line so the
    /// zoom never pumps word-to-word — only changes when the camera moves to a new line).
    fit_w: f32,
    fit_h: f32,
    /// TikTok-edit framing: where on screen this line sits (fractions of half-screen,
    /// e.g. -0.3 = left third). (0,0) = centered.
    frame_x: f32,
    frame_y: f32,
    /// Camera-only dutch tilt (radians) so the text sits at an angle on screen.
    dutch: f32,
    /// Giant background echo of this line's punch word (global word index).
    echo_word: Option<usize>,
    echo_outline: bool,
    /// Cinematic letterbox bars slide in for this line.
    bars: bool,
    /// Extra edit looks for this line: light rays behind the text, mirrored backdrop, VHS.
    rays: bool,
    mirror: bool,
    vhs: bool,
    /// 0..1 how hard this line hits (Hyper-Analyze; 0.6 without a plan)
    intensity: f32,
    plan_flash: bool,
    /// Hyper plan: camera lead (s), spring snap multiplier, beat-shake multiplier
    cam_lead: f64,
    snap: f32,
    shake_k: f32,
    layout: LineLayout,
    move_kind: MoveKind,
    entrance: WordEntrance,
    text_fx: TextFx,
    /// Only set when this line actually mentions the object.
    prop: Option<PropKind>,
    /// Exact timestamp of the word that mentions this prop (pops in off to the side on beat!)
    prop_trigger_t: Option<f64>,
    /// -1.0 = left flank, +1.0 = right flank
    prop_side: f32,
    ambient: Option<AmbientFx>,
    word_range: std::ops::Range<usize>,
    /// Line whose on-screen words this line reuses (itself unless it repeats the line before)
    canon: usize,
    /// lrc word index -> global WorldWord index that displays it
    word_map: Vec<Option<usize>>,
    /// Hyper-generated / user .obj model for this line (when the built-in library has none)
    custom_model: Option<String>,
    section: Option<crate::hyper::Section>,
    /// Split-screen backdrop grid (0 = off, 2 = 2x2, 3 = 3x3)
    grid: f32,
}

#[derive(Debug, Clone, Copy)]
struct Shockwave3D {
    pos: [f32; 3],
    age: f32,
    max_age: f32,
    max_r: f32,
}

#[derive(Debug, Clone, Copy)]
struct Particle3D {
    pos: [f32; 3],
    vel: [f32; 3],
    age: f32,
    max_age: f32,
    color: Color,
    /// `None` = Braille spark dot; `Some(ch)` = crisp 3D world-space ASCII symbol ('$', '*', '♥', ...)
    glyph: Option<char>,
    /// Gentle sway phase for fluttering bills / snow / bubbles
    sway: f32,
}

pub struct CinemaState {
    pub style: CinemaStyle,
    pub auto_vibe_name: String,
    pub show_hud: bool,
    /// Multiplies beat shake (1.0 normal, small under Reduced Motion).
    pub shake_scale: f32,
    built_key: String,
    built_style: CinemaStyle,
    built_len: usize,
    built_chars: usize,
    built_hyper: u64,
    /// Hyper-Analyze plan for the current song (camera, effects & beat grid per line)
    pub hyper: Option<HyperPlan>,
    last_beat: usize,
    /// Line being sung right now (by lyric time; may be a repeat of an earlier line)
    cur_li: usize,
    custom_meshes: HashMap<String, Vec<Edge3D>>,
    prop_cache_name: String,
    /// Per-line camera feel (Hyper plan: hype lines snap, calm lines float)
    live_style: CinemaStyle,
    strobe_t: f32,
    invert_t: f32,
    pub active_model_name: Option<String>,
    /// Hyper moments: build-up progress (0..1), beat cut-out amount (0..1), switch flash
    riser_p: f32,
    /// Model placement: (line, target center x/y px offset from screen center, half-size px)
    prop_fit: Option<(usize, [f32; 3])>,
    /// Smoothed placement actually drawn
    prop_fit_smooth: [f32; 3],
    view_half_min: f32,
    cutout_amt: f32,
    switch_t: f32,
    last_pos: f64,
    words: Vec<WorldWord>,
    lines: Vec<WorldLine>,

    // Mood storyboard & edit backdrops
    pub storyboard: Option<SongStoryboard>,
    pub cover_backdrop: Option<BackdropImage>,
    pub mood_backdrops: HashMap<(Mood, usize), BackdropImage>,
    pub active_mood: Mood,
    active_variant: usize,
    scene_cut_flash: f32,

    // Active 3D prop + lyric TextFX + ambient telemetry for HUD
    pub active_prop: Option<PropKind>,
    pub active_fx: TextFx,
    pub active_ambient: Option<AmbientFx>,
    prop_edges_cache: (Option<PropKind>, Vec<Edge3D>),
    prop_spin: f32,

    // True 3D damped-spring virtual camera (supports 180° turn-arounds & 360° orbits!)
    cam_pos: [f32; 3],
    vel_pos: [f32; 3],
    cam_yaw: f32,
    vel_yaw: f32,
    cam_pitch: f32,
    vel_pitch: f32,
    cam_roll: f32,
    vel_roll: f32,
    cam_zoom: f32,
    vel_zoom: f32,
    orbit_phase: f32,
    /// Line the camera is framing (leads slightly into the next line so whips land
    /// BEFORE its first word appears, instead of mid-move).
    cam_li: usize,
    /// Low-passed word-follow pan (line-local) + zoom so intra-line moves glide.
    pan_x: f32,
    pan_y: f32,
    smooth_zoom: f32,
    /// Smoothed window auto-fit FOV (was recomputed raw every frame -> zoom snaps).
    fit_fov: f32,
    last_render: Option<std::time::Instant>,
    // Last rendered view geometry (lets `tick` convert screen framing -> world offsets)
    view_sx_lim: f32,
    view_sy_lim: f32,
    view_fov: f32,
    frame_off_world: [f32; 3],
    // TikTok-edit VFX: white flash on cuts, backdrop zoom punch, letterbox bars, impact frames
    beat_flash: f32,
    bg_punch: f32,
    letterbox: f32,
    fx_rays: f32,
    fx_vhs: f32,
    fx_mirror: bool,
    /// B&W high-contrast / inverted manga impact frame timer (seconds)
    impact_t: f32,
    /// Exponential AE Graph-Editor velocity zoom slam (0..0.5)
    zoom_punch: f32,
    /// Radial zoom motion blur amount (0..1) for S_BlurMoCurves transitions & kicks
    zoom_blur: f32,
    /// Anamorphic horizontal lens flare burst (0..1)
    flare_t: f32,
    /// Smooth handheld camera drift clock
    handheld_t: f32,

    // VFX state
    shake_x: f32,
    shake_y: f32,
    shake_rot: f32,
    shake_phase: f32,
    glitch_amt: f32,
    last_bass: f32,
    kick_cooldown: f32,
    last_triggered_word: Option<usize>,
    last_triggered_rep: Option<(usize, usize)>,
    last_triggered_prop_li: Option<usize>,
    last_active_li: Option<usize>,
    exploding_line: Option<(usize, f32)>,
    shockwaves: Vec<Shockwave3D>,
    particles: Vec<Particle3D>,
    rng: u64,
    initialized: bool,

    // Native 3D WGSL GPU renderer + zero-allocation upload buffers
    gpu: Option<CinemaGpu>,
    gpu_tried: bool,
    /// Why the GPU couldn't be used (shown in the HUD); retried periodically.
    pub gpu_error: Option<String>,
    gpu_retry_at: Option<std::time::Instant>,
    gpu_words: Vec<GpuWord>,
    gpu_glyphs: Vec<u32>,
    /// The real characters behind `gpu_glyphs` (one per glyph), for native renderers
    gpu_chars: Vec<char>,
    gpu_shocks: Vec<GpuShockwave>,
    gpu_parts: Vec<GpuParticle>,
    gpu_edges: Vec<GpuEdge>,
}

impl Default for CinemaState {
    fn default() -> Self {
        Self {
            style: CinemaStyle::Whip90,
            auto_vibe_name: "Auto Director".into(),
            show_hud: true,
            shake_scale: 1.0,
            built_key: String::new(),
            built_style: CinemaStyle::Whip90,
            built_len: 0,
            built_chars: 0,
            built_hyper: 0,
            hyper: None,
            last_beat: 0,
            cur_li: 0,
            custom_meshes: HashMap::new(),
            prop_cache_name: String::new(),
            live_style: CinemaStyle::Whip90,
            strobe_t: 0.0,
            invert_t: 0.0,
            active_model_name: None,
            riser_p: 0.0,
            prop_fit: None,
            prop_fit_smooth: [0.0, 0.0, 0.0],
            view_half_min: 100.0,
            cutout_amt: 0.0,
            switch_t: 0.0,
            last_pos: 0.0,
            words: Vec::new(),
            lines: Vec::new(),
            storyboard: None,
            cover_backdrop: None,
            mood_backdrops: HashMap::new(),
            active_mood: Mood::NeonCity,
            active_variant: 0,
            scene_cut_flash: 0.0,
            active_prop: None,
            active_fx: TextFx::Extrude3D,
            active_ambient: None,
            prop_edges_cache: (None, Vec::new()),
            prop_spin: 0.0,
            cam_pos: [0.0, 0.0, 0.0],
            vel_pos: [0.0, 0.0, 0.0],
            cam_yaw: 0.0,
            vel_yaw: 0.0,
            cam_pitch: 0.0,
            vel_pitch: 0.0,
            cam_roll: 0.0,
            vel_roll: 0.0,
            cam_zoom: 1.25,
            vel_zoom: 0.0,
            orbit_phase: 0.0,
            cam_li: 0,
            pan_x: 0.0,
            pan_y: 0.0,
            smooth_zoom: 1.0,
            fit_fov: 0.0,
            last_render: None,
            view_sx_lim: 1.6,
            view_sy_lim: 1.0,
            view_fov: 1.0,
            frame_off_world: [0.0; 3],
            beat_flash: 0.0,
            bg_punch: 0.0,
            letterbox: 0.52,
            fx_rays: 0.0,
            fx_vhs: 0.0,
            fx_mirror: false,
            impact_t: 0.0,
            zoom_punch: 0.0,
            zoom_blur: 0.0,
            flare_t: 0.0,
            handheld_t: 0.0,
            shake_x: 0.0,
            shake_y: 0.0,
            shake_rot: 0.0,
            shake_phase: 0.0,
            glitch_amt: 0.0,
            last_bass: 0.0,
            kick_cooldown: 0.0,
            last_triggered_word: None,
            last_triggered_rep: None,
            last_triggered_prop_li: None,
            last_active_li: None,
            exploding_line: None,
            shockwaves: Vec::with_capacity(8),
            particles: Vec::with_capacity(MAX_GPU_PARTS),
            rng: 0x9e37_79b9_7f4a_7c15,
            initialized: false,
            gpu: None,
            gpu_tried: false,
            gpu_error: None,
            gpu_retry_at: None,
            gpu_words: Vec::with_capacity(MAX_GPU_WORDS),
            gpu_glyphs: Vec::with_capacity(1024),
            gpu_chars: Vec::with_capacity(512),
            gpu_shocks: Vec::with_capacity(MAX_GPU_SHOCKS),
            gpu_parts: Vec::with_capacity(MAX_GPU_PARTS),
            gpu_edges: Vec::with_capacity(MAX_GPU_EDGES),
        }
    }
}

// ── Small 3D vector helpers ─────────────────────────────────────────────────

#[inline]
fn v_add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
fn v_sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn v_scale(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

#[inline]
fn v_dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn v_cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn v_norm(a: [f32; 3]) -> [f32; 3] {
    let l = v_dot(a, a).sqrt().max(1e-6);
    [a[0] / l, a[1] / l, a[2] / l]
}

/// Builds an orthonormal 3D camera basis `(right, down, forward)` from `(yaw, pitch, roll)`.
/// World +Y points DOWN (matching screen Y) so right-handed perspective is intuitive.
fn basis_from_euler(yaw: f32, pitch: f32, roll: f32) -> ([f32; 3], [f32; 3], [f32; 3]) {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let fwd = v_norm([sy * cp, sp, cy * cp]);
    let world_down = [0.0, 1.0, 0.0];
    let r0 = v_norm(v_cross(world_down, fwd));
    let d0 = v_norm(v_cross(fwd, r0));
    let (sr, cr) = roll.sin_cos();
    let right = v_add(v_scale(r0, cr), v_scale(d0, sr));
    let down = v_add(v_scale(r0, -sr), v_scale(d0, cr));
    (right, down, fwd)
}

/// Projects a 3D world point into Braille pixel space `(px, py, depth)`.
/// Returns `None` if behind the near clipping plane.
fn project_3d(
    p: [f32; 3],
    cam_pos: [f32; 3],
    cam_right: [f32; 3],
    cam_down: [f32; 3],
    cam_fwd: [f32; 3],
    fov_scale: f32,
    cx: f32,
    cy: f32,
    half_min: f32,
) -> Option<(f32, f32, f32)> {
    let rel = v_sub(p, cam_pos);
    let z = v_dot(rel, cam_fwd);
    if z <= 2.5 {
        return None;
    }
    let x = v_dot(rel, cam_right);
    let y = v_dot(rel, cam_down);
    let inv = (fov_scale * half_min) / z;
    Some((cx + x * inv, cy + y * inv, z))
}

fn hash_u64(mut x: u64) -> u64 {
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    x ^= x >> 33;
    x
}

fn seed_for_key(key: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in key.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h
}

fn clean_upper(s: &str) -> Vec<char> {
    s.chars()
        .map(|c| match c {
            'ë' | 'Ë' | 'é' | 'è' | 'ê' | 'É' => 'E',
            'á' | 'à' | 'â' | 'ä' | 'Á' => 'A',
            'í' | 'ì' | 'î' | 'ï' => 'I',
            'ó' | 'ò' | 'ô' | 'ö' => 'O',
            'ú' | 'ù' | 'û' | 'ü' => 'U',
            'ñ' | 'Ñ' => 'N',
            '’' | '‘' => '\'',
            '“' | '”' => '"',
            '–' | '—' => '-',
            other => other.to_ascii_uppercase(),
        })
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .collect()
}

fn word_px_width(chars: &[char]) -> f32 {
    if chars.is_empty() {
        0.0
    } else {
        (chars.len() * 6 - 1) as f32
    }
}

/// Picks one of the 13 GPU TextFX shaders based on lyric keywords, mood & per-line seed
/// (avoiding repeating the previous line's TextFX for constant visual variety!).
pub fn pick_text_fx(line_text: &str, mood: Mood, h: u64, prev: Option<TextFx>) -> TextFx {
    let lower = line_text.to_ascii_lowercase();
    let has_any = |words: &[&str]| {
        lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|tok| words.contains(&tok))
    };
    let mut picked = if has_any(&[
        "chanel", "birkin", "money", "cash", "rich", "bands", "racks", "gold", "rolex", "patek",
        "gucci", "prada", "million", "billion", "crown", "king",
    ]) {
        if h % 2 == 0 { TextFx::ChromeShine } else { TextFx::GoldHalo }
    } else if has_any(&["diamond", "diamonds", "ice", "iced", "vvs", "frozen", "frost", "snow", "cold", "winter"]) {
        TextFx::IceCrystal
    } else if has_any(&[
        "fire", "burn", "burning", "flame", "hell", "demon", "devil", "hot", "heat", "lit", "lava",
    ]) {
        TextFx::FireFlicker
    } else if has_any(&[
        "space", "2093", "cyber", "mars", "planet", "neon", "future", "laser", "galaxy", "alien",
        "orbit", "star", "stars", "moon", "robot", "matrix", "code", "system",
    ]) {
        match h % 3 {
            0 => TextFx::NeonOutline,
            1 => TextFx::MatrixRain,
            _ => TextFx::RadarPulse,
        }
    } else if has_any(&[
        "retro", "vhs", "80s", "90s", "tokyo", "japan", "club", "party", "dance", "neon", "memory",
    ]) {
        TextFx::VaporPrism
    } else if has_any(&[
        "rage", "crazy", "psycho", "war", "riot", "chaos", "storm", "thunder", "kill", "dead",
        "fuck", "blood", "glitch", "cancer", "shock", "flash",
    ]) {
        if h % 2 == 0 { TextFx::GlitchSlice } else { TextFx::StrobeSplit }
    } else if has_any(&[
        "wave", "waves", "ocean", "sea", "water", "rain", "tears", "cry", "dream", "drown", "surf",
        "float", "high", "slow",
    ]) {
        TextFx::LiquidWave
    } else {
        let pool: &[TextFx] = match mood {
            Mood::Luxury => &[TextFx::ChromeShine, TextFx::GoldHalo, TextFx::IceCrystal, TextFx::ShadowEcho],
            Mood::Cyber | Mood::NeonCity => &[TextFx::NeonOutline, TextFx::MatrixRain, TextFx::RadarPulse, TextFx::VaporPrism],
            Mood::Rage | Mood::VolcanicAsh => &[TextFx::GlitchSlice, TextFx::StrobeSplit, TextFx::FireFlicker, TextFx::ShadowEcho],
            Mood::Ocean | Mood::Melancholy => &[TextFx::LiquidWave, TextFx::IceCrystal, TextFx::ShadowEcho, TextFx::Extrude3D],
            Mood::Love | Mood::CloudHeaven => &[TextFx::GoldHalo, TextFx::VaporPrism, TextFx::ChromeShine, TextFx::ShadowEcho],
            Mood::ArcticIce => &[TextFx::IceCrystal, TextFx::NeonOutline, TextFx::LiquidWave, TextFx::ChromeShine],
            Mood::ClubLaser | Mood::TokyoDrift | Mood::RetroVHS => &[TextFx::VaporPrism, TextFx::RadarPulse, TextFx::NeonOutline, TextFx::StrobeSplit],
            Mood::DesertSunset => &[TextFx::GoldHalo, TextFx::FireFlicker, TextFx::ChromeShine, TextFx::ShadowEcho],
            Mood::GothCathedral | Mood::UndergroundSubway => &[TextFx::ShadowEcho, TextFx::GlitchSlice, TextFx::Extrude3D, TextFx::RadarPulse],
            _ => &[
                TextFx::Extrude3D, TextFx::ChromeShine, TextFx::NeonOutline, TextFx::StrobeSplit,
                TextFx::GoldHalo, TextFx::MatrixRain, TextFx::VaporPrism, TextFx::RadarPulse, TextFx::ShadowEcho,
            ],
        };
        pool[(h as usize) % pool.len()]
    };
    // Avoid repeating the exact same TextFX back-to-back unless forced by keyword
    if prev == Some(picked) {
        picked = match (h as usize) % 6 {
            0 => TextFx::ShadowEcho,
            1 => TextFx::RadarPulse,
            2 => TextFx::VaporPrism,
            3 => TextFx::ChromeShine,
            4 => TextFx::NeonOutline,
            _ => TextFx::GoldHalo,
        };
    }
    picked
}

/// Detects a 3D world-space environmental particle effect triggered by the lyric's topic.
pub fn detect_ambient_fx(line_text: &str) -> Option<AmbientFx> {
    let lower = line_text.to_ascii_lowercase();
    let tokens: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    const RULES: &[(AmbientFx, &[&str])] = &[
        (
            AmbientFx::MoneyRain,
            &[
                "rich", "money", "cash", "bands", "racks", "million", "billion", "paid", "bank",
                "bread", "checks", "dollar", "dollars", "wealth", "chanel", "birkin", "gucci",
                "prada", "designer", "fur", "chinchilla",
            ],
        ),
        (
            AmbientFx::DiamondSnow,
            &[
                "diamond", "diamonds", "ice", "iced", "vvs", "frozen", "frost", "snow", "winter",
                "rolex", "patek", "chain", "chains", "bling", "crystal",
            ],
        ),
        (
            AmbientFx::EmberRise,
            &[
                "fire", "burn", "burning", "flame", "hell", "demon", "demons", "devil", "rage",
                "hot", "heat", "lit", "smoke", "war",
            ],
        ),
        (
            AmbientFx::MidnightRain,
            &[
                "rain", "tears", "cry", "crying", "sad", "alone", "lonely", "broken", "pain",
                "hurt", "storm", "thunder", "cold",
            ],
        ),
        (
            AmbientFx::HeartFloat,
            &[
                "love", "heart", "baby", "kiss", "miss", "feel", "feelings", "crush", "soul",
                "forever", "angel",
            ],
        ),
        (
            AmbientFx::StarDrift,
            &[
                "space", "moon", "star", "stars", "galaxy", "mars", "planet", "2093", "sky",
                "alien", "universe", "fly", "flying", "high", "clouds",
            ],
        ),
        (
            AmbientFx::OceanBubbles,
            &[
                "wave", "waves", "ocean", "sea", "water", "surf", "drip", "splash", "drown",
                "swim", "tide",
            ],
        ),
        (
            AmbientFx::SpeedSparks,
            &[
                "car", "whip", "tonka", "gle", "benz", "lambo", "ferrari", "porsche", "drive",
                "drivin", "driving", "highway", "speed", "skrrt", "foreign", "coupe",
            ],
        ),
        (
            AmbientFx::MusicFloats,
            &[
                "music", "song", "sound", "beat", "bass", "sing", "melody", "dance", "dances",
                "party", "club", "vibe",
            ],
        ),
        (
            AmbientFx::SkullAsh,
            &[
                "dead", "die", "kill", "ghost", "grave", "dark", "shadow", "cancer", "toxic",
                "poison", "death",
            ],
        ),
    ];
    for &(fx, words) in RULES {
        if tokens.iter().any(|tok| words.contains(tok)) {
            return Some(fx);
        }
    }
    None
}

impl CinemaState {
    /// Beat-synced camera hit: a sharp shove in a random direction (+ a little twist) that
    /// snaps back within ~0.15s, so it hits hard but the text is still readable between beats.
    fn kick_shake(&mut self, amp: f32) {
        // Reduced Motion: keep a faint nudge so beats still register, without the jolt.
        let amp = amp * self.shake_scale;
        let a = self.next_rand_f32() * 2.0 * PI;
        self.shake_x += a.cos() * amp;
        self.shake_y += a.sin() * amp * 0.8;
        self.shake_rot += (self.next_rand_f32() - 0.5) * amp * 0.03;
    }

    fn next_rand_f32(&mut self) -> f32 {
        self.rng = hash_u64(self.rng.wrapping_add(0x9e37_79b9_7f4a_7c15));
        (self.rng & 0xFFFF) as f32 / 65535.0
    }

    pub fn ensure_scene(
        &mut self,
        key: &str,
        title: &str,
        lrc_lines: &[LrcLine],
    ) -> Option<Vec<(Mood, usize)>> {
        let total_chars: usize = lrc_lines
            .iter()
            .flat_map(|l| l.words.iter())
            .map(|w| w.text.len())
            .sum();
        let hyper_sig = self
            .hyper
            .as_ref()
            .filter(|p| p.lines.len() == lrc_lines.len())
            .map(|p| p.lyrics_sig ^ p.beats.len() as u64 ^ 1)
            .unwrap_or(0);
        if self.built_key == key
            && self.built_style == self.style
            && self.built_len == lrc_lines.len()
            && self.built_chars == total_chars
            && self.built_hyper == hyper_sig
        {
            return None;
        }
        let song_changed = self.built_key != key || self.built_len != lrc_lines.len();
        self.built_key = key.to_string();
        self.built_style = self.style;
        self.built_len = lrc_lines.len();
        self.built_chars = total_chars;
        self.built_hyper = hyper_sig;
        self.last_beat = 0;
        self.words.clear();
        self.lines.clear();
        self.shockwaves.clear();
        if song_changed {
            self.particles.clear();
            self.initialized = false;
        }
        self.last_triggered_word = None;
        self.last_triggered_prop_li = None;
        self.last_active_li = None;
        self.exploding_line = None;
        self.cam_li = 0;

        let mut fetch_list = None;
        if song_changed || self.storyboard.is_none() {
            let sb = build_storyboard(lrc_lines, title);
            self.active_mood = sb.dominant_mood;

            // Auto-Director: automatically choose the best camera vibe from this song's
            // dominant mood & vocal flow speed (words/sec) — no manual 3-button toggle needed!
            let total_words: usize = lrc_lines.iter().map(|l| l.words.len()).sum();
            let dur_span = if lrc_lines.len() >= 2 {
                (lrc_lines.last().unwrap().time_sec - lrc_lines[0].time_sec).max(8.0)
            } else {
                30.0
            };
            let words_per_sec = total_words as f64 / dur_span;
            let (auto_style, auto_name) = match sb.dominant_mood {
                Mood::Rage | Mood::VolcanicAsh | Mood::ClubLaser | Mood::TokyoDrift => {
                    (CinemaStyle::Hyper, "Auto: Hyper 3D")
                }
                Mood::Melancholy | Mood::Ocean | Mood::Love | Mood::CloudHeaven | Mood::Nature | Mood::ArcticIce => {
                    if words_per_sec > 2.7 {
                        (CinemaStyle::Whip90, "Auto: Flow & Whip")
                    } else {
                        (CinemaStyle::Drift, "Auto: Smooth 3D")
                    }
                }
                _ => {
                    if words_per_sec >= 2.65 {
                        (CinemaStyle::Hyper, "Auto: Fast Edit")
                    } else if words_per_sec <= 1.55 {
                        (CinemaStyle::Drift, "Auto: Cinematic")
                    } else {
                        (CinemaStyle::Whip90, "Auto: Whip & Dive")
                    }
                }
            };
            self.style = auto_style;
            self.built_style = auto_style;
            self.auto_vibe_name = auto_name.into();

            let needed: Vec<(Mood, usize)> = sb
                .cues
                .iter()
                .map(|c| (c.mood, c.variant))
                .filter(|k| !self.mood_backdrops.contains_key(k))
                .collect();
            if !needed.is_empty() {
                fetch_list = Some(needed);
            }
            self.storyboard = Some(sb);
        }

        // Hyper-Analyze look: the song's own camera style
        let look = self.hyper.as_ref().filter(|_| hyper_sig != 0).and_then(|p| p.look.clone());
        if let Some(l) = &look {
            self.style = match l.style.as_str() {
                "hyper" => CinemaStyle::Hyper,
                "drift" => CinemaStyle::Drift,
                _ => CinemaStyle::Whip90,
            };
            self.built_style = self.style;
            self.auto_vibe_name = format!("Look: {}", l.name);
        }
        let look_grid = look.as_ref().is_some_and(|l| l.grid_drops);
        let look_ambient = look.as_ref().and_then(|l| l.ambient.as_deref()).and_then(|a| match a {
            "money" => Some(AmbientFx::MoneyRain),
            "snow" => Some(AmbientFx::DiamondSnow),
            "embers" => Some(AmbientFx::EmberRise),
            "rain" => Some(AmbientFx::MidnightRain),
            "hearts" => Some(AmbientFx::HeartFloat),
            "stars" => Some(AmbientFx::StarDrift),
            "notes" => Some(AmbientFx::MusicFloats),
            "ash" => Some(AmbientFx::SkullAsh),
            _ => None,
        });

        if lrc_lines.is_empty() {
            return fetch_list;
        }

        let seed = seed_for_key(key);
        // Unique per-song procedural director DNA so NO two songs feel alike!
        let song_dna = hash_u64(seed ^ 0xA5A5_5A5A_1337_BEEF);
        const STAGE_DIST: f32 = 68.0;

        let mut cur_yaw = 0.0f32;
        let mut cur_pitch = 0.0f32;
        let mut cur_roll = 0.0f32;
        let mut cur_anchor = [0.0f32, 0.0, 0.0];
        let mut prev_layout: Option<LineLayout> = None;
        let mut prev_fx: Option<TextFx> = None;
        let mut prev_frame: Option<usize> = None;
        // Whole-song pass: which lines name an object, and on which word
        let song_props = analyze_song_props(lrc_lines);

        let line_toks = |l: &LrcLine| -> Vec<String> {
            l.words
                .iter()
                .map(|w| w.text.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase())
                .collect()
        };
        for (li, line) in lrc_lines.iter().enumerate() {
            // A line that repeats the line before it doesn't get typed out again: it reuses
            // the same on-screen words, which simply re-fill (camera holds, ×N counter ticks up).
            if li > 0 && !line.words.is_empty() && line_toks(line) == line_toks(&lrc_lines[li - 1]) {
                let mut wl = self.lines[li - 1].clone();
                let canon = wl.canon;
                let map = self.lines[canon].word_map.clone();
                for (k, w) in line.words.iter().enumerate() {
                    if let Some(Some(gi)) = map.get(k) {
                        let ww = &mut self.words[*gi];
                        ww.reps.push((w.start, w.end));
                        ww.end = ww.end.max(w.end);
                    }
                }
                if let Some(Some(gi)) = line
                    .words
                    .iter()
                    .rposition(|w| !w.is_adlib)
                    .and_then(|k| map.get(k))
                {
                    self.words[*gi].badge = true;
                }
                wl.prop_trigger_t = match song_props.get(li).copied().flatten() {
                    Some((_, wi)) => line.words.get(wi).map(|w| w.start),
                    None => self
                        .hyper
                        .as_ref()
                        .filter(|_| hyper_sig != 0)
                        .and_then(|p| p.lines.get(li))
                        .and_then(|p| p.model_word)
                        .and_then(|wi| line.words.get(wi))
                        .map(|w| w.start)
                        .filter(|_| wl.custom_model.is_some()),
                };
                wl.ambient = detect_ambient_fx(&line.text);
                self.lines.push(wl);
                continue;
            }
            let h0 = hash_u64(seed ^ (li as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let h1 = hash_u64(h0 ^ 0x517c_c1b7_2722_0a95);

            let line_mood = self
                .storyboard
                .as_ref()
                .and_then(|sb| sb.cues.iter().rfind(|c| c.start_line <= li))
                .map(|c| c.mood)
                .unwrap_or(self.active_mood);

            // Mix 2D spatial moves (slides, 90° rolls, diagonal pans) AND 3D spatial moves
            // (180° turn-arounds, 3D fly-through tunnels, 360° orbits) uniquely per song!
            let move_kind = if li == 0 {
                MoveKind::Pan2DSlide
            } else {
                let roll_idx = ((h0 >> 2).wrapping_add(song_dna >> ((li % 6) * 4))) % 12;
                match self.style {
                    CinemaStyle::Whip90 => match roll_idx {
                        0 | 1 | 2 => MoveKind::Pan2DSlide,   // 2D horizontal/vertical camera pan
                        3 | 4 => MoveKind::Roll90_2D,        // 2D flat 90° TikTok whip-roll
                        5 | 6 => MoveKind::Turn180_3D,       // Full 180° 3D turn-around!
                        7 | 8 => MoveKind::DiveZoom3D,       // 3D tunnel fly-through!
                        9 | 10 => MoveKind::DiagonalWhip,    // Diagonal 2D+3D bank pan
                        _ => MoveKind::Orbit360_3D,          // 3D orbital corner swing
                    },
                    CinemaStyle::Hyper => match roll_idx {
                        0 | 1 => MoveKind::Turn180_3D,
                        2 | 3 => MoveKind::Roll90_2D,
                        4 | 5 => MoveKind::DiveZoom3D,
                        6 | 7 => MoveKind::Pan2DSlide,
                        8 | 9 => MoveKind::DiagonalWhip,
                        _ => MoveKind::Orbit360_3D,
                    },
                    CinemaStyle::Drift => match roll_idx {
                        0..=3 => MoveKind::Orbit360_3D,
                        4..=6 => MoveKind::Pan2DSlide,
                        7..=9 => MoveKind::DiveZoom3D,
                        _ => MoveKind::DiagonalWhip,
                    },
                }
            };

            let plan_line = self
                .hyper
                .as_ref()
                .filter(|_| hyper_sig != 0)
                .and_then(|p| p.lines.get(li))
                .cloned();
            let move_kind = match (&plan_line, li) {
                (Some(p), l) if l > 0 => match p.camera {
                    CamMove::Slide => MoveKind::Pan2DSlide,
                    CamMove::Roll90 => MoveKind::Roll90_2D,
                    CamMove::Dive => MoveKind::DiveZoom3D,
                    CamMove::Turn180 => MoveKind::Turn180_3D,
                    CamMove::Orbit => MoveKind::Orbit360_3D,
                    CamMove::Diagonal => MoveKind::DiagonalWhip,
                },
                _ => move_kind,
            };

            if li > 0 {
                let sign = if h0 & 1 == 0 { 1.0f32 } else { -1.0f32 };
                let (prev_r, prev_d, prev_f) = basis_from_euler(cur_yaw, cur_pitch, cur_roll);
                match move_kind {
                    MoveKind::Pan2DSlide => {
                        // Slide cleanly in 2D space (left/right or up/down) — zero yaw spin!
                        if (h1 & 1) == 0 {
                            cur_anchor = v_add(cur_anchor, v_scale(prev_r, 125.0 * sign));
                        } else {
                            cur_anchor = v_add(cur_anchor, v_scale(prev_d, 82.0 * sign));
                        }
                        cur_pitch *= 0.4;
                    }
                    MoveKind::Roll90_2D => {
                        // Classic 2D TikTok 90° flat screen whip-roll + crisp 2D step!
                        cur_roll += FRAC_PI_2 * sign;
                        cur_anchor = v_add(cur_anchor, v_scale(prev_r, 75.0 * sign));
                        cur_pitch = 0.0;
                    }
                    MoveKind::DiveZoom3D => {
                        // Fly straight forward through 3D Z-space past the exploding line!
                        cur_anchor = v_add(cur_anchor, v_scale(prev_f, 118.0));
                        cur_roll *= 0.35;
                    }
                    MoveKind::Turn180_3D => {
                        // Full 180° 3D turn-around right on the spot to face brand-new text behind you!
                        cur_yaw += PI * sign;
                        cur_pitch = (((h1 & 0xFF) as f32 / 255.0) - 0.5) * 0.22;
                        cur_roll = 0.0;
                    }
                    MoveKind::Orbit360_3D => {
                        // Graceful 3D orbital arc (90°..135°) around the stage
                        cur_yaw += (PI * 0.55) * sign;
                        cur_pitch = (((h1 & 0xFF) as f32 / 255.0) - 0.5) * 0.20;
                        cur_roll = 0.0;
                    }
                    MoveKind::DiagonalWhip => {
                        // Combined 2D diagonal camera pan + subtle 3D bank
                        cur_anchor = v_add(
                            cur_anchor,
                            v_add(v_scale(prev_r, 92.0 * sign), v_scale(prev_d, 58.0 * if h1 & 2 == 0 { 1.0 } else { -1.0 })),
                        );
                        cur_yaw += 0.22 * sign;
                        cur_roll = 0.14 * sign;
                    }
                }
            }

            let (_, _, line_fwd) = basis_from_euler(cur_yaw, cur_pitch, cur_roll);
            let center = v_add(cur_anchor, v_scale(line_fwd, STAGE_DIST));

            let main_indices: Vec<usize> = line
                .words
                .iter()
                .enumerate()
                .filter(|(_, w)| !w.is_adlib)
                .map(|(i, _)| i)
                .collect();
            // Collapse repeats into the words already on screen: runs of one word ("go go go")
            // AND repeated phrases ("it's her move, it's her move") re-fill instead of retyping.
            let mut groups: HashMap<usize, Vec<(f64, f64)>> = HashMap::new();
            let mut members: HashMap<usize, Vec<usize>> = HashMap::new();
            let mut badge_leaders: std::collections::HashSet<usize> = std::collections::HashSet::new();
            let main_indices: Vec<usize> = {
                let norm = |t: &str| -> String { t.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase() };
                let toks: Vec<String> = main_indices.iter().map(|&wi| norm(&line.words[wi].text)).collect();
                let n = toks.len();
                let mut leader: Vec<usize> = (0..n).collect();
                let mut p = 1;
                while p < n {
                    let mut matched = 0;
                    for l in (1..=p.min(8)).rev() {
                        if p + l <= n && toks[p - l..p] == toks[p..p + l] && toks[p..p + l].iter().all(|t| !t.is_empty()) {
                            matched = l;
                            break;
                        }
                    }
                    if matched == 0 {
                        p += 1;
                        continue;
                    }
                    for j in 0..matched {
                        leader[p + j] = leader[p - matched + j];
                    }
                    // The counter sits on the phrase's last word (or the word itself)
                    badge_leaders.insert(main_indices[leader[p + matched - 1]]);
                    p += matched;
                }
                let mut leaders = Vec::new();
                for pos in 0..n {
                    let wi = main_indices[pos];
                    let lead = main_indices[leader[pos]];
                    if lead == wi {
                        leaders.push(wi);
                    } else {
                        let w = &line.words[wi];
                        groups
                            .entry(lead)
                            .or_insert_with(|| vec![(line.words[lead].start, line.words[lead].end)])
                            .push((w.start, w.end));
                        members.entry(lead).or_insert_with(|| vec![lead]).push(wi);
                    }
                }
                leaders
            };
            let reps_of = |wi: usize| -> Vec<(f64, f64)> {
                groups.get(&wi).cloned().unwrap_or_else(|| vec![(line.words[wi].start, line.words[wi].end)])
            };
            let in_group = |lead: usize, k: usize| -> bool {
                lead == k || members.get(&lead).is_some_and(|m| m.contains(&k))
            };
            let wplan = |wi: usize| -> Option<crate::hyper::WordPlan> {
                plan_line.as_ref().and_then(|p| {
                    // Strongest plan among the group's members
                    p.words
                        .iter()
                        .enumerate()
                        .filter(|(k, _)| in_group(wi, *k))
                        .map(|(_, w)| w.clone())
                        .max_by_key(|w| w.emph)
                })
            };
            let adlib_indices: Vec<usize> = line
                .words
                .iter()
                .enumerate()
                .filter(|(_, w)| w.is_adlib)
                .map(|(i, _)| i)
                .collect();

            let base_scale: f32 = if main_indices.len() <= 2 {
                2.50
            } else if main_indices.len() <= 5 {
                2.15
            } else {
                1.88
            };

            // Pick a diverse procedural spatial layout for this line (never repeating back-to-back!):
            // Left->Right track, Top->Down cascade, Diagonal stairs, ZigZag bounce, Curved arc, or rare CenterStack!
            let layout = {
                let mut cand = match ((h1 >> 4).wrapping_add(song_dna >> ((li % 7) * 3))) % 10 {
                    0 | 1 | 2 => LineLayout::HorizontalTrack,
                    3 | 4 => LineLayout::VerticalCascade,
                    5 | 6 => LineLayout::DiagonalStairs,
                    7 => LineLayout::ZigZagBounce,
                    8 => LineLayout::ArcSweep,
                    _ => LineLayout::CenterStack,
                };
                if prev_layout == Some(cand) {
                    cand = match cand {
                        LineLayout::HorizontalTrack => LineLayout::VerticalCascade,
                        LineLayout::VerticalCascade => LineLayout::DiagonalStairs,
                        LineLayout::DiagonalStairs => LineLayout::HorizontalTrack,
                        LineLayout::ZigZagBounce => LineLayout::ArcSweep,
                        LineLayout::ArcSweep => LineLayout::HorizontalTrack,
                        LineLayout::CenterStack => LineLayout::VerticalCascade,
                    };
                }
                prev_layout = Some(cand);
                cand
            };

            let start_word_idx = self.words.len();
            let mut main_items: Vec<(usize, Vec<char>, f32, f32, bool)> = Vec::new();
            for (rank, &wi) in main_indices.iter().enumerate() {
                let chars = clean_upper(&line.words[wi].text);
                if chars.is_empty() {
                    continue;
                }
                let pw = word_px_width(&chars);
                let is_punch = match &plan_line {
                    // Hyper plan: the word that lands on the strongest hit is THE punch word
                    Some(p) => p.punch_word.is_some_and(|k| in_group(wi, k)) || main_indices.len() <= 1,
                    None => {
                        (rank + 1 == main_indices.len() && chars.len() >= 3)
                            || chars.len() >= 7
                            || (main_indices.len() <= 2)
                    }
                };
                let accent = wplan(wi).is_some_and(|w| w.emph == 1);
                let w_scale = if is_punch {
                    base_scale * 1.28
                } else if accent {
                    base_scale * 1.10
                } else {
                    base_scale
                };
                main_items.push((wi, chars, pw, w_scale, is_punch));
            }

            let mut max_abs_x = 18.0f32;
            let mut max_abs_y = 12.0f32;
            let n_main = main_items.len();

            match layout {
                LineLayout::HorizontalTrack => {
                    // Words flow left -> right along a single kinetic track; camera follows left -> right!
                    let gap = 4.5 * base_scale;
                    let total_w: f32 = main_items.iter().map(|(_, _, pw, sc, _)| pw * sc).sum::<f32>()
                        + (n_main.saturating_sub(1)) as f32 * gap;
                    let mut lx = -total_w * 0.5;
                    for (wi, chars, pw, sc, punch) in main_items {
                        let ww = pw * sc;
                        let cx_w = lx + ww * 0.5;
                        max_abs_x = max_abs_x.max(ww * 0.5 + 8.0);
                        max_abs_y = max_abs_y.max(4.5 * sc + 6.0);
                        let w = &line.words[wi];
                        self.words.push(WorldWord {
                            line_idx: li,
                            word_idx: wi,
                            chars,
                            start: w.start,
                            end: reps_of(wi).last().map(|r| r.1).unwrap_or(w.end),
                            reps: reps_of(wi),
                            emph: wplan(wi).map(|p| p.emph).unwrap_or(0),
                            held: wplan(wi).is_some_and(|p| p.held),
                            rhyme: wplan(wi).is_some_and(|p| p.rhyme),
                            badge: badge_leaders.contains(&wi),
                            blank_from: Vec::new(),
                            is_adlib: false,
                            local_x: cx_w,
                            local_y: 0.0,
                            local_rot: 0.0,
                            scale: sc,
                            px_w: pw,
                            punch,
                        });
                        lx += ww + gap;
                    }
                }
                LineLayout::VerticalCascade => {
                    // Words stack top -> bottom; camera smoothly follows DOWN as each word hits!
                    let step_y = 11.2 * base_scale;
                    let total_h = (n_main.saturating_sub(1)) as f32 * step_y;
                    let stagger_dir = if h0 & 8 == 0 { 1.0f32 } else { -1.0f32 };
                    for (ri, (wi, chars, pw, sc, punch)) in main_items.into_iter().enumerate() {
                        let ww = pw * sc;
                        let ly = ri as f32 * step_y - total_h * 0.5;
                        let lx = ((ri as f32 % 2.0) - 0.5) * 6.0 * stagger_dir;
                        max_abs_x = max_abs_x.max(ww * 0.5 + 10.0);
                        max_abs_y = max_abs_y.max(4.5 * sc + 8.0);
                        let w = &line.words[wi];
                        self.words.push(WorldWord {
                            line_idx: li,
                            word_idx: wi,
                            chars,
                            start: w.start,
                            end: reps_of(wi).last().map(|r| r.1).unwrap_or(w.end),
                            reps: reps_of(wi),
                            emph: wplan(wi).map(|p| p.emph).unwrap_or(0),
                            held: wplan(wi).is_some_and(|p| p.held),
                            rhyme: wplan(wi).is_some_and(|p| p.rhyme),
                            badge: badge_leaders.contains(&wi),
                            blank_from: Vec::new(),
                            is_adlib: false,
                            local_x: lx,
                            local_y: ly,
                            local_rot: 0.0,
                            scale: sc,
                            px_w: pw,
                            punch,
                        });
                    }
                }
                LineLayout::DiagonalStairs => {
                    // Words step diagonally down-right or down-left; camera glides diagonally with them!
                    let dir = if h1 & 16 == 0 { 1.0f32 } else { -1.0f32 };
                    let step_x = 16.0 * base_scale * dir;
                    let step_y = 9.5 * base_scale;
                    let mid = (n_main.saturating_sub(1)) as f32 * 0.5;
                    for (ri, (wi, chars, pw, sc, punch)) in main_items.into_iter().enumerate() {
                        let ww = pw * sc;
                        let d = ri as f32 - mid;
                        let lx = d * step_x;
                        let ly = d * step_y;
                        max_abs_x = max_abs_x.max(ww * 0.5 + 12.0);
                        max_abs_y = max_abs_y.max(4.5 * sc + 8.0);
                        let w = &line.words[wi];
                        self.words.push(WorldWord {
                            line_idx: li,
                            word_idx: wi,
                            chars,
                            start: w.start,
                            end: reps_of(wi).last().map(|r| r.1).unwrap_or(w.end),
                            reps: reps_of(wi),
                            emph: wplan(wi).map(|p| p.emph).unwrap_or(0),
                            held: wplan(wi).is_some_and(|p| p.held),
                            rhyme: wplan(wi).is_some_and(|p| p.rhyme),
                            badge: badge_leaders.contains(&wi),
                            blank_from: Vec::new(),
                            is_adlib: false,
                            local_x: lx,
                            local_y: ly,
                            local_rot: 0.0,
                            scale: sc,
                            px_w: pw,
                            punch,
                        });
                    }
                }
                LineLayout::ZigZagBounce => {
                    // Words alternate left & right while stepping down; camera bounces with each hit!
                    let step_y = 10.5 * base_scale;
                    let total_h = (n_main.saturating_sub(1)) as f32 * step_y;
                    for (ri, (wi, chars, pw, sc, punch)) in main_items.into_iter().enumerate() {
                        let ww = pw * sc;
                        let side = if ri % 2 == 0 { -1.0f32 } else { 1.0f32 };
                        let lx = side * (16.0 + (ww * 0.15).min(12.0));
                        let ly = ri as f32 * step_y - total_h * 0.5;
                        max_abs_x = max_abs_x.max(ww * 0.5 + 14.0);
                        max_abs_y = max_abs_y.max(4.5 * sc + 8.0);
                        let w = &line.words[wi];
                        self.words.push(WorldWord {
                            line_idx: li,
                            word_idx: wi,
                            chars,
                            start: w.start,
                            end: reps_of(wi).last().map(|r| r.1).unwrap_or(w.end),
                            reps: reps_of(wi),
                            emph: wplan(wi).map(|p| p.emph).unwrap_or(0),
                            held: wplan(wi).is_some_and(|p| p.held),
                            rhyme: wplan(wi).is_some_and(|p| p.rhyme),
                            badge: badge_leaders.contains(&wi),
                            blank_from: Vec::new(),
                            is_adlib: false,
                            local_x: lx,
                            local_y: ly,
                            local_rot: side * 0.06,
                            scale: sc,
                            px_w: pw,
                            punch,
                        });
                    }
                }
                LineLayout::ArcSweep => {
                    // Words sweep along a sleek curved arc across the 3D stage
                    let gap = 4.4 * base_scale;
                    let total_w: f32 = main_items.iter().map(|(_, _, pw, sc, _)| pw * sc).sum::<f32>()
                        + (n_main.saturating_sub(1)) as f32 * gap;
                    let arch_sign = if h0 & 32 == 0 { -1.0f32 } else { 1.0f32 };
                    let mut lx = -total_w * 0.5;
                    for (ri, (wi, chars, pw, sc, punch)) in main_items.into_iter().enumerate() {
                        let ww = pw * sc;
                        let cx_w = lx + ww * 0.5;
                        let u = if n_main <= 1 {
                            0.0
                        } else {
                            (ri as f32 / (n_main - 1) as f32) * 2.0 - 1.0
                        };
                        let ly = (1.0 - u * u) * 14.0 * arch_sign;
                        let rot = -u * 0.16 * arch_sign;
                        max_abs_x = max_abs_x.max(ww * 0.5 + 10.0);
                        max_abs_y = max_abs_y.max(4.5 * sc + 10.0);
                        let w = &line.words[wi];
                        self.words.push(WorldWord {
                            line_idx: li,
                            word_idx: wi,
                            chars,
                            start: w.start,
                            end: reps_of(wi).last().map(|r| r.1).unwrap_or(w.end),
                            reps: reps_of(wi),
                            emph: wplan(wi).map(|p| p.emph).unwrap_or(0),
                            held: wplan(wi).is_some_and(|p| p.held),
                            rhyme: wplan(wi).is_some_and(|p| p.rhyme),
                            badge: badge_leaders.contains(&wi),
                            blank_from: Vec::new(),
                            is_adlib: false,
                            local_x: cx_w,
                            local_y: ly,
                            local_rot: rot,
                            scale: sc,
                            px_w: pw,
                            punch,
                        });
                        lx += ww + gap;
                    }
                }
                LineLayout::CenterStack => {
                    let max_row_w = 78.0f32;
                    let mut rows_layout: Vec<Vec<(usize, Vec<char>, f32, f32, bool)>> = vec![Vec::new()];
                    let mut row_w = 0.0f32;
                    for item in main_items {
                        let world_w = item.2 * item.3;
                        let gap = 3.8 * base_scale;
                        if !rows_layout.last().unwrap().is_empty() && row_w + gap + world_w > max_row_w {
                            rows_layout.push(Vec::new());
                            row_w = 0.0;
                        }
                        if !rows_layout.last().unwrap().is_empty() {
                            row_w += gap;
                        }
                        row_w += world_w;
                        rows_layout.last_mut().unwrap().push(item);
                    }
                    let row_pitch = 10.0 * base_scale;
                    let total_rows_h = (rows_layout.len().saturating_sub(1)) as f32 * row_pitch;
                    for (ri, rwords) in rows_layout.into_iter().enumerate() {
                        let gap = 3.8 * base_scale;
                        let total_w: f32 = rwords.iter().map(|(_, _, pw, sc, _)| pw * sc).sum::<f32>()
                            + (rwords.len().saturating_sub(1)) as f32 * gap;
                        let mut lx = -total_w * 0.5;
                        let ly = ri as f32 * row_pitch - total_rows_h * 0.5;
                        for (wi, chars, pw, sc, punch) in rwords {
                            let ww = pw * sc;
                            let cx_w = lx + ww * 0.5;
                            max_abs_x = max_abs_x.max(cx_w.abs() + ww * 0.5);
                            max_abs_y = max_abs_y.max(ly.abs() + 4.0 * sc);
                            let w = &line.words[wi];
                            self.words.push(WorldWord {
                                line_idx: li,
                                word_idx: wi,
                                chars,
                                start: w.start,
                                end: reps_of(wi).last().map(|r| r.1).unwrap_or(w.end),
                                reps: reps_of(wi),
                                emph: wplan(wi).map(|p| p.emph).unwrap_or(0),
                                held: wplan(wi).is_some_and(|p| p.held),
                                rhyme: wplan(wi).is_some_and(|p| p.rhyme),
                                badge: badge_leaders.contains(&wi),
                                blank_from: Vec::new(),
                                is_adlib: false,
                                local_x: cx_w,
                                local_y: ly,
                                local_rot: 0.0,
                                scale: sc,
                                px_w: pw,
                                punch,
                            });
                            lx += ww + gap;
                        }
                    }
                }
            }

            // Place adlibs floating cleanly below the last placed word
            if !adlib_indices.is_empty() {
                let adlib_scale = (base_scale * 0.78).max(1.20);
                let side = if h1 & 4 == 0 { 1.0f32 } else { -1.0f32 };
                let a_rot = side * 0.12;
                let (anchor_x, anchor_y) = self
                    .words
                    .last()
                    .map(|w| (w.local_x, w.local_y + 10.5 * base_scale))
                    .unwrap_or((0.0, 14.0));
                let total_adlib_w: f32 = adlib_indices
                    .iter()
                    .map(|&wi| word_px_width(&clean_upper(&line.words[wi].text)) * adlib_scale)
                    .sum::<f32>()
                    + (adlib_indices.len().saturating_sub(1)) as f32 * 3.2 * adlib_scale;
                let mut ax = anchor_x + side * 6.0 - total_adlib_w * 0.5;
                let gap = 3.2 * adlib_scale;
                let mut prev_adlib: Option<(usize, Vec<char>)> = None;
                for &wi in &adlib_indices {
                    let chars = clean_upper(&line.words[wi].text);
                    if chars.is_empty() {
                        continue;
                    }
                    // "(yeah) (yeah)": the same adlib again re-fills the one already shown
                    let akey: Vec<char> = chars.iter().filter(|c| c.is_alphanumeric()).copied().collect();
                    if let Some((gi, k)) = &prev_adlib {
                        if *k == akey {
                            let w = &line.words[wi];
                            let ww = &mut self.words[*gi];
                            ww.reps.push((w.start, w.end));
                            ww.end = ww.end.max(w.end);
                            ww.badge = true;
                            let lead = ww.word_idx;
                            members.entry(lead).or_insert_with(|| vec![lead]).push(wi);
                            continue;
                        }
                    }
                    prev_adlib = Some((self.words.len(), akey));
                    let pw = word_px_width(&chars);
                    let ww = pw * adlib_scale;
                    let cx_a = ax + ww * 0.5;
                    let w = &line.words[wi];
                    self.words.push(WorldWord {
                        line_idx: li,
                        word_idx: wi,
                        chars,
                        start: w.start,
                        end: w.end,
                        reps: vec![(w.start, w.end)],
                        emph: 0,
                        held: false,
                        rhyme: false,
                        badge: false,
                        blank_from: Vec::new(),
                        is_adlib: true,
                        local_x: cx_a,
                        local_y: anchor_y,
                        local_rot: a_rot,
                        scale: adlib_scale,
                        px_w: pw,
                        punch: false,
                    });
                    ax += ww + gap;
                }
            }

            let end_word_idx = self.words.len();
            let mut word_map: Vec<Option<usize>> = vec![None; line.words.len()];
            for gi in start_word_idx..end_word_idx {
                let lead = self.words[gi].word_idx;
                if let Some(slot) = word_map.get_mut(lead) {
                    *slot = Some(gi);
                }
                for &m in members.get(&lead).map(|v| v.as_slice()).unwrap_or(&[]) {
                    if let Some(slot) = word_map.get_mut(m) {
                        *slot = Some(gi);
                    }
                }
            }
            let line_zoom = if main_indices.len() <= 2 {
                1.0
            } else if main_indices.len() <= 5 {
                0.96
            } else {
                0.92
            } * (0.84 + ((h0 >> 40) & 0xFF) as f32 / 255.0 * 0.22);
            let entrance = match ((h0 >> 16).wrapping_add(song_dna)) % 5 {
                0 => WordEntrance::SlideSlam,
                1 => WordEntrance::DropBounce,
                2 => WordEntrance::ZoomSlam,
                3 => WordEntrance::SpinWhip,
                _ => WordEntrance::WaveCascade,
            };
            let (prop, prop_trigger_t) = match song_props.get(li).copied().flatten() {
                Some((kind, wi)) => (Some(kind), line.words.get(wi).map(|w| w.start)),
                None => (None, None),
            };
            let prop_side: f32 = if (li as u64 ^ song_dna) & 1 == 0 { 1.0 } else { -1.0 };
            // No built-in model? Use the one Hyper-Analyze generated for this line's lyric
            let (custom_model, prop_trigger_t) = match (&prop, plan_line.as_ref().and_then(|p| p.model.clone())) {
                (None, Some(name)) => {
                    if !self.custom_meshes.contains_key(&name) {
                        if let Some(edges) = crate::modelgen::load_edges(&name) {
                            self.custom_meshes.insert(name.clone(), edges);
                        }
                    }
                    let t = plan_line
                        .as_ref()
                        .and_then(|p| p.model_word)
                        .and_then(|wi| line.words.get(wi))
                        .map(|w| w.start);
                    if self.custom_meshes.contains_key(&name) && t.is_some() {
                        (Some(name), t)
                    } else {
                        (None, prop_trigger_t)
                    }
                }
                _ => (None, prop_trigger_t),
            };
            let has_model = prop.is_some() || custom_model.is_some();

            // TikTok-edit framing: park the line on a rule-of-thirds spot instead of always
            // dead-center, with an occasional dutch tilt, giant background echo word & bars.
            let h2 = hash_u64(h1 ^ 0xD1B5_4A32_D192_ED03 ^ song_dna);
            const FRAMES: [(f32, f32); 8] = [
                (0.0, 0.0),
                (-0.32, 0.0),
                (0.32, 0.0),
                (-0.26, -0.24),
                (0.26, 0.24),
                (0.26, -0.24),
                (-0.26, 0.24),
                (0.0, 0.26),
            ];
            let mut fi = if li == 0 { 0 } else { (h2 % FRAMES.len() as u64) as usize };
            if prev_frame == Some(fi) {
                fi = (fi + 3) % FRAMES.len();
            }
            prev_frame = Some(fi);
            let frame_mul = match (layout, self.style) {
                (LineLayout::CenterStack, _) => 0.5,
                (_, CinemaStyle::Drift) => 0.75,
                _ => 1.0,
            };
            let (frame_x, frame_y) = if has_model {
                // Model gets its own side of the screen; the lyric moves to the other side.
                (-prop_side * 0.22 * f32::max(frame_mul, 0.8), FRAMES[fi].1 * 0.5)
            } else {
                (FRAMES[fi].0 * frame_mul, FRAMES[fi].1 * frame_mul)
            };
            // Hyper: a repeated chorus line answers from the opposite side (call & response)
            let frame_x = if plan_line.as_ref().is_some_and(|p| p.call_response) && !has_model {
                if frame_x.abs() < 0.05 { 0.28 } else { -frame_x }
            } else {
                frame_x
            };
            let dutch = if li > 0 && (h2 >> 8) % 3 == 0 {
                let mag = 0.07 + ((h2 >> 12) & 0xFF) as f32 / 255.0 * 0.06;
                let mag = if self.style == CinemaStyle::Drift { mag * 0.6 } else { mag };
                if (h2 >> 20) & 1 == 0 { mag } else { -mag }
            } else {
                0.0
            };
            let echo_chance = match self.style {
                CinemaStyle::Hyper => 55,
                CinemaStyle::Whip90 => 45,
                CinemaStyle::Drift => 35,
            };
            let echo_word = if (h2 >> 24) % 100 < echo_chance {
                (start_word_idx..end_word_idx)
                    .filter(|&i| !self.words[i].is_adlib && self.words[i].chars.len() >= 3)
                    .max_by_key(|&i| (self.words[i].punch, self.words[i].chars.len()))
            } else {
                None
            };
            let echo_word = match &plan_line {
                Some(p) if p.echo => (start_word_idx..end_word_idx)
                    .find(|&i| self.words[i].punch && !self.words[i].is_adlib)
                    .or(echo_word)
                    .or_else(|| {
                        (start_word_idx..end_word_idx)
                            .filter(|&i| !self.words[i].is_adlib && self.words[i].chars.len() >= 3)
                            .max_by_key(|&i| self.words[i].chars.len())
                    }),
                Some(_) => None,
                None => echo_word,
            };
            let echo_outline = (h2 >> 32) & 1 == 0;
            let bars_chance = match self.style {
                CinemaStyle::Drift => 40,
                CinemaStyle::Whip90 => 22,
                CinemaStyle::Hyper => 15,
            };
            let bars = li > 0 && (h2 >> 40) % 100 < bars_chance;
            let h3 = hash_u64(h2 ^ 0x2545_F491_4F6C_DD1D);
            let rays = (h3 % 100) < match self.style {
                CinemaStyle::Drift => 45,
                CinemaStyle::Whip90 => 35,
                CinemaStyle::Hyper => 30,
            };
            let mirror = li > 0 && (h3 >> 8) % 100 < 14;
            let vhs = line_mood == Mood::RetroVHS || (li > 0 && (h3 >> 16) % 100 < 8);
            let (bars, rays, mirror) = match &plan_line {
                Some(p) => (p.bars && li > 0, p.rays, p.mirror),
                None => (bars, rays, mirror),
            };
            let intensity = plan_line.as_ref().map(|p| p.intensity).unwrap_or(0.6);
            let plan_flash = plan_line.as_ref().map(|p| p.flash).unwrap_or(true);

            // Stable framing: biggest word of the line + how far it sits from where the
            // camera parks on it (camera follows `CAM_FOLLOW` of each word's offset).
            let (fit_w, fit_h) = {
                let residual = 1.0 - CAM_FOLLOW;
                let mut ew = 0.0f32;
                let mut eh = 0.0f32;
                for w in self.words[start_word_idx..end_word_idx].iter().filter(|w| !w.is_adlib) {
                    ew = ew.max(w.px_w * 0.5 * w.scale + 16.0 + w.local_x.abs() * residual);
                    eh = eh.max(5.0 * w.scale + 12.0 + w.local_y.abs() * residual);
                }
                if ew == 0.0 {
                    ew = max_abs_x.min(42.0);
                    eh = max_abs_y.min(24.0);
                }
                match layout {
                    LineLayout::CenterStack => (max_abs_x.max(ew) + 12.0, max_abs_y.max(eh) + 10.0),
                    _ => (ew + 16.0, eh + 11.0),
                }
            };
            let text_fx = plan_line
                .as_ref()
                .and_then(|p| p.text_fx)
                .and_then(TextFx::from_id)
                .unwrap_or_else(|| pick_text_fx(&line.text, line_mood, h1 ^ song_dna, prev_fx));
            prev_fx = Some(text_fx);
            let ambient = detect_ambient_fx(&line.text).or_else(|| {
                plan_line
                    .as_ref()
                    .filter(|p| matches!(p.section, crate::hyper::Section::Chorus | crate::hyper::Section::Drop))
                    .and(look_ambient)
            });

            self.lines.push(WorldLine {
                center,
                cam_anchor: cur_anchor,
                yaw: cur_yaw,
                pitch: cur_pitch,
                roll: cur_roll,
                zoom: line_zoom,
                fit_w,
                fit_h,
                frame_x,
                frame_y,
                dutch,
                echo_word,
                echo_outline,
                bars,
                rays,
                mirror,
                vhs,
                intensity,
                plan_flash,
                cam_lead: plan_line.as_ref().map(|p| p.cam_lead as f64).unwrap_or(CAM_LEAD),
                snap: plan_line.as_ref().map(|p| p.snap).unwrap_or(1.0),
                shake_k: plan_line.as_ref().map(|p| p.shake).unwrap_or(1.0),
                layout,
                move_kind,
                entrance,
                text_fx,
                prop,
                prop_trigger_t,
                prop_side,
                ambient,
                word_range: start_word_idx..end_word_idx,
                canon: li,
                word_map,
                custom_model: custom_model.clone(),
                section: plan_line.as_ref().map(|p| p.section),
                grid: match (plan_line.as_ref().map(|p| (p.section, p.intensity)), look_grid) {
                    (Some((crate::hyper::Section::Drop, _)), _) => 3.0,
                    (Some((crate::hyper::Section::Chorus, it)), true) if it > 0.78 => 2.0,
                    _ => 0.0,
                },
            });
        }
        // Repeat cycles: every word repeated the same number of times in a line belongs to the
        // same repeated phrase; cycle k starts when the phrase's first word starts its k-th take
        let mut i = 0;
        while i < self.words.len() {
            let li = self.words[i].line_idx;
            let mut j = i;
            while j < self.words.len() && self.words[j].line_idx == li {
                j += 1;
            }
            let mut by_count: HashMap<(usize, bool), Vec<f64>> = HashMap::new();
            for w in &self.words[i..j] {
                if w.reps.len() > 1 {
                    let e = by_count.entry((w.reps.len(), w.is_adlib)).or_insert_with(|| vec![f64::MAX; w.reps.len()]);
                    for (k, r) in w.reps.iter().enumerate() {
                        e[k] = e[k].min(r.0);
                    }
                }
            }
            for w in &mut self.words[i..j] {
                w.blank_from = by_count.get(&(w.reps.len(), w.is_adlib)).cloned().unwrap_or_default();
            }
            i = j;
        }
        fetch_list
    }

    /// Spawns persistent 3D world-space environmental particles anchored around `origin`
    /// that STAY in that 3D spot as the camera orbits or turns 180° elsewhere!
    fn spawn_world_ambient(&mut self, fx: AmbientFx, origin: [f32; 3], right: [f32; 3], fwd: [f32; 3]) {
        let count = 24usize;
        for i in 0..count {
            if self.particles.len() >= MAX_GPU_PARTS {
                self.particles.remove(0);
            }
            let rx = (self.next_rand_f32() - 0.5) * 115.0;
            let rz = (self.next_rand_f32() - 0.5) * 42.0;
            let ry_spread = (self.next_rand_f32() - 0.5) * 58.0;
            let base_p = v_add(origin, v_add(v_scale(right, rx), v_scale(fwd, rz)));
            let sway = self.next_rand_f32() * 2.0 * PI;

            let (pos, vel, glyph, color, max_age) = match fx {
                AmbientFx::MoneyRain => (
                    [base_p[0], base_p[1] - 42.0 - self.next_rand_f32() * 35.0, base_p[2]],
                    [(self.next_rand_f32() - 0.5) * 5.0, 14.0 + self.next_rand_f32() * 14.0, (self.next_rand_f32() - 0.5) * 3.0],
                    '$',
                    if i % 3 == 0 { Color::Rgb(245, 210, 75) } else { Color::Rgb(85, 230, 125) },
                    10.0 + self.next_rand_f32() * 6.0,
                ),
                AmbientFx::DiamondSnow => (
                    [base_p[0], base_p[1] - 40.0 - self.next_rand_f32() * 30.0, base_p[2]],
                    [(self.next_rand_f32() - 0.5) * 6.0, 9.0 + self.next_rand_f32() * 10.0, (self.next_rand_f32() - 0.5) * 4.0],
                    if i % 3 == 0 { '◆' } else { '*' },
                    if i % 2 == 0 { Color::Rgb(165, 240, 255) } else { Color::Rgb(245, 250, 255) },
                    10.0 + self.next_rand_f32() * 6.0,
                ),
                AmbientFx::EmberRise => (
                    [base_p[0], base_p[1] + 36.0 + self.next_rand_f32() * 26.0, base_p[2]],
                    [(self.next_rand_f32() - 0.5) * 8.0, -(16.0 + self.next_rand_f32() * 18.0), (self.next_rand_f32() - 0.5) * 4.0],
                    if i % 2 == 0 { '^' } else { '*' },
                    if i % 2 == 0 { Color::Rgb(255, 110, 45) } else { Color::Rgb(255, 215, 85) },
                    8.0 + self.next_rand_f32() * 5.0,
                ),
                AmbientFx::MidnightRain => (
                    [base_p[0], base_p[1] - 44.0 - self.next_rand_f32() * 32.0, base_p[2]],
                    [-7.0, 34.0 + self.next_rand_f32() * 18.0, 0.0],
                    '/',
                    Color::Rgb(120, 185, 255),
                    8.0 + self.next_rand_f32() * 5.0,
                ),
                AmbientFx::HeartFloat => (
                    [base_p[0], base_p[1] + 32.0 + self.next_rand_f32() * 26.0, base_p[2]],
                    [(self.next_rand_f32() - 0.5) * 5.0, -(9.0 + self.next_rand_f32() * 9.0), (self.next_rand_f32() - 0.5) * 3.0],
                    '♥',
                    if i % 2 == 0 { Color::Rgb(255, 115, 155) } else { Color::Rgb(255, 195, 145) },
                    10.0 + self.next_rand_f32() * 6.0,
                ),
                AmbientFx::StarDrift => (
                    [base_p[0], base_p[1] + ry_spread, base_p[2]],
                    [(self.next_rand_f32() - 0.5) * 4.0, (self.next_rand_f32() - 0.5) * 4.0, (self.next_rand_f32() - 0.5) * 4.0],
                    if i % 2 == 0 { '+' } else { '*' },
                    if i % 2 == 0 { Color::Rgb(140, 225, 255) } else { Color::Rgb(255, 245, 200) },
                    12.0 + self.next_rand_f32() * 6.0,
                ),
                AmbientFx::OceanBubbles => (
                    [base_p[0], base_p[1] + 34.0 + self.next_rand_f32() * 24.0, base_p[2]],
                    [(self.next_rand_f32() - 0.5) * 5.0, -(11.0 + self.next_rand_f32() * 9.0), (self.next_rand_f32() - 0.5) * 3.0],
                    if i % 3 == 0 { '~' } else { 'o' },
                    Color::Rgb(90, 220, 245),
                    10.0 + self.next_rand_f32() * 5.0,
                ),
                AmbientFx::SpeedSparks => (
                    [base_p[0], base_p[1] + ry_spread, base_p[2]],
                    v_scale(right, 34.0 + self.next_rand_f32() * 26.0),
                    '=',
                    if i % 2 == 0 { Color::Rgb(255, 210, 90) } else { Color::Rgb(95, 235, 255) },
                    6.0 + self.next_rand_f32() * 4.0,
                ),
                AmbientFx::MusicFloats => (
                    [base_p[0], base_p[1] + 30.0 + self.next_rand_f32() * 22.0, base_p[2]],
                    [(self.next_rand_f32() - 0.5) * 6.0, -(10.0 + self.next_rand_f32() * 8.0), (self.next_rand_f32() - 0.5) * 3.0],
                    '♪',
                    if i % 2 == 0 { Color::Rgb(105, 220, 250) } else { Color::Rgb(245, 205, 90) },
                    10.0 + self.next_rand_f32() * 5.0,
                ),
                AmbientFx::SkullAsh => (
                    [base_p[0], base_p[1] - 32.0 + ry_spread * 0.5, base_p[2]],
                    [(self.next_rand_f32() - 0.5) * 5.0, 5.0 + self.next_rand_f32() * 6.0, (self.next_rand_f32() - 0.5) * 3.0],
                    if i % 2 == 0 { 'x' } else { '·' },
                    Color::Rgb(195, 200, 215),
                    11.0 + self.next_rand_f32() * 5.0,
                ),
            };

            self.particles.push(Particle3D {
                pos,
                vel,
                age: 0.0,
                max_age,
                color,
                glyph: Some(glyph),
                sway,
            });
        }
    }

    pub fn tick(&mut self, dt: f32, pos: f64, bass: f32, playing: bool, lrc_lines: &[LrcLine]) {
        let dt = dt.clamp(0.001, 0.05);
        if self.lines.is_empty() || lrc_lines.is_empty() {
            return;
        }
        self.live_style = if self.built_hyper != 0 {
            let it = self.lines[self.cam_li.min(self.lines.len() - 1)].intensity;
            if it > 0.74 {
                CinemaStyle::Hyper
            } else if it < 0.30 {
                CinemaStyle::Drift
            } else {
                self.style
            }
        } else {
            self.style
        };
        if playing {
            self.prop_spin = (self.prop_spin + dt * (0.95 + bass * 0.75)) % (2.0 * PI * 100.0);
            self.handheld_t = (self.handheld_t + dt) % 10_000.0;
            let in_gap = self
                .hyper
                .as_ref()
                .is_some_and(|p| p.gaps.iter().any(|g| pos >= g.0 && pos <= g.1));
            // Instrumental breaks: the camera drifts/orbits faster around the stage
            let orbit_speed = if in_gap { 1.9 } else { 0.55 };
            self.orbit_phase = (self.orbit_phase + dt * orbit_speed) % (2.0 * PI * 100.0);
        }

        let lead_pos = pos + 0.04;
        let active_li = lrc_lines
            .iter()
            .rposition(|l| l.time_sec <= lead_pos)
            .unwrap_or(0)
            .min(self.lines.len() - 1);
        self.cur_li = active_li;

        // Advance active word-explosion shatter timer
        if let Some((_, ref mut age)) = self.exploding_line {
            *age += dt;
            if *age >= 0.44 {
                self.exploding_line = None;
            }
        }

        // Update active prop, TextFX, ambient telemetry & trigger explosions + 3D world ambients!
        let cur_prop = self.lines[active_li].prop;
        let cur_fx = self.lines[active_li].text_fx;
        let cur_amb = self.lines[active_li].ambient;
        self.active_prop = cur_prop;
        self.active_model_name = cur_prop
            .map(|p| p.label().to_string())
            .or_else(|| self.lines[active_li].custom_model.as_deref().map(crate::modelgen::pretty_name));
        self.active_fx = cur_fx;
        if cur_amb.is_some() {
            self.active_ambient = cur_amb;
        }

        if playing && self.last_active_li != Some(active_li) {
            if let Some(prev_li) = self.last_active_li {
                if prev_li < self.lines.len()
                    && active_li == prev_li + 1
                    && self.lines[active_li].canon == self.lines[prev_li].canon
                {
                    // Same line again: no new layout, but the camera re-punches into it
                    self.vel_zoom -= 1.8;
                    self.zoom_punch = self.zoom_punch.max(0.24);
                    self.zoom_blur = self.zoom_blur.max(0.55);
                    self.flare_t = self.flare_t.max(0.55);
                    self.beat_flash = self.beat_flash.max(0.36);
                    self.kick_shake(2.1);
                    self.glitch_amt = self.glitch_amt.max(0.65);
                }
                if prev_li < self.lines.len()
                    && active_li == prev_li + 1
                    && self.lines[active_li].canon != self.lines[prev_li].canon
                {
                    self.exploding_line = Some((self.lines[prev_li].canon, 0.0));
                    let strobe = self
                        .hyper
                        .as_ref()
                        .and_then(|p| p.look.as_ref())
                        .is_some_and(|l| l.strobe_drops);
                    if strobe && self.lines[active_li].section == Some(crate::hyper::Section::Drop) {
                        self.strobe_t = 0.36;
                    }
                    let nl = &self.lines[active_li];
                    if nl.plan_flash {
                        let k = 0.55 + nl.intensity;
                        self.beat_flash = self.beat_flash.max(k * match self.live_style {
                            CinemaStyle::Hyper => 0.55,
                            CinemaStyle::Whip90 => 0.42,
                            CinemaStyle::Drift => 0.18,
                        });
                    }
                    self.bg_punch = 1.0;
                    self.zoom_punch = self.zoom_punch.max(match self.live_style {
                        CinemaStyle::Hyper => 0.32,
                        CinemaStyle::Whip90 => 0.24,
                        CinemaStyle::Drift => 0.12,
                    });
                    self.zoom_blur = self.zoom_blur.max(match nl.move_kind {
                        MoveKind::Turn180_3D | MoveKind::Roll90_2D | MoveKind::DiveZoom3D => 0.88,
                        _ => 0.58,
                    });
                    self.flare_t = self.flare_t.max(0.72);
                    // Trigger a crisp 1-2 frame TikTok impact frame on hard transitions & drops!
                    if nl.section == Some(crate::hyper::Section::Drop)
                        || (nl.intensity > 0.72 && matches!(nl.move_kind, MoveKind::Turn180_3D | MoveKind::Roll90_2D | MoveKind::DiveZoom3D))
                    {
                        self.impact_t = self.impact_t.max(0.068);
                    }
                    let ec = self.lines[prev_li].center;
                    self.glitch_amt = self.glitch_amt.max(0.92);
                    self.vel_zoom -= match self.live_style {
                        CinemaStyle::Hyper => 1.7,
                        CinemaStyle::Whip90 => 1.25,
                        CinemaStyle::Drift => 0.55,
                    };
                    if self.shockwaves.len() < 6 {
                        self.shockwaves.push(Shockwave3D {
                            pos: ec,
                            age: 0.0,
                            max_age: 0.46,
                            max_r: 72.0,
                        });
                    }
                    // Burst 3D glowing spark shards off the exploding line!
                    for k in 0..20 {
                        if self.particles.len() >= MAX_GPU_PARTS {
                            self.particles.remove(0);
                        }
                        let a = self.next_rand_f32() * 2.0 * PI;
                        let elev = (self.next_rand_f32() - 0.5) * 1.4;
                        let spd = 35.0 + self.next_rand_f32() * 75.0;
                        let vx = a.cos() * elev.cos() * spd;
                        let vy = elev.sin() * spd;
                        let vz = a.sin() * elev.cos() * spd;
                        let max_age = 0.36 + self.next_rand_f32() * 0.36;
                        self.particles.push(Particle3D {
                            pos: ec,
                            vel: [vx, vy, vz],
                            age: 0.0,
                            max_age,
                            color: if k % 2 == 0 {
                                Color::Rgb(255, 215, 95)
                            } else {
                                Color::Rgb(115, 225, 255)
                            },
                            glyph: None,
                            sway: 0.0,
                        });
                    }
                }
            }
            // Spawn persistent 3D world-space environmental particles for the new lyric!
            if let Some(amb) = cur_amb {
                let wl = &self.lines[active_li];
                let (lr, _, lf) = basis_from_euler(wl.yaw, wl.pitch, wl.roll);
                let c_origin = wl.center;
                self.spawn_world_ambient(amb, c_origin, lr, lf);
            }
            self.last_active_li = Some(active_li);
        }

        // Update active mood cue from storyboard
        if let Some(sb) = &self.storyboard {
            if let Some(cue) = sb.cues.iter().rfind(|c| c.start_line <= active_li) {
                if cue.mood != self.active_mood || cue.variant != self.active_variant {
                    self.active_mood = cue.mood;
                    self.active_variant = cue.variant;
                    self.scene_cut_flash = 0.85;
                }
            }
        }
        self.scene_cut_flash = (self.scene_cut_flash - dt * 2.8).max(0.0);

        // Find active word (strictly >= start, never jumping ahead during silent pauses)
        let range = self.lines[active_li].word_range.clone();
        let active_local: Option<usize> = {
            let line_words = &self.words[range.clone()];
            // A refilling word is "active" again during its new take: the camera re-follows it
            let in_take = |w: &WorldWord| -> Option<f64> {
                w.reps.iter().filter(|r| pos >= r.0 && pos <= r.1 + 0.12).map(|r| r.0).fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b))))
            };
            line_words
                .iter()
                .enumerate()
                .filter(|(_, w)| !w.is_adlib)
                .filter_map(|(i, w)| in_take(w).map(|t| (i, t)))
                .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
                .map(|(i, _)| (i, &line_words[i]))
                .or_else(|| line_words
                .iter()
                .enumerate()
                .rev()
                .find(|(_, w)| !w.is_adlib && pos >= w.start && pos <= w.end + 0.12))
                .or_else(|| {
                    line_words
                        .iter()
                        .enumerate()
                        .rev()
                        .find(|(_, w)| pos >= w.start && pos <= w.end + 0.12)
                })
                .or_else(|| {
                    line_words
                        .iter()
                        .enumerate()
                        .rev()
                        .find(|(_, w)| !w.is_adlib && pos >= w.start)
                })
                .map(|(i, _)| i)
        };

        // Spawn punch-word / adlib 3D spark bursts
        if let Some(local_i) = active_local {
            let global_wi = range.start + local_i;
            if playing && self.last_triggered_word != Some(global_wi) {
                self.last_triggered_word = Some(global_wi);
                let (is_punch, is_adlib, lx, ly) = {
                    let aw = &self.words[global_wi];
                    (aw.punch, aw.is_adlib, aw.local_x, aw.local_y)
                };
                if is_punch || is_adlib {
                    let wl = &self.lines[active_li];
                    let (lr, ld, _) = basis_from_euler(wl.yaw, wl.pitch, wl.roll);
                    let wp = v_add(wl.center, v_add(v_scale(lr, lx), v_scale(ld, ly)));
                    self.glitch_amt = self.glitch_amt.max(if is_punch { 1.0 } else { 0.65 });
                    if is_punch {
                        // Velocity snap-zoom + anamorphic flare + crisp impact hit on punch word
                        let it = self.lines[active_li].intensity;
                        self.vel_zoom -= 1.15 * (0.55 + it);
                        self.zoom_punch = self.zoom_punch.max(0.20 + it * 0.14);
                        self.zoom_blur = self.zoom_blur.max(0.55);
                        self.flare_t = self.flare_t.max(0.95);
                        self.beat_flash = self.beat_flash.max(0.28 + it * 0.18);
                        self.kick_shake(1.7 + it * 1.4);
                        if it > 0.68 || self.live_style == CinemaStyle::Hyper {
                            self.impact_t = self.impact_t.max(0.052);
                        }
                    }
                    let count = if is_punch { 12 } else { 6 };
                    for _ in 0..count {
                        if self.particles.len() >= MAX_GPU_PARTS {
                            self.particles.remove(0);
                        }
                        let a = self.next_rand_f32() * 2.0 * PI;
                        let elev = (self.next_rand_f32() - 0.5) * 1.2;
                        let spd = 25.0 + self.next_rand_f32() * 55.0;
                        let max_age = 0.34 + self.next_rand_f32() * 0.36;
                        self.particles.push(Particle3D {
                            pos: wp,
                            vel: [a.cos() * elev.cos() * spd, elev.sin() * spd, a.sin() * elev.cos() * spd],
                            age: 0.0,
                            max_age,
                            color: if is_adlib || is_punch {
                                Color::Rgb(255, 215, 95)
                            } else {
                                Color::Rgb(110, 225, 255)
                            },
                            glyph: None,
                            sway: 0.0,
                        });
                    }
                    if is_punch && self.shockwaves.len() < 6 {
                        self.shockwaves.push(Shockwave3D {
                            pos: wp,
                            age: 0.0,
                            max_age: 0.45,
                            max_r: 58.0,
                        });
                    }
                }
            }
        }

        // Repeated word re-fills ("go go go"): every repeat hits like a new word
        if let Some(local_i) = active_local {
            let global_wi = range.start + local_i;
            let k = self.words[global_wi].reps.iter().rposition(|r| pos >= r.0).unwrap_or(0);
            if playing && k >= 1 && self.last_triggered_rep != Some((global_wi, k)) {
                self.last_triggered_rep = Some((global_wi, k));
                let (lx, ly) = (self.words[global_wi].local_x, self.words[global_wi].local_y);
                let wl = &self.lines[active_li];
                let (lr, ld, _) = basis_from_euler(wl.yaw, wl.pitch, wl.roll);
                let wp = v_add(wl.center, v_add(v_scale(lr, lx), v_scale(ld, ly)));
                self.vel_zoom -= 0.7;
                self.glitch_amt = self.glitch_amt.max(0.6);
                self.kick_shake(1.3);
                for _ in 0..8 {
                    if self.particles.len() >= MAX_GPU_PARTS {
                        self.particles.remove(0);
                    }
                    let a = self.next_rand_f32() * 2.0 * PI;
                    let spd = 30.0 + self.next_rand_f32() * 45.0;
                    let vz = (self.next_rand_f32() - 0.5) * 20.0;
                    let max_age = 0.30 + self.next_rand_f32() * 0.25;
                    self.particles.push(Particle3D {
                        pos: wp,
                        vel: [a.cos() * spd, a.sin() * spd * 0.7, vz],
                        age: 0.0,
                        max_age,
                        color: Color::Rgb(255, 225, 120),
                        glyph: None,
                        sway: 0.0,
                    });
                }
            }
        }

        // Fire a gold sparkle burst the exact millisecond an explicit 3D prop (e.g. Chanel Bag) pops in!
        if playing {
            if let Some(trig_t) = self.lines[active_li].prop_trigger_t {
                if pos >= trig_t && self.last_triggered_prop_li != Some(active_li) {
                    self.last_triggered_prop_li = Some(active_li);
                    let (cr, cd, cf) = basis_from_euler(self.cam_yaw, self.cam_pitch, self.cam_roll);
                    let (p_pos, _) = self.prop_slot(self.cam_pos, cr, cd, cf, 0.0, 0.0);
                    self.beat_flash = self.beat_flash.max(0.18);
                    for _ in 0..12 {
                        if self.particles.len() >= MAX_GPU_PARTS {
                            self.particles.remove(0);
                        }
                        let a = self.next_rand_f32() * 2.0 * PI;
                        let elev = (self.next_rand_f32() - 0.5) * 1.3;
                        let spd = 22.0 + self.next_rand_f32() * 48.0;
                        let max_age = 0.36 + self.next_rand_f32() * 0.32;
                        self.particles.push(Particle3D {
                            pos: p_pos,
                            vel: [a.cos() * elev.cos() * spd, elev.sin() * spd, a.sin() * elev.cos() * spd],
                            age: 0.0,
                            max_age,
                            color: Color::Rgb(255, 220, 95),
                            glyph: None,
                            sway: 0.0,
                        });
                    }
                }
            }
        }

        // Camera line: once the current line has finished singing, start moving to the
        // next line CAM_LEAD early so the whip lands as (not after) its first word hits.
        let cam_li = {
            let next = active_li + 1;
            if next < self.lines.len() && next < lrc_lines.len() {
                let cur_end = self.words[range.clone()]
                    .iter()
                    .map(|w| w.end)
                    .fold(f64::MIN, f64::max);
                if pos + self.lines[next].cam_lead >= lrc_lines[next].time_sec && pos >= cur_end - 0.02 {
                    next
                } else {
                    active_li
                }
            } else {
                active_li
            }
        };
        let cam_line_changed = cam_li != self.cam_li;
        self.cam_li = cam_li;

        // Compute mixed 2D + 3D camera target:
        // Follows the active word in ANY direction (left->right, top->down, diagonal, zig-zag),
        // low-passed so word-to-word pans glide instead of snapping.
        let wl = &self.lines[cam_li];
        let orbit_sway = match self.live_style {
            CinemaStyle::Drift => (self.orbit_phase * 1.1).sin() * 0.18,
            CinemaStyle::Hyper => (self.orbit_phase * 1.4).sin() * 0.12,
            CinemaStyle::Whip90 => (self.orbit_phase * 0.9).sin() * 0.11,
        };
        let follow = match wl.layout {
            LineLayout::CenterStack => 0.35f32,
            _ => CAM_FOLLOW,
        };
        let focus_word = if cam_li == active_li {
            active_local.map(|i| &self.words[range.start + i])
        } else {
            None
        }
        .or_else(|| {
            self.words[wl.word_range.clone()]
                .iter()
                .find(|w| !w.is_adlib)
                .or_else(|| self.words.get(wl.word_range.start))
        });
        let (tgt_pan_x, tgt_pan_y, mut tgt_zoom) = match focus_word {
            Some(aw) => {
                let z = if aw.punch {
                    wl.zoom * 1.05
                } else if aw.is_adlib {
                    wl.zoom * 1.02
                } else {
                    wl.zoom
                };
                (aw.local_x * follow, aw.local_y * follow, z)
            }
            None => (0.0, 0.0, wl.zoom),
        };
        if playing {
            tgt_zoom *= 1.0 + bass * match self.live_style {
                CinemaStyle::Hyper => 0.045,
                CinemaStyle::Whip90 => 0.03,
                CinemaStyle::Drift => 0.015,
            };
            // Slow procedural breathing: drifts in AND out (±7%), never parked zoomed-in
            tgt_zoom *= 1.0 + (self.orbit_phase * 0.45 + cam_li as f32 * 1.7).sin() * 0.07;
        }
        let pan_tau = match self.live_style {
            CinemaStyle::Hyper => 0.10,
            CinemaStyle::Whip90 => 0.13,
            CinemaStyle::Drift => 0.20,
        };
        let k_pan = 1.0 - (-dt / pan_tau).exp();
        if cam_line_changed || !self.initialized {
            // Pan is in line-local axes: snap it on line changes and let the big
            // line-to-line spring move carry the camera.
            self.pan_x = tgt_pan_x;
            self.pan_y = tgt_pan_y;
        } else {
            self.pan_x += (tgt_pan_x - self.pan_x) * k_pan;
            self.pan_y += (tgt_pan_y - self.pan_y) * k_pan;
        }
        if !self.initialized {
            self.smooth_zoom = tgt_zoom;
        }
        self.smooth_zoom += (tgt_zoom - self.smooth_zoom) * (1.0 - (-dt / 0.16).exp());
        // Build-ups creep the camera in (up to +30%) until the drop lands
        let (word_pan_x, word_pan_y, t_zoom) = (self.pan_x, self.pan_y, self.smooth_zoom * (1.0 + self.riser_p * self.riser_p * 0.2));

        // Follow the active word smoothly along the line's 2D plane + subtle 3D orbital parallax
        let (lr, ld, lf) = basis_from_euler(wl.yaw, wl.pitch, wl.roll);
        let t_pos = v_add(
            wl.cam_anchor,
            v_add(
                v_scale(lr, word_pan_x + orbit_sway * 10.0),
                v_add(v_scale(ld, word_pan_y), v_scale(lf, (self.orbit_phase * 0.7).cos() * 3.5)),
            ),
        );
        // Off-center TikTok framing: shift the camera so the text lands on its
        // rule-of-thirds spot (camera moves the opposite way of where text should sit).
        let fov_now = self.view_fov.max(0.3);
        self.frame_off_world = v_add(
            v_scale(lr, -wl.frame_x * self.view_sx_lim * 68.0 / fov_now),
            v_scale(ld, -wl.frame_y * self.view_sy_lim * 68.0 / fov_now),
        );
        let t_pos = v_add(t_pos, self.frame_off_world);
        let t_yaw = wl.yaw - orbit_sway * 0.14;
        let t_pitch = wl.pitch;
        let t_roll = wl.roll + wl.dutch + orbit_sway * 0.04;
        // Sleek widescreen cinema letterbox always framing the edit (tightens on cinematic/drop bars)
        let lb_target = if wl.bars || wl.section == Some(crate::hyper::Section::Drop) {
            1.0
        } else {
            0.52
        };
        self.letterbox += (lb_target - self.letterbox) * (1.0 - (-dt / 0.22).exp());
        let k_fx = 1.0 - (-dt / 0.30).exp();
        self.fx_rays += (if wl.rays { 1.0 } else { 0.0 } - self.fx_rays) * k_fx;
        let look_vhs = self.hyper.as_ref().filter(|_| self.built_hyper != 0).and_then(|p| p.look.as_ref()).is_some_and(|l| l.vhs);
        self.fx_vhs += (if wl.vhs || look_vhs { 1.0 } else { 0.0 } - self.fx_vhs) * k_fx;
        self.fx_mirror = wl.mirror;

        if !self.initialized {
            self.cam_pos = t_pos;
            self.cam_yaw = t_yaw;
            self.cam_pitch = t_pitch;
            self.cam_roll = t_roll;
            self.cam_zoom = t_zoom;
            self.vel_pos = [0.0; 3];
            self.vel_yaw = 0.0;
            self.vel_pitch = 0.0;
            self.vel_roll = 0.0;
            self.vel_zoom = 0.0;
            self.initialized = true;
            return;
        }

        // Critically/snappily damped 3D camera springs
        // Critically damped (d = 2*sqrt(k)): still fast whips, but no overshoot/wobble
        // past the target, so text settles instantly instead of swinging back and forth.
        let (ang_k, pos_k, zoom_k): (f32, f32, f32) = match self.live_style {
            CinemaStyle::Hyper => (86.0, 64.0, 52.0),
            CinemaStyle::Whip90 => (62.0, 46.0, 38.0),
            CinemaStyle::Drift => (22.0, 18.0, 18.0),
        };
        let snap = self.lines[cam_li].snap.clamp(0.5, 1.6);
        let (ang_k, pos_k, zoom_k) = (ang_k * snap, pos_k * snap, zoom_k * snap);
        let (ang_d, pos_d, zoom_d) = (2.0 * ang_k.sqrt(), 2.0 * pos_k.sqrt(), 2.0 * zoom_k.sqrt());

        for axis in 0..3 {
            let a = (t_pos[axis] - self.cam_pos[axis]) * pos_k - self.vel_pos[axis] * pos_d;
            self.vel_pos[axis] += a * dt;
            self.cam_pos[axis] += self.vel_pos[axis] * dt;
        }
        let ay = (t_yaw - self.cam_yaw) * ang_k - self.vel_yaw * ang_d;
        self.vel_yaw += ay * dt;
        self.cam_yaw += self.vel_yaw * dt;

        let ap = (t_pitch - self.cam_pitch) * ang_k - self.vel_pitch * ang_d;
        self.vel_pitch += ap * dt;
        self.cam_pitch += self.vel_pitch * dt;

        let ar = (t_roll - self.cam_roll) * ang_k - self.vel_roll * ang_d;
        self.vel_roll += ar * dt;
        self.cam_roll += self.vel_roll * dt;

        let az = (t_zoom - self.cam_zoom) * zoom_k - self.vel_zoom * zoom_d;
        self.vel_zoom += az * dt;
        self.cam_zoom = (self.cam_zoom + self.vel_zoom * dt).clamp(0.55, 2.8);

        // Hyper-Analyze beat grid: pulse the camera on every real beat, flash on downbeats
        let in_gap = self
            .hyper
            .as_ref()
            .is_some_and(|p| p.gaps.iter().any(|g| pos >= g.0 && pos <= g.1));
        let line_int = if in_gap { 0.85 } else { self.lines[cam_li].intensity };
        let shake_k = if in_gap { 1.4 } else { self.lines[cam_li].shake_k };
        // ── Hyper moments: build-ups, beat cut-outs, beat switches ──
        let (mut riser_p, mut in_cut, mut riser_end, mut cut_end, mut switch_now) = (0.0f32, false, false, false, false);
        if let Some(plan) = self.hyper.as_ref().filter(|_| self.built_hyper != 0) {
            for &(a, b) in &plan.risers {
                if pos >= a && pos < b {
                    riser_p = (((pos - a) / (b - a).max(0.1)) as f32).clamp(0.0, 1.0);
                }
                if self.last_pos < b && pos >= b && pos - b < 0.25 {
                    riser_end = true;
                }
            }
            for &(a, b) in &plan.cutouts {
                if pos >= a && pos < b {
                    in_cut = true;
                }
                if self.last_pos < b && pos >= b && pos - b < 0.25 {
                    cut_end = true;
                }
            }
            for &t in &plan.switches {
                if self.last_pos < t && pos >= t && pos - t < 0.25 {
                    switch_now = true;
                }
            }
        }
        self.last_pos = pos;
        self.riser_p = riser_p;
        self.cutout_amt += ((if in_cut { 1.0 } else { 0.0 }) - self.cutout_amt) * (1.0 - (-dt / if in_cut { 0.05 } else { 0.12 }).exp());
        self.switch_t = (self.switch_t - dt).max(0.0);
        if playing {
            if riser_p > 0.0 {
                // Build-up: creep in, rising jitter & glitch
                self.glitch_amt = self.glitch_amt.max(riser_p * 0.45);
                if self.next_rand_f32() < riser_p * 0.35 {
                    self.kick_shake(riser_p * 0.9);
                }
            }
            if riser_end || cut_end {
                // ...and the drop lands: brutal impact frame + velocity slam + flash!
                self.beat_flash = self.beat_flash.max(0.95);
                self.impact_t = self.impact_t.max(0.095);
                self.zoom_punch = 0.42;
                self.zoom_blur = 1.0;
                self.flare_t = 1.0;
                self.bg_punch = 1.0;
                self.glitch_amt = 1.0;
                self.vel_zoom -= 2.8;
                self.kick_shake(3.8);
                let c = self.lines[self.cam_li.min(self.lines.len() - 1)].center;
                if self.shockwaves.len() < 6 {
                    self.shockwaves.push(Shockwave3D { pos: c, age: 0.0, max_age: 0.6, max_r: 110.0 });
                }
                let strobe = self.hyper.as_ref().and_then(|p| p.look.as_ref()).is_some_and(|l| l.strobe_drops);
                if strobe {
                    self.strobe_t = 0.36;
                }
            }
            if switch_now {
                self.switch_t = 0.55;
                self.invert_t = 0.12;
                self.impact_t = self.impact_t.max(0.085);
                self.zoom_punch = self.zoom_punch.max(0.34);
                self.zoom_blur = 0.95;
                self.flare_t = 1.0;
                self.glitch_amt = 1.0;
                self.kick_shake(2.8);
            }
        }

        let mut beat_hit: Option<f32> = None;
        if let Some(plan) = self.hyper.as_ref().filter(|_| self.built_hyper != 0) {
            let next = plan.beats.partition_point(|&b| b <= pos);
            if next > self.last_beat && next - self.last_beat <= 2 && playing {
                let bi = next - 1;
                let downbeat = bi % 4 == plan.downbeat_offset % 4;
                beat_hit = Some(if downbeat { 1.6 } else { 1.0 });
                let style_k = match self.live_style {
                    CinemaStyle::Hyper => 1.0,
                    CinemaStyle::Whip90 => 0.75,
                    CinemaStyle::Drift => 0.4,
                };
                self.vel_zoom -= (0.28 + line_int * 0.65) * style_k * if downbeat { 1.55 } else { 1.0 };
                self.zoom_punch = self.zoom_punch.max((0.10 + line_int * 0.14) * style_k * if downbeat { 1.45 } else { 1.0 });
                self.zoom_blur = self.zoom_blur.max((0.20 + line_int * 0.35) * style_k * if downbeat { 1.4 } else { 0.85 });
                if downbeat && line_int > 0.50 {
                    self.beat_flash = self.beat_flash.max(0.16 + (line_int - 0.50) * 0.45);
                    self.bg_punch = self.bg_punch.max(0.65 * line_int);
                    self.flare_t = self.flare_t.max(0.55 * line_int);
                }
            }
            self.last_beat = next;
        }
        let style_shake = match self.live_style {
            CinemaStyle::Hyper => 1.6,
            CinemaStyle::Whip90 => 1.35,
            CinemaStyle::Drift => 0.85,
        };
        self.kick_cooldown = (self.kick_cooldown - dt).max(0.0);
        let invert_look = self.hyper.as_ref().and_then(|p| p.look.as_ref()).is_some_and(|l| l.invert_downbeats);
        if beat_hit.is_some_and(|m| m > 1.2) && invert_look && line_int > 0.62 {
            self.invert_t = 0.08;
        }
        self.strobe_t = (self.strobe_t - dt).max(0.0);
        self.invert_t = (self.invert_t - dt).max(0.0);
        if let Some(mult) = beat_hit.filter(|_| self.cutout_amt < 0.5) {
            // Real beat grid: shake on EVERY beat, harder on downbeats & hype lines
            self.kick_shake(style_shake * (0.7 + 1.8 * line_int) * shake_k * mult * (1.0 + self.riser_p));
        }
        if self.cutout_amt > 0.5 {
            // Beat cut-out: the frame freezes — kill the shake and hold still
            self.shake_x *= 0.5;
            self.shake_y *= 0.5;
            self.shake_rot *= 0.5;
        }

        // Bass kick camera shake + shockwaves
        self.shake_phase += dt * 42.0;
        let bass_jump = (bass - self.last_bass).max(0.0);
        self.last_bass = bass;
        let in_cutout = self.cutout_amt > 0.5;
        if playing && !in_cutout && (bass > 0.40 || bass_jump > 0.10) {
            // Continuous 808 rumble: the louder the bass, the harder the frame vibrates
            let amp = match self.live_style {
                CinemaStyle::Hyper => 2.1,
                CinemaStyle::Whip90 => 1.6,
                CinemaStyle::Drift => 0.9,
            } * (bass * bass * 1.3 + bass_jump * 2.6)
                * (0.6 + line_int);
            self.shake_x += self.shake_phase.sin() * amp;
            self.shake_y += (self.shake_phase * 1.37).cos() * amp;
            self.shake_rot += (self.shake_phase * 0.73).sin() * amp * 0.012;
            // Every bass hit is a hard shove + a velocity zoom punch (on top of the beat-grid hits)
            if bass_jump > 0.10 && self.kick_cooldown <= 0.0 {
                self.kick_cooldown = 0.085;
                self.kick_shake(style_shake * (1.4 + bass_jump * 9.5).min(4.8));
                self.vel_zoom -= (bass_jump * 5.5).min(1.8);
                self.zoom_punch = self.zoom_punch.max((bass_jump * 1.15).min(0.28));
                self.zoom_blur = self.zoom_blur.max((bass_jump * 2.4).min(0.75));
                self.flare_t = self.flare_t.max((bass_jump * 2.6).min(0.85));
            }
            if bass_jump > 0.15 {
                if self.live_style == CinemaStyle::Hyper || bass_jump > 0.21 {
                    self.beat_flash = self.beat_flash.max(0.32);
                }
                if bass_jump > 0.22 && (self.live_style != CinemaStyle::Drift || line_int > 0.65) {
                    self.impact_t = self.impact_t.max(0.048);
                }
                self.glitch_amt = self.glitch_amt.max((bass_jump * 3.8).min(1.0));
                if self.shockwaves.len() < 6 {
                    let c = self.lines[cam_li].center;
                    self.shockwaves.push(Shockwave3D {
                        pos: c,
                        age: 0.0,
                        max_age: 0.44,
                        max_r: 62.0 + bass * 35.0,
                    });
                }
            }
        }
        let shake_decay = (-dt * 16.0).exp();
        // Cap: violent on the bass, but still snaps back within ~0.18s
        self.shake_x = self.shake_x.clamp(-8.5, 8.5);
        self.shake_y = self.shake_y.clamp(-6.8, 6.8);
        self.shake_rot = self.shake_rot.clamp(-0.12, 0.12);
        self.shake_x *= shake_decay;
        self.shake_y *= shake_decay;
        self.shake_rot *= shake_decay;
        self.glitch_amt = (self.glitch_amt - dt * 5.2).max(0.0);
        self.beat_flash = (self.beat_flash - dt * 6.5).max(0.0);
        self.bg_punch *= (-dt * 5.5).exp();
        self.impact_t = (self.impact_t - dt).max(0.0);
        self.zoom_punch *= (-dt * 11.5).exp();
        self.zoom_blur *= (-dt * 9.5).exp();
        self.flare_t *= (-dt * 7.5).exp();

        // Advance shockwaves & 3D world-space particles (both explosion sparks & persistent ambients!)
        for sw in &mut self.shockwaves {
            sw.age += dt;
        }
        self.shockwaves.retain(|sw| sw.age < sw.max_age);

        let spark_drag = (-dt * 3.2).exp();
        for pt in &mut self.particles {
            pt.age += dt;
            if pt.glyph.is_some() {
                // Persistent 3D world-space environmental particles (money, snow, rain, embers, hearts)
                let flutter = (pt.age * 2.4 + pt.sway).sin() * 3.2;
                pt.pos[0] += (pt.vel[0] + flutter) * dt;
                pt.pos[1] += pt.vel[1] * dt;
                pt.pos[2] += pt.vel[2] * dt;
            } else {
                // Explosion spark shards with air drag
                pt.pos[0] += pt.vel[0] * dt;
                pt.pos[1] += pt.vel[1] * dt;
                pt.pos[2] += pt.vel[2] * dt;
                pt.vel[0] *= spark_drag;
                pt.vel[1] *= spark_drag;
                pt.vel[2] *= spark_drag;
            }
        }
        self.particles.retain(|pt| pt.age < pt.max_age);
    }

    /// Screen-anchored side slot for the 3D model: a fixed spot on the left/right of the
    /// frame (it never chases the lyric). Returns (world center, world size).
    /// World position + size for the 3D model at its fitted on-screen spot (screen-anchored,
    /// so it never chases the lyric). `slide` pushes it out toward the nearest screen edge.
    fn prop_slot(&self, cam_pos: [f32; 3], right: [f32; 3], down: [f32; 3], fwd: [f32; 3], slide: f32, bob: f32) -> ([f32; 3], f32) {
        const D: f32 = 60.0;
        let fov = self.view_fov.max(0.3);
        let px_to_world = D / (fov * self.view_half_min.max(1.0));
        let [mut x, mut y, half] = self.prop_fit_smooth;
        // Slide in from whichever edge is closest
        if x.abs() >= y.abs() * 1.6 {
            x += x.signum() * slide * self.view_half_min * 1.2;
        } else {
            y += if y == 0.0 { 1.0 } else { y.signum() } * slide * self.view_half_min * 1.2;
        }
        y += bob * self.view_half_min;
        let c = v_add(
            cam_pos,
            v_add(v_scale(fwd, D), v_add(v_scale(right, x * px_to_world), v_scale(down, y * px_to_world))),
        );
        // Model meshes span about ±1 (±1.4 when spinning): keep them inside the free box
        (c, half.max(6.0) * px_to_world * 0.72)
    }

    /// Hyper plan for the line on screen: (section label, director's note)
    pub fn hyper_now(&self) -> Option<(&'static str, &str)> {
        let plan = self.hyper.as_ref().filter(|_| self.built_hyper != 0)?;
        let p = plan.lines.get(self.last_active_li.unwrap_or(0))?;
        Some((p.section.label(), p.note.as_str()))
    }

    pub fn angle_degrees(&self) -> i32 {
        (self.cam_yaw.to_degrees().rem_euclid(360.0).round() as i32) % 360
    }

    pub fn gpu_label(&self) -> String {
        if let Some(gpu) = &self.gpu {
            gpu.short_label()
        } else if self.gpu_tried {
            "No GPU (see `pear-music gpu-info`)".into()
        } else {
            "3D WGSL".into()
        }
    }

    /// Renders the full 3D Cinema scene on the GPU via `src/cinema.wgsl`.
    pub fn render(
        &mut self,
        f: &mut Frame,
        t: &Theme,
        fx: &Effects,
        pos: f64,
        bass: f32,
        phase: f32,
        area: Rect,
    ) {
        if area.width < 12 || area.height < 6 {
            return;
        }
        let Some(uniforms) =
            self.prepare_scene(t, fx, pos, bass, phase, area.width as usize, area.height as usize)
        else {
            return;
        };
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.dispatch_to_frame(
                &uniforms,
                &self.gpu_words,
                &self.gpu_glyphs,
                &self.gpu_shocks,
                &self.gpu_parts,
                &self.gpu_edges,
                f,
                area,
            );
        }
    }

    /// Runs the camera / choreography for one frame and fills the GPU scene lists
    /// (words, particles, edges, shockwaves) for a `cols`×`rows` cell grid, where every
    /// cell is 2×4 square "pixels". Returns the shader uniforms, or `None` when there's
    /// nothing to draw (no GPU, no lyrics).
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_scene(
        &mut self,
        t: &Theme,
        fx: &Effects,
        pos: f64,
        bass: f32,
        phase: f32,
        cols: usize,
        rows: usize,
    ) -> Option<GpuUniforms> {
        // Hyper look: the song's own palette
        let look = self
            .hyper
            .as_ref()
            .filter(|_| self.built_hyper != 0)
            .and_then(|p| p.look.clone());
        let look_theme;
        let t: &Theme = match &look {
            Some(l) => {
                let c = |v: [u8; 3]| Color::Rgb(v[0], v[1], v[2]);
                look_theme = Theme { accent: c(l.accent), gold: c(l.gold), bright: c(l.bright), ..*t };
                &look_theme
            }
            None => t,
        };
        let retry_due = self
            .gpu_retry_at
            .is_some_and(|t0| std::time::Instant::now() >= t0);
        if !self.gpu_tried || (self.gpu.is_none() && retry_due) {
            self.gpu_tried = true;
            match CinemaGpu::init_detailed() {
                Ok(g) => {
                    self.gpu = Some(g);
                    self.gpu_error = None;
                    self.gpu_retry_at = None;
                }
                Err(e) => {
                    self.gpu_error = Some(e);
                    self.gpu_retry_at =
                        Some(std::time::Instant::now() + std::time::Duration::from_secs(5));
                }
            }
        }
        if self.lines.is_empty() {
            return None;
        }

        let pw = (cols * 2) as f32;
        let ph = (rows * 4) as f32;
        let cx = pw * 0.5;
        let cy = ph * 0.5;
        let half_min = pw.min(ph) * 0.5;

        // Smooth handheld After Effects camera wiggle float + hard bass shake
        let hh_x = (self.handheld_t * 1.15).sin() * 0.85 + (self.handheld_t * 2.43).cos() * 0.45;
        let hh_y = (self.handheld_t * 0.91).cos() * 0.75 + (self.handheld_t * 2.11).sin() * 0.40;
        let hh_r = (self.handheld_t * 0.77).sin() * 0.014;

        let cam_yaw = self.cam_yaw;
        let cam_pitch = self.cam_pitch;
        let cam_roll = self.cam_roll + self.shake_rot + hh_r;
        let (cam_right, cam_down, cam_fwd) = basis_from_euler(cam_yaw, cam_pitch, cam_roll);
        let cam_pos = v_add(
            self.cam_pos,
            v_add(v_scale(cam_right, self.shake_x + hh_x), v_scale(cam_down, self.shake_y + hh_y)),
        );

        let active_li = self
            .words
            .iter()
            .rposition(|w| !w.is_adlib && pos >= w.start)
            .or_else(|| self.words.iter().rposition(|w| pos >= w.start))
            .map(|i| self.words[i].line_idx)
            .unwrap_or(0)
            .min(self.lines.len().saturating_sub(1));
        // The lyric line actually being sung (a repeated line shares its words with `active_li`)
        let true_li = if self.lines.get(self.cur_li).is_some_and(|l| l.canon == active_li) {
            self.cur_li
        } else {
            active_li
        };

        // Roll-aware window auto-fit from the camera line's STABLE framing extents,
        // low-passed so the zoom glides between lines instead of snapping every word.
        let wl_fit = &self.lines[self.cam_li.min(self.lines.len() - 1)];
        let (req_w, req_h) = (wl_fit.fit_w, wl_fit.fit_h);
        // Account for 90° camera rolls rotating wide words onto the vertical axis
        let rel_roll = (wl_fit.roll - cam_roll).abs();
        let (sr_f, cr_f) = (rel_roll.sin().abs(), rel_roll.cos().abs());
        let eff_hw = (req_w * cr_f + req_h * sr_f).max(24.0);
        let eff_hh = (req_w * sr_f + req_h * cr_f).max(16.0);

        let sx_lim = (pw * 0.5 / half_min).max(0.8);
        let sy_lim = (ph * 0.5 / half_min).max(0.8);
        let stage_d = 68.0f32;
        // Leave room for the off-center framing spot and letterbox bars
        // Looser framing: the active word fills ~55% of the frame instead of ~75%,
        // leaving room for the zoom-ins (beats, build-ups, punches) to actually read as zooms
        let mut avail_x = (0.90 - wl_fit.frame_x.abs()).min(0.56);
        if wl_fit.prop.is_some() || wl_fit.custom_model.is_some() {
            avail_x = avail_x.min(0.52 - wl_fit.prop_side * wl_fit.frame_x).max(0.30);
        }
        let avail_y = (0.88 - wl_fit.frame_y.abs() - self.letterbox * 0.22).clamp(0.32, 0.52);
        let fit_x = (sx_lim * avail_x * stage_d) / eff_hw;
        let fit_y = (sy_lim * avail_y * stage_d) / eff_hh;
        self.view_sx_lim = sx_lim;
        self.view_sy_lim = sy_lim;
        let target_fit = fit_x.min(fit_y).clamp(0.58, 1.55);
        self.view_half_min = half_min;
        let now = std::time::Instant::now();
        let rdt = self
            .last_render
            .map(|t0| now.duration_since(t0).as_secs_f32())
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        self.last_render = Some(now);
        if self.fit_fov <= 0.0 || rdt >= 1.0 {
            self.fit_fov = target_fit;
        } else {
            // Zooming OUT (text got bigger) must be quick so nothing clips; zooming in can ease.
            let tau = if target_fit < self.fit_fov { 0.07 } else { 0.18 };
            self.fit_fov += (target_fit - self.fit_fov) * (1.0 - (-rdt / tau).exp());
        }
        // Exponential velocity zoom slam directly into the 3D FOV so beats punch hard!
        let fov_scale = (self.fit_fov * self.cam_zoom * (1.0 + self.zoom_punch * 0.65)).clamp(0.52, 2.15);
        self.view_fov = fov_scale;

        let motion = (self.vel_yaw.abs() * 0.42
            + self.vel_roll.abs() * 0.55
            + (self.vel_pos[0].hypot(self.vel_pos[1]).hypot(self.vel_pos[2]) * 0.008)
            + self.vel_zoom.abs() * 0.65
            + bass * 0.45
            + self.riser_p * 1.1)
            .min(1.8);
        let glitch_px = if self.glitch_amt > 0.12 {
            (self.glitch_amt * 2.6).min(3.5)
        } else {
            0.0
        };

        // 1. Project 3D Shockwaves
        self.gpu_shocks.clear();
        for sw in self.shockwaves.iter().take(MAX_GPU_SHOCKS) {
            let progress = (sw.age / sw.max_age).clamp(0.0, 1.0);
            let r_world = sw.max_r * (1.0 - (1.0 - progress).powi(2));
            if let Some((scx, scy, z)) = project_3d(
                sw.pos, cam_pos, cam_right, cam_down, cam_fwd, fov_scale, cx, cy, half_min,
            ) {
                let r_scr = (r_world * fov_scale * half_min) / z;
                if r_scr >= 2.0 {
                    self.gpu_shocks.push(GpuShockwave {
                        scx,
                        scy,
                        r_scr,
                        progress,
                    });
                }
            }
        }

        // 2. Project 3D World-Space Particles (both explosion sparks AND persistent ASCII ambients!)
        self.gpu_parts.clear();
        for pt in self.particles.iter() {
            if self.gpu_parts.len() >= MAX_GPU_PARTS {
                break;
            }
            if let Some((sx, sy, z)) = project_3d(
                pt.pos, cam_pos, cam_right, cam_down, cam_fwd, fov_scale, cx, cy, half_min,
            ) {
                if sx < -4.0 || sx > pw + 4.0 || sy < -4.0 || sy > ph + 4.0 {
                    continue;
                }
                let life = (1.0 - pt.age / pt.max_age).clamp(0.0, 1.0);
                let depth_fade = (1.0 - ((z - 25.0) / 140.0).clamp(0.0, 0.72)) as f64;
                let col = mix(t.bg, pt.color, (life as f64).min(1.0) * depth_fade);
                self.gpu_parts.push(GpuParticle {
                    sx,
                    sy,
                    life,
                    color_rgb: color_to_u32(col),
                    glyph: pt.glyph.map(|c| c as u32).unwrap_or(0),
                    depth: z,
                    _pad0: 0,
                    _pad1: 0,
                });
            }
        }

        // 3. Project the 3D Spinning Wireframe Prop (appears ON THE TRIGGER WORD off to the side!)
        //    + 3D Tunnel Warp Rings on fly-throughs + Bass Stage Laser Sweeps!
        let prop_kind = self.lines[true_li].prop;
        let prop_trigger_t = self.lines[true_li].prop_trigger_t;
        let custom = self.lines[true_li].custom_model.clone();
        let has_model = prop_kind.is_some() || custom.is_some();
        let key = match (prop_kind, &custom) {
            (Some(k), _) => format!("b:{k:?}"),
            (None, Some(n)) => format!("c:{n}"),
            _ => String::new(),
        };
        if !key.is_empty() && key != self.prop_cache_name {
            self.prop_edges_cache = (
                prop_kind,
                match (prop_kind, &custom) {
                    (Some(k), _) => build_prop_edges(k),
                    (None, Some(n)) => self.custom_meshes.get(n).cloned().unwrap_or_default(),
                    _ => Vec::new(),
                },
            );
            self.prop_cache_name = key;
        }

        self.gpu_edges.clear();
        {
            let wl = &self.lines[true_li];
            let (lr, ld, lf) = (cam_right, cam_down, cam_fwd);

            // A model only exists on the line that names it: it waits for the exact word,
            // slides in from the screen edge with an elastic overshoot, and slides back out
            // as soon as the camera leaves for the next line.
            let leaving = self.cam_li != true_li;
            let (show_prop, pop_scale) = match (has_model, prop_trigger_t) {
                (true, Some(trig_t)) if pos >= trig_t && !leaving => {
                    let u = ((pos - trig_t) / 0.28).clamp(0.0, 1.0) as f32;
                    let inv = 1.0 - u;
                    let elastic = 1.0 - inv * inv * inv + (u * PI).sin() * inv * 0.30;
                    (true, elastic.clamp(0.10, 1.25))
                }
                _ => (false, 0.0f32),
            };

            if show_prop {
                // ── Find where the model FITS: the biggest empty box on screen that doesn't
                // touch this line's lyrics (all of them, sung or not) or the letterbox bars.
                let (tl_r, tl_d, _) = {
                    let cl = &self.lines[active_li];
                    basis_from_euler(cl.yaw, cl.pitch, cl.roll)
                };
                let line_center = self.lines[active_li].center;
                let (mut bx0, mut bx1, mut by0, mut by1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
                for w in self.words.iter().filter(|w| w.line_idx == active_li && w.px_w > 0.0) {
                    let wc = v_add(line_center, v_add(v_scale(tl_r, w.local_x), v_scale(tl_d, w.local_y)));
                    let (hw, hh) = (w.px_w * 0.5 * w.scale + 3.0, 3.5 * w.scale + 3.0);
                    for (sx_c, sy_c) in [(-hw, -hh), (hw, -hh), (-hw, hh), (hw, hh)] {
                        let c = v_add(wc, v_add(v_scale(tl_r, sx_c), v_scale(tl_d, sy_c)));
                        if let Some((x, y, _)) = project_3d(c, cam_pos, cam_right, cam_down, cam_fwd, fov_scale, cx, cy, half_min) {
                            bx0 = bx0.min(x - cx);
                            bx1 = bx1.max(x - cx);
                            by0 = by0.min(y - cy);
                            by1 = by1.max(y - cy);
                        }
                    }
                }
                let have_text = bx0 < bx1;
                let margin = 6.0;
                let bar = self.letterbox * ph * 0.11;
                let (hw_s, hh_s) = (pw * 0.5 - 3.0, ph * 0.5 - 3.0 - bar);
                let max_half = (ph * 0.5 * 0.40).min(pw * 0.5 * 0.30);
                let fit_at = |x: f32, y: f32| -> f32 {
                    let edge = (hw_s - x.abs()).min(hh_s - y.abs());
                    let text = if have_text {
                        let (rx, ry) = ((bx0 + bx1) * 0.5, (by0 + by1) * 0.5);
                        let (rw, rh) = ((bx1 - bx0) * 0.5 + margin, (by1 - by0) * 0.5 + margin);
                        ((x - rx).abs() - rw).max((y - ry).abs() - rh)
                    } else {
                        f32::MAX
                    };
                    edge.min(text).min(max_half)
                };
                let mut best = ([0.0f32, 0.0], f32::MIN, f32::MIN);
                let prev = self.prop_fit.filter(|p| p.0 == true_li).map(|p| p.1);
                for gx in -8..=8 {
                    for gy in -6..=6 {
                        let (x, y) = (gx as f32 / 8.0 * hw_s * 0.92, gy as f32 / 6.0 * hh_s * 0.9);
                        let s = fit_at(x, y);
                        // Prefer big boxes, a little toward the model's planned side, and
                        // staying put if we already had a spot
                        let mut score = s + x * wl.prop_side * 0.02;
                        if let Some(p) = prev {
                            score -= ((x - p[0]).hypot(y - p[1])) * 0.05;
                        }
                        if score > best.2 {
                            best = ([x, y], s, score);
                        }
                    }
                }
                let target = match prev {
                    // Keep the current spot while it still fits reasonably well
                    Some(p) if fit_at(p[0], p[1]) >= best.1 * 0.75 && fit_at(p[0], p[1]) > 10.0 => {
                        [p[0], p[1], fit_at(p[0], p[1]).max(10.0)]
                    }
                    _ => [best.0[0], best.0[1], best.1.max(10.0)],
                };
                let fresh = self.prop_fit.map(|p| p.0) != Some(true_li);
                self.prop_fit = Some((true_li, target));
                if fresh {
                    self.prop_fit_smooth = target;
                } else {
                    for k in 0..3 {
                        self.prop_fit_smooth[k] += (target[k] - self.prop_fit_smooth[k]) * 0.12;
                    }
                }

                let slide = (1.0 - pop_scale.min(1.0)).max(0.0);
                let bob = (phase * 1.3).sin() * 0.015;
                let (prop_center, size) =
                    self.prop_slot(cam_pos, cam_right, cam_down, cam_fwd, slide, bob);
                let prop_scale = size * pop_scale.max(0.35) * (1.0 + bass * 0.06);
                let (sy, cy_s) = self.prop_spin.sin_cos();
                let (sx, cx_s) = (0.26 + (self.prop_spin * 0.5).sin() * 0.18).sin_cos();

                let base_c = mix(t.bg, t.accent, 0.78);
                let hi_c = mix(t.gold, t.bright, 0.40 + bass as f64 * 0.45);
                let base_u32 = color_to_u32(base_c);
                let hi_u32 = color_to_u32(hi_c);

                for ed in self.prop_edges_cache.1.iter().take(MAX_GPU_EDGES.saturating_sub(24)) {
                    let xform = |p: [f32; 3]| -> [f32; 3] {
                        let x1 = p[0] * cy_s + p[2] * sy;
                        let z1 = -p[0] * sy + p[2] * cy_s;
                        let y2 = p[1] * cx_s - z1 * sx;
                        let z2 = p[1] * sx + z1 * cx_s;
                        v_add(
                            prop_center,
                            v_add(
                                v_scale(lr, x1 * prop_scale),
                                v_add(v_scale(ld, y2 * prop_scale), v_scale(lf, z2 * prop_scale)),
                            ),
                        )
                    };
                    let wa = xform(ed.a);
                    let wb = xform(ed.b);
                    let (Some((ax, ay, za)), Some((bx, by, zb))) = (
                        project_3d(wa, cam_pos, cam_right, cam_down, cam_fwd, fov_scale, cx, cy, half_min),
                        project_3d(wb, cam_pos, cam_right, cam_down, cam_fwd, fov_scale, cx, cy, half_min),
                    ) else {
                        continue;
                    };
                    let thick = if ed.highlight { 1.25 } else { 0.95 };
                    let min_x = ax.min(bx) - thick - 1.0;
                    let max_x = ax.max(bx) + thick + 1.0;
                    let min_y = ay.min(by) - thick - 1.0;
                    let max_y = ay.max(by) + thick + 1.0;
                    if max_x < 0.0 || min_x > pw || max_y < 0.0 || min_y > ph {
                        continue;
                    }
                    self.gpu_edges.push(GpuEdge {
                        ax,
                        ay,
                        bx,
                        by,
                        min_x: min_x.max(0.0),
                        max_x: max_x.min(pw),
                        min_y: min_y.max(0.0),
                        max_y: max_y.min(ph),
                        depth: (za + zb) * 0.5,
                        thick,
                        color_rgb: if ed.highlight { hi_u32 } else { base_u32 },
                        flags: if ed.highlight { 1 } else { 0 },
                    });
                }
            }

            // Extra VFX A: 3D Octagonal Tunnel Warp Portal rushing past during DiveZoom3D transitions!
            if wl.move_kind == MoveKind::DiveZoom3D && self.exploding_line.is_some() {
                let ring_c = color_to_u32(mix(t.accent, t.bright, 0.45));
                let segs = 8usize;
                for ring_i in 0..2 {
                    let ring_z = 24.0 + ring_i as f32 * 22.0;
                    let ring_r = 46.0 + ring_i as f32 * 14.0;
                    let rc = v_add(cam_pos, v_scale(cam_fwd, ring_z));
                    let spin_r = phase * 0.8 + ring_i as f32 * 0.4;
                    for s in 0..segs {
                        if self.gpu_edges.len() >= MAX_GPU_EDGES {
                            break;
                        }
                        let a0 = (s as f32 / segs as f32) * 2.0 * PI + spin_r;
                        let a1 = ((s + 1) as f32 / segs as f32) * 2.0 * PI + spin_r;
                        let pa = v_add(rc, v_add(v_scale(cam_right, a0.cos() * ring_r), v_scale(cam_down, a0.sin() * ring_r)));
                        let pb = v_add(rc, v_add(v_scale(cam_right, a1.cos() * ring_r), v_scale(cam_down, a1.sin() * ring_r)));
                        if let (Some((ax, ay, za)), Some((bx, by, zb))) = (
                            project_3d(pa, cam_pos, cam_right, cam_down, cam_fwd, fov_scale, cx, cy, half_min),
                            project_3d(pb, cam_pos, cam_right, cam_down, cam_fwd, fov_scale, cx, cy, half_min),
                        ) {
                            self.gpu_edges.push(GpuEdge {
                                ax,
                                ay,
                                bx,
                                by,
                                min_x: (ax.min(bx) - 2.0).max(0.0),
                                max_x: (ax.max(bx) + 2.0).min(pw),
                                min_y: (ay.min(by) - 2.0).max(0.0),
                                max_y: (ay.max(by) + 2.0).min(ph),
                                depth: (za + zb) * 0.5,
                                thick: 1.0,
                                color_rgb: ring_c,
                                flags: 0,
                            });
                        }
                    }
                }
            }

            // Rare outer-edge framing laser beams ONLY on massive beat drops (never cutting across the middle!)
            if bass > 0.86 && self.glitch_amt > 0.72 && self.gpu_edges.len() + 2 <= MAX_GPU_EDGES {
                let laser_c = color_to_u32(mix(t.accent, t.gold, 0.5));
                let sweep = ((phase * 2.0).sin() * 0.5 + 0.5) * (pw * 0.14);
                for side in [-1.0f32, 1.0] {
                    let ax = if side < 0.0 { 0.0 } else { pw };
                    let ay = 0.0;
                    let bx = if side < 0.0 { sweep } else { pw - sweep };
                    let by = ph;
                    self.gpu_edges.push(GpuEdge {
                        ax,
                        ay,
                        bx,
                        by,
                        min_x: (ax.min(bx) - 2.0).max(0.0),
                        max_x: (ax.max(bx) + 2.0).min(pw),
                        min_y: 0.0,
                        max_y: ph,
                        depth: 200.0,
                        thick: 0.80,
                        color_rgb: laser_c,
                        flags: 0,
                    });
                }
            }
        }

        // 4. Build 3D Ray-Plane Words (with fly-in choreography, GPU explosions & TextFX!)
        self.gpu_words.clear();
        self.gpu_glyphs.clear();
        self.gpu_chars.clear();
        let mut char_cursor: u32 = 0;

        for word in &self.words {
            if self.gpu_words.len() >= MAX_GPU_WORDS {
                break;
            }
            if word.px_w <= 0.0 {
                continue;
            }
            let is_active_line = word.line_idx == active_li;
            // Any adlib from another line that is currently playing/echoing follows the 3D camera
            // across 180°/360° turns so overlapping adlibs NEVER vanish when the next lyric starts!
            let is_camera_adlib = word.is_adlib
                && !is_active_line
                && pos >= word.start
                && pos <= word.end + 0.50;

            let exploding_t = if is_camera_adlib {
                0.0
            } else {
                match self.exploding_line {
                    Some((eli, age)) if word.line_idx == eli => (age / 0.44).clamp(0.01, 1.0),
                    _ => 0.0,
                }
            };
            let is_exploding = exploding_t > 0.001;

            if !is_exploding && !is_camera_adlib {
                if !is_active_line {
                    continue;
                }
                if pos < word.start {
                    // Strictly wait until audio says the word — ZERO pre-lighting!
                    continue;
                }
            }

            let Some(wl) = self.lines.get(word.line_idx) else {
                continue;
            };
            // Which repeat of this word we're on ("go go go" = one word, three fills)
            let k_rep = word.reps.iter().rposition(|r| pos >= r.0).unwrap_or(0);
            let (rep_s, rep_e) = word.reps.get(k_rep).copied().unwrap_or((word.start, word.end));
            let is_singing = !is_exploding && pos >= rep_s && pos < rep_e;
            // Its phrase started over but this word's new take hasn't come yet: show it EMPTY
            let is_blank = !is_exploding
                && word.reps.get(k_rep + 1).is_some()
                && word.blank_from.get(k_rep + 1).is_some_and(|&b| pos >= b);
            let is_sung = is_exploding || pos >= word.end;
            let afterglow = if is_sung && !is_exploding {
                (1.0 - (pos - word.end) / 0.36).clamp(0.0, 1.0)
            } else {
                0.0
            };

            // Snappy TikTok Velocity Word Slam (0..130ms exponential overshoot right on word.start!)
            let mut off_x = 0.0f32;
            let mut off_y = 0.0f32;
            let mut off_z = 0.0f32;
            let mut fly_scale = 1.0f32;
            let mut fly_rot = 0.0f32;
            let mut wave_amp = 0.0f32;

            let since_start = (pos - word.start) as f32;
            if !is_exploding && since_start >= 0.0 && since_start < 0.14 {
                let u = (since_start / 0.14).clamp(0.0, 1.0);
                let inv = 1.0 - u;
                let ease = inv * inv * inv;
                let snap_pop = (-u * 5.0).exp() * 0.34;
                let dir = if word.word_idx % 2 == 0 { 1.0 } else { -1.0 };
                match wl.entrance {
                    WordEntrance::SlideSlam => {
                        off_x = 42.0 * ease * dir;
                        off_z = -22.0 * ease;
                        fly_scale = 1.0 + snap_pop;
                    }
                    WordEntrance::DropBounce => {
                        let bounce = (u * PI).sin() * (1.0 - u) * 3.8;
                        off_y = -30.0 * ease * dir + bounce * dir;
                        fly_scale = 1.0 + snap_pop * 0.85;
                    }
                    WordEntrance::ZoomSlam => {
                        // Slams straight from camera lens into 3D space with hard overshoot!
                        off_z = if word.punch { -42.0 * ease } else { 32.0 * ease };
                        fly_scale = 1.0 + snap_pop * 1.15;
                    }
                    WordEntrance::SpinWhip => {
                        fly_rot = 0.65 * ease * dir;
                        off_y = 14.0 * ease * dir;
                        fly_scale = 1.0 + snap_pop;
                    }
                    WordEntrance::WaveCascade => {
                        off_y = 14.0 * ease;
                        wave_amp = 2.8 * inv;
                        fly_scale = 1.0 + snap_pop * 0.8;
                    }
                }
            } else if !is_exploding && is_singing && word.punch {
                // Punch words breathe subtly with the 808s
                fly_scale = 1.0 + bass * 0.06;
                wave_amp = 0.45 * bass;
            }
            // Each repeat slams the same word again instead of typing a new one
            let since_rep = (pos - rep_s) as f32;
            if !is_exploding && k_rep >= 1 && (0.0..0.30).contains(&since_rep) {
                fly_scale *= 1.0 + 0.24 * (-since_rep * 10.0).exp();
                fly_rot += 0.05 * (-since_rep * 12.0).exp() * if k_rep % 2 == 0 { 1.0 } else { -1.0 };
            }
            // Held notes shimmer while they're sustained
            if is_singing && word.held {
                wave_amp = wave_amp.max(0.35 + bass * 0.2);
            }

            let (w_pos, w_right_u, w_down_u, w_normal, lf_depth) = if is_camera_adlib {
                // Camera-following 3D adlib fly-by! Glides smoothly across the camera's view
                // as it turns 180°/360° to the next lyric so echoing adlibs stay bold & visible.
                let span = (word.end - word.start + 0.50).max(0.45);
                let progress = ((pos - word.start) / span).clamp(0.0, 1.0) as f32;
                let dir = if word.line_idx % 2 == 0 { 1.0f32 } else { -1.0f32 };
                // Smooth glide across the lower foreground of the camera frame
                let glide_x = (progress - 0.5) * 28.0 * dir + word.local_x * 0.55;
                let glide_y = 21.0 + (progress * PI).sin() * -4.5;
                let glide_z = 52.0 - (1.0 - progress).powi(3) * 14.0;
                let pos_c = v_add(
                    cam_pos,
                    v_add(
                        v_scale(cam_fwd, glide_z),
                        v_add(v_scale(cam_right, glide_x), v_scale(cam_down, glide_y)),
                    ),
                );
                let tilt = -0.11 * dir + fly_rot * 0.5;
                let (sr, cr) = tilt.sin_cos();
                let r_u = v_add(v_scale(cam_right, cr), v_scale(cam_down, sr));
                let d_u = v_add(v_scale(cam_right, -sr), v_scale(cam_down, cr));
                (pos_c, r_u, d_u, v_scale(cam_fwd, -1.0), cam_fwd)
            } else {
                let (lr, ld, lf) = basis_from_euler(wl.yaw, wl.pitch, wl.roll);
                let pos_w = v_add(
                    wl.center,
                    v_add(
                        v_scale(lr, word.local_x + off_x),
                        v_add(v_scale(ld, word.local_y + off_y), v_scale(lf, off_z)),
                    ),
                );
                let tot_rot = word.local_rot + fly_rot;
                let (sr, cr) = tot_rot.sin_cos();
                let r_u = v_add(v_scale(lr, cr), v_scale(ld, sr));
                let d_u = v_add(v_scale(lr, -sr), v_scale(ld, cr));
                (pos_w, r_u, d_u, v_scale(lf, -1.0), lf)
            };

            let eff_scale = (word.scale * fly_scale).max(0.4);
            let hw = word.px_w * 0.5 * eff_scale + if is_exploding { exploding_t * 28.0 * eff_scale } else { 2.5 };
            let hh = 3.5 * eff_scale + wave_amp * eff_scale + if is_exploding { exploding_t * 24.0 * eff_scale } else { 2.5 };

            // Project all 8 corners of the 3D extruded word box to get a tight GPU screen AABB
            let mut min_x = pw;
            let mut max_x = 0.0f32;
            let mut min_y = ph;
            let mut max_y = 0.0f32;
            let mut any_in_front = false;
            for dz in [0.0f32, 3.2] {
                let face_c = v_add(w_pos, v_scale(lf_depth, dz));
                for sx_c in [-hw, hw] {
                    for sy_c in [-hh, hh] {
                        let corner = v_add(face_c, v_add(v_scale(w_right_u, sx_c), v_scale(w_down_u, sy_c)));
                        if let Some((px_c, py_c, _)) = project_3d(
                            corner, cam_pos, cam_right, cam_down, cam_fwd, fov_scale, cx, cy, half_min,
                        ) {
                            any_in_front = true;
                            min_x = min_x.min(px_c);
                            max_x = max_x.max(px_c);
                            min_y = min_y.min(py_c);
                            max_y = max_y.max(py_c);
                        }
                    }
                }
            }
            if !any_in_front {
                continue;
            }
            let pad_g = glitch_px + 4.0;
            min_x = (min_x - pad_g).max(0.0);
            max_x = (max_x + pad_g).min(pw);
            min_y = (min_y - pad_g).max(0.0);
            max_y = (max_y + pad_g).min(ph);
            if min_x >= max_x || min_y >= max_y {
                continue;
            }

            let n_chars = word.chars.len();
            if (char_cursor as usize) + n_chars > MAX_GPU_GLYPHS {
                break;
            }
            for &ch in &word.chars {
                let packed = pack_glyph_5x7(glyph_5x7(ch));
                self.gpu_glyphs.push(packed[0]);
                self.gpu_glyphs.push(packed[1]);
                self.gpu_chars.push(ch);
            }

            let (color, word_prio): (Color, u32) = if is_exploding {
                (t.gold, 6)
            } else if word.is_adlib {
                if is_singing || afterglow > 0.05 {
                    let c = if fx.rainbow_spectrum {
                        let hue = (phase * 48.0 + word.word_idx as f32 * 25.0).rem_euclid(360.0);
                        crate::effects::hsv_to_rgb(hue, 0.80, 0.96)
                    } else {
                        mix(t.gold, t.bright, 0.35 + afterglow * 0.35 + bass as f64 * 0.25)
                    };
                    (c, 6)
                } else {
                    (mix(t.bg, t.gold, 0.72), 4)
                }
            } else if is_singing {
                let c = if fx.rainbow_spectrum {
                    let hue = (phase * 40.0 + word.word_idx as f32 * 20.0).rem_euclid(360.0);
                    crate::effects::hsv_to_rgb(hue, 0.82, 0.98)
                } else if word.punch || word.rhyme {
                    mix(t.gold, t.bright, 0.55 + bass as f64 * 0.45)
                } else if word.emph >= 1 {
                    mix(t.accent, t.bright, 0.60 + bass as f64 * 0.40)
                } else {
                    mix(t.accent, t.bright, 0.40 + bass as f64 * 0.45)
                };
                (c, 7)
            } else if word.rhyme {
                (mix(t.bright, t.gold, 0.55), 5)
            } else {
                (mix(t.bright, t.accent, afterglow * 0.35), 5)
            };

            let sung_u_cut = if is_blank {
                0.0
            } else if is_singing {
                let frac = ((pos - rep_s) / (rep_e - rep_s).max(0.06)).clamp(0.0, 1.0) as f32;
                word.px_w * frac
            } else {
                word.px_w + 1.0
            };
            let unsung_color = if word.is_adlib {
                mix(t.bg, t.gold, 0.28)
            } else {
                mix(t.bg, t.text, 0.38)
            };
            let do_glitch = !is_exploding
                && glitch_px > 0.2
                && (is_singing || (word.punch && afterglow > 0.2));

            let mut wflags: u32 = word_prio << 8;
            wflags |= 1;
            if is_singing || is_blank {
                wflags |= 2;
            }
            if do_glitch {
                wflags |= 4;
            }
            if word_prio >= 5 {
                wflags |= 8;
            }
            if word.is_adlib {
                wflags |= 32;
            }
            if word.punch {
                wflags |= 64;
            }
            if word.held {
                wflags |= 128;
            }

            let inv_s = 1.0 / eff_scale;
            let r_scaled = v_scale(w_right_u, inv_s);
            let d_scaled = v_scale(w_down_u, inv_s);
            let seed = ((word.line_idx as u32).wrapping_mul(31))
                .wrapping_add((word.word_idx as u32).wrapping_mul(17));

            self.gpu_words.push(GpuWord {
                pos_pxw: [w_pos[0], w_pos[1], w_pos[2], word.px_w],
                right_sung: [r_scaled[0], r_scaled[1], r_scaled[2], sung_u_cut],
                down_exp: [d_scaled[0], d_scaled[1], d_scaled[2], exploding_t],
                norm_wave: [w_normal[0], w_normal[1], w_normal[2], wave_amp],
                bounds: [min_x, max_x, min_y, max_y],
                char_offset: char_cursor,
                char_len: n_chars as u32,
                fg_lit: color_to_u32(color),
                fg_unsung: color_to_u32(unsung_color),
                wflags,
                text_fx: wl.text_fx as u32,
                seed,
                _pad: 0,
            });
            char_cursor += n_chars as u32;

            // "×3" counter next to a word that keeps getting repeated
            if k_rep >= 1 && !is_exploding && is_active_line && word.badge {
                let label: Vec<char> = format!("X{}", k_rep + 1).chars().collect();
                let b_scale = eff_scale * 0.55;
                let b_w = word_px_width(&label);
                let b_pos = v_add(
                    w_pos,
                    v_add(
                        v_scale(w_right_u, word.px_w * 0.5 * eff_scale + b_w * 0.5 * b_scale + 3.0),
                        v_scale(w_down_u, -3.5 * eff_scale + 3.5 * b_scale),
                    ),
                );
                let pop = 1.0 + 0.35 * (-since_rep.max(0.0) * 9.0).exp();
                push_flat_word(
                    &mut self.gpu_words,
                    &mut self.gpu_glyphs,
                    &mut self.gpu_chars,
                    &mut char_cursor,
                    &label,
                    b_pos,
                    w_right_u,
                    w_down_u,
                    w_normal,
                    b_scale * pop,
                    color_to_u32(mix(t.gold, t.bright, 0.35 + bass as f64 * 0.4)),
                    (6u32 << 8) | 1 | 8 | 16,
                    TextFx::GoldHalo as u32,
                    (cam_pos, cam_right, cam_down, cam_fwd, fov_scale, cx, cy, half_min, pw, ph),
                );
            }
        }

        // 4b. Giant background echo of the punch word (big hollow / dim filled TikTok type
        //     far behind the lyric), slamming in the moment that word is sung.
        if self.cam_li == true_li && self.gpu_words.len() < MAX_GPU_WORDS {
            let wl = &self.lines[true_li];
            if let Some(ew) = wl.echo_word.and_then(|i| self.words.get(i)) {
                let since = (pos - ew.start) as f32;
                if since >= 0.0 && ew.px_w > 0.0 && (char_cursor as usize) + ew.chars.len() <= MAX_GPU_GLYPHS {
                    let (lr, ld, lf) = basis_from_euler(wl.yaw, wl.pitch, wl.roll);
                    let pop = 1.0 + 0.28 * (-since * 9.0).exp() + (since * 0.025).min(0.10);
                    let sc = (330.0 / ew.px_w).clamp(3.5, 16.0) * pop * (1.0 + bass * 0.05);
                    let drift = (phase * 0.35).sin() * 6.0;
                    let e_pos = v_add(
                        v_add(wl.cam_anchor, self.frame_off_world),
                        v_add(v_scale(lf, 68.0 + 52.0), v_scale(lr, drift)),
                    );
                    let hw = ew.px_w * 0.5 * sc + 2.0;
                    let hh = 3.5 * sc + 2.0;
                    let (mut min_x, mut max_x, mut min_y, mut max_y) = (pw, 0.0f32, ph, 0.0f32);
                    let mut any = false;
                    for sx_c in [-hw, hw] {
                        for sy_c in [-hh, hh] {
                            let c = v_add(e_pos, v_add(v_scale(lr, sx_c), v_scale(ld, sy_c)));
                            if let Some((px_c, py_c, _)) =
                                project_3d(c, cam_pos, cam_right, cam_down, cam_fwd, fov_scale, cx, cy, half_min)
                            {
                                any = true;
                                min_x = min_x.min(px_c);
                                max_x = max_x.max(px_c);
                                min_y = min_y.min(py_c);
                                max_y = max_y.max(py_c);
                            }
                        }
                    }
                    let (min_x, max_x, min_y, max_y) =
                        (min_x.max(0.0), max_x.min(pw), min_y.max(0.0), max_y.min(ph));
                    if any && min_x < max_x && min_y < max_y {
                        for &ch in &ew.chars {
                            let packed = pack_glyph_5x7(glyph_5x7(ch));
                            self.gpu_glyphs.push(packed[0]);
                            self.gpu_glyphs.push(packed[1]);
                            self.gpu_chars.push(ch);
                        }
                        let fade_in = (since / 0.08).clamp(0.0, 1.0) as f64;
                        let col = if wl.echo_outline {
                            mix(t.bg, t.accent, (0.50 + bass as f64 * 0.25) * fade_in)
                        } else {
                            mix(t.bg, t.accent, (0.24 + bass as f64 * 0.10) * fade_in)
                        };
                        let inv = 1.0 / sc;
                        let r_s = v_scale(lr, inv);
                        let d_s = v_scale(ld, inv);
                        let n = v_scale(lf, -1.0);
                        // prio 3, active, bit4 = no extrusion
                        let wflags = (3u32 << 8) | 1 | 16;
                        self.gpu_words.push(GpuWord {
                            pos_pxw: [e_pos[0], e_pos[1], e_pos[2], ew.px_w],
                            right_sung: [r_s[0], r_s[1], r_s[2], ew.px_w + 1.0],
                            down_exp: [d_s[0], d_s[1], d_s[2], 0.0],
                            norm_wave: [n[0], n[1], n[2], 0.0],
                            bounds: [min_x, max_x, min_y, max_y],
                            char_offset: char_cursor,
                            char_len: ew.chars.len() as u32,
                            fg_lit: color_to_u32(col),
                            fg_unsung: color_to_u32(col),
                            wflags,
                            text_fx: if wl.echo_outline { TextFx::NeonOutline as u32 } else { TextFx::Extrude3D as u32 },
                            seed: 7,
                            _pad: 0,
                        });
                        char_cursor += ew.chars.len() as u32;
                    }
                }
            }
        }
        let _ = char_cursor;

        // 5. Upload steady mood backdrop & dispatch 3D WGSL compute shader!
        let backdrop_dims = if fx.edit_backdrops {
            self.mood_backdrops
                .get(&(self.active_mood, self.active_variant))
                .or_else(|| {
                    self.mood_backdrops
                        .iter()
                        .find(|((m, _), _)| *m == self.active_mood)
                        .map(|(_, img)| img)
                })
                .or(self.cover_backdrop.as_ref())
                .map(|img| (img.w as u32, img.h as u32, img.rgb.as_slice()))
        } else {
            None
        };

        let mut flags: u32 = 0;
        let (backdrop_w, backdrop_h) = if let Some((bw, bh, rgb)) = backdrop_dims {
            flags |= 1;
            if let Some(gpu) = self.gpu.as_mut() {
                gpu.ensure_backdrop(rgb);
            }
            (bw, bh)
        } else {
            (0, 0)
        };
        if fx.mono_studio {
            flags |= 2;
        }
        if fx.rainbow_spectrum {
            flags |= 4;
        }
        if self.live_style == CinemaStyle::Hyper {
            flags |= 8;
        }

        let mood_id = self.active_mood.id();
        let grade = self.active_mood.grade();

        let uniforms = GpuUniforms {
            cols: cols as u32,
            rows: rows as u32,
            word_count: self.gpu_words.len() as u32,
            shock_count: self.gpu_shocks.len() as u32,
            part_count: self.gpu_parts.len() as u32,
            edge_count: self.gpu_edges.len() as u32,
            backdrop_w,
            backdrop_h,
            mood_id,
            flags,
            _pad0: 0,
            _pad1: 0,
            fov_scale,
            time: phase,
            bass,
            glitch: self.glitch_amt,
            motion,
            cut_flash: {
                // Drop strobe: rapid white bursts for the first ~0.36s of a drop
                let strobe = if self.strobe_t > 0.0 && ((0.36 - self.strobe_t) * 22.0) as i32 % 2 == 0 { 0.9 } else { 0.0 };
                (self.scene_cut_flash * 0.5).max(self.beat_flash).max(strobe)
            },
            // Backdrop punches in HARD on cuts, velocity slams & kicks + drifts against framing
            kb_zoom: 1.14 + self.bg_punch * 0.14 + self.zoom_punch * 0.62 + bass * 0.08,
            kb_pan_x: ((phase * 0.07).sin() * 0.018 - self.lines[self.cam_li.min(self.lines.len() - 1)].frame_x * 0.03)
                .clamp(-0.04, 0.04),
            kb_pan_y: ((phase * 0.05).cos() * 0.012 - self.lines[self.cam_li.min(self.lines.len() - 1)].frame_y * 0.025)
                .clamp(-0.04, 0.04),
            bright_scale: 0.34,
            glitch_px,
            letterbox: self.letterbox,
            cam_pos: [cam_pos[0], cam_pos[1], cam_pos[2], 0.0],
            cam_right: [cam_right[0], cam_right[1], cam_right[2], 0.0],
            cam_up: [cam_down[0], cam_down[1], cam_down[2], 0.0],
            cam_fwd: [cam_fwd[0], cam_fwd[1], cam_fwd[2], 0.0],
            mood_grade: [grade[0], grade[1], grade[2], 1.0],
            col_bg: color_to_vec4(t.bg),
            col_accent: color_to_vec4(t.accent),
            col_gold: color_to_vec4(t.gold),
            col_bright: color_to_vec4(t.bright),
            col_faint: color_to_vec4(t.faint),
            fx_a: {
                // Rays fan out from where the lyric sits on screen
                let wl = &self.lines[self.cam_li.min(self.lines.len() - 1)];
                [cx + wl.frame_x * pw * 0.5, cy + wl.frame_y * ph * 0.5, self.fx_rays, self.fx_vhs]
            },
            fx_b: [
                if self.fx_mirror { 1.0 } else { 0.0 },
                match self.live_style {
                    CinemaStyle::Hyper => 1.0,
                    CinemaStyle::Whip90 => 0.78,
                    CinemaStyle::Drift => 0.45,
                },
                1.0,
                look.as_ref().map(|l| l.grain).unwrap_or(if self.fx_vhs > 0.2 { 1.0 } else { 0.48 }),
            ],
            fx_c: [
                look.as_ref().map(|l| l.duotone).unwrap_or(0.0),
                look.as_ref().map(|l| l.contrast).unwrap_or(1.08),
                if self.switch_t > 0.0 { 2.0 } else { self.lines[true_li].grid },
                if self.invert_t > 0.0 { 1.0 } else { 0.0 },
            ],
            fx_d: [
                self.cutout_amt,
                self.riser_p,
                (self.zoom_blur + (motion - 0.55).max(0.0) * 0.55).clamp(0.0, 1.0),
                (self.impact_t / 0.075).clamp(0.0, 1.0),
            ],
            fx_e: [
                cam_roll,
                (-(self.shake_x + hh_x) * 0.011).clamp(-0.14, 0.14),
                (-(self.shake_y + hh_y) * 0.014).clamp(-0.14, 0.14),
                self.flare_t.clamp(0.0, 1.0),
            ],
            col_duo_a: look.as_ref().map(|l| [l.duo_a[0] as f32 / 255.0, l.duo_a[1] as f32 / 255.0, l.duo_a[2] as f32 / 255.0, 1.0]).unwrap_or([0.0; 4]),
            col_duo_b: look.as_ref().map(|l| [l.duo_b[0] as f32 / 255.0, l.duo_b[1] as f32 / 255.0, l.duo_b[2] as f32 / 255.0, 1.0]).unwrap_or([1.0; 4]),
        };

        Some(uniforms)
    }

    /// The scene built by the last [`Cinema::prepare_scene`].
    pub fn scene(&self) -> CineScene<'_> {
        CineScene {
            words: &self.gpu_words,
            chars: &self.gpu_chars,
            parts: &self.gpu_parts,
            edges: &self.gpu_edges,
            shocks: &self.gpu_shocks,
        }
    }

    /// Smooth full-colour backdrop for the last prepared scene: one `0xRRGGBB` per cell,
    /// drawn without the lyrics, sparks or models (a native renderer paints those itself).
    #[allow(dead_code)]
    pub fn render_backdrop_rgb(&mut self, uniforms: &GpuUniforms, out: &mut Vec<u32>) -> bool {
        self.render_backdrop_rgb_sized(uniforms, uniforms.cols, uniforms.rows, out)
    }

    /// High-res square-pixel true-colour backdrop dispatch for native GPUI Cinema mode.
    /// Automatically rescales ray focal point & 808 shockwaves from the logical scene grid
    /// to `(bw, bh)` so visual effects align pixel-perfectly with the vector typography.
    pub fn render_backdrop_rgb_sized(
        &mut self,
        uniforms: &GpuUniforms,
        bw: u32,
        bh: u32,
        out: &mut Vec<u32>,
    ) -> bool {
        let Some(gpu) = self.gpu.as_mut() else {
            return false;
        };
        if bw == 0 || bh == 0 {
            return false;
        }
        let mut u = *uniforms;
        let sx = bw as f32 / u.cols.max(1) as f32;
        let sy = bh as f32 / u.rows.max(1) as f32;
        u.cols = bw;
        u.rows = bh;
        u.fx_a[0] *= sx;
        u.fx_a[1] *= sy;
        u.word_count = 0;
        u.part_count = 0;
        u.edge_count = 0;
        u.flags |= 16;
        let scaled_shocks: Vec<GpuShockwave> = self
            .gpu_shocks
            .iter()
            .map(|s| GpuShockwave {
                scx: s.scx * sx,
                scy: s.scy * sy,
                r_scr: s.r_scr * sx,
                progress: s.progress,
            })
            .collect();
        gpu.dispatch_rgb(&u, &scaled_shocks, out)
    }
}

/// One frame of the 3D lyric scene, already projected into the cell grid's pixel space
/// (cols×2 by rows×4).
pub struct CineScene<'a> {
    pub words: &'a [GpuWord],
    /// Characters for every word: `words[i]` uses `chars[char_offset..char_offset + char_len]`
    pub chars: &'a [char],
    pub parts: &'a [GpuParticle],
    pub edges: &'a [GpuEdge],
    pub shocks: &'a [GpuShockwave],
}

type ProjCtx = ([f32; 3], [f32; 3], [f32; 3], [f32; 3], f32, f32, f32, f32, f32, f32);

/// Pushes a simple flat (non-extruded) billboard word onto the GPU word list.
#[allow(clippy::too_many_arguments)]
fn push_flat_word(
    words: &mut Vec<GpuWord>,
    glyphs: &mut Vec<u32>,
    chars_out: &mut Vec<char>,
    cursor: &mut u32,
    chars: &[char],
    pos: [f32; 3],
    right: [f32; 3],
    down: [f32; 3],
    normal: [f32; 3],
    scale: f32,
    color: u32,
    wflags: u32,
    text_fx: u32,
    ctx: ProjCtx,
) {
    let (cam_pos, cr, cd, cf, fov, cx, cy, half_min, pw, ph) = ctx;
    if words.len() >= MAX_GPU_WORDS || (*cursor as usize) + chars.len() > MAX_GPU_GLYPHS {
        return;
    }
    let px_w = word_px_width(chars);
    let hw = px_w * 0.5 * scale + 2.0;
    let hh = 3.5 * scale + 2.0;
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (pw, 0.0f32, ph, 0.0f32);
    let mut any = false;
    for sx in [-hw, hw] {
        for sy in [-hh, hh] {
            let c = v_add(pos, v_add(v_scale(right, sx), v_scale(down, sy)));
            if let Some((x, y, _)) = project_3d(c, cam_pos, cr, cd, cf, fov, cx, cy, half_min) {
                any = true;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    let (min_x, max_x, min_y, max_y) = ((min_x - 3.0).max(0.0), (max_x + 3.0).min(pw), (min_y - 3.0).max(0.0), (max_y + 3.0).min(ph));
    if !any || min_x >= max_x || min_y >= max_y {
        return;
    }
    for &ch in chars {
        let packed = pack_glyph_5x7(glyph_5x7(ch));
        glyphs.push(packed[0]);
        glyphs.push(packed[1]);
        chars_out.push(ch);
    }
    let inv = 1.0 / scale.max(0.05);
    let (r, d) = (v_scale(right, inv), v_scale(down, inv));
    words.push(GpuWord {
        pos_pxw: [pos[0], pos[1], pos[2], px_w],
        right_sung: [r[0], r[1], r[2], px_w + 1.0],
        down_exp: [d[0], d[1], d[2], 0.0],
        norm_wave: [normal[0], normal[1], normal[2], 0.0],
        bounds: [min_x, max_x, min_y, max_y],
        char_offset: *cursor,
        char_len: chars.len() as u32,
        fg_lit: color,
        fg_unsung: color,
        wflags,
        text_fx,
        seed: 3,
        _pad: 0,
    });
    *cursor += chars.len() as u32;
}

/// Crisp bold 5×7 bitmap font (MSB bit 4 = leftmost pixel, bit 0 = rightmost).
fn glyph_5x7(c: char) -> [u8; 7] {
    match c {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '\'' => [0x04, 0x04, 0x08, 0x00, 0x00, 0x00, 0x00],
        '"' => [0x0A, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x00],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        '?' => [0x0E, 0x11, 0x01, 0x06, 0x04, 0x00, 0x04],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x04, 0x04, 0x08],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '&' => [0x0C, 0x12, 0x14, 0x08, 0x15, 0x12, 0x0D],
        '$' => [0x04, 0x0F, 0x14, 0x0E, 0x05, 0x1E, 0x04],
        '%' => [0x18, 0x19, 0x02, 0x04, 0x08, 0x13, 0x03],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        ':' => [0x00, 0x04, 0x04, 0x00, 0x04, 0x04, 0x00],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        _ => [0x00; 7],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::LrcWord;

    /// The terminal renderer and the app renderer share `prepare_scene`: drive both on a GPU
    /// (skipped when there is none) and check the terminal frame gets lyric dots and the
    /// true-colour backdrop is a full, non-dithered image.
    #[test]
    fn tui_and_native_paths_render_the_same_scene() {
        if CinemaGpu::init_detailed().is_err() {
            eprintln!("no GPU adapter, skipping");
            return;
        }
        let words: Vec<LrcWord> = ["Lost", "in", "space"]
            .iter()
            .enumerate()
            .map(|(i, w)| LrcWord { text: (*w).into(), start: i as f64 * 0.3, end: i as f64 * 0.3 + 0.28, is_adlib: false })
            .collect();
        let lines = vec![LrcLine { time_sec: 0.0, text: "Lost in space".into(), words, aligned: true, audio_matched: true }];
        let mut st = CinemaState::default();
        st.ensure_scene("test-tui", "Test", &lines);
        let theme = Theme::for_preset(crate::theme::ThemePreset::ALL[0]);
        let fx = Effects::default();
        for k in 0..30 {
            st.tick(1.0 / 30.0, 0.5 + k as f64 / 30.0, 0.3, true, &lines);
        }
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 34)).unwrap();
        term.draw(|f| {
            let area = f.area();
            st.render(f, &theme, &fx, 1.5, 0.3, 1.0, area);
        })
        .unwrap();
        let buf = term.backend().buffer().clone();
        let braille = buf
            .content
            .iter()
            .filter(|c| c.symbol().chars().any(|ch| ('\u{2801}'..='\u{28FF}').contains(&ch)))
            .count();
        assert!(braille > 20, "terminal cinema drew no lyric dots ({braille})");

        let u = st.prepare_scene(&theme, &fx, 1.5, 0.3, 1.0, 120, 40).expect("scene");
        assert!(!st.scene().words.is_empty(), "scene has no words");
        let total: usize = st.scene().words.iter().map(|w| w.char_len as usize).sum();
        assert!(st.scene().chars.len() >= total, "missing characters for words");
        let mut rgb = Vec::new();
        assert!(st.render_backdrop_rgb(&u, &mut rgb));
        assert_eq!(rgb.len(), 120 * 40);
        assert!(rgb.iter().any(|&c| c > 255), "backdrop came back as palette indices, not RGB");

        // High-res 480x270 TikTok-edit square-pixel backdrop dispatch on GPU
        let t0 = std::time::Instant::now();
        assert!(st.render_backdrop_rgb_sized(&u, 480, 270, &mut rgb));
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        eprintln!("[CINEMA HD BACKDROP] 480x270 GPU dispatch in {ms:.2} ms");
        assert_eq!(rgb.len(), 480 * 270);
        assert!(rgb.iter().any(|&c| c > 255), "HD backdrop returned no RGB pixels");
    }

    #[test]
    fn procedural_3d_choreography_turns_180_and_triggers_props_and_money_rain() {
        let mk_line = |t: f64, words: &[(&str, bool)]| {
            let mut ws = Vec::new();
            let mut cur = t;
            for &(txt, adlib) in words {
                ws.push(LrcWord {
                    text: txt.into(),
                    start: cur,
                    end: cur + 0.35,
                    is_adlib: adlib,
                });
                cur += 0.38;
            }
            LrcLine {
                time_sec: t,
                text: words.iter().map(|(w, _)| *w).collect::<Vec<_>>().join(" "),
                words: ws,
                aligned: true,
                audio_matched: true,
            }
        };
        let lines = vec![
            mk_line(0.0, &[("Bought", false), ("her", false), ("Chanel", false)]),
            mk_line(2.0, &[("I'm", false), ("too", false), ("rich", false), ("(yeah)", true)]),
            mk_line(4.0, &[("Lost", false), ("in", false), ("space", false)]),
            mk_line(6.0, &[("Burn", false), ("it", false), ("in", false), ("fire", false)]),
        ];
        let mut st = CinemaState::default();
        st.ensure_scene("test-3d", "Test 3D", &lines);
        assert_eq!(st.lines.len(), 4);
        assert_eq!(st.lines[0].prop, Some(PropKind::ChanelBag));
        // ChanelBag must wait until the exact word "Chanel" starts (word #2 at 0.76s)!
        assert!(
            (st.lines[0].prop_trigger_t.unwrap() - 0.76).abs() < 0.01,
            "expected prop trigger on 'Chanel' at 0.76s, got {:?}",
            st.lines[0].prop_trigger_t
        );
        assert!(matches!(st.lines[0].text_fx, TextFx::ChromeShine | TextFx::GoldHalo));
        assert_eq!(st.lines[1].ambient, Some(AmbientFx::MoneyRain));
        assert_eq!(st.lines[2].prop, Some(PropKind::PlanetSaturn));
        // "I'm too rich (yeah)" names money, not an object with a model of its own... but
        // "Burn it in fire" does; lines that name nothing must show no model at all.
        assert_eq!(st.lines[3].prop, Some(PropKind::Flame));
        assert!(matches!(
            st.lines[2].text_fx,
            TextFx::NeonOutline | TextFx::MatrixRain | TextFx::RadarPulse
        ));
        assert_eq!(st.lines[3].text_fx, TextFx::FireFlicker);
        assert!(
            st.auto_vibe_name.starts_with("Auto:"),
            "expected auto-director vibe name, got {}",
            st.auto_vibe_name
        );
        assert!(
            st.lines.iter().any(|l| l.frame_x != 0.0 || l.frame_y != 0.0),
            "expected some lines framed off-center"
        );
        // Verify adjacent lines do not repeat the exact same spatial layout
        for pair in st.lines.windows(2) {
            assert_ne!(
                pair[0].layout, pair[1].layout,
                "expected procedural spatial layouts to vary between consecutive lines"
            );
        }

        // Verify per-song procedural director mixes 2D & 3D transitions and differs per song
        let mut st2 = CinemaState::default();
        st2.ensure_scene("another-song-key", "Other", &lines);
        let moves1: Vec<MoveKind> = st.lines.iter().map(|l| l.move_kind).collect();
        let moves2: Vec<MoveKind> = st2.lines.iter().map(|l| l.move_kind).collect();
        assert_ne!(moves1, moves2, "expected distinct procedural choreography per song");

        for step in 0..90 {
            st.tick(0.03, step as f64 * 0.03, 0.7, true, &lines);
        }

        // "go go go go" collapses into ONE on-screen word with 4 fills
        let rep_lines = vec![mk_line(0.0, &[("Go", false), ("go,", false), ("GO", false), ("go", false), ("now", false)])];
        let mut st3 = CinemaState::default();
        st3.ensure_scene("rep-test", "Rep", &rep_lines);
        let main: Vec<&WorldWord> = st3.words.iter().filter(|w| !w.is_adlib).collect();
        assert_eq!(main.len(), 2, "expected the repeated word to collapse");
        assert_eq!(main[0].reps.len(), 4);
        assert!((main[0].end - (0.38 * 3.0 + 0.35)).abs() < 1e-6);

        // Repeated phrase within a line + an identical following line + repeated adlibs
        let phrase = vec![
            mk_line(0.0, &[("It's", false), ("her", false), ("move,", false), ("it's", false), ("her", false), ("move", false)]),
            mk_line(3.0, &[("It's", false), ("her", false), ("move,", false), ("it's", false), ("her", false), ("move", false)]),
            mk_line(6.0, &[("New", false), ("line", false), ("(yeah)", true), ("(yeah)", true)]),
        ];
        let mut st4 = CinemaState::default();
        st4.ensure_scene("phrase-test", "Phrase", &phrase);
        let main: Vec<&WorldWord> = st4.words.iter().filter(|w| !w.is_adlib && w.line_idx == 0).collect();
        assert_eq!(main.len(), 3, "the repeated phrase should collapse into one copy");
        assert_eq!(main[0].reps.len(), 4, "2 in line 1 + 2 in the identical line 2");
        // When the phrase restarts, every word in it goes blank at the same moment
        assert_eq!(main[1].blank_from[1], main[0].reps[1].0);
        assert_eq!(main[2].blank_from[3], main[0].reps[3].0);
        assert_eq!(st4.lines[1].canon, 0);
        assert_eq!(st4.words.iter().filter(|w| w.line_idx == 1).count(), 0);
        let adl: Vec<&WorldWord> = st4.words.iter().filter(|w| w.is_adlib).collect();
        assert_eq!(adl.len(), 1);
        assert_eq!(adl[0].reps.len(), 2);
        assert!(
            st.particles.iter().any(|p| p.glyph == Some('$')),
            "expected persistent 3D world-space '$' money particles after 'rich' lyric"
        );
    }
}
