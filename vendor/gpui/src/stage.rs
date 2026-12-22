//! Shader stages: a full GPU scene painted behind part of the window, and a camera "lens"
//! (bloom, chromatic aberration, grain, zoom punches, ...) over everything painted before it.
//!
//! [`crate::Window::paint_stage`] puts a [`Stage`] at the current z-index: what was painted
//! before it stays below, what is painted later goes on top. [`crate::Window::paint_lens`]
//! then films everything painted so far; whatever is painted after it (controls, menus) stays
//! crisp. At most one stage and one lens per frame.
//!
//! Only the Blade renderer draws them (see [`supported`]); elsewhere both
//! calls do nothing and callers must draw a fallback.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use crate::{AtlasTile, Bounds, Corners, DrawOrder, RenderImage, ScaledPixels};

static SUPPORTED: AtomicBool =
    AtomicBool::new(cfg!(any(target_os = "linux", target_os = "freebsd")));

/// Whether stages and lenses are drawn. On Windows this is known once the first window is
/// open: Blade needs a Vulkan driver.
pub fn supported() -> bool {
    SUPPORTED.load(Ordering::Relaxed)
}

#[cfg(target_os = "windows")]
pub(crate) fn set_supported(on: bool) {
    SUPPORTED.store(on, Ordering::Relaxed);
}

/// Spectrum bands a stage can react to.
pub const BANDS: usize = 24;
/// Palette colours a stage is lit with.
pub const COLORS: usize = 5;

/// Which world a [`StageLayer`] draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum StageScene {
    /// The picture as footage: moving shots, parallax, light leaks and dust.
    #[default]
    Footage = 0,
    /// The picture's colours as slow liquid.
    Liquid = 1,
    /// Northern lights over a lake; the picture is the moon.
    Aurora = 2,
    /// Flying through a tunnel of light.
    Warp = 3,
    /// The picture as a spinning record inside a ring of sound.
    Halo = 4,
    /// Synthwave: a sun, mountains made of the spectrum and an endless grid.
    Neon = 5,
    /// Rain running down a window in front of city lights.
    Rain = 6,
    /// The picture through a kaleidoscope.
    Kaleido = 7,
}

impl StageScene {
    pub(crate) const COUNT: usize = 8;

    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub(crate) fn entry(self) -> &'static str {
        match self {
            Self::Footage => "fs_footage",
            Self::Liquid => "fs_liquid",
            Self::Aurora => "fs_aurora",
            Self::Warp => "fs_warp",
            Self::Halo => "fs_halo",
            Self::Neon => "fs_neon",
            Self::Rain => "fs_rain",
            Self::Kaleido => "fs_kaleido",
        }
    }
}

/// What drives a stage's shaders this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StageMotion {
    /// The scene's own clock, in seconds, at the moment it is painted.
    pub time: f32,
    /// How fast that clock runs between redraws (0 = frozen).
    pub rate: f32,
    /// Distance travelled: like `time`, but it surges with the music.
    pub travel: f32,
    /// Beat envelope: 1 on the beat, falling to 0.
    pub beat: f32,
    /// Smoothed level of the low end, 0..=1.
    pub bass: f32,
    /// Smoothed level of voices and guitars, 0..=1.
    pub mid: f32,
    /// Smoothed level of cymbals and air, 0..=1.
    pub high: f32,
    /// Slow loudness of the passage, 0..=1.
    pub energy: f32,
    /// A number per song (or per shot), so scenes differ.
    pub seed: f32,
    /// Seconds since the scene appeared.
    pub age: f32,
    /// Position in the song, 0..=1.
    pub progress: f32,
    /// 1 while the picture itself is the star, 0 while text needs the middle of the frame.
    pub focus: f32,
    /// Footage framing: centre (0..=1), zoom and roll (radians).
    pub shot: [f32; 4],
    /// Spectrum, low to high, 0..=1.
    pub bands: [f32; BANDS],
}

impl Default for StageMotion {
    fn default() -> Self {
        Self {
            time: 0.,
            rate: 0.,
            travel: 0.,
            beat: 0.,
            bass: 0.,
            mid: 0.,
            high: 0.,
            energy: 0.,
            seed: 0.,
            age: 100.,
            progress: 0.,
            focus: 0.,
            shot: [0.5, 0.5, 1., 0.],
            bands: [0.; BANDS],
        }
    }
}

/// One scene of a [`Stage`]. A second one on top with `alpha` below 1 crossfades to it.
#[derive(Clone)]
pub struct StageLayer {
    /// What to draw.
    pub scene: StageScene,
    /// Opacity of the whole layer.
    pub alpha: f32,
    /// How it moves.
    pub motion: StageMotion,
    /// Linear RGB, most important first.
    pub palette: [[f32; 3]; COLORS],
    /// The picture, sharp.
    pub image: Option<Arc<RenderImage>>,
    /// The same picture, small and heavily blurred.
    pub soft: Option<Arc<RenderImage>>,
}

/// A shader scene to paint with [`crate::Window::paint_stage`].
#[derive(Clone, Default)]
pub struct Stage {
    /// Bottom to top.
    pub layers: Vec<StageLayer>,
    /// Render scale: 1 = every pixel, 0.5 = a quarter of them (soft scenes don't show it).
    pub quality: f32,
    /// Darkens the result, 0..=1.
    pub dim: f32,
    /// Opacity over whatever was painted before.
    pub opacity: f32,
}

/// Camera effects over everything painted so far, see [`crate::Window::paint_lens`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lens {
    /// Colour fringes toward the edges, in fractions of the frame (0.004 is strong).
    pub aberration: f32,
    /// Glow around bright things, 0..=1.5.
    pub bloom: f32,
    /// Film grain, 0..=1.
    pub grain: f32,
    /// Darkened corners, 0..=1.
    pub vignette: f32,
    /// Camera zoom, 1 = none.
    pub zoom: f32,
    /// Camera offset in fractions of the frame.
    pub shake: [f32; 2],
    /// Camera roll in radians.
    pub roll: f32,
    /// Height of each black bar in fractions of the frame.
    pub letterbox: f32,
    /// Overexposure, 0..=1.
    pub flash: f32,
    /// Tape damage, 0..=1.
    pub vhs: f32,
    /// 1 = natural, 0 = black and white.
    pub saturation: f32,
    /// 1 = natural.
    pub contrast: f32,
    /// Warm highlights and cool shadows, 0..=1.
    pub warmth: f32,
    /// Motion streaks from the centre, 0..=1.
    pub radial: f32,
    /// Fades the frame to black, 0..=1.
    pub fade: f32,
}

impl Default for Lens {
    fn default() -> Self {
        Self {
            aberration: 0.,
            bloom: 0.,
            grain: 0.,
            vignette: 0.,
            zoom: 1.,
            shake: [0., 0.],
            roll: 0.,
            letterbox: 0.,
            flash: 0.,
            vhs: 0.,
            saturation: 1.,
            contrast: 1.,
            warmth: 0.,
            radial: 0.,
            fade: 0.,
        }
    }
}

/// A [`StageLayer`] with its pictures in the atlas.
#[cfg_attr(target_os = "macos", allow(dead_code))]
#[derive(Clone)]
pub(crate) struct PlacedLayer {
    pub scene: StageScene,
    pub alpha: f32,
    pub motion: StageMotion,
    pub palette: [[f32; 3]; COLORS],
    pub image: Option<AtlasTile>,
    pub soft: Option<AtlasTile>,
}

/// A [`Stage`] in the scene, at its z-index.
#[cfg_attr(target_os = "macos", allow(dead_code))]
#[derive(Clone)]
pub(crate) struct PlacedStage {
    /// Primitives of a lower order are below it.
    pub order: DrawOrder,
    pub bounds: Bounds<ScaledPixels>,
    pub corner_radii: Corners<ScaledPixels>,
    pub layers: Vec<PlacedLayer>,
    pub quality: f32,
    pub dim: f32,
    pub opacity: f32,
    /// `anim::time()` when it was painted.
    pub painted_at: f32,
}
