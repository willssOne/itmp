//! Runs the films: which one is on and when the next may start, and what each of them is told
//! about the song, the words and the camera.

use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use gpui::film::{self, Film, FilmArrival, FilmScene};
use gpui::stage::StageMotion;
use gpui::{App, Bounds, Context, Pixels, Window};

use super::super::Player;
use super::art::Art;
use super::director::{self, Picture, Style};
use super::films::{Cast, Reel, LOBBY};
use super::kinetic;
use super::paper::{self, Desk};
use super::show::{smooth, Show, Title};
use super::tempo::{Cut, Grid, Now, CALM};
use super::tune::{self, Dials, Letters};
use super::{Card, Cine, Tick, DISSOLVE};
use crate::cache::CineTune;
use crate::dna::{self, SongDna};

/// The longest a song's analysis is waited for before a film is picked without it.
const PATIENCE: f32 = 2.5;
/// The same for lyrics, and for the first sheets of paper.
const LYRICS: f32 = 1.;
const PRINTS: f32 = 2.5;
/// How far ahead a scene is got ready, in seconds.
const AHEAD: f64 = 3.;
/// Seconds a scene goes on moving when the words change while the music is paused.
const STIR: f32 = 1.6;
/// Songs whose analysis is kept.
const KEEP: usize = 4;
/// Seconds after which an unused paper workshop closes.
const IDLE: f32 = 4.;

/// What is known about the beats of the songs around this one.
#[derive(Default)]
pub struct Songs {
    ready: Vec<(String, Option<Arc<SongDna>>)>,
    loading: bool,
}

impl Songs {
    fn get(&self, file: &str) -> Option<&Option<Arc<SongDna>>> {
        self.ready.iter().find(|(f, _)| f == file).map(|(_, d)| d)
    }

    fn put(&mut self, file: String, dna: Option<SongDna>) {
        self.ready.push((file, dna.map(Arc::new)));
        if self.ready.len() > KEEP {
            self.ready.remove(0);
        }
    }
}

/// Everything a paused picture depends on: while it stays the same, so does the picture.
#[derive(Clone, PartialEq)]
struct Frozen {
    pos: f64,
    size: [f32; 3],
    floor: f32,
    bars: f32,
    look: String,
    tune: CineTune,
    style: Option<Style>,
    asleep: f32,
    fade: f32,
    script: u64,
}

/// The film on screen.
pub struct Running {
    pub reel: &'static Reel,
    take: u64,
    arrival: FilmArrival,
    file: String,
    art: Arc<Art>,
    cut: Cut,
    /// Seconds it has been on, music or not.
    up: f32,
    /// 0 while something older is still over it, 1 when it fills the screen.
    pub shown: f32,
    /// An older scene takes over.
    leaving: bool,
    text_box: Option<[f32; 4]>,
    last: Option<Film>,
    frozen: Option<Frozen>,
    stir: f32,
    /// The number of a stop-motion film's pose, and the time since.
    pose: i64,
    owed: f32,
}

impl Running {
    /// The colours it made up for a song without a cover.
    pub fn plain_art(&self, file: &str) -> Option<Arc<Art>> {
        (self.file == file && self.art.image.is_none()).then(|| self.art.clone())
    }
}

#[derive(Default)]
pub struct Projector {
    pub songs: Songs,
    grid: Grid,
    grid_key: Option<(u64, bool)>,
    /// Auto's films for this song.
    cast: Option<[&'static Reel; 3]>,
    /// Seconds this song has been on.
    song_up: f32,
    pub on: Option<Running>,
    /// What should be on, if it isn't yet, and for how long already.
    due: Option<(&'static Reel, f32)>,
    desks: Vec<(Cast, Desk, f32)>,
    /// The settings of this frame.
    tune: CineTune,
}

/// Who paints the words of a film's frame.
pub enum Words {
    Type(Show),
    /// They are cards, or the frame is the same as the last.
    None,
}

impl Words {
    pub fn paint(&self, area: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        match self {
            Words::Type(show) => show.paint(area, window, cx),
            Words::None => {}
        }
    }
}

/// What the player asks for by hand.
pub struct Asked {
    pub scene: Option<Picture>,
    pub style: Option<Style>,
    pub look: String,
    pub letters: Letters,
    pub dials: Dials,
    pub tune: CineTune,
}

impl Projector {
    pub fn knowing(songs: Songs) -> Self {
        Self { songs, ..Default::default() }
    }

    /// Forgets the song. The film goes on until the new song's can start.
    pub fn new_song(&mut self) {
        (self.cast, self.song_up) = (None, 0.);
    }

    /// Has Auto choose its scenes again.
    pub fn recast(&mut self) {
        self.cast = None;
    }

    pub fn close(&mut self, window: &mut Window) {
        for (_, desk, _) in self.desks.drain(..) {
            desk.close(window);
        }
        self.on = None;
    }

    /// Whether the picture is all film.
    pub fn is_full(&self) -> bool {
        self.on.as_ref().is_some_and(|r| r.shown >= 1.)
    }

    fn desk(&mut self, cast: Cast) -> &mut Desk {
        let at = self.desks.iter().position(|d| d.0 == cast).unwrap_or_else(|| {
            self.desks.push((cast, Desk::new(), 0.));
            self.desks.len() - 1
        });
        self.desks[at].2 = 0.;
        &mut self.desks[at].1
    }
}

impl Player {
    /// Starts finding a song's beats unless they are known or being looked for.
    pub(super) fn load_cine_dna(&mut self, file: &str, cx: &mut Context<Self>) {
        let songs = &mut self.cine.films.songs;
        if file.is_empty() || songs.loading || songs.get(file).is_some() {
            return;
        }
        songs.loading = true;
        let (dir, name) = (self.eng.dir.clone(), file.to_string());
        let work = cx.background_executor().spawn(async move { (dna::load_with_drive(&dir, &name), name) });
        cx.spawn(async move |this, cx| {
            let (dna, name) = work.await;
            let _ = this.update(cx, |p, cx| {
                p.cine.films.songs.loading = false;
                p.cine.films.songs.put(name, dna);
                p.notify_root(cx);
            });
        })
        .detach();
    }
}

impl Cine {
    /// The scene there should be now, or `None` while that can't be said yet.
    pub(super) fn wanted(&mut self, tick: &Tick, asked: &Asked, lyrics_known: bool) -> Option<Picture> {
        let films = &mut self.films;
        films.song_up += tick.dt;
        films.tune.clone_from(&asked.tune);
        let known = films.songs.get(&self.song);
        let key = (self.script_key, known.is_some_and(|d| d.is_some()));
        if films.grid_key != Some(key) {
            films.grid = Grid::new(known.and_then(|d| d.as_deref()), &self.script);
            films.grid_key = Some(key);
        }
        if let Some(Picture::Stage(_)) = asked.scene {
            return asked.scene;
        }
        if self.song.is_empty() || !film::supported() {
            return Some(Picture::Stage(gpui::stage::StageScene::Aurora));
        }
        let settled = known.is_some() || films.song_up > PATIENCE;
        if asked.scene.is_some() {
            return asked.scene.filter(|_| settled);
        }
        if films.cast.is_none() && settled && (lyrics_known || films.song_up > LYRICS) {
            films.cast = Some(director::cast(self.seed, films.grid.heat, &asked.tune.skip));
        }
        let cast = films.cast?;
        let reel = cast[director::auto_scene(self.script.section_at(tick.pos), &self.script.sections, tick.heard)];
        // A film stays on for a while, and then gives way between two lines.
        let on = films.on.as_ref().filter(|r| r.file == self.song && !r.leaving && cast.iter().any(|c| c.key() == r.reel.key()));
        if let Some(on) = on.filter(|r| r.reel.key() != reel.key()) {
            let between = tick.lead.is_none() || tick.lead != self.lead;
            let waiting = films.due.is_some_and(|(due, _)| due.key() == reel.key());
            if on.up < director::LEAST || !(between || waiting) {
                return Some(Picture::Reel(on.reel));
            }
        }
        Some(Picture::Reel(reel))
    }

    /// Starts the film that is wanted as soon as it can be shown, and gets the ones after it
    /// ready. Until then the last picture goes on.
    pub(super) fn change_film(&mut self, wanted: Option<Picture>, art: Option<&Arc<Art>>, tick: &Tick, song: (&str, &str), window: &mut Window) -> Option<&'static FilmScene> {
        let films = &mut self.films;
        for desk in &mut films.desks {
            desk.2 += tick.dt;
        }
        while let Some(at) = films.desks.iter().position(|d| d.2 > IDLE) {
            films.desks.remove(at).1.close(window);
        }
        if let Some(on) = &mut films.on {
            on.up += tick.dt;
            on.leaving = matches!(wanted, Some(Picture::Stage(_)));
        }
        let empty = films.on.is_none() && self.takes.is_empty();
        let reel = match wanted {
            Some(Picture::Reel(reel)) => reel,
            Some(Picture::Stage(_)) => {
                films.due = None;
                return None;
            }
            None if empty => &LOBBY,
            None => return None,
        };
        let art = art?;
        let same = films.on.as_ref().is_some_and(|r| r.reel.key() == reel.key() && r.file == self.song && Arc::ptr_eq(&r.art, art));
        if same {
            films.due = None;
            return self.after(reel, art, tick, song, window);
        }
        let waited = match films.due {
            Some((due, waited)) if due.key() == reel.key() => waited + tick.dt,
            _ => 0.,
        };
        films.due = Some((reel, waited));
        // What is on screen may be wanted again at once: a new song, or its cover came late.
        let ready = film::is_ready(&reel.scene);
        let printed = !reel.is_paper() || {
            let busy = self.rehearse(reel, art, tick, 0., song, window);
            !busy || waited > PRINTS
        };
        let films = &mut self.films;
        let settled = films.on.as_ref().is_none_or(|r| r.up > 0.5);
        if (ready && printed && settled) || (empty && std::ptr::eq(reel, &LOBBY)) || (films.on.is_none() && !empty) {
            self.start(reel, art, tick.heard);
            self.films.due = None;
        } else if empty {
            self.start(&LOBBY, art, tick.heard);
        }
        Some(&reel.scene)
    }

    fn start(&mut self, reel: &'static Reel, art: &Arc<Art>, heard: f64) {
        static TAKES: AtomicU64 = AtomicU64::new(1);
        let films = &mut self.films;
        let shown = films.on.as_ref().map_or(if self.takes.is_empty() { 1. } else { 0. }, |r| r.shown);
        // Songs are announced by a cut, unless they are quiet ones.
        let loud = films.grid.heat > CALM;
        if films.on.is_some() && loud {
            self.pulse.cut(false, films.grid.heat);
        }
        let worded = films.on.as_ref().is_some_and(|r| r.reel.is_paper() || r.text_box.is_some());
        let arrival = match worded {
            false => FilmArrival::Dissolve,
            true if loud => FilmArrival::Cut,
            true => FilmArrival::Dip,
        };
        films.on = Some(Running {
            reel,
            take: TAKES.fetch_add(1, Ordering::Relaxed),
            arrival,
            file: self.song.clone(),
            art: art.clone(),
            cut: Cut::new(&films.grid, heard),
            up: 0.,
            shown,
            leaving: false,
            text_box: None,
            last: None,
            frozen: None,
            stir: STIR,
            pose: i64::MIN,
            owed: 0.,
        });
    }

    /// The film after `reel`, to be compiled; paper that is needed soon is printed.
    fn after(&mut self, reel: &'static Reel, art: &Arc<Art>, tick: &Tick, song: (&str, &str), window: &mut Window) -> Option<&'static FilmScene> {
        let cast = self.films.cast?;
        let soon = cast[director::auto_scene(self.script.section_at(tick.pos + AHEAD), &self.script.sections, tick.heard + AHEAD)];
        let next = [soon].into_iter().chain(cast).find(|r| !film::is_ready(&r.scene));
        if next.is_none() && soon.is_paper() && soon.key() != reel.key() {
            self.rehearse(soon, art, tick, AHEAD, song, window);
        }
        next.map(|r| &r.scene)
    }

    /// Has the sheets of a paper scene printed for the moment `ahead` seconds from now. True
    /// while some are missing.
    fn rehearse(&mut self, reel: &'static Reel, art: &Arc<Art>, tick: &Tick, ahead: f64, song: (&str, &str), window: &mut Window) -> bool {
        let t = tick.pos + ahead;
        let scene = paper::Scene {
            cast: reel.cast,
            size: tick.device(),
            t,
            cover: &art.cover,
            line: self.script.lead_at(t),
            leaving: None,
            title: None,
            shot: 1,
            knobs: tune::knobs(&self.films.tune, reel),
        };
        let (key, script, len) = (self.script_key, self.script.clone(), tick.len);
        let desk = self.films.desk(reel.cast);
        desk.tell(key, &script, song.0, song.1, len);
        desk.pose(&scene, window);
        desk.is_busy()
    }

    /// Whether this song may be shown with footage that hasn't been looked for.
    pub(super) fn wants_clip(&self, asked: &Asked) -> bool {
        let cuts = |reel: &Reel| reel.is_filmed(&tune::knobs(&asked.tune, reel));
        let soon = match asked.scene {
            Some(Picture::Reel(reel)) => cuts(reel),
            Some(Picture::Stage(_)) => false,
            None => self.films.cast.is_some_and(|c| c.iter().any(|r| cuts(r))),
        };
        soon && !self.clips.knows(&self.song)
    }

    /// This frame of the film that is on, and its words.
    pub(super) fn film(&mut self, tick: &Tick, asked: &Asked, card: Option<&Card>, next: Option<&'static FilmScene>, song: (&str, &str), window: &mut Window) -> Option<(Film, Words)> {
        let mut run = self.films.on.take()?;
        let reel = run.reel;
        // Over an older scene it waits until it can be shown.
        if run.leaving {
            run.shown -= tick.dt / DISSOLVE;
            if run.shown <= 0. {
                return None;
            }
        } else if run.shown < 1. && (film::is_ready(&reel.scene) || run.up > 4.) {
            run.shown = (run.shown + tick.dt / DISSOLVE).min(1.);
        }

        // Paper is printed for one song: the last page of the old one lies there until the new
        // film can start.
        if let Some(last) = run.last.as_ref().filter(|_| run.file != self.song) {
            let film = Film { still: true, opacity: smooth(run.shown), next, cards: Vec::new(), ..last.clone() };
            self.films.on = Some(run);
            return Some((film, Words::None));
        }

        let asleep = 1. - self.pulse.flow;
        let size = [tick.w, tick.h, tick.scale];
        let paused = self.pulse.flow == 0.;
        let mut still = false;
        let mut frozen = Frozen {
            pos: tick.pos,
            size,
            floor: tick.floor,
            bars: tick.bars,
            look: asked.look.clone(),
            tune: asked.tune.clone(),
            style: asked.style,
            asleep,
            fade: tick.fade,
            script: self.script_key,
        };
        run.stir = (run.stir - tick.dt).max(0.);
        run.owed += tick.dt;
        if let Some(fps) = reel.fps {
            // Between two poses of a stop-motion film nothing moves at all.
            let pose = (tick.pos * fps as f64).floor() as i64;
            let printing = self.films.desk(reel.cast).is_busy() && run.owed > 1. / fps;
            // The words don't dodge the controls here, and the position is the pose.
            (frozen.pos, frozen.floor, frozen.bars, frozen.style) = (0., 0., 0., None);
            let same = pose == run.pose && run.frozen.as_ref() == Some(&frozen);
            if let Some(last) = run.last.as_ref().filter(|_| same && !printing) {
                let film = Film { still: true, opacity: smooth(run.shown), next, ..last.clone() };
                self.films.on = Some(run);
                return Some((film, Words::None));
            }
            (run.pose, run.frozen) = (pose, Some(frozen));
        } else if paused {
            still = run.frozen.as_ref() == Some(&frozen) && run.stir == 0. && !run.cut.is_settling();
            if run.frozen.as_ref() != Some(&frozen) {
                // The words moved on: the scene gets some time to follow them.
                let moved = |f: &Frozen| f.pos != frozen.pos || f.tune != frozen.tune || f.style != frozen.style || f.size != frozen.size || f.script != frozen.script;
                if run.frozen.as_ref().is_some_and(moved) {
                    run.stir = STIR;
                }
                run.frozen = Some(frozen);
            }
        } else {
            run.frozen = None;
        }
        let real = std::mem::take(&mut run.owed);
        let dt = real * if run.stir > 0. { 1. } else { self.pulse.flow };

        let cold = self.films.grid.heat < CALM;
        let mut words = Words::None;
        match reel.cast {
            Cast::Type => {
                let show = self.show(window, tick, asked.style, asked.letters, Some(&reel.letters), cold, card, run.art.tint());
                run.text_box = show.text_box(tick.w, tick.h);
                words = Words::Type(show);
            }
            Cast::Zine | Cast::Posters => {}
        }
        let now = Now {
            dt,
            real,
            pos: tick.pos,
            heard: tick.heard,
            script: &self.script,
            grid: &self.films.grid,
            line: tick.lead,
            title: card.is_some(),
            text_box: run.text_box,
            calm: tick.calm,
            dials: asked.dials,
        };
        run.cut.show.knobs = tune::knobs(&asked.tune, reel);
        run.cut.step(reel, &now, &mut self.pulse);
        let mut cards = Vec::new();
        if reel.is_paper() {
            let scene = paper::Scene {
                cast: reel.cast,
                size: tick.device(),
                t: tick.pos,
                cover: &run.art.cover,
                line: tick.lead,
                // A paused page is posed once, so what is on its way is there already.
                leaving: self.leaving.filter(|_| tick.playing).map(|(i, age)| (i, age as f64)),
                title: card.map(|c| if tick.playing { c.clock } else { c.clock.max(2.) } as f64),
                shot: run.cut.show.cut[0] as i64,
                knobs: run.cut.show.knobs,
            };
            let (key, script) = (self.script_key, self.script.clone());
            let desk = self.films.desk(reel.cast);
            desk.tell(key, &script, song.0, song.1, tick.len);
            let posed = desk.pose(&scene, window);
            (cards, run.text_box, run.cut.show.notes) = (posed.cards, posed.text_box, posed.notes);
        }

        // Real pictures instead of the cover. They run faster on the beats, as in a fan edit.
        let footage = reel.is_filmed(&run.cut.show.knobs).then(|| {
            let rate = if tick.calm { 1. } else { 0.7 + 1.1 * self.pulse.motion.beat };
            self.clips.play(&self.song, run.cut.show.cut[0] as i64, self.seed, run.cut.show.cut[3] > 0.5, dt * rate)
        });
        let footage = footage.flatten();
        if !reel.is_paper() {
            run.cut.show.notes = [0.; 16];
            if let Some(f) = &footage {
                run.cut.show.notes[..3].copy_from_slice(&[1., f.levels[0], f.levels[1]]);
            }
        }

        let mut camera = run.cut.camera(reel, &asked.look, &self.pulse, tick.calm, &asked.dials);
        camera.saturation *= 1. - 0.45 * asleep;
        camera.vignette = (camera.vignette + 0.2 * asleep).min(1.);
        camera.exposure *= 1. - 0.22 * asleep;
        camera.letterbox = if reel.is_paper() { 0. } else { tick.bars };
        camera.fade = tick.fade;
        let film = Film {
            scene: &reel.scene,
            take: run.take,
            arrival: run.arrival,
            still,
            motion: StageMotion {
                seed: (self.seed % 1000) as f32 / 10.,
                age: run.cut.age,
                progress: tick.progress(),
                focus: run.cut.focus,
                shot: run.cut.shot,
                ..self.pulse.motion
            },
            show: run.cut.show,
            palette: run.art.palette,
            image: footage.map(|f| f.image).or_else(|| run.art.image.clone()),
            soft: run.art.soft.clone(),
            camera,
            words: reel.words,
            soft_cuts: run.cut.soft_cuts,
            speed: self.speed,
            cards,
            opacity: smooth(run.shown),
            next,
        };
        run.last = reel.fps.is_some().then(|| film.clone());
        self.films.on = Some(run);
        Some((film, words))
    }

    /// Whether the film moves by itself while the music doesn't.
    pub(super) fn film_is_restless(&self) -> bool {
        let films = &self.films;
        let Some(on) = &films.on else { return films.due.is_some() };
        let changing = on.leaving || on.shown < 1. || films.due.is_some();
        let printing = on.reel.is_paper() && films.desks.iter().any(|d| d.0 == on.reel.cast && d.1.is_busy());
        // Between two poses of a stop-motion film nothing settles.
        let settling = on.reel.fps.is_none() && (on.stir > 0. || on.cut.is_settling());
        changing || printing || settling || film::busy() || !film::is_ready(&on.reel.scene)
    }

    /// Seconds until a stop-motion film's next pose, if one is all there is to see.
    pub(super) fn next_pose(&self, pos: f64) -> Option<f64> {
        let on = self.films.on.as_ref()?;
        let fps = on.reel.fps? as f64;
        Some((on.pose + 1) as f64 / fps - pos)
    }

    pub(super) fn title(&mut self, window: &Window, card: &Card, set: &kinetic::Setting, artist: f32) -> Rc<Title> {
        if let Some((.., title)) = self.titles.iter().find(|t| t.0 == (card.title.clone(), card.artist.clone()) && t.1 == *set) {
            return title.clone();
        }
        let title = Rc::new(Title::new(window, &card.title, &card.artist, set, artist));
        self.titles.push(((card.title.clone(), card.artist.clone()), *set, title.clone()));
        if self.titles.len() > 3 {
            self.titles.remove(0);
        }
        title
    }

    pub(super) fn film_info(&self) -> String {
        let on = self.films.on.as_ref();
        let name = on.map_or("none", |r| r.reel.key());
        let cut = on.map_or(0., |r| r.cut.show.cut[0]);
        format!("{name}, shot {cut}, heat {:.2}, printing {}, {}", self.films.grid.heat, self.films.desks.iter().any(|d| d.1.is_busy()), self.clips.info())
    }
}

