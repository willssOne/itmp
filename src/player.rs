#[cfg(unix)]
use crate::cache::runtime_dir;
use crate::{
    censor::{filter_graph, Style},
    dsp::AudioDsp,
    eq::{Equalizer, BANDS},
    tempo::Tune,
};
use serde_json::{json, Value};
#[cfg(unix)]
use std::{
    fs,
    os::unix::net::UnixStream,
};
#[cfg(target_os = "linux")]
use std::os::unix::process::CommandExt;
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicI32, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

#[cfg(target_os = "linux")]
extern "C" {
    fn prctl(option: i32, arg2: usize, arg3: usize, arg4: usize, arg5: usize) -> i32;
    fn getppid() -> i32;
    fn _exit(status: i32) -> !;
}

#[cfg(windows)]
mod win_ipc {
    use std::{
        ffi::c_void,
        fs::{File, OpenOptions},
        io::{self, Read, Write},
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        path::Path,
        process::Child,
        ptr,
        thread,
        time::{Duration, Instant},
    };

    const ERROR_PIPE_BUSY: i32 = 231;
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    extern "system" {
        fn PeekNamedPipe(
            hNamedPipe: *mut c_void,
            lpBuffer: *mut c_void,
            nBufferSize: u32,
            lpBytesRead: *mut u32,
            lpTotalBytesAvail: *mut u32,
            lpBytesLeftThisMessage: *mut u32,
        ) -> i32;
        fn CreateJobObjectW(
            lpJobAttributes: *mut c_void,
            lpName: *const u16,
        ) -> *mut c_void;
        fn SetInformationJobObject(
            hJob: *mut c_void,
            JobObjectInformationClass: u32,
            lpJobObjectInformation: *const c_void,
            cbJobObjectInformationLength: u32,
        ) -> i32;
        fn AssignProcessToJobObject(hJob: *mut c_void, hProcess: *mut c_void) -> i32;
    }

    pub struct KillOnCloseJob(OwnedHandle);

    impl KillOnCloseJob {
        pub fn new() -> Option<Self> {
            unsafe {
                let raw = CreateJobObjectW(ptr::null_mut(), ptr::null());
                if raw.is_null() {
                    return None;
                }
                let handle = OwnedHandle::from_raw_handle(raw);
                let mut info = JobObjectExtendedLimitInformation::default();
                info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    handle.as_raw_handle(),
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                    (&info as *const JobObjectExtendedLimitInformation).cast(),
                    std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
                );
                if ok == 0 {
                    return None;
                }
                Some(Self(handle))
            }
        }

        pub fn assign(&self, child: &Child) {
            unsafe {
                AssignProcessToJobObject(self.0.as_raw_handle(), child.as_raw_handle());
            }
        }
    }

    pub struct PipeStream {
        file: File,
        read_timeout: Duration,
    }

    impl PipeStream {
        pub fn connect(path: &Path, timeout: Duration) -> io::Result<Self> {
            let deadline = Instant::now() + timeout;
            loop {
                match OpenOptions::new().read(true).write(true).open(path) {
                    Ok(file) => {
                        return Ok(Self {
                            file,
                            read_timeout: timeout,
                        });
                    }
                    Err(e)
                        if e.raw_os_error() == Some(ERROR_PIPE_BUSY)
                            && Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(e) => return Err(e),
                }
            }
        }

        pub fn set_read_timeout(&mut self, dur: Duration) {
            self.read_timeout = dur;
        }
    }

    impl Read for PipeStream {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let deadline = Instant::now() + self.read_timeout;
            loop {
                let mut avail: u32 = 0;
                let ok = unsafe {
                    PeekNamedPipe(
                        self.file.as_raw_handle(),
                        ptr::null_mut(),
                        0,
                        ptr::null_mut(),
                        &mut avail,
                        ptr::null_mut(),
                    )
                };
                if ok == 0 {
                    return Err(io::Error::last_os_error());
                }
                if avail > 0 {
                    return self.file.read(buf);
                }
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "pipe read timed out",
                    ));
                }
                thread::sleep(Duration::from_millis(1));
            }
        }
    }

    impl Write for PipeStream {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.file.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct PlaybackState {
    pub active: bool,
    pub paused: bool,
    pub pos: f64,
    pub dur: f64,
    pub idle: bool,
}

pub struct MpvPlayer {
    sock_path: PathBuf,
    child: Option<Child>,
    #[cfg(windows)]
    job: Option<win_ipc::KillOnCloseJob>,
    pub volume: i32,
    pub current_file: Option<String>,
    /// True when the active stream loaded into mpv is a discrete 5.1 AC-3 file.
    pub playing_surround: bool,
    tune: Tune,
    eq: Equalizer,
    dsp: AudioDsp,
    /// Time ranges covered by the censor filter, and how they should sound.
    censored: Vec<(f64, f64)>,
    style: Style,
    /// Latest playback snapshot updated asynchronously off the render thread.
    cached_pb: Arc<Mutex<Option<(PlaybackState, Instant)>>>,
    poller_running: Arc<AtomicBool>,
    /// The user's volume, readable by the fade thread.
    vol_shared: Arc<AtomicI32>,
    /// The crossfade this player is currently the incoming side of.
    fade: Option<Arc<FadeCtl>>,
    /// What the filter chain sounds like right now while an EQ / FX transition runs.
    morph: Arc<Mutex<MorphState>>,
    /// How long the equalizer takes to glide to new settings, and how long an FX change
    /// (duck, swap, un-duck) takes in total. Zero is instant.
    eq_ms: u32,
    fx_ms: u32,
}

/// Live values of the transition thread; `gen` changes to cancel a running one.
struct MorphState {
    gen: u64,
    /// EQ gains (dB) currently applied inside mpv.
    eq: [f64; BANDS],
    /// Gain (0..=1) of the trailing duck filter.
    duck: f64,
}

const DUCK_LABEL: &str = "xf";
const BASS_LABEL: &str = "dj";
/// How far the bass is pulled back on the song that is not leading (dB).
const BASS_CUT_DB: f64 = 16.0;
const MIN_RAMP_MS: u32 = 40;
const RAMP_TICK: Duration = Duration::from_millis(20);

/// Shared state of one crossfade: the incoming player owns it, a thread runs it.
struct FadeCtl {
    out_sock: PathBuf,
    /// Incoming song is loaded and paused, waiting for the outgoing one to reach `fire_at`.
    armed: AtomicBool,
    /// Whole thing is over (finished or cancelled).
    done: AtomicBool,
    /// The user paused playback.
    hold: AtomicBool,
    /// Held by the fade thread around each burst of commands, so that once `finish_fade`
    /// has taken it and set `done`, the thread can never touch the players again.
    gate: Mutex<()>,
    /// Where the incoming song starts (shown while armed).
    start: f64,
}

/// The two ends of a crossfade, as handed to [`MpvPlayer::start_crossfade`].
pub struct CrossfadeJob {
    /// Position of the outgoing song at which the incoming one starts.
    pub fire_at: f64,
    /// Overlap length in media seconds.
    pub overlap: f64,
    /// Where in the incoming song to start.
    pub b_start: f64,
    /// Beatmatch: (outgoing BPM, incoming BPM) to glide a shared tempo between.
    pub tempo: Option<(f64, f64)>,
    /// Hand the bass over from the outgoing to the incoming song mid-overlap.
    pub bass_swap: bool,
}

impl MpvPlayer {
    pub fn new() -> Self {
        Self::with_tag("")
    }

    /// A second player (the crossfade standby) needs its own socket.
    pub fn with_tag(tag: &str) -> Self {
        let pid = std::process::id();
        #[cfg(unix)]
        let sock_path = runtime_dir().join(format!("itmp-player-{pid}{tag}.sock"));
        #[cfg(windows)]
        let sock_path = PathBuf::from(format!(r"\\.\pipe\itmp-player-{pid}{tag}"));
        Self {
            sock_path,
            child: None,
            #[cfg(windows)]
            job: win_ipc::KillOnCloseJob::new(),
            volume: 65,
            current_file: None,
            playing_surround: false,
            tune: Tune::default(),
            eq: Equalizer::default(),
            dsp: AudioDsp::default(),
            censored: Vec::new(),
            style: Style::default(),
            cached_pb: Arc::new(Mutex::new(None)),
            poller_running: Arc::new(AtomicBool::new(false)),
            vol_shared: Arc::new(AtomicI32::new(65)),
            fade: None,
            morph: Arc::new(Mutex::new(MorphState { gen: 0, eq: [0.0; BANDS], duck: 1.0 })),
            eq_ms: 0,
            fx_ms: 0,
        }
    }

    fn ensure_poller_started(&self) {
        if self
            .poller_running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let sock = self.sock_path.clone();
        let slot = Arc::clone(&self.cached_pb);
        let flag = Arc::clone(&self.poller_running);
        thread::spawn(move || {
            while flag.load(Ordering::Relaxed) {
                let pb = poll_state_over_ipc(&sock);
                if let Ok(mut guard) = slot.lock() {
                    *guard = Some((pb, Instant::now()));
                }
                thread::sleep(Duration::from_millis(85));
            }
        });
    }

    fn ipc_ready(&self) -> bool {
        #[cfg(unix)]
        {
            self.sock_path.exists()
        }
        #[cfg(windows)]
        {
            self.child.is_some()
        }
    }

    #[cfg(unix)]
    fn connect_ipc(&self, read_timeout: Duration, write_timeout: Duration) -> Option<UnixStream> {
        let stream = UnixStream::connect(&self.sock_path).ok()?;
        let _ = stream.set_read_timeout(Some(read_timeout));
        let _ = stream.set_write_timeout(Some(write_timeout));
        Some(stream)
    }

    #[cfg(windows)]
    fn connect_ipc(
        &self,
        read_timeout: Duration,
        _write_timeout: Duration,
    ) -> Option<win_ipc::PipeStream> {
        let mut stream = win_ipc::PipeStream::connect(&self.sock_path, read_timeout).ok()?;
        stream.set_read_timeout(read_timeout);
        Some(stream)
    }

    fn ensure_started(&mut self) -> Result<(), String> {
        if let Some(ch) = self.child.as_mut() {
            if ch.try_wait().ok().flatten().is_none() && self.ipc_ready() {
                return Ok(());
            }
        }
        #[cfg(unix)]
        let _ = fs::remove_file(&self.sock_path);
        #[cfg(target_os = "linux")]
        let parent_pid = std::process::id() as i32;
        let mut cmd = Command::new("mpv");
        cmd.args([
            "--no-video",
            "--no-terminal",
            "--really-quiet",
            "--audio-display=no",
            "--idle=yes",
            #[cfg(target_os = "linux")]
            "--ao=pipewire",
            "--audio-channels=auto-safe",
            &format!("--volume={}", self.volume),
            &format!("--input-ipc-server={}", self.sock_path.display()),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

        // Guarantee mpv dies IMMEDIATELY if itmp exits for ANY reason
        // (q, Ctrl+C, closing terminal window / SIGHUP, SIGTERM, SIGKILL, crash).
        #[cfg(target_os = "linux")]
        unsafe {
            cmd.pre_exec(move || {
                const PR_SET_PDEATHSIG: i32 = 1;
                const SIGKILL: usize = 9;
                prctl(PR_SET_PDEATHSIG, SIGKILL, 0, 0, 0);
                if getppid() != parent_pid {
                    _exit(1);
                }
                Ok(())
            });
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("failed to launch mpv: {e}"))?;
        #[cfg(windows)]
        if let Some(job) = &self.job {
            job.assign(&child);
        }
        for _ in 0..100 {
            #[cfg(unix)]
            let ready = self.sock_path.exists();
            #[cfg(windows)]
            let ready =
                win_ipc::PipeStream::connect(&self.sock_path, Duration::from_millis(20)).is_ok();
            if ready {
                self.child = Some(child);
                self.ensure_poller_started();
                return Ok(());
            }
            if child.try_wait().ok().flatten().is_some() {
                return Err("mpv exited before IPC initialized".into());
            }
            thread::sleep(Duration::from_millis(30));
        }
        let _ = child.kill();
        let _ = child.wait();
        Err("mpv IPC socket did not initialize".into())
    }

    fn send_cmd(&self, cmd: Value) -> Option<Value> {
        self.send_cmd_within(cmd, Duration::from_millis(120))
    }

    fn send_cmd_within(&self, cmd: Value, wait: Duration) -> Option<Value> {
        let mut stream = self.connect_ipc(wait, Duration::from_millis(120))?;
        let req = json!({ "command": cmd, "request_id": 1 });
        let line = format!("{req}\n");
        stream.write_all(line.as_bytes()).ok()?;

        let mut reader = BufReader::new(stream);
        let mut buf = String::new();
        for _ in 0..8 {
            buf.clear();
            if reader.read_line(&mut buf).ok()? == 0 {
                break;
            }
            if let Ok(v) = serde_json::from_str::<Value>(&buf) {
                if v.get("request_id").and_then(|r| r.as_i64()) == Some(1) {
                    return Some(v);
                }
            }
        }
        None
    }

    pub fn play_file(&mut self, full_path: &Path, filename: &str) -> Result<(), String> {
        self.finish_fade();
        self.ensure_started()?;
        if let Ok(mut guard) = self.cached_pb.lock() {
            *guard = None;
        }
        let path_str = full_path.to_str().ok_or("invalid path")?;
        self.playing_surround = full_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ac3"));
        if !self.apply_audio_filters() && !self.censored.is_empty() {
            // Never play unfiltered when the censor filter was asked for.
            return Err("mpv rejected the audio filter".into());
        }
        self.apply_tune();
        self.send_cmd(json!(["set_property", "start", "none"]));
        self.send_cmd(json!(["loadfile", path_str, "replace"]));
        self.send_cmd(json!(["set_property", "volume", self.volume]));
        self.send_cmd(json!(["set_property", "pause", false]));
        self.current_file = Some(filename.to_string());
        Ok(())
    }

    /// Seamlessly hot-swaps between stereo and 5.1 AC-3 at the current playback position.
    pub fn swap_file_preserve_pos(
        &mut self,
        full_path: &Path,
        filename: &str,
        pos_sec: f64,
        paused: bool,
    ) -> Result<(), String> {
        self.finish_fade();
        self.ensure_started()?;
        let path_str = full_path.to_str().ok_or("invalid path")?;
        self.playing_surround = full_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ac3"));
        if !self.apply_audio_filters() && !self.censored.is_empty() {
            return Err("mpv rejected the audio filter".into());
        }
        self.apply_tune();
        let start = format!("{:.3}", pos_sec.max(0.0));
        self.send_cmd(json!(["set_property", "start", start]));
        self.send_cmd(json!(["loadfile", path_str, "replace"]));
        self.send_cmd(json!(["set_property", "start", "none"]));
        self.send_cmd(json!(["set_property", "volume", self.volume]));
        self.send_cmd(json!(["set_property", "pause", paused]));
        self.current_file = Some(filename.to_string());
        Ok(())
    }

    /// Replaces the censored ranges, live if something is playing.
    pub fn set_censored(&mut self, ranges: Vec<(f64, f64)>, style: Style) -> bool {
        if ranges == self.censored && style == self.style {
            return true;
        }
        self.censored = ranges;
        self.style = style;
        !self.ipc_ready() || self.apply_audio_filters()
    }

    /// Sets how long EQ and FX changes take to fade in (milliseconds, 0 = instant).
    pub fn set_transition_ms(&mut self, eq_ms: u32, fx_ms: u32) {
        self.eq_ms = eq_ms;
        self.fx_ms = fx_ms;
    }

    /// Updates the 10-band equalizer, live if something is playing.
    pub fn set_eq(&mut self, eq: Equalizer) -> bool {
        self.change_fx(eq, self.dsp, None)
    }

    /// Updates the real-time DSP audio effects rack, live if something is playing.
    pub fn set_dsp(&mut self, dsp: AudioDsp) -> bool {
        self.change_fx(self.eq, dsp, None)
    }

    /// Updates both EQ and DSP in a single mpv filter-chain reload.
    pub fn set_eq_and_dsp(&mut self, eq: Equalizer, dsp: AudioDsp) -> bool {
        self.change_fx(eq, dsp, None)
    }

    /// A whole vibe: EQ, DSP and speed/pitch change together as one transition.
    pub fn set_vibe(&mut self, eq: Equalizer, dsp: AudioDsp, tune: Tune) -> bool {
        self.change_fx(eq, dsp, Some(tune))
    }

    /// The chain mpv should run: censor, EQ (fixed shape, so its gains can be morphed with
    /// `af-command`), DSP, then the duck filter used to fade FX swaps in and out.
    fn chain_value(&self, eq_gains: &[f64; BANDS], duck: f64) -> Value {
        let mut chain: Vec<Value> = Vec::new();
        let censor_graph = filter_graph(&self.censored, self.style);
        // Censor graph downmixes to stereo (`aformat=channel_layouts=stereo`),
        // so downstream DSP only sees 6 discrete 5.1 channels when censor is inactive.
        let dsp_surround = self.playing_surround && censor_graph.is_none();
        if let Some(graph) = censor_graph {
            chain.push(json!({ "name": "lavfi", "params": { "graph": graph } }));
        }
        chain.push(json!({
            "name": "lavfi", "label": "eq",
            "params": { "graph": Equalizer::morph_graph(eq_gains) }
        }));
        for graph in self.dsp.filter_graphs_for_channels(dsp_surround) {
            chain.push(json!({ "name": "lavfi", "params": { "graph": graph } }));
        }
        // Bass shelf for DJ-style bass swaps during a crossfade (flat, i.e. inaudible, otherwise).
        chain.push(json!({
            "name": "lavfi", "label": BASS_LABEL,
            "params": { "graph": format!("bass@{BASS_LABEL}=g=0:f=180:w=0.7") }
        }));
        chain.push(json!({
            "name": "lavfi", "label": DUCK_LABEL,
            "params": { "graph": format!("volume@{DUCK_LABEL}=volume={duck:.4}") }
        }));
        Value::Array(chain)
    }

    /// Stops any running transition and returns what it had reached.
    fn cancel_morph(&self) -> ([f64; BANDS], f64) {
        let mut m = self.morph.lock().unwrap_or_else(|e| e.into_inner());
        m.gen += 1;
        (m.eq, m.duck)
    }

    /// Applies censor, equalizer, and DSP filters inside mpv without overriding each other,
    /// instantly (no transition).
    fn apply_audio_filters(&self) -> bool {
        // Rebuilding the filter chain can take a moment mid-song.
        let gains = self.eq.target_gains();
        {
            let mut m = self.morph.lock().unwrap_or_else(|e| e.into_inner());
            m.gen += 1;
            m.eq = gains;
            m.duck = 1.0;
        }
        let cmd = json!(["set_property", "af", self.chain_value(&gains, 1.0)]);
        self.send_cmd_within(cmd, Duration::from_secs(1))
            .is_some_and(|r| r["error"] == "success")
    }

    /// True when a transition would be heard: a song is actually playing.
    fn can_transition(&self) -> bool {
        if !self.is_started() || self.fade_active() {
            return false;
        }
        let pb = self.poll_state();
        pb.active && !pb.paused
    }

    /// Moves to new EQ / DSP (and optionally speed) settings, gliding there when possible:
    /// EQ-only changes morph the live filter gains; anything that changes the DSP chain ducks
    /// the sound, swaps the chain while it is quiet, and brings the sound back.
    fn change_fx(&mut self, eq: Equalizer, dsp: AudioDsp, tune: Option<Tune>) -> bool {
        let old_tune = self.tune;
        let new_tune = tune.unwrap_or(old_tune);
        let rebuild = dsp != self.dsp;
        // Nudging a tone control (e.g. Underwater cutoff) should answer quickly, not fade for
        // the full FX time on every click.
        let tweak_only = rebuild && {
            let mut o = self.dsp;
            (o.uw_cutoff_hz, o.uw_warmth_db) = (dsp.uw_cutoff_hz, dsp.uw_warmth_db);
            o == dsp
        };
        let tune_changed = new_tune != old_tune;
        if !rebuild && !tune_changed && eq.target_gains() == self.eq.target_gains() {
            self.eq = eq; // e.g. `enabled` flipped while the sound is flat
            return true;
        }
        self.eq = eq;
        self.dsp = dsp;
        self.tune = new_tune;
        if !self.ipc_ready() {
            return true;
        }
        let eq_to = self.eq.target_gains();
        let fx_ms = if tweak_only { self.fx_ms.min(160) } else { self.fx_ms };
        let duck_swap = rebuild && fx_ms >= MIN_RAMP_MS;
        let ramp_speed =
            tune_changed && old_tune.linked && new_tune.linked && fx_ms >= MIN_RAMP_MS;
        if !self.can_transition() {
            let mut ok = self.apply_audio_filters();
            if tune_changed {
                ok &= self.apply_tune();
            }
            return ok;
        }

        let (live_eq, live_duck) = self.cancel_morph();
        let mut ok = true;
        if tune_changed && !ramp_speed {
            ok &= self.apply_tune();
        }
        if rebuild && !duck_swap {
            // Chain changes at once; keep the EQ where it is so it can still glide.
            let cmd = json!(["set_property", "af", self.chain_value(&live_eq, live_duck)]);
            ok &= self
                .send_cmd_within(cmd, Duration::from_secs(1))
                .is_some_and(|r| r["error"] == "success");
        }
        let eq_glide = !duck_swap && eq_to != live_eq;
        if !(duck_swap || ramp_speed || eq_glide || live_duck < 1.0) {
            return ok;
        }
        let job = MorphJob {
            sock: self.sock_path.clone(),
            state: Arc::clone(&self.morph),
            gen: self.morph.lock().unwrap_or_else(|e| e.into_inner()).gen,
            eq_to,
            eq_ms: self.eq_ms,
            swap: duck_swap.then(|| self.chain_value(&eq_to, 0.0)),
            fx_ms,
            speed: ramp_speed.then_some((old_tune.speed, new_tune.speed)),
            tune: new_tune,
        };
        thread::spawn(move || run_morph(job));
        ok
    }

    /// Changes speed and pitch, live if something is playing.
    pub fn set_tune(&mut self, tune: Tune) -> bool {
        self.tune = tune;
        !self.ipc_ready() || self.apply_tune()
    }

    fn apply_tune(&self) -> bool {
        // Linked, mpv simply resamples (no time-stretch artefacts) and the pitch
        // follows the speed by itself. Unlinked, it stretches time and shifts pitch.
        let (correction, pitch) = if self.tune.linked {
            (false, 1.0)
        } else {
            (true, self.tune.pitch_factor())
        };
        [
            ("audio-pitch-correction", json!(correction)),
            ("pitch", json!(pitch)),
            ("speed", json!(self.tune.speed)),
        ]
        .into_iter()
        .all(|(name, value)| {
            let cmd = json!(["set_property", name, value]);
            self.send_cmd_within(cmd, Duration::from_secs(1))
                .is_some_and(|r| r["error"] == "success")
        })
    }

    pub fn toggle_pause(&mut self) {
        if self.fade_active() {
            let paused = self.poll_state().paused;
            self.set_pause(!paused);
        } else if self.ipc_ready() {
            let _ = self.send_cmd(json!(["cycle", "pause"]));
        }
    }

    pub fn set_pause(&mut self, paused: bool) {
        if let Some(f) = self.fade.as_ref().filter(|f| !f.done.load(Ordering::SeqCst)) {
            // Both songs stop together; the thread holds the fade until playback resumes.
            f.hold.store(paused, Ordering::SeqCst);
            let _ = send_to(&f.out_sock, json!(["set_property", "pause", paused]), Duration::from_millis(120));
            if f.armed.load(Ordering::SeqCst) {
                // The incoming song is already paused, waiting for its cue.
                return;
            }
        }
        if self.ipc_ready() {
            let _ = self.send_cmd(json!(["set_property", "pause", paused]));
        }
    }

    pub fn seek_rel(&mut self, delta_sec: f64) {
        self.finish_fade();
        if self.ipc_ready() {
            let _ = self.send_cmd(json!(["seek", delta_sec, "relative"]));
        }
    }

    pub fn seek_abs(&mut self, target_sec: f64) {
        self.finish_fade();
        if self.ipc_ready() {
            let t = target_sec.max(0.0);
            let _ = self.send_cmd(json!(["seek", t, "absolute"]));
        }
    }

    pub fn seek_percent(&mut self, pct: f64) {
        self.finish_fade();
        if self.ipc_ready() {
            let p = pct.clamp(0.0, 100.0);
            let _ = self.send_cmd(json!(["seek", p, "absolute-percent"]));
        }
    }

    pub fn set_volume(&mut self, vol: i32) {
        self.volume = vol.clamp(0, 100);
        self.vol_shared.store(self.volume, Ordering::SeqCst);
        if self.fade_active() {
            return; // the fade thread applies it with the fade gain
        }
        if self.ipc_ready() {
            let _ = self.send_cmd(json!(["set_property", "volume", self.volume]));
        }
    }

    /// Returns the latest playback state in O(1) without blocking the UI thread.
    pub fn poll_state(&self) -> PlaybackState {
        if self.child.is_none() || !self.ipc_ready() {
            return PlaybackState::default();
        }
        if let Ok(guard) = self.cached_pb.lock() {
            if let Some((ref pb, ts)) = *guard {
                let mut out = pb.clone();
                if let Some(f) = self.fade.as_ref() {
                    if f.armed.load(Ordering::SeqCst) {
                        // Waiting for the cue: show the song as already playing.
                        out.paused = f.hold.load(Ordering::SeqCst);
                        out.pos = f.start;
                        out.active = true;
                        out.idle = false;
                        return out;
                    }
                }
                // Extrapolate elapsed time since background IPC sample for low-jitter sync
                if out.active && !out.paused {
                    out.pos += ts.elapsed().as_secs_f64() * self.tune.speed;
                    if out.dur > 0.0 {
                        out.pos = out.pos.min(out.dur);
                    }
                }
                return out;
            }
        }
        PlaybackState::default()
    }

    pub fn stop(&mut self) {
        self.finish_fade();
        self.cancel_morph();
        self.poller_running.store(false, Ordering::SeqCst);
        if self.ipc_ready() {
            let _ = self.send_cmd(json!(["quit"]));
        }
        if let Some(mut ch) = self.child.take() {
            let _ = ch.kill();
            let _ = ch.wait();
        }
        #[cfg(unix)]
        let _ = fs::remove_file(&self.sock_path);
        self.current_file = None;
    }
}

// ---------------------------------------------------------------------------------------
// Crossfade: the incoming song plays on this player while a thread fades the other one out.

/// One command to another player's socket (the outgoing side of a crossfade).
fn send_to(sock: &Path, cmd: Value, wait: Duration) -> Option<Value> {
    #[cfg(unix)]
    let mut stream = {
        let s = UnixStream::connect(sock).ok()?;
        let _ = s.set_read_timeout(Some(wait));
        let _ = s.set_write_timeout(Some(wait));
        s
    };
    #[cfg(windows)]
    let mut stream = {
        let mut s = win_ipc::PipeStream::connect(sock, wait).ok()?;
        s.set_read_timeout(wait);
        s
    };
    let req = json!({ "command": cmd, "request_id": 7 });
    stream.write_all(format!("{req}\n").as_bytes()).ok()?;
    let mut reader = BufReader::new(stream);
    let mut buf = String::new();
    for _ in 0..8 {
        buf.clear();
        if reader.read_line(&mut buf).ok()? == 0 {
            break;
        }
        if let Ok(v) = serde_json::from_str::<Value>(&buf) {
            if v.get("request_id").and_then(|r| r.as_i64()) == Some(7) {
                return Some(v);
            }
        }
    }
    None
}

/// mpv's volume is cubic, so an amplitude gain needs its cube root as a volume factor.
fn gain_to_volume(user_vol: i32, gain: f64) -> f64 {
    (user_vol as f64 * gain.clamp(0.0, 1.0).cbrt()).clamp(0.0, 100.0)
}

impl MpvPlayer {
    pub fn is_started(&self) -> bool {
        self.child.is_some() && self.ipc_ready()
    }

    /// Starts mpv without playing anything, so a crossfade can begin instantly later.
    pub fn warm(&mut self) {
        let _ = self.ensure_started();
    }

    /// Takes over the user's settings from the player that is handing over.
    pub fn adopt_settings(&mut self, from: &MpvPlayer) {
        self.volume = from.volume;
        self.vol_shared.store(from.volume, Ordering::SeqCst);
        self.tune = from.tune;
        self.eq = from.eq;
        self.dsp = from.dsp.clone();
        self.censored = from.censored.clone();
        self.style = from.style;
        self.eq_ms = from.eq_ms;
        self.fx_ms = from.fx_ms;
    }

    pub fn fade_active(&self) -> bool {
        self.fade.as_ref().is_some_and(|f| !f.done.load(Ordering::SeqCst))
    }

    /// Loads `full_path` paused and silent, then fades it in over the song the other player
    /// is playing (`out`), starting exactly when that song reaches `job.fire_at`.
    pub fn start_crossfade(
        &mut self,
        out: &MpvPlayer,
        full_path: &Path,
        filename: &str,
        job: CrossfadeJob,
    ) -> Result<(), String> {
        self.finish_fade();
        self.ensure_started()?;
        if let Ok(mut guard) = self.cached_pb.lock() {
            *guard = None;
        }
        let path_str = full_path.to_str().ok_or("invalid path")?;
        self.playing_surround = full_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ac3"));
        if !self.apply_audio_filters() && !self.censored.is_empty() {
            return Err("mpv rejected the audio filter".into());
        }
        self.apply_tune();
        self.send_cmd(json!(["set_property", "pause", true]));
        self.send_cmd(json!(["set_property", "volume", 0]));
        self.send_cmd(json!(["set_property", "start", format!("{:.3}", job.b_start.max(0.0))]));
        self.send_cmd(json!(["loadfile", path_str, "replace"]));
        self.send_cmd(json!(["set_property", "start", "none"]));
        self.current_file = Some(filename.to_string());

        let ctl = Arc::new(FadeCtl {
            out_sock: out.sock_path.clone(),
            armed: AtomicBool::new(true),
            done: AtomicBool::new(false),
            hold: AtomicBool::new(false),
            gate: Mutex::new(()),
            start: job.b_start,
        });
        self.fade = Some(Arc::clone(&ctl));
        let in_sock = self.sock_path.clone();
        let vol = Arc::clone(&self.vol_shared);
        let tune = self.tune;
        thread::spawn(move || run_crossfade(ctl, in_sock, vol, job, tune));
        Ok(())
    }

    /// Ends a running crossfade right now: the old song stops, the new one is at full volume.
    pub fn finish_fade(&mut self) {
        let Some(f) = self.fade.take() else { return };
        {
            let _gate = f.gate.lock();
            if f.done.swap(true, Ordering::SeqCst) {
                return;
            }
        }
        let wait = Duration::from_millis(150);
        let _ = send_to(&f.out_sock, json!(["stop"]), wait);
        if f.armed.swap(false, Ordering::SeqCst) {
            let _ = send_to(&self.sock_path, json!(["set_property", "pause", f.hold.load(Ordering::SeqCst)]), wait);
        }
        let _ = send_to(&self.sock_path, json!(["set_property", "volume", self.volume]), wait);
        let _ = send_to(&self.sock_path, bass_command(0.0), wait);
        self.apply_tune();
    }

    /// Forgets a finished crossfade (the thread has already cleaned up).
    pub fn reap_fade(&mut self) {
        if self.fade.as_ref().is_some_and(|f| f.done.load(Ordering::SeqCst)) {
            self.fade = None;
        }
    }

    /// Silences whatever this player was playing once a crossfade has handed over.
    pub fn go_idle(&mut self) {
        if self.ipc_ready() {
            let _ = self.send_cmd(json!(["stop"]));
        }
        self.current_file = None;
        if let Ok(mut guard) = self.cached_pb.lock() {
            *guard = None;
        }
    }
}

fn playback_time(sock: &Path) -> Option<(f64, Instant)> {
    let r = send_to(sock, json!(["get_property", "playback-time"]), Duration::from_millis(60))?;
    Some((r.get("data")?.as_f64()?, Instant::now()))
}

fn sleep_until(t: Instant) {
    // Coarse sleep, then spin the last millisecond for an accurate cue.
    loop {
        let now = Instant::now();
        if now >= t {
            return;
        }
        let left = t - now;
        if left > Duration::from_millis(2) {
            thread::sleep(left - Duration::from_millis(1));
        } else {
            std::hint::spin_loop();
        }
    }
}

/// mpv reports the position it has decoded up to, but what you hear trails that by its
/// audio buffer (0.2 s by default). The incoming song starts when the outgoing one is
/// *audible* at the cue, i.e. that much later.
fn start_delay(out_sock: &Path) -> f64 {
    let buffer = send_to(out_sock, json!(["get_property", "audio-buffer"]), Duration::from_millis(80))
        .and_then(|r| r.get("data")?.as_f64())
        .unwrap_or(0.2);
    let tweak = std::env::var("ITMP_XF_LATENCY").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    buffer + tweak
}

fn run_crossfade(
    ctl: Arc<FadeCtl>,
    in_sock: PathBuf,
    vol: Arc<AtomicI32>,
    job: CrossfadeJob,
    tune: Tune,
) {
    let user_speed = tune.speed;
    let wait = Duration::from_millis(150);
    let cancelled = || ctl.done.load(Ordering::SeqCst);
    let set_in = |name: &str, v: Value| {
        let _ = send_to(&in_sock, json!(["set_property", name, v]), wait);
    };

    // 1. Wait for the outgoing song to reach the cue, then start the incoming one on it.
    let out_speed = user_speed.max(0.1);
    let delay = start_delay(&ctl.out_sock);
    loop {
        if cancelled() {
            return;
        }
        if ctl.hold.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(40));
            continue;
        }
        let Some((pos, at)) = playback_time(&ctl.out_sock) else {
            // The outgoing song is gone (ended early or was stopped): just start.
            break;
        };
        let remaining = (job.fire_at - pos) / out_speed + delay;
        if remaining <= 0.0 {
            break;
        }
        if remaining > 0.25 {
            thread::sleep(Duration::from_millis(((remaining - 0.15) * 1000.0).clamp(10.0, 200.0) as u64));
            continue;
        }
        sleep_until(at + Duration::from_secs_f64(remaining));
        break;
    }
    let gate = ctl.gate.lock();
    if cancelled() {
        return;
    }
    let in_speed = user_speed;
    if let Some((bpm_a, bpm_b)) = job.tempo {
        // Keep the key while the tempo moves, and start the incoming song at the outgoing tempo.
        let keylock = json!(["set_property", "audio-pitch-correction", true]);
        let _ = send_batch(&ctl.out_sock, &[keylock.clone()], wait);
        let start = [keylock, json!(["set_property", "speed", user_speed * bpm_a / bpm_b])];
        let _ = send_batch(&in_sock, &start, wait);
    }
    set_in("pause", json!(false));
    ctl.armed.store(false, Ordering::SeqCst);
    if let Ok(path) = std::env::var("ITMP_XF_LOG") {
        // Test aid: where the outgoing song really was when the incoming one started.
        let out_at = playback_time(&ctl.out_sock).map(|p| p.0);
        let line = format!("cue {:.3} outgoing at {:?} overlap {:.2} b_start {:.3}\n", job.fire_at, out_at, job.overlap, job.b_start);
        let _ = std::fs::OpenOptions::new().create(true).append(true).open(path).and_then(|mut f| f.write_all(line.as_bytes()));
    }
    drop(gate);

    // 2. Equal-power fade over `overlap` seconds.
    let total = (job.overlap / in_speed.max(0.1)).max(0.2);
    let mut elapsed = 0.0f64;
    let mut last = Instant::now();
    while !cancelled() {
        thread::sleep(Duration::from_millis(30));
        let now = Instant::now();
        let dt = (now - last).as_secs_f64();
        last = now;
        if ctl.hold.load(Ordering::SeqCst) {
            continue;
        }
        let _gate = ctl.gate.lock();
        if cancelled() {
            return;
        }
        elapsed += dt;
        let t = (elapsed / total).clamp(0.0, 1.0);
        let (g_in, g_out) = ((t * std::f64::consts::FRAC_PI_2).sin(), (t * std::f64::consts::FRAC_PI_2).cos());
        let v = vol.load(Ordering::SeqCst);
        let mut to_in = vec![json!(["set_property", "volume", gain_to_volume(v, g_in)])];
        let mut to_out = vec![json!(["set_property", "volume", gain_to_volume(v, g_out)])];
        if let Some((bpm_a, bpm_b)) = job.tempo {
            // One shared tempo, gliding from A's to B's: they stay on the same beat.
            let tempo = bpm_a + (bpm_b - bpm_a) * smooth(t);
            to_out.push(json!(["set_property", "speed", user_speed * tempo / bpm_a]));
            to_in.push(json!(["set_property", "speed", user_speed * tempo / bpm_b]));
        }
        if job.bass_swap {
            let s = smooth((t - 0.35) / 0.3);
            to_in.push(bass_command(-BASS_CUT_DB * (1.0 - s)));
            to_out.push(bass_command(-BASS_CUT_DB * s));
        }
        let _ = send_batch(&in_sock, &to_in, wait);
        let _ = send_batch(&ctl.out_sock, &to_out, wait);
        if t >= 1.0 {
            break;
        }
    }
    let _gate = ctl.gate.lock();
    if cancelled() {
        return; // finish_fade() cleans up
    }
    // 3. Done: stop the old song (the process stays up as the next standby).
    let _ = send_to(&ctl.out_sock, json!(["stop"]), wait);
    let _ = send_to(&ctl.out_sock, json!(["set_property", "volume", 0]), wait);
    set_in("volume", json!(vol.load(Ordering::SeqCst)));
    if job.tempo.is_some() || job.bass_swap {
        // Back to the user's own speed / pitch handling and a flat bass.
        let (correction, pitch) = if tune.linked { (false, 1.0) } else { (true, tune.pitch_factor()) };
        let _ = send_batch(
            &in_sock,
            &[
                bass_command(0.0),
                json!(["set_property", "audio-pitch-correction", correction]),
                json!(["set_property", "pitch", pitch]),
                json!(["set_property", "speed", tune.speed]),
            ],
            wait,
        );
    }
    ctl.done.store(true, Ordering::SeqCst);
}

/// Everything the transition thread needs; built on the UI thread.
struct MorphJob {
    sock: PathBuf,
    state: Arc<Mutex<MorphState>>,
    gen: u64,
    eq_to: [f64; BANDS],
    eq_ms: u32,
    /// New filter chain (already at the target EQ, duck at 0) to swap in while silent.
    swap: Option<Value>,
    fx_ms: u32,
    /// Speed to glide between while the FX change happens.
    speed: Option<(f64, f64)>,
    /// Where speed and pitch end up.
    tune: Tune,
}

fn smooth(p: f64) -> f64 {
    let p = p.clamp(0.0, 1.0);
    p * p * (3.0 - 2.0 * p)
}

/// Several commands over one connection (so a tick that moves ten EQ bands is one round trip).
fn send_batch(sock: &Path, cmds: &[Value], wait: Duration) -> bool {
    if cmds.is_empty() {
        return true;
    }
    #[cfg(unix)]
    let mut stream = {
        let Ok(s) = UnixStream::connect(sock) else { return false };
        let _ = s.set_read_timeout(Some(wait));
        let _ = s.set_write_timeout(Some(wait));
        s
    };
    #[cfg(windows)]
    let mut stream = {
        let Ok(mut s) = win_ipc::PipeStream::connect(sock, wait) else { return false };
        s.set_read_timeout(wait);
        s
    };
    let mut payload = String::new();
    for (i, c) in cmds.iter().enumerate() {
        payload.push_str(&json!({ "command": c, "request_id": 100 + i }).to_string());
        payload.push('\n');
    }
    if stream.write_all(payload.as_bytes()).is_err() {
        return false;
    }
    let mut reader = BufReader::new(stream);
    let mut buf = String::new();
    let (mut seen, mut ok) = (0usize, true);
    while seen < cmds.len() {
        buf.clear();
        match reader.read_line(&mut buf) {
            Ok(0) | Err(_) => return false,
            Ok(_) => {}
        }
        if let Ok(v) = serde_json::from_str::<Value>(&buf) {
            if v.get("request_id").is_some() {
                seen += 1;
                ok &= v["error"] == "success";
            }
        }
    }
    ok
}

fn bass_command(db: f64) -> Value {
    json!(["af-command", BASS_LABEL, "g", format!("{db:.2}"), format!("bass@{BASS_LABEL}")])
}

fn af_command(label: &str, name: &str, value: String, target: &str) -> Value {
    json!(["af-command", label, name, value, target])
}

fn eq_commands(from: &[f64; BANDS], to: &[f64; BANDS], force: bool) -> Vec<Value> {
    let mut out = Vec::new();
    for (i, (a, b)) in from.iter().zip(to.iter()).enumerate() {
        if force || (a - b).abs() > 0.004 {
            out.push(af_command("eq", "g", format!("{b:.3}"), &Equalizer::band_target(i)));
        }
    }
    if force || Equalizer::preamp_db(from) != Equalizer::preamp_db(to) {
        out.push(af_command("eq", "volume", format!("{:.3}dB", Equalizer::preamp_db(to)), "volume@pre"));
    }
    out
}

/// Runs one EQ / FX transition: the EQ glides (live `af-command`s, so no rebuild and no
/// click), or the sound ducks, the chain is swapped while quiet, and the sound returns.
fn run_morph(job: MorphJob) {
    let wait = Duration::from_millis(150);
    let half = job.fx_ms as f64 / 2000.0;
    let eq_secs = job.eq_ms as f64 / 1000.0;
    let speed_secs = job.fx_ms as f64 / 1000.0;
    let (eq_from, duck_from) = {
        let m = job.state.lock().unwrap_or_else(|e| e.into_inner());
        (m.eq, m.duck)
    };
    let mut cur_eq = eq_from;
    let mut swapped = job.swap.is_none();
    let start = Instant::now();
    loop {
        let e = start.elapsed().as_secs_f64();
        let mut m = job.state.lock().unwrap_or_else(|e| e.into_inner());
        if m.gen != job.gen {
            return; // a newer change (or a file load) took over
        }
        let mut cmds: Vec<Value> = Vec::new();
        let mut done = true;

        // Duck: down, swap while silent, up. Without a swap it only recovers to full.
        let mut duck_done = true;
        let duck = if job.swap.is_some() {
            if e < half {
                duck_done = false;
                let p = smooth(e / half);
                duck_from * (1.0 - p) * (1.0 - p)
            } else {
                if !swapped {
                    if let Some(chain) = &job.swap {
                        let sw = json!(["set_property", "af", chain]);
                        let _ = send_batch(&job.sock, &[sw], Duration::from_secs(1));
                    }
                    swapped = true;
                    cur_eq = job.eq_to;
                    m.eq = cur_eq;
                    m.duck = 0.0; // the new chain starts silent
                }
                duck_done = e - half >= half;
                let p = smooth((e - half) / half);
                p * p
            }
        } else if duck_from < 1.0 && half > 0.0 {
            let p = smooth(e / half);
            duck_done = p >= 1.0;
            duck_from + (1.0 - duck_from) * p * p
        } else {
            1.0
        };
        let duck = if duck_done { 1.0 } else { duck };
        done &= duck_done;
        if (duck - m.duck).abs() > 0.0005 {
            cmds.push(af_command(DUCK_LABEL, "volume", format!("{duck:.4}"), &format!("volume@{DUCK_LABEL}")));
            m.duck = duck;
        }

        // EQ glide (when the chain is not being swapped, the swap already carries the target).
        if job.swap.is_none() {
            let p = if eq_secs > 0.0 { smooth(e / eq_secs) } else { 1.0 };
            if p < 1.0 {
                done = false;
            }
            let mut next = eq_from;
            for i in 0..BANDS {
                next[i] = if p >= 1.0 { job.eq_to[i] } else { eq_from[i] + (job.eq_to[i] - eq_from[i]) * p };
            }
            cmds.extend(eq_commands(&cur_eq, &next, false));
            cur_eq = next;
            m.eq = cur_eq;
        }

        // Speed glide, in log space so it feels even.
        if let Some((a, b)) = job.speed {
            let p = smooth(e / speed_secs.max(0.001));
            if p < 1.0 {
                done = false;
            }
            let v = a * (b / a).powf(p);
            cmds.push(json!(["set_property", "speed", v]));
        }

        if done {
            // Land exactly on the targets.
            if job.swap.is_none() {
                cmds.extend(eq_commands(&cur_eq, &job.eq_to, false));
                m.eq = job.eq_to;
            }
            if job.speed.is_some() {
                let (correction, pitch) = if job.tune.linked { (false, 1.0) } else { (true, job.tune.pitch_factor()) };
                cmds.push(json!(["set_property", "audio-pitch-correction", correction]));
                cmds.push(json!(["set_property", "pitch", pitch]));
                cmds.push(json!(["set_property", "speed", job.tune.speed]));
            }
            let _ = send_batch(&job.sock, &cmds, wait);
            return;
        }
        let _ = send_batch(&job.sock, &cmds, wait);
        drop(m);
        thread::sleep(RAMP_TICK);
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn poll_state_over_ipc(sock_path: &Path) -> PlaybackState {
    #[cfg(unix)]
    let Some(mut stream) = UnixStream::connect(sock_path).ok().map(|s| {
        let _ = s.set_read_timeout(Some(Duration::from_millis(80)));
        let _ = s.set_write_timeout(Some(Duration::from_millis(80)));
        s
    }) else {
        return PlaybackState::default();
    };
    #[cfg(windows)]
    let Some(mut stream) = win_ipc::PipeStream::connect(sock_path, Duration::from_millis(80))
        .ok()
        .map(|mut s| {
            s.set_read_timeout(Duration::from_millis(80));
            s
        })
    else {
        return PlaybackState::default();
    };

    let batch = concat!(
        "{\"command\":[\"get_property\",\"idle-active\"],\"request_id\":1}\n",
        "{\"command\":[\"get_property\",\"pause\"],\"request_id\":2}\n",
        "{\"command\":[\"get_property\",\"playback-time\"],\"request_id\":3}\n",
        "{\"command\":[\"get_property\",\"duration\"],\"request_id\":4}\n"
    );
    if stream.write_all(batch.as_bytes()).is_err() {
        return PlaybackState::default();
    }

    let mut reader = BufReader::new(stream);
    let mut buf = String::new();
    let mut idle = true;
    let mut paused = true;
    let mut pos = 0.0f64;
    let mut dur = 0.0f64;
    let mut seen = 0u8;

    for _ in 0..24 {
        if seen == 0b1111 {
            break;
        }
        buf.clear();
        match reader.read_line(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if let Ok(v) = serde_json::from_str::<Value>(&buf) {
            let ok = v.get("error").and_then(|e| e.as_str()) == Some("success");
            match v.get("request_id").and_then(|r| r.as_i64()) {
                Some(1) => {
                    seen |= 0b0001;
                    if ok {
                        idle = v.get("data").and_then(|d| d.as_bool()).unwrap_or(true);
                    }
                }
                Some(2) => {
                    seen |= 0b0010;
                    if ok {
                        paused = v.get("data").and_then(|d| d.as_bool()).unwrap_or(true);
                    }
                }
                Some(3) => {
                    seen |= 0b0100;
                    if ok {
                        pos = v.get("data").and_then(|d| d.as_f64()).unwrap_or(0.0);
                    }
                }
                Some(4) => {
                    seen |= 0b1000;
                    if ok {
                        dur = v.get("data").and_then(|d| d.as_f64()).unwrap_or(0.0);
                    }
                }
                _ => {}
            }
        }
    }

    PlaybackState {
        active: !idle,
        paused,
        pos,
        dur,
        idle,
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::win_ipc::KillOnCloseJob;

    #[test]
    fn windows_job_object_initializes() {
        assert!(KillOnCloseJob::new().is_some());
    }
}

#[cfg(all(test, unix))]
mod fx_tests {
    use super::*;
    use crate::dsp::ToneFilter;

    /// Manual: plays a quiet tone (ITMP_TEST_WAV) while EQ / FX transitions run, so a capture of
    /// the output (`pw-record`) can be inspected. `cargo test transition_smoke -- --ignored`.
    #[test]
    #[ignore]
    fn transition_smoke() {
        let wav = std::env::var("ITMP_TEST_WAV").expect("ITMP_TEST_WAV");
        let mut p = MpvPlayer::with_tag("-test");
        p.volume = 12;
        p.set_transition_ms(1000, 1000);
        p.play_file(Path::new(&wav), "tone.wav").unwrap();
        thread::sleep(Duration::from_millis(1500));
        let mut eq = Equalizer::default();
        eq.set_band(5, 12.0);
        println!("eq on: {}", p.set_eq(eq));
        thread::sleep(Duration::from_millis(3000));
        let dsp = AudioDsp { tone: ToneFilter::Underwater, ..AudioDsp::default() };
        println!("fx on: {}", p.set_dsp(dsp));
        thread::sleep(Duration::from_millis(3000));
        let tune = Tune { speed: 1.25, semitones: 12.0 * 1.25f64.log2(), linked: true };
        println!("vibe: {}", p.set_vibe(Equalizer::default(), AudioDsp::default(), tune));
        thread::sleep(Duration::from_millis(2500));
        let af = p.send_cmd(json!(["get_property", "af"]));
        let speed = p.send_cmd(json!(["get_property", "speed"]));
        println!("af {af:?}\nspeed {speed:?}");
        p.stop();
    }
}

#[cfg(all(test, unix))]
mod xf_tests {
    use super::*;

    /// Manual: beatmatched crossfade between two click tracks (ITMP_TEST_A / ITMP_TEST_B).
    #[test]
    #[ignore]
    fn beatmatch_smoke() {
        let a = std::env::var("ITMP_TEST_A").expect("ITMP_TEST_A");
        let b = std::env::var("ITMP_TEST_B").expect("ITMP_TEST_B");
        let mut out = MpvPlayer::with_tag("-ta");
        let mut inc = MpvPlayer::with_tag("-tb");
        out.volume = 12;
        inc.volume = 12;
        out.play_file(Path::new(&a), "a.wav").unwrap();
        thread::sleep(Duration::from_millis(1500));
        let job = CrossfadeJob {
            fire_at: 3.0,
            overlap: 8.0,
            b_start: 0.0,
            tempo: if std::env::var("ITMP_TEST_NOTEMPO").is_ok() { None } else { Some((120.0, 126.0)) },
            bass_swap: true,
        };
        inc.start_crossfade(&out, Path::new(&b), "b.wav", job).unwrap();
        thread::sleep(Duration::from_millis(13000));
        let speed = inc.send_cmd(json!(["get_property", "speed"]));
        let corr = inc.send_cmd(json!(["get_property", "audio-pitch-correction"]));
        println!("final speed {speed:?} correction {corr:?}");
        inc.stop();
        out.stop();
    }
}
