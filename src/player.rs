#[cfg(unix)]
use crate::cache::runtime_dir;
use crate::{
    censor::{filter_graph, Style},
    dsp::AudioDsp,
    eq::Equalizer,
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
    process::{Child, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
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

/// When and how the next song fades in over the current one (see `dna::plan`).
#[derive(Debug, Clone)]
pub struct CrossfadeJob {
    /// Position in the playing song where the next one starts.
    pub fire_at: f64,
    /// Length of the overlap in song seconds.
    pub overlap: f64,
    /// Where in the next song to start.
    pub b_start: f64,
    /// Beatmatch: (playing BPM, next BPM), both stretched onto one gliding tempo.
    pub tempo: Option<(f64, f64)>,
    /// Hand the bass over halfway instead of fading it.
    pub bass_swap: bool,
    /// Gain and filter automation over the overlap (a plain fade when empty).
    pub auto: crate::dna::Automation,
}

pub struct MpvPlayer {
    sock_path: PathBuf,
    child: Option<Child>,
    /// An mpv launched ahead of time whose socket isn't up yet (see `prestart`).
    booting: Option<Child>,
    #[cfg(windows)]
    job: Option<win_ipc::KillOnCloseJob>,
    #[cfg(target_os = "linux")]
    native: crate::native_audio::NativeAudio,
    #[cfg(target_os = "linux")]
    use_native: bool,
    current_path: Option<PathBuf>,
    cmd_conn: Mutex<Option<IpcCmdConn>>,
    mpv_filters_dirty: bool,
    mpv_tune_dirty: bool,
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
    /// The next song is being set up as a crossfade: its censor ranges travel with it, and
    /// the playing song keeps its own.
    hold_censor: bool,
    /// Latest playback snapshot updated asynchronously off the render thread.
    cached_pb: Arc<Mutex<Option<(PlaybackState, Instant)>>>,
    poller_running: Arc<AtomicBool>,
    /// Set after each command so the poller looks at mpv again right away.
    poll_kick: Arc<(Mutex<bool>, Condvar)>,
    /// This mpv refused the newer `--load-*` options; start it without them.
    plain_mpv: bool,
}

impl MpvPlayer {
    pub fn new() -> Self {
        let pid = std::process::id();
        #[cfg(unix)]
        let sock_path = runtime_dir().join(format!("itmp-player-{pid}.sock"));
        #[cfg(windows)]
        let sock_path = PathBuf::from(format!(r"\\.\pipe\itmp-player-{pid}"));
        Self {
            sock_path,
            child: None,
            booting: None,
            #[cfg(windows)]
            job: win_ipc::KillOnCloseJob::new(),
            #[cfg(target_os = "linux")]
            native: crate::native_audio::NativeAudio::new(),
            #[cfg(target_os = "linux")]
            use_native: false,
            current_path: None,
            cmd_conn: Mutex::new(None),
            mpv_filters_dirty: false,
            mpv_tune_dirty: false,
            volume: 65,
            current_file: None,
            playing_surround: false,
            tune: Tune::default(),
            eq: Equalizer::default(),
            dsp: AudioDsp::default(),
            censored: Vec::new(),
            style: Style::default(),
            hold_censor: false,
            cached_pb: Arc::new(Mutex::new(None)),
            poller_running: Arc::new(AtomicBool::new(false)),
            poll_kick: Arc::new((Mutex::new(false), Condvar::new())),
            plain_mpv: false,
        }
    }

    pub fn has_live_spectrum(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            self.use_native && self.native.is_active()
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    }

    pub fn live_spectrum(&self) -> Option<([f32; crate::visualizer::SPECTRUM_BANDS], f32)> {
        #[cfg(target_os = "linux")]
        if self.use_native {
            return self.native.live_spectrum();
        }
        None
    }

    fn stop_mpv_child(&mut self) {
        self.poller_running.store(false, Ordering::SeqCst);
        if let Ok(mut c) = self.cmd_conn.lock() {
            *c = None;
        }
        if self.child.is_some() && self.ipc_ready() {
            let _ = self.send_cmd_raw(json!(["quit"]), Duration::from_millis(100));
        }
        for mut ch in [self.child.take(), self.booting.take()].into_iter().flatten() {
            let _ = ch.kill();
            let _ = ch.wait();
        }
        #[cfg(unix)]
        let _ = fs::remove_file(&self.sock_path);
        if let Ok(mut g) = self.cached_pb.lock() {
            *g = None;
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
        let kick = Arc::clone(&self.poll_kick);
        thread::spawn(move || {
            // One connection for the poller's lifetime (mpv starts a thread per client, so
            // reconnecting every poll cost it a thread spawn a dozen times a second).
            let mut conn: Option<IpcPoller> = None;
            let mut fast_until = Instant::now() + Duration::from_secs(2);
            while flag.load(Ordering::Relaxed) {
                // mpv samples `playback-time` somewhere inside the round trip: stamp the
                // sample at its midpoint, not when the reply finished arriving, so the
                // extrapolated position isn't systematically late.
                let t0 = Instant::now();
                let mut pb = conn.as_mut().and_then(IpcPoller::poll);
                if pb.is_none() {
                    conn = IpcPoller::connect(&sock);
                    pb = conn.as_mut().and_then(IpcPoller::poll);
                    if pb.is_none() {
                        conn = None;
                    }
                }
                let pb = pb.unwrap_or_default();
                let stamp = t0 + t0.elapsed() / 2;
                // Playing: often enough to keep lyrics and the clock exact. Paused or idle,
                // nothing moves unless the app sends a command, which kicks the poller.
                let wait = if (pb.active && !pb.paused) || Instant::now() < fast_until {
                    Duration::from_millis(85)
                } else {
                    Duration::from_millis(400)
                };
                if let Ok(mut guard) = slot.lock() {
                    *guard = Some((pb, stamp));
                }
                let (lock, cv) = &*kick;
                if let Ok(guard) = lock.lock() {
                    if let Ok((mut kicked, _)) = cv.wait_timeout_while(guard, wait, |k| !*k) {
                        if *kicked {
                            *kicked = false;
                            // State settles over the next moments (a file loading, a seek).
                            fast_until = Instant::now() + Duration::from_secs(1);
                        }
                    }
                }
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

    fn mpv_running(&mut self) -> bool {
        self.child.as_mut().is_some_and(|ch| ch.try_wait().ok().flatten().is_none()) && self.ipc_ready()
    }

    /// Launches mpv without waiting for it, for a song that is still being resolved.
    pub fn prestart(&mut self) {
        let booting = self.booting.as_mut().is_some_and(|ch| ch.try_wait().ok().flatten().is_none());
        if !booting && !self.mpv_running() {
            self.booting = self.spawn_mpv().ok();
        }
    }

    fn spawn_mpv(&self) -> Result<Child, String> {
        #[cfg(unix)]
        let _ = fs::remove_file(&self.sock_path);
        #[cfg(target_os = "linux")]
        let parent_pid = std::process::id() as i32;
        let mut cmd = crate::proc::cmd("mpv");
        cmd.args([
            "--no-config",
            "--no-video",
            "--vo=null",
            "--hwdec=no",
            "--no-terminal",
            "--really-quiet",
            "--audio-display=no",
            "--idle=yes",
            "--cache=no",
            "--stream-buffer-size=64KiB",
            "--demuxer-readahead-secs=0",
            "--demuxer-max-bytes=2MiB",
            "--demuxer-max-back-bytes=512KiB",
            #[cfg(target_os = "linux")]
            "--ao=pipewire",
            "--audio-channels=auto-safe",
            &format!("--volume={}", self.volume),
            &format!("--input-ipc-server={}", self.sock_path.display()),
            // Local files and our loopback audio endpoint are played and nothing is shown or typed into mpv: skip its
            // scripts (each built-in one is a Lua thread), key bindings and the yt-dlp hook.
            "--load-scripts=no",
            "--osc=no",
            "--load-stats-overlay=no",
            "--load-auto-profiles=no",
            "--input-default-bindings=no",
            "--ytdl=no",
        ]);
        // For tests on machines without a sound card.
        if let Ok(ao) = std::env::var("PEAR_AO") {
            cmd.arg(format!("--ao={ao}"));
        }
        if !self.plain_mpv {
            // Built-in scripts added in newer mpv; an older mpv refuses to start with them,
            // and then it's started again without (see below).
            cmd.args(["--load-console=no", "--load-select=no", "--load-commands=no", "--load-positioning=no", "--load-context-menu=no"]);
        }
        // mpv links OpenGL through libglvnd, which loads the GPU vendor's driver libraries
        // although no video is ever drawn (tens of MB with NVIDIA's). Mesa's is far smaller,
        // and it's used even where the session asks for NVIDIA's: this mpv never draws.
        #[cfg(target_os = "linux")]
        cmd.env("__GLX_VENDOR_LIBRARY_NAME", "mesa");
        cmd.stdin(Stdio::null())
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

        let child = cmd
            .spawn()
            .map_err(|e| {
                if cfg!(windows) && e.kind() == std::io::ErrorKind::NotFound {
                    "The player is still being set up, try again in a moment".into()
                } else {
                    format!("failed to launch mpv: {e}")
                }
            })?;
        #[cfg(windows)]
        if let Some(job) = &self.job {
            job.assign(&child);
        }
        Ok(child)
    }

    fn ensure_started(&mut self) -> Result<(), String> {
        if self.mpv_running() {
            return Ok(());
        }
        let mut child = match self.booting.take() {
            Some(ch) => ch,
            None => self.spawn_mpv()?,
        };
        let give_up = Instant::now() + Duration::from_secs(10);
        while Instant::now() < give_up {
            #[cfg(unix)]
            let ready = self.sock_path.exists();
            #[cfg(windows)]
            let ready =
                win_ipc::PipeStream::connect(&self.sock_path, Duration::from_millis(20)).is_ok();
            if ready {
                self.child = Some(child);
                self.mpv_filters_dirty =
                    !self.censored.is_empty() || self.eq.is_active() || self.dsp.is_active();
                self.mpv_tune_dirty =
                    !self.tune.linked || (self.tune.speed - 1.0).abs() > 1e-4 || self.tune.semitones.abs() > 1e-4;
                self.ensure_poller_started();
                return Ok(());
            }
            if child.try_wait().ok().flatten().is_some() {
                if !self.plain_mpv {
                    self.plain_mpv = true;
                    return self.ensure_started();
                }
                return Err("mpv exited before IPC initialized".into());
            }
            thread::sleep(Duration::from_millis(5));
        }
        let _ = child.kill();
        let _ = child.wait();
        Err("mpv IPC socket did not initialize".into())
    }

    fn send_cmd(&self, cmd: Value) -> Option<Value> {
        self.send_cmd_within(cmd, Duration::from_millis(120))
    }

    fn send_cmd_within(&self, cmd: Value, wait: Duration) -> Option<Value> {
        let reply = self.send_cmd_raw(cmd, wait);
        let (lock, cv) = &*self.poll_kick;
        if let Ok(mut k) = lock.lock() {
            *k = true;
            cv.notify_one();
        }
        reply
    }

    fn send_cmd_raw(&self, cmd: Value, wait: Duration) -> Option<Value> {
        let mut guard = self.cmd_conn.lock().ok()?;
        for attempt in 0..2 {
            if guard.is_none() {
                let stream = self.connect_ipc(wait, Duration::from_millis(120))?;
                *guard = IpcCmdConn::new(stream);
            }
            if let Some(conn) = guard.as_mut() {
                if let Some(resp) = conn.send(&cmd, wait) {
                    return Some(resp);
                }
            }
            *guard = None;
            if attempt == 1 {
                break;
            }
        }
        None
    }

    /// True when the playing song and `next` can be mixed (both in the native engine, with
    /// the same speaker layout).
    pub fn can_crossfade(&self, next: &Path) -> bool {
        #[cfg(target_os = "linux")]
        {
            let surround = next.extension().is_some_and(|e| e.eq_ignore_ascii_case("ac3"));
            self.use_native
                && self.native.is_active()
                && surround == self.playing_surround
                && crate::native_audio::supports_path(next)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = next;
            false
        }
    }

    /// From here to `crossfade_to` / `play_file`, censor changes are for the next song only.
    pub fn begin_crossfade(&mut self) {
        self.hold_censor = true;
    }

    /// Cues a song to fade in over the playing one; it counts as the playing song right away.
    pub fn crossfade_to(&mut self, full_path: &Path, filename: &str, job: &CrossfadeJob) -> Result<(), String> {
        self.hold_censor = false;
        #[cfg(target_os = "linux")]
        if self.can_crossfade(full_path) {
            self.native.crossfade(full_path, job, self.censored.clone(), self.style)?;
            self.current_path = Some(full_path.to_path_buf());
            self.current_file = Some(filename.to_string());
            return Ok(());
        }
        let _ = (full_path, filename, job);
        Err("crossfade needs the native audio engine".into())
    }

    /// How long EQ and effect changes take to fade in (ms, 0 = at once). mpv applies them at once.
    pub fn set_fades(&mut self, eq_ms: u32, fx_ms: u32) {
        #[cfg(target_os = "linux")]
        self.native.set_fades(eq_ms, fx_ms);
        #[cfg(not(target_os = "linux"))]
        let _ = (eq_ms, fx_ms);
    }

    pub fn play_file(&mut self, full_path: &Path, filename: &str) -> Result<(), String> {
        self.hold_censor = false;
        let online = filename.ends_with(".stream");
        let is_ac3 = !online && (full_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ac3"))
            || crate::surround::flac_positions(full_path).is_some());
        self.playing_surround = is_ac3;
        self.current_path = Some(full_path.to_path_buf());

        #[cfg(target_os = "linux")]
        if !online && crate::native_audio::NativeAudio::is_available()
            && crate::native_audio::supports_path(full_path)
            && std::env::var_os("PEAR_FORCE_MPV").is_none()
        {
            if self
                .native
                .play_file(
                    full_path,
                    0.0,
                    false,
                    self.volume,
                    self.eq,
                    self.dsp,
                    self.tune,
                    self.censored.clone(),
                    self.style,
                )
                .is_ok()
            {
                if self.child.is_some() || self.booting.is_some() {
                    self.stop_mpv_child();
                }
                self.use_native = true;
                self.current_file = Some(filename.to_string());
                return Ok(());
            }
            self.native.stop();
            self.use_native = false;
        }

        #[cfg(target_os = "linux")]
        {
            self.native.stop();
            self.use_native = false;
        }

        self.ensure_started()?;
        if let Ok(mut guard) = self.cached_pb.lock() {
            *guard = None;
        }
        let path_str = full_path.to_str().ok_or("invalid path")?;
        if self.mpv_filters_dirty || !self.censored.is_empty() || self.eq.is_active() || self.dsp.is_active() {
            if !self.apply_audio_filters() && !self.censored.is_empty() {
                // Never play unfiltered when the censor filter was asked for.
                return Err("mpv rejected the audio filter".into());
            }
            self.mpv_filters_dirty = false;
        }
        if self.mpv_tune_dirty {
            self.apply_tune();
            self.mpv_tune_dirty = false;
        }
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
        let is_ac3 = full_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ac3"))
            || crate::surround::flac_positions(full_path).is_some();
        self.playing_surround = is_ac3;
        self.current_path = Some(full_path.to_path_buf());

        #[cfg(target_os = "linux")]
        if crate::native_audio::NativeAudio::is_available()
            && crate::native_audio::supports_path(full_path)
            && std::env::var_os("PEAR_FORCE_MPV").is_none()
        {
            if self
                .native
                .play_file(
                    full_path,
                    pos_sec,
                    paused,
                    self.volume,
                    self.eq,
                    self.dsp,
                    self.tune,
                    self.censored.clone(),
                    self.style,
                )
                .is_ok()
            {
                if self.child.is_some() || self.booting.is_some() {
                    self.stop_mpv_child();
                }
                self.use_native = true;
                self.current_file = Some(filename.to_string());
                return Ok(());
            }
            self.native.stop();
            self.use_native = false;
        }

        #[cfg(target_os = "linux")]
        {
            self.native.stop();
            self.use_native = false;
        }

        self.ensure_started()?;
        let path_str = full_path.to_str().ok_or("invalid path")?;
        if !self.apply_audio_filters() && !self.censored.is_empty() {
            return Err("mpv rejected the audio filter".into());
        }
        self.mpv_filters_dirty = false;
        self.apply_tune();
        self.mpv_tune_dirty = false;
        // `loadfile` is asynchronous: setting the global `start` property and resetting it
        // right after races the load, and the new file used to begin at 0:00. A per-file
        // option travels with the load itself (mpv 0.38+: url, flags, index, options).
        let start = format!("start={:.3}", pos_sec.max(0.0));
        self.send_cmd(json!(["set_property", "start", "none"]));
        if self.send_cmd(json!(["loadfile", path_str, "replace", -1, start.clone()])).is_none_or(|r| r["error"] != "success") {
            // mpv < 0.38 takes the options as the third argument.
            self.send_cmd(json!(["loadfile", path_str, "replace", start]));
        }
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
        if self.hold_censor {
            return true;
        }
        #[cfg(target_os = "linux")]
        if self.use_native {
            self.native.set_censored(self.censored.clone(), self.style);
            return true;
        }
        self.mpv_filters_dirty = true;
        if self.child.is_none() || !self.ipc_ready() {
            return true;
        }
        let ok = self.apply_audio_filters();
        if ok {
            self.mpv_filters_dirty = false;
        }
        ok
    }

    /// Updates the 10-band equalizer, live if something is playing.
    pub fn set_eq(&mut self, eq: Equalizer) -> bool {
        if eq == self.eq {
            return true;
        }
        self.eq = eq;
        #[cfg(target_os = "linux")]
        if self.use_native {
            self.native.set_eq(eq);
            return true;
        }
        self.mpv_filters_dirty = true;
        if self.child.is_none() || !self.ipc_ready() {
            return true;
        }
        let ok = self.apply_audio_filters();
        if ok {
            self.mpv_filters_dirty = false;
        }
        ok
    }

    /// Updates the real-time DSP audio effects rack, live if something is playing.
    pub fn set_dsp(&mut self, dsp: AudioDsp) -> bool {
        if dsp == self.dsp {
            return true;
        }
        self.dsp = dsp;
        #[cfg(target_os = "linux")]
        if self.use_native {
            self.native.set_dsp(dsp);
            return true;
        }
        self.mpv_filters_dirty = true;
        if self.child.is_none() || !self.ipc_ready() {
            return true;
        }
        let ok = self.apply_audio_filters();
        if ok {
            self.mpv_filters_dirty = false;
        }
        ok
    }

    /// Updates both EQ and DSP in a single filter-chain reload.
    pub fn set_eq_and_dsp(&mut self, eq: Equalizer, dsp: AudioDsp) -> bool {
        if eq == self.eq && dsp == self.dsp {
            return true;
        }
        self.eq = eq;
        self.dsp = dsp;
        #[cfg(target_os = "linux")]
        if self.use_native {
            self.native.set_eq(eq);
            self.native.set_dsp(dsp);
            return true;
        }
        self.mpv_filters_dirty = true;
        if self.child.is_none() || !self.ipc_ready() {
            return true;
        }
        let ok = self.apply_audio_filters();
        if ok {
            self.mpv_filters_dirty = false;
        }
        ok
    }

    /// Applies censor, equalizer, and DSP filters inside mpv without overriding each other.
    fn apply_audio_filters(&self) -> bool {
        // Rebuilding the filter chain can take a moment mid-song.
        let mut chain: Vec<Value> = Vec::new();
        if let Some(graph) = filter_graph(&self.censored, self.style) {
            chain.push(json!({ "name": "lavfi", "params": { "graph": graph } }));
        }
        if let Some(graph) = self.eq.filter_graph() {
            chain.push(json!({ "name": "lavfi", "params": { "graph": graph } }));
        }
        if let Some(graph) = self.dsp.filter_graph_for_channels(self.playing_surround) {
            chain.push(json!({ "name": "lavfi", "params": { "graph": graph } }));
        }
        let filters = if chain.is_empty() {
            json!("")
        } else {
            Value::Array(chain)
        };
        let cmd = json!(["set_property", "af", filters]);
        self.send_cmd_within(cmd, Duration::from_secs(1))
            .is_some_and(|r| r["error"] == "success")
    }

    /// Changes speed and pitch, live if something is playing.
    pub fn set_tune(&mut self, tune: Tune) -> bool {
        self.tune = tune;
        #[cfg(target_os = "linux")]
        if self.use_native {
            let needs_mpv = !tune.linked
                && ((tune.speed - 1.0).abs() > 1e-4 || tune.semitones.abs() > 1e-4);
            if !needs_mpv {
                self.native.set_tune(tune);
                return true;
            }
            // User asked for unlinked pitch/time-stretch mid-song: hand off seamlessly to mpv!
            if let (Some(path), Some(fname)) = (self.current_path.clone(), self.current_file.clone()) {
                let pb = self.native.poll_state();
                return self.swap_file_preserve_pos(&path, &fname, pb.pos, pb.paused).is_ok();
            }
            return true;
        }
        self.mpv_tune_dirty = true;
        if self.child.is_none() || !self.ipc_ready() {
            return true;
        }
        let ok = self.apply_tune();
        if ok {
            self.mpv_tune_dirty = false;
        }
        ok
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

    pub fn toggle_pause(&self) {
        #[cfg(target_os = "linux")]
        if self.use_native {
            self.native.toggle_pause();
            return;
        }
        if self.ipc_ready() {
            let _ = self.send_cmd(json!(["cycle", "pause"]));
        }
    }

    pub fn set_pause(&self, paused: bool) {
        #[cfg(target_os = "linux")]
        if self.use_native {
            self.native.set_pause(paused);
            return;
        }
        if self.ipc_ready() {
            let _ = self.send_cmd(json!(["set_property", "pause", paused]));
        }
    }

    pub fn seek_rel(&self, delta_sec: f64) {
        #[cfg(target_os = "linux")]
        if self.use_native {
            self.native.seek_rel(delta_sec);
            return;
        }
        if self.ipc_ready() {
            let _ = self.send_cmd(json!(["seek", delta_sec, "relative"]));
        }
    }

    pub fn seek_abs(&self, target_sec: f64) {
        #[cfg(target_os = "linux")]
        if self.use_native {
            self.native.seek_abs(target_sec);
            return;
        }
        if self.ipc_ready() {
            let t = target_sec.max(0.0);
            let _ = self.send_cmd(json!(["seek", t, "absolute"]));
        }
    }

    pub fn seek_percent(&self, pct: f64) {
        #[cfg(target_os = "linux")]
        if self.use_native {
            self.native.seek_percent(pct);
            return;
        }
        if self.ipc_ready() {
            let p = pct.clamp(0.0, 100.0);
            let _ = self.send_cmd(json!(["seek", p, "absolute-percent"]));
        }
    }

    pub fn set_volume(&mut self, vol: i32) {
        self.volume = vol.clamp(0, 100);
        #[cfg(target_os = "linux")]
        if self.use_native {
            self.native.set_volume(self.volume);
            return;
        }
        if self.ipc_ready() {
            let _ = self.send_cmd(json!(["set_property", "volume", self.volume]));
        }
    }

    /// Returns the latest playback state in O(1) without blocking the UI thread.
    pub fn poll_state(&self) -> PlaybackState {
        #[cfg(target_os = "linux")]
        if self.use_native {
            return self.native.poll_state();
        }
        if self.child.is_none() || !self.ipc_ready() {
            return PlaybackState::default();
        }
        if let Ok(guard) = self.cached_pb.lock() {
            if let Some((ref pb, ts)) = *guard {
                let mut out = pb.clone();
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
        #[cfg(target_os = "linux")]
        {
            self.native.stop();
            self.use_native = false;
        }
        self.stop_mpv_child();
        self.current_file = None;
        self.current_path = None;
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(unix)]
type IpcStream = UnixStream;
#[cfg(windows)]
type IpcStream = win_ipc::PipeStream;

/// Persistent command IPC connection to mpv so we don't spawn a new mpv IPC thread per command.
struct IpcCmdConn {
    reader: BufReader<IpcStream>,
    next_id: i64,
}

impl IpcCmdConn {
    fn new(stream: IpcStream) -> Option<Self> {
        let mut reader = BufReader::new(stream);
        reader
            .get_mut()
            .write_all(b"{\"command\":[\"disable_event\",\"all\"]}\n")
            .ok()?;
        Some(Self { reader, next_id: 1 })
    }

    fn send(&mut self, cmd: &Value, wait: Duration) -> Option<Value> {
        #[cfg(unix)]
        let _ = self.reader.get_mut().set_read_timeout(Some(wait));
        #[cfg(windows)]
        self.reader.get_mut().set_read_timeout(wait);
        let id = self.next_id;
        self.next_id += 1;
        let req = json!({ "command": cmd, "request_id": id });
        let line = format!("{req}\n");
        self.reader.get_mut().write_all(line.as_bytes()).ok()?;

        let mut buf = String::new();
        for _ in 0..16 {
            buf.clear();
            if self.reader.read_line(&mut buf).ok()? == 0 {
                return None;
            }
            if let Ok(v) = serde_json::from_str::<Value>(&buf) {
                if v.get("request_id").and_then(|r| r.as_i64()) == Some(id) {
                    return Some(v);
                }
            }
        }
        None
    }
}

/// The poller's own long-lived IPC connection.
struct IpcPoller {
    reader: BufReader<IpcStream>,
    /// Request ids keep growing so a late reply to an earlier poll is never mistaken for
    /// the current one.
    next_id: i64,
}

impl IpcPoller {
    fn connect(sock_path: &Path) -> Option<Self> {
        #[cfg(unix)]
        let stream = UnixStream::connect(sock_path).ok().map(|s| {
            let _ = s.set_read_timeout(Some(Duration::from_millis(80)));
            let _ = s.set_write_timeout(Some(Duration::from_millis(80)));
            s
        })?;
        #[cfg(windows)]
        let stream = win_ipc::PipeStream::connect(sock_path, Duration::from_millis(80)).ok().map(|mut s| {
            s.set_read_timeout(Duration::from_millis(80));
            s
        })?;
        let mut me = Self { reader: BufReader::new(stream), next_id: 1000 };
        // Only replies are wanted on this connection, not mpv's event broadcasts.
        me.reader.get_mut().write_all(b"{\"command\":[\"disable_event\",\"all\"]}\n").ok()?;
        Some(me)
    }

    /// One round trip for idle/pause/position/duration; None if the connection broke.
    fn poll(&mut self) -> Option<PlaybackState> {
        let base = self.next_id;
        self.next_id += 5;
        let props = ["idle-active", "pause", "playback-time", "duration", "audio-pts"];
        let mut batch = String::new();
        for (i, p) in props.iter().enumerate() {
            batch.push_str(&format!("{{\"command\":[\"get_property\",\"{p}\"],\"request_id\":{}}}\n", base + i as i64));
        }
        self.reader.get_mut().write_all(batch.as_bytes()).ok()?;

        let mut buf = String::new();
        let mut idle = true;
        let mut paused = true;
        let mut pos = 0.0f64;
        let mut dur = 0.0f64;
        // What the speakers play right now. `playback-time` trails it by up to 50 ms.
        let mut heard = None;
        let mut seen = 0u8;
        for _ in 0..24 {
            if seen == 0b11111 {
                break;
            }
            buf.clear();
            match self.reader.read_line(&mut buf) {
                Ok(0) | Err(_) => return None,
                Ok(_) => {}
            }
            let Ok(v) = serde_json::from_str::<Value>(&buf) else { continue };
            let Some(id) = v.get("request_id").and_then(|r| r.as_i64()) else { continue };
            let ok = v.get("error").and_then(|e| e.as_str()) == Some("success");
            let data = v.get("data");
            match id - base {
                0 => {
                    seen |= 0b0001;
                    if ok {
                        idle = data.and_then(|d| d.as_bool()).unwrap_or(true);
                    }
                }
                1 => {
                    seen |= 0b0010;
                    if ok {
                        paused = data.and_then(|d| d.as_bool()).unwrap_or(true);
                    }
                }
                2 => {
                    seen |= 0b0100;
                    if ok {
                        pos = data.and_then(|d| d.as_f64()).unwrap_or(0.0);
                    }
                }
                3 => {
                    seen |= 0b1000;
                    if ok {
                        dur = data.and_then(|d| d.as_f64()).unwrap_or(0.0);
                    }
                }
                4 => {
                    seen |= 0b10000;
                    if ok {
                        heard = data.and_then(|d| d.as_f64());
                    }
                }
                _ => {}
            }
        }
        if seen != 0b11111 {
            return None;
        }
        // Right after a seek it still belongs to the old place.
        if let Some(t) = heard.filter(|t| *t >= 0.0 && (t - pos).abs() < 0.25) {
            pos = t;
        }
        Some(PlaybackState { active: !idle, paused, pos, dur, idle })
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
