//! Pear Music Connect, built into the app: phones pair once with a 6-digit code, then find
//! this PC on the local network (Bonjour `_pear-music._tcp`) and remote-control it, listen
//! along, and copy songs. Protocol: docs/connect-protocol.md.
//!
//! The UI (Settings → Devices) only uses the public functions in this file.
//!
//! How the pieces fit:
//! - `server` owns the listener and one thread per connection. Request threads never touch the
//!   App.
//! - The authoritative paired-device list lives in `State`. Every change (pair, remove, outbox,
//!   on/off) is written to the library index under the index lock with
//!   `cache::edit_library_fast`, into `Library::paired_devices` / `Library::connect_off`. The
//!   App's own index saves re-read the index first, so they never drop these. The App's in-memory
//!   `lib` copy catches up on its next index reload; nothing in the App reads it for devices.
//! - Phone transport commands go out through the callback given to `init` (main.rs turns them
//!   into `WorkerMsg::Remote`), so they run on the UI thread like the transport buttons.
//! - `/state` reads `NowState`, a copy the App refreshes at most every 250 ms through
//!   `publish_now_playing`. Request threads never wait on the UI.

mod advertise;
mod auth;
mod http;
mod media;
mod server;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::net::{IpAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use crate::cache::{self, Library};

/// A phone that paired with this PC. Stored in the library index (`Library::paired_devices`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairedDevice {
    /// Random id the phone chose when pairing.
    pub id: String,
    /// The phone's name ("Will's iPhone").
    pub name: String,
    /// Shared 32-byte HMAC key, base64.
    pub key: String,
    /// Unix seconds of the last authenticated request.
    #[serde(default)]
    pub last_seen: u64,
    /// Library filenames queued to be copied to this phone (it pulls them when it connects).
    #[serde(default)]
    pub outbox: Vec<String>,
}

/// What Settings → Devices shows.
#[derive(Debug, Clone, Default)]
pub struct Status {
    /// The server is listening (paired phones can reach this PC).
    pub running: bool,
    /// "192.168.1.20:47853", for the help text.
    pub address: Option<String>,
    /// Pairing code on screen right now and seconds left, while pairing is open.
    pub pairing: Option<(String, u64)>,
    /// Ids of paired phones seen in the last ~20 s.
    pub online: Vec<String>,
    /// Last problem worth showing ("Port 47853 is in use").
    pub error: Option<String>,
}

/// A transport command from a phone. Runs on the UI thread, like the matching button.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RemoteCmd {
    Play,
    Pause,
    Next,
    Previous,
    /// Absolute position in seconds.
    Seek(f64),
    /// 0..=100.
    Volume(u8),
}

/// What the app is playing, served on `/state`. Filled in by `publish_now_playing`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NowPlaying {
    /// Library filename; None when nothing is loaded.
    pub file: Option<String>,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Seconds.
    pub duration: f64,
    /// Seconds.
    pub position: f64,
    pub playing: bool,
    /// 0..=100.
    pub volume: u8,
    /// The song has cover art (`/cover/<file>`).
    pub cover: bool,
}

/// Snapshot copies happen at most this often. `/state` is at most this stale.
const PUBLISH_EVERY: Duration = Duration::from_millis(250);
/// A phone counts as online for this long after its last signed request.
const ONLINE_FOR: Duration = Duration::from_secs(20);
/// The LAN address is re-detected at most this often while the server runs.
const IP_EVERY: Duration = Duration::from_secs(15);
/// Random PC id, 16 hex chars, next to the library index.
const PC_ID_FILE: &str = ".connect-id";

type CmdSink = Arc<dyn Fn(RemoteCmd) + Send + Sync>;

/// Mutable state behind one lock. Held only for short bookkeeping, never across network I/O
/// (the one exception is a small index write in `persist`).
#[derive(Default)]
struct State {
    devices: Vec<PairedDevice>,
    /// Monotonic time of each device's last signed request, for `Status::online`.
    seen: HashMap<String, Instant>,
    pairing: Option<auth::Pairing>,
    enabled: bool,
    running: Option<server::Running>,
    error: Option<String>,
    on_cmd: Option<CmdSink>,
    /// Cached LAN address and when it was detected.
    lan_ip: Option<(Instant, Option<IpAddr>)>,
}

/// The `/state` snapshot and its change counter.
#[derive(Default)]
struct NowState {
    np: NowPlaying,
    version: u64,
    last_publish: Option<Instant>,
}

/// Everything the server threads and the UI share. One per process in the app; tests build
/// their own against a temp dir.
pub(crate) struct Shared {
    /// Library directory: holds the index, the PC id file and the transcode cache.
    dir: PathBuf,
    pc_id: String,
    /// "Pear Music on <hostname>": the Bonjour instance name and `/hello`'s `pc_name`.
    pc_name: String,
    state: Mutex<State>,
    now: Mutex<NowState>,
    library: Mutex<Option<media::CachedLibrary>>,
}

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();

fn shared() -> &'static Arc<Shared> {
    SHARED.get_or_init(|| Arc::new(Shared::new(cache::audio_dir())))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    pub(crate) fn new(dir: PathBuf) -> Shared {
        let pc_id = load_or_create_pc_id(&dir);
        let pc_name = format!("Pear Music on {}", host_name());
        Shared {
            dir,
            pc_id,
            pc_name,
            state: Mutex::new(State::default()),
            now: Mutex::new(NowState::default()),
            library: Mutex::new(None),
        }
    }

    /// Opens pairing with a fresh code (replaces any open one). Returns the code.
    pub(crate) fn open_pairing(&self) -> String {
        let mut st = lock(&self.state);
        let pairing = auth::Pairing::open(Instant::now());
        let code = pairing.code().to_string();
        st.pairing = Some(pairing);
        code
    }

    /// Starts the listener and the Bonjour helper unless they already run. Errors go to
    /// `State::error`, which Settings shows.
    fn start_locked(self: &Arc<Self>, st: &mut State) {
        if st.running.is_some() {
            return;
        }
        let listener = match server::bind_lan() {
            Ok(listener) => listener,
            Err(e) => {
                st.error = Some(e);
                return;
            }
        };
        match server::spawn(listener, self.clone()) {
            Ok(mut running) => {
                match advertise::start(&self.pc_name, running.port, &self.pc_id) {
                    Ok(adv) => {
                        running.adv = Some(adv);
                        st.error = None;
                    }
                    Err(e) => st.error = Some(e),
                }
                st.running = Some(running);
            }
            Err(e) => st.error = Some(e),
        }
    }

    /// Writes the device list and the on/off setting into the library index. Callers hold the
    /// state lock, so two changes can't interleave their writes.
    fn persist(&self, st: &State) {
        let devices = st.devices.clone();
        let connect_off = !st.enabled;
        let _ = cache::edit_library_fast(&self.dir, move |lib| {
            lib.paired_devices = devices;
            lib.connect_off = connect_off;
        });
    }
}

/// Called once at startup. Loads paired devices and the on/off setting from `lib`, and starts
/// the server unless it was turned off. `on_cmd` receives phone transport commands.
pub fn init(lib: &Library, on_cmd: impl Fn(RemoteCmd) + Send + Sync + 'static) {
    let sh = shared();
    let mut st = lock(&sh.state);
    st.devices = lib.paired_devices.clone();
    st.enabled = !lib.connect_off;
    st.on_cmd = Some(Arc::new(on_cmd));
    if st.enabled {
        sh.start_locked(&mut st);
    }
}

/// What Settings → Devices shows right now.
pub fn status() -> Status {
    let sh = shared();
    let mut st = lock(&sh.state);
    let now = Instant::now();
    if st.pairing.as_ref().is_some_and(|p| p.expired(now)) {
        st.pairing = None;
    }
    let pairing = st.pairing.as_ref().map(|p| (p.code().to_string(), p.secs_left(now)));
    let online = st
        .seen
        .iter()
        .filter(|(_, at)| now.duration_since(**at) <= ONLINE_FOR)
        .map(|(id, _)| id.clone())
        .collect();
    let port = st.running.as_ref().map(|r| r.port);
    let address = match port {
        Some(port) => lan_ip(&mut st).map(|ip| format!("{ip}:{port}")),
        None => None,
    };
    Status {
        running: port.is_some(),
        address,
        pairing,
        online,
        error: st.error.clone(),
    }
}

/// The authoritative list of paired phones, as the server sees it right now.
pub fn paired_devices() -> Vec<PairedDevice> {
    lock(&shared().state).devices.clone()
}

/// Opens pairing for two minutes and returns the 6-digit code to show.
pub fn start_pairing() -> String {
    shared().open_pairing()
}

/// Closes pairing without pairing anyone.
pub fn stop_pairing() {
    lock(&shared().state).pairing = None;
}

/// Forgets a paired phone. Its next request gets 401.
pub fn remove_device(id: &str) {
    let sh = shared();
    let mut st = lock(&sh.state);
    let before = st.devices.len();
    st.devices.retain(|d| d.id != id);
    st.seen.remove(id);
    if st.devices.len() != before {
        sh.persist(&st);
    }
}

/// Queues library songs for a paired phone to copy (it pulls them from `/outbox`). Files that
/// aren't in the library are skipped.
pub fn send_to_device(id: &str, files: &[String]) {
    let sh = shared();
    // Library first, without the state lock: keeps the lock order simple.
    let lib = media::library(sh);
    let mut st = lock(&sh.state);
    let Some(dev) = st.devices.iter_mut().find(|d| d.id == id) else {
        return;
    };
    let mut changed = false;
    for file in files {
        if lib.entries.contains_key(file) && !dev.outbox.contains(file) {
            dev.outbox.push(file.clone());
            changed = true;
        }
    }
    if changed {
        sh.persist(&st);
    }
}

/// Turns the phone server on or off. Off stops the listener and the Bonjour helper; paired
/// phones stay paired. The choice is saved in the library index.
pub fn set_enabled(on: bool) {
    let sh = shared();
    let mut st = lock(&sh.state);
    st.enabled = on;
    if on {
        sh.start_locked(&mut st);
    } else {
        st.running = None;
        st.pairing = None;
        st.error = None;
    }
    sh.persist(&st);
}

/// Feeds the `/state` snapshot. `make` runs at most every 250 ms, so the App can call this from
/// its frame loop and only pay for the copy a few times a second.
pub fn publish_now_playing(make: impl FnOnce() -> NowPlaying) {
    let mut now = lock(&shared().now);
    if now.last_publish.is_some_and(|t| t.elapsed() < PUBLISH_EVERY) {
        return;
    }
    now.last_publish = Some(Instant::now());
    let mut np = make();
    if !np.duration.is_finite() || np.duration < 0.0 {
        np.duration = 0.0;
    }
    if !np.position.is_finite() || np.position < 0.0 {
        np.position = 0.0;
    }
    if !same_state(&now.np, &np) {
        now.version += 1;
    }
    now.np = np;
}

/// Everything except the position: a change here bumps the `/state` version.
fn same_state(a: &NowPlaying, b: &NowPlaying) -> bool {
    a.file == b.file
        && a.title == b.title
        && a.artist == b.artist
        && a.album == b.album
        && a.duration == b.duration
        && a.playing == b.playing
        && a.volume == b.volume
        && a.cover == b.cover
}

/// IPv4 address of the default route. Cached for a while so `status()` stays cheap.
fn lan_ip(st: &mut State) -> Option<IpAddr> {
    if let Some((at, ip)) = st.lan_ip {
        if at.elapsed() < IP_EVERY {
            return ip;
        }
    }
    let ip = detect_lan_ip();
    st.lan_ip = Some((Instant::now(), ip));
    ip
}

fn detect_lan_ip() -> Option<IpAddr> {
    // Connecting a UDP socket only picks the outgoing interface; no packet is sent.
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (ip.is_ipv4() && !ip.is_loopback()).then_some(ip)
}

/// Reads the PC id, or makes one the first time (8 random bytes as hex).
fn load_or_create_pc_id(dir: &Path) -> String {
    let path = dir.join(PC_ID_FILE);
    if let Ok(raw) = fs::read_to_string(&path) {
        let id = raw.trim();
        if id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return id.to_string();
        }
    }
    let id = auth::hex(&auth::random_bytes::<8>());
    let _ = fs::create_dir_all(dir);
    let _ = fs::write(&path, &id);
    id
}

/// The machine's name, for "Pear Music on <name>".
fn host_name() -> String {
    #[cfg(windows)]
    let raw = std::env::var("COMPUTERNAME").ok();
    #[cfg(not(windows))]
    let raw = fs::read_to_string("/proc/sys/kernel/hostname").ok().or_else(|| {
        crate::proc::cmd("hostname")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    });
    raw.map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "this PC".into())
}

#[cfg(test)]
pub(crate) fn test_shared(dir: PathBuf) -> Arc<Shared> {
    Arc::new(Shared::new(dir))
}
