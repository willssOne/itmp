//! Cinema: the song's lyrics as a full-window "Edit" (see `edit.rs`), or a short note when
//! the song has no synced lyrics.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, Window};

use super::{style::*, Player};
use crate::ButtonAction;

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
