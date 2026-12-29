//! Cinema: the song as a music video. Most scenes are films (`films`, run by `projector`):
//! shaders that are given the words, the beat and the cover, and make a picture of all three.
//! The older ones are a scene lit by the cover with moving type on top (`director`). The lyrics
//! are timed by `words`, set by `kinetic` and placed by `show`; the controls get out of the way
//! (`dock`).

use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::stage::{Stage, StageLayer, StageMotion, StageScene};
use gpui::{canvas, div, hsla, prelude::*, px, AnyElement, Context, MouseButton, Window};

use super::{style::*, Player};
use crate::View;

pub(super) mod art;
mod canvas;
mod clip;
mod director;
mod dock;
mod films;
mod kinetic;
mod paper;
mod poster;
mod projector;
mod show;
mod tempo;
mod tune;
mod words;
mod xerox;

use art::Art;
use director::{Picture, Style};
use kinetic::{Beat, Block, Face, Lettering, Room, Row, Setting};
use projector::{Asked, Projector};
use show::{smooth, Corner, Line, Rolling, Show, Title, Voice};
use tune::{Dials, Letters};
use words::Script;

/// Seconds one scene takes to dissolve into the next.
const DISSOLVE: f32 = 0.9;
/// Pixels a scene may shade per frame; larger windows are drawn smaller and enlarged.
const PIXELS: f32 = 2.6e6;
/// Laid out lines kept around.
const BLOCKS: usize = 32;
/// How long the title stays up over an instrumental start.
const TITLE: f32 = 8.;

/// A scene on screen; the newest is on top and the ones below it are on their way out.
struct Take {
    scene: StageScene,
    key: String,
    art: Arc<Art>,
    age: f32,
}

/// The Full Player's backdrop: the song's colours as slow liquid. It moves on the GPU between
/// redraws, so nothing has to be laid out again for it.
#[derive(Default)]
struct Plate {
    key: String,
    art: Option<Arc<Art>>,
    old: Option<Arc<Art>>,
    /// Seconds the newest art has been up, and the clock it is counted on.
    age: f32,
    at: f32,
    travel: f32,
    rate: f32,
    bass: f32,
}

/// The scrolling column of the Flow style.
#[derive(Default)]
struct Flow {
    at: usize,
    /// Where the column was when `at` changed, relative to where it's going.
    shift: f32,
    age: f32,
    alpha: f32,
    /// 1 while backing vocals need the space under the current line.
    duck: f32,
}

impl Flow {
    /// How far row `d` lines away from the current one still has to go: later rows follow a
    /// little behind.
    fn offset(&self, d: isize) -> f32 {
        let t = ((self.age - d.max(0) as f32 * 0.035) / 0.62).clamp(0., 1.);
        self.shift * (1. - t).powi(4)
    }
}

pub(super) struct Cine {
    pub arts: art::ArtStore,
    /// The song's art as it was last shown.
    worn: Option<(String, Arc<Art>)>,
    plate: Plate,
    dock: dock::Dock,
    films: Projector,
    clips: clip::Deck,
    script: Rc<Script>,
    script_key: u64,
    song: String,
    seed: u64,
    pulse: director::Pulse,
    last: Instant,
    /// Seconds since Cinema was opened, since there has been a picture and since this song
    /// came on.
    age: f32,
    lit: f32,
    song_age: f32,
    /// Where in the song it came on (mixes can skip an intro).
    song_from: f64,
    takes: Vec<Take>,
    /// The camera over the picture: where it is and where it's going.
    cam: [f32; 4],
    cam_to: [f32; 4],
    cam_speed: f32,
    shot: u64,
    shot_age: f32,
    lead: Option<usize>,
    /// The line before, and how long ago it was replaced.
    leaving: Option<(usize, f32)>,
    /// Flow's column on a stage and in a film.
    flows: [Flow; 2],
    blocks: Vec<((usize, Setting), Rc<Block>)>,
    /// Backing phrases by number and size.
    rows: Vec<((usize, u32), Rc<Row>)>,
    titles: Vec<((String, String), Setting, Rc<Title>)>,
    corner: Option<(String, Rc<Corner>)>,
    /// How free the corner is of a second voice.
    corner_free: f32,
    /// What the type was laid out for: the window's size and scale, and the bars.
    size: [f32; 4],
    /// 1 while the picture is on its own, 0 while words need the middle of it.
    focus: f32,
    letterbox: f32,
    /// Share of full resolution this computer keeps up with.
    speed: f32,
    frame: f32,
    settled: f32,
    /// Seconds until there is something new to see, when that isn't the next frame.
    nap: Option<Duration>,
}

/// The song's name, while it fills the frame.
struct Card {
    title: String,
    artist: String,
    /// Seconds it has been up, and its opacity.
    clock: f32,
    fade: f32,
}

/// This frame's time and place.
struct Tick {
    dt: f32,
    playing: bool,
    /// Where the lyrics are, and where the music is.
    pos: f64,
    heard: f64,
    len: f64,
    lead: Option<usize>,
    next: Option<(usize, f64)>,
    w: f32,
    h: f32,
    scale: f32,
    /// Height of a black bar now, and once it stopped moving, as shares of the window's.
    bars: f32,
    bar: f32,
    /// The controls' upper edge.
    floor: f32,
    /// How dark the picture is while it fades in.
    fade: f32,
    /// Reduced motion.
    calm: bool,
}

impl Tick {
    fn device(&self) -> [f32; 2] {
        [self.w * self.scale, self.h * self.scale]
    }

    fn progress(&self) -> f32 {
        if self.len > 0. { (self.heard / self.len).clamp(0., 1.) as f32 } else { 0. }
    }

    /// The room words have between the bars, wherever those are right now: nothing is laid out
    /// again while they move.
    fn room(&self, fixed: bool) -> Room {
        let bars = if fixed { 0. } else { 2. * self.bar * self.h };
        Room { w: self.w, h: self.h - bars, scale: (self.w / 1600.).min(self.h / 900.).clamp(0.5, 2.4) }
    }
}

impl Cine {
    pub fn new() -> Self {
        Self {
            arts: Default::default(),
            worn: None,
            plate: Default::default(),
            dock: Default::default(),
            films: Default::default(),
            clips: Default::default(),
            script: Default::default(),
            script_key: 0,
            song: String::new(),
            seed: 0,
            pulse: Default::default(),
            last: Instant::now(),
            age: 0.,
            lit: 0.,
            song_age: 0.,
            song_from: 0.,
            takes: Vec::new(),
            cam: [0.5, 0.5, 1.1, 0.],
            cam_to: [0.5, 0.5, 1.04, 0.],
            cam_speed: 1.,
            shot: 0,
            shot_age: 0.,
            lead: None,
            leaving: None,
            flows: Default::default(),
            blocks: Vec::new(),
            rows: Vec::new(),
            titles: Vec::new(),
            corner: None,
            corner_free: 1.,
            size: [0.; 4],
            focus: 1.,
            letterbox: 0.,
            speed: 1.,
            frame: 1. / 60.,
            settled: 0.,
            nap: None,
        }
    }

    /// Forgets what was on screen, so the next show starts fresh.
    fn wrap(&mut self, window: &mut Window) {
        self.films.close(window);
        self.clips.close(window);
        let arts = std::mem::take(&mut self.arts);
        let films = Projector::knowing(std::mem::take(&mut self.films.songs));
        let clips = std::mem::take(&mut self.clips);
        *self = Self { arts, films, clips, speed: self.speed, dock: std::mem::take(&mut self.dock).kept(), ..Self::new() };
    }

    /// Height of the controls on screen, from the bottom of the window.
    pub fn controls_h(&self) -> f32 {
        self.dock.shown * (dock::DOCK_H + self.dock.panel_h() * self.dock.panel)
    }

    /// Whether the Full Player's backdrop has anything to animate.
    pub fn plate_flows(&self) -> bool {
        self.plate.art.is_some() && self.plate.rate > 0.
    }

    /// Moves the camera to its next framing: a cut lands at once, otherwise it glides.
    fn next_shot(&mut self, cut: bool) {
        let points = self.takes.last().map(|t| t.art.points.clone()).unwrap_or_default();
        self.shot += 1;
        self.shot_age = 0.;
        self.cam_to = director::shot(&points, self.seed, self.shot);
        self.cam_speed = if cut { 5. } else { 1.1 };
        if cut {
            self.cam = self.cam_to;
            self.cam[2] *= 1.12;
        }
    }

    fn block(&mut self, window: &Window, i: usize, set: &Setting) -> Rc<Block> {
        let key = (i, *set);
        if let Some(at) = self.blocks.iter().position(|(k, _)| *k == key) {
            let hit = self.blocks.remove(at);
            let block = hit.1.clone();
            self.blocks.push(hit);
            return block;
        }
        let block = Rc::new(Block::new(window, &self.script.leads[i], set));
        self.blocks.push((key, block.clone()));
        if self.blocks.len() > BLOCKS {
            self.blocks.remove(0);
        }
        block
    }

    /// A laid out backing phrase; `make` lays it out the first time.
    fn row(&mut self, key: (usize, u32), make: impl FnOnce() -> Row) -> Rc<Row> {
        if let Some((_, row)) = self.rows.iter().find(|(k, _)| *k == key) {
            return row.clone();
        }
        let row = Rc::new(make());
        self.rows.push((key, row.clone()));
        if self.rows.len() > BLOCKS {
            self.rows.remove(0);
        }
        row
    }

    /// The words of this frame: for a film if there is a `lettering`, or for a stage.
    #[allow(clippy::too_many_arguments)]
    fn show(&mut self, window: &Window, tick: &Tick, pick: Option<Style>, letters: Letters, lettering: Option<&'static Lettering>, cold: bool, card: Option<&Card>, tint: gpui::Hsla) -> Show {
        let script = self.script.clone();
        let room = tick.room(lettering.is_some_and(|l| l.fixed));
        let seed = self.seed;
        let style_of = |i: usize| {
            let hook = script.leads[i].hook;
            match (pick, lettering) {
                (Some(style), Some(l)) => l.nearest(style),
                (Some(style), None) => style,
                (None, Some(l)) => l.style(hook, cold),
                (None, None) => director::auto_style(seed, hook),
            }
        };
        let set_of = |i: usize| {
            let (style, lead) = (style_of(i), &script.leads[i]);
            letters.set(lettering.map_or_else(|| Setting::of(style, lead, room), |l| l.setting(style, lead, cold, room)), room)
        };
        let m = &self.pulse.motion;
        let mut show = Show {
            script: script.clone(),
            beat: Beat {
                pos: tick.pos,
                time: m.time,
                beat: m.beat,
                bass: m.bass,
                white: gpui::rgb(lettering.map_or(0xffffff, |l| l.white)).into(),
                tint: lettering.and_then(|l| l.tint).map_or(tint, |c| gpui::rgb(c).into()),
                leaving: None,
                still: tick.calm,
                filmed: lettering.is_some(),
            },
            room,
            lettering,
            letters,
            cold,
            line: None,
            leaving: None,
            flow: Vec::new(),
            backing: Vec::new(),
            title: None,
            count: None,
            floor: tick.floor,
        };
        if let Some(i) = tick.lead.filter(|&i| style_of(i) != Style::Flow) {
            show.line = Some(Line { i, style: style_of(i), block: self.block(window, i, &set_of(i)), gone: 0. });
        }
        // In a film the old line is gone before the new one's first word lands.
        let leave = if lettering.is_some() && tick.lead.is_some() && !cold { kinetic::HURRY } else { kinetic::LEAVE };
        if let Some((i, age)) = self.leaving.filter(|l| style_of(l.0) != Style::Flow && l.1 < leave) {
            show.leaving = Some(Line { i, style: style_of(i), block: self.block(window, i, &set_of(i)), gone: age / leave });
        }

        let voices: Vec<_> = script.backing.iter().enumerate().filter(|(_, p)| !letters.solo && p.start <= tick.pos && tick.pos < p.finish).collect();

        // Flow keeps the lines around the current one on screen, and scrolls to the next line
        // as soon as this one is over.
        let mut flow = std::mem::take(&mut self.flows[lettering.is_some() as usize]);
        flow.age += tick.dt;
        toward(&mut flow.duck, !voices.is_empty() as u32 as f32, tick.dt, 5.);
        let anchor = tick.lead.or(tick.next.map(|n| n.0)).filter(|&i| style_of(i) == Style::Flow);
        let up = anchor.is_some() && (tick.lead.is_some() || tick.next.is_some_and(|(_, s)| s < 4.));
        toward(&mut flow.alpha, up as u32 as f32, tick.dt, if tick.calm { 14. } else { 7. });
        if let Some(i) = anchor.or((flow.at < script.leads.len()).then_some(flow.at)).filter(|_| flow.alpha > 0.) {
            let gap = 26. * room.scale;
            let below = ((tick.floor - (tick.h - room.h) / 2.) / room.h - 0.47).max(0.);
            let rows: Vec<_> = (i.saturating_sub(2)..(i + 5).min(script.leads.len()))
                .filter(|&j| style_of(j) == Style::Flow)
                .map(|j| (j, self.block(window, j, &set_of(j))))
                .collect();
            // Middles relative to the current line's.
            let mut middles: Vec<f32> = Vec::with_capacity(rows.len());
            for (k, (_, b)) in rows.iter().enumerate() {
                middles.push(if k == 0 { 0. } else { middles[k - 1] + (rows[k - 1].1.h + b.h) * 0.45 + gap });
            }
            let of = |line: usize| rows.iter().position(|(j, _)| *j == line).map(|k| middles[k]);
            let base = of(i).unwrap_or(0.);
            if flow.at != i {
                let left = flow.offset(0);
                flow.shift = if flow.alpha < 0.05 || tick.calm { 0. } else { of(flow.at).map_or(0., |old| base - old + left) };
                (flow.at, flow.age) = (i, 0.);
            }
            for (k, (j, block)) in rows.into_iter().enumerate() {
                let d = j as isize - i as isize;
                let y = middles[k] - base + flow.offset(d);
                let turn = smooth(flow.age / 0.3);
                let near = match d {
                    0 if tick.lead.is_some() => turn,
                    -1 => 1. - turn,
                    _ => 0.,
                };
                let melt = 0.16 - 0.06 * flow.duck;
                let reach = if y > 0. { (0.3 - 0.13 * flow.duck).min(below - melt).max(0.02) } else { 0.3 };
                let edge = 1. - smooth((y.abs() / room.h - reach) / melt);
                let fade = edge * flow.alpha * if d < 0 { (0.75 + 0.25 * near) * (1. - 0.4 * (d + 1).abs() as f32) } else { 1. };
                show.flow.push(Rolling { i: j, block, y, near, fade: fade.max(0.) });
            }
        }
        let rolling = flow.alpha > 0.5;
        self.flows[lettering.is_some() as usize] = flow;

        // Backing vocals sing in a band of their own under the lead.
        for (i, p) in voices {
            let size = show::voice_size(lettering, p.lanes, room) * letters.size().min(1.2);
            let row = self.row((i, size.to_bits()), || kinetic::row(window, &p.words, Face::Serif, size, room.w * 0.8, true));
            show.backing.push(Voice { row, lane: p.lane, lanes: p.lanes, fade: smooth(((p.finish - tick.pos) / 0.28) as f32) });
        }

        if let Some(card) = card {
            let set = lettering.map_or_else(|| Setting::of(Style::Float, &words::Lead::spoken(&card.title, 0., 0.), room), |l| Title::setting(l, room));
            let set = letters.set(set, room);
            show.title = Some((self.title(window, card, &set, 44. * room.scale), card.clock, card.fade));
        }

        // The next line after a long break is counted down to.
        let since = match tick.lead {
            Some(_) => 0.,
            None => tick.next.and_then(|(n, _)| n.checked_sub(1)).map_or(tick.pos, |p| tick.pos - script.leads[p].end),
        };
        let left = tick.next.map(|n| n.1).filter(|left| tick.lead.is_none() && *left < 3.6 && since + left > 5.);
        // The title card has the middle of the screen until it's gone.
        show.count = left.filter(|_| lettering.is_none() && !rolling && show.title.is_none()).map(|l| l as f32);
        show
    }

    /// Colours for a song without a cover, the same ones every time.
    fn plain(&mut self) -> Arc<Art> {
        let on = self.films.on.as_ref().and_then(|r| r.plain_art(&self.song));
        let staged = || self.takes.last().filter(|t| t.key == self.song && t.art.image.is_none()).map(|t| t.art.clone());
        on.or_else(staged).unwrap_or_else(|| Arc::new(Art::plain(self.seed as u32, "")))
    }

    /// Lowers the resolution when frames come late, and tries a higher one again much later.
    fn keep_up(&mut self, dt: f32, busy: bool) {
        self.settled += dt;
        if !busy {
            self.frame = 1. / 60.;
            return;
        }
        self.frame += (dt - self.frame) * 0.06;
        let late = 1.45 / gpui::anim::fps_cap().clamp(20, 60) as f32;
        if self.frame > late && self.settled > 1.5 && self.speed > 0.45 {
            self.speed = (self.speed * 0.85).max(0.45);
            (self.settled, self.frame) = (0., 1. / 60.);
        } else if self.settled > 45. && self.speed < 1. {
            self.speed = (self.speed * 1.12).min(1.);
            self.settled = 0.;
        }
    }
}

fn toward(from: &mut f32, to: f32, dt: f32, rate: f32) {
    *from += (to - *from) * (1. - (-dt * rate).exp());
    if (*from - to).abs() < 0.002 {
        *from = to;
    }
}

impl Player {
    /// Entering or leaving Cinema. Entering makes the window fullscreen unless it already is;
    /// leaving only undoes a fullscreen that Cinema made.
    pub(super) fn cine_switch(&mut self, cinema: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.was_cinema = cinema;
        if cinema {
            kinetic::load_faces(cx);
        }
        self.cine.wrap(window);
        if cinema {
            if !window.is_fullscreen() {
                window.toggle_fullscreen();
                self.cine_fullscreen = true;
            }
        } else if std::mem::take(&mut self.cine_fullscreen) && window.is_fullscreen() {
            window.toggle_fullscreen();
        }
    }

    /// Back to where Cinema was opened from.
    pub(super) fn leave_cinema(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.eng.view, View::Cinema) {
            return;
        }
        let home = super::browse::NavState { page: super::browse::Page::Engine, view: View::AllTracks };
        let back = self.back.pop().filter(|s| s.view != View::Cinema).unwrap_or(home);
        self.restore_nav(back, cx);
    }

    /// Frees Cinema's pictures once neither it nor the Full Player shows them.
    pub(super) fn cine_rest(&mut self, window: &mut Window) {
        if !self.cine.arts.is_empty() {
            self.cine.takes.clear();
            self.cine.plate = Plate::default();
            self.cine.arts.clear();
            self.cine.arts.sweep(window);
        }
    }

    /// The Full Player's moving backdrop, and whether it hides everything under it yet. None
    /// until the song's art is ready, or where shader scenes can't be drawn.
    pub(super) fn liquid_backdrop(&mut self, file: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<(AnyElement, bool)> {
        if !gpui::stage::supported() {
            return None;
        }
        self.load_cine_art(file, "", cx);
        self.cine.arts.sweep(window);
        let key = art::art_key(&self.eng, file, "");
        let fresh = if self.cine.plate.key == key { None } else { self.cine.arts.get(&key) };
        let (playing, bass) = (self.is_playing(), self.eng.viz.bass);
        let plate = &mut self.cine.plate;
        let now = gpui::anim::time();
        let dt = (now - plate.at).clamp(0., 5.);
        plate.at = now;
        plate.age += dt;
        plate.travel += dt * plate.rate;
        plate.rate = if playing { 1.4 } else { 0. };
        toward(&mut plate.bass, if playing { bass.clamp(0., 1.) } else { 0. }, dt, 2.5);
        if let Some(art) = fresh {
            plate.old = plate.art.replace(art);
            (plate.key, plate.age) = (key, 0.);
        }
        let art = plate.art.clone()?;
        let mix = smooth(plate.age / DISSOLVE);
        if mix >= 1. {
            plate.old = None;
        }
        let motion = StageMotion {
            time: plate.travel,
            travel: plate.travel,
            rate: plate.rate,
            bass: plate.bass,
            mid: 0.35,
            high: 0.25,
            energy: 0.55,
            focus: 0.35,
            ..Default::default()
        };
        let layer = |art: &Art, alpha: f32| StageLayer {
            scene: gpui::stage::StageScene::Liquid,
            alpha,
            motion,
            palette: art.palette,
            image: None,
            soft: art.soft.clone(),
        };
        let solid = mix >= 1. || plate.old.is_some();
        let stage = match &plate.old {
            Some(old) => Stage { layers: vec![layer(old, 1.), layer(&art, mix)], quality: 0.35, dim: 0., opacity: 1. },
            None => Stage { layers: vec![layer(&art, 1.)], quality: 0.35, dim: 0., opacity: mix },
        };
        if mix < 1. {
            self.elapsed();
        }
        let paint = canvas(|_, _, _| {}, move |b, _, window, _| window.paint_stage(b, Default::default(), &stage));
        Some((paint.absolute().top_0().left_0().size_full().into_any_element(), solid))
    }

    /// The song after this one.
    fn cine_next(&self) -> Option<String> {
        self.eng.queue.front().or_else(|| self.eng.upcoming.front()).cloned()
    }

    pub(super) fn render_cinema(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let dt = now.duration_since(self.cine.last).as_secs_f32().min(0.1);
        self.cine.last = now;
        let calm = reduced_motion();
        let playing = self.is_playing();
        let vp = window.viewport_size();
        let (vw, vh) = (f32::from(vp.width).max(1.), f32::from(vp.height).max(1.));
        let ui = &self.eng.lib.ui;
        let tune = self.cine.dock.tune(&ui.cine);
        let asked = Asked {
            scene: director::fixed_scene(&ui.cine_scene),
            style: director::fixed_style(&ui.cine_style),
            look: ui.cine_look.clone(),
            letters: Letters::of(&tune),
            dials: Dials::of(&tune),
            tune,
        };
        let wordless = director::is_wordless(&ui.cine_style);
        let wide = ui.cine_wide;

        // --- the song --- //
        let file = self.eng.player.current_file.clone().unwrap_or_default();
        let dur = self.eng.pb.dur;
        let (heard, pos) = (self.eng.smooth_pos, self.eng.lyric_position());
        if self.cine.song != file {
            self.cine.song = file.clone();
            self.cine.seed = words::hash(&file);
            self.cine.song_age = 0.;
            self.cine.films.new_song();
        }
        // Lyrics of the last song can linger for a moment.
        let lyrics_known = self.eng.lrc_file.as_deref() == Some(file.as_str());
        let current = lyrics_known || self.eng.lrc_file.is_none();
        let lines: &[_] = if current && !file.is_empty() && !wordless { &self.eng.lrc_lines } else { &[] };
        let key = words::fingerprint(Some(&file), lines, dur);
        if key != self.cine.script_key {
            self.cine.script_key = key;
            self.cine.script = Rc::new(Script::new(lines, dur));
            self.cine.blocks.clear();
            self.cine.rows.clear();
            (self.cine.lead, self.cine.leaving) = (None, None);
        }
        let dye = tune::dye(&asked.tune);
        let art_key = art::art_key(&self.eng, &file, dye);
        self.load_cine_art(&file, dye, cx);
        self.load_cine_dna(&file, cx);
        if let Some(next) = self.cine_next() {
            if self.cine.arts.has(&art_key) {
                self.load_cine_art(&next, dye, cx);
            }
            self.load_cine_dna(&next, cx);
        }
        // Skipping through songs doesn't download a video for each.
        if self.cine.song_age > 2. && self.cine.wants_clip(&asked) {
            self.load_cine_clip(cx);
        }

        let (bass, levels) = (self.eng.viz.bass, self.eng.viz.levels);
        let (title, artist) = self.eng.current_track_entry().map(|e| (e.title.clone(), e.artist.clone())).unwrap_or_default();
        let cine = &mut self.cine;
        let script = cine.script.clone();
        cine.pulse.step(dt, playing, bass, &levels, calm);
        cine.age += dt;
        cine.song_age += dt * cine.pulse.flow;
        cine.shot_age += dt * cine.pulse.flow;
        cine.takes.iter_mut().for_each(|t| t.age += dt);
        if !cine.takes.is_empty() || cine.films.on.is_some() {
            cine.lit += dt;
        }
        if cine.song_age < 0.15 {
            cine.song_from = pos;
        }

        // --- the frame --- //
        let bar = ((vh - vw / 2.39) / 2. / vh).max(0.);
        toward(&mut cine.letterbox, wide as u32 as f32, dt, if calm { 30. } else { 6. });
        let size = [vw, vh, window.scale_factor(), wide as u32 as f32];
        if size != cine.size {
            cine.size = size;
            cine.blocks.clear();
            cine.rows.clear();
            cine.titles.clear();
            cine.corner = None;
        }
        let tick = Tick {
            dt,
            playing,
            pos,
            heard,
            len: dur,
            lead: script.lead_at(pos),
            next: script.next_after(pos),
            w: vw,
            h: vh,
            scale: size[2],
            bars: bar * cine.letterbox,
            bar: if wide { bar } else { 0. },
            floor: vh - cine.controls_h() - 14.,
            fade: 1. - smooth(cine.lit / 0.7),
            calm,
        };

        // --- the picture --- //
        let art = cine.arts.get(&art_key);
        let ready = art.is_some() || file.is_empty() || cine.song_age.max(cine.age.min(cine.song_age + 0.8)) > 0.8;
        // The cover in other colours takes a moment: until it's there it stays as it was.
        let same = cine.worn.as_ref().filter(|(f, _)| *f == file).map(|w| w.1.clone());
        let art = art.or(same).or_else(|| ready.then(|| cine.plain()));
        cine.worn = art.clone().filter(|a| a.image.is_some()).map(|a| (file.clone(), a));
        let wanted = cine.wanted(&tick, &asked, lyrics_known);
        let song = (title.as_str(), artist.as_str());
        let next = cine.change_film(wanted, art.as_ref(), &tick, song, window);
        let section = script.section_at(pos);
        if let (Some(Picture::Stage(scene)), Some(art)) = (wanted, art) {
            let top = cine.takes.last();
            let fresh = top.is_none_or(|t| t.scene != scene || t.key != art_key || !Arc::ptr_eq(&t.art, &art));
            // The scene changes at most once a dissolve, so skipping around doesn't stack them up.
            if fresh && top.is_none_or(|t| t.age > DISSOLVE * 0.6) {
                let first = cine.takes.is_empty();
                cine.takes.push(Take { scene, key: art_key.clone(), art, age: if first { DISSOLVE } else { 0. } });
                cine.next_shot(first);
                if !first {
                    cine.pulse.cut(section.is_some_and(|(_, s)| s.part == words::Part::Hook), 1.);
                }
            }
        }
        if let Some(done) = cine.takes.iter().rposition(|t| t.age >= DISSOLVE) {
            cine.takes.drain(..done);
        }
        if cine.films.is_full() {
            cine.takes.clear();
        }
        let staged = !cine.takes.is_empty();

        // --- the lines --- //
        let hook = tick.lead.is_some_and(|i| script.leads[i].hook);
        if tick.lead != cine.lead {
            cine.leaving = cine.lead.filter(|i| *i < script.leads.len()).map(|i| (i, 0.));
            cine.lead = tick.lead;
            if let Some(i) = tick.lead.filter(|_| staged) {
                if hook || i % 2 == 0 {
                    cine.next_shot(hook || i % 4 == 0);
                }
                cine.pulse.cut(hook && cine.pulse.motion.energy > 0.55, 1.);
            }
        } else if staged && tick.lead.is_none() && cine.shot_age > 6.5 && (cine.pulse.motion.beat > 0.9 || cine.shot_age > 10.) {
            cine.next_shot(false);
        }
        if let Some(l) = &mut cine.leaving {
            l.1 += dt;
        }
        cine.leaving = cine.leaving.filter(|l| l.1 < kinetic::LEAVE);

        // --- the title --- //
        let first = script.leads.first().map(|l| l.start);
        let until = first.map_or(f64::MAX, |f| f - pos - 0.7);
        let opening = heard < 20. && first.is_none_or(|f| f - cine.song_from > 2.6);
        let named = !asked.tune.untitled && !title.is_empty() && !file.is_empty() && cine.song_age < TITLE + 1.;
        let card = Some(cine.song_age.min(cine.age)).filter(|c| named && opening && *c > 0. && tick.lead.is_none()).map(|clock| {
            let fade = smooth(until as f32 / 0.5).min(smooth((TITLE - clock) / 0.7));
            Card { title: title.clone(), artist: artist.clone(), clock, fade }
        });
        let card = card.filter(|c| c.fade > 0.);
        // The dock names the song too, so the corner title is only there without it. Paper has
        // its own way to say who's playing.
        let paper = cine.films.on.as_ref().is_some_and(|r| r.reel.is_paper());
        let clock = cine.song_age.min(cine.age - 3.2);
        // A second voice may sing down there: the corner is its, for as long as it is up.
        let sung = script.backing.iter().any(|p| p.start - 0.35 < pos && pos < p.finish + 0.1);
        toward(&mut cine.corner_free, if sung { 0. } else { 1. }, dt, 8.);
        let out = smooth((5.5 - clock) / 0.6) * (1. - cine.dock.shown) * cine.corner_free;
        let corner = (named && !opening && !paper && clock > 0. && out > 0.).then(|| {
            let made = cine.corner.take().filter(|c| c.0 == file).map_or_else(|| Rc::new(Corner::new(window, &title, &artist, tick.room(false))), |c| c.1);
            cine.corner = Some((file.clone(), made.clone()));
            (made, clock, out)
        });

        // --- the film --- //
        let film = cine.film(&tick, &asked, card.as_ref(), next, song, window);

        // --- the stage --- //
        let asleep = 1. - cine.pulse.flow;
        let show = (staged || !gpui::stage::supported()).then(|| {
            let tint = cine.takes.last().map_or(hsla(0., 0., 1., 1.), |t| t.art.tint());
            cine.show(window, &tick, asked.style, asked.letters, None, false, card.as_ref(), tint)
        });
        let words_up = show.as_ref().is_some_and(|s| s.is_up());
        toward(&mut cine.focus, if words_up { 0. } else { 1. }, dt, 2.2);
        let glide = 1. - (-dt * cine.cam_speed).exp();
        for i in 0..4 {
            cine.cam[i] += (cine.cam_to[i] - cine.cam[i]) * glide;
        }
        let mut shot = if calm { [0.5, 0.5, 1.02, 0.] } else { cine.cam };
        if !calm {
            shot[2] *= 1. + 0.012 * cine.shot_age.min(14.);
        }
        let mut lens = director::lens(&asked.look, &cine.pulse, hook, calm);
        asked.dials.stage(&mut lens);
        lens.saturation *= 1. - 0.45 * asleep;
        lens.vignette = (lens.vignette + 0.2 * asleep).min(1.);
        lens.letterbox = tick.bars;
        lens.fade = tick.fade;
        let motion = StageMotion { seed: (cine.seed % 1000) as f32 / 10., progress: tick.progress(), focus: cine.focus, shot, ..cine.pulse.motion };
        let sharpness = cine.takes.iter().map(|t| director::quality(t.scene)).fold(0.3, f32::max);
        let device = vw * vh * tick.scale.powi(2);
        let stage = Stage {
            layers: cine
                .takes
                .iter()
                .enumerate()
                .map(|(i, t)| StageLayer {
                    scene: t.scene,
                    alpha: if i == 0 { 1. } else { smooth(t.age / DISSOLVE) },
                    motion: StageMotion { age: t.age, ..motion },
                    palette: t.art.palette,
                    image: t.art.image.clone(),
                    soft: t.art.soft.clone(),
                })
                .collect(),
            quality: sharpness * (PIXELS / device).sqrt().min(1.) * cine.speed,
            dim: (0.22 * asleep).max(asked.dials.dim()),
            opacity: 1.,
        };

        // --- frames --- //
        let settling = cine.pulse.flow != playing as u32 as f32
            || cine.lit < 1.
            || cine.takes.last().is_some_and(|t| t.age < DISSOLVE)
            || cine.leaving.is_some()
            || cine.letterbox != wide as u32 as f32
            || (staged && cine.focus != if words_up { 0. } else { 1. })
            // The corner title's clock stops with the music, unless Cinema was only just opened.
            || (corner.is_some() && (cine.pulse.flow > 0. || cine.age - 3.2 < cine.song_age))
            || !ready
            || cine.film_is_restless();
        let napped = cine.nap.take().is_some();
        cine.keep_up(dt, playing && cine.age > 2. && !napped);
        cine.arts.sweep(window);
        cine.clips.sweep(dt, window);
        let dock = self.render_dock(dt, window, cx);
        if !window.is_occluded() {
            let pose = self.cine.next_pose(pos).filter(|_| playing && self.cine.films.is_full());
            match pose {
                // Stop motion: there is nothing new to see before the next pose.
                Some(left) if !settling && !dock.moving => self.cine.nap = Some(Duration::from_secs_f64(left.clamp(0.002, 0.05))),
                _ if playing || settling || dock.moving => {
                    self.elapsed();
                }
                _ => {}
            }
        }

        let mut layers: Vec<AnyElement> = Vec::new();
        if !gpui::stage::supported() {
            layers.push(self.cine_plate(&file, vw, vh, lens.zoom).into_any_element());
        } else if staged {
            layers.push(canvas(|_, _, _| {}, move |b, _, window, _| window.paint_stage(b, Default::default(), &stage)).absolute().size_full().into_any_element());
        }
        if let Some(show) = show {
            // Its words are gone before those of a film come up, and the other way round.
            let left = film.as_ref().map_or(1., |(f, _)| smooth(1. - 3. * f.opacity));
            let words = canvas(|_, _, _| {}, move |b, _, window, cx| show.paint(b, window, cx)).absolute().size_full();
            layers.push(div().absolute().size_full().opacity(left).child(words).into_any_element());
            layers.push(canvas(|_, _, _| {}, move |_, _, window, _| window.paint_lens(lens)).absolute().size_full().into_any_element());
        }
        if let Some((film, words)) = film {
            let paint = move |b, _, window: &mut Window, cx: &mut gpui::App| window.paint_film(film, |window| words.paint(b, window, cx));
            layers.push(canvas(|_, _, _| {}, paint).absolute().size_full().into_any_element());
        }
        if let Some((corner, clock, fade)) = corner {
            let tint = self.cine.arts.get(&art_key).map_or(hsla(0., 0., 1., 1.), |a| a.tint());
            let beat = Beat { pos, time: 0., beat: 0., bass: 0., white: gpui::white(), tint, leaving: None, still: calm, filmed: false };
            let room = tick.room(false);
            layers.push(canvas(|_, _, _| {}, move |b, _, window, cx| corner.paint(b, room, clock, fade, beat, window, cx)).absolute().size_full().into_any_element());
        }
        div()
            .id("cinema")
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .bg(gpui::rgb(0x000000))
            .when(dock.hidden, |d| d.cursor(gpui::CursorStyle::None))
            .on_mouse_move(cx.listener(Self::on_cine_move))
            .on_scroll_wheel(cx.listener(Self::on_cine_wheel))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_cine_click))
            .children(layers)
            .children(dock.elements)
    }

    /// The cover as the picture, for systems without shader scenes.
    fn cine_plate(&mut self, file: &str, w: f32, h: f32, zoom: f32) -> gpui::Div {
        let layer = |src: std::path::PathBuf, zoom: f32, fit: gpui::ObjectFit, opacity: f32| {
            let (gx, gy) = (w * (zoom - 1.) / 2., h * (zoom - 1.) / 2.);
            div().absolute().left(px(-gx)).right(px(-gx)).top(px(-gy)).bottom(px(-gy)).child(gpui::img(src).size_full().object_fit(fit).opacity(opacity))
        };
        let shadow = |angle: f32, a: f32| {
            div().absolute().size_full().bg(gpui::linear_gradient(
                angle,
                gpui::linear_color_stop(hsla(0., 0., 0., a), 0.),
                gpui::linear_color_stop(hsla(0., 0., 0., 0.), 0.3),
            ))
        };
        let soft = self.thumbs.backdrop(&self.eng, file);
        let cover = self.thumbs.cinema(&self.eng, file);
        div()
            .absolute()
            .size_full()
            .overflow_hidden()
            .bg(gpui::rgb(0x050506))
            .children(soft.map(|s| layer(s, zoom + 0.1, gpui::ObjectFit::Cover, 1.)))
            .children(cover.map(|c| layer(c, zoom, gpui::ObjectFit::Contain, 0.8)))
            .child(div().absolute().size_full().bg(hsla(0., 0., 0., 0.4)))
            .children([(0., 0.55), (180., 0.55), (90., 0.42), (270., 0.42)].map(|(angle, a)| shadow(angle, a)))
    }
}
