//! Find a song by a line of its lyrics: a sheet over the cached `.lrc` files. Enter (or a click)
//! plays the song from that line.

use super::{style::*, Player};
use crate::lyric_index::Hit;
use gpui::{div, prelude::*, px, AnyElement, Context, SharedString, Window};

/// Results shown at once.
const SHOWN: usize = 8;

impl Player {
    /// Clears the finder for a new search. Runs when the sheet opens.
    pub(super) fn reset_lyric_find(&mut self, cx: &mut Context<Self>) {
        self.lyric_find_q.update(cx, |t, cx| t.set_text("", cx));
        self.lyric_sel = 0;
        self.lyric_hits.clear();
        self.lyric_hits_key = (String::new(), 0);
    }

    /// Plays the selected hit from a little before its line.
    pub(super) fn play_lyric_hit(&mut self, cx: &mut Context<Self>) {
        let Some(hit) = self.lyric_hits.get(self.lyric_sel.min(self.lyric_hits.len().saturating_sub(1))).cloned() else {
            return;
        };
        self.close_modal(cx);
        self.eng.play_filename(&hit.file, true);
        self.pending_seek = Some((hit.file.clone(), (hit.time - 0.5).max(0.0)));
        cx.notify();
    }

    /// Re-runs the search only when the query or the index changed.
    fn refresh_lyric_hits(&mut self, cx: &mut Context<Self>) {
        let q = self.lyric_find_q.read(cx).text();
        let index = self.eng.lyric_index.clone();
        let key = (q.clone(), index.as_ref().map_or(0, |i| std::sync::Arc::as_ptr(i) as usize));
        if key == self.lyric_hits_key {
            return;
        }
        self.lyric_hits = index.map(|i| i.search(&q, SHOWN)).unwrap_or_default();
        self.lyric_sel = self.lyric_sel.min(self.lyric_hits.len().saturating_sub(1));
        self.lyric_hits_key = key;
    }

    pub(super) fn render_lyric_find(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        self.refresh_lyric_hits(cx);
        let songs = self.eng.lyric_index.as_ref().map_or(0, |i| i.songs());
        let busy = self.eng.lyric_index_busy && self.eng.lyric_index.is_none();
        let typed = self.lyric_find_q.read(cx).text();
        let status: SharedString = if busy {
            "Reading lyrics from your library…".into()
        } else if typed.trim().chars().count() < 3 {
            format!("Type a line you remember. Searching {songs} songs with cached lyrics.").into()
        } else if self.lyric_hits.is_empty() {
            "No song has that line in its cached lyrics.".into()
        } else {
            format!("{} matching songs", self.lyric_hits.len()).into()
        };

        let mut list = div().flex().flex_col().gap(px(2.));
        let sel = self.lyric_sel.min(self.lyric_hits.len().saturating_sub(1));
        for (i, hit) in self.lyric_hits.iter().enumerate() {
            let on = i == sel;
            let (title, artist) = self
                .eng
                .lib
                .entries
                .get(&hit.file)
                .map(|e| (e.title.clone(), e.artist.clone()))
                .unwrap_or_else(|| (hit.file.clone(), String::new()));
            list = list.child(hit_row(i, hit, title, artist, on).on_click(cx.listener(move |this, _, _, cx| {
                this.lyric_sel = i;
                this.play_lyric_hit(cx);
            })));
        }

        let field = div()
            .h(px(38.))
            .px(px(12.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .bg(gpui::hsla(0., 0., 1., 0.07))
            .border_1()
            .border_color(separator())
            .child(div().flex_1().min_w_0().text_size(px(14.)).child(self.lyric_find_q.clone()));

        let sheet = Self::sheet(560.).max_h(Self::sheet_room(window)).flex().flex_col().child(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(12.))
                .p(px(22.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(icon("lyrics").size(px(18.)).text_color(accent_h()))
                        .child(div().flex_1().min_w_0().truncate().text_size(px(17.)).font_weight(gpui::FontWeight::SEMIBOLD).child("Find a Song by Lyric"))
                        .child(icon_button("lyric-find-x", "x", 14., text3()).on_click(cx.listener(|this, _, _, cx| this.close_modal(cx)))),
                )
                .child(field)
                .child(div().text_size(px(12.)).text_color(text2()).child(status)),
        ).child(
            div()
                .id("lyric-find-hits")
                .min_h_0()
                .overflow_y_scroll()
                .px(px(14.))
                .pb(px(8.))
                .child(list),
        ).child(
            div()
                .flex_none()
                .px(px(22.))
                .pt(px(8.))
                .pb(px(16.))
                .text_size(px(11.5))
                .text_color(text3())
                .child("Enter plays the song from that line · ↑ ↓ choose · Esc closes"),
        );
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(self.scrim("lyric-find-scrim", cx, |p, cx| p.close_modal(cx)))
            .child(self.centered(super::pop_in(sheet, ("lyric-find-in", self.modal_epoch), 240), "lyric-find-sheet"))
            .into_any_element()
    }
}

/// One matching song: its title, artist, the line, and where it is sung.
fn hit_row(i: usize, hit: &Hit, title: String, artist: String, on: bool) -> gpui::Stateful<gpui::Div> {
    let line = format!("“{}”", hit.text);
    let by = if artist.trim().is_empty() { line } else { format!("{artist} · {line}") };
    div()
        .id(("lyric-hit", i))
        .flex()
        .items_center()
        .gap(px(12.))
        .px(px(12.))
        .py(px(9.))
        .rounded(px(8.))
        .cursor_pointer()
        .when(on, |d| d.bg(accent_h().opacity(0.18)))
        .hover(|s| s.bg(hover()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().truncate().text_size(px(13.5)).font_weight(gpui::FontWeight::SEMIBOLD).child(SharedString::from(title)))
                .child(div().truncate().text_size(px(12.)).text_color(text2()).child(SharedString::from(by))),
        )
        .child(div().flex_none().text_size(px(11.5)).text_color(text3()).child(fmt_time(hit.time)))
}
