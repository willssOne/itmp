//! GPUI desktop front end: an Apple Music–style window over the existing playback engine.
//!
//! `crate::App` stays the engine (library, mpv, downloads, lyrics, stats, scrobbling).
//! This module only draws it and routes clicks/keys into the engine's existing methods.
//! Engine state is the source of truth: when an engine action opens a view, prompt or
//! popup (via `view`, `input_mode`, `show_*`), the GUI notices and draws it.

mod activity;
mod bar;
mod browse;
mod cover;
mod playlists;
mod listens;
mod lyric_find;
mod cinema;
mod devices;
mod glyphs;
mod home;
mod imgcache;
mod info;
mod input;
mod library;
mod lyrics;
mod overlays;
mod pages;
mod panes;
mod queue;
mod resize;
mod settings;
mod smart_sheet;
mod stats;
mod studio;
mod style;
mod thumbs;
pub(crate) mod toast;
mod transitions;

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

use crate::{cache::PageLink, App as Engine, ButtonAction, Focus, InputMode, View};
use input::{InputEvent, TextInput};
use style::*;

/// Window zoom range (Ctrl + scroll, Ctrl +/-).
const ZOOM_MIN: f32 = 0.5;
const ZOOM_MAX: f32 = 2.0;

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
        ToggleStats,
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
        CinemaHud,
        ZoomIn,
        ZoomOut,
        ZoomReset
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
        InputMode::SmartPlaylist => 12,
        InputMode::SongInfo(_) => 13,
        InputMode::LyricFind => 14,
    }
}

fn is_prompt(m: &InputMode) -> bool {
    (2..=7).contains(&mode_key(m))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CompletionKind {
    Recent,
    Artist,
    Song,
    Album,
}

#[derive(Clone)]
pub(super) struct Completion {
    pub(super) label: String,
    pub(super) meta: String,
    pub(super) query: String,
    pub(super) thumb: Option<String>,
    /// Draw the artwork as a circle (artist photos).
    pub(super) round: bool,
    /// Opens this page instead of searching.
    pub(super) page: Option<PageLink>,
    pub(super) kind: CompletionKind,
}

pub struct Player {
    eng: Engine,
    focus: FocusHandle,
    search: Entity<TextInput>,
    suggestion_index: Option<usize>,
    suggestion_timer: Option<gpui::Task<()>>,
    /// The online song under the pointer, warmed after a short rest there.
    warm_timer: Option<(SharedString, gpui::Task<()>)>,
    buffer_polling: bool,
    /// Text field of the modal prompts (import, new playlist, logins).
    prompt: Entity<TextInput>,
    palette_q: Entity<TextInput>,
    filter_q: Entity<TextInput>,
    /// Lyric search box (see `render_lyric_search`).
    lyrics_q: Entity<TextInput>,
    /// Name field of the smart playlist editor, and the rules being edited.
    smart_name: Entity<TextInput>,
    smart_draft: Option<smart_sheet::Draft>,
    /// Get Info: title, artist and album fields, and the song's cached DNA.
    info_title: Entity<TextInput>,
    info_artist: Entity<TextInput>,
    info_album: Entity<TextInput>,
    info_dna: Option<crate::dna::SongDna>,
    /// Find a song by a lyric line: the query field, the selected hit, and the hits for the query.
    lyric_find_q: Entity<TextInput>,
    lyric_sel: usize,
    lyric_hits: Vec<crate::lyric_index::Hit>,
    lyric_hits_key: (String, usize),
    /// The lyric search is open over the song's lyrics (it's always shown when there are none).
    lyrics_search_open: bool,
    /// The song the lyric search box was last prefilled for.
    lyrics_q_file: Option<String>,
    /// Bumped to replay the entrance animation of views/panels/modals.
    view_epoch: usize,
    panel_epoch: usize,
    show_stats: bool,
    selection_anchor: Option<usize>,
    pending_jobs: Vec<crate::Job>,
    pending_files: Vec<String>,
    modal_epoch: usize,
    full_player: bool,
    full_epoch: usize,
    full_opened: Instant,
    last_view: View,
    last_panel: Panel,
    last_mode: u8,
    /// Row highlight only after the user picks a row (the engine always has one selected).
    row_picked: bool,
    download_selection: Vec<crate::Job>,
    list: SmoothScroll,
    /// Measured height and width of free-form pages (artist, stats, settings, grids...) for `list`.
    page_h: Rc<Cell<f32>>,
    page_w: Rc<Cell<f32>>,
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
    /// The Mix editor sheet, while open (see `transitions.rs`).
    mix: Option<transitions::MixEditor>,
    /// Waveforms and beat grids the Mix editor has loaded.
    mix_cache: transitions::MixCache,
    /// Song to add to the playlist being created from a song's menu.
    popover_pending_file: Option<String>,
    /// The New Playlist sheet is on its "From Spotify" tab.
    new_pl_spotify: bool,
    /// A pane divider being dragged (see `resize.rs`).
    pane_drag: Option<resize::PaneDrag>,
    /// Width of the window's contents, set as the root renders.
    window_w: Cell<f32>,
    /// The playlist cover editor, while open (see `cover.rs`).
    cover_ed: Option<cover::CoverEditor>,
    /// Where the playlist page wants its moving cover painted, and the next wake for its frames.
    cover_slot: cover::CoverSlot,
    cover_wake: Cell<Option<Instant>>,
    cine: cinema::Cine,
    /// Playlist UI state (picker filter, pending cover, undo, marked songs), see `playlists.rs`.
    pl_ui: playlists::PlUi,
    /// The Add to Playlist picker's filter field; it keeps focus so arrows and Enter work.
    pick_q: Entity<TextInput>,
    /// Lyric lines with a Genius annotation: (lyrics file, annotations loaded, per line).
    genius_marks: Option<(String, bool, Vec<bool>)>,
    genius_requested: std::collections::HashSet<String>,
    queue_drop_at: Option<Instant>,
    /// App page shown instead of the engine's view (Home, Albums, an album...).
    page: browse::Page,
    back: Vec<browse::NavState>,
    fwd: Vec<browse::NavState>,
    index: browse::LibIndex,
    home: home::HomeState,
    /// The lyrics panel has had a reason to open: a song was loaded, or its button was pressed.
    /// Until then it would only be an empty column next to Home.
    panel_woken: bool,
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
    link_hover: Option<SharedString>,
    catalogs: std::collections::HashMap<String, Option<Vec<crate::artist::AlbumSummary>>>,
    /// Popular songs per library artist (online top list), `None` while loading or offline.
    top_online: std::collections::HashMap<String, Option<Vec<crate::downloader::SpotifyTrackSpec>>>,
    hover_anim: std::collections::HashMap<SharedString, (bool, Instant)>,
    /// Bumps on every track change (now-playing text / art transitions).
    track_epoch: usize,
    /// Full-player artwork size (eases between playing and paused).
    art_scale: f32,
    thumbs: thumbs::Thumbs,
    last_frame: Instant,
    started: Instant,
    /// Decoded images, freed when they haven't been on screen for a while.
    images: Entity<imgcache::LruImages>,
    /// Cached views for the sidebar, main page and right panel (created on first render).
    panes: Option<panes::Panes>,
    /// What needs another frame for its own animation (set by `tick`).
    live: panes::Live,
    /// Set by `elapsed()`: whatever is being drawn animates with time.
    anim_used: Cell<bool>,
    /// The pane being drawn right now (0 = the root).
    cur_pane: Cell<u8>,
    /// Small always-moving decorations inside cached panes (now-playing equalizer icons, the
    /// Home glow): (pane, what, bounds, clip) recorded where each is laid out, then painted by
    /// the root every frame, so a cached pane doesn't redraw just to animate them.
    np_slots: Rc<RefCell<Vec<(u8, Slot, Bounds<Pixels>, gpui::ContentMask<Pixels>)>>>,
    /// Cheap fingerprint of engine state the panes show (see `ui_sig`).
    ui_sig: u64,
    /// Whole seconds shown by the bar's clocks (position, length).
    bar_clock: (u64, u64),
    /// Last `jobs::sig()` the top bar drew, so its activity indicator follows progress.
    bar_jobs_sig: u64,
    /// When the root is next due to redraw for a paced timer (playing bars/bass, glow, toast).
    glow_wake: Cell<Option<Instant>>,
    /// When the Stats page last refreshed its live counters.
    panes_redrawn: Instant,
    /// When the Lyrics panel was last woken for paced karaoke fill (30 Hz).
    karaoke_wake: Cell<Option<Instant>>,
    /// Whether the last frame was Cinema, and whether Cinema made the window fullscreen.
    was_cinema: bool,
    cine_fullscreen: bool,
    /// Presents the scene between redraws while the shaders animate it.
    gpu: Rc<GpuMotion>,
    /// Touchpad pixels scrolled with Ctrl held, not yet turned into a zoom step.
    zoom_wheel: f32,
    /// Library artist page: where the page and its song list start (window y / page y), so
    /// only the visible songs are built.
    lar_page_y: Rc<Cell<f32>>,
    lar_list_top: Rc<Cell<f32>>,
    /// Library file for each of an artist's top songs, keyed by artist (see `top_saved`).
    top_saved: std::collections::HashMap<String, ((usize, usize), Vec<Option<String>>)>,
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
        let pick_q = cx.new(|cx| TextInput::new("Filter playlists", cx));
        let lyrics_q = cx.new(|cx| TextInput::new("Artist and song name", cx));
        let smart_name = cx.new(|cx| TextInput::new("Playlist name", cx));
        let info_title = cx.new(|cx| TextInput::new("Title", cx));
        let lyric_find_q = cx.new(|cx| TextInput::new("A line you remember", cx));
        let info_artist = cx.new(|cx| TextInput::new("Artist", cx));
        let info_album = cx.new(|cx| TextInput::new("Album", cx));
        let mut subs = Vec::new();
        let search_focus = search.focus_handle(cx);
        subs.push(cx.on_focus(&search_focus, window, |_, _, cx| cx.notify()));
        subs.push(cx.on_blur(&search_focus, window, |this, _, cx| {
            this.suggestion_index = None;
            this.suggestion_timer = None;
            cx.notify();
        }));
        subs.push(cx.subscribe_in(&search, window, |this, input, ev: &InputEvent, window, cx| match ev {
            InputEvent::Submit(q) => {
                match this.suggestion_index.and_then(|i| this.completions(cx).into_iter().nth(i)) {
                    Some(c) => this.pick_completion(c, window, cx),
                    None => this.submit_search(q.clone(), window, cx),
                }
            }
            InputEvent::Cancel => {
                this.suggestion_timer = None;
                this.suggestion_index = None;
                this.eng.request_suggestions("");
                input.update(cx, |i, cx| i.set_text("", cx));
                window.focus(&this.focus);
                cx.notify();
            }
            InputEvent::Changed(q) => {
                this.suggestion_index = None;
                this.eng.outdate_suggestions();
                let q = q.clone();
                this.suggestion_timer = Some(cx.spawn(async move |player, cx| {
                    cx.background_executor().timer(Duration::from_millis(180)).await;
                    let _ = player.update(cx, |this, _| this.eng.request_suggestions(&q));
                }));
                cx.notify();
            }
            InputEvent::Up | InputEvent::Down => {
                let n = this.completions(cx).len();
                this.suggestion_index = match (ev, this.suggestion_index) {
                    (InputEvent::Down, i) => Some(i.map_or(0, |i| i + 1)).filter(|&i| i < n),
                    (_, i) => i.unwrap_or(n).checked_sub(1),
                };
                cx.notify();
            }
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
        subs.push(cx.subscribe_in(&pick_q, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Changed(q) => this.picker_text(q.clone(), cx),
            InputEvent::Up => this.picker_move(-1, cx),
            InputEvent::Down => this.picker_move(1, cx),
            InputEvent::Submit(_) => {
                let sel = this.eng.playlist_pick_state.selected().unwrap_or(0);
                this.picker_choose(sel, window, cx);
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
        subs.push(cx.subscribe_in(&lyric_find_q, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Submit(_) => this.play_lyric_hit(cx),
            InputEvent::Cancel => {
                this.close_modal(cx);
                window.focus(&this.focus);
            }
            InputEvent::Up => {
                this.lyric_sel = this.lyric_sel.saturating_sub(1);
                cx.notify();
            }
            InputEvent::Down => {
                this.lyric_sel = (this.lyric_sel + 1).min(this.lyric_hits.len().saturating_sub(1));
                cx.notify();
            }
            InputEvent::Changed(_) => {
                this.lyric_sel = 0;
                cx.notify();
            }
        }));
        subs.push(cx.subscribe_in(&lyrics_q, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Submit(q) => this.start_lyric_search(q, cx),
            InputEvent::Cancel => {
                this.close_lyric_search(cx);
                window.focus(&this.focus);
            }
            _ => {}
        }));
        // Save the listening session and stop mpv however the app exits.
        // Closing the window drops this entity before `quit` runs, so do the same work on release.
        // Both paths are safe to run twice: the session is taken on the first flush.
        subs.push(cx.on_app_quit(|this, _| {
            this.eng.flush_listening_session(true);
            this.eng.player.stop();
            crate::update::launch_pending_installer();
            async {}
        }));
        cx.on_release(|this, _| {
            this.eng.flush_listening_session(true);
            this.eng.player.stop();
            crate::update::launch_pending_installer();
        })
        .detach();
        // Idle heartbeat: picks up finished downloads/searches while nothing is animating, and
        // lets the image cache free covers that left the screen. Redraws only on a change.
        let poll = cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            if this.update_in(cx, |p, window, cx| p.heartbeat(window, cx)).is_err() {
                break;
            }
        });
        let focus = cx.focus_handle();
        focus.focus(window);
        let now = Instant::now();
        let mut eng = eng;
        eng.prime_recent_art();
        eng.gui_mode = true;
        let last_view = eng.view.clone();
        let eng_dir = eng.dir.clone();
        let mut p = Self {
            eng,
            focus,
            search,
            suggestion_index: None,
            suggestion_timer: None,
            warm_timer: None,
            buffer_polling: false,
            prompt,
            palette_q,
            filter_q,
            lyrics_q,
            smart_name,
            smart_draft: None,
            info_title,
            info_artist,
            info_album,
            info_dna: None,
            lyric_find_q,
            lyric_sel: 0,
            lyric_hits: Vec::new(),
            lyric_hits_key: (String::new(), 0),
            lyrics_search_open: false,
            lyrics_q_file: None,
            view_epoch: 0,
            panel_epoch: 0,
            show_stats: false,
            selection_anchor: None,
            pending_jobs: Vec::new(),
            pending_files: Vec::new(),
            modal_epoch: 0,
            full_player: false,
            full_epoch: 0,
            full_opened: Instant::now(),
            last_view,
            last_panel: Panel::Lyrics,
            last_mode: 0,
            row_picked: false,
            download_selection: Vec::new(),
            list: SmoothScroll::new(),
            page_h: Rc::new(Cell::new(0.)),
            page_w: Rc::new(Cell::new(0.)),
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
            mix: None,
            mix_cache: Default::default(),
            popover_pending_file: None,
            new_pl_spotify: false,
            pane_drag: None,
            window_w: Cell::new(0.),
            cover_ed: None,
            cover_slot: Default::default(),
            cover_wake: Cell::new(None),
            cine: cinema::Cine::new(),
            pl_ui: Default::default(),
            pick_q,
            genius_marks: None,
            genius_requested: Default::default(),
            queue_drop_at: None,
            page: browse::Page::Home,
            back: Vec::new(),
            fwd: Vec::new(),
            index: browse::LibIndex::default(),
            home: home::HomeState::default(),
            panel_woken: false,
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
            link_hover: None,
            catalogs: Default::default(),
            top_online: Default::default(),
            hover_anim: Default::default(),
            track_epoch: 0,
            pending_seek: None,
            session_saved: now,
            test_steps: std::env::var("PEAR_TEST").map(|v| v.split(';').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()).unwrap_or_default(),
            test_next: now + Duration::from_millis(1500),
            thumbs: thumbs::Thumbs::default(),
            last_frame: now,
            started: now,
            images: cx.new(|_| imgcache::LruImages::new()),
            panes: None,
            live: Default::default(),
            anim_used: Cell::new(false),
            cur_pane: Cell::new(0),
            np_slots: Default::default(),
            ui_sig: 0,
            bar_clock: (0, 0),
            bar_jobs_sig: 0,
            glow_wake: Cell::new(None),
            panes_redrawn: now,
            karaoke_wake: Cell::new(None),
            was_cinema: false,
            cine_fullscreen: false,
            gpu: Default::default(),
            zoom_wheel: 0.,
            lar_page_y: Rc::new(Cell::new(0.)),
            lar_list_top: Rc::new(Cell::new(0.)),
            top_saved: Default::default(),
            _poll: poll,
            _subs: subs,
        };
        p.last_panel = p.panel();
        let zoom = p.eng.lib.ui.zoom;
        if zoom > 0. {
            window.set_zoom(zoom.clamp(ZOOM_MIN, ZOOM_MAX));
        }
        p
    }

    /// Steps the window zoom by `steps` tenths (0 resets to 100%) and remembers it.
    fn zoom_step(&mut self, steps: i32, window: &mut Window, cx: &mut Context<Self>) {
        let now = window.zoom();
        let next = if steps == 0 { 1. } else { ((now * 10.).round() + steps as f32) / 10. };
        let next = next.clamp(ZOOM_MIN, ZOOM_MAX);
        if (next - now).abs() > f32::EPSILON {
            window.set_zoom(next);
            self.eng.edit(|lib| lib.ui.zoom = if (next - 1.).abs() < 0.01 { 0. } else { next });
        }
        self.eng.set_notice(format!("Zoom {}%", (next * 100.).round() as i32));
        cx.notify();
    }

    /// Ctrl + wheel zooms. Mouse wheels step once per notch; touchpads once per 60 px.
    fn zoom_wheel(&mut self, ev: &gpui::ScrollWheelEvent, window: &mut Window, cx: &mut Context<Self>) {
        let steps = match ev.delta {
            gpui::ScrollDelta::Lines(l) => {
                self.zoom_wheel = 0.;
                if l.y > 0. { 1 } else if l.y < 0. { -1 } else { 0 }
            }
            gpui::ScrollDelta::Pixels(p) => {
                // Deltas arrive in zoomed pixels; count them in screen pixels.
                self.zoom_wheel += f32::from(p.y) * window.zoom();
                let n = (self.zoom_wheel / 60.).trunc();
                self.zoom_wheel -= n * 60.;
                n as i32
            }
        };
        if steps != 0 {
            self.zoom_step(steps, window, cx);
        }
    }

    fn in_cinema(&self) -> bool {
        matches!(self.eng.view, View::Cinema)
    }

    fn is_playing(&self) -> bool {
        self.eng.pb.active && !self.eng.pb.paused
    }

    /// Seconds since start, for time-driven animation. Calling it marks whatever is being
    /// drawn as animating, so it gets the next frame too: only call it when actually animating.
    fn elapsed(&self) -> f32 {
        self.anim_used.set(true);
        self.started.elapsed().as_secs_f32()
    }

    fn panel(&self) -> Panel {
        if self.eng.show_queue_pane {
            Panel::Queue
        } else if self.eng.show_lyrics_pane && self.panel_woken {
            Panel::Lyrics
        } else {
            Panel::None
        }
    }

    // ----- navigation -------------------------------------------------------

    fn go(&mut self, view: View, cx: &mut Context<Self>) {
        if self.page != browse::Page::Engine || self.eng.view != view {
            self.remember_nav();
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
        if !matches!(self.popover.as_ref().map(|p| &p.kind), Some(overlays::PopKind::Playback)) {
            self.popover = None;
        }
        self.eng.trigger_button(a);
        cx.notify();
    }

    fn completions(&self, cx: &Context<Self>) -> Vec<Completion> {
        use crate::search::SuggestEntity;
        let input = self.search.read(cx).text();
        let raw = input.trim().to_string();
        let q = raw.to_lowercase();
        let cap = if q.is_empty() { 7 } else { 8 };
        let mut rows: Vec<Completion> = Vec::new();
        let mut add = |c: Completion| {
            if rows.len() >= cap || c.query.trim().is_empty() {
                return;
            }
            if let Some(existing) = rows.iter_mut().find(|r| r.query.eq_ignore_ascii_case(&c.query)) {
                // A catalog row upgrades a matching recent-search row with its artwork.
                if existing.kind == CompletionKind::Recent && c.kind != CompletionKind::Recent {
                    *existing = c;
                }
                return;
            }
            rows.push(c);
        };
        for recent in self.eng.lib.ui.recent_searches.iter()
            .filter(|r| r.to_lowercase().starts_with(&q)).take(if q.is_empty() { 7 } else { 2 }) {
            let art = self.eng.lib.ui.recent_art.get(&recent.to_lowercase());
            let page = art.and_then(|a| a.page.clone());
            add(Completion {
                label: recent.clone(),
                meta: match &page {
                    Some(PageLink::Artist(_)) => "Artist".into(),
                    Some(PageLink::Album { .. }) => "Album".into(),
                    None if q.is_empty() => String::new(),
                    None => "Recent search".into(),
                },
                query: recent.clone(),
                thumb: art.map(|a| a.url.clone()),
                round: art.is_some_and(|a| a.artist),
                page,
                kind: CompletionKind::Recent,
            });
        }
        if !q.is_empty() {
            for e in self.eng.suggestions.fitting(&raw) {
                let c = match e {
                    SuggestEntity::Artist { name, thumb } => Completion {
                        label: name.clone(),
                        meta: "Artist".into(),
                        query: name.clone(),
                        thumb: (!thumb.is_empty()).then(|| thumb.clone()),
                        round: true,
                        page: Some(PageLink::Artist(name.clone())),
                        kind: CompletionKind::Artist,
                    },
                    SuggestEntity::Song(r) => {
                        let (title, artist) = r.song_name();
                        Completion {
                            label: title.clone(),
                            meta: format!("Song · {artist}"),
                            query: format!("{title} {artist}"),
                            thumb: (!r.thumbnail.is_empty()).then(|| r.thumbnail.clone()),
                            round: false,
                            page: None,
                            kind: CompletionKind::Song,
                        }
                    }
                    SuggestEntity::Album { id, title, artist, year, thumb } => Completion {
                        label: title.clone(),
                        meta: ["Album".to_string(), artist.clone(), year.clone()]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect::<Vec<_>>()
                            .join(" · "),
                        query: format!("{title} {artist}"),
                        thumb: (!thumb.is_empty()).then(|| thumb.clone()),
                        round: false,
                        page: Some(PageLink::Album { id: *id, title: title.clone() }),
                        kind: CompletionKind::Album,
                    },
                };
                add(c);
            }
        }
        rows
    }

    /// A suggestion was clicked or chosen with Enter: artists and albums open their page,
    /// everything else is searched for.
    fn pick_completion(&mut self, c: Completion, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = c.page else {
            self.submit_search(c.query, window, cx);
            return;
        };
        self.suggestion_timer = None;
        self.suggestion_index = None;
        self.search.update(cx, |field, cx| field.set_text("", cx));
        window.focus(&self.focus);
        let art = crate::cache::SearchArt { url: c.thumb.unwrap_or_default(), artist: c.round, page: Some(page.clone()) };
        self.eng.remember_page(&c.query, art);
        match page {
            PageLink::Artist(name) => self.goto_artist(&name, cx),
            PageLink::Album { id, title } => self.goto_album_id(id, &title, cx),
        }
    }

    fn submit_search(&mut self, q: String, window: &mut Window, cx: &mut Context<Self>) {
        if q.trim().is_empty() { return; }
        self.suggestion_timer = None;
        self.suggestion_index = None;
        self.search.update(cx, |field, cx| field.set_text(q.clone(), cx));
        window.focus(&self.focus);
        self.run_search(q, cx);
    }

    fn run_search(&mut self, q: String, cx: &mut Context<Self>) {
        let q = q.trim().to_string();
        if q.is_empty() {
            return;
        }
        self.eng.input_buf = q;
        self.download_selection.clear();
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
        self.panel_woken = true;
        self.eng.show_lyrics_pane = next == Panel::Lyrics;
        self.eng.show_queue_pane = next == Panel::Queue;
        cx.notify();
    }

    fn close_modal(&mut self, cx: &mut Context<Self>) {
        self.eng.input_mode = InputMode::Normal;
        self.eng.input_buf.clear();
        self.pending_jobs.clear();
        self.pending_files.clear();
        self.popover_pending_file = None;
        self.smart_draft = None;
        self.info_dna = None;
        self.leave_playlist_sheet();
        cx.notify();
    }

    /// Enter in one of the modal prompts: same handling as the terminal UI's Enter key.
    fn submit_prompt(&mut self, text: String, cx: &mut Context<Self>) {
        // A cover still being made holds the playlist back until it's ready.
        if matches!(self.eng.input_mode, InputMode::NewPlaylist) && self.new_cover_busy() {
            self.eng.set_notice("Still making the cover…");
            cx.notify();
            return;
        }
        let raw = text.trim().to_string();
        // A name that's taken keeps the sheet open, with its cover.
        if matches!(self.eng.input_mode, InputMode::NewPlaylist) && (self.pl_ui.rename.is_some() || !self.new_pl_spotify) {
            let renaming = self.pl_ui.rename;
            if self.eng.lib.playlists.iter().enumerate().any(|(i, p)| Some(i) != renaming && p.name.eq_ignore_ascii_case(&raw)) {
                self.eng.set_notice(format!("A playlist called '{raw}' already exists"));
                cx.notify();
                return;
            }
        }
        let mode = std::mem::replace(&mut self.eng.input_mode, InputMode::Normal);
        self.eng.input_buf.clear();
        let rename = self.pl_ui.rename.take();
        if !raw.is_empty() {
            match mode {
                InputMode::Import if playlists::is_m3u_path(&raw) => {
                    self.import_m3u(&std::path::PathBuf::from(crate::downloader::expand_local_path(&raw)));
                }
                InputMode::Import => self.eng.start_smart_import(raw),
                InputMode::SpotifyClientId => self.eng.start_spotify_login(raw),
                InputMode::SpotifyAddUrl => self.eng.start_spotify_add_public_url(raw),
                InputMode::LastFmCreds => self.eng.start_lastfm_login(raw),
                InputMode::ListenBrainzToken => self.eng.start_listenbrainz_login(raw),
                InputMode::NewPlaylist if rename.is_some() => {
                    if let Some(pi) = rename {
                        self.finish_rename(pi, raw);
                    }
                }
                InputMode::NewPlaylist if self.new_pl_spotify => self.import_spotify_playlist(raw),
                InputMode::NewPlaylist => {
                    let cover_err = self.hand_over_new_cover();
                    if self.eng.create_playlist(&raw) {
                        // "New Playlist…" from a song's menu or a selection also adds those songs.
                        let ix = self.eng.lib.playlists.len() - 1;
                        if let Some(f) = self.popover_pending_file.take() {
                            self.finish_playlist(ix, &f);
                        } else if !self.pending_jobs.is_empty() || !self.pending_files.is_empty() {
                            self.finish_playlist(ix, "");
                        }
                        if let Some(e) = cover_err {
                            self.eng.set_notice(format!("Created '{raw}' without its cover: {e}"));
                        }
                    }
                }
                _ => {}
            }
        }
        self.popover_pending_file = None;
        self.pending_jobs.clear();
        self.pending_files.clear();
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
            self.full_opened = Instant::now();
            self.full_lyr = lyrics::LyricsAnim::new();
        }
        cx.notify();
    }

    /// Esc: close the top-most thing that is open, else step back a page.
    fn dismiss(&mut self, cx: &mut Context<Self>) -> bool {
        if self.ctx_menu.take().is_some() || self.popover.take().is_some() {
        } else if self.cover_ed.is_some() {
            self.close_cover_editor(cx);
        } else if self.mix.take().is_some() {
        } else if self.eng.show_help {
            self.eng.show_help = false;
        } else if self.eng.genius_popup.is_some() {
            self.eng.genius_popup = None;
        } else if self.eng.show_downloads_menu {
            self.eng.show_downloads_menu = false;
        } else if !matches!(self.eng.input_mode, InputMode::Normal | InputMode::SearchResults | InputMode::Search) {
            self.close_modal(cx);
        } else if self.full_player {
            self.open_full_player(false, cx);
        } else if self.in_cinema() {
            if !self.close_cine_panel() {
                self.leave_cinema(cx);
            }
        } else if !self.pl_ui.marked.is_empty() && self.pl_ui.marks_epoch == self.view_epoch {
            self.marks_clear();
        } else {
            return false;
        }
        cx.notify();
        true
    }

    /// Notifies a single cached pane (keeping the other 3 panes cached).
    pub(super) fn notify_pane(&self, kind: panes::PaneKind, cx: &mut Context<Self>) {
        if let Some(p) = &self.panes {
            let id = match kind {
                panes::PaneKind::Sidebar => p.sidebar.entity_id(),
                panes::PaneKind::Main => p.main.entity_id(),
                panes::PaneKind::Panel => p.panel.entity_id(),
                panes::PaneKind::Bar => p.bar.entity_id(),
            };
            gpui::App::notify(cx, id);
        } else {
            cx.notify();
        }
    }

    /// Notifies only the cheap root ticker (e.g. Full Player seek drag or overlay changes).
    pub(super) fn notify_root(&self, cx: &mut Context<Self>) {
        if let Some(p) = &self.panes {
            gpui::App::notify(cx, p.ticker.entity_id());
        } else {
            cx.notify();
        }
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

    /// Hover handler of an online song: resting on it gets it ready to play, so the click that
    /// often follows starts at once. Passing over rows (or scrolling under the pointer) doesn't.
    pub(super) fn hover_warm(&mut self, key: SharedString, on: bool, warm: impl FnOnce(&Engine) + 'static, cx: &mut Context<Self>) {
        if on {
            let task = cx.spawn(async move |player, cx| {
                cx.background_executor().timer(Duration::from_millis(120)).await;
                let _ = player.update(cx, |this, _| warm(&this.eng));
            });
            self.warm_timer = Some((key, task));
        } else if self.warm_timer.as_ref().is_some_and(|(k, _)| *k == key) {
            self.warm_timer = None;
        }
    }

    fn run_test_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use browse::Page;
        let Some(step) = self.test_steps.pop_front() else { return };
        // Timestamps let scripts line measurements up with the steps.
        eprintln!("PEAR_TEST {step} @{:.2}", self.started.elapsed().as_secs_f32());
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
            // Playlist UI: `addpl:<title>` opens the picker for one song, `addplm:<n>` for the first n rows.
            "addpl" => {
                let f = self.eng.lib.entries.values().find(|e| e.title.to_lowercase().contains(&arg.to_lowercase())).map(|e| e.filename.clone());
                if let Some(f) = f {
                    self.eng.playlist_pick_state.select(Some(0));
                    self.eng.input_mode = InputMode::AddToPlaylist(f);
                }
            }
            "addplm" => {
                self.pending_files = self.eng.track_list.iter().take(arg.parse().unwrap_or(3)).cloned().collect();
                self.eng.playlist_pick_state.select(Some(0));
                self.eng.input_mode = InputMode::AddToPlaylist(String::new());
            }
            "mark" => {
                for r in arg.split(',').filter_map(|r| r.parse::<usize>().ok()) {
                    if let Some(f) = self.eng.track_list.get(r).cloned() {
                        self.mark_toggle(&f, r);
                    }
                }
            }
            "markr" => {
                let (a, b) = arg.split_once(',').unwrap_or((arg, arg));
                self.eng.track_state.select(a.parse().ok());
                self.mark_range(b.parse().unwrap_or(0));
            }
            "undo" => self.run_undo(cx),
            "rename" => self.start_rename(arg.parse().unwrap_or(0), cx),
            "newcover" => self.new_cover_set(arg.into(), cx),
            "plmenu" => self.open_popover(overlays::PopKind::Playlists, gpui::point(px(120.), px(420.)), cx),
            "newpl" if arg == "spotify" => self.new_playlist_from_spotify(cx),
            "newpl" => self.new_playlist(None, cx),
            // `cover:<playlist>,<file>`: the cover editor with that file picked.
            "cover" => {
                let (i, file) = arg.split_once(',').unwrap_or((arg, ""));
                self.open_cover_editor(i.parse().unwrap_or(0), cx);
                if !file.is_empty() {
                    self.cover_set_source(file.into(), cx);
                }
            }
            "coversave" => self.cover_save(cx),
            // `resize:side,-60` / `resize:panel,100`: drags a pane divider.
            "resize" => {
                let (which, dx) = arg.split_once(',').unwrap_or((arg, "0"));
                let edge = if which == "panel" { resize::Edge::Panel } else { resize::Edge::Sidebar };
                self.test_drag(edge, dx.parse().unwrap_or(0.), window, cx);
            }
            "seek" => self.seek_to(arg.parse().unwrap_or(30.)),
            // `end:20` seeks to 20 s before the end; `next:` queues a file name.
            "end" => self.seek_to((self.eng.pb.dur - arg.parse().unwrap_or(20.)).max(0.)),
            "next" => self.eng.queue.push_back(arg.to_string()),
            "vibe" => {
                let i = arg.parse().unwrap_or(0usize).min(crate::dsp::AudioVibe::ALL.len() - 1);
                self.act(ButtonAction::AudioVibe(crate::dsp::AudioVibe::ALL[i]), cx)
            }
            "say" => eprintln!("  {:?} at {:.2}/{:.2}: {}", self.eng.player.current_file, self.eng.smooth_pos, self.eng.pb.dur, self.eng.status),
            "pause" => self.act(ButtonAction::PlayPause, cx),
            "search" => self.run_search(arg.to_string(), cx),
            // Types into the search field, as the keyboard would (`type:` shows recent searches).
            "type" => {
                window.focus(&self.search.focus_handle(cx));
                self.search.update(cx, |i, cx| {
                    i.set_text(arg.to_string(), cx);
                    cx.emit(InputEvent::Changed(arg.to_string()));
                });
            }
            // Picks suggestion number `arg`, as a click would.
            "pick" => {
                if let Some(c) = self.completions(cx).into_iter().nth(arg.parse().unwrap_or(0)) {
                    self.pick_completion(c, window, cx);
                }
            }
            // Plays search result number `arg`, as a click would.
            "hit" => {
                if let Some(r) = self.eng.search_results.get(arg.parse().unwrap_or(0)) {
                    let mut job = crate::Job::from_upload(r);
                    job.play = true;
                    self.eng.request_track(job);
                }
            }
            // Which search results have artwork on disk, per source (`thumbs:soundcloud`).
            "thumbs" => {
                let rows: Vec<_> = self.eng.search_results.iter().filter(|r| r.url.contains(arg)).collect();
                let thumb_of = |r: &crate::downloader::SearchResult| {
                    (!r.thumbnail.is_empty())
                        .then(|| self.eng.thumbs.get(&format!("url:{}", r.thumbnail)).cloned())
                        .flatten()
                        .or_else(|| self.eng.thumbs.get(&format!("yt:{}", r.id)).cloned())
                };
                let ready = rows.iter().filter(|r| thumb_of(r).is_some()).count();
                eprintln!("  thumbs {arg:?}: {ready}/{} loaded", rows.len());
                for r in rows {
                    let path = thumb_of(r);
                    eprintln!("    {} | {:?} | {:?}", r.title, r.thumbnail, path);
                }
            }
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
            "scroll" => {
                self.list.target = (self.list.target + arg.parse().unwrap_or(600.)).clamp(0., self.list.max());
                self.notify_pane(panes::PaneKind::Main, cx);
            }
            "zoom" => {
                let steps = match arg {
                    "in" => 1,
                    "out" => -1,
                    _ => 0,
                };
                self.zoom_step(steps, window, cx);
            }
            "full" => self.open_full_player(true, cx),
            "unfull" => self.open_full_player(false, cx),
            "cinema" => self.act(ButtonAction::OpenCinema, cx),
            "shot" => eprintln!(
                "PEAR_SHOT {arg} stage={} playing={}",
                gpui::stage::supported(),
                self.eng.smooth_pos > 0.0,
            ),
            // `cine:scene,3` / `cine:style,2` / `cine:look,1` / `cine:key,x` / `cine:move`
            "cine" => {
                let (what, v) = arg.split_once(',').unwrap_or((arg, ""));
                self.test_cinema(what, v, window, cx);
            }
            "settings" => self.act(ButtonAction::Settings, cx),
            // Headless screenshots only: shows a notice (toast) with the given text.
            "toast" => self.eng.set_notice(arg.to_string()),
            "studio" => self.act(ButtonAction::OpenVisualizer, cx),
            "effects" => self.act(ButtonAction::SettingsTab(crate::SettingsTab::Effects), cx),
            // Devices is the first group on the General tab: open Settings back at the top.
            "devices" => {
                self.act(ButtonAction::Settings, cx);
                self.list.reset();
            }
            // Headless screenshots only: opens the pairing code card (no phone needed).
            "pairdemo" => {
                self.act(ButtonAction::Settings, cx);
                self.list.reset();
                self.start_pairing_ui(cx);
            }
            "lyrics" => self.set_panel(Panel::Lyrics, cx),
            "lyrsearch" => {
                self.lyrics_search_open = true;
                self.eng.search_lyrics_manual(arg.to_string());
            }
            "lyrpick" => {
                if let (Some(f), Ok(i)) = (self.eng.player.current_file.clone(), arg.parse::<usize>()) {
                    self.eng.import_lyric_candidate(&f, i);
                    self.lyrics_search_open = false;
                }
            }
            "queue" => self.set_panel(Panel::Queue, cx),
            "jobs" => {
                if self.jobs_panel_open() {
                    self.popover = None;
                } else {
                    self.open_popover(overlays::PopKind::Jobs, gpui::point(px(1000.), px(70.)), cx);
                }
            }
            // Headless screenshots only: a download at `arg` percent that never finishes.
            "fakejob" => {
                let id = crate::jobs::start(crate::jobs::Kind::Download, "Demo song");
                crate::jobs::update(id, Some(arg.parse::<f32>().unwrap_or(0.) / 100.), "Fetching audio");
            }
            "menu" => {
                if let Some(f) = self.eng.track_list.get(2).cloned() {
                    self.open_ctx_menu(f, gpui::point(px(700.), px(300.)), cx);
                }
            }
            // Opens the lyric finder (type after it with `typ:`).
            "lyricfind" => {
                self.eng.refresh_lyric_index();
                self.eng.input_mode = InputMode::LyricFind;
            }
            // Get Info for the playing song; `rate:4` rates it.
            "info" => {
                if let Some(f) = self.eng.player.current_file.clone() {
                    self.eng.input_mode = InputMode::SongInfo(f);
                }
            }
            "rate" => {
                if let (Some(f), Ok(n)) = (self.eng.player.current_file.clone(), arg.parse::<u8>()) {
                    self.eng.set_rating(&f, n);
                }
            }
            // Smart playlist editor sheet, or a preset saved as a smart playlist (`smartmk:Loved`).
            "smartnew" => self.open_smart_editor(None, cx),
            "smartmk" => {
                if let Some((label, rules)) = crate::smart::preset(arg) {
                    self.eng.save_smart_playlist(None, label, rules);
                }
            }
            // Song Radio from the playing song (the queue fills in the background).
            "radio" => {
                if let Some(f) = self.eng.player.current_file.clone() {
                    self.eng.start_song_radio(&f);
                }
            }
            "mixedit" => self.mix_test_open(cx),
            "more" => self.open_popover(overlays::PopKind::More, gpui::point(px(1300.), px(60.)), cx),
            "pl" => self.go(View::Playlist(arg.parse().unwrap_or(0)), cx),
            "stats" => self.act(ButtonAction::OpenStats, cx),
            "statsinfo" => eprintln!(
                "  stats view={:?} page={:?} summary={:?}",
                self.eng.view,
                self.page,
                self.eng.stats_summary.as_ref().map(|s| (s.total_plays, s.total_secs as u64)),
            ),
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

    /// While a song is being made ready, looks for it every few milliseconds: between frames
    /// the heartbeat alone would leave it waiting for up to a quarter of a second.
    fn poll_while_buffering(&mut self, cx: &mut Context<Self>) {
        if self.buffer_polling || self.eng.play_when_ready.is_none() {
            return;
        }
        self.buffer_polling = true;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(10)).await;
            let more = this.update(cx, |p, cx| {
                if p.eng.poll_worker() {
                    cx.notify();
                }
                p.buffer_polling = p.eng.play_when_ready.is_some();
                p.buffer_polling
            });
            if !more.unwrap_or(false) {
                break;
            }
        })
        .detach();
    }

    /// Runs the engine and advances animations. Returns true while something is moving.
    /// Per-frame update. Fills `self.live` with what needs another frame, and returns true
    /// when state changed in a way the cached panes have to redraw for.
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        let mut changed = self.eng.poll_worker();
        self.poll_while_buffering(cx);
        self.eng.tick_playback();
        if crate::mpris::take_raise() {
            window.activate_window();
        }
        self.thumbs.pump(&self.eng, cx);
        self.panel_woken |= self.eng.player.current_file.is_some();
        changed |= self.show_stats;
        changed |= self.listens.pump();
        self.listens.enabled = !self.eng.lib.ui.hide_listen_counts;
        if self.art_changed.0 != self.eng.player.current_file {
            self.art_changed = (self.eng.player.current_file.clone(), now);
            self.track_epoch += 1;
            changed = true;
        }
        let epochs = (self.view_epoch, self.panel_epoch, self.modal_epoch);
        self.sync_with_engine(window, cx);
        changed |= epochs != (self.view_epoch, self.panel_epoch, self.modal_epoch);
        self.apply_theme();
        if let Some((f, at)) = self.pending_seek.clone() {
            if self.eng.player.current_file.as_deref() != Some(f.as_str()) {
                // A resumed online song is still resolving until the player receives its URL.
                if self.eng.play_when_ready.is_none() { self.pending_seek = None; }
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
            self.run_test_step(window, cx);
            changed = true;
        }
        let sig = self.ui_sig();
        if sig != self.ui_sig {
            self.ui_sig = sig;
            changed = true;
        }

        let scrolling_list = self.list.step(dt);
        let scrolling_queue = self.queue_scroll.step(dt);
        let pos = self.eng.lyric_position();
        let lyrics_moving = self.lyr.step(dt, &self.eng, pos);
        let full_lyrics_moving = self.full_player && self.full_lyr.step(dt, &self.eng, pos);
        let pill = self.step_pill(dt);
        let hovering = self.hover_anim.values().any(|(_, at)| at.elapsed() < Duration::from_millis(320));
        if !hovering && !self.hover_anim.is_empty() {
            self.hover_anim.retain(|_, (on, _)| *on);
        }
        let art_target = if self.is_playing() || !self.eng.pb.active { 400. } else { 352. };
        self.art_scale += (art_target - self.art_scale) * if reduced_motion() { 1. } else { ease_k(dt, 9.) };
        let art_moving = self.full_player && (self.art_scale - art_target).abs() > 0.5;
        let art_fade = self.art_changed.1.elapsed() < Duration::from_millis(700);
        let like_pop = self.like_pop.as_ref().is_some_and(|(_, t)| t.elapsed() < Duration::from_millis(600));
        let play_pop = self.play_pop.is_some_and(|t| t.elapsed() < Duration::from_millis(500));
        let playing = self.is_playing();
        let toast_age = self.eng.status_at.elapsed().as_secs_f32();
        let toast_anim = !self.eng.status.is_empty() && (toast_age < 0.28 || (toast_age >= 3.55 && toast_age < 4.25));
        let loading = self.eng.busy || self.eng.artist_loading_name.is_some() || self.eng.album_loading_name.is_some();
        let full_opening = self.full_player && self.full_opened.elapsed() < Duration::from_millis(anim_ms(380) + 120);
        let viz_live = matches!(self.eng.view, View::Visualizer) && (playing || !self.eng.viz.is_settled());
        let stats_tick = playing
            && matches!(self.eng.view, View::Stats)
            && now.duration_since(self.panes_redrawn) >= Duration::from_secs(1);
        if stats_tick || changed {
            self.panes_redrawn = now;
        }
        self.live = panes::Live {
            root: toast_anim
                || self.seek_drag.is_some()
                || self.eq_drag.is_some()
                || art_moving
                || full_opening
                || full_lyrics_moving
                || (self.full_player && (art_fade || like_pop || play_pop)),
            sidebar: pill,
            main: hovering || art_fade || scrolling_list || loading || viz_live || stats_tick,
            panel: scrolling_queue || lyrics_moving,
            bar: art_fade || like_pop || play_pop || self.seek_drag.is_some() || self.vol_drag || self.eng.active_job.is_some(),
        };
        changed
    }

    fn heartbeat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.images.update(cx, |l, _| l.wants_refresh()) {
            window.refresh();
        }
        // Covers a cached pane asked for since the last root frame start decoding now even
        // when nothing is animating (each one notifies when it's ready).
        self.thumbs.pump(&self.eng, cx);
        // While frames are being drawn, `tick` already does all of this.
        if self.last_frame.elapsed() < Duration::from_millis(150) {
            return;
        }
        let mut changed = self.eng.poll_worker();
        self.eng.tick_playback();
        changed |= self.show_stats;
        if crate::mpris::take_raise() {
            window.activate_window();
        }
        changed |= self.listens.pump();
        changed |= !self.test_steps.is_empty() && Instant::now() >= self.test_next;
        changed |= self.ui_sig() != self.ui_sig;
        // The seek fill advances on its own; redraw if playback stalled or jumped.
        if let (true, Some(start)) = (self.is_playing(), self.gpu.seek_start.get()) {
            let now = gpui::anim::time() as f64 - self.eng.smooth_pos / self.eng.lib.tune.speed.max(0.05);
            changed |= (now - start).abs() > 0.2;
        }
        if changed {
            cx.notify();
        }
    }

    /// Fingerprint of engine state that the cached panes draw and that can change without a
    /// `cx.notify()` (engine actions run from timers, the end of a song, theme files, …).
    fn ui_sig(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let e = &self.eng;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        e.player.current_file.hash(&mut h);
        e.pb.active.hash(&mut h);
        e.pb.paused.hash(&mut h);
        e.lrc_file.hash(&mut h);
        e.lrc_lines.len().hash(&mut h);
        e.lrc_lines.iter().filter(|l| l.aligned).count().hash(&mut h);
        e.track_list.len().hash(&mut h);
        e.queue.len().hash(&mut h);
        e.queue.front().hash(&mut h);
        e.lib.entries.len().hash(&mut h);
        e.busy.hash(&mut h);
        e.active_job.as_ref().map(|j| j.id).hash(&mut h);
        crate::jobs::sig().hash(&mut h);
        e.jobs.len().hash(&mut h);
        e.suggest_for.hash(&mut h);
        e.search_results.len().hash(&mut h);
        e.song_filter.hash(&mut h);
        e.more_pending.hash(&mut h);
        e.more_failed.hash(&mut h);
        e.more_available().hash(&mut h);
        e.lyric_search_busy.hash(&mut h);
        e.lyric_results.len().hash(&mut h);
        e.lyric_search_error.is_some().hash(&mut h);
        e.artist_loading_name.hash(&mut h);
        e.album_loading_name.hash(&mut h);
        if e.view == View::Album {
            e.album_cover_path.hash(&mut h);
            if let Some(a) = &e.album_detail {
                a.credits.artists.hash(&mut h);
                a.credits.tracks.iter().filter(|(_, s)| !s.is_empty()).count().hash(&mut h);
            }
        }
        e.status.hash(&mut h);
        e.cover_accent.is_some().hash(&mut h);
        match e.theme.accent {
            ratatui::style::Color::Rgb(r, g, b) => (1u8, r, g, b).hash(&mut h),
            ratatui::style::Color::Indexed(i) => (2u8, i, 0u8, 0u8).hash(&mut h),
            other => std::mem::discriminant(&other).hash(&mut h),
        }
        h.finish()
    }

    /// Draws one cached pane (called from the pane's own view). Returns the element and
    /// whether the pane wants the next frame.
    pub(crate) fn render_pane(&mut self, kind: panes::PaneKind, window: &mut Window, cx: &mut Context<Self>) -> (gpui::AnyElement, bool) {
        self.anim_used.set(false);
        self.cur_pane.set(kind as u8);
        self.np_slots.borrow_mut().retain(|s| s.0 != kind as u8);
        let el = match kind {
            panes::PaneKind::Sidebar => self.render_sidebar(window, cx).into_any_element(),
            panes::PaneKind::Main => {
                let t = Instant::now();
                let el = self.render_main(window, cx).into_any_element();
                if !self.test_steps.is_empty() {
                    eprintln!("PEAR_RENDER main {:.2} ms", t.elapsed().as_secs_f64() * 1000.);
                }
                el
            }
            panes::PaneKind::Panel => self.render_panel(cx).into_any_element(),
            panes::PaneKind::Bar => self.render_bar(window, cx).into_any_element(),
        };
        let extra_live = self.anim_used.get() && !self.live.get(kind);
        self.cur_pane.set(0);
        self.anim_used.set(false);
        (gpui::image_cache(self.images.clone()).size_full().child(el).into_any_element(), extra_live)
    }

    /// Now-playing "equalizer" icon. Only a placeholder is laid out here; the bars are painted
    /// by the root each frame (`np_painter`), so a cached list doesn't redraw to animate them.
    pub(crate) fn now_playing_icon(&self) -> gpui::Div {
        let slots = self.np_slots.clone();
        let pane = self.cur_pane.get();
        div().flex_none().w(px(13.)).h(px(12.)).child(
            gpui::canvas(
                move |b, window, _| slots.borrow_mut().push((pane, Slot::Bars, b, window.content_mask())),
                |_, _, _, _| {},
            )
            .size_full(),
        )
    }

    /// How long until something the root draws from the playback position changes: the bar's
    /// clocks, the active lyric line, a word sweep starting, the A-B loop's end.
    fn next_playback_event(&self) -> Duration {
        let speed = self.eng.lib.tune.speed.max(0.05);
        let pos = self.eng.smooth_pos.max(0.);
        let left = self.eng.pb.dur - pos;
        if self.eng.pb.dur > 0. && left < 0.6 {
            // Poll closely around the end so the next song starts promptly.
            return Duration::from_millis(60);
        }
        let mut dt = 1. - pos.fract();
        if let Some(b) = self.eng.ab_loop.b.filter(|b| *b > pos) {
            dt = dt.min(b - pos);
        }
        if let Some(cue) = self.eng.next_cue() {
            dt = dt.min((cue - pos).max(0.03));
        }
        if self.full_player || self.eng.show_lyrics_pane {
            let lpos = self.eng.lyric_position();
            if let Some(d) = lyrics::next_change(&self.eng, lpos) {
                dt = dt.min(d);
            }
        }
        // Land just past the event, so the redraw sees it.
        Duration::from_secs_f64(dt / speed + 0.012)
    }

    /// Schedules the next timed redraw of the root: playback events, Full Player motion, the
    /// toast's fade-out. Between these, moving decorations are animated by the GPU.
    fn schedule_paced_root(&self, ticker: gpui::EntityId, occluded: bool, cx: &mut Context<Self>) {
        let now = Instant::now();
        let mut wait: Option<Duration> = None;
        let mut take_min = |d: Duration| wait = Some(wait.map_or(d, |cur| cur.min(d)));

        // Cinema: the controls leave some time after the pointer stops.
        if let Some(d) = self.cine_wake() {
            take_min(d);
        }

        if self.is_playing() {
            take_min(self.next_playback_event());
            if occluded {
                // Nobody sees it: the playback events alone keep the engine going.
            } else if self.full_player {
                let still = reduced_motion() || self.eng.lib.ui.static_backdrop;
                if lyrics::karaoke_moving(&self.eng, self.eng.lyric_position()) {
                    take_min(Duration::from_millis(33));
                } else if !still && !self.cine.plate_flows() {
                    // The blurred backdrop drifts at most 3 px a second.
                    take_min(Duration::from_millis(100));
                } else {
                    take_min(Duration::from_millis(250));
                }
            } else if !gpui::anim::supported() {
                let moving = !reduced_motion()
                    && self.np_slots.borrow().iter().any(|s| matches!(s.1, Slot::Bars | Slot::BassLine));
                take_min(Duration::from_millis(if moving { 50 } else { 250 }));
            }
        }

        // Progress panel and sliding bars: ~10 fps while they're on screen, idle otherwise.
        if self.jobs_need_ticks() {
            take_min(activity::TICK);
        }

        // Toast static hold -> wake right when fade-out starts at 3.58s
        if !self.eng.status.is_empty() {
            let age = self.eng.status_at.elapsed().as_secs_f32();
            if (0.25..3.58).contains(&age) {
                take_min(Duration::from_secs_f32((3.58 - age).max(0.02)));
            }
        }

        // Where shaders don't animate the Home glow, redraw when its 8-bit opacity changes.
        if !gpui::anim::supported()
            && !self.full_player
            && !reduced_motion()
            && self.np_slots.borrow().iter().any(|s| matches!(s.1, Slot::Glow(_)))
        {
            take_min(glow_step(self.started.elapsed().as_secs_f32()));
        }

        let Some(wait) = wait else { return };
        let due = now + wait;
        if self.glow_wake.get().is_some_and(|at| at > now && at <= due + Duration::from_millis(8)) {
            return;
        }
        self.glow_wake.set(Some(due));
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(wait).await;
            let _ = cx.update(|cx| cx.notify(ticker));
        })
        .detach();
    }

    /// Keeps presenting the last drawn scene while the shaders animate parts of it.
    /// Called while painting, when it's known which slots are on screen.
    fn run_gpu_motion(state: &Rc<GpuMotion>, player: &gpui::WeakEntity<Self>, pace: GpuPace, window: &Window, cx: &mut App) {
        if state.pace.replace(pace) == pace {
            return;
        }
        let epoch = state.epoch.get().wrapping_add(1);
        state.epoch.set(epoch);
        if pace == GpuPace::Off {
            return;
        }
        let (state, player, handle) = (state.clone(), player.clone(), window.window_handle());
        cx.spawn(async move |cx| loop {
            let wait = match pace {
                GpuPace::Off => return,
                GpuPace::Fast | GpuPace::Scene => Duration::from_millis(33),
                GpuPace::Glow => glow_step(gpui::anim::time()),
                GpuPace::Slow => Duration::from_millis(250),
            };
            cx.background_executor().timer(wait).await;
            if state.epoch.get() != epoch {
                return;
            }
            let alive = handle.update(cx, |_, window, cx| {
                if pace == GpuPace::Fast && !window.is_occluded() {
                    let _ = player.update(cx, |p, _| gpui::anim::set_bass(p.bass_now()));
                }
                window.request_present();
            });
            if alive.is_err() {
                return;
            }
        })
        .detach();
    }

    /// The bass level right now, for the shaders.
    fn bass_now(&mut self) -> f32 {
        let pos = self.eng.smooth_pos + self.eng.last_frame.elapsed().as_secs_f64() * self.eng.lib.tune.speed;
        self.eng.viz.live = self.eng.player.live_spectrum();
        self.eng.viz.bass_target(pos, &self.eng.lib.eq)
    }

    /// Schedules 30 Hz paced redraws of ONLY the Lyrics panel during active karaoke word sweep.
    fn schedule_karaoke(&self, panel: gpui::EntityId, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.karaoke_wake.get().is_some_and(|at| at > now) {
            return;
        }
        let wait = Duration::from_millis(33);
        self.karaoke_wake.set(Some(now + wait));
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(wait).await;
            let _ = cx.update(|cx| cx.notify(panel));
        })
        .detach();
    }

    /// An empty box whose bounds are recorded for the root to paint `what` into.
    pub(crate) fn slot(&self, what: Slot) -> gpui::Div {
        let slots = self.np_slots.clone();
        let pane = self.cur_pane.get();
        div().child(
            gpui::canvas(move |b, window, _| slots.borrow_mut().push((pane, what, b, window.content_mask())), |_, _, _, _| {})
                .size_full(),
        )
    }

    /// A soft glow of `color` that breathes slowly, painted by the root behind the pane.
    /// Style the returned element for position and size.
    pub(crate) fn glow_slot(&self, color: gpui::Hsla) -> gpui::Div {
        let slots = self.np_slots.clone();
        let pane = self.cur_pane.get();
        div().child(
            gpui::canvas(
                move |b, window, _| slots.borrow_mut().push((pane, Slot::Glow(color), b, window.content_mask())),
                |_, _, _, _| {},
            )
            .size_full(),
        )
    }

    /// Paints the recorded slots: glow and bass line when `behind` (under the panes), else the
    /// equalizer bars and seek fill.
    /// They're tagged for the shaders to animate, so moving them needs no redraw.
    fn slot_painter(&self, behind: bool, cx: &mut Context<Self>) -> gpui::Canvas<()> {
        use gpui::anim::{self, Anim};
        let slots = self.np_slots.clone();
        let playing = self.is_playing();
        let moving = !reduced_motion();
        let gpu = anim::supported();
        let t = self.started.elapsed().as_secs_f32();
        let color = accent_h();
        let progress = self.progress();
        let run = (gpu && playing && self.seek_drag.is_none() && self.eng.pb.dur > 0.).then(|| {
            let speed = self.eng.lib.tune.speed.max(0.05);
            let start = anim::time() as f64 - self.eng.smooth_pos / speed;
            (start, (self.eng.pb.dur / speed) as f32)
        });
        if !behind {
            self.gpu.seek_start.set(run.map(|r| r.0));
        }
        let (gpu_bass, bass) = match (playing, moving) {
            (true, true) if gpu => (Anim::Bass, 1.),
            (true, _) => (Anim::None, 0.35 + 0.65 * self.eng.viz.bass.clamp(0., 1.)),
            (false, _) => (Anim::None, 0.2),
        };
        let (motion, player) = (self.gpu.clone(), cx.weak_entity());
        gpui::canvas(
            |_, _, _| {},
            move |_, _, window, cx| {
                if gpu && !behind {
                    let slots = slots.borrow();
                    let has = |f: fn(&Slot) -> bool| slots.iter().any(|s| f(&s.1));
                    let pace = if playing && moving && has(|s| matches!(s, Slot::Bars | Slot::BassLine)) {
                        GpuPace::Fast
                    } else if playing && has(|s| matches!(s, Slot::Progress(_))) {
                        GpuPace::Slow
                    } else if moving && has(|s| matches!(s, Slot::Glow(_))) {
                        GpuPace::Glow
                    } else {
                        GpuPace::Off
                    };
                    Self::run_gpu_motion(&motion, &player, pace, window, cx);
                }
                for (_, what, b, mask) in slots.borrow().iter() {
                    window.with_content_mask(Some(mask.clone()), |window| match *what {
                        Slot::Glow(c) if behind => {
                            let (level, anim) = match (moving, gpu) {
                                (true, true) => (1., Anim::Breathe),
                                (true, false) => (glow_level(t) as f32 / 255., Anim::None),
                                (false, _) => (glow_level(0.) as f32 / 255., Anim::None),
                            };
                            window.paint_shadows_animated(
                                *b,
                                gpui::Corners::all(b.size.height / 2.),
                                &[gpui::BoxShadow {
                                    color: c.opacity(level),
                                    offset: gpui::point(px(0.), px(0.)),
                                    blur_radius: px(160.),
                                    spread_radius: px(10.),
                                }],
                                anim,
                            );
                        }
                        Slot::Progress(c) if !behind => {
                            let radius = b.size.height / 2.;
                            if let Some((start, span)) = run {
                                let fill = gpui::solid_background(c).animated(Anim::Progress { start: start as f32, span });
                                window.paint_quad(gpui::fill(*b, fill).corner_radii(radius));
                            } else if progress > 0. {
                                let fill = Bounds::new(b.origin, size(b.size.width * progress, b.size.height));
                                window.paint_quad(gpui::fill(fill, c).corner_radii(radius));
                            }
                        }
                        Slot::BassLine if behind => {
                            let c = color;
                            window.paint_shadows_animated(
                                *b,
                                gpui::Corners::default(),
                                &[gpui::BoxShadow {
                                    color: c.opacity(0.35 * bass),
                                    offset: gpui::point(px(0.), px(0.)),
                                    blur_radius: px(10.),
                                    spread_radius: px(0.),
                                }],
                                gpu_bass,
                            );
                            let line = gpui::linear_gradient(90., gpui::linear_color_stop(c.opacity(0.), 0.), gpui::linear_color_stop(c.opacity(0.9 * bass), 0.5));
                            window.paint_quad(gpui::fill(*b, line.animated(gpu_bass)));
                        }
                        Slot::Bars if !behind => {
                            for i in 0..3u8 {
                                let k = i as f32;
                                let (h, anim) = match (playing && moving, gpu) {
                                    (true, true) => (12., Anim::EqBar(i)),
                                    (true, false) => (3. + 9. * ((t * (5.2 + k * 1.3) + k * 1.7).sin() * 0.5 + 0.5), Anim::None),
                                    (false, _) => ([5., 8., 4.][i as usize], Anim::None),
                                };
                                let x = b.origin.x + px(k * 5.);
                                let bar = Bounds::new(gpui::point(x, b.origin.y + b.size.height - px(h)), size(px(3.), px(h)));
                                window.paint_quad(gpui::fill(bar, gpui::solid_background(color).animated(anim)).corner_radii(px(1.)));
                            }
                        }
                        _ => {}
                    });
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// Reacts to engine-side changes of view, panel and prompt mode.
    fn sync_with_engine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.eng.view != self.last_view {
            self.link_hover = None;
            self.hover_anim.clear();
            self.selection_anchor = None;
            self.download_selection.clear();
            let prev = browse::NavState { page: self.page.clone(), view: self.last_view.clone() };
            if prev.view != View::Cinema && self.back.last() != Some(&prev) {
                self.back.push(prev);
                self.fwd.clear();
            }
            if !matches!(self.eng.view, View::Stats) {
                self.eng.stats_summary = None;
            }
            self.page = browse::Page::Engine;
            self.last_view = self.eng.view.clone();
            self.view_epoch += 1;
            self.view_epoch_at = Instant::now();
            self.row_picked = false;
            self.list.reset();
            self.ctx_menu = None;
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
                let (new_pl, spotify, rename) = (matches!(self.eng.input_mode, InputMode::NewPlaylist), self.new_pl_spotify, self.pl_ui.rename.is_some());
                self.prompt.update(cx, |i, cx| {
                    i.set_placeholder(if new_pl { overlays::new_playlist_hint(spotify) } else { "" });
                    i.set_text(buf, cx);
                    if rename {
                        i.select_whole(cx);
                    }
                });
                window.focus(&self.prompt.focus_handle(cx));
            } else {
                match self.eng.input_mode {
                    InputMode::SmartPlaylist => window.focus(&self.smart_name.focus_handle(cx)),
                    InputMode::LyricFind => {
                        self.reset_lyric_find(cx);
                        window.focus(&self.lyric_find_q.focus_handle(cx));
                    }
                    InputMode::SongInfo(_) => {
                        let file = match &self.eng.input_mode {
                            InputMode::SongInfo(f) => Some(f.clone()),
                            _ => None,
                        };
                        if let Some(f) = file {
                            self.load_song_info(&f, cx);
                        }
                        window.focus(&self.info_title.focus_handle(cx));
                    }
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
                    InputMode::AddToPlaylist(_) => {
                        self.pl_ui.pick_top = 0;
                        self.pick_q.update(cx, |i, cx| i.set_text("", cx));
                        window.focus(&self.pick_q.focus_handle(cx));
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

/// The Home glow's opacity at time `t`, in whole 8-bit steps: frames between two steps would
/// draw exactly the same pixels, so the root only redraws for it when the step changes.
fn glow_level(t: f32) -> u8 {
    let breathe = (t * 0.6).sin() * 0.5 + 0.5;
    ((0.22 + 0.1 * breathe) * 255.).round() as u8
}

/// Seconds from `t0` until the glow's 8-bit opacity changes.
fn glow_step(t0: f32) -> Duration {
    let l0 = glow_level(t0);
    let step = 1. / 480.;
    let mut dt = step;
    while dt < 2. && glow_level(t0 + dt) == l0 {
        dt += step;
    }
    Duration::from_secs_f32(dt)
}

/// How often the last scene is presented again for shader-driven motion.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum GpuPace {
    #[default]
    Off,
    /// Equalizer bars and bass line.
    Fast,
    /// Whenever the Home glow's opacity changes by a visible step.
    Glow,
    /// Seek bar only.
    Slow,
    /// The Full Player's liquid backdrop.
    Scene,
}

#[derive(Default)]
struct GpuMotion {
    pace: Cell<GpuPace>,
    /// Bumped to retire the running present loop.
    epoch: Cell<u32>,
    /// `gpui::anim` time of position 0 the seek fill was last drawn with.
    seek_start: Cell<Option<f64>>,
}

impl GpuMotion {
    fn stop(&self) {
        self.pace.set(GpuPace::Off);
        self.epoch.set(self.epoch.get().wrapping_add(1));
        self.seek_start.set(None);
    }
}

/// What a recorded slot draws (see `Player::np_slots`).
#[derive(Clone, Copy)]
pub(crate) enum Slot {
    /// Now-playing equalizer.
    Bars,
    /// Breathing Home glow.
    Glow(gpui::Hsla),
    /// Seek bar fill.
    Progress(gpui::Hsla),
    /// The bar's bottom edge, pulsing with the bass.
    BassLine,
}

impl Focusable for Player {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Player {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.images.update(cx, |l, cx| l.frame(window, cx));
        if self.tick(window, cx) {
            // Redraw the cached panes too (a notify outside the draw reaches them).
            let me = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = me.update(cx, |_, cx| cx.notify());
            });
        }
        if self.panes.is_none() {
            let me = cx.entity();
            let panes = panes::Panes::new(&me, cx);
            set_sole_hover_ticker(panes.ticker.entity_id());
            self.panes = Some(panes);
        }
        let (sidebar, main, panel, bar, ticker) = {
            let p = self.panes.as_ref().expect("created above");
            (p.sidebar.clone(), p.main.clone(), p.panel.clone(), p.bar.clone(), p.ticker.clone())
        };
        let panel_id = panel.entity_id();
        // The bar's clock labels tick once a second.
        let clock = {
            let pos = self.seek_drag.map(|f| f as f64 * self.eng.pb.dur).unwrap_or(self.eng.smooth_pos).max(0.);
            (pos as u64, self.eng.pb.dur.max(0.) as u64)
        };
        let clock_ticked = clock != self.bar_clock;
        self.bar_clock = clock;
        // Background work: the top bar's indicator follows progress, and slides while open.
        let jobs_sig = crate::jobs::sig();
        let jobs_ticked = jobs_sig != self.bar_jobs_sig || self.jobs_need_ticks();
        self.bar_jobs_sig = jobs_sig;
        // A pane that `tick` just found moving (a lyric line changing, a list scroll starting)
        // redraws from the next frame on; after that it keeps itself going while it's live.
        let wake: Vec<gpui::EntityId> = [
            (&sidebar, panes::PaneKind::Sidebar),
            (&main, panes::PaneKind::Main),
            (&panel, panes::PaneKind::Panel),
            (&bar, panes::PaneKind::Bar),
        ]
        .into_iter()
        .filter(|(_, k)| self.live.get(*k) || (*k == panes::PaneKind::Bar && (clock_ticked || jobs_ticked)))
            .map(|(e, _)| e.entity_id())
            .collect();
        if !wake.is_empty() {
            window.on_next_frame(move |_, cx| wake.into_iter().for_each(|id| cx.notify(id)));
        }
        self.anim_used.set(false);
        self.cur_pane.set(0);

        let covered = self.full_player && self.full_opened.elapsed() > Duration::from_millis(anim_ms(380) + 120);
        if covered {
            // The slots aren't drawn (so nothing else stops them).
            if self.cine.plate_flows() {
                Self::run_gpu_motion(&self.gpu, &cx.weak_entity(), GpuPace::Scene, window, cx);
            } else {
                self.gpu.stop();
            }
        }
        let cinema = self.in_cinema();
        if cinema != self.was_cinema {
            self.cine_switch(cinema, window, cx);
        }
        if !cinema && !self.full_player {
            self.cine_rest(window);
        }
        self.window_w.set(f32::from(window.viewport_size().width));
        let show_panel = self.panel_shown();
        let (side_w, panel_w) = (self.sidebar_w(), self.panel_w());
        // Forget icons of panes that aren't shown this frame (and the root's own, redone below).
        self.np_slots
            .borrow_mut()
            .retain(|s| s.0 != 0 && !cinema && (show_panel || s.0 != panes::PaneKind::Panel as u8));
        let cached = |w: Option<f32>| {
            let s = gpui::StyleRefinement::default().h_full();
            match w {
                Some(w) => s.flex_none().w(px(w)),
                None => s.flex_1().min_w_0(),
            }
        };
        let body = if cinema && covered {
            div()
        } else if cinema {
            div().flex().flex_1().min_h_0().child(self.render_cinema(window, cx))
        } else {
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .relative()
                .child(gpui::AnyView::from(sidebar).cached(cached(Some(side_w))))
                .child(gpui::AnyView::from(main).cached(cached(None)))
                .when(show_panel, |d| d.child(gpui::AnyView::from(panel).cached(cached(Some(panel_w)))))
                .child(self.resize_handle(resize::Edge::Sidebar, side_w, cx))
                .when(show_panel, |d| d.child(self.resize_handle(resize::Edge::Panel, panel_w, cx)))
                .child(self.resize_tracker(cx))
        };

        let me = cx.entity().downgrade();
        let zoom_catcher = gpui::canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                // Capture phase, so Ctrl + wheel zooms instead of scrolling whatever is under the pointer.
                let me = me.clone();
                window.on_mouse_event(move |ev: &gpui::ScrollWheelEvent, phase, window, cx| {
                    if phase != gpui::DispatchPhase::Capture || !ev.modifiers.secondary() {
                        return;
                    }
                    cx.stop_propagation();
                    let _ = me.update(cx, |p, cx| p.zoom_wheel(ev, window, cx));
                });
            },
        )
        .absolute()
        .size_0();
        let root = div()
            .id("root")
            .key_context("Player")
            .track_focus(&self.focus)
            .child(zoom_catcher)
            .on_action(cx.listener(|this, _: &ZoomIn, window, cx| this.zoom_step(1, window, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, window, cx| this.zoom_step(-1, window, cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, window, cx| this.zoom_step(0, window, cx)))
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
                this.leave_cinema(cx);
                window.focus(&this.search.focus_handle(cx));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleLyrics, _, cx| {
                // Cinema shows the lyrics already, and has no side panels.
                if !this.in_cinema() {
                    this.set_panel(Panel::Lyrics, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleQueue, _, cx| {
                if this.in_cinema() {
                    this.leave_cinema(cx);
                    if this.panel() == Panel::Queue {
                        return;
                    }
                }
                this.set_panel(Panel::Queue, cx)
            }))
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
            .on_action(cx.listener(|this, _: &ToggleStats, _, cx| {
                this.show_stats = !this.show_stats;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &OpenCinema, _, cx| {
                if this.in_cinema() {
                    this.leave_cinema(cx)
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
            .on_action(cx.listener(|this, _: &SelectUp, _, cx| {
                if this.in_cinema() { this.act(ButtonAction::VolUp, cx) } else { this.move_selection(-1, cx) }
            }))
            .on_action(cx.listener(|this, _: &SelectDown, _, cx| {
                if this.in_cinema() { this.act(ButtonAction::VolDown, cx) } else { this.move_selection(1, cx) }
            }))
            .on_action(cx.listener(|this, _: &ExplainLyric, _, cx| {
                let pos = this.eng.lyric_position();
                if let Some(idx) = this.eng.lrc_lines.iter().rposition(|l| l.time_sec <= pos) {
                    this.eng.open_genius_for_lyric(idx);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CinemaHud, _, cx| {
                if this.in_cinema() {
                    this.toggle_cine_hud(cx)
                }
            }))
            .on_key_down(cx.listener(Self::on_cine_key))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, _, window, cx| {
                // Clicking anywhere outside a text field returns keys to the player and closes menus.
                // A field that took the click has already claimed it.
                if !window.default_prevented() {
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
            .font_family(font())
            .text_color(text())
            .text_size(px(13.))
            // Once the full player has finished sliding in it covers everything: skip drawing
            // what's underneath.
            .when(!covered, |d| {
                if cinema {
                    // Cinema fills the window and has controls of its own.
                    d.child(self.slot_painter(true, cx)).child(body).child(self.slot_painter(false, cx))
                } else {
                    d.child(gpui::AnyView::from(bar).cached(gpui::StyleRefinement::default().w_full().flex_none().h(px(64.))))
                        .child(self.slot_painter(true, cx))
                        .child(body)
                        .child(self.slot_painter(false, cx))
                }
            })
            .when(self.full_player, |d| d.child(self.render_full_player(window, cx)));

        let root = root
            .child(self.cover_painter(covered || cinema, window, cx))
            .child(self.render_overlays(window, cx))
            .when(self.show_stats, |d| d.child(self.stats_panel(cx)))
            .child(self.render_toast(cx))
            .child(ticker.clone());
        if self.live.root || self.anim_used.get() {
            // Next frame redraws the root only; cached panes stay as they are.
            let id = ticker.entity_id();
            window.on_next_frame(move |_, cx| cx.notify(id));
        } else {
            self.schedule_paced_root(ticker.entity_id(), window.is_occluded(), cx);
        }
        // Paced 30 Hz karaoke sweep for the Lyrics panel (never spins the rest of the window).
        if !covered && show_panel && !window.is_occluded() && !self.live.panel && self.is_playing() && self.panel() == Panel::Lyrics {
            let pos = self.eng.lyric_position();
            if lyrics::karaoke_moving(&self.eng, pos) {
                self.schedule_karaoke(panel_id, cx);
            }
        }
        gpui::image_cache(self.images.clone()).size_full().child(root)
    }
}

impl Player {
    fn new_playlist(&mut self, add_file: Option<String>, cx: &mut Context<Self>) {
        self.ctx_menu = None;
        // `pick_tracks` passes Some("") to carry its pending selection into this sheet.
        if !add_file.as_deref().is_some_and(str::is_empty) {
            self.pending_jobs.clear();
            self.pending_files.clear();
        }
        self.popover_pending_file = add_file;
        self.new_pl_spotify = false;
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

    fn render_toast(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let age = self.eng.status_at.elapsed().as_secs_f32();
        let visible = age < 4.2 && !self.eng.status.trim().is_empty();
        let alpha = if age < 3.6 { 1. } else { ((4.2 - age) / 0.6).clamp(0., 1.) };
        let rise = ((age / 0.25).min(1.) * std::f32::consts::FRAC_PI_2).sin();
        // Cinema's controls keep the bottom of the window to themselves.
        let above = if self.in_cinema() && !self.full_player { self.cine.controls_h() } else { 0. };
        div()
            .absolute()
            .bottom(px(18. + 10. * rise + above))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .when(visible, |d| {
                d.child(toast::pill(&self.eng.status, toast::tone(&self.eng.status), self.eng.status_action.as_ref(), alpha * rise.max(0.2), cx))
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
        // gpui requires easing output in 0..=1, so the overshoot is applied in the closure.
        Animation::new(Duration::from_millis(anim_ms(ms))),
        move |el, t| {
            let d = ease_out_back(t);
            el.opacity(d.min(1.)).mt(px((1. - d) * dist))
        },
    )
}

/// Where launches are counted that haven't shown a window for a few seconds yet.
#[cfg(windows)]
fn launch_mark() -> std::path::PathBuf {
    crate::deps::tools_dir().join(concat!(".launch-", env!("CARGO_PKG_VERSION")))
}

/// Vulkan drivers can crash the whole app. After two launches that ended that way, this
/// version draws with DirectX (without Cinema's films) instead.
#[cfg(windows)]
fn guard_renderer() {
    let mark = launch_mark();
    let failed = std::fs::read_to_string(&mark).ok().and_then(|n| n.trim().parse::<u32>().ok()).unwrap_or(0);
    if failed >= 2 {
        gpui::prefer_directx(true);
        return;
    }
    let _ = std::fs::create_dir_all(crate::deps::tools_dir());
    let _ = std::fs::write(&mark, (failed + 1).to_string());
}

pub fn run(env_max_mb: Option<u64>) {
    // Motion the app drives itself tops out at 60 fps (input still follows the display).
    let fps = std::env::var("PEAR_MAX_FPS").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
    gpui::anim::set_fps_cap(fps);
    #[cfg(windows)]
    guard_renderer();
    Application::new().with_assets(Assets).run(move |cx: &mut App| {
        // Cinema's typefaces (bundled, OFL).
        let _ = cx.text_system().add_fonts(vec![
            std::borrow::Cow::Borrowed(glyphs::POPPINS_XB),
            std::borrow::Cow::Borrowed(glyphs::SERIF_ITALIC),
        ]);
        #[cfg(target_os = "linux")]
        glyphs::register_inter(cx);
        style::init_fonts(cx);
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
            KeyBinding::new(&k("shift-d"), ToggleStats, player),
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
            KeyBinding::new("h", CinemaHud, keys),
            KeyBinding::new(&k("q"), Quit, None),
            KeyBinding::new(&k("="), ZoomIn, player),
            KeyBinding::new(&k("+"), ZoomIn, player),
            KeyBinding::new(&k("shift-="), ZoomIn, player),
            KeyBinding::new(&k("-"), ZoomOut, player),
            KeyBinding::new(&k("_"), ZoomOut, player),
            KeyBinding::new(&k("0"), ZoomReset, player),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        #[cfg(windows)]
        if !gpui::directx_preferred() {
            cx.spawn(async move |cx| {
                cx.background_executor().timer(Duration::from_secs(6)).await;
                let _ = std::fs::remove_file(launch_mark());
            })
            .detach();
            cx.on_app_quit(|_| async { let _ = std::fs::remove_file(launch_mark()); }).detach();
        }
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
