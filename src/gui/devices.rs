//! Settings → Devices: pair phones with Pear Music Connect, see which ones are around, send
//! them songs, and switch the connection off. The server lives in `crate::connect`; this file
//! only shows its state and calls its functions.

use std::{
    cell::{Cell, RefCell},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use gpui::{div, hsla, prelude::*, px, rgb, Context, Div, Hsla, SharedString, Stateful};

use super::{style::*, Player};
use crate::connect::{self, PairedDevice};

/// How long a pairing code stays open.
const PAIR_SECS: u64 = 120;

/// The pairing code on screen (Settings → Devices → Pair a phone).
struct PairUi {
    code: String,
    opened: Instant,
    /// (id, key) of every phone paired when the card opened. A phone that isn't in this list
    /// (or has a new key, after re-pairing) is the one that just paired.
    before: Vec<(String, String)>,
    /// Connect reported the code open at least once, so a later "closed" means it ended.
    seen_open: bool,
}

thread_local! {
    static PAIR: RefCell<Option<PairUi>> = const { RefCell::new(None) };
    /// The once-a-second ticker that repaints the code card is running.
    static TICKING: Cell<bool> = const { Cell::new(false) };
    /// The phone whose Remove button is showing "Remove?".
    static CONFIRM: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn close_pair_card() {
    connect::stop_pairing();
    PAIR.with(|p| *p.borrow_mut() = None);
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn count(n: u64, unit: &str) -> String {
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

fn last_seen_label(last_seen: u64, now: u64) -> String {
    if last_seen == 0 {
        return "Never".into();
    }
    let s = now.saturating_sub(last_seen);
    match s {
        0..=59 => "Last seen just now".into(),
        60..=3599 => format!("Last seen {} min ago", s / 60),
        3600..=86_399 => format!("Last seen {} ago", count(s / 3600, "hour")),
        _ => format!("Last seen {} ago", count(s / 86_400, "day")),
    }
}

fn online_green() -> Hsla {
    rgb(0x30d158).into()
}

/// A phone outline, drawn with boxes so no icon asset is needed.
fn phone_glyph(online: bool) -> Div {
    let c = if online { accent_h() } else { text2() };
    div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .w(px(30.))
        .h(px(30.))
        .rounded(px(8.))
        .bg(hsla(0., 0., 1., 0.07))
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_end()
                .pb(px(2.))
                .w(px(11.))
                .h(px(17.))
                .rounded(px(3.))
                .border_1()
                .border_color(c)
                .child(div().w(px(3.)).h(px(1.)).rounded_full().bg(c)),
        )
}

fn danger_button(id: impl Into<gpui::ElementId>, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .h(px(28.))
        .px(px(12.))
        .rounded(px(7.))
        .bg(danger().opacity(0.16))
        .cursor_pointer()
        .hover(|s| s.bg(danger().opacity(0.26)))
        .text_size(px(12.5))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(danger())
        .child(label)
}

/// The code card that replaces the "Pair a phone" row while a code is open.
fn pair_card(st: &connect::Status, code: &str, opened: Instant, cx: &mut Context<Player>) -> Div {
    let left = st.pairing.as_ref().map(|(_, s)| *s).unwrap_or_else(|| PAIR_SECS.saturating_sub(opened.elapsed().as_secs()));
    let shown = st.pairing.as_ref().map(|(c, _)| c.as_str()).filter(|c| !c.is_empty()).unwrap_or(code);
    let digits: Vec<char> = if shown.trim().is_empty() { "------".chars().collect() } else { shown.chars().collect() };
    // One box per digit: gpui has no letter-spacing, and boxes read as a code anyway.
    let mut boxes = div().flex().items_center().gap(px(8.));
    for ch in digits {
        boxes = boxes.child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .w(px(40.))
                .h(px(54.))
                .rounded(px(8.))
                .bg(accent_h().opacity(0.12))
                .border_1()
                .border_color(accent_h().opacity(0.5))
                .font_family(font_mono())
                .text_size(px(28.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(accent_h())
                .child(SharedString::from(ch.to_string())),
        );
    }
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(10.))
        .px(px(14.))
        .py(px(18.))
        .border_b_1()
        .border_color(separator())
        .child(div().text_size(px(13.)).font_weight(gpui::FontWeight::SEMIBOLD).child("Pair a phone"))
        .child(boxes)
        .child(div().text_size(px(12.)).text_color(text2()).child("Open Pear Music on your iPhone → Devices → pick this PC and type the code"))
        .child(div().text_size(px(11.5)).text_color(text3()).child(SharedString::from(format!("Code expires in {}:{:02}", left / 60, left % 60))))
        .child(soft_button("dev-pair-cancel", Some("x"), "Cancel").on_click(cx.listener(|_this, _, _, cx| {
            close_pair_card();
            cx.notify();
        })))
}

/// One paired phone: name, online or last seen, songs waiting, and Remove (with a confirm step).
fn device_row(i: usize, d: &PairedDevice, online: bool, now: u64, asking: bool, cx: &mut Context<Player>) -> Div {
    let mut line = div().flex().items_center().gap(px(6.)).text_size(px(11.5)).text_color(text2());
    if online {
        line = line.child(div().size(px(6.)).rounded_full().bg(online_green())).child("Online");
    } else {
        line = line.child(SharedString::from(last_seen_label(d.last_seen, now)));
    }
    if !d.outbox.is_empty() {
        line = line
            .child(div().text_color(text3()).child("·"))
            .child(SharedString::from(format!("{} waiting", count(d.outbox.len() as u64, "song"))));
    }

    let (id, name) = (d.id.clone(), d.name.clone());
    let actions = if asking {
        let (rid, rname) = (id.clone(), name.clone());
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(div().text_size(px(12.)).text_color(text2()).child("Remove?"))
            .child(danger_button(("dev-rm-yes", i), "Remove").on_click(cx.listener(move |this, _, _, cx| {
                CONFIRM.with(|c| *c.borrow_mut() = None);
                connect::remove_device(&rid);
                // Idempotent: drops the phone from the in-memory list and the saved index.
                this.eng.edit(|lib| lib.paired_devices.retain(|x| x.id != rid));
                this.eng.set_notice(format!("Removed {rname}"));
                cx.notify();
            })))
            .child(soft_button(("dev-rm-no", i), None, "Keep").on_click(cx.listener(|_this, _, _, cx| {
                CONFIRM.with(|c| *c.borrow_mut() = None);
                cx.notify();
            })))
    } else {
        div().child(soft_button(("dev-rm", i), None, "Remove").on_click(cx.listener(move |_this, _, _, cx| {
            CONFIRM.with(|c| *c.borrow_mut() = Some(id.clone()));
            cx.notify();
        })))
    };

    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .min_h(px(56.))
        .px(px(14.))
        .py(px(8.))
        .border_b_1()
        .border_color(separator())
        .child(phone_glyph(online))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(div().truncate().text_size(px(13.)).child(SharedString::from(name)))
                .child(line),
        )
        .child(actions)
}

impl Player {
    /// Settings → Devices: one group card with the connect switch, pairing, the phones, and a note.
    pub(super) fn settings_devices(&mut self, cx: &mut Context<Self>) -> Div {
        let st = connect::status();
        let off = self.eng.lib.connect_off;
        let subtitle = if off {
            "Off · phones can't reach this PC".to_string()
        } else if let Some(err) = &st.error {
            err.clone()
        } else if let (true, Some(addr)) = (st.running, &st.address) {
            format!("On · phones find this PC at {addr}")
        } else {
            "On · starting…".to_string()
        };

        let toggle = group_row("Let phones connect", Some(subtitle))
            .id("dev-on")
            .cursor_pointer()
            .hover(|s| s.bg(hover()))
            .child(switch(!off))
            .on_click(cx.listener(|this, _, _, cx| {
                this.eng.edit(|lib| lib.connect_off = !lib.connect_off);
                connect::set_enabled(!this.eng.lib.connect_off);
                cx.notify();
            }));

        let mut card = group_card().child(toggle);
        match PAIR.with(|p| p.borrow().as_ref().map(|u| (u.code.clone(), u.opened))) {
            Some((code, opened)) => card = card.child(pair_card(&st, &code, opened, cx)),
            None => {
                card = card.child(
                    group_row("Pair a phone", Some("Each phone pairs once, with a 6-digit code".into())).child(
                        pill_button("dev-pair", "plus", "Pair a phone", true)
                            .h(px(28.))
                            .on_click(cx.listener(|this, _, _, cx| this.start_pairing_ui(cx))),
                    ),
                );
            }
        }

        let now = unix_now();
        let asking = CONFIRM.with(|c| c.borrow().clone());
        let devices = self.eng.lib.paired_devices.clone();
        if devices.is_empty() {
            card = card.child(
                div()
                    .px(px(14.))
                    .py(px(12.))
                    .border_b_1()
                    .border_color(separator())
                    .text_size(px(12.))
                    .text_color(text3())
                    .child("No phones paired yet"),
            );
        }
        for (i, d) in devices.iter().enumerate() {
            let online = st.online.contains(&d.id);
            let confirming = asking.as_deref() == Some(d.id.as_str());
            card = card.child(device_row(i, d, online, now, confirming, cx));
        }

        #[cfg(target_os = "linux")]
        if let Some(home) = std::env::var_os("HOME") {
            let bin = std::path::PathBuf::from(home).join(".local/bin");
            let picker = bin.join("pear-music-usb");
            if picker.is_file() && bin.join("pear-send").is_file() {
                card = card.child(
                    group_row("USB transfer", Some("Connect an unlocked iPhone by cable and trust this PC".into())).child(
                        soft_button("dev-usb", None, "Choose songs").on_click(cx.listener(move |this, _, _, cx| {
                            match crate::proc::cmd(&picker).spawn() {
                                Ok(mut child) => {
                                    std::thread::spawn(move || {
                                        let _ = child.wait();
                                    });
                                }
                                Err(e) => {
                                    this.eng.set_notice(format!("Could not open USB transfer: {e}"));
                                    cx.notify();
                                }
                            }
                        })),
                    ),
                );
            }
        }

        card.child(group_row("Wireless transfers", Some("Use PC Library on your iPhone to copy songs over a trusted network".into())))
    }

    /// Opens the pairing card with a fresh code, and starts the once-a-second repaint.
    pub(super) fn start_pairing_ui(&mut self, cx: &mut Context<Self>) {
        self.reload_devices();
        let before = self.eng.lib.paired_devices.iter().map(|d| (d.id.clone(), d.key.clone())).collect();
        let code = connect::start_pairing();
        PAIR.with(|p| *p.borrow_mut() = Some(PairUi { code, opened: Instant::now(), before, seen_open: false }));
        CONFIRM.with(|c| *c.borrow_mut() = None);
        self.keep_pair_ticking(cx);
        cx.notify();
    }

    /// Queues a song for one phone. It copies over when that phone next connects.
    pub(super) fn send_to_phone(&mut self, id: &str, name: &str, file: &str) {
        connect::send_to_device(id, &[file.to_string()]);
        self.reload_devices();
        self.eng.set_notice(format!("Sent to {name} — it copies when the phone connects"));
    }

    /// Takes the paired phones from the Connect server (it owns the list and saves it).
    fn reload_devices(&mut self) {
        self.eng.lib.paired_devices = connect::paired_devices();
    }

    /// Repaints the code card once a second while it's open (no faster: the code changes slowly).
    fn keep_pair_ticking(&mut self, cx: &mut Context<Self>) {
        if TICKING.with(|t| t.replace(true)) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if !matches!(this.update(cx, |p, cx| p.pair_tick(cx)), Ok(true)) {
                    break;
                }
            }
            TICKING.with(|t| t.set(false));
        })
        .detach();
    }

    /// One pass while the card is open: closes it on a new phone, on expiry, or when Connect
    /// ends the code. Returns whether the card is still open.
    fn pair_tick(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((before, opened, seen_open)) = PAIR.with(|p| p.borrow().as_ref().map(|u| (u.before.clone(), u.opened, u.seen_open))) else {
            return false;
        };
        let st = connect::status();
        self.reload_devices();
        let fresh = self
            .eng
            .lib
            .paired_devices
            .iter()
            .find(|d| !before.iter().any(|(id, key)| *id == d.id && *key == d.key))
            .map(|d| d.name.clone());
        let ended = (seen_open && st.pairing.is_none()) || opened.elapsed() > Duration::from_secs(PAIR_SECS + 2);
        if let Some(name) = fresh {
            close_pair_card();
            self.eng.set_notice(format!("Paired with {name}"));
        } else if ended {
            close_pair_card();
        } else if st.pairing.is_some() {
            PAIR.with(|p| {
                if let Some(u) = p.borrow_mut().as_mut() {
                    u.seen_open = true;
                }
            });
        }
        cx.notify();
        PAIR.with(|p| p.borrow().is_some())
    }
}
