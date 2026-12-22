//! Playlist pieces shared by the sidebar, the playlist page and the menus: the playlist tile
//! (custom cover, song-art mosaic or a tinted tile), the Add to Playlist picker, the cover picked
//! in the New Playlist sheet, the undo toast, the bar for songs marked with Ctrl / Shift click,
//! drag to reorder inside a playlist, and M3U8 files in and out.

use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use gpui::{
    div, hsla, img, prelude::*, px, AnyElement, Context, Div, ExternalPaths, MouseButton, ObjectFit, Render, SharedString, Window,
};

use super::{pop_in, style::*, Player};
use crate::cache::{Library, Playlist};
use crate::plcover::{self, PlaylistCover};
use crate::{InputMode, View};

/// Most rows of playlists the picker shows at once; the rest scroll with the selection.
const PICK_VISIBLE: usize = 7;
/// Above this many playlists the picker shows its filter field.
const PICK_FILTER_AT: usize = 8;
/// How long an undo stays on screen.
const UNDO_SECS: u64 = 6;

/// A cover being made for the playlist the New Playlist sheet creates.
pub struct NewCover {
    pub animated: bool,
    /// Bumped per pick, so a render that finishes after another pick is thrown away.
    pub seq: u64,
    /// `None` while ffmpeg works.
    pub result: Option<Result<PlaylistCover, String>>,
}

/// An action Undo can take back.
pub enum Undo {
    /// Songs taken out of a playlist, with their original positions (ascending).
    Removed { name: String, items: Vec<(usize, String)> },
    /// A deleted playlist. Its cover files stay on disk until the undo window closes.
    Deleted { pl: Playlist, pos: usize },
}

/// State the playlist UI keeps beside the engine's own.
#[derive(Default)]
pub struct PlUi {
    /// Filter text of the Add to Playlist picker.
    pub pick_text: String,
    /// First playlist row the picker shows (an index into the filtered rows).
    pub pick_top: usize,
    /// How many rows fit in the window.
    pub pick_fit: usize,
    pub new_cover: Option<NewCover>,
    pub cover_seq: u64,
    /// Playlist being renamed: the New Playlist sheet renames it instead of creating one.
    pub rename: Option<usize>,
    /// The last undoable action, with the id its timer checks.
    pub undo: Option<(u64, Undo)>,
    pub undo_seq: u64,
    /// Songs marked with Ctrl / Cmd click, by file name so re-sorting keeps them.
    pub marked: Vec<String>,
    /// The row a Shift-click extends from.
    pub mark_anchor: Option<usize>,
    /// The view the marks were made in; they clear when the view changes.
    pub marks_epoch: usize,
}

/// A song row being dragged inside a playlist: its position in the playlist.
#[derive(Clone)]
pub(super) struct PlaylistDrag {
    pub from: usize,
    pub title: SharedString,
    pub artist: SharedString,
}

impl Render for PlaylistDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .w(px(300.))
            .h(px(46.))
            .px(px(12.))
            .rounded(px(9.))
            .bg(popover())
            .border_1()
            .border_color(accent_h().opacity(0.6))
            .shadow_lg()
            .font_family(font())
            .text_color(text())
            .opacity(0.94)
            .child(icon("grip").size(px(14.)).text_color(text2()))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().truncate().text_size(px(13.)).font_weight(gpui::FontWeight::MEDIUM).child(self.title.clone()))
                    .child(div().truncate().text_size(px(11.5)).text_color(text2()).child(self.artist.clone())),
            )
    }
}

// ----- pure helpers ----------------------------------------------------------

/// Two hues from a playlist's name, so each playlist keeps its own colours.
pub fn tint(name: &str) -> (f32, f32) {
    let mut h: u32 = 2_166_136_261;
    for b in name.to_lowercase().bytes() {
        h = (h ^ b as u32).wrapping_mul(16_777_619);
    }
    let a = (h % 360) as f32 / 360.;
    (a, (a + 0.09) % 1.)
}

/// A name that no other playlist has, by adding " 2", " 3"… to `base`.
pub fn unique_name(lib: &Library, base: &str) -> String {
    let taken = |n: &str| lib.playlists.iter().any(|p| p.name.eq_ignore_ascii_case(n));
    if !taken(base) {
        return base.to_string();
    }
    (2..).map(|k| format!("{base} {k}")).find(|n| !taken(n)).unwrap_or_else(|| base.to_string())
}

/// A playlist name made safe for a file name on every system.
pub fn safe_file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c })
        .collect();
    let clean = clean.trim().trim_matches('.').to_string();
    if clean.is_empty() { "Playlist".to_string() } else { clean }
}

/// The M3U8 text for a playlist: one `#EXTINF` line and one path per song. `songs` holds
/// (path, seconds, "Artist - Title") for each song that has a file.
pub fn m3u_text(songs: &[(String, u64, String)]) -> String {
    let mut out = String::from("#EXTM3U\n");
    for (path, secs, label) in songs {
        out.push_str(&format!("#EXTINF:{secs},{}\n{path}\n", label.replace(['\r', '\n'], " ")));
    }
    out
}

/// The file paths listed in an M3U / M3U8 file, in order. Comments and blank lines are skipped.
pub fn parse_m3u(text: &str) -> Vec<String> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// Whether a typed path is a playlist file this app can import.
pub fn is_m3u_path(raw: &str) -> bool {
    let lower = raw.trim().trim_matches('"').to_lowercase();
    lower.ends_with(".m3u") || lower.ends_with(".m3u8")
}

/// Moves the song at `from` to position `to` of playlist `pi`. Returns the song's new position.
pub fn move_in_playlist(lib: &mut Library, pi: usize, from: usize, to: usize) -> Option<usize> {
    let v = &mut lib.playlists.get_mut(pi)?.tracks;
    if from >= v.len() || to > v.len() {
        return None;
    }
    let x = v.remove(from);
    let at = if to > from { to - 1 } else { to };
    v.insert(at, x);
    Some(at)
}

fn now_stamp() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

// ----- tile art ----------------------------------------------------------------

/// A tinted gradient with a playlist glyph: the stand-in when a playlist has no art.
fn tinted(name: &str, symbol: &'static str, glyph: f32) -> Div {
    let (a, b) = tint(name);
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui::linear_gradient(
            135.,
            gpui::linear_color_stop(hsla(a, 0.55, 0.46, 1.), 0.),
            gpui::linear_color_stop(hsla(b, 0.6, 0.22, 1.), 1.),
        ))
        .child(icon(symbol).size(px(glyph.max(6.))).text_color(hsla(0., 0., 1., 0.88)))
}

fn cover_img(p: PathBuf) -> AnyElement {
    img(p).size_full().object_fit(ObjectFit::Cover).into_any_element()
}

/// What fills a playlist tile: the poster if there is one, one song's art, a 2x2 mosaic of the
/// first songs' art, or the tinted gradient while no art is ready.
fn tile_fill(poster: Option<PathBuf>, arts: &[Option<PathBuf>], name: &str, symbol: &'static str, side: f32) -> AnyElement {
    if let Some(p) = poster {
        return cover_img(p);
    }
    let have: Vec<PathBuf> = arts.iter().flatten().cloned().collect();
    match have.len() {
        0 => tinted(name, symbol, side * 0.36).into_any_element(),
        1 => cover_img(have[0].clone()),
        _ => {
            let mut grid = div().size_full().flex().flex_wrap();
            for k in 0..4 {
                let cell = div().w(gpui::relative(0.5)).h(gpui::relative(0.5)).overflow_hidden();
                let cell = match arts.get(k).cloned().flatten() {
                    Some(p) => cell.child(cover_img(p)),
                    None => cell.child(tinted(name, symbol, side * 0.2)),
                };
                grid = grid.child(cell);
            }
            grid.into_any_element()
        }
    }
}

impl Player {
    /// The playlist on screen, if songs are put in it by hand (a smart one follows its rules).
    pub(super) fn own_playlist(&self) -> Option<usize> {
        match self.eng.view {
            View::Playlist(i) if self.eng.lib.playlists.get(i).is_some_and(|p| p.smart.is_none()) => Some(i),
            _ => None,
        }
    }

    /// The art of playlist `i`: its custom cover (the still poster for a moving one), else
    /// the art of its first songs, else a gradient tinted by its name. `large` asks for sharper art.
    pub(super) fn playlist_art(&mut self, i: usize, side: f32, large: bool) -> AnyElement {
        let Some(pl) = self.eng.lib.playlists.get(i) else { return tile_fill(None, &[], "", "playlist", side) };
        let name = pl.name.clone();
        let symbol = if pl.smart.is_some() { "sparkles" } else { "playlist" };
        let files: Vec<String> = match &pl.smart {
            Some(_) => pl.songs(&self.eng.lib).into_iter().take(4).collect(),
            None => pl.tracks.iter().take(4).cloned().collect(),
        };
        let poster = self.playlist_poster(i);
        let arts: Vec<Option<PathBuf>> = files
            .iter()
            .map(|f| if large { self.thumbs.get_large(&self.eng, f) } else { self.thumbs.get(&self.eng, f) })
            .collect();
        tile_fill(poster, &arts, &name, symbol, side)
    }

    /// A rounded square standing for playlist `i` (sidebar rows, the picker).
    pub(super) fn playlist_tile(&mut self, i: usize, side: f32, radius: f32) -> AnyElement {
        let art = self.playlist_art(i, side, false);
        div().flex_none().size(px(side)).rounded(px(radius)).overflow_hidden().child(art).into_any_element()
    }

    /// Song art for a file, or a placeholder tile.
    fn song_art(&mut self, file: &str, side: f32) -> AnyElement {
        match self.thumbs.get(&self.eng, file) {
            Some(p) => img(p).size(px(side)).rounded(px(8.)).object_fit(ObjectFit::Cover).flex_none().into_any_element(),
            None => art_placeholder(side, 8.).flex_none().into_any_element(),
        }
    }

    // ----- Add to Playlist picker -----------------------------------------------

    /// Playlist indices the picker lists, after its filter text.
    fn picker_rows(&self) -> Vec<usize> {
        let q = self.pl_ui.pick_text.trim().to_lowercase();
        self.eng
            .lib
            .playlists
            .iter()
            .enumerate()
            // Smart playlists fill themselves.
            .filter(|(_, p)| p.smart.is_none() && (q.is_empty() || p.name.to_lowercase().contains(&q)))
            .map(|(i, _)| i)
            .collect()
    }

    /// Whether playlist `pi` already holds `file` (multi-song picks are never "already").
    fn picker_has(&self, pi: usize, file: &str) -> bool {
        !file.is_empty() && self.eng.lib.playlists.get(pi).is_some_and(|p| p.tracks.iter().any(|t| t == file))
    }

    /// The filter text changed: start again at the top.
    pub(super) fn picker_text(&mut self, q: String, cx: &mut Context<Self>) {
        self.pl_ui.pick_text = q;
        self.pl_ui.pick_top = 0;
        self.eng.playlist_pick_state.select(Some(0));
        cx.notify();
    }

    /// Arrow keys: row 0 is "New Playlist", then the playlists in view.
    pub(super) fn picker_move(&mut self, d: isize, cx: &mut Context<Self>) {
        let n = self.picker_rows().len() + 1;
        let cur = self.eng.playlist_pick_state.selected().unwrap_or(0) as isize;
        let sel = (cur + d).rem_euclid(n as isize) as usize;
        self.eng.playlist_pick_state.select(Some(sel));
        self.picker_show(sel);
        cx.notify();
    }

    /// Keeps row `sel` inside the visible window.
    fn picker_show(&mut self, sel: usize) {
        if sel == 0 {
            self.pl_ui.pick_top = 0;
            return;
        }
        let k = sel - 1;
        if k < self.pl_ui.pick_top {
            self.pl_ui.pick_top = k;
        } else if k >= self.pl_ui.pick_top + self.pl_ui.pick_fit.max(1) {
            self.pl_ui.pick_top = k + 1 - self.pl_ui.pick_fit.max(1);
        }
    }

    /// Enter, or a click, on picker row `row`.
    pub(super) fn picker_choose(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let file = match &self.eng.input_mode {
            InputMode::AddToPlaylist(f) => f.clone(),
            _ => return,
        };
        if row == 0 {
            self.new_playlist(Some(file), cx);
            return;
        }
        let Some(&pi) = self.picker_rows().get(row - 1) else { return };
        let name = self.eng.lib.playlists[pi].name.clone();
        if self.picker_has(pi, &file) {
            self.eng.set_notice(format!("Already in '{name}'"));
        } else {
            self.finish_playlist(pi, &file);
        }
        self.close_modal(cx);
        window.focus(&self.focus);
    }

    /// The Add to Playlist sheet: song art and title on top, a row per playlist below.
    pub(super) fn render_playlist_picker(&mut self, file: String, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.picker_rows();
        let total = self.eng.lib.playlists.len();
        let sel = self.eng.playlist_pick_state.selected().unwrap_or(0).min(rows.len());
        // The sheet starts 12% down; everything but the playlists takes 270 px.
        let fit = (((f32::from(window.viewport_size().height) * 0.88 - 270.) / 50.) as usize).clamp(2, PICK_VISIBLE);
        self.pl_ui.pick_fit = fit;
        let top = self.pl_ui.pick_top.min(rows.len().saturating_sub(fit));

        // Header: what is being added.
        let (art, title, sub) = if file.is_empty() {
            let n = self.pending_files.len() + self.pending_jobs.len();
            let first = self.pending_files.first().cloned().unwrap_or_default();
            let art = self.song_art(&first, 48.);
            (art, format!("{n} {}", if n == 1 { "song" } else { "songs" }), "Choose a playlist for them".to_string())
        } else {
            let (title, artist) = self.eng.lib.entries.get(&file).map(|e| (e.title.clone(), e.artist.clone())).unwrap_or_default();
            let art = self.song_art(&file, 48.);
            let title = if title.is_empty() { file.clone() } else { title };
            (art, title, if artist.is_empty() { "Choose a playlist".into() } else { artist })
        };
        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(16.))
            .pt(px(16.))
            .pb(px(12.))
            .child(art)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(div().text_size(px(11.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(accent_h()).child("ADD TO PLAYLIST"))
                    .child(div().truncate().text_size(px(15.)).font_weight(gpui::FontWeight::BOLD).child(SharedString::from(title)))
                    .child(div().truncate().text_size(px(12.)).text_color(text2()).child(SharedString::from(sub))),
            );

        let mut list = div().flex().flex_col().gap(px(2.)).px(px(8.)).pb(px(6.));
        // Row 0: New Playlist.
        let on = sel == 0;
        list = list.child(
            div()
                .id("pick-new")
                .flex()
                .items_center()
                .gap(px(12.))
                .h(px(48.))
                .px(px(8.))
                .rounded(px(9.))
                .cursor_pointer()
                .when(on, |d| d.bg(accent_h().opacity(0.18)))
                .on_mouse_move(cx.listener(|this, _, _, cx| {
                    if this.eng.playlist_pick_state.selected() != Some(0) {
                        this.eng.playlist_pick_state.select(Some(0));
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(|this, _, window, cx| this.picker_choose(0, window, cx)))
                .child(
                    div()
                        .size(px(36.))
                        .flex_none()
                        .rounded(px(8.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(accent_h().opacity(0.16))
                        .child(icon("plus").size(px(16.)).text_color(accent_h())),
                )
                .child(div().flex_1().min_w_0().truncate().text_size(px(13.5)).font_weight(gpui::FontWeight::MEDIUM).child("New Playlist…")),
        );

        let shown = rows.iter().skip(top).take(fit).copied().collect::<Vec<_>>();
        for (k, pi) in shown.into_iter().enumerate() {
            let row = top + k + 1;
            let on = sel == row;
            let has = self.picker_has(pi, &file);
            let (name, n) = {
                let p = &self.eng.lib.playlists[pi];
                (p.name.clone(), p.tracks.len())
            };
            let tile = self.playlist_tile(pi, 36., 8.);
            let sub = if has {
                "Already in this playlist".to_string()
            } else {
                format!("{n} {}", if n == 1 { "song" } else { "songs" })
            };
            list = list.child(
                div()
                    .id(("pick", pi))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .h(px(48.))
                    .px(px(8.))
                    .rounded(px(9.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(accent_h().opacity(0.18)))
                    .when(has && !on, |d| d.bg(hsla(0., 0., 1., 0.035)))
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if this.eng.playlist_pick_state.selected() != Some(row) {
                            this.eng.playlist_pick_state.select(Some(row));
                            this.picker_show(row);
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| this.picker_choose(row, window, cx)))
                    .child(tile)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(div().truncate().text_size(px(13.5)).font_weight(gpui::FontWeight::MEDIUM).child(SharedString::from(name)))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(if has { accent_h() } else { text3() })
                                    .child(sub),
                            ),
                    )
                    .when(has, |d| {
                        d.child(
                            div()
                                .size(px(22.))
                                .flex_none()
                                .rounded_full()
                                .bg(accent_h().opacity(0.22))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon("check").size(px(12.)).text_color(accent_h())),
                        )
                    }),
            );
        }
        let hidden = rows.len().saturating_sub(top + fit);
        if hidden > 0 {
            list = list.child(div().px(px(12.)).py(px(4.)).text_size(px(11.)).text_color(text3()).child(format!("{hidden} more · type to filter")));
        } else if rows.is_empty() && total > 0 {
            list = list.child(div().px(px(12.)).py(px(8.)).text_size(px(12.)).text_color(text3()).child("No playlist matches that"));
        }

        // The filter shows once there are many playlists; the field keeps focus either way, so arrows and Enter work.
        let filter = (total > PICK_FILTER_AT).then(|| {
            div()
                .mx(px(16.))
                .mb(px(10.))
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(34.))
                .px(px(10.))
                .rounded(px(8.))
                .bg(hsla(0., 0., 1., 0.06))
                .border_1()
                .border_color(separator())
                .child(icon("search").size(px(13.)).text_color(text2()))
                .child(div().flex_1().min_w_0().text_size(px(13.)).child(self.pick_q.clone()))
        });
        let footer = div()
            .flex()
            .gap(px(16.))
            .px(px(16.))
            .py(px(9.))
            .border_t_1()
            .border_color(separator())
            .text_size(px(11.))
            .text_color(text3())
            .child("↑↓  move")
            .child("↵  add")
            .child("esc  close");

        let sheet = Self::sheet(440.).child(header).when_some(filter, |d, f| d.child(f)).child(list).child(footer);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(self.scrim("pick-scrim", cx, |p, cx| p.close_modal(cx)))
            .child(self.centered(pop_in(sheet, ("pick-in", self.modal_epoch), 240), "pick-sheet"))
    }

    // ----- cover of the New Playlist sheet -------------------------------------

    /// The square tile left of the name field: click or drop a picture, GIF or video.
    pub(super) fn new_cover_tile(&mut self, cx: &mut Context<Self>) -> AnyElement {
        const SIDE: f32 = 64.;
        let dir = self.covers_dir();
        let has = self.pl_ui.new_cover.is_some();
        let body: AnyElement = match self.pl_ui.new_cover.as_ref() {
            None => div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(3.))
                .text_color(text3())
                .child(icon("plus").size(px(16.)).text_color(text2()))
                .child(div().text_size(px(10.5)).child("Cover"))
                .into_any_element(),
            Some(nc) => match &nc.result {
                None => {
                    let fill = if nc.animated { "Making cover…" } else { "Loading…" };
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(hsla(0., 0., 0., 0.4))
                        .text_size(px(10.5))
                        .text_color(text2())
                        .child(fill)
                        .into_any_element()
                }
                Some(Ok(c)) if !c.poster.is_empty() => cover_img(dir.join(&c.poster)),
                Some(Ok(_)) => div().size_full().bg(hsla(0., 0., 1., 0.06)).into_any_element(),
                Some(Err(_)) => div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon("x").size(px(18.)).text_color(danger()))
                    .into_any_element(),
            },
        };
        let mut tile = div()
            .id("npl-cover")
            .relative()
            .flex_none()
            .size(px(SIDE))
            .rounded(px(10.))
            .overflow_hidden()
            .bg(hsla(0., 0., 1., 0.06))
            .border_1()
            .border_color(separator())
            .cursor_pointer()
            .hover(|s| s.border_color(accent_h().opacity(0.8)))
            .drag_over::<ExternalPaths>(|s, _, _, _| s.border_color(accent_h()).border_2())
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                if let Some(p) = paths.paths().first() {
                    this.new_cover_set(p.clone(), cx);
                }
            }))
            .on_click(cx.listener(|this, _, _, cx| this.new_cover_pick(cx)))
            .child(body);
        if has {
            tile = tile.child(
                div()
                    .id("npl-cover-x")
                    .absolute()
                    .top(px(4.))
                    .right(px(4.))
                    .size(px(18.))
                    .rounded_full()
                    .bg(hsla(0., 0., 0., 0.62))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(hsla(0., 0., 0., 0.85)))
                    .child(icon("x").size(px(10.)).text_color(hsla(0., 0., 1., 1.)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.new_cover_clear(cx);
                    })),
            );
        }
        tile.into_any_element()
    }

    /// The error of a failed cover, to show under the name field.
    pub(super) fn new_cover_error(&self) -> Option<String> {
        match self.pl_ui.new_cover.as_ref()?.result.as_ref()? {
            Ok(_) => None,
            Err(e) => Some(e.clone()),
        }
    }

    /// A cover is still being made, so the sheet can't create the playlist yet.
    pub(super) fn new_cover_busy(&self) -> bool {
        self.pl_ui.new_cover.as_ref().is_some_and(|nc| nc.result.is_none())
    }

    fn new_cover_pick(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose Cover".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(p) = paths.into_iter().next() {
                    let _ = this.update(cx, |this, cx| this.new_cover_set(p, cx));
                }
            }
        })
        .detach();
    }

    /// Renders a default cover from `path` in the background; the sheet shows its poster.
    pub(super) fn new_cover_set(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(animated) = plcover::source_kind(&path) else {
            self.eng.set_notice("That isn't an image, GIF or video");
            cx.notify();
            return;
        };
        self.new_cover_discard();
        self.pl_ui.cover_seq += 1;
        let seq = self.pl_ui.cover_seq;
        let dir = self.covers_dir();
        let stem = format!("newpl-{}-{seq}", now_stamp());
        self.pl_ui.new_cover = Some(NewCover { animated, seq, result: None });
        cx.notify();
        let job = path;
        cx.spawn(async move |this, cx| {
            let work_dir = dir.clone();
            let res = cx
                .background_executor()
                .spawn(async move {
                    let dur = if animated { plcover::probe_duration(&job) } else { None };
                    let cover = PlaylistCover::new(job.to_string_lossy().into_owned(), animated, dur);
                    plcover::render(&cover, &work_dir, &stem)
                })
                .await;
            let _ = this.update(cx, |p, cx| {
                let current = p.pl_ui.new_cover.as_ref().is_some_and(|nc| nc.seq == seq);
                match (current, res) {
                    (true, Ok(c)) => {
                        if let Some(nc) = p.pl_ui.new_cover.as_mut() {
                            nc.result = Some(Ok(c));
                        }
                    }
                    (true, Err(e)) => {
                        p.eng.set_notice(format!("Couldn't make the cover: {e}"));
                        if let Some(nc) = p.pl_ui.new_cover.as_mut() {
                            nc.result = Some(Err(e));
                        }
                    }
                    // Replaced or removed while it rendered: its files go.
                    (false, Ok(c)) => plcover::remove_files(&c, &dir),
                    (false, Err(_)) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Deletes the rendered files of the pending cover.
    fn new_cover_discard(&mut self) {
        if let Some(NewCover { result: Some(Ok(c)), .. }) = self.pl_ui.new_cover.take() {
            plcover::remove_files(&c, &self.covers_dir());
        }
    }

    fn new_cover_clear(&mut self, cx: &mut Context<Self>) {
        self.new_cover_discard();
        self.pl_ui.new_cover = None;
        cx.notify();
    }

    /// The sheet is creating a playlist: its finished cover goes to the engine, which attaches it.
    /// Returns the error of a cover that failed, so the caller can say the playlist has no cover.
    pub(super) fn hand_over_new_cover(&mut self) -> Option<String> {
        match self.pl_ui.new_cover.take() {
            Some(NewCover { result: Some(Ok(c)), .. }) => {
                self.eng.drop_new_playlist_cover();
                self.eng.new_playlist_cover = Some(c);
                None
            }
            Some(NewCover { result: Some(Err(e)), .. }) => Some(e),
            _ => None,
        }
    }

    /// Leaves a playlist sheet (Cancel, Escape, a click outside): drops what it was making.
    pub(super) fn leave_playlist_sheet(&mut self) {
        self.pl_ui.rename = None;
        self.new_cover_discard();
        self.pl_ui.new_cover = None;
    }

    // ----- undo --------------------------------------------------------------

    /// Shows an undo toast for `u`; the action is final when it runs out.
    pub(super) fn arm_undo(&mut self, u: Undo, cx: &mut Context<Self>) {
        self.finish_undo();
        self.pl_ui.undo_seq += 1;
        let seq = self.pl_ui.undo_seq;
        self.pl_ui.undo = Some((seq, u));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(UNDO_SECS)).await;
            let _ = this.update(cx, |p, cx| {
                if p.pl_ui.undo.as_ref().is_some_and(|(s, _)| *s == seq) {
                    p.finish_undo();
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Ends the undo window. A deleted playlist's cover files are removed now.
    fn finish_undo(&mut self) {
        if let Some((_, Undo::Deleted { pl, .. })) = self.pl_ui.undo.take() {
            if let Some(c) = pl.cover {
                plcover::remove_files(&c, &self.covers_dir());
            }
        }
    }

    pub(super) fn run_undo(&mut self, cx: &mut Context<Self>) {
        let Some((_, u)) = self.pl_ui.undo.take() else { return };
        match u {
            Undo::Removed { name, items } => {
                let Some(pi) = self.eng.lib.playlists.iter().position(|p| p.name == name) else {
                    self.eng.set_notice(format!("'{name}' no longer exists"));
                    cx.notify();
                    return;
                };
                self.eng.edit(|lib| {
                    let v = &mut lib.playlists[pi].tracks;
                    for (pos, f) in items {
                        if !v.contains(&f) {
                            v.insert(pos.min(v.len()), f);
                        }
                    }
                });
                self.eng.rebuild_track_list();
                self.eng.set_notice(format!("Put back in '{name}'"));
            }
            Undo::Deleted { pl, pos } => {
                let name = pl.name.clone();
                let at = pos.min(self.eng.lib.playlists.len());
                self.eng.edit(|lib| lib.playlists.insert(at.min(lib.playlists.len()), pl));
                // The playlists after it move down again, the open one with them.
                if let View::Playlist(i) = &mut self.eng.view {
                    if *i >= at {
                        *i += 1;
                    }
                }
                self.eng.rebuild_track_list();
                self.eng.set_notice(format!("Restored '{name}'"));
            }
        }
        cx.notify();
    }

    /// The toast with Undo, at the bottom of the window while it's open.
    pub(super) fn undo_toast(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (seq, u) = self.pl_ui.undo.as_ref()?;
        let msg = match u {
            Undo::Removed { name, items } if items.len() == 1 => format!("Removed from '{name}'"),
            Undo::Removed { name, items } => format!("Removed {} songs from '{name}'", items.len()),
            Undo::Deleted { pl, .. } => format!("Deleted '{}'", pl.name),
        };
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(84.))
                .flex()
                .justify_center()
                .child(pop_in(
                    div()
                        .id("undo-toast")
                        .occlude()
                        .flex()
                        .items_center()
                        .gap(px(14.))
                        .h(px(44.))
                        .pl(px(16.))
                        .pr(px(6.))
                        .rounded(px(22.))
                        .bg(popover())
                        .border_1()
                        .border_color(hsla(0., 0., 1., 0.14))
                        .shadow_lg()
                        .child(div().text_size(px(13.)).text_color(text()).child(SharedString::from(msg)))
                        .child(
                            div()
                                .id("undo-btn")
                                .h(px(32.))
                                .px(px(14.))
                                .rounded(px(16.))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .bg(accent_h().opacity(0.2))
                                .text_color(accent_h())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_size(px(13.))
                                .cursor_pointer()
                                .hover(|s| s.bg(accent_h().opacity(0.32)))
                                .child(icon("undo").size(px(13.)).text_color(accent_h()))
                                .child("Undo")
                                .on_click(cx.listener(|this, _, _, cx| this.run_undo(cx))),
                        ),
                    ("undo", *seq),
                    200,
                ))
                .into_any_element(),
        )
    }

    // ----- playlist actions ------------------------------------------------------

    /// Deletes playlist `idx`, keeping its cover files until the undo window closes.
    pub(super) fn delete_playlist_undoable(&mut self, idx: usize, cx: &mut Context<Self>) {
        let Some(full) = self.eng.lib.playlists.get(idx).cloned() else { return };
        // Taking the cover off first means the engine's delete removes no files.
        self.eng.edit(|lib| {
            if let Some(p) = lib.playlists.get_mut(idx) {
                p.cover = None;
            }
        });
        self.eng.delete_playlist(idx);
        // The undo toast says it, so drop the engine's "Deleted playlist" notice.
        self.eng.status.clear();
        self.arm_undo(Undo::Deleted { pl: full, pos: idx }, cx);
    }

    /// Takes songs out of playlist `pi`, undoably. Songs not in it are skipped.
    pub(super) fn remove_from_playlist_undoable(&mut self, pi: usize, files: &[String], cx: &mut Context<Self>) {
        let Some(name) = self.eng.lib.playlists.get(pi).map(|p| p.name.clone()) else { return };
        let mut items: Vec<(usize, String)> = files
            .iter()
            .filter_map(|f| self.eng.lib.playlists[pi].tracks.iter().position(|t| t == f).map(|p| (p, f.clone())))
            .collect();
        items.sort_by_key(|(p, _)| *p);
        if items.is_empty() {
            return;
        }
        let gone: Vec<usize> = items.iter().map(|(p, _)| *p).collect();
        self.eng.edit(|lib| {
            let v = &mut lib.playlists[pi].tracks;
            for p in gone.iter().rev() {
                v.remove(*p);
            }
        });
        self.eng.rebuild_track_list();
        self.arm_undo(Undo::Removed { name, items }, cx);
    }

    /// A copy named "<name> copy", with its own cover files, at the end of the sidebar.
    pub(super) fn duplicate_playlist(&mut self, pi: usize) {
        let Some(src) = self.eng.lib.playlists.get(pi).cloned() else { return };
        let name = unique_name(&self.eng.lib, &format!("{} copy", src.name));
        let cover = src.cover.as_ref().map(|c| plcover::copy_files(c, &self.covers_dir(), &format!("pl-{}-dup", now_stamp())));
        let copy = Playlist { name: name.clone(), tracks: src.tracks.clone(), cover, smart: src.smart.clone() };
        self.eng.edit(|lib| lib.playlists.push(copy));
        self.eng.set_notice(format!("Duplicated as '{name}'"));
    }

    /// Opens the New Playlist sheet to rename playlist `pi`.
    pub(super) fn start_rename(&mut self, pi: usize, cx: &mut Context<Self>) {
        let Some(p) = self.eng.lib.playlists.get(pi) else { return };
        self.pl_ui.rename = Some(pi);
        self.eng.input_buf = p.name.clone();
        self.eng.input_mode = InputMode::NewPlaylist;
        self.new_pl_spotify = false;
        cx.notify();
    }

    /// Renames the playlist being renamed; the name must be free.
    pub(super) fn finish_rename(&mut self, pi: usize, name: String) {
        let clash = self.eng.lib.playlists.iter().enumerate().any(|(i, p)| i != pi && p.name.eq_ignore_ascii_case(&name));
        if clash {
            self.eng.set_notice(format!("A playlist called '{name}' already exists"));
            return;
        }
        self.eng.edit(|lib| {
            if let Some(p) = lib.playlists.get_mut(pi) {
                p.name = name.clone();
            }
        });
        self.eng.set_notice(format!("Renamed to '{name}'"));
    }

    /// Writes playlist `pi` as an M3U8 file into the library folder (streamed-only songs have no file to list).
    pub(super) fn export_playlist(&mut self, pi: usize) {
        let Some(pl) = self.eng.lib.playlists.get(pi) else { return };
        let dir = self.eng.dir.clone();
        let mut songs = Vec::new();
        let mut skipped = 0;
        for f in &pl.songs(&self.eng.lib) {
            let path = dir.join(f);
            match self.eng.lib.entries.get(f) {
                Some(e) if path.is_file() => {
                    let label = if e.artist.is_empty() { e.title.clone() } else { format!("{} - {}", e.artist, e.title) };
                    songs.push((path.to_string_lossy().into_owned(), e.duration_sec, label));
                }
                _ => skipped += 1,
            }
        }
        let path = dir.join(format!("{}.m3u8", safe_file_name(&pl.name)));
        match std::fs::write(&path, m3u_text(&songs)) {
            Ok(()) => {
                let extra = if skipped > 0 { format!(", {skipped} without a file skipped") } else { String::new() };
                self.eng.set_notice(format!("Exported {} to {}{extra}", super::home::count_songs(songs.len()), path.display()));
            }
            Err(e) => self.eng.set_notice(format!("Couldn't write the playlist: {e}")),
        }
    }

    /// Makes a playlist from an M3U / M3U8 file. Paths are matched to songs in the library.
    pub(super) fn import_m3u(&mut self, path: &Path) {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.eng.set_notice(format!("Couldn't read {}: {e}", path.display()));
                return;
            }
        };
        let base = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Imported".into());
        let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut found: Vec<String> = Vec::new();
        let mut missing = 0;
        for raw in parse_m3u(&String::from_utf8_lossy(&bytes)) {
            let p = PathBuf::from(&raw);
            let p = if p.is_absolute() { p } else { folder.join(p) };
            // Songs are keyed by file name in the library, so a path matches by its name.
            let mut name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if !self.eng.lib.entries.contains_key(&name) {
                // A list written on Windows has backslashes in its paths.
                name = raw.rsplit(['/', '\\']).next().unwrap_or_default().to_string();
            }
            if !self.eng.lib.entries.contains_key(&name) {
                missing += 1;
            } else if !found.contains(&name) {
                found.push(name);
            }
        }
        if found.is_empty() {
            self.eng.set_notice(format!("None of the songs in '{base}' are in your library"));
            return;
        }
        let name = unique_name(&self.eng.lib, &base);
        let pl = Playlist { name: name.clone(), tracks: found.clone(), cover: None, smart: None };
        self.eng.edit(|lib| lib.playlists.push(pl));
        let extra = if missing > 0 { format!(" ({missing} not in your library)") } else { String::new() };
        self.eng.set_notice(format!("Imported '{name}': {}{extra}", super::home::count_songs(found.len())));
    }

    // ----- marked songs ------------------------------------------------------------

    /// Ctrl / Cmd click: add or remove one row from the marks.
    pub(super) fn mark_toggle(&mut self, file: &str, row: usize) {
        if let Some(i) = self.pl_ui.marked.iter().position(|m| m == file) {
            self.pl_ui.marked.remove(i);
        } else {
            self.pl_ui.marked.push(file.to_string());
        }
        self.pl_ui.mark_anchor = Some(row);
    }

    /// Shift click: mark every row from the anchor to `row`.
    pub(super) fn mark_range(&mut self, row: usize) {
        let from = self.pl_ui.mark_anchor.or(self.eng.track_state.selected()).unwrap_or(row);
        let (lo, hi) = (from.min(row), from.max(row));
        for f in self.eng.track_list.get(lo..=hi).unwrap_or(&[]).to_vec() {
            if !self.pl_ui.marked.contains(&f) {
                self.pl_ui.marked.push(f);
            }
        }
        self.pl_ui.mark_anchor = Some(row);
    }

    /// A song dragged from row `from` lands before row `to` of playlist `pi`.
    pub(super) fn drop_in_playlist(&mut self, pi: usize, from: usize, to: usize) {
        if let Some(at) = self.eng.edit(|lib| move_in_playlist(lib, pi, from, to)) {
            self.eng.rebuild_track_list();
            self.eng.track_state.select(Some(at));
            self.row_picked = true;
        }
    }

    /// Plain click or a new view: no marks.
    pub(super) fn marks_clear(&mut self) {
        self.pl_ui.marked.clear();
        self.pl_ui.mark_anchor = None;
    }

    /// The bar over the song list with what to do with the marked songs.
    pub(super) fn marks_bar(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        // Songs deleted since they were marked are gone from the selection too.
        self.pl_ui.marked.retain(|f| self.eng.lib.entries.contains_key(f));
        let n = self.pl_ui.marked.len();
        // Only over the song list it was made in.
        if n == 0 || self.pl_ui.marks_epoch != self.view_epoch || self.page != super::browse::Page::Engine {
            return None;
        }
        let left = self.sidebar_w();
        let right = if self.panel_shown() { self.panel_w() } else { 0. };
        let in_playlist = self.own_playlist();
        let all_loved = self.pl_ui.marked.iter().all(|f| self.eng.lib.entries.get(f).is_some_and(|e| e.liked));
        let love_label = if all_loved { "Unlove" } else { "Love" };
        let mut bar = div()
            .id("marks-bar")
            .occlude()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(46.))
            .pl(px(14.))
            .pr(px(6.))
            .rounded(px(23.))
            .bg(popover())
            .border_1()
            .border_color(hsla(0., 0., 1., 0.14))
            .shadow_lg()
            .child(div().text_size(px(13.)).font_weight(gpui::FontWeight::SEMIBOLD).pr(px(6.)).child(format!("{n} selected")));
        bar = bar
            .child(soft_button("mk-next", Some("play-next"), "Play Next").on_click(cx.listener(|this, _, _, cx| {
                for f in this.pl_ui.marked.clone().iter().rev() {
                    this.eng.enqueue(f, true);
                }
                this.marks_clear();
                cx.notify();
            })))
            .child(soft_button("mk-queue", Some("queue"), "Add to Queue").on_click(cx.listener(|this, _, _, cx| {
                for f in this.pl_ui.marked.clone().iter() {
                    this.eng.enqueue(f, false);
                }
                this.marks_clear();
                cx.notify();
            })))
            .child(soft_button("mk-pl", Some("playlist"), "Add to Playlist").on_click(cx.listener(|this, _, _, cx| {
                let files = this.pl_ui.marked.clone();
                this.marks_clear();
                this.pick_tracks(vec![], files, cx);
            })))
            .child(soft_button("mk-love", Some(if all_loved { "heart-fill" } else { "heart" }), love_label).on_click(cx.listener(move |this, _, _, cx| {
                // Loves every marked song, or unloves them all when they already are.
                for f in this.pl_ui.marked.clone() {
                    let liked = this.eng.lib.entries.get(&f).is_some_and(|e| e.liked);
                    if liked == all_loved {
                        this.toggle_like_file(&f, cx);
                    }
                }
                cx.notify();
            })));
        if let Some(pi) = in_playlist {
            bar = bar.child(soft_button("mk-rm", Some("minus"), "Remove").on_click(cx.listener(move |this, _, _, cx| {
                let files = this.pl_ui.marked.clone();
                this.marks_clear();
                this.remove_from_playlist_undoable(pi, &files, cx);
            })));
        }
        bar = bar.child(
            icon_button("mk-x", "x", 14., text2())
                .w(px(30.))
                .h(px(30.))
                .justify_center()
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.marks_clear();
                    cx.notify();
                })),
        );
        Some(
            div()
                .absolute()
                .left(px(left))
                .right(px(right))
                .bottom(px(84.))
                .flex()
                .justify_center()
                .child(bar)
                .into_any_element(),
        )
    }
}

impl crate::App {
    /// Gives the cover from the New Playlist sheet to the playlist `name` the engine has just
    /// created or saved songs into. A cover that can't be used is deleted.
    pub(crate) fn attach_new_playlist_cover(&mut self, name: &str) {
        let Some(c) = self.new_playlist_cover.take() else { return };
        if let Some(stray) = self.edit(|lib| plcover::attach_new(lib, name, c)) {
            plcover::remove_files(&stray, &plcover::covers_dir(&self.dir));
        }
    }

    /// Deletes the waiting New Playlist cover: its import failed or made no playlist.
    pub(crate) fn drop_new_playlist_cover(&mut self) {
        if let Some(c) = self.new_playlist_cover.take() {
            plcover::remove_files(&c, &plcover::covers_dir(&self.dir));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib_with(names: &[&str]) -> Library {
        let mut lib = Library::default();
        for n in names {
            lib.playlists.push(Playlist { name: n.to_string(), tracks: Vec::new(), cover: None, smart: None });
        }
        lib
    }

    #[test]
    fn unique_names_count_up() {
        let lib = lib_with(&["Mix", "Mix 2", "Chill"]);
        assert_eq!(unique_name(&lib, "Chill"), "Chill 2");
        assert_eq!(unique_name(&lib, "Mix"), "Mix 3");
        assert_eq!(unique_name(&lib, "New"), "New");
        assert_eq!(unique_name(&lib_with(&["CHILL"]), "chill"), "chill 2");
    }

    #[test]
    fn songs_never_go_to_a_smart_playlist_by_name() {
        let mut lib = lib_with(&["Mix", "Loved"]);
        lib.playlists[1].smart = crate::smart::preset(crate::smart::PRESET_NAMES[0]).map(|p| p.1);
        assert_eq!(crate::cache::hand_made_name(&lib, "Mix"), "Mix");
        assert_eq!(crate::cache::hand_made_name(&lib, "loved"), "loved 2");
        crate::cache::add_track_to_playlist(&mut lib, "loved 2", "a.webm");
        assert_eq!(crate::cache::hand_made_name(&lib, "loved"), "loved 2", "the next import goes to the same one");
    }

    #[test]
    fn tint_is_stable_and_varies() {
        assert_eq!(tint("Road Trip"), tint("road trip"));
        assert_ne!(tint("Road Trip").0, tint("Study").0);
        let (a, b) = tint("x");
        assert!((0. ..1.).contains(&a) && (0. ..1.).contains(&b));
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(safe_file_name("a/b:c*"), "a_b_c_");
        assert_eq!(safe_file_name("  .. "), "Playlist");
        assert_eq!(safe_file_name("Night Drive"), "Night Drive");
    }

    #[test]
    fn m3u_round_trip() {
        let text = m3u_text(&[("/music/a.mp3".into(), 201, "Artist - A\r\nB".into())]);
        assert!(text.starts_with("#EXTM3U\n#EXTINF:201,Artist - A  B\n/music/a.mp3\n"));
        let back = parse_m3u(&format!("\u{feff}#EXTM3U\n\n#EXTINF:1,x\r\n  /music/a.mp3  \nsong.flac\n"));
        assert_eq!(back, vec!["/music/a.mp3".to_string(), "song.flac".to_string()]);
        assert!(is_m3u_path("\"/x/list.M3U8\""));
        assert!(!is_m3u_path("https://open.spotify.com/playlist/1"));
    }

    #[test]
    fn moving_songs_inside_a_playlist() {
        let mut lib = Library::default();
        lib.playlists.push(Playlist {
            name: "p".into(),
            tracks: ["a", "b", "c", "d"].iter().map(|s| s.to_string()).collect(),
            cover: None, smart: None,
        });
        // Drop "a" before "d" (insertion slot 3): a moves to index 2.
        assert_eq!(move_in_playlist(&mut lib, 0, 0, 3), Some(2));
        assert_eq!(lib.playlists[0].tracks, ["b", "c", "a", "d"]);
        // Drop "d" before "b" (slot 0): d moves to the front.
        assert_eq!(move_in_playlist(&mut lib, 0, 3, 0), Some(0));
        assert_eq!(lib.playlists[0].tracks, ["d", "b", "c", "a"]);
        // Slot at the very end.
        assert_eq!(move_in_playlist(&mut lib, 0, 0, 4), Some(3));
        assert_eq!(lib.playlists[0].tracks, ["b", "c", "a", "d"]);
        assert_eq!(move_in_playlist(&mut lib, 0, 9, 0), None);
        assert_eq!(move_in_playlist(&mut lib, 5, 0, 0), None);
    }
}
