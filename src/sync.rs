//! Word-accurate lyric timing: runs `scripts/align.py` (Whisper forced alignment)
//! in its own virtualenv, one song at a time, and stores `<stem>.words.json`.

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

const SCRIPT: &str = include_str!("../scripts/align.py");

#[cfg(target_os = "linux")]
extern "C" {
    fn prctl(option: i32, arg2: usize, arg3: usize, arg4: usize, arg5: usize) -> i32;
}

fn align_home() -> PathBuf {
    if let Ok(xdg) = env::var("XDG_DATA_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("itmp-align");
        }
    }
    #[cfg(windows)]
    if let Ok(local) = env::var("LOCALAPPDATA") {
        if !local.trim().is_empty() {
            return PathBuf::from(local).join("itmp-align");
        }
    }
    home_dir().join(".local/share").join("itmp-align")
}

fn python() -> PathBuf {
    #[cfg(windows)]
    {
        align_home().join("venv").join("Scripts").join("python.exe")
    }
    #[cfg(not(windows))]
    {
        align_home().join("venv/bin/python")
    }
}

pub fn available() -> bool {
    python().is_file()
}

pub fn words_path(dir: &Path, filename: &str) -> PathBuf {
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(filename);
    dir.join(format!("{stem}.words.json"))
}

pub fn needs_alignment(dir: &Path, filename: &str) -> bool {
    let words = words_path(dir, filename);
    !words.is_file() && words.with_extension("").with_extension("lrc").is_file()
}

/// Readable song name from a cache filename like `Artist-Title-<video id>.m4a`, for the progress panel.
fn job_name(filename: &str) -> String {
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(filename);
    let head = match stem.rsplit_once('-') {
        Some((head, id)) if !head.is_empty() && id.len() == 11 => head,
        _ => stem,
    };
    head.replace(['-', '_'], " ")
}

#[cfg(test)]
mod tests {
    use super::job_name;

    #[test]
    fn job_names_drop_the_video_id() {
        assert_eq!(job_name("Artist-Some-Title-dQw4w9WgXcQ.m4a"), "Artist Some Title");
        assert_eq!(job_name("my_track.mp3"), "my track");
    }
}

/// Aligns one song. Returns (matched lines, total lines).
pub fn align(dir: &Path, filename: &str) -> Result<(u64, u64), String> {
    let out = words_path(dir, filename);
    let lrc = out.with_extension("").with_extension("lrc");
    let script = align_home().join("align.py");
    fs::write(&script, SCRIPT).map_err(|e| e.to_string())?;
    let mut cmd = crate::proc::cmd(python());
    cmd.args(["-I", "-X", "utf8"])
        .arg(&script)
        .arg(dir.join(filename))
        .arg(&lrc)
        .arg(&out)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    unsafe {
        cmd.pre_exec(|| {
            // Die with itmp, and stay out of the way of audio playback.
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
        cmd.creation_flags(BELOW_NORMAL_PRIORITY_CLASS | crate::proc::CREATE_NO_WINDOW);
    }
    let run = cmd.output().map_err(|e| e.to_string())?;
    if !run.status.success() {
        let err = String::from_utf8_lossy(&run.stderr);
        return Err(err.lines().last().unwrap_or("alignment failed").to_string());
    }
    let json: serde_json::Value = fs::read_to_string(&out)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .ok_or("alignment produced no output")?;
    Ok((
        json["matched"].as_u64().unwrap_or(0),
        json["total"].as_u64().unwrap_or(0),
    ))
}

type Queue = Arc<(Mutex<VecDeque<String>>, Condvar)>;
type DoneFn = Box<dyn Fn(String, Result<(u64, u64), String>) + Send + 'static>;

pub struct Aligner {
    queue: Queue,
    starter: Mutex<Option<(PathBuf, DoneFn)>>,
}

impl Aligner {
    pub fn start(
        dir: PathBuf,
        done: impl Fn(String, Result<(u64, u64), String>) + Send + 'static,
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
            if needs_alignment(&dir, &name) {
                let progress = crate::jobs::Guard::new(crate::jobs::Kind::Align, job_name(&name));
                let result = align(&dir, &name);
                drop(progress);
                done(name.clone(), result);
            }
            let (lock, _) = &*jobs;
            lock.lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|f| f != &name);
        });
    }

    /// Queues a song; the one being listened to goes right after the running job.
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

    /// Queues a song behind everything already waiting.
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

/// Aligns many songs in a single process (loads Whisper onto GPU/CPU ONCE and
/// prefetches ffmpeg decodes in parallel across 4 threads).
pub fn align_batch(dir: &Path, filenames: &[String]) -> Result<(), String> {
    if filenames.is_empty() {
        return Ok(());
    }
    let _progress = crate::jobs::Guard::new(
        crate::jobs::Kind::Align,
        format!("{} songs", filenames.len()),
    );
    let home = align_home();
    fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    let script = home.join("align.py");
    fs::write(&script, SCRIPT).map_err(|e| e.to_string())?;

    let jobs: Vec<serde_json::Value> = filenames
        .iter()
        .map(|f| {
            let out = words_path(dir, f);
            let lrc = out.with_extension("").with_extension("lrc");
            serde_json::json!({
                "name": f,
                "audio": dir.join(f),
                "lrc": lrc,
                "out": out,
            })
        })
        .collect();
    let manifest = home.join(format!("batch-{}.json", std::process::id()));
    let body = serde_json::to_string(&jobs).map_err(|e| e.to_string())?;
    fs::write(&manifest, body).map_err(|e| e.to_string())?;

    let mut cmd = crate::proc::cmd(python());
    cmd.args(["-I", "-X", "utf8"])
        .arg(&script)
        .arg("--batch")
        .arg(&manifest)
        .stdin(Stdio::null());
    let status = cmd.status().map_err(|e| e.to_string());
    let _ = fs::remove_file(&manifest);
    match status? {
        s if s.success() => Ok(()),
        s => Err(format!("batch alignment failed: {s}")),
    }
}

/// `itmp setup-sync`: creates the virtualenv with faster-whisper (plus CUDA runtime libs on NVIDIA GPUs).
pub fn setup() -> Result<(), String> {
    let home = align_home();
    fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    let venv = home.join("venv");
    let run = |cmd: &mut Command| -> Result<(), String> {
        match cmd.status() {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => Err(format!("command failed: {s}")),
            Err(e) => Err(e.to_string()),
        }
    };
    let has_nvidia = crate::proc::cmd("nvidia-smi")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let mut pkgs = vec!["faster-whisper"];
    if has_nvidia {
        pkgs.push("nvidia-cublas-cu12");
        pkgs.push("nvidia-cudnn-cu12");
    }
    // uv brings its own Python, so this works on a PC without one (Windows' `python` is often
    // only the Microsoft Store stub, which exits with code 9009). Downloaded if missing.
    let has_uv = crate::deps::require("uv", |_| {}).is_ok();
    if !has_uv && !crate::deps::has_python() {
        return Err("Python is not installed and uv could not be downloaded. Check your internet connection and try again.".into());
    }
    if has_uv {
        if !available() {
            run(crate::proc::cmd("uv").args(["venv", "--python", "3.12"]).arg(&venv))?;
        }
        run(crate::proc::cmd("uv")
            .args(["pip", "install", "--python"])
            .arg(python())
            .args(&pkgs))
    } else {
        if !available() {
            let py = if cfg!(windows) { "python" } else { "python3" };
            run(crate::proc::cmd(py).args(["-m", "venv"]).arg(&venv))?;
        }
        run(crate::proc::cmd(python())
            .args(["-m", "pip", "install"])
            .args(&pkgs))
    }
}
