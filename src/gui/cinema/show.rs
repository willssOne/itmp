//! The words of one frame: which line is where, how far it has come or gone, and who sings
//! behind it. They go on top of a stage's scene, or into a film's.

use std::rc::Rc;

use gpui::{point, px, App, Bounds, Hsla, Pixels, Window};

use super::director::Style;
use super::kinetic::{self, Beat, Block, Case, Face, Lettering, Room, Row, Setting};
use super::tune::Letters;
use super::words::{Lead, Script};

/// Where the backing vocals' band starts on a stage, as a share of the picture's height.
pub const BACKING_TOP: f32 = 0.76;
/// How high the band is.
const BACKING_H: f32 = 0.18;

pub fn smooth(t: f32) -> f32 {
    kinetic::smooth(t as f64)
}

/// Any text of a title card: the song's name, and who it's by.
pub struct Title {
    pub lead: Lead,
    pub block: Block,
    pub artist: Row,
}

impl Title {
    /// `size` is the artist's.
    pub fn new(window: &Window, title: &str, artist: &str, set: &Setting, size: f32) -> Self {
        let lead = Lead::spoken(title, 0.55, 0.13);
        let by = Lead::spoken(artist, 0.3, 0.1);
        Self { block: Block::new(window, &lead, set), artist: kinetic::row(window, &by.words, Face::Serif, size, set.w * 0.88, true), lead }
    }

    /// How a film sets its title card.
    pub fn setting(lettering: &Lettering, room: Room) -> Setting {
        Setting {
            w: room.w * 0.8,
            h: room.h * 0.5,
            largest: 150. * room.scale,
            leading: 1.1,
            space: 0.25,
            face: lettering.face,
            case: if lettering.upper { Case::Upper } else { Case::Lower },
            grow: 1.,
            accent: None,
            left: false,
            stretch: false,
            alone: false,
            mixed: false,
        }
    }
}

/// The song's name in the corner, for songs that start singing at once.
pub struct Corner {
    pub title: Row,
    pub artist: Row,
}

impl Corner {
    pub fn new(window: &Window, title: &str, artist: &str, room: Room) -> Self {
        let line = |text: &str, face, size: f32| kinetic::row(window, &Lead::spoken(text, 0.4, 0.12).words, face, size * room.scale, room.w * 0.5, false);
        Self { title: line(title, Face::Bold, 30.), artist: line(artist, Face::Serif, 26.) }
    }

    pub fn paint(&self, area: Bounds<Pixels>, room: Room, clock: f32, fade: f32, beat: Beat, window: &mut Window, cx: &mut App) {
        let (w, h) = (f32::from(area.size.width), f32::from(area.size.height));
        let x = f32::from(area.origin.x) + w * 0.05;
        let y = f32::from(area.origin.y) + (h - room.h) / 2. + room.h * 0.93;
        let size = self.title.size;
        let wide = self.title.w.max(self.artist.w);
        kinetic::shade((x + wide * 0.45, y - size * 0.8), wide * 1.5 + 120., size * 4.2, 0.4 * fade, window);
        let bar = Bounds { origin: point(px(x - size * 0.42), px(y - size * 1.9)), size: gpui::size(px(3. * room.scale), px(size * 2.1 * smooth(clock / 0.5))) };
        window.paint_quad(gpui::fill(bar, beat.tint.opacity(fade)));
        let beat = Beat { pos: clock as f64, ..beat };
        kinetic::rise(&self.title, x, y - size * 0.95, beat.white, fade, beat, window, cx);
        kinetic::rise(&self.artist, x, y + size * 0.1, beat.tint, fade, beat, window, cx);
    }
}

/// One lead line of a frame.
pub struct Line {
    /// Its number in the script.
    pub i: usize,
    pub style: Style,
    pub block: Rc<Block>,
    /// How much of it has left, 0..=1.
    pub gone: f32,
}

/// A line of Flow's column.
pub struct Rolling {
    pub i: usize,
    pub block: Rc<Block>,
    /// Its middle, relative to the column's.
    pub y: f32,
    /// 1 while it's the current one.
    pub near: f32,
    pub fade: f32,
}

/// Someone singing in the background.
pub struct Voice {
    pub row: Rc<Row>,
    pub lane: usize,
    pub lanes: usize,
    pub fade: f32,
}

/// The size of a backing phrase's letters.
pub fn voice_size(lettering: Option<&Lettering>, lanes: usize, room: Room) -> f32 {
    match lettering {
        Some(_) => 52. * room.scale * if lanes > 1 { 0.8 } else { 1. },
        None => (52. * room.scale).min(room.h * BACKING_H / lanes.max(1) as f32 * 0.62).max(14.),
    }
}

/// Everything the words need for one frame.
pub struct Show {
    pub script: Rc<Script>,
    pub beat: Beat,
    pub room: Room,
    /// The film the words are for; `None` puts them on top of a stage.
    pub lettering: Option<&'static Lettering>,
    /// What the listener changed about them.
    pub letters: Letters,
    /// A song that never shouts.
    pub cold: bool,
    pub line: Option<Line>,
    pub leaving: Option<Line>,
    pub flow: Vec<Rolling>,
    pub backing: Vec<Voice>,
    /// The song's name over the frame, its clock and opacity.
    pub title: Option<(Rc<Title>, f32, f32)>,
    /// Seconds until the next line after a long break.
    pub count: Option<f32>,
    /// How far down words may go before they'd be behind the controls, in pixels.
    pub floor: f32,
}

impl Show {
    /// Darkness behind the words. Films light their words themselves.
    fn shade(&self) -> f32 {
        if self.lettering.is_some() { 0. } else { 0.34 }
    }

    /// The top of the room words have in a window `h` high.
    fn top(&self, h: f32) -> f32 {
        (h - self.room.h) / 2.
    }

    /// Whether the words stay where they are when the controls come up.
    fn is_fixed(&self) -> bool {
        self.lettering.is_some_and(|l| l.fixed)
    }

    /// Where a line's middle (or left edge) is in a `w` by `h` window. Words make way for the
    /// controls, and on a stage for backing vocals sung while they're up.
    fn place(&self, line: &Line, w: f32, h: f32) -> (f32, f32) {
        let y_of = |share: f32| self.top(h) + self.room.h * share;
        let hook = self.script.leads.get(line.i).is_some_and(|l| l.hook);
        let (at, ends) = match self.lettering {
            Some(l) => (l.place(line.style, hook, self.cold), self.floor),
            None => {
                let y = match line.style {
                    Style::Type => 0.7,
                    Style::Slam => 0.48,
                    _ => 0.46,
                };
                let ends = if self.script.has_company(line.i) { self.floor.min(y_of(BACKING_TOP)) } else { self.floor };
                ([0.5, y], ends)
            }
        };
        let at = if self.is_fixed() { at } else { self.letters.place(at) };
        let y = y_of(at[1]);
        (w * at[0], if self.is_fixed() { y } else { y.min(ends - line.block.h / 2.) })
    }

    fn title_at(&self, block: &Block, w: f32, h: f32) -> (f32, f32) {
        let at = self.lettering.map_or([0.5, 0.5], |l| l.title);
        let y = self.top(h) + self.room.h * at[1];
        (w * at[0], if self.is_fixed() { y } else { y.min(self.floor - block.h / 2.) })
    }

    /// The left edge and the middle of Flow's column.
    fn column(&self, w: f32, h: f32) -> (f32, f32) {
        let y = self.lettering.map_or(0.47, |l| l.at[1]);
        ((w - (w * 0.8).min(1500. * self.room.scale)) / 2., self.top(h) + self.room.h * y)
    }

    /// Whether anything is there to be read.
    pub fn is_up(&self) -> bool {
        self.line.is_some() || !self.flow.is_empty() || self.title.is_some() || self.count.is_some()
    }

    /// Where the words are, in shares of a `w` by `h` window: left, top, right, bottom.
    pub fn text_box(&self, w: f32, h: f32) -> Option<[f32; 4]> {
        let around = |block: &Block, (x, y): (f32, f32)| {
            let left = if block.left { x } else { x - block.w / 2. };
            [left / w, (y - block.h / 2.) / h, (left + block.w) / w, (y + block.h / 2.) / h]
        };
        if let Some((title, ..)) = &self.title {
            return Some(around(&title.block, self.title_at(&title.block, w, h)));
        }
        if let Some(line) = &self.line {
            return Some(around(&line.block, self.place(line, w, h)));
        }
        let (x, y) = self.column(w, h);
        self.flow.iter().find(|r| r.near > 0.5).map(|r| around(&r.block, (x, y + r.y)))
    }

    pub fn paint(&self, area: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let (x0, y0) = (f32::from(area.origin.x), f32::from(area.origin.y));
        let (w, h) = (f32::from(area.size.width), f32::from(area.size.height));
        let y_of = |share: f32| y0 + self.top(h) + self.room.h * share;
        let shift = |(x, y): (f32, f32)| (x0 + x, y0 + y);
        let leads = &self.script.leads;
        let floor = y0 + self.floor;
        let lines = || self.leaving.iter().chain(&self.line).filter(|l| l.style != Style::Flow);
        for line in lines() {
            let at = shift(self.place(line, w, h));
            kinetic::shade(at, line.block.w * 1.15 + 80., line.block.h * 1.3 + 60., self.shade() * (1. - line.gone), window);
        }
        for line in lines() {
            let Some(lead) = leads.get(line.i) else { continue };
            let beat = Beat { leaving: (line.gone > 0.).then_some(line.gone), ..self.beat };
            kinetic::paint_line(&line.block, &lead.words, line.i, line.style, shift(self.place(line, w, h)), beat, window, cx);
        }
        let (left, middle) = shift(self.column(w, h));
        if self.lettering.is_none() {
            let column = self.flow.iter().map(|f| f.fade).fold(0., f32::max);
            let wide = self.flow.iter().map(|f| f.block.w).fold(0., f32::max);
            kinetic::shade((left + wide * 0.45, middle), wide * 1.3 + 200., self.room.h * 0.8, 0.3 * column, window);
        }
        for r in &self.flow {
            if let Some(lead) = leads.get(r.i) {
                kinetic::flow_line(&r.block, &lead.words, left, middle + r.y, r.near, r.fade, self.beat, window, cx);
            }
        }

        // Backing vocals move up together, and fade where that would put them in the lead's way.
        let size = self.backing.iter().map(|v| v.row.size).fold(1., f32::max);
        let baseline = |v: &Voice| match self.lettering {
            Some(l) => y_of(l.backing) + (v.lane as f32 - (v.lanes.max(1) - 1) as f32 / 2.) * size * 1.15,
            None => y_of(BACKING_TOP + BACKING_H / v.lanes.max(1) as f32 * (v.lane as f32 + 0.6)),
        };
        let (mut lift, mut show) = (0., 1.);
        if !self.is_fixed() && !self.backing.is_empty() {
            let above = if self.flow.is_empty() { y0 } else { y_of(0.71) };
            let lead_ends = self.line.iter().map(|l| y0 + self.place(l, w, h).1 + l.block.h / 2.).fold(above, f32::max);
            let lowest = self.backing.iter().map(baseline).fold(f32::MIN, f32::max) + size * 0.35;
            let highest = self.backing.iter().map(baseline).fold(f32::MAX, f32::min) - size * 0.8;
            lift = (lowest - floor).max(0.);
            let clear = smooth((highest - lift - lead_ends) / (size * 0.5) + 0.5);
            show = 1. - smooth(lift / size) * (1. - clear);
        }
        for v in &self.backing {
            kinetic::rise(&v.row, x0 + (w - v.row.w) / 2., baseline(v) - lift, self.beat.tint, v.fade * show, self.beat, window, cx);
        }

        if let Some((title, clock, fade)) = &self.title {
            let beat = Beat { pos: *clock as f64, white: self.beat.white.opacity(*fade), ..self.beat };
            let (x, y) = shift(self.title_at(&title.block, w, h));
            kinetic::shade((x, y), title.block.w * 1.1 + 80., title.block.h * 1.3 + 100., self.shade() * 0.9 * fade, window);
            kinetic::paint_line(&title.block, &title.lead.words, 7, Style::Float, (x, y), beat, window, cx);
            let above = y - title.block.h / 2. - title.artist.size * 0.45;
            kinetic::rise(&title.artist, x - title.artist.w / 2., above, beat.tint, *fade, beat, window, cx);
        }
        if let Some(left_s) = self.count {
            let r = 7. * self.room.scale;
            for k in 0..3 {
                let due = left_s - (2 - k) as f32;
                let lit = smooth(1. - due);
                let own = smooth((3.6 - left_s) / 0.4) * smooth(left_s / 0.18);
                let grow = r * (0.8 + 0.35 * lit * (1. - (due.fract().abs()) * 0.3) + 0.1 * self.beat.beat);
                let at = (x0 + w / 2. + (k as f32 - 1.) * r * 4.2, y_of(0.47));
                let dot = Bounds { origin: point(px(at.0 - grow), px(at.1 - grow)), size: gpui::size(px(grow * 2.), px(grow * 2.)) };
                let color: Hsla = if lit > 0.5 { self.beat.tint } else { self.beat.white };
                window.paint_quad(gpui::fill(dot, color.opacity(own * (0.28 + 0.72 * lit))).corner_radii(px(grow)));
            }
        }
    }
}
