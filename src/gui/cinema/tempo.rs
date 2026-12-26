//! The song's clockwork, and how a film is cut to it: how hot the song is, where its beats are,
//! when shots change and what a scene is told about all of it.

use gpui::film::{FilmCamera, FilmShow};

use super::canvas::hash;
use super::director::Pulse;
use super::films::{regrade, stock, Reel};
use super::tune::Dials;
use super::words::Script;
use crate::dna::SongDna;

/// Songs cooler than this are ballads: no hard cuts, no shouting.
pub const CALM: f32 = 0.35;

fn sat(x: f32) -> f32 {
    x.clamp(0., 1.)
}

fn ease(from: &mut f32, to: f32, dt: f32, rate: f32) {
    *from += (to - *from) * (1. - (-dt * rate).exp());
}

/// Beats and heat of one song.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    beats: Vec<f64>,
    /// Seconds between beats, when nothing better is known.
    period: f64,
    /// A beat that starts a bar.
    bar: usize,
    /// 0 a ballad ..= 1 rage: how clear the beat is and how fast the words come. A song with no
    /// drums to speak of stays cold however loud it gets.
    pub heat: f32,
}

impl Default for Grid {
    fn default() -> Self {
        Self { beats: Vec::new(), period: 0.5, bar: 0, heat: 0.3 }
    }
}

impl Grid {
    pub fn new(dna: Option<&SongDna>, script: &Script) -> Self {
        let fast = sat((script.words_a_second() - 1.3) / 1.7);
        // Songs that can't be listened to first are judged by their words alone.
        let Some(dna) = dna else { return Self { heat: 0.25 + 0.45 * fast, ..Self::default() } };
        let clear = dna.drive.map_or(dna.beat_conf, |d| sat((d - 1.45) / 0.85));
        Self {
            beats: dna.beats.clone(),
            period: dna.bpm.map_or(0.5, |b| 60. / b.max(30.)),
            bar: dna.downbeat_offset.unwrap_or(0) % 4,
            heat: clear * (0.48 + 0.52 * fast),
        }
    }

    /// Beats since the first bar, at `t` seconds.
    fn clock(&self, t: f64) -> f64 {
        let n = self.beats.len();
        let at = match self.beats.partition_point(|b| *b <= t) {
            _ if n < 2 => t / self.period,
            0 => (t - self.beats[0]) / self.period,
            i if i == n => (n - 1) as f64 + (t - self.beats[n - 1]) / self.period,
            i => (i - 1) as f64 + (t - self.beats[i - 1]) / (self.beats[i] - self.beats[i - 1]).max(0.05),
        };
        at - self.bar as f64
    }

    /// How many times people jump per beat: always a tempo they can jump to.
    fn fold(&self) -> f64 {
        if self.period > 60. / 95. { 2. } else { 1. }
    }
}

/// This frame's news for [`Cut::step`].
pub struct Now<'a> {
    /// Seconds the scene moves on: none while the music is paused.
    pub dt: f32,
    /// Seconds since the last frame.
    pub real: f32,
    /// Where the lyrics are, and where the music is.
    pub pos: f64,
    pub heard: f64,
    pub script: &'a Script,
    pub grid: &'a Grid,
    pub line: Option<usize>,
    /// The title card is up.
    pub title: bool,
    /// Where the words are, in shares of the frame.
    pub text_box: Option<[f32; 4]>,
    /// Reduced motion.
    pub calm: bool,
    pub dials: Dials,
}

/// One take of a film: its shots and everything about the song its scene follows.
pub struct Cut {
    pub show: FilmShow,
    pub shot: [f32; 4],
    pub focus: f32,
    /// Seconds since the take began.
    pub age: f32,
    pub heat: f32,
    /// Shots that began with a dissolve.
    pub soft_cuts: u64,
    line: Option<usize>,
    word: Option<usize>,
    /// Beats to add to the song's clock, so the take's never jumps.
    shift: f64,
    beats: f64,
    glide: f32,
    glide_speed: f32,
    drums: f32,
    drive: f32,
    /// Beats heard when it was last asked.
    heard: u32,
    settling: bool,
}

impl Cut {
    pub fn new(grid: &Grid, pos: f64) -> Self {
        let clock = grid.clock(pos);
        // Counted from a bar near the start, where numbers are still exact.
        let shift = -(clock / 4.).floor() * 4.;
        Self {
            show: FilmShow::default(),
            shot: [0.5, 0.5, 1.04, 0.],
            focus: 1.,
            age: 0.,
            heat: grid.heat,
            soft_cuts: 0,
            line: None,
            word: None,
            shift,
            beats: clock + shift,
            glide: 0.,
            glide_speed: 0.,
            drums: 0.6,
            drive: 0.5,
            heard: 0,
            settling: true,
        }
    }

    /// The shortest a shot may last, in seconds: about 11 for a ballad, 3 for rage; hooks move faster.
    fn hold(&self, reel: &Reel, hook: bool, calm: bool, dials: &Dials) -> f32 {
        12. * (-1.6 * self.heat).exp() * if hook { 0.62 } else { 1. } * reel.hold * if calm { 2. } else { 1. } * dials.hold()
    }

    fn cut(&mut self, reel: &Reel, calm: bool) {
        let soft = calm || reel.soft.unwrap_or(self.heat < 0.65);
        if soft && self.show.cut[0] > 0. {
            self.soft_cuts += 1;
            self.show.dissolve = 1.;
        }
        self.show.cut[0] += 1.;
        self.show.cut[1] = 0.;
        let n = self.show.cut[0] as i64;
        let (r, q) = (hash(n, 5), hash(n, 9));
        self.shot = match n % 4 {
            0 => [0.5, 0.5, 1.04, 0.],
            1 => [0.35 + r * 0.3, 0.35 + q * 0.2, 1.75, (r - 0.5) * 0.05],
            2 => [0.4 + r * 0.2, 0.4, 1.28, (0.5 - r) * 0.05],
            _ => [0.4 + q * 0.2, 0.32 + r * 0.2, 2.35, (q - 0.5) * 0.09],
        };
    }

    pub fn step(&mut self, reel: &Reel, now: &Now, pulse: &mut Pulse) {
        let Now { dt, real, pos, heard, script, grid, calm, dials, .. } = *now;
        self.heat = grid.heat;
        self.age += dt;
        self.show.dt = dt;
        let show = &mut self.show;
        for age in show.cut[1..3].iter_mut().chain([&mut show.hit[2]]) {
            *age = (*age + dt).min(1000.);
        }
        let hit = std::mem::replace(&mut self.heard, pulse.beats) != pulse.beats;
        let line = now.line.map(|i| (i, &script.leads[i]));
        let hook = line.is_some_and(|(_, l)| l.hook);
        if now.line != self.line {
            let was_hook = self.line.and_then(|i| script.leads.get(i)).is_some_and(|l| l.hook);
            (self.line, self.word) = (now.line, None);
            if line.is_some() {
                self.show.cut[2] = 0.;
                let age = self.show.cut[1];
                if self.show.cut[0] == 0. || age > self.hold(reel, hook, calm, &dials) || (hook && !was_hook && age > 1.5_f32.max(1.5 * dials.hold())) {
                    self.cut(reel, calm);
                }
                if (hook || self.show.cut[1] == 0.) && !calm {
                    pulse.cut(hook, self.heat);
                }
            }
        }
        match line {
            Some((_, l)) => {
                let word = l.words.iter().rposition(|w| w.start <= pos);
                if word > self.word {
                    self.word = word;
                    self.show.hit[1] += 1.;
                    self.show.hit[2] = 0.;
                }
                if hook && self.heat > 0.7 && self.show.cut[1] > self.hold(reel, true, calm, &dials) && hit {
                    self.cut(reel, calm);
                }
            }
            None => {
                self.show.cut[2] = 100.;
                // Between lines a cut lands on a beat.
                if self.show.cut[1] > self.hold(reel, false, calm, &dials).max(3.) && hit {
                    self.cut(reel, calm);
                }
            }
        }

        // The take's own beat clock follows the song's. After a jump in the song it goes on from
        // where it was, on the beat.
        let clock = grid.clock(heard) + self.shift;
        let ahead = dt as f64 / grid.period;
        if (clock - self.beats - ahead).abs() > 1. {
            self.shift += (self.beats - clock).round();
        }
        let to = grid.clock(heard) + self.shift;
        self.beats += ahead + (to - self.beats - ahead) * (1. - (-dt as f64 * 7.).exp());
        let fold = grid.fold();
        self.drums = if hit { 1. } else { self.drums * (-dt / 2.4).exp() };
        ease(&mut self.drive, if calm { 0. } else { (self.drums * 1.35).min(1.) }, dt, 2.2);
        self.show.dance = [(grid.period / fold) as f32, (self.beats * fold) as f32, self.drive];

        self.show.dissolve = (self.show.dissolve - real / if self.heat < 0.4 { 1.5 } else { 0.4 }).max(0.);
        // Critically damped, so the camera leaves and arrives softly.
        let g = 0.8 + 2.5 * self.heat;
        self.glide_speed += ((self.show.cut[0] - self.glide) * g * g - 2. * g * self.glide_speed) * dt;
        self.glide += self.glide_speed * dt;
        self.show.pace = [self.heat, self.beats as f32, self.glide];

        let singing = script.hook_since(pos).is_some();
        ease(&mut self.show.cut[3], singing as u32 as f32, real, 9.);
        let up = line.is_some() || now.title || script.next_after(pos).is_some_and(|(_, left)| left < 1.4);
        let text = up as u32 as f32;
        ease(&mut self.focus, 1. - text, real, 2.2);
        ease(&mut self.show.text, text, real, 6.);
        self.settling = (self.focus - 1. + text).abs() > 0.01 || self.show.dissolve > 0.;
        self.show.title = now.title as u32 as f32;
        let to = now.text_box.unwrap_or([0.5; 4]);
        self.show.text_box.iter_mut().zip(to).for_each(|(v, to)| ease(v, to, real, 9.));
        self.show.hit[0] = pulse.beats as f32;
        self.show.hit[3] = pulse.snare;
    }

    /// Whether something still moves that doesn't need the music to.
    pub fn is_settling(&self) -> bool {
        self.settling
    }

    /// The camera for this frame.
    pub fn camera(&self, reel: &Reel, look: &str, pulse: &Pulse, calm: bool, dials: &Dials) -> FilmCamera {
        let mut c = stock(look).map_or(reel.camera, |stock| regrade(reel.camera, stock));
        if !calm {
            self.jolt(&mut c, reel, pulse);
        }
        dials.film(&mut c);
        c
    }

    fn jolt(&self, c: &mut FilmCamera, reel: &Reel, pulse: &Pulse) {
        let m = &pulse.motion;
        let wild = if self.show.cut[3] > 0.5 { 1. } else { 0.5 };
        let jolt = pulse.punch.powi(2) * wild * (0.3 + 0.7 * m.energy) * reel.shake;
        let t = m.time;
        c.shake = [(t * 47.).sin() * 0.0034 * jolt, (t * 59. + 1.7).sin() * 0.0044 * jolt];
        c.roll = (t * 31.).sin() * 0.0045 * jolt;
        // Paper lies still; everything else is framed a little closer, so a jolt never shows an edge.
        c.zoom = 1.012 + (pulse.punch * (0.014 + 0.022 * wild) + 0.006 * m.bass) * reel.shake;
        c.aberration += (m.beat * 0.0012 + pulse.punch * 0.0016 + pulse.rush * 0.006) * (0.5 + wild) * reel.shake;
        c.radial = ((pulse.rush * 0.9 + m.beat * 0.1 * wild * m.energy) * reel.shake).min(1.);
        c.flash = pulse.flash * reel.flash;
    }
}

#[cfg(test)]
mod tests {
    use super::super::films::{STORM, WET_PAINT};
    use super::super::words::Script;
    use super::*;
    use crate::lyrics::LrcLine;

    fn grid(heat: f32) -> Grid {
        Grid { beats: (0..400).map(|i| 0.3 + i as f64 * 0.5).collect(), period: 0.5, bar: 1, heat }
    }

    fn song() -> Script {
        let line = |i: usize| LrcLine { time_sec: 2. + i as f64 * 2.5, text: format!("line number {i}"), aligned: false, audio_matched: false, words: vec![] };
        Script::new(&(0..30).map(line).collect::<Vec<_>>(), 90.)
    }

    fn run(reel: &Reel, grid: &Grid, from: f64, secs: f64) -> (Cut, Vec<f64>) {
        let (script, mut cut, mut pulse) = (song(), Cut::new(grid, from), Pulse::default());
        let mut cuts = Vec::new();
        for i in 0..(secs * 60.) as usize {
            let pos = from + i as f64 / 60.;
            let before = cut.show.cut[0];
            let kick = if (pos - 0.3).rem_euclid(0.5) < 0.08 { 0.9 } else { 0.1 };
            pulse.step(1. / 60., true, kick, &[kick; gpui::stage::BANDS], false);
            let now = Now { dt: 1. / 60., real: 1. / 60., pos, heard: pos, script: &script, grid, line: script.lead_at(pos), title: false, text_box: None, calm: false, dials: Dials::of(&Default::default()) };
            cut.step(reel, &now, &mut pulse);
            if cut.show.cut[0] > before {
                cuts.push(pos);
            }
        }
        (cut, cuts)
    }

    #[test]
    fn ballads_are_cut_slowly_and_rage_is_not() {
        let most = |heat| run(&STORM, &grid(heat), 0., 60.).1.len();
        let slow = run(&WET_PAINT, &grid(0.05), 0., 60.).1;
        assert!(slow.len() <= 6 && slow.windows(2).all(|w| w[1] - w[0] > 9.), "{slow:?}");
        assert!(most(1.) > most(0.) + 2);
    }

    #[test]
    fn the_beat_clock_is_whole_on_beats_and_survives_jumps() {
        let g = grid(0.8);
        let (cut, _) = run(&STORM, &g, 0., 20.);
        let off = |cut: &Cut, pos: f64| {
            let d = cut.show.pace[1] as f64 - (pos - 0.3) / 0.5;
            (d - d.round()).abs()
        };
        assert!(off(&cut, 20.) < 0.05, "{}", cut.show.pace[1]);
        // A jump of ten seconds and a bit: the clock goes on from where it was.
        let (script, mut cut, mut pulse) = (song(), cut, Pulse::default());
        let before = cut.show.pace[1];
        for i in 0..120 {
            let pos = 33.37 + i as f64 / 60.;
            cut.step(&STORM, &Now { dt: 1. / 60., real: 1. / 60., pos, heard: pos, script: &script, grid: &g, line: None, title: false, text_box: None, calm: false, dials: Dials::of(&Default::default()) }, &mut pulse);
            if i == 0 {
                assert!((cut.show.pace[1] - before).abs() < 0.2);
            }
        }
        assert!(off(&cut, 33.37 + 119. / 60.) < 0.05);
    }

    #[test]
    fn songs_without_beats_still_have_a_clock() {
        let g = Grid::new(None, &Script::default());
        assert!(g.clock(10.) > g.clock(9.) && g.heat < CALM);
    }

    #[test]
    fn bars_start_on_a_multiple_of_four() {
        assert!((grid(1.).clock(0.8) - 0.).abs() < 1e-9 && (grid(1.).clock(2.8) - 4.).abs() < 1e-9);
    }
}
