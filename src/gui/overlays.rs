//! Everything that floats above the window: the command palette, prompts (import, new
//! playlist, logins), the playlist picker, song context menus, the playback options popover,
//! downloads, help and Genius explanations.

use gpui::{
    anchored, deferred, div, hsla, img, prelude::*, Focusable as _, px, AnyElement, Context, Div, MouseButton,
    ObjectFit, Pixels, Point, SharedString, Stateful, Window,
};

use super::{pop_in, style::*, Panel, Player};
use crate::{ButtonAction, InputMode, View};

/// Right-click menu on a song.
pub struct CtxMenu {
    pub pos: Point<Pixels>,
    pub file: String,
    pub epoch: usize,
}

/// Small anchored popovers.
pub struct Popover {
    pub pos: Point<Pixels>,
    pub kind: PopKind,
    pub epoch: usize,
}

pub enum PopKind {
    /// Speed, pitch, A-B loop, sleep timer, lyric timing...
    Playback,
    Remote(Box<crate::Job>),
    /// Right-click on a playlist in the sidebar.
    Playlist(usize),
    /// Right-click on the sidebar's Playlists section, away from a playlist.
    Playlists,
    /// Library sort order.
    Sort,
    /// Toolbar "…": Cinema, Studio, Replay and other full-window experiences.
    More,
    /// Top-bar activity indicator: one progress row per background job.
    Jobs,
}

#[derive(Clone)]
pub enum PaletteAct {
    Engine(ButtonAction),
    Go(View),
    NewPlaylist,
    NewSmartPlaylist,
    FullPlayer,
    Panel(Panel),
    FocusSearch,
}

pub struct PaletteItem {
    pub cat: &'static str,
    pub label: String,
    pub act: PaletteAct,
}

/// Every palette entry: app navigation first, then all of the engine's own actions,
/// fuzzy-filtered by the query.
pub fn palette_items(p: &Player) -> Vec<PaletteItem> {
    let mut all: Vec<PaletteItem> = Vec::new();
    let go = |label: &str, act: PaletteAct| PaletteItem { cat: "GO", label: label.to_string(), act };
    all.push(go("Songs", PaletteAct::Go(View::AllTracks)));
    all.push(go("Loved Songs", PaletteAct::Go(View::Liked)));
    all.push(go("Search…", PaletteAct::FocusSearch));
    all.push(go("Listening Stats", PaletteAct::Engine(ButtonAction::OpenStats)));
    all.push(go("EQ & Visualizer Studio", PaletteAct::Engine(ButtonAction::OpenVisualizer)));
    all.push(go("Cinema Kinetic Lyrics", PaletteAct::Engine(ButtonAction::OpenCinema)));
    all.push(go("Settings", PaletteAct::Engine(ButtonAction::Settings)));
    all.push(go("Now Playing (full screen)", PaletteAct::FullPlayer));
    all.push(go("Lyrics Panel", PaletteAct::Panel(Panel::Lyrics)));
    all.push(go("Playing Next Panel", PaletteAct::Panel(Panel::Queue)));
    all.push(go("Downloads", PaletteAct::Engine(ButtonAction::ToggleDownloads)));
    all.push(go("Go to Current Artist", PaletteAct::Engine(ButtonAction::OpenCurrentArtist)));
    for (i, pl) in p.eng.lib.playlists.iter().enumerate() {
        all.push(PaletteItem { cat: "LIST", label: format!("Playlist: {}", pl.name), act: PaletteAct::Go(View::Playlist(i)) });
    }
    all.push(PaletteItem { cat: "LIB", label: "New Playlist…".into(), act: PaletteAct::NewPlaylist });
    all.push(PaletteItem { cat: "LIB", label: "New Smart Playlist (rules)…".into(), act: PaletteAct::NewSmartPlaylist });
    all.push(PaletteItem { cat: "LIB", label: "Import Music (link, CSV, file or folder)…".into(), act: PaletteAct::Engine(ButtonAction::Import) });
    all.push(PaletteItem { cat: "LIB", label: "Link Spotify Playlist / Album…".into(), act: PaletteAct::Engine(ButtonAction::SpotifyAddUrl) });
    all.push(PaletteItem { cat: "LIB", label: "Prune Cache (free space)".into(), act: PaletteAct::Engine(ButtonAction::PruneCache) });
    all.push(PaletteItem { cat: "PLAY", label: "Like / Unlike Current Song".into(), act: PaletteAct::Engine(ButtonAction::Like) });
    all.push(PaletteItem { cat: "PLAY", label: "Shuffle: toggle".into(), act: PaletteAct::Engine(ButtonAction::Shuffle) });
    all.push(PaletteItem { cat: "PLAY", label: format!("Repeat: cycle (now {})", p.eng.repeat.label()), act: PaletteAct::Engine(ButtonAction::Repeat) });
    all.push(PaletteItem { cat: "PLAY", label: "Speed: faster".into(), act: PaletteAct::Engine(ButtonAction::Speed(true)) });
    all.push(PaletteItem { cat: "PLAY", label: "Speed: slower".into(), act: PaletteAct::Engine(ButtonAction::Speed(false)) });
    all.push(PaletteItem { cat: "PLAY", label: "Pitch: up".into(), act: PaletteAct::Engine(ButtonAction::Pitch(true)) });
    all.push(PaletteItem { cat: "PLAY", label: "Pitch: down".into(), act: PaletteAct::Engine(ButtonAction::Pitch(false)) });
    all.push(PaletteItem { cat: "PLAY", label: "Link speed & pitch: toggle".into(), act: PaletteAct::Engine(ButtonAction::ToggleTuneLink) });
    all.push(PaletteItem { cat: "PLAY", label: "Reset speed & pitch".into(), act: PaletteAct::Engine(ButtonAction::ResetTune) });

    // Sheets the terminal UI doesn't have.
    all.push(PaletteItem { cat: "PLAY", label: "Get Info: current song".into(), act: PaletteAct::Engine(ButtonAction::SongInfo) });
    all.push(PaletteItem { cat: "LIB", label: "Find a Song by Lyric…".into(), act: PaletteAct::Engine(ButtonAction::FindLyric) });

    // App entries are filtered here; the engine's own catalogue (vibes, DSP, QoL, stats,
    // scrobbling, views, themes, effects, EQ) is already filtered by `input_buf`.
    let q = p.eng.input_buf.trim().to_string();
    if !q.is_empty() {
        let mut scored: Vec<(i32, PaletteItem)> = all
            .into_iter()
            .filter_map(|it| crate::qol::fuzzy_score(&format!("{} {}", it.cat, it.label), &q).map(|s| (s, it)))
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0));
        all = scored.into_iter().map(|(_, it)| it).collect();
    }
    for (cat, label, act) in p.eng.palette_entries() {
        let cat: &'static str = match cat.as_ref() {
            "PLAY" => "PLAY",
            "VIBE" => "VIBE",
            "DSP" => "DSP",
            "QOL" => "QOL",
            "STATS" => "STATS",
            "SCROB" => "SCROB",
            "VIEW" => "VIEW",
            "VIZ" => "VIZ",
            "CINE" => "CINE",
            "THEME" => "THEME",
            "FX" => "FX",
            "EQ" => "EQ",
            _ => "MISC",
        };
        all.push(PaletteItem { cat, label: label.to_string(), act: PaletteAct::Engine(act) });
    }
    all
}

fn cat_color(cat: &str) -> gpui::Hsla {
    match cat {
        "GO" | "LIST" => accent_h(),
        "PLAY" | "LIB" => hex(0x64d2ff),
        "VIBE" | "CINE" | "VIZ" => gold(),
        "DSP" | "EQ" => hex(0xff9f0a),
        "STATS" => hex(0x30d158),
        "SCROB" => hex(0xbf5af2),
        "THEME" | "FX" => hex(0xff6482),
        _ => text3(),
    }
}

/// What the New Playlist field asks for on each tab.
pub(super) fn new_playlist_hint(spotify: bool) -> &'static str {
    if spotify { "Playlist link" } else { "Playlist name" }
}

impl Player {
    pub(super) fn run_palette_act(&mut self, act: PaletteAct, cx: &mut Context<Self>) {
        match act {
            PaletteAct::Engine(a) => {
                if matches!(a, ButtonAction::OpenCinema) {
                    self.full_player = false;
                }
                self.eng.trigger_button(a)
            }
            PaletteAct::Go(v) => self.go(v, cx),
            PaletteAct::NewPlaylist => self.new_playlist(None, cx),
            PaletteAct::NewSmartPlaylist => self.open_smart_editor(None, cx),
            PaletteAct::FullPlayer => self.open_full_player(true, cx),
            PaletteAct::Panel(pn) => {
                if self.panel() != pn {
                    self.set_panel(pn, cx)
                }
            }
            PaletteAct::FocusSearch => {
                self.eng.input_mode = InputMode::Search;
            }
        }
        cx.notify();
    }

    /// Opens the right-click menu for a song.
    pub(super) fn open_ctx_menu(&mut self, file: String, pos: Point<Pixels>, cx: &mut Context<Self>) {
        self.popover = None;
        clear_sole_hover();
        // A menu on a song is often followed by Play: get an online one ready meanwhile.
        self.eng.warm_file(&file);
        self.ctx_menu = Some(CtxMenu { pos, file, epoch: self.modal_epoch + self.view_epoch * 7 + 1 });
        self.modal_epoch += 1;
        cx.notify();
    }

    pub(super) fn open_popover(&mut self, kind: PopKind, pos: Point<Pixels>, cx: &mut Context<Self>) {
        self.ctx_menu = None;
        clear_sole_hover();
        if let PopKind::Remote(job) = &kind {
            self.eng.warm_job(job);
        }
        self.modal_epoch += 1;
        self.popover = Some(Popover { pos, kind, epoch: self.modal_epoch });
        cx.notify();
    }

    pub(super) fn render_overlays(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut layer = div().absolute().top_0().left_0().size_full();
        let mut any = false;

        // The marked-songs bar sits first, so every sheet's scrim dims it too.
        if let Some(bar) = self.marks_bar(cx) {
            layer = layer.child(bar);
            any = true;
        }
        if self.eng.show_downloads_menu {
            layer = layer.child(self.render_downloads(cx));
            any = true;
        }
        match &self.eng.input_mode {
            InputMode::CommandPalette => {
                layer = layer.child(self.render_palette(cx));
                any = true;
            }
            InputMode::AddToPlaylist(f) => {
                let f = f.clone();
                layer = layer.child(self.render_playlist_picker(f, window, cx));
                any = true;
            }
            InputMode::SmartPlaylist => {
                layer = layer.child(self.render_smart_sheet(window, cx));
                any = true;
            }
            InputMode::SongInfo(f) => {
                let f = f.clone();
                layer = layer.child(self.render_song_info(&f, cx));
                any = true;
            }
            InputMode::LyricFind => {
                layer = layer.child(self.render_lyric_find(window, cx));
                any = true;
            }
            m if super::is_prompt(m) => {
                layer = layer.child(self.render_prompt(window, cx));
                any = true;
            }
            _ => {}
        }
        if self.eng.import_failure.is_some() {
            layer = layer.child(self.render_import_help(cx));
            any = true;
        }
        if self.eng.show_help {
            layer = layer.child(self.render_help(window, cx));
            any = true;
        }
        if self.eng.genius_popup.is_some() {
            layer = layer.child(self.render_genius(cx));
            any = true;
        }
        if self.mix.is_some() {
            layer = layer.child(self.render_mix(cx));
            any = true;
        }
        if self.cover_ed.is_some() {
            layer = layer.child(self.render_cover_editor(window, cx));
            any = true;
        }
        if self.ctx_menu.is_some() {
            layer = layer.child(self.render_ctx_menu(window, cx));
            any = true;
        }
        if self.popover.is_some() {
            layer = layer.child(self.render_popover(cx));
            any = true;
        }
        if let Some(toast) = self.undo_toast(cx) {
            layer = layer.child(toast);
            any = true;
        }
        if any { layer } else { div() }
    }

    // ----- shared chrome -----------------------------------------------------

    /// Dimmed full-window backdrop; clicking it runs `on_close`.
    pub(super) fn scrim(&self, id: &'static str, cx: &mut Context<Self>, on_close: fn(&mut Player, &mut Context<Player>)) -> Stateful<Div> {
        div()
            .id(id)
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(hsla(0., 0., 0., 0.42))
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                on_close(this, cx);
                window.focus(&this.focus);
                cx.notify();
            }))
    }

    pub(super) fn sheet(width: f32) -> Div {
        div()
            .w(px(width))
            .max_w(gpui::relative(0.92))
            .rounded(px(14.))
            .bg(popover())
            .border_1()
            .border_color(hsla(0., 0., 1., 0.12))
            .shadow_lg()
            .overflow_hidden()
    }

    /// The tallest a `centered` sheet can be in this window; past it the sheet's middle scrolls.
    pub(super) fn sheet_room(window: &Window) -> gpui::Pixels {
        window.viewport_size().height * 0.84
    }

    /// Centers a sheet near the top third of the window and stops clicks from closing it.
    pub(super) fn centered(&self, sheet: impl IntoElement, id: &'static str) -> impl IntoElement {
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            // A share of the height: padding would take it from the width, and push sheets off the
            // bottom of wide windows.
            .child(div().flex_none().h(gpui::relative(0.12)))
            .child(
                div()
                    .id(id)
                    .flex_none()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(sheet),
            )
    }

    // ----- command palette --------------------------------------------------

    fn render_palette(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let items = palette_items(self);
        let n = items.len();
        let sel = self.eng.palette_state.selected().unwrap_or(0).min(n.saturating_sub(1));
        const VISIBLE: usize = 10;
        let start = if sel >= VISIBLE { sel + 1 - VISIBLE } else { 0 };

        let field = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(52.))
            .px(px(18.))
            .border_b_1()
            .border_color(separator())
            .child(icon("command").size(px(16.)).text_color(accent_h()))
            .child(div().flex_1().min_w_0().text_size(px(16.)).child(self.palette_q.clone()))
            .child(div().text_size(px(11.)).text_color(text3()).child(format!("{n} actions")));

        let mut list = div().flex().flex_col().p(px(6.));
        if n == 0 {
            list = list.child(div().px(px(14.)).py(px(18.)).text_color(text2()).child("No matching actions"));
        }
        for (ix, it) in items.into_iter().enumerate().skip(start).take(VISIBLE) {
            let on = ix == sel;
            list = list.child(
                div()
                    .id(("pal", ix))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .h(px(36.))
                    .px(px(12.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(accent_h().opacity(0.22)))
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if this.eng.palette_state.selected() != Some(ix) {
                            this.eng.palette_state.select(Some(ix));
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&this.focus);
                        this.palette_run(ix, cx);
                    }))
                    .child(
                        div()
                            .w(px(46.))
                            .flex_none()
                            .text_size(px(10.))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(cat_color(it.cat))
                            .child(it.cat),
                    )
                    .child(div().flex_1().min_w_0().truncate().text_size(px(13.5)).child(SharedString::from(it.label))),
            );
        }
        let footer = div()
            .flex()
            .gap(px(16.))
            .px(px(18.))
            .py(px(9.))
            .border_t_1()
            .border_color(separator())
            .text_size(px(11.))
            .text_color(text3())
            .child("↑↓  move")
            .child("↵  run")
            .child("esc  close");

        let sheet = Self::sheet(640.).child(field).child(list).child(footer);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(self.scrim("pal-scrim", cx, |p, cx| p.close_modal(cx)))
            .child(self.centered(pop_in(sheet, ("pal-in", self.modal_epoch), 220), "pal-sheet"))
    }

    // ----- prompts ----------------------------------------------------------

    fn render_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let redirect = crate::SPOTIFY_REDIRECT_URI;
        let (glyph, title, hint, ok): (&'static str, &str, String, &str) = match self.eng.input_mode {
            InputMode::Import => (
                "inbox",
                "Import Music",
                "Paste a Spotify, YouTube or SoundCloud link, an exported .csv or .m3u8 playlist, or a file / folder path.".into(),
                "Import",
            ),
            InputMode::SpotifyClientId => (
                "link",
                "Spotify Login",
                format!("Paste your Spotify app's Client ID. Set its Redirect URI to {redirect}."),
                "Log In",
            ),
            InputMode::SpotifyAddUrl => (
                "link",
                "Link a Spotify Playlist",
                "Paste a public playlist / album URL, or a .csv / .json export path.".into(),
                "Link",
            ),
            InputMode::LastFmCreds => (
                "link",
                "Connect Last.fm",
                "Paste your API key and shared secret separated by a space (last.fm/api/account/create).".into(),
                "Connect",
            ),
            InputMode::ListenBrainzToken => (
                "link",
                "Connect ListenBrainz",
                "Paste your User Token from listenbrainz.org/settings.".into(),
                "Connect",
            ),
            InputMode::NewPlaylist if self.new_pl_spotify => (
                "link",
                "New Playlist",
                "Paste a Spotify playlist or album link, or a .csv / .json export. The playlist takes its name.".into(),
                "Import",
            ),
            InputMode::NewPlaylist => ("playlist", "New Playlist", "Give your playlist a name.".into(), "Create"),
            _ => ("note", "", String::new(), "OK"),
        };
        let new_pl = matches!(self.eng.input_mode, InputMode::NewPlaylist);
        let renaming = self.pl_ui.rename.is_some();
        let (glyph, title, hint, ok): (&'static str, &str, String, &str) = if renaming {
            ("playlist", "Rename Playlist", "Give it a new name.".into(), "Rename")
        } else {
            (glyph, title, hint, ok)
        };
        let focused = self.prompt.focus_handle(cx).is_focused(window);
        let field = div()
            .flex()
            .items_center()
            .h(px(36.))
            .px(px(12.))
            .rounded(px(8.))
            .bg(hsla(0., 0., 1., 0.07))
            .border_1()
            .border_color(if focused { accent_h().opacity(0.8) } else { separator() })
            .child(div().flex_1().min_w_0().text_size(px(14.)).child(self.prompt.clone()));
        // The cover sits left of the name; both creation tabs can take one.
        let name_row = if new_pl && !renaming {
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(self.new_cover_tile(cx))
                .child(field.flex_1().min_w_0())
                .into_any_element()
        } else {
            field.into_any_element()
        };
        let cover_error = if new_pl && !renaming { self.new_cover_error() } else { None };
        let prompt = self.prompt.clone();
        let sheet = Self::sheet(500.)
            .p(px(22.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .size(px(38.))
                            .rounded(px(10.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(accent_h().opacity(0.18))
                            .child(icon(glyph).size(px(18.)).text_color(accent_h())),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(div().text_size(px(16.)).font_weight(gpui::FontWeight::BOLD).child(title.to_string()))
                            .child(div().text_size(px(12.)).text_color(text2()).child(SharedString::from(hint))),
                    ),
            )
            .when(new_pl && !renaming, |d| d.child(self.new_playlist_tabs(cx)))
            .child(name_row)
            .when_some(cover_error, |d, e| {
                d.child(div().text_size(px(11.5)).text_color(danger()).child(SharedString::from(format!("Cover: {e}"))))
            })
            .when(new_pl && self.new_pl_spotify && !renaming, |d| d.child(self.spotify_picks(cx)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(soft_button("prompt-cancel", None, "Cancel").on_click(cx.listener(|this, _, window, cx| {
                        this.close_modal(cx);
                        window.focus(&this.focus);
                    })))
                    .child(pill_button("prompt-ok", "check", ok.to_string(), true).h(px(28.)).on_click(cx.listener(
                        move |this, _, window, cx| {
                            let text = prompt.read(cx).text();
                            this.submit_prompt(text, cx);
                            window.focus(&this.focus);
                        },
                    ))),
            );
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(self.scrim("prompt-scrim", cx, |p, cx| p.close_modal(cx)))
            .child(self.centered(pop_in(sheet, ("prompt-in", self.modal_epoch), 240), "prompt-sheet"))
    }

    /// New Playlist opened on its "From Spotify" tab.
    pub(super) fn new_playlist_from_spotify(&mut self, cx: &mut Context<Self>) {
        self.new_playlist(None, cx);
        self.new_pl_spotify = true;
        self.prompt.update(cx, |i, _| i.set_placeholder(new_playlist_hint(true)));
    }

    /// "From Spotify" in the New Playlist sheet: a link or export becomes a playlist named after it.
    pub(super) fn import_spotify_playlist(&mut self, raw: String) {
        let local = crate::downloader::expand_local_path(&raw);
        if raw.contains("open.spotify.com/") || raw.starts_with("spotify:") || local.is_file() {
            // The import creates the playlist when it finishes; the engine attaches the cover then.
            let cover_err = self.hand_over_new_cover();
            self.eng.start_smart_import(raw);
            if let Some(e) = cover_err {
                self.eng.set_notice(format!("Playlist will have no cover: {e}"));
            }
        } else {
            self.eng.set_notice("Paste a Spotify playlist or album link, or a .csv / .json export");
        }
    }

    /// Empty / From Spotify switch at the top of the New Playlist sheet.
    fn new_playlist_tabs(&mut self, cx: &mut Context<Self>) -> Div {
        let tab = |id: &'static str, glyph: &'static str, label: &'static str, spotify: bool, on: bool, cx: &mut Context<Self>| {
            div()
                .id(id)
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .h(px(28.))
                .rounded(px(6.))
                .text_size(px(12.5))
                .cursor_pointer()
                .when(on, |d| d.bg(hsla(0., 0., 1., 0.12)).font_weight(gpui::FontWeight::SEMIBOLD))
                .when(!on, |d| d.text_color(text2()).hover(|s| s.bg(hover())))
                .child(icon(glyph).size(px(13.)).text_color(if on { accent_h() } else { text3() }))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.new_pl_spotify = spotify;
                    this.prompt.update(cx, |i, _| i.set_placeholder(new_playlist_hint(spotify)));
                    window.focus(&this.prompt.focus_handle(cx));
                    cx.notify();
                }))
        };
        let sp = self.new_pl_spotify;
        div()
            .flex()
            .gap(px(3.))
            .p(px(3.))
            .rounded(px(8.))
            .bg(hsla(0., 0., 1., 0.05))
            .child(tab("npl-empty", "plus", "Empty", false, !sp, cx))
            .child(tab("npl-spotify", "link", "From Spotify", true, sp, cx))
    }

    /// The Spotify playlists and albums the app knows about (account or linked), one click each.
    fn spotify_picks(&mut self, cx: &mut Context<Self>) -> Div {
        use crate::spotify::SpotifyCollectionKind as K;
        let cols: Vec<(usize, String, usize, bool)> = self
            .eng
            .spotify_cols
            .iter()
            .enumerate()
            .filter(|(_, c)| matches!(c.kind, K::Playlist { .. } | K::Album { .. } | K::PublicUrl { .. }))
            .map(|(i, c)| (i, c.name.clone(), c.track_count, matches!(c.kind, K::Album { .. })))
            .collect();
        let heading = |t: &'static str| div().pt(px(2.)).text_size(px(11.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(text3()).child(t);
        if cols.is_empty() {
            let logged_in = self.eng.spotify.is_logged_in();
            // A card: what is missing, where to fix it, and the button that goes there.
            return div()
                .flex()
                .items_center()
                .gap(px(12.))
                .p(px(12.))
                .rounded(px(10.))
                .bg(hsla(0., 0., 1., 0.035))
                .border_1()
                .border_color(separator())
                .child(
                    div()
                        .size(px(32.))
                        .flex_none()
                        .rounded(px(8.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(accent_h().opacity(0.14))
                        .child(icon("link").size(px(15.)).text_color(accent_h())),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(div().truncate().text_size(px(13.)).font_weight(gpui::FontWeight::SEMIBOLD).child(if logged_in {
                            "No Spotify playlists loaded yet"
                        } else {
                            "Log in to Spotify first"
                        }))
                        .child(div().text_size(px(12.)).text_color(text2()).child(if logged_in {
                            "Refresh them in Settings → Spotify."
                        } else {
                            "Then your playlists show up here, ready to pick."
                        })),
                )
                .child(soft_button("npl-sp-settings", Some("gear"), "Settings").flex_none().on_click(cx.listener(|this, _, window, cx| {
                    this.close_modal(cx);
                    this.act(ButtonAction::Settings, cx);
                    window.focus(&this.focus);
                })));
        }
        let mut list = div().id("npl-sp-list").flex().flex_col().max_h(px(232.)).overflow_y_scroll();
        for (i, name, n, album) in cols {
            list = list.child(
                div()
                    .id(("npl-sp", i))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(34.))
                    .px(px(10.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .hover(|s| s.bg(hover()))
                    .child(icon(if album { "album" } else { "playlist" }).size(px(14.)).text_color(text2()))
                    .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).child(SharedString::from(name)))
                    .when(n > 0, |d| d.child(div().text_size(px(11.5)).text_color(text3()).child(super::home::count_songs(n))))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.close_modal(cx);
                        this.eng.start_spotify_import_collection(i);
                        window.focus(&this.focus);
                    })),
            );
        }
        div().flex().flex_col().gap(px(4.)).child(heading("YOUR SPOTIFY")).child(list)
    }

    /// Spotify refused a playlist: say why in plain words and offer the ways that work.
    fn render_import_help(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let (url, err) = self.eng.import_failure.clone().unwrap_or_default();
        let private = err.contains("private or doesn't exist");
        let premium = err.to_lowercase().contains("premium");
        let step = |n: &'static str, title: &'static str, body: &'static str| {
            div()
                .flex()
                .gap(px(12.))
                .child(
                    div()
                        .size(px(22.))
                        .flex_none()
                        .rounded_full()
                        .bg(accent_h().opacity(0.2))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.5))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(accent_h())
                        .child(n),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .child(div().text_size(px(13.)).font_weight(gpui::FontWeight::SEMIBOLD).child(title))
                        .child(div().text_size(px(12.)).text_color(text2()).child(body)),
                )
        };
        let (u1, u2) = (url.clone(), url.clone());
        let sheet = Self::sheet(520.)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .p(px(20.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(icon("playlist").size(px(20.)).text_color(accent_h()))
                            .child(div().text_size(px(16.)).font_weight(gpui::FontWeight::BOLD).child(if private {
                                "Spotify won't share this playlist"
                            } else {
                                "Couldn't import from Spotify"
                            })),
                    )
                    .child(div().text_size(px(12.5)).text_color(text2()).child(SharedString::from(if private {
                        format!(
                            "Spotify shows this playlist as \"Page not found\" to anyone but you, so it's private (or deleted).{}",
                            if premium {
                                " Your Spotify login can't read it either: since 2025 Spotify only lets apps use its Web API when the developer account has Premium."
                            } else {
                                ""
                            }
                        )
                    } else {
                        err.clone()
                    })))
                    .child(step("1", "Make it public, then Try Again", "In Spotify: open the playlist, click the three dots, then Make public. Pear Music can then read every song."))
                    .child(step("2", "Or import an Exportify CSV", "Exportify signs in with your Spotify account (it works for private playlists) and saves a .csv. Choose that file here."))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .pt(px(4.))
                            .child(pill_button("imp-retry", "refresh", "Try Again", true).h(px(30.)).on_click(cx.listener(move |this, _, _, cx| {
                                this.eng.import_failure = None;
                                this.eng.start_smart_import(u1.clone());
                                cx.notify();
                            })))
                            .child(soft_button("imp-open", Some("external"), "Open in Spotify").h(px(30.)).on_click(move |_, _, _| {
                                crate::spotify::open_url_in_browser(&u2);
                            }))
                            .child(soft_button("imp-exportify", Some("external"), "Open Exportify").h(px(30.)).on_click(|_, _, _| {
                                crate::spotify::open_url_in_browser("https://exportify.app/");
                            }))
                            .child(soft_button("imp-csv", Some("inbox"), "Choose CSV…").h(px(30.)).on_click(cx.listener(|_this, _, _, cx| {
                                let rx = cx.prompt_for_paths(gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
                                cx.spawn(async move |this, cx| {
                                    if let Ok(Ok(Some(paths))) = rx.await {
                                        if let Some(p) = paths.first() {
                                            let p = p.display().to_string();
                                            let _ = this.update(cx, |this, cx| {
                                                this.eng.import_failure = None;
                                                this.eng.start_smart_import(p);
                                                cx.notify();
                                            });
                                        }
                                    }
                                })
                                .detach();
                            })))
                            .child(soft_button("imp-close", None, "Close").h(px(30.)).on_click(cx.listener(|this, _, _, cx| {
                                this.eng.import_failure = None;
                                cx.notify();
                            }))),
                    ),
            );
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(self.scrim("imp-scrim", cx, |p, cx| {
                p.eng.import_failure = None;
                cx.notify();
            }))
            .child(self.centered(pop_in(sheet, ("imp-in", self.modal_epoch), 260), "imp-sheet"))
    }

    pub(super) fn stats_panel(&self, cx: &mut Context<Self>) -> Div {
        use crate::devstats::*;
        let snap = snapshot();
        let mut panel = Self::sheet(360.).absolute().right(px(16.)).top(px(56.))
            .p(px(14.)).flex().flex_col().gap(px(6.)).text_size(px(12.)).text_color(text2())
            .child(div().flex().justify_between().text_color(text())
                .child(format!("Developer stats · {}s", snap.uptime.as_secs()))
                .child(icon_button("stats-close", "x", 16., text2()).on_click(cx.listener(|this, _, _, cx| {
                    this.show_stats = false;
                    cx.notify();
                }))));
        if let Some(st) = snap.stream {
            let ready = st.ready.iter().filter(|v| **v).count();
            panel = panel.child(div().truncate().text_color(accent_h()).child(st.title))
                .child(format!("{} · {} blocks ready of {}", st.format, ready, st.ready.len()))
                .child(div().h(px(4.)).bg(hover()).child(div().h_full().bg(accent_h())
                    .w(gpui::relative(ready as f32 / st.ready.len().max(1) as f32))))
                .child(format!("{:.1} MiB · {:.0} kbps", st.length as f64 / 1048576., st.bytes_per_sec as f64 / 125.))
                .child(format!("Resolve {} ms · First audio {} ms", st.resolve_ms, st.start_ms))
                .child(st.complete_ms.map_or("Buffering…".into(), |ms| format!("Fully buffered in {ms} ms")));
        }
        panel = panel.child(format!("Network {:.1} MiB · Cache {:.1} MiB",
            get(&NET_BYTES) as f64 / 1048576., get(&CACHE_BYTES) as f64 / 1048576.))
            .child(format!("yt-dlp {} calls · {} URL cache hits", get(&YTDLP_CALLS), get(&RESOLVE_HITS)));
        for job in crate::jobs::snapshot().into_iter().filter(|j| j.kind == crate::jobs::Kind::Download).take(2) {
            let progress = job.frac.map_or(job.stage, |f| format!("{:.0}%", f * 100.));
            panel = panel.child(div().truncate().child(format!("Download {progress} · {}", job.title)));
        }
        for (age, msg) in snap.events.into_iter().take(4) {
            panel = panel.child(div().truncate().text_color(text3()).child(format!("{}s ago  {msg}", age.as_secs())));
        }
        panel
    }

    pub(super) fn pick_tracks(&mut self, jobs: Vec<crate::Job>, files: Vec<String>, cx: &mut Context<Self>) {
        self.pending_jobs = jobs;
        self.pending_files = files;
        if self.eng.lib.playlists.is_empty() {
            self.new_playlist(Some(String::new()), cx);
        } else {
            self.eng.input_mode = InputMode::AddToPlaylist(String::new());
        }
        cx.notify();
    }

    pub(super) fn finish_playlist(&mut self, ix: usize, file: &str) {
        if !file.is_empty() {
            self.eng.add_file_to_playlist(ix, file);
        } else if let Some(pl) = self.eng.lib.playlists.get(ix) {
            let name = pl.name.clone();
            self.eng.save_playlist_tracks(&name, std::mem::take(&mut self.pending_jobs),
                std::mem::take(&mut self.pending_files));
            self.download_selection.clear();
            self.selection_anchor = None;
        }
    }

    // ----- context menu -----------------------------------------------------

    fn menu_item(
        id: impl Into<gpui::ElementId>,
        glyph: &'static str,
        label: impl Into<SharedString>,
        danger_item: bool,
    ) -> Stateful<Div> {
        let c = if danger_item { danger() } else { text() };
        let id: gpui::ElementId = id.into();
        let key = SharedString::from(format!("menu:{id}"));
        let el = div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(28.))
            .px(px(10.))
            .rounded(px(6.))
            .cursor_pointer()
            .text_size(px(13.))
            .text_color(c)
            .child(icon(glyph).size(px(14.)).text_color(if danger_item { danger() } else { text2() }))
            .child(div().flex_1().min_w_0().truncate().child(label.into()));
        sole_hover(el, key, accent_h(), Some(hsla(0., 0., 1., 1.)))
    }

    fn menu_sep() -> Div {
        div().h(px(1.)).mx(px(8.)).my(px(4.)).bg(separator())
    }

    pub(super) fn menu_shell() -> Div {
        div()
            .flex()
            .flex_col()
            .w(px(232.))
            .p(px(5.))
            .rounded(px(10.))
            .bg(popover())
            .border_1()
            .border_color(hsla(0., 0., 1., 0.12))
            .shadow_lg()
    }

    fn float_at(&self, pos: Point<Pixels>, id: &'static str, menu: impl IntoElement) -> impl IntoElement {
        deferred(
            anchored().position(pos).snap_to_window_with_margin(px(8.)).child(
                div()
                    .id(id)
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .child(menu),
            ),
        )
        .with_priority(2)
    }

    pub(super) fn remote_click(&self, job: crate::Job, cx: &mut Context<Self>)
        -> Box<dyn Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App)> {
        Box::new(cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
            cx.stop_propagation();
            if let Some(file) = this.eng.find_saved(&job) {
                this.open_ctx_menu(file, ev.position, cx);
            } else {
                this.open_popover(PopKind::Remote(Box::new(job.clone())), ev.position, cx);
            }
        }))
    }

    fn remote_menu(&self, job: &crate::Job, cx: &mut Context<Self>) -> Div {
        let mut menu = Self::menu_shell()
            .child(div().px(px(10.)).truncate().text_size(px(13.)).child(SharedString::from(job.title.clone())))
            .child(div().px(px(10.)).truncate().text_size(px(12.)).text_color(text2()).child(SharedString::from(job.artist.clone())))
            .child(Self::menu_sep());
        for (id, glyph, label) in [
            ("play", "play", "Play"), ("next", "play-next", "Play Next"),
            ("queue", "queue", "Add to Queue"), ("save", "download", "Download to Songs"),
            ("playlist", "playlist", "Add to Playlist…"), ("love", "heart", "Love"),
            ("artist", "mic-artist", "Go to Artist"), ("album", "album", "Go to Album"),
            ("copy", "copy", "Copy Song & Artist"),
        ] {
            if (id == "album" && job.album.is_empty()) || (id == "artist" && job.artist.is_empty()) { continue; }
            let job = job.clone();
            menu = menu.child(Self::menu_item(id, glyph, label, false).on_click(cx.listener(move |this, _, _, cx| {
                this.popover = None;
                let mut job = job.clone();
                match id {
                    "playlist" => this.pick_tracks(vec![job], vec![], cx),
                    "artist" => this.goto_artist(&job.artist, cx),
                    "album" => this.goto_album(&job.artist, &job.album, cx),
                    "copy" => cx.write_to_clipboard(gpui::ClipboardItem::new_string(job.label())),
                    _ => {
                        job.play = id == "play";
                        job.liked = id == "love";

                        job.enqueue = match id { "next" => Some(true), "queue" => Some(false), _ => None };
                        this.eng.request_track(job);
                    }
                }
                cx.notify();
            })));
        }
        menu
    }

    /// Five stars in the song menu; the current rating clears when clicked again.
    fn rating_row(file: &str, rating: u8, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().items_center().gap(px(3.)).px(px(10.)).py(px(4.)).child(div().w(px(54.)).text_size(px(12.)).text_color(text3()).child("Rating"));
        for k in 1..=5u8 {
            let on = k <= rating;
            let file = file.to_string();
            row = row.child(
                div()
                    .id(("menu-star", usize::from(k)))
                    .cursor_pointer()
                    .child(icon(if on { "star-fill" } else { "star" }).size(px(16.)).text_color(if on { gold() } else { text3() }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ctx_menu = None;
                        this.eng.set_rating(&file, if rating == k { 0 } else { k });
                        cx.notify();
                    })),
            );
        }
        row
    }

    fn render_ctx_menu(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(menu) = self.ctx_menu.as_ref() else { return div().into_any_element() };
        let file = menu.file.clone();
        let pos = menu.pos;
        let epoch = menu.epoch;
        let Some(e) = self.eng.lib.entries.get(&file).cloned() else { return div().into_any_element() };
        let in_playlist = self.own_playlist();
        macro_rules! item {
            ($id:expr, $glyph:expr, $label:expr, $danger:expr, |$this:ident, $f:ident, $cx:ident| $body:block) => {{
                let $f = file.clone();
                Self::menu_item($id, $glyph, $label, $danger).on_click(cx.listener(move |$this, _, _, $cx| {
                    $this.ctx_menu = None;
                    let $f = $f.clone();
                    $body
                    $cx.notify();
                }))
            }};
        }
        let download = crate::Job {
            source: e.stream.clone().unwrap_or_default(),
            duration_sec: e.duration_sec,
            album: e.album.clone(),
            source_id: e.source_id.clone(),
            title: e.title.clone(),
            artist: e.artist.clone(),
            ..Default::default()
        };
        let mut m = Self::menu_shell()
            .child(
                div()
                    .px(px(10.))
                    .pt(px(4.))
                    .pb(px(6.))
                    .child(div().truncate().text_size(px(12.5)).font_weight(gpui::FontWeight::SEMIBOLD).child(SharedString::from(e.title.clone())))
                    .child(div().truncate().text_size(px(11.5)).text_color(text2()).child(SharedString::from(e.artist.clone()))),
            )
            .child(Self::menu_sep())
            .child(item!("m-play", "play", "Play", false, |this, f, cx| {
                this.eng.play_filename(&f, true);
            }))
            .child(item!("m-next", "play-next", "Play Next", false, |this, f, cx| {
                this.eng.enqueue(&f, true);
            }))
            .child(item!("m-queue", "queue", "Add to Queue", false, |this, f, cx| {
                this.eng.enqueue(&f, false);
            }))
            .child(item!("m-radio", "radio", "Song Radio", false, |this, f, cx| {
                this.eng.start_song_radio(&f);
            }))
            .child(Self::menu_sep())
            .child(item!("m-pl", "playlist", "Add to Playlist…", false, |this, f, cx| {
                if this.eng.lib.playlists.is_empty() {
                    this.new_playlist(Some(f), cx);
                } else {
                    this.eng.playlist_pick_state.select(Some(0));
                    this.eng.input_mode = InputMode::AddToPlaylist(f);
                }
            }))
            .child(item!("m-like", if e.liked { "heart-fill" } else { "heart" }, if e.liked { "Remove from Loved" } else { "Love" }, false, |this, f, cx| {
                this.toggle_like_file(&f, cx);
            }))
            .child(Self::rating_row(&file, e.rating, cx))
            .child(item!("m-info", "info", "Get Info…", false, |this, f, _cx| {
                this.eng.input_mode = InputMode::SongInfo(f);
            }));
        if e.stream.is_some() {
            m = m.child(item!("m-download", "download", "Download for Offline Listening", false, |this, _f, cx| {
                this.eng.request_track(download.clone());
            }));
        }
        m = m.child(Self::menu_sep());
        if !e.artist.trim().is_empty() {
            let artist = e.artist.clone();
            m = m.child(item!("m-artist", "mic-artist", "Go to Artist", false, |this, _f, cx| {
                this.goto_artist(&super::browse::split_artists(&artist).into_iter().find(|(_, l)| *l).map(|(a, _)| a).unwrap_or(artist.clone()), cx);
            }));
        }
        if !e.album.trim().is_empty() {
            let (artist, album) = (e.artist.clone(), e.album.clone());
            m = m.child(item!("m-album", "album", "Go to Album", false, |this, _f, cx| {
                this.goto_album(&artist, &album, cx);
            }));
        }
        m = m.child(item!("m-reveal", "note", "Show in Songs", false, |this, f, cx| {
            this.reveal_song(&f, cx);
        }));
        let share = format!("{} — {}", e.title, e.artist);
        m = m.child(item!("m-copy", "copy", "Copy Song & Artist", false, |this, _f, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(share.clone()));
            this.eng.set_notice("Copied to clipboard".to_string());
        }));
        let hidden = self.eng.lib.ui.hidden.contains(&file);
        m = m.child(item!("m-hide", "eye-off", if hidden { "Include in Shuffle" } else { "Hide from Shuffle" }, false, |this, f, cx| {
            let now_hidden = this.eng.edit(|lib| {
                if let Some(i) = lib.ui.hidden.iter().position(|h| *h == f) {
                    lib.ui.hidden.remove(i);
                    false
                } else {
                    lib.ui.hidden.push(f.clone());
                    true
                }
            });
            let cur = this.eng.player.current_file.clone();
            this.eng.rebuild_upcoming(cur.as_deref());
            this.eng.set_notice(if now_hidden { "Won't play in shuffle or autoplay" } else { "Back in shuffle" }.to_string());
        }));
        m = m.child(item!("m-lyr", "refresh", "Refresh Lyrics", false, |this, f, cx| {
            if this.eng.player.current_file.as_deref() == Some(&f) {
                this.eng.resync_lyrics();
            } else {
                this.eng.wider_lyrics(&f);
            }
        }));
        m = m.child(item!("m-import-lrc", "plus", "Import Lyrics…", false, |this, f, cx| {
            this.pick_lyrics(&f, cx);
        }));
        // Written out rather than with `item!`, which has no window to focus the search box with.
        let song = file.clone();
        m = m.child(Self::menu_item("m-lyr-search", "search", "Search Lyrics…", false).on_click(cx.listener(move |this, _, window, cx| {
            this.ctx_menu = None;
            if this.eng.player.current_file.as_deref() == Some(song.as_str()) {
                this.lyrics_search_open = true;
                if this.panel() != Panel::Lyrics {
                    // `set_panel` toggles, so only open it when it's closed.
                    this.set_panel(Panel::Lyrics, cx);
                }
                window.focus(&this.lyrics_q.focus_handle(cx));
                this.notify_pane(super::panes::PaneKind::Panel, cx);
            } else {
                this.eng.set_notice("Play the song first to search its lyrics");
            }
            cx.notify();
        })));
        // Paired phones (Settings → Devices) can each be sent a copy of the song.
        let phones = if e.stream.is_none() { self.eng.lib.paired_devices.clone() } else { Vec::new() };
        let one_phone = phones.len() == 1;
        for (i, d) in phones.into_iter().enumerate() {
            let label = if one_phone { "Send to iPhone".to_string() } else { format!("Send to {}", d.name) };
            let (pid, pname, song) = (d.id, d.name, file.clone());
            m = m.child(Self::menu_item(("m-send", i), "arrow-up-top", label, false).on_click(cx.listener(move |this, _, _, cx| {
                this.ctx_menu = None;
                this.send_to_phone(&pid, &pname, &song);
                cx.notify();
            })));
        }
        if let Some(next) = self.next_in_context(&file).filter(|n| crate::xfade::SUPPORTED && e.stream.is_none() && !n.ends_with(".stream")) {
            let f = file.clone();
            m = m.child(Self::menu_item("m-mix", "wave", "Edit transition to next song", false).on_click(cx.listener(move |this, _, _, cx| {
                this.open_mix(f.clone(), next.clone(), cx);
            })));
        }
        m = m.child(Self::menu_sep());
        if let Some(pl) = in_playlist {
            m = m.child(item!("m-rmpl", "minus", "Remove from Playlist", false, |this, f, cx| {
                this.remove_from_playlist_undoable(pl, std::slice::from_ref(&f), cx);
            }));
        }
        m = m.child(item!("m-del", "trash", "Delete from Library", true, |this, f, cx| {
            this.eng.delete_track_by_filename(&f);
        }));
        // Long menus scroll once they run out of window below the click.
        let room = (f32::from(window.viewport_size().height) - f32::from(pos.y) - 16.).max(160.);
        let body = div().id("ctx-scroll").max_h(px(room)).overflow_y_scroll().child(m);
        self.float_at(pos, "ctx", pop_in(body, ("ctx-in", epoch), 160)).into_any_element()
    }

    // ----- popovers ---------------------------------------------------------

    fn render_popover(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(pop) = self.popover.as_ref() else { return div().into_any_element() };
        let pos = pop.pos;
        let epoch = pop.epoch;
        let body: AnyElement = match pop.kind {
            PopKind::Remote(ref job) => self.remote_menu(job, cx).into_any_element(),
            PopKind::Playback => self.playback_options(cx).into_any_element(),
            PopKind::Playlist(i) => self.playlist_menu(i, cx).into_any_element(),
            PopKind::Playlists => self.playlists_menu(cx).into_any_element(),
            PopKind::Sort => self.sort_menu(cx).into_any_element(),
            PopKind::More => self.more_menu(cx).into_any_element(),
            PopKind::Jobs => self.jobs_panel().into_any_element(),
        };
        self.float_at(pos, "popover", pop_in(div().child(body), ("pop-in", epoch), 180)).into_any_element()
    }

    fn more_menu(&mut self, cx: &mut Context<Self>) -> Div {
        let row = |id: &'static str, glyph: &'static str, label: &'static str, hint: &'static str| {
            Self::menu_item(id, glyph, label, false).child(div().flex_1()).child(div().text_size(px(11.)).text_color(text2()).child(hint))
        };
        let playing = self.eng.player.current_file.is_some();
        Self::menu_shell()
            .w(px(250.))
            .child(div().px(px(10.)).pt(px(4.)).pb(px(6.)).text_size(px(11.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(text3()).child("TOOLS & APP"))
            .child(row("more-cinema", "film", "Cinema", "Ctrl ⇧ C").on_click(cx.listener(|this, _, _, cx| {
                this.popover = None;
                this.act(ButtonAction::OpenCinema, cx);
            })))
            .child(row("more-full", "expand", "Full Player", "Ctrl ⇧ F").when(!playing, |d| d.opacity(0.45)).on_click(cx.listener(|this, _, _, cx| {
                this.popover = None;
                this.open_full_player(true, cx);
            })))
            .child(row("more-studio", "wave", "EQ & Visualizer", "Ctrl E").on_click(cx.listener(|this, _, _, cx| {
                this.popover = None;
                this.act(ButtonAction::OpenVisualizer, cx);
            })))
            .child(row("more-stats", "chart", "Replay & Stats", "Ctrl I").on_click(cx.listener(|this, _, _, cx| {
                this.popover = None;
                this.act(ButtonAction::OpenStats, cx);
            })))
            .child(Self::menu_sep())
            .child(row("more-dups", "copy", "Find Duplicates", "").on_click(cx.listener(|this, _, _, cx| {
                this.popover = None;
                this.open_page(super::browse::Page::Duplicates, cx);
            })))
            .child(row("more-queue", "queue", "Queue", "").on_click(cx.listener(|this, _, _, cx| {
                this.popover = None;
                this.set_panel(super::Panel::Queue, cx);
            })))
            .child(row("more-import", "inbox", "Import Music…", "").on_click(cx.listener(|this, _, _, cx| {
                this.popover = None;
                this.act(ButtonAction::Import, cx);
            })))
            .child(row("more-settings", "gear", "Settings", "").on_click(cx.listener(|this, _, _, cx| {
                this.popover = None;
                this.act(ButtonAction::Settings, cx);
            })))
    }

    fn sort_menu(&mut self, cx: &mut Context<Self>) -> Div {
        use crate::qol::SortOrder;
        let cur = self.eng.lib.sort_order;
        let mut m = Self::menu_shell().w(px(190.));
        for (i, o) in [
            SortOrder::LikedFirst,
            SortOrder::Recent,
            SortOrder::Title,
            SortOrder::Artist,
            SortOrder::Duration,
            SortOrder::MostPlayed,
            SortOrder::Rating,
        ]
        .into_iter()
        .enumerate()
        {
            let key = SharedString::from(format!("menu:sort{i}"));
            let row = div()
                .id(("sort", i))
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(28.))
                .px(px(10.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(text())
                .child(div().w(px(14.)).flex_none().flex().justify_center().when(o == cur, |d| {
                    d.child(icon("check").size(px(14.)).text_color(accent_h()))
                }))
                .child(div().flex_1().min_w_0().truncate().child(o.label()));
            m = m.child(sole_hover(row, key, accent_h(), Some(hsla(0., 0., 1., 1.))).on_click(cx.listener(move |this, _, _, cx| {
                this.popover = None;
                this.eng.edit(|lib| lib.sort_order = o);
                this.eng.rebuild_track_list();
                cx.notify();
            })));
        }
        m
    }

    /// "New Playlist…" / "Import from Spotify…", shared by both sidebar menus.
    fn new_playlist_items(menu: Div, cx: &mut Context<Self>) -> Div {
        menu.child(Self::menu_item("plm-new", "plus", "New Playlist…", false).on_click(cx.listener(|this, _, _, cx| {
            this.popover = None;
            this.new_playlist(None, cx);
        })))
        .child(Self::menu_item("plm-spotify", "link", "Import from Spotify…", false).on_click(cx.listener(|this, _, _, cx| {
            this.popover = None;
            this.new_playlist_from_spotify(cx);
        })))
    }

    fn playlists_menu(&mut self, cx: &mut Context<Self>) -> Div {
        Self::new_playlist_items(Self::menu_shell(), cx)
    }

    fn playlist_menu(&mut self, idx: usize, cx: &mut Context<Self>) -> Div {
        let is_smart = self.eng.lib.playlists.get(idx).is_some_and(|p| p.smart.is_some());
        let (name, has_cover) = self.eng.lib.playlists.get(idx).map(|p| (p.name.clone(), p.cover.is_some())).unwrap_or_default();
        let mut m = Self::menu_shell()
            .child(div().px(px(10.)).pt(px(4.)).pb(px(6.)).truncate().text_size(px(12.5)).font_weight(gpui::FontWeight::SEMIBOLD).child(SharedString::from(name)))
            .child(Self::menu_sep())
            .child(Self::menu_item("plm-saved", "playlist", "Show Saved Tracks", false).on_click(cx.listener(move |this, _, _, cx| {
                this.popover = None;
                this.go(View::Playlist(idx), cx);
            })))
            .child(Self::menu_item("plm-play", "play", "Play", false).on_click(cx.listener(move |this, _, _, cx| {
                this.popover = None;
                this.go(View::Playlist(idx), cx);
                this.play_all(false, cx);
            })))
            .child(Self::menu_item("plm-shuffle", "shuffle", "Shuffle", false).on_click(cx.listener(move |this, _, _, cx| {
                this.popover = None;
                this.go(View::Playlist(idx), cx);
                this.play_all(true, cx);
            })))
            .child(Self::menu_sep())
            .child(Self::menu_item("plm-rename", "pencil", "Rename…", false).on_click(cx.listener(move |this, _, _, cx| {
                this.popover = None;
                this.start_rename(idx, cx);
            })))
            .child(Self::menu_item("plm-dup", "copy", "Duplicate", false).on_click(cx.listener(move |this, _, _, cx| {
                this.popover = None;
                this.duplicate_playlist(idx);
                cx.notify();
            })))
            .child(Self::menu_item("plm-cover", "palette", "Change Cover…", false).on_click(cx.listener(move |this, _, _, cx| {
                this.popover = None;
                this.open_cover_editor(idx, cx);
            })));
        if has_cover {
            m = m.child(Self::menu_item("plm-cover-rm", "x", "Remove Cover", false).on_click(cx.listener(move |this, _, _, cx| {
                this.popover = None;
                this.remove_playlist_cover(idx);
                cx.notify();
            })));
        }
        m = m
            .child(Self::menu_item("plm-export", "download", "Export as M3U8", false).on_click(cx.listener(move |this, _, _, cx| {
                this.popover = None;
                this.export_playlist(idx);
                cx.notify();
            })))
            .child(Self::menu_sep())
            .when(is_smart, |m| {
                m.child(Self::menu_item("plm-rules", "sliders", "Edit Rules…", false).on_click(cx.listener(move |this, _, _, cx| {
                    this.popover = None;
                    this.open_smart_editor(Some(idx), cx);
                })))
            })
            .child(Self::menu_item("plm-del", "trash", "Delete Playlist", true).on_click(cx.listener(move |this, _, _, cx| {
                this.popover = None;
                this.delete_playlist_undoable(idx, cx);
                cx.notify();
            })))
            .child(Self::menu_sep());
        m.map(|m| Self::new_playlist_items(m, cx))
    }

    /// Speed / pitch / loop / sleep / lyric timing in one popover off the player bar.
    fn playback_options(&mut self, cx: &mut Context<Self>) -> Div {
        let tune = self.eng.lib.tune;
        let ab = self.eng.ab_loop.badge();
        let sleep = self.eng.sleep_timer.badge();
        let offset = self.eng.current_track_entry().map(|e| e.lrc_offset_ms).unwrap_or(0);
        let muted = self.eng.muted_volume.is_some();
        let s51 = self.eng.lib.surround_51;

        let stepper = |id: &'static str, label: &'static str, value: String, dec: ButtonAction, inc: ButtonAction, cx: &mut Context<Self>| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(32.))
                .child(div().w(px(64.)).text_size(px(12.5)).text_color(text2()).child(label))
                .child(
                    icon_button((id, 0usize), "minus", 12., text())
                        .on_click(cx.listener(move |this, _, _, cx| this.act(dec, cx))),
                )
                .child(div().flex_1().text_center().text_size(px(13.)).font_weight(gpui::FontWeight::SEMIBOLD).child(SharedString::from(value)))
                .child(
                    icon_button((id, 1usize), "plus", 12., text())
                        .on_click(cx.listener(move |this, _, _, cx| this.act(inc, cx))),
                )
        };

        let row = |id: &'static str, glyph: &'static str, label: String, on: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(10.))
                .h(px(32.))
                .px(px(8.))
                .rounded(px(7.))
                .cursor_pointer()
                .hover(|s| s.bg(hover()))
                .child(icon(glyph).size(px(14.)).text_color(if on { accent_h() } else { text2() }))
                .child(div().flex_1().text_size(px(13.)).child(SharedString::from(label)))
                .when(on, |d| d.child(div().size(px(7.)).rounded_full().bg(accent_h())))
        };

        let sleep_chips = div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .px(px(8.))
            .pb(px(6.))
            .child(chip("sl-off", "Off", sleep.is_none()).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::SetSleepMinutes(0), cx))))
            .child(chip("sl-15", "15 min", false).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::SetSleepMinutes(15), cx))))
            .child(chip("sl-30", "30 min", false).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::SetSleepMinutes(30), cx))))
            .child(chip("sl-60", "1 hour", false).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::SetSleepMinutes(60), cx))))
            .child(chip("sl-end", "End of song", false).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::SetSleepEndOfTrack, cx))));

        let nudge = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(32.))
            .child(div().w(px(64.)).text_size(px(12.5)).text_color(text2()).child("Lyrics"))
            .child(icon_button("nudge-", "minus", 12., text()).on_click(cx.listener(|this, _, _, cx| {
                this.eng.adjust_lrc_offset(Some(-50));
                cx.notify();
            })))
            .child(div().flex_1().text_center().text_size(px(13.)).font_weight(gpui::FontWeight::SEMIBOLD).child(if offset == 0 { "in sync".to_string() } else { format!("{offset:+} ms") }))
            .child(icon_button("nudge+", "plus", 12., text()).on_click(cx.listener(|this, _, _, cx| {
                this.eng.adjust_lrc_offset(Some(50));
                cx.notify();
            })));

        Self::menu_shell()
            .w(px(300.))
            .p(px(10.))
            .gap(px(2.))
            .child(div().px(px(4.)).pb(px(4.)).text_size(px(13.)).font_weight(gpui::FontWeight::BOLD).child("Playback"))
            .child(stepper("spd", "Speed", tune.speed_label(), ButtonAction::Speed(false), ButtonAction::Speed(true), cx))
            .child(stepper("pit", "Pitch", tune.pitch_label(), ButtonAction::Pitch(false), ButtonAction::Pitch(true), cx))
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .py(px(4.))
                    .child(chip("tune-link", if tune.linked { "Linked (vinyl)" } else { "Independent" }, tune.linked).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleTuneLink, cx))))
                    .child(chip("tune-reset", "Reset", false).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ResetTune, cx)))),
            )
            .child(Self::menu_sep())
            .child(nudge)
            .child(row("resync", "refresh", "Re-sync lyrics".into(), false).on_click(cx.listener(|this, _, _, cx| {
                this.eng.resync_lyrics();
                cx.notify();
            })))
            .child(Self::menu_sep())
            .child(
                row("ab", "loop", match &ab { Some(b) => format!("A-B loop · {b}"), None => "A-B loop: set A".into() }, ab.is_some())
                    .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::StepAbLoop, cx))),
            )
            .when(ab.is_some(), |d| {
                d.child(row("ab-clear", "x", "Clear A-B loop".into(), false).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ClearAbLoop, cx))))
            })
            .child(row("sleep", "moon", match &sleep { Some(b) => format!("Sleep timer · {b}"), None => "Sleep timer".into() }, sleep.is_some()))
            .child(sleep_chips)
            .child(Self::menu_sep())
            .child(row("mute", if muted { "mute" } else { "volume" }, if muted { "Unmute".into() } else { "Mute".into() }, muted).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleMute, cx))))
            .child(row("s51", "sparkles", "AI Surround".into(), s51).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleSurround51, cx))))
    }

    // ----- downloads ----------------------------------------------------------

    fn render_downloads(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        self.index.refresh(&self.eng);
        let mut recent_pairs: Vec<(u64, &str)> = self
            .eng
            .lib
            .entries
            .keys()
            .map(|f| (self.index.added.get(f).copied().unwrap_or(0), f.as_str()))
            .collect();
        recent_pairs.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
        let recent: Vec<(String, String, String, u64)> = recent_pairs
            .into_iter()
            .take(12)
            .filter_map(|(_, f)| {
                let e = self.eng.lib.entries.get(f).filter(|e| e.downloaded)?;
                Some((e.filename.clone(), e.title.clone(), e.artist.clone(), e.size_bytes))
            })
            .collect();
        let mut pending: Vec<(String, bool)> = Vec::new();
        if let Some(j) = &self.eng.active_job {
            pending.push((j.label(), true));
        }
        pending.extend(self.eng.jobs.iter().take(5).map(|j| (j.label(), false)));
        let more = self.eng.jobs.len().saturating_sub(5);
        let t = if pending.is_empty() { 0. } else { self.elapsed() };

        let mut body = div().flex().flex_col().p(px(6.));
        if !pending.is_empty() {
            body = body.child(div().px(px(10.)).pt(px(6.)).pb(px(4.)).text_size(px(11.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(text2()).child("In Progress"));
            for (i, (label, active)) in pending.into_iter().enumerate() {
                body = body.child(
                    div()
                        .id(("dlp", i))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .h(px(34.))
                        .px(px(10.))
                        .child(if active {
                            div().size(px(8.)).rounded_full().bg(accent_h()).opacity(0.4 + 0.6 * ((t * 4.).sin() * 0.5 + 0.5))
                        } else {
                            div().size(px(8.)).rounded_full().bg(text3())
                        })
                        .child(div().flex_1().truncate().text_size(px(12.5)).text_color(if active { text() } else { text2() }).child(SharedString::from(label))),
                );
            }
            if more > 0 {
                body = body.child(div().px(px(28.)).pb(px(4.)).text_size(px(11.5)).text_color(text3()).child(format!("and {more} more")));
            }
            body = body.child(Self::menu_sep());
        }
        body = body.child(div().px(px(10.)).pt(px(6.)).pb(px(4.)).text_size(px(11.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(text2()).child("Recently Downloaded"));
        if recent.is_empty() {
            body = body.child(div().px(px(10.)).py(px(10.)).text_color(text3()).child("No downloads yet"));
        }
        for (i, (file, title, artist, size)) in recent.into_iter().enumerate() {
            let f_play = file.clone();
            let f_del = file.clone();
            let thumb = self.thumbs.get(&self.eng, &file);
            let group = SharedString::from(format!("dl{i}"));
            body = body.child(
                div()
                    .id(("dlr", i))
                    .group(group.clone())
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(44.))
                    .px(px(8.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(hover()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.eng.play_filename(&f_play, true);
                        cx.notify();
                    }))
                    .child(match thumb {
                        Some(p) => img(p).size(px(32.)).rounded(px(4.)).object_fit(ObjectFit::Cover).into_any_element(),
                        None => art_placeholder(32., 4.).into_any_element(),
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().text_size(px(12.5)).child(SharedString::from(title)))
                            .child(div().truncate().text_size(px(11.5)).text_color(text2()).child(SharedString::from(artist))),
                    )
                    .child(div().text_size(px(11.)).text_color(text3()).child(crate::cache::fmt_mb(size)))
                    .child(
                        div()
                            .id(("dld", i))
                            .rounded_full()
                            .p(px(5.))
                            .opacity(0.)
                            .group_hover(group, |s| s.opacity(1.))
                            .hover(|s| s.bg(danger().opacity(0.2)))
                            .child(icon("trash").size(px(13.)).text_color(danger()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.eng.delete_track_by_filename(&f_del);
                                cx.notify();
                            })),
                    ),
            );
        }
        let panel = Self::sheet(380.)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(16.))
                    .pt(px(14.))
                    .pb(px(4.))
                    .child(div().text_size(px(15.)).font_weight(gpui::FontWeight::BOLD).child("Downloads"))
                    .child(icon_button("dl-close", "x", 12., text2()).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleDownloads, cx)))),
            )
            .child(div().id("dl-scroll").max_h(px(460.)).overflow_y_scroll().child(body));
        div()
            .absolute()
            .top(px(72.))
            .right(px(16.))
            .child(
                div()
                    .id("dl-pop")
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(pop_in(panel, ("dl-in", self.modal_epoch), 200)),
            )
    }

    // ----- help ---------------------------------------------------------------

    fn render_help(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(target_os = "macos")]
        let m = "⌘";
        #[cfg(not(target_os = "macos"))]
        let m = "Ctrl+";
        let groups: [(&str, Vec<(String, &str)>); 6] = [
            (
                "Playback",
                vec![
                    ("Space".into(), "Play / pause"),
                    (format!("{m}← / {m}→"), "Previous / next song"),
                    ("← / →".into(), "Seek 5 s (Shift: 15 s)"),
                    (format!("{m}↑ / {m}↓"), "Volume"),
                    ("M".into(), "Mute"),
                    ("Z / R".into(), "Shuffle / repeat"),
                    ("G / Shift+G".into(), "A-B loop step / clear"),
                    ("T".into(), "Sleep timer"),
                ],
            ),
            (
                "Library",
                vec![
                    (format!("{m}F"), "Search"),
                    ("/".into(), "Filter the song list"),
                    ("↑ / ↓  ↵".into(), "Select / play"),
                    ("W / Q".into(), "Play next / add to queue"),
                    ("Delete".into(), "Delete (or remove from playlist)"),
                    ("O".into(), "Cycle sort order"),
                    ("J".into(), "Jump to the playing song"),
                    (format!("{m}N / {m}O"), "New playlist / import"),
                ],
            ),
            (
                "Views",
                vec![
                    (format!("{m}K"), "Command palette (everything)"),
                    (format!("{m}L / {m}U"), "Lyrics / Playing Next"),
                    (format!("{m}Shift+F"), "Full-screen Now Playing"),
                    (format!("{m}I"), "Listening stats"),
                    (format!("{m}E"), "EQ & visualizer studio"),
                    (format!("{m}Shift+C"), "Cinema kinetic lyrics"),
                    (format!("{m}J"), "Downloads"),
                    (format!("{m},"), "Settings"),
                ],
            ),
            (
                "Lyrics & more",
                vec![
                    ("L".into(), "Love the playing song"),
                    ("A".into(), "Go to artist"),
                    ("[ / ] / \\".into(), "Nudge lyric timing / reset"),
                    ("S".into(), "Re-sync lyrics"),
                    ("?".into(), "Explain the current line (Genius)"),
                    ("Esc / Backspace".into(), "Close / go back"),
                ],
            ),
            (
                "Cinema",
                vec![
                    ("1 – 9 / 0".into(), "Pick a scene / let the director choose"),
                    ("N / P".into(), "Next / previous scene"),
                    ("V".into(), "Next lyric style"),
                    ("B".into(), "Next look"),
                    ("X".into(), "Widescreen bars"),
                    ("C".into(), "Cinema settings"),
                    ("H".into(), "Keep the controls up"),
                    ("F".into(), "Full screen"),
                ],
            ),
            (
                "Mouse",
                vec![
                    ("Right-click".into(), "Song Radio, Get Info, rating and more"),
                    (format!("{m}click"), "Select several songs"),
                    ("Shift+click".into(), "Select a range"),
                    ("Drag".into(), "Reorder a playlist or the queue"),
                    ("Drop a picture".into(), "Set a playlist's cover"),
                ],
            ),
        ];
        let mut cols = [div().flex().flex_col().flex_1().min_w_0().gap(px(18.)), div().flex().flex_col().flex_1().min_w_0().gap(px(18.))];
        for (gi, (title, rows)) in groups.into_iter().enumerate() {
            let mut col = div().flex().flex_col().gap(px(3.)).child(
                div().pb(px(4.)).text_size(px(12.)).font_weight(gpui::FontWeight::BOLD).text_color(accent_h()).child(title),
            );
            for (k, d) in rows {
                col = col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .h(px(24.))
                        .child(
                            div().w(px(120.)).flex_none().flex().child(
                                div()
                                    .px(px(6.))
                                    .py(px(1.))
                                    .rounded(px(5.))
                                    .bg(hsla(0., 0., 1., 0.08))
                                    .border_1()
                                    .border_color(separator())
                                    .text_size(px(11.))
                                    .font_family(font_mono())
                                    .text_color(text())
                                    .child(SharedString::from(k)),
                            ),
                        )
                        .child(div().flex_1().min_w_0().truncate().text_size(px(12.5)).text_color(text2()).child(d)),
                );
            }
            let c = std::mem::replace(&mut cols[gi % 2], div());
            cols[gi % 2] = c.child(col);
        }
        let [left, right] = cols;
        // Short windows scroll the grid, so the sheet's bottom rows stay reachable.
        let room = (f32::from(window.viewport_size().height) * 0.84 - 60.).min(520.);
        let grid = div()
            .id("help-scroll")
            .max_h(px(room))
            .overflow_y_scroll()
            .flex()
            .gap(px(28.))
            .px(px(22.))
            .pt(px(6.))
            .pb(px(22.))
            .child(left)
            .child(right);
        let sheet = Self::sheet(780.)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(22.))
                    .pt(px(18.))
                    .pb(px(8.))
                    .child(div().text_size(px(17.)).font_weight(gpui::FontWeight::BOLD).child("Keyboard Shortcuts"))
                    .child(icon_button("help-close", "x", 13., text2()).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleHelp, cx)))),
            )
            .child(grid);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(self.scrim("help-scrim", cx, |p, _| p.eng.show_help = false))
            .child(self.centered(pop_in(sheet, ("help-in", self.modal_epoch), 240), "help-sheet"))
    }

    // ----- Genius -------------------------------------------------------------

    fn render_genius(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let pop = self.eng.genius_popup.clone().expect("checked by caller");
        let t = if pop.loading { self.elapsed() } else { 0. };
        let mut body = div().flex().flex_col().gap(px(12.)).p(px(22.)).pt(px(6.));
        body = body.child(
            div()
                .pl(px(12.))
                .border_l_2()
                .border_color(gold())
                .font_family(font_display())
                .text_size(px(17.))
                .font_weight(gpui::FontWeight::BOLD)
                .child(SharedString::from(format!("“{}”", pop.lyric_line))),
        );
        if pop.loading {
            body = body.child(
                div().flex().gap(px(6.)).py(px(10.)).children((0..3).map(|i| {
                    let a = ((t * 5. - i as f32 * 0.7).sin() * 0.5 + 0.5) * 0.8 + 0.2;
                    div().size(px(7.)).rounded_full().bg(gold()).opacity(a)
                })),
            );
        } else {
            if !pop.fragment.is_empty() && pop.fragment != pop.lyric_line {
                body = body.child(div().text_size(px(12.5)).text_color(gold()).child(SharedString::from(pop.fragment.replace('\n', " / "))));
            }
            for para in pop.explanation.lines().filter(|l| !l.trim().is_empty()) {
                body = body.child(div().text_size(px(13.5)).line_height(px(20.)).text_color(hsla(0., 0., 1., 0.85)).child(SharedString::from(para.to_string())));
            }
            if !pop.url.is_empty() {
                let url = pop.url.clone();
                body = body.child(
                    div().pt(px(4.)).child(soft_button("genius-open", Some("external"), "Open on Genius").on_click(move |_, _, _| {
                        crate::spotify::open_url_in_browser(&url);
                    })),
                );
            }
        }
        let sheet = Self::sheet(560.)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(22.))
                    .pt(px(16.))
                    .pb(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .flex_1()
                            .min_w_0()
                            .child(icon("mic").size(px(15.)).text_color(gold()))
                            .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(text2()).child(SharedString::from(format!("Genius · {}", pop.song_title)))),
                    )
                    .child(icon_button("genius-close", "x", 13., text2()).on_click(cx.listener(|this, _, _, cx| {
                        this.eng.genius_popup = None;
                        cx.notify();
                    }))),
            )
            .child(div().id("genius-scroll").max_h(px(440.)).overflow_y_scroll().child(body));
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(self.scrim("genius-scrim", cx, |p, _| p.eng.genius_popup = None))
            .child(self.centered(pop_in(sheet, ("genius-in", self.modal_epoch), 240), "genius-sheet"))
    }

}
