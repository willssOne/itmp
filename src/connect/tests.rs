//! Unit tests for the Connect server, plus one TCP integration test against a real listener on
//! 127.0.0.1 (ephemeral port). The integration test uses its own `Shared` over a temp dir, so it
//! never touches the user's library.

use super::auth::{self, Check, Pairing, PAIR_TTL};
use super::http::{self, RangeSpec, ReadError, Reply};
use super::media;
use super::server;
use super::Shared;
use crate::cache::Library;
use base64::Engine as _;
use serde_json::{json, Value};
use std::io::{BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn key_bytes(key_b64: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(key_b64)
        .expect("valid base64 key")
}

// ---- signatures ----

#[test]
fn signature_accepts_a_good_request() {
    let key = auth::new_key();
    let now = 1_800_000_000u64;
    let time = now.to_string();
    let body = br#"{"a":1}"#;
    let sig = auth::sign(&key_bytes(&key), "POST", "/seek/30?x=1", &time, body);
    assert_eq!(
        auth::verify(&key, "POST", "/seek/30?x=1", &time, &sig, body, now),
        Ok(())
    );
    // Uppercase hex is the same signature.
    let upper = sig.to_ascii_uppercase();
    assert_eq!(
        auth::verify(&key, "POST", "/seek/30?x=1", &time, &upper, body, now),
        Ok(())
    );
}

#[test]
fn signature_rejects_changed_inputs_and_wrong_keys() {
    let key = auth::new_key();
    let now = 1_800_000_000u64;
    let time = now.to_string();
    let sig = auth::sign(&key_bytes(&key), "POST", "/play", &time, b"");
    // Different body, method, path, or key all fail with a bad signature.
    assert_eq!(
        auth::verify(&key, "POST", "/play", &time, &sig, b"x", now),
        Err("Bad signature")
    );
    assert_eq!(
        auth::verify(&key, "GET", "/play", &time, &sig, b"", now),
        Err("Bad signature")
    );
    assert_eq!(
        auth::verify(&key, "POST", "/pause", &time, &sig, b"", now),
        Err("Bad signature")
    );
    let other = auth::new_key();
    assert_eq!(
        auth::verify(&other, "POST", "/play", &time, &sig, b"", now),
        Err("Bad signature")
    );
    // Garbage in the signature header.
    assert_eq!(
        auth::verify(&key, "POST", "/play", &time, "not-hex", b"", now),
        Err("Bad signature")
    );
}

#[test]
fn signature_rejects_stale_times() {
    let key = auth::new_key();
    let now = 1_800_000_000u64;
    let sign_at = |t: u64| {
        let time = t.to_string();
        let sig = auth::sign(&key_bytes(&key), "GET", "/state", &time, b"");
        (time, sig)
    };
    // 120 s either way is still fine, 121 s is stale.
    let (time, sig) = sign_at(now - 120);
    assert_eq!(auth::verify(&key, "GET", "/state", &time, &sig, b"", now), Ok(()));
    let (time, sig) = sign_at(now + 120);
    assert_eq!(auth::verify(&key, "GET", "/state", &time, &sig, b"", now), Ok(()));
    let (time, sig) = sign_at(now - 121);
    assert_eq!(
        auth::verify(&key, "GET", "/state", &time, &sig, b"", now),
        Err("Stale request")
    );
    let (time, sig) = sign_at(now + 3600);
    assert_eq!(
        auth::verify(&key, "GET", "/state", &time, &sig, b"", now),
        Err("Stale request")
    );
    assert_eq!(
        auth::verify(&key, "GET", "/state", "soon", &sig, b"", now),
        Err("Bad time")
    );
}

#[test]
fn media_requests_accept_signatures_up_to_six_hours_old() {
    let key = auth::new_key();
    let raw = key_bytes(&key);
    let now = 1_800_000_000u64;
    let check = |method: &str, target: &str, t: u64| {
        let time = t.to_string();
        let sig = auth::sign(&raw, method, target, &time, b"");
        auth::verify(&key, method, target, &time, &sig, b"", now)
    };
    // GET /audio/ and /cover/: the signature may be up to 6 hours old.
    assert_eq!(check("GET", "/audio/current", now - 3600), Ok(()));
    assert_eq!(check("GET", "/audio/Song%20One.mp3?x=1", now - 6 * 3600), Ok(()));
    assert_eq!(check("GET", "/cover/a.jpg", now - 5 * 3600), Ok(()));
    assert_eq!(check("GET", "/audio/a.mp3", now - 6 * 3600 - 1), Err("Stale request"));
    // Future times stay limited to 120 s, media or not.
    assert_eq!(check("GET", "/audio/a.mp3", now + 120), Ok(()));
    assert_eq!(check("GET", "/audio/a.mp3", now + 121), Err("Stale request"));
    // Everything else keeps the 120 s window.
    assert_eq!(check("GET", "/library", now - 3600), Err("Stale request"));
    assert_eq!(check("GET", "/state", now - 121), Err("Stale request"));
    assert_eq!(check("POST", "/audio/a.mp3", now - 3600), Err("Stale request"));
    assert_eq!(check("GET", "/audiobook/x", now - 3600), Err("Stale request"));
    // A bad signature on an old media request is still refused.
    let time = (now - 3600).to_string();
    let sig = auth::sign(&raw, "GET", "/audio/a.mp3", &time, b"");
    assert_eq!(
        auth::verify(&key, "GET", "/audio/b.mp3", &time, &sig, b"", now),
        Err("Bad signature")
    );
}

// ---- pairing codes ----

#[test]
fn pairing_accepts_the_right_code_once() {
    let t0 = Instant::now();
    let mut slot = Some(Pairing::with_code("123456".into(), t0));
    assert_eq!(auth::check_code(&mut slot, "000000", t0), Check::Wrong);
    assert_eq!(auth::check_code(&mut slot, "123456", t0), Check::Accepted);
    assert!(slot.is_none());
    assert_eq!(auth::check_code(&mut slot, "123456", t0), Check::Closed);
}

#[test]
fn five_wrong_tries_cancel_the_code() {
    let t0 = Instant::now();
    let mut slot = Some(Pairing::with_code("123456".into(), t0));
    for _ in 0..4 {
        assert_eq!(auth::check_code(&mut slot, "000001", t0), Check::Wrong);
    }
    assert!(slot.is_some(), "still open after four wrong tries");
    // The fifth wrong try cancels the code, so even the right one is refused now.
    assert_eq!(auth::check_code(&mut slot, "000002", t0), Check::Wrong);
    assert!(slot.is_none());
    assert_eq!(auth::check_code(&mut slot, "123456", t0), Check::Closed);
}

#[test]
fn pairing_code_expires_after_two_minutes() {
    let t0 = Instant::now();
    let mut slot = Some(Pairing::with_code("123456".into(), t0));
    let just_before = t0 + PAIR_TTL - Duration::from_secs(1);
    assert_eq!(auth::check_code(&mut slot, "123456", just_before), Check::Accepted);

    let mut slot = Some(Pairing::with_code("123456".into(), t0));
    assert_eq!(auth::check_code(&mut slot, "123456", t0 + PAIR_TTL), Check::Closed);
    assert!(slot.is_none());
}

#[test]
fn pairing_reports_seconds_left() {
    let t0 = Instant::now();
    let p = Pairing::with_code("000000".into(), t0);
    assert_eq!(p.secs_left(t0), 120);
    assert_eq!(p.secs_left(t0 + Duration::from_millis(1500)), 119);
    assert_eq!(p.secs_left(t0 + PAIR_TTL), 0);
}

#[test]
fn random_pairing_codes_are_six_digits() {
    let now = Instant::now();
    for _ in 0..200 {
        let p = Pairing::open(now);
        assert_eq!(p.code().len(), 6);
        assert!(p.code().bytes().all(|b| b.is_ascii_digit()), "{}", p.code());
    }
}

// ---- path and file validation ----

fn library_with(files: &[&str]) -> Library {
    let mut entries = serde_json::Map::new();
    for f in files {
        entries.insert(
            (*f).to_string(),
            json!({"filename": f, "title": "T", "size_bytes": 1, "last_used": 0}),
        );
    }
    serde_json::from_value(json!({ "entries": entries })).expect("library json")
}

#[test]
fn song_names_must_be_library_files() {
    let lib = library_with(&["Song One.mp3", "b.flac"]);
    assert_eq!(
        media::song_key(&lib, "Song%20One.mp3"),
        Some("Song One.mp3".to_string())
    );
    assert_eq!(media::song_key(&lib, "b.flac"), Some("b.flac".to_string()));
    // Unknown files are refused.
    assert_eq!(media::song_key(&lib, "other.mp3"), None);
    assert_eq!(media::song_key(&lib, ""), None);
    // Traversal in every spelling is refused.
    assert_eq!(media::song_key(&lib, ".."), None);
    assert_eq!(media::song_key(&lib, "%2e%2e"), None);
    assert_eq!(media::song_key(&lib, "..%2F..%2Fetc%2Fpasswd"), None);
    assert_eq!(media::song_key(&lib, "..%5Cx"), None);
    assert_eq!(media::song_key(&lib, "%2Fetc%2Fpasswd"), None);
    // Bad percent escapes are refused.
    assert_eq!(media::song_key(&lib, "b%zz.flac"), None);
    // The library index itself is not a song.
    assert_eq!(media::song_key(&lib, ".cache_index.json"), None);
}

// ---- Range and request parsing ----

#[test]
fn range_header_is_resolved_against_the_length() {
    use RangeSpec::*;
    assert_eq!(http::parse_range("bytes=0-499", 1000), Partial(0, 499));
    assert_eq!(http::parse_range("bytes=500-", 1000), Partial(500, 999));
    assert_eq!(http::parse_range("bytes=-200", 1000), Partial(800, 999));
    assert_eq!(http::parse_range("bytes=-5000", 1000), Partial(0, 999));
    assert_eq!(http::parse_range("bytes=900-5000", 1000), Partial(900, 999));
    assert_eq!(http::parse_range("BYTES=1-2", 10), Partial(1, 2));
    assert_eq!(http::parse_range("bytes=1000-", 1000), Unsatisfiable);
    assert_eq!(http::parse_range("bytes=-0", 1000), Unsatisfiable);
    assert_eq!(http::parse_range("bytes=0-0", 0), Unsatisfiable);
    // Multiple ranges, other units and broken headers fall back to the whole file.
    assert_eq!(http::parse_range("bytes=0-1,5-6", 1000), Full);
    assert_eq!(http::parse_range("items=0-1", 1000), Full);
    assert_eq!(http::parse_range("bytes=5-2", 1000), Full);
    assert_eq!(http::parse_range("bytes=abc", 1000), Full);
    assert_eq!(http::parse_range("", 1000), Full);
}

#[test]
fn percent_decoding() {
    assert_eq!(http::percent_decode("a%20b").as_deref(), Some("a b"));
    assert_eq!(http::percent_decode("%C3%A9").as_deref(), Some("é"));
    assert_eq!(http::percent_decode("plain+plus"), Some("plain+plus".into()));
    assert_eq!(http::percent_decode("%zz"), None);
    assert_eq!(http::percent_decode("%2"), None);
    assert_eq!(http::percent_decode("%FF"), None);
}

#[test]
fn request_parsing_reads_line_headers_and_body() {
    let raw = b"POST /pair?x=1 HTTP/1.1\r\nHost: pc\r\ncontent-length: 4\r\n\r\nabcd";
    let mut r = BufReader::new(&raw[..]);
    let req = http::read_request(&mut r, 100).expect("parses");
    assert_eq!(req.method, "POST");
    assert_eq!(req.path, "/pair");
    assert_eq!(req.target, "/pair?x=1");
    assert_eq!(req.header("content-length"), Some("4"));
    assert_eq!(req.body, b"abcd");
    assert!(req.keep_alive, "HTTP/1.1 keeps alive by default");

    let raw = b"GET /state HTTP/1.1\r\nConnection: close\r\n\r\n";
    let req = http::read_request(&mut BufReader::new(&raw[..]), 100).expect("parses");
    assert!(!req.keep_alive);
    assert!(req.body.is_empty());
}

#[test]
fn request_parsing_refuses_oversized_and_chunked_bodies() {
    let raw = b"POST /pair HTTP/1.1\r\nContent-Length: 200\r\n\r\n";
    let err = http::read_request(&mut BufReader::new(&raw[..]), 100).unwrap_err();
    assert!(matches!(err, ReadError::Status(413, _)), "{err:?}");

    let raw = b"POST /pair HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n";
    let err = http::read_request(&mut BufReader::new(&raw[..]), 100).unwrap_err();
    assert!(matches!(err, ReadError::Status(501, _)), "{err:?}");

    let raw = b"GET /x HTTP/1.1\r\n";
    let err = http::read_request(&mut BufReader::new(&raw[..]), 100).unwrap_err();
    assert!(matches!(err, ReadError::Closed), "{err:?}");
}

#[test]
fn file_replies_honor_range_headers() {
    let dir = scratch_dir("range");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("bytes.bin");
    std::fs::write(&path, (0u8..100).collect::<Vec<u8>>()).unwrap();

    let mut out = Vec::new();
    let reply = || Reply::File {
        path: path.clone(),
        content_type: "audio/mp4",
    };
    http::write_reply(&mut out, reply(), Some("bytes=10-19"), false).unwrap();
    let text = String::from_utf8_lossy(&out).into_owned();
    assert!(text.starts_with("HTTP/1.1 206 Partial Content\r\n"), "{text}");
    assert!(text.contains("Content-Range: bytes 10-19/100\r\n"), "{text}");
    assert!(text.contains("Content-Length: 10\r\n"), "{text}");
    assert_eq!(&out[out.len() - 10..], &(10u8..20).collect::<Vec<u8>>()[..]);

    let mut out = Vec::new();
    http::write_reply(&mut out, reply(), Some("bytes=200-"), false).unwrap();
    let text = String::from_utf8_lossy(&out).into_owned();
    assert!(text.starts_with("HTTP/1.1 416 "), "{text}");
    assert!(text.contains("Content-Range: bytes */100\r\n"), "{text}");

    let mut out = Vec::new();
    http::write_reply(&mut out, reply(), None, false).unwrap();
    let text = String::from_utf8_lossy(&out).into_owned();
    assert!(text.starts_with("HTTP/1.1 200 OK\r\n"), "{text}");
    assert!(text.contains("Content-Length: 100\r\n"), "{text}");

    let _ = std::fs::remove_dir_all(&dir);
}

// ---- integration over TCP ----

fn scratch_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!(
        "pear-connect-{name}-{}-{nanos}",
        std::process::id()
    ))
}

/// Minimal client: one request, `Connection: close`, returns (status, body).
fn http_call(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> (u16, Vec<u8>) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes()).unwrap();
    s.write_all(body).unwrap();
    let mut resp = Vec::new();
    s.read_to_end(&mut resp).unwrap();
    let head_end = resp
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("response head");
    let head = String::from_utf8_lossy(&resp[..head_end]).into_owned();
    let status: u16 = head
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .expect("status code");
    (status, resp[head_end + 4..].to_vec())
}

fn json_body(body: &[u8]) -> Value {
    serde_json::from_slice(body).unwrap_or_else(|_| panic!("not JSON: {:?}", String::from_utf8_lossy(body)))
}

#[test]
fn hello_pair_then_signed_state_over_tcp() {
    let dir = scratch_dir("integration");
    let sh = Arc::new(Shared::new(dir.clone()));
    let listener = TcpListener::bind("127.0.0.1:0").expect("ephemeral port");
    let port = listener.local_addr().unwrap().port();
    let _running = server::spawn(listener, sh.clone()).expect("server starts");

    // Unsigned reachability check.
    let (code, body) = http_call(port, "GET", "/hello", &[], b"");
    assert_eq!(code, 200);
    let hello = json_body(&body);
    assert_eq!(hello["v"], 2);
    assert_eq!(hello["pc_id"].as_str().unwrap().len(), 16);
    assert!(hello["pc_name"].as_str().unwrap().starts_with("Pear Music on "));

    // Pairing refuses a wrong code, then accepts the right one.
    let pin = sh.open_pairing();
    let wrong = if pin == "000000" { "111111" } else { "000000" };
    let pair_body = |code: &str| {
        json!({"device_id": "phone-1", "name": "Test phone", "code": code})
            .to_string()
            .into_bytes()
    };
    let (code, body) = http_call(port, "POST", "/pair", &[], &pair_body(wrong));
    assert_eq!(code, 403);
    assert_eq!(json_body(&body)["error"], "Wrong code");

    let (code, body) = http_call(port, "POST", "/pair", &[], &pair_body(&pin));
    assert_eq!(code, 200);
    let paired = json_body(&body);
    let key_b64 = paired["key"].as_str().unwrap().to_string();
    assert_eq!(key_bytes(&key_b64).len(), 32);

    // The code is single use.
    let (code, _) = http_call(port, "POST", "/pair", &[], &pair_body(&pin));
    assert_eq!(code, 409);

    // Signed /state works.
    let key = key_bytes(&key_b64);
    let time = crate::cache::now_ts().to_string();
    let sig = auth::sign(&key, "GET", "/state", &time, b"");
    let headers = [
        ("X-Pear-Device", "phone-1"),
        ("X-Pear-Time", time.as_str()),
        ("X-Pear-Sig", sig.as_str()),
    ];
    let (code, body) = http_call(port, "GET", "/state", &headers, b"");
    assert_eq!(code, 200);
    let state = json_body(&body);
    assert_eq!(state["playing"], false);
    assert_eq!(state["file"], Value::Null);
    assert_eq!(state["cover"], false);

    // Unsigned, bad signature, stale time, unknown device: all 401.
    let (code, _) = http_call(port, "GET", "/state", &[], b"");
    assert_eq!(code, 401);
    let bad_sig = auth::sign(&key, "GET", "/state", &time, b"x");
    let (code, body) = http_call(
        port,
        "GET",
        "/state",
        &[
            ("X-Pear-Device", "phone-1"),
            ("X-Pear-Time", time.as_str()),
            ("X-Pear-Sig", bad_sig.as_str()),
        ],
        b"",
    );
    assert_eq!(code, 401);
    assert_eq!(json_body(&body)["error"], "Bad signature");
    let old = (crate::cache::now_ts() - 500).to_string();
    let old_sig = auth::sign(&key, "GET", "/state", &old, b"");
    let (code, body) = http_call(
        port,
        "GET",
        "/state",
        &[
            ("X-Pear-Device", "phone-1"),
            ("X-Pear-Time", old.as_str()),
            ("X-Pear-Sig", old_sig.as_str()),
        ],
        b"",
    );
    assert_eq!(code, 401);
    assert_eq!(json_body(&body)["error"], "Stale request");
    let ghost_sig = auth::sign(&key, "GET", "/state", &time, b"");
    let (code, body) = http_call(
        port,
        "GET",
        "/state",
        &[
            ("X-Pear-Device", "nobody"),
            ("X-Pear-Time", time.as_str()),
            ("X-Pear-Sig", ghost_sig.as_str()),
        ],
        b"",
    );
    assert_eq!(code, 401);
    assert_eq!(json_body(&body)["error"], "Unknown device");

    // Transport commands: whole seconds for seek, and bad values are refused.
    for (path, want) in [("/seek/30", 200u16), ("/seek/-1", 400), ("/volume/101", 400), ("/play", 200)] {
        let sig = auth::sign(&key, "POST", path, &time, b"");
        let (code, _) = http_call(
            port,
            "POST",
            path,
            &[
                ("X-Pear-Device", "phone-1"),
                ("X-Pear-Time", time.as_str()),
                ("X-Pear-Sig", sig.as_str()),
            ],
            b"",
        );
        assert_eq!(code, want, "{path}");
    }

    // The pairing reached the library index, so it survives a restart.
    let index = std::fs::read_to_string(dir.join(".cache_index.json")).expect("index written");
    assert!(index.contains("phone-1"), "device saved in the index");

    // Removing the phone (what `remove_device` does) makes its next request fail.
    {
        let mut st = super::lock(&sh.state);
        st.devices.retain(|d| d.id != "phone-1");
        sh.persist(&st);
    }
    let (code, _) = http_call(
        port,
        "GET",
        "/state",
        &[
            ("X-Pear-Device", "phone-1"),
            ("X-Pear-Time", time.as_str()),
            ("X-Pear-Sig", sig.as_str()),
        ],
        b"",
    );
    assert_eq!(code, 401);

    drop(_running);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn shared_is_built_for_tests_without_global_state() {
    let dir = scratch_dir("shared");
    let sh = super::test_shared(dir.clone());
    assert_eq!(sh.open_pairing().len(), 6);
    assert!(dir.join(".connect-id").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

