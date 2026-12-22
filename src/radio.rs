//! Song Radio: songs that sound like a seed song. When both songs have a song DNA, the score
//! comes from it (tempo, key, loudness, vocals). Otherwise it comes from the library (same artist
//! or album) and from the listening history (what was played right after the seed).

use crate::{dna::{self, SongDna}, qol::spread_by_key, stats::ListenEvent};
use std::collections::HashMap;

/// How many songs a radio queues.
pub const RADIO_LEN: usize = 30;
/// How far ahead a radio looks for a song by another artist when the same artist would repeat.
const SPREAD_WINDOW: usize = 6;
/// Two plays this close (seconds) count as "played right after".
const FOLLOW_GAP_SECS: u64 = 20 * 60;

/// What the radio knows about one song.
#[derive(Debug, Clone, Default)]
pub struct Song {
    pub file: String,
    pub artist: String,
    pub album: String,
    pub plays: u32,
    /// Times this song was played right after the seed song.
    pub follows: u32,
    pub dna: Option<SongDna>,
}

/// How often each song followed `seed` in the listening history.
pub fn follows(events: &[ListenEvent], seed: &str) -> HashMap<String, u32> {
    let mut out = HashMap::new();
    for pair in events.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if a.filename.as_deref() != Some(seed) || b.started_at.saturating_sub(a.started_at) > FOLLOW_GAP_SECS {
            continue;
        }
        if let Some(next) = &b.filename {
            *out.entry(next.clone()).or_insert(0) += 1;
        }
    }
    out
}

/// Score in 0..=1 for how alike `c` is to `seed`.
fn score(seed: &Song, c: &Song) -> f32 {
    if let (Some(a), Some(b)) = (&seed.dna, &c.dna) {
        return dna::similarity(a, b);
    }
    // No DNA on one side: judge by the library and the listening history. Everything gets a
    // floor so the radio can still fill up, and related songs rank above it.
    let same = |x: &str, y: &str| !x.trim().is_empty() && x.eq_ignore_ascii_case(y);
    let mut s = 0.0;
    if same(&seed.artist, &c.artist) {
        s += 0.5;
    }
    if same(&seed.album, &c.album) {
        s += 0.2;
    }
    s += 0.3 * (c.follows.min(3) as f32 / 3.0);
    0.25 + 0.6 * s + 0.05 * (c.plays.min(20) as f32 / 20.0)
}

/// Up to `limit` songs like `seed`, most alike first. The same artist is kept apart from itself
/// where another song fits about as well. `songs` is streamed, so the caller can drop DNA as it goes.
pub fn pick(seed: &Song, songs: impl IntoIterator<Item = Song>, limit: usize) -> Vec<String> {
    let mut ranked: Vec<(f32, String, String)> = songs
        .into_iter()
        .filter(|s| s.file != seed.file)
        .map(|s| (score(seed, &s), s.file.clone(), s.artist.to_lowercase()))
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    spread_by_key(ranked, |r| r.2.clone(), SPREAD_WINDOW)
        .into_iter()
        .take(limit)
        .map(|r| r.1)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(file: &str, artist: &str) -> Song {
        Song { file: file.into(), artist: artist.into(), ..Default::default() }
    }

    #[test]
    fn related_library_songs_rank_first_and_seed_is_skipped() {
        let seed = song("seed.opus", "Yeat");
        let mut same_artist = song("other.opus", "Yeat");
        same_artist.plays = 2;
        let stranger = song("stranger.opus", "Someone");
        let picked = pick(&seed, [stranger, song("seed.opus", "Yeat"), same_artist], 10);
        assert_eq!(picked, vec!["other.opus", "stranger.opus"]);
    }

    #[test]
    fn listening_history_pulls_up_songs_played_after_the_seed() {
        let seed = song("seed.opus", "A");
        let mut followed = song("follow.opus", "B");
        followed.follows = 3;
        let other = song("other.opus", "C");
        let picked = pick(&seed, [other, followed], 2);
        assert_eq!(picked[0], "follow.opus");
    }

    #[test]
    fn same_artist_does_not_repeat_back_to_back_when_avoidable() {
        let seed = song("seed.opus", "Z");
        let songs = vec![song("a1", "A"), song("a2", "A"), song("a3", "A"), song("b1", "B"), song("c1", "C")];
        let picked = pick(&seed, songs, 5);
        assert_eq!(picked.len(), 5);
        let artists: Vec<char> = picked.iter().map(|f| f.chars().next().unwrap()).collect();
        assert!(artists.windows(2).all(|w| w[0] != w[1]), "{picked:?}");
    }

    #[test]
    fn follows_counts_only_close_plays_after_the_seed() {
        let ev = |file: &str, at: u64| ListenEvent {
            id: 0,
            started_at: at,
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            filename: Some(file.into()),
            duration_sec: 180,
            listened_secs: 180.0,
            counted_play: true,
        };
        let events = vec![ev("seed", 0), ev("next", 200), ev("seed", 1000), ev("late", 1000 + 3 * 3600)];
        let f = follows(&events, "seed");
        assert_eq!(f.get("next"), Some(&1));
        assert_eq!(f.get("late"), None);
    }

    #[test]
    fn dna_score_prefers_matching_tempo_and_key() {
        let base = SongDna {
            version: 0,
            dur: 200.0,
            bpm: Some(120.0),
            beats: vec![],
            downbeat_offset: None,
            beat_conf: 0.9,
            lead_in: 0.0,
            intro_ramp: 0.0,
            music_end: 200.0,
            outro_start: 190.0,
            key: Some((0, false)),
            energy: vec![1.0; 10],
            vocal: vec![0.5; 10],
            phrases: vec![],
            drive: None,
        };
        let mut twin = base.clone();
        twin.bpm = Some(60.0); // half time counts as the same tempo
        let mut far = base.clone();
        far.bpm = Some(95.0);
        far.key = Some((6, false));
        far.energy = vec![0.1; 10];
        assert!(dna::similarity(&base, &twin) > dna::similarity(&base, &far));
        assert!(dna::similarity(&base, &base) > 0.95);
    }
}
