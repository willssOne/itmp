//! Sidebar, the song table (custom-virtualized with smooth scrolling) and search results.

use std::time::Duration;

use gpui::AnimationExt as _;
use gpui::{
    div, hsla, img, prelude::*, px, AnyElement, ClickEvent, Context, Div, Focusable as _,
    ObjectFit, ScrollWheelEvent, SharedString, Window,
};

use super::{bar::bounds_probe_h, fade_up, overlays::PopKind, playlists::PlaylistDrag, style::*, CompletionKind, Player};
use crate::{ButtonAction, View};

pub(super) const ROW_H: f32 = 54.;
/// Sidebar keys for playlists (the pill tracks items by key).
const PL_KEYS: [&str; 64] = [
    "pl0", "pl1", "pl2", "pl3", "pl4", "pl5", "pl6", "pl7", "pl8", "pl9", "pl10", "pl11", "pl12", "pl13", "pl14", "pl15",
    "pl16", "pl17", "pl18", "pl19", "pl20", "pl21", "pl22", "pl23", "pl24", "pl25", "pl26", "pl27", "pl28", "pl29", "pl30", "pl31",
    "pl32", "pl33", "pl34", "pl35", "pl36", "pl37", "pl38", "pl39", "pl40", "pl41", "pl42", "pl43", "pl44", "pl45", "pl46", "pl47",
    "pl48", "pl49", "pl50", "pl51", "pl52", "pl53", "pl54", "pl55", "pl56", "pl57", "pl58", "pl59", "pl60", "pl61", "pl62", "pl63",
];
const HEADER_H: f32 = 156.;
const COLS_H: f32 = 30.;

/// Top of song row `i` inside the scrolled song list.
pub(super) fn row_top(i: usize) -> f32 {
    HEADER_H + COLS_H + i as f32 * ROW_H
}

impl Player {
    // ----- sidebar ----------------------------------------------------------

    fn side_item(&self, id: impl Into<gpui::ElementId>, key: &'static str, icon_name: &'static str, label: String, active: bool) -> gpui::Stateful<Div> {
        self.side_item_with_cover(id, key, icon_name, label, active, None)
    }

    fn side_item_with_cover(&self, id: impl Into<gpui::ElementId>, key: &'static str, icon_name: &'static str,
        label: String, active: bool, lead: Option<AnyElement>) -> gpui::Stateful<Div> {
        let ic = if active { accent_h() } else { accent_h().opacity(0.9) };
        let probe = self.pill_target.clone();
        let top = self.side_top.clone();
        div()
            .id(id)
            .relative()
            .flex()
            .items_center()
            .gap(px(9.))
            .h(px(30.))
            .mb(px(2.))
            .px(px(9.))
            .rounded(px(7.))
            .cursor_pointer()
            .when(!active, |d| d.hover(|s| s.bg(hover())))
            .child(
                gpui::canvas(
                    move |b, _, _| {
                        probe.borrow_mut().insert(key, (f32::from(b.origin.y) - top.get(), f32::from(b.size.height)));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(match lead {
                Some(el) => el,
                None => icon(icon_name).size(px(15.)).text_color(ic).into_any_element(),
            })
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

    /// Sidebar key of what the main area shows (drives the sliding selection pill).
    pub(super) fn side_key(&self) -> Option<&'static str> {
        use super::browse::Page;
        Some(match (&self.page, &self.eng.view) {
            (Page::Home, _) => "home",
            (Page::RecentlyAdded, _) => "recent",
            (Page::Albums, _) | (Page::Album(_), _) => "albums",
            (Page::Artists, _) | (Page::Artist(_), _) => "artists",
            (Page::Engine, View::AllTracks) => "songs",
            (Page::Engine, View::Liked) => "loved",
            (Page::Engine, View::Search) => "search",
            (Page::Engine, View::Settings) => "settings",
            (Page::Engine, View::Playlist(i)) => PL_KEYS.get(*i).copied()?,
            _ => return None,
        })
    }

    /// Glides the selection pill toward the active item. Returns true while moving.
    pub(super) fn step_pill(&mut self, dt: f32) -> bool {
        let Some(key) = self.side_key() else {
            self.pill.1 = 0.;
            return false;
        };
        // Settings highlights itself and has no spot in the list.
        let Some(&(y, h)) = self.pill_target.borrow().get(key) else {
            self.pill.1 = 0.;
            return false;
        };
        if self.pill.0 < 0. || self.pill.1 <= 0. || reduced_motion() {
            self.pill = (y, h);
            return false;
        }
        let k = ease_k(dt, 18.);
        let dy = y - self.pill.0;
        self.pill.0 += dy * k;
        self.pill.1 += (h - self.pill.1) * k;
        if dy.abs() < 0.3 {
            self.pill.0 = y;
            false
        } else {
            true
        }
    }

    pub(super) fn render_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use super::browse::Page;
        let view = self.eng.view.clone();
        let page = self.page.clone();
        let on = |p: Page| page == p;
        let eng_view = |v: View| page == Page::Engine && view == v;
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

        let suggestions = focused.then(|| {
            let rows = self.completions(cx);
            let mut menu = div().flex().flex_col().gap(px(2.)).px(px(12.)).text_size(px(12.));
            if !rows.is_empty() && self.search.read(cx).text().trim().is_empty() {
                menu = menu.child(div().flex().justify_between().py(px(6.)).text_color(text3())
                    .child("Recent searches")
                    .child(div().id("forget-searches").cursor_pointer().child("Clear")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.eng.forget_searches();
                            this.suggestion_index = None;
                            cx.notify();
                        }))));
            }
            // The sidebar without the paddings, the artwork and the gap next to it.
            let label_w = (self.sidebar_w() - 24. - 10. - 30. - 9.).max(0.);
            for (i, c) in rows.into_iter().enumerate() {
                let pick = c.clone();
                let thumb = c
                    .thumb
                    .as_deref()
                    .filter(|u| !u.is_empty())
                    .and_then(|u| self.eng.thumbs.get(&format!("url:{u}")).cloned());
                let art: AnyElement = match thumb {
                    Some(p) => img(p)
                        .size(px(30.))
                        .flex_none()
                        .when(c.round, |i| i.rounded_full())
                        .when(!c.round, |i| i.rounded(px(5.)))
                        .object_fit(ObjectFit::Cover)
                        .into_any_element(),
                    None => match c.kind {
                        CompletionKind::Recent => div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(30.))
                            .rounded(px(5.))
                            .bg(hsla(0., 0., 1., 0.06))
                            .child(icon("search").size(px(13.)).text_color(text3()))
                            .into_any_element(),
                        CompletionKind::Artist => art_placeholder_icon(30., 15., "mic-artist").into_any_element(),
                        CompletionKind::Song => art_placeholder_icon(30., 5., "note").into_any_element(),
                        CompletionKind::Album => art_placeholder_icon(30., 5., "disc").into_any_element(),
                    },
                };
                menu = menu.child(
                    div()
                        .id(("completion", i))
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .rounded(px(6.))
                        .px(px(5.))
                        .py(px(4.))
                        .cursor_pointer()
                        .when(self.suggestion_index == Some(i), |d| d.bg(selected_bg()))
                        .hover(|d| d.bg(hover()))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.pick_completion(pick.clone(), window, cx);
                        }))
                        .child(art)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .whitespace_nowrap()
                                .child(div().text_size(px(12.)).child(ellipsize(&c.label, label_w, 12., cx)))
                                .when(!c.meta.is_empty(), |d| {
                                    d.child(div().text_size(px(10.5)).text_color(text3()).child(ellipsize(&c.meta, label_w, 10.5, cx)))
                                }),
                        ),
                );
            }
            menu
        });
        let side_top = self.side_top.clone();
        let mut list = div()
            .id("sidebar-scroll")
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(10.))
            .child(
                gpui::canvas(move |b, _, _| side_top.set(f32::from(b.origin.y)), |_, _, _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(px(0.)),
            );
        // Sliding selection pill, drawn under the items.
        if self.side_key().is_some() && self.pill.1 > 0. {
            list = list.child(
                div()
                    .absolute()
                    .left(px(10.))
                    .right(px(10.))
                    .top(px(self.pill.0))
                    .h(px(self.pill.1))
                    .rounded(px(7.))
                    .bg(selected()),
            );
        }
        list = list
            .child(div().h(px(6.)))
            .child(self.side_item("nav-home", "home", "home", "Home".into(), on(Page::Home)).on_click(cx.listener(|this, _, _, cx| this.open_page(Page::Home, cx))))
            .when(!self.eng.search_results.is_empty() || !self.eng.search_albums_list.is_empty() || self.eng.busy, |d| {
                d.child(
                    self.side_item("nav-search", "search", "search", "Search Results".into(), eng_view(View::Search))
                        .on_click(cx.listener(|this, _, _, cx| this.go(View::Search, cx))),
                )
            })
            .child(Self::side_header("Library"))
            .child(
                self.side_item("nav-recent", "recent", "clock-plus", "Recently Added".into(), on(Page::RecentlyAdded))
                    .on_click(cx.listener(|this, _, _, cx| this.open_page(Page::RecentlyAdded, cx))),
            )
            .child(
                self.side_item("nav-artists", "artists", "mic-artist", "Artists".into(), matches!(page, Page::Artists | Page::Artist(_)))
                    .on_click(cx.listener(|this, _, _, cx| this.open_page(Page::Artists, cx))),
            )
            .child(
                self.side_item("nav-albums", "albums", "album", "Albums".into(), matches!(page, Page::Albums | Page::Album(_)))
                    .on_click(cx.listener(|this, _, _, cx| this.open_page(Page::Albums, cx))),
            )
            .child(self.side_item("nav-songs", "songs", "note", "Songs".into(), eng_view(View::AllTracks)).on_click(cx.listener(|this, _, _, cx| this.go(View::AllTracks, cx))))
            .child(
                self.side_item("nav-liked", "loved", "heart", format!("Loved Songs  ·  {liked}"), eng_view(View::Liked))
                    .on_click(cx.listener(|this, _, _, cx| this.go(View::Liked, cx))),
            );

        let n_pl = self.eng.lib.playlists.len();
        // Right-clicking anywhere in the section (header, gaps, the space below) offers to make one.
        let mut section = div()
            .id("pl-section")
            .flex()
            .flex_col()
            .flex_grow()
            .min_h(px(64.))
            .on_mouse_down(gpui::MouseButton::Right, cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.open_popover(PopKind::Playlists, ev.position, cx);
            }));
        section = section.child(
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
        for i in 0..n_pl {
            let active = eng_view(View::Playlist(i));
            let key = PL_KEYS.get(i).copied().unwrap_or("pl-x");
            let Some(pl) = self.eng.lib.playlists.get(i) else { break };
            let name = pl.name.clone();
            // Older album imports were stored as playlists named after the release.
            let album = pl.tracks.iter().filter_map(|f| self.eng.lib.entries.get(f))
                .find(|e| !e.album.is_empty() && e.album == pl.name)
                .map(|e| (super::browse::first_artist(&e.artist), e.album.clone()));
            let lead = self.playlist_tile(i, 21., 4.);
            section = section.child(
                self.side_item_with_cover(("nav-pl", i), key, if album.is_some() { "album" } else { "playlist" }, name, active, Some(lead))
                    .when(album.is_some(), |d| self.linked(d, format!("sidebar-{i}").into(), cx))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some((artist, title)) = &album {
                            this.goto_album(artist, title, cx);
                        } else {
                            this.go(View::Playlist(i), cx);
                        }
                    }))
                    .on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_popover(PopKind::Playlist(i), ev.position, cx);
                    })),
            );
        }
        if n_pl == 0 {
            section = section.child(
                self.side_item("pl-new-row", "pl-new", "plus", "New Playlist".into(), false)
                    .text_color(text2())
                    .on_click(cx.listener(|this, _, _, cx| this.new_playlist(None, cx))),
            );
        }
        list = list.child(section.child(div().h(px(12.))));

        let footer = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .px(px(10.))
            .py(px(8.))
            .border_t_1()
            .border_color(separator())
            .child(
                div()
                    .id("nav-settings")
                    .flex()
                    .flex_1()
                    .items_center()
                    .gap(px(9.))
                    .h(px(30.))
                    .px(px(9.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .when(eng_view(View::Settings), |d| d.bg(selected()))
                    .hover(|s| s.bg(hover()))
                    .child(icon("gear").size(px(15.)).text_color(accent_h()))
                    .child(div().text_size(px(13.)).child("Settings"))
                    .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::Settings, cx))),
            )
            .child(icon_button("nav-import", "inbox", 14., text2()).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::Import, cx))))
            // A narrow sidebar has no room for all three.
            .when(self.sidebar_w() >= 178., |d| {
                d.child(icon_button("nav-palette", "command", 14., text2()).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::OpenCommandPalette, cx))))
            })
            .when(self.sidebar_w() >= 206., |d| {
                d.child(icon_button("nav-help", "help", 14., text2()).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleHelp, cx))))
            });

        // Download activity, pinned to the bottom of the sidebar.
        let dl = self.eng.active_job.as_ref().map(|j| (j.label(), self.eng.jobs.len()));
        let t = if dl.is_some() { self.elapsed() } else { 0. };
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
            .w(px(self.sidebar_w()))
            .h_full()
            .bg(sidebar())
            .border_r_1()
            .border_color(separator())
            .child(div().p(px(12.)).pb(px(4.)).child(search_box))
            .children(suggestions)
            .child(list)
            .children(activity)
            .child(footer)
    }

    // ----- main area --------------------------------------------------------

    pub(super) fn render_main(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A playlist page showing a moving cover records it again while laying out.
        *self.cover_slot.borrow_mut() = None;
        let body: AnyElement = if self.page != super::browse::Page::Engine {
            self.render_page(cx)
        } else {
            match self.eng.view {
            View::Search => self.render_search(cx).into_any_element(),
            View::Artist => self.render_artist(cx).into_any_element(),
            View::Album => self.render_album(cx).into_any_element(),
            View::Stats => self.render_stats(cx).into_any_element(),
            View::Settings => self.render_settings(window, cx).into_any_element(),
            View::Visualizer => self.render_studio(cx).into_any_element(),
            _ => self.render_songs(window, cx).into_any_element(),
            }
        };
        let can_back = !self.back.is_empty();
        let can_fwd = !self.fwd.is_empty();
        let nav = div()
            .absolute()
            .top(px(6.))
            .left(px(8.))
            .flex()
            .gap(px(2.))
            .child(
                icon_button("nav-back", "chevron-left", 14., if can_back { text() } else { text3() })
                    .bg(hsla(0., 0., 0., 0.25))
                    .on_click(cx.listener(|this, _, _, cx| this.nav_back(cx))),
            )
            .child(
                icon_button("nav-fwd", "chevron-right", 14., if can_fwd { text() } else { text3() })
                    .bg(hsla(0., 0., 0., 0.25))
                    .on_click(cx.listener(|this, _, _, cx| this.nav_forward(cx))),
            );
        div()
            .id("main")
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(
                // Every page change fades the new page in.
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(body)
                    .with_animation(
                        ("page-fade", self.view_epoch),
                        gpui::Animation::new(std::time::Duration::from_millis(anim_ms(260))).with_easing(gpui::ease_out_quint()),
                        |el, d| el.opacity(0.25 + 0.75 * d),
                    ),
            )
            .child(nav)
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
        let available = f32::from(window.viewport_size().width) - self.sidebar_w()
            - if self.panel_shown() { self.panel_w() } else { 0. };
        let compact = available < 590.;
        let narrow = available < 460.;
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
            .w(px(if compact { 105. } else { 200. }))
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
        // Playlists show their cover beside the title (a custom one, else the first song's art).
        let pl_cover = match self.eng.view {
            View::Playlist(i) if !compact && self.page == super::browse::Page::Engine => Some(self.playlist_cover_tile(i, HEADER_H - 46., cx)),
            _ => None,
        };
        let has_cover = pl_cover.is_some();
        let header = div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(-off))
            .h(px(HEADER_H))
            .px(px(32.))
            .pt(px(if compact { 10. } else { 34. }))
            .when(has_cover, |d| d.pl(px(32. + HEADER_H - 46. + 22.)))
            .flex()
            .flex_col()
            .gap(px(4.))
            .when_some(pl_cover, |d, c| d.child(div().absolute().left(px(32.)).top(px(36.)).child(c)))
            .child(div().when(compact, |d| d.pl(px(56.))).truncate().font_family(font_display()).text_size(px(30.)).font_weight(gpui::FontWeight::BOLD).child(SharedString::from(self.list_title())))
            .child(div().text_size(px(13.)).text_color(text2()).child(subtitle))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .when(compact, |d| d.flex_wrap()).pt(px(if compact { 2. } else { 14. }))
                    .child(pill_button("play-all", "play", "Play", true).on_click(cx.listener(|this, _, _, cx| this.play_all(false, cx))))
                    .child(pill_button("shuffle-all", "shuffle", "Shuffle", false).on_click(cx.listener(|this, _, _, cx| this.play_all(true, cx))))
                    .child(div().flex_1())
                    .when(is_queue && queued > 0, |d| {
                        d.child(soft_button("clear-q", Some("trash"), "Clear Queue").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ClearQueue, cx))))
                    })
                    .when(!is_queue, |d| d.child(filter_box))
                    // Playlists keep the order they were put in, or the one their rules set.
                    .when(!is_queue && !matches!(self.eng.view, View::Playlist(_)), |d| {
                        d.child(
                            soft_button("sort", Some("sliders"), if compact { "Sort".to_string() } else { sort_label })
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
            .when(!narrow, |d| d.child(div().w(gpui::relative(0.3)).flex_none().child("Album")))
            .when(!compact, |d| d.child(super::browse::streams_header()))
            .child(div().w(px(36.)).flex_none())
            .child(div().w(px(56.)).flex_none().flex().justify_end().child(icon("clock").size(px(12.)).text_color(text3())));

        // Only the rows on screen are built.
        let first = (((off - HEADER_H - COLS_H) / ROW_H).floor().max(0.)) as usize;
        let last = ((((off + vh) - HEADER_H - COLS_H) / ROW_H).ceil().max(0.) as usize + 1).min(n);
        let playing = self.eng.player.current_file.clone();
        let selected = if self.row_picked { self.eng.track_state.selected() } else { None };
        if self.pl_ui.marks_epoch != self.view_epoch {
            self.marks_clear();
            self.pl_ui.marks_epoch = self.view_epoch;
        }
        // Rows of a playlist (unfiltered, so row == position in the playlist) can be dragged.
        let drag_pl = self.own_playlist().filter(|_| self.eng.library_filter.is_empty());

        let mut rows: Vec<AnyElement> = Vec::with_capacity(last.saturating_sub(first));
        for ix in first..last {
            let Some(fname) = self.eng.track_list.get(ix).cloned() else { break };
            let Some(e) = self.eng.lib.entries.get(&fname).cloned() else { continue };
            let thumb = self.thumbs.get(&self.eng, &fname);
            let is_cur = playing.as_deref() == Some(fname.as_str());
            let marked = self.pl_ui.marked.contains(&fname);
            let y = HEADER_H + COLS_H + ix as f32 * ROW_H - off;

            let art: AnyElement = match thumb {
                Some(p) => img(p).size(px(40.)).rounded(px(5.)).object_fit(ObjectFit::Cover).into_any_element(),
                None => art_placeholder(40., 5.).into_any_element(),
            };
            let indicator: AnyElement = if is_cur {
                self.now_playing_icon().into_any_element()
            } else if marked {
                div()
                    .size(px(18.))
                    .rounded_full()
                    .bg(accent_h())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon("check").size(px(10.)).text_color(hsla(0., 0., 1., 1.)))
                    .into_any_element()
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
            let f_add = fname.clone();
            let f_menu = fname.clone();
            let f_mark = fname.clone();
            let group = SharedString::from(format!("row{ix}"));

            let row = div()
                .id(("row", ix))
                .group(group.clone())
                .absolute()
                .left(px(20.))
                .right(px(20.))
                .top(px(y))
                .h(px(ROW_H - 2.))
                .flex()
                .items_center()
                .px(px(12.))
                .rounded(px(8.))
                .cursor_pointer()
                .when(ix % 2 == 1, |d| d.bg(hsla(0., 0., 1., 0.022)))
                .when(selected == Some(ix) || marked, |d| d.bg(selected_bg()))
                .hover(|s| s.bg(hover()))
                .when(e.stream.is_some(), |d| {
                    let f = SharedString::from(fname.clone());
                    d.on_hover(cx.listener(move |this, on: &bool, _, cx| {
                        let file = f.clone();
                        this.hover_warm(f.clone(), *on, move |eng| eng.warm_file(&file), cx);
                    }))
                })
                .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                    this.row_picked = true;
                    // Ctrl / Cmd click marks one row, Shift click marks a range (see the bar over the list).
                    if ev.modifiers().secondary() {
                        this.mark_toggle(&f_mark, ix);
                        cx.notify();
                        return;
                    }
                    if ev.modifiers().shift {
                        this.mark_range(ix);
                        cx.notify();
                        return;
                    }
                    this.marks_clear();
                    if ev.click_count() >= 2 {
                        this.play_row(ix, cx);
                    } else {
                        this.eng.track_state.select(Some(ix));
                        cx.notify();
                    }
                }))
                .when_some(drag_pl, |d, pi| {
                    let drag = PlaylistDrag { from: ix, title: SharedString::from(e.title.clone()), artist: SharedString::from(e.artist.clone()) };
                    d.cursor_grab()
                        .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                        .drag_over::<PlaylistDrag>(|st, _, _, _| st.border_t_2().border_color(accent_h()))
                        .on_drop(cx.listener(move |this, d: &PlaylistDrag, _, cx| {
                            this.drop_in_playlist(pi, d.from, ix);
                            cx.notify();
                        }))
                })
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
                        .child(self.artist_links(format!("row-ar{ix}"), &e.artist, 12., text2(), cx)),
                )
                .when(!narrow, |d| d.child(div().w(gpui::relative(0.3)).flex_none().pr(px(12.)).child(self.album_link(format!("row-al{ix}"), &e.artist, &e.album, 12.5, text2(), cx))))
                .when(!compact, |d| d.child(self.stream_cell(&e.artist, &e.title)))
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
                .child(icon_button(("playlist-add", ix), "playlist", 14., text2())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.pick_tracks(vec![], vec![f_add.clone()], cx);
                    })))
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
            // Rows cascade in when the list opens (only those visible at the time).
            if self.list.offset < 1. && ix < 16 && self.view_epoch_at.elapsed() < Duration::from_millis(900) {
                rows.push(
                    super::fade_up_delayed(row, ("row-in", self.view_epoch * 64 + ix), 340, ix as u64 * 22, 10.).into_any_element(),
                );
            } else {
                rows.push(row.into_any_element());
            }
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
                this.notify_pane(super::panes::PaneKind::Main, cx);
            }))
            // Dragging near the top or bottom edge scrolls the list.
            .when(drag_pl.is_some(), |d| {
                d.on_drag_move(cx.listener(|this, ev: &gpui::DragMoveEvent<PlaylistDrag>, _, cx| {
                    let b = ev.bounds;
                    let y = f32::from(ev.event.position.y - b.origin.y);
                    let h = f32::from(b.size.height);
                    let edge = 56.;
                    let v = if y < edge { -(edge - y) / edge } else if y > h - edge { (y - (h - edge)) / edge } else { 0. };
                    if v != 0. {
                        this.list.target = (this.list.target + v * 18.).clamp(0., this.list.max());
                        cx.notify();
                    }
                }))
            })
            .child(bounds_probe_h(viewport))
            .child(header)
            .when(!empty, |d| d.child(cols))
            .children(rows)
            // Below the last row: dropping here moves a song to the end of the playlist.
            .when_some(drag_pl.map(|pi| (pi, n)), |d, (pi, n)| {
                let top = HEADER_H + COLS_H + n as f32 * ROW_H - off;
                d.child(
                    div()
                        .id("pl-drop-end")
                        .absolute()
                        .left(px(20.))
                        .right(px(20.))
                        .top(px(top))
                        .h(px(ROW_H))
                        .drag_over::<PlaylistDrag>(|st, _, _, _| st.border_t_2().border_color(accent_h()))
                        .on_drop(cx.listener(move |this, d: &PlaylistDrag, _, cx| {
                            this.drop_in_playlist(pi, d.from, n);
                            cx.notify();
                        })),
                )
            })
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
                            format!("No matches for “{}”", self.eng.library_filter)
                        } else if is_queue {
                            "Your queue is empty".to_string()
                        } else if matches!(self.eng.view, View::Playlist(_)) {
                            "This playlist is empty".to_string()
                        } else {
                            "No songs here yet".to_string()
                        }))
                        .child(div().text_size(px(12.5)).text_color(text2()).child(if !self.eng.library_filter.is_empty() {
                            "Try another word, or clear the filter."
                        } else if is_queue {
                            "Right-click a song and choose Play Next or Add to Queue."
                        } else if self.own_playlist().is_some() {
                            "Right-click a song and choose Add to Playlist."
                        } else if matches!(self.eng.view, View::Playlist(_)) {
                            "No song matches its rules yet. Right-click it in the sidebar to edit them."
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

