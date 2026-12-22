//! GPU-driven animation.
//!
//! Primitives tagged with an [`Anim`] are moved by the shaders from a per-frame time/bass
//! uniform, so between real redraws the window only needs [`crate::Window::request_present`]:
//! the last scene is submitted again with new uniforms, skipping layout, prepaint and paint.

use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicU32, Ordering},
};
use std::time::{Duration, Instant};

static EPOCH: OnceLock<Instant> = OnceLock::new();
static BASS_TARGET: AtomicU32 = AtomicU32::new(0);
static FPS_CAP: AtomicU32 = AtomicU32::new(0);
static BASS_SMOOTH: Mutex<(f32, Option<Instant>)> = Mutex::new((0.0, None));

/// Whether this platform's shaders animate tagged primitives. Where they don't, tagged
/// primitives draw static and callers must redraw to move them.
pub const SUPPORTED: bool = cfg!(any(target_os = "linux", target_os = "freebsd"));

/// Seconds on the shaders' animation clock.
pub fn time() -> f32 {
    EPOCH.get_or_init(Instant::now).elapsed().as_secs_f32()
}

/// Sets the bass level (0..=1) the shaders pulse with. Safe to call from any thread; the
/// renderer smooths it (fast attack, slow release) once per presented frame.
pub fn set_bass(level: f32) {
    let v = if level.is_finite() { level.clamp(0.0, 1.0) } else { 0.0 };
    BASS_TARGET.store(v.to_bits(), Ordering::Relaxed);
}

/// Caps how often a window redraws for animation it drives itself (frames requested by
/// `on_next_frame`, a dirty view or a pending present) while there is no recent input.
/// `0` follows the display's refresh rate.
pub fn set_fps_cap(fps: u32) {
    FPS_CAP.store(fps, Ordering::Relaxed);
}

/// The cap set with [`set_fps_cap`], 0 if there is none.
pub fn fps_cap() -> u32 {
    FPS_CAP.load(Ordering::Relaxed)
}

pub(crate) fn frame_interval() -> Option<Duration> {
    match FPS_CAP.load(Ordering::Relaxed) {
        0 => None,
        fps => Some(Duration::from_secs_f64(1.0 / fps as f64)),
    }
}

/// `(time, smoothed bass)` for the frame being rendered.
#[cfg_attr(not(any(target_os = "linux", target_os = "freebsd")), allow(dead_code))]
pub(crate) fn frame_uniforms() -> (f32, f32) {
    let target = f32::from_bits(BASS_TARGET.load(Ordering::Relaxed));
    let now = Instant::now();
    let mut g = BASS_SMOOTH.lock().unwrap_or_else(|e| e.into_inner());
    let dt = g.1.map_or(0.0, |t| now.duration_since(t).as_secs_f32().min(0.1));
    g.1 = Some(now);
    let rate = if target > g.0 { 34.0 } else { 9.5 };
    g.0 += (target - g.0) * (1.0 - (-dt * rate).exp());
    (time(), g.0)
}

/// How the shaders animate a primitive between frames.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Anim {
    /// Static.
    #[default]
    None,
    /// An equalizer bar: the quad is the bar's full column and its visible height swings
    /// between 25% and 100% (bars with different indices move out of step).
    EqBar(u8),
    /// Opacity breathes slowly between 22% and 32% of the color's alpha.
    Breathe,
    /// Opacity scales with the bass level: `alpha * (0.35 + 0.65 * bass)`.
    Bass,
    /// A progress fill: the quad is the whole track and its width is
    /// `(time - start) / span` of it, clamped to 0..=1. Solid backgrounds only.
    Progress {
        /// Animation time at which the fill is empty (see [`time`]).
        start: f32,
        /// Seconds of animation time from empty to full.
        span: f32,
    },
}

impl Anim {
    pub(crate) fn code(self) -> u32 {
        match self {
            Anim::None => 0,
            Anim::EqBar(i) => 1 | ((i as u32) << 8),
            Anim::Breathe => 2,
            Anim::Bass => 3,
            Anim::Progress { .. } => 4,
        }
    }
}
