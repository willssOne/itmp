//! Cinema's controls: a dock that shows while the pointer moves and gets out of the way after,
//! the panel to pick scenes, lyric styles and looks, and the cards that announce songs.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    div, hsla, img, linear_color_stop, linear_gradient, point, prelude::*, px, relative, AnyElement, Bounds, BoxShadow, Context, Div, Hsla, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit, Pixels, Point, ScrollWheelEvent, SharedString, Stateful, Window,
};

use super::clip::State;
use super::director::{Choice, LOOKS, OLDER, SCENES, STYLES};
use super::films::Reel;
use super::tune::{self, CASES, COLORS, DIALS, FACES, MOVES, PICTURE, PLACES, SIZE};
use super::{director, smooth, toward};
use crate::cache::CineTune;
use crate::gui::{style::*, Player};
use crate::{ButtonAction, InputMode, View};

/// How long the dock stays after the pointer stops.
const HOLD: Duration = Duration::from_millis(2600);
/// What the dock covers from the bottom of the window.
pub(super) const DOCK_H: f32 = 118.;
const PANEL_W: f32 = 1120.;
/// The least a film's and an older scene's tile are wide, and how high they are.
const FILM_W: f32 = 84.;
const STAGE_W: f32 = 96.;
const FILM_H: f32 = 64.;
const STAGE_H: f32 = 34.;

/// The panel's pages.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Tab {
    #[default]
    Scene,
    Lyrics,
    Look,
    Camera,
}

const TABS: [(Tab, &str); 4] = [(Tab::Scene, "Scene"), (Tab::Lyrics, "Lyrics"), (Tab::Look, "Look"), (Tab::Camera, "Camera")];

/// Seconds before the end that the next song is announced.
const NEXT_UP: f64 = 20.;

pub struct Dock {
    /// When the pointer last moved, and where it was.
    seen: Instant,
    at: Point<Pixels>,
    /// 0 hidden, 1 shown.
    pub(super) shown: f32,
    /// The scene and style picker.
    open: bool,
    pub(super) panel: f32,
    next: f32,
    /// Wheel travel not yet turned into volume.
    wheel: f32,
    tab: Tab,
    /// The panel's height as it was last laid out, and on its way there.
    tall: Rc<Cell<f32>>,
    tall_now: f32,
    /// The slider being dragged and its value, which is only saved once it's let go of.
    dial: Option<(usize, i32)>,
    tracks: Rc<RefCell<Vec<Bounds<Pixels>>>>,
}

impl Dock {
    /// What stays from one visit to the next.
    pub fn kept(self) -> Self {
        Self { tab: self.tab, ..Self::default() }
    }

    /// What the panel adds to the dock's height.
    pub fn panel_h(&self) -> f32 {
        self.tall_now + 12.
    }

    /// The settings as they are right now, with the slider being dragged.
    pub fn tune(&self, saved: &CineTune) -> CineTune {
        let mut tune = saved.clone();
        if let Some((i, value)) = self.dial {
            DIALS[i].write(&mut tune, value);
        }
        tune
    }
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            seen: Instant::now(),
            at: Default::default(),
            shown: 0.,
            open: false,
            panel: 0.,
            next: 0.,
            wheel: 0.,
            tab: Tab::Scene,
            tall: Default::default(),
            tall_now: 0.,
            dial: None,
            tracks: Rc::new(RefCell::new(vec![Bounds::default(); DIALS.len()])),
        }
    }
}

pub struct Drawn {
    pub elements: Vec<AnyElement>,
    /// The controls are away, and the pointer goes with them.
    pub hidden: bool,
    pub moving: bool,
}

fn glass(radius: f32) -> Div {
    div()
        .rounded(px(radius))
        .bg(hsla(240. / 360., 0.10, 0.07, 0.84))
        .border_1()
        .border_color(hsla(0., 0., 1., 0.12))
        .shadow(vec![BoxShadow { color: hsla(0., 0., 0., 0.45), offset: point(px(0.), px(14.)), blur_radius: px(44.), spread_radius: px(0.) }])
}

/// Whether the panel is there and `change` is still going on.
fn panel_open_and(change: bool, panel: f32) -> bool {
    change && panel > 0.
}

/// A line of the panel: what it's about, and its choices.
fn row(label: &'static str, body: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap(px(12.))
        .child(div().flex_none().w(px(92.)).pt(px(5.)).text_size(px(12.)).text_color(dim(0.55)).child(label))
        .child(div().flex().flex_1().flex_wrap().items_center().gap(px(6.)).children(body))
        .into_any_element()
}

fn dim(a: f32) -> Hsla {
    hsla(0., 0., 1., a)
}

/// Two colours that stand for a scene in the picker.
fn swatch(key: &str) -> (u32, u32) {
    match key {
        "storm" => (0x7d8bb5, 0x12141f),
        "nightdrive" => (0xe06a3a, 0x0c1024),
        "mercury" => (0xc9ced8, 0x3a4152),
        "broadcast" => (0x2fa89a, 0x1a1420),
        "swarm" => (0xffb24d, 0x2b0d2e),
        "xerox" => (0x8d8a80, 0x16161a),
        "ink" => (0xe5486b, 0x274a8f),
        "poster" => (0xd9b400, 0x5a1f14),
        "scanner" => (0xe8f4ff, 0x101316),
        "manga" => (0xf2efe6, 0x15151a),
        "contact" => (0xd8402f, 0x17181a),
        "glass" => (0x3f7bd9, 0x8c1f3a),
        "iced" => (0xe9f2ff, 0x39424f),
        "stitch" => (0x3e5c8c, 0xd9b26a),
        "burn" => (0xff7a1f, 0x1c0d08),
        "flap" => (0xf4d35e, 0x1b1c1e),
        "train" => (0x3f9c6a, 0x161b1f),
        "thermal" => (0xffb020, 0x3a0d63),
        "horizon" => (0xffc46b, 0x0a0612),
        "shatter" => (0xbfe8ff, 0x22303d),
        "noir" => (0xd8d8d8, 0x101010),
        "marble" => (0xeee8dc, 0x9a7a2c),
        "dunes" => (0xf2a24c, 0x4a1f0e),
        "megacity" => (0x39d0c0, 0x1a1030),
        "blackout" => (0xaebbb6, 0x050606),
        "footage" => (0x5c4a3a, 0x1b1714),
        "liquid" => (0xe0457b, 0x3b2a8c),
        "aurora" => (0x2fd6a0, 0x0d1b3f),
        "warp" => (0x4f8bff, 0x14092e),
        "halo" => (0xffb35c, 0x231016),
        "neon" => (0xff4fa3, 0x2a0a52),
        "rain" => (0x5f86a8, 0x0f1822),
        "kaleido" => (0xb45cff, 0x0f6f7a),
        _ => (0xfa2d48, 0x5b2be0),
    }
}

/// Which of Cinema's preferences a choice belongs to.
#[derive(Clone, Copy, PartialEq)]
pub enum Pref {
    Scene,
    Style,
    Look,
}

impl Pref {
    fn choices(self) -> &'static [Choice] {
        match self {
            Pref::Scene => &SCENES,
            Pref::Style => &STYLES,
            Pref::Look => &LOOKS,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Pref::Scene => "Scene",
            Pref::Style => "Lyrics",
            Pref::Look => "Look",
        }
    }
}

impl Player {
    fn cine_pref(&self, pref: Pref) -> usize {
        let ui = &self.eng.lib.ui;
        let key = match pref {
            Pref::Scene => &ui.cine_scene,
            Pref::Style => &ui.cine_style,
            Pref::Look => &ui.cine_look,
        };
        director::index(pref.choices(), key)
    }

    pub(in crate::gui) fn set_cine_pref(&mut self, pref: Pref, i: usize, cx: &mut Context<Self>) {
        let choices = pref.choices();
        let choice = &choices[i % choices.len()];
        self.eng.edit(|lib| {
            let slot = match pref {
                Pref::Scene => &mut lib.ui.cine_scene,
                Pref::Style => &mut lib.ui.cine_style,
                Pref::Look => &mut lib.ui.cine_look,
            };
            *slot = choice.key.to_string();
        });
        if !self.cine.dock.open {
            self.eng.set_notice(format!("{}: {}", pref.name(), choice.name));
        }
        self.notify_root(cx);
    }

    fn cycle_cine_pref(&mut self, pref: Pref, cx: &mut Context<Self>) {
        self.set_cine_pref(pref, self.cine_pref(pref) + 1, cx);
    }

    fn toggle_cine_wide(&mut self, cx: &mut Context<Self>) {
        self.eng.edit(|lib| lib.ui.cine_wide = !lib.ui.cine_wide);
        self.notify_root(cx);
    }

    pub(in crate::gui) fn toggle_cine_hud(&mut self, cx: &mut Context<Self>) {
        let on = self.eng.edit(|lib| {
            lib.ui.cine_hud = !lib.ui.cine_hud;
            lib.ui.cine_hud
        });
        self.eng.set_notice(if on { "Cinema controls stay on screen" } else { "Cinema controls hide on their own" });
        self.notify_root(cx);
    }

    /// Changes one of the settings behind the panel's pages.
    fn set_cine(&mut self, change: impl FnOnce(&mut CineTune), cx: &mut Context<Self>) {
        self.eng.edit(|lib| change(&mut lib.ui.cine));
        self.notify_root(cx);
    }

    /// Moves the slider being dragged; false if there is none.
    pub(in crate::gui) fn cine_dial_to(&mut self, x: Pixels) -> bool {
        let dock = &mut self.cine.dock;
        let Some((i, _)) = dock.dial else { return false };
        let track = dock.tracks.borrow().get(i).copied().unwrap_or_default();
        dock.dial = Some((i, DIALS[i].at(crate::gui::bar::frac_in(track, x))));
        dock.seen = Instant::now();
        true
    }

    pub(in crate::gui) fn cine_dial_done(&mut self, cx: &mut Context<Self>) {
        if let Some((i, value)) = self.cine.dock.dial.take() {
            self.set_cine(|t| DIALS[i].write(t, value), cx);
        }
    }

    /// The film whose options are shown: the one picked, or Auto's on screen.
    fn cine_reel(&self) -> Option<&'static Reel> {
        match SCENES[self.cine_pref(Pref::Scene)].picture {
            Some(director::Picture::Reel(reel)) => Some(reel),
            Some(director::Picture::Stage(_)) => None,
            None => self.cine.films.on.as_ref().map(|r| r.reel),
        }
    }

    fn skip_cine_scene(&mut self, key: &'static str, cx: &mut Context<Self>) {
        self.cine.films.recast();
        self.set_cine(
            |t| match t.skip.iter().position(|s| s == key) {
                Some(at) => drop(t.skip.remove(at)),
                None => t.skip.push(key.to_string()),
            },
            cx,
        );
    }

    /// Puts one page of the panel back to how it came.
    fn reset_cine(&mut self, tab: Tab, cx: &mut Context<Self>) {
        let reel = self.cine_reel();
        self.eng.edit(|lib| {
            let ui = &mut lib.ui;
            let rest = |t: &mut CineTune, dials: std::ops::Range<usize>| DIALS[dials].iter().for_each(|d| d.write(t, d.rest));
            match tab {
                Tab::Scene => {
                    ui.cine.skip.clear();
                    if let Some(reel) = reel {
                        reel.options.iter().for_each(|k| drop(ui.cine.options.remove(&tune::knob_key(reel, k))));
                    }
                }
                Tab::Lyrics => {
                    ui.cine_style.clear();
                    rest(&mut ui.cine, SIZE..SIZE + 1);
                    let t = &mut ui.cine;
                    *t = CineTune { face: String::new(), case: String::new(), place: String::new(), plain: false, solo: false, untitled: false, ..std::mem::take(t) };
                }
                Tab::Look => {
                    ui.cine_look.clear();
                    ui.cine.color.clear();
                    rest(&mut ui.cine, PICTURE);
                }
                Tab::Camera => {
                    ui.cine_wide = false;
                    rest(&mut ui.cine, MOVES);
                }
            }
        });
        self.cine.films.recast();
        self.notify_root(cx);
    }

    /// Whether [`Self::reset_cine`] would do anything.
    fn is_cine_changed(&self, tab: Tab) -> bool {
        let ui = &self.eng.lib.ui;
        let t = &ui.cine;
        let moved = |dials: std::ops::Range<usize>| DIALS[dials].iter().any(|d| d.read(t) != d.rest);
        match tab {
            Tab::Scene => !t.skip.is_empty() || self.cine_reel().is_some_and(|r| r.options.iter().any(|k| tune::picked(t, r, k) > 0)),
            Tab::Lyrics => {
                self.cine_pref(Pref::Style) > 0 || moved(SIZE..SIZE + 1) || t.plain || t.solo || t.untitled || [&t.face, &t.case, &t.place].iter().any(|v| !v.is_empty())
            }
            Tab::Look => self.cine_pref(Pref::Look) > 0 || !t.color.is_empty() || moved(PICTURE),
            Tab::Camera => ui.cine_wide || moved(MOVES),
        }
    }

    pub(super) fn cine_fullscreen(&mut self, window: &mut Window) {
        window.toggle_fullscreen();
        self.cine_fullscreen = !window.is_fullscreen() && self.cine_fullscreen;
    }

    /// Closes the picker; false if it wasn't open.
    pub(in crate::gui) fn close_cine_panel(&mut self) -> bool {
        std::mem::take(&mut self.cine.dock.open)
    }

    /// How long until the dock starts to leave or the picture has something new to show, if
    /// they are waiting to.
    pub(in crate::gui) fn cine_wake(&self) -> Option<Duration> {
        if !matches!(self.eng.view, View::Cinema) {
            return None;
        }
        let dock = HOLD.checked_sub(self.cine.dock.seen.elapsed()).map(|d| d + Duration::from_millis(20));
        [dock, self.cine.nap].into_iter().flatten().min()
    }

    pub(super) fn on_cine_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        // Some systems report the pointer again when the picture under it changes.
        if ev.position == self.cine.dock.at {
            return;
        }
        self.cine.dock.at = ev.position;
        self.cine.dock.seen = Instant::now();
        self.notify_root(cx);
    }

    pub(super) fn on_cine_wheel(&mut self, ev: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        if ev.modifiers.secondary() {
            return;
        }
        let dock = &mut self.cine.dock;
        dock.seen = Instant::now();
        dock.wheel += f32::from(ev.delta.pixel_delta(px(30.)).y);
        let steps = (dock.wheel / 15.).trunc();
        dock.wheel -= steps * 15.;
        if steps != 0. {
            let volume = self.eng.player.volume + steps as i32;
            self.eng.set_volume_saved(volume);
        }
        self.notify_root(cx);
    }

    /// Clicking the picture plays or pauses; a double click also switches full screen.
    pub(super) fn on_cine_click(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.popover.is_some() || self.ctx_menu.is_some() || self.close_cine_panel() {
            self.notify_root(cx);
            return;
        }
        if self.eng.player.current_file.is_none() {
            return;
        }
        self.cine_play(cx);
        if ev.click_count == 2 {
            self.cine_fullscreen(window);
        }
    }

    fn cine_play(&mut self, cx: &mut Context<Self>) {
        self.play_pop = Some(Instant::now());
        self.act(ButtonAction::PlayPause, cx);
    }

    /// Cinema's own keys; the app's shortcuts have gone first.
    pub(in crate::gui) fn on_cine_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        // Typing in a sheet or the palette over Cinema isn't for it.
        let typing = !self.focus.is_focused(window) || !matches!(self.eng.input_mode, InputMode::Normal | InputMode::SearchResults | InputMode::Search);
        if !matches!(self.eng.view, View::Cinema) || self.full_player || typing || k.modifiers.modified() {
            return;
        }
        match k.key.as_str() {
            d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => {
                let i = (d.as_bytes()[0] - b'0') as usize;
                if i < SCENES.len() {
                    self.set_cine_pref(Pref::Scene, i, cx);
                }
            }
            "n" => self.cycle_cine_pref(Pref::Scene, cx),
            "p" => self.set_cine_pref(Pref::Scene, self.cine_pref(Pref::Scene) + SCENES.len() - 1, cx),
            "v" => self.cycle_cine_pref(Pref::Style, cx),
            "b" => self.cycle_cine_pref(Pref::Look, cx),
            "x" => self.toggle_cine_wide(cx),
            "c" => {
                self.cine.dock.open = !self.cine.dock.open;
                self.cine.dock.seen = Instant::now();
                self.notify_root(cx);
            }
            "f" => self.cine_fullscreen(window),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Scripted steps for headless screenshots.
    pub(in crate::gui) fn test_cinema(&mut self, what: &str, v: &str, window: &mut Window, cx: &mut Context<Self>) {
        let i = v.parse().unwrap_or(0);
        match what {
            "scene" => self.set_cine_pref(Pref::Scene, i, cx),
            // Software Vulkan may still be compiling the requested scene at the next step.
            "ready" if gpui::stage::supported() => {
                let ready = self.cine.films.on.as_ref().is_some_and(|run| {
                    run.reel.key() == self.eng.lib.ui.cine_scene && run.shown >= 0.99
                });
                if !ready {
                    self.test_steps.push_front("cine:ready".into());
                }
            }
            "style" => self.set_cine_pref(Pref::Style, i, cx),
            "look" => self.set_cine_pref(Pref::Look, i, cx),
            "wide" => self.toggle_cine_wide(cx),
            "panel" => self.cine.dock.open = !self.cine.dock.open,
            "move" => self.cine.dock.seen = Instant::now(),
            "hide" => self.cine.dock.seen = Instant::now().checked_sub(HOLD).unwrap_or_else(Instant::now),
            "leave" => self.leave_cinema(cx),
            "tab" => self.cine.dock.tab = TABS[i % TABS.len()].0,
            "reset" => TABS.iter().for_each(|t| self.reset_cine(t.0, cx)),
            // `cine:set,dial glow 200` / `cine:set,opt nightdrive.weather Rain` / `cine:set,face anton`
            "set" => {
                let mut parts = v.splitn(3, ' ').map(str::to_string);
                let (kind, a, b) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
                self.set_cine(
                    |t| match kind.as_str() {
                        "dial" => drop(t.dials.insert(a, b.parse().unwrap_or(100))),
                        "opt" => drop(t.options.insert(a, b)),
                        "face" => t.face = a,
                        "case" => t.case = a,
                        "place" => t.place = a,
                        "color" => t.color = a,
                        "skip" => t.skip.push(a),
                        "plain" => t.plain = true,
                        _ => {}
                    },
                    cx,
                );
            }
            "clip" => self.test_cine_clip(v, cx),
            "info" => eprintln!("  cinema: {:.1} ms a frame, drawn at {:.2} of full size; {}", self.cine.frame * 1000., self.cine.speed, self.cine.film_info()),
            _ => {}
        }
        let _ = window;
    }

    pub(super) fn render_dock(&mut self, dt: f32, window: &mut Window, cx: &mut Context<Self>) -> Drawn {
        let file = self.eng.player.current_file.clone();
        let (vw, vh) = (f32::from(window.viewport_size().width), f32::from(window.viewport_size().height));
        let empty = file.is_none();
        let held = self.seek_drag.is_some() || self.vol_drag || self.cine.dock.dial.is_some();
        let on_dock = f32::from(self.cine.dock.at.y) > vh - 130. && self.cine.dock.seen.elapsed() < Duration::from_secs(12);
        let want = self.eng.lib.ui.cine_hud || self.cine.dock.open || held || on_dock || self.cine.dock.seen.elapsed() < HOLD;
        let up_next = (self.eng.pb.dur > 40. && self.eng.pb.dur - self.eng.smooth_pos < NEXT_UP && self.is_playing()).then(|| self.cine_next()).flatten();
        let speed = if reduced_motion() { 30. } else { 9. };
        let goals = [want && !empty, self.cine.dock.open && !empty, up_next.is_some()].map(|on| on as u32 as f32);
        let dock = &mut self.cine.dock;
        toward(&mut dock.shown, goals[0], dt, speed);
        toward(&mut dock.panel, goals[1], dt, speed * 1.4);
        toward(&mut dock.next, goals[2], dt, speed * 0.6);
        let tall = dock.tall.get();
        if dock.panel == 0. {
            dock.tall_now = tall;
        }
        toward(&mut dock.tall_now, tall, dt, speed * 1.4);
        let growing = panel_open_and(dock.tall_now != tall, dock.panel);
        let (shown, panel, next) = (dock.shown, dock.panel, dock.next);
        let pop = self.play_pop.map_or(1., |t| t.elapsed().as_secs_f32() / 0.55);
        let moving = [shown, panel, next] != goals || pop < 1. || held || growing;

        let mut elements = Vec::new();
        if empty {
            elements.push(self.cine_empty(cx));
        }
        if pop < 1. && !reduced_motion() {
            let size = 84. + 46. * smooth(pop);
            let name = if self.is_playing() { "play" } else { "pause" };
            elements.push(
                div()
                    .absolute()
                    .left(px((vw - size) / 2.))
                    .top(px((vh - size) / 2.))
                    .size(px(size))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(hsla(0., 0., 0., 0.42))
                    .opacity(1. - smooth(pop))
                    .child(icon(name).size(px(size * 0.42)).text_color(dim(1.)))
                    .into_any_element(),
            );
        }
        if let Some(f) = up_next.filter(|_| next > 0.) {
            elements.push(self.next_card(&f, next, shown, cx));
        }
        if shown > 0.004 {
            elements.push(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(210.))
                    .opacity(shown)
                    .bg(linear_gradient(0., linear_color_stop(hsla(0., 0., 0., 0.62), 0.), linear_color_stop(hsla(0., 0., 0., 0.), 1.)))
                    .into_any_element(),
            );
            let sink = slide(26.) * (1. - shown);
            let dock = self.dock_bar(vw, cx);
            elements.push(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(px(22. - sink))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.))
                    .px(px(20.))
                    .opacity(shown)
                    .when(panel > 0.004, |d| {
                        let picker = self.mood_panel(vw, cx);
                        d.child(div().w_full().flex().justify_center().opacity(panel).mb(px(-slide(14.) * (1. - panel))).child(picker))
                    })
                    .child(dock)
                    .into_any_element(),
            );
        }
        Drawn { elements, hidden: !want && !empty, moving }
    }

    fn cine_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .absolute()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .child(div().font_family(crate::gui::glyphs::CINE_SERIF).italic().text_size(px(24.)).text_color(dim(0.75)).child("the stage is yours"))
            .child(div().font_family(crate::gui::glyphs::CINE_FONT).font_weight(gpui::FontWeight::EXTRA_BOLD).text_size(px(54.)).child("nothing playing"))
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .pt(px(12.))
                    .child(pill_button("cine-start", "play", "Play something", true).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::PlayPause, cx))))
                    .child(soft_button("cine-leave", Some("chevron-left"), "Back").h(px(32.)).on_click(cx.listener(|this, _, _, cx| this.leave_cinema(cx)))),
            )
            .into_any_element()
    }

    fn dock_bar(&mut self, vw: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let file = self.eng.player.current_file.clone().unwrap_or_default();
        let entry = self.eng.lib.entries.get(&file);
        let (title, artist, liked) = entry.map(|e| (e.title.clone(), e.artist.clone(), e.liked)).unwrap_or_default();
        let known = entry.is_some();
        let cover = self.thumbs.get(&self.eng, &file);
        let dur = self.eng.pb.dur;
        let pos = self.seek_drag.map(|f| f as f64 * dur).unwrap_or(self.eng.smooth_pos);
        let narrow = vw < 1180.;
        let heart = bump(self.like_pop.as_ref().filter(|(f, _)| *f == file).map(|(_, t)| *t), 0.55);
        let open = self.cine.dock.open;
        let silent = self.eng.lrc_lines.is_empty() && known;
        let wide = self.eng.lib.ui.cine_wide;
        let small = |id: &'static str, name: &'static str, on: bool| icon_button(id, name, 17., if on { accent_h() } else { dim(0.78) });

        let left = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(12.))
            .child(match cover {
                Some(p) => img(p).flex_none().size(px(46.)).rounded(px(8.)).object_fit(ObjectFit::Cover).into_any_element(),
                None => art_placeholder(46., 8.).into_any_element(),
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().truncate().text_size(px(14.)).font_weight(gpui::FontWeight::SEMIBOLD).child(SharedString::from(title)))
                    .child(div().truncate().text_size(px(12.)).text_color(dim(0.6)).child(SharedString::from(artist))),
            )
            .when(known, |d| {
                d.child(
                    icon_button("cine-like", if liked { "heart-fill" } else { "heart" }, 17. * (1. + 0.35 * heart), if liked { accent_h() } else { dim(0.78) })
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle_like_file(&file, cx))),
                )
            });

        let volume = self.eng.player.volume.clamp(0, 100) as f32 / 100.;
        let cell = self.vol_bounds.clone();
        let right = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .justify_end()
            .gap(px(4.))
            .when(silent && !narrow, |d| {
                d.child(
                    chip("cine-find", "No synced lyrics · Search", false)
                        .mr(px(6.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.eng.resync_lyrics();
                            cx.notify();
                        })),
                )
            })
            .child(
                icon_button("cine-mute", if volume == 0. { "mute" } else { "volume" }, 16., dim(0.78))
                    .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleMute, cx))),
            )
            .child(
                div()
                    .id("cine-vol")
                    .group("cine-vol")
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .w(px(if narrow { 60. } else { 84. }))
                    .h(px(16.))
                    .mr(px(8.))
                    .cursor_pointer()
                    .child(crate::gui::bar::bounds_probe(cell.clone()))
                    .child(
                        div()
                            .w_full()
                            .h(px(3.))
                            .group_hover("cine-vol", |s| s.h(px(5.)))
                            .rounded_full()
                            .bg(dim(0.18))
                            .child(div().h_full().w(relative(volume)).rounded_full().bg(dim(0.85))),
                    )
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        this.vol_drag = true;
                        let share = crate::gui::bar::frac_in(cell.get(), ev.position.x);
                        this.eng.player.set_volume((share * 100.).round() as i32);
                        this.notify_root(cx);
                    })),
            )
            .child(
                div()
                    .id("cine-mood")
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(7.))
                    .h(px(32.))
                    .px(px(13.))
                    .rounded_full()
                    .cursor_pointer()
                    .bg(if open { accent_h() } else { dim(0.12) })
                    .hover(|s| s.opacity(0.85))
                    .child(icon("sparkles").size(px(14.)).text_color(dim(1.)))
                    .child(div().text_size(px(12.5)).font_weight(gpui::FontWeight::SEMIBOLD).child(SCENES[self.cine_pref(Pref::Scene)].name))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cine.dock.open = !this.cine.dock.open;
                        this.notify_root(cx);
                    })),
            )
            .child(small("cine-wide", "mini", wide).on_click(cx.listener(|this, _, _, cx| this.toggle_cine_wide(cx))))
            .child(small("cine-full", "expand", false).on_click(cx.listener(|this, _, window, _| this.cine_fullscreen(window))))
            .child(small("cine-exit", "x", false).on_click(cx.listener(|this, _, _, cx| this.leave_cinema(cx))));

        glass(20.)
            .id("cine-dock")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w_full()
            .max_w(px(1220.))
            .px(px(16.))
            .pt(px(12.))
            .pb(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().flex().items_center().gap(px(14.)).child(left).child(self.transport(false, cx)).child(right))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .text_size(px(11.))
                    .text_color(dim(0.6))
                    .child(div().w(px(38.)).child(fmt_time(pos)))
                    .child(div().flex_1().child(self.seek_bar("cine-seek", false, cx)))
                    .child(div().w(px(38.)).flex().justify_end().child(if dur > 0. { fmt_remaining(dur, pos) } else { String::new() })),
            )
    }

    /// Everything about Cinema there is to choose, with the picture going on behind it.
    fn mood_panel(&self, vw: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let tab = self.cine.dock.tab;
        let mut tabs = segmented();
        for (i, (t, name)) in TABS.into_iter().enumerate() {
            tabs = tabs.child(segment(("cine-tab", i), name, t == tab).on_click(cx.listener(move |this, _, _, cx| {
                this.cine.dock.tab = t;
                this.notify_root(cx);
            })));
        }
        let page = match tab {
            Tab::Scene => self.scene_page((vw - 40.).min(PANEL_W) - 32., cx),
            Tab::Lyrics => self.lyrics_page(cx),
            Tab::Look => self.look_page(cx),
            Tab::Camera => self.camera_page(cx),
        };
        let hint = match tab {
            Tab::Scene => "N · P",
            Tab::Lyrics => "V",
            Tab::Look => "B",
            Tab::Camera => "X · H",
        };
        let reset = self.is_cine_changed(tab).then(|| {
            soft_button("cine-reset", Some("undo"), "Reset").h(px(24.)).on_click(cx.listener(move |this, _, _, cx| this.reset_cine(tab, cx)))
        });
        glass(20.)
            .id("cine-panel")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .relative()
            .child(crate::gui::bar::bounds_probe_h(self.cine.dock.tall.clone()))
            .w(px((vw - 40.).min(PANEL_W)))
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(tabs)
                    .child(div().flex_1())
                    .children(reset)
                    .child(div().flex_none().text_size(px(10.5)).text_color(dim(0.4)).child(hint)),
            )
            .children(page)
    }

    fn scene_page(&self, w: f32, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let scene = self.cine_pref(Pref::Scene);
        let tile = |i: usize, cx: &mut Context<Self>| {
            let c = &SCENES[i];
            let on = i == scene;
            let (a, b) = swatch(c.key);
            div()
                .id(("cine-scene", i))
                .relative()
                .flex()
                .flex_1()
                .rounded(px(12.))
                .overflow_hidden()
                .cursor_pointer()
                .bg(linear_gradient(155., linear_color_stop(gpui::rgb(a), 0.), linear_color_stop(gpui::rgb(b), 0.9)))
                .border_2()
                .border_color(if on { dim(0.95) } else { dim(0.) })
                .when(!on, |d| d.opacity(0.78).hover(|s| s.opacity(1.)))
                .on_click(cx.listener(move |this, _, _, cx| this.set_cine_pref(Pref::Scene, i, cx)))
        };
        let name = |i: usize| div().text_size(px(12.)).whitespace_nowrap().font_weight(gpui::FontWeight::SEMIBOLD).child(SCENES[i].name);
        let films: Vec<_> = (0..OLDER)
            .map(|i| {
                tile(i, cx)
                    .flex_col()
                    .justify_end()
                    .min_w(px(FILM_W))
                    .h(px(FILM_H))
                    .p(px(8.))
                    .child(div().absolute().top(px(8.)).left(px(8.)).child(icon(SCENES[i].icon).size(px(16.)).text_color(dim(0.95))))
                    .when(i < 10, |d| d.child(div().absolute().top(px(7.)).right(px(8.)).text_size(px(10.)).text_color(dim(0.6)).child(i.to_string())))
                    .child(name(i))
            })
            .collect();
        let older: Vec<_> = (OLDER..SCENES.len())
            .map(|i| {
                let mark = icon(SCENES[i].icon).size(px(13.)).text_color(dim(0.9));
                tile(i, cx).items_center().gap(px(7.)).min_w(px(STAGE_W)).h(px(STAGE_H)).px(px(10.)).child(mark).child(name(i))
            })
            .collect();
        // As few rows as fit, each about as full as the others.
        let rows = |mut tiles: Vec<_>, least: f32| {
            let fit = (((w + 8.) / (least + 8.)) as usize).max(1);
            let each = tiles.len().div_ceil(tiles.len().div_ceil(fit).max(1)).max(1);
            let mut rows = Vec::new();
            while !tiles.is_empty() {
                let rest = tiles.split_off(each.min(tiles.len()));
                rows.push(div().flex().gap(px(8.)).children(std::mem::replace(&mut tiles, rest)));
            }
            rows
        };
        let tiles = rows(films, FILM_W).into_iter().chain(rows(older, STAGE_W));
        let mut out = vec![div().flex().flex_col().gap(px(8.)).children(tiles).into_any_element()];
        let t = &self.eng.lib.ui.cine;
        if scene == 0 {
            let pool = SCENES[1..OLDER].iter().enumerate().map(|(i, c)| {
                let key = c.key;
                chip(("cine-pool", i), c.name, !t.skip.iter().any(|s| s == key)).on_click(cx.listener(move |this, _, _, cx| this.skip_cine_scene(key, cx))).into_any_element()
            });
            out.push(row("Auto picks from", pool.collect()));
        }
        // The options of the scene on screen.
        if let Some(reel) = self.cine_reel() {
            for (n, knob) in reel.options.iter().enumerate() {
                let picked = tune::picked(t, reel, knob);
                let chips = knob.choices.iter().enumerate().map(|(i, name)| {
                    chip(("cine-knob", n * 10 + i), *name, i == picked)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let key = tune::knob_key(reel, knob);
                            this.set_cine(
                                |t| {
                                    if i == 0 {
                                        t.options.remove(&key);
                                    } else {
                                        t.options.insert(key, knob.choices[i].to_string());
                                    }
                                },
                                cx,
                            )
                        }))
                        .into_any_element()
                });
                out.push(row(knob.name, chips.collect()));
            }
            if reel.is_filmed(&tune::knobs(t, reel)) {
                let state = &self.cine.clips.state;
                let mut chips = vec![chip("cine-clip-file", "Choose file…", false).on_click(cx.listener(|this, _, _, cx| this.pick_cine_clip(cx))).into_any_element()];
                if *state == State::Ready {
                    chips.push(chip("cine-clip-skip", "Try another", false).on_click(cx.listener(|this, _, _, cx| this.skip_cine_clip(cx))).into_any_element());
                }
                let said = match state {
                    State::Unasked | State::Ready => None,
                    State::Looking => Some("Getting the music video…".to_string()),
                    State::Missing(why) => Some(why.lines().last().unwrap_or_default().chars().take(90).collect()),
                };
                chips.extend(said.map(|s| div().pl(px(4.)).text_size(px(12.)).text_color(dim(0.55)).child(s).into_any_element()));
                out.push(row("Video", chips));
            }
        }
        out
    }

    /// The chips of a saved choice; `set` writes its key.
    fn tune_chips(&self, id: &'static str, choices: &'static [Choice], now: &str, set: fn(&mut CineTune, String), cx: &mut Context<Self>) -> Vec<AnyElement> {
        let picked = director::index(choices, now);
        let one = |(i, c): (usize, &'static Choice)| {
            chip((id, i), c.name, i == picked).on_click(cx.listener(move |this, _, _, cx| this.set_cine(|t| set(t, c.key.to_string()), cx))).into_any_element()
        };
        choices.iter().enumerate().map(one).collect()
    }

    fn pref_chips(&self, pref: Pref, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let picked = self.cine_pref(pref);
        let one = |(i, c): (usize, &'static Choice)| {
            chip((pref.name(), i), c.name, i == picked).on_click(cx.listener(move |this, _, _, cx| this.set_cine_pref(pref, i, cx))).into_any_element()
        };
        pref.choices().iter().enumerate().map(one).collect()
    }

    fn lyrics_page(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = &self.eng.lib.ui.cine;
        let reel = self.cine_reel();
        // Paper scenes print their own lettering, and some have one place for the words.
        if let Some(paper) = reel.filter(|r| r.is_paper()) {
            let name = SCENES.iter().find(|c| c.key == paper.key()).map_or("This scene", |c| c.name);
            let off = director::is_wordless(&self.eng.lib.ui.cine_style);
            let words = [("Pasted up", ""), ("Off", "none")].into_iter().enumerate().map(|(i, (label, key))| {
                chip(("cine-paper", i), label, off == (i == 1))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.eng.edit(|lib| lib.ui.cine_style = key.to_string());
                        this.notify_root(cx);
                    }))
                    .into_any_element()
            });
            let note = div().text_size(px(12.)).text_color(dim(0.55)).child(format!("{name} cuts out its own lettering. Its options are under Scene."));
            return vec![row("Words", words.collect()), note.into_any_element()];
        }
        let show = |i: usize, label: &'static str, off: bool, flip: fn(&mut CineTune)| {
            chip(("cine-show", i), label, !off).on_click(cx.listener(move |this, _, _, cx| this.set_cine(flip, cx))).into_any_element()
        };
        let shown = vec![
            show(0, "Accent word", t.plain, |t| t.plain = !t.plain),
            show(1, "Backing vocals", t.solo, |t| t.solo = !t.solo),
            show(2, "Song title", t.untitled, |t| t.untitled = !t.untitled),
        ];
        let mut out = vec![
            row("Style", self.pref_chips(Pref::Style, cx)),
            row("Typeface", self.tune_chips("cine-face", &FACES, &t.face, |t, v| t.face = v, cx)),
            row("Letters", self.tune_chips("cine-case", &CASES, &t.case, |t, v| t.case = v, cx)),
        ];
        if !reel.is_some_and(|r| r.letters.fixed) {
            out.push(row("Place", self.tune_chips("cine-place", &PLACES, &t.place, |t, v| t.place = v, cx)));
        }
        out.push(row("Show", shown));
        out.push(self.dials(SIZE..SIZE + 1, cx));
        out
    }

    fn look_page(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let now = tune::dye(&self.eng.lib.ui.cine);
        let colors = COLORS.iter().enumerate().map(|(i, (c, rgb))| {
            let dot = div().flex_none().size(px(10.)).rounded_full().mr(px(7.)).ml(px(-3.)).bg(gpui::rgb(*rgb)).border_1().border_color(dim(0.35));
            div()
                .child(
                    chip(("cine-color", i), "", c.key == now)
                        .when(i > 0, |d| d.child(dot))
                        .child(c.name)
                        .on_click(cx.listener(move |this, _, _, cx| this.set_cine(|t| t.color = c.key.to_string(), cx))),
                )
                .into_any_element()
        });
        let colors = row("Colours", colors.collect());
        vec![row("Look", self.pref_chips(Pref::Look, cx)), colors, self.dials(PICTURE, cx)]
    }

    fn camera_page(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ui = &self.eng.lib.ui;
        let frame = vec![
            chip("cine-p-wide", "Widescreen bars", ui.cine_wide).on_click(cx.listener(|this, _, _, cx| this.toggle_cine_wide(cx))).into_any_element(),
            chip("cine-p-hud", "Keep controls on screen", ui.cine_hud).on_click(cx.listener(|this, _, _, cx| this.toggle_cine_hud(cx))).into_any_element(),
        ];
        vec![self.dials(MOVES, cx), row("Frame", frame)]
    }

    /// Sliders, three in a row. A double click puts one back.
    fn dials(&self, which: std::ops::Range<usize>, cx: &mut Context<Self>) -> AnyElement {
        let tune = self.cine.dock.tune(&self.eng.lib.ui.cine);
        let mut grid = div().grid().grid_cols(3).gap_x(px(26.)).gap_y(px(6.));
        for i in which {
            let d = &DIALS[i];
            let value = d.read(&tune);
            let (at, rest) = (d.share(value), d.share(d.rest));
            let (lo, hi) = (at.min(rest), at.max(rest));
            let tracks = self.cine.dock.tracks.clone();
            let dragged = self.cine.dock.dial.is_some_and(|(k, _)| k == i);
            let probe = gpui::canvas(
                move |b, _, _| {
                    if let Some(slot) = tracks.borrow_mut().get_mut(i) {
                        *slot = b;
                    }
                },
                |_, _, _, _| {},
            );
            let track = div()
                .id(("cine-dial", i))
                .group("cine-dial")
                .relative()
                .flex_1()
                .h(px(22.))
                .cursor_pointer()
                .child(probe.absolute().top_0().left_0().size_full())
                .child(div().absolute().left_0().right_0().top(px(9.5)).h(px(3.)).rounded_full().bg(dim(0.16)))
                .child(div().absolute().left(relative(lo)).w(relative(hi - lo)).top(px(9.5)).h(px(3.)).rounded_full().bg(accent_h()))
                .child(
                    div()
                        .absolute()
                        .left(relative(at))
                        .ml(px(-6.))
                        .top(px(5.))
                        .size(px(12.))
                        .rounded_full()
                        .bg(gpui::white())
                        .shadow_sm()
                        .when(dragged, |d| d.border_2().border_color(accent_h())),
                )
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if ev.click_count >= 2 {
                        this.cine.dock.dial = None;
                        this.set_cine(|t| DIALS[i].write(t, DIALS[i].rest), cx);
                        return;
                    }
                    this.cine.dock.dial = Some((i, 0));
                    this.cine_dial_to(ev.position.x);
                    this.notify_root(cx);
                }));
            let changed = value != d.rest;
            grid = grid.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(px(12.))
                    .child(div().flex_none().w(px(84.)).text_color(dim(if changed { 0.95 } else { 0.55 })).child(d.name))
                    .child(track)
                    .child(div().flex_none().w(px(34.)).flex().justify_end().text_size(px(11.)).text_color(dim(if changed { 0.95 } else { 0.4 })).child(value.to_string())),
            );
        }
        grid.into_any_element()
    }

    fn next_card(&mut self, file: &str, t: f32, dock: f32, cx: &mut Context<Self>) -> AnyElement {
        let cover = self.thumbs.get(&self.eng, file);
        let (title, artist) = self.eng.lib.entries.get(file).map(|e| (e.title.clone(), e.artist.clone())).unwrap_or_default();
        glass(16.)
            .id("cine-next")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .absolute()
            .right(px(28. - slide(40.) * (1. - t)))
            .bottom(px(34. + 112. * dock))
            .w(px(300.))
            .p(px(10.))
            .flex()
            .items_center()
            .gap(px(12.))
            .opacity(t)
            .cursor_pointer()
            .child(match cover {
                Some(p) => img(p).flex_none().size(px(54.)).rounded(px(9.)).object_fit(ObjectFit::Cover).into_any_element(),
                None => art_placeholder(54., 9.).into_any_element(),
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_size(px(10.5)).text_color(accent_h()).font_weight(gpui::FontWeight::SEMIBOLD).child("UP NEXT"))
                    .child(div().truncate().text_size(px(14.)).font_weight(gpui::FontWeight::SEMIBOLD).child(SharedString::from(title)))
                    .child(div().truncate().text_size(px(12.)).text_color(dim(0.6)).child(SharedString::from(artist))),
            )
            .child(icon("next").size(px(16.)).text_color(dim(0.7)))
            .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::Next, cx)))
            .into_any_element()
    }
}
