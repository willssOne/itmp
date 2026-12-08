//! Sidebar, the song table (custom-virtualized with smooth scrolling) and search results.

use gpui::{
    div, hsla, img, prelude::*, px, AnyElement, ClickEvent, Context, Div, Focusable as _,
    ObjectFit, ScrollWheelEvent, SharedString, Window,
};

use super::{bar::bounds_probe_h, fade_up, overlays::PopKind, style::*, Player};
use crate::{ButtonAction, View};

pub(super) const ROW_H: f32 = 54.;
const HEADER_H: f32 = 156.;
const COLS_H: f32 = 30.;

/// Top of song row `i` inside the scrolled song list.
pub(super) fn row_top(i: usize) -> f32 {
    HEADER_H + COLS_H + i as f32 * ROW_H
}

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

        let queued = self.eng.queue.len();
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
            .child(
                self.side_item("nav-queue", "queue", if queued > 0 { format!("Queue  ·  {queued}") } else { "Queue".into() }, view == View::Queue)
                    .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::OpenQueue, cx))),
            )
            .when(!self.eng.search_results.is_empty() || !self.eng.search_albums_list.is_empty() || self.eng.busy, |d| {
                d.child(
                    self.side_item("nav-search", "search", "Search Results".into(), view == View::Search)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.full_player = false;
                            this.eng.view = View::Search;
                            cx.notify();
                        })),
                )
            })
            .when(self.eng.artist_profile.is_some() || self.eng.artist_loading_name.is_some(), |d| {
                let name = self
                    .eng
                    .artist_profile
                    .as_ref()
                    .map(|a| a.name.clone())
                    .or_else(|| self.eng.artist_loading_name.clone())
                    .unwrap_or_default();
                d.child(
                    self.side_item("nav-artist", "user", name, view == View::Artist).on_click(cx.listener(|this, _, _, cx| {
                        this.full_player = false;
                        this.eng.view = View::Artist;
                        cx.notify();
                    })),
                )
            })
            .when(self.eng.album_detail.is_some() || self.eng.album_loading_name.is_some(), |d| {
                let name = self
                    .eng
                    .album_detail
                    .as_ref()
                    .map(|a| a.title.clone())
                    .or_else(|| self.eng.album_loading_name.clone())
                    .unwrap_or_default();
                d.child(
                    self.side_item("nav-album", "disc", name, view == View::Album).on_click(cx.listener(|this, _, _, cx| {
                        this.full_player = false;
                        this.eng.view = View::Album;
                        cx.notify();
                    })),
                )
            })
            .child(Self::side_header("Discover"))
            .child(
                self.side_item("nav-stats", "chart", "Listening Stats".into(), view == View::Stats)
                    .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::OpenStats, cx))),
            )
            .child(
                self.side_item("nav-studio", "sliders", "EQ & Visualizer".into(), view == View::Visualizer)
                    .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::OpenVisualizer, cx))),
            )
            .child(
                self.side_item("nav-cinema", "film", "Cinema".into(), view == View::Cinema).on_click(cx.listener(|this, _, _, cx| {
                    this.full_player = false;
                    this.act(ButtonAction::OpenCinema, cx)
                })),
            );

        let n_pl = self.eng.lib.playlists.len();
        list = list.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .pr(px(4.))
                .child(Self::side_header("Playlists"))
                .child(
                    div().pt(px(12.)).child(
                        icon_button("pl-new", "plus", 12., text3()).on_click(cx.listener(|this, _, _, cx| this.new_playlist(None, cx))),
                    ),
                ),
        );
        for (i, pl) in self.eng.lib.playlists.iter().enumerate() {
            let active = view == View::Playlist(i);
            list = list.child(
                self.side_item(("nav-pl", i), "playlist", pl.name.clone(), active)
                    .on_click(cx.listener(move |this, _, _, cx| this.go(View::Playlist(i), cx)))
                    .on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_popover(PopKind::Playlist(i), ev.position, cx);
                    })),
            );
        }
        if n_pl == 0 {
            list = list.child(
                self.side_item("pl-new-row", "plus", "New Playlist".into(), false)
                    .text_color(text2())
                    .on_click(cx.listener(|this, _, _, cx| this.new_playlist(None, cx))),
            );
        }

        if !self.eng.lib.liked_artists.is_empty() {
            list = list.child(Self::side_header("Artists"));
            let cur_artist = self.eng.artist_profile.as_ref().map(|a| a.name.clone());
            for (i, ar) in self.eng.lib.liked_artists.clone().iter().enumerate() {
                let name = ar.name.clone();
                let id = ar.spotify_id.clone();
                let avatar = self.thumbs.artist(&ar.name);
                let active = view == View::Artist && cur_artist.as_deref() == Some(ar.name.as_str());
                list = list.child(
                    div()
                        .id(("nav-ar", i))
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .h(px(30.))
                        .px(px(7.))
                        .rounded(px(7.))
                        .cursor_pointer()
                        .when(active, |d| d.bg(selected()))
                        .when(!active, |d| d.hover(|s| s.bg(hover())))
                        .child(match avatar {
                            Some(p) => img(p).size(px(20.)).rounded_full().object_fit(ObjectFit::Cover).into_any_element(),
                            None => art_placeholder_icon(20., 10., "user").into_any_element(),
                        })
                        .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).child(SharedString::from(ar.name.clone())))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.full_player = false;
                            this.eng.open_artist_profile(&name, id.as_deref());
                            cx.notify();
                        })),
                );
            }
        }

        let footer = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .px(px(10.))
            .py(px(8.))
            .border_t_1()
            .border_color(separator())
            .child(
                self.side_item("nav-settings", "gear", "Settings".into(), view == View::Settings)
                    .flex_1()
                    .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::Settings, cx))),
            )
            .child(icon_button("nav-import", "inbox", 14., text2()).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::Import, cx))))
            .child(icon_button("nav-palette", "command", 14., text2()).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::OpenCommandPalette, cx))))
            .child(icon_button("nav-help", "help", 14., text2()).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleHelp, cx))));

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
            .child(footer)
    }

    // ----- main area --------------------------------------------------------

    pub(super) fn render_main(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body: AnyElement = match self.eng.view {
            View::Search => self.render_search(cx).into_any_element(),
            View::Artist => self.render_artist(cx).into_any_element(),
            View::Album => self.render_album(cx).into_any_element(),
            View::Stats => self.render_stats(cx).into_any_element(),
            View::Settings => self.render_settings(window, cx).into_any_element(),
            View::Visualizer => self.render_studio(cx).into_any_element(),
            _ => self.render_songs(window, cx).into_any_element(),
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
            View::Queue => "Queue".into(),
            View::Playlist(i) => self.eng.lib.playlists.get(*i).map(|p| p.name.clone()).unwrap_or_else(|| "Playlist".into()),
            _ => "Songs".into(),
        }
    }

    fn render_songs(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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

        let is_queue = matches!(self.eng.view, View::Queue);
        let queued = self.eng.queue.len();
        let sort_label = format!("Sort: {}", self.eng.lib.sort_order.label());
        let filter_focus = self.filter_q.focus_handle(cx);
        let filter_on = filter_focus.is_focused(window);
        let filter_box = div()
            .id("filter-box")
            .flex()
            .items_center()
            .gap(px(6.))
            .w(px(200.))
            .h(px(28.))
            .px(px(9.))
            .rounded(px(7.))
            .bg(hsla(0., 0., 1., if filter_on { 0.10 } else { 0.06 }))
            .border_1()
            .border_color(if filter_on { accent_h().opacity(0.75) } else { separator() })
            .cursor_text()
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                window.focus(&filter_focus);
            })
            .child(icon("filter").size(px(12.)).text_color(text2()))
            .child(div().flex_1().min_w_0().text_size(px(12.5)).child(self.filter_q.clone()));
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
                    .items_center()
                    .gap(px(10.))
                    .pt(px(14.))
                    .child(pill_button("play-all", "play", "Play", true).on_click(cx.listener(|this, _, _, cx| this.play_all(false, cx))))
                    .child(pill_button("shuffle-all", "shuffle", "Shuffle", false).on_click(cx.listener(|this, _, _, cx| this.play_all(true, cx))))
                    .child(div().flex_1())
                    .when(is_queue && queued > 0, |d| {
                        d.child(soft_button("clear-q", Some("trash"), "Clear Queue").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ClearQueue, cx))))
                    })
                    .when(!is_queue, |d| {
                        d.child(filter_box).child(
                            soft_button("sort", Some("sliders"), sort_label)
                                .on_mouse_down(gpui::MouseButton::Left, cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.open_popover(PopKind::Sort, ev.position, cx);
                                })),
                        )
                    }),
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
            let f_menu = fname.clone();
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
                .on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.row_picked = true;
                    this.eng.track_state.select(Some(ix));
                    this.open_ctx_menu(f_menu.clone(), ev.position, cx);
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
                                    this.eng.enqueue(&f_queue, false);
                                    cx.notify();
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
                        .child(div().text_size(px(15.)).font_weight(gpui::FontWeight::SEMIBOLD).child(if !self.eng.library_filter.is_empty() {
                            "No matches"
                        } else if is_queue {
                            "Your queue is empty"
                        } else {
                            "No songs here yet"
                        }))
                        .child(div().text_size(px(12.5)).text_color(text3()).child(if is_queue {
                            "Right-click a song and choose Play Next or Add to Queue."
                        } else {
                            "Search for a song, or import a Spotify / YouTube link, a CSV or a folder."
                        })),
                )
            })
            .child(self.scroll_indicator());

        fade_up(content, ("songs-in", self.view_epoch), 320, 10.)
    }

    /// Slim overlay scrollbar that appears while the list is moving.
    pub(super) fn scroll_indicator(&self) -> impl IntoElement {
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

}

pub(super) fn selected_bg() -> gpui::Hsla {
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
