//! Cinema: the song's lyrics as a full-window "Edit" (see `edit.rs`), or a short note when
//! the song has no synced lyrics.

use std::time::{Duration, Instant};

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, MouseMoveEvent, Window};

use super::{style::*, Player};
use crate::{ButtonAction, View};

/// The pointer at the very top edge (px from the top of the window) brings the Cinema bar back.
/// Kept thin so reaching for Cinema's own top row (Exit, Letter rise) doesn't pull the bar over it.
const BAR_EDGE: f32 = 8.;
/// Height of the bar; while it's showing, the pointer anywhere over it keeps it up.
pub(super) const BAR_H: f32 = 64.;
/// How long the Cinema bar stays up after the pointer leaves that strip.
const BAR_HOLD: Duration = Duration::from_millis(1500);

/// Seconds the Cinema bar takes to slide and fade in or out.
fn bar_slide() -> f32 {
    anim_ms(250) as f32 / 1000.
}

/// The instant `secs` ago (now, if the clock can't go back that far).
fn ago(secs: f32) -> Instant {
    Instant::now().checked_sub(Duration::from_secs_f32(secs)).unwrap_or_else(Instant::now)
}

impl Player {
    /// Entering or leaving Cinema. Entering hides the bar at once and makes the window
    /// fullscreen unless it already is; leaving only undoes a fullscreen that Cinema made.
    pub(super) fn cine_switch(&mut self, cinema: bool, window: &mut Window) {
        self.was_cinema = cinema;
        // Entering shows the bar for the usual hold, then it slides away even if the pointer
        // is still resting in the strip (it may be stale or outside the window); moving the
        // pointer within the strip brings it back.
        self.cine_in_zone = false;
        self.cine_zone_at = if cinema { Instant::now() } else { ago(BAR_HOLD.as_secs_f32()) };
        if cinema {
            if !window.is_fullscreen() {
                window.toggle_fullscreen();
                self.cine_fullscreen = true;
            }
        } else if std::mem::take(&mut self.cine_fullscreen) && window.is_fullscreen() {
            window.toggle_fullscreen();
        }
    }

    /// How far the Cinema bar is shown: 0 hidden, 1 shown. It slides and fades over
    /// `bar_slide()`, and stays up for `BAR_HOLD` after the pointer leaves the strip.
    pub(super) fn cine_bar_reveal(&self) -> f32 {
        let t = self.cine_zone_at.elapsed().as_secs_f32();
        if self.cine_in_zone {
            (t / bar_slide()).min(1.)
        } else {
            let hold = BAR_HOLD.as_secs_f32();
            if t < hold {
                1.
            } else {
                1. - ((t - hold) / bar_slide()).min(1.)
            }
        }
    }

    /// Whether the Cinema bar is part-way through a slide (frames keep coming until it settles).
    pub(super) fn cine_bar_moving(&self) -> bool {
        let t = self.cine_zone_at.elapsed().as_secs_f32();
        if self.cine_in_zone {
            t < bar_slide()
        } else {
            let hold = BAR_HOLD.as_secs_f32();
            (hold..hold + bar_slide()).contains(&t)
        }
    }

    /// How long until the Cinema bar's hold ends and it starts sliding away, if it's still holding.
    pub(super) fn cine_bar_wake(&self) -> Option<Duration> {
        if self.cine_in_zone || !matches!(self.eng.view, View::Cinema) {
            return None;
        }
        BAR_HOLD.checked_sub(self.cine_zone_at.elapsed())
    }

    /// Pointer moves in Cinema: entering the top strip slides the bar back over the picture;
    /// leaving it, the bar holds for a moment and then slides away.
    pub(super) fn on_cinema_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.eng.view, View::Cinema) {
            return;
        }
        let zone = if self.cine_bar_reveal() > 0.01 { BAR_H + BAR_EDGE } else { BAR_EDGE };
        let in_zone = ev.position.y < px(zone);
        if in_zone == self.cine_in_zone {
            return;
        }
        // Carry on from wherever the bar is now, so turning back part-way doesn't jump.
        let r = self.cine_bar_reveal();
        let past = if in_zone {
            r * bar_slide()
        } else if r < 1. {
            BAR_HOLD.as_secs_f32() + (1. - r) * bar_slide()
        } else {
            0.
        };
        self.cine_in_zone = in_zone;
        self.cine_zone_at = ago(past);
        cx.notify();
    }
}

impl Player {
    pub(super) fn render_cinema(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let has_lyrics = !self.eng.lrc_lines.is_empty();
        let playing = self.eng.player.current_file.is_some();
        let exit = soft_button("cine-exit", Some("chevron-left"), "Exit")
            .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::Home, cx)));

        let body: AnyElement = if !has_lyrics {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .child(icon("film").size(px(44.)).text_color(text3()))
                .child(
                    div()
                        .font_family(font_display())
                        .text_size(px(22.))
                        .font_weight(FontWeight::BOLD)
                        .child(if playing {
                            "No synced lyrics for this song"
                        } else {
                            "Cinema Kinetic Lyrics"
                        }),
                )
                .child(div().text_size(px(13.)).text_color(text2()).child(if playing {
                    "Cinema needs time-synced lyrics. Try Re-sync from the playback menu, or pick another song."
                } else {
                    "Play a song with synced lyrics and the lyrics become a music video."
                }))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .pt(px(8.))
                        .child(exit)
                        .child(
                            soft_button("cine-viz", Some("sliders"), "Visualizer").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.act(ButtonAction::OpenVisualizer, cx)
                                }),
                            ),
                        ),
                )
                .into_any_element()
        } else {
            self.render_cinema_edit(window, cx)
        };

        div()
            .id("cinema")
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(gpui::rgb(0x000000))
            .child(body)
    }
}


/// Lens vignette that breathes slightly with the bass (still under Reduced Motion).
pub(super) fn vignette(bass: f32, still: bool) -> gpui::Div {
    let k = if still { 0. } else { bass.clamp(0., 1.) * 0.12 };
    let edge = |angle: f32, a: f32| {
        div().absolute().top_0().left_0().size_full().bg(gpui::linear_gradient(
            angle,
            gpui::linear_color_stop(gpui::hsla(0., 0., 0., a), 0.),
            gpui::linear_color_stop(gpui::hsla(0., 0., 0., 0.), 0.26 + k),
        ))
    };
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(edge(0., 0.55))
        .child(edge(180., 0.55))
        .child(edge(90., 0.42))
        .child(edge(270., 0.42))
}
