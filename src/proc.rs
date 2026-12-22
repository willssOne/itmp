//! Child processes (yt-dlp, ffmpeg, curl, mpv, python...). On Windows the app is a GUI
//! program, so console tools would each flash a terminal window: start them hidden.

use std::ffi::OsStr;
use std::process::Command;

#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn cmd(program: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program.as_ref());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW);
        // Into a pipe these write the system's old 8-bit code page, which loses most letters.
        if program.as_ref() == "yt-dlp" {
            c.args(["--encoding", "utf-8"]);
        }
    }
    c
}

/// Started from a terminal (`pear-music --tui`, `pear-music search ...`): print there.
/// A Windows GUI-subsystem program has no console of its own.
pub fn attach_parent_console() {
    #[cfg(windows)]
    unsafe {
        extern "system" {
            fn AttachConsole(pid: u32) -> i32;
        }
        AttachConsole(u32::MAX); // ATTACH_PARENT_PROCESS
    }
}
