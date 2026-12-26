use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    env, fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const DEFAULT_MAX_MB: u64 = 500;
pub const AUDIO_EXTS: &[&str] = &["webm", "opus", "m4a", "mp3", "ogg", "flac", "wav", "alac", "aac"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackEntry {
    pub filename: String,
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub duration_sec: u64,
    pub size_bytes: u64,
    pub last_used: u64,
    #[serde(default, alias = "pinned")]
    pub liked: bool,
    /// Explicit downloads survive automatic cleanup of playback cache.
    #[serde(default)]
    pub downloaded: bool,
    #[serde(default)]
    pub lrc_offset_ms: i32,
    /// Number of times this track has been played.
    #[serde(default)]
    pub play_count: u32,
    /// YouTube video id the audio came from, for exact "already downloaded" checks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    /// Stable provider page for an online song. Never store signed media URLs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<String>,
    /// Star rating, 0 = unrated, up to 5.
    #[serde(default)]
    pub rating: u8,
    /// When the song entered the library (unix seconds); 0 = unknown.
    #[serde(default)]
    pub added: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub name: String,
    pub tracks: Vec<String>,
    /// A picture, GIF or video loop chosen for it (see `plcover.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<crate::plcover::PlaylistCover>,
    /// Rules for a smart playlist; its songs come from the library, not from `tracks`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smart: Option<crate::smart::SmartRules>,
}

impl Playlist {
    /// Its songs: the ones put in it, or the ones a smart playlist's rules pick right now.
    pub fn songs(&self, lib: &Library) -> Vec<String> {
        match &self.smart {
            Some(rules) => crate::smart::evaluate(&lib.entries, rules, now_ts()),
            None => self.tracks.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LikedArtist {
    pub name: String,
    #[serde(default)]
    pub spotify_id: Option<String>,
    #[serde(default)]
    pub image_url: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Library {
    #[serde(default)]
    pub entries: HashMap<String, TrackEntry>,
    #[serde(default)]
    pub playlists: Vec<Playlist>,
    #[serde(default)]
    pub liked_artists: Vec<LikedArtist>,
    #[serde(default)]
    pub max_cache_mb: Option<u64>,
    /// Star out explicit words and muffle them during playback.
    #[serde(default)]
    pub censor: bool,
    #[serde(default)]
    pub censor_style: crate::censor::Style,
    /// Playback speed and pitch.
    #[serde(default)]
    pub tune: crate::tempo::Tune,
    /// 10-band graphic equalizer.
    #[serde(default)]
    pub eq: crate::eq::Equalizer,
    /// Visualizer rendering style.
    #[serde(default)]
    pub viz_mode: crate::visualizer::VizMode,
    /// Optional visual & lyric effects.
    #[serde(default)]
    pub effects: crate::effects::Effects,
    /// Real-time audio DSP effects rack (reverb, 8D spatial, stereo width, tone, karaoke, normalizer).
    #[serde(default)]
    pub dsp: crate::dsp::AudioDsp,
    /// Built-in color theme preset (`Auto` follows Omarchy when present).
    #[serde(default)]
    pub theme_preset: crate::theme::ThemePreset,
    /// Active sort order for library views.
    #[serde(default)]
    pub sort_order: crate::qol::SortOrder,
    /// Persisted playback volume (0..=100).
    #[serde(default)]
    pub volume: Option<i32>,
    /// Optional AI spatial 5.1 surround (Dolby Digital AC-3) encoder & playback.
    #[serde(default)]
    pub surround_51: bool,
    /// Crossfade length in seconds (0 = off); `None` means the default.
    #[serde(default)]
    pub crossfade_secs: Option<u8>,
    /// Plain fade of the set length instead of the song-DNA smart mix.
    #[serde(default)]
    pub crossfade_smart_off: bool,
    /// Don't sync tempos / swap bass during smart mixes.
    #[serde(default)]
    pub crossfade_beatmatch_off: bool,
    /// How long the equalizer glides to new settings, in ms (0 = instant); `None` = default.
    #[serde(default)]
    pub eq_fade_ms: Option<u16>,
    /// How long an Audio FX / vibe change takes to fade in, in ms (0 = instant); `None` = default.
    #[serde(default)]
    pub fx_fade_ms: Option<u16>,
    /// Let the song DNA pick a transition style per song pair (echo out, filter sweep, rise...).
    #[serde(default)]
    pub ai_transitions: bool,
    /// Transitions the user designed for a song pair (Mix editor); these win over the planner.
    #[serde(default)]
    pub transitions: Vec<crate::transitions::CustomTransition>,
    /// Phones paired with this PC (Settings → Devices).
    #[serde(default)]
    pub paired_devices: Vec<crate::connect::PairedDevice>,
    /// Let paired phones reach this PC over the local network (on unless turned off).
    #[serde(default)]
    pub connect_off: bool,
    /// Desktop app preferences.
    #[serde(default)]
    pub ui: UiPrefs,
}

/// Preferences that only the desktop app uses.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UiPrefs {
    /// Replace slides, glides and pops with simple fades / instant changes.
    #[serde(default)]
    pub reduced_motion: bool,
    /// Widths the sidebar and the right panel (lyrics / queue) were dragged to. 0 = default.
    #[serde(default)]
    pub sidebar_w: f32,
    #[serde(default)]
    pub panel_w: f32,
    /// Moves every song's lyrics earlier (-) or later (+), on top of per-song nudges.
    #[serde(default)]
    pub lyrics_offset_ms: i32,
    /// Songs kept out of shuffle and "continue playing" (still playable directly).
    #[serde(default)]
    pub hidden: Vec<String>,
    /// Animated, drifting artwork backdrop behind Now Playing.
    #[serde(default)]
    pub static_backdrop: bool,
    /// Web listen counts (ListenBrainz / Last.fm) next to songs.
    #[serde(default)]
    pub hide_listen_counts: bool,
    /// Desktop notification with the cover when a new song starts (Linux, via notify-send).
    #[serde(default)]
    pub notify_song: bool,
    /// What was playing last time, so Home can offer to pick up where you left off.
    #[serde(default)]
    pub session: Option<SavedSession>,
    /// Window zoom (Ctrl + scroll, Ctrl +/-/0). 0 means 100%.
    #[serde(default)]
    pub zoom: f32,
    /// Latest searches, newest first (shown when the search field is empty).
    #[serde(default)]
    pub recent_searches: Vec<String>,
    /// Artwork of what each recent search found, by lowercase query.
    #[serde(default)]
    pub recent_art: std::collections::BTreeMap<String, SearchArt>,
    /// Cinema's scene, lyric style and look by name; empty or unknown means the first choice.
    #[serde(default)]
    pub cine_scene: String,
    #[serde(default)]
    pub cine_style: String,
    #[serde(default)]
    pub cine_look: String,
    /// Widescreen bars in Cinema.
    #[serde(default)]
    pub cine_wide: bool,
    /// Cinema's controls don't hide on their own.
    #[serde(default)]
    pub cine_hud: bool,
    /// The rest of Cinema's settings.
    #[serde(default)]
    pub cine: CineTune,
}

/// Cinema's settings beyond its scene, lyric style and look. Empty names mean the scene decides.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CineTune {
    pub color: String,
    pub face: String,
    pub case: String,
    pub place: String,
    /// Without the slanted word, backing vocals or the song's name.
    pub plain: bool,
    pub solo: bool,
    pub untitled: bool,
    /// Sliders that were moved, in percent.
    pub dials: std::collections::BTreeMap<String, i32>,
    /// Picks of scenes' own options, `scene.option` to its choice.
    pub options: std::collections::BTreeMap<String, String>,
    /// Scenes Auto leaves out.
    pub skip: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SearchArt {
    pub url: String,
    /// An artist photo, drawn as a circle.
    #[serde(default)]
    pub artist: bool,
    /// The page that was opened straight from the suggestions, to open it again.
    #[serde(default)]
    pub page: Option<PageLink>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum PageLink {
    Artist(String),
    Album { id: u64, title: String },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SavedSession {
    pub file: String,
    pub pos: f64,
    #[serde(default)]
    pub context: Vec<String>,
    #[serde(default)]
    pub queue: Vec<String>,
    #[serde(default)]
    pub saved_at: u64,
}

pub fn home_dir() -> PathBuf {
    env::var("HOME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| env::var("USERPROFILE").ok().filter(|s| !s.trim().is_empty()))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn audio_dir() -> PathBuf {
    if let Ok(custom) = env::var("ITMP_CACHE_DIR") {
        if !custom.trim().is_empty() {
            return PathBuf::from(custom);
        }
    }
    if let Ok(xdg) = env::var("XDG_DATA_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("itmp");
        }
    }
    #[cfg(windows)]
    if let Ok(local) = env::var("LOCALAPPDATA") {
        if !local.trim().is_empty() {
            return PathBuf::from(local).join("itmp");
        }
    }
    home_dir().join(".local/share/itmp")
}

#[cfg(unix)]
pub fn runtime_dir() -> PathBuf {
    env::var("XDG_RUNTIME_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir)
}

pub fn now_ts() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| AUDIO_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn sanitize_slug(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(64));
    let mut prev_dash = false;
    for ch in raw.chars() {
        let plain = crate::names::fold(ch);
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if plain.is_ascii_alphanumeric() {
            out.push(if ch.is_uppercase() { plain.to_ascii_uppercase() } else { plain });
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= 56 {
            break;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        format!("track-{}", now_ts())
    } else {
        trimmed
    }
}

pub fn pretty_title_from_filename(name: &str) -> String {
    let stem = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(name);
    let trimmed = if let Some((head, tail)) = stem.split_once('-') {
        if !head.is_empty() && head.chars().all(|c| c.is_ascii_digit()) {
            tail
        } else {
            stem
        }
    } else {
        stem
    };
    trimmed.replace('-', " ").replace('_', " ")
}

fn find_cover_in_set(files: &std::collections::HashSet<String>, stem: &str) -> Option<String> {
    for ext in ["jpg", "jpeg", "png", "webp"] {
        let name = format!("{stem}.{ext}");
        if files.contains(&name) {
            return Some(name);
        }
    }
    None
}

fn index_path(dir: &Path) -> PathBuf {
    dir.join(".cache_index.json")
}

/// Exclusive advisory lock shared by every thread and every itmp process.
fn lock_index(dir: &Path) -> Option<fs::File> {
    let _ = fs::create_dir_all(dir);
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(".cache_index.lock"))
        .ok()?;
    file.lock().ok()?;
    Some(file)
}

fn read_index_only(dir: &Path) -> Library {
    let idx_path = index_path(dir);
    match fs::read_to_string(&idx_path) {
        Ok(raw) => serde_json::from_str(&raw).unwrap_or_else(|_| {
            // Keep the unreadable index around instead of silently overwriting it.
            let _ = fs::copy(&idx_path, dir.join(".cache_index.broken.json"));
            Library::default()
        }),
        Err(_) => Library::default(),
    }
}

fn read_and_sync(dir: &Path) -> (Library, bool) {
    let mut lib = read_index_only(dir);
    let mut dirty = false;
    // Songs from before "added" existed: the file's modification time is the closest date.
    for e in lib.entries.values_mut().filter(|e| e.added == 0) {
        let mtime = fs::metadata(dir.join(&e.filename)).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        if let Some(d) = mtime {
            e.added = d.as_secs();
            dirty = true;
        }
    }
    // Keep previously imported albums even when an older index lacks the download flag.
    for pl in &lib.playlists {
        for file in &pl.tracks {
            if let Some(e) = lib.entries.get_mut(file) {
                if e.stream.is_none() && !e.downloaded && !e.album.is_empty() && e.album == pl.name {
                    e.downloaded = true;
                    dirty = true;
                }
            }
        }
    }

    // Single directory pass: collect all filenames once so cover lookups do 0 extra stat() calls.
    let mut all_files: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut audio_files: Vec<(String, PathBuf, fs::DirEntry)> = Vec::new();
    if let Ok(read) = fs::read_dir(dir) {
        for ent in read.flatten() {
            let Ok(ft) = ent.file_type() else { continue };
            if !ft.is_file() {
                continue;
            }
            let Some(fname) = ent.file_name().to_str().map(|s| s.to_string()) else {
                continue;
            };
            let path = ent.path();
            if is_audio_file(&path) {
                audio_files.push((fname.clone(), path, ent));
            }
            all_files.insert(fname);
        }
    }

    let prev_count = lib.entries.len();
    let mut seen = HashMap::with_capacity(audio_files.len());

    for (fname, path, ent) in audio_files {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(&fname);
        let meta = ent.metadata().ok();
        let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let mtime = meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or_else(now_ts);

        let entry = match lib.entries.remove(&fname) {
            Some(mut e) => {
                if e.size_bytes != size {
                    e.size_bytes = size;
                    dirty = true;
                }
                if e.cover.as_ref().map(|c| !all_files.contains(c)).unwrap_or(true) {
                    let detected_cover = find_cover_in_set(&all_files, stem);
                    if e.cover != detected_cover {
                        e.cover = detected_cover;
                        dirty = true;
                    }
                }
                e
            }
            None => {
                dirty = true;
                let detected_cover = find_cover_in_set(&all_files, stem);
                TrackEntry {
                    filename: fname.clone(),
                    title: pretty_title_from_filename(&fname),
                    artist: String::new(),
                    album: String::new(),
                    cover: detected_cover,
                    duration_sec: 0,
                    size_bytes: size,
                    last_used: mtime,
                    liked: false,
                    downloaded: false,
                    lrc_offset_ms: 0,
                    play_count: 0,
                    source_id: None,
                    stream: None,
                    rating: 0,
                    added: mtime,
                }
            }
        };
        seen.insert(fname, entry);
    }

    // Online songs have metadata and optional sidecars, but no local audio file.
    lib.entries.retain(|_, e| e.stream.is_some());
    seen.extend(lib.entries.drain());
    if seen.len() != prev_count || !lib.entries.is_empty() {
        dirty = true;
    }
    lib.entries = seen;

    // Prune deleted tracks out of playlists
    for pl in &mut lib.playlists {
        let before = pl.tracks.len();
        pl.tracks.retain(|f| lib.entries.contains_key(f));
        if pl.tracks.len() != before {
            dirty = true;
        }
    }
    (lib, dirty)
}

fn write_index(dir: &Path, lib: &Library) {
    if let Ok(json) = serde_json::to_string(lib) {
        let tmp = dir.join(".cache_index.json.tmp");
        if fs::write(&tmp, json).is_ok() {
            let _ = fs::rename(tmp, index_path(dir));
        }
    }
}

pub fn load_and_sync_library(dir: &Path) -> Library {
    let _guard = lock_index(dir);
    let (lib, dirty) = read_and_sync(dir);
    if dirty || !index_path(dir).is_file() {
        write_index(dir, &lib);
    }
    lib
}

/// Full filesystem-synced index edit: re-reads & syncs directory, applies change, writes under lock.
pub fn edit_library<R>(dir: &Path, change: impl FnOnce(&mut Library) -> R) -> (Library, R) {
    let _guard = lock_index(dir);
    let (mut lib, _) = read_and_sync(dir);
    let out = change(&mut lib);
    write_index(dir, &lib);
    (lib, out)
}

/// Fast metadata/preference edit under the same lock without re-scanning the directory on disk.
pub fn edit_library_fast<R>(dir: &Path, change: impl FnOnce(&mut Library) -> R) -> (Library, R) {
    let _guard = lock_index(dir);
    let mut lib = if index_path(dir).is_file() {
        read_index_only(dir)
    } else {
        read_and_sync(dir).0
    };
    let out = change(&mut lib);
    write_index(dir, &lib);
    (lib, out)
}

pub fn total_cache_bytes(lib: &Library) -> u64 {
    lib.entries.values().map(|e| e.size_bytes).sum()
}

pub fn has_lrc(dir: &Path, filename: &str) -> bool {
    Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|stem| dir.join(format!("{stem}.lrc")).is_file())
        .unwrap_or(false)
}

pub fn remove_track_files(dir: &Path, filename: &str) {
    let _ = fs::remove_file(dir.join(filename));
    if let Some(stem) = Path::new(filename).file_stem().and_then(|s| s.to_str()) {
        let _ = fs::remove_file(dir.join(format!("{stem}.lrc")));
        let _ = fs::remove_file(dir.join(format!("{stem}.words.json")));
        let _ = fs::remove_file(dir.join(format!("{stem}.51.ac3")));
        let _ = fs::remove_file(dir.join(format!("{stem}.dna.json")));
        for ext in ["jpg", "jpeg", "png", "webp"] {
            let _ = fs::remove_file(dir.join(format!("{stem}.{ext}")));
        }
    }
}

/// Saved music is separate from the temporary playback budget.
pub fn playback_cache_bytes(lib: &Library) -> u64 {
    lib.entries.values().filter(|e| !e.downloaded && !e.liked).map(|e| e.size_bytes).sum()
}

pub fn prune_lru(dir: &Path, lib: &mut Library, max_bytes: u64) -> (usize, u64) {
    let mut total = playback_cache_bytes(lib);
    let (mut removed, mut freed, _) = crate::stream::prune(dir, max_bytes.saturating_sub(total));
    if total <= max_bytes {
        return (removed, freed);
    }
    let mut candidates: Vec<(u64, String, u64)> = lib
        .entries
        .values()
        .filter(|e| e.stream.is_none() && !e.liked && !e.downloaded)
        .map(|e| (e.last_used, e.filename.clone(), e.size_bytes))
        .collect();
    candidates.sort_by_key(|c| c.0);

    for (_, fname, sz) in candidates {
        if total <= max_bytes {
            break;
        }
        remove_track_files(dir, &fname);
        lib.entries.remove(&fname);
        for pl in &mut lib.playlists {
            pl.tracks.retain(|f| f != &fname);
        }
        total = total.saturating_sub(sz);
        removed += 1;
        freed += sz;
    }
    (removed, freed)
}

/// `name`, or a numbered one if a smart playlist has it: those can't be given songs.
pub fn hand_made_name(lib: &Library, name: &str) -> String {
    let smart = |n: &str| lib.playlists.iter().any(|p| p.smart.is_some() && p.name.eq_ignore_ascii_case(n));
    if !smart(name) {
        return name.to_string();
    }
    (2..).map(|k| format!("{name} {k}")).find(|n| !smart(n)).unwrap_or_default()
}

pub fn add_track_to_playlist(lib: &mut Library, playlist_name: &str, filename: &str) {
    if let Some(pl) = lib.playlists.iter_mut().find(|p| p.name.eq_ignore_ascii_case(playlist_name)) {
        if pl.smart.is_none() && !pl.tracks.iter().any(|t| t == filename) {
            pl.tracks.push(filename.to_string());
        }
    } else {
        lib.playlists.push(Playlist {
            name: playlist_name.to_string(),
            tracks: vec![filename.to_string()],
            cover: None,
            smart: None,
        });
    }
}

pub fn clean_artist_name(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    for suffix in [" - Topic", " – Topic", "VEVO", " Official"] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped.trim().to_string();
        }
    }
    s
}

/// Only metadata-only requests may fall back to title and artist.
pub fn duration_matches(a: u64, b: u64) -> bool {
    a == 0 || b == 0 || a.abs_diff(b) <= (a.min(b) / 20).clamp(2, 8)
}

pub fn find_cached_track(
    lib: &Library,
    title: &str,
    artist: &str,
    duration_sec: u64,
    source_id: Option<&str>,
) -> Option<String> {
    if let Some(id) = source_id {
        return lib.entries.values()
            .filter(|e| e.stream.is_none() && !id.is_empty() && e.source_id.as_deref() == Some(id))
            .map(|e| e.filename.clone()).min();
    }
    let want = crate::names::title_key(title, artist);
    if want.is_empty() {
        return None;
    }
    lib.entries
        .values()
        .filter(|e| e.stream.is_none() && crate::names::title_key(&e.title, &e.artist) == want)
        .filter(|e| crate::names::same_lead(&e.artist, artist))
        .filter(|e| duration_matches(duration_sec, e.duration_sec))
        .map(|e| {
            let gap = if duration_sec > 0 && e.duration_sec > 0 {
                duration_sec.abs_diff(e.duration_sec)
            } else {
                0
            };
            (duration_sec > 0 && e.duration_sec == 0, gap, &e.filename)
        })
        .min()
        .map(|(_, _, f)| f.clone())
}

pub fn fmt_mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_048_576.0)
}

pub fn fmt_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

#[test]
fn prune_preserves_downloads_and_removes_playback_cache() {
    let dir = std::env::temp_dir().join(format!("pear-prune-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let mut lib = Library::default();
    for file in ["saved.opus", "played.opus"] {
        let mut entry: TrackEntry = serde_json::from_value(serde_json::json!({
            "filename": file, "title": file, "size_bytes": 100, "last_used": 0
        })).unwrap();
        entry.downloaded = file == "saved.opus";
        lib.entries.insert(file.into(), entry);
    }
    assert_eq!(playback_cache_bytes(&lib), 100);
    assert_eq!(prune_lru(&dir, &mut lib, 50), (1, 100));
    assert!(lib.entries.contains_key("saved.opus"));
    fs::remove_dir(dir).unwrap();
}

#[test]
fn explicit_recordings_never_fall_back_to_a_nearby_title() {
    let mut lib = Library::default();
    let entry: TrackEntry = serde_json::from_value(serde_json::json!({
        "filename": "one.opus", "title": "Video Games", "artist": "Lana Del Rey",
        "duration_sec": 284, "source_id": "one", "size_bytes": 100, "last_used": 0
    })).unwrap();
    lib.entries.insert(entry.filename.clone(), entry);
    let lookup = |artist, duration, id| find_cached_track(&lib, "Video Games", artist, duration, id);
    assert_eq!(lookup("Lana Del Rey", 284, Some("one")).as_deref(), Some("one.opus"));
    assert_eq!(lookup("Lana Del Rey", 284, Some("two")), None);
    assert_eq!(lookup("Lana Del Rey", 270, None), None);
    assert_eq!(lookup("Other feat. Lana Del Rey", 284, None), None);
    assert_eq!(lookup("Lana Del Rey", 282, None).as_deref(), Some("one.opus"));
}
