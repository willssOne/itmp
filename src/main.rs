mod art;
mod artist;
mod cache;
mod censor;
mod cinema;
mod cinema_gpu;
mod dna;
mod downloader;
mod dsp;
mod effects;
mod eq;
mod genius;
mod hyper;
mod lyrics;
mod metacache;
mod modelgen;
mod mood;
mod names;
mod player;
mod props3d;
mod qol;
mod repair;
mod reverb;
mod scrobble;
mod spotify;
mod stats;
mod streams;
mod surround;
mod sync;
mod tempo;
mod theme;
mod ui;
mod visualizer;
mod xfade;

/// EQ / Audio FX transition times (ms): default, step of the +/- controls, and the longest.
const DEFAULT_EQ_FADE_MS: u16 = 500;
const DEFAULT_FX_FADE_MS: u16 = 800;
const FADE_STEP_MS: u16 = 100;
const MAX_FADE_MS: u16 = 3000;

fn fade_label(ms: u16) -> String {
    match ms {
        0 => "instant".into(),
        m if m % 1000 == 0 => format!("{}s", m / 1000),
        m => format!("{:.1}s", m as f64 / 1000.0),
    }
}

use artist::{
    fetch_album_detail, fetch_artist_profile, find_and_fetch_album_by_name,
    find_and_fetch_album_for_track, parse_spotify_artist_id, search_albums, AlbumDetail,
    AlbumSummary, ArtistProfile,
};
use cache::{
    add_track_to_playlist, audio_dir, clean_artist_name, edit_library, fmt_mb, fmt_time, has_lrc,
    load_and_sync_library, now_ts, prune_lru, remove_track_files, total_cache_bytes, Library,
    LikedArtist, Playlist, TrackEntry, DEFAULT_MAX_MB,
};
use art::{cached_remote_image, fetch_remote_image_to_temp, Art};
use downloader::{
    download_and_cache_track, expand_local_path, fetch_spotify_metadata, import_local_music,
    parse_spotify_export_file, search_songs, SearchResult, SpotifyTrackSpec,
};
use genius::{fetch_song_annotations, match_lyric_annotation, GeniusSongAnnotations};
use lyrics::{load_lrc, AudioEnvelope, LrcLine};
use player::{MpvPlayer, PlaybackState};
use spotify::{
    clear_session as clear_spotify_session, fetch_collection_tracks, fetch_collections,
    load_session as load_spotify_session, login_pkce, open_url_in_browser,
    save_session as save_spotify_session, saved_links_as_collections, SavedSpotifyLink,
    SpotifyCollection, SpotifyCollectionKind, SpotifySession, REDIRECT_URI as SPOTIFY_REDIRECT_URI,
};

use crossterm::{
    event::{
        self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers,
        MouseButton, MouseEventKind,
    },
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap},
    Terminal,
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    env, fs, io,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant, UNIX_EPOCH},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Sidebar,
    Main,
    QueuePane,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QueueTab {
    Queue,
    RecentlyPlayed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PlayContextSource {
    AllTracks,
    Liked,
    Playlist(String),
    Album {
        id: Option<u64>,
        title: String,
        artist: String,
    },
    Artist {
        name: String,
        spotify_id: Option<String>,
    },
    SpotifyCollection(String),
    Search(String),
}

impl PlayContextSource {
    fn label(&self) -> String {
        match self {
            PlayContextSource::AllTracks => "All Tracks".to_string(),
            PlayContextSource::Liked => "Liked Songs".to_string(),
            PlayContextSource::Playlist(name) => name.clone(),
            PlayContextSource::Album { title, .. } => title.clone(),
            PlayContextSource::Artist { name, .. } => name.clone(),
            PlayContextSource::SpotifyCollection(name) => name.clone(),
            PlayContextSource::Search(q) => {
                if q.trim().is_empty() {
                    "Search".to_string()
                } else {
                    format!("Search: {}", q.trim())
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RecentQueueEntry {
    file: Option<String>,
    title: String,
    artist: String,
    album: String,
    duration_sec: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum QueueRowTarget {
    NowPlaying(String),
    Manual(usize),
    Upcoming(usize),
    Recent(RecentQueueEntry),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QueueSectionKind {
    Manual,
    Upcoming,
}

#[derive(Debug, Clone, Copy)]
struct QueueDrag {
    section: QueueSectionKind,
    index: usize,
    moved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum View {
    AllTracks,
    Liked,
    Queue,
    Stats,
    Playlist(usize),
    Search,
    Artist,
    Album,
    Visualizer,
    Cinema,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatsTab {
    Overview,
    Artists,
    Tracks,
    Albums,
    History,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArtistTab {
    TopTracks,
    All,
    Albums,
    Eps,
    Singles,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SearchTab {
    Songs,
    AllReleases,
    Albums,
    Eps,
    Singles,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    General,
    Effects,
}

#[derive(Debug, Clone)]
enum SidebarEntry {
    AllTracks,
    Liked,
    Queue,
    Stats,
    Header,
    Artist(usize),
    Playlist(usize),
    NewPlaylist,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RepeatMode {
    Off,
    All,
    One,
}

impl RepeatMode {
    fn next(self) -> Self {
        match self {
            RepeatMode::Off => RepeatMode::All,
            RepeatMode::All => RepeatMode::One,
            RepeatMode::One => RepeatMode::Off,
        }
    }
    fn label(self) -> &'static str {
        match self {
            RepeatMode::Off => "off",
            RepeatMode::All => "all",
            RepeatMode::One => "one",
        }
    }
}

enum InputMode {
    Normal,
    Search,
    Import,
    SpotifyClientId,
    SpotifyAddUrl,
    LastFmCreds,
    ListenBrainzToken,
    NewPlaylist,
    AddToPlaylist(String),
    SearchResults,
    LibraryFilter,
    CommandPalette,
}

enum WorkerMsg {
    Progress(String),
    SearchDone(u64, String, Result<Vec<SearchResult>, String>),
    SearchAlbumsDone(u64, String, Result<Vec<AlbumSummary>, String>),
    ThumbReady(String, PathBuf),
    DownloadDone(Box<Job>, Result<(String, String), String>), // (filename, msg)
    ImportDone(Result<String, String>),
    Jobs(String, Vec<Job>),
    Repaired(usize),
    Synced(String, Result<(u64, u64), String>),
    LyricsFetched(String, bool),
    LyricsAligned(String, Vec<LrcLine>),
    SyncSetupDone(Result<(), String>),
    SurroundDone(String, Result<surround::EncodeInfo, String>),
    SurroundSetupDone(Result<(), String>),
    SpectrumReady(String, Option<visualizer::AudioSpectrum>),
    /// (file, result, started by hand?)
    HyperDone(String, Result<hyper::HyperPlan, String>, bool),
    MoodBackdropReady(mood::Mood, usize, mood::BackdropImage),
    CoverBackdropReady(String, mood::BackdropImage),
    SpotifyLoginDone(Result<SpotifySession, String>),
    SpotifyCollectionsDone(Result<Vec<SpotifyCollection>, String>),
    SpotifyTracksDone(Result<(SpotifyCollection, Vec<SpotifyTrackSpec>), String>),
    SpotifyPublicUrlAdded(Result<(SavedSpotifyLink, Vec<SpotifyTrackSpec>), String>),
    ArtistLoaded(
        u64,
        String,
        Option<String>,
        Result<(ArtistProfile, Option<PathBuf>), String>,
    ),
    AlbumLoaded(
        u64,
        Option<(String, String)>,
        Result<(AlbumDetail, Option<PathBuf>), String>,
    ),
    GeniusLoaded(String, String, Result<GeniusSongAnnotations, String>), // (song_key, lyric_line, res)
    LastFmLoginDone(Result<scrobble::LastFmConfig, String>),
    ListenBrainzLoginDone(Result<scrobble::ListenBrainzConfig, String>),
    ScrobbleDone(scrobble::ScrobbleResult),
    KworbIndexLoaded(Option<HashMap<String, String>>),
    ArtistStreamsLoaded(String, Option<String>, Option<streams::ArtistStreamCatalog>),
    TrackStreamsLoaded(String, Option<streams::SongStreams>),
}

/// One song waiting to be downloaded.
#[derive(Debug, Clone, Default)]
struct Job {
    id: u64,
    /// A direct audio URL, or `audiosearch:` to let the downloader pick the best official audio track.
    source: String,
    title: String,
    artist: String,
    album: String,
    cover: Option<String>,
    duration_sec: u64,
    playlist: Option<String>,
    liked: bool,
    play: bool,
    queue_next: bool,
}

#[derive(Debug, Clone)]
enum QueueNextTarget {
    File(String),
    Job(Box<Job>),
}

impl Job {
    fn from_spec(tr: &SpotifyTrackSpec, cover: Option<&str>) -> Self {
        Job {
            source: "audiosearch:".into(),
            title: tr.title.clone(),
            artist: tr.artist.clone(),
            album: tr.album.clone(),
            cover: tr.cover_url.clone().or_else(|| cover.map(str::to_string)),
            duration_sec: tr.duration_sec,
            ..Job::default()
        }
    }

    fn from_upload(item: &SearchResult) -> Self {
        let (title, artist) = item.song_name();
        Job {
            source: item.source_url(),
            title,
            artist,
            album: item.album.clone(),
            // Use catalog square cover art when available; otherwise let the download supply full-res art.
            cover: (!item.thumbnail.is_empty() && item.official_audio)
                .then(|| item.thumbnail.clone()),
            duration_sec: item.seconds(),
            ..Job::default()
        }
    }

    fn label(&self) -> String {
        if self.artist.is_empty() {
            self.title.clone()
        } else {
            format!("{} — {}", self.title, self.artist)
        }
    }

    fn run(&self, dir: &std::path::Path, max_bytes: u64) -> Result<(String, String), String> {
        download_and_cache_track(
            dir,
            &self.source,
            &self.title,
            &self.artist,
            &self.album,
            self.cover.as_deref(),
            self.duration_sec,
            self.playlist.as_deref(),
            max_bytes,
        )
    }
}

#[derive(Debug, Clone, Copy)]
enum ButtonAction {
    Home,
    SearchBtn,
    ToggleDownloads,
    Settings,
    Prev,
    PlayPause,
    Next,
    Shuffle,
    Repeat,
    Like,
    VolDown,
    VolUp,
    Import,
    ToggleLyrics,
    LyricsReturn,
    OpenQueue,
    ToggleQueuePane,
    CloseQueuePane,
    QueueTab(QueueTab),
    OpenPlayContext,
    RemoveManualQueue(usize),
    RemoveUpcoming(usize),
    PlayQueueRow(usize),
    CacheDec,
    CacheInc,
    PruneCache,
    SpotifyAddUrl,
    SpotifyLoginPrompt,
    SpotifyDashboard,
    SpotifyRefresh,
    SpotifyLogout,
    ToggleLikeArtist,
    ToggleCensor,
    CensorStyle,
    Speed(bool),
    Pitch(bool),
    ToggleTuneLink,
    ResetTune,
    OpenVisualizer,
    OpenCinema,
    CinemaStyle(cinema::CinemaStyle),
    CycleCinemaStyle,
    ToggleCinemaHud,
    HyperAnalyze,
    ToggleHyperInfo,
    ToggleHyperAuto,
    ToggleEditBackdrops,
    VizMode(visualizer::VizMode),
    CycleVizMode,
    ToggleEq,
    EqPreset(usize),
    EqReset,
    SettingsTab(SettingsTab),
    EffectPreset(effects::EffectPreset),
    SetupWhisperSync,
    ToggleSurround51,
    CrossfadeStep(i8),
    EqFadeStep(i8),
    FxFadeStep(i8),
    ToggleCrossfadeSmart,
    ToggleCrossfadeBeatmatch,
    SetupSurround51,
    ArtistImportAll,
    ArtistTab(ArtistTab),
    SearchTab(SearchTab),
    AlbumImportAll,
    AlbumBack,
    OpenAlbumArtist,
    ClosePopup,
    // Real-time Audio DSP & Vibe macros
    CycleReverb,
    Toggle8D,
    CycleStereo,
    CycleToneFilter,
    UwCutoff(i8),
    UwWarmth(i8),
    ToggleVocalCut,
    ToggleNormalize,
    DspReset,
    AudioVibe(dsp::AudioVibe),
    // Themes & Effects
    ThemePreset(theme::ThemePreset),
    CycleTheme,
    ToggleEffect(effects::EffectId),
    // Quality of Life
    ToggleMute,
    CycleSort,
    StartLibraryFilter,
    ClearLibraryFilter,
    StepAbLoop,
    ClearAbLoop,
    CycleSleepTimer,
    SetSleepMinutes(u64),
    SetSleepEndOfTrack,
    JumpToPlaying,
    ToggleHelp,
    ClearQueue,
    // Listening Stats
    OpenStats,
    StatsTab(StatsTab),
    StatsRange(stats::StatsRange),
    CycleStatsRange,
    ToggleStatsSort,
    // Scrobbling (Last.fm & ListenBrainz)
    LastFmLoginPrompt,
    LastFmCreateKey,
    LastFmOpenProfile,
    LastFmToggle,
    LastFmLogout,
    ListenBrainzLoginPrompt,
    ListenBrainzGetToken,
    ListenBrainzOpenProfile,
    ListenBrainzToggle,
    ListenBrainzLogout,
    FlushScrobbles,
}

#[derive(Debug, Clone)]
struct GeniusPopup {
    song_title: String,
    lyric_line: String,
    fragment: String,
    explanation: String,
    url: String,
    loading: bool,
}

#[derive(Default)]
struct HitAreas {
    search_box: Rect,
    dl_btn: Rect,
    sidebar: Rect,
    track_list: Rect,
    queue_area: Rect,
    queue_rows: Vec<(Rect, usize, QueueRowTarget)>,
    settings_list: Rect,
    lyrics_area: Rect,
    progress_bar: Rect,
    controls_bar: Rect,
    buttons: Vec<(Rect, ButtonAction)>,
    queue_next_btns: Vec<(Rect, QueueNextTarget)>, // ([≡] add-next-in-queue hitbox)
    lyrics_rows: Vec<(u16, usize, f64)>,       // (screen_y, lrc_idx, time_sec)
    lyric_help_btns: Vec<(Rect, usize)>,       // ([?] hitbox, lrc_idx)
    artist_links: Vec<(Rect, String)>,                    // (clickable artist rect, artist_name)
    album_links: Vec<(Rect, String, String)>,             // (clickable album rect, artist, album)
    album_id_links: Vec<(Rect, u64, String)>,             // (clickable release rect, album_id, title)
    track_album_links: Vec<(Rect, String, String, String)>, // (clickable song rect, artist, title, known_album)
    dl_dropdown: Rect,
    dl_play_rows: Vec<(Rect, String)>,         // (row rect, filename)
    dl_del_btns: Vec<(Rect, String)>,          // ([x] delete rect, filename)
    eq_sliders: Vec<(Rect, usize)>,            // (vertical slider rect, band idx 0..10)
    popup_rect: Rect,
    modal: Rect,
}

struct App {
    dir: PathBuf,
    max_bytes: u64,
    lib: Library,
    player: MpvPlayer,
    xf: xfade::State,
    pb: PlaybackState,
    smooth_pos: f64,
    last_frame: Instant,
    last_pb_poll: Instant,
    was_playing_file: bool,
    loaded_at: Instant,
    seen_active: bool,

    base_theme: theme::Theme,
    theme: theme::Theme,
    theme_stamp: Option<std::time::SystemTime>,
    theme_checked: Instant,
    cover_accent: Option<Color>,
    cover_accent_file: Option<String>,

    jobs: VecDeque<Job>,
    active_job: Option<Job>,
    next_job_id: u64,
    /// The download that should start playing when it lands (the latest click wins).
    play_when_ready: Option<u64>,

    aligner: sync::Aligner,
    surround_encoder: surround::SurroundEncoder,
    /// Title key -> (artist, seconds) of everything downloaded, for "saved" marks.
    saved: HashMap<String, Vec<(String, u64)>>,
    saved_ids: HashSet<String>,

    focus: Focus,
    sidebar_state: ListState,
    view: View,
    track_list: Vec<String>,
    track_state: ListState,
    show_lyrics_pane: bool,
    show_queue_pane: bool,
    queue_tab: QueueTab,
    queue_selected: Option<usize>,
    queue_scroll: usize,
    queue_scroll_to_sel: bool,
    queue_drag: Option<QueueDrag>,

    queue: VecDeque<String>,
    play_context: Vec<String>,
    play_context_source: PlayContextSource,
    upcoming: VecDeque<String>,
    history: Vec<String>,
    shuffle: bool,
    repeat: RepeatMode,
    rng_seed: u64,

    lrc_lines: Vec<LrcLine>,
    lrc_file: Option<String>,
    lyrics_scroll_offset: isize,
    art: Art,
    /// Downloaded search / artist / album thumbnails by lookup key.
    thumbs: HashMap<String, PathBuf>,
    censor: censor::Censor,

    input_mode: InputMode,
    input_buf: String,
    last_search_query: String,
    search_tab: SearchTab,
    search_results: Vec<SearchResult>,
    search_state: ListState,
    search_albums_list: Vec<AlbumSummary>,
    search_album_state: ListState,
    playlist_pick_state: ListState,

    // Spotify linking & playlist browser (lives in Settings!)
    settings_tab: SettingsTab,
    effects_state: ListState,
    spotify: SpotifySession,
    spotify_cols: Vec<SpotifyCollection>,
    spotify_col_state: ListState,
    spotify_open_col: Option<SpotifyCollection>,
    spotify_tracks: Vec<SpotifyTrackSpec>,
    spotify_track_state: ListState,

    // Artist Profile (Spotify + full discography)
    artist_profile: Option<ArtistProfile>,
    artist_loading_name: Option<String>,
    artist_avatar_path: Option<PathBuf>,
    artist_tab: ArtistTab,
    artist_track_state: ListState,
    artist_album_state: ListState,
    artist_req_id: u64,

    // Album / EP / Single Page
    album_detail: Option<AlbumDetail>,
    album_loading_name: Option<String>,
    album_cover_path: Option<PathBuf>,
    album_track_state: ListState,
    album_return_view: View,
    album_req_id: u64,
    search_req_id: u64,

    hits: HitAreas,
    mouse_pos: (u16, u16),
    last_click: Option<(usize, Instant)>,

    // Top Downloads dropdown & Genius lyric explanation popup
    show_downloads_menu: bool,
    meta_cache: metacache::MetaCache,
    genius_popup: Option<GeniusPopup>,
    /// Song currently being Hyper-Analyzed (runs in the background)
    hyper_running: Option<String>,
    /// (file, lyrics fingerprint) we last tried loading a cached Hyper plan for
    hyper_checked: Option<(String, u64)>,
    show_hyper_info: bool,
    /// Songs already checked/analyzed this session by the background Hyper worker
    hyper_done: std::collections::HashSet<String>,
    hyper_sweep: Vec<String>,
    hyper_sweep_built: bool,
    /// (songs with a plan, songs with lyrics) for the Settings readout
    hyper_stats: (usize, usize),
    viz: visualizer::VisualizerState,
    cinema: cinema::CinemaState,
    eq_band: usize,

    // QoL state: inline library filter, A-B loop, sleep timer, mute, command palette & help
    library_filter: String,
    ab_loop: qol::AbLoop,
    sleep_timer: qol::SleepTimer,
    muted_volume: Option<i32>,
    show_help: bool,
    palette_state: ListState,

    // Listening stats & real-time session tracker
    stats: stats::ListeningStats,
    active_session: Option<stats::ActiveSession>,
    session_seq: u64,
    stats_tab: StatsTab,
    stats_range: stats::StatsRange,
    stats_sort: stats::StatsSort,
    stats_list_state: ListState,
    stats_summary: Option<stats::StatsSummary>,
    stats_summary_at: Instant,
    stats_summary_dirty: bool,
    scrobble: scrobble::ScrobbleConfig,
    last_scrobble_note: String,

    // Global song listen/stream count background fetcher (Spotify via Kworb + YTM fallback)
    stream_kworb_inflight: bool,
    stream_artist_queue: VecDeque<(String, Option<String>)>,
    stream_artists_inflight: HashSet<String>,
    stream_artists_queued: HashSet<String>,
    stream_track_queue: VecDeque<(String, String, String, Option<String>)>,
    stream_tracks_inflight: HashSet<String>,
    stream_tracks_queued: HashSet<String>,

    status: String,
    status_at: Instant,
    busy: bool,
    tx: Sender<WorkerMsg>,
    rx: Receiver<WorkerMsg>,
}

impl App {
    fn new(env_max_mb: Option<u64>) -> Self {
        let dir = audio_dir();
        let lib = load_and_sync_library(&dir);
        let max_mb = env_max_mb
            .or(lib.max_cache_mb)
            .unwrap_or(DEFAULT_MAX_MB)
            .clamp(100, 10_000);
        let (tx, rx) = mpsc::channel();
        let mut sidebar_state = ListState::default();
        sidebar_state.select(Some(0)); // All Tracks
        let spotify = load_spotify_session();
        let initial_sp_cols = saved_links_as_collections(&spotify);
        let mut initial_sp_state = ListState::default();
        if !initial_sp_cols.is_empty() {
            initial_sp_state.select(Some(0));
        }
        let now = Instant::now();
        let aligner = {
            let tx = tx.clone();
            sync::Aligner::start(dir.clone(), move |file, res| {
                let _ = tx.send(WorkerMsg::Synced(file, res));
            })
        };
        let surround_encoder = {
            let tx = tx.clone();
            surround::SurroundEncoder::start(dir.clone(), move |file, res| {
                let _ = tx.send(WorkerMsg::SurroundDone(file, res));
            })
        };
        {
            let dir = dir.clone();
            let tx = tx.clone();
            thread::spawn(move || {
                let _ = tx.send(WorkerMsg::Repaired(repair::repair_library(&dir)));
            });
        }
        let base_theme = theme::Theme::for_preset(lib.theme_preset);
        let mut effects_state = ListState::default();
        effects_state.select(Some(0));
        let mut palette_state = ListState::default();
        palette_state.select(Some(0));
        let meta_cache = metacache::MetaCache::load(&dir);
        let stats = stats::ListeningStats::load_or_seed(&dir, &lib);
        let scrobble = scrobble::load_config();
        if scrobble.any_active() && scrobble.total_pending() > 0 {
            let tx = tx.clone();
            thread::spawn(move || {
                let res = scrobble::submit_and_flush(None);
                let _ = tx.send(WorkerMsg::ScrobbleDone(res));
            });
        }
        let mut app = Self {
            dir,
            max_bytes: max_mb * 1_048_576,
            lib,
            player: MpvPlayer::new(),
            xf: xfade::State::new(),
            pb: PlaybackState::default(),
            smooth_pos: 0.0,
            last_frame: now,
            last_pb_poll: now - Duration::from_secs(1),
            was_playing_file: false,
            loaded_at: now,
            seen_active: false,
            base_theme,
            theme: base_theme,
            theme_stamp: theme::Theme::stamp(),
            theme_checked: now,
            cover_accent: None,
            cover_accent_file: None,
            jobs: VecDeque::new(),
            active_job: None,
            next_job_id: 0,
            play_when_ready: None,
            aligner,
            surround_encoder,
            saved: HashMap::new(),
            saved_ids: HashSet::new(),
            focus: Focus::Main,
            sidebar_state,
            view: View::AllTracks,
            track_list: Vec::new(),
            track_state: ListState::default(),
            show_lyrics_pane: true,
            show_queue_pane: false,
            queue_tab: QueueTab::Queue,
            queue_selected: None,
            queue_scroll: 0,
            queue_scroll_to_sel: false,
            queue_drag: None,
            queue: VecDeque::new(),
            play_context: Vec::new(),
            play_context_source: PlayContextSource::AllTracks,
            upcoming: VecDeque::new(),
            history: Vec::new(),
            shuffle: false,
            repeat: RepeatMode::All,
            rng_seed: now_ts() ^ 0x9e37_79b9_7f4a_7c15,
            lrc_lines: Vec::new(),
            lrc_file: None,
            lyrics_scroll_offset: 0,
            art: Art::default(),
            thumbs: HashMap::new(),
            censor: censor::Censor::load(),
            input_mode: InputMode::Normal,
            input_buf: String::new(),
            last_search_query: String::new(),
            search_tab: SearchTab::Songs,
            search_results: Vec::new(),
            search_state: ListState::default(),
            search_albums_list: Vec::new(),
            search_album_state: ListState::default(),
            playlist_pick_state: ListState::default(),
            settings_tab: SettingsTab::General,
            effects_state,
            spotify,
            spotify_cols: initial_sp_cols,
            spotify_col_state: initial_sp_state,
            spotify_open_col: None,
            spotify_tracks: Vec::new(),
            spotify_track_state: ListState::default(),
            artist_profile: None,
            artist_loading_name: None,
            artist_avatar_path: None,
            artist_tab: ArtistTab::TopTracks,
            artist_track_state: ListState::default(),
            artist_album_state: ListState::default(),
            artist_req_id: 0,
            album_detail: None,
            album_loading_name: None,
            album_cover_path: None,
            album_track_state: ListState::default(),
            album_return_view: View::AllTracks,
            album_req_id: 0,
            search_req_id: 0,
            hits: HitAreas::default(),
            mouse_pos: (0, 0),
            last_click: None,
            show_downloads_menu: false,
            meta_cache,
            genius_popup: None,
            hyper_running: None,
            hyper_checked: None,
            show_hyper_info: false,
            hyper_done: std::collections::HashSet::new(),
            hyper_sweep: Vec::new(),
            hyper_sweep_built: false,
            hyper_stats: (0, 0),
            viz: visualizer::VisualizerState::default(),
            cinema: cinema::CinemaState::default(),
            eq_band: 0,
            library_filter: String::new(),
            ab_loop: qol::AbLoop::default(),
            sleep_timer: qol::SleepTimer::default(),
            muted_volume: None,
            show_help: false,
            palette_state,
            stats,
            active_session: None,
            session_seq: 0,
            stats_tab: StatsTab::Overview,
            stats_range: stats::StatsRange::AllTime,
            stats_sort: stats::StatsSort::Minutes,
            stats_list_state: ListState::default(),
            stats_summary: None,
            stats_summary_at: now - Duration::from_secs(10),
            stats_summary_dirty: true,
            scrobble,
            last_scrobble_note: String::new(),
            stream_kworb_inflight: false,
            stream_artist_queue: VecDeque::new(),
            stream_artists_inflight: HashSet::new(),
            stream_artists_queued: HashSet::new(),
            stream_track_queue: VecDeque::new(),
            stream_tracks_inflight: HashSet::new(),
            stream_tracks_queued: HashSet::new(),
            status: String::new(),
            status_at: now - Duration::from_secs(10),
            busy: false,
            tx,
            rx,
        };
        if let Some(saved_vol) = app.lib.volume {
            app.player.volume = saved_vol.clamp(0, 100);
        }
        app.lib.tune = app.lib.tune.sanitized();
        app.player.set_tune(app.lib.tune);
        app.lib.eq = app.lib.eq.sanitized();
        app.apply_fade_times();
        app.player.set_eq_and_dsp(app.lib.eq, app.lib.dsp);
        app.cinema.style = app.lib.cinema_style;
        app.refresh_effective_theme();
        app.index_saved();
        app.rebuild_track_list();
        app.play_context = app.track_list.clone();
        app.rebuild_upcoming(None);
        app.prime_library_streams();
        app
    }

    // -----------------------------------------------------------------------
    // Global song listen/stream counts (Spotify via Kworb + YouTube Music fallback)
    // -----------------------------------------------------------------------

    fn song_streams_for(
        &self,
        title: &str,
        artist: &str,
        source_id: Option<&str>,
    ) -> Option<streams::SongStreams> {
        self.meta_cache.lookup_song_streams(title, artist, source_id)
    }

    fn ensure_kworb_index(&mut self) {
        if self.stream_kworb_inflight || !self.meta_cache.needs_kworb_index() {
            return;
        }
        self.stream_kworb_inflight = true;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let idx = streams::fetch_kworb_artist_index();
            let _ = tx.send(WorkerMsg::KworbIndexLoaded(idx));
        });
    }

    fn request_artist_streams(
        &mut self,
        raw_artist: &str,
        known_spotify_id: Option<&str>,
        priority: bool,
    ) {
        self.ensure_kworb_index();
        let candidates = streams::candidate_artist_names(raw_artist);
        for (idx, ar) in candidates.into_iter().enumerate() {
            let key = names::norm(&ar);
            if key.is_empty() || !self.meta_cache.needs_artist_streams(&ar) {
                continue;
            }
            if self.stream_artists_inflight.contains(&key)
                || self.stream_artists_queued.contains(&key)
            {
                continue;
            }
            let sp_id = if idx == 0 {
                known_spotify_id
                    .map(str::to_string)
                    .or_else(|| {
                        self.lib
                            .liked_artists
                            .iter()
                            .find(|a| names::norm(&a.name) == key)
                            .and_then(|a| a.spotify_id.clone())
                    })
            } else {
                None
            };
            self.stream_artists_queued.insert(key);
            if priority {
                self.stream_artist_queue.push_front((ar, sp_id));
            } else {
                self.stream_artist_queue.push_back((ar, sp_id));
            }
        }
        self.pump_stream_queues();
    }

    fn request_track_streams(
        &mut self,
        title: &str,
        artist: &str,
        source_id: Option<&str>,
        priority: bool,
    ) {
        self.request_artist_streams(artist, None, priority);
        let artists = streams::candidate_artist_names(artist);
        let all_artists_checked = artists
            .iter()
            .all(|ar| self.meta_cache.has_attempted_artist_streams(ar));
        if all_artists_checked
            && self
                .meta_cache
                .needs_track_stream_fallback(title, artist, source_id)
        {
            let key = streams::track_fallback_key(title, artist, source_id);
            if !key.is_empty()
                && !self.stream_tracks_inflight.contains(&key)
                && !self.stream_tracks_queued.contains(&key)
            {
                self.stream_tracks_queued.insert(key.clone());
                let item = (
                    key,
                    title.to_string(),
                    artist.to_string(),
                    source_id.map(str::to_string),
                );
                if priority {
                    self.stream_track_queue.push_front(item);
                } else {
                    self.stream_track_queue.push_back(item);
                }
                self.pump_stream_queues();
            }
        }
    }

    fn prime_library_streams(&mut self) {
        self.ensure_kworb_index();
        let mut counts: HashMap<String, (String, usize)> = HashMap::new();
        for fname in &self.track_list {
            if let Some(e) = self.lib.entries.get(fname) {
                for ar in streams::candidate_artist_names(&e.artist) {
                    let k = names::norm(&ar);
                    if !k.is_empty() {
                        counts
                            .entry(k)
                            .and_modify(|(_, c)| *c += 1)
                            .or_insert((ar, 1));
                    }
                }
            }
        }
        let mut sorted: Vec<(String, usize)> = counts.into_values().collect();
        sorted.sort_by(|a, b| b.1.cmp(&a.1));
        for (ar, _) in sorted.into_iter().take(100) {
            self.request_artist_streams(&ar, None, false);
        }
        self.prime_visible_fallbacks();
    }

    fn prime_visible_fallbacks(&mut self) {
        if let Some(e) = self.current_track_entry().cloned() {
            self.request_track_streams(&e.title, &e.artist, e.source_id.as_deref(), true);
        }
        let start = self.track_state.offset();
        let slice: Vec<(String, String, Option<String>)> = self
            .track_list
            .iter()
            .skip(start)
            .take(25)
            .filter_map(|f| self.lib.entries.get(f))
            .map(|e| (e.title.clone(), e.artist.clone(), e.source_id.clone()))
            .collect();
        for (title, artist, sid) in slice {
            let artists = streams::candidate_artist_names(&artist);
            let all_checked = artists
                .iter()
                .all(|ar| self.meta_cache.has_attempted_artist_streams(ar));
            if all_checked
                && self
                    .meta_cache
                    .needs_track_stream_fallback(&title, &artist, sid.as_deref())
            {
                self.request_track_streams(&title, &artist, sid.as_deref(), false);
            }
        }
    }

    fn pump_stream_queues(&mut self) {
        const MAX_ARTIST_INFLIGHT: usize = 2;
        const MAX_TRACK_INFLIGHT: usize = 1;

        while self.stream_artists_inflight.len() < MAX_ARTIST_INFLIGHT {
            // If the Kworb Top-3000 index is currently loading, only start artists
            // whose Spotify ID is already known locally so we avoid unnecessary
            // MusicBrainz/Wikidata lookups.
            let next_pos = if self.stream_kworb_inflight {
                self.stream_artist_queue.iter().position(|(ar, sp_id)| {
                    sp_id.is_some() || self.meta_cache.cached_spotify_artist_id(ar).is_some()
                })
            } else if self.stream_artist_queue.is_empty() {
                None
            } else {
                Some(0)
            };
            let Some(pos) = next_pos else {
                break;
            };
            let Some((artist_name, known_id)) = self.stream_artist_queue.remove(pos) else {
                break;
            };
            let key = names::norm(&artist_name);
            self.stream_artists_queued.remove(&key);
            if key.is_empty()
                || self.stream_artists_inflight.contains(&key)
                || !self.meta_cache.needs_artist_streams(&artist_name)
            {
                continue;
            }
            let cached_id = known_id.or_else(|| {
                self.meta_cache
                    .cached_spotify_artist_id(&artist_name)
                    .map(str::to_string)
            });
            let kworb_id = self
                .meta_cache
                .kworb_artist_id(&artist_name)
                .map(str::to_string);
            self.stream_artists_inflight.insert(key.clone());
            let tx = self.tx.clone();
            thread::spawn(move || {
                let (resolved_id, catalog) = streams::fetch_artist_spotify_streams(
                    &artist_name,
                    cached_id.as_deref(),
                    kworb_id.as_deref(),
                );
                let _ = tx.send(WorkerMsg::ArtistStreamsLoaded(key, resolved_id, catalog));
            });
        }

        while self.stream_tracks_inflight.len() < MAX_TRACK_INFLIGHT {
            let Some((key, title, artist, source_id)) = self.stream_track_queue.pop_front() else {
                break;
            };
            self.stream_tracks_queued.remove(&key);
            if self.stream_tracks_inflight.contains(&key)
                || !self
                    .meta_cache
                    .needs_track_stream_fallback(&title, &artist, source_id.as_deref())
            {
                continue;
            }
            self.stream_tracks_inflight.insert(key.clone());
            let tx = self.tx.clone();
            thread::spawn(move || {
                let res = streams::fetch_track_ytm_fallback(&title, &artist, source_id.as_deref());
                let _ = tx.send(WorkerMsg::TrackStreamsLoaded(key, res));
            });
        }
    }

    fn index_saved(&mut self) {
        self.saved.clear();
        self.saved_ids.clear();
        for e in self.lib.entries.values() {
            self.saved
                .entry(names::title_key(&e.title, &e.artist))
                .or_default()
                .push((e.artist.clone(), e.duration_sec));
            self.saved_ids.extend(e.source_id.clone());
        }
    }

    /// Same rule as `find_cached_track`, but cheap enough to run every frame.
    fn is_saved(&self, title: &str, artist: &str, secs: u64) -> bool {
        self.saved
            .get(&names::title_key(title, artist))
            .map(|found| {
                found.iter().any(|(a, d)| {
                    (artist.trim().is_empty() || names::same_artist(a, artist))
                        && (secs == 0 || *d == 0 || secs.abs_diff(*d) <= 20)
                })
            })
            .unwrap_or(false)
    }

    fn find_saved(&self, job: &Job) -> Option<String> {
        let id = job.source.split_once("watch?v=").map(|(_, id)| id);
        cache::find_cached_track(&self.lib, &job.title, &job.artist, job.duration_sec, id)
    }

    /// Applies a change to the on-disk library and adopts the result.
    fn edit<R>(&mut self, change: impl FnOnce(&mut Library) -> R) -> R {
        let (lib, out) = edit_library(&self.dir, change);
        self.lib = lib;
        self.index_saved();
        out
    }

    /// Plays a song if we have it, otherwise queues its download.
    fn request_track(&mut self, mut job: Job) {
        if let Some(file) = self.find_saved(&job) {
            if job.playlist.is_some() || job.liked {
                self.edit(|lib| {
                    if let Some(name) = &job.playlist {
                        add_track_to_playlist(lib, name, &file);
                    }
                    if let Some(e) = lib.entries.get_mut(&file) {
                        e.liked |= job.liked;
                    }
                });
                self.rebuild_track_list();
            }
            if job.play {
                self.play_filename(&file, true);
            } else if job.queue_next {
                self.queue_play_next_file(&file);
            } else {
                self.set_notice(format!("'{}' is already downloaded", job.title));
            }
            return;
        }
        self.next_job_id += 1;
        job.id = self.next_job_id;
        if job.play {
            self.play_when_ready = Some(job.id);
        }
        if let Some(active) = self.active_job.as_mut() {
            if active.source == job.source && active.label() == job.label() {
                if job.play {
                    self.play_when_ready = Some(active.id);
                }
                if job.queue_next {
                    active.queue_next = true;
                    let title = active.title.clone();
                    self.set_notice(format!("Downloading to play next: {title}"));
                }
                return;
            }
        }
        let same = |j: &Job| j.source == job.source && j.label() == job.label();
        if let Some(old) = self.jobs.iter().position(same).and_then(|i| self.jobs.remove(i)) {
            job.playlist = job.playlist.or(old.playlist);
            job.liked |= old.liked;
            job.queue_next |= old.queue_next;
        }
        let waiting = self.active_job.is_some();
        let label = job.label();
        let queue_next = job.queue_next;
        if job.play || job.queue_next {
            self.jobs.push_front(job);
        } else {
            self.jobs.push_back(job);
        }
        if waiting {
            if queue_next {
                self.set_notice(format!("Queued download (play next): {label}"));
            } else {
                self.set_notice(format!("Queued download: {label}"));
            }
        }
        self.start_next_job();
    }

    fn queue_play_next_file(&mut self, fname: &str) {
        self.queue.push_front(fname.to_string());
        let t = self
            .lib
            .entries
            .get(fname)
            .map(|e| e.title.clone())
            .unwrap_or_else(|| fname.to_string());
        if matches!(self.view, View::Queue) {
            self.rebuild_track_list();
        }
        self.clamp_queue_selection();
        self.prepare_next();
        self.set_notice(format!("Play next: {t}"));
    }

    fn queue_next_target(&mut self, target: QueueNextTarget) {
        match target {
            QueueNextTarget::File(fname) => {
                if self.lib.entries.contains_key(&fname) {
                    self.queue_play_next_file(&fname);
                }
            }
            QueueNextTarget::Job(mut job) => {
                job.play = false;
                job.queue_next = true;
                self.request_track(*job);
            }
        }
    }

    fn start_next_job(&mut self) {
        if self.active_job.is_some() {
            return;
        }
        let Some(job) = self.jobs.pop_front() else {
            return;
        };
        let left = self.jobs.len();
        self.set_notice(format!(
            "Downloading {}{}",
            job.label(),
            if left > 0 { format!("  (+{left} queued)") } else { String::new() }
        ));
        self.active_job = Some(job.clone());
        let dir = self.dir.clone();
        let max_bytes = self.max_bytes;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let res = job.run(&dir, max_bytes);
            let _ = tx.send(WorkerMsg::DownloadDone(Box::new(job), res));
        });
    }

    fn lyric_position(&self) -> f64 {
        let nudge = self
            .current_track_entry()
            .map(|e| e.lrc_offset_ms as f64 / 1000.0)
            .unwrap_or(0.0);
        self.smooth_pos + nudge
    }

    /// Throws away this song's lyrics and timing and fetches them again.
    fn resync_lyrics(&mut self) {
        let Some(e) = self.current_track_entry().cloned() else {
            return;
        };
        let dir = self.dir.clone();
        let tx = self.tx.clone();
        self.set_notice(format!("Re-syncing lyrics for '{}'...", e.title));
        self.lrc_lines.clear();
        thread::spawn(move || {
            let words = sync::words_path(&dir, &e.filename);
            let _ = fs::remove_file(&words);
            let lrc = words.with_extension("").with_extension("lrc");
            let backup = lrc.with_extension("lrc.bak");
            let had = fs::rename(&lrc, &backup).is_ok();
            let stem = e.filename.rsplit_once('.').map(|(s, _)| s).unwrap_or(&e.filename);
            let found = downloader::fetch_synced_lrc(&dir, stem, &e.title, &e.artist, e.duration_sec);
            if had {
                if found {
                    let _ = fs::remove_file(&backup);
                } else {
                    let _ = fs::rename(&backup, &lrc);
                }
            }
            let _ = tx.send(WorkerMsg::LyricsFetched(e.filename, found || had));
        });
    }

    fn next_rand(&mut self, bound: usize) -> usize {
        if bound <= 1 {
            return 0;
        }
        let mut x = self.rng_seed;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_seed = x;
        (x as usize) % bound
    }

    fn sidebar_rows(&self) -> Vec<(String, SidebarEntry)> {
        let liked_count = self.lib.entries.values().filter(|e| e.liked).count();
        let mut rows = vec![
            (
                format!("All Tracks ({})", self.lib.entries.len()),
                SidebarEntry::AllTracks,
            ),
            (
                format!("Liked Songs ({})", liked_count),
                SidebarEntry::Liked,
            ),
            (
                format!("Queue ({})", self.queue.len() + self.upcoming.len()),
                SidebarEntry::Queue,
            ),
            (
                format!(
                    "Stats ({})",
                    stats::fmt_listen_duration(self.stats.live_total_secs(self.active_session.as_ref()))
                ),
                SidebarEntry::Stats,
            ),
        ];

        rows.push(("ARTISTS".to_string(), SidebarEntry::Header));
        if self.lib.liked_artists.is_empty() {
            rows.push(("  none followed".to_string(), SidebarEntry::Header));
        } else {
            for (idx, ar) in self.lib.liked_artists.iter().enumerate() {
                rows.push((format!("  {}", ar.name), SidebarEntry::Artist(idx)));
            }
        }

        rows.push(("PLAYLISTS".to_string(), SidebarEntry::Header));
        for (idx, pl) in self.lib.playlists.iter().enumerate() {
            rows.push((
                format!("  {} ({})", pl.name, pl.tracks.len()),
                SidebarEntry::Playlist(idx),
            ));
        }
        rows.push(("+ New playlist".to_string(), SidebarEntry::NewPlaylist));
        rows
    }

    fn activate_sidebar_index(&mut self, idx: usize) {
        let rows = self.sidebar_rows();
        let Some((_, entry)) = rows.get(idx) else {
            return;
        };
        match entry {
            SidebarEntry::Header => return,
            SidebarEntry::AllTracks => {
                self.view = View::AllTracks;
                self.input_mode = InputMode::Normal;
                self.rebuild_track_list();
            }
            SidebarEntry::Liked => {
                self.view = View::Liked;
                self.input_mode = InputMode::Normal;
                self.rebuild_track_list();
            }
            SidebarEntry::Queue => {
                self.view = View::Queue;
                self.show_queue_pane = false;
                self.input_mode = InputMode::Normal;
                self.rebuild_track_list();
                self.clamp_queue_selection();
            }
            SidebarEntry::Stats => {
                self.open_stats_view();
            }
            SidebarEntry::Artist(aidx) => {
                if let Some(ar) = self.lib.liked_artists.get(*aidx).cloned() {
                    self.open_artist_profile(&ar.name, ar.spotify_id.as_deref());
                }
            }
            SidebarEntry::Playlist(pidx) => {
                self.view = View::Playlist(*pidx);
                self.input_mode = InputMode::Normal;
                self.rebuild_track_list();
            }
            SidebarEntry::NewPlaylist => {
                self.input_buf.clear();
                self.input_mode = InputMode::NewPlaylist;
            }
        }
    }

    fn rebuild_track_list(&mut self) {
        let sort_order = self.lib.sort_order;
        let sort_tracks = |keys: &mut Vec<String>, entries: &HashMap<String, TrackEntry>| {
            keys.sort_by(|a, b| {
                let ea = &entries[a];
                let eb = &entries[b];
                match sort_order {
                    qol::SortOrder::LikedFirst => {
                        eb.liked.cmp(&ea.liked).then_with(|| a.cmp(b))
                    }
                    qol::SortOrder::Recent => {
                        eb.last_used.cmp(&ea.last_used).then_with(|| a.cmp(b))
                    }
                    qol::SortOrder::Title => ea
                        .title
                        .to_ascii_lowercase()
                        .cmp(&eb.title.to_ascii_lowercase())
                        .then_with(|| a.cmp(b)),
                    qol::SortOrder::Artist => ea
                        .artist
                        .to_ascii_lowercase()
                        .cmp(&eb.artist.to_ascii_lowercase())
                        .then_with(|| {
                            ea.title
                                .to_ascii_lowercase()
                                .cmp(&eb.title.to_ascii_lowercase())
                        }),
                    qol::SortOrder::Duration => {
                        eb.duration_sec.cmp(&ea.duration_sec).then_with(|| a.cmp(b))
                    }
                    qol::SortOrder::MostPlayed => eb
                        .play_count
                        .cmp(&ea.play_count)
                        .then_with(|| eb.last_used.cmp(&ea.last_used))
                        .then_with(|| a.cmp(b)),
                }
            });
        };

        let mut list: Vec<String> = match &self.view {
            View::AllTracks => {
                let mut keys: Vec<String> = self.lib.entries.keys().cloned().collect();
                sort_tracks(&mut keys, &self.lib.entries);
                keys
            }
            View::Liked => {
                let mut keys: Vec<String> = self
                    .lib
                    .entries
                    .values()
                    .filter(|e| e.liked)
                    .map(|e| e.filename.clone())
                    .collect();
                sort_tracks(&mut keys, &self.lib.entries);
                keys
            }
            View::Queue => {
                let mut combined: Vec<String> = self.queue.iter().cloned().collect();
                combined.extend(self.upcoming.iter().cloned());
                combined
            }
            View::Playlist(idx) => self
                .lib
                .playlists
                .get(*idx)
                .map(|p| p.tracks.clone())
                .unwrap_or_default(),
            View::Search
            | View::Stats
            | View::Artist
            | View::Album
            | View::Visualizer
            | View::Cinema
            | View::Settings => Vec::new(),
        };

        let q = self.library_filter.trim();
        if !q.is_empty() && !list.is_empty() {
            list.retain(|fname| {
                self.lib.entries.get(fname).is_some_and(|e| {
                    let hay = format!("{} {} {}", e.title, e.artist, e.album);
                    qol::fuzzy_score(&hay, q).is_some()
                })
            });
        }

        self.track_list = list;
        if self.track_list.is_empty() {
            self.track_state.select(None);
        } else {
            let cur = self
                .track_state
                .selected()
                .unwrap_or(0)
                .min(self.track_list.len() - 1);
            self.track_state.select(Some(cur));
        }
    }

    fn reload_library(&mut self) {
        self.lib = load_and_sync_library(&self.dir);
        self.index_saved();
        if let View::Playlist(idx) = self.view {
            if idx >= self.lib.playlists.len() {
                self.view = View::AllTracks;
                self.sidebar_state.select(Some(0));
            }
        }
        if !self.lib.entries.is_empty() {
            self.play_context.retain(|f| self.lib.entries.contains_key(f));
            self.upcoming.retain(|f| self.lib.entries.contains_key(f));
            self.queue.retain(|f| self.lib.entries.contains_key(f));
            if self.play_context.is_empty() {
                let mut k: Vec<String> = self.lib.entries.keys().cloned().collect();
                k.sort();
                self.play_context = k;
                let cur = self.player.current_file.clone();
                self.rebuild_upcoming(cur.as_deref());
            }
        }
        self.rebuild_track_list();
    }

    fn rebuild_upcoming(&mut self, current_file: Option<&str>) {
        let mut pool: Vec<String> = if !self.play_context.is_empty() {
            self.play_context
                .iter()
                .filter(|f| self.lib.entries.contains_key(*f))
                .cloned()
                .collect()
        } else {
            let mut k: Vec<String> = self.lib.entries.keys().cloned().collect();
            k.sort();
            k
        };
        self.upcoming.clear();
        if pool.is_empty() {
            return;
        }
        if self.shuffle {
            if let Some(cur) = current_file {
                pool.retain(|x| x != cur);
            }
            // Fisher-Yates shuffle so Queue shows exact upcoming shuffled order
            for i in (1..pool.len()).rev() {
                let j = self.next_rand(i + 1);
                pool.swap(i, j);
            }
            self.upcoming = pool.into();
        } else if let Some(cur) = current_file {
            if let Some(pos) = pool.iter().position(|x| x == cur) {
                for x in &pool[pos + 1..] {
                    self.upcoming.push_back(x.clone());
                }
                if self.repeat == RepeatMode::All {
                    for x in &pool[..pos] {
                        self.upcoming.push_back(x.clone());
                    }
                }
            } else {
                self.upcoming = pool.into();
            }
        } else {
            self.upcoming = pool.into();
        }
        if matches!(self.view, View::Queue) {
            self.rebuild_track_list();
        }
    }

    fn queue_is_focused(&self) -> bool {
        self.focus == Focus::QueuePane
            || (self.focus == Focus::Main && matches!(self.view, View::Queue))
    }

    fn recent_queue_entries(&self) -> Vec<RecentQueueEntry> {
        let mut out: Vec<RecentQueueEntry> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let current = self.player.current_file.as_deref();

        // 1. Live session history (most recent first)
        for fname in self.history.iter().rev() {
            if Some(fname.as_str()) == current {
                continue;
            }
            if let Some(e) = self.lib.entries.get(fname) {
                let key = names::title_key(&e.title, &e.artist);
                if seen.insert(key) {
                    out.push(RecentQueueEntry {
                        file: Some(fname.clone()),
                        title: e.title.clone(),
                        artist: e.artist.clone(),
                        album: e.album.clone(),
                        duration_sec: e.duration_sec,
                    });
                }
            }
        }

        // 2. Persistent listening history events (most recent first)
        for ev in self.stats.events.iter().rev() {
            if out.len() >= 50 {
                break;
            }
            let file = ev
                .filename
                .as_ref()
                .filter(|f| self.lib.entries.contains_key(*f))
                .cloned()
                .or_else(|| {
                    cache::find_cached_track(&self.lib, &ev.title, &ev.artist, ev.duration_sec, None)
                });
            if file.as_deref() == current {
                continue;
            }
            let key = names::title_key(&ev.title, &ev.artist);
            if seen.insert(key) {
                let (title, artist, album, duration_sec) = file
                    .as_ref()
                    .and_then(|f| self.lib.entries.get(f))
                    .map(|e| (e.title.clone(), e.artist.clone(), e.album.clone(), e.duration_sec))
                    .unwrap_or_else(|| {
                        (ev.title.clone(), ev.artist.clone(), ev.album.clone(), ev.duration_sec)
                    });
                out.push(RecentQueueEntry {
                    file,
                    title,
                    artist,
                    album,
                    duration_sec,
                });
            }
        }

        // 3. Fallback to recently used library tracks if no play events yet
        if out.is_empty() {
            let mut entries: Vec<&TrackEntry> = self
                .lib
                .entries
                .values()
                .filter(|e| e.last_used > 0 && Some(e.filename.as_str()) != current)
                .collect();
            entries.sort_by(|a, b| b.last_used.cmp(&a.last_used));
            for e in entries.into_iter().take(30) {
                let key = names::title_key(&e.title, &e.artist);
                if seen.insert(key) {
                    out.push(RecentQueueEntry {
                        file: Some(e.filename.clone()),
                        title: e.title.clone(),
                        artist: e.artist.clone(),
                        album: e.album.clone(),
                        duration_sec: e.duration_sec,
                    });
                }
            }
        }

        out
    }

    fn queue_selectable_targets(&self) -> Vec<QueueRowTarget> {
        match self.queue_tab {
            QueueTab::Queue => {
                let mut out = Vec::new();
                if let Some(cur) = self
                    .player
                    .current_file
                    .as_ref()
                    .filter(|f| self.lib.entries.contains_key(*f))
                {
                    out.push(QueueRowTarget::NowPlaying(cur.clone()));
                }
                for (i, f) in self.queue.iter().enumerate() {
                    if self.lib.entries.contains_key(f) {
                        out.push(QueueRowTarget::Manual(i));
                    }
                }
                for (i, f) in self.upcoming.iter().enumerate() {
                    if self.lib.entries.contains_key(f) {
                        out.push(QueueRowTarget::Upcoming(i));
                    }
                }
                out
            }
            QueueTab::RecentlyPlayed => self
                .recent_queue_entries()
                .into_iter()
                .map(QueueRowTarget::Recent)
                .collect(),
        }
    }

    fn clamp_queue_selection(&mut self) {
        let len = self.queue_selectable_targets().len();
        if len == 0 {
            self.queue_selected = None;
            self.queue_scroll = 0;
        } else if let Some(sel) = self.queue_selected {
            self.queue_selected = Some(sel.min(len - 1));
        }
    }

    fn move_queue_cursor(&mut self, delta: isize) {
        let len = self.queue_selectable_targets().len();
        if len == 0 {
            self.queue_selected = None;
            return;
        }
        let next = match self.queue_selected {
            Some(cur) => (cur as isize + delta).clamp(0, len.saturating_sub(1) as isize) as usize,
            None => {
                if delta >= 0 {
                    0
                } else {
                    len - 1
                }
            }
        };
        self.queue_selected = Some(next);
        self.queue_scroll_to_sel = true;
    }

    fn activate_queue_target(&mut self, target: QueueRowTarget) {
        match target {
            QueueRowTarget::NowPlaying(_) => {
                self.toggle_play_or_start();
            }
            QueueRowTarget::Manual(idx) => {
                if idx < self.queue.len() {
                    let mut picked = None;
                    for _ in 0..=idx {
                        picked = self.queue.pop_front();
                    }
                    if let Some(fname) = picked {
                        self.play_filename_internal(&fname, true, false);
                        self.rebuild_track_list();
                        self.clamp_queue_selection();
                    }
                }
            }
            QueueRowTarget::Upcoming(u_idx) => {
                if u_idx < self.upcoming.len() {
                    let mut picked = None;
                    for _ in 0..=u_idx {
                        picked = self.upcoming.pop_front();
                    }
                    if let Some(fname) = picked {
                        self.play_filename_internal(&fname, true, false);
                        if self.upcoming.is_empty() && self.repeat == RepeatMode::All {
                            self.rebuild_upcoming(Some(&fname));
                        }
                        self.rebuild_track_list();
                        self.clamp_queue_selection();
                    }
                }
            }
            QueueRowTarget::Recent(entry) => {
                if let Some(fname) = entry.file.filter(|f| self.lib.entries.contains_key(f)) {
                    self.play_filename_internal(&fname, true, false);
                    self.rebuild_track_list();
                } else {
                    let spec = SpotifyTrackSpec {
                        title: entry.title,
                        artist: entry.artist,
                        album: entry.album,
                        duration_sec: entry.duration_sec,
                        cover_url: None,
                    };
                    let mut job = Job::from_spec(&spec, None);
                    job.play = true;
                    self.request_track(job);
                }
            }
        }
    }

    fn remove_queue_target(&mut self, target: &QueueRowTarget) {
        match target {
            QueueRowTarget::Manual(idx) => {
                if *idx < self.queue.len() {
                    self.queue.remove(*idx);
                    self.rebuild_track_list();
                    self.clamp_queue_selection();
                    self.set_notice("Removed from queue");
                }
            }
            QueueRowTarget::Upcoming(u_idx) => {
                if *u_idx < self.upcoming.len() {
                    self.upcoming.remove(*u_idx);
                    self.rebuild_track_list();
                    self.clamp_queue_selection();
                    self.set_notice("Removed from Next from");
                }
            }
            _ => {}
        }
    }

    fn open_play_context_source(&mut self) {
        let src = self.play_context_source.clone();
        match src {
            PlayContextSource::AllTracks => {
                self.view = View::AllTracks;
                self.sidebar_state.select(Some(0));
                self.focus = Focus::Main;
                self.input_mode = InputMode::Normal;
                self.rebuild_track_list();
            }
            PlayContextSource::Liked => {
                self.view = View::Liked;
                self.sidebar_state.select(Some(1));
                self.focus = Focus::Main;
                self.input_mode = InputMode::Normal;
                self.rebuild_track_list();
            }
            PlayContextSource::Playlist(name) => {
                if let Some(idx) = self.lib.playlists.iter().position(|p| p.name == name) {
                    self.view = View::Playlist(idx);
                    self.focus = Focus::Main;
                    self.input_mode = InputMode::Normal;
                    self.rebuild_track_list();
                } else {
                    self.view = View::AllTracks;
                    self.focus = Focus::Main;
                    self.rebuild_track_list();
                }
            }
            PlayContextSource::Album { id, title, artist } => {
                if let Some(id) = id {
                    self.open_album_by_id(id, &title);
                } else {
                    self.open_album_by_name(&artist, &title);
                }
            }
            PlayContextSource::Artist { name, spotify_id } => {
                self.open_artist_profile(&name, spotify_id.as_deref());
            }
            PlayContextSource::SpotifyCollection(name) => {
                if let Some(idx) = self.lib.playlists.iter().position(|p| p.name == name) {
                    self.view = View::Playlist(idx);
                    self.focus = Focus::Main;
                    self.input_mode = InputMode::Normal;
                    self.rebuild_track_list();
                } else {
                    self.open_settings_view();
                }
            }
            PlayContextSource::Search(_) => {
                self.view = View::Search;
                self.focus = Focus::Main;
            }
        }
    }

    fn context_tracks_for_specs(&self, tracks: &[SpotifyTrackSpec]) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for tr in tracks {
            if let Some(fname) = cache::find_cached_track(&self.lib, &tr.title, &tr.artist, tr.duration_sec, None) {
                if seen.insert(fname.clone()) {
                    out.push(fname);
                }
            }
        }
        out
    }

    fn selected_track(&self) -> Option<String> {
        if self.queue_is_focused() {
            let targets = self.queue_selectable_targets();
            let sel = self.queue_selected?;
            return match targets.get(sel)? {
                QueueRowTarget::NowPlaying(f) => Some(f.clone()),
                QueueRowTarget::Manual(i) => self.queue.get(*i).cloned(),
                QueueRowTarget::Upcoming(i) => self.upcoming.get(*i).cloned(),
                QueueRowTarget::Recent(r) => r.file.clone(),
            };
        }
        match &self.view {
            View::AllTracks | View::Liked | View::Queue | View::Playlist(_) => self
                .track_state
                .selected()
                .and_then(|i| self.track_list.get(i))
                .cloned(),
            View::Album => {
                let det = self.album_detail.as_ref()?;
                let tr = det.tracks.get(self.album_track_state.selected()?)?;
                cache::find_cached_track(&self.lib, &tr.title, &tr.artist, tr.duration_sec, None)
            }
            View::Artist if self.artist_tab == ArtistTab::TopTracks => {
                let prof = self.artist_profile.as_ref()?;
                let tr = prof.top_tracks.get(self.artist_track_state.selected()?)?;
                cache::find_cached_track(&self.lib, &tr.title, &tr.artist, tr.duration_sec, None)
            }
            View::Search if self.search_tab == SearchTab::Songs => {
                let sr = self.search_results.get(self.search_state.selected()?)?;
                cache::find_cached_track(
                    &self.lib,
                    &sr.title,
                    &sr.uploader,
                    0,
                    Some(&sr.id),
                )
            }
            _ => None,
        }
    }

    fn cover_path_for(&self, fname: &str) -> Option<PathBuf> {
        self.lib
            .entries
            .get(fname)
            .and_then(|e| e.cover.as_deref())
            .map(|c| self.dir.join(c))
            .filter(|p| p.is_file())
    }

    fn play_filename(&mut self, fname: &str, record_history: bool) {
        match &self.view {
            View::AllTracks if !self.track_list.is_empty() => {
                self.play_context = self.track_list.clone();
                self.play_context_source = PlayContextSource::AllTracks;
            }
            View::Liked if !self.track_list.is_empty() => {
                self.play_context = self.track_list.clone();
                self.play_context_source = PlayContextSource::Liked;
            }
            View::Playlist(idx) if !self.track_list.is_empty() => {
                self.play_context = self.track_list.clone();
                let name = self
                    .lib
                    .playlists
                    .get(*idx)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| "Playlist".into());
                self.play_context_source = PlayContextSource::Playlist(name);
            }
            View::Album => {
                if let Some(det) = self.album_detail.clone() {
                    let saved = self.context_tracks_for_specs(&det.tracks);
                    if !saved.is_empty() {
                        self.play_context = saved;
                        self.play_context_source = PlayContextSource::Album {
                            id: Some(det.id),
                            title: det.title,
                            artist: det.artist,
                        };
                    }
                }
            }
            View::Artist => {
                if let Some(prof) = self.artist_profile.clone() {
                    let mut saved = self.context_tracks_for_specs(&prof.top_tracks);
                    let mut seen: HashSet<String> = saved.iter().cloned().collect();
                    let mut extra: Vec<String> = self
                        .lib
                        .entries
                        .values()
                        .filter(|e| names::same_artist(&e.artist, &prof.name))
                        .map(|e| e.filename.clone())
                        .collect();
                    extra.sort();
                    for f in extra {
                        if seen.insert(f.clone()) {
                            saved.push(f);
                        }
                    }
                    if !saved.is_empty() {
                        self.play_context = saved;
                        self.play_context_source = PlayContextSource::Artist {
                            name: prof.name,
                            spotify_id: prof.spotify_id,
                        };
                    }
                }
            }
            View::Settings => {
                if let Some(col) = self.spotify_open_col.clone() {
                    let saved = self.context_tracks_for_specs(&self.spotify_tracks);
                    if !saved.is_empty() {
                        self.play_context = saved;
                        self.play_context_source = match col.kind {
                            SpotifyCollectionKind::LikedSongs => PlayContextSource::Liked,
                            _ => PlayContextSource::SpotifyCollection(col.name),
                        };
                    }
                }
            }
            View::Search => {
                let mut saved = Vec::new();
                let mut seen = HashSet::new();
                for sr in &self.search_results {
                    if let Some(f) = cache::find_cached_track(
                        &self.lib,
                        &sr.title,
                        &sr.uploader,
                        0,
                        Some(&sr.id),
                    ) {
                        if seen.insert(f.clone()) {
                            saved.push(f);
                        }
                    }
                }
                if saved.len() > 1 {
                    self.play_context = saved;
                    self.play_context_source =
                        PlayContextSource::Search(self.last_search_query.clone());
                }
            }
            _ => {}
        }
        if self.play_context.is_empty() {
            let mut k: Vec<String> = self.lib.entries.keys().cloned().collect();
            k.sort();
            self.play_context = k;
            self.play_context_source = PlayContextSource::AllTracks;
        }
        self.play_when_ready = None;
        self.play_filename_internal(fname, record_history, true);
    }

    fn play_filename_internal(&mut self, fname: &str, record_history: bool, rebuild_up: bool) {
        let full = self.dir.join(fname);
        if !full.is_file() {
            self.set_notice(format!("File missing: {fname}"));
            return;
        }
        if record_history {
            if let Some(prev) = self.player.current_file.clone() {
                if prev != fname {
                    self.history.push(prev);
                    if self.history.len() > 64 {
                        self.history.remove(0);
                    }
                }
            }
        }
        self.xfade_begin();
        // Lyrics first, so the filter is in place before the first sample plays.
        self.refresh_lyrics_for(fname);
        self.refresh_cover_accent(Some(fname));
        self.cinema.cover_backdrop = None;
        if let Some(cover_path) = self.cover_path_for(fname) {
            let tx = self.tx.clone();
            let track_name = fname.to_string();
            thread::spawn(move || {
                if let Some(bg) = mood::BackdropImage::load_from_path(&cover_path) {
                    let _ = tx.send(WorkerMsg::CoverBackdropReady(track_name, bg));
                }
            });
        }
        if self.viz.spectrum_file.as_deref() != Some(fname) {
            self.viz.spectrum = None;
            self.viz.spectrum_file = Some(fname.to_string());
            let spec_path = full.clone();
            let spec_name = fname.to_string();
            let tx = self.tx.clone();
            thread::spawn(move || {
                let spec = visualizer::AudioSpectrum::extract(&spec_path);
                let _ = tx.send(WorkerMsg::SpectrumReady(spec_name, spec));
            });
        }
        let play_path = self.playback_path(fname);
        let encoding_51 = if self.lib.surround_51 && surround::available() && surround::needs_encode(&self.dir, fname) {
            self.surround_encoder.request(fname);
            true
        } else {
            false
        };
        match self.xfade_play(&play_path, fname) {
            Ok(()) => {
                self.ab_loop.clear();
                self.was_playing_file = true;
                self.smooth_pos = 0.0;
                self.loaded_at = Instant::now();
                self.last_pb_poll = self.loaded_at;
                self.seen_active = false;
                self.pb = PlaybackState {
                    active: true,
                    ..PlaybackState::default()
                };
                let label = self.edit(|lib| {
                    let e = lib.entries.get_mut(fname)?;
                    e.last_used = now_ts();
                    e.play_count = e.play_count.saturating_add(1);
                    Some(if e.artist.is_empty() {
                        e.title.clone()
                    } else {
                        format!("{} - {}", e.title, e.artist)
                    })
                });
                if let Some(label) = label {
                    let unfiltered = if self.lib.censor && self.lrc_lines.is_empty() {
                        "  (no lyrics yet: audio not censored)"
                    } else {
                        ""
                    };
                    let surround_note = if self.player.playing_surround {
                        "  [5.1 AC-3]"
                    } else if encoding_51 {
                        "  [AI 5.1 encoding...]"
                    } else {
                        ""
                    };
                    self.set_notice(format!("Playing: {label}{surround_note}{unfiltered}"));
                }
                self.start_listening_session(fname);
                if let Some(e) = self.lib.entries.get(fname).cloned() {
                    self.request_track_streams(&e.title, &e.artist, e.source_id.as_deref(), true);
                }
                if rebuild_up {
                    self.rebuild_upcoming(Some(fname));
                }
                self.prepare_next();
            }
            Err(e) => {
                self.set_notice(format!("Playback error: {e}"));
            }
        }
    }

    fn toggle_play_or_start(&mut self) {
        if self.pb.active {
            self.player.toggle_pause();
        } else if let Some(cur) = self.player.current_file.clone() {
            self.play_filename(&cur, false);
        } else if let Some(sel) = self.selected_track() {
            self.play_filename(&sel, true);
        } else if let Some(first) = self.track_list.first().cloned() {
            self.play_filename(&first, true);
        }
    }

    fn toggle_like(&mut self) {
        let playing = self.player.current_file.clone();
        let target = if self.focus == Focus::Main {
            self.selected_track().or(playing)
        } else {
            playing.or_else(|| self.selected_track())
        };
        let Some(fname) = target else { return };
        let done = self.edit(|lib| {
            let e = lib.entries.get_mut(&fname)?;
            e.liked = !e.liked;
            Some((e.liked, e.title.clone()))
        });
        if let Some((liked, title)) = done {
            self.rebuild_track_list();
            let st = if liked { "Liked (never auto-removed)" } else { "Unliked" };
            self.set_notice(format!("{st}: {title}"));
        }
    }

    fn is_artist_liked(&self, name: &str) -> bool {
        let target = name.trim().to_ascii_lowercase();
        self.lib
            .liked_artists
            .iter()
            .any(|a| a.name.trim().to_ascii_lowercase() == target)
    }

    fn toggle_like_current_artist(&mut self) {
        let Some(prof) = self.artist_profile.clone() else {
            return;
        };
        let target = prof.name.trim().to_ascii_lowercase();
        let entry = LikedArtist {
            name: prof.name.clone(),
            spotify_id: prof.spotify_id.clone(),
            image_url: prof.image_url.clone(),
        };
        let removed = self.edit(|lib| {
            let before = lib.liked_artists.len();
            lib.liked_artists
                .retain(|a| a.name.trim().to_ascii_lowercase() != target);
            if lib.liked_artists.len() != before {
                return true;
            }
            lib.liked_artists.push(entry);
            lib.liked_artists
                .sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
            false
        });
        self.set_notice(if removed {
            format!("Unfollowed {}", prof.name)
        } else {
            format!("Following {}", prof.name)
        });
    }

    fn prime_thumbs(&mut self, jobs: Vec<(String, String)>) {
        let mut missing = Vec::new();
        for (key, url) in jobs {
            if self.thumbs.contains_key(&key) {
                continue;
            }
            if let Some(path) = cached_remote_image(&key) {
                self.thumbs.insert(key, path);
            } else if !url.trim().is_empty() {
                missing.push((key, url));
            }
        }
        spawn_thumb_fetcher(missing, self.tx.clone());
    }

    fn artist_thumb_jobs(prof: &ArtistProfile) -> Vec<(String, String)> {
        let mut seen_urls = HashSet::new();
        let mut jobs = Vec::new();
        for t in &prof.top_tracks {
            if let Some(u) = &t.cover_url {
                if seen_urls.insert(u.clone()) {
                    jobs.push((format!("url:{u}"), u.clone()));
                }
            }
        }
        for al in &prof.albums {
            if let Some(u) = &al.cover_url {
                if seen_urls.insert(u.clone()) {
                    jobs.push((format!("url:{u}"), u.clone()));
                }
            }
        }
        jobs
    }

    fn show_artist_profile(&mut self, prof: ArtistProfile, avatar_path: Option<PathBuf>) {
        let n = prof.top_tracks.len();
        let al_n = prof.albums.len();
        let name = prof.name.clone();
        let jobs = Self::artist_thumb_jobs(&prof);
        self.artist_loading_name = None;
        self.artist_track_state
            .select(if n > 0 { Some(0) } else { None });
        self.artist_album_state
            .select(if al_n > 0 { Some(0) } else { None });
        self.artist_avatar_path = avatar_path.or_else(|| {
            let key = format!("artist-{}", prof.name);
            cached_remote_image(&key)
        });
        if self.artist_avatar_path.is_none() {
            if let Some(url) = prof.image_url.clone() {
                let key = format!("artist-{}", prof.name);
                let tx = self.tx.clone();
                let req_id = self.artist_req_id;
                let prof_clone = prof.clone();
                let lookup_name = prof.name.clone();
                let sp_id = prof.spotify_id.clone();
                thread::spawn(move || {
                    if let Some(path) = fetch_remote_image_to_temp(&url, &key) {
                        let _ = tx.send(WorkerMsg::ArtistLoaded(
                            req_id,
                            lookup_name,
                            sp_id,
                            Ok((prof_clone, Some(path))),
                        ));
                    }
                });
            }
        }
        let prof_name = prof.name.clone();
        let prof_sp_id = prof.spotify_id.clone();
        let top_artists: Vec<String> = prof
            .top_tracks
            .iter()
            .map(|t| t.artist.clone())
            .collect();
        self.artist_profile = Some(prof);
        self.prime_thumbs(jobs);
        self.request_artist_streams(&prof_name, prof_sp_id.as_deref(), true);
        for ar in top_artists {
            self.request_artist_streams(&ar, None, false);
        }
        self.set_notice(format!("Artist: {name} ({n} top tracks, {al_n} releases)"));
    }

    fn open_artist_profile(&mut self, raw_name: &str, known_spotify_id: Option<&str>) {
        self.open_artist_profile_inner(raw_name, known_spotify_id, false);
    }

    fn open_artist_profile_inner(
        &mut self,
        raw_name: &str,
        known_spotify_id: Option<&str>,
        force_refresh: bool,
    ) {
        let cleaned = clean_artist_name(raw_name);
        let direct_id =
            parse_spotify_artist_id(raw_name).or_else(|| known_spotify_id.map(|s| s.to_string()));
        if cleaned.is_empty() && direct_id.is_none() {
            self.status = "No artist metadata on this track".into();
            return;
        }
        let lookup = if direct_id.is_some() {
            raw_name.to_string()
        } else {
            cleaned.clone()
        };
        let label = if cleaned.is_empty() {
            "Spotify Artist".to_string()
        } else {
            cleaned.clone()
        };

        // Check if we already have a stored spotify_id for this liked artist
        let saved_id = direct_id.or_else(|| {
            self.lib
                .liked_artists
                .iter()
                .find(|a| a.name.eq_ignore_ascii_case(&label))
                .and_then(|a| a.spotify_id.clone())
        });

        self.artist_req_id += 1;
        let req_id = self.artist_req_id;

        self.view = View::Artist;
        self.focus = Focus::Main;
        self.input_mode = InputMode::Normal;
        self.artist_tab = ArtistTab::TopTracks;

        if !force_refresh {
            if let Some(cached) = self.meta_cache.get_artist(&lookup, saved_id.as_deref()).cloned() {
                self.busy = false;
                let avatar = cached_remote_image(&format!("artist-{}", cached.name));
                self.show_artist_profile(cached, avatar);
                return;
            }
        }

        self.artist_loading_name = Some(label.clone());
        self.artist_profile = None;
        self.artist_avatar_path = None;
        self.artist_track_state.select(None);
        self.artist_album_state.select(None);
        self.busy = true;
        self.status = format!("Loading Spotify profile for '{label}'...");

        let tx = self.tx.clone();
        let lookup_key = lookup.clone();
        let sp_id_key = saved_id.clone();
        thread::spawn(move || {
            let res = fetch_artist_profile(&lookup, saved_id.as_deref()).map(|prof| {
                // Download artist avatar atomically BEFORE sending ArtistLoaded so it's 100% race-free!
                let avatar_path = prof
                    .image_url
                    .as_deref()
                    .and_then(|u| fetch_remote_image_to_temp(u, &format!("artist-{}", prof.name)));
                (prof, avatar_path)
            });
            let _ = tx.send(WorkerMsg::ArtistLoaded(req_id, lookup_key, sp_id_key, res));
        });
    }

    fn set_notice(&mut self, msg: impl Into<String>) {
        self.status = msg.into();
        self.status_at = Instant::now();
    }

    fn recent_downloaded_tracks(&self, limit: usize) -> Vec<(String, String, String, u64)> {
        let mut items: Vec<(u64, String, String, String, u64)> = self
            .lib
            .entries
            .values()
            .map(|e| {
                let mtime = fs::metadata(self.dir.join(&e.filename))
                    .and_then(|m| m.modified())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).map_err(|_| io::Error::other("ts")))
                    .map(|d| d.as_secs())
                    .unwrap_or(e.last_used);
                (
                    mtime,
                    e.filename.clone(),
                    e.title.clone(),
                    clean_artist_name(&e.artist),
                    e.size_bytes,
                )
            })
            .collect();
        items.sort_by(|a, b| b.0.cmp(&a.0));
        items
            .into_iter()
            .take(limit)
            .map(|(_, f, t, a, sz)| (f, t, a, sz))
            .collect()
    }

    fn delete_track_by_filename(&mut self, fname: &str) {
        let title = self
            .lib
            .entries
            .get(fname)
            .map(|e| e.title.clone())
            .unwrap_or_else(|| fname.to_string());
        if self.player.current_file.as_deref() == Some(fname) {
            self.player.stop();
            self.was_playing_file = false;
        }
        remove_track_files(&self.dir, fname);
        self.edit(|lib| {
            lib.entries.remove(fname);
            for pl in &mut lib.playlists {
                pl.tracks.retain(|x| x != fname);
            }
        });
        self.queue.retain(|x| x != fname);
        self.upcoming.retain(|x| x != fname);
        self.play_context.retain(|x| x != fname);
        self.rebuild_track_list();
        self.set_notice(format!("Deleted '{title}'"));
    }

    fn open_genius_for_lyric(&mut self, lrc_idx: usize) {
        let Some(line) = self.lrc_lines.get(lrc_idx).cloned() else {
            return;
        };
        let Some(cur) = self.current_track_entry().cloned() else {
            return;
        };
        let song_key = format!("{}|{}", cur.artist, cur.title);
        if let Some(cached) = self.meta_cache.get_genius(&song_key).cloned() {
            self.show_genius_match(&cached, &line.text);
            return;
        }
        self.genius_popup = Some(GeniusPopup {
            song_title: format!("{} - {}", cur.title, clean_artist_name(&cur.artist)),
            lyric_line: line.text.clone(),
            fragment: String::new(),
            explanation: "Loading Genius explanation...".into(),
            url: String::new(),
            loading: true,
        });
        let title = cur.title.clone();
        let artist = cur.artist.clone();
        let lyric_text = line.text.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let res = fetch_song_annotations(&title, &artist);
            let _ = tx.send(WorkerMsg::GeniusLoaded(song_key, lyric_text, res));
        });
    }

    fn show_genius_match(&mut self, song: &GeniusSongAnnotations, lyric_line: &str) {
        if let Some(ann) = match_lyric_annotation(song, lyric_line) {
            self.genius_popup = Some(GeniusPopup {
                song_title: song.song_title.clone(),
                lyric_line: lyric_line.to_string(),
                fragment: ann.fragment.clone(),
                explanation: ann.explanation.clone(),
                url: song.song_url.clone(),
                loading: false,
            });
        } else {
            self.genius_popup = Some(GeniusPopup {
                song_title: song.song_title.clone(),
                lyric_line: lyric_line.to_string(),
                fragment: String::new(),
                explanation: format!(
                    "No Genius annotation found for this specific line ({} annotated bars on this song).",
                    song.items.len()
                ),
                url: song.song_url.clone(),
                loading: false,
            });
        }
    }

    fn filtered_artist_albums(&self) -> Vec<AlbumSummary> {
        let Some(prof) = &self.artist_profile else {
            return Vec::new();
        };
        prof.albums
            .iter()
            .filter(|a| match self.artist_tab {
                ArtistTab::TopTracks => false,
                ArtistTab::All => true,
                ArtistTab::Albums => a.record_type == "album" || a.record_type == "compile",
                ArtistTab::Eps => a.record_type == "ep",
                ArtistTab::Singles => a.record_type == "single",
            })
            .cloned()
            .collect()
    }

    fn filtered_search_albums(&self) -> Vec<AlbumSummary> {
        self.search_albums_list
            .iter()
            .filter(|a| match self.search_tab {
                SearchTab::Songs => false,
                SearchTab::AllReleases => true,
                SearchTab::Albums => a.record_type == "album" || a.record_type == "compile",
                SearchTab::Eps => a.record_type == "ep",
                SearchTab::Singles => a.record_type == "single",
            })
            .cloned()
            .collect()
    }

    fn show_album_detail(&mut self, det: AlbumDetail, cover_path: Option<PathBuf>) {
        let n = det.tracks.len();
        let title = det.title.clone();
        let thumb_jobs: Vec<(String, String)> = det
            .cover_url
            .as_ref()
            .map(|u| vec![(format!("url:{u}"), u.clone())])
            .unwrap_or_default();
        self.album_loading_name = None;
        self.album_track_state
            .select(if n > 0 { Some(0) } else { None });
        self.album_cover_path = cover_path.or_else(|| {
            let key = format!("album-{}", det.id);
            cached_remote_image(&key)
        });
        if self.album_cover_path.is_none() {
            if let Some(url) = det.cover_url.clone() {
                let key = format!("album-{}", det.id);
                let tx = self.tx.clone();
                let req_id = self.album_req_id;
                let det_clone = det.clone();
                thread::spawn(move || {
                    if let Some(path) = fetch_remote_image_to_temp(&url, &key) {
                        let _ = tx.send(WorkerMsg::AlbumLoaded(
                            req_id,
                            None,
                            Ok((det_clone, Some(path))),
                        ));
                    }
                });
            }
        }
        let det_artist = det.artist.clone();
        let track_artists: Vec<String> = det.tracks.iter().map(|t| t.artist.clone()).collect();
        self.album_detail = Some(det);
        self.prime_thumbs(thumb_jobs);
        self.request_artist_streams(&det_artist, None, true);
        for ar in track_artists {
            self.request_artist_streams(&ar, None, false);
        }
        self.set_notice(format!("Album: {title} ({n} tracks)"));
    }

    fn open_album_by_id(&mut self, album_id: u64, title: &str) {
        self.open_album_by_id_inner(album_id, title, false);
    }

    fn open_album_by_id_inner(&mut self, album_id: u64, title: &str, force_refresh: bool) {
        if !matches!(self.view, View::Album) {
            self.album_return_view = self.view.clone();
        }
        self.album_req_id += 1;
        let req_id = self.album_req_id;
        self.view = View::Album;
        self.focus = Focus::Main;
        self.input_mode = InputMode::Normal;

        if !force_refresh {
            if let Some(cached) = self.meta_cache.get_album_by_id(album_id).cloned() {
                self.busy = false;
                let cover = cached_remote_image(&format!("album-{}", cached.id));
                self.show_album_detail(cached, cover);
                return;
            }
        }

        self.album_loading_name = Some(title.to_string());
        self.album_detail = None;
        self.album_cover_path = None;
        self.album_track_state.select(None);
        self.busy = true;
        self.set_notice(format!("Loading '{title}'..."));

        let tx = self.tx.clone();
        thread::spawn(move || {
            let res = fetch_album_detail(album_id).map(|det| {
                let cover_path = det
                    .cover_url
                    .as_deref()
                    .and_then(|u| fetch_remote_image_to_temp(u, &format!("album-{}", det.id)));
                (det, cover_path)
            });
            let _ = tx.send(WorkerMsg::AlbumLoaded(req_id, None, res));
        });
    }

    fn open_album_by_name(&mut self, artist: &str, album: &str) {
        self.open_album_by_name_inner(artist, album, false);
    }

    fn open_album_by_name_inner(&mut self, artist: &str, album: &str, force_refresh: bool) {
        if !matches!(self.view, View::Album) {
            self.album_return_view = self.view.clone();
        }
        self.album_req_id += 1;
        let req_id = self.album_req_id;
        self.view = View::Album;
        self.focus = Focus::Main;
        self.input_mode = InputMode::Normal;

        if !force_refresh {
            if let Some(cached) = self.meta_cache.get_album_by_name(artist, album).cloned() {
                self.busy = false;
                let cover = cached_remote_image(&format!("album-{}", cached.id));
                self.show_album_detail(cached, cover);
                return;
            }
        }

        self.album_loading_name = Some(album.to_string());
        self.album_detail = None;
        self.album_cover_path = None;
        self.album_track_state.select(None);
        self.busy = true;
        self.set_notice(format!("Loading album '{album}'..."));

        let ar = artist.to_string();
        let al = album.to_string();
        let alias = Some((ar.clone(), al.clone()));
        let tx = self.tx.clone();
        thread::spawn(move || {
            let res = find_and_fetch_album_by_name(&ar, &al).map(|det| {
                let cover_path = det
                    .cover_url
                    .as_deref()
                    .and_then(|u| fetch_remote_image_to_temp(u, &format!("album-{}", det.id)));
                (det, cover_path)
            });
            let _ = tx.send(WorkerMsg::AlbumLoaded(req_id, alias, res));
        });
    }

    /// Opens the Album, EP, or Single containing a track (using known album metadata if present,
    /// otherwise resolving the track's release via Deezer).
    fn open_track_release(&mut self, artist: &str, title: &str, known_album: &str) {
        let known = known_album.trim();
        let cache_key = if !known.is_empty() {
            known.to_string()
        } else {
            format!("track:{}", title.trim())
        };
        if !matches!(self.view, View::Album) {
            self.album_return_view = self.view.clone();
        }
        self.album_req_id += 1;
        let req_id = self.album_req_id;
        self.view = View::Album;
        self.focus = Focus::Main;
        self.input_mode = InputMode::Normal;

        if let Some(cached) = self.meta_cache.get_album_by_name(artist, &cache_key).cloned() {
            self.busy = false;
            let cover = cached_remote_image(&format!("album-{}", cached.id));
            self.show_album_detail(cached, cover);
            return;
        }

        let display_name = if !known.is_empty() { known } else { title };
        self.album_loading_name = Some(display_name.to_string());
        self.album_detail = None;
        self.album_cover_path = None;
        self.album_track_state.select(None);
        self.busy = true;
        self.set_notice(format!("Opening release for '{title}'..."));

        let ar = artist.to_string();
        let ti = title.to_string();
        let al = known.to_string();
        let alias = Some((ar.clone(), cache_key));
        let tx = self.tx.clone();
        thread::spawn(move || {
            let res = find_and_fetch_album_for_track(&ar, &ti, &al).map(|det| {
                let cover_path = det
                    .cover_url
                    .as_deref()
                    .and_then(|u| fetch_remote_image_to_temp(u, &format!("album-{}", det.id)));
                (det, cover_path)
            });
            let _ = tx.send(WorkerMsg::AlbumLoaded(req_id, alias, res));
        });
    }

    fn open_selected_or_playing_artist(&mut self) {
        if matches!(self.view, View::Stats) {
            if let (Some(idx), Some(sum)) = (self.stats_list_state.selected(), self.stats_summary.as_ref()) {
                let name = match self.stats_tab {
                    StatsTab::Artists => sum.top_artists.get(idx).map(|a| a.name.clone()),
                    StatsTab::Tracks => sum.top_tracks.get(idx).map(|t| t.artist.clone()),
                    StatsTab::Albums => sum.top_albums.get(idx).map(|a| a.artist.clone()),
                    StatsTab::History => sum.recent_events.get(idx).map(|e| e.artist.clone()),
                    StatsTab::Overview => None,
                };
                if let Some(a) = name.filter(|s| !s.trim().is_empty()) {
                    self.open_artist_profile(&a, None);
                    return;
                }
            }
        }
        if matches!(self.view, View::Album) {
            if let Some(det) = self.album_detail.clone() {
                if !det.artist.trim().is_empty() {
                    self.open_artist_profile(&det.artist, None);
                    return;
                }
            }
        }
        if matches!(self.input_mode, InputMode::SearchResults) || matches!(self.view, View::Search) {
            if self.search_tab == SearchTab::Songs {
                if let Some(i) = self.search_state.selected() {
                    if let Some(item) = self.search_results.get(i).cloned() {
                        self.open_artist_profile(&item.uploader, None);
                        return;
                    }
                }
            } else {
                let albums = self.filtered_search_albums();
                if let Some(i) = self.search_album_state.selected() {
                    if let Some(al) = albums.get(i) {
                        if !al.artist.trim().is_empty() {
                            self.open_artist_profile(&al.artist, None);
                            return;
                        }
                    }
                }
            }
        }
        if matches!(self.view, View::Settings) && self.spotify_open_col.is_some() {
            if let Some(i) = self.spotify_track_state.selected() {
                if let Some(tr) = self.spotify_tracks.get(i).cloned() {
                    self.open_artist_profile(&tr.artist, None);
                    return;
                }
            }
        }
        if let Some(fname) = self.selected_track() {
            if let Some(e) = self.lib.entries.get(&fname) {
                if !e.artist.trim().is_empty() {
                    let a = e.artist.clone();
                    self.open_artist_profile(&a, None);
                    return;
                }
            }
        }
        if let Some(e) = self.current_track_entry() {
            if !e.artist.trim().is_empty() {
                let a = e.artist.clone();
                self.open_artist_profile(&a, None);
                return;
            }
        }
        self.status = "No artist name available for this item".into();
    }

    fn refresh_lyrics_for(&mut self, fname: &str) {
        if self.lrc_file.as_deref() == Some(fname) {
            return;
        }
        self.lrc_lines = load_lrc(&self.dir, fname, None);
        self.lrc_file = Some(fname.to_string());
        self.lyrics_scroll_offset = 0;
        self.apply_censor();

        let dir = self.dir.clone();
        let tx = self.tx.clone();
        let file = fname.to_string();
        if self.lrc_lines.is_empty() {
            // Older downloads may have no lyrics yet.
            if let Some(e) = self.lib.entries.get(fname).cloned() {
                thread::spawn(move || {
                    let stem = file.rsplit_once('.').map(|(s, _)| s).unwrap_or(&file);
                    if downloader::fetch_lyrics_auto(&dir, stem, &e.title, &e.artist, e.duration_sec) {
                        let _ = tx.send(WorkerMsg::LyricsFetched(file, true));
                    }
                });
            }
            return;
        }
        let already_aligned = self.lrc_lines.iter().any(|l| l.aligned);
        if !already_aligned && sync::available() {
            self.aligner.request(fname);
        }
        // Analyze real audio vocal envelope in background:
        // - For unaligned tracks: matches word & adlib timing + vocal sustain drags
        // - For Whisper-aligned tracks: preserves exact Whisper timings + applies vocal sustain drags
        thread::spawn(move || {
            if let Some(env) = AudioEnvelope::extract(&dir.join(&file)) {
                let enriched = load_lrc(&dir, &file, Some(&env));
                if !enriched.is_empty() {
                    let _ = tx.send(WorkerMsg::LyricsAligned(file, enriched));
                }
            }
        });
    }

    fn adjust_lrc_offset(&mut self, delta_ms: Option<i32>) {
        let Some(fname) = self.player.current_file.clone() else {
            return;
        };
        let off = self.edit(|lib| {
            let e = lib.entries.get_mut(&fname)?;
            e.lrc_offset_ms = match delta_ms {
                Some(d) => (e.lrc_offset_ms + d).clamp(-5000, 5000),
                None => 0,
            };
            Some(e.lrc_offset_ms)
        });
        if let Some(off) = off {
            self.apply_censor();
            self.set_notice(format!("Lyrics offset {:+.2}s", off as f64 / 1000.0));
        }
    }

    fn adjust_cache_limit(&mut self, delta_mb: i64) {
        let cur_mb = (self.max_bytes / 1_048_576) as i64;
        let next_mb = (cur_mb + delta_mb).clamp(100, 10_000) as u64;
        self.max_bytes = next_mb * 1_048_576;
        self.edit(|lib| lib.max_cache_mb = Some(next_mb));
        self.status = format!("Cache limit set to {} MB (saved)", next_mb);
    }

    /// Changes speed or pitch, saves it and applies it to what is playing.
    fn change_tune(&mut self, change: impl FnOnce(&mut tempo::Tune)) {
        let tune = self.edit(|lib| {
            change(&mut lib.tune);
            lib.tune
        });
        if !self.player.set_tune(tune) {
            self.set_notice("mpv rejected the speed / pitch change (needs mpv 0.40 or newer)");
            return;
        }
        self.set_notice(format!(
            "Speed {}  ·  pitch {}  ({})",
            tune.speed_label(),
            tune.pitch_label(),
            if tune.linked { "linked" } else { "independent" }
        ));
    }

    /// Muffles the explicit words of the loaded song (or lifts the filter).
    fn apply_censor(&mut self) {
        let ranges = if self.lib.censor {
            let nudge = self
                .lrc_file
                .as_ref()
                .and_then(|f| self.lib.entries.get(f))
                .map(|e| e.lrc_offset_ms as f64 / 1000.0)
                .unwrap_or(0.0);
            self.censor.audio_ranges(&self.lrc_lines, nudge)
        } else {
            Vec::new()
        };
        if !self.player.set_censored(ranges, self.lib.censor_style) {
            self.set_notice("Censor filter failed: mpv rejected the audio filter");
        }
    }

    /// Time the next song's words in the background before it starts.
    fn playback_path(&self, fname: &str) -> PathBuf {
        if self.lib.surround_51 && surround::has_ac3(&self.dir, fname) {
            surround::ac3_path(&self.dir, fname)
        } else {
            self.dir.join(fname)
        }
    }

    fn toggle_surround_51(&mut self) {
        if !self.lib.surround_51 && !surround::available() {
            self.start_surround_setup();
            return;
        }
        let on = self.edit(|lib| {
            lib.surround_51 = !lib.surround_51;
            lib.surround_51
        });
        if let Some(cur) = self.player.current_file.clone() {
            if on {
                if surround::has_ac3(&self.dir, &cur) {
                    let target = surround::ac3_path(&self.dir, &cur);
                    let pos = self.smooth_pos.max(self.pb.pos);
                    if self.player.swap_file_preserve_pos(&target, &cur, pos, self.pb.paused).is_ok() {
                        self.set_notice("AI 5.1 Surround ON — playing Dolby Digital 5.1 AC-3");
                    }
                } else {
                    self.surround_encoder.request(&cur);
                    self.set_notice("AI 5.1 Surround ON — separating stems & encoding 5.1 AC-3...");
                }
                self.prepare_next();
            } else {
                if self.player.playing_surround {
                    let target = self.dir.join(&cur);
                    let pos = self.smooth_pos.max(self.pb.pos);
                    let _ = self.player.swap_file_preserve_pos(&target, &cur, pos, self.pb.paused);
                }
                self.set_notice("AI 5.1 Surround OFF — restored stereo playback");
            }
        } else {
            self.set_notice(if on {
                "AI 5.1 Surround ON — tracks will play in Dolby Digital 5.1 AC-3"
            } else {
                "AI 5.1 Surround OFF"
            });
        }
    }

    fn start_surround_setup(&mut self) {
        if self.busy || surround::available() {
            return;
        }
        self.busy = true;
        self.set_notice("Installing AI 5.1 Surround (HTDemucs 6-stem + PyTorch CUDA)...");
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(WorkerMsg::SurroundSetupDone(surround::setup()));
        });
    }

    fn prepare_next(&mut self) {
        let next = self.queue.front().or_else(|| self.upcoming.front());
        if let Some(file) = next {
            if sync::available() && sync::needs_alignment(&self.dir, file) {
                self.aligner.request_later(file);
            }
            if self.lib.surround_51 && surround::available() && surround::needs_encode(&self.dir, file) {
                self.surround_encoder.request_later(file);
            }
        }
    }

    fn cycle_censor_style(&mut self) {
        let style = self.edit(|lib| {
            lib.censor_style = lib.censor_style.next();
            lib.censor_style
        });
        self.apply_censor();
        self.set_notice(format!("Censored words sound: {}", style.label()));
    }

    fn toggle_censor(&mut self) {
        let on = self.edit(|lib| {
            lib.censor = !lib.censor;
            lib.censor
        });
        self.censor = censor::Censor::load();
        self.apply_censor();
        self.prepare_next();
        self.set_notice(if on {
            "Censor filter on: explicit words are starred out and softened"
        } else {
            "Censor filter off"
        });
    }

    pub fn eq_fade_ms(&self) -> u16 {
        self.lib.eq_fade_ms.unwrap_or(DEFAULT_EQ_FADE_MS).min(MAX_FADE_MS)
    }

    pub fn fx_fade_ms(&self) -> u16 {
        self.lib.fx_fade_ms.unwrap_or(DEFAULT_FX_FADE_MS).min(MAX_FADE_MS)
    }

    /// Hands the saved transition times to the player.
    fn apply_fade_times(&mut self) {
        self.player.set_transition_ms(self.eq_fade_ms() as u32, self.fx_fade_ms() as u32);
    }

    /// Longer / shorter EQ (`eq` = true) or Audio FX transition, in steps of 100 ms.
    fn fade_step(&mut self, eq: bool, delta: i8) {
        let cur = if eq { self.eq_fade_ms() } else { self.fx_fade_ms() } as i32;
        let v = (cur + delta as i32 * FADE_STEP_MS as i32).clamp(0, MAX_FADE_MS as i32) as u16;
        self.edit(|lib| {
            if eq {
                lib.eq_fade_ms = Some(v);
            } else {
                lib.fx_fade_ms = Some(v);
            }
        });
        self.apply_fade_times();
        self.set_notice(format!(
            "{} transition: {}",
            if eq { "Equalizer" } else { "Audio FX" },
            fade_label(v)
        ));
    }

    fn change_eq(&mut self, edit_eq: impl FnOnce(&mut eq::Equalizer)) {
        let eq = self.edit(|lib| {
            lib.eq = lib.eq.sanitized();
            edit_eq(&mut lib.eq);
            lib.eq
        });
        if self.player.set_eq(eq) {
            let label = eq.active_preset_name();
            self.set_notice(if eq.enabled {
                format!("Equalizer: {label}")
            } else {
                "Equalizer: Off".into()
            });
        } else {
            self.set_notice("Equalizer failed: mpv rejected the audio filter");
        }
    }

    fn change_dsp(&mut self, edit_dsp: impl FnOnce(&mut dsp::AudioDsp), notice: impl Into<String>) {
        let dsp = self.edit(|lib| {
            edit_dsp(&mut lib.dsp);
            lib.dsp
        });
        if self.player.set_dsp(dsp) {
            self.set_notice(notice);
        } else {
            self.set_notice("Audio FX failed: mpv rejected the filter");
        }
    }

    fn apply_audio_vibe(&mut self, vibe: dsp::AudioVibe) {
        let (dsp, tune, eq) = self.edit(|lib| {
            vibe.apply(&mut lib.dsp, &mut lib.tune, &mut lib.eq);
            (lib.dsp, lib.tune, lib.eq)
        });
        if self.player.set_vibe(eq, dsp, tune) {
            self.set_notice(format!("Audio vibe: {}", vibe.label()));
        } else {
            self.set_notice(format!("Audio vibe '{}' partially applied", vibe.label()));
        }
    }

    fn set_theme_preset(&mut self, preset: theme::ThemePreset) {
        self.edit(|lib| lib.theme_preset = preset);
        self.base_theme = theme::Theme::for_preset(preset);
        self.refresh_effective_theme();
        self.set_notice(format!("Theme: {}", preset.label()));
    }

    fn set_volume_saved(&mut self, vol: i32) {
        let clamped = vol.clamp(0, 100);
        if clamped > 0 {
            self.muted_volume = None;
        }
        self.player.set_volume(clamped);
        self.edit(|lib| lib.volume = Some(clamped));
    }

    fn toggle_mute(&mut self) {
        if let Some(prev) = self.muted_volume.take() {
            let v = prev.clamp(5, 100);
            self.player.set_volume(v);
            self.edit(|lib| lib.volume = Some(v));
            self.set_notice(format!("Unmuted ({v}%)"));
        } else {
            let prev = self.player.volume.max(15);
            self.muted_volume = Some(prev);
            self.player.set_volume(0);
            self.set_notice("Muted (M to restore)");
        }
    }

    fn jump_to_playing(&mut self) {
        let Some(cur) = self.player.current_file.clone() else {
            self.set_notice("Nothing playing right now");
            return;
        };
        if !matches!(self.view, View::AllTracks | View::Liked | View::Playlist(_) | View::Queue) {
            self.view = View::AllTracks;
            self.sidebar_state.select(Some(0));
            self.rebuild_track_list();
        }
        if let Some(pos) = self.track_list.iter().position(|f| f == &cur) {
            self.track_state.select(Some(pos));
            self.focus = Focus::Main;
            self.set_notice("Jumped to currently playing track");
        } else {
            self.library_filter.clear();
            self.view = View::AllTracks;
            self.sidebar_state.select(Some(0));
            self.rebuild_track_list();
            if let Some(pos) = self.track_list.iter().position(|f| f == &cur) {
                self.track_state.select(Some(pos));
                self.focus = Focus::Main;
                self.set_notice("Jumped to playing track in All Tracks");
            }
        }
    }

    fn reorder_queue_selected(&mut self, delta: isize) {
        if !self.queue_is_focused() || self.queue_tab != QueueTab::Queue {
            return;
        }
        let targets = self.queue_selectable_targets();
        let Some(sel) = self.queue_selected else {
            return;
        };
        let Some(target) = targets.get(sel).cloned() else {
            return;
        };
        match target {
            QueueRowTarget::Manual(idx) => {
                let qlen = self.queue.len();
                let dst = (idx as isize + delta).clamp(0, qlen.saturating_sub(1) as isize) as usize;
                if dst != idx {
                    self.queue.swap(idx, dst);
                    self.rebuild_track_list();
                    let offset = sel.saturating_sub(idx);
                    self.queue_selected = Some(offset + dst);
                    self.queue_scroll_to_sel = true;
                }
            }
            QueueRowTarget::Upcoming(u_idx) => {
                let ulen = self.upcoming.len();
                let dst = (u_idx as isize + delta).clamp(0, ulen.saturating_sub(1) as isize) as usize;
                if dst != u_idx {
                    self.upcoming.swap(u_idx, dst);
                    self.rebuild_track_list();
                    let offset = sel.saturating_sub(u_idx);
                    self.queue_selected = Some(offset + dst);
                    self.queue_scroll_to_sel = true;
                }
            }
            _ => {}
        }
    }

    fn open_command_palette(&mut self) {
        self.input_buf.clear();
        self.show_downloads_menu = false;
        self.show_help = false;
        self.genius_popup = None;
        self.palette_state.select(Some(0));
        self.input_mode = InputMode::CommandPalette;
    }

    fn palette_entries(&self) -> Vec<(String, String, ButtonAction)> {
        let mut all: Vec<(String, String, ButtonAction)> = Vec::new();

        // 1. Audio Vibes (one-click DSP + Speed + EQ combos)
        for vibe in dsp::AudioVibe::ALL {
            all.push((
                "VIBE".into(),
                format!("Audio Vibe: {}", vibe.label()),
                ButtonAction::AudioVibe(vibe),
            ));
        }

        // 2. Real-time Audio DSP Rack
        all.push((
            "DSP".into(),
            format!("Reverb: cycle (now {})", self.lib.dsp.reverb.label()),
            ButtonAction::CycleReverb,
        ));
        all.push((
            "DSP".into(),
            format!(
                "AI 5.1 Surround (Dolby Digital AC-3): toggle (now {})",
                if self.lib.surround_51 { "ON" } else { "OFF" }
            ),
            ButtonAction::ToggleSurround51,
        ));
        all.push((
            "DSP".into(),
            format!(
                "8D Spatial Audio: toggle (now {})",
                if self.lib.dsp.spatial_8d { "ON" } else { "OFF" }
            ),
            ButtonAction::Toggle8D,
        ));
        all.push((
            "DSP".into(),
            format!("Stereo Space: cycle (now {})", self.lib.dsp.stereo.label()),
            ButtonAction::CycleStereo,
        ));
        for (d, word) in [(1i8, "less"), (-1, "more")] {
            all.push((
                "DSP".into(),
                format!("Underwater: {word} muffled (cutoff now {} Hz)", self.lib.dsp.uw_cutoff_hz),
                ButtonAction::UwCutoff(d),
            ));
        }
        for (d, word) in [(1i8, "more"), (-1, "less")] {
            all.push((
                "DSP".into(),
                format!("Underwater: {word} warmth (now +{} dB)", self.lib.dsp.uw_warmth_db),
                ButtonAction::UwWarmth(d),
            ));
        }
        all.push((
            "DSP".into(),
            format!("Tone Filter: cycle (now {})", self.lib.dsp.tone.label()),
            ButtonAction::CycleToneFilter,
        ));
        all.push((
            "DSP".into(),
            format!(
                "Karaoke Vocal Cut: toggle (now {})",
                if self.lib.dsp.vocal_cut { "ON" } else { "OFF" }
            ),
            ButtonAction::ToggleVocalCut,
        ));
        all.push((
            "DSP".into(),
            format!(
                "Loudness Normalizer: toggle (now {})",
                if self.lib.dsp.normalize { "ON" } else { "OFF" }
            ),
            ButtonAction::ToggleNormalize,
        ));
        all.push(("DSP".into(), "Reset Audio DSP Effects".into(), ButtonAction::DspReset));
        all.push((
            "DSP".into(),
            format!("EQ transition: longer (now {})", fade_label(self.eq_fade_ms())),
            ButtonAction::EqFadeStep(1),
        ));
        all.push((
            "DSP".into(),
            format!("EQ transition: shorter (now {})", fade_label(self.eq_fade_ms())),
            ButtonAction::EqFadeStep(-1),
        ));
        all.push((
            "DSP".into(),
            format!("Audio FX transition: longer (now {})", fade_label(self.fx_fade_ms())),
            ButtonAction::FxFadeStep(1),
        ));
        all.push((
            "DSP".into(),
            format!("Audio FX transition: shorter (now {})", fade_label(self.fx_fade_ms())),
            ButtonAction::FxFadeStep(-1),
        ));
        all.push((
            "QOL".into(),
            format!("Crossfade: longer (now {})", self.crossfade_label()),
            ButtonAction::CrossfadeStep(1),
        ));
        all.push((
            "QOL".into(),
            format!("Crossfade: shorter (now {})", self.crossfade_label()),
            ButtonAction::CrossfadeStep(-1),
        ));
        all.push((
            "QOL".into(),
            format!(
                "Crossfade smart mix (beat, key, intro/outro): toggle (now {})",
                if self.crossfade_smart() { "ON" } else { "OFF" }
            ),
            ButtonAction::ToggleCrossfadeSmart,
        ));
        all.push((
            "QOL".into(),
            format!(
                "Crossfade beatmatch (sync tempo, swap bass): toggle (now {})",
                if self.crossfade_beatmatch() { "ON" } else { "OFF" }
            ),
            ButtonAction::ToggleCrossfadeBeatmatch,
        ));

        // 3. QoL Controls
        all.push((
            "QOL".into(),
            format!(
                "A-B Loop: step ({})",
                self.ab_loop.badge().unwrap_or_else(|| "off".into())
            ),
            ButtonAction::StepAbLoop,
        ));
        if self.ab_loop.a.is_some() {
            all.push(("QOL".into(), "A-B Loop: clear".into(), ButtonAction::ClearAbLoop));
        }
        all.push((
            "QOL".into(),
            format!(
                "Sleep Timer: cycle ({})",
                self.sleep_timer.badge().unwrap_or_else(|| "off".into())
            ),
            ButtonAction::CycleSleepTimer,
        ));
        all.push(("QOL".into(), "Sleep Timer: End of current track".into(), ButtonAction::SetSleepEndOfTrack));
        all.push(("QOL".into(), "Sleep Timer: 15 minutes".into(), ButtonAction::SetSleepMinutes(15)));
        all.push(("QOL".into(), "Sleep Timer: 30 minutes".into(), ButtonAction::SetSleepMinutes(30)));
        all.push(("QOL".into(), "Sleep Timer: 60 minutes".into(), ButtonAction::SetSleepMinutes(60)));
        all.push(("QOL".into(), "Sleep Timer: Off".into(), ButtonAction::SetSleepMinutes(0)));
        all.push((
            "QOL".into(),
            format!("Sort Library: cycle (now {})", self.lib.sort_order.label()),
            ButtonAction::CycleSort,
        ));
        all.push(("QOL".into(), "Filter Library Tracks".into(), ButtonAction::StartLibraryFilter));
        if !self.library_filter.is_empty() {
            all.push(("QOL".into(), "Clear Library Filter".into(), ButtonAction::ClearLibraryFilter));
        }
        all.push(("QOL".into(), "Jump to Currently Playing Track".into(), ButtonAction::JumpToPlaying));
        all.push((
            "QOL".into(),
            if self.muted_volume.is_some() {
                "Unmute Audio".into()
            } else {
                "Mute Audio".into()
            },
            ButtonAction::ToggleMute,
        ));
        all.push(("QOL".into(), "Keybinds & Shortcuts Cheat Sheet".into(), ButtonAction::ToggleHelp));
        all.push(("QOL".into(), "Toggle Spotify Queue Panel".into(), ButtonAction::ToggleQueuePane));
        all.push(("QOL".into(), "Open Full Queue View".into(), ButtonAction::OpenQueue));
        all.push(("QOL".into(), "Clear Queue (Next in queue)".into(), ButtonAction::ClearQueue));

        // 4. Views & Modes
        all.push(("STATS".into(), "Open Listening Stats & Wrapped Overview".into(), ButtonAction::OpenStats));
        all.push(("STATS".into(), "Stats: Top Artists".into(), ButtonAction::StatsTab(StatsTab::Artists)));
        all.push(("STATS".into(), "Stats: Top Tracks".into(), ButtonAction::StatsTab(StatsTab::Tracks)));
        all.push(("STATS".into(), "Stats: Top Albums".into(), ButtonAction::StatsTab(StatsTab::Albums)));
        all.push(("STATS".into(), "Stats: Recent Listening History".into(), ButtonAction::StatsTab(StatsTab::History)));
        all.push(("STATS".into(), "Stats: Range -> Today".into(), ButtonAction::StatsRange(stats::StatsRange::Today)));
        all.push(("STATS".into(), "Stats: Range -> 7 Days".into(), ButtonAction::StatsRange(stats::StatsRange::Days7)));
        all.push(("STATS".into(), "Stats: Range -> 30 Days".into(), ButtonAction::StatsRange(stats::StatsRange::Days30)));
        all.push(("STATS".into(), "Stats: Range -> All Time".into(), ButtonAction::StatsRange(stats::StatsRange::AllTime)));
        if self.scrobble.lastfm.is_connected() {
            all.push((
                "SCROB".into(),
                format!(
                    "Last.fm Scrobbling ({}): toggle (now {})",
                    self.scrobble.lastfm.username,
                    if self.scrobble.lastfm.enabled { "ON" } else { "OFF" }
                ),
                ButtonAction::LastFmToggle,
            ));
            all.push(("SCROB".into(), "Open Last.fm Profile in Browser".into(), ButtonAction::LastFmOpenProfile));
            all.push(("SCROB".into(), "Disconnect Last.fm".into(), ButtonAction::LastFmLogout));
        } else {
            all.push(("SCROB".into(), "Connect Last.fm Account (Scrobble & Wrapped)".into(), ButtonAction::LastFmLoginPrompt));
            all.push(("SCROB".into(), "Get Free Last.fm API Key (Browser)".into(), ButtonAction::LastFmCreateKey));
        }
        if self.scrobble.listenbrainz.is_connected() {
            all.push((
                "SCROB".into(),
                format!(
                    "ListenBrainz Scrobbling ({}): toggle (now {})",
                    self.scrobble.listenbrainz.username,
                    if self.scrobble.listenbrainz.enabled { "ON" } else { "OFF" }
                ),
                ButtonAction::ListenBrainzToggle,
            ));
            all.push(("SCROB".into(), "Open ListenBrainz Profile in Browser".into(), ButtonAction::ListenBrainzOpenProfile));
            all.push(("SCROB".into(), "Disconnect ListenBrainz".into(), ButtonAction::ListenBrainzLogout));
        } else {
            all.push(("SCROB".into(), "Connect ListenBrainz (1-Paste Token)".into(), ButtonAction::ListenBrainzLoginPrompt));
            all.push(("SCROB".into(), "Get ListenBrainz User Token (Browser)".into(), ButtonAction::ListenBrainzGetToken));
        }
        if self.scrobble.total_pending() > 0 {
            all.push((
                "SCROB".into(),
                format!("Retry {} Pending Offline Scrobbles", self.scrobble.total_pending()),
                ButtonAction::FlushScrobbles,
            ));
        }
        all.push(("VIEW".into(), "Open EQ & Visualizer Studio".into(), ButtonAction::OpenVisualizer));
        all.push(("VIEW".into(), "Open Cinema Kinetic Lyrics".into(), ButtonAction::OpenCinema));
        for mode in visualizer::VizMode::ALL {
            all.push((
                "VIZ".into(),
                format!("Visualizer Mode: {}", mode.label()),
                ButtonAction::VizMode(mode),
            ));
        }
        for style in cinema::CinemaStyle::ALL {
            all.push((
                "CINE".into(),
                format!("Cinema Camera: {}", style.label()),
                ButtonAction::CinemaStyle(style),
            ));
        }

        // 5. Color Themes
        for preset in theme::ThemePreset::ALL {
            let mark = if self.lib.theme_preset == preset { " *" } else { "" };
            all.push((
                "THEME".into(),
                format!("Theme: {}{mark}", preset.label()),
                ButtonAction::ThemePreset(preset),
            ));
        }

        // 6. Visual Effects & Presets
        for preset in [
            effects::EffectPreset::Minimal,
            effects::EffectPreset::Studio,
            effects::EffectPreset::Cinema,
            effects::EffectPreset::MonoConsole,
        ] {
            all.push((
                "FX".into(),
                format!("Visual Preset: {}", preset.label()),
                ButtonAction::EffectPreset(preset),
            ));
        }
        for id in effects::EffectId::ALL {
            let state = if self.lib.effects.get(id) { "ON" } else { "OFF" };
            all.push((
                "FX".into(),
                format!("Effect: {} [{state}]", id.name()),
                ButtonAction::ToggleEffect(id),
            ));
        }

        // 7. EQ Presets
        for (idx, p) in eq::PRESETS.iter().enumerate() {
            all.push(("EQ".into(), format!("EQ Preset: {}", p.name), ButtonAction::EqPreset(idx)));
        }

        let query = self.input_buf.trim();
        if query.is_empty() {
            return all;
        }
        let mut scored: Vec<(i32, (String, String, ButtonAction))> = all
            .into_iter()
            .filter_map(|item| {
                let hay = format!("{} {}", item.0, item.1);
                qol::fuzzy_score(&hay, query).map(|s| (s, item))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0));
        scored.into_iter().map(|(_, item)| item).collect()
    }

    fn set_viz_mode(&mut self, mode: visualizer::VizMode) {
        self.edit(|lib| {
            lib.viz_mode = mode;
        });
        self.set_notice(format!("Visualizer: {}", mode.label()));
    }

    fn open_visualizer_view(&mut self) {
        if matches!(self.view, View::Visualizer) {
            self.view = View::AllTracks;
            self.focus = Focus::Main;
            self.input_mode = InputMode::Normal;
            self.rebuild_track_list();
        } else {
            self.view = View::Visualizer;
            self.focus = Focus::Main;
            self.input_mode = InputMode::Normal;
        }
    }

    fn open_cinema_view(&mut self) {
        if matches!(self.view, View::Cinema) {
            self.view = View::AllTracks;
            self.focus = Focus::Main;
            self.input_mode = InputMode::Normal;
            self.rebuild_track_list();
        } else {
            self.view = View::Cinema;
            self.focus = Focus::Main;
            self.input_mode = InputMode::Normal;
        }
    }

    fn start_hyper_analyze(&mut self) {
        if self.hyper_running.is_some() {
            self.set_notice("Hyper-Analyze is already running…");
            return;
        }
        let Some(fname) = self.lrc_file.clone().or_else(|| self.player.current_file.clone()) else {
            self.set_notice("Play a song first, then Hyper-Analyze it");
            return;
        };
        if self.lrc_lines.is_empty() {
            self.set_notice("Hyper-Analyze needs synced lyrics for this song");
            return;
        }
        self.set_notice("Re-running Hyper-Analyze on this song…");
        self.spawn_hyper(fname, true);
    }

    /// Analyze one song in the background (raw lyrics from disk, plan saved next to it).
    fn spawn_hyper(&mut self, fname: String, manual: bool) {
        let dir = self.dir.clone();
        let tx = self.tx.clone();
        self.hyper_running = Some(fname.clone());
        thread::spawn(move || {
            let lines = load_lrc(&dir, &fname, None);
            let res = if lines.is_empty() {
                Err("no synced lyrics".to_string())
            } else if let (false, Some(plan)) = (manual, hyper::load(&dir, &fname, &lines)) {
                Ok(plan)
            } else {
                hyper::analyze(&dir.join(&fname), &lines).inspect(|plan| {
                    let _ = hyper::save(&dir, &fname, plan, &lines);
                })
            };
            let _ = tx.send(WorkerMsg::HyperDone(fname, res, manual));
        });
    }

    /// Auto Hyper-Analyze: keeps one background job going — the song playing now first,
    /// then the queue, then the rest of the library — so plans are ready before songs play.
    fn pump_hyper(&mut self) {
        if self.lib.hyper_auto_off || self.hyper_running.is_some() {
            return;
        }
        if !self.hyper_sweep_built {
            self.hyper_sweep_built = true;
            let mut all: Vec<String> = self.lib.entries.keys().cloned().collect();
            all.sort();
            all.reverse();
            self.hyper_stats.1 = all.len();
            self.hyper_sweep = all;
        }
        let mut cands: Vec<String> = Vec::new();
        if let Some(c) = self.lrc_file.clone().or_else(|| self.player.current_file.clone()) {
            cands.push(c);
        }
        cands.extend(self.queue.iter().take(6).cloned());
        let next = cands.into_iter().find(|f| !self.hyper_done.contains(f)).or_else(|| loop {
            match self.hyper_sweep.pop() {
                Some(f) if self.hyper_done.contains(&f) => continue,
                other => break other,
            }
        });
        if let Some(f) = next {
            self.hyper_done.insert(f.clone());
            self.spawn_hyper(f, false);
        }
    }

    fn set_cinema_style(&mut self, style: cinema::CinemaStyle) {
        self.cinema.style = style;
        self.cinema.auto_vibe_name = format!("Mode: {}", style.label());
        self.edit(|lib| lib.cinema_style = style);
        self.set_notice(format!("Cinema camera: {}", style.label()));
    }

    fn refresh_effective_theme(&mut self) {
        self.theme = effects::effective_theme(self.base_theme, self.cover_accent, &self.lib.effects);
    }

    fn refresh_cover_accent(&mut self, fname: Option<&str>) {
        let target = fname
            .map(str::to_string)
            .or_else(|| self.player.current_file.clone());
        if self.cover_accent_file == target && (target.is_none() || self.cover_accent.is_some()) {
            self.refresh_effective_theme();
            return;
        }
        self.cover_accent_file = target.clone();
        self.cover_accent = target
            .as_deref()
            .and_then(|f| self.lib.entries.get(f))
            .and_then(|e| e.cover.as_deref())
            .map(|c| self.dir.join(c))
            .and_then(|p| effects::extract_cover_accent(&p));
        self.refresh_effective_theme();
    }

    fn toggle_effect(&mut self, id: effects::EffectId) {
        let on = self.edit(|lib| lib.effects.toggle(id));
        if id == effects::EffectId::AlbumTint {
            self.refresh_cover_accent(None);
        } else {
            self.refresh_effective_theme();
        }
        self.set_notice(format!(
            "{}: {}",
            id.name(),
            if on { "ON" } else { "OFF" }
        ));
    }

    fn apply_effect_preset(&mut self, preset: effects::EffectPreset) {
        self.edit(|lib| lib.effects.apply_preset(preset));
        self.refresh_cover_accent(None);
        self.set_notice(format!("Effects preset: {}", preset.label()));
    }

    fn scroll_lyrics(&mut self, delta: isize) {
        if self.lrc_lines.is_empty() {
            self.lyrics_scroll_offset = 0;
            return;
        }
        let pos = self.lyric_position();
        let active_idx = self
            .lrc_lines
            .iter()
            .rposition(|l| l.time_sec <= pos)
            .unwrap_or(0) as isize;
        let max_idx = self.lrc_lines.len().saturating_sub(1) as isize;
        let min_off = -active_idx;
        let max_off = max_idx - active_idx;
        self.lyrics_scroll_offset = (self.lyrics_scroll_offset + delta).clamp(min_off, max_off);
    }

    /// `ended` is true when the song finished by itself.
    fn play_next(&mut self, ended: bool) {
        if let Some(q) = self.queue.pop_front() {
            self.play_filename_internal(&q, true, false);
            if matches!(self.view, View::Queue) {
                self.rebuild_track_list();
            }
            return;
        }
        if ended && self.repeat == RepeatMode::One {
            if let Some(cur) = self.player.current_file.clone() {
                self.play_filename_internal(&cur, false, false);
                return;
            }
        }
        if self.upcoming.is_empty() && self.repeat == RepeatMode::All {
            let cur = self.player.current_file.clone();
            self.rebuild_upcoming(cur.as_deref());
        }
        if let Some(next) = self.upcoming.pop_front() {
            self.play_filename_internal(&next, true, false);
            if self.upcoming.is_empty() && self.repeat == RepeatMode::All {
                self.rebuild_upcoming(Some(&next));
            }
            if matches!(self.view, View::Queue) {
                self.rebuild_track_list();
            }
        } else {
            self.was_playing_file = false;
        }
    }

    fn play_prev(&mut self) {
        if self.pb.pos > 4.0 {
            self.player.seek_rel(-self.pb.pos);
            self.smooth_pos = 0.0;
            return;
        }
        if let Some(prev) = self.history.pop() {
            if let Some(cur) = self.player.current_file.clone() {
                if cur != prev {
                    self.upcoming.push_front(cur);
                }
            }
            self.play_filename_internal(&prev, false, false);
            if matches!(self.view, View::Queue) {
                self.rebuild_track_list();
            }
        }
    }

    fn tick_playback(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f64();
        self.last_frame = now;
        if self.lib.theme_preset == theme::ThemePreset::Auto
            && self.theme_checked.elapsed() > Duration::from_secs(2)
        {
            self.theme_checked = now;
            let stamp = theme::Theme::stamp();
            if stamp != self.theme_stamp {
                self.theme_stamp = stamp;
                self.base_theme = theme::Theme::load();
                self.refresh_effective_theme();
            }
        }
        let is_playing = self.pb.active && !self.pb.paused;
        if is_playing {
            self.smooth_pos += dt * self.lib.tune.speed;
            if self.pb.dur > 0.0 {
                self.smooth_pos = self.smooth_pos.min(self.pb.dur);
            }
            if let Some(a) = self.ab_loop.should_jump(self.smooth_pos) {
                self.player.seek_abs(a);
                self.smooth_pos = a;
            }
            if self.active_session.is_none() {
                if let Some(cur) = self.player.current_file.clone() {
                    self.start_listening_session(&cur);
                }
            }
            if let Some(sess) = self.active_session.as_mut() {
                if sess.duration_sec == 0 && self.pb.dur > 1.0 {
                    sess.duration_sec = self.pb.dur as u64;
                }
                sess.add_seconds(dt);
                if sess.needs_periodic_flush() {
                    self.flush_listening_session(false);
                }
            }
        } else if self.pb.active && self.pb.paused {
            let should_flush = self
                .active_session
                .as_ref()
                .map(|s| s.pending_secs() >= 5.0 || (s.play_counted && !s.play_flushed))
                .unwrap_or(false);
            if should_flush {
                self.flush_listening_session(false);
            }
        }
        if matches!(self.view, View::Stats) {
            self.refresh_stats_summary(false);
        }
        match self.sleep_timer.tick(is_playing, self.player.volume) {
            qol::SleepAction::None => {}
            qol::SleepAction::SetFadeVolume(v) => {
                self.player.set_volume(v);
            }
            qol::SleepAction::PauseAndRestore(restore) => {
                self.player.set_pause(true);
                if let Some(v) = restore {
                    self.player.set_volume(v);
                }
                self.set_notice("Sleep timer finished — playback paused");
            }
        }
        self.pump_hyper();
        self.viz.tick(
            dt as f32,
            self.smooth_pos,
            self.pb.active && !self.pb.paused,
            &self.lib.eq,
        );
        if matches!(self.view, View::Cinema) {
            let key = self
                .lrc_file
                .as_deref()
                .or(self.player.current_file.as_deref())
                .unwrap_or("none");
            let title = self
                .current_track_entry()
                .map(|e| e.title.clone())
                .unwrap_or_default();
            let sig = hyper::lyrics_sig(&self.lrc_lines);
            let check = (key.to_string(), sig);
            if self.hyper_checked.as_ref() != Some(&check) {
                self.cinema.hyper = hyper::load(&self.dir, key, &self.lrc_lines);
                self.hyper_checked = Some(check);
            }
            if let Some(needed) = self.cinema.ensure_scene(key, &title, &self.lrc_lines) {
                let tx = self.tx.clone();
                thread::spawn(move || {
                    for (m, v) in needed {
                        if let Some((_, bg)) = mood::fetch_mood_backdrop(m, v) {
                            let _ = tx.send(WorkerMsg::MoodBackdropReady(m, v, bg));
                        }
                    }
                });
            }
            let lyric_pos = self.lyric_position();
            self.cinema.tick(
                dt as f32,
                lyric_pos,
                self.viz.bass,
                self.pb.active && !self.pb.paused,
                &self.lrc_lines,
            );
        }

        if self.last_pb_poll.elapsed() < Duration::from_millis(110) {
            return;
        }
        self.last_pb_poll = now;
        self.pb = self.player.poll_state();
        if !self.pb.active || self.pb.paused || (self.smooth_pos - self.pb.pos).abs() > 0.045 {
            self.smooth_pos = self.pb.pos;
        } else {
            self.smooth_pos = self.smooth_pos * 0.25 + self.pb.pos * 0.75;
        }
        if let Some(cur) = self.player.current_file.clone() {
            if self.pb.dur > 1.0 {
                let unknown = self
                    .lib
                    .entries
                    .get(&cur)
                    .map(|e| e.duration_sec == 0)
                    .unwrap_or(false);
                if unknown {
                    let secs = self.pb.dur as u64;
                    self.edit(|lib| {
                        if let Some(e) = lib.entries.get_mut(&cur) {
                            e.duration_sec = secs;
                        }
                    });
                }
            }
        }
        if self.pb.active && self.loaded_at.elapsed() > Duration::from_millis(400) {
            self.seen_active = true;
        }
        self.maybe_crossfade();
        // mpv can still report "idle" right after a load; don't skip the song for that.
        let settled = self.seen_active || self.loaded_at.elapsed() > Duration::from_secs(3);
        if self.was_playing_file && self.pb.idle && settled {
            self.was_playing_file = false;
            self.flush_listening_session(true);
            if self.sleep_timer.mode == qol::SleepMode::EndOfTrack {
                let restore = self.sleep_timer.cancel();
                if let Some(v) = restore {
                    self.player.set_volume(v);
                }
                self.set_notice("Sleep timer: stopped at end of track");
            } else {
                self.play_next(true);
            }
        }
    }

    fn poll_worker(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                WorkerMsg::Progress(p) => self.set_notice(p),
                WorkerMsg::ThumbReady(key, path) => {
                    self.thumbs.insert(key, path);
                }
                WorkerMsg::SearchDone(req_id, query, Ok(list)) => {
                    if !list.is_empty() {
                        self.meta_cache.put_search_songs(&self.dir, &query, list.clone());
                    }
                    if req_id != self.search_req_id {
                        continue;
                    }
                    self.busy = false;
                    if list.is_empty() && self.search_albums_list.is_empty() {
                        self.set_notice("No results found. Click Search or press / to try again.");
                        self.input_mode = InputMode::Normal;
                    } else {
                        let jobs: Vec<(String, String)> = list
                            .iter()
                            .filter(|r| !r.thumbnail.is_empty())
                            .map(|r| (format!("yt:{}", r.id), r.thumbnail.clone()))
                            .collect();
                        let search_artists: Vec<String> = list
                            .iter()
                            .take(12)
                            .map(|r| r.song_name().1)
                            .collect();
                        self.search_results = list;
                        self.prime_thumbs(jobs);
                        for ar in search_artists {
                            self.request_artist_streams(&ar, None, true);
                        }
                        if !self.search_results.is_empty() {
                            self.search_state.select(Some(0));
                        } else if !self.search_albums_list.is_empty() {
                            self.search_tab = SearchTab::AllReleases;
                        }
                        self.view = View::Search;
                        self.focus = Focus::Main;
                        self.input_mode = InputMode::SearchResults;
                        self.set_notice(format!(
                            "{} songs, {} releases for '{}'",
                            self.search_results.len(),
                            self.search_albums_list.len(),
                            self.last_search_query
                        ));
                    }
                }
                WorkerMsg::SearchDone(req_id, _, Err(e)) => {
                    if req_id != self.search_req_id {
                        continue;
                    }
                    self.busy = false;
                    self.set_notice(format!("Search failed: {e}"));
                    if self.search_albums_list.is_empty() {
                        self.input_mode = InputMode::Normal;
                    }
                }
                WorkerMsg::SearchAlbumsDone(req_id, query, Ok(list)) => {
                    if !list.is_empty() {
                        self.meta_cache
                            .put_search_albums(&self.dir, &query, list.clone());
                    }
                    if req_id != self.search_req_id {
                        continue;
                    }
                    let jobs: Vec<(String, String)> = list
                        .iter()
                        .filter_map(|a| {
                            let u = a.cover_url.as_ref()?;
                            Some((format!("url:{u}"), u.clone()))
                        })
                        .collect();
                    self.search_albums_list = list;
                    self.prime_thumbs(jobs);
                    self.search_album_state
                        .select(if self.search_albums_list.is_empty() { None } else { Some(0) });
                    if !self.search_albums_list.is_empty() && matches!(self.view, View::Search) {
                        if !self.busy && self.search_results.is_empty() {
                            self.search_tab = SearchTab::AllReleases;
                            self.input_mode = InputMode::SearchResults;
                        }
                    }
                }
                WorkerMsg::SearchAlbumsDone(_, _, Err(_)) => {}
                WorkerMsg::DownloadDone(job, res) => {
                    let active_queue_next = self
                        .active_job
                        .take()
                        .is_some_and(|a| a.id == job.id && a.queue_next);
                    match res {
                        Ok((fname, info)) => {
                            if job.liked {
                                self.edit(|lib| {
                                    if let Some(e) = lib.entries.get_mut(&fname) {
                                        e.liked = true;
                                    }
                                });
                            }
                            self.reload_library();
                            self.prime_library_streams();
                            self.set_notice(info);
                            if self.play_when_ready == Some(job.id) {
                                self.play_filename(&fname, true);
                            } else {
                                if job.queue_next || active_queue_next {
                                    self.queue_play_next_file(&fname);
                                }
                                if sync::available() && sync::needs_alignment(&self.dir, &fname) {
                                    self.aligner.request(&fname);
                                }
                            }
                        }
                        Err(e) => self.set_notice(format!("Download failed: {e}")),
                    }
                    self.start_next_job();
                }
                WorkerMsg::Jobs(label, jobs) => {
                    self.busy = false;
                    let n = jobs.len();
                    for job in jobs {
                        self.request_track(job);
                    }
                    self.set_notice(format!("Importing {n} songs from '{label}'"));
                }
                WorkerMsg::Repaired(n) => {
                    if n > 0 {
                        self.reload_library();
                        self.art.forget();
                        self.set_notice(format!("Improved {n} song names and covers"));
                    }
                }
                WorkerMsg::Synced(file, res) => {
                    if self.lrc_file.as_deref() == Some(file.as_str()) {
                        match res {
                            Ok((0, _)) => self.set_notice(
                                "These lyrics don't match this audio (press S to search again)",
                            ),
                            Ok((n, total)) => {
                                self.lrc_lines = load_lrc(&self.dir, &file, None);
                                self.apply_censor();
                                self.set_notice(format!("Lyrics synced to audio ({n}/{total} lines)"));
                            }
                            Err(e) => self.set_notice(format!("Lyric sync failed: {e}")),
                        }
                    }
                }
                WorkerMsg::LyricsFetched(file, found) => {
                    self.hyper_done.remove(&file);
                    if self.lrc_file.as_deref() == Some(file.as_str()) {
                        if found {
                            self.lrc_file = None;
                            self.refresh_lyrics_for(&file);
                        } else {
                            self.set_notice("No lyrics found online for this song");
                        }
                    }
                }
                WorkerMsg::ImportDone(Ok(info)) => {
                    self.busy = false;
                    self.reload_library();
                    self.set_notice(info);
                }
                WorkerMsg::ImportDone(Err(e)) => {
                    self.busy = false;
                    self.set_notice(format!("Import failed: {e}"));
                }
                WorkerMsg::LyricsAligned(fname, lines) => {
                    // New word timings -> the plan must be redone
                    self.hyper_done.remove(&fname);
                    let cur_aligned = self.lrc_lines.iter().any(|l| l.aligned);
                    let new_aligned = lines.iter().any(|l| l.aligned);
                    if self.lrc_file.as_deref() == Some(fname.as_str())
                        && (!cur_aligned || new_aligned)
                    {
                        self.lrc_lines = lines;
                        self.apply_censor();
                    }
                }
                WorkerMsg::SyncSetupDone(Ok(())) => {
                    self.busy = false;
                    self.set_notice("Whisper word-level sync installed! Aligning current song...");
                    if let Some(cur) = self.player.current_file.clone() {
                        if sync::needs_alignment(&self.dir, &cur) {
                            self.aligner.request(&cur);
                        }
                    }
                }
                WorkerMsg::SyncSetupDone(Err(e)) => {
                    self.busy = false;
                    self.set_notice(format!("Whisper sync setup failed: {e}"));
                }
                WorkerMsg::SurroundDone(fname, Ok(info)) => {
                    if self.lib.surround_51
                        && self.player.current_file.as_deref() == Some(fname.as_str())
                        && !self.player.playing_surround
                        && surround::has_ac3(&self.dir, &fname)
                    {
                        let ac3 = surround::ac3_path(&self.dir, &fname);
                        let pos = self.smooth_pos.max(self.pb.pos);
                        if self.player.swap_file_preserve_pos(&ac3, &fname, pos, self.pb.paused).is_ok() {
                            self.set_notice(format!(
                                "AI 5.1 AC-3 ready ({}, {:.1}s) — switched to Dolby Digital 5.1",
                                info.device, info.elapsed_sec
                            ));
                        }
                    }
                }
                WorkerMsg::SurroundDone(fname, Err(e)) => {
                    if self.player.current_file.as_deref() == Some(fname.as_str()) {
                        self.set_notice(format!("AI 5.1 encode failed: {e}"));
                    }
                }
                WorkerMsg::SurroundSetupDone(Ok(())) => {
                    self.busy = false;
                    self.edit(|lib| lib.surround_51 = true);
                    self.set_notice("AI 5.1 Surround installed and ON!");
                    if let Some(cur) = self.player.current_file.clone() {
                        if surround::needs_encode(&self.dir, &cur) {
                            self.surround_encoder.request(&cur);
                        }
                    }
                    self.prepare_next();
                }
                WorkerMsg::SurroundSetupDone(Err(e)) => {
                    self.busy = false;
                    self.set_notice(format!("AI 5.1 setup failed: {e}"));
                }
                WorkerMsg::HyperDone(fname, res, manual) => {
                    self.hyper_running = None;
                    self.hyper_done.insert(fname.clone());
                    match res {
                        Ok(plan) => {
                            self.hyper_stats.0 += 1;
                            let current = self.lrc_file.as_deref() == Some(fname.as_str());
                            if current && plan.lyrics_sig == hyper::lyrics_sig(&self.lrc_lines) {
                                self.cinema.hyper = Some(plan);
                            }
                            if manual {
                                self.set_notice("Hyper-Analyze done — the Cinema edit is re-planned");
                            }
                        }
                        Err(e) if manual => self.set_notice(format!("Hyper-Analyze failed: {e}")),
                        Err(_) => {}
                    }
                }
                WorkerMsg::SpectrumReady(fname, spec) => {
                    if self.player.current_file.as_deref() == Some(fname.as_str())
                        || self.viz.spectrum_file.as_deref() == Some(fname.as_str())
                    {
                        self.viz.spectrum = spec;
                    }
                }
                WorkerMsg::MoodBackdropReady(m, v, bg) => {
                    self.cinema.mood_backdrops.insert((m, v), bg);
                }
                WorkerMsg::CoverBackdropReady(fname, bg) => {
                    if self.player.current_file.as_deref() == Some(fname.as_str()) {
                        self.cinema.cover_backdrop = Some(bg);
                    }
                }
                WorkerMsg::SpotifyLoginDone(Ok(sess)) => {
                    self.busy = false;
                    let who = sess.display_name.clone();
                    self.spotify = sess;
                    self.spotify_open_col = None;
                    self.spotify_tracks.clear();
                    self.status = format!("Logged in to Spotify as {who} -- loading library...");
                    self.start_spotify_load_collections();
                }
                WorkerMsg::SpotifyLoginDone(Err(e)) => {
                    self.busy = false;
                    self.status = format!("Spotify login failed: {e}");
                }
                WorkerMsg::SpotifyCollectionsDone(Ok(cols)) => {
                    self.busy = false;
                    let n = cols.len();
                    self.spotify_cols = cols;
                    self.spotify_col_state.select(if n > 0 { Some(0) } else { None });
                    self.status = format!("Loaded {n} Spotify collections in Settings");
                }
                WorkerMsg::SpotifyCollectionsDone(Err(e)) => {
                    self.busy = false;
                    self.spotify_cols = saved_links_as_collections(&self.spotify);
                    if !self.spotify_cols.is_empty() {
                        self.spotify_col_state.select(Some(0));
                    }
                    self.status = e;
                }
                WorkerMsg::SpotifyTracksDone(Ok((col, tracks))) => {
                    self.busy = false;
                    self.meta_cache
                        .put_spotify_tracks(&self.dir, &col, tracks.clone());
                    let n = tracks.len();
                    let name = col.name.clone();
                    self.spotify_open_col = Some(col);
                    self.spotify_tracks = tracks;
                    self.spotify_track_state.select(if n > 0 { Some(0) } else { None });
                    self.status = format!("Spotify: {name} ({n} tracks)");
                }
                WorkerMsg::SpotifyTracksDone(Err(e)) => {
                    self.busy = false;
                    self.status = format!("Spotify tracks error: {e}");
                }
                WorkerMsg::SpotifyPublicUrlAdded(Ok((link, tracks))) => {
                    self.busy = false;
                    if !self.spotify.saved_links.iter().any(|l| l.url == link.url) {
                        self.spotify.saved_links.insert(0, link.clone());
                        let _ = save_spotify_session(&self.spotify);
                    }
                    self.spotify_cols = saved_links_as_collections(&self.spotify);
                    self.spotify_col_state.select(Some(0));
                    let col = SpotifyCollection {
                        name: link.name.clone(),
                        subtitle: format!("Spotify {}", link.kind),
                        track_count: tracks.len(),
                        cover_url: link.cover_url.clone(),
                        kind: SpotifyCollectionKind::PublicUrl { url: link.url },
                    };
                    self.meta_cache
                        .put_spotify_tracks(&self.dir, &col, tracks.clone());
                    let n = tracks.len();
                    self.spotify_open_col = Some(col);
                    self.spotify_tracks = tracks;
                    self.spotify_track_state.select(if n > 0 { Some(0) } else { None });
                    self.status = format!("Linked '{}' ({n} tracks)", link.name);
                }
                WorkerMsg::SpotifyPublicUrlAdded(Err(e)) => {
                    self.busy = false;
                    self.status = format!("Spotify link error: {e}");
                }
                WorkerMsg::ArtistLoaded(req_id, lookup, sp_id, Ok((prof, avatar_path))) => {
                    self.meta_cache
                        .put_artist(&self.dir, &lookup, sp_id.as_deref(), prof.clone());
                    if req_id != self.artist_req_id {
                        continue;
                    }
                    self.busy = false;
                    self.show_artist_profile(prof, avatar_path);
                }
                WorkerMsg::ArtistLoaded(req_id, _, _, Err(e)) => {
                    if req_id != self.artist_req_id {
                        continue;
                    }
                    self.busy = false;
                    self.artist_loading_name = None;
                    self.set_notice(format!("Artist lookup failed: {e}"));
                }
                WorkerMsg::AlbumLoaded(req_id, alias, Ok((det, cover_path))) => {
                    let alias_ref = alias.as_ref().map(|(ar, al)| (ar.as_str(), al.as_str()));
                    self.meta_cache.put_album(&self.dir, alias_ref, det.clone());
                    if req_id != self.album_req_id {
                        continue;
                    }
                    self.busy = false;
                    self.show_album_detail(det, cover_path);
                }
                WorkerMsg::AlbumLoaded(req_id, _, Err(e)) => {
                    if req_id != self.album_req_id {
                        continue;
                    }
                    self.busy = false;
                    self.album_loading_name = None;
                    self.set_notice(format!("Album lookup failed: {e}"));
                }
                WorkerMsg::GeniusLoaded(song_key, lyric_line, Ok(song)) => {
                    self.meta_cache
                        .put_genius(&self.dir, song_key, song.clone());
                    if self.genius_popup.as_ref().map(|p| p.loading).unwrap_or(false) {
                        self.show_genius_match(&song, &lyric_line);
                    }
                }
                WorkerMsg::GeniusLoaded(_, lyric_line, Err(e)) => {
                    if let Some(p) = self.genius_popup.as_mut() {
                        p.loading = false;
                        p.lyric_line = lyric_line;
                        p.explanation = e;
                    }
                }
                WorkerMsg::LastFmLoginDone(Ok(lfm)) => {
                    self.busy = false;
                    let user = lfm.username.clone();
                    self.scrobble.lastfm = lfm;
                    let _ = scrobble::save_config(&self.scrobble);
                    self.last_scrobble_note = format!("Last.fm connected as {user}");
                    self.set_notice(format!("Connected Last.fm as '{user}' — plays will now scrobble automatically!"));
                }
                WorkerMsg::LastFmLoginDone(Err(e)) => {
                    self.busy = false;
                    self.set_notice(format!("Last.fm login failed: {e}"));
                }
                WorkerMsg::ListenBrainzLoginDone(Ok(lb)) => {
                    self.busy = false;
                    let user = lb.username.clone();
                    self.scrobble.listenbrainz = lb;
                    let _ = scrobble::save_config(&self.scrobble);
                    self.last_scrobble_note = format!("ListenBrainz connected as {user}");
                    self.set_notice(format!("Connected ListenBrainz as '{user}' — listens will now submit automatically!"));
                }
                WorkerMsg::ListenBrainzLoginDone(Err(e)) => {
                    self.busy = false;
                    self.set_notice(format!("ListenBrainz login failed: {e}"));
                }
                WorkerMsg::ScrobbleDone(res) => {
                    self.scrobble = res.updated_config;
                    if res.sent_lastfm > 0 || res.sent_lb > 0 {
                        let mut parts = Vec::new();
                        if res.sent_lastfm > 0 {
                            parts.push(format!("Last.fm (+{})", res.sent_lastfm));
                        }
                        if res.sent_lb > 0 {
                            parts.push(format!("ListenBrainz (+{})", res.sent_lb));
                        }
                        self.last_scrobble_note = format!("Scrobbled: {}", parts.join(" · "));
                    } else if let Some(err) = res.errors.first() {
                        self.last_scrobble_note = format!("Queued offline ({err})");
                    }
                }
                WorkerMsg::KworbIndexLoaded(idx) => {
                    self.stream_kworb_inflight = false;
                    if let Some(map) = idx {
                        self.meta_cache.put_kworb_index(&self.dir, map);
                    }
                    self.pump_stream_queues();
                }
                WorkerMsg::ArtistStreamsLoaded(artist_key, resolved_id, catalog) => {
                    self.stream_artists_inflight.remove(&artist_key);
                    self.meta_cache
                        .put_artist_streams(&self.dir, artist_key, resolved_id, catalog);
                    self.prime_visible_fallbacks();
                    self.pump_stream_queues();
                }
                WorkerMsg::TrackStreamsLoaded(track_key, info) => {
                    self.stream_tracks_inflight.remove(&track_key);
                    self.meta_cache.put_track_streams(&self.dir, track_key, info);
                    self.pump_stream_queues();
                }
            }
        }
    }

    fn start_listening_session(&mut self, fname: &str) {
        self.flush_listening_session(true);
        if let Some(entry) = self.lib.entries.get(fname).cloned() {
            self.session_seq = self.session_seq.wrapping_add(1);
            self.active_session = Some(stats::ActiveSession::from_entry(
                &entry,
                now_ts(),
                self.session_seq,
            ));
            self.stats_summary_dirty = true;
            if self.scrobble.any_active() {
                let title = entry.title.clone();
                let artist = entry.artist.clone();
                let album = entry.album.clone();
                let dur = entry.duration_sec;
                thread::spawn(move || {
                    scrobble::send_now_playing(&title, &artist, &album, dur);
                });
            }
        }
    }

    fn flush_listening_session(&mut self, finish: bool) {
        let Some(mut sess) = self.active_session.take() else {
            return;
        };
        let pending = sess.pending_secs();
        let add_play = sess.play_counted && !sess.play_flushed;
        let should_commit = (pending >= 1.0 && (sess.total_listened_secs >= stats::MIN_HISTORY_SECS || !finish))
            || add_play
            || (finish && pending >= 1.0);
        if should_commit {
            let delta = stats::SessionDelta {
                event_id: sess.id,
                started_at: sess.started_at,
                event_ts: now_ts(),
                filename: sess.filename.clone(),
                title: sess.title.clone(),
                artist: sess.artist.clone(),
                album: sess.album.clone(),
                duration_sec: sess.duration_sec,
                delta_secs: pending,
                total_session_secs: sess.total_listened_secs,
                add_play,
                counted_play: sess.play_counted,
            };
            self.stats.commit_delta(&self.dir, &delta);
            if add_play && self.scrobble.any_active() {
                let item = scrobble::PendingScrobble {
                    title: sess.title.clone(),
                    artist: sess.artist.clone(),
                    album: sess.album.clone(),
                    duration_sec: sess.duration_sec,
                    started_at: sess.started_at,
                };
                let tx = self.tx.clone();
                thread::spawn(move || {
                    let res = scrobble::submit_and_flush(Some(item));
                    let _ = tx.send(WorkerMsg::ScrobbleDone(res));
                });
            }
            sess.flushed_secs = sess.total_listened_secs;
            sess.play_flushed |= sess.play_counted;
            sess.last_flush = Instant::now();
            self.stats_summary_dirty = true;
        }
        if !finish {
            self.active_session = Some(sess);
        }
    }

    fn start_lastfm_login(&mut self, raw: String) {
        self.input_mode = InputMode::Normal;
        let (api_key, api_secret) = match scrobble::parse_lastfm_creds(&raw) {
            Ok(pair) => pair,
            Err(msg) => {
                self.set_notice(msg);
                return;
            }
        };
        self.busy = true;
        self.set_notice("Starting Last.fm login in your browser...");
        let tx = self.tx.clone();
        thread::spawn(move || {
            let tx_p = tx.clone();
            let res = scrobble::login_lastfm(&api_key, &api_secret, |msg| {
                let _ = tx_p.send(WorkerMsg::Progress(msg.to_string()));
            });
            let _ = tx.send(WorkerMsg::LastFmLoginDone(res));
        });
    }

    fn start_listenbrainz_login(&mut self, raw: String) {
        self.input_mode = InputMode::Normal;
        let tok = raw.trim().to_string();
        if tok.is_empty() {
            return;
        }
        self.busy = true;
        self.set_notice("Validating ListenBrainz token...");
        let tx = self.tx.clone();
        thread::spawn(move || {
            let res = scrobble::login_listenbrainz(&tok);
            let _ = tx.send(WorkerMsg::ListenBrainzLoginDone(res));
        });
    }

    fn refresh_stats_summary(&mut self, force: bool) {
        if !force
            && !self.stats_summary_dirty
            && self.stats_summary.is_some()
            && self.stats_summary_at.elapsed() < Duration::from_secs(1)
        {
            return;
        }
        let sum = self.stats.summarize(
            self.stats_range,
            self.stats_sort,
            self.active_session.as_ref(),
            now_ts(),
        );
        self.stats_summary = Some(sum);
        self.stats_summary_at = Instant::now();
        self.stats_summary_dirty = false;
        self.clamp_stats_selection();
    }

    fn stats_list_len(&self) -> usize {
        let Some(sum) = self.stats_summary.as_ref() else {
            return 0;
        };
        match self.stats_tab {
            StatsTab::Overview => 0,
            StatsTab::Artists => sum.top_artists.len(),
            StatsTab::Tracks => sum.top_tracks.len(),
            StatsTab::Albums => sum.top_albums.len(),
            StatsTab::History => sum.recent_events.len(),
        }
    }

    fn clamp_stats_selection(&mut self) {
        let len = self.stats_list_len();
        if len == 0 {
            self.stats_list_state.select(None);
        } else {
            let cur = self.stats_list_state.selected().unwrap_or(0).min(len - 1);
            self.stats_list_state.select(Some(cur));
        }
    }

    fn open_stats_view(&mut self) {
        self.view = View::Stats;
        self.focus = Focus::Main;
        if let Some(pos) = self
            .sidebar_rows()
            .iter()
            .position(|(_, e)| matches!(e, SidebarEntry::Stats))
        {
            self.sidebar_state.select(Some(pos));
        }
        if matches!(self.input_mode, InputMode::Search | InputMode::SearchResults) {
            self.input_mode = InputMode::Normal;
        }
        self.refresh_stats_summary(true);
    }

    fn play_or_download_stats_track(&mut self, title: &str, artist: &str, album: &str, duration_sec: u64, filename: Option<&str>) {
        if let Some(fname) = filename {
            if self.lib.entries.contains_key(fname) {
                self.play_filename(fname, true);
                return;
            }
        }
        if let Some(found) = cache::find_cached_track(&self.lib, title, artist, duration_sec, None) {
            self.play_filename(&found, true);
            return;
        }
        let job = Job {
            source: "audiosearch:".into(),
            title: title.to_string(),
            artist: artist.to_string(),
            album: album.to_string(),
            duration_sec,
            play: true,
            ..Job::default()
        };
        self.request_track(job);
    }

    fn activate_stats_selection(&mut self) {
        let Some(idx) = self.stats_list_state.selected() else {
            return;
        };
        let Some(sum) = self.stats_summary.clone() else {
            return;
        };
        match self.stats_tab {
            StatsTab::Overview => {}
            StatsTab::Artists => {
                if let Some(ar) = sum.top_artists.get(idx) {
                    self.open_artist_profile(&ar.name, None);
                }
            }
            StatsTab::Tracks => {
                if let Some(tr) = sum.top_tracks.get(idx) {
                    self.play_or_download_stats_track(
                        &tr.title,
                        &tr.artist,
                        &tr.album,
                        tr.duration_sec,
                        tr.filename.as_deref(),
                    );
                }
            }
            StatsTab::Albums => {
                if let Some(al) = sum.top_albums.get(idx) {
                    self.open_album_by_name(&al.artist, &al.album);
                }
            }
            StatsTab::History => {
                if let Some(ev) = sum.recent_events.get(idx) {
                    self.play_or_download_stats_track(
                        &ev.title,
                        &ev.artist,
                        &ev.album,
                        ev.duration_sec,
                        ev.filename.as_deref(),
                    );
                }
            }
        }
    }

    fn open_settings_view(&mut self) {
        self.view = View::Settings;
        self.focus = Focus::Main;
        if matches!(self.input_mode, InputMode::Search | InputMode::SearchResults) {
            self.input_mode = InputMode::Normal;
        }
        if self.spotify.is_logged_in() && self.spotify_cols.len() <= self.spotify.saved_links.len() && !self.busy {
            self.start_spotify_load_collections();
        }
    }

    fn start_spotify_login(&mut self, client_id: String) {
        let cid = client_id.trim().to_string();
        if cid.is_empty() {
            self.input_mode = InputMode::Normal;
            return;
        }
        self.busy = true;
        self.input_mode = InputMode::Normal;
        self.status = "Starting Spotify OAuth login in your browser...".into();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let tx_p = tx.clone();
            let res = login_pkce(&cid, |msg| {
                let _ = tx_p.send(WorkerMsg::Progress(msg.to_string()));
            });
            let _ = tx.send(WorkerMsg::SpotifyLoginDone(res));
        });
    }

    fn start_spotify_load_collections(&mut self) {
        if self.busy || !self.spotify.is_logged_in() {
            return;
        }
        self.busy = true;
        self.status = "Loading Spotify playlists & library...".into();
        let mut sess = self.spotify.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let res = fetch_collections(&mut sess);
            let _ = tx.send(WorkerMsg::SpotifyCollectionsDone(res));
        });
    }

    fn start_spotify_open_collection(&mut self, idx: usize) {
        if self.busy {
            return;
        }
        let Some(col) = self.spotify_cols.get(idx).cloned() else {
            return;
        };
        if !matches!(col.kind, SpotifyCollectionKind::PublicUrl { .. }) && !self.spotify.is_logged_in() {
            return;
        }
        if let Some(tracks) = self.meta_cache.get_spotify_tracks(&col).map(|t| t.to_vec()) {
            let n = tracks.len();
            let name = col.name.clone();
            self.spotify_open_col = Some(col);
            self.spotify_tracks = tracks;
            self.spotify_track_state
                .select(if n > 0 { Some(0) } else { None });
            self.status = format!("Spotify: {name} ({n} tracks)");
            return;
        }
        self.busy = true;
        self.status = format!("Loading tracks from Spotify '{}'...", col.name);
        let mut sess = self.spotify.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let res = fetch_collection_tracks(&mut sess, &col).map(|tracks| (col, tracks));
            let _ = tx.send(WorkerMsg::SpotifyTracksDone(res));
        });
    }

    fn start_spotify_add_public_url(&mut self, raw: String) {
        let input = raw.trim().to_string();
        if input.is_empty() {
            self.input_mode = InputMode::Normal;
            return;
        }
        if parse_spotify_artist_id(&input).is_some() {
            self.open_artist_profile(&input, None);
            return;
        }
        let local = expand_local_path(&input);
        if local.is_file() {
            if let Some(bundle) = parse_spotify_export_file(&local) {
                let col = SpotifyCollection {
                    name: bundle.collection_name.clone(),
                    subtitle: "Spotify Export (CSV/JSON)".into(),
                    track_count: bundle.tracks.len(),
                    cover_url: bundle.cover_url,
                    kind: SpotifyCollectionKind::PublicUrl {
                        url: local.to_string_lossy().to_string(),
                    },
                };
                let n = bundle.tracks.len();
                self.view = View::Settings;
                self.spotify_open_col = Some(col);
                self.spotify_tracks = bundle.tracks;
                self.spotify_track_state.select(if n > 0 { Some(0) } else { None });
                self.input_mode = InputMode::Normal;
                self.status = format!(
                    "Loaded '{}' ({n} tracks from file)! Enter/Click play & save | a import all",
                    bundle.collection_name
                );
                return;
            }
        }
        self.busy = true;
        self.input_mode = InputMode::Normal;
        self.view = View::Settings;
        self.status = "Linking Spotify playlist/album (no Premium needed)...".into();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let res = fetch_spotify_metadata(&input).map(|b| {
                let link = SavedSpotifyLink {
                    url: input,
                    name: b.collection_name,
                    kind: b.kind,
                    track_count: b.tracks.len(),
                    cover_url: b.cover_url,
                };
                (link, b.tracks)
            });
            let _ = tx.send(WorkerMsg::SpotifyPublicUrlAdded(res));
        });
    }

    fn start_spotify_download_track(&mut self, idx: usize, auto_play: bool) {
        let Some(tr) = self.spotify_tracks.get(idx).cloned() else {
            return;
        };
        let col = self.spotify_open_col.clone();
        let mut job = Job::from_spec(&tr, col.as_ref().and_then(|c| c.cover_url.as_deref()));
        job.play = auto_play;
        if let Some(c) = col {
            match c.kind {
                SpotifyCollectionKind::LikedSongs => job.liked = true,
                SpotifyCollectionKind::Playlist { .. }
                | SpotifyCollectionKind::Album { .. }
                | SpotifyCollectionKind::PublicUrl { .. } => job.playlist = Some(c.name),
                _ => {}
            }
        }
        self.request_track(job);
    }

    fn start_artist_download_track(&mut self, idx: usize, auto_play: bool) {
        let Some(prof) = self.artist_profile.as_ref() else {
            return;
        };
        let Some(tr) = prof.top_tracks.get(idx) else {
            return;
        };
        let mut job = Job::from_spec(tr, prof.image_url.as_deref());
        job.play = auto_play;
        self.request_track(job);
    }

    fn start_album_download_track(&mut self, idx: usize, auto_play: bool) {
        let Some(det) = self.album_detail.as_ref() else {
            return;
        };
        let Some(tr) = det.tracks.get(idx) else {
            return;
        };
        let mut job = Job::from_spec(tr, det.cover_url.as_deref());
        job.play = auto_play;
        self.request_track(job);
    }

    fn start_album_import_all(&mut self) {
        let Some(det) = self.album_detail.clone() else {
            return;
        };
        self.queue_collection(det.tracks, det.cover_url, Some(det.title.clone()), false, det.title);
    }

    fn start_spotify_import_all(&mut self) {
        let Some(col) = self.spotify_open_col.clone() else {
            return;
        };
        let liked = matches!(col.kind, SpotifyCollectionKind::LikedSongs);
        let playlist = (!liked).then(|| col.name.clone());
        self.queue_collection(self.spotify_tracks.clone(), col.cover_url, playlist, liked, col.name);
    }

    fn start_artist_import_all(&mut self) {
        let Some(prof) = self.artist_profile.clone() else {
            return;
        };
        let label = format!("{} Top Tracks", prof.name);
        self.queue_collection(prof.top_tracks, prof.image_url, Some(label.clone()), false, label);
    }

    fn queue_collection(
        &mut self,
        tracks: Vec<SpotifyTrackSpec>,
        cover: Option<String>,
        playlist: Option<String>,
        liked: bool,
        label: String,
    ) {
        if tracks.is_empty() {
            return;
        }
        let jobs = collection_jobs(&tracks, cover.as_deref(), playlist.as_deref(), liked);
        // Songs already on disk only need adding to the playlist.
        let have: Vec<String> = jobs.iter().filter_map(|j| self.find_saved(j)).collect();
        self.edit(|lib| {
            for file in &have {
                if let Some(name) = &playlist {
                    add_track_to_playlist(lib, name, file);
                }
                if liked {
                    if let Some(e) = lib.entries.get_mut(file) {
                        e.liked = true;
                    }
                }
            }
        });
        let missing: Vec<Job> = jobs.into_iter().filter(|j| self.find_saved(j).is_none()).collect();
        let n = missing.len();
        for job in missing {
            self.request_track(job);
        }
        self.set_notice(format!("'{label}': {n} to download, {} already saved", have.len()));
    }

    fn logout_spotify(&mut self) {
        let kept_links = self.spotify.saved_links.clone();
        clear_spotify_session();
        self.spotify = SpotifySession {
            saved_links: kept_links,
            ..Default::default()
        };
        if !self.spotify.saved_links.is_empty() {
            let _ = save_spotify_session(&self.spotify);
        }
        self.spotify_cols = saved_links_as_collections(&self.spotify);
        self.spotify_open_col = None;
        self.spotify_tracks.clear();
        self.status = "Logged out of Spotify OAuth (saved public links kept).".into();
    }

    fn start_search(&mut self) {
        let q = self.input_buf.trim().to_string();
        self.input_buf.clear();
        if q.is_empty() {
            if !self.search_results.is_empty() {
                self.input_mode = InputMode::SearchResults;
            } else {
                self.input_mode = InputMode::Normal;
            }
            return;
        }
        if parse_spotify_artist_id(&q).is_some() {
            self.open_artist_profile(&q, None);
            return;
        }
        if q.contains("open.spotify.com/") || q.starts_with("spotify:") || expand_local_path(&q).exists() {
            self.start_smart_import(q);
            return;
        }
        self.run_search(q, false);
    }

    fn run_search(&mut self, q: String, force_refresh: bool) {
        self.search_req_id += 1;
        let req_id = self.search_req_id;
        self.last_search_query = q.clone();
        self.search_tab = SearchTab::Songs;
        self.view = View::Search;
        self.focus = Focus::Main;

        if !force_refresh {
            if let Some(cached) = self.meta_cache.get_search(&q).cloned() {
                self.busy = false;
                let mut jobs: Vec<(String, String)> = cached
                    .songs
                    .iter()
                    .filter(|r| !r.thumbnail.is_empty())
                    .map(|r| (format!("yt:{}", r.id), r.thumbnail.clone()))
                    .collect();
                jobs.extend(cached.albums.iter().filter_map(|a| {
                    let u = a.cover_url.as_ref()?;
                    Some((format!("url:{u}"), u.clone()))
                }));
                self.search_results = cached.songs;
                self.search_albums_list = cached.albums;
                self.search_state.select(if self.search_results.is_empty() {
                    None
                } else {
                    Some(0)
                });
                self.search_album_state
                    .select(if self.search_albums_list.is_empty() {
                        None
                    } else {
                        Some(0)
                    });
                if self.search_results.is_empty() && !self.search_albums_list.is_empty() {
                    self.search_tab = SearchTab::AllReleases;
                }
                self.input_mode = InputMode::SearchResults;
                self.prime_thumbs(jobs);
                let search_artists: Vec<String> = self
                    .search_results
                    .iter()
                    .take(12)
                    .map(|r| r.song_name().1)
                    .collect();
                for ar in search_artists {
                    self.request_artist_streams(&ar, None, true);
                }
                self.set_notice(format!(
                    "{} songs, {} releases for '{}'",
                    self.search_results.len(),
                    self.search_albums_list.len(),
                    self.last_search_query
                ));
                return;
            }
        }

        self.search_results.clear();
        self.search_albums_list.clear();
        self.search_album_state.select(None);
        self.busy = true;
        self.input_mode = InputMode::Normal;
        self.set_notice(format!("Searching for '{q}'..."));
        let tx_yt = self.tx.clone();
        let q_yt = q.clone();
        thread::spawn(move || {
            let res = search_songs(&q_yt);
            let _ = tx_yt.send(WorkerMsg::SearchDone(req_id, q_yt, res));
        });
        let tx_al = self.tx.clone();
        let q_al = q;
        thread::spawn(move || {
            let res = search_albums(&q_al);
            let _ = tx_al.send(WorkerMsg::SearchAlbumsDone(req_id, q_al, res));
        });
    }

    fn start_download_search_result(&mut self, auto_play: bool) {
        let Some(i) = self.search_state.selected() else {
            return;
        };
        let Some(item) = self.search_results.get(i) else {
            return;
        };
        let mut job = Job::from_upload(item);
        job.play = auto_play;
        self.request_track(job);
    }

    fn start_smart_import(&mut self, raw: String) {
        let input = raw.trim().to_string();
        if input.is_empty() {
            self.input_mode = InputMode::Normal;
            return;
        }
        if parse_spotify_artist_id(&input).is_some() {
            self.open_artist_profile(&input, None);
            return;
        }
        self.busy = true;
        self.input_mode = InputMode::Normal;
        let dir = self.dir.clone();
        let max_bytes = self.max_bytes;
        let tx = self.tx.clone();

        if expand_local_path(&input).exists() {
            let local_p = expand_local_path(&input);
            if let Some(bundle) = parse_spotify_export_file(&local_p) {
                let jobs = collection_jobs(&bundle.tracks, None, Some(&bundle.collection_name), false);
                let _ = tx.send(WorkerMsg::Jobs(bundle.collection_name, jobs));
                return;
            }
            self.set_notice(format!("Importing local music from '{input}'..."));
            thread::spawn(move || {
                let res = import_local_music(&dir, &input, max_bytes);
                let _ = tx.send(WorkerMsg::ImportDone(res));
            });
            return;
        }

        if input.contains("open.spotify.com/") || input.starts_with("spotify:") {
            self.set_notice("Fetching Spotify metadata...");
            thread::spawn(move || {
                let msg = match fetch_spotify_metadata(&input) {
                    Ok(b) => {
                        let playlist = (b.kind != "track").then_some(b.collection_name.as_str());
                        let jobs = collection_jobs(&b.tracks, b.cover_url.as_deref(), playlist, false);
                        WorkerMsg::Jobs(b.collection_name.clone(), jobs)
                    }
                    Err(e) => WorkerMsg::ImportDone(Err(e)),
                };
                let _ = tx.send(msg);
            });
            return;
        }

        self.set_notice(format!("Looking up '{input}'..."));
        thread::spawn(move || {
            let msg = match search_songs(&input) {
                Ok(list) if !list.is_empty() => {
                    let take = if input.starts_with("http") { list.len() } else { 1 };
                    let jobs = list.iter().take(take).map(Job::from_upload).collect();
                    WorkerMsg::Jobs(input, jobs)
                }
                Ok(_) => WorkerMsg::ImportDone(Err(format!("Nothing found for '{input}'"))),
                Err(e) => WorkerMsg::ImportDone(Err(e)),
            };
            let _ = tx.send(msg);
        });
    }

    fn trigger_button(&mut self, action: ButtonAction) {
        match action {
            ButtonAction::Home => {
                self.view = View::AllTracks;
                self.sidebar_state.select(Some(0));
                self.input_mode = InputMode::Normal;
                self.focus = Focus::Main;
                self.rebuild_track_list();
            }
            ButtonAction::SearchBtn => {
                if matches!(self.input_mode, InputMode::Search) && !self.input_buf.trim().is_empty() {
                    self.start_search();
                } else if !self.busy {
                    self.input_buf.clear();
                    self.view = View::Search;
                    self.focus = Focus::Main;
                    self.input_mode = InputMode::Search;
                    self.status = "Type song name, artist, or Spotify / music URL -> press Enter or click [ Search ]".into();
                }
            }
            ButtonAction::Settings => self.open_settings_view(),
            ButtonAction::Prev => self.play_prev(),
            ButtonAction::PlayPause => self.toggle_play_or_start(),
            ButtonAction::Next => self.play_next(false),
            ButtonAction::Shuffle => {
                self.shuffle = !self.shuffle;
                let cur = self.player.current_file.clone();
                self.rebuild_upcoming(cur.as_deref());
                self.set_notice(format!("Shuffle: {}", if self.shuffle { "on" } else { "off" }));
            }
            ButtonAction::Repeat => {
                self.repeat = self.repeat.next();
                let cur = self.player.current_file.clone();
                self.rebuild_upcoming(cur.as_deref());
                self.set_notice(format!("Repeat: {}", self.repeat.label()));
            }
            ButtonAction::Like => self.toggle_like(),
            ButtonAction::VolDown => {
                let v = self.player.volume - 5;
                self.set_volume_saved(v);
            }
            ButtonAction::VolUp => {
                let v = self.player.volume + 5;
                self.set_volume_saved(v);
            }
            ButtonAction::Import => {
                if !self.busy {
                    self.input_buf.clear();
                    self.input_mode = InputMode::Import;
                }
            }
            ButtonAction::ToggleLyrics => {
                self.show_lyrics_pane = !self.show_lyrics_pane;
                if self.show_lyrics_pane {
                    self.show_queue_pane = false;
                    if self.focus == Focus::QueuePane {
                        self.focus = Focus::Main;
                    }
                }
                self.set_notice(format!(
                    "Live lyrics: {}",
                    if self.show_lyrics_pane { "on" } else { "off" }
                ));
            }
            ButtonAction::LyricsReturn => {
                self.lyrics_scroll_offset = 0;
            }
            ButtonAction::OpenQueue => {
                self.view = View::Queue;
                self.show_queue_pane = false;
                self.sidebar_state.select(Some(2));
                self.focus = Focus::Main;
                self.input_mode = InputMode::Normal;
                self.rebuild_track_list();
                self.clamp_queue_selection();
            }
            ButtonAction::ToggleQueuePane => {
                if matches!(self.view, View::Queue) {
                    self.view = View::AllTracks;
                    self.sidebar_state.select(Some(0));
                    self.focus = Focus::Main;
                    self.rebuild_track_list();
                } else {
                    self.show_queue_pane = !self.show_queue_pane;
                    if self.show_queue_pane {
                        self.show_lyrics_pane = false;
                        self.clamp_queue_selection();
                    } else if self.focus == Focus::QueuePane {
                        self.focus = Focus::Main;
                    }
                }
            }
            ButtonAction::CloseQueuePane => {
                self.show_queue_pane = false;
                if self.focus == Focus::QueuePane {
                    self.focus = Focus::Main;
                }
            }
            ButtonAction::QueueTab(tab) => {
                if self.queue_tab != tab {
                    self.queue_tab = tab;
                    self.queue_scroll = 0;
                    self.queue_selected = None;
                    self.clamp_queue_selection();
                }
            }
            ButtonAction::OpenPlayContext => {
                self.open_play_context_source();
            }
            ButtonAction::RemoveManualQueue(idx) => {
                self.remove_queue_target(&QueueRowTarget::Manual(idx));
            }
            ButtonAction::RemoveUpcoming(idx) => {
                self.remove_queue_target(&QueueRowTarget::Upcoming(idx));
            }
            ButtonAction::PlayQueueRow(sel_idx) => {
                let targets = self.queue_selectable_targets();
                if let Some(target) = targets.get(sel_idx).cloned() {
                    self.queue_selected = Some(sel_idx);
                    self.activate_queue_target(target);
                }
            }
            ButtonAction::CacheDec => self.adjust_cache_limit(-100),
            ButtonAction::CacheInc => self.adjust_cache_limit(100),
            ButtonAction::PruneCache => {
                let (dir, max) = (self.dir.clone(), self.max_bytes);
                let (n, freed) = self.edit(|lib| prune_lru(&dir, lib, max));
                self.rebuild_track_list();
                self.set_notice(if n > 0 {
                    format!("Pruned {n} tracks (freed {})", fmt_mb(freed))
                } else {
                    format!(
                        "Cache under {} ({})",
                        fmt_mb(self.max_bytes),
                        fmt_mb(total_cache_bytes(&self.lib))
                    )
                });
            }
            ButtonAction::SpotifyAddUrl => {
                if !self.busy {
                    self.input_buf.clear();
                    self.input_mode = InputMode::SpotifyAddUrl;
                }
            }
            ButtonAction::SpotifyLoginPrompt => {
                if !self.busy {
                    self.input_buf = self.spotify.client_id.clone();
                    self.input_mode = InputMode::SpotifyClientId;
                }
            }
            ButtonAction::SpotifyDashboard => {
                open_url_in_browser("https://developer.spotify.com/dashboard");
                self.status = format!(
                    "Opened Spotify Dashboard -- set Redirect URI to {SPOTIFY_REDIRECT_URI}, then click OAuth Login"
                );
            }
            ButtonAction::SpotifyRefresh => {
                self.meta_cache.clear_spotify_tracks(&self.dir);
                if let Some(col) = self.spotify_open_col.clone() {
                    self.busy = true;
                    self.status = format!("Refreshing Spotify '{}'...", col.name);
                    let mut sess = self.spotify.clone();
                    let tx = self.tx.clone();
                    thread::spawn(move || {
                        let res = fetch_collection_tracks(&mut sess, &col).map(|tracks| (col, tracks));
                        let _ = tx.send(WorkerMsg::SpotifyTracksDone(res));
                    });
                } else {
                    self.spotify_open_col = None;
                    self.spotify_tracks.clear();
                    self.start_spotify_load_collections();
                }
            }
            ButtonAction::SpotifyLogout => self.logout_spotify(),
            ButtonAction::ToggleDownloads => {
                self.show_downloads_menu = !self.show_downloads_menu;
                if self.show_downloads_menu {
                    self.genius_popup = None;
                }
            }
            ButtonAction::ClosePopup => {
                self.genius_popup = None;
                self.show_downloads_menu = false;
                self.show_help = false;
                if matches!(self.input_mode, InputMode::CommandPalette) {
                    self.input_mode = InputMode::Normal;
                    self.input_buf.clear();
                }
            }
            ButtonAction::ToggleLikeArtist => self.toggle_like_current_artist(),
            ButtonAction::ToggleCensor => self.toggle_censor(),
            ButtonAction::CensorStyle => self.cycle_censor_style(),
            ButtonAction::Speed(up) => self.change_tune(|t| t.step_speed(up)),
            ButtonAction::Pitch(up) => self.change_tune(|t| t.step_pitch(up)),
            ButtonAction::ToggleTuneLink => self.change_tune(tempo::Tune::toggle_link),
            ButtonAction::ResetTune => self.change_tune(tempo::Tune::reset),
            ButtonAction::OpenVisualizer => self.open_visualizer_view(),
            ButtonAction::OpenCinema => self.open_cinema_view(),
            ButtonAction::CinemaStyle(style) => self.set_cinema_style(style),
            ButtonAction::CycleCinemaStyle => {
                let next = self.cinema.style.next();
                self.set_cinema_style(next);
            }
            ButtonAction::ToggleCinemaHud => {
                self.cinema.show_hud = !self.cinema.show_hud;
            }
            ButtonAction::HyperAnalyze => self.start_hyper_analyze(),
            ButtonAction::ToggleHyperAuto => {
                let off = self.edit(|lib| {
                    lib.hyper_auto_off = !lib.hyper_auto_off;
                    lib.hyper_auto_off
                });
                self.set_notice(if off {
                    "Auto Hyper-Analyze off"
                } else {
                    "Auto Hyper-Analyze on: songs are analyzed in the background before they play"
                });
            }
            ButtonAction::ToggleHyperInfo => {
                self.show_hyper_info = !self.show_hyper_info;
            }
            ButtonAction::ToggleEditBackdrops => {
                self.toggle_effect(effects::EffectId::EditBackdrops);
            }
            ButtonAction::VizMode(mode) => self.set_viz_mode(mode),
            ButtonAction::CycleVizMode => {
                let next = self.lib.viz_mode.next();
                self.set_viz_mode(next);
            }
            ButtonAction::ToggleEq => self.change_eq(|eq| eq.enabled = !eq.enabled),
            ButtonAction::EqPreset(idx) => self.change_eq(|eq| eq.apply_preset(idx)),
            ButtonAction::EqReset => self.change_eq(|eq| {
                eq.reset();
                eq.enabled = true;
            }),
            ButtonAction::SettingsTab(tab) => {
                self.settings_tab = tab;
                self.focus = Focus::Main;
            }
            ButtonAction::EffectPreset(preset) => self.apply_effect_preset(preset),
            ButtonAction::SetupWhisperSync => {
                if !self.busy && !sync::available() {
                    self.busy = true;
                    self.set_notice("Installing Whisper forced-alignment venv (faster-whisper)...");
                    let tx = self.tx.clone();
                    thread::spawn(move || {
                        let _ = tx.send(WorkerMsg::SyncSetupDone(sync::setup()));
                    });
                }
            }
            ButtonAction::ToggleSurround51 => self.toggle_surround_51(),
            ButtonAction::CrossfadeStep(d) => self.crossfade_step(d),
            ButtonAction::EqFadeStep(d) => self.fade_step(true, d),
            ButtonAction::FxFadeStep(d) => self.fade_step(false, d),
            ButtonAction::ToggleCrossfadeSmart => self.toggle_crossfade_smart(),
            ButtonAction::ToggleCrossfadeBeatmatch => self.toggle_crossfade_beatmatch(),
            ButtonAction::SetupSurround51 => self.start_surround_setup(),
            ButtonAction::ArtistImportAll => self.start_artist_import_all(),
            ButtonAction::ArtistTab(tab) => {
                self.artist_tab = tab;
                if tab != ArtistTab::TopTracks {
                    let n = self.filtered_artist_albums().len();
                    self.artist_album_state.select(if n > 0 { Some(0) } else { None });
                }
            }
            ButtonAction::SearchTab(tab) => {
                self.search_tab = tab;
                if tab != SearchTab::Songs {
                    let n = self.filtered_search_albums().len();
                    self.search_album_state.select(if n > 0 { Some(0) } else { None });
                }
            }
            ButtonAction::AlbumImportAll => self.start_album_import_all(),
            ButtonAction::AlbumBack => {
                let target = self.album_return_view.clone();
                self.view = target;
                self.focus = Focus::Main;
                if matches!(self.view, View::Search)
                    && (!self.search_results.is_empty() || !self.search_albums_list.is_empty())
                {
                    self.input_mode = InputMode::SearchResults;
                } else {
                    self.input_mode = InputMode::Normal;
                    self.rebuild_track_list();
                }
            }
            ButtonAction::OpenAlbumArtist => {
                if let Some(det) = self.album_detail.clone() {
                    if !det.artist.trim().is_empty() {
                        self.open_artist_profile(&det.artist, None);
                    }
                }
            }
            ButtonAction::CycleReverb => {
                let next = self.lib.dsp.reverb.next();
                self.change_dsp(|d| d.reverb = next, format!("Reverb: {}", next.label()));
            }
            ButtonAction::Toggle8D => {
                let next = !self.lib.dsp.spatial_8d;
                self.change_dsp(
                    |d| d.spatial_8d = next,
                    format!("8D Spatial Audio: {}", if next { "ON" } else { "OFF" }),
                );
            }
            ButtonAction::CycleStereo => {
                let next = self.lib.dsp.stereo.next();
                self.change_dsp(|d| d.stereo = next, format!("Stereo: {}", next.label()));
            }
            ButtonAction::UwCutoff(d) => {
                self.change_dsp(
                    |x| {
                        x.step_uw_cutoff(d);
                        x.tone = dsp::ToneFilter::Underwater;
                    },
                    "Underwater muffle",
                );
                let c = self.lib.dsp.uw_cutoff_hz;
                self.set_notice(format!("Underwater muffle: low-pass at {c} Hz"));
            }
            ButtonAction::UwWarmth(d) => {
                self.change_dsp(
                    |x| {
                        x.step_uw_warmth(d);
                        x.tone = dsp::ToneFilter::Underwater;
                    },
                    "Underwater warmth",
                );
                let w = self.lib.dsp.uw_warmth_db;
                self.set_notice(format!("Underwater warmth: +{w} dB"));
            }
            ButtonAction::CycleToneFilter => {
                let next = self.lib.dsp.tone.next();
                self.change_dsp(|d| d.tone = next, format!("Tone Filter: {}", next.label()));
            }
            ButtonAction::ToggleVocalCut => {
                let next = !self.lib.dsp.vocal_cut;
                self.change_dsp(
                    |d| d.vocal_cut = next,
                    format!("Karaoke Vocal Cut: {}", if next { "ON" } else { "OFF" }),
                );
            }
            ButtonAction::ToggleNormalize => {
                let next = !self.lib.dsp.normalize;
                self.change_dsp(
                    |d| d.normalize = next,
                    format!("Loudness Normalizer: {}", if next { "ON" } else { "OFF" }),
                );
            }
            ButtonAction::DspReset => {
                self.change_dsp(|d| d.reset(), "Audio DSP effects reset");
            }
            ButtonAction::AudioVibe(vibe) => self.apply_audio_vibe(vibe),
            ButtonAction::ThemePreset(preset) => self.set_theme_preset(preset),
            ButtonAction::CycleTheme => {
                let next = self.lib.theme_preset.next();
                self.set_theme_preset(next);
            }
            ButtonAction::ToggleEffect(id) => self.toggle_effect(id),
            ButtonAction::ToggleMute => self.toggle_mute(),
            ButtonAction::CycleSort => {
                let next = self.edit(|lib| {
                    lib.sort_order = lib.sort_order.next();
                    lib.sort_order
                });
                self.rebuild_track_list();
                self.set_notice(format!("Library sort: {}", next.label()));
            }
            ButtonAction::StartLibraryFilter => {
                if !matches!(
                    self.view,
                    View::AllTracks | View::Liked | View::Queue | View::Playlist(_)
                ) {
                    self.view = View::AllTracks;
                    self.sidebar_state.select(Some(0));
                }
                self.focus = Focus::Main;
                self.input_mode = InputMode::LibraryFilter;
                self.rebuild_track_list();
            }
            ButtonAction::ClearLibraryFilter => {
                self.library_filter.clear();
                if matches!(self.input_mode, InputMode::LibraryFilter) {
                    self.input_mode = InputMode::Normal;
                }
                self.rebuild_track_list();
                self.set_notice("Library filter cleared");
            }
            ButtonAction::StepAbLoop => {
                if self.pb.active {
                    let msg = self.ab_loop.step(self.smooth_pos);
                    self.set_notice(msg);
                } else {
                    self.set_notice("Play a track first to set an A-B loop");
                }
            }
            ButtonAction::ClearAbLoop => {
                self.ab_loop.clear();
                self.set_notice("A-B Loop: cleared");
            }
            ButtonAction::CycleSleepTimer => {
                let (label, restore) = self.sleep_timer.cycle();
                if let Some(v) = restore {
                    self.player.set_volume(v);
                }
                self.set_notice(label);
            }
            ButtonAction::SetSleepMinutes(mins) => {
                if let Some(v) = self.sleep_timer.saved_volume.take() {
                    self.player.set_volume(v);
                }
                self.sleep_timer.set_minutes(mins);
                self.set_notice(if mins == 0 {
                    "Sleep timer: off".into()
                } else {
                    format!("Sleep timer: {mins} min")
                });
            }
            ButtonAction::SetSleepEndOfTrack => {
                if let Some(v) = self.sleep_timer.saved_volume.take() {
                    self.player.set_volume(v);
                }
                self.sleep_timer.set_end_of_track();
                self.set_notice("Sleep timer: end of track");
            }
            ButtonAction::JumpToPlaying => self.jump_to_playing(),
            ButtonAction::ToggleHelp => {
                self.show_help = !self.show_help;
                if self.show_help {
                    self.show_downloads_menu = false;
                    self.genius_popup = None;
                }
            }
            ButtonAction::ClearQueue => {
                let n = self.queue.len();
                self.queue.clear();
                if matches!(self.view, View::Queue) {
                    self.rebuild_track_list();
                }
                self.clamp_queue_selection();
                self.set_notice(if n > 0 {
                    format!("Cleared {n} queued tracks")
                } else {
                    "Queue is already empty".into()
                });
            }
            ButtonAction::OpenStats => self.open_stats_view(),
            ButtonAction::StatsTab(tab) => {
                self.view = View::Stats;
                self.focus = Focus::Main;
                self.stats_tab = tab;
                self.stats_list_state = ListState::default();
                self.refresh_stats_summary(true);
            }
            ButtonAction::StatsRange(range) => {
                self.view = View::Stats;
                self.focus = Focus::Main;
                self.stats_range = range;
                self.stats_list_state = ListState::default();
                self.refresh_stats_summary(true);
                self.set_notice(format!("Stats range: {}", range.label()));
            }
            ButtonAction::CycleStatsRange => {
                let next = self.stats_range.next();
                self.stats_range = next;
                self.stats_list_state = ListState::default();
                self.refresh_stats_summary(true);
                self.set_notice(format!("Stats range: {}", next.label()));
            }
            ButtonAction::ToggleStatsSort => {
                let next = self.stats_sort.toggle();
                self.stats_sort = next;
                self.stats_list_state = ListState::default();
                self.refresh_stats_summary(true);
                self.set_notice(format!("Stats ranked by: {}", next.label()));
            }
            ButtonAction::LastFmLoginPrompt => {
                self.input_buf.clear();
                self.input_mode = InputMode::LastFmCreds;
            }
            ButtonAction::LastFmCreateKey => {
                open_url_in_browser(scrobble::LASTFM_CREATE_KEY_URL);
                self.set_notice("Opened Last.fm API key page — copy API key & shared secret, then click Connect Last.fm");
            }
            ButtonAction::LastFmOpenProfile => {
                if self.scrobble.lastfm.is_connected() {
                    let url = self.scrobble.lastfm.profile_url();
                    open_url_in_browser(&url);
                    self.set_notice(format!("Opened {url}"));
                }
            }
            ButtonAction::LastFmToggle => {
                if self.scrobble.lastfm.is_connected() {
                    self.scrobble.lastfm.enabled = !self.scrobble.lastfm.enabled;
                    let _ = scrobble::save_config(&self.scrobble);
                    let st = if self.scrobble.lastfm.enabled { "ON" } else { "OFF" };
                    self.set_notice(format!("Last.fm scrobbling: {st}"));
                }
            }
            ButtonAction::LastFmLogout => {
                self.scrobble.lastfm = scrobble::LastFmConfig::default();
                let _ = scrobble::save_config(&self.scrobble);
                self.set_notice("Disconnected Last.fm");
            }
            ButtonAction::ListenBrainzLoginPrompt => {
                self.input_buf.clear();
                self.input_mode = InputMode::ListenBrainzToken;
            }
            ButtonAction::ListenBrainzGetToken => {
                open_url_in_browser(scrobble::LISTENBRAINZ_SETTINGS_URL);
                self.set_notice("Opened ListenBrainz settings — copy your User Token, then click Connect Token");
            }
            ButtonAction::ListenBrainzOpenProfile => {
                if self.scrobble.listenbrainz.is_connected() {
                    let url = self.scrobble.listenbrainz.profile_url();
                    open_url_in_browser(&url);
                    self.set_notice(format!("Opened {url}"));
                }
            }
            ButtonAction::ListenBrainzToggle => {
                if self.scrobble.listenbrainz.is_connected() {
                    self.scrobble.listenbrainz.enabled = !self.scrobble.listenbrainz.enabled;
                    let _ = scrobble::save_config(&self.scrobble);
                    let st = if self.scrobble.listenbrainz.enabled { "ON" } else { "OFF" };
                    self.set_notice(format!("ListenBrainz scrobbling: {st}"));
                }
            }
            ButtonAction::ListenBrainzLogout => {
                self.scrobble.listenbrainz = scrobble::ListenBrainzConfig::default();
                let _ = scrobble::save_config(&self.scrobble);
                self.set_notice("Disconnected ListenBrainz");
            }
            ButtonAction::FlushScrobbles => {
                if self.scrobble.any_active() {
                    let tx = self.tx.clone();
                    self.set_notice("Flushing queued scrobbles...");
                    thread::spawn(move || {
                        let res = scrobble::submit_and_flush(None);
                        let _ = tx.send(WorkerMsg::ScrobbleDone(res));
                    });
                }
            }
        }
    }

    fn set_eq_from_slider(&mut self, r: Rect, band: usize, row: u16) {
        self.eq_band = band;
        let h = r.height.saturating_sub(1).max(1) as f64;
        let rel = row.saturating_sub(r.y) as f64;
        let frac = (1.0 - rel / h).clamp(0.0, 1.0);
        let db = eq::MIN_DB + frac * (eq::MAX_DB - eq::MIN_DB);
        self.change_eq(|eq| eq.set_band(band, db));
    }

    fn handle_mouse(&mut self, kind: MouseEventKind, col: u16, row: u16) {
        self.mouse_pos = (col, row);
        match kind {
            MouseEventKind::Moved => {}
            MouseEventKind::Up(MouseButton::Left) => {
                self.queue_drag = None;
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some(mut drag) = self.queue_drag {
                    let qrows = self.hits.queue_rows.clone();
                    for (r, sel_idx, target) in qrows {
                        if row >= r.y && row < r.bottom() && rect_contains(self.hits.queue_area, col, row) {
                            match (drag.section, target) {
                                (QueueSectionKind::Manual, QueueRowTarget::Manual(dst)) if dst != drag.index => {
                                    if drag.index < self.queue.len() && dst < self.queue.len() {
                                        if let Some(item) = self.queue.remove(drag.index) {
                                            self.queue.insert(dst, item);
                                            drag.index = dst;
                                            drag.moved = true;
                                            self.queue_drag = Some(drag);
                                            self.queue_selected = Some(sel_idx);
                                            self.rebuild_track_list();
                                        }
                                    }
                                    return;
                                }
                                (QueueSectionKind::Upcoming, QueueRowTarget::Upcoming(dst)) if dst != drag.index => {
                                    if drag.index < self.upcoming.len() && dst < self.upcoming.len() {
                                        if let Some(item) = self.upcoming.remove(drag.index) {
                                            self.upcoming.insert(dst, item);
                                            drag.index = dst;
                                            drag.moved = true;
                                            self.queue_drag = Some(drag);
                                            self.queue_selected = Some(sel_idx);
                                            self.rebuild_track_list();
                                        }
                                    }
                                    return;
                                }
                                _ => {}
                            }
                        }
                    }
                    return;
                }
                let sliders = self.hits.eq_sliders.clone();
                for (r, band) in sliders {
                    if rect_contains(r, col, row) {
                        self.set_eq_from_slider(r, band, row);
                        return;
                    }
                }
            }
            MouseEventKind::ScrollUp => {
                let sliders = self.hits.eq_sliders.clone();
                for (r, band) in sliders {
                    if rect_contains(r, col, row) {
                        self.eq_band = band;
                        self.change_eq(|eq| eq.step_band(band, 1.0));
                        return;
                    }
                }
                if rect_contains(self.hits.controls_bar, col, row) {
                    let v = self.player.volume + 5;
                    self.set_volume_saved(v);
                } else if rect_contains(self.hits.queue_area, col, row) {
                    self.queue_scroll = self.queue_scroll.saturating_sub(2);
                } else if rect_contains(self.hits.lyrics_area, col, row) {
                    self.scroll_lyrics(-2);
                } else {
                    self.move_cursor(-1);
                }
            }
            MouseEventKind::ScrollDown => {
                let sliders = self.hits.eq_sliders.clone();
                for (r, band) in sliders {
                    if rect_contains(r, col, row) {
                        self.eq_band = band;
                        self.change_eq(|eq| eq.step_band(band, -1.0));
                        return;
                    }
                }
                if rect_contains(self.hits.controls_bar, col, row) {
                    let v = self.player.volume - 5;
                    self.set_volume_saved(v);
                } else if rect_contains(self.hits.queue_area, col, row) {
                    self.queue_scroll = self.queue_scroll.saturating_add(2);
                } else if rect_contains(self.hits.lyrics_area, col, row) {
                    self.scroll_lyrics(2);
                } else {
                    self.move_cursor(1);
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                // 0. Floating Help modal or Command Palette captures clicks first
                if self.show_help {
                    if !rect_contains(self.hits.popup_rect, col, row) {
                        self.show_help = false;
                        return;
                    }
                    let buttons = self.hits.buttons.clone();
                    for (r, act) in buttons {
                        if matches!(act, ButtonAction::ClosePopup) && rect_contains(r, col, row) {
                            self.show_help = false;
                            return;
                        }
                    }
                    return;
                }
                if matches!(self.input_mode, InputMode::CommandPalette) {
                    let buttons = self.hits.buttons.clone();
                    for (r, act) in buttons {
                        if rect_contains(r, col, row) {
                            self.input_mode = InputMode::Normal;
                            self.input_buf.clear();
                            self.trigger_button(act);
                            return;
                        }
                    }
                    if !rect_contains(self.hits.modal, col, row) {
                        self.input_mode = InputMode::Normal;
                        self.input_buf.clear();
                    }
                    return;
                }
                // 1. Floating Genius popup captures clicks first
                if self.genius_popup.is_some() {
                    let buttons = self.hits.buttons.clone();
                    for (r, act) in buttons {
                        if matches!(act, ButtonAction::ClosePopup) && rect_contains(r, col, row) {
                            self.genius_popup = None;
                            return;
                        }
                    }
                    if !rect_contains(self.hits.popup_rect, col, row) {
                        self.genius_popup = None;
                    }
                    return;
                }

                // 2. Floating Downloads dropdown captures clicks before underlying UI
                if self.show_downloads_menu {
                    let del_btns = self.hits.dl_del_btns.clone();
                    for (r, fname) in del_btns {
                        if rect_contains(r, col, row) {
                            self.delete_track_by_filename(&fname);
                            return;
                        }
                    }
                    let play_rows = self.hits.dl_play_rows.clone();
                    for (r, fname) in play_rows {
                        if rect_contains(r, col, row) {
                            self.play_filename(&fname, true);
                            self.show_downloads_menu = false;
                            return;
                        }
                    }
                    if rect_contains(self.hits.dl_btn, col, row) {
                        self.show_downloads_menu = false;
                        return;
                    }
                    if !rect_contains(self.hits.dl_dropdown, col, row) {
                        self.show_downloads_menu = false;
                        // fall through so clicking outside also interacts cleanly
                    } else {
                        return;
                    }
                }

                // 3. Regular buttons (Top bar, Controls, Artist/Settings/EQ actions)
                let buttons = self.hits.buttons.clone();
                for (r, act) in buttons {
                    if rect_contains(r, col, row) {
                        self.trigger_button(act);
                        return;
                    }
                }

                // 3a. Per-track hamburger "add next to queue" buttons
                if self.hits.modal.is_empty() {
                    let q_btns = self.hits.queue_next_btns.clone();
                    for (r, target) in q_btns {
                        if rect_contains(r, col, row) {
                            self.queue_next_target(target);
                            return;
                        }
                    }
                }

                // 3b. Graphic EQ vertical sliders
                let sliders = self.hits.eq_sliders.clone();
                for (r, band) in sliders {
                    if rect_contains(r, col, row) {
                        self.set_eq_from_slider(r, band, row);
                        return;
                    }
                }

                // 4. Lyric [?] Genius explanation buttons
                let lrc_help = self.hits.lyric_help_btns.clone();
                for (r, lrc_idx) in lrc_help {
                    if rect_contains(r, col, row) {
                        self.open_genius_for_lyric(lrc_idx);
                        return;
                    }
                }

                // 5. Click anywhere on a lyric line -> seek straight to that timestamp & snap back!
                if rect_contains(self.hits.lyrics_area, col, row) {
                    let lrows = self.hits.lyrics_rows.clone();
                    if let Some(&(_, _, target_sec)) = lrows.iter().find(|&&(y, _, _)| y == row) {
                        if self.pb.active {
                            self.player.seek_abs(target_sec);
                            self.smooth_pos = target_sec;
                            self.lyrics_scroll_offset = 0;
                            self.set_notice(format!("Seeked to {}", fmt_time(target_sec)));
                        }
                        return;
                    }
                }

                // 6. Click underlined Artist, Album, or Song-release links anywhere in the UI!
                let artist_links = self.hits.artist_links.clone();
                for (r, artist_name) in artist_links {
                    if rect_contains(r, col, row) {
                        self.open_artist_profile(&artist_name, None);
                        return;
                    }
                }
                let album_id_links = self.hits.album_id_links.clone();
                for (r, album_id, album_title) in album_id_links {
                    if rect_contains(r, col, row) {
                        self.open_album_by_id(album_id, &album_title);
                        return;
                    }
                }
                let album_links = self.hits.album_links.clone();
                for (r, artist_name, album_name) in album_links {
                    if rect_contains(r, col, row) {
                        self.open_album_by_name(&artist_name, &album_name);
                        return;
                    }
                }
                let track_album_links = self.hits.track_album_links.clone();
                for (r, artist_name, track_title, known_album) in track_album_links {
                    if rect_contains(r, col, row) {
                        self.open_track_release(&artist_name, &track_title, &known_album);
                        return;
                    }
                }

                // Click top Search box anytime
                if rect_contains(self.hits.search_box, col, row) {
                    if !self.busy {
                        self.view = View::Search;
                        self.focus = Focus::Main;
                        if !matches!(self.input_mode, InputMode::Search) {
                            self.input_buf.clear();
                            self.input_mode = InputMode::Search;
                        }
                    }
                    return;
                }

                // Click progress bar to seek
                let pb = self.hits.progress_bar;
                if self.pb.active && pb.width > 2 && rect_contains(pb, col, row) {
                    let inner_x = col.saturating_sub(pb.x + 1);
                    let inner_w = pb.width.saturating_sub(2).max(1);
                    let pct = (inner_x as f64 / inner_w as f64) * 100.0;
                    self.player.seek_percent(pct);
                    if self.pb.dur > 0.0 {
                        self.smooth_pos = (pct / 100.0) * self.pb.dur;
                    }
                    return;
                }

                // Click Spotify Queue panel / full Queue view
                if !self.hits.queue_area.is_empty() && rect_contains(self.hits.queue_area, col, row) {
                    self.focus = if self.show_queue_pane && !matches!(self.view, View::Queue) {
                        Focus::QueuePane
                    } else {
                        Focus::Main
                    };
                    let qrows = self.hits.queue_rows.clone();
                    for (r, sel_idx, target) in qrows {
                        if rect_contains(r, col, row) {
                            let click_key = 100_000 + sel_idx;
                            let already_sel = self.queue_selected == Some(sel_idx);
                            let quick_repeat = self
                                .last_click
                                .map(|(i, t)| i == click_key && t.elapsed() < Duration::from_millis(450))
                                .unwrap_or(false);
                            self.queue_selected = Some(sel_idx);
                            self.last_click = Some((click_key, Instant::now()));
                            self.queue_drag = match &target {
                                QueueRowTarget::Manual(i) => Some(QueueDrag {
                                    section: QueueSectionKind::Manual,
                                    index: *i,
                                    moved: false,
                                }),
                                QueueRowTarget::Upcoming(i) => Some(QueueDrag {
                                    section: QueueSectionKind::Upcoming,
                                    index: *i,
                                    moved: false,
                                }),
                                _ => None,
                            };
                            if already_sel || quick_repeat {
                                self.queue_drag = None;
                                self.activate_queue_target(target);
                            }
                            return;
                        }
                    }
                    return;
                }

                // List borders are not rows.
                let list = self.hits.track_list;
                if rect_contains(list, col, row) && (row == list.y || row + 1 == list.bottom()) {
                    return;
                }

                if !matches!(
                    self.input_mode,
                    InputMode::Normal
                        | InputMode::Search
                        | InputMode::SearchResults
                        | InputMode::AddToPlaylist(_)
                ) {
                    return;
                }

                // Click sidebar
                let sb = self.hits.sidebar;
                if matches!(
                    self.input_mode,
                    InputMode::Normal | InputMode::SearchResults | InputMode::Search
                ) && rect_contains(sb, col, row)
                {
                    let rel_y = row.saturating_sub(sb.y + 1) as usize;
                    let idx = self.sidebar_state.offset() + rel_y;
                    let rows = self.sidebar_rows();
                    if let Some((_, entry)) = rows.get(idx) {
                        if !matches!(entry, SidebarEntry::Header) {
                            self.focus = Focus::Sidebar;
                            self.sidebar_state.select(Some(idx));
                            self.activate_sidebar_index(idx);
                        }
                    }
                    return;
                }

                // Click Settings list (Effects toggles OR Spotify collections / tracks)
                if matches!(self.view, View::Settings) && rect_contains(self.hits.settings_list, col, row) {
                    let sl = self.hits.settings_list;
                    let rel_y = row.saturating_sub(sl.y + 1) as usize;
                    self.focus = Focus::Main;
                    if self.settings_tab == SettingsTab::Effects {
                        let idx = self.effects_state.offset() + rel_y / 2;
                        if let Some(&id) = effects::EffectId::ALL.get(idx) {
                            self.effects_state.select(Some(idx));
                            self.toggle_effect(id);
                        }
                        return;
                    }
                    if self.spotify_open_col.is_some() {
                        let idx = self.spotify_track_state.offset() + rel_y;
                        if idx < self.spotify_tracks.len() {
                            self.spotify_track_state.select(Some(idx));
                            self.start_spotify_download_track(idx, true);
                        }
                    } else {
                        let idx = self.spotify_col_state.offset() + rel_y;
                        if idx < self.spotify_cols.len() {
                            self.spotify_col_state.select(Some(idx));
                            self.start_spotify_open_collection(idx);
                        }
                    }
                    return;
                }

                // Click Main Track / Search / Artist Track list
                let tl = self.hits.track_list;
                if rect_contains(tl, col, row) {
                    let rel_y = row.saturating_sub(tl.y + 1) as usize;
                    match &self.input_mode {
                        InputMode::SearchResults => {
                            if self.search_tab == SearchTab::Songs {
                                // Search rows are 2 lines tall with 4x2 thumbnail
                                let idx = self.search_state.offset() + (rel_y / 2);
                                if idx < self.search_results.len() {
                                    self.search_state.select(Some(idx));
                                    self.start_download_search_result(true);
                                }
                            } else {
                                let albums = self.filtered_search_albums();
                                let idx = self.search_album_state.offset() + (rel_y / 2);
                                if idx < albums.len() {
                                    self.search_album_state.select(Some(idx));
                                    self.open_album_by_id(albums[idx].id, &albums[idx].title);
                                }
                            }
                        }
                        InputMode::AddToPlaylist(fname) => {
                            let fname = fname.clone();
                            let idx = self.playlist_pick_state.offset() + rel_y;
                            if let Some(pl) = self.lib.playlists.get(idx) {
                                let pl_name = pl.name.clone();
                                self.edit(|lib| add_track_to_playlist(lib, &pl_name, &fname));
                                self.status = format!("Added to playlist '{pl_name}'");
                                self.input_mode = InputMode::Normal;
                            }
                        }
                        InputMode::Normal => {
                            if matches!(self.view, View::Stats) {
                                self.focus = Focus::Main;
                                if self.stats_tab != StatsTab::Overview {
                                    // Stats rows are 2 lines tall
                                    let idx = self.stats_list_state.offset() + (rel_y / 2);
                                    let total = self.stats_list_len();
                                    if idx < total {
                                        let already_sel = self.stats_list_state.selected() == Some(idx);
                                        let quick_repeat = self
                                            .last_click
                                            .map(|(i, t)| i == idx && t.elapsed() < Duration::from_millis(450))
                                            .unwrap_or(false);
                                        self.stats_list_state.select(Some(idx));
                                        self.last_click = Some((idx, Instant::now()));
                                        if already_sel || quick_repeat {
                                            self.activate_stats_selection();
                                        }
                                    }
                                }
                                return;
                            }
                            if matches!(self.view, View::Artist) {
                                self.focus = Focus::Main;
                                if self.artist_tab == ArtistTab::TopTracks {
                                    // Artist top tracks are 2 lines tall with 4x2 album thumbnail
                                    let idx = self.artist_track_state.offset() + (rel_y / 2);
                                    let total = self
                                        .artist_profile
                                        .as_ref()
                                        .map(|p| p.top_tracks.len())
                                        .unwrap_or(0);
                                    if idx < total {
                                        self.artist_track_state.select(Some(idx));
                                        self.start_artist_download_track(idx, true);
                                    }
                                } else {
                                    let albums = self.filtered_artist_albums();
                                    let idx = self.artist_album_state.offset() + (rel_y / 2);
                                    if idx < albums.len() {
                                        self.artist_album_state.select(Some(idx));
                                        self.open_album_by_id(albums[idx].id, &albums[idx].title);
                                    }
                                }
                                return;
                            }
                            if matches!(self.view, View::Album) {
                                self.focus = Focus::Main;
                                let idx = self.album_track_state.offset() + (rel_y / 2);
                                let total = self
                                    .album_detail
                                    .as_ref()
                                    .map(|d| d.tracks.len())
                                    .unwrap_or(0);
                                if idx < total {
                                    self.album_track_state.select(Some(idx));
                                    self.start_album_download_track(idx, true);
                                }
                                return;
                            }
                            if matches!(self.view, View::Search)
                                && (!self.search_results.is_empty() || !self.search_albums_list.is_empty())
                            {
                                self.input_mode = InputMode::SearchResults;
                                if self.search_tab == SearchTab::Songs {
                                    let idx = self.search_state.offset() + (rel_y / 2);
                                    if idx < self.search_results.len() {
                                        self.search_state.select(Some(idx));
                                        self.start_download_search_result(true);
                                    }
                                } else {
                                    let albums = self.filtered_search_albums();
                                    let idx = self.search_album_state.offset() + (rel_y / 2);
                                    if idx < albums.len() {
                                        self.search_album_state.select(Some(idx));
                                        self.open_album_by_id(albums[idx].id, &albums[idx].title);
                                    }
                                }
                                return;
                            }
                            // Library track rows: 2 lines tall with 4x2 thumbnail
                            let idx = self.track_state.offset() + (rel_y / 2);
                            if idx < self.track_list.len() {
                                self.focus = Focus::Main;
                                let fname = self.track_list[idx].clone();
                                let already_sel = self.track_state.selected() == Some(idx);
                                let quick_repeat = self
                                    .last_click
                                    .map(|(i, t)| i == idx && t.elapsed() < Duration::from_millis(450))
                                    .unwrap_or(false);
                                self.track_state.select(Some(idx));
                                self.last_click = Some((idx, Instant::now()));
                                if already_sel || quick_repeat {
                                    self.play_filename(&fname, true);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn move_cursor(&mut self, delta: isize) {
        match self.input_mode {
            InputMode::SearchResults => {
                if self.search_tab == SearchTab::Songs {
                    if self.search_results.is_empty() {
                        return;
                    }
                    let n = self.search_results.len() as isize;
                    let cur = self.search_state.selected().unwrap_or(0) as isize;
                    self.search_state
                        .select(Some((cur + delta).rem_euclid(n) as usize));
                } else {
                    let len = self.filtered_search_albums().len();
                    if len == 0 {
                        return;
                    }
                    let n = len as isize;
                    let cur = self.search_album_state.selected().unwrap_or(0) as isize;
                    self.search_album_state
                        .select(Some((cur + delta).rem_euclid(n) as usize));
                }
            }
            InputMode::AddToPlaylist(_) => {
                if self.lib.playlists.is_empty() {
                    return;
                }
                let n = self.lib.playlists.len() as isize;
                let cur = self.playlist_pick_state.selected().unwrap_or(0) as isize;
                self.playlist_pick_state
                    .select(Some((cur + delta).rem_euclid(n) as usize));
            }
            InputMode::Normal => match self.focus {
                Focus::Sidebar => {
                    let rows = self.sidebar_rows();
                    if rows.is_empty() {
                        return;
                    }
                    let n = rows.len() as isize;
                    let mut idx = self.sidebar_state.selected().unwrap_or(0) as isize;
                    let step = if delta >= 0 { 1 } else { -1 };
                    for _ in 0..rows.len() {
                        idx = (idx + step).rem_euclid(n);
                        if !matches!(rows[idx as usize].1, SidebarEntry::Header) {
                            self.sidebar_state.select(Some(idx as usize));
                            if !matches!(rows[idx as usize].1, SidebarEntry::NewPlaylist | SidebarEntry::Artist(_)) {
                                self.activate_sidebar_index(idx as usize);
                            }
                            break;
                        }
                    }
                }
                Focus::QueuePane => {
                    self.move_queue_cursor(delta);
                }
                Focus::Main => match self.view {
                    View::Queue => {
                        self.move_queue_cursor(delta);
                    }
                    View::Stats => {
                        let total = self.stats_list_len();
                        if total > 0 {
                            let n = total as isize;
                            let cur = self.stats_list_state.selected().unwrap_or(0) as isize;
                            self.stats_list_state
                                .select(Some((cur + delta).rem_euclid(n) as usize));
                        }
                    }
                    View::Artist => {
                        if self.artist_tab == ArtistTab::TopTracks {
                            let total = self
                                .artist_profile
                                .as_ref()
                                .map(|p| p.top_tracks.len())
                                .unwrap_or(0);
                            if total > 0 {
                                let n = total as isize;
                                let cur = self.artist_track_state.selected().unwrap_or(0) as isize;
                                self.artist_track_state
                                    .select(Some((cur + delta).rem_euclid(n) as usize));
                            }
                        } else {
                            let total = self.filtered_artist_albums().len();
                            if total > 0 {
                                let n = total as isize;
                                let cur = self.artist_album_state.selected().unwrap_or(0) as isize;
                                self.artist_album_state
                                    .select(Some((cur + delta).rem_euclid(n) as usize));
                            }
                        }
                    }
                    View::Album => {
                        let total = self
                            .album_detail
                            .as_ref()
                            .map(|d| d.tracks.len())
                            .unwrap_or(0);
                        if total > 0 {
                            let n = total as isize;
                            let cur = self.album_track_state.selected().unwrap_or(0) as isize;
                            self.album_track_state
                                .select(Some((cur + delta).rem_euclid(n) as usize));
                        }
                    }
                    View::Settings => {
                        if self.settings_tab == SettingsTab::Effects {
                            let n = effects::EffectId::ALL.len() as isize;
                            let cur = self.effects_state.selected().unwrap_or(0) as isize;
                            self.effects_state
                                .select(Some((cur + delta).rem_euclid(n) as usize));
                        } else if self.spotify_open_col.is_some() {
                            if !self.spotify_tracks.is_empty() {
                                let n = self.spotify_tracks.len() as isize;
                                let cur = self.spotify_track_state.selected().unwrap_or(0) as isize;
                                self.spotify_track_state
                                    .select(Some((cur + delta).rem_euclid(n) as usize));
                            }
                        } else if !self.spotify_cols.is_empty() {
                            let n = self.spotify_cols.len() as isize;
                            let cur = self.spotify_col_state.selected().unwrap_or(0) as isize;
                            self.spotify_col_state
                                .select(Some((cur + delta).rem_euclid(n) as usize));
                        }
                    }
                    View::Search => {
                        if self.search_tab == SearchTab::Songs {
                            if !self.search_results.is_empty() {
                                let n = self.search_results.len() as isize;
                                let cur = self.search_state.selected().unwrap_or(0) as isize;
                                self.search_state
                                    .select(Some((cur + delta).rem_euclid(n) as usize));
                            }
                        } else {
                            let len = self.filtered_search_albums().len();
                            if len > 0 {
                                let n = len as isize;
                                let cur = self.search_album_state.selected().unwrap_or(0) as isize;
                                self.search_album_state
                                    .select(Some((cur + delta).rem_euclid(n) as usize));
                            }
                        }
                    }
                    _ => {
                        if self.track_list.is_empty() {
                            return;
                        }
                        let n = self.track_list.len() as isize;
                        let cur = self.track_state.selected().unwrap_or(0) as isize;
                        self.track_state
                            .select(Some((cur + delta).rem_euclid(n) as usize));
                    }
                },
            },
            _ => {}
        }
    }

    fn current_track_entry(&self) -> Option<&TrackEntry> {
        self.player
            .current_file
            .as_deref()
            .and_then(|f| self.lib.entries.get(f))
    }
}

fn collection_jobs(
    tracks: &[SpotifyTrackSpec],
    cover: Option<&str>,
    playlist: Option<&str>,
    liked: bool,
) -> Vec<Job> {
    tracks
        .iter()
        .map(|tr| {
            let mut job = Job::from_spec(tr, cover);
            job.playlist = playlist.map(str::to_string);
            job.liked = liked;
            job
        })
        .collect()
}

fn spawn_thumb_fetcher(jobs: Vec<(String, String)>, tx: Sender<WorkerMsg>) {
    if jobs.is_empty() {
        return;
    }
    // Split across up to 4 lightweight worker threads so search/artist thumbnails pop in almost instantly
    let worker_count = jobs.len().min(4);
    let mut buckets: Vec<Vec<(String, String)>> = (0..worker_count).map(|_| Vec::new()).collect();
    for (i, job) in jobs.into_iter().enumerate() {
        buckets[i % worker_count].push(job);
    }
    for bucket in buckets {
        let tx_c = tx.clone();
        thread::spawn(move || {
            for (key, url) in bucket {
                if let Some(path) = fetch_remote_image_to_temp(&url, &key) {
                    let _ = tx_c.send(WorkerMsg::ThumbReady(key, path));
                }
            }
        });
    }
}

fn rect_contains(r: Rect, col: u16, row: u16) -> bool {
    col >= r.x && col < r.x.saturating_add(r.width) && row >= r.y && row < r.y.saturating_add(r.height)
}

fn fmt_fans(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M fans", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K fans", n as f64 / 1_000.0)
    } else {
        format!("{n} fans")
    }
}

/// Speed and pitch shortcuts.
fn tune_key(c: char) -> Option<ButtonAction> {
    Some(match c {
        '<' => ButtonAction::Speed(false),
        '>' => ButtonAction::Speed(true),
        '{' => ButtonAction::Pitch(false),
        '}' => ButtonAction::Pitch(true),
        't' => ButtonAction::ToggleTuneLink,
        '0' => ButtonAction::ResetTune,
        _ => return None,
    })
}

#[cfg(windows)]
struct HighResTimer;

#[cfg(windows)]
impl HighResTimer {
    fn acquire() -> Self {
        #[link(name = "winmm")]
        extern "system" {
            fn timeBeginPeriod(uPeriod: u32) -> u32;
        }
        unsafe {
            timeBeginPeriod(1);
        }
        Self
    }
}

#[cfg(windows)]
impl Drop for HighResTimer {
    fn drop(&mut self) {
        #[link(name = "winmm")]
        extern "system" {
            fn timeEndPeriod(uPeriod: u32) -> u32;
        }
        unsafe {
            timeEndPeriod(1);
        }
    }
}

#[cfg(unix)]
static QUIT_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn handle_quit_signal(_sig: i32) {
    QUIT_REQUESTED.store(true, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(unix)]
fn install_signal_handlers() {
    extern "C" {
        fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
    }
    const SIGHUP: i32 = 1;
    const SIGTERM: i32 = 15;
    unsafe {
        signal(SIGHUP, handle_quit_signal);
        signal(SIGTERM, handle_quit_signal);
    }
    // Backstop: if the main thread ever gets stuck after a quit signal, don't linger.
    std::thread::spawn(|| {
        while !QUIT_REQUESTED.load(std::sync::atomic::Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(250));
        }
        std::thread::sleep(Duration::from_secs(5));
        std::process::exit(1);
    });
}

/// The fd crossterm reads input from: stdin if it's a tty, else `/dev/tty`.
#[cfg(unix)]
fn input_fd() -> i32 {
    use std::os::unix::io::IntoRawFd;
    static FD: std::sync::OnceLock<i32> = std::sync::OnceLock::new();
    *FD.get_or_init(|| {
        extern "C" {
            fn isatty(fd: i32) -> i32;
        }
        if unsafe { isatty(0) } == 1 {
            0
        } else {
            fs::OpenOptions::new()
                .read(true)
                .open("/dev/tty")
                .map(|f| f.into_raw_fd())
                .unwrap_or(-1)
        }
    })
}

/// `event::poll` replacement. crossterm 0.28 spins forever re-reading a hung-up tty
/// (EOF/EIO is neither WouldBlock nor Interrupted), pegging a core after the terminal
/// window closes. So wait on the tty ourselves and treat hangup as a quit request.
#[cfg(unix)]
fn input_poll(timeout: Duration) -> io::Result<bool> {
    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }
    extern "C" {
        fn poll(fds: *mut PollFd, nfds: std::os::raw::c_ulong, timeout: i32) -> i32;
    }
    const POLLIN: i16 = 0x1;
    const POLLERR: i16 = 0x8;
    const POLLHUP: i16 = 0x10;
    const POLLNVAL: i16 = 0x20;
    let quit = || QUIT_REQUESTED.load(std::sync::atomic::Ordering::Relaxed);
    if quit() {
        return Ok(false);
    }
    let mut pfd = PollFd {
        fd: input_fd(),
        events: POLLIN,
        revents: 0,
    };
    let ms = timeout.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32;
    let n = unsafe { poll(&mut pfd, 1, ms) };
    if n > 0 && pfd.revents & (POLLERR | POLLHUP | POLLNVAL) != 0 {
        QUIT_REQUESTED.store(true, std::sync::atomic::Ordering::Relaxed);
        return Ok(false);
    }
    if quit() {
        return Ok(false);
    }
    // Zero-timeout pass also drains crossterm's SIGWINCH pipe (resize events).
    event::poll(Duration::ZERO)
}

#[cfg(not(unix))]
fn input_poll(timeout: Duration) -> io::Result<bool> {
    event::poll(timeout)
}

/// Disables GPU overlay/debug layers (e.g. global `MANGOHUD=1`) before any threads or
/// Vulkan/wgpu instances are created so they don't inject overhead or log into the TUI.
fn suppress_gpu_overlays() {
    env::set_var("MANGOHUD", "0");
    env::set_var("DISABLE_MANGOHUD", "1");
    env::set_var("ENABLE_VKBASALT", "0");
    env::set_var("VK_LOADER_DEBUG", "none");
    env::set_var("MESA_DEBUG", "silent");
}

/// Redirects fd 2 (`stderr`) to `/dev/null` while the TUI owns the alternate screen so
/// C/C++ libraries (Vulkan, NVIDIA/Mesa drivers, MangoHud, PipeWire, etc.) can never
/// write stray lines over the playbar or desync ratatui's screen buffer.
#[cfg(unix)]
struct StderrGuard {
    saved_fd: i32,
}

#[cfg(unix)]
impl StderrGuard {
    fn suppress() -> Option<Self> {
        use std::os::unix::io::AsRawFd;
        extern "C" {
            fn dup(oldfd: i32) -> i32;
            fn dup2(oldfd: i32, newfd: i32) -> i32;
            fn close(fd: i32) -> i32;
        }
        let devnull = fs::OpenOptions::new().write(true).open("/dev/null").ok()?;
        unsafe {
            let saved_fd = dup(2);
            if saved_fd < 0 {
                return None;
            }
            if dup2(devnull.as_raw_fd(), 2) < 0 {
                close(saved_fd);
                return None;
            }
            Some(Self { saved_fd })
        }
    }
}

#[cfg(unix)]
impl Drop for StderrGuard {
    fn drop(&mut self) {
        extern "C" {
            fn dup2(oldfd: i32, newfd: i32) -> i32;
            fn close(fd: i32) -> i32;
        }
        unsafe {
            dup2(self.saved_fd, 2);
            close(self.saved_fd);
        }
    }
}

/// Temporarily hides the tmux status bar while `itmp` runs inside tmux (unless
/// `ITMP_KEEP_TMUX_BAR=1`), and restores the previous session setting on exit.
#[cfg(unix)]
struct TmuxStatusGuard {
    pane: Option<String>,
    prev_status: String,
    changed: bool,
}

#[cfg(unix)]
impl TmuxStatusGuard {
    fn enter() -> Option<Self> {
        use std::process::{Command, Stdio};
        env::var_os("TMUX")?;
        if env::var("ITMP_KEEP_TMUX_BAR").ok().as_deref() == Some("1") {
            return None;
        }
        let pane = env::var("TMUX_PANE").ok().filter(|s| !s.is_empty());
        let mut q = Command::new("tmux");
        q.arg("show-option");
        if let Some(ref p) = pane {
            q.args(["-t", p]);
        }
        q.args(["-qv", "status"])
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        let prev_status = q
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        if prev_status == "off" {
            return Some(Self {
                pane,
                prev_status,
                changed: false,
            });
        }
        let mut set = Command::new("tmux");
        set.arg("set-option");
        if let Some(ref p) = pane {
            set.args(["-t", p]);
        }
        set.args(["status", "off"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let changed = set.status().is_ok_and(|s| s.success());
        Some(Self {
            pane,
            prev_status,
            changed,
        })
    }
}

#[cfg(unix)]
impl Drop for TmuxStatusGuard {
    fn drop(&mut self) {
        use std::process::{Command, Stdio};
        if !self.changed {
            return;
        }
        let mut cmd = Command::new("tmux");
        cmd.arg("set-option");
        if self.prev_status.is_empty() {
            cmd.arg("-u");
        }
        if let Some(ref p) = self.pane {
            cmd.args(["-t", p]);
        }
        if self.prev_status.is_empty() {
            cmd.arg("status");
        } else {
            cmd.args(["status", &self.prev_status]);
        }
        let _ = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Wraps a buffered writer so `terminal.draw()` and `art.present()` can't flush mid-frame
/// inside a DEC Mode 2026 (`\x1b[?2026h` .. `\x1b[?2026l`) synchronized update block.
struct FrameWriter<W: io::Write> {
    inner: W,
    defer_flush: std::rc::Rc<std::cell::Cell<bool>>,
}

impl<W: io::Write> FrameWriter<W> {
    fn new(inner: W, defer_flush: std::rc::Rc<std::cell::Cell<bool>>) -> Self {
        Self { inner, defer_flush }
    }
}

impl<W: io::Write> io::Write for FrameWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.defer_flush.get() {
            Ok(())
        } else {
            self.inner.flush()
        }
    }
}

fn run_tui(env_max_mb: Option<u64>) -> io::Result<()> {
    use std::io::Write as _;

    #[cfg(windows)]
    let _high_res_timer = HighResTimer::acquire();

    #[cfg(unix)]
    install_signal_handlers();

    #[cfg(unix)]
    let _stderr_guard = StderrGuard::suppress();

    #[cfg(unix)]
    let _tmux_guard = TmuxStatusGuard::enter();

    enable_raw_mode()?;
    let defer_flush = std::rc::Rc::new(std::cell::Cell::new(false));
    let mut stdout = FrameWriter::new(
        io::BufWriter::with_capacity(256 * 1024, io::stdout()),
        defer_flush.clone(),
    );
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    stdout.flush()?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut app = App::new(env_max_mb);
    app.art = Art::detect(app.theme.bg);

    let mut last_size = terminal.size().unwrap_or_default();
    let mut need_clear = false;
    let mut resize_settle_at: Option<Instant> = None;
    // `ITMP_PROFILE=<file>` logs each frame's draw time in microseconds.
    let mut profile_log = env::var_os("ITMP_PROFILE")
        .and_then(|p| std::fs::File::create(p).ok())
        .map(io::BufWriter::new);

    'tui: loop {
        #[cfg(unix)]
        if QUIT_REQUESTED.load(std::sync::atomic::Ordering::Relaxed) {
            break 'tui;
        }

        app.poll_worker();
        app.tick_playback();

        if let Ok(cur_size) = terminal.size() {
            if cur_size != last_size {
                last_size = cur_size;
                need_clear = true;
                resize_settle_at = Some(Instant::now() + Duration::from_millis(180));
            }
        }
        if resize_settle_at.is_some_and(|t| Instant::now() >= t) {
            resize_settle_at = None;
            need_clear = true;
        }

        // Atomic synchronized frame write (DEC Mode 2026) into a 256 KB BufWriter:
        // defers internal ratatui/art flushes so `\x1b[?2026h` .. `\x1b[?2026l` is
        // emitted in a single flush, eliminating resize/tmux desync and tearing.
        let frame_start = Instant::now();
        defer_flush.set(true);
        let _ = terminal.backend_mut().write_all(b"\x1b[?2026h");
        let frame_res: io::Result<()> = (|| {
            if need_clear {
                need_clear = false;
                app.art.repaint();
                terminal.clear()?;
            }
            terminal.draw(|f| ui::draw(f, &mut app))?;
            app.art.present(terminal.backend_mut())?;
            Ok(())
        })();
        let _ = terminal.backend_mut().write_all(b"\x1b[?2026l");
        defer_flush.set(false);
        let flush_res = terminal.backend_mut().flush();
        frame_res?;
        flush_res?;
        if let Some(log) = profile_log.as_mut() {
            let _ = writeln!(log, "{}", frame_start.elapsed().as_micros());
            let _ = log.flush();
        }
        let last_draw = Instant::now();

        let frame_budget = if app.pb.active && !app.pb.paused {
            Duration::from_millis(16)
        } else {
            Duration::from_millis(45)
        };

        // Drain queued input events without triggering 500 fps mouse-move redraw storms.
        let mut coalesced = 0u32;
        loop {
            #[cfg(unix)]
            if QUIT_REQUESTED.load(std::sync::atomic::Ordering::Relaxed) {
                break 'tui;
            }
            let remaining = frame_budget.saturating_sub(last_draw.elapsed());
            if remaining.is_zero() || !input_poll(remaining)? {
                break;
            }
            match event::read()? {
                Event::Mouse(me) => {
                    use crossterm::event::MouseEventKind as K;
                    let is_move = matches!(me.kind, K::Moved);
                    let is_wheel = matches!(me.kind, K::ScrollUp | K::ScrollDown);
                    app.handle_mouse(me.kind, me.column, me.row);
                    // A fast wheel sends dozens of events: apply them all, then draw once.
                    coalesced += 1;
                    if !is_move && !(is_wheel && coalesced < 32 && input_poll(Duration::ZERO)?) {
                        break;
                    }
                }
                Event::Resize(_, _) => {
                    need_clear = true;
                    resize_settle_at = Some(Instant::now() + Duration::from_millis(180));
                    // Coalesce bursts of resize events during WM fullscreen animations
                    // instead of painting dozens of stale intermediate sizes.
                    if !input_poll(Duration::from_millis(8))? {
                        break;
                    }
                }
                Event::Key(key) => {
                    if key.kind != KeyEventKind::Press {
                        continue;
                    }
                    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                        break 'tui;
                    }
                    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('l') {
                        need_clear = true;
                        break;
                    }
                    if key.modifiers.contains(KeyModifiers::CONTROL)
                        && matches!(key.code, KeyCode::Char('p') | KeyCode::Char('k'))
                    {
                        if matches!(app.input_mode, InputMode::CommandPalette) {
                            app.input_mode = InputMode::Normal;
                            app.input_buf.clear();
                        } else {
                            app.open_command_palette();
                        }
                        break;
                    }
                    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('f') {
                        app.trigger_button(ButtonAction::StartLibraryFilter);
                        break;
                    }
                    if key.code == KeyCode::F(1) {
                        app.trigger_button(ButtonAction::ToggleHelp);
                        break;
                    }
                    if app.show_help {
                        if matches!(
                            key.code,
                            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('H') | KeyCode::Enter
                        ) {
                            app.show_help = false;
                        }
                        break;
                    }
                    if app.show_hyper_info
                        && matches!(key.code, KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('Y') | KeyCode::Char('?') | KeyCode::Enter)
                    {
                        app.show_hyper_info = false;
                        break;
                    }
                    // Dismiss Genius popup or Downloads dropdown cleanly on Esc
                    if key.code == KeyCode::Esc {
                        if app.genius_popup.is_some() {
                            app.genius_popup = None;
                            break;
                        }
                        if app.show_downloads_menu {
                            app.show_downloads_menu = false;
                            break;
                        }
                    }
                    if app.genius_popup.is_some() && matches!(key.code, KeyCode::Char('q') | KeyCode::Enter | KeyCode::Char('?')) {
                        app.genius_popup = None;
                        break;
                    }
                    match &app.input_mode {
                        InputMode::Search => match key.code {
                            KeyCode::Esc => {
                                app.input_buf.clear();
                                if !app.search_results.is_empty() || !app.search_albums_list.is_empty() {
                                    app.input_mode = InputMode::SearchResults;
                                } else {
                                    app.view = View::AllTracks;
                                    app.sidebar_state.select(Some(0));
                                    app.input_mode = InputMode::Normal;
                                    app.rebuild_track_list();
                                }
                            }
                            KeyCode::Enter => app.start_search(),
                            KeyCode::Backspace => {
                                app.input_buf.pop();
                            }
                            KeyCode::Char(c) => app.input_buf.push(c),
                            _ => {}
                        },
                        InputMode::SpotifyClientId => match key.code {
                            KeyCode::Esc => {
                                app.input_mode = InputMode::Normal;
                                app.input_buf.clear();
                            }
                            KeyCode::Enter => {
                                let cid = app.input_buf.trim().to_string();
                                app.input_buf.clear();
                                app.start_spotify_login(cid);
                            }
                            KeyCode::Backspace => {
                                app.input_buf.pop();
                            }
                            KeyCode::Char(c) => app.input_buf.push(c),
                            _ => {}
                        },
                        InputMode::SpotifyAddUrl => match key.code {
                            KeyCode::Esc => {
                                app.input_mode = InputMode::Normal;
                                app.input_buf.clear();
                            }
                            KeyCode::Enter => {
                                let raw = app.input_buf.trim().to_string();
                                app.input_buf.clear();
                                app.start_spotify_add_public_url(raw);
                            }
                            KeyCode::Backspace => {
                                app.input_buf.pop();
                            }
                            KeyCode::Char(c) => app.input_buf.push(c),
                            _ => {}
                        },
                        InputMode::LastFmCreds => match key.code {
                            KeyCode::Esc => {
                                app.input_mode = InputMode::Normal;
                                app.input_buf.clear();
                            }
                            KeyCode::Enter => {
                                let raw = app.input_buf.trim().to_string();
                                app.input_buf.clear();
                                app.start_lastfm_login(raw);
                            }
                            KeyCode::Backspace => {
                                app.input_buf.pop();
                            }
                            KeyCode::Char(c) => app.input_buf.push(c),
                            _ => {}
                        },
                        InputMode::ListenBrainzToken => match key.code {
                            KeyCode::Esc => {
                                app.input_mode = InputMode::Normal;
                                app.input_buf.clear();
                            }
                            KeyCode::Enter => {
                                let raw = app.input_buf.trim().to_string();
                                app.input_buf.clear();
                                app.start_listenbrainz_login(raw);
                            }
                            KeyCode::Backspace => {
                                app.input_buf.pop();
                            }
                            KeyCode::Char(c) => app.input_buf.push(c),
                            _ => {}
                        },
                        InputMode::Import => match key.code {
                            KeyCode::Esc => {
                                app.input_mode = InputMode::Normal;
                                app.input_buf.clear();
                            }
                            KeyCode::Enter => {
                                let raw = app.input_buf.trim().to_string();
                                app.input_buf.clear();
                                app.start_smart_import(raw);
                            }
                            KeyCode::Backspace => {
                                app.input_buf.pop();
                            }
                            KeyCode::Char(c) => app.input_buf.push(c),
                            _ => {}
                        },
                        InputMode::NewPlaylist => match key.code {
                            KeyCode::Esc => {
                                app.input_mode = InputMode::Normal;
                                app.input_buf.clear();
                            }
                            KeyCode::Enter => {
                                let name = app.input_buf.trim().to_string();
                                app.input_buf.clear();
                                app.input_mode = InputMode::Normal;
                                if !name.is_empty() {
                                    app.edit(|lib| {
                                        lib.playlists.push(Playlist {
                                            name: name.clone(),
                                            tracks: Vec::new(),
                                        })
                                    });
                                    app.status = format!("Created playlist '{name}'");
                                }
                            }
                            KeyCode::Backspace => {
                                app.input_buf.pop();
                            }
                            KeyCode::Char(c) => app.input_buf.push(c),
                            _ => {}
                        },
                        InputMode::SearchResults => match key.code {
                            KeyCode::Esc | KeyCode::Char('q') => {
                                app.view = View::AllTracks;
                                app.sidebar_state.select(Some(0));
                                app.input_mode = InputMode::Normal;
                                app.rebuild_track_list();
                                app.set_notice("Returned to All Tracks");
                            }
                            KeyCode::Char('/') | KeyCode::Char('s') => {
                                app.trigger_button(ButtonAction::SearchBtn);
                            }
                            KeyCode::Char(',') => app.open_settings_view(),
                            KeyCode::Char(' ') => app.trigger_button(ButtonAction::PlayPause),
                            KeyCode::Char(c) if tune_key(c).is_some() => {
                                app.trigger_button(tune_key(c).unwrap());
                            }
                            KeyCode::Char('A') => app.open_selected_or_playing_artist(),
                            KeyCode::Char('R') if !app.last_search_query.is_empty() => {
                                let q = app.last_search_query.clone();
                                app.run_search(q, true);
                            }
                            KeyCode::Char('1') => app.trigger_button(ButtonAction::SearchTab(SearchTab::Songs)),
                            KeyCode::Char('2') => app.trigger_button(ButtonAction::SearchTab(SearchTab::AllReleases)),
                            KeyCode::Char('3') => app.trigger_button(ButtonAction::SearchTab(SearchTab::Albums)),
                            KeyCode::Char('4') => app.trigger_button(ButtonAction::SearchTab(SearchTab::Eps)),
                            KeyCode::Char('5') => app.trigger_button(ButtonAction::SearchTab(SearchTab::Singles)),
                            KeyCode::Down | KeyCode::Char('j') => app.move_cursor(1),
                            KeyCode::Up | KeyCode::Char('k') => app.move_cursor(-1),
                            KeyCode::Enter => {
                                if app.search_tab == SearchTab::Songs {
                                    app.start_download_search_result(true);
                                } else {
                                    let albums = app.filtered_search_albums();
                                    if let Some(i) = app.search_album_state.selected() {
                                        if let Some(al) = albums.get(i) {
                                            app.open_album_by_id(al.id, &al.title);
                                        }
                                    }
                                }
                            }
                            KeyCode::Char('d') => {
                                if app.search_tab == SearchTab::Songs {
                                    app.start_download_search_result(false);
                                }
                            }
                            _ => {}
                        },
                        InputMode::AddToPlaylist(fname) => {
                            let fname = fname.clone();
                            match key.code {
                                KeyCode::Esc | KeyCode::Char('q') => {
                                    app.input_mode = InputMode::Normal;
                                }
                                KeyCode::Down | KeyCode::Char('j') => app.move_cursor(1),
                                KeyCode::Up | KeyCode::Char('k') => app.move_cursor(-1),
                                KeyCode::Enter => {
                                    if let Some(idx) = app.playlist_pick_state.selected() {
                                        if let Some(pl) = app.lib.playlists.get(idx) {
                                            let pl_name = pl.name.clone();
                                            app.edit(|lib| add_track_to_playlist(lib, &pl_name, &fname));
                                            app.status = format!("Added to playlist '{pl_name}'");
                                        }
                                    }
                                    app.input_mode = InputMode::Normal;
                                }
                                _ => {}
                            }
                        }
                        InputMode::LibraryFilter => match key.code {
                            KeyCode::Esc => {
                                app.library_filter.clear();
                                app.input_mode = InputMode::Normal;
                                app.rebuild_track_list();
                            }
                            KeyCode::Enter => {
                                app.input_mode = InputMode::Normal;
                                if let Some(fname) = app.selected_track() {
                                    app.play_filename(&fname, true);
                                }
                            }
                            KeyCode::Down => app.move_cursor(1),
                            KeyCode::Up => app.move_cursor(-1),
                            KeyCode::Backspace => {
                                app.library_filter.pop();
                                app.rebuild_track_list();
                            }
                            KeyCode::Char(c) => {
                                app.library_filter.push(c);
                                app.rebuild_track_list();
                            }
                            _ => {}
                        },
                        InputMode::CommandPalette => match key.code {
                            KeyCode::Esc => {
                                app.input_buf.clear();
                                app.input_mode = InputMode::Normal;
                            }
                            KeyCode::Down | KeyCode::Tab => {
                                let len = app.palette_entries().len();
                                if len > 0 {
                                    let cur = app.palette_state.selected().unwrap_or(0);
                                    app.palette_state.select(Some((cur + 1) % len));
                                }
                            }
                            KeyCode::Up | KeyCode::BackTab => {
                                let len = app.palette_entries().len();
                                if len > 0 {
                                    let cur = app.palette_state.selected().unwrap_or(0);
                                    app.palette_state.select(Some((cur + len - 1) % len));
                                }
                            }
                            KeyCode::Enter => {
                                let entries = app.palette_entries();
                                let sel = app
                                    .palette_state
                                    .selected()
                                    .unwrap_or(0)
                                    .min(entries.len().saturating_sub(1));
                                let chosen = entries.get(sel).map(|(_, _, act)| *act);
                                app.input_buf.clear();
                                app.input_mode = InputMode::Normal;
                                if let Some(act) = chosen {
                                    app.trigger_button(act);
                                }
                            }
                            KeyCode::Backspace => {
                                app.input_buf.pop();
                                app.palette_state.select(Some(0));
                            }
                            KeyCode::Char(c) => {
                                app.input_buf.push(c);
                                app.palette_state.select(Some(0));
                            }
                            _ => {}
                        },
                        InputMode::Normal => match key.code {
                            KeyCode::Char('q') => break 'tui,
                            KeyCode::Char(':') => app.open_command_palette(),
                            KeyCode::Char('F') => app.trigger_button(ButtonAction::StartLibraryFilter),
                            KeyCode::Char('M') => app.trigger_button(ButtonAction::ToggleMute),
                            KeyCode::Char('T') => app.trigger_button(ButtonAction::CycleSleepTimer),
                            KeyCode::Char('g') => app.trigger_button(ButtonAction::StepAbLoop),
                            KeyCode::Char('G') => app.trigger_button(ButtonAction::ClearAbLoop),
                            KeyCode::Char('J') => app.trigger_button(ButtonAction::JumpToPlaying),
                            KeyCode::Char('H') if !matches!(app.view, View::Cinema) => {
                                app.trigger_button(ButtonAction::ToggleHelp);
                            }
                            KeyCode::Char('I') => app.trigger_button(ButtonAction::OpenStats),
                            KeyCode::Char('o') if matches!(app.view, View::Stats) => {
                                app.trigger_button(ButtonAction::ToggleStatsSort);
                            }
                            KeyCode::Char('w') if matches!(app.view, View::Stats) => {
                                app.trigger_button(ButtonAction::CycleStatsRange);
                            }
                            KeyCode::Char('1') if app.queue_is_focused() => {
                                app.trigger_button(ButtonAction::QueueTab(QueueTab::Queue));
                            }
                            KeyCode::Char('2') if app.queue_is_focused() => {
                                app.trigger_button(ButtonAction::QueueTab(QueueTab::RecentlyPlayed));
                            }
                            KeyCode::Char('1') if matches!(app.view, View::Stats) => {
                                app.trigger_button(ButtonAction::StatsTab(StatsTab::Overview));
                            }
                            KeyCode::Char('2') if matches!(app.view, View::Stats) => {
                                app.trigger_button(ButtonAction::StatsTab(StatsTab::Artists));
                            }
                            KeyCode::Char('3') if matches!(app.view, View::Stats) => {
                                app.trigger_button(ButtonAction::StatsTab(StatsTab::Tracks));
                            }
                            KeyCode::Char('4') if matches!(app.view, View::Stats) => {
                                app.trigger_button(ButtonAction::StatsTab(StatsTab::Albums));
                            }
                            KeyCode::Char('5') if matches!(app.view, View::Stats) => {
                                app.trigger_button(ButtonAction::StatsTab(StatsTab::History));
                            }
                            KeyCode::Char('o') if !matches!(app.view, View::Settings) => {
                                app.trigger_button(ButtonAction::CycleSort);
                            }
                            KeyCode::Char('W') => {
                                if let Some(fname) = app.selected_track() {
                                    app.queue_play_next_file(&fname);
                                }
                            }
                            KeyCode::Char('C') if app.queue_is_focused() => {
                                app.trigger_button(ButtonAction::ClearQueue);
                            }
                            KeyCode::Char('U') => {
                                app.trigger_button(ButtonAction::ToggleQueuePane);
                            }
                            KeyCode::Tab => {
                                let has_qpane = app.show_queue_pane && !matches!(app.view, View::Queue);
                                app.focus = match app.focus {
                                    Focus::Sidebar => Focus::Main,
                                    Focus::Main => {
                                        if has_qpane {
                                            Focus::QueuePane
                                        } else {
                                            Focus::Sidebar
                                        }
                                    }
                                    Focus::QueuePane => Focus::Sidebar,
                                };
                            }
                            KeyCode::Down if key.modifiers.contains(KeyModifiers::SHIFT) && app.queue_is_focused() => {
                                app.reorder_queue_selected(1);
                            }
                            KeyCode::Up if key.modifiers.contains(KeyModifiers::SHIFT) && app.queue_is_focused() => {
                                app.reorder_queue_selected(-1);
                            }
                            KeyCode::Down | KeyCode::Char('j') => {
                                if matches!(app.view, View::Visualizer) && app.focus == Focus::Main {
                                    let b = app.eq_band;
                                    app.change_eq(|eq| eq.step_band(b, -1.0));
                                } else {
                                    app.move_cursor(1);
                                }
                            }
                            KeyCode::Up | KeyCode::Char('k') => {
                                if matches!(app.view, View::Visualizer) && app.focus == Focus::Main {
                                    let b = app.eq_band;
                                    app.change_eq(|eq| eq.step_band(b, 1.0));
                                } else {
                                    app.move_cursor(-1);
                                }
                            }
                            KeyCode::PageUp => {
                                if app.queue_is_focused() {
                                    app.queue_scroll = app.queue_scroll.saturating_sub(8);
                                } else {
                                    app.scroll_lyrics(-3);
                                }
                            }
                            KeyCode::PageDown => {
                                if app.queue_is_focused() {
                                    app.queue_scroll = app.queue_scroll.saturating_add(8);
                                } else {
                                    app.scroll_lyrics(3);
                                }
                            }
                            KeyCode::Right => {
                                if matches!(app.view, View::Visualizer) && app.focus == Focus::Main {
                                    app.eq_band = (app.eq_band + 1) % eq::BANDS;
                                } else if key.modifiers.contains(KeyModifiers::SHIFT) {
                                    app.player.seek_rel(15.0);
                                } else {
                                    app.player.seek_rel(5.0);
                                }
                            }
                            KeyCode::Left => {
                                if matches!(app.view, View::Visualizer) && app.focus == Focus::Main {
                                    app.eq_band = (app.eq_band + eq::BANDS - 1) % eq::BANDS;
                                } else if key.modifiers.contains(KeyModifiers::SHIFT) {
                                    app.player.seek_rel(-15.0);
                                } else {
                                    app.player.seek_rel(-5.0);
                                }
                            }
                            KeyCode::Char(' ') => app.trigger_button(ButtonAction::PlayPause),
                            KeyCode::Char(c) if tune_key(c).is_some() => {
                                app.trigger_button(tune_key(c).unwrap());
                            }
                            KeyCode::Char('V') | KeyCode::Char('E') => {
                                app.trigger_button(ButtonAction::OpenVisualizer);
                            }
                            KeyCode::Char('K') => {
                                app.trigger_button(ButtonAction::OpenCinema);
                            }
                            KeyCode::Char('c') if matches!(app.view, View::Cinema) => {
                                app.trigger_button(ButtonAction::CycleCinemaStyle);
                            }
                            KeyCode::Char('h') if matches!(app.view, View::Cinema) => {
                                app.trigger_button(ButtonAction::ToggleCinemaHud);
                            }
                            KeyCode::Char('i') if matches!(app.view, View::Cinema) => {
                                app.trigger_button(ButtonAction::ToggleEditBackdrops);
                            }
                            KeyCode::Char('y') if matches!(app.view, View::Cinema) => {
                                app.trigger_button(ButtonAction::HyperAnalyze);
                            }
                            KeyCode::Char('Y') if matches!(app.view, View::Cinema) => {
                                app.trigger_button(ButtonAction::ToggleHyperInfo);
                            }
                            KeyCode::Char('v') if !matches!(app.view, View::Settings) => {
                                app.trigger_button(ButtonAction::CycleVizMode);
                            }
                            KeyCode::Char('m') if matches!(app.view, View::Visualizer) => {
                                app.trigger_button(ButtonAction::CycleVizMode);
                            }
                            KeyCode::Char('e') if matches!(app.view, View::Visualizer) => {
                                app.trigger_button(ButtonAction::ToggleEq);
                            }
                            KeyCode::Char('p') if matches!(app.view, View::Visualizer) => {
                                app.change_eq(|eq| {
                                    eq.next_preset();
                                });
                            }
                            KeyCode::Char('x') if matches!(app.view, View::Visualizer) => {
                                app.trigger_button(ButtonAction::EqReset);
                            }
                            KeyCode::Char('d') if matches!(app.view, View::Visualizer) => {
                                app.trigger_button(ButtonAction::CycleReverb);
                            }
                            KeyCode::Char('8') if matches!(app.view, View::Visualizer) => {
                                app.trigger_button(ButtonAction::Toggle8D);
                            }
                            KeyCode::Char('w') if matches!(app.view, View::Visualizer) => {
                                app.trigger_button(ButtonAction::CycleStereo);
                            }
                            KeyCode::Char('f') if matches!(app.view, View::Visualizer) => {
                                app.trigger_button(ButtonAction::CycleToneFilter);
                            }
                            KeyCode::Char('c') if matches!(app.view, View::Visualizer) => {
                                app.trigger_button(ButtonAction::ToggleVocalCut);
                            }
                            KeyCode::Char('u') if matches!(app.view, View::Visualizer) => {
                                app.trigger_button(ButtonAction::ToggleNormalize);
                            }
                            KeyCode::Char('n') => app.trigger_button(ButtonAction::Next),
                            KeyCode::Char('b') => app.trigger_button(ButtonAction::Prev),
                            KeyCode::Char('+') | KeyCode::Char('=') => app.trigger_button(ButtonAction::VolUp),
                            KeyCode::Char('-') | KeyCode::Char('_') => app.trigger_button(ButtonAction::VolDown),
                            KeyCode::Char('z') => app.trigger_button(ButtonAction::Shuffle),
                            KeyCode::Char('r') => app.trigger_button(ButtonAction::Repeat),
                            KeyCode::Char('L') => app.trigger_button(ButtonAction::ToggleLyrics),
                            KeyCode::Char('S') => app.resync_lyrics(),
                            KeyCode::Char('[') => app.adjust_lrc_offset(Some(-50)),
                            KeyCode::Char(']') => app.adjust_lrc_offset(Some(50)),
                            KeyCode::Char('\\') => app.adjust_lrc_offset(None),
                            KeyCode::Char(',') => app.open_settings_view(),
                            KeyCode::Char('D') => app.trigger_button(ButtonAction::ToggleDownloads),
                            KeyCode::Char('?') => {
                                let pos = app.lyric_position();
                                if let Some(idx) = app.lrc_lines.iter().rposition(|l| l.time_sec <= pos) {
                                    app.open_genius_for_lyric(idx);
                                }
                            }
                            KeyCode::Char('i') => app.trigger_button(ButtonAction::Import),
                            KeyCode::Char('/') | KeyCode::Char('s') => app.trigger_button(ButtonAction::SearchBtn),
                            KeyCode::Char('l') => app.trigger_button(ButtonAction::Like),
                            KeyCode::Char('A') => app.open_selected_or_playing_artist(),
                            KeyCode::Char('f') if matches!(app.view, View::Artist) => {
                                app.toggle_like_current_artist();
                            }
                            KeyCode::Char('a') if matches!(app.view, View::Artist) => {
                                app.start_artist_import_all();
                            }
                            KeyCode::Char('a') if matches!(app.view, View::Album) => {
                                app.start_album_import_all();
                            }
                            KeyCode::Char('1') if matches!(app.view, View::Artist) => {
                                app.trigger_button(ButtonAction::ArtistTab(ArtistTab::TopTracks));
                            }
                            KeyCode::Char('2') if matches!(app.view, View::Artist) => {
                                app.trigger_button(ButtonAction::ArtistTab(ArtistTab::All));
                            }
                            KeyCode::Char('3') if matches!(app.view, View::Artist) => {
                                app.trigger_button(ButtonAction::ArtistTab(ArtistTab::Albums));
                            }
                            KeyCode::Char('4') if matches!(app.view, View::Artist) => {
                                app.trigger_button(ButtonAction::ArtistTab(ArtistTab::Eps));
                            }
                            KeyCode::Char('5') if matches!(app.view, View::Artist) => {
                                app.trigger_button(ButtonAction::ArtistTab(ArtistTab::Singles));
                            }
                            KeyCode::Char('1') if matches!(app.view, View::Search) => {
                                app.trigger_button(ButtonAction::SearchTab(SearchTab::Songs));
                            }
                            KeyCode::Char('2') if matches!(app.view, View::Search) => {
                                app.trigger_button(ButtonAction::SearchTab(SearchTab::AllReleases));
                            }
                            KeyCode::Char('3') if matches!(app.view, View::Search) => {
                                app.trigger_button(ButtonAction::SearchTab(SearchTab::Albums));
                            }
                            KeyCode::Char('4') if matches!(app.view, View::Search) => {
                                app.trigger_button(ButtonAction::SearchTab(SearchTab::Eps));
                            }
                            KeyCode::Char('5') if matches!(app.view, View::Search) => {
                                app.trigger_button(ButtonAction::SearchTab(SearchTab::Singles));
                            }
                            KeyCode::Char('1') if matches!(app.view, View::Settings) => {
                                app.trigger_button(ButtonAction::SettingsTab(SettingsTab::General));
                            }
                            KeyCode::Char('2') if matches!(app.view, View::Settings) => {
                                app.trigger_button(ButtonAction::SettingsTab(SettingsTab::Effects));
                            }
                            KeyCode::Char('x') if matches!(app.view, View::Settings) && app.settings_tab == SettingsTab::General => {
                                app.trigger_button(ButtonAction::ToggleCensor);
                            }
                            KeyCode::Char('f') if matches!(app.view, View::Settings) => {
                                // Longer by a second; wraps from 12 s back to off.
                                let d = if app.crossfade_secs() >= crate::xfade::MAX_SECS { -(crate::xfade::MAX_SECS as i8) } else { 1 };
                                app.trigger_button(ButtonAction::CrossfadeStep(d));
                            }
                            KeyCode::Char(c @ ('e' | 'w')) if matches!(app.view, View::Settings) => {
                                // Longer by 100 ms; wraps from the maximum back to instant.
                                let eq = c == 'e';
                                let cur = if eq { app.eq_fade_ms() } else { app.fx_fade_ms() };
                                let d = if cur >= MAX_FADE_MS { -((MAX_FADE_MS / FADE_STEP_MS) as i8) } else { 1 };
                                app.trigger_button(if eq { ButtonAction::EqFadeStep(d) } else { ButtonAction::FxFadeStep(d) });
                            }
                            KeyCode::Char('v') if matches!(app.view, View::Settings) && app.settings_tab == SettingsTab::General => {
                                app.trigger_button(ButtonAction::CensorStyle);
                            }
                            KeyCode::Char('v') if matches!(app.view, View::Settings) && app.settings_tab == SettingsTab::Effects => {
                                app.trigger_button(ButtonAction::CycleVizMode);
                            }
                            KeyCode::Char('p') if matches!(app.view, View::Settings) => {
                                app.trigger_button(ButtonAction::SpotifyAddUrl);
                            }
                            KeyCode::Char('c') if matches!(app.view, View::Settings) && !app.spotify.is_logged_in() => {
                                app.trigger_button(ButtonAction::SpotifyLoginPrompt);
                            }
                            KeyCode::Char('o') if matches!(app.view, View::Settings) => {
                                app.trigger_button(ButtonAction::SpotifyDashboard);
                            }
                            KeyCode::Char('R') if matches!(app.view, View::Artist) => {
                                if let Some(prof) = app.artist_profile.clone() {
                                    app.open_artist_profile_inner(
                                        &prof.name,
                                        prof.spotify_id.as_deref(),
                                        true,
                                    );
                                }
                            }
                            KeyCode::Char('R') if matches!(app.view, View::Album) => {
                                if let Some(det) = app.album_detail.clone() {
                                    app.open_album_by_id_inner(det.id, &det.title, true);
                                }
                            }
                            KeyCode::Char('R')
                                if matches!(app.view, View::Search) && !app.last_search_query.is_empty() =>
                            {
                                let q = app.last_search_query.clone();
                                app.run_search(q, true);
                            }
                            KeyCode::Char('R')
                                if matches!(app.view, View::Settings)
                                    && (app.spotify.is_logged_in() || app.spotify_open_col.is_some()) =>
                            {
                                app.trigger_button(ButtonAction::SpotifyRefresh);
                            }
                            KeyCode::Char('X') if matches!(app.view, View::Settings) && app.spotify.is_logged_in() => {
                                app.trigger_button(ButtonAction::SpotifyLogout);
                            }
                            KeyCode::Char('a')
                                if matches!(app.view, View::Settings) && app.spotify_open_col.is_some() =>
                            {
                                app.start_spotify_import_all();
                            }
                            KeyCode::Esc | KeyCode::Backspace => {
                                if app.focus == Focus::QueuePane {
                                    app.trigger_button(ButtonAction::CloseQueuePane);
                                } else if !app.library_filter.is_empty()
                                    && matches!(
                                        app.view,
                                        View::AllTracks | View::Liked | View::Queue | View::Playlist(_)
                                    )
                                {
                                    app.trigger_button(ButtonAction::ClearLibraryFilter);
                                } else if matches!(app.view, View::Album) {
                                    app.trigger_button(ButtonAction::AlbumBack);
                                } else if matches!(app.view, View::Settings) && app.spotify_open_col.is_some() {
                                    app.spotify_open_col = None;
                                    app.spotify_tracks.clear();
                                    app.status = "Back to Settings.".into();
                                } else if matches!(
                                    app.view,
                                    View::Stats
                                        | View::Artist
                                        | View::Visualizer
                                        | View::Cinema
                                        | View::Settings
                                ) {
                                    app.trigger_button(ButtonAction::Home);
                                }
                            }
                            KeyCode::Enter => {
                                if app.focus == Focus::Sidebar {
                                    if let Some(idx) = app.sidebar_state.selected() {
                                        app.activate_sidebar_index(idx);
                                        app.focus = Focus::Main;
                                    }
                                } else if app.queue_is_focused() {
                                    if let Some(sel) = app.queue_selected {
                                        let targets = app.queue_selectable_targets();
                                        if let Some(target) = targets.get(sel).cloned() {
                                            app.activate_queue_target(target);
                                        }
                                    }
                                } else if matches!(app.view, View::Stats) {
                                    app.activate_stats_selection();
                                } else if matches!(app.view, View::Artist) {
                                    if app.artist_tab == ArtistTab::TopTracks {
                                        if let Some(i) = app.artist_track_state.selected() {
                                            app.start_artist_download_track(i, true);
                                        }
                                    } else {
                                        let albums = app.filtered_artist_albums();
                                        if let Some(i) = app.artist_album_state.selected() {
                                            if let Some(al) = albums.get(i) {
                                                app.open_album_by_id(al.id, &al.title);
                                            }
                                        }
                                    }
                                } else if matches!(app.view, View::Album) {
                                    if let Some(i) = app.album_track_state.selected() {
                                        app.start_album_download_track(i, true);
                                    }
                                } else if matches!(app.view, View::Search) {
                                    if app.search_tab == SearchTab::Songs {
                                        app.start_download_search_result(true);
                                    } else {
                                        let albums = app.filtered_search_albums();
                                        if let Some(i) = app.search_album_state.selected() {
                                            if let Some(al) = albums.get(i) {
                                                app.open_album_by_id(al.id, &al.title);
                                            }
                                        }
                                    }
                                } else if matches!(app.view, View::Settings) {
                                    if app.settings_tab == SettingsTab::Effects {
                                        if let Some(i) = app.effects_state.selected() {
                                            if let Some(&id) = effects::EffectId::ALL.get(i) {
                                                app.toggle_effect(id);
                                            }
                                        }
                                    } else if app.spotify_open_col.is_some() {
                                        if let Some(i) = app.spotify_track_state.selected() {
                                            app.start_spotify_download_track(i, true);
                                        }
                                    } else if let Some(i) = app.spotify_col_state.selected() {
                                        app.start_spotify_open_collection(i);
                                    } else {
                                        app.trigger_button(ButtonAction::SpotifyAddUrl);
                                    }
                                } else if let Some(fname) = app.selected_track() {
                                    app.play_filename(&fname, true);
                                }
                            }
                            KeyCode::Char('Q') => {
                                if let Some(fname) = app.selected_track() {
                                    app.queue.push_back(fname.clone());
                                    let t = app
                                        .lib
                                        .entries
                                        .get(&fname)
                                        .map(|e| e.title.clone())
                                        .unwrap_or(fname);
                                    if matches!(app.view, View::Queue) {
                                        app.rebuild_track_list();
                                    }
                                    app.set_notice(format!("Added to queue: {t}"));
                                }
                            }
                            KeyCode::Char('N') => {
                                app.input_buf.clear();
                                app.input_mode = InputMode::NewPlaylist;
                            }
                            KeyCode::Char('P') => {
                                if let Some(fname) = app.selected_track() {
                                    if app.lib.playlists.is_empty() {
                                        app.status = "No playlists yet - press N to create one".into();
                                    } else {
                                        app.playlist_pick_state.select(Some(0));
                                        app.input_mode = InputMode::AddToPlaylist(fname);
                                    }
                                }
                            }
                            KeyCode::Delete if app.queue_is_focused() => {
                                if let Some(sel) = app.queue_selected {
                                    let targets = app.queue_selectable_targets();
                                    if let Some(target) = targets.get(sel).cloned() {
                                        app.remove_queue_target(&target);
                                    }
                                }
                            }
                            KeyCode::Char('d') => {
                                if app.queue_is_focused() {
                                    if let Some(sel) = app.queue_selected {
                                        let targets = app.queue_selectable_targets();
                                        if let Some(target) = targets.get(sel).cloned() {
                                            app.remove_queue_target(&target);
                                        }
                                    }
                                } else if matches!(app.view, View::Artist) {
                                    if app.artist_tab == ArtistTab::TopTracks {
                                        if let Some(i) = app.artist_track_state.selected() {
                                            app.start_artist_download_track(i, false);
                                        }
                                    }
                                } else if matches!(app.view, View::Album) {
                                    if let Some(i) = app.album_track_state.selected() {
                                        app.start_album_download_track(i, false);
                                    }
                                } else if matches!(app.view, View::Settings) {
                                    if app.settings_tab == SettingsTab::Effects {
                                        // No-op on `d` in Effects tab
                                    } else if app.spotify_open_col.is_some() {
                                        if let Some(i) = app.spotify_track_state.selected() {
                                            app.start_spotify_download_track(i, false);
                                        }
                                    } else if let Some(i) = app.spotify_col_state.selected() {
                                        if let Some(SpotifyCollection {
                                            kind: SpotifyCollectionKind::PublicUrl { url },
                                            name,
                                            ..
                                        }) = app.spotify_cols.get(i).cloned()
                                        {
                                            app.spotify.saved_links.retain(|l| l.url != url);
                                            let _ = save_spotify_session(&app.spotify);
                                            app.spotify_cols.remove(i);
                                            if app.spotify_cols.is_empty() {
                                                app.spotify_col_state.select(None);
                                            } else {
                                                app.spotify_col_state.select(Some(i.min(app.spotify_cols.len() - 1)));
                                            }
                                            app.status = format!("Unlinked Spotify playlist '{name}'");
                                        }
                                    }
                                } else if let View::Playlist(idx) = app.view {
                                    if let Some(sel) = app.track_state.selected() {
                                        let removed = app.edit(|lib| match lib.playlists.get_mut(idx) {
                                            Some(pl) if sel < pl.tracks.len() => {
                                                pl.tracks.remove(sel);
                                                true
                                            }
                                            _ => false,
                                        });
                                        if removed {
                                            app.rebuild_track_list();
                                            app.set_notice("Removed from playlist");
                                        }
                                    }
                                } else if let Some(fname) = app.selected_track() {
                                    app.delete_track_by_filename(&fname);
                                }
                            }
                            KeyCode::Char('c') => app.trigger_button(ButtonAction::PruneCache),
                            _ => {}
                        },
                    }
                    // Held arrow keys: apply the whole burst, then draw once.
                    let nav = matches!(
                        key.code,
                        KeyCode::Up | KeyCode::Down | KeyCode::Char('j') | KeyCode::Char('k') | KeyCode::PageUp | KeyCode::PageDown
                    );
                    coalesced += 1;
                    if !(nav && coalesced < 32 && input_poll(Duration::ZERO)?) {
                        break;
                    }
                }
                _ => {}
            }
        }
    }

    app.flush_listening_session(true);
    app.player.stop();
    defer_flush.set(false);
    let _ = terminal.backend_mut().write_all(b"\x1b[?2026l");
    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    )?;
    terminal.show_cursor()?;
    let _ = terminal.backend_mut().flush();
    Ok(())
}

fn main() {
    suppress_gpu_overlays();
    let args: Vec<String> = env::args().skip(1).collect();
    let env_max_mb: Option<u64> = env::var("ITMP_CACHE_MB").ok().and_then(|v| v.parse().ok());
    let dir = audio_dir();

    if args.is_empty() {
        if let Err(e) = run_tui(env_max_mb) {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
        return;
    }

    let max_mb = env_max_mb
        .or_else(|| load_and_sync_library(&dir).max_cache_mb)
        .unwrap_or(DEFAULT_MAX_MB);
    let max_bytes = max_mb * 1_048_576;

    if args[0] == "hyper-analyze" {
        let lib = load_and_sync_library(&dir);
        let query = args[1..].join(" ").to_lowercase();
        let mut files: Vec<String> = lib
            .entries
            .iter()
            .filter(|(f, e)| {
                query.is_empty()
                    || query == "all"
                    || f.to_lowercase().contains(&query)
                    || e.title.to_lowercase().contains(&query)
            })
            .map(|(f, _)| f.clone())
            .collect();
        files.sort();
        if files.is_empty() {
            eprintln!("No songs match \"{query}\". Usage: itmp hyper-analyze <song name | all>");
            std::process::exit(1);
        }
        if query.is_empty() && files.len() > 1 {
            eprintln!("Usage: itmp hyper-analyze <song name | all>");
            std::process::exit(1);
        }
        for f in files {
            let lines = load_lrc(&dir, &f, None);
            if lines.is_empty() {
                println!("· {f}: skipped (no synced lyrics)");
                continue;
            }
            print!("⚡ {f}: analyzing… ");
            let _ = std::io::Write::flush(&mut std::io::stdout());
            match hyper::analyze(&dir.join(&f), &lines) {
                Ok(plan) => {
                    let _ = hyper::save(&dir, &f, &plan, &lines);
                    println!("done");
                    for line in &plan.summary {
                        println!("    {line}");
                    }
                }
                Err(e) => println!("failed: {e}"),
            }
        }
        return;
    }

    if args[0] == "gpu-info" {
        match cinema_gpu::CinemaGpu::init_detailed() {
            Ok(g) => println!("Cinema renders on the GPU: {}", g.short_label()),
            Err(e) => {
                eprintln!("Cinema can't use the GPU: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    match args[0].as_str() {
        "setup-sync" => {
            if let Err(e) = sync::setup() {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
            println!("Lyric sync is ready. The speech model downloads on first use (~460 MB).");
        }
        "setup-surround" => {
            println!("Installing AI 5.1 Surround encoder (Meta HTDemucs 6-stem + PyTorch + AC-3)...");
            if let Err(e) = surround::setup() {
                eprintln!("error: {e}");
                std::process::exit(1);
            }
            println!("AI 5.1 Surround (Dolby Digital AC-3) is ready!");
        }
        "surround" => {
            if !surround::available() {
                eprintln!("Run `itmp setup-surround` first.");
                std::process::exit(1);
            }
            if let Some(first) = args.get(1) {
                let p = expand_local_path(first);
                if p.is_file() {
                    let out = args
                        .get(2)
                        .map(|s| expand_local_path(s))
                        .unwrap_or_else(|| {
                            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("track");
                            p.with_file_name(format!("{stem}.51.ac3"))
                        });
                    println!("Encoding '{}' -> '{}' (AI 5.1 Dolby Digital AC-3)...", p.display(), out.display());
                    match surround::encode_file(&p, &out) {
                        Ok(info) => println!(
                            "Done! {} ({}, {:.1}s, {})",
                            out.display(),
                            info.device,
                            info.elapsed_sec,
                            info.bitrate
                        ),
                        Err(e) => {
                            eprintln!("error: {e}");
                            std::process::exit(1);
                        }
                    }
                    return;
                }
            }
            let lib = load_and_sync_library(&dir);
            let mut todo: Vec<String> = lib
                .entries
                .keys()
                .filter(|f| surround::needs_encode(&dir, f))
                .cloned()
                .collect();
            todo.sort();
            if todo.is_empty() {
                println!("All cached songs already have 5.1 AC-3 surround mixes.");
            } else if let Err(e) = surround::encode_batch(&dir, &todo) {
                eprintln!("error: {e}");
                std::process::exit(1);
            } else {
                println!("Encoded {} song(s) to Dolby Digital 5.1 AC-3.", todo.len());
            }
        }
        "sync" => {
            if !sync::available() {
                eprintln!("Run `itmp setup-sync` first.");
                std::process::exit(1);
            }
            let lib = load_and_sync_library(&dir);
            let mut todo: Vec<String> = lib
                .entries
                .keys()
                .filter(|f| sync::needs_alignment(&dir, f))
                .cloned()
                .collect();
            todo.sort();
            if todo.is_empty() {
                println!("All lyrics are already synced.");
            } else if let Err(e) = sync::align_batch(&dir, &todo) {
                eprintln!("error: {e}");
                std::process::exit(1);
            } else {
                println!("All lyrics are synced.");
            }
        }
        "repair" => {
            println!("Fixed {} names and covers.", repair::repair_library(&dir));
        }
        "import" => {
            let raw = args[1..].join(" ");
            if raw.is_empty() {
                eprintln!("Usage: itmp import <spotify-url | music-url | local-file-or-folder | export.csv>");
                std::process::exit(1);
            }
            if expand_local_path(&raw).exists() {
                let p = expand_local_path(&raw);
                if let Some(bundle) = parse_spotify_export_file(&p) {
                    println!(
                        "Importing '{}' ({} tracks)...",
                        bundle.collection_name,
                        bundle.tracks.len()
                    );
                    for (i, tr) in bundle.tracks.iter().enumerate() {
                        print!(
                            "[{}/{}] {} - {} ... ",
                            i + 1,
                            bundle.tracks.len(),
                            tr.artist,
                            tr.title
                        );
                        match download_and_cache_track(
                            &dir,
                            "audiosearch:",
                            &tr.title,
                            &tr.artist,
                            &tr.album,
                            None,
                            tr.duration_sec,
                            Some(&bundle.collection_name),
                            max_bytes,
                        ) {
                            Ok((_, msg)) => println!("{msg}"),
                            Err(e) => println!("FAIL ({e})"),
                        }
                    }
                } else {
                    match import_local_music(&dir, &raw, max_bytes) {
                        Ok(m) => println!("{m}"),
                        Err(e) => {
                            eprintln!("error: {e}");
                            std::process::exit(1);
                        }
                    }
                }
            } else if raw.contains("open.spotify.com/") || raw.starts_with("spotify:") {
                match fetch_spotify_metadata(&raw) {
                    Ok(bundle) => {
                        println!(
                            "Importing {} '{}' ({} tracks)...",
                            bundle.kind,
                            bundle.collection_name,
                            bundle.tracks.len()
                        );
                        let pl = if bundle.kind == "track" {
                            None
                        } else {
                            Some(bundle.collection_name.as_str())
                        };
                        for (i, tr) in bundle.tracks.iter().enumerate() {
                            print!(
                                "[{}/{}] {} - {} ... ",
                                i + 1,
                                bundle.tracks.len(),
                                tr.artist,
                                tr.title
                            );
                            match download_and_cache_track(
                                &dir,
                                "audiosearch:",
                                &tr.title,
                                &tr.artist,
                                &tr.album,
                                tr.cover_url.as_deref().or(bundle.cover_url.as_deref()),
                                tr.duration_sec,
                                pl,
                                max_bytes,
                            ) {
                                Ok((_, msg)) => println!("{msg}"),
                                Err(e) => println!("FAIL ({e})"),
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("error: {e}");
                        std::process::exit(1);
                    }
                }
            } else {
                match search_songs(&raw) {
                    Ok(list) if !list.is_empty() => {
                        let take = if raw.starts_with("http") { list.len() } else { 1 };
                        for item in list.iter().take(take) {
                            let (title, artist) = item.song_name();
                            let url = item.source_url();
                            let cover = (!item.thumbnail.is_empty() && item.official_audio)
                                .then_some(item.thumbnail.as_str());
                            match download_and_cache_track(
                                &dir,
                                &url,
                                &title,
                                &artist,
                                &item.album,
                                cover,
                                item.seconds(),
                                None,
                                max_bytes,
                            ) {
                                Ok((_, m)) => println!("{m}"),
                                Err(e) => eprintln!("FAIL {}: {e}", item.title),
                            }
                        }
                    }
                    Ok(_) => {
                        eprintln!("No results for '{raw}'");
                        std::process::exit(1);
                    }
                    Err(e) => {
                        eprintln!("error: {e}");
                        std::process::exit(1);
                    }
                }
            }
        }
        "add" | "dl" => {
            let query = args[1..].join(" ");
            if query.is_empty() {
                eprintln!("Usage: itmp add <song name or URL>");
                std::process::exit(1);
            }
            match search_songs(&query) {
                Ok(list) if !list.is_empty() => {
                    let first = &list[0];
                    let (title, artist) = first.song_name();
                    let url = first.source_url();
                    let cover = (!first.thumbnail.is_empty() && first.official_audio)
                        .then_some(first.thumbnail.as_str());
                    match download_and_cache_track(
                        &dir,
                        &url,
                        &title,
                        &artist,
                        &first.album,
                        cover,
                        first.seconds(),
                        None,
                        max_bytes,
                    ) {
                        Ok((_, m)) => println!("{m}"),
                        Err(e) => {
                            eprintln!("error: {e}");
                            std::process::exit(1);
                        }
                    }
                }
                Ok(_) => {
                    eprintln!("No results for '{query}'");
                    std::process::exit(1);
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
        }
        "stats" | "wrapped" => {
            let lib = load_and_sync_library(&dir);
            stats::print_cli_stats(&dir, &lib, &args[1..]);
        }
        "list" | "status" => {
            let lib = load_and_sync_library(&dir);
            let mut entries: Vec<&TrackEntry> = lib.entries.values().collect();
            entries.sort_by(|a, b| a.filename.cmp(&b.filename));
            for e in &entries {
                let star = if e.liked { "*" } else { " " };
                let lrc = if has_lrc(&dir, &e.filename) { "LRC" } else { "   " };
                let cov = if e.cover.is_some() { "ART" } else { "   " };
                println!(
                    "{} {:<28} {:<16} [{}] [{}] {:>8}",
                    star,
                    e.title,
                    e.artist,
                    lrc,
                    cov,
                    fmt_mb(e.size_bytes)
                );
            }
            println!(
                "Total: {} / {} ({} tracks, {} playlists, {} liked artists)",
                fmt_mb(total_cache_bytes(&lib)),
                fmt_mb(max_bytes),
                entries.len(),
                lib.playlists.len(),
                lib.liked_artists.len()
            );
        }
        "lastfm" => match args.get(1).map(|s| s.as_str()) {
            Some("login") => {
                let key = args.get(2).cloned().unwrap_or_default();
                let secret = args.get(3).cloned().unwrap_or_default();
                if key.is_empty() || secret.is_empty() {
                    eprintln!("Usage: itmp lastfm login <api-key> <api-secret>");
                    eprintln!("Create a free Last.fm API key at: {}", scrobble::LASTFM_CREATE_KEY_URL);
                    std::process::exit(1);
                }
                match scrobble::login_lastfm(&key, &secret, |m| println!("{m}")) {
                    Ok(lfm) => {
                        let mut cfg = scrobble::load_config();
                        let user = lfm.username.clone();
                        cfg.lastfm = lfm;
                        if let Err(e) = scrobble::save_config(&cfg) {
                            eprintln!("error: {e}");
                            std::process::exit(1);
                        }
                        println!("Connected Last.fm as '{user}'! Plays in itmp will scrobble automatically.");
                    }
                    Err(e) => {
                        eprintln!("error: {e}");
                        std::process::exit(1);
                    }
                }
            }
            Some("logout") => {
                let mut cfg = scrobble::load_config();
                cfg.lastfm = scrobble::LastFmConfig::default();
                let _ = scrobble::save_config(&cfg);
                println!("Disconnected Last.fm.");
            }
            Some("status") | None => {
                let cfg = scrobble::load_config();
                if cfg.lastfm.is_connected() {
                    println!(
                        "Last.fm: connected as '{}' ({}, {} scrobbled, {} queued)",
                        cfg.lastfm.username,
                        if cfg.lastfm.enabled { "ON" } else { "PAUSED" },
                        cfg.lastfm.scrobbled_count,
                        cfg.lastfm.pending.len()
                    );
                } else {
                    println!("Last.fm: not connected (run `itmp lastfm login <api-key> <api-secret>` or connect in Settings)");
                }
            }
            _ => {
                eprintln!("Usage: itmp lastfm <login <api-key> <api-secret> | status | logout>");
                std::process::exit(1);
            }
        },
        "listenbrainz" | "lb" => match args.get(1).map(|s| s.as_str()) {
            Some("login") => {
                let tok = args.get(2).cloned().unwrap_or_default();
                if tok.is_empty() {
                    eprintln!("Usage: itmp listenbrainz login <user-token>");
                    eprintln!("Copy your user token at: {}", scrobble::LISTENBRAINZ_SETTINGS_URL);
                    std::process::exit(1);
                }
                match scrobble::login_listenbrainz(&tok) {
                    Ok(lb) => {
                        let mut cfg = scrobble::load_config();
                        let user = lb.username.clone();
                        cfg.listenbrainz = lb;
                        if let Err(e) = scrobble::save_config(&cfg) {
                            eprintln!("error: {e}");
                            std::process::exit(1);
                        }
                        println!("Connected ListenBrainz as '{user}'! Listens in itmp will submit automatically.");
                    }
                    Err(e) => {
                        eprintln!("error: {e}");
                        std::process::exit(1);
                    }
                }
            }
            Some("logout") => {
                let mut cfg = scrobble::load_config();
                cfg.listenbrainz = scrobble::ListenBrainzConfig::default();
                let _ = scrobble::save_config(&cfg);
                println!("Disconnected ListenBrainz.");
            }
            Some("status") | None => {
                let cfg = scrobble::load_config();
                if cfg.listenbrainz.is_connected() {
                    println!(
                        "ListenBrainz: connected as '{}' ({}, {} submitted, {} queued)",
                        cfg.listenbrainz.username,
                        if cfg.listenbrainz.enabled { "ON" } else { "PAUSED" },
                        cfg.listenbrainz.scrobbled_count,
                        cfg.listenbrainz.pending.len()
                    );
                } else {
                    println!("ListenBrainz: not connected (run `itmp listenbrainz login <user-token>` or connect in Settings)");
                }
            }
            _ => {
                eprintln!("Usage: itmp listenbrainz <login <user-token> | status | logout>");
                std::process::exit(1);
            }
        },
        "spotify" => match args.get(1).map(|s| s.as_str()) {
            Some("login") => {
                let cid = args.get(2).cloned().unwrap_or_default();
                if cid.is_empty() {
                    eprintln!("Usage: itmp spotify login <spotify-client-id>");
                    eprintln!("Set Redirect URI in https://developer.spotify.com/dashboard to:");
                    eprintln!("  {SPOTIFY_REDIRECT_URI}");
                    std::process::exit(1);
                }
                match login_pkce(&cid, |m| println!("{m}")) {
                    Ok(sess) => println!("Logged in to Spotify as '{}'!", sess.display_name),
                    Err(e) => {
                        eprintln!("error: {e}");
                        std::process::exit(1);
                    }
                }
            }
            Some("logout") => {
                clear_spotify_session();
                println!("Logged out of Spotify.");
            }
            Some("status") | None => {
                let sess = load_spotify_session();
                if sess.is_logged_in() {
                    println!("Spotify: logged in as '{}'", sess.display_name);
                } else {
                    println!("Spotify: not logged in (open Settings -> Link Spotify URL/CSV or run `itmp spotify login <client-id>`)");
                }
            }
            _ => {
                eprintln!("Usage: itmp spotify <login <client-id> | status | logout>");
                std::process::exit(1);
            }
        },
        "prune" => {
            let mut lib = load_and_sync_library(&dir);
            let (n, freed) = prune_lru(&dir, &mut lib, max_bytes);
            println!(
                "Pruned {n} tracks, freed {} (now {})",
                fmt_mb(freed),
                fmt_mb(total_cache_bytes(&lib))
            );
        }
        _ => {
            println!("itmp (in-terminal music player) - lightweight Rust TUI music player & 500 MB LRU cache");
            println!("  itmp                             Launch music player TUI");
            println!("  itmp spotify login <client-id>   Log in to Spotify (OAuth PKCE, Redirect URI {SPOTIFY_REDIRECT_URI})");
            println!("  itmp spotify status|logout       Check or clear Spotify login");
            println!("  itmp lastfm login <key> <secret> Connect Last.fm for live scrobbling");
            println!("  itmp lastfm status|logout        Check or disconnect Last.fm");
            println!("  itmp listenbrainz login <token>  Connect ListenBrainz (1-paste token)");
            println!("  itmp listenbrainz status|logout  Check or disconnect ListenBrainz");
            println!("  itmp import <spotify|url|path>   Import from Spotify URL/CSV/JSON, music URL, or local files/folder");
            println!("  itmp add <query|url>             Download track + cover art + synced lyrics");
            println!("  itmp list                        List cached tracks, covers, lyrics & playlists");
            println!("  itmp stats [today|7d|30d|all]    Show listening time, top artists, tracks & history");
            println!("  itmp repair                      Restore lost or mangled song names");
            println!("  itmp setup-sync                  Install word-level lyric sync (local Whisper)");
            println!("  itmp sync                        Sync lyrics for every downloaded song now");
            println!("  itmp setup-surround              Install AI 5.1 spatial surround AC-3 encoder (HTDemucs)");
            println!("  itmp surround [file [out.ac3]]   Encode a file or all cached songs to Dolby Digital 5.1 AC-3");
            println!("  itmp prune                       Prune least-recently-used tracks to <=500 MB");
        }
    }
}
