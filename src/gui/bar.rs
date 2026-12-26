//! Top transport bar (Apple Music "LCD" layout) and the full-window Now Playing view.

use std::{cell::Cell, rc::Rc};

use gpui::AnimationExt as _;
use gpui::{
    canvas, div, hsla, img, prelude::*, px, Bounds, Context, Div, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ObjectFit, Pixels, SharedString, Stateful, Window,
};

use super::{fade_up, overlays::PopKind, style::*, Player};
use crate::{ButtonAction, RepeatMode};

/// Records an element's on-screen bounds each frame (for hit-testing drags).
pub(super) fn bounds_probe(cell: Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    canvas(move |b, _, _| cell.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full()
}

/// Records an element's height each frame (viewport size for the custom scrollers).
pub(super) fn bounds_probe_h(cell: Rc<Cell<f32>>) -> impl IntoElement {
    canvas(move |b, _, _| cell.set(f32::from(b.size.height)), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

pub(super) fn frac_in(b: Bounds<Pixels>, x: Pixels) -> f32 {
    let w = f32::from(b.size.width).max(1.);
    (f32::from(x - b.origin.x) / w).clamp(0., 1.)
}

impl Player {
    pub(super) fn on_drag_move(&mut self, ev: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if ev.pressed_button != Some(MouseButton::Left) {
            return;
        }
        if self.seek_drag.is_some() {
            let b = if self.full_player { self.full_seek_bounds.get() } else { self.seek_bounds.get() };
            self.seek_drag = Some(frac_in(b, ev.position.x));
            if self.full_player || self.in_cinema() {
                self.notify_root(cx);
            } else {
                self.notify_pane(super::panes::PaneKind::Bar, cx);
            }
        } else if self.vol_drag {
            let v = (frac_in(self.vol_bounds.get(), ev.position.x) * 100.).round() as i32;
            self.eng.player.set_volume(v);
            if self.in_cinema() {
                self.notify_root(cx);
            } else {
                self.notify_pane(super::panes::PaneKind::Bar, cx);
            }
        } else if self.cine_dial_to(ev.position.x) {
            self.notify_root(cx);
        } else if let Some(band) = self.eq_drag {
            let b = self.eq_bounds.borrow().get(band).copied();
            if let Some(b) = b {
                self.set_eq_from_y(band, b, ev.position.y);
                self.notify_pane(super::panes::PaneKind::Main, cx);
            }
        }
    }

    /// Sets an EQ band from a vertical position inside its slider (0.5 dB steps, so mpv
    /// and the library file are only touched when the value actually changes).
    pub(super) fn set_eq_from_y(&mut self, band: usize, b: Bounds<Pixels>, y: Pixels) {
        let h = f32::from(b.size.height).max(1.);
        let frac = 1. - (f32::from(y - b.origin.y) / h).clamp(0., 1.);
        let (lo, hi) = (crate::eq::MIN_DB, crate::eq::MAX_DB);
        let db = ((lo + (hi - lo) * frac as f64) * 2.).round() / 2.;
        if (self.eng.lib.eq.gains[band] - db).abs() > 0.01 || !self.eng.lib.eq.enabled {
            self.eng.change_eq(|eq| {
                eq.enabled = true;
                eq.set_band(band, db);
            });
        }
    }

    pub(super) fn on_drag_end(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = self.seek_drag.take() {
            self.seek_to_fraction(f);
            cx.notify();
        }
        if self.vol_drag {
            self.vol_drag = false;
            let v = self.eng.player.volume;
            self.eng.set_volume_saved(v);
            cx.notify();
        }
        self.cine_dial_done(cx);
        if self.eq_drag.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn progress(&self) -> f32 {
        if let Some(f) = self.seek_drag {
            return f;
        }
        let dur = self.eng.pb.dur;
        if dur > 0. {
            (self.eng.smooth_pos / dur).clamp(0., 1.) as f32
        } else {
            0.
        }
    }

    pub(super) fn transport(&self, big: bool, cx: &mut Context<Self>) -> Div {
        let s = if big { 1.45 } else { 1. };
        let on = accent_h();
        let off = text2();
        let playing = self.is_playing();
        let shuffle_c = if self.eng.shuffle { on } else { off };
        let (rep_icon, rep_c) = match self.eng.repeat {
            RepeatMode::Off => ("repeat", off),
            RepeatMode::All => ("repeat", on),
            RepeatMode::One => ("repeat-one", on),
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4. * s))
            .child(
                icon_button(if big { "f-shuffle" } else { "shuffle" }, "shuffle", 15. * s, shuffle_c)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.eng.trigger_button(ButtonAction::Shuffle);
                        cx.notify();
                    })),
            )
            .child(
                icon_button(if big { "f-prev" } else { "prev" }, "prev", 18. * s, text())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.eng.trigger_button(ButtonAction::Prev);
                        cx.notify();
                    })),
            )
            .child(
                icon_button(if big { "f-play" } else { "play" }, if playing { "pause" } else { "play" }, 24. * s, text())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.eng.trigger_button(ButtonAction::PlayPause);
                        cx.notify();
                    })),
            )
            .child(
                icon_button(if big { "f-next" } else { "next" }, "next", 18. * s, text())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.eng.trigger_button(ButtonAction::Next);
                        cx.notify();
                    })),
            )
            .child(
                icon_button(if big { "f-repeat" } else { "repeat" }, rep_icon, 15. * s, rep_c)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.eng.trigger_button(ButtonAction::Repeat);
                        cx.notify();
                    })),
            )
    }

    /// Seek bar: thin track that thickens on hover, with a knob while hovered/dragging.
    pub(super) fn seek_bar(&self, id: &'static str, full: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let frac = self.progress();
        let cell = if full { self.full_seek_bounds.clone() } else { self.seek_bounds.clone() };
        let cell2 = cell.clone();
        // The top bar's progress takes the accent colour, the full player's stays white.
        let fill_c = if full { hsla(0., 0., 1., 0.9) } else { accent_h() };
        let dragging = self.seek_drag.is_some() && self.full_player == full;
        div()
            .id(id)
            .group(id)
            .relative()
            .flex()
            .items_center()
            // The compact bar's strip stays thin so it doesn't swallow clicks on the
            // artist / album links just above it.
            .h(px(if full { 12. } else { 7. }))
            .w_full()
            .cursor_pointer()
            .child(bounds_probe(cell))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(if dragging { 5. } else { 3. }))
                    .group_hover(id, |s| s.h(px(5.)))
                    .rounded_full()
                    .bg(hsla(0., 0., 1., 0.16))
                    // In the cached bar the root paints the fill, so the bar needn't redraw as it moves.
                    .child(if self.cur_pane.get() != 0 {
                        self.slot(super::Slot::Progress(fill_c)).absolute().top_0().left_0().size_full()
                    } else {
                        div().absolute().top_0().left_0().h_full().w(gpui::relative(frac)).rounded_full().bg(fill_c)
                    }),
            )
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                if this.eng.pb.dur > 0. {
                    this.seek_drag = Some(frac_in(cell2.get(), ev.position.x));
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
    }

    /// Small capsules for anything unusual about playback right now.
    fn bar_badges(&self) -> Div {
        let mut out: Vec<(String, gpui::Hsla)> = Vec::new();
        let tune = self.eng.lib.tune;
        if (tune.speed - 1.).abs() > 1e-3 {
            out.push((tune.speed_label(), accent_h()));
        }
        if tune.semitones.abs() > 1e-3 {
            out.push((tune.pitch_label(), accent_h()));
        }
        if let Some(b) = self.eng.ab_loop.badge() {
            out.push((b, hex(0x64d2ff)));
        }
        if let Some(b) = self.eng.sleep_timer.badge() {
            out.push((b.replace("zZ ", "Sleep "), hex(0xbf5af2)));
        }
        if let Some(b) = self.eng.lib.dsp.badge() {
            out.push((b, hex(0xff9f0a)));
        }
        if self.eng.lib.eq.is_active() {
            out.push(("EQ".into(), hex(0xff9f0a)));
        }
        if self.eng.muted_volume.is_some() {
            out.push(("Muted".into(), danger()));
        }
        // At most three capsules; the rest collapse into "+N" so the bar keeps room for the LCD.
        let extra = out.len().saturating_sub(3);
        div()
            .flex()
            .flex_none()
            .gap(px(5.))
            .children(out.into_iter().take(3).map(|(label, c)| {
                div()
                    .px(px(7.))
                    .py(px(1.))
                    .rounded_full()
                    .bg(c.opacity(0.16))
                    .text_size(px(10.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(c)
                    .child(SharedString::from(label))
            }))
            .when(extra > 0, |d| {
                d.child(
                    div()
                        .px(px(7.))
                        .py(px(1.))
                        .rounded_full()
                        .bg(hsla(0., 0., 1., 0.08))
                        .text_size(px(10.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(text2())
                        .child(SharedString::from(format!("+{extra}"))),
                )
            })
    }

    pub(super) fn render_bar(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cur = self.eng.player.current_file.clone();
        let entry = cur.as_deref().and_then(|f| self.eng.lib.entries.get(f)).cloned();
        let thumb = cur.as_deref().and_then(|f| self.thumbs.get(&self.eng, f));
        let pos = self.seek_drag.map(|f| f as f64 * self.eng.pb.dur).unwrap_or(self.eng.smooth_pos);
        let dur = self.eng.pb.dur;

        let art: gpui::AnyElement = match thumb {
            Some(p) => div()
                .size(px(46.))
                .child(img(p).size(px(46.)).object_fit(ObjectFit::Cover))
                .with_animation(
                    ("lcd-art", self.track_epoch),
                    gpui::Animation::new(std::time::Duration::from_millis(anim_ms(520))).with_easing(gpui::ease_out_quint()),
                    |el, d| el.opacity(0.15 + 0.85 * d),
                )
                .into_any_element(),
            None => art_placeholder(46., 0.).into_any_element(),
        };

        let title = entry.as_ref().map(|e| e.title.clone()).unwrap_or_default();
        // In a small window the artist gets the whole line, and the times no more than they need.
        let tight = window.viewport_size().width < px(1040.);
        let (time_w, time_gap) = match (tight, dur >= 3600.) {
            (true, false) => (px(30.), px(6.)),
            _ => (px(40.), px(10.)),
        };
        let lcd_sub = match &entry {
            Some(e) => {
                let mut row = div().flex().max_w_full().min_w_0().overflow_hidden().justify_center().child(self.artist_links("lcd-ar", &e.artist, 12., text2(), cx));
                if !e.album.trim().is_empty() && !tight {
                    row = row
                        .child(div().flex_none().text_size(px(12.)).text_color(text3()).child("\u{a0}—\u{a0}"))
                        .child(self.album_link("lcd-al", &e.artist, &e.album, 12., text2(), cx));
                }
                row
            }
            None => div(),
        };
        let lcd_inner = if entry.is_some() {
            div()
                .relative()
                .flex()
                .flex_1()
                .min_w_0()
                .flex_col()
                .justify_center()
                .px(px(12.))
                .pb(px(5.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(time_gap)
                        .child(div().w(time_w).flex_none().text_size(px(10.5)).text_color(text3()).child(fmt_time(pos)))
                        .child(super::fade_up(
                            div()
                                .flex()
                                .flex_1()
                                .min_w_0()
                                .flex_col()
                                .items_center()
                                .child(
                                    div()
                                        .id("lcd-title")
                                        .max_w_full()
                                        .truncate()
                                        .cursor_pointer()
                                        .hover(|s| s.underline())
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_size(px(13.))
                                        .child(SharedString::from(title))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(f) = this.eng.player.current_file.clone() {
                                                this.reveal_song(&f, cx);
                                            }
                                        })),
                                )
                                .child(lcd_sub),
                            ("lcd-t", self.track_epoch),
                            420,
                            8.,
                        ))
                        .child(
                            div()
                                .w(time_w)
                                .flex_none()
                                .flex()
                                .justify_end()
                                .text_size(px(10.5))
                                .text_color(text3())
                                .child(if dur > 0. { fmt_remaining(dur, pos) } else { String::new() }),
                        ),
                )
                .child(div().absolute().left(px(8.)).right(px(8.)).bottom(px(-1.)).child(self.seek_bar("seek", false, cx)))
        } else {
            div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .text_color(text3())
                .child(icon("note").size(px(18.)).text_color(text3()))
                .child("Not Playing")
        };

        let lcd = div()
            .flex()
            .flex_1()
            .min_w(px(180.))
            .justify_center()
            .child(
                div()
                    .id("lcd")
                    .flex()
                    .w_full()
                    .max_w(px(660.))
                    .h(px(46.))
                    .rounded(px(7.))
                    .overflow_hidden()
                    .bg(lcd())
                    .border_1()
                    .border_color(separator())
                    .child(
                        div()
                            .id("lcd-art")
                            .relative()
                            .flex_none()
                            .cursor_pointer()
                            .child(art)
                            // An animated equalizer on the art while the song plays (drawn by the root, see `Slot::Bars`).
                            .when(self.is_playing(), |d| d.child(
                                div()
                                    .absolute()
                                    .right(px(3.))
                                    .bottom(px(3.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(17.))
                                    .rounded(px(5.))
                                    .bg(hsla(0., 0., 0., 0.55))
                                    .child(self.now_playing_icon().text_color(hsla(0., 0., 1., 0.95))),
                            ))
                            .on_click(cx.listener(|this, _, _, cx| this.open_full_player(true, cx))),
                    )
                    .child(lcd_inner),
            );

        let vol = self.eng.player.volume.clamp(0, 100) as f32 / 100.;
        let vb = self.vol_bounds.clone();
        let vb2 = vb.clone();
        let volume = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .child(icon("volume-low").size(px(14.)).text_color(text2()))
            .child(
                div()
                    .id("vol")
                    .group("vol")
                    .relative()
                    .flex()
                    .items_center()
                    .w(px(92.))
                    .h(px(14.))
                    .cursor_pointer()
                    .child(bounds_probe(vb))
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(px(3.))
                            .group_hover("vol", |s| s.h(px(5.)))
                            .rounded_full()
                            .bg(hsla(0., 0., 1., 0.16))
                            .child(div().absolute().top_0().left_0().h_full().w(gpui::relative(vol)).rounded_full().bg(hsla(0., 0., 1., 0.7))),
                    )
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        this.vol_drag = true;
                        let v = (frac_in(vb2.get(), ev.position.x) * 100.).round() as i32;
                        this.eng.player.set_volume(v);
                        cx.stop_propagation();
                        cx.notify();
                    })),
            )
            .child(icon("volume").size(px(15.)).text_color(text2()));

        let lyr_c = if self.panel() == super::Panel::Lyrics { accent_h() } else { text2() };
        let q_c = if self.panel() == super::Panel::Queue { accent_h() } else { text2() };
        let opts_on = self.popover.as_ref().is_some_and(|p| matches!(p.kind, PopKind::Playback));
        let busy_dl = self.eng.active_job.is_some();
        let t = if busy_dl { self.elapsed() } else { 0. };
        let right = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.))
            .child(self.bar_badges())
            .child(
                icon_button("btn-opts", "sliders", 15., if opts_on { accent_h() } else { text2() })
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if this.popover.as_ref().is_some_and(|p| matches!(p.kind, PopKind::Playback)) {
                            this.popover = None;
                            cx.notify();
                        } else {
                            let pos = gpui::point(ev.position.x - px(250.), ev.position.y + px(18.));
                            this.open_popover(PopKind::Playback, pos, cx);
                        }
                    })),
            )
            .child(volume)
            .child(
                icon_button("btn-lyrics", "lyrics", 16., lyr_c)
                    .on_click(cx.listener(|this, _, _, cx| this.set_panel(super::Panel::Lyrics, cx))),
            )
            .child(
                icon_button("btn-queue", "queue", 16., q_c)
                    .on_click(cx.listener(|this, _, _, cx| this.set_panel(super::Panel::Queue, cx))),
            )
            .child(
                icon_button("btn-cinema", "film", 15., text2())
                    .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::OpenCinema, cx))),
            )
            .child(
                icon_button("btn-more", "more-h", 16., if self.popover.as_ref().is_some_and(|p| matches!(p.kind, PopKind::More)) { accent_h() } else { text2() })
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if this.popover.as_ref().is_some_and(|p| matches!(p.kind, PopKind::More)) {
                            this.popover = None;
                            cx.notify();
                        } else {
                            let pos = gpui::point(ev.position.x - px(236.), ev.position.y + px(18.));
                            this.open_popover(PopKind::More, pos, cx);
                        }
                    })),
            )
            .children(self.activity_indicator(cx))
            .child(
                div()
                    .relative()
                    .child(
                        icon_button("btn-dl", "download", 15., if self.eng.show_downloads_menu { accent_h() } else { text2() })
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleDownloads, cx))),
                    )
                    .when(busy_dl, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top(px(2.))
                                .right(px(2.))
                                .size(px(7.))
                                .rounded_full()
                                .bg(accent_h())
                                .opacity(0.5 + 0.5 * ((t * 4.).sin() * 0.5 + 0.5)),
                        )
                    }),
            );

        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(18.))
            .h(px(64.))
            .px(px(18.))
            .bg(bar())
            .border_b_1()
            .border_color(separator())
            .relative()
            // A thin glow in the song's colour along the bottom edge, pulsing with the bass
            // (painted by the root every frame, see `Slot::BassLine`).
            .child(self.slot(super::Slot::BassLine).absolute().left_0().right_0().bottom(px(-1.)).h(px(1.)))
            .child(self.transport(false, cx))
            .child(lcd)
            .child(right)
    }

    /// Full-window Now Playing: ambient cover backdrop, big artwork, controls and lyrics.
    pub(super) fn render_full_player(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cur = self.eng.player.current_file.clone().unwrap_or_default();
        let entry = self.eng.lib.entries.get(&cur).cloned();
        let thumb = self.thumbs.get(&self.eng, &cur);
        // Use capped 512px hero art instead of raw 2000-3000px covers (saves ~16-36 MB GPU/CPU per cover).
        let cover = self.thumbs.get_hero(&self.eng, &cur).or_else(|| thumb.clone());
        let pos = self.seek_drag.map(|f| f as f64 * self.eng.pb.dur).unwrap_or(self.eng.smooth_pos);
        let dur = self.eng.pb.dur;
        let liked = entry.as_ref().map(|e| e.liked).unwrap_or(false);

        // The cover's colours as slow liquid. Without shaders or with a still backdrop, and until
        // the liquid is ready: a pre-blurred, dithered cover (made off-thread from the full one),
        // with the tiny thumbnail standing in for that. It drifts slowly unless motion is reduced.
        let liquid = if reduced_motion() || self.eng.lib.ui.static_backdrop { None } else { self.liquid_backdrop(&cur, window, cx) };
        let (liquid, solid) = liquid.map_or((None, false), |(l, solid)| (Some(l), solid));
        let soft = self.thumbs.backdrop(&self.eng, &cur);
        let still = reduced_motion() || self.eng.lib.ui.static_backdrop || !self.is_playing();
        let t = if still { 0. } else { self.started.elapsed().as_secs_f32() };
        let (dx, dy) = if still { (0., 0.) } else { ((t * 0.045).sin() * 46., (t * 0.031).cos() * 34.) };
        let since = self.art_changed.1.elapsed().as_secs_f32();
        let fade_in = if reduced_motion() { 1. } else { (since / 0.7).clamp(0., 1.) };
        let layer = |src: std::path::PathBuf, op: f32, x: f32, y: f32, grow: f32| {
            div()
                .absolute()
                .top(px(-grow + y))
                .left(px(-grow + x))
                .right(px(-grow - x))
                .bottom(px(-grow - y))
                .child(img(src).size_full().object_fit(ObjectFit::Cover).opacity(op))
        };
        let backdrop = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(gpui::rgb(0x101012))
            .map(|d| match (soft, thumb) {
                _ if solid => d,
                (Some(b), _) => d
                    .child(layer(b.clone(), 0.95 * fade_in, dx, dy, 140.))
                    .when(!still, |d| d.child(layer(b, 0.35 * fade_in, -dx * 1.4, -dy * 1.2, 260.))),
                (None, Some(t)) => d.child(layer(t, 0.5 * fade_in, 0., 0., 80.)),
                _ => d,
            })
            .children(liquid)
            .child(
                div().absolute().top_0().left_0().size_full().bg(gpui::linear_gradient(
                    180.,
                    gpui::linear_color_stop(hsla(0., 0., 0.04, 0.38), 0.),
                    gpui::linear_color_stop(hsla(0., 0., 0.02, 0.72), 1.),
                )),
            );

        let artwork: gpui::AnyElement = match cover {
            Some(p) => img(p).size_full().rounded(px(12.)).object_fit(ObjectFit::Cover).into_any_element(),
            None => art_placeholder(380., 12.).into_any_element(),
        };

        let (title, artist, album) = entry
            .as_ref()
            .map(|e| (e.title.clone(), e.artist.clone(), e.album.clone()))
            .unwrap_or_default();

        // Apple-style: the artwork shrinks a little while paused.
        let art_px = self.art_scale.clamp(300., 400.);
        let heart = bump(self.like_pop.as_ref().filter(|(f, _)| *f == cur).map(|(_, t)| *t), 0.55);
        let fav_file = cur.clone();
        let left = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(400.))
            .gap(px(18.))
            .child(
                div().size(px(400.)).flex().items_center().justify_center().child(
                    div()
                        .size(px(art_px))
                        .rounded(px(12.))
                        .shadow_lg()
                        .overflow_hidden()
                        .opacity(0.35 + 0.65 * fade_in)
                        .child(artwork),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().font_family(font_display()).text_size(px(22.)).font_weight(gpui::FontWeight::BOLD).child(SharedString::from(title)))
                            .child({
                                let mut row = div().flex().min_w_0().overflow_hidden().child(self.artist_links("f-ar", &artist, 16., hsla(0., 0., 1., 0.68), cx));
                                if !album.trim().is_empty() {
                                    row = row
                                        .child(div().flex_none().text_size(px(16.)).text_color(hsla(0., 0., 1., 0.45)).child("\u{a0}—\u{a0}"))
                                        .child(self.album_link("f-al", &artist, &album, 16., hsla(0., 0., 1., 0.68), cx));
                                }
                                row
                            }),
                    )
                    .child(
                        icon_button("f-like", if liked { "heart-fill" } else { "heart" }, 20. * (1. + 0.35 * heart), if liked { accent_h() } else { hsla(0., 0., 1., 0.75) })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let f = fav_file.clone();
                                this.toggle_like_file(&f, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(self.seek_bar("f-seek", true, cx))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(11.))
                            .text_color(hsla(0., 0., 1., 0.55))
                            .child(fmt_time(pos))
                            .child(if dur > 0. { fmt_remaining(dur, pos) } else { String::new() }),
                    ),
            )
            .child(div().flex().justify_center().child(self.transport(true, cx)));

        let lyrics = div()
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.render_lyrics_body(true, cx));

        let content = div()
            .relative()
            .flex()
            .size_full()
            .items_center()
            .gap(px(56.))
            .px(px(64.))
            .py(px(40.))
            .child(left)
            .child(lyrics);

        let close = icon_button("f-close", "chevron-down", 20., hsla(0., 0., 1., 0.8))
            .absolute()
            .top(px(14.))
            .left(px(14.))
            .on_click(cx.listener(|this, _, _, cx| this.open_full_player(false, cx)));

        let sheet = div()
            .id("full-player")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .overflow_hidden()
            .occlude()
            .child(backdrop)
            .child(content)
            .child(close);

        fade_up(sheet, ("full-in", self.full_epoch), 380, 36.)
    }
}
