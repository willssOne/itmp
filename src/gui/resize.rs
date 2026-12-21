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
/// The main page never gets narrower than this while dragging.
const MAIN_MIN: f32 = 380.;
/// Width of the invisible grab strip centred on each divider.
const GRAB: f32 = 8.;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge {
    Sidebar,
    Panel,
}

/// A divider being dragged: where the pointer and the width were when it started.
#[derive(Clone, Copy, Debug)]
pub struct PaneDrag {
    edge: Edge,
    start_x: f32,
    start_w: f32,
}

fn saved(w: f32, default: f32, (lo, hi): (f32, f32)) -> f32 {
    if w > 0. { w.clamp(lo, hi) } else { default }
}

impl Player {
    pub(super) fn sidebar_w(&self) -> f32 {
        saved(self.eng.lib.ui.sidebar_w, SIDEBAR_DEFAULT, SIDEBAR_RANGE)
    }

    pub(super) fn panel_w(&self) -> f32 {
        saved(self.eng.lib.ui.panel_w, PANEL_DEFAULT, PANEL_RANGE)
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
                    this.pane_drag = Some(PaneDrag { edge, start_x: f32::from(ev.position.x), start_w });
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
        self.pane_drag = Some(PaneDrag { edge, start_x: 500., start_w });
        self.drag_divider(500. + dx, window, cx);
        self.end_divider_drag(cx);
    }

    fn drag_divider(&mut self, x: f32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.pane_drag else { return };
        let total = f32::from(window.viewport_size().width);
        let dx = x - d.start_x;
        match d.edge {
            Edge::Sidebar => {
                let other = if self.panel_shown() { self.panel_w() } else { 0. };
                let hi = SIDEBAR_RANGE.1.min(total - other - MAIN_MIN).max(SIDEBAR_RANGE.0);
                let w = (d.start_w + dx).clamp(SIDEBAR_RANGE.0, hi).round();
                if w != self.eng.lib.ui.sidebar_w {
                    self.eng.lib.ui.sidebar_w = w;
                    cx.notify();
                }
            }
            Edge::Panel => {
                let hi = PANEL_RANGE.1.min(total - self.sidebar_w() - MAIN_MIN).max(PANEL_RANGE.0);
                let w = (d.start_w - dx).clamp(PANEL_RANGE.0, hi).round();
                if w != self.eng.lib.ui.panel_w {
                    self.eng.lib.ui.panel_w = w;
                    cx.notify();
                }
            }
        }
    }

    fn end_divider_drag(&mut self, cx: &mut Context<Self>) {
        if self.pane_drag.take().is_some() {
            // `edit` reloads the library from disk, so the widths the drag left in memory go in here.
            let (side, panel) = (self.eng.lib.ui.sidebar_w, self.eng.lib.ui.panel_w);
            self.eng.edit(|lib| {
                lib.ui.sidebar_w = side;
                lib.ui.panel_w = panel;
            });
            cx.notify();
        }
    }

    /// The right panel (lyrics / queue) takes up room in the window.
    pub(super) fn panel_shown(&self) -> bool {
        !matches!(self.eng.view, crate::View::Cinema | crate::View::Queue) && self.panel() != super::Panel::None
    }
}
