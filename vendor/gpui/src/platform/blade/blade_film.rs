//! Draws [`crate::film`]: words, memory passes, scene, bloom and camera, each into its own
//! texture, before the window's main pass puts the finished picture in place.
//!
//! Scenes are compiled on a thread of their own the first time they are shown; until then the
//! last picture stays, or the cover's colours stand in. The textures only exist while films
//! are shown.

use super::{
    BladeAtlas,
    blade_stage::{Target, placed},
};
use crate::{
    AtlasTile,
    film::{FilmArrival, FilmScene, MemorySize, NOTES, PlacedCard, PlacedFilm},
    stage::{BANDS, COLORS},
};
use blade_graphics as gpu;
use blade_util::BufferBelt;
use bytemuck::{Pod, Zeroable};
use std::{
    sync::{
        Arc,
        mpsc::{Receiver, TryRecvError, channel},
    },
    time::Instant,
};

/// The format light is added up in.
const HDR: gpu::TextureFormat = gpu::TextureFormat::Rgba16Float;
/// Sizes of glow, each half of the one before.
const GLOWS: usize = 6;
/// Copies of the words, each half the size of the one before.
const LEVELS: u32 = 8;
/// Textures a scene can keep between frames.
const MEMORIES: usize = 5;
/// Height of the texture with the words as light.
const HALO: f32 = 135.;
/// The frame height the scenes were made at; everything is scaled to look the same at others.
const HOME: f32 = 1080.;
/// Frames without a film after which its textures are freed. Few, as a window that shows
/// nothing new soon stops drawing any.
const IDLE_FRAMES: u32 = 12;
/// The GPU is done with a texture this many frames after it was last used.
const SETTLED_FRAMES: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LayerParams {
    res: [f32; 2],
    time: f32,
    travel: f32,
    beat: f32,
    bass: f32,
    mid: f32,
    high: f32,
    energy: f32,
    seed: f32,
    age: f32,
    progress: f32,
    focus: f32,
    alpha: f32,
    has_image: f32,
    has_soft: f32,
    shot: [f32; 4],
    image_uv: [f32; 4],
    image_px: [f32; 4],
    soft_uv: [f32; 4],
    soft_px: [f32; 4],
    palette: [[f32; 4]; COLORS],
    bands: [f32; BANDS],
    cut: [f32; 4],
    hit: [f32; 4],
    text_box: [f32; 4],
    extra: [f32; 4],
    pace: [f32; 4],
    dance: [f32; 4],
    fine: [f32; 4],
    notes: [f32; NOTES],
    knobs: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FilmParams {
    res: [f32; 2],
    time: f32,
    exposure: f32,
    shake: [f32; 2],
    zoom: f32,
    roll: f32,
    aberration: f32,
    bloom: f32,
    streak: f32,
    grain: f32,
    vignette: f32,
    letterbox: f32,
    flash: f32,
    vhs: f32,
    saturation: f32,
    contrast: f32,
    warmth: f32,
    radial: f32,
    fade: f32,
    words: f32,
    halation: f32,
    frame: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GlowParams {
    texel: [f32; 2],
    amount: f32,
    kind: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CardParams {
    turn: [f32; 4],
    move_: [f32; 4],
    at: [f32; 4],
    uv: [f32; 4],
}

#[derive(blade_macros::ShaderData)]
struct SceneData {
    b_layer: gpu::BufferPiece,
    t_image: gpu::TextureView,
    t_soft: gpu::TextureView,
    t_words: gpu::TextureView,
    t_halo: gpu::TextureView,
    t_flow: gpu::TextureView,
    t_dye: gpu::TextureView,
    t_sim2: gpu::TextureView,
    t_sim3: gpu::TextureView,
    t_sim4: gpu::TextureView,
    t_model: gpu::TextureView,
    s_linear: gpu::Sampler,
}

/// One picture into another.
#[derive(blade_macros::ShaderData)]
struct GlowData {
    glow: GlowParams,
    t_source: gpu::TextureView,
    t_glow: gpu::TextureView,
    s_linear: gpu::Sampler,
}

#[derive(blade_macros::ShaderData)]
struct CardData {
    card: CardParams,
    glow: GlowParams,
    t_source: gpu::TextureView,
    s_linear: gpu::Sampler,
}

#[derive(blade_macros::ShaderData)]
struct FilmData {
    film: FilmParams,
    t_source: gpu::TextureView,
    t_glow: gpu::TextureView,
    t_streak: gpu::TextureView,
    t_words: gpu::TextureView,
    s_linear: gpu::Sampler,
}

const ADD: gpu::BlendState = gpu::BlendState::ADDITIVE;
const OVER: gpu::BlendState = gpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;

fn pipeline(
    gpu: &gpu::Context,
    shader: &gpu::Shader,
    [vertex, fragment]: [&str; 2],
    layout: &gpu::ShaderDataLayout,
    format: gpu::TextureFormat,
    blend: Option<gpu::BlendState>,
) -> gpu::RenderPipeline {
    gpu.create_render_pipeline(gpu::RenderPipelineDesc {
        name: fragment,
        data_layouts: &[layout],
        vertex: shader.at(vertex),
        vertex_fetches: &[],
        primitive: gpu::PrimitiveState {
            topology: if vertex == "vs_full" {
                gpu::PrimitiveTopology::TriangleList
            } else {
                gpu::PrimitiveTopology::TriangleStrip
            },
            ..Default::default()
        },
        depth_stencil: None,
        fragment: Some(shader.at(fragment)),
        color_targets: &[gpu::ColorTargetState {
            format,
            blend,
            write_mask: gpu::ColorWrites::default(),
        }],
        multisample_state: gpu::MultisampleState::default(),
    })
}

/// The pipelines every film needs.
struct Tools {
    sampler: gpu::Sampler,
    card: gpu::RenderPipeline,
    half: gpu::RenderPipeline,
    copy: gpu::RenderPipeline,
    blur: gpu::RenderPipeline,
    glow_down: gpu::RenderPipeline,
    glow_up: gpu::RenderPipeline,
    streak: gpu::RenderPipeline,
    mix: gpu::RenderPipeline,
    film: gpu::RenderPipeline,
    show: gpu::RenderPipeline,
    /// Stands in for a scene that isn't compiled yet.
    wait: gpu::RenderPipeline,
}

/// The cover's colours, out of focus.
const WAIT: &str = "
@fragment
fn fs_wait(v: Full) -> @location(0) vec4<f32> {
    let p = centred(v.uv);
    return vec4<f32>(soft_at(v.uv) * 0.32 * (1.0 - 0.5 * dot(p, p)), 1.0);
}
";

impl Tools {
    fn new(gpu: &gpu::Context, format: gpu::TextureFormat) -> Self {
        use gpu::ShaderData as _;

        let shader = gpu.create_shader(gpu::ShaderDesc {
            source: include_str!("film.wgsl"),
        });
        shader.check_struct_size::<FilmParams>();
        shader.check_struct_size::<GlowParams>();
        shader.check_struct_size::<CardParams>();
        let core = gpu.create_shader(gpu::ShaderDesc {
            source: &format!("{}{WAIT}", include_str!("film_core.wgsl")),
        });
        core.check_struct_size::<LayerParams>();
        let layout = GlowData::layout();
        let make = |fragment: &str, format, blend| {
            pipeline(gpu, &shader, ["vs_full", fragment], &layout, format, blend)
        };
        Self {
            sampler: gpu.create_sampler(gpu::SamplerDesc {
                name: "film",
                mag_filter: gpu::FilterMode::Linear,
                min_filter: gpu::FilterMode::Linear,
                mipmap_filter: gpu::FilterMode::Linear,
                ..Default::default()
            }),
            card: pipeline(
                gpu,
                &shader,
                ["vs_card", "fs_card"],
                &CardData::layout(),
                format,
                Some(OVER),
            ),
            half: make("fs_half", format, None),
            copy: make("fs_half", HDR, None),
            blur: make("fs_blur", HDR, None),
            glow_down: make("fs_glow_down", HDR, None),
            glow_up: make("fs_glow_up", HDR, Some(ADD)),
            streak: make("fs_streak", HDR, None),
            mix: make("fs_mix", HDR, None),
            show: make("fs_show", format, Some(OVER)),
            film: pipeline(
                gpu,
                &shader,
                ["vs_full", "fs_film"],
                &FilmData::layout(),
                format,
                None,
            ),
            wait: pipeline(
                gpu,
                &core,
                ["vs_full", "fs_wait"],
                &SceneData::layout(),
                HDR,
                None,
            ),
        }
    }

    fn destroy(mut self, gpu: &gpu::Context) {
        for pipeline in [
            &mut self.card,
            &mut self.half,
            &mut self.copy,
            &mut self.blur,
            &mut self.glow_down,
            &mut self.glow_up,
            &mut self.streak,
            &mut self.mix,
            &mut self.film,
            &mut self.show,
            &mut self.wait,
        ] {
            gpu.destroy_render_pipeline(pipeline);
        }
        gpu.destroy_sampler(self.sampler);
    }
}

/// A compiled [`FilmScene`].
struct Compiled {
    picture: gpu::RenderPipeline,
    memory: Vec<gpu::RenderPipeline>,
    points: Option<gpu::RenderPipeline>,
    model: Option<Model>,
}

/// A [`FilmScene::model`]: its half floats until they are sent to the GPU, then its texture.
struct Model {
    size: [u32; 2],
    numbers: Vec<u16>,
    target: Option<Target>,
}

impl Model {
    fn new(png: &[u8]) -> image::ImageResult<Self> {
        let picture = image::load_from_memory_with_format(png, image::ImageFormat::Png)?.into_rgba16();
        Ok(Self {
            size: [picture.width(), picture.height()],
            numbers: picture.into_raw().into_iter().map(half).collect(),
            target: None,
        })
    }

    fn send(&mut self, gpu: &gpu::Context, encoder: &mut gpu::CommandEncoder, belt: &mut BufferBelt) {
        if self.target.is_some() {
            return;
        }
        let usage = gpu::TextureUsage::RESOURCE | gpu::TextureUsage::COPY;
        let target = Target::with_usage(gpu, "film model", HDR, self.size, 1, usage).0;
        encoder.init_texture(target.texture);
        let numbers = std::mem::take(&mut self.numbers);
        let data = belt.alloc_bytes(bytemuck::cast_slice(&numbers), gpu);
        encoder.transfer("film model").copy_buffer_to_texture(
            data,
            self.size[0] * 8,
            target.texture.into(),
            gpu::Extent {
                width: self.size[0],
                height: self.size[1],
                depth: 1,
            },
        );
        self.target = Some(target);
    }
}

/// `v / 65535` as a half float.
fn half(v: u16) -> u16 {
    let bits = (v as f32 / 65535.).to_bits();
    let exponent = (bits >> 23) as i32 - 112;
    match exponent {
        // Too small to tell from nothing.
        ..=0 => 0,
        _ => (((exponent as u32) << 10) + ((bits & 0x7f_ffff) + 0x1000 >> 13)) as u16,
    }
}

impl Compiled {
    fn new(gpu: &gpu::Context, scene: &FilmScene) -> Option<Self> {
        use gpu::ShaderData as _;

        let source = format!("{}\n{}", include_str!("film_core.wgsl"), scene.source);
        let shader = gpu
            .try_create_shader(gpu::ShaderDesc { source: &source })
            .map_err(|err| log::error!("film scene {}: {err}", scene.name))
            .ok()?;
        let layout = SceneData::layout();
        let make = |names, blend| pipeline(gpu, &shader, names, &layout, HDR, blend);
        Some(Self {
            picture: make(["vs_full", scene.entry], None),
            memory: scene
                .memory
                .iter()
                .map(|pass| make(["vs_full", pass.entry], None))
                .collect(),
            points: scene
                .points
                .map(|points| make([points.vertex, points.fragment], Some(ADD))),
            model: scene.model.and_then(|png| {
                Model::new(png)
                    .map_err(|err| log::error!("film scene {}: {err}", scene.name))
                    .ok()
            }),
        })
    }

    fn destroy(mut self, gpu: &gpu::Context) {
        for pipeline in std::iter::once(&mut self.picture)
            .chain(&mut self.memory)
            .chain(&mut self.points)
        {
            gpu.destroy_render_pipeline(pipeline);
        }
        if let Some(target) = self.model.and_then(|model| model.target) {
            target.destroy(gpu);
        }
    }
}

enum Scene {
    /// Being compiled on another thread.
    Working(Receiver<Option<Compiled>>),
    Ready(Compiled),
    /// It didn't compile.
    Broken,
}

/// The words of a frame, with ever smaller copies.
struct Words {
    target: Target,
    levels: Vec<gpu::TextureView>,
}

impl Words {
    fn destroy(self, gpu: &gpu::Context) {
        for view in self.levels {
            gpu.destroy_texture_view(view);
        }
        self.target.destroy(gpu);
    }
}

/// A texture on its way out, until the GPU is done with it.
enum Waste {
    Target(Target),
    Words(Words),
}

/// Renderer state for films, empty until the first one is painted.
#[derive(Default)]
pub(super) struct FilmRenderer {
    tools: Option<(gpu::TextureFormat, Tools)>,
    scenes: Vec<(&'static str, Scene)>,
    /// A 1x1 black texture for everything that isn't there.
    blank: Option<Target>,
    words: Option<Words>,
    /// Whether there was anything on the last frame's words.
    worded: bool,
    halo: [Option<Target>; 2],
    /// Both sides of every memory, and which one was drawn last.
    memory: [([Option<Target>; 2], usize); MEMORIES],
    now: Option<Target>,
    /// The last picture of the shot before, for soft cuts.
    hold: Option<Target>,
    held: bool,
    mixed: Option<Target>,
    glows: [Option<Target>; GLOWS],
    streaks: [Option<Target>; 2],
    /// The finished picture, and the last one of the film before.
    out: Option<Target>,
    before: Option<Target>,
    /// When the new film started to show over the one before.
    since: Option<Instant>,
    waste: Vec<(Waste, u32)>,
    take: Option<u64>,
    arrival: FilmArrival,
    serial: u64,
    soft_cuts: u64,
    /// Frames drawn of this take.
    count: u32,
    /// The scene isn't compiled yet.
    waiting: bool,
    used: bool,
    frame: u32,
    idle: u32,
}

fn pixels(size: [f32; 2]) -> [u32; 2] {
    size.map(|v| v.round().max(1.) as u32)
}

fn floats(size: [u32; 2]) -> [f32; 2] {
    size.map(|v| v as f32)
}

/// Draws one full picture into `to`.
fn paint<D: gpu::ShaderData>(
    encoder: &mut gpu::CommandEncoder,
    pipeline: &gpu::RenderPipeline,
    to: gpu::TextureView,
    keep: bool,
    data: &D,
) {
    let mut pass = begin(encoder, to, keep);
    let mut encoder = pass.with(pipeline);
    encoder.bind(0, data);
    encoder.draw(0, 3, 0, 1);
}

fn begin(
    encoder: &mut gpu::CommandEncoder,
    to: gpu::TextureView,
    keep: bool,
) -> gpu::RenderCommandEncoder<'_> {
    encoder.render(
        "film",
        gpu::RenderTargetSet {
            colors: &[gpu::RenderTarget {
                view: to,
                init_op: if keep {
                    gpu::InitOp::Load
                } else {
                    gpu::InitOp::Clear(gpu::TextureColor::TransparentBlack)
                },
                finish_op: gpu::FinishOp::Store,
            }],
            depth_stencil: None,
        },
    )
}

impl FilmRenderer {
    /// `slot`'s texture at `size`, and the one it replaces if there was one of another size.
    fn target(
        slot: &mut Option<Target>,
        waste: &mut Vec<(Waste, u32)>,
        frame: u32,
        gpu: &gpu::Context,
        encoder: &mut gpu::CommandEncoder,
        format: gpu::TextureFormat,
        size: [u32; 2],
    ) -> (Target, Option<Target>) {
        if let Some(target) = slot
            && target.size == size
        {
            return (*target, None);
        }
        let old = slot.take();
        waste.extend(old.map(|old| (Waste::Target(old), frame)));
        let new = Target::new(gpu, "film", format, size);
        encoder.init_texture(new.texture);
        *slot = Some(new);
        (new, old)
    }

    /// Whether the scene is compiled; starts on it the first time.
    fn compiled(&mut self, gpu: &Arc<gpu::Context>, scene: &'static FilmScene) -> bool {
        let at = match self.scenes.iter().position(|(name, _)| *name == scene.name) {
            Some(at) => at,
            None => {
                let (send, receive) = channel();
                let gpu = gpu.clone();
                let work = move || {
                    // Nobody waits for it anymore if the window was closed meanwhile.
                    if let Err(unsent) = send.send(Compiled::new(&gpu, scene))
                        && let Some(compiled) = unsent.0
                    {
                        compiled.destroy(&gpu);
                    }
                };
                let thread = std::thread::Builder::new().name("film scene".into());
                let state = match thread.spawn(work) {
                    Ok(_) => Scene::Working(receive),
                    Err(_) => Scene::Broken,
                };
                self.scenes.push((scene.name, state));
                self.scenes.len() - 1
            }
        };
        let state = &mut self.scenes[at].1;
        if let Scene::Working(receive) = state {
            match receive.try_recv() {
                Ok(Some(compiled)) => *state = Scene::Ready(compiled),
                Ok(None) | Err(TryRecvError::Disconnected) => *state = Scene::Broken,
                Err(TryRecvError::Empty) => {}
            }
            // One that doesn't compile is as ready as it will ever be.
            if !matches!(state, Scene::Working(_)) {
                crate::film::set_ready(Some(scene));
            }
        }
        matches!(state, Scene::Ready(_))
    }

    fn is_broken(&self, scene: &FilmScene) -> bool {
        self.scenes
            .iter()
            .any(|(name, state)| *name == scene.name && matches!(state, Scene::Broken))
    }

    /// Whether the pipelines were made for another kind of window. The GPU must be idle for
    /// the [`FilmRenderer::begin`] after this.
    pub(super) fn is_foreign(&self, format: gpu::TextureFormat) -> bool {
        self.tools.as_ref().is_some_and(|(own, _)| *own != format)
    }

    /// Gets ready for a frame. Returns the texture to draw the words into before
    /// [`FilmRenderer::draw`], or `None` if there is nothing new to draw.
    pub(super) fn begin(
        &mut self,
        gpu: &Arc<gpu::Context>,
        encoder: &mut gpu::CommandEncoder,
        format: gpu::TextureFormat,
        size: [u32; 2],
        placed: &PlacedFilm,
    ) -> Option<gpu::TextureView> {
        if self.is_foreign(format) {
            self.tools.take().unwrap().1.destroy(gpu);
        }
        self.tools
            .get_or_insert_with(|| (format, Tools::new(gpu, format)));
        self.used = true;
        let film = &placed.film;
        let ready = self.compiled(gpu, film.scene);
        if let Some(next) = film.next {
            self.compiled(gpu, next);
        }
        let same = self.take == Some(film.take);
        let fits = self.out.is_some_and(|out| out.size == size);
        let caught_up = self.waiting && ready;
        if same && fits && !caught_up && (self.serial == placed.serial || film.still && !self.waiting) {
            self.serial = placed.serial;
            return None;
        }
        self.serial = placed.serial;
        if !same || caught_up {
            // The last picture stays until the new film has one to show over it.
            if let Some(out) = self.out.take_if(|_| self.take.is_some()) {
                if let Some(older) = self.before.replace(out) {
                    self.waste.push((Waste::Target(older), self.frame));
                }
                self.since = None;
            }
            self.take = Some(film.take);
            self.arrival = film.arrival;
            self.soft_cuts = film.soft_cuts;
            self.count = 0;
            self.held = false;
        }
        self.waiting = !ready && !self.is_broken(film.scene);
        if self.waiting && self.before.is_some() {
            return None;
        }
        if self.before.is_some() && self.since.is_none() {
            self.since = Some(Instant::now());
        }
        if self.words.as_ref().is_none_or(|words| words.target.size != size) {
            if let Some(old) = self.words.take() {
                self.waste.push((Waste::Words(old), self.frame));
            }
            let count = LEVELS.min(size[0].max(size[1]).ilog2()).max(1);
            let (target, levels) = Target::with_levels(gpu, "film words", format, size, count);
            encoder.init_texture(target.texture);
            self.words = Some(Words { target, levels });
            self.worded = true;
        }
        self.words.as_ref().map(|words| words.levels[0])
    }

    /// Draws the film. The words are in the texture [`FilmRenderer::begin`] returned.
    pub(super) fn draw(
        &mut self,
        gpu: &Arc<gpu::Context>,
        encoder: &mut gpu::CommandEncoder,
        belt: &mut BufferBelt,
        atlas: &BladeAtlas,
        placed: &PlacedFilm,
    ) {
        let film = &placed.film;
        let (Some((format, tools)), Some(words)) = (&self.tools, &self.words) else {
            return;
        };
        let (format, sampler, frame) = (*format, tools.sampler, self.frame);
        let size = words.target.size;
        let screen = floats(size);
        let blank = *self.blank.get_or_insert_with(|| {
            let blank = Target::new(gpu, "film blank", HDR, [1, 1]);
            encoder.init_texture(blank.texture);
            drop(begin(encoder, blank.view, false));
            blank
        });
        let fresh = self.count == 0;
        self.count += 1;
        macro_rules! target {
            ($slot:expr, $size:expr) => {
                Self::target(
                    &mut $slot,
                    &mut self.waste,
                    frame,
                    gpu,
                    encoder,
                    HDR,
                    pixels($size),
                )
            };
        }
        let glow = |from: gpu::TextureView, texel: [f32; 2], amount: f32, kind: f32| GlowData {
            glow: GlowParams {
                texel,
                amount,
                kind,
            },
            t_source: from,
            t_glow: blank.view,
            s_linear: sampler,
        };

        // The words, their smaller copies and their light.
        draw_cards(encoder, tools, atlas, words, &placed.cards);
        let worded = !placed.cards.is_empty() || placed.words.len() > 0;
        let halo_size = [(HALO * screen[0] / screen[1]).min(HALO * 6.), HALO];
        let (halo, was) = target!(self.halo[0], halo_size);
        let (spare, _) = target!(self.halo[1], halo_size);
        let detail = (screen[1] / HOME).log2();
        if worded || self.worded || was.is_some() || fresh {
            for pair in words.levels.windows(2) {
                paint(encoder, &tools.half, pair[1], false, &glow(pair[0], [0.; 2], 1., 0.));
            }
            let step = [1. / halo_size[0], 1. / halo_size[1]];
            let level = (detail + 2.).max(0.);
            let mut blur = |to: Target, from, texel, kind| {
                paint(encoder, &tools.blur, to.view, false, &glow(from, texel, level, kind));
            };
            blur(spare, words.target.view, [1.2 * step[0], 0.], 1.);
            blur(halo, spare.view, [0., 1.2 * step[1]], 0.);
            blur(spare, halo.view, [2.6 * step[0], 0.], 0.);
            blur(halo, spare.view, [0., 2.6 * step[1]], 0.);
        }
        self.worded = worded;

        // How many pixels are drawn: large windows get an enlarged picture under sharp words.
        let scene = film.scene;
        let shrink = (scene.detail * 1e6 / (screen[0] * screen[1])).sqrt().min(1.) * film.speed;
        let base = screen.map(|v| v * shrink.clamp(0.1, 1.));
        let sharp = base.map(|v| v * scene.quality.clamp(0.1, 1.));
        let (mut params, image, soft) = params(placed, atlas, blank.view, sharp);
        params.extra[0] = self.count as f32;
        params.fine = [detail, detail.max(0.), 0., 0.];
        let layer = |params: LayerParams, belt: &mut BufferBelt| unsafe {
            belt.alloc_typed(&[params], gpu)
        };
        for (name, state) in &mut self.scenes {
            if let Scene::Ready(Compiled { model: Some(model), .. }) = state
                && *name == scene.name
            {
                model.send(gpu, encoder, belt);
            }
        }
        let compiled = self
            .scenes
            .iter()
            .find_map(|(name, state)| match state {
                Scene::Ready(compiled) if *name == scene.name => Some(compiled),
                _ => None,
            });

        let model = compiled
            .and_then(|c| c.model.as_ref()?.target.as_ref())
            .map(|target| target.view);

        // What the scene remembers.
        let mut seen = [blank.view; MEMORIES];
        let data = |b_layer, seen: [gpu::TextureView; MEMORIES]| SceneData {
            b_layer,
            t_image: image,
            t_soft: soft,
            t_words: words.target.view,
            t_halo: halo.view,
            t_flow: seen[0],
            t_dye: seen[1],
            t_sim2: seen[2],
            t_sim3: seen[3],
            t_sim4: seen[4],
            t_model: model.unwrap_or(blank.view),
            s_linear: sampler,
        };
        for (slot, (memory, pipeline)) in scene
            .memory
            .iter()
            .zip(compiled.iter().flat_map(|c| &c.memory))
            .take(MEMORIES)
            .enumerate()
        {
            let wanted = match memory.size {
                MemorySize::Share(share) => base.map(|v| v * share),
                MemorySize::Fixed(w, h) => floats([w, h]),
            };
            let (sides, last) = &mut self.memory[slot];
            let mut pair = [blank; 2];
            for (side, target) in pair.iter_mut().enumerate() {
                let (new, old) = target!(sides[side], wanted);
                *target = new;
                match old {
                    // Another resolution isn't a reason to forget.
                    Some(old) if !fresh && side == *last => {
                        paint(encoder, &tools.copy, new.view, false, &glow(old.view, [0.; 2], 1., 0.));
                    }
                    old if fresh || old.is_some() => drop(begin(encoder, new.view, false)),
                    _ => {}
                }
            }
            let steps = memory.steps.max(1);
            for _ in 0..steps {
                let (from, to) = (pair[*last], pair[1 - *last]);
                seen[slot] = from.view;
                let mut own = params;
                own.res = floats(to.size);
                own.extra[3] /= steps as f32;
                let b_layer = layer(own, belt);
                paint(encoder, pipeline, to.view, false, &data(b_layer, seen));
                seen[slot] = to.view;
                *last = 1 - *last;
            }
        }

        // The scene itself. A soft cut keeps the last picture and lets it fade over the new shot.
        if film.soft_cuts != self.soft_cuts {
            self.soft_cuts = film.soft_cuts;
            if !fresh && self.now.is_some() {
                std::mem::swap(&mut self.now, &mut self.hold);
                self.held = true;
            }
        }
        let (now, _) = target!(self.now, sharp);
        params.res = floats(now.size);
        params.fine[1] = (screen[1] / now.size[1] as f32).log2().max(0.);
        let b_layer = layer(params, belt);
        {
            let mut pass = begin(encoder, now.view, false);
            {
                let mut encoder = pass.with(compiled.map_or(&tools.wait, |c| &c.picture));
                encoder.bind(0, &data(b_layer, seen));
                encoder.draw(0, 3, 0, 1);
            }
            if let Some((points, pipeline)) = scene.points.zip(compiled.and_then(|c| c.points.as_ref())) {
                let mut encoder = pass.with(pipeline);
                encoder.bind(0, &data(b_layer, seen));
                encoder.draw(0, 4, 0, points.count);
            }
        }
        let mut shown = now;
        match self.hold {
            Some(hold) if self.held && film.show.dissolve > 0.002 => {
                (shown, _) = target!(self.mixed, sharp);
                let mut mix = glow(now.view, [0.; 2], smooth(film.show.dissolve), 0.);
                mix.t_glow = hold.view;
                paint(encoder, &tools.mix, shown.view, false, &mix);
            }
            _ => self.held = false,
        }

        // Bloom: ever larger, softer copies, added up again from the smallest.
        let mut glows = [shown; GLOWS];
        let mut from = shown;
        for i in 0..GLOWS {
            let share = 0.5f32.powi(i as i32 + 1);
            let (to, _) = target!(self.glows[i], base.map(|v| v * share));
            let texel = floats(from.size).map(|v| 1. / v);
            let first = (i == 0) as u32 as f32;
            paint(encoder, &tools.glow_down, to.view, false, &glow(from.view, texel, 1., first));
            glows[i] = to;
            from = to;
        }
        for pair in glows.windows(2).rev() {
            let texel = floats(pair[1].size).map(|v| 1. / v);
            paint(encoder, &tools.glow_up, pair[0].view, true, &glow(pair[1].view, texel, 1., 0.));
        }
        let camera = &film.camera;
        let mut streak = blank.view;
        if camera.streak > 0. {
            let share = [base[0] / 8., base[1] / 4.];
            let (a, _) = target!(self.streaks[0], share);
            let (b, _) = target!(self.streaks[1], share);
            let texel = [1. / a.size[0] as f32, 0.];
            paint(encoder, &tools.streak, a.view, false, &glow(shown.view, texel, 1.5, 1.));
            paint(encoder, &tools.streak, b.view, false, &glow(a.view, texel, 5., 0.));
            streak = b.view;
        }

        // The camera.
        let (out, _) = Self::target(
            &mut self.out,
            &mut self.waste,
            frame,
            gpu,
            encoder,
            format,
            size,
        );
        let film = FilmData {
            film: FilmParams {
                res: screen,
                time: film.motion.time,
                exposure: camera.exposure,
                shake: camera.shake,
                zoom: camera.zoom.max(0.01),
                roll: camera.roll,
                aberration: camera.aberration,
                bloom: camera.bloom,
                streak: camera.streak,
                grain: camera.grain,
                vignette: camera.vignette,
                letterbox: camera.letterbox,
                flash: camera.flash,
                vhs: camera.vhs,
                saturation: camera.saturation,
                contrast: camera.contrast,
                warmth: camera.warmth,
                radial: camera.radial,
                fade: camera.fade,
                words: if compiled.is_some() {
                    film.words.unwrap_or(0.)
                } else {
                    film.words.unwrap_or(2.2)
                },
                halation: camera.halation,
                frame: self.count as f32,
            },
            t_source: shown.view,
            t_glow: glows[0].view,
            t_streak: streak,
            t_words: words.target.view,
            s_linear: sampler,
        };
        paint(encoder, &tools.film, out.view, false, &film);
    }

    /// Puts the picture into the current pass, dissolving from the one before.
    pub(super) fn show(&self, pass: &mut gpu::RenderCommandEncoder, opacity: f32) {
        let Some((_, tools)) = &self.tools else {
            return;
        };
        let mut dark = 0.;
        let (source, over, amount) = match (self.out, self.before, self.since) {
            (Some(out), Some(before), Some(since)) => {
                let secs = self.arrival.secs();
                let left = if secs > 0. { 1. - since.elapsed().as_secs_f32() / secs } else { 0. };
                match self.arrival {
                    FilmArrival::Dissolve => (out, before, smooth(left)),
                    FilmArrival::Dip => {
                        dark = smooth(1. - (2. * left - 1.).abs());
                        let source = if left > 0.5 { before } else { out };
                        (source, source, 0.)
                    }
                    FilmArrival::Cut => (out, out, 0.),
                }
            }
            (_, Some(before), None) => (before, before, 0.),
            (Some(out), ..) => (out, out, 0.),
            _ => return,
        };
        let mut encoder = pass.with(&tools.show);
        encoder.bind(
            0,
            &GlowData {
                glow: GlowParams {
                    texel: [1. - dark, 0.],
                    amount,
                    kind: opacity,
                },
                t_source: source.view,
                t_glow: over.view,
                s_linear: tools.sampler,
            },
        );
        encoder.draw(0, 3, 0, 1);
    }

    /// Counts a finished frame; frees what the GPU is done with, and everything once no film
    /// has been shown for a while. The GPU must be done with all frames but the last.
    pub(super) fn after_frame(&mut self, gpu: &gpu::Context) {
        self.frame = self.frame.wrapping_add(1);
        if std::mem::take(&mut self.used) {
            self.idle = 0;
            let secs = self.arrival.secs();
            let done = |since: &Instant| since.elapsed().as_secs_f32() >= secs;
            if self.since.as_ref().is_some_and(done) {
                self.since = None;
                if let Some(before) = self.before.take() {
                    self.waste.push((Waste::Target(before), self.frame));
                }
            }
            crate::film::set_busy(self.waiting || self.before.is_some());
        } else if self.take.take().is_some() {
            // The next film is a new one, not a change of scenes.
            crate::film::set_busy(false);
            self.since = None;
            if let Some(before) = self.before.take() {
                self.waste.push((Waste::Target(before), self.frame));
            }
        } else if self.words.is_some() {
            self.idle += 1;
            if self.idle >= IDLE_FRAMES {
                self.free(gpu);
            }
        }
        let frame = self.frame;
        for (waste, _) in self
            .waste
            .extract_if(.., |(_, at)| frame.wrapping_sub(*at) >= SETTLED_FRAMES)
        {
            match waste {
                Waste::Target(target) => target.destroy(gpu),
                Waste::Words(words) => words.destroy(gpu),
            }
        }
    }

    /// Frees the textures. The GPU must not be using them.
    fn free(&mut self, gpu: &gpu::Context) {
        let sides = self.memory.iter_mut().flat_map(|(sides, _)| sides);
        for slot in sides
            .chain(&mut self.halo)
            .chain(&mut self.glows)
            .chain(&mut self.streaks)
            .chain([
                &mut self.blank,
                &mut self.now,
                &mut self.hold,
                &mut self.mixed,
                &mut self.out,
                &mut self.before,
            ])
        {
            if let Some(target) = slot.take() {
                target.destroy(gpu);
            }
        }
        if let Some(words) = self.words.take() {
            words.destroy(gpu);
        }
        for (waste, _) in self.waste.drain(..) {
            match waste {
                Waste::Target(target) => target.destroy(gpu),
                Waste::Words(words) => words.destroy(gpu),
            }
        }
        (self.take, self.since, self.idle) = (None, None, 0);
    }

    /// Frees everything. The GPU must be idle.
    pub(super) fn destroy(&mut self, gpu: &gpu::Context) {
        self.free(gpu);
        crate::film::set_ready(None);
        for (_, scene) in self.scenes.drain(..) {
            match scene {
                Scene::Ready(compiled) => compiled.destroy(gpu),
                // Waits for the thread, which uses the GPU's context.
                Scene::Working(receive) => {
                    if let Ok(Some(compiled)) = receive.recv() {
                        compiled.destroy(gpu);
                    }
                }
                Scene::Broken => {}
            }
        }
        if let Some((_, tools)) = self.tools.take() {
            tools.destroy(gpu);
        }
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Lays pictures over the painted words.
fn draw_cards(
    encoder: &mut gpu::CommandEncoder,
    tools: &Tools,
    atlas: &BladeAtlas,
    words: &Words,
    cards: &[PlacedCard],
) {
    if cards.is_empty() {
        return;
    }
    let [width, height] = floats(words.target.size);
    let mut pass = begin(encoder, words.levels[0], true);
    let mut encoder = pass.with(&tools.card);
    for card in cards {
        let (view, uv, _) = placed(atlas, &card.tile);
        let [a, b, c, d, e, f] = card.turn;
        encoder.bind(
            0,
            &CardData {
                card: CardParams {
                    turn: [a, b, c, d],
                    move_: [e, f, width, height],
                    at: card.place,
                    uv,
                },
                glow: GlowParams {
                    texel: [0.; 2],
                    amount: card.alpha,
                    kind: 0.,
                },
                t_source: view,
                s_linear: tools.sampler,
            },
        );
        encoder.draw(0, 4, 0, 1);
    }
}

fn params(
    placed_film: &PlacedFilm,
    atlas: &BladeAtlas,
    blank: gpu::TextureView,
    res: [f32; 2],
) -> (LayerParams, gpu::TextureView, gpu::TextureView) {
    let whole = |tile: &Option<AtlasTile>| match tile {
        Some(tile) => placed(atlas, tile),
        None => (blank, [0., 0., 1., 1.], [1.; 4]),
    };
    let (image, image_uv, image_px) = whole(&placed_film.image);
    let (soft, soft_uv, soft_px) = whole(&placed_film.soft);
    let film = &placed_film.film;
    let (m, s) = (&film.motion, &film.show);
    let params = LayerParams {
        res,
        time: m.time,
        travel: m.travel,
        beat: m.beat,
        bass: m.bass,
        mid: m.mid,
        high: m.high,
        energy: m.energy,
        seed: m.seed,
        age: m.age,
        progress: m.progress,
        focus: m.focus,
        alpha: 1.,
        has_image: placed_film.image.is_some() as u32 as f32,
        has_soft: placed_film.soft.is_some() as u32 as f32,
        shot: m.shot,
        image_uv,
        image_px,
        soft_uv,
        soft_px,
        palette: film.palette.map(|[r, g, b]| [r, g, b, 1.]),
        bands: m.bands,
        cut: s.cut,
        hit: s.hit,
        text_box: s.text_box,
        extra: [0., s.text, s.title, s.dt],
        pace: [s.pace[0], s.pace[1], s.pace[2], s.dissolve],
        dance: [s.dance[0], s.dance[1], s.dance[2], 0.],
        fine: [0.; 4],
        notes: s.notes,
        knobs: s.knobs,
    };
    (params, image, soft)
}
