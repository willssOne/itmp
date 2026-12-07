//! Global song listen/stream counts from Spotify (via Kworb's daily Spotify
//! charts/catalogs) with automatic fallback to YouTube Music play/view counts.
//!
//! Fetching one artist page on Kworb populates exact Spotify stream counts for
//! every track in that artist's catalog in a single HTTP request.

use crate::{
    artist::{curl_get_text, parse_spotify_artist_id},
    cache::{clean_artist_name, now_ts},
    downloader,
    names,
    spotify,
    stats::{self, extract_artists, primary_artist_name},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashMap, process::Command};

const KWORB_ARTISTS_URL: &str = "https://kworb.net/spotify/artists.html";
const YTM_PLAYER_URL: &str = "https://music.youtube.com/youtubei/v1/player?prettyPrint=false";
const UA: &str = "itmp/0.4 (https://github.com/willssOne/itmp)";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamSource {
    Spotify,
    YouTubeMusic,
}

impl StreamSource {
    pub fn short_label(self) -> &'static str {
        match self {
            StreamSource::Spotify => "Spotify",
            StreamSource::YouTubeMusic => "YT",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SongStreams {
    pub plays: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily: Option<u64>,
    pub source: StreamSource,
    #[serde(default)]
    pub fetched_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtistStreamCatalog {
    pub spotify_id: String,
    pub artist_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_streams: Option<u64>,
    #[serde(default)]
    pub tracks: HashMap<String, SongStreams>,
    #[serde(default)]
    pub fetched_at: u64,
}

impl ArtistStreamCatalog {
    /// Looks up a track's Spotify stream count in this artist's catalog using
    /// exact normalized title matching first, then a conservative secondary key
    /// that strips `(with ...)` / `- Single Version` / `- Remastered` suffixes
    /// without conflating remixes or live versions.
    pub fn lookup_track(&self, title: &str, artist: &str) -> Option<&SongStreams> {
        let primary = names::title_key(title, artist);
        if !primary.is_empty() {
            if let Some(hit) = self.tracks.get(&primary) {
                return Some(hit);
            }
        }
        let secondary = relaxed_title_key(title, artist);
        if !secondary.is_empty() && secondary != primary {
            if let Some(hit) = self.tracks.get(&secondary) {
                return Some(hit);
            }
        }
        None
    }
}

/// Canonical cache key for an artist name (normalized primary artist).
pub fn artist_cache_key(raw_artist: &str) -> String {
    let primary = primary_artist_name(raw_artist);
    let key = names::norm(&primary);
    if key.is_empty() {
        names::norm(&clean_artist_name(raw_artist))
    } else {
        key
    }
}

/// All candidate artist cache keys for a track's artist string (primary first,
/// followed by featured/collaborator artists).
pub fn candidate_artist_names(raw_artist: &str) -> Vec<String> {
    let mut out = extract_artists(raw_artist);
    if out.is_empty() {
        let cleaned = clean_artist_name(raw_artist);
        if !cleaned.is_empty()
            && !cleaned.eq_ignore_ascii_case("unknown")
            && !cleaned.eq_ignore_ascii_case("unknown artist")
        {
            out.push(cleaned);
        }
    }
    out
}

/// Canonical cache key for per-track fallback lookups.
pub fn track_fallback_key(title: &str, artist: &str, source_id: Option<&str>) -> String {
    if let Some(id) = source_id.filter(|s| !s.trim().is_empty()) {
        return format!("yt:{}", id.trim());
    }
    format!(
        "{}|{}",
        artist_cache_key(artist),
        names::title_key(title, artist)
    )
}

/// Conservative secondary title key that strips collaborator credits like
/// `(with Young Thug)` or edition tags like `- Remastered 2011` / `(Bonus Track)`
/// while keeping genuine variants (`(Remix)`, `(Slowed)`, `(Live)`, `(Acoustic)`).
pub fn relaxed_title_key(title: &str, artist: &str) -> String {
    let cleaned = names::clean_title(title, artist);
    let mut out = String::new();
    let mut group = String::new();
    let mut depth = 0usize;
    for c in cleaned.chars() {
        match c {
            '(' | '[' | '{' => {
                depth += 1;
                group.push(c);
            }
            ')' | ']' | '}' if depth > 0 => {
                depth -= 1;
                group.push(c);
                if depth == 0 {
                    if !is_credit_or_edition_group(&group) {
                        out.push_str(&group);
                    }
                    group.clear();
                }
            }
            _ if depth > 0 => group.push(c),
            _ => out.push(c),
        }
    }
    if !group.is_empty() && !is_credit_or_edition_group(&group) {
        out.push_str(&group);
    }

    // Strip trailing edition tags after " - " such as " - Remastered 2011" or " - From ...".
    if let Some((head, tail)) = names::split_dash(&out) {
        let t = names::fold_str(tail);
        if t.starts_with("remaster")
            || t.starts_with("from ")
            || t.starts_with("bonus")
            || t.starts_with("single version")
            || t.starts_with("album version")
            || t.starts_with("radio edit")
            || t.starts_with("clean version")
            || t.starts_with("explicit")
            || t.starts_with("mono")
            || t.starts_with("stereo")
        {
            out = head.to_string();
        }
    }

    names::norm(&out)
}

fn is_credit_or_edition_group(group: &str) -> bool {
    let inner = group
        .trim_matches(|c| matches!(c, '(' | ')' | '[' | ']' | '{' | '}'))
        .trim();
    let folded = names::fold_str(inner);
    folded.starts_with("with ")
        || folded.starts_with("w/ ")
        || folded.starts_with("from ")
        || folded.starts_with("remaster")
        || folded.starts_with("bonus")
        || folded == "single version"
        || folded == "album version"
        || folded == "radio edit"
}

// ---------------------------------------------------------------------------
// Display formatting
// ---------------------------------------------------------------------------

/// Compact human-readable listen count: `"1.42B"`, `"529M"`, `"46.4M"`, `"842K"`, `"950"`.
pub fn fmt_plays_compact(n: u64) -> String {
    if n >= 1_000_000_000 {
        let v = n as f64 / 1_000_000_000.0;
        if v >= 10.0 {
            format!("{v:.1}B")
        } else {
            format!("{v:.2}B")
        }
    } else if n >= 100_000_000 {
        format!("{:.0}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 10_000 {
        format!("{:.0}K", n as f64 / 1_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

/// Formats listen count for track list rows.
/// - `exact = true` (wide Artist / Album pages): `"529,086,345"` (Spotify) or `"6.6M YT"`.
/// - `exact = false` (Library / Search / narrow): `"529M"` (Spotify) or `"6.6M YT"`.
pub fn fmt_row_plays(info: &SongStreams, exact: bool) -> String {
    if info.plays == 0 {
        return String::new();
    }
    match info.source {
        StreamSource::Spotify => {
            if exact {
                stats::fmt_commas(info.plays)
            } else {
                fmt_plays_compact(info.plays)
            }
        }
        StreamSource::YouTubeMusic => {
            format!("{} YT", fmt_plays_compact(info.plays))
        }
    }
}

/// Formats listen count for the Now Playing bar telemetry.
pub fn fmt_now_playing(info: &SongStreams, wide: bool) -> String {
    if info.plays == 0 {
        return String::new();
    }
    let src = info.source.short_label();
    if wide {
        match info.source {
            StreamSource::Spotify => format!("▶ {} {src}", stats::fmt_commas(info.plays)),
            StreamSource::YouTubeMusic => format!("▶ {} {src}", fmt_plays_compact(info.plays)),
        }
    } else {
        format!("▶ {} {src}", fmt_plays_compact(info.plays))
    }
}

/// Formats an artist's total Spotify streams for the Artist hero panel.
pub fn fmt_artist_total_streams(n: u64) -> String {
    format!("{} Spotify streams", fmt_plays_compact(n))
}

// ---------------------------------------------------------------------------
// HTML / Entity decoding & Kworb parsing
// ---------------------------------------------------------------------------

fn decode_html_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(semi) = s[i..].find(';').filter(|&p| p <= 12) {
                let ent = &s[i + 1..i + semi];
                let decoded: Option<char> = match ent {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some(' '),
                    _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                        u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
                    }
                    _ if ent.starts_with('#') => {
                        ent[1..].parse::<u32>().ok().and_then(char::from_u32)
                    }
                    _ => None,
                };
                if let Some(ch) = decoded {
                    out.push(ch);
                    i += semi + 1;
                    continue;
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn parse_comma_u64(s: &str) -> Option<u64> {
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse::<u64>().ok()
    }
}

/// Downloads and parses Kworb's Top 3,000 Spotify Artists index:
/// `normalized_artist_name -> spotify_artist_id`.
pub fn fetch_kworb_artist_index() -> Option<HashMap<String, String>> {
    let html = curl_get_text(KWORB_ARTISTS_URL, 10)?;
    let map = parse_kworb_artist_index(&html);
    if map.is_empty() {
        None
    } else {
        Some(map)
    }
}

pub fn parse_kworb_artist_index(html: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let marker = "/spotify/artist/";
    let mut rest = html;
    while let Some(pos) = rest.find(marker) {
        rest = &rest[pos + marker.len()..];
        let Some(end_href) = rest.find("_songs.html\"") else {
            continue;
        };
        let sp_id = &rest[..end_href];
        if sp_id.len() < 16 || !sp_id.chars().all(|c| c.is_ascii_alphanumeric()) {
            continue;
        }
        let after_href = &rest[end_href + "_songs.html\"".len()..];
        let Some(gt) = after_href.find('>') else {
            continue;
        };
        let after_gt = &after_href[gt + 1..];
        let Some(close) = after_gt.find("</a>") else {
            continue;
        };
        let raw_name = decode_html_entities(&after_gt[..close]);
        let key = names::norm(&raw_name);
        if !key.is_empty() {
            // Keep the first (highest-ranked) artist when two artists share a normalized name.
            map.entry(key).or_insert_with(|| sp_id.to_string());
        }
        rest = &after_gt[close + 4..];
    }
    map
}

/// Parses a Kworb artist songs HTML page (`https://kworb.net/spotify/artist/<id>_songs.html`)
/// into an `ArtistStreamCatalog`.
pub fn parse_kworb_artist_songs(
    html: &str,
    spotify_id: &str,
    fallback_artist: &str,
) -> Option<ArtistStreamCatalog> {
    let ts = now_ts();
    let artist_name = html
        .find("<title>")
        .and_then(|s| {
            let tail = &html[s + 7..];
            let end = tail.find("</title>")?;
            let t = decode_html_entities(&tail[..end]);
            let name = t
                .strip_suffix(" - Spotify Top Songs")
                .unwrap_or(&t)
                .trim()
                .to_string();
            (!name.is_empty()).then_some(name)
        })
        .unwrap_or_else(|| fallback_artist.to_string());

    // Optional artist total streams from summary table:
    // <tr><td class="text">Streams</td><td>10,991,086,880</td>...
    let total_streams = html.find(">Streams</td><td>").and_then(|pos| {
        let after = &html[pos + ">Streams</td><td>".len()..];
        let end = after.find("</td>")?;
        parse_comma_u64(&after[..end])
    });

    let mut tracks: HashMap<String, SongStreams> = HashMap::new();
    let mut secondary_candidates: Vec<(String, SongStreams)> = Vec::new();

    let track_marker = "open.spotify.com/track/";
    let mut rest = html;
    while let Some(pos) = rest.find(track_marker) {
        rest = &rest[pos + track_marker.len()..];
        let Some(gt) = rest.find('>') else {
            continue;
        };
        let after_gt = &rest[gt + 1..];
        let Some(close_a) = after_gt.find("</a>") else {
            continue;
        };
        let raw_title = decode_html_entities(after_gt[..close_a].trim());
        let after_a = &after_gt[close_a + 4..];

        // Expect: </div></td><td>529,086,345</td><td>258,977</td>
        let Some(td1_start) = after_a.find("<td>") else {
            rest = after_a;
            continue;
        };
        let after_td1 = &after_a[td1_start + 4..];
        let Some(td1_end) = after_td1.find("</td>") else {
            rest = after_td1;
            continue;
        };
        let plays = match parse_comma_u64(&after_td1[..td1_end]) {
            Some(n) if n > 0 => n,
            _ => {
                rest = &after_td1[td1_end + 5..];
                continue;
            }
        };

        let after_td1_close = &after_td1[td1_end + 5..];
        let daily = after_td1_close
            .strip_prefix("<td>")
            .and_then(|s| s.find("</td>").and_then(|e| parse_comma_u64(&s[..e])));

        let info = SongStreams {
            plays,
            daily,
            source: StreamSource::Spotify,
            fetched_at: ts,
        };

        let primary = names::title_key(&raw_title, &artist_name);
        if !primary.is_empty() {
            tracks
                .entry(primary.clone())
                .and_modify(|cur| {
                    if info.plays > cur.plays {
                        *cur = info.clone();
                    }
                })
                .or_insert_with(|| info.clone());
        }
        let secondary = relaxed_title_key(&raw_title, &artist_name);
        if !secondary.is_empty() && secondary != primary {
            secondary_candidates.push((secondary, info));
        }

        rest = after_td1_close;
    }

    // Insert relaxed keys only when they don't collide with an exact primary key
    // (or keep the highest play count among relaxed aliases).
    let exact_keys: std::collections::HashSet<String> = tracks.keys().cloned().collect();
    for (sec, info) in secondary_candidates {
        if exact_keys.contains(&sec) {
            continue;
        }
        tracks
            .entry(sec)
            .and_modify(|cur| {
                if info.plays > cur.plays {
                    *cur = info.clone();
                }
            })
            .or_insert(info);
    }

    if tracks.is_empty() {
        return None;
    }

    Some(ArtistStreamCatalog {
        spotify_id: spotify_id.to_string(),
        artist_name,
        total_streams,
        tracks,
        fetched_at: ts,
    })
}

// ---------------------------------------------------------------------------
// Artist Spotify ID resolution & Kworb fetch
// ---------------------------------------------------------------------------

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn lookup_spotify_id_musicbrainz(artist_name: &str) -> Option<String> {
    let q = url_encode(&format!("artist:\"{artist_name}\""));
    let search_url = format!("https://musicbrainz.org/ws/2/artist/?query={q}&fmt=json&limit=3");
    let raw = curl_get_text(&search_url, 6)?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    let artists = val.get("artists")?.as_array()?;
    let target = names::norm(artist_name);

    let mut best_mbid: Option<String> = None;
    for a in artists {
        let Some(mbid) = a.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        let name = a.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if names::norm(name) == target {
            best_mbid = Some(mbid.to_string());
            break;
        }
        if best_mbid.is_none() {
            best_mbid = Some(mbid.to_string());
        }
    }
    let mbid = best_mbid?;
    let rel_url = format!("https://musicbrainz.org/ws/2/artist/{mbid}?inc=url-rels&fmt=json");
    let rel_raw = curl_get_text(&rel_url, 6)?;
    let rel_val: Value = serde_json::from_str(&rel_raw).ok()?;
    for rel in rel_val.get("relations")?.as_array()? {
        if let Some(res) = rel.pointer("/url/resource").and_then(|v| v.as_str()) {
            if let Some(sp_id) = parse_spotify_artist_id(res) {
                return Some(sp_id);
            }
        }
    }
    None
}

fn lookup_spotify_id_wikidata(artist_name: &str) -> Option<String> {
    let q = url_encode(artist_name);
    let search_url = format!(
        "https://www.wikidata.org/w/api.php?action=wbsearchentities&search={q}&language=en&format=json&limit=5"
    );
    let raw = curl_get_text(&search_url, 6)?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    let ids: Vec<&str> = val
        .get("search")?
        .as_array()?
        .iter()
        .filter_map(|item| item.get("id").and_then(|v| v.as_str()))
        .collect();
    if ids.is_empty() {
        return None;
    }
    let joined = ids.join("|");
    let ent_url = format!(
        "https://www.wikidata.org/w/api.php?action=wbgetentities&ids={}&props=claims|labels&languages=en&format=json",
        url_encode(&joined)
    );
    let ent_raw = curl_get_text(&ent_url, 6)?;
    let ent_val: Value = serde_json::from_str(&ent_raw).ok()?;
    let entities = ent_val.get("entities")?.as_object()?;
    let target = names::norm(artist_name);

    let mut fallback: Option<String> = None;
    for qid in &ids {
        let Some(ent) = entities.get(*qid) else {
            continue;
        };
        let Some(sp_id) = ent
            .pointer("/claims/P1902/0/mainsnak/datavalue/value")
            .and_then(|v| v.as_str())
            .filter(|s| s.len() >= 16 && s.chars().all(|c| c.is_ascii_alphanumeric()))
        else {
            continue;
        };
        let label = ent
            .pointer("/labels/en/value")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if names::norm(label) == target {
            return Some(sp_id.to_string());
        }
        if fallback.is_none() {
            fallback = Some(sp_id.to_string());
        }
    }
    fallback
}

fn lookup_spotify_id_via_oauth(artist_name: &str) -> Option<String> {
    let mut session = spotify::load_session();
    if !session.is_logged_in() {
        return None;
    }
    let token = spotify::ensure_fresh_token(&mut session).ok()?;
    let url = format!(
        "https://api.spotify.com/v1/search?q={}&type=artist&limit=5",
        url_encode(artist_name)
    );
    let out = Command::new("curl")
        .args([
            "-sS",
            "--max-time",
            "8",
            "-H",
            &format!("Authorization: Bearer {token}"),
            &url,
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let val: Value = serde_json::from_slice(&out.stdout).ok()?;
    let items = val.pointer("/artists/items")?.as_array()?;
    let target = names::norm(artist_name);
    items
        .iter()
        .find(|a| {
            a.get("name")
                .and_then(|n| n.as_str())
                .is_some_and(|n| names::norm(n) == target)
        })
        .or_else(|| items.first())
        .and_then(|a| a.get("id"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

/// Resolves an artist's Spotify ID and fetches their exact Spotify stream
/// catalog from Kworb. Returns `(resolved_spotify_id, Option<ArtistStreamCatalog>)`.
pub fn fetch_artist_spotify_streams(
    artist_name: &str,
    known_spotify_id: Option<&str>,
    kworb_index_id: Option<&str>,
) -> (Option<String>, Option<ArtistStreamCatalog>) {
    let sp_id = known_spotify_id
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .or_else(|| kworb_index_id.filter(|s| !s.trim().is_empty()).map(str::to_string))
        .or_else(|| lookup_spotify_id_via_oauth(artist_name))
        .or_else(|| lookup_spotify_id_musicbrainz(artist_name))
        .or_else(|| lookup_spotify_id_wikidata(artist_name));

    let Some(id) = sp_id else {
        return (None, None);
    };

    let url = format!("https://kworb.net/spotify/artist/{id}_songs.html");
    let catalog = curl_get_text(&url, 10)
        .and_then(|html| parse_kworb_artist_songs(&html, &id, artist_name));
    (Some(id), catalog)
}

// ---------------------------------------------------------------------------
// YouTube Music fallback (exact viewCount by videoId or YTM song search)
// ---------------------------------------------------------------------------

fn fetch_ytm_video_views(video_id: &str) -> Option<u64> {
    let body = serde_json::json!({
        "context": {
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": "1.20240529.01.00",
                "hl": "en",
                "gl": "US"
            }
        },
        "videoId": video_id
    });
    let out = Command::new("curl")
        .args([
            "-sS",
            "--max-time",
            "8",
            "-X",
            "POST",
            "-H",
            "Content-Type: application/json",
            "-H",
            &format!("User-Agent: {UA}"),
            "-d",
            &body.to_string(),
            YTM_PLAYER_URL,
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let val: Value = serde_json::from_slice(&out.stdout).ok()?;
    val.pointer("/videoDetails/viewCount")
        .and_then(|v| {
            v.as_str()
                .and_then(|s| s.parse::<u64>().ok())
                .or_else(|| v.as_u64())
        })
        .filter(|&n| n > 0)
}

/// Fallback listen-count lookup via YouTube Music for songs not listed on
/// Spotify/Kworb (e.g., unreleased tracks, SoundCloud/YouTube exclusives, or
/// niche artists).
pub fn fetch_track_ytm_fallback(
    title: &str,
    artist: &str,
    source_id: Option<&str>,
) -> Option<SongStreams> {
    let ts = now_ts();
    if let Some(id) = source_id.filter(|s| !s.trim().is_empty()) {
        if let Some(views) = fetch_ytm_video_views(id.trim()) {
            return Some(SongStreams {
                plays: views,
                daily: None,
                source: StreamSource::YouTubeMusic,
                fetched_at: ts,
            });
        }
    }

    let clean_ar = clean_artist_name(artist);
    let q = if clean_ar.is_empty() {
        title.trim().to_string()
    } else {
        format!("{} {}", title.trim(), clean_ar)
    };
    if q.trim().is_empty() {
        return None;
    }
    let results = downloader::search_songs(&q).ok()?;
    let target_tk = names::title_key(title, artist);
    let target_rel = relaxed_title_key(title, artist);
    let mut best: u64 = 0;
    for r in results {
        if r.plays == 0 {
            continue;
        }
        let (rt, ra) = r.song_name();
        let artist_ok = clean_ar.is_empty() || names::same_artist(&ra, &clean_ar);
        if !artist_ok {
            continue;
        }
        let rtk = names::title_key(&rt, &ra);
        let rrel = relaxed_title_key(&rt, &ra);
        if (!target_tk.is_empty() && rtk == target_tk)
            || (!target_rel.is_empty() && rrel == target_rel)
        {
            best = best.max(r.plays);
        }
    }
    if best > 0 {
        Some(SongStreams {
            plays: best,
            daily: None,
            source: StreamSource::YouTubeMusic,
            fetched_at: ts,
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kworb_artist_songs_and_matches_diacritics_and_features() {
        let html = r#"
        <html><head><title>Yeat - Spotify Top Songs</title></head><body>
        <table><tbody>
        <tr><td class="text">Streams</td><td>10,991,086,880</td></tr>
        </tbody></table>
        <table class="addpos sortable"><tbody>
        <tr><td class="text"><div>* <a href="https://open.spotify.com/track/2YSzYUF3jWqb9YP9VXmpjE" target="_blank">IDGAF (feat. Yeat)</a></div></td><td>641,217,518</td><td>204,447</td></tr>
        <tr><td class="text"><div><a href="https://open.spotify.com/track/4Se3fXoHJkcraQzJXo2IYn" target="_blank">Monëy so big</a></div></td><td>529,086,345</td><td>258,977</td></tr>
        <tr><td class="text"><div><a href="https://open.spotify.com/track/2beD5W9IkefQ04IO39XF7w" target="_blank">My wrist (with Young Thug)</a></div></td><td>127,847,330</td><td>31,209</td></tr>
        <tr><td class="text"><div><a href="https://open.spotify.com/track/3sDhyDKFQ3X8FQSm2zy5Jo" target="_blank">Tëslas &amp; Rovers</a></div></td><td>22,978,258</td><td>10,814</td></tr>
        </tbody></table></body></html>
        "#;
        let cat = parse_kworb_artist_songs(html, "3qiHUAX7zY4Qnjx8TNUzVx", "Yeat").unwrap();
        assert_eq!(cat.artist_name, "Yeat");
        assert_eq!(cat.total_streams, Some(10_991_086_880));
        assert_eq!(cat.lookup_track("Money so big", "Yeat").unwrap().plays, 529_086_345);
        assert_eq!(cat.lookup_track("Monëy so big", "Yeat").unwrap().daily, Some(258_977));
        assert_eq!(cat.lookup_track("IDGAF", "Drake, Yeat").unwrap().plays, 641_217_518);
        assert_eq!(cat.lookup_track("My wrist", "Yeat").unwrap().plays, 127_847_330);
        assert_eq!(cat.lookup_track("Teslas & Rovers", "Yeat").unwrap().plays, 22_978_258);
        // Never confuses a remix with the original
        assert!(cat.lookup_track("Money so big (Remix)", "Yeat").is_none());
    }

    #[test]
    fn parses_kworb_artist_index_and_keeps_top_rank() {
        let html = r#"
        <tr><td class="text"><div><a href="/spotify/artist/3qiHUAX7zY4Qnjx8TNUzVx_songs.html">Yeat</a></div></td></tr>
        <tr><td class="text"><div><a href="/spotify/artist/06HL4z0CvFAxyc27GXpf02_songs.html">Taylor Swift</a></div></td></tr>
        <tr><td class="text"><div><a href="/spotify/artist/9999999999999999999999_songs.html">Yeat</a></div></td></tr>
        "#;
        let idx = parse_kworb_artist_index(html);
        assert_eq!(idx.get("yeat").map(String::as_str), Some("3qiHUAX7zY4Qnjx8TNUzVx"));
        assert_eq!(idx.get("taylorswift").map(String::as_str), Some("06HL4z0CvFAxyc27GXpf02"));
    }

    #[test]
    fn formats_plays_cleanly() {
        let sp = SongStreams {
            plays: 529_086_345,
            daily: Some(258_977),
            source: StreamSource::Spotify,
            fetched_at: 0,
        };
        assert_eq!(fmt_row_plays(&sp, false), "529M");
        assert_eq!(fmt_row_plays(&sp, true), "529,086,345");
        assert_eq!(fmt_now_playing(&sp, true), "▶ 529,086,345 Spotify");

        let sp_b = SongStreams {
            plays: 1_420_000_000,
            daily: None,
            source: StreamSource::Spotify,
            fetched_at: 0,
        };
        assert_eq!(fmt_row_plays(&sp_b, false), "1.42B");

        let yt = SongStreams {
            plays: 6_616_335,
            daily: None,
            source: StreamSource::YouTubeMusic,
            fetched_at: 0,
        };
        assert_eq!(fmt_row_plays(&yt, false), "6.6M YT");
        assert_eq!(fmt_now_playing(&yt, true), "▶ 6.6M YT");
    }
}
