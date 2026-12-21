//! How much the rest of the world listens to a song or album.
//!
//! Songs get a worldwide stream count: YouTube views and SoundCloud plays of the best matching
//! upload, found with a search on each site. Spotify has no keyless play count, so it stays empty.
//! Last.fm (`track.getInfo`, with a key configured under Settings → Connect Last.fm) and Deezer's
//! popularity rank are the fallbacks; Deezer ranks are labelled as popularity, never as plays.
//! Albums use `album.getInfo` or Deezer fans. A few lookups run at a time on background threads
//! and are cached on disk for a week.

use std::{
    collections::{HashMap, HashSet},
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        mpsc::{channel, Receiver, Sender},
        Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

const TTL_SECS: u64 = 7 * 24 * 3600;
const MISS_TTL_SECS: u64 = 24 * 3600;
const UA: &str = "pear-music/0.5";
/// Layout of track entries. Version 2 added the YouTube/SoundCloud fields; older track entries
/// are looked up once more.
const STAT_VERSION: u32 = 2;
/// Upper bound for one yt-dlp search. A search that runs longer is killed and counts as no hit.
const YTDLP_TIMEOUT: Duration = Duration::from_secs(15);
const SAVE_EVERY: Duration = Duration::from_secs(15);
/// Songs looked up at the same time.
const WORKERS: usize = 3;
const TRACK_TAG: &str = "t\u{1f}";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Stat {
    /// Worldwide plays (Last.fm scrobbles).
    #[serde(default)]
    pub plays: Option<u64>,
    /// Distinct listeners (Last.fm).
    #[serde(default)]
    pub listeners: Option<u64>,
    /// Deezer popularity rank (0..~1,000,000) for songs.
    #[serde(default)]
    pub rank: Option<u64>,
    /// Deezer fans of an album.
    #[serde(default)]
    pub fans: Option<u64>,
    /// YouTube views of the best matching upload.
    #[serde(default)]
    pub youtube: Option<u64>,
    /// SoundCloud plays of the best matching upload.
    #[serde(default)]
    pub soundcloud: Option<u64>,
    /// Spotify streams. No keyless source exists, so this is never filled in today.
    #[serde(default)]
    pub spotify: Option<u64>,
    /// Layout version the entry was written with (see `STAT_VERSION`).
    #[serde(default)]
    pub v: u32,
}

#[derive(Serialize, Deserialize, Default)]
struct Disk {
    entries: HashMap<String, (Option<Stat>, u64)>,
}

#[derive(Clone)]
enum Req {
    Track { key: String, artist: String, title: String },
    Album { key: String, artist: String, album: String },
}

impl Req {
    fn key(&self) -> &str {
        match self {
            Req::Track { key, .. } | Req::Album { key, .. } => key,
        }
    }
}

/// Lookups waiting for a worker, tagged with the frame that last asked for them. The newest
/// frame's requests go first, top to bottom, so the page on screen fills in before the long
/// tail left behind by pages visited earlier.
#[derive(Default)]
struct Stack {
    reqs: Mutex<Vec<(u64, Req)>>,
    ready: Condvar,
}

impl Stack {
    fn push(&self, frame: u64, req: Req) {
        if let Ok(mut q) = self.reqs.lock() {
            q.push((frame, req));
            self.ready.notify_one();
        }
    }

    /// Marks a waiting lookup as wanted by `frame` again.
    fn bump(&self, frame: u64, key: &str) {
        if let Ok(mut q) = self.reqs.lock() {
            if let Some(r) = q.iter_mut().find(|r| r.1.key() == key) {
                r.0 = r.0.max(frame);
            }
        }
    }

    fn pop(&self) -> Option<Req> {
        let mut q = self.reqs.lock().ok()?;
        loop {
            if let Some(newest) = q.iter().map(|r| r.0).max() {
                let i = q.iter().position(|r| r.0 == newest)?;
                return Some(q.remove(i).1);
            }
            q = self.ready.wait(q).ok()?;
        }
    }
}

pub struct Listens {
    map: HashMap<String, (Option<Stat>, u64)>,
    pending: HashSet<String>,
    tx: Option<Arc<Stack>>,
    rx: Option<Receiver<(String, Option<Stat>)>>,
    path: Option<PathBuf>,
    dirty: bool,
    saved: Instant,
    /// Counts `pump` calls (once per frame), to order lookups by when they were last wanted.
    frame: u64,
    pub enabled: bool,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn track_key(artist: &str, title: &str) -> String {
    format!("{TRACK_TAG}{}\u{1f}{}", crate::names::norm(first_artist(artist)), crate::names::norm(title))
}

pub fn album_key(artist: &str, album: &str) -> String {
    format!("a\u{1f}{}\u{1f}{}", crate::names::norm(first_artist(artist)), crate::names::norm(album))
}

/// Whether a cached entry can be served as is. A track entry written before `STAT_VERSION` is
/// looked up once more; the old figures stay on screen until the new answer arrives.
fn fresh(key: &str, stat: &Option<Stat>, at: u64, t: u64) -> bool {
    let ttl = match stat {
        Some(s) if key.starts_with(TRACK_TAG) && s.v < STAT_VERSION => return false,
        Some(_) => TTL_SECS,
        None => MISS_TTL_SECS,
    };
    t.saturating_sub(at) < ttl
}

fn first_artist(a: &str) -> &str {
    let a = a.split(',').next().unwrap_or(a);
    let lower = a.to_lowercase();
    let mut end = a.len();
    for sep in [" feat", " ft.", " & ", " x "] {
        if let Some(i) = lower.find(sep) {
            end = end.min(i);
        }
    }
    a[..end].trim()
}

impl Listens {
    pub fn new(dir: &std::path::Path) -> Self {
        let path = dir.join(".meta_cache").join("listens.json");
        let map = std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Disk>(&s).ok())
            .map(|d| d.entries)
            .unwrap_or_default();
        Self { map, pending: HashSet::new(), tx: None, rx: None, path: Some(path), dirty: false, saved: Instant::now(), frame: 0, enabled: true }
    }

    fn ensure_worker(&mut self) -> &Stack {
        if self.tx.is_none() {
            let stack = Arc::new(Stack::default());
            let (done_tx, rx) = channel();
            for _ in 0..WORKERS {
                let (reqs, done) = (stack.clone(), done_tx.clone());
                thread::spawn(move || worker(&reqs, done));
            }
            self.tx = Some(stack);
            self.rx = Some(rx);
        }
        self.tx.as_ref().unwrap()
    }

    fn get(&mut self, key: String, req: impl FnOnce(String) -> Req) -> Option<Stat> {
        if !self.enabled {
            return None;
        }
        if let Some((stat, at)) = self.map.get(&key) {
            if fresh(&key, stat, *at, now()) {
                return stat.clone();
            }
        }
        let frame = self.frame;
        if self.pending.insert(key.clone()) {
            self.ensure_worker().push(frame, req(key.clone()));
        } else if let Some(stack) = &self.tx {
            stack.bump(frame, &key);
        }
        self.map.get(&key).and_then(|(s, _)| s.clone())
    }

    pub fn track(&mut self, artist: &str, title: &str) -> Option<Stat> {
        if !self.enabled || title.trim().is_empty() {
            return None;
        }
        let key = track_key(artist, title);
        let (a, tt) = (artist.to_string(), title.to_string());
        self.get(key, move |key| Req::Track { key, artist: a, title: tt })
    }

    pub fn album(&mut self, artist: &str, album: &str) -> Option<Stat> {
        if !self.enabled || album.trim().is_empty() {
            return None;
        }
        let key = album_key(artist, album);
        let (a, al) = (artist.to_string(), album.to_string());
        self.get(key, move |key| Req::Album { key, artist: a, album: al })
    }

    /// Whether a song's figures are still being looked up.
    pub fn waiting(&self, artist: &str, title: &str) -> bool {
        self.enabled && self.pending.contains(&track_key(artist, title))
    }

    /// Collects finished lookups; returns true when something new arrived.
    pub fn pump(&mut self) -> bool {
        self.frame += 1;
        let Some(rx) = &self.rx else { return false };
        let mut got = false;
        while let Ok((key, stat)) = rx.try_recv() {
            self.pending.remove(&key);
            self.map.insert(key, (stat, now()));
            got = true;
            self.dirty = true;
        }
        // Now and then on a long list too, or closing the app would lose what was found so far.
        if self.dirty && (self.pending.is_empty() || self.saved.elapsed() > SAVE_EVERY) {
            self.save();
        }
        got
    }

    fn save(&mut self) {
        self.dirty = false;
        self.saved = Instant::now();
        let Some(path) = &self.path else { return };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let disk = Disk { entries: self.map.clone() };
        if let Ok(s) = serde_json::to_string(&disk) {
            let tmp = path.with_extension("tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(tmp, path);
            }
        }
    }
}

fn worker(reqs: &Stack, tx: Sender<(String, Option<Stat>)>) {
    while let Some(req) = reqs.pop() {
        let key_api = crate::scrobble::load_config().lastfm.api_key.trim().to_string();
        let (key, stat) = match req {
            Req::Track { key, artist, title } => {
                let stat = thread::scope(|s| {
                    let youtube = s.spawn(|| youtube_views(&artist, &title));
                    let soundcloud = s.spawn(|| ytdlp_views(Site::SoundCloud, &artist, &title));
                    let base = (!key_api.is_empty())
                        .then(|| lastfm_track(&key_api, &artist, &title))
                        .flatten()
                        .or_else(|| deezer_track(&artist, &title));
                    combine_track(base, youtube.join().ok().flatten(), soundcloud.join().ok().flatten())
                });
                (key, stat)
            }
            Req::Album { key, artist, album } => {
                let s = (!key_api.is_empty())
                    .then(|| lastfm_album(&key_api, &artist, &album))
                    .flatten()
                    .or_else(|| deezer_album(&artist, &album));
                (key, s)
            }
        };
        if tx.send((key, stat)).is_err() {
            break;
        }
        // Be gentle with the public APIs.
        thread::sleep(Duration::from_millis(220));
    }
}

fn get_json(url: &str, params: &[(&str, &str)]) -> Option<Value> {
    let mut cmd = crate::proc::cmd("curl");
    cmd.args(["-sG", "--max-time", "8", "-A", UA]);
    for (k, v) in params {
        cmd.arg("--data-urlencode").arg(format!("{k}={v}"));
    }
    let out = cmd.arg(url).output().ok()?;
    serde_json::from_slice(&out.stdout).ok()
}

fn num(v: Option<&Value>) -> Option<u64> {
    let v = v?;
    v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}

fn lastfm_track(api_key: &str, artist: &str, title: &str) -> Option<Stat> {
    let title = crate::names::clean_title(title, artist);
    let v = get_json(
        "https://ws.audioscrobbler.com/2.0/",
        &[
            ("method", "track.getInfo"),
            ("api_key", api_key),
            ("artist", first_artist(artist)),
            ("track", &title),
            ("autocorrect", "1"),
            ("format", "json"),
        ],
    )?;
    let t = v.get("track")?;
    let plays = num(t.get("playcount"))?;
    Some(Stat { plays: Some(plays), listeners: num(t.get("listeners")), ..Default::default() })
}

fn lastfm_album(api_key: &str, artist: &str, album: &str) -> Option<Stat> {
    let v = get_json(
        "https://ws.audioscrobbler.com/2.0/",
        &[
            ("method", "album.getInfo"),
            ("api_key", api_key),
            ("artist", first_artist(artist)),
            ("album", album),
            ("autocorrect", "1"),
            ("format", "json"),
        ],
    )?;
    let a = v.get("album")?;
    let plays = num(a.get("playcount"))?;
    Some(Stat { plays: Some(plays), listeners: num(a.get("listeners")), ..Default::default() })
}

fn same(a: &str, b: &str) -> bool {
    let (a, b) = (crate::names::norm(a), crate::names::norm(b));
    !a.is_empty() && (a == b || a.starts_with(&b) || b.starts_with(&a))
}

fn deezer_track(artist: &str, title: &str) -> Option<Stat> {
    let artist = first_artist(artist);
    let title = crate::names::clean_title(title, artist);
    let q = format!("artist:\"{artist}\" track:\"{title}\"");
    let v = get_json("https://api.deezer.com/search", &[("q", &q), ("limit", "5")])?;
    let hit = v.get("data")?.as_array()?.iter().find(|t| {
        t.get("title_short").and_then(|x| x.as_str()).is_some_and(|x| same(x, &title))
            && t.pointer("/artist/name").and_then(|x| x.as_str()).is_some_and(|x| crate::names::same_artist(x, artist))
    })?;
    Some(Stat { rank: num(hit.get("rank")), ..Default::default() })
}

fn deezer_album(artist: &str, album: &str) -> Option<Stat> {
    let artist = first_artist(artist);
    let q = format!("artist:\"{artist}\" album:\"{album}\"");
    let v = get_json("https://api.deezer.com/search/album", &[("q", &q), ("limit", "5")])?;
    let hit = v.get("data")?.as_array()?.iter().find(|a| {
        a.get("title").and_then(|x| x.as_str()).is_some_and(|x| same(x, album))
            && a.pointer("/artist/name").and_then(|x| x.as_str()).is_some_and(|x| crate::names::same_artist(x, artist))
    })?;
    let id = hit.get("id")?.as_u64()?;
    let full = get_json(&format!("https://api.deezer.com/album/{id}"), &[])?;
    Some(Stat { fans: num(full.get("fans")), ..Default::default() })
}

#[derive(Clone, Copy)]
enum Site {
    YouTube,
    SoundCloud,
}

fn upload_query(artist: &str, title: &str) -> String {
    format!("{} - {}", first_artist(artist), crate::names::clean_title(title, artist))
}

/// YouTube views from the site's own search, several times quicker than starting yt-dlp. That is
/// the fallback for when YouTube doesn't answer.
fn youtube_views(artist: &str, title: &str) -> Option<u64> {
    match youtube_hits(&upload_query(artist, title)) {
        Some(hits) => best_views(&hits, artist, title),
        None => ytdlp_views(Site::YouTube, artist, title),
    }
}

/// The first videos YouTube finds; `None` when the answer can't be read.
fn youtube_hits(query: &str) -> Option<Vec<Hit>> {
    let body = serde_json::json!({
        "context": {"client": {"clientName": "WEB", "clientVersion": "2.20260101.00.00", "hl": "en", "gl": "US"}},
        "query": query,
        // Videos only: no channels, playlists or shorts shelves.
        "params": "EgIQAfABAQ==",
    });
    let out = crate::proc::cmd("curl")
        .args(["-s", "--compressed", "--max-time", "8", "-H", "Content-Type: application/json", "--data-raw"])
        .arg(body.to_string())
        .arg("https://www.youtube.com/youtubei/v1/search?prettyPrint=false")
        .output()
        .ok()?;
    let mut hits = Vec::new();
    collect_videos(&serde_json::from_slice(&out.stdout).ok()?, &mut hits);
    (!hits.is_empty()).then_some(hits)
}

/// Reads the `videoRenderer`s of a YouTube search answer, best three first.
fn collect_videos(v: &Value, out: &mut Vec<Hit>) {
    if out.len() >= 3 {
        return;
    }
    match v {
        Value::Object(map) => {
            if let Some(video) = map.get("videoRenderer") {
                let text = |key: &str| video.pointer(&format!("/{key}/runs/0/text")).and_then(Value::as_str);
                let Some(title) = text("title") else { return };
                let views = video.pointer("/viewCountText/simpleText").and_then(Value::as_str);
                out.push(Hit {
                    title: title.to_string(),
                    people: text("ownerText").map(str::to_string).into_iter().collect(),
                    // "33,520,569 views"
                    views: views.and_then(|s| s.chars().filter(char::is_ascii_digit).collect::<String>().parse().ok()),
                });
            } else {
                map.values().for_each(|x| collect_videos(x, out));
            }
        }
        Value::Array(list) => list.iter().for_each(|x| collect_videos(x, out)),
        _ => {}
    }
}

/// Views (YouTube) or plays (SoundCloud) of the best upload of this song, from a yt-dlp search
/// for "artist - title" over the top three hits.
fn ytdlp_views(site: Site, artist: &str, title: &str) -> Option<u64> {
    let prefix = match site {
        Site::YouTube => "ytsearch3",
        Site::SoundCloud => "scsearch3",
    };
    let query = upload_query(artist, title);
    let target = format!("{prefix}:{query}");
    let stdout = run_timed(
        crate::proc::cmd("yt-dlp").args(["--flat-playlist", "--dump-json", "--no-warnings", &target]),
        YTDLP_TIMEOUT,
    )?;
    best_views(&parse_hits(&stdout), artist, title)
}

/// Runs `cmd` and returns its stdout. The child is killed if it runs past `limit`.
fn run_timed(cmd: &mut Command, limit: Duration) -> Option<String> {
    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut pipe = child.stdout.take()?;
    // Read on another thread so a full pipe can never hold the child up.
    let reader = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = pipe.read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return reader.join().ok().map(|b| String::from_utf8_lossy(&b).into_owned()),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

/// One search hit from yt-dlp's `--dump-json` output (one JSON object per line).
#[derive(Debug, PartialEq)]
struct Hit {
    title: String,
    /// Uploader, channel and artist fields, whichever are present.
    people: Vec<String>,
    views: Option<u64>,
}

fn parse_hits(stdout: &str) -> Vec<Hit> {
    stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .filter_map(|v| {
            let title = v.get("title")?.as_str()?.to_string();
            let people = ["uploader", "channel", "artist"]
                .iter()
                .filter_map(|k| v.get(*k).and_then(|x| x.as_str()))
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string)
                .collect();
            Some(Hit { title, people, views: v.get("view_count").and_then(Value::as_u64) })
        })
        .collect()
}

/// Whether a hit is this song by this artist. Titles compare after the app's usual cleanup, so
/// "Artist - Song (Official Audio)" is "Song", while "Song (Remix)" is a different song.
fn is_match(hit: &Hit, artist: &str, title: &str) -> bool {
    let want = crate::names::title_key(title, artist);
    if want.is_empty() || crate::names::title_key(&hit.title, artist) != want {
        return false;
    }
    let artist_in_title = crate::names::split_dash(&hit.title).is_some_and(|(head, _)| crate::names::same_artist(head, artist));
    artist_in_title || hit.people.iter().any(|p| crate::names::same_artist(p, artist))
}

/// Highest view (or play) count among the hits that are this song by this artist.
fn best_views(hits: &[Hit], artist: &str, title: &str) -> Option<u64> {
    hits.iter().filter(|h| is_match(h, artist, title)).filter_map(|h| h.views).max()
}

/// Merges the Last.fm/Deezer result with the search counts. `None` when nothing was found,
/// which is cached as a miss.
fn combine_track(base: Option<Stat>, youtube: Option<u64>, soundcloud: Option<u64>) -> Option<Stat> {
    if base.is_none() && youtube.is_none() && soundcloud.is_none() {
        return None;
    }
    Some(Stat { youtube, soundcloud, v: STAT_VERSION, ..base.unwrap_or_default() })
}

/// 950 -> "950", 12_000 -> "12K", 3_400_000 -> "3.4M", 1_200_000_000 -> "1.2B".
pub fn compact(n: u64) -> String {
    if n < 1_000 {
        return n.to_string();
    }
    const UNITS: [(f64, &str); 3] = [(1e3, "K"), (1e6, "M"), (1e9, "B")];
    for (i, &(scale, suffix)) in UNITS.iter().enumerate() {
        let v = n as f64 / scale;
        let mut s = if v < 10. { format!("{v:.1}") } else { format!("{v:.0}") };
        if s.ends_with(".0") {
            s.truncate(s.len() - 2);
        }
        // Rounding up to 1000 rolls over into the next unit: 999_999 -> "1M", not "1000K".
        let rolls = i + 1 < UNITS.len() && s.parse::<f64>().is_ok_and(|x| x >= 1000.);
        if !rolls {
            return format!("{s}{suffix}");
        }
    }
    n.to_string()
}

impl Stat {
    /// Total streams from the sources that count plays per upload. Last.fm scrobbles are left
    /// out: they overlap with these.
    fn streams(&self) -> Option<u64> {
        let total = [self.youtube, self.soundcloud, self.spotify].into_iter().flatten().fold(0u64, u64::saturating_add);
        (total > 0).then_some(total)
    }

    /// The figure a song counts towards an album's total: streams, else Last.fm plays.
    pub fn total(&self) -> Option<u64> {
        self.streams().or(self.plays.filter(|p| *p > 0))
    }

    /// Short label for a table cell, plus a 0..1 popularity for the bar meter (used only when
    /// there is no label). Streams first, then Last.fm plays, then the Deezer rank.
    pub fn cell(&self) -> (Option<String>, f32) {
        if let Some(total) = self.streams() {
            return (Some(compact(total)), 0.);
        }
        if let Some(p) = self.plays {
            let pop = ((p.max(1) as f32).log10() / 8.).clamp(0., 1.);
            return (Some(compact(p)), pop);
        }
        if let Some(r) = self.rank {
            return (None, (r as f32 / 950_000.).clamp(0.04, 1.));
        }
        (None, 0.)
    }

    /// Per-source counts, e.g. "YouTube 812M · Spotify 401M · SoundCloud 2.1M · Last.fm 9.8M scrobbles".
    pub fn breakdown(&self) -> String {
        let mut parts = Vec::new();
        if let Some(v) = self.youtube {
            parts.push(format!("YouTube {}", compact(v)));
        }
        if let Some(v) = self.spotify {
            parts.push(format!("Spotify {}", compact(v)));
        }
        if let Some(v) = self.soundcloud {
            parts.push(format!("SoundCloud {}", compact(v)));
        }
        if let Some(p) = self.plays {
            parts.push(format!("Last.fm {} scrobbles", compact(p)));
        }
        parts.join(" · ")
    }

    /// Longer description for headers and tooltips.
    pub fn describe(&self) -> Option<String> {
        if self.streams().is_some() {
            return Some(self.breakdown());
        }
        if let Some(p) = self.plays {
            let mut s = format!("{} plays on Last.fm", crate::stats::fmt_commas(p));
            if let Some(l) = self.listeners {
                s.push_str(&format!(" · {} listeners", compact(l)));
            }
            return Some(s);
        }
        if let Some(f) = self.fans {
            return Some(format!("{} fans on Deezer", compact(f)));
        }
        self.rank.map(|r| format!("Popularity {} / 100 (Deezer)", (r as f32 / 9_500.).clamp(1., 100.).round()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three real yt-dlp lines for "Playboi Carti - Location", plus noise that must be skipped.
    const YT_LINES: &str = r#"{"_type": "url", "id": "39XR4EXFz5Y", "title": "Playboi Carti - Location (Audio)", "channel": "Playboi Carti", "uploader": "Playboi Carti", "view_count": 33520569}
{"_type": "url", "id": "m1", "title": "Playboi Carti - Location (Music Video)", "channel": "Masai Maple", "uploader": "Masai Maple", "view_count": 169050}
not json at all
{"_type": "url", "id": "h2", "title": "Playboi Carti - Location(432hz)", "uploader": "Katsuo's Music", "view_count": 689848}
{"_type": "url", "id": "n3", "title": "Playboi Carti - Location", "uploader": "Playboi Carti"}"#;

    fn hit(title: &str, people: &[&str], views: Option<u64>) -> Hit {
        Hit { title: title.to_string(), people: people.iter().map(|s| s.to_string()).collect(), views }
    }

    #[test]
    fn parses_yt_dlp_json_lines_and_skips_noise() {
        let hits = parse_hits(YT_LINES);
        assert_eq!(hits.len(), 4);
        assert_eq!(hits[0], hit("Playboi Carti - Location (Audio)", &["Playboi Carti", "Playboi Carti"], Some(33_520_569)));
        assert_eq!(hits[3].views, None);
    }

    #[test]
    fn reads_youtube_search_answers() {
        let video = |title: &str, owner: &str, views: &str| {
            serde_json::json!({"videoRenderer": {
                "title": {"runs": [{"text": title}]},
                "ownerText": {"runs": [{"text": owner}]},
                "viewCountText": {"simpleText": views},
            }})
        };
        let answer = serde_json::json!({"contents": {"list": [
            {"adSlotRenderer": {}},
            video("Playboi Carti - Location (Audio)", "Playboi Carti", "33,520,569 views"),
            video("Playboi Carti - Location(432hz)", "Katsuo's Music", "No views"),
        ]}});
        let mut hits = Vec::new();
        collect_videos(&answer, &mut hits);
        assert_eq!(hits[0], hit("Playboi Carti - Location (Audio)", &["Playboi Carti"], Some(33_520_569)));
        assert_eq!(hits[1].views, None);
        assert_eq!(best_views(&hits, "Playboi Carti", "Location"), Some(33_520_569));
    }

    #[test]
    fn picks_the_most_viewed_matching_upload() {
        let hits = parse_hits(YT_LINES);
        // The 689k "432hz" upload is a different title; the 33.5M official audio wins.
        assert_eq!(best_views(&hits, "Playboi Carti", "Location"), Some(33_520_569));
    }

    #[test]
    fn other_versions_and_other_artists_do_not_match() {
        let remix = hit("Playboi Carti - Location (Remix)", &["Playboi Carti"], Some(9_000_000));
        let hz = hit("Playboi Carti - Location(432hz)", &["Katsuo's Music"], Some(9_000_000));
        let cover = hit("Location", &["Random Cover Band"], Some(9_000_000));
        assert_eq!(best_views(&[remix, hz, cover], "Playboi Carti", "Location"), None);
    }

    #[test]
    fn soundcloud_upload_needs_the_artist_as_uploader() {
        let sc = parse_hits(r#"{"title": "Location", "uploader": "Playboi Carti", "view_count": 1329511}
{"title": "Playboi Carti - Location (Original)", "uploader": "Mason Graham", "artist": "Playboi Carti", "view_count": 7957200}
{"title": "Location", "uploader": "Someone Else", "view_count": 5000000}"#);
        assert_eq!(best_views(&sc, "Playboi Carti", "Location"), Some(1_329_511));
    }

    #[test]
    fn empty_title_never_matches() {
        let hits = parse_hits(YT_LINES);
        assert_eq!(best_views(&hits, "Playboi Carti", "  "), None);
    }

    #[test]
    fn compact_counts_read_like_the_brief() {
        assert_eq!(compact(0), "0");
        assert_eq!(compact(950), "950");
        assert_eq!(compact(1_000), "1K");
        assert_eq!(compact(1_234), "1.2K");
        assert_eq!(compact(12_000), "12K");
        assert_eq!(compact(999_999), "1M");
        assert_eq!(compact(2_100_000), "2.1M");
        assert_eq!(compact(3_400_000), "3.4M");
        assert_eq!(compact(10_000_000), "10M");
        assert_eq!(compact(812_000_000), "812M");
        assert_eq!(compact(1_200_000_000), "1.2B");
    }

    #[test]
    fn cell_prefers_streams_then_plays_then_rank() {
        let streams = Stat { youtube: Some(800_000_000), soundcloud: Some(2_100_000), plays: Some(9_800_000), rank: Some(500_000), ..Default::default() };
        assert_eq!(streams.cell().0.as_deref(), Some("802M"));

        // A zero total is not a stream count: fall back to Last.fm.
        let zero = Stat { youtube: Some(0), plays: Some(1_234), ..Default::default() };
        assert_eq!(zero.cell().0.as_deref(), Some("1.2K"));

        let plays = Stat { plays: Some(9_800_000), ..Default::default() };
        assert_eq!(plays.cell().0.as_deref(), Some("9.8M"));

        let rank = Stat { rank: Some(475_000), ..Default::default() };
        let (label, meter) = rank.cell();
        assert_eq!(label, None);
        assert!(meter > 0.);

        assert_eq!(Stat::default().cell(), (None, 0.));
    }

    #[test]
    fn breakdown_lists_each_source() {
        let s = Stat {
            youtube: Some(812_000_000),
            spotify: Some(401_000_000),
            soundcloud: Some(2_100_000),
            plays: Some(9_800_000),
            ..Default::default()
        };
        assert_eq!(s.breakdown(), "YouTube 812M · Spotify 401M · SoundCloud 2.1M · Last.fm 9.8M scrobbles");
        assert_eq!(s.describe().as_deref(), Some("YouTube 812M · Spotify 401M · SoundCloud 2.1M · Last.fm 9.8M scrobbles"));
    }

    #[test]
    fn old_cache_entries_still_load_and_track_entries_refetch_once() {
        // Written before the YouTube/SoundCloud/Spotify fields and the version existed.
        let old = r#"{"entries": {"t\u001fplayboicarti\u001flocation": [{"plays": null, "listeners": null, "rank": 4242, "fans": null}, 1700000000],
                                 "a\u001fplayboicarti\u001fwholelotta": [{"plays": 77, "listeners": null, "rank": null, "fans": null}, 1700000000]}}"#;
        let disk: Disk = serde_json::from_str(old).expect("old cache file parses");
        let (track_stat, at) = disk.entries.get("t\u{1f}playboicarti\u{1f}location").cloned().expect("track entry");
        let stat = track_stat.expect("some stat");
        assert_eq!(stat.rank, Some(4242));
        assert_eq!(stat.youtube, None);
        assert_eq!(stat.v, 0);
        assert!(!fresh("t\u{1f}playboicarti\u{1f}location", &Some(stat.clone()), at, at + 1), "old track entry is refetched");

        let (album_stat, album_at) = disk.entries.get("a\u{1f}playboicarti\u{1f}wholelotta").cloned().expect("album entry");
        assert!(fresh("a\u{1f}playboicarti\u{1f}wholelotta", &album_stat, album_at, album_at + 1), "albums are not refetched");

        let current = Some(Stat { v: STAT_VERSION, youtube: Some(1), ..Default::default() });
        assert!(fresh("t\u{1f}playboicarti\u{1f}location", &current, at, at + 1));
        assert!(fresh(&track_key("Playboi Carti", "Location"), &None, at, at + 60), "misses are cached for a day");
    }

    #[test]
    fn newest_page_is_looked_up_first_in_order() {
        let t = |k: &str| Req::Track { key: k.into(), artist: String::new(), title: String::new() };
        let st = Stack::default();
        st.push(1, t("old-a"));
        st.push(1, t("old-b"));
        st.push(2, t("new-a"));
        st.push(2, t("new-b"));
        let next = |st: &Stack| st.pop().map(|r| r.key().to_string()).unwrap();
        assert_eq!(next(&st), "new-a");
        assert_eq!(next(&st), "new-b");
        // Seen again on screen: jumps ahead of the rest of its old page.
        st.bump(3, "old-b");
        assert_eq!(next(&st), "old-b");
        assert_eq!(next(&st), "old-a");
    }

    #[test]
    fn combine_needs_at_least_one_figure() {
        assert_eq!(combine_track(None, None, None), None);

        let s = combine_track(Some(Stat { rank: Some(7), ..Default::default() }), Some(10), None).expect("stat");
        assert_eq!(s.youtube, Some(10));
        assert_eq!(s.soundcloud, None);
        assert_eq!(s.rank, Some(7));
        assert_eq!(s.v, STAT_VERSION);
    }

    /// Hits YouTube and SoundCloud through yt-dlp. Run with `-- --ignored`.
    #[test]
    #[ignore = "searches YouTube and SoundCloud through yt-dlp"]
    fn live_views_for_a_known_song() {
        let yt = youtube_hits(&upload_query("Playboi Carti", "Location")).and_then(|h| best_views(&h, "Playboi Carti", "Location"));
        let sc = ytdlp_views(Site::SoundCloud, "Playboi Carti", "Location");
        eprintln!("youtube={yt:?} soundcloud={sc:?}");
        assert!(yt.is_some_and(|v| v > 1_000_000));
        assert!(sc.is_some());
    }
}
