//! Library browsing in the Apple Music style: Home, Recently Added, Albums, Artists and the
//! local album / artist pages, plus back / forward navigation and the clickable artist and
//! album names used everywhere a song is shown.

use std::{
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant, UNIX_EPOCH},
};

use gpui::{
    div, hsla, img, prelude::*, px, AnyElement, ClickEvent, Context, Div, Hsla, MouseButton, ObjectFit, SharedString, Stateful,
};

use super::{fade_up_delayed, style::*, Player};
use crate::{PlayContextSource, View};

/// What the main area shows when it isn't one of the engine's own views.
#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    /// Whatever `eng.view` says (songs, playlists, search, settings...).
    Engine,
    Home,
    RecentlyAdded,
    Albums,
    Artists,
    /// Album key from `LibIndex`.
    Album(String),
    /// Artist display name.
    Artist(String),
    /// Songs that look like the same recording saved twice.
    Duplicates,
}

/// One stop in the back / forward history.
#[derive(Clone, Debug, PartialEq)]
pub struct NavState {
    pub page: Page,
    pub view: View,
}

pub struct LocalAlbum {
    pub key: String,
    pub title: String,
    pub title_lower: String,
    pub artist: String,
    pub artist_lower: String,
    pub files: Vec<String>,
    pub added: u64,
    pub plays: u32,
}

pub struct LocalArtist {
    pub name: String,
    pub name_lower: String,
    pub files: Vec<String>,
    /// Indices into `LibIndex::albums` where this artist is the album artist.
    pub albums: Vec<usize>,
    pub added: u64,
    pub plays: u32,
}

#[derive(Default)]
pub struct LibIndex {
    sig: (usize, u64),
    built: Option<Instant>,
    pub albums: Vec<LocalAlbum>,
    pub artists: Vec<LocalArtist>,
    pub album_by_key: HashMap<String, usize>,
    pub artist_by_norm: HashMap<String, usize>,
    pub added: HashMap<String, u64>,
    pub albums_by_added: Vec<usize>,
    pub albums_by_title: Vec<usize>,
    pub albums_by_artist: Vec<usize>,
}

/// Splits "A, B & C feat. D" into the individual artists, keeping the separators so the
/// names can be drawn as separate links.
pub fn split_artists(s: &str) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    // ASCII only: full lower-casing can change a letter's length ("İ") and shift every offset.
    let lower = s.to_ascii_lowercase();
    let seps = [", ", " & ", " feat. ", " feat ", " ft. ", " ft ", " x ", " with ", " and ", "; ", " / "];
    let mut i = 0;
    let mut start = 0;
    while i < s.len() {
        let hit = seps.iter().find(|sep| lower[i..].starts_with(*sep));
        match hit {
            Some(sep) if i > start => {
                out.push((s[start..i].to_string(), true));
                out.push((s[i..i + sep.len()].to_string(), false));
                i += sep.len();
                start = i;
            }
            _ => {
                i += s[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
            }
        }
    }
    if start < s.len() {
        out.push((s[start..].to_string(), true));
    }
    out.retain(|(t, link)| !*link || !t.trim().is_empty());
    out
}

pub(super) fn first_artist(s: &str) -> String {
    split_artists(s).into_iter().find(|(_, l)| *l).map(|(t, _)| t.trim().to_string()).unwrap_or_default()
}

pub fn album_key(artist: &str, album: &str) -> String {
    format!("{}\u{1f}{}", crate::names::norm(&first_artist(artist)), crate::names::norm(album))
}

impl LibIndex {
    /// Rebuilds when the library changed (checked cheaply every frame, fully every 20 s).
    pub fn refresh(&mut self, eng: &crate::App) {
        let sig = (
            eng.lib.entries.len(),
            eng.lib.entries.values().map(|e| e.title.len() as u64 + e.album.len() as u64 * 3 + e.artist.len() as u64 * 7).sum(),
        );
        if sig == self.sig && self.built.is_some_and(|t| t.elapsed() < Duration::from_secs(20)) {
            return;
        }
        if sig == self.sig && self.built.is_some() {
            self.built = Some(Instant::now());
            return;
        }
        self.sig = sig;
        self.built = Some(Instant::now());
        let mut added = std::mem::take(&mut self.added);
        for f in eng.lib.entries.keys() {
            if !added.contains_key(f) {
                let t = std::fs::symlink_metadata(eng.dir.join(f))
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                added.insert(f.clone(), t);
            }
        }
        self.added = added;

        // Albums
        let mut albums: Vec<LocalAlbum> = Vec::new();
        let mut album_by_key: HashMap<String, usize> = HashMap::new();
        let mut files: Vec<&crate::cache::TrackEntry> = eng.lib.entries.values().collect();
        files.sort_by(|a, b| a.filename.cmp(&b.filename));
        for e in &files {
            if e.album.trim().is_empty() {
                continue;
            }
            let key = album_key(&e.artist, &e.album);
            let ix = *album_by_key.entry(key.clone()).or_insert_with(|| {
                let title = e.album.trim().to_string();
                let artist = first_artist(&e.artist);
                albums.push(LocalAlbum {
                    key: key.clone(),
                    title_lower: title.to_lowercase(),
                    title,
                    artist_lower: artist.to_lowercase(),
                    artist,
                    files: Vec::new(),
                    added: 0,
                    plays: 0,
                });
                albums.len() - 1
            });
            let a = &mut albums[ix];
            a.files.push(e.filename.clone());
            a.added = a.added.max(*self.added.get(&e.filename).unwrap_or(&0));
            a.plays += e.play_count;
        }

        // Artists (every credited artist, so features show up on their page too)
        let mut artists: Vec<LocalArtist> = Vec::new();
        let mut artist_by_norm: HashMap<String, usize> = HashMap::new();
        for e in &files {
            for (name, link) in split_artists(&e.artist) {
                let name = name.trim();
                if !link || name.is_empty() {
                    continue;
                }
                let n = crate::names::norm(name);
                let ix = *artist_by_norm.entry(n).or_insert_with(|| {
                    artists.push(LocalArtist {
                        name_lower: name.to_lowercase(),
                        name: name.to_string(),
                        files: Vec::new(),
                        albums: Vec::new(),
                        added: 0,
                        plays: 0,
                    });
                    artists.len() - 1
                });
                let a = &mut artists[ix];
                if !a.files.contains(&e.filename) {
                    a.files.push(e.filename.clone());
                    a.added = a.added.max(*self.added.get(&e.filename).unwrap_or(&0));
                    a.plays += e.play_count;
                }
            }
        }
        for (i, al) in albums.iter_mut().enumerate() {
            al.files = track_order(&al.files);
            if let Some(&ai) = artist_by_norm.get(&crate::names::norm(&al.artist)) {
                artists[ai].albums.push(i);
            }
        }
        let mut albums_by_added: Vec<usize> = (0..albums.len()).collect();
        albums_by_added.sort_by(|&a, &b| albums[b].added.cmp(&albums[a].added));
        let mut albums_by_title: Vec<usize> = (0..albums.len()).collect();
        albums_by_title.sort_by(|&a, &b| albums[a].title_lower.cmp(&albums[b].title_lower));
        let mut albums_by_artist: Vec<usize> = (0..albums.len()).collect();
        albums_by_artist.sort_by(|&a, &b| {
            albums[a]
                .artist_lower
                .cmp(&albums[b].artist_lower)
                .then_with(|| albums[a].title_lower.cmp(&albums[b].title_lower))
        });
        self.albums = albums;
        self.album_by_key = album_by_key;
        self.artists = artists;
        self.artist_by_norm = artist_by_norm;
        self.albums_by_added = albums_by_added;
        self.albums_by_title = albums_by_title;
        self.albums_by_artist = albums_by_artist;
    }

    pub fn artist(&self, name: &str) -> Option<&LocalArtist> {
        self.artist_by_norm.get(&crate::names::norm(name)).map(|&i| &self.artists[i])
    }

    pub fn album(&self, key: &str) -> Option<&LocalAlbum> {
        self.album_by_key.get(key).map(|&i| &self.albums[i])
    }
}

/// Album tracks in a sensible order: leading track numbers in the file name first.
fn track_order(files: &[String]) -> Vec<String> {
    let mut v = files.to_vec();
    let num = |f: &str| -> u32 { f.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(999) };
    v.sort_by(|a, b| num(a).cmp(&num(b)).then(a.cmp(b)));
    v
}

impl Player {
    // ----- navigation ------------------------------------------------------

    pub(super) fn nav_state(&self) -> NavState {
        NavState { page: self.page.clone(), view: self.eng.view.clone() }
    }

    /// Opens one of the app's own pages, remembering where we came from.
    pub(super) fn open_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page == page && self.page != Page::Engine {
            return;
        }
        let here = self.nav_state();
        self.back.push(here);
        self.fwd.clear();
        self.page = page;
        self.full_player = false;
        self.ctx_menu = None;
        self.popover = None;
        if matches!(self.eng.view, View::Cinema | View::Settings | View::Stats | View::Visualizer) {
            // Leave the full-window views so the page has somewhere to draw.
            self.eng.view = View::AllTracks;
            self.last_view = View::AllTracks;
            self.eng.rebuild_track_list();
        }
        self.page_changed();
        cx.notify();
    }

    pub(super) fn page_changed(&mut self) {
        self.download_selection.clear();
        self.link_hover = None;
        self.hover_anim.clear();
        self.view_epoch += 1;
        self.view_epoch_at = Instant::now();
        self.row_picked = false;
        self.list.reset();
    }

    pub(super) fn nav_back(&mut self, cx: &mut Context<Self>) {
        let Some(prev) = self.back.pop() else { return };
        let here = self.nav_state();
        self.fwd.push(here);
        self.restore_nav(prev, cx);
    }

    pub(super) fn nav_forward(&mut self, cx: &mut Context<Self>) {
        let Some(next) = self.fwd.pop() else { return };
        let here = self.nav_state();
        self.back.push(here);
        self.restore_nav(next, cx);
    }

    fn restore_nav(&mut self, st: NavState, cx: &mut Context<Self>) {
        self.full_player = false;
        if self.eng.view != st.view {
            self.eng.view = st.view.clone();
            self.eng.rebuild_track_list();
        }
        self.last_view = self.eng.view.clone();
        self.page = st.page;
        self.page_changed();
        cx.notify();
    }

    /// A library artist page when the library has songs by them, else the online profile.
    pub(super) fn goto_artist(&mut self, name: &str, cx: &mut Context<Self>) {
        let name = name.trim().to_string();
        if name.is_empty() {
            return;
        }
        self.index.refresh(&self.eng);
        match self.index.artist(&name) {
            Some(a) => {
                let n = a.name.clone();
                self.open_page(Page::Artist(n), cx)
            }
            None => self.goto_artist_online(&name, cx),
        }
    }

    pub(super) fn goto_artist_online(&mut self, name: &str, cx: &mut Context<Self>) {
        self.full_player = false;
        self.page = Page::Engine;
        self.eng.open_artist_profile(name, None);
        cx.notify();
    }

    /// Look up the full release even when just one song is saved.
    pub(super) fn goto_album(&mut self, artist: &str, album: &str, cx: &mut Context<Self>) {
        if album.trim().is_empty() {
            return;
        }
        self.full_player = false;
        self.eng.open_album_by_name(artist, album);
        if self.last_view == View::Album {
            self.page = Page::Engine;
            self.page_changed();
        }
        cx.notify();
    }

    pub(super) fn goto_album_id(&mut self, id: u64, title: &str, cx: &mut Context<Self>) {
        self.full_player = false;
        self.eng.open_album_by_id(id, title);
        if self.last_view == View::Album {
            self.page = Page::Engine;
            self.page_changed();
        }
        cx.notify();
    }

    /// Jumps to a song in Songs and highlights it.
    pub(super) fn reveal_song(&mut self, fname: &str, cx: &mut Context<Self>) {
        self.full_player = false;
        self.page = Page::Engine;
        self.go(View::AllTracks, cx);
        if let Some(i) = self.eng.track_list.iter().position(|f| f == fname) {
            self.eng.track_state.select(Some(i));
            self.row_picked = true;
            self.list.reveal(super::library::row_top(i), super::library::ROW_H);
        }
        cx.notify();
    }

    // ----- links -----------------------------------------------------------

    // GPUI shapes text before applying paint-time hover styles. Rebuild the link
    // with an explicit underline when the pointer enters or leaves.
    pub(super) fn linked(&self, el: Stateful<Div>, key: SharedString, cx: &mut Context<Self>) -> Stateful<Div> {
        el.when(self.link_hover.as_ref() == Some(&key), |d| d.underline().text_color(text()))
            .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                if *on { this.link_hover = Some(key.clone()); }
                else if this.link_hover.as_ref() == Some(&key) { this.link_hover = None; }
                cx.notify();
            }))
    }

    /// Artist names as separate underlined-on-hover links.
    pub(super) fn artist_links(&self, id: impl Into<SharedString>, artists: &str, size: f32, color: Hsla, cx: &mut Context<Self>) -> Div {
        let id: SharedString = id.into();
        let mut row = div().flex().min_w_0().overflow_hidden().whitespace_nowrap().text_size(px(size)).text_color(color);
        for (k, (part, link)) in split_artists(artists).into_iter().enumerate() {
            if link {
                let name = part.trim().to_string();
                let key = SharedString::from(format!("{id}-a{k}"));
                row = row.child(
                    self.linked(div().id(key.clone()), key, cx)
                        .flex_none()
                        .cursor_pointer()
                        .hover(|s| s.text_color(text()))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            this.goto_artist(&name, cx);
                        }))
                        .child(SharedString::from(part)),
                );
            } else {
                row = row.child(div().flex_none().child(SharedString::from(part.replace(' ', "\u{a0}"))));
            }
        }
        row
    }

    pub(super) fn album_link(&self, id: impl Into<SharedString>, artist: &str, album: &str, size: f32, color: Hsla, cx: &mut Context<Self>) -> Stateful<Div> {
        let (a, al) = (artist.to_string(), album.to_string());
        let key = id.into();
        self.linked(div().id(key.clone()), key, cx)
            .min_w_0()
            .truncate()
            .cursor_pointer()
            .text_size(px(size))
            .text_color(color)
            .hover(|s| s.text_color(text()))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.goto_album(&a, &al, cx);
            }))
            .child(SharedString::from(album.to_string()))
    }

    // ----- shared building blocks -------------------------------------------

    fn play_ctx(&mut self, fname: &str, ctx: &[String], src: PlayContextSource, cx: &mut Context<Self>) {
        self.eng.play_with_context(fname, ctx.to_vec(), src);
        cx.notify();
    }

    fn play_list(&mut self, ctx: Vec<String>, shuffle: bool, src: PlayContextSource, cx: &mut Context<Self>) {
        if ctx.is_empty() {
            return;
        }
        self.eng.shuffle = shuffle;
        let first = if shuffle { ctx[self.eng.next_rand(ctx.len())].clone() } else { ctx[0].clone() };
        self.play_ctx(&first, &ctx, src, cx);
    }

    /// The Streams cell for a song (empty when listen counts are turned off).
    pub(super) fn stream_cell(&mut self, artist: &str, title: &str) -> Div {
        if self.eng.lib.ui.hide_listen_counts {
            return listen_cell(None, false);
        }
        let stat = self.listens.track(artist, title);
        listen_cell(stat, self.listens.waiting(artist, title))
    }

    /// Sum of the songs' streams for an album header: "1.2B streams", with "+" and a counter
    /// while some songs are still being looked up. `None` when counts are off or nothing is known.
    pub(super) fn album_streams<'a>(&mut self, songs: impl IntoIterator<Item = (&'a str, &'a str)>) -> Option<String> {
        if self.eng.lib.ui.hide_listen_counts {
            return None;
        }
        let (mut sum, mut known, mut n) = (0u64, 0usize, 0usize);
        let mut pending = false;
        for (artist, title) in songs {
            n += 1;
            if let Some(t) = self.listens.track(artist, title).and_then(|s| s.total()) {
                sum = sum.saturating_add(t);
                known += 1;
            } else if known == 0 && !pending {
                pending = self.listens.waiting(artist, title);
            }
        }
        if known == 0 {
            return pending.then(|| "Counting streams…".to_string());
        }
        let total = super::listens::compact(sum);
        Some(if known < n { format!("{total}+ streams · counted {known} of {n} songs") } else { format!("{total} streams") })
    }

    /// Square album card: lifts, glows in the cover's colour and zooms its art on hover.
    fn album_tile(&mut self, ix: usize, size: f32, cx: &mut Context<Self>) -> AnyElement {
        let (key, title, artist, first, files) = {
            let a = &self.index.albums[ix];
            (a.key.clone(), a.title.clone(), a.artist.clone(), a.files.first().cloned(), a.files.clone())
        };
        let art = first.as_deref().and_then(|f| self.thumbs.get_large(&self.eng, f)).or_else(|| first.as_deref().and_then(|f| self.thumbs.get(&self.eng, f)));
        let tint = first.as_deref().and_then(|f| self.thumbs.tint(&self.eng, f)).unwrap_or(accent_h());
        let hkey = SharedString::from(format!("alb:{key}"));
        let h = self.hover_t(&hkey);
        let group = SharedString::from(format!("alb{}{ix}", self.view_epoch));
        let src = PlayContextSource::Album { id: None, title: title.clone(), artist: artist.clone() };
        let (album_artist, album_title) = (artist.clone(), title.clone());
        let zoom = size * 0.045 * h;
        div()
            .id(SharedString::from(format!("albt-{key}")))
            .group(group.clone())
            .flex()
            .flex_col()
            .gap(px(6.))
            .w(px(size))
            .relative()
            .top(px(-4. * h))
            .rounded(px(9.)).bg(hsla(0., 0., 1., 0.12 * h))
            .cursor_pointer()
            .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                this.set_hover(hkey.clone(), *on);
                cx.notify();
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.goto_album(&album_artist, &album_title, cx)))
            .child(
                div()
                    .relative()
                    .size(px(size))
                    .rounded(px(9.))
                    .overflow_hidden()
                    .shadow(vec![
                        gpui::BoxShadow { color: hsla(0., 0., 0., 0.35), offset: gpui::point(px(0.), px(4. + 6. * h)), blur_radius: px(12. + 14. * h), spread_radius: px(0.) },
                        gpui::BoxShadow { color: tint.opacity(0.45 * h), offset: gpui::point(px(0.), px(8.)), blur_radius: px(34.), spread_radius: px(-4.) },
                    ])
                    .child(
                        div().absolute().top(px(-zoom)).left(px(-zoom)).right(px(-zoom)).bottom(px(-zoom)).child(match art {
                            Some(p) => img(p).size_full().object_fit(ObjectFit::Cover).into_any_element(),
                            None => art_placeholder_icon(size, 9., "album").into_any_element(),
                        }),
                    )
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .bg(gpui::linear_gradient(
                                180.,
                                gpui::linear_color_stop(hsla(0., 0., 0., 0.), 0.5),
                                gpui::linear_color_stop(hsla(0., 0., 0., 0.45), 1.),
                            ))
                            .opacity(h)
                            .flex()
                            .items_end()
                            .p(px(10.))
                            .child(
                                div()
                                    .id(SharedString::from(format!("albp-{key}")))
                                    .size(px(34.))
                                    .rounded_full()
                                    .bg(accent_h())
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .shadow_md()
                                    .relative()
                                    .top(px(8. * (1. - h)))
                                    .hover(|s| s.bg(accent_h().opacity(0.85)))
                                    .active(|s| s.opacity(0.7))
                                    .child(icon("play").size(px(15.)).text_color(hsla(0., 0., 1., 1.)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.play_list(files.clone(), false, src.clone(), cx);
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().truncate().text_size(px(13.)).font_weight(gpui::FontWeight::MEDIUM).when(h > 0.1, |s| s.underline()).child(SharedString::from(title)))
                    .child(self.artist_links(format!("albt-ar-{ix}"), &artist, 12., text2(), cx)),
            )
            .into_any_element()
    }

    fn artist_tile(&mut self, ix: usize, size: f32, cx: &mut Context<Self>) -> AnyElement {
        let (name, cover_file, n) = {
            let a = &self.index.artists[ix];
            (a.name.clone(), a.files.first().cloned(), a.files.len())
        };
        let photo = self.thumbs.artist(&name).or_else(|| cover_file.as_deref().and_then(|f| self.thumbs.get_large(&self.eng, f)));
        let tint = cover_file.as_deref().and_then(|f| self.thumbs.tint(&self.eng, f)).unwrap_or(accent_h());
        let hkey = SharedString::from(format!("art:{name}"));
        let h = self.hover_t(&hkey);
        let n2 = name.clone();
        div()
            .id(SharedString::from(format!("art-{ix}")))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .w(px(size))
            .relative()
            .top(px(-4. * h))
            .rounded(px(9.)).bg(hsla(0., 0., 1., 0.12 * h))
            .cursor_pointer()
            .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                this.set_hover(hkey.clone(), *on);
                cx.notify();
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.open_page(Page::Artist(n2.clone()), cx)))
            .child(
                div()
                    .size(px(size))
                    .rounded_full()
                    .overflow_hidden()
                    .shadow(vec![
                        gpui::BoxShadow { color: hsla(0., 0., 0., 0.35), offset: gpui::point(px(0.), px(4.)), blur_radius: px(12.), spread_radius: px(0.) },
                        gpui::BoxShadow { color: tint.opacity(0.5 * h), offset: gpui::point(px(0.), px(6.)), blur_radius: px(30.), spread_radius: px(0.) },
                    ])
                    .child(match photo {
                        Some(p) => img(p).size_full().rounded_full().object_fit(ObjectFit::Cover).into_any_element(),
                        None => art_placeholder_icon(size, size / 2., "mic-artist").into_any_element(),
                    }),
            )
            .child(div().max_w_full().truncate().text_size(px(13.)).font_weight(gpui::FontWeight::MEDIUM).when(h > 0.1, |s| s.underline()).child(SharedString::from(name)))
            .child(div().text_size(px(11.5)).text_color(text3()).child(if n == 1 { "1 song".to_string() } else { format!("{n} songs") }))
            .into_any_element()
    }

    /// A compact song row for album / artist / home lists.
    #[allow(clippy::too_many_arguments)]
    fn song_row(
        &mut self,
        id: &str,
        ix: usize,
        fname: &str,
        ctx: Rc<Vec<String>>,
        src: PlayContextSource,
        show_art: bool,
        show_album: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(e) = self.eng.lib.entries.get(fname).cloned() else { return div().into_any_element() };
        let playing = self.eng.player.current_file.as_deref() == Some(fname);
        let group = SharedString::from(format!("{id}g{ix}"));
        let f_play = fname.to_string();
        let f_menu = fname.to_string();
        let f_like = fname.to_string();
        let lead: AnyElement = if playing {
            self.now_playing_icon().into_any_element()
        } else if show_art {
            match self.thumbs.get(&self.eng, fname) {
                Some(p) => img(p).size(px(36.)).rounded(px(5.)).object_fit(ObjectFit::Cover).into_any_element(),
                None => art_placeholder(36., 5.).into_any_element(),
            }
        } else {
            div()
                .relative()
                .child(div().group_hover(group.clone(), |s| s.opacity(0.)).text_size(px(12.)).text_color(text3()).child(format!("{}", ix + 1)))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .opacity(0.)
                        .group_hover(group.clone(), |s| s.opacity(1.))
                        .child(icon("play").size(px(12.)).text_color(text())),
                )
                .into_any_element()
        };
        let streams = self.stream_cell(&e.artist, &e.title);
        let hidden = self.eng.lib.ui.hidden.contains(&e.filename);
        div()
            .id(SharedString::from(format!("{id}-{ix}")))
            .group(group.clone())
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(if show_art { 50. } else { 42. }))
            .mb(px(2.))
            .px(px(12.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(|s| s.bg(hover()))
            .when(e.stream.is_some(), |d| {
                let f = SharedString::from(fname.to_string());
                d.on_hover(cx.listener(move |this, on: &bool, _, cx| {
                    let file = f.clone();
                    this.hover_warm(f.clone(), *on, move |eng| eng.warm_file(&file), cx);
                }))
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.play_ctx(&f_play, &ctx, src.clone(), cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.open_ctx_menu(f_menu.clone(), ev.position, cx);
            }))
            .child(div().w(px(if show_art { 36. } else { 22. })).flex_none().flex().justify_center().child(lead))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(if playing { accent_h() } else if hidden { text3() } else { text() })
                            .child(SharedString::from(e.title.clone())),
                    )
                    .child(self.artist_links(format!("{id}-ar{ix}"), &e.artist, 12., text2(), cx)),
            )
            .when(show_album, |d| {
                d.child(div().w(gpui::relative(0.28)).flex_none().pr(px(10.)).child(self.album_link(format!("{id}-al{ix}"), &e.artist, &e.album, 12.5, text2(), cx)))
            })
            .when(e.stream.is_some(), |d| d.child(div().text_size(px(11.)).text_color(text3()).child("Online")))
            .child(streams)
            .child(
                div()
                    .id(SharedString::from(format!("{id}-lk{ix}")))
                    .w(px(20.))
                    .flex_none()
                    .when(!e.liked, |d| d.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.)))
                    .child(icon(if e.liked { "heart-fill" } else { "heart" }).size(px(13.)).text_color(if e.liked { accent_h() } else { text2() }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_like_file(&f_like, cx);
                    })),
            )
            .child(div().w(px(42.)).flex_none().flex().justify_end().text_size(px(12.)).text_color(text2()).child(if e.duration_sec > 0 { fmt_time(e.duration_sec as f64) } else { String::new() }))
            .into_any_element()
    }

    /// Apple Music-style colour wash behind a page header, taken from the artwork.
    fn tint_wash(tint: Hsla, h: f32) -> Div {
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(h))
            .bg(gpui::linear_gradient(
                180.,
                gpui::linear_color_stop(tint.opacity(0.42), 0.),
                gpui::linear_color_stop(tint.opacity(0.), 1.),
            ))
    }

    fn section(title: &str) -> Div {
        div().pt(px(12.)).pb(px(2.)).font_family(font_display()).text_size(px(20.)).font_weight(gpui::FontWeight::BOLD).child(title.to_string())
    }

    fn hero_buttons(&self, prefix: &'static str, ctx: Vec<String>, src: PlayContextSource, cx: &mut Context<Self>) -> Div {
        let (c1, c2, c3) = (ctx.clone(), ctx.clone(), ctx);
        let (s1, s2) = (src.clone(), src);
        div()
            .flex()
            .gap(px(10.))
            .pt(px(10.))
            .child(pill_button((prefix, 0usize), "play", "Play", true).on_click(cx.listener(move |this, _, _, cx| this.play_list(c1.clone(), false, s1.clone(), cx))))
            .child(pill_button((prefix, 1usize), "shuffle", "Shuffle", false).on_click(cx.listener(move |this, _, _, cx| this.play_list(c2.clone(), true, s2.clone(), cx))))
            .child(soft_button((prefix, 2usize), Some("queue"), "Add to Queue").h(px(32.)).on_click(cx.listener(move |this, _, _, cx| {
                for f in &c3 {
                    this.eng.enqueue(f, false);
                }
                this.eng.set_notice(format!("Added {} songs to the queue", c3.len()));
                cx.notify();
            })))
    }

    // ----- pages -----------------------------------------------------------

    pub(super) fn render_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.index.refresh(&self.eng);
        match self.page.clone() {
            Page::Home => self.render_home(cx),
            Page::RecentlyAdded => self.render_recent(cx),
            Page::Albums => self.render_albums(cx),
            Page::Artists => self.render_artists(cx),
            Page::Album(k) => self.render_local_album(&k, cx),
            Page::Artist(n) => self.render_local_artist(&n, cx),
            Page::Duplicates => self.render_duplicates(cx),
            Page::Engine => div().into_any_element(),
        }
    }

    fn page_header(title: &str, sub: String) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().font_family(font_display()).text_size(px(30.)).font_weight(gpui::FontWeight::BOLD).child(title.to_string()))
            .child(div().text_size(px(13.)).text_color(text2()).child(sub))
    }

    fn grid(&self) -> Div {
        div().flex().flex_wrap().gap(px(22.))
    }

    fn render_home(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let hour = {
            let secs = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let off = chrono_local_offset();
            (((secs as i64 + off) / 3600).rem_euclid(24)) as u32
        };
        let greet = match hour {
            5..=11 => "Good morning",
            12..=17 => "Good afternoon",
            _ => "Good evening",
        };
        let epoch = self.view_epoch;
        let glow = self.eng.player.current_file.clone().and_then(|f| self.thumbs.tint(&self.eng, &f)).unwrap_or(accent_h());
        let mut page = div().relative().flex().flex_col().gap(px(14.)).px(px(32.)).pt(px(34.)).pb(px(40.));
        page = page
            // Breathing glow in the song's colour (painted by the root, see `glow_slot`).
            .child(self.glow_slot(glow).absolute().top(px(-60.)).left(px(-80.)).w(px(520.)).h(px(200.)))
            .child(fade_up_delayed(Self::page_header(greet, "Listen Now".into()), ("home-h", epoch), 420, 0, 16.));

        // Pick up where you left off (only before anything plays this session).
        if self.eng.player.current_file.is_none() {
            let found = self.eng.lib.ui.session.clone().and_then(|s| self.eng.lib.entries.get(&s.file).cloned().map(|e| (s, e)));
            if let Some((sess, e)) = found {
                let art = self.thumbs.get(&self.eng, &sess.file);
                let n_q = sess.queue.len();
                let at = sess.pos;
                let card = div()
                    .id("resume")
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .p(px(12.))
                    .pr(px(18.))
                    .max_w(px(620.))
                    .rounded(px(14.))
                    .bg(hsla(0., 0., 1., 0.06))
                    .border_1()
                    .border_color(separator())
                    .cursor_pointer()
                    .hover(|s| s.bg(hsla(0., 0., 1., 0.09)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.eng.resume_session(&sess);
                        this.pending_seek = Some((sess.file.clone(), sess.pos));
                        cx.notify();
                    }))
                    .child(match art {
                        Some(p) => img(p).size(px(56.)).rounded(px(8.)).object_fit(ObjectFit::Cover).into_any_element(),
                        None => art_placeholder(56., 8.).into_any_element(),
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_size(px(11.)).font_weight(gpui::FontWeight::BOLD).text_color(accent_h()).child("PICK UP WHERE YOU LEFT OFF"))
                            .child(div().truncate().text_size(px(15.)).font_weight(gpui::FontWeight::SEMIBOLD).child(SharedString::from(e.title.clone())))
                            .child(div().truncate().text_size(px(12.)).text_color(text2()).child(format!(
                                "{} · at {}{}",
                                e.artist,
                                fmt_time(at),
                                if n_q > 0 { format!(" · {n_q} queued") } else { String::new() }
                            ))),
                    )
                    .child(div().size(px(38.)).rounded_full().bg(accent_h()).flex().items_center().justify_center().child(icon("play").size(px(16.)).text_color(hsla(0., 0., 1., 1.))));
                page = page.child(fade_up_delayed(card, ("resume-in", epoch), 420, 0, 14.));
            }
        }

        // Quick mixes
        let all: Vec<String> = self.eng.lib.entries.keys().cloned().collect();
        let mut by_plays: Vec<(u32, String)> = self.eng.lib.entries.values().map(|e| (e.play_count, e.filename.clone())).collect();
        by_plays.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let top: Vec<String> = by_plays.iter().filter(|(n, _)| *n > 0).take(50).map(|(_, f)| f.clone()).collect();
        let loved: Vec<String> = self.eng.lib.entries.values().filter(|e| e.liked).map(|e| e.filename.clone()).collect();
        let mut rediscover: Vec<(u64, String)> = self.eng.lib.entries.values().filter(|e| e.play_count > 0).map(|e| (e.last_used, e.filename.clone())).collect();
        rediscover.sort();
        let rediscover: Vec<String> = rediscover.into_iter().take(40).map(|(_, f)| f).collect();
        let mut fresh: Vec<(u64, String)> = self.index.added.iter().map(|(f, t)| (*t, f.clone())).collect();
        fresh.sort_by(|a, b| b.0.cmp(&a.0));
        let fresh: Vec<String> = fresh.into_iter().take(40).map(|(_, f)| f).collect();
        let mixes: Vec<(&str, &str, &str, Vec<String>, u32)> = vec![
            ("Shuffle All", "Everything in your library", "shuffle", all, 0xfa2d48),
            ("Heavy Rotation", "Your most played", "chart", top, 0xff9f0a),
            ("Loved Mix", "Songs you've loved", "heart-fill", loved, 0xff375f),
            ("Fresh Adds", "Newest in your library", "clock-plus", fresh, 0x30d158),
            ("Rediscover", "Played before, not lately", "refresh", rediscover, 0x64d2ff),
        ];
        let mut row = div().flex().flex_wrap().gap(px(14.));
        for (i, (name, sub, glyph, list, col)) in mixes.into_iter().enumerate() {
            if list.is_empty() {
                continue;
            }
            let c = hex(col);
            let n = list.len();
            let src = PlayContextSource::SpotifyCollection(name.to_string());
            let hk = SharedString::from(format!("mix:{i}"));
            let h = self.hover_t(&hk);
            let tile = div()
                .id(("mix", i))
                .relative()
                .top(px(-4. * h))
            .rounded(px(9.)).bg(hsla(0., 0., 1., 0.12 * h))
                .shadow(vec![gpui::BoxShadow { color: c.opacity(0.18 + 0.4 * h), offset: gpui::point(px(0.), px(6. + 6. * h)), blur_radius: px(18. + 18. * h), spread_radius: px(-4.) }])
                .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                    this.set_hover(hk.clone(), *on);
                    cx.notify();
                }))
                .flex()
                .flex_col()
                .justify_between()
                .w(px(196.))
                .h(px(112.))
                .p(px(14.))
                .rounded(px(12.))
                .cursor_pointer()
                .bg(gpui::linear_gradient(135., gpui::linear_color_stop(c.opacity(0.85), 0.), gpui::linear_color_stop(c.opacity(0.28), 1.)))
                .active(|s| s.opacity(0.85))
                .on_click(cx.listener(move |this, _, _, cx| this.play_list(list.clone(), true, src.clone(), cx)))
                .child(icon(glyph).size(px(20.)).text_color(hsla(0., 0., 1., 0.95)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().text_size(px(15.)).font_weight(gpui::FontWeight::BOLD).text_color(hsla(0., 0., 1., 1.)).child(name))
                        .child(div().text_size(px(11.5)).text_color(hsla(0., 0., 1., 0.75)).child(format!("{sub} · {n}"))),
                );
            row = row.child(fade_up_delayed(tile, ("mix-in", epoch * 16 + i), 380, i as u64 * 45, 14.));
        }
        page = page.child(row);

        // Recently played albums (from the history, newest first)
        let mut seen = std::collections::HashSet::new();
        let mut recent_albums: Vec<usize> = Vec::new();
        let mut recent_files: Vec<String> = self.eng.history.iter().rev().cloned().collect();
        if let Some(c) = self.eng.player.current_file.clone() {
            recent_files.insert(0, c);
        }
        let mut by_used: Vec<(u64, String)> = self.eng.lib.entries.values().filter(|e| e.play_count > 0).map(|e| (e.last_used, e.filename.clone())).collect();
        by_used.sort_by(|a, b| b.0.cmp(&a.0));
        recent_files.extend(by_used.into_iter().map(|(_, f)| f));
        for f in &recent_files {
            if let Some(e) = self.eng.lib.entries.get(f) {
                if let Some(&ix) = self.index.album_by_key.get(&album_key(&e.artist, &e.album)) {
                    if seen.insert(ix) {
                        recent_albums.push(ix);
                    }
                }
            }
            if recent_albums.len() >= 12 {
                break;
            }
        }
        if !recent_albums.is_empty() {
            page = page.child(Self::section("Recently Played"));
            let mut r = div().flex().gap(px(20.)).overflow_hidden();
            for (k, ix) in recent_albums.into_iter().enumerate() {
                let tile = self.album_tile(ix, 150., cx);
                r = r.child(fade_up_delayed(div().child(tile), ("rp-in", epoch * 64 + k), 380, 60 + k as u64 * 30, 12.));
            }
            page = page.child(r);
        }

        // Top songs
        let top_songs: Vec<String> = by_plays.iter().filter(|(n, _)| *n > 0).take(8).map(|(_, f)| f.clone()).collect();
        if !top_songs.is_empty() {
            page = page.child(Self::section("Your Top Songs"));
            let ctx = Rc::new(top_songs.clone());
            let mut list = div().flex().flex_col().mx(px(-12.));
            for (i, f) in top_songs.iter().enumerate() {
                list = list.child(self.song_row("home-top", i, f, ctx.clone(), PlayContextSource::SpotifyCollection("Your Top Songs".into()), true, true, cx));
            }
            page = page.child(list);
        }

        // Artists you play most
        let mut artists: Vec<usize> = (0..self.index.artists.len()).collect();
        artists.sort_by(|&a, &b| self.index.artists[b].plays.cmp(&self.index.artists[a].plays).then(self.index.artists[b].files.len().cmp(&self.index.artists[a].files.len())));
        if !artists.is_empty() {
            page = page.child(Self::section("Your Artists"));
            let mut r = div().flex().gap(px(22.)).overflow_hidden();
            for ix in artists.into_iter().take(9) {
                r = r.child(self.artist_tile(ix, 120., cx));
            }
            page = page.child(r);
        }

        // Replay card
        let plays: u64 = self.eng.lib.entries.values().map(|e| e.play_count as u64).sum();
        let mins: u64 = self.eng.lib.entries.values().map(|e| e.play_count as u64 * e.duration_sec).sum::<u64>() / 60;
        let replay = div()
            .id("replay")
            .mt(px(14.))
            .flex()
            .items_center()
            .gap(px(18.))
            .p(px(18.))
            .rounded(px(14.))
            .cursor_pointer()
            .bg(gpui::linear_gradient(120., gpui::linear_color_stop(accent_h().opacity(0.55), 0.), gpui::linear_color_stop(hex(0x5e5ce6).opacity(0.45), 1.)))
            .hover(|s| s.shadow_lg())
            .on_click(cx.listener(|this, _, _, cx| this.act(crate::ButtonAction::OpenStats, cx)))
            .child(icon("chart").size(px(30.)).text_color(hsla(0., 0., 1., 0.95)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .child(div().text_size(px(17.)).font_weight(gpui::FontWeight::BOLD).child("Replay"))
                    .child(div().text_size(px(12.5)).text_color(hsla(0., 0., 1., 0.8)).child(format!(
                        "{} plays · about {} hours of music · streaks, top artists and more",
                        crate::stats::fmt_commas(plays),
                        mins / 60
                    ))),
            )
            .child(icon("chevron-right").size(px(16.)).text_color(hsla(0., 0., 1., 0.8)));
        page = page.child(replay);
        self.scroll_page("home", page, cx).into_any_element()
    }

    fn render_recent(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut ix: Vec<usize> = (0..self.index.albums.len()).collect();
        ix.sort_by(|&a, &b| self.index.albums[b].added.cmp(&self.index.albums[a].added));
        let mut songs: Vec<(u64, String)> = self.index.added.iter().filter(|(f, _)| self.eng.lib.entries.contains_key(*f)).map(|(f, t)| (*t, f.clone())).collect();
        songs.sort_by(|a, b| b.0.cmp(&a.0));
        let songs: Vec<String> = songs.into_iter().take(40).map(|(_, f)| f).collect();
        let epoch = self.view_epoch;
        let mut page = div().flex().flex_col().gap(px(16.)).px(px(32.)).pt(px(34.)).pb(px(40.));
        page = page.child(Self::page_header("Recently Added", format!("{} albums · {} songs", self.index.albums.len(), self.eng.lib.entries.len())));
        let mut g = self.grid();
        for (k, i) in ix.into_iter().take(18).enumerate() {
            let tile = self.album_tile(i, 160., cx);
            g = g.child(fade_up_delayed(div().child(tile), ("ra-in", epoch * 64 + k), 360, k as u64 * 25, 12.));
        }
        page = page.child(g).child(Self::section("Songs"));
        let ctx = Rc::new(songs.clone());
        let mut list = div().flex().flex_col().mx(px(-12.));
        for (i, f) in songs.iter().enumerate() {
            list = list.child(self.song_row("ra-s", i, f, ctx.clone(), PlayContextSource::SpotifyCollection("Recently Added".into()), true, true, cx));
        }
        page = page.child(list);
        self.scroll_page("recent", page, cx).into_any_element()
    }

    fn render_albums(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let sort = self.album_sort;
        let ix: Vec<usize> = match sort {
            0 => self.index.albums_by_added.clone(),
            1 => self.index.albums_by_title.clone(),
            _ => self.index.albums_by_artist.clone(),
        };
        let epoch = self.view_epoch;
        let mut seg = segmented();
        for (i, label) in ["Recently Added", "Title", "Artist"].into_iter().enumerate() {
            seg = seg.child(segment(("albsort", i), label, sort == i as u8).on_click(cx.listener(move |this, _, _, cx| {
                this.album_sort = i as u8;
                this.list.reset();
                cx.notify();
            })));
        }
        let mut page = div().flex().flex_col().gap(px(18.)).px(px(32.)).pt(px(34.)).pb(px(40.));
        page = page.child(
            div()
                .flex()
                .items_end()
                .justify_between()
                .child(Self::page_header("Albums", format!("{} albums", self.index.albums.len())))
                .child(seg),
        );
        if ix.is_empty() {
            page = page.child(div().py(px(30.)).text_color(text3()).child("Songs with album info show up here."));
        } else {
            // Virtualized grid: only construct & decode album cards in the visible viewport (+1 buffer row).
            const TILE_W: f32 = 168.;
            const GAP: f32 = 22.;
            const CARD_H: f32 = 214.;
            const ROW_H: f32 = CARD_H + GAP;
            let avail_w = (self.page_w.get().max(800.) - 64.).max(TILE_W);
            let cols = ((avail_w + GAP) / (TILE_W + GAP)).floor().max(1.) as usize;
            let n_rows = (ix.len() + cols - 1) / cols;
            let off = (self.list.offset - 108.).max(0.);
            let vh = self.list.viewport.get().max(720.);
            let first_row = ((off / ROW_H).floor() as usize).saturating_sub(1).min(n_rows);
            let end_row = (((off + vh) / ROW_H).ceil() as usize + 2).min(n_rows);

            let mut grid = div().flex().flex_col();
            if first_row > 0 {
                grid = grid.child(div().h(px(first_row as f32 * ROW_H)).flex_none());
            }
            for row_idx in first_row..end_row {
                let start = row_idx * cols;
                let end = (start + cols).min(ix.len());
                let mut r = div().flex().gap(px(GAP)).h(px(CARD_H)).mb(px(GAP)).flex_none();
                for k in start..end {
                    let tile = self.album_tile(ix[k], TILE_W, cx);
                    r = r.child(fade_up_delayed(div().child(tile), ("al-in", epoch * 4096 + k), 360, (k as u64).min(24) * 22, 12.));
                }
                grid = grid.child(r);
            }
            if end_row < n_rows {
                grid = grid.child(div().h(px((n_rows - end_row) as f32 * ROW_H)).flex_none());
            }
            page = page.child(grid);
        }
        self.scroll_page("albums", page, cx).into_any_element()
    }

    fn render_artists(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut ix: Vec<usize> = (0..self.index.artists.len()).collect();
        let liked: Vec<bool> = self.index.artists.iter().map(|a| self.eng.is_artist_liked(&a.name)).collect();
        ix.sort_by(|&a, &b| liked[b].cmp(&liked[a]).then_with(|| self.index.artists[a].name_lower.cmp(&self.index.artists[b].name_lower)));
        let epoch = self.view_epoch;
        let following = liked.iter().filter(|l| **l).count();
        let mut page = div().flex().flex_col().gap(px(18.)).px(px(32.)).pt(px(34.)).pb(px(40.));
        page = page.child(Self::page_header(
            "Artists",
            format!("{} artists{}", self.index.artists.len(), if following > 0 { format!(" · following {following}") } else { String::new() }),
        ));
        if !ix.is_empty() {
            // Virtualized grid: only construct & decode artist cards in the visible viewport (+1 buffer row).
            const TILE_W: f32 = 132.;
            const GAP: f32 = 26.;
            const CARD_H: f32 = 186.;
            const ROW_H: f32 = CARD_H + GAP;
            let avail_w = (self.page_w.get().max(800.) - 64.).max(TILE_W);
            let cols = ((avail_w + GAP) / (TILE_W + GAP)).floor().max(1.) as usize;
            let n_rows = (ix.len() + cols - 1) / cols;
            let off = (self.list.offset - 108.).max(0.);
            let vh = self.list.viewport.get().max(720.);
            let first_row = ((off / ROW_H).floor() as usize).saturating_sub(1).min(n_rows);
            let end_row = (((off + vh) / ROW_H).ceil() as usize + 2).min(n_rows);

            let mut grid = div().flex().flex_col();
            if first_row > 0 {
                grid = grid.child(div().h(px(first_row as f32 * ROW_H)).flex_none());
            }
            for row_idx in first_row..end_row {
                let start = row_idx * cols;
                let end = (start + cols).min(ix.len());
                let mut r = div().flex().gap(px(GAP)).h(px(CARD_H)).mb(px(GAP)).flex_none();
                for k in start..end {
                    let tile = self.artist_tile(ix[k], TILE_W, cx);
                    r = r.child(fade_up_delayed(div().child(tile), ("ar-in", epoch * 4096 + k), 360, (k as u64).min(24) * 20, 12.));
                }
                grid = grid.child(r);
            }
            if end_row < n_rows {
                grid = grid.child(div().h(px((n_rows - end_row) as f32 * ROW_H)).flex_none());
            }
            page = page.child(grid);
        }
        self.scroll_page("artists", page, cx).into_any_element()
    }

    pub(super) fn render_local_album(&mut self, key: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(al) = self.index.album(key) else {
            return self.missing_page("This album is no longer in your library.", cx);
        };
        let (title, artist, files) = (al.title.clone(), al.artist.clone(), al.files.clone());
        let first = files.first().cloned().unwrap_or_default();
        let cover = self.thumbs.get_hero(&self.eng, &first).or_else(|| self.thumbs.get_large(&self.eng, &first));
        let total: u64 = files.iter().filter_map(|f| self.eng.lib.entries.get(f)).map(|e| e.duration_sec).sum();
        let my_plays: u32 = files.iter().filter_map(|f| self.eng.lib.entries.get(f)).map(|e| e.play_count).sum();
        let world = if self.eng.lib.ui.hide_listen_counts { None } else { self.listens.album(&artist, &title).and_then(|s| s.describe()) };
        let songs: Vec<(String, String)> = files.iter().filter_map(|f| self.eng.lib.entries.get(f)).map(|e| (e.artist.clone(), e.title.clone())).collect();
        let streams = self.album_streams(songs.iter().map(|(a, t)| (a.as_str(), t.as_str())));
        let mut meta = vec![if files.len() == 1 { "1 song".to_string() } else { format!("{} songs", files.len()) }, format!("{} min", (total + 30) / 60)];
        if my_plays > 0 {
            meta.push(format!("you played {my_plays}×"));
        }
        let src = PlayContextSource::Album { id: None, title: title.clone(), artist: artist.clone() };
        let (a2, t2) = (artist.clone(), title.clone());
        let hero = div()
            .flex()
            .items_end()
            .gap(px(28.))
            .child(
                div().size(px(230.)).flex_none().rounded(px(10.)).overflow_hidden().shadow_lg().child(match cover {
                    Some(p) => img(p).size_full().rounded(px(10.)).object_fit(ObjectFit::Cover).into_any_element(),
                    None => art_placeholder_icon(230., 10., "album").into_any_element(),
                }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(6.))
                    .child(div().text_size(px(11.)).font_weight(gpui::FontWeight::BOLD).text_color(text3()).child(if files.len() <= 3 { "SINGLE / EP" } else { "ALBUM" }))
                    .child(div().font_family(font_display()).text_size(px(34.)).line_height(px(40.)).font_weight(gpui::FontWeight::BOLD).child(SharedString::from(title.clone())))
                    .child(self.artist_links("la-artist", &artist, 18., accent_h(), cx))
                    .child(div().text_size(px(12.5)).text_color(text2()).child(SharedString::from(meta.join("  ·  "))))
                    .when_some(streams, |d, s| d.child(super::pages::streams_badge(s)))
                    .when_some(world, |d, w| d.child(div().flex().items_center().gap(px(6.)).text_size(px(12.)).text_color(text3()).child(icon("headphones").size(px(12.)).text_color(text3())).child(SharedString::from(w))))
                    .child(
                        self.hero_buttons("la-b", files.clone(), src.clone(), cx).child(
                            soft_button("la-full", Some("external"), "Full Album").h(px(32.)).on_click(cx.listener(move |this, _, _, cx| {
                                this.page = Page::Engine;
                                this.eng.open_album_by_name(&a2, &t2);
                                cx.notify();
                            })),
                        ),
                    ),
            );
        let ctx = Rc::new(files.clone());
        let mut list = div().flex().flex_col().mx(px(-12.)).child(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .h(px(28.))
                .mx(px(12.))
                .mb(px(4.))
                .border_b_1()
                .border_color(separator())
                .text_size(px(11.5))
                .text_color(text3())
                .child(div().w(px(22.)).flex_none().flex().justify_center().child("#"))
                .child(div().flex_1().child("Title"))
                .child(streams_header())
                .child(div().w(px(20.)).flex_none())
                .child(div().w(px(42.)).flex_none().flex().justify_end().child(icon("clock").size(px(12.)).text_color(text3()))),
        );
        for (i, f) in files.iter().enumerate() {
            list = list.child(self.song_row("la-s", i, f, ctx.clone(), src.clone(), false, false, cx));
        }
        // More by this artist
        let more: Vec<usize> = self
            .index
            .artist(&artist)
            .map(|a| a.albums.iter().copied().filter(|&i| self.index.albums[i].key != key).collect())
            .unwrap_or_default();
        let tint = self.thumbs.tint(&self.eng, &first).unwrap_or(accent_h());
        let epoch = self.view_epoch;
        let mut page = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(24.))
            .px(px(32.))
            .pt(px(34.))
            .pb(px(40.))
            .child(Self::tint_wash(tint, 480.))
            .child(fade_up_delayed(hero, ("la-hero", epoch), 420, 0, 18.))
            .child(fade_up_delayed(list, ("la-list", epoch), 420, 90, 14.));
        if !more.is_empty() {
            page = page.child(Self::section(&format!("More by {artist}")));
            let mut g = self.grid();
            for i in more.into_iter().take(12) {
                g = g.child(self.album_tile(i, 150., cx));
            }
            page = page.child(g);
        }
        self.scroll_page("lalbum", page, cx).into_any_element()
    }

    /// Fetches the artist's popular songs once per session for the library artist page.
    fn load_top_online(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.top_online.contains_key(name) { return; }
        self.top_online.insert(name.to_owned(), None);
        let artist = name.to_owned();
        let query = artist.clone();
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = bg.spawn(async move { crate::artist::artist_top_tracks(&query) }).await;
            let _ = this.update(cx, |p, cx| {
                let tracks = result
                    .or_else(|| p.eng.meta_cache.get_artist(&artist, None).map(|a| a.top_tracks.clone()).filter(|t| !t.is_empty()));
                if let Some(t) = &tracks {
                    let covers = t.iter().filter_map(|t| t.cover_url.as_ref().map(|u| (format!("url:{u}"), u.clone()))).collect();
                    p.eng.prime_thumbs(covers);
                }
                p.top_online.insert(artist, tracks);
                cx.notify();
            });
        }).detach();
    }

    pub(super) fn load_catalog(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.catalogs.contains_key(name) { return; }
        self.catalogs.insert(name.to_owned(), None);
        let artist = name.to_owned();
        let query = artist.clone();
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = bg.spawn(async move { crate::artist::artist_releases(&query) }).await;
            let _ = this.update(cx, |p, cx| {
                let releases = result.or_else(|| p.eng.meta_cache.get_artist(&artist, None).map(|p| p.albums.clone())).unwrap_or_default();
                // Singles can run into the hundreds: only the row on the artist's page.
                let mut singles = 0;
                let covers = releases.iter()
                    .filter(|a| a.record_type != "single" || { singles += 1; singles <= 12 })
                    .filter_map(|a| a.cover_url.as_ref().map(|u| (format!("url:{u}"), u.clone()))).collect();
                p.eng.prime_thumbs(covers);
                p.catalogs.insert(artist, Some(releases));
                cx.notify();
            });
        }).detach();
    }

    /// One of the artist's popular songs in the Top Songs grid: saved songs play from the
    /// library, the rest stream on click.
    #[allow(clippy::too_many_arguments)]
    fn top_song_tile(
        &mut self,
        ix: usize,
        tr: &crate::downloader::SpotifyTrackSpec,
        file: Option<&str>,
        ctx: Rc<Vec<String>>,
        src: PlayContextSource,
        last_in_col: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let playing = file.is_some_and(|f| self.eng.player.current_file.as_deref() == Some(f));
        let art = match file.and_then(|f| self.thumbs.get(&self.eng, f)).or_else(|| tr.cover_url.as_deref().and_then(|u| self.eng.thumbs.get(&format!("url:{u}")).cloned())) {
            Some(p) => img(p).size_full().rounded(px(5.)).object_fit(ObjectFit::Cover).into_any_element(),
            None => art_placeholder(44., 5.).into_any_element(),
        };
        let spec = crate::Job::from_spec(tr, None);
        let getting = file.is_none()
            && (self.eng.jobs.iter().any(|j| j.same_recording(&spec)) || self.eng.active_job.as_ref().is_some_and(|j| j.same_recording(&spec)));
        let streams = if self.eng.lib.ui.hide_listen_counts { None } else { self.listens.track(&tr.artist, &tr.title).and_then(|s| s.cell().0) };
        let group = SharedString::from(format!("lar-ts{ix}"));
        let file_owned = file.map(str::to_string);
        let mut job = spec;
        job.play = true;
        let right_job = job.clone();
        let (warm_file, warm_job) = (file_owned.clone(), job.clone());
        let warm_key = SharedString::from(format!("lar-ts:{}", tr.title));
        let sub = if getting { "Getting…".to_string() } else { tr.album.clone() };
        div()
            .id(("lar-ts", ix))
            .group(group.clone())
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(58.))
            .px(px(8.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(|s| s.bg(hover()))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| match &file_owned {
                Some(f) => this.play_ctx(f, &ctx, src.clone(), cx),
                None => {
                    this.eng.request_track(job.clone());
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Right, self.remote_click(right_job, cx))
            .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                let (file, job) = (warm_file.clone(), warm_job.clone());
                this.hover_warm(warm_key.clone(), *on, move |eng| match &file {
                    Some(f) => eng.warm_file(f),
                    None => eng.warm_job(&job),
                }, cx);
            }))
            .child(
                div()
                    .relative()
                    .size(px(44.))
                    .flex_none()
                    .child(art)
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(hsla(0., 0., 0., 0.45))
                            .when(!playing, |d| d.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.)))
                            .child(if playing { self.now_playing_icon().into_any_element() } else { icon("play").size(px(15.)).text_color(text()).into_any_element() }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .justify_center()
                    .when(!last_in_col, |d| d.border_b_1().border_color(separator()))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.5))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(if playing { accent_h() } else { text() })
                            .child(SharedString::from(tr.title.clone())),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(text2())
                            .child(div().flex_1().min_w_0().truncate().child(SharedString::from(sub)))
                            .when_some(streams, |d, s| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_none()
                                        .items_center()
                                        .gap(px(4.))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .child(icon("headphones").size(px(10.)).text_color(text3()))
                                        .child(SharedString::from(s)),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }

    /// "Latest Release" card next to Top Songs.
    fn latest_release(&self, a: &crate::artist::AlbumSummary, cx: &mut Context<Self>) -> AnyElement {
        let cover = a.cover_url.as_deref().and_then(|u| self.eng.thumbs.get(&format!("url:{u}")).cloned());
        let (id, title) = (a.id, a.title.clone());
        let kind = match a.record_type.as_str() {
            "ep" => "EP".to_string(),
            "single" => "Single".to_string(),
            "compile" => "Compilation".to_string(),
            _ => "Album".to_string(),
        };
        let songs = match a.track_count {
            0 => String::new(),
            1 => " · 1 song".to_string(),
            n => format!(" · {n} songs"),
        };
        div()
            .id("lar-latest")
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(8.))
            .w(px(LATEST_W))
            .cursor_pointer()
            .group("lar-latest")
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.eng.view == View::Album {
                    this.open_page(Page::Engine, cx);
                }
                this.eng.open_album_by_id(id, &title);
                cx.notify();
            }))
            .child(Self::section("Latest Release").pt(px(0.)))
            .child(
                div()
                    .size(px(LATEST_W))
                    .rounded(px(10.))
                    .shadow_lg()
                    .child(match cover {
                        Some(p) => img(p).size_full().rounded(px(10.)).object_fit(ObjectFit::Cover).into_any_element(),
                        None => art_placeholder_icon(LATEST_W, 10., "album").into_any_element(),
                    }),
            )
            .child(div().text_size(px(11.)).font_weight(gpui::FontWeight::BOLD).text_color(text3()).child(SharedString::from(a.release_year.clone())))
            .child(div().truncate().text_size(px(14.)).font_weight(gpui::FontWeight::SEMIBOLD).group_hover("lar-latest", |s| s.underline()).child(SharedString::from(a.title.clone())))
            .child(div().text_size(px(12.)).text_color(text2()).child(format!("{kind}{songs}")))
            .into_any_element()
    }

    /// A section title with a "See All" link on the right.
    fn section_see_all(&self, title: &str, id: &'static str, name: &str, cx: &mut Context<Self>) -> Div {
        let n = name.to_string();
        div().flex().items_end().justify_between().child(Self::section(title)).child(
            div()
                .id(id)
                .pb(px(4.))
                .text_size(px(13.))
                .text_color(accent_h())
                .cursor_pointer()
                .hover(|s| s.underline())
                .child("See All")
                .on_click(cx.listener(move |this, _, _, cx| this.goto_artist_online(&n, cx))),
        )
    }

    /// Which of the artist's top songs are already saved. Matching scans the library, so the
    /// answer is kept until the library or the top list changes.
    fn top_saved(&mut self, name: &str, top: &[crate::downloader::SpotifyTrackSpec]) -> Vec<Option<String>> {
        let sig = (self.eng.lib.entries.len(), top.len());
        if let Some((s, rows)) = self.top_saved.get(name) {
            if *s == sig {
                return rows.clone();
            }
        }
        let rows: Vec<Option<String>> = top.iter().map(|tr| self.eng.find_saved(&crate::Job::from_spec(tr, None))).collect();
        self.top_saved.insert(name.to_string(), (sig, rows.clone()));
        self.eng.warm_top(top);
        rows
    }

    /// Full-bleed photo header with the name over it, like Apple Music's artist pages.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn artist_banner(
        &self,
        id: &'static str,
        name: &str,
        photo: Option<std::path::PathBuf>,
        tint: Hsla,
        on_play: Option<Box<dyn Fn(&mut Self, &mut Context<Self>) + 'static>>,
        cx: &mut Context<Self>,
    ) -> Div {
        let h = (self.page_w.get().max(600.) * 0.36).clamp(250., 400.);
        let base: Hsla = bg().into();
        let play = on_play.map(|f| {
            div()
                .id((id, 1usize))
                .size(px(54.))
                .flex_none()
                .rounded_full()
                .bg(accent_h())
                .flex()
                .items_center()
                .justify_center()
                .shadow_lg()
                .cursor_pointer()
                .hover(|s| s.bg(accent_h().opacity(0.85)))
                .active(|s| s.opacity(0.7))
                .child(icon("play").size(px(22.)).text_color(hsla(0., 0., 1., 1.)))
                .on_click(cx.listener(move |this, _, _, cx| f(this, cx)))
        });
        div()
            .relative()
            .w_full()
            .h(px(h))
            .overflow_hidden()
            .bg(tint.opacity(0.55))
            .when_some(photo, |d, p| d.child(img(p).absolute().top_0().left_0().size_full().object_fit(ObjectFit::Cover)))
            // Darken towards the page below and behind the name so it always reads.
            .child(
                div().absolute().top_0().left_0().size_full().bg(gpui::linear_gradient(
                    180.,
                    gpui::linear_color_stop(hsla(0., 0., 0., 0.), 0.35),
                    gpui::linear_color_stop(base, 1.),
                )),
            )
            .child(
                div().absolute().top_0().left_0().size_full().bg(gpui::linear_gradient(
                    90.,
                    gpui::linear_color_stop(hsla(0., 0., 0., 0.35), 0.),
                    gpui::linear_color_stop(hsla(0., 0., 0., 0.), 0.55),
                )),
            )
            .child(
                div()
                    .absolute()
                    .left(px(32.))
                    .right(px(32.))
                    .bottom(px(20.))
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .children(play)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(font_display())
                            .text_size(px(52.))
                            .line_height(px(62.))
                            .font_weight(gpui::FontWeight::EXTRA_BOLD)
                            .text_color(hsla(0., 0., 1., 1.))
                            .child(SharedString::from(name.to_string())),
                    ),
            )
    }

    fn render_local_artist(&mut self, name: &str, cx: &mut Context<Self>) -> AnyElement {
        self.load_catalog(name, cx);
        self.load_top_online(name, cx);
        let Some(ar) = self.index.artist(name) else {
            return self.missing_page("No songs by this artist in your library.", cx);
        };
        let name = ar.name.clone();
        let name_norm = crate::names::norm(&name);
        let lib_albums = ar.albums.clone();
        let mut files = ar.files.clone();
        files.sort_by_cached_key(|f| self.eng.lib.entries.get(f).map(|e| e.title.to_lowercase()).unwrap_or_default());
        let photo = self.thumbs.artist(&name).or_else(|| {
            files
                .first()
                .and_then(|f| self.thumbs.get_hero(&self.eng, f).or_else(|| self.thumbs.get_large(&self.eng, f)))
        });
        let following = self.eng.is_artist_liked(&name);
        let (plays, secs) = files
            .iter()
            .filter_map(|f| self.eng.lib.entries.get(f))
            .fold((0u32, 0u64), |(p, s), e| (p + e.play_count, s + e.play_count as u64 * e.duration_sec));
        let src = PlayContextSource::Artist { name: name.clone(), spotify_id: None };
        let tint = files.first().and_then(|f| self.thumbs.tint(&self.eng, f)).unwrap_or(accent_h());
        let epoch = self.view_epoch;
        let page_w = self.page_w.get().max(600.);
        let inner_w = page_w - 64.;

        // ---- header ---------------------------------------------------------------------
        let (play_files, play_src) = (files.clone(), src.clone());
        let banner = self.artist_banner(
            "lar-banner",
            &name,
            photo,
            tint,
            Some(Box::new(move |this: &mut Self, cx: &mut Context<Self>| this.play_list(play_files.clone(), false, play_src.clone(), cx))),
            cx,
        );
        let mut meta = vec![if files.len() == 1 { "1 song in your library".to_string() } else { format!("{} songs in your library", files.len()) }];
        if !lib_albums.is_empty() {
            meta.push(if lib_albums.len() == 1 { "1 album".into() } else { format!("{} albums", lib_albums.len()) });
        }
        if plays > 0 {
            meta.push(format!("you played {plays}× · {}", crate::stats::fmt_listen_duration(secs as f64)));
        }
        let (shuffle_files, shuffle_src, queue_files, n_follow, n_online) = (files.clone(), src.clone(), files.clone(), name.clone(), name.clone());
        let actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .child(pill_button("lar-shuffle", "shuffle", "Shuffle", true).on_click(cx.listener(move |this, _, _, cx| this.play_list(shuffle_files.clone(), true, shuffle_src.clone(), cx))))
            .child(
                pill_button("lar-follow", if following { "check" } else { "plus" }, if following { "Following" } else { "Follow" }, false).on_click(cx.listener(move |this, _, _, cx| {
                    let n = n_follow.clone();
                    this.eng.edit(|lib| {
                        if let Some(i) = lib.liked_artists.iter().position(|a| crate::names::same_artist(&a.name, &n)) {
                            lib.liked_artists.remove(i);
                        } else {
                            lib.liked_artists.push(crate::cache::LikedArtist { name: n.clone(), spotify_id: None, image_url: None });
                        }
                    });
                    cx.notify();
                })),
            )
            .child(soft_button("lar-queue", Some("queue"), "Add to Queue").h(px(32.)).on_click(cx.listener(move |this, _, _, cx| {
                for f in &queue_files {
                    this.eng.enqueue(f, false);
                }
                this.eng.set_notice(format!("Added {} songs to the queue", queue_files.len()));
                cx.notify();
            })))
            .child(soft_button("lar-online", Some("external"), "Full Discography").h(px(32.)).on_click(cx.listener(move |this, _, _, cx| this.goto_artist_online(&n_online, cx))))
            .child(div().flex_1())
            .child(div().text_size(px(12.5)).text_color(text2()).child(SharedString::from(meta.join("  ·  "))));

        let page_y = self.lar_page_y.clone();
        let mut page = div()
            .relative()
            .flex()
            .flex_col()
            .pb(px(48.))
            .child(
                gpui::canvas(move |b, _, _| page_y.set(f32::from(b.origin.y)), |_, _, _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_0(),
            )
            .child(fade_up_delayed(banner, ("lar-banner", epoch), 420, 0, 10.));
        let mut body = div().flex().flex_col().gap(px(26.)).px(px(32.)).pt(px(14.));
        body = body.child(fade_up_delayed(actions, ("lar-actions", epoch), 420, 60, 10.));

        // ---- latest release + top songs --------------------------------------------------
        let releases = self.catalogs.get(&name).and_then(Option::as_ref).cloned();
        let latest = releases.as_ref().and_then(|r| r.first().cloned());
        let show_latest = latest.is_some() && inner_w >= LATEST_W + 32. + 300.;
        let online = self.top_online.get(&name).cloned().flatten().filter(|t| !t.is_empty());
        let top: Vec<(crate::downloader::SpotifyTrackSpec, Option<String>)> = match online {
            Some(list) => {
                let list: Vec<_> = list.into_iter().take(12).collect();
                let saved = self.top_saved(&name, &list);
                list.into_iter().zip(saved).collect()
            }
            None => {
                // Offline: your most played songs by them.
                let mut mine = files.clone();
                mine.sort_by_key(|f| std::cmp::Reverse(self.eng.lib.entries.get(f).map(|e| e.play_count).unwrap_or(0)));
                mine.into_iter()
                    .take(8)
                    .filter_map(|f| {
                        let e = self.eng.lib.entries.get(&f)?;
                        let spec = crate::downloader::SpotifyTrackSpec {
                            title: e.title.clone(),
                            artist: e.artist.clone(),
                            album: e.album.clone(),
                            duration_sec: e.duration_sec,
                            cover_url: None,
                        };
                        Some((spec, Some(f)))
                    })
                    .collect()
            }
        };
        let mut top_row = div().flex().gap(px(32.)).items_start();
        if show_latest {
            if let Some(a) = &latest {
                top_row = top_row.child(self.latest_release(a, cx));
            }
        }
        if !top.is_empty() {
            let avail = if show_latest { inner_w - LATEST_W - 32. } else { inner_w };
            let cols = ((avail + 24.) / (300. + 24.)).floor().clamp(1., 3.) as usize;
            let per_col = top.len().div_ceil(cols).min(if cols == 1 { 6 } else { 4 });
            let shown = (per_col * cols).min(top.len());
            let ctx = Rc::new(top.iter().filter_map(|(_, f)| f.clone()).collect::<Vec<_>>());
            let mut grid = div().flex().gap(px(24.));
            for c in 0..cols {
                let mut col = div().flex().flex_col().flex_1().min_w_0();
                for r in 0..per_col {
                    let i = c * per_col + r;
                    if i >= shown {
                        break;
                    }
                    let last = r + 1 == per_col || i + 1 == shown;
                    let (tr, f) = top[i].clone();
                    col = col.child(self.top_song_tile(i, &tr, f.as_deref(), ctx.clone(), src.clone(), last, cx));
                }
                grid = grid.child(col);
            }
            top_row = top_row.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(8.))
                    .child(Self::section(if self.top_online.get(&name).cloned().flatten().is_some_and(|t| !t.is_empty()) { "Top Songs" } else { "Your Top Songs" }).pt(px(0.)))
                    .child(div().mx(px(-8.)).child(grid)),
            );
        }
        body = body.child(fade_up_delayed(top_row, ("lar-top", epoch), 420, 110, 12.));

        // ---- discography -----------------------------------------------------------------
        let per_row = (((inner_w + 22.) / (168. + 22.)).floor() as usize).max(1);
        let records = releases.unwrap_or_default();
        let albums: Vec<_> = records.iter().filter(|a| matches!(a.record_type.as_str(), "album" | "compile")).cloned().collect();
        let singles: Vec<_> = records.iter().filter(|a| matches!(a.record_type.as_str(), "ep" | "single")).cloned().collect();
        if !albums.is_empty() {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(if albums.len() > per_row * 2 { self.section_see_all("Albums", "lar-all-albums", &name, cx) } else { Self::section("Albums") })
                    .child(self.album_grid("lar-albums", &albums[..albums.len().min(per_row * 2)], cx)),
            );
        }
        if !singles.is_empty() {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(if singles.len() > per_row { self.section_see_all("Singles & EPs", "lar-all-singles", &name, cx) } else { Self::section("Singles & EPs") })
                    .child(self.album_grid("lar-singles", &singles[..singles.len().min(per_row)], cx)),
            );
        }
        if records.is_empty() && !lib_albums.is_empty() {
            let mut g = self.grid();
            for &i in lib_albums.iter().take(per_row * 2) {
                g = g.child(self.album_tile(i, 160., cx));
            }
            let title = if self.catalogs.get(&name).is_some_and(Option::is_none) { "Loading albums…" } else { "Albums in Your Library" };
            body = body.child(div().flex().flex_col().gap(px(10.)).child(Self::section(title)).child(g));
        }

        // Albums by others that this artist is on.
        let mut appears: Vec<usize> = Vec::new();
        for f in &files {
            let Some(e) = self.eng.lib.entries.get(f) else { continue };
            if let Some(&ix) = self.index.album_by_key.get(&album_key(&e.artist, &e.album)) {
                if crate::names::norm(&self.index.albums[ix].artist) != name_norm && !appears.contains(&ix) {
                    appears.push(ix);
                }
            }
            if appears.len() >= per_row {
                break;
            }
        }
        if !appears.is_empty() {
            let mut g = self.grid();
            for i in appears {
                g = g.child(self.album_tile(i, 160., cx));
            }
            body = body.child(div().flex().flex_col().gap(px(10.)).child(Self::section("Appears On")).child(g));
        }

        // People they make music with, from the credits in your library.
        let mut collabs: HashMap<usize, usize> = HashMap::new();
        for f in &files {
            let Some(e) = self.eng.lib.entries.get(f) else { continue };
            for (other, link) in split_artists(&e.artist) {
                let n = crate::names::norm(other.trim());
                if !link || n.is_empty() || n == name_norm {
                    continue;
                }
                if let Some(&ix) = self.index.artist_by_norm.get(&n) {
                    *collabs.entry(ix).or_default() += 1;
                }
            }
        }
        if !collabs.is_empty() {
            let mut by_count: Vec<(usize, usize)> = collabs.into_iter().collect();
            by_count.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            let fit = (((inner_w + 26.) / (132. + 26.)).floor() as usize).max(1);
            let mut r = div().flex().gap(px(26.));
            for (ix, _) in by_count.into_iter().take(fit) {
                r = r.child(self.artist_tile(ix, 132., cx));
            }
            body = body.child(div().flex().flex_col().gap(px(12.)).child(Self::section("Featured Artists")).child(r));
        }

        // ---- every saved song, built only around the visible part ------------------------
        const ROW: f32 = 52.;
        let n = files.len();
        let list_top = self.lar_list_top.get();
        let off = self.list.offset;
        let vh = self.list.viewport.get().max(600.);
        let first = ((((off - list_top) / ROW).floor() - 6.).max(0.) as usize).min(n);
        let last = ((((off + vh - list_top) / ROW).ceil() + 6.).max(0.) as usize).clamp(first, n);
        let (page_y, top_cell) = (self.lar_page_y.clone(), self.lar_list_top.clone());
        let probe = gpui::canvas(
            move |b, window, _| {
                let y = f32::from(b.origin.y) - page_y.get();
                if (y - top_cell.get()).abs() > 0.5 {
                    top_cell.set(y);
                    // The rows built this frame assumed the old position: build again.
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_0();
        let ctx = Rc::new(files.clone());
        let mut list = div().relative().flex().flex_col().mx(px(-12.)).child(probe);
        if first > 0 {
            list = list.child(div().flex_none().h(px(first as f32 * ROW)));
        }
        for i in first..last {
            list = list.child(self.song_row("lar-all", i, &files[i], ctx.clone(), src.clone(), true, true, cx));
        }
        if last < n {
            list = list.child(div().flex_none().h(px((n - last) as f32 * ROW)));
        }
        let cols = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(28.))
            .px(px(12.))
            .mx(px(-12.))
            .border_b_1()
            .border_color(separator())
            .text_size(px(11.5))
            .text_color(text3())
            .child(div().w(px(36.)).flex_none())
            .child(div().flex_1().min_w_0().child("Title"))
            .child(div().w(gpui::relative(0.28)).flex_none().child("Album"))
            .child(streams_header())
            .child(div().w(px(20.)).flex_none())
            .child(div().w(px(42.)).flex_none().flex().justify_end().child(icon("clock").size(px(12.)).text_color(text3())));
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(Self::section(&format!("Songs in Your Library · {n}")))
                .child(cols)
                .child(list),
        );
        page = page.child(body);
        self.scroll_page("lartist", page, cx).into_any_element()
    }

    fn render_duplicates(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut groups: HashMap<String, Vec<String>> = HashMap::new();
        for e in self.eng.lib.entries.values() {
            let key = format!("{}\u{1f}{}", crate::names::norm(&first_artist(&e.artist)), crate::names::title_key(&e.title, &e.artist));
            groups.entry(key).or_default().push(e.filename.clone());
        }
        let mut dups: Vec<Vec<String>> = groups.into_values().filter(|g| g.len() > 1).collect();
        for g in &mut dups {
            g.sort();
        }
        dups.sort_by_key(|g| self.eng.lib.entries.get(&g[0]).map(|e| e.title.to_lowercase()).unwrap_or_default());
        let n: usize = dups.iter().map(|g| g.len() - 1).sum();
        let mut page = div().flex().flex_col().gap(px(14.)).px(px(32.)).pt(px(34.)).pb(px(40.));
        page = page.child(Self::page_header(
            "Duplicates",
            if dups.is_empty() { "No duplicates found".into() } else { format!("{} songs saved more than once · {n} extra copies · right-click a copy to delete it", dups.len()) },
        ));
        for (gi, g) in dups.iter().enumerate() {
            let ctx = Rc::new(g.clone());
            let mut list = div().flex().flex_col().mx(px(-12.)).pb(px(8.)).border_b_1().border_color(separator());
            for (i, f) in g.iter().enumerate() {
                let size = std::fs::metadata(self.eng.dir.join(f)).map(|m| m.len()).unwrap_or(0);
                list = list.child(
                    div()
                        .flex()
                        .items_center()
                        .child(div().flex_1().min_w_0().child(self.song_row(&format!("dup{gi}"), i, f, ctx.clone(), PlayContextSource::SpotifyCollection("Duplicates".into()), true, true, cx)))
                        .child(div().w(px(150.)).flex_none().truncate().text_size(px(11.)).text_color(text3()).child(format!("{:.1} MB · {}", size as f64 / 1e6, f.rsplit('.').next().unwrap_or("").to_uppercase()))),
                );
            }
            page = page.child(list);
        }
        self.scroll_page("dups", page, cx).into_any_element()
    }

    fn missing_page(&mut self, msg: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let page = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.))
            .pt(px(120.))
            .text_color(text2())
            .child(icon("note").size(px(36.)).text_color(text3()))
            .child(msg)
            .child(soft_button("missing-back", Some("chevron-left"), "Back").on_click(cx.listener(|this, _, _, cx| this.nav_back(cx))));
        self.scroll_page("missing", page, cx).into_any_element()
    }
}

/// Size of the "Latest Release" card on artist pages.
const LATEST_W: f32 = 220.;

/// Width of the Streams column in every song list.
pub(super) const STREAM_W: f32 = 84.;

/// "Streams" column title, aligned with [`listen_cell`].
pub(super) fn streams_header() -> Div {
    div().w(px(STREAM_W)).flex_none().flex().justify_end().pr(px(10.)).child("Streams")
}

/// Worldwide listens for a row: "12M" with a headphones mark, a small popularity meter
/// (Deezer rank only), or faint dots while the lookup runs.
pub(super) fn listen_cell(stat: Option<super::listens::Stat>, waiting: bool) -> Div {
    let cell = div().w(px(STREAM_W)).flex_none().flex().items_center().justify_end().gap(px(5.)).pr(px(10.));
    let Some(stat) = stat else {
        return cell.when(waiting, |d| d.text_size(px(12.)).text_color(text3().opacity(0.5)).child("···"));
    };
    match stat.cell() {
        (Some(label), _) => cell
            .text_size(px(12.5))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(text2())
            .child(icon("headphones").size(px(11.)).text_color(text3()))
            .child(SharedString::from(label)),
        (None, pop) if pop > 0. => {
            let mut bars = div().flex().items_end().gap(px(2.)).h(px(10.));
            for k in 0..5 {
                let on = pop * 5. > k as f32 + 0.25;
                bars = bars.child(div().w(px(3.)).h(px(3. + k as f32 * 1.75)).rounded(px(1.)).bg(if on { text2() } else { hsla(0., 0., 1., 0.12) }));
            }
            cell.child(bars)
        }
        _ => cell,
    }
}

/// Local UTC offset in seconds (from `date`, cached), for the greeting.
fn chrono_local_offset() -> i64 {
    use std::sync::OnceLock;
    static OFF: OnceLock<i64> = OnceLock::new();
    *OFF.get_or_init(|| {
        crate::proc::cmd("date")
            .arg("+%z")
            .output()
            .ok()
            .and_then(|o| {
                let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
                let sign = if s.starts_with('-') { -1 } else { 1 };
                let d = s.trim_start_matches(['+', '-']);
                let h: i64 = d.get(0..2)?.parse().ok()?;
                let m: i64 = d.get(2..4)?.parse().ok()?;
                Some(sign * (h * 3600 + m * 60))
            })
            .unwrap_or(0)
    })
}

#[cfg(test)]
mod tests {
    use super::split_artists;

    #[test]
    fn splits_credits_into_links() {
        let p = split_artists("Yeat, Drake & Future feat. Kodak");
        let links: Vec<_> = p.iter().filter(|(_, l)| *l).map(|(t, _)| t.as_str()).collect();
        assert_eq!(links, ["Yeat", "Drake", "Future", "Kodak"]);
        assert_eq!(p.iter().map(|(t, _)| t.as_str()).collect::<String>(), "Yeat, Drake & Future feat. Kodak");
        assert_eq!(split_artists("Lil Uzi Vert").len(), 1);
        // Letters whose lower case is longer must not shift the cuts.
        assert_eq!(split_artists("İİ Feat. Ünal").len(), 3);
    }
}
