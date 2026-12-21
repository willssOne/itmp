use crate::{
    cache::{
        add_track_to_playlist, edit_library, find_cached_track, home_dir, is_audio_file,
        load_and_sync_library, now_ts, pretty_title_from_filename, prune_lru, sanitize_slug,
    },
    jobs, names,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::Stdio,
    thread,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// Catalog popularity (Deezer rank, 0..~1,000,000) when the row came from the music catalog.
    #[serde(default)]
    pub rank: u64,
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

    /// A catalog-only row (`dz:<id>`): metadata without a known upload yet. Playing or saving it
    /// lets the downloader pick the best official audio (`audiosearch:`).
    pub fn is_catalog(&self) -> bool {
        self.id.starts_with("dz:")
    }

    /// The upload id to remember in the library, if this row points at a concrete upload.
    pub fn source_id(&self) -> Option<&str> {
        (!self.is_catalog() && !self.id.is_empty()).then_some(self.id.as_str())
    }

    /// Direct audio-source URL for downloading this track.
    pub fn source_url(&self) -> String {
        if self.is_catalog() && self.url.trim().is_empty() {
            "audiosearch:".to_string()
        } else if !self.url.trim().is_empty() {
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

pub(crate) fn has_word_phrase(folded_text: &str, phrase: &str) -> bool {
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

pub(crate) fn is_duration_token(s: &str) -> bool {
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

pub(crate) fn parse_play_count(text: &str) -> u64 {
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

pub(crate) fn upgrade_ytm_thumb(url: &str) -> String {
    if let Some(eq_pos) = url.rfind("=w") {
        let tail = &url[eq_pos..];
        if tail.contains("-h") {
            return format!("{}=w544-h544-l90-rj", &url[..eq_pos]);
        }
    }
    url.to_string()
}

/// SoundCloud's flat search lists artwork only in `thumbnails`, largest ("original") last.
/// Originals can be multi-megabyte PNGs; the 500px JPEG is plenty for a row or card.
fn shrink_soundcloud_art(url: &str) -> String {
    if url.contains(".sndcdn.com/") {
        if let Some(pos) = url.rfind("-original.") {
            return format!("{}-t500x500.jpg", &url[..pos]);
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
        rank: 0,
    })
}

/// Searches YouTube Music's Songs-only catalog (official Art Tracks only, strictly NO YouTube videos).
fn search_ytmusic_songs(query: &str) -> Result<Vec<SearchResult>, String> {
    ytm_page(query, None).map(|p| p.0)
}

fn continuation(value: &Value) -> Option<&str> {
    match value {
        Value::Object(map) => map.get("nextContinuationData")
            .and_then(|v| v.get("continuation")).and_then(Value::as_str)
            .or_else(|| map.get("continuationCommand")?.get("token")?.as_str())
            .or_else(|| map.values().find_map(continuation)),
        Value::Array(values) => values.iter().find_map(continuation),
        _ => None,
    }
}

pub(crate) fn ytm_page(query: &str, token: Option<&str>) -> Result<(Vec<SearchResult>, Option<String>), String> {
    let q = query.trim();
    let mut body = serde_json::json!({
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
    });
    let mut url = YTM_SEARCH_URL.to_owned();
    if let Some(token) = token {
        body = serde_json::json!({"context": body["context"], "continuation": token});
        let escaped = crate::artist::url_encode_query(token);
        url.push_str(&format!("&ctoken={escaped}&continuation={escaped}"));
    }
    let body = body.to_string();

    let out = crate::proc::cmd("curl")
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
            &url,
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
    let next = continuation(&doc).filter(|v| !v.is_empty() && Some(*v) != token);
    Ok((results, next.map(str::to_owned)))
}

fn parse_flat_ytdlp_lines(stdout: &str, default_yt_thumb: bool) -> Vec<SearchResult> {
    let mut results = Vec::new();
    for line in stdout.lines() {
        let parts: Vec<&str> = line.splitn(6, '\t').collect();
        // Channels and playlists come back without a duration; they can't be played.
        if parts.len() >= 4 && parts[1].trim() != "NA" {
            let id = parts[0].trim().to_string();
            if id.is_empty() || id == "NA" { continue; }
            let raw_url = parts
                .get(5)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty() && *s != "NA")
                .map(str::to_string)
                .unwrap_or_default();
            if !default_yt_thumb && raw_url.is_empty() { continue; }
            let thumb = parts
                .get(4)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty() && *s != "NA")
                .map(shrink_soundcloud_art)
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
                rank: 0,
            });
        }
    }
    results
}

/// Searches SoundCloud (audio-only platform) for unreleased / underground / indie tracks not on streaming.
pub(crate) fn search_soundcloud(query: &str, limit: usize) -> Result<Vec<SearchResult>, String> {
    soundcloud_page(query, 0, limit)
}

pub(crate) fn soundcloud_page(query: &str, offset: usize, limit: usize) -> Result<Vec<SearchResult>, String> {
    let target = format!("scsearch{}:{}", offset + limit, query.trim());
    let out = crate::proc::cmd("yt-dlp")
        .args([
            "--flat-playlist",
            "--skip-download",
            "--no-warnings",
            "--print",
            "%(id)s\t%(duration_string)s\t%(uploader)s\t%(title)s\t%(thumbnail,thumbnails.-1.url)s\t%(webpage_url)s",
            "--playlist-start", &(offset + 1).to_string(),
            "--socket-timeout", "10",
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
pub(crate) fn extract_url_tracks(url: &str) -> Result<Vec<SearchResult>, String> {
    let out = crate::proc::cmd("yt-dlp")
        .args([
            // A song URL may contain a playlist context. Standalone playlist URLs still expand.
            "--no-playlist",
            "--flat-playlist",
            "--skip-download",
            "--no-warnings",
            "--print",
            "%(id)s\t%(duration_string)s\t%(uploader)s\t%(title)s\t%(thumbnail,thumbnails.-1.url)s\t%(webpage_url)s",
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

pub(crate) fn edit_distance_le_one(a: &str, b: &str) -> bool {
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

pub(crate) fn folded_words(s: &str) -> Vec<String> {
    names::fold_str(s)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

pub(crate) fn query_token_matches(token: &str, candidate_words: &[String], candidate_norm: &str) -> bool {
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

pub(crate) fn unrequested_variant_penalty(item: &SearchResult, wanted_folded: &str) -> i64 {
    let combined = names::fold_str(&format!("{} {} {}", item.title, item.uploader, item.album));
    let mut penalty = 0i64;
    for bad in DEGRADED_VARIANTS {
        if has_word_phrase(&combined, bad) && !has_word_phrase(wanted_folded, bad) {
            penalty += 65;
        }
    }
    penalty
}

pub(crate) fn is_unrequested_junk(item: &SearchResult, wanted_folded: &str) -> bool {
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

pub(crate) fn has_strong_match(query: &str, results: &[SearchResult]) -> bool {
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
        // Album credits can mention the original performer of a cover.
        let combined = format!("{title} {artist}");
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

pub(crate) fn score_search_candidate(item: &SearchResult, source_rank: usize, query: &str) -> i64 {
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

    // A cover album may name the original artist. Prefer actual performer credits.
    let query_key = names::norm(query);
    if !artist.is_empty() && !title.is_empty()
        && (query_key == names::norm(&format!("{title} {artist}"))
            || query_key == names::norm(&format!("{artist} {title}")))
    {
        score += 150;
    }
    if query_key == names::norm(&title) {
        score += 100;
    }
    if !q_tokens.is_empty() && q_tokens.iter().all(|word| title_words.contains(word) || artist_words.contains(word)) {
        score += 55;
    }
    if item.source_label() == Some("SoundCloud") && matches!(item.seconds(), 29..=31 | 89..=91) {
        score -= 95;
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

pub(crate) fn rank_and_dedupe_songs(query: &str, items: Vec<(usize, SearchResult)>) -> Vec<SearchResult> {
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
            if !item.id.is_empty() && existing.id == item.id {
                return true;
            }
            let (et, ea) = existing.song_name();
            item.source_label() == existing.source_label()
                && !key.is_empty()
                && names::title_key(&et, &ea) == key
                && names::same_lead(&ea, &artist)
                && existing.seconds() > 0 && dur > 0
                && crate::cache::duration_matches(existing.seconds(), dur)
        });
        if !dup { out.push(item); }
    }
    out
}

/// Searches songs the way the app's search page does (see `crate::search`): catalog relevance
/// first, playable official audio, SoundCloud only when nothing official matches.
pub fn search_songs(query: &str) -> Result<Vec<SearchResult>, String> {
    crate::search::search(query).map(|page| page.songs)
}

/// Where the next page of each song source starts.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SongCursor {
    pub(crate) youtube: Option<String>,
    pub(crate) soundcloud: Option<usize>,
    /// Next `index` into the Deezer catalog search.
    #[serde(default)]
    pub(crate) deezer: Option<usize>,
}

pub type SongPage = (Vec<SearchResult>, SongCursor);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SongFilter {
    #[default]
    All, Studio, Live, Remix, YouTube, SoundCloud,
}

impl SongFilter {
    pub fn matches(self, song: &SearchResult) -> bool {
        let version = names::fold_str(&format!("{} {}", song.title, song.album));
        match self {
            Self::All => true,
            Self::YouTube => !song.is_catalog() && song.source_label().is_none(),
            Self::SoundCloud => song.source_label() == Some("SoundCloud"),
            Self::Live => has_word_phrase(&version, "live"),
            Self::Remix => ["remix", "mix", "rework", "edit"].iter().any(|w| has_word_phrase(&version, w)),
            Self::Studio => !DEGRADED_VARIANTS.iter().any(|w| has_word_phrase(&version, w))
                && !Self::Remix.matches(song)
                && !(song.source_label() == Some("SoundCloud") && matches!(song.seconds(), 29..=31 | 89..=91)),
        }
    }

    pub fn can_fetch(self, cursor: &SongCursor) -> bool {
        (self != Self::SoundCloud && (cursor.youtube.is_some() || (self != Self::YouTube && cursor.deezer.is_some())))
            || (self != Self::YouTube && cursor.soundcloud.is_some())
    }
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
    let mut api_err: Option<String> = None;
    if sess.is_logged_in() {
        match crate::spotify::fetch_url_authenticated(&mut sess, &kind, &id) {
            Ok(bundle) if !bundle.tracks.is_empty() => return Ok(bundle),
            Ok(_) => {}
            Err(e) => api_err = Some(e),
        }
    }
    // Spotify (2025+) only answers Web API calls for developer apps whose owner has Premium.
    let premium_note = api_err
        .as_deref()
        .filter(|e| e.to_lowercase().contains("premium"))
        .map(|_| " Your Spotify login can't help: Spotify now blocks the Web API unless the developer app's owner has Premium.")
        .unwrap_or("");
    let embed_url = format!("https://open.spotify.com/embed/{kind}/{id}");
    let out = crate::proc::cmd("curl")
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
    if html.contains("\"status\":404") || html.contains("Page not found") {
        return Err(format!(
            "Spotify says this {kind} is private or doesn't exist. Make it public in Spotify (… → Make public), \
             or export it as CSV with exportify.app and import the .csv file.{premium_note}"
        ));
    }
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
                // A playlist's picture isn't the song's.
                cover_url: cover_url.clone().filter(|_| kind == "album"),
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
    let status = crate::proc::cmd("curl")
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
    let mut cmd = crate::proc::cmd("curl");
    cmd.args(["-sG", "--max-time", "8", "-A", "pear-music/0.5"]);
    for (key, value) in params {
        cmd.arg("--data-urlencode").arg(format!("{key}={value}"));
    }
    let out = cmd.arg(format!("https://lrclib.net/api/{endpoint}")).output().ok()?;
    serde_json::from_slice(&out.stdout).ok()
}

/// Title with every bracketed group removed ("Endless Fashion [OG] (No … feature)" -> "Endless Fashion").
fn bare_title(title: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    for c in title.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let lower = out.to_lowercase();
    let mut end = out.len();
    for marker in [" feat. ", " feat ", " ft. ", " ft ", " - slowed", " - sped", " (slowed"] {
        if let Some(i) = lower.find(marker) {
            end = end.min(i);
        }
    }
    out[..end].split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Slowed / sped-up edits: lyrics from the original can be rescaled to the edit's length.
fn is_speed_edit(title: &str) -> bool {
    let t = names::fold_str(title);
    ["slowed", "sped up", "speed up", "nightcore", "reverb"].iter().any(|k| t.contains(k))
}

/// How well a lyric record matches (lower is better); `None` if it is another song.
/// Returns (penalty, record duration).
fn lyric_match_score(name: &str, by: &str, length: u64, title: &str, artist: &str, dur: u64) -> Option<(u64, u64)> {
    let exact = names::title_key(name, by) == names::title_key(title, artist);
    let bare = !exact && {
        let (a, b) = (names::norm(&bare_title(name)), names::norm(&bare_title(title)));
        !a.is_empty() && a == b
    };
    if !exact && !bare {
        return None;
    }
    if !artist.trim().is_empty() && !by.trim().is_empty() && !names::same_artist(by, artist) {
        return None;
    }
    let gap = if dur > 0 && length > 0 { dur.abs_diff(length) } else { 3 };
    let limit = if is_speed_edit(title) { 90 } else if exact { 8 } else { 4 };
    (gap <= limit).then_some((gap + if exact { 0 } else { 2 }, length))
}

/// Synced lyrics from an LRCLIB record, only if it really is this song.
fn lyrics_if_match(item: &Value, title: &str, artist: &str, dur: u64) -> Option<(u64, u64, String)> {
    let text = item.get("syncedLyrics")?.as_str()?;
    if text.trim().is_empty() {
        return None;
    }
    let name = item.get("trackName").and_then(|v| v.as_str())?;
    let by = item.get("artistName").and_then(|v| v.as_str()).unwrap_or("");
    let length = item.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0).round() as u64;
    let (score, len) = lyric_match_score(name, by, length, title, artist, dur)?;
    Some((score, len, text.to_string()))
}

/// NetEase Cloud Music: a big public catalogue with synced LRC for a lot of rap / non-English
/// music LRCLIB lacks. No account needed.
fn netease_lyrics(title: &str, artist: &str, dur: u64) -> Option<(u64, u64, String)> {
    let first_artist = artist.split(',').next().unwrap_or(artist).trim();
    let mut best: Option<(u64, u64, String)> = None;
    for q in [format!("{first_artist} {}", bare_title(title)), format!("{first_artist} {}", names::fold_str(&bare_title(title)))] {
        let out = crate::proc::cmd("curl")
            .args(["-sG", "--max-time", "8", "-A", "Mozilla/5.0"])
            .arg("--data-urlencode").arg(format!("s={q}"))
            .args(["--data-urlencode", "type=1", "--data-urlencode", "limit=8"])
            .arg("https://music.163.com/api/search/get")
            .output()
            .ok()?;
        let v: Value = serde_json::from_slice(&out.stdout).ok()?;
        let songs = v.pointer("/result/songs").and_then(|s| s.as_array()).cloned().unwrap_or_default();
        let mut cands: Vec<(u64, u64, u64)> = songs
            .iter()
            .filter_map(|s| {
                let name = s.get("name")?.as_str()?;
                let by = s
                    .get("artists")
                    .and_then(|a| a.as_array())
                    .map(|a| a.iter().filter_map(|x| x.get("name").and_then(|n| n.as_str())).collect::<Vec<_>>().join(", "))
                    .unwrap_or_default();
                let len = s.get("duration").and_then(|d| d.as_u64()).unwrap_or(0) / 1000;
                let (score, len) = lyric_match_score(name, &by, len, title, artist, dur)?;
                Some((score, len, s.get("id")?.as_u64()?))
            })
            .collect();
        cands.sort();
        for (score, len, id) in cands.into_iter().take(3) {
            if best.as_ref().is_some_and(|b| b.0 <= score) {
                continue;
            }
            let out = crate::proc::cmd("curl")
                .args(["-s", "--max-time", "8", "-A", "Mozilla/5.0"])
                .arg(format!("https://music.163.com/api/song/lyric?id={id}&lv=1&kv=1&tv=-1"))
                .output()
                .ok()?;
            let lv: Value = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
            let lrc = lv.pointer("/lrc/lyric").and_then(|l| l.as_str()).unwrap_or("");
            // Needs real timestamps on most lines (some entries are a single credits line).
            let timed = lrc.lines().filter(|l| l.starts_with('[') && l.as_bytes().get(1).is_some_and(|b| b.is_ascii_digit())).count();
            let credit = |l: &str| l.contains("作词") || l.contains("作曲") || l.contains("编曲") || l.contains("制作人");
            if timed >= 6 {
                let cleaned: String = lrc.lines().filter(|l| !credit(l)).collect::<Vec<_>>().join("\n");
                best = Some((score + 1, len, cleaned));
            }
        }
        if best.is_some() {
            break;
        }
    }
    best
}

/// Rescales every `[mm:ss.xx]` stamp by `k` (lyrics of the original on a slowed / sped edit).
fn rescale_lrc(lrc: &str, k: f64) -> String {
    let mut out = String::with_capacity(lrc.len());
    for line in lrc.lines() {
        let mut rest = line;
        while let Some(stripped) = rest.strip_prefix('[') {
            let Some(end) = stripped.find(']') else { break };
            let tag = &stripped[..end];
            match tag.split_once(':').and_then(|(m, s)| Some(m.parse::<f64>().ok()? * 60. + s.parse::<f64>().ok()?)) {
                Some(t) => {
                    let t = t * k;
                    out.push_str(&format!("[{:02}:{:05.2}]", (t / 60.) as u64, t % 60.));
                }
                None => out.push_str(&format!("[{tag}]")),
            }
            rest = &stripped[end + 1..];
        }
        out.push_str(rest);
        out.push('\n');
    }
    out
}

pub fn fetch_synced_lrc(dir: &Path, stem: &str, title: &str, artist: &str, target_dur_sec: u64) -> bool {
    fetch_synced_lrc_with_album(dir, stem, title, artist, "", target_dur_sec)
}

/// Looks hard for time-synced lyrics: LRCLIB's exact lookup, LRCLIB searches over several
/// spellings of the title (cleaned, bracket-free, diacritics folded), then NetEase.
pub fn fetch_synced_lrc_with_album(dir: &Path, stem: &str, title: &str, artist: &str, album: &str, target_dur_sec: u64) -> bool {
    let lrc_path = dir.join(format!("{stem}.lrc"));
    if lrc_path.is_file() {
        return true;
    }
    let q_title = names::clean_title(title, artist);
    let q_artist = crate::cache::clean_artist_name(artist);
    let first_artist = q_artist.split(',').next().unwrap_or("").trim().to_string();
    let save = |(_, len, lrc): (u64, u64, String)| -> bool {
        let lrc = if is_speed_edit(title) && len > 0 && target_dur_sec > 0 && len.abs_diff(target_dur_sec) > 3 {
            rescale_lrc(&lrc, target_dur_sec as f64 / len as f64)
        } else {
            lrc
        };
        // An import may have completed while automatic lookup was in flight.
        use std::io::Write;
        fs::File::create_new(&lrc_path).and_then(|mut f| f.write_all(lrc.as_bytes())).is_ok()
    };

    // 1. Exact signature lookup (track + artist + album + duration).
    let dur_s = target_dur_sec.to_string();
    let mut exact: Vec<(&str, &str)> = vec![("track_name", &q_title), ("artist_name", &first_artist)];
    if !album.trim().is_empty() {
        exact.push(("album_name", album));
    }
    if target_dur_sec > 0 {
        exact.push(("duration", &dur_s));
    }
    if let Some(hit) = lrclib("get", &exact).and_then(|v| lyrics_if_match(&v, title, artist, target_dur_sec)) {
        return save(hit);
    }

    // 2. Searches over title variants.
    let bare = bare_title(title);
    let mut variants: Vec<String> = vec![q_title.clone()];
    for v in [bare.clone(), names::fold_str(&q_title), names::fold_str(&bare)] {
        if !v.trim().is_empty() && !variants.iter().any(|x| x.eq_ignore_ascii_case(&v)) {
            variants.push(v);
        }
    }
    let mut best: Option<(u64, u64, String)> = None;
    for v in &variants {
        let free = format!("{first_artist} {v}");
        let queries: [Vec<(&str, &str)>; 2] = [vec![("track_name", v.as_str()), ("artist_name", first_artist.as_str())], vec![("q", free.as_str())]];
        for params in &queries {
            let Some(found) = lrclib("search", params) else { continue };
            if let Some(hit) = found
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|item| lyrics_if_match(item, title, artist, target_dur_sec))
                .min_by_key(|h| h.0)
            {
                if best.as_ref().is_none_or(|b| hit.0 < b.0) {
                    best = Some(hit);
                }
            }
        }
        if best.as_ref().is_some_and(|b| b.0 <= 2) {
            break;
        }
    }
    if best.is_none() {
        if let Some(found) = lrclib("search", &[("track_name", q_title.as_str())]) {
            best = found
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|item| lyrics_if_match(item, title, artist, target_dur_sec))
                .min_by_key(|h| h.0);
        }
    }
    // 3. NetEase when LRCLIB has nothing (or only a loose match).
    if best.as_ref().is_none_or(|b| b.0 > 4) {
        if let Some(n) = netease_lyrics(title, artist, target_dur_sec) {
            if best.as_ref().is_none_or(|b| n.0 < b.0) {
                best = Some(n);
            }
        }
    }
    best.is_some_and(save)
}

/// Higher is better; `None` means the track is not this song at all.
fn score_song_match(hit: &SearchResult, title: &str, artist: &str, dur: u64) -> Option<i64> {
    let want = names::title_key(title, artist);
    let (clean_hit_title, hit_artist) = hit.song_name();
    let have = names::title_key(&clean_hit_title, &hit_artist);
    if want.is_empty() || have != want { return None; }
    let mut score = 100;
    if !artist.trim().is_empty() {
        if !names::same_lead(&hit_artist, artist) { return None; }
        score += 45;
    }
    if !crate::cache::duration_matches(dur, hit.seconds()) { return None; }
    if dur > 0 && hit.seconds() == 0 { return None; }
    if dur == 0 && hit.source_label() == Some("SoundCloud") && matches!(hit.seconds(), 29..=31 | 89..=91) {
        return None;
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
    if is_unrequested_junk(hit, &wanted) { return None; }
    score -= unrequested_variant_penalty(hit, &wanted);

    if hit.official_audio {
        score += 25;
    }
    score += plays_bonus(hit.plays, 4.0);
    Some(score)
}

/// Every audio source that matches `(title, artist, dur)`, best first, as (score, URL, label).
/// YouTube Music Songs (official Art Tracks, never YouTube videos) come first; SoundCloud is
/// only searched when the catalog has no good match. Scores of 40 or less are not a match.
pub(crate) fn audio_candidates(title: &str, artist: &str, dur: u64) -> Vec<(i64, String, String)> {
    let mut found: Vec<(i64, String, String)> = Vec::new();
    let first_artist = artist.split(',').next().unwrap_or(artist).trim();
    let clean_t = names::clean_title(title, artist);
    let mut queries = vec![format!("{artist} {title}").trim().to_string()];
    let alt = format!("{first_artist} {clean_t}").trim().to_string();
    if !alt.is_empty() && alt != queries[0] {
        queries.push(alt);
    }
    // Artist-prefixed searches sometimes omit the original single entirely.
    // Keep the artist check in score_song_match for title-only results.
    if !clean_t.is_empty() && !queries.contains(&clean_t) {
        queries.push(clean_t);
    }
    let push = |found: &mut Vec<(i64, String, String)>, hits: &[SearchResult], label: &str| {
        for (rank, hit) in hits.iter().enumerate() {
            let Some(score) = score_song_match(hit, title, artist, dur) else { continue };
            let url = hit.source_url();
            if found.iter().all(|(_, u, _)| *u != url) {
                let (t, a) = hit.song_name();
                found.push((score - rank as i64, url, format!("{label}: {a} - {t} ({})", hit.duration)));
            }
        }
    };
    for query in &queries {
        if let Ok(hits) = search_ytmusic_songs(query) {
            push(&mut found, &hits, "YouTube Music");
        }
        if found.iter().any(|(s, _, _)| *s >= 170) {
            break;
        }
    }
    // SoundCloud only for tracks the catalog lacks (unreleased, underground): major-label
    // uploads there are often DRM-protected or 30-second previews.
    if found.iter().all(|(s, _, _)| *s <= 40) {
        if let Ok(hits) = search_soundcloud(&queries[0], 8) {
            push(&mut found, &hits, "SoundCloud");
        }
    }
    found.retain(|(s, _, _)| *s > 40);
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found
}

/// The best audio source for `(title, artist, dur)` (see `audio_candidates`).
pub(crate) fn pick_best_audio_source(title: &str, artist: &str, dur: u64) -> Result<String, String> {
    audio_candidates(title, artist, dur)
        .into_iter()
        .next()
        .map(|(_, url, _)| url)
        .ok_or_else(|| format!("no official audio source matches '{artist} - {title}'"))
}

pub(crate) fn try_audio<T>(source: &str, title: &str, artist: &str, dur: u64,
    attempt: impl FnMut(&str) -> Result<T, String>) -> Result<T, String> {
    if source.starts_with("ytsearch") || source.starts_with("audiosearch") {
        let hits = audio_candidates(title, artist, dur);
        if hits.is_empty() {
            return Err(format!("No audio source matches '{artist} - {title}'"));
        }
        try_ranked(hits.iter().map(|(_, url, _)| url.as_str()), attempt)
    } else {
        try_ranked([source], attempt)
    }
}

fn try_ranked<'a, T>(urls: impl IntoIterator<Item = &'a str>,
    mut attempt: impl FnMut(&str) -> Result<T, String>) -> Result<T, String> {
    let mut last = String::from("No playable recording");
    for url in urls.into_iter().take(3) {
        match attempt(url) {
            Ok(value) => return Ok(value),
            Err(error) => {
                crate::devstats::event(format!("Audio source failed: {error}"));
                last = error;
            }
        }
    }
    Err(last)
}

#[test]
fn ranked_fallback_stops_at_success_or_three_attempts() {
    let urls = ["blocked", "ok", "third", "fourth"];
    let mut tried = Vec::new();
    assert_eq!(try_ranked(urls, |url| {
        tried.push(url.to_owned());
        if url == "ok" { Ok(1) } else { Err(url.into()) }
    }), Ok(1));
    assert_eq!(tried, ["blocked", "ok"]);
    assert_eq!(try_ranked(urls, |url| Err::<(), _>(url.into())), Err("third".into()));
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

/// Progress-panel name for a download: "Title — Artist", or the source when there's no title yet.
fn job_title(title: &str, artist: &str, source: &str) -> String {
    let (t, a) = (title.trim(), artist.trim());
    if t.is_empty() {
        source.to_string()
    } else if a.is_empty() {
        t.to_string()
    } else {
        format!("{t} — {a}")
    }
}

/// Reads a yt-dlp pipe to the end. Each line (yt-dlp redraws with `\r` too) goes to
/// `on_line`; the lines it returns true for are handed back joined with `\n`.
fn drain_ytdlp_pipe(pipe: Option<impl Read>, mut on_line: impl FnMut(&str) -> bool) -> String {
    let mut kept = String::new();
    let Some(pipe) = pipe else { return kept };
    let mut reader = BufReader::new(pipe);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        for part in String::from_utf8_lossy(&buf).split(['\r', '\n']) {
            if !part.trim().is_empty() && on_line(part) {
                kept.push_str(part);
                kept.push('\n');
            }
        }
    }
    kept
}

/// `[download]  42.3% of 4.50MiB at ...` -> 0.423. Other `[download]` lines give None.
fn parse_ytdlp_progress(line: &str) -> Option<f32> {
    let rest = line.trim().strip_prefix("[download]")?.trim_start();
    if !rest.contains('%') {
        return None;
    }
    let pct: f32 = rest.split('%').next()?.trim().parse().ok()?;
    Some(pct / 100.0)
}

/// Feeds one yt-dlp output line to the progress panel. Returns true for progress lines.
fn track_ytdlp_line(job: &jobs::Guard, line: &str) -> bool {
    if let Some(frac) = parse_ytdlp_progress(line) {
        job.update(Some(frac), "Fetching audio");
        return true;
    }
    const POST: [&str; 6] = ["[ExtractAudio]", "[Merger]", "[Metadata]", "[FixupM4a]", "[EmbedThumbnail]", "[ffmpeg]"];
    if POST.iter().any(|p| line.trim_start().starts_with(p)) {
        job.update(None, "Converting");
    }
    false
}

/// Runs yt-dlp, reporting its progress to `job`. Returns stdout; on failure, the stderr
/// text (without the progress lines) as the error, same as the old `.output()` call did.
fn run_yt_dlp(args: &[&str], job: &jobs::Guard) -> Result<String, String> {
    let mut child = crate::proc::cmd("yt-dlp")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to run yt-dlp: {e}"))?;
    let (stdout_pipe, stderr_pipe) = (child.stdout.take(), child.stderr.take());
    // stderr is drained on its own thread so a full pipe can't stall yt-dlp.
    let (stdout, stderr) = thread::scope(|s| {
        let err_reader = s.spawn(move || {
            drain_ytdlp_pipe(stderr_pipe, |line| !track_ytdlp_line(job, line))
        });
        let stdout = drain_ytdlp_pipe(stdout_pipe, |line| {
            track_ytdlp_line(job, line);
            true
        });
        (stdout, err_reader.join().unwrap_or_default())
    });
    let status = child.wait().map_err(|e| format!("failed to run yt-dlp: {e}"))?;
    if !status.success() {
        return Err(stderr.trim().to_string());
    }
    Ok(stdout)
}

pub fn download_and_cache_track(
    dir: &Path,
    yt_url_or_search: &str,
    expected_id: Option<&str>,
    title: &str,
    artist: &str,
    album: &str,
    cover_url: Option<&str>,
    duration_sec: u64,
    playlist_name: Option<&str>,
    keep: bool,
    max_bytes: u64,
) -> Result<(String, String), String> {
    let lib = load_and_sync_library(dir);
    if let Some(have) = find_cached_track(&lib, title, artist, duration_sec, expected_id) {
        if keep || playlist_name.is_some() {
            edit_library(dir, |lib| {
                if let Some(e) = lib.entries.get_mut(&have) { e.downloaded |= keep; }
                if let Some(pl) = playlist_name { add_track_to_playlist(lib, pl, &have); }
            });
        }
        return Ok((have, format!("'{title}' is already downloaded")));
    }

    // Shows in the progress panel from here until this function returns.
    let job = jobs::Guard::new(jobs::Kind::Download, job_title(title, artist, yt_url_or_search));
    job.update(None, "Finding source");
    let slug_src = if artist.is_empty() {
        title.to_string()
    } else {
        format!("{artist}-{title}")
    };
    // The source id keeps two songs with look-alike names from sharing files.
    let slug = sanitize_slug(&slug_src);
    let template = dir.join(format!("{slug}-%(id)s.%(ext)s"));

    let stdout_str = try_audio(yt_url_or_search, title, artist, duration_sec, |source| {
        run_yt_dlp(
            &[
                "-q",
                "--no-warnings",
                "--newline",
                "--progress",
                "--no-playlist",
                "--playlist-end", "1",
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
                source,
            ],
            &job,
        )
    })?;
    job.update(None, "Finishing");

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
    if expected_id.is_some() && expected_id != source_id.as_deref() {
        return Err("The provider returned a different recording. Refresh search and try again.".into());
    }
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

    let got_lrc = fetch_synced_lrc_with_album(dir, stem, title, artist, album, yt_dur);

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
            e.downloaded |= keep;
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
    let import = jobs::Guard::new(
        jobs::Kind::Import,
        pl_name.clone().unwrap_or_else(|| src.display().to_string()),
    );
    let count = files.len() as f32;
    for (i, f) in files.iter().enumerate() {
        import.update(Some(i as f32 / count), "Copying");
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
    drop(import);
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
    use serde_json::json;

    #[test]
    fn reads_ytdlp_progress_and_keeps_errors_clean() {
        let frac = parse_ytdlp_progress("[download]  42.3% of 4.50MiB at 1.20MiB/s ETA 00:03").unwrap();
        assert!((frac - 0.423).abs() < 1e-5);
        assert_eq!(parse_ytdlp_progress("[download] 100% of 4.50MiB in 00:03"), Some(1.0));
        assert_eq!(parse_ytdlp_progress("[download] Destination: a%b.m4a"), None);
        assert_eq!(parse_ytdlp_progress("ERROR: [youtube] x: Video unavailable"), None);

        // yt-dlp redraws with carriage returns; each redraw is its own line, and progress
        // lines are left out of the text kept for error messages.
        let mut seen = Vec::new();
        let kept = drain_ytdlp_pipe(Some(&b"[download]  10.0% of x\r[download]  20.0% of x\nERROR: boom\n"[..]), |line| {
            seen.push(line.to_string());
            parse_ytdlp_progress(line).is_none()
        });
        assert_eq!(seen.len(), 3);
        assert_eq!(kept, "ERROR: boom\n");
    }

    #[test]
    fn download_titles_read_naturally() {
        assert_eq!(job_title("Song", "Band", "src"), "Song — Band");
        assert_eq!(job_title("Song", "", "src"), "Song");
        assert_eq!(job_title("", "", "ytsearch:x"), "ytsearch:x");
    }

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
            rank: 0,
        }
    }

    #[test]
    fn search_pages_filters_and_exact_title_ranking() {
        let doc = json!({"continuations":[{"nextContinuationData":{"continuation":"A+b/c="}}]});
        assert_eq!(continuation(&doc), Some("A+b/c="));
        let next = json!({"continuationEndpoint":{"continuationCommand":{"token":"next"}}});
        assert_eq!(continuation(&next), Some("next"));
        let cursor = SongCursor { youtube: None, soundcloud: Some(12), deezer: None };
        assert!(SongFilter::All.can_fetch(&cursor));
        assert!(!SongFilter::YouTube.can_fetch(&cursor));
        assert!(SongFilter::SoundCloud.can_fetch(&cursor));
        assert!(!SongFilter::All.can_fetch(&SongCursor::default()));
        let mut items: Vec<_> = (0..20).map(|i| (i, make_song(&format!("song-{i}"),
            &format!("Games {i}"), "Band", "", "3:20", 500000, true))).collect();
        let exact = make_song("studio", "Games", "Band", "", "3:20", 0, true);
        items.push((20, exact.clone()));
        let ranked = rank_and_dedupe_songs("games", items);
        assert_eq!(ranked.len(), 21);
        assert_eq!(ranked[0].id, "studio");
        assert!(SongFilter::Studio.matches(&exact));
        assert!(SongFilter::YouTube.matches(&exact));
        let live = make_song("live", "Games (Live)", "Band", "", "3:39", 0, true);
        assert!(SongFilter::Live.matches(&live));
        assert!(!SongFilter::Studio.matches(&live));
        let mut remix = make_song("remix", "Games (Club Mix)", "Band", "", "3:02", 0, false);
        remix.url = "https://soundcloud.com/band/games".into();
        assert!(SongFilter::Remix.matches(&remix));
        assert!(SongFilter::SoundCloud.matches(&remix));
        assert!(!SongFilter::Studio.matches(&remix));
    }

    #[test]
    fn same_title_search_prefers_full_track_and_keeps_each_download_distinct() {
        let cover = make_song("cover", "Video Games", "Midnite String Quartet",
            "MSQ Performs Lana Del Rey", "3:52", 1_000_000, true);
        let mut items = vec![(0, cover.clone())];
        for (i, duration) in ["30", "1:30", "4:44"].iter().enumerate() {
            let mut song = make_song(&i.to_string(), "Video Games", "Lana Del Rey", "", duration, 0, false);
            song.url = format!("https://soundcloud.com/artist/track-{i}");
            items.push((i, song));
        }
        let query = "video games lana del rey";
        assert!(!has_strong_match(query, &[cover.clone()]));
        let ranked = rank_and_dedupe_songs(query, items);
        assert_eq!(ranked[0].seconds(), 284);
        let full = crate::Job::from_upload(&ranked[0]);
        assert!(full.same_recording(&full.clone()));
        for other in &ranked[1..] {
            assert!(!full.same_recording(&crate::Job::from_upload(other)));
            assert!(score_song_match(other, "Video Games", "Lana Del Rey", 284).is_none());
        }
        assert!(score_song_match(&cover, "Video Games", "Lana Del Rey", 232).is_none());
        assert!(score_song_match(&ranked[0], "Video Games", "Lana Del Rey", 282).is_some());
        let remix = make_song("mix", "Video Games (Remix)", "Lana Del Rey", "", "4:44", 999999, true);
        assert!(score_song_match(&remix, "Video Games", "Lana Del Rey", 284).is_none());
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
    fn soundcloud_flat_lines_keep_downsized_artwork() {
        let out = "2391242112\t3:28\tnoa\tplaying dangerous Lana del rey\thttps://i1.sndcdn.com/artworks-c7m26IbnE3PIC8hp-FEKa7A-original.jpg\thttps://soundcloud.com/dukersnoa/smarty\n\
                   1905273497\t2:10\tx\ty\thttps://i1.sndcdn.com/artworks-acRBWI6e7vFDfBb3-IkOc3A-original.png\thttps://soundcloud.com/x/y\n\
                   1947402971\t2:23\tlamb\tno art\tNA\thttps://soundcloud.com/glqcjgak2xdo/playing-dangerous\n";
        let r = parse_flat_ytdlp_lines(out, false);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].thumbnail, "https://i1.sndcdn.com/artworks-c7m26IbnE3PIC8hp-FEKa7A-t500x500.jpg");
        assert_eq!(r[1].thumbnail, "https://i1.sndcdn.com/artworks-acRBWI6e7vFDfBb3-IkOc3A-t500x500.jpg");
        assert_eq!(r[2].thumbnail, "", "SoundCloud tracks never get a YouTube fallback");
        let yt = parse_flat_ytdlp_lines("abc\t1:00\tu\tt\tNA\tNA\n", true);
        assert_eq!(yt[0].thumbnail, "https://i.ytimg.com/vi/abc/mqdefault.jpg");
    }

    /// Hits the network: `cargo test -- --ignored soundcloud_search_live`.
    #[test]
    #[ignore]
    fn soundcloud_search_live_returns_artwork() {
        let r = search_soundcloud("playing dangerous lana del rey", 8).expect("yt-dlp search");
        assert!(!r.is_empty());
        let with_art: Vec<_> = r.iter().filter(|s| !s.thumbnail.is_empty()).collect();
        assert!(with_art.len() * 2 >= r.len(), "most results should have artwork: {r:?}");
        for s in &with_art {
            assert!(s.thumbnail.starts_with("https://"), "{}", s.thumbnail);
            assert!(!s.thumbnail.contains("-original."), "{}", s.thumbnail);
            let key = format!("yt-test:{}", s.id);
            let path = crate::art::fetch_remote_image_to_temp(&s.thumbnail, &key)
                .unwrap_or_else(|| panic!("artwork did not download: {}", s.thumbnail));
            image::ImageReader::open(&path)
                .and_then(|r| r.with_guessed_format())
                .map_err(|e| e.to_string())
                .and_then(|r| r.decode().map_err(|e| e.to_string()))
                .unwrap_or_else(|e| panic!("artwork not decodable {}: {e}", s.thumbnail));
            let _ = std::fs::remove_file(path);
        }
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

    #[test]
    fn lrc_preview_strips_timestamps_and_metadata() {
        let lrc = "[ar: Lana Del Rey]\n[00:01.00]\n[00:12.34][00:40.00] Hello there\n[00:15.00]   \n[00:20.00] General Kenobi\n[00:25.00] Third line";
        assert_eq!(lrc_preview(lrc), "Hello there / General Kenobi");
        assert_eq!(lrc_preview("just words\n[ti: Title]"), "just words");
        assert_eq!(lrc_preview("[offset:0]\n"), "");
    }

    #[test]
    fn lyric_candidates_keep_synced_dedupe_and_skip_empty() {
        let found = vec![
            json!({"trackName": "Song", "artistName": "A", "albumName": "L", "duration": 200.2, "syncedLyrics": "[00:01.00] one\n[00:02.00] two", "plainLyrics": "one\ntwo"}),
            json!({"trackName": "song", "artistName": "A", "albumName": "L2", "duration": 199.8, "syncedLyrics": "[00:01.00] one", "plainLyrics": null}),
            json!({"trackName": "Song", "artistName": "A", "albumName": "L", "duration": 200.0, "syncedLyrics": null, "plainLyrics": "x"}),
            json!({"trackName": "Song", "artistName": "A", "albumName": "L", "duration": 200.0, "syncedLyrics": "  ", "plainLyrics": "x"}),
            json!({"trackName": "Other", "artistName": "B", "albumName": "", "duration": 0, "syncedLyrics": "[00:03.00] three", "plainLyrics": null}),
        ];
        let out = lyric_candidates(&found);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].title, "Song");
        assert_eq!(out[0].album, "L");
        assert_eq!(out[0].preview, "one / two");
        assert!(out[0].synced);
        assert_eq!(out[1].title, "Other");
        assert_eq!(out[1].duration, 0.0);
    }

    #[test]
    fn blank_lyric_query_returns_nothing_without_network() {
        assert!(search_lyrics("   ").unwrap().is_empty());
    }

    #[test]
    #[ignore = "hits LRCLIB over the network"]
    fn live_lyric_search() {
        let out = search_lyrics("lana del rey boarding school").expect("LRCLIB reachable");
        println!("live lyric candidates: {}", out.len());
        for c in out.iter().take(5) {
            println!("  {} - {} [{}] {:.0}s | {}", c.title, c.artist, c.album, c.duration, c.preview);
        }
    }
}

/// Manual fallback: search without artist filters, including alternate album metadata.
/// Keep the normal artist/title checks even when the catalog credits differ.
pub fn wider_lyrics(title: &str, artist: &str, album: &str, duration: u64) -> Option<String> {
    let bare = bare_title(title);
    let mut queries = vec![bare.clone(), names::fold_str(&bare), format!("{bare} {album}"), title.to_string()];
    queries.sort();
    queries.dedup();
    let mut best = None;
    for q in queries.iter().filter(|s| !s.trim().is_empty()) {
        let Some(results) = lrclib("search", &[("q", q)]) else { continue };
        for item in results.as_array().into_iter().flatten() {
            if let Some(hit) = lyrics_if_match(item, title, artist, duration) {
                if best.as_ref().is_none_or(|b: &(u64, u64, String)| hit.0 < b.0) {
                    best = Some(hit);
                }
            }
        }
    }
    best.map(|(_, len, raw)| {
        if is_speed_edit(title) && duration > 0 && len > 0 && len.abs_diff(duration) > 3 {
            rescale_lrc(&raw, duration as f64 / len as f64)
        } else { raw }
    })
}

/// One synced-lyrics match from LRCLIB's search, shown so the user can pick the right one.
#[derive(Debug, Clone)]
pub struct LyricCandidate {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f64,   // seconds, 0 if unknown
    pub synced: bool,    // true when LRCLIB has syncedLyrics
    pub lrc: String,     // syncedLyrics text (only synced candidates are returned)
    pub preview: String, // first 2 non-empty lyric lines without timestamps, joined with " / "
}

/// First lyric lines of an LRC body, with timestamps and `[tag:value]` metadata removed.
fn lrc_preview(lrc: &str) -> String {
    lrc.lines()
        .filter_map(|line| {
            let mut rest = line.trim();
            let mut stamped = false;
            while let Some(after) = rest.strip_prefix('[') {
                let Some(end) = after.find(']') else { break };
                if !after[..end].starts_with(|c: char| c.is_ascii_digit()) {
                    break;
                }
                stamped = true;
                rest = after[end + 1..].trim_start();
            }
            // Untimed bracket lines are metadata ([ar:...], [offset:...]), not lyrics.
            if !stamped && rest.starts_with('[') {
                return None;
            }
            (!rest.is_empty()).then_some(rest)
        })
        .take(2)
        .collect::<Vec<_>>()
        .join(" / ")
}

/// Keeps the LRCLIB hits that have synced lyrics, de-duplicated, at most 40.
fn lyric_candidates(found: &[Value]) -> Vec<LyricCandidate> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for item in found {
        let lrc = item.get("syncedLyrics").and_then(|v| v.as_str()).unwrap_or("");
        if lrc.trim().is_empty() {
            continue;
        }
        let text = |key: &str| item.get(key).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let (title, artist, album) = (text("trackName"), text("artistName"), text("albumName"));
        let duration = item
            .get("duration")
            .and_then(|v| v.as_f64())
            .filter(|d| d.is_finite() && *d > 0.0)
            .unwrap_or(0.0);
        if !seen.insert((title.to_lowercase(), artist.clone(), duration.round() as i64)) {
            continue;
        }
        out.push(LyricCandidate {
            preview: lrc_preview(lrc),
            lrc: lrc.to_string(),
            title,
            artist,
            album,
            duration,
            synced: true,
        });
        if out.len() == 40 {
            break;
        }
    }
    out
}

/// Manual lyric search: LRCLIB matches that carry synced lyrics, for the user to pick from.
/// `Ok(vec![])` for a blank query; `Err` when LRCLIB cannot be reached or answers oddly.
pub fn search_lyrics(query: &str) -> Result<Vec<LyricCandidate>, String> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let unreachable = || "Couldn't reach LRCLIB".to_string();
    let found = lrclib("search", &[("q", query)]).ok_or_else(unreachable)?;
    let items = found.as_array().ok_or_else(unreachable)?;
    Ok(lyric_candidates(items))
}
