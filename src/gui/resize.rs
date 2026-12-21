//! Draggable dividers between the sidebar, the main page and the right panel (lyrics / queue).
//!
//! Widths are kept in `lib.ui` (0 = default) and saved when a drag ends. Double-clicking a
//! divider puts it back to its default width.

use gpui::{canvas, div, prelude::*, px, Context, MouseButton, MouseMoveEvent, MouseUpEvent, Window};

use super::{style::*, Player};

pub const SIDEBAR_DEFAULT: f32 = 232.;
pub const PANEL_DEFAULT: f32 = 372.;
const SIDEBAR_RANGE: (f32, f32) = (180., 420.);
const PANEL_RANGE: (f32, f32) = (300., 720.);
/// The main page never gets narrower than this while dragging, and the panes beside it give up
/// room to keep it (down to `PANE_FLOOR`) when the window is small or zoomed in.
const MAIN_MIN: f32 = 380.;
/// Narrowest sidebar and panel in a window too small for the saved widths.
const PANE_FLOOR: (f32, f32) = (160., 240.);
/// Width of the invisible grab strip centred on each divider.
const GRAB: f32 = 8.;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge {
    Sidebar,
    Panel,
}

/// A divider being dragged: where the pointer and the width were when it started, and the
/// width now. It only reaches the library on release, so saves by others meanwhile don't undo it.
#[derive(Clone, Copy, Debug)]
pub struct PaneDrag {
    edge: Edge,
    start_x: f32,
    start_w: f32,
    w: f32,
}

fn saved(w: f32, default: f32, (lo, hi): (f32, f32)) -> f32 {
    if w > 0. { w.clamp(lo, hi) } else { default }
}

/// The sidebar and panel widths that leave the main page `MAIN_MIN` in a window `total` wide:
/// the panel gives way first, then the sidebar. `panel` is 0 when it isn't shown.
fn fit(total: f32, side: f32, panel: f32) -> (f32, f32) {
    let over = (side + panel + MAIN_MIN - total).max(0.);
    let from_panel = over.min((panel - PANE_FLOOR.1).max(0.));
    let from_side = (over - from_panel).min((side - PANE_FLOOR.0).max(0.));
    (side - from_side, panel - from_panel)
}

impl Player {
    pub(super) fn sidebar_w(&self) -> f32 {
        self.pane_widths().0
    }

    pub(super) fn panel_w(&self) -> f32 {
        self.pane_widths().1
    }

    /// Widths of the sidebar and the right panel as drawn in this window.
    fn pane_widths(&self) -> (f32, f32) {
        let ui = &self.eng.lib.ui;
        let mut side = saved(ui.sidebar_w, SIDEBAR_DEFAULT, SIDEBAR_RANGE);
        let mut panel = saved(ui.panel_w, PANEL_DEFAULT, PANEL_RANGE);
        match self.pane_drag {
            Some(d) if d.edge == Edge::Sidebar => side = d.w,
            Some(d) => panel = d.w,
            None => {}
        }
        let total = self.window_w.get();
        if total <= 0. {
            return (side, panel);
        }
        if self.panel_shown() { fit(total, side, panel) } else { (fit(total, side, 0.).0, panel) }
    }

    /// A thin strip over a divider that resizes the pane next to it. `at` is the divider's
    /// distance from the left (sidebar) or right (panel) edge of the body.
    pub(super) fn resize_handle(&self, edge: Edge, at: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let dragging = self.pane_drag.is_some_and(|d| d.edge == edge);
        let strip = div()
            .id(match edge {
                Edge::Sidebar => "resize-sidebar",
                Edge::Panel => "resize-panel",
            })
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(GRAB))
            .flex()
            .justify_center()
            .cursor(gpui::CursorStyle::ResizeLeftRight)
            .group("resize")
            .child(
                div()
                    .w(px(2.))
                    .h_full()
                    .bg(if dragging { accent_h().opacity(0.8) } else { accent_h().opacity(0.) })
                    .group_hover("resize", |s| s.bg(accent_h().opacity(0.55))),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if ev.click_count >= 2 {
                        this.pane_drag = None;
                        this.eng.edit(|lib| match edge {
                            Edge::Sidebar => lib.ui.sidebar_w = 0.,
                            Edge::Panel => lib.ui.panel_w = 0.,
                        });
                        cx.notify();
                        return;
                    }
                    let start_w = match edge {
                        Edge::Sidebar => this.sidebar_w(),
                        Edge::Panel => this.panel_w(),
                    };
                    this.pane_drag = Some(PaneDrag { edge, start_x: f32::from(ev.position.x), start_w, w: start_w });
                    cx.notify();
                }),
            );
        match edge {
            Edge::Sidebar => strip.left(px(at - GRAB / 2.)),
            Edge::Panel => strip.right(px(at - GRAB / 2.)),
        }
    }

    /// While a divider is dragged, follows the pointer anywhere in the window and ends the drag
    /// on release (even over another pane).
    pub(super) fn resize_tracker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let me = cx.entity().downgrade();
        let active = self.pane_drag.is_some();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                if !active {
                    return;
                }
                window.set_window_cursor_style(gpui::CursorStyle::ResizeLeftRight);
                let m = me.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                    if phase != gpui::DispatchPhase::Capture {
                        return;
                    }
                    let _ = m.update(cx, |p, cx| p.drag_divider(f32::from(ev.position.x), window, cx));
                });
                let m = me.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase != gpui::DispatchPhase::Capture {
                        return;
                    }
                    let _ = m.update(cx, |p, cx| p.end_divider_drag(cx));
                });
            },
        )
        .absolute()
        .size_0()
    }

    /// Headless tests: drags divider `edge` by `dx` px, as the pointer would.
    pub(super) fn test_drag(&mut self, edge: Edge, dx: f32, window: &mut Window, cx: &mut Context<Self>) {
        let start_w = match edge {
            Edge::Sidebar => self.sidebar_w(),
            Edge::Panel => self.panel_w(),
        };
        self.pane_drag = Some(PaneDrag { edge, start_x: 500., start_w, w: start_w });
        self.drag_divider(500. + dx, window, cx);
        self.end_divider_drag(cx);
    }

    fn drag_divider(&mut self, x: f32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut d) = self.pane_drag else { return };
        let total = f32::from(window.viewport_size().width);
        let dx = x - d.start_x;
        let w = match d.edge {
            Edge::Sidebar => {
                let other = if self.panel_shown() { self.panel_w() } else { 0. };
                let hi = SIDEBAR_RANGE.1.min(total - other - MAIN_MIN).max(SIDEBAR_RANGE.0);
                (d.start_w + dx).clamp(SIDEBAR_RANGE.0, hi).round()
            }
            Edge::Panel => {
                let hi = PANEL_RANGE.1.min(total - self.sidebar_w() - MAIN_MIN).max(PANEL_RANGE.0);
                (d.start_w - dx).clamp(PANEL_RANGE.0, hi).round()
            }
        };
        if w != d.w {
            d.w = w;
            self.pane_drag = Some(d);
            cx.notify();
        }
    }

    fn end_divider_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(d) = self.pane_drag.take() {
            // A plain click on the divider keeps the saved width.
            if d.w != d.start_w {
                self.eng.edit(|lib| match d.edge {
                    Edge::Sidebar => lib.ui.sidebar_w = d.w,
                    Edge::Panel => lib.ui.panel_w = d.w,
                });
            }
            cx.notify();
        }
    }

    /// The right panel (lyrics / queue) takes up room in the window.
    pub(super) fn panel_shown(&self) -> bool {
        !matches!(self.eng.view, crate::View::Cinema | crate::View::Queue) && self.panel() != super::Panel::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panes_give_way_to_the_page() {
        // Room for everything: untouched.
        assert_eq!(fit(1500., 232., 372.), (232., 372.));
        // The panel shrinks first, then the sidebar, and the page keeps its width.
        assert_eq!(fit(1300., 420., 720.), (420., 500.));
        assert_eq!(fit(1000., 420., 720.), (380., 240.));
        assert_eq!(fit(700., 420., 0.), (320., 0.));
        // Too small for all three: the panes stop at their floor.
        assert_eq!(fit(667., 420., 720.), PANE_FLOOR);
    }
}
