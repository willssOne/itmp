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
//! * **Typeahead.** [`suggest`] returns music-only artists, songs and albums from Deezer's
//!   catalog while the user types, complete with artwork for the dropdown.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    artist::{self, curl_get_text, url_encode_query, AlbumSummary},
    downloader::{
        edit_distance_le_one, extract_url_tracks, folded_words, has_strong_match,
        query_token_matches, rank_and_dedupe_songs, search_soundcloud, soundcloud_page,
        unrequested_variant_penalty, ytm_page, SearchResult, SongCursor, SongFilter, SongPage,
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
    if !has_strong_match(q, &songs) && !half_typed_match(q, &songs) {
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

/// Whether a popular song already answers a query whose last word isn't finished ("blinding li"):
/// no need for the slow SoundCloud search then.
fn half_typed_match(query: &str, songs: &[SearchResult]) -> bool {
    let tokens = folded_words(query);
    let wanted = names::fold_str(query);
    !tokens.is_empty()
        && songs.iter().take(3).any(|r| {
            let (title, artist) = r.song_name();
            (r.plays >= 1_000 || r.rank >= 200_000)
                && unrequested_variant_penalty(r, &wanted) == 0
                && suggest_matches(&tokens, &format!("{title} {artist}"))
        })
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
    Album { id: u64, title: String, artist: String, year: String, thumb: String },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Suggestions {
    pub entities: Vec<SuggestEntity>,
}

impl Suggestions {
    /// The suggestions that still fit `input`, so the list stays up while newer ones load.
    pub fn fitting<'a>(&'a self, input: &str) -> impl Iterator<Item = &'a SuggestEntity> {
        let tokens = folded_words(input);
        self.entities.iter().filter(move |e| {
            !tokens.is_empty()
                && match e {
                    SuggestEntity::Artist { name, .. } => suggest_matches(&tokens, name),
                    SuggestEntity::Song(r) => {
                        let (title, artist) = r.song_name();
                        suggest_matches(&tokens, &format!("{title} {artist}"))
                    }
                    SuggestEntity::Album { title, artist, .. } => suggest_matches(&tokens, &format!("{title} {artist}")),
                }
        })
    }
}

impl TopHit {
    /// Artwork of the hit, and whether it is an artist photo.
    pub fn art(&self) -> Option<(&str, bool)> {
        match self {
            TopHit::Artist(a) => a.picture.as_deref().map(|u| (u, true)),
            TopHit::Song(r) => Some((r.thumbnail.as_str(), false)),
            TopHit::Album(a) => a.cover_url.as_deref().map(|u| (u, false)),
        }
        .filter(|(u, _)| !u.is_empty())
    }
}

/// Typeahead match: partial words ("wee" → "weeknd") and one-letter typos ("rapsody" → "rhapsody").
fn suggest_token_matches(token: &str, words: &[String], norm: &str) -> bool {
    !token.is_empty()
        && (words.iter().any(|w| w.starts_with(token)) || query_token_matches(token, words, norm))
}

fn suggest_matches(tokens: &[String], text: &str) -> bool {
    let words = folded_words(text);
    let norm = names::norm(text);
    tokens.iter().all(|t| suggest_token_matches(t, &words, &norm))
}

fn deezer_suggest_artist(a: &Value) -> Option<ArtistHit> {
    let name = a.get("name")?.as_str()?.trim().to_string();
    if name.is_empty() {
        return None;
    }
    Some(ArtistHit {
        name,
        picture: a
            .get("picture_medium")
            .or_else(|| a.get("picture_big"))
            .and_then(Value::as_str)
            .filter(|u| !u.contains("/artist//"))
            .map(str::to_string),
        fans: a.get("nb_fan").and_then(Value::as_u64).unwrap_or(0),
        id: a.get("id").and_then(Value::as_u64).unwrap_or(0),
    })
}

fn deezer_suggest_album(a: &Value) -> Option<AlbumSummary> {
    let id = a.get("id")?.as_u64()?;
    let title = a.get("title")?.as_str()?.trim().to_string();
    if title.is_empty() {
        return None;
    }
    Some(AlbumSummary {
        id,
        title,
        artist: a.pointer("/artist/name").and_then(Value::as_str).unwrap_or("").trim().to_string(),
        record_type: a.get("record_type").and_then(Value::as_str).unwrap_or("album").to_ascii_lowercase(),
        release_year: a.get("release_date").and_then(Value::as_str).unwrap_or("").chars().take(4).collect(),
        track_count: a.get("nb_tracks").and_then(Value::as_u64).unwrap_or(0) as usize,
        cover_url: a
            .get("cover_medium")
            .or_else(|| a.get("cover_big"))
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

/// Turns Deezer typeahead results into music-only suggestions relevant to `query`.
fn suggestions_from(query: &str, tracks: Vec<SearchResult>, artists: Vec<ArtistHit>, albums: Vec<AlbumSummary>) -> Suggestions {
    let tokens = folded_words(query);
    if tokens.is_empty() {
        return Suggestions::default();
    }
    let q_norm = names::norm(query);

    let mut artist_names = HashSet::new();
    let mut artists: Vec<ArtistHit> = artists
        .into_iter()
        .filter(|a| suggest_matches(&tokens, &a.name))
        .filter(|a| artist_names.insert(names::norm(&a.name)))
        .collect();
    // Deezer's artist search can surface tiny tracks/namesakes; prefer the biggest match.
    artists.sort_by(|a, b| b.fans.cmp(&a.fans));

    let mut track_ids = HashSet::new();
    let mut track_keys = HashSet::new();
    let mut songs: Vec<SearchResult> = tracks
        .into_iter()
        .filter(|r| {
            let (title, artist) = r.song_name();
            suggest_matches(&tokens, &format!("{title} {artist}"))
        })
        .filter(|r| track_ids.insert(r.id.clone()) && track_keys.insert(song_key(r)))
        .collect();
    songs.truncate(3);

    let mut album_keys = HashSet::new();
    let mut albums: Vec<AlbumSummary> = albums
        .into_iter()
        .filter(|a| suggest_matches(&tokens, &format!("{} {}", a.title, a.artist)))
        .filter(|a| album_keys.insert(format!("{}|{}", names::norm(&a.artist), names::norm(&a.title))))
        .collect();
    albums.truncate(2);

    // An artist only headlines when it is a substantial match; otherwise songs answer the query.
    let has_other = !songs.is_empty() || !albums.is_empty();
    let artist = artists.into_iter().next().filter(|a| {
        a.fans >= 10_000 || (!has_other && names::norm(&a.name) == q_norm)
    });
    let leading = artist.as_ref().is_some_and(|a| a.fans >= 50_000 && query.trim().chars().count() >= 2);

    let mut entities = Vec::new();
    if leading {
        if let Some(a) = &artist {
            entities.push(SuggestEntity::Artist { name: a.name.clone(), thumb: a.picture.clone().unwrap_or_default() });
        }
    }
    entities.extend(songs.into_iter().map(SuggestEntity::Song));
    entities.extend(albums.into_iter().map(|a| SuggestEntity::Album {
        id: a.id,
        title: a.title,
        artist: a.artist,
        year: a.release_year,
        thumb: a.cover_url.unwrap_or_default(),
    }));
    if !leading {
        if let Some(a) = artist {
            entities.push(SuggestEntity::Artist { name: a.name, thumb: a.picture.unwrap_or_default() });
        }
    }
    Suggestions { entities }
}

/// Typeahead for a partial query. Network: three small Deezer catalog queries in parallel.
pub fn suggest(input: &str) -> Suggestions {
    let q = input.trim();
    if q.is_empty() || q.starts_with("http") || q.starts_with("spotify:") {
        return Suggestions::default();
    }
    let (tracks, artists, albums) = std::thread::scope(|s| {
        let tracks = s.spawn(|| {
            deezer_get("search", q, "&limit=10")
                .map(|v| deezer_tracks_from(&v))
                .unwrap_or_default()
        });
        let artists = s.spawn(|| {
            deezer_get("search/artist", q, "&limit=6")
                .and_then(|v| v.get("data").and_then(Value::as_array).cloned())
                .map(|arr| arr.iter().filter_map(deezer_suggest_artist).collect())
                .unwrap_or_default()
        });
        let albums = s.spawn(|| {
            deezer_get("search/album", q, "&limit=6")
                .and_then(|v| v.get("data").and_then(Value::as_array).cloned())
                .map(|arr| arr.iter().filter_map(deezer_suggest_album).collect())
                .unwrap_or_default()
        });
        (
            tracks.join().unwrap_or_default(),
            artists.join().unwrap_or_default(),
            albums.join().unwrap_or_default(),
        )
    });
    suggestions_from(q, tracks, artists, albums)
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn a_popular_song_answers_a_half_typed_query() {
        let hit = [song("dz:1", "Blinding Lights", "The Weeknd", 200, 990_000)];
        assert!(half_typed_match("blinding li", &hit));
        assert!(half_typed_match("weeknd blin", &hit));
        assert!(!half_typed_match("blinding li demo", &hit));
        // Obscure songs still get the SoundCloud search.
        assert!(!half_typed_match("blinding li", &[song("dz:2", "Blinding Lights", "Someone", 200, 900)]));
        assert!(!half_typed_match("blinding li", &[song("dz:3", "Blinding Lights (Nightcore)", "Someone", 200, 300_000)]));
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

    fn artist(name: &str, fans: u64, picture: &str) -> ArtistHit {
        ArtistHit { name: name.into(), picture: (!picture.is_empty()).then(|| picture.into()), fans, id: 0 }
    }

    fn album(title: &str, artist: &str, year: &str, cover: &str) -> AlbumSummary {
        AlbumSummary {
            id: 1,
            title: title.into(),
            artist: artist.into(),
            record_type: "album".into(),
            release_year: year.into(),
            track_count: 10,
            cover_url: (!cover.is_empty()).then(|| cover.into()),
        }
    }

    #[test]
    fn typeahead_returns_music_entities_with_artwork() {
        let tracks = vec![
            SearchResult { thumbnail: "https://cdn/after-hours.jpg".into(), album: "After Hours".into(), ..song("dz:1", "Blinding Lights", "The Weeknd", 200, 984_833) },
            SearchResult { thumbnail: "https://cdn/after-hours.jpg".into(), album: "After Hours".into(), ..song("dz:2", "Save Your Tears", "The Weeknd", 215, 955_918) },
            SearchResult { thumbnail: "https://cdn/gta.jpg".into(), album: "Grand Theft Auto VI: The Album".into(), ..song("dz:3", "Only One", "Fcukers", 145, 681_779) },
            song("dz:4", "Blinding Lights", "The Weeknd", 200, 900_000),
        ];
        let artists = vec![
            artist("The Weeknd", 14_890_369, "https://cdn/weeknd.jpg"),
            artist("Rihanna", 18_255_514, "https://cdn/rihanna.jpg"),
        ];
        let albums = vec![
            album("After Hours", "The Weeknd", "2020", "https://cdn/after-hours-art.jpg"),
            album("Grand Theft Auto VI", "Grand Theft Auto VI", "", ""),
        ];
        let s = suggestions_from("the weeknd", tracks.clone(), artists.clone(), albums.clone());
        assert!(matches!(&s.entities[0], SuggestEntity::Artist { name, thumb } if name == "The Weeknd" && thumb == "https://cdn/weeknd.jpg"));
        match &s.entities[1] {
            SuggestEntity::Song(r) => {
                assert_eq!((r.title.as_str(), r.uploader.as_str()), ("Blinding Lights", "The Weeknd"));
                assert_eq!(r.thumbnail, "https://cdn/after-hours.jpg");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(s.entities.iter().filter(|e| matches!(e, SuggestEntity::Song(_))).count(), 2);
        assert!(matches!(&s.entities[3], SuggestEntity::Album { title, artist, year, thumb, .. }
            if title == "After Hours" && artist == "The Weeknd" && year == "2020" && thumb == "https://cdn/after-hours-art.jpg"));

        // Typing on keeps what still fits while the next request runs.
        assert_eq!(s.fitting("the weeknd bl").count(), 1);
        assert_eq!(s.fitting("the weeknd blinding").count(), 1);
        assert_eq!(s.fitting("the beatles").count(), 0);
        assert_eq!(s.fitting("  ").count(), 0);

        // Unrelated general completions like "the weeknd gta 6" never enter the dropdown.
        assert!(suggestions_from("the weeknd gta 6", tracks.clone(), artists.clone(), albums.clone()).entities.is_empty());
        assert!(suggestions_from("the weeknd hong kong", tracks, artists, albums).entities.is_empty());
    }

    #[test]
    fn typeahead_ranks_songs_before_minor_namesake_artists() {
        let tracks = vec![
            song("dz:1", "Bohemian Rhapsody", "Queen", 354, 958_949),
            song("dz:2", "Bohemian Rhapsody", "Queen", 354, 702_227),
            song("dz:3", "Get Lucky", "Daft Punk", 248, 954_234),
            song("dz:4", "Young And Beautiful", "Lana Del Rey", 236, 800_000),
        ];
        let artists = vec![
            artist("Lana Del Rey", 5_884_248, "https://cdn/lana.jpg"),
            artist("Get Lucky", 4_894, ""),
            artist("BOHEMIAN RAPSODY", 16, ""),
        ];
        let s = suggestions_from("bohemian rapsody", tracks.clone(), artists.clone(), vec![]);
        assert!(matches!(&s.entities[0], SuggestEntity::Song(r) if r.title == "Bohemian Rhapsody" && r.uploader == "Queen"));
        // Same recording from another Deezer release is deduped.
        assert_eq!(s.entities.len(), 1);

        let s = suggestions_from("get lucky", tracks.clone(), artists.clone(), vec![]);
        assert!(matches!(&s.entities[0], SuggestEntity::Song(r) if r.title == "Get Lucky"));
        // A tiny namesake artist doesn't crowd out the song.
        assert_eq!(s.entities.len(), 1);

        let s = suggestions_from("lana", tracks.clone(), artists.clone(), vec![]);
        assert!(matches!(&s.entities[0], SuggestEntity::Artist { name, thumb } if name == "Lana Del Rey" && thumb == "https://cdn/lana.jpg"));
        // Full query matches even when the query includes the song title.
        let s = suggestions_from("lana del rey young and beautiful", tracks, artists, vec![]);
        assert!(matches!(&s.entities[0], SuggestEntity::Song(r) if r.title == "Young And Beautiful"));
    }

    /// Hits the network: `cargo test -- --ignored suggest_live --nocapture`.
    #[test]
    #[ignore]
    fn suggest_live() {
        for q in ["the weeknd", "lana", "blinding lights", "bohemian rapsody", "daft punk", "the weeknd gta 6", "the weeknd hong kong"] {
            let s = suggest(q);
            println!("== {q}: {} suggestions", s.entities.len());
            for e in &s.entities {
                match e {
                    SuggestEntity::Artist { name, thumb } => println!("   artist {name} [{thumb}]"),
                    SuggestEntity::Song(r) => println!("   song {} — {} [{}] {}", r.title, r.uploader, r.duration, r.thumbnail),
                    SuggestEntity::Album { title, artist, year, thumb, .. } => println!("   album {title} — {artist} {year} [{thumb}]"),
                }
            }
            assert!(s.entities.iter().all(|e| match e {
                SuggestEntity::Song(r) => !r.thumbnail.is_empty(),
                SuggestEntity::Artist { thumb, .. } | SuggestEntity::Album { thumb, .. } => !thumb.is_empty(),
            }), "a suggestion is missing artwork for {q}");
            if q == "the weeknd" {
                assert!(matches!(&s.entities[0], SuggestEntity::Artist { name, .. } if name == "The Weeknd"));
            }
            if q.contains("gta") || q.contains("hong kong") {
                assert!(s.entities.is_empty(), "unexpected suggestions for {q}");
            }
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
