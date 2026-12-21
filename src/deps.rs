//! First-run setup of the command-line tools Pear Music drives: yt-dlp (search and downloads),
//! ffmpeg/ffprobe (analysis and conversion) and, on Windows, mpv (playback). A tool that is not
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
const YT_DLP_REFRESH: Duration = Duration::from_secs(3 * 24 * 3600);

enum Source {
    /// A ready-to-run file.
    File(&'static str),
    /// A `.zip` or `.tar.xz`: `bins` and the DLLs next to `bins[0]` are copied out.
    Archive(&'static str),
    // Only Windows (mpv) needs it today.
    #[cfg_attr(not(windows), allow(dead_code))]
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
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const TOOLS: &[Tool] = &[
    Tool {
        name: "yt-dlp",
        bins: &["yt-dlp"],
        version_arg: "--version",
        source: Source::File("https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux"),
    },
    Tool {
        name: "ffmpeg",
        bins: &["ffmpeg", "ffprobe"],
        version_arg: "-version",
        source: Source::Archive(
            "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-linux64-gpl.tar.xz",
        ),
    },
];

#[cfg(all(windows, target_arch = "x86_64"))]
const TOOLS: &[Tool] = &[
    Tool {
        name: "yt-dlp",
        bins: &["yt-dlp"],
        version_arg: "--version",
        source: Source::File("https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe"),
    },
    Tool {
        name: "mpv",
        bins: &["mpv"],
        version_arg: "--version",
        source: Source::LatestAsset { repo: "mpv-player/mpv", prefix: "mpv-v", suffix: "-x86_64-pc-windows-msvc.zip" },
    },
    Tool {
        name: "ffmpeg",
        bins: &["ffmpeg", "ffprobe"],
        version_arg: "-version",
        source: Source::Archive(
            "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl-shared.zip",
        ),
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

/// Installs every missing tool and refreshes our own yt-dlp. Meant to run once at startup on a
/// background thread; `notify` gets short progress lines for the on-screen notice.
pub fn ensure(mut notify: impl FnMut(String)) {
    if !enabled() {
        return;
    }
    let dir = tools_dir();
    for tool in TOOLS {
        if tool.bins.iter().all(|b| find_on_path(b).is_some()) {
            if tool.name == "yt-dlp" {
                refresh_yt_dlp(&dir.join(tool.name));
            }
            continue;
        }
        notify(format!("Setting up {}…", tool.name));
        match install(tool, &dir) {
            Ok(()) => notify(format!("{} is ready", tool.name)),
            Err(e) => notify(format!("Could not set up {}: {e}. Pear Music will try again next launch.", tool.name)),
        }
    }
}

/// `pear-music setup-tools`: the same as `ensure`, printing to the terminal, then each tool's path.
pub fn setup_cli() -> Result<(), String> {
    let mut failed = false;
    ensure(|msg| {
        failed |= msg.starts_with("Could not");
        eprintln!("{msg}");
    });
    for tool in TOOLS {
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

/// Runs `yt-dlp -U` on our own copy every few days. A user-installed yt-dlp is left alone.
fn refresh_yt_dlp(own_dir: &Path) {
    let exe = own_dir.join(exe_name("yt-dlp"));
    if find_on_path("yt-dlp").as_deref() != Some(exe.as_path()) {
        return;
    }
    let stamp = own_dir.join(".checked");
    let fresh = fs::metadata(&stamp)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age < YT_DLP_REFRESH);
    if fresh {
        return;
    }
    let _ = crate::proc::cmd(&exe).arg("-U").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    let _ = fs::write(stamp, b"");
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
        let _ = fs::remove_dir_all(&dest);
        fs::rename(&stage, &dest).map_err(|e| e.to_string())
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
    let bin_dir = find_dir_with(&unpacked, &exe_name(tool.bins[0]), 4)
        .ok_or_else(|| format!("{} is not in the download", tool.bins[0]))?;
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
    let fetched = crate::proc::cmd("curl")
        .args(["-sfL", "--retry", "2", "--connect-timeout", "20", "--max-time", "1800", "-A", "pear-music", "-o"])
        .arg(dest)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("curl is not available ({e})"))?;
    let size = fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
    if fetched.success() && size > MIN_DOWNLOAD_BYTES {
        Ok(())
    } else {
        let _ = fs::remove_file(dest);
        Err("the download failed; check your internet connection".into())
    }
}

/// Download URL of the newest asset of `repo` named `<prefix>...<suffix>`.
fn latest_asset(repo: &str, prefix: &str, suffix: &str) -> Result<String, String> {
    let out = crate::proc::cmd("curl")
        .args(["-sfL", "--connect-timeout", "20", "--max-time", "30", "-A", "pear-music"])
        .args(["-H", "Accept: application/vnd.github+json"])
        .arg(format!("https://api.github.com/repos/{repo}/releases/latest"))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("curl is not available ({e})"))?;
    let release: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|_| "could not look up the latest version".to_string())?;
    release
        .get("assets")
        .and_then(|a| a.as_array())
        .into_iter()
        .flatten()
        .filter_map(|a| Some((a.get("name")?.as_str()?, a.get("browser_download_url")?.as_str()?)))
        .find(|(name, _)| name.starts_with(prefix) && name.ends_with(suffix))
        .map(|(_, url)| url.to_string())
        .ok_or_else(|| "could not find a download for this computer".to_string())
}

/// Unpacks with the system `tar`: GNU tar reads `.tar.xz`, and Windows 10/11's built-in
/// bsdtar reads `.zip`. On Windows the System32 copy is named so Git's GNU tar is never used.
fn extract(archive: &Path, into: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let tar = env::var_os("SystemRoot")
        .map(|r| PathBuf::from(r).join("System32").join("tar.exe"))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("tar"));
    #[cfg(not(windows))]
    let tar = PathBuf::from("tar");
    let ok = crate::proc::cmd(&tar)
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(into)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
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
