//! Colours, taken from the active Omarchy theme when there is one.

use crate::cache::home_dir;
use ratatui::style::Color;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, path::PathBuf, time::SystemTime};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemePreset {
    #[default]
    Auto,
    Midnight,
    Catppuccin,
    TokyoNight,
    RosePine,
    Cyberpunk,
    Forest,
    Sunset,
    Nord,
    Obsidian,
}

impl ThemePreset {
    pub const ALL: [ThemePreset; 10] = [
        ThemePreset::Auto,
        ThemePreset::Midnight,
        ThemePreset::Catppuccin,
        ThemePreset::TokyoNight,
        ThemePreset::RosePine,
        ThemePreset::Cyberpunk,
        ThemePreset::Forest,
        ThemePreset::Sunset,
        ThemePreset::Nord,
        ThemePreset::Obsidian,
    ];

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|&p| p == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn label(self) -> &'static str {
        match self {
            ThemePreset::Auto => "Auto",
            ThemePreset::Midnight => "Midnight",
            ThemePreset::Catppuccin => "Catppuccin",
            ThemePreset::TokyoNight => "Tokyo Night",
            ThemePreset::RosePine => "Rose Pine",
            ThemePreset::Cyberpunk => "Cyberpunk",
            ThemePreset::Forest => "Forest",
            ThemePreset::Sunset => "Sunset",
            ThemePreset::Nord => "Nord",
            ThemePreset::Obsidian => "Obsidian",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub bg: Color,
    pub panel: Color,
    pub select: Color,
    pub text: Color,
    pub bright: Color,
    pub dim: Color,
    pub faint: Color,
    pub accent: Color,
    pub warm: Color,
    pub gold: Color,
    pub red: Color,
}

fn rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let h = hex.trim().trim_matches(|c| c == '"' || c == '\'').strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let part = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    Some((part(0)?, part(2)?, part(4)?))
}

pub fn mix(a: Color, b: Color, t: f64) -> Color {
    match (a, b) {
        (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) => {
            let f = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * t.clamp(0.0, 1.0)).round() as u8;
            Color::Rgb(f(r1, r2), f(g1, g2), f(b1, b2))
        }
        _ => b,
    }
}

fn colors_path() -> PathBuf {
    let state = home_dir().join(".local/state/omarchy/current/theme/colors.toml");
    if state.is_file() {
        state
    } else {
        home_dir().join(".config/omarchy/current/theme/colors.toml")
    }
}

impl Theme {
    pub fn stamp() -> Option<SystemTime> {
        fs::metadata(colors_path()).and_then(|m| m.modified()).ok()
    }

    pub fn for_preset(preset: ThemePreset) -> Self {
        match preset {
            ThemePreset::Auto => Self::load(),
            ThemePreset::Midnight => Self::from_palette(
                (15, 17, 26),
                (26, 30, 44),
                (44, 52, 76),
                (206, 214, 232),
                (118, 224, 166),
                (242, 184, 108),
                (128, 212, 248),
                (238, 108, 122),
            ),
            ThemePreset::Catppuccin => Self::from_palette(
                (30, 30, 46),
                (42, 43, 62),
                (69, 71, 90),
                (205, 214, 244),
                (203, 166, 247),
                (250, 179, 135),
                (249, 226, 175),
                (243, 139, 168),
            ),
            ThemePreset::TokyoNight => Self::from_palette(
                (26, 27, 38),
                (36, 40, 59),
                (54, 62, 92),
                (192, 202, 245),
                (122, 162, 247),
                (224, 175, 104),
                (125, 207, 255),
                (247, 118, 142),
            ),
            ThemePreset::RosePine => Self::from_palette(
                (25, 23, 36),
                (38, 35, 58),
                (64, 61, 82),
                (224, 222, 244),
                (235, 188, 186),
                (246, 193, 119),
                (196, 167, 231),
                (235, 111, 146),
            ),
            ThemePreset::Cyberpunk => Self::from_palette(
                (13, 10, 24),
                (28, 20, 46),
                (58, 32, 84),
                (224, 226, 246),
                (0, 240, 255),
                (255, 110, 199),
                (255, 224, 92),
                (255, 72, 118),
            ),
            ThemePreset::Forest => Self::from_palette(
                (18, 25, 21),
                (29, 39, 33),
                (46, 62, 52),
                (208, 220, 210),
                (132, 218, 148),
                (228, 188, 112),
                (166, 222, 176),
                (226, 116, 116),
            ),
            ThemePreset::Sunset => Self::from_palette(
                (26, 16, 22),
                (42, 26, 34),
                (68, 42, 52),
                (236, 218, 214),
                (255, 142, 104),
                (255, 196, 118),
                (255, 172, 192),
                (244, 96, 112),
            ),
            ThemePreset::Nord => Self::from_palette(
                (46, 52, 64),
                (59, 66, 82),
                (76, 86, 106),
                (216, 222, 233),
                (136, 192, 208),
                (235, 203, 139),
                (163, 190, 140),
                (191, 97, 106),
            ),
            ThemePreset::Obsidian => Self::from_palette(
                (10, 10, 12),
                (22, 22, 26),
                (42, 44, 52),
                (212, 216, 224),
                (236, 240, 248),
                (188, 196, 210),
                (222, 210, 178),
                (238, 102, 108),
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn from_palette(
        bg: (u8, u8, u8),
        panel: (u8, u8, u8),
        select: (u8, u8, u8),
        text: (u8, u8, u8),
        accent: (u8, u8, u8),
        warm: (u8, u8, u8),
        gold: (u8, u8, u8),
        red: (u8, u8, u8),
    ) -> Self {
        let bg = Color::Rgb(bg.0, bg.1, bg.2);
        let text = Color::Rgb(text.0, text.1, text.2);
        let lift = |c: Color, t: f64| mix(c, Color::Rgb(255, 255, 255), t);
        Self {
            bg,
            panel: Color::Rgb(panel.0, panel.1, panel.2),
            select: Color::Rgb(select.0, select.1, select.2),
            text,
            bright: lift(text, 0.45),
            dim: mix(bg, text, 0.62),
            faint: mix(bg, text, 0.34),
            accent: Color::Rgb(accent.0, accent.1, accent.2),
            warm: Color::Rgb(warm.0, warm.1, warm.2),
            gold: Color::Rgb(gold.0, gold.1, gold.2),
            red: Color::Rgb(red.0, red.1, red.2),
        }
    }

    pub fn load() -> Self {
        let raw = fs::read_to_string(colors_path()).unwrap_or_default();
        let map: HashMap<&str, (u8, u8, u8)> = raw
            .lines()
            .filter_map(|l| {
                let (k, v) = l.split_once('=')?;
                Some((k.trim(), rgb(v)?))
            })
            .collect();
        let get = |key: &str, fallback: (u8, u8, u8)| {
            let (r, g, b) = map.get(key).copied().unwrap_or(fallback);
            Color::Rgb(r, g, b)
        };
        let bg = get("background", (18, 19, 22));
        let text = get("foreground", (205, 208, 216));
        // Muted themes still need clearly readable highlights, so lift toward white.
        let lift = |c: Color, t: f64| mix(c, Color::Rgb(255, 255, 255), t);
        let accent = lift(get("accent", (118, 220, 148)), 0.22);
        Self {
            bg,
            panel: get("lighter_background", (30, 32, 38)),
            select: get("selection", (46, 50, 60)),
            text,
            bright: lift(text, 0.45),
            dim: mix(bg, text, 0.62),
            faint: mix(bg, text, 0.34),
            accent,
            warm: lift(get("yellow", (230, 160, 90)), 0.15),
            gold: lift(get("cyan", (225, 195, 100)), 0.1),
            red: lift(get("red", (220, 100, 100)), 0.2),
        }
    }
}
