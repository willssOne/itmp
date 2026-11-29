//! Optional visual & studio effects across itmp, configurable from Settings -> Effects.

use crate::theme::{mix, Theme};
use ratatui::style::Color;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effects {
    /// Warm studio spotlight, subtle cue sparks & smooth afterglow on parenthesized adlibs.
    pub adlib_fx: bool,
    /// Float active adlibs onto their own right-indented echo line below the main bar.
    pub adlib_float: bool,
    /// Bass-reactive kinetic glow, wider look-ahead wave & pulsing instrumental dots on lyrics.
    pub lyric_glow: bool,
    /// Cinema focus mode: dims surrounding lines and adds an active accent rail next to the current bar.
    pub lyric_spotlight: bool,
    /// Panel borders subtly breathe and sharpen on sub-bass hits (theme-matched).
    pub beat_borders: bool,
    /// Smooth gradient energy trail and bass-pulsing playhead on the progress bar.
    pub progress_spark: bool,
    /// Dynamically tint accent colors from the current song's album cover.
    pub album_tint: bool,
    /// Live horizontal studio dB VU meter with peak hold in the player bar.
    pub vu_meter: bool,
    /// Speed-linked spinning vinyl indicator in the album art & now-playing bar.
    pub vinyl_spin: bool,
    /// Sleek monochrome obsidian/silver/white mastering-console palette.
    pub mono_studio: bool,
    /// Show the live mini-visualizer strip above synced lyrics.
    pub mini_viz: bool,
    /// Show mood-matched edit photography behind Cinema kinetic lyrics.
    pub edit_backdrops: bool,
    /// Render a live song-wide audio loudness waveform skyline inside the seek bar.
    pub waveform_bar: bool,
    /// Show auto-detected tempo (BPM) with live beat pulse in the player bar.
    pub live_bpm: bool,
    /// Optional rotating color spectrum on the visualizer (off in all default presets).
    pub rainbow_spectrum: bool,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            adlib_fx: true,
            adlib_float: true,
            lyric_glow: true,
            lyric_spotlight: false,
            beat_borders: false,
            progress_spark: true,
            album_tint: false,
            vu_meter: false,
            vinyl_spin: false,
            mono_studio: false,
            mini_viz: true,
            edit_backdrops: true,
            waveform_bar: false,
            live_bpm: true,
            rainbow_spectrum: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectId {
    AdlibFx,
    AdlibFloat,
    LyricGlow,
    LyricSpotlight,
    BeatBorders,
    ProgressSpark,
    AlbumTint,
    VuMeter,
    VinylSpin,
    MonoStudio,
    MiniViz,
    EditBackdrops,
    WaveformBar,
    LiveBpm,
    RainbowSpectrum,
}

impl EffectId {
    pub const ALL: [EffectId; 15] = [
        EffectId::AdlibFx,
        EffectId::AdlibFloat,
        EffectId::LyricGlow,
        EffectId::LyricSpotlight,
        EffectId::BeatBorders,
        EffectId::ProgressSpark,
        EffectId::AlbumTint,
        EffectId::VuMeter,
        EffectId::VinylSpin,
        EffectId::MonoStudio,
        EffectId::MiniViz,
        EffectId::EditBackdrops,
        EffectId::WaveformBar,
        EffectId::LiveBpm,
        EffectId::RainbowSpectrum,
    ];

    pub fn name(self) -> &'static str {
        match self {
            EffectId::AdlibFx => "Adlib FX",
            EffectId::AdlibFloat => "Floating Adlibs",
            EffectId::LyricGlow => "Kinetic Lyrics",
            EffectId::LyricSpotlight => "Lyric Spotlight",
            EffectId::BeatBorders => "Bass Heartbeat",
            EffectId::ProgressSpark => "Glow Progress",
            EffectId::AlbumTint => "Cover Ambient Tint",
            EffectId::VuMeter => "Studio VU Meter",
            EffectId::VinylSpin => "Vinyl Spin",
            EffectId::MonoStudio => "Monochrome Console",
            EffectId::MiniViz => "Mini Visualizer",
            EffectId::EditBackdrops => "Cinema Edit Backdrops",
            EffectId::WaveformBar => "Waveform Seekbar",
            EffectId::LiveBpm => "Live BPM Pulse",
            EffectId::RainbowSpectrum => "Prism Spectrum",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            EffectId::AdlibFx => "Gold spotlight shimmer, cue sparks & smooth afterglow on active adlibs",
            EffectId::AdlibFloat => "Split active adlibs onto an echo track beneath the main vocal line",
            EffectId::LyricGlow => "Bass-reactive lyric bloom & pulsing beat dots (zero pre-lighting)",
            EffectId::LyricSpotlight => "Cinema focus: deeper dim on surrounding lines + active accent rail",
            EffectId::BeatBorders => "Panel borders breathe and sharpen with sub-bass kicks",
            EffectId::ProgressSpark => "Gradient energy trail & bass-pulsing playhead on the seek bar",
            EffectId::AlbumTint => "Extract the playing album cover's palette to tint UI accents",
            EffectId::VuMeter => "Live stereo-style dB VU meter with peak hold in the player bar",
            EffectId::VinylSpin => "Speed-synced spinning turntable indicator while playing",
            EffectId::MonoStudio => "High-contrast obsidian, silver & crisp white mastering look",
            EffectId::MiniViz => "Show the live spectrum visualizer strip above synced lyrics",
            EffectId::EditBackdrops => "Mood & lyric-matched photography backdrops in Cinema mode (K)",
            EffectId::WaveformBar => "Render a song-wide loudness waveform skyline on the seek bar so drops pop",
            EffectId::LiveBpm => "Auto-detect track BPM (speed-adjusted) with a pulsing tempo badge",
            EffectId::RainbowSpectrum => "Optional rotating rainbow spectrum on the visualizer",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectPreset {
    Minimal,
    Studio,
    Cinema,
    MonoConsole,
}

impl EffectPreset {
    pub fn label(self) -> &'static str {
        match self {
            EffectPreset::Minimal => "Minimal",
            EffectPreset::Studio => "Studio",
            EffectPreset::Cinema => "Cinema",
            EffectPreset::MonoConsole => "Mono Console",
        }
    }
}

impl Effects {
    pub fn get(&self, id: EffectId) -> bool {
        match id {
            EffectId::AdlibFx => self.adlib_fx,
            EffectId::AdlibFloat => self.adlib_float,
            EffectId::LyricGlow => self.lyric_glow,
            EffectId::LyricSpotlight => self.lyric_spotlight,
            EffectId::BeatBorders => self.beat_borders,
            EffectId::ProgressSpark => self.progress_spark,
            EffectId::AlbumTint => self.album_tint,
            EffectId::VuMeter => self.vu_meter,
            EffectId::VinylSpin => self.vinyl_spin,
            EffectId::MonoStudio => self.mono_studio,
            EffectId::MiniViz => self.mini_viz,
            EffectId::EditBackdrops => self.edit_backdrops,
            EffectId::WaveformBar => self.waveform_bar,
            EffectId::LiveBpm => self.live_bpm,
            EffectId::RainbowSpectrum => self.rainbow_spectrum,
        }
    }

    pub fn toggle(&mut self, id: EffectId) -> bool {
        let slot = match id {
            EffectId::AdlibFx => &mut self.adlib_fx,
            EffectId::AdlibFloat => &mut self.adlib_float,
            EffectId::LyricGlow => &mut self.lyric_glow,
            EffectId::LyricSpotlight => &mut self.lyric_spotlight,
            EffectId::BeatBorders => &mut self.beat_borders,
            EffectId::ProgressSpark => &mut self.progress_spark,
            EffectId::AlbumTint => &mut self.album_tint,
            EffectId::VuMeter => &mut self.vu_meter,
            EffectId::VinylSpin => &mut self.vinyl_spin,
            EffectId::MonoStudio => &mut self.mono_studio,
            EffectId::MiniViz => &mut self.mini_viz,
            EffectId::EditBackdrops => &mut self.edit_backdrops,
            EffectId::WaveformBar => &mut self.waveform_bar,
            EffectId::LiveBpm => &mut self.live_bpm,
            EffectId::RainbowSpectrum => &mut self.rainbow_spectrum,
        };
        *slot = !*slot;
        *slot
    }

    pub fn apply_preset(&mut self, preset: EffectPreset) {
        match preset {
            EffectPreset::Minimal => {
                *self = Self {
                    adlib_fx: false,
                    adlib_float: false,
                    lyric_glow: false,
                    lyric_spotlight: false,
                    beat_borders: false,
                    progress_spark: false,
                    album_tint: false,
                    vu_meter: false,
                    vinyl_spin: false,
                    mono_studio: false,
                    mini_viz: false,
                    edit_backdrops: false,
                    waveform_bar: false,
                    live_bpm: false,
                    rainbow_spectrum: false,
                };
            }
            EffectPreset::Studio => {
                *self = Self {
                    adlib_fx: true,
                    adlib_float: true,
                    lyric_glow: true,
                    lyric_spotlight: true,
                    beat_borders: false,
                    progress_spark: true,
                    album_tint: true,
                    vu_meter: true,
                    vinyl_spin: false,
                    mono_studio: false,
                    mini_viz: true,
                    edit_backdrops: true,
                    waveform_bar: false,
                    live_bpm: true,
                    rainbow_spectrum: false,
                };
            }
            EffectPreset::Cinema => {
                *self = Self {
                    adlib_fx: true,
                    adlib_float: true,
                    lyric_glow: true,
                    lyric_spotlight: true,
                    beat_borders: true,
                    progress_spark: true,
                    album_tint: true,
                    vu_meter: true,
                    vinyl_spin: true,
                    mono_studio: false,
                    mini_viz: true,
                    edit_backdrops: true,
                    waveform_bar: false,
                    live_bpm: true,
                    rainbow_spectrum: false,
                };
            }
            EffectPreset::MonoConsole => {
                *self = Self {
                    adlib_fx: true,
                    adlib_float: true,
                    lyric_glow: true,
                    lyric_spotlight: true,
                    beat_borders: true,
                    progress_spark: true,
                    album_tint: false,
                    vu_meter: true,
                    vinyl_spin: true,
                    mono_studio: true,
                    mini_viz: true,
                    edit_backdrops: true,
                    waveform_bar: false,
                    live_bpm: true,
                    rainbow_spectrum: false,
                };
            }
        }
    }

    pub fn enabled_count(&self) -> usize {
        EffectId::ALL.iter().filter(|&&id| self.get(id)).count()
    }
}

/// Converts HSV (`h` in 0..360, `s` and `v` in 0..1) into an RGB terminal color.
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> Color {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h as u32 {
        0..=59 => (c, x, 0.0),
        60..=119 => (x, c, 0.0),
        120..=179 => (0.0, c, x),
        180..=239 => (0.0, x, c),
        240..=299 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Color::Rgb(
        ((r + m) * 255.0).round() as u8,
        ((g + m) * 255.0).round() as u8,
        ((b + m) * 255.0).round() as u8,
    )
}

/// Samples a cover image and picks a vibrant, readable accent color for ambient tinting.
pub fn extract_cover_accent(path: &Path) -> Option<Color> {
    let img = crate::art::open_image(path)?;
    let small = img.thumbnail_exact(16, 16).to_rgb8();
    let mut best: Option<(f32, [u8; 3])> = None;
    for px in small.pixels() {
        let [r, g, b] = px.0;
        let rf = r as f32 / 255.0;
        let gf = g as f32 / 255.0;
        let bf = b as f32 / 255.0;
        let max = rf.max(gf).max(bf);
        let min = rf.min(gf).min(bf);
        let sat = if max > 1e-4 { (max - min) / max } else { 0.0 };
        let luma = 0.2126 * rf + 0.7152 * gf + 0.0722 * bf;
        if luma < 0.14 || luma > 0.92 {
            continue;
        }
        let score = sat * (1.0 - (luma - 0.55).abs() * 1.1);
        if best.map(|(bs, _)| score > bs).unwrap_or(true) {
            best = Some((score, [r, g, b]));
        }
    }
    let (_, [r, g, b]) = best?;
    let raw = Color::Rgb(r, g, b);
    Some(mix(raw, Color::Rgb(245, 245, 250), 0.18))
}

/// Returns the effective theme for the current frame after applying Monochrome Console or Cover Tint.
pub fn effective_theme(base: Theme, cover_accent: Option<Color>, effects: &Effects) -> Theme {
    if effects.mono_studio {
        return Theme {
            bg: Color::Rgb(14, 14, 16),
            panel: Color::Rgb(26, 26, 30),
            select: Color::Rgb(44, 44, 50),
            text: Color::Rgb(198, 200, 206),
            bright: Color::Rgb(250, 250, 252),
            dim: Color::Rgb(126, 128, 136),
            faint: Color::Rgb(68, 70, 78),
            accent: Color::Rgb(236, 238, 244),
            warm: Color::Rgb(176, 178, 186),
            gold: Color::Rgb(218, 212, 198),
            red: Color::Rgb(230, 115, 115),
        };
    }
    if !effects.album_tint {
        return base;
    }
    let Some(tint) = cover_accent else {
        return base;
    };
    Theme {
        accent: mix(base.accent, tint, 0.72),
        gold: mix(base.gold, mix(tint, Color::Rgb(255, 220, 140), 0.45), 0.55),
        warm: mix(base.warm, mix(tint, Color::Rgb(255, 175, 110), 0.40), 0.45),
        panel: mix(base.panel, tint, 0.07),
        select: mix(base.select, tint, 0.14),
        ..base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effects_presets_and_toggles_work() {
        let mut fx = Effects::default();
        assert!(fx.adlib_fx);
        assert!(fx.mini_viz);
        assert!(!fx.rainbow_spectrum);

        fx.apply_preset(EffectPreset::Minimal);
        assert_eq!(fx.enabled_count(), 0);

        fx.apply_preset(EffectPreset::Studio);
        assert!(fx.adlib_fx && fx.adlib_float && fx.vu_meter && !fx.rainbow_spectrum);

        fx.apply_preset(EffectPreset::Cinema);
        assert!(fx.vinyl_spin && fx.lyric_spotlight && !fx.rainbow_spectrum);

        fx.apply_preset(EffectPreset::MonoConsole);
        assert!(fx.mono_studio && !fx.rainbow_spectrum);

        let after = fx.toggle(EffectId::BeatBorders);
        assert!(!after);
        assert!(!fx.beat_borders);
    }

    #[test]
    fn hsv_produces_expected_primaries() {
        assert_eq!(hsv_to_rgb(0.0, 1.0, 1.0), Color::Rgb(255, 0, 0));
        assert_eq!(hsv_to_rgb(120.0, 1.0, 1.0), Color::Rgb(0, 255, 0));
        assert_eq!(hsv_to_rgb(240.0, 1.0, 1.0), Color::Rgb(0, 0, 255));
    }
}
