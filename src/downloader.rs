use crate::{
    cache::{
        add_track_to_playlist, edit_library, find_cached_track, home_dir, is_audio_file,
        load_and_sync_library, now_ts, pretty_title_from_filename, prune_lru, sanitize_slug,
    },
    names,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    pub id: String,
    pub duration: String,
    /// Cleaned artist name; `channel` is the raw uploader.
    pub uploader: String,
    pub channel: String,
    pub title: String,
    pub thumbnail: String,
    /// Album name when provided by the music catalog (e.g. YouTube Music).
    #[serde(default)]
    pub album: String,
    /// Direct audio source URL (e.g. `https://music.youtube.com/watch?v=...` or SoundCloud URL).
    #[serde(default)]
    pub url: String,
    /// Play count when known, used to prefer canonical official releases over covers/bootlegs.
    #[serde(default)]
    pub plays: u64,
    /// True when parsed from a structured official audio-track catalog (title & artist already clean).
    #[serde(default)]
    pub official_audio: bool,
}

impl SearchResult {
    pub fn seconds(&self) -> u64 {
        self.duration
            .split(':')
            .try_fold(0u64, |acc, p| p.parse::<u64>().ok().map(|n| acc * 60 + n))
            .unwrap_or(0)
    }

    /// (title, artist) as this track should be named in the library.
    pub fn song_name(&self) -> (String, String) {
        if self.official_audio {
            (self.title.trim().to_string(), self.uploader.trim().to_string())
        } else {
            crate::names::from_upload(&self.title, &self.channel)
        }
    }

    /// Direct audio-source URL for downloading this track.
    pub fn source_url(&self) -> String {
        if !self.url.trim().is_empty() {
            self.url.clone()
        } else {
            format!("https://music.youtube.com/watch?v={}", self.id)
        }
    }

    /// Short source tag shown in search results for non-catalog audio sources.
    pub fn source_label(&self) -> Option<&'static str> {
        if self.url.contains("soundcloud.com") {
            Some("SoundCloud")
        } else if self.url.contains("bandcamp.com") {
            Some("Bandcamp")
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpotifyTrackSpec {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_sec: u64,
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SpotifyImportBundle {
    pub kind: String,
    pub collection_name: String,
    pub cover_url: Option<String>,
    pub tracks: Vec<SpotifyTrackSpec>,
}

const YTM_SEARCH_URL: &str = "https://music.youtube.com/youtubei/v1/search?prettyPrint=false";
/// InnerTube filter params for YouTube Music "Songs" (official audio tracks only, no videos).
const YTM_SONGS_PARAMS: &str = "EgWKAQIIAWoMEAMQBBAJEAoQBRAV";

/// Highest-quality audio format selector:
/// 1) Lossless (FLAC / ALAC / PCM WAV) whenever available
/// 2) High-bitrate streams (>= 200 kbps, e.g. 256k Opus/AAC or 320k MP3)
/// 3) Studio 48kHz Opus (>= 96 kbps, perceptually superior to 128k AAC even on quiet VBR tracks)
/// 4) Highest-bitrate audio stream available on the source
const BEST_AUDIO_FORMAT: &str = "bestaudio[acodec=flac]/bestaudio[acodec=alac]/bestaudio[acodec^=pcm]/bestaudio[abr>=200]/bestaudio[acodec=opus][abr>=96]/bestaudio/best";
const BEST_AUDIO_SORT: &str = "abr,asr,acodec:flac:alac:wav:opus:mp4a:aac";

const DEGRADED_VARIANTS: &[&str] = &[
    "live",
    "sped up",
    "speed up",
    "slowed",
    "reverb",
    "remix",
    "instrumental",
    "karaoke",
    "cover",
    "nightcore",
    "8d",
    "loop",
    "1 hour",
    "snippet",
    "leak",
    "reaction",
    "type beat",
    "clean",
    "radio edit",
    "bass boosted",
    "mashup",
    "acapella",
    "lullaby",
    "parody",
    "tribute",
    "music box",
    "8 bit",
    "ringtone",
    "piano version",
    "lo fi",
    "lofi",
    "fanmade",
    "fan made",
    "chopped",
    "screwed",
    "made famous by",
    "acoustic",
    "extended",
];

const JUNK_VARIANTS: &[&str] = &[
    "karaoke",
    "lullaby",
    "parody",
    "tribute",
    "made famous by",
    "music box",
    "ringtone",
    "8 bit",
];

fn has_word_phrase(folded_text: &str, phrase: &str) -> bool {
    let padded = format!(
        " {} ",
        folded_text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    );
    padded.contains(&format!(" {phrase} "))
}

fn is_duration_token(s: &str) -> bool {
    let t = s.trim();
    let parts: Vec<&str> = t.split(':').collect();
    if parts.len() != 2 && parts.len() != 3 {
        return false;
    }
    if parts[0].is_empty() || !parts[0].chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    parts[1..]
        .iter()
        .all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_digit()))
}

fn parse_play_count(text: &str) -> u64 {
    let lower = text.trim().to_ascii_lowercase();
    if !lower.contains("play") {
        return 0;
    }
    let Some(token) = lower.split_whitespace().next() else {
        return 0;
    };
    let clean = token.replace(',', "");
    let (num_str, mult) = if let Some(n) = clean.strip_suffix('b') {
        (n, 1_000_000_000.0)
    } else if let Some(n) = clean.strip_suffix('m') {
        (n, 1_000_000.0)
    } else if let Some(n) = clean.strip_suffix('k') {
        (n, 1_000.0)
    } else {
        (clean.as_str(), 1.0)
    };
    num_str
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| (v * mult) as u64)
        .unwrap_or(0)
}

fn upgrade_ytm_thumb(url: &str) -> String {
    if let Some(eq_pos) = url.rfind("=w") {
        let tail = &url[eq_pos..];
        if tail.contains("-h") {
            return format!("{}=w544-h544-l90-rj", &url[..eq_pos]);
        }
    }
    url.to_string()
}

fn collect_ytm_song_renderers<'a>(val: &'a Value, out: &mut Vec<&'a Value>) {
    match val {
        Value::Object(map) => {
            if let Some(item) = map.get("musicResponsiveListItemRenderer") {
                out.push(item);
            }
            for v in map.values() {
                collect_ytm_song_renderers(v, out);
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_ytm_song_renderers(v, out);
            }
        }
        _ => {}
    }
}

fn parse_ytm_song_item(item: &Value) -> Option<SearchResult> {
    let play_watch = item.pointer(
        "/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint",
    );
    let title_watch = item.pointer(
        "/flexColumns/0/musicResponsiveListItemFlexColumnRenderer/text/runs/0/navigationEndpoint/watchEndpoint",
    );
    let watch = play_watch.or(title_watch);

    // Strictly allow official Audio Track (ATV) items ONLY — reject OMV (music videos) & UGC (YouTube videos).
    let music_video_type = watch
        .and_then(|w| w.pointer("/watchEndpointMusicSupportedConfigs/watchEndpointMusicConfig/musicVideoType"))
        .and_then(|v| v.as_str())?;
    if music_video_type != "MUSIC_VIDEO_TYPE_ATV" {
        return None;
    }

    let id = item
        .pointer("/playlistItemData/videoId")
        .and_then(|v| v.as_str())
        .or_else(|| watch.and_then(|w| w.get("videoId")).and_then(|v| v.as_str()))?
        .trim()
        .to_string();
    if id.is_empty() {
        return None;
    }

    let cols = item.get("flexColumns")?.as_array()?;
    let title = cols
        .first()?
        .pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs")
        .and_then(|v| v.as_array())
        .map(|runs| {
            runs.iter()
                .filter_map(|r| r.get("text").and_then(|t| t.as_str()))
                .collect::<String>()
        })
        .unwrap_or_default()
        .trim()
        .to_string();
    if title.is_empty() {
        return None;
    }

    let mut artist = String::new();
    let mut album = String::new();
    let mut duration = String::new();
    let mut plays = 0u64;

    if let Some(runs) = cols
        .get(1)
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs"))
        .and_then(|v| v.as_array())
    {
        // Split runs into segments delimited by " • " (or " · ").
        let mut segments: Vec<(String, Option<&str>)> = Vec::new();
        let mut cur_text = String::new();
        let mut cur_page_type: Option<&str> = None;
        for run in runs {
            let txt = run.get("text").and_then(|t| t.as_str()).unwrap_or("");
            if txt.trim() == "•" || txt.trim() == "·" {
                let s = cur_text.trim().to_string();
                if !s.is_empty() {
                    segments.push((s, cur_page_type));
                }
                cur_text.clear();
                cur_page_type = None;
                continue;
            }
            cur_text.push_str(txt);
            if let Some(pt) = run
                .pointer("/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
                .and_then(|v| v.as_str())
            {
                if cur_page_type.is_none() || pt == "MUSIC_PAGE_TYPE_ALBUM" {
                    cur_page_type = Some(pt);
                }
            }
        }
        let s = cur_text.trim().to_string();
        if !s.is_empty() {
            segments.push((s, cur_page_type));
        }

        let mut remaining: Vec<String> = Vec::new();
        for (seg, page_type) in segments {
            if seg.eq_ignore_ascii_case("song") {
                continue;
            }
            if is_duration_token(&seg) {
                duration = seg;
                continue;
            }
            let p = parse_play_count(&seg);
            if p > 0 {
                plays = plays.max(p);
                continue;
            }
            match page_type {
                Some("MUSIC_PAGE_TYPE_ALBUM") if album.is_empty() => album = seg,
                Some("MUSIC_PAGE_TYPE_ARTIST") if artist.is_empty() => artist = seg,
                _ => remaining.push(seg),
            }
        }
        for seg in remaining {
            if artist.is_empty() {
                artist = seg;
            } else if album.is_empty() {
                album = seg;
            }
        }
    }

    if let Some(runs) = cols
        .get(2)
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs"))
        .and_then(|v| v.as_array())
    {
        let txt: String = runs
            .iter()
            .filter_map(|r| r.get("text").and_then(|t| t.as_str()))
            .collect();
        plays = plays.max(parse_play_count(&txt));
    }

    if duration.is_empty() {
        return None;
    }

    let thumb = item
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.last())
        .and_then(|t| t.get("url"))
        .and_then(|u| u.as_str())
        .map(upgrade_ytm_thumb)
        .unwrap_or_default();

    let clean_artist = crate::cache::clean_artist_name(&artist);
    Some(SearchResult {
        url: format!("https://music.youtube.com/watch?v={id}"),
        id,
        duration,
        uploader: clean_artist,
        channel: artist,
        title,
        thumbnail: thumb,
        album,
        plays,
        official_audio: true,
    })
}

/// Searches YouTube Music's Songs-only catalog (official Art Tracks only, strictly NO YouTube videos).
fn search_ytmusic_songs(query: &str) -> Result<Vec<SearchResult>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let body = serde_json::json!({
        "context": {
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": "1.20250101.01.00",
                "hl": "en",
                "gl": "US"
            }
        },
        "query": q,
        "params": YTM_SONGS_PARAMS
    })
    .to_string();

    let out = Command::new("curl")
        .args([
            "-sL",
            "--max-time",
            "10",
            "-X",
            "POST",
            "-H",
            "Content-Type: application/json",
            "-H",
            "Origin: https://music.youtube.com",
            "-H",
            "Referer: https://music.youtube.com/",
            "-A",
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/120.0.0.0 Safari/537.36",
            "--data-raw",
            &body,
            YTM_SEARCH_URL,
        ])
        .output()
        .map_err(|e| format!("failed to query YouTube Music: {e}"))?;

    if !out.status.success() {
        return Err("YouTube Music search request failed".into());
    }
    let doc: Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("invalid YouTube Music JSON: {e}"))?;

    let mut renderers = Vec::new();
    collect_ytm_song_renderers(&doc, &mut renderers);

    let mut results = Vec::new();
    for r in renderers {
        if let Some(song) = parse_ytm_song_item(r) {
            results.push(song);
        }
    }
    Ok(results)
}

fn parse_flat_ytdlp_lines(stdout: &str, default_yt_thumb: bool) -> Vec<SearchResult> {
    let mut results = Vec::new();
    for line in stdout.lines() {
        let parts: Vec<&str> = line.splitn(6, '\t').collect();
        // Channels and playlists come back without a duration; they can't be played.
        if parts.len() >= 4 && parts[1].trim() != "NA" {
            let id = parts[0].trim().to_string();
            let raw_url = parts
                .get(5)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty() && *s != "NA")
                .map(str::to_string)
                .unwrap_or_default();
            let thumb = parts
                .get(4)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty() && *s != "NA")
                .map(str::to_string)
                .unwrap_or_else(|| {
                    if default_yt_thumb && !raw_url.contains("soundcloud.com") {
                        format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg")
                    } else {
                        String::new()
                    }
                });
            let uploader = crate::cache::clean_artist_name(parts[2]);
            let url = if !raw_url.is_empty() {
                raw_url
            } else {
                format!("https://music.youtube.com/watch?v={id}")
            };
            results.push(SearchResult {
                id,
                duration: parts[1].trim().to_string(),
                uploader: if uploader == "NA" { String::new() } else { uploader },
                channel: parts[2].trim().to_string(),
                title: parts[3].trim().to_string(),
                thumbnail: thumb,
                album: String::new(),
                url,
                plays: 0,
                official_audio: false,
            });
        }
    }
    results
}

/// Searches SoundCloud (audio-only platform) for unreleased / underground / indie tracks not on streaming.
fn search_soundcloud(query: &str, limit: usize) -> Result<Vec<SearchResult>, String> {
    let target = format!("scsearch{limit}:{}", query.trim());
    let out = Command::new("yt-dlp")
        .args([
            "--flat-playlist",
            "--no-warnings",
            "--print",
            "%(id)s\t%(duration_string)s\t%(uploader)s\t%(title)s\t%(thumbnail)s\t%(webpage_url)s",
            &target,
        ])
        .output()
        .map_err(|e| format!("failed to run yt-dlp: {e}"))?;

    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(parse_flat_ytdlp_lines(
        &String::from_utf8_lossy(&out.stdout),
        false,
    ))
}

/// Extracts track(s) from a directly pasted URL (e.g. YouTube Music, SoundCloud, Bandcamp).
fn extract_url_tracks(url: &str) -> Result<Vec<SearchResult>, String> {
    let out = Command::new("yt-dlp")
        .args([
            "--flat-playlist",
            "--no-warnings",
            "--print",
            "%(id)s\t%(duration_string)s\t%(uploader)s\t%(title)s\t%(thumbnail)s\t%(webpage_url)s",
            url,
        ])
        .output()
        .map_err(|e| format!("failed to run yt-dlp: {e}"))?;

    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(parse_flat_ytdlp_lines(
        &String::from_utf8_lossy(&out.stdout),
        true,
    ))
}

fn edit_distance_le_one(a: &str, b: &str) -> bool {
    let ca: Vec<char> = a.chars().collect();
    let cb: Vec<char> = b.chars().collect();
    let (la, lb) = (ca.len(), cb.len());
    if la.abs_diff(lb) > 1 {
        return false;
    }
    let (mut i, mut j, mut edits) = (0, 0, 0);
    while i < la && j < lb {
        if ca[i] == cb[j] {
            i += 1;
            j += 1;
        } else {
            edits += 1;
            if edits > 1 {
                return false;
            }
            if la > lb {
                i += 1;
            } else if lb > la {
                j += 1;
            } else {
                i += 1;
                j += 1;
            }
        }
    }
    edits + (la - i) + (lb - j) <= 1
}

fn folded_words(s: &str) -> Vec<String> {
    names::fold_str(s)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn query_token_matches(token: &str, candidate_words: &[String], candidate_norm: &str) -> bool {
    if candidate_words.iter().any(|w| w == token) {
        return true;
    }
    if token.len() >= 3 && candidate_norm.contains(token) {
        return true;
    }
    // Only allow 1-char typo matching on 5+ char words so short words like "yeat" never match "feat"/"beat".
    if token.len() >= 5 && candidate_words.iter().any(|w| edit_distance_le_one(token, w)) {
        return true;
    }
    false
}

fn unrequested_variant_penalty(item: &SearchResult, wanted_folded: &str) -> i64 {
    let combined = names::fold_str(&format!("{} {} {}", item.title, item.uploader, item.album));
    let mut penalty = 0i64;
    for bad in DEGRADED_VARIANTS {
        if has_word_phrase(&combined, bad) && !has_word_phrase(wanted_folded, bad) {
            penalty += 65;
        }
    }
    penalty
}

fn is_unrequested_junk(item: &SearchResult, wanted_folded: &str) -> bool {
    let combined = names::fold_str(&format!("{} {} {}", item.title, item.uploader, item.album));
    JUNK_VARIANTS
        .iter()
        .any(|bad| has_word_phrase(&combined, bad) && !has_word_phrase(wanted_folded, bad))
}

fn plays_bonus(plays: u64, scale: f64) -> i64 {
    if plays == 0 {
        0
    } else {
        ((plays as f64).log10() * scale) as i64
    }
}

fn has_strong_match(query: &str, results: &[SearchResult]) -> bool {
    let q_folded = names::fold_str(query);
    let q_tokens: Vec<String> = folded_words(query)
        .into_iter()
        .filter(|w| w.len() >= 2)
        .collect();
    if q_tokens.is_empty() {
        return !results.is_empty();
    }

    results.iter().take(6).any(|r| {
        if unrequested_variant_penalty(r, &q_folded) > 0 {
            return false;
        }
        let (title, artist) = r.song_name();
        let combined = format!("{title} {artist} {}", r.album);
        let words = folded_words(&combined);
        let norm = names::norm(&combined);
        let all_match = q_tokens
            .iter()
            .all(|t| query_token_matches(t, &words, &norm));
        if all_match {
            return r.plays >= 1_000 || r.official_audio;
        }
        // Handle non-Latin official titles (e.g. "yoasobi idol" -> "アイドル" by YOASOBI).
        let non_latin_title = title.chars().any(|c| c.is_alphabetic() && !c.is_ascii());
        if non_latin_title && r.plays >= 100_000 {
            let artist_words = folded_words(&artist);
            let artist_norm = names::norm(&artist);
            if q_tokens
                .iter()
                .any(|t| query_token_matches(t, &artist_words, &artist_norm))
            {
                return true;
            }
        }
        false
    })
}

fn score_search_candidate(item: &SearchResult, source_rank: usize, query: &str) -> i64 {
    let q_folded = names::fold_str(query);
    let q_tokens = folded_words(query);
    let (title, artist) = item.song_name();
    let title_words = folded_words(&title);
    let artist_words = folded_words(&artist);
    let combined_words: Vec<String> = title_words
        .iter()
        .chain(artist_words.iter())
        .chain(folded_words(&item.album).iter())
        .cloned()
        .collect();
    let combined_norm = names::norm(&format!("{title} {artist} {}", item.album));

    let mut score = 0i64;
    if !q_tokens.is_empty() {
        let matched = q_tokens
            .iter()
            .filter(|t| query_token_matches(t, &combined_words, &combined_norm))
            .count();
        score += (matched as i64 * 120) / q_tokens.len() as i64;
        if matched == q_tokens.len() {
            score += 80;
        }
        if q_tokens.iter().any(|t| query_token_matches(t, &title_words, &names::norm(&title))) {
            score += 20;
        }
        if !artist.is_empty()
            && q_tokens
                .iter()
                .any(|t| query_token_matches(t, &artist_words, &names::norm(&artist)))
        {
            score += 30;
        }
    }

    if item.official_audio {
        score += 35;
    }
    score += plays_bonus(item.plays, 6.0);
    score -= unrequested_variant_penalty(item, &q_folded);
    // Gentle tie-breaker preserving per-source catalog ordering.
    score -= (source_rank as i64) * 2;
    score
}

fn rank_and_dedupe_songs(query: &str, items: Vec<(usize, SearchResult)>) -> Vec<SearchResult> {
    let q_folded = names::fold_str(query);
    let mut scored: Vec<(i64, usize, SearchResult)> = items
        .into_iter()
        .enumerate()
        .map(|(order, (source_rank, item))| {
            (score_search_candidate(&item, source_rank, query), order, item)
        })
        .collect();

    let has_non_junk = scored
        .iter()
        .any(|(_, _, r)| !is_unrequested_junk(r, &q_folded));
    if has_non_junk {
        scored.retain(|(_, _, r)| !is_unrequested_junk(r, &q_folded));
    }

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let mut out: Vec<SearchResult> = Vec::new();
    for (_, _, item) in scored {
        let (title, artist) = item.song_name();
        let key = names::title_key(&title, &artist);
        let dur = item.seconds();
        let dup = out.iter().any(|existing| {
            if existing.id == item.id && existing.url == item.url {
                return true;
            }
            let (et, ea) = existing.song_name();
            !key.is_empty()
                && names::title_key(&et, &ea) == key
                && (artist.is_empty() || ea.is_empty() || names::same_artist(&ea, &artist))
                && existing.seconds().abs_diff(dur) <= 8
        });
        if !dup {
            out.push(item);
            if out.len() >= 16 {
                break;
            }
        }
    }
    out
}

/// Searches for the highest-quality official audio versions of any song.
/// Uses YouTube Music Songs-only (official Art Tracks, strictly NO YouTube videos)
/// and supplements with SoundCloud audio when a song isn't on official streaming catalogs.
pub fn search_songs(query: &str) -> Result<Vec<SearchResult>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    if q.starts_with("http://") || q.starts_with("https://") {
        return extract_url_tracks(q);
    }

    let ytm_res = search_ytmusic_songs(q);
    let ytm_list = match &ytm_res {
        Ok(list) => list.clone(),
        Err(_) => Vec::new(),
    };
    let mut combined: Vec<(usize, SearchResult)> = ytm_list
        .iter()
        .cloned()
        .enumerate()
        .collect();

    if !has_strong_match(q, &ytm_list) {
        match search_soundcloud(q, 8) {
            Ok(sc) => combined.extend(sc.into_iter().enumerate()),
            Err(sc_err) if combined.is_empty() => {
                if let Err(ytm_err) = ytm_res {
                    return Err(format!("{ytm_err}; {sc_err}"));
                }
            }
            Err(_) => {}
        }
    }

    Ok(rank_and_dedupe_songs(q, combined))
}

#[allow(dead_code)]
pub fn search_youtube(query: &str) -> Result<Vec<SearchResult>, String> {
    search_songs(query)
}

fn parse_spotify_kind_and_id(input: &str) -> Option<(String, String)> {
    let trimmed = input.trim();
    // Handle spotify:track:ID / spotify:album:ID / spotify:playlist:ID
    if let Some(rest) = trimmed.strip_prefix("spotify:") {
        let parts: Vec<&str> = rest.split(':').collect();
        if parts.len() >= 2 && matches!(parts[0], "track" | "album" | "playlist") {
            return Some((parts[0].to_string(), parts[1].to_string()));
        }
    }
    // Handle https://open.spotify.com/(intl-xx/)?(embed/)?(track|album|playlist)/<id>?...
    for kind in ["track", "album", "playlist"] {
        let needle = format!("/{kind}/");
        if let Some(pos) = trimmed.find(&needle) {
            let after = &trimmed[pos + needle.len()..];
            let id: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect();
            if !id.is_empty() {
                return Some((kind.to_string(), id));
            }
        }
    }
    None
}

fn pick_best_spotify_cover(entity: &Value) -> Option<String> {
    if let Some(arr) = entity.pointer("/visualIdentity/image").and_then(|v| v.as_array()) {
        let best = arr
            .iter()
            .filter_map(|item| {
                let url = item.get("url")?.as_str()?;
                let w = item.get("maxWidth").and_then(|x| x.as_u64()).unwrap_or(0);
                Some((w, url.to_string()))
            })
            .max_by_key(|(w, _)| *w);
        if let Some((_, u)) = best {
            return Some(u);
        }
    }
    if let Some(arr) = entity.pointer("/coverArt/sources").and_then(|v| v.as_array()) {
        if let Some(u) = arr.first().and_then(|s| s.get("url")).and_then(|v| v.as_str()) {
            return Some(u.to_string());
        }
    }
    None
}

pub fn fetch_spotify_metadata(input: &str) -> Result<SpotifyImportBundle, String> {
    let (kind, id) = parse_spotify_kind_and_id(input)
        .ok_or_else(|| "Not a valid Spotify track, album, or playlist URL/URI".to_string())?;

    // If logged in to Spotify, use the official authenticated Web API first (supports private playlists!)
    let mut sess = crate::spotify::load_session();
    if sess.is_logged_in() {
        if let Ok(bundle) = crate::spotify::fetch_url_authenticated(&mut sess, &kind, &id) {
            if !bundle.tracks.is_empty() {
                return Ok(bundle);
            }
        }
    }
    let embed_url = format!("https://open.spotify.com/embed/{kind}/{id}");
    let out = Command::new("curl")
        .args([
            "-sL",
            "--max-time",
            "12",
            "-A",
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/120.0.0.0 Safari/537.36",
            &embed_url,
        ])
        .output()
        .map_err(|e| format!("curl failed: {e}"))?;

    if !out.status.success() {
        return Err("Failed to fetch Spotify embed page".into());
    }
    let html = String::from_utf8_lossy(&out.stdout);
    let marker = "<script id=\"__NEXT_DATA__\"";
    let start = html
        .find(marker)
        .ok_or("Spotify page did not include track metadata (is it private?)")?;
    let after_tag = html[start..]
        .find('>')
        .ok_or("Malformed Spotify script tag")?;
    let json_start = start + after_tag + 1;
    let json_end = html[json_start..]
        .find("</script>")
        .ok_or("Unterminated Spotify JSON")?;
    let raw_json = &html[json_start..json_start + json_end];
    let doc: Value = serde_json::from_str(raw_json).map_err(|e| format!("JSON parse error: {e}"))?;
    let ent = doc
        .pointer("/props/pageProps/state/data/entity")
        .ok_or("Missing entity in Spotify data")?;

    let col_name = ent
        .get("name")
        .or_else(|| ent.get("title"))
        .and_then(|v| v.as_str())
        .unwrap_or("Spotify Import")
        .replace('\u{a0}', " ");
    let cover_url = pick_best_spotify_cover(ent);

    let mut tracks = Vec::new();
    if kind == "track" {
        let artists = ent
            .get("artists")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|a| a.get("name").and_then(|n| n.as_str()))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        let dur_ms = ent.get("duration").and_then(|v| v.as_u64()).unwrap_or(0);
        tracks.push(SpotifyTrackSpec {
            title: col_name.clone(),
            artist: artists,
            album: String::new(),
            duration_sec: dur_ms / 1000,
            cover_url: cover_url.clone(),
        });
    } else if let Some(list) = ent.get("trackList").and_then(|v| v.as_array()) {
        for item in list {
            let t = item
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .replace('\u{a0}', " ");
            if t.is_empty() {
                continue;
            }
            let artist = item
                .get("subtitle")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .replace('\u{a0}', " ");
            let dur_ms = item.get("duration").and_then(|v| v.as_u64()).unwrap_or(0);
            tracks.push(SpotifyTrackSpec {
                title: t,
                artist,
                album: if kind == "album" {
                    col_name.clone()
                } else {
                    String::new()
                },
                duration_sec: dur_ms / 1000,
                cover_url: cover_url.clone(),
            });
        }
    }

    if tracks.is_empty() {
        return Err("No playable tracks found in Spotify link".into());
    }

    Ok(SpotifyImportBundle {
        kind,
        collection_name: col_name,
        cover_url,
        tracks,
    })
}

fn download_cover_image(dir: &Path, stem: &str, url: &str) -> Option<String> {
    let fname = format!("{stem}.jpg");
    let dest = dir.join(&fname);
    if dest.is_file() {
        return Some(fname);
    }
    let status = Command::new("curl")
        .args(["-sL", "--max-time", "10", "-o", dest.to_str()?, url])
        .status()
        .ok()?;
    if status.success() && fs::metadata(&dest).map(|m| m.len() > 512).unwrap_or(false) {
        Some(fname)
    } else {
        let _ = fs::remove_file(&dest);
        None
    }
}

fn lrclib(endpoint: &str, params: &[(&str, &str)]) -> Option<Value> {
    let mut cmd = Command::new("curl");
    cmd.args(["-sG", "--max-time", "8", "-A", "itmp/0.2"]);
    for (key, value) in params {
        cmd.arg("--data-urlencode").arg(format!("{key}={value}"));
    }
    let out = cmd.arg(format!("https://lrclib.net/api/{endpoint}")).output().ok()?;
    serde_json::from_slice(&out.stdout).ok()
}

/// Words in a bracketed tag that mark an edit of the song, not a different song: the lyrics
/// of the original still apply to it.
const EDIT_TAGS: &[&str] = &[
    "slowed", "sped", "speed", "nightcore", "reverb", "bass boost", "8d", "mix", "version",
    "edit", "remaster", "official", "lyric", "audio", "hd", "hq", "visualizer", "clean",
    "explicit", "extended", "radio", "live",
];
/// The tags among those that change the song's speed (so its lyrics' timing too).
const SPEED_TAGS: &[&str] = &["slowed", "sped", "speed", "nightcore"];

/// The song's title without edit tags, and whether it is a speed-changed edit.
fn lyric_title(title: &str, artist: &str) -> (String, bool) {
    let cleaned = names::clean_title(title, artist);
    let (mut out, mut group, mut depth, mut speed) = (String::new(), String::new(), 0usize, false);
    let flush = |group: &mut String, out: &mut String, speed: &mut bool| {
        let low = group.to_lowercase();
        if EDIT_TAGS.iter().any(|t| low.contains(t)) {
            *speed |= SPEED_TAGS.iter().any(|t| low.contains(t));
        } else {
            out.push_str(group);
        }
        group.clear();
    };
    for c in cleaned.chars() {
        match c {
            '(' | '[' => {
                depth += 1;
                group.push(c);
            }
            ')' | ']' if depth > 0 => {
                group.push(c);
                depth -= 1;
                if depth == 0 {
                    flush(&mut group, &mut out, &mut speed);
                }
            }
            _ if depth > 0 => group.push(c),
            _ => out.push(c),
        }
    }
    if !group.is_empty() {
        flush(&mut group, &mut out, &mut speed);
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    (if out.is_empty() { cleaned } else { out }, speed)
}

/// Does this LRCLIB record look like the wanted song? Looser than an exact title match:
/// "Artist - Title HD Version" counts when the artist agrees.
fn record_is_song(item: &Value, want_title: &str, artist: &str) -> bool {
    let name = item.get("trackName").and_then(|v| v.as_str()).unwrap_or("");
    let by = item.get("artistName").and_then(|v| v.as_str()).unwrap_or("");
    let (have, _) = lyric_title(name, by);
    let (want, have_k) = (names::norm(want_title), names::norm(&have));
    if want.is_empty() || have_k.is_empty() {
        return false;
    }
    let title_ok = have_k == want || (want.len() >= 6 && have_k.contains(&want));
    let artist_ok = artist.trim().is_empty()
        || names::same_artist(by, artist)
        || names::norm(name).contains(&names::norm(artist.split(',').next().unwrap_or(artist)));
    title_ok && artist_ok
}

/// Multiplies every `[mm:ss.xx]` / `<mm:ss.xx>` stamp in an LRC by `k`.
fn rescale_lrc(lrc: &str, k: f64) -> String {
    let mut out = String::with_capacity(lrc.len());
    let mut rest = lrc;
    while let Some(i) = rest.find(['[', '<']) {
        out.push_str(&rest[..i]);
        let close = if rest.as_bytes()[i] == b'[' { ']' } else { '>' };
        let tail = &rest[i + 1..];
        match tail.find(close) {
            Some(j) => {
                let inner = &tail[..j];
                let stamp = inner.split_once(':').and_then(|(m, s)| {
                    Some(m.parse::<f64>().ok()? * 60.0 + s.parse::<f64>().ok()?)
                });
                match stamp {
                    Some(t) => {
                        let t = t * k;
                        let (open, close) = (&rest[i..i + 1], close);
                        out.push_str(&format!("{open}{:02}:{:05.2}{close}", (t / 60.0) as u64, t % 60.0));
                    }
                    None => out.push_str(&rest[i..i + 1 + j + 1]),
                }
                rest = &tail[j + 1..];
            }
            None => {
                out.push_str(&rest[i..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Turns plain lyrics into an LRC with estimated line times (spread over the song by
/// length). The audio check in `load_lrc` and the Whisper aligner then refine them.
fn plain_to_lrc(plain: &str, dur: f64) -> Option<String> {
    let mut lines: Vec<(String, bool)> = Vec::new(); // (text, starts a new stanza)
    let mut gap = false;
    for raw in plain.lines().map(str::trim) {
        let low = raw.to_lowercase();
        if raw.is_empty() {
            gap = true;
            continue;
        }
        let header = (raw.starts_with('[') && raw.ends_with(']'))
            || low.starts_with("producers:")
            || low.starts_with("writers:")
            || low.starts_with("paroles de");
        if header {
            gap = true;
            continue;
        }
        lines.push((raw.to_string(), std::mem::take(&mut gap)));
    }
    if lines.len() < 4 {
        return None;
    }
    let dur = if dur > 20.0 { dur } else { 180.0 };
    let (start, end) = ((dur * 0.06).max(4.0), dur * 0.94);
    let weight = |(text, gap): &(String, bool)| text.split_whitespace().count().max(2) as f64 + if *gap { 3.0 } else { 0.0 };
    let total: f64 = lines.iter().map(weight).sum();
    let mut t = start;
    let mut out = String::from("[re:itmp estimated line times]\n");
    for l in &lines {
        t += if l.1 { 0.0 } else { 0.0 };
        out.push_str(&format!("[{:02}:{:05.2}]{}\n", (t / 60.0) as u64, t % 60.0, l.0));
        t += (end - start) * weight(l) / total;
    }
    Some(out)
}

fn lyrics_ovh(title: &str, artist: &str) -> Option<String> {
    let enc = |s: &str| -> String {
        s.bytes()
            .map(|b| match b {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
                _ => format!("%{b:02X}"),
            })
            .collect()
    };
    let out = Command::new("curl")
        .args(["-sL", "--max-time", "8", "-A", "itmp/0.2"])
        .arg(format!("https://api.lyrics.ovh/v1/{}/{}", enc(artist), enc(title)))
        .output()
        .ok()?;
    let v: Value = serde_json::from_slice(&out.stdout).ok()?;
    let text = v.get("lyrics")?.as_str()?.trim().to_string();
    // Instrumental / empty / block-censored results are not worth showing.
    (text.lines().count() >= 4).then_some(text)
}

/// Finds lyrics online and saves them as `<stem>.lrc`: synced lyrics from LRCLIB when it
/// has the song (also for speed-changed edits, with the times rescaled), otherwise plain
/// lyrics (LRCLIB, then lyrics.ovh) with estimated line times.
pub fn fetch_synced_lrc(dir: &Path, stem: &str, title: &str, artist: &str, target_dur_sec: u64) -> bool {
    let lrc_path = dir.join(format!("{stem}.lrc"));
    if lrc_path.is_file() {
        return true;
    }
    let (q_title, speed_edit) = lyric_title(title, artist);
    let q_artist = crate::cache::clean_artist_name(artist);
    let first_artist = q_artist.split(',').next().unwrap_or("").trim().to_string();
    let free = format!("{first_artist} {q_title}");
    let dur = target_dur_sec as f64;
    let dur_s = target_dur_sec.to_string();

    // Exact lookup, then searches from precise to loose.
    let mut records: Vec<Value> = Vec::new();
    if !first_artist.is_empty() && target_dur_sec > 0 {
        let p: &[(&str, &str)] = &[("track_name", &q_title), ("artist_name", &first_artist), ("duration", &dur_s)];
        if let Some(v) = lrclib("get", p).filter(|v| v.get("trackName").is_some()) {
            records.push(v);
        }
    }
    let searches: [&[(&str, &str)]; 3] = [
        &[("track_name", &q_title), ("artist_name", &first_artist)],
        &[("q", &free)],
        &[("track_name", &q_title)],
    ];
    for params in searches {
        if let Some(Value::Array(found)) = lrclib("search", params) {
            records.extend(found);
        }
    }
    let usable: Vec<&Value> = records.iter().filter(|r| record_is_song(r, &q_title, &first_artist)).collect();
    let length = |r: &Value| r.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let gap = |r: &Value| if dur > 0.0 && length(r) > 0.0 { (dur - length(r)).abs() } else { 3.0 };
    let text = |r: &Value, key: &str| r.get(key).and_then(|v| v.as_str()).filter(|t| !t.trim().is_empty()).map(str::to_string);

    // 1. Synced lyrics. A speed-changed edit takes the original's lyrics, rescaled.
    let mut best: Option<(f64, String, f64)> = None; // (score, lrc, scale)
    for r in &usable {
        let Some(lrc) = text(r, "syncedLyrics") else { continue };
        let g = gap(r);
        let ratio = if dur > 0.0 && length(r) > 0.0 { dur / length(r) } else { 1.0 };
        let (score, scale) = if g <= 8.0 {
            (g, 1.0)
        } else if speed_edit && (0.6..=1.67).contains(&ratio) {
            (50.0 + (ratio - 1.0).abs(), ratio)
        } else if g <= 25.0 {
            (30.0 + g, 1.0)
        } else {
            continue;
        };
        if best.as_ref().map_or(true, |b| score < b.0) {
            best = Some((score, lrc, scale));
        }
    }
    if let Some((_, lrc, scale)) = best {
        let lrc = if (scale - 1.0).abs() > 0.005 { rescale_lrc(&lrc, scale) } else { lrc };
        return fs::write(lrc_path, lrc).is_ok();
    }

    // 2. Plain lyrics, with line times spread over the song.
    let plain = usable
        .iter()
        .filter(|r| speed_edit || gap(r) <= 40.0)
        .find_map(|r| text(r, "plainLyrics"))
        .or_else(|| lyrics_ovh(&q_title, &first_artist).filter(|_| !first_artist.is_empty()));
    let orig_len = usable.iter().map(|r| length(r)).find(|l| *l > 0.0).unwrap_or(0.0);
    let est_dur = if dur > 0.0 { dur } else { orig_len };
    match plain.and_then(|p| plain_to_lrc(&p, est_dur)) {
        Some(lrc) => fs::write(lrc_path, lrc).is_ok(),
        None => false,
    }
}

/// `fetch_synced_lrc` for playback: remembers a miss for three days so a song that has no
/// lyrics online isn't searched again every time it plays.
pub fn fetch_lyrics_auto(dir: &Path, stem: &str, title: &str, artist: &str, dur: u64) -> bool {
    let miss = dir.join(format!("{stem}.nolyrics"));
    let fresh = fs::metadata(&miss)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < std::time::Duration::from_secs(3 * 86_400));
    if fresh {
        return false;
    }
    if fetch_synced_lrc(dir, stem, title, artist, dur) {
        let _ = fs::remove_file(&miss);
        true
    } else {
        let _ = fs::write(&miss, "");
        false
    }
}

/// Higher is better; `None` means the track is not this song at all.
fn score_song_match(hit: &SearchResult, title: &str, artist: &str, dur: u64) -> Option<i64> {
    let want = names::title_key(title, artist);
    let (clean_hit_title, hit_artist) = hit.song_name();
    let have = names::title_key(&clean_hit_title, &hit_artist);
    let whole = names::norm(&hit.title);
    let mut score = if !want.is_empty()
        && (have == want || names::title_key(&hit.title, artist) == want)
    {
        100
    } else if !want.is_empty() && whole.contains(&want) {
        40
    } else {
        return None;
    };

    if !artist.trim().is_empty() {
        let first = names::norm(artist.split(',').next().unwrap_or(artist));
        if names::same_artist(&hit_artist, artist) || names::same_artist(&hit.channel, artist) {
            score += 45;
        } else if !first.is_empty() && whole.contains(&first) {
            score += 15;
        } else {
            score -= 45;
        }
    }

    let up_dur = hit.seconds();
    if dur > 0 && up_dur > 0 {
        let gap = dur.abs_diff(up_dur) as i64;
        score += match gap {
            0..=2 => 55,
            3..=5 => 35,
            6..=12 => 5,
            _ => -gap.min(90),
        };
    }

    let wanted = names::fold_str(&format!("{title} {artist}"));
    score -= unrequested_variant_penalty(hit, &wanted);

    if hit.official_audio {
        score += 25;
    }
    score += plays_bonus(hit.plays, 4.0);
    Some(score)
}

/// Picks the highest-quality official audio source matching `(title, artist, dur)`.
/// Searches YouTube Music Songs-only (official Art Tracks, never YouTube videos) first,
/// then falls back to SoundCloud audio if the track isn't on official streaming catalogs.
fn pick_best_audio_source(title: &str, artist: &str, dur: u64) -> Result<String, String> {
    let mut best: Option<(i64, String)> = None;
    let first_artist = artist.split(',').next().unwrap_or(artist).trim();
    let clean_t = names::clean_title(title, artist);
    let mut queries = vec![format!("{artist} {title}").trim().to_string()];
    let alt = format!("{first_artist} {clean_t}").trim().to_string();
    if !alt.is_empty() && alt != queries[0] {
        queries.push(alt);
    }

    for query in &queries {
        if let Ok(hits) = search_ytmusic_songs(query) {
            for (rank, hit) in hits.iter().enumerate() {
                let Some(score) = score_song_match(hit, title, artist, dur) else {
                    continue;
                };
                let score = score - rank as i64;
                if best.as_ref().map(|(b, _)| score > *b).unwrap_or(true) {
                    best = Some((score, hit.source_url()));
                }
            }
            if best.as_ref().map(|(s, _)| *s >= 170).unwrap_or(false) {
                break;
            }
        }
    }

    // Fallback to SoundCloud audio (still NO YouTube videos) for unreleased/underground tracks.
    if best.as_ref().map(|(s, _)| *s <= 40).unwrap_or(true) {
        if let Ok(hits) = search_soundcloud(&queries[0], 8) {
            for (rank, hit) in hits.iter().enumerate() {
                let Some(score) = score_song_match(hit, title, artist, dur) else {
                    continue;
                };
                let score = score - rank as i64;
                if best.as_ref().map(|(b, _)| score > *b).unwrap_or(true) {
                    best = Some((score, hit.source_url()));
                }
            }
        }
    }

    best.filter(|(s, _)| *s > 40)
        .map(|(_, url)| url)
        .ok_or_else(|| format!("no official audio source matches '{artist} - {title}'"))
}

fn format_quality_badge(raw: &str) -> String {
    let parts: Vec<&str> = raw.split('\t').collect();
    let raw_codec = parts.first().copied().unwrap_or("").trim();
    let codec = if raw_codec.is_empty() || raw_codec == "NA" || raw_codec == "none" {
        ""
    } else if raw_codec.starts_with("mp4a") {
        "aac"
    } else if raw_codec.starts_with("pcm") {
        "wav"
    } else {
        raw_codec.split('.').next().unwrap_or(raw_codec)
    };
    let abr = parts
        .get(1)
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| *v > 0.0)
        .map(|v| format!("{}k", v.round() as u64));
    match (codec.is_empty(), abr) {
        (false, Some(b)) => format!(" [{codec} {b}]"),
        (false, None) => format!(" [{codec}]"),
        (true, Some(b)) => format!(" [{b}]"),
        (true, None) => String::new(),
    }
}

pub fn download_and_cache_track(
    dir: &Path,
    yt_url_or_search: &str,
    title: &str,
    artist: &str,
    album: &str,
    cover_url: Option<&str>,
    duration_sec: u64,
    playlist_name: Option<&str>,
    max_bytes: u64,
) -> Result<(String, String), String> {
    let video_id = yt_url_or_search
        .split_once("watch?v=")
        .map(|(_, rest)| rest.split('&').next().unwrap_or(rest).to_string())
        .filter(|s| !s.is_empty());
    let lib = load_and_sync_library(dir);
    if let Some(have) = find_cached_track(&lib, title, artist, duration_sec, video_id.as_deref()) {
        if let Some(pl) = playlist_name {
            edit_library(dir, |lib| add_track_to_playlist(lib, pl, &have));
        }
        return Ok((have, format!("'{title}' is already downloaded")));
    }

    let source = if yt_url_or_search.starts_with("ytsearch")
        || yt_url_or_search.starts_with("audiosearch")
    {
        pick_best_audio_source(title, artist, duration_sec)?
    } else {
        yt_url_or_search.to_string()
    };
    let slug_src = if artist.is_empty() {
        title.to_string()
    } else {
        format!("{artist}-{title}")
    };
    // The source id keeps two songs with look-alike names from sharing files.
    let slug = sanitize_slug(&slug_src);
    let template = dir.join(format!("{slug}-%(id)s.%(ext)s"));

    let out = Command::new("yt-dlp")
        .args([
            "-q",
            "--no-warnings",
            "--no-playlist",
            "-f",
            BEST_AUDIO_FORMAT,
            "-S",
            BEST_AUDIO_SORT,
            "--print",
            "after_move:filepath",
            "--print",
            "thumbnail",
            "--print",
            "duration",
            "--print",
            "ID=%(id)s",
            "--print",
            "QUALITY=%(acodec)s\t%(abr)s\t%(asr)s",
            "-o",
            template.to_str().unwrap_or("track-%(id)s.%(ext)s"),
            &source,
        ])
        .output()
        .map_err(|e| format!("failed to run yt-dlp: {e}"))?;

    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }

    let stdout_str = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = stdout_str
        .lines()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    let saved_path = lines
        .iter()
        .rev()
        .find(|l| Path::new(l).is_file())
        .copied()
        .unwrap_or("");
    let yt_thumb = lines
        .iter()
        .find(|l| l.starts_with("http://") || l.starts_with("https://"))
        .copied();
    let yt_dur = lines
        .iter()
        .find_map(|l| l.parse::<f64>().ok())
        .map(|d| d as u64)
        .unwrap_or(duration_sec);
    let source_id = lines
        .iter()
        .find_map(|l| l.strip_prefix("ID="))
        .map(str::to_string);
    let quality_badge = lines
        .iter()
        .find_map(|l| l.strip_prefix("QUALITY="))
        .map(format_quality_badge)
        .unwrap_or_default();

    let fname = Path::new(saved_path)
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_string())
        .ok_or("yt-dlp did not produce an audio file")?;
    let stem = Path::new(&fname)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&slug);

    // Prefer high-res Spotify/catalog album art if provided, else extractor thumbnail.
    let saved_cover = cover_url
        .filter(|u| !u.trim().is_empty())
        .and_then(|u| download_cover_image(dir, stem, u))
        .or_else(|| yt_thumb.and_then(|u| download_cover_image(dir, stem, u)));

    let got_lrc = fetch_synced_lrc(dir, stem, title, artist, yt_dur);

    let (_, (evicted, freed)) = edit_library(dir, |lib| {
        if let Some(e) = lib.entries.get_mut(&fname) {
            e.title = title.to_string();
            e.artist = artist.to_string();
            e.album = album.to_string();
            if saved_cover.is_some() {
                e.cover = saved_cover;
            }
            if yt_dur > 0 {
                e.duration_sec = yt_dur;
            }
            e.source_id = source_id;
            e.last_used = now_ts();
        }
        if let Some(pl) = playlist_name {
            add_track_to_playlist(lib, pl, &fname);
        }
        prune_lru(dir, lib, max_bytes)
    });

    let msg = format!(
        "Downloaded '{}'{}{}{}",
        title,
        quality_badge,
        if got_lrc { " with lyrics" } else { "" },
        if evicted > 0 {
            format!(" (evicted {} old, -{:.1} MB)", evicted, freed as f64 / 1_048_576.0)
        } else {
            String::new()
        }
    );
    Ok((fname, msg))
}

fn parse_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_quotes = true;
        } else if c == ',' {
            fields.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    fields.push(cur);
    fields
}

/// Parses Exportify `.csv` or Spotify Account Privacy `.json` (`YourLibrary.json` / `Playlist*.json`)
/// so Free Spotify users can import Liked Songs & private playlists without Spotify Premium.
pub fn parse_spotify_export_file(path: &Path) -> Option<SpotifyImportBundle> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())?;
    let raw = fs::read_to_string(path).ok()?;
    let col_name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.replace('_', " ").replace('-', " "))
        .unwrap_or_else(|| "Spotify Export".to_string());

    if ext == "csv" {
        let mut lines = raw.lines().filter(|l| !l.trim().is_empty());
        let header: Vec<String> = parse_csv_line(lines.next()?)
            .into_iter()
            .map(|h| h.trim().trim_start_matches('\u{feff}').to_ascii_lowercase())
            .collect();
        let idx_title = header.iter().position(|h| h == "track name" || h == "title" || h == "name")?;
        let idx_artist = header
            .iter()
            .position(|h| h == "artist name(s)" || h == "artist name" || h == "artist" || h == "artists");
        let idx_album = header.iter().position(|h| h == "album name" || h == "album");
        let idx_dur = header.iter().position(|h| h.contains("duration"));

        let mut tracks = Vec::new();
        for line in lines {
            let cols = parse_csv_line(line);
            let title = cols.get(idx_title).map(|s| s.trim()).unwrap_or("");
            if title.is_empty() {
                continue;
            }
            let artist = idx_artist
                .and_then(|i| cols.get(i))
                .map(|s| s.trim().replace(';', ", "))
                .unwrap_or_default();
            let album = idx_album
                .and_then(|i| cols.get(i))
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            let duration_sec = idx_dur
                .and_then(|i| cols.get(i))
                .and_then(|s| s.trim().parse::<u64>().ok())
                .map(|v| if v > 10_000 { v / 1000 } else { v })
                .unwrap_or(0);
            tracks.push(SpotifyTrackSpec {
                title: title.to_string(),
                artist,
                album,
                duration_sec,
                cover_url: None,
            });
        }
        if tracks.is_empty() {
            return None;
        }
        return Some(SpotifyImportBundle {
            kind: "playlist".into(),
            collection_name: col_name,
            cover_url: None,
            tracks,
        });
    }

    if ext == "json" {
        let val: Value = serde_json::from_str(&raw).ok()?;
        let mut tracks = Vec::new();
        let mut name = col_name;
        if let Some(arr) = val.get("tracks").and_then(|v| v.as_array()) {
            // Spotify YourLibrary.json
            name = "Spotify Liked Songs".into();
            for item in arr {
                if let Some(t) = item.get("track").and_then(|v| v.as_str()) {
                    tracks.push(SpotifyTrackSpec {
                        title: t.to_string(),
                        artist: item.get("artist").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        album: item.get("album").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        duration_sec: 0,
                        cover_url: None,
                    });
                }
            }
        } else if let Some(pls) = val.get("playlists").and_then(|v| v.as_array()) {
            // Spotify Playlist1.json
            if let Some(first) = pls.first() {
                if let Some(n) = first.get("name").and_then(|v| v.as_str()) {
                    name = n.to_string();
                }
                if let Some(items) = first.get("items").and_then(|v| v.as_array()) {
                    for it in items {
                        if let Some(tr) = it.get("track") {
                            if let Some(t) = tr.get("trackName").and_then(|v| v.as_str()) {
                                tracks.push(SpotifyTrackSpec {
                                    title: t.to_string(),
                                    artist: tr.get("artistName").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                    album: tr.get("albumName").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                    duration_sec: 0,
                                    cover_url: None,
                                });
                            }
                        }
                    }
                }
            }
        }
        if !tracks.is_empty() {
            return Some(SpotifyImportBundle {
                kind: "playlist".into(),
                collection_name: name,
                cover_url: None,
                tracks,
            });
        }
    }
    None
}

pub fn expand_local_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        home_dir().join(rest)
    } else if trimmed == "~" {
        home_dir()
    } else {
        PathBuf::from(trimmed)
    }
}

pub fn import_local_music(dir: &Path, raw_path: &str, max_bytes: u64) -> Result<String, String> {
    let src = expand_local_path(raw_path);
    if !src.exists() {
        return Err(format!("Path does not exist: {}", src.display()));
    }
    let mut files = Vec::new();
    let mut pl_name: Option<String> = None;

    if src.is_file() {
        if is_audio_file(&src)
            || src
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("wav"))
                .unwrap_or(false)
        {
            files.push(src.clone());
        } else {
            return Err("Unsupported audio format".into());
        }
    } else if src.is_dir() {
        pl_name = src
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_string());
        if let Ok(rd) = fs::read_dir(&src) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_file()
                    && (is_audio_file(&p)
                        || p.extension()
                            .and_then(|e| e.to_str())
                            .map(|e| e.eq_ignore_ascii_case("wav"))
                            .unwrap_or(false))
                {
                    files.push(p);
                }
            }
        }
        files.sort();
    }

    if files.is_empty() {
        return Err("No audio files found at that path".into());
    }

    let mut copied = Vec::new();
    for f in &files {
        let ext = f
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("mp3")
            .to_ascii_lowercase();
        let raw_stem = f.file_stem().and_then(|s| s.to_str()).unwrap_or("track");
        let slug = sanitize_slug(raw_stem);
        let dest_name = format!("{slug}.{ext}");
        if fs::copy(f, dir.join(&dest_name)).is_ok() {
            // Copy sibling .lrc or cover art if present, else look lyrics up
            let sib_lrc = f.with_extension("lrc");
            if sib_lrc.is_file() {
                let _ = fs::copy(&sib_lrc, dir.join(format!("{slug}.lrc")));
            } else {
                let title = pretty_title_from_filename(raw_stem);
                let _ = fetch_synced_lrc(dir, &slug, &title, "", 0);
            }
            for cext in ["jpg", "jpeg", "png", "webp"] {
                let sib_cov = f.with_extension(cext);
                if sib_cov.is_file() {
                    let _ = fs::copy(&sib_cov, dir.join(format!("{slug}.{cext}")));
                    break;
                }
            }
            copied.push(dest_name);
        }
    }
    let imported = copied.len();
    let (_, (evicted, freed)) = edit_library(dir, |lib| {
        if let Some(pl) = &pl_name {
            for name in &copied {
                if lib.entries.contains_key(name) {
                    add_track_to_playlist(lib, pl, name);
                }
            }
        }
        prune_lru(dir, lib, max_bytes)
    });

    let mut msg = format!("Imported {imported} local track(s)");
    if let Some(pl) = pl_name {
        msg.push_str(&format!(" into playlist '{pl}'"));
    }
    if evicted > 0 {
        msg.push_str(&format!(
            " (evicted {evicted} old, -{:.1} MB)",
            freed as f64 / 1_048_576.0
        ));
    }
    Ok(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyric_title_drops_edit_tags_and_flags_speed_edits() {
        assert_eq!(lyric_title("rollin (slowed + reverb + bass boosted)", "yeat"), ("rollin".into(), true));
        assert_eq!(lyric_title("Caramelldansen (Speedy Mixes)", "Caramella Girls"), ("Caramelldansen".into(), true));
        assert_eq!(lyric_title("Song (Remix)", "A"), ("Song".into(), false));
    }

    #[test]
    #[ignore = "network"]
    fn live_lookup_for_variant_titles() {
        let dir = std::env::temp_dir().join("itmp-lyric-live");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (stem, title, artist, dur) in [
            ("a", "rollin (slowed + reverb + bass boosted)", "yeat", 257),
            ("b", "Caramelldansen (Speedy Mixes)", "Caramella Girls", 175),
            ("c", "Endless Fashion [OG] (No Nicki Minaj feature)", "VIDDI", 205),
        ] {
            let ok = fetch_synced_lrc(&dir, stem, title, artist, dur);
            let head = fs::read_to_string(dir.join(format!("{stem}.lrc"))).unwrap_or_default();
            eprintln!("{title}: {ok}\n{}", head.lines().take(4).collect::<Vec<_>>().join("\n"));
        }
    }

    #[test]
    fn rescales_lrc_stamps() {
        let out = rescale_lrc("[00:10.00]hello <00:10.50>world\n[ar:x]\n[01:00.00]end", 1.5);
        assert_eq!(out, "[00:15.00]hello <00:15.75>world\n[ar:x]\n[01:30.00]end");
    }

    #[test]
    fn plain_lyrics_become_evenly_spread_lrc() {
        let plain = "Producers: x\n[Verse]\nline one here\nline two here\n\nline three here\nline four here";
        let lrc = plain_to_lrc(plain, 200.0).unwrap();
        let stamps: Vec<&str> = lrc.lines().filter(|l| l.starts_with("[0")).collect();
        assert_eq!(stamps.len(), 4);
        assert!(stamps[0].starts_with("[00:12."), "{lrc}");
        assert!(plain_to_lrc("only\ntwo", 200.0).is_none());
    }
    use serde_json::json;

    fn make_song(
        id: &str,
        title: &str,
        artist: &str,
        album: &str,
        duration: &str,
        plays: u64,
        official_audio: bool,
    ) -> SearchResult {
        SearchResult {
            id: id.into(),
            duration: duration.into(),
            uploader: artist.into(),
            channel: artist.into(),
            title: title.into(),
            thumbnail: String::new(),
            album: album.into(),
            url: format!("https://music.youtube.com/watch?v={id}"),
            plays,
            official_audio,
        }
    }

    #[test]
    fn rejects_youtube_videos_and_parses_official_atv() {
        let make_renderer = |mvt: &str| {
            json!({
                "playlistItemData": { "videoId": "k4V8E5VOMzQ" },
                "overlay": {
                    "musicItemThumbnailOverlayRenderer": {
                        "content": {
                            "musicPlayButtonRenderer": {
                                "playNavigationEndpoint": {
                                    "watchEndpoint": {
                                        "videoId": "k4V8E5VOMzQ",
                                        "watchEndpointMusicSupportedConfigs": {
                                            "watchEndpointMusicConfig": {
                                                "musicVideoType": mvt
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
                "thumbnail": {
                    "musicThumbnailRenderer": {
                        "thumbnail": {
                            "thumbnails": [
                                { "url": "https://yt3.googleusercontent.com/abc=w120-h120-l90-rj" }
                            ]
                        }
                    }
                },
                "flexColumns": [
                    {
                        "musicResponsiveListItemFlexColumnRenderer": {
                            "text": { "runs": [{ "text": "Flawlëss (feat. Lil Uzi Vert)" }] }
                        }
                    },
                    {
                        "musicResponsiveListItemFlexColumnRenderer": {
                            "text": {
                                "runs": [
                                    {
                                        "text": "Yeat",
                                        "navigationEndpoint": {
                                            "browseEndpoint": {
                                                "browseEndpointContextSupportedConfigs": {
                                                    "browseEndpointContextMusicConfig": {
                                                        "pageType": "MUSIC_PAGE_TYPE_ARTIST"
                                                    }
                                                }
                                            }
                                        }
                                    },
                                    { "text": " • " },
                                    {
                                        "text": "Lyfë",
                                        "navigationEndpoint": {
                                            "browseEndpoint": {
                                                "browseEndpointContextSupportedConfigs": {
                                                    "browseEndpointContextMusicConfig": {
                                                        "pageType": "MUSIC_PAGE_TYPE_ALBUM"
                                                    }
                                                }
                                            }
                                        }
                                    },
                                    { "text": " • " },
                                    { "text": "2:57" }
                                ]
                            }
                        }
                    },
                    {
                        "musicResponsiveListItemFlexColumnRenderer": {
                            "text": { "runs": [{ "text": "60M plays" }] }
                        }
                    }
                ]
            })
        };

        assert!(parse_ytm_song_item(&make_renderer("MUSIC_VIDEO_TYPE_OMV")).is_none());
        assert!(parse_ytm_song_item(&make_renderer("MUSIC_VIDEO_TYPE_UGC")).is_none());

        let parsed = parse_ytm_song_item(&make_renderer("MUSIC_VIDEO_TYPE_ATV")).unwrap();
        assert_eq!(parsed.id, "k4V8E5VOMzQ");
        assert_eq!(parsed.title, "Flawlëss (feat. Lil Uzi Vert)");
        assert_eq!(parsed.uploader, "Yeat");
        assert_eq!(parsed.album, "Lyfë");
        assert_eq!(parsed.duration, "2:57");
        assert_eq!(parsed.plays, 60_000_000);
        assert!(parsed.official_audio);
        assert_eq!(parsed.url, "https://music.youtube.com/watch?v=k4V8E5VOMzQ");
        assert_eq!(
            parsed.thumbnail,
            "https://yt3.googleusercontent.com/abc=w544-h544-l90-rj"
        );
    }

    #[test]
    fn ranks_canonical_studio_master_above_karaoke_and_slowed() {
        let items = vec![
            (0, make_song("k1", "Bohemian Rhapsody (Karaoke)", "Hit Karaoke", "Karaoke Hits", "5:55", 200, true)),
            (1, make_song("s1", "Bohemian Rhapsody (Slowed + Reverb)", "Queen", "Single", "6:30", 50_000, true)),
            (2, make_song("q1", "Bohemian Rhapsody", "Queen", "A Night At The Opera", "5:55", 1_500_000_000, true)),
            (3, make_song("q2", "Bohemian Rhapsody", "Queen", "Greatest Hits", "5:55", 200_000_000, true)),
        ];
        let ranked = rank_and_dedupe_songs("queen bohemian rhapsody", items);
        assert_eq!(ranked[0].id, "q1");
        // Karaoke junk is filtered out when real songs exist, and duplicate q2 is collapsed.
        assert!(!ranked.iter().any(|r| r.id == "k1"));
        assert!(!ranked.iter().any(|r| r.id == "q2"));
    }

    #[test]
    fn exact_artist_soundcloud_track_beats_wrong_artist_ytm_track() {
        let mut sc = make_song(
            "1096778647",
            "Wat ü want (prod. Benjicold)",
            "Yeat",
            "",
            "3:00",
            0,
            false,
        );
        sc.url = "https://soundcloud.com/lilyeat/wat-u-want-prod-benjicold".into();
        let items = vec![
            (0, make_song("2eDyGh22CO8", "Wat U Want (feat. Fatt Smaxk)", "Fatt Macc", "Just Call Me Trap", "2:50", 1_000_000, true)),
            (0, sc),
        ];
        let ranked = rank_and_dedupe_songs("yeat wat u want", items);
        assert_eq!(ranked[0].id, "1096778647");
        assert_eq!(ranked[0].source_label(), Some("SoundCloud"));
    }

    #[test]
    fn respects_explicit_slowed_request() {
        let items = vec![
            (0, make_song("a1", "Wat U Want 2", "mikeeysmind", "Wat U Want 2", "2:36", 2_000_000, true)),
            (1, make_song("a2", "Wat U Want 2 (Slowed + Reverb)", "mikeeysmind", "Wat U Want 2", "2:58", 3_000_000, true)),
        ];
        let ranked = rank_and_dedupe_songs("wat u want slowed", items);
        assert_eq!(ranked[0].id, "a2");
    }

    #[test]
    fn detects_missing_artist_so_soundcloud_can_supplement() {
        let weak = vec![make_song(
            "jtgygN-VIYw",
            "Wat U Want 2",
            "mikeeysmind & prodbysky",
            "Wat U Want 2",
            "2:36",
            2_100_000,
            true,
        )];
        assert!(!has_strong_match("yeat wat u want", &weak));

        let strong = vec![make_song(
            "k4V8E5VOMzQ",
            "Flawlëss (feat. Lil Uzi Vert)",
            "Yeat",
            "Lyfë",
            "2:57",
            60_000_000,
            true,
        )];
        assert!(has_strong_match("yeat flawless", &strong));

        let typo = vec![make_song(
            "uxTdTaNIUxo",
            "Avril 14th",
            "Aphex Twin",
            "Drukqs",
            "2:06",
            8_800_000,
            true,
        )];
        assert!(has_strong_match("aphex twin avri1 14th", &typo));
    }

    #[test]
    fn formats_quality_badges_and_play_counts() {
        assert_eq!(format_quality_badge("opus\t134.492\t48000"), " [opus 134k]");
        assert_eq!(format_quality_badge("mp4a.40.2\t160\tNA"), " [aac 160k]");
        assert_eq!(format_quality_badge("flac\tNA\t44100"), " [flac]");
        assert_eq!(format_quality_badge("pcm_s24le\t1411.2\t44100"), " [wav 1411k]");
        assert_eq!(parse_play_count("1.3B plays"), 1_300_000_000);
        assert_eq!(parse_play_count("60M plays"), 60_000_000);
        assert_eq!(parse_play_count("898K plays"), 898_000);
        assert_eq!(parse_play_count("674 plays"), 674);
    }
}
