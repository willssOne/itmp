//! Background work the UI shows with progress bars: downloads, AI surround encodes,
//! lyric alignment, imports. Any thread can report; the UI polls `snapshot()`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Download,
    Surround,
    Align,
    Import,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Download => "Downloading",
            Kind::Surround => "AI Surround",
            Kind::Align => "Syncing lyrics",
            Kind::Import => "Importing",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Job {
    pub id: u64,
    pub kind: Kind,
    pub title: String,
    /// 0.0–1.0, or `None` while the length of the work isn't known yet.
    pub frac: Option<f32>,
    /// Short stage text, e.g. "Separating stems", "Converting".
    pub stage: String,
    pub started: Instant,
}

static NEXT: AtomicU64 = AtomicU64::new(1);
static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());

/// Registers a job and returns its id. Pair with `finish` (or hold a `Guard`).
pub fn start(kind: Kind, title: impl Into<String>) -> u64 {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut jobs) = JOBS.lock() {
        jobs.push(Job { id, kind, title: title.into(), frac: None, stage: String::new(), started: Instant::now() });
    }
    id
}

/// Updates progress (clamped to 0–1) and, when non-empty, the stage text.
pub fn update(id: u64, frac: Option<f32>, stage: &str) {
    if let Ok(mut jobs) = JOBS.lock() {
        if let Some(j) = jobs.iter_mut().find(|j| j.id == id) {
            j.frac = frac.map(|f| f.clamp(0.0, 1.0));
            if !stage.is_empty() && j.stage != stage {
                j.stage = stage.to_string();
            }
        }
    }
}

pub fn finish(id: u64) {
    if let Ok(mut jobs) = JOBS.lock() {
        jobs.retain(|j| j.id != id);
    }
}

/// Current jobs, oldest first.
pub fn snapshot() -> Vec<Job> {
    JOBS.lock().map(|j| j.clone()).unwrap_or_default()
}

/// Cheap change signature for redraw decisions (progress quantized to 1%).
pub fn sig() -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    if let Ok(jobs) = JOBS.lock() {
        for j in jobs.iter() {
            j.id.hash(&mut h);
            j.frac.map(|f| (f * 100.0) as u32).hash(&mut h);
            j.stage.hash(&mut h);
        }
    }
    h.finish()
}

/// Finishes the job when dropped, so early returns and errors can't leave it stuck.
pub struct Guard(pub u64);

impl Guard {
    pub fn new(kind: Kind, title: impl Into<String>) -> Self {
        Guard(start(kind, title))
    }
    pub fn update(&self, frac: Option<f32>, stage: &str) {
        update(self.0, frac, stage);
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        finish(self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_registers_updates_and_clears() {
        let g = Guard::new(Kind::Download, "Song");
        g.update(Some(1.7), "Fetching");
        let j = snapshot().into_iter().find(|j| j.id == g.0).unwrap();
        assert_eq!(j.frac, Some(1.0));
        assert_eq!(j.stage, "Fetching");
        let id = g.0;
        drop(g);
        assert!(snapshot().iter().all(|j| j.id != id));
    }
}
