//! Real footage for scenes that cut to it: the song's music video, or a file picked by hand.
//! It is found and looked through once, off the UI thread; then ffmpeg plays short stretches
//! of it, a different one for every shot, and the next stretch is always kept waiting.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::Arc;

use gpui::{Context, RenderImage, Window};
use image::RgbaImage;
use serde::{Deserialize, Serialize};

use super::super::Player;
use super::words::hash;
use crate::{downloader, jobs};

/// Pictures a second, and the most lines each has.
const FPS: f32 = 24.;
const LINES: u32 = 480;
/// Seconds of a video that are opened for one shot.
const STRETCH: f32 = 16.;
/// How a video is looked through: pictures a second, and their size.
const LOOKS: f32 = 2.;
const LOOK: usize = 64;
/// Seconds of a video that are looked through at most.
const LONGEST: u32 = 900;
/// Videos are kept until they take more room than this.
const ROOM: u64 = 500 << 20;
const BIGGEST: &str = "80M";

/// A video that has been looked through.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    path: PathBuf,
    /// The picture without its black bars: x, y, width and height in the file.
    crop: [u32; 4],
    /// Moments worth cutting to, in seconds, and how much moves there.
    spots: Vec<[f32; 2]>,
}

impl Clip {
    /// The size its pictures are played at.
    fn size(&self) -> (u32, u32) {
        let [_, _, w, h] = self.crop;
        let lines = h.clamp(2, LINES) & !1;
        let wide = (w as f32 * lines as f32 / h.max(1) as f32).round() as u32;
        (wide.clamp(2, LINES * 3) & !1, lines)
    }

    /// Where shot `n` starts: somewhere lively in a hook, and not where a shot just was.
    fn spot(&self, seed: u64, n: i64, hook: bool, recent: &[f32]) -> f32 {
        let mut pool: Vec<_> = self.spots.iter().filter(|s| recent.iter().all(|r| (r - s[0]).abs() > 4.)).collect();
        if pool.is_empty() {
            pool = self.spots.iter().collect();
        }
        if hook {
            pool.sort_by(|a, b| b[1].total_cmp(&a[1]));
            pool.truncate(pool.len().div_ceil(3));
        }
        pool.get(hash(&format!("{seed} {n}")) as usize % pool.len().max(1)).map_or(0., |s| s[0])
    }
}

/// What is remembered about videos between sessions.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Shelf {
    /// By song file.
    songs: HashMap<String, Pick>,
    /// By YouTube id, or by path for files picked by hand.
    clips: HashMap<String, Clip>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Pick {
    clip: Option<String>,
    /// Videos that turned out to be the wrong ones.
    skip: Vec<String>,
}

fn folder(dir: &Path) -> PathBuf {
    dir.join("clips")
}

impl Shelf {
    fn open(dir: &Path) -> Self {
        std::fs::read(folder(dir).join("clips.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn save(&self, dir: &Path) {
        let folder = folder(dir);
        let _ = std::fs::create_dir_all(&folder);
        let part = folder.join("clips.json.part");
        if serde_json::to_vec(self).is_ok_and(|b| std::fs::write(&part, b).is_ok()) {
            let _ = std::fs::rename(part, folder.join("clips.json"));
        }
    }

    /// Deletes the videos that were downloaded first until the rest have room.
    fn tidy(&mut self, dir: &Path, keep: &Path) {
        let mut files: Vec<_> = std::fs::read_dir(folder(dir))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|f| f.path() != keep && f.path().extension().is_some_and(|e| e == "mp4" || e == "webm" || e == "mkv" || e == "part"))
            .filter_map(|f| f.metadata().ok().and_then(|m| Some((m.modified().ok()?, m.len(), f.path()))))
            .collect();
        files.sort();
        let mut total = files.iter().map(|f| f.1).sum::<u64>() + keep.metadata().map_or(0, |m| m.len());
        for (_, size, path) in files {
            if total <= ROOM {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= size;
            }
        }
        self.clips.retain(|_, c| c.path.is_file());
    }
}

/// What to find a video for.
struct Wish {
    dir: PathBuf,
    file: String,
    title: String,
    artist: String,
    secs: u64,
    /// A file picked by hand.
    own: Option<PathBuf>,
    /// The video there is now is the wrong one.
    another: bool,
}

fn find(wish: &Wish) -> Result<Clip, String> {
    let mut shelf = Shelf::open(&wish.dir);
    let pick = shelf.songs.entry(wish.file.clone()).or_default();
    if let Some(path) = &wish.own {
        let key = path.to_string_lossy().into_owned();
        pick.clip = Some(key.clone());
        let clip = look_through(path)?;
        shelf.clips.insert(key, clip.clone());
        shelf.save(&wish.dir);
        return Ok(clip);
    }
    if wish.another {
        let wrong = pick.clip.take();
        pick.skip.extend(wrong);
    }
    let pick = pick.clone();
    if let Some(clip) = pick.clip.as_ref().and_then(|k| shelf.clips.get(k)).filter(|c| c.path.is_file()) {
        return Ok(clip.clone());
    }
    if wish.another {
        shelf.save(&wish.dir);
    }
    if wish.title.is_empty() {
        return Err("There is no video for this song".into());
    }
    let job = jobs::Guard::new(jobs::Kind::Download, format!("{} (music video)", wish.title));
    job.update(None, "Finding the video");
    let mut ids = candidates(wish, &job)?;
    ids.retain(|id| !pick.skip.contains(id));
    let mut trouble = "No music video found. Choose a video file instead.".to_string();
    // A picture that never moves, with the song under it, is no video.
    for id in ids.into_iter().take(3) {
        let known = shelf.clips.get(&id).filter(|c| c.path.is_file()).cloned();
        let clip = match known.map_or_else(|| download(&wish.dir, &id, &job), Ok) {
            Ok(clip) => clip,
            Err(e) => {
                trouble = e;
                continue;
            }
        };
        shelf.tidy(&wish.dir, &clip.path);
        shelf.clips.insert(id.clone(), clip.clone());
        shelf.songs.entry(wish.file.clone()).or_default().clip = Some(id);
        shelf.save(&wish.dir);
        return Ok(clip);
    }
    Err(trouble)
}

// --- finding a video --- //

/// Ids of videos for the song, the best first: its own, or else others of the artist.
fn candidates(wish: &Wish, job: &jobs::Guard) -> Result<Vec<String>, String> {
    let Wish { title, artist, .. } = wish;
    let search = |what: String| {
        let what = format!("ytsearch8:{}", what.trim());
        downloader::run_yt_dlp(&["--flat-playlist", "--no-warnings", "--socket-timeout", "10", "--print", "%(id)s\t%(duration)s\t%(channel)s\t%(title)s", &what], job)
    };
    let mut ids = ranked(&search(format!("{artist} {title} official music video"))?, wish, true);
    if ids.is_empty() && !artist.is_empty() {
        ids = ranked(&search(format!("{artist} official music video"))?, wish, false);
        // Songs without a video don't all get the same one.
        let turn = hash(&wish.file) as usize % ids.len().clamp(1, 4);
        ids.rotate_left(turn);
    }
    Ok(ids)
}

fn ranked(found: &str, wish: &Wish, own: bool) -> Vec<String> {
    let mut out: Vec<_> = found
        .lines()
        .enumerate()
        .filter_map(|(i, line)| {
            let mut part = line.splitn(4, '\t').map(str::trim);
            let (id, secs, channel, title) = (part.next()?, part.next()?, part.next()?, part.next()?);
            let fine = (5..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
            let score = score(title, channel, secs.parse().ok()?, wish, own)? - 2 * i as i32;
            (fine && score > 0).then(|| (score, id.to_string()))
        })
        .collect();
    out.sort_by_key(|(score, _)| -score);
    out.into_iter().map(|(_, id)| id).collect()
}

fn plain(text: &str) -> String {
    let text: String = text.to_lowercase().chars().filter(|c| *c != '\'' && *c != '’').map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    format!(" {} ", text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// How likely a search result is footage of the song (or, unless `own`, of its artist).
fn score(title: &str, channel: &str, secs: f32, wish: &Wish, own: bool) -> Option<i32> {
    let bare = |t: &str| plain(t.split(['(', '[']).next().filter(|t| !t.trim().is_empty()).unwrap_or(t));
    let (title, channel) = (plain(title), plain(channel));
    let (song, artist) = (bare(&wish.title), plain(wish.artist.split([',', '&']).next().unwrap_or_default()));
    if !(40. ..=720.).contains(&secs) || (own && !title.contains(&song)) {
        return None;
    }
    let glued = |t: &str| t.replace(' ', "");
    let theirs = !artist.trim().is_empty() && glued(&channel).contains(&glued(&artist));
    if !artist.trim().is_empty() && !theirs && !title.contains(&artist) {
        return None;
    }
    let asked = plain(&wish.title);
    let says = |words: &[&str]| words.iter().any(|w| title.contains(&format!(" {w} ")) && !asked.contains(&format!(" {w} ")));
    if says(&[
        "reaction", "reacts", "cover", "karaoke", "instrumental", "sped up", "slowed", "nightcore", "tutorial", "type beat", "1 hour", "8d", "bass boosted", "lesson",
        "interview", "review", "how to", "drum", "guitar", "piano", "full album", "behind the scenes", "making of",
    ]) {
        return None;
    }
    let mut score = if own { 25 } else { 0 };
    let mut when = |on: bool, points: i32| score += on as i32 * points;
    when(says(&["official video", "official music video", "music video"]), 45);
    when(says(&["video", "directed by", "dir by", "shot by", "dir"]), 15);
    when(says(&["live", "concert", "tour", "performance", "festival"]), 5);
    when(theirs || channel.trim_end().ends_with("vevo"), 15);
    when(says(&["lyrics", "lyric", "letra"]), -60);
    when(says(&["audio"]), -60);
    when(channel.trim_end().ends_with(" topic"), -90);
    when(own && wish.secs > 0 && (secs - wish.secs as f32).abs() < 45., 8);
    Some(score)
}

fn download(dir: &Path, id: &str, job: &jobs::Guard) -> Result<Clip, String> {
    let folder = folder(dir);
    std::fs::create_dir_all(&folder).map_err(|e| format!("Couldn't save the video: {e}"))?;
    let out = folder.join("%(id)s.%(ext)s");
    let url = format!("https://www.youtube.com/watch?v={id}");
    // The sound is the song's own, and small pictures are enough for a crushed one.
    let said = downloader::run_yt_dlp(
        &[
            "-q", "--no-warnings", "--newline", "--progress", "--no-playlist", "--max-filesize", BIGGEST,
            "-f", "bv*[height<=480][vcodec^=avc1]/bv*[height<=480]/b[height<=480]/wv*",
            "--print", "after_move:filepath", "-o", out.to_str().ok_or("Couldn't save the video")?, &url,
        ],
        job,
    )?;
    let path = said.lines().rev().map(|l| PathBuf::from(l.trim())).find(|p| p.is_file()).ok_or("The video is too large")?;
    job.update(None, "Looking through it");
    look_through(&path).inspect_err(|_| {
        let _ = std::fs::remove_file(&path);
    })
}

// --- looking through it --- //

fn look_through(path: &Path) -> Result<Clip, String> {
    let unread = || "That video can't be played".to_string();
    let said = crate::proc::cmd("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height:stream_side_data=rotation", "-of", "default=nw=1"])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("ffmpeg didn't start: {e}"))?;
    let said = String::from_utf8_lossy(&said.stdout).into_owned();
    let value = |name: &str| said.lines().find_map(|l| l.strip_prefix(name)?.trim().parse::<f32>().ok());
    let mut size = (value("width=").ok_or_else(unread)? as u32, value("height=").ok_or_else(unread)? as u32);
    if value("rotation=").is_some_and(|r| (r.abs() - 90.).rem_euclid(180.) < 1.) {
        size = (size.1, size.0);
    }
    let out = crate::proc::cmd("ffmpeg")
        .args(["-v", "error", "-nostdin", "-threads", "2", "-t", &LONGEST.to_string(), "-i"])
        .arg(path)
        .args(["-an", "-sn", "-vf", &format!("fps={LOOKS},scale={LOOK}:{LOOK}:flags=area"), "-pix_fmt", "gray", "-f", "rawvideo", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("ffmpeg didn't start: {e}"))?;
    let looks: Vec<&[u8]> = out.stdout.chunks_exact(LOOK * LOOK).collect();
    let (bars, spots) = survey(&looks).ok_or("That video never moves")?;
    let part = |share: usize, of: u32| (share as u32 * of / LOOK as u32) & !1;
    let [left, top, right, bottom] = bars;
    let (x, y) = (part(left, size.0), part(top, size.1));
    let crop = [x, y, (size.0 - x - part(right, size.0)).max(2) & !1, (size.1 - y - part(bottom, size.1)).max(2) & !1];
    Ok(Clip { path: path.to_path_buf(), crop, spots })
}

/// The black bars (left, top, right, bottom) and the moments worth cutting to, from small grey
/// pictures. `None` if nothing ever happens.
fn survey(looks: &[&[u8]]) -> Option<([usize; 4], Vec<[f32; 2]>)> {
    if looks.len() < 4 {
        return None;
    }
    // A bar is black in all but a few pictures; one that is black throughout says nothing.
    let lit: Vec<_> = looks.iter().filter(|p| p.iter().filter(|v| **v > 40).count() > LOOK * LOOK / 50).collect();
    let dark = |at: &dyn Fn(usize) -> usize| lit.iter().filter(|p| (0..LOOK).any(|i| p[at(i)] > 30)).count() * 25 <= lit.len();
    let run = |line: &dyn Fn(usize) -> bool| (0..LOOK / 3).take_while(|i| line(*i)).count();
    let top = run(&|y| dark(&|i| y * LOOK + i));
    let bottom = run(&|y| dark(&|i| (LOOK - 1 - y) * LOOK + i));
    let left = run(&|x| dark(&|i| i * LOOK + x));
    let right = run(&|x| dark(&|i| i * LOOK + LOOK - 1 - x));
    // The edge of a bar is blurred into the next line.
    let bars = if lit.is_empty() { [0; 4] } else { [left, top, right, bottom].map(|b| if b > 0 { b + 1 } else { 0 }) };

    let n = (LOOK * LOOK) as f32;
    let stats: Vec<(f32, f32, f32)> = looks
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let mean = p.iter().map(|v| *v as f32).sum::<f32>() / n;
            let spread = (p.iter().map(|v| (*v as f32 - mean).powi(2)).sum::<f32>() / n).sqrt();
            let moved = looks.get(i + 1).map_or(0., |q| p.iter().zip(*q).map(|(a, b)| a.abs_diff(*b) as f32).sum::<f32>() / n);
            (mean, spread, moved)
        })
        .collect();
    if stats.iter().filter(|s| s.2 > 1.5).count() * 8 < stats.len() {
        return None;
    }
    // Titles at the start and cards at the end aren't the video.
    let long = looks.len() as f32 / LOOKS > 60.;
    let ends = if long { (2. * LOOKS) as usize..looks.len() - (8. * LOOKS) as usize } else { 0..looks.len().saturating_sub(LOOKS as usize * 2).max(1) };
    let good = |s: &(f32, f32, f32)| s.0 > 16. && s.0 < 225. && s.1 > 20.;
    let spots = |least: usize| {
        let at = |i: usize| {
            let near = &stats[i..(i + 5).min(stats.len())];
            let fine = good(&stats[i]) && near.iter().filter(|s| good(s)).count() >= least;
            let moved = near.iter().map(|s| s.2).sum::<f32>() / near.len() as f32;
            (fine && moved > 0.6).then_some([i as f32 / LOOKS, moved])
        };
        ends.clone().filter_map(at).collect::<Vec<_>>()
    };
    let mut found = spots(4);
    if found.len() < 6 {
        found = spots(1);
    }
    if found.is_empty() {
        found = ends.clone().map(|i| [i as f32 / LOOKS, stats[i].2]).collect();
    }
    Some((bars, found))
}

// --- playing it --- //

struct Frame {
    image: RgbaImage,
    /// Its middle grey and its near-white, 0..=1.
    levels: [f32; 2],
}

/// ffmpeg, playing one stretch.
struct Reader {
    child: Child,
    frames: Receiver<Frame>,
    at: f32,
    /// The first picture, once it is there.
    first: Option<Frame>,
    over: bool,
}

impl Reader {
    fn new(clip: &Clip, at: f32) -> Option<Self> {
        let [x, y, w, h] = clip.crop;
        let (wide, tall) = clip.size();
        let mut child = crate::proc::cmd("ffmpeg")
            .args(["-v", "error", "-nostdin", "-threads", "2", "-ss", &format!("{at:.2}"), "-t", &STRETCH.to_string(), "-i"])
            .arg(&clip.path)
            .args(["-an", "-sn", "-vf", &format!("crop={w}:{h}:{x}:{y},scale={wide}:{tall}:flags=bilinear,fps={FPS}"), "-pix_fmt", "bgra", "-f", "rawvideo", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut pipe = child.stdout.take()?;
        let (tx, frames) = sync_channel(3);
        // Ends with ffmpeg, or as soon as nobody waits for its pictures.
        std::thread::spawn(move || loop {
            let mut raw = vec![0; (wide * tall * 4) as usize];
            if pipe.read_exact(&mut raw).is_err() {
                break;
            }
            let levels = levels(&raw);
            let Some(image) = RgbaImage::from_raw(wide, tall, raw) else { break };
            if tx.send(Frame { image, levels }).is_err() {
                break;
            }
        });
        Some(Self { child, frames, at, first: None, over: false })
    }

    fn next(&mut self) -> Option<Frame> {
        self.first.take().or_else(|| match self.frames.try_recv() {
            Ok(frame) => Some(frame),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.over = true;
                None
            }
        })
    }

    fn is_ready(&mut self) -> bool {
        self.first = self.next();
        self.first.is_some()
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The middle grey and the near-white of a picture, from a sprinkle of its pixels.
fn levels(bgra: &[u8]) -> [f32; 2] {
    let mut greys: Vec<u8> = bgra.chunks_exact(4).step_by(97).map(|p| ((p[0] as u32 * 18 + p[1] as u32 * 183 + p[2] as u32 * 55) >> 8) as u8).collect();
    greys.sort_unstable();
    [0.5, 0.97].map(|share| greys.get((greys.len() as f32 * share) as usize).map_or(0.5, |v| *v as f32 / 255.))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Unasked,
    Looking,
    Ready,
    Missing(String),
}

/// The footage of the song that is on.
#[derive(Default)]
pub struct Deck {
    file: String,
    pub state: State,
    /// Song file of the search that is going on. There is one at a time.
    looking: Option<String>,
    clip: Option<Clip>,
    now: Option<Reader>,
    next: Option<Reader>,
    /// The scene's shot the picture belongs to.
    shot: i64,
    cuts: i64,
    owed: f32,
    recent: Vec<f32>,
    image: Option<Arc<RenderImage>>,
    levels: [f32; 2],
    /// Pictures the GPU may still be busy with, and for how many frames.
    old: Vec<(Arc<RenderImage>, u8)>,
    /// Seconds nothing asked for a picture.
    idle: f32,
}

/// What a scene is given of the footage.
pub struct Shown {
    pub image: Arc<RenderImage>,
    pub levels: [f32; 2],
}

impl Deck {
    /// Stops playing and hands the pictures back.
    pub fn close(&mut self, window: &mut Window) {
        (self.now, self.next) = (None, None);
        self.old.extend(self.image.take().map(|i| (i, 0)));
        for (image, _) in self.old.drain(..) {
            let _ = window.drop_image(image);
        }
        self.recent.clear();
    }

    /// Once a frame, whether or not the footage is on screen.
    pub fn sweep(&mut self, dt: f32, window: &mut Window) {
        self.idle += dt;
        if self.idle > 2. && (self.now.is_some() || self.image.is_some()) {
            self.close(window);
        }
        self.old.retain_mut(|(image, left)| {
            if *left > 0 {
                *left -= 1;
                return true;
            }
            let _ = window.drop_image(image.clone());
            false
        });
    }

    /// Whether a video for this song was looked for already.
    pub fn knows(&self, file: &str) -> bool {
        self.file == file && self.state != State::Unasked
    }

    fn open(&mut self, seed: u64, hook: bool) -> Option<Reader> {
        let clip = self.clip.as_ref()?;
        self.cuts += 1;
        let at = clip.spot(seed, self.cuts, hook, &self.recent);
        self.recent.push(at);
        if self.recent.len() > 5 {
            self.recent.remove(0);
        }
        Reader::new(clip, at)
    }

    /// The picture `dt` seconds of footage later. A new `shot` cuts to another stretch of it.
    pub fn play(&mut self, file: &str, shot: i64, seed: u64, hook: bool, dt: f32) -> Option<Shown> {
        self.idle = 0.;
        if self.file != file {
            return None;
        }
        if self.clip.is_some() && self.now.is_none() {
            self.now = self.open(seed, hook);
            self.shot = shot;
            self.owed = 1.;
        }
        if self.next.is_none() && self.now.is_some() {
            self.next = self.open(seed, hook);
        }
        let over = self.now.as_ref().is_some_and(|r| r.over);
        if (shot != self.shot || over) && dt > 0. && self.next.as_mut().is_some_and(Reader::is_ready) {
            self.now = self.next.take();
            (self.shot, self.owed) = (shot, 1.);
        }
        self.owed = (self.owed + dt * FPS).min(6.);
        let mut fresh = None;
        while let Some(now) = self.now.as_mut().filter(|_| self.owed >= 1.) {
            let Some(frame) = now.next() else {
                // Behind: go on from here instead of racing after it.
                self.owed = 1.;
                break;
            };
            self.owed -= 1.;
            fresh = Some(frame);
        }
        if let Some(frame) = fresh {
            self.levels = frame.levels;
            let image = Arc::new(RenderImage::new(vec![image::Frame::new(frame.image)]));
            self.old.extend(self.image.replace(image).map(|i| (i, 3)));
        }
        Some(Shown { image: self.image.clone()?, levels: self.levels })
    }

    pub fn info(&self) -> String {
        let at = self.now.as_ref().map_or(0., |r| r.at);
        format!("footage {:?} from {at:.1} s, {} spots", self.state, self.clip.as_ref().map_or(0, |c| c.spots.len()))
    }
}

impl Player {
    /// Finds the song's video unless that was tried already.
    pub(super) fn load_cine_clip(&mut self, cx: &mut Context<Self>) {
        self.find_cine_clip(None, false, cx);
    }

    /// `own`: a file picked by hand. `another`: the video there is now is the wrong one.
    fn find_cine_clip(&mut self, own: Option<PathBuf>, another: bool, cx: &mut Context<Self>) {
        let Some(file) = self.eng.player.current_file.clone().filter(|f| !f.is_empty()) else { return };
        let asked = own.is_some() || another;
        let secs = self.eng.pb.dur as u64;
        let (title, artist) = self.eng.current_track_entry().map(|e| (e.title.clone(), e.artist.clone())).unwrap_or_default();
        let deck = &mut self.cine.clips;
        if deck.file != file {
            *deck = Deck { file: file.clone(), old: std::mem::take(&mut deck.old), looking: deck.looking.take(), image: deck.image.take(), ..Default::default() };
            deck.old.extend(deck.image.take().map(|i| (i, 3)));
        }
        if deck.looking.is_some() || (deck.state != State::Unasked && !asked) {
            return;
        }
        deck.looking = Some(file.clone());
        deck.state = State::Looking;
        let wish = Wish { dir: self.eng.dir.clone(), file, title, artist, secs, own, another };
        let work = cx.background_executor().spawn(async move { (find(&wish), wish.file) });
        cx.spawn(async move |this, cx| {
            let (found, file) = work.await;
            let _ = this.update(cx, |p, cx| {
                let deck = &mut p.cine.clips;
                deck.looking = None;
                if deck.file == file {
                    (deck.now, deck.next) = (None, None);
                    deck.recent.clear();
                    match found {
                        Ok(clip) => (deck.clip, deck.state) = (Some(clip), State::Ready),
                        Err(e) => {
                            crate::devstats::event(format!("no footage: {e}"));
                            // A file that can't be played leaves the video as it was.
                            deck.state = if deck.clip.is_some() && !another { State::Ready } else { State::Missing(e.clone()) };
                            if another {
                                deck.clip = None;
                                deck.old.extend(deck.image.take().map(|i| (i, 3)));
                            }
                            if asked {
                                p.eng.set_notice(e);
                            }
                        }
                    }
                }
                p.notify_root(cx);
            });
        })
        .detach();
    }

    pub(super) fn pick_cine_clip(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Choose Video".into()) });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update(cx, |p, cx| p.find_cine_clip(Some(path), false, cx));
                }
            }
        })
        .detach();
    }

    /// The video is the wrong one: looks for the next best.
    pub(super) fn skip_cine_clip(&mut self, cx: &mut Context<Self>) {
        self.find_cine_clip(None, true, cx);
    }

    /// `cine:clip,/path` in a scripted run.
    pub(super) fn test_cine_clip(&mut self, path: &str, cx: &mut Context<Self>) {
        self.find_cine_clip(Some(path.into()), false, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wish(title: &str, artist: &str) -> Wish {
        Wish { dir: PathBuf::new(), file: "a.opus".into(), title: title.into(), artist: artist.into(), secs: 180, own: None, another: false }
    }

    #[test]
    fn the_music_video_comes_first() {
        let found = "aaaaaaaaaaa\t181.0\tNight Bus - Topic\tCold Rooms\n\
            bbbbbbbbbbb\t185.0\tSomeone\tNight Bus - Cold Rooms (Lyrics)\n\
            ccccccccccc\t200.0\tNightBusVEVO\tNight Bus - Cold Rooms (Official Music Video)\n\
            ddddddddddd\t300.0\tSomeone\tNight Bus - Cold Rooms REACTION\n\
            eeeeeeeeeee\t190.0\tFan\tNight Bus - Cold Rooms live in Oslo\n\
            fffffffffff\tNA\tNight Bus\tNight Bus - Cold Rooms video\n\
            ggggggggggg\t190.0\tNight Bus\tNight Bus - Other Song (Official Video)\n";
        assert_eq!(ranked(found, &wish("Cold Rooms (feat. X)", "Night Bus"), true), ["ccccccccccc", "eeeeeeeeeee"]);
        assert_eq!(ranked(found, &wish("Unfilmed", "Night Bus"), true), [""; 0]);
        // Without a video of its own the song gets another one of the artist.
        assert_eq!(ranked(found, &wish("Unfilmed", "Night Bus"), false)[0], "ccccccccccc");
        assert!(ranked("../../etc/x\t190\tNight Bus\tNight Bus - Cold Rooms (Official Video)", &wish("Cold Rooms", "Night Bus"), true).is_empty());
    }

    #[test]
    fn finds_bars_and_lively_moments() {
        // 100 seconds; the first 20 black, the last 40 a still picture, bars above and below.
        let looks: Vec<Vec<u8>> = (0..200)
            .map(|i: usize| {
                (0..LOOK * LOOK)
                    .map(|at| {
                        let (x, y) = (at % LOOK, at / LOOK);
                        let t = i.min(120);
                        if i < 40 || !(8..56).contains(&y) { 4 } else { ((x * 4 + t * 9) % 200) as u8 + 20 }
                    })
                    .collect()
            })
            .collect();
        let looks: Vec<&[u8]> = looks.iter().map(|l| l.as_slice()).collect();
        let (bars, spots) = survey(&looks).unwrap();
        assert_eq!(bars, [0, 9, 0, 9]);
        assert!(spots.len() > 50 && spots.iter().all(|s| (20. ..=60.).contains(&s[0])), "{spots:?}");
        // A cover with the song under it is no video.
        assert!(survey(&vec![looks[150]; 200]).is_none());
    }

    #[test]
    fn shots_jump_around() {
        let clip = Clip { path: PathBuf::new(), crop: [0, 60, 1920, 960], spots: (0..100).map(|i| [i as f32, i as f32]).collect() };
        assert_eq!(clip.size(), (960, 480));
        let mut recent = Vec::new();
        for n in 0..50 {
            let at = clip.spot(7, n, n % 2 == 0, &recent);
            assert!(recent.iter().all(|r: &f32| (r - at).abs() > 4.));
            assert!(n % 2 != 0 || at > 50.);
            recent.push(at);
            if recent.len() > 4 {
                recent.remove(0);
            }
        }
    }
}
