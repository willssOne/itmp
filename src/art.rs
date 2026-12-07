//! Pictures. Terminals that speak sixel or the kitty protocol (foot, kitty,
//! ghostty, wezterm) get real pixels; others get 2x3 "sextant" block characters.

use crate::cache::{audio_dir, sanitize_slug};
use crossterm::{cursor::MoveTo, queue, style::Print};
use image::{imageops::FilterType, DynamicImage, ImageReader};
use ratatui::{buffer::Buffer, layout::Rect, style::Color, widgets::Widget, Frame};
use ratatui_image::{
    picker::{Picker, ProtocolType},
    protocol::Protocol,
    Image, Resize,
};
use std::{
    collections::{HashMap, HashSet},
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        mpsc::{self, Receiver},
        Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

enum Rendered {
    Pixels(Protocol),
    /// One row of `(glyph, fg, bg)` cells per text row.
    Blocks(Vec<Vec<(char, Color, Color)>>),
}

/// A picture of one file at one cell size.
type Key = (PathBuf, u16, u16);

struct Slot {
    rendered: Option<Rendered>,
    last_used: u64,
}

struct Job {
    key: Key,
    generation: u64,
}

/// Work shared with the decoder threads: a newest-first stack, so the rows the
/// user just scrolled to are decoded before ones already scrolled past.
#[derive(Default)]
struct Queue {
    jobs: Mutex<Vec<Job>>,
    ready: Condvar,
}

/// Decoded pictures kept in memory; the least recently drawn go first.
const MAX_SLOTS: usize = 384;
/// Decoder threads.
const WORKERS: usize = 3;
/// Jobs older than this many newer requests are dropped (scrolled away).
const MAX_JOBS: usize = 48;
/// Time per frame that may be spent decoding small pictures inline, so
/// already-thumbnailed covers appear without a placeholder frame.
const INLINE_BUDGET: Duration = Duration::from_millis(6);

#[derive(Default)]
pub struct Art {
    picker: Option<Picker>,
    cache: HashMap<Key, Slot>,
    pending: HashSet<Key>,
    queue: Option<Arc<Queue>>,
    done: Option<Receiver<(Key, u64, Option<Rendered>)>>,
    generation: u64,
    frame: u64,
    /// What each picture area showed last, kept up while its new picture decodes.
    last_in_area: HashMap<Rect, Key>,
    queued: Vec<(PathBuf, Rect)>,
    /// Pixel pictures wanted in this frame, and those already on the terminal.
    placed: Vec<(Key, Rect)>,
    shown: Vec<(Key, Rect)>,
    screen: Rect,
}

pub fn open_image(path: &Path) -> Option<DynamicImage> {
    ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()
}

impl Art {
    /// Asks the terminal what it can draw. Call once, in raw mode, before reading input.
    pub fn detect(background: Color) -> Self {
        let blocks_only = env::var("ITMP_GRAPHICS").is_ok_and(|v| v == "blocks")
            // Multiplexers mangle or swallow image escapes.
            || env::var_os("TMUX").is_some()
            || env::vars_os().any(|(k, _)| k.to_string_lossy().starts_with("HERDR"));
        let picker = (!blocks_only)
            .then(|| Picker::from_query_stdio().ok())
            .flatten()
            .filter(|p| p.protocol_type() != ProtocolType::Halfblocks)
            .map(|mut p| {
                if let Color::Rgb(r, g, b) = background {
                    p.set_background_color([r, g, b, 255]);
                }
                p
            });
        let mut art = Art {
            picker,
            ..Art::default()
        };
        art.start_workers();
        thread::spawn(prune_minis);
        art
    }

    fn start_workers(&mut self) {
        let queue = Arc::new(Queue::default());
        let (tx, rx) = mpsc::channel();
        for _ in 0..WORKERS {
            let queue = queue.clone();
            let tx = tx.clone();
            let picker = self.picker.clone();
            thread::spawn(move || loop {
                let job = {
                    let mut jobs = queue.jobs.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        if let Some(job) = jobs.pop() {
                            break job;
                        }
                        jobs = queue.ready.wait(jobs).unwrap_or_else(|e| e.into_inner());
                    }
                };
                let (path, cols, rows) = &job.key;
                let rendered = render(path, *cols, *rows, picker.as_ref());
                if tx.send((job.key, job.generation, rendered)).is_err() {
                    return;
                }
            });
        }
        self.queue = Some(queue);
        self.done = Some(rx);
    }

    pub fn describe(&self) -> &'static str {
        match self.picker.as_ref().map(Picker::protocol_type) {
            Some(ProtocolType::Sixel) => "full resolution (sixel)",
            Some(ProtocolType::Kitty) => "full resolution (kitty graphics)",
            Some(_) => "full resolution",
            None => "block characters (run itmp in foot for full resolution)",
        }
    }

    /// Ask for `path` to be drawn, square and centred, inside `area`.
    pub fn queue(&mut self, path: PathBuf, area: Rect) {
        self.queued.push((path, area));
    }

    /// Forget decoded pictures (their files changed).
    pub fn forget(&mut self) {
        self.generation += 1;
        self.cache.clear();
        self.pending.clear();
        self.last_in_area.clear();
        self.shown.clear();
        if let Some(q) = &self.queue {
            q.jobs.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
    }

    /// The terminal was wiped: send pixel pictures again, but keep them decoded.
    pub fn repaint(&mut self) {
        self.shown.clear();
    }

    /// Takes in pictures the decoder threads have finished.
    fn collect(&mut self) {
        let Some(done) = &self.done else { return };
        while let Ok((key, generation, rendered)) = done.try_recv() {
            if generation != self.generation {
                continue;
            }
            self.pending.remove(&key);
            self.cache.insert(
                key,
                Slot {
                    rendered,
                    last_used: self.frame,
                },
            );
        }
    }

    fn request(&mut self, key: Key) {
        let Some(q) = &self.queue else { return };
        if !self.pending.insert(key.clone()) {
            return;
        }
        let mut jobs = q.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if jobs.len() >= MAX_JOBS {
            let stale = jobs.len() + 1 - MAX_JOBS;
            for old in jobs.drain(..stale) {
                self.pending.remove(&old.key);
            }
        }
        jobs.push(Job {
            key,
            generation: self.generation,
        });
        q.ready.notify_one();
    }

    /// Drops the least recently drawn pictures once the cache is full.
    fn evict(&mut self) {
        if self.cache.len() <= MAX_SLOTS {
            return;
        }
        let mut ages: Vec<u64> = self.cache.values().map(|s| s.last_used).collect();
        ages.sort_unstable();
        let cutoff = ages[self.cache.len() - MAX_SLOTS * 3 / 4];
        let frame = self.frame;
        self.cache
            .retain(|_, s| s.last_used >= cutoff || s.last_used == frame);
    }

    /// Lays out the queued pictures, skipping any hidden under a popup. Block
    /// pictures are drawn here; pixel ones only reserve their cells (see `present`).
    /// Pictures not decoded yet are handed to the decoder threads; small ones whose
    /// thumbnail is already on disk are decoded right away, within a time budget.
    pub fn flush(&mut self, f: &mut Frame, covered: &[Rect]) {
        self.frame += 1;
        self.collect();
        self.placed.clear();
        if self.screen != f.area() {
            // A resize wipes the terminal.
            self.screen = f.area();
            self.shown.clear();
            self.last_in_area.clear();
        }
        let started = Instant::now();
        let font = self.picker.as_ref().map(Picker::font_size);
        for (path, area) in std::mem::take(&mut self.queued) {
            let area = area.intersection(f.area());
            if area.is_empty() || covered.iter().any(|c| c.intersects(area)) {
                continue;
            }
            let (cols, rows) = square(area, font);
            if cols == 0 || rows == 0 {
                continue;
            }
            let key: Key = (path, cols, rows);
            if !self.cache.contains_key(&key) && !self.pending.contains(&key) {
                let small = fits_mini(cols, rows, font);
                if small && started.elapsed() < INLINE_BUDGET && mini_path(&key.0).is_some_and(|m| m.is_file()) {
                    let rendered = render(&key.0, cols, rows, self.picker.as_ref());
                    self.cache.insert(
                        key.clone(),
                        Slot {
                            rendered,
                            last_used: self.frame,
                        },
                    );
                } else {
                    self.request(key.clone());
                }
            }
            // While a new picture decodes, keep showing the old one in its place.
            let shown_key = if self.cache.contains_key(&key) {
                self.last_in_area.insert(area, key.clone());
                key
            } else {
                match self.last_in_area.get(&area) {
                    Some(old) if self.cache.contains_key(old) => old.clone(),
                    _ => continue,
                }
            };
            let frame = self.frame;
            let Some(slot) = self.cache.get_mut(&shown_key) else { continue };
            slot.last_used = frame;
            let at = Rect::new(area.x + (area.width - cols) / 2, area.y, cols, rows);
            match &slot.rendered {
                Some(Rendered::Pixels(_)) => {
                    let buf = f.buffer_mut();
                    for y in at.top()..at.bottom() {
                        for x in at.left()..at.right() {
                            let cell = &mut buf[(x, y)];
                            cell.reset();
                            cell.set_skip(true);
                        }
                    }
                    self.placed.push((shown_key, at));
                }
                Some(Rendered::Blocks(rows)) => {
                    let buf = f.buffer_mut();
                    for (dy, row) in rows.iter().enumerate() {
                        for (dx, &(ch, fg, bg)) in row.iter().enumerate() {
                            let (x, y) = (at.x + dx as u16, at.y + dy as u16);
                            if x < at.right() && y < at.bottom() {
                                buf[(x, y)].set_char(ch).set_fg(fg).set_bg(bg);
                            }
                        }
                    }
                }
                None => {}
            }
        }
        self.evict();
    }

    /// Sends new pixel pictures to the terminal, after the text has been drawn.
    /// Kept outside the text buffer so unchanged pictures are never re-sent.
    pub fn present(&mut self, out: &mut impl Write) -> io::Result<()> {
        for place in &self.placed {
            if self.shown.contains(place) {
                continue;
            }
            let (key, at) = place;
            let Some(Slot {
                rendered: Some(Rendered::Pixels(picture)),
                ..
            }) = self.cache.get(key)
            else {
                continue;
            };
            let mut scratch = Buffer::empty(*at);
            Image::new(picture).render(*at, &mut scratch);
            for y in at.top()..at.bottom() {
                for x in at.left()..at.right() {
                    let cell = &scratch[(x, y)];
                    if !cell.skip && cell.symbol() != " " {
                        queue!(out, MoveTo(x, y), Print(cell.symbol()))?;
                    }
                }
            }
        }
        self.shown.clone_from(&self.placed);
        out.flush()
    }
}

/// Largest square-looking cell rectangle that fits.
fn square(area: Rect, font: Option<(u16, u16)>) -> (u16, u16) {
    let (fw, fh) = font.unwrap_or((1, 2));
    let (fw, fh) = (fw.max(1) as u32, fh.max(1) as u32);
    let (w, h) = (area.width as u32, area.height as u32);
    let cols = (h * fh + fw / 2) / fw;
    if cols <= w {
        (cols as u16, h as u16)
    } else {
        (w as u16, ((w * fw + fh / 2) / fh).min(h) as u16)
    }
}

// ---------------------------------------------------------------------------
// Mini thumbnails: a small square copy of every cover, kept on disk, so list
// rows never decode and shrink a full-size picture again.
// ---------------------------------------------------------------------------

/// Side of a mini thumbnail in pixels.
const MINI: u32 = 160;
/// Mini thumbnails kept on disk before the oldest are removed.
const MAX_MINIS: usize = 3000;

fn mini_dir() -> PathBuf {
    audio_dir().join(".meta_cache").join("mini")
}

/// Pixel size of a picture `cols` x `rows` cells big.
fn target_px(cols: u16, rows: u16, font: Option<(u16, u16)>) -> (u32, u32) {
    match font {
        Some((fw, fh)) => (cols as u32 * fw as u32, rows as u32 * fh as u32),
        None => (cols as u32 * 2, rows as u32 * 3),
    }
}

fn fits_mini(cols: u16, rows: u16, font: Option<(u16, u16)>) -> bool {
    let (w, h) = target_px(cols, rows, font);
    w <= MINI && h <= MINI
}

/// Where the mini thumbnail of `path` lives; it changes when the file does.
fn mini_path(path: &Path) -> Option<PathBuf> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    // FNV-1a: stable across builds, unlike std's hasher.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let s = path.to_string_lossy();
    for b in s
        .as_bytes()
        .iter()
        .chain(&mtime.to_le_bytes())
        .chain(&meta.len().to_le_bytes())
    {
        h = (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    Some(mini_dir().join(format!("{h:016x}.png")))
}

/// The square, centre-cropped picture to scale from: the mini thumbnail when it is
/// big enough, else the full file (writing the mini thumbnail on the way).
fn source_square(path: &Path, want: (u32, u32)) -> Option<DynamicImage> {
    let mini = mini_path(path);
    let small = want.0 <= MINI && want.1 <= MINI;
    if small {
        if let Some(img) = mini.as_deref().and_then(open_image) {
            return Some(img);
        }
    }
    let img = open_image(path)?;
    // Centre-crop wide video thumbnails to a square instead of squashing them.
    let side = img.width().min(img.height());
    let img = img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side);
    if let Some(mini) = mini {
        if !mini.is_file() {
            let thumb = if side > MINI {
                shrink(&img, MINI, MINI)
            } else {
                img.clone()
            };
            let _ = fs::create_dir_all(mini_dir());
            let tmp = mini.with_extension(format!("{}.tmp", std::process::id()));
            if thumb.to_rgb8().save_with_format(&tmp, image::ImageFormat::Png).is_ok() {
                let _ = fs::rename(&tmp, &mini);
            } else {
                let _ = fs::remove_file(&tmp);
            }
        }
    }
    Some(img)
}

/// High-quality downscale that stays fast for big reductions: a cheap box
/// pre-shrink to about twice the target, then Lanczos for the last step.
fn shrink(img: &DynamicImage, w: u32, h: u32) -> DynamicImage {
    let img = if img.width() > w * 3 && img.height() > h * 3 {
        img.thumbnail(w * 2, h * 2)
    } else {
        img.clone()
    };
    img.resize_to_fill(w, h, FilterType::Lanczos3)
}

/// Removes the oldest mini thumbnails once there are too many.
fn prune_minis() {
    let Ok(dir) = fs::read_dir(mini_dir()) else { return };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = dir
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    if files.len() <= MAX_MINIS {
        return;
    }
    files.sort();
    let extra = files.len() - MAX_MINIS * 9 / 10;
    for (_, path) in files.into_iter().take(extra) {
        let _ = fs::remove_file(path);
    }
}

fn render(path: &Path, cols: u16, rows: u16, picker: Option<&Picker>) -> Option<Rendered> {
    let font = picker.map(Picker::font_size);
    let (w, h) = target_px(cols, rows, font);
    let img = source_square(path, (w, h))?;
    match picker {
        Some(p) => {
            let img = shrink(&img, w, h);
            p.new_protocol(img, Rect::new(0, 0, cols, rows), Resize::Fit(None))
                .ok()
                .map(Rendered::Pixels)
        }
        None => Some(Rendered::Blocks(sextant_rows(&img, cols as u32, rows as u32))),
    }
}

/// The 2x3 mosaic character for a bit mask (bit 0 = top left, bit 5 = bottom right).
fn sextant(mask: u32) -> char {
    match mask {
        0 => ' ',
        21 => '▌',
        42 => '▐',
        63 => '█',
        m => char::from_u32(0x1FB00 + m - 1 - (m > 21) as u32 - (m > 42) as u32).unwrap_or(' '),
    }
}

/// Each cell gets the two colours that best split its six pixels.
fn sextant_rows(img: &DynamicImage, cols: u32, rows: u32) -> Vec<Vec<(char, Color, Color)>> {
    let px = shrink(img, cols * 2, rows * 3).unsharpen(0.6, 2).to_rgb8();
    let dist = |a: [u8; 3], b: [u8; 3]| -> i32 {
        (0..3).map(|i| (a[i] as i32 - b[i] as i32).pow(2)).sum()
    };
    (0..rows)
        .map(|row| {
            (0..cols)
                .map(|col| {
                    let cell: [[u8; 3]; 6] = std::array::from_fn(|i| {
                        px.get_pixel(col * 2 + (i as u32 % 2), row * 3 + (i as u32 / 2)).0
                    });
                    // Seed with the two most different pixels, then average each side.
                    let (mut a, mut b, mut far) = (0, 0, -1);
                    for i in 0..6 {
                        for j in i + 1..6 {
                            let d = dist(cell[i], cell[j]);
                            if d > far {
                                (a, b, far) = (i, j, d);
                            }
                        }
                    }
                    let mut mask = 0u32;
                    let mut sum = [[0u32; 4]; 2];
                    for (i, p) in cell.iter().enumerate() {
                        let fg = dist(*p, cell[a]) <= dist(*p, cell[b]);
                        if fg {
                            mask |= 1 << i;
                        }
                        let side = &mut sum[fg as usize];
                        for c in 0..3 {
                            side[c] += p[c] as u32;
                        }
                        side[3] += 1;
                    }
                    let avg = |s: [u32; 4]| {
                        let n = s[3].max(1);
                        Color::Rgb((s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8)
                    };
                    let fg = avg(sum[1]);
                    let bg = if sum[0][3] == 0 { fg } else { avg(sum[0]) };
                    (sextant(mask), fg, bg)
                })
                .collect()
        })
        .collect()
}

fn thumb_cache_dir() -> PathBuf {
    audio_dir().join(".meta_cache").join("thumbs")
}

/// Returns the cached thumbnail/avatar path immediately if it is already on disk.
pub fn cached_remote_image(key: &str) -> Option<PathBuf> {
    let dest = thumb_cache_dir().join(format!("{}.img", sanitize_slug(key)));
    if dest.is_file() && fs::metadata(&dest).map(|m| m.len() > 256).unwrap_or(false) {
        Some(dest)
    } else {
        None
    }
}

/// Downloads a remote thumbnail/avatar image into the persistent metadata cache
/// (`<audio_dir>/.meta_cache/thumbs/`) so visited artists, albums & search results load instantly.
pub fn fetch_remote_image_to_temp(url: &str, key: &str) -> Option<PathBuf> {
    if url.trim().is_empty() {
        return None;
    }
    if let Some(existing) = cached_remote_image(key) {
        return Some(existing);
    }
    let dir = thumb_cache_dir();
    let _ = fs::create_dir_all(&dir);
    let dest = dir.join(format!("{}.img", sanitize_slug(key)));
    let status = Command::new("curl")
        .args(["-sL", "--max-time", "6", "-o", dest.to_str()?, url])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?;
    if status.success() && fs::metadata(&dest).map(|m| m.len() > 256).unwrap_or(false) {
        Some(dest)
    } else {
        let _ = fs::remove_file(&dest);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sextant_table_matches_unicode() {
        assert_eq!(sextant(1), '\u{1FB00}');
        assert_eq!(sextant(20), '\u{1FB13}');
        assert_eq!(sextant(22), '\u{1FB14}');
        assert_eq!(sextant(62), '\u{1FB3B}');
    }
}
