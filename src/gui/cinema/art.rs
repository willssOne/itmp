//! What Cinema films: a song's cover (sharp and melted), its colours, and the spots in it
//! worth a close-up. Made off the UI thread and freed when Cinema is done with them.

use std::sync::Arc;

use gpui::{Context, RenderImage, Window};
use image::RgbaImage;

use super::super::Player;
use super::canvas::{circle, Canvas, Cover, Ink};
use crate::App as Engine;

/// Covers larger than this are shrunk first.
const MAX_PX: u32 = 1024;
/// Songs kept ready: the one playing, the one fading out and the next one.
const KEEP: usize = 3;
/// The most pixels of a cover that is printed on paper.
const COVER_PX: u32 = 768;

type Palette = [[f32; 3]; gpui::stage::COLORS];

pub struct Art {
    pub image: Option<Arc<RenderImage>>,
    pub soft: Option<Arc<RenderImage>>,
    /// Linear RGB, the most striking colour first.
    pub palette: Palette,
    /// Interesting spots in the cover, 0..=1 from its top left.
    pub points: Vec<[f32; 2]>,
    /// The cover for scenes made of paper.
    pub cover: Arc<Cover>,
}

impl Art {
    /// Colours alone, for songs without a cover.
    pub fn plain(seed: u32, dye: &str) -> Self {
        let turn = (seed % 360) as f32 / 360.;
        let tone = |h: f32, l: f32| lab_to_linear(lab(l, 0.13, h * std::f32::consts::TAU));
        let palette = [tone(turn, 0.68), tone(turn + 0.12, 0.6), tone(turn + 0.55, 0.62), tone(turn + 0.45, 0.42), tone(turn + 0.05, 0.3)];
        let bytes = |v: f32| (v.clamp(0., 1.).powf(1. / 2.2) * 255.).round() as u8;
        let palette = palette.map(|c| recoloured(c.map(bytes), dye).map(|v| (v as f32 / 255.).powf(2.2)));
        let cover = Arc::new(Cover { id: seed as u64, image: poster(&palette), palette });
        Self { image: None, soft: None, palette, points: vec![[0.5, 0.5]], cover }
    }

    /// The leading colour, light enough for text.
    pub fn tint(&self) -> gpui::Hsla {
        let [r, g, b] = self.palette[0].map(|v| v.clamp(0., 1.).powf(1. / 2.2));
        let c: gpui::Hsla = gpui::Rgba { r, g, b, a: 1. }.into();
        gpui::hsla(c.h, (c.s * 0.95).min(0.9), c.l.max(0.74).min(0.86), 1.)
    }
}

/// A record sleeve for a song without one: a sun over its colours.
fn poster(palette: &Palette) -> tiny_skia::Pixmap {
    const SIZE: f32 = 320.;
    let ink = |i: usize| {
        let [r, g, b] = palette[i].map(|v| (v.clamp(0., 1.).powf(1. / 2.2) * 255.).round() as u8);
        Ink(r, g, b, 1.)
    };
    let mut c = Canvas::new(SIZE, SIZE);
    c.rect(0., 0., SIZE, SIZE, ink(4));
    for (i, colour) in [2, 3, 1].into_iter().enumerate() {
        let y = SIZE * (0.62 + 0.13 * i as f32);
        c.rect(0., y, SIZE, SIZE - y, ink(colour));
    }
    c.fill(circle(SIZE * 0.5, SIZE * 0.44, SIZE * 0.27), ink(0));
    c.done()
}

/// A square of the cover's middle, for painters.
fn square(img: &RgbaImage) -> Option<tiny_skia::Pixmap> {
    use image::imageops::{crop_imm, resize, FilterType};
    let side = img.width().min(img.height());
    let cut = crop_imm(img, (img.width() - side) / 2, (img.height() - side) / 2, side, side).to_image();
    let mut cut = if side > COVER_PX { resize(&cut, COVER_PX, COVER_PX, FilterType::Triangle) } else { cut };
    cut.pixels_mut().for_each(|p| p.0[3] = 255);
    let size = tiny_skia::IntSize::from_wh(cut.width(), cut.height())?;
    tiny_skia::Pixmap::from_vec(cut.into_raw(), size)
}

#[derive(Default)]
pub struct ArtStore {
    ready: Vec<(String, Arc<Art>)>,
    loading: Option<String>,
    /// Pictures no longer needed, waiting for a window to free them from the atlas.
    stale: Vec<Arc<Art>>,
}

impl ArtStore {
    pub fn get(&mut self, file: &str) -> Option<Arc<Art>> {
        let at = self.ready.iter().position(|(f, _)| f == file)?;
        // Most recently used last.
        let item = self.ready.remove(at);
        let art = item.1.clone();
        self.ready.push(item);
        Some(art)
    }

    pub fn has(&self, file: &str) -> bool {
        self.ready.iter().any(|(f, _)| f == file)
    }

    fn put(&mut self, file: String, art: Art) {
        self.ready.retain(|(f, _)| *f != file);
        self.ready.push((file, Arc::new(art)));
        while self.ready.len() > KEEP {
            self.stale.push(self.ready.remove(0).1);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.ready.is_empty() && self.stale.is_empty()
    }

    pub fn clear(&mut self) {
        self.stale.extend(self.ready.drain(..).map(|(_, a)| a));
    }

    /// Frees pictures nothing shows any more.
    pub fn sweep(&mut self, window: &mut Window) {
        self.stale.retain(|art| {
            if Arc::strong_count(art) > 1 {
                return true;
            }
            for image in [&art.image, &art.soft].into_iter().flatten() {
                let _ = window.drop_image(image.clone());
            }
            false
        });
    }
}

impl Player {
    /// Starts loading a song's art, dyed in one of [`super::tune::COLORS`], unless it's here or on its way.
    pub(in crate::gui) fn load_cine_art(&mut self, file: &str, dye: &'static str, cx: &mut Context<Self>) {
        let key = art_key(&self.eng, file, dye);
        let store = &mut self.cine.arts;
        if file.is_empty() || store.has(&key) || store.loading.is_some() {
            return;
        }
        store.loading = Some(key.clone());
        let cover = cover_path(&self.eng, file);
        let work = cx.background_executor().spawn(async move { cover.as_deref().and_then(|c| load(c, dye)) });
        cx.spawn(async move |this, cx| {
            let art = work.await;
            let _ = this.update(cx, |p, cx| {
                p.cine.arts.loading = None;
                let art = art.unwrap_or_else(|| Art::plain(super::words::hash(key.split('\n').next().unwrap_or_default()) as u32, dye));
                p.cine.arts.put(key, art);
                p.notify_root(cx);
            });
        })
        .detach();
    }
}

/// What a song's art is kept under: its cover, which it may share with its whole album.
pub fn art_key(eng: &Engine, file: &str, dye: &str) -> String {
    let own = eng.lib.entries.get(file).and_then(|e| e.cover.clone()).unwrap_or_else(|| file.to_string());
    if dye.is_empty() { own } else { format!("{own}\n{dye}") }
}

fn cover_path(eng: &Engine, file: &str) -> Option<std::path::PathBuf> {
    let cover = eng.lib.entries.get(file)?.cover.as_ref()?;
    Some(eng.dir.join(cover))
}

fn load(path: &std::path::Path, dye: &str) -> Option<Art> {
    use image::imageops::{blur, resize, FilterType};
    let img = crate::art::open_image(path)?;
    let img = if img.width().max(img.height()) > MAX_PX { img.resize(MAX_PX, MAX_PX, FilterType::Lanczos3) } else { img };
    let mut sharp = img.to_rgba8();
    dyed(&mut sharp, dye);
    // Melted in two steps, so no blocks survive the enlargement.
    let small = blur(&resize(&sharp, 48, 48, FilterType::Triangle), 1.8);
    let soft = blur(&resize(&small, 192, 192, FilterType::CatmullRom), 2.6);
    // Sharp enough that small, strong colours keep their say.
    let study = resize(&resize(&sharp, 192, 192, FilterType::Lanczos3), GRID as u32, GRID as u32, FilterType::Lanczos3);
    let labs: Vec<[f32; 3]> = study.pixels().map(|p| to_lab([p[0], p[1], p[2]])).collect();
    let palette = palette(&labs);
    let id = super::words::hash(&format!("{}{dye}", path.to_string_lossy()));
    let cover = Arc::new(Cover { id, image: square(&sharp).unwrap_or_else(|| poster(&palette)), palette });
    Some(Art { palette, points: points(&labs), image: Some(texture(sharp)), soft: Some(texture(soft)), cover })
}

/// Changes a cover's colours the way [`super::tune::COLORS`] names them; its light and dark stay where they are.
fn dyed(img: &mut RgbaImage, dye: &str) {
    if dye.is_empty() {
        return;
    }
    // Neighbouring pixels are often the same.
    let mut last = ([0u8; 3], recoloured([0; 3], dye));
    for p in img.pixels_mut() {
        let rgb = [p[0], p[1], p[2]];
        if last.0 != rgb {
            last = (rgb, recoloured(rgb, dye));
        }
        p.0[..3].copy_from_slice(&last.1);
    }
}

fn recoloured(rgb: [u8; 3], dye: &str) -> [u8; 3] {
    use std::f32::consts::PI;
    let c = to_lab(rgb);
    let (l, own, h) = (c[0], chroma(&c), hue(&c));
    let to = match dye {
        "" => return rgb,
        "negative" => return rgb.map(|v| 255 - v),
        "red" => 0.45f32,
        "orange" => 0.95,
        "gold" => 1.5,
        "green" => 2.5,
        "teal" => 3.35,
        "ice" => 4.05,
        "blue" => 4.6,
        "violet" => 5.1,
        "pink" => 6.1,
        _ => 0.,
    };
    let new = match dye {
        "vivid" => lab(l, (own * 1.55).min(0.32), h),
        "mono" => lab(l, 0., 0.),
        "opposite" => lab(l, own, h + PI),
        // One colour, with what is left of the others as shades of it.
        _ => {
            let full = 0.17 * (4. * l * (1. - l)).clamp(0., 1.).powf(0.7) * if dye == "ice" { 0.6 } else { 1. };
            lab(l, full.max(own * 0.8), to + 0.32 * (h - to).sin() * (own / 0.1).min(1.))
        }
    };
    lab_to_linear(new).map(|v| (v.powf(1. / 2.2) * 255.).round() as u8)
}

/// GPUI draws BGRA.
fn texture(mut img: RgbaImage) -> Arc<RenderImage> {
    for p in img.pixels_mut() {
        p.0.swap(0, 2);
        p.0[3] = 255;
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(img)]))
}

// --- colour --- //

const GRID: usize = 48;

fn to_lab(rgb: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|v| (v as f32 / 255.).powf(2.2));
    let l = (0.4122 * r + 0.5363 * g + 0.0514 * b).cbrt();
    let m = (0.2119 * r + 0.6807 * g + 0.1074 * b).cbrt();
    let s = (0.0883 * r + 0.2817 * g + 0.6300 * b).cbrt();
    [0.2105 * l + 0.7936 * m - 0.0041 * s, 1.9780 * l - 2.4286 * m + 0.4506 * s, 0.0259 * l + 0.7828 * m - 0.8087 * s]
}

fn lab(l: f32, chroma: f32, hue: f32) -> [f32; 3] {
    [l, chroma * hue.cos(), chroma * hue.sin()]
}

fn lab_to_linear([l, a, b]: [f32; 3]) -> [f32; 3] {
    let x = (l + 0.3963 * a + 0.2158 * b).powi(3);
    let y = (l - 0.1056 * a - 0.0639 * b).powi(3);
    let z = (l - 0.0895 * a - 1.2915 * b).powi(3);
    [4.0767 * x - 3.3077 * y + 0.2310 * z, -1.2685 * x + 2.6098 * y - 0.3413 * z, -0.0042 * x - 0.7034 * y + 1.7076 * z]
        .map(|v| v.clamp(0., 1.))
}

fn chroma(c: &[f32; 3]) -> f32 {
    c[1].hypot(c[2])
}

fn hue(c: &[f32; 3]) -> f32 {
    c[2].atan2(c[1])
}

fn apart(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    ((a[0] - b[0]) * 0.7).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

/// Five colours a scene can be lit with: grouped from the cover, the most striking first, kept
/// far enough apart and bright enough to glow.
fn palette(labs: &[[f32; 3]]) -> Palette {
    const K: usize = 7;
    let mut mid: Vec<[f32; 3]> = vec![labs[labs.len() / 2]];
    while mid.len() < K {
        let far = labs.iter().copied().max_by(|a, b| {
            let d = |p: &[f32; 3]| mid.iter().map(|m| apart(p, m)).fold(f32::MAX, f32::min);
            d(a).total_cmp(&d(b))
        });
        mid.push(far.unwrap_or([0.5, 0., 0.]));
    }
    let mut size = [0f32; K];
    for _ in 0..10 {
        let mut sum = [[0f32; 4]; K];
        for p in labs {
            let near = (0..K).min_by(|&a, &b| apart(p, &mid[a]).total_cmp(&apart(p, &mid[b]))).unwrap_or(0);
            for i in 0..3 {
                sum[near][i] += p[i];
            }
            sum[near][3] += 1.;
        }
        for k in 0..K {
            size[k] = sum[k][3] / labs.len() as f32;
            if sum[k][3] > 0. {
                mid[k] = [0, 1, 2].map(|i| sum[k][i] / sum[k][3]);
            }
        }
    }
    let score = |k: usize| size[k].powf(0.45) * (chroma(&mid[k]) + 0.02) * (0.4 + mid[k][0]);
    let mut order: Vec<usize> = (0..K).filter(|&k| size[k] > 0.004).collect();
    order.sort_by(|&a, &b| score(b).total_cmp(&score(a)));
    let mut out: Vec<[f32; 3]> = Vec::new();
    for k in order {
        if out.iter().all(|c| apart(c, &mid[k]) > 0.0035) {
            out.push(mid[k]);
        }
    }
    // Lights need more colour than paper: muted covers are brought up, all by the same measure.
    let strongest = out.iter().map(chroma).fold(0., f32::max);
    let grey = strongest < 0.022;
    if !grey {
        let k = (0.135 / strongest).clamp(1., 3.);
        out.iter_mut().for_each(|c| (c[1], c[2]) = (c[1] * k, c[2] * k));
    }
    let lead = out.first().copied().unwrap_or([0.7, 0., 0.]);
    if grey {
        // Black and white covers are lit like a film set: warm from one side, cool from the other.
        out.truncate(1);
        out.extend([lab(0.74, 0.10, 1.05), lab(0.62, 0.11, 4.35), lab(0.45, 0.06, 4.5), lab(0.4, 0.05, 0.9)]);
    }
    // A cover in one colour still gets some play: its neighbours on the wheel.
    let turns = [0.55f32, -0.6, 1.1, -0.25];
    for t in turns {
        if out.len() >= gpui::stage::COLORS {
            break;
        }
        out.push(lab((lead[0] + t * 0.12).clamp(0.35, 0.85), chroma(&lead) * 0.9, hue(&lead) + t));
    }
    let close = |a: &[f32; 3], b: &[f32; 3]| {
        let d = (hue(a) - hue(b)).rem_euclid(std::f32::consts::TAU);
        d.min(std::f32::consts::TAU - d) < 0.3
    };
    if !grey && close(&out[0], &out[1]) && close(&out[0], &out[2]) {
        let c = chroma(&lead);
        out[1] = lab(out[1][0], c.max(chroma(&out[1])), hue(&lead) + 0.6);
        out[2] = lab(out[2][0], c.max(chroma(&out[2])), hue(&lead) - 0.75);
    }
    // Lights are bright; the last two stay deep for shadows and skies.
    let floor = [0.68, 0.62, 0.62, 0.34, 0.3];
    let ceil = [0.86, 0.84, 0.84, 0.62, 0.55];
    std::array::from_fn(|i| {
        let c = out[i];
        lab_to_linear([c[0].clamp(floor[i], ceil[i]), c[1], c[2]])
    })
}

/// Up to four spots with the most going on: faces, objects and lettering beat empty walls.
fn points(labs: &[[f32; 3]]) -> Vec<[f32; 2]> {
    let at = |x: usize, y: usize| labs[y * GRID + x];
    let mut busy = vec![0f32; GRID * GRID];
    for y in 1..GRID - 1 {
        for x in 1..GRID - 1 {
            let c = at(x, y);
            busy[y * GRID + x] = apart(&at(x + 1, y), &at(x - 1, y)).sqrt() + apart(&at(x, y + 1), &at(x, y - 1)).sqrt() + 0.5 * chroma(&c);
        }
    }
    const R: usize = 5;
    let mut spots: Vec<(f32, usize, usize)> = Vec::new();
    for y in (R + 4..GRID - R - 4).step_by(2) {
        for x in (R + 4..GRID - R - 4).step_by(2) {
            let sum: f32 = (y - R..=y + R).map(|j| busy[j * GRID + x - R..=j * GRID + x + R].iter().sum::<f32>()).sum();
            spots.push((sum, x, y));
        }
    }
    spots.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<[f32; 2]> = Vec::new();
    for (_, x, y) in spots {
        let p = [x as f32 / GRID as f32, y as f32 / GRID as f32];
        if out.iter().all(|q| (p[0] - q[0]).hypot(p[1] - q[1]) > 0.24) {
            out.push(p);
        }
        if out.len() == 4 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(f: impl Fn(usize, usize) -> [u8; 3]) -> Vec<[f32; 3]> {
        (0..GRID * GRID).map(|i| to_lab(f(i % GRID, i / GRID))).collect()
    }

    #[test]
    fn colours_survive_the_round_trip() {
        for rgb in [[255, 0, 0], [12, 200, 90], [128, 128, 128]] {
            let back = lab_to_linear(to_lab(rgb));
            for i in 0..3 {
                assert!((back[i] - (rgb[i] as f32 / 255.).powf(2.2)).abs() < 0.02, "{rgb:?} {back:?}");
            }
        }
    }

    #[test]
    fn dyes_keep_the_light_and_change_the_colour() {
        let grey = RgbaImage::from_pixel(1, 1, image::Rgba([120, 120, 120, 255]));
        let teal = RgbaImage::from_pixel(1, 1, image::Rgba([20, 150, 140, 255]));
        let with = |img: &RgbaImage, dye: &str| {
            let mut img = img.clone();
            dyed(&mut img, dye);
            let p = img.get_pixel(0, 0);
            [p[0], p[1], p[2]]
        };
        assert_eq!(with(&teal, ""), [20, 150, 140]);
        assert_eq!(with(&teal, "negative"), [235, 105, 115]);
        let mono = with(&teal, "mono");
        assert!(mono[0].abs_diff(mono[1]) < 4 && mono[1].abs_diff(mono[2]) < 4, "{mono:?}");
        for img in [&grey, &teal] {
            let (red, green, blue) = (with(img, "red"), with(img, "green"), with(img, "blue"));
            assert!(red[0] > red[1] && red[0] > red[2], "{red:?}");
            assert!(green[1] > green[0] && green[1] > green[2], "{green:?}");
            assert!(blue[2] > blue[0] && blue[2] > blue[1], "{blue:?}");
            let light = |c: [u8; 3]| to_lab(c)[0];
            let p = img.get_pixel(0, 0);
            assert!((light(red) - light([p[0], p[1], p[2]])).abs() < 0.08);
        }
    }

    #[test]
    fn a_small_red_shape_leads_a_grey_cover() {
        let p = palette(&picture(|x, y| if x > 30 && y > 30 { [220, 20, 30] } else { [90, 92, 95] }));
        assert!(p[0][0] > 3. * p[0][1], "{p:?}");
    }

    #[test]
    fn one_colour_covers_still_give_five_bright_and_deep_tones() {
        for rgb in [[0, 0, 0], [255, 255, 255], [20, 40, 200]] {
            let p = palette(&picture(|_, _| rgb));
            assert!(p.iter().flatten().all(|v| v.is_finite()));
            assert!(p[0].iter().copied().fold(0., f32::max) > 0.2, "{p:?}");
        }
    }

    #[test]
    fn close_ups_look_at_the_busy_corner() {
        let p = points(&picture(|x, y| if x > 28 && y > 28 && (x + y) % 2 == 0 { [255, 255, 255] } else { [10, 10, 10] }));
        assert!(!p.is_empty() && p[0][0] > 0.5 && p[0][1] > 0.5, "{p:?}");
    }
}
