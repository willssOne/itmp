//! Films: whole pictures made on the GPU from a scene written in WGSL, the words painted for it
//! and a camera, for music videos.
//!
//! Unlike a [`crate::stage`], a film's scene gets the words as a texture, so letters can be
//! printed on things, light them up or be bent by them; it can keep textures between frames
//! ([`FilmScene::memory`]), and its light may be brighter than white until the camera's bloom
//! and tone mapping. [`crate::Window::paint_film`] puts the finished picture at the current
//! z-index over the whole window. At most one film per frame.
//!
//! Only the Blade renderer draws them (see [`supported`]).

use std::{
    fmt,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::{
    AtlasTile, DrawOrder, RenderImage,
    scene::Scene,
    stage::{COLORS, StageMotion},
};

/// Whether this platform draws films.
pub fn supported() -> bool {
    crate::stage::supported()
}

/// Numbers a scene's painter can hand its shader.
pub const NOTES: usize = 16;

/// Seconds one film takes to dissolve into the next.
pub const DISSOLVE: f32 = 0.9;

static BUSY: AtomicBool = AtomicBool::new(false);
static READY: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

/// Whether `scene` can be shown at once. It has to be compiled first, which takes a moment and
/// starts when it is painted, or named as [`Film::next`].
pub fn is_ready(scene: &FilmScene) -> bool {
    READY
        .lock()
        .is_ok_and(|ready| ready.contains(&scene.name))
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) fn set_ready(scene: Option<&FilmScene>) {
    if let Ok(mut ready) = READY.lock() {
        match scene {
            Some(scene) => ready.push(scene.name),
            None => ready.clear(),
        }
    }
}

/// Whether the renderer still has something to show on its own: a scene being made ready, or a
/// dissolve. Keep painting while it does.
pub fn busy() -> bool {
    BUSY.load(Ordering::Relaxed)
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) fn set_busy(busy: bool) {
    BUSY.store(busy, Ordering::Relaxed);
}

/// A scene: WGSL that is compiled together with `film_core.wgsl`.
#[derive(Debug)]
pub struct FilmScene {
    /// Its name; two scenes with the same name are the same.
    pub name: &'static str,
    /// The WGSL.
    pub source: &'static str,
    /// Its fragment function.
    pub entry: &'static str,
    /// Passes whose results are kept for the next frame, at most five, drawn in this order.
    pub memory: &'static [FilmMemory],
    /// Points of light drawn over the picture.
    pub points: Option<FilmPoints>,
    /// A 16-bit PNG with numbers the scene looks things up in, like the shape of a car: its
    /// `t_model`.
    pub model: Option<&'static [u8]>,
    /// Render scale: 1 = every pixel. Soft scenes don't show less.
    pub quality: f32,
    /// The most pixels worth drawing, in millions; larger windows are drawn smaller.
    pub detail: f32,
}

/// A pass of a [`FilmScene`] that sees its own last result.
#[derive(Clone, Copy, Debug)]
pub struct FilmMemory {
    /// Its fragment function.
    pub entry: &'static str,
    /// Its texture's size.
    pub size: MemorySize,
    /// How often it runs per frame.
    pub steps: u32,
}

/// Size of a [`FilmMemory`]'s texture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MemorySize {
    /// A share of the frame's width and height.
    Share(f32),
    /// Pixels.
    Fixed(u32, u32),
}

/// Quads (four corners each) added up as light on a [`FilmScene`].
#[derive(Clone, Copy, Debug)]
pub struct FilmPoints {
    /// The vertex function, given `vertex_index` 0..4 and `instance_index`.
    pub vertex: &'static str,
    /// The fragment function.
    pub fragment: &'static str,
    /// How many.
    pub count: u32,
}

/// The camera: bloom, tone and movement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilmCamera {
    /// Brightness, 1 = as is.
    pub exposure: f32,
    /// Offset in fractions of the frame.
    pub shake: [f32; 2],
    /// 1 = none.
    pub zoom: f32,
    /// Radians.
    pub roll: f32,
    /// Colour fringes toward the edges.
    pub aberration: f32,
    /// Glow around bright things.
    pub bloom: f32,
    /// Long lines through bright lamps.
    pub streak: f32,
    /// Film grain.
    pub grain: f32,
    /// Darkened corners.
    pub vignette: f32,
    /// Height of each black bar in fractions of the frame.
    pub letterbox: f32,
    /// Overexposure.
    pub flash: f32,
    /// Tape damage.
    pub vhs: f32,
    /// 1 = natural, 0 = black and white.
    pub saturation: f32,
    /// 1 = natural.
    pub contrast: f32,
    /// Warm highlights and cool shadows.
    pub warmth: f32,
    /// Motion streaks from the centre.
    pub radial: f32,
    /// Fades to black.
    pub fade: f32,
    /// Red glow around highlights.
    pub halation: f32,
}

impl Default for FilmCamera {
    fn default() -> Self {
        Self {
            exposure: 1.,
            shake: [0.; 2],
            zoom: 1.,
            roll: 0.,
            aberration: 0.,
            bloom: 1.,
            streak: 0.,
            grain: 0.,
            vignette: 0.,
            letterbox: 0.,
            flash: 0.,
            vhs: 0.,
            saturation: 1.,
            contrast: 1.,
            warmth: 0.,
            radial: 0.,
            fade: 0.,
            halation: 0.,
        }
    }
}

/// How the show stands this moment, beyond a [`StageMotion`]. See `film_core.wgsl` for each.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilmShow {
    /// Seconds this frame took.
    pub dt: f32,
    /// The shot's number, its age, the line's age and how much of a hook plays.
    pub cut: [f32; 4],
    /// Beats and words so far, the word's age and the snare.
    pub hit: [f32; 4],
    /// Where the words are: left, top, right, bottom.
    pub text_box: [f32; 4],
    /// How much text there is.
    pub text: f32,
    /// How much of a title card there is.
    pub title: f32,
    /// Heat, the beat clock, the shot's number eased.
    pub pace: [f32; 3],
    /// What is left of a dissolve between two shots, 1..=0; see [`Film::soft_cuts`].
    pub dissolve: f32,
    /// The jump's length, its clock and how hard the drums go.
    pub dance: [f32; 3],
    /// From the scene's painter.
    pub notes: [f32; NOTES],
    /// The choices picked for the scene's options, by number.
    pub knobs: [f32; 4],
}

impl Default for FilmShow {
    fn default() -> Self {
        Self {
            dt: 0.,
            cut: [0., 0., 100., 0.],
            hit: [0., 0., 100., 0.],
            text_box: [0.5; 4],
            text: 0.,
            title: 0.,
            pace: [0.; 3],
            dissolve: 0.,
            dance: [0.5, 0., 0.],
            notes: [0.; NOTES],
            knobs: [0.; 4],
        }
    }
}

/// A picture among the words. It is premultiplied RGBA, unlike other [`RenderImage`]s.
#[derive(Clone)]
pub struct FilmCard {
    /// The picture.
    pub image: Arc<RenderImage>,
    /// Where it lies: x, y, width and height in a space of its own...
    pub place: [f32; 4],
    /// ...which this takes to the window's device pixels: x' = a x + c y + e, y' = b x + d y + f.
    pub turn: [f32; 6],
    /// Its opacity.
    pub alpha: f32,
}

/// How a film takes the place of the one before.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum FilmArrival {
    /// From one frame to the next.
    Cut,
    /// Through black, so the words of the two never lie over each other.
    Dip,
    /// The old picture fades over the new one.
    #[default]
    Dissolve,
}

impl FilmArrival {
    pub(crate) fn secs(self) -> f32 {
        match self {
            Self::Cut => 0.,
            Self::Dip => 0.7,
            Self::Dissolve => DISSOLVE,
        }
    }
}

/// What to show with [`crate::Window::paint_film`].
#[derive(Clone)]
pub struct Film {
    /// The scene.
    pub scene: &'static FilmScene,
    /// A new number starts the scene afresh, in place of what was on screen.
    pub take: u64,
    /// How a new take gets on screen.
    pub arrival: FilmArrival,
    /// Nothing changed since the last frame of this take: show that one again.
    pub still: bool,
    /// The clock and the music.
    pub motion: StageMotion,
    /// Everything else that moves.
    pub show: FilmShow,
    /// Linear RGB, most important first.
    pub palette: [[f32; 3]; COLORS],
    /// The cover, sharp.
    pub image: Option<Arc<RenderImage>>,
    /// The cover, small and heavily blurred.
    pub soft: Option<Arc<RenderImage>>,
    /// The camera.
    pub camera: FilmCamera,
    /// Brightness the camera lays the words over the scene with; `None` if the scene shows them.
    pub words: Option<f32>,
    /// Counts the shots that began with a dissolve instead of a cut.
    pub soft_cuts: u64,
    /// Share of full resolution to draw at.
    pub speed: f32,
    /// Pictures on top of the painted words, bottom to top.
    pub cards: Vec<FilmCard>,
    /// Opacity over whatever was painted before.
    pub opacity: f32,
    /// A scene that may be shown soon, to get it ready.
    pub next: Option<&'static FilmScene>,
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) struct PlacedCard {
    pub tile: AtlasTile,
    pub place: [f32; 4],
    pub turn: [f32; 6],
    pub alpha: f32,
}

/// A [`Film`] in the scene, at its z-index, with everything it needs in the atlas.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) struct PlacedFilm {
    /// Differs between paints, so that presenting a frame twice doesn't play it twice.
    pub serial: u64,
    pub film: Film,
    pub words: Scene,
    pub image: Option<AtlasTile>,
    pub soft: Option<AtlasTile>,
    pub cards: Vec<PlacedCard>,
}

/// A film and the order it is drawn at: primitives of a lower order are below it.
pub(crate) type FilmAt = (Arc<PlacedFilm>, DrawOrder);

impl fmt::Debug for PlacedFilm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PlacedFilm({})", self.film.scene.name)
    }
}
