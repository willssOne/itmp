//! Best-effort self-update: on launch, look for a newer GitHub release and swap the running
//! binary for it. Like `art.rs`, HTTP goes through `curl`. Every failure just leaves the
//! installed binary untouched. A system-wide install (root-owned `/usr/local/bin`) is updated
//! through a `pkexec` password prompt instead; see `install_elevated`.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;

const RELEASES_URL: &str = "https://api.github.com/repos/willssOne/itmp/releases/latest";
/// Anything smaller than this is not a real build (an error page, a truncated download...).
const MIN_BINARY_BYTES: u64 = 1_048_576;

/// Parses `v1.2.3`, `1.2.3-rc.1` or `1.2.3+build` into `(major, minor, patch)`.
fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let s = s.trim();
    let s = s.strip_prefix('v').unwrap_or(s);
    let core = s.split(|c| c == '-' || c == '+').next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// True if `latest` is strictly newer than `current`. Unparseable input is never "newer".
fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(latest), Some(current)) => latest > current,
        _ => false,
    }
}

/// Release asset for this build, or `None` on platforms that do not self-update.
fn asset_name() -> Option<&'static str> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("pear-music-linux-x86_64")
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("pear-music-windows-x86_64.exe")
    } else {
        None
    }
}

/// Headless test runs, opt-outs and dev builds (run from a cargo `target/` tree) never update.
fn should_skip(exe: &Path) -> bool {
    if std::env::var_os("PEAR_NO_UPDATE").is_some() || std::env::var_os("PEAR_TEST").is_some() {
        return true;
    }
    is_dev_path(exe)
}

fn is_dev_path(exe: &Path) -> bool {
    let p = exe.to_string_lossy();
    p.contains("/target/") || p.contains("\\target\\")
}

/// `<exe file name><suffix>` next to the executable, e.g. `pear-music.new`.
fn sibling(exe: &Path, suffix: &str) -> Option<PathBuf> {
    let mut name = exe.file_name()?.to_os_string();
    name.push(suffix);
    Some(exe.with_file_name(name))
}

/// Native executables start with their format's magic bytes.
fn has_native_magic(head: &[u8]) -> bool {
    if cfg!(target_os = "windows") {
        head.starts_with(b"MZ")
    } else if cfg!(target_os = "linux") {
        head.starts_with(b"\x7fELF")
    } else {
        false
    }
}

/// Size and magic-byte check on a finished download.
fn is_valid_binary(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if meta.len() <= MIN_BINARY_BYTES {
        return false;
    }
    let mut head = [0u8; 4];
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    file.read_exact(&mut head).is_ok() && has_native_magic(&head)
}

/// Latest release JSON from the GitHub API.
fn fetch_latest_release() -> Option<serde_json::Value> {
    let out = crate::proc::cmd("curl")
        .args([
            "-sfL",
            "--max-time",
            "10",
            "-H",
            "Accept: application/vnd.github+json",
            "-A",
            "pear-music-updater",
            RELEASES_URL,
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    serde_json::from_slice(&out.stdout).ok()
}

/// Browser download URL of the release asset called `name`.
fn asset_url(release: &serde_json::Value, name: &str) -> Option<String> {
    release
        .get("assets")?
        .as_array()?
        .iter()
        .find(|a| a.get("name").and_then(|n| n.as_str()) == Some(name))?
        .get("browser_download_url")?
        .as_str()
        .map(str::to_owned)
}

/// Downloads `url` to `dest`. The file is removed again unless it looks like a real binary.
fn download(url: &str, dest: &Path) -> bool {
    let fetched = crate::proc::cmd("curl")
        .args(["-sfL", "--max-time", "300", "-o"])
        .arg(dest)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if fetched && is_valid_binary(dest) {
        return true;
    }
    let _ = fs::remove_file(dest);
    false
}

/// Puts the downloaded build in place of `exe`. Linux can replace a running binary directly.
#[cfg(unix)]
fn swap_in(exe: &Path, new: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(new, fs::Permissions::from_mode(0o755))?;
    fs::rename(new, exe)
}

/// Windows lets a running exe be renamed but not overwritten, so move it aside to `<exe>.old`.
#[cfg(windows)]
fn swap_in(exe: &Path, new: &Path) -> io::Result<()> {
    let old = sibling(exe, ".old")
        .ok_or_else(|| io::Error::new(io::ErrorKind::Other, "exe has no file name"))?;
    fs::rename(exe, &old)?;
    if let Err(err) = fs::rename(new, exe) {
        let _ = fs::rename(&old, exe);
        return Err(err);
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
fn swap_in(_exe: &Path, _new: &Path) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Other, "self-update is not supported on this platform"))
}

/// Checks GitHub for a newer release and installs it over the running binary. Meant to be
/// called once at startup from a background thread. `notify` gets one line after a successful
/// install. Never panics. Any failure just returns.
pub fn run(notify: impl Fn(String)) {
    let Some(exe) = std::env::current_exe().ok().and_then(|p| fs::canonicalize(p).ok()) else {
        return;
    };
    if should_skip(&exe) {
        return;
    }
    let Some(asset) = asset_name() else {
        return;
    };
    // Leftover from a previous Windows swap. The process that wrote it has exited by now.
    if let Some(old) = sibling(&exe, ".old") {
        let _ = fs::remove_file(old);
    }
    let Some(release) = fetch_latest_release() else {
        return;
    };
    let Some(tag) = release.get("tag_name").and_then(|t| t.as_str()) else {
        return;
    };
    if !is_newer(tag, env!("CARGO_PKG_VERSION")) {
        return;
    }
    let Some(url) = asset_url(&release, asset) else {
        return;
    };
    let Some(new) = sibling(&exe, ".new") else {
        return;
    };
    if !dir_writable(&new) {
        install_elevated(&exe, tag, &url, notify);
        return;
    }
    if !download(&url, &new) {
        return;
    }
    if swap_in(&exe, &new).is_err() {
        let _ = fs::remove_file(&new);
        return;
    }
    notify(format!("Pear Music {tag} installed — restart to use it"));
}

/// True if a file can be created at `probe` (the `.new` sibling of the exe). The probe is removed.
fn dir_writable(probe: &Path) -> bool {
    match fs::OpenOptions::new().write(true).create(true).truncate(true).open(probe) {
        Ok(_) => {
            let _ = fs::remove_file(probe);
            true
        }
        Err(_) => false,
    }
}

/// `$XDG_CACHE_HOME/pear-music`, or `~/.cache/pear-music`.
fn cache_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("pear-music"))
}

/// Updates a binary in a directory this user cannot write (a system-wide install): downloads the
/// release into the user's cache, then asks for a password with `pkexec install`. A dismissed
/// prompt is remembered per release, so it is not shown again on every launch.
#[cfg(target_os = "linux")]
fn install_elevated(exe: &Path, tag: &str, url: &str, notify: impl Fn(String)) {
    let Some(cache) = cache_dir() else {
        return;
    };
    let declined = cache.join("update-declined");
    let manual = format!("Pear Music {tag} is available — re-run the installer to update");
    if fs::read_to_string(&declined).is_ok_and(|t| t.trim() == tag) {
        notify(manual);
        return;
    }
    if fs::create_dir_all(&cache).is_err() {
        return;
    }
    let new = cache.join(format!("pear-music-{tag}"));
    if !download(url, &new) {
        return;
    }
    // `setsid` drops the controlling terminal, so pkexec never falls back to a password prompt
    // on the TTY (which would garble the TUI); without a graphical polkit agent it just fails.
    let installed = crate::proc::cmd("setsid")
        .args(["--wait", "pkexec", "install", "-m", "755", "-T"])
        .arg(&new)
        .arg(exe)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    let _ = fs::remove_file(&new);
    if installed {
        let _ = fs::remove_file(&declined);
        notify(format!("Pear Music {tag} installed — restart to use it"));
    } else {
        let _ = fs::write(&declined, tag);
        notify(manual);
    }
}

#[cfg(not(target_os = "linux"))]
fn install_elevated(_exe: &Path, _tag: &str, _url: &str, _notify: impl Fn(String)) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tags_and_versions() {
        assert_eq!(parse_version("v1.0.0"), Some((1, 0, 0)));
        assert_eq!(parse_version("1.10.2"), Some((1, 10, 2)));
        assert_eq!(parse_version("v2.0.1-rc.1+build.7"), Some((2, 0, 1)));
        assert_eq!(parse_version("garbage"), None);
        assert_eq!(parse_version("1.2"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
    }

    #[test]
    fn compares_versions_numerically() {
        assert!(!is_newer("v1.0.0", "1.1.0"));
        assert!(is_newer("v1.1.0", "1.0.0"));
        assert!(is_newer("v1.10.0", "1.9.9"));
        assert!(!is_newer("v1.1.0", "1.1.0"));
        assert!(!is_newer("garbage", "1.0.0"));
        assert!(!is_newer("v1.2.0", "garbage"));
    }

    #[test]
    fn skips_dev_builds() {
        assert!(should_skip(Path::new("/home/dev/itmp/target/release/pear-music")));
        assert!(should_skip(Path::new(r"C:\dev\itmp\target\release\pear-music.exe")));
        assert!(!is_dev_path(Path::new("/usr/local/bin/pear-music")));
    }

    #[test]
    fn detects_unwritable_install_dirs() {
        assert!(!dir_writable(Path::new("/nonexistent-dir/pear-music.new")));
        let probe = std::env::temp_dir().join(format!("pear-music-probe-{}.new", std::process::id()));
        assert!(dir_writable(&probe));
        assert!(!probe.exists());
    }

    #[test]
    fn rejects_error_pages_as_binaries() {
        assert!(!has_native_magic(b"<!DOCTYPE html>"));
        assert!(!is_valid_binary(Path::new("/nonexistent/pear-music.new")));
    }
}
