//! How much the rest of the world listens to a song or album.
//!
//! With a Last.fm API key configured (Settings → Connect Last.fm), the real worldwide scrobble
//! and listener counts come from `track.getInfo` / `album.getInfo`. Without one, Deezer's
//! public catalogue gives a popularity rank per song and a fan count per album; those are
//! labelled as popularity, never as plays. Lookups run one at a time on a background thread
//! and are cached on disk for a week.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    process::Command,
    sync::mpsc::{channel, Receiver, Sender},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

const TTL_SECS: u64 = 7 * 24 * 3600;
const MISS_TTL_SECS: u64 = 24 * 3600;
const UA: &str = "pear-music/0.5";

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

pub struct Listens {
    map: HashMap<String, (Option<Stat>, u64)>,
    pending: HashSet<String>,
    tx: Option<Sender<Req>>,
    rx: Option<Receiver<(String, Option<Stat>)>>,
    path: Option<PathBuf>,
    dirty: bool,
    pub enabled: bool,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn track_key(artist: &str, title: &str) -> String {
    format!("t\u{1f}{}\u{1f}{}", crate::names::norm(first_artist(artist)), crate::names::norm(title))
}

pub fn album_key(artist: &str, album: &str) -> String {
    format!("a\u{1f}{}\u{1f}{}", crate::names::norm(first_artist(artist)), crate::names::norm(album))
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
        Self { map, pending: HashSet::new(), tx: None, rx: None, path: Some(path), dirty: false, enabled: true }
    }

    fn ensure_worker(&mut self) -> &Sender<Req> {
        if self.tx.is_none() {
            let (tx, req_rx) = channel::<Req>();
            let (done_tx, rx) = channel();
            thread::spawn(move || worker(req_rx, done_tx));
            self.tx = Some(tx);
            self.rx = Some(rx);
        }
        self.tx.as_ref().unwrap()
    }

    fn get(&mut self, key: String, req: impl FnOnce(String) -> Req) -> Option<Stat> {
        if !self.enabled {
            return None;
        }
        let t = now();
        if let Some((stat, at)) = self.map.get(&key) {
            let ttl = if stat.is_some() { TTL_SECS } else { MISS_TTL_SECS };
            if t.saturating_sub(*at) < ttl {
                return stat.clone();
            }
        }
        if self.pending.insert(key.clone()) {
            let tx = self.ensure_worker();
            let _ = tx.send(req(key.clone()));
        }
        self.map.get(&key).and_then(|(s, _)| s.clone())
    }

    pub fn track(&mut self, artist: &str, title: &str) -> Option<Stat> {
        if !self.enabled || title.trim().is_empty() {
            return None;
        }
        let key = track_key(artist, title);
        let t = now();
        if let Some((stat, at)) = self.map.get(&key) {
            let ttl = if stat.is_some() { TTL_SECS } else { MISS_TTL_SECS };
            if t.saturating_sub(*at) < ttl {
                return stat.clone();
            }
        }
        let (a, tt) = (artist.to_string(), title.to_string());
        self.get(key, move |key| Req::Track { key, artist: a, title: tt })
    }

    pub fn album(&mut self, artist: &str, album: &str) -> Option<Stat> {
        if !self.enabled || album.trim().is_empty() {
            return None;
        }
        let key = album_key(artist, album);
        let t = now();
        if let Some((stat, at)) = self.map.get(&key) {
            let ttl = if stat.is_some() { TTL_SECS } else { MISS_TTL_SECS };
            if t.saturating_sub(*at) < ttl {
                return stat.clone();
            }
        }
        let (a, al) = (artist.to_string(), album.to_string());
        self.get(key, move |key| Req::Album { key, artist: a, album: al })
    }

    /// Collects finished lookups; returns true when something new arrived.
    pub fn pump(&mut self) -> bool {
        let Some(rx) = &self.rx else { return false };
        let mut got = false;
        while let Ok((key, stat)) = rx.try_recv() {
            self.pending.remove(&key);
            self.map.insert(key, (stat, now()));
            got = true;
            self.dirty = true;
        }
        if self.dirty && self.pending.is_empty() {
            self.save();
        }
        got
    }

    fn save(&mut self) {
        self.dirty = false;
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

fn worker(rx: Receiver<Req>, tx: Sender<(String, Option<Stat>)>) {
    while let Ok(req) = rx.recv() {
        let key_api = crate::scrobble::load_config().lastfm.api_key.trim().to_string();
        let (key, stat) = match req {
            Req::Track { key, artist, title } => {
                let s = (!key_api.is_empty())
                    .then(|| lastfm_track(&key_api, &artist, &title))
                    .flatten()
                    .or_else(|| deezer_track(&artist, &title));
                (key, s)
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
    let mut cmd = Command::new("curl");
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

/// 1234 -> "1,234", 1_234_567 -> "1.2M".
pub fn compact(n: u64) -> String {
    match n {
        0..=9_999 => crate::stats::fmt_commas(n),
        10_000..=999_999 => format!("{:.0}K", n as f64 / 1e3),
        1_000_000..=9_999_999 => format!("{:.1}M", n as f64 / 1e6),
        10_000_000..=999_999_999 => format!("{:.0}M", n as f64 / 1e6),
        _ => format!("{:.1}B", n as f64 / 1e9),
    }
}

impl Stat {
    /// Short label for a table cell plus a 0..1 popularity for a meter.
    pub fn cell(&self) -> (Option<String>, f32) {
        if let Some(p) = self.plays {
            let pop = ((p.max(1) as f32).log10() / 8.).clamp(0., 1.);
            return (Some(compact(p)), pop);
        }
        if let Some(r) = self.rank {
            return (None, (r as f32 / 950_000.).clamp(0.04, 1.));
        }
        (None, 0.)
    }

    /// Longer description for headers and tooltips.
    pub fn describe(&self) -> Option<String> {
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
