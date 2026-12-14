use super::App;
use std::os::unix::net::UnixDatagram;
use std::sync::OnceLock;

// Only the optional launcher supplies this private, per-session directory.
pub fn poll(app: &mut App) {
    static SOCKET: OnceLock<Option<UnixDatagram>> = OnceLock::new();
    let socket = SOCKET.get_or_init(|| {
        let path = std::path::PathBuf::from(std::env::var_os("PEAR_CONNECT_DIR")?);
        let socket = UnixDatagram::bind(path.join("desktop")).ok()?;
        socket.set_nonblocking(true).ok()?;
        Some(socket)
    });
    let Some(socket) = socket else { return };
    let mut buffer = [0; 128];
    for _ in 0..8 {
        let Ok((len, peer)) = socket.recv_from(&mut buffer) else {
            break;
        };
        let Some(reply) = peer.as_pathname() else {
            continue;
        };
        match std::str::from_utf8(&buffer[..len]).unwrap_or("") {
            "next" => app.play_next(false),
            "previous" => app.play_prev(),
            "play" if !app.pb.active || app.pb.paused => app.toggle_play_or_start(),
            "pause" if app.pb.active => app.player.set_pause(true),
            command if command.starts_with("seek/") => {
                if let Ok(ms) = command[5..].parse::<u32>() {
                    let seconds = (ms as f64 / 1000.0).min(app.pb.dur.max(0.0));
                    app.player.seek_abs(seconds);
                    app.smooth_pos = seconds;
                    app.pb.pos = seconds;
                }
            }
            command if command.starts_with("volume/") => {
                if let Ok(value) = command[7..].parse::<u8>() {
                    app.set_volume_saved(i32::from(value.min(100)));
                }
            }
            "state" => {
                let name = app.player.current_file.as_deref().unwrap_or("");
                let item = app.lib.entries.get(name);
                let msg = serde_json::json!({
                    "file": name,
                    "title": item.map(|e| e.title.as_str()).unwrap_or(name),
                    "artist": item.map(|e| e.artist.as_str()).unwrap_or(""),
                    "playing": app.pb.active && !app.pb.paused,
                    "seconds": app.smooth_pos.max(0.0),
                    "duration": app.pb.dur.max(0.0),
                    "rate": app.lib.tune.speed,
                    "volume": app.player.volume
                });
                let _ = socket.send_to(msg.to_string().as_bytes(), reply);
                continue;
            }
            _ => {}
        }
        let _ = socket.send_to(b"{}", reply);
    }
}
