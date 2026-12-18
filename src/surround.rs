//! Optional AI spatial 5.1 surround (Dolby Digital AC-3) encoder.
//!
//! Runs `scripts/surround51.py` (Meta HTDemucs 6-stem neural source separation +
//! per-stem spatial 5.1 localization + FFmpeg 640 kbps 48 kHz AC-3 encoding) in its
//! own virtualenv, one song at a time, and caches `<stem>.51.ac3` beside the track.

use crate::cache::home_dir;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::{
    collections::VecDeque,
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Condvar, Mutex},
    thread,
};

const SCRIPT: &str = include_str!("../scripts/surround51.py");

#[cfg(target_os = "linux")]
extern "C" {
    fn prctl(option: i32, arg2: usize, arg3: usize, arg4: usize, arg5: usize) -> i32;
}

#[derive(Debug, Clone)]
pub struct EncodeInfo {
    pub device: String,
    pub elapsed_sec: f64,
    pub bitrate: String,
}

fn surround_home() -> PathBuf {
    if let Ok(xdg) = env::var("XDG_DATA_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("itmp-surround");
        }
    }
    #[cfg(windows)]
    if let Ok(local) = env::var("LOCALAPPDATA") {
        if !local.trim().is_empty() {
            return PathBuf::from(local).join("itmp-surround");
        }
    }
    home_dir().join(".local/share").join("itmp-surround")
}

fn python() -> PathBuf {
    #[cfg(windows)]
    {
        surround_home().join("venv").join("Scripts").join("python.exe")
    }
    #[cfg(not(windows))]
    {
        surround_home().join("venv/bin/python")
    }
}

fn ready_marker() -> PathBuf {
    surround_home().join(".ready")
}

/// CUDA version the NVIDIA driver supports (from `nvidia-smi`), or `None` without an
/// NVIDIA GPU. Checked once per run.
pub fn nvidia_cuda() -> Option<(u32, u32)> {
    static CUDA: std::sync::OnceLock<Option<(u32, u32)>> = std::sync::OnceLock::new();
    *CUDA.get_or_init(|| {
        if cfg!(target_os = "macos") {
            return None;
        }
        let mut cmd = Command::new("nvidia-smi");
        cmd.stdin(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let out = cmd.output().ok().filter(|o| o.status.success())?;
        parse_cuda_version(&String::from_utf8_lossy(&out.stdout))
    })
}

/// Finds "CUDA Version: 13.2" (or the newer "CUDA UMD Version: 13.5") in `nvidia-smi` output.
fn parse_cuda_version(text: &str) -> Option<(u32, u32)> {
    let i = text.find("CUDA Version:").map(|i| i + "CUDA Version:".len()).or_else(|| {
        text.find("CUDA UMD Version:").map(|i| i + "CUDA UMD Version:".len())
    })?;
    let v = text[i..].split_whitespace().next()?;
    let (maj, min) = v.split_once('.')?;
    Some((maj.parse().ok()?, min.trim_end_matches(|c: char| !c.is_ascii_digit()).parse().ok()?))
}

/// PyTorch's CUDA wheel index for a driver, newest build the driver can run.
fn torch_cuda_index(cuda: (u32, u32)) -> Option<&'static str> {
    const BUILDS: [((u32, u32), &str); 7] = [
        ((13, 2), "cu132"),
        ((13, 0), "cu130"),
        ((12, 8), "cu128"),
        ((12, 6), "cu126"),
        ((12, 4), "cu124"),
        ((12, 1), "cu121"),
        ((11, 8), "cu118"),
    ];
    BUILDS.iter().find(|(v, _)| *v <= cuda).map(|(_, tag)| *tag)
}

/// Whether the installed PyTorch is a CUDA build (`None` when it isn't installed). Reads
/// `torch/version.py` instead of importing torch, so it's instant.
pub fn torch_has_cuda() -> Option<bool> {
    let venv = surround_home().join("venv");
    let candidates: Vec<PathBuf> = if cfg!(windows) {
        vec![venv.join("Lib").join("site-packages")]
    } else {
        fs::read_dir(venv.join("lib"))
            .map(|rd| rd.flatten().map(|e| e.path().join("site-packages")).collect())
            .unwrap_or_default()
    };
    let text = candidates
        .iter()
        .find_map(|sp| fs::read_to_string(sp.join("torch").join("version.py")).ok())?;
    let cuda_line = text.lines().find(|l| l.trim_start().starts_with("cuda"))?;
    Some(!cuda_line.contains("None"))
}

/// AI 5.1 is installed on CPU-only PyTorch although this machine has an NVIDIA GPU:
/// running setup again swaps in the CUDA build.
pub fn gpu_upgrade_available() -> bool {
    available() && torch_has_cuda() == Some(false) && nvidia_cuda().and_then(torch_cuda_index).is_some()
}

/// Channel count of the sound server's default output, checked at most every few seconds
/// (`None` when it can't be told, e.g. without PulseAudio/PipeWire).
pub fn output_channels() -> Option<u32> {
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};
    static CACHE: OnceLock<Mutex<Option<(Instant, Option<u32>)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some((at, ch)) = *guard {
            if at.elapsed() < Duration::from_secs(5) {
                return ch;
            }
        }
    }
    let ch = query_output_channels();
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((Instant::now(), ch));
    }
    ch
}

#[cfg(target_os = "linux")]
fn query_output_channels() -> Option<u32> {
    let run = |args: &[&str]| {
        Command::new("pactl")
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let default = run(&["get-default-sink"])?.trim().to_string();
    sink_channels(&run(&["-f", "json", "list", "sinks"])?, &default)
}

#[cfg(not(target_os = "linux"))]
fn query_output_channels() -> Option<u32> {
    None
}

/// Channels of sink `name` in `pactl -f json list sinks` output ("float32le 6ch 48000Hz").
fn sink_channels(json: &str, name: &str) -> Option<u32> {
    let sinks: serde_json::Value = serde_json::from_str(json).ok()?;
    let sink = sinks.as_array()?.iter().find(|s| s["name"].as_str() == Some(name))?;
    sink["sample_specification"]
        .as_str()?
        .split_whitespace()
        .find_map(|w| w.strip_suffix("ch")?.parse().ok())
}

/// Whether the 5.1 version is worth playing: the output takes 6+ channels. A stereo output
/// would only get it folded back down (with separation artifacts), so the original plays
/// instead. Unknown outputs keep 5.1.
pub fn output_is_surround() -> bool {
    output_channels().map_or(true, |c| c >= 6)
}

pub fn available() -> bool {
    python().is_file() && ready_marker().is_file()
}

pub fn ac3_path(dir: &Path, filename: &str) -> PathBuf {
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(filename);
    dir.join(format!("{stem}.51.ac3"))
}

pub fn has_ac3(dir: &Path, filename: &str) -> bool {
    ac3_path(dir, filename).is_file()
}

pub fn needs_encode(dir: &Path, filename: &str) -> bool {
    !has_ac3(dir, filename)
}

/// Encodes any local audio file to a 6-channel 48 kHz Dolby Digital 5.1 AC-3 file.
pub fn encode_file(input: &Path, output: &Path) -> Result<EncodeInfo, String> {
    if !available() {
        return Err("AI 5.1 Surround is not installed (run `pear-music setup-surround`)".into());
    }
    if !input.is_file() {
        return Err(format!("input audio file not found: {}", input.display()));
    }
    let home = surround_home();
    fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    let script = home.join("surround51.py");
    fs::write(&script, SCRIPT).map_err(|e| e.to_string())?;

    let mut cmd = Command::new(python());
    cmd.arg("-I")
        .arg(&script)
        .arg(input)
        .arg(output)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(unix)]
    unsafe {
        cmd.pre_exec(|| {
            #[cfg(target_os = "linux")]
            prctl(1, 9, 0, 0, 0);
            extern "C" {
                fn nice(inc: i32) -> i32;
            }
            nice(10);
            Ok(())
        });
    }
    #[cfg(windows)]
    {
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        cmd.creation_flags(BELOW_NORMAL_PRIORITY_CLASS);
    }

    let run = cmd.output().map_err(|e| e.to_string())?;
    if !run.status.success() {
        let err = String::from_utf8_lossy(&run.stderr);
        let line = err
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("AI 5.1 surround encoding failed");
        return Err(line.to_string());
    }
    if !output.is_file() {
        return Err("AI 5.1 encoder did not produce an AC-3 file".into());
    }
    let stdout = String::from_utf8_lossy(&run.stdout);
    let parsed: Option<serde_json::Value> = stdout
        .lines()
        .rev()
        .find_map(|l| serde_json::from_str(l).ok());
    Ok(EncodeInfo {
        device: parsed
            .as_ref()
            .and_then(|v| v["device"].as_str())
            .unwrap_or("cpu")
            .to_string(),
        elapsed_sec: parsed
            .as_ref()
            .and_then(|v| v["elapsed_sec"].as_f64())
            .unwrap_or(0.0),
        bitrate: parsed
            .as_ref()
            .and_then(|v| v["bitrate"].as_str())
            .unwrap_or("640k")
            .to_string(),
    })
}

/// Encodes one library track into `<stem>.51.ac3`.
pub fn encode_track(dir: &Path, filename: &str) -> Result<EncodeInfo, String> {
    encode_file(&dir.join(filename), &ac3_path(dir, filename))
}

/// Encodes many library tracks in a single Python process (loads HTDemucs onto GPU once).
pub fn encode_batch(dir: &Path, filenames: &[String]) -> Result<(), String> {
    if filenames.is_empty() {
        return Ok(());
    }
    if !available() {
        return Err("Run `pear-music setup-surround` first.".into());
    }
    let home = surround_home();
    fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    let script = home.join("surround51.py");
    fs::write(&script, SCRIPT).map_err(|e| e.to_string())?;

    let jobs: Vec<serde_json::Value> = filenames
        .iter()
        .map(|f| {
            serde_json::json!({
                "name": f,
                "audio": dir.join(f),
                "out": ac3_path(dir, f),
            })
        })
        .collect();
    let manifest = home.join(format!("batch-{}.json", std::process::id()));
    let body = serde_json::to_string(&jobs).map_err(|e| e.to_string())?;
    fs::write(&manifest, body).map_err(|e| e.to_string())?;

    let status = Command::new(python())
        .arg("-I")
        .arg(&script)
        .arg("--batch")
        .arg(&manifest)
        .stdin(Stdio::null())
        .status()
        .map_err(|e| e.to_string());
    let _ = fs::remove_file(&manifest);
    match status? {
        s if s.success() => Ok(()),
        s => Err(format!("batch 5.1 surround encoding failed: {s}")),
    }
}

type Queue = Arc<(Mutex<VecDeque<String>>, Condvar)>;
type DoneFn = Box<dyn Fn(String, Result<EncodeInfo, String>) + Send + 'static>;

pub struct SurroundEncoder {
    queue: Queue,
    starter: Mutex<Option<(PathBuf, DoneFn)>>,
}

impl SurroundEncoder {
    pub fn start(
        dir: PathBuf,
        done: impl Fn(String, Result<EncodeInfo, String>) + Send + 'static,
    ) -> Self {
        Self {
            queue: Arc::default(),
            starter: Mutex::new(Some((dir, Box::new(done)))),
        }
    }

    fn ensure_worker(&self) {
        let Some((dir, done)) = self.starter.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return;
        };
        let jobs = self.queue.clone();
        thread::spawn(move || loop {
            let next = {
                let (lock, wake) = &*jobs;
                let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
                while q.is_empty() {
                    q = wake.wait(q).unwrap_or_else(|e| e.into_inner());
                }
                q.front().cloned()
            };
            let Some(name) = next else { continue };
            if available() && needs_encode(&dir, &name) {
                let result = encode_track(&dir, &name);
                done(name.clone(), result);
            }
            let (lock, _) = &*jobs;
            lock.lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|f| f != &name);
        });
    }

    /// Prioritizes a track right behind the currently running job (if any).
    pub fn request(&self, filename: &str) {
        self.ensure_worker();
        let (lock, wake) = &*self.queue;
        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
        if q.front().map(String::as_str) != Some(filename) {
            q.retain(|f| f != filename);
            let at = q.len().min(1);
            q.insert(at, filename.to_string());
        }
        wake.notify_one();
    }

    /// Queues a track behind everything already waiting.
    pub fn request_later(&self, filename: &str) {
        self.ensure_worker();
        let (lock, wake) = &*self.queue;
        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
        if !q.iter().any(|f| f == filename) {
            q.push_back(filename.to_string());
        }
        wake.notify_one();
    }

    pub fn is_pending(&self, filename: &str) -> bool {
        let (lock, _) = &*self.queue;
        lock.lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|f| f == filename)
    }
}

/// `itmp setup-surround`: installs the isolated AI 5.1 surround venv (HTDemucs + SciPy + PyTorch CUDA)
/// and pre-downloads the 6-stem Transformer weights so encoding works immediately.
pub fn setup() -> Result<(), String> {
    let home = surround_home();
    fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    let venv = home.join("venv");
    let run = |cmd: &mut Command| -> Result<(), String> {
        match cmd.status() {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => Err(format!("command failed: {s}")),
            Err(e) => Err(e.to_string()),
        }
    };

    let has_uv = Command::new("uv")
        .arg("--version")
        .stdout(Stdio::null())
        .status()
        .is_ok();

    let upgrade_only = available() && torch_has_cuda() == Some(false);

    if !python().is_file() {
        if has_uv {
            run(Command::new("uv").args(["venv", "--python", "3.12"]).arg(&venv))?;
        } else {
            let py = if cfg!(windows) { "python" } else { "python3" };
            run(Command::new(py).args(["-m", "venv"]).arg(&venv))?;
        }
    }

    // PyPI only ships CUDA-enabled torch for Linux x86_64; Windows gets a CPU-only build
    // that never touches the GPU. With an NVIDIA GPU, install the CUDA build from
    // PyTorch's own index that matches the driver.
    if torch_has_cuda() != Some(true) {
        if let Some(tag) = nvidia_cuda().and_then(torch_cuda_index) {
            let index = format!("https://download.pytorch.org/whl/{tag}");
            eprintln!("Installing GPU PyTorch ({tag}) for AI 5.1...");
            let res = if has_uv {
                let mut cmd = Command::new("uv");
                cmd.args(["pip", "install", "--python"])
                    .arg(python())
                    .args(["--index-url", &index]);
                if torch_has_cuda() == Some(false) {
                    cmd.args(["--reinstall-package", "torch", "--reinstall-package", "torchaudio"]);
                }
                cmd.args(["torch", "torchaudio"]);
                run(&mut cmd)
            } else {
                let mut cmd = Command::new(python());
                cmd.args(["-m", "pip", "install", "--index-url", &index]);
                if torch_has_cuda() == Some(false) {
                    cmd.arg("--force-reinstall");
                }
                cmd.args(["torch", "torchaudio"]);
                run(&mut cmd)
            };
            if let Err(e) = res {
                if upgrade_only {
                    return Err(format!("GPU PyTorch ({tag}) install failed: {e}"));
                }
                eprintln!("GPU PyTorch install failed, falling back to CPU: {e}");
            }
        }
    }

    if !upgrade_only {
        // Omit torch/torchaudio when CUDA PyTorch is already installed so uv/pip doesn't
        // replace the +cuXXX build with CPU wheels from PyPI.
        let pkgs: &[&str] = if torch_has_cuda() == Some(true) {
            &["scipy", "numpy", "demucs"]
        } else {
            &["torch", "torchaudio", "scipy", "numpy", "demucs"]
        };
        if has_uv {
            run(Command::new("uv")
                .args(["pip", "install", "--python"])
                .arg(python())
                .args(pkgs))?;
        } else {
            run(Command::new(python())
                .args(["-m", "pip", "install"])
                .args(pkgs))?;
        }
    }

    let script = home.join("surround51.py");
    fs::write(&script, SCRIPT).map_err(|e| e.to_string())?;
    run(Command::new(python()).arg("-I").arg(&script).arg("--warmup"))?;

    fs::write(ready_marker(), "htdemucs_6s\n").map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_newest_cuda_build_the_driver_supports() {
        let smi = "| NVIDIA-SMI 621.40   KMD Version: 621.40   CUDA UMD Version: 13.5     |";
        assert_eq!(parse_cuda_version(smi), Some((13, 5)));
        assert_eq!(parse_cuda_version("| Driver Version: 560.94   CUDA Version: 12.6  |"), Some((12, 6)));
        assert_eq!(torch_cuda_index((13, 5)), Some("cu132"));
        assert_eq!(torch_cuda_index((12, 7)), Some("cu126"));
        assert_eq!(torch_cuda_index((11, 4)), None);
    }

    #[test]
    fn sidecar_ac3_path_replaces_audio_extension() {
        let dir = Path::new("/tmp/music");
        assert_eq!(
            ac3_path(dir, "Daft-Punk-Get-Lucky-4D7u5KF7SP8.webm"),
            PathBuf::from("/tmp/music/Daft-Punk-Get-Lucky-4D7u5KF7SP8.51.ac3")
        );
        assert_eq!(
            ac3_path(dir, "01-Cmon.m4a"),
            PathBuf::from("/tmp/music/01-Cmon.51.ac3")
        );
    }
}

#[cfg(test)]
mod output_tests {
    #[test]
    fn reads_default_sink_channels() {
        let json = r#"[{"name":"virtual_ac3","sample_specification":"float32le 6ch 48000Hz"},
                       {"name":"alsa_output.analog-stereo","sample_specification":"s32le 2ch 48000Hz"}]"#;
        assert_eq!(super::sink_channels(json, "virtual_ac3"), Some(6));
        assert_eq!(super::sink_channels(json, "alsa_output.analog-stereo"), Some(2));
        assert_eq!(super::sink_channels(json, "missing"), None);
        assert_eq!(super::sink_channels("not json", "x"), None);
    }
}
