//! Real-time audio DSP effects rack applied inside mpv via FFmpeg `lavfi` filters,
//! plus one-click studio "vibe" macros that combine DSP, speed/pitch, and EQ.

use crate::{eq::Equalizer, tempo::Tune};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReverbMode {
    #[default]
    Off,
    Room,
    Hall,
    Cathedral,
}

impl ReverbMode {
    pub fn next(self) -> Self {
        match self {
            ReverbMode::Off => ReverbMode::Room,
            ReverbMode::Room => ReverbMode::Hall,
            ReverbMode::Hall => ReverbMode::Cathedral,
            ReverbMode::Cathedral => ReverbMode::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ReverbMode::Off => "Off",
            ReverbMode::Room => "Room",
            ReverbMode::Hall => "Hall",
            ReverbMode::Cathedral => "Cathedral",
        }
    }

    fn filter(self) -> Option<&'static str> {
        match self {
            ReverbMode::Off => None,
            ReverbMode::Room => Some("aecho=0.85:0.86:45|75:0.30|0.20"),
            ReverbMode::Hall => Some("aecho=0.82:0.88:85|145|210:0.40|0.28|0.18"),
            ReverbMode::Cathedral => Some("aecho=0.80:0.90:120|220|360:0.46|0.34|0.24"),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StereoMode {
    #[default]
    Normal,
    Wide,
    Mono,
}

impl StereoMode {
    pub fn next(self) -> Self {
        match self {
            StereoMode::Normal => StereoMode::Wide,
            StereoMode::Wide => StereoMode::Mono,
            StereoMode::Mono => StereoMode::Normal,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            StereoMode::Normal => "Normal",
            StereoMode::Wide => "Wide",
            StereoMode::Mono => "Mono",
        }
    }

    fn filter(self) -> Option<&'static str> {
        match self {
            StereoMode::Normal => None,
            StereoMode::Wide => Some("extrastereo=m=1.65"),
            StereoMode::Mono => Some("pan=stereo|c0=0.5*c0+0.5*c1|c1=0.5*c0+0.5*c1"),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToneFilter {
    #[default]
    Clean,
    LoFi,
    Underwater,
    ClubBass,
    Radio,
}

impl ToneFilter {
    pub fn next(self) -> Self {
        match self {
            ToneFilter::Clean => ToneFilter::LoFi,
            ToneFilter::LoFi => ToneFilter::Underwater,
            ToneFilter::Underwater => ToneFilter::ClubBass,
            ToneFilter::ClubBass => ToneFilter::Radio,
            ToneFilter::Radio => ToneFilter::Clean,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ToneFilter::Clean => "Clean",
            ToneFilter::LoFi => "Lo-Fi",
            ToneFilter::Underwater => "Underwater",
            ToneFilter::ClubBass => "Club Bass",
            ToneFilter::Radio => "AM Radio",
        }
    }

    fn filter(self, dsp: &AudioDsp) -> Option<String> {
        Some(match self {
            ToneFilter::Clean => return None,
            ToneFilter::LoFi => {
                "highpass=f=140,lowpass=f=3600,acompressor=threshold=-18dB:ratio=2.8".into()
            }
            ToneFilter::Underwater => {
                let mut g = format!("lowpass=f={}:poles=2", dsp.uw_cutoff_hz);
                if dsp.uw_warmth_db > 0 {
                    g.push_str(&format!(",equalizer=f=180:t=o:w=1.2:g={}", dsp.uw_warmth_db));
                }
                g
            }
            ToneFilter::ClubBass => {
                "volume=-3.5dB,bass=g=6.5:f=72:w=0.65,acompressor=threshold=-16dB:ratio=2.5".into()
            }
            ToneFilter::Radio => "highpass=f=420,lowpass=f=2400,acompressor=threshold=-20dB:ratio=4".into(),
        })
    }
}

/// Real-time audio DSP settings persisted in `Library`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioDsp {
    pub reverb: ReverbMode,
    /// Auto-panning 8D spatial swirl around the stereo field.
    pub spatial_8d: bool,
    pub stereo: StereoMode,
    pub tone: ToneFilter,
    /// Center-channel vocal cancellation for karaoke / instrumental listening.
    pub vocal_cut: bool,
    /// Dynamic loudness normalizer to keep quiet & loud songs at a consistent level.
    pub normalize: bool,
    /// Underwater tone: how muffled it is (low-pass cutoff, Hz) and how much low-end warmth (dB).
    pub uw_cutoff_hz: u16,
    pub uw_warmth_db: u8,
}

/// (min, max, default) of the Underwater controls.
pub const UW_CUTOFF: (u16, u16, u16) = (150, 3000, 460);
pub const UW_WARMTH: (u8, u8, u8) = (0, 9, 3);

impl Default for AudioDsp {
    fn default() -> Self {
        Self {
            reverb: ReverbMode::default(),
            spatial_8d: false,
            stereo: StereoMode::default(),
            tone: ToneFilter::default(),
            vocal_cut: false,
            normalize: false,
            uw_cutoff_hz: UW_CUTOFF.2,
            uw_warmth_db: UW_WARMTH.2,
        }
    }
}

impl AudioDsp {
    /// One step of the Underwater cutoff (about 20 %, so each step sounds even).
    pub fn step_uw_cutoff(&mut self, dir: i8) {
        let c = self.uw_cutoff_hz.clamp(UW_CUTOFF.0, UW_CUTOFF.1) as f64;
        let n = if dir > 0 { c * 1.2 } else { c / 1.2 };
        self.uw_cutoff_hz = ((n / 10.0).round() as u16 * 10).clamp(UW_CUTOFF.0, UW_CUTOFF.1);
    }

    pub fn step_uw_warmth(&mut self, dir: i8) {
        let v = self.uw_warmth_db as i16 + dir as i16;
        self.uw_warmth_db = v.clamp(UW_WARMTH.0 as i16, UW_WARMTH.1 as i16) as u8;
    }

    pub fn is_active(&self) -> bool {
        self.reverb != ReverbMode::Off
            || self.spatial_8d
            || self.stereo != StereoMode::Normal
            || self.tone != ToneFilter::Clean
            || self.vocal_cut
            || self.normalize
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Short compact summary for the player bar / header badge.
    pub fn badge(&self) -> Option<String> {
        if !self.is_active() {
            return None;
        }
        let mut tags: Vec<&'static str> = Vec::new();
        if self.tone != ToneFilter::Clean {
            tags.push(self.tone.label());
        }
        if self.reverb != ReverbMode::Off {
            tags.push(self.reverb.label());
        }
        if self.spatial_8d {
            tags.push("8D");
        }
        if self.vocal_cut {
            tags.push("Karaoke");
        }
        if self.stereo != StereoMode::Normal {
            tags.push(self.stereo.label());
        }
        if self.normalize {
            tags.push("Norm");
        }
        Some(tags.join("·"))
    }

    /// Compiles enabled DSP effects into an FFmpeg `lavfi` filter graph.
    #[cfg(test)]
    pub fn filter_graph(&self) -> Option<String> {
        self.filter_graph_for_channels(false)
    }

    /// Compiles enabled DSP effects into an FFmpeg `lavfi` filter graph.
    /// When `surround_51` is true, stereo-only filters (`stereotools`, `extrastereo`,
    /// `pan=stereo`, `apulsator`) are skipped so 6 discrete 5.1 channels stay intact.
    pub fn filter_graph_for_channels(&self, surround_51: bool) -> Option<String> {
        if !self.is_active() {
            return None;
        }
        let mut parts: Vec<String> = Vec::with_capacity(6);
        if self.vocal_cut && !surround_51 {
            parts.push("stereotools=mlev=0.05".into());
        }
        if let Some(f) = self.tone.filter(self) {
            parts.push(f);
        }
        if !surround_51 {
            if let Some(f) = self.stereo.filter() {
                parts.push(f.into());
            }
        }
        if let Some(f) = self.reverb.filter() {
            parts.push(f.into());
        }
        if self.spatial_8d && !surround_51 {
            parts.push("apulsator=mode=sine:hz=0.14:amount=0.85".into());
        }
        if self.normalize {
            parts.push("dynaudnorm=f=150:g=15:p=0.92".into());
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(","))
        }
    }
}

/// One-click combo vibes that coordinate Audio DSP, Speed/Pitch, and EQ together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioVibe {
    Clean,
    SlowedReverb,
    Nightcore,
    Spatial8D,
    LoFiChill,
    Karaoke,
    ClubCar,
    Underwater,
}

impl AudioVibe {
    pub const ALL: [AudioVibe; 8] = [
        AudioVibe::Clean,
        AudioVibe::SlowedReverb,
        AudioVibe::Nightcore,
        AudioVibe::Spatial8D,
        AudioVibe::LoFiChill,
        AudioVibe::Karaoke,
        AudioVibe::ClubCar,
        AudioVibe::Underwater,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AudioVibe::Clean => "Clean Studio",
            AudioVibe::SlowedReverb => "Slowed + Reverb",
            AudioVibe::Nightcore => "Nightcore",
            AudioVibe::Spatial8D => "8D Headphones",
            AudioVibe::LoFiChill => "Lo-Fi Chill",
            AudioVibe::Karaoke => "Karaoke",
            AudioVibe::ClubCar => "Club / Car",
            AudioVibe::Underwater => "Underwater",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            AudioVibe::Clean => "Clean",
            AudioVibe::SlowedReverb => "Slowed+Rev",
            AudioVibe::Nightcore => "Nightcore",
            AudioVibe::Spatial8D => "8D Audio",
            AudioVibe::LoFiChill => "Lo-Fi",
            AudioVibe::Karaoke => "Karaoke",
            AudioVibe::ClubCar => "Club",
            AudioVibe::Underwater => "Underwater",
        }
    }

    pub fn apply(self, dsp: &mut AudioDsp, tune: &mut Tune, eq: &mut Equalizer) {
        let keep_norm = dsp.normalize;
        let keep_uw = (dsp.uw_cutoff_hz, dsp.uw_warmth_db);
        match self {
            AudioVibe::Clean => {
                dsp.reset();
                dsp.normalize = keep_norm;
                tune.reset();
                eq.reset();
            }
            AudioVibe::SlowedReverb => {
                *dsp = AudioDsp {
                    reverb: ReverbMode::Hall,
                    stereo: StereoMode::Wide,
                    normalize: keep_norm,
                    ..AudioDsp::default()
                };
                *tune = Tune {
                    speed: 0.85,
                    semitones: 12.0 * 0.85f64.log2(),
                    linked: true,
                };
                eq.apply_preset(1); // Bass Boost
            }
            AudioVibe::Nightcore => {
                *dsp = AudioDsp {
                    reverb: ReverbMode::Off,
                    stereo: StereoMode::Normal,
                    normalize: keep_norm,
                    ..AudioDsp::default()
                };
                *tune = Tune {
                    speed: 1.25,
                    semitones: 12.0 * 1.25f64.log2(),
                    linked: true,
                };
                eq.apply_preset(8); // Treble
            }
            AudioVibe::Spatial8D => {
                *dsp = AudioDsp {
                    reverb: ReverbMode::Room,
                    spatial_8d: true,
                    stereo: StereoMode::Wide,
                    normalize: keep_norm,
                    ..AudioDsp::default()
                };
                tune.reset();
                eq.reset();
            }
            AudioVibe::LoFiChill => {
                *dsp = AudioDsp {
                    reverb: ReverbMode::Room,
                    tone: ToneFilter::LoFi,
                    normalize: keep_norm,
                    ..AudioDsp::default()
                };
                *tune = Tune {
                    speed: 0.95,
                    semitones: 12.0 * 0.95f64.log2(),
                    linked: true,
                };
                eq.apply_preset(7); // Late Night
            }
            AudioVibe::Karaoke => {
                *dsp = AudioDsp {
                    reverb: ReverbMode::Room,
                    vocal_cut: true,
                    normalize: keep_norm,
                    ..AudioDsp::default()
                };
                tune.reset();
                eq.reset();
            }
            AudioVibe::ClubCar => {
                *dsp = AudioDsp {
                    reverb: ReverbMode::Off,
                    stereo: StereoMode::Wide,
                    tone: ToneFilter::ClubBass,
                    normalize: keep_norm,
                    ..AudioDsp::default()
                };
                tune.reset();
                eq.apply_preset(2); // 808 / Sub
            }
            AudioVibe::Underwater => {
                *dsp = AudioDsp {
                    reverb: ReverbMode::Hall,
                    tone: ToneFilter::Underwater,
                    normalize: keep_norm,
                    ..AudioDsp::default()
                };
                *tune = Tune {
                    speed: 0.92,
                    semitones: 12.0 * 0.92f64.log2(),
                    linked: true,
                };
                eq.reset();
            }
        }
        (dsp.uw_cutoff_hz, dsp.uw_warmth_db) = keep_uw;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_dsp_emits_no_graph_and_vibes_compose_cleanly() {
        let mut dsp = AudioDsp::default();
        assert!(!dsp.is_active());
        assert!(dsp.filter_graph().is_none());

        let mut tune = Tune::default();
        let mut eq = Equalizer::default();
        AudioVibe::SlowedReverb.apply(&mut dsp, &mut tune, &mut eq);
        assert!(dsp.is_active());
        assert!((tune.speed - 0.85).abs() < 1e-6);
        let graph = dsp.filter_graph().expect("slowed+reverb graph");
        assert!(graph.contains("aecho="));
        assert!(graph.contains("extrastereo="));

        AudioVibe::Spatial8D.apply(&mut dsp, &mut tune, &mut eq);
        let g8d = dsp.filter_graph().unwrap();
        assert!(g8d.contains("apulsator="));

        AudioVibe::Clean.apply(&mut dsp, &mut tune, &mut eq);
        assert!(!dsp.is_active());
        assert!((tune.speed - 1.0).abs() < 1e-6);
    }

    #[test]
    fn underwater_controls_shape_the_filter() {
        let mut dsp = AudioDsp { tone: ToneFilter::Underwater, ..AudioDsp::default() };
        assert_eq!(dsp.filter_graph().unwrap(), "lowpass=f=460:poles=2,equalizer=f=180:t=o:w=1.2:g=3");
        dsp.step_uw_cutoff(-1);
        dsp.uw_warmth_db = 0;
        assert_eq!(dsp.filter_graph().unwrap(), "lowpass=f=380:poles=2");
        for _ in 0..40 {
            dsp.step_uw_cutoff(1);
        }
        assert_eq!(dsp.uw_cutoff_hz, UW_CUTOFF.1);
    }
}
