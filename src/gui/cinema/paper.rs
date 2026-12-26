//! The workshop of the pasted-up scenes: what `xerox` and `poster` print on their threads
//! becomes pictures on the GPU, which a film then only has to lay down.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use gpui::film::{FilmCard, NOTES};
use gpui::{RenderImage, Window};

use super::canvas::{self, Cover, Layer, Moment, Press, Print, Said, Song, Sung};
use super::films::Cast;
use super::words::{Script, Token};
use super::{poster, xerox};

/// The most pixels a page is high; larger windows get it enlarged.
const TALL: f32 = 1620.;
/// Poses a new window size has to last before everything is printed again.
const STEADY: u32 = 8;
/// Characters of a script without spaces that share one piece of paper.
const CHUNK: usize = 4;

/// What the page is to show.
pub struct Scene<'a> {
    pub cast: Cast,
    /// The window in device pixels.
    pub size: [f32; 2],
    pub t: f64,
    pub cover: &'a Arc<Cover>,
    pub line: Option<usize>,
    pub leaving: Option<(usize, f64)>,
    /// How long the title card has been up.
    pub title: Option<f64>,
    pub shot: i64,
    pub knobs: [f32; 4],
}

/// One pose of the page.
#[derive(Default)]
pub struct Posed {
    pub cards: Vec<FilmCard>,
    pub text_box: Option<[f32; 4]>,
    pub notes: [f32; NOTES],
}

pub struct Desk {
    press: Press,
    song: Song,
    /// The script `song` was made from.
    key: Option<u64>,
    /// Letters none of our fonts have are looked for on a thread before anything is printed.
    letters: Arc<AtomicBool>,
    /// The page's size, and one that may become it.
    size: [f32; 2],
    asked: ([f32; 2], u32),
    plates: HashMap<(u64, Layer), (Weak<Print>, Arc<RenderImage>)>,
}

/// Emoji have colours instead of an outline to print.
fn is_emoji(c: char) -> bool {
    matches!(c as u32, 0x200D | 0x20E3 | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0xFE0E..=0xFE0F | 0x1F000..=0x1FAFF | 0xE0020..=0xE007F)
}

/// Words as they go on paper: characters of scripts without spaces stay together.
fn said(words: &[Token], accent: Option<usize>) -> Vec<Said> {
    let mut out: Vec<Said> = Vec::with_capacity(words.len());
    for (i, w) in words.iter().enumerate() {
        let text = w.text.replace(is_emoji, "");
        if text.trim().is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(last) if w.glued && last.text.chars().count() < CHUNK => {
                last.text.push_str(&text);
                last.end = w.end;
                last.accent |= accent == Some(i);
            }
            _ => out.push(Said { text, accent: accent == Some(i), start: w.start, end: w.end }),
        }
    }
    out
}

fn song(script: &Script, title: &str, artist: &str, len: f64) -> Song {
    let lines = script.leads.iter().enumerate().map(|(i, l)| Sung {
        start: l.words.first().map_or(l.start, |w| w.start.min(l.start)),
        out: script.out(i),
        hook: l.hook,
        words: said(&l.words, l.accent),
    });
    let backing = script.backing.iter().map(|p| Sung {
        start: p.words.first().map_or(p.start, |w| w.start),
        out: p.finish,
        hook: false,
        words: said(&p.words, None),
    });
    Song { title: title.to_string(), artist: artist.to_string(), len, lines: lines.collect(), backing: backing.collect() }
}

impl Desk {
    pub fn new() -> Self {
        let hands = std::thread::available_parallelism().map_or(2, |n| n.get() / 3).clamp(1, 3);
        Self {
            press: Press::new(hands),
            song: Song::default(),
            key: None,
            letters: Arc::new(AtomicBool::new(true)),
            size: [0.; 2],
            asked: ([0.; 2], 0),
            plates: HashMap::new(),
        }
    }

    /// The song the next poses are about; `key` changes whenever its words do.
    pub fn tell(&mut self, key: u64, script: &Script, title: &str, artist: &str, len: f64) {
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        self.song = song(script, title, artist, len);
        let mut text = format!("{title}{artist}{}{}", title.to_uppercase(), artist.to_uppercase());
        for word in self.song.lines.iter().chain(&self.song.backing).flat_map(|l| &l.words) {
            text.push_str(&word.text);
            text.push_str(&word.text.to_uppercase());
        }
        let known = canvas::is_known(&text);
        self.letters = Arc::new(AtomicBool::new(known));
        if !known {
            let done = self.letters.clone();
            let work = move || {
                canvas::look_up(&text);
                done.store(true, Ordering::Release);
            };
            if std::thread::Builder::new().name("cinema letters".into()).spawn(work).is_err() {
                self.letters.store(true, Ordering::Release);
            }
        }
    }

    /// Whether something asked for hasn't been printed yet, or the page is about to change its size.
    pub fn is_busy(&self) -> bool {
        !self.letters.load(Ordering::Acquire) || self.press.is_busy() || self.asked.0 != self.size
    }

    /// Sizes a page would have are only taken over once they stay, so dragging a window's edge
    /// doesn't print everything again for every pixel.
    fn settle(&mut self, size: [f32; 2]) {
        let tall = size[1].min(TALL).round().max(1.);
        let page = [(size[0] * tall / size[1].max(1.)).round().max(1.), tall];
        if self.asked.0 == page {
            self.asked.1 += 1;
        } else {
            self.asked = (page, 0);
        }
        if self.size[0] == 0. || self.asked.1 >= STEADY {
            self.size = page;
        }
    }

    /// Lays out the page for one moment, and has printed what comes next.
    pub fn pose(&mut self, scene: &Scene, window: &mut Window) -> Posed {
        self.settle(scene.size);
        self.press.turn();
        self.plates.retain(|_, (print, image)| {
            let used = print.strong_count() > 0;
            if !used {
                let _ = window.drop_image(image.clone());
            }
            used
        });
        if !self.letters.load(Ordering::Acquire) {
            return Posed::default();
        }
        let [w, h] = self.size;
        let voices = self.song.backing.iter().enumerate().filter(|(_, b)| b.start <= scene.t && scene.t < b.out);
        let moment = Moment {
            w,
            h,
            t: scene.t,
            song: &self.song,
            cover: scene.cover,
            line: scene.line,
            leaving: scene.leaving,
            backing: voices.map(|(i, _)| i).collect(),
            title: scene.title,
            shot: scene.shot,
            knobs: scene.knobs,
        };
        let paste = match scene.cast {
            Cast::Posters => poster::paint(&moment, &mut self.press),
            _ => xerox::paint(&moment, &mut self.press),
        };
        let (kx, ky) = (scene.size[0] / w, scene.size[1] / h);
        let cards = paste
            .pieces
            .iter()
            .filter_map(|piece| {
                let image = match self.plates.get(&(piece.print.id, piece.layer)) {
                    Some((_, image)) => image.clone(),
                    None => {
                        let pixels = piece.print.take(piece.layer)?;
                        let (w, h) = (pixels.width(), pixels.height());
                        let image = image::RgbaImage::from_raw(w, h, pixels.take())?;
                        let image = Arc::new(RenderImage::new(vec![image::Frame::new(image)]));
                        self.plates.insert((piece.print.id, piece.layer), (Arc::downgrade(&piece.print), image.clone()));
                        image
                    }
                };
                let [a, b, c, d, e, f] = piece.at;
                Some(FilmCard { image, place: piece.print.place(piece.layer), turn: [a * kx, b * ky, c * kx, d * ky, e * kx, f * ky], alpha: piece.alpha })
            })
            .collect();
        Posed { cards, text_box: paste.text_box, notes: paste.notes }
    }

    /// Frees the pictures.
    pub fn close(self, window: &mut Window) {
        for (_, image) in self.plates.into_values() {
            let _ = window.drop_image(image);
        }
        poster::forget();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn characters_without_spaces_share_their_paper() {
        let token = |text: &str, glued| Token { text: text.into(), start: 0., end: 1., glued };
        let words = [token("夜", false), token("に", true), token("駆", true), token("け", true), token("る", true), token("yeah", false)];
        let out = said(&words, Some(4));
        let texts: Vec<&str> = out.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(texts, ["夜に駆け", "る", "yeah"]);
        assert!(!out[0].accent && out[1].accent);
    }

    #[test]
    fn emoji_get_no_paper() {
        let token = |text: &str| Token { text: text.into(), start: 0., end: 1., glued: false };
        let out = said(&[token("love"), token("🔥"), token("you❤️"), token("👨‍👩‍👧")], Some(2));
        assert_eq!(out.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(), ["love", "you"]);
        assert!(!out[0].accent && out[1].accent);
    }
}
