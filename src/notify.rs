//! Song-change desktop card through notify-send (Linux only). Test runs never show one.

use std::thread;

/// Arguments for notify-send: one card per app, replaced by the next song's card.
pub fn now_playing_args(title: &str, body: &str, icon: &str) -> Vec<String> {
    vec![
        "-a".into(),
        "Pear Music".into(),
        "-i".into(),
        icon.into(),
        "-t".into(),
        "4000".into(),
        "-h".into(),
        "string:x-canonical-private-synchronous:pear-music-now-playing".into(),
        title.into(),
        body.into(),
    ]
}

/// Shows the card without waiting for it. Does nothing off Linux or under PEAR_TEST.
pub fn now_playing(title: &str, body: &str, icon: &str) {
    if !cfg!(target_os = "linux") || std::env::var_os("PEAR_TEST").is_some() {
        return;
    }
    let args = now_playing_args(title, body, icon);
    thread::spawn(move || {
        let _ = crate::proc::cmd("notify-send").args(&args).status();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_keeps_title_body_and_cover_in_order() {
        let args = now_playing_args("Cmon", "Yeat · Up 2 Më", "/cache/cover.jpg");
        let at = |flag: &str| args.iter().position(|a| a == flag).map(|i| args[i + 1].as_str());
        assert_eq!(at("-i"), Some("/cache/cover.jpg"));
        assert_eq!(at("-a"), Some("Pear Music"));
        assert_eq!(args[args.len() - 2], "Cmon");
        assert_eq!(args[args.len() - 1], "Yeat · Up 2 Më");
    }
}
