//! Free-form scrolling pages: search results (songs + releases), artist profiles and albums.

use gpui::{
    canvas, div, hsla, img, prelude::*, px, AnyElement, ClickEvent, Context, Div, ObjectFit,
    ScrollWheelEvent, SharedString,
};

use super::{bar::bounds_probe_h, fade_up, library::selected_bg, style::*, Player};
use crate::{artist::AlbumSummary, downloader::SpotifyTrackSpec, ArtistTab, ButtonAction, Job, SearchTab, View};

/// Where a remote track row comes from (decides which engine download call to use).
#[derive(Clone, Copy)]
enum SpecSource {
    Artist,
    Album,
}

impl Player {
    fn selected_download(&self, job: &Job) -> Option<usize> {
        self.download_selection.iter().position(|j| j.same_recording(job))
    }

    fn toggle_download(&mut self, job: Job, cx: &mut Context<Self>) {
        if let Some(i) = self.selected_download(&job) {
            self.download_selection.remove(i);
        } else {
            self.download_selection.push(job);
        }
        cx.notify();
    }

    fn selection_bar(&self, cx: &mut Context<Self>) -> Div {
        let n = self.download_selection.len();
        if n == 0 {
            return div().text_size(px(12.)).text_color(text3()).child("Ctrl-click to select · Shift-click for a range");
        }
        div().flex().gap(px(8.)).items_center()
            .child(pill_button("add-selected", "plus", format!("Add {n} to playlist"), true)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.pick_tracks(this.download_selection.clone(), vec![], cx);
                })))
            .child(soft_button("clear-selected", Some("x"), "Clear").on_click(cx.listener(|this, _, _, cx| {
                this.selection_anchor = None;
                this.download_selection.clear();
                cx.notify();
            })))
    }

    /// Wraps a page in the shared smooth scroller. The content measures its own height.
    pub(super) fn scroll_page(&mut self, id: &'static str, content: Div, cx: &mut Context<Self>) -> impl IntoElement {
        self.list.content = self.page_h.get() + 40.;
        let off = self.list.offset;
        let viewport = self.list.viewport.clone();
        let h = self.page_h.clone();
        let w = self.page_w.clone();
        let body = div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(-off))
            .child(
                canvas(
                    move |b, _, _| {
                        h.set(f32::from(b.size.height));
                        w.set(f32::from(b.size.width));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(content);
        let page = div()
            .id((id, self.view_epoch))
            .relative()
            .size_full()
            .overflow_hidden()
            .on_scroll_wheel(cx.listener(move |this, ev: &ScrollWheelEvent, _, cx| {
                let previous = this.list.target;
                this.list.wheel(ev);
                if id == "search" && !this.eng.more_failed && this.list.target > previous
                    && this.list.max() - this.list.target < 270. {
                    this.eng.load_more_songs();
                }
                this.notify_pane(super::panes::PaneKind::Main, cx);
            }))
            .child(bounds_probe_h(viewport))
            .child(body)
            .child(self.scroll_indicator());
        fade_up(page, (id, self.view_epoch), 320, 10.)
    }

    fn dots(&self, c: gpui::Hsla) -> Div {
        let t = self.elapsed();
        div().flex().gap(px(6.)).children((0..3).map(move |i| {
            let a = ((t * 5. - i as f32 * 0.7).sin() * 0.5 + 0.5) * 0.8 + 0.2;
            div().size(px(8.)).rounded_full().bg(c).opacity(a)
        }))
    }

    fn loading_page(&self, label: String) -> Div {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.))
            .child(self.dots(text()))
            .child(div().text_size(px(13.)).text_color(text2()).child(SharedString::from(label)))
    }

    fn remote_thumb(&self, url: Option<&str>) -> Option<std::path::PathBuf> {
        url.and_then(|u| self.eng.thumbs.get(&format!("url:{u}")).cloned())
    }

    // ----- shared pieces ------------------------------------------------------

    fn album_card(&self, key: (&'static str, usize), a: &AlbumSummary, cx: &mut Context<Self>) -> impl IntoElement {
        let thumb = self.remote_thumb(a.cover_url.as_deref());
        let (id, title) = (a.id, a.title.clone());
        let group = SharedString::from(format!("{}{}", key.0, key.1));
        let sub = [a.release_year.clone(), a.type_badge().to_lowercase()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .map(|s| if s == "ep" { "EP".into() } else { capitalize(&s) })
            .collect::<Vec<_>>()
            .join(" · ");
        let highlight = self.link_hover.as_ref() == Some(&group);
        self.linked(div().id(key), group.clone(), cx)
            .rounded(px(8.))
            .when(highlight, |d| d.bg(hover()))
            .group(group.clone())
            .flex()
            .flex_col()
            .gap(px(6.))
            .w(px(168.))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.eng.view == View::Album {
                    this.open_page(super::browse::Page::Engine, cx);
                }
                this.eng.open_album_by_id(id, &title);
                cx.notify();
            }))
            .child(
                div()
                    .relative()
                    .size(px(168.))
                    .rounded(px(8.))
                    .overflow_hidden()
                    .shadow_md()
                    .child(match thumb {
                        Some(p) => img(p).size_full().object_fit(ObjectFit::Cover).into_any_element(),
                        None => art_placeholder_icon(168., 8., "disc").into_any_element(),
                    })
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .bg(hsla(0., 0., 0., 0.28))
                            .opacity(0.)
                            .group_hover(group.clone(), |s| s.opacity(1.))
                            .flex()
                            .items_end()
                            .justify_start()
                            .p(px(10.))
                            .child(
                                div()
                                    .size(px(34.))
                                    .rounded_full()
                                    .bg(accent_h())
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .shadow_md()
                                    .child(icon("album").size(px(15.)).text_color(hsla(0., 0., 1., 1.))),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().truncate().text_size(px(13.)).font_weight(gpui::FontWeight::MEDIUM).when(highlight, |s| s.underline()).child(SharedString::from(a.title.clone())))
                    .child(div().truncate().text_size(px(12.)).text_color(text2()).child(SharedString::from(sub))),
            )
    }

    pub(super) fn album_grid(&self, prefix: &'static str, albums: &[AlbumSummary], cx: &mut Context<Self>) -> Div {
        if albums.is_empty() {
            return empty_state("disc", "Nothing here yet", "Try another tab, or search for something else.");
        }
        let mut grid = div().flex().flex_wrap().gap(px(22.));
        for (i, a) in albums.iter().enumerate() {
            grid = grid.child(self.album_card((prefix, i), a, cx));
        }
        grid
    }

    /// One row of a remote (not yet downloaded) track list: artist top tracks / album tracks.
    fn spec_row(&mut self, src: SpecSource, ix: usize, tr: &SpotifyTrackSpec, show_art: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let streams = self.stream_cell(&tr.artist, &tr.title);
        let performers = match src {
            SpecSource::Album => self.eng.album_detail.as_ref()
                .and_then(|a| a.credits.tracks.get(ix))
                .map(|(_, names)| names).filter(|s| !s.is_empty()).unwrap_or(&tr.artist),
            SpecSource::Artist => &tr.artist,
        };
        let spec = Job::from_spec(tr, None);
        let saved = self.eng.is_saved(&tr.title, &tr.artist, tr.duration_sec);
        let downloading = self
            .eng
            .active_job
            .as_ref()
            .is_some_and(|j| j.same_recording(&spec));
        let queued = !downloading
            && self.eng.jobs.iter().any(|j| j.same_recording(&spec));
        let playing_now = self
            .eng
            .player
            .current_file
            .as_deref()
            .and_then(|f| self.eng.lib.entries.get(f))
            .is_some_and(|e| e.title.eq_ignore_ascii_case(&tr.title)
                && crate::names::same_lead(&e.artist, &tr.artist)
                && crate::cache::duration_matches(e.duration_sec, tr.duration_sec));
        let group = SharedString::from(format!("spec{ix}"));
        let status: AnyElement = if downloading {
            div().size(px(8.)).rounded_full().bg(accent_h()).opacity(0.4 + 0.6 * ((self.elapsed() * 4.).sin() * 0.5 + 0.5)).into_any_element()
        } else if queued {
            div().text_size(px(11.)).text_color(text3()).child("Queued").into_any_element()
        } else if saved {
            icon("check").size(px(13.)).text_color(text3()).into_any_element()
        } else {
            // Single songs download from the right-click menu.
            div().into_any_element()
        };
        let lead: AnyElement = if playing_now {
            self.now_playing_icon().into_any_element()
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
                        .child(icon("play").size(px(13.)).text_color(text())),
                )
                .into_any_element()
        };
        let art = show_art.then(|| match self.remote_thumb(tr.cover_url.as_deref()) {
            Some(p) => img(p).size(px(40.)).rounded(px(5.)).object_fit(ObjectFit::Cover).into_any_element(),
            None => art_placeholder(40., 5.).into_any_element(),
        });
        let job = Job::from_spec(tr, None);
        let warm = job.clone();
        let picked = self.selected_download(&job).is_some();
        let narrow = compact(self.page_w.get());
        div()
            .id(("spec", ix))
            .on_mouse_down(gpui::MouseButton::Right, self.remote_click(Job::from_spec(tr, None), cx))
            .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                let job = warm.clone();
                this.hover_warm(SharedString::from(format!("spec:{ix}:{}", job.title)), *on, move |eng| eng.warm_job(&job), cx);
            }))
            .group(group)
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(54.))
            .px(px(12.))
            .rounded(px(8.))
            .cursor_pointer()
            .when(ix % 2 == 1, |d| d.bg(hsla(0., 0., 1., 0.022)))
            .when(picked, |d| d.bg(selected_bg()))
            .hover(|s| s.bg(hover()))
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                if ev.modifiers().shift {
                    let start = *this.selection_anchor.get_or_insert(ix);
                    this.download_selection = (start.min(ix)..=start.max(ix)).filter_map(|i| match src {
                        SpecSource::Artist => this.eng.artist_profile.as_ref()?.top_tracks.get(i),
                        SpecSource::Album => this.eng.album_detail.as_ref()?.tracks.get(i),
                    }.map(|tr| Job::from_spec(tr, None))).collect();
                    cx.notify();
                    return;
                }
                this.selection_anchor = Some(ix);
                if ev.modifiers().control {
                    this.toggle_download(job.clone(), cx);
                    return;
                }
                match src {
                    SpecSource::Artist => this.eng.start_artist_download_track(ix, true),
                    SpecSource::Album => this.eng.start_album_download_track(ix, true),
                }
                cx.notify();
            }))
            .child(div().w(px(22.)).flex_none().flex().justify_center().child(lead))
            .children(art)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_size(px(13.)).font_weight(gpui::FontWeight::MEDIUM).text_color(if playing_now { accent_h() } else { text() }).child(SharedString::from(tr.title.clone())))
                    .child(self.artist_links(format!("spec-artist-{ix}"), performers, 12., text2(), cx)),
            )
            .when(show_art && !narrow, |d| d.child(self.album_link(format!("spec-album-{ix}"), &tr.artist, &tr.album, 12.5, text2(), cx).w(gpui::relative(0.28)).flex_none()))
            .child(streams)
            .child(icon_button(("spec-add", ix), "plus", 14., text2())
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.pick_tracks(vec![spec.clone()], vec![], cx);
                })))
            .child(div().w(px(56.)).flex_none().flex().justify_center().child(status))
            .child(div().w(px(44.)).flex_none().flex().justify_end().text_size(px(12.)).text_color(text2()).child(if tr.duration_sec > 0 { fmt_time(tr.duration_sec as f64) } else { String::new() }))
    }

    // ----- search -------------------------------------------------------------

    /// Streams cell for a search row: the play count YouTube Music already gave, else a lookup
    /// (catalog popularity bars while it runs). Nothing has to be downloaded first.
    fn search_streams(&mut self, r: &crate::downloader::SearchResult) -> Div {
        use super::listens::Stat;
        if self.eng.lib.ui.hide_listen_counts {
            return super::browse::listen_cell(None, false);
        }
        if r.plays > 0 {
            return super::browse::listen_cell(Some(Stat { youtube: Some(r.plays), ..Default::default() }), false);
        }
        let (title, artist) = r.song_name();
        let stat = self.listens.track(&artist, &title).filter(|s| s.cell().0.is_some() || s.cell().1 > 0.);
        let waiting = self.listens.waiting(&artist, &title);
        let stat = stat.or_else(|| (r.rank > 0).then(|| Stat { rank: Some(r.rank), ..Default::default() }));
        super::browse::listen_cell(stat, waiting)
    }

    /// One online song. `compact` drops the album column (for the narrow "Songs" box).
    fn search_row(&mut self, ix: usize, r: &crate::downloader::SearchResult, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        let (title, artist) = r.song_name();
        let row = Job::from_upload(r);
        let saved = self.eng.saved_ids.contains(&r.id) || self.eng.is_saved(&title, &artist, r.seconds());
        let add_job = row.clone();
        let play = row.clone();
        let thumb = self.remote_thumb((!r.thumbnail.is_empty()).then_some(r.thumbnail.as_str()))
            .or_else(|| self.eng.thumbs.get(&format!("yt:{}", r.id)).cloned());
        let downloading = self.eng.active_job.as_ref().is_some_and(|j| j.same_recording(&row));
        let queued = self.eng.jobs.iter().any(|j| j.same_recording(&row));
        // Single songs are saved from the right-click menu; the cell only reports state.
        let status: AnyElement = if downloading {
            div().size(px(8.)).rounded_full().bg(accent_h()).opacity(0.4 + 0.6 * ((self.elapsed() * 4.).sin() * 0.5 + 0.5)).into_any_element()
        } else if queued {
            div().text_size(px(11.)).text_color(text3()).child("Queued").into_any_element()
        } else if saved {
            div().text_size(px(11.)).text_color(text3()).child("In Library").into_any_element()
        } else {
            div().into_any_element()
        };
        let streams = self.search_streams(r);
        let source = r.source_label();
        let (warm, warm_key) = (row.clone(), SharedString::from(format!("sr:{}", r.id)));
        let group = SharedString::from(format!("sr-g{ix}-{compact}"));
        let key = if compact { "sr-top" } else { "sr" };
        let picked = self.selected_download(&row).is_some();
        let slim = compact || super::style::compact(self.page_w.get());
        div()
            .id((key, ix))
            .group(group.clone())
            .on_mouse_down(gpui::MouseButton::Right, self.remote_click(row, cx))
            .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                let job = warm.clone();
                this.hover_warm(warm_key.clone(), *on, move |eng| eng.warm_job(&job), cx);
            }))
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(54.))
            .px(px(12.))
            .rounded(px(8.))
            .cursor_pointer()
            .when(!compact && ix % 2 == 1, |d| d.bg(hsla(0., 0., 1., 0.022)))
            .when(picked, |d| d.bg(selected_bg()))
            .when(!compact && self.row_picked && self.eng.search_state.selected() == Some(ix), |d| d.bg(selected_bg()))
            .hover(|s| s.bg(hover()))
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                if ev.modifiers().shift {
                    let start = *this.selection_anchor.get_or_insert(ix);
                    this.download_selection = (start.min(ix)..=start.max(ix)).filter_map(|i| this.eng.search_results.get(i).map(Job::from_upload)).collect();
                    cx.notify();
                    return;
                }
                this.selection_anchor = Some(ix);
                if ev.modifiers().control {
                    this.toggle_download(play.clone(), cx);
                    return;
                }
                this.row_picked = true;
                this.eng.search_state.select(Some(ix));
                let mut job = play.clone();
                job.play = true;
                this.eng.request_track(job);
                cx.notify();
            }))
            .child(
                div()
                    .relative()
                    .size(px(40.))
                    .flex_none()
                    .child(match thumb {
                        Some(p) => img(p).size(px(40.)).rounded(px(5.)).object_fit(ObjectFit::Cover).into_any_element(),
                        None => art_placeholder(40., 5.).into_any_element(),
                    })
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .rounded(px(5.))
                            .bg(hsla(0., 0., 0., 0.45))
                            .flex()
                            .items_center()
                            .justify_center()
                            .opacity(0.)
                            .group_hover(group, |s| s.opacity(1.))
                            .child(icon("play").size(px(14.)).text_color(hsla(0., 0., 1., 1.))),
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
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .min_w_0()
                            .child(div().truncate().text_size(px(13.)).font_weight(gpui::FontWeight::MEDIUM).child(SharedString::from(title)))
                            .children(source.map(|s| {
                                div()
                                    .flex_none()
                                    .px(px(5.))
                                    .rounded(px(4.))
                                    .border_1()
                                    .border_color(separator())
                                    .text_size(px(9.5))
                                    .text_color(text3())
                                    .child(s)
                            })),
                    )
                    .child(self.artist_links(format!("{key}-artist-{ix}"), &artist, 12., text2(), cx)),
            )
            .when(!slim, |d| d.child(self.album_link(format!("search-album-{ix}"), &artist, &r.album, 12.5, text2(), cx).w(gpui::relative(0.26)).flex_none()))
            .child(streams)
            .child(icon_button((if compact { "top-add" } else { "sr-add" }, ix), "plus", 14., text2())
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.pick_tracks(vec![add_job.clone()], vec![], cx);
                })))
            .when(!slim, |d| d.child(div().w(px(70.)).flex_none().flex().justify_center().child(status)))
            .child(div().w(px(44.)).flex_none().flex().justify_end().text_size(px(12.)).text_color(text2()).child(SharedString::from(r.duration.clone())))
            .into_any_element()
    }

    /// The big "Top result" card: the artist, song or album the query is about.
    fn top_result_card(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        use crate::search::TopHit;
        let top = self.eng.search_top.clone()?;
        let (art, round, title, kind, sub): (Option<std::path::PathBuf>, bool, String, &'static str, String) = match &top {
            TopHit::Artist(a) => (
                self.remote_thumb(a.picture.as_deref()),
                true,
                a.name.clone(),
                "Artist",
                if a.fans > 0 { format!("{} fans", super::listens::compact(a.fans)) } else { String::new() },
            ),
            TopHit::Song(r) => {
                let (t, artist) = r.song_name();
                let thumb = self.remote_thumb((!r.thumbnail.is_empty()).then_some(r.thumbnail.as_str()))
                    .or_else(|| self.eng.thumbs.get(&format!("yt:{}", r.id)).cloned());
                (thumb, false, t, "Song", artist)
            }
            TopHit::Album(a) => (
                self.remote_thumb(a.cover_url.as_deref()),
                false,
                a.title.clone(),
                if a.record_type == "single" { "Single" } else if a.record_type == "ep" { "EP" } else { "Album" },
                [a.artist.clone(), a.release_year.clone()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "),
            ),
        };
        let size = 104.;
        let art_el = match art {
            Some(p) => img(p).size(px(size)).when(round, |i| i.rounded_full()).when(!round, |i| i.rounded(px(8.))).object_fit(ObjectFit::Cover).into_any_element(),
            None => art_placeholder_icon(size, if round { size / 2. } else { 8. }, if round { "mic-artist" } else { "disc" }).into_any_element(),
        };
        let action = top.clone();
        Some(
            div()
                .id("top-result")
                .group("top-result")
                .relative()
                .flex()
                .flex_col()
                .gap(px(14.))
                .p(px(20.))
                .rounded(px(12.))
                .bg(card())
                .border_1()
                .border_color(separator())
                .cursor_pointer()
                .hover(|s| s.bg(hover()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    match &action {
                        TopHit::Artist(a) => this.goto_artist(&a.name, cx),
                        TopHit::Song(r) => {
                            let mut job = Job::from_upload(r);
                            job.play = true;
                            this.eng.request_track(job);
                        }
                        TopHit::Album(a) => {
                            if this.eng.view == View::Album {
                                this.open_page(super::browse::Page::Engine, cx);
                            }
                            this.eng.open_album_by_id(a.id, &a.title);
                        }
                    }
                    cx.notify();
                }))
                .when(matches!(top, TopHit::Song(_)), |d| {
                    let job = match &top {
                        TopHit::Song(r) => Job::from_upload(r),
                        _ => unreachable!(),
                    };
                    d.on_mouse_down(gpui::MouseButton::Right, self.remote_click(job, cx))
                })
                .child(art_el)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(div().truncate().font_family(font_display()).text_size(px(26.)).font_weight(gpui::FontWeight::BOLD).child(SharedString::from(title)))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .min_w_0()
                                .child(
                                    div()
                                        .flex_none()
                                        .px(px(8.))
                                        .py(px(2.))
                                        .rounded_full()
                                        .bg(hsla(0., 0., 1., 0.08))
                                        .text_size(px(11.))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child(kind),
                                )
                                .child(div().truncate().text_size(px(13.)).text_color(text2()).child(SharedString::from(sub))),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .right(px(18.))
                        .bottom(px(18.))
                        .size(px(46.))
                        .rounded_full()
                        .bg(accent_h())
                        .shadow_lg()
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(0.)
                        .group_hover("top-result", |s| s.opacity(1.))
                        .child(icon(if matches!(top, TopHit::Song(_)) { "play" } else { "chevron-right" }).size(px(18.)).text_color(hsla(0., 0., 1., 1.))),
                )
                .into_any_element(),
        )
    }

    /// Library songs that match the query: playable at once, no download.
    fn search_library_rows(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        if self.eng.search_library.is_empty() {
            return None;
        }
        let mut list = div().flex().flex_col().mx(px(-12.));
        for (i, f) in self.eng.search_library.clone().into_iter().enumerate() {
            let Some(e) = self.eng.lib.entries.get(&f).cloned() else { continue };
            let thumb = self.thumbs.get(&self.eng, &f);
            let streams = self.stream_cell(&e.artist, &e.title);
            let playing = self.eng.player.current_file.as_deref() == Some(f.as_str());
            let file = f.clone();
            list = list.child(
                div()
                    .id(("sr-lib", i))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .h(px(54.))
                    .px(px(12.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(hover()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.eng.play_filename(&file, true);
                        cx.notify();
                    }))
                    .child(match thumb {
                        Some(p) => img(p).size(px(40.)).rounded(px(5.)).object_fit(ObjectFit::Cover).into_any_element(),
                        None => art_placeholder(40., 5.).into_any_element(),
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().text_size(px(13.)).font_weight(gpui::FontWeight::MEDIUM).text_color(if playing { accent_h() } else { text() }).child(SharedString::from(e.title.clone())))
                            .child(self.artist_links(format!("sr-lib-artist-{i}"), &e.artist, 12., text2(), cx)),
                    )
                    .child(self.album_link(format!("sr-lib-album-{i}"), &e.artist, &e.album, 12.5, text2(), cx).w(gpui::relative(0.26)).flex_none())
                    .child(streams)
                    .child(div().w(px(70.)).flex_none().flex().justify_center().text_size(px(11.)).text_color(text3()).child(if e.downloaded { "Downloaded" } else { "Saved" }))
                    .child(div().w(px(44.)).flex_none().flex().justify_end().text_size(px(12.)).text_color(text2()).child(fmt_time(e.duration_sec as f64))),
            );
        }
        Some(div().flex().flex_col().gap(px(8.)).child(section_title("In Your Library")).child(list))
    }

    /// Round artist avatars ("Artists" shelf).
    fn search_artist_shelf(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        let artists = self.eng.search_artists.clone();
        if artists.is_empty() {
            return None;
        }
        let mut row = div().flex().flex_wrap().gap(px(18.));
        for (i, a) in artists.into_iter().take(6).enumerate() {
            let thumb = self.remote_thumb(a.picture.as_deref());
            let name = a.name.clone();
            let group = SharedString::from(format!("sart{i}"));
            row = row.child(
                div()
                    .id(("sart", i))
                    .group(group.clone())
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .w(px(132.))
                    .p(px(8.))
                    .rounded(px(10.))
                    .cursor_pointer()
                    .hover(|s| s.bg(hover()))
                    .on_click(cx.listener(move |this, _, _, cx| this.goto_artist(&name, cx)))
                    .child(match thumb {
                        Some(p) => img(p).size(px(112.)).rounded_full().object_fit(ObjectFit::Cover).into_any_element(),
                        None => art_placeholder_icon(112., 56., "mic-artist").into_any_element(),
                    })
                    .child(div().text_size(px(13.)).font_weight(gpui::FontWeight::MEDIUM).child(ellipsize(&a.name, 112., 13., cx)))
                    .child(div().text_size(px(11.5)).text_color(text3()).child(if a.fans > 0 { format!("{} fans", super::listens::compact(a.fans)) } else { "Artist".into() })),
            );
        }
        Some(div().flex().flex_col().gap(px(8.)).child(section_title("Artists")).child(row))
    }

    pub(super) fn render_search(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.eng.busy;
        let tab = self.eng.search_tab;
        let n_songs = self.eng.search_results.len();
        let n_rel = self.eng.search_albums_list.len();
        let title = if self.eng.last_search_query.is_empty() {
            "Search".to_string()
        } else {
            format!("“{}”", self.eng.last_search_query)
        };
        let tabs = [
            (SearchTab::Songs, if busy { "Top Results".to_string() } else { format!("Top Results · {n_songs} songs") }),
            (SearchTab::AllReleases, format!("All Releases · {n_rel}")),
            (SearchTab::Albums, "Albums".to_string()),
            (SearchTab::Eps, "EPs".to_string()),
            (SearchTab::Singles, "Singles".to_string()),
        ];
        let mut seg = segmented();
        for (i, (t, label)) in tabs.into_iter().enumerate() {
            seg = seg.child(segment(("stab", i), label, t == tab).on_click(cx.listener(move |this, _, _, cx| {
                this.list.reset();
                this.act(ButtonAction::SearchTab(t), cx)
            })));
        }
        let header = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(div().truncate().font_family(font_display()).text_size(px(28.)).font_weight(gpui::FontWeight::BOLD).child(SharedString::from(title)))
            .child(div().text_size(px(13.)).text_color(text2()).child(if busy {
                "Searching…".to_string()
            } else if tab == SearchTab::Songs {
                "Click to play · Right-click for more · Ctrl-click to select".to_string()
            } else {
                "Open a release to see its songs".to_string()
            }))
            .child(div().pt(px(10.)).child(seg));

        let mut page = div().flex().flex_col().gap(px(22.)).px(px(32.)).pt(px(30.)).pb(px(40.)).child(header);
        if tab == SearchTab::Songs {
            use crate::downloader::SongFilter;
            let overview = !busy && self.eng.song_filter == SongFilter::All;
            // Top result + the first songs side by side, then library, artists and releases.
            let mut skip = 0;
            if overview {
                if let Some(card) = self.top_result_card(cx) {
                    skip = n_songs.min(4);
                    let rows: Vec<_> = self.eng.search_results.iter().take(skip).cloned().collect();
                    let mut right = div().flex().flex_col().flex_1().min_w_0().gap(px(8.)).child(section_title("Songs"));
                    let mut list = div().flex().flex_col().mx(px(-12.));
                    for (ix, r) in rows.iter().enumerate() {
                        list = list.child(self.search_row(ix, r, true, cx));
                    }
                    right = right.child(list);
                    page = page.child(
                        div()
                            .flex()
                            .gap(px(28.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.))
                                    .w(gpui::relative(0.4))
                                    .min_w(px(260.))
                                    .flex_none()
                                    .child(section_title("Top Result"))
                                    .child(card),
                            )
                            .child(right),
                    );
                }
                if let Some(lib) = self.search_library_rows(cx) {
                    page = page.child(lib);
                }
                if let Some(artists) = self.search_artist_shelf(cx) {
                    page = page.child(artists);
                }
                if !self.eng.search_albums_list.is_empty() {
                    let albums: Vec<_> = self.eng.search_albums_list.iter().take(5).cloned().collect();
                    let mut row = div().flex().gap(px(22.)).overflow_hidden();
                    for (i, a) in albums.iter().enumerate() {
                        row = row.child(self.album_card(("salb-top", i), a, cx));
                    }
                    page = page.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex()
                                    .items_end()
                                    .justify_between()
                                    .child(section_title("Albums & Singles"))
                                    .child(
                                        div()
                                            .id("salb-all")
                                            .text_size(px(12.5))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(text2())
                                            .cursor_pointer()
                                            .hover(|s| s.text_color(text()))
                                            .child("Show all")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.list.reset();
                                                this.act(ButtonAction::SearchTab(SearchTab::AllReleases), cx)
                                            })),
                                    ),
                            )
                            .child(row),
                    );
                }
            }
            if !busy {
                let mut filters = segmented();
                for (i, (kind, label)) in [
                    (SongFilter::All, "All"), (SongFilter::Studio, "Studio"),
                    (SongFilter::Live, "Live"), (SongFilter::Remix, "Remixes"),
                    (SongFilter::YouTube, "YouTube"), (SongFilter::SoundCloud, "SoundCloud"),
                ].into_iter().enumerate() {
                    filters = filters.child(segment(("song-filter", i), label, self.eng.song_filter == kind)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.eng.filter_songs(kind);
                            this.list.reset();
                            this.row_picked = false;
                            this.selection_anchor = None;
                this.download_selection.clear();
                            cx.notify();
                        })));
                }
                page = page.child(
                    div()
                        .flex()
                        .items_end()
                        .justify_between()
                        .gap(px(12.))
                        .child(section_title(if skip > 0 { "More Songs" } else { "Songs" }))
                        .child(filters),
                );
            }
            let mut list = div().flex().flex_col().mx(px(-12.));
            let rows: Vec<_> = self.eng.search_results.iter().cloned().enumerate().skip(skip).collect();
            for (ix, r) in rows {
                list = list.child(self.search_row(ix, &r, false, cx));
            }
            if n_songs == 0 && !busy && !self.eng.more_pending {
                list = list.child(empty_state("search", "No matching songs", "Try another search, or pick a different filter above."));
            }
            page = page.child(self.selection_bar(cx)).child(list);
            if self.eng.more_pending {
                page = page.child(div().flex().justify_center().child("Finding more songs…"));
            } else if self.eng.more_available() {
                let label = if self.eng.more_failed { "Retry loading songs" } else { "Load more songs" };
                page = page.child(div().flex().justify_center().child(
                    soft_button("more-songs", Some("plus"), label).on_click(cx.listener(|this, _, _, cx| {
                        this.eng.load_more_songs();
                        cx.notify();
                    }))));
            }
        } else {
            let albums = self.eng.filtered_search_albums();
            page = page.child(self.album_grid("salb", &albums, cx));
        }
        if busy {
            page = page.child(div().flex().justify_center().py(px(20.)).child(self.dots(text())));
        }
        self.scroll_page("search", page, cx)
    }

    pub(super) fn render_artist(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(mut prof) = self.eng.artist_profile.clone() else {
            let name = self.eng.artist_loading_name.clone().unwrap_or_default();
            return self.loading_page(format!("Loading {name}…")).into_any_element();
        };
        // Old cached profiles may contain only the first page of releases.
        self.load_catalog(&prof.name, cx);
        if let Some(Some(records)) = self.catalogs.get(&prof.name) {
            if !records.is_empty() && prof.albums.iter().map(|a| a.id).ne(records.iter().map(|a| a.id)) {
                prof.albums.clone_from(records);
                self.eng.prime_thumbs(crate::App::artist_thumb_jobs(&prof));
                self.eng.artist_profile = Some(prof.clone());
            }
        }
        let liked = self.eng.is_artist_liked(&prof.name);
        let (secs, plays) = self.eng.stats.artist_totals(&prof.name, self.eng.active_session.as_ref());
        let avatar = self.eng.artist_avatar_path.clone();
        let tab = self.eng.artist_tab;
        let loading_more = self.eng.artist_loading_name.is_some();

        let mut meta: Vec<String> = Vec::new();
        if let Some(f) = prof.fans {
            meta.push(format!("{} fans", crate::stats::fmt_commas(f)));
        }
        meta.push(format!("{} releases", prof.albums.len()));
        if plays > 0 {
            meta.push(format!("You: {} plays · {}", plays, crate::stats::fmt_listen_duration(secs)));
        }

        let narrow = compact(self.page_w.get());
        let art_s = if narrow { 140. } else { 190. };
        let hero = div()
            .flex()
            .when(narrow, |d| d.flex_col().items_start())
            .when(!narrow, |d| d.items_end())
            .gap(px(if narrow { 16. } else { 28. }))
            .child(
                div().size(px(art_s)).flex_none().rounded_full().overflow_hidden().shadow_lg().child(match avatar {
                    Some(p) => img(p).size_full().rounded_full().object_fit(ObjectFit::Cover).into_any_element(),
                    None => art_placeholder_icon(art_s, art_s / 2., "user").into_any_element(),
                }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(6.))
                    .pb(px(8.))
                    .child(div().text_size(px(11.)).font_weight(gpui::FontWeight::BOLD).text_color(text3()).child("ARTIST"))
                    .child(div().truncate().font_family(font_display()).text_size(px(if narrow { 32. } else { 42. })).font_weight(gpui::FontWeight::BOLD).child(SharedString::from(prof.name.clone())))
                    .child(div().text_size(px(13.)).text_color(text2()).child(SharedString::from(meta.join("  ·  "))))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(10.))
                            .pt(px(12.))
                            .when(!prof.top_tracks.is_empty(), |d| {
                                d.child(pill_button("ar-play", "play", "Play", true).on_click(cx.listener(|this, _, _, cx| {
                                    this.eng.start_artist_download_track(0, true);
                                    cx.notify();
                                })))
                            })
                            .child(
                                pill_button("ar-follow", if liked { "check" } else { "plus" }, if liked { "Following" } else { "Follow" }, false)
                                    .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleLikeArtist, cx))),
                            )
                            .child(
                                pill_button("ar-import", "download", "Download All", false)
                                    .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ArtistImportAll, cx))),
                            ),
                    ),
            );

        let n_of = |kind: &[&str]| prof.albums.iter().filter(|a| kind.contains(&a.record_type.as_str())).count();
        let tabs = [
            (ArtistTab::TopTracks, format!("Top Songs · {}", prof.top_tracks.len())),
            (ArtistTab::All, format!("All · {}", prof.albums.len())),
            (ArtistTab::Albums, format!("Albums · {}", n_of(&["album", "compile"]))),
            (ArtistTab::Eps, format!("EPs · {}", n_of(&["ep"]))),
            (ArtistTab::Singles, format!("Singles · {}", n_of(&["single"]))),
        ];
        let mut seg = segmented();
        for (i, (t, label)) in tabs.into_iter().enumerate() {
            seg = seg.child(segment(("atab", i), label, t == tab).on_click(cx.listener(move |this, _, _, cx| this.act(ButtonAction::ArtistTab(t), cx))));
        }

        let body: Div = if tab == ArtistTab::TopTracks {
            let mut list = div().flex().flex_col().mx(px(-12.));
            for (i, tr) in prof.top_tracks.iter().enumerate() {
                list = list.child(self.spec_row(SpecSource::Artist, i, tr, true, cx));
            }
            if prof.top_tracks.is_empty() {
                list = list.child(div().px(px(12.)).py(px(20.)).text_color(text3()).child("No top songs found"));
            }
            list
        } else {
            let albums = self.eng.filtered_artist_albums();
            self.album_grid("aalb", &albums, cx)
        };

        let page = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(22.))
            .px(px(32.))
            .pt(px(34.))
            .pb(px(40.))
            .child(Self::tint_wash(accent_h(), 380.))
            .child(hero)
            .child(div().flex().items_center().gap(px(12.)).child(seg).when(loading_more, |d| d.child(self.dots(text2()))))
            .when(tab == ArtistTab::TopTracks, |d| d.child(self.selection_bar(cx)))
            .child(body);
        self.scroll_page("artist", page, cx).into_any_element()
    }

    // ----- album ------------------------------------------------------------------

    pub(super) fn render_album(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(det) = self.eng.album_detail.clone() else {
            if self.eng.album_loading_name.is_none() {
                if let Some((artist, title)) = &self.eng.album_fallback {
                    let key = super::browse::album_key(artist, title);
                    self.index.refresh(&self.eng);
                    if self.index.album(&key).is_some() {
                        return self.render_local_album(&key, cx);
                    }
                }
                return self.missing_page("Album unavailable. Go back and try again.", cx);
            }
            let name = self.eng.album_loading_name.clone().unwrap_or_default();
            return self.loading_page(format!("Loading {name}…")).into_any_element();
        };
        let cover = self.eng.album_cover_path.clone().or_else(|| self.remote_thumb(det.cover_url.as_deref()));
        let total: u64 = det.tracks.iter().map(|t| t.duration_sec).sum();
        let saved = det.tracks.iter().filter(|t| self.eng.is_saved(&t.title, &t.artist, t.duration_sec)).count();
        let year = det.release_date.split('-').next().unwrap_or("").to_string();
        let mut meta = vec![];
        if !year.is_empty() {
            meta.push(year);
        }
        meta.push(if det.tracks.len() == 1 { "1 song".into() } else { format!("{} songs", det.tracks.len()) });
        meta.push(format!("{} min", (total + 30) / 60));
        if saved > 0 {
            meta.push(format!("{saved} in library"));
        }
        let streams = self.album_streams(det.tracks.iter().map(|t| (t.artist.as_str(), t.title.as_str())));
        let can_back = !matches!(self.eng.album_return_view, View::Album);

        let narrow = compact(self.page_w.get());
        let art_s = if narrow { 150. } else { 220. };
        let hero = div()
            .flex()
            .when(narrow, |d| d.flex_col().items_start())
            .when(!narrow, |d| d.items_end())
            .gap(px(if narrow { 18. } else { 28. }))
            .child(
                div().size(px(art_s)).flex_none().rounded(px(10.)).overflow_hidden().shadow_lg().child(match cover {
                    Some(p) => img(p).size_full().object_fit(ObjectFit::Cover).into_any_element(),
                    None => art_placeholder_icon(art_s, 10., "disc").into_any_element(),
                }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(6.))
                    .pb(px(6.))
                    .child(div().text_size(px(11.)).font_weight(gpui::FontWeight::BOLD).text_color(text3()).child(det.type_badge()))
                    .child(div().font_family(font_display()).text_size(px(if narrow { 28. } else { 34. })).line_height(px(40.)).font_weight(gpui::FontWeight::BOLD).child(SharedString::from(det.title.clone())))
                    .child(self.artist_links("al-artist", if det.credits.artists.is_empty() {
                        &det.artist
                    } else { &det.credits.artists }, 18., accent_h(), cx))
                    .child(div().text_size(px(12.5)).text_color(text2()).child(SharedString::from(meta.join("  ·  "))))
                    .when_some(streams, |d, s| d.child(streams_badge(s)))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(10.))
                            .pt(px(12.))
                            .when(!det.tracks.is_empty(), |d| {
                                d.child(pill_button("al-play", "play", "Play", true).on_click(cx.listener(|this, _, _, cx| {
                                    this.eng.start_album_download_track(0, true);
                                    cx.notify();
                                })))
                            })
                            .child(pill_button("al-import", "download", "Download All", false).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::AlbumImportAll, cx))))
                            .when(can_back, |d| {
                                d.child(soft_button("al-back", Some("chevron-left"), "Back").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::AlbumBack, cx))))
                            }),
                    ),
            );

        let mut list = div().flex().flex_col().mx(px(-12.)).child(
            div()
                .flex()
                .items_center()
                .h(px(28.))
                .gap(px(12.))
                .mx(px(12.))
                .border_b_1()
                .border_color(separator())
                .text_size(px(11.5))
                .text_color(text3())
                .child(div().w(px(22.)).flex_none().flex().justify_center().child("#"))
                .child(div().flex_1().child("Title"))
                .child(super::browse::streams_header())
                .child(div().w(px(56.)).flex_none())
                .child(div().w(px(44.)).flex_none().flex().justify_end().child(icon("clock").size(px(12.)).text_color(text3()))),
        );
        for (i, tr) in det.tracks.iter().enumerate() {
            list = list.child(self.spec_row(SpecSource::Album, i, tr, false, cx));
        }
        let page = div().relative().flex().flex_col().gap(px(26.)).px(px(32.)).pt(px(34.)).pb(px(40.)).child(Self::tint_wash(accent_h(), 380.)).child(hero).child(self.selection_bar(cx)).child(list);
        self.scroll_page("album", page, cx).into_any_element()
    }
}

fn section_title(label: &'static str) -> Div {
    div().font_family(font_display()).text_size(px(20.)).font_weight(gpui::FontWeight::BOLD).child(label)
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// The big "1.2B streams" line under an album or artist title.
pub(super) fn streams_badge(label: String) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(7.))
        .pt(px(2.))
        .text_size(px(14.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(text())
        .child(icon("headphones").size(px(14.)).text_color(accent_h()))
        .child(SharedString::from(label))
}
