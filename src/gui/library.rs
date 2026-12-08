//! Sidebar, the song table (custom-virtualized with smooth scrolling) and search results.

use gpui::{
    div, hsla, img, prelude::*, px, AnyElement, ClickEvent, Context, Div, Focusable as _,
    ObjectFit, ScrollWheelEvent, SharedString, Window,
};

use super::{bar::bounds_probe_h, fade_up, style::*, Player};
use crate::{Job, View};

const ROW_H: f32 = 54.;
const HEADER_H: f32 = 156.;
const COLS_H: f32 = 30.;
const SEARCH_HEADER_H: f32 = 124.;

impl Player {
    // ----- sidebar ----------------------------------------------------------

    fn side_item(&self, id: impl Into<gpui::ElementId>, icon_name: &'static str, label: String, active: bool) -> gpui::Stateful<Div> {
        let ic = if active { accent_h() } else { accent_h().opacity(0.9) };
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(9.))
            .h(px(30.))
            .px(px(9.))
            .rounded(px(7.))
            .cursor_pointer()
            .when(active, |d| d.bg(selected()))
            .when(!active, |d| d.hover(|s| s.bg(hover())))
            .child(icon(icon_name).size(px(15.)).text_color(ic))
            .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).child(SharedString::from(label)))
    }

    fn side_header(label: &'static str) -> Div {
        div()
            .pt(px(16.))
            .pb(px(5.))
            .px(px(9.))
            .text_size(px(11.))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(text3())
            .child(label)
    }

    pub(super) fn render_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = self.eng.view.clone();
        let liked = self.eng.lib.entries.values().filter(|e| e.liked).count();
        let search_focus = self.search.focus_handle(cx);
        let focused = search_focus.is_focused(window);

        let search_box = div()
            .id("search-box")
            .flex()
            .items_center()
            .gap(px(7.))
            .h(px(30.))
            .px(px(9.))
            .rounded(px(8.))
            .bg(hsla(0., 0., 1., if focused { 0.10 } else { 0.07 }))
            .border_1()
            .border_color(if focused { accent_h().opacity(0.75) } else { separator() })
            .cursor_text()
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, _| window.focus(&search_focus))
            .child(icon("search").size(px(13.)).text_color(text2()))
            .child(div().flex_1().min_w_0().text_size(px(13.)).child(self.search.clone()));

        let mut list = div()
            .id("sidebar-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(10.))
            .child(Self::side_header("Library"))
            .child(
                self.side_item("nav-songs", "note", "Songs".into(), view == View::AllTracks)
                    .on_click(cx.listener(|this, _, _, cx| this.go(View::AllTracks, cx))),
            )
            .child(
                self.side_item("nav-liked", "heart", format!("Loved Songs  ·  {liked}"), view == View::Liked)
                    .on_click(cx.listener(|this, _, _, cx| this.go(View::Liked, cx))),
            )
            .when(!self.eng.search_results.is_empty() || self.eng.busy, |d| {
                d.child(
                    self.side_item("nav-search", "search", "Search Results".into(), view == View::Search)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.view_epoch += 1;
                            this.eng.view = View::Search;
                            cx.notify();
                        })),
                )
            });

        if !self.eng.lib.playlists.is_empty() {
            list = list.child(Self::side_header("Playlists"));
            for (i, pl) in self.eng.lib.playlists.iter().enumerate() {
                let active = view == View::Playlist(i);
                list = list.child(
                    self.side_item(("nav-pl", i), "playlist", pl.name.clone(), active)
                        .on_click(cx.listener(move |this, _, _, cx| this.go(View::Playlist(i), cx))),
                );
            }
        }

        // Download activity, pinned to the bottom of the sidebar.
        let dl = self.eng.active_job.as_ref().map(|j| (j.label(), self.eng.jobs.len()));
        let t = self.elapsed();
        let activity = dl.map(|(label, queued)| {
            let sweep = (t * 0.9).fract();
            div()
                .m(px(10.))
                .p(px(10.))
                .rounded(px(9.))
                .bg(hsla(0., 0., 1., 0.05))
                .border_1()
                .border_color(separator())
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(11.))
                        .text_color(text2())
                        .child(icon("download").size(px(12.)).text_color(accent_h()))
                        .child(if queued > 0 { format!("Downloading · {queued} more") } else { "Downloading".to_string() }),
                )
                .child(div().truncate().text_size(px(12.)).child(SharedString::from(label)))
                .child(
                    div()
                        .relative()
                        .h(px(3.))
                        .rounded_full()
                        .overflow_hidden()
                        .bg(hsla(0., 0., 1., 0.1))
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .h_full()
                                .w(gpui::relative(0.35))
                                .left(gpui::relative(sweep * 1.35 - 0.35))
                                .rounded_full()
                                .bg(accent_h()),
                        ),
                )
        });

        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(232.))
            .h_full()
            .bg(sidebar())
            .border_r_1()
            .border_color(separator())
            .child(div().p(px(12.)).pb(px(4.)).child(search_box))
            .child(list)
            .children(activity)
    }

    // ----- main area --------------------------------------------------------

    pub(super) fn render_main(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let body: AnyElement = match self.eng.view {
            View::Search => self.render_search(cx).into_any_element(),
            _ => self.render_songs(cx).into_any_element(),
        };
        div()
            .id("main")
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(body)
    }

    fn list_title(&self) -> String {
        match &self.eng.view {
            View::Liked => "Loved Songs".into(),
            View::Playlist(i) => self.eng.lib.playlists.get(*i).map(|p| p.name.clone()).unwrap_or_else(|| "Playlist".into()),
            _ => "Songs".into(),
        }
    }

    fn render_songs(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let n = self.eng.track_list.len();
        self.list.content = HEADER_H + COLS_H + n as f32 * ROW_H + 40.;
        let off = self.list.offset;
        let vh = self.list.viewport.get();

        let total_secs: u64 = self
            .eng
            .track_list
            .iter()
            .filter_map(|f| self.eng.lib.entries.get(f))
            .map(|e| e.duration_sec)
            .sum();
        let mins = total_secs / 60;
        let songs = if n == 1 { "1 song".to_string() } else { format!("{n} songs") };
        let subtitle = if mins >= 60 {
            format!("{songs} · {} hr {} min", mins / 60, mins % 60)
        } else {
            format!("{songs} · {mins} min")
        };

        let header = div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(-off))
            .h(px(HEADER_H))
            .px(px(32.))
            .pt(px(34.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().font_family(FONT_DISPLAY).text_size(px(30.)).font_weight(gpui::FontWeight::BOLD).child(SharedString::from(self.list_title())))
            .child(div().text_size(px(13.)).text_color(text2()).child(subtitle))
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .pt(px(14.))
                    .child(pill_button("play-all", "play", "Play", true).on_click(cx.listener(|this, _, _, cx| this.play_all(false, cx))))
                    .child(pill_button("shuffle-all", "shuffle", "Shuffle", false).on_click(cx.listener(|this, _, _, cx| this.play_all(true, cx)))),
            );

        let cols = div()
            .absolute()
            .left(px(20.))
            .right(px(20.))
            .top(px(HEADER_H - off))
            .h(px(COLS_H))
            .flex()
            .items_center()
            .px(px(12.))
            .border_b_1()
            .border_color(separator())
            .text_size(px(11.5))
            .text_color(text3())
            .child(div().w(px(64.)).flex_none())
            .child(div().flex_1().min_w_0().child("Title"))
            .child(div().w(gpui::relative(0.3)).flex_none().child("Album"))
            .child(div().w(px(36.)).flex_none())
            .child(div().w(px(56.)).flex_none().flex().justify_end().child(icon("clock").size(px(12.)).text_color(text3())));

        // Only the rows on screen are built.
        let first = (((off - HEADER_H - COLS_H) / ROW_H).floor().max(0.)) as usize;
        let last = ((((off + vh) - HEADER_H - COLS_H) / ROW_H).ceil().max(0.) as usize + 1).min(n);
        let playing = self.eng.player.current_file.clone();
        let selected = if self.row_picked { self.eng.track_state.selected() } else { None };
        let t = self.elapsed();
        let is_playing = self.is_playing();

        let mut rows: Vec<AnyElement> = Vec::with_capacity(last.saturating_sub(first));
        for ix in first..last {
            let Some(fname) = self.eng.track_list.get(ix).cloned() else { break };
            let Some(e) = self.eng.lib.entries.get(&fname).cloned() else { continue };
            let thumb = self.thumbs.get(&self.eng, &fname);
            let is_cur = playing.as_deref() == Some(fname.as_str());
            let y = HEADER_H + COLS_H + ix as f32 * ROW_H - off;

            let art: AnyElement = match thumb {
                Some(p) => img(p).size(px(40.)).rounded(px(5.)).object_fit(ObjectFit::Cover).into_any_element(),
                None => art_placeholder(40., 5.).into_any_element(),
            };
            let indicator: AnyElement = if is_cur {
                now_playing_bars(t, is_playing).into_any_element()
            } else {
                div()
                    .text_size(px(12.))
                    .text_color(text3())
                    .child(format!("{}", ix + 1))
                    .into_any_element()
            };
            let title_c = if is_cur { accent_h() } else { text() };
            let f_like = fname.clone();
            let f_queue = fname.clone();
            let group = SharedString::from(format!("row{ix}"));

            let row = div()
                .id(("row", ix))
                .group(group.clone())
                .absolute()
                .left(px(20.))
                .right(px(20.))
                .top(px(y))
                .h(px(ROW_H))
                .flex()
                .items_center()
                .px(px(12.))
                .rounded(px(8.))
                .cursor_pointer()
                .when(ix % 2 == 1, |d| d.bg(hsla(0., 0., 1., 0.022)))
                .when(selected == Some(ix), |d| d.bg(selected_bg()))
                .hover(|s| s.bg(hover()))
                .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                    this.row_picked = true;
                    if ev.click_count() >= 2 {
                        this.play_row(ix, cx);
                    } else {
                        this.eng.track_state.select(Some(ix));
                        cx.notify();
                    }
                }))
                .child(div().w(px(22.)).flex_none().flex().justify_center().child(indicator))
                .child(
                    div()
                        .id(("art", ix))
                        .ml(px(10.))
                        .mr(px(12.))
                        .relative()
                        .flex_none()
                        .child(art)
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .size(px(40.))
                                .rounded(px(5.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(hsla(0., 0., 0., 0.45))
                                .opacity(0.)
                                .group_hover(group.clone(), |s| s.opacity(1.))
                                .child(icon("play").size(px(16.)).text_color(text())),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.play_row(ix, cx);
                        })),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().text_size(px(13.)).font_weight(gpui::FontWeight::MEDIUM).text_color(title_c).child(SharedString::from(e.title.clone())))
                        .child(div().truncate().text_size(px(12.)).text_color(text2()).child(SharedString::from(e.artist.clone()))),
                )
                .child(div().w(gpui::relative(0.3)).flex_none().pr(px(12.)).truncate().text_size(px(12.5)).text_color(text2()).child(SharedString::from(e.album.clone())))
                .child(
                    div()
                        .w(px(36.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .id(("q", ix))
                                .rounded_full()
                                .p(px(4.))
                                .opacity(0.)
                                .group_hover(group.clone(), |s| s.opacity(1.))
                                .hover(|s| s.bg(hover()))
                                .child(icon("plus").size(px(14.)).text_color(text2()))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.add_to_queue(&f_queue, cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .w(px(56.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(8.))
                        .child(
                            div()
                                .id(("like", ix))
                                .when(!e.liked, |d| d.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.)))
                                .child(icon(if e.liked { "heart-fill" } else { "heart" }).size(px(13.)).text_color(if e.liked { accent_h() } else { text2() }))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.toggle_like_file(&f_like, cx);
                                })),
                        )
                        .child(div().text_size(px(12.)).text_color(text2()).child(if e.duration_sec > 0 { fmt_time(e.duration_sec as f64) } else { String::new() })),
                );
            rows.push(row.into_any_element());
        }

        let empty = n == 0;
        let viewport = self.list.viewport.clone();
        let content = div()
            .id(("songs", self.view_epoch))
            .relative()
            .size_full()
            .overflow_hidden()
            .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _, cx| {
                this.list.wheel(ev);
                cx.notify();
            }))
            .child(bounds_probe_h(viewport))
            .child(header)
            .when(!empty, |d| d.child(cols))
            .children(rows)
            .when(empty, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(HEADER_H + 40.))
                        .left_0()
                        .right_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(6.))
                        .text_color(text2())
                        .child(icon("note").size(px(36.)).text_color(text3()))
                        .child(div().text_size(px(15.)).font_weight(gpui::FontWeight::SEMIBOLD).child("No songs here yet"))
                        .child(div().text_size(px(12.5)).text_color(text3()).child("Search for a song or paste a Spotify link in the search field.")),
                )
            })
            .child(self.scroll_indicator());

        fade_up(content, ("songs-in", self.view_epoch), 320, 10.)
    }

    /// Slim overlay scrollbar that appears while the list is moving.
    fn scroll_indicator(&self) -> impl IntoElement {
        let vh = self.list.viewport.get();
        let max = self.list.max();
        let alpha = self.list.bar_alpha();
        if max <= 1. || vh <= 0. || alpha <= 0. {
            return div();
        }
        let h = (vh * vh / self.list.content).clamp(36., vh);
        let y = (self.list.offset / max) * (vh - h - 8.) + 4.;
        div()
            .absolute()
            .right(px(3.))
            .top(px(y))
            .w(px(5.))
            .h(px(h))
            .rounded_full()
            .bg(hsla(0., 0., 1., 0.34 * alpha))
    }

    // ----- search -----------------------------------------------------------

    fn render_search(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let results = self.eng.search_results.clone();
        let n = results.len();
        self.list.content = SEARCH_HEADER_H + n as f32 * ROW_H + 40.;
        let off = self.list.offset;
        let vh = self.list.viewport.get();
        let busy = self.eng.busy;
        let t = self.elapsed();

        let title = if self.eng.last_search_query.is_empty() {
            "Search".to_string()
        } else {
            format!("“{}”", self.eng.last_search_query)
        };
        let header = div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(-off))
            .h(px(SEARCH_HEADER_H))
            .px(px(32.))
            .pt(px(30.))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().truncate().font_family(FONT_DISPLAY).text_size(px(28.)).font_weight(gpui::FontWeight::BOLD).child(SharedString::from(title)))
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(text2())
                    .child(if busy { "Searching…".to_string() } else { format!("{n} songs · double-click to play, downloads automatically") }),
            );

        let first = (((off - SEARCH_HEADER_H) / ROW_H).floor().max(0.)) as usize;
        let last = ((((off + vh) - SEARCH_HEADER_H) / ROW_H).ceil().max(0.) as usize + 1).min(n);
        let mut rows: Vec<AnyElement> = Vec::new();
        for ix in first..last {
            let r = &results[ix];
            let (title, artist) = r.song_name();
            let saved = self.eng.is_saved(&title, &artist, r.seconds());
            let thumb = self.eng.thumbs.get(&format!("yt:{}", r.id)).cloned();
            let y = SEARCH_HEADER_H + ix as f32 * ROW_H - off;
            let art: AnyElement = match thumb {
                Some(p) => img(p).size(px(40.)).rounded(px(5.)).object_fit(ObjectFit::Cover).into_any_element(),
                None => art_placeholder(40., 5.).into_any_element(),
            };
            let downloading = self
                .eng
                .active_job
                .as_ref()
                .map(|j| j.title == title && j.artist == artist)
                .unwrap_or(false);
            let status: AnyElement = if downloading {
                div()
                    .size(px(8.))
                    .rounded_full()
                    .bg(accent_h())
                    .opacity(0.4 + 0.6 * ((t * 4.).sin() * 0.5 + 0.5))
                    .into_any_element()
            } else if saved {
                div().text_size(px(11.)).text_color(text3()).child("In Library").into_any_element()
            } else {
                icon("download").size(px(14.)).text_color(text3()).into_any_element()
            };
            let row = div()
                .id(("sr", ix))
                .absolute()
                .left(px(20.))
                .right(px(20.))
                .top(px(y))
                .h(px(ROW_H))
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(12.))
                .rounded(px(8.))
                .cursor_pointer()
                .when(ix % 2 == 1, |d| d.bg(hsla(0., 0., 1., 0.022)))
                .when(self.row_picked && self.eng.search_state.selected() == Some(ix), |d| d.bg(selected_bg()))
                .hover(|s| s.bg(hover()))
                .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                    this.row_picked = true;
                    this.eng.search_state.select(Some(ix));
                    if ev.click_count() >= 2 {
                        if let Some(item) = this.eng.search_results.get(ix) {
                            let mut job = Job::from_upload(item);
                            job.play = true;
                            this.eng.request_track(job);
                        }
                    }
                    cx.notify();
                }))
                .child(art)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().text_size(px(13.)).font_weight(gpui::FontWeight::MEDIUM).child(SharedString::from(title)))
                        .child(div().truncate().text_size(px(12.)).text_color(text2()).child(SharedString::from(artist))),
                )
                .child(div().w(gpui::relative(0.28)).flex_none().truncate().text_size(px(12.5)).text_color(text2()).child(SharedString::from(r.album.clone())))
                .child(div().w(px(70.)).flex_none().flex().justify_center().child(status))
                .child(div().w(px(48.)).flex_none().flex().justify_end().text_size(px(12.)).text_color(text2()).child(SharedString::from(r.duration.clone())));
            rows.push(row.into_any_element());
        }

        let spinner = busy.then(|| {
            div()
                .absolute()
                .top(px(SEARCH_HEADER_H + 40. - off))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .gap(px(6.))
                .children((0..3).map(|i| {
                    let a = ((t * 5. - i as f32 * 0.7).sin() * 0.5 + 0.5) * 0.8 + 0.2;
                    div().size(px(8.)).rounded_full().bg(text()).opacity(a)
                }))
        });

        let viewport = self.list.viewport.clone();
        let content = div()
            .id(("search", self.view_epoch))
            .relative()
            .size_full()
            .overflow_hidden()
            .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _, cx| {
                this.list.wheel(ev);
                cx.notify();
            }))
            .child(bounds_probe_h(viewport))
            .child(header)
            .children(rows)
            .children(spinner)
            .child(self.scroll_indicator());
        fade_up(content, ("search-in", self.view_epoch), 320, 10.)
    }
}

fn selected_bg() -> gpui::Hsla {
    hsla(0., 0., 1., 0.10)
}

/// Three little bars bouncing next to the playing song.
pub(super) fn now_playing_bars(t: f32, playing: bool) -> Div {
    let mut d = div().flex().items_end().gap(px(2.)).h(px(12.));
    for i in 0..3 {
        let h = if playing {
            let ph = t * (5.2 + i as f32 * 1.3) + i as f32 * 1.7;
            3. + 9. * (ph.sin() * 0.5 + 0.5)
        } else {
            [5., 8., 4.][i]
        };
        d = d.child(div().w(px(3.)).h(px(h)).rounded(px(1.)).bg(accent_h()));
    }
    d
}
