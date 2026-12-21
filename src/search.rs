//! Song search, built the way Spotify and Apple Music search works:
//!
//! * **Catalog relevance first.** YouTube Music's keyless "Songs" search often misses the obvious
//!   hit ("video games" without Lana Del Rey's song). Deezer's catalog search ranks text
//!   relevance together with popularity and forgives typos, so its order is the backbone. Each
//!   catalog song is matched to the YouTube Music upload when the songs search found it; the
//!   rest stay catalog-only rows that resolve the best official audio when played.
//! * **Intent.** A query that names an artist ("drake") shows that artist as the top result and
//!   their most popular songs first, instead of whatever happens to contain the word. A query
//!   that names an album shows the album. Otherwise the best matching song is the top result.
//! * **Typeahead.** [`suggest`] returns query completions plus artists, songs and albums while
//!   the user types (YouTube Music's suggestion endpoint).

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    artist::{self, curl_get_text, url_encode_query, AlbumSummary},
    downloader::{
        edit_distance_le_one, extract_url_tracks, folded_words, has_strong_match, parse_play_count,
        query_token_matches, rank_and_dedupe_songs, search_soundcloud, soundcloud_page,
        unrequested_variant_penalty, upgrade_ytm_thumb, ytm_page, SearchResult, SongCursor,
        SongFilter, SongPage,
    },
    names,
};

const DEEZER_PAGE: usize = 40;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ArtistHit {
    pub name: String,
    #[serde(default)]
    pub picture: Option<String>,
    #[serde(default)]
    pub fans: u64,
    /// Deezer artist id (0 when unknown).
    #[serde(default)]
    pub id: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TopHit {
    Artist(ArtistHit),
    Song(SearchResult),
    Album(AlbumSummary),
}

/// First page of a search: everything the results page shows.
#[derive(Debug, Clone, Default)]
pub struct SearchPage {
    pub songs: Vec<SearchResult>,
    pub cursor: SongCursor,
    pub top: Option<TopHit>,
    pub artists: Vec<ArtistHit>,
    pub albums: Vec<AlbumSummary>,
}

// ----- catalog (Deezer) -----------------------------------------------------------------------

fn deezer_get(path: &str, query: &str, extra: &str) -> Option<Value> {
    let q = url_encode_query(query.trim());
    if q.is_empty() {
        return None;
    }
    let raw = curl_get_text(&format!("https://api.deezer.com/{path}?q={q}{extra}"), 7)?;
    let v: Value = serde_json::from_str(&raw).ok()?;
    v.get("error").is_none().then_some(v)
}

fn fmt_duration(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

/// A Deezer track object as a catalog-only search row.
fn parse_deezer_track(t: &Value) -> Option<SearchResult> {
    if t.get("readable").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let id = t.get("id")?.as_u64()?;
    let title = t.get("title")?.as_str()?.trim();
    let artist = t.pointer("/artist/name")?.as_str()?.trim();
    let secs = t.get("duration").and_then(Value::as_u64).unwrap_or(0);
    if title.is_empty() || artist.is_empty() || secs < 20 {
        return None;
    }
    let cover = t
        .pointer("/album/cover_medium")
        .or_else(|| t.pointer("/album/cover_big"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Some(SearchResult {
        id: format!("dz:{id}"),
        duration: fmt_duration(secs),
        uploader: artist.to_string(),
        channel: artist.to_string(),
        title: title.to_string(),
        thumbnail: cover,
        album: t.pointer("/album/title").and_then(Value::as_str).unwrap_or("").trim().to_string(),
        url: String::new(),
        plays: 0,
        official_audio: true,
        rank: t.get("rank").and_then(Value::as_u64).unwrap_or(0),
    })
}

fn deezer_tracks_from(v: &Value) -> Vec<SearchResult> {
    v.get("data")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(parse_deezer_track).collect())
        .unwrap_or_default()
}

/// One page of the catalog track search, and the index of the next page if there is one.
fn deezer_tracks(query: &str, index: usize) -> Option<(Vec<SearchResult>, Option<usize>)> {
    let v = deezer_get("search", query, &format!("&limit={DEEZER_PAGE}&index={index}"))?;
    let tracks = deezer_tracks_from(&v);
    let total = v.get("total").and_then(Value::as_u64).unwrap_or(0) as usize;
    let next = index + DEEZER_PAGE;
    Some((tracks, (v.get("next").is_some() && next < total.min(300)).then_some(next)))
}

fn deezer_artists(query: &str) -> Vec<ArtistHit> {
    let Some(v) = deezer_get("search/artist", query, "&limit=8") else { return Vec::new() };
    v.get("data")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|a| {
                    Some(ArtistHit {
                        name: a.get("name")?.as_str()?.trim().to_string(),
                        picture: a
                            .get("picture_big")
                            .or_else(|| a.get("picture_medium"))
                            .and_then(Value::as_str)
                            // Deezer's placeholder silhouette has an empty hash in its path.
                            .filter(|u| !u.contains("/artist//"))
                            .map(str::to_string),
                        fans: a.get("nb_fan").and_then(Value::as_u64).unwrap_or(0),
                        id: a.get("id").and_then(Value::as_u64).unwrap_or(0),
                    })
                })
                .filter(|a| !a.name.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// The artist's most popular songs, most played first.
fn deezer_artist_top(id: u64) -> Vec<SearchResult> {
    if id == 0 {
        return Vec::new();
    }
    curl_get_text(&format!("https://api.deezer.com/artist/{id}/top?limit=30"), 7)
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .map(|v| deezer_tracks_from(&v))
        .unwrap_or_default()
}

// ----- ranking ----------------------------------------------------------------------------------

/// Same recording: same cleaned title, same lead artist, close duration.
fn same_song(a: &SearchResult, b: &SearchResult) -> bool {
    let (ta, aa) = a.song_name();
    let (tb, ab) = b.song_name();
    let key = names::title_key(&ta, &aa);
    !key.is_empty()
        && key == names::title_key(&tb, &ab)
        && names::same_lead(&aa, &ab)
        && (a.seconds() == 0 || b.seconds() == 0 || crate::cache::duration_matches(a.seconds(), b.seconds()))
}

/// Dedupe key for a song across pages and sources.
pub fn song_key(r: &SearchResult) -> String {
    let (title, artist) = r.song_name();
    let lead = artist.split([',', '&']).next().unwrap_or("").to_string();
    format!("k:{}|{}", names::title_key(&title, &artist), names::norm(&lead))
}

/// Catalog rows take the matching YouTube Music upload (instant playback, real play counts);
/// returns the uploads no catalog row claimed.
fn attach_uploads(catalog: &mut [SearchResult], uploads: Vec<SearchResult>) -> Vec<SearchResult> {
    let mut left = Vec::new();
    for up in uploads {
        match catalog.iter_mut().find(|c| c.is_catalog() && same_song(c, &up)) {
            Some(c) => {
                c.id = up.id.clone();
                c.url = up.source_url();
                c.plays = up.plays;
                if c.thumbnail.is_empty() {
                    c.thumbnail = up.thumbnail.clone();
                }
            }
            None => left.push(up),
        }
    }
    left
}

/// How well a row answers the query: 0 = every word matches title/artist and it's the version
/// asked for, 1 = every word matches but it's an unrequested variant (live, remix, cover…),
/// 2 = some words match, 3 = nothing does (catalog fuzziness or typos).
fn tier(r: &SearchResult, q_tokens: &[String], q_folded: &str) -> u8 {
    if q_tokens.is_empty() {
        return 0;
    }
    let (title, artist) = r.song_name();
    let both = format!("{title} {artist}");
    let words = folded_words(&both);
    let norm = names::norm(&both);
    let matched = q_tokens.iter().filter(|t| query_token_matches(t, &words, &norm)).count();
    if matched == q_tokens.len() {
        u8::from(unrequested_variant_penalty(r, q_folded) > 0)
    } else {
        let album_words = folded_words(&r.album);
        let album_norm = names::norm(&r.album);
        let any = matched > 0 || q_tokens.iter().any(|t| query_token_matches(t, &album_words, &album_norm));
        if any { 2 } else { 3 }
    }
}

/// Orders one page: catalog rows (already in relevance × popularity order) and loose uploads,
/// grouped by how well they answer the query. Within a group, catalog order wins, then the
/// uploads' own score. Removes repeats of the same recording.
fn merge_rank(query: &str, catalog: Vec<SearchResult>, uploads: Vec<SearchResult>) -> Vec<SearchResult> {
    let q_tokens: Vec<String> = folded_words(query);
    let q_folded = names::fold_str(query);
    let uploads = rank_and_dedupe_songs(query, uploads.into_iter().enumerate().collect());
    let mut rows: Vec<(u8, usize, SearchResult)> = Vec::new();
    for (i, r) in catalog.into_iter().enumerate() {
        rows.push((tier(&r, &q_tokens, &q_folded), i, r));
    }
    let base = rows.len();
    for (i, r) in uploads.into_iter().enumerate() {
        // Unofficial uploads that don't even contain the words are noise next to a catalog.
        let t = tier(&r, &q_tokens, &q_folded);
        if t == 3 && base > 0 {
            continue;
        }
        rows.push((t, base + i, r));
    }
    let normalized = names::norm(query);
    rows.sort_by_cached_key(|(t, i, r)| {
        // Preserve the catalog's leading hit for a likely typo, ahead of obscure
        // literal matches (e.g. "bohemian rapsody").
        let close_hit = *i == 0 && popular_title(r, &normalized);
        (*t, !(close_hit || matches_title(r, &normalized)), *i)
    });
    dedupe(rows.into_iter().map(|(_, _, r)| r))
}

fn dedupe(rows: impl IntoIterator<Item = SearchResult>) -> Vec<SearchResult> {
    let mut out: Vec<SearchResult> = Vec::new();
    let mut ids = HashSet::new();
    for r in rows {
        if !ids.insert(r.id.clone()) {
            continue;
        }
        if out.iter().any(|o| o.source_label() == r.source_label() && same_song(o, &r)) {
            continue;
        }
        out.push(r);
    }
    out
}

/// Whether the query is just this artist's name (allowing a typo or a missing "the").
fn names_artist(query: &str, name: &str) -> bool {
    let strip = |s: &str| {
        let n = names::norm(s);
        n.strip_prefix("the").filter(|r| r.len() >= 3).map(str::to_string).unwrap_or(n)
    };
    let (q, n) = (strip(query), strip(name));
    !q.is_empty() && (q == n || (q.chars().count() >= 6 && edit_distance_le_one(&q, &n)))
}

fn matches_title(r: &SearchResult, q: &str) -> bool {
    let (title, artist) = r.song_name();
    let t = names::norm(&title);
    let a = names::norm(&artist);
    q == t || q == names::title_key(&title, &artist) || q == format!("{a}{t}") || q == format!("{t}{a}")
}

fn popular_title(r: &SearchResult, q: &str) -> bool {
    r.rank >= 300_000 && (matches_title(r, q)
        || (q.chars().count() >= 7 && edit_distance_le_one(q, &names::norm(&r.song_name().0))))
}

/// Picks what the query is about. Returns the top result and, for an artist, that artist.
fn intent(
    query: &str,
    songs: &[SearchResult],
    artists: &[ArtistHit],
    albums: &[AlbumSummary],
) -> (Option<TopHit>, Option<ArtistHit>) {
    let q_norm = names::norm(query);
    let title_hit = songs.iter().take(3).any(|s| popular_title(s, &q_norm));
    if let Some(a) = artists.first().filter(|a| names_artist(query, &a.name)) {
        // "Believer" names a tiny artist and a huge song: the song wins.
        if a.fans >= 50_000 || !title_hit {
            return (Some(TopHit::Artist(a.clone())), Some(a.clone()));
        }
    }
    let album_query = folded_words(query).iter().any(|w| w == "album" || w == "ep");
    let q_album = names::norm(&query.replace("album", "").replace("Album", ""));
    if let Some(al) = albums.iter().take(3).find(|al| {
        let t = names::norm(&al.title);
        let a = names::norm(&al.artist);
        t == q_norm
            || (album_query && t == q_album)
            || q_norm == format!("{a}{t}")
            || q_norm == format!("{t}{a}")
    }) {
        let song_match = songs.iter().take(3).any(|s| matches_title(s, &q_norm));
        if album_query || (!title_hit && (!song_match || al.track_count >= 5)) {
            return (Some(TopHit::Album(al.clone())), None);
        }
    }
    (songs.first().cloned().map(TopHit::Song), None)
}

/// The artist's popular songs first (catalog popularity), then the rest of the results.
fn artist_first(top: Vec<SearchResult>, rest: Vec<SearchResult>, artist: &str) -> Vec<SearchResult> {
    let (mine, others): (Vec<_>, Vec<_>) = rest.into_iter().partition(|r| names::same_artist(&r.song_name().1, artist));
    dedupe(top.into_iter().chain(mine).chain(others))
}

// ----- entry points -----------------------------------------------------------------------------

/// The first page of results for `query`.
pub fn search(query: &str) -> Result<SearchPage, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(SearchPage::default());
    }
    if q.starts_with("http://") || q.starts_with("https://") {
        return Ok(SearchPage { songs: extract_url_tracks(q)?, ..Default::default() });
    }
    let (yt, catalog, artists, albums) = std::thread::scope(|s| {
        let yt = s.spawn(|| ytm_page(q, None));
        let catalog = s.spawn(|| deezer_tracks(q, 0));
        let artists = s.spawn(|| deezer_artists(q));
        let albums = s.spawn(|| artist::search_albums(q).unwrap_or_default());
        (
            yt.join().unwrap_or_else(|_| Err("search thread panicked".into())),
            catalog.join().ok().flatten(),
            artists.join().unwrap_or_default(),
            albums.join().unwrap_or_default(),
        )
    });
    let yt_err = yt.as_ref().err().cloned();
    let (uploads, youtube) = yt.unwrap_or_default();
    let (mut catalog, deezer) = catalog.unwrap_or_default();

    let (top, artist) = intent(q, &catalog, &artists, &albums);
    let mut popular = match &artist {
        Some(a) => deezer_artist_top(a.id),
        None => Vec::new(),
    };
    let mut uploads = attach_uploads(&mut popular, uploads);
    uploads = attach_uploads(&mut catalog, uploads);
    let mut songs = merge_rank(q, catalog, uploads);
    if let Some(a) = &artist {
        songs = artist_first(popular, songs, &a.name);
    }

    let mut soundcloud = Some(0);
    if !has_strong_match(q, &songs) {
        match search_soundcloud(q, 12) {
            Ok(sc) => {
                soundcloud = (sc.len() >= 12).then_some(12);
                let sc = rank_and_dedupe_songs(q, sc.into_iter().enumerate().collect());
                songs = dedupe(songs.into_iter().chain(sc));
            }
            Err(err) if songs.is_empty() => return Err(yt_err.unwrap_or(err)),
            Err(_) => {}
        }
    }
    if songs.is_empty() && artists.is_empty() && albums.is_empty() {
        if let Some(err) = yt_err {
            return Err(err);
        }
    }

    // The top result for a song is the first row, so it carries the upload if one was found.
    let top = match top {
        Some(TopHit::Song(_)) | None => songs.first().cloned().map(TopHit::Song),
        other => other,
    };
    let q_tokens = folded_words(q);
    let artists = artists
        .into_iter()
        .filter(|a| {
            let words = folded_words(&a.name);
            let norm = names::norm(&a.name);
            q_tokens.iter().any(|t| query_token_matches(t, &words, &norm))
        })
        .take(8)
        .collect();
    Ok(SearchPage { songs, cursor: SongCursor { youtube, soundcloud, deezer }, top, artists, albums })
}

/// Keys of rows already shown, so later pages don't repeat them (by id and by recording).
pub fn seen_keys<'a>(rows: impl IntoIterator<Item = &'a SearchResult>) -> HashSet<String> {
    let mut seen = HashSet::new();
    for r in rows {
        seen.insert(r.id.clone());
        seen.insert(song_key(r));
    }
    seen
}

/// A page can overlap earlier results or contain no matches for a narrow filter.
/// Look ahead one extra page at most per scroll, keeping the visible order stable.
pub fn more_songs(query: &str, mut cursor: SongCursor, filter: SongFilter, mut seen: HashSet<String>) -> Result<SongPage, String> {
    let mut fresh = Vec::new();
    for _ in 0..2 {
        if !filter.can_fetch(&cursor) {
            break;
        }
        match next_page(query, cursor.clone(), filter) {
            Ok((songs, next)) => {
                cursor = next;
                fresh.extend(songs.into_iter().filter(|s| {
                    let key = song_key(s);
                    let new = !seen.contains(&s.id) && !seen.contains(&key);
                    seen.insert(s.id.clone());
                    seen.insert(key);
                    new
                }));
                if fresh.iter().any(|song| filter.matches(song)) {
                    break;
                }
            }
            Err(_) if !fresh.is_empty() => break,
            Err(e) => return Err(e),
        }
    }
    Ok((fresh, cursor))
}

/// Fetch only providers relevant to the active filter. Keep the other cursors intact.
fn next_page(query: &str, mut cursor: SongCursor, filter: SongFilter) -> Result<SongPage, String> {
    let mut catalog = Vec::new();
    let mut uploads = Vec::new();
    let mut error = None;
    if filter != SongFilter::SoundCloud {
        if let Some(index) = cursor.deezer.filter(|_| filter != SongFilter::YouTube) {
            match deezer_tracks(query, index) {
                Some((tracks, next)) => {
                    cursor.deezer = next;
                    catalog = tracks;
                }
                None => cursor.deezer = None,
            }
        }
        if let Some(token) = &cursor.youtube {
            match ytm_page(query, Some(token)) {
                Ok((songs, next)) => {
                    cursor.youtube = next;
                    uploads.extend(songs);
                }
                Err(e) => error = Some(e),
            }
        }
    }
    if filter != SongFilter::YouTube {
        if let Some(offset) = cursor.soundcloud {
            match soundcloud_page(query, offset, 16) {
                Ok(songs) => {
                    cursor.soundcloud = (songs.len() >= 16).then_some(offset + 16);
                    uploads.extend(songs);
                }
                Err(e) => error = Some(e),
            }
        }
    }
    if catalog.is_empty() && uploads.is_empty() {
        if let Some(err) = error {
            return Err(err);
        }
    }
    let uploads = attach_uploads(&mut catalog, uploads);
    Ok((merge_rank(query, catalog, uploads), cursor))
}

// ----- typeahead --------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum SuggestEntity {
    Artist { name: String, thumb: String },
    Song(SearchResult),
    Album { title: String, artist: String, year: String, thumb: String },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Suggestions {
    /// Completed queries ("lana del rey young and beautiful").
    pub queries: Vec<String>,
    pub entities: Vec<SuggestEntity>,
}

fn runs_text(v: Option<&Value>) -> String {
    v.and_then(|v| v.get("runs"))
        .and_then(Value::as_array)
        .map(|runs| runs.iter().filter_map(|r| r.get("text").and_then(Value::as_str)).collect())
        .unwrap_or_default()
}

fn parse_suggest_item(r: &Value) -> Option<SuggestEntity> {
    let cols = r.get("flexColumns")?.as_array()?;
    let col = |i: usize| runs_text(cols.get(i).and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text")));
    let title = col(0).trim().to_string();
    if title.is_empty() {
        return None;
    }
    let subtitle = col(1);
    let parts: Vec<String> = subtitle.split(" • ").map(|p| p.trim().to_string()).collect();
    let thumb = r
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
        .and_then(Value::as_array)
        .and_then(|a| a.last())
        .and_then(|t| t.get("url"))
        .and_then(Value::as_str)
        .map(upgrade_ytm_thumb)
        .unwrap_or_default();
    let page_type = r
        .pointer("/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType")
        .and_then(Value::as_str);
    match page_type {
        Some("MUSIC_PAGE_TYPE_ARTIST") => return Some(SuggestEntity::Artist { name: title, thumb }),
        Some("MUSIC_PAGE_TYPE_ALBUM") => {
            // "Album • Lana Del Rey • 2012", "EP • …", "Single • …"
            let artist = parts.get(1).cloned().unwrap_or_default();
            let year = parts.get(2).cloned().unwrap_or_default();
            return Some(SuggestEntity::Album { title, artist, year, thumb });
        }
        Some(_) => return None,
        None => {}
    }
    let watch = r.pointer("/navigationEndpoint/watchEndpoint")?;
    let kind = watch
        .pointer("/watchEndpointMusicSupportedConfigs/watchEndpointMusicConfig/musicVideoType")
        .and_then(Value::as_str)?;
    // Official audio only, like the rest of search.
    if kind != "MUSIC_VIDEO_TYPE_ATV" {
        return None;
    }
    let id = watch.get("videoId")?.as_str()?.to_string();
    // "Song • Lana Del Rey • 649M plays"
    let artist = parts.get(1).cloned().unwrap_or_default();
    let plays = parts.iter().map(|p| parse_play_count(p)).max().unwrap_or(0);
    Some(SuggestEntity::Song(SearchResult {
        url: format!("https://music.youtube.com/watch?v={id}"),
        id,
        duration: String::new(),
        uploader: crate::cache::clean_artist_name(&artist),
        channel: artist,
        title,
        thumbnail: thumb,
        album: String::new(),
        plays,
        official_audio: true,
        rank: 0,
    }))
}

pub(crate) fn parse_suggestions(doc: &Value) -> Suggestions {
    let mut out = Suggestions::default();
    let sections = doc.get("contents").and_then(Value::as_array).cloned().unwrap_or_default();
    for section in &sections {
        let Some(items) = section.pointer("/searchSuggestionsSectionRenderer/contents").and_then(Value::as_array) else {
            continue;
        };
        for item in items {
            if let Some(s) = item.get("searchSuggestionRenderer") {
                let q = runs_text(s.get("suggestion")).trim().to_string();
                if !q.is_empty() && !out.queries.contains(&q) {
                    out.queries.push(q);
                }
            } else if let Some(entity) = item.get("musicResponsiveListItemRenderer").and_then(parse_suggest_item) {
                out.entities.push(entity);
            }
        }
    }
    out
}

/// Typeahead for a partial query. Network: one small request (~100–300 ms).
pub fn suggest(input: &str) -> Suggestions {
    let q = input.trim();
    if q.is_empty() || q.starts_with("http") {
        return Suggestions::default();
    }
    let body = serde_json::json!({
        "context": {"client": {"clientName": "WEB_REMIX", "clientVersion": "1.20250101.01.00", "hl": "en", "gl": "US"}},
        "input": q,
    })
    .to_string();
    let Ok(out) = crate::proc::cmd("curl")
        .args([
            "-sL", "--max-time", "5", "-X", "POST",
            "-H", "Content-Type: application/json",
            "-H", "Origin: https://music.youtube.com",
            "-H", "Referer: https://music.youtube.com/",
            "-A", "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/120.0.0.0 Safari/537.36",
            "--data-raw", &body,
            "https://music.youtube.com/youtubei/v1/music/get_search_suggestions?prettyPrint=false",
        ])
        .output()
    else {
        return Suggestions::default();
    };
    serde_json::from_slice::<Value>(&out.stdout).map(|d| parse_suggestions(&d)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn song(id: &str, title: &str, artist: &str, secs: u64, rank: u64) -> SearchResult {
        SearchResult {
            id: id.into(),
            duration: fmt_duration(secs),
            uploader: artist.into(),
            channel: artist.into(),
            title: title.into(),
            thumbnail: String::new(),
            album: String::new(),
            url: if id.starts_with("dz:") { String::new() } else { format!("https://music.youtube.com/watch?v={id}") },
            plays: 0,
            official_audio: true,
            rank,
        }
    }

    #[test]
    fn catalog_rows_play_through_audiosearch_until_matched() {
        let mut catalog = vec![song("dz:1", "Video Games", "Lana Del Rey", 282, 495_044)];
        assert_eq!(catalog[0].source_url(), "audiosearch:");
        assert_eq!(catalog[0].source_id(), None);
        assert!(!SongFilter::YouTube.matches(&catalog[0]));
        let left = attach_uploads(&mut catalog, vec![song("abc", "Video Games", "Lana Del Rey", 281, 0), song("zzz", "Kingdom Hearts", "Video Games Live", 220, 0)]);
        assert_eq!(catalog[0].id, "abc");
        assert!(SongFilter::YouTube.matches(&catalog[0]));
        assert_eq!(catalog[0].source_id(), Some("abc"));
        assert_eq!(left.len(), 1);
    }

    #[test]
    fn exact_title_beats_longer_catalog_match() {
        for query in ["Halo", "Beyonce Halo", "Halo Beyonce"] {
            let catalog = vec![
                song("dz:1", "Halo Again", "Beyonce", 210, 900_000),
                song("dz:2", "Halo", "Beyonce", 220, 800_000),
            ];
            assert_eq!(merge_rank(query, catalog, vec![])[0].title, "Halo");
        }
    }

    #[test]
    fn searched_song_comes_first_even_when_uploads_are_noise() {
        // YouTube Music's keyless songs search for "video games" (real order, Dec 2026).
        let uploads = vec![
            song("a", "Kingdom Hearts", "Video Games Live", 220, 0),
            song("b", "Cinnamon Girl", "Lana Del Rey", 301, 0),
            song("c", "Video Games", "The Baseballs", 171, 0),
        ];
        let catalog = vec![
            song("dz:1", "Video Games", "Lana Del Rey", 282, 495_044),
            song("dz:2", "Videogames", "Nasty Kasty", 222, 100_000),
            song("dz:3", "Video Games (Radio Edit)", "Lana Del Rey", 242, 397_311),
        ];
        let ranked = merge_rank("video games", catalog, uploads);
        assert_eq!(ranked[0].title, "Video Games");
        assert_eq!(ranked[0].uploader, "Lana Del Rey");
        // Uploads that don't contain the words are dropped next to a catalog.
        assert!(!ranked.iter().any(|r| r.title == "Cinnamon Girl"));
        let baseballs = ranked.iter().position(|r| r.uploader == "The Baseballs").unwrap();
        assert!(baseballs > 0);
        // The radio edit is a variant nobody asked for: after the plain matches.
        let edit = ranked.iter().position(|r| r.title.contains("Radio Edit")).unwrap();
        assert!(edit > baseballs);
    }

    #[test]
    fn artist_queries_pick_the_artist_unless_a_big_song_has_that_name() {
        let drake = ArtistHit { name: "Drake".into(), fans: 30_000_000, id: 1, picture: None };
        let songs = vec![song("dz:1", "I'm Spent", "Drake", 145, 800_000)];
        assert!(matches!(intent("drake", &songs, &[drake.clone()], &[]).0, Some(TopHit::Artist(_))));
        assert!(matches!(intent("the weeknd", &[], &[ArtistHit { name: "The Weeknd".into(), fans: 9_000_000, id: 2, picture: None }], &[]).0, Some(TopHit::Artist(_))));
        // Typo in a long name.
        assert!(names_artist("lana del ray", "Lana Del Rey"));
        assert!(!names_artist("yeat", "Yeah"));

        let tiny = ArtistHit { name: "Believer".into(), fans: 900, id: 3, picture: None };
        let hit = vec![song("dz:2", "Believer", "Imagine Dragons", 204, 900_000)];
        match intent("believer", &hit, &[tiny], &[]).0 {
            Some(TopHit::Song(s)) => assert_eq!(s.uploader, "Imagine Dragons"),
            other => panic!("expected the song, got {other:?}"),
        }
        // "the weeknd blinding lights" is a song query.
        let wk = ArtistHit { name: "The Weeknd".into(), fans: 9_000_000, id: 2, picture: None };
        let bl = vec![song("dz:4", "Blinding Lights", "The Weeknd", 200, 984_833)];
        assert!(matches!(intent("the weeknd blinding lights", &bl, &[wk], &[]).0, Some(TopHit::Song(_))));
    }

    #[test]
    fn likely_typo_beats_an_obscure_artist_and_literal_cover() {
        let q = "bohemian rapsody";
        let artist = ArtistHit { name: q.into(), fans: 30, id: 1, picture: None };
        let songs = vec![
            song("dz:1", "Bohemian Rhapsody", "Queen", 354, 958_949),
            song("dz:2", "Bohemian Rapsody", "Vocal Six", 354, 50_000),
        ];
        assert!(matches!(intent(q, &songs, &[artist], &[]).0, Some(TopHit::Song(_))));
        assert_eq!(merge_rank(q, songs, vec![])[0].uploader, "Queen");
    }

    #[test]
    fn album_queries_pick_the_album() {
        let album = AlbumSummary {
            id: 1,
            title: "OK Computer".into(),
            artist: "Radiohead".into(),
            record_type: "album".into(),
            release_year: "1997".into(),
            track_count: 12,
            cover_url: None,
        };
        let songs = vec![song("dz:1", "Paranoid Android", "Radiohead", 383, 700_000)];
        assert!(matches!(intent("ok computer", &songs, &[], &[album.clone()]).0, Some(TopHit::Album(_))));
        assert!(matches!(intent("radiohead ok computer", &songs, &[], &[album]).0, Some(TopHit::Album(_))));
    }

    #[test]
    fn artist_results_put_popular_songs_first() {
        let top = vec![song("dz:9", "Summertime Sadness", "Lana Del Rey", 265, 900_000)];
        let rest = vec![
            song("x", "Lies (feat. Lana Del Rey)", "Zach Bryan", 220, 0),
            song("y", "Crazy For You", "Lana Del Rey", 224, 0),
            song("dz:9", "Summertime Sadness", "Lana Del Rey", 265, 900_000),
        ];
        let out = artist_first(top, rest, "Lana Del Rey");
        let titles: Vec<_> = out.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(titles, ["Summertime Sadness", "Crazy For You", "Lies (feat. Lana Del Rey)"]);
    }

    #[test]
    fn parses_typeahead() {
        let doc = json!({"contents": [
            {"searchSuggestionsSectionRenderer": {"contents": [
                {"searchSuggestionRenderer": {"suggestion": {"runs": [{"text": "lana del"}, {"text": " rey"}]}}},
                {"searchSuggestionRenderer": {"suggestion": {"runs": [{"text": "lana del rey born to die"}]}}}
            ]}},
            {"searchSuggestionsSectionRenderer": {"contents": [
                {"musicResponsiveListItemRenderer": {
                    "flexColumns": [
                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Lana Del Rey"}]}}},
                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "274M monthly audience"}]}}}
                    ],
                    "navigationEndpoint": {"browseEndpoint": {"browseId": "UC1", "browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": "MUSIC_PAGE_TYPE_ARTIST"}}}}
                }},
                {"musicResponsiveListItemRenderer": {
                    "flexColumns": [
                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Young And Beautiful"}]}}},
                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Song"}, {"text": " • "}, {"text": "Lana Del Rey"}, {"text": " • "}, {"text": "649M plays"}]}}}
                    ],
                    "navigationEndpoint": {"watchEndpoint": {"videoId": "mjcX-5lKdeg", "watchEndpointMusicSupportedConfigs": {"watchEndpointMusicConfig": {"musicVideoType": "MUSIC_VIDEO_TYPE_ATV"}}}}
                }},
                {"musicResponsiveListItemRenderer": {
                    "flexColumns": [
                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Video Games (Official Video)"}]}}},
                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Video • Lana Del Rey"}]}}}
                    ],
                    "navigationEndpoint": {"watchEndpoint": {"videoId": "v", "watchEndpointMusicSupportedConfigs": {"watchEndpointMusicConfig": {"musicVideoType": "MUSIC_VIDEO_TYPE_OMV"}}}}
                }}
            ]}}
        ]});
        let s = parse_suggestions(&doc);
        assert_eq!(s.queries, ["lana del rey", "lana del rey born to die"]);
        assert_eq!(s.entities.len(), 2);
        assert!(matches!(&s.entities[0], SuggestEntity::Artist { name, .. } if name == "Lana Del Rey"));
        match &s.entities[1] {
            SuggestEntity::Song(r) => {
                assert_eq!((r.title.as_str(), r.uploader.as_str(), r.plays), ("Young And Beautiful", "Lana Del Rey", 649_000_000));
                assert_eq!(r.id, "mjcX-5lKdeg");
            }
            other => panic!("{other:?}"),
        }
    }

    /// Hits the network: `cargo test -- --ignored search_live --nocapture`.
    #[test]
    #[ignore]
    fn search_live() {
        for q in ["video games", "drake", "blinding light", "the weeknd blinding lights", "bohemian rapsody", "ok computer", "yeat", "espresso"] {
            let page = search(q).expect("search");
            let top = match &page.top {
                Some(TopHit::Artist(a)) => format!("artist {}", a.name),
                Some(TopHit::Song(s)) => format!("song {} — {}", s.title, s.uploader),
                Some(TopHit::Album(a)) => format!("album {} — {}", a.title, a.artist),
                None => "none".into(),
            };
            println!("== {q}: top {top}");
            match q {
                "drake" | "yeat" => assert_eq!(top.to_lowercase(), format!("artist {q}")),
                "the weeknd blinding lights" | "blinding light" => assert_eq!(top, "song Blinding Lights — The Weeknd"),
                "bohemian rapsody" => assert_eq!(top, "song Bohemian Rhapsody — Queen"),
                "ok computer" => assert_eq!(top.to_lowercase(), "album ok computer — radiohead"),
                _ => {}
            }
            for r in page.songs.iter().take(6) {
                println!("   {} — {} [{}] {}", r.title, r.uploader, r.duration, if r.is_catalog() { "catalog" } else { &r.id });
            }
        }
    }
}
