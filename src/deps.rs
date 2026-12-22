//! First-run setup of the command-line tools Pear Music drives: yt-dlp (search and downloads),
//! deno (yt-dlp needs a JavaScript runtime for full-speed YouTube audio), ffmpeg/ffprobe
//! (analysis and conversion), on Windows mpv (playback), and on demand uv (the Python
//! environments behind lyric sync and AI Surround). A tool that is not
//! already on PATH is downloaded from its official GitHub release into `<data>/itmp-tools/<tool>/`.
//! `add_to_path` puts those folders at the end of PATH, so tools the user installed always win,
//! and every `proc::cmd("yt-dlp")` finds ours otherwise. Like `update.rs`, HTTP goes through
//! `curl`, and every failure just leaves things as they were (the next launch tries again).

use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime};

/// Anything smaller than this is not a real download (an error page, a truncated file...).
const MIN_DOWNLOAD_BYTES: u64 = 1_048_576;
/// How often our own yt-dlp checks for a new version. YouTube changes break old ones quickly.
const REFRESH_EVERY: Duration = Duration::from_secs(2 * 24 * 3600);

enum Source {
    /// A ready-to-run file.
    File(&'static str),
    /// A `.zip` or `.tar.xz`: `bins` and the DLLs next to `bins[0]` are copied out.
    Archive(&'static str),
    #[allow(dead_code)]
    /// Like `Archive`, but the file name changes with each version, so the latest release of
    /// `repo` is asked for the asset whose name starts with `prefix` and ends with `suffix`.
    LatestAsset { repo: &'static str, prefix: &'static str, suffix: &'static str },
}

struct Tool {
    /// Folder under `tools_dir()`, and the name shown in notices.
    name: &'static str,
    /// Executables it provides (without `.exe`). Missing any of them installs the tool.
    bins: &'static [&'static str],
    /// Argument that makes `bins[0]` print its version and exit 0, to check the install.
    version_arg: &'static str,
    source: Source,
    /// Name of `bins[0]` inside the archive when it differs (renamed on install).
    archived_as: Option<&'static str>,
    /// Keep everything next to `bins[0]`: PyInstaller folder builds need their `_internal/`.
    whole_dir: bool,
    /// Installed only when a feature asks for it (`require`), not at startup.
    on_demand: bool,
    /// GitHub repo whose latest tag is compared with `bins[0] --version` to refresh our copy.
    refresh_repo: Option<&'static str>,
}

/// Defaults for the optional `Tool` fields.
const PLAIN: Tool = Tool {
    name: "",
    bins: &[],
    version_arg: "--version",
    source: Source::File(""),
    archived_as: None,
    whole_dir: false,
    on_demand: false,
    refresh_repo: None,
};

// yt-dlp's folder builds start about twice as fast as the single-file ones, which unpack
// themselves on every run (and get scanned by Windows Defender each time).
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const TOOLS: &[Tool] = &[
    Tool {
        name: "yt-dlp",
        bins: &["yt-dlp"],
        source: Source::Archive("https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux.zip"),
        archived_as: Some("yt-dlp_linux"),
        whole_dir: true,
        refresh_repo: Some("yt-dlp/yt-dlp"),
        ..PLAIN
    },
    Tool {
        name: "deno",
        bins: &["deno"],
        source: Source::Archive("https://github.com/denoland/deno/releases/latest/download/deno-x86_64-unknown-linux-gnu.zip"),
        ..PLAIN
    },
    Tool {
        name: "ffmpeg",
        bins: &["ffmpeg", "ffprobe"],
        version_arg: "-version",
        source: Source::Archive(
            "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-linux64-gpl.tar.xz",
        ),
        ..PLAIN
    },
    Tool {
        name: "uv",
        bins: &["uv"],
        source: Source::Archive("https://github.com/astral-sh/uv/releases/latest/download/uv-x86_64-unknown-linux-gnu.tar.gz"),
        on_demand: true,
        ..PLAIN
    },
];

#[cfg(all(windows, target_arch = "x86_64"))]
const TOOLS: &[Tool] = &[
    Tool {
        name: "yt-dlp",
        bins: &["yt-dlp"],
        source: Source::Archive("https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_win.zip"),
        whole_dir: true,
        refresh_repo: Some("yt-dlp/yt-dlp"),
        ..PLAIN
    },
    Tool {
        name: "deno",
        bins: &["deno"],
        source: Source::Archive("https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip"),
        ..PLAIN
    },
    Tool {
        name: "mpv",
        bins: &["mpv"],
        source: Source::LatestAsset { repo: "mpv-player/mpv", prefix: "mpv-v", suffix: "-x86_64-pc-windows-msvc.zip" },
        ..PLAIN
    },
    Tool {
        name: "ffmpeg",
        bins: &["ffmpeg", "ffprobe"],
        version_arg: "-version",
        source: Source::Archive(
            "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl-shared.zip",
        ),
        ..PLAIN
    },
    Tool {
        name: "uv",
        bins: &["uv"],
        source: Source::Archive("https://github.com/astral-sh/uv/releases/latest/download/uv-x86_64-pc-windows-msvc.zip"),
        on_demand: true,
        ..PLAIN
    },
];

#[cfg(not(any(all(target_os = "linux", target_arch = "x86_64"), all(windows, target_arch = "x86_64"))))]
const TOOLS: &[Tool] = &[];

/// `<data>/itmp-tools`, next to the library folder (`$XDG_DATA_HOME`, `%LOCALAPPDATA%` or
/// `~/.local/share`).
pub fn tools_dir() -> PathBuf {
    if let Some(xdg) = env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(xdg).join("itmp-tools");
    }
    #[cfg(windows)]
    if let Some(local) = env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        return PathBuf::from(local).join("itmp-tools");
    }
    crate::cache::home_dir().join(".local/share").join("itmp-tools")
}

/// Appends each tool's folder to this process's PATH, so children find our copies when the
/// user has none. Call first thing in `main`, before any thread starts.
pub fn add_to_path() {
    let dir = tools_dir();
    let mut paths: Vec<PathBuf> = env::var_os("PATH").map(|p| env::split_paths(&p).collect()).unwrap_or_default();
    for tool in TOOLS {
        let p = dir.join(tool.name);
        if !paths.contains(&p) {
            paths.push(p);
        }
    }
    if let Ok(joined) = env::join_paths(paths) {
        env::set_var("PATH", joined);
    }
}

fn exe_name(bin: &str) -> OsString {
    let mut name = OsString::from(bin);
    name.push(env::consts::EXE_SUFFIX);
    name
}

/// First PATH entry holding `bin`, like `which`.
fn find_on_path(bin: &str) -> Option<PathBuf> {
    let name = exe_name(bin);
    env::split_paths(&env::var_os("PATH")?).map(|d| d.join(&name)).find(|p| p.is_file())
}

/// True unless headless test runs or `PEAR_NO_TOOLS` opted out.
fn enabled() -> bool {
    env::var_os("PEAR_NO_TOOLS").is_none() && env::var_os("PEAR_TEST").is_none()
}

/// True if `tool` has to be (re)installed: a program is missing, or our copy is an old
/// single-file yt-dlp that the faster folder build replaces.
fn needs_install(tool: &Tool, dir: &Path) -> bool {
    if tool.bins.iter().any(|b| find_on_path(b).is_none()) {
        return true;
    }
    let own = dir.join(tool.name);
    tool.whole_dir && own.join(exe_name(tool.bins[0])).is_file() && !own.join("_internal").is_dir()
}

/// Installs every missing tool and refreshes our own yt-dlp. Meant to run once at startup on a
/// background thread; `notify` gets short progress lines for the on-screen notice.
pub fn ensure(mut notify: impl FnMut(String)) {
    if !enabled() {
        return;
    }
    let dir = tools_dir();
    let (missing, present): (Vec<_>, Vec<_>) =
        TOOLS.iter().filter(|t| !t.on_demand).partition(|t| needs_install(t, &dir));
    // All at once: nothing plays before the player and the downloader are both here.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::scope(|s| {
        for tool in missing {
            let (tx, dir) = (tx.clone(), &dir);
            s.spawn(move || {
                let t0 = std::time::Instant::now();
                let _ = tx.send(format!("Setting up {}…", tool.name));
                let _ = tx.send(match install(tool, dir) {
                    Ok(()) => {
                        crate::devstats::event(format!("installed {} in {:.1}s", tool.name, t0.elapsed().as_secs_f64()));
                        format!("{} is ready", tool.name)
                    }
                    Err(e) => {
                        crate::devstats::event(format!("could not install {}: {e}", tool.name));
                        format!("Could not set up {}: {e}. Pear Music will try again next launch.", tool.name)
                    }
                });
            });
        }
        drop(tx);
        rx.iter().for_each(&mut notify);
    });
    present.into_iter().for_each(|tool| refresh(tool, &dir));
}

/// The path of tool `name` (an on-demand one such as uv included), installing it first if
/// needed. For features that need a tool right now, such as lyric sync setup.
pub fn require(name: &str, mut notify: impl FnMut(String)) -> Result<PathBuf, String> {
    let tool = TOOLS.iter().find(|t| t.name == name);
    if let Some(path) = find_on_path(name) {
        if tool.is_none_or(|t| !needs_install(t, &tools_dir())) {
            return Ok(path);
        }
    }
    let tool = tool.ok_or_else(|| format!("{name} is not installed"))?;
    notify(format!("Setting up {name}…"));
    install(tool, &tools_dir())?;
    find_on_path(name).ok_or_else(|| format!("{name} is not installed"))
}

/// True if a real Python 3 runs (not Windows' Microsoft Store placeholder, which exits 9009).
pub fn has_python() -> bool {
    let py = if cfg!(windows) { "python" } else { "python3" };
    crate::proc::cmd(py)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// `pear-music setup-tools`: the same as `ensure`, printing to the terminal, then each tool's path.
pub fn setup_cli() -> Result<(), String> {
    let mut failed = false;
    ensure(|msg| {
        failed |= msg.starts_with("Could not");
        eprintln!("{msg}");
    });
    for tool in TOOLS.iter().filter(|t| !t.on_demand) {
        for bin in tool.bins {
            match find_on_path(bin) {
                Some(p) => println!("{bin}: {}", p.display()),
                None => {
                    failed = true;
                    println!("{bin}: missing");
                }
            }
        }
    }
    if failed {
        Err("some tools could not be set up".into())
    } else {
        Ok(())
    }
}

/// Every couple of days, reinstalls our own copy of `tool` when its GitHub release has moved on.
/// A copy the user installed is left alone.
fn refresh(tool: &Tool, dir: &Path) {
    let Some(repo) = tool.refresh_repo else {
        return;
    };
    let own_dir = dir.join(tool.name);
    let exe = own_dir.join(exe_name(tool.bins[0]));
    if find_on_path(tool.bins[0]).as_deref() != Some(exe.as_path()) {
        return;
    }
    let stamp = dir.join(format!(".{}-checked", tool.name));
    let fresh = fs::metadata(&stamp)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < REFRESH_EVERY);
    if fresh {
        return;
    }
    let _ = fs::write(&stamp, b"");
    let Ok(latest) = latest_tag(repo) else {
        return;
    };
    let current = crate::proc::cmd(&exe)
        .arg(tool.version_arg)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    if current != latest.trim_start_matches('v') {
        let res = install(tool, dir);
        crate::devstats::event(format!("{} {current} -> {latest}: {}", tool.name, if res.is_ok() { "updated" } else { "update failed" }));
    }
}

fn install(tool: &Tool, dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    // Built in a private folder and renamed into place, so a half-finished install never runs.
    let stage = dir.join(format!(".{}-{}", tool.name, std::process::id()));
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let res = fill(tool, &stage).and_then(|()| {
        check(tool, &stage)?;
        let dest = dir.join(tool.name);
        // Moved aside first: Windows can't delete a program that is running, and would leave half.
        let old = dir.join(format!(".old-{}-{}", tool.name, std::process::id()));
        let _ = fs::remove_dir_all(&old);
        if dest.exists() {
            fs::rename(&dest, &old).map_err(|e| format!("it is in use ({e})"))?;
        }
        let moved = fs::rename(&stage, &dest).map_err(|e| e.to_string());
        if moved.is_err() {
            let _ = fs::rename(&old, &dest);
        }
        let _ = fs::remove_dir_all(&old);
        moved
    });
    let _ = fs::remove_dir_all(&stage);
    res
}

/// Downloads the tool into `stage`, leaving its executables at the top level.
fn fill(tool: &Tool, stage: &Path) -> Result<(), String> {
    let url = match &tool.source {
        Source::File(url) => {
            let exe = stage.join(exe_name(tool.bins[0]));
            download(url, &exe)?;
            make_executable(&exe);
            return Ok(());
        }
        Source::Archive(url) => url.to_string(),
        Source::LatestAsset { repo, prefix, suffix } => latest_asset(repo, prefix, suffix)?,
    };
    let name = url.rsplit('/').next().unwrap_or("download");
    let archive = stage.join(format!(".{name}"));
    download(&url, &archive)?;
    let unpacked = stage.join(".unpacked");
    fs::create_dir_all(&unpacked).map_err(|e| e.to_string())?;
    extract(&archive, &unpacked)?;
    let _ = fs::remove_file(&archive);
    let archived = exe_name(tool.archived_as.unwrap_or(tool.bins[0]));
    let bin_dir = find_dir_with(&unpacked, &archived, 4)
        .ok_or_else(|| format!("{} is not in the download", tool.bins[0]))?;
    if tool.whole_dir {
        for entry in fs::read_dir(&bin_dir).map_err(|e| e.to_string())?.flatten() {
            let name = entry.file_name();
            let to = stage.join(if name == archived { exe_name(tool.bins[0]) } else { name });
            fs::rename(entry.path(), &to).map_err(|e| e.to_string())?;
        }
        make_executable(&stage.join(exe_name(tool.bins[0])));
        let _ = fs::remove_dir_all(&unpacked);
        return Ok(());
    }
    // The tool's own executables and the DLLs they load; extras such as ffplay stay behind.
    let wanted: Vec<OsString> = tool.bins.iter().map(|b| exe_name(b)).collect();
    for entry in fs::read_dir(&bin_dir).map_err(|e| e.to_string())?.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let dll = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll"));
        if path.is_file() && (dll || wanted.contains(&name)) {
            let to = stage.join(entry.file_name());
            fs::rename(&path, &to).map_err(|e| e.to_string())?;
            make_executable(&to);
        }
    }
    let _ = fs::remove_dir_all(&unpacked);
    Ok(())
}

/// Every executable is there and the main one runs.
fn check(tool: &Tool, stage: &Path) -> Result<(), String> {
    for bin in tool.bins {
        if !stage.join(exe_name(bin)).is_file() {
            return Err(format!("{bin} is not in the download"));
        }
    }
    let ok = crate::proc::cmd(stage.join(exe_name(tool.bins[0])))
        .arg(tool.version_arg)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        Ok(())
    } else {
        Err(format!("the downloaded {} does not run", tool.bins[0]))
    }
}

fn download(url: &str, dest: &Path) -> Result<(), String> {
    // A broken connection is retried from the start: these files come from fast mirrors.
    let fetched = crate::net::get(url).timeout(1800).tries(3).save(dest);
    if fetched.is_ok_and(|size| size > MIN_DOWNLOAD_BYTES) {
        Ok(())
    } else {
        let _ = fs::remove_file(dest);
        Err("the download failed; check your internet connection".into())
    }
}

/// The latest release of `repo`, from the GitHub API.
fn latest_release(repo: &str) -> Result<serde_json::Value, String> {
    crate::net::get(&format!("https://api.github.com/repos/{repo}/releases/latest"))
        .header("Accept", "application/vnd.github+json")
        .timeout(30)
        .tries(2)
        .json()
        .ok_or_else(|| "could not look up the latest version".to_string())
}

fn latest_tag(repo: &str) -> Result<String, String> {
    latest_release(repo)?
        .get("tag_name")
        .and_then(|t| t.as_str())
        .map(str::to_string)
        .ok_or_else(|| "could not look up the latest version".to_string())
}

/// Download URL of the newest asset of `repo` named `<prefix>...<suffix>`.
fn latest_asset(repo: &str, prefix: &str, suffix: &str) -> Result<String, String> {
    latest_release(repo)?
        .get("assets")
        .and_then(|a| a.as_array())
        .into_iter()
        .flatten()
        .filter_map(|a| Some((a.get("name")?.as_str()?, a.get("browser_download_url")?.as_str()?)))
        .find(|(name, _)| name.starts_with(prefix) && name.ends_with(suffix))
        .map(|(_, url)| url.to_string())
        .ok_or_else(|| "could not find a download for this computer".to_string())
}

/// Unpacks a `.zip`, `.tar.gz` or `.tar.xz`. Windows 10/11's built-in bsdtar reads all three
/// (the System32 copy is named so Git's GNU tar is never used). On Linux, GNU tar handles the
/// tarballs, and zips go through whichever of unzip, bsdtar or Python is installed.
fn extract(archive: &Path, into: &Path) -> Result<(), String> {
    let run = |program: &Path, args: &[&std::ffi::OsStr]| {
        crate::proc::cmd(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    let (a, i) = (archive.as_os_str(), into.as_os_str());
    #[cfg(windows)]
    let ok = {
        let tar = env::var_os("SystemRoot")
            .map(|r| PathBuf::from(r).join("System32").join("tar.exe"))
            .filter(|p| p.is_file())
            .unwrap_or_else(|| PathBuf::from("tar"));
        run(&tar, &["-xf".as_ref(), a, "-C".as_ref(), i])
    };
    #[cfg(not(windows))]
    let ok = if archive.extension().is_some_and(|e| e == "zip") {
        run(Path::new("unzip"), &["-oq".as_ref(), a, "-d".as_ref(), i])
            || run(Path::new("bsdtar"), &["-xf".as_ref(), a, "-C".as_ref(), i])
            || run(Path::new("python3"), &["-m".as_ref(), "zipfile".as_ref(), "-e".as_ref(), a, i])
    } else {
        run(Path::new("tar"), &["-xf".as_ref(), a, "-C".as_ref(), i])
    };
    if ok {
        Ok(())
    } else {
        Err("could not unpack the download".into())
    }
}

/// The folder under `root` (up to `depth` levels down) that directly holds a file `name`.
fn find_dir_with(root: &Path, name: &OsString, depth: usize) -> Option<PathBuf> {
    if root.join(name).is_file() {
        return Some(root.to_path_buf());
    }
    if depth == 0 {
        return None;
    }
    let mut dirs: Vec<PathBuf> = fs::read_dir(root).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort();
    dirs.iter().find_map(|d| find_dir_with(d, name, depth - 1))
}

#[cfg(unix)]
fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o755));
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_bin_folder_inside_an_archive() {
        let root = env::temp_dir().join(format!("pear-tools-test-{}", std::process::id()));
        let bin = root.join("ffmpeg-master-latest-linux64-gpl").join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join(exe_name("ffmpeg")), b"x").unwrap();
        fs::create_dir_all(root.join("aaa-docs")).unwrap();
        assert_eq!(find_dir_with(&root, &exe_name("ffmpeg"), 4), Some(bin));
        assert_eq!(find_dir_with(&root, &exe_name("mpv"), 4), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn every_tool_names_its_folder_and_binaries() {
        for tool in TOOLS {
            assert!(!tool.name.is_empty() && !tool.bins.is_empty());
        }
    }
}
