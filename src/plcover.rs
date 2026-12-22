//! Custom playlist covers: a still image, a GIF, or a looping clip cut from a video.
//!
//! Whatever the source, ffmpeg renders it into the `covers/` folder of the library as a square
//! poster (`.jpg`, used where covers are small) and, for moving covers, a short looping
//! animation (animated WebP, or GIF when this ffmpeg has no WebP encoder).

use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::{Deserialize, Serialize};

/// Side of the rendered animation, in px. Every frame is kept decoded in memory while shown.
pub const ANIM_PX: u32 = 320;
/// Side of the poster / still cover, in px.
pub const POSTER_PX: u32 = 600;
/// The most frames an animation may have (≈ 400 KB each in memory at `ANIM_PX`).
pub const MAX_FRAMES: f64 = 240.;
pub const MAX_LENGTH: f64 = 15.;
pub const MIN_LENGTH: f64 = 0.3;
pub const FPS_CHOICES: [u32; 5] = [10, 15, 20, 24, 30];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PlaylistCover {
    /// The file it was made from.
    pub source: String,
    /// The source moves (a GIF or a video).
    #[serde(default)]
    pub animated: bool,
    /// Where in the source the loop starts, in seconds.
    #[serde(default)]
    pub start: f64,
    /// How much of the source the loop takes, in seconds (before `speed`).
    #[serde(default = "default_length")]
    pub length: f64,
    #[serde(default = "one")]
    pub speed: f32,
    /// Plays forwards then backwards, so the loop has no jump.
    #[serde(default)]
    pub boomerang: bool,
    #[serde(default = "default_fps")]
    pub fps: u32,
    /// 1 shows the whole square crop; 2 shows half of it, and so on.
    #[serde(default = "one")]
    pub zoom: f32,
    /// Which part of the picture the square crop is taken from (0 = left / top, 1 = right / bottom).
    #[serde(default = "half")]
    pub focus_x: f32,
    #[serde(default = "half")]
    pub focus_y: f32,
    /// Shows a single frame (at `start`) instead of moving.
    #[serde(default)]
    pub still: bool,
    /// Rounds the cover's corners on the playlist page (px).
    #[serde(default = "default_radius")]
    pub radius: f32,
    /// File names inside the covers folder.
    #[serde(default)]
    pub poster: String,
    #[serde(default)]
    pub anim: String,
}

fn default_length() -> f64 {
    4.
}
fn default_fps() -> u32 {
    20
}
fn default_radius() -> f32 {
    10.
}
fn one() -> f32 {
    1.
}
fn half() -> f32 {
    0.5
}

impl PlaylistCover {
    pub fn new(source: String, animated: bool, duration: Option<f64>) -> Self {
        let length = duration.map_or(default_length(), |d| d.clamp(MIN_LENGTH, default_length()));
        Self {
            source,
            animated,
            start: 0.,
            length,
            speed: 1.,
            boomerang: false,
            fps: default_fps(),
            zoom: 1.,
            focus_x: 0.5,
            focus_y: 0.5,
            still: false,
            radius: default_radius(),
            poster: String::new(),
            anim: String::new(),
        }
    }

    /// It moves on screen.
    pub fn moving(&self) -> bool {
        self.animated && !self.still
    }

    /// Frames the animation will have.
    pub fn frames(&self) -> f64 {
        let secs = self.length / self.speed.max(0.05) as f64;
        (secs * self.fps as f64 * if self.boomerang { 2. } else { 1. }).ceil()
    }

    /// Memory the animation takes while shown, in MB.
    pub fn memory_mb(&self) -> f64 {
        if !self.moving() {
            return 0.;
        }
        self.frames() * (ANIM_PX * ANIM_PX * 4) as f64 / 1_048_576.
    }

    /// Longest `length` that keeps the frame count within `MAX_FRAMES`.
    pub fn max_length(&self, duration: Option<f64>) -> f64 {
        let per_sec = self.fps as f64 * if self.boomerang { 2. } else { 1. } / self.speed.max(0.05) as f64;
        let by_frames = MAX_FRAMES / per_sec.max(1.);
        let by_source = duration.map_or(f64::MAX, |d| (d - self.start).max(MIN_LENGTH));
        by_frames.min(by_source).min(MAX_LENGTH).max(MIN_LENGTH)
    }

    /// Pulls every setting back into range (after one of them changed).
    pub fn clamp(&mut self, duration: Option<f64>) {
        self.speed = self.speed.clamp(0.25, 4.);
        self.zoom = self.zoom.clamp(1., 4.);
        self.focus_x = self.focus_x.clamp(0., 1.);
        self.focus_y = self.focus_y.clamp(0., 1.);
        self.radius = self.radius.clamp(0., 60.);
        if let Some(d) = duration {
            self.start = self.start.clamp(0., (d - MIN_LENGTH).max(0.));
        }
        self.start = self.start.max(0.);
        self.length = self.length.clamp(MIN_LENGTH, self.max_length(duration));
    }

    /// The square crop and scale to `side` px.
    fn crop(&self, side: u32) -> String {
        let z = self.zoom.max(1.);
        format!(
            "crop=w='min(iw,ih)/{z}':h='min(iw,ih)/{z}':x='(iw-ow)*{fx}':y='(ih-oh)*{fy}',scale={side}:{side}:flags=lanczos,setsar=1",
            fx = self.focus_x,
            fy = self.focus_y,
        )
    }
}

/// The folder custom covers live in.
pub fn covers_dir(library: &Path) -> PathBuf {
    library.join("covers")
}

/// What kind of file `path` is: `Some(true)` moves, `Some(false)` is a still image.
pub fn source_kind(path: &Path) -> Option<bool> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "gif" | "mp4" | "m4v" | "mov" | "webm" | "mkv" | "avi" | "wmv" | "flv" | "mpg" | "mpeg" | "3gp" | "ogv" | "apng" => Some(true),
        "jpg" | "jpeg" | "png" | "webp" | "bmp" | "tif" | "tiff" | "avif" | "heic" => Some(false),
        _ => None,
    }
}

/// Length of a GIF / video in seconds, read from ffmpeg's description of it.
pub fn probe_duration(path: &Path) -> Option<f64> {
    let out = crate::proc::cmd("ffmpeg")
        .args(["-hide_banner", "-i"])
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .ok()?;
    let err = String::from_utf8_lossy(&out.stderr);
    let at = err.find("Duration: ")? + "Duration: ".len();
    let hms = err[at..].split(',').next()?.trim();
    let mut parts = hms.split(':');
    let (h, m, s) = (parts.next()?.parse::<f64>().ok()?, parts.next()?.parse::<f64>().ok()?, parts.next()?.parse::<f64>().ok()?);
    Some(h * 3600. + m * 60. + s).filter(|d| *d > 0.)
}

fn run(args: &[String]) -> Result<(), String> {
    let out = crate::proc::cmd("ffmpeg")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("ffmpeg didn't start: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("ffmpeg failed").trim().to_string())
    }
}

/// Renders `cover` into `dir` under names starting with `stem`, filling in `poster` / `anim`.
/// Runs ffmpeg, so call it off the UI thread.
pub fn render(cover: &PlaylistCover, dir: &Path, stem: &str) -> Result<PlaylistCover, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let src = cover.source.clone();
    if !Path::new(&src).is_file() {
        return Err("The file isn't there any more".into());
    }
    let mut out = cover.clone();
    let s = |x: &str| x.to_string();

    // Poster: the frame at `start`, square.
    let poster = format!("{stem}.jpg");
    let mut args = vec![s("-y"), s("-hide_banner"), s("-loglevel"), s("error")];
    if cover.animated && cover.start > 0. {
        args.extend([s("-ss"), format!("{:.3}", cover.start)]);
    }
    args.extend([s("-i"), src.clone(), s("-frames:v"), s("1"), s("-vf"), cover.crop(POSTER_PX), s("-q:v"), s("3")]);
    args.push(dir.join(&poster).to_string_lossy().into_owned());
    run(&args)?;
    out.poster = poster;
    out.anim = String::new();
    if !cover.moving() {
        return Ok(out);
    }

    let speed = cover.speed.max(0.05);
    let mut chain = format!("[0:v]{},setpts=PTS/{speed},fps={}", cover.crop(ANIM_PX), cover.fps);
    if cover.boomerang {
        chain.push_str(",split[f][b];[b]reverse[r];[f][r]concat=n=2:v=1:a=0");
    }
    let base = |chain: &str| {
        let mut a = vec![s("-y"), s("-hide_banner"), s("-loglevel"), s("error"), s("-ss"), format!("{:.3}", cover.start)];
        a.extend([s("-t"), format!("{:.3}", cover.length), s("-i"), src.clone(), s("-an"), s("-filter_complex"), chain.to_string()]);
        a
    };

    // Animated WebP looks far better than GIF; not every ffmpeg build can write it.
    let webp = format!("{stem}.webp");
    let mut a = base(&format!("{chain}[o]"));
    a.extend([s("-map"), s("[o]"), s("-c:v"), s("libwebp"), s("-lossless"), s("0"), s("-q:v"), s("78")]);
    a.extend([s("-compression_level"), s("4"), s("-loop"), s("0")]);
    a.push(dir.join(&webp).to_string_lossy().into_owned());
    if run(&a).is_ok() {
        out.anim = webp;
        return Ok(out);
    }
    let _ = std::fs::remove_file(dir.join(&webp));
    let gif = format!("{stem}.gif");
    let mut a = base(&format!("{chain},split[x][y];[x]palettegen=max_colors=255:stats_mode=diff[p];[y][p]paletteuse=dither=sierra2_4a[o]"));
    a.extend([s("-map"), s("[o]"), s("-loop"), s("0")]);
    a.push(dir.join(&gif).to_string_lossy().into_owned());
    run(&a)?;
    out.anim = gif;
    Ok(out)
}

/// Deletes previews left behind when the app was closed with the editor open.
pub fn remove_previews(dir: &Path) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if f.file_name().to_string_lossy().starts_with("preview-") {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// Deletes the rendered files of `cover`.
pub fn remove_files(cover: &PlaylistCover, dir: &Path) {
    for f in [&cover.poster, &cover.anim] {
        if !f.is_empty() {
            let _ = std::fs::remove_file(dir.join(f));
        }
    }
}

/// Copies the rendered files of `cover` under new names, so a duplicate playlist owns its own.
pub fn copy_files(cover: &PlaylistCover, dir: &Path, stem: &str) -> PlaylistCover {
    let mut out = cover.clone();
    for f in [&mut out.poster, &mut out.anim] {
        if f.is_empty() {
            continue;
        }
        let ext = Path::new(f.as_str()).extension().and_then(|x| x.to_str()).unwrap_or("jpg").to_string();
        let name = format!("{stem}.{ext}");
        // A failed copy leaves the file shared with the original, which is still correct.
        if std::fs::copy(dir.join(&*f), dir.join(&name)).is_ok() {
            *f = name;
        }
    }
    out
}

/// Gives a cover made for a new playlist to the playlist called `name`. Returns the cover back
/// when it can't be used (no such playlist, or it already has a cover), so its files can go.
pub fn attach_new(lib: &mut crate::cache::Library, name: &str, cover: PlaylistCover) -> Option<PlaylistCover> {
    match lib.playlists.iter_mut().find(|p| p.name.eq_ignore_ascii_case(name)) {
        Some(pl) if pl.cover.is_none() => {
            pl.cover = Some(cover);
            None
        }
        _ => Some(cover),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_is_capped_by_frames_and_source() {
        let mut c = PlaylistCover::new("x.mp4".into(), true, Some(60.));
        c.fps = 30;
        c.boomerang = true;
        c.length = 20.;
        c.clamp(Some(60.));
        assert!(c.frames() <= MAX_FRAMES + 1.);
        c.boomerang = false;
        c.fps = 10;
        c.start = 58.;
        c.length = 10.;
        c.clamp(Some(60.));
        assert!(c.start + c.length <= 60.0001);
    }

    #[test]
    fn kinds() {
        assert_eq!(source_kind(Path::new("a.GIF")), Some(true));
        assert_eq!(source_kind(Path::new("a.mp4")), Some(true));
        assert_eq!(source_kind(Path::new("a.png")), Some(false));
        assert_eq!(source_kind(Path::new("a.txt")), None);
    }
}
