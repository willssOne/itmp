//! Quality-of-Life features: Library sorting, Sleep Timer with smooth fade-out,
//! A-B Segment Looping, and Fuzzy Command Palette state.

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// Track ordering for library views (`All Tracks`, `Liked`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortOrder {
    #[default]
    LikedFirst,
    Recent,
    Title,
    Artist,
    Duration,
    MostPlayed,
    Rating,
}

impl SortOrder {
    pub fn next(self) -> Self {
        match self {
            SortOrder::LikedFirst => SortOrder::Recent,
            SortOrder::Recent => SortOrder::Title,
            SortOrder::Title => SortOrder::Artist,
            SortOrder::Artist => SortOrder::Duration,
            SortOrder::Duration => SortOrder::MostPlayed,
            SortOrder::MostPlayed => SortOrder::Rating,
            SortOrder::Rating => SortOrder::LikedFirst,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SortOrder::LikedFirst => "Liked",
            SortOrder::Recent => "Recent",
            SortOrder::Title => "Title A-Z",
            SortOrder::Artist => "Artist A-Z",
            SortOrder::Duration => "Duration",
            SortOrder::MostPlayed => "Most Played",
            SortOrder::Rating => "Rating",
        }
    }
}

/// A-B Loop state for repeating a chosen section of the currently playing song.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct AbLoop {
    pub a: Option<f64>,
    pub b: Option<f64>,
}

impl AbLoop {
    pub fn clear(&mut self) {
        self.a = None;
        self.b = None;
    }

    /// Three-step toggle: Off -> Set A -> Set B (active) -> Clear.
    pub fn step(&mut self, pos_sec: f64) -> &'static str {
        match (self.a, self.b) {
            (None, _) => {
                self.a = Some(pos_sec.max(0.0));
                self.b = None;
                "A-B Loop: point A set (press g again for B)"
            }
            (Some(a), None) => {
                if pos_sec > a + 0.5 {
                    self.b = Some(pos_sec);
                    "A-B Loop: active"
                } else {
                    self.a = Some(pos_sec.max(0.0));
                    "A-B Loop: moved point A (pick a later point for B)"
                }
            }
            (Some(_), Some(_)) => {
                self.clear();
                "A-B Loop: cleared"
            }
        }
    }

    pub fn is_active(&self) -> bool {
        matches!((self.a, self.b), (Some(a), Some(b)) if b > a + 0.2)
    }

    /// Returns the loop start timestamp if playback has reached/passed point B.
    pub fn should_jump(&self, pos_sec: f64) -> Option<f64> {
        match (self.a, self.b) {
            (Some(a), Some(b)) if b > a + 0.2 && pos_sec >= b => Some(a),
            _ => None,
        }
    }

    pub fn badge(&self) -> Option<String> {
        match (self.a, self.b) {
            (Some(a), Some(b)) => Some(format!(
                "A-B {}-{}",
                crate::cache::fmt_time(a),
                crate::cache::fmt_time(b)
            )),
            (Some(a), None) => Some(format!("A {}…", crate::cache::fmt_time(a))),
            _ => None,
        }
    }
}

/// Sleep timer that pauses playback after a countdown (with gentle 5s fade-out)
/// or right after the current track finishes.
#[derive(Debug, Default, Clone)]
pub struct SleepTimer {
    pub mode: SleepMode,
    /// Original user volume saved before fade-out begins so it can be restored cleanly.
    pub saved_volume: Option<i32>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SleepMode {
    #[default]
    Off,
    EndOfTrack,
    Until(Instant),
}

pub enum SleepAction {
    None,
    SetFadeVolume(i32),
    /// Timer expired: pause playback and restore `restore_volume` if saved.
    PauseAndRestore(Option<i32>),
}

impl SleepTimer {
    pub fn is_active(&self) -> bool {
        !matches!(self.mode, SleepMode::Off)
    }

    pub fn set_minutes(&mut self, mins: u64) {
        self.saved_volume = None;
        if mins == 0 {
            self.mode = SleepMode::Off;
        } else {
            self.mode = SleepMode::Until(Instant::now() + Duration::from_secs(mins * 60));
        }
    }

    pub fn set_end_of_track(&mut self) {
        self.saved_volume = None;
        self.mode = SleepMode::EndOfTrack;
    }

    pub fn cancel(&mut self) -> Option<i32> {
        self.mode = SleepMode::Off;
        self.saved_volume.take()
    }

    /// Cycles: Off -> End of track -> 15m -> 30m -> 45m -> 60m -> Off.
    pub fn cycle(&mut self) -> (&'static str, Option<i32>) {
        let restore = self.saved_volume.take();
        let label = match self.mode {
            SleepMode::Off => {
                self.mode = SleepMode::EndOfTrack;
                "Sleep timer: end of track"
            }
            SleepMode::EndOfTrack => {
                self.set_minutes(15);
                "Sleep timer: 15 min"
            }
            SleepMode::Until(deadline) => {
                let rem = deadline.saturating_duration_since(Instant::now()).as_secs();
                if rem <= 16 * 60 {
                    self.set_minutes(30);
                    "Sleep timer: 30 min"
                } else if rem <= 31 * 60 {
                    self.set_minutes(45);
                    "Sleep timer: 45 min"
                } else if rem <= 46 * 60 {
                    self.set_minutes(60);
                    "Sleep timer: 60 min"
                } else {
                    self.mode = SleepMode::Off;
                    "Sleep timer: off"
                }
            }
        };
        (label, restore)
    }

    /// Updates fade-out volume during the final 5 seconds and fires when expired.
    pub fn tick(&mut self, playing: bool, current_vol: i32) -> SleepAction {
        let SleepMode::Until(deadline) = self.mode else {
            return SleepAction::None;
        };
        let now = Instant::now();
        if now >= deadline {
            self.mode = SleepMode::Off;
            return SleepAction::PauseAndRestore(self.saved_volume.take());
        }
        let rem = deadline.duration_since(now).as_secs_f64();
        if playing && rem <= 5.0 {
            let base = *self.saved_volume.get_or_insert(current_vol);
            let target = ((base as f64) * (rem / 5.0)).round().clamp(0.0, 100.0) as i32;
            if target != current_vol {
                return SleepAction::SetFadeVolume(target);
            }
        }
        SleepAction::None
    }

    pub fn badge(&self) -> Option<String> {
        match self.mode {
            SleepMode::Off => None,
            SleepMode::EndOfTrack => Some("zZ end".into()),
            SleepMode::Until(deadline) => {
                let rem = deadline.saturating_duration_since(Instant::now()).as_secs();
                Some(format!("zZ {}:{:02}", rem / 60, rem % 60))
            }
        }
    }
}

/// Simple case-insensitive subsequence + word-prefix fuzzy matcher for the Command Palette
/// and library filter. Returns a higher score for tighter/prefix matches.
pub fn fuzzy_score(haystack: &str, query: &str) -> Option<i32> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let h = haystack.to_ascii_lowercase();
    if let Some(pos) = h.find(&q) {
        // Exact substring match: prefer matches near the beginning
        return Some(200 - (pos as i32).min(120));
    }
    // Fall back to ordered character subsequence
    let mut score = 0i32;
    let mut streak = 0i32;
    let mut h_chars = h.chars().peekable();
    for qc in q.chars() {
        if qc.is_whitespace() {
            continue;
        }
        let mut found = false;
        while let Some(hc) = h_chars.next() {
            if hc == qc {
                streak += 1;
                score += 10 + streak * 4;
                found = true;
                break;
            } else {
                streak = 0;
            }
        }
        if !found {
            return None;
        }
    }
    Some(score)
}

/// Reorders `items` so that neighbours have different keys (the artist, say) where that is
/// possible. Each slot takes the first of the next `window` items with another key, else the
/// next item, so the order stays close to the input.
pub fn spread_by_key<T>(items: Vec<T>, key: impl Fn(&T) -> String, window: usize) -> Vec<T> {
    let mut pending = items;
    let mut out = Vec::with_capacity(pending.len());
    let mut last: Option<String> = None;
    while !pending.is_empty() {
        let at = pending
            .iter()
            .take(window.max(1))
            .position(|t| last.as_deref() != Some(key(t).as_str()))
            .unwrap_or(0);
        let item = pending.remove(at);
        last = Some(key(&item));
        out.push(item);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ab_loop_steps_and_triggers() {
        let mut ab = AbLoop::default();
        assert!(!ab.is_active());
        ab.step(10.0);
        assert_eq!(ab.a, Some(10.0));
        assert!(!ab.is_active());
        ab.step(25.0);
        assert!(ab.is_active());
        assert_eq!(ab.should_jump(24.9), None);
        assert_eq!(ab.should_jump(25.1), Some(10.0));
        ab.step(12.0);
        assert!(!ab.is_active());
    }

    #[test]
    fn fuzzy_matcher_prefers_direct_and_prefix_hits() {
        let s1 = fuzzy_score("Slowed + Reverb Vibe", "slowed").unwrap();
        let s2 = fuzzy_score("Audio Slowed Mode", "slowed").unwrap();
        assert!(s1 > s2);
        assert!(fuzzy_score("8D Headphones", "8dhp").is_some());
        assert!(fuzzy_score("Nightcore", "zzz").is_none());
    }

    #[test]
    fn spread_keeps_neighbours_apart_when_it_can() {
        let items = vec!["a1", "a2", "a3", "b1", "c1"];
        let out = spread_by_key(items.clone(), |s| s[..1].to_string(), 6);
        let mut sorted = out.clone();
        sorted.sort();
        let mut want = items.clone();
        want.sort();
        assert_eq!(sorted, want, "same songs, only the order changes");
        assert!(out.windows(2).all(|w| w[0][..1] != w[1][..1]), "{out:?}");
    }

    #[test]
    fn spread_falls_back_to_input_order_when_one_key_dominates() {
        let items = vec!["a1", "a2", "a3", "a4"];
        assert_eq!(spread_by_key(items.clone(), |s| s[..1].to_string(), 4), items);
        let empty: Vec<&str> = Vec::new();
        assert!(spread_by_key(empty, |s| s.to_string(), 4).is_empty());
    }
}
