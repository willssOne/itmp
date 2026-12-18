//! The HTTP side: listener, one thread per connection, auth, routing and the endpoint handlers.
//! Nothing here touches the App. Phone commands leave through the `on_cmd` callback, and
//! `/state` reads the snapshot that `publish_now_playing` keeps.

use super::advertise::Advertiser;
use super::auth::{self, Check};
use super::http::{self, ReadError, Reply, Request};
use super::media;
use super::{cache, lock, PairedDevice, RemoteCmd, Shared, State};
use serde_json::{json, Value};
use std::io::{self, BufReader};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// The port range the server tries, in order.
pub const PORT_MIN: u16 = 47853;
pub const PORT_MAX: u16 = 47863;
/// Idle keep-alive connections close after this long.
const IDLE_TIMEOUT: Duration = Duration::from_secs(15);
/// A single blocking write (one chunk of a big file) may take this long.
const WRITE_TIMEOUT: Duration = Duration::from_secs(60);
const ACCEPT_POLL: Duration = Duration::from_millis(40);

/// A running listener. Dropping it stops accepting, and drops the advertisement.
pub struct Running {
    pub port: u16,
    stop: Arc<AtomicBool>,
    pub adv: Option<Advertiser>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Stops the Bonjour helper (its Drop kills the process).
        drop(self.adv.take());
    }
}

/// Binds the first free port in the range on all interfaces.
pub(super) fn bind_lan() -> Result<TcpListener, String> {
    for port in PORT_MIN..=PORT_MAX {
        if let Ok(listener) = TcpListener::bind(("0.0.0.0", port)) {
            return Ok(listener);
        }
    }
    Err(format!("Ports {PORT_MIN}-{PORT_MAX} are all in use by other programs"))
}

/// Starts accepting on `listener` in a background thread.
pub(super) fn spawn(listener: TcpListener, sh: Arc<Shared>) -> Result<Running, String> {
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    thread::Builder::new()
        .name("connect-accept".into())
        .spawn(move || accept_loop(listener, sh, flag))
        .map_err(|e| e.to_string())?;
    Ok(Running {
        port,
        stop,
        adv: None,
    })
}

fn accept_loop(listener: TcpListener, sh: Arc<Shared>, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let (sh, stop) = (sh.clone(), stop.clone());
                let _ = thread::Builder::new()
                    .name("connect-conn".into())
                    .spawn(move || serve_conn(stream, &sh, &stop));
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(ACCEPT_POLL),
            Err(_) => thread::sleep(Duration::from_millis(200)),
        }
    }
}

/// Serves requests on one connection until it closes, idles out, or the server stops.
fn serve_conn(stream: TcpStream, sh: &Shared, stop: &AtomicBool) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(IDLE_TIMEOUT));
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let mut reader = BufReader::new(stream);
    while !stop.load(Ordering::SeqCst) {
        let req = match http::read_request(&mut reader, http::MAX_BODY) {
            Ok(req) => req,
            Err(ReadError::Status(code, msg)) => {
                let _ = http::write_reply(reader.get_mut(), Reply::error(code, msg), None, false);
                return;
            }
            Err(ReadError::Closed) => return,
        };
        let keep_alive = req.keep_alive && !stop.load(Ordering::SeqCst);
        let reply = route(sh, &req);
        if http::write_reply(reader.get_mut(), reply, req.header("range"), keep_alive).is_err()
            || !keep_alive
        {
            return;
        }
    }
}

/// Picks the handler for one request. Only `/hello` and `/pair` skip the signature check.
pub(super) fn route(sh: &Shared, req: &Request) -> Reply {
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/hello") => return hello(sh),
        ("POST", "/pair") => return pair(sh, &req.body),
        _ => {}
    }
    let device = match authenticate(sh, req) {
        Ok(id) => id,
        Err(msg) => return Reply::error(401, msg),
    };

    let segs: Vec<&str> = req.path.trim_start_matches('/').split('/').collect();
    match (req.method.as_str(), segs.as_slice()) {
        ("GET", ["state"]) => state_reply(sh),
        ("POST", ["play"]) => command(sh, RemoteCmd::Play),
        ("POST", ["pause"]) => command(sh, RemoteCmd::Pause),
        ("POST", ["next"]) => command(sh, RemoteCmd::Next),
        ("POST", ["previous"]) => command(sh, RemoteCmd::Previous),
        ("POST", ["seek", secs]) => match secs.parse::<f64>() {
            Ok(s) if s.is_finite() && s >= 0.0 => command(sh, RemoteCmd::Seek(s)),
            _ => Reply::error(400, "Seconds must be a number of 0 or more"),
        },
        ("POST", ["volume", v]) => match v.parse::<u8>() {
            Ok(v) if v <= 100 => command(sh, RemoteCmd::Volume(v)),
            _ => Reply::error(400, "Volume is 0 to 100"),
        },
        ("GET", ["audio", "current"]) => {
            let lib = media::library(sh);
            let playing = lock(&sh.now).np.file.clone();
            match playing.filter(|f| media::is_song(&lib, f)) {
                Some(file) => media::audio(sh, &file),
                None => Reply::error(404, "Nothing is playing"),
            }
        }
        ("GET", ["audio", raw]) => {
            let lib = media::library(sh);
            match media::song_key(&lib, raw) {
                Some(file) => media::audio(sh, &file),
                None => Reply::error(404, "Not in library"),
            }
        }
        ("GET", ["cover", raw]) => {
            let lib = media::library(sh);
            match media::song_key(&lib, raw) {
                Some(file) => media::cover(sh, &lib, &file),
                None => Reply::error(404, "Not in library"),
            }
        }
        ("GET", ["lyrics", raw]) => {
            let lib = media::library(sh);
            match media::song_key(&lib, raw) {
                Some(file) => media::lyrics(sh, &file),
                None => Reply::error(404, "Not in library"),
            }
        }
        ("GET", ["library"]) => Reply::Json(200, media::library_json(&media::library(sh))),
        ("GET", ["outbox"]) => outbox(sh, &device),
        ("POST", ["outbox", "done", raw]) => outbox_done(sh, &device, raw),
        _ => Reply::error(404, "Not found"),
    }
}

/// Checks `X-Pear-Device`, `X-Pear-Time` and `X-Pear-Sig`. Returns the device id on success.
fn authenticate(sh: &Shared, req: &Request) -> Result<String, &'static str> {
    let (Some(id), Some(time), Some(sig)) = (
        req.header("x-pear-device"),
        req.header("x-pear-time"),
        req.header("x-pear-sig"),
    ) else {
        return Err("Missing signature headers");
    };
    let mut guard = lock(&sh.state);
    let st: &mut State = &mut guard;
    let dev = st
        .devices
        .iter_mut()
        .find(|d| d.id == id)
        .ok_or("Unknown device")?;
    let now = cache::now_ts();
    auth::verify(
        &dev.key,
        &req.method,
        &req.target,
        time,
        sig,
        &req.body,
        now,
    )?;
    dev.last_seen = now;
    st.seen.insert(id.to_string(), Instant::now());
    Ok(id.to_string())
}

fn hello(sh: &Shared) -> Reply {
    Reply::Json(
        200,
        json!({"pc_id": sh.pc_id, "pc_name": sh.pc_name, "v": 2}),
    )
}

/// `POST /pair`: the code must be open and right. Pairing again with the same `device_id`
/// replaces the key.
fn pair(sh: &Shared, body: &[u8]) -> Reply {
    let Ok(v) = serde_json::from_slice::<Value>(body) else {
        return Reply::error(400, "Body must be JSON");
    };
    let device_id = v["device_id"].as_str().unwrap_or("").trim().to_string();
    if !valid_device_id(&device_id) {
        return Reply::error(400, "device_id must be 1 to 64 letters, digits or dashes");
    }
    let name = clean_name(v["name"].as_str().unwrap_or(""));
    let guess = match &v["code"] {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => format!("{:06}", n.as_u64().unwrap_or(0)),
        _ => String::new(),
    };

    let mut st = lock(&sh.state);
    match auth::check_code(&mut st.pairing, &guess, Instant::now()) {
        Check::Closed => Reply::error(409, "Pairing isn't open on the PC"),
        Check::Wrong => Reply::error(403, "Wrong code"),
        Check::Accepted => {
            let key = auth::new_key();
            match st.devices.iter_mut().find(|d| d.id == device_id) {
                Some(d) => {
                    d.name = name;
                    d.key = key.clone();
                }
                None => st.devices.push(PairedDevice {
                    id: device_id,
                    name,
                    key: key.clone(),
                    last_seen: cache::now_ts(),
                    outbox: Vec::new(),
                }),
            }
            sh.persist(&st);
            Reply::Json(
                200,
                json!({"pc_id": sh.pc_id, "pc_name": sh.pc_name, "key": key}),
            )
        }
    }
}

fn state_reply(sh: &Shared) -> Reply {
    let now = lock(&sh.now);
    let np = &now.np;
    Reply::Json(
        200,
        json!({
            "title": np.title,
            "artist": np.artist,
            "album": np.album,
            "file": np.file,
            "duration": np.duration,
            "position": np.position,
            "playing": np.playing,
            "volume": np.volume,
            "version": now.version,
            "cover": np.cover,
        }),
    )
}

/// Hands a transport command to the App. Returns right away; the App acts on its next frame.
fn command(sh: &Shared, cmd: RemoteCmd) -> Reply {
    let sink = lock(&sh.state).on_cmd.clone();
    if let Some(run) = sink {
        run(cmd);
    }
    Reply::Json(200, json!({"ok": true}))
}

fn outbox(sh: &Shared, device: &str) -> Reply {
    let st = lock(&sh.state);
    let files = st
        .devices
        .iter()
        .find(|d| d.id == device)
        .map(|d| d.outbox.clone())
        .unwrap_or_default();
    Reply::Json(200, json!({ "files": files }))
}

/// `POST /outbox/done/<file>`: the phone saved the song, so it leaves the outbox.
fn outbox_done(sh: &Shared, device: &str, raw: &str) -> Reply {
    let lib = media::library(sh);
    let Some(file) = media::song_key(&lib, raw) else {
        return Reply::error(404, "Not in library");
    };
    let mut st = lock(&sh.state);
    let removed = st
        .devices
        .iter_mut()
        .find(|d| d.id == device)
        .map(|d| {
            let before = d.outbox.len();
            d.outbox.retain(|f| *f != file);
            d.outbox.len() != before
        })
        .unwrap_or(false);
    if removed {
        sh.persist(&st);
    }
    Reply::Json(200, json!({"ok": true}))
}

/// 1 to 64 ASCII letters, digits or dashes.
fn valid_device_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Trims, drops control characters, caps the length. Empty becomes "iPhone".
fn clean_name(raw: &str) -> String {
    let name: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(60)
        .collect();
    if name.trim().is_empty() {
        "iPhone".to_string()
    } else {
        name
    }
}
