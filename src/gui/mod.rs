//! GPUI desktop front end: an Apple Music–style window over the existing playback engine.
//!
//! `crate::App` stays the engine (library, mpv, downloads, lyrics, stats, scrobbling).
//! This module only draws it and routes clicks/keys into the engine's existing methods.

mod bar;
mod input;
mod library;
mod lyrics;
mod queue;
mod style;
mod thumbs;

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    actions, div, prelude::*, px, size, Animation, AnimationExt as _, App, Application, Bounds,
    Context, Entity, FocusHandle, Focusable, KeyBinding, Pixels, ScrollDelta, ScrollWheelEvent,
    SharedString, Subscription, Task, TitlebarOptions, Window, WindowBounds, WindowOptions,
};

use crate::{App as Engine, Focus, View};
use input::{InputEvent, TextInput};
use style::*;

actions!(
    itmp,
    [
        TogglePlay,
        NextTrack,
        PrevTrack,
        SeekForward,
        SeekBack,
        VolumeUp,
        VolumeDown,
        FocusSearch,
        ToggleLyrics,
        ToggleQueue,
        ToggleFullPlayer,
        Dismiss,
        Quit
    ]
);

/// Right-hand side panel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Panel {
    None,
    Lyrics,
    Queue,
}

/// Wheel scrolling that glides to its target instead of jumping a notch at a time.
struct SmoothScroll {
    offset: f32,
    target: f32,
    viewport: Rc<Cell<f32>>,
    content: f32,
    last_wheel: Option<Instant>,
}

impl SmoothScroll {
    fn new() -> Self {
        Self { offset: 0., target: 0., viewport: Rc::new(Cell::new(600.)), content: 0., last_wheel: None }
    }

    /// Scrollbar opacity: visible while scrolling, then fades out.
    fn bar_alpha(&self) -> f32 {
        let since = self.last_wheel.map(|t| t.elapsed().as_secs_f32()).unwrap_or(9.);
        if (self.target - self.offset).abs() > 0.5 || since < 0.8 {
            1.
        } else {
            (1. - (since - 0.8) / 0.4).clamp(0., 1.)
        }
    }

    fn max(&self) -> f32 {
        (self.content - self.viewport.get()).max(0.)
    }

    fn wheel(&mut self, ev: &ScrollWheelEvent) {
        let dy = match ev.delta {
            ScrollDelta::Pixels(p) => f32::from(p.y),
            ScrollDelta::Lines(l) => l.y * 26.,
        };
        self.target = (self.target - dy).clamp(0., self.max());
        self.last_wheel = Some(Instant::now());
        if matches!(ev.delta, ScrollDelta::Pixels(_)) {
            // Precise touchpads already deliver smooth deltas: follow them closely.
            self.offset += (self.target - self.offset) * 0.6;
        }
    }

    /// Advances the glide; returns true while still moving.
    fn step(&mut self, dt: f32) -> bool {
        self.target = self.target.clamp(0., self.max());
        let diff = self.target - self.offset;
        if diff.abs() < 0.25 {
            self.offset = self.target;
            // Keep drawing while the scrollbar fades out.
            self.last_wheel.is_some_and(|t| t.elapsed().as_secs_f32() < 1.3)
        } else {
            self.offset += diff * ease_k(dt, 16.);
            true
        }
    }
}

pub struct Player {
    eng: Engine,
    focus: FocusHandle,
    search: Entity<TextInput>,
    panel: Panel,
    /// Bumped to replay the entrance animation of views/panels.
    view_epoch: usize,
    panel_epoch: usize,
    full_player: bool,
    full_epoch: usize,
    /// Row highlight only after the user picks a row (the engine always has one selected).
    row_picked: bool,
    list: SmoothScroll,
    queue_scroll: SmoothScroll,
    lyr: lyrics::LyricsAnim,
    full_lyr: lyrics::LyricsAnim,
    /// Seek bar being dragged (0..1).
    seek_drag: Option<f32>,
    seek_bounds: Rc<Cell<Bounds<Pixels>>>,
    full_seek_bounds: Rc<Cell<Bounds<Pixels>>>,
    vol_drag: bool,
    vol_bounds: Rc<Cell<Bounds<Pixels>>>,
    thumbs: thumbs::Thumbs,
    last_frame: Instant,
    started: Instant,
    _poll: Task<()>,
    _subs: Vec<Subscription>,
}

impl Player {
    fn new(env_max_mb: Option<u64>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let eng = Engine::new(env_max_mb);
        let search = cx.new(|cx| TextInput::new("Search", cx));
        let mut subs = Vec::new();
        subs.push(cx.subscribe_in(&search, window, |this, input, ev: &InputEvent, window, cx| {
            match ev {
                InputEvent::Submit(q) => this.run_search(q.clone(), cx),
                InputEvent::Cancel => {
                    input.update(cx, |i, cx| i.set_text("", cx));
                    window.focus(&this.focus);
                }
            }
        }));
        // Save the listening session and stop mpv however the app exits.
        // Closing the window drops this entity before `quit` runs, so do the same work on release.
        // Both paths are safe to run twice: the session is taken on the first flush.
        subs.push(cx.on_app_quit(|this, _| {
            this.eng.flush_listening_session(true);
            this.eng.player.stop();
            async {}
        }));
        cx.on_release(|this, _| {
            this.eng.flush_listening_session(true);
            this.eng.player.stop();
        })
        .detach();
        // Idle heartbeat: picks up finished downloads/searches while nothing is animating.
        let poll = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(200)).await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
        });
        let focus = cx.focus_handle();
        focus.focus(window);
        let now = Instant::now();
        Self {
            eng,
            focus,
            search,
            panel: Panel::Lyrics,
            view_epoch: 0,
            panel_epoch: 0,
            full_player: false,
            full_epoch: 0,
            row_picked: false,
            list: SmoothScroll::new(),
            queue_scroll: SmoothScroll::new(),
            lyr: lyrics::LyricsAnim::new(),
            full_lyr: lyrics::LyricsAnim::new(),
            seek_drag: None,
            seek_bounds: Rc::new(Cell::new(Bounds::default())),
            full_seek_bounds: Rc::new(Cell::new(Bounds::default())),
            vol_drag: false,
            vol_bounds: Rc::new(Cell::new(Bounds::default())),
            thumbs: thumbs::Thumbs::default(),
            last_frame: now,
            started: now,
            _poll: poll,
            _subs: subs,
        }
    }

    fn is_playing(&self) -> bool {
        self.eng.pb.active && !self.eng.pb.paused
    }

    fn elapsed(&self) -> f32 {
        self.started.elapsed().as_secs_f32()
    }

    // ----- navigation -------------------------------------------------------

    fn go(&mut self, view: View, cx: &mut Context<Self>) {
        if self.eng.view != view {
            self.view_epoch += 1;
            self.row_picked = false;
            self.list = SmoothScroll { viewport: self.list.viewport.clone(), ..SmoothScroll::new() };
        }
        self.eng.view = view;
        self.eng.focus = Focus::Main;
        self.eng.input_mode = crate::InputMode::Normal;
        self.eng.rebuild_track_list();
        self.full_player = false;
        cx.notify();
    }

    fn run_search(&mut self, q: String, cx: &mut Context<Self>) {
        let q = q.trim().to_string();
        if q.is_empty() {
            return;
        }
        self.eng.input_buf = q;
        self.eng.start_search();
        self.row_picked = false;
        if matches!(self.eng.view, View::Search) {
            self.view_epoch += 1;
            self.list = SmoothScroll { viewport: self.list.viewport.clone(), ..SmoothScroll::new() };
        }
        self.full_player = false;
        cx.notify();
    }

    fn set_panel(&mut self, p: Panel, cx: &mut Context<Self>) {
        self.panel = if self.panel == p { Panel::None } else { p };
        self.panel_epoch += 1;
        cx.notify();
    }

    // ----- playback helpers -------------------------------------------------

    /// Plays row `ix` of the current list, using the list as the play context.
    fn play_row(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(fname) = self.eng.track_list.get(ix).cloned() else { return };
        self.eng.focus = Focus::Main;
        self.eng.track_state.select(Some(ix));
        self.eng.play_filename(&fname, true);
        cx.notify();
    }

    fn play_all(&mut self, shuffle: bool, cx: &mut Context<Self>) {
        if self.eng.track_list.is_empty() {
            return;
        }
        if self.eng.shuffle != shuffle {
            self.eng.shuffle = shuffle;
        }
        let ix = if shuffle { self.eng.next_rand(self.eng.track_list.len()) } else { 0 };
        self.play_row(ix, cx);
    }

    fn toggle_like_file(&mut self, fname: &str, cx: &mut Context<Self>) {
        let done = self.eng.edit(|lib| {
            let e = lib.entries.get_mut(fname)?;
            e.liked = !e.liked;
            Some((e.liked, e.title.clone()))
        });
        if let Some((liked, title)) = done {
            self.eng.rebuild_track_list();
            self.eng.set_notice(format!("{}: {title}", if liked { "Loved" } else { "Removed from Loved" }));
        }
        cx.notify();
    }

    fn add_to_queue(&mut self, fname: &str, cx: &mut Context<Self>) {
        self.eng.queue.push_back(fname.to_string());
        let t = self.eng.lib.entries.get(fname).map(|e| e.title.clone()).unwrap_or_default();
        self.eng.set_notice(format!("Playing next: {t}"));
        cx.notify();
    }

    fn seek_to_fraction(&mut self, frac: f32) {
        let dur = self.eng.pb.dur;
        if dur > 0. {
            let t = dur * frac.clamp(0., 1.) as f64;
            self.eng.player.seek_abs(t);
            self.eng.smooth_pos = t;
            self.eng.pb.pos = t;
        }
    }

    fn seek_to(&mut self, t: f64) {
        self.eng.player.seek_abs(t.max(0.));
        self.eng.smooth_pos = t.max(0.);
        self.eng.pb.pos = t.max(0.);
    }

    // ----- actions ----------------------------------------------------------

    fn on_toggle_play(&mut self, _: &TogglePlay, _: &mut Window, cx: &mut Context<Self>) {
        self.eng.trigger_button(crate::ButtonAction::PlayPause);
        cx.notify();
    }
    fn on_next(&mut self, _: &NextTrack, _: &mut Window, cx: &mut Context<Self>) {
        self.eng.trigger_button(crate::ButtonAction::Next);
        cx.notify();
    }
    fn on_prev(&mut self, _: &PrevTrack, _: &mut Window, cx: &mut Context<Self>) {
        self.eng.trigger_button(crate::ButtonAction::Prev);
        cx.notify();
    }
    fn on_seek_fwd(&mut self, _: &SeekForward, _: &mut Window, cx: &mut Context<Self>) {
        let t = self.eng.smooth_pos + 5.;
        self.seek_to(t);
        cx.notify();
    }
    fn on_seek_back(&mut self, _: &SeekBack, _: &mut Window, cx: &mut Context<Self>) {
        let t = self.eng.smooth_pos - 5.;
        self.seek_to(t);
        cx.notify();
    }
    fn on_vol_up(&mut self, _: &VolumeUp, _: &mut Window, cx: &mut Context<Self>) {
        let v = self.eng.player.volume + 5;
        self.eng.set_volume_saved(v);
        cx.notify();
    }
    fn on_vol_down(&mut self, _: &VolumeDown, _: &mut Window, cx: &mut Context<Self>) {
        let v = self.eng.player.volume - 5;
        self.eng.set_volume_saved(v);
        cx.notify();
    }
    fn on_focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        self.full_player = false;
        window.focus(&self.search.focus_handle(cx));
        cx.notify();
    }
    fn on_toggle_lyrics(&mut self, _: &ToggleLyrics, _: &mut Window, cx: &mut Context<Self>) {
        self.set_panel(Panel::Lyrics, cx);
    }
    fn on_toggle_queue(&mut self, _: &ToggleQueue, _: &mut Window, cx: &mut Context<Self>) {
        self.set_panel(Panel::Queue, cx);
    }
    fn on_toggle_full(&mut self, _: &ToggleFullPlayer, _: &mut Window, cx: &mut Context<Self>) {
        self.open_full_player(!self.full_player, cx);
    }
    fn on_dismiss(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        if self.full_player {
            self.open_full_player(false, cx);
        }
        window.focus(&self.focus);
    }

    fn open_full_player(&mut self, open: bool, cx: &mut Context<Self>) {
        if open && self.eng.player.current_file.is_none() {
            return;
        }
        if open != self.full_player {
            self.full_player = open;
            self.full_epoch += 1;
            self.full_lyr = lyrics::LyricsAnim::new();
        }
        cx.notify();
    }

    // ----- per-frame engine tick + animation ---------------------------------

    /// Runs the engine and advances animations. Returns true while something is moving.
    fn tick(&mut self, cx: &mut Context<Self>) -> bool {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        self.eng.poll_worker();
        self.eng.tick_playback();
        self.thumbs.pump(&self.eng, cx);
        let mut moving = self.list.step(dt);
        moving |= self.queue_scroll.step(dt);
        let pos = self.eng.lyric_position();
        moving |= self.lyr.step(dt, &self.eng, pos);
        if self.full_player {
            moving |= self.full_lyr.step(dt, &self.eng, pos);
        }
        let toast = self.eng.status_at.elapsed() < Duration::from_millis(4200) && !self.eng.status.is_empty();
        moving || self.is_playing() || toast || self.eng.busy || self.eng.active_job.is_some() || self.seek_drag.is_some()
    }
}

impl Focusable for Player {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Player {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.tick(cx) {
            window.request_animation_frame();
        }

        let body = div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(self.render_sidebar(window, cx))
            .child(self.render_main(cx))
            .when(self.panel != Panel::None, |d| d.child(self.render_panel(cx)));

        div()
            .id("root")
            .key_context("Player")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::on_toggle_play))
            .on_action(cx.listener(Self::on_next))
            .on_action(cx.listener(Self::on_prev))
            .on_action(cx.listener(Self::on_seek_fwd))
            .on_action(cx.listener(Self::on_seek_back))
            .on_action(cx.listener(Self::on_vol_up))
            .on_action(cx.listener(Self::on_vol_down))
            .on_action(cx.listener(Self::on_focus_search))
            .on_action(cx.listener(Self::on_toggle_lyrics))
            .on_action(cx.listener(Self::on_toggle_queue))
            .on_action(cx.listener(Self::on_toggle_full))
            .on_action(cx.listener(Self::on_dismiss))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, window, cx| {
                // Clicking anywhere outside the search field returns keys to the player.
                if !this.search.focus_handle(cx).is_focused(window) {
                    window.focus(&this.focus);
                }
            }))
            .on_mouse_move(cx.listener(Self::on_drag_move))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(Self::on_drag_end))
            .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(Self::on_drag_end))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(bg())
            .font_family(FONT)
            .text_color(text())
            .text_size(px(13.))
            .child(self.render_bar(cx))
            .child(body)
            .when(self.full_player, |d| d.child(self.render_full_player(cx)))
            .child(self.render_toast())
    }
}

impl Player {
    fn render_toast(&self) -> impl IntoElement {
        let age = self.eng.status_at.elapsed().as_secs_f32();
        let visible = age < 4.2 && !self.eng.status.trim().is_empty();
        let alpha = if age < 3.6 { 1. } else { ((4.2 - age) / 0.6).clamp(0., 1.) };
        let rise = ((age / 0.25).min(1.) * std::f32::consts::FRAC_PI_2).sin();
        div()
            .absolute()
            .bottom(px(18. + 10. * rise))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .when(visible, |d| {
                d.child(
                    div()
                        .max_w(px(620.))
                        .px(px(16.))
                        .py(px(8.))
                        .rounded_full()
                        .bg(gpui::hsla(0., 0., 0.17, 0.96))
                        .border_1()
                        .border_color(separator())
                        .shadow_lg()
                        .opacity(alpha * rise.max(0.2))
                        .text_size(px(12.5))
                        .text_color(text())
                        .truncate()
                        .child(SharedString::from(self.eng.status.clone())),
                )
            })
    }
}

/// Animated entrance: fade in while sliding up a few pixels.
pub(crate) fn fade_up<E: IntoElement + Styled + 'static>(el: E, id: impl Into<gpui::ElementId>, ms: u64, dist: f32) -> impl IntoElement {
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(ms)).with_easing(gpui::ease_out_quint()),
        move |el, d| el.opacity(d).mt(px((1. - d) * dist)),
    )
}

pub fn run(env_max_mb: Option<u64>) {
    Application::new().with_assets(Assets).run(move |cx: &mut App| {
        input::bind_keys(cx);
        let ctx = Some("Player && !TextInput");
        #[cfg(target_os = "macos")]
        let m = "cmd";
        #[cfg(not(target_os = "macos"))]
        let m = "ctrl";
        cx.bind_keys([
            KeyBinding::new("space", TogglePlay, ctx),
            KeyBinding::new("right", SeekForward, ctx),
            KeyBinding::new("left", SeekBack, ctx),
            KeyBinding::new(&format!("{m}-right"), NextTrack, Some("Player")),
            KeyBinding::new(&format!("{m}-left"), PrevTrack, Some("Player")),
            KeyBinding::new(&format!("{m}-up"), VolumeUp, Some("Player")),
            KeyBinding::new(&format!("{m}-down"), VolumeDown, Some("Player")),
            KeyBinding::new(&format!("{m}-f"), FocusSearch, Some("Player")),
            KeyBinding::new(&format!("{m}-l"), ToggleLyrics, Some("Player")),
            KeyBinding::new(&format!("{m}-u"), ToggleQueue, Some("Player")),
            KeyBinding::new(&format!("{m}-shift-f"), ToggleFullPlayer, Some("Player")),
            KeyBinding::new("escape", Dismiss, ctx),
            KeyBinding::new(&format!("{m}-q"), Quit, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("itmp".into()),
                    appears_transparent: false,
                    traffic_light_position: None,
                }),
                window_min_size: Some(size(px(860.), px(540.))),
                app_id: Some("itmp".into()),
                ..Default::default()
            },
            |window, cx| cx.new(|cx| Player::new(env_max_mb, window, cx)),
        );
        if let Err(e) = opened {
            eprintln!("itmp: could not open a window: {e}");
            cx.quit();
            return;
        }
        cx.activate(true);
    });
}
