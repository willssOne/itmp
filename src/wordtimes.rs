//! Word-by-word lyric times from the web. NetEase has them for most well-known songs (its karaoke
//! lyrics), measured on the recording itself. They are matched word for word to the lyrics a song
//! already has and stored as `<stem>.words.json`, the same file the speech model writes, so the
//! rest of the app doesn't care where a time came from.

use crate::downloader::{bare_title, is_speed_edit, lyric_match_score};
use crate::{lyrics, names, net, sync};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::{fs, thread};

/// One sung word: text, start and end in seconds.
type Word = (String, f64, f64);

/// Lyrics found for a song.
#[derive(Clone, Default)]
pub struct Found {
    /// Empty when only whole lines are timed.
    pub lines: Vec<Vec<Word>>,
    pub lrc: String,
    /// How far off the match is; lower is better.
    pub score: u64,
    /// Length of the recording the times belong to.
    pub length: u64,
}

fn ask(path: &str, params: &[(&str, &str)]) -> Option<Value> {
    net::get(&format!("https://music.163.com/api/{path}")).query(params).agent("Mozilla/5.0").timeout(8).json()
}

/// Looks `title` up on NetEase. A version with word times wins over one with a better fitting
/// length, as long as both are this song.
pub fn search(title: &str, artist: &str, dur: u64) -> Option<Found> {
    let first_artist = artist.split(',').next().unwrap_or(artist).trim();
    let bare = bare_title(title);
    let mut queries = vec![format!("{first_artist} {bare}")];
    let folded = format!("{} {}", names::fold_str(first_artist), names::fold_str(&bare));
    if !folded.eq_ignore_ascii_case(&queries[0]) {
        queries.push(folded);
    }
    let mut songs: Vec<(u64, u64, u64)> = Vec::new();
    for q in queries {
        let v = ask("search/get", &[("s", &q), ("type", "1"), ("limit", "20")])?;
        for s in v.pointer("/result/songs").and_then(Value::as_array).into_iter().flatten() {
            let by: Vec<_> = s["artists"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect();
            let length = (s["duration"].as_u64().unwrap_or(0) + 500) / 1000;
            let (Some(name), Some(id)) = (s["name"].as_str(), s["id"].as_u64()) else { continue };
            if let Some((score, length)) = lyric_match_score(name, &by.join(", "), length, title, artist, dur) {
                if !songs.iter().any(|x| x.2 == id) {
                    songs.push((score, length, id));
                }
            }
        }
        if songs.len() >= 3 {
            break;
        }
    }
    songs.sort();
    songs.truncate(6);
    // All at once: they share one connection each, and one slow answer doesn't hold up the rest.
    let mut found: Vec<Found> = thread::scope(|s| {
        let jobs: Vec<_> = songs.iter().map(|&(score, length, id)| s.spawn(move || lyrics_of(id, score, length))).collect();
        jobs.into_iter().filter_map(|j| j.join().ok().flatten()).collect()
    });
    found.sort_by_key(|f| (f.lines.is_empty(), f.score));
    found.into_iter().next()
}

fn lyrics_of(id: u64, score: u64, length: u64) -> Option<Found> {
    let id = id.to_string();
    let v = ask("song/lyric/v1", &[
        ("id", &id), ("cp", "false"), ("lv", "0"), ("kv", "0"), ("tv", "0"), ("rv", "0"), ("yv", "0"), ("ytv", "0"), ("yrv", "0"),
    ])?;
    let lines = parse_yrc(v.pointer("/yrc/lyric").and_then(Value::as_str).unwrap_or(""));
    let raw = v.pointer("/lrc/lyric").and_then(Value::as_str).unwrap_or("");
    let lrc: Vec<&str> = raw.lines().filter(|l| l.starts_with('[') && !credit(l)).collect();
    // Needs real times on most lines (some entries are a single credits line).
    let timed = lrc.iter().filter(|l| l.as_bytes().get(1).is_some_and(u8::is_ascii_digit)).count();
    let lines = if lines.len() >= 6 { lines } else { Vec::new() };
    (timed >= 6 || !lines.is_empty()).then(|| Found { lines, lrc: lrc.join("\n"), score, length })
}

/// "Lyrics by" and the like, which NetEase puts in front of the song.
fn credit(line: &str) -> bool {
    ["作词", "作曲", "编曲", "制作人", "纯音乐"].iter().any(|k| line.contains(k))
}

/// NetEase's karaoke format: `[line start,length](start,length,0)syllable(start,length,0)…`, in
/// milliseconds. Syllables without a space between them make one word.
fn parse_yrc(text: &str) -> Vec<Vec<Word>> {
    let mut out = Vec::new();
    for line in text.lines().filter(|l| l.starts_with('[')) {
        let Some((_, mut rest)) = line.split_once(']') else { continue };
        let mut words: Vec<Word> = Vec::new();
        let mut open = false;
        while let Some((start, len, after)) = stamp(rest) {
            let end = (0..after.len()).find(|&i| after.is_char_boundary(i) && stamp(&after[i..]).is_some()).unwrap_or(after.len());
            let (text, next) = after.split_at(end);
            rest = next;
            let (t0, t1) = (start as f64 / 1000., (start + len) as f64 / 1000.);
            for (i, part) in text.split(' ').enumerate() {
                if i > 0 {
                    open = false;
                }
                if part.is_empty() {
                    continue;
                }
                match words.last_mut().filter(|_| open) {
                    Some(w) => {
                        w.0.push_str(part);
                        w.2 = t1;
                    }
                    None => words.push((part.to_string(), t0, t1)),
                }
                open = true;
            }
        }
        if !words.is_empty() && !credit(&words[0].0) {
            out.push(words);
        }
    }
    out.sort_by(|a, b| a[0].1.total_cmp(&b[0].1));
    out
}

/// Reads one `(start,length,0)` from the front of `s`.
fn stamp(s: &str) -> Option<(u64, u64, &str)> {
    let (inside, after) = s.strip_prefix('(')?.split_once(')')?;
    let mut numbers = inside.split(',');
    let (a, b) = (numbers.next()?.parse().ok()?, numbers.next()?.parse().ok()?);
    numbers.next()?.parse::<u64>().ok()?;
    Some((a, b, after))
}

/// LRC text with these lines.
fn to_lrc(lines: &[Vec<Word>]) -> String {
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        let t = line[0].1;
        let text: Vec<_> = line.iter().map(|w| w.0.as_str()).collect();
        out.push_str(&format!("[{:02}:{:05.2}]{}\n", (t / 60.) as u64, t % 60., text.join(" ")));
        // A long pause gets its own empty line, so the words don't stretch across it.
        let end = line[line.len() - 1].2;
        if lines.get(i + 1).is_none_or(|n| n[0].1 > end + 3.) {
            out.push_str(&format!("[{:02}:{:05.2}]\n", (end / 60.) as u64, end % 60.));
        }
    }
    out
}

/// How alike two words are: 1 the same, 0 not at all.
fn alike(a: &str, b: &str) -> f32 {
    if a == b {
        return 1.;
    }
    let (n, m) = (a.chars().count(), b.chars().count());
    let same_start = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    // "runnin" and "running", or a word blanked out with stars (normalised to its first letters).
    if same_start >= 3 && same_start + 2 >= n.max(m) {
        return 0.8;
    }
    if same_start >= 1 && same_start == n.min(m) && n.min(m) <= 2 && n.max(m) >= 4 {
        return 0.3;
    }
    0.
}

fn plain(word: &str) -> String {
    names::fold_str(word).chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Pairs the words of the lyrics with the timed ones, keeping the order of both. `None` where a
/// lyric word isn't in the timed text.
fn pair_up(ours: &[(String, f64)], theirs: &[(String, f64)]) -> Vec<Option<usize>> {
    let (n, m) = (ours.len(), theirs.len());
    let mut best = vec![0f32; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    let gain = |i: usize, j: usize| {
        let s = alike(&ours[i].0, &theirs[j].0);
        // Choruses repeat: the copy sung around this time is meant.
        if s > 0. { s - 0.06 * ((ours[i].1 - theirs[j].1).abs() as f32).min(12.) } else { -1. }
    };
    for i in 1..=n {
        for j in 1..=m {
            let skip = best[at(i - 1, j)].max(best[at(i, j - 1)]);
            best[at(i, j)] = skip.max(best[at(i - 1, j - 1)] + gain(i - 1, j - 1));
        }
    }
    let mut out = vec![None; n];
    let (mut i, mut j) = (n, m);
    while i > 0 && j > 0 {
        let here = best[at(i, j)];
        if here == best[at(i - 1, j)] {
            i -= 1;
        } else if here == best[at(i, j - 1)] {
            j -= 1;
        } else {
            (i, j) = (i - 1, j - 1);
            out[i] = Some(j);
        }
    }
    out
}

/// Fits `timed` to the lyrics in `lrc` and returns the contents of `.words.json`, or `None` when
/// too little of the text agrees (a remix, or another song).
fn fit(lines: &[lyrics::LrcLine], timed: &[Vec<Word>]) -> Option<Value> {
    let ours: Vec<(String, f64)> = lines.iter().flat_map(|l| l.words.iter().map(|w| (plain(&w.text), w.start))).collect();
    let theirs: Vec<Word> = timed.iter().flatten().filter(|w| !plain(&w.0).is_empty()).cloned().collect();
    if ours.is_empty() || theirs.is_empty() || ours.len() * theirs.len() > 12_000_000 {
        return None;
    }
    let keys: Vec<(String, f64)> = theirs.iter().map(|w| (plain(&w.0), w.1)).collect();
    let pairs = pair_up(&ours, &keys);

    // The usual distance between the two, for the lines that have no partner.
    let mut shifts: Vec<f64> = Vec::new();
    let mut at = 0;
    for l in lines {
        if let Some(Some(j)) = pairs.get(at) {
            shifts.push(theirs[*j].1 - l.time_sec);
        }
        at += l.words.len();
    }
    if shifts.len() < 4 {
        return None;
    }
    shifts.sort_by(f64::total_cmp);
    let shift = shifts[shifts.len() / 2];

    let mut out = Vec::new();
    let (mut at, mut previous, mut placed) = (0, 0f64, 0);
    for (k, l) in lines.iter().enumerate() {
        let n = l.words.len();
        let mine = &pairs[at..at + n];
        at += n;
        let known = mine.iter().flatten().count();
        placed += known;
        if known == 0 || known * 5 < n * 2 {
            continue;
        }
        let mut words: Vec<Option<(f64, f64)>> = mine.iter().map(|p| p.map(|j| (theirs[j].1, theirs[j].2))).collect();
        // Words between two known ones share the time between them; the rest follow at a natural pace.
        let next_line = lines.get(k + 1).map_or(f64::MAX, |x| x.time_sec + shift);
        let weight = |i: usize| 0.6 + 0.12 * l.words[i].text.chars().count() as f64;
        let mut i = 0;
        while i < n {
            if words[i].is_some() {
                i += 1;
                continue;
            }
            let end = (i..n).find(|&e| words[e].is_some()).unwrap_or(n);
            let total: f64 = (i..end).map(weight).sum();
            let (from, to) = match (i.checked_sub(1).and_then(|p| words[p]), words.get(end).copied().flatten()) {
                (Some(a), Some(b)) => (a.1.min(b.0), b.0),
                (Some(a), None) => (a.1, (a.1 + 0.26 * total).min(next_line.max(a.1 + 0.08 * total))),
                (None, Some(b)) => ((b.0 - 0.26 * total).max(previous), b.0),
                (None, None) => break,
            };
            let mut t = from;
            for (w, slot) in (i..end).zip(words[i..end].iter_mut()) {
                let len = (to - from).max(0.) * weight(w) / total;
                *slot = Some((t, t + len));
                t += len;
            }
            i = end;
        }
        let words: Vec<(f64, f64)> = words.into_iter().flatten().collect();
        let first = words[0].0;
        // Out of order or far from where the line belongs: a chorus matched to the wrong copy.
        if first < previous - 0.5 || (first - l.time_sec - shift).abs() > 3.5 {
            continue;
        }
        previous = first;
        let words: Vec<_> = words.iter().map(|w| [round(w.0), round(w.1.max(w.0 + 0.05))]).collect();
        out.push(json!({"t": l.time_sec, "words": words}));
    }
    let enough = out.len() * 10 >= lines.len() * 6 && placed * 2 >= ours.len();
    enough.then(|| json!({
        "version": 2, "source": "netease", "offset": round(shift),
        "matched": out.len(), "total": lines.len(), "lines": out,
    }))
}

fn round(t: f64) -> f64 {
    (t * 1000.).round() / 1000.
}

/// Songs whose word times were looked up without luck, so they aren't asked for at every play.
struct Tried(PathBuf);

impl Tried {
    const RETRY: u64 = 30 * 24 * 3600;

    fn of(dir: &Path) -> Self {
        Self(dir.join(".meta_cache").join("word-times.txt"))
    }
    fn read(&self) -> HashMap<String, u64> {
        let now = crate::cache::now_ts();
        fs::read_to_string(&self.0)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once('\t').and_then(|(t, s)| Some((s.to_string(), t.parse().ok()?))))
            .filter(|(_, t)| now.saturating_sub(*t) < Self::RETRY)
            .collect()
    }
    fn add(&self, stem: &str) {
        static WRITING: Mutex<()> = Mutex::new(());
        let _held = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = self.read();
        all.insert(stem.to_string(), crate::cache::now_ts());
        let text: String = all.iter().map(|(s, t)| format!("{t}\t{s}\n")).collect();
        let _ = self.0.parent().map(fs::create_dir_all);
        let _ = fs::write(&self.0, text);
    }
}

/// Stores the word times in `found` for the lyrics `<stem>.lrc`. False if they don't fit.
pub fn store(dir: &Path, stem: &str, title: &str, dur: u64, found: &Found) -> bool {
    if found.lines.is_empty() {
        return false;
    }
    let mut lines = found.lines.clone();
    if is_speed_edit(title) && found.length > 0 && dur > 0 && found.length.abs_diff(dur) > 3 {
        let k = dur as f64 / found.length as f64;
        lines.iter_mut().flatten().for_each(|w| (w.1, w.2) = (w.1 * k, w.2 * k));
    }
    let name = format!("{stem}.lrc");
    let words = sync::words_path(dir, &name);
    // A concurrent import or audio alignment takes precedence over an online lookup.
    if words.exists() {
        return false;
    }
    let Some(doc) = fit(&lyrics::load_lrc(dir, &name, None), &lines) else { return false };
    use std::io::Write;
    let Ok(mut file) = fs::File::create_new(&words) else { return false };
    if file.write_all(doc.to_string().as_bytes()).is_err() {
        drop(file);
        let _ = fs::remove_file(&words);
        return false;
    }
    true
}

/// The lyrics themselves, for a song that has none from anywhere else.
pub fn lrc_of(found: &Found) -> String {
    if found.lines.is_empty() { found.lrc.clone() } else { to_lrc(&found.lines) }
}

/// Finds word times for a song whose lyrics only have line times. True when it has them now.
pub fn upgrade(dir: &Path, filename: &str, title: &str, artist: &str, dur: u64) -> bool {
    if !sync::needs_alignment(dir, filename) {
        return false;
    }
    let stem = filename.rsplit_once('.').map_or(filename, |(s, _)| s);
    let tried = Tried::of(dir);
    if tried.read().contains_key(stem) {
        return false;
    }
    // Offline: ask again next time.
    if net::get("https://music.163.com/robots.txt").timeout(5).send().is_err() {
        return false;
    }
    let stored = search(title, artist, dur).is_some_and(|found| store(dir, stem, title, dur, &found));
    if !stored {
        tried.add(stem);
    }
    stored
}

#[cfg(test)]
mod tests {
    use super::*;

    const YRC: &str = "{\"t\":0,\"c\":[{\"tx\":\"作词: \"}]}\n[1000,900](1000,200,0)I (1200,150,0)been (1350,250,0)run(1600,300,0)ning\n[3000,1500](3000,300,0)(yeah) (3300,400,0)all (3700,300,0)the (4000,500,0)time";

    #[test]
    fn syllables_join_into_words() {
        let lines = parse_yrc(YRC);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0][2], ("running".into(), 1.35, 1.9));
        assert_eq!(lines[1][0], ("(yeah)".into(), 3., 3.3));
        assert_eq!(to_lrc(&lines).lines().next(), Some("[00:01.00]I been running"));
    }

    #[test]
    fn times_land_on_the_lyrics_a_song_already_has() {
        let dir = std::env::temp_dir().join(format!("pear-words-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // Spelled differently, half a second early, and with a word the timed text lacks.
        fs::write(dir.join("a.lrc"), "[00:00.50]I been runnin'\n[00:02.50](Yeah) all of the time\n[00:06.00]One\n[00:08.00]Two three\n[00:09.00]Four five\n").unwrap();
        let mut found = Found { lines: parse_yrc(YRC), ..Found::default() };
        for (t, text) in [(6.5, "one"), (8.5, "two"), (8.8, "three"), (9.5, "four"), (9.8, "five")] {
            found.lines.push(vec![(text.into(), t, t + 0.2)]);
        }
        assert!(store(&dir, "a", "Song", 0, &found));
        let lines = lyrics::load_lrc(&dir, "a.m4a", None);
        assert!(lines.iter().all(|l| l.aligned));
        assert_eq!(lines[0].words[2].start, 1.35);
        let of = &lines[1].words[2];
        assert!(of.start >= 3.7 - 1e-9 && of.end <= 3.7 + 0.06, "{of:?}");
        assert_eq!(lines[1].words[4].start, 4.);

        // Another song's times are refused, and leave the old lyrics alone.
        found.lines = (0..9).map(|i| vec![(format!("other{i}"), i as f64, i as f64 + 0.5)]).collect();
        assert!(!store(&dir, "a", "Song", 0, &found));
        assert!(lyrics::load_lrc(&dir, "a.m4a", None).iter().all(|l| l.aligned));
        fs::remove_file(sync::words_path(&dir, "a.m4a")).unwrap();
        assert!(!store(&dir, "a", "Song", 0, &found));
        assert!(!sync::words_path(&dir, "a.m4a").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// Developer check: looks up the songs in `LYRIC_BARE` and compares with the measured times in `LYRIC_LIB`.
    #[test]
    #[ignore]
    fn real_songs() {
        let (Ok(real), Ok(bare)) = (std::env::var("LYRIC_LIB"), std::env::var("LYRIC_BARE")) else { return };
        let (real, bare) = (PathBuf::from(real), PathBuf::from(bare));
        let doc: Value = serde_json::from_str(&fs::read_to_string(real.join(".cache_index.json")).unwrap()).unwrap();
        let mut names: Vec<String> = fs::read_dir(&bare).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| !n.ends_with(".lrc") && !n.ends_with(".json")).collect();
        names.sort();
        let step: usize = std::env::var("LYRIC_STEP").ok().and_then(|s| s.parse().ok()).unwrap_or(5);
        let picked: Vec<String> = names.into_iter().step_by(step).collect();
        let (next, all) = (std::sync::atomic::AtomicUsize::new(0), Mutex::new(Vec::new()));
        let count = Mutex::new([0usize; 3]);
        thread::scope(|s| for _ in 0..5 { s.spawn(|| loop {
            let Some(f) = picked.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) else { break };
            let e = doc["entries"].get(f).cloned().unwrap_or_default();
            let (Some(title), Some(artist)) = (e["title"].as_str(), e["artist"].as_str()) else { continue };
            let dur = e["duration_sec"].as_u64().unwrap_or(0);
            let stem = f.rsplit_once('.').unwrap().0;
            let found = search(title, artist, dur);
            let words = found.as_ref().is_some_and(|f| !f.lines.is_empty());
            let fits = found.is_some_and(|x| store(&bare, stem, title, dur, &x));
            { let mut c = count.lock().unwrap(); c[0] += 1; c[1] += words as usize; c[2] += fits as usize; }
            if !fits { println!("{} {f} ({dur}s)", if words { "does not fit:" } else { "no word times:" }); continue }
            let (a, b) = (lyrics::load_lrc(&bare, f, None), lyrics::load_lrc(&real, f, None));
            let mut errs: Vec<f64> = a.iter().zip(&b).filter(|(a, b)| a.aligned && b.aligned && a.words.len() == b.words.len())
                .flat_map(|(a, b)| a.words.iter().zip(&b.words).map(|(x, y)| (x.start - y.start).abs())).collect();
            errs.sort_by(f64::total_cmp);
            if errs.len() > 10 { println!("  median {:.3} p90 {:.3}  {}/{} lines  {f}", errs[errs.len() / 2], errs[errs.len() * 9 / 10], a.iter().filter(|l| l.aligned).count(), a.len()); }
            all.lock().unwrap().extend(errs);
        }); });
        let mut all = all.into_inner().unwrap();
        all.sort_by(f64::total_cmp);
        println!("{:?} songs/with word times/fitted; words median {:.3} p90 {:.3}", count.into_inner().unwrap(), all[all.len() / 2], all[all.len() * 9 / 10]);
    }
}
