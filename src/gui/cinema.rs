//! Cinema: the song as a music video. A shader scene lit by the cover and moved by the music
//! (`director`), the lyrics as moving type on top (`kinetic`, timed by `words`), a camera over
//! both, and controls that get out of the way (`dock`).

use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::stage::{Stage, StageLayer, StageMotion, StageScene};
use gpui::{canvas, div, hsla, point, prelude::*, px, AnyElement, App, Bounds, Context, MouseButton, Pixels, Window};

use super::{style::*, Player};
use crate::View;

pub(super) mod art;
mod director;
mod dock;
mod kinetic;
mod words;

use art::Art;
use director::Style;
use kinetic::{Beat, Block, Room, Row};
use words::{Lead, Script};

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
    plate: Plate,
    dock: dock::Dock,
    script: Rc<Script>,
    script_key: u64,
    song: String,
    seed: u64,
    pulse: director::Pulse,
    last: Instant,
    /// Seconds since Cinema was opened, and since this song came on.
    age: f32,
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
    leaving: Option<(usize, Style, f32)>,
    flow: Flow,
    blocks: Vec<((usize, Style), Rc<Block>)>,
    rows: Vec<(usize, Rc<Row>)>,
    title: Option<(String, Rc<Title>)>,
    room: Room,
    /// 1 while the picture is on its own, 0 while words need the middle of it.
    focus: f32,
    letterbox: f32,
    /// Share of full resolution this computer keeps up with.
    speed: f32,
    frame: f32,
    settled: f32,
}

struct Title {
    lead: Lead,
    block: Block,
    artist: Row,
    small: Row,
    small_artist: Row,
}

impl Cine {
    pub fn new() -> Self {
        Self {
            arts: Default::default(),
            plate: Default::default(),
            dock: Default::default(),
            script: Default::default(),
            script_key: 0,
            song: String::new(),
            seed: 0,
            pulse: Default::default(),
            last: Instant::now(),
            age: 0.,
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
            flow: Default::default(),
            blocks: Vec::new(),
            rows: Vec::new(),
            title: None,
            room: Room { w: 0., h: 0., scale: 1. },
            focus: 1.,
            letterbox: 0.,
            speed: 1.,
            frame: 1. / 60.,
            settled: 0.,
        }
    }

    /// Forgets what was on screen, so the next show starts fresh.
    fn wrap(&mut self) {
        let arts = std::mem::take(&mut self.arts);
        let speed = self.speed;
        *self = Self { arts, speed, ..Self::new() };
    }

    /// Height of the controls on screen, from the bottom of the window.
    pub fn controls_h(&self) -> f32 {
        self.dock.shown * (dock::DOCK_H + dock::PANEL_H * self.dock.panel)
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

    fn block(&mut self, window: &Window, i: usize, style: Style) -> Rc<Block> {
        let key = (i, style);
        if let Some(at) = self.blocks.iter().position(|(k, _)| *k == key) {
            let hit = self.blocks.remove(at);
            let block = hit.1.clone();
            self.blocks.push(hit);
            return block;
        }
        let block = Rc::new(Block::new(window, &self.script.leads[i], style, self.room));
        self.blocks.push((key, block.clone()));
        if self.blocks.len() > BLOCKS {
            self.blocks.remove(0);
        }
        block
    }

    fn backing_row(&mut self, window: &Window, i: usize, size: f32, room: f32) -> Rc<Row> {
        if let Some((_, row)) = self.rows.iter().find(|(k, _)| *k == i) {
            return row.clone();
        }
        let row = Rc::new(kinetic::row(window, &self.script.backing[i].words, kinetic::Face::Serif, size, room, true));
        self.rows.push((i, row.clone()));
        if self.rows.len() > BLOCKS {
            self.rows.remove(0);
        }
        row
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

/// Everything the words need for one frame.
struct Show {
    script: Rc<Script>,
    beat: Beat,
    room: Room,
    line: Option<(usize, Style, Rc<Block>)>,
    leaving: Option<(usize, Style, Rc<Block>, f32)>,
    /// Flow's rows: line, middle, nearness and opacity.
    flow: Vec<(usize, Rc<Block>, f32, f32, f32)>,
    /// Backing vocals: baseline and opacity.
    backing: Vec<(Rc<Row>, f32, f32)>,
    /// The song's name over the frame or in its corner, its clock and opacity.
    title: Option<(Rc<Title>, bool, f32, f32)>,
    /// Seconds until the next line after a long break, and where to count down.
    count: Option<(f32, f32)>,
    /// Darkness behind the words.
    shade: f32,
    /// How far down words may go before they'd be behind the controls, in pixels.
    floor: f32,
}

/// Where the backing vocals' band starts, as a share of the picture's height.
const BACKING_TOP: f32 = 0.76;

fn middle(style: Style) -> f32 {
    match style {
        Style::Type => 0.7,
        Style::Slam => 0.48,
        _ => 0.46,
    }
}

impl Show {
    fn paint(self, area: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let (x0, y0) = (f32::from(area.origin.x), f32::from(area.origin.y));
        let (w, h) = (f32::from(area.size.width), f32::from(area.size.height));
        let top = y0 + (h - self.room.h) / 2.;
        let cx0 = x0 + w / 2.;
        let y_of = |share: f32| top + self.room.h * share;
        let leads = &self.script.leads;
        let floor = y0 + self.floor;
        // Words make way for the controls, and for backing vocals sung while they're up.
        let mid = |i: usize, style: Style, block: &Block| {
            let ends = if self.script.has_company(i) { floor.min(y_of(BACKING_TOP)) } else { floor };
            y_of(middle(style)).min(ends - block.h / 2.)
        };
        for (i, style, block, fade) in self
            .leaving
            .iter()
            .map(|(i, s, b, age)| (*i, *s, b, 1. - (age / kinetic::LEAVE).min(1.)))
            .chain(self.line.iter().map(|(i, s, b)| (*i, *s, b, 1.)))
        {
            if style != Style::Flow {
                kinetic::shade((cx0, mid(i, style, block)), block.w * 1.15 + 80., block.h * 1.3 + 60., self.shade * fade, window);
            }
        }
        if let Some((i, style, block, age)) = &self.leaving {
            let beat = Beat { leaving: Some(*age), ..self.beat };
            kinetic::paint_line(block, &leads[*i].words, *i, *style, (cx0, mid(*i, *style, block)), beat, window, cx);
        }
        let left = x0 + (w - (w * 0.8).min(1500. * self.room.scale)) / 2.;
        let column = self.flow.iter().map(|f| f.4).fold(0., f32::max);
        let wide = self.flow.iter().map(|f| f.1.w).fold(0., f32::max);
        kinetic::shade((left + wide * 0.45, y_of(0.47)), wide * 1.3 + 200., self.room.h * 0.8, 0.3 * column, window);
        for (i, block, dy, near, fade) in &self.flow {
            kinetic::flow_line(block, &leads[*i].words, left, y_of(0.47) + dy, *near, *fade, self.beat, window, cx);
        }
        if let Some((i, style, block)) = &self.line {
            kinetic::paint_line(block, &leads[*i].words, *i, *style, (cx0, mid(*i, *style, block)), self.beat, window, cx);
        }
        // Backing vocals move up together, and fade where that would put them in the lead's way.
        let lead_ends = self.line.iter().map(|(i, s, b)| mid(*i, *s, b) + b.h / 2.).fold(if self.flow.is_empty() { y0 } else { y_of(0.71) }, f32::max);
        let size = self.backing.iter().map(|b| b.0.size).fold(1., f32::max);
        let lowest = self.backing.iter().map(|b| y_of(b.1)).fold(f32::MIN, f32::max) + size * 0.35;
        let highest = self.backing.iter().map(|b| y_of(b.1)).fold(f32::MAX, f32::min) - size * 0.8;
        let lift = (lowest - floor).max(0.);
        let clear = smooth((highest - lift - lead_ends) / (size * 0.5) + 0.5);
        let show = 1. - smooth(lift / size) * (1. - clear);
        for (row, y, fade) in &self.backing {
            kinetic::rise(row, cx0 - row.w / 2., y_of(*y) - lift, self.beat.tint, *fade * show, self.beat, window, cx);
        }
        if let Some((title, large, clock, fade)) = &self.title {
            let beat = Beat { pos: *clock as f64, ..self.beat };
            if *large {
                let y = y_of(0.5).min(floor - title.block.h / 2.);
                kinetic::shade((cx0, y), title.block.w * 1.1 + 80., title.block.h * 1.3 + 100., 0.3 * fade, window);
                let beat = Beat { white: beat.white.opacity(*fade), ..beat };
                kinetic::paint_line(&title.block, &title.lead.words, 7, Style::Float, (cx0, y), beat, window, cx);
                let above = y - title.block.h / 2. - title.artist.size * 0.45;
                kinetic::rise(&title.artist, cx0 - title.artist.w / 2., above, beat.tint, *fade, beat, window, cx);
            } else {
                let (x, y) = (x0 + w * 0.05, y_of(0.93));
                let size = title.small.size;
                let bar = Bounds { origin: point(px(x - size * 0.42), px(y - size * 1.9)), size: gpui::size(px(3. * self.room.scale), px(size * 2.1 * smooth(clock / 0.5))) };
                window.paint_quad(gpui::fill(bar, beat.tint.opacity(*fade)));
                kinetic::rise(&title.small, x, y - size * 0.95, beat.white, *fade, beat, window, cx);
                kinetic::rise(&title.small_artist, x, y + size * 0.1, beat.tint, *fade, beat, window, cx);
            }
        }
        if let Some((left_s, x_share)) = self.count {
            let r = 7. * self.room.scale;
            for k in 0..3 {
                let due = left_s - (2 - k) as f32;
                let lit = smooth(1. - due);
                let own = smooth((3.6 - left_s) / 0.4) * smooth(left_s / 0.18);
                let grow = r * (0.8 + 0.35 * lit * (1. - (due.fract().abs()) * 0.3) + 0.1 * self.beat.beat);
                let at = (x0 + w * x_share + (k as f32 - 1.) * r * 4.2, y_of(0.47));
                let dot = Bounds { origin: point(px(at.0 - grow), px(at.1 - grow)), size: gpui::size(px(grow * 2.), px(grow * 2.)) };
                let color = if lit > 0.5 { self.beat.tint } else { self.beat.white };
                window.paint_quad(gpui::fill(dot, color.opacity(own * (0.28 + 0.72 * lit))).corner_radii(px(grow)));
            }
        }
    }
}

fn smooth(t: f32) -> f32 {
    kinetic::smooth(t as f64)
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
    pub(super) fn cine_switch(&mut self, cinema: bool, window: &mut Window) {
        self.was_cinema = cinema;
        self.cine.wrap();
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
        if !gpui::stage::SUPPORTED {
            return None;
        }
        self.load_cine_art(file, cx);
        self.cine.arts.sweep(window);
        let key = art::art_key(&self.eng, file);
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
        let (scene_pick, style_pick) = (director::fixed_scene(&ui.cine_scene), director::fixed_style(&ui.cine_style));
        let (look, wide) = (ui.cine_look.clone(), ui.cine_wide);

        // --- the song --- //
        let file = self.eng.player.current_file.clone().unwrap_or_default();
        let dur = self.eng.pb.dur;
        let pos = self.eng.lyric_position();
        if self.cine.song != file {
            self.cine.song = file.clone();
            self.cine.seed = words::hash(&file);
            self.cine.song_age = 0.;
        }
        // Lyrics of the last song can linger for a moment.
        let current = self.eng.lrc_file.as_deref() == Some(file.as_str()) || self.eng.lrc_file.is_none();
        let lines: &[_] = if current && !file.is_empty() { &self.eng.lrc_lines } else { &[] };
        let key = words::fingerprint(Some(&file), lines, dur);
        if key != self.cine.script_key {
            self.cine.script_key = key;
            self.cine.script = Rc::new(Script::new(lines, dur));
            self.cine.blocks.clear();
            self.cine.rows.clear();
            (self.cine.lead, self.cine.leaving) = (None, None);
        }
        let art_key = art::art_key(&self.eng, &file);
        self.load_cine_art(&file, cx);
        if let Some(next) = self.cine_next().filter(|_| self.cine.arts.has(&art_key)) {
            self.load_cine_art(&next, cx);
        }

        let (bass, levels) = (self.eng.viz.bass, self.eng.viz.levels);
        let entry = self.eng.current_track_entry().map(|e| (e.title.clone(), e.artist.clone()));
        let cine = &mut self.cine;
        let script = cine.script.clone();
        cine.pulse.step(dt, playing, bass, &levels, calm);
        cine.age += dt;
        cine.song_age += dt * cine.pulse.flow;
        cine.shot_age += dt * cine.pulse.flow;
        cine.flow.age += dt;
        cine.takes.iter_mut().for_each(|t| t.age += dt);

        // --- the picture --- //
        let section = script.section_at(pos);
        let wanted = match scene_pick {
            Some(s) => s,
            None if file.is_empty() => StageScene::Aurora,
            None => director::auto_scene(cine.seed, section, self.eng.smooth_pos),
        };
        let art = cine.arts.get(&art_key);
        let ready = art.is_some() || file.is_empty() || cine.song_age.max(cine.age.min(cine.song_age + 0.8)) > 0.8;
        let top = cine.takes.last();
        let fresh = top.is_none_or(|t| t.scene != wanted || t.key != art_key || (art.is_some() && !Arc::ptr_eq(&t.art, art.as_ref().unwrap())));
        // The scene changes at most once a dissolve, so skipping around doesn't stack them up.
        if fresh && ready && top.is_none_or(|t| t.age > DISSOLVE * 0.6) {
            let first = cine.takes.is_empty();
            let art = art.unwrap_or_else(|| Arc::new(Art::plain(cine.seed as u32)));
            cine.takes.push(Take { scene: wanted, key: art_key, art, age: if first { DISSOLVE } else { 0. } });
            cine.next_shot(first);
            if !first {
                cine.pulse.cut(section.is_some_and(|(_, s)| s.part == words::Part::Hook));
            }
        }
        if let Some(done) = cine.takes.iter().rposition(|t| t.age >= DISSOLVE) {
            cine.takes.drain(..done);
        }

        // --- the words --- //
        let seed = cine.seed;
        let style_of = |i: usize| style_pick.unwrap_or_else(|| director::auto_style(seed, script.leads[i].hook));
        let lead = script.lead_at(pos);
        let hook = lead.is_some_and(|i| script.leads[i].hook);
        if lead != cine.lead {
            cine.leaving = cine.lead.filter(|i| *i < script.leads.len()).map(|i| (i, style_of(i), 0.));
            cine.lead = lead;
            if let Some(i) = lead {
                if hook || i % 2 == 0 {
                    cine.next_shot(hook || i % 4 == 0);
                }
                cine.pulse.cut(hook && cine.pulse.motion.energy > 0.55);
            }
        } else if lead.is_none() && cine.shot_age > 6.5 && (cine.pulse.motion.beat > 0.9 || cine.shot_age > 10.) {
            cine.next_shot(false);
        }
        if let Some(l) = &mut cine.leaving {
            l.2 += dt;
        }
        cine.leaving = cine.leaving.filter(|l| l.2 < kinetic::LEAVE);

        toward(&mut cine.letterbox, wide as u32 as f32, dt, if calm { 30. } else { 6. });
        let bars = ((vh - vw / 2.39) / 2. / vh).max(0.) * cine.letterbox;
        // Laid out for where the bars end up, so nothing is measured again while they move.
        let still_bars = if wide { ((vh - vw / 2.39) / 2.).max(0.) } else { 0. };
        let room = Room { w: vw, h: vh - 2. * still_bars, scale: (vw / 1600.).min(vh / 900.).clamp(0.5, 2.4) };
        if room != cine.room {
            cine.room = room;
            cine.blocks.clear();
            cine.rows.clear();
            cine.title = None;
        }

        let next = script.next_after(pos);
        let controls = cine.controls_h();
        let below = ((vh - controls - 14. - (vh - room.h) / 2.) / room.h - 0.47).max(0.);
        let mut show = Show {
            script: script.clone(),
            beat: Beat {
                pos,
                time: cine.pulse.motion.time,
                beat: cine.pulse.motion.beat,
                bass: cine.pulse.motion.bass,
                white: hsla(0., 0., 1., 1.),
                tint: cine.takes.last().map_or(hsla(0., 0., 1., 1.), |t| t.art.tint()),
                leaving: None,
                still: calm,
            },
            room,
            line: None,
            leaving: None,
            flow: Vec::new(),
            backing: Vec::new(),
            title: None,
            count: None,
            shade: 0.34,
            floor: vh - controls - 14.,
        };
        if let Some((i, s)) = lead.map(|i| (i, style_of(i))).filter(|l| l.1 != Style::Flow) {
            show.line = Some((i, s, cine.block(window, i, s)));
        }
        if let Some((i, s, age)) = cine.leaving.filter(|l| l.1 != Style::Flow) {
            show.leaving = Some((i, s, cine.block(window, i, s), age));
        }

        let voices: Vec<_> = script.backing.iter().enumerate().filter(|(_, p)| p.start <= pos && pos < p.finish).collect();
        toward(&mut cine.flow.duck, !voices.is_empty() as u32 as f32, dt, 5.);

        // Flow keeps the lines around the current one on screen, and scrolls to the next line
        // as soon as this one is over.
        let anchor = lead.or(next.map(|n| n.0)).filter(|&i| style_of(i) == Style::Flow);
        let up = anchor.is_some() && (lead.is_some() || next.is_some_and(|(_, s)| s < 4.));
        toward(&mut cine.flow.alpha, up as u32 as f32, dt, if calm { 14. } else { 7. });
        if let Some(i) = anchor.or((cine.flow.at < script.leads.len()).then_some(cine.flow.at)).filter(|_| cine.flow.alpha > 0.) {
            let gap = 26. * room.scale;
            let rows: Vec<_> = (i.saturating_sub(2)..(i + 5).min(script.leads.len()))
                .filter(|&j| style_of(j) == Style::Flow)
                .map(|j| (j, cine.block(window, j, Style::Flow)))
                .collect();
            // Middles relative to the current line's.
            let mut middles: Vec<f32> = Vec::with_capacity(rows.len());
            for (k, (_, b)) in rows.iter().enumerate() {
                middles.push(if k == 0 { 0. } else { middles[k - 1] + (rows[k - 1].1.h + b.h) * 0.45 + gap });
            }
            let of = |line: usize| rows.iter().position(|(j, _)| *j == line).map(|k| middles[k]);
            let base = of(i).unwrap_or(0.);
            if cine.flow.at != i {
                let left = cine.flow.offset(0);
                cine.flow.shift = if cine.flow.alpha < 0.05 || calm { 0. } else { of(cine.flow.at).map_or(0., |old| base - old + left) };
                (cine.flow.at, cine.flow.age) = (i, 0.);
            }
            for (k, (j, b)) in rows.into_iter().enumerate() {
                let d = j as isize - i as isize;
                let y = middles[k] - base + cine.flow.offset(d);
                let turn = smooth(cine.flow.age / 0.3);
                let near = match d {
                    0 if lead.is_some() => turn,
                    -1 => 1. - turn,
                    _ => 0.,
                };
                let melt = 0.16 - 0.06 * cine.flow.duck;
                let reach = if y > 0. { (0.3 - 0.13 * cine.flow.duck).min(below - melt).max(0.02) } else { 0.3 };
                let edge = 1. - smooth((y.abs() / room.h - reach) / melt);
                let fade = edge * cine.flow.alpha * if d < 0 { (0.75 + 0.25 * near) * (1. - 0.4 * (d + 1).abs() as f32) } else { 1. };
                show.flow.push((j, b, y, near, fade.max(0.)));
            }
        }

        // Backing vocals sing in a band of their own under the lead.
        for (i, p) in voices {
            let band = 0.18 / p.lanes.max(1) as f32;
            let size = (52. * room.scale).min(room.h * band * 0.62).max(14.);
            let row = cine.backing_row(window, i, size, room.w * 0.8);
            let fade = smooth(((p.finish - pos) / 0.28) as f32);
            show.backing.push((row, BACKING_TOP + band * (p.lane as f32 + 0.6), fade));
        }

        // --- the title --- //
        let first = script.leads.first().map(|l| l.start);
        let until = first.map_or(f64::MAX, |f| f - pos - 0.7);
        if cine.song_age < 0.15 {
            cine.song_from = pos;
        }
        let opening = self.eng.smooth_pos < 20. && first.is_none_or(|f| f - cine.song_from > 2.6);
        if let Some((title, artist)) = entry.filter(|_| cine.song_age < TITLE + 1. && !file.is_empty()) {
            let made = cine.title.take().filter(|t| t.0 == file).map(|t| t.1).unwrap_or_else(|| {
                let lead = Lead::spoken(&title, 0.55, 0.13);
                let by = Lead::spoken(&artist, 0.3, 0.1);
                Rc::new(Title {
                    block: Block::new(window, &lead, Style::Float, room),
                    artist: kinetic::row(window, &by.words, kinetic::Face::Serif, 44. * room.scale, room.w * 0.7, true),
                    small: kinetic::row(window, &lead.words, kinetic::Face::Bold, 30. * room.scale, room.w * 0.5, false),
                    small_artist: kinetic::row(window, &by.words, kinetic::Face::Serif, 26. * room.scale, room.w * 0.5, false),
                    lead,
                })
            });
            cine.title = Some((file.clone(), made.clone()));
            // The dock names the song too, so the corner title is only there without it.
            let (large, clock) = (opening, if opening { cine.song_age.min(cine.age) } else { cine.song_age.min(cine.age - 3.2) });
            let out = if large { smooth(until as f32 / 0.5).min(smooth((TITLE - clock) / 0.7)) } else { smooth((5.5 - clock) / 0.6) * (1. - cine.dock.shown) };
            if out > 0. && clock > 0. && !(large && lead.is_some()) {
                show.title = Some((made, large, clock, out));
            }
        }
        let since = lead.is_none().then(|| next.and_then(|(n, _)| n.checked_sub(1)).map_or(pos, |p| pos - script.leads[p].end)).unwrap_or(0.);
        if let Some((_, left)) = next.filter(|(_, left)| lead.is_none() && *left < 3.6 && since + left > 5.) {
            let column = cine.flow.alpha > 0.5;
            // The title card has the middle of the screen until it's gone.
            if !column && !show.title.as_ref().is_some_and(|t| t.1) {
                show.count = Some((left as f32, 0.5));
            }
        }

        let words_up = lead.is_some() || !show.flow.is_empty() || show.title.as_ref().is_some_and(|t| t.1) || show.count.is_some();
        toward(&mut cine.focus, if words_up { 0. } else { 1. }, dt, 2.2);

        // --- the camera --- //
        let glide = 1. - (-dt * cine.cam_speed).exp();
        for i in 0..4 {
            cine.cam[i] += (cine.cam_to[i] - cine.cam[i]) * glide;
        }
        let mut shot = if calm { [0.5, 0.5, 1.02, 0.] } else { cine.cam };
        if !calm {
            shot[2] *= 1. + 0.012 * cine.shot_age.min(14.);
        }
        let mut lens = director::lens(&look, &cine.pulse, hook, calm);
        let asleep = 1. - cine.pulse.flow;
        lens.saturation *= 1. - 0.45 * asleep;
        lens.vignette = (lens.vignette + 0.2 * asleep).min(1.);
        lens.letterbox = bars;
        lens.fade = 1. - smooth(cine.age / 0.7);
        let motion = StageMotion {
            seed: (cine.seed % 1000) as f32 / 10.,
            progress: if dur > 0. { (self.eng.smooth_pos / dur).clamp(0., 1.) as f32 } else { 0. },
            focus: cine.focus,
            shot,
            ..cine.pulse.motion
        };
        let sharpness = cine.takes.iter().map(|t| director::quality(t.scene)).fold(0.3, f32::max);
        let device = vw * vh * window.scale_factor().powi(2);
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
            dim: 0.22 * asleep,
            opacity: 1.,
        };

        // --- frames --- //
        let moving = playing
            || cine.pulse.flow > 0.
            || cine.age < 1.
            || cine.takes.last().is_some_and(|t| t.age < DISSOLVE)
            || cine.leaving.is_some()
            || cine.letterbox != wide as u32 as f32
            || (cine.focus - if words_up { 0. } else { 1. }).abs() > 0.
            || !ready;
        cine.keep_up(dt, playing && cine.age > 2.);
        cine.arts.sweep(window);
        let dock = self.render_dock(dt, window, cx);
        if (moving || dock.moving) && !window.is_occluded() {
            self.elapsed();
        }

        let picture: AnyElement = if gpui::stage::SUPPORTED {
            canvas(|_, _, _| {}, move |b, _, window, _| window.paint_stage(b, Default::default(), &stage)).absolute().size_full().into_any_element()
        } else {
            self.cine_plate(&file, vw, vh, lens.zoom).into_any_element()
        };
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
            .child(picture)
            .child(canvas(|_, _, _| {}, move |b, _, window, cx| show.paint(b, window, cx)).absolute().size_full())
            .child(canvas(|_, _, _| {}, move |_, _, window, _| window.paint_lens(lens)).absolute().size_full())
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
