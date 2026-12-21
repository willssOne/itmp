//! Artwork (and album names) for songs saved without any. A playlist made from a Spotify link
//! only knows titles and artists, and online uploads come with a video still at best, so the
//! album art is looked up in Deezer's catalog in the background.

use std::{
    collections::VecDeque,
    fs,
    path::Path,
    sync::{
        mpsc::{channel, RecvTimeoutError, Sender},
        Mutex,
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::{names, Job};

const WORKERS: usize = 3;
/// Least time a worker spends per song. Deezer allows 50 requests in 5 seconds, and searches
/// typed meanwhile need their share.
const PACE: Duration = Duration::from_millis(450);
/// Finished songs are handed over in batches: each one rewrites the library file.
const BATCH: Duration = Duration::from_millis(1500);

pub struct Want {
    /// Library key of the song ("<id>.stream").
    pub file: String,
    pub title: String,
    pub artist: String,
    /// Catalog art of this very song: used without a lookup.
    pub art: Option<String>,
    /// Picture to settle for when the catalog doesn't have the song.
    pub fallback: Option<String>,
}

impl Want {
    pub fn new(file: String, job: &Job) -> Self {
        // Without an album name the picture may be the playlist's own.
        let known = !job.album.trim().is_empty();
        Self {
            file,
            title: job.title.clone(),
            artist: job.artist.clone(),
            art: job.cover.clone().filter(|_| known),
            fallback: job.cover.clone().filter(|_| !known).or_else(|| job.thumb.clone()),
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Found {
    pub file: String,
    pub cover: String,
    pub album: Option<String>,
}

/// Looks the songs up on background threads and passes on what was found, a batch at a time.
pub fn fetch(dir: &Path, wants: Vec<Want>, tx: Sender<crate::WorkerMsg>) {
    if wants.is_empty() {
        return;
    }
    let dir = dir.to_path_buf();
    thread::spawn(move || {
        let workers = wants.len().min(WORKERS);
        let queue = Mutex::new(VecDeque::from(wants));
        let (done, found) = channel();
        thread::scope(|s| {
            for _ in 0..workers {
                let (queue, done, dir) = (&queue, done.clone(), &dir);
                s.spawn(move || loop {
                    let Some(want) = queue.lock().ok().and_then(|mut q| q.pop_front()) else { break };
                    let began = Instant::now();
                    if let Some(f) = find(dir, &want) {
                        if done.send(f).is_err() {
                            break;
                        }
                    }
                    if want.art.is_none() {
                        thread::sleep(PACE.saturating_sub(began.elapsed()));
                    }
                });
            }
            drop(done);
            let mut batch = Vec::new();
            let mut flush = Instant::now() + BATCH;
            loop {
                let next = found.recv_timeout(flush.saturating_duration_since(Instant::now()));
                let over = matches!(next, Err(RecvTimeoutError::Disconnected));
                if let Ok(f) = next {
                    batch.push(f);
                }
                if over || Instant::now() >= flush {
                    if !batch.is_empty() && tx.send(crate::WorkerMsg::Artwork(std::mem::take(&mut batch))).is_err() {
                        break;
                    }
                    flush = Instant::now() + BATCH;
                }
                if over {
                    break;
                }
            }
        });
    });
}

fn find(dir: &Path, want: &Want) -> Option<Found> {
    let stem = want.file.strip_suffix(".stream").unwrap_or(&want.file);
    let got = |cover, album| Some(Found { file: want.file.clone(), cover, album });
    if let Some(cover) = want.art.as_deref().and_then(|url| download(dir, stem, url)) {
        return got(cover, None);
    }
    if let Some((album, url)) = lookup(&want.title, &want.artist) {
        if let Some(cover) = download(dir, stem, &url) {
            return got(cover, Some(album));
        }
    }
    // SoundCloud's search thumbnails are 100px; the same picture exists in 500px.
    let url = want.fallback.as_deref()?.replace("-large.jpg", "-t500x500.jpg");
    got(download(dir, stem, &url)?, None)
}

/// Album name and art of the song in Deezer's catalog.
fn lookup(title: &str, artist: &str) -> Option<(String, String)> {
    // "A, B, C" finds nothing; the match below checks who it's by.
    let lead = artist.split(',').next().unwrap_or(artist);
    let query = format!("{lead} {}", names::clean_title(title, artist));
    let url = format!("https://api.deezer.com/search?limit=10&q={}", crate::artist::url_encode_query(&query));
    for wait in [2, 4, 0] {
        let found: Value = serde_json::from_str(&crate::artist::curl_get_text(&url, 8)?).ok()?;
        if found["data"].is_array() {
            return pick(&found, title, artist);
        }
        // Over the request limit.
        thread::sleep(Duration::from_secs(wait));
    }
    None
}

fn pick(found: &Value, title: &str, artist: &str) -> Option<(String, String)> {
    let want = names::title_key(title, artist);
    found["data"].as_array()?.iter().find_map(|t| {
        let by = t["artist"]["name"].as_str()?;
        let same = names::title_key(t["title"].as_str()?, by) == want && names::same_artist(by, artist);
        let art = t["album"]["cover_big"].as_str().filter(|_| same)?;
        Some((t["album"]["title"].as_str()?.to_string(), art.to_string()))
    })
}

/// Saves the picture as "<stem>.jpg" beside the songs; error pages and tiny stand-ins don't count.
fn download(dir: &Path, stem: &str, url: &str) -> Option<String> {
    let name = format!("{stem}.jpg");
    let (dest, temp) = (dir.join(&name), dir.join(format!("{stem}.cover.tmp")));
    if dest.is_file() {
        return Some(name);
    }
    let ok = crate::proc::cmd("curl")
        .args(["-sfL", "--max-time", "10", "-o"])
        .arg(&temp)
        .arg(url)
        .status()
        .is_ok_and(|s| s.success());
    if ok && crate::repair::width_of(&temp) >= 150 && fs::rename(&temp, &dest).is_ok() {
        return Some(name);
    }
    let _ = fs::remove_file(&temp);
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn picks_the_song_itself_with_its_album() {
        let row = |title: &str, artist: &str, album: &str| {
            json!({"title": title, "artist": {"name": artist}, "album": {"title": album, "cover_big": format!("https://x/{album}.jpg")}})
        };
        let found = json!({"data": [
            row("Blinding Lights (Remix)", "The Weeknd", "Remixes"),
            row("Blinding Lights", "Piano Covers", "Covers"),
            row("Blinding Lights", "The Weeknd", "After Hours"),
        ]});
        assert_eq!(pick(&found, "Blinding Lights", "The Weeknd"), Some(("After Hours".into(), "https://x/After Hours.jpg".into())));
        assert_eq!(pick(&found, "Save Your Tears", "The Weeknd"), None);
    }

    #[test]
    fn a_playlist_picture_is_only_a_fallback() {
        let job = |album: &str| Job { title: "Song".into(), album: album.into(), cover: Some("c".into()), ..Job::default() };
        let known = Want::new("a.stream".into(), &job("Album"));
        assert_eq!((known.art.as_deref(), known.fallback), (Some("c"), None));
        let unknown = Want::new("a.stream".into(), &job(""));
        assert_eq!((unknown.art, unknown.fallback.as_deref()), (None, Some("c")));
    }
}
