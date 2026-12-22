//! "Playing Next" panel: your manual queue, then what plays next from the current source.

use gpui::AnimationExt as _;
use gpui::{
    div, hsla, img, prelude::*, px, AnyElement, Context, DragMoveEvent, ObjectFit, ScrollWheelEvent, SharedString, Window,
};

use super::{bar::bounds_probe_h, style::*, Player};
use crate::{ButtonAction, QueueRowTarget, QueueTab};

const ROW_H: f32 = 52.;
const HEAD_H: f32 = 34.;
const MAX_UPCOMING: usize = 300;

/// A "Playing Next" row being dragged: its index in queue ++ upcoming.
#[derive(Clone)]
pub(super) struct QueueDrag {
    pub from: usize,
    title: SharedString,
    artist: SharedString,
}

impl Render for QueueDrag {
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

enum Row {
    Head(String),
    Track { file: String, target: QueueRowTarget, current: bool },
}

pub(super) fn render_queue(p: &mut Player, cx: &mut Context<Player>) -> impl IntoElement {
    let mut rows: Vec<Row> = Vec::new();
    let history_tab = p.eng.queue_tab == QueueTab::RecentlyPlayed;
    if history_tab {
        if !p.eng.history.is_empty() {
            rows.push(Row::Head("Recently Played".into()));
        }
        let mut seen = std::collections::HashSet::new();
        for f in p.eng.history.iter().rev() {
            if seen.insert(f.clone()) && p.eng.lib.entries.contains_key(f) {
                rows.push(Row::Track { file: f.clone(), target: QueueRowTarget::NowPlaying(f.clone()), current: false });
            }
            if rows.len() > MAX_UPCOMING {
                break;
            }
        }
    } else if let Some(cur) = p.eng.player.current_file.clone() {
        rows.push(Row::Head("Now Playing".into()));
        rows.push(Row::Track { file: cur.clone(), target: QueueRowTarget::NowPlaying(cur), current: true });
    }
    if !history_tab && !p.eng.queue.is_empty() {
        rows.push(Row::Head("Queue".into()));
        for (i, f) in p.eng.queue.iter().enumerate() {
            rows.push(Row::Track { file: f.clone(), target: QueueRowTarget::Manual(i), current: false });
        }
    }
    if !history_tab && !p.eng.upcoming.is_empty() {
        rows.push(Row::Head(format!("Continue Playing from {}", p.eng.play_context_source.label())));
        for (i, f) in p.eng.upcoming.iter().take(MAX_UPCOMING).enumerate() {
            rows.push(Row::Track { file: f.clone(), target: QueueRowTarget::Upcoming(i), current: false });
        }
    }

    // Positions (rows have two heights), then only build the ones on screen.
    let mut ys = Vec::with_capacity(rows.len());
    let mut y = 4.;
    for r in &rows {
        ys.push(y);
        y += match r {
            Row::Head(_) => HEAD_H,
            Row::Track { .. } => ROW_H,
        };
    }
    p.queue_scroll.content = y + 24.;
    let off = p.queue_scroll.offset;
    let vh = p.queue_scroll.viewport.get();
    let qlen = p.eng.queue.len();

    // The song each row hands over to (for the transition chip between two queued songs).
    let next_track: Vec<Option<String>> = (0..rows.len())
        .map(|i| match (&rows[i], rows.get(i + 1)) {
            (Row::Track { .. }, Some(Row::Track { file, .. })) if !history_tab && crate::xfade::SUPPORTED => Some(file.clone()),
            _ => None,
        })
        .collect();
    let mut els: Vec<AnyElement> = Vec::new();
    let mut chips: Vec<AnyElement> = Vec::new();
    for (ix, r) in rows.into_iter().enumerate() {
        let top = ys[ix] - off;
        if top > vh + 10. || top < -ROW_H - 10. {
            continue;
        }
        if let (Row::Track { file, .. }, Some(next)) = (&r, &next_track[ix]) {
            chips.push(
                p.transition_chip(file, next, ("qtr", ix), cx)
                    .absolute()
                    .right(px(14.))
                    .top(px(top + ROW_H - 9.))
                    .into_any_element(),
            );
        }
        match r {
            Row::Head(label) => els.push(
                div()
                    .absolute()
                    .left(px(18.))
                    .right(px(18.))
                    .top(px(top))
                    .h(px(HEAD_H))
                    .flex()
                    .items_end()
                    .pb(px(6.))
                    .text_size(px(12.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(text2())
                    .child(div().flex_1().min_w_0().truncate().child(SharedString::from(label)))
                    .into_any_element(),
            ),
            Row::Track { file, target, current } => {
                let Some(e) = p.eng.lib.entries.get(&file).cloned() else { continue };
                let thumb = p.thumbs.get(&p.eng, &file);
                let art: AnyElement = match thumb {
                    Some(path) => img(path).size(px(38.)).rounded(px(5.)).object_fit(ObjectFit::Cover).into_any_element(),
                    None => art_placeholder(38., 5.).into_any_element(),
                };
                let removable = matches!(target, QueueRowTarget::Manual(_) | QueueRowTarget::Upcoming(_));
                let order_ix = match target {
                    QueueRowTarget::Manual(i) if !history_tab => Some(i),
                    QueueRowTarget::Upcoming(i) if !history_tab => Some(qlen + i),
                    _ => None,
                };
                let drag = order_ix.map(|from| QueueDrag {
                    from,
                    title: SharedString::from(e.title.clone()),
                    artist: SharedString::from(e.artist.clone()),
                });
                let t_play = target.clone();
                let t_rm = target.clone();
                let f_menu = file.clone();
                let f_hist = file.clone();
                let group = SharedString::from(format!("q{ix}"));
                els.push(
                    div()
                        .id(("qrow", ix))
                        .group(group.clone())
                        .absolute()
                        .left(px(10.))
                        .right(px(10.))
                        .top(px(top))
                        .h(px(ROW_H))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(8.))
                        .rounded(px(8.))
                        .cursor_pointer()
                        .when(current, |d| d.bg(hsla(0., 0., 1., 0.07)))
                        .hover(|s| s.bg(hover()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if history_tab {
                                this.eng.play_filename(&f_hist, true);
                            } else {
                                this.eng.activate_queue_target(t_play.clone());
                            }
                            cx.notify();
                        }))
                        .on_mouse_down(gpui::MouseButton::Right, cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.open_ctx_menu(f_menu.clone(), ev.position, cx);
                        }))
                        .when_some(drag, |d, drag| {
                            let to = drag.from;
                            d.on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                                .drag_over::<QueueDrag>(|st, _, _, _| st.bg(accent_h().opacity(0.16)).border_t_2().border_color(accent_h()))
                                .on_drop(cx.listener(move |this, d: &QueueDrag, _, cx| {
                                    this.eng.move_in_play_order(d.from, to);
                                    this.queue_drop_at = Some(std::time::Instant::now());
                                    cx.notify();
                                }))
                        })
                        .when(order_ix.is_some(), |d| {
                            d.child(
                                div()
                                    .flex_none()
                                    .opacity(0.)
                                    .group_hover(group.clone(), |s| s.opacity(1.))
                                    .cursor_grab()
                                    .child(icon("grip").size(px(13.)).text_color(text3())),
                            )
                        })
                        .child(art)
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
                                        .text_color(if current { accent_h() } else { text() })
                                        .child(SharedString::from(e.title.clone())),
                                )
                                .child(div().truncate().text_size(px(12.)).text_color(text2()).child(SharedString::from(e.artist.clone()))),
                        )
                        .when(current, |d| d.child(p.now_playing_icon()))
                        .when(removable, |d| {
                            d.child(
                                div()
                                    .id(("qrm", ix))
                                    .flex_none()
                                    .rounded_full()
                                    .p(px(4.))
                                    .opacity(0.)
                                    .group_hover(group.clone(), |s| s.opacity(1.))
                                    .hover(|s| s.bg(hover()))
                                    .child(icon("x").size(px(12.)).text_color(text2()))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.eng.remove_queue_target(&t_rm);
                                        cx.notify();
                                    })),
                            )
                        })
                        // Rows fade in when they appear or change place (adds, drops, reorders).
                        .with_animation(
                            SharedString::from(format!("qr{ix}-{file}")),
                            gpui::Animation::new(std::time::Duration::from_millis(anim_ms(300))).with_easing(gpui::ease_out_quint()),
                            |el, d| el.opacity(0.2 + 0.8 * d),
                        )
                        .into_any_element(),
                );
            }
        }
    }

    let empty = els.is_empty();
    let viewport = p.queue_scroll.viewport.clone();
    div()
        .id("queue")
        .relative()
        .size_full()
        .overflow_hidden()
        .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _, cx| {
            this.queue_scroll.wheel(ev);
            this.notify_pane(super::panes::PaneKind::Panel, cx);
        }))
        // Dragging near the top or bottom edge scrolls the list.
        .on_drag_move(cx.listener(|this, ev: &DragMoveEvent<QueueDrag>, _, cx| {
            let b = ev.bounds;
            let y = f32::from(ev.event.position.y - b.origin.y);
            let h = f32::from(b.size.height);
            let edge = 56.;
            let v = if y < edge { -(edge - y) / edge } else if y > h - edge { (y - (h - edge)) / edge } else { 0. };
            if v != 0. {
                this.queue_scroll.target = (this.queue_scroll.target + v * 18.).clamp(0., this.queue_scroll.max());
                cx.notify();
            }
        }))
        .child(bounds_probe_h(viewport))
        .children(els)
        .children(chips)
        .when(empty, |d| {
            d.child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .child(icon("queue").size(px(30.)).text_color(text3()))
                    .child(div().text_size(px(13.)).text_color(text2()).child(if history_tab { "Nothing played yet" } else { "Nothing queued" }))
                    .child(div().text_size(px(11.5)).text_color(text3()).child(if history_tab {
                        "Songs you play show up here."
                    } else {
                        "Right-click a song and choose Add to Queue."
                    })),
            )
        })
}

/// Tabs + Clear above the queue panel.
pub(super) fn queue_header(p: &Player, cx: &mut Context<Player>) -> impl IntoElement {
    let tab = p.eng.queue_tab;
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .px(px(14.))
        .pb(px(8.))
        .child(
            segmented()
                .child(segment("qt-next", "Up Next", tab == QueueTab::Queue).on_click(cx.listener(|this, _, _, cx| {
                    this.queue_scroll.reset();
                    this.act(ButtonAction::QueueTab(QueueTab::Queue), cx)
                })))
                .child(segment("qt-hist", "History", tab == QueueTab::RecentlyPlayed).on_click(cx.listener(|this, _, _, cx| {
                    this.queue_scroll.reset();
                    this.act(ButtonAction::QueueTab(QueueTab::RecentlyPlayed), cx)
                }))),
        )
        .child(div().flex_1())
        .when(tab == QueueTab::Queue && p.eng.player.current_file.is_some(), |d| {
            d.child(icon_button("q-save", "save", 14., text2()).on_click(cx.listener(|this, _, _, cx| {
                let n = this.eng.lib.playlists.len() + 1;
                let name = format!("Queue {n}");
                let count = this.eng.save_queue_as_playlist(&name);
                this.eng.set_notice(format!("Saved {count} songs as \"{name}\""));
                cx.notify();
            })))
        })
        .when(tab == QueueTab::Queue && !p.eng.queue.is_empty(), |d| {
            d.child(soft_button("q-clear", None, "Clear").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ClearQueue, cx))))
        })
}
