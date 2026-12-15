//! Image cache that forgets covers nobody is looking at.
//!
//! GPUI's default `img()` path keeps every decoded image (and its GPU atlas tile) for the
//! life of the app, so browsing albums and artists only ever grew memory. This cache keeps
//! what was drawn recently plus a small budget of recent extras, and frees the rest.
//!
//! Parts of the window are cached views that replay last frame's drawing without asking for
//! their images again, so "not requested lately" doesn't prove "not on screen". Before
//! freeing anything the cache asks for one full redraw (`wants_refresh`); everything visible
//! re-requests its image during that frame, and only what wasn't requested is dropped.

use std::{collections::HashMap, sync::Arc, time::Duration, time::Instant};

use futures::FutureExt as _;
use gpui::{
    App, Asset as _, ImageCache, ImageCacheError, ImageCacheItem, ImgResourceLoader, RenderImage, Resource,
    Window,
};

/// Stale images kept anyway (most recent first), so going back a page doesn't re-decode.
/// CPU pixel buffers are released immediately after GPU upload, so this bounds GPU atlas usage.
const KEEP_BYTES: usize = 6 << 20;
/// Stale images older than this aren't kept even within the budget.
const KEEP_FOR: Duration = Duration::from_secs(45);
/// How long an image may go unrequested before it is a candidate for freeing.
const STALE_AFTER: Duration = Duration::from_secs(6);
/// How often to look for stale images.
const SWEEP_EVERY: Duration = Duration::from_secs(4);

struct Entry {
    item: ImageCacheItem,
    used: Instant,
    bytes: usize,
}

pub struct LruImages {
    entries: HashMap<Resource, Entry>,
    last_sweep: Instant,
    /// Set when a full redraw was requested to find out what's really on screen.
    marked_at: Option<Instant>,
    /// Frames drawn since `marked_at` (the sweep waits for one complete frame).
    frames_since_mark: u32,
}

impl LruImages {
    pub fn new() -> Self {
        Self { entries: HashMap::new(), last_sweep: Instant::now(), marked_at: None, frames_since_mark: 0 }
    }

    /// True if a sweep now would free something: an image unused for `STALE_AFTER` that
    /// doesn't fit the keep budget (or is too old for it).
    fn has_stale(&self, now: Instant) -> bool {
        let mut stale: Vec<(Instant, usize)> = self
            .entries
            .values()
            .filter(|e| now.duration_since(e.used) > STALE_AFTER && matches!(e.item, ImageCacheItem::Loaded(_)))
            .map(|e| (e.used, e.bytes))
            .collect();
        stale.sort_by(|a, b| b.0.cmp(&a.0));
        let mut kept = 0usize;
        stale.into_iter().any(|(used, bytes)| {
            let keep = kept + bytes <= KEEP_BYTES && now.duration_since(used) < KEEP_FOR;
            kept += if keep { bytes } else { 0 };
            !keep
        })
    }

    /// True when the next frame should ignore view caches so visible images re-register.
    /// Call once per frame from outside the draw (e.g. a timer or `on_next_frame`).
    pub fn wants_refresh(&mut self) -> bool {
        let now = Instant::now();
        if self.marked_at.is_some() || now.duration_since(self.last_sweep) < SWEEP_EVERY {
            return false;
        }
        self.last_sweep = now;
        if !self.has_stale(now) {
            return false;
        }
        self.marked_at = Some(now);
        self.frames_since_mark = 0;
        true
    }

    /// Called at the start of every root render. After the full redraw has completed, frees
    /// images that weren't requested during it (beyond the small keep budget).
    pub fn frame(&mut self, window: &mut Window, cx: &mut App) {
        let Some(mark) = self.marked_at else { return };
        self.frames_since_mark += 1;
        // Frame 1 is the forced full redraw; schedule Frame 2 explicitly so stale images
        // are still reclaimed even when the app is otherwise idle at 0 Hz.
        if self.frames_since_mark < 2 {
            window.request_animation_frame();
            return;
        }
        self.marked_at = None;
        let mut stale: Vec<(Resource, Instant, usize)> = self
            .entries
            .iter()
            .filter(|(_, e)| e.used < mark && matches!(e.item, ImageCacheItem::Loaded(_)))
            .map(|(r, e)| (r.clone(), e.used, e.bytes))
            .collect();
        stale.sort_by(|a, b| b.1.cmp(&a.1));
        let mut kept = 0usize;
        let mut freed = false;
        for (res, used, bytes) in stale {
            if kept + bytes <= KEEP_BYTES && mark.duration_since(used) < KEEP_FOR {
                kept += bytes;
                continue;
            }
            if let Some(mut e) = self.entries.remove(&res) {
                if let Some(Ok(img)) = e.item.get() {
                    cx.drop_image(img, Some(window));
                }
                freed = true;
            }
        }
        if freed {
            crate::mem::trim();
        }
    }

}

fn image_bytes(img: &RenderImage) -> usize {
    (0..img.frame_count())
        .map(|i| {
            let s = img.size(i);
            (s.width.0.max(0) as usize) * (s.height.0.max(0) as usize) * 4
        })
        .sum()
}

impl ImageCache for LruImages {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let now = Instant::now();
        if let Some(e) = self.entries.get_mut(resource) {
            e.used = now;
            let res = e.item.get();
            if e.bytes == 0 {
                if let Some(Ok(img)) = &res {
                    e.bytes = image_bytes(img);
                }
            }
            return res;
        }
        let fut = ImgResourceLoader::load(resource.clone(), cx);
        let task = cx.background_executor().spawn(fut).shared();
        self.entries.insert(resource.clone(), Entry { item: ImageCacheItem::Loading(task.clone()), used: now, bytes: 0 });
        // Redraw the view that asked once the image is decoded.
        let view = window.current_view();
        window
            .spawn(cx, async move |cx| {
                let _ = task.await;
                cx.on_next_frame(move |_, cx| cx.notify(view));
            })
            .detach();
        None
    }
}
