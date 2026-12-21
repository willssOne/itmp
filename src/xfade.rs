//! Crossfade between songs, set up like Spotify: one length (0 = off, up to 12 s).
//! "Smart mix" additionally reads both songs' DNA (see `dna.rs`) to shorten the fade when
//! tempos or keys clash, skip silent intros, and land the new song on the beat.
//!
//! The native audio engine does the mixing (see `native_audio/mix.rs`), so there is no
//! crossfade where mpv plays. Shortly before the cue, `play_next` runs as usual with
//! `pending` set: the song is cued over the playing one instead of replacing it, and queue,
//! history, lyrics, censor and stats all behave as for any other song change.

use crate::{dna, player::CrossfadeJob, qol, App, RepeatMode};
use std::time::{Duration, Instant};

/// Crossfades need the native audio engine.
pub const SUPPORTED: bool = cfg!(target_os = "linux");
pub const MAX_SECS: u8 = 12;
pub const DEFAULT_SECS: u8 = 6;
/// EQ / Audio FX transition times (ms): defaults, step of the +/- controls, and the longest.
pub const DEFAULT_EQ_FADE_MS: u16 = 500;
pub const DEFAULT_FX_FADE_MS: u16 = 800;
const FADE_STEP_MS: i16 = 100;
const MAX_FADE_MS: i16 = 3000;
/// The next song is cued this long (real seconds) ahead, so it is decoded in time.
const LEAD: f64 = 0.45;

#[derive(Default)]
pub struct State {
    dna: dna::Store,
    /// (playing song, next song, how they mix, made with everything known).
    plan: Option<(String, String, dna::Transition, bool)>,
    /// Set while `play_next` runs for a crossfade.
    pub pending: Option<CrossfadeJob>,
    retry_at: Option<Instant>,
}

pub fn fade_label(ms: u16) -> String {
    match ms {
        0 => "instant".into(),
        m if m % 1000 == 0 => format!("{} s", m / 1000),
        m => format!("{:.1} s", m as f64 / 1000.0),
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
            0 => "Off".into(),
            s => format!("{s} s"),
        }
    }

    pub fn crossfade_step(&mut self, delta: i8) {
        let v = (self.crossfade_secs() as i16 + delta as i16).clamp(0, MAX_SECS as i16) as u8;
        self.edit(|lib| lib.crossfade_secs = Some(v));
        self.xf.plan = None;
        self.set_notice(if v == 0 {
            "Crossfade off: songs play back to back".to_string()
        } else {
            format!("Crossfade: {v} s")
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

    pub fn eq_fade_ms(&self) -> u16 {
        self.lib.eq_fade_ms.unwrap_or(DEFAULT_EQ_FADE_MS)
    }

    pub fn fx_fade_ms(&self) -> u16 {
        self.lib.fx_fade_ms.unwrap_or(DEFAULT_FX_FADE_MS)
    }

    pub fn apply_fade_times(&mut self) {
        let (eq, fx) = (self.eq_fade_ms(), self.fx_fade_ms());
        self.player.set_fades(eq as u32, fx as u32);
    }

    fn stepped(ms: u16, dir: i8) -> u16 {
        (ms as i16 + dir as i16 * FADE_STEP_MS).clamp(0, MAX_FADE_MS) as u16
    }

    pub fn eq_fade_step(&mut self, dir: i8) {
        let ms = Self::stepped(self.eq_fade_ms(), dir);
        self.edit(|lib| lib.eq_fade_ms = Some(ms));
        self.apply_fade_times();
        self.set_notice(format!("Equalizer changes: {}", fade_label(ms)));
    }

    pub fn fx_fade_step(&mut self, dir: i8) {
        let ms = Self::stepped(self.fx_fade_ms(), dir);
        self.edit(|lib| lib.fx_fade_ms = Some(ms));
        self.apply_fade_times();
        self.set_notice(format!("Effect changes: {}", fade_label(ms)));
    }

    /// Forgets the planned transition so the next poll plans it again (after a settings change
    /// or a preview).
    pub fn replan_next(&mut self) {
        self.xf.plan = None;
    }

    /// Song position at which `maybe_crossfade` has to run next, so the app can wake for it.
    pub fn next_cue(&self) -> Option<f64> {
        let (cur, _, tr, _) = self.xf.plan.as_ref()?;
        (self.player.current_file.as_ref() == Some(cur)).then(|| tr.fire_at - LEAD * self.lib.tune.speed)
    }

    /// Called after each playback poll: cues the next song when the playing one nears its end.
    pub fn maybe_crossfade(&mut self) {
        let secs = self.crossfade_secs() as f64;
        // A transition the user designed for this pair plays even with crossfade off.
        let pair = self.player.current_file.clone().zip(self.queue.front().or_else(|| self.upcoming.front()).cloned());
        let has_custom = pair.as_ref().is_some_and(|(c, n)| self.active_custom(c, n).is_some());
        if (!has_custom && (secs <= 0.0 || self.pb.dur < secs * 2.0 + 10.0))
            || !self.pb.active
            || self.pb.paused
            || self.repeat == RepeatMode::One
            || self.ab_loop.a.is_some()
            || self.sleep_timer.mode == qol::SleepMode::EndOfTrack
            || self.xf.retry_at.is_some_and(|t| Instant::now() < t)
        {
            self.xf.plan = None;
            return;
        }
        let remaining = self.pb.dur - self.pb.pos;
        // Skipping through songs shouldn't analyze each one.
        if self.pb.pos < 8.0 && remaining > 60.0 && !has_custom {
            return;
        }
        let Some((cur, next)) = pair else { return };
        if next == cur || next.ends_with(".stream") || self.play_when_ready.is_some() || !self.player.can_crossfade(&self.playback_path(&next)) {
            self.xf.plan = None;
            return;
        }
        let smart = self.crossfade_smart();
        // The user's own transition for this pair can cue long before the end of the song.
        let custom = self.active_custom(&cur, &next);
        let dna_on = smart || self.lib.ai_transitions;
        let (a, b) = if dna_on {
            (self.xf.dna.get(&self.dir, &cur), self.xf.dna.get(&self.dir, &next))
        } else {
            (None, None)
        };
        if remaining > secs + 30.0 && custom.is_none() {
            return;
        }
        let ready = !dna_on || (self.xf.dna.settled(&cur) && self.xf.dna.settled(&next));
        if !ready && remaining > secs + 3.0 {
            return;
        }
        let fresh = matches!(&self.xf.plan, Some((c, n, _, full)) if *c == cur && *n == next && *full == ready);
        if !fresh {
            let t = dna::plan_pair(
                self.pb.dur,
                a.as_deref(),
                b.as_deref(),
                secs,
                smart,
                self.crossfade_beatmatch(),
                self.lib.ai_transitions,
                custom.as_ref(),
            );
            self.xf.plan = Some((cur, next, t, ready));
        }
        let Some((_, _, tr, _)) = &self.xf.plan else { return };
        let speed = self.lib.tune.speed.max(0.1);
        if self.pb.pos + LEAD * speed < tr.fire_at {
            return;
        }
        let mut tr = tr.clone();
        // Late (analysis finished after the cue, or a seek past it): start right away, the
        // same amount further into the new song so the beats still line up.
        let late = self.pb.pos + 0.12 * speed - tr.fire_at;
        if late > 0.0 {
            tr.fire_at += late;
            tr.b_start += late * tr.tempo.map_or(1.0, |(x, y)| x / y);
            tr.overlap = (tr.overlap - late).min(self.pb.dur - tr.fire_at).max(0.5);
        }
        let label = format!(
            "{:.0} s mix{}",
            tr.overlap.max(1.0),
            if tr.note.is_empty() || tr.note == "plain" { String::new() } else { format!(" ({})", tr.note) }
        );
        self.xf.plan = None;
        self.xf.retry_at = Some(Instant::now() + Duration::from_secs(4));
        self.xf.pending = Some(CrossfadeJob {
            fire_at: tr.fire_at,
            overlap: tr.overlap,
            b_start: tr.b_start,
            tempo: tr.tempo,
            bass_swap: tr.bass_swap,
            auto: tr.auto.clone(),
        });
        self.play_next(false);
        // Taken when the crossfade was started.
        if self.xf.pending.take().is_none() {
            let n = self.status.clone();
            self.set_notice(format!("{n} · {label}"));
        }
    }
}
