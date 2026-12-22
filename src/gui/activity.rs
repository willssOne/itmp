//! Background-work indicator: a mini progress bar in the top bar, beside the download icon,
//! that shows while `crate::jobs` has anything running. Clicking it opens a panel with one
//! row per job. Both follow progress through `jobs::sig()`; sliding bars repaint at ~10 fps.

use std::time::Duration;

use gpui::{
    div, hsla, prelude::*, px, relative, AnyElement, Context, Div, MouseButton, MouseDownEvent, SharedString,
};

use super::{overlays::PopKind, style::*, Player};
use crate::jobs::{self, Job};

/// Repaint interval for the panel and sliding bars: plenty for progress, idle when nothing runs.
pub(super) const TICK: Duration = Duration::from_millis(100);

/// Average of the known fractions; None when no job reports one.
fn average_frac(list: &[Job]) -> Option<f32> {
    let known: Vec<f32> = list.iter().filter_map(|j| j.frac).collect();
    (!known.is_empty()).then(|| known.iter().sum::<f32>() / known.len() as f32)
}

/// A track with a fill: the known fraction, or a 30% segment sliding across when the length
/// of the work isn't known (parked in the middle under reduced motion). The caller sets width.
fn progress_track(frac: Option<f32>, t: f32, height: f32) -> Div {
    let track = div()
        .relative()
        .h(px(height))
        .rounded_full()
        .overflow_hidden()
        .bg(hsla(0., 0., 1., 0.16));
    match frac {
        Some(f) => track.child(div().absolute().top_0().left_0().h_full().w(relative(f)).rounded_full().bg(accent_h())),
        None => {
            // One pass every ~1.7 s, from just off the left edge to just off the right.
            let left = if reduced_motion() { 0.35 } else { -0.3 + (t * 0.6).rem_euclid(1.) * 1.3 };
            track.child(
                div()
                    .absolute()
                    .top_0()
                    .h_full()
                    .left(relative(left))
                    .w(relative(0.3))
                    .rounded_full()
                    .bg(accent_h()),
            )
        }
    }
}

/// One job in the panel: title, then kind and stage, then the bar and percentage.
fn job_row(job: &Job, t: f32) -> Div {
    let pct = job.frac.map(|f| format!("{:.0}%", f * 100.));
    let elapsed = fmt_time(job.started.elapsed().as_secs_f64());
    let stage = if job.stage.is_empty() {
        format!("{} · {elapsed}", job.kind.label())
    } else {
        format!("{} · {} · {elapsed}", job.kind.label(), job.stage)
    };
    div()
        .flex()
        .flex_col()
        .gap(px(5.))
        .px(px(10.))
        .py(px(8.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.))
                        .text_color(text())
                        .child(SharedString::from(job.title.clone())),
                )
                .when_some(pct, |d, p| d.child(div().flex_none().text_size(px(11.)).text_color(text2()).child(p))),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(11.))
                .text_color(text3())
                .child(SharedString::from(stage)),
        )
        .child(progress_track(job.frac, t, 4.).w_full())
}

impl Player {
    pub(super) fn jobs_panel_open(&self) -> bool {
        matches!(self.popover.as_ref().map(|p| &p.kind), Some(PopKind::Jobs))
    }

    /// True while the panel is open, or an unknown-length job slides: the root then wakes
    /// every `TICK` instead of waiting for progress events.
    pub(super) fn jobs_need_ticks(&self) -> bool {
        let list = jobs::snapshot();
        !list.is_empty() && (self.jobs_panel_open() || (!reduced_motion() && list.iter().any(|j| j.frac.is_none())))
    }

    /// Top-bar mini bar showing the average progress. None when no background work runs.
    pub(super) fn activity_indicator(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let list = jobs::snapshot();
        if list.is_empty() {
            return None;
        }
        let open = self.jobs_panel_open();
        let t = self.started.elapsed().as_secs_f32();
        let chip = div()
            .id("btn-jobs")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(30.))
            .w(px(40.))
            .rounded(px(8.))
            .cursor_pointer()
            .hover(|s| s.bg(hover()))
            .when(open, |d| d.bg(selected()))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                if this.jobs_panel_open() {
                    this.popover = None;
                    cx.notify();
                } else {
                    let pos = gpui::point(ev.position.x - px(300.), ev.position.y + px(18.));
                    this.open_popover(PopKind::Jobs, pos, cx);
                }
            }))
            .gap(px(6.))
            .child(icon("download").size(px(13.)).flex_none().text_color(text2()))
            .child(progress_track(average_frac(&list), t, 3.).w(px(18.)));
        Some(chip.into_any_element())
    }

    /// The panel the indicator opens: every running job, oldest first.
    pub(super) fn jobs_panel(&self) -> Div {
        let list = jobs::snapshot();
        let t = self.started.elapsed().as_secs_f32();
        let mut menu = Self::menu_shell().w(px(320.)).child(
            div()
                .px(px(10.))
                .pt(px(4.))
                .pb(px(6.))
                .text_size(px(11.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(text3())
                .child("ACTIVITY"),
        );
        if list.is_empty() {
            menu = menu.child(div().px(px(10.)).py(px(12.)).text_size(px(12.5)).text_color(text3()).child("Nothing running"));
        }
        for job in &list {
            menu = menu.child(job_row(job, t));
        }
        menu
    }
}
