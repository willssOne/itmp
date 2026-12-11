//! GPUI desktop front end: an Apple Music–style window over the existing playback engine.
//!
//! `crate::App` stays the engine (library, mpv, downloads, lyrics, stats, scrobbling).
//! This module only draws it and routes clicks/keys into the engine's existing methods.
//! Engine state is the source of truth: when an engine action opens a view, prompt or
//! popup (via `view`, `input_mode`, `show_*`), the GUI notices and draws it.

mod bar;
mod browse;
mod edit;
mod listens;
mod cinema;
mod glyphs;
mod input;
mod library;
mod lyrics;
mod overlays;
mod pages;
mod queue;
mod settings;
mod stats;
mod studio;
mod style;
mod thumbs;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    actions, div, prelude::*, px, size, Animation, AnimationExt as _, App, Application, Bounds,
    Context, Entity, FocusHandle, Focusable, KeyBinding, Pixels, ScrollDelta, ScrollWheelEvent,
    SharedString, Subscription, Task, TitlebarOptions, Window, WindowBounds, WindowOptions,
};

use crate::{App as Engine, ButtonAction, Focus, InputMode, View};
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
        SeekForwardLong,
        SeekBackLong,
        VolumeUp,
        VolumeDown,
        FocusSearch,
        ToggleLyrics,
        ToggleQueue,
        ToggleFullPlayer,
        Dismiss,
        GoBack,
        Quit,
        OpenPalette,
        ToggleHelp,
        OpenSettings,
        OpenStats,
        OpenStudio,
        OpenCinema,
        NavForward,
        ToggleDownloads,
        NewPlaylist,
        ImportMusic,
        FilterLibrary,
        LikeCurrent,
        ToggleMute,
        ToggleShuffle,
        CycleRepeat,
        NudgeEarlier,
        NudgeLater,
        NudgeReset,
        ResyncLyrics,
        GoToArtist,
        JumpToPlaying,
        StepAbLoop,
        ClearAbLoop,
        CycleSleep,
        CycleSort,
        PlayNextSelected,
        QueueSelected,
        DeleteSelected,
        PlaySelected,
        SelectUp,
        SelectDown,
        ExplainLyric,
        CinemaCamera,
        CinemaBackdrops,
        CinemaHud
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

    /// Same viewport probe, scrolled back to the top.
    fn reset(&mut self) {
        *self = SmoothScroll { viewport: self.viewport.clone(), ..SmoothScroll::new() };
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

    /// Glide so that the band `top..top+h` is visible.
    fn reveal(&mut self, top: f32, h: f32) {
        let vh = self.viewport.get();
        if top < self.target + 8. {
            self.target = (top - 8.).max(0.);
        } else if top + h > self.target + vh - 8. {
            self.target = (top + h - vh + 8.).min(self.max());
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

/// Which text prompt / modal the engine's `input_mode` is asking for (for change detection).
fn mode_key(m: &InputMode) -> u8 {
    match m {
        InputMode::Normal => 0,
        InputMode::Search => 1,
        InputMode::Import => 2,
        InputMode::SpotifyClientId => 3,
        InputMode::SpotifyAddUrl => 4,
        InputMode::LastFmCreds => 5,
        InputMode::ListenBrainzToken => 6,
        InputMode::NewPlaylist => 7,
        InputMode::AddToPlaylist(_) => 8,
        InputMode::SearchResults => 9,
        InputMode::LibraryFilter => 10,
        InputMode::CommandPalette => 11,
    }
}

fn is_prompt(m: &InputMode) -> bool {
    (2..=7).contains(&mode_key(m))
}

pub struct Player {
    eng: Engine,
    focus: FocusHandle,
    search: Entity<TextInput>,
    /// Text field of the modal prompts (import, new playlist, logins).
    prompt: Entity<TextInput>,
    palette_q: Entity<TextInput>,
    filter_q: Entity<TextInput>,
    /// Bumped to replay the entrance animation of views/panels/modals.
    view_epoch: usize,
    panel_epoch: usize,
    modal_epoch: usize,
    full_player: bool,
    full_epoch: usize,
    last_view: View,
    last_panel: Panel,
    last_mode: u8,
    /// Row highlight only after the user picks a row (the engine always has one selected).
    row_picked: bool,
    list: SmoothScroll,
    /// Measured height of free-form pages (artist, stats, settings...) for `list`.
    page_h: Rc<Cell<f32>>,
    queue_scroll: SmoothScroll,
    lyr: lyrics::LyricsAnim,
    full_lyr: lyrics::LyricsAnim,
    /// Seek bar being dragged (0..1).
    seek_drag: Option<f32>,
    seek_bounds: Rc<Cell<Bounds<Pixels>>>,
    full_seek_bounds: Rc<Cell<Bounds<Pixels>>>,
    vol_drag: bool,
    vol_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// EQ band being dragged, and each band's slider bounds.
    eq_drag: Option<usize>,
    eq_bounds: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    ctx_menu: Option<overlays::CtxMenu>,
    popover: Option<overlays::Popover>,
    /// Song to add to the playlist being created from a song's menu.
    popover_pending_file: Option<String>,
    cinema: cinema::Surface,
    edit: edit::EditFx,
    /// Lyric lines with a Genius annotation: (lyrics file, annotations loaded, per line).
    genius_marks: Option<(String, bool, Vec<bool>)>,
    genius_requested: std::collections::HashSet<String>,
    queue_drop_at: Option<Instant>,
    /// App page shown instead of the engine's view (Home, Albums, an album...).
    page: browse::Page,
    back: Vec<browse::NavState>,
    fwd: Vec<browse::NavState>,
    index: browse::LibIndex,
    listens: listens::Listens,
    /// Albums page sort: 0 recently added, 1 title, 2 artist.
    album_sort: u8,
    /// Sidebar selection pill: animated (y, h) and each item's measured (y, h).
    pill: (f32, f32),
    pill_target: Rc<RefCell<std::collections::HashMap<&'static str, (f32, f32)>>>,
    side_top: Rc<Cell<f32>>,
    /// When the play state / like last changed (button pop animations).
    play_pop: Option<Instant>,
    like_pop: Option<(String, Instant)>,
    /// When the artwork last changed (crossfade).
    art_changed: (Option<String>, Instant),
    /// When `view_epoch` last changed (list entrance cascade).
    view_epoch_at: Instant,
    /// `PEAR_TEST="play;wait;albums;..."`: scripted steps for headless screenshots.
    test_steps: std::collections::VecDeque<String>,
    test_next: Instant,
    /// Seek to apply once a resumed song has loaded.
    pending_seek: Option<(String, f64)>,
    session_saved: Instant,
    /// Animated hover state per element key: (hovered, since).
    hover_anim: std::collections::HashMap<SharedString, (bool, Instant)>,
    /// Bumps on every track change (now-playing text / art transitions).
    track_epoch: usize,
    /// Full-player artwork size (eases between playing and paused).
    art_scale: f32,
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
        let prompt = cx.new(|cx| TextInput::new("", cx));
        let palette_q = cx.new(|cx| TextInput::new("Search actions, views, effects, themes…", cx));
        let filter_q = cx.new(|cx| TextInput::new("Filter", cx));
        let mut subs = Vec::new();
        subs.push(cx.subscribe_in(&search, window, |this, input, ev: &InputEvent, window, cx| match ev {
            InputEvent::Submit(q) => this.run_search(q.clone(), cx),
            InputEvent::Cancel => {
                input.update(cx, |i, cx| i.set_text("", cx));
                window.focus(&this.focus);
            }
            _ => {}
        }));
        subs.push(cx.subscribe_in(&prompt, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Submit(text) => {
                this.submit_prompt(text.clone(), cx);
                window.focus(&this.focus);
            }
            InputEvent::Cancel => {
                this.close_modal(cx);
                window.focus(&this.focus);
            }
            _ => {}
        }));
        subs.push(cx.subscribe_in(&palette_q, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Changed(q) => {
                this.eng.input_buf = q.clone();
                this.eng.palette_state.select(Some(0));
                cx.notify();
            }
            InputEvent::Up => this.palette_move(-1, cx),
            InputEvent::Down => this.palette_move(1, cx),
            InputEvent::Submit(_) => {
                let sel = this.eng.palette_state.selected().unwrap_or(0);
                window.focus(&this.focus);
                this.palette_run(sel, cx);
            }
            InputEvent::Cancel => {
                this.close_modal(cx);
                window.focus(&this.focus);
            }
        }));
        subs.push(cx.subscribe_in(&filter_q, window, |this, input, ev: &InputEvent, window, cx| match ev {
            InputEvent::Changed(q) => {
                this.eng.library_filter = q.clone();
                this.eng.rebuild_track_list();
                this.list.target = 0.;
                cx.notify();
            }
            InputEvent::Submit(_) => {
                this.eng.input_mode = InputMode::Normal;
                if !this.eng.track_list.is_empty() {
                    this.play_row(0, cx);
                }
                window.focus(&this.focus);
            }
            InputEvent::Cancel => {
                input.update(cx, |i, cx| i.set_text("", cx));
                this.eng.trigger_button(ButtonAction::ClearLibraryFilter);
                window.focus(&this.focus);
                cx.notify();
            }
            InputEvent::Down => window.focus(&this.focus),
            InputEvent::Up => {}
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
        let last_view = eng.view.clone();
        let eng_dir = eng.dir.clone();
        let mut p = Self {
            eng,
            focus,
            search,
            prompt,
            palette_q,
            filter_q,
            view_epoch: 0,
            panel_epoch: 0,
            modal_epoch: 0,
            full_player: false,
            full_epoch: 0,
            last_view,
            last_panel: Panel::Lyrics,
            last_mode: 0,
            row_picked: false,
            list: SmoothScroll::new(),
            page_h: Rc::new(Cell::new(0.)),
            queue_scroll: SmoothScroll::new(),
            lyr: lyrics::LyricsAnim::new(),
            full_lyr: lyrics::LyricsAnim::new(),
            seek_drag: None,
            seek_bounds: Rc::new(Cell::new(Bounds::default())),
            full_seek_bounds: Rc::new(Cell::new(Bounds::default())),
            vol_drag: false,
            vol_bounds: Rc::new(Cell::new(Bounds::default())),
            eq_drag: None,
            eq_bounds: Rc::new(RefCell::new(vec![Bounds::default(); crate::eq::BANDS])),
            ctx_menu: None,
            popover: None,
            popover_pending_file: None,
            cinema: cinema::Surface::new(),
            edit: edit::EditFx::new(),
            genius_marks: None,
            genius_requested: Default::default(),
            queue_drop_at: None,
            page: browse::Page::Home,
            back: Vec::new(),
            fwd: Vec::new(),
            index: browse::LibIndex::default(),
            listens: listens::Listens::new(&eng_dir),
            album_sort: 0,
            pill: (-1., 0.),
            pill_target: Default::default(),
            side_top: Rc::new(Cell::new(0.)),
            play_pop: None,
            like_pop: None,
            art_changed: (None, now),
            view_epoch_at: now,
            art_scale: 400.,
            hover_anim: Default::default(),
            track_epoch: 0,
            pending_seek: None,
            session_saved: now,
            test_steps: std::env::var("PEAR_TEST").map(|v| v.split(';').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()).unwrap_or_default(),
            test_next: now + Duration::from_millis(1500),
            thumbs: thumbs::Thumbs::default(),
            last_frame: now,
            started: now,
            _poll: poll,
            _subs: subs,
        };
        p.last_panel = p.panel();
        p
    }

    fn is_playing(&self) -> bool {
        self.eng.pb.active && !self.eng.pb.paused
    }

    fn elapsed(&self) -> f32 {
        self.started.elapsed().as_secs_f32()
    }

    fn panel(&self) -> Panel {
        if self.eng.show_queue_pane {
            Panel::Queue
        } else if self.eng.show_lyrics_pane {
            Panel::Lyrics
        } else {
            Panel::None
        }
    }

    // ----- navigation -------------------------------------------------------

    fn go(&mut self, view: View, cx: &mut Context<Self>) {
        if self.page != browse::Page::Engine || self.eng.view != view {
            let here = self.nav_state();
            if self.back.last() != Some(&here) {
                self.back.push(here);
            }
            self.fwd.clear();
        }
        let changed = self.page != browse::Page::Engine;
        self.page = browse::Page::Engine;
        self.eng.view = view.clone();
        self.last_view = view;
        if changed {
            self.page_changed();
        }
        self.eng.focus = Focus::Main;
        self.eng.input_mode = InputMode::Normal;
        self.eng.rebuild_track_list();
        self.full_player = false;
        self.ctx_menu = None;
        cx.notify();
    }

    /// Runs an engine button action, closing transient menus first.
    fn act(&mut self, a: ButtonAction, cx: &mut Context<Self>) {
        self.ctx_menu = None;
        self.popover = None;
        self.eng.trigger_button(a);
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
            self.view_epoch_at = Instant::now();
            self.list.reset();
        }
        self.full_player = false;
        cx.notify();
    }

    fn set_panel(&mut self, p: Panel, cx: &mut Context<Self>) {
        let next = if self.panel() == p { Panel::None } else { p };
        self.eng.show_lyrics_pane = next == Panel::Lyrics;
        self.eng.show_queue_pane = next == Panel::Queue;
        cx.notify();
    }

    fn close_modal(&mut self, cx: &mut Context<Self>) {
        self.eng.input_mode = InputMode::Normal;
        self.eng.input_buf.clear();
        cx.notify();
    }

    /// Enter in one of the modal prompts: same handling as the terminal UI's Enter key.
    fn submit_prompt(&mut self, text: String, cx: &mut Context<Self>) {
        let mode = std::mem::replace(&mut self.eng.input_mode, InputMode::Normal);
        let raw = text.trim().to_string();
        self.eng.input_buf.clear();
        if !raw.is_empty() {
            match mode {
                InputMode::Import => self.eng.start_smart_import(raw),
                InputMode::SpotifyClientId => self.eng.start_spotify_login(raw),
                InputMode::SpotifyAddUrl => self.eng.start_spotify_add_public_url(raw),
                InputMode::LastFmCreds => self.eng.start_lastfm_login(raw),
                InputMode::ListenBrainzToken => self.eng.start_listenbrainz_login(raw),
                InputMode::NewPlaylist => {
                    if self.eng.create_playlist(&raw) {
                        // "New Playlist…" from a song's menu also adds that song.
                        if let Some(f) = self.popover_pending_file.take() {
                            let ix = self.eng.lib.playlists.len() - 1;
                            self.eng.add_file_to_playlist(ix, &f);
                        }
                    }
                }
                _ => {}
            }
        }
        self.popover_pending_file = None;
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
            if liked {
                self.like_pop = Some((fname.to_string(), Instant::now()));
            }
            self.eng.rebuild_track_list();
            self.eng.set_notice(format!("{}: {title}", if liked { "Loved" } else { "Removed from Loved" }));
        }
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

    fn seek_by(&mut self, d: f64, cx: &mut Context<Self>) {
        let t = self.eng.smooth_pos + d;
        self.seek_to(t);
        cx.notify();
    }

    /// Selected song of a library list (Songs, Loved, a playlist).
    fn selected_file(&self) -> Option<String> {
        if !matches!(self.eng.view, View::AllTracks | View::Liked | View::Playlist(_) | View::Queue) {
            return None;
        }
        self.eng.track_state.selected().and_then(|i| self.eng.track_list.get(i).cloned())
    }

    fn open_full_player(&mut self, open: bool, cx: &mut Context<Self>) {
        if open && self.eng.player.current_file.is_none() {
            return;
        }
        self.popover = None;
        self.ctx_menu = None;
        if open != self.full_player {
            self.full_player = open;
            self.full_epoch += 1;
            self.full_lyr = lyrics::LyricsAnim::new();
        }
        cx.notify();
    }

    /// Esc: close the top-most thing that is open, else step back a page.
    fn dismiss(&mut self, cx: &mut Context<Self>) -> bool {
        if self.ctx_menu.take().is_some() || self.popover.take().is_some() {
        } else if self.eng.show_help {
            self.eng.show_help = false;
        } else if self.eng.genius_popup.is_some() {
            self.eng.genius_popup = None;
        } else if self.eng.show_downloads_menu {
            self.eng.show_downloads_menu = false;
        } else if self.eng.show_hyper_info {
            self.eng.show_hyper_info = false;
        } else if !matches!(self.eng.input_mode, InputMode::Normal | InputMode::SearchResults | InputMode::Search) {
            self.close_modal(cx);
        } else if self.full_player {
            self.open_full_player(false, cx);
        } else if matches!(self.eng.view, View::Cinema) {
            self.eng.trigger_button(ButtonAction::Home);
        } else {
            return false;
        }
        cx.notify();
        true
    }

    /// 0..1 eased hover progress for an animated hover (tiles, cards).
    pub(super) fn hover_t(&self, key: &str) -> f32 {
        let Some((on, at)) = self.hover_anim.get(key) else { return 0. };
        if reduced_motion() {
            return if *on { 1. } else { 0. };
        }
        let x = (at.elapsed().as_secs_f32() / if *on { 0.2 } else { 0.28 }).min(1.);
        let e = 1. - (1. - x).powi(3);
        if *on { e } else { 1. - e }
    }

    pub(super) fn set_hover(&mut self, key: SharedString, on: bool) {
        let cur = self.hover_t(&key);
        // Start the new direction from where the old one was (no jumps on quick in/out).
        let frac = if on { cur } else { 1. - cur };
        let back = Duration::from_secs_f32(frac.clamp(0., 1.) * if on { 0.2 } else { 0.28 });
        self.hover_anim.insert(key, (on, Instant::now() - back));
        if self.hover_anim.len() > 256 {
            self.hover_anim.retain(|_, (on, at)| *on || at.elapsed() < Duration::from_secs(1));
        }
    }

    fn run_test_step(&mut self, cx: &mut Context<Self>) {
        use browse::Page;
        let Some(step) = self.test_steps.pop_front() else { return };
        self.test_next = Instant::now() + Duration::from_millis(1200);
        let (cmd, arg) = step.split_once(':').unwrap_or((step.as_str(), ""));
        match cmd {
            "wait" => self.test_next = Instant::now() + Duration::from_millis(arg.parse().unwrap_or(2000)),
            "play" => {
                let f = if arg.is_empty() {
                    self.eng.track_list.first().cloned()
                } else {
                    self.eng.lib.entries.values().find(|e| e.title.to_lowercase().contains(&arg.to_lowercase())).map(|e| e.filename.clone())
                };
                if let Some(f) = f {
                    self.eng.play_filename(&f, true);
                }
            }
            "seek" => self.seek_to(arg.parse().unwrap_or(30.)),
            "pause" => self.act(ButtonAction::PlayPause, cx),
            "home" => self.open_page(Page::Home, cx),
            "albums" => self.open_page(Page::Albums, cx),
            "artists" => self.open_page(Page::Artists, cx),
            "recent" => self.open_page(Page::RecentlyAdded, cx),
            "dups" => self.open_page(Page::Duplicates, cx),
            "hover" => self.set_hover(SharedString::from(arg.to_string()), true),
            "import" => self.eng.start_smart_import(arg.to_string()),
            "reduce" => {
                let on = arg == "on";
                self.eng.edit(|lib| lib.ui.reduced_motion = on);
            }
            "album" => {
                self.index.refresh(&self.eng);
                if let Some(k) = self.index.albums.iter().max_by_key(|a| a.files.len()).map(|a| a.key.clone()) {
                    self.open_page(Page::Album(k), cx);
                }
            }
            "artist" => {
                self.index.refresh(&self.eng);
                if let Some(n) = self.index.artists.iter().max_by_key(|a| a.files.len()).map(|a| a.name.clone()) {
                    self.open_page(Page::Artist(n), cx);
                }
            }
            "songs" => self.go(View::AllTracks, cx),
            "full" => self.open_full_player(true, cx),
            "unfull" => self.open_full_player(false, cx),
            "cinema" => self.act(ButtonAction::OpenCinema, cx),
            "settings" => self.act(ButtonAction::Settings, cx),
            "effects" => self.act(ButtonAction::SettingsTab(crate::SettingsTab::Effects), cx),
            "lyrics" => self.set_panel(Panel::Lyrics, cx),
            "queue" => self.set_panel(Panel::Queue, cx),
            "menu" => {
                if let Some(f) = self.eng.track_list.get(2).cloned() {
                    self.open_ctx_menu(f, gpui::point(px(700.), px(300.)), cx);
                }
            }
            "more" => self.open_popover(overlays::PopKind::More, gpui::point(px(1300.), px(60.)), cx),
            "back" => self.nav_back(cx),
            "quit" => cx.quit(),
            _ => {}
        }
        cx.notify();
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        if !self.eng.library_filter.is_empty()
            && matches!(self.eng.view, View::AllTracks | View::Liked | View::Playlist(_))
        {
            self.filter_q.update(cx, |i, cx| i.set_text("", cx));
            self.eng.trigger_button(ButtonAction::ClearLibraryFilter);
        } else if !self.back.is_empty() {
            self.nav_back(cx);
            return;
        } else if matches!(self.eng.view, View::Album) {
            self.eng.trigger_button(ButtonAction::AlbumBack);
        } else if matches!(self.eng.view, View::Settings) && self.eng.spotify_open_col.is_some() {
            self.eng.spotify_open_col = None;
            self.eng.spotify_tracks.clear();
        } else if matches!(
            self.eng.view,
            View::Stats | View::Artist | View::Visualizer | View::Cinema | View::Settings | View::Search | View::Queue
        ) {
            self.eng.trigger_button(ButtonAction::Home);
        }
        cx.notify();
    }

    // ----- per-frame engine tick + animation ---------------------------------

    /// Runs the engine and advances animations. Returns true while something is moving.
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        self.eng.poll_worker();
        self.eng.tick_playback();
        self.thumbs.pump(&self.eng, cx);
        if self.listens.pump() {
            cx.notify();
        }
        self.listens.enabled = !self.eng.lib.ui.hide_listen_counts;
        if self.art_changed.0 != self.eng.player.current_file {
            self.art_changed = (self.eng.player.current_file.clone(), now);
            self.track_epoch += 1;
        }
        self.sync_with_engine(window, cx);
        self.apply_theme();
        if let Some((f, at)) = self.pending_seek.clone() {
            if self.eng.player.current_file.as_deref() != Some(f.as_str()) {
                self.pending_seek = None;
            } else if self.eng.pb.active && self.eng.pb.dur > 0. {
                self.pending_seek = None;
                self.seek_to(at.min(self.eng.pb.dur - 1.));
            }
        }
        if now.duration_since(self.session_saved) > Duration::from_secs(10) {
            self.session_saved = now;
            if let Some(snap) = self.eng.session_snapshot() {
                let old = self.eng.lib.ui.session.clone();
                let moved = old.as_ref().is_none_or(|o| o.file != snap.file || o.queue != snap.queue || (o.pos - snap.pos).abs() > 8.);
                if moved {
                    self.eng.edit(|lib| lib.ui.session = Some(snap));
                }
            }
        }
        if !self.test_steps.is_empty() && now >= self.test_next {
            self.run_test_step(cx);
        }

        let mut moving = self.list.step(dt);
        moving |= self.queue_scroll.step(dt);
        let pos = self.eng.lyric_position();
        moving |= self.lyr.step(dt, &self.eng, pos);
        if self.full_player {
            moving |= self.full_lyr.step(dt, &self.eng, pos);
        }
        moving |= self.step_pill(dt);
        moving |= self.hover_anim.values().any(|(_, at)| at.elapsed() < Duration::from_millis(320));
        let art_target = if self.is_playing() || !self.eng.pb.active { 400. } else { 352. };
        self.art_scale += (art_target - self.art_scale) * if reduced_motion() { 1. } else { ease_k(dt, 9.) };
        moving |= self.full_player && (self.art_scale - art_target).abs() > 0.5;
        moving |= self.art_changed.1.elapsed() < Duration::from_millis(700);
        moving |= self.play_pop.is_some_and(|t| t.elapsed() < Duration::from_millis(500));
        moving |= self.like_pop.as_ref().is_some_and(|(_, t)| t.elapsed() < Duration::from_millis(600));
        let toast = self.eng.status_at.elapsed() < Duration::from_millis(4200) && !self.eng.status.is_empty();
        let live_view = matches!(self.eng.view, View::Visualizer | View::Cinema);
        moving
            || self.is_playing()
            || toast
            || self.eng.busy
            || self.eng.active_job.is_some()
            || self.seek_drag.is_some()
            || self.eq_drag.is_some()
            || live_view
            || self.eng.artist_loading_name.is_some()
            || self.eng.album_loading_name.is_some()
    }

    /// Reacts to engine-side changes of view, panel and prompt mode.
    fn sync_with_engine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.eng.view != self.last_view {
            let prev = browse::NavState { page: self.page.clone(), view: self.last_view.clone() };
            if self.back.last() != Some(&prev) {
                self.back.push(prev);
                self.fwd.clear();
            }
            self.page = browse::Page::Engine;
            self.last_view = self.eng.view.clone();
            self.view_epoch += 1;
            self.view_epoch_at = Instant::now();
            self.row_picked = false;
            self.list.reset();
            self.ctx_menu = None;
            if !matches!(self.eng.view, View::Cinema) {
                self.cinema.reset();
            }
        }
        let panel = self.panel();
        if panel != self.last_panel {
            self.last_panel = panel;
            self.panel_epoch += 1;
        }
        let key = mode_key(&self.eng.input_mode);
        if key != self.last_mode {
            self.last_mode = key;
            self.modal_epoch += 1;
            self.ctx_menu = None;
            if is_prompt(&self.eng.input_mode) {
                let buf = self.eng.input_buf.clone();
                self.prompt.update(cx, |i, cx| i.set_text(buf, cx));
                window.focus(&self.prompt.focus_handle(cx));
            } else {
                match self.eng.input_mode {
                    InputMode::CommandPalette => {
                        self.eng.input_buf.clear();
                        self.palette_q.update(cx, |i, cx| i.set_text("", cx));
                        window.focus(&self.palette_q.focus_handle(cx));
                    }
                    InputMode::Search => {
                        // The engine's "search" button: use the sidebar field instead.
                        self.eng.input_mode = InputMode::Normal;
                        self.last_mode = 0;
                        self.full_player = false;
                        window.focus(&self.search.focus_handle(cx));
                    }
                    InputMode::LibraryFilter => {
                        let f = self.eng.library_filter.clone();
                        self.filter_q.update(cx, |i, cx| i.set_text(f, cx));
                        window.focus(&self.filter_q.focus_handle(cx));
                    }
                    InputMode::Normal => {
                        if !self.search.focus_handle(cx).is_focused(window)
                            && !self.filter_q.focus_handle(cx).is_focused(window)
                        {
                            window.focus(&self.focus);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// The accent follows the theme preset, the "Monochrome" look, or the cover tint effect.
    fn apply_theme(&self) {
        let fx = &self.eng.lib.effects;
        let accent = if fx.mono_studio {
            0xd8d8dc
        } else if fx.album_tint {
            self.eng.cover_accent.and_then(tui_color).map(lift_accent).unwrap_or(0xfa2d48)
        } else if self.eng.lib.theme_preset != crate::theme::ThemePreset::Auto {
            tui_color(self.eng.theme.accent).map(lift_accent).unwrap_or(0xfa2d48)
        } else {
            0xfa2d48
        };
        set_accent(accent);
        set_reduced_motion(self.eng.lib.ui.reduced_motion);
    }

    fn palette_move(&mut self, d: isize, cx: &mut Context<Self>) {
        let n = overlays::palette_items(self).len();
        if n > 0 {
            let cur = self.eng.palette_state.selected().unwrap_or(0) as isize;
            self.eng.palette_state.select(Some(((cur + d).rem_euclid(n as isize)) as usize));
        }
        cx.notify();
    }

    fn palette_run(&mut self, ix: usize, cx: &mut Context<Self>) {
        let items = overlays::palette_items(self);
        self.eng.input_mode = InputMode::Normal;
        self.eng.input_buf.clear();
        if let Some(item) = items.into_iter().nth(ix) {
            self.run_palette_act(item.act, cx);
        }
        cx.notify();
    }
}

/// Theme accents can be dark; keep them bright enough to read on the dark UI.
fn lift_accent(c: u32) -> u32 {
    let h: gpui::Hsla = gpui::rgb(c).into();
    let l = h.l.clamp(0.52, 0.72);
    let s = h.s.max(0.45);
    let rgba = gpui::hsla(h.h, s, l, 1.).to_rgb();
    let to = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
    (to(rgba.r) << 16) | (to(rgba.g) << 8) | to(rgba.b)
}

impl Focusable for Player {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Player {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.tick(window, cx) {
            window.request_animation_frame();
        }

        let cinema = matches!(self.eng.view, View::Cinema);
        let body = if cinema {
            div().flex().flex_1().min_h_0().child(self.render_cinema(window, cx))
        } else {
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(self.render_sidebar(window, cx))
                .child(self.render_main(window, cx))
                .when(self.panel() != Panel::None && !matches!(self.eng.view, View::Queue), |d| {
                    d.child(self.render_panel(cx))
                })
        };

        let root = div()
            .id("root")
            .key_context("Player")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &TogglePlay, _, cx| this.act(ButtonAction::PlayPause, cx)))
            .on_action(cx.listener(|this, _: &NextTrack, _, cx| this.act(ButtonAction::Next, cx)))
            .on_action(cx.listener(|this, _: &PrevTrack, _, cx| this.act(ButtonAction::Prev, cx)))
            .on_action(cx.listener(|this, _: &SeekForward, _, cx| this.seek_by(5., cx)))
            .on_action(cx.listener(|this, _: &SeekBack, _, cx| this.seek_by(-5., cx)))
            .on_action(cx.listener(|this, _: &SeekForwardLong, _, cx| this.seek_by(15., cx)))
            .on_action(cx.listener(|this, _: &SeekBackLong, _, cx| this.seek_by(-15., cx)))
            .on_action(cx.listener(|this, _: &VolumeUp, _, cx| this.act(ButtonAction::VolUp, cx)))
            .on_action(cx.listener(|this, _: &VolumeDown, _, cx| this.act(ButtonAction::VolDown, cx)))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.full_player = false;
                if matches!(this.eng.view, View::Cinema) {
                    this.eng.trigger_button(ButtonAction::Home);
                }
                window.focus(&this.search.focus_handle(cx));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleLyrics, _, cx| this.set_panel(Panel::Lyrics, cx)))
            .on_action(cx.listener(|this, _: &ToggleQueue, _, cx| this.set_panel(Panel::Queue, cx)))
            .on_action(cx.listener(|this, _: &ToggleFullPlayer, _, cx| {
                let open = !this.full_player;
                this.open_full_player(open, cx)
            }))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
                this.dismiss(cx);
                window.focus(&this.focus);
            }))
            .on_action(cx.listener(|this, _: &GoBack, _, cx| {
                if !this.dismiss(cx) {
                    this.go_back(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenPalette, _, cx| {
                if matches!(this.eng.input_mode, InputMode::CommandPalette) {
                    this.close_modal(cx);
                } else {
                    this.act(ButtonAction::OpenCommandPalette, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleHelp, _, cx| this.act(ButtonAction::ToggleHelp, cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| this.act(ButtonAction::Settings, cx)))
            .on_action(cx.listener(|this, _: &OpenStats, _, cx| this.act(ButtonAction::OpenStats, cx)))
            .on_action(cx.listener(|this, _: &OpenStudio, _, cx| this.act(ButtonAction::OpenVisualizer, cx)))
            .on_action(cx.listener(|this, _: &OpenCinema, _, cx| {
                if matches!(this.eng.view, View::Cinema) {
                    this.act(ButtonAction::Home, cx)
                } else {
                    this.full_player = false;
                    this.act(ButtonAction::OpenCinema, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleDownloads, _, cx| this.act(ButtonAction::ToggleDownloads, cx)))
            .on_action(cx.listener(|this, _: &NewPlaylist, _, cx| this.new_playlist(None, cx)))
            .on_action(cx.listener(|this, _: &ImportMusic, _, cx| this.act(ButtonAction::Import, cx)))
            .on_action(cx.listener(|this, _: &FilterLibrary, _, cx| this.act(ButtonAction::StartLibraryFilter, cx)))
            .on_action(cx.listener(|this, _: &LikeCurrent, _, cx| this.act(ButtonAction::Like, cx)))
            .on_action(cx.listener(|this, _: &ToggleMute, _, cx| this.act(ButtonAction::ToggleMute, cx)))
            .on_action(cx.listener(|this, _: &ToggleShuffle, _, cx| this.act(ButtonAction::Shuffle, cx)))
            .on_action(cx.listener(|this, _: &CycleRepeat, _, cx| this.act(ButtonAction::Repeat, cx)))
            .on_action(cx.listener(|this, _: &NudgeEarlier, _, cx| {
                this.eng.adjust_lrc_offset(Some(-50));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NudgeLater, _, cx| {
                this.eng.adjust_lrc_offset(Some(50));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NudgeReset, _, cx| {
                this.eng.adjust_lrc_offset(None);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ResyncLyrics, _, cx| {
                this.eng.resync_lyrics();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &GoToArtist, _, cx| {
                if this.page == browse::Page::Engine && matches!(this.eng.view, View::AllTracks | View::Liked | View::Playlist(_)) {
                    let sel = this.eng.track_state.selected().and_then(|i| this.eng.track_list.get(i).cloned());
                    if let Some(a) = sel.and_then(|f| this.eng.lib.entries.get(&f).map(|e| e.artist.clone())) {
                        let first = browse::split_artists(&a).into_iter().find(|(_, l)| *l).map(|(n, _)| n).unwrap_or(a);
                        this.goto_artist(&first, cx);
                        return;
                    }
                }
                this.eng.open_selected_or_playing_artist();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NavForward, _, cx| this.nav_forward(cx)))
            .on_mouse_down(gpui::MouseButton::Navigate(gpui::NavigationDirection::Back), cx.listener(|this, _, _, cx| this.nav_back(cx)))
            .on_mouse_down(gpui::MouseButton::Navigate(gpui::NavigationDirection::Forward), cx.listener(|this, _, _, cx| this.nav_forward(cx)))
            .on_action(cx.listener(|this, _: &JumpToPlaying, _, cx| this.jump_to_playing(cx)))
            .on_action(cx.listener(|this, _: &StepAbLoop, _, cx| this.act(ButtonAction::StepAbLoop, cx)))
            .on_action(cx.listener(|this, _: &ClearAbLoop, _, cx| this.act(ButtonAction::ClearAbLoop, cx)))
            .on_action(cx.listener(|this, _: &CycleSleep, _, cx| this.act(ButtonAction::CycleSleepTimer, cx)))
            .on_action(cx.listener(|this, _: &CycleSort, _, cx| this.act(ButtonAction::CycleSort, cx)))
            .on_action(cx.listener(|this, _: &PlayNextSelected, _, cx| {
                if let Some(f) = this.selected_file() {
                    this.eng.enqueue(&f, true);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &QueueSelected, _, cx| {
                if let Some(f) = this.selected_file() {
                    this.eng.enqueue(&f, false);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &DeleteSelected, _, cx| {
                if let Some(f) = this.selected_file() {
                    match this.eng.view {
                        View::Playlist(i) => this.eng.remove_file_from_playlist(i, &f),
                        _ => this.eng.delete_track_by_filename(&f),
                    }
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &PlaySelected, _, cx| this.activate_selection(cx)))
            .on_action(cx.listener(|this, _: &SelectUp, _, cx| this.move_selection(-1, cx)))
            .on_action(cx.listener(|this, _: &SelectDown, _, cx| this.move_selection(1, cx)))
            .on_action(cx.listener(|this, _: &ExplainLyric, _, cx| {
                let pos = this.eng.lyric_position();
                if let Some(idx) = this.eng.lrc_lines.iter().rposition(|l| l.time_sec <= pos) {
                    this.eng.open_genius_for_lyric(idx);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CinemaCamera, _, cx| {
                if matches!(this.eng.view, View::Cinema) {
                    this.act(ButtonAction::CycleCinemaStyle, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &CinemaBackdrops, _, cx| {
                if matches!(this.eng.view, View::Cinema) {
                    this.act(ButtonAction::ToggleEditBackdrops, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &CinemaHud, _, cx| {
                if matches!(this.eng.view, View::Cinema) {
                    this.act(ButtonAction::ToggleCinemaHud, cx)
                }
            }))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, window, cx| {
                // Clicking anywhere outside a text field returns keys to the player and closes menus.
                let in_field = this.search.focus_handle(cx).is_focused(window)
                    || this.filter_q.focus_handle(cx).is_focused(window);
                if !in_field {
                    window.focus(&this.focus);
                }
                if this.ctx_menu.take().is_some() | this.popover.take().is_some() {
                    cx.notify();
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
            .when(self.full_player, |d| d.child(self.render_full_player(cx)));

        root.child(self.render_overlays(window, cx)).child(self.render_toast())
    }
}

impl Player {
    fn new_playlist(&mut self, add_file: Option<String>, cx: &mut Context<Self>) {
        self.ctx_menu = None;
        self.popover_pending_file = add_file;
        self.eng.input_buf.clear();
        self.eng.input_mode = InputMode::NewPlaylist;
        cx.notify();
    }

    fn jump_to_playing(&mut self, cx: &mut Context<Self>) {
        self.eng.trigger_button(ButtonAction::JumpToPlaying);
        if let Some(i) = self.eng.track_state.selected() {
            self.row_picked = true;
            self.list.reveal(library::row_top(i), library::ROW_H);
        }
        cx.notify();
    }

    fn move_selection(&mut self, d: isize, cx: &mut Context<Self>) {
        self.eng.move_cursor(d);
        self.row_picked = true;
        if matches!(self.eng.view, View::AllTracks | View::Liked | View::Playlist(_)) {
            if let Some(i) = self.eng.track_state.selected() {
                self.list.reveal(library::row_top(i), library::ROW_H);
            }
        }
        cx.notify();
    }

    fn activate_selection(&mut self, cx: &mut Context<Self>) {
        match self.eng.view {
            View::AllTracks | View::Liked | View::Playlist(_) => {
                if let Some(i) = self.eng.track_state.selected() {
                    self.play_row(i, cx);
                }
            }
            _ => {}
        }
    }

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
    let dist = slide(dist);
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(anim_ms(ms))).with_easing(gpui::ease_out_quint()),
        move |el, d| el.opacity(d).mt(px((1. - d) * dist)),
    )
}

/// Like `fade_up`, but starts after `delay_ms` (staggered list entrances).
pub(crate) fn fade_up_delayed<E: IntoElement + Styled + 'static>(
    el: E,
    id: impl Into<gpui::ElementId>,
    ms: u64,
    delay_ms: u64,
    dist: f32,
) -> impl IntoElement {
    let (ms, delay_ms, dist) = if reduced_motion() { (anim_ms(ms), 0, 0.) } else { (ms, delay_ms, dist) };
    let total = (ms + delay_ms).max(1);
    let lead = delay_ms as f32 / total as f32;
    let ease = gpui::ease_out_quint();
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(total)).with_easing(move |t| ease(((t - lead) / (1. - lead).max(1e-3)).clamp(0., 1.))),
        move |el, d| el.opacity(d).mt(px((1. - d) * dist)),
    )
}

/// Animated pop-in for sheets and menus: fade while dropping in a few pixels.
pub(crate) fn pop_in<E: IntoElement + Styled + 'static>(el: E, id: impl Into<gpui::ElementId>, ms: u64) -> impl IntoElement {
    let dist = slide(8.);
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(anim_ms(ms))).with_easing(ease_out_back),
        move |el, d| el.opacity(d.min(1.)).mt(px((1. - d) * dist)),
    )
}

pub fn run(env_max_mb: Option<u64>) {
    Application::new().with_assets(Assets).run(move |cx: &mut App| {
        // Cinema "Edit" typefaces (bundled, OFL).
        let _ = cx.text_system().add_fonts(vec![
            std::borrow::Cow::Borrowed(glyphs::POPPINS_XB),
            std::borrow::Cow::Borrowed(glyphs::SERIF_ITALIC),
        ]);
        input::bind_keys(cx);
        let keys = Some("Player && !TextInput");
        let player = Some("Player");
        #[cfg(target_os = "macos")]
        let m = "cmd";
        #[cfg(not(target_os = "macos"))]
        let m = "ctrl";
        let k = |s: &str| format!("{m}-{s}");
        cx.bind_keys([
            KeyBinding::new("space", TogglePlay, keys),
            KeyBinding::new("right", SeekForward, keys),
            KeyBinding::new("left", SeekBack, keys),
            KeyBinding::new("shift-right", SeekForwardLong, keys),
            KeyBinding::new("shift-left", SeekBackLong, keys),
            KeyBinding::new(&k("right"), NextTrack, player),
            KeyBinding::new(&k("left"), PrevTrack, player),
            KeyBinding::new(&k("up"), VolumeUp, player),
            KeyBinding::new(&k("down"), VolumeDown, player),
            KeyBinding::new(&k("f"), FocusSearch, player),
            KeyBinding::new(&k("l"), ToggleLyrics, player),
            KeyBinding::new(&k("u"), ToggleQueue, player),
            KeyBinding::new(&k("shift-f"), ToggleFullPlayer, player),
            KeyBinding::new(&k("k"), OpenPalette, player),
            KeyBinding::new(&k("p"), OpenPalette, player),
            KeyBinding::new("f1", ToggleHelp, player),
            KeyBinding::new(&k(","), OpenSettings, player),
            KeyBinding::new(&k("i"), OpenStats, player),
            KeyBinding::new(&k("e"), OpenStudio, player),
            KeyBinding::new(&k("shift-c"), OpenCinema, player),
            KeyBinding::new(&k("j"), ToggleDownloads, player),
            KeyBinding::new(&k("n"), NewPlaylist, player),
            KeyBinding::new(&k("o"), ImportMusic, player),
            KeyBinding::new("escape", Dismiss, keys),
            KeyBinding::new("backspace", GoBack, keys),
            KeyBinding::new(&k("["), GoBack, player),
            KeyBinding::new(&k("]"), NavForward, player),
            KeyBinding::new("alt-left", GoBack, player),
            KeyBinding::new("alt-right", NavForward, player),
            KeyBinding::new("/", FilterLibrary, keys),
            KeyBinding::new("l", LikeCurrent, keys),
            KeyBinding::new("m", ToggleMute, keys),
            KeyBinding::new("z", ToggleShuffle, keys),
            KeyBinding::new("r", CycleRepeat, keys),
            KeyBinding::new("[", NudgeEarlier, keys),
            KeyBinding::new("]", NudgeLater, keys),
            KeyBinding::new("\\", NudgeReset, keys),
            KeyBinding::new("s", ResyncLyrics, keys),
            KeyBinding::new("a", GoToArtist, keys),
            KeyBinding::new("j", JumpToPlaying, keys),
            KeyBinding::new("g", StepAbLoop, keys),
            KeyBinding::new("shift-g", ClearAbLoop, keys),
            KeyBinding::new("t", CycleSleep, keys),
            KeyBinding::new("o", CycleSort, keys),
            KeyBinding::new("w", PlayNextSelected, keys),
            KeyBinding::new("q", QueueSelected, keys),
            KeyBinding::new("delete", DeleteSelected, keys),
            KeyBinding::new("enter", PlaySelected, keys),
            KeyBinding::new("up", SelectUp, keys),
            KeyBinding::new("down", SelectDown, keys),
            KeyBinding::new("shift-/", ExplainLyric, keys),
            KeyBinding::new("c", CinemaCamera, keys),
            KeyBinding::new("i", CinemaBackdrops, keys),
            KeyBinding::new("h", CinemaHud, keys),
            KeyBinding::new(&k("q"), Quit, None),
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
                    title: Some("Pear Music".into()),
                    appears_transparent: false,
                    traffic_light_position: None,
                }),
                window_min_size: Some(size(px(900.), px(580.))),
                app_id: Some("pear-music".into()),
                ..Default::default()
            },
            |window, cx| cx.new(|cx| Player::new(env_max_mb, window, cx)),
        );
        if let Err(e) = opened {
            eprintln!("Pear Music: could not open a window: {e}");
            cx.quit();
            return;
        }
        cx.activate(true);
    });
}
