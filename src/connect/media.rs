//! Library files for phones: the library index, audio (transcoded to AAC/M4A when the format
//! isn't one phones play as-is), covers, lyrics and the library listing. Every `<file>` from a
//! URL goes through `song_key` first, so only library filenames ever reach the disk.

use super::auth;
use super::http::{self, Reply};
use super::Shared;
use crate::cache::{self, Library, TrackEntry};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::UNIX_EPOCH;

/// The library index file. `cache.rs` keeps the name private, so it's repeated here.
const INDEX_FILE: &str = ".cache_index.json";
/// Transcoded songs, under the library directory.
const CACHE_DIR: &str = ".connect-cache";

/// The parsed index plus the file stamp it was read at.
pub(super) struct CachedLibrary {
    stamp: (u128, u64),
    lib: Arc<Library>,
}

/// The library index, re-read only when the file on disk changes (mtime or size). The index is
/// rewritten atomically, so a read never sees a half-written file.
pub(super) fn library(sh: &Shared) -> Arc<Library> {
    let path = sh.dir.join(INDEX_FILE);
    let stamp = match fs::metadata(&path) {
        Ok(m) => (
            m.modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos()),
            m.len(),
        ),
        Err(_) => (0, 0),
    };
    {
        let cached = super::lock(&sh.library);
        if let Some(c) = cached.as_ref() {
            if c.stamp == stamp {
                return c.lib.clone();
            }
        }
    }
    let lib = Arc::new(
        fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Library>(&raw).ok())
            .unwrap_or_default(),
    );
    *super::lock(&sh.library) = Some(CachedLibrary {
        stamp,
        lib: lib.clone(),
    });
    lib
}

/// True when `name` is a key of the library index.
pub fn is_song(lib: &Library, name: &str) -> bool {
    !name.is_empty()
        && !name.contains(['/', '\\', '\0'])
        && name != "."
        && name != ".."
        && lib.entries.get(name).is_some_and(|e| e.stream.is_none())
}

/// Validates the `<file>` segment of a URL: percent-decodes it and checks it's a library
/// filename. Anything else (unknown names, `..`, slashes) gives None.
pub fn song_key(lib: &Library, raw: &str) -> Option<String> {
    let name = http::percent_decode(raw)?;
    is_song(lib, &name).then_some(name)
}

/// Song list and playlists for `/library`. Sorted by artist, album, title.
pub(super) fn library_json(lib: &Library) -> Value {
    let mut songs: Vec<(&String, &TrackEntry)> = lib.entries.iter().filter(|(_, e)| e.stream.is_none()).collect();
    songs.sort_by_cached_key(|(file, e)| {
        (
            e.artist.to_lowercase(),
            e.album.to_lowercase(),
            e.title.to_lowercase(),
            file.to_string(),
        )
    });
    let songs: Vec<Value> = songs
        .iter()
        .map(|(file, e)| {
            let title = if e.title.trim().is_empty() {
                cache::pretty_title_from_filename(file.as_str())
            } else {
                e.title.clone()
            };
            json!({
                "file": file,
                "title": title,
                "artist": e.artist,
                "album": e.album,
                "duration": e.duration_sec,
                "liked": e.liked,
            })
        })
        .collect();
    let playlists: Vec<Value> = lib
        .playlists
        .iter()
        .map(|p| {
            let files: Vec<&String> = p
                .tracks
                .iter()
                .filter(|f| is_song(lib, f))
                .collect();
            json!({ "name": p.name, "files": files })
        })
        .collect();
    json!({ "songs": songs, "playlists": playlists })
}

/// `/audio/<file>`. Files phones play as-is are served directly. Everything else becomes an
/// AAC/M4A copy in the cache dir, made once. `file` must already be a library filename.
pub(super) fn audio(sh: &Shared, file: &str) -> Reply {
    let src = sh.dir.join(file);
    let direct = match ext_of(file).as_str() {
        "m4a" | "mp4" => Some("audio/mp4"),
        "mp3" => Some("audio/mpeg"),
        "wav" => Some("audio/wav"),
        "flac" => Some("audio/flac"),
        "aac" => Some("audio/aac"),
        _ => None,
    };
    if let Some(content_type) = direct {
        return if src.is_file() {
            Reply::File {
                path: src,
                content_type,
            }
        } else {
            Reply::error(404, "Song file is missing")
        };
    }
    match m4a_copy(sh, file, &src) {
        Ok(path) => Reply::File {
            path,
            content_type: "audio/mp4",
        },
        Err(()) => Reply::error(500, "Couldn't convert this song"),
    }
}

/// `/cover/<file>`: JPEG. JPEG covers are served as they are; PNG and WebP are converted.
pub(super) fn cover(sh: &Shared, lib: &Library, file: &str) -> Reply {
    let Some(cover) = lib.entries.get(file).and_then(|e| e.cover.as_deref()) else {
        return Reply::error(404, "No cover");
    };
    if cover.is_empty() || cover.contains(['/', '\\', '\0']) {
        return Reply::error(404, "No cover");
    }
    let path = sh.dir.join(cover);
    if !path.is_file() {
        return Reply::error(404, "No cover");
    }
    match ext_of(cover).as_str() {
        "jpg" | "jpeg" => Reply::File {
            path,
            content_type: "image/jpeg",
        },
        _ => match jpeg_from(&path) {
            Ok(body) => Reply::Bytes {
                status: 200,
                content_type: "image/jpeg",
                body,
            },
            Err(_) => Reply::error(404, "No cover"),
        },
    }
}

/// `/lyrics/<file>`: the `.lrc` next to the song, as text.
pub(super) fn lyrics(sh: &Shared, file: &str) -> Reply {
    let Some(stem) = Path::new(file).file_stem().and_then(|s| s.to_str()) else {
        return Reply::error(404, "No lyrics");
    };
    let path = sh.dir.join(format!("{stem}.lrc"));
    if path.is_file() {
        Reply::File {
            path,
            content_type: "text/plain; charset=utf-8",
        }
    } else {
        Reply::error(404, "No lyrics")
    }
}

fn ext_of(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default()
}

fn jpeg_from(path: &Path) -> Result<Vec<u8>, image::ImageError> {
    // By content: a cover saved as .jpg can hold WebP.
    let img = image::ImageReader::open(path)?.with_guessed_format()?.decode()?.thumbnail(1200, 1200).to_rgb8();
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Jpeg)?;
    Ok(out.into_inner())
}

/// Keys of transcodes running right now. A second request for the same song waits for the
/// first instead of starting ffmpeg again.
static BUSY: Mutex<Vec<String>> = Mutex::new(Vec::new());
static BUSY_DONE: Condvar = Condvar::new();

fn lock_busy() -> MutexGuard<'static, Vec<String>> {
    BUSY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Path of the AAC/M4A copy of `file`, making it with ffmpeg if it isn't cached yet.
fn m4a_copy(sh: &Shared, file: &str, src: &Path) -> Result<PathBuf, ()> {
    let key: String = auth::hex(&Sha256::digest(file.as_bytes()))
        .chars()
        .take(32)
        .collect();
    let dir = sh.dir.join(CACHE_DIR);
    let out = dir.join(format!("{key}.m4a"));
    if out.is_file() {
        return Ok(out);
    }
    {
        let mut busy = lock_busy();
        while busy.contains(&key) {
            busy = BUSY_DONE
                .wait(busy)
                .unwrap_or_else(PoisonError::into_inner);
        }
        if out.is_file() {
            return Ok(out);
        }
        busy.push(key.clone());
    }
    let done = transcode(src, &dir, &key, &out);
    {
        let mut busy = lock_busy();
        busy.retain(|k| *k != key);
        BUSY_DONE.notify_all();
    }
    done.map(|()| out)
}

/// ffmpeg: audio only, AAC at 256 kbps, into M4A. Writes a `.partial` file first, so a cancelled
/// run never leaves a broken copy behind.
fn transcode(src: &Path, dir: &Path, key: &str, out: &Path) -> Result<(), ()> {
    fs::create_dir_all(dir).map_err(|_| ())?;
    let tmp = dir.join(format!("{key}.partial"));
    let ok = crate::proc::cmd("ffmpeg")
        .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(src)
        .args([
            "-map",
            "0:a:0",
            "-vn",
            "-c:a",
            "aac",
            "-b:a",
            "256k",
            "-movflags",
            "+faststart",
            "-f",
            "ipod",
        ])
        .arg(&tmp)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok && fs::rename(&tmp, out).is_ok() {
        return Ok(());
    }
    let _ = fs::remove_file(&tmp);
    Err(())
}
