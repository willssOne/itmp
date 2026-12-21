//! Short auditions never enter the download queue, library, play history or listening stats.
use crate::{App, Job, WorkerMsg};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub(super) struct Preview {
    pub job: Job,
    pub token: u64,
    child: Option<Child>,
    started: Instant,
    resume: Option<String>,
    volume: i32,
}

impl Drop for Preview {
    fn drop(&mut self) {
        if let Some(mut process) = self.child.take() {
            let _ = process.kill();
            let _ = process.wait();
        }
    }
}

fn command(volume: i32) -> Command {
    let mut cmd = crate::proc::cmd("mpv");
    // mpv's yt-dlp hook resolves the selected stream. mpv itself reads just the
    // opening audio with bounded readahead, without an output file or disk cache.
    cmd.args([
        "--no-config", "--no-terminal", "--no-video", "--audio-display=no",
        "--start=0", "--length=10", "--cache=no", "--demuxer-readahead-secs=0",
        "--demuxer-max-bytes=128KiB", "--demuxer-max-back-bytes=0",
        "--stream-buffer-size=64KiB", "--network-timeout=12",
        "--resume-playback=no", "--save-position-on-quit=no",
        "--ytdl=yes", "--ytdl-format=bestaudio/best",
        "--ytdl-raw-options=ignore-config=,no-cache-dir=,playlist-end=1",
    ])
    .arg(format!("--volume={}", volume.clamp(0, 100)))
    .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd
}

impl App {
    pub(crate) fn previewing(&self, job: &Job) -> bool {
        self.preview.as_ref().is_some_and(|p| p.job.same_recording(job))
    }

    pub(crate) fn toggle_preview(&mut self, job: Job) {
        if self.previewing(&job) {
            self.stop_preview(true);
            return;
        }
        // Inherit the paused song when moving directly between previews.
        let resume = self.preview.take().and_then(|mut old| old.resume.take());
        self.play_when_ready = None;
        self.next_job_id += 1;
        let token = self.next_job_id;
        self.preview = Some(Preview {
            job: job.clone(), token, child: None, started: Instant::now(),
            resume, volume: self.player.volume,
        });
        if let Some(name) = job.source.strip_prefix("local:") {
            self.start_sample(token, Ok(self.dir.join(name).into_os_string()));
        } else if let Some(path) = self.find_saved(&job).map(|name| self.dir.join(name)).filter(|p| p.is_file()) {
            self.start_sample(token, Ok(path.into_os_string()));
        } else if job.source == "audiosearch:" {
            self.set_notice(format!("Finding preview · {}", job.label()));
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                let result = crate::downloader::pick_best_audio_source(&job.title, &job.artist, job.duration_sec);
                let _ = tx.send(WorkerMsg::PreviewSource(token, result));
            });
        } else {
            self.start_sample(token, Ok(job.source.into()));
        }
    }

    pub(crate) fn start_sample(&mut self, token: u64, source: Result<std::ffi::OsString, String>) {
        let Some(p) = self.preview.as_mut().filter(|p| p.token == token) else { return };
        let result = source.and_then(|source| {
            command(self.player.volume).arg("--").arg(source).spawn()
                .map_err(|e| format!("Cannot start mpv: {e}"))
        });
        match result {
            Ok(child) => {
                if p.resume.is_none() && self.pb.active && !self.pb.paused {
                    p.resume = self.player.current_file.clone();
                    self.player.set_pause(true);
                }
                p.child = Some(child);
                p.volume = self.player.volume;
                p.started = Instant::now();
                let label = p.job.label();
                self.set_notice(format!("10 second preview · {label}"));
            }
            Err(err) => {
                self.stop_preview(true);
                self.set_notice(format!("Preview unavailable: {err}"));
            }
        }
    }

    pub(crate) fn stop_preview(&mut self, resume: bool) {
        let Some(p) = self.preview.take() else { return };
        let restart = resume && p.resume.is_some() && p.resume == self.player.current_file;
        drop(p);
        if restart { self.player.set_pause(false); }
    }

    pub(crate) fn poll_preview(&mut self) -> bool {
        let Some(p) = &mut self.preview else { return false };
        // Also bound time spent waiting for a stalled extractor or network stream.
        let failed = if p.started.elapsed() > Duration::from_secs(40) {
            true
        } else if let Some(child) = &mut p.child {
            if self.player.volume != p.volume {
                self.stop_preview(true);
                return true;
            }
            match child.try_wait() {
                Ok(None) => return false,
                Ok(Some(status)) => !status.success(),
                Err(_) => true,
            }
        } else {
            return false;
        };
        self.stop_preview(true);
        self.set_notice(if failed { "Preview unavailable. Check mpv, yt-dlp and the source." } else { "Preview finished" });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_command_has_no_disk_cache_and_ends_at_ten_seconds() {
        let cmd = command(70);
        let args: Vec<_> = cmd.get_args().map(|arg| arg.to_str().unwrap()).collect();
        for required in ["--start=0", "--length=10", "--cache=no", "--volume=70",
                         "--resume-playback=no", "--save-position-on-quit=no"] {
            assert!(args.contains(&required));
        }
    }

    /// The Linux CI runner supplies mpv. Serve a two-minute WAV entirely in
    /// memory, without an audio device or any external streaming service.
    #[cfg(target_os = "linux")]
    #[test]
    fn stream_stops_early_and_leaves_no_file() {
        use std::{fs, io::{Read, Write}, net::TcpListener, thread};
        if std::env::var_os("PEAR_TEST_PREVIEW").is_none() { return; }
        let dir = std::env::temp_dir().join(format!("pear-preview-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/sample.wav", server.local_addr().unwrap());
        let bytes = 120u32 * 44100 * 4;
        let sending = thread::spawn(move || {
            let (mut client, _) = server.accept().unwrap();
            client.set_write_timeout(Some(Duration::from_secs(15))).unwrap();
            let mut request = [0; 4096];
            assert!(client.read(&mut request).unwrap() > 0);
            write!(client, "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes + 44).unwrap();
            let mut header = b"RIFF".to_vec();
            header.extend((bytes + 36).to_le_bytes());
            header.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
            header.extend(44100u32.to_le_bytes());
            header.extend(176400u32.to_le_bytes());
            header.extend(b"\x04\0\x10\0data");
            header.extend(bytes.to_le_bytes());
            client.write_all(&header).unwrap();
            let mut sent = 0;
            while sent < bytes && client.write_all(&[0; 8192]).is_ok() { sent += 8192; }
            sent
        });
        let start = Instant::now();
        let status = command(50).current_dir(&dir).args(["--ao=null", "--", &url]).status().unwrap();
        assert!(status.success(), "mpv exited with {status}");
        assert!((9.0..16.0).contains(&start.elapsed().as_secs_f64()));
        let sent = sending.join().unwrap();
        assert!(sent < bytes, "preview fetched the complete track");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir(dir).unwrap();
    }
}
