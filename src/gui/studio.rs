//! EQ & Visualizer studio: a natively drawn spectrum visualizer (six modes), the real-time
//! DSP rack with one-click vibes, and a draggable 10-band graphic equalizer.

use std::f32::consts::PI;

use gpui::{
    canvas, div, fill, hsla, point, prelude::*, px, quad, BorderStyle, Bounds, Context, Div, Hsla,
    MouseButton, MouseDownEvent, PathBuilder, Pixels, SharedString, Window,
};

use super::{style::*, Player};
use crate::{
    dsp::{AudioVibe, ReverbMode, StereoMode, ToneFilter},
    eq,
    visualizer::{VizMode, SPECTRUM_BANDS},
    ButtonAction,
};

const NB: usize = SPECTRUM_BANDS;

/// Everything the paint closure needs, copied out of the engine for this frame.
struct VizFrame {
    mode: VizMode,
    levels: [f32; NB],
    peaks: [f32; NB],
    bass: f32,
    phase: f32,
    warp: f32,
    history: Vec<[u8; NB]>,
    accent: Hsla,
    rainbow: bool,
}

impl VizFrame {
    fn color(&self, i: usize, n: usize, light: f32) -> Hsla {
        let u = i as f32 / n.max(1) as f32;
        if self.rainbow {
            hsla((u + self.phase * 0.02).fract(), 0.8, 0.45 + 0.25 * light, 1.)
        } else {
            // Accent drifting toward a warmer/cooler neighbour across the spectrum.
            hsla((self.accent.h + 0.10 * (u - 0.5) + 1.).fract(), self.accent.s.max(0.55), (0.42 + 0.3 * light).min(0.8), 1.)
        }
    }
}

fn px_b(b: Bounds<Pixels>) -> (f32, f32, f32, f32) {
    (f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height))
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), gpui::size(px(w.max(0.)), px(h.max(0.))))
}

fn paint_viz(b: Bounds<Pixels>, f: &VizFrame, window: &mut Window) {
    let (x0, y0, w, h) = px_b(b);
    match f.mode {
        VizMode::Bars => {
            let gap = 4.;
            let bw = (w - gap * (NB as f32 - 1.)) / NB as f32;
            for i in 0..NB {
                let lv = f.levels[i].clamp(0., 1.);
                let bh = (lv * (h - 12.)).max(3.);
                let x = x0 + i as f32 * (bw + gap);
                window.paint_quad(fill(rect(x, y0 + h - bh, bw, bh), f.color(i, NB, lv)).corner_radii(px(bw.min(6.) / 2.)));
                let py = y0 + h - f.peaks[i].clamp(0., 1.) * (h - 12.) - 5.;
                window.paint_quad(fill(rect(x, py, bw, 3.), hsla(0., 0., 1., 0.85)).corner_radii(px(1.5)));
            }
        }
        VizMode::Mirror => {
            let gap = 3.;
            let bw = (w - gap * (NB as f32 * 2. - 1.)) / (NB as f32 * 2.);
            let mid = y0 + h / 2.;
            for k in 0..NB * 2 {
                let i = if k < NB { NB - 1 - k } else { k - NB };
                let lv = f.levels[i].clamp(0., 1.);
                let bh = (lv * (h / 2. - 6.)).max(2.);
                let x = x0 + k as f32 * (bw + gap);
                let c = f.color(i, NB, lv);
                window.paint_quad(fill(rect(x, mid - bh, bw, bh), c).corner_radii(px(bw.min(6.) / 2.)));
                window.paint_quad(fill(rect(x, mid, bw, bh * 0.7), c.opacity(0.35)).corner_radii(px(bw.min(6.) / 2.)));
            }
        }
        VizMode::Wave => {
            let bass = f.bass;
            let mids: f32 = f.levels[6..14].iter().sum::<f32>() / 8.;
            let highs: f32 = f.levels[15..24].iter().sum::<f32>() / 9.;
            let mid = y0 + h / 2.;
            let amp = h * 0.42;
            for layer in 0..3 {
                let lf = layer as f32;
                let mut pb = PathBuilder::stroke(px(3. - lf * 0.7));
                let n = 180;
                for s in 0..=n {
                    let u = s as f32 / n as f32;
                    let band = ((u * (NB - 1) as f32) as usize).min(NB - 1);
                    let local = f.levels[band];
                    let env = (u * PI).sin().powf(0.8);
                    let y = mid
                        + (u * (8. + lf * 3.) * PI + f.phase * (1.6 + lf * 0.5)).sin() * (0.18 + bass * 0.65 + local * 0.45) * amp * env * (1. - lf * 0.22)
                        + (u * 18. * PI - f.phase * 2.4).cos() * (mids * 0.28 + highs * 0.2) * amp * env;
                    let p = point(px(x0 + u * w), px(y));
                    if s == 0 {
                        pb.move_to(p);
                    } else {
                        pb.line_to(p);
                    }
                }
                if let Ok(path) = pb.build() {
                    window.paint_path(path, f.color(layer * 8 + 4, NB, 0.6 - lf * 0.15).opacity(1. - lf * 0.28));
                }
            }
        }
        VizMode::Pulse => {
            let cx = x0 + w / 2.;
            let cy = y0 + h / 2.;
            let rmax = h.min(w) * 0.48;
            let rings = 6;
            for ring in (0..rings).rev() {
                let lo = ring * NB / rings;
                let hi = ((ring + 1) * NB / rings).max(lo + 1);
                let e: f32 = f.levels[lo..hi].iter().sum::<f32>() / (hi - lo) as f32;
                let r = rmax * (ring as f32 + 1.) / rings as f32 * (0.82 + e * 0.25 + f.bass * 0.06);
                let c = f.color(lo, NB, e);
                window.paint_quad(quad(
                    rect(cx - r, cy - r, r * 2., r * 2.),
                    px(r),
                    c.opacity(0.05 + e * 0.12),
                    px(1.5 + e * 3.),
                    c.opacity(0.35 + e * 0.6),
                    BorderStyle::Solid,
                ));
                // Orbiting dots ride each ring.
                let spin = f.phase * if ring % 2 == 0 { 0.7 } else { -0.55 };
                for d in 0..(3 + ring) {
                    let a = spin + d as f32 * 2. * PI / (3 + ring) as f32;
                    let (dx, dy) = (cx + a.cos() * r, cy + a.sin() * r);
                    let s = 3. + e * 5.;
                    window.paint_quad(fill(rect(dx - s / 2., dy - s / 2., s, s), c).corner_radii(px(s / 2.)));
                }
            }
            let core = 10. + f.bass * rmax * 0.3;
            window.paint_quad(fill(rect(cx - core, cy - core, core * 2., core * 2.), f.accent.opacity(0.85)).corner_radii(px(core)));
        }
        VizMode::Waterfall => {
            let rows = f.history.len().max(1);
            let rh = (h / rows as f32).max(1.);
            let cw = w / NB as f32;
            for (r, row) in f.history.iter().enumerate() {
                let y = y0 + h - (r as f32 + 1.) * rh;
                if y < y0 - rh {
                    break;
                }
                for i in 0..NB {
                    let v = row[i] as f32 / 255.;
                    if v < 0.04 {
                        continue;
                    }
                    let age = 1. - r as f32 / rows as f32;
                    window.paint_quad(fill(rect(x0 + i as f32 * cw, y, cw - 1., rh + 0.5), f.color(i, NB, v).opacity(v * (0.35 + 0.65 * age))));
                }
            }
        }
        VizMode::Starfield => {
            let cx = x0 + w / 2.;
            let cy = y0 + h / 2.;
            let scale = w.max(h) * 0.5;
            // Render star streaks as fast GPU quads (zero PathBuilder tessellation & zero 4x MSAA VRAM).
            for i in 0..220 {
                let fi = i as f32;
                let angle = fi * 2.399_963_2 + f.phase * 0.08 * if i % 2 == 0 { 1. } else { -0.7 };
                let z_off = ((fi * 0.618_034) % 1.).abs();
                let z = 1. - ((f.warp * 0.62 + z_off) % 1.);
                let zc = z.max(0.04);
                let spread = 0.08 + ((fi * 0.371) % 1.) * 0.9;
                let band = i % NB;
                let energy = f.levels[band];
                let proj = (spread / zc) * scale * 0.18 * (0.72 + f.bass * 0.22);
                let (sin_a, cos_a) = angle.sin_cos();
                let (sx, sy) = (cx + cos_a * proj, cy + sin_a * proj);
                if sx < x0 || sx > x0 + w || sy < y0 || sy > y0 + h {
                    continue;
                }
                let streak = (1. + (1. - zc) * (2.5 + f.bass * 6.5 + energy * 3.)) * 2.2;
                let thickness = 1.2 + (1. - zc) * 2.0;
                let c = if energy > 0.55 { f.color(band, NB, energy) } else { hsla(0., 0., 1., 1.) };
                let base_a = (1. - zc).clamp(0.15, 1.);
                let steps = ((streak / (thickness * 1.1)).ceil() as usize).clamp(1, 5);
                for s in 0..steps {
                    let frac = s as f32 / steps as f32;
                    let px_x = (sx - cos_a * streak * frac).clamp(x0, x0 + w - thickness);
                    let px_y = (sy - sin_a * streak * frac).clamp(y0, y0 + h - thickness);
                    let sz = thickness * (1.0 - frac * 0.45);
                    let alpha = base_a * (1.0 - frac * 0.72);
                    window.paint_quad(
                        fill(rect(px_x - sz * 0.5, px_y - sz * 0.5, sz, sz), c.opacity(alpha))
                            .corner_radii(px(sz * 0.5)),
                    );
                }
            }
        }
    }
}

impl Player {
    pub(super) fn render_studio(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let lib = &self.eng.lib;
        let mode = lib.viz_mode;
        let v = &self.eng.viz;
        let frame = VizFrame {
            mode,
            levels: v.levels,
            peaks: v.peaks,
            bass: v.bass,
            phase: v.phase,
            warp: v.warp_z,
            history: if mode == VizMode::Waterfall {
                v.history.iter().rev().take(90).copied().collect()
            } else {
                Vec::new()
            },
            accent: accent_h(),
            rainbow: lib.effects.rainbow_spectrum,
        };

        let mut modes = segmented();
        for (i, m) in VizMode::ALL.into_iter().enumerate() {
            modes = modes.child(segment(("vm", i), m.label(), m == mode).on_click(cx.listener(move |this, _, _, cx| this.act(ButtonAction::VizMode(m), cx))));
        }
        let now = self
            .eng
            .player
            .current_file
            .as_deref()
            .and_then(|f| self.eng.lib.entries.get(f))
            .map(|e| format!("{} — {}", e.title, e.artist))
            .unwrap_or_else(|| "Play something to see it move".into());

        let viz = div()
            .relative()
            .h(px(300.))
            .rounded(px(14.))
            .overflow_hidden()
            .bg(gpui::linear_gradient(180., gpui::linear_color_stop(hsla(0., 0., 0.09, 1.), 0.), gpui::linear_color_stop(hsla(0., 0., 0.05, 1.), 1.)))
            .border_1()
            .border_color(separator())
            .child(canvas(|_, _, _| (), move |b, _, window, _| {
                let inner = Bounds::new(point(b.origin.x + px(18.), b.origin.y + px(18.)), gpui::size(b.size.width - px(36.), b.size.height - px(36.)));
                paint_viz(inner, &frame, window);
            }).size_full())
            .child(div().absolute().top(px(12.)).left(px(16.)).text_size(px(11.5)).text_color(text3()).child(SharedString::from(now)));

        let page = div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .px(px(32.))
            .pt(px(32.))
            .pb(px(48.))
            .child(div().flex().items_end().justify_between().gap(px(12.)).child(page_title("EQ & Visualizer")).child(modes))
            .child(viz)
            .child(self.render_eq(cx))
            .child(self.render_dsp(cx));
        self.scroll_page("studio", page, cx)
    }

    fn render_eq(&mut self, cx: &mut Context<Self>) -> Div {
        let e = self.eng.lib.eq;
        let active_preset = e.active_preset_index();
        let mut presets = div().flex().flex_wrap().gap(px(6.));
        for (i, p) in eq::PRESETS.iter().enumerate() {
            presets = presets.child(chip(("eqp", i), p.name, e.enabled && active_preset == Some(i)).on_click(cx.listener(move |this, _, _, cx| this.act(ButtonAction::EqPreset(i), cx))));
        }

        const TRACK_H: f32 = 170.;
        let mut sliders = div().flex().justify_between().gap(px(6.)).pt(px(6.));
        for b in 0..eq::BANDS {
            let db = e.gains[b];
            let frac = ((db - eq::MIN_DB) / (eq::MAX_DB - eq::MIN_DB)) as f32;
            let zero = ((0. - eq::MIN_DB) / (eq::MAX_DB - eq::MIN_DB)) as f32;
            let (lo, hi) = if frac >= zero { (zero, frac) } else { (frac, zero) };
            let cell = std::rc::Rc::new(std::cell::Cell::new(Bounds::default()));
            let cell2 = cell.clone();
            let bounds_all = self.eq_bounds.clone();
            let dragging = self.eq_drag == Some(b);
            let col = if e.enabled { accent_h() } else { text3() };
            let group = SharedString::from(format!("eqb{b}"));
            sliders = sliders.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .flex_1()
                    .child(div().h(px(14.)).text_size(px(11.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(if db.abs() > 0.05 { text() } else { text3() }).child(if db.abs() < 0.05 { "0".to_string() } else { format!("{db:+.1}") }))
                    .child(
                        div()
                            .id(("eqs", b))
                            .group(group.clone())
                            .relative()
                            .w(px(34.))
                            .h(px(TRACK_H))
                            .cursor_ns_resize()
                            .child(canvas(move |bb, _, _| {
                                cell.set(bb);
                                if let Some(slot) = bounds_all.borrow_mut().get_mut(b) {
                                    *slot = bb;
                                }
                            }, |_, _, _, _| {}).absolute().top_0().left_0().size_full())
                            // track
                            .child(div().absolute().top_0().bottom_0().left(px(15.)).w(px(4.)).rounded_full().bg(hsla(0., 0., 1., 0.10)))
                            // zero line
                            .child(div().absolute().left(px(8.)).w(px(18.)).h(px(1.)).top(px(TRACK_H * (1. - zero))).bg(hsla(0., 0., 1., 0.25)))
                            // fill from 0 dB to the value
                            .child(div().absolute().left(px(15.)).w(px(4.)).rounded_full().top(px(TRACK_H * (1. - hi))).h(px((TRACK_H * (hi - lo)).max(1.))).bg(col))
                            // knob
                            .child(
                                div()
                                    .absolute()
                                    .left(px(6.))
                                    .top(px(TRACK_H * (1. - frac) - 11.))
                                    .size(px(22.))
                                    .rounded_full()
                                    .bg(hsla(0., 0., 0.96, 1.))
                                    .border_2()
                                    .border_color(if dragging { col } else { hsla(0., 0., 1., 0.0) })
                                    .shadow_md()
                                    .group_hover(group, |s| s.border_color(col)),
                            )
                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                this.eq_drag = Some(b);
                                let bb = cell2.get();
                                this.set_eq_from_y(b, bb, ev.position.y);
                                cx.notify();
                            }))
                            .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                                // Double-click a band to flatten it.
                                if ev.click_count() >= 2 {
                                    this.eng.change_eq(|q| q.set_band(b, 0.));
                                    cx.notify();
                                }
                            })),
                    )
                    .child(div().text_size(px(11.)).text_color(text2()).child(eq::LABELS[b])),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(18.))
            .rounded(px(14.))
            .bg(card())
            .border_1()
            .border_color(separator())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(div().text_size(px(15.)).font_weight(gpui::FontWeight::BOLD).child("Equalizer"))
                    .child(div().text_size(px(12.)).text_color(text2()).child(if e.enabled { e.active_preset_name().to_string() } else { "Off".into() }))
                    .child(div().flex_1())
                    .child(soft_button("eq-reset", Some("refresh"), "Flat").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::EqReset, cx))))
                    .child(div().id("eq-sw").cursor_pointer().child(switch(e.enabled)).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleEq, cx)))),
            )
            .child(presets)
            .child(sliders)
            .child(div().text_size(px(11.)).text_color(text3()).child("Drag a band to boost or cut it · double-click to flatten it"))
    }

    fn render_dsp(&mut self, cx: &mut Context<Self>) -> Div {
        let d = self.eng.lib.dsp;
        let tile = |id: &'static str, glyph: &'static str, name: &'static str, value: String, on: bool| {
            div()
                .id(id)
                .flex()
                .flex_col()
                .gap(px(10.))
                .w(px(150.))
                .p(px(14.))
                .rounded(px(12.))
                .cursor_pointer()
                .border_1()
                .when(on, |s| s.bg(accent_h().opacity(0.16)).border_color(accent_h().opacity(0.55)))
                .when(!on, |s| s.bg(hsla(0., 0., 1., 0.04)).border_color(separator()).hover(|s| s.bg(hsla(0., 0., 1., 0.08))))
                .child(
                    div()
                        .size(px(30.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(if on { accent_h() } else { hsla(0., 0., 1., 0.1) })
                        .child(icon(glyph).size(px(15.)).text_color(if on { hsla(0., 0., 1., 1.) } else { text2() })),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(div().text_size(px(13.)).font_weight(gpui::FontWeight::SEMIBOLD).child(name))
                        .child(div().text_size(px(11.5)).text_color(if on { accent_h() } else { text3() }).child(SharedString::from(value))),
                )
        };
        let onoff = |b: bool| if b { "On".to_string() } else { "Off".to_string() };
        let tiles = div()
            .flex()
            .flex_wrap()
            .gap(px(10.))
            .child(tile("dsp-rev", "sparkles", "Reverb", d.reverb.label().to_string(), d.reverb != ReverbMode::Off).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::CycleReverb, cx))))
            .child(tile("dsp-8d", "loop", "8D Spatial", onoff(d.spatial_8d), d.spatial_8d).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::Toggle8D, cx))))
            .child(tile("dsp-st", "wave", "Stereo", d.stereo.label().to_string(), d.stereo != StereoMode::Normal).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::CycleStereo, cx))))
            .child(tile("dsp-tone", "sliders", "Tone", d.tone.label().to_string(), d.tone != ToneFilter::Clean).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::CycleToneFilter, cx))))
            .child(tile("dsp-voc", "mic", "Vocal Cut", onoff(d.vocal_cut), d.vocal_cut).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleVocalCut, cx))))
            .child(tile("dsp-norm", "gauge", "Normalize", onoff(d.normalize), d.normalize).on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::ToggleNormalize, cx))));

        // The Underwater tone has two controls of its own.
        let knob = |id: &'static str, name: &'static str, value: String, act: fn(i8) -> ButtonAction, cx: &mut Context<Self>| {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(div().text_size(px(12.)).text_color(text2()).child(name))
                .child(icon_button((id, 0usize), "minus", 11., text()).on_click(cx.listener(move |this, _, _, cx| this.act(act(-1), cx))))
                .child(div().w(px(58.)).text_center().text_size(px(12.)).font_weight(gpui::FontWeight::SEMIBOLD).child(SharedString::from(value)))
                .child(icon_button((id, 1usize), "plus", 11., text()).on_click(cx.listener(move |this, _, _, cx| this.act(act(1), cx))))
        };
        let underwater = (d.tone == ToneFilter::Underwater).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(20.))
                .child(div().text_size(px(12.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(text2()).child("Underwater"))
                .child(knob("uw-cut", "Cutoff", format!("{} Hz", d.uw_cutoff_hz), ButtonAction::UwCutoff, cx))
                .child(knob("uw-warm", "Warmth", format!("+{} dB", d.uw_warmth_db), ButtonAction::UwWarmth, cx))
        });

        let mut vibes = div().flex().flex_wrap().gap(px(6.));
        for (i, v) in AudioVibe::ALL.into_iter().enumerate() {
            vibes = vibes.child(chip(("vibe", i), v.label(), false).on_click(cx.listener(move |this, _, _, cx| this.act(ButtonAction::AudioVibe(v), cx))));
        }
        let tune = self.eng.lib.tune;

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .p(px(18.))
            .rounded(px(14.))
            .bg(card())
            .border_1()
            .border_color(separator())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(div().text_size(px(15.)).font_weight(gpui::FontWeight::BOLD).child("Audio Effects"))
                    .child(div().text_size(px(12.)).text_color(text2()).child(SharedString::from(format!("Speed {} · Pitch {}", tune.speed_label(), tune.pitch_label()))))
                    .child(div().flex_1())
                    .child(soft_button("dsp-reset", Some("refresh"), "Reset").on_click(cx.listener(|this, _, _, cx| this.act(ButtonAction::DspReset, cx)))),
            )
            .child(div().text_size(px(12.)).font_weight(gpui::FontWeight::SEMIBOLD).text_color(text2()).child("One-click vibes"))
            .child(vibes)
            .child(tiles)
            .children(underwater)
    }
}
