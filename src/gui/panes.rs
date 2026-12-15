//! The window's big regions as cached GPUI views.
//!
//! Before, every frame rebuilt and re-laid-out the whole window, even when only the progress
//! bar or the bass glow had moved (≈ a full CPU core while playing). Now the sidebar, the
//! main page and the right panel are separate views mounted with `.cached()`: GPUI replays
//! their last layout and drawing unless they are told to redraw.
//!
//! * Any `cx.notify()` on [`Player`] (clicks, keys, finished downloads, …) redraws every pane,
//!   exactly like before.
//! * Continuous animation asks only for what moves: a pane that animates requests its own next
//!   frame, and the always-redrawn root (top bar, toast, full player) uses [`Ticker`].
//!
//! Panes render through the player (`Player::render_pane`), so all existing listeners still
//! belong to `Player`.

use gpui::{div, prelude::*, Context, Entity, Subscription, WeakEntity, Window};

use super::Player;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PaneKind {
    Sidebar = 1,
    Main = 2,
    Panel = 3,
    Bar = 4,
}

/// Which panes need another frame for their own animation.
#[derive(Default, Clone, Copy)]
pub struct Live {
    pub root: bool,
    pub sidebar: bool,
    pub main: bool,
    pub panel: bool,
    pub bar: bool,
}

impl Live {
    pub fn get(&self, kind: PaneKind) -> bool {
        match kind {
            PaneKind::Sidebar => self.sidebar,
            PaneKind::Main => self.main,
            PaneKind::Panel => self.panel,
            PaneKind::Bar => self.bar,
        }
    }
}

pub struct Pane {
    player: WeakEntity<Player>,
    kind: PaneKind,
    _redraw_with_player: Subscription,
}

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kind = self.kind;
        let Some(player) = self.player.upgrade() else { return div().into_any_element() };
        let (el, extra_live) = player.update(cx, |p, cx| p.render_pane(kind, window, cx));
        if extra_live {
            // Only needed when `render_pane` called `elapsed()` on a pane not already scheduled by `tick`.
            window.request_animation_frame();
        }
        el
    }
}

/// An empty view whose only job is to be notified: that redraws the root, which is cheap,
/// without telling the panes to redraw.
pub struct Ticker;

impl Render for Ticker {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub struct Panes {
    pub sidebar: Entity<Pane>,
    pub main: Entity<Pane>,
    pub panel: Entity<Pane>,
    pub bar: Entity<Pane>,
    pub ticker: Entity<Ticker>,
}

impl Panes {
    pub fn new(player: &Entity<Player>, cx: &mut Context<Player>) -> Self {
        let mut mk = |kind| {
            let player = player.clone();
            cx.new(|cx| Pane {
                player: player.downgrade(),
                kind,
                _redraw_with_player: cx.observe(&player, |_, _, cx| cx.notify()),
            })
        };
        Self { sidebar: mk(PaneKind::Sidebar), main: mk(PaneKind::Main), panel: mk(PaneKind::Panel), bar: mk(PaneKind::Bar), ticker: cx.new(|_| Ticker) }
    }
}
