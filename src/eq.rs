//! 10-band octave graphic equalizer applied inside mpv via libavfilter (`lavfi`).

use serde::{Deserialize, Serialize};

pub const BANDS: usize = 10;
pub const FREQS: [u32; BANDS] = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
pub const LABELS: [&str; BANDS] = [
    "31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k",
];
pub const MIN_DB: f64 = -12.0;
pub const MAX_DB: f64 = 12.0;

pub struct Preset {
    pub name: &'static str,
    pub gains: [f64; BANDS],
}

pub const PRESETS: &[Preset] = &[
    Preset {
        name: "Flat",
        gains: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    },
    Preset {
        name: "Bass Boost",
        gains: [7.0, 6.0, 4.0, 2.0, 0.0, 0.0, 0.0, 1.0, 2.0, 2.0],
    },
    Preset {
        name: "808 / Sub",
        gains: [9.0, 7.0, 3.0, 0.0, -1.0, 0.0, 1.0, 2.0, 3.0, 2.0],
    },
    Preset {
        name: "Hip-Hop",
        gains: [5.0, 4.0, 2.0, 1.0, -1.0, -1.0, 1.0, 2.0, 3.0, 4.0],
    },
    Preset {
        name: "Vocal",
        gains: [-2.0, -2.0, -1.0, 1.0, 4.0, 5.0, 4.0, 2.0, 0.0, -1.0],
    },
    Preset {
        name: "Electronic",
        gains: [6.0, 5.0, 2.0, 0.0, -2.0, 1.0, 2.0, 4.0, 5.0, 5.0],
    },
    Preset {
        name: "Rock",
        gains: [4.0, 3.0, 1.0, -1.0, -2.0, 0.0, 2.0, 4.0, 5.0, 4.0],
    },
    Preset {
        name: "Late Night",
        gains: [-4.0, -2.0, 0.0, 2.0, 3.0, 3.0, 2.0, 0.0, -2.0, -4.0],
    },
    Preset {
        name: "Treble",
        gains: [-1.0, -1.0, 0.0, 0.0, 0.0, 2.0, 4.0, 6.0, 7.0, 6.0],
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Equalizer {
    pub enabled: bool,
    pub gains: [f64; BANDS],
}

impl Default for Equalizer {
    fn default() -> Self {
        Self {
            enabled: true,
            gains: [0.0; BANDS],
        }
    }
}

impl Equalizer {
    pub fn sanitized(mut self) -> Self {
        for g in &mut self.gains {
            *g = if g.is_finite() {
                g.round().clamp(MIN_DB, MAX_DB)
            } else {
                0.0
            };
        }
        self
    }

    pub fn is_flat(&self) -> bool {
        self.gains.iter().all(|g| g.abs() < 0.05)
    }

    pub fn is_active(&self) -> bool {
        self.enabled && !self.is_flat()
    }

    pub fn step_band(&mut self, band: usize, delta_db: f64) {
        if let Some(g) = self.gains.get_mut(band) {
            *g = (*g + delta_db).round().clamp(MIN_DB, MAX_DB);
            self.enabled = true;
        }
    }

    pub fn set_band(&mut self, band: usize, db: f64) {
        if let Some(g) = self.gains.get_mut(band) {
            *g = db.round().clamp(MIN_DB, MAX_DB);
            self.enabled = true;
        }
    }

    pub fn apply_preset(&mut self, idx: usize) {
        if let Some(p) = PRESETS.get(idx) {
            self.gains = p.gains;
            self.enabled = true;
        }
    }

    pub fn active_preset_index(&self) -> Option<usize> {
        PRESETS.iter().position(|p| {
            p.gains
                .iter()
                .zip(self.gains.iter())
                .all(|(a, b)| (a - b).abs() < 0.05)
        })
    }

    pub fn active_preset_name(&self) -> &'static str {
        if !self.enabled {
            return "Off";
        }
        self.active_preset_index()
            .map(|i| PRESETS[i].name)
            .unwrap_or("Custom")
    }

    pub fn next_preset(&mut self) -> &'static str {
        let next = match self.active_preset_index() {
            Some(i) => (i + 1) % PRESETS.len(),
            None => 0,
        };
        self.apply_preset(next);
        PRESETS[next].name
    }

    pub fn reset(&mut self) {
        self.gains = [0.0; BANDS];
    }

    /// Gains the filter should have right now: the real ones, or all flat when the EQ is off.
    pub fn target_gains(&self) -> [f64; BANDS] {
        if self.enabled {
            self.gains
        } else {
            [0.0; BANDS]
        }
    }

    /// Headroom attenuation (dB, <= 0) for a set of gains; continuous so it can be morphed.
    pub fn preamp_db(gains: &[f64; BANDS]) -> f64 {
        let max_boost = gains.iter().copied().fold(0.0f64, f64::max);
        0.0 - (max_boost * 0.65).min(9.0)
    }

    /// FFmpeg `lavfi` filter chain implementing the 10-band octave EQ.
    /// Automatically applies gentle headroom attenuation when boosting to avoid clipping.
    pub fn filter_graph(&self) -> Option<String> {
        if !self.is_active() {
            return None;
        }
        let mut parts: Vec<String> = Vec::with_capacity(BANDS + 1);
        let max_boost = self
            .gains
            .iter()
            .copied()
            .fold(0.0f64, f64::max);
        if max_boost > 0.5 {
            let preamp = (max_boost * 0.65).min(9.0);
            parts.push(format!("volume=-{preamp:.1}dB"));
        }
        for (freq, &gain) in FREQS.iter().zip(self.gains.iter()) {
            if gain.abs() >= 0.05 {
                parts.push(format!("equalizer=f={freq}:t=o:w=1.0:g={gain:.1}"));
            }
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(","))
        }
    }

    /// Approximate linear visual gain multiplier at normalized frequency position `u` in `0.0..=1.0`.
    pub fn visual_gain(&self, u: f64) -> f32 {
        if !self.is_active() {
            return 1.0;
        }
        let pos = u.clamp(0.0, 1.0) * (BANDS - 1) as f64;
        let lo = pos.floor() as usize;
        let hi = (lo + 1).min(BANDS - 1);
        let frac = pos - lo as f64;
        let db = self.gains[lo] * (1.0 - frac) + self.gains[hi] * frac;
        // Subtle visual response (~±35% range) so boosting bass visibly pumps the low bars.
        (1.0 + db * 0.032).clamp(0.55, 1.45) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_eq_emits_no_filter_and_presets_generate_valid_graphs() {
        let mut eq = Equalizer::default();
        assert!(eq.filter_graph().is_none());
        assert_eq!(eq.active_preset_name(), "Flat");

        eq.apply_preset(1); // Bass Boost
        let graph = eq.filter_graph().expect("bass boost should produce graph");
        assert!(graph.contains("volume=-"));
        assert!(graph.contains("equalizer=f=31:t=o:w=1.0:g=7.0"));

        eq.enabled = false;
        assert!(eq.filter_graph().is_none());
    }

    #[test]
    fn clamps_invalid_and_extreme_band_gains() {
        let eq = Equalizer {
            enabled: true,
            gains: [99.0, -50.0, f64::NAN, 3.4, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        }
        .sanitized();
        assert_eq!(eq.gains[0], MAX_DB);
        assert_eq!(eq.gains[1], MIN_DB);
        assert_eq!(eq.gains[2], 0.0);
        assert_eq!(eq.gains[3], 3.0);
    }
}
