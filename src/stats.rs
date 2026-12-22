//! Persistent listening history and analytics tracker.
//!
//! Tracks real-time listening seconds, scrobble-style play counts, top artists,
//! top tracks, top albums, daily streaks, peak listening hours, and recent
//! play history in `<audio_dir>/.listening_stats.json`.
//! Survives LRU cache eviction and restarts.

use crate::{
    cache::{clean_artist_name, now_ts, Library, TrackEntry},
    names,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Instant,
};

const STATS_VERSION: u32 = 1;
/// Maximum number of individual play events retained in the rolling event log.
/// All-time aggregates remain accurate forever even after old events roll off.
const MAX_EVENTS: usize = 5000;
/// Minimum seconds listened before recording an entry in the History log.
pub const MIN_HISTORY_SECS: f64 = 3.0;
/// Periodic disk flush interval while actively playing.
pub const FLUSH_INTERVAL_SECS: f64 = 15.0;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum StatsRange {
    #[default]
    AllTime,
    Days30,
    Days7,
    Today,
}

impl StatsRange {
    pub const ALL: [StatsRange; 4] = [
        StatsRange::AllTime,
        StatsRange::Days30,
        StatsRange::Days7,
        StatsRange::Today,
    ];

    pub fn next(self) -> Self {
        match self {
            StatsRange::AllTime => StatsRange::Days30,
            StatsRange::Days30 => StatsRange::Days7,
            StatsRange::Days7 => StatsRange::Today,
            StatsRange::Today => StatsRange::AllTime,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            StatsRange::AllTime => "All Time",
            StatsRange::Days30 => "30 Days",
            StatsRange::Days7 => "7 Days",
            StatsRange::Today => "Today",
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum StatsSort {
    #[default]
    Minutes,
    Plays,
}

impl StatsSort {
    pub fn toggle(self) -> Self {
        match self {
            StatsSort::Minutes => StatsSort::Plays,
            StatsSort::Plays => StatsSort::Minutes,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            StatsSort::Minutes => "Minutes",
            StatsSort::Plays => "Plays",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackStat {
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
    #[serde(default)]
    pub duration_sec: u64,
    #[serde(default)]
    pub listened_secs: f64,
    #[serde(default)]
    pub plays: u64,
    #[serde(default)]
    pub last_played: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtistStat {
    pub name: String,
    #[serde(default)]
    pub listened_secs: f64,
    #[serde(default)]
    pub plays: u64,
    #[serde(default)]
    pub tracks: HashSet<String>,
    #[serde(default)]
    pub last_played: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlbumStat {
    pub album: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub listened_secs: f64,
    #[serde(default)]
    pub plays: u64,
    #[serde(default)]
    pub last_played: u64,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct DayStat {
    #[serde(default)]
    pub listened_secs: f64,
    #[serde(default)]
    pub plays: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListenEvent {
    #[serde(default)]
    pub id: u64,
    pub started_at: u64,
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
    #[serde(default)]
    pub duration_sec: u64,
    #[serde(default)]
    pub listened_secs: f64,
    #[serde(default)]
    pub counted_play: bool,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct ListeningStats {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub seeded_from_library: bool,
    #[serde(default)]
    pub total_secs: f64,
    #[serde(default)]
    pub total_plays: u64,
    #[serde(default)]
    pub tracks: HashMap<String, TrackStat>,
    #[serde(default)]
    pub artists: HashMap<String, ArtistStat>,
    #[serde(default)]
    pub albums: HashMap<String, AlbumStat>,
    #[serde(default)]
    pub daily: BTreeMap<String, DayStat>,
    #[serde(default = "default_hourly")]
    pub hourly_secs: Vec<f64>,
    #[serde(default)]
    pub events: Vec<ListenEvent>,
}

fn default_hourly() -> Vec<f64> {
    vec![0.0; 24]
}

/// Active in-progress listening session for the currently playing track.
#[derive(Debug, Clone)]
pub struct ActiveSession {
    pub id: u64,
    pub filename: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_sec: u64,
    pub started_at: u64,
    pub total_listened_secs: f64,
    pub flushed_secs: f64,
    pub play_counted: bool,
    pub play_flushed: bool,
    pub last_flush: Instant,
}

impl ActiveSession {
    pub fn from_entry(entry: &TrackEntry, started_at: u64, seq: u64) -> Self {
        Self {
            id: (started_at << 16) ^ (seq & 0xFFFF),
            filename: entry.filename.clone(),
            title: entry.title.clone(),
            artist: entry.artist.clone(),
            album: entry.album.clone(),
            duration_sec: entry.duration_sec,
            started_at,
            total_listened_secs: 0.0,
            flushed_secs: 0.0,
            play_counted: false,
            play_flushed: false,
            last_flush: Instant::now(),
        }
    }

    /// Scrobble rule: 30s or 50% of track length (whichever is smaller, min 10s).
    pub fn scrobble_threshold(&self) -> f64 {
        if self.duration_sec > 0 {
            (self.duration_sec as f64 * 0.5).clamp(10.0, 30.0)
        } else {
            30.0
        }
    }

    pub fn add_seconds(&mut self, dt: f64) {
        if dt <= 0.0 {
            return;
        }
        self.total_listened_secs += dt.min(2.0);
        if !self.play_counted && self.total_listened_secs >= self.scrobble_threshold() {
            self.play_counted = true;
        }
    }

    pub fn pending_secs(&self) -> f64 {
        (self.total_listened_secs - self.flushed_secs).max(0.0)
    }

    pub fn needs_periodic_flush(&self) -> bool {
        let pending = self.pending_secs();
        let new_play = self.play_counted && !self.play_flushed;
        (new_play && self.total_listened_secs >= MIN_HISTORY_SECS)
            || (pending >= FLUSH_INTERVAL_SECS)
            || (pending >= 5.0 && self.last_flush.elapsed().as_secs_f64() >= FLUSH_INTERVAL_SECS)
    }
}

/// A delta applied atomically to both in-memory and on-disk `ListeningStats`.
#[derive(Debug, Clone)]
pub struct SessionDelta {
    pub event_id: u64,
    pub started_at: u64,
    pub event_ts: u64,
    pub filename: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_sec: u64,
    pub delta_secs: f64,
    pub total_session_secs: f64,
    pub add_play: bool,
    pub counted_play: bool,
}

/// Ranked artist row ready for display in TUI or CLI.
#[derive(Debug, Clone)]
pub struct ArtistRow {
    pub name: String,
    pub listened_secs: f64,
    pub plays: u64,
    pub unique_tracks: usize,
    pub share_pct: f64,
}

/// Ranked track row ready for display in TUI or CLI.
#[derive(Debug, Clone)]
pub struct TrackRow {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub filename: Option<String>,
    pub duration_sec: u64,
    pub listened_secs: f64,
    pub plays: u64,
}

/// Ranked album row ready for display in TUI or CLI.
#[derive(Debug, Clone)]
pub struct AlbumRow {
    pub album: String,
    pub artist: String,
    pub listened_secs: f64,
    pub plays: u64,
}

/// Aggregated view for a selected `StatsRange` + `StatsSort`.
#[derive(Debug, Clone)]
pub struct StatsSummary {
    pub total_secs: f64,
    pub total_plays: u64,
    pub unique_artists: usize,
    pub unique_tracks: usize,
    pub unique_albums: usize,
    pub today_secs: f64,
    pub today_plays: u64,
    pub current_streak_days: u32,
    pub longest_streak_days: u32,
    pub peak_hour: Option<(usize, f64)>,
    pub hourly_secs: [f64; 24],
    /// Last 14 local days oldest -> newest: `(YYYY-MM-DD, short_label, secs, plays)`.
    pub recent_days: Vec<(String, String, f64, u64)>,
    pub top_artists: Vec<ArtistRow>,
    pub top_tracks: Vec<TrackRow>,
    pub top_albums: Vec<AlbumRow>,
    pub recent_events: Vec<ListenEvent>,
}

// ---------------------------------------------------------------------------
// Normalization helpers
// ---------------------------------------------------------------------------

/// Chooses the nicer display spelling between two variants of the same name
/// (e.g. prefers `"Yeat"` over `"yeat"` or `"Lil Uzi Vert"` over `"lil uzi vert"`).
pub fn prefer_display_name(existing: &str, candidate: &str) -> String {
    let e = existing.trim();
    let c = candidate.trim();
    if e.is_empty() {
        return c.to_string();
    }
    if c.is_empty() {
        return e.to_string();
    }
    let score = |s: &str| -> (u8, usize) {
        let has_upper = s.chars().any(|ch| ch.is_uppercase());
        let has_lower = s.chars().any(|ch| ch.is_lowercase());
        let mixed = if has_upper && has_lower {
            2
        } else if has_upper {
            1
        } else {
            0
        };
        (mixed, s.len())
    };
    if score(c) > score(e) {
        c.to_string()
    } else {
        e.to_string()
    }
}

/// Splits a raw artist string into individual cleaned artist names while
/// preserving names like `"Tyler, The Creator"`.
pub fn extract_artists(raw: &str) -> Vec<String> {
    let cleaned = clean_artist_name(raw);
    let trimmed = cleaned.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("unknown") || trimmed.eq_ignore_ascii_case("unknown artist") {
        return Vec::new();
    }

    // Replace explicit feature/collaboration markers with a unit separator first.
    let mut work = trimmed.to_string();
    for sep in [
        " feat. ", " Feat. ", " FEAT. ", " feat ", " Feat ", " FEAT ", " ft. ", " Ft. ", " FT. ",
        " ft ", " Ft ", " FT ", " featuring ", " Featuring ", " & ", " x ", " X ", "; ", " / ",
    ] {
        work = work.replace(sep, "\x1f");
    }

    let mut raw_parts: Vec<String> = Vec::new();
    for chunk in work.split('\x1f') {
        // Split on commas unless the right side begins with "The " / "Jr" / "Sr" (e.g. "Tyler, The Creator").
        let mut buf = String::new();
        let pieces: Vec<&str> = chunk.split(',').collect();
        for (idx, piece) in pieces.iter().enumerate() {
            let p = piece.trim();
            if p.is_empty() {
                continue;
            }
            let lower = p.to_ascii_lowercase();
            let keep_joined = idx > 0
                && (lower.starts_with("the ")
                    || lower == "jr"
                    || lower == "jr."
                    || lower == "sr"
                    || lower == "sr."
                    || lower == "inc"
                    || lower == "inc.");
            if keep_joined && !buf.is_empty() {
                buf.push_str(", ");
                buf.push_str(p);
            } else {
                if !buf.is_empty() {
                    raw_parts.push(std::mem::take(&mut buf));
                }
                buf.push_str(p);
            }
        }
        if !buf.is_empty() {
            raw_parts.push(buf);
        }
    }

    let mut seen_keys = HashSet::new();
    let mut out = Vec::new();
    for part in raw_parts {
        let name = clean_artist_name(&part);
        let key = names::norm(&name);
        if !key.is_empty() && seen_keys.insert(key) {
            out.push(name);
        }
    }
    out
}

pub fn artist_key(name: &str) -> String {
    names::norm(&clean_artist_name(name))
}

pub fn primary_artist_name(raw: &str) -> String {
    extract_artists(raw)
        .into_iter()
        .next()
        .unwrap_or_else(|| clean_artist_name(raw))
}

pub fn track_key(title: &str, artist: &str, filename: Option<&str>) -> String {
    let tk = names::title_key(title, artist);
    let ak = artist_key(&primary_artist_name(artist));
    if !tk.is_empty() {
        format!("{ak}|{tk}")
    } else if let Some(f) = filename {
        format!("file|{}", names::norm(f))
    } else {
        format!("{ak}|{}", names::norm(title))
    }
}

pub fn album_key(artist: &str, album: &str) -> Option<String> {
    let al = album.trim();
    if al.is_empty() {
        return None;
    }
    let ak = artist_key(&primary_artist_name(artist));
    let alk = names::norm(al);
    if alk.is_empty() {
        None
    } else {
        Some(format!("{ak}|{alk}"))
    }
}

// ---------------------------------------------------------------------------
// Local date/time helpers (zero external dependencies)
// ---------------------------------------------------------------------------

/// Cached local UTC offset in seconds (e.g. +3600 for UTC+1, -18000 for UTC-5).
pub fn local_utc_offset_secs() -> i64 {
    static OFFSET: OnceLock<i64> = OnceLock::new();
    *OFFSET.get_or_init(|| {
        #[cfg(unix)]
        {
            #[repr(C)]
            struct Tm {
                tm_sec: i32,
                tm_min: i32,
                tm_hour: i32,
                tm_mday: i32,
                tm_mon: i32,
                tm_year: i32,
                tm_wday: i32,
                tm_yday: i32,
                tm_isdst: i32,
                tm_gmtoff: isize,
                tm_zone: *const i8,
            }
            extern "C" {
                fn time(tloc: *mut i64) -> i64;
                fn localtime_r(timep: *const i64, result: *mut Tm) -> *mut Tm;
            }
            unsafe {
                let t = time(std::ptr::null_mut());
                let mut tm: Tm = std::mem::zeroed();
                if !localtime_r(&t, &mut tm).is_null() {
                    return tm.tm_gmtoff as i64;
                }
            }
        }
        #[cfg(windows)]
        {
            use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
            let mut tz = TIME_ZONE_INFORMATION::default();
            // Minutes to add to local time to get UTC; 2 = daylight saving time is on.
            let extra = match unsafe { GetTimeZoneInformation(&mut tz) } {
                u32::MAX => return 0,
                2 => tz.DaylightBias,
                _ => tz.StandardBias,
            };
            return -60 * i64::from(tz.Bias + extra);
        }
        #[cfg(unix)]
        0
    })
}

#[cfg_attr(unix, allow(dead_code))]
fn parse_tz_offset(raw: &str) -> Option<i64> {
    let bytes = raw.as_bytes();
    if bytes.len() != 5 {
        return None;
    }
    let sign = match bytes[0] as char {
        '+' => 1i64,
        '-' => -1i64,
        _ => return None,
    };
    let hh: i64 = raw.get(1..3)?.parse().ok()?;
    let mm: i64 = raw.get(3..5)?.parse().ok()?;
    Some(sign * (hh * 3600 + mm * 60))
}

/// Howard Hinnant's civil-from-days conversion: days since 1970-01-01 -> (year, month 1..12, day 1..31).
pub fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    (y as i32, m as u32, d as u32)
}

/// Converts a Unix timestamp to local `(year, month, day, hour, minute, second)` using `offset_secs`.
pub fn local_ymdhms_with_offset(ts: u64, offset_secs: i64) -> (i32, u32, u32, u32, u32, u32) {
    let local = ts as i64 + offset_secs;
    let days = local.div_euclid(86_400);
    let sod = local.rem_euclid(86_400) as u32;
    let (y, m, d) = civil_from_days(days);
    let hh = sod / 3600;
    let mm = (sod % 3600) / 60;
    let ss = sod % 60;
    (y, m, d, hh, mm, ss)
}

pub fn local_day_key_with_offset(ts: u64, offset_secs: i64) -> String {
    let (y, m, d, _, _, _) = local_ymdhms_with_offset(ts, offset_secs);
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn local_day_key(ts: u64) -> String {
    local_day_key_with_offset(ts, local_utc_offset_secs())
}

pub fn local_hour(ts: u64) -> usize {
    let (_, _, _, hh, _, _) = local_ymdhms_with_offset(ts, local_utc_offset_secs());
    (hh as usize).min(23)
}

pub fn local_midnight_ts(now: u64, offset_secs: i64) -> u64 {
    let local = now as i64 + offset_secs;
    let sod = local.rem_euclid(86_400);
    (now as i64 - sod).max(0) as u64
}

fn day_index_from_key(key: &str) -> Option<i64> {
    let mut parts = key.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let d: i64 = parts.next()?.parse().ok()?;
    // Howard Hinnant days-from-civil
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = (if m > 2 { m - 3 } else { m + 9 }) as u64;
    let doy = (153 * mp + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe as i64 - 719_468)
}

fn weekday_short(days_since_epoch: i64) -> &'static str {
    // 1970-01-01 was Thursday (index 4 where Sun=0).
    match (days_since_epoch + 4).rem_euclid(7) {
        0 => "Su",
        1 => "Mo",
        2 => "Tu",
        3 => "We",
        4 => "Th",
        5 => "Fr",
        _ => "Sa",
    }
}

// ---------------------------------------------------------------------------
// Formatting helpers
// ---------------------------------------------------------------------------

/// Formats listening seconds cleanly: e.g. `"42s"`, `"18m"`, `"3h 24m"`, `"128h 05m"`.
pub fn fmt_listen_duration(secs: f64) -> String {
    let secs = secs.max(0.0);
    if secs < 60.0 {
        format!("{}s", secs.round() as u64)
    } else {
        let mins = (secs / 60.0).round() as u64;
        if mins < 60 {
            format!("{mins}m")
        } else {
            format!("{}h {:02}m", mins / 60, mins % 60)
        }
    }
}

/// Formats total minutes cleanly: e.g. `"1,026 min"` or `"0.4 min"` when under 1 min.
pub fn fmt_minutes(secs: f64) -> String {
    let mins = secs.max(0.0) / 60.0;
    if mins < 1.0 && secs >= 1.0 {
        format!("{:.1} min", mins)
    } else {
        let m = mins.round() as u64;
        format!("{} min", fmt_commas(m))
    }
}

/// Formats a track listen span in history: e.g. `"2m 48s"` or `"45s"`.
pub fn fmt_span(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    if s < 60 {
        format!("{s}s")
    } else {
        format!("{}m {:02}s", s / 60, s % 60)
    }
}

pub fn fmt_commas(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        let left = s.len() - i;
        if i > 0 && left % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

pub fn fmt_relative_ts(ts: u64, now: u64) -> String {
    let offset = local_utc_offset_secs();
    let diff = now.saturating_sub(ts);
    if diff < 60 {
        "just now".into()
    } else if diff < 3600 {
        format!("{}m ago", diff / 60)
    } else if diff < 86_400 {
        let (_, _, _, hh, mm, _) = local_ymdhms_with_offset(ts, offset);
        let today = local_day_key_with_offset(now, offset);
        let day = local_day_key_with_offset(ts, offset);
        if day == today {
            format!("{}h ago · {hh:02}:{mm:02}", diff / 3600)
        } else {
            format!("Yesterday {hh:02}:{mm:02}")
        }
    } else if diff < 7 * 86_400 {
        format!("{}d ago", diff / 86_400)
    } else {
        let (_, m, d, _, _, _) = local_ymdhms_with_offset(ts, offset);
        format!("{m:02}/{d:02}")
    }
}

pub fn fmt_hour_label(hour: usize) -> String {
    match hour % 24 {
        0 => "12am".into(),
        1..=11 => format!("{hour}am"),
        12 => "12pm".into(),
        h => format!("{}pm", h - 12),
    }
}

// ---------------------------------------------------------------------------
// Storage & Locking
// ---------------------------------------------------------------------------

fn stats_path(dir: &Path) -> PathBuf {
    dir.join(".listening_stats.json")
}

fn lock_stats(dir: &Path) -> Option<fs::File> {
    let _ = fs::create_dir_all(dir);
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(".listening_stats.lock"))
        .ok()?;
    file.lock().ok()?;
    Some(file)
}

fn read_stats_unlocked(dir: &Path) -> Option<ListeningStats> {
    let path = stats_path(dir);
    let raw = fs::read_to_string(&path).ok()?;
    match serde_json::from_str::<ListeningStats>(&raw) {
        Ok(mut st) => {
            if st.hourly_secs.len() != 24 {
                st.hourly_secs.resize(24, 0.0);
            }
            st.version = STATS_VERSION;
            Some(st)
        }
        Err(_) => {
            let _ = fs::copy(&path, dir.join(".listening_stats.broken.json"));
            None
        }
    }
}

fn write_stats_unlocked(dir: &Path, st: &ListeningStats) {
    if let Ok(json) = serde_json::to_string(st) {
        let tmp = dir.join(".listening_stats.json.tmp");
        if fs::write(&tmp, json).is_ok() {
            let _ = fs::rename(tmp, stats_path(dir));
        }
    }
}

impl ListeningStats {
    pub fn new() -> Self {
        Self {
            version: STATS_VERSION,
            seeded_from_library: false,
            total_secs: 0.0,
            total_plays: 0,
            tracks: HashMap::new(),
            artists: HashMap::new(),
            albums: HashMap::new(),
            daily: BTreeMap::new(),
            hourly_secs: vec![0.0; 24],
            events: Vec::new(),
        }
    }

    /// Loads stats from disk; on very first run, seeds all-time baseline totals
    /// from existing `play_count` entries in `lib` so prior listening isn't lost.
    pub fn load_or_seed(dir: &Path, lib: &Library) -> Self {
        let _guard = lock_stats(dir);
        if let Some(st) = read_stats_unlocked(dir) {
            return st;
        }
        let mut st = Self::new();
        st.seed_from_library(lib);
        write_stats_unlocked(dir, &st);
        st
    }

    pub fn load_readonly(dir: &Path, lib: &Library) -> Self {
        if let Some(st) = read_stats_unlocked(dir) {
            return st;
        }
        let mut st = Self::new();
        st.seed_from_library(lib);
        st
    }

    /// Seeds historical all-time aggregates from `.cache_index.json` `play_count`s.
    pub fn seed_from_library(&mut self, lib: &Library) {
        if self.seeded_from_library {
            return;
        }
        for e in lib.entries.values() {
            if e.play_count == 0 {
                continue;
            }
            let plays = e.play_count as u64;
            let dur = if e.duration_sec > 0 { e.duration_sec } else { 180 };
            let secs = (plays * dur) as f64;
            let tkey = track_key(&e.title, &e.artist, Some(&e.filename));

            self.total_secs += secs;
            self.total_plays += plays;

            let ts = self.tracks.entry(tkey.clone()).or_insert_with(|| TrackStat {
                title: e.title.clone(),
                artist: clean_artist_name(&e.artist),
                album: e.album.clone(),
                filename: Some(e.filename.clone()),
                duration_sec: e.duration_sec,
                listened_secs: 0.0,
                plays: 0,
                last_played: e.last_used,
            });
            ts.listened_secs += secs;
            ts.plays += plays;
            ts.last_played = ts.last_played.max(e.last_used);
            if ts.filename.is_none() {
                ts.filename = Some(e.filename.clone());
            }

            for ar_name in extract_artists(&e.artist) {
                let akey = artist_key(&ar_name);
                let ar = self.artists.entry(akey).or_insert_with(|| ArtistStat {
                    name: ar_name.clone(),
                    listened_secs: 0.0,
                    plays: 0,
                    tracks: HashSet::new(),
                    last_played: e.last_used,
                });
                ar.name = prefer_display_name(&ar.name, &ar_name);
                ar.listened_secs += secs;
                ar.plays += plays;
                ar.tracks.insert(tkey.clone());
                ar.last_played = ar.last_played.max(e.last_used);
            }

            if let Some(alkey) = album_key(&e.artist, &e.album) {
                let al = self.albums.entry(alkey).or_insert_with(|| AlbumStat {
                    album: e.album.clone(),
                    artist: primary_artist_name(&e.artist),
                    listened_secs: 0.0,
                    plays: 0,
                    last_played: e.last_used,
                });
                al.artist = prefer_display_name(&al.artist, &primary_artist_name(&e.artist));
                al.listened_secs += secs;
                al.plays += plays;
                al.last_played = al.last_played.max(e.last_used);
            }
        }
        self.seeded_from_library = true;
    }

    /// Applies an incremental listening delta in memory.
    pub fn apply_delta(&mut self, d: &SessionDelta) {
        if d.delta_secs <= 0.0 && !d.add_play {
            return;
        }
        if self.hourly_secs.len() != 24 {
            self.hourly_secs.resize(24, 0.0);
        }

        let plays_inc = if d.add_play { 1u64 } else { 0u64 };
        let tkey = track_key(&d.title, &d.artist, Some(&d.filename));
        let clean_artist = clean_artist_name(&d.artist);

        self.total_secs += d.delta_secs;
        self.total_plays += plays_inc;

        let ts = self.tracks.entry(tkey.clone()).or_insert_with(|| TrackStat {
            title: d.title.clone(),
            artist: clean_artist.clone(),
            album: d.album.clone(),
            filename: Some(d.filename.clone()),
            duration_sec: d.duration_sec,
            listened_secs: 0.0,
            plays: 0,
            last_played: d.event_ts,
        });
        ts.title = prefer_display_name(&ts.title, &d.title);
        if !clean_artist.is_empty() {
            ts.artist = prefer_display_name(&ts.artist, &clean_artist);
        }
        if !d.album.trim().is_empty() && ts.album.trim().is_empty() {
            ts.album = d.album.clone();
        }
        ts.filename = Some(d.filename.clone());
        if d.duration_sec > 0 {
            ts.duration_sec = d.duration_sec;
        }
        ts.listened_secs += d.delta_secs;
        ts.plays += plays_inc;
        ts.last_played = ts.last_played.max(d.event_ts);

        for ar_name in extract_artists(&d.artist) {
            let akey = artist_key(&ar_name);
            let ar = self.artists.entry(akey).or_insert_with(|| ArtistStat {
                name: ar_name.clone(),
                listened_secs: 0.0,
                plays: 0,
                tracks: HashSet::new(),
                last_played: d.event_ts,
            });
            ar.name = prefer_display_name(&ar.name, &ar_name);
            ar.listened_secs += d.delta_secs;
            ar.plays += plays_inc;
            ar.tracks.insert(tkey.clone());
            ar.last_played = ar.last_played.max(d.event_ts);
        }

        if let Some(alkey) = album_key(&d.artist, &d.album) {
            let primary = primary_artist_name(&d.artist);
            let al = self.albums.entry(alkey).or_insert_with(|| AlbumStat {
                album: d.album.clone(),
                artist: primary.clone(),
                listened_secs: 0.0,
                plays: 0,
                last_played: d.event_ts,
            });
            al.artist = prefer_display_name(&al.artist, &primary);
            al.listened_secs += d.delta_secs;
            al.plays += plays_inc;
            al.last_played = al.last_played.max(d.event_ts);
        }

        let day_key = local_day_key(d.event_ts);
        let day = self.daily.entry(day_key).or_default();
        day.listened_secs += d.delta_secs;
        day.plays += plays_inc;

        let hour = local_hour(d.event_ts);
        self.hourly_secs[hour] += d.delta_secs;

        if d.total_session_secs >= MIN_HISTORY_SECS {
            if let Some(ev) = self.events.iter_mut().rev().take(16).find(|e| e.id == d.event_id) {
                ev.listened_secs = ev.listened_secs.max(d.total_session_secs);
                ev.counted_play |= d.counted_play;
                if d.duration_sec > 0 {
                    ev.duration_sec = d.duration_sec;
                }
            } else {
                self.events.push(ListenEvent {
                    id: d.event_id,
                    started_at: d.started_at,
                    title: d.title.clone(),
                    artist: clean_artist,
                    album: d.album.clone(),
                    filename: Some(d.filename.clone()),
                    duration_sec: d.duration_sec,
                    listened_secs: d.total_session_secs,
                    counted_play: d.counted_play,
                });
                if self.events.len() > MAX_EVENTS {
                    let excess = self.events.len() - MAX_EVENTS;
                    self.events.drain(0..excess);
                }
            }
        }
    }

    /// Re-reads disk under lock, applies `delta`, writes atomically, and adopts the result.
    pub fn commit_delta(&mut self, dir: &Path, delta: &SessionDelta) {
        if delta.delta_secs <= 0.0 && !delta.add_play {
            return;
        }
        let _guard = lock_stats(dir);
        let mut on_disk = read_stats_unlocked(dir).unwrap_or_else(|| self.clone());
        on_disk.apply_delta(delta);
        write_stats_unlocked(dir, &on_disk);
        *self = on_disk;
    }

    /// Looks up all-time personal stats `(listened_secs, plays)` for a given artist name.
    pub fn artist_totals(&self, name: &str, active: Option<&ActiveSession>) -> (f64, u64) {
        let key = artist_key(name);
        if key.is_empty() {
            return (0.0, 0);
        }
        let (mut secs, mut plays) = self
            .artists
            .get(&key)
            .map(|a| (a.listened_secs, a.plays))
            .unwrap_or((0.0, 0));
        if let Some(s) = active {
            if extract_artists(&s.artist).iter().any(|a| artist_key(a) == key) {
                secs += s.pending_secs();
                if s.play_counted && !s.play_flushed {
                    plays += 1;
                }
            }
        }
        (secs, plays)
    }

    /// Looks up all-time listening seconds for a library track entry.
    pub fn track_listened_secs(&self, entry: &TrackEntry, active: Option<&ActiveSession>) -> f64 {
        let key = track_key(&entry.title, &entry.artist, Some(&entry.filename));
        let mut secs = self.tracks.get(&key).map(|t| t.listened_secs).unwrap_or(0.0);
        if let Some(s) = active {
            if s.filename == entry.filename {
                secs += s.pending_secs();
            }
        }
        secs
    }

    /// Total all-time listening seconds including any live unflushed session seconds.
    pub fn live_total_secs(&self, active: Option<&ActiveSession>) -> f64 {
        self.total_secs + active.map(|s| s.pending_secs()).unwrap_or(0.0)
    }

    /// Builds a complete aggregated snapshot for the requested range & sort order,
    /// seamlessly incorporating any live unflushed `ActiveSession`.
    pub fn summarize(
        &self,
        range: StatsRange,
        sort: StatsSort,
        active: Option<&ActiveSession>,
        now: u64,
    ) -> StatsSummary {
        // Apply any live unflushed seconds on a lightweight clone so UI ticks live.
        let mut live_owned;
        let st: &ListeningStats = if let Some(s) = active {
            let pending = s.pending_secs();
            let add_play = s.play_counted && !s.play_flushed;
            if pending >= 0.5 || add_play {
                live_owned = self.clone();
                live_owned.apply_delta(&SessionDelta {
                    event_id: s.id,
                    started_at: s.started_at,
                    event_ts: now,
                    filename: s.filename.clone(),
                    title: s.title.clone(),
                    artist: s.artist.clone(),
                    album: s.album.clone(),
                    duration_sec: s.duration_sec,
                    delta_secs: pending,
                    total_session_secs: s.total_listened_secs,
                    add_play,
                    counted_play: s.play_counted,
                });
                &live_owned
            } else {
                self
            }
        } else {
            self
        };

        let offset = local_utc_offset_secs();
        let today_key = local_day_key_with_offset(now, offset);
        let today_stat = st.daily.get(&today_key).cloned().unwrap_or_default();

        // Streaks (consecutive local days with >= 30s listened or >= 1 play)
        let (current_streak_days, longest_streak_days) = compute_streaks(&st.daily, now, offset);

        // Last 14 days activity chart
        let today_days = (now as i64 + offset).div_euclid(86_400);
        let mut recent_days = Vec::with_capacity(14);
        for d in (today_days - 13)..=today_days {
            let (y, m, day) = civil_from_days(d);
            let key = format!("{y:04}-{m:02}-{day:02}");
            let ds = st.daily.get(&key);
            let secs = ds.map(|x| x.listened_secs).unwrap_or(0.0);
            let plays = ds.map(|x| x.plays).unwrap_or(0);
            let short = if d == today_days {
                "Td".to_string()
            } else {
                weekday_short(d).to_string()
            };
            recent_days.push((key, short, secs, plays));
        }

        // Range-specific aggregation
        let cutoff = match range {
            StatsRange::AllTime => None,
            StatsRange::Days30 => Some(now.saturating_sub(30 * 86_400)),
            StatsRange::Days7 => Some(now.saturating_sub(7 * 86_400)),
            StatsRange::Today => Some(local_midnight_ts(now, offset)),
        };

        let mut hourly = [0.0f64; 24];
        let (total_secs, total_plays, mut artist_rows, mut track_rows, mut album_rows, recent_events) =
            if let Some(min_ts) = cutoff {
                let mut tot_s = 0.0f64;
                let mut tot_p = 0u64;
                let mut artists: HashMap<String, ArtistStat> = HashMap::new();
                let mut tracks: HashMap<String, TrackStat> = HashMap::new();
                let mut albums: HashMap<String, AlbumStat> = HashMap::new();
                let mut evs: Vec<ListenEvent> = Vec::new();

                for ev in &st.events {
                    if ev.started_at < min_ts {
                        continue;
                    }
                    evs.push(ev.clone());
                    let plays = u64::from(ev.counted_play);
                    tot_s += ev.listened_secs;
                    tot_p += plays;

                    let h = local_hour(ev.started_at);
                    hourly[h] += ev.listened_secs;

                    let tkey = track_key(&ev.title, &ev.artist, ev.filename.as_deref());
                    let ts = tracks.entry(tkey.clone()).or_insert_with(|| TrackStat {
                        title: ev.title.clone(),
                        artist: clean_artist_name(&ev.artist),
                        album: ev.album.clone(),
                        filename: ev.filename.clone(),
                        duration_sec: ev.duration_sec,
                        listened_secs: 0.0,
                        plays: 0,
                        last_played: ev.started_at,
                    });
                    ts.listened_secs += ev.listened_secs;
                    ts.plays += plays;
                    ts.last_played = ts.last_played.max(ev.started_at);
                    if ts.filename.is_none() {
                        ts.filename = ev.filename.clone();
                    }

                    for ar_name in extract_artists(&ev.artist) {
                        let akey = artist_key(&ar_name);
                        let ar = artists.entry(akey).or_insert_with(|| ArtistStat {
                            name: ar_name.clone(),
                            listened_secs: 0.0,
                            plays: 0,
                            tracks: HashSet::new(),
                            last_played: ev.started_at,
                        });
                        ar.name = prefer_display_name(&ar.name, &ar_name);
                        ar.listened_secs += ev.listened_secs;
                        ar.plays += plays;
                        ar.tracks.insert(tkey.clone());
                        ar.last_played = ar.last_played.max(ev.started_at);
                    }

                    if let Some(alkey) = album_key(&ev.artist, &ev.album) {
                        let primary = primary_artist_name(&ev.artist);
                        let al = albums.entry(alkey).or_insert_with(|| AlbumStat {
                            album: ev.album.clone(),
                            artist: primary.clone(),
                            listened_secs: 0.0,
                            plays: 0,
                            last_played: ev.started_at,
                        });
                        al.artist = prefer_display_name(&al.artist, &primary);
                        al.listened_secs += ev.listened_secs;
                        al.plays += plays;
                        al.last_played = al.last_played.max(ev.started_at);
                    }
                }
                evs.reverse();
                evs.truncate(200);
                let a_rows = build_artist_rows(&artists, tot_s);
                let t_rows = build_track_rows(&tracks, &artists);
                let al_rows = build_album_rows(&albums, &artists);
                (tot_s, tot_p, a_rows, t_rows, al_rows, evs)
            } else {
                for (i, v) in st.hourly_secs.iter().take(24).enumerate() {
                    hourly[i] = *v;
                }
                let evs: Vec<ListenEvent> = st.events.iter().rev().take(200).cloned().collect();
                let a_rows = build_artist_rows(&st.artists, st.total_secs);
                let t_rows = build_track_rows(&st.tracks, &st.artists);
                let al_rows = build_album_rows(&st.albums, &st.artists);
                (st.total_secs, st.total_plays, a_rows, t_rows, al_rows, evs)
            };

        sort_artists(&mut artist_rows, sort);
        sort_tracks(&mut track_rows, sort);
        sort_albums(&mut album_rows, sort);

        let peak_hour = hourly
            .iter()
            .enumerate()
            .filter(|(_, &v)| v >= 1.0)
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(h, &v)| (h, v));

        StatsSummary {
            total_secs,
            total_plays,
            unique_artists: artist_rows.len(),
            unique_tracks: track_rows.len(),
            unique_albums: album_rows.len(),
            today_secs: today_stat.listened_secs,
            today_plays: today_stat.plays,
            current_streak_days,
            longest_streak_days,
            peak_hour,
            hourly_secs: hourly,
            recent_days,
            top_artists: artist_rows,
            top_tracks: track_rows,
            top_albums: album_rows,
            recent_events,
        }
    }
}

fn build_artist_rows(map: &HashMap<String, ArtistStat>, total_secs: f64) -> Vec<ArtistRow> {
    let denom = total_secs.max(1.0);
    map.values()
        .filter(|a| a.listened_secs >= 1.0 || a.plays > 0)
        .map(|a| ArtistRow {
            name: a.name.clone(),
            listened_secs: a.listened_secs,
            plays: a.plays,
            unique_tracks: a.tracks.len(),
            share_pct: (a.listened_secs / denom * 100.0).clamp(0.0, 100.0),
        })
        .collect()
}

fn canonical_artist_display(raw: &str, artists: &HashMap<String, ArtistStat>) -> String {
    let cleaned = clean_artist_name(raw);
    let key = artist_key(&cleaned);
    if let Some(ar) = artists.get(&key) {
        return ar.name.clone();
    }
    cleaned
}

fn build_track_rows(
    map: &HashMap<String, TrackStat>,
    artists: &HashMap<String, ArtistStat>,
) -> Vec<TrackRow> {
    map.values()
        .filter(|t| t.listened_secs >= 1.0 || t.plays > 0)
        .map(|t| TrackRow {
            title: t.title.clone(),
            artist: canonical_artist_display(&t.artist, artists),
            album: t.album.clone(),
            filename: t.filename.clone(),
            duration_sec: t.duration_sec,
            listened_secs: t.listened_secs,
            plays: t.plays,
        })
        .collect()
}

fn build_album_rows(
    map: &HashMap<String, AlbumStat>,
    artists: &HashMap<String, ArtistStat>,
) -> Vec<AlbumRow> {
    map.values()
        .filter(|a| a.listened_secs >= 1.0 || a.plays > 0)
        .map(|a| AlbumRow {
            album: a.album.clone(),
            artist: canonical_artist_display(&a.artist, artists),
            listened_secs: a.listened_secs,
            plays: a.plays,
        })
        .collect()
}

fn sort_artists(rows: &mut [ArtistRow], sort: StatsSort) {
    rows.sort_by(|a, b| match sort {
        StatsSort::Minutes => b
            .listened_secs
            .total_cmp(&a.listened_secs)
            .then_with(|| b.plays.cmp(&a.plays))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())),
        StatsSort::Plays => b
            .plays
            .cmp(&a.plays)
            .then_with(|| b.listened_secs.total_cmp(&a.listened_secs))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())),
    });
}

fn sort_tracks(rows: &mut [TrackRow], sort: StatsSort) {
    rows.sort_by(|a, b| match sort {
        StatsSort::Minutes => b
            .listened_secs
            .total_cmp(&a.listened_secs)
            .then_with(|| b.plays.cmp(&a.plays))
            .then_with(|| a.title.to_ascii_lowercase().cmp(&b.title.to_ascii_lowercase())),
        StatsSort::Plays => b
            .plays
            .cmp(&a.plays)
            .then_with(|| b.listened_secs.total_cmp(&a.listened_secs))
            .then_with(|| a.title.to_ascii_lowercase().cmp(&b.title.to_ascii_lowercase())),
    });
}

fn sort_albums(rows: &mut [AlbumRow], sort: StatsSort) {
    rows.sort_by(|a, b| match sort {
        StatsSort::Minutes => b
            .listened_secs
            .total_cmp(&a.listened_secs)
            .then_with(|| b.plays.cmp(&a.plays))
            .then_with(|| a.album.to_ascii_lowercase().cmp(&b.album.to_ascii_lowercase())),
        StatsSort::Plays => b
            .plays
            .cmp(&a.plays)
            .then_with(|| b.listened_secs.total_cmp(&a.listened_secs))
            .then_with(|| a.album.to_ascii_lowercase().cmp(&b.album.to_ascii_lowercase())),
    });
}

fn compute_streaks(daily: &BTreeMap<String, DayStat>, now: u64, offset_secs: i64) -> (u32, u32) {
    let mut active_days: Vec<i64> = daily
        .iter()
        .filter(|(_, d)| d.listened_secs >= 30.0 || d.plays > 0)
        .filter_map(|(k, _)| day_index_from_key(k))
        .collect();
    if active_days.is_empty() {
        return (0, 0);
    }
    active_days.sort_unstable();
    active_days.dedup();

    let mut longest = 1u32;
    let mut run = 1u32;
    for win in active_days.windows(2) {
        if win[1] == win[0] + 1 {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 1;
        }
    }

    let today = (now as i64 + offset_secs).div_euclid(86_400);
    let last = *active_days.last().unwrap();
    let current = if last == today || last == today - 1 {
        let mut cur = 1u32;
        for win in active_days.windows(2).rev() {
            if win[1] == win[0] + 1 {
                cur += 1;
            } else {
                break;
            }
        }
        cur
    } else {
        0
    };

    (current, longest)
}

// ---------------------------------------------------------------------------
// CLI printer (`itmp stats [today|7d|30d|all] [artists|tracks|albums|history]`)
// ---------------------------------------------------------------------------

pub fn print_cli_stats(dir: &Path, lib: &Library, args: &[String]) {
    let stats = ListeningStats::load_readonly(dir, lib);
    let mut range = StatsRange::AllTime;
    let mut section: Option<&str> = None;
    let mut sort = StatsSort::Minutes;

    for a in args {
        match a.to_ascii_lowercase().as_str() {
            "today" | "1d" | "day" => range = StatsRange::Today,
            "7d" | "week" | "7" => range = StatsRange::Days7,
            "30d" | "month" | "30" => range = StatsRange::Days30,
            "all" | "alltime" | "all-time" => range = StatsRange::AllTime,
            "artists" | "artist" => section = Some("artists"),
            "tracks" | "songs" | "track" => section = Some("tracks"),
            "albums" | "album" => section = Some("albums"),
            "history" | "recent" => section = Some("history"),
            "plays" | "count" => sort = StatsSort::Plays,
            "minutes" | "mins" | "time" => sort = StatsSort::Minutes,
            _ => {}
        }
    }

    let now = now_ts();
    let sum = stats.summarize(range, sort, None, now);

    println!(
        "Pear Music Listening Stats — {} (sorted by {})",
        range.label(),
        sort.label()
    );
    println!("{}", "─".repeat(66));
    println!(
        "  Listened : {} ({})    Plays : {}",
        fmt_listen_duration(sum.total_secs),
        fmt_minutes(sum.total_secs),
        fmt_commas(sum.total_plays)
    );
    println!(
        "  Library  : {} artists · {} tracks · {} albums",
        sum.unique_artists, sum.unique_tracks, sum.unique_albums
    );
    if sum.today_secs >= 1.0 || sum.current_streak_days > 0 || sum.peak_hour.is_some() {
        let mut extras = Vec::new();
        if sum.today_secs >= 1.0 {
            extras.push(format!(
                "Today: {} ({} plays)",
                fmt_listen_duration(sum.today_secs),
                sum.today_plays
            ));
        }
        if sum.current_streak_days > 0 {
            extras.push(format!(
                "Streak: {}d (best {}d)",
                sum.current_streak_days, sum.longest_streak_days
            ));
        }
        if let Some((h, _)) = sum.peak_hour {
            extras.push(format!("Peak hour: {}", fmt_hour_label(h)));
        }
        println!("  Activity : {}", extras.join("  ·  "));
    }

    let show_artists = matches!(section, None | Some("artists"));
    let show_tracks = matches!(section, None | Some("tracks"));
    let show_albums = matches!(section, Some("albums"));
    let show_history = matches!(section, Some("history")) || (section.is_none() && !sum.recent_events.is_empty());

    if show_artists {
        let limit = if section == Some("artists") { 25 } else { 8 };
        println!("\nTop Artists");
        if sum.top_artists.is_empty() {
            println!("  (no artist listens yet)");
        } else {
            let max_val = sum
                .top_artists
                .first()
                .map(|a| match sort {
                    StatsSort::Minutes => a.listened_secs,
                    StatsSort::Plays => a.plays as f64,
                })
                .unwrap_or(1.0)
                .max(1.0);
            for (i, ar) in sum.top_artists.iter().take(limit).enumerate() {
                let val = match sort {
                    StatsSort::Minutes => ar.listened_secs,
                    StatsSort::Plays => ar.plays as f64,
                };
                let bar_w = ((val / max_val) * 18.0).round() as usize;
                let bar = format!("{}{}", "█".repeat(bar_w), "░".repeat(18usize.saturating_sub(bar_w)));
                println!(
                    "  {:>2}. {:<22} {} {:>9} · {:>4} plays ({:>4.1}%)",
                    i + 1,
                    truncate_ascii(&ar.name, 22),
                    bar,
                    fmt_minutes(ar.listened_secs),
                    ar.plays,
                    ar.share_pct
                );
            }
        }
    }

    if show_tracks {
        let limit = if section == Some("tracks") { 25 } else { 8 };
        println!("\nTop Tracks");
        if sum.top_tracks.is_empty() {
            println!("  (no track listens yet)");
        } else {
            for (i, tr) in sum.top_tracks.iter().take(limit).enumerate() {
                let by = if tr.artist.is_empty() {
                    String::new()
                } else {
                    format!(" — {}", tr.artist)
                };
                println!(
                    "  {:>2}. {:<38} {:>9} · {:>4} plays",
                    i + 1,
                    truncate_ascii(&format!("{}{}", tr.title, by), 38),
                    fmt_minutes(tr.listened_secs),
                    tr.plays
                );
            }
        }
    }

    if show_albums {
        println!("\nTop Albums");
        if sum.top_albums.is_empty() {
            println!("  (no album listens yet)");
        } else {
            for (i, al) in sum.top_albums.iter().take(25).enumerate() {
                let by = if al.artist.is_empty() {
                    String::new()
                } else {
                    format!(" — {}", al.artist)
                };
                println!(
                    "  {:>2}. {:<38} {:>9} · {:>4} plays",
                    i + 1,
                    truncate_ascii(&format!("{}{}", al.album, by), 38),
                    fmt_minutes(al.listened_secs),
                    al.plays
                );
            }
        }
    }

    if show_history {
        let limit = if section == Some("history") { 30 } else { 6 };
        println!("\nRecent History");
        if sum.recent_events.is_empty() {
            println!("  (play a song to start recording live history)");
        } else {
            for ev in sum.recent_events.iter().take(limit) {
                let mark = if ev.counted_play { "●" } else { "·" };
                let by = if ev.artist.is_empty() {
                    String::new()
                } else {
                    format!(" — {}", ev.artist)
                };
                println!(
                    "  {} {:<38} {:>7}  {}",
                    mark,
                    truncate_ascii(&format!("{}{}", ev.title, by), 38),
                    fmt_span(ev.listened_secs),
                    fmt_relative_ts(ev.started_at, now)
                );
            }
        }
    }
}

fn truncate_ascii(s: &str, max: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max {
        s.to_string()
    } else if max > 1 {
        let mut out: String = chars[..max - 1].iter().collect();
        out.push('…');
        out
    } else {
        "…".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_and_deduplicates_artists() {
        assert_eq!(extract_artists("Yeat"), vec!["Yeat"]);
        assert_eq!(extract_artists("Yeat - Topic"), vec!["Yeat"]);
        assert_eq!(
            extract_artists("Travis Scott feat. Playboi Carti"),
            vec!["Travis Scott", "Playboi Carti"]
        );
        assert_eq!(
            extract_artists("Yeat, Lil Uzi Vert"),
            vec!["Yeat", "Lil Uzi Vert"]
        );
        assert_eq!(
            extract_artists("Tyler, The Creator"),
            vec!["Tyler, The Creator"]
        );
        assert_eq!(
            extract_artists("Tyler, The Creator, Kali Uchis"),
            vec!["Tyler, The Creator", "Kali Uchis"]
        );
        assert_eq!(extract_artists("Yeat feat. yeat"), vec!["Yeat"]);
        assert!(extract_artists("").is_empty());
        assert!(extract_artists("Unknown").is_empty());
    }

    #[test]
    fn merges_case_variants_and_tracks_live_session() {
        let mut st = ListeningStats::new();
        let ts = 1_796_200_000u64;
        st.apply_delta(&SessionDelta {
            event_id: 1,
            started_at: ts,
            event_ts: ts + 45,
            filename: "yeat-1.webm".into(),
            title: "Talk".into(),
            artist: "yeat".into(),
            album: "Lyfe".into(),
            duration_sec: 174,
            delta_secs: 45.0,
            total_session_secs: 45.0,
            add_play: true,
            counted_play: true,
        });
        st.apply_delta(&SessionDelta {
            event_id: 2,
            started_at: ts + 60,
            event_ts: ts + 180,
            filename: "yeat-2.webm".into(),
            title: "Out thë way".into(),
            artist: "Yeat".into(),
            album: "Lyfe".into(),
            duration_sec: 150,
            delta_secs: 120.0,
            total_session_secs: 120.0,
            add_play: true,
            counted_play: true,
        });

        let sum = st.summarize(StatsRange::AllTime, StatsSort::Minutes, None, ts + 200);
        assert_eq!(sum.total_plays, 2);
        assert!((sum.total_secs - 165.0).abs() < 0.01);
        assert_eq!(sum.top_artists.len(), 1);
        assert_eq!(sum.top_artists[0].name, "Yeat");
        assert_eq!(sum.top_artists[0].plays, 2);
        assert_eq!(sum.top_artists[0].unique_tracks, 2);
        assert_eq!(sum.top_albums.len(), 1);
        assert_eq!(sum.top_albums[0].album, "Lyfe");
        assert_eq!(sum.recent_events.len(), 2);
    }

    #[test]
    fn updates_same_event_in_place_on_incremental_flushes() {
        let mut st = ListeningStats::new();
        let ts = 1_796_200_000u64;
        // First 15s flush (not a play yet)
        st.apply_delta(&SessionDelta {
            event_id: 42,
            started_at: ts,
            event_ts: ts + 15,
            filename: "a.webm".into(),
            title: "20 Min".into(),
            artist: "Lil Uzi Vert".into(),
            album: "Luv Is Rage 2".into(),
            duration_sec: 221,
            delta_secs: 15.0,
            total_session_secs: 15.0,
            add_play: false,
            counted_play: false,
        });
        // Second flush after 35s (crosses scrobble threshold)
        st.apply_delta(&SessionDelta {
            event_id: 42,
            started_at: ts,
            event_ts: ts + 35,
            filename: "a.webm".into(),
            title: "20 Min".into(),
            artist: "Lil Uzi Vert".into(),
            album: "Luv Is Rage 2".into(),
            duration_sec: 221,
            delta_secs: 20.0,
            total_session_secs: 35.0,
            add_play: true,
            counted_play: true,
        });

        assert_eq!(st.events.len(), 1);
        assert_eq!(st.total_plays, 1);
        assert!((st.total_secs - 35.0).abs() < 0.01);
        assert!(st.events[0].counted_play);
        assert!((st.events[0].listened_secs - 35.0).abs() < 0.01);
    }

    #[test]
    fn civil_date_and_streaks_work() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_000), (2024, 10, 4));
        assert_eq!(parse_tz_offset("+0100"), Some(3600));
        assert_eq!(parse_tz_offset("-0500"), Some(-18000));

        let mut daily = BTreeMap::new();
        daily.insert("2026-11-30".into(), DayStat { listened_secs: 120.0, plays: 2 });
        daily.insert("2026-12-01".into(), DayStat { listened_secs: 300.0, plays: 4 });
        daily.insert("2026-12-02".into(), DayStat { listened_secs: 90.0, plays: 1 });
        // 2026-12-02 12:00:00 UTC
        let now = (day_index_from_key("2026-12-02").unwrap() * 86_400 + 43_200) as u64;
        let (cur, best) = compute_streaks(&daily, now, 0);
        assert_eq!(cur, 3);
        assert_eq!(best, 3);
    }

    #[test]
    fn formatting_helpers_output_clean_strings() {
        assert_eq!(fmt_listen_duration(42.0), "42s");
        assert_eq!(fmt_listen_duration(185.0), "3m");
        assert_eq!(fmt_listen_duration(3720.0), "1h 02m");
        assert_eq!(fmt_minutes(61_560.0), "1,026 min");
        assert_eq!(fmt_commas(1_234_567), "1,234,567");
    }

    #[test]
    fn seeds_from_library_and_filters_ranges_accurately() {
        let mut lib = Library::default();
        lib.entries.insert(
            "yeat-a.webm".into(),
            TrackEntry {
                filename: "yeat-a.webm".into(),
                title: "Talk".into(),
                artist: "yeat".into(),
                album: "Lyfe".into(),
                cover: None,
                duration_sec: 180,
                size_bytes: 1000,
                last_used: 1_796_000_000,
                downloaded: false,
                liked: false,
                lrc_offset_ms: 0,
                play_count: 3,
                source_id: None,
                stream: None,
                rating: 0,
                added: 0,
            },
        );
        lib.entries.insert(
            "yeat-b.webm".into(),
            TrackEntry {
                filename: "yeat-b.webm".into(),
                title: "Flawless".into(),
                artist: "Yeat".into(),
                album: "Lyfe".into(),
                cover: None,
                duration_sec: 160,
                size_bytes: 1000,
                last_used: 1_796_000_000,
                downloaded: false,
                liked: true,
                lrc_offset_ms: 0,
                play_count: 2,
                source_id: None,
                stream: None,
                rating: 0,
                added: 0,
            },
        );

        let mut st = ListeningStats::new();
        st.seed_from_library(&lib);
        assert_eq!(st.total_plays, 5);
        assert!((st.total_secs - (3.0 * 180.0 + 2.0 * 160.0)).abs() < 0.01);

        let now = 1_796_250_000u64;
        // Record a live listen today and one 10 days ago
        st.apply_delta(&SessionDelta {
            event_id: 100,
            started_at: now - 10 * 86_400,
            event_ts: now - 10 * 86_400 + 60,
            filename: "old.webm".into(),
            title: "20 Min".into(),
            artist: "Lil Uzi Vert".into(),
            album: "Luv Is Rage 2".into(),
            duration_sec: 221,
            delta_secs: 60.0,
            total_session_secs: 60.0,
            add_play: true,
            counted_play: true,
        });
        st.apply_delta(&SessionDelta {
            event_id: 101,
            started_at: now - 120,
            event_ts: now - 20,
            filename: "yeat-b.webm".into(),
            title: "Flawless".into(),
            artist: "Yeat".into(),
            album: "Lyfe".into(),
            duration_sec: 160,
            delta_secs: 100.0,
            total_session_secs: 100.0,
            add_play: true,
            counted_play: true,
        });

        let today = st.summarize(StatsRange::Today, StatsSort::Minutes, None, now);
        assert_eq!(today.total_plays, 1);
        assert!((today.total_secs - 100.0).abs() < 0.01);
        assert_eq!(today.top_artists.len(), 1);
        assert_eq!(today.top_artists[0].name, "Yeat");

        let d7 = st.summarize(StatsRange::Days7, StatsSort::Minutes, None, now);
        assert_eq!(d7.total_plays, 1);

        let d30 = st.summarize(StatsRange::Days30, StatsSort::Minutes, None, now);
        assert_eq!(d30.total_plays, 2);
        assert_eq!(d30.top_artists.len(), 2);

        let all = st.summarize(StatsRange::AllTime, StatsSort::Minutes, None, now);
        assert_eq!(all.total_plays, 7);
        assert_eq!(all.top_artists[0].name, "Yeat");
    }
}
