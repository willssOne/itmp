//! What is sung when: words with timings, backing vocals, and the parts of a song (verses,
//! hooks, breaks) that decide what Cinema shows.

use std::collections::HashMap;
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::lyrics::LrcLine;

const STOP: &[&str] = &[
    "the", "and", "that", "this", "with", "your", "you're", "it's", "i'm", "just", "they", "them", "what", "when", "then", "from",
    "like", "have", "been", "were", "where", "there", "their", "gonna", "wanna", "into", "ain't", "don't", "can't", "yeah",
];

/// A silence between sung lines at least this long is a break.
const BREAK: f64 = 7.;
/// How long a line stays up after its last word, if no other comes.
const LINGER: f64 = 1.6;

pub fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// A sung word, or one character of a script written without spaces.
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub text: String,
    pub start: f64,
    pub end: f64,
    /// Sits against the token before it, without a space.
    pub glued: bool,
}

#[derive(Clone, Debug)]
pub struct Phrase {
    pub words: Vec<Token>,
    pub start: f64,
    pub finish: f64,
    pub lane: usize,
    /// How many phrases overlap this one's group, for the size of its lane.
    pub lanes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Intro,
    Verse,
    /// Lines the song keeps coming back to.
    Hook,
    Break,
    Outro,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    pub start: f64,
    pub part: Part,
}

/// One lead line.
#[derive(Clone, Debug)]
pub struct Lead {
    pub start: f64,
    /// When its last word ends.
    pub end: f64,
    pub words: Vec<Token>,
    /// The word set apart from the others.
    pub accent: Option<usize>,
    pub hook: bool,
    pub rtl: bool,
}

/// A song's lyrics, prepared once and looked up every frame.
#[derive(Default)]
pub struct Script {
    pub leads: Vec<Lead>,
    pub backing: Vec<Phrase>,
    pub sections: Vec<Section>,
}

/// Changes whenever a lyric's text or timing does.
pub fn fingerprint(file: Option<&str>, lines: &[LrcLine], dur: f64) -> u64 {
    let mut h = hash(file.unwrap_or_default()) ^ dur.max(0.).round() as u64;
    let mut add = |v: u64| h = (h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(23);
    for l in lines {
        add(l.time_sec.to_bits());
        add(l.text.len() as u64 | (l.words.len() as u64) << 32);
        for w in &l.words {
            add(w.start.to_bits() ^ w.end.to_bits().rotate_left(17));
        }
    }
    h
}

fn unspaced(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0x30FF | 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0xFF66..=0xFF9F | 0x20000..=0x3FFFF | 0x0E00..=0x0E7F)
}

pub fn right_to_left(text: &str) -> bool {
    let rtl = |c: char| matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF);
    let (r, l) = text.chars().fold((0, 0), |(r, l), c| if rtl(c) { (r + 1, l) } else { (r, l + c.is_alphabetic() as i32) });
    r > l
}

/// Splits words of scripts without spaces, so long lines can wrap and light up bit by bit.
fn tokens(words: impl Iterator<Item = (String, f64, f64)>) -> Vec<Token> {
    let mut out = Vec::new();
    for (text, start, end) in words {
        let parts: Vec<&str> = text.graphemes(true).collect();
        if parts.len() > 1 && text.chars().any(unspaced) {
            let step = (end - start).max(0.05) / parts.len() as f64;
            for (i, p) in parts.iter().enumerate() {
                let at = start + i as f64 * step;
                out.push(Token { text: p.to_string(), start: at, end: at + step, glued: i > 0 });
            }
        } else if !text.trim().is_empty() {
            out.push(Token { text: text.trim().to_string(), start, end, glued: false });
        }
    }
    out
}

type Timed = (String, f64, f64, bool);

/// Words of a line with timings; lines without word timings get an even spread.
fn timed_words(lines: &[LrcLine], i: usize) -> Vec<Timed> {
    let l = &lines[i];
    if !l.words.is_empty() {
        return l.words.iter().map(|w| (w.text.clone(), w.start, w.end, w.is_adlib)).collect();
    }
    let next = lines[i + 1..].iter().map(|n| n.time_sec).find(|t| *t > l.time_sec + 0.05);
    let parts: Vec<&str> = l.text.split_whitespace().collect();
    let span = (next.unwrap_or(l.time_sec + 3.5) - l.time_sec).clamp(0.6, 6.) * 0.82;
    let step = span / parts.len().max(1) as f64;
    parts
        .iter()
        .enumerate()
        .map(|(k, p)| (p.to_string(), l.time_sec + k as f64 * step, l.time_sec + (k + 1) as f64 * step, false))
        .collect()
}

fn backing_line(line: &LrcLine) -> bool {
    let text = line.text.trim();
    (text.starts_with('(') && text.trim_end_matches([',', '.', '!', '?']).ends_with(')'))
        || (!line.words.is_empty() && line.words.iter().all(|w| w.is_adlib))
}

/// Backing vocals as whole phrases, including their fades. They can start early or run on past a
/// new lead line. Lanes are handed out from the start of each overlapping group, so seeking and
/// expiring neighbours never move a phrase.
fn backing(lines: &[LrcLine]) -> Vec<Phrase> {
    let mut found: Vec<(usize, Range<usize>, f64, f64)> = Vec::new();
    for (line, l) in lines.iter().enumerate() {
        let all = backing_line(l);
        if all && l.words.is_empty() {
            let words = timed_words(lines, line);
            if let Some(last) = words.last() {
                found.push((line, 0..words.len(), l.time_sec - 0.12, last.2 + 0.55));
            }
        }
        let mut i = 0;
        while i < l.words.len() {
            let first = &l.words[i];
            if !all && !first.is_adlib {
                i += 1;
                continue;
            }
            let begin = i;
            let mut end = first.end.max(first.start + 0.15);
            i += 1;
            while i < l.words.len()
                && (all || l.words[i].is_adlib)
                && l.words[i].start <= end + 0.45
                && !l.words[i].text.starts_with('(')
            {
                end = end.max(l.words[i].end).max(l.words[i].start + 0.15);
                i += 1;
            }
            found.push((line, begin..i, first.start - 0.12, end + 0.55));
        }
    }
    found.sort_by(|a, b| a.2.total_cmp(&b.2));
    let mut out: Vec<Phrase> = Vec::with_capacity(found.len());
    let mut ends: Vec<f64> = Vec::new();
    let mut group = 0usize;
    for (line, range, start, finish) in found {
        if ends.iter().all(|&end| end <= start) {
            let lanes = ends.len();
            out[group..].iter_mut().for_each(|p| p.lanes = lanes);
            group = out.len();
            ends.clear();
        }
        let lane = ends.iter().position(|&end| end <= start).unwrap_or(ends.len());
        if lane == ends.len() {
            ends.push(finish);
        } else {
            ends[lane] = finish;
        }
        let words = tokens(timed_words(lines, line).drain(range).map(|w| (w.0, w.1, w.2)));
        out.push(Phrase { words, start, finish, lane, lanes: 1 });
    }
    let lanes = ends.len();
    out[group..].iter_mut().for_each(|p| p.lanes = lanes);
    out
}

impl Lead {
    /// Any text as a line of its own, its words `step` seconds apart from `start` on.
    pub fn spoken(text: &str, start: f64, step: f64) -> Self {
        let parts = text.split_whitespace().enumerate();
        let words = tokens(parts.map(|(i, w)| (w.to_string(), start + i as f64 * step, start + (i + 1) as f64 * step)));
        Self { start, end: words.last().map_or(start, |w| w.end), words, accent: None, hook: false, rtl: right_to_left(text) }
    }
}

fn clean_word(w: &str) -> String {
    w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_lowercase()
}

/// A stable choice of one word per line to set apart; some lines stay plain so it keeps its punch.
fn accent_word(words: &[Token], text: &str) -> Option<usize> {
    let h = hash(text);
    if words.len() < 3 || h % 5 == 0 {
        return None;
    }
    (0..words.len())
        .filter(|&k| {
            let w = clean_word(&words[k].text);
            w.chars().count() >= 4 && !STOP.contains(&w.as_str())
        })
        .max_by_key(|&k| (clean_word(&words[k].text).chars().count(), (h >> (k % 32)) & 7))
}

/// Lines the song repeats, in runs: a lone repeat between verse lines doesn't make a hook.
fn hooks(keys: &[String]) -> Vec<bool> {
    let mut count: HashMap<&str, usize> = HashMap::new();
    keys.iter().filter(|k| k.len() >= 6).for_each(|k| *count.entry(k).or_default() += 1);
    let mut hook: Vec<bool> = keys.iter().map(|k| count.get(k.as_str()).is_some_and(|c| *c >= 2)).collect();
    for i in 1..hook.len().saturating_sub(1) {
        hook[i] |= hook[i - 1] && hook[i + 1];
    }
    let mut i = 0;
    while i < hook.len() {
        let end = (i..hook.len()).find(|&j| !hook[j]).unwrap_or(hook.len());
        if end - i == 1 && count.get(keys[i].as_str()).is_none_or(|c| *c < 4) {
            hook[i] = false;
        }
        i = end + 1;
    }
    // A song that is one long repeat has no hook to stand out.
    if hook.iter().filter(|h| **h).count() * 10 > hook.len() * 8 {
        hook.iter_mut().enumerate().for_each(|(i, h)| *h = (i / 8) % 2 == 1);
    }
    hook
}

impl Script {
    pub fn new(lines: &[LrcLine], dur: f64) -> Self {
        let mut leads = Vec::new();
        let mut keys = Vec::new();
        for (i, l) in lines.iter().enumerate() {
            if backing_line(l) {
                continue;
            }
            let words = tokens(timed_words(lines, i).into_iter().filter(|w| !w.3).map(|w| (w.0, w.1, w.2)));
            let Some(end) = words.iter().map(|w| w.end).reduce(f64::max) else { continue };
            keys.push(words.iter().map(|w| clean_word(&w.text)).collect::<Vec<_>>().join(" "));
            leads.push(Lead { start: l.time_sec, end, accent: accent_word(&words, &l.text), words, hook: false, rtl: right_to_left(&l.text) });
        }
        for (lead, hook) in leads.iter_mut().zip(hooks(&keys)) {
            lead.hook = hook;
        }
        let sections = sections(&leads, dur);
        Self { leads, backing: backing(lines), sections }
    }

    /// The line being sung. It stays up a little after its last word, then the frame clears.
    pub fn lead_at(&self, pos: f64) -> Option<usize> {
        let i = self.leads.partition_point(|l| l.start <= pos + 0.06).checked_sub(1)?;
        (pos < self.leads[i].end + LINGER).then_some(i)
    }

    /// When line `i` leaves the screen.
    pub fn out(&self, i: usize) -> f64 {
        let next = self.leads.get(i + 1).map_or(f64::MAX, |n| n.start);
        (self.leads[i].end + LINGER).min(next)
    }

    /// When the hook that is playing at `pos` began.
    pub fn hook_since(&self, pos: f64) -> Option<f64> {
        let last = self.leads.partition_point(|l| l.start <= pos + 0.06).checked_sub(1)?;
        if !self.leads[last].hook || pos > self.out(last) + 0.6 {
            return None;
        }
        let first = (0..=last).rev().take_while(|&i| self.leads[i].hook).last()?;
        Some(self.leads[first].start)
    }

    /// How fast the song is sung, in words a second.
    pub fn words_a_second(&self) -> f32 {
        let words: f64 = self.leads.iter().flat_map(|l| &l.words).map(|w| if w.glued { 0.4 } else { 1. }).sum();
        let sung: f64 = self.leads.iter().map(|l| (l.end - l.words.first().map_or(l.start, |w| w.start)).max(0.3)).sum();
        if sung > 0. { (words / sung) as f32 } else { 0. }
    }

    /// True when backing vocals are heard while lead line `i` is up.
    pub fn has_company(&self, i: usize) -> bool {
        let Some(lead) = self.leads.get(i) else { return false };
        let until = self.leads.get(i + 1).map_or(f64::MAX, |next| next.start);
        self.backing.iter().any(|p| p.start < until && p.finish > lead.start)
    }

    /// The next line to come and how long until it starts.
    pub fn next_after(&self, pos: f64) -> Option<(usize, f64)> {
        let i = self.leads.partition_point(|l| l.start <= pos + 0.06);
        self.leads.get(i).map(|l| (i, l.start - pos))
    }

    #[cfg(test)]
    pub fn backing_at(&self, pos: f64) -> impl Iterator<Item = &Phrase> {
        self.backing.iter().take_while(move |p| p.start <= pos).filter(move |p| pos < p.finish)
    }

    pub fn section_at(&self, pos: f64) -> Option<(usize, Section)> {
        let i = self.sections.partition_point(|s| s.start <= pos).checked_sub(1)?;
        Some((i, self.sections[i]))
    }
}

fn sections(leads: &[Lead], dur: f64) -> Vec<Section> {
    let Some(first) = leads.first() else { return Vec::new() };
    let mut out = Vec::new();
    if first.start > 2.5 {
        out.push(Section { start: 0., part: Part::Intro });
    }
    for (i, l) in leads.iter().enumerate() {
        let part = if l.hook { Part::Hook } else { Part::Verse };
        let gap = i > 0 && l.start - leads[i - 1].end > BREAK;
        if gap || out.last().is_none_or(|s: &Section| s.part != part) {
            out.push(Section { start: (l.start - 0.1).max(0.), part });
        }
        let next = leads.get(i + 1).map_or(dur, |n| n.start);
        if next - l.end > BREAK {
            let part = if i + 1 == leads.len() { Part::Outro } else { Part::Break };
            out.push(Section { start: l.end + 1., part });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::LrcWord;

    fn line(text: &str, start: f64) -> LrcLine {
        LrcLine {
            time_sec: start,
            text: text.into(),
            aligned: false,
            audio_matched: false,
            words: vec![LrcWord { text: text.into(), start, end: start + 1., is_adlib: false }],
        }
    }

    fn plain(text: &str, start: f64) -> LrcLine {
        LrcLine { words: vec![], ..line(text, start) }
    }

    #[test]
    fn multiword_backing_phrase_keeps_its_layout_during_reveal() {
        let s = Script::new(&[plain("(oh yeah)", 1.)], 10.);
        for pos in [0.89, 1.5, 3.5] {
            let now: Vec<_> = s.backing_at(pos).collect();
            assert_eq!(now.len(), 1);
            assert_eq!((now[0].words.len(), now[0].lanes), (2, 1));
        }
        assert!(s.leads.is_empty());
    }

    #[test]
    fn backing_vocals_survive_a_main_line_cut() {
        let mut first = line("one", 0.);
        first.words.push(LrcWord { text: "(hey)".into(), start: 0.95, end: 1.35, is_adlib: true });
        let s = Script::new(&[first, line("two", 1.), line("(yeah)", 1.)], 10.);
        assert_eq!(s.lead_at(1.2), Some(1));
        assert_eq!(s.leads[0].words.len(), 1);
        let now: Vec<_> = s.backing_at(1.2).collect();
        assert_eq!(now.len(), 2);
        assert!(now.iter().all(|p| p.lanes == 2));
        assert_ne!(now[0].lane, now[1].lane);
        let later: Vec<_> = s.backing_at(2.1).collect();
        assert_eq!((later[0].lane, later[0].lanes), (now[1].lane, 2));
        assert_eq!(s.backing_at(5.).count(), 0);
        assert_eq!(s.lead_at(5.), None);
    }

    #[test]
    fn a_lead_knows_when_backing_vocals_join_it() {
        let s = Script::new(&[plain("on my own", 1.), plain("with friends", 10.), plain("(friends)", 12.), plain("alone again", 30.)], 40.);
        assert_eq!([0, 1, 2, 3].map(|i| s.has_company(i)), [false, true, false, false]);
    }

    #[test]
    fn a_backing_line_with_the_same_stamp_does_not_cut_the_lead_short() {
        let s = Script::new(&[plain("I love you", 10.), plain("(yeah)", 10.), plain("next one", 14.)], 20.);
        assert!(s.leads[0].end > 13., "{:?}", s.leads[0]);
    }

    #[test]
    fn repeated_lines_become_the_hook() {
        let mut lines = Vec::new();
        for (i, t) in ["first verse line", "second verse line", "sing it loud", "sing it proud", "third verse line", "fourth verse line", "sing it loud", "sing it proud", "last words here"]
            .iter()
            .enumerate()
        {
            lines.push(plain(t, 4. + i as f64 * 3.));
        }
        let s = Script::new(&lines, 60.);
        let hooks: Vec<bool> = s.leads.iter().map(|l| l.hook).collect();
        assert_eq!(hooks, [false, false, true, true, false, false, true, true, false]);
        let parts: Vec<Part> = s.sections.iter().map(|s| s.part).collect();
        assert_eq!(parts, [Part::Intro, Part::Verse, Part::Hook, Part::Verse, Part::Hook, Part::Verse, Part::Outro]);
        assert_eq!(s.section_at(1.).map(|s| s.1.part), Some(Part::Intro));
    }

    #[test]
    fn a_hook_is_counted_from_its_first_line() {
        let mut s = Script::new(&[plain("one two", 1.), plain("sing it loud", 4.), plain("sing it proud", 7.), plain("three four", 10.)], 20.);
        s.leads.iter_mut().zip([false, true, true, false]).for_each(|(l, h)| l.hook = h);
        assert_eq!([2., 4.5, 8., 11.].map(|t| s.hook_since(t)), [None, Some(4.), Some(4.), None]);
        assert_eq!(s.out(0), s.leads[0].end + LINGER.min(4. - s.leads[0].end));
        assert!(s.words_a_second() > 0.5 && Script::default().words_a_second() == 0.);
    }

    #[test]
    fn long_gaps_are_breaks() {
        let s = Script::new(&[plain("hello there", 0.5), plain("back again now", 40.)], 44.);
        let parts: Vec<Part> = s.sections.iter().map(|s| s.part).collect();
        assert_eq!(parts, [Part::Verse, Part::Break, Part::Verse]);
    }

    #[test]
    fn scripts_without_spaces_split_and_right_to_left_is_seen() {
        let s = Script::new(&[plain("君の名は", 1.), plain("שלום עולם", 5.)], 9.);
        assert_eq!(s.leads[0].words.len(), 4);
        assert!(s.leads[0].words[1].glued && !s.leads[0].words[0].glued);
        assert!(!s.leads[0].rtl && s.leads[1].rtl);
    }

    #[test]
    fn new_timings_change_the_fingerprint() {
        let a = [line("one", 1.)];
        let mut b = a.clone();
        b[0].words[0].end += 0.01;
        assert_ne!(fingerprint(Some("x"), &a, 10.), fingerprint(Some("x"), &b, 10.));
        assert_eq!(fingerprint(Some("x"), &a, 10.), fingerprint(Some("x"), &a, 10.));
    }
}
