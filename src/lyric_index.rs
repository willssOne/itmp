//! Lyric search: finds songs by a line of their lyrics, from the cached `<song>.lrc` files. The
//! index is read on a background thread; searching is a scan over the lines in memory.

use std::{collections::HashMap, fs, path::Path};

/// Shortest query that is searched at all (shorter ones match too much).
const MIN_CHARS: usize = 3;

#[derive(Debug, Clone, PartialEq)]
struct Line {
    file: String,
    time: f64,
    text: String,
    /// `text` in the form `normalize` gives, padded with a space on each side so that a
    /// needle of " word " only matches whole words.
    norm: String,
}

/// One song that has a lyric line matching the query.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub file: String,
    /// Where the line is sung, in seconds.
    pub time: f64,
    pub text: String,
    pub score: u32,
}

#[derive(Debug, Default, Clone)]
pub struct Index {
    lines: Vec<Line>,
    songs: usize,
}

/// Lowercase letters and digits with single spaces, accents folded (so "Më" matches "me").
pub fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        };
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.trim_end().to_string()
}

/// Reads the timed lines of one LRC file. Tags such as `[ti:...]` and blank lines are skipped.
fn parse_lines(file: &str, raw: &str, out: &mut Vec<Line>) {
    for raw_line in raw.trim_start_matches('\u{feff}').lines() {
        let mut rest = raw_line.trim();
        let mut times = Vec::new();
        while let Some(after) = rest.strip_prefix('[') {
            let Some(end) = after.find(']') else { break };
            if let Some((m, s)) = after[..end].split_once(':') {
                if let (Ok(m), Ok(s)) = (m.parse::<u32>(), s.parse::<f64>()) {
                    if s.is_finite() && s >= 0.0 {
                        times.push(f64::from(m) * 60.0 + s);
                    }
                }
            }
            rest = after[end + 1..].trim_start();
        }
        let text = rest.trim();
        if times.is_empty() || text.is_empty() {
            continue;
        }
        let norm = format!(" {} ", normalize(text));
        for time in times {
            out.push(Line { file: file.to_string(), time, text: text.to_string(), norm: norm.clone() });
        }
    }
}

/// Reads the `.lrc` file of every song in `files` that has one. Slow for big libraries: call it
/// on a background thread.
pub fn build(dir: &Path, files: &[String]) -> Index {
    let mut lines = Vec::new();
    let mut songs = 0;
    for file in files {
        let Some(stem) = Path::new(file).file_stem().and_then(|s| s.to_str()) else { continue };
        let Ok(raw) = fs::read_to_string(dir.join(format!("{stem}.lrc"))) else { continue };
        let before = lines.len();
        parse_lines(file, &raw, &mut lines);
        if lines.len() > before {
            songs += 1;
        }
    }
    Index { lines, songs }
}

impl Index {
    /// How many songs have timed lyrics in the index.
    pub fn songs(&self) -> usize {
        self.songs
    }

    /// Songs with a line that contains every word of `query`, best first, one hit per song.
    /// A line that has the whole query as a phrase ranks above one that only has the words.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Hit> {
        let q = normalize(query);
        if q.chars().count() < MIN_CHARS {
            return Vec::new();
        }
        // Whole-word needles, so "on" does not match inside "Tonka".
        let words: Vec<String> = q.split(' ').map(|w| format!(" {w} ")).collect();
        let phrase_needle = format!(" {q} ");
        let mut best: HashMap<&str, Hit> = HashMap::new();
        for l in &self.lines {
            if !words.iter().all(|w| l.norm.contains(w.as_str())) {
                continue;
            }
            // Short lines are more specific than long ones; phrases beat loose word matches.
            let phrase = if l.norm.contains(phrase_needle.as_str()) { 100 } else { 0 };
            let score = phrase + 10 * words.len() as u32 + 20u32.saturating_sub(l.norm.len() as u32 / 8);
            let keep = match best.get(l.file.as_str()) {
                None => true,
                Some(h) => score > h.score || (score == h.score && l.time < h.time),
            };
            if keep {
                best.insert(
                    l.file.as_str(),
                    Hit { file: l.file.clone(), time: l.time, text: l.text.clone(), score },
                );
            }
        }
        let mut hits: Vec<Hit> = best.into_values().collect();
        hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.file.cmp(&b.file)));
        hits.truncate(limit);
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index_of(songs: &[(&str, &str)]) -> Index {
        let mut lines = Vec::new();
        let mut n = 0;
        for (file, raw) in songs {
            let before = lines.len();
            parse_lines(file, raw, &mut lines);
            if lines.len() > before {
                n += 1;
            }
        }
        Index { lines, songs: n }
    }

    #[test]
    fn normalize_folds_case_accents_and_punctuation() {
        assert_eq!(normalize("Më, Ooh!  yeah"), "me ooh yeah");
        assert_eq!(normalize("  Dégénéré "), "degenere");
        assert_eq!(normalize("...!!!"), "");
    }

    #[test]
    fn parser_reads_every_timestamp_and_skips_tags() {
        let mut out = Vec::new();
        parse_lines("a.opus", "\u{feff}[ti:Song]\n[00:12.50][01:02.00]Hello there\n[00:20.00] \n[00:21.0]Bye", &mut out);
        let times: Vec<f64> = out.iter().map(|l| l.time).collect();
        assert_eq!(times, vec![12.5, 62.0, 21.0]);
        assert_eq!(out[0].text, "Hello there");
    }

    #[test]
    fn search_needs_every_word_and_returns_one_hit_per_song() {
        let idx = index_of(&[
            ("one.opus", "[00:10.00]Gonna keep it lit tonight\n[00:30.00]keep it lit tonight\n[01:00.00]tonight we fly"),
            ("two.opus", "[00:05.00]nothing like that here"),
        ]);
        let hits = idx.search("keep it lit", 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].file, "one.opus");
        assert_eq!(hits[0].time, 30.0, "both lines hold the phrase; the shorter one scores higher");
        assert!(idx.search("fly tonight nothing", 10).is_empty());
    }

    #[test]
    fn short_queries_and_limits() {
        let idx = index_of(&[("a.opus", "[00:01.00]ab cd ef"), ("b.opus", "[00:01.00]ab cd ef gh")]);
        assert!(idx.search("ab", 5).is_empty(), "under three characters searches nothing");
        assert_eq!(idx.search("ab cd", 1).len(), 1);
        assert_eq!(idx.songs(), 2);
    }

    #[test]
    fn words_match_whole_words_only() {
        let idx = index_of(&[("t.opus", "[00:01.00]come show me Tonka")]);
        assert!(idx.search("come on", 5).is_empty(), "'on' is inside 'Tonka', not a word of its own");
        assert_eq!(idx.search("show me tonka", 5).len(), 1);
        assert!(idx.search("sho me", 5).is_empty(), "a partial word is not a match");
    }

    #[test]
    fn accents_in_the_query_still_match() {
        let idx = index_of(&[("m.opus", "[00:02.00]Më and my money")]);
        assert_eq!(idx.search("me and", 5).len(), 1);
        assert_eq!(idx.search("Më AND", 5).len(), 1);
    }
}
