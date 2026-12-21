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
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

const SEARCH_TTL_SECS: u64 = 24 * 60 * 60;
const MAX_CACHED_SEARCHES: usize = 30;
const MAX_CACHED_ARTISTS: usize = 40;
const MAX_CACHED_ALBUMS: usize = 60;
const MAX_CACHED_GENIUS: usize = 40;
const MAX_CACHED_SPOTIFY: usize = 20;
/// Bumped whenever the search backend changes so stale entries refresh automatically
/// (3: SoundCloud results gained artwork).
const SEARCH_CACHE_VERSION: u8 = 5;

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
    pub cursor: crate::downloader::SongCursor,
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
    let query = query.trim();
    if query.starts_with("https://") || query.starts_with("http://") {
        return query.to_owned();
    }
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
        let mut cache: Self = fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        cache.trim_all();
        cache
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
        self.trim_artists();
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
        self.trim_albums();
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
        self.trim_spotify();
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
        self.trim_genius();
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

    pub fn put_search_songs(&mut self, dir: &Path, query: &str, songs: Vec<SearchResult>, cursor: crate::downloader::SongCursor) {
        let key = search_key(query);
        if key.is_empty() {
            return;
        }
        let entry = self.searches.entry(key).or_default();
        entry.fetched_at = now_ts();
        entry.version = SEARCH_CACHE_VERSION;
        entry.songs = songs;
        entry.cursor = cursor;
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
        if entry.version < SEARCH_CACHE_VERSION { entry.songs.clear(); }
        entry.version = SEARCH_CACHE_VERSION;
        entry.albums = albums;
        self.trim_searches();
        self.save(dir);
    }

    fn trim_all(&mut self) {
        self.trim_artists();
        self.trim_albums();
        self.trim_genius();
        self.trim_spotify();
        self.trim_searches();
    }

    fn trim_artists(&mut self) {
        if self.artists.len() <= MAX_CACHED_ARTISTS {
            return;
        }
        let mut by_age: Vec<(u64, String)> =
            self.artists.iter().map(|(k, v)| (v.fetched_at, k.clone())).collect();
        by_age.sort_by_key(|(ts, _)| *ts);
        let drop_count = self.artists.len().saturating_sub(MAX_CACHED_ARTISTS);
        for (_, k) in by_age.into_iter().take(drop_count) {
            self.artists.remove(&k);
        }
        self.artist_aliases.retain(|_, canonical| self.artists.contains_key(canonical));
    }

    fn trim_albums(&mut self) {
        if self.albums.len() <= MAX_CACHED_ALBUMS {
            return;
        }
        let mut by_age: Vec<(u64, u64)> =
            self.albums.iter().map(|(&k, v)| (v.fetched_at, k)).collect();
        by_age.sort_by_key(|(ts, _)| *ts);
        let drop_count = self.albums.len().saturating_sub(MAX_CACHED_ALBUMS);
        for (_, k) in by_age.into_iter().take(drop_count) {
            self.albums.remove(&k);
        }
        self.album_aliases.retain(|_, id| self.albums.contains_key(id));
    }

    fn trim_genius(&mut self) {
        if self.genius.len() <= MAX_CACHED_GENIUS {
            return;
        }
        let mut by_age: Vec<(u64, String)> =
            self.genius.iter().map(|(k, v)| (v.fetched_at, k.clone())).collect();
        by_age.sort_by_key(|(ts, _)| *ts);
        let drop_count = self.genius.len().saturating_sub(MAX_CACHED_GENIUS);
        for (_, k) in by_age.into_iter().take(drop_count) {
            self.genius.remove(&k);
        }
    }

    fn trim_spotify(&mut self) {
        if self.spotify_tracks.len() <= MAX_CACHED_SPOTIFY {
            return;
        }
        let mut by_age: Vec<(u64, String)> =
            self.spotify_tracks.iter().map(|(k, v)| (v.fetched_at, k.clone())).collect();
        by_age.sort_by_key(|(ts, _)| *ts);
        let drop_count = self.spotify_tracks.len().saturating_sub(MAX_CACHED_SPOTIFY);
        for (_, k) in by_age.into_iter().take(drop_count) {
            self.spotify_tracks.remove(&k);
        }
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_cache_preserves_case_sensitive_recording_ids() {
        assert_ne!(search_key("https://music.youtube.com/watch?v=AbC"),
                   search_key("https://music.youtube.com/watch?v=abc"));
        assert_eq!(search_key("Video Games"), search_key("video games"));
    }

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
            credits: Default::default(),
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
}
