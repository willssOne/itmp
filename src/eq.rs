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

    /// Label of the filter instance for `band` (target of `af-command`).
    pub fn band_target(band: usize) -> String {
        format!("equalizer@b{band}")
    }

    /// FFmpeg `lavfi` graph of the 10-band octave EQ, with headroom attenuation when boosting.
    /// Fixed-shape (preamp + all ten bands, flat bands at 0 dB) whose gains can be
    /// changed live with `af-command`, so fading the EQ never rebuilds the filter chain.
    pub fn morph_graph(gains: &[f64; BANDS]) -> String {
        let mut parts = vec![format!("volume@pre=volume={:.2}dB", Self::preamp_db(gains))];
        for (i, (freq, gain)) in FREQS.iter().zip(gains.iter()).enumerate() {
            parts.push(format!("equalizer@b{i}=f={freq}:t=o:w=1.0:g={gain:.2}"));
        }
        parts.join(",")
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
    fn morph_graph_has_fixed_shape_and_presets_generate_valid_graphs() {
        let mut eq = Equalizer::default();
        let flat = Equalizer::morph_graph(&eq.target_gains());
        assert!(flat.contains("volume@pre=volume=0.00dB"));
        assert_eq!(flat.matches("equalizer@b").count(), BANDS);
        assert_eq!(eq.active_preset_name(), "Flat");

        eq.apply_preset(1); // Bass Boost
        let graph = Equalizer::morph_graph(&eq.target_gains());
        assert!(graph.contains("volume@pre=volume=-4.55dB"));
        assert!(graph.contains("equalizer@b0=f=31:t=o:w=1.0:g=7.00"));
        assert_eq!(graph.matches("equalizer@b").count(), BANDS);

        eq.enabled = false;
        assert_eq!(eq.target_gains(), [0.0; BANDS]);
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
