//! Song-to-song transitions the user designs (the Mix editor), and the styles the AI
//! planner (`dna::plan`) can pick. A `CustomTransition` for a pair wins over the planner.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Style {
    /// Let the song DNA decide (the AI transition).
    #[default]
    Auto,
    /// Equal-power volume crossfade.
    Crossfade,
    /// Beatmatched blend; the incoming bass waits, then swaps in on a downbeat.
    BassSwap,
    /// The outgoing song's last beat repeats as a fading echo; the incoming starts under it.
    EchoOut,
    /// Outgoing song is high-passed away while the incoming one opens up from a low-pass.
    FilterSweep,
    /// Outgoing builds (high-pass + volume swell), incoming drops in on the downbeat.
    Rise,
    /// Hard cut on a downbeat (no overlap).
    Cut,
}

impl Style {
    pub const ALL: [Style; 7] = [Style::Auto, Style::Crossfade, Style::BassSwap, Style::EchoOut, Style::FilterSweep, Style::Rise, Style::Cut];
    pub fn label(self) -> &'static str {
        match self {
            Style::Auto => "AI",
            Style::Crossfade => "Fade",
            Style::BassSwap => "Bass swap",
            Style::EchoOut => "Echo out",
            Style::FilterSweep => "Filter sweep",
            Style::Rise => "Rise",
            Style::Cut => "Cut",
        }
    }
}

/// Gain automation over the overlap: points of (t 0..=1 across the overlap, gain 0..=1),
/// sorted by t. Empty = the style's default curve.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Curve(pub Vec<(f32, f32)>);

impl Curve {
    /// Linear interpolation; `default` when the curve is empty.
    pub fn at(&self, t: f32, default: f32) -> f32 {
        let p = &self.0;
        if p.is_empty() {
            return default;
        }
        let t = t.clamp(0.0, 1.0);
        if t <= p[0].0 {
            return p[0].1;
        }
        for w in p.windows(2) {
            let ((t0, g0), (t1, g1)) = (w[0], w[1]);
            if t <= t1 {
                let f = if t1 > t0 { (t - t0) / (t1 - t0) } else { 1.0 };
                return g0 + (g1 - g0) * f;
            }
        }
        p[p.len() - 1].1
    }
}

/// A transition from song `from` into song `to` (library filenames), designed in the editor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomTransition {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub style: Style,
    /// Where in `from` the overlap starts (media seconds).
    pub out_at: f64,
    /// Where in `to` playback starts (media seconds).
    #[serde(default)]
    pub in_at: f64,
    /// Overlap length in seconds (0 for Cut).
    pub length: f64,
    /// Volume of the outgoing song across the overlap.
    #[serde(default)]
    pub out_gain: Curve,
    /// Volume of the incoming song across the overlap.
    #[serde(default)]
    pub in_gain: Curve,
    /// Lock both songs to a shared tempo during the overlap.
    #[serde(default = "yes")]
    pub beatmatch: bool,
}

fn yes() -> bool {
    true
}

/// The user's transition for this pair, if they made one.
pub fn find<'a>(list: &'a [CustomTransition], from: &str, to: &str) -> Option<&'a CustomTransition> {
    list.iter().find(|t| t.from == from && t.to == to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_interpolates_and_clamps() {
        let c = Curve(vec![(0.0, 1.0), (0.5, 1.0), (1.0, 0.0)]);
        assert_eq!(c.at(0.25, 0.3), 1.0);
        assert!((c.at(0.75, 0.3) - 0.5).abs() < 1e-6);
        assert_eq!(c.at(2.0, 0.3), 0.0);
        assert_eq!(Curve::default().at(0.4, 0.3), 0.3);
    }
}
