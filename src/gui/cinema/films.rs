//! The worlds Cinema films a song in: a scene in WGSL each, with the camera, the lettering and
//! the pace that go with it.

use gpui::film::{FilmCamera, FilmMemory, FilmPoints, FilmScene, MemorySize};

use super::director::Style;
use super::tune::Knob;
use super::kinetic::{Face, Lettering};

/// Who sets the words of a [`Reel`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cast {
    /// Moving type.
    Type,
    /// Paper, pasted up in stop motion: Xerox's and Fly Poster's.
    Zine,
    Posters,
}

/// One world.
#[derive(Debug)]
pub struct Reel {
    pub scene: FilmScene,
    pub camera: FilmCamera,
    /// Brightness the words are laid over the scene with; `None` if the scene shows them itself.
    pub words: Option<f32>,
    pub cast: Cast,
    pub letters: Lettering,
    /// How much of the camera's jolts it takes.
    pub shake: f32,
    /// How much of the flash on hard cuts it shows.
    pub flash: f32,
    /// How long its shots last, against the usual.
    pub hold: f32,
    /// Whether shots dissolve into each other; by the song's heat if `None`.
    pub soft: Option<bool>,
    /// Drawings a second, for stop motion.
    pub fps: Option<f32>,
    /// What the listener can change about it, at most four.
    pub options: &'static [Knob],
    /// Its first choice of shots is real footage: the song's music video.
    pub footage: bool,
}

impl Reel {
    pub fn key(&self) -> &'static str {
        self.scene.name
    }

    /// Whether it cuts to the song's music video, with these options.
    pub fn is_filmed(&self, knobs: &[f32; 4]) -> bool {
        self.footage && knobs[0] == 0.
    }

    /// Painted on paper instead of set in type.
    pub fn is_paper(&self) -> bool {
        matches!(self.cast, Cast::Zine | Cast::Posters)
    }
}

const PLAIN: FilmCamera = FilmCamera {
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
};
pub const FILM: FilmCamera =
    FilmCamera { halation: 1., grain: 0.36, vignette: 0.42, warmth: 0.35, aberration: 0.0009, contrast: 1.05, saturation: 1.08, ..PLAIN };
pub const CLEAN: FilmCamera = FilmCamera { bloom: 0.7, grain: 0.1, vignette: 0.25, ..PLAIN };
pub const DREAM: FilmCamera = FilmCamera {
    bloom: 2.2,
    halation: 1.6,
    grain: 0.18,
    vignette: 0.35,
    warmth: 0.25,
    aberration: 0.0012,
    contrast: 0.96,
    saturation: 1.1,
    ..PLAIN
};
pub const VHS: FilmCamera = FilmCamera { bloom: 1.2, vhs: 1., grain: 0.5, vignette: 0.45, contrast: 0.96, saturation: 1.22, ..PLAIN };
pub const NOIR: FilmCamera = FilmCamera { grain: 0.75, vignette: 0.7, saturation: 0., contrast: 1.16, ..PLAIN };
const ANAMORPHIC: FilmCamera =
    FilmCamera { bloom: 1.2, halation: 0.8, streak: 0.5, grain: 0.3, vignette: 0.4, warmth: 0.2, aberration: 0.0014, contrast: 1.06, saturation: 1.1, ..PLAIN };
const NEON: FilmCamera = FilmCamera { bloom: 1.9, halation: 0.6, grain: 0.12, vignette: 0.35, aberration: 0.0014, contrast: 1.1, saturation: 1.5, ..PLAIN };
const GOLDEN: FilmCamera = FilmCamera { bloom: 1.5, halation: 1.5, grain: 0.28, vignette: 0.38, warmth: 1.1, contrast: 1.02, saturation: 1.05, ..PLAIN };
const COLD: FilmCamera = FilmCamera { grain: 0.3, vignette: 0.45, warmth: -0.9, contrast: 1.08, saturation: 0.85, ..PLAIN };
const FADED: FilmCamera = FilmCamera { bloom: 1.1, grain: 0.5, vignette: 0.25, warmth: 0.6, contrast: 0.8, saturation: 0.75, ..PLAIN };
const BLEACH: FilmCamera = FilmCamera { grain: 0.6, vignette: 0.5, warmth: 0.1, contrast: 1.3, saturation: 0.45, ..PLAIN };
const HOME: FilmCamera =
    FilmCamera { bloom: 1.2, halation: 1.6, grain: 0.95, vignette: 0.6, warmth: 0.85, aberration: 0.0018, vhs: 0.25, contrast: 0.94, saturation: 1.15, ..PLAIN };

/// Crushed blacks, cold metal and next to no colour.
const SILVER: FilmCamera =
    FilmCamera { bloom: 1.25, halation: 0.1, grain: 0.42, vignette: 0.6, warmth: -0.55, aberration: 0.0006, contrast: 1.36, saturation: 0.16, ..PLAIN };

/// The film stock of a look picked by hand; none for the scene's own.
pub fn stock(look: &str) -> Option<FilmCamera> {
    Some(match look {
        "film" => FILM,
        "clean" => CLEAN,
        "dream" => DREAM,
        "vhs" => VHS,
        "noir" => NOIR,
        "anamorphic" => ANAMORPHIC,
        "neon" => NEON,
        "golden" => GOLDEN,
        "cold" => COLD,
        "faded" => FADED,
        "bleach" => BLEACH,
        "home" => HOME,
        "silver" => SILVER,
        _ => return None,
    })
}

const fn memory(entry: &'static str, size: MemorySize) -> FilmMemory {
    FilmMemory { entry, size, steps: 1 }
}

/// What most reels share.
const BASE: Reel = Reel {
    scene: FilmScene { name: "", source: "", entry: "", memory: &[], points: None, model: None, quality: 1., detail: 3.7 },
    camera: FILM,
    words: None,
    cast: Cast::Type,
    letters: Lettering::PLAIN,
    shake: 0.5,
    flash: 1.,
    hold: 1.,
    soft: None,
    fps: None,
    options: &[],
    footage: false,
};

macro_rules! scene {
    ($name:literal, $file:literal, $entry:literal, $($field:ident: $value:expr),* $(,)?) => {
        FilmScene { $($field: $value,)* ..FilmScene {
            name: $name, source: include_str!(concat!("scenes/", $file, ".wgsl")), entry: $entry,
            memory: &[], points: None, model: None, quality: 1., detail: 3.7,
        } }
    };
}

/// A flight through thunderclouds in the cover's light; lightning strikes on the drums.
pub static STORM: Reel = Reel {
    scene: scene!("storm", "storm", "fs_storm",
        memory: &[memory("fs_storm_mind", MemorySize::Fixed(32, 1)), memory("fs_storm_cloud", MemorySize::Share(0.42))]),
    camera: FilmCamera { grain: 0.18, bloom: 1.2, ..FILM },
    words: Some(2.4),
    shake: 0.45,
    hold: 2.2,
    soft: Some(false),
    options: &[
        Knob { key: "strikes", name: "Lightning", choices: &["With the drums", "Constant", "Rare", "None"] },
        Knob { key: "speed", name: "Flight", choices: &["Steady", "Fast", "Drifting"] },
        Knob { key: "clouds", name: "Clouds", choices: &["Canyon", "Open sky", "Narrow"] },
    ],
    ..BASE
};

/// Chasing a black coupe down the night expressway: headlights on the asphalt, lamps and billboards flying past, and the hook takes you into the tunnel.
pub static NIGHT_DRIVE: Reel = Reel {
    scene: scene!("nightdrive", "nightdrive", "fs_nightdrive",
        memory: &[memory("fs_nightdrive_state", MemorySize::Fixed(4, 1))], model: Some(include_bytes!("scenes/coupe.png"))),
    camera: FilmCamera { grain: 0.11, bloom: 0.85, halation: 0.5, vignette: 0.34, warmth: 0.1, aberration: 0.0006, contrast: 1.05, ..FILM },
    letters: Lettering {
        at: [0.5, 0.25],
        room: [0.76, 0.33],
        hook_at: [0.5, 0.265],
        hook_room: [0.74, 0.4],
        backing: 0.5,
        title: [0.5, 0.27],
        white: 0xfff4e8,
        fixed: true,
        ..Lettering::PLAIN
    },
    shake: 0.3,
    hold: 1.15,
    options: &[
        Knob { key: "route", name: "Route", choices: &["Expressway", "Tunnel", "Mountain"] },
        Knob { key: "weather", name: "Weather", choices: &["Clear", "Rain", "Fog", "Snow"] },
        Knob { key: "view", name: "View", choices: &["Changing", "Behind", "Hood"] },
        Knob { key: "lights", name: "Lights", choices: &["Cover", "Sodium", "White"] },
    ],
    ..BASE
};

/// The words are liquid metal.
pub static MERCURY: Reel = Reel {
    scene: scene!("mercury", "mercury", "fs_mercury", memory: &[
        memory("fs_mercury_a", MemorySize::Share(0.5)),
        memory("fs_mercury_w", MemorySize::Share(0.5)),
        memory("fs_mercury_c", MemorySize::Fixed(8, 1)),
        memory("fs_mercury_m", MemorySize::Share(0.5)),
        memory("fs_mercury_f", MemorySize::Share(0.8)),
    ]),
    camera: FilmCamera { grain: 0.08, bloom: 0.9, vignette: 0.3, ..CLEAN },
    letters: Lettering { scale: 1.16, room: [0.84, 0.56], hook_room: [0.84, 0.68], ..Lettering::PLAIN },
    shake: 0.6,
    options: &[
        Knob { key: "metal", name: "Metal", choices: &["Chrome", "Gold", "Rose gold", "Blue steel", "Cover"] },
        Knob { key: "thorns", name: "Thorns", choices: &["In hooks", "Always", "Never"] },
        Knob { key: "drops", name: "Drops", choices: &["Some", "Heavy", "None"] },
        Knob { key: "balloon", name: "Balloon", choices: &["On", "Off"] },
    ],
    ..BASE
};

/// A wall of old televisions; the words are on the big one.
pub static BROADCAST: Reel = Reel {
    scene: scene!("broadcast", "broadcast", "fs_broadcast", quality: 0.82),
    camera: FilmCamera { bloom: 0.9, halation: 0.5, grain: 0.14, vignette: 0.36, aberration: 0.0004, ..FILM },
    letters: Lettering {
        upper: true,
        at: [0.5, 0.5],
        room: [0.78, 0.64],
        hook_at: [0.5, 0.5],
        hook_room: [0.75, 0.64],
        hook_leading: 0.9,
        scale: 1.3,
        title: [0.5, 0.5],
        backing: 0.89,
        fixed: true,
        ..Lettering::PLAIN
    },
    shake: 0.4,
    options: &[
        Knob { key: "channel", name: "Channels", choices: &["Mixed", "Cover", "Static", "Test cards"] },
        Knob { key: "sets", name: "Sets", choices: &["Mixed", "Wood", "Black", "Orange"] },
        Knob { key: "glow", name: "Words", choices: &["White", "Green", "Amber"] },
        Knob { key: "camera", name: "Camera", choices: &["Moving", "Front", "Close"] },
    ],
    ..BASE
};

/// The cover as a cloud of sparks that gathers into the words.
pub static SWARM: Reel = Reel {
    scene: scene!("swarm", "swarm", "fs_swarm", memory: &[
        memory("fs_swarm_state", MemorySize::Fixed(1, 1)),
        memory("fs_swarm_cam", MemorySize::Fixed(1, 1)),
        memory("fs_swarm_fwd", MemorySize::Fixed(1, 1)),
        memory("fs_swarm_lum", MemorySize::Fixed(1, 1)),
    ], points: Some(FilmPoints { vertex: "vs_swarm", fragment: "fs_swarm_dot", count: 296_704 })),
    camera: FilmCamera { grain: 0.12, bloom: 0.8, ..FILM },
    words: Some(2.2),
    letters: Lettering { verse: Style::Still, hook: Style::Still, ..Lettering::PLAIN },
    shake: 0.6,
    options: &[
        Knob { key: "burn", name: "Sparks", choices: &["Cover", "Embers", "Ice", "Stars"] },
        Knob { key: "hook", name: "Hooks", choices: &["Tunnel", "Stay outside"] },
        Knob { key: "dust", name: "Dust", choices: &["Some", "Thick", "None"] },
        Knob { key: "size", name: "Size", choices: &["Fine", "Coarse"] },
    ],
    ..BASE
};

/// A photocopied zine, pasted up word by word.
pub static XEROX: Reel = Reel {
    scene: scene!("xerox", "xerox", "fs_xerox", memory: &[memory("fs_xerox_table", MemorySize::Fixed(23, 4))]),
    camera: FilmCamera { bloom: 0.05, grain: 0., vignette: 0.12, aberration: 0.0002, contrast: 1.02, saturation: 1.1, ..CLEAN },
    words: Some(2.),
    cast: Cast::Zine,
    shake: 0.,
    fps: Some(24.),
    options: &[
        Knob { key: "paper", name: "Paper", choices: &["White", "Black", "Kraft", "Cover"] },
        Knob { key: "screen", name: "Screen", choices: &["Normal", "Coarse", "Fine"] },
        Knob { key: "lamp", name: "Copier light", choices: &["Now and then", "Always", "Never"] },
    ],
    ..BASE
};

/// The cover is wet paint: kicks stir it and the letters press into it.
pub static WET_PAINT: Reel = Reel {
    scene: scene!("ink", "ink", "fs_ink", memory: &[
        FilmMemory { entry: "fs_ink_flow", size: MemorySize::Fixed(480, 270), steps: 2 },
        memory("fs_ink_melt", MemorySize::Share(0.5)),
        memory("fs_ink_trail", MemorySize::Share(0.5)),
    ]),
    camera: FilmCamera { grain: 0.2, bloom: 0.9, ..FILM },
    words: Some(2.5),
    options: &[
        Knob { key: "stir", name: "Stirring", choices: &["Normal", "Wild", "Gentle"] },
        Knob { key: "paint", name: "Paint", choices: &["Oil", "Thick", "Thin"] },
        Knob { key: "shine", name: "Shine", choices: &["Glossy", "Matte", "Wet"] },
    ],
    ..BASE
};

/// A street wall of gig posters: every line is pasted up fresh and torn off again.
pub static FLY_POSTER: Reel = Reel {
    scene: scene!("poster", "poster", "fs_poster",),
    camera: FilmCamera { bloom: 0.12, grain: 0.1, vignette: 0.14, contrast: 1.02, ..CLEAN },
    cast: Cast::Posters,
    shake: 0.,
    fps: Some(24.),
    options: &[
        Knob { key: "inks", name: "Inks", choices: &["Cover", "Red and black", "Acid", "Blue and orange", "Grey"] },
        Knob { key: "light", name: "Light", choices: &["Flash", "Street lamp", "Dusk"] },
        Knob { key: "paper", name: "Paper", choices: &["Creased", "Worn out", "Smooth"] },
    ],
    ..BASE
};

/// The cover and the words are dragged over a scanner's glass while the lamp runs: stretched, waved, torn, and burnt in row by row.
pub static SCANNER: Reel = Reel {
    scene: scene!("scanner", "scanner", "fs_scanner", memory: &[
        memory("fs_scanner_state", MemorySize::Fixed(4, 1)),
        memory("fs_scanner_page", MemorySize::Share(1.)),
        memory("fs_scanner_type", MemorySize::Share(1.)),
    ]),
    camera: FilmCamera { bloom: 0.55, halation: 0.1, grain: 0.08, vignette: 0.12, aberration: 0., contrast: 1.06, saturation: 1.05, exposure: 1.0, ..CLEAN },
    letters: Lettering {
        verse: Style::Still,
        hook: Style::Still,
        at: [0.34, 0.5],
        room: [0.58, 0.5],
        hook_at: [0.5, 0.5],
        hook_room: [0.84, 0.44],
        hook_leading: 1.08,
        scale: 1.1,
        backing: 0.9,
        hook_face: Some(Face::Anton),
        accent: None,
        title: [0.5, 0.5],
        ..Lettering::PLAIN
    },
    shake: 0.15,
    hold: 1.2,
    soft: Some(false),
    options: &[
        Knob { key: "lid", name: "Lid", choices: &["Black", "White", "Cover"] },
        Knob { key: "drag", name: "Drag", choices: &["Normal", "Gentle", "Wild"] },
        Knob { key: "ink", name: "Ink", choices: &["Colour", "Grey", "One ink"] },
    ],
    flash: 0.,
    ..BASE
};

/// The song as a black and white manga page: your cover inked into slamming panels, the lyrics in speech bubbles, the hook as a full-page splash.
pub static MANGA: Reel = Reel {
    scene: scene!("manga", "manga", "fs_manga", memory: &[
        memory("fs_manga_state", MemorySize::Fixed(10, 1)),
        memory("fs_manga_near_x", MemorySize::Share(0.5)),
        memory("fs_manga_near", MemorySize::Share(0.5)),
        memory("fs_manga_flat", MemorySize::Fixed(1000, 1000)),
        memory("fs_manga_ink", MemorySize::Fixed(1000, 1000)),
    ]),
    camera: FilmCamera { bloom: 0.0, halation: 0., grain: 0.0, vignette: 0.0, aberration: 0.0, contrast: 1.0, saturation: 1.0, warmth: 0.0, exposure: 1.0, ..CLEAN },
    letters: Lettering {
        verse: Style::Still,
        hook: Style::Still,
        at: [0.5, 0.47],
        room: [0.42, 0.52],
        hook_at: [0.5, 0.47],
        hook_room: [0.82, 0.66],
        hook_leading: 1.1,
        leading: 1.34,
        scale: 0.95,
        backing: 0.91,
        upper: true,
        face: Face::Marker,
        hook_face: Some(Face::Anton),
        accent: Some(Face::Anton),
        title: [0.5, 0.74],
        tint: Some(0xff0000),
        fixed: true,
        ..Lettering::PLAIN
    },
    shake: 0.,
    soft: Some(false),
    fps: Some(24.),
    options: &[
        Knob { key: "ink", name: "Ink", choices: &["Cover", "Black", "Red", "Night"] },
        Knob { key: "tone", name: "Tone", choices: &["Dots", "Lines", "Hatching"] },
        Knob { key: "layout", name: "Layout", choices: &["Pages", "Splash", "Strips"] },
    ],
    flash: 0.,
    ..BASE
};

/// A photographer's contact sheet on a light table: your cover as rows of film frames, ringed in grease pencil, with the lyrics written on the film.
pub static CONTACT_SHEET: Reel = Reel {
    scene: scene!("contact", "contact", "fs_contact", memory: &[
        memory("fs_contact_state", MemorySize::Fixed(8, 1)),
        memory("fs_contact_sharp", MemorySize::Share(1.)),
    ]),
    camera: FilmCamera { bloom: 0.22, halation: 0.12, grain: 0.1, vignette: 0.22, aberration: 0.0002, contrast: 1.0, saturation: 1.05, exposure: 1.0, warmth: 0.0, ..CLEAN },
    letters: Lettering {
        verse: Style::Still,
        hook: Style::Still,
        at: [0.5, 0.47],
        room: [0.43, 0.44],
        hook_at: [0.5, 0.47],
        hook_room: [0.8, 0.6],
        hook_leading: 1.02,
        leading: 1.22,
        scale: 1.0,
        backing: 0.91,
        upper: true,
        face: Face::Marker,
        hook_face: Some(Face::Anton),
        accent: Some(Face::Marker),
        title: [0.5, 0.5],
        tint: Some(0xff0000),
        fixed: true,
        ..Lettering::PLAIN
    },
    shake: 0.15,
    soft: Some(false),
    fps: Some(24.),
    options: &[
        Knob { key: "film", name: "Film", choices: &["B&W", "Colour", "Negative", "Redscale"] },
        Knob { key: "pencil", name: "Pencil", choices: &["Red", "Yellow", "White", "None"] },
        Knob { key: "table", name: "Table", choices: &["Lit", "Dark"] },
    ],
    flash: 0.,
    ..BASE
};

/// The cover rebuilt as a stained glass window in a black cathedral, its pieces lighting with the music, with the lyrics in leaded glass.
pub static CATHEDRAL: Reel = Reel {
    scene: scene!("glass", "glass", "fs_glass", memory: &[
        memory("fs_glass_seed", MemorySize::Fixed(24, 80)),
        memory("fs_glass_label", MemorySize::Fixed(512, 512)),
        memory("fs_glass_h", MemorySize::Fixed(512, 512)),
        memory("fs_glass_d", MemorySize::Fixed(512, 512)),
        memory("fs_glass_air", MemorySize::Share(0.34)),
    ]),
    camera: FilmCamera { bloom: 0.85, halation: 0.5, grain: 0.16, vignette: 0.3, warmth: 0.05, aberration: 0.0004, contrast: 1.06, saturation: 1.08, exposure: 1.0, ..FILM },
    letters: Lettering {
        verse: Style::Still,
        hook: Style::Still,
        at: [0.29, 0.47],
        room: [0.45, 0.62],
        hook_at: [0.5, 0.79],
        hook_room: [0.9, 0.285],
        hook_leading: 1.06,
        backing: 0.972,
        hook_face: Some(Face::Anton),
        accent: Some(Face::Black),
        title: [0.5, 0.8],
        fixed: true,
        ..Lettering::PLAIN
    },
    shake: 0.25,
    options: &[
        Knob { key: "window", name: "Window", choices: &["Lancet", "Triple", "Rose"] },
        Knob { key: "light", name: "Light", choices: &["Night", "Dawn", "Candles"] },
        Knob { key: "pieces", name: "Pieces", choices: &["Fine", "Bold"] },
        Knob { key: "lead", name: "Lead", choices: &["Black", "Gilded"] },
    ],
    ..BASE
};

/// The lyrics as custom rap jewellery: letters packed with real cut diamonds in polished metal, and the cover as a swinging pendant on a Cuban link chain.
pub static ICED: Reel = Reel {
    scene: scene!("iced", "iced", "fs_iced", memory: &[
        memory("fs_iced_swing", MemorySize::Fixed(4, 1)),
        memory("fs_iced_h", MemorySize::Share(0.5)),
        memory("fs_iced_d", MemorySize::Share(0.5)),
        FilmMemory { entry: "fs_iced_pack", size: MemorySize::Fixed(240, 112), steps: 2 },
        memory("fs_iced_cut", MemorySize::Fixed(256, 128)),
    ]),
    camera: FilmCamera { bloom: 0.62, halation: 0.15, grain: 0.1, vignette: 0.3, aberration: 0.0004, contrast: 1.06, saturation: 1.05, exposure: 1.0, ..CLEAN },
    letters: Lettering {
        verse: Style::Still,
        hook: Style::Still,
        at: [0.33, 0.48],
        room: [0.56, 0.74],
        hook_at: [0.5, 0.455],
        hook_room: [0.88, 0.76],
        scale: 1.25,
        backing: 0.945,
        hook_face: Some(Face::Bold),
        accent: None,
        title: [0.5, 0.75],
        fixed: true,
        ..Lettering::PLAIN
    },
    shake: 0.3,
    options: &[
        Knob { key: "metal", name: "Metal", choices: &["White gold", "Yellow gold", "Rose gold", "Black"] },
        Knob { key: "stones", name: "Stones", choices: &["Diamond", "Ruby", "Emerald", "Cover"] },
        Knob { key: "chain", name: "Chain", choices: &["On", "Off"] },
        Knob { key: "bed", name: "Bed", choices: &["Velvet", "Black glass"] },
    ],
    ..BASE
};

/// Machine embroidery on a black jacket: the words are sewn in thread by a racing needle, the cover is a big stitched patch.
pub static STITCH: Reel = Reel {
    scene: scene!("stitch", "stitch", "fs_stitch", memory: &[
        memory("fs_stitch_mem", MemorySize::Share(0.5)),
        memory("fs_stitch_blurx", MemorySize::Share(0.5)),
        memory("fs_stitch_blury", MemorySize::Share(0.5)),
        memory("fs_stitch_grain", MemorySize::Share(0.3)),
        memory("fs_stitch_head", MemorySize::Fixed(4, 1)),
    ]),
    camera: FilmCamera { bloom: 0.3, halation: 0., grain: 0.09, vignette: 0.26, aberration: 0.0003, contrast: 1.04, saturation: 1.05, exposure: 1.0, ..CLEAN },
    letters: Lettering {
        verse: Style::Still,
        hook: Style::Still,
        at: [0.37, 0.5],
        room: [0.62, 0.64],
        hook_at: [0.5, 0.5],
        hook_room: [0.84, 0.68],
        hook_leading: 0.98,
        scale: 1.1,
        backing: 0.88,
        title: [0.5, 0.77],
        fixed: true,
        ..Lettering::PLAIN
    },
    shake: 0.25,
    hold: 1.2,
    soft: Some(false),
    fps: Some(24.),
    options: &[
        Knob { key: "cloth", name: "Cloth", choices: &["Denim", "Fleece", "Satin", "Varsity"] },
        Knob { key: "thread", name: "Thread", choices: &["White", "Gold", "Cover"] },
        Knob { key: "stitch", name: "Stitch", choices: &["Satin", "Chenille", "Cross"] },
    ],
    ..BASE
};

/// The cover is printed on heavy old paper and set on fire: the words are branded in white-hot, and the flames take the old ones with them.
pub static BURN: Reel = Reel {
    scene: scene!("burn", "burn", "fs_burn", memory: &[
        memory("fs_burn_front", MemorySize::Share(0.5)),
        memory("fs_burn_brand", MemorySize::Share(0.5)),
        memory("fs_burn_flame", MemorySize::Share(0.5)),
        memory("fs_burn_light", MemorySize::Fixed(160, 90)),
        memory("fs_burn_relief", MemorySize::Share(0.5)),
    ]),
    camera: FilmCamera { bloom: 0.6, halation: 0.5, grain: 0.16, vignette: 0.3, warmth: 0.05, aberration: 0.0004, contrast: 1.05, saturation: 1.05, exposure: 1.0, ..FILM },
    letters: Lettering {
        verse: Style::Still,
        hook: Style::Still,
        at: [0.5, 0.47],
        room: [0.72, 0.6],
        hook_at: [0.5, 0.46],
        hook_room: [0.78, 0.66],
        hook_leading: 0.95,
        scale: 1.16,
        backing: 0.9,
        title: [0.5, 0.5],
        fixed: true,
        ..Lettering::PLAIN
    },
    shake: 0.3,
    hold: 1.4,
    options: &[
        Knob { key: "fire", name: "Fire", choices: &["Orange", "Blue", "Green", "Cover"] },
        Knob { key: "paper", name: "Paper", choices: &["Cover", "Black", "Letter"] },
        Knob { key: "sparks", name: "Sparks", choices: &["Some", "Many", "None"] },
    ],
    ..BASE
};

/// A huge old station board: every word rattles in on black split flaps, and between the lines the whole board flips into your cover.
pub static DEPARTURES: Reel = Reel {
    scene: scene!("flap", "flap", "fs_flap", memory: &[
        memory("fs_flap_tiles", MemorySize::Fixed(80, 48)),
        memory("fs_flap_print", MemorySize::Share(1.)),
    ]),
    camera: FilmCamera { bloom: 0.45, halation: 0.3, grain: 0.16, vignette: 0.3, warmth: 0.05, aberration: 0.0004, contrast: 1.05, saturation: 1.05, exposure: 1.0, ..FILM },
    letters: Lettering {
        verse: Style::Still,
        hook: Style::Still,
        at: [0.34, 0.48],
        room: [0.56, 0.7],
        hook_at: [0.5, 0.49],
        hook_room: [0.84, 0.74],
        hook_leading: 0.95,
        scale: 1.12,
        backing: 0.914,
        upper: true,
        accent: None,
        title: [0.5, 0.5],
        fixed: true,
        ..Lettering::PLAIN
    },
    shake: 0.3,
    hold: 1.3,
    options: &[
        Knob { key: "letters", name: "Letters", choices: &["White", "Yellow", "Cover"] },
        Knob { key: "board", name: "Board", choices: &["Black", "Blue", "Green"] },
        Knob { key: "size", name: "Flaps", choices: &["Normal", "Large", "Small"] },
    ],
    ..BASE
};

/// A subway train thunders through a wet night station with the lyrics painted across its side in fresh graffiti, and your cover flickering in its windows.
pub static LAST_TRAIN: Reel = Reel {
    scene: scene!("train", "train", "fs_train", memory: &[
        memory("fs_train_state", MemorySize::Fixed(4, 1)),
        memory("fs_train_h", MemorySize::Share(0.5)),
        memory("fs_train_d", MemorySize::Share(0.5)),
        memory("fs_train_gone", MemorySize::Share(0.25)),
    ]),
    camera: FilmCamera { bloom: 0.7, halation: 0.35, grain: 0.16, vignette: 0.35, warmth: 0.0, aberration: 0.0004, contrast: 1.06, saturation: 1.08, exposure: 1.0, ..FILM },
    letters: Lettering {
        verse: Style::Still,
        hook: Style::Still,
        at: [0.5, 0.48],
        room: [0.72, 0.56],
        hook_at: [0.5, 0.47],
        hook_room: [0.74, 0.58],
        hook_leading: 1.12,
        leading: 1.24,
        scale: 1.3,
        backing: 0.81,
        upper: true,
        hook_face: Some(Face::Anton),
        accent: None,
        title: [0.5, 0.5],
        fixed: true,
        ..Lettering::PLAIN
    },
    shake: 0.35,
    hold: 1.3,
    soft: Some(false),
    options: &[
        Knob { key: "train", name: "Train", choices: &["Steel", "Black", "Red", "Cover"] },
        Knob { key: "paint", name: "Paint", choices: &["Cover", "Chrome", "White"] },
        Knob { key: "speed", name: "Speed", choices: &["With the music", "Slow", "Fast"] },
    ],
    ..BASE
};

/// A military heat camera is filming your cover: the lyrics are white-hot metal, hot air boils off them, and they leave glowing marks that slowly cool.
pub static HEAT_VISION: Reel = Reel {
    scene: scene!("thermal", "thermal", "fs_thermal", memory: &[
        memory("fs_thermal_body", MemorySize::Fixed(400, 400)),
        FilmMemory { entry: "fs_thermal_wind", size: MemorySize::Fixed(256, 144), steps: 3 },
        memory("fs_thermal_air", MemorySize::Share(0.4)),
        memory("fs_thermal_skin", MemorySize::Share(0.4)),
    ]),
    camera: FilmCamera { bloom: 0.55, halation: 0.1, grain: 0.0, vignette: 0.3, warmth: 0.0, aberration: 0.0002, contrast: 1.04, saturation: 1.08, exposure: 1.0, ..CLEAN },
    letters: Lettering {
        verse: Style::Still,
        hook: Style::Still,
        at: [0.36, 0.47],
        room: [0.58, 0.62],
        hook_at: [0.5, 0.47],
        hook_room: [0.84, 0.7],
        hook_leading: 1.06,
        leading: 1.12,
        scale: 1.2,
        backing: 0.87,
        upper: true,
        hook_face: Some(Face::Anton),
        accent: None,
        title: [0.5, 0.52],
        fixed: true,
        ..Lettering::PLAIN
    },
    shake: 0.25,
    hold: 1.3,
    soft: Some(false),
    options: &[
        Knob { key: "palette", name: "Palette", choices: &["Iron", "White hot", "Black hot", "Rainbow", "Cover"] },
        Knob { key: "display", name: "Display", choices: &["On", "Off"] },
        Knob { key: "heat", name: "Heat", choices: &["Normal", "Extreme"] },
    ],
    ..BASE
};

/// A black hole tears the cover apart: its colours stream in as a ribbon and burn up in the blazing disk, and every finished line gets pulled in after it.
pub static EVENT_HORIZON: Reel = Reel {
    scene: scene!("horizon", "horizon", "fs_horizon", memory: &[memory("fs_horizon_pull", MemorySize::Share(0.5))]),
    camera: FilmCamera { bloom: 1.0, halation: 0.35, grain: 0.16, vignette: 0.3, warmth: 0.0, aberration: 0.0005, contrast: 1.05, saturation: 1.06, exposure: 1.0, ..FILM },
    letters: Lettering {
        verse: Style::Still,
        hook: Style::Still,
        at: [0.5, 0.755],
        room: [0.86, 0.36],
        hook_at: [0.5, 0.43],
        hook_room: [0.6, 0.5],
        hook_leading: 0.95,
        scale: 1.15,
        backing: 0.94,
        accent: None,
        title: [0.5, 0.76],
        fixed: true,
        ..Lettering::PLAIN
    },
    shake: 0.35,
    hold: 1.4,
    options: &[
        Knob { key: "disk", name: "Disk", choices: &["Cover", "Gold", "Blue", "White"] },
        Knob { key: "view", name: "View", choices: &["Changing", "Edge on", "From above"] },
        Knob { key: "stars", name: "Stars", choices: &["Some", "Many", "None"] },
    ],
    ..BASE
};

/// The cover is printed on a sheet of glass. Every drum hit cracks it further, the hook blows it apart in super slow motion, and then it flies back together.
pub static SHATTER: Reel = Reel {
    scene: scene!("shatter", "shatter", "fs_shatter", memory: &[
        memory("fs_shatter_clock", MemorySize::Fixed(4, 1)),
        memory("fs_shatter_near", MemorySize::Share(0.0625)),
        memory("fs_shatter_next", MemorySize::Share(0.0625)),
        memory("fs_shatter_last", MemorySize::Share(0.0625)),
    ]),
    camera: FilmCamera { bloom: 0.75, halation: 0.2, grain: 0.14, vignette: 0.35, warmth: 0.0, aberration: 0.0006, contrast: 1.06, saturation: 1.05, exposure: 1.0, ..FILM },
    letters: Lettering {
        verse: Style::Still,
        hook: Style::Still,
        at: [0.7, 0.49],
        room: [0.52, 0.74],
        hook_at: [0.5, 0.48],
        hook_room: [0.68, 0.6],
        hook_leading: 0.95,
        scale: 1.1,
        backing: 0.93,
        accent: None,
        title: [0.5, 0.8],
        fixed: true,
        ..Lettering::PLAIN
    },
    shake: 0.4,
    hold: 1.3,
    options: &[
        Knob { key: "glass", name: "Glass", choices: &["Cover", "Clear", "Mirror", "Black"] },
        Knob { key: "speed", name: "Speed", choices: &["Changing", "Frozen", "Fast"] },
        Knob { key: "hit", name: "Hit", choices: &["Drums", "Hooks only"] },
    ],
    ..BASE
};

/// A black and white detective's office at night: light rakes through the blinds, smoke curls over the desk, and the words are thrown onto the wall as light, with one colour from the cover.
pub static NOIR_ROOM: Reel = Reel {
    scene: scene!("noir", "noir", "fs_noir", memory: &[
        memory("fs_noir_state", MemorySize::Fixed(4, 1)),
        memory("fs_noir_wind", MemorySize::Fixed(200, 110)),
        memory("fs_noir_smoke", MemorySize::Fixed(960, 528)),
        memory("fs_noir_plaster", MemorySize::Fixed(1440, 800)),
    ]),
    camera: FilmCamera { bloom: 0.55, halation: 0.35, grain: 0.42, vignette: 0.45, aberration: 0.0002, contrast: 1.12, saturation: 1.0, exposure: 1.0, warmth: 0.0, ..CLEAN },
    letters: Lettering {
        verse: Style::Still,
        hook: Style::Still,
        at: [0.35, 0.4],
        room: [0.56, 0.54],
        hook_at: [0.475, 0.395],
        hook_room: [0.8, 0.64],
        hook_leading: 1.03,
        scale: 1.12,
        backing: 0.785,
        hook_face: Some(Face::Anton),
        title: [0.5, 0.4],
        tint: Some(0xff0000),
        fixed: true,
        ..Lettering::PLAIN
    },
    shake: 0.3,
    hold: 1.3,
    options: &[
        Knob { key: "colour", name: "Colour", choices: &["Cover", "Red", "None"] },
        Knob { key: "light", name: "Light", choices: &["Blinds", "Fan", "Headlights"] },
        Knob { key: "weather", name: "Weather", choices: &["Rain", "Dry"] },
    ],
    ..BASE
};

/// A museum at night: your cover carved into a marble slab, the words cast in gold, and every drum cracks the stone and lets molten gold run into it.
pub static MARBLE: Reel = Reel {
    scene: scene!("marble", "marble", "fs_marble", memory: &[
        memory("fs_marble_state", MemorySize::Fixed(8, 1)),
        memory("fs_marble_heat", MemorySize::Fixed(320, 180)),
        memory("fs_marble_h", MemorySize::Share(0.5)),
        memory("fs_marble_d", MemorySize::Share(0.5)),
        memory("fs_marble_carve", MemorySize::Fixed(3500, 700)),
    ]),
    camera: FilmCamera { bloom: 0.75, halation: 0.35, grain: 0.14, vignette: 0.42, aberration: 0.0003, contrast: 1.08, saturation: 1.05, exposure: 1.0, warmth: 0.05, ..CLEAN },
    letters: Lettering {
        verse: Style::Still,
        hook: Style::Still,
        at: [0.32, 0.46],
        room: [0.53, 0.66],
        hook_at: [0.5, 0.45],
        hook_room: [0.84, 0.7],
        hook_leading: 0.96,
        scale: 1.2,
        backing: 0.905,
        hook_face: Some(Face::Bold),
        accent: None,
        title: [0.5, 0.52],
        fixed: true,
        ..Lettering::PLAIN
    },
    shake: 0.35,
    hold: 1.4,
    options: &[
        Knob { key: "stone", name: "Stone", choices: &["White", "Black", "Green", "Cover"] },
        Knob { key: "metal", name: "Metal", choices: &["Gold", "Silver", "Glowing"] },
        Knob { key: "cracks", name: "Cracks", choices: &["Drums", "Many", "None"] },
    ],
    ..BASE
};

/// A colossal desert at the last light: the lyrics stand in the sand like monuments a mile high, with a tiny caravan walking at their feet.
pub static DUNES: Reel = Reel {
    scene: scene!("dunes", "dunes", "fs_dunes", memory: &[
        memory("fs_dunes_noise", MemorySize::Fixed(512, 512)),
        memory("fs_dunes_land", MemorySize::Share(0.4)),
        memory("fs_dunes_air", MemorySize::Share(0.35)),
    ]),
    camera: FilmCamera { bloom: 0.55, halation: 0.35, grain: 0.16, vignette: 0.3, warmth: 0.05, aberration: 0.0004, contrast: 1.06, saturation: 1.05, exposure: 1.0, ..FILM },
    letters: Lettering {
        verse: Style::Still,
        hook: Style::Still,
        at: [0.335, 0.42],
        room: [0.56, 0.6],
        hook_at: [0.5, 0.42],
        hook_room: [0.8, 0.66],
        hook_leading: 1.04,
        scale: 1.2,
        backing: 0.945,
        hook_face: Some(Face::Anton),
        accent: None,
        title: [0.43, 0.42],
        fixed: true,
        ..Lettering::PLAIN
    },
    shake: 0.35,
    hold: 1.4,
    options: &[
        Knob { key: "time", name: "Time", choices: &["Sunset", "Noon", "Moonlight", "Eclipse"] },
        Knob { key: "sand", name: "Sand", choices: &["Cover", "Gold", "Red", "White"] },
        Knob { key: "wind", name: "Wind", choices: &["Some", "Storm", "Still"] },
    ],
    ..BASE
};

/// A rain-soaked city of the future: the lyrics hang over the avenues as giant light signs, and the cover plays on a screen as tall as a skyscraper.
pub static MEGACITY: Reel = Reel {
    scene: scene!("megacity", "megacity", "fs_megacity",),
    camera: FilmCamera { bloom: 0.6, halation: 0.4, streak: 0.06, grain: 0.2, vignette: 0.35, warmth: 0.0, aberration: 0.0005, contrast: 1.06, saturation: 1.06, exposure: 1.0, ..ANAMORPHIC },
    letters: Lettering {
        verse: Style::Still,
        hook: Style::Still,
        at: [0.335, 0.4],
        room: [0.56, 0.6],
        hook_at: [0.5, 0.42],
        hook_room: [0.82, 0.62],
        hook_leading: 1.05,
        scale: 1.15,
        backing: 0.945,
        hook_face: Some(Face::Anton),
        accent: None,
        title: [0.44, 0.42],
        fixed: true,
        ..Lettering::PLAIN
    },
    shake: 0.4,
    hold: 1.4,
    options: &[
        Knob { key: "weather", name: "Weather", choices: &["Rain", "Clear", "Snow"] },
        Knob { key: "city", name: "City", choices: &["Cover", "Orange", "Teal", "Red"] },
        Knob { key: "camera", name: "Camera", choices: &["Changing", "High", "Street"] },
    ],
    ..BASE
};

/// A fan edit cut to the song: its music video in pieces, or your cover photocopied and cut out, a record and a car in a garage; all crushed to cold silver, with light running off the lamps and rows torn out on the cuts.
pub static BLACKOUT: Reel = Reel {
    scene: scene!("blackout", "blackout", "fs_blackout", memory: &[
        memory("fs_blackout_take", MemorySize::Share(1.)),
        memory("fs_blackout_pour", MemorySize::Share(0.4)),
        memory("fs_blackout_fall", MemorySize::Share(0.4)),
    ]),
    camera: FilmCamera { bloom: 0.8, halation: 0., grain: 0.34, vignette: 0.42, warmth: -0.12, aberration: 0.0004, contrast: 1.12, saturation: 1.0, exposure: 1.0, ..CLEAN },
    letters: Lettering {
        verse: Style::Cluster,
        hook: Style::Cluster,
        at: [0.3, 0.45],
        room: [0.42, 0.6],
        hook_at: [0.5, 0.48],
        hook_room: [0.66, 0.66],
        title: [0.5, 0.5],
        white: 0xf1f5f2,
        tint: Some(0x8c0d12),
        ..Lettering::PLAIN
    },
    shake: 0.7,
    flash: 0.6,
    hold: 0.55,
    soft: Some(false),
    footage: true,
    options: &[
        Knob { key: "shots", name: "Shots", choices: &["Music video", "Cover", "Garage", "Record"] },
        Knob { key: "tint", name: "Tint", choices: &["Silver", "Ice", "Cover", "Blood"] },
        Knob { key: "tears", name: "Tears", choices: &["Some", "Heavy", "None"] },
        Knob { key: "scratches", name: "Scratches", choices: &["On cuts", "Always", "None"] },
    ],
    ..BASE
};

/// The cover, blurred: shows until a film can start.
pub static LOBBY: Reel = Reel {
    scene: scene!("lobby", "lobby", "fs_lobby", quality: 0.4),
    camera: FilmCamera { grain: 0.2, bloom: 0.8, ..FILM },
    words: Some(2.2),
    shake: 0.3,
    ..BASE
};

/// A scene's camera with a look picked by hand: its own light, the look's film stock.
pub fn regrade(own: FilmCamera, look: FilmCamera) -> FilmCamera {
    FilmCamera {
        bloom: own.bloom * look.bloom,
        halation: own.halation.max(own.bloom * look.halation * 0.5),
        exposure: own.exposure,
        streak: own.streak.max(own.bloom * look.streak),
        ..look
    }
}

#[cfg(test)]
mod tests {
    use super::super::director::SCENES;
    use super::*;

    /// Every scene compiles as WGSL together with what all of them share, and has the
    /// functions it names.
    #[test]
    fn scenes_have_their_functions() {
        for reel in SCENES.iter().filter_map(|c| c.reel()).chain([&LOBBY]) {
            let s = &reel.scene;
            let has = |f: &str| s.source.contains(&format!("fn {f}("));
            assert!(has(s.entry), "{}", s.name);
            assert!(s.memory.len() <= 5 && s.memory.iter().all(|m| has(m.entry)), "{}", s.name);
            assert!(s.points.is_none_or(|p| has(p.vertex) && has(p.fragment)), "{}", s.name);
        }
    }

    #[test]
    fn a_look_keeps_the_scene_s_own_light() {
        // Paper would burn out in a dreamy bloom.
        assert!(regrade(XEROX.camera, DREAM).bloom < 0.2);
        assert_eq!(regrade(STORM.camera, NOIR).saturation, 0.);
    }
}
