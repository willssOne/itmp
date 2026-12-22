//! Home: the song you left off on (or are playing) as a full-width header in its cover's
//! colours, then mixes, albums, songs and artists from the library. Shelves are sized to fit
//! the page exactly and turn with arrows, so nothing is cut off at the edge.

use std::{
    collections::HashSet,
    hash::{Hash, Hasher},
    rc::Rc,
    time::Duration,
};

use gpui::{div, hsla, img, prelude::*, px, Animation, AnimationExt as _, AnyElement, ClickEvent, Context, Div, Focusable as _, Hsla, MouseButton, ObjectFit, SharedString, Stateful};

use super::{browse::album_key, browse::first_artist, fade_up, style::*, Player};
use crate::{cache::SavedSession, cache::TrackEntry, ButtonAction, PlayContextSource};

/// Space between the page's edge and its content.
const PAD: f32 = 32.;
/// Space between two tiles of a shelf.
const GAP: f32 = 20.;

/// How many mixes there are at most.
const MIXES: usize = 5;

const SHELF_MIXES: usize = 0;
const SHELF_ALBUMS: usize = 1;
const SHELF_ARTISTS: usize = 2;

/// What the page shows changes only when one of these does.
#[derive(Clone, PartialEq, Default)]
struct Sig {
    library: (usize, u64),
    plays: u64,
    last_used: u64,
    loved: usize,
    covers: usize,
    history: usize,
    hero: Option<String>,
}

struct Mix {
    name: &'static str,
    sub: String,
    files: Vec<String>,
    /// Songs whose covers are stacked on the tile, front first.
    covers: Vec<String>,
}

struct HomeData {
    mixes: Vec<Mix>,
    /// Indices into `LibIndex::albums`.
    albums: Vec<usize>,
    /// The albums were played before (else they're the newest ones).
    albums_played: bool,
    /// Most played songs with their play counts.
    top: Rc<Vec<String>>,
    /// Indices into `LibIndex::artists`, most played first.
    artists: Vec<usize>,
    plays: u64,
    hours: u64,
}

#[derive(Default)]
pub(super) struct HomeState {
    data: Option<(Sig, Rc<HomeData>)>,
    /// `view_epoch` the data was made in: one visit to the page.
    visit: u64,
    /// Page each shelf is turned to.
    pages: [usize; 3],
    /// Which way a shelf was last turned: 1 forward, -1 back, 0 not yet.
    turned: f32,
}

impl HomeState {
    pub fn reset_shelves(&mut self) {
        self.pages = [0; 3];
        self.turned = 0.;
    }
}

/// How a shelf fills `width`: tiles per page and the tile size that leaves no gap at the end.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fit {
    cols: usize,
    tile: f32,
}

fn fit(width: f32, target: f32, max_cols: usize) -> Fit {
    let cols = (((width + GAP) / (target + GAP)).round() as usize).clamp(2, max_cols.max(2));
    Fit { cols, tile: ((width - GAP * (cols - 1) as f32) / cols as f32).floor() }
}

/// The items on `page` of a shelf. The last page is always full, so it never ends in a hole.
fn page_range(n: usize, cols: usize, page: usize) -> std::ops::Range<usize> {
    let start = (page * cols).min(n.saturating_sub(cols));
    start..(start + cols).min(n)
}

fn page_count(n: usize, cols: usize) -> usize {
    n.div_ceil(cols.max(1)).max(1)
}

/// Songs with the same artwork: the album, else the cover file.
fn cover_id(e: &TrackEntry) -> Option<String> {
    let cover = e.cover.as_ref()?;
    Some(if e.album.trim().is_empty() { cover.clone() } else { album_key(&e.artist, &e.album) })
}

/// A cover file this small holds next to nothing: an all-black or all-white sleeve, which on
/// top of a stack looks like it failed to load.
const PLAIN_COVER: u64 = 12 * 1024;

/// What the mixes drawn so far show, so the next one looks different.
#[derive(Default)]
struct Shown {
    covers: HashSet<String>,
    /// The same picture saved with several songs has the same size every time.
    sizes: HashSet<u64>,
    /// Artists on top of a stack.
    leads: HashSet<String>,
}

/// Up to three songs of `files` to show a mix with, by descending preference: a new artist on
/// top, different artists, covers no other mix shows and that aren't plain, any other cover.
fn pick_covers<'a>(files: impl Iterator<Item = &'a TrackEntry> + Clone, shown: &mut Shown, size: impl Fn(&TrackEntry) -> u64) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let (mut ids, mut sizes, mut artists) = (HashSet::new(), HashSet::new(), HashSet::new());
    for strict in (0..=3).rev() {
        for e in files.clone() {
            if out.len() == 3 || (strict == 3 && !out.is_empty()) {
                break;
            }
            let Some(id) = cover_id(e) else { continue };
            let artist = crate::names::norm(&first_artist(&e.artist));
            if ids.contains(&id)
                || (strict >= 1 && shown.covers.contains(&id))
                || (strict >= 2 && artists.contains(&artist))
                || (strict >= 3 && shown.leads.contains(&artist))
            {
                continue;
            }
            // Looked up last: it asks the file system.
            let bytes = size(e);
            if sizes.contains(&bytes) || (strict >= 1 && (bytes < PLAIN_COVER || shown.sizes.contains(&bytes))) {
                continue;
            }
            if out.is_empty() {
                shown.leads.insert(artist.clone());
            }
            ids.insert(id);
            sizes.insert(bytes);
            artists.insert(artist);
            out.push(e.filename.clone());
        }
    }
    shown.covers.extend(ids);
    shown.sizes.extend(sizes);
    out
}

pub(super) fn count_songs(n: usize) -> String {
    if n == 1 { "1 song".into() } else { format!("{} songs", crate::stats::fmt_commas(n as u64)) }
}

/// White or see-through button for use on top of artwork.
fn hero_button(id: &'static str, glyph: &'static str, label: &'static str, primary: bool) -> Stateful<Div> {
    let (fill, fg) = if primary { (hsla(0., 0., 1., 0.96), hsla(0., 0., 0.08, 1.)) } else { (hsla(0., 0., 1., 0.14), text()) };
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .h(px(38.))
        .px(px(20.))
        .rounded_full()
        .bg(fill)
        .cursor_pointer()
        .hover(move |s| s.bg(fill.opacity(if primary { 0.85 } else { 1.5 })))
        .active(move |s| s.opacity(0.75))
        .text_size(px(13.5))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(fg)
        .child(icon(glyph).size(px(13.)).text_color(fg))
        .child(label)
}

/// What the header's song is doing.
enum Hero {
    /// Playing or paused.
    Current,
    /// Where the last session stopped.
    Resume(SavedSession),
    /// Nothing to resume: the newest song.
    Newest,
}

impl Player {
    pub(super) fn render_home(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.eng.lib.entries.is_empty() {
            return self.render_welcome(cx);
        }
        let page_w = match self.page_w.get() {
            // Not measured yet; the probe below asks for a second frame.
            w if w < 1. => 900.,
            w => w,
        };
        let w = page_w - PAD * 2.;

        let hero = self.home_hero_song();
        let data = self.home_data(hero.as_ref().map(|h| h.0.as_str()));
        let mut body = div().flex().flex_col().gap(px(34.)).px(px(PAD)).pt(px(26.));

        if data.mixes.len() > 1 {
            // All five fit side by side on most pages. Fewer keep that size instead of growing.
            let f = fit(w, 168., MIXES);
            let f = if f.cols < data.mixes.len() { fit(w, 136., MIXES) } else { f };
            let mut row = div().flex().gap(px(GAP));
            for i in page_range(data.mixes.len(), f.cols, self.home_page(SHELF_MIXES, data.mixes.len(), f.cols)) {
                row = row.child(self.mix_tile(i, &data, f.tile, cx));
            }
            body = body.child(self.shelf("Mixes", SHELF_MIXES, data.mixes.len(), f.cols, row, cx));
        }

        if !data.albums.is_empty() {
            let f = fit(w, 168., usize::MAX);
            let mut row = div().flex().gap(px(GAP));
            for i in page_range(data.albums.len(), f.cols, self.home_page(SHELF_ALBUMS, data.albums.len(), f.cols)) {
                row = row.child(self.album_tile(data.albums[i], f.tile, cx));
            }
            let title = if data.albums_played { "Recently Played" } else { "Recently Added" };
            body = body.child(self.shelf(title, SHELF_ALBUMS, data.albums.len(), f.cols, row, cx));
        }

        if !data.top.is_empty() {
            let cols = ((w / 340.).floor() as usize).clamp(1, 3).min(data.top.len());
            let rows = data.top.len().min(if cols == 1 { 6 } else { cols * 4 }).div_ceil(cols);
            // What's left of a column for the title: minus the cover, the play count and the gaps.
            let title_w = (w + 16. - GAP * (cols - 1) as f32) / cols as f32 - 16. - 44. - 12. - 12. - 66.;
            let mut grid = div().flex().gap(px(GAP)).mx(px(-8.));
            for c in 0..cols {
                let mut col = div().flex().flex_col().flex_1().min_w_0();
                for i in (c * rows..(c + 1) * rows).take_while(|i| *i < data.top.len()) {
                    col = col.child(self.top_row(i, data.top.clone(), title_w, cx));
                }
                grid = grid.child(col);
            }
            let replay = div()
                .flex()
                .items_center()
                .gap(px(12.))
                .when(w > 480., |d| {
                    d.child(div().text_size(px(12.5)).text_color(text2()).child(format!(
                        "{} plays, {} hours",
                        crate::stats::fmt_commas(data.plays),
                        crate::stats::fmt_commas(data.hours)
                    )))
                })
                .child(soft_button("home-replay", Some("chart"), "Replay").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::OpenStats, cx))));
            body = body.child(div().flex().flex_col().gap(px(10.)).child(Self::home_title("Your Top Songs").child(replay)).child(grid));
        }

        if !data.artists.is_empty() {
            let f = fit(w, 128., usize::MAX);
            let mut row = div().flex().gap(px(GAP));
            for i in page_range(data.artists.len(), f.cols, self.home_page(SHELF_ARTISTS, data.artists.len(), f.cols)) {
                row = row.child(self.artist_tile(data.artists[i], f.tile, cx));
            }
            body = body.child(self.shelf("Your Artists", SHELF_ARTISTS, data.artists.len(), f.cols, row, cx));
        }

        let measured = self.page_w.clone();
        let page = div()
            .relative()
            .flex()
            .flex_col()
            .pb(px(48.))
            .child(
                // Tiles are sized from last frame's width: draw again when that was wrong.
                gpui::canvas(
                    move |b, window, _| {
                        let now = f32::from(b.size.width);
                        if (now - page_w).abs() > 0.5 {
                            measured.set(now);
                            window.request_animation_frame();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .h_0(),
            )
            .when_some(hero, |d, (file, state)| d.child(self.home_hero(&file, state, w, cx)))
            .child(fade_up(body, ("home-body", self.view_epoch), 420, 14.));
        self.scroll_page("home", page, cx).into_any_element()
    }

    // ----- header ------------------------------------------------------------------------

    /// The song in the header, and why it's there.
    fn home_hero_song(&self) -> Option<(String, Hero)> {
        let lib = &self.eng.lib;
        if let Some(f) = self.eng.player.current_file.as_ref().filter(|f| lib.entries.contains_key(*f)) {
            return Some((f.clone(), Hero::Current));
        }
        if let Some(s) = lib.ui.session.as_ref().filter(|s| lib.entries.contains_key(&s.file)) {
            return Some((s.file.clone(), Hero::Resume(s.clone())));
        }
        let newest = self.index.added.iter().filter(|(f, _)| lib.entries.contains_key(*f)).max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))?;
        Some((newest.0.clone(), Hero::Newest))
    }

    fn home_hero(&mut self, file: &str, state: Hero, w: f32, cx: &mut Context<Self>) -> AnyElement {
        let Some(e) = self.eng.lib.entries.get(file).cloned() else { return div().into_any_element() };
        let art_px = if w >= 560. { 208. } else { 132. };
        let backdrop = self.thumbs.backdrop(&self.eng, file);
        let art = self.thumbs.get_hero(&self.eng, file).or_else(|| self.thumbs.get_large(&self.eng, file)).or_else(|| self.thumbs.get(&self.eng, file));
        let tint = self.thumbs.tint(&self.eng, file);
        let has_cover = e.cover.is_some();
        let base: Hsla = bg().into();

        // Long titles get smaller type and a second line instead of being cut.
        let small = w < 560.;
        let info_w = w - art_px - if small { 18. } else { 30. };
        // No room for a second button next to the first.
        let tight = info_w < 250.;
        let title_px = match e.title.chars().count() {
            0..=24 => if small { 28. } else { 46. },
            25..=44 => if small { 22. } else { 34. },
            _ => if small { 19. } else { 26. },
        };

        let mut info = div().flex().items_center().gap(px(12.)).h(px(18.)).text_size(px(13.)).text_color(hsla(0., 0., 1., 0.72));
        let mut buttons = div().flex().flex_wrap().items_center().gap(px(10.));
        match state {
            Hero::Current => {
                let playing = self.is_playing();
                let next = self.eng.queue.front().or(self.eng.upcoming.front()).and_then(|f| self.eng.lib.entries.get(f));
                info = info.when_some(next, |d, n| d.child(div().min_w_0().truncate().child(SharedString::from(format!("Next: {} by {}", n.title, n.artist)))));
                buttons = buttons
                    .child(
                        hero_button("hero-toggle", if playing { "pause" } else { "play" }, if playing { "Pause" } else { "Play" }, true)
                            .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::PlayPause, cx))),
                    )
                    .when(!tight, |d| d.child(hero_button("hero-full", "expand", "Full Player", false).on_click(cx.listener(|this, _, _, cx| this.open_full_player(true, cx)))));
            }
            Hero::Resume(sess) => {
                let dur = e.duration_sec as f64;
                let mut said = if dur > 0. { format!("{} of {}", fmt_time(sess.pos), fmt_time(dur)) } else { format!("Stopped at {}", fmt_time(sess.pos)) };
                if !sess.queue.is_empty() && info_w > 460. {
                    said = format!("{said}, {} queued", count_songs(sess.queue.len()));
                }
                info = info
                    .when(dur > 0., |d| {
                        let done = (sess.pos / dur).clamp(0., 1.) as f32;
                        d.child(
                            div().w(px((info_w - 96.).clamp(40., 220.))).h(px(4.)).flex_none().rounded_full().bg(hsla(0., 0., 1., 0.22)).child(
                                div().h_full().w(gpui::relative(done)).rounded_full().bg(hsla(0., 0., 1., 0.92)),
                            ),
                        )
                    })
                    .child(SharedString::from(said));
                // An online song takes a moment to get going.
                let starting = self.eng.play_when_ready.is_some();
                let (again, warm) = (sess.clone(), file.to_string());
                buttons = buttons
                    .child(
                        hero_button("hero-resume", "play", if starting { "Starting…" } else { "Resume" }, true)
                            .when(e.stream.is_some(), |d| {
                                d.on_hover(cx.listener(move |this, on: &bool, _, cx| {
                                    let f = warm.clone();
                                    this.hover_warm("hero-resume".into(), *on, move |eng| eng.warm_file(&f), cx);
                                }))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.eng.resume_session(&sess);
                                this.pending_seek = Some((sess.file.clone(), sess.pos));
                                cx.notify();
                            })),
                    )
                    .when(!tight, |d| {
                        d.child(hero_button("hero-restart", "refresh", "Start Over", false).on_click(cx.listener(move |this, _, _, cx| {
                            this.eng.resume_session(&again);
                            cx.notify();
                        })))
                    });
            }
            Hero::Newest => {
                info = info.child("The newest song in your library");
                let f = file.to_string();
                buttons = buttons.child(hero_button("hero-play", "play", "Play", true).on_click(cx.listener(move |this, _, _, cx| {
                    this.eng.play_filename(&f, true);
                    cx.notify();
                })));
                if self.eng.lib.entries.len() > 1 && !tight {
                    buttons = buttons.child(hero_button("hero-shuffle", "shuffle", "Shuffle All", false).on_click(cx.listener(|this, _, _, cx| {
                        let all = this.eng.lib.entries.keys().cloned().collect();
                        this.play_list(all, true, PlayContextSource::SpotifyCollection("Shuffle All".into()), cx);
                    })));
                }
            }
        }

        let mut by = div()
            .flex()
            .items_center()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .child(self.artist_links("hero-ar", &e.artist, 16., hsla(0., 0., 1., 0.86), cx).flex_none());
        if !e.album.trim().is_empty() && !small {
            by = by
                .child(div().flex_none().px(px(8.)).text_size(px(16.)).text_color(hsla(0., 0., 1., 0.5)).child("from"))
                .child(self.album_link("hero-al", &e.artist, &e.album, 16., hsla(0., 0., 1., 0.86), cx));
        }

        let menu_file = file.to_string();
        let content = div()
            .id("hero-song")
            .relative()
            .flex()
            .items_end()
            .gap(px(if small { 18. } else { 30. }))
            .px(px(PAD))
            .pt(px(50.))
            .pb(px(30.))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.open_ctx_menu(menu_file.clone(), ev.position, cx);
            }))
            .child(
                div()
                    .size(px(art_px))
                    .flex_none()
                    .rounded(px(10.))
                    .shadow(vec![gpui::BoxShadow { color: hsla(0., 0., 0., 0.45), offset: gpui::point(px(0.), px(14.)), blur_radius: px(36.), spread_radius: px(-6.) }])
                    .child(match art {
                        Some(p) => img(p).size_full().rounded(px(10.)).object_fit(ObjectFit::Cover).into_any_element(),
                        None => art_placeholder(art_px, 10.).into_any_element(),
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_family(font_display())
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_size(px(title_px))
                            .line_height(px((title_px * 1.12_f32).round()))
                            .line_clamp(2)
                            .text_color(hsla(0., 0., 1., 1.))
                            .child(SharedString::from(e.title.clone())),
                    )
                    .child(by.mt(px(6.)))
                    .child(info.mt(px(18.)))
                    .child(buttons.mt(px(16.))),
            );

        div()
            .relative()
            .w_full()
            // The blurred cover (its average colour until that's ready), melting into the page.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom(px(-60.))
                    .overflow_hidden()
                    .when(has_cover, |d| d.when_some(tint, |d, t| d.bg(t.opacity(0.2))))
                    .when_some(backdrop, |d, p| {
                        d.child(
                            div().absolute().top_0().left_0().size_full().child(img(p).size_full().object_fit(ObjectFit::Cover)).with_animation(
                                SharedString::from(format!("hero-bd-{file}")),
                                Animation::new(Duration::from_millis(anim_ms(600))),
                                |el, t| el.opacity(t * 0.8),
                            ),
                        )
                    })
                    .child(div().absolute().top_0().left_0().size_full().bg(gpui::linear_gradient(
                        180.,
                        gpui::linear_color_stop(base.opacity(0.26), 0.),
                        gpui::linear_color_stop(base, 1.),
                    ))),
            )
            .child(content)
            .into_any_element()
    }

    // ----- shelves -----------------------------------------------------------------------

    fn home_title(title: &'static str) -> Div {
        div().flex().items_center().justify_between().h(px(30.)).child(
            div().font_family(font_display()).text_size(px(20.)).font_weight(gpui::FontWeight::BOLD).child(title),
        )
    }

    /// The page a shelf is on, kept in range when the window or the library changes.
    fn home_page(&self, shelf: usize, n: usize, cols: usize) -> usize {
        self.home.pages[shelf].min(page_count(n, cols) - 1)
    }

    /// A titled row of tiles, with arrows when there are more than fit.
    fn shelf(&mut self, title: &'static str, shelf: usize, n: usize, cols: usize, row: Div, cx: &mut Context<Self>) -> Div {
        let (page, pages) = (self.home_page(shelf, n, cols), page_count(n, cols));
        let arrow = |id: &'static str, glyph: &'static str, to: Option<usize>, dir: f32, cx: &mut Context<Self>| {
            let b = icon_button((id, shelf), glyph, 14., if to.is_some() { text() } else { text3().opacity(0.5) });
            match to {
                Some(to) => b.on_click(cx.listener(move |this, _, _, cx| {
                    this.home.pages[shelf] = to;
                    this.home.turned = dir;
                    cx.notify();
                })),
                None => b.cursor_default(),
            }
        };
        let dir = slide(self.home.turned * 36.);
        let head = Self::home_title(title).when(pages > 1, |d| {
            d.child(
                div()
                    .flex()
                    .gap(px(2.))
                    .mr(px(-6.))
                    .child(arrow("shelf-back", "chevron-left", page.checked_sub(1), -1., cx))
                    .child(arrow("shelf-on", "chevron-right", (page + 1 < pages).then_some(page + 1), 1., cx)),
            )
        });
        div().flex().flex_col().gap(px(12.)).child(head).child(row.relative().with_animation(
            ("shelf-row", shelf * 1000 + page),
            Animation::new(Duration::from_millis(anim_ms(320))).with_easing(gpui::ease_out_quint()),
            move |el, t| el.opacity(t).left(px((1. - t) * dir)),
        ))
    }

    /// A mix drawn as a stack of the covers in it; hovering fans the stack out.
    fn mix_tile(&mut self, i: usize, data: &Rc<HomeData>, w: f32, cx: &mut Context<Self>) -> AnyElement {
        let mix = &data.mixes[i];
        let key = SharedString::from(format!("mix:{i}"));
        let h = self.hover_t(&key);
        let front = (w * 0.76).round();
        let spare = w - front;
        let mut stack = div().relative().w(px(w)).h(px(front)).flex_none();
        for k in (0..mix.covers.len().max(1)).rev() {
            let size = (front * [1., 0.85, 0.7][k]).round();
            // How far this cover's right edge peeks out past the front one.
            let peek = spare * [0., 0.42 + 0.1 * h, 0.84 + 0.16 * h][k];
            let shade = [0., 0.38, 0.62][k] * (1. - 0.45 * h);
            let art = mix.covers.get(k).and_then(|f| self.thumbs.get_large(&self.eng, f).or_else(|| self.thumbs.get(&self.eng, f)));
            stack = stack.child(
                div()
                    .absolute()
                    .left(px(front + peek - size))
                    .top(px((front - size) / 2.))
                    .size(px(size))
                    .rounded(px(8.))
                    .shadow(vec![gpui::BoxShadow { color: hsla(0., 0., 0., 0.5), offset: gpui::point(px(3.), px(3.)), blur_radius: px(12.), spread_radius: px(-2.) }])
                    .child(match art {
                        Some(p) => img(p).size_full().rounded(px(8.)).object_fit(ObjectFit::Cover).into_any_element(),
                        None => art_placeholder(size, 8.).into_any_element(),
                    })
                    .child(div().absolute().top_0().left_0().size_full().rounded(px(8.)).border_1().border_color(hsla(0., 0., 1., 0.07)).bg(hsla(0., 0., 0., shade))),
            );
        }
        stack = stack.child(
            div()
                .absolute()
                .left(px(10.))
                .bottom(px(10. - 6. * (1. - h)))
                .size(px(36.))
                .rounded_full()
                .bg(accent_h())
                .flex()
                .items_center()
                .justify_center()
                .shadow_md()
                .opacity(h)
                .child(icon("shuffle").size(px(15.)).text_color(hsla(0., 0., 1., 1.))),
        );
        let data = data.clone();
        div()
            .id(("mix", i))
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(10.))
            .w(px(w))
            .cursor_pointer()
            .active(|s| s.opacity(0.8))
            .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                this.set_hover(key.clone(), *on);
                cx.notify();
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                let m = &data.mixes[i];
                this.play_list(m.files.clone(), true, PlayContextSource::SpotifyCollection(m.name.into()), cx);
            }))
            .child(stack)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .whitespace_nowrap()
                    .child(div().text_size(px(14.)).font_weight(gpui::FontWeight::SEMIBOLD).child(ellipsize(mix.name, w, 14., cx)))
                    .child(div().text_size(px(12.)).text_color(text2()).child(ellipsize(&mix.sub, w, 12., cx))),
            )
            .into_any_element()
    }

    /// One of your most played songs, with how often you've played it.
    fn top_row(&mut self, i: usize, top: Rc<Vec<String>>, title_w: f32, cx: &mut Context<Self>) -> AnyElement {
        let file = top[i].clone();
        let Some(e) = self.eng.lib.entries.get(&file).cloned() else { return div().into_any_element() };
        let playing = self.eng.player.current_file.as_deref() == Some(file.as_str());
        let group = SharedString::from(format!("home-top{i}"));
        let art = match self.thumbs.get(&self.eng, &file) {
            Some(p) => img(p).size_full().rounded(px(5.)).object_fit(ObjectFit::Cover).into_any_element(),
            None => art_placeholder(44., 5.).into_any_element(),
        };
        let (menu, warm) = (file.clone(), file.clone());
        div()
            .id(("home-top", i))
            .group(group.clone())
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(58.))
            .px(px(8.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(|s| s.bg(hover()))
            .when(e.stream.is_some(), |d| {
                d.on_hover(cx.listener(move |this, on: &bool, _, cx| {
                    let f = warm.clone();
                    this.hover_warm(SharedString::from(warm.clone()), *on, move |eng| eng.warm_file(&f), cx);
                }))
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.play_ctx(&file, &top, PlayContextSource::SpotifyCollection("Your Top Songs".into()), cx);
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.open_ctx_menu(menu.clone(), ev.position, cx);
            }))
            .child(
                div().relative().size(px(44.)).flex_none().child(art).child(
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
                        .when(!playing, |d| d.opacity(0.).group_hover(group, |s| s.opacity(1.)))
                        .child(if playing { self.now_playing_icon().into_any_element() } else { icon("play").size(px(15.)).text_color(text()).into_any_element() }),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .whitespace_nowrap()
                            .text_size(px(13.5))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(if playing { accent_h() } else { text() })
                            .child(ellipsize(&e.title, title_w, 13.5, cx)),
                    )
                    .child(self.artist_links(format!("home-top-ar{i}"), &e.artist, 12., text2(), cx)),
            )
            .child(
                div()
                    .w(px(66.))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .whitespace_nowrap()
                    .text_size(px(12.))
                    .text_color(text2())
                    .child(if e.play_count == 1 { "1 play".to_string() } else { format!("{} plays", crate::stats::fmt_commas(e.play_count as u64)) }),
            )
            .into_any_element()
    }

    // ----- contents ----------------------------------------------------------------------

    /// Everything below the header, worked out again only when the library or your plays change.
    fn home_data(&mut self, hero: Option<&str>) -> Rc<HomeData> {
        let lib = &self.eng.lib.entries;
        let mut sig = Sig { library: self.index.sig(), history: self.eng.history.len(), hero: hero.map(str::to_string), ..Default::default() };
        for e in lib.values() {
            sig.plays += e.play_count as u64;
            sig.last_used = sig.last_used.max(e.last_used);
            sig.loved += e.liked as usize;
            sig.covers += e.cover.is_some() as usize;
        }
        if let Some((s, d)) = &self.home.data {
            if *s == sig {
                return d.clone();
            }
        }

        let mut by_plays: Vec<&TrackEntry> = lib.values().filter(|e| e.play_count > 0).collect();
        by_plays.sort_by(|a, b| b.play_count.cmp(&a.play_count).then(a.filename.cmp(&b.filename)));
        let mut by_used = by_plays.clone();
        by_used.sort_by(|a, b| b.last_used.cmp(&a.last_used).then(a.filename.cmp(&b.filename)));
        let mut loved: Vec<&TrackEntry> = lib.values().filter(|e| e.liked).collect();
        loved.sort_by(|a, b| b.play_count.cmp(&a.play_count).then(a.filename.cmp(&b.filename)));
        let added = |e: &TrackEntry| self.index.added.get(&e.filename).copied().unwrap_or(0);
        let mut fresh: Vec<&TrackEntry> = lib.values().collect();
        fresh.sort_by(|a, b| added(b).cmp(&added(a)).then(a.filename.cmp(&b.filename)));
        // Shuffled, but the same way all day, so the stack doesn't change on every visit.
        let day = crate::cache::now_ts() / 86_400;
        let mut all: Vec<&TrackEntry> = lib.values().collect();
        all.sort_by_cached_key(|e| {
            let mut h = std::hash::DefaultHasher::new();
            (day, &e.filename).hash(&mut h);
            h.finish()
        });

        // Mixes that would just repeat a small library, or hold hardly anything, are left out.
        let total = all.len();
        let top50 = by_plays.iter().take(50).copied().collect::<Vec<_>>();
        let forgotten = by_used.iter().rev().take(40).copied().collect::<Vec<_>>();
        let new40 = fresh.iter().take(40).copied().collect::<Vec<_>>();
        let rows: [_; MIXES] = [
            ("Shuffle All", format!("All {}", count_songs(total)), all, total >= 2),
            ("Heavy Rotation", format!("Your {} most played", top50.len()), top50, by_plays.len() >= 5),
            ("Loved Mix", count_songs(loved.len()), loved, true),
            ("Fresh Adds", "Your newest songs".to_string(), new40, total > 40),
            ("Rediscover", "Not played lately".to_string(), forgotten, by_plays.len() > 40),
        ];
        let size = |e: &TrackEntry| e.cover.as_ref().and_then(|c| std::fs::metadata(self.eng.dir.join(c)).ok()).map_or(0, |m| m.len());
        let mut shown = Shown::default();
        if let Some(e) = hero.and_then(|f| lib.get(f)) {
            shown.covers.extend(cover_id(e));
            shown.sizes.insert(size(e));
            shown.leads.insert(crate::names::norm(&first_artist(&e.artist)));
        }
        let mut mixes: Vec<Mix> = rows
            .into_iter()
            .filter(|(_, _, list, show)| *show && list.len() >= 2)
            .map(|(name, sub, list, _)| Mix { name, sub, covers: Vec::new(), files: list.iter().map(|e| e.filename.clone()).collect() })
            .collect();
        // Starting a song changes the plays and the header. What's on the page stays put until the
        // next visit all the same, instead of moving away under the pointer.
        let before = self.home.data.as_ref().filter(|(s, _)| self.home.visit == self.view_epoch as u64 && s.library == sig.library).map(|(_, d)| d.clone());
        // "Shuffle All" can show any cover, so it picks last.
        for m in mixes.iter_mut().rev() {
            if let Some(old) = before.as_ref().and_then(|b| b.mixes.iter().find(|o| o.name == m.name && o.covers.len() == 3)) {
                m.covers = old.covers.clone();
                continue;
            }
            m.covers = pick_covers(m.files.iter().filter_map(|f| lib.get(f)), &mut shown, size);
        }

        // Albums by when they were last heard; the header already shows the current one.
        let album_of = |f: &str| lib.get(f).and_then(|e| self.index.album_by_key.get(&album_key(&e.artist, &e.album))).copied();
        let in_hero = hero.and_then(album_of);
        let mut seen: HashSet<usize> = in_hero.into_iter().collect();
        let recent = self.eng.history.iter().rev().map(String::as_str).chain(by_used.iter().map(|e| e.filename.as_str()));
        let mut albums: Vec<usize> = recent.filter_map(album_of).filter(|ix| seen.insert(*ix)).take(18).collect();
        let mut albums_played = !albums.is_empty();
        if !albums_played {
            albums = self.index.albums_by_added.iter().copied().take(18).collect();
        }
        if let Some(b) = before.filter(|b| !b.albums.is_empty()) {
            (albums, albums_played) = (b.albums.clone(), b.albums_played);
        }

        let mut artists: Vec<usize> = (0..self.index.artists.len()).collect();
        artists.sort_by(|&a, &b| {
            let (a, b) = (&self.index.artists[a], &self.index.artists[b]);
            b.plays.cmp(&a.plays).then(b.files.len().cmp(&a.files.len())).then(a.name_lower.cmp(&b.name_lower))
        });
        artists.truncate(24);

        let data = Rc::new(HomeData {
            mixes,
            albums,
            albums_played,
            top: Rc::new(by_plays.iter().take(12).map(|e| e.filename.clone()).collect()),
            artists,
            plays: sig.plays,
            hours: lib.values().map(|e| e.play_count as u64 * e.duration_sec).sum::<u64>() / 3600,
        });
        self.home.visit = self.view_epoch as u64;
        self.home.data = Some((sig, data.clone()));
        data
    }

    // ----- first start -------------------------------------------------------------------

    /// Home before there's any music: the ways to get some.
    fn render_welcome(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let row = |id: &'static str, glyph: &'static str, title: &'static str, detail: &'static str| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(18.))
                .px(px(16.))
                .py(px(14.))
                .rounded(px(12.))
                .cursor_pointer()
                .hover(|s| s.bg(hover()))
                .active(|s| s.bg(selected()))
                .child(icon(glyph).size(px(20.)).text_color(accent_h()))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .child(div().text_size(px(15.)).font_weight(gpui::FontWeight::SEMIBOLD).child(title))
                        .child(div().text_size(px(13.)).text_color(text2()).child(detail)),
                )
                .child(icon("chevron-right").size(px(14.)).text_color(text3()))
        };
        let ways = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .mx(px(-16.))
            .child(row("start-search", "search", "Search for a song", "Find songs, albums and artists from YouTube Music and SoundCloud").on_click(cx.listener(
                |this, _, window, cx| {
                    window.focus(&this.search.focus_handle(cx));
                    cx.notify();
                },
            )))
            .child(
                row("start-link", "link", "Import a playlist", "Paste a Spotify, YouTube or SoundCloud link")
                    .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::Import, cx))),
            )
            .child(row("start-folder", "inbox", "Add a folder", "Copy in music that's already on this computer").on_click(cx.listener(|_, _, _, cx| {
                let rx = cx.prompt_for_paths(gpui::PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
                cx.spawn(async move |this, cx| {
                    let Ok(Ok(Some(paths))) = rx.await else { return };
                    let Some(p) = paths.first().map(|p| p.display().to_string()) else { return };
                    let _ = this.update(cx, |this, cx| {
                        this.eng.start_smart_import(p);
                        cx.notify();
                    });
                })
                .detach();
            })));
        let content = div()
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(520.))
            // Spelled out because gpui takes a bare "pear-music.svg" for a web address.
            .child(img(gpui::ImageSource::Resource(gpui::Resource::Embedded("pear-music.svg".into()))).size(px(88.)).ml(px(-3.)))
            .child(
                div()
                    .mt(px(26.))
                    .font_family(font_display())
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_size(px(38.))
                    .line_height(px(44.))
                    .child("Add your first song"),
            )
            .child(div().mt(px(8.)).mb(px(26.)).text_size(px(15.)).line_height(px(22.)).text_color(text2()).child("Everything you play or import shows up here."))
            .child(ways);
        let vh = self.list.viewport.get().max(420.);
        let page = div()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .min_h(px(vh))
            .px(px(PAD + 16.))
            .pt(px(40.))
            .pb(px(60.))
            // Breathing glow behind the logo (painted by the root, see `glow_slot`).
            .child(self.glow_slot(accent_h()).absolute().top(px(-80.)).left(px(-60.)).right(px(-60.)).h(px(200.)))
            .child(fade_up(content, ("welcome", self.view_epoch), 420, 14.));
        self.scroll_page("home", page, cx).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelves_fill_the_page_exactly() {
        for w in [260., 612., 772., 1144., 1900.] {
            let f = fit(w, 168., usize::MAX);
            let used = f.tile * f.cols as f32 + GAP * (f.cols - 1) as f32;
            assert!(used <= w && w - used < f.cols as f32, "{w}: {f:?}");
        }
        assert_eq!(fit(1144., 168., 5).cols, 5);
    }

    #[test]
    fn last_shelf_page_is_full() {
        assert_eq!(page_count(12, 5), 3);
        assert_eq!(page_range(12, 5, 0), 0..5);
        assert_eq!(page_range(12, 5, 2), 7..12);
        // Fewer items than fit: everything on one page.
        assert_eq!(page_count(3, 5), 1);
        assert_eq!(page_range(3, 5, 0), 0..3);
    }

    fn song(file: &str, artist: &str, album: &str) -> TrackEntry {
        serde_json::from_value(serde_json::json!({
            "filename": file, "title": file, "artist": artist, "album": album, "cover": format!("{file}.jpg"),
            "size_bytes": 1, "last_used": 1,
        }))
        .unwrap()
    }

    #[test]
    fn mix_covers_differ() {
        let songs = [song("a1", "A", "One"), song("a2", "A", "One"), song("a3", "A", "Two"), song("b", "B", ""), song("c", "C", "")];
        let big = |e: &TrackEntry| 100_000 + e.filename.bytes().map(u64::from).sum::<u64>();
        let mut shown = Shown::default();
        // Different artists, never the same album twice.
        assert_eq!(pick_covers(songs.iter(), &mut shown, big), ["a1", "b", "c"]);
        // Only "Two" is new by now: it's on top, the rest repeats.
        assert_eq!(pick_covers(songs.iter(), &mut shown, big), ["a3", "a1", "b"]);
        assert!(pick_covers([].iter(), &mut shown, big).is_empty());
        // The next mix is led by someone else.
        let mut shown = Shown { leads: HashSet::from([crate::names::norm("A")]), ..Default::default() };
        assert_eq!(pick_covers(songs.iter(), &mut shown, big), ["b", "a1", "c"]);
        // Plain covers only fill in when there's nothing better.
        let plain = |e: &TrackEntry| if e.filename == "a1" { 900 } else { big(e) };
        assert_eq!(pick_covers(songs.iter(), &mut Shown::default(), plain), ["a2", "b", "c"]);
        // One picture saved with every song is shown once.
        assert_eq!(pick_covers(songs.iter(), &mut Shown::default(), |_| 50_000), ["a1"]);
    }
}
