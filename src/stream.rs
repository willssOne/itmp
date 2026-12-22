//! A seekable, single-track loopback endpoint for mpv. Provider URLs and headers
//! expire and stay in memory. Only complete, validated byte ranges go to disk.
//!
//! Speed: `warm` resolves a song (and fetches its first blocks) before it is played, for the
//! first songs of a page, the song under the pointer, the next one in the queue and songs a
//! menu was opened on. YouTube is asked for the audio URL directly; yt-dlp, which takes ten
//! times as long, is the fallback. Resolved URLs are shared, so a song is only ever resolved
//! once while its URL is valid. Once a song plays, three workers pull the whole file into
//! memory, and mpv is fed from there at full speed.
use crate::{cache, devstats, proc};
use std::collections::{HashMap, VecDeque};
use std::sync::OnceLock;
use std::time::Instant;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

const BLOCK: u64 = 256 * 1024;
// One library per running player. Keep filesystem scans off the settings render path.
static USAGE: AtomicU64 = AtomicU64::new(0);
pub fn usage() -> u64 {
    USAGE.load(Ordering::Relaxed)
}

static DISK: Mutex<()> = Mutex::new(());

fn key(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))
}

pub fn prune(dir: &Path, limit: u64) -> (usize, u64, u64) {
    let _guard = DISK.lock().unwrap();
    let mut files = Vec::new();
    let mut total = 0;
    for item in fs::read_dir(dir.join("streams"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = item.path();
        let owned = path
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.split_once('-'))
            .is_some_and(|(key, n)| {
                key.len() == 64
                    && key.bytes().all(|b| b.is_ascii_hexdigit())
                    && n.parse::<u64>().is_ok()
            });
        if !owned || path.extension().is_none_or(|x| x != "chunk") {
            continue;
        }
        if let Ok(meta) = item.metadata() {
            total += meta.len();
            files.push((meta.modified().ok(), path, meta.len()));
        }
    }
    let before = total;
    let mut count = 0;
    if total > limit {
        files.sort_unstable();
        for (_, path, size) in files {
            if fs::remove_file(path).is_ok() {
                total -= size;
                count += 1;
            }
            if total <= limit {
                break;
            }
        }
    }
    USAGE.store(total, Ordering::Relaxed);
    (count, before - total, total)
}

// Plain VOD playlists only. Never pass remote playlist directives or signed
// URLs to the player. Every referenced object goes through the same cache.
#[derive(Clone)]
struct Playlist {
    manifest: String,
    segments: Vec<String>,
}

impl Playlist {
    fn parse(base: &str, data: &[u8]) -> Result<Self, String> {
        let base = url::Url::parse(base).map_err(|e| e.to_string())?;
        let mut segments = Vec::new();
        let mut manifest = String::new();
        let text = std::str::from_utf8(data).map_err(|e| e.to_string())?;
        if !text.starts_with("#EXTM3U") || !text.contains("#EXT-X-ENDLIST") {
            return Err("Expected an on-demand audio playlist".into());
        }
        for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
            let init = line
                .strip_prefix("#EXT-X-MAP:URI=\"")
                .and_then(|s| s.strip_suffix('"'));
            if let Some(remote) = init.or_else(|| (!line.starts_with('#')).then_some(line)) {
                let url = base.join(remote).map_err(|e| e.to_string())?;
                if !matches!(url.scheme(), "http" | "https") {
                    return Err("Unsupported segment URL".into());
                }
                let index = segments.len();
                segments.push(url.into());
                if init.is_some() {
                    manifest.push_str(&format!("#EXT-X-MAP:URI=\"{index}.mp4\""));
                } else {
                    manifest.push_str(&format!("{index}.mp4"));
                }
            } else if line.contains("URI=")
                || line.starts_with("#EXT-X-BYTERANGE")
                || line.starts_with("#EXT-X-STREAM-INF")
            {
                return Err("Unsupported audio playlist. Try Download.".into());
            } else if line.starts_with("#EXT") {
                manifest.push_str(line);
            }
            manifest.push('\n');
        }
        if segments.is_empty() {
            return Err("Empty audio playlist".into());
        }
        Ok(Self { manifest, segments })
    }
}

#[derive(Clone)]
struct Media {
    playlist: Option<Playlist>,
    /// Shared by every clone, so a renewed URL reaches all of them (see `renew`).
    url: Arc<Mutex<String>>,
    origin: Option<Arc<Origin>>,
    renewals: Arc<AtomicU64>,
    headers: Vec<String>,
    length: u64,
    prefix: String,
    dir: PathBuf,
    limit: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    bytes_per_sec: u64,
    /// Pause before each attempt at a range (see `fetch`).
    retry_ms: &'static [u64],
    format: String,
}

/// What a URL was resolved from, to ask for another one.
struct Origin {
    entry: cache::TrackEntry,
    source: String,
    via: Via,
}

/// Who turns a page URL into an audio URL.
#[derive(Clone, Copy, PartialEq)]
enum Via {
    /// One request to YouTube's player API, in about a tenth of the time yt-dlp takes.
    Direct,
    YtDlp,
}

/// Fresh URLs one song may ask for while it plays.
const MAX_RENEWALS: u64 = 3;

/// The YouTube client `Via::Direct` asks as (yt-dlp calls it `ios_producer`). It gets direct
/// audio URLs that need no player script and serve every byte range at once.
const IOS_PRODUCER_AGENT: &str = "com.google.ios.youtubeproducer/0.147.945 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)";

/// The video ID in a YouTube link.
fn youtube_id(source: &str) -> Option<String> {
    let url = url::Url::parse(source).ok()?;
    let host = url.host_str()?;
    let id = if host == "youtu.be" {
        url.path_segments()?.next()?.to_string()
    } else if host == "youtube.com" || host.ends_with(".youtube.com") {
        url.query_pairs().find(|(k, _)| k == "v")?.1.into_owned()
    } else {
        return None;
    };
    (id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).then_some(id)
}

/// The best audio format in a player API answer, described the way yt-dlp does (`-J`).
fn direct_info(id: &str, doc: &serde_json::Value) -> Result<serde_json::Value, String> {
    let status = &doc["playabilityStatus"];
    if status["status"] != "OK" || doc["videoDetails"]["videoId"] != id {
        return Err(status["reason"].as_str().unwrap_or("This recording is unavailable for streaming").to_owned());
    }
    let best = doc["streamingData"]["adaptiveFormats"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| f["url"].is_string() && f["mimeType"].as_str().is_some_and(|m| m.starts_with("audio/")))
        // Dubbed videos list every language; only take the original.
        .filter(|f| f["audioTrack"]["audioIsDefault"].as_bool().unwrap_or(true))
        .max_by_key(|f| f["averageBitrate"].as_u64().or_else(|| f["bitrate"].as_u64()).unwrap_or(0))
        .ok_or("No direct audio stream available. Try Download.")?;
    let number = |v: &serde_json::Value| v.as_str().and_then(|s| s.parse::<u64>().ok());
    let codec = best["mimeType"].as_str().and_then(|m| m.split("codecs=\"").nth(1)).map(|c| c.trim_end_matches('"'));
    Ok(serde_json::json!({
        "id": id,
        "extractor_key": "Youtube",
        "url": best["url"],
        "protocol": "https",
        "format_id": best["itag"].as_u64().map(|i| i.to_string()),
        "acodec": codec,
        "abr": best["averageBitrate"].as_f64().map(|b| b / 1000.),
        "filesize": number(&best["contentLength"]),
        "duration": number(&doc["videoDetails"]["lengthSeconds"]),
        "http_headers": {"User-Agent": IOS_PRODUCER_AGENT},
    }))
}

/// Recently fetched blocks, shared by every stream: a replayed or warmed song starts from memory.
struct Mem {
    map: HashMap<String, Arc<Vec<u8>>>,
    order: VecDeque<String>,
    bytes: usize,
}

const MEM_CAP: usize = 96 * 1024 * 1024;

fn mem() -> &'static Mutex<Mem> {
    static M: OnceLock<Mutex<Mem>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(Mem { map: HashMap::new(), order: VecDeque::new(), bytes: 0 }))
}

fn mem_get(key: &str) -> Option<Arc<Vec<u8>>> {
    mem().lock().ok()?.map.get(key).cloned()
}

fn mem_put(key: String, data: Arc<Vec<u8>>) {
    let Ok(mut m) = mem().lock() else { return };
    if m.map.contains_key(&key) {
        return;
    }
    m.bytes += data.len();
    m.order.push_back(key.clone());
    m.map.insert(key, data);
    while m.bytes > MEM_CAP {
        let Some(old) = m.order.pop_front() else { break };
        if let Some(d) = m.map.remove(&old) {
            m.bytes -= d.len();
        }
    }
}

/// Resolved songs: (valid until, media). Keyed by `resolve_key`.
fn resolved() -> &'static Mutex<HashMap<String, (Instant, Media)>> {
    static R: OnceLock<Mutex<HashMap<String, (Instant, Media)>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

/// One lock per song being resolved, so a warm-up and a click never run yt-dlp twice.
fn resolving(key: &str) -> Arc<Mutex<()>> {
    static G: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let mut map = G.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if map.len() > 256 {
        map.retain(|_, g| Arc::strong_count(g) > 1);
    }
    map.entry(key.to_string()).or_default().clone()
}

fn resolve_key(entry: &cache::TrackEntry) -> String {
    match entry.stream.as_deref() {
        Some("audiosearch:") | None => {
            format!("audiosearch:{}\0{}\0{}", entry.artist, entry.title, entry.duration_sec)
        }
        Some(source) => format!("{source}\0{}", entry.source_id.as_deref().unwrap_or("")),
    }
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Splits curl's stdout into `(body, Some((http_code, header_json)))`, handling curl's
/// multi-line `--write-out "\n%{http_code} %{header_json}"` trailer.
fn split_writeout(data: &[u8]) -> (&[u8], Option<(u16, &[u8])>) {
    for i in (0..data.len()).rev() {
        if data[i] != b'\n' || i + 5 >= data.len() {
            continue;
        }
        let digits = &data[i + 1..i + 4];
        if !digits.iter().all(u8::is_ascii_digit) || data[i + 4] != b' ' || data[i + 5] != b'{' {
            continue;
        }
        let code = std::str::from_utf8(digits).ok().and_then(|s| s.parse::<u16>().ok());
        if let Some(code) = code {
            return (&data[..i], Some((code, &data[i + 5..])));
        }
    }
    (data, None)
}

fn url_expire(url: &str) -> Option<u64> {
    url.split(['?', '&', '/'])
        .find_map(|part| part.strip_prefix("expire="))
        .and_then(|v| v.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u64>().ok())
}

/// How long a resolved URL stays usable: until a little before its `expire=` time (YouTube),
/// otherwise half an hour. An already-expired URL is never cached.
fn url_lifetime(url: &str) -> Duration {
    match url_expire(url) {
        Some(expire) => {
            let now = now_unix();
            if expire <= now + 120 {
                Duration::ZERO
            } else {
                Duration::from_secs((expire - now - 120).min(4 * 3600))
            }
        }
        None => Duration::from_secs(1800),
    }
}

impl Media {
    /// Drops the cached resolution for `entry`, so the next resolve asks the provider for a
    /// fresh URL (used after a cached URL stops working).
    fn forget(entry: &cache::TrackEntry) {
        if let Ok(mut r) = resolved().lock() {
            r.remove(&resolve_key(entry));
        }
    }

    /// The song's media, from the shared cache when it was resolved recently. The second value
    /// is how long yt-dlp took, or `None` when the cache had it.
    fn resolve(entry: &cache::TrackEntry, dir: PathBuf, limit: u64) -> Result<(Self, Option<Duration>), String> {
        let key = resolve_key(entry);
        let gate = resolving(&key);
        let _held = gate.lock().unwrap_or_else(|e| e.into_inner());
        let reuse = |m: &Media| {
            let mut m = m.clone();
            m.dir = dir.clone();
            m.limit = Arc::new(AtomicU64::new(limit));
            m.paused = Arc::new(AtomicBool::new(false));
            m.renewals = Arc::default();
            m
        };
        if let Some((until, m)) = resolved().lock().ok().and_then(|r| r.get(&key).cloned()) {
            if Instant::now() < until {
                devstats::RESOLVE_HITS.fetch_add(1, Ordering::Relaxed);
                return Ok((reuse(&m), None));
            }
        }
        devstats::RESOLVE_MISSES.fetch_add(1, Ordering::Relaxed);
        let t0 = Instant::now();
        let fresh = Self::resolve_fresh(entry, dir.clone(), limit);
        let took = t0.elapsed();
        devstats::event(format!("resolved '{}' in {} ms", entry.title, took.as_millis()));
        let media = fresh?;
        if let Ok(mut r) = resolved().lock() {
            let now = Instant::now();
            r.retain(|_, (until, _)| *until > now);
            let lifetime = url_lifetime(&media.current_url());
            if !lifetime.is_zero() {
                r.insert(key, (now + lifetime, media.clone()));
            }
        }
        Ok((media, Some(took)))
    }

    /// Number of blocks (or HLS segments) in the song.
    fn blocks(&self) -> usize {
        match &self.playlist {
            Some(p) => p.segments.len(),
            None => self.length.div_ceil(BLOCK) as usize,
        }
    }

    /// Start offset of block `i`, as `block` takes it.
    fn block_start(&self, i: usize) -> u64 {
        if self.playlist.is_some() { i as u64 } else { i as u64 * BLOCK }
    }

    fn resolve_fresh(entry: &cache::TrackEntry, dir: PathBuf, limit: u64) -> Result<Self, String> {
        let source = entry.stream.as_deref().ok_or("Missing source")?;
        crate::downloader::try_audio(source, &entry.title, &entry.artist, entry.duration_sec,
            |url| Self::resolve_url(entry, dir.clone(), limit, url))
    }

    /// Resolves `source` and fetches its first block. The provider can hand out a URL that then
    /// refuses to serve, so a source only counts once audio arrived. Otherwise the next way
    /// (and then the next recording, see `try_audio`) gets its turn.
    fn resolve_url(entry: &cache::TrackEntry, dir: PathBuf, limit: u64, source: &str) -> Result<Self, String> {
        let ways: &[Via] = if youtube_id(source).is_some() { &[Via::Direct, Via::YtDlp] } else { &[Via::YtDlp] };
        let mut failure = String::new();
        for via in ways {
            match Self::resolve_with(entry, dir.clone(), limit, source, *via).and_then(|m| m.block(0).map(|_| m)) {
                Ok(media) => return Ok(media),
                Err(e) => failure = e,
            }
        }
        Err(failure)
    }

    fn ask_youtube(source: &str) -> Result<serde_json::Value, String> {
        let id = youtube_id(source).ok_or("Not a YouTube link")?;
        let body = serde_json::json!({
            "context": {"client": {
                "clientName": "IOS_PRODUCER", "clientVersion": "0.147.945", "userAgent": IOS_PRODUCER_AGENT,
                "deviceMake": "Apple", "deviceModel": "iPhone16,2", "osName": "iPhone", "osVersion": "18.3.2.22D82",
                "hl": "en", "gl": "US",
            }},
            "videoId": id,
            "contentCheckOk": true,
            "racyCheckOk": true,
        });
        let out = proc::cmd("curl")
            .args([
                "-q", "-fsS", "--max-time", "5",
                "-H", "Content-Type: application/json",
                "-H", "Origin: https://www.youtube.com",
                "-H", "X-YouTube-Client-Name: 92",
                "-H", "X-YouTube-Client-Version: 0.147.945",
                "-A", IOS_PRODUCER_AGENT,
                "--data-raw", &body.to_string(),
                "https://www.youtube.com/youtubei/v1/player?prettyPrint=false",
            ])
            .output()
            .map_err(|e| format!("Cannot run curl: {e}"))?;
        let doc = serde_json::from_slice(&out.stdout).map_err(|_| "YouTube did not answer")?;
        direct_info(&id, &doc)
    }

    fn ask_ytdlp(source: &str) -> Result<serde_json::Value, String> {
        let t0 = Instant::now();
        let output = proc::cmd("yt-dlp")
            .args([
                "--ignore-config",
                "--no-playlist",
                "--socket-timeout",
                "10",
                "--retries",
                "1",
                "-f",
                "bestaudio[protocol=https]/bestaudio[protocol=http]/bestaudio[protocol^=m3u8]/best[protocol=https]",
                "-J",
                "--",
                source,
            ])
            .output()
            .map_err(|e| format!("Cannot run yt-dlp: {e}"))?;
        devstats::ytdlp(source, t0.elapsed());
        if !output.status.success() || output.stdout.trim_ascii() == b"null" {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(stderr.lines().rev().find(|line| line.starts_with("ERROR:"))
                .unwrap_or("This recording is unavailable for streaming").to_owned());
        }
        serde_json::from_slice(&output.stdout).map_err(|_| "No direct audio stream available. Try Download.".into())
    }

    fn resolve_with(entry: &cache::TrackEntry, dir: PathBuf, limit: u64, source: &str, via: Via) -> Result<Self, String> {
        let info = match via {
            Via::Direct => Self::ask_youtube(source)?,
            Via::YtDlp => Self::ask_ytdlp(source)?,
        };
        let id = info["id"].as_str().ok_or("Missing recording ID")?;
        if entry
            .source_id
            .as_deref()
            .is_some_and(|expected| id != expected)
        {
            return Err("The provider returned a different recording".into());
        }
        let headers = info["http_headers"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(k, _)| {
                matches!(
                    k.to_ascii_lowercase().as_str(),
                    "user-agent" | "referer" | "origin" | "accept" | "accept-language"
                )
            })
            .filter_map(|(k, v)| Some(format!("{k}: {}", v.as_str()?)))
            .collect();
        let mut media = Self {
            playlist: None,
            url: Arc::new(Mutex::new(info["url"].as_str().ok_or("No audio URL")?.into())),
            origin: Some(Arc::new(Origin { entry: entry.clone(), source: source.into(), via })),
            renewals: Arc::default(),
            headers,
            length: info["filesize"].as_u64().unwrap_or_default(),
            bytes_per_sec: 0,
            prefix: String::new(),
            dir,
            limit: Arc::new(AtomicU64::new(limit)),
            paused: Arc::new(AtomicBool::new(false)),
            retry_ms: if via == Via::Direct { &[0, 300] } else { &[0, 500, 1200, 2600] },
            format: format!(
                "{} {} {}",
                info["format_id"].as_str().unwrap_or("?"),
                info["acodec"].as_str().unwrap_or("?"),
                info["abr"].as_f64().map(|k| format!("{k:.0} kbps")).unwrap_or_default()
            ),
        };
        if info["protocol"]
            .as_str()
            .is_some_and(|p| p.starts_with("m3u8"))
        {
            let playlist = {
                let url = media.current_url();
                Playlist::parse(&url, &media.object(&url)?)?
            };
            media.prefix = key(&format!(
                "hls:{}:{id}:{}:{}",
                info["extractor_key"], info["format_id"], playlist.manifest
            ));
            media.playlist = Some(playlist);
            return Ok(media);
        }
        if media.length == 0 {
            media.length = media.fetch(0, 0)?.0;
        }
        let duration = info["duration"]
            .as_f64()
            .unwrap_or(entry.duration_sec as f64);
        media.bytes_per_sec = if duration > 0.0 {
            (media.length as f64 / duration) as u64
        } else {
            32000
        };
        media.prefix = key(&format!(
            "{}:{id}:{}:{}:{}",
            info["extractor_key"], info["format_id"], info["acodec"], media.length
        ));
        Ok(media)
    }

    fn request(&self, size: u64) -> std::process::Command {
        let mut cmd = proc::cmd("curl");
        cmd.args([
            "-q",
            "-fsSL",
            "--proto",
            "=https,http",
            "--max-time",
            "20",
            "--max-filesize",
            &size.to_string(),
        ]);
        for h in &self.headers {
            cmd.arg("-H").arg(h);
        }
        cmd
    }

    fn current_url(&self) -> String {
        self.url.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Replaces a URL that stopped serving. YouTube sometimes cuts one off after the first
    /// megabyte, and URLs die when the network address changes. The new one must be for the
    /// very same file, so playback carries on at the same byte.
    fn renew(&self, dead: &str) -> Result<(), String> {
        let refused = || "Source did not serve the requested audio range".to_string();
        let origin = self.origin.as_ref().filter(|_| self.playlist.is_none()).ok_or_else(refused)?;
        // Held while resolving: the other workers wait for the new URL instead of asking too.
        let mut url = self.url.lock().unwrap_or_else(|e| e.into_inner());
        if *url != dead {
            return Ok(());
        }
        if self.renewals.fetch_add(1, Ordering::Relaxed) >= MAX_RENEWALS {
            return Err(refused());
        }
        let fresh = Self::resolve_with(&origin.entry, self.dir.clone(), 0, &origin.source, origin.via)?;
        if fresh.prefix != self.prefix {
            return Err(refused());
        }
        *url = fresh.current_url();
        devstats::event(format!("renewed the URL of '{}'", origin.entry.title));
        Ok(())
    }

    /// `block`, with a fresh URL if the current one gave up.
    fn block_renewing(&self, start: u64) -> Result<Arc<Vec<u8>>, String> {
        loop {
            let url = self.current_url();
            match self.block(start) {
                Ok(data) => return Ok(data),
                Err(_) => self.renew(&url)?,
            }
        }
    }

    fn object(&self, url: &str) -> Result<Vec<u8>, String> {
        let output = self
            .request(8 * 1024 * 1024)
            .args(["--", url])
            .output()
            .map_err(|e| e.to_string())?;
        if !output.status.success() || output.stdout.is_empty() {
            return Err("Failed to fetch audio segment".into());
        }
        Ok(output.stdout)
    }

    /// One range request. The bool says whether retrying the same URL can help (transient
    /// throttling/network errors) rather than the URL having expired or ignoring ranges.
    fn fetch_once(&self, start: u64, end: u64, size: u64) -> Result<(u64, Vec<u8>), (String, bool)> {
        let url = self.current_url();
        let mut cmd = self.request(size);
        cmd.args([
            "--range",
            &format!("{start}-{end}"),
            "--write-out",
            "\n%{http_code} %{header_json}",
        ]);
        let out = cmd
            .args(["--", &url])
            .output()
            .map_err(|e| (e.to_string(), true))?;
        // curl writes `\n<code> <header_json>` after the body; header_json is multi-line, so
        // find the status marker rather than assuming the last newline starts it.
        let (body, status) = split_writeout(&out.stdout);
        let code = status.map_or(0, |(code, _)| code);
        if out.status.success() && code == 206 && body.len() == size as usize {
            let raw_headers = status.map_or(&[][..], |(_, headers)| headers);
            let headers: serde_json::Value =
                serde_json::from_slice(raw_headers).map_err(|e| (e.to_string(), false))?;
            let total = headers["content-range"][0]
                .as_str()
                .and_then(|s| s.strip_prefix(&format!("bytes {start}-{end}/")))
                .and_then(|s| s.parse::<u64>().ok())
                .filter(|&n| n > end && (self.length == 0 || n == self.length))
                .ok_or(("Invalid audio range".to_string(), false))?;
            return Ok((total, body.to_vec()));
        }
        let expired = url_expire(&url).is_some_and(|expire| expire <= now_unix() + 2);
        let retryable = !expired
            && (code == 0 || matches!(code, 403 | 408 | 425 | 429 | 500..=599));
        Err(("Source did not serve the requested audio range".into(), retryable))
    }

    fn fetch(&self, start: u64, end: u64) -> Result<(u64, Vec<u8>), String> {
        let size = end - start + 1;
        // Googlevideo can briefly reject a URL from the default clients while it propagates
        // (~4 s); retry transient failures until it is accepted.
        let mut failure = String::new();
        for delay in self.retry_ms {
            thread::sleep(Duration::from_millis(*delay));
            match self.fetch_once(start, end, size) {
                Ok(result) => return Ok(result),
                Err((error, true)) => failure = error,
                Err((error, false)) => return Err(error),
            }
        }
        Err(failure)
    }

    fn block(&self, start: u64) -> Result<Arc<Vec<u8>>, String> {
        let index = if self.playlist.is_some() { start } else { start / BLOCK } as usize;
        let name = format!("{}-{start}", self.prefix);
        if let Some(data) = mem_get(&name) {
            devstats::block(&self.prefix, index, data.len(), None);
            return Ok(data);
        }
        let folder = self.dir.join("streams");
        let path = folder.join(format!("{name}.chunk"));
        let size = self.length.saturating_sub(start).min(BLOCK);
        let max = if self.playlist.is_some() {
            8 * 1024 * 1024
        } else {
            size
        };
        if let Ok(mut file) = fs::File::open(&path) {
            let mut data = Vec::new();
            if Read::by_ref(&mut file)
                .take(max + 1)
                .read_to_end(&mut data)
                .is_ok()
                && !data.is_empty()
                && data.len() as u64 <= max
                && (self.playlist.is_some() || data.len() as u64 == size)
            {
                let _ = file.set_modified(std::time::SystemTime::now());
                let data = Arc::new(data);
                devstats::block(&self.prefix, index, data.len(), None);
                mem_put(name, data.clone());
                return Ok(data);
            }
        }
        let t0 = Instant::now();
        let data = if let Some(playlist) = &self.playlist {
            self.object(
                playlist
                    .segments
                    .get(start as usize)
                    .ok_or("Missing segment")?,
            )?
        } else {
            self.fetch(start, start + size - 1)?.1
        };
        devstats::block(&self.prefix, index, data.len(), Some(t0.elapsed()));
        if self.limit.load(Ordering::Relaxed) >= data.len() as u64
            && fs::create_dir_all(folder).is_ok()
        {
            let tmp = path.with_extension(format!("{}.{index}.tmp", std::process::id()));
            {
                let _guard = DISK.lock().unwrap();
                if fs::write(&tmp, &data).is_err() || fs::rename(&tmp, path).is_err() {
                    let _ = fs::remove_file(tmp);
                }
            }
            prune(&self.dir, self.limit.load(Ordering::Relaxed));
        }
        let data = Arc::new(data);
        mem_put(name, data.clone());
        Ok(data)
    }

    fn serve(&self, mut socket: TcpStream, route: &str, stop: &AtomicBool) -> io::Result<()> {
        socket.set_read_timeout(Some(Duration::from_secs(3)))?;
        socket.set_write_timeout(Some(Duration::from_secs(2)))?;
        // Bound the kernel queue too, so pausing mpv stops upstream requests.
        socket2::SockRef::from(&socket).set_send_buffer_size(32768)?;
        let mut lines = BufReader::new((&socket).take(8192)).lines();
        let Some(Ok(line)) = lines.next() else {
            return Ok(());
        };
        let Some(resource) = line
            .strip_prefix("GET ")
            .and_then(|l| l.strip_suffix(" HTTP/1.1"))
            .and_then(|l| l.strip_prefix(route))
        else {
            return Ok(());
        };
        let object = if let Some(playlist) = &self.playlist {
            if resource == "/index.m3u8" {
                Some(playlist.manifest.as_bytes().to_vec())
            } else {
                let Some(index) = resource
                    .strip_prefix('/')
                    .and_then(|s| s.strip_suffix(".mp4"))
                    .and_then(|s| s.parse::<usize>().ok())
                    .filter(|&i| i < playlist.segments.len())
                else {
                    return Ok(());
                };
                Some(self.block(index as u64).map_err(io::Error::other)?.to_vec())
            }
        } else if resource.is_empty() {
            None
        } else {
            return Ok(());
        };
        let length = object.as_ref().map_or(self.length, |s| s.len() as u64);
        let mut pos = 0;
        let mut end = length - 1;
        let mut partial = false;
        for line in lines {
            let line = line?.to_ascii_lowercase();
            if line.is_empty() {
                break;
            }
            if let Some(range) = line.strip_prefix("range: bytes=") {
                let Some((a, b)) = range.split_once('-') else {
                    return Ok(());
                };
                pos = a.parse().unwrap_or(length);
                end = b.parse::<u64>().unwrap_or(end).min(end);
                partial = true;
            }
        }
        if pos > end {
            return write!(
                socket,
                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\n\r\n",
                length
            );
        }
        if partial {
            write!(
                socket,
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {pos}-{end}/{}\r\n",
                length
            )?;
        } else {
            write!(socket, "HTTP/1.1 200 OK\r\n")?;
        }
        let mime = if resource == "/index.m3u8" {
            "application/vnd.apple.mpegurl"
        } else {
            "application/octet-stream"
        };
        write!(socket,
            "Content-Type: {mime}\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            end-pos+1
        )?;
        if let Some(data) = object {
            return socket.write_all(&data[pos as usize..=end as usize]);
        }
        // Blocks come from memory (the prefetcher fills it), so send as fast as mpv reads.
        let initial = pos;
        while pos <= end && !stop.load(Ordering::Relaxed) {
            if pos > initial && self.paused.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(100));
                continue;
            }
            let offset = pos % BLOCK;
            let block = self.block_renewing(pos - offset).map_err(io::Error::other)?;
            let n = (block.len() as u64 - offset).min(end - pos + 1);
            let mut remaining = &block[offset as usize..(offset + n) as usize];
            while !remaining.is_empty() && !stop.load(Ordering::Relaxed) {
                let packet = &remaining[..remaining.len().min(8192)];
                match socket.write(packet) {
                    Ok(0) => return Ok(()),
                    Ok(sent) => remaining = &remaining[sent..],
                    // A paused player stops reading. Keep this range open until resume or skip.
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                        ) =>
                    {
                        continue
                    }
                    Err(e) => return Err(e),
                }
            }
            pos += n;
        }
        Ok(())
    }
}

pub struct Stream {
    pub url: PathBuf,
    stop: Arc<AtomicBool>,
    limit: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Stream {
    pub fn set_limit(&self, limit: u64) {
        self.limit.store(limit, Ordering::Relaxed);
    }
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }

    pub fn open(entry: &cache::TrackEntry, dir: PathBuf, limit: u64) -> Result<Self, String> {
        let t0 = Instant::now();
        let (mut media, mut resolve) = Media::resolve(entry, dir.clone(), limit)?;
        if media.block(0).is_err() {
            // The cached URL stopped working (it is tied to this network address, for example).
            // A fresh resolve has already fetched the first block when it succeeds.
            Media::forget(entry);
            (media, resolve) = Media::resolve(entry, dir, limit)?;
        }
        devstats::set_stream(devstats::StreamInfo {
            title: entry.title.clone(),
            source: entry.source_id.clone().or_else(|| entry.stream.clone()).unwrap_or_default(),
            format: media.format.clone(),
            length: media.length,
            bytes_per_sec: media.bytes_per_sec,
            ready: vec![false; media.blocks()],
            start_ms: 0,
            resolve_ms: resolve.map(|d| d.as_millis() as u64).unwrap_or(0),
            complete_ms: None,
            opened: Some(t0),
            prefix: media.prefix.clone(),
        });
        media.block(0)?;
        let start_ms = t0.elapsed().as_millis() as u64;
        devstats::set_start(start_ms);
        devstats::event(format!(
            "play '{}': first audio in {start_ms} ms ({})",
            entry.title,
            if resolve.is_some() { "resolved now" } else { "was warm" }
        ));
        Self::listen(media).map_err(|e| e.to_string())
    }

    fn listen(media: Media) -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let mut token = [0; 16];
        getrandom::getrandom(&mut token).map_err(|e| io::Error::other(e.to_string()))?;
        let route = format!("/{:032x}", u128::from_le_bytes(token));
        let suffix = if media.playlist.is_some() {
            "/index.m3u8"
        } else {
            ""
        };
        let url = format!("http://{}{route}{suffix}", listener.local_addr()?);
        let stop = Arc::new(AtomicBool::new(false));
        let handle = Self {
            url: url.into(),
            stop: stop.clone(),
            limit: media.limit.clone(),
            paused: media.paused.clone(),
        };
        let media = Arc::new(media);
        prefetch(media.clone(), stop.clone());
        thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((socket, _)) => {
                        let (media, stop, route) = (media.clone(), stop.clone(), route.clone());
                        thread::spawn(move || {
                            let _ = media.serve(socket, &route, &stop);
                        });
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5))
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(handle)
    }
}

/// Pulls every block of `media` into memory with three parallel workers, in playback order,
/// until the stream is closed.
fn prefetch(media: Arc<Media>, stop: Arc<AtomicBool>) {
    let next = Arc::new(AtomicU64::new(1));
    let total = media.blocks() as u64;
    for _ in 0..3 {
        let (media, stop, next) = (media.clone(), stop.clone(), next.clone());
        thread::spawn(move || loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= total || stop.load(Ordering::Relaxed) {
                break;
            }
            if let Err(e) = media.block_renewing(media.block_start(i as usize)) {
                devstats::event(format!("prefetch block {i} failed: {e}"));
                // Don't reuse this URL the next time the song is played.
                if let Ok(mut r) = resolved().lock() {
                    r.retain(|_, (_, m)| m.prefix != media.prefix);
                }
            }
        });
    }
}

/// Resolves a song and fetches its first blocks in the background, so pressing play on it
/// starts at once. Cheap to call repeatedly: work already done or in flight is skipped.
pub fn warm(entry: cache::TrackEntry, dir: PathBuf, limit: u64) {
    static IN_FLIGHT: Mutex<Vec<String>> = Mutex::new(Vec::new());
    if entry.stream.is_none() {
        return;
    }
    let key = resolve_key(&entry);
    if resolved().lock().is_ok_and(|r| r.get(&key).is_some_and(|(until, _)| *until > Instant::now())) {
        return;
    }
    {
        let Ok(mut busy) = IN_FLIGHT.lock() else { return };
        // A few at a time: warming must never slow down what is playing. Leaves room for the
        // song under the pointer while a page's first songs are still loading.
        if busy.contains(&key) || busy.len() >= 8 {
            return;
        }
        busy.push(key.clone());
    }
    devstats::WARMS.fetch_add(1, Ordering::Relaxed);
    thread::spawn(move || {
        let t0 = Instant::now();
        let res = Media::resolve(&entry, dir, limit).and_then(|(media, _)| {
            if media.blocks() > 1 {
                media.block_renewing(media.block_start(1))?;
            }
            Ok(())
        });
        match res {
            Ok(()) => devstats::event(format!("warmed '{}' in {} ms", entry.title, t0.elapsed().as_millis())),
            Err(e) => devstats::event(format!("warm '{}' failed: {e}", entry.title)),
        }
        if let Ok(mut busy) = IN_FLIGHT.lock() {
            busy.retain(|k| k != &key);
        }
    });
}

/// The library entry a stream of `job` gets (see `request_stream`), for `warm`.
pub fn entry_for(job: &crate::Job) -> cache::TrackEntry {
    cache::TrackEntry {
        filename: format!("{}.stream", stem(job)),
        title: job.title.clone(),
        artist: job.artist.clone(),
        album: job.album.clone(),
        duration_sec: job.duration_sec,
        source_id: job.source_id.clone(),
        stream: Some(job.source.clone()),
        size_bytes: 0,
        cover: None,
        liked: false,
        downloaded: false,
        play_count: 0,
        last_used: 0,
        lrc_offset_ms: 0,
        rating: 0,
        added: cache::now_ts(),
    }
}

fn stem(job: &crate::Job) -> String {
    let identity = if job.source == "audiosearch:" {
        format!(
            "{}\0{}\0{}\0{}",
            job.artist, job.title, job.album, job.duration_sec
        )
    } else {
        job.source.clone()
    };
    key(&identity)
}

fn promote(lib: &mut cache::Library, old: &str, file: &str) {
    if !lib.entries.contains_key(file) {
        return;
    }
    let Some(previous) = lib.entries.remove(old) else {
        return;
    };
    let saved = lib.entries.get_mut(file).unwrap();
    saved.liked |= previous.liked;
    saved.play_count = saved.play_count.saturating_add(previous.play_count);
    saved.lrc_offset_ms = previous.lrc_offset_ms;
    saved.rating = saved.rating.max(previous.rating);
    if previous.added > 0 {
        saved.added = previous.added;
    }
    for playlist in &mut lib.playlists {
        if playlist.tracks.iter().any(|t| t == file) {
            playlist.tracks.retain(|t| t != old);
        } else {
            for track in &mut playlist.tracks {
                if track == old {
                    *track = file.into();
                }
            }
        }
    }
    for track in &mut lib.ui.hidden {
        if track == old {
            *track = file.into();
        }
    }
}

impl crate::App {
    pub(super) fn stream_downloaded(&mut self, job: &crate::Job, file: &str) {
        // The album isn't always the one it was saved with: it can be filled in later.
        let old = format!("{}.stream", stem(job));
        let old = if self.lib.entries.contains_key(&old) {
            old
        } else {
            let same = self.lib.entries.values().find(|e| {
                e.stream.as_ref() == Some(&job.source)
                    && e.title == job.title
                    && e.artist == job.artist
                    && e.duration_sec == job.duration_sec
            });
            let Some(e) = same else { return };
            e.filename.clone()
        };
        // The album art found for the stream beats the frame of the video it was downloaded from.
        let art = self.lib.entries.get(&old).and_then(|e| e.cover.clone());
        let art = art.and_then(|art| {
            let name = Path::new(file).with_extension("jpg").to_string_lossy().into_owned();
            fs::rename(self.dir.join(art), self.dir.join(&name)).is_ok().then_some(name)
        });
        self.edit(|lib| {
            promote(lib, &old, file);
            if let (Some(e), Some(art)) = (lib.entries.get_mut(file), art) {
                e.cover = Some(art);
            }
        });
        for track in self
            .queue
            .iter_mut()
            .chain(&mut self.upcoming)
            .chain(&mut self.play_context)
            .chain(&mut self.history)
            .chain(self.player.current_file.iter_mut())
        {
            if track == &old {
                *track = file.into();
            }
        }
    }

    pub(super) fn request_stream(&mut self, job: crate::Job) {
        let file = format!("{}.stream", stem(&job));
        let art = crate::songart::Want::new(file.clone(), &job);
        self.edit(|lib| {
            let entry = lib
                .entries
                .entry(file.clone())
                .or_insert_with(|| cache::TrackEntry {
                    filename: file.clone(),
                    title: job.title,
                    artist: job.artist,
                    album: job.album,
                    duration_sec: job.duration_sec,
                    source_id: job.source_id,
                    stream: Some(job.source),
                    size_bytes: 0,
                    cover: None,
                    rating: 0,
                    added: cache::now_ts(),
                    liked: false,
                    downloaded: false,
                    play_count: 0,
                    last_used: cache::now_ts(),
                    lrc_offset_ms: 0,
                });
            entry.liked |= job.liked;
            if let Some(name) = job.playlist {
                cache::add_track_to_playlist(lib, &name, &file);
            }
        });
        if self.lib.entries.get(&file).is_some_and(|e| e.cover.is_none()) {
            crate::songart::fetch(&self.dir, vec![art], self.tx.clone());
        }
        self.rebuild_track_list();
        if let Some(next) = job.enqueue {
            self.enqueue(&file, next);
        } else {
            self.play_filename(&file, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chunks_share_the_playback_limit_and_leave_downloads_alone() {
        let dir = std::env::temp_dir().join(format!("pear-eviction-{}", std::process::id()));
        let folder = dir.join("streams");
        fs::create_dir_all(&folder).unwrap();
        let old = folder.join(format!("{}-0.chunk", key("one")));
        let new = folder.join(format!("{}-0.chunk", key("two")));
        fs::write(&old, [0; 64]).unwrap();
        fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH)
            .unwrap();
        fs::write(&new, [0; 64]).unwrap();
        fs::write(folder.join("other.chunk"), [0; 64]).unwrap();
        fs::write(dir.join("cached.opus"), [0; 32]).unwrap();
        let mut lib = cache::load_and_sync_library(&dir);
        assert_eq!(cache::prune_lru(&dir, &mut lib, 96), (1, 64));
        assert!(new.exists() && !old.exists() && folder.join("other.chunk").exists());
        assert!(lib.entries.contains_key("cached.opus"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn playlist_rewrites_signed_urls_and_rejects_unsupported_inputs() {
        let list = Playlist::parse(
            "https://example.com/song/master.m3u8",
            b"#EXTM3U\n#EXT-X-MAP:URI=\"init?secret\"\n#EXTINF:4,\none?secret\n#EXT-X-ENDLIST",
        )
        .unwrap();
        assert_eq!(list.segments[1], "https://example.com/song/one?secret");
        assert!(!list.manifest.contains("secret"));
        assert!(list.manifest.contains("1.mp4"));
        assert!(Playlist::parse(
            "https://example.com/",
            b"#EXTM3U\nfile:///wrong\n#EXT-X-ENDLIST"
        )
        .is_err());
    }

    #[test]
    fn finds_the_video_id_of_youtube_links_only() {
        for yes in ["https://music.youtube.com/watch?v=mjcX-5lKdeg", "https://www.youtube.com/watch?list=x&v=mjcX-5lKdeg", "https://youtu.be/mjcX-5lKdeg?t=3"] {
            assert_eq!(youtube_id(yes).as_deref(), Some("mjcX-5lKdeg"), "{yes}");
        }
        for no in ["https://soundcloud.com/youtube.com/x", "https://notyoutube.com/watch?v=mjcX-5lKdeg", "https://youtube.com/watch?v=short", "ytsearch1:a song"] {
            assert_eq!(youtube_id(no), None, "{no}");
        }
    }

    #[test]
    fn direct_answers_pick_the_best_original_audio() {
        let format = |itag: u64, mime: &str, rate: u64| serde_json::json!({
            "itag": itag, "mimeType": mime, "averageBitrate": rate, "contentLength": "4025466", "url": format!("https://host/{itag}"),
        });
        let mut dubbed = format(141, "audio/mp4; codecs=\"mp4a.40.2\"", 256_000);
        dubbed["audioTrack"] = serde_json::json!({"audioIsDefault": false});
        let mut no_url = format(251, "audio/webm; codecs=\"opus\"", 160_000);
        no_url.as_object_mut().unwrap().remove("url");
        let mut doc = serde_json::json!({
            "playabilityStatus": {"status": "OK"},
            "videoDetails": {"videoId": "mjcX-5lKdeg", "lengthSeconds": "236"},
            "streamingData": {"adaptiveFormats": [
                format(137, "video/mp4; codecs=\"avc1\"", 4_000_000), format(139, "audio/mp4; codecs=\"mp4a.40.5\"", 48_827),
                format(140, "audio/mp4; codecs=\"mp4a.40.2\"", 129_562), dubbed, no_url,
            ]},
        });
        let info = direct_info("mjcX-5lKdeg", &doc).unwrap();
        assert_eq!((&info["format_id"], &info["acodec"], &info["filesize"], &info["duration"], &info["url"]),
            (&"140".into(), &"mp4a.40.2".into(), &4_025_466.into(), &236.into(), &"https://host/140".into()));
        assert!(direct_info("other-video", &doc).is_err());
        doc["playabilityStatus"] = serde_json::json!({"status": "UNPLAYABLE", "reason": "This video is not available"});
        assert_eq!(direct_info("mjcX-5lKdeg", &doc), Err("This video is not available".into()));
    }

    #[test]
    fn writeout_trailer_splits_body_and_status_json() {
        let mut data = b"audio\nbytes".to_vec();
        data.extend_from_slice(b"\n206 {\n\"content-range\": [\"bytes 0-9/10\"]\n}");
        let (body, status) = split_writeout(&data);
        assert_eq!(body, b"audio\nbytes");
        let (code, json) = status.expect("status trailer");
        assert_eq!(code, 206);
        let headers: serde_json::Value = serde_json::from_slice(json).unwrap();
        assert_eq!(headers["content-range"][0], "bytes 0-9/10");
        assert_eq!(split_writeout(b"no trailer here"), (b"no trailer here".as_slice(), None));
    }

    #[test]
    fn resolved_url_lifetime_follows_expiry_and_rejects_stale_urls() {
        assert_eq!(url_expire("https://host/videoplayback?expire=12345&id=x"), Some(12345));
        assert_eq!(url_expire("https://host/videoplayback"), None);
        let now = now_unix();
        assert!(url_lifetime(&format!("https://host/v?expire={}", now.saturating_sub(10))).is_zero());
        let life = url_lifetime(&format!("https://host/v?expire={}", now + 600));
        assert!(life <= Duration::from_secs(480) && life >= Duration::from_secs(470));
        assert_eq!(url_lifetime("https://host/v"), Duration::from_secs(1800));
    }

    #[test]
    #[ignore = "requires live provider, yt-dlp, curl and mpv"]
    fn live_stream() {
        let dir = std::env::temp_dir().join(format!("pear-live-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let entry: cache::TrackEntry = serde_json::from_value(serde_json::json!({
            "filename":"id.stream","title":"Test","stream":std::env::var("PEAR_TEST_URL").unwrap(),
            "size_bytes":0,"last_used":0
        }))
        .unwrap();
        let stream = Stream::open(&entry, dir.clone(), 10_000_000).unwrap();
        let status = proc::cmd("mpv")
            .args([
                "--no-config",
                "--ao=null",
                "--no-video",
                "--cache=no",
                "--ytdl=no",
                "--length=2",
                "--stream-buffer-size=64KiB",
                "--demuxer-readahead-secs=0",
            ])
            .arg(&stream.url)
            .status()
            .unwrap();
        drop(stream);
        thread::sleep(Duration::from_millis(500));
        eprintln!("Cached {} bytes", prune(&dir, u64::MAX).2);
        fs::remove_dir_all(dir).unwrap();
        assert!(status.success());
    }

    #[test]
    fn online_metadata_survives_rescan_but_never_counts_as_downloaded() {
        let dir = std::env::temp_dir().join(format!("pear-online-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let entry: cache::TrackEntry = serde_json::from_value(serde_json::json!({
            "filename":"id.stream","title":"Test","stream":"audiosearch:","source_id":"id",
            "size_bytes":0,"last_used":0
        }))
        .unwrap();
        cache::edit_library_fast(&dir, |lib| {
            lib.entries.insert(entry.filename.clone(), entry);
        });
        let mut lib = cache::load_and_sync_library(&dir);
        assert!(lib.entries.contains_key("id.stream"));
        assert!(cache::find_cached_track(&lib, "Test", "", 0, Some("id")).is_none());
        assert!(cache::find_cached_track(&lib, "Test", "", 0, None).is_none());
        let online = lib.entries.get_mut("id.stream").unwrap();
        online.liked = true;
        online.play_count = 4;
        let mut saved = online.clone();
        saved.filename = "id.opus".into();
        saved.stream = None;
        saved.play_count = 0;
        saved.liked = false;
        lib.entries.insert(saved.filename.clone(), saved);
        cache::add_track_to_playlist(&mut lib, "Songs", "id.stream");
        promote(&mut lib, "id.stream", "id.opus");
        assert_eq!(lib.entries.len(), 1);
        assert!(lib.entries["id.opus"].liked);
        assert_eq!(lib.entries["id.opus"].play_count, 4);
        assert_eq!(lib.playlists[0].tracks, ["id.opus"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn mpv_streams_a_song_that_loads_ahead_and_reuses_its_blocks() {
        use std::sync::atomic::AtomicUsize;
        if std::env::var_os("PEAR_TEST_STREAM").is_none() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("pear-ranges-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/source", listener.local_addr().unwrap());
        let bytes = 120u32 * 44100 * 4;
        let mut wav = b"RIFF".to_vec();
        wav.extend((bytes + 36).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
        wav.extend(44100u32.to_le_bytes());
        wav.extend(176400u32.to_le_bytes());
        wav.extend(b"\x04\0\x10\0data");
        wav.extend(bytes.to_le_bytes());
        wav.resize(bytes as usize + 44, 0);
        let length = wav.len() as u64;
        let at = 50 * BLOCK - 5;
        wav[at as usize..at as usize + 10].copy_from_slice(b"seek check");
        let sent = Arc::new(AtomicUsize::new(0));
        let counter = sent.clone();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            for socket in listener.incoming() {
                let mut socket = socket.unwrap();
                let mut range = None;
                for line in BufReader::new(&socket).lines() {
                    let line = line.unwrap();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(value) = line.strip_prefix("Range: bytes=") {
                        let (start, end) = value.split_once('-').unwrap();
                        range = Some((
                            start.parse::<usize>().unwrap(),
                            end.parse::<usize>().unwrap(),
                        ));
                    }
                }
                let Some((a, b)) = range else { break };
                let data = &wav[a..=b];
                assert!(data.len() <= BLOCK as usize);
                counter.fetch_add(data.len(), Ordering::SeqCst);
                write!(socket,"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {a}-{b}/{length}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",data.len()).unwrap();
                socket.write_all(data).unwrap();
            }
        });
        let media = || Media {
            playlist: None,
            url: Arc::new(Mutex::new(url.clone())),
            origin: None,
            renewals: Arc::default(),
            headers: vec![],
            length,
            prefix: key("test"),
            dir: dir.clone(),
            limit: Arc::new(AtomicU64::new(10 * BLOCK)),
            paused: Arc::new(AtomicBool::new(false)),
            bytes_per_sec: 176400,
            retry_ms: &[0],
            format: String::new(),
        };
        let stream = Stream::listen(media()).unwrap();
        let status = proc::cmd("mpv")
            .args([
                "--no-config",
                "--ao=null",
                "--no-video",
                "--cache=no",
                "--stream-buffer-size=64KiB",
                "--demuxer-readahead-secs=0",
                "--ytdl=no",
                "--length=1",
                "--really-quiet",
            ])
            .arg(&stream.url)
            .status()
            .unwrap();
        assert!(status.success());
        // The rest of the song loads while its first second plays.
        for _ in 0..400 {
            if sent.load(Ordering::SeqCst) as u64 >= length {
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        drop(stream);
        thread::sleep(Duration::from_millis(250));
        let played = sent.load(Ordering::SeqCst);
        eprintln!("fetched {played} of {length} bytes");
        // mpv may ask for a block that is still on its way, but nothing loads over and over.
        assert!((length..=length + 4 * BLOCK).contains(&(played as u64)), "sent {played}");
        let kept = prune(&dir, u64::MAX).2;
        assert!(kept > 0 && kept <= 10 * BLOCK, "kept {kept}");

        // Seeking in a loaded song asks for nothing new.
        let stream = Stream::listen(media()).unwrap();
        let response = proc::cmd("curl")
            .args(["-fsS", "--range", &format!("{at}-{}", at + 9)])
            .arg(&stream.url)
            .output()
            .unwrap();
        assert_eq!(response.stdout, b"seek check");
        drop(stream);
        assert_eq!(sent.load(Ordering::SeqCst), played);

        // Skipping a song stops loading it.
        let forget = || {
            let mut m = mem().lock().unwrap();
            m.map.clear();
            m.order.clear();
            m.bytes = 0;
        };
        forget();
        drop(Stream::listen(media()).unwrap());
        thread::sleep(Duration::from_millis(500));
        let skipped = sent.load(Ordering::SeqCst);
        assert!(skipped - played <= 6 * BLOCK as usize, "sent {}", skipped - played);

        // Blocks that left memory come from disk, even when the source is gone.
        let around_seek = || {
            forget();
            let media = media();
            let (a, b) = (media.block(49 * BLOCK).unwrap(), media.block(50 * BLOCK).unwrap());
            assert_eq!([&a[a.len() - 5..], &b[..5]].concat(), b"seek check");
        };
        around_seek();
        assert_eq!(sent.load(Ordering::SeqCst), skipped + 2 * BLOCK as usize);
        drop(TcpStream::connect(addr).unwrap());
        server.join().unwrap();
        around_seek();
        assert_eq!(prune(&dir, BLOCK).2, BLOCK);
        fs::remove_dir_all(dir).unwrap();
    }
}
