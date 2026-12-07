//! Persistent metadata cache for visited artist profiles, albums, Spotify
//! collections, Genius annotations, and recent searches.
//!
//! Stored under `<audio_dir>/.meta_cache/store.json` so it stays completely
//! separate from the audio LRU cache and survives restarts.

use crate::{
    artist::{AlbumDetail, AlbumSummary, ArtistProfile},
    cache::{clean_artist_name, now_ts},
    downloader::{SearchResult, SpotifyTrackSpec},
    genius::GeniusSongAnnotations,
    names,
    spotify::{SpotifyCollection, SpotifyCollectionKind},
    streams::{self, ArtistStreamCatalog, SongStreams},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

const SEARCH_TTL_SECS: u64 = 24 * 60 * 60;
const STREAMS_HIT_TTL_SECS: u64 = 24 * 60 * 60;
const STREAMS_MISS_TTL_SECS: u64 = 6 * 60 * 60;
const KWORB_INDEX_TTL_SECS: u64 = 7 * 24 * 60 * 60;
const MAX_CACHED_SEARCHES: usize = 30;
/// Bumped whenever the search backend changes so stale video-based entries refresh automatically.
const SEARCH_CACHE_VERSION: u8 = 2;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cached<T> {
    pub fetched_at: u64,
    pub data: T,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CachedSearch {
    pub fetched_at: u64,
    #[serde(default)]
    pub version: u8,
    #[serde(default)]
    pub songs: Vec<SearchResult>,
    #[serde(default)]
    pub albums: Vec<AlbumSummary>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct MetaCache {
    #[serde(default)]
    artists: HashMap<String, Cached<ArtistProfile>>,
    #[serde(default)]
    artist_aliases: HashMap<String, String>,
    #[serde(default)]
    albums: HashMap<u64, Cached<AlbumDetail>>,
    #[serde(default)]
    album_aliases: HashMap<String, u64>,
    #[serde(default)]
    spotify_tracks: HashMap<String, Cached<Vec<SpotifyTrackSpec>>>,
    #[serde(default)]
    genius: HashMap<String, Cached<GeniusSongAnnotations>>,
    #[serde(default)]
    searches: HashMap<String, CachedSearch>,
    /// Cached Kworb Top-3000 Spotify artist index (`normalized_name -> spotify_id`).
    #[serde(default)]
    kworb_artist_index: Option<Cached<HashMap<String, String>>>,
    /// Cached Spotify artist IDs resolved via MusicBrainz/Wikidata/Spotify.
    #[serde(default)]
    artist_spotify_ids: HashMap<String, Cached<Option<String>>>,
    /// Per-artist Spotify song stream catalogs from Kworb (`artist_norm -> catalog`).
    #[serde(default)]
    artist_streams: HashMap<String, Cached<Option<ArtistStreamCatalog>>>,
    /// Per-track fallback stream counts from YouTube Music (`yt:<id>` or `artist|title`).
    #[serde(default)]
    track_streams: HashMap<String, Cached<Option<SongStreams>>>,
}

fn cache_file(dir: &Path) -> PathBuf {
    dir.join(".meta_cache").join("store.json")
}

fn primary_artist_key(raw: &str) -> String {
    let cleaned = clean_artist_name(raw);
    let primary = cleaned
        .split([',', '&'])
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&cleaned);
    names::norm(primary)
}

fn artist_lookup_keys(raw: &str, spotify_id: Option<&str>) -> Vec<String> {
    let mut keys = Vec::new();
    if let Some(id) = spotify_id.filter(|s| !s.trim().is_empty()) {
        keys.push(format!("id:{}", id.trim()));
    }
    let full = names::norm(&clean_artist_name(raw));
    if !full.is_empty() {
        keys.push(full);
    }
    let primary = primary_artist_key(raw);
    if !primary.is_empty() && !keys.contains(&primary) {
        keys.push(primary);
    }
    keys
}

fn album_alias_key(artist: &str, album: &str) -> String {
    format!(
        "{}|{}",
        names::norm(&clean_artist_name(artist)),
        names::norm(album)
    )
}

fn search_key(query: &str) -> String {
    query
        .trim()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

pub fn spotify_collection_key(col: &SpotifyCollection) -> String {
    match &col.kind {
        SpotifyCollectionKind::LikedSongs => "liked".into(),
        SpotifyCollectionKind::RecentlyPlayed => "recent".into(),
        SpotifyCollectionKind::TopTracks => "top".into(),
        SpotifyCollectionKind::Playlist { id } => format!("playlist:{id}"),
        SpotifyCollectionKind::Album { id, .. } => format!("album:{id}"),
        SpotifyCollectionKind::PublicUrl { url } => format!("url:{url}"),
    }
}

impl MetaCache {
    pub fn load(dir: &Path) -> Self {
        let path = cache_file(dir);
        fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) {
        let path = cache_file(dir);
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string(self) {
            let tmp = path.with_extension("json.tmp");
            if fs::write(&tmp, json).is_ok() {
                let _ = fs::rename(tmp, path);
            }
        }
    }

    pub fn get_artist(&self, raw_name: &str, spotify_id: Option<&str>) -> Option<&ArtistProfile> {
        for key in artist_lookup_keys(raw_name, spotify_id) {
            if let Some(canonical) = self.artist_aliases.get(&key) {
                if let Some(entry) = self.artists.get(canonical) {
                    return Some(&entry.data);
                }
            }
            if let Some(entry) = self.artists.get(&key) {
                return Some(&entry.data);
            }
        }
        None
    }

    pub fn put_artist(
        &mut self,
        dir: &Path,
        raw_lookup: &str,
        lookup_spotify_id: Option<&str>,
        profile: ArtistProfile,
    ) {
        let canonical = primary_artist_key(&profile.name);
        let canonical = if canonical.is_empty() {
            profile
                .spotify_id
                .as_deref()
                .map(|id| format!("id:{id}"))
                .unwrap_or_else(|| names::norm(raw_lookup))
        } else {
            canonical
        };
        if canonical.is_empty() {
            return;
        }
        for key in artist_lookup_keys(raw_lookup, lookup_spotify_id) {
            self.artist_aliases.insert(key, canonical.clone());
        }
        for key in artist_lookup_keys(&profile.name, profile.spotify_id.as_deref()) {
            self.artist_aliases.insert(key, canonical.clone());
        }
        self.artists.insert(
            canonical,
            Cached {
                fetched_at: now_ts(),
                data: profile,
            },
        );
        self.save(dir);
    }

    pub fn get_album_by_id(&self, id: u64) -> Option<&AlbumDetail> {
        self.albums.get(&id).map(|e| &e.data)
    }

    pub fn get_album_by_name(&self, artist: &str, album: &str) -> Option<&AlbumDetail> {
        let key = album_alias_key(artist, album);
        if let Some(id) = self.album_aliases.get(&key) {
            if let Some(det) = self.get_album_by_id(*id) {
                return Some(det);
            }
        }
        // Fallback: match already-cached albums by artist + title even if opened by ID earlier.
        let target_al = names::norm(album);
        let target_ar = names::norm(&clean_artist_name(artist));
        self.albums.values().map(|e| &e.data).find(|det| {
            names::norm(&det.title) == target_al
                && (target_ar.is_empty() || names::same_artist(&det.artist, artist))
        })
    }

    pub fn put_album(
        &mut self,
        dir: &Path,
        lookup_alias: Option<(&str, &str)>,
        detail: AlbumDetail,
    ) {
        let id = detail.id;
        if let Some((ar, al)) = lookup_alias {
            self.album_aliases.insert(album_alias_key(ar, al), id);
        }
        self.album_aliases
            .insert(album_alias_key(&detail.artist, &detail.title), id);
        self.albums.insert(
            id,
            Cached {
                fetched_at: now_ts(),
                data: detail,
            },
        );
        self.save(dir);
    }

    pub fn get_spotify_tracks(&self, col: &SpotifyCollection) -> Option<&[SpotifyTrackSpec]> {
        let key = spotify_collection_key(col);
        self.spotify_tracks.get(&key).map(|e| e.data.as_slice())
    }

    pub fn put_spotify_tracks(
        &mut self,
        dir: &Path,
        col: &SpotifyCollection,
        tracks: Vec<SpotifyTrackSpec>,
    ) {
        let key = spotify_collection_key(col);
        self.spotify_tracks.insert(
            key,
            Cached {
                fetched_at: now_ts(),
                data: tracks,
            },
        );
        self.save(dir);
    }

    pub fn clear_spotify_tracks(&mut self, dir: &Path) {
        if !self.spotify_tracks.is_empty() {
            self.spotify_tracks.clear();
            self.save(dir);
        }
    }

    pub fn get_genius(&self, song_key: &str) -> Option<&GeniusSongAnnotations> {
        self.genius.get(song_key).map(|e| &e.data)
    }

    pub fn put_genius(&mut self, dir: &Path, song_key: String, song: GeniusSongAnnotations) {
        self.genius.insert(
            song_key,
            Cached {
                fetched_at: now_ts(),
                data: song,
            },
        );
        self.save(dir);
    }

    pub fn get_search(&self, query: &str) -> Option<&CachedSearch> {
        let key = search_key(query);
        let entry = self.searches.get(&key)?;
        if entry.version < SEARCH_CACHE_VERSION {
            return None;
        }
        if now_ts().saturating_sub(entry.fetched_at) > SEARCH_TTL_SECS {
            return None;
        }
        if entry.songs.is_empty() && entry.albums.is_empty() {
            return None;
        }
        Some(entry)
    }

    pub fn put_search_songs(&mut self, dir: &Path, query: &str, songs: Vec<SearchResult>) {
        let key = search_key(query);
        if key.is_empty() {
            return;
        }
        let entry = self.searches.entry(key).or_default();
        entry.fetched_at = now_ts();
        entry.version = SEARCH_CACHE_VERSION;
        entry.songs = songs;
        self.trim_searches();
        self.save(dir);
    }

    pub fn put_search_albums(&mut self, dir: &Path, query: &str, albums: Vec<AlbumSummary>) {
        let key = search_key(query);
        if key.is_empty() {
            return;
        }
        let entry = self.searches.entry(key).or_default();
        entry.fetched_at = now_ts();
        entry.version = SEARCH_CACHE_VERSION;
        entry.albums = albums;
        self.trim_searches();
        self.save(dir);
    }

    fn trim_searches(&mut self) {
        if self.searches.len() <= MAX_CACHED_SEARCHES {
            return;
        }
        let mut by_age: Vec<(u64, String)> = self
            .searches
            .iter()
            .map(|(k, v)| (v.fetched_at, k.clone()))
            .collect();
        by_age.sort_by_key(|(ts, _)| *ts);
        let drop_count = self.searches.len().saturating_sub(MAX_CACHED_SEARCHES);
        for (_, k) in by_age.into_iter().take(drop_count) {
            self.searches.remove(&k);
        }
    }

    // -----------------------------------------------------------------------
    // Global song listen/stream counts (Spotify via Kworb + YouTube Music fallback)
    // -----------------------------------------------------------------------

    pub fn needs_kworb_index(&self) -> bool {
        match &self.kworb_artist_index {
            Some(entry) if !entry.data.is_empty() => {
                now_ts().saturating_sub(entry.fetched_at) > KWORB_INDEX_TTL_SECS
            }
            _ => true,
        }
    }

    pub fn put_kworb_index(&mut self, dir: &Path, index: HashMap<String, String>) {
        if index.is_empty() {
            return;
        }
        self.kworb_artist_index = Some(Cached {
            fetched_at: now_ts(),
            data: index,
        });
        self.save(dir);
    }

    pub fn kworb_artist_id(&self, artist: &str) -> Option<&str> {
        let key = streams::artist_cache_key(artist);
        if key.is_empty() {
            return None;
        }
        self.kworb_artist_index
            .as_ref()
            .and_then(|c| c.data.get(&key))
            .map(String::as_str)
    }

    pub fn cached_spotify_artist_id(&self, artist: &str) -> Option<&str> {
        let key = streams::artist_cache_key(artist);
        if key.is_empty() {
            return None;
        }
        if let Some(id) = self.get_artist(artist, None).and_then(|p| p.spotify_id.as_deref()) {
            return Some(id);
        }
        if let Some(id) = self
            .artist_spotify_ids
            .get(&key)
            .and_then(|c| c.data.as_deref())
        {
            return Some(id);
        }
        self.kworb_artist_id(artist)
    }

    /// True if this artist's Spotify stream catalog has not been fetched yet or has expired.
    pub fn needs_artist_streams(&self, artist: &str) -> bool {
        let key = streams::artist_cache_key(artist);
        if key.is_empty() {
            return false;
        }
        match self.artist_streams.get(&key) {
            None => true,
            Some(entry) => {
                let ttl = if entry.data.is_some() {
                    STREAMS_HIT_TTL_SECS
                } else {
                    STREAMS_MISS_TTL_SECS
                };
                now_ts().saturating_sub(entry.fetched_at) > ttl
            }
        }
    }

    /// True if we have already tried fetching Spotify streams for this artist (even if none existed).
    pub fn has_attempted_artist_streams(&self, artist: &str) -> bool {
        let key = streams::artist_cache_key(artist);
        if key.is_empty() {
            return true;
        }
        self.artist_streams.contains_key(&key)
    }

    pub fn put_artist_streams(
        &mut self,
        dir: &Path,
        artist_key: String,
        spotify_id: Option<String>,
        catalog: Option<ArtistStreamCatalog>,
    ) {
        if artist_key.is_empty() {
            return;
        }
        let ts = now_ts();
        if let Some(id) = spotify_id {
            self.artist_spotify_ids.insert(
                artist_key.clone(),
                Cached {
                    fetched_at: ts,
                    data: Some(id),
                },
            );
        }
        self.artist_streams.insert(
            artist_key,
            Cached {
                fetched_at: ts,
                data: catalog,
            },
        );
        self.save(dir);
    }

    pub fn artist_total_streams(&self, artist: &str) -> Option<u64> {
        let key = streams::artist_cache_key(artist);
        self.artist_streams
            .get(&key)
            .and_then(|c| c.data.as_ref())
            .and_then(|cat| cat.total_streams)
    }

    /// Looks up the most reliable global stream/listen count for a song:
    /// 1. Spotify exact streams (from any credited artist's cached Kworb catalog)
    /// 2. YouTube Music fallback (cached per-track)
    pub fn lookup_song_streams(
        &self,
        title: &str,
        artist: &str,
        source_id: Option<&str>,
    ) -> Option<SongStreams> {
        // 1. Check all credited artists' Spotify catalogs (keeps highest match if collab appears on multiple).
        let mut best_sp: Option<SongStreams> = None;
        for ar in streams::candidate_artist_names(artist) {
            let key = names::norm(&ar);
            if let Some(cat) = self.artist_streams.get(&key).and_then(|c| c.data.as_ref()) {
                if let Some(hit) = cat.lookup_track(title, artist) {
                    if best_sp.as_ref().is_none_or(|b| hit.plays > b.plays) {
                        best_sp = Some(hit.clone());
                    }
                }
            }
        }
        if best_sp.is_some() {
            return best_sp;
        }

        // 2. Fallback to cached YouTube Music count (by source_id first, then artist|title).
        if let Some(id) = source_id.filter(|s| !s.trim().is_empty()) {
            let k = format!("yt:{}", id.trim());
            if let Some(hit) = self.track_streams.get(&k).and_then(|c| c.data.as_ref()) {
                return Some(hit.clone());
            }
        }
        let tk = streams::track_fallback_key(title, artist, None);
        self.track_streams
            .get(&tk)
            .and_then(|c| c.data.as_ref())
            .cloned()
    }

    pub fn needs_track_stream_fallback(
        &self,
        title: &str,
        artist: &str,
        source_id: Option<&str>,
    ) -> bool {
        if title.trim().is_empty() {
            return false;
        }
        if self.lookup_song_streams(title, artist, source_id).is_some() {
            return false;
        }
        let key = streams::track_fallback_key(title, artist, source_id);
        match self.track_streams.get(&key) {
            None => true,
            Some(entry) => {
                let ttl = if entry.data.is_some() {
                    STREAMS_HIT_TTL_SECS
                } else {
                    STREAMS_MISS_TTL_SECS
                };
                now_ts().saturating_sub(entry.fetched_at) > ttl
            }
        }
    }

    pub fn put_track_streams(
        &mut self,
        dir: &Path,
        key: String,
        streams: Option<SongStreams>,
    ) {
        if key.is_empty() {
            return;
        }
        self.track_streams.insert(
            key,
            Cached {
                fetched_at: now_ts(),
                data: streams,
            },
        );
        self.save(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persists_artist_and_album_caches_across_reloads() {
        let dir = std::env::temp_dir().join(format!("itmp-metacache-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut cache = MetaCache::load(&dir);
        let prof = ArtistProfile {
            name: "Yeat".into(),
            spotify_id: Some("3qiHUAX7zY4Qnjx8TNUzVx".into()),
            spotify_url: Some("https://open.spotify.com/artist/3qiHUAX7zY4Qnjx8TNUzVx".into()),
            image_url: None,
            fans: Some(1_000_000),
            source: "Spotify".into(),
            top_tracks: vec![],
            albums: vec![],
        };
        cache.put_artist(&dir, "Yeat - Topic", None, prof);

        let det = AlbumDetail {
            id: 4242,
            title: "2093".into(),
            artist: "Yeat".into(),
            record_type: "album".into(),
            release_date: "2024-02-16".into(),
            cover_url: None,
            tracks: vec![],
        };
        cache.put_album(&dir, Some(("Yeat", "2093")), det);

        let reloaded = MetaCache::load(&dir);
        assert_eq!(reloaded.get_artist("yeat", None).unwrap().name, "Yeat");
        assert_eq!(
            reloaded
                .get_artist("", Some("3qiHUAX7zY4Qnjx8TNUzVx"))
                .unwrap()
                .name,
            "Yeat"
        );
        assert_eq!(reloaded.get_album_by_id(4242).unwrap().title, "2093");
        assert_eq!(
            reloaded.get_album_by_name("Yeat", "2093").unwrap().id,
            4242
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn persists_stream_catalog_and_prefers_spotify_over_ytm_fallback() {
        let dir = std::env::temp_dir().join(format!("itmp-streams-cache-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut cache = MetaCache::load(&dir);
        let mut tracks = HashMap::new();
        tracks.insert(
            "moneysobig".to_string(),
            SongStreams {
                plays: 529_086_345,
                daily: Some(258_977),
                source: streams::StreamSource::Spotify,
                fetched_at: now_ts(),
            },
        );
        let cat = ArtistStreamCatalog {
            spotify_id: "3qiHUAX7zY4Qnjx8TNUzVx".into(),
            artist_name: "Yeat".into(),
            total_streams: Some(10_991_086_880),
            tracks,
            fetched_at: now_ts(),
        };
        cache.put_artist_streams(&dir, "yeat".into(), Some("3qiHUAX7zY4Qnjx8TNUzVx".into()), Some(cat));
        cache.put_track_streams(
            &dir,
            "yt:-eGScySZZmw".into(),
            Some(SongStreams {
                plays: 6_616_335,
                daily: None,
                source: streams::StreamSource::YouTubeMusic,
                fetched_at: now_ts(),
            }),
        );

        let reloaded = MetaCache::load(&dir);
        let sp = reloaded
            .lookup_song_streams("Monëy so big", "Yeat", Some("-eGScySZZmw"))
            .unwrap();
        assert_eq!(sp.source, streams::StreamSource::Spotify);
        assert_eq!(sp.plays, 529_086_345);

        let yt = reloaded
            .lookup_song_streams("HeliMAn", "Yeat", Some("-eGScySZZmw"))
            .unwrap();
        assert_eq!(yt.source, streams::StreamSource::YouTubeMusic);
        assert_eq!(yt.plays, 6_616_335);

        assert_eq!(reloaded.artist_total_streams("Yeat"), Some(10_991_086_880));

        let _ = fs::remove_dir_all(&dir);
    }
}
