//! Draws [`crate::stage`]: scenes and post-processing, between the window's normal batches.
//!
//! The pipelines and textures only exist while something uses them.

use super::BladeAtlas;
use crate::{
    AtlasTile, Bounds, Corners, ScaledPixels,
    stage::{BANDS, COLORS, Lens, PlacedLayer, PlacedStage, StageScene},
};
use blade_graphics as gpu;
use blade_util::BufferBelt;
use bytemuck::{Pod, Zeroable};
use std::sync::Arc;

/// The format light is added up in.
const HDR: gpu::TextureFormat = gpu::TextureFormat::Rgba16Float;
/// Sizes of glow, each half of the one before.
const GLOWS: usize = 6;
/// Frames without a stage or lens after which everything is freed.
const IDLE_FRAMES: u32 = 120;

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
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PlaceParams {
    viewport: [f32; 2],
    opacity: f32,
    dim: f32,
    bounds: [f32; 4],
    radii: [f32; 4],
    frame: f32,
    pad: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GlowParams {
    texel: [f32; 2],
    threshold: f32,
    strength: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LensParams {
    res: [f32; 2],
    time: f32,
    aberration: f32,
    shake: [f32; 2],
    zoom: f32,
    roll: f32,
    bloom: f32,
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
    pad: f32,
}

#[derive(blade_macros::ShaderData)]
struct SceneData {
    b_layer: gpu::BufferPiece,
    t_image: gpu::TextureView,
    t_soft: gpu::TextureView,
    s_linear: gpu::Sampler,
}

#[derive(blade_macros::ShaderData)]
struct PlaceData {
    place: PlaceParams,
    t_source: gpu::TextureView,
    s_linear: gpu::Sampler,
}

#[derive(blade_macros::ShaderData)]
struct GlowData {
    glow: GlowParams,
    t_source: gpu::TextureView,
    s_linear: gpu::Sampler,
}

#[derive(blade_macros::ShaderData)]
struct LensData {
    lens: LensParams,
    t_source: gpu::TextureView,
    t_glow: gpu::TextureView,
    s_linear: gpu::Sampler,
}

#[derive(Clone, Copy)]
pub(super) struct Target {
    pub texture: gpu::Texture,
    pub view: gpu::TextureView,
    pub size: [u32; 2],
}

impl Target {
    pub fn new(gpu: &gpu::Context, name: &str, format: gpu::TextureFormat, size: [u32; 2]) -> Self {
        Self::with_levels(gpu, name, format, size, 1).0
    }

    /// With `count` ever smaller copies of itself, and a view of each of them if that's more
    /// than one.
    pub fn with_levels(
        gpu: &gpu::Context,
        name: &str,
        format: gpu::TextureFormat,
        size: [u32; 2],
        count: u32,
    ) -> (Self, Vec<gpu::TextureView>) {
        let usage = gpu::TextureUsage::RESOURCE | gpu::TextureUsage::TARGET;
        Self::with_usage(gpu, name, format, size, count, usage)
    }

    pub fn with_usage(
        gpu: &gpu::Context,
        name: &str,
        format: gpu::TextureFormat,
        size: [u32; 2],
        count: u32,
        usage: gpu::TextureUsage,
    ) -> (Self, Vec<gpu::TextureView>) {
        let size = [size[0].max(1), size[1].max(1)];
        let texture = gpu.create_texture(gpu::TextureDesc {
            name,
            format,
            size: gpu::Extent {
                width: size[0],
                height: size[1],
                depth: 1,
            },
            array_layer_count: 1,
            mip_level_count: count,
            sample_count: 1,
            dimension: gpu::TextureDimension::D2,
            usage,
            external: None,
        });
        let view = gpu.create_texture_view(
            texture,
            gpu::TextureViewDesc {
                name,
                format,
                dimension: gpu::ViewDimension::D2,
                subresources: &Default::default(),
            },
        );
        let level = |base_mip_level| {
            gpu.create_texture_view(
                texture,
                gpu::TextureViewDesc {
                    name,
                    format,
                    dimension: gpu::ViewDimension::D2,
                    subresources: &gpu::TextureSubresources {
                        base_mip_level,
                        mip_level_count: std::num::NonZeroU32::new(1),
                        ..Default::default()
                    },
                },
            )
        };
        let levels = if count > 1 { (0..count).map(level).collect() } else { Vec::new() };
        let target = Self {
            texture,
            view,
            size,
        };
        (target, levels)
    }

    pub fn destroy(self, gpu: &gpu::Context) {
        gpu.destroy_texture_view(self.view);
        gpu.destroy_texture(self.texture);
    }
}

struct Pipelines {
    shader: gpu::Shader,
    scenes: [Option<gpu::RenderPipeline>; StageScene::COUNT],
    place: gpu::RenderPipeline,
    glow_first: gpu::RenderPipeline,
    glow_down: gpu::RenderPipeline,
    glow_up: gpu::RenderPipeline,
    lens: gpu::RenderPipeline,
}

/// Renderer state for stages and lenses, empty until the first one is painted.
#[derive(Default)]
pub(super) struct StageRenderer {
    pipelines: Option<Pipelines>,
    surface: Option<(gpu::TextureFormat, bool)>,
    /// A 1x1 texture for layers without a picture.
    blank: Option<Target>,
    scene: Option<Target>,
    canvas: Option<Target>,
    glows: Vec<Target>,
    idle: u32,
    frame: u32,
}

fn pipeline(
    gpu: &gpu::Context,
    shader: &gpu::Shader,
    name: &str,
    vertex: &str,
    layout: &gpu::ShaderDataLayout,
    format: gpu::TextureFormat,
    blend: Option<gpu::BlendState>,
) -> gpu::RenderPipeline {
    gpu.create_render_pipeline(gpu::RenderPipelineDesc {
        name,
        data_layouts: &[layout],
        vertex: shader.at(vertex),
        vertex_fetches: &[],
        primitive: gpu::PrimitiveState {
            topology: if vertex == "vs_place" {
                gpu::PrimitiveTopology::TriangleStrip
            } else {
                gpu::PrimitiveTopology::TriangleList
            },
            ..Default::default()
        },
        depth_stencil: None,
        fragment: Some(shader.at(name)),
        color_targets: &[gpu::ColorTargetState {
            format,
            blend,
            write_mask: gpu::ColorWrites::default(),
        }],
        multisample_state: gpu::MultisampleState::default(),
    })
}

impl Pipelines {
    fn new(gpu: &gpu::Context, format: gpu::TextureFormat, premultiplied: bool) -> Self {
        use gpu::ShaderData as _;

        let shader = gpu.create_shader(gpu::ShaderDesc {
            source: include_str!("stage.wgsl"),
        });
        shader.check_struct_size::<LayerParams>();
        shader.check_struct_size::<PlaceParams>();
        shader.check_struct_size::<GlowParams>();
        shader.check_struct_size::<LensParams>();
        let over = if premultiplied {
            gpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING
        } else {
            gpu::BlendState::ALPHA_BLENDING
        };
        let glow = GlowData::layout();
        let add = gpu::BlendState {
            color: gpu::BlendComponent::ADDITIVE,
            alpha: gpu::BlendComponent::ADDITIVE,
        };
        Self {
            place: pipeline(
                gpu,
                &shader,
                "fs_place",
                "vs_place",
                &PlaceData::layout(),
                format,
                Some(over),
            ),
            glow_first: pipeline(gpu, &shader, "fs_glow_first", "vs_full", &glow, HDR, None),
            glow_down: pipeline(gpu, &shader, "fs_glow_down", "vs_full", &glow, HDR, None),
            glow_up: pipeline(gpu, &shader, "fs_glow_up", "vs_full", &glow, HDR, Some(add)),
            lens: pipeline(
                gpu,
                &shader,
                "fs_lens",
                "vs_full",
                &LensData::layout(),
                format,
                None,
            ),
            scenes: Default::default(),
            shader,
        }
    }

    fn scene(&mut self, gpu: &gpu::Context, scene: StageScene) -> &gpu::RenderPipeline {
        use gpu::ShaderData as _;

        let shader = &self.shader;
        self.scenes[scene as usize].get_or_insert_with(|| {
            pipeline(
                gpu,
                shader,
                scene.entry(),
                "vs_full",
                &SceneData::layout(),
                HDR,
                Some(gpu::BlendState::ALPHA_BLENDING),
            )
        })
    }

    fn destroy(&mut self, gpu: &gpu::Context) {
        for scene in self.scenes.iter_mut().flatten() {
            gpu.destroy_render_pipeline(scene);
        }
        for pipeline in [
            &mut self.place,
            &mut self.glow_first,
            &mut self.glow_down,
            &mut self.glow_up,
            &mut self.lens,
        ] {
            gpu.destroy_render_pipeline(pipeline);
        }
    }
}

/// Origin and size of a tile in its texture's coordinates, then its size in pixels.
pub(super) fn placed(atlas: &BladeAtlas, tile: &AtlasTile) -> (gpu::TextureView, [f32; 4], [f32; 4]) {
    let info = atlas.get_texture_info(tile.texture_id);
    let [tw, th] = info.size;
    let (x, y) = (tile.bounds.origin.x.0 as f32, tile.bounds.origin.y.0 as f32);
    let (w, h) = (
        tile.bounds.size.width.0.max(1) as f32,
        tile.bounds.size.height.0.max(1) as f32,
    );
    (
        info.raw_view,
        [x / tw, y / th, w / tw, h / th],
        [w, h, tw, th],
    )
}

fn rect(bounds: &Bounds<ScaledPixels>) -> [f32; 4] {
    [
        bounds.origin.x.0,
        bounds.origin.y.0,
        bounds.size.width.0,
        bounds.size.height.0,
    ]
}

fn radii(corners: &Corners<ScaledPixels>) -> [f32; 4] {
    [
        corners.top_left.0,
        corners.top_right.0,
        corners.bottom_right.0,
        corners.bottom_left.0,
    ]
}

impl StageRenderer {
    /// Makes sure the pipelines exist for this surface.
    fn ensure_pipelines(&mut self, gpu: &gpu::Context, format: gpu::TextureFormat, pre: bool) {
        if self.surface != Some((format, pre)) {
            if let Some(mut pipelines) = self.pipelines.take() {
                pipelines.destroy(gpu);
            }
            self.surface = Some((format, pre));
        }
        self.pipelines
            .get_or_insert_with(|| Pipelines::new(gpu, format, pre));
    }

    /// Draws the stage's layers into their own texture. Call before the main pass.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_scene(
        &mut self,
        gpu: &Arc<gpu::Context>,
        encoder: &mut gpu::CommandEncoder,
        belt: &mut BufferBelt,
        atlas: &BladeAtlas,
        sampler: gpu::Sampler,
        surface: (gpu::TextureFormat, bool),
        stage: &PlacedStage,
    ) {
        self.ensure_pipelines(gpu, surface.0, surface.1);
        let quality = stage.quality.clamp(0.1, 1.);
        let size = [
            (stage.bounds.size.width.0 * quality).round().max(1.) as u32,
            (stage.bounds.size.height.0 * quality).round().max(1.) as u32,
        ];
        let target = match self.scene {
            Some(target) if target.size == size => target,
            old => {
                if let Some(old) = old {
                    old.destroy(gpu);
                }
                let target = Target::new(gpu, "stage", HDR, size);
                encoder.init_texture(target.texture);
                *self.scene.insert(target)
            }
        };
        let blank = *self.blank.get_or_insert_with(|| {
            let blank = Target::new(gpu, "stage blank", HDR, [1, 1]);
            encoder.init_texture(blank.texture);
            blank
        });
        let pipelines = self.pipelines.as_mut().unwrap();
        let elapsed = (crate::anim::time() - stage.painted_at).clamp(0., 5.);
        let mut pass = encoder.render(
            "stage",
            gpu::RenderTargetSet {
                colors: &[gpu::RenderTarget {
                    view: target.view,
                    init_op: gpu::InitOp::Clear(gpu::TextureColor::OpaqueBlack),
                    finish_op: gpu::FinishOp::Store,
                }],
                depth_stencil: None,
            },
        );
        for layer in &stage.layers {
            let (params, image, soft) = layer_params(layer, atlas, blank.view, size, elapsed);
            let b_layer = unsafe { belt.alloc_typed(&[params], gpu) };
            let mut encoder = pass.with(pipelines.scene(gpu, layer.scene));
            encoder.bind(
                0,
                &SceneData {
                    b_layer,
                    t_image: image,
                    t_soft: soft,
                    s_linear: sampler,
                },
            );
            encoder.draw(0, 3, 0, 1);
        }
    }

    /// Puts the drawn stage into the current pass.
    pub(super) fn place(
        &self,
        pass: &mut gpu::RenderCommandEncoder,
        sampler: gpu::Sampler,
        viewport: [f32; 2],
        stage: &PlacedStage,
    ) {
        let (Some(pipelines), Some(scene)) = (&self.pipelines, &self.scene) else {
            return;
        };
        let mut encoder = pass.with(&pipelines.place);
        encoder.bind(
            0,
            &PlaceData {
                place: PlaceParams {
                    viewport,
                    opacity: stage.opacity,
                    dim: stage.dim,
                    bounds: rect(&stage.bounds),
                    radii: radii(&stage.corner_radii),
                    frame: (self.frame % 1024) as f32,
                    pad: [0.; 3],
                },
                t_source: scene.view,
                s_linear: sampler,
            },
        );
        encoder.draw(0, 4, 0, 1);
    }

    /// The texture everything below the lens is drawn into.
    pub(super) fn canvas(
        &mut self,
        gpu: &gpu::Context,
        encoder: &mut gpu::CommandEncoder,
        surface: (gpu::TextureFormat, bool),
        size: [u32; 2],
    ) -> gpu::TextureView {
        self.ensure_pipelines(gpu, surface.0, surface.1);
        if self.canvas.is_none_or(|canvas| canvas.size != size) {
            self.destroy_canvas(gpu);
            let canvas = Target::new(gpu, "lens canvas", surface.0, size);
            encoder.init_texture(canvas.texture);
            self.canvas = Some(canvas);
            let mut glow = [size[0] / 2, size[1] / 2];
            for _ in 0..GLOWS {
                let target = Target::new(gpu, "lens glow", HDR, glow);
                encoder.init_texture(target.texture);
                self.glows.push(target);
                glow = [(glow[0] / 2).max(1), (glow[1] / 2).max(1)];
            }
        }
        self.canvas.unwrap().view
    }

    /// Spreads the canvas' bright parts over ever larger, softer copies and adds them up.
    pub(super) fn draw_glow(&self, encoder: &mut gpu::CommandEncoder, sampler: gpu::Sampler) {
        let (Some(pipelines), Some(canvas)) = (&self.pipelines, &self.canvas) else {
            return;
        };
        let mut blit = |name: &str,
                        pipeline: &gpu::RenderPipeline,
                        from: &Target,
                        to: &Target,
                        keep: bool,
                        strength: f32| {
            let mut pass = encoder.render(
                name,
                gpu::RenderTargetSet {
                    colors: &[gpu::RenderTarget {
                        view: to.view,
                        init_op: if keep {
                            gpu::InitOp::Load
                        } else {
                            gpu::InitOp::Clear(gpu::TextureColor::TransparentBlack)
                        },
                        finish_op: gpu::FinishOp::Store,
                    }],
                    depth_stencil: None,
                },
            );
            let mut encoder = pass.with(pipeline);
            encoder.bind(
                0,
                &GlowData {
                    glow: GlowParams {
                        texel: [1. / from.size[0] as f32, 1. / from.size[1] as f32],
                        threshold: 0.5,
                        strength,
                    },
                    t_source: from.view,
                    s_linear: sampler,
                },
            );
            encoder.draw(0, 3, 0, 1);
        };
        blit(
            "glow first",
            &pipelines.glow_first,
            canvas,
            &self.glows[0],
            false,
            1.,
        );
        for pair in self.glows.windows(2) {
            blit(
                "glow down",
                &pipelines.glow_down,
                &pair[0],
                &pair[1],
                false,
                1.,
            );
        }
        for pair in self.glows.windows(2).rev() {
            blit("glow up", &pipelines.glow_up, &pair[1], &pair[0], true, 0.8);
        }
    }

    /// Films the canvas into the current pass.
    pub(super) fn film(
        &self,
        pass: &mut gpu::RenderCommandEncoder,
        sampler: gpu::Sampler,
        time: f32,
        lens: &Lens,
    ) {
        let (Some(pipelines), Some(canvas)) = (&self.pipelines, &self.canvas) else {
            return;
        };
        let mut encoder = pass.with(&pipelines.lens);
        encoder.bind(
            0,
            &LensData {
                lens: LensParams {
                    res: [canvas.size[0] as f32, canvas.size[1] as f32],
                    time,
                    aberration: lens.aberration,
                    shake: lens.shake,
                    zoom: lens.zoom.max(0.01),
                    roll: lens.roll,
                    bloom: lens.bloom,
                    grain: lens.grain,
                    vignette: lens.vignette,
                    letterbox: lens.letterbox,
                    flash: lens.flash,
                    vhs: lens.vhs,
                    saturation: lens.saturation,
                    contrast: lens.contrast,
                    warmth: lens.warmth,
                    radial: lens.radial,
                    fade: lens.fade,
                    pad: 0.,
                },
                t_source: canvas.view,
                t_glow: self.glows[0].view,
                s_linear: sampler,
            },
        );
        encoder.draw(0, 3, 0, 1);
    }

    /// Counts a finished frame; frees everything once it has gone unused for a while.
    /// The GPU must be done with all frames but the last.
    pub(super) fn after_frame(&mut self, used: bool, gpu: &gpu::Context) {
        self.frame = self.frame.wrapping_add(1);
        if used {
            self.idle = 0;
        } else if self.scene.is_some() || self.canvas.is_some() {
            self.idle += 1;
            if self.idle >= IDLE_FRAMES {
                self.destroy_targets(gpu);
            }
        }
    }

    fn destroy_canvas(&mut self, gpu: &gpu::Context) {
        for target in self.canvas.take().into_iter().chain(self.glows.drain(..)) {
            target.destroy(gpu);
        }
    }

    /// Frees the textures. The GPU must not be using them.
    pub(super) fn destroy_targets(&mut self, gpu: &gpu::Context) {
        self.destroy_canvas(gpu);
        for target in self.scene.take().into_iter().chain(self.blank.take()) {
            target.destroy(gpu);
        }
        self.idle = 0;
    }

    /// Frees everything. The GPU must be idle.
    pub(super) fn destroy(&mut self, gpu: &gpu::Context) {
        self.destroy_targets(gpu);
        if let Some(mut pipelines) = self.pipelines.take() {
            pipelines.destroy(gpu);
        }
    }

    /// Whether drawing this will replace a texture the last frame may still be using.
    pub(super) fn will_resize(&self, stage: Option<&PlacedStage>, canvas: Option<[u32; 2]>) -> bool {
        let scene = stage.zip(self.scene).is_some_and(|(stage, target)| {
            let quality = stage.quality.clamp(0.1, 1.);
            target.size
                != [
                    (stage.bounds.size.width.0 * quality).round().max(1.) as u32,
                    (stage.bounds.size.height.0 * quality).round().max(1.) as u32,
                ]
        });
        scene
            || canvas
                .zip(self.canvas)
                .is_some_and(|(size, target)| target.size != size)
    }
}

fn layer_params(
    layer: &PlacedLayer,
    atlas: &BladeAtlas,
    blank: gpu::TextureView,
    size: [u32; 2],
    elapsed: f32,
) -> (LayerParams, gpu::TextureView, gpu::TextureView) {
    let whole = ([0., 0., 1., 1.], [1.; 4]);
    let (image, image_uv, image_px) = match &layer.image {
        Some(tile) => placed(atlas, tile),
        None => (blank, whole.0, whole.1),
    };
    let (soft, soft_uv, soft_px) = match &layer.soft {
        Some(tile) => placed(atlas, tile),
        None => (blank, whole.0, whole.1),
    };
    let m = &layer.motion;
    let run = elapsed * m.rate;
    let params = LayerParams {
        res: [size[0] as f32, size[1] as f32],
        time: m.time + run,
        travel: m.travel + run,
        beat: m.beat,
        bass: m.bass,
        mid: m.mid,
        high: m.high,
        energy: m.energy,
        seed: m.seed,
        age: m.age + run,
        progress: m.progress,
        focus: m.focus,
        alpha: layer.alpha,
        has_image: layer.image.is_some() as u32 as f32,
        has_soft: layer.soft.is_some() as u32 as f32,
        shot: m.shot,
        image_uv,
        image_px,
        soft_uv,
        soft_px,
        palette: layer.palette.map(|[r, g, b]| [r, g, b, 1.]),
        bands: m.bands,
    };
    (params, image, soft)
}
