//! Crossfade between songs, set up like Spotify: one length slider (0 = off, up to 12 s).
//! "Smart mix" additionally reads both songs' DNA (see `dna.rs`) to shorten the fade when
//! tempos or keys clash, skip silent intros, and land the new song on the beat.
//!
//! The incoming song plays on a second mpv ("standby"). When it is time, `play_next` runs as
//! usual with the two players swapped, so queue, history, lyrics, censor and stats all
//! behave as for any other song change.

use crate::{
    dna,
    player::{CrossfadeJob, MpvPlayer},
    qol, App, RepeatMode,
};
use std::{path::Path, time::Instant};

pub const MAX_SECS: u8 = 12;
pub const DEFAULT_SECS: u8 = 6;
/// The next song is started this long (media seconds) before its cue so it can load.
const LEAD: f64 = 0.6;

pub struct State {
    pub standby: MpvPlayer,
    pub dna: dna::Store,
    plan: Option<(String, String, dna::Transition)>,
    pending: Option<dna::Transition>,
    swapped: bool,
    cleanup: bool,
    retry_at: Option<Instant>,
}

impl State {
    pub fn new() -> Self {
        Self {
            standby: MpvPlayer::with_tag("-b"),
            dna: dna::Store::default(),
            plan: None,
            pending: None,
            swapped: false,
            cleanup: false,
            retry_at: None,
        }
    }
}

impl App {
    pub fn crossfade_secs(&self) -> u8 {
        self.lib.crossfade_secs.unwrap_or(DEFAULT_SECS).min(MAX_SECS)
    }

    pub fn crossfade_smart(&self) -> bool {
        !self.lib.crossfade_smart_off
    }

    pub fn crossfade_beatmatch(&self) -> bool {
        !self.lib.crossfade_beatmatch_off
    }

    pub fn crossfade_label(&self) -> String {
        match self.crossfade_secs() {
            0 => "off".into(),
            s => format!("{s}s"),
        }
    }

    pub fn crossfade_step(&mut self, delta: i8) {
        let v = (self.crossfade_secs() as i16 + delta as i16).clamp(0, MAX_SECS as i16) as u8;
        self.edit(|lib| lib.crossfade_secs = Some(v));
        self.xf.plan = None;
        self.set_notice(if v == 0 {
            "Crossfade off: songs play back to back".to_string()
        } else {
            format!("Crossfade: {v}s")
        });
    }

    pub fn toggle_crossfade_beatmatch(&mut self) {
        let off = self.edit(|lib| {
            lib.crossfade_beatmatch_off = !lib.crossfade_beatmatch_off;
            lib.crossfade_beatmatch_off
        });
        self.xf.plan = None;
        self.set_notice(if off {
            "Beatmatch off: songs keep their own tempo in a mix"
        } else {
            "Beatmatch on: tempos are synced and the bass is swapped like a DJ mix"
        });
    }

    pub fn toggle_crossfade_smart(&mut self) {
        let off = self.edit(|lib| {
            lib.crossfade_smart_off = !lib.crossfade_smart_off;
            lib.crossfade_smart_off
        });
        self.xf.plan = None;
        self.set_notice(if off {
            "Smart mix off: plain fade of the set length"
        } else {
            "Smart mix on: fades follow each song's tempo, key and intro/outro"
        });
    }

    /// Called every tick: starts the crossfade when the playing song is near its cue.
    pub fn maybe_crossfade(&mut self) {
        self.player.reap_fade();
        if self.xf.cleanup && !self.player.fade_active() {
            self.xf.cleanup = false;
            self.xf.standby.go_idle();
        }
        let secs = self.crossfade_secs() as f64;
        if secs <= 0.0
            || !self.pb.active
            || self.pb.paused
            || self.pb.dur < secs * 2.0 + 10.0
            || self.repeat == RepeatMode::One
            || self.ab_loop.a.is_some()
            || self.sleep_timer.mode == qol::SleepMode::EndOfTrack
            || self.player.fade_active()
            || self.xf.retry_at.is_some_and(|t| Instant::now() < t)
        {
            return;
        }
        let Some(cur) = self.player.current_file.clone() else {
            return;
        };
        let Some(next) = self.queue.front().or_else(|| self.upcoming.front()).cloned() else {
            return;
        };
        if next == cur {
            return;
        }
        let speed = self.lib.tune.speed.max(0.1);
        let remaining = self.pb.dur - self.pb.pos;
        // Analyze both songs early; get() starts the work the first time.
        let a = self.xf.dna.get(&self.dir, &cur);
        let b = self.xf.dna.get(&self.dir, &next);
        if remaining > secs + 30.0 {
            return;
        }
        if !self.xf.standby.is_started() {
            self.xf.standby.warm();
        }
        let ready = self.xf.dna.settled(&cur) && self.xf.dna.settled(&next);
        if !ready && remaining > secs + 3.0 {
            return;
        }
        let smart = self.crossfade_smart();
        let stale = !matches!(&self.xf.plan, Some((c, n, _)) if *c == cur && *n == next);
        if stale || (ready && self.xf.plan.as_ref().is_some_and(|p| p.2.note == "plain") && smart) {
            let t = dna::plan(self.pb.dur, a.as_deref(), b.as_deref(), secs, smart, self.crossfade_beatmatch());
            self.xf.plan = Some((cur.clone(), next.clone(), t));
        }
        let Some((_, _, tr)) = self.xf.plan.clone() else {
            return;
        };
        if self.pb.pos + LEAD * speed < tr.fire_at {
            return;
        }
        let mut tr = tr;
        // Late (analysis finished after the cue): start right away; shortened to fit below.
        tr.fire_at = tr.fire_at.max(self.pb.pos + 0.1 * speed);
        tr.overlap = tr.overlap.min((self.pb.dur - tr.fire_at).max(1.0));
        let label = format!(
            "crossfade {:.0}s{}",
            tr.overlap,
            if tr.note.is_empty() || tr.note == "plain" { String::new() } else { format!(" ({})", tr.note) }
        );
        self.xf.pending = Some(tr);
        self.play_next(false);
        self.xf.pending = None;
        self.xf.plan = None;
        self.xf.retry_at = Some(Instant::now() + std::time::Duration::from_secs(4));
        if self.player.fade_active() {
            let n = self.status.clone();
            self.set_notice(format!("{n} · {label}"));
        }
    }

    /// Start of a song change: if a crossfade is pending, the standby becomes the player.
    pub fn xfade_begin(&mut self) {
        if self.xf.pending.is_none() {
            return;
        }
        self.player.finish_fade();
        if !self.xf.standby.is_started() {
            self.xf.standby.warm();
        }
        std::mem::swap(&mut self.player, &mut self.xf.standby);
        self.player.adopt_settings(&self.xf.standby);
        // The history logic reads the previous song from the active player.
        self.player.current_file = self.xf.standby.current_file.clone();
        self.xf.swapped = true;
    }

    /// Loads the song: a crossfade when `xfade_begin` swapped the players, else a plain play.
    pub fn xfade_play(&mut self, path: &Path, fname: &str) -> Result<(), String> {
        if !self.xf.swapped {
            return self.player.play_file(path, fname);
        }
        self.xf.swapped = false;
        let Some(tr) = self.xf.pending.clone() else {
            return self.player.play_file(path, fname);
        };
        let job = CrossfadeJob {
            fire_at: tr.fire_at,
            overlap: tr.overlap,
            b_start: tr.b_start,
            tempo: tr.tempo,
            bass_swap: tr.bass_swap,
        };
        match self.player.start_crossfade(&self.xf.standby, path, fname, job) {
            Ok(()) => {
                self.xf.cleanup = true;
                Ok(())
            }
            Err(e) => {
                // Hand back to the song that is still playing.
                std::mem::swap(&mut self.player, &mut self.xf.standby);
                Err(e)
            }
        }
    }
}
