//! A seekable, single-track loopback endpoint for mpv. Provider URLs and headers
//! expire and stay in memory. Only complete, validated byte ranges go to disk.
use crate::{cache, proc};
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

struct Media {
    playlist: Option<Playlist>,
    url: String,
    headers: Vec<String>,
    length: u64,
    prefix: String,
    dir: PathBuf,
    limit: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    bytes_per_sec: u64,
}

impl Media {
    fn resolve(entry: &cache::TrackEntry, dir: PathBuf, limit: u64) -> Result<Self, String> {
        let mut source = entry.stream.clone().ok_or("Missing source")?;
        if source == "audiosearch:" {
            source = crate::downloader::pick_best_audio_source(
                &entry.title,
                &entry.artist,
                entry.duration_sec,
            )?;
        }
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
                &source,
            ])
            .output()
            .map_err(|e| format!("Cannot run yt-dlp: {e}"))?;
        let info: serde_json::Value = serde_json::from_slice(&output.stdout)
            .map_err(|_| "No direct audio stream available. Try Download.")?;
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
            url: info["url"].as_str().ok_or("No audio URL")?.into(),
            headers,
            length: info["filesize"].as_u64().unwrap_or_default(),
            bytes_per_sec: 0,
            prefix: String::new(),
            dir,
            limit: Arc::new(AtomicU64::new(limit)),
            paused: Arc::new(AtomicBool::new(false)),
        };
        if info["protocol"]
            .as_str()
            .is_some_and(|p| p.starts_with("m3u8"))
        {
            let playlist = Playlist::parse(&media.url, &media.object(&media.url)?)?;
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
            "--retry",
            "1",
            "--max-filesize",
            &size.to_string(),
        ]);
        for h in &self.headers {
            cmd.arg("-H").arg(h);
        }
        cmd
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

    fn fetch(&self, start: u64, end: u64) -> Result<(u64, Vec<u8>), String> {
        let size = end - start + 1;
        let mut cmd = self.request(size);
        cmd.args([
            "--range",
            &format!("{start}-{end}"),
            "--write-out",
            "\n%{http_code} %{header_json}",
        ]);
        let out = cmd
            .args(["--", &self.url])
            .output()
            .map_err(|e| e.to_string())?;
        let mut data = out.stdout;
        let meta = data
            .get(size as usize..)
            .and_then(|b| b.strip_prefix(b"\n206 "))
            .filter(|_| out.status.success())
            .ok_or("Source did not serve the requested audio range")?;
        let headers: serde_json::Value = serde_json::from_slice(meta).map_err(|e| e.to_string())?;
        let total = headers["content-range"][0]
            .as_str()
            .and_then(|s| s.strip_prefix(&format!("bytes {start}-{end}/")))
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&n| n > end && (self.length == 0 || n == self.length))
            .ok_or("Invalid audio range")?;
        data.truncate(size as usize);
        Ok((total, data))
    }

    fn block(&self, start: u64) -> Result<Vec<u8>, String> {
        let folder = self.dir.join("streams");
        let path = folder.join(format!("{}-{start}.chunk", self.prefix));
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
                return Ok(data);
            }
        }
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
        if self.limit.load(Ordering::Relaxed) >= data.len() as u64
            && fs::create_dir_all(folder).is_ok()
        {
            let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
            {
                let _guard = DISK.lock().unwrap();
                if fs::write(&tmp, &data).is_err() || fs::rename(&tmp, path).is_err() {
                    let _ = fs::remove_file(tmp);
                }
            }
            prune(&self.dir, self.limit.load(Ordering::Relaxed));
        }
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
                Some(self.block(index as u64).map_err(io::Error::other)?)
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
        // TCP receive buffers can grow to several megabytes on localhost. Allow an
        // immediate probe, then pace delivery with headroom for 2x and VBR audio.
        let initial = pos;
        let rate = self.bytes_per_sec.clamp(12000, 4_000_000) * 3;
        while pos <= end && !stop.load(Ordering::Relaxed) {
            if pos > initial && self.paused.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(100));
                continue;
            }
            let offset = pos % BLOCK;
            let block = self.block(pos - offset).map_err(io::Error::other)?;
            let n = (block.len() as u64 - offset).min(end - pos + 1);
            let mut remaining = &block[offset as usize..(offset + n) as usize];
            while !remaining.is_empty() && !stop.load(Ordering::Relaxed) {
                let packet = &remaining[..remaining.len().min(8192)];
                match socket.write(packet) {
                    Ok(0) => return Ok(()),
                    Ok(sent) => {
                        remaining = &remaining[sent..];
                        if pos + n - remaining.len() as u64 > initial + 128 * 1024 {
                            thread::sleep(Duration::from_secs_f64(sent as f64 / rate as f64));
                        }
                    }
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
        let media = Media::resolve(entry, dir, limit)?;
        media.block(0)?;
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
                        thread::sleep(Duration::from_millis(40))
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(handle)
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
        let old = format!("{}.stream", stem(job));
        if !self.lib.entries.contains_key(&old) {
            return;
        }
        self.edit(|lib| promote(lib, &old, file));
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
        let stem = stem(&job);
        let file = format!("{stem}.stream");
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
        if let Some(url) = job.cover.filter(|_| {
            self.lib
                .entries
                .get(&file)
                .is_some_and(|e| e.cover.is_none())
        }) {
            let (tx, dir, name) = (self.tx.clone(), self.dir.clone(), file.clone());
            thread::spawn(move || {
                if let Some(cover) = crate::downloader::download_cover_image(&dir, &stem, &url) {
                    let _ = tx.send(crate::WorkerMsg::StreamCover(name, cover));
                }
            });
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
    fn mpv_streams_partial_audio_and_reuses_ranges_after_seek() {
        use std::sync::atomic::AtomicUsize;
        if std::env::var_os("PEAR_TEST_PREVIEW").is_none() {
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
            url: url.clone(),
            headers: vec![],
            length,
            prefix: key("test"),
            dir: dir.clone(),
            limit: Arc::new(AtomicU64::new(10 * BLOCK)),
            paused: Arc::new(AtomicBool::new(false)),
            bytes_per_sec: 176400,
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
        drop(stream);
        thread::sleep(Duration::from_millis(250));
        let played = sent.load(Ordering::SeqCst);
        eprintln!("first second fetched {played} bytes");
        assert!(played > 0 && played <= 4 * BLOCK as usize, "sent {played}");
        assert_eq!(prune(&dir, u64::MAX).2, played as u64);
        let seek = || {
            let stream = Stream::listen(media()).unwrap();
            let response = proc::cmd("curl")
                .args(["-fsS", "--range", &format!("{at}-{}", at + 9)])
                .arg(&stream.url)
                .output()
                .unwrap();
            assert_eq!(response.stdout, b"seek check");
        };
        seek();
        assert_eq!(sent.load(Ordering::SeqCst), played + 2 * BLOCK as usize);
        drop(TcpStream::connect(addr).unwrap());
        server.join().unwrap();
        seek();
        assert_eq!(media().block(0).unwrap().len(), BLOCK as usize);
        assert_eq!(prune(&dir, BLOCK).2, BLOCK);
        fs::remove_dir_all(dir).unwrap();
    }
}
