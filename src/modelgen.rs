//! Lyric-driven 3D model generator for Hyper-Analyze.
//!
//! When a lyric names an object the built-in prop library doesn't have ("truck", "dog",
//! "pizza", "mansion", "laptop"...), Hyper-Analyze builds a procedural 3D wireframe for it
//! from a parametric recipe (vehicle, building, animal, food, plant, tech, ...), seeded by
//! the word so every model is a little different, then saves it to
//! `~/.local/share/itmp/models/<word>.json` so it's reused forever.
//!
//! You can also drop any `.obj` file into that folder named after a word (e.g. `goat.obj`):
//! it's converted to a wireframe (longest edges kept, normalized) and used whenever that
//! word is sung.

use crate::props3d::Edge3D;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    f32::consts::PI,
    path::{Path, PathBuf},
};

pub const MAX_MODEL_EDGES: usize = 160;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Recipe {
    Car,
    Truck,
    Bike,
    Train,
    Bus,
    House,
    Mansion,
    Castle,
    Tower,
    Dog,
    Cat,
    Horse,
    BigCat,
    Snake,
    Spider,
    Fish,
    Shark,
    Bee,
    Bat,
    Dragon,
    Tree,
    Palm,
    Cactus,
    Leaf,
    Donut,
    Pizza,
    Burger,
    Cake,
    Fruit,
    Lollipop,
    IceCream,
    Mug,
    Laptop,
    Tv,
    Camera,
    Controller,
    Robot,
    Satellite,
    Hat,
    Hoodie,
    Gift,
    Book,
    Candle,
    Umbrella,
    Balloon,
    Coin,
    Card,
    Lamp,
    Chair,
    Bed,
    Door,
    Mirror,
    Mask,
    Shield,
    Hammer,
    Axe,
    Arrow,
    Drum,
    Piano,
    Comet,
    BlackHole,
    CrystalBall,
    Grill,
    Rainbow,
    Hand,
    Envelope,
}

/// noun -> recipe. Plurals are handled by stripping a trailing "s".
const LEXICON: &[(&str, Recipe)] = &[
    ("truck", Recipe::Truck), ("pickup", Recipe::Truck), ("van", Recipe::Truck), ("jeep", Recipe::Truck), ("suv", Recipe::Truck), ("hummer", Recipe::Truck), ("tank", Recipe::Truck),
    ("taxi", Recipe::Car), ("cab", Recipe::Car), ("limo", Recipe::Car), ("limousine", Recipe::Car), ("sedan", Recipe::Car), ("convertible", Recipe::Car), ("hatchback", Recipe::Car),
    ("bike", Recipe::Bike), ("bicycle", Recipe::Bike), ("motorcycle", Recipe::Bike), ("motorbike", Recipe::Bike), ("dirtbike", Recipe::Bike), ("scooter", Recipe::Bike), ("harley", Recipe::Bike),
    ("train", Recipe::Train), ("subway", Recipe::Train), ("metro", Recipe::Train), ("bus", Recipe::Bus), ("sprinter", Recipe::Bus),
    ("house", Recipe::House), ("crib", Recipe::House), ("trap", Recipe::House), ("cabin", Recipe::House), ("shack", Recipe::House), ("cottage", Recipe::House),
    ("mansion", Recipe::Mansion), ("estate", Recipe::Mansion), ("villa", Recipe::Mansion), ("palace", Recipe::Mansion), ("castle", Recipe::Castle), ("fortress", Recipe::Castle), ("kingdom", Recipe::Castle),
    ("tower", Recipe::Tower), ("building", Recipe::Tower), ("highrise", Recipe::Tower), ("hotel", Recipe::Tower), ("lighthouse", Recipe::Tower),
    ("dog", Recipe::Dog), ("dogs", Recipe::Dog), ("puppy", Recipe::Dog), ("pup", Recipe::Dog), ("wolf", Recipe::Dog), ("wolves", Recipe::Dog), ("hound", Recipe::Dog), ("pitbull", Recipe::Dog), ("fox", Recipe::Dog),
    ("cat", Recipe::Cat), ("kitty", Recipe::Cat), ("kitten", Recipe::Cat), ("mouse", Recipe::Cat), ("rabbit", Recipe::Cat), ("bunny", Recipe::Cat),
    ("horse", Recipe::Horse), ("pony", Recipe::Horse), ("stallion", Recipe::Horse), ("unicorn", Recipe::Horse), ("deer", Recipe::Horse), ("cow", Recipe::Horse), ("bull", Recipe::Horse),
    ("lion", Recipe::BigCat), ("tiger", Recipe::BigCat), ("panther", Recipe::BigCat), ("leopard", Recipe::BigCat), ("jaguar", Recipe::BigCat), ("cheetah", Recipe::BigCat), ("bear", Recipe::BigCat), ("gorilla", Recipe::BigCat), ("ape", Recipe::BigCat), ("monkey", Recipe::BigCat),
    ("snake", Recipe::Snake), ("serpent", Recipe::Snake), ("cobra", Recipe::Snake), ("viper", Recipe::Snake), ("python", Recipe::Snake), ("worm", Recipe::Snake),
    ("spider", Recipe::Spider), ("tarantula", Recipe::Spider), ("scorpion", Recipe::Spider), ("crab", Recipe::Spider), ("octopus", Recipe::Spider),
    ("fish", Recipe::Fish), ("goldfish", Recipe::Fish), ("piranha", Recipe::Fish), ("dolphin", Recipe::Fish), ("whale", Recipe::Fish),
    ("shark", Recipe::Shark), ("sharks", Recipe::Shark),
    ("bee", Recipe::Bee), ("bees", Recipe::Bee), ("wasp", Recipe::Bee), ("mosquito", Recipe::Bee), 
    ("bat", Recipe::Bat), ("bats", Recipe::Bat), ("crow", Recipe::Bat), ("raven", Recipe::Bat), ("vulture", Recipe::Bat),
    ("dragon", Recipe::Dragon), ("dinosaur", Recipe::Dragon), ("trex", Recipe::Dragon), ("godzilla", Recipe::Dragon), ("monster", Recipe::Dragon), 
    ("tree", Recipe::Tree), ("trees", Recipe::Tree), ("forest", Recipe::Tree), ("woods", Recipe::Tree), ("pine", Recipe::Tree), ("oak", Recipe::Tree),
    ("palm", Recipe::Palm), ("palms", Recipe::Palm), ("tropical", Recipe::Palm), ("cactus", Recipe::Cactus), ("cacti", Recipe::Cactus),
    ("leaf", Recipe::Leaf), ("leaves", Recipe::Leaf), ("clover", Recipe::Leaf), ("weed", Recipe::Leaf),
    ("donut", Recipe::Donut), ("doughnut", Recipe::Donut), ("bagel", Recipe::Donut), ("tire", Recipe::Donut), ("tires", Recipe::Donut),
    ("pizza", Recipe::Pizza), ("burger", Recipe::Burger), ("hamburger", Recipe::Burger), ("cheeseburger", Recipe::Burger), ("sandwich", Recipe::Burger),
    ("cake", Recipe::Cake), ("cupcake", Recipe::Cake), ("birthday", Recipe::Cake), 
    ("apple", Recipe::Fruit), ("cherry", Recipe::Fruit), ("cherries", Recipe::Fruit), ("peach", Recipe::Fruit), ("orange", Recipe::Fruit), ("strawberry", Recipe::Fruit), ("lemon", Recipe::Fruit), ("fruit", Recipe::Fruit), ("grape", Recipe::Fruit),
    ("lollipop", Recipe::Lollipop), ("candy", Recipe::Lollipop), ("sweets", Recipe::Lollipop), 
    ("icecream", Recipe::IceCream), ("sundae", Recipe::IceCream), ("gelato", Recipe::IceCream),
    ("mug", Recipe::Mug), ("coffee", Recipe::Mug), ("tea", Recipe::Mug), ("soda", Recipe::Mug), ("sprite", Recipe::Mug), ("styrofoam", Recipe::Mug),
    ("laptop", Recipe::Laptop), ("computer", Recipe::Laptop), ("macbook", Recipe::Laptop), ("pc", Recipe::Laptop),
    ("tv", Recipe::Tv), ("television", Recipe::Tv), ("tiktok", Recipe::Tv), ("youtube", Recipe::Tv), ("instagram", Recipe::Tv),
    ("camera", Recipe::Camera), ("cameras", Recipe::Camera), ("paparazzi", Recipe::Camera), ("photo", Recipe::Camera), ("pics", Recipe::Camera),
    ("controller", Recipe::Controller), ("playstation", Recipe::Controller), ("xbox", Recipe::Controller), ("gaming", Recipe::Controller), ("videogame", Recipe::Controller), ("joystick", Recipe::Controller),
    ("robot", Recipe::Robot), ("robots", Recipe::Robot), ("android", Recipe::Robot), ("cyborg", Recipe::Robot), 
    ("satellite", Recipe::Satellite), ("antenna", Recipe::Satellite), ("wifi", Recipe::Satellite),
    ("hat", Recipe::Hat), ("beanie", Recipe::Hat), ("cowboy", Recipe::Hat),
    ("hoodie", Recipe::Hoodie), ("jacket", Recipe::Hoodie), ("shirt", Recipe::Hoodie), ("jersey", Recipe::Hoodie), ("sweater", Recipe::Hoodie),
    ("gift", Recipe::Gift), ("gifts", Recipe::Gift), ("present", Recipe::Gift), ("presents", Recipe::Gift), ("package", Recipe::Gift), ("christmas", Recipe::Gift),
    ("book", Recipe::Book), ("books", Recipe::Book), ("notebook", Recipe::Book), ("diary", Recipe::Book), ("pages", Recipe::Book), 
    ("candle", Recipe::Candle), ("candles", Recipe::Candle), ("wax", Recipe::Candle),
    ("umbrella", Recipe::Umbrella), ("balloon", Recipe::Balloon), ("balloons", Recipe::Balloon),
    ("coin", Recipe::Coin), ("coins", Recipe::Coin), ("bitcoin", Recipe::Coin), ("crypto", Recipe::Coin), ("penny", Recipe::Coin), 
    ("card", Recipe::Card), ("cards", Recipe::Card), ("credit", Recipe::Card), ("visa", Recipe::Card), ("amex", Recipe::Card), ("ace", Recipe::Card), ("joker", Recipe::Card),
    ("lamp", Recipe::Lamp), ("lightbulb", Recipe::Lamp), ("bulb", Recipe::Lamp), 
    ("chair", Recipe::Chair), ("bed", Recipe::Bed), ("mattress", Recipe::Bed), ("couch", Recipe::Bed), ("sofa", Recipe::Bed),
    ("door", Recipe::Door), ("doors", Recipe::Door), ("gate", Recipe::Door), 
    ("mirror", Recipe::Mirror), ("mirrors", Recipe::Mirror), ("reflection", Recipe::Mirror),
    ("mask", Recipe::Mask), ("masks", Recipe::Mask), ("disguise", Recipe::Mask), 
    ("shield", Recipe::Shield), ("armor", Recipe::Shield), ("bulletproof", Recipe::Shield), ("vest", Recipe::Shield),
    ("hammer", Recipe::Hammer), ("thor", Recipe::Hammer), ("gavel", Recipe::Hammer), ("axe", Recipe::Axe), ("hatchet", Recipe::Axe),
    ("arrow", Recipe::Arrow), ("arrows", Recipe::Arrow), ("cupid", Recipe::Arrow), 
    ("drum", Recipe::Drum), ("drums", Recipe::Drum), ("snare", Recipe::Drum), ("808", Recipe::Drum), ("808s", Recipe::Drum),
    ("piano", Recipe::Piano), ("keyboard", Recipe::Piano), 
    ("comet", Recipe::Comet), ("meteor", Recipe::Comet), ("asteroid", Recipe::Comet), ("shootingstar", Recipe::Comet),
    ("blackhole", Recipe::BlackHole), ("portal", Recipe::BlackHole), ("abyss", Recipe::BlackHole),
    ("crystalball", Recipe::CrystalBall), ("psychic", Recipe::CrystalBall), ("witch", Recipe::CrystalBall),
    ("grill", Recipe::Grill), ("grillz", Recipe::Grill), ("teeth", Recipe::Grill), ("fangs", Recipe::Grill),
    ("rainbow", Recipe::Rainbow), ("rainbows", Recipe::Rainbow),
    ("hand", Recipe::Hand), ("hands", Recipe::Hand), ("fist", Recipe::Hand), 
    ("letter", Recipe::Envelope), ("letters", Recipe::Envelope), ("mail", Recipe::Envelope), ("envelope", Recipe::Envelope), ("email", Recipe::Envelope),
];

#[derive(Serialize, Deserialize)]
struct SavedModel {
    name: String,
    source: String,
    edges: Vec<[f32; 7]>,
}

pub fn models_dir() -> PathBuf {
    crate::cache::audio_dir().join("models")
}

fn norm(tok: &str) -> String {
    tok.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

fn lookup(tok: &str) -> Option<(&'static str, Recipe)> {
    let t = norm(tok);
    let find = |w: &str| LEXICON.iter().find(|(k, _)| *k == w).map(|&(k, r)| (k, r));
    find(&t).or_else(|| t.strip_suffix('s').filter(|s| s.len() >= 3).and_then(find))
        .or_else(|| t.strip_suffix("es").filter(|s| s.len() >= 3).and_then(find))
}

/// Finds a word in the line that a model can be made for: a user `.obj` first, then the
/// generator's lexicon. Returns (model name, word index).
pub fn find_in_line(words: &[crate::lyrics::LrcWord], user_objs: &HashSet<String>) -> Option<(String, usize)> {
    for (i, w) in words.iter().enumerate() {
        let t = norm(&w.text);
        if t.len() >= 2 && (user_objs.contains(&t) || t.strip_suffix('s').is_some_and(|s| user_objs.contains(s))) {
            let name = if user_objs.contains(&t) { t } else { t.trim_end_matches('s').to_string() };
            return Some((name, i));
        }
    }
    words.iter().enumerate().find_map(|(i, w)| lookup(&w.text).map(|(k, _)| (k.to_string(), i)))
}

/// Names of `.obj` files the user dropped into the models folder.
pub fn user_objs() -> HashSet<String> {
    std::fs::read_dir(models_dir())
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let p = e.path();
                    if p.extension()?.to_str()? == "obj" { Some(norm(p.file_stem()?.to_str()?)) } else { None }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Makes sure `<models>/<name>.json` exists (import a user .obj or generate from a recipe).
/// Returns true if a usable model is on disk.
pub fn ensure_model(name: &str) -> Result<bool, String> {
    let dir = models_dir();
    let json = dir.join(format!("{name}.json"));
    let obj = dir.join(format!("{name}.obj"));
    let obj_newer = obj.exists()
        && json
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .zip(obj.metadata().and_then(|m| m.modified()).ok())
            .is_none_or(|(j, o)| o > j);
    if json.exists() && !obj_newer {
        return Ok(true);
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let (edges, source) = if obj.exists() {
        (import_obj(&obj)?, format!("imported from {name}.obj"))
    } else if let Some((_, r)) = lookup(name) {
        (generate(r, seed_of(name)), format!("generated ({r:?} recipe)"))
    } else {
        return Ok(false);
    };
    let saved = SavedModel {
        name: name.to_string(),
        source,
        edges: edges
            .iter()
            .map(|e| [e.a[0], e.a[1], e.a[2], e.b[0], e.b[1], e.b[2], if e.highlight { 1.0 } else { 0.0 }])
            .collect(),
    };
    std::fs::write(&json, serde_json::to_string(&saved).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(true)
}

pub fn load_edges(name: &str) -> Option<Vec<Edge3D>> {
    let raw = std::fs::read_to_string(models_dir().join(format!("{name}.json"))).ok()?;
    let m: SavedModel = serde_json::from_str(&raw).ok()?;
    Some(
        m.edges
            .into_iter()
            .map(|e| Edge3D { a: [e[0], e[1], e[2]], b: [e[3], e[4], e[5]], highlight: e[6] > 0.5 })
            .collect(),
    )
}

pub fn pretty_name(name: &str) -> String {
    let mut c = name.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

fn seed_of(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

// ── OBJ import ─────────────────────────────────────────────────────────────

fn import_obj(path: &Path) -> Result<Vec<Edge3D>, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let mut edges: HashSet<(usize, usize)> = HashSet::new();
    for line in raw.lines() {
        let mut it = line.split_whitespace();
        match it.next() {
            Some("v") => {
                let v: Vec<f32> = it.take(3).filter_map(|x| x.parse().ok()).collect();
                if v.len() == 3 {
                    verts.push([v[0], -v[1], v[2]]);
                }
            }
            Some("f") | Some("l") => {
                let idx: Vec<usize> = it
                    .filter_map(|t| t.split('/').next()?.parse::<i64>().ok())
                    .filter_map(|i| {
                        if i > 0 {
                            Some(i as usize - 1)
                        } else if i < 0 {
                            verts.len().checked_sub((-i) as usize)
                        } else {
                            None
                        }
                    })
                    .collect();
                for k in 0..idx.len() {
                    let (a, b) = (idx[k], idx[(k + 1) % idx.len()]);
                    if a != b && a < verts.len() && b < verts.len() {
                        edges.insert((a.min(b), a.max(b)));
                    }
                }
            }
            _ => {}
        }
    }
    if edges.is_empty() {
        return Err("the .obj has no faces or lines".into());
    }
    let mut list: Vec<Edge3D> = edges
        .into_iter()
        .map(|(a, b)| Edge3D { a: verts[a], b: verts[b], highlight: false })
        .collect();
    // Keep the most visible (longest) edges so dense meshes still read as a silhouette
    let len = |e: &Edge3D| ((e.a[0] - e.b[0]).powi(2) + (e.a[1] - e.b[1]).powi(2) + (e.a[2] - e.b[2]).powi(2)).sqrt();
    list.sort_by(|x, y| len(y).partial_cmp(&len(x)).unwrap_or(std::cmp::Ordering::Equal));
    list.truncate(MAX_MODEL_EDGES);
    for e in list.iter_mut().take(MAX_MODEL_EDGES / 4) {
        e.highlight = true;
    }
    Ok(normalize(list))
}

fn normalize(mut e: Vec<Edge3D>) -> Vec<Edge3D> {
    if e.is_empty() {
        return e;
    }
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for ed in &e {
        for p in [ed.a, ed.b] {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
    }
    let c = [(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5, (lo[2] + hi[2]) * 0.5];
    let r = (0..3).map(|k| (hi[k] - lo[k]) * 0.5).fold(1e-4f32, f32::max);
    for ed in &mut e {
        for p in [&mut ed.a, &mut ed.b] {
            for k in 0..3 {
                p[k] = (p[k] - c[k]) / r;
            }
        }
    }
    e.truncate(MAX_MODEL_EDGES);
    e
}

// ── Procedural recipes ─────────────────────────────────────────────────────

struct Kit {
    e: Vec<Edge3D>,
    rng: u64,
}

impl Kit {
    fn r(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng & 0xFFFF) as f32 / 65535.0
    }
    /// value in [a, b] (word-seeded variation)
    fn v(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.r()
    }
    fn line(&mut self, a: [f32; 3], b: [f32; 3], hi: bool) {
        self.e.push(Edge3D { a, b, highlight: hi });
    }
    fn bx(&mut self, c: [f32; 3], h: [f32; 3], hi: bool) {
        let p = |sx: f32, sy: f32, sz: f32| [c[0] + sx * h[0], c[1] + sy * h[1], c[2] + sz * h[2]];
        let pts = [p(-1., -1., -1.), p(1., -1., -1.), p(1., 1., -1.), p(-1., 1., -1.), p(-1., -1., 1.), p(1., -1., 1.), p(1., 1., 1.), p(-1., 1., 1.)];
        for (i, j) in [(0, 1), (1, 2), (2, 3), (3, 0), (4, 5), (5, 6), (6, 7), (7, 4), (0, 4), (1, 5), (2, 6), (3, 7)] {
            self.line(pts[i], pts[j], hi);
        }
    }
    /// ring in the plane spanned by axes (u, v) around c
    fn ring(&mut self, c: [f32; 3], r: f32, segs: usize, plane: u8, hi: bool) {
        let mut prev = None;
        for i in 0..=segs {
            let a = i as f32 / segs as f32 * 2.0 * PI;
            let (s, co) = a.sin_cos();
            let p = match plane {
                0 => [c[0] + co * r, c[1] + s * r, c[2]],
                1 => [c[0] + co * r, c[1], c[2] + s * r],
                _ => [c[0], c[1] + co * r, c[2] + s * r],
            };
            if let Some(q) = prev {
                self.line(q, p, hi);
            }
            prev = Some(p);
        }
    }
    /// vertical cylinder (y axis), y0 top .. y1 bottom
    fn cyl(&mut self, c: [f32; 2], r: f32, y0: f32, y1: f32, segs: usize, struts: usize, hi: bool) {
        self.ring([c[0], y0, c[1]], r, segs, 1, hi);
        self.ring([c[0], y1, c[1]], r, segs, 1, false);
        for i in 0..struts {
            let a = i as f32 / struts as f32 * 2.0 * PI;
            let (s, co) = a.sin_cos();
            self.line([c[0] + co * r, y0, c[1] + s * r], [c[0] + co * r, y1, c[1] + s * r], false);
        }
    }
    fn sphere(&mut self, c: [f32; 3], r: f32, hi: bool) {
        self.ring(c, r, 12, 1, hi);
        self.ring(c, r, 12, 0, false);
        self.ring(c, r, 12, 2, false);
    }
    fn cone(&mut self, base: [f32; 3], r: f32, apex: [f32; 3], segs: usize, hi: bool) {
        self.ring(base, r, segs, 1, false);
        for i in 0..segs.min(6) {
            let a = i as f32 / segs.min(6) as f32 * 2.0 * PI;
            self.line([base[0] + a.cos() * r, base[1], base[2] + a.sin() * r], apex, hi);
        }
    }
    fn wheel(&mut self, c: [f32; 3], r: f32) {
        self.ring(c, r, 10, 0, true);
        for i in 0..3 {
            let a = i as f32 / 3.0 * PI;
            self.line([c[0] + a.cos() * r, c[1] + a.sin() * r, c[2]], [c[0] - a.cos() * r, c[1] - a.sin() * r, c[2]], false);
        }
    }
    fn poly(&mut self, pts: &[(f32, f32)], z: f32, hi: bool) {
        for w in pts.windows(2) {
            self.line([w[0].0, w[0].1, z], [w[1].0, w[1].1, z], hi);
            self.line([w[0].0, w[0].1, -z], [w[1].0, w[1].1, -z], false);
        }
        let step = (pts.len() / 5).max(1);
        for (i, &(x, y)) in pts.iter().enumerate() {
            if i % step == 0 {
                self.line([x, y, -z], [x, y, z], false);
            }
        }
    }
    fn quadruped(&mut self, len: f32, leg: f32, neck: f32, head: f32, tail: f32, ears: bool) {
        // y is DOWN in model space: body sits above, legs go +y
        let body_y = -0.1;
        self.bx([0.0, body_y, 0.0], [len, 0.2, 0.22], true);
        for (x, z) in [(-len * 0.8, -0.18), (-len * 0.8, 0.18), (len * 0.8, -0.18), (len * 0.8, 0.18)] {
            self.line([x, body_y + 0.2, z], [x, body_y + 0.2 + leg, z], false);
        }
        let nx = len + 0.05;
        let hy = body_y - neck;
        self.line([len, body_y - 0.15, 0.0], [nx + 0.1, hy, 0.0], true);
        self.bx([nx + 0.25, hy, 0.0], [head, head * 0.7, head * 0.7], true);
        if ears {
            for z in [-head * 0.5, head * 0.5] {
                self.line([nx + 0.15, hy - head * 0.7, z], [nx + 0.2, hy - head * 1.6, z], true);
            }
        }
        self.line([-len, body_y - 0.1, 0.0], [-len - tail, body_y - 0.1 - tail * 0.6, 0.0], false);
    }
}

fn generate(r: Recipe, seed: u64) -> Vec<Edge3D> {
    let mut k = Kit { e: Vec::with_capacity(96), rng: seed | 1 };
    match r {
        Recipe::Car => {
            let l = k.v(0.9, 1.1);
            k.bx([0.0, 0.1, 0.0], [l, 0.18, 0.42], false);
            let cab = k.v(0.35, 0.55);
            k.bx([-0.1, -0.22, 0.0], [cab, 0.14, 0.38], true);
            for x in [-l * 0.62, l * 0.62] {
                for z in [-0.44f32, 0.44] {
                    k.wheel([x, 0.3, z], 0.2);
                }
            }
        }
        Recipe::Truck => {
            k.bx([0.35, 0.0, 0.0], [0.65, 0.28, 0.45], false);
            k.bx([-0.62, -0.08, 0.0], [0.32, 0.36, 0.45], true);
            k.line([-0.94, -0.3, 0.46], [-0.94, 0.1, 0.46], true);
            for x in [-0.6f32, 0.25, 0.75] {
                for z in [-0.47f32, 0.47] {
                    k.wheel([x, 0.32, z], 0.21);
                }
            }
        }
        Recipe::Bike => {
            k.wheel([-0.6, 0.35, 0.0], 0.36);
            k.wheel([0.6, 0.35, 0.0], 0.36);
            k.line([-0.6, 0.35, 0.0], [-0.1, -0.15, 0.0], true);
            k.line([-0.1, -0.15, 0.0], [0.45, -0.2, 0.0], true);
            k.line([0.45, -0.2, 0.0], [0.6, 0.35, 0.0], true);
            k.line([-0.6, 0.35, 0.0], [0.1, 0.3, 0.0], false);
            k.line([0.1, 0.3, 0.0], [-0.1, -0.15, 0.0], false);
            k.line([0.45, -0.2, 0.0], [0.38, -0.45, 0.0], true);
            k.line([0.25, -0.45, 0.0], [0.5, -0.45, 0.0], true);
            k.line([-0.25, -0.2, 0.0], [0.05, -0.2, 0.0], false);
        }
        Recipe::Train => {
            for (i, x) in [-0.62f32, 0.0, 0.62].iter().enumerate() {
                k.bx([*x, 0.0, 0.0], [0.28, 0.3, 0.3], i == 0);
                k.wheel([*x - 0.15, 0.34, 0.31], 0.1);
                k.wheel([*x + 0.15, 0.34, 0.31], 0.1);
            }
            k.line([-0.98, 0.44, 0.0], [0.98, 0.44, 0.0], false);
        }
        Recipe::Bus => {
            k.bx([0.0, -0.05, 0.0], [1.0, 0.38, 0.4], false);
            for i in 0..5 {
                let x = -0.75 + i as f32 * 0.36;
                k.bx([x, -0.2, 0.41], [0.13, 0.1, 0.01], true);
            }
            for x in [-0.65f32, 0.65] {
                k.wheel([x, 0.36, 0.42], 0.17);
            }
        }
        Recipe::House | Recipe::Mansion => {
            let wide = if r == Recipe::Mansion { 1.0 } else { k.v(0.55, 0.7) };
            k.bx([0.0, 0.3, 0.0], [wide, 0.45, 0.5], false);
            for z in [-0.5f32, 0.5] {
                k.line([-wide, -0.15, z], [0.0, -0.75, z], true);
                k.line([0.0, -0.75, z], [wide, -0.15, z], true);
            }
            k.line([0.0, -0.75, -0.5], [0.0, -0.75, 0.5], true);
            k.bx([0.0, 0.55, 0.51], [0.12, 0.2, 0.01], true);
            let cols = if r == Recipe::Mansion { 3 } else { 1 };
            for i in 0..cols {
                let x = -wide * 0.6 + i as f32 * (wide * 1.2 / (cols.max(2) - 1) as f32);
                k.bx([x, 0.1, 0.51], [0.1, 0.08, 0.01], false);
            }
            if r == Recipe::Mansion {
                for x in [-0.8f32, -0.3, 0.3, 0.8] {
                    k.line([x, 0.75, 0.62], [x, -0.12, 0.62], false);
                }
            }
        }
        Recipe::Castle => {
            k.bx([0.0, 0.35, 0.0], [0.6, 0.4, 0.3], false);
            for x in [-0.8f32, 0.8] {
                k.cyl([x, 0.0], 0.2, -0.6, 0.75, 8, 4, true);
                k.cone([x, -0.6, 0.0], 0.22, [x, -0.95, 0.0], 8, true);
            }
            for i in 0..6 {
                let x = -0.5 + i as f32 * 0.2;
                k.bx([x, -0.1, 0.0], [0.05, 0.05, 0.3], false);
            }
        }
        Recipe::Tower => {
            let h = k.v(0.9, 1.0);
            k.bx([0.0, 0.0, 0.0], [0.32, h, 0.32], false);
            for i in 0..6 {
                let y = -h + 0.2 + i as f32 * 0.3;
                k.line([-0.33, y, 0.33], [0.33, y, 0.33], i % 2 == 0);
            }
            k.line([0.0, -h, 0.0], [0.0, -h - 0.25, 0.0], true);
        }
        Recipe::Dog => {
            let len = k.v(0.5, 0.65);
            k.quadruped(len, 0.5, 0.25, 0.2, 0.35, true);
        }
        Recipe::Cat => {
            k.quadruped(0.45, 0.35, 0.15, 0.17, 0.55, true);
        }
        Recipe::Horse => {
            k.quadruped(0.6, 0.75, 0.55, 0.2, 0.3, false);
        }
        Recipe::BigCat => {
            k.quadruped(0.62, 0.45, 0.2, 0.28, 0.5, true);
            k.ring([0.92, -0.35, 0.0], 0.3, 10, 2, true);
        }
        Recipe::Snake => {
            let mut prev = [0.9, 0.6, 0.0];
            for i in 1..=28 {
                let t = i as f32 / 28.0;
                let a = t * 3.2 * PI;
                let r = 0.9 * (1.0 - t * 0.55);
                let p = [a.cos() * r, 0.6 - t * 1.3, a.sin() * r * 0.6];
                k.line(prev, p, i % 3 == 0);
                prev = p;
            }
            k.bx([prev[0], prev[1] - 0.08, prev[2]], [0.14, 0.08, 0.1], true);
            k.line([prev[0] + 0.14, prev[1] - 0.08, prev[2]], [prev[0] + 0.32, prev[1] - 0.05, prev[2]], true);
        }
        Recipe::Spider => {
            k.sphere([0.0, 0.0, 0.0], 0.32, true);
            k.sphere([0.48, 0.05, 0.0], 0.18, false);
            for i in 0..4 {
                let z = -0.3 + i as f32 * 0.2;
                for s in [-1.0f32, 1.0] {
                    let knee = [(i as f32 - 1.5) * 0.25, -0.45, s * (0.55 + z.abs())];
                    k.line([0.0, 0.0, s * 0.25], knee, true);
                    k.line(knee, [(i as f32 - 1.5) * 0.4, 0.6, s * 0.95], false);
                }
            }
        }
        Recipe::Fish | Recipe::Shark => {
            let pts: Vec<(f32, f32)> = (0..=16)
                .map(|i| {
                    let a = i as f32 / 16.0 * 2.0 * PI;
                    (a.cos() * 0.75, a.sin() * if r == Recipe::Shark { 0.22 } else { 0.38 })
                })
                .collect();
            k.poly(&pts, 0.12, true);
            k.line([-0.72, 0.0, 0.0], [-1.0, -0.4, 0.0], true);
            k.line([-1.0, -0.4, 0.0], [-1.0, 0.4, 0.0], true);
            k.line([-1.0, 0.4, 0.0], [-0.72, 0.0, 0.0], true);
            if r == Recipe::Shark {
                k.line([-0.1, -0.2, 0.0], [0.1, -0.7, 0.0], true);
                k.line([0.1, -0.7, 0.0], [0.3, -0.2, 0.0], true);
            }
            k.ring([0.45, -0.08, 0.13], 0.05, 6, 0, true);
        }
        Recipe::Bee => {
            for (i, x) in [-0.35f32, 0.0, 0.35].iter().enumerate() {
                k.ring([*x, 0.0, 0.0], 0.3 - (i as f32 - 1.0).abs() * 0.06, 10, 2, i == 1);
            }
            k.line([-0.55, 0.0, 0.0], [0.55, 0.0, 0.0], false);
            for z in [-1.0f32, 1.0] {
                k.ring([0.0, -0.45, z * 0.32], 0.28, 10, 0, true);
            }
            k.line([0.55, 0.0, 0.0], [0.75, -0.25, 0.1], false);
        }
        Recipe::Bat => {
            for s in [-1.0f32, 1.0] {
                let pts = [(0.1 * s, 0.0), (0.5 * s, -0.4), (1.0 * s, -0.2), (0.8 * s, 0.1), (0.6 * s, 0.0), (0.4 * s, 0.2), (0.1 * s, 0.1)];
                for w in pts.windows(2) {
                    k.line([w[0].0, w[0].1, 0.0], [w[1].0, w[1].1, 0.0], true);
                }
            }
            k.sphere([0.0, 0.0, 0.0], 0.14, false);
        }
        Recipe::Dragon => {
            k.quadruped(0.6, 0.4, 0.45, 0.22, 0.6, true);
            for z in [-0.25f32, 0.25] {
                k.line([0.0, -0.25, z], [-0.3, -0.95, z * 3.0], true);
                k.line([-0.3, -0.95, z * 3.0], [-0.6, -0.3, z], true);
            }
        }
        Recipe::Tree => {
            k.cyl([0.0, 0.0], 0.1, 0.2, 0.95, 6, 3, false);
            let tiers = 3;
            for i in 0..tiers {
                let y = 0.25 - i as f32 * 0.38;
                let rr = 0.75 - i as f32 * 0.2;
                k.cone([0.0, y, 0.0], rr, [0.0, y - 0.55, 0.0], 10, true);
            }
        }
        Recipe::Palm => {
            let mut prev = [0.0, 0.95, 0.0];
            for i in 1..=6 {
                let t = i as f32 / 6.0;
                let p = [t * t * 0.3, 0.95 - t * 1.5, 0.0];
                k.line(prev, p, false);
                prev = p;
            }
            for i in 0..6 {
                let a = i as f32 / 6.0 * 2.0 * PI;
                let tip = [prev[0] + a.cos() * 0.85, prev[1] + 0.35, a.sin() * 0.85];
                let mid = [prev[0] + a.cos() * 0.45, prev[1] - 0.1, a.sin() * 0.45];
                k.line(prev, mid, true);
                k.line(mid, tip, true);
            }
        }
        Recipe::Cactus => {
            k.cyl([0.0, 0.0], 0.2, -0.9, 0.9, 8, 4, true);
            for s in [-1.0f32, 1.0] {
                k.line([s * 0.2, 0.1, 0.0], [s * 0.55, 0.1, 0.0], false);
                k.line([s * 0.55, 0.1, 0.0], [s * 0.55, -0.45, 0.0], true);
            }
        }
        Recipe::Leaf => {
            let pts: Vec<(f32, f32)> = (0..=14)
                .map(|i| {
                    let t = i as f32 / 14.0 * 2.0 * PI;
                    (t.sin() * 0.5 * (1.0 - t.cos() * 0.0), -t.cos() * 0.9)
                })
                .collect();
            k.poly(&pts, 0.05, true);
            k.line([0.0, -0.9, 0.06], [0.0, 1.0, 0.06], true);
            for i in 1..5 {
                let y = -0.6 + i as f32 * 0.3;
                k.line([0.0, y, 0.06], [0.35, y - 0.2, 0.06], false);
                k.line([0.0, y, 0.06], [-0.35, y - 0.2, 0.06], false);
            }
        }
        Recipe::Donut => {
            for y in [-0.15f32, 0.0, 0.15] {
                let rr = if y == 0.0 { 0.95 } else { 0.85 };
                k.ring([0.0, y, 0.0], rr, 16, 1, y == 0.0);
                k.ring([0.0, y, 0.0], 0.4 + y.abs(), 12, 1, false);
            }
            for i in 0..8 {
                let a = i as f32 / 8.0 * 2.0 * PI;
                let c = [a.cos() * 0.67, 0.0, a.sin() * 0.67];
                k.line([c[0] * 0.6, 0.0, c[2] * 0.6], [c[0] * 1.42, 0.0, c[2] * 1.42], false);
            }
        }
        Recipe::Pizza => {
            k.poly(&[(-0.8, -0.7), (0.8, -0.7), (0.0, 0.95), (-0.8, -0.7)], 0.06, true);
            k.line([-0.85, -0.82, 0.06], [0.85, -0.82, 0.06], true);
            for (x, y) in [(-0.3f32, -0.35f32), (0.25, -0.3), (0.0, 0.2)] {
                k.ring([x, y, 0.07], 0.12, 8, 0, false);
            }
        }
        Recipe::Burger => {
            k.cyl([0.0, 0.0], 0.85, -0.2, -0.05, 14, 0, false);
            k.ring([0.0, -0.55, 0.0], 0.55, 12, 1, true);
            k.ring([0.0, -0.75, 0.0], 0.25, 10, 1, true);
            for i in 0..6 {
                let a = i as f32 / 6.0 * 2.0 * PI;
                k.line([a.cos() * 0.85, -0.2, a.sin() * 0.85], [a.cos() * 0.25, -0.75, a.sin() * 0.25], false);
            }
            k.cyl([0.0, 0.0], 0.88, 0.02, 0.12, 14, 0, true);
            k.cyl([0.0, 0.0], 0.85, 0.2, 0.45, 14, 6, false);
        }
        Recipe::Cake => {
            k.cyl([0.0, 0.0], 0.85, 0.15, 0.7, 14, 6, false);
            k.cyl([0.0, 0.0], 0.55, -0.35, 0.15, 12, 4, true);
            for i in 0..3 {
                let x = -0.25 + i as f32 * 0.25;
                k.line([x, -0.35, 0.0], [x, -0.7, 0.0], true);
                k.line([x, -0.7, 0.0], [x + 0.03, -0.85, 0.0], true);
            }
        }
        Recipe::Fruit => {
            k.sphere([0.0, 0.1, 0.0], 0.7, true);
            k.line([0.0, -0.6, 0.0], [0.1, -0.95, 0.0], true);
            k.poly(&[(0.1, -0.85), (0.5, -0.95), (0.6, -0.7), (0.1, -0.85)], 0.03, false);
        }
        Recipe::Lollipop => {
            let mut prev = [0.0, -0.45, 0.05];
            for i in 1..=24 {
                let t = i as f32 / 24.0;
                let a = t * 4.0 * PI;
                let p = [a.cos() * t * 0.5, -0.45 + a.sin() * t * 0.5, 0.05];
                k.line(prev, p, true);
                prev = p;
            }
            k.ring([0.0, -0.45, -0.05], 0.5, 14, 0, false);
            k.line([0.0, 0.05, 0.0], [0.0, 1.0, 0.0], false);
        }
        Recipe::IceCream => {
            k.cone([0.0, -0.2, 0.0], 0.42, [0.0, 0.95, 0.0], 10, true);
            k.sphere([0.0, -0.45, 0.0], 0.42, false);
            k.sphere([0.05, -0.85, 0.0], 0.22, true);
        }
        Recipe::Mug => {
            k.cyl([0.0, 0.0], 0.5, -0.65, 0.7, 12, 6, false);
            k.ring([0.75, 0.0, 0.0], 0.28, 10, 0, true);
            for x in [-0.15f32, 0.15] {
                let mut prev = [x, -0.7, 0.0];
                for i in 1..=4 {
                    let p = [x + (i as f32 * 1.6).sin() * 0.08, -0.7 - i as f32 * 0.07, 0.0];
                    k.line(prev, p, true);
                    prev = p;
                }
            }
        }
        Recipe::Laptop => {
            k.bx([0.0, 0.5, 0.15], [0.9, 0.04, 0.5], false);
            k.bx([0.0, -0.05, -0.38], [0.9, 0.55, 0.03], true);
            k.bx([0.0, -0.05, -0.34], [0.78, 0.45, 0.005], false);
            for i in 0..3 {
                let z = 0.0 + i as f32 * 0.14;
                k.line([-0.7, 0.45, z], [0.7, 0.45, z], false);
            }
        }
        Recipe::Tv => {
            k.bx([0.0, -0.1, 0.0], [0.95, 0.6, 0.08], false);
            k.bx([0.0, -0.1, 0.09], [0.82, 0.5, 0.005], true);
            k.line([0.0, 0.5, 0.0], [-0.3, 0.8, 0.0], false);
            k.line([0.0, 0.5, 0.0], [0.3, 0.8, 0.0], false);
            k.poly(&[(-0.15, -0.3), (0.2, -0.1), (-0.15, 0.1), (-0.15, -0.3)], 0.1, true);
        }
        Recipe::Camera => {
            k.bx([0.0, 0.1, 0.0], [0.8, 0.45, 0.3], false);
            k.cyl([0.0, 0.1], 0.0, 0.0, 0.0, 4, 0, false);
            for rr in [0.36f32, 0.24] {
                k.ring([0.0, 0.1, 0.32], rr, 14, 0, true);
            }
            k.bx([0.5, -0.42, 0.0], [0.18, 0.08, 0.2], true);
        }
        Recipe::Controller => {
            let pts = [(-0.95, 0.0), (-0.7, -0.4), (0.7, -0.4), (0.95, 0.0), (0.8, 0.55), (0.45, 0.4), (-0.45, 0.4), (-0.8, 0.55), (-0.95, 0.0)];
            k.poly(&pts, 0.15, false);
            k.line([-0.55, -0.1, 0.16], [-0.25, -0.1, 0.16], true);
            k.line([-0.4, -0.25, 0.16], [-0.4, 0.05, 0.16], true);
            for (x, y) in [(0.45f32, -0.22f32), (0.6, -0.08), (0.3, -0.08), (0.45, 0.06)] {
                k.ring([x, y, 0.16], 0.06, 6, 0, true);
            }
        }
        Recipe::Robot => {
            k.bx([0.0, 0.1, 0.0], [0.4, 0.42, 0.25], false);
            k.bx([0.0, -0.55, 0.0], [0.26, 0.2, 0.22], true);
            for x in [-0.1f32, 0.1] {
                k.ring([x, -0.58, 0.23], 0.05, 6, 0, true);
            }
            k.line([0.0, -0.75, 0.0], [0.0, -0.95, 0.0], true);
            for s in [-1.0f32, 1.0] {
                k.line([s * 0.4, -0.2, 0.0], [s * 0.75, 0.3, 0.0], false);
                k.line([s * 0.18, 0.52, 0.0], [s * 0.2, 0.98, 0.0], false);
            }
        }
        Recipe::Satellite => {
            k.bx([0.0, 0.0, 0.0], [0.2, 0.2, 0.2], true);
            for s in [-1.0f32, 1.0] {
                k.bx([s * 0.7, 0.0, 0.0], [0.4, 0.03, 0.25], false);
                k.line([s * 0.2, 0.0, 0.0], [s * 0.3, 0.0, 0.0], false);
            }
            k.cone([0.0, -0.25, 0.0], 0.28, [0.0, -0.55, 0.0], 8, true);
        }
        Recipe::Hat => {
            k.ring([0.0, 0.3, 0.0], 0.95, 16, 1, true);
            k.cyl([0.0, 0.0], 0.5, -0.4, 0.3, 12, 6, false);
            k.ring([0.0, 0.15, 0.0], 0.52, 12, 1, true);
        }
        Recipe::Hoodie => {
            let pts = [(-0.35, -0.75), (-0.9, -0.45), (-1.0, 0.25), (-0.7, 0.3), (-0.6, -0.05), (-0.55, 0.9), (0.55, 0.9), (0.6, -0.05), (0.7, 0.3), (1.0, 0.25), (0.9, -0.45), (0.35, -0.75), (-0.35, -0.75)];
            k.poly(&pts, 0.15, true);
            k.ring([0.0, -0.75, 0.16], 0.3, 10, 0, false);
            k.bx([0.0, 0.45, 0.16], [0.3, 0.15, 0.01], false);
        }
        Recipe::Gift => {
            k.bx([0.0, 0.2, 0.0], [0.7, 0.6, 0.7], false);
            k.bx([0.0, -0.45, 0.0], [0.78, 0.1, 0.78], false);
            k.line([0.0, -0.55, 0.79], [0.0, 0.8, 0.79], true);
            k.line([-0.79, -0.55, 0.0], [-0.79, 0.8, 0.0], true);
            for s in [-1.0f32, 1.0] {
                k.ring([s * 0.2, -0.7, 0.0], 0.18, 8, 0, true);
            }
        }
        Recipe::Book => {
            k.bx([0.0, 0.0, 0.0], [0.65, 0.85, 0.15], false);
            k.line([-0.62, -0.82, 0.16], [-0.62, 0.82, 0.16], true);
            for i in 0..4 {
                let y = -0.4 + i as f32 * 0.15;
                k.line([-0.3, y, 0.16], [0.4, y, 0.16], i == 0);
            }
        }
        Recipe::Candle => {
            k.cyl([0.0, 0.0], 0.28, -0.3, 0.95, 10, 4, false);
            let pts = [(0.0, -0.95), (0.13, -0.6), (0.0, -0.38), (-0.13, -0.6), (0.0, -0.95)];
            k.poly(&pts, 0.04, true);
        }
        Recipe::Umbrella => {
            k.cone([0.0, -0.2, 0.0], 0.95, [0.0, -0.75, 0.0], 10, true);
            let mut prev = [0.0, -0.75, 0.0];
            for p in [[0.0, 0.8, 0.0], [0.15, 0.95, 0.0], [0.3, 0.85, 0.0]] {
                k.line(prev, p, false);
                prev = p;
            }
        }
        Recipe::Balloon => {
            k.sphere([0.0, -0.3, 0.0], 0.6, true);
            let mut prev = [0.0, 0.3, 0.0];
            for i in 1..=6 {
                let p = [(i as f32 * 1.4).sin() * 0.08, 0.3 + i as f32 * 0.11, 0.0];
                k.line(prev, p, false);
                prev = p;
            }
        }
        Recipe::Coin => {
            k.ring([0.0, 0.0, 0.08], 0.9, 18, 0, true);
            k.ring([0.0, 0.0, -0.08], 0.9, 18, 0, false);
            k.ring([0.0, 0.0, 0.09], 0.65, 14, 0, false);
            for i in 0..6 {
                let a = i as f32 / 6.0 * 2.0 * PI;
                k.line([a.cos() * 0.9, a.sin() * 0.9, -0.08], [a.cos() * 0.9, a.sin() * 0.9, 0.08], false);
            }
            k.line([0.0, -0.4, 0.1], [0.0, 0.4, 0.1], true);
        }
        Recipe::Card => {
            k.bx([0.0, 0.0, 0.0], [0.6, 0.9, 0.02], false);
            k.poly(&[(0.0, -0.35), (0.25, 0.0), (0.0, 0.35), (-0.25, 0.0), (0.0, -0.35)], 0.03, true);
            k.bx([-0.42, -0.7, 0.03], [0.08, 0.1, 0.005], true);
        }
        Recipe::Lamp => {
            k.sphere([0.0, -0.3, 0.0], 0.55, true);
            k.cyl([0.0, 0.0], 0.25, 0.3, 0.7, 8, 4, false);
            for i in 0..3 {
                k.ring([0.0, 0.4 + i as f32 * 0.1, 0.0], 0.26, 8, 1, false);
            }
        }
        Recipe::Chair => {
            k.bx([0.0, 0.1, 0.0], [0.55, 0.05, 0.5], true);
            k.bx([0.0, -0.45, -0.48], [0.55, 0.5, 0.03], false);
            for (x, z) in [(-0.5f32, -0.45f32), (0.5, -0.45), (-0.5, 0.45), (0.5, 0.45)] {
                k.line([x, 0.15, z], [x, 0.95, z], false);
            }
        }
        Recipe::Bed => {
            k.bx([0.0, 0.2, 0.0], [0.95, 0.15, 0.6], false);
            k.bx([-0.95, -0.1, 0.0], [0.04, 0.45, 0.6], true);
            k.bx([-0.65, 0.0, 0.0], [0.2, 0.06, 0.4], true);
            for (x, z) in [(-0.9f32, -0.55f32), (0.9, -0.55), (-0.9, 0.55), (0.9, 0.55)] {
                k.line([x, 0.35, z], [x, 0.55, z], false);
            }
        }
        Recipe::Door => {
            k.bx([0.0, 0.0, 0.0], [0.5, 0.95, 0.05], false);
            k.bx([0.0, 0.0, 0.06], [0.4, 0.85, 0.005], true);
            k.ring([0.3, 0.05, 0.08], 0.06, 6, 0, true);
        }
        Recipe::Mirror => {
            k.ring([0.0, -0.1, 0.0], 0.75, 18, 0, true);
            k.ring([0.0, -0.1, 0.04], 0.65, 16, 0, false);
            k.line([-0.3, -0.5, 0.05], [0.2, 0.0, 0.05], true);
            k.line([-0.4, -0.2, 0.05], [-0.1, 0.1, 0.05], false);
            k.line([0.0, 0.65, 0.0], [0.0, 0.95, 0.0], false);
        }
        Recipe::Mask => {
            let pts: Vec<(f32, f32)> = (0..=16)
                .map(|i| {
                    let a = i as f32 / 16.0 * 2.0 * PI;
                    (a.cos() * 0.65, a.sin() * 0.9)
                })
                .collect();
            k.poly(&pts, 0.12, false);
            for x in [-0.28f32, 0.28] {
                k.poly(&[(x - 0.15, -0.2), (x + 0.15, -0.2), (x, -0.05), (x - 0.15, -0.2)], 0.13, true);
            }
            k.line([-0.25, 0.45, 0.13], [0.25, 0.45, 0.13], true);
        }
        Recipe::Shield => {
            let pts = [(-0.75, -0.85), (0.75, -0.85), (0.7, 0.1), (0.0, 0.95), (-0.7, 0.1), (-0.75, -0.85)];
            k.poly(&pts, 0.1, true);
            k.line([0.0, -0.85, 0.11], [0.0, 0.95, 0.11], false);
            k.line([-0.73, -0.3, 0.11], [0.73, -0.3, 0.11], false);
        }
        Recipe::Hammer => {
            k.bx([0.0, -0.65, 0.0], [0.6, 0.25, 0.25], true);
            k.bx([0.0, 0.25, 0.0], [0.07, 0.7, 0.07], false);
        }
        Recipe::Axe => {
            k.bx([0.0, 0.1, 0.0], [0.06, 0.9, 0.06], false);
            k.poly(&[(0.05, -0.75), (0.7, -0.95), (0.8, -0.3), (0.05, -0.45), (0.05, -0.75)], 0.04, true);
        }
        Recipe::Arrow => {
            k.line([-0.95, 0.0, 0.0], [0.95, 0.0, 0.0], true);
            k.line([0.95, 0.0, 0.0], [0.65, -0.2, 0.0], true);
            k.line([0.95, 0.0, 0.0], [0.65, 0.2, 0.0], true);
            for d in [0.0f32, 0.15] {
                k.line([-0.95 + d, 0.0, 0.0], [-1.1 + d, -0.18, 0.0], false);
                k.line([-0.95 + d, 0.0, 0.0], [-1.1 + d, 0.18, 0.0], false);
            }
            k.ring([0.0, 0.0, 0.0], 0.0, 4, 0, false);
        }
        Recipe::Drum => {
            k.cyl([0.0, 0.0], 0.8, -0.45, 0.45, 16, 8, true);
            for i in 0..8 {
                let a = i as f32 / 8.0 * 2.0 * PI;
                let b = a + PI / 8.0;
                k.line([a.cos() * 0.8, -0.45, a.sin() * 0.8], [b.cos() * 0.8, 0.45, b.sin() * 0.8], false);
            }
            k.line([-0.3, -0.9, 0.0], [0.1, -0.5, 0.0], true);
            k.line([0.3, -0.9, 0.0], [-0.1, -0.5, 0.0], true);
        }
        Recipe::Piano => {
            k.bx([0.0, 0.0, 0.0], [0.95, 0.12, 0.35], false);
            for i in 0..13 {
                let x = -0.9 + i as f32 * 0.15;
                k.line([x, -0.12, 0.36], [x, 0.12, 0.36], i % 7 == 0);
                if i % 7 != 2 && i % 7 != 6 && i < 12 {
                    k.bx([x + 0.075, -0.17, 0.2], [0.03, 0.05, 0.15], true);
                }
            }
        }
        Recipe::Comet => {
            k.sphere([0.55, -0.4, 0.0], 0.32, true);
            for i in 0..7 {
                let o = (i as f32 - 3.0) * 0.07;
                k.line([0.4, -0.35 + o, o * 0.5], [-0.95, 0.6 + o * 2.0, o], i == 3);
            }
        }
        Recipe::BlackHole => {
            for (i, rr) in [0.95f32, 0.75, 0.55].iter().enumerate() {
                let mut prev = None;
                for s in 0..=20 {
                    let a = s as f32 / 20.0 * 2.0 * PI;
                    let p = [a.cos() * rr, a.sin() * rr * 0.25 + (i as f32 * 0.05), a.sin() * rr];
                    if let Some(q) = prev {
                        k.line(q, p, i == 0);
                    }
                    prev = Some(p);
                }
            }
            k.sphere([0.0, 0.0, 0.0], 0.3, false);
        }
        Recipe::CrystalBall => {
            k.sphere([0.0, -0.2, 0.0], 0.7, true);
            k.cyl([0.0, 0.0], 0.45, 0.5, 0.8, 10, 6, false);
            k.line([-0.2, -0.45, 0.6], [0.1, -0.6, 0.6], true);
        }
        Recipe::Grill => {
            for i in 0..6 {
                let x = -0.75 + i as f32 * 0.3;
                k.bx([x, -0.15, 0.0], [0.12, 0.25, 0.08], i % 2 == 0);
                k.bx([x, 0.42, 0.0], [0.12, 0.2, 0.08], i % 2 == 1);
            }
            k.line([-0.95, 0.12, 0.1], [0.95, 0.12, 0.1], true);
        }
        Recipe::Rainbow => {
            for (i, rr) in [0.95f32, 0.8, 0.65, 0.5].iter().enumerate() {
                let mut prev = None;
                for s in 0..=14 {
                    let a = PI + s as f32 / 14.0 * PI;
                    let p = [a.cos() * rr, 0.45 + a.sin() * rr, 0.0];
                    if let Some(q) = prev {
                        k.line(q, p, i % 2 == 0);
                    }
                    prev = Some(p);
                }
            }
            k.ring([-0.75, 0.5, 0.0], 0.2, 10, 0, false);
            k.ring([0.75, 0.5, 0.0], 0.2, 10, 0, false);
        }
        Recipe::Hand => {
            k.bx([0.0, 0.35, 0.0], [0.4, 0.35, 0.12], false);
            for i in 0..4 {
                let x = -0.3 + i as f32 * 0.2;
                let len = [0.5f32, 0.62, 0.58, 0.45][i];
                k.bx([x, -len * 0.5 - 0.02, 0.0], [0.07, len * 0.5, 0.07], true);
            }
            k.line([0.4, 0.35, 0.0], [0.75, -0.05, 0.0], true);
            k.line([0.4, 0.5, 0.0], [0.75, 0.1, 0.0], false);
        }
        Recipe::Envelope => {
            k.bx([0.0, 0.0, 0.0], [0.9, 0.6, 0.03], false);
            k.line([-0.9, -0.6, 0.04], [0.0, 0.1, 0.04], true);
            k.line([0.0, 0.1, 0.04], [0.9, -0.6, 0.04], true);
            k.poly(&[(-0.15, 0.25), (0.0, 0.12), (0.15, 0.25), (0.0, 0.42), (-0.15, 0.25)], 0.05, true);
        }
    }
    // Drop degenerate edges (zero-radius helpers)
    k.e.retain(|e| (e.a[0] - e.b[0]).abs() + (e.a[1] - e.b[1]).abs() + (e.a[2] - e.b[2]).abs() > 1e-4);
    normalize(k.e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_recipe_builds_a_sane_model() {
        let mut seen = HashSet::new();
        for &(w, r) in LEXICON {
            if !seen.insert(format!("{r:?}")) {
                continue;
            }
            let e = generate(r, seed_of(w));
            assert!(e.len() >= 6 && e.len() <= MAX_MODEL_EDGES, "{r:?} has {} edges", e.len());
            for ed in &e {
                for p in [ed.a, ed.b] {
                    assert!(p.iter().all(|v| v.is_finite() && v.abs() <= 1.0001), "{r:?} out of bounds");
                }
            }
        }
        assert_eq!(lookup("Trucks").map(|x| x.0), Some("truck"));
        assert_eq!(lookup("puppy").map(|x| x.0), Some("puppy"));
        assert!(lookup("the").is_none());
    }

    #[test]
    fn imports_obj_files() {
        let dir = std::env::temp_dir().join("itmp-objtest");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("cube.obj");
        std::fs::write(&p, "v 0 0 0\nv 2 0 0\nv 2 2 0\nv 0 2 0\nv 0 0 2\nv 2 0 2\nv 2 2 2\nv 0 2 2\nf 1 2 3 4\nf 5 6 7 8\nf 1 2 6 5\nf 4 3 7 8\n").unwrap();
        let e = import_obj(&p).unwrap();
        assert!(e.len() >= 10);
        assert!(e.iter().all(|ed| ed.a.iter().chain(ed.b.iter()).all(|v| v.abs() <= 1.0001)));
    }
}
