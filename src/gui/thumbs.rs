//! Small cached thumbnails for list rows, made off the UI thread.
//!
//! Full-size covers can be 1000+ px; decoding one per visible row would eat memory and
//! stall scrolling. Rows ask for a 96 px JPEG kept in `<audio dir>/.thumbs/`.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use gpui::Context;

use super::Player;
use crate::App as Engine;

const THUMB_PX: u32 = 112;
/// Album cards and artist grid tiles.
pub const LARGE_PX: u32 = 256;
/// Full Player & local Album/Artist hero artwork (caps multi-thousand-px raw covers).
pub const HERO_PX: u32 = 512;
const MAX_IN_FLIGHT: usize = 6;

#[derive(Default)]
pub struct Thumbs {
    /// cover file name -> thumbnail path (None = no usable image)
    ready: HashMap<String, Option<PathBuf>>,
    pending: HashSet<String>,
    wanted: Vec<String>,
    /// Followed-artist photos already on disk (checked at most every few seconds when missing).
    artists: HashMap<String, (Option<PathBuf>, std::time::Instant)>,
    /// cover -> vivid average colour (for tinted headers and glows)
    tints: HashMap<String, Option<gpui::Hsla>>,
}

impl Thumbs {
    /// Cached photo of an artist (downloaded by the engine when their page was opened).
    pub fn artist(&mut self, name: &str) -> Option<PathBuf> {
        let now = std::time::Instant::now();
        match self.artists.get(name) {
            Some((Some(p), _)) => return Some(p.clone()),
            Some((None, at)) if now.duration_since(*at).as_secs() < 5 => return None,
            _ => {}
        }
        let found = crate::art::cached_remote_image(&format!("artist-{name}"));
        self.artists.insert(name.to_string(), (found.clone(), now));
        found
    }

    /// Thumbnail for a track's cover if it is ready; queues it otherwise.
    pub fn get(&mut self, eng: &Engine, fname: &str) -> Option<PathBuf> {
        self.get_sized(eng, fname, THUMB_PX)
    }

    /// A sharper thumbnail for big artwork (album cards).
    pub fn get_large(&mut self, eng: &Engine, fname: &str) -> Option<PathBuf> {
        self.get_sized(eng, fname, LARGE_PX)
    }

    /// Crisp 512px artwork for Full Player and local Album/Artist heroes (avoids decoding raw 3000px covers).
    pub fn get_hero(&mut self, eng: &Engine, fname: &str) -> Option<PathBuf> {
        self.get_sized(eng, fname, HERO_PX)
    }

    fn get_sized(&mut self, eng: &Engine, fname: &str, size: u32) -> Option<PathBuf> {
        let cover = eng.lib.entries.get(fname)?.cover.as_ref()?;
        let key = if size == THUMB_PX { cover.clone() } else { format!("{cover}@{size}") };
        match self.ready.get(&key) {
            Some(p) => p.clone(),
            None => {
                if !self.pending.contains(&key) && !self.wanted.iter().any(|w| w == &key) {
                    self.wanted.push(key);
                }
                None
            }
        }
    }

    /// A vivid colour taken from a song's cover (computed off the UI thread alongside its thumbnail).
    pub fn tint(&mut self, eng: &Engine, fname: &str) -> Option<gpui::Hsla> {
        let cover = eng.lib.entries.get(fname)?.cover.clone()?;
        if let Some(t) = self.tints.get(&cover) {
            return *t;
        }
        // Trigger off-thread thumbnail + tint generation without ever blocking the UI thread on image::open.
        let _ = self.get(eng, fname);
        None
    }

    /// Blurred, dithered, full-window backdrop made from a song's cover.
    pub fn backdrop(&mut self, eng: &Engine, fname: &str) -> Option<PathBuf> {
        self.artwork(eng, fname, "backdrop")
    }

    pub fn cinema(&mut self, eng: &Engine, fname: &str) -> Option<PathBuf> {
        self.artwork(eng, fname, "cinema")
    }

    fn artwork(&mut self, eng: &Engine, fname: &str, kind: &str) -> Option<PathBuf> {
        let cover = eng.lib.entries.get(fname)?.cover.as_ref()?;
        let key = format!("{cover}@{kind}");
        match self.ready.get(&key) {
            Some(p) => p.clone(),
            None => {
                if !self.pending.contains(&key) && !self.wanted.iter().any(|w| w == &key) {
                    self.wanted.push(key);
                }
                None
            }
        }
    }

    /// Starts background work for queued thumbnails (newest requests first).
    pub fn pump(&mut self, eng: &Engine, cx: &mut Context<Player>) {
        while self.pending.len() < MAX_IN_FLIGHT {
            let Some(key) = self.wanted.pop() else { break };
            self.pending.insert(key.clone());
            let (cover, kind) = split_key(&key);
            let src = eng.dir.join(&cover);
            let bg = cx.background_executor().clone();
            let thumbs_dir = eng.dir.join(".thumbs");
            let need_tint = kind.is_none() && !self.tints.contains_key(&cover);
            let cover_name = cover.clone();
            let cover_c = key.clone();
            cx.spawn(async move |this, cx| {
                let (made, tint) = bg
                    .spawn(async move {
                        let made = match kind.as_deref() {
                            Some("cinema") => make_cinema(&src, &thumbs_dir.join(format!("{}.cinema2.png", safe_name(&cover)))),
                            Some("backdrop") => make_backdrop(&src, &thumbs_dir.join(backdrop_name(&cover))),
                            Some(n) => {
                                let px: u32 = n.parse().unwrap_or(THUMB_PX);
                                make_thumb(&src, &thumbs_dir.join(thumb_name(&cover, px)), px)
                            }
                            None => make_thumb(&src, &thumbs_dir.join(thumb_name(&cover, THUMB_PX)), THUMB_PX),
                        };
                        let tint = if need_tint {
                            made.as_deref().and_then(compute_tint)
                        } else {
                            None
                        };
                        (made, tint)
                    })
                    .await;
                let cover = cover_c;
                let _ = this.update(cx, |p, cx| {
                    p.thumbs.pending.remove(&cover);
                    p.thumbs.ready.insert(cover, made);
                    if need_tint {
                        p.thumbs.tints.insert(cover_name, tint);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        // Rows scrolled out of view a long time ago aren't worth decoding first.
        if self.wanted.len() > 64 {
            let drop = self.wanted.len() - 64;
            self.wanted.drain(..drop);
        }
    }
}

/// A key is a cover's file name, plus `@size` or `@kind`. File names can have an '@' of their own.
fn split_key(key: &str) -> (String, Option<String>) {
    match key.rsplit_once('@') {
        Some((cover, kind)) if matches!(kind, "cinema" | "backdrop") || kind.parse::<u32>().is_ok() => (cover.into(), Some(kind.into())),
        _ => (key.into(), None),
    }
}

#[test]
fn covers_with_an_at_sign_keep_their_name() {
    assert_eq!(split_key("me@home.jpg"), ("me@home.jpg".into(), None));
    assert_eq!(split_key("me@home.jpg@backdrop"), ("me@home.jpg".into(), Some("backdrop".into())));
    assert_eq!(split_key("a.png@512"), ("a.png".into(), Some("512".into())));
}

fn safe_name(cover: &str) -> String {
    cover
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '_' })
        .collect()
}

fn thumb_name(cover: &str, px: u32) -> String {
    format!("{}.{px}.jpg", safe_name(cover))
}

fn backdrop_name(cover: &str) -> String {
    format!("{}.backdrop3.png", safe_name(cover))
}

fn compute_tint(thumb: &Path) -> Option<gpui::Hsla> {
    let img = crate::art::open_image(thumb)?.to_rgb8();
    let (mut r, mut g, mut b, mut w) = (0f32, 0f32, 0f32, 0f32);
    for p in img.pixels().step_by(3) {
        let [pr, pg, pb] = p.0.map(|v| v as f32 / 255.);
        let mx = pr.max(pg).max(pb);
        let mn = pr.min(pg).min(pb);
        let sat = if mx > 0. { (mx - mn) / mx } else { 0. };
        let wt = 0.04 + sat * sat * mx;
        r += pr * wt;
        g += pg * wt;
        b += pb * wt;
        w += wt;
    }
    if w <= 0. {
        return None;
    }
    let c: gpui::Hsla = gpui::Rgba { r: r / w, g: g / w, b: b / w, a: 1. }.into();
    // Keep it lively but legible on the dark UI.
    Some(gpui::hsla(c.h, (c.s * 1.25).clamp(0.25, 0.9), c.l.clamp(0.38, 0.6), 1.))
}

fn is_fresh(src: &Path, dst: &Path) -> bool {
    let (Ok(sm), Ok(m)) = (std::fs::metadata(src), std::fs::metadata(dst)) else { return false };
    let fresh = match (m.modified(), sm.modified()) {
        (Ok(t), Ok(s)) => t >= s,
        _ => true,
    };
    fresh && m.len() > 0
}

// Feather the edges into the full-bleed backdrop. Keep the original aspect ratio
// and cache one softened image for all window sizes.
fn make_cinema(src: &Path, dst: &Path) -> Option<PathBuf> {
    if is_fresh(src, dst) {
        return Some(dst.to_path_buf());
    }
    let mut art = crate::art::open_image(src)?.resize(640, 640, image::imageops::FilterType::Triangle)
        .blur(1.15).to_rgba8();
    let (w, h) = art.dimensions();
    for (x, y, pixel) in art.enumerate_pixels_mut() {
        let edge = (x.min(w - 1 - x) as f32 / w as f32)
            .min(y.min(h - 1 - y) as f32 / h as f32);
        let t = (edge / 0.095).min(1.);
        pixel[3] = (pixel[3] as f32 * t * t * (3. - 2. * t)) as u8;
    }
    std::fs::create_dir_all(dst.parent()?).ok()?;
    let tmp = dst.with_extension("tmp");
    art.save_with_format(&tmp, image::ImageFormat::Png).ok()?;
    std::fs::rename(tmp, dst).ok()?;
    Some(dst.to_path_buf())
}

/// Full-window backdrop: the cover shrunk, blurred twice (small then large, so there are no
/// blocky edges), slightly saturated and darkened, and dithered so dark gradients don't band.
fn make_backdrop(src: &Path, dst: &Path) -> Option<PathBuf> {
    use image::{imageops, Rgb, RgbImage};
    if is_fresh(src, dst) {
        return Some(dst.to_path_buf());
    }
    let img = crate::art::open_image(src)?.to_rgb8();
    let small = imageops::resize(&img, 48, 48, imageops::FilterType::Triangle);
    let small = imageops::blur(&small, 2.2);
    let big = imageops::resize(&small, 256, 256, imageops::FilterType::CatmullRom);
    let big = imageops::blur(&big, 3.0);
    let mut out = RgbImage::new(256, 256);
    let mut seed: u32 = 0x9e37_79b9;
    for (x, y, p) in big.enumerate_pixels() {
        let [r, g, b] = p.0.map(|v| v as f32);
        // Saturation boost around the luma, then a gentle darken.
        let l = 0.299 * r + 0.587 * g + 0.114 * b;
        let sat = |c: f32| (l + (c - l) * 1.35) * 0.82;
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let n = (seed & 0xff) as f32 / 255. * 2. - 1.;
        let px = |c: f32| (sat(c) + n * 1.6).round().clamp(0., 255.) as u8;
        out.put_pixel(x, y, Rgb([px(r), px(g), px(b)]));
    }
    std::fs::create_dir_all(dst.parent()?).ok()?;
    let tmp = dst.with_extension("tmp");
    out.save_with_format(&tmp, image::ImageFormat::Png).ok()?;
    std::fs::rename(&tmp, dst).ok()?;
    Some(dst.to_path_buf())
}

fn make_thumb(src: &Path, dst: &Path, px: u32) -> Option<PathBuf> {
    let src_meta = std::fs::metadata(src).ok()?;
    if let Ok(m) = std::fs::metadata(dst) {
        let fresh = match (m.modified(), src_meta.modified()) {
            (Ok(t), Ok(s)) => t >= s,
            _ => true,
        };
        if fresh && m.len() > 0 {
            return Some(dst.to_path_buf());
        }
    }
    let img = crate::art::open_image(src)?;
    // Center-crop to a square, then shrink.
    let (w, h) = (img.width(), img.height());
    let side = w.min(h);
    let square = img.crop_imm((w - side) / 2, (h - side) / 2, side, side);
    let small = square.resize_exact(px, px, image::imageops::FilterType::Lanczos3).to_rgb8();
    std::fs::create_dir_all(dst.parent()?).ok()?;
    let tmp = dst.with_extension("tmp");
    small.save_with_format(&tmp, image::ImageFormat::Jpeg).ok()?;
    std::fs::rename(&tmp, dst).ok()?;
    Some(dst.to_path_buf())
}
