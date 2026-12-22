//! Decides what Cinema shows and how the camera behaves: scenes and lyric styles per part of
//! the song, and the pulse that turns the music into motion.

use gpui::stage::{Lens, StageMotion, StageScene, BANDS};

use super::words::{Part, Section};

/// One choice in Cinema's pickers.
pub struct Choice {
    /// Saved in the library's preferences.
    pub key: &'static str,
    pub name: &'static str,
    pub icon: &'static str,
}

const fn choice(key: &'static str, name: &'static str, icon: &'static str) -> Choice {
    Choice { key, name, icon }
}

/// "auto" first; the others in the order of `SCENE_ORDER`.
pub const SCENES: [Choice; 9] = [
    choice("auto", "Auto", "sparkles"),
    choice("footage", "Footage", "film"),
    choice("liquid", "Liquid", "wave"),
    choice("aurora", "Aurora", "moon"),
    choice("warp", "Warp", "zap"),
    choice("halo", "Halo", "disc"),
    choice("neon", "Neon", "theme-sunset"),
    choice("rain", "Rain", "theme-city"),
    choice("kaleido", "Kaleido", "theme-gem"),
];

const SCENE_ORDER: [StageScene; 8] = [
    StageScene::Footage,
    StageScene::Liquid,
    StageScene::Aurora,
    StageScene::Warp,
    StageScene::Halo,
    StageScene::Neon,
    StageScene::Rain,
    StageScene::Kaleido,
];

pub const STYLES: [Choice; 6] = [
    choice("auto", "Auto", "sparkles"),
    choice("pop", "Pop", "mic"),
    choice("slam", "Slam", "zap"),
    choice("flow", "Flow", "lyrics"),
    choice("float", "Float", "wave"),
    choice("type", "Type", "command"),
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
}

const STYLE_ORDER: [Style; 5] = [Style::Pop, Style::Slam, Style::Flow, Style::Float, Style::Type];

pub const LOOKS: [Choice; 5] = [
    choice("film", "Film", "film"),
    choice("clean", "Clean", "eye"),
    choice("dream", "Dream", "moon"),
    choice("vhs", "VHS", "radio"),
    choice("noir", "Noir", "theme-mono"),
];

/// Position of a saved choice; the first one if it isn't known (any more).
pub fn index(choices: &[Choice], key: &str) -> usize {
    choices.iter().position(|c| c.key == key).unwrap_or(0)
}

/// The scene picked by hand, or `None` for Auto.
pub fn fixed_scene(key: &str) -> Option<StageScene> {
    index(&SCENES, key).checked_sub(1).map(|i| SCENE_ORDER[i])
}

pub fn fixed_style(key: &str) -> Option<Style> {
    index(&STYLES, key).checked_sub(1).map(|i| STYLE_ORDER[i])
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

/// How long Auto stays on one scene when the song's parts don't say otherwise.
const STAY: f64 = 26.;

/// The scenes Auto casts a song with: two for verses, one for hooks, one for breaks.
fn cast(seed: u64) -> [StageScene; 4] {
    use StageScene::*;
    const CASTS: [[StageScene; 4]; 7] = [
        [Footage, Liquid, Warp, Halo],
        [Footage, Rain, Kaleido, Aurora],
        [Liquid, Footage, Neon, Halo],
        [Footage, Aurora, Warp, Liquid],
        [Rain, Footage, Neon, Halo],
        [Footage, Halo, Kaleido, Rain],
        [Aurora, Footage, Warp, Halo],
    ];
    CASTS[(seed % CASTS.len() as u64) as usize]
}

/// Auto's scene at `pos`. Songs without lyrics move on every `STAY` seconds.
pub fn auto_scene(seed: u64, section: Option<(usize, Section)>, pos: f64) -> StageScene {
    let cast = cast(seed);
    let turn = |from: f64| ((pos - from).max(0.) / STAY) as u64;
    match section {
        Some((_, s)) => match s.part {
            Part::Hook => cast[2],
            Part::Break | Part::Intro | Part::Outro => cast[3],
            Part::Verse => cast[(turn(s.start) % 2) as usize],
        },
        None => {
            let order = [cast[3], cast[0], cast[2], cast[1]];
            order[(turn(0.) % 4) as usize]
        }
    }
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
    slow_bass: f32,
    loudest: f32,
    peak: f32,
    since_beat: f32,
}

impl Default for Pulse {
    fn default() -> Self {
        Self {
            motion: StageMotion { rate: 1., ..Default::default() },
            flow: 0.,
            punch: 0.,
            flash: 0.,
            rush: 0.,
            slow_bass: 0.,
            loudest: 0.25,
            peak: 0.4,
            since_beat: 1.,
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

        let rise = bass - self.slow_bass;
        ease(&mut self.slow_bass, bass, dt, 3.5);
        self.since_beat += dt;
        m.beat *= (-dt * 5.2).exp();
        self.punch *= (-dt * 8.).exp();
        self.flash *= (-dt * 9.).exp();
        self.rush *= (-dt * 4.5).exp();
        if playing && rise > 0.12 && bass > 0.34 && self.since_beat > 0.26 {
            self.since_beat = 0.;
            m.beat = if calm { 0.25 } else { 1. };
            self.punch = self.punch.max(0.35 + 0.65 * m.energy);
        }
        if calm {
            (self.punch, self.flash, self.rush) = (0., 0., 0.);
        }
        let rate = self.flow * if calm { 0.4 } else { 1. };
        m.rate = rate;
        m.time += dt * rate;
        m.travel += dt * rate * if calm { 0.6 } else { 0.55 + 0.9 * m.energy + 1.1 * m.bass * m.energy + 1.3 * m.beat * m.energy };
    }

    /// A new line or scene: `hard` cuts land with a flash and a rush toward the middle.
    pub fn cut(&mut self, hard: bool) {
        self.punch = self.punch.max(if hard { 1. } else { 0.45 });
        if hard {
            self.flash = self.flash.max(0.32);
            self.rush = 1.;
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
        assert_eq!(fixed_scene("auto"), None);
        assert_eq!(fixed_scene("from-the-future"), None);
        assert_eq!(fixed_scene("rain"), Some(StageScene::Rain));
        assert_eq!(fixed_scene("kaleido"), Some(StageScene::Kaleido));
        assert_eq!(fixed_style("type"), Some(Style::Type));
        assert_eq!(index(&LOOKS, ""), 0);
    }

    #[test]
    fn auto_changes_scene_for_the_hook_and_without_lyrics() {
        for seed in 0..14 {
            let at = |part, start, pos| auto_scene(seed, Some((0, Section { start, part })), pos);
            assert_ne!(at(Part::Verse, 0., 1.), at(Part::Hook, 0., 1.));
            assert_ne!(at(Part::Verse, 0., 1.), at(Part::Verse, 0., STAY + 1.));
            assert_ne!(auto_scene(seed, None, 1.), auto_scene(seed, None, STAY + 1.));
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
                let before = p.motion.beat;
                p.step(1. / 60., true, kick, &[kick; BANDS], calm);
                beats += (p.motion.beat > before) as i32;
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
