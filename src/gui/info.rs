//! Get Info: a song's art, editable title, artist and album, its file details, star rating, and
//! what the song DNA found (tempo, key, energy). Opened from the song menu or the palette.

use super::{style::*, Player};
use crate::{cache, dna, proc, stats};
use gpui::{div, img, prelude::*, px, AnyElement, Context, MouseButton, ObjectFit, SharedString};
use std::path::{Path, PathBuf};

const PITCHES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
/// Bars in the energy sparkline (the DNA keeps one value per half second).
const SPARK_BARS: usize = 96;

/// "A minor", "C# major"; None when the song has no estimate.
fn key_label(key: Option<(u8, bool)>) -> Option<String> {
    key.map(|(tonic, minor)| format!("{} {}", PITCHES[usize::from(tonic) % 12], if minor { "minor" } else { "major" }))
}

/// Opens a folder in the file manager, without waiting for it.
fn show_in_files(dir: &Path) {
    let program = if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let dir: PathBuf = dir.to_path_buf();
    std::thread::spawn(move || {
        let _ = proc::cmd(program).arg(dir).status();
    });
}

impl Player {
    /// Fills the sheet's fields for `file`. Runs when the sheet opens.
    pub(super) fn load_song_info(&mut self, file: &str, cx: &mut Context<Self>) {
        let (title, artist, album) = self
            .eng
            .lib
            .entries
            .get(file)
            .map(|e| (e.title.clone(), e.artist.clone(), e.album.clone()))
            .unwrap_or_default();
        self.info_title.update(cx, |t, cx| t.set_text(title, cx));
        self.info_artist.update(cx, |t, cx| t.set_text(artist, cx));
        self.info_album.update(cx, |t, cx| t.set_text(album, cx));
        // Read once here: the analysis file can be large, so never parse it while drawing.
        self.info_dna = dna::load_cached(&self.eng.dir, file);
    }

    fn info_stars(&self, file: &str, rating: u8, cx: &mut Context<Self>) -> gpui::Div {
        let mut row = div().flex().items_center().gap(px(4.));
        for k in 1..=5u8 {
            let on = k <= rating;
            let file = file.to_string();
            row = row.child(
                div()
                    .id(("info-star", usize::from(k)))
                    .flex_none()
                    .cursor_pointer()
                    .child(icon(if on { "star-fill" } else { "star" }).size(px(18.)).text_color(if on { gold() } else { text3() }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        // Clicking the current rating clears it.
                        this.eng.set_rating(&file, if rating == k { 0 } else { k });
                        cx.notify();
                    })),
            );
        }
        row
    }

    fn info_row(label: &str, value: impl Into<SharedString>) -> gpui::Div {
        div()
            .flex()
            .items_baseline()
            .gap(px(10.))
            .child(div().w(px(78.)).flex_none().text_size(px(12.)).text_color(text3()).child(label.to_string()))
            .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).child(value.into()))
    }

    pub(super) fn render_song_info(&mut self, file: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(e) = self.eng.lib.entries.get(file).cloned() else { return div().into_any_element() };
        let now = cache::now_ts();
        let cover = self.eng.cover_path_for(file).filter(|p| p.is_file());
        let dir = self.eng.dir.clone();
        let path = dir.join(file);
        let format = Path::new(file).extension().and_then(|x| x.to_str()).unwrap_or("?").to_uppercase();
        let played = if e.last_used == 0 { "Never".to_string() } else { stats::fmt_relative_ts(e.last_used, now) };
        let added = if e.added == 0 { "Unknown".to_string() } else { stats::local_day_key(e.added) };

        let art = match cover {
            Some(p) => img(p).size(px(120.)).rounded(px(10.)).object_fit(ObjectFit::Cover).flex_none().into_any_element(),
            None => art_placeholder_icon(120., 10., "note").flex_none().into_any_element(),
        };
        let header = div()
            .flex()
            .gap(px(18.))
            .child(art)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(section_label("Title"))
                    .child(div().h(px(34.)).px(px(10.)).flex().items_center().rounded(px(8.)).bg(hsla_field()).child(div().flex_1().min_w_0().child(self.info_title.clone())))
                    .child(section_label("Artist"))
                    .child(div().h(px(34.)).px(px(10.)).flex().items_center().rounded(px(8.)).bg(hsla_field()).child(div().flex_1().min_w_0().child(self.info_artist.clone())))
                    .child(section_label("Album"))
                    .child(div().h(px(34.)).px(px(10.)).flex().items_center().rounded(px(8.)).bg(hsla_field()).child(div().flex_1().min_w_0().child(self.info_album.clone()))),
            );

        let mut details = div().flex().flex_col().gap(px(7.));
        details = details
            .child(Self::info_row("Length", fmt_time(e.duration_sec as f64)))
            .child(Self::info_row("Format", format))
            .child(Self::info_row("File size", cache::fmt_mb(e.size_bytes)))
            .child(Self::info_row("Plays", e.play_count.to_string()))
            .child(Self::info_row("Last played", played))
            .child(Self::info_row("Added", added));
        let analysed = self.info_dna.as_ref();
        details = details
            .child(Self::info_row("Tempo", analysed.and_then(|d| d.bpm).map_or("Not analysed yet".to_string(), |b| format!("{b:.0} BPM"))))
            .child(Self::info_row(
                "Key",
                analysed
                    .and_then(|d| key_label(d.key))
                    .map_or("Not analysed yet".to_string(), |k| format!("{k} (estimated)")),
            ));
        details = details.child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(div().w(px(78.)).flex_none().text_size(px(12.)).text_color(text3()).child("Rating"))
                .child(self.info_stars(file, e.rating, cx)),
        );
        let location = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().w(px(78.)).flex_none().text_size(px(12.)).text_color(text3()).child("Location"))
            .child(div().flex_1().min_w_0().truncate().text_size(px(12.)).text_color(text2()).child(SharedString::from(path.display().to_string())))
            .child(
                soft_button("info-show", Some("external"), "Show in Files")
                    .flex_none()
                    .on_click(cx.listener(move |_, _, _, _| show_in_files(&dir))),
            );

        // Energy over the song: one bar per stretch, tallest at the loudest part.
        let energy = analysed.map(|d| d.energy.clone()).unwrap_or_default();
        let spark = if energy.is_empty() {
            div().text_size(px(12.)).text_color(text3()).child("Energy shows once the song is analysed")
        } else {
            let step = energy.len().div_ceil(SPARK_BARS).max(1);
            let bars: Vec<f32> = energy.chunks(step).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
            let top = bars.iter().cloned().fold(0.01_f32, f32::max);
            let mut row = div().h(px(44.)).flex().items_end().gap(px(1.));
            for v in bars {
                row = row.child(div().flex_1().h(px(44. * (v / top).clamp(0.04, 1.0))).rounded_t(px(1.)).bg(accent_h().opacity(0.85)));
            }
            div().flex().flex_col().gap(px(6.)).child(section_label("Energy")).child(row)
        };

        let file_owned = file.to_string();
        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .child(soft_button("info-cancel", None, "Cancel").on_click(cx.listener(|this, _, _, cx| this.close_modal(cx))))
            .child(pill_button("info-save", "check", "Save", true).on_click(cx.listener(move |this, _, _, cx| {
                let title = this.info_title.read(cx).text();
                let artist = this.info_artist.read(cx).text();
                let album = this.info_album.read(cx).text();
                this.eng.save_song_info(&file_owned, &title, &artist, &album);
                this.close_modal(cx);
            })));

        // Header and footer stay put; the middle scrolls on short windows.
        let head = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(22.))
            .pt(px(20.))
            .pb(px(12.))
            .child(icon("info").size(px(18.)).text_color(accent_h()))
            .child(div().flex_1().min_w_0().truncate().text_size(px(17.)).font_weight(gpui::FontWeight::SEMIBOLD).child("Song Info"))
            .child(icon_button("info-x", "x", 14., text3()).on_click(cx.listener(|this, _, _, cx| this.close_modal(cx))));
        let content = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .px(px(22.))
            .pb(px(16.))
            .child(header)
            .child(details)
            .child(location)
            .child(spark);
        let scroll = div().id("info-scroll").flex_1().min_h_0().overflow_y_scroll().child(content);
        let foot = div().flex_none().px(px(22.)).pt(px(8.)).pb(px(18.)).child(footer);
        // Not `centered`: the height cap is a fraction of the window, which only resolves when the
        // sheet is a direct child of a full-size box.
        let sheet = Self::sheet(600.)
            .max_h(gpui::relative(0.82))
            .flex()
            .flex_col()
            .id("info-sheet")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(head)
            .child(scroll)
            .child(foot);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .child(self.scrim("info-scrim", cx, |p, cx| p.close_modal(cx)))
            .child(div().flex_none().h(gpui::relative(0.06)))
            .child(sheet)
            .into_any_element()
    }
}

fn hsla_field() -> gpui::Hsla {
    gpui::hsla(0., 0., 1., 0.07)
}
