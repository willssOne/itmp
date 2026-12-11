//! Last.fm & ListenBrainz scrobbling and Now Playing integration.
//!
//! - Last.fm Web Services API 2.0 (`auth.getToken`, `auth.getSession`,
//!   `track.updateNowPlaying`, `track.scrobble`) with pure-Rust RFC 1321 MD5 signing.
//! - ListenBrainz API (`validate-token`, `submit-listens` for `playing_now` & `single`).
//! - Persistent offline retry queue and credentials stored in
//!   `$XDG_CONFIG_HOME/itmp/scrobble.json` (`0600` on Unix).

use crate::{
    cache::{clean_artist_name, home_dir, now_ts},
    spotify::open_url_in_browser,
    stats::primary_artist_name,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    process::Command,
    thread,
    time::{Duration, Instant},
};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

pub const LASTFM_API_URL: &str = "https://ws.audioscrobbler.com/2.0/";
pub const LASTFM_CREATE_KEY_URL: &str = "https://www.last.fm/api/account/create";
pub const LISTENBRAINZ_API_URL: &str = "https://api.listenbrainz.org/1";
pub const LISTENBRAINZ_SETTINGS_URL: &str = "https://listenbrainz.org/settings/";
const MAX_PENDING_SCROBBLES: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingScrobble {
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub duration_sec: u64,
    pub started_at: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LastFmConfig {
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub api_secret: String,
    #[serde(default)]
    pub session_key: String,
    #[serde(default)]
    pub username: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub scrobbled_count: u64,
    #[serde(default)]
    pub pending: Vec<PendingScrobble>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListenBrainzConfig {
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub username: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub scrobbled_count: u64,
    #[serde(default)]
    pub pending: Vec<PendingScrobble>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScrobbleConfig {
    #[serde(default)]
    pub lastfm: LastFmConfig,
    #[serde(default)]
    pub listenbrainz: ListenBrainzConfig,
}

impl LastFmConfig {
    pub fn is_connected(&self) -> bool {
        !self.api_key.trim().is_empty()
            && !self.api_secret.trim().is_empty()
            && !self.session_key.trim().is_empty()
    }

    pub fn is_active(&self) -> bool {
        self.is_connected() && self.enabled
    }

    pub fn profile_url(&self) -> String {
        format!("https://www.last.fm/user/{}", url_encode(&self.username))
    }
}

impl ListenBrainzConfig {
    pub fn is_connected(&self) -> bool {
        !self.token.trim().is_empty()
    }

    pub fn is_active(&self) -> bool {
        self.is_connected() && self.enabled
    }

    pub fn profile_url(&self) -> String {
        format!("https://listenbrainz.org/user/{}/", url_encode(&self.username))
    }
}

impl ScrobbleConfig {
    pub fn any_connected(&self) -> bool {
        self.lastfm.is_connected() || self.listenbrainz.is_connected()
    }

    pub fn any_active(&self) -> bool {
        self.lastfm.is_active() || self.listenbrainz.is_active()
    }

    pub fn total_pending(&self) -> usize {
        self.lastfm.pending.len() + self.listenbrainz.pending.len()
    }
}

pub fn config_path() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("itmp/scrobble.json");
        }
    }
    #[cfg(windows)]
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.trim().is_empty() {
            return PathBuf::from(appdata).join("itmp").join("scrobble.json");
        }
    }
    home_dir().join(".config/itmp/scrobble.json")
}

pub fn load_config() -> ScrobbleConfig {
    let p = config_path();
    fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_config(cfg: &ScrobbleConfig) -> Result<(), String> {
    let p = config_path();
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("failed to create config dir: {e}"))?;
    }
    let json = serde_json::to_string_pretty(cfg).map_err(|e| format!("serialize failed: {e}"))?;
    let tmp = p.with_extension("json.tmp");
    fs::write(&tmp, json).map_err(|e| format!("failed to write {}: {e}", tmp.display()))?;
    #[cfg(unix)]
    let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    fs::rename(&tmp, &p).map_err(|e| format!("failed to save {}: {e}", p.display()))?;
    Ok(())
}

/// Parses `"<api_key> <api_secret>"` or `"<api_key>:<api_secret>"` pasted by the user.
pub fn parse_lastfm_creds(raw: &str) -> Result<(String, String), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Paste your Last.fm API key and shared secret separated by a space".into());
    }
    let parts: Vec<&str> = if trimmed.contains(':') && !trimmed.contains(' ') {
        trimmed.splitn(2, ':').collect()
    } else if trimmed.contains(',') && !trimmed.contains(' ') {
        trimmed.splitn(2, ',').collect()
    } else {
        trimmed.split_whitespace().collect()
    };
    if parts.len() != 2 || parts[0].trim().is_empty() || parts[1].trim().is_empty() {
        return Err("Format: <api_key> <shared_secret> (get free keys at last.fm/api/account/create)".into());
    }
    Ok((parts[0].trim().to_string(), parts[1].trim().to_string()))
}

// ---------------------------------------------------------------------------
// Last.fm Web Services API 2.0
// ---------------------------------------------------------------------------

/// Computes Last.fm `api_sig` = hex(MD5(concat(sorted key+val excluding format/callback) + secret)).
pub fn lastfm_signature(params: &BTreeMap<String, String>, secret: &str) -> String {
    let mut base = String::new();
    for (k, v) in params {
        if k == "format" || k == "callback" {
            continue;
        }
        base.push_str(k);
        base.push_str(v);
    }
    base.push_str(secret);
    md5_hex(base.as_bytes())
}

fn curl_post_form(url: &str, params: &BTreeMap<String, String>) -> Result<Value, String> {
    let body: String = params
        .iter()
        .map(|(k, v)| format!("{}={}", url_encode(k), url_encode(v)))
        .collect::<Vec<_>>()
        .join("&");

    let out = Command::new("curl")
        .args([
            "-sS",
            "--max-time",
            "15",
            "-X",
            "POST",
            "-H",
            "Content-Type: application/x-www-form-urlencoded",
            "-H",
            "User-Agent: itmp/0.4 (https://github.com/willssOne/itmp)",
            "--data-raw",
            &body,
            url,
        ])
        .output()
        .map_err(|e| format!("curl failed: {e}"))?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "Network request failed".into()
        } else {
            stderr
        });
    }
    let text = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str::<Value>(&text)
        .map_err(|e| format!("Invalid JSON response: {e}"))
}

fn lastfm_call(
    method: &str,
    api_key: &str,
    api_secret: &str,
    extra: &[(&str, String)],
) -> Result<Value, (Option<i64>, String)> {
    let mut params = BTreeMap::new();
    params.insert("method".into(), method.into());
    params.insert("api_key".into(), api_key.into());
    for (k, v) in extra {
        if !v.is_empty() {
            params.insert((*k).into(), v.clone());
        }
    }
    let sig = lastfm_signature(&params, api_secret);
    params.insert("api_sig".into(), sig);
    params.insert("format".into(), "json".into());

    let val = curl_post_form(LASTFM_API_URL, &params).map_err(|e| (None, e))?;
    if let Some(code) = val.get("error").and_then(|v| v.as_i64()) {
        let msg = val
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Last.fm API error")
            .to_string();
        return Err((Some(code), msg));
    }
    Ok(val)
}

/// Interactive browser authorization for Last.fm desktop app:
/// fetches token, opens browser to Last.fm approve page, polls `auth.getSession` until approved.
pub fn login_lastfm<F>(
    api_key: &str,
    api_secret: &str,
    mut on_progress: F,
) -> Result<LastFmConfig, String>
where
    F: FnMut(&str),
{
    let api_key = api_key.trim();
    let api_secret = api_secret.trim();
    if api_key.is_empty() || api_secret.is_empty() {
        return Err("Last.fm API key and shared secret are required".into());
    }

    on_progress("Requesting Last.fm auth token...");
    let tok_val = lastfm_call("auth.getToken", api_key, api_secret, &[])
        .map_err(|(_, msg)| format!("Last.fm auth.getToken failed: {msg}"))?;
    let token = tok_val
        .get("token")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Last.fm did not return an auth token".to_string())?
        .to_string();

    let auth_url = format!(
        "https://www.last.fm/api/auth/?api_key={}&token={}",
        url_encode(api_key),
        url_encode(&token)
    );
    open_url_in_browser(&auth_url);
    on_progress("Approve Pear Music in your browser on Last.fm (waiting up to 2 min)...");

    let deadline = Instant::now() + Duration::from_secs(120);
    while Instant::now() < deadline {
        thread::sleep(Duration::from_secs(2));
        match lastfm_call("auth.getSession", api_key, api_secret, &[("token", token.clone())]) {
            Ok(val) => {
                let sess = val.get("session").ok_or("Missing session in Last.fm response")?;
                let key = sess
                    .get("key")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .ok_or("Missing session key in Last.fm response")?
                    .to_string();
                let name = sess
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Last.fm user")
                    .to_string();
                return Ok(LastFmConfig {
                    api_key: api_key.to_string(),
                    api_secret: api_secret.to_string(),
                    session_key: key,
                    username: name,
                    enabled: true,
                    scrobbled_count: 0,
                    pending: Vec::new(),
                });
            }
            // Error 14 = "This token has not been authorized yet" -> keep polling.
            Err((Some(14), _)) => continue,
            Err((Some(code), msg)) => {
                return Err(format!("Last.fm auth failed (code {code}): {msg}"));
            }
            Err((None, msg)) => {
                return Err(format!("Last.fm network error: {msg}"));
            }
        }
    }
    Err("Timed out waiting for Last.fm browser approval (try again)".into())
}

fn scrobble_artist_for(raw_artist: &str) -> String {
    let primary = primary_artist_name(raw_artist);
    if primary.is_empty() {
        clean_artist_name(raw_artist)
    } else {
        primary
    }
}

pub fn lastfm_update_now_playing(
    cfg: &LastFmConfig,
    title: &str,
    artist: &str,
    album: &str,
    duration_sec: u64,
) -> Result<(), String> {
    if !cfg.is_active() {
        return Ok(());
    }
    let ar = scrobble_artist_for(artist);
    if title.trim().is_empty() || ar.is_empty() {
        return Ok(());
    }
    let mut extra = vec![
        ("sk", cfg.session_key.clone()),
        ("artist", ar),
        ("track", title.trim().to_string()),
    ];
    if !album.trim().is_empty() {
        extra.push(("album", album.trim().to_string()));
    }
    if duration_sec > 0 {
        extra.push(("duration", duration_sec.to_string()));
    }
    lastfm_call("track.updateNowPlaying", &cfg.api_key, &cfg.api_secret, &extra)
        .map(|_| ())
        .map_err(|(_, m)| m)
}

pub fn lastfm_scrobble_batch(cfg: &LastFmConfig, batch: &[PendingScrobble]) -> Result<usize, String> {
    if !cfg.is_active() || batch.is_empty() {
        return Ok(0);
    }
    // Last.fm accepts up to 50 scrobbles per batch call.
    let slice = &batch[..batch.len().min(50)];
    let mut extra: Vec<(&str, String)> = Vec::new();
    // Build owned keys cleanly by calling a specialized batch helper.
    let mut params = BTreeMap::new();
    params.insert("method".into(), "track.scrobble".into());
    params.insert("api_key".into(), cfg.api_key.clone());
    params.insert("sk".into(), cfg.session_key.clone());

    let mut count = 0usize;
    for item in slice {
        let ar = scrobble_artist_for(&item.artist);
        let tr = item.title.trim();
        if tr.is_empty() || ar.is_empty() {
            continue;
        }
        let ts = if item.started_at > 0 { item.started_at } else { now_ts() };
        params.insert(format!("artist[{count}]"), ar);
        params.insert(format!("track[{count}]"), tr.to_string());
        params.insert(format!("timestamp[{count}]"), ts.to_string());
        if !item.album.trim().is_empty() {
            params.insert(format!("album[{count}]"), item.album.trim().to_string());
        }
        if item.duration_sec > 0 {
            params.insert(format!("duration[{count}]"), item.duration_sec.to_string());
        }
        count += 1;
    }
    let _ = &mut extra;
    if count == 0 {
        return Ok(0);
    }
    let sig = lastfm_signature(&params, &cfg.api_secret);
    params.insert("api_sig".into(), sig);
    params.insert("format".into(), "json".into());

    let val = curl_post_form(LASTFM_API_URL, &params)?;
    if let Some(code) = val.get("error").and_then(|v| v.as_i64()) {
        let msg = val
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Last.fm scrobble error");
        return Err(format!("Last.fm error {code}: {msg}"));
    }
    Ok(count)
}

// ---------------------------------------------------------------------------
// ListenBrainz API (1-paste token, zero API key needed)
// ---------------------------------------------------------------------------

pub fn login_listenbrainz(token: &str) -> Result<ListenBrainzConfig, String> {
    let tok = token.trim();
    if tok.is_empty() {
        return Err("Paste your ListenBrainz user token from listenbrainz.org/settings".into());
    }
    let out = Command::new("curl")
        .args([
            "-sS",
            "--max-time",
            "15",
            "-H",
            &format!("Authorization: Token {tok}"),
            "-H",
            "User-Agent: itmp/0.4 (https://github.com/willssOne/itmp)",
            &format!("{LISTENBRAINZ_API_URL}/validate-token"),
        ])
        .output()
        .map_err(|e| format!("curl failed: {e}"))?;
    if !out.status.success() {
        return Err("Failed to reach ListenBrainz API".into());
    }
    let val: Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("Invalid ListenBrainz response: {e}"))?;
    let valid = val.get("valid").and_then(|v| v.as_bool()).unwrap_or(false);
    if !valid {
        let msg = val
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Invalid ListenBrainz token");
        return Err(msg.to_string());
    }
    let username = val
        .get("user_name")
        .and_then(|v| v.as_str())
        .unwrap_or("ListenBrainz user")
        .to_string();
    Ok(ListenBrainzConfig {
        token: tok.to_string(),
        username,
        enabled: true,
        scrobbled_count: 0,
        pending: Vec::new(),
    })
}

fn lb_post_json(token: &str, payload: &Value) -> Result<(), String> {
    let body = serde_json::to_string(payload).map_err(|e| e.to_string())?;
    let out = Command::new("curl")
        .args([
            "-sS",
            "--max-time",
            "15",
            "-w",
            "\n%{http_code}",
            "-X",
            "POST",
            "-H",
            &format!("Authorization: Token {token}"),
            "-H",
            "Content-Type: application/json",
            "-H",
            "User-Agent: itmp/0.4 (https://github.com/willssOne/itmp)",
            "--data-raw",
            &body,
            &format!("{LISTENBRAINZ_API_URL}/submit-listens"),
        ])
        .output()
        .map_err(|e| format!("curl failed: {e}"))?;
    if !out.status.success() {
        return Err("ListenBrainz network error".into());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let status_code = text
        .lines()
        .last()
        .and_then(|l| l.trim().parse::<u16>().ok())
        .unwrap_or(0);
    if (200..300).contains(&status_code) {
        Ok(())
    } else {
        Err(format!("ListenBrainz HTTP {status_code}"))
    }
}

fn lb_track_meta(title: &str, artist: &str, album: &str, duration_sec: u64) -> Value {
    let mut additional = serde_json::Map::new();
    additional.insert("media_player".into(), json!("Pear Music"));
    additional.insert("submission_client".into(), json!("Pear Music"));
    if duration_sec > 0 {
        additional.insert("duration_ms".into(), json!(duration_sec * 1000));
    }
    let mut meta = serde_json::Map::new();
    meta.insert("artist_name".into(), json!(scrobble_artist_for(artist)));
    meta.insert("track_name".into(), json!(title.trim()));
    if !album.trim().is_empty() {
        meta.insert("release_name".into(), json!(album.trim()));
    }
    meta.insert("additional_info".into(), Value::Object(additional));
    Value::Object(meta)
}

pub fn listenbrainz_now_playing(
    cfg: &ListenBrainzConfig,
    title: &str,
    artist: &str,
    album: &str,
    duration_sec: u64,
) -> Result<(), String> {
    if !cfg.is_active() {
        return Ok(());
    }
    let ar = scrobble_artist_for(artist);
    if title.trim().is_empty() || ar.is_empty() {
        return Ok(());
    }
    let payload = json!({
        "listen_type": "playing_now",
        "payload": [{
            "track_metadata": lb_track_meta(title, &ar, album, duration_sec)
        }]
    });
    lb_post_json(&cfg.token, &payload)
}

pub fn listenbrainz_scrobble_batch(
    cfg: &ListenBrainzConfig,
    batch: &[PendingScrobble],
) -> Result<usize, String> {
    if !cfg.is_active() || batch.is_empty() {
        return Ok(0);
    }
    let slice = &batch[..batch.len().min(100)];
    let items: Vec<Value> = slice
        .iter()
        .filter(|s| !s.title.trim().is_empty() && !scrobble_artist_for(&s.artist).is_empty())
        .map(|s| {
            let ts = if s.started_at > 0 { s.started_at } else { now_ts() };
            json!({
                "listened_at": ts,
                "track_metadata": lb_track_meta(&s.title, &s.artist, &s.album, s.duration_sec)
            })
        })
        .collect();
    if items.is_empty() {
        return Ok(0);
    }
    let listen_type = if items.len() == 1 { "single" } else { "import" };
    let payload = json!({
        "listen_type": listen_type,
        "payload": items
    });
    lb_post_json(&cfg.token, &payload)?;
    Ok(items.len())
}

// ---------------------------------------------------------------------------
// High-level submit & queue helpers (used by background worker threads)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ScrobbleResult {
    pub updated_config: ScrobbleConfig,
    pub sent_lastfm: usize,
    pub sent_lb: usize,
    pub errors: Vec<String>,
}

/// Enqueues `new_item` (if provided) and attempts to flush all pending scrobbles
/// for every enabled service, persisting the updated config & retry queues.
pub fn submit_and_flush(new_item: Option<PendingScrobble>) -> ScrobbleResult {
    let mut cfg = load_config();
    if let Some(item) = new_item {
        if cfg.lastfm.is_active() {
            cfg.lastfm.pending.push(item.clone());
            if cfg.lastfm.pending.len() > MAX_PENDING_SCROBBLES {
                let drop_n = cfg.lastfm.pending.len() - MAX_PENDING_SCROBBLES;
                cfg.lastfm.pending.drain(0..drop_n);
            }
        }
        if cfg.listenbrainz.is_active() {
            cfg.listenbrainz.pending.push(item);
            if cfg.listenbrainz.pending.len() > MAX_PENDING_SCROBBLES {
                let drop_n = cfg.listenbrainz.pending.len() - MAX_PENDING_SCROBBLES;
                cfg.listenbrainz.pending.drain(0..drop_n);
            }
        }
    }

    let mut sent_lastfm = 0usize;
    let mut sent_lb = 0usize;
    let mut errors = Vec::new();

    if cfg.lastfm.is_active() && !cfg.lastfm.pending.is_empty() {
        let mut to_send = cfg.lastfm.pending.clone();
        while !to_send.is_empty() {
            let chunk_len = to_send.len().min(50);
            match lastfm_scrobble_batch(&cfg.lastfm, &to_send[..chunk_len]) {
                Ok(n) => {
                    sent_lastfm += n;
                    cfg.lastfm.scrobbled_count = cfg.lastfm.scrobbled_count.saturating_add(n as u64);
                    to_send.drain(0..chunk_len);
                }
                Err(e) => {
                    errors.push(format!("Last.fm: {e}"));
                    break;
                }
            }
        }
        cfg.lastfm.pending = to_send;
    }

    if cfg.listenbrainz.is_active() && !cfg.listenbrainz.pending.is_empty() {
        let mut to_send = cfg.listenbrainz.pending.clone();
        while !to_send.is_empty() {
            let chunk_len = to_send.len().min(100);
            match listenbrainz_scrobble_batch(&cfg.listenbrainz, &to_send[..chunk_len]) {
                Ok(n) => {
                    sent_lb += n;
                    cfg.listenbrainz.scrobbled_count =
                        cfg.listenbrainz.scrobbled_count.saturating_add(n as u64);
                    to_send.drain(0..chunk_len);
                }
                Err(e) => {
                    errors.push(format!("ListenBrainz: {e}"));
                    break;
                }
            }
        }
        cfg.listenbrainz.pending = to_send;
    }

    let _ = save_config(&cfg);
    ScrobbleResult {
        updated_config: cfg,
        sent_lastfm,
        sent_lb,
        errors,
    }
}

/// Sends Now Playing status to all active scrobble services (fire-and-forget).
pub fn send_now_playing(title: &str, artist: &str, album: &str, duration_sec: u64) {
    let cfg = load_config();
    if cfg.lastfm.is_active() {
        let _ = lastfm_update_now_playing(&cfg.lastfm, title, artist, album, duration_sec);
    }
    if cfg.listenbrainz.is_active() {
        let _ = listenbrainz_now_playing(&cfg.listenbrainz, title, artist, album, duration_sec);
    }
}

// ---------------------------------------------------------------------------
// Minimal URL encoder & pure-Rust RFC 1321 MD5 (zero extra dependencies)
// ---------------------------------------------------------------------------

fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn md5_hex(data: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
        5,  9, 14, 20, 5,  9, 14, 20, 5,  9, 14, 20, 5,  9, 14, 20,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
        0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
        0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
        0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
        0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
        0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
        0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    let mut a0: u32 = 0x67452301;
    let mut b0: u32 = 0xefcdab89;
    let mut c0: u32 = 0x98badcfe;
    let mut d0: u32 = 0x10325476;

    for chunk in msg.chunks_exact(64) {
        let mut m = [0u32; 16];
        for i in 0..16 {
            m[i] = u32::from_le_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let temp = d;
            d = c;
            c = b;
            let sum = a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(m[g]);
            b = b.wrapping_add(sum.rotate_left(S[i]));
            a = temp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut digest = [0u8; 16];
    digest[0..4].copy_from_slice(&a0.to_le_bytes());
    digest[4..8].copy_from_slice(&b0.to_le_bytes());
    digest[8..12].copy_from_slice(&c0.to_le_bytes());
    digest[12..16].copy_from_slice(&d0.to_le_bytes());

    let mut hex = String::with_capacity(32);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_matches_rfc1321_vectors() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"a"), "0cc175b9c0f1b6a831c399e269772661");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            md5_hex(b"message digest"),
            "f96b697d7cb7938d525a2f31aaf161d0"
        );
        assert_eq!(
            md5_hex(b"abcdefghijklmnopqrstuvwxyz"),
            "c3fcd3d76192e4007dfb496cca67e13b"
        );
    }

    #[test]
    fn lastfm_signature_sorts_keys_and_excludes_format() {
        let mut params = BTreeMap::new();
        params.insert("method".into(), "auth.getSession".into());
        params.insert("api_key".into(), "KEY123".into());
        params.insert("token".into(), "TOK456".into());
        params.insert("format".into(), "json".into());

        let expected = md5_hex(b"api_keyKEY123methodauth.getSessiontokenTOK456SECRET789");
        assert_eq!(lastfm_signature(&params, "SECRET789"), expected);
    }

    #[test]
    fn parses_lastfm_credentials_flexibly() {
        assert_eq!(
            parse_lastfm_creds("abc123 def456").unwrap(),
            ("abc123".into(), "def456".into())
        );
        assert_eq!(
            parse_lastfm_creds("abc123:def456").unwrap(),
            ("abc123".into(), "def456".into())
        );
        assert!(parse_lastfm_creds("onlyone").is_err());
    }
}
