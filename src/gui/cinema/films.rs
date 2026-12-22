//! The worlds Cinema films a song in: a scene in WGSL each, with the camera, the lettering and
//! the pace that go with it.

use gpui::film::{FilmCamera, FilmMemory, FilmPoints, FilmScene, MemorySize};

use super::director::Style;
use super::kinetic::Lettering;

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
    /// How long its shots last, against the usual.
    pub hold: f32,
    /// Whether shots dissolve into each other; by the song's heat if `None`.
    pub soft: Option<bool>,
    /// Drawings a second, for stop motion.
    pub fps: Option<f32>,
}

impl Reel {
    pub fn key(&self) -> &'static str {
        self.scene.name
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

const fn memory(entry: &'static str, size: MemorySize) -> FilmMemory {
    FilmMemory { entry, size, steps: 1 }
}

/// What most reels share.
const BASE: Reel = Reel {
    scene: FilmScene { name: "", source: "", entry: "", memory: &[], points: None, quality: 1., detail: 3.7 },
    camera: FILM,
    words: None,
    cast: Cast::Type,
    letters: Lettering::PLAIN,
    shake: 0.5,
    hold: 1.,
    soft: None,
    fps: None,
};

macro_rules! scene {
    ($name:literal, $file:literal, $entry:literal, $($field:ident: $value:expr),* $(,)?) => {
        FilmScene { $($field: $value,)* ..FilmScene {
            name: $name, source: include_str!(concat!("scenes/", $file, ".wgsl")), entry: $entry,
            memory: &[], points: None, quality: 1., detail: 3.7,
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
    ..BASE
};

/// One long shot of a boat on a moonlit sea, which now and then goes under water.
pub static TIDE: Reel = Reel {
    scene: scene!("tide", "tide", "fs_tide", memory: &[memory("fs_tide_mind", MemorySize::Fixed(2, 1))], quality: 0.75),
    camera: FilmCamera { grain: 0.2, bloom: 1.5, ..DREAM },
    words: Some(2.6),
    letters: Lettering {
        verse: Style::Float,
        at: [0.065, 0.37],
        room: [0.46, 0.42],
        hook_at: [0.065, 0.37],
        hook_room: [0.48, 0.46],
        title: [0.425, 0.42],
        left: true,
        ..Lettering::PLAIN
    },
    shake: 0.35,
    soft: Some(false),
    ..BASE
};

/// Behind the wheel at night in the rain, with the words glowing over the road.
pub static NIGHT_DRIVE: Reel = Reel {
    scene: scene!("nightdrive", "nightdrive", "fs_nightdrive",
        memory: &[memory("fs_nightdrive_world", MemorySize::Share(0.46)), memory("fs_nightdrive_blur", MemorySize::Share(0.2))]),
    camera: FilmCamera { grain: 0.1, bloom: 0.9, vignette: 0.4, warmth: 0.15, aberration: 0.0006, ..FILM },
    letters: Lettering {
        white: 0xfff3e4,
        at: [0.5, 0.31],
        room: [0.74, 0.36],
        hook_at: [0.5, 0.33],
        hook_room: [0.76, 0.44],
        title: [0.5, 0.27],
        backing: 0.55,
        fixed: true,
        ..Lettering::PLAIN
    },
    shake: 0.35,
    hold: 1.2,
    soft: Some(false),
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
    ..BASE
};

/// A street wall of gig posters: every line is pasted up fresh and torn off again.
pub static FLY_POSTER: Reel = Reel {
    scene: scene!("poster", "poster", "fs_poster",),
    camera: FilmCamera { bloom: 0.12, grain: 0.1, vignette: 0.14, contrast: 1.02, ..CLEAN },
    cast: Cast::Posters,
    shake: 0.,
    fps: Some(24.),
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
        streak: own.streak,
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
