//! Decides what Cinema shows and how the camera behaves: scenes and lyric styles per part of
//! the song, and the pulse that turns the music into motion.

use gpui::stage::{Lens, StageMotion, StageScene, BANDS};

use super::films::{self, Reel};
use super::tempo;
use super::words::{Part, Section};

/// What a scene in the picker is made with.
#[derive(Clone, Copy)]
pub enum Picture {
    /// A film, with the words in the scene.
    Reel(&'static Reel),
    /// The first Cinema's scenes, with the words on top.
    Stage(StageScene),
}

impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Picture::Reel(a), Picture::Reel(b)) => a.key() == b.key(),
            (Picture::Stage(a), Picture::Stage(b)) => a == b,
            _ => false,
        }
    }
}

/// One choice in Cinema's pickers.
pub struct Choice {
    /// Saved in the library's preferences.
    pub key: &'static str,
    pub name: &'static str,
    pub icon: &'static str,
    pub picture: Option<Picture>,
}

impl Choice {
    #[cfg(test)]
    pub fn reel(&self) -> Option<&'static Reel> {
        match self.picture {
            Some(Picture::Reel(reel)) => Some(reel),
            _ => None,
        }
    }
}

const fn choice(key: &'static str, name: &'static str, icon: &'static str) -> Choice {
    Choice { key, name, icon, picture: None }
}

const fn film(reel: &'static Reel, name: &'static str, icon: &'static str) -> Choice {
    Choice { key: reel.scene.name, name, icon, picture: Some(Picture::Reel(reel)) }
}

const fn stage(key: &'static str, scene: StageScene, name: &'static str, icon: &'static str) -> Choice {
    Choice { key, name, icon, picture: Some(Picture::Stage(scene)) }
}

/// "auto" first, then the films, then the scenes from before them.
pub static SCENES: [Choice; 34] = [
    choice("auto", "Auto", "sparkles"),
    film(&films::STORM, "Storm", "zap"),
    film(&films::NIGHT_DRIVE, "Night Drive", "gauge"),
    film(&films::MERCURY, "Mercury", "theme-chip"),
    film(&films::BROADCAST, "Broadcast", "radio"),
    film(&films::SWARM, "Swarm", "viz-stars"),
    film(&films::XEROX, "Xerox", "copy"),
    film(&films::SCANNER, "Scanner", "sliders"),
    film(&films::MANGA, "Manga", "lyrics"),
    film(&films::CONTACT_SHEET, "Contact Sheet", "film"),
    film(&films::CATHEDRAL, "Cathedral", "theme-rose"),
    film(&films::ICED, "Iced", "theme-gem"),
    film(&films::STITCH, "Stitch", "pencil"),
    film(&films::BURN, "Burn", "theme-sunset"),
    film(&films::DEPARTURES, "Departures", "grid"),
    film(&films::LAST_TRAIN, "Last Train", "film"),
    film(&films::HEAT_VISION, "Heat Vision", "eye"),
    film(&films::EVENT_HORIZON, "Event Horizon", "disc"),
    film(&films::SHATTER, "Shatter", "theme-snow"),
    film(&films::NOIR_ROOM, "Noir", "moon"),
    film(&films::MARBLE, "Marble", "theme-mono"),
    film(&films::DUNES, "Dunes", "theme-sunset"),
    film(&films::MEGACITY, "Megacity", "theme-city"),
    film(&films::WET_PAINT, "Wet Paint", "palette"),
    film(&films::FLY_POSTER, "Fly Poster", "album"),
    film(&films::BLACKOUT, "Blackout", "eye-off"),
    stage("footage", StageScene::Footage, "Footage", "film"),
    stage("liquid", StageScene::Liquid, "Liquid", "theme-rose"),
    stage("aurora", StageScene::Aurora, "Aurora", "moon"),
    stage("warp", StageScene::Warp, "Warp", "sparkles"),
    stage("halo", StageScene::Halo, "Halo", "disc"),
    stage("neon", StageScene::Neon, "Neon", "theme-sunset"),
    stage("rain", StageScene::Rain, "Rain", "theme-city"),
    stage("kaleido", StageScene::Kaleido, "Kaleido", "theme-gem"),
];

/// Where the older scenes start in [`SCENES`].
pub const OLDER: usize = 26;

pub const STYLES: [Choice; 11] = [
    choice("auto", "Auto", "sparkles"),
    choice("pop", "Pop", "mic"),
    choice("slam", "Slam", "zap"),
    choice("flow", "Flow", "lyrics"),
    choice("float", "Float", "wave"),
    choice("type", "Type", "command"),
    choice("solo", "One word", "mic"),
    choice("karaoke", "Karaoke", "mic-artist"),
    choice("echo", "Echo", "copy"),
    choice("cluster", "Cluster", "grid"),
    choice("none", "Off", "eye-off"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Style {
    /// Words pop in one by one, one of them in italics.
    Pop,
    /// Stacked capitals as wide as the frame.
    Slam,
    /// The song's lines scroll by, filling up as they are sung.
    Flow,
    /// Letters drift up and bob on the music.
    Float,
    /// Typed out like a caption.
    Type,
    /// One word at a time, as large as it gets.
    Solo,
    /// The whole line at once, filling up as it is sung.
    Karaoke,
    /// Pop with copies of itself trailing behind.
    Echo,
    /// Lockups of large and small words, pulled wide and squeezed.
    Cluster,
    /// Just there, for scenes that move the words themselves. Not in the picker.
    Still,
}

const STYLE_ORDER: [Style; 9] = [Style::Pop, Style::Slam, Style::Flow, Style::Float, Style::Type, Style::Solo, Style::Karaoke, Style::Echo, Style::Cluster];

pub const LOOKS: [Choice; 14] = [
    choice("auto", "Auto", "sparkles"),
    choice("film", "Film", "film"),
    choice("clean", "Clean", "eye"),
    choice("dream", "Dream", "moon"),
    choice("vhs", "VHS", "radio"),
    choice("noir", "Noir", "theme-mono"),
    choice("anamorphic", "Anamorphic", "minus"),
    choice("neon", "Neon", "zap"),
    choice("golden", "Golden", "theme-sunset"),
    choice("cold", "Cold", "theme-snow"),
    choice("faded", "Faded", "clock"),
    choice("bleach", "Bleach", "theme-gem"),
    choice("home", "Home video", "film"),
    choice("silver", "Silver", "theme-mono"),
];

/// Position of a saved choice; the first one if it isn't known (any more).
pub fn index(choices: &[Choice], key: &str) -> usize {
    choices.iter().position(|c| c.key == key).unwrap_or(0)
}

/// The scene picked by hand, or `None` for Auto.
pub fn fixed_scene(key: &str) -> Option<Picture> {
    SCENES[index(&SCENES, key)].picture
}

pub fn fixed_style(key: &str) -> Option<Style> {
    index(&STYLES, key).checked_sub(1).and_then(|i| STYLE_ORDER.get(i).copied())
}

/// Whether the words were turned off.
pub fn is_wordless(key: &str) -> bool {
    key == "none"
}

/// Share of the window's pixels each scene is drawn at: soft ones don't show the difference.
pub fn quality(scene: StageScene) -> f32 {
    match scene {
        StageScene::Liquid => 0.5,
        StageScene::Aurora | StageScene::Warp => 0.75,
        StageScene::Rain => 0.8,
        _ => 1.,
    }
}

/// How long Auto stays on one scene when the song's parts don't say otherwise, and the least it
/// stays on one at all.
const STAY: f64 = 42.;
pub const LEAST: f32 = 10.;

/// The scenes Auto films a song in: one for the verses, one for the hooks, and one for the later
/// verses. A ballad is one long shot of a single scene. Scenes in `skip` are left out, unless that
/// is all of them.
pub fn cast(seed: u64, heat: f32, skip: &[String]) -> [&'static Reel; 3] {
    use films::*;
    static CALMER: [&Reel; 9] = [&EVENT_HORIZON, &NOIR_ROOM, &STORM, &NIGHT_DRIVE, &WET_PAINT, &CATHEDRAL, &BURN, &STITCH, &CONTACT_SHEET];
    static CASTS: [[&Reel; 3]; 26] = [
        [&STORM, &BROADCAST, &NIGHT_DRIVE],
        [&NIGHT_DRIVE, &SWARM, &ICED],
        [&XEROX, &MANGA, &STORM],
        [&MERCURY, &BURN, &FLY_POSTER],
        [&ICED, &MERCURY, &WET_PAINT],
        [&MANGA, &XEROX, &BROADCAST],
        [&FLY_POSTER, &SCANNER, &XEROX],
        [&SCANNER, &SWARM, &CONTACT_SHEET],
        [&CONTACT_SHEET, &DEPARTURES, &SCANNER],
        [&CATHEDRAL, &STORM, &STITCH],
        [&STITCH, &BROADCAST, &MANGA],
        [&BURN, &ICED, &SWARM],
        [&DEPARTURES, &CATHEDRAL, &MERCURY],
        [&WET_PAINT, &NIGHT_DRIVE, &CATHEDRAL],
        [&NIGHT_DRIVE, &MERCURY, &DEPARTURES],
        [&STITCH, &FLY_POSTER, &BURN],
        [&EVENT_HORIZON, &NIGHT_DRIVE, &MARBLE],
        [&SHATTER, &NOIR_ROOM, &HEAT_VISION],
        [&LAST_TRAIN, &ICED, &EVENT_HORIZON],
        [&MARBLE, &SHATTER, &CATHEDRAL],
        [&HEAT_VISION, &LAST_TRAIN, &SCANNER],
        [&NOIR_ROOM, &BURN, &SHATTER],
        [&DUNES, &MEGACITY, &EVENT_HORIZON],
        [&MEGACITY, &LAST_TRAIN, &DUNES],
        [&BLACKOUT, &SHATTER, &NIGHT_DRIVE],
        [&NOIR_ROOM, &BLACKOUT, &MERCURY],
    ];
    let pick = |n: usize| ((seed >> 5) % n as u64) as usize;
    let wanted = |r: &&'static Reel| !skip.iter().any(|s| s == r.key());
    let all: Vec<&'static Reel> = SCENES[..OLDER]
        .iter()
        .filter_map(|c| match c.picture {
            Some(Picture::Reel(reel)) => Some(reel),
            _ => None,
        })
        .filter(wanted)
        .collect();
    if heat < tempo::CALM {
        let calmer: Vec<_> = CALMER.into_iter().filter(wanted).collect();
        let from = if calmer.is_empty() { &all } else { &calmer };
        return [from.get(pick(from.len().max(1))).copied().unwrap_or(CALMER[pick(CALMER.len())]); 3];
    }
    let mut out = CASTS[pick(CASTS.len())];
    for i in 0..3 {
        if !all.is_empty() && !wanted(&out[i]) {
            // Someone who isn't in it yet, if there is anyone.
            let free: Vec<_> = all.iter().filter(|r| out.iter().all(|o| o.key() != r.key())).collect();
            out[i] = if free.is_empty() { all[i % all.len()] } else { free[pick(free.len())] };
        }
    }
    out
}

/// Which of the [`cast`] films the song at `pos`. Songs without lyrics move on every `STAY` seconds.
pub fn auto_scene(section: Option<(usize, Section)>, sections: &[Section], pos: f64) -> usize {
    let Some((at, now)) = section else {
        return ((pos.max(0.) / STAY) as usize) % 3;
    };
    if now.part == Part::Hook {
        return 1;
    }
    // A verse and what is around it stay together; the scene changes after a hook.
    let hooks = sections[..at.min(sections.len())].iter().filter(|s| s.part == Part::Hook).count();
    if hooks % 2 == 0 { 0 } else { 2 }
}

/// Auto's lyric style: hooks slam, verses keep one look for the whole song.
pub fn auto_style(seed: u64, hook: bool) -> Style {
    if hook {
        return Style::Slam;
    }
    [Style::Pop, Style::Pop, Style::Flow, Style::Float][((seed >> 7) % 4) as usize]
}

/// Footage's framings: `(centre, zoom, roll)` of shot `n`, wide and close in turns.
pub fn shot(points: &[[f32; 2]], seed: u64, n: u64) -> [f32; 4] {
    let r = super::words::hash(&format!("{seed}/{n}"));
    let roll = ((r >> 8) % 100) as f32 / 100. - 0.5;
    let point = points.get((r >> 20) as usize % points.len().max(1)).copied().unwrap_or([0.5, 0.5]);
    match n % 4 {
        0 => [0.5, 0.5, 1.04, 0.],
        1 => [point[0], point[1], 1.75, roll * 0.05],
        2 => [0.5 + roll * 0.2, point[1], 1.28, -roll * 0.05],
        _ => [point[0], point[1], 2.35, roll * 0.09],
    }
}

/// The music as motion. Everything here is smooth, so scenes can use it as it is.
pub struct Pulse {
    pub motion: StageMotion,
    /// How fast time runs: eases to 0 when the music pauses.
    pub flow: f32,
    /// Camera kicks, 1 falling to 0.
    pub punch: f32,
    pub flash: f32,
    pub rush: f32,
    /// Beats so far, and the snare's envelope.
    pub beats: u32,
    pub snare: f32,
    /// Where the beat and the punch are heading: a hit swells in over a few frames, because a
    /// snap reads as a dropped frame.
    beat_to: f32,
    punch_to: f32,
    slow_bass: f32,
    slow_mid: Option<f32>,
    loudest: f32,
    peak: f32,
    since_beat: f32,
    since_snare: f32,
}

impl Default for Pulse {
    fn default() -> Self {
        Self {
            motion: StageMotion { rate: 1., ..Default::default() },
            flow: 0.,
            punch: 0.,
            flash: 0.,
            rush: 0.,
            beats: 0,
            snare: 0.,
            beat_to: 0.,
            punch_to: 0.,
            slow_bass: 0.,
            slow_mid: None,
            loudest: 0.25,
            peak: 0.4,
            since_beat: 1.,
            since_snare: 1.,
        }
    }
}

fn ease(from: &mut f32, to: f32, dt: f32, rate: f32) {
    *from += (to - *from) * (1. - (-dt * rate).exp());
}

impl Pulse {
    /// Moves on by `dt` seconds. `calm` keeps the camera and the lights still.
    pub fn step(&mut self, dt: f32, playing: bool, bass: f32, levels: &[f32], calm: bool) {
        let target = if playing { 1. } else { 0. };
        ease(&mut self.flow, target, dt, 4.);
        if (self.flow - target).abs() < 0.004 {
            self.flow = target;
        }
        let m = &mut self.motion;
        // Quiet and loud masters move alike: levels are measured against the song's own peaks.
        let top = levels.iter().copied().fold(0f32, f32::max);
        self.peak = (self.peak - dt * 0.05).max(top).max(0.3);
        for (band, level) in m.bands.iter_mut().zip(levels.iter().chain(std::iter::repeat(&0.))) {
            let to = (level / self.peak).clamp(0., 1.);
            ease(band, to, dt, if to > *band { 30. } else { 9. });
        }
        let mean = |r: std::ops::Range<usize>| m.bands[r.clone()].iter().sum::<f32>() / r.len() as f32;
        let (mid, high) = (mean(BANDS / 4..BANDS * 5 / 8), mean(BANDS * 5 / 8..BANDS));
        let loud = mean(0..BANDS);
        let rate = if bass > m.bass { 28. } else { 8. };
        ease(&mut m.bass, bass.clamp(0., 1.), dt, rate);
        ease(&mut m.mid, mid, dt, 9.);
        ease(&mut m.high, high, dt, 12.);
        self.loudest = (self.loudest - dt * 0.006).max(loud).max(0.12);
        ease(&mut m.energy, (loud / self.loudest).clamp(0., 1.).powf(1.3), dt, 0.9);

        // A snare is a jump of the middle against its own average.
        let crack = levels.get(11..20).map_or(0., |l| l.iter().sum::<f32>() / 9.);
        let slow = self.slow_mid.get_or_insert(crack);
        let up = crack - *slow;
        ease(slow, crack, dt, 6.);
        self.since_snare += dt;
        self.snare *= (-dt * 11.).exp();
        if playing && up > 0.16 && crack > 0.42 && self.since_snare > 0.3 {
            (self.since_snare, self.snare) = (0., 1.);
        }

        let rise = bass - self.slow_bass;
        ease(&mut self.slow_bass, bass, dt, 3.5);
        self.since_beat += dt;
        self.beat_to *= (-dt * 5.2).exp();
        self.punch_to *= (-dt * 8.).exp();
        self.flash *= (-dt * 9.).exp();
        self.rush *= (-dt * 4.5).exp();
        if playing && rise > 0.12 && bass > 0.34 && self.since_beat > 0.26 {
            self.since_beat = 0.;
            self.beats += 1;
            self.beat_to = if calm { 0.25 } else { 1. };
            self.punch_to = self.punch_to.max(0.35 + 0.65 * m.energy);
        }
        if calm {
            (self.punch, self.punch_to, self.flash, self.rush, self.snare) = (0., 0., 0., 0., 0.);
        }
        let rate = |up: bool, fast: f32| if up { fast } else { 60. };
        let (beat, punch) = (rate(self.beat_to > m.beat, 38.), rate(self.punch_to > self.punch, 30.));
        ease(&mut m.beat, self.beat_to, dt, beat);
        ease(&mut self.punch, self.punch_to, dt, punch);
        let rate = self.flow * if calm { 0.4 } else { 1. };
        m.rate = rate;
        m.time += dt * rate;
        m.travel += dt * rate * if calm { 0.6 } else { 0.55 + 0.9 * m.energy + 1.1 * m.bass * m.energy + 1.3 * m.beat * m.energy };
    }

    /// A new line or scene: `hard` cuts land with a flash and a rush toward the middle, the more
    /// the hotter the song is.
    pub fn cut(&mut self, hard: bool, heat: f32) {
        let k = (heat * 1.3).min(1.);
        self.punch_to = self.punch_to.max(if hard { 1. } else { 0.45 } * k);
        if hard {
            self.flash = self.flash.max(0.22 * k * k);
            self.rush = self.rush.max(k * k);
        }
    }
}

/// The camera for this frame. `hook` makes it wilder.
pub fn lens(look: &str, pulse: &Pulse, hook: bool, calm: bool) -> Lens {
    let mut lens = match LOOKS[index(&LOOKS, look)].key {
        "clean" => Lens { bloom: 0.32, vignette: 0.28, ..Default::default() },
        "dream" => Lens { bloom: 0.95, vignette: 0.35, saturation: 1.1, contrast: 0.95, aberration: 0.0012, grain: 0.18, warmth: 0.25, ..Default::default() },
        "vhs" => Lens { bloom: 0.5, vignette: 0.45, vhs: 1., saturation: 1.22, contrast: 0.96, grain: 0.5, ..Default::default() },
        "noir" => Lens { bloom: 0.42, vignette: 0.75, saturation: 0., contrast: 1.16, grain: 0.75, ..Default::default() },
        "anamorphic" => Lens { bloom: 0.7, vignette: 0.45, grain: 0.3, warmth: 0.15, aberration: 0.0022, contrast: 1.08, saturation: 1.1, ..Default::default() },
        "neon" => Lens { bloom: 1., vignette: 0.4, grain: 0.12, aberration: 0.0016, contrast: 1.1, saturation: 1.5, ..Default::default() },
        "golden" => Lens { bloom: 0.75, vignette: 0.4, grain: 0.28, warmth: 1.1, contrast: 1.02, saturation: 1.05, ..Default::default() },
        "cold" => Lens { bloom: 0.45, vignette: 0.5, grain: 0.3, warmth: -0.9, contrast: 1.08, saturation: 0.85, ..Default::default() },
        "faded" => Lens { bloom: 0.5, vignette: 0.3, grain: 0.5, warmth: 0.6, contrast: 0.8, saturation: 0.75, ..Default::default() },
        "bleach" => Lens { bloom: 0.4, vignette: 0.55, grain: 0.6, warmth: 0.1, contrast: 1.3, saturation: 0.45, ..Default::default() },
        "home" => Lens { bloom: 0.6, vignette: 0.6, grain: 0.95, warmth: 0.85, aberration: 0.0018, vhs: 0.25, contrast: 0.94, saturation: 1.15, ..Default::default() },
        "silver" => Lens { bloom: 0.65, vignette: 0.7, grain: 0.42, warmth: -0.55, aberration: 0.0006, contrast: 1.36, saturation: 0.16, ..Default::default() },
        _ => Lens { bloom: 0.45, vignette: 0.5, grain: 0.36, warmth: 0.5, aberration: 0.0009, contrast: 1.07, saturation: 1.1, ..Default::default() },
    };
    if calm {
        return lens;
    }
    let m = &pulse.motion;
    let wild = if hook { 1. } else { 0.5 };
    lens.zoom = 1.012 + pulse.punch * (0.014 + 0.022 * wild) + 0.006 * m.bass;
    lens.aberration += (m.beat * 0.0012 + pulse.punch * 0.0016 + pulse.rush * 0.006) * (0.5 + wild);
    let jolt = pulse.punch.powi(2) * wild * (0.3 + 0.7 * m.energy);
    let t = m.time;
    lens.shake = [(t * 47.).sin() * 0.0034 * jolt, (t * 59. + 1.7).sin() * 0.0044 * jolt];
    lens.roll = (t * 31.).sin() * 0.0045 * jolt;
    lens.flash = pulse.flash;
    lens.radial = (pulse.rush * 0.9 + m.beat * 0.10 * wild * m.energy).min(1.);
    lens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_choices_fall_back() {
        assert!(fixed_scene("auto").is_none() && fixed_scene("from-the-future").is_none() && fixed_scene("arena").is_none() && fixed_scene("tide").is_none());
        assert!(fixed_scene("rain") == Some(Picture::Stage(StageScene::Rain)));
        assert!(fixed_scene("kaleido") == Some(Picture::Stage(StageScene::Kaleido)));
        assert!(fixed_scene("poster") == Some(Picture::Reel(&films::FLY_POSTER)));
        assert_eq!(fixed_style("type"), Some(Style::Type));
        assert_eq!(fixed_style("cluster"), Some(Style::Cluster));
        assert!(fixed_style("none").is_none() && is_wordless("none"));
        assert_eq!(index(&LOOKS, ""), 0);
        assert!(LOOKS[1..].iter().all(|l| films::stock(l.key).is_some()));
    }

    #[test]
    fn every_scene_is_in_the_picker_once() {
        let mut keys: Vec<_> = SCENES.iter().map(|c| c.key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), SCENES.len());
        assert!(SCENES[1..OLDER].iter().all(|c| c.reel().is_some()) && SCENES[OLDER..].iter().all(|c| c.reel().is_none()));
    }

    #[test]
    fn auto_changes_scene_for_the_hook_but_leaves_ballads_alone() {
        let part = |start, part| Section { start, part };
        let song = [part(0., Part::Intro), part(5., Part::Verse), part(30., Part::Hook), part(50., Part::Verse), part(80., Part::Hook)];
        let at = |i: usize| auto_scene(Some((i, song[i])), &song, song[i].start + 1.);
        assert_eq!([0, 1, 2, 3, 4].map(at), [0, 0, 1, 2, 1]);
        assert_ne!(auto_scene(None, &[], 1.), auto_scene(None, &[], STAY + 1.));
        let casts: Vec<_> = (0..64).flat_map(|s| cast(s << 5, 0.9, &[])).map(|r| r.key()).collect();
        assert!(SCENES[1..OLDER].iter().all(|c| casts.contains(&c.key)), "Auto never shows one of the scenes");
        for seed in (0..40).map(|s| s << 5) {
            let hot = cast(seed, 0.9, &[]);
            assert!(hot[0].key() != hot[1].key() && hot[1].key() != hot[2].key() && hot[0].key() != hot[2].key());
            assert!(cast(seed, 0.1, &[]).iter().all(|r| r.key() == cast(seed, 0.1, &[])[0].key()));
        }
    }

    #[test]
    fn auto_leaves_out_what_it_was_told_to() {
        let names = |keep: usize| SCENES[1 + keep..OLDER].iter().map(|c| c.key.to_string()).collect::<Vec<_>>();
        for seed in (0..60).map(|s| s << 5) {
            for keep in 1..5 {
                let skip = names(keep);
                for heat in [0.1, 0.9] {
                    let cast = cast(seed, heat, &skip);
                    assert!(cast.iter().all(|r| !skip.contains(&r.key().to_string())), "{seed} {keep}");
                    assert!(keep < 3 || heat < 0.5 || cast[0].key() != cast[1].key());
                }
            }
            // Leaving out everything is the same as nothing.
            assert_eq!(cast(seed, 0.9, &names(0)).map(|r| r.key()), cast(seed, 0.9, &[]).map(|r| r.key()));
        }
    }

    #[test]
    fn time_stops_when_the_music_does() {
        let mut p = Pulse::default();
        (0..120).for_each(|_| p.step(1. / 60., true, 0.5, &[0.5; BANDS], false));
        assert!(p.motion.time > 1. && p.flow == 1.);
        (0..180).for_each(|_| p.step(1. / 60., false, 0., &[0.; BANDS], false));
        let t = p.motion.time;
        p.step(1. / 60., false, 0., &[0.; BANDS], false);
        assert_eq!((p.flow, p.motion.time), (0., t));
    }

    #[test]
    fn a_kick_is_a_beat_and_calm_has_no_camera_moves() {
        let run = |calm| {
            let mut p = Pulse::default();
            let mut beats = 0;
            for i in 0..240 {
                let kick = if i % 30 < 5 { 0.9 } else { 0.1 };
                let before = p.beats;
                p.step(1. / 60., true, kick, &[kick; BANDS], calm);
                beats += p.beats - before;
            }
            (beats, lens("film", &p, true, calm))
        };
        assert_eq!(run(false).0, 8);
        let calm = run(true).1;
        assert_eq!((calm.zoom, calm.shake, calm.flash), (1., [0., 0.], 0.));
    }

    #[test]
    fn shots_stay_inside_the_picture() {
        for n in 0..40 {
            let [x, y, zoom, roll] = shot(&[[0.3, 0.7], [0.8, 0.2]], 9, n);
            assert!((0. ..=1.).contains(&x) && (0. ..=1.).contains(&y) && zoom >= 1. && roll.abs() < 0.06);
        }
    }
}
