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
            return div().text_size(px(12.)).text_color(text3()).child("Ctrl-click songs to select multiple downloads");
        }
        div().flex().gap(px(8.)).items_center()
            .child(pill_button("save-selected", "download", format!("Download selected ({n})"), true)
                .on_click(cx.listener(|this, _, _, cx| {
                    for job in std::mem::take(&mut this.download_selection) {
                        this.eng.request_track(job);
                    }
                    cx.notify();
                })))
            .child(soft_button("clear-selected", Some("x"), "Clear").on_click(cx.listener(|this, _, _, cx| {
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
            return div().py(px(30.)).text_color(text3()).child("Nothing here");
        }
        let mut grid = div().flex().flex_wrap().gap(px(22.));
        for (i, a) in albums.iter().enumerate() {
            grid = grid.child(self.album_card((prefix, i), a, cx));
        }
        grid
    }

    /// One row of a remote (not yet downloaded) track list: artist top tracks / album tracks.
    fn spec_row(&self, src: SpecSource, ix: usize, tr: &SpotifyTrackSpec, show_art: bool, cx: &mut Context<Self>) -> impl IntoElement {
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
            div()
                .id(("spec-dl", ix))
                .rounded_full()
                .p(px(5.))
                .hover(|s| s.bg(hover()))
                .child(icon("download").size(px(14.)).text_color(text2()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    match src {
                        SpecSource::Artist => this.eng.start_artist_download_track(ix, false),
                        SpecSource::Album => this.eng.start_album_download_track(ix, false),
                    }
                    cx.notify();
                }))
                .into_any_element()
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
        div()
            .id(("spec", ix))
            .when(self.selected_download(&job).is_some(), |d| d.bg(selected_bg()))
            .on_mouse_down(gpui::MouseButton::Right, self.remote_click(Job::from_spec(tr, None), cx))
            .group(group)
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(54.))
            .px(px(12.))
            .rounded(px(8.))
            .cursor_pointer()
            .when(ix % 2 == 1, |d| d.bg(hsla(0., 0., 1., 0.022)))
            .hover(|s| s.bg(hover()))
            .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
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
            .when(show_art, |d| d.child(self.album_link(format!("spec-album-{ix}"), &tr.artist, &tr.album, 12.5, text2(), cx).w(gpui::relative(0.28)).flex_none()))
            .child(div().w(px(56.)).flex_none().flex().justify_center().child(status))
            .child(div().w(px(44.)).flex_none().flex().justify_end().text_size(px(12.)).text_color(text2()).child(if tr.duration_sec > 0 { fmt_time(tr.duration_sec as f64) } else { String::new() }))
    }

    // ----- search -------------------------------------------------------------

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
            (SearchTab::Songs, format!("Songs · {n_songs}")),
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
                "Click to play · Right-click to preview 10 seconds".to_string()
            } else {
                "Open a release to see its songs".to_string()
            }))
            .child(div().pt(px(10.)).child(seg));

        let mut page = div().flex().flex_col().gap(px(18.)).px(px(32.)).pt(px(30.)).pb(px(40.)).child(header);
        if tab == SearchTab::Songs {
            use crate::downloader::SongFilter;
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
                            this.download_selection.clear();
                            cx.notify();
                        })));
                }
                page = page.child(filters);
            }
            let mut list = div().flex().flex_col().mx(px(-12.));
            for (ix, r) in self.eng.search_results.iter().enumerate() {
                let (title, artist) = r.song_name();
                let row = Job::from_upload(r);
                let saved = self.eng.saved_ids.contains(&r.id);
                let download = row.clone();
                let play = row.clone();
                let thumb = self.eng.thumbs.get(&format!("yt:{}", r.id)).cloned();
                let downloading = self.eng.active_job.as_ref().is_some_and(|j| j.same_recording(&row));
                let queued = self.eng.jobs.iter().any(|j| j.same_recording(&row));
                let status: AnyElement = if downloading {
                    div().size(px(8.)).rounded_full().bg(accent_h()).opacity(0.4 + 0.6 * ((self.elapsed() * 4.).sin() * 0.5 + 0.5)).into_any_element()
                } else if queued {
                    div().text_size(px(11.)).text_color(text3()).child("Queued").into_any_element()
                } else if saved {
                    div().text_size(px(11.)).text_color(text3()).child("In Library").into_any_element()
                } else {
                    div()
                        .id(("sr-dl", ix))
                        .rounded_full()
                        .p(px(5.))
                        .hover(|s| s.bg(hover()))
                        .child(icon("download").size(px(14.)).text_color(text2()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.eng.request_track(download.clone());
                            cx.notify();
                        }))
                        .into_any_element()
                };
                let source = r.source_label().unwrap_or("YouTube");
                list = list.child(
                    div()
                        .id(("sr", ix))
                        .when(self.selected_download(&row).is_some(), |d| d.bg(selected_bg()))
                        .on_mouse_down(gpui::MouseButton::Right, self.remote_click(row, cx))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .h(px(54.))
                        .px(px(12.))
                        .rounded(px(8.))
                        .cursor_pointer()
                        .when(ix % 2 == 1, |d| d.bg(hsla(0., 0., 1., 0.022)))
                        .when(self.row_picked && self.eng.search_state.selected() == Some(ix), |d| d.bg(selected_bg()))
                        .hover(|s| s.bg(hover()))
                        .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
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
                                .child(div().truncate().text_size(px(13.)).font_weight(gpui::FontWeight::MEDIUM).child(SharedString::from(title)))
                                .child(self.artist_links(format!("search-artist-{ix}"), &artist, 12., text2(), cx)),
                        )
                        .child(self.album_link(format!("search-album-{ix}"), &artist, &r.album, 12.5, text2(), cx).w(gpui::relative(0.26)).flex_none())
                        .child(div().w(px(84.)).flex_none().truncate().text_size(px(11.)).text_color(text3()).child(SharedString::from(source.to_string())))
                        .child(div().w(px(70.)).flex_none().flex().justify_center().child(status))
                        .child(div().w(px(44.)).flex_none().flex().justify_end().text_size(px(12.)).text_color(text2()).child(SharedString::from(r.duration.clone()))),
                );
            }
            if n_songs == 0 && !busy && !self.eng.more_pending {
                list = list.child(div().px(px(12.)).py(px(24.)).text_color(text3()).child("No matching songs loaded"));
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

    // ----- artist ---------------------------------------------------------------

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

        let hero = div()
            .flex()
            .items_end()
            .gap(px(28.))
            .child(
                div().size(px(190.)).flex_none().rounded_full().overflow_hidden().shadow_lg().child(match avatar {
                    Some(p) => img(p).size_full().object_fit(ObjectFit::Cover).into_any_element(),
                    None => art_placeholder_icon(190., 95., "user").into_any_element(),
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
                    .child(div().truncate().font_family(font_display()).text_size(px(42.)).font_weight(gpui::FontWeight::BOLD).child(SharedString::from(prof.name.clone())))
                    .child(div().text_size(px(13.)).text_color(text2()).child(SharedString::from(meta.join("  ·  "))))
                    .child(
                        div()
                            .flex()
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
            .flex()
            .flex_col()
            .gap(px(22.))
            .px(px(32.))
            .pt(px(34.))
            .pb(px(40.))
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
                return self.loading_page("Album unavailable. Go back and try again.".to_string()).into_any_element();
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
        let can_back = !matches!(self.eng.album_return_view, View::Album);

        let hero = div()
            .flex()
            .items_end()
            .gap(px(28.))
            .child(
                div().size(px(220.)).flex_none().rounded(px(10.)).overflow_hidden().shadow_lg().child(match cover {
                    Some(p) => img(p).size_full().object_fit(ObjectFit::Cover).into_any_element(),
                    None => art_placeholder_icon(220., 10., "disc").into_any_element(),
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
                    .child(div().font_family(font_display()).text_size(px(34.)).line_height(px(40.)).font_weight(gpui::FontWeight::BOLD).child(SharedString::from(det.title.clone())))
                    .child(self.artist_links("al-artist", if det.credits.artists.is_empty() {
                        &det.artist
                    } else { &det.credits.artists }, 18., accent_h(), cx))
                    .child(div().text_size(px(12.5)).text_color(text2()).child(SharedString::from(meta.join("  ·  "))))
                    .child(
                        div()
                            .flex()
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
                .px(px(12.))
                .mx(px(12.))
                .border_b_1()
                .border_color(separator())
                .text_size(px(11.5))
                .text_color(text3())
                .child(div().w(px(34.)).flex_none().child("#"))
                .child(div().flex_1().child("Title"))
                .child(div().w(px(100.)).flex_none().flex().justify_end().child(icon("clock").size(px(12.)).text_color(text3()))),
        );
        for (i, tr) in det.tracks.iter().enumerate() {
            list = list.child(self.spec_row(SpecSource::Album, i, tr, false, cx));
        }
        let page = div().flex().flex_col().gap(px(26.)).px(px(32.)).pt(px(34.)).pb(px(40.)).child(hero).child(self.selection_bar(cx)).child(list);
        self.scroll_page("album", page, cx).into_any_element()
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}
