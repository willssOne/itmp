//! Apple-style dark palette, fonts, icons and small reusable pieces.

use gpui::{div, hsla, prelude::*, px, rgb, svg, Div, Hsla, Rgba, SharedString, Svg};

/// Window / content background.
pub fn bg() -> Rgba {
    rgb(0x1c1c1e)
}
/// Sidebar background (a touch lighter, like the vibrancy sidebar on macOS).
pub fn sidebar() -> Rgba {
    rgb(0x232325)
}
/// The transport bar at the top.
pub fn bar() -> Rgba {
    rgb(0x252527)
}
/// The "LCD" now-playing capsule in the middle of the bar.
pub fn lcd() -> Rgba {
    rgb(0x2e2e31)
}
pub fn panel() -> Rgba {
    rgb(0x202022)
}
pub fn text() -> Hsla {
    hsla(0., 0., 0.96, 1.)
}
pub fn text2() -> Hsla {
    hsla(0., 0., 1., 0.55)
}
pub fn text3() -> Hsla {
    hsla(0., 0., 1., 0.32)
}
pub fn separator() -> Hsla {
    hsla(0., 0., 1., 0.08)
}
pub fn hover() -> Hsla {
    hsla(0., 0., 1., 0.06)
}
pub fn selected() -> Hsla {
    hsla(0., 0., 1., 0.11)
}
/// Apple Music's pink-red.
pub fn accent() -> Rgba {
    rgb(0xfa2d48)
}
pub fn accent_h() -> Hsla {
    accent().into()
}

#[cfg(target_os = "windows")]
pub const FONT: &str = "Segoe UI Variable Text";
#[cfg(target_os = "windows")]
pub const FONT_DISPLAY: &str = "Segoe UI Variable Display";
#[cfg(target_os = "macos")]
pub const FONT: &str = ".SystemUIFont";
#[cfg(target_os = "macos")]
pub const FONT_DISPLAY: &str = ".SystemUIFont";
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub const FONT: &str = "Inter";
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub const FONT_DISPLAY: &str = "Inter";

pub fn icon(name: &'static str) -> Svg {
    svg().path(SharedString::new_static(icon_path(name))).flex_none()
}

fn icon_path(name: &'static str) -> &'static str {
    match name {
        "play" => "icons/play.svg",
        "pause" => "icons/pause.svg",
        "next" => "icons/next.svg",
        "prev" => "icons/prev.svg",
        "shuffle" => "icons/shuffle.svg",
        "repeat" => "icons/repeat.svg",
        "repeat-one" => "icons/repeat-one.svg",
        "heart" => "icons/heart.svg",
        "heart-fill" => "icons/heart-fill.svg",
        "search" => "icons/search.svg",
        "queue" => "icons/queue.svg",
        "lyrics" => "icons/lyrics.svg",
        "volume" => "icons/volume.svg",
        "volume-low" => "icons/volume-low.svg",
        "note" => "icons/note.svg",
        "playlist" => "icons/playlist.svg",
        "chart" => "icons/chart.svg",
        "download" => "icons/download.svg",
        "x" => "icons/x.svg",
        "plus" => "icons/plus.svg",
        "chevron-down" => "icons/chevron-down.svg",
        "expand" => "icons/expand.svg",
        "clock" => "icons/clock.svg",
        _ => "icons/note.svg",
    }
}

/// Embedded icon assets for GPUI's `svg()` element.
pub struct Assets;

impl gpui::AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        macro_rules! icons {
            ($($name:literal),* $(,)?) => {
                match path {
                    $(concat!("icons/", $name, ".svg") => Some(include_bytes!(concat!("../../assets/icons/", $name, ".svg")).as_slice()),)*
                    _ => None,
                }
            };
        }
        let bytes = icons!(
            "play", "pause", "next", "prev", "shuffle", "repeat", "repeat-one", "heart",
            "heart-fill", "search", "queue", "lyrics", "volume", "volume-low", "note",
            "playlist", "chart", "download", "x", "plus", "chevron-down", "expand", "clock",
        );
        Ok(bytes.map(std::borrow::Cow::Borrowed))
    }

    fn list(&self, _path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

/// A round, borderless icon button with a soft hover wash.
pub fn icon_button(id: impl Into<gpui::ElementId>, name: &'static str, size: f32, color: Hsla) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size + 14.))
        .rounded_full()
        .cursor_pointer()
        .hover(|s| s.bg(hover()))
        .active(|s| s.bg(selected()))
        .child(icon(name).size(px(size)).text_color(color))
}

/// Filled capsule button ("Play", "Shuffle") like the header buttons in Apple Music.
pub fn pill_button(id: impl Into<gpui::ElementId>, icon_name: &'static str, label: &'static str, primary: bool) -> gpui::Stateful<Div> {
    let (bg, fg) = if primary {
        (accent_h(), hsla(0., 0., 1., 1.))
    } else {
        (hsla(0., 0., 1., 0.10), accent_h())
    };
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(7.))
        .h(px(32.))
        .px(px(22.))
        .rounded(px(8.))
        .bg(bg)
        .cursor_pointer()
        .hover(move |s| s.bg(bg.opacity(0.85)))
        .active(move |s| s.bg(bg.opacity(0.7)))
        .text_size(px(13.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(fg)
        .child(icon(icon_name).size(px(13.)).text_color(fg))
        .child(label)
}

/// Rounded artwork placeholder (a soft gradient square with a music note).
pub fn art_placeholder(size: f32, radius: f32) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(px(radius))
        .bg(gpui::linear_gradient(
            160.,
            gpui::linear_color_stop(rgb(0x3a3a3e), 0.),
            gpui::linear_color_stop(rgb(0x2a2a2d), 1.),
        ))
        .child(icon("note").size(px((size * 0.42).max(10.))).text_color(text3()))
}

pub fn fmt_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Exponential smoothing factor for a frame of `dt` seconds (frame-rate independent).
pub fn ease_k(dt: f32, speed: f32) -> f32 {
    1. - (-dt * speed).exp()
}
