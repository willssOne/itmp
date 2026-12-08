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
const MAX_IN_FLIGHT: usize = 6;

#[derive(Default)]
pub struct Thumbs {
    /// cover file name -> thumbnail path (None = no usable image)
    ready: HashMap<String, Option<PathBuf>>,
    pending: HashSet<String>,
    wanted: Vec<String>,
    /// Followed-artist photos already on disk (checked at most every few seconds when missing).
    artists: HashMap<String, (Option<PathBuf>, std::time::Instant)>,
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
        let cover = eng.lib.entries.get(fname)?.cover.as_ref()?;
        match self.ready.get(cover) {
            Some(p) => p.clone(),
            None => {
                if !self.pending.contains(cover) && !self.wanted.iter().any(|w| w == cover) {
                    self.wanted.push(cover.clone());
                }
                None
            }
        }
    }

    /// Starts background work for queued thumbnails (newest requests first).
    pub fn pump(&mut self, eng: &Engine, cx: &mut Context<Player>) {
        while self.pending.len() < MAX_IN_FLIGHT {
            let Some(cover) = self.wanted.pop() else { break };
            self.pending.insert(cover.clone());
            let src = eng.dir.join(&cover);
            let dst = eng.dir.join(".thumbs").join(thumb_name(&cover));
            let bg = cx.background_executor().clone();
            cx.spawn(async move |this, cx| {
                let made = bg.spawn(async move { make_thumb(&src, &dst) }).await;
                let _ = this.update(cx, |p, cx| {
                    p.thumbs.pending.remove(&cover);
                    p.thumbs.ready.insert(cover, made);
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

fn thumb_name(cover: &str) -> String {
    let safe: String = cover
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '_' })
        .collect();
    format!("{safe}.{THUMB_PX}.jpg")
}

fn make_thumb(src: &Path, dst: &Path) -> Option<PathBuf> {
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
    let img = image::open(src).ok()?;
    // Center-crop to a square, then shrink.
    let (w, h) = (img.width(), img.height());
    let side = w.min(h);
    let square = img.crop_imm((w - side) / 2, (h - side) / 2, side, side);
    let small = square.thumbnail(THUMB_PX, THUMB_PX).to_rgb8();
    std::fs::create_dir_all(dst.parent()?).ok()?;
    let tmp = dst.with_extension("tmp");
    small.save_with_format(&tmp, image::ImageFormat::Jpeg).ok()?;
    std::fs::rename(&tmp, dst).ok()?;
    Some(dst.to_path_buf())
}
