//! Smart playlists: a playlist whose songs come from rules over the library. The songs are
//! worked out again whenever the library changes, so the list keeps itself up to date.

use crate::cache::TrackEntry;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const DAY: u64 = 86_400;

/// What a rule looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Field {
    /// Loved songs. `value` 1 = loved, 0 = not loved; the op is `Is`.
    Loved,
    /// Star rating, 1..=5.
    Rating,
    /// Times played.
    Plays,
    /// Days since it was last played. A song never played counts as the most days.
    DaysSincePlayed,
    /// Days since it was added to the library.
    DaysSinceAdded,
    /// Length in whole minutes.
    Minutes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Op {
    AtLeast,
    AtMost,
    Is,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub field: Field,
    pub op: Op,
    pub value: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Sort {
    #[default]
    Title,
    Artist,
    MostPlayed,
    RecentlyPlayed,
    RecentlyAdded,
    Rating,
    Longest,
}

impl Sort {
    pub const ALL: [Sort; 7] = [
        Sort::Title,
        Sort::Artist,
        Sort::MostPlayed,
        Sort::RecentlyPlayed,
        Sort::RecentlyAdded,
        Sort::Rating,
        Sort::Longest,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Sort::Title => "Title",
            Sort::Artist => "Artist",
            Sort::MostPlayed => "Most played",
            Sort::RecentlyPlayed => "Recently played",
            Sort::RecentlyAdded => "Recently added",
            Sort::Rating => "Rating",
            Sort::Longest => "Longest first",
        }
    }
}

/// The rules of one smart playlist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmartRules {
    /// true = every rule must hold; false = any one is enough.
    #[serde(default = "yes")]
    pub match_all: bool,
    #[serde(default)]
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub sort: Sort,
    /// Most songs to keep after sorting; None = no limit.
    #[serde(default)]
    pub limit: Option<u32>,
}

fn yes() -> bool {
    true
}

impl Default for SmartRules {
    fn default() -> Self {
        SmartRules { match_all: true, rules: Vec::new(), sort: Sort::Title, limit: None }
    }
}

impl Field {
    pub const ALL: [Field; 6] = [
        Field::Loved,
        Field::Rating,
        Field::Plays,
        Field::DaysSincePlayed,
        Field::DaysSinceAdded,
        Field::Minutes,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Field::Loved => "Loved",
            Field::Rating => "Rating",
            Field::Plays => "Plays",
            Field::DaysSincePlayed => "Days since played",
            Field::DaysSinceAdded => "Days since added",
            Field::Minutes => "Length (min)",
        }
    }

    /// The values a rule on this field steps through, in the editor.
    pub fn values(self) -> &'static [u32] {
        match self {
            Field::Loved => &[1, 0],
            Field::Rating => &[1, 2, 3, 4, 5],
            Field::Plays => &[1, 5, 10, 25, 50],
            Field::DaysSincePlayed => &[7, 30, 90, 180, 365],
            Field::DaysSinceAdded => &[7, 30, 90, 365],
            Field::Minutes => &[2, 3, 4, 5, 6, 8, 10],
        }
    }

    /// The op a new rule on this field starts with.
    pub fn default_op(self) -> Op {
        match self {
            Field::Loved => Op::Is,
            Field::Rating | Field::Plays | Field::DaysSincePlayed => Op::AtLeast,
            Field::DaysSinceAdded | Field::Minutes => Op::AtMost,
        }
    }
}

impl Rule {
    /// A new rule on `field` with its first value and op.
    pub fn new(field: Field) -> Rule {
        Rule { field, op: field.default_op(), value: field.values()[0] }
    }

    /// The next value in this rule's field, wrapping around (for the editor's value chip).
    pub fn next_value(self) -> Rule {
        let vals = self.field.values();
        let at = vals.iter().position(|v| *v == self.value).unwrap_or(0);
        Rule { value: vals[(at + 1) % vals.len()], ..self }
    }

    /// Same field, the other direction (AtLeast <-> AtMost); unchanged for `Is`.
    pub fn flip_op(self) -> Rule {
        let op = match self.op {
            Op::AtLeast => Op::AtMost,
            Op::AtMost => Op::AtLeast,
            Op::Is => Op::Is,
        };
        Rule { op, ..self }
    }

    fn holds(self, e: &TrackEntry, now: u64) -> bool {
        let days = |ts: u64| if ts == 0 { u64::MAX } else { now.saturating_sub(ts) / DAY };
        let (have, want) = match self.field {
            Field::Loved => return e.liked == (self.value != 0),
            Field::Rating => (u64::from(e.rating), u64::from(self.value)),
            Field::Plays => (u64::from(e.play_count), u64::from(self.value)),
            Field::DaysSincePlayed => (days(e.last_used), u64::from(self.value)),
            Field::DaysSinceAdded => (days(e.added), u64::from(self.value)),
            Field::Minutes => (e.duration_sec / 60, u64::from(self.value)),
        };
        match self.op {
            Op::AtLeast => have >= want,
            Op::AtMost => have <= want,
            Op::Is => have == want,
        }
    }
}

impl SmartRules {
    /// True when `e` belongs in the list. No rules means every song.
    pub fn matches(&self, e: &TrackEntry, now: u64) -> bool {
        if self.rules.is_empty() {
            return true;
        }
        if self.match_all {
            self.rules.iter().all(|r| r.holds(e, now))
        } else {
            self.rules.iter().any(|r| r.holds(e, now))
        }
    }
}

/// The songs a smart playlist holds right now, in its sort order, cut to its limit.
pub fn evaluate(entries: &HashMap<String, TrackEntry>, rules: &SmartRules, now: u64) -> Vec<String> {
    let mut picked: Vec<&TrackEntry> = entries.values().filter(|e| rules.matches(e, now)).collect();
    picked.sort_by(|a, b| {
        let title = || a.title.to_lowercase().cmp(&b.title.to_lowercase());
        let by = match rules.sort {
            Sort::Title => title(),
            Sort::Artist => a.artist.to_lowercase().cmp(&b.artist.to_lowercase()).then_with(title),
            Sort::MostPlayed => b.play_count.cmp(&a.play_count).then_with(|| b.last_used.cmp(&a.last_used)),
            Sort::RecentlyPlayed => b.last_used.cmp(&a.last_used),
            Sort::RecentlyAdded => b.added.cmp(&a.added),
            Sort::Rating => b.rating.cmp(&a.rating),
            Sort::Longest => b.duration_sec.cmp(&a.duration_sec),
        };
        by.then_with(|| a.filename.cmp(&b.filename))
    });
    let cap = rules.limit.map_or(usize::MAX, |n| n as usize);
    picked.into_iter().take(cap).map(|e| e.filename.clone()).collect()
}

/// Starting rules for the presets in the editor.
pub fn preset(name: &str) -> Option<(&'static str, SmartRules)> {
    let rule = |field, op, value| Rule { field, op, value };
    let r = match name {
        "Loved" => ("Loved", SmartRules { rules: vec![rule(Field::Loved, Op::Is, 1)], sort: Sort::Artist, ..Default::default() }),
        "Most Played" => ("Most Played", SmartRules { rules: vec![rule(Field::Plays, Op::AtLeast, 5)], sort: Sort::MostPlayed, limit: Some(50), ..Default::default() }),
        "Recently Added" => ("Recently Added", SmartRules { rules: vec![rule(Field::DaysSinceAdded, Op::AtMost, 30)], sort: Sort::RecentlyAdded, limit: Some(100), ..Default::default() }),
        "Not Played Lately" => (
            "Not Played Lately",
            SmartRules {
                rules: vec![rule(Field::Plays, Op::AtLeast, 1), rule(Field::DaysSincePlayed, Op::AtLeast, 90)],
                sort: Sort::MostPlayed,
                ..Default::default()
            },
        ),
        "Short" => ("Short Songs", SmartRules { rules: vec![rule(Field::Minutes, Op::AtMost, 3)], sort: Sort::Title, ..Default::default() }),
        "Long" => ("Long Songs", SmartRules { rules: vec![rule(Field::Minutes, Op::AtLeast, 6)], sort: Sort::Longest, ..Default::default() }),
        _ => return None,
    };
    Some(r)
}

/// The preset names, in the order the editor shows them.
pub const PRESET_NAMES: [&str; 6] = ["Loved", "Most Played", "Recently Added", "Not Played Lately", "Short", "Long"];

#[cfg(test)]
mod tests {
    use super::*;

    fn song(file: &str, plays: u32, last: u64, added: u64, mins: u64, liked: bool, rating: u8) -> TrackEntry {
        TrackEntry {
            filename: file.into(),
            title: file.into(),
            artist: "A".into(),
            album: String::new(),
            cover: None,
            duration_sec: mins * 60,
            size_bytes: 1,
            last_used: last,
            liked,
            downloaded: true,
            lrc_offset_ms: 0,
            play_count: plays,
            source_id: None,
            stream: None,
            rating,
            added,
        }
    }

    fn library() -> HashMap<String, TrackEntry> {
        let now = 400 * DAY;
        [
            song("loved.opus", 9, now - DAY, now - 2 * DAY, 3, true, 5),
            song("old.opus", 3, now - 200 * DAY, now - 300 * DAY, 4, false, 2),
            song("never.opus", 0, 0, now - 5 * DAY, 8, false, 0),
        ]
        .into_iter()
        .map(|e| (e.filename.clone(), e))
        .collect()
    }

    #[test]
    fn loved_rule_follows_the_library() {
        let now = 400 * DAY;
        let mut lib = library();
        let loved = SmartRules { rules: vec![Rule::new(Field::Loved)], ..Default::default() };
        assert_eq!(evaluate(&lib, &loved, now), vec!["loved.opus"]);
        // Unloving a song takes it out of the list on the next evaluation.
        lib.get_mut("loved.opus").unwrap().liked = false;
        assert!(evaluate(&lib, &loved, now).is_empty());
    }

    #[test]
    fn match_all_and_any_differ() {
        let now = 400 * DAY;
        let lib = library();
        let both = SmartRules {
            match_all: true,
            rules: vec![
                Rule { field: Field::Plays, op: Op::AtLeast, value: 1 },
                Rule { field: Field::DaysSincePlayed, op: Op::AtLeast, value: 90 },
            ],
            ..Default::default()
        };
        assert_eq!(evaluate(&lib, &both, now), vec!["old.opus"]);
        let either = SmartRules { match_all: false, ..both.clone() };
        assert_eq!(evaluate(&lib, &either, now), vec!["loved.opus", "never.opus", "old.opus"]);
    }

    #[test]
    fn never_played_counts_as_long_ago() {
        let now = 400 * DAY;
        let lib = library();
        let idle = SmartRules { rules: vec![Rule { field: Field::DaysSincePlayed, op: Op::AtLeast, value: 365 }], ..Default::default() };
        assert_eq!(evaluate(&lib, &idle, now), vec!["never.opus"]);
    }

    #[test]
    fn sort_and_limit_apply_after_filtering() {
        let now = 400 * DAY;
        let lib = library();
        let most = SmartRules { rules: vec![], sort: Sort::MostPlayed, limit: Some(2), ..Default::default() };
        assert_eq!(evaluate(&lib, &most, now), vec!["loved.opus", "old.opus"]);
        let long = SmartRules { rules: vec![Rule { field: Field::Minutes, op: Op::AtLeast, value: 4 }], sort: Sort::Longest, ..Default::default() };
        assert_eq!(evaluate(&lib, &long, now), vec!["never.opus", "old.opus"]);
    }

    #[test]
    fn rule_editor_steps_stay_inside_each_field() {
        let mut r = Rule::new(Field::Rating);
        let mut seen = vec![r.value];
        for _ in 0..5 {
            r = r.next_value();
            seen.push(r.value);
        }
        assert_eq!(seen, vec![1, 2, 3, 4, 5, 1]);
        assert_eq!(Rule::new(Field::Plays).flip_op().op, Op::AtMost);
    }

    #[test]
    fn presets_exist_for_every_name_and_round_trip_json() {
        for name in PRESET_NAMES {
            let (label, rules) = preset(name).expect(name);
            assert!(!label.is_empty());
            let json = serde_json::to_string(&rules).unwrap();
            let back: SmartRules = serde_json::from_str(&json).unwrap();
            assert_eq!(back, rules);
        }
        assert!(preset("Nope").is_none());
    }
}
