//! Apple-style dark palette, fonts, icons and small reusable pieces.

use std::cell::{Cell, RefCell};

use gpui::{div, hsla, prelude::*, px, rgb, svg, Div, Hsla, Rgba, SharedString, Stateful, Svg};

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
/// Raised surfaces: cards, popovers, sheets.
pub fn card() -> Hsla {
    hsla(0., 0., 1., 0.045)
}
pub fn popover() -> Hsla {
    hsla(240. / 360., 0.03, 0.15, 0.98)
}
pub fn text() -> Hsla {
    hsla(0., 0., 0.96, 1.)
}
pub fn text2() -> Hsla {
    hsla(0., 0., 1., 0.62)
}
/// Hints and captions. About 4.5:1 on the window background (WCAG AA for small text).
pub fn text3() -> Hsla {
    hsla(0., 0., 1., 0.47)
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
pub fn danger() -> Hsla {
    rgb(0xff453a).into()
}
pub fn gold() -> Hsla {
    rgb(0xffcc4d).into()
}

thread_local! {
    /// The accent follows the chosen theme (Apple Music pink-red by default).
    static ACCENT: Cell<u32> = const { Cell::new(0xfa2d48) };
}

thread_local! {
    /// "Reduced Motion": entrances become quick fades, glides become instant.
    static REDUCED: Cell<bool> = const { Cell::new(false) };
}

pub fn set_reduced_motion(on: bool) {
    REDUCED.with(|r| r.set(on));
}

pub fn reduced_motion() -> bool {
    REDUCED.with(|r| r.get())
}

/// Animation length for `ms`, shortened under Reduced Motion.
pub fn anim_ms(ms: u64) -> u64 {
    if reduced_motion() { (ms / 3).clamp(1, 120) } else { ms }
}

/// Distance of a slide, zero under Reduced Motion.
pub fn slide(px_: f32) -> f32 {
    if reduced_motion() { 0. } else { px_ }
}

/// Speed of an exponential glide, near-instant under Reduced Motion.
pub fn glide(speed: f32) -> f32 {
    if reduced_motion() { speed.max(60.) } else { speed }
}

pub fn set_accent(rgb_hex: u32) {
    ACCENT.with(|a| a.set(rgb_hex));
}

pub fn accent() -> Rgba {
    rgb(ACCENT.with(|a| a.get()))
}
pub fn accent_h() -> Hsla {
    accent().into()
}

#[cfg(target_os = "windows")]
const FONT_PREF: &str = "Segoe UI Variable Text";
#[cfg(target_os = "windows")]
const FONT_DISPLAY_PREF: &str = "Segoe UI Variable Display";
#[cfg(target_os = "windows")]
const FONT_MONO_PREF: &str = "Cascadia Mono";
#[cfg(target_os = "macos")]
const FONT_PREF: &str = ".SystemUIFont";
#[cfg(target_os = "macos")]
const FONT_DISPLAY_PREF: &str = ".SystemUIFont";
#[cfg(target_os = "macos")]
const FONT_MONO_PREF: &str = "Menlo";
// Linux draws the bundled static Inter weights (see glyphs::register_inter), so every weight is real.
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const FONT_PREF: &str = "Pear Inter";
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const FONT_DISPLAY_PREF: &str = "Pear Inter Display";
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const FONT_MONO_PREF: &str = "DejaVu Sans Mono";
/// Tried in order when the preferred monospace family isn't installed.
const FONT_MONO_MORE: [&str; 10] = [
    "JetBrains Mono",
    "JetBrainsMono Nerd Font",
    "Liberation Mono",
    "Noto Sans Mono",
    "Fira Code",
    "Hack",
    "Ubuntu Mono",
    "Adwaita Mono",
    "Consolas",
    "Courier New",
];

/// UI font families actually used, resolved once at startup (see `init_fonts`).
static FONTS: std::sync::OnceLock<[SharedString; 3]> = std::sync::OnceLock::new();

/// Resolves the preferred families to the faces GPUI really draws with. A family that isn't
/// installed used to be looked up (and fail, formatting an error) for every run of text on
/// every frame before GPUI fell back; now it is looked up once and the fallback is used directly.
pub fn init_fonts(cx: &gpui::App) {
    let ts = cx.text_system();
    let pick = |name: &'static str| -> SharedString {
        let id = ts.resolve_font(&gpui::font(name));
        ts.get_font_for_id(id).map(|f| f.family).unwrap_or_else(|| name.into())
    };
    let mono = std::iter::once(FONT_MONO_PREF).chain(FONT_MONO_MORE).find(|name| pick(name) == *name);
    let _ = FONTS.set([pick(FONT_PREF), pick(FONT_DISPLAY_PREF), pick(mono.unwrap_or(FONT_MONO_PREF))]);
}

fn fonts() -> &'static [SharedString; 3] {
    FONTS.get_or_init(|| [FONT_PREF.into(), FONT_DISPLAY_PREF.into(), FONT_MONO_PREF.into()])
}

/// Body text family.
pub fn font() -> SharedString {
    fonts()[0].clone()
}

/// Headline family.
pub fn font_display() -> SharedString {
    fonts()[1].clone()
}

/// Monospace family.
pub fn font_mono() -> SharedString {
    fonts()[2].clone()
}

macro_rules! with_icon_names {
    ($cb:ident) => {
        $cb!(
            "play", "pause", "next", "prev", "shuffle", "repeat", "repeat-one", "heart",
            "heart-fill", "search", "queue", "lyrics", "volume", "volume-low", "note",
            "playlist", "chart", "download", "x", "plus", "chevron-down", "expand", "clock",
            "gear", "sliders", "filter", "film", "user", "disc", "more", "trash", "chevron-left",
            "chevron-right", "help", "mute", "moon", "loop", "sparkles", "command", "check",
            "link", "external", "refresh", "info", "gauge", "wave", "inbox", "play-next", "eye",
            "zap", "minus", "grid", "mic", "palette", "grip", "home", "clock-plus", "album",
            "mic-artist", "more-h", "eye-off", "radio", "save", "chevron-up", "arrow-up-top", "mini", "share",
            "copy", "headphones", "broom", "link-off", "alert", "star", "star-fill", "pencil", "undo",
            "theme-pear", "theme-midnight", "theme-cat", "theme-city", "theme-rose", "theme-chip",
            "theme-tree", "theme-sunset", "theme-snow", "theme-gem", "theme-cover", "theme-mono",
            "viz-bars", "viz-mirror", "viz-wave", "viz-pulse", "viz-waterfall", "viz-stars",
        )
    };
}

pub fn icon(name: &'static str) -> Svg {
    macro_rules! icon_path {
        ($($n:literal),* $(,)?) => {
            match name {
                $($n => SharedString::new_static(concat!("icons/", $n, ".svg")),)*
                _ => SharedString::from(format!("icons/{name}.svg")),
            }
        };
    }
    svg().path(with_icon_names!(icon_path)).flex_none()
}

/// Embedded icon assets for GPUI's `svg()` element.
pub struct Assets;

impl gpui::AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        macro_rules! icons {
            ($($name:literal),* $(,)?) => {
                match path {
                    $(concat!("icons/", $name, ".svg") => Some(include_bytes!(concat!("../../assets/icons/", $name, ".svg")).as_slice()),)*
                    "pear-music.svg" => Some(include_bytes!("../../assets/pear-music.svg").as_slice()),
                    // Unknown names fall back to the note glyph instead of drawing nothing.
                    _ if path.starts_with("icons/") => Some(include_bytes!("../../assets/icons/note.svg").as_slice()),
                    _ => None,
                }
            };
        }
        let bytes = with_icon_names!(icons);
        Ok(bytes.map(std::borrow::Cow::Borrowed))
    }

    fn list(&self, _path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

/// A round, borderless icon button with a soft hover wash.
pub fn icon_button(id: impl Into<gpui::ElementId>, name: &'static str, size: f32, color: Hsla) -> Stateful<Div> {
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
pub fn pill_button(
    id: impl Into<gpui::ElementId>,
    icon_name: &'static str,
    label: impl Into<SharedString>,
    primary: bool,
) -> Stateful<Div> {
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
        .px(px(20.))
        .rounded(px(8.))
        .bg(bg)
        .cursor_pointer()
        .hover(move |s| s.bg(bg.opacity(0.85)))
        .active(move |s| s.bg(bg.opacity(0.7)))
        .text_size(px(13.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(fg)
        .child(icon(icon_name).size(px(13.)).text_color(fg))
        .child(label.into())
}

/// Quiet rounded button for secondary actions (text, optional leading icon).
pub fn soft_button(id: impl Into<gpui::ElementId>, icon_name: Option<&'static str>, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .h(px(28.))
        .px(px(12.))
        .rounded(px(7.))
        .bg(hsla(0., 0., 1., 0.07))
        .border_1()
        .border_color(separator())
        .cursor_pointer()
        .hover(|s| s.bg(hsla(0., 0., 1., 0.11)))
        .active(|s| s.bg(hsla(0., 0., 1., 0.15)))
        .text_size(px(12.5))
        .text_color(text())
        .when_some(icon_name, |d, n| d.child(icon(n).size(px(13.)).text_color(text2())))
        .child(label.into())
}

/// Capsule toggle chip: filled with the accent when on.
pub fn chip(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .h(px(26.))
        .px(px(12.))
        .rounded_full()
        .cursor_pointer()
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::MEDIUM)
        .when(on, |d| d.bg(accent_h()).text_color(hsla(0., 0., 1., 1.)))
        .when(!on, |d| {
            d.bg(hsla(0., 0., 1., 0.07))
                .text_color(text())
                .hover(|s| s.bg(hsla(0., 0., 1., 0.12)))
        })
        .child(label.into())
}

/// One segment of a segmented control (wrap several in `segmented()`).
pub fn segment(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .whitespace_nowrap()
        .items_center()
        .justify_center()
        .h(px(24.))
        .px(px(12.))
        .rounded(px(6.))
        .cursor_pointer()
        .text_size(px(12.))
        .font_weight(if on { gpui::FontWeight::SEMIBOLD } else { gpui::FontWeight::NORMAL })
        .when(on, |d| d.bg(hsla(0., 0., 1., 0.18)).shadow_sm())
        .when(!on, |d| d.text_color(text2()).hover(|s| s.text_color(text())))
        .child(label.into())
}

/// Segmented control. It never grows past its parent: on a narrow page its segments wrap onto
/// a second row rather than clipping their labels.
pub fn segmented() -> Div {
    div()
        .flex()
        .flex_wrap()
        .flex_none()
        .max_w_full()
        .items_center()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(8.))
        .bg(hsla(0., 0., 1., 0.07))
}

/// iOS-style switch.
pub fn switch(on: bool) -> Div {
    div()
        .relative()
        .flex_none()
        .w(px(36.))
        .h(px(21.))
        .rounded_full()
        .bg(if on { accent_h() } else { hsla(0., 0., 1., 0.16) })
        .child(
            div()
                .absolute()
                .top(px(2.))
                .left(px(if on { 17. } else { 2. }))
                .size(px(17.))
                .rounded_full()
                .bg(hsla(0., 0., 1., 1.))
                .shadow_sm(),
        )
}

/// Grouped settings card (rounded inset list like iOS/macOS settings).
pub fn group_card() -> Div {
    div()
        .flex()
        .flex_col()
        .rounded(px(10.))
        .bg(card())
        .border_1()
        .border_color(separator())
        .overflow_hidden()
}

/// A row inside `group_card()`: title (+ optional detail) on the left, control on the right.
/// Controls added after it wrap onto their own line when the row is too narrow for both.
pub fn group_row(title: impl Into<SharedString>, detail: Option<String>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(12.))
        .min_h(px(46.))
        .px(px(14.))
        .py(px(8.))
        .border_b_1()
        .border_color(separator())
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(200.))
                .overflow_hidden()
                .child(div().text_size(px(13.)).child(title.into()))
                .when_some(detail, |d, s| {
                    d.child(div().text_size(px(11.5)).text_color(text2()).child(SharedString::from(s)))
                }),
        )
}

pub fn section_label(label: impl Into<SharedString>) -> Div {
    div()
        .pt(px(22.))
        .pb(px(8.))
        .px(px(4.))
        .text_size(px(12.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(text2())
        .child(label.into())
}

pub fn page_title(label: impl Into<SharedString>) -> Div {
    div()
        .font_family(font_display())
        .text_size(px(30.))
        .font_weight(gpui::FontWeight::BOLD)
        .child(label.into())
}

/// Page body width (the measured page, padding included) below which pages use their compact
/// layout: stacked heroes, one column, fewer table columns. One rule for every page.
pub const COMPACT_PAGE_W: f32 = 600.;

/// True when a page measured `page_w` px wide should use its compact layout. Before the first
/// measurement (0) a page counts as wide.
pub fn compact(page_w: f32) -> bool {
    page_w > 1. && page_w < COMPACT_PAGE_W
}

/// Deeper drop shadow for popovers and sheets, so they lift off the dimmed page.
pub fn raised_shadow() -> Vec<gpui::BoxShadow> {
    vec![
        gpui::BoxShadow { color: hsla(0., 0., 0., 0.50), offset: gpui::point(px(0.), px(14.)), blur_radius: px(36.), spread_radius: px(-6.) },
        gpui::BoxShadow { color: hsla(0., 0., 0., 0.28), offset: gpui::point(px(0.), px(2.)), blur_radius: px(8.), spread_radius: px(0.) },
    ]
}

/// A 1px light line along the top edge of a raised surface (add as the first child).
pub fn edge_highlight() -> Div {
    div().absolute().top_0().left(px(12.)).right(px(12.)).h(px(1.)).bg(hsla(0., 0., 1., 0.16))
}

/// A soft coloured halo behind a playing row or artwork. Painted once, so it costs nothing idle.
pub fn glow(color: Hsla, strength: f32) -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: color.opacity(0.42 * strength),
        offset: gpui::point(px(0.), px(2.)),
        blur_radius: px(20. * strength),
        spread_radius: px(0.),
    }]
}

/// Centred empty state: an icon in a soft disc, a title and a hint on what to do next.
pub fn empty_state(icon_name: &'static str, title: impl Into<SharedString>, hint: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .py(px(44.))
        .px(px(24.))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(52.))
                .rounded_full()
                .bg(hsla(0., 0., 1., 0.06))
                .child(icon(icon_name).size(px(22.)).text_color(text2())),
        )
        .child(div().text_size(px(15.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(text()).child(title.into()))
        .child(div().text_size(px(12.5)).text_color(text3()).text_align(gpui::TextAlign::Center).child(hint.into()))
}

/// Rounded artwork placeholder (a soft gradient square with a music note).
pub fn art_placeholder(size: f32, radius: f32) -> Div {
    art_placeholder_icon(size, radius, "note")
}

pub fn art_placeholder_icon(size: f32, radius: f32, glyph: &'static str) -> Div {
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
        .child(icon(glyph).size(px((size * 0.42).max(10.))).text_color(text3()))
}

/// Remaining time, ticking over together with the elapsed time.
pub fn fmt_remaining(dur: f64, pos: f64) -> String {
    format!("-{}", fmt_time(dur.floor() - pos.max(0.0).floor()))
}

pub fn fmt_time(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Overshooting ease: settles with a small, springy bounce.
pub fn ease_out_back(t: f32) -> f32 {
    let c1 = 1.1_f32;
    let c3 = c1 + 1.;
    let u = t - 1.;
    1. + c3 * u * u * u + c1 * u * u
}

/// 0 → 1 → 0 bump over `secs` since `at` (heart pops, button presses).
pub fn bump(at: Option<std::time::Instant>, secs: f32) -> f32 {
    if reduced_motion() {
        return 0.;
    }
    let Some(at) = at else { return 0. };
    let t = at.elapsed().as_secs_f32() / secs;
    if t >= 1. { 0. } else { (t * std::f32::consts::PI).sin() * (1. - t) }
}

/// Exponential smoothing factor for a frame of `dt` seconds (frame-rate independent).
pub fn ease_k(dt: f32, speed: f32) -> f32 {
    1. - (-dt * glide(speed)).exp()
}

/// ratatui colour -> GPUI colour (the engine's themes and cover tints are ratatui colours).
pub fn tui_color(c: ratatui::style::Color) -> Option<u32> {
    use ratatui::style::Color;
    Some(match c {
        Color::Rgb(r, g, b) => ((r as u32) << 16) | ((g as u32) << 8) | b as u32,
        Color::Indexed(i) => xterm256(i),
        Color::Black => 0x000000,
        Color::Red => 0xcd3131,
        Color::Green => 0x0dbc79,
        Color::Yellow => 0xe5e510,
        Color::Blue => 0x2472c8,
        Color::Magenta => 0xbc3fbc,
        Color::Cyan => 0x11a8cd,
        Color::Gray => 0xe5e5e5,
        Color::DarkGray => 0x666666,
        Color::LightRed => 0xf14c4c,
        Color::LightGreen => 0x23d18b,
        Color::LightYellow => 0xf5f543,
        Color::LightBlue => 0x3b8eea,
        Color::LightMagenta => 0xd670d6,
        Color::LightCyan => 0x29b8db,
        Color::White => 0xffffff,
        Color::Reset => return None,
    })
}

/// Standard xterm 256-colour palette.
pub fn xterm256(i: u8) -> u32 {
    const BASE: [u32; 16] = [
        0x000000, 0x800000, 0x008000, 0x808000, 0x000080, 0x800080, 0x008080, 0xc0c0c0, 0x808080,
        0xff0000, 0x00ff00, 0xffff00, 0x0000ff, 0xff00ff, 0x00ffff, 0xffffff,
    ];
    match i {
        0..=15 => BASE[i as usize],
        16..=231 => {
            let n = i - 16;
            let level = |v: u8| if v == 0 { 0u32 } else { 55 + v as u32 * 40 };
            (level(n / 36) << 16) | (level((n / 6) % 6) << 8) | level(n % 6)
        }
        _ => {
            let v = 8 + (i as u32 - 232) * 10;
            (v << 16) | (v << 8) | v
        }
    }
}

pub fn hex(c: u32) -> Hsla {
    rgb(c).into()
}

thread_local! {
    static SOLE_HOVER: RefCell<Option<SharedString>> = const { RefCell::new(None) };
    static SOLE_HOVER_TICKER: Cell<Option<gpui::EntityId>> = const { Cell::new(None) };
}

/// Registers the root ticker entity so menu hover only redraws the cheap overlay root
/// instead of busting all 4 cached panes via `window.refresh()`.
pub fn set_sole_hover_ticker(id: gpui::EntityId) {
    SOLE_HOVER_TICKER.with(|t| t.set(Some(id)));
}

/// `text` in the UI font, shortened with "…" to fit `width`. GPUI's own `truncate()` only cuts
/// text off when it sits inside a flex row, because it is measured without a width first.
pub fn ellipsize(text: &str, width: f32, size: f32, cx: &gpui::App) -> SharedString {
    let mut wrapper = cx.text_system().line_wrapper(gpui::font(font()), px(size));
    wrapper.truncate_line(SharedString::from(text.to_string()), px(width), "…", &mut Vec::new())
}

/// Forgets the hovered menu item (call when a menu opens).
pub fn clear_sole_hover() {
    SOLE_HOVER.with(|h| *h.borrow_mut() = None);
}

/// Hover highlight that only one item can have at a time. GPUI's own `.hover()` tests
/// bounds inclusively and per element, so two touching items could both light up.
pub fn sole_hover(el: Stateful<Div>, key: impl Into<SharedString>, bg: Hsla, fg: Option<Hsla>) -> Stateful<Div> {
    let key: SharedString = key.into();
    let on = SOLE_HOVER.with(|h| h.borrow().as_ref() == Some(&key));
    el.when(on, |d| d.bg(bg).when_some(fg, |d, c| d.text_color(c))).on_hover(move |hovered, window, cx| {
        let changed = SOLE_HOVER.with(|h| {
            let mut h = h.borrow_mut();
            if *hovered {
                if h.as_ref() != Some(&key) {
                    *h = Some(key.clone());
                    return true;
                }
            } else if h.as_ref() == Some(&key) {
                *h = None;
                return true;
            }
            false
        });
        if changed {
            if let Some(id) = SOLE_HOVER_TICKER.with(|t| t.get()) {
                cx.notify(id);
            } else {
                window.refresh();
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::compact;

    #[test]
    fn compact_only_below_the_threshold() {
        assert!(!compact(0.), "an unmeasured page counts as wide");
        assert!(compact(380.), "a page beside the open side panel at 900px is compact");
        assert!(!compact(668.), "a page at 900px with the panel closed is not compact");
        assert!(!compact(600.));
    }
}
