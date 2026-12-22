//! Custom playlist covers: the tile on a playlist's page, the editor sheet (pick an image, GIF
//! or video; choose where the loop starts, how long it runs, its speed, crop…), and painting
//! moving covers.
//!
//! A moving cover is never drawn with `img()` inside the cached main pane: GPUI's animated
//! images redraw their whole view (and every view above it) each frame. The page only records
//! where the cover sits ([`Player::cover_slot`]); the root paints its frames there, and wakes
//! itself once per frame of the animation.

use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    canvas, div, hsla, img, prelude::*, px, AnyElement, Bounds, ContentMask, Context, Div, ExternalPaths, MouseButton,
    MouseMoveEvent, MouseUpEvent, ObjectFit, Pixels, RenderImage, SharedString, Window,
};

use super::{pop_in, style::*, Player};
use crate::plcover::{self, PlaylistCover, FPS_CHOICES, MIN_LENGTH};

/// A slider in the cover editor.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Knob {
    Start,
    Length,
    Speed,
    Zoom,
    FocusX,
    FocusY,
    Radius,
}

impl Knob {
    const ALL: [Knob; 7] = [Knob::Start, Knob::Length, Knob::Speed, Knob::Zoom, Knob::FocusX, Knob::FocusY, Knob::Radius];

    fn ix(self) -> usize {
        Self::ALL.iter().position(|k| *k == self).unwrap_or(0)
    }
}

/// Where the root should paint a moving cover: the animation file, the tile's bounds and clip,
/// and its corner radius.
pub type CoverSlot = Rc<RefCell<Option<(PathBuf, Bounds<Pixels>, ContentMask<Pixels>, f32)>>>;

pub struct CoverEditor {
    pl: usize,
    /// The cover being made; `None` until a file is picked.
    draft: Option<PlaylistCover>,
    /// Length of the GIF / video in seconds.
    duration: Option<f64>,
    /// The latest rendered preview (its files are `preview-*` in the covers folder).
    preview: Option<PlaylistCover>,
    /// `rev` the preview was rendered from.
    preview_rev: u64,
    /// Bumped by every change that needs a new render.
    rev: u64,
    rendering: bool,
    saving: bool,
    error: Option<String>,
    drag: Option<Knob>,
    bars: Vec<Rc<Cell<Bounds<Pixels>>>>,
    epoch: usize,
}

/// Playlist `pl`, called `name`. An edit may read a newer library from disk, where it can have
/// moved: then the name finds it.
fn playlist_at<'a>(lib: &'a mut crate::cache::Library, pl: usize, name: &str) -> Option<&'a mut crate::cache::Playlist> {
    let at = match lib.playlists.get(pl) {
        Some(p) if p.name == name => pl,
        _ => lib.playlists.iter().position(|p| p.name == name)?,
    };
    lib.playlists.get_mut(at)
}

/// The frame of `data` to show `t` into its loop, and how long until the next one.
fn frame_at(data: &RenderImage, t: Duration) -> (usize, Duration) {
    let n = data.frame_count();
    if n <= 1 {
        return (0, Duration::MAX);
    }
    let delays: Vec<Duration> = (0..n).map(|i| Duration::from(data.delay(i)).max(Duration::from_millis(20))).collect();
    let total: Duration = delays.iter().sum();
    let mut at = Duration::from_nanos((t.as_nanos() % total.as_nanos().max(1)) as u64);
    for (i, d) in delays.iter().enumerate() {
        if at < *d {
            return (i, *d - at);
        }
        at -= *d;
    }
    (0, delays[0])
}

fn now_millis() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

fn fmt_secs(s: f64) -> String {
    if s >= 60. {
        format!("{}:{:04.1}", (s / 60.).floor() as u64, s % 60.)
    } else {
        format!("{s:.1} s")
    }
}

impl Player {
    pub(super) fn covers_dir(&self) -> PathBuf {
        plcover::covers_dir(&self.eng.dir)
    }

    /// The poster of playlist `i`'s custom cover, for small covers (the sidebar).
    pub(super) fn playlist_poster(&self, i: usize) -> Option<PathBuf> {
        let c = self.eng.lib.playlists.get(i)?.cover.as_ref()?;
        (!c.poster.is_empty()).then(|| self.covers_dir().join(&c.poster))
    }

    /// Loads (or starts loading) a rendered cover image; `None` until it's ready. Goes through the
    /// app's image cache, which frees the frames (up to 95 MB) once the cover isn't shown.
    fn cover_image(&self, path: &Path, window: &mut Window, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        let res = gpui::Resource::Path(Arc::from(path));
        self.images.update(cx, |images, cx| gpui::ImageCache::load(images, &res, window, cx))?.ok()
    }

    /// Asks the root to draw again when the animation reaches its next frame.
    fn wake_for_cover(&self, wait: Duration, cx: &mut Context<Self>) {
        if wait == Duration::MAX {
            return;
        }
        let now = Instant::now();
        let due = now + wait;
        if self.cover_wake.get().is_some_and(|at| at > now && at <= due + Duration::from_millis(4)) {
            return;
        }
        self.cover_wake.set(Some(due));
        let ticker = self.panes.as_ref().map(|p| p.ticker.entity_id());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = cx.update(|cx| match ticker {
                Some(id) => cx.notify(id),
                None => {
                    let _ = this.update(cx, |_, cx| cx.notify());
                }
            });
        })
        .detach();
    }

    /// The cover at the top of playlist `i`'s page. Clicking it opens the editor. A pencil badge
    /// shows at all times, so the cover can be changed without hovering.
    pub(super) fn playlist_cover_tile(&mut self, i: usize, side: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let cover = self.eng.lib.playlists.get(i).and_then(|p| p.cover.clone());
        let dir = self.covers_dir();
        let radius = cover.as_ref().map_or(10., |c| c.radius);
        let art = self.playlist_art(i, side, true);
        let anim = cover.as_ref().filter(|c| c.moving() && !c.anim.is_empty()).map(|c| dir.join(&c.anim));
        let slot = self.cover_slot.clone();
        let ticker = self.panes.as_ref().map(|p| p.ticker.entity_id());
        div()
            .id(("pl-cover", i))
            .group("pl-cover")
            .relative()
            .flex_none()
            .size(px(side))
            .rounded(px(radius))
            .overflow_hidden()
            .bg(hsla(0., 0., 1., 0.07))
            .cursor_pointer()
            .shadow_lg()
            .child(art)
            .when_some(anim, |d, anim| {
                // Recorded each time the page lays out; the root paints the frames here.
                d.child(
                    canvas(
                        move |b, window, _| {
                            let fresh = slot.borrow().as_ref().is_none_or(|s| s.0 != anim);
                            *slot.borrow_mut() = Some((anim, b, window.content_mask(), radius));
                            // The root starts painting it on its next frame.
                            if let (true, Some(id)) = (fresh, ticker) {
                                window.on_next_frame(move |_, cx| cx.notify(id));
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(4.))
                    .bg(hsla(0., 0., 0., 0.5))
                    .opacity(0.)
                    .group_hover("pl-cover", |s| s.opacity(1.))
                    .child(icon("palette").size(px(20.)).text_color(hsla(0., 0., 1., 1.)))
                    .child(div().text_size(px(11.5)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(hsla(0., 0., 1., 1.)).child("Edit Cover")),
            )
            .child(
                div()
                    .absolute()
                    .right(px(7.))
                    .bottom(px(7.))
                    .size(px(26.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(hsla(0., 0., 0., 0.58))
                    .border_1()
                    .border_color(hsla(0., 0., 1., 0.16))
                    .child(icon("pencil").size(px(13.)).text_color(hsla(0., 0., 1., 0.95))),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.open_cover_editor(i, cx)))
    }

    /// Takes playlist `pi`'s cover off and deletes its files.
    pub(super) fn remove_playlist_cover(&mut self, pi: usize) {
        let dir = self.covers_dir();
        let old = self.eng.edit(|lib| lib.playlists.get_mut(pi).and_then(|p| p.cover.take()));
        if let Some(old) = old {
            plcover::remove_files(&old, &dir);
        }
        self.eng.set_notice("Cover removed");
    }

    /// Paints the moving cover the playlist page asked for (see [`Player::playlist_cover_tile`]).
    /// Lives in the root, above the panes and below the overlays.
    pub(super) fn cover_painter(&mut self, hidden: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let on_playlist = self.page == super::browse::Page::Engine && matches!(self.eng.view, crate::View::Playlist(_));
        if hidden || !on_playlist {
            return div().into_any_element();
        }
        let Some(path) = self.cover_slot.borrow().as_ref().map(|s| s.0.clone()) else { return div().into_any_element() };
        let Some(data) = self.cover_image(&path, window, cx) else { return div().into_any_element() };
        let (frame, wait) = frame_at(&data, self.started.elapsed());
        if !window.is_occluded() {
            self.wake_for_cover(wait, cx);
        }
        let slot = self.cover_slot.clone();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                // Read here, after this frame's layout, so the cover moves with the page as it scrolls.
                let Some((p, bounds, mask, radius)) = slot.borrow().clone() else { return };
                if p != path {
                    return;
                }
                window.with_content_mask(Some(mask), |window| {
                    let _ = window.paint_image(bounds, gpui::Corners::all(px(radius)), data, frame, false);
                });
            },
        )
        .absolute()
        .size_0()
        .into_any_element()
    }

    // ----- editor -----------------------------------------------------------

    pub(super) fn open_cover_editor(&mut self, pl: usize, cx: &mut Context<Self>) {
        let Some(p) = self.eng.lib.playlists.get(pl) else { return };
        self.popover = None;
        self.ctx_menu = None;
        self.modal_epoch += 1;
        plcover::remove_previews(&self.covers_dir());
        let draft = p.cover.clone();
        let duration = None;
        self.cover_ed = Some(CoverEditor {
            pl,
            preview: draft.clone(),
            preview_rev: 0,
            draft: draft.clone(),
            duration,
            rev: 0,
            rendering: false,
            saving: false,
            error: None,
            drag: None,
            bars: Knob::ALL.iter().map(|_| Rc::new(Cell::new(Bounds::default()))).collect(),
            epoch: self.modal_epoch,
        });
        // The length of the source is needed for the loop sliders.
        if let Some(src) = draft.filter(|d| d.animated).map(|d| PathBuf::from(d.source)) {
            cx.spawn(async move |this, cx| {
                let dur = cx.background_executor().spawn(async move { plcover::probe_duration(&src) }).await;
                let _ = this.update(cx, |p, cx| {
                    if let Some(e) = p.cover_ed.as_mut() {
                        e.duration = dur;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// Closes the editor, deleting a preview that wasn't saved.
    pub(super) fn close_cover_editor(&mut self, cx: &mut Context<Self>) {
        if let Some(e) = self.cover_ed.take() {
            if let Some(p) = e.preview.filter(|p| p.poster.starts_with("preview-")) {
                plcover::remove_files(&p, &self.covers_dir());
            }
        }
        cx.notify();
    }

    /// Asks for an .lrc file and gives it to `file`.
    pub(super) fn pick_lyrics(&mut self, file: &str, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import Lyrics".into()),
        });
        let file = file.to_string();
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(p) = paths.into_iter().next() {
                    let _ = this.update(cx, |this, cx| {
                        this.eng.import_lyrics(&file, &p);
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn cover_pick_file(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose Cover".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(p) = paths.into_iter().next() {
                    let _ = this.update(cx, |this, cx| this.cover_set_source(p, cx));
                }
            }
        })
        .detach();
    }

    pub(super) fn cover_set_source(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(e) = self.cover_ed.as_mut() else { return };
        let Some(animated) = plcover::source_kind(&path) else {
            e.error = Some("That isn't an image, GIF or video".into());
            cx.notify();
            return;
        };
        e.error = None;
        e.duration = None;
        let source = path.to_string_lossy().into_owned();
        // Keep the crop and loop style when swapping one clip for another.
        let probed = source.clone();
        let mut draft = PlaylistCover::new(source, animated, None);
        if let Some(old) = &e.draft {
            draft.zoom = old.zoom;
            draft.focus_x = old.focus_x;
            draft.focus_y = old.focus_y;
            draft.radius = old.radius;
            draft.fps = old.fps;
            draft.speed = old.speed;
            draft.boomerang = old.boomerang;
        }
        e.draft = Some(draft);
        if animated {
            e.rendering = true;
            cx.spawn(async move |this, cx| {
                let dur = cx.background_executor().spawn(async move { plcover::probe_duration(&path) }).await;
                let _ = this.update(cx, |p, cx| {
                    // Another file may have been picked meanwhile.
                    let picked = p.cover_ed.as_ref().and_then(|e| e.draft.as_ref()).is_some_and(|d| d.source == probed);
                    if !picked {
                        return;
                    }
                    if let Some(e) = p.cover_ed.as_mut() {
                        e.duration = dur;
                        if let Some(d) = e.draft.as_mut() {
                            d.length = dur.map_or(4., |x| x.min(4.));
                        }
                    }
                    p.cover_changed(cx);
                });
            })
            .detach();
        } else {
            self.cover_changed(cx);
        }
        cx.notify();
    }

    /// Changes the draft and renders a new preview shortly after the changes stop.
    fn cover_edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut PlaylistCover, Option<f64>)) {
        let Some(e) = self.cover_ed.as_mut() else { return };
        let Some(d) = e.draft.as_mut() else { return };
        f(d, e.duration);
        self.cover_changed(cx);
    }

    fn cover_changed(&mut self, cx: &mut Context<Self>) {
        let dir = self.covers_dir();
        let Some(e) = self.cover_ed.as_mut() else { return };
        let Some(d) = e.draft.as_mut() else { return };
        d.clamp(e.duration);
        let draft = d.clone();
        e.rev += 1;
        e.rendering = true;
        let (rev, epoch) = (e.rev, e.epoch);
        cx.notify();
        cx.spawn(async move |this, cx| {
            // Let a slider being dragged settle first.
            cx.background_executor().timer(Duration::from_millis(280)).await;
            let current = this.update(cx, |p, _| p.cover_ed.as_ref().is_some_and(|e| e.rev == rev && e.epoch == epoch)).unwrap_or(false);
            if !current {
                return;
            }
            let d2 = dir.clone();
            let res = cx
                .background_executor()
                .spawn(async move { plcover::render(&draft, &d2, &format!("preview-{rev}-{}", now_millis())) })
                .await;
            let _ = this.update(cx, |p, cx| {
                // The editor may have been closed, or opened again for another playlist.
                let Some(e) = p.cover_ed.as_mut().filter(|e| e.epoch == epoch) else {
                    if let Ok(r) = &res {
                        plcover::remove_files(r, &dir);
                    }
                    return;
                };
                match res {
                    Ok(r) if e.rev == rev => {
                        if let Some(old) = e.preview.take().filter(|o| o.poster.starts_with("preview-")) {
                            plcover::remove_files(&old, &dir);
                        }
                        // Radius isn't part of the render: keep the one set while it ran.
                        let mut r = r;
                        if let Some(d) = &e.draft {
                            r.radius = d.radius;
                        }
                        e.preview = Some(r);
                        e.preview_rev = rev;
                        e.rendering = false;
                        e.error = None;
                    }
                    Ok(r) => plcover::remove_files(&r, &dir),
                    Err(err) if e.rev == rev => {
                        e.rendering = false;
                        e.error = Some(err);
                    }
                    Err(_) => {}
                }
                if e.saving && !e.rendering {
                    p.cover_save(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Saves the preview as the playlist's cover (once the latest render has finished).
    pub(super) fn cover_save(&mut self, cx: &mut Context<Self>) {
        let dir = self.covers_dir();
        let Some(e) = self.cover_ed.as_mut() else { return };
        if e.rendering {
            e.saving = true;
            cx.notify();
            return;
        }
        let (pl, preview) = (e.pl, e.preview.clone());
        let Some(mut c) = preview.filter(|p| !p.poster.is_empty()) else {
            e.saving = false;
            e.error.get_or_insert_with(|| "Pick an image, GIF or video first".into());
            cx.notify();
            return;
        };
        let radius = e.draft.as_ref().map_or(c.radius, |d| d.radius);
        c.radius = radius;
        // Previews become the cover's files under names of their own.
        let stamp = now_millis();
        for f in [&mut c.poster, &mut c.anim] {
            if f.starts_with("preview-") {
                let ext = Path::new(f.as_str()).extension().and_then(|x| x.to_str()).unwrap_or("jpg").to_string();
                let name = format!("pl-{stamp}-{}.{ext}", e.rev);
                if std::fs::rename(dir.join(&*f), dir.join(&name)).is_ok() {
                    *f = name;
                }
            }
        }
        e.preview = None;
        let name = self.eng.lib.playlists.get(pl).map(|p| p.name.clone()).unwrap_or_default();
        let old = self.eng.edit(|lib| playlist_at(lib, pl, &name)?.cover.replace(c.clone()));
        if let Some(old) = old.filter(|o| o.poster != c.poster) {
            plcover::remove_files(&old, &dir);
        }
        self.cover_ed = None;
        self.eng.set_notice("Cover saved");
        cx.notify();
    }

    fn cover_remove(&mut self, cx: &mut Context<Self>) {
        let dir = self.covers_dir();
        let Some(pl) = self.cover_ed.as_ref().map(|e| e.pl) else { return };
        let name = self.eng.lib.playlists.get(pl).map(|p| p.name.clone()).unwrap_or_default();
        let old = self.eng.edit(|lib| playlist_at(lib, pl, &name)?.cover.take());
        if let Some(old) = old {
            plcover::remove_files(&old, &dir);
        }
        self.close_cover_editor(cx);
    }

    // ----- sliders -----------------------------------------------------------

    fn knob_begin(&mut self, k: Knob, x: f32, cx: &mut Context<Self>) {
        if let Some(e) = self.cover_ed.as_mut() {
            e.drag = Some(k);
        }
        self.knob_at(k, x, cx);
    }

    /// Sets slider `k` from a pointer position.
    fn knob_at(&mut self, k: Knob, x: f32, cx: &mut Context<Self>) {
        let Some(e) = self.cover_ed.as_ref() else { return };
        let b = e.bars[k.ix()].get();
        let w = f32::from(b.size.width);
        if w <= 1. {
            return;
        }
        let f = ((x - f32::from(b.origin.x)) / w).clamp(0., 1.);
        let snap = |v: f32, step: f32| (v / step).round() * step;
        if k == Knob::Radius {
            // Only how it's drawn: no new render.
            if let Some(d) = self.cover_ed.as_mut().and_then(|e| e.draft.as_mut()) {
                d.radius = snap(f * 60., 1.);
            }
            if let Some(p) = self.cover_ed.as_mut().and_then(|e| e.preview.as_mut()) {
                p.radius = snap(f * 60., 1.);
            }
            cx.notify();
            return;
        }
        self.cover_edit(cx, |d, dur| match k {
            Knob::Start => {
                let span = dur.map_or(0., |d| (d - MIN_LENGTH).max(0.));
                d.start = (f as f64 * span * 20.).round() / 20.;
            }
            Knob::Length => {
                let hi = d.max_length(dur);
                d.length = ((MIN_LENGTH + f as f64 * (hi - MIN_LENGTH)) * 20.).round() / 20.;
            }
            Knob::Speed => d.speed = snap(0.25 + f * 2.75, 0.05),
            Knob::Zoom => d.zoom = snap(1. + f * 3., 0.05),
            Knob::FocusX => d.focus_x = snap(f, 0.01),
            Knob::FocusY => d.focus_y = snap(f, 0.01),
            Knob::Radius => {}
        });
    }

    /// Follows a slider drag anywhere in the window.
    fn knob_tracker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let drag = self.cover_ed.as_ref().and_then(|e| e.drag);
        let me = cx.entity().downgrade();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let Some(k) = drag else { return };
                let m = me.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                    if phase == gpui::DispatchPhase::Capture && ev.pressed_button == Some(MouseButton::Left) {
                        let _ = m.update(cx, |p, cx| p.knob_at(k, f32::from(ev.position.x), cx));
                    }
                });
                let m = me.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == gpui::DispatchPhase::Capture {
                        let _ = m.update(cx, |p, cx| {
                            if let Some(e) = p.cover_ed.as_mut() {
                                e.drag = None;
                            }
                            cx.notify();
                        });
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

    /// One labelled slider row. `span` highlights a stretch of the track (the loop on the timeline).
    fn knob_row(&self, k: Knob, label: &'static str, value: String, frac: f32, span: Option<(f32, f32)>, cx: &mut Context<Self>) -> Div {
        let probe = self.cover_ed.as_ref().map(|e| e.bars[k.ix()].clone()).unwrap_or_default();
        let frac = frac.clamp(0., 1.);
        let track = div()
            .id(("cov-knob", k.ix()))
            .relative()
            .flex_1()
            .h(px(20.))
            .cursor_pointer()
            .child(canvas(move |b, _, _| probe.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
            .child(div().absolute().left_0().right_0().top(px(8.)).h(px(4.)).rounded_full().bg(hsla(0., 0., 1., 0.12)))
            .map(|d| match span {
                Some((a, b)) => d.child(
                    div()
                        .absolute()
                        .top(px(6.))
                        .h(px(8.))
                        .left(gpui::relative(a.clamp(0., 1.)))
                        .w(gpui::relative((b - a).clamp(0.005, 1.)))
                        .rounded(px(3.))
                        .bg(accent_h().opacity(0.55)),
                ),
                None => d.child(div().absolute().left_0().top(px(8.)).h(px(4.)).w(gpui::relative(frac)).rounded_full().bg(accent_h())),
            })
            .child(
                div()
                    .absolute()
                    .top(px(3.))
                    .left(gpui::relative(frac))
                    .ml(px(-7.))
                    .size(px(14.))
                    .rounded_full()
                    .bg(hsla(0., 0., 1., 1.))
                    .shadow_sm(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.knob_begin(k, f32::from(ev.position.x), cx);
                }),
            );
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(div().w(px(84.)).flex_none().text_size(px(12.)).text_color(text2()).child(label))
            .child(track)
            .child(div().w(px(64.)).flex_none().text_right().text_size(px(12.)).child(SharedString::from(value)))
    }

    /// −/+ for fine steps next to a slider.
    fn nudge(&self, id: &'static str, cx: &mut Context<Self>, f: fn(&mut PlaylistCover, Option<f64>, f64), step: f64) -> Div {
        div()
            .flex()
            .gap(px(2.))
            .child(icon_button((id, 0usize), "minus", 11., text2()).on_click(cx.listener(move |this, _, _, cx| this.cover_edit(cx, |d, dur| f(d, dur, -step)))))
            .child(icon_button((id, 1usize), "plus", 11., text2()).on_click(cx.listener(move |this, _, _, cx| this.cover_edit(cx, |d, dur| f(d, dur, step)))))
    }

    fn toggle_row(&self, id: &'static str, label: &'static str, hint: &'static str, on: bool, cx: &mut Context<Self>, f: fn(&mut PlaylistCover)) -> impl IntoElement {
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(10.))
            .py(px(4.))
            .cursor_pointer()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .child(div().text_size(px(12.5)).child(label))
                    .child(div().text_size(px(11.)).text_color(text3()).child(hint)),
            )
            .child(switch(on))
            .on_click(cx.listener(move |this, _, _, cx| this.cover_edit(cx, |d, _| f(d))))
    }

    pub(super) fn render_cover_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(e) = self.cover_ed.as_ref() else { return div().into_any_element() };
        let pl_name = self.eng.lib.playlists.get(e.pl).map(|p| p.name.clone()).unwrap_or_default();
        let has_cover = self.eng.lib.playlists.get(e.pl).is_some_and(|p| p.cover.is_some());
        let (draft, preview, dur, rendering, saving, error, epoch) =
            (e.draft.clone(), e.preview.clone(), e.duration, e.rendering, e.saving, e.error.clone(), e.epoch);
        let dir = self.covers_dir();

        // Preview: the moving version painted here every frame, the poster underneath.
        const SIDE: f32 = 200.;
        let radius = draft.as_ref().map_or(10., |d| d.radius);
        let poster = preview.as_ref().filter(|p| !p.poster.is_empty()).map(|p| dir.join(&p.poster));
        let anim = preview.as_ref().filter(|p| p.moving() && !p.anim.is_empty()).map(|p| dir.join(&p.anim));
        let anim_data = anim.and_then(|a| self.cover_image(&a, window, cx));
        if let Some(data) = &anim_data {
            let (_, wait) = frame_at(data, self.started.elapsed());
            self.wake_for_cover(wait, cx);
        }
        let frame = anim_data.as_ref().map_or(0, |d| frame_at(d, self.started.elapsed()).0);
        let preview_el = div()
            .relative()
            .flex_none()
            .size(px(SIDE))
            .rounded(px(radius))
            .overflow_hidden()
            .bg(hsla(0., 0., 1., 0.06))
            .border_1()
            .border_color(separator())
            .child(match poster {
                Some(p) => img(p).size_full().rounded(px(radius)).object_fit(ObjectFit::Cover).into_any_element(),
                None => div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .px(px(16.))
                    .child(icon("inbox").size(px(28.)).text_color(text3()))
                    .child(div().text_size(px(12.)).text_color(text2()).text_center().child(if draft.is_some() {
                        "Rendering…"
                    } else {
                        "Drop an image, GIF or video here"
                    }))
                    .into_any_element(),
            })
            .when_some(anim_data, |d, data| {
                d.child(
                    canvas(
                        |_, _, _| {},
                        move |b, _, window, _| {
                            let _ = window.paint_image(b, gpui::Corners::all(px(radius)), data, frame, false);
                        },
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
            })
            .when(rendering && preview.is_some(), |d| {
                d.child(
                    div()
                        .absolute()
                        .bottom(px(8.))
                        .right(px(8.))
                        .px(px(8.))
                        .py(px(3.))
                        .rounded_full()
                        .bg(hsla(0., 0., 0., 0.6))
                        .text_size(px(10.5))
                        .text_color(hsla(0., 0., 1., 0.9))
                        .child("Updating…"),
                )
            });

        let src_name = draft
            .as_ref()
            .and_then(|d| Path::new(&d.source).file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "No file chosen".into());
        let kind = match &draft {
            Some(d) if d.animated => {
                let ext = Path::new(&d.source).extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
                if ext == "gif" { "GIF" } else { "Video" }
            }
            Some(_) => "Image",
            None => "",
        };
        let left = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .w(px(SIDE))
            .flex_none()
            .child(preview_el)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().truncate().text_size(px(12.5)).font_weight(gpui::FontWeight::SEMIBOLD).child(SharedString::from(src_name)))
                    .child(div().text_size(px(11.)).text_color(text3()).child(SharedString::from(match (&draft, dur) {
                        (Some(d), Some(t)) if d.animated => format!("{kind} · {}", fmt_secs(t)),
                        _ => kind.to_string(),
                    }))),
            )
            .child(
                soft_button("cov-pick", Some("inbox"), if draft.is_some() { "Choose Another…" } else { "Choose File…" })
                    .on_click(cx.listener(|this, _, _, cx| this.cover_pick_file(cx))),
            );

        // Settings: loop controls for GIFs and videos, crop for everything.
        let mut right = div().flex().flex_col().flex_1().min_w_0().gap(px(8.));
        let heading = |t: &'static str| div().pt(px(4.)).text_size(px(11.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(text3()).child(t);
        match &draft {
            None => {
                right = right.child(div().text_size(px(12.5)).text_color(text2()).child(
                    "Pick a picture, a GIF or a video. Videos and GIFs loop: choose where the loop starts, how long it runs, how fast it plays and how it's framed.",
                ));
            }
            Some(d) => {
                if d.animated {
                    let total = dur.unwrap_or(d.start + d.length).max(0.01);
                    let a = (d.start / total) as f32;
                    let b = ((d.start + d.length) / total) as f32;
                    let max_len = d.max_length(dur);
                    right = right
                        .child(heading("LOOP"))
                        .child(
                            self.knob_row(Knob::Start, "Starts at", fmt_secs(d.start), (d.start / (total - MIN_LENGTH).max(0.01)) as f32, Some((a, b)), cx)
                                .child(self.nudge("cov-st", cx, |d, _, s| d.start += s, 0.1)),
                        )
                        .child(
                            self.knob_row(
                                Knob::Length,
                                "Length",
                                fmt_secs(d.length),
                                ((d.length - MIN_LENGTH) / (max_len - MIN_LENGTH).max(0.01)) as f32,
                                None,
                                cx,
                            )
                            .child(self.nudge("cov-len", cx, |d, _, s| d.length += s, 0.1)),
                        )
                        .child(self.knob_row(Knob::Speed, "Speed", format!("{:.2}×", d.speed), (d.speed - 0.25) / 2.75, None, cx))
                        .child({
                            let mut fps = div().flex().items_center().gap(px(6.)).child(
                                div().w(px(84.)).flex_none().text_size(px(12.)).text_color(text2()).child("Frame rate"),
                            );
                            for (i, f) in FPS_CHOICES.into_iter().enumerate() {
                                fps = fps.child(
                                    chip(("cov-fps", i), format!("{f}"), d.fps == f).px(px(10.))
                                        .on_click(cx.listener(move |this, _, _, cx| this.cover_edit(cx, move |d, _| d.fps = f))),
                                );
                            }
                            fps.child(div().text_size(px(11.5)).text_color(text3()).child("fps"))
                        })
                        .child(self.toggle_row("cov-boom", "Boomerang", "Plays forwards, then backwards — no jump at the loop", d.boomerang, cx, |d| {
                            d.boomerang = !d.boomerang
                        }))
                        .child(self.toggle_row("cov-still", "Still frame", "Shows only the frame where the loop starts", d.still, cx, |d| {
                            d.still = !d.still
                        }));
                }
                right = right
                    .child(heading("FRAMING"))
                    .child(self.knob_row(Knob::Zoom, "Zoom", format!("{:.0}%", d.zoom * 100.), (d.zoom - 1.) / 3., None, cx))
                    .child(self.knob_row(Knob::FocusX, "Horizontal", format!("{:.0}%", d.focus_x * 100.), d.focus_x, None, cx))
                    .child(self.knob_row(Knob::FocusY, "Vertical", format!("{:.0}%", d.focus_y * 100.), d.focus_y, None, cx))
                    .child(self.knob_row(Knob::Radius, "Corners", format!("{:.0} px", d.radius), d.radius / 60., None, cx))
                    .child(
                        div().flex().gap(px(6.)).child(soft_button("cov-center", None, "Center").on_click(cx.listener(|this, _, _, cx| {
                            this.cover_edit(cx, |d, _| {
                                d.focus_x = 0.5;
                                d.focus_y = 0.5;
                                d.zoom = 1.;
                            })
                        }))),
                    );
                if d.moving() {
                    right = right.child(div().text_size(px(11.)).text_color(text3()).child(SharedString::from(format!(
                        "{:.0} frames · about {:.0} MB while shown",
                        d.frames(),
                        d.memory_mb()
                    ))));
                }
            }
        }

        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .when(has_cover, |d| {
                d.child(soft_button("cov-remove", Some("trash"), "Remove Cover").on_click(cx.listener(|this, _, _, cx| this.cover_remove(cx))))
            })
            .when_some(error, |d, err| d.child(div().flex_1().min_w_0().truncate().text_size(px(11.5)).text_color(hsla(0.0, 0.75, 0.65, 1.)).child(SharedString::from(err))))
            .child(div().flex_1())
            .child(soft_button("cov-cancel", None, "Cancel").on_click(cx.listener(|this, _, _, cx| this.close_cover_editor(cx))))
            .child(
                pill_button("cov-save", "check", if saving { "Saving…" } else { "Save Cover" }, true)
                    .h(px(28.))
                    .when(draft.is_none(), |d| d.opacity(0.5))
                    .on_click(cx.listener(|this, _, _, cx| this.cover_save(cx))),
            );

        // The sheet sits below the top offset of `centered`; at a short window only the body scrolls.
        let max_h = f32::from(window.viewport_size().height) * 0.84;
        let sheet = Self::sheet(720.)
            .id("cover-sheet")
            .max_h(px(max_h))
            .p(px(22.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .drag_over::<ExternalPaths>(|s, _, _, _| s.border_color(accent_h()))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                if let Some(p) = paths.paths().first() {
                    this.cover_set_source(p.clone(), cx);
                }
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .size(px(38.))
                            .rounded(px(10.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(accent_h().opacity(0.18))
                            .child(icon("palette").size(px(18.)).text_color(accent_h())),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_size(px(16.)).font_weight(gpui::FontWeight::BOLD).child("Playlist Cover"))
                            .child(div().truncate().text_size(px(12.)).text_color(text2()).child(SharedString::from(pl_name))),
                    ),
            )
            .child(
                div()
                    .id("cover-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(div().flex().gap(px(22.)).child(left).child(right)),
            )
            .child(footer);

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(self.scrim("cover-scrim", cx, |p, cx| p.close_cover_editor(cx)))
            .child(self.centered(pop_in(sheet, ("cover-in", epoch), 240), "cover-sheet-wrap"))
            .child(self.knob_tracker(cx))
            .into_any_element()
    }
}
