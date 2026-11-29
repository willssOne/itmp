//! Procedural 3D wireframe prop library (52 distinct 3D models) triggered by lyrics.
//!
//! A model only appears on a lyric line that actually mentions its object. The line is
//! scored with strong keywords, weaker context words and multi-word phrases ("on my wrist",
//! "ice cold", "secured the bag"), then nudged by what the whole song keeps talking about,
//! so ambiguous words ("ice", "bag", "chopper", "ring") resolve to the right model.

use std::collections::HashMap;
use std::f32::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
    // ── 16 more ──
    Snowflake,
    BrokenHeart,
    Cloud,
    Phone,
    Key,
    Yacht,
    Pill,
    Cross,
    Eye,
    Dice,
    MoneyBag,
    Mountain,
    Tornado,
    Bomb,
    Handcuffs,
    Ring,
}

impl PropKind {
    #[cfg_attr(not(test), allow(dead_code))]
    pub const ALL: [PropKind; 52] = [
        PropKind::ChanelBag, PropKind::Diamond, PropKind::SportsCar, PropKind::Crown,
        PropKind::CashStack, PropKind::PlanetSaturn, PropKind::Flame, PropKind::Heart,
        PropKind::Skull, PropKind::Lightning, PropKind::OceanWave, PropKind::Wings,
        PropKind::BladeStar, PropKind::MusicNote, PropKind::CitySkyline, PropKind::CrystalPrism,
        PropKind::WatchRolex, PropKind::PrivateJet, PropKind::Helicopter, PropKind::Rocket,
        PropKind::Guitar, PropKind::Microphone, PropKind::Headphones, PropKind::Sneaker,
        PropKind::Sunglasses, PropKind::ChampagneBottle, PropKind::Trophy, PropKind::Rose,
        PropKind::Butterfly, PropKind::MoonCrescent, PropKind::SunBurst, PropKind::EarthGlobe,
        PropKind::Ghost, PropKind::AlienHead, PropKind::Sword, PropKind::Hourglass,
        PropKind::Snowflake, PropKind::BrokenHeart, PropKind::Cloud, PropKind::Phone,
        PropKind::Key, PropKind::Yacht, PropKind::Pill, PropKind::Cross,
        PropKind::Eye, PropKind::Dice, PropKind::MoneyBag, PropKind::Mountain,
        PropKind::Tornado, PropKind::Bomb, PropKind::Handcuffs, PropKind::Ring,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PropKind::ChanelBag => "Designer Bag",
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
            PropKind::BladeStar => "Star",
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
            PropKind::MoonCrescent => "Moon",
            PropKind::SunBurst => "Sun",
            PropKind::EarthGlobe => "Globe",
            PropKind::Ghost => "Ghost",
            PropKind::AlienHead => "Alien",
            PropKind::Sword => "Katana",
            PropKind::Hourglass => "Hourglass",
            PropKind::Snowflake => "Snowflake",
            PropKind::BrokenHeart => "Broken Heart",
            PropKind::Cloud => "Cloud",
            PropKind::Phone => "Phone",
            PropKind::Key => "Key",
            PropKind::Yacht => "Yacht",
            PropKind::Pill => "Pill",
            PropKind::Cross => "Cross",
            PropKind::Eye => "Eye",
            PropKind::Dice => "Dice",
            PropKind::MoneyBag => "Money Bag",
            PropKind::Mountain => "Mountain",
            PropKind::Tornado => "Tornado",
            PropKind::Bomb => "Bomb",
            PropKind::Handcuffs => "Cuffs",
            PropKind::Ring => "Ring",
        }
    }
}

use PropKind as P;

/// Strong = names the object outright (one is enough). Weak = only counts with support
/// from another hint, a phrase, or the song's overall theme.
const STRONG: f32 = 3.0;
const WEAK: f32 = 1.2;
/// Score a line needs before a model is shown.
const THRESHOLD: f32 = 2.9;

const KEYWORDS: &[(PropKind, f32, &[&str])] = &[
    (P::ChanelBag, STRONG, &["chanel", "birkin", "hermes", "prada", "gucci", "vuitton", "balenciaga", "balenci", "dior", "fendi", "goyard", "purse", "handbag"]),
    (P::ChanelBag, WEAK, &["designer", "louis", "lv", "fashion", "fur", "chinchilla", "bag", "bags"]),
    (P::WatchRolex, STRONG, &["rolex", "patek", "audemars", "richard", "watch", "watches", "bustdown", "rollie", "presidential", "wristwatch"]),
    (P::WatchRolex, WEAK, &["wrist", "ap", "clock", "ticking", "tick"]),
    (P::Diamond, STRONG, &["diamond", "diamonds", "vvs", "vvs1", "baguettes", "jewels", "jewelry", "carat", "carats"]),
    (P::Diamond, WEAK, &["ice", "iced", "icy", "chain", "chains", "bling", "rocks", "frost", "flooded", "pendant", "glacier"]),
    (P::CrystalPrism, STRONG, &["crystal", "crystals", "prism", "quartz"]),
    (P::PrivateJet, STRONG, &["jet", "jets", "plane", "planes", "airplane", "g5", "g6", "gulfstream", "airport", "pilot", "runway"]),
    (P::PrivateJet, WEAK, &["flight", "flights", "takeoff", "private", "landed", "miles", "overseas"]),
    (P::Helicopter, STRONG, &["helicopter", "heli", "rotor"]),
    (P::Helicopter, WEAK, &["chopper", "choppers"]),
    (P::Rocket, STRONG, &["rocket", "rockets", "spaceship", "astronaut", "liftoff", "nasa"]),
    (P::Rocket, WEAK, &["launch", "blastoff", "boost"]),
    (P::SportsCar, STRONG, &["lambo", "lamborghini", "ferrari", "porsche", "urus", "trackhawk", "hellcat", "mclaren", "bugatti", "benz", "mercedes", "maybach", "bentley", "rari", "tonka", "coupe", "corvette", "bmw", "audi", "tesla", "camaro", "charger", "gle", "cullinan", "wraith", "ghost_rr"]),
    (P::SportsCar, WEAK, &["whip", "car", "cars", "foreign", "highway", "skrrt", "engine", "tires", "drift", "drifting", "speeding", "dashboard", "horsepower", "vroom", "racing", "race"]),
    (P::Sneaker, STRONG, &["sneakers", "sneaker", "jordans", "jordan", "nike", "nikes", "yeezys", "yeezy", "dunks", "air", "forces", "kicks", "shoes", "boots", "rick", "owens"]),
    (P::Sunglasses, STRONG, &["shades", "sunglasses", "glasses", "cartier", "cartiers", "goggles", "visor"]),
    (P::Sunglasses, WEAK, &["tint", "tinted", "lenses"]),
    (P::ChampagneBottle, STRONG, &["champagne", "bottle", "bottles", "ace", "dom", "perignon", "moet", "henny", "hennessy", "wine", "liquor", "tequila", "vodka", "shots", "toast"]),
    (P::ChampagneBottle, WEAK, &["drink", "drinks", "drinking", "drunk", "pour", "pouring", "party", "club", "vip", "cup", "sip", "sipping"]),
    (P::Pill, STRONG, &["pill", "pills", "xan", "xans", "xanax", "perc", "percs", "percocet", "molly", "addy", "adderall", "meds", "medicine", "capsule", "tablet", "prescription", "pharmacy"]),
    (P::Pill, WEAK, &["lean", "pop", "popping", "dose", "high"]),
    (P::Trophy, STRONG, &["trophy", "trophies", "champion", "champions", "championship", "medal", "medals", "grammy", "grammys", "award", "awards", "ring_title"]),
    (P::Trophy, WEAK, &["winner", "winning", "victory", "champ", "win", "won", "mvp"]),
    (P::Crown, STRONG, &["crown", "crowned", "throne", "king", "kings", "queen", "queens", "royal", "royalty", "prince", "princess"]),
    (P::Crown, WEAK, &["goat", "boss", "legend", "ruler", "reign", "empire"]),
    (P::CashStack, STRONG, &["money", "cash", "bands", "racks", "dollar", "dollars", "hundreds", "benjamins", "blue", "blues", "guap", "rubberband", "rubberbands"]),
    (P::CashStack, WEAK, &["million", "millions", "billion", "billions", "bread", "bank", "paid", "checks", "check", "rich", "wealth", "paper", "stack", "stacks", "commas", "count", "counting", "fortune", "pockets"]),
    (P::MoneyBag, STRONG, &["moneybag", "moneybags", "duffel", "duffle", "sack", "sacks"]),
    (P::MoneyBag, WEAK, &["bag", "bags", "secured", "loot"]),
    (P::AlienHead, STRONG, &["alien", "aliens", "martian", "martians", "ufo", "ufos", "extraterrestrial", "2093"]),
    (P::PlanetSaturn, STRONG, &["space", "planet", "planets", "mars", "galaxy", "galaxies", "orbit", "universe", "cosmos", "saturn", "jupiter", "nebula", "outerspace"]),
    (P::EarthGlobe, STRONG, &["world", "earth", "globe", "global", "worldwide", "international", "countries", "continents"]),
    (P::EarthGlobe, WEAK, &["everywhere", "map", "planet_earth", "travel", "traveling"]),
    (P::MoonCrescent, STRONG, &["moon", "moonlight", "crescent", "lunar", "moonwalk"]),
    (P::MoonCrescent, WEAK, &["midnight", "3am", "4am", "insomnia", "tonight", "night", "nights"]),
    (P::SunBurst, STRONG, &["sun", "sunshine", "sunny", "sunrise", "sunset", "sunlight", "daylight"]),
    (P::SunBurst, WEAK, &["summer", "morning", "bright", "shine", "shining", "glow", "glowing", "desert", "beach"]),
    (P::Guitar, STRONG, &["guitar", "guitars", "rockstar", "rockstars", "riff", "riffs", "strings", "amp", "amps", "solo"]),
    (P::Guitar, WEAK, &["rock", "punk", "band", "concert", "stage", "mosh", "moshpit"]),
    (P::Microphone, STRONG, &["mic", "microphone", "booth", "studio", "mixtape", "verse", "verses"]),
    (P::Microphone, WEAK, &["rap", "rapper", "rappers", "spit", "bars", "record", "recording", "freestyle", "flow"]),
    (P::Headphones, STRONG, &["headphones", "headphone", "earbuds", "beats_by", "airpods"]),
    (P::Headphones, WEAK, &["listen", "listening", "stereo", "volume", "loud", "speakers", "speaker", "playlist"]),
    (P::MusicNote, STRONG, &["music", "melody", "melodies", "song", "songs", "radio", "symphony", "piano"]),
    (P::MusicNote, WEAK, &["sound", "beat", "beats", "bass", "sing", "singing", "voice", "hum", "dance", "dancing"]),
    (P::Rose, STRONG, &["rose", "roses", "flower", "flowers", "petal", "petals", "bouquet", "tulip", "lily"]),
    (P::Rose, WEAK, &["bloom", "blooming", "garden", "valentine"]),
    (P::Butterfly, STRONG, &["butterfly", "butterflies", "moth", "moths", "cocoon", "caterpillar"]),
    (P::Butterfly, WEAK, &["transform", "metamorphosis"]),
    (P::Heart, STRONG, &["heart", "hearts", "love", "loving", "lover", "lovers", "valentine", "romance"]),
    (P::Heart, WEAK, &["kiss", "kisses", "crush", "darling", "babe", "soulmate", "forever", "adore"]),
    (P::BrokenHeart, STRONG, &["heartbreak", "heartbroken", "heartbreaker", "brokenhearted"]),
    (P::BrokenHeart, WEAK, &["broken", "broke", "break", "breakup", "shattered", "betrayed", "lied", "lies", "cheated", "cheat", "leave", "left", "gone", "miss", "missing", "alone", "lonely"]),
    (P::Ghost, STRONG, &["ghost", "ghosts", "phantom", "phantoms", "spirit", "spirits", "haunt", "haunted", "haunting", "poltergeist"]),
    (P::Ghost, WEAK, &["invisible", "vanish", "vanished", "disappear", "ghosted"]),
    (P::Skull, STRONG, &["skull", "skulls", "skeleton", "bones", "grave", "graveyard", "coffin", "casket", "tombstone", "reaper"]),
    (P::Skull, WEAK, &["dead", "die", "dying", "death", "kill", "killer", "rip", "poison", "toxic", "vamp", "vampire", "murder", "funeral"]),
    (P::Sword, STRONG, &["sword", "swords", "blade", "blades", "katana", "samurai", "knife", "knives", "dagger", "ninja"]),
    (P::Sword, WEAK, &["slice", "sharp", "warrior", "war", "battle", "slash"]),
    (P::Flame, STRONG, &["fire", "flame", "flames", "burn", "burning", "burned", "burnt", "lava", "inferno", "blaze", "blazing", "fireball"]),
    (P::Flame, WEAK, &["hot", "heat", "lit", "smoke", "smoking", "ashes", "hell", "demon", "demons", "devil", "torch", "spicy"]),
    (P::Lightning, STRONG, &["lightning", "thunder", "thunderstorm", "storm", "storms", "electric", "electricity", "volts", "voltage", "zeus", "shock"]),
    (P::Lightning, WEAK, &["flash", "energy", "power", "charged", "crazy", "psycho", "riot", "chaos", "static"]),
    (P::OceanWave, STRONG, &["ocean", "oceans", "wave", "waves", "surf", "surfing", "sea", "seas", "tide", "tsunami", "shore"]),
    (P::OceanWave, WEAK, &["water", "drown", "drowning", "swim", "swimming", "splash", "flood", "deep", "drip", "dripping", "wet"]),
    (P::Cloud, STRONG, &["cloud", "clouds", "cloudy", "sky", "skies", "rain", "raining", "rainy", "fog", "foggy"]),
    (P::Cloud, WEAK, &["tears", "cry", "crying", "grey", "gray", "weather", "overcast"]),
    (P::Wings, STRONG, &["wings", "wing", "angel", "angels", "heaven", "halo", "feathers", "feather"]),
    (P::Wings, WEAK, &["fly", "flying", "bird", "birds", "eagle", "soar", "soaring", "float", "floating"]),
    (P::Hourglass, STRONG, &["hourglass", "hourglasses"]),
    (P::Hourglass, WEAK, &["wait", "waiting", "past", "future", "memory", "memories", "yesterday", "tomorrow", "years", "time", "timeless", "hours", "minutes", "seconds", "late", "forever"]),
    (P::CitySkyline, STRONG, &["city", "cities", "skyline", "skyscraper", "skyscrapers", "penthouse", "downtown", "tokyo", "paris", "london", "miami", "atlanta", "nyc", "vegas", "la"]),
    (P::CitySkyline, WEAK, &["tower", "towers", "street", "streets", "neon", "subway", "block", "hood", "uptown", "lights"]),
    (P::BladeStar, STRONG, &["star", "stars", "superstar", "superstars", "starlight", "shooting"]),
    (P::BladeStar, WEAK, &["famous", "fame", "sparkle", "sparkling", "shiny", "twinkle"]),
    (P::Snowflake, STRONG, &["snow", "snowflake", "snowflakes", "blizzard", "frozen", "freezing", "freeze", "winter", "snowing", "subzero", "arctic"]),
    (P::Snowflake, WEAK, &["cold", "chill", "chilly", "frost", "frosty", "ice", "icy"]),
    (P::Phone, STRONG, &["phone", "phones", "iphone", "cellphone", "facetime", "voicemail", "texts", "texting", "dms", "dm", "hotline", "ringtone"]),
    (P::Phone, WEAK, &["call", "calls", "calling", "called", "text", "texted", "ring", "ringing", "answer", "dial", "notifications"]),
    (P::Key, STRONG, &["key", "keys", "keyhole", "padlock", "unlock", "unlocked", "locked", "lock"]),
    (P::Key, WEAK, &["door", "doors", "open", "secret", "secrets"]),
    (P::Yacht, STRONG, &["yacht", "yachts", "boat", "boats", "ship", "ships", "sailing", "sail", "cruise", "anchor", "captain", "jetski"]),
    (P::Yacht, WEAK, &["dock", "harbor", "marina", "island", "islands", "sailor"]),
    (P::Cross, STRONG, &["cross", "crosses", "jesus", "christ", "church", "pray", "praying", "prayer", "prayers", "bible", "amen", "gospel", "blessed", "bless", "blessings", "faith", "lord"]),
    (P::Cross, WEAK, &["god", "holy", "sin", "sins", "sinner", "saint", "saints", "preacher", "grace"]),
    (P::Eye, STRONG, &["eye", "eyes", "eyeball", "stare", "staring", "watching", "watchin", "illuminati", "vision", "visions"]),
    (P::Eye, WEAK, &["see", "seen", "look", "looking", "glare", "witness", "spy"]),
    (P::Dice, STRONG, &["dice", "casino", "gamble", "gambling", "gambler", "jackpot", "roulette", "poker", "blackjack", "craps"]),
    (P::Dice, WEAK, &["luck", "lucky", "bet", "betting", "odds", "risk", "chance", "roll", "rolling"]),
    (P::Mountain, STRONG, &["mountain", "mountains", "summit", "peak", "everest", "cliff", "hill", "hills"]),
    (P::Mountain, WEAK, &["climb", "climbing", "top", "higher", "altitude"]),
    (P::Tornado, STRONG, &["tornado", "tornados", "tornadoes", "twister", "hurricane", "cyclone", "whirlwind", "vortex"]),
    (P::Tornado, WEAK, &["spin", "spinning", "spiral", "dizzy", "wind", "windy"]),
    (P::Bomb, STRONG, &["bomb", "bombs", "nuke", "nuclear", "dynamite", "tnt", "grenade", "explode", "explosion", "explosive", "detonate", "kaboom"]),
    (P::Bomb, WEAK, &["boom", "blast", "blow", "blew", "bang"]),
    (P::Handcuffs, STRONG, &["handcuffs", "cuffs", "cuffed", "jail", "prison", "cell_block", "police", "cops", "cop", "arrested", "arrest", "locked_up", "sentence", "felony", "warrant", "feds"]),
    (P::Handcuffs, WEAK, &["sirens", "judge", "court", "bail", "trapped", "guilty", "law"]),
    (P::Ring, STRONG, &["wedding", "engaged", "engagement", "marry", "married", "proposal", "propose", "fiance", "fiancee", "wifey", "bride"]),
    (P::Ring, WEAK, &["ring", "rings", "vows", "wife", "husband"]),
];

/// Multi-word phrases (checked against the whole line). Positive weights pick a model,
/// negative weights veto a misleading keyword ("ice cold" is not a diamond).
const PHRASES: &[(PropKind, f32, &str)] = &[
    (P::WatchRolex, 4.0, "on my wrist"),
    (P::WatchRolex, 4.0, "bust down"),
    (P::WatchRolex, 2.5, "what time"),
    (P::Diamond, 3.0, "ice on"),
    (P::Diamond, 3.0, "iced out"),
    (P::Diamond, 3.0, "on my neck"),
    (P::Diamond, 2.5, "my chain"),
    (P::Diamond, -4.0, "ice cold"),
    (P::Snowflake, 4.0, "ice cold"),
    (P::Snowflake, 3.0, "so cold"),
    (P::Snowflake, 3.0, "cold hearted"),
    (P::Snowflake, 3.0, "cold heart"),
    (P::MoneyBag, 5.0, "secure the bag"),
    (P::MoneyBag, 5.0, "secured the bag"),
    (P::MoneyBag, 4.0, "get the bag"),
    (P::MoneyBag, 4.0, "in the bag"),
    (P::MoneyBag, 4.0, "bag up"),
    (P::ChanelBag, -2.0, "the bag"),
    (P::CashStack, 4.0, "make it rain"),
    (P::CashStack, 3.5, "count it up"),
    (P::CashStack, 3.0, "big bank"),
    (P::CashStack, 3.0, "get money"),
    (P::PrivateJet, 4.0, "private jet"),
    (P::PrivateJet, 4.0, "first class"),
    (P::PrivateJet, 3.0, "took off"),
    (P::Helicopter, 4.0, "chopper in the sky"),
    (P::Helicopter, 3.0, "chopper fly"),
    (P::SportsCar, 1.4, "pull up"),
    (P::SportsCar, 1.4, "pulled up"),
    (P::SportsCar, 3.0, "big body"),
    (P::SportsCar, 3.0, "hit the gas"),
    (P::SportsCar, 3.0, "top down"),
    (P::SportsCar, 3.0, "drop top"),
    (P::Flame, 4.0, "on fire"),
    (P::Flame, 3.0, "set it off"),
    (P::BrokenHeart, 5.0, "broke my heart"),
    (P::BrokenHeart, 5.0, "broken heart"),
    (P::BrokenHeart, 4.0, "break my heart"),
    (P::BrokenHeart, 4.0, "left me"),
    (P::BrokenHeart, 3.0, "you lied"),
    (P::Heart, -3.0, "broke my heart"),
    (P::Heart, -3.0, "broken heart"),
    (P::Heart, -2.0, "break my heart"),
    (P::Heart, 3.0, "i love you"),
    (P::Heart, 3.0, "fell in love"),
    (P::Rocket, 4.0, "to the moon"),
    (P::Rocket, 3.0, "blast off"),
    (P::MoonCrescent, -2.0, "to the moon"),
    (P::Cloud, 3.0, "in the sky"),
    (P::Cloud, 3.0, "head in the clouds"),
    (P::Wings, 3.0, "up in heaven"),
    (P::Skull, 4.0, "rest in peace"),
    (P::Skull, 3.0, "six feet"),
    (P::Skull, 3.0, "6 feet"),
    (P::Crown, 3.5, "king of"),
    (P::Crown, 3.0, "on the throne"),
    (P::Phone, 4.0, "hit my phone"),
    (P::Phone, 4.0, "call me"),
    (P::Phone, 3.5, "pick up"),
    (P::Phone, 3.0, "hit my line"),
    (P::Phone, 3.0, "blowing up my phone"),
    (P::Ring, -3.0, "phone ring"),
    (P::Ring, -3.0, "ring ring"),
    (P::Trophy, 4.0, "number one"),
    (P::Trophy, 3.0, "we won"),
    (P::Eye, 3.5, "all eyes on me"),
    (P::Eye, 3.0, "third eye"),
    (P::Eye, 3.0, "can't see"),
    (P::Handcuffs, 4.0, "locked up"),
    (P::Handcuffs, 3.5, "behind bars"),
    (P::Key, -3.0, "locked up"),
    (P::Key, -2.0, "low key"),
    (P::Key, -2.0, "lowkey"),
    (P::Dice, 3.5, "roll the dice"),
    (P::Dice, 3.0, "take a chance"),
    (P::Mountain, 3.5, "on top"),
    (P::Mountain, 3.0, "to the top"),
    (P::Bomb, 3.5, "blow up"),
    (P::Bomb, 3.0, "blew up"),
    (P::Bomb, 3.0, "tick tick"),
    (P::Tornado, 3.0, "spin the block"),
    (P::OceanWave, 3.5, "catch a wave"),
    (P::OceanWave, 3.0, "under water"),
    (P::OceanWave, 3.0, "underwater"),
    (P::Hourglass, 4.0, "running out of time"),
    (P::Hourglass, 3.0, "no time"),
    (P::Hourglass, 3.0, "out of time"),
    (P::Cross, 3.5, "oh my god"),
    (P::Cross, 3.0, "thank god"),
    (P::Pill, 3.0, "pop a"),
    (P::Pill, -2.0, "pop out"),
    (P::Pill, -2.0, "pop up"),
    (P::Pill, -2.0, "high school"),
    (P::Sunglasses, 3.0, "tinted windows"),
    (P::SportsCar, 2.0, "tinted windows"),
    (P::Guitar, 3.5, "rock star"),
    (P::Microphone, 3.0, "on the mic"),
    (P::Sneaker, 3.0, "on my feet"),
    (P::Sneaker, 2.5, "new shoes"),
    (P::Ghost, 3.5, "ghost me"),
    (P::Ghost, 2.5, "like a ghost"),
];

/// Lowercased tokens of `s` (letters/digits only; apostrophes dropped: "i'm" -> "im").
fn tokens_of(s: &str) -> Vec<String> {
    s.to_lowercase()
        .replace(['\'', '’'], "")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

fn keyword_hits(tok: &str) -> impl Iterator<Item = (PropKind, f32)> + '_ {
    let singular = tok.strip_suffix('s').filter(|s| s.len() >= 3);
    KEYWORDS.iter().filter_map(move |&(kind, w, words)| {
        if words.contains(&tok) || singular.is_some_and(|s| words.contains(&s)) {
            Some((kind, w))
        } else {
            None
        }
    })
}

#[derive(Default, Clone)]
struct LineScore {
    scores: HashMap<PropKind, f32>,
    /// Word index that best names each model (where it pops in)
    trigger: HashMap<PropKind, (usize, f32)>,
}

fn score_line(words: &[crate::lyrics::LrcWord], line_text: &str) -> LineScore {
    let mut ls = LineScore::default();
    // Keywords per word (a model's weight counts once per distinct word, max 2 words)
    let mut counted: HashMap<PropKind, u8> = HashMap::new();
    for (wi, w) in words.iter().enumerate() {
        for tok in tokens_of(&w.text) {
            let mut best_here: HashMap<PropKind, f32> = HashMap::new();
            for (kind, wt) in keyword_hits(&tok) {
                let e = best_here.entry(kind).or_insert(0.0);
                *e = e.max(wt);
            }
            for (kind, wt) in best_here {
                let c = counted.entry(kind).or_insert(0);
                if *c >= 2 {
                    continue;
                }
                *c += 1;
                *ls.scores.entry(kind).or_insert(0.0) += wt;
                let t = ls.trigger.entry(kind).or_insert((wi, 0.0));
                if wt > t.1 {
                    *t = (wi, wt);
                }
            }
        }
    }
    // Phrases (match on token boundaries)
    let line_toks = tokens_of(line_text).join(" ");
    let padded = format!(" {line_toks} ");
    for &(kind, wt, phrase) in PHRASES {
        let ph = tokens_of(phrase).join(" ");
        if let Some(byte_at) = padded.find(&format!(" {ph} ")) {
            *ls.scores.entry(kind).or_insert(0.0) += wt;
            if wt > 0.0 {
                // Trigger on the last word of the phrase ("on my WRIST")
                let words_before = padded[..byte_at].split_whitespace().count();
                let last_tok = words_before + ph.split(' ').count() - 1;
                let wi = word_index_for_token(words, last_tok);
                let t = ls.trigger.entry(kind).or_insert((wi, 0.0));
                if wt >= t.1 {
                    *t = (wi, wt);
                }
            }
        }
    }
    ls
}

fn word_index_for_token(words: &[crate::lyrics::LrcWord], tok_idx: usize) -> usize {
    let mut n = 0usize;
    for (wi, w) in words.iter().enumerate() {
        n += tokens_of(&w.text).len();
        if n > tok_idx {
            return wi;
        }
    }
    words.len().saturating_sub(1)
}

/// Whole-song analysis: which (if any) model each line should show, and the index of the
/// word that triggers it. The song's recurring themes boost weak/ambiguous mentions, and
/// identical lines (choruses) always get the same model.
pub fn analyze_song_props(lines: &[crate::lyrics::LrcLine]) -> Vec<Option<(PropKind, usize)>> {
    let scored: Vec<LineScore> = lines.iter().map(|l| score_line(&l.words, &l.text)).collect();

    // Song themes: how many lines lean toward each model (strong-ish lines count more)
    let mut theme: HashMap<PropKind, f32> = HashMap::new();
    for ls in &scored {
        for (&k, &v) in &ls.scores {
            if v > 0.0 {
                *theme.entry(k).or_insert(0.0) += if v >= STRONG { 1.0 } else { 0.15 };
            }
        }
    }

    let mut chorus: HashMap<String, Option<PropKind>> = HashMap::new();
    let mut out = Vec::with_capacity(lines.len());
    for (li, ls) in scored.iter().enumerate() {
        let key = tokens_of(&lines[li].text).join(" ");
        let mut best: Option<(PropKind, f32)> = None;
        for (&k, &v) in &ls.scores {
            if v <= 0.0 {
                continue;
            }
            let boost = theme.get(&k).copied().unwrap_or(0.0).min(3.0) * 0.40;
            let total = v + boost;
            let better = match best {
                None => true,
                Some((bk, bv)) => total > bv + 1e-4 || ((total - bv).abs() <= 1e-4 && (k as u8) < (bk as u8)),
            };
            if better {
                best = Some((k, total));
            }
        }
        let mut pick = best.filter(|&(_, v)| v >= THRESHOLD).map(|(k, _)| k);
        if !key.is_empty() {
            match chorus.get(&key) {
                Some(&prev) => pick = prev,
                None => {
                    chorus.insert(key, pick);
                }
            }
        }
        out.push(pick.map(|k| {
            let wi = ls.trigger.get(&k).map(|t| t.0).unwrap_or(0);
            (k, wi.min(lines[li].words.len().saturating_sub(1)))
        }));
    }
    out
}

/// Single-line convenience (no song context).
#[cfg_attr(not(test), allow(dead_code))]
pub fn detect_prop_for_lyric(line_text: &str) -> Option<PropKind> {
    let words: Vec<crate::lyrics::LrcWord> = line_text
        .split_whitespace()
        .map(|t| crate::lyrics::LrcWord { text: t.into(), start: 0.0, end: 0.0, is_adlib: false })
        .collect();
    let line = crate::lyrics::LrcLine {
        time_sec: 0.0,
        text: line_text.into(),
        words,
        aligned: false,
        audio_matched: false,
    };
    analyze_song_props(std::slice::from_ref(&line))[0].map(|(k, _)| k)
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

/// Generates a crisp 3D wireframe mesh for any of the 52 props.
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
        // ── 16 more models ──────────────────────────────────────────────────
        PropKind::Snowflake => {
            for i in 0..6 {
                let a = (i as f32 / 6.0) * PI;
                let (sa, ca) = a.sin_cos();
                let tip = [ca * 0.98, sa * 0.98, 0.0];
                push_edge(&mut e, [-tip[0], -tip[1], 0.0], tip, true);
                for sgn in [-1.0f32, 1.0] {
                    let m = [ca * 0.58 * sgn, sa * 0.58 * sgn, 0.0];
                    let (sb, cb) = (a + 0.6).sin_cos();
                    let (sc, cc) = (a - 0.6).sin_cos();
                    push_edge(&mut e, m, [m[0] + cb * 0.26 * sgn, m[1] + sb * 0.26 * sgn, 0.0], false);
                    push_edge(&mut e, m, [m[0] + cc * 0.26 * sgn, m[1] + sc * 0.26 * sgn, 0.0], false);
                }
            }
            push_ring_xy(&mut e, 0.0, 0.0, 0.08, 0.22, 0.22, 6, true);
            push_ring_xy(&mut e, 0.0, 0.0, -0.08, 0.22, 0.22, 6, false);
        }
        PropKind::BrokenHeart => {
            let left: &[(f32, f32)] = &[
                (0.0, -0.25), (-0.36, -0.68), (-0.78, -0.52), (-0.82, -0.05),
                (-0.45, 0.42), (-0.08, 0.80), (0.06, 0.40), (-0.12, 0.10), (0.08, -0.12), (0.0, -0.25),
            ];
            let right: Vec<(f32, f32)> = left.iter().map(|&(x, y)| (-x + 0.22, y + 0.06)).collect();
            push_extruded_poly(&mut e, left, 0.16, true);
            push_extruded_poly(&mut e, &right, 0.16, false);
        }
        PropKind::Cloud => {
            for (cx, cy, r) in [(-0.52f32, 0.12f32, 0.34f32), (-0.10, -0.18, 0.46), (0.40, -0.02, 0.38), (0.72, 0.22, 0.24)] {
                push_ring_xy(&mut e, cx, cy, 0.16, r, r, 10, true);
                push_ring_xy(&mut e, cx, cy, -0.16, r * 0.9, r * 0.9, 8, false);
            }
            push_edge(&mut e, [-0.86, 0.34, 0.16], [0.96, 0.34, 0.16], true);
            for i in 0..4 {
                let x = -0.45 + i as f32 * 0.32;
                push_edge(&mut e, [x, 0.52, 0.0], [x - 0.10, 0.86, 0.0], false);
            }
        }
        PropKind::Phone => {
            push_box(&mut e, -0.46, 0.46, -0.92, 0.92, -0.06, 0.06, false);
            push_box(&mut e, -0.38, 0.38, -0.76, 0.72, 0.06, 0.07, true);
            push_ring_xy(&mut e, 0.0, 0.82, 0.07, 0.06, 0.06, 6, true);
            push_box(&mut e, -0.40, -0.12, -0.88, -0.58, -0.10, -0.06, false);
        }
        PropKind::Key => {
            push_ring_xy(&mut e, -0.52, 0.0, 0.08, 0.36, 0.36, 12, true);
            push_ring_xy(&mut e, -0.52, 0.0, -0.08, 0.36, 0.36, 12, false);
            push_ring_xy(&mut e, -0.52, 0.0, 0.08, 0.14, 0.14, 8, false);
            push_box(&mut e, -0.16, 0.96, -0.07, 0.07, -0.07, 0.07, true);
            push_box(&mut e, 0.56, 0.66, 0.07, 0.30, -0.06, 0.06, true);
            push_box(&mut e, 0.80, 0.92, 0.07, 0.24, -0.06, 0.06, true);
        }
        PropKind::Yacht => {
            let hull: &[(f32, f32)] = &[(-1.0, 0.10), (1.0, 0.10), (0.72, 0.48), (-0.82, 0.48), (-1.0, 0.10)];
            push_extruded_poly(&mut e, hull, 0.30, true);
            push_box(&mut e, -0.50, 0.40, -0.18, 0.10, -0.22, 0.22, false);
            push_box(&mut e, -0.30, 0.18, -0.40, -0.18, -0.16, 0.16, false);
            push_edge(&mut e, [0.05, -0.40, 0.0], [0.05, -0.98, 0.0], true);
            push_edge(&mut e, [0.05, -0.98, 0.0], [0.70, 0.04, 0.0], true);
        }
        PropKind::Pill => {
            for y in [-0.48f32, 0.0, 0.48] {
                push_ring_xz(&mut e, y, 0.34, 0.34, 10, 0.0, y == 0.0);
            }
            for i in 0..6 {
                let a = (i as f32 / 6.0) * 2.0 * PI;
                let (sa, ca) = a.sin_cos();
                push_edge(&mut e, [ca * 0.34, -0.48, sa * 0.34], [ca * 0.34, 0.48, sa * 0.34], i % 2 == 0);
                push_edge(&mut e, [ca * 0.34, -0.48, sa * 0.34], [0.0, -0.86, 0.0], false);
                push_edge(&mut e, [ca * 0.34, 0.48, sa * 0.34], [0.0, 0.86, 0.0], true);
            }
        }
        PropKind::Cross => {
            push_box(&mut e, -0.14, 0.14, -0.98, 0.98, -0.12, 0.12, true);
            push_box(&mut e, -0.64, 0.64, -0.52, -0.26, -0.12, 0.12, true);
        }
        PropKind::Eye => {
            let mut top = Vec::new();
            let mut bot = Vec::new();
            for i in 0..=12 {
                let u = i as f32 / 12.0 * 2.0 - 1.0;
                let h = (1.0 - u * u) * 0.52;
                top.push([u * 0.98, -h, 0.0]);
                bot.push([u * 0.98, h, 0.0]);
            }
            for w in top.windows(2) { push_edge(&mut e, w[0], w[1], true); }
            for w in bot.windows(2) { push_edge(&mut e, w[0], w[1], true); }
            push_ring_xy(&mut e, 0.0, 0.0, 0.05, 0.34, 0.34, 12, false);
            push_ring_xy(&mut e, 0.0, 0.0, 0.10, 0.14, 0.14, 8, true);
            for i in 0..5 {
                let x = -0.6 + i as f32 * 0.3;
                push_edge(&mut e, [x, -0.55 + x.abs() * 0.3, 0.0], [x * 1.15, -0.80 + x.abs() * 0.3, 0.0], false);
            }
        }
        PropKind::Dice => {
            push_box(&mut e, -0.62, 0.62, -0.62, 0.62, -0.62, 0.62, false);
            for (x, y) in [(0.0f32, 0.0f32), (-0.30, -0.30), (0.30, 0.30)] {
                push_ring_xy(&mut e, x, y, 0.63, 0.09, 0.09, 6, true);
            }
            for (x, y) in [(-0.30f32, -0.30f32), (0.30, 0.30), (-0.30, 0.30), (0.30, -0.30)] {
                push_ring_xy(&mut e, x, y, -0.63, 0.09, 0.09, 6, true);
            }
        }
        PropKind::MoneyBag => {
            let pts: &[(f32, f32)] = &[
                (-0.22, -0.52), (-0.62, -0.10), (-0.80, 0.40), (-0.58, 0.88), (0.58, 0.88),
                (0.80, 0.40), (0.62, -0.10), (0.22, -0.52), (-0.22, -0.52),
            ];
            push_extruded_poly(&mut e, pts, 0.36, false);
            push_edge(&mut e, [-0.22, -0.52, 0.0], [-0.36, -0.86, 0.0], true);
            push_edge(&mut e, [0.22, -0.52, 0.0], [0.36, -0.86, 0.0], true);
            push_edge(&mut e, [-0.36, -0.86, 0.0], [0.36, -0.86, 0.0], true);
            let z = 0.38;
            push_edge(&mut e, [0.0, 0.0, z], [0.0, 0.72, z], true);
            push_edge(&mut e, [0.18, 0.14, z], [-0.16, 0.14, z], true);
            push_edge(&mut e, [-0.16, 0.14, z], [-0.16, 0.36, z], true);
            push_edge(&mut e, [-0.16, 0.36, z], [0.16, 0.36, z], true);
            push_edge(&mut e, [0.16, 0.36, z], [0.16, 0.58, z], true);
            push_edge(&mut e, [0.16, 0.58, z], [-0.18, 0.58, z], true);
        }
        PropKind::Mountain => {
            let peaks = [([-1.0f32, 0.8f32], [-0.38f32, -0.62f32], [0.22f32, 0.8f32]), ([-0.18, 0.8], [0.42, -0.92], [1.0, 0.8])];
            for (a, b, c) in peaks {
                for z in [0.30f32, -0.30] {
                    push_edge(&mut e, [a[0], a[1], z], [b[0], b[1], 0.0], z > 0.0);
                    push_edge(&mut e, [b[0], b[1], 0.0], [c[0], c[1], z], z > 0.0);
                }
                push_edge(&mut e, [a[0], a[1], 0.30], [c[0], c[1], 0.30], false);
            }
            push_edge(&mut e, [0.22, -0.48, 0.1], [0.42, -0.56, 0.1], true);
            push_edge(&mut e, [0.42, -0.56, 0.1], [0.60, -0.44, 0.1], true);
        }
        PropKind::Tornado => {
            for i in 0..7 {
                let t = i as f32 / 6.0;
                let r = 0.12 + t * 0.82;
                push_ring_xz(&mut e, 0.92 - t * 1.84, r, r * 0.45, 12, 0.0, i % 2 == 0);
            }
            let mut prev = [0.12, 0.92, 0.0];
            for i in 1..=20 {
                let t = i as f32 / 20.0;
                let r = 0.12 + t * 0.82;
                let a = t * 5.0 * PI;
                let cur = [a.cos() * r, 0.92 - t * 1.84, a.sin() * r * 0.45];
                push_edge(&mut e, prev, cur, true);
                prev = cur;
            }
        }
        PropKind::Bomb => {
            push_ring_xy(&mut e, 0.0, 0.18, 0.0, 0.70, 0.70, 14, true);
            push_ring_xz(&mut e, 0.18, 0.70, 0.70, 12, 0.0, false);
            push_ring_xz(&mut e, 0.18, 0.70, 0.70, 12, PI * 0.5, false);
            push_box(&mut e, -0.16, 0.16, -0.72, -0.50, -0.16, 0.16, false);
            push_edge(&mut e, [0.0, -0.72, 0.0], [0.22, -0.92, 0.0], true);
            push_edge(&mut e, [0.22, -0.92, 0.0], [0.44, -0.86, 0.0], true);
            for i in 0..6 {
                let a = (i as f32 / 6.0) * 2.0 * PI;
                push_edge(&mut e, [0.44, -0.86, 0.0], [0.44 + a.cos() * 0.16, -0.86 + a.sin() * 0.16, 0.0], true);
            }
        }
        PropKind::Handcuffs => {
            for cx in [-0.48f32, 0.48] {
                push_ring_xy(&mut e, cx, 0.20, 0.08, 0.40, 0.40, 12, true);
                push_ring_xy(&mut e, cx, 0.20, -0.08, 0.40, 0.40, 12, false);
                push_ring_xy(&mut e, cx, 0.20, 0.08, 0.26, 0.26, 10, false);
            }
            let mut prev = [-0.10, -0.12, 0.0];
            for i in 1..=4 {
                let x = -0.10 + i as f32 * 0.05;
                let cur = [x, -0.26 - (i % 2) as f32 * 0.06, 0.0];
                push_edge(&mut e, prev, cur, true);
                prev = cur;
            }
            push_edge(&mut e, prev, [0.10, -0.12, 0.0], true);
        }
        PropKind::Ring => {
            push_ring_xz(&mut e, 0.30, 0.62, 0.62, 16, PI * 0.5, true);
            push_ring_xz(&mut e, 0.30, 0.50, 0.50, 14, PI * 0.5, false);
            let top = [0.0, -0.92, 0.0];
            let mid = [[0.26, -0.52, 0.0], [0.0, -0.52, 0.26], [-0.26, -0.52, 0.0], [0.0, -0.52, -0.26]];
            for i in 0..4 {
                let n = (i + 1) % 4;
                push_edge(&mut e, top, mid[i], true);
                push_edge(&mut e, mid[i], mid[n], true);
                push_edge(&mut e, mid[i], [0.0, -0.32, 0.0], false);
            }
        }
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_props_with_context_and_builds_all_3d_props() {
        assert_eq!(detect_prop_for_lyric("Bought her a brand new Chanel bag"), Some(PropKind::ChanelBag));
        assert_eq!(detect_prop_for_lyric("Rolex on my wrist"), Some(PropKind::WatchRolex));
        assert_eq!(detect_prop_for_lyric("Private jet taking off"), Some(PropKind::PrivateJet));
        assert_eq!(detect_prop_for_lyric("Alien from 2093"), Some(PropKind::AlienHead));
        assert_eq!(detect_prop_for_lyric("She ice cold to me"), Some(PropKind::Snowflake));
        assert_eq!(detect_prop_for_lyric("Ice on my neck"), Some(PropKind::Diamond));
        assert_eq!(detect_prop_for_lyric("I secured the bag"), Some(PropKind::MoneyBag));
        assert_eq!(detect_prop_for_lyric("You broke my heart"), Some(PropKind::BrokenHeart));
        assert_eq!(detect_prop_for_lyric("Shawty hit my phone"), Some(PropKind::Phone));
        // Generic filler shouldn't summon a model
        assert_eq!(detect_prop_for_lyric("Yeah I feel it now"), None);
        assert_eq!(detect_prop_for_lyric("Baby come and ride with me"), None);
        assert_eq!(detect_prop_for_lyric("Your girl gon pull up on me"), None);
        assert_eq!(detect_prop_for_lyric("Pull up in the Tonka"), Some(PropKind::SportsCar));
        for kind in PropKind::ALL {
            let edges = build_prop_edges(kind);
            assert!(
                edges.len() >= 10 && edges.len() <= 110,
                "prop {:?} had unexpected edge count {}",
                kind,
                edges.len()
            );
        }
    }
}
