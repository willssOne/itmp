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
    lyrics::LrcLine,
    mood::{build_storyboard, BackdropImage, Mood, SongStoryboard},
    props3d::{build_prop_edges, detect_prop_word, Edge3D, PropKind},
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
    /// Exact 3D half-width & half-height of laid-out words (for exact window auto-fitting!)
    half_w: f32,
    half_h: f32,
    /// Relative zoom multiplier (multiplied by exact window auto-fit FOV in `render`)
    zoom: f32,
    layout: LineLayout,
    move_kind: MoveKind,
    entrance: WordEntrance,
    text_fx: TextFx,
    prop: PropKind,
    /// Exact timestamp of the word that mentions this prop (pops in off to the side on beat!)
    prop_trigger_t: Option<f64>,
    /// -1.0 = left flank, +1.0 = right flank
    prop_side: f32,
    ambient: Option<AmbientFx>,
    word_range: std::ops::Range<usize>,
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
    built_key: String,
    built_style: CinemaStyle,
    built_len: usize,
    built_chars: usize,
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
    pub active_prop: PropKind,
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

    // VFX state
    shake_x: f32,
    shake_y: f32,
    shake_rot: f32,
    shake_phase: f32,
    glitch_amt: f32,
    last_bass: f32,
    last_triggered_word: Option<usize>,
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
    gpu_words: Vec<GpuWord>,
    gpu_glyphs: Vec<u32>,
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
            built_key: String::new(),
            built_style: CinemaStyle::Whip90,
            built_len: 0,
            built_chars: 0,
            words: Vec::new(),
            lines: Vec::new(),
            storyboard: None,
            cover_backdrop: None,
            mood_backdrops: HashMap::new(),
            active_mood: Mood::NeonCity,
            active_variant: 0,
            scene_cut_flash: 0.0,
            active_prop: PropKind::CrystalPrism,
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
            shake_x: 0.0,
            shake_y: 0.0,
            shake_rot: 0.0,
            shake_phase: 0.0,
            glitch_amt: 0.0,
            last_bass: 0.0,
            last_triggered_word: None,
            last_triggered_prop_li: None,
            last_active_li: None,
            exploding_line: None,
            shockwaves: Vec::with_capacity(8),
            particles: Vec::with_capacity(MAX_GPU_PARTS),
            rng: 0x9e37_79b9_7f4a_7c15,
            initialized: false,
            gpu: None,
            gpu_tried: false,
            gpu_words: Vec::with_capacity(MAX_GPU_WORDS),
            gpu_glyphs: Vec::with_capacity(1024),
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
        if self.built_key == key
            && self.built_style == self.style
            && self.built_len == lrc_lines.len()
            && self.built_chars == total_chars
        {
            return None;
        }
        let song_changed = self.built_key != key || self.built_len != lrc_lines.len();
        self.built_key = key.to_string();
        self.built_style = self.style;
        self.built_len = lrc_lines.len();
        self.built_chars = total_chars;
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

        for (li, line) in lrc_lines.iter().enumerate() {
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
                let is_punch = (rank + 1 == main_indices.len() && chars.len() >= 3)
                    || chars.len() >= 7
                    || (main_indices.len() <= 2);
                let w_scale = if is_punch { base_scale * 1.14 } else { base_scale };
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
                            end: w.end,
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
                            end: w.end,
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
                            end: w.end,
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
                            end: w.end,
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
                            end: w.end,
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
                                end: w.end,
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
                for &wi in &adlib_indices {
                    let chars = clean_upper(&line.words[wi].text);
                    if chars.is_empty() {
                        continue;
                    }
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
            let line_zoom = if main_indices.len() <= 2 {
                1.08
            } else if main_indices.len() <= 5 {
                1.02
            } else {
                0.98
            };
            let entrance = match ((h0 >> 16).wrapping_add(song_dna)) % 5 {
                0 => WordEntrance::SlideSlam,
                1 => WordEntrance::DropBounce,
                2 => WordEntrance::ZoomSlam,
                3 => WordEntrance::SpinWhip,
                _ => WordEntrance::WaveCascade,
            };
            let detected = detect_prop_word(&line.words);
            let (prop, prop_trigger_t) = match detected {
                Some((kind, wi)) => (kind, Some(line.words[wi].start)),
                None => (PropKind::for_mood(line_mood, h1 ^ song_dna), None),
            };
            let prop_side = if (li as u64 ^ song_dna) & 1 == 0 { 1.0 } else { -1.0 };
            let text_fx = pick_text_fx(&line.text, line_mood, h1 ^ song_dna, prev_fx);
            prev_fx = Some(text_fx);
            let ambient = detect_ambient_fx(&line.text);

            self.lines.push(WorldLine {
                center,
                cam_anchor: cur_anchor,
                yaw: cur_yaw,
                pitch: cur_pitch,
                roll: cur_roll,
                half_w: max_abs_x,
                half_h: max_abs_y,
                zoom: line_zoom,
                layout,
                move_kind,
                entrance,
                text_fx,
                prop,
                prop_trigger_t,
                prop_side,
                ambient,
                word_range: start_word_idx..end_word_idx,
            });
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
        if playing {
            self.prop_spin = (self.prop_spin + dt * (0.95 + bass * 0.75)) % (2.0 * PI * 100.0);
            self.orbit_phase = (self.orbit_phase + dt * 0.55) % (2.0 * PI * 100.0);
        }

        let lead_pos = pos + 0.04;
        let active_li = lrc_lines
            .iter()
            .rposition(|l| l.time_sec <= lead_pos)
            .unwrap_or(0)
            .min(self.lines.len() - 1);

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
        self.active_fx = cur_fx;
        if cur_amb.is_some() {
            self.active_ambient = cur_amb;
        }

        if playing && self.last_active_li != Some(active_li) {
            if let Some(prev_li) = self.last_active_li {
                if prev_li < self.lines.len() && active_li == prev_li + 1 {
                    self.exploding_line = Some((prev_li, 0.0));
                    let ec = self.lines[prev_li].center;
                    self.glitch_amt = self.glitch_amt.max(0.85);
                    self.vel_zoom -= match self.style {
                        CinemaStyle::Hyper => 2.1,
                        CinemaStyle::Whip90 => 1.4,
                        CinemaStyle::Drift => 0.65,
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
            line_words
                .iter()
                .enumerate()
                .rev()
                .find(|(_, w)| !w.is_adlib && pos >= w.start && pos <= w.end + 0.12)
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

        // Fire a gold sparkle burst the exact millisecond an explicit 3D prop (e.g. Chanel Bag) pops in!
        if playing {
            if let Some(trig_t) = self.lines[active_li].prop_trigger_t {
                if pos >= trig_t && self.last_triggered_prop_li != Some(active_li) {
                    self.last_triggered_prop_li = Some(active_li);
                    let wl = &self.lines[active_li];
                    let (lr, _, lf) = basis_from_euler(wl.yaw, wl.pitch, wl.roll);
                    let side_off = wl.prop_side * (wl.half_w * 0.72 + 18.0);
                    let p_pos = v_add(wl.center, v_add(v_scale(lr, side_off), v_scale(lf, 8.0)));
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

        // Compute mixed 2D + 3D camera target:
        // Directly follows the active word in ANY direction (left->right, top->down, diagonal, zig-zag!)
        // so text moving down pulls the camera down, and text moving right pulls the camera right!
        let wl = &self.lines[active_li];
        let orbit_sway = match self.style {
            CinemaStyle::Drift => (self.orbit_phase * 1.1).sin() * 0.22,
            CinemaStyle::Hyper => (self.orbit_phase * 1.4).sin() * 0.16,
            CinemaStyle::Whip90 => (self.orbit_phase * 0.9).sin() * 0.14,
        };
        let follow = match wl.layout {
            LineLayout::CenterStack => 0.35f32,
            _ => 0.90f32,
        };
        let (word_pan_x, word_pan_y, mut t_zoom) = if let Some(local_i) = active_local {
            let aw = &self.words[range.start + local_i];
            let z = if aw.punch {
                wl.zoom * 1.07
            } else if aw.is_adlib {
                wl.zoom * 1.03
            } else {
                wl.zoom
            };
            (aw.local_x * follow, aw.local_y * follow, z)
        } else if let Some(first_w) = self.words.get(range.start) {
            (first_w.local_x * follow, first_w.local_y * follow, wl.zoom)
        } else {
            (0.0, 0.0, wl.zoom)
        };
        if playing {
            t_zoom *= 1.0 + bass * match self.style {
                CinemaStyle::Hyper => 0.09,
                CinemaStyle::Whip90 => 0.06,
                CinemaStyle::Drift => 0.03,
            };
        }

        // Follow the active word smoothly along the line's 2D plane + subtle 3D orbital parallax
        let (lr, ld, lf) = basis_from_euler(wl.yaw, wl.pitch, wl.roll);
        let t_pos = v_add(
            wl.cam_anchor,
            v_add(
                v_scale(lr, word_pan_x + orbit_sway * 10.0),
                v_add(v_scale(ld, word_pan_y), v_scale(lf, (self.orbit_phase * 0.7).cos() * 3.5)),
            ),
        );
        let t_yaw = wl.yaw - orbit_sway * 0.14;
        let t_pitch = wl.pitch;
        let t_roll = wl.roll + orbit_sway * 0.04;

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
        let (ang_k, ang_d, pos_k, pos_d, zoom_k, zoom_d) = match self.style {
            CinemaStyle::Hyper => (58.0, 12.2, 42.0, 10.5, 42.0, 10.5),
            CinemaStyle::Whip90 => (42.0, 10.8, 30.0, 9.2, 30.0, 9.2),
            CinemaStyle::Drift => (18.0, 7.6, 16.0, 7.2, 16.0, 7.2),
        };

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

        // Bass kick camera shake + shockwaves
        self.shake_phase += dt * 42.0;
        let bass_jump = (bass - self.last_bass).max(0.0);
        self.last_bass = bass;
        if playing && (bass > 0.56 || bass_jump > 0.14) {
            let amp = match self.style {
                CinemaStyle::Hyper => 1.6,
                CinemaStyle::Whip90 => 1.0,
                CinemaStyle::Drift => 0.3,
            } * (bass * 0.65 + bass_jump * 1.4);
            self.shake_x += self.shake_phase.sin() * amp;
            self.shake_y += (self.shake_phase * 1.37).cos() * amp;
            self.shake_rot += (self.shake_phase * 0.73).sin() * amp * 0.012;
            if bass_jump > 0.16 {
                self.glitch_amt = self.glitch_amt.max((bass_jump * 3.5).min(1.0));
                if self.shockwaves.len() < 6 {
                    self.shockwaves.push(Shockwave3D {
                        pos: wl.center,
                        age: 0.0,
                        max_age: 0.44,
                        max_r: 62.0 + bass * 35.0,
                    });
                }
            }
        }
        let shake_decay = (-dt * 16.0).exp();
        self.shake_x *= shake_decay;
        self.shake_y *= shake_decay;
        self.shake_rot *= shake_decay;
        self.glitch_amt = (self.glitch_amt - dt * 5.0).max(0.0);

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

    pub fn angle_degrees(&self) -> i32 {
        (self.cam_yaw.to_degrees().rem_euclid(360.0).round() as i32) % 360
    }

    pub fn gpu_label(&self) -> String {
        if let Some(gpu) = &self.gpu {
            gpu.short_label()
        } else if self.gpu_tried {
            "CPU".into()
        } else {
            "3D WGSL".into()
        }
    }

    fn ensure_prop_mesh(&mut self, kind: PropKind) {
        if self.prop_edges_cache.0 != Some(kind) {
            self.prop_edges_cache = (Some(kind), build_prop_edges(kind));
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
        if !self.gpu_tried {
            self.gpu_tried = true;
            self.gpu = CinemaGpu::try_init();
        }
        if self.gpu.is_none() || self.lines.is_empty() {
            return;
        }

        let cols = area.width as usize;
        let rows = area.height as usize;
        let pw = (cols * 2) as f32;
        let ph = (rows * 4) as f32;
        let cx = pw * 0.5;
        let cy = ph * 0.5;
        let half_min = pw.min(ph) * 0.5;

        let cam_yaw = self.cam_yaw;
        let cam_pitch = self.cam_pitch;
        let cam_roll = self.cam_roll + self.shake_rot;
        let (cam_right, cam_down, cam_fwd) = basis_from_euler(cam_yaw, cam_pitch, cam_roll);
        let cam_pos = v_add(
            self.cam_pos,
            v_add(v_scale(cam_right, self.shake_x), v_scale(cam_down, self.shake_y)),
        );

        let active_li = self
            .words
            .iter()
            .rposition(|w| !w.is_adlib && pos >= w.start)
            .or_else(|| self.words.iter().rposition(|w| pos >= w.start))
            .map(|i| self.words[i].line_idx)
            .unwrap_or(0)
            .min(self.lines.len().saturating_sub(1));

        // Exact roll-aware window auto-fit: accounts for BOTH active word size AND line bounds
        // rotated through live camera roll, so text can NEVER clip out of bounds at ANY window size!
        let wl_fit = &self.lines[active_li];
        let active_word_ext = self.words[wl_fit.word_range.clone()]
            .iter()
            .rev()
            .find(|w| !w.is_adlib && pos >= w.start)
            .map(|w| (w.px_w * 0.5 * w.scale + 16.0, 5.0 * w.scale + 12.0))
            .unwrap_or((wl_fit.half_w.min(42.0), wl_fit.half_h.min(24.0)));
        let (req_w, req_h) = match wl_fit.layout {
            LineLayout::CenterStack => (
                wl_fit.half_w.max(active_word_ext.0) + 12.0,
                wl_fit.half_h.max(active_word_ext.1) + 10.0,
            ),
            _ => (active_word_ext.0 + 14.0, active_word_ext.1 + 10.0),
        };
        // Account for 90° camera rolls rotating wide words onto the vertical axis
        let rel_roll = (wl_fit.roll - cam_roll).abs();
        let (sr_f, cr_f) = (rel_roll.sin().abs(), rel_roll.cos().abs());
        let eff_hw = (req_w * cr_f + req_h * sr_f).max(24.0);
        let eff_hh = (req_w * sr_f + req_h * cr_f).max(16.0);

        let sx_lim = (pw * 0.5 / half_min).max(0.8);
        let sy_lim = (ph * 0.5 / half_min).max(0.8);
        let stage_d = 68.0f32;
        let fit_x = (sx_lim * 0.74 * stage_d) / eff_hw;
        let fit_y = (sy_lim * 0.70 * stage_d) / eff_hh;
        let base_fit_fov = fit_x.min(fit_y).clamp(0.62, 2.05);
        let fov_scale = (base_fit_fov * self.cam_zoom).clamp(0.58, 2.35);

        let motion = (self.vel_yaw.abs() * 0.42
            + self.vel_roll.abs() * 0.55
            + (self.vel_pos[0].hypot(self.vel_pos[1]).hypot(self.vel_pos[2]) * 0.008)
            + self.vel_zoom.abs() * 0.65
            + bass * 0.45)
            .min(1.6);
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
        let prop_kind = self.lines[active_li].prop;
        let prop_trigger_t = self.lines[active_li].prop_trigger_t;
        self.ensure_prop_mesh(prop_kind);

        self.gpu_edges.clear();
        {
            let wl = &self.lines[active_li];
            let (lr, ld, lf) = basis_from_euler(wl.yaw, wl.pitch, wl.roll);

            // Explicit prop (e.g. "Chanel" -> Chanel Bag) waits until that EXACT word is spoken,
            // then pops in off to the left/right side with elastic overshoot!
            let (show_prop, pop_scale, explicit_prop) = match prop_trigger_t {
                Some(trig_t) => {
                    if pos < trig_t {
                        (false, 0.0f32, true)
                    } else {
                        let u = ((pos - trig_t) / 0.24).clamp(0.0, 1.0) as f32;
                        let inv = 1.0 - u;
                        let elastic = 1.0 - inv * inv * inv + (u * PI).sin() * inv * 0.35;
                        (true, elastic.clamp(0.15, 1.25), true)
                    }
                }
                None => (true, 1.0, false),
            };

            if show_prop {
                // Place off to the left or right flank of the active word so the 3D model
                // frames the lyric cleanly and stays in view even when camera follows text down/right!
                let active_off = self.words[wl.word_range.clone()]
                    .iter()
                    .rev()
                    .find(|w| !w.is_adlib && pos >= w.start)
                    .map(|w| (w.local_x, w.local_y, w.px_w * 0.5 * w.scale))
                    .unwrap_or((0.0, 0.0, 22.0));
                let slide_in = (1.0 - pop_scale.min(1.0)) * 22.0;
                let side_dist = (active_off.2 + 20.0 + slide_in).clamp(26.0, 52.0);
                let prop_center = v_add(
                    wl.center,
                    v_add(
                        v_scale(lr, active_off.0 + wl.prop_side * side_dist),
                        v_add(
                            v_scale(ld, active_off.1 + if explicit_prop { -3.0 } else { -10.0 }),
                            v_scale(lf, 10.0),
                        ),
                    ),
                );
                let base_sz = if explicit_prop { 22.0 } else { 15.0 };
                let prop_scale = base_sz * pop_scale * (1.0 + bass * 0.14);
                let (sy, cy_s) = self.prop_spin.sin_cos();
                let (sx, cx_s) = (0.26 + (self.prop_spin * 0.5).sin() * 0.18).sin_cos();

                let base_c = mix(t.bg, t.accent, if explicit_prop { 0.72 } else { 0.45 });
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
            let is_singing = !is_exploding && pos >= word.start && pos < word.end;
            let is_sung = is_exploding || pos >= word.end;
            let afterglow = if is_sung && !is_exploding {
                (1.0 - (pos - word.end) / 0.36).clamp(0.0, 1.0)
            } else {
                0.0
            };

            // Procedural 3D Word Fly-In (0..190ms cubic ease-out right on word.start!)
            let mut off_x = 0.0f32;
            let mut off_y = 0.0f32;
            let mut off_z = 0.0f32;
            let mut fly_scale = 1.0f32;
            let mut fly_rot = 0.0f32;
            let mut wave_amp = 0.0f32;

            let since_start = (pos - word.start) as f32;
            if !is_exploding && since_start >= 0.0 && since_start < 0.19 {
                let u = (since_start / 0.19).clamp(0.0, 1.0);
                let inv = 1.0 - u;
                let ease = inv * inv * inv;
                let dir = if word.word_idx % 2 == 0 { 1.0 } else { -1.0 };
                match wl.entrance {
                    WordEntrance::SlideSlam => {
                        off_x = 46.0 * ease * dir;
                        off_z = -18.0 * ease;
                        fly_scale = 1.0 + ease * 0.22;
                    }
                    WordEntrance::DropBounce => {
                        let bounce = (u * PI).sin() * (1.0 - u) * 3.5;
                        off_y = -32.0 * ease * dir + bounce * dir;
                        fly_scale = 1.0 + inv * inv * 0.16;
                    }
                    WordEntrance::ZoomSlam => {
                        // Literally flies forward through 3D Z-depth into its slot!
                        off_z = if word.punch { -36.0 * ease } else { 32.0 * ease };
                        fly_scale = 1.0 + (u * PI).sin() * 0.16;
                    }
                    WordEntrance::SpinWhip => {
                        fly_rot = 0.72 * ease * dir;
                        off_y = 14.0 * ease * dir;
                        fly_scale = 1.0 + ease * 0.24;
                    }
                    WordEntrance::WaveCascade => {
                        off_y = 14.0 * ease;
                        wave_amp = 2.6 * inv;
                        fly_scale = 1.0 + ease * 0.14;
                    }
                }
            } else if !is_exploding && is_singing && word.punch {
                wave_amp = 0.45 * bass;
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
                } else if word.punch {
                    mix(t.gold, t.bright, 0.55 + bass as f64 * 0.45)
                } else {
                    mix(t.accent, t.bright, 0.40 + bass as f64 * 0.45)
                };
                (c, 7)
            } else {
                (mix(t.bright, t.accent, afterglow * 0.35), 5)
            };

            let sung_u_cut = if is_singing {
                let frac = ((pos - word.start) / (word.end - word.start).max(0.06)).clamp(0.0, 1.0) as f32;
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
            if is_singing {
                wflags |= 2;
            }
            if do_glitch {
                wflags |= 4;
            }
            if word_prio >= 6 {
                wflags |= 8;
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
        }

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
        if self.style == CinemaStyle::Hyper {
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
            cut_flash: self.scene_cut_flash,
            kb_zoom: 1.08,
            kb_pan_x: 0.0,
            kb_pan_y: 0.0,
            bright_scale: 0.30,
            glitch_px,
            _pad2: 0.0,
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
        assert_eq!(st.lines[0].prop, PropKind::ChanelBag);
        // ChanelBag must wait until the exact word "Chanel" starts (word #2 at 0.76s)!
        assert!(
            (st.lines[0].prop_trigger_t.unwrap() - 0.76).abs() < 0.01,
            "expected prop trigger on 'Chanel' at 0.76s, got {:?}",
            st.lines[0].prop_trigger_t
        );
        assert!(matches!(st.lines[0].text_fx, TextFx::ChromeShine | TextFx::GoldHalo));
        assert_eq!(st.lines[1].ambient, Some(AmbientFx::MoneyRain));
        assert_eq!(st.lines[2].prop, PropKind::PlanetSaturn);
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
        assert!(
            st.particles.iter().any(|p| p.glyph == Some('$')),
            "expected persistent 3D world-space '$' money particles after 'rich' lyric"
        );
    }
}
