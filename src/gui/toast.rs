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

/// Words that mark a notice as a failure (drawn with the error tint).
const ERROR_WORDS: [&str; 9] = ["failed", "error", "couldn't", "could not", "can't", "cannot", "unable", "not found", "invalid"];

/// True when a notice reports a failure. Engine messages are plain sentences, so a word check
/// is enough and keeps every call site unchanged.
pub fn is_error(msg: &str) -> bool {
    let m = msg.to_lowercase();
    ERROR_WORDS.iter().any(|w| m.contains(w))
}

impl Player {
    /// Runs the toast's trailing button. Each feature that adds one matches its `id` here.
    pub(super) fn toast_action_clicked(&mut self, id: &'static str, cx: &mut Context<Self>) {
        self.eng.status_action = None;
        let _ = id;
        cx.notify();
    }
}

/// The toast pill. `alpha` fades it in and out; `error` picks the failure tint.
pub fn pill(msg: &str, error: bool, action: Option<&ToastAction>, alpha: f32, cx: &mut Context<Player>) -> Div {
    let (bg, border, icon_c) = if error {
        (hsla(4. / 360., 0.55, 0.20, 0.97), danger().opacity(0.6), danger())
    } else {
        (hsla(0., 0., 0.17, 0.96), separator(), accent_h())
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
        .child(icon(if error { "alert" } else { "check" }).size(px(15.)).flex_none().text_color(icon_c))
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
    use super::is_error;

    #[test]
    fn failures_get_the_error_tint() {
        assert!(is_error("Download failed: timeout"));
        assert!(is_error("Couldn't reach the server"));
        assert!(!is_error("Added 3 songs to the queue"));
        assert!(!is_error("Saved"));
    }
}
