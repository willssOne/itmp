//! What the listener changed about Cinema: how the words are set, the colours the cover is dyed
//! in, how strong the camera's effects are, and each scene's own options. Nothing changed means
//! every scene as it was made.

use gpui::film::FilmCamera;
use gpui::stage::Lens;

use super::director::{index, Choice};
use super::films::Reel;
use super::kinetic::{Case, Face, Room, Setting};
use crate::cache::CineTune;

const fn choice(key: &'static str, name: &'static str) -> Choice {
    Choice { key, name, icon: "", picture: None }
}

/// The scene's own first, then every typeface.
pub const FACES: [Choice; 8] = [
    choice("", "Auto"),
    choice("bold", "Bold"),
    choice("serif", "Serif"),
    choice("mono", "Mono"),
    choice("anton", "Poster"),
    choice("black", "Gothic"),
    choice("marker", "Marker"),
    choice("plain", "Terminal"),
];
const FACE_ORDER: [Face; 7] = [Face::Bold, Face::Serif, Face::Space, Face::Anton, Face::Black, Face::Marker, Face::Mono];

pub const CASES: [Choice; 4] = [choice("", "Auto"), choice("upper", "CAPITALS"), choice("lower", "lowercase"), choice("own", "As written")];
const CASE_ORDER: [Case; 3] = [Case::Upper, Case::Lower, Case::Own];

pub const PLACES: [Choice; 5] = [choice("", "Auto"), choice("top", "Top"), choice("middle", "Middle"), choice("low", "Low"), choice("left", "Left")];
/// Where a line's middle is, or its left edge.
const PLACE_ORDER: [([f32; 2], bool); 4] = [([0.5, 0.25], false), ([0.5, 0.47], false), ([0.5, 0.7], false), ([0.06, 0.47], true)];

/// Colours the cover can be dyed in, with what stands for them in the picker.
pub const COLORS: [(Choice, u32); 14] = [
    (choice("", "Cover"), 0),
    (choice("vivid", "Vivid"), 0xff3d7f),
    (choice("mono", "Black & white"), 0xc9c9cf),
    (choice("negative", "Negative"), 0x1fb8a6),
    (choice("opposite", "Opposite"), 0x7a5cff),
    (choice("red", "Red"), 0xe5262e),
    (choice("orange", "Orange"), 0xf5821f),
    (choice("gold", "Gold"), 0xe8b923),
    (choice("green", "Green"), 0x3fb950),
    (choice("teal", "Teal"), 0x17b3b3),
    (choice("ice", "Ice"), 0x7fc4f5),
    (choice("blue", "Blue"), 0x2f6bff),
    (choice("violet", "Violet"), 0x8f4bff),
    (choice("pink", "Pink"), 0xff5fb0),
];

/// The name of a colour that is still known.
pub fn dye(tune: &CineTune) -> &'static str {
    COLORS.iter().map(|c| c.0.key).find(|k| *k == tune.color).unwrap_or("")
}

/// A slider. Its values are percent.
pub struct Dial {
    pub key: &'static str,
    pub name: &'static str,
    pub min: i32,
    pub max: i32,
    /// Where it stands untouched.
    pub rest: i32,
}

const fn dial(key: &'static str, name: &'static str, min: i32, max: i32, rest: i32) -> Dial {
    Dial { key, name, min, max, rest }
}

pub const SIZE: usize = 0;
/// Dials of the camera's own movement, and those of the picture.
pub const MOVES: std::ops::Range<usize> = 1..4;
pub const PICTURE: std::ops::Range<usize> = 4..13;
pub const DIALS: [Dial; 13] = [
    dial("size", "Size", 50, 160, 100),
    dial("motion", "Shake", 0, 200, 100),
    dial("cuts", "Cuts", 0, 300, 100),
    dial("flash", "Flashes", 0, 200, 100),
    dial("light", "Brightness", 40, 180, 100),
    dial("contrast", "Contrast", 0, 200, 100),
    dial("colour", "Saturation", 0, 200, 100),
    dial("warmth", "Warmth", -100, 100, 0),
    dial("glow", "Glow", 0, 300, 100),
    dial("grain", "Grain", 0, 300, 100),
    dial("edges", "Dark edges", 0, 200, 100),
    dial("fringe", "Colour fringe", 0, 300, 100),
    dial("tape", "Tape", 0, 100, 0),
];

impl Dial {
    pub fn read(&self, tune: &CineTune) -> i32 {
        tune.dials.get(self.key).copied().unwrap_or(self.rest).clamp(self.min, self.max)
    }

    /// The value at `x` of its track, in steps of 5.
    pub fn at(&self, x: f32) -> i32 {
        let v = self.min as f32 + (self.max - self.min) as f32 * x.clamp(0., 1.);
        ((v / 5.).round() as i32 * 5).clamp(self.min, self.max)
    }

    pub fn share(&self, value: i32) -> f32 {
        (value - self.min) as f32 / (self.max - self.min) as f32
    }

    pub fn write(&self, tune: &mut CineTune, value: i32) {
        if value == self.rest {
            tune.dials.remove(self.key);
        } else {
            tune.dials.insert(self.key.to_string(), value.clamp(self.min, self.max));
        }
    }
}

/// The dials as numbers: 1 is untouched, for warmth and tape 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dials {
    motion: f32,
    cuts: f32,
    flash: f32,
    light: f32,
    contrast: f32,
    colour: f32,
    warmth: f32,
    glow: f32,
    grain: f32,
    edges: f32,
    fringe: f32,
    tape: f32,
}

/// Less than 1 takes away from what is there; more than 1 adds, even where there was nothing.
fn push(from: f32, k: f32, add: f32) -> f32 {
    from * k + (k - 1.).max(0.) * add
}

impl Dials {
    pub fn of(tune: &CineTune) -> Self {
        let v = |i: usize| DIALS[i].read(tune) as f32 / 100.;
        Self {
            motion: v(1),
            cuts: v(2),
            flash: v(3),
            light: v(4),
            contrast: v(5),
            colour: v(6),
            warmth: v(7),
            glow: v(8),
            grain: v(9),
            edges: v(10),
            fringe: v(11),
            tape: v(12),
        }
    }

    /// How much longer shots last. Without cuts there is only the first.
    pub fn hold(&self) -> f32 {
        if self.cuts <= 0. { 1e6 } else { 1. / self.cuts }
    }

    pub fn film(&self, c: &mut FilmCamera) {
        c.exposure *= 2f32.powf((self.light - 1.) * 1.5);
        c.contrast *= 1. + (self.contrast - 1.) * 0.35;
        c.saturation *= self.colour;
        c.warmth += self.warmth * 0.9;
        c.bloom = push(c.bloom, self.glow, 0.5);
        c.halation = push(c.halation, self.glow, 0.3);
        c.streak *= self.glow;
        c.grain = push(c.grain, self.grain, 0.25);
        c.vignette = push(c.vignette, self.edges, 0.45).min(1.);
        c.aberration = push(c.aberration, self.fringe, 0.002);
        c.vhs = c.vhs.max(self.tape);
        c.shake = c.shake.map(|v| v * self.motion);
        c.roll *= self.motion;
        c.zoom = 1. + (c.zoom - 1.) * self.motion;
        c.radial = (c.radial * self.motion).min(1.);
        c.flash *= self.flash;
    }

    pub fn stage(&self, l: &mut Lens) {
        l.contrast *= 1. + (self.contrast - 1.) * 0.35;
        l.saturation *= self.colour;
        l.warmth += self.warmth * 0.9;
        l.bloom = push(l.bloom, self.glow, 0.4);
        l.grain = push(l.grain, self.grain, 0.25);
        l.vignette = push(l.vignette, self.edges, 0.45).min(1.);
        l.aberration = push(l.aberration, self.fringe, 0.002);
        l.vhs = l.vhs.max(self.tape);
        l.shake = l.shake.map(|v| v * self.motion);
        l.roll *= self.motion;
        l.zoom = 1. + (l.zoom - 1.) * self.motion;
        l.radial = (l.radial * self.motion).min(1.);
        l.flash *= self.flash;
    }

    /// How much darker a stage is, which has no exposure of its own.
    pub fn dim(&self) -> f32 {
        ((1. - self.light) * 0.9).clamp(0., 0.6)
    }
}

/// How the words are set, where the listener has a say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letters {
    face: Option<Face>,
    case: Option<Case>,
    place: Option<([f32; 2], bool)>,
    size: f32,
    /// No word is set apart.
    plain: bool,
    /// No backing vocals.
    pub solo: bool,
}

impl Letters {
    pub fn of(tune: &CineTune) -> Self {
        let pick = |choices: &[Choice], key: &str| index(choices, key).checked_sub(1);
        Self {
            face: pick(&FACES, &tune.face).map(|i| FACE_ORDER[i]),
            case: pick(&CASES, &tune.case).map(|i| CASE_ORDER[i]),
            place: pick(&PLACES, &tune.place).map(|i| PLACE_ORDER[i]),
            size: DIALS[SIZE].read(tune) as f32 / 100.,
            plain: tune.plain,
            solo: tune.solo,
        }
    }

    /// `set`, changed the way they want it.
    pub fn set(&self, set: Setting, room: Room) -> Setting {
        let grown = |v: f32, most: f32| if self.size > 1. { (v * self.size).min(v.max(most)) } else { v * self.size };
        Setting {
            face: self.face.unwrap_or(set.face),
            grow: self.face.map_or(set.grow, |f| f.grow()),
            case: self.case.unwrap_or(set.case),
            accent: set.accent.filter(|_| !self.plain),
            left: self.place.map_or(set.left, |p| p.1),
            largest: set.largest * self.size,
            w: grown(set.w, room.w * 0.92),
            h: grown(set.h, room.h * 0.8),
            ..set
        }
    }

    /// Where a line goes that would be at `at`.
    pub fn place(&self, at: [f32; 2]) -> [f32; 2] {
        self.place.map_or(at, |p| p.0)
    }

    pub fn size(&self) -> f32 {
        self.size
    }
}

/// One of a scene's own options. The first choice is the scene as it was made.
#[derive(Debug)]
pub struct Knob {
    pub key: &'static str,
    pub name: &'static str,
    pub choices: &'static [&'static str],
}

pub fn knob_key(reel: &Reel, knob: &Knob) -> String {
    format!("{}.{}", reel.key(), knob.key)
}

pub fn picked(tune: &CineTune, reel: &Reel, knob: &Knob) -> usize {
    let name = tune.options.get(&knob_key(reel, knob));
    name.and_then(|n| knob.choices.iter().position(|c| c == n)).unwrap_or(0)
}

/// What a scene's shader is told of its options.
pub fn knobs(tune: &CineTune, reel: &Reel) -> [f32; 4] {
    let mut out = [0.; 4];
    for (v, knob) in out.iter_mut().zip(reel.options) {
        *v = picked(tune, reel, knob) as f32;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::director::SCENES;
    use super::*;

    #[test]
    fn nothing_changed_changes_nothing() {
        let tune = CineTune::default();
        let mut camera = FilmCamera { exposure: 0.9, bloom: 1.2, grain: 0.3, vignette: 0.4, warmth: 0.35, zoom: 1.02, shake: [0.01, 0.], ..Default::default() };
        let before = camera;
        Dials::of(&tune).film(&mut camera);
        assert_eq!(camera, before);
        assert_eq!((Dials::of(&tune).hold(), Dials::of(&tune).dim(), dye(&tune)), (1., 0., ""));
        let room = Room { w: 1600., h: 900., scale: 1. };
        let set = Setting { w: 1200., h: 500., largest: 100., leading: 1.1, space: 0.25, face: Face::Bold, case: Case::Lower, grow: 1., accent: Some(Face::Serif), left: false, stretch: false, alone: false, mixed: false };
        assert_eq!(Letters::of(&tune).set(set, room), set);
    }

    #[test]
    fn dials_forget_their_rest_and_stay_on_their_track() {
        let mut tune = CineTune::default();
        for d in &DIALS {
            assert_eq!(d.at(d.share(d.rest)), d.rest, "{}", d.key);
            d.write(&mut tune, d.max);
            assert_eq!(d.read(&tune), d.max);
            d.write(&mut tune, d.rest);
        }
        assert!(tune.dials.is_empty());
        tune.dials.insert("glow".into(), 9000);
        assert_eq!(DIALS[8].read(&tune), 300);
    }

    #[test]
    fn effects_can_be_taken_away_and_added() {
        let with = |key: &str, v: i32| {
            let mut tune = CineTune::default();
            tune.dials.insert(key.into(), v);
            let mut c = FilmCamera { shake: [0.01, 0.01], zoom: 1.03, ..Default::default() };
            c.grain = 0.;
            Dials::of(&tune).film(&mut c);
            c
        };
        assert!(with("grain", 200).grain > 0.2);
        assert_eq!((with("motion", 0).shake, with("motion", 0).zoom), ([0., 0.], 1.));
        assert_eq!(with("tape", 100).vhs, 1.);
    }

    #[test]
    fn options_have_a_default_and_forget_what_is_gone() {
        for reel in SCENES.iter().filter_map(|c| c.reel()) {
            assert!(reel.options.len() <= 4, "{}", reel.key());
            for knob in reel.options {
                assert!(knob.choices.len() >= 2 && knob.choices.len() <= 6, "{}", reel.key());
                let mut tune = CineTune::default();
                assert_eq!(picked(&tune, reel, knob), 0);
                tune.options.insert(knob_key(reel, knob), knob.choices[1].into());
                assert_eq!(picked(&tune, reel, knob), 1);
                tune.options.insert(knob_key(reel, knob), "from the future".into());
                assert_eq!(picked(&tune, reel, knob), 0);
            }
        }
    }
}
