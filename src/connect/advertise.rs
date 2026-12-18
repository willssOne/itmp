//! Bonjour advertising through the OS helper, so phones find the PC without typing an address.
//! Linux: `avahi-publish`. macOS: `dns-sd`. Windows: not done yet (it needs the DnsServiceRegister
//! FFI, which can't be checked on this machine); the address shown in Settings still works there.

use std::process::{Child, Command, Stdio};

const SERVICE: &str = "_pear-music._tcp";

/// Keeps the helper process alive. Dropping it stops the advertisement.
#[allow(dead_code)] // never constructed on Windows
pub struct Advertiser {
    child: Option<Child>,
}

impl Drop for Advertiser {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(target_os = "linux")]
pub fn start(name: &str, port: u16, pc_id: &str) -> Result<Advertiser, String> {
    use std::os::unix::process::CommandExt;
    let port_arg = port.to_string();
    let id_arg = format!("id={pc_id}");
    let mut cmd = crate::proc::cmd("avahi-publish");
    cmd.args(["-s", name, SERVICE, port_arg.as_str(), id_arg.as_str(), "v=2"]);
    // If the app dies without stopping the helper, the kernel sends it SIGTERM too.
    unsafe {
        cmd.pre_exec(|| {
            parent_death_signal();
            Ok(())
        });
    }
    spawn(cmd, "avahi-publish (install avahi-utils so phones can find this PC)")
}

#[cfg(target_os = "macos")]
pub fn start(name: &str, port: u16, pc_id: &str) -> Result<Advertiser, String> {
    let port_arg = port.to_string();
    let id_arg = format!("id={pc_id}");
    let mut cmd = crate::proc::cmd("dns-sd");
    cmd.args(["-R", name, SERVICE, "local", port_arg.as_str(), id_arg.as_str(), "v=2"]);
    spawn(cmd, "dns-sd")
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn start(_name: &str, _port: u16, _pc_id: &str) -> Result<Advertiser, String> {
    Err("Phones can't find this PC automatically on this system yet; type the address shown here".into())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn spawn(mut cmd: Command, what: &str) -> Result<Advertiser, String> {
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    match cmd.spawn() {
        Ok(child) => Ok(Advertiser { child: Some(child) }),
        Err(_) => Err(format!("Couldn't start {what}")),
    }
}

/// Runs in the child between fork and exec: ask Linux to SIGTERM the helper when we die.
#[cfg(target_os = "linux")]
fn parent_death_signal() {
    // Same declaration as the other modules that call prctl, so rustc sees one signature.
    extern "C" {
        fn prctl(option: i32, arg2: usize, arg3: usize, arg4: usize, arg5: usize) -> i32;
    }
    const PR_SET_PDEATHSIG: i32 = 1;
    const SIGTERM: usize = 15;
    unsafe {
        prctl(PR_SET_PDEATHSIG, SIGTERM, 0, 0, 0);
    }
}
