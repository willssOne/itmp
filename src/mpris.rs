//! MPRIS (org.mpris.MediaPlayer2) on the Linux session bus: media keys, playerctl and bar widgets.
//! On Windows the same goes to the system media controls (media keys, volume and lock screen card).
//!
//! The D-Bus service runs on its own thread and blocks on a channel while nothing changes, so it
//! costs nothing when idle. The UI offers a `Snapshot` a few times a second and only real changes
//! go to the bus. Bus calls come back to the UI as `Cmd`. With no session bus, or a name that is
//! already taken, MPRIS stays off and the app starts as usual.
//!
//! The bus name is `org.mpris.MediaPlayer2.<PEAR_MPRIS_NAME>` (default `pearmusic`). Tests set
//! their own name so they never talk to the user's player. Under PEAR_TEST it stays off unless
//! PEAR_MPRIS_NAME is set.
#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]

use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};

/// How often the UI thread checks what to offer the bus.
const CHECK_EVERY: Duration = Duration::from_millis(250);
/// A position this far from where playback should be is a seek.
const SEEK_JUMP_SECS: f64 = 1.5;

/// A request from the bus, run on the UI thread like the transport buttons.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cmd {
    Play,
    Pause,
    PlayPause,
    Stop,
    Next,
    Previous,
    /// Relative seek, in seconds.
    SeekBy(f64),
    /// Absolute position, in seconds.
    SeekTo(f64),
    /// 0..=100.
    Volume(u8),
    Shuffle(bool),
    Loop(LoopStatus),
    /// Bring the window to the front.
    Raise,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LoopStatus {
    #[default]
    Off,
    Track,
    Playlist,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayState {
    #[default]
    Stopped,
    Playing,
    Paused,
}

/// What the bus should report. Built by the App.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    /// Library filename of the loaded song.
    pub file: Option<String>,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Full path of the song's cover image, for `mpris:artUrl`.
    pub cover: Option<PathBuf>,
    /// Seconds; 0 when unknown.
    pub length: f64,
    /// Seconds.
    pub position: f64,
    pub state: PlayState,
    /// 0..=100.
    pub volume: u8,
    pub shuffle: bool,
    pub loop_status: LoopStatus,
}

impl Snapshot {
    /// Same everything except the position, which clients read on demand.
    fn same_state(&self, o: &Snapshot) -> bool {
        self.file == o.file
            && self.title == o.title
            && self.artist == o.artist
            && self.album == o.album
            && self.cover == o.cover
            && self.length.round() == o.length.round()
            && self.state == o.state
            && self.volume == o.volume
            && self.shuffle == o.shuffle
            && self.loop_status == o.loop_status
    }
}

/// Decides whether the bus needs `now` given what it was last sent. Returns `None` when nothing
/// changed, or `Some(seeked)` when it should be sent (`seeked` = the position jumped).
/// `elapsed` is the time since `sent` was sent.
fn send_decision(sent: &Snapshot, elapsed: f64, now: &Snapshot) -> Option<bool> {
    let expected = sent.position
        + if sent.state == PlayState::Playing { elapsed } else { 0.0 };
    let seeked = sent.file.is_some()
        && sent.file == now.file
        && now.file.is_some()
        && (now.position - expected).abs() > SEEK_JUMP_SECS;
    (seeked || !now.same_state(sent)).then_some(seeked)
}

enum Msg {
    Update(Snapshot, bool),
}

struct Publisher {
    tx: Sender<Msg>,
    checked: Instant,
    /// What the bus was last sent, and when.
    sent: Snapshot,
    sent_at: Instant,
}

static PUBLISHER: Mutex<Option<Publisher>> = Mutex::new(None);
static RAISE: AtomicBool = AtomicBool::new(false);

fn lock_pub() -> MutexGuard<'static, Option<Publisher>> {
    PUBLISHER.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts the bus service. `on_cmd` gets requests from the bus; it may run on any thread.
pub fn init(on_cmd: impl Fn(Cmd) + Send + Sync + 'static) {
    let Some(tx) = start(std::sync::Arc::new(on_cmd)) else { return };
    let now = Instant::now();
    *lock_pub() = Some(Publisher { tx, checked: now, sent: Snapshot::default(), sent_at: now });
}

/// Offers the current state. `make` runs at most every 250 ms, and only builds the snapshot then.
/// Call it from the UI frame loop.
pub fn publish(make: impl FnOnce() -> Snapshot) {
    let mut guard = lock_pub();
    let Some(p) = guard.as_mut() else { return };
    if p.checked.elapsed() < CHECK_EVERY {
        return;
    }
    p.checked = Instant::now();
    let now = make();
    if let Some(seeked) = send_decision(&p.sent, p.sent_at.elapsed().as_secs_f64(), &now) {
        let _ = p.tx.send(Msg::Update(now.clone(), seeked));
        p.sent = now;
        p.sent_at = Instant::now();
    }
}

/// Asks the window to come forward (MPRIS Raise). The UI calls `take_raise` each frame.
pub fn request_raise() {
    RAISE.store(true, Ordering::Relaxed);
}

/// True once after each Raise request from the bus.
pub fn take_raise() -> bool {
    RAISE.swap(false, Ordering::Relaxed)
}

/// Bus name suffix, or None when MPRIS should stay off.
fn bus_suffix() -> Option<String> {
    let raw = std::env::var("PEAR_MPRIS_NAME").ok().filter(|s| !s.trim().is_empty());
    if raw.is_none() && std::env::var_os("PEAR_TEST").is_some() {
        return None;
    }
    let name = raw.unwrap_or_else(|| "pearmusic".into());
    Some(
        name.chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
            .collect(),
    )
}

/// Object path that identifies a song to clients (`mpris:trackid`).
fn track_id(file: Option<&str>) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    match file {
        Some(f) => {
            let mut h = DefaultHasher::new();
            f.hash(&mut h);
            format!("/org/mpris/MediaPlayer2/Track/{:x}", h.finish())
        }
        None => "/org/mpris/MediaPlayer2/TrackList/NoTrack".into(),
    }
}

#[cfg(target_os = "linux")]
fn start(ctl: std::sync::Arc<dyn Fn(Cmd) + Send + Sync>) -> Option<Sender<Msg>> {
    let suffix = bus_suffix()?;
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("pear-mpris".into())
        .spawn(move || bus::serve(suffix, ctl, rx))
        .ok()?;
    Some(tx)
}

#[cfg(windows)]
fn start(ctl: std::sync::Arc<dyn Fn(Cmd) + Send + Sync>) -> Option<Sender<Msg>> {
    bus_suffix()?;
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("pear-media-keys".into())
        .spawn(move || {
            if let Err(e) = keys::serve(ctl, rx) {
                crate::devstats::event(format!("no media keys: {e}"));
            }
        })
        .ok()?;
    Some(tx)
}

/// The Windows system media controls of the app's window.
#[cfg(windows)]
mod keys {
    use super::{Cmd, LoopStatus, Msg, PlayState, Receiver, Snapshot};
    use std::{sync::Arc, time::Duration};
    use windows::{
        core::{factory, Interface, BOOL, HSTRING},
        Foundation::{TimeSpan, TypedEventHandler},
        Media::{
            AutoRepeatModeChangeRequestedEventArgs, MediaPlaybackAutoRepeatMode, MediaPlaybackStatus, MediaPlaybackType,
            PlaybackPositionChangeRequestedEventArgs, ShuffleEnabledChangeRequestedEventArgs, SystemMediaTransportControls,
            SystemMediaTransportControlsButton as Button, SystemMediaTransportControlsButtonPressedEventArgs,
            SystemMediaTransportControlsTimelineProperties,
        },
        Storage::{StorageFile, Streams::RandomAccessStreamReference},
        Win32::{
            Foundation::{HWND, LPARAM},
            System::{
                Com::{CoInitializeEx, COINIT_MULTITHREADED},
                WinRT::ISystemMediaTransportControlsInterop,
            },
            UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible},
        },
    };

    type Ctl = Arc<dyn Fn(Cmd) + Send + Sync>;

    fn own_window() -> Option<HWND> {
        unsafe extern "system" fn look(hwnd: HWND, found: LPARAM) -> BOOL {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let ours = pid == std::process::id() && IsWindowVisible(hwnd).as_bool();
            if ours {
                *(found.0 as *mut HWND) = hwnd;
            }
            BOOL::from(!ours)
        }
        let mut found = HWND::default();
        // Stopping early counts as an error.
        let _ = unsafe { EnumWindows(Some(look), LPARAM(&mut found as *mut HWND as isize)) };
        (!found.is_invalid()).then_some(found)
    }

    fn span(secs: f64) -> TimeSpan {
        TimeSpan { Duration: (secs.max(0.0) * 1e7) as i64 }
    }

    fn connect(controls: &SystemMediaTransportControls, ctl: Ctl) -> windows::core::Result<()> {
        controls.SetIsEnabled(true)?;
        controls.SetIsPlayEnabled(true)?;
        controls.SetIsPauseEnabled(true)?;
        controls.SetIsStopEnabled(true)?;
        controls.SetIsNextEnabled(true)?;
        controls.SetIsPreviousEnabled(true)?;
        let c = ctl.clone();
        controls.ButtonPressed(&TypedEventHandler::<_, SystemMediaTransportControlsButtonPressedEventArgs>::new(
            move |_, e| {
                let Some(e) = e.as_ref() else { return Ok(()) };
                match e.Button()? {
                    Button::Play => c(Cmd::Play),
                    Button::Pause => c(Cmd::Pause),
                    Button::Stop => c(Cmd::Stop),
                    Button::Next => c(Cmd::Next),
                    Button::Previous => c(Cmd::Previous),
                    _ => {}
                }
                Ok(())
            },
        ))?;
        let c = ctl.clone();
        controls.PlaybackPositionChangeRequested(&TypedEventHandler::<_, PlaybackPositionChangeRequestedEventArgs>::new(
            move |_, e| {
                if let Some(e) = e.as_ref() {
                    c(Cmd::SeekTo(e.RequestedPlaybackPosition()?.Duration as f64 / 1e7));
                }
                Ok(())
            },
        ))?;
        let c = ctl.clone();
        controls.ShuffleEnabledChangeRequested(&TypedEventHandler::<_, ShuffleEnabledChangeRequestedEventArgs>::new(
            move |_, e| {
                if let Some(e) = e.as_ref() {
                    c(Cmd::Shuffle(e.RequestedShuffleEnabled()?));
                }
                Ok(())
            },
        ))?;
        controls.AutoRepeatModeChangeRequested(&TypedEventHandler::<_, AutoRepeatModeChangeRequestedEventArgs>::new(
            move |_, e| {
                if let Some(e) = e.as_ref() {
                    ctl(Cmd::Loop(match e.RequestedAutoRepeatMode()? {
                        MediaPlaybackAutoRepeatMode::Track => LoopStatus::Track,
                        MediaPlaybackAutoRepeatMode::List => LoopStatus::Playlist,
                        _ => LoopStatus::Off,
                    }));
                }
                Ok(())
            },
        ))?;
        Ok(())
    }

    fn song(controls: &SystemMediaTransportControls, s: &Snapshot) -> windows::core::Result<()> {
        let card = controls.DisplayUpdater()?;
        card.ClearAll()?;
        card.SetType(MediaPlaybackType::Music)?;
        let music = card.MusicProperties()?;
        music.SetTitle(&HSTRING::from(&s.title))?;
        music.SetArtist(&HSTRING::from(&s.artist))?;
        music.SetAlbumTitle(&HSTRING::from(&s.album))?;
        // Forward slashes and relative parts are refused here.
        let cover = s.cover.as_ref().and_then(|p| std::fs::canonicalize(p).ok());
        if let Some(path) = cover {
            let path = path.to_string_lossy().trim_start_matches(r"\\?\").to_string();
            let picture = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))
                .and_then(|f| f.get())
                .and_then(|f| RandomAccessStreamReference::CreateFromFile(&f));
            if let Ok(picture) = picture {
                card.SetThumbnail(&picture)?;
            }
        }
        card.Update()
    }

    fn state(controls: &SystemMediaTransportControls, s: &Snapshot) -> windows::core::Result<()> {
        controls.SetPlaybackStatus(match s.state {
            PlayState::Playing => MediaPlaybackStatus::Playing,
            PlayState::Paused => MediaPlaybackStatus::Paused,
            PlayState::Stopped => MediaPlaybackStatus::Stopped,
        })?;
        controls.SetShuffleEnabled(s.shuffle)?;
        controls.SetAutoRepeatMode(match s.loop_status {
            LoopStatus::Off => MediaPlaybackAutoRepeatMode::None,
            LoopStatus::Track => MediaPlaybackAutoRepeatMode::Track,
            LoopStatus::Playlist => MediaPlaybackAutoRepeatMode::List,
        })?;
        let line = SystemMediaTransportControlsTimelineProperties::new()?;
        line.SetStartTime(span(0.0))?;
        line.SetMinSeekTime(span(0.0))?;
        line.SetEndTime(span(s.length))?;
        line.SetMaxSeekTime(span(s.length))?;
        line.SetPosition(span(s.position.min(s.length)))?;
        controls.UpdateTimelineProperties(&line)
    }

    pub(super) fn serve(ctl: Ctl, rx: Receiver<Msg>) -> windows::core::Result<()> {
        // The first news comes from the window's first frames.
        let Ok(mut msg) = rx.recv() else { return Ok(()) };
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mut window = own_window();
        for _ in 0..40 {
            if window.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
            window = own_window();
        }
        let Some(window) = window else { return Ok(()) };
        let interop = factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        let controls: SystemMediaTransportControls = unsafe { interop.GetForWindow(window) }?;
        connect(&controls, ctl)?;
        let mut shown = Snapshot::default();
        loop {
            let Msg::Update(s, _) = msg;
            if (&s.file, &s.title, &s.artist, &s.album, &s.cover)
                != (&shown.file, &shown.title, &shown.artist, &shown.album, &shown.cover)
            {
                let _ = song(&controls, &s);
            }
            let _ = state(&controls, &s);
            shown = s;
            let Ok(next) = rx.recv() else { return Ok(()) };
            msg = next;
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn start(_ctl: std::sync::Arc<dyn Fn(Cmd) + Send + Sync>) -> Option<Sender<Msg>> {
    None
}

#[cfg(target_os = "linux")]
mod bus {
    use super::{track_id, Cmd, LoopStatus, Msg, PlayState, Receiver, Snapshot};
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex, MutexGuard},
        time::Instant,
    };
    use zbus::{
        interface,
        zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value},
    };

    const PATH: &str = "/org/mpris/MediaPlayer2";
    const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
    type Ctl = Arc<dyn Fn(Cmd) + Send + Sync>;

    /// The state the bus reads. Position is the snapshot's position plus time since it arrived.
    struct Live {
        snap: Snapshot,
        at: Instant,
    }

    impl Live {
        fn position(&self) -> f64 {
            let mut p = self.snap.position;
            if self.snap.state == PlayState::Playing {
                p += self.at.elapsed().as_secs_f64();
            }
            if self.snap.length > 0.0 {
                p = p.min(self.snap.length);
            }
            p.max(0.0)
        }
    }

    fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    struct Root {
        ctl: Ctl,
    }

    #[interface(name = "org.mpris.MediaPlayer2")]
    impl Root {
        fn raise(&self) {
            (self.ctl)(Cmd::Raise);
        }

        fn quit(&self) {}

        #[zbus(property)]
        fn can_quit(&self) -> bool {
            false
        }

        #[zbus(property)]
        fn can_raise(&self) -> bool {
            true
        }

        #[zbus(property)]
        fn has_track_list(&self) -> bool {
            false
        }

        #[zbus(property)]
        fn identity(&self) -> String {
            "Pear Music".into()
        }

        #[zbus(property)]
        fn desktop_entry(&self) -> String {
            "pear-music".into()
        }

        #[zbus(property)]
        fn supported_uri_schemes(&self) -> Vec<String> {
            Vec::new()
        }

        #[zbus(property)]
        fn supported_mime_types(&self) -> Vec<String> {
            Vec::new()
        }
    }

    struct Player {
        ctl: Ctl,
        live: Arc<Mutex<Live>>,
    }

    #[interface(name = "org.mpris.MediaPlayer2.Player")]
    impl Player {
        fn next(&self) {
            (self.ctl)(Cmd::Next);
        }

        fn previous(&self) {
            (self.ctl)(Cmd::Previous);
        }

        fn pause(&self) {
            (self.ctl)(Cmd::Pause);
        }

        fn play_pause(&self) {
            (self.ctl)(Cmd::PlayPause);
        }

        fn stop(&self) {
            (self.ctl)(Cmd::Stop);
        }

        fn play(&self) {
            (self.ctl)(Cmd::Play);
        }

        /// Offset in microseconds.
        fn seek(&self, offset: i64) {
            (self.ctl)(Cmd::SeekBy(offset as f64 / 1e6));
        }

        /// Only for the song that is playing now.
        fn set_position(&self, track_id: ObjectPath<'_>, position: i64) {
            let current = track_id_of(&lock(&self.live).snap);
            if track_id.as_str() == current {
                (self.ctl)(Cmd::SeekTo(position as f64 / 1e6));
            }
        }

        fn open_uri(&self, _uri: String) {}

        #[zbus(property)]
        fn playback_status(&self) -> String {
            status(lock(&self.live).snap.state).into()
        }

        #[zbus(property)]
        fn loop_status(&self) -> String {
            loop_name(lock(&self.live).snap.loop_status).into()
        }

        #[zbus(property)]
        fn set_loop_status(&self, value: String) {
            let l = match value.as_str() {
                "Track" => LoopStatus::Track,
                "Playlist" => LoopStatus::Playlist,
                _ => LoopStatus::Off,
            };
            (self.ctl)(Cmd::Loop(l));
        }

        #[zbus(property)]
        fn rate(&self) -> f64 {
            1.0
        }

        #[zbus(property)]
        fn minimum_rate(&self) -> f64 {
            1.0
        }

        #[zbus(property)]
        fn maximum_rate(&self) -> f64 {
            1.0
        }

        #[zbus(property)]
        fn shuffle(&self) -> bool {
            lock(&self.live).snap.shuffle
        }

        #[zbus(property)]
        fn set_shuffle(&self, value: bool) {
            (self.ctl)(Cmd::Shuffle(value));
        }

        #[zbus(property)]
        fn metadata(&self) -> HashMap<String, OwnedValue> {
            metadata(&lock(&self.live).snap)
        }

        #[zbus(property)]
        fn volume(&self) -> f64 {
            f64::from(lock(&self.live).snap.volume) / 100.0
        }

        #[zbus(property)]
        fn set_volume(&self, value: f64) {
            let v = (value * 100.0).round().clamp(0.0, 100.0) as u8;
            (self.ctl)(Cmd::Volume(v));
        }

        /// Clients read this on demand, so it does not signal changes.
        #[zbus(property(emits_changed_signal = "false"))]
        fn position(&self) -> i64 {
            (lock(&self.live).position() * 1e6) as i64
        }

        #[zbus(property)]
        fn can_go_next(&self) -> bool {
            true
        }

        #[zbus(property)]
        fn can_go_previous(&self) -> bool {
            true
        }

        #[zbus(property)]
        fn can_play(&self) -> bool {
            lock(&self.live).snap.file.is_some()
        }

        #[zbus(property)]
        fn can_pause(&self) -> bool {
            lock(&self.live).snap.file.is_some()
        }

        #[zbus(property)]
        fn can_seek(&self) -> bool {
            let l = lock(&self.live);
            l.snap.file.is_some() && l.snap.length > 0.0
        }

        #[zbus(property)]
        fn can_control(&self) -> bool {
            true
        }
    }

    fn status(s: PlayState) -> &'static str {
        match s {
            PlayState::Stopped => "Stopped",
            PlayState::Playing => "Playing",
            PlayState::Paused => "Paused",
        }
    }

    fn loop_name(l: LoopStatus) -> &'static str {
        match l {
            LoopStatus::Off => "None",
            LoopStatus::Track => "Track",
            LoopStatus::Playlist => "Playlist",
        }
    }

    fn track_id_of(s: &Snapshot) -> String {
        track_id(s.file.as_deref())
    }

    fn owned(v: impl Into<Value<'static>>) -> Option<OwnedValue> {
        OwnedValue::try_from(v.into()).ok()
    }

    fn metadata(s: &Snapshot) -> HashMap<String, OwnedValue> {
        let mut m = HashMap::new();
        if let Ok(id) = OwnedObjectPath::try_from(track_id_of(s)) {
            if let Some(v) = owned(Value::from(id)) {
                m.insert("mpris:trackid".into(), v);
            }
        }
        if s.file.is_none() {
            return m;
        }
        if s.length > 0.0 {
            if let Some(v) = owned(Value::from((s.length * 1e6) as i64)) {
                m.insert("mpris:length".into(), v);
            }
        }
        if let Some(url) = s.cover.as_ref().and_then(|p| url::Url::from_file_path(p).ok()) {
            if let Some(v) = owned(Value::from(url.to_string())) {
                m.insert("mpris:artUrl".into(), v);
            }
        }
        if let Some(v) = owned(Value::from(s.title.clone())) {
            m.insert("xesam:title".into(), v);
        }
        if !s.album.is_empty() {
            if let Some(v) = owned(Value::from(s.album.clone())) {
                m.insert("xesam:album".into(), v);
            }
        }
        if !s.artist.is_empty() {
            if let Some(v) = owned(Value::from(vec![s.artist.clone()])) {
                m.insert("xesam:artist".into(), v);
            }
        }
        m
    }

    /// Runs the bus service until the UI goes away. Returns at once if there is no session bus.
    pub fn serve(suffix: String, ctl: Ctl, rx: Receiver<Msg>) {
        let live = Arc::new(Mutex::new(Live { snap: Snapshot::default(), at: Instant::now() }));
        let name = format!("org.mpris.MediaPlayer2.{suffix}");
        let built = async_io::block_on(async {
            zbus::connection::Builder::session()?
                .name(name)?
                .serve_at(PATH, Root { ctl: ctl.clone() })?
                .serve_at(PATH, Player { ctl, live: live.clone() })?
                .build()
                .await
        });
        let Ok(conn) = built else { return };
        // Blocks until the next change. zbus runs its own executor thread for bus traffic.
        while let Ok(Msg::Update(snap, seeked)) = rx.recv() {
            let old = {
                let mut l = lock(&live);
                l.at = Instant::now();
                std::mem::replace(&mut l.snap, snap.clone())
            };
            async_io::block_on(push(&conn, &old, &snap, seeked));
        }
    }

    /// Emits PropertiesChanged for what moved, and Seeked after a jump.
    async fn push(conn: &zbus::Connection, old: &Snapshot, new: &Snapshot, seeked: bool) {
        let Ok(iface) = conn.object_server().interface::<_, Player>(PATH).await else { return };
        let emitter = iface.signal_emitter().clone();
        let p = iface.get().await;
        let meta_moved = old.file != new.file
            || old.title != new.title
            || old.artist != new.artist
            || old.album != new.album
            || old.cover != new.cover
            || old.length.round() != new.length.round();
        if old.state != new.state {
            let _ = p.playback_status_changed(&emitter).await;
        }
        if meta_moved {
            let _ = p.metadata_changed(&emitter).await;
        }
        if old.volume != new.volume {
            let _ = p.volume_changed(&emitter).await;
        }
        if old.shuffle != new.shuffle {
            let _ = p.shuffle_changed(&emitter).await;
        }
        if old.loop_status != new.loop_status {
            let _ = p.loop_status_changed(&emitter).await;
        }
        if seeked {
            let _ = emitter.emit(PLAYER, "Seeked", &((new.position * 1e6) as i64)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(pos: f64, state: PlayState) -> Snapshot {
        Snapshot {
            file: Some("a.opus".into()),
            title: "A".into(),
            artist: "B".into(),
            length: 200.0,
            position: pos,
            state,
            volume: 80,
            ..Default::default()
        }
    }

    #[test]
    fn idle_snapshot_is_not_sent_again() {
        let sent = song(10.0, PlayState::Paused);
        assert_eq!(send_decision(&sent, 5.0, &sent), None);
    }

    #[test]
    fn playing_position_follows_the_clock_without_a_seek() {
        let sent = song(10.0, PlayState::Playing);
        // 2 s later the song is at 12 s: a normal tick, not a seek, and no bus update.
        assert_eq!(send_decision(&sent, 2.0, &song(12.1, PlayState::Playing)), None);
    }

    #[test]
    fn jumping_position_is_a_seek() {
        let sent = song(10.0, PlayState::Playing);
        assert_eq!(send_decision(&sent, 1.0, &song(60.0, PlayState::Playing)), Some(true));
        let paused = song(10.0, PlayState::Paused);
        assert_eq!(send_decision(&paused, 9.0, &song(40.0, PlayState::Paused)), Some(true));
    }

    #[test]
    fn metadata_and_state_changes_are_sent_without_seek() {
        let sent = song(10.0, PlayState::Playing);
        let mut next = song(10.0, PlayState::Playing);
        next.file = Some("b.opus".into());
        next.title = "Next".into();
        assert_eq!(send_decision(&sent, 0.5, &next), Some(false));
        assert_eq!(send_decision(&sent, 0.5, &song(10.0, PlayState::Paused)), Some(false));
        let mut louder = song(10.0, PlayState::Playing);
        louder.volume = 40;
        assert_eq!(send_decision(&sent, 0.5, &louder), Some(false));
    }

    #[test]
    fn track_ids_are_stable_object_paths() {
        assert_eq!(track_id(Some("a.opus")), track_id(Some("a.opus")));
        assert_ne!(track_id(Some("a.opus")), track_id(Some("b.opus")));
        assert_eq!(track_id(None), "/org/mpris/MediaPlayer2/TrackList/NoTrack");
        assert!(track_id(Some("a.opus")).starts_with("/org/mpris/MediaPlayer2/Track/"));
    }

    #[test]
    fn raise_flag_is_taken_once() {
        request_raise();
        assert!(take_raise());
        assert!(!take_raise());
    }
}
