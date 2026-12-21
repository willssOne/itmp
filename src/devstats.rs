//! Live numbers for the developer overlay (Ctrl+Shift+D): how long resolving and buffering take,
//! what comes from the network or the cache, and a log of recent events. Recording is always on
//! and cheap (atomics and one short-lived lock), so the overlay shows what already happened.
//! `PEAR_DEBUG=1` also prints every event to stderr.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const MAX_EVENTS: usize = 200;

pub static YTDLP_CALLS: AtomicU64 = AtomicU64::new(0);
pub static YTDLP_MS: AtomicU64 = AtomicU64::new(0);
pub static RESOLVE_HITS: AtomicU64 = AtomicU64::new(0);
pub static RESOLVE_MISSES: AtomicU64 = AtomicU64::new(0);
pub static NET_BLOCKS: AtomicU64 = AtomicU64::new(0);
pub static NET_BYTES: AtomicU64 = AtomicU64::new(0);
pub static NET_MS: AtomicU64 = AtomicU64::new(0);
pub static CACHE_BLOCKS: AtomicU64 = AtomicU64::new(0);
pub static CACHE_BYTES: AtomicU64 = AtomicU64::new(0);
pub static WARMS: AtomicU64 = AtomicU64::new(0);

/// The stream that is playing now.
#[derive(Clone, Default)]
pub struct StreamInfo {
    pub title: String,
    pub source: String,
    pub format: String,
    pub length: u64,
    pub bytes_per_sec: u64,
    /// One flag per 256 KiB block (or HLS segment): true once it is in memory.
    pub ready: Vec<bool>,
    /// Time from pressing play to the first audio block being ready.
    pub start_ms: u64,
    /// Time yt-dlp spent finding the audio URL (0 when it came from the warm cache).
    pub resolve_ms: u64,
    /// Time until every block was in memory.
    pub complete_ms: Option<u64>,
    pub opened: Option<Instant>,
    pub prefix: String,
}

struct State {
    events: VecDeque<(Instant, String)>,
    stream: Option<StreamInfo>,
}

fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(State { events: VecDeque::new(), stream: None }))
}

fn started() -> Instant {
    static T: OnceLock<Instant> = OnceLock::new();
    *T.get_or_init(Instant::now)
}

/// Records one line in the event log.
pub fn event(msg: impl Into<String>) {
    let msg = msg.into();
    let _ = started();
    if std::env::var_os("PEAR_DEBUG").is_some() {
        eprintln!("[pear] {msg}");
    }
    if let Ok(mut s) = state().lock() {
        if s.events.len() >= MAX_EVENTS {
            s.events.pop_front();
        }
        s.events.push_back((Instant::now(), msg));
    }
}

/// Counts one yt-dlp run of `elapsed` and logs it as `what`.
pub fn ytdlp(what: &str, elapsed: Duration) {
    YTDLP_CALLS.fetch_add(1, Ordering::Relaxed);
    YTDLP_MS.fetch_add(elapsed.as_millis() as u64, Ordering::Relaxed);
    event(format!("yt-dlp {what}: {} ms", elapsed.as_millis()));
}

/// Counts a block served from the network (`net`) or from memory/disk.
pub fn block(prefix: &str, index: usize, bytes: usize, net: Option<Duration>) {
    match net {
        Some(t) => {
            NET_BLOCKS.fetch_add(1, Ordering::Relaxed);
            NET_BYTES.fetch_add(bytes as u64, Ordering::Relaxed);
            NET_MS.fetch_add(t.as_millis() as u64, Ordering::Relaxed);
        }
        None => {
            CACHE_BLOCKS.fetch_add(1, Ordering::Relaxed);
            CACHE_BYTES.fetch_add(bytes as u64, Ordering::Relaxed);
        }
    }
    let Ok(mut s) = state().lock() else { return };
    let Some(st) = s.stream.as_mut().filter(|st| st.prefix == prefix) else { return };
    if let Some(flag) = st.ready.get_mut(index) {
        *flag = true;
    }
    if st.complete_ms.is_none() && st.ready.iter().all(|r| *r) {
        let ms = st.opened.map(|t| t.elapsed().as_millis() as u64).unwrap_or(0);
        st.complete_ms = Some(ms);
        let title = st.title.clone();
        drop(s);
        event(format!("fully buffered '{title}' in {ms} ms"));
    }
}

/// The stream that just started playing.
pub fn set_stream(info: StreamInfo) {
    if let Ok(mut s) = state().lock() {
        s.stream = Some(info);
    }
}

/// Time from pressing play to the first block, once it is known.
pub fn set_start(ms: u64) {
    if let Ok(mut s) = state().lock() {
        if let Some(st) = s.stream.as_mut() {
            st.start_ms = ms;
        }
    }
}

pub struct Snapshot {
    pub uptime: Duration,
    pub events: Vec<(Duration, String)>,
    pub stream: Option<StreamInfo>,
}

/// A copy of everything, newest events first.
pub fn snapshot() -> Snapshot {
    let s = state().lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    Snapshot {
        uptime: started().elapsed(),
        events: s.events.iter().rev().map(|(t, m)| (now.duration_since(*t), m.clone())).collect(),
        stream: s.stream.clone(),
    }
}

pub fn get(counter: &AtomicU64) -> u64 {
    counter.load(Ordering::Relaxed)
}
