//! Toast notices: up to two lines, an icon, an error tint, and room on the right for one
//! optional button (for example "Undo"), set by the feature that shows the notice.

use gpui::{div, hsla, prelude::*, px, Context, Div, SharedString};

use super::{style::*, Player};

/// A button at the right end of a toast. Its click reaches [`Player::toast_action_clicked`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastAction {
    pub id: &'static str,
    pub label: String,
}

/// How a toast is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// It worked.
    Good,
    /// Nothing was done, and nothing went wrong.
    Note,
    Bad,
}

/// Notices that start like this name a song or playlist, whose title could hold any word.
const GOOD_STARTS: [&str; 16] = [
    "playing", "play next:", "added", "buffering", "loved", "unloved", "deleted", "removed", "created", "renamed", "restored", "put back",
    "exported", "imported", "importing", "smart playlist",
];
const BAD_WORDS: [&str; 9] = ["failed", "error", "couldn't", "could not", "can't", "cannot", "unable", "not found", "invalid"];
const NOTE_WORDS: [&str; 7] = ["already", "no longer", "none of", " needs ", "nothing ", " first ", " first,"];

/// Engine messages are plain sentences, so a word check is enough and keeps every call site
/// unchanged.
pub fn tone(msg: &str) -> Tone {
    let m = msg.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| m.contains(w));
    if GOOD_STARTS.iter().any(|w| m.starts_with(w)) {
        Tone::Good
    } else if has(&BAD_WORDS) {
        Tone::Bad
    } else if has(&NOTE_WORDS) {
        Tone::Note
    } else {
        Tone::Good
    }
}

impl Player {
    /// Runs the toast's trailing button. Each feature that adds one matches its `id` here.
    pub(super) fn toast_action_clicked(&mut self, id: &'static str, cx: &mut Context<Self>) {
        self.eng.status_action = None;
        let _ = id;
        cx.notify();
    }
}

/// The toast pill. `alpha` fades it in and out.
pub fn pill(msg: &str, tone: Tone, action: Option<&ToastAction>, alpha: f32, cx: &mut Context<Player>) -> Div {
    let (bg, border, glyph, icon_c) = match tone {
        Tone::Bad => (hsla(4. / 360., 0.55, 0.20, 0.97), danger().opacity(0.6), "alert", danger()),
        Tone::Note => (hsla(0., 0., 0.17, 0.96), separator(), "info", text2()),
        Tone::Good => (hsla(0., 0., 0.17, 0.96), separator(), "check", accent_h()),
    };
    let button = action.map(|a| {
        let id = a.id;
        soft_button(id, None, SharedString::from(a.label.clone()))
            .h(px(26.))
            .flex_none()
            .on_click(cx.listener(move |this, _, _, cx| this.toast_action_clicked(id, cx)))
    });
    div()
        .relative()
        .flex()
        .items_center()
        .gap(px(10.))
        .min_w(px(200.))
        .max_w(px(640.))
        .px(px(14.))
        .py(px(9.))
        .rounded(px(14.))
        .bg(bg)
        .border_1()
        .border_color(border)
        .shadow(raised_shadow())
        .opacity(alpha)
        .child(edge_highlight())
        .child(icon(glyph).size(px(15.)).flex_none().text_color(icon_c))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(12.5))
                .line_height(px(17.))
                .text_color(text())
                .line_clamp(2)
                .child(SharedString::from(msg.to_string())),
        )
        .children(button)
}

#[cfg(test)]
mod tests {
    use super::{tone, Tone};

    #[test]
    fn notices_get_the_tone_they_mean() {
        assert_eq!(tone("Download failed: timeout"), Tone::Bad);
        assert_eq!(tone("Couldn't reach the server"), Tone::Bad);
        assert_eq!(tone("A playlist called 'Mix' already exists"), Tone::Note);
        assert_eq!(tone("Play a song first to see its info"), Tone::Note);
        assert_eq!(tone("Added 3 songs to the queue"), Tone::Good);
        assert_eq!(tone("Saved"), Tone::Good);
        assert_eq!(tone("Playing: Can't Feel My Face - The Weeknd"), Tone::Good, "a title says nothing about how it went");
    }
}
