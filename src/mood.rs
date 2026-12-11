//! Lyric theme & mood analyzer + zero-key Openverse photo fetcher for Cinema edit backdrops.
//!
//! Scans each song's lyrics to detect 18 distinct visual moods (cars, luxury, cyber/space,
//! rage, melancholy, ocean, love, forest, neon city, desert sunset, arctic ice, club laser,
//! Tokyo drift, gothic cathedral, retro VHS, volcanic ash, cloud heaven, underground subway)
//! with 72+ curated Creative Commons photo queries cached permanently on disk.

use crate::{
    art::{cached_remote_image, fetch_remote_image_to_temp, open_image},
    lyrics::LrcLine,
};
use image::imageops::FilterType;
use serde_json::Value;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mood {
    NightDrive = 0,
    Luxury = 1,
    Cyber = 2,
    Rage = 3,
    Melancholy = 4,
    Ocean = 5,
    Love = 6,
    Nature = 7,
    NeonCity = 8,
    DesertSunset = 9,
    ArcticIce = 10,
    ClubLaser = 11,
    TokyoDrift = 12,
    GothCathedral = 13,
    RetroVHS = 14,
    VolcanicAsh = 15,
    CloudHeaven = 16,
    UndergroundSubway = 17,
}

impl Mood {
    pub fn id(self) -> u32 {
        self as u32
    }

    pub fn label(self) -> &'static str {
        match self {
            Mood::NightDrive => "Night Drive",
            Mood::Luxury => "Luxury / Ice",
            Mood::Cyber => "Sci-Fi / Space",
            Mood::Rage => "Rage / Storm",
            Mood::Melancholy => "Rain / Moody",
            Mood::Ocean => "Wave / Ocean",
            Mood::Love => "Warm / Dream",
            Mood::Nature => "Dark Forest",
            Mood::NeonCity => "Neon City",
            Mood::DesertSunset => "Desert Mirage",
            Mood::ArcticIce => "Arctic Ice",
            Mood::ClubLaser => "Club Lights",
            Mood::TokyoDrift => "Tokyo Drift",
            Mood::GothCathedral => "Gothic Dark",
            Mood::RetroVHS => "Retro VHS",
            Mood::VolcanicAsh => "Volcanic",
            Mood::CloudHeaven => "Above Clouds",
            Mood::UndergroundSubway => "Underground",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Mood::NightDrive => "night-drive",
            Mood::Luxury => "luxury-ice",
            Mood::Cyber => "cyber-space",
            Mood::Rage => "rage-storm",
            Mood::Melancholy => "rain-moody",
            Mood::Ocean => "wave-ocean",
            Mood::Love => "warm-dream",
            Mood::Nature => "dark-forest",
            Mood::NeonCity => "neon-city",
            Mood::DesertSunset => "desert-sunset",
            Mood::ArcticIce => "arctic-ice",
            Mood::ClubLaser => "club-laser",
            Mood::TokyoDrift => "tokyo-drift",
            Mood::GothCathedral => "goth-cathedral",
            Mood::RetroVHS => "retro-vhs",
            Mood::VolcanicAsh => "volcanic-ash",
            Mood::CloudHeaven => "cloud-heaven",
            Mood::UndergroundSubway => "underground-subway",
        }
    }

    fn queries(self) -> &'static [&'static str] {
        match self {
            Mood::NightDrive => &[
                "sports car night street neon",
                "highway night car headlights",
                "dark luxury car night",
                "tunnel car light trails night",
            ],
            Mood::Luxury => &[
                "diamonds dark luxury sparkle",
                "gold jewelry dark moody",
                "champagne night luxury",
                "luxury watch dark reflection",
            ],
            Mood::Cyber => &[
                "deep space nebula stars dark",
                "futuristic neon architecture night",
                "moon dark night sky",
                "milky way galaxy night stars",
            ],
            Mood::Rage => &[
                "fire embers dark night sparks",
                "lightning storm dark clouds",
                "concert stage smoke spotlight dark",
                "dramatic dark storm clouds sky",
            ],
            Mood::Melancholy => &[
                "rainy window night city lights",
                "empty street rain night reflection",
                "foggy moody dark night",
                "misty lonely road dusk rain",
            ],
            Mood::Ocean => &[
                "dark ocean waves night",
                "dramatic sea waves sunset",
                "underwater dark blue light",
                "stormy ocean shore dusk",
            ],
            Mood::Love => &[
                "golden sunset clouds dramatic sky",
                "silhouette sunset warm glow",
                "soft warm bokeh night lights",
                "pink purple twilight horizon",
            ],
            Mood::Nature => &[
                "misty dark pine forest mountains",
                "dark clouds mountain peak",
                "moonlight forest silhouette",
                "foggy alpine valley dusk",
            ],
            Mood::NeonCity => &[
                "cyberpunk city skyline night",
                "neon signs dark alley rain",
                "downtown skyscrapers night reflections",
                "city bridge lights dark river",
            ],
            Mood::DesertSunset => &[
                "desert sand dunes sunset dramatic",
                "canyon red rocks twilight sky",
                "desert highway sunset horizon",
                "golden hour arid dunes shadows",
            ],
            Mood::ArcticIce => &[
                "aurora borealis dark night sky",
                "glacier blue ice cave dark",
                "snowy mountains night moonlight",
                "frozen lake winter twilight",
            ],
            Mood::ClubLaser => &[
                "concert laser lights crowd dark",
                "nightclub stage smoke neon beams",
                "dj booth dark club lights",
                "purple blue stage spotlights haze",
            ],
            Mood::TokyoDrift => &[
                "tokyo neon street night rain",
                "shibuya crossing night lights",
                "japanese lantern alley dark night",
                "neon skyline tokyo tower night",
            ],
            Mood::GothCathedral => &[
                "gothic cathedral dark architecture night",
                "candlelight dark church shadows",
                "old stone castle fog night",
                "dramatic stained glass dark",
            ],
            Mood::RetroVHS => &[
                "retro neon arcade lights night",
                "synthwave sunset palm silhouette",
                "vintage neon motel sign night",
                "80s magenta cyan city dusk",
            ],
            Mood::VolcanicAsh => &[
                "volcano lava glow dark night",
                "red embers dark smoke fire",
                "black volcanic rocks moody sky",
                "molten sparks dark industrial",
            ],
            Mood::CloudHeaven => &[
                "airplane view above clouds sunset",
                "dramatic silver clouds sunbeams sky",
                "high altitude clouds twilight glow",
                "heavenly rays dark clouds sky",
            ],
            Mood::UndergroundSubway => &[
                "empty subway station night moody",
                "underground concrete tunnel lights",
                "metro train tracks dark lights",
                "urban concrete bridge night shadows",
            ],
        }
    }

    pub fn grade(self) -> [f32; 3] {
        match self {
            Mood::NightDrive => [0.95, 0.90, 1.15],
            Mood::Luxury => [1.14, 1.05, 0.86],
            Mood::Cyber => [0.84, 1.06, 1.22],
            Mood::Rage => [1.22, 0.84, 0.80],
            Mood::Melancholy => [0.82, 0.94, 1.18],
            Mood::Ocean => [0.78, 1.05, 1.20],
            Mood::Love => [1.18, 0.96, 0.92],
            Mood::Nature => [0.86, 1.08, 0.94],
            Mood::NeonCity => [1.06, 0.92, 1.18],
            Mood::DesertSunset => [1.22, 0.96, 0.78],
            Mood::ArcticIce => [0.80, 1.08, 1.25],
            Mood::ClubLaser => [1.12, 0.86, 1.22],
            Mood::TokyoDrift => [1.14, 0.88, 1.16],
            Mood::GothCathedral => [0.98, 0.86, 0.94],
            Mood::RetroVHS => [1.18, 0.86, 1.18],
            Mood::VolcanicAsh => [1.26, 0.82, 0.74],
            Mood::CloudHeaven => [1.06, 1.04, 1.14],
            Mood::UndergroundSubway => [0.92, 0.98, 0.96],
        }
    }
}

const MOOD_KEYWORDS: &[(Mood, &[&str])] = &[
    (
        Mood::NightDrive,
        &[
            "car", "whip", "gle", "benz", "bmw", "lambo", "ferrari", "porsche", "tonka", "truck",
            "coupe", "ride", "drive", "drivin", "driving", "highway", "road", "lot", "tint",
            "tires", "engine", "speed", "skrrt", "foreign", "wheel", "wheels", "trackhawk", "urus",
        ],
    ),
    (
        Mood::Luxury,
        &[
            "money", "cash", "bands", "racks", "rich", "million", "billion", "diamond", "diamonds",
            "ice", "chain", "chains", "watch", "rolex", "patek", "designer", "fur", "chinchilla",
            "gucci", "prada", "balenci", "rick", "gold", "crown", "king", "champagne", "flex",
            "chanel", "birkin", "cartier", "vvs",
        ],
    ),
    (
        Mood::Cyber,
        &[
            "moon", "star", "stars", "space", "planet", "galaxy", "alien", "mars", "2093",
            "future", "cyber", "robot", "laser", "orbit", "astronaut", "rocket", "universe",
            "psycho", "matrix", "system", "code", "digital",
        ],
    ),
    (
        Mood::Rage,
        &[
            "fire", "burn", "burning", "hell", "demon", "demons", "devil", "rage", "war", "blood",
            "kill", "dead", "die", "gun", "shoot", "fight", "thunder", "storm", "riot", "chaos",
            "monster", "beast", "mad", "angry", "fuck", "cancer",
        ],
    ),
    (
        Mood::Melancholy,
        &[
            "rain", "tears", "cry", "crying", "alone", "lonely", "broken", "pain", "hurt", "miss",
            "gone", "leave", "leaving", "lost", "empty", "sad", "sorry", "fade", "goodbye",
            "numb", "depressed", "tired",
        ],
    ),
    (
        Mood::Ocean,
        &[
            "wave", "waves", "ocean", "sea", "water", "swim", "drown", "drowning", "tide", "surf",
            "island", "beach", "deep", "blue", "drip", "splash", "flood",
        ],
    ),
    (
        Mood::Love,
        &[
            "love", "baby", "heart", "kiss", "hold", "touch", "feel", "feelings", "dream",
            "dreams", "sunset", "sun", "warm", "sweet", "forever", "mine", "girl", "angel",
            "beautiful", "rose", "roses",
        ],
    ),
    (
        Mood::Nature,
        &[
            "forest", "trees", "mountain", "mountains", "wild", "wolf", "woods", "wind", "earth",
            "hills", "valley", "river", "leaves", "green", "nature",
        ],
    ),
    (
        Mood::NeonCity,
        &[
            "city", "lights", "neon", "street", "streets", "night", "midnight", "downtown",
            "skyline", "tower", "penthouse", "miami", "paris", "york", "la",
        ],
    ),
    (
        Mood::DesertSunset,
        &[
            "desert", "sand", "heat", "hot", "dust", "canyon", "west", "mirage", "summer",
            "cactus", "dry", "oasis", "sunshine",
        ],
    ),
    (
        Mood::ArcticIce,
        &[
            "snow", "frost", "frozen", "winter", "glacier", "cold", "freeze", "blizzard", "chill",
            "arctic", "polar", "shiver",
        ],
    ),
    (
        Mood::ClubLaser,
        &[
            "club", "party", "dance", "dances", "dj", "rave", "bass", "crowd", "vip", "bottle",
            "bottles", "drinks", "drink", "drunk", "turnt", "stage", "concert", "loud",
        ],
    ),
    (
        Mood::TokyoDrift,
        &[
            "tokyo", "japan", "drift", "drifting", "anime", "katana", "shibuya", "sakura", "sensei",
            "ninja", "samurai",
        ],
    ),
    (
        Mood::GothCathedral,
        &[
            "ghost", "grave", "vamp", "vampire", "goth", "church", "pray", "praying", "sin",
            "sins", "soul", "god", "cross", "shadow", "shadows", "dark", "darkness", "curse",
        ],
    ),
    (
        Mood::RetroVHS,
        &[
            "retro", "tape", "vhs", "memory", "memories", "nostalgia", "old", "rewind", "cassette",
            "radio", "classic", "yesterday", "80s", "90s", "vintage",
        ],
    ),
    (
        Mood::VolcanicAsh,
        &[
            "lava", "magma", "volcano", "ash", "ashes", "smoke", "smoking", "embers", "flame",
            "flames", "scorched", "inferno",
        ],
    ),
    (
        Mood::CloudHeaven,
        &[
            "heaven", "cloud", "clouds", "sky", "fly", "flying", "jet", "plane", "flight", "float",
            "floating", "soar", "high", "wings", "bird", "birds", "parrot", "above",
        ],
    ),
    (
        Mood::UndergroundSubway,
        &[
            "subway", "train", "tunnel", "metro", "underground", "concrete", "alley", "block",
            "hood", "trap", "basement", "tracks", "station",
        ],
    ),
];

#[derive(Debug, Clone)]
pub struct BackdropImage {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<[u8; 3]>,
}

impl BackdropImage {
    pub fn load_from_path(path: &Path) -> Option<Self> {
        let img = open_image(path)?;
        let small = img.resize_to_fill(512, 288, FilterType::CatmullRom).to_rgb8();
        let w = small.width() as usize;
        let h = small.height() as usize;
        let mut rgb = Vec::with_capacity(w * h);
        for p in small.pixels() {
            rgb.push([p[0], p[1], p[2]]);
        }
        Some(Self { w, h, rgb })
    }
}

#[derive(Debug, Clone)]
pub struct SceneCue {
    pub start_line: usize,
    pub mood: Mood,
    pub variant: usize,
}

#[derive(Debug, Clone)]
pub struct SongStoryboard {
    pub dominant_mood: Mood,
    pub cues: Vec<SceneCue>,
}

fn score_mood(text: &str) -> Option<(Mood, usize)> {
    let lower = text.to_ascii_lowercase();
    let tokens: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect();
    if tokens.is_empty() {
        return None;
    }
    let mut best: Option<(Mood, usize)> = None;
    for &(mood, kws) in MOOD_KEYWORDS {
        let mut score = 0usize;
        for tok in &tokens {
            if kws.contains(tok) {
                score += 1;
            }
        }
        if score > 0 && best.map(|(_, b)| score > b).unwrap_or(true) {
            best = Some((mood, score));
        }
    }
    best
}

fn hash_title(s: &str) -> usize {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h as usize
}

/// Builds a rich multi-scene storyboard across the song's lyrics (cuts every 4 lines!).
pub fn build_storyboard(lines: &[LrcLine], title: &str) -> SongStoryboard {
    const FALLBACKS: [Mood; 10] = [
        Mood::NeonCity,
        Mood::NightDrive,
        Mood::Cyber,
        Mood::TokyoDrift,
        Mood::CloudHeaven,
        Mood::RetroVHS,
        Mood::Luxury,
        Mood::ClubLaser,
        Mood::Melancholy,
        Mood::GothCathedral,
    ];
    let fallback_mood = FALLBACKS[hash_title(title) % FALLBACKS.len()];

    if lines.is_empty() {
        return SongStoryboard {
            dominant_mood: fallback_mood,
            cues: vec![SceneCue {
                start_line: 0,
                mood: fallback_mood,
                variant: 0,
            }],
        };
    }

    let mut all_text = String::from(title);
    for l in lines {
        all_text.push(' ');
        all_text.push_str(&l.text);
    }
    let dominant = score_mood(&all_text)
        .map(|(m, _)| m)
        .unwrap_or(fallback_mood);

    // Cut scenes every 4 lines for higher visual diversity across the whole song!
    let chunk_size = 4usize;
    let mut cues: Vec<SceneCue> = Vec::new();
    let mut seen_count: Vec<(Mood, usize)> = Vec::new();
    let title_seed = hash_title(title);

    let mut idx = 0usize;
    while idx < lines.len() {
        let end = (idx + chunk_size).min(lines.len());
        let mut chunk_txt = String::new();
        for l in &lines[idx..end] {
            chunk_txt.push(' ');
            chunk_txt.push_str(&l.text);
        }
        let mood = score_mood(&chunk_txt)
            .map(|(m, _)| m)
            .unwrap_or_else(|| {
                // Gently vary fallback scenes across chunks so long sections stay fresh
                if (idx / chunk_size) % 3 == 2 {
                    FALLBACKS[(title_seed + idx / chunk_size) % FALLBACKS.len()]
                } else {
                    dominant
                }
            });
        let variant = if let Some((_, cnt)) = seen_count.iter_mut().find(|(m, _)| *m == mood) {
            let v = *cnt % mood.queries().len();
            *cnt += 1;
            v
        } else {
            let start_v = (title_seed + idx) % mood.queries().len();
            seen_count.push((mood, start_v + 1));
            start_v
        };
        if cues
            .last()
            .map(|c| c.mood != mood || c.variant != variant)
            .unwrap_or(true)
        {
            cues.push(SceneCue {
                start_line: idx,
                mood,
                variant,
            });
        }
        idx = end;
    }

    let mut unique_pairs = HashSet::new();
    let mut capped = Vec::with_capacity(cues.len());
    for c in cues {
        let key = (c.mood, c.variant);
        if unique_pairs.len() < 12 || unique_pairs.contains(&key) {
            unique_pairs.insert(key);
            capped.push(c);
        }
    }

    SongStoryboard {
        dominant_mood: dominant,
        cues: capped,
    }
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
            out.push(b as char);
        } else if b == b' ' {
            out.push_str("%20");
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn fetch_mood_backdrop(mood: Mood, variant: usize) -> Option<(PathBuf, BackdropImage)> {
    let queries = mood.queries();
    let v = variant % queries.len();
    let key = format!("mood-{}-v{v}", mood.slug());

    if let Some(cached) = cached_remote_image(&key) {
        if let Some(bg) = BackdropImage::load_from_path(&cached) {
            return Some((cached, bg));
        }
    }

    let q = url_encode(queries[v]);
    let api_url = format!(
        "https://api.openverse.org/v1/images/?q={q}&page_size=6&aspect_ratio=wide&mature=false"
    );
    let out = Command::new("curl")
        .args(["-sSL", "--max-time", "8", "-A", "pear-music/0.5", &api_url])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let val: Value = serde_json::from_slice(&out.stdout).ok()?;
    let results = val.get("results")?.as_array()?;
    let img_url = results
        .iter()
        .filter_map(|r| {
            r.get("thumbnail")
                .and_then(|u| u.as_str())
                .filter(|u| !u.is_empty())
                .or_else(|| r.get("url").and_then(|u| u.as_str()))
        })
        .next()?;

    let path = fetch_remote_image_to_temp(img_url, &key)?;
    let bg = BackdropImage::load_from_path(&path)?;
    Some((path, bg))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::LrcWord;

    #[test]
    fn storyboard_matches_lyric_topics_to_moods() {
        let mk = |t: f64, s: &str| LrcLine {
            time_sec: t,
            text: s.into(),
            words: vec![LrcWord {
                text: s.into(),
                start: t,
                end: t + 1.0,
                is_adlib: false,
            }],
            aligned: true,
            audio_matched: true,
        };
        let lines = vec![
            mk(0.0, "I ride that big body GLE came with a tint"),
            mk(3.0, "Driving down the highway foreign whip"),
            mk(6.0, "Headlights speeding through the midnight street"),
            mk(9.0, "Coupe engine roaring on the road"),
            mk(12.0, "Money bands diamonds ice chain"),
            mk(15.0, "Designer fur chinchilla skin"),
            mk(18.0, "Gold watch million dollar cash"),
            mk(21.0, "Counting racks champagne Chanel"),
            mk(24.0, "Trying to copy the wave surf a wave"),
            mk(27.0, "Deep ocean water tide"),
            mk(30.0, "Drowning in the sea blue waves"),
            mk(33.0, "Splash island beach"),
        ];
        let sb = build_storyboard(&lines, "Test");
        assert!(sb.cues.len() >= 3);
        assert_eq!(sb.cues[0].mood, Mood::NightDrive);
        assert_eq!(sb.cues[1].mood, Mood::Luxury);
        assert_eq!(sb.cues[2].mood, Mood::Ocean);
    }
}
