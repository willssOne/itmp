//! Listening Stats: range + sort controls, KPI cards, daily and hourly charts, top lists, history.

use gpui::{div, hsla, prelude::*, px, AnyElement, Context, Div, SharedString};

use super::{style::*, Player};
use crate::{
    stats::{fmt_commas, fmt_hour_label, fmt_listen_duration, fmt_minutes, fmt_relative_ts, StatsRange, StatsSort},
    ButtonAction, StatsTab,
};

fn kpi(label: &'static str, value: String, sub: String, tint: gpui::Hsla) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .flex_1()
        .min_w(px(150.))
        .p(px(16.))
        .rounded(px(12.))
        .bg(card())
        .border_1()
        .border_color(separator())
        .child(div().text_size(px(11.5)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(tint).child(label))
        .child(div().font_family(font_display()).text_size(px(24.)).font_weight(gpui::FontWeight::BOLD).child(SharedString::from(value)))
        .child(div().truncate().text_size(px(11.5)).text_color(text3()).child(SharedString::from(sub)))
}

fn panel_card(title: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(18.))
        .rounded(px(12.))
        .bg(card())
        .border_1()
        .border_color(separator())
        .child(div().text_size(px(13.)).font_weight(gpui::FontWeight::BOLD).child(title))
}

/// Vertical bar chart; `hi` marks bars drawn in the accent colour.
fn bars(values: &[(String, f64, String)], height: f32, hi: impl Fn(usize) -> bool, show_every: usize) -> Div {
    let max = values.iter().map(|v| v.1).fold(0., f64::max).max(1.);
    let mut row = div().flex().items_end().gap(px(4.)).h(px(height));
    let mut labels = div().flex().gap(px(4.));
    for (i, (label, v, tip)) in values.iter().enumerate() {
        let h = ((v / max) as f32 * (height - 4.)).max(if *v > 0. { 3. } else { 1.5 });
        let c = if hi(i) { accent_h() } else { accent_h().opacity(0.38) };
        let group = SharedString::from(format!("bar{i}{label}"));
        row = row.child(
            div()
                .group(group.clone())
                .relative()
                .flex_1()
                .h_full()
                .flex()
                .items_end()
                .child(div().w_full().h(px(h)).rounded_t(px(4.)).bg(c).group_hover(group.clone(), |s| s.bg(accent_h())))
                .child(
                    div()
                        .absolute()
                        .bottom(px(h + 6.))
                        .left(px(-30.))
                        .right(px(-30.))
                        .flex()
                        .justify_center()
                        .opacity(0.)
                        .group_hover(group, |s| s.opacity(1.))
                        .child(
                            div()
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(5.))
                                .bg(popover())
                                .border_1()
                                .border_color(separator())
                                .text_size(px(10.5))
                                .whitespace_nowrap()
                                .child(SharedString::from(tip.clone())),
                        ),
                ),
        );
        labels = labels.child(
            div()
                .flex_1()
                .flex()
                .justify_center()
                .text_size(px(10.))
                .text_color(text3())
                .child(if i % show_every == 0 { SharedString::from(label.clone()) } else { SharedString::from("") }),
        );
    }
    div().flex().flex_col().gap(px(6.)).child(row).child(labels)
}

fn rank_row(id: (&'static str, usize), rank: usize, title: String, sub: String, value: String, share: f32) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(12.))
        .h(px(46.))
        .px(px(12.))
        .rounded(px(8.))
        .cursor_pointer()
        .hover(|s| s.bg(hover()))
        .child(
            div()
                .w(px(26.))
                .flex_none()
                .text_size(px(13.))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(if rank <= 3 { accent_h() } else { text3() })
                .child(format!("{rank}")),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(3.))
                .child(div().truncate().text_size(px(13.)).font_weight(gpui::FontWeight::MEDIUM).child(SharedString::from(title)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().truncate().text_size(px(11.5)).text_color(text2()).child(SharedString::from(sub)))
                        .child(
                            div()
                                .flex_1()
                                .max_w(px(160.))
                                .h(px(3.))
                                .rounded_full()
                                .bg(hsla(0., 0., 1., 0.07))
                                .child(div().h_full().w(gpui::relative(share.clamp(0.01, 1.))).rounded_full().bg(accent_h().opacity(0.7))),
                        ),
                ),
        )
        .child(div().flex_none().text_size(px(12.)).text_color(text2()).child(SharedString::from(value)))
}

impl Player {
    pub(super) fn render_stats(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.eng.stats_tab;
        let range = self.eng.stats_range;
        let sort = self.eng.stats_sort;

        let mut range_seg = segmented();
        for (i, r) in StatsRange::ALL.into_iter().enumerate() {
            range_seg = range_seg.child(segment(("srange", i), r.label(), r == range).on_click(cx.listener(move |this, _, _, cx| this.act(ButtonAction::StatsRange(r), cx))));
        }
        let mut sort_seg = segmented();
        for (i, s) in [StatsSort::Minutes, StatsSort::Plays].into_iter().enumerate() {
            sort_seg = sort_seg.child(segment(("ssort", i), s.label(), s == sort).on_click(cx.listener(move |this, _, _, cx| {
                if this.eng.stats_sort != s {
                    this.act(ButtonAction::ToggleStatsSort, cx)
                }
            })));
        }
        let mut tab_seg = segmented();
        for (i, (t, label)) in [
            (StatsTab::Overview, "Overview"),
            (StatsTab::Artists, "Artists"),
            (StatsTab::Tracks, "Songs"),
            (StatsTab::Albums, "Albums"),
            (StatsTab::History, "History"),
        ]
        .into_iter()
        .enumerate()
        {
            tab_seg = tab_seg.child(segment(("stab2", i), label, t == tab).on_click(cx.listener(move |this, _, _, cx| {
                this.list.reset();
                this.act(ButtonAction::StatsTab(t), cx)
            })));
        }

        let header = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .justify_between()
                    .gap(px(16.))
                    .child(page_title("Listening Stats"))
                    .child(div().flex().flex_wrap().gap(px(10.)).child(range_seg).child(sort_seg)),
            )
            .child(tab_seg);

        let mut page = div().flex().flex_col().gap(px(20.)).px(px(32.)).pt(px(32.)).pb(px(40.)).child(header);

        let Some(sum) = self.eng.stats_summary.clone() else {
            page = page.child(div().py(px(40.)).text_color(text2()).child("Crunching your listening history…"));
            return self.scroll_page("stats", page, cx);
        };
        if sum.total_plays == 0 && sum.total_secs < 1. {
            page = page.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .py(px(60.))
                    .child(icon("chart").size(px(40.)).text_color(text3()))
                    .child(div().text_size(px(15.)).font_weight(gpui::FontWeight::SEMIBOLD).child("No listening yet"))
                    .child(div().text_size(px(12.5)).text_color(text3()).child(format!("Play some music and your stats for {} show up here.", range.label().to_lowercase()))),
            );
            return self.scroll_page("stats", page, cx);
        }

        let body: AnyElement = match tab {
            StatsTab::Overview => self.stats_overview(&sum, cx).into_any_element(),
            StatsTab::Artists => {
                let top = sum.top_artists.first().map(|a| a.listened_secs.max(a.plays as f64)).unwrap_or(1.);
                let mut list = div().flex().flex_col().mx(px(-12.));
                for (i, a) in sum.top_artists.iter().enumerate() {
                    let name = a.name.clone();
                    let v = if sort == StatsSort::Plays { a.plays as f64 } else { a.listened_secs };
                    let top_v = if sort == StatsSort::Plays { sum.top_artists[0].plays as f64 } else { sum.top_artists[0].listened_secs };
                    let _ = top;
                    list = list.child(
                        rank_row(
                            ("sart", i),
                            i + 1,
                            a.name.clone(),
                            format!("{} songs · {:.0}%", a.unique_tracks, a.share_pct),
                            format!("{} · {} plays", fmt_minutes(a.listened_secs), fmt_commas(a.plays)),
                            (v / top_v.max(1.)) as f32,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.eng.open_artist_profile(&name, None);
                            cx.notify();
                        })),
                    );
                }
                list.into_any_element()
            }
            StatsTab::Tracks => {
                let mut list = div().flex().flex_col().mx(px(-12.));
                let top_v = sum.top_tracks.first().map(|t| if sort == StatsSort::Plays { t.plays as f64 } else { t.listened_secs }).unwrap_or(1.);
                for (i, t) in sum.top_tracks.iter().enumerate() {
                    let v = if sort == StatsSort::Plays { t.plays as f64 } else { t.listened_secs };
                    let file = t.filename.clone();
                    list = list.child(
                        rank_row(
                            ("strk", i),
                            i + 1,
                            t.title.clone(),
                            t.artist.clone(),
                            format!("{} · {} plays", fmt_minutes(t.listened_secs), fmt_commas(t.plays)),
                            (v / top_v.max(1.)) as f32,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(f) = file.as_deref().filter(|f| this.eng.lib.entries.contains_key(*f)) {
                                this.eng.play_filename(f, true);
                            } else {
                                this.eng.set_notice("That song isn't in your library anymore");
                            }
                            cx.notify();
                        })),
                    );
                }
                list.into_any_element()
            }
            StatsTab::Albums => {
                let mut list = div().flex().flex_col().mx(px(-12.));
                let top_v = sum.top_albums.first().map(|a| if sort == StatsSort::Plays { a.plays as f64 } else { a.listened_secs }).unwrap_or(1.);
                for (i, a) in sum.top_albums.iter().enumerate() {
                    let v = if sort == StatsSort::Plays { a.plays as f64 } else { a.listened_secs };
                    let (artist, album) = (a.artist.clone(), a.album.clone());
                    list = list.child(
                        rank_row(
                            ("salb2", i),
                            i + 1,
                            a.album.clone(),
                            a.artist.clone(),
                            format!("{} · {} plays", fmt_minutes(a.listened_secs), fmt_commas(a.plays)),
                            (v / top_v.max(1.)) as f32,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.eng.open_album_by_name(&artist, &album);
                            cx.notify();
                        })),
                    );
                }
                list.into_any_element()
            }
            StatsTab::History => {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                let mut list = div().flex().flex_col().mx(px(-12.));
                for (i, ev) in sum.recent_events.iter().enumerate() {
                    let file = ev.filename.clone();
                    list = list.child(
                        div()
                            .id(("shist", i))
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .h(px(46.))
                            .px(px(12.))
                            .rounded(px(8.))
                            .cursor_pointer()
                            .hover(|s| s.bg(hover()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(f) = file.as_deref().filter(|f| this.eng.lib.entries.contains_key(*f)) {
                                    this.eng.play_filename(f, true);
                                }
                                cx.notify();
                            }))
                            .child(div().w(px(86.)).flex_none().text_size(px(11.5)).text_color(text3()).child(SharedString::from(fmt_relative_ts(ev.started_at, now))))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().truncate().text_size(px(13.)).font_weight(gpui::FontWeight::MEDIUM).child(SharedString::from(ev.title.clone())))
                                    .child(div().truncate().text_size(px(11.5)).text_color(text2()).child(SharedString::from(ev.artist.clone()))),
                            )
                            .child(div().text_size(px(12.)).text_color(text2()).child(fmt_time(ev.listened_secs)))
                            .when(ev.counted_play, |d| d.child(icon("check").size(px(12.)).text_color(accent_h()))),
                    );
                }
                if sum.recent_events.is_empty() {
                    list = list.child(div().px(px(12.)).py(px(20.)).text_color(text3()).child("Nothing yet"));
                }
                list.into_any_element()
            }
        };
        page = page.child(body);
        self.scroll_page("stats", page, cx)
    }

    fn stats_overview(&mut self, sum: &crate::stats::StatsSummary, cx: &mut Context<Self>) -> Div {
        let avg = if sum.total_plays > 0 { sum.total_secs / sum.total_plays as f64 } else { 0. };
        let cards = div()
            .flex()
            .flex_wrap()
            .gap(px(12.))
            .child(kpi("Listening Time", fmt_listen_duration(sum.total_secs), format!("~{} per play", fmt_time(avg)), accent_h()))
            .child(kpi("Plays", fmt_commas(sum.total_plays), format!("{} songs · {} albums", fmt_commas(sum.unique_tracks as u64), fmt_commas(sum.unique_albums as u64)), hex(0x64d2ff)))
            .child(kpi("Artists", fmt_commas(sum.unique_artists as u64), sum.top_artists.first().map(|a| format!("Top: {}", a.name)).unwrap_or_default(), hex(0xbf5af2)))
            .child(kpi("Today", fmt_listen_duration(sum.today_secs), format!("{} plays", sum.today_plays), hex(0x30d158)))
            .child(kpi(
                "Streak",
                format!("{} day{}", sum.current_streak_days, if sum.current_streak_days == 1 { "" } else { "s" }),
                format!("Longest: {} day{}", sum.longest_streak_days, if sum.longest_streak_days == 1 { "" } else { "s" }),
                hex(0xff9f0a),
            ));

        let days: Vec<(String, f64, String)> = sum
            .recent_days
            .iter()
            .map(|(key, short, secs, plays)| (if short == "Td" { "Today".into() } else { short.clone() }, *secs, format!("{key}: {} · {plays} plays", fmt_minutes(*secs))))
            .collect();
        let n_days = days.len();
        let daily = panel_card("Last 14 Days").child(bars(&days, 130., |i| i + 1 == n_days, 1));

        let hours: Vec<(String, f64, String)> = sum
            .hourly_secs
            .iter()
            .enumerate()
            .map(|(h, s)| (format!("{h}"), *s, format!("{}: {}", fmt_hour_label(h), fmt_minutes(*s))))
            .collect();
        let peak = sum.peak_hour.map(|p| p.0);
        let hourly = panel_card("Time of Day")
            .child(div().text_size(px(12.)).text_color(text2()).child(match sum.peak_hour {
                Some((h, s)) => format!("You listen most around {} ({})", fmt_hour_label(h), fmt_minutes(s)),
                None => "Not enough data yet".to_string(),
            }))
            .child(bars(&hours, 90., |i| Some(i) == peak, 3));

        let mut top_ar = panel_card("Top Artists");
        for (i, a) in sum.top_artists.iter().take(5).enumerate() {
            let name = a.name.clone();
            top_ar = top_ar.child(
                rank_row(("ovar", i), i + 1, a.name.clone(), format!("{} plays", fmt_commas(a.plays)), fmt_minutes(a.listened_secs), (a.share_pct / 100.) as f32)
                    .mx(px(-12.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.eng.open_artist_profile(&name, None);
                        cx.notify();
                    })),
            );
        }
        let mut top_tr = panel_card("Top Songs");
        let top_v = sum.top_tracks.first().map(|t| t.listened_secs).unwrap_or(1.).max(1.);
        for (i, t) in sum.top_tracks.iter().take(5).enumerate() {
            let file = t.filename.clone();
            top_tr = top_tr.child(
                rank_row(("ovtr", i), i + 1, t.title.clone(), t.artist.clone(), fmt_minutes(t.listened_secs), (t.listened_secs / top_v) as f32)
                    .mx(px(-12.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(f) = file.as_deref().filter(|f| this.eng.lib.entries.contains_key(*f)) {
                            this.eng.play_filename(f, true);
                        }
                        cx.notify();
                    })),
            );
        }

        // Two panels side by side, or stacked on a compact page.
        let narrow = compact(self.page_w.get());
        let pair = |a: Div, b: Div| {
            let (a, b) = if narrow { (a.w_full(), b.w_full()) } else { (a.flex_1(), b.flex_1()) };
            div().flex().when(narrow, |d| d.flex_col()).gap(px(16.)).child(a.min_w_0()).child(b.min_w_0())
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(cards)
            .child(pair(daily, hourly))
            .child(pair(top_ar, top_tr))
    }
}
