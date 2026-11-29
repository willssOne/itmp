//! Procedural 3D wireframe prop library (36 distinct 3D models!) triggered by lyrics.
//!
//! When a lyric mentions e.g. "chanel", "rolex", "jet", "rocket", "guitar", "mic", "jordans",
//! "shades", "champagne", "trophy", "rose", "butterfly", "ghost", "alien", "katana", "diamond",
//! "tonka", "space", "crown", "money", etc., the matching 3D wireframe model pops in off to
//! the side the exact millisecond that word is spoken and spins in 3D on the GPU!

use crate::mood::Mood;
use std::f32::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropKind {
    ChanelBag,
    Diamond,
    SportsCar,
    Crown,
    CashStack,
    PlanetSaturn,
    Flame,
    Heart,
    Skull,
    Lightning,
    OceanWave,
    Wings,
    BladeStar,
    MusicNote,
    CitySkyline,
    CrystalPrism,
    WatchRolex,
    PrivateJet,
    Helicopter,
    Rocket,
    Guitar,
    Microphone,
    Headphones,
    Sneaker,
    Sunglasses,
    ChampagneBottle,
    Trophy,
    Rose,
    Butterfly,
    MoonCrescent,
    SunBurst,
    EarthGlobe,
    Ghost,
    AlienHead,
    Sword,
    Hourglass,
}

impl PropKind {
    pub const ALL: [PropKind; 36] = [
        PropKind::ChanelBag,
        PropKind::Diamond,
        PropKind::SportsCar,
        PropKind::Crown,
        PropKind::CashStack,
        PropKind::PlanetSaturn,
        PropKind::Flame,
        PropKind::Heart,
        PropKind::Skull,
        PropKind::Lightning,
        PropKind::OceanWave,
        PropKind::Wings,
        PropKind::BladeStar,
        PropKind::MusicNote,
        PropKind::CitySkyline,
        PropKind::CrystalPrism,
        PropKind::WatchRolex,
        PropKind::PrivateJet,
        PropKind::Helicopter,
        PropKind::Rocket,
        PropKind::Guitar,
        PropKind::Microphone,
        PropKind::Headphones,
        PropKind::Sneaker,
        PropKind::Sunglasses,
        PropKind::ChampagneBottle,
        PropKind::Trophy,
        PropKind::Rose,
        PropKind::Butterfly,
        PropKind::MoonCrescent,
        PropKind::SunBurst,
        PropKind::EarthGlobe,
        PropKind::Ghost,
        PropKind::AlienHead,
        PropKind::Sword,
        PropKind::Hourglass,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PropKind::ChanelBag => "Chanel Bag",
            PropKind::Diamond => "Diamond",
            PropKind::SportsCar => "Whip",
            PropKind::Crown => "Crown",
            PropKind::CashStack => "Cash",
            PropKind::PlanetSaturn => "Saturn",
            PropKind::Flame => "Flame",
            PropKind::Heart => "Heart",
            PropKind::Skull => "Skull",
            PropKind::Lightning => "Lightning",
            PropKind::OceanWave => "Wave",
            PropKind::Wings => "Wings",
            PropKind::BladeStar => "Chrome Star",
            PropKind::MusicNote => "Sound",
            PropKind::CitySkyline => "Skyline",
            PropKind::CrystalPrism => "Prism",
            PropKind::WatchRolex => "Watch",
            PropKind::PrivateJet => "Private Jet",
            PropKind::Helicopter => "Chopper",
            PropKind::Rocket => "Rocket",
            PropKind::Guitar => "Guitar",
            PropKind::Microphone => "Studio Mic",
            PropKind::Headphones => "Headphones",
            PropKind::Sneaker => "Sneaker",
            PropKind::Sunglasses => "Shades",
            PropKind::ChampagneBottle => "Champagne",
            PropKind::Trophy => "Trophy",
            PropKind::Rose => "Rose",
            PropKind::Butterfly => "Butterfly",
            PropKind::MoonCrescent => "Crescent",
            PropKind::SunBurst => "Sun",
            PropKind::EarthGlobe => "Globe",
            PropKind::Ghost => "Ghost",
            PropKind::AlienHead => "Alien",
            PropKind::Sword => "Katana",
            PropKind::Hourglass => "Hourglass",
        }
    }

    /// Fallback ambient 3D prop matched to any of the 18 moods + line hash for rich variety.
    pub fn for_mood(mood: Mood, seed: u64) -> Self {
        let pool: &[PropKind] = match mood {
            Mood::NightDrive => &[PropKind::SportsCar, PropKind::Sunglasses, PropKind::CitySkyline],
            Mood::Luxury => &[PropKind::Diamond, PropKind::ChanelBag, PropKind::WatchRolex, PropKind::Crown],
            Mood::Cyber => &[PropKind::PlanetSaturn, PropKind::AlienHead, PropKind::Rocket, PropKind::BladeStar],
            Mood::Rage => &[PropKind::Lightning, PropKind::Flame, PropKind::Skull, PropKind::Sword],
            Mood::Melancholy => &[PropKind::MoonCrescent, PropKind::Hourglass, PropKind::Ghost],
            Mood::Ocean => &[PropKind::OceanWave, PropKind::CrystalPrism, PropKind::Butterfly],
            Mood::Love => &[PropKind::Heart, PropKind::Rose, PropKind::Butterfly],
            Mood::Nature => &[PropKind::Butterfly, PropKind::SunBurst, PropKind::CrystalPrism],
            Mood::NeonCity => &[PropKind::CitySkyline, PropKind::Sunglasses, PropKind::BladeStar],
            Mood::DesertSunset => &[PropKind::SunBurst, PropKind::Hourglass, PropKind::SportsCar],
            Mood::ArcticIce => &[PropKind::Diamond, PropKind::CrystalPrism, PropKind::MoonCrescent],
            Mood::ClubLaser => &[PropKind::ChampagneBottle, PropKind::Headphones, PropKind::MusicNote],
            Mood::TokyoDrift => &[PropKind::Sword, PropKind::SportsCar, PropKind::CitySkyline],
            Mood::GothCathedral => &[PropKind::Ghost, PropKind::Wings, PropKind::Skull, PropKind::MoonCrescent],
            Mood::RetroVHS => &[PropKind::Sunglasses, PropKind::Headphones, PropKind::Guitar, PropKind::SunBurst],
            Mood::VolcanicAsh => &[PropKind::Flame, PropKind::Skull, PropKind::Lightning],
            Mood::CloudHeaven => &[PropKind::PrivateJet, PropKind::Wings, PropKind::SunBurst],
            Mood::UndergroundSubway => &[PropKind::Microphone, PropKind::Sneaker, PropKind::Headphones],
        };
        pool[(seed as usize) % pool.len()]
    }
}

pub fn detect_prop_for_lyric(line_text: &str) -> Option<PropKind> {
    let lower = line_text.to_ascii_lowercase();
    let tokens: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    detect_prop_from_tokens(&tokens)
}

pub fn detect_prop_word(words: &[crate::lyrics::LrcWord]) -> Option<(PropKind, usize)> {
    for (i, w) in words.iter().enumerate() {
        if let Some(kind) = detect_prop_for_lyric(&w.text) {
            return Some((kind, i));
        }
    }
    None
}

fn detect_prop_from_tokens(tokens: &[&str]) -> Option<PropKind> {
    const RULES: &[(PropKind, &[&str])] = &[
        (
            PropKind::ChanelBag,
            &[
                "chanel", "birkin", "hermes", "bag", "bags", "purse", "prada", "gucci", "louis",
                "vuitton", "lv", "balenci", "balenciaga", "dior", "fendi", "designer", "chinchilla",
                "fur", "fashion",
            ],
        ),
        (
            PropKind::WatchRolex,
            &[
                "rolex", "patek", "audemars", "ap", "watch", "watches", "bustdown", "clock",
                "tick", "ticking", "hours", "minutes", "late",
            ],
        ),
        (
            PropKind::Diamond,
            &[
                "diamond", "diamonds", "vvs", "ice", "iced", "chain", "chains", "bling", "jewels",
                "jewelry", "frost", "frozen", "crystal", "glacier",
            ],
        ),
        (
            PropKind::PrivateJet,
            &[
                "jet", "jets", "plane", "airplane", "flight", "private", "g5", "airport",
                "takeoff", "miles", "firstclass",
            ],
        ),
        (
            PropKind::Helicopter,
            &["chopper", "heli", "helicopter", "rotor"],
        ),
        (
            PropKind::Rocket,
            &["rocket", "rockets", "launch", "blast", "astronaut", "liftoff", "boost"],
        ),
        (
            PropKind::SportsCar,
            &[
                "tonka", "gle", "benz", "mercedes", "lambo", "lamborghini", "ferrari", "porsche",
                "urus", "trackhawk", "bmw", "coupe", "whip", "car", "cars", "truck", "foreign",
                "drive", "drivin", "driving", "highway", "skrrt", "engine", "tires", "ride",
                "drift", "drifting",
            ],
        ),
        (
            PropKind::Sneaker,
            &[
                "shoes", "sneakers", "kicks", "jordan", "jordans", "nike", "rick", "boots",
                "walk", "step", "stepping", "run", "running",
            ],
        ),
        (
            PropKind::Sunglasses,
            &[
                "shades", "glasses", "sunglasses", "cartier", "tint", "tinted", "visor", "blind",
                "vision",
            ],
        ),
        (
            PropKind::ChampagneBottle,
            &[
                "champagne", "bottle", "bottles", "drink", "drinks", "drunk", "cup", "pour",
                "pouring", "lean", "henny", "wine", "toast", "party", "club", "vip",
            ],
        ),
        (
            PropKind::Trophy,
            &["trophy", "champion", "champ", "victory", "medal", "winner", "winning", "win"],
        ),
        (
            PropKind::Crown,
            &["crown", "king", "queen", "throne", "goat", "boss", "royal", "legend"],
        ),
        (
            PropKind::CashStack,
            &[
                "money", "cash", "bands", "racks", "dollar", "dollars", "million", "billion",
                "bread", "bank", "paid", "checks", "rich", "wealth", "paper", "stack", "stacks",
            ],
        ),
        (
            PropKind::AlienHead,
            &["alien", "aliens", "martian", "ufo", "abduct", "extraterrestrial", "2093"],
        ),
        (
            PropKind::PlanetSaturn,
            &[
                "space", "planet", "mars", "galaxy", "orbit", "universe", "cosmos", "saturn",
                "nebula",
            ],
        ),
        (
            PropKind::EarthGlobe,
            &["world", "earth", "globe", "global", "everywhere", "international", "map"],
        ),
        (
            PropKind::MoonCrescent,
            &["moon", "moonlight", "crescent", "midnight", "3am", "insomnia", "sleep", "tonight"],
        ),
        (
            PropKind::SunBurst,
            &[
                "sun", "sunshine", "sunny", "summer", "morning", "sunrise", "sunset", "bright",
                "shine", "shining", "glow", "desert",
            ],
        ),
        (
            PropKind::Guitar,
            &["guitar", "rock", "rockstar", "punk", "band", "strings", "riff", "concert", "stage"],
        ),
        (
            PropKind::Microphone,
            &["mic", "microphone", "rap", "spit", "verse", "bars", "studio", "booth", "record"],
        ),
        (
            PropKind::Headphones,
            &["headphones", "listen", "listening", "stereo", "volume", "loud", "speakers", "speaker"],
        ),
        (
            PropKind::MusicNote,
            &["music", "song", "sound", "beat", "bass", "melody", "sing", "voice", "radio", "copy"],
        ),
        (
            PropKind::Rose,
            &["rose", "roses", "flower", "flowers", "bloom", "petal", "garden", "pretty"],
        ),
        (
            PropKind::Butterfly,
            &["butterfly", "butterflies", "moth", "cocoon", "free", "freedom", "transform"],
        ),
        (
            PropKind::Heart,
            &[
                "love", "heart", "heartbreak", "broken", "baby", "kiss", "miss", "soul", "feel",
                "feelings", "crush", "mine",
            ],
        ),
        (
            PropKind::Ghost,
            &["ghost", "ghosts", "phantom", "spirit", "haunt", "haunted", "invisible", "vanish"],
        ),
        (
            PropKind::Skull,
            &[
                "dead", "die", "dying", "kill", "grave", "bones", "skull", "cancer", "poison",
                "toxic", "death", "vamp", "vampire",
            ],
        ),
        (
            PropKind::Sword,
            &["sword", "blade", "katana", "knife", "cut", "slice", "sharp", "warrior", "samurai", "war"],
        ),
        (
            PropKind::Flame,
            &[
                "fire", "burn", "burning", "flame", "flames", "hell", "demon", "demons", "devil",
                "rage", "hot", "heat", "lit", "smoke", "smoking", "ashes", "lava",
            ],
        ),
        (
            PropKind::Lightning,
            &[
                "thunder", "storm", "lightning", "shock", "electric", "flash", "energy", "power",
                "crazy", "psycho", "riot", "chaos",
            ],
        ),
        (
            PropKind::OceanWave,
            &[
                "wave", "waves", "surf", "ocean", "sea", "water", "rain", "tears", "cry", "crying",
                "drown", "drowning", "swim", "tide", "splash", "flood", "drip",
            ],
        ),
        (
            PropKind::Wings,
            &[
                "wings", "angel", "heaven", "fly", "flying", "bird", "birds", "parrot", "eagle",
                "clouds", "cloud", "high", "soar", "float",
            ],
        ),
        (
            PropKind::Hourglass,
            &[
                "wait", "waiting", "forever", "past", "future", "memory", "memories", "yesterday",
                "tomorrow", "years", "time",
            ],
        ),
        (
            PropKind::CitySkyline,
            &[
                "city", "tower", "penthouse", "skyline", "street", "streets", "neon", "downtown",
                "tokyo", "paris", "miami", "night", "subway", "tunnel",
            ],
        ),
        (
            PropKind::BladeStar,
            &["star", "stars", "superstar", "famous", "sparkle", "shiny"],
        ),
    ];

    for &(kind, words) in RULES {
        if tokens.iter().any(|tok| words.contains(tok)) {
            return Some(kind);
        }
    }
    None
}

#[derive(Debug, Clone, Copy)]
pub struct Edge3D {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub highlight: bool,
}

fn push_edge(out: &mut Vec<Edge3D>, a: [f32; 3], b: [f32; 3], highlight: bool) {
    out.push(Edge3D { a, b, highlight });
}

fn push_box(out: &mut Vec<Edge3D>, x0: f32, x1: f32, y0: f32, y1: f32, z0: f32, z1: f32, hi: bool) {
    let p = [
        [x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0],
        [x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1],
    ];
    let idx = [
        (0, 1), (1, 2), (2, 3), (3, 0),
        (4, 5), (5, 6), (6, 7), (7, 4),
        (0, 4), (1, 5), (2, 6), (3, 7),
    ];
    for (i, j) in idx {
        push_edge(out, p[i], p[j], hi);
    }
}

fn push_ring_xz(out: &mut Vec<Edge3D>, y: f32, rx: f32, rz: f32, segs: usize, tilt_x: f32, hi: bool) {
    let (st, ct) = tilt_x.sin_cos();
    let mut prev = [0.0f32; 3];
    for i in 0..=segs {
        let a = (i as f32 / segs as f32) * 2.0 * PI;
        let x = a.cos() * rx;
        let z0 = a.sin() * rz;
        let y_r = y * ct - z0 * st;
        let z_r = y * st + z0 * ct;
        let cur = [x, y_r, z_r];
        if i > 0 {
            push_edge(out, prev, cur, hi);
        }
        prev = cur;
    }
}

fn push_ring_xy(out: &mut Vec<Edge3D>, cx: f32, cy: f32, z: f32, rx: f32, ry: f32, segs: usize, hi: bool) {
    let mut prev = [0.0f32; 3];
    for i in 0..=segs {
        let a = (i as f32 / segs as f32) * 2.0 * PI;
        let cur = [cx + a.cos() * rx, cy + a.sin() * ry, z];
        if i > 0 {
            push_edge(out, prev, cur, hi);
        }
        prev = cur;
    }
}

fn push_extruded_poly(out: &mut Vec<Edge3D>, pts: &[(f32, f32)], half_z: f32, hi_front: bool) {
    for w in pts.windows(2) {
        push_edge(out, [w[0].0, w[0].1, half_z], [w[1].0, w[1].1, half_z], hi_front);
        push_edge(out, [w[0].0, w[0].1, -half_z], [w[1].0, w[1].1, -half_z], false);
    }
    let step = (pts.len() / 5).max(1);
    for (i, &(x, y)) in pts.iter().enumerate() {
        if i % step == 0 {
            push_edge(out, [x, y, -half_z], [x, y, half_z], false);
        }
    }
}

/// Generates a crisp 3D wireframe mesh (12–76 edges) for any of the 36 props!
pub fn build_prop_edges(kind: PropKind) -> Vec<Edge3D> {
    let mut e = Vec::with_capacity(72);
    match kind {
        PropKind::ChanelBag => {
            push_box(&mut e, -0.82, 0.82, -0.18, 0.72, -0.28, 0.28, false);
            push_edge(&mut e, [-0.82, -0.18, 0.29], [-0.40, 0.28, 0.29], false);
            push_edge(&mut e, [-0.40, 0.28, 0.29], [0.40, 0.28, 0.29], false);
            push_edge(&mut e, [0.40, 0.28, 0.29], [0.82, -0.18, 0.29], false);
            push_edge(&mut e, [-0.55, 0.72, 0.28], [-0.15, 0.28, 0.28], false);
            push_edge(&mut e, [0.55, 0.72, 0.28], [0.15, 0.28, 0.28], false);
            let c1 = [[-0.02, 0.14, 0.32], [-0.18, 0.14, 0.32], [-0.24, 0.26, 0.32], [-0.18, 0.38, 0.32], [-0.02, 0.38, 0.32]];
            let c2 = [[0.02, 0.14, 0.32], [0.18, 0.14, 0.32], [0.24, 0.26, 0.32], [0.18, 0.38, 0.32], [0.02, 0.38, 0.32]];
            for w in c1.windows(2) { push_edge(&mut e, w[0], w[1], true); }
            for w in c2.windows(2) { push_edge(&mut e, w[0], w[1], true); }
            for side in [-0.14f32, 0.14] {
                let mut prev = [-0.54, -0.18, side];
                for i in 1..=8 {
                    let ang = PI * (1.0 - i as f32 / 8.0);
                    let cur = [ang.cos() * 0.54, -0.18 - ang.sin() * 0.72, side];
                    push_edge(&mut e, prev, cur, true);
                    prev = cur;
                }
            }
        }
        PropKind::Diamond => {
            let segs = 8usize;
            for i in 0..segs {
                let a0 = (i as f32 / segs as f32) * 2.0 * PI;
                let a1 = ((i + 1) as f32 / segs as f32) * 2.0 * PI;
                let t0 = [a0.cos() * 0.50, -0.62, a0.sin() * 0.50];
                let t1 = [a1.cos() * 0.50, -0.62, a1.sin() * 0.50];
                let g0 = [a0.cos() * 0.92, -0.20, a0.sin() * 0.92];
                let g1 = [a1.cos() * 0.92, -0.20, a1.sin() * 0.92];
                push_edge(&mut e, t0, t1, true);
                push_edge(&mut e, g0, g1, true);
                push_edge(&mut e, t0, g0, false);
                push_edge(&mut e, g0, [0.0, 0.92, 0.0], false);
            }
        }
        PropKind::SportsCar => {
            push_box(&mut e, -1.05, 1.05, 0.05, 0.45, -0.48, 0.48, false);
            let (rf0, rf1, rb0, rb1) = ([-0.45, -0.34, -0.38], [0.35, -0.34, -0.38], [-0.45, -0.34, 0.38], [0.35, -0.34, 0.38]);
            push_edge(&mut e, rf0, rf1, false);
            push_edge(&mut e, rb0, rb1, false);
            push_edge(&mut e, rf0, rb0, false);
            push_edge(&mut e, rf1, rb1, false);
            push_edge(&mut e, rf0, [-0.82, 0.05, -0.46], false);
            push_edge(&mut e, rb0, [-0.82, 0.05, 0.46], false);
            push_edge(&mut e, rf1, [0.80, 0.05, -0.46], false);
            push_edge(&mut e, rb1, [0.80, 0.05, 0.46], false);
            push_edge(&mut e, [1.06, 0.16, -0.42], [1.06, 0.16, -0.18], true);
            push_edge(&mut e, [1.06, 0.16, 0.18], [1.06, 0.16, 0.42], true);
            push_edge(&mut e, [-1.06, 0.16, -0.42], [-1.06, 0.16, 0.42], true);
            for wx in [-0.62f32, 0.62] {
                for wz in [-0.50f32, 0.50] {
                    push_edge(&mut e, [wx - 0.22, 0.45, wz], [wx, 0.23, wz], true);
                    push_edge(&mut e, [wx, 0.23, wz], [wx + 0.22, 0.45, wz], true);
                    push_edge(&mut e, [wx + 0.22, 0.45, wz], [wx, 0.67, wz], true);
                    push_edge(&mut e, [wx, 0.67, wz], [wx - 0.22, 0.45, wz], true);
                }
            }
        }
        PropKind::Crown => {
            let segs = 12usize;
            for i in 0..segs {
                let a0 = (i as f32 / segs as f32) * 2.0 * PI;
                let a1 = ((i + 1) as f32 / segs as f32) * 2.0 * PI;
                let b0 = [a0.cos() * 0.72, 0.48, a0.sin() * 0.72];
                let b1 = [a1.cos() * 0.72, 0.48, a1.sin() * 0.72];
                let t0 = [a0.cos() * 0.90, if i % 2 == 0 { -0.62 } else { 0.05 }, a0.sin() * 0.90];
                let t1 = [a1.cos() * 0.90, if (i + 1) % 2 == 0 { -0.62 } else { 0.05 }, a1.sin() * 0.90];
                push_edge(&mut e, b0, b1, true);
                push_edge(&mut e, t0, t1, true);
                if i % 2 == 0 { push_edge(&mut e, b0, t0, false); }
            }
        }
        PropKind::CashStack => {
            push_box(&mut e, -0.92, 0.92, -0.42, 0.42, -0.22, 0.22, false);
            push_box(&mut e, -0.26, 0.26, -0.44, 0.44, -0.24, 0.24, true);
            for z in [-0.26f32, 0.26] {
                push_edge(&mut e, [0.0, -0.32, z], [0.0, 0.32, z], true);
                push_edge(&mut e, [0.16, -0.22, z], [-0.14, -0.22, z], true);
                push_edge(&mut e, [-0.14, -0.22, z], [-0.14, 0.0, z], true);
                push_edge(&mut e, [-0.14, 0.0, z], [0.14, 0.0, z], true);
                push_edge(&mut e, [0.14, 0.0, z], [0.14, 0.22, z], true);
                push_edge(&mut e, [0.14, 0.22, z], [-0.16, 0.22, z], true);
            }
        }
        PropKind::PlanetSaturn => {
            push_ring_xz(&mut e, 0.0, 0.54, 0.54, 12, 0.0, false);
            push_ring_xz(&mut e, 0.0, 0.54, 0.54, 12, PI * 0.5, false);
            push_ring_xz(&mut e, 0.0, 1.15, 1.15, 16, 0.45, true);
            push_ring_xz(&mut e, 0.0, 0.85, 0.85, 12, 0.45, true);
        }
        PropKind::Flame => {
            let pts: &[(f32, f32)] = &[
                (0.0, -0.95), (0.38, -0.35), (0.68, 0.15), (0.52, 0.68),
                (0.0, 0.90), (-0.52, 0.68), (-0.68, 0.15), (-0.38, -0.35), (0.0, -0.95),
            ];
            for rot in [0.0f32, PI * 0.5] {
                let (sr, cr) = rot.sin_cos();
                for w in pts.windows(2) {
                    push_edge(&mut e, [w[0].0 * cr, w[0].1, w[0].0 * sr], [w[1].0 * cr, w[1].1, w[1].0 * sr], true);
                }
            }
        }
        PropKind::Heart => {
            let pts: &[(f32, f32)] = &[
                (0.0, -0.25), (0.36, -0.68), (0.78, -0.52), (0.82, -0.05),
                (0.45, 0.42), (0.0, 0.88), (-0.45, 0.42), (-0.82, -0.05),
                (-0.78, -0.52), (-0.36, -0.68), (0.0, -0.25),
            ];
            push_extruded_poly(&mut e, pts, 0.18, true);
        }
        PropKind::Skull => {
            push_box(&mut e, -0.56, 0.56, -0.72, 0.18, -0.42, 0.42, false);
            push_box(&mut e, -0.34, 0.34, 0.18, 0.68, -0.30, 0.30, false);
            for ex in [-0.26f32, 0.26] {
                push_edge(&mut e, [ex - 0.12, -0.28, 0.44], [ex + 0.12, -0.28, 0.44], true);
                push_edge(&mut e, [ex + 0.12, -0.28, 0.44], [ex + 0.12, -0.06, 0.44], true);
                push_edge(&mut e, [ex + 0.12, -0.06, 0.44], [ex - 0.12, -0.06, 0.44], true);
                push_edge(&mut e, [ex - 0.12, -0.06, 0.44], [ex - 0.12, -0.28, 0.44], true);
            }
            for tx in [-0.18f32, 0.0, 0.18] {
                push_edge(&mut e, [tx, 0.28, 0.32], [tx, 0.58, 0.32], true);
            }
        }
        PropKind::Lightning => {
            let pts: &[(f32, f32)] = &[
                (0.20, -0.95), (-0.42, 0.04), (0.04, 0.04), (-0.22, 0.95),
                (0.45, -0.12), (-0.02, -0.12), (0.20, -0.95),
            ];
            push_extruded_poly(&mut e, pts, 0.12, true);
        }
        PropKind::OceanWave => {
            for row in 0..3 {
                let z = (row as f32 - 1.0) * 0.42;
                let ph = row as f32 * 0.85;
                let mut prev = [0.0f32; 3];
                for i in 0..=10 {
                    let u = i as f32 / 10.0;
                    let cur = [(u - 0.5) * 2.0, (u * 2.0 * PI + ph).sin() * 0.38, z];
                    if i > 0 { push_edge(&mut e, prev, cur, row == 1); }
                    prev = cur;
                }
            }
        }
        PropKind::Wings => {
            for s in [-1.0f32, 1.0] {
                push_edge(&mut e, [s * 0.12, 0.0, 0.0], [s * 0.98, -0.68, -0.22], true);
                push_edge(&mut e, [s * 0.98, -0.68, -0.22], [s * 0.78, 0.08, -0.10], true);
                push_edge(&mut e, [s * 0.78, 0.08, -0.10], [s * 0.12, 0.38, 0.0], false);
                push_edge(&mut e, [s * 0.12, 0.0, 0.0], [s * 0.88, -0.30, -0.15], false);
                push_edge(&mut e, [s * 0.12, 0.16, 0.0], [s * 0.68, 0.18, -0.08], false);
                push_edge(&mut e, [s * 0.12, 0.38, 0.0], [s * 0.12, 0.0, 0.0], false);
            }
        }
        PropKind::BladeStar => {
            let tips = [[0.0, -0.95, 0.0], [0.95, 0.0, 0.0], [0.0, 0.95, 0.0], [-0.95, 0.0, 0.0]];
            let mf = [[0.24, -0.24, 0.20], [0.24, 0.24, 0.20], [-0.24, 0.24, 0.20], [-0.24, -0.24, 0.20]];
            let mb = [[0.24, -0.24, -0.20], [0.24, 0.24, -0.20], [-0.24, 0.24, -0.20], [-0.24, -0.24, -0.20]];
            for i in 0..4 {
                let p = (i + 3) % 4;
                push_edge(&mut e, tips[i], mf[i], true);
                push_edge(&mut e, tips[i], mf[p], true);
                push_edge(&mut e, tips[i], mb[i], false);
                push_edge(&mut e, tips[i], mb[p], false);
            }
        }
        PropKind::MusicNote => {
            push_box(&mut e, -0.68, -0.26, 0.34, 0.68, -0.16, 0.16, true);
            push_box(&mut e, 0.26, 0.68, 0.18, 0.52, -0.16, 0.16, true);
            push_edge(&mut e, [-0.28, 0.34, 0.0], [-0.28, -0.62, 0.0], true);
            push_edge(&mut e, [0.66, 0.18, 0.0], [0.66, -0.78, 0.0], true);
            push_edge(&mut e, [-0.28, -0.62, 0.0], [0.66, -0.78, 0.0], true);
            push_edge(&mut e, [-0.28, -0.46, 0.0], [0.66, -0.62, 0.0], false);
        }
        PropKind::CitySkyline => {
            push_box(&mut e, -0.85, -0.35, -0.20, 0.78, -0.24, 0.24, false);
            push_box(&mut e, -0.24, 0.28, -0.88, 0.78, -0.28, 0.28, true);
            push_box(&mut e, 0.38, 0.86, -0.42, 0.78, -0.22, 0.22, false);
            push_edge(&mut e, [0.02, -0.88, 0.0], [0.02, -1.12, 0.0], true);
        }
        PropKind::CrystalPrism => {
            let top = [0.0, -0.92, 0.0];
            let bot = [0.0, 0.92, 0.0];
            let mid = [[0.72, 0.0, 0.0], [0.0, 0.0, 0.72], [-0.72, 0.0, 0.0], [0.0, 0.0, -0.72]];
            for i in 0..4 {
                let n = (i + 1) % 4;
                push_edge(&mut e, top, mid[i], true);
                push_edge(&mut e, bot, mid[i], false);
                push_edge(&mut e, mid[i], mid[n], true);
            }
        }
        // ── 20 BRAND-NEW 3D MODELS ──────────────────────────────────────────
        PropKind::WatchRolex => {
            // Circular gold bezel + front/back + top/bottom strap + clock hands
            push_ring_xy(&mut e, 0.0, 0.0, 0.16, 0.56, 0.56, 12, true);
            push_ring_xy(&mut e, 0.0, 0.0, -0.16, 0.56, 0.56, 12, false);
            push_box(&mut e, -0.28, 0.28, -1.05, -0.52, -0.12, 0.12, false);
            push_box(&mut e, -0.28, 0.28, 0.52, 1.05, -0.12, 0.12, false);
            // Clock hands
            push_edge(&mut e, [0.0, 0.0, 0.18], [0.0, -0.38, 0.18], true);
            push_edge(&mut e, [0.0, 0.0, 0.18], [0.30, 0.14, 0.18], true);
        }
        PropKind::PrivateJet => {
            // Sleek fuselage + swept delta wings + T-tail
            push_edge(&mut e, [0.0, -0.98, 0.0], [0.14, -0.45, 0.08], true);
            push_edge(&mut e, [0.0, -0.98, 0.0], [-0.14, -0.45, 0.08], true);
            push_edge(&mut e, [0.14, -0.45, 0.08], [0.12, 0.85, 0.0], false);
            push_edge(&mut e, [-0.14, -0.45, 0.08], [-0.12, 0.85, 0.0], false);
            push_edge(&mut e, [0.0, -0.98, 0.0], [0.0, 0.85, -0.16], false);
            // Swept wings
            for s in [-1.0f32, 1.0] {
                push_edge(&mut e, [s * 0.12, -0.18, 0.0], [s * 1.08, 0.34, 0.05], true);
                push_edge(&mut e, [s * 1.08, 0.34, 0.05], [s * 0.12, 0.42, 0.0], true);
                // Tail stabilizers
                push_edge(&mut e, [s * 0.06, 0.62, -0.04], [s * 0.44, 0.88, -0.04], false);
                push_edge(&mut e, [s * 0.44, 0.88, -0.04], [0.0, 0.86, -0.04], false);
            }
            push_edge(&mut e, [0.0, 0.56, -0.06], [0.0, 0.88, -0.46], true);
            push_edge(&mut e, [0.0, 0.88, -0.46], [0.0, 0.86, 0.0], false);
        }
        PropKind::Helicopter => {
            push_box(&mut e, -0.42, 0.42, -0.20, 0.28, -0.28, 0.28, false);
            push_edge(&mut e, [0.42, -0.04, 0.0], [1.10, -0.10, 0.0], false);
            push_edge(&mut e, [1.10, -0.34, 0.0], [1.10, 0.12, 0.0], true);
            // Main rotor mast & blades
            push_edge(&mut e, [0.0, -0.20, 0.0], [0.0, -0.46, 0.0], true);
            push_edge(&mut e, [-1.05, -0.46, 0.0], [1.05, -0.46, 0.0], true);
            push_edge(&mut e, [0.0, -0.46, -1.05], [0.0, -0.46, 1.05], true);
            // Landing skids
            for z in [-0.30f32, 0.30] {
                push_edge(&mut e, [-0.55, 0.52, z], [0.55, 0.52, z], false);
                push_edge(&mut e, [-0.25, 0.28, z], [-0.25, 0.52, z], false);
                push_edge(&mut e, [0.25, 0.28, z], [0.25, 0.52, z], false);
            }
        }
        PropKind::Rocket => {
            push_ring_xz(&mut e, -0.35, 0.30, 0.30, 8, 0.0, false);
            push_ring_xz(&mut e, 0.45, 0.32, 0.32, 8, 0.0, false);
            let nose = [0.0, -1.05, 0.0];
            for i in 0..4 {
                let a = (i as f32 / 4.0) * 2.0 * PI;
                let (sa, ca) = a.sin_cos();
                let top = [ca * 0.30, -0.35, sa * 0.30];
                let bot = [ca * 0.32, 0.45, sa * 0.32];
                let fin = [ca * 0.72, 0.78, sa * 0.72];
                push_edge(&mut e, nose, top, true);
                push_edge(&mut e, top, bot, false);
                push_edge(&mut e, [ca * 0.32, 0.12, sa * 0.32], fin, true);
                push_edge(&mut e, fin, bot, true);
            }
            // Exhaust cone
            push_edge(&mut e, [-0.18, 0.45, 0.0], [0.0, 0.98, 0.0], true);
            push_edge(&mut e, [0.18, 0.45, 0.0], [0.0, 0.98, 0.0], true);
        }
        PropKind::Guitar => {
            // Electric guitar double-cut body + long neck + headstock
            let body: &[(f32, f32)] = &[
                (0.0, 0.10), (0.44, 0.02), (0.58, 0.35), (0.48, 0.82), (0.0, 0.95),
                (-0.48, 0.82), (-0.58, 0.35), (-0.44, 0.02), (0.0, 0.10),
            ];
            push_extruded_poly(&mut e, body, 0.12, true);
            push_box(&mut e, -0.09, 0.09, -0.82, 0.15, -0.06, 0.06, false);
            push_box(&mut e, -0.18, 0.14, -1.05, -0.82, -0.06, 0.06, true);
        }
        PropKind::Microphone => {
            // Studio condenser mic mesh + stand
            push_ring_xz(&mut e, -0.62, 0.32, 0.32, 10, 0.0, true);
            push_ring_xz(&mut e, -0.25, 0.32, 0.32, 10, 0.0, true);
            for i in 0..4 {
                let a = (i as f32 / 4.0) * 2.0 * PI;
                push_edge(&mut e, [a.cos() * 0.32, -0.62, a.sin() * 0.32], [a.cos() * 0.32, -0.25, a.sin() * 0.32], true);
                push_edge(&mut e, [a.cos() * 0.32, -0.62, a.sin() * 0.32], [0.0, -0.85, 0.0], true);
            }
            push_edge(&mut e, [0.0, -0.25, 0.0], [0.0, 0.82, 0.0], false);
            push_ring_xz(&mut e, 0.82, 0.45, 0.45, 8, 0.0, false);
        }
        PropKind::Headphones => {
            // Arching headband + twin earcups
            let mut prev = [-0.72, 0.10, 0.0];
            for i in 1..=10 {
                let ang = PI * (1.0 - i as f32 / 10.0);
                let cur = [ang.cos() * 0.72, 0.10 - ang.sin() * 0.88, 0.0];
                push_edge(&mut e, prev, cur, true);
                prev = cur;
            }
            push_box(&mut e, -0.92, -0.56, 0.05, 0.62, -0.26, 0.26, true);
            push_box(&mut e, 0.56, 0.92, 0.05, 0.62, -0.26, 0.26, true);
        }
        PropKind::Sneaker => {
            // High-top Jordan/sneaker profile extruded in 3D
            let pts: &[(f32, f32)] = &[
                (-0.82, -0.55), (-0.18, -0.55), (0.05, -0.05), (0.78, 0.08),
                (0.95, 0.34), (0.92, 0.56), (-0.88, 0.56), (-0.88, 0.12), (-0.82, -0.55),
            ];
            push_extruded_poly(&mut e, pts, 0.24, true);
            // Midsole stripe
            push_edge(&mut e, [-0.88, 0.38, 0.25], [0.93, 0.38, 0.25], false);
        }
        PropKind::Sunglasses => {
            // Futuristic visor/shades + bridge + temple arms
            push_box(&mut e, -0.92, -0.10, -0.24, 0.26, 0.24, 0.30, true);
            push_box(&mut e, 0.10, 0.92, -0.24, 0.26, 0.24, 0.30, true);
            push_edge(&mut e, [-0.10, -0.12, 0.28], [0.10, -0.12, 0.28], true);
            push_edge(&mut e, [-0.92, -0.14, 0.24], [-0.86, -0.14, -0.78], false);
            push_edge(&mut e, [0.92, -0.14, 0.24], [0.86, -0.14, -0.78], false);
        }
        PropKind::ChampagneBottle => {
            push_ring_xz(&mut e, 0.78, 0.34, 0.34, 8, 0.0, false);
            push_ring_xz(&mut e, -0.05, 0.34, 0.34, 8, 0.0, false);
            push_ring_xz(&mut e, -0.88, 0.13, 0.13, 8, 0.0, true);
            for i in 0..4 {
                let a = (i as f32 / 4.0) * 2.0 * PI;
                let (sa, ca) = a.sin_cos();
                push_edge(&mut e, [ca * 0.34, 0.78, sa * 0.34], [ca * 0.34, -0.05, sa * 0.34], false);
                push_edge(&mut e, [ca * 0.34, -0.05, sa * 0.34], [ca * 0.13, -0.48, sa * 0.13], true);
                push_edge(&mut e, [ca * 0.13, -0.48, sa * 0.13], [ca * 0.13, -0.88, sa * 0.13], true);
            }
        }
        PropKind::Trophy => {
            push_ring_xz(&mut e, -0.68, 0.56, 0.56, 10, 0.0, true);
            push_ring_xz(&mut e, 0.05, 0.24, 0.24, 8, 0.0, true);
            push_box(&mut e, -0.42, 0.42, 0.52, 0.85, -0.32, 0.32, false);
            for i in 0..4 {
                let a = (i as f32 / 4.0) * 2.0 * PI;
                push_edge(&mut e, [a.cos() * 0.56, -0.68, a.sin() * 0.56], [a.cos() * 0.24, 0.05, a.sin() * 0.24], true);
                push_edge(&mut e, [a.cos() * 0.24, 0.05, a.sin() * 0.24], [a.cos() * 0.16, 0.52, a.sin() * 0.16], false);
            }
            for s in [-1.0f32, 1.0] {
                push_edge(&mut e, [s * 0.54, -0.56, 0.0], [s * 0.86, -0.36, 0.0], true);
                push_edge(&mut e, [s * 0.86, -0.36, 0.0], [s * 0.34, -0.05, 0.0], true);
            }
        }
        PropKind::Rose => {
            // Layered spiral rose petals + stem + leaves
            let mut prev = [0.0, -0.45, 0.0];
            for i in 1..=18 {
                let t = i as f32 / 18.0;
                let a = t * 4.0 * PI;
                let r = 0.10 + t * 0.48;
                let cur = [a.cos() * r, -0.45 + (t - 0.5) * 0.28, a.sin() * r];
                push_edge(&mut e, prev, cur, true);
                prev = cur;
            }
            push_edge(&mut e, [0.0, -0.22, 0.0], [0.0, 0.92, 0.0], false);
            push_edge(&mut e, [0.0, 0.28, 0.0], [0.42, 0.06, 0.10], false);
            push_edge(&mut e, [0.0, 0.48, 0.0], [-0.42, 0.26, -0.10], false);
        }
        PropKind::Butterfly => {
            push_edge(&mut e, [0.0, -0.45, 0.0], [0.0, 0.55, 0.0], true);
            for s in [-1.0f32, 1.0] {
                // Upper wing
                push_edge(&mut e, [0.0, -0.18, 0.0], [s * 0.96, -0.78, -0.22], true);
                push_edge(&mut e, [s * 0.96, -0.78, -0.22], [s * 0.86, 0.04, -0.12], true);
                push_edge(&mut e, [s * 0.86, 0.04, -0.12], [0.0, 0.08, 0.0], true);
                // Lower wing
                push_edge(&mut e, [0.0, 0.08, 0.0], [s * 0.74, 0.28, -0.14], false);
                push_edge(&mut e, [s * 0.74, 0.28, -0.14], [s * 0.44, 0.74, -0.12], false);
                push_edge(&mut e, [s * 0.44, 0.74, -0.12], [0.0, 0.35, 0.0], false);
                // Antenna
                push_edge(&mut e, [0.0, -0.45, 0.0], [s * 0.24, -0.82, 0.08], true);
            }
        }
        PropKind::MoonCrescent => {
            let pts: &[(f32, f32)] = &[
                (0.28, -0.88), (-0.34, -0.66), (-0.72, -0.12), (-0.64, 0.50),
                (-0.14, 0.88), (0.42, 0.80), (0.04, 0.54), (-0.18, 0.06),
                (-0.08, -0.44), (0.28, -0.88),
            ];
            push_extruded_poly(&mut e, pts, 0.14, true);
        }
        PropKind::SunBurst => {
            push_ring_xy(&mut e, 0.0, 0.0, 0.0, 0.44, 0.44, 12, true);
            push_ring_xz(&mut e, 0.0, 0.44, 0.44, 10, 0.0, false);
            for i in 0..10 {
                let a = (i as f32 / 10.0) * 2.0 * PI;
                push_edge(&mut e, [a.cos() * 0.56, a.sin() * 0.56, 0.0], [a.cos() * 1.02, a.sin() * 1.02, 0.0], true);
            }
        }
        PropKind::EarthGlobe => {
            push_ring_xz(&mut e, 0.0, 0.80, 0.80, 12, 0.0, true);
            push_ring_xz(&mut e, 0.42, 0.68, 0.68, 10, 0.0, false);
            push_ring_xz(&mut e, -0.42, 0.68, 0.68, 10, 0.0, false);
            push_ring_xy(&mut e, 0.0, 0.0, 0.0, 0.80, 0.80, 12, true);
            push_ring_xz(&mut e, 0.0, 0.80, 0.80, 12, PI * 0.5, false);
        }
        PropKind::Ghost => {
            let pts: &[(f32, f32)] = &[
                (0.0, -0.88), (0.48, -0.68), (0.64, -0.15), (0.62, 0.72),
                (0.32, 0.48), (0.0, 0.78), (-0.32, 0.48), (-0.62, 0.72),
                (-0.64, -0.15), (-0.48, -0.68), (0.0, -0.88),
            ];
            push_extruded_poly(&mut e, pts, 0.22, false);
            // Glowing eyes
            for ex in [-0.22f32, 0.22] {
                push_edge(&mut e, [ex - 0.09, -0.25, 0.26], [ex + 0.09, -0.25, 0.26], true);
                push_edge(&mut e, [ex, -0.34, 0.26], [ex, -0.16, 0.26], true);
            }
        }
        PropKind::AlienHead => {
            let pts: &[(f32, f32)] = &[
                (0.0, -0.92), (0.58, -0.66), (0.72, -0.12), (0.46, 0.48),
                (0.0, 0.90), (-0.46, 0.48), (-0.72, -0.12), (-0.58, -0.66), (0.0, -0.92),
            ];
            push_extruded_poly(&mut e, pts, 0.22, false);
            // Iconic slanted glowing alien eyes
            for s in [-1.0f32, 1.0] {
                push_edge(&mut e, [s * 0.12, 0.06, 0.25], [s * 0.48, -0.24, 0.25], true);
                push_edge(&mut e, [s * 0.48, -0.24, 0.25], [s * 0.44, 0.04, 0.25], true);
                push_edge(&mut e, [s * 0.44, 0.04, 0.25], [s * 0.12, 0.06, 0.25], true);
            }
        }
        PropKind::Sword => {
            // Sleek glowing katana / longsword
            push_edge(&mut e, [0.0, -1.08, 0.0], [0.11, 0.34, 0.06], true);
            push_edge(&mut e, [0.0, -1.08, 0.0], [-0.11, 0.34, 0.06], true);
            push_edge(&mut e, [0.0, -1.08, 0.0], [0.0, 0.34, -0.08], false);
            push_edge(&mut e, [0.0, -1.08, 0.0], [0.0, 0.34, 0.08], true);
            // Crossguard & hilt
            push_box(&mut e, -0.36, 0.36, 0.32, 0.44, -0.10, 0.10, true);
            push_box(&mut e, -0.07, 0.07, 0.44, 0.98, -0.07, 0.07, false);
        }
        PropKind::Hourglass => {
            push_ring_xz(&mut e, -0.82, 0.56, 0.56, 8, 0.0, true);
            push_ring_xz(&mut e, 0.82, 0.56, 0.56, 8, 0.0, true);
            for i in 0..6 {
                let a = (i as f32 / 6.0) * 2.0 * PI;
                let (sa, ca) = a.sin_cos();
                push_edge(&mut e, [ca * 0.52, -0.82, sa * 0.52], [0.0, 0.0, 0.0], true);
                push_edge(&mut e, [0.0, 0.0, 0.0], [ca * 0.52, 0.82, sa * 0.52], false);
                if i % 2 == 0 {
                    push_edge(&mut e, [ca * 0.56, -0.82, sa * 0.56], [ca * 0.56, 0.82, sa * 0.56], false);
                }
            }
        }
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_chanel_bag_and_builds_all_36_3d_props() {
        assert_eq!(
            detect_prop_for_lyric("Bought her a brand new Chanel bag"),
            Some(PropKind::ChanelBag)
        );
        assert_eq!(
            detect_prop_for_lyric("Rolex on my wrist"),
            Some(PropKind::WatchRolex)
        );
        assert_eq!(
            detect_prop_for_lyric("Private jet taking off"),
            Some(PropKind::PrivateJet)
        );
        assert_eq!(
            detect_prop_for_lyric("Alien from 2093"),
            Some(PropKind::AlienHead)
        );
        for kind in PropKind::ALL {
            let edges = build_prop_edges(kind);
            assert!(
                edges.len() >= 10 && edges.len() <= 96,
                "prop {:?} had unexpected edge count {}",
                kind,
                edges.len()
            );
        }
    }
}
