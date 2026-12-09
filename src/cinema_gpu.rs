//! Hardware-accelerated 3D WGSL GPU compute shader renderer for Cinema Mode (`wgpu 30`).
//!
//! Runs `src/cinema.wgsl` natively on Vulkan / Metal, evaluating every terminal cell
//! in parallel on the GPU:
//! - True 3D perspective camera (full 180° turn-arounds & 360° orbits)
//! - 3D ray-plane ASCII/Braille lyrics with 3D block extrusion + 6 lyric-adaptive TextFX shaders
//! - 3D spinning wireframe ASCII/Braille props (Chanel bag, Diamond, Supercar, Saturn, Crown, etc.)
//! - 3D world-space ASCII environmental particles ('$', '*', '/', '♥', '^', '♪', etc.)
//! - Steady Bayer-dithered ANSI-256 mood backdrop for zero ConHost screen tearing

use bytemuck::{Pod, Zeroable};
use ratatui::{
    layout::Rect,
    style::{Color, Modifier, Style},
    Frame,
};
use std::sync::mpsc;

pub const MAX_GPU_WORDS: usize = 128;
pub const MAX_GPU_GLYPHS: usize = 4096; // chars (2 u32s per char)
pub const MAX_GPU_SHOCKS: usize = 8;
pub const MAX_GPU_PARTS: usize = 160;
pub const MAX_GPU_EDGES: usize = 192;
const MAX_BACKDROP_PX: usize = 512 * 288;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct GpuUniforms {
    pub cols: u32,
    pub rows: u32,
    pub word_count: u32,
    pub shock_count: u32,

    pub part_count: u32,
    pub edge_count: u32,
    pub backdrop_w: u32,
    pub backdrop_h: u32,

    pub mood_id: u32,
    pub flags: u32,
    pub _pad0: u32,
    pub _pad1: u32,

    pub fov_scale: f32,
    pub time: f32,
    pub bass: f32,
    pub glitch: f32,

    pub motion: f32,
    pub cut_flash: f32,
    pub kb_zoom: f32,
    pub kb_pan_x: f32,

    pub kb_pan_y: f32,
    pub bright_scale: f32,
    pub glitch_px: f32,
    /// 0..1 cinematic letterbox bar amount
    pub letterbox: f32,

    pub cam_pos: [f32; 4],
    pub cam_right: [f32; 4],
    pub cam_up: [f32; 4],
    pub cam_fwd: [f32; 4],

    pub mood_grade: [f32; 4],
    pub col_bg: [f32; 4],
    pub col_accent: [f32; 4],
    pub col_gold: [f32; 4],
    pub col_bright: [f32; 4],
    pub col_faint: [f32; 4],
    /// (ray_origin_x_px, ray_origin_y_px, light_rays, vhs)
    pub fx_a: [f32; 4],
    /// (mirror, vignette_pulse, chroma_split, film_grain)
    pub fx_b: [f32; 4],
    /// (duotone, contrast, grid_n, invert)
    pub fx_c: [f32; 4],
    pub col_duo_a: [f32; 4],
    pub col_duo_b: [f32; 4],
    /// (beat cut-out freeze, build-up progress, radial zoom blur, impact frame 0..1)
    pub fx_d: [f32; 4],
    /// (backdrop rotation rad, backdrop shake/pan x, backdrop shake/pan y, anamorphic flare/aura 0..1)
    pub fx_e: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct GpuWord {
    pub pos_pxw: [f32; 4],
    pub right_sung: [f32; 4],
    pub down_exp: [f32; 4],
    pub norm_wave: [f32; 4],
    pub bounds: [f32; 4],

    pub char_offset: u32,
    pub char_len: u32,
    pub fg_lit: u32,
    pub fg_unsung: u32,

    pub wflags: u32,
    pub text_fx: u32,
    pub seed: u32,
    pub _pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct GpuShockwave {
    pub scx: f32,
    pub scy: f32,
    pub r_scr: f32,
    pub progress: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct GpuParticle {
    pub sx: f32,
    pub sy: f32,
    pub life: f32,
    pub color_rgb: u32,
    pub glyph: u32,
    pub depth: f32,
    pub _pad0: u32,
    pub _pad1: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct GpuEdge {
    pub ax: f32,
    pub ay: f32,
    pub bx: f32,
    pub by: f32,

    pub min_x: f32,
    pub max_x: f32,
    pub min_y: f32,
    pub max_y: f32,

    pub depth: f32,
    pub thick: f32,
    pub color_rgb: u32,
    pub flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct GpuCell {
    pub codepoint: u32,
    pub fg_rgb: u32,
    pub bg_rgb: u32,
    pub flags: u32,
}

pub struct CinemaGpu {
    pub adapter_name: String,
    pub backend_name: String,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    bgl: wgpu::BindGroupLayout,

    uniform_buf: wgpu::Buffer,
    words_buf: wgpu::Buffer,
    glyphs_buf: wgpu::Buffer,
    shocks_buf: wgpu::Buffer,
    parts_buf: wgpu::Buffer,
    backdrop_buf: wgpu::Buffer,
    edges_buf: wgpu::Buffer,

    out_buf: wgpu::Buffer,
    staging_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    out_cap_cells: usize,

    uploaded_backdrop_ptr: usize,
    uploaded_backdrop_len: usize,
    packed_backdrop_scratch: Vec<u32>,
}

impl CinemaGpu {
    /// Initializes a native 3D GPU compute pipeline compiling `src/cinema.wgsl`.
    #[allow(dead_code)]
    pub fn try_init() -> Option<Self> {
        Self::init_detailed().ok()
    }

    /// Like `try_init`, but says WHY the GPU couldn't be used (shown in the Cinema HUD
    /// and by `itmp gpu-info`). Tries Vulkan/Metal first, then any other backend.
    pub fn init_detailed() -> Result<Self, String> {
        let mut errors = Vec::new();
        for backends in [wgpu::Backends::PRIMARY, wgpu::Backends::all()] {
            match std::panic::catch_unwind(|| Self::init_with(backends)) {
                Ok(Ok(gpu)) => return Ok(gpu),
                Ok(Err(e)) => errors.push(e),
                Err(_) => errors.push("GPU init panicked".into()),
            }
        }
        errors.dedup();
        Err(errors.join("; "))
    }

    fn init_with(backends: wgpu::Backends) -> Result<Self, String> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backends;
        let instance = wgpu::Instance::new(desc);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU adapter ({e})"))?;

        let info = adapter.get_info();
        if info.device_type == wgpu::DeviceType::Cpu {
            return Err(format!("only a software renderer was found ({})", info.name));
        }
        let adapter_name = info.name.clone();
        let backend_name = format!("{:?}", info.backend);

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("itmp-cinema-gpu"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
            memory_hints: wgpu::MemoryHints::Performance,
            ..Default::default()
        }))
        .map_err(|e| format!("{adapter_name}: device request failed ({e})"))?;
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("itmp-cinema-3d-wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("cinema.wgsl").into()),
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cinema-bgl"),
            entries: &[
                bgl_entry(0, wgpu::BufferBindingType::Uniform),
                bgl_entry(1, wgpu::BufferBindingType::Storage { read_only: true }),
                bgl_entry(2, wgpu::BufferBindingType::Storage { read_only: true }),
                bgl_entry(3, wgpu::BufferBindingType::Storage { read_only: true }),
                bgl_entry(4, wgpu::BufferBindingType::Storage { read_only: true }),
                bgl_entry(5, wgpu::BufferBindingType::Storage { read_only: true }),
                bgl_entry(6, wgpu::BufferBindingType::Storage { read_only: false }),
                bgl_entry(7, wgpu::BufferBindingType::Storage { read_only: true }),
            ],
        });

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cinema-pipe-layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });

        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("cinema-compute"),
            layout: Some(&layout),
            module: &shader,
            entry_point: Some("main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cinema-uniforms"),
            size: std::mem::size_of::<GpuUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let words_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cinema-words"),
            size: (MAX_GPU_WORDS * std::mem::size_of::<GpuWord>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let glyphs_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cinema-glyphs"),
            size: (MAX_GPU_GLYPHS * 2 * std::mem::size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shocks_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cinema-shocks"),
            size: (MAX_GPU_SHOCKS * std::mem::size_of::<GpuShockwave>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let parts_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cinema-parts"),
            size: (MAX_GPU_PARTS * std::mem::size_of::<GpuParticle>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let backdrop_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cinema-backdrop"),
            size: (MAX_BACKDROP_PX * std::mem::size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let edges_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("cinema-edges"),
            size: (MAX_GPU_EDGES * std::mem::size_of::<GpuEdge>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let init_cap = 240 * 80;
        let (out_buf, staging_buf) = create_output_pair(&device, init_cap);
        let bind_group = create_bind_group(
            &device,
            &bgl,
            &uniform_buf,
            &words_buf,
            &glyphs_buf,
            &shocks_buf,
            &parts_buf,
            &backdrop_buf,
            &out_buf,
            &edges_buf,
        );

        if let Some(err) = pollster::block_on(scope.pop()) {
            return Err(format!("{adapter_name}: shader/pipeline error: {err}"));
        }

        Ok(Self {
            adapter_name,
            backend_name,
            device,
            queue,
            pipeline,
            bgl,
            uniform_buf,
            words_buf,
            glyphs_buf,
            shocks_buf,
            parts_buf,
            backdrop_buf,
            edges_buf,
            out_buf,
            staging_buf,
            bind_group,
            out_cap_cells: init_cap,
            uploaded_backdrop_ptr: 0,
            uploaded_backdrop_len: 0,
            packed_backdrop_scratch: Vec::new(),
        })
    }

    pub fn short_label(&self) -> String {
        let short = self
            .adapter_name
            .replace("NVIDIA GeForce ", "")
            .replace("AMD Radeon ", "")
            .replace("Intel(R) ", "");
        format!("3D WGSL · {short} ({})", self.backend_name)
    }

    pub fn ensure_backdrop(&mut self, rgb: &[[u8; 3]]) {
        let ptr = rgb.as_ptr() as usize;
        let len = rgb.len().min(MAX_BACKDROP_PX);
        if self.uploaded_backdrop_ptr == ptr && self.uploaded_backdrop_len == len {
            return;
        }
        self.packed_backdrop_scratch.clear();
        self.packed_backdrop_scratch.reserve(len);
        for &[r, g, b] in rgb.iter().take(len) {
            self.packed_backdrop_scratch
                .push(((r as u32) << 16) | ((g as u32) << 8) | (b as u32));
        }
        if !self.packed_backdrop_scratch.is_empty() {
            self.queue.write_buffer(
                &self.backdrop_buf,
                0,
                bytemuck::cast_slice(&self.packed_backdrop_scratch),
            );
        }
        self.uploaded_backdrop_ptr = ptr;
        self.uploaded_backdrop_len = len;
    }

    fn ensure_output_cap(&mut self, cells: usize) {
        if cells <= self.out_cap_cells {
            return;
        }
        let next_cap = cells.next_power_of_two().max(4096);
        let (out_buf, staging_buf) = create_output_pair(&self.device, next_cap);
        self.bind_group = create_bind_group(
            &self.device,
            &self.bgl,
            &self.uniform_buf,
            &self.words_buf,
            &self.glyphs_buf,
            &self.shocks_buf,
            &self.parts_buf,
            &self.backdrop_buf,
            &out_buf,
            &self.edges_buf,
        );
        self.out_buf = out_buf;
        self.staging_buf = staging_buf;
        self.out_cap_cells = next_cap;
    }

    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_to_frame(
        &mut self,
        uniforms: &GpuUniforms,
        words: &[GpuWord],
        glyphs: &[u32],
        shocks: &[GpuShockwave],
        parts: &[GpuParticle],
        edges: &[GpuEdge],
        f: &mut Frame,
        area: Rect,
    ) -> bool {
        let cols = area.width as usize;
        let rows = area.height as usize;
        if cols * rows == 0 {
            return true;
        }
        let mut u = *uniforms;
        u.cols = cols as u32;
        u.rows = rows as u32;
        self.run_cells(&u, words, glyphs, shocks, parts, edges, |cells| {
            let buf = f.buffer_mut();
            for r in 0..rows {
                let y = area.y + r as u16;
                let row_off = r * cols;
                for c in 0..cols {
                    let gc = cells[row_off + c];
                    let ch = char::from_u32(gc.codepoint).unwrap_or(' ');
                    let bg = Color::Indexed((gc.bg_rgb & 255) as u8);
                    let cell = &mut buf[(area.x + c as u16, y)];
                    if ch == ' ' {
                        cell.set_char(' ').set_style(Style::default().bg(bg));
                    } else {
                        let fg = Color::Rgb(
                            ((gc.fg_rgb >> 16) & 255) as u8,
                            ((gc.fg_rgb >> 8) & 255) as u8,
                            (gc.fg_rgb & 255) as u8,
                        );
                        let mut st = Style::default().fg(fg).bg(bg);
                        if (gc.flags & 1) != 0 {
                            st = st.add_modifier(Modifier::BOLD);
                        }
                        cell.set_char(ch).set_style(st);
                    }
                }
            }
        })
        .is_some()
    }

    /// Backdrop-only dispatch for native renderers: `uniforms.flags` should carry bit 16
    /// (true-colour output). Fills `out` with one `0xRRGGBB` per cell, row-major.
    pub fn dispatch_rgb(
        &mut self,
        uniforms: &GpuUniforms,
        shocks: &[GpuShockwave],
        out: &mut Vec<u32>,
    ) -> bool {
        if uniforms.cols == 0 || uniforms.rows == 0 {
            return false;
        }
        self.run_cells(uniforms, &[], &[], shocks, &[], &[], |cells| {
            out.clear();
            out.extend(cells.iter().map(|c| c.bg_rgb));
        })
        .is_some()
    }

    /// Uploads the scene, runs the shader over `uniforms.cols`×`uniforms.rows` cells and
    /// hands the read-back cells to `read`.
    #[allow(clippy::too_many_arguments)]
    fn run_cells<R>(
        &mut self,
        uniforms: &GpuUniforms,
        words: &[GpuWord],
        glyphs: &[u32],
        shocks: &[GpuShockwave],
        parts: &[GpuParticle],
        edges: &[GpuEdge],
        read: impl FnOnce(&[GpuCell]) -> R,
    ) -> Option<R> {
        let cols = uniforms.cols as usize;
        let rows = uniforms.rows as usize;
        let cell_count = cols * rows;
        if cell_count == 0 {
            return None;
        }
        self.ensure_output_cap(cell_count);

        self.queue
            .write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(uniforms));
        if !words.is_empty() {
            let slice = &words[..words.len().min(MAX_GPU_WORDS)];
            self.queue
                .write_buffer(&self.words_buf, 0, bytemuck::cast_slice(slice));
        }
        if !glyphs.is_empty() {
            let slice = &glyphs[..glyphs.len().min(MAX_GPU_GLYPHS * 2)];
            self.queue
                .write_buffer(&self.glyphs_buf, 0, bytemuck::cast_slice(slice));
        }
        if !shocks.is_empty() {
            let slice = &shocks[..shocks.len().min(MAX_GPU_SHOCKS)];
            self.queue
                .write_buffer(&self.shocks_buf, 0, bytemuck::cast_slice(slice));
        }
        if !parts.is_empty() {
            let slice = &parts[..parts.len().min(MAX_GPU_PARTS)];
            self.queue
                .write_buffer(&self.parts_buf, 0, bytemuck::cast_slice(slice));
        }
        if !edges.is_empty() {
            let slice = &edges[..edges.len().min(MAX_GPU_EDGES)];
            self.queue
                .write_buffer(&self.edges_buf, 0, bytemuck::cast_slice(slice));
        }

        let byte_len = (cell_count * std::mem::size_of::<GpuCell>()) as u64;
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("cinema-enc"),
            });
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("cinema-pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.dispatch_workgroups((cols as u32).div_ceil(16), (rows as u32).div_ceil(8), 1);
        }
        enc.copy_buffer_to_buffer(&self.out_buf, 0, &self.staging_buf, 0, byte_len);
        self.queue.submit(Some(enc.finish()));

        let slice = self.staging_buf.slice(0..byte_len);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        if rx.recv().ok().and_then(|r| r.ok()).is_none() {
            return None;
        }
        let out = {
            let Ok(data) = slice.get_mapped_range() else {
                self.staging_buf.unmap();
                return None;
            };
            read(bytemuck::cast_slice(&data))
        };
        self.staging_buf.unmap();
        Some(out)
    }

    #[cfg(test)]
    fn dispatch_to_vec(
        &mut self,
        uniforms: &GpuUniforms,
        words: &[GpuWord],
        glyphs: &[u32],
        edges: &[GpuEdge],
        parts: &[GpuParticle],
    ) -> Option<Vec<GpuCell>> {
        let cols = uniforms.cols as usize;
        let rows = uniforms.rows as usize;
        let cell_count = cols * rows;
        self.ensure_output_cap(cell_count);
        self.queue
            .write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(uniforms));
        if !words.is_empty() {
            self.queue
                .write_buffer(&self.words_buf, 0, bytemuck::cast_slice(words));
        }
        if !glyphs.is_empty() {
            self.queue
                .write_buffer(&self.glyphs_buf, 0, bytemuck::cast_slice(glyphs));
        }
        if !edges.is_empty() {
            self.queue
                .write_buffer(&self.edges_buf, 0, bytemuck::cast_slice(edges));
        }
        if !parts.is_empty() {
            self.queue
                .write_buffer(&self.parts_buf, 0, bytemuck::cast_slice(parts));
        }
        let byte_len = (cell_count * std::mem::size_of::<GpuCell>()) as u64;
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: None,
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.dispatch_workgroups((cols as u32).div_ceil(16), (rows as u32).div_ceil(8), 1);
        }
        enc.copy_buffer_to_buffer(&self.out_buf, 0, &self.staging_buf, 0, byte_len);
        self.queue.submit(Some(enc.finish()));
        let slice = self.staging_buf.slice(0..byte_len);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().ok()?.ok()?;
        let out = {
            let Ok(data) = slice.get_mapped_range() else {
                self.staging_buf.unmap();
                return None;
            };
            let cells: &[GpuCell] = bytemuck::cast_slice(&data);
            cells.to_vec()
        };
        self.staging_buf.unmap();
        Some(out)
    }
}

fn bgl_entry(binding: u32, ty: wgpu::BufferBindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn create_output_pair(device: &wgpu::Device, cells: usize) -> (wgpu::Buffer, wgpu::Buffer) {
    let bytes = (cells * std::mem::size_of::<GpuCell>()) as u64;
    let out_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cinema-out"),
        size: bytes,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let staging_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("cinema-staging"),
        size: bytes,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    (out_buf, staging_buf)
}

#[allow(clippy::too_many_arguments)]
fn create_bind_group(
    device: &wgpu::Device,
    bgl: &wgpu::BindGroupLayout,
    uniform_buf: &wgpu::Buffer,
    words_buf: &wgpu::Buffer,
    glyphs_buf: &wgpu::Buffer,
    shocks_buf: &wgpu::Buffer,
    parts_buf: &wgpu::Buffer,
    backdrop_buf: &wgpu::Buffer,
    out_buf: &wgpu::Buffer,
    edges_buf: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("cinema-bg"),
        layout: bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: words_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: glyphs_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: shocks_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: parts_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: backdrop_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: out_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: edges_buf.as_entire_binding(),
            },
        ],
    })
}

pub fn color_to_vec4(c: Color) -> [f32; 4] {
    match c {
        Color::Rgb(r, g, b) => [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0],
        _ => [0.1, 0.1, 0.12, 1.0],
    }
}

pub fn color_to_u32(c: Color) -> u32 {
    match c {
        Color::Rgb(r, g, b) => ((r as u32) << 16) | ((g as u32) << 8) | (b as u32),
        _ => 0x00EAEAEA,
    }
}

pub fn pack_glyph_5x7(rows: [u8; 7]) -> [u32; 2] {
    let w0 = (rows[0] as u32)
        | ((rows[1] as u32) << 8)
        | ((rows[2] as u32) << 16)
        | ((rows[3] as u32) << 24);
    let w1 = (rows[4] as u32) | ((rows[5] as u32) << 8) | ((rows[6] as u32) << 16);
    [w0, w1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wgsl_shader_compiles_and_dispatches_on_gpu() {
        let Some(mut gpu) = CinemaGpu::try_init() else {
            return;
        };
        let uniforms = GpuUniforms {
            cols: 120,
            rows: 40,
            word_count: 1,
            shock_count: 0,
            part_count: 1,
            edge_count: 1,
            backdrop_w: 0,
            backdrop_h: 0,
            mood_id: 1,
            flags: 0,
            _pad0: 0,
            _pad1: 0,
            fov_scale: 1.5,
            time: 1.25,
            bass: 0.65,
            glitch: 0.25,
            motion: 0.6,
            cut_flash: 0.0,
            kb_zoom: 1.08,
            kb_pan_x: 0.0,
            kb_pan_y: 0.0,
            bright_scale: 0.30,
            glitch_px: 1.2,
            letterbox: 0.0,
            cam_pos: [0.0, 0.0, 0.0, 0.0],
            cam_right: [1.0, 0.0, 0.0, 0.0],
            cam_up: [0.0, 1.0, 0.0, 0.0],
            cam_fwd: [0.0, 0.0, 1.0, 0.0],
            mood_grade: [1.0, 1.0, 1.0, 1.0],
            col_bg: [0.05, 0.05, 0.08, 1.0],
            col_accent: [0.25, 0.80, 0.95, 1.0],
            col_gold: [0.95, 0.78, 0.28, 1.0],
            col_bright: [0.96, 0.96, 0.98, 1.0],
            col_faint: [0.25, 0.28, 0.35, 1.0],
            fx_a: [120.0, 80.0, 0.5, 0.5],
            fx_b: [1.0, 0.5, 0.5, 0.5],
            fx_c: [0.8, 1.2, 3.0, 1.0],
            col_duo_a: [0.0, 0.0, 0.1, 1.0],
            col_duo_b: [1.0, 0.8, 0.5, 1.0],
            fx_d: [0.5, 0.5, 0.25, 0.0],
            fx_e: [0.0, 0.0, 0.0, 0.4],
        };
        // 3D word floating directly in front of camera at z = 65
        let inv_s = 1.0 / 3.2f32;
        let word = GpuWord {
            pos_pxw: [0.0, 0.0, 65.0, 11.0],
            right_sung: [inv_s, 0.0, 0.0, 12.0],
            down_exp: [0.0, inv_s, 0.0, 0.0],
            norm_wave: [0.0, 0.0, -1.0, 0.0],
            bounds: [40.0, 200.0, 20.0, 140.0],
            char_offset: 0,
            char_len: 2,
            fg_lit: 0x00FFFFFF,
            fg_unsung: 0x00555555,
            wflags: 1 | 2 | 8 | (7 << 8),
            text_fx: 1, // ChromeShine
            seed: 42,
            _pad: 0,
        };
        let edge = GpuEdge {
            ax: 40.0,
            ay: 30.0,
            bx: 100.0,
            by: 90.0,
            min_x: 38.0,
            max_x: 102.0,
            min_y: 28.0,
            max_y: 92.0,
            depth: 80.0,
            thick: 1.2,
            color_rgb: 0x00FFD700,
            flags: 1,
        };
        let dollar_bill = GpuParticle {
            sx: 30.0,
            sy: 24.0,
            life: 0.9,
            color_rgb: 0x0045E875,
            glyph: '$' as u32,
            depth: 50.0,
            _pad0: 0,
            _pad1: 0,
        };
        let g0 = pack_glyph_5x7([0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11]);
        let g1 = pack_glyph_5x7([0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E]);
        let glyphs = [g0[0], g0[1], g1[0], g1[1]];

        let cells = gpu
            .dispatch_to_vec(&uniforms, &[word], &glyphs, &[edge], &[dollar_bill])
            .expect("GPU dispatch should succeed");
        let t0 = std::time::Instant::now();
        for _ in 0..10 {
            let _ = gpu
                .dispatch_to_vec(&uniforms, &[word], &glyphs, &[edge], &[dollar_bill])
                .expect("GPU steady-state dispatch should succeed");
        }
        let avg_ms = t0.elapsed().as_secs_f64() * 100.0;
        let braille_cells = cells
            .iter()
            .filter(|c| (0x2801..=0x28FF).contains(&c.codepoint))
            .count();
        let dollar_cells = cells.iter().filter(|c| c.codepoint == '$' as u32).count();
        assert_eq!(cells.len(), 120 * 40);
        assert!(braille_cells > 20, "expected 3D Braille cells, got {braille_cells}");
        assert!(dollar_cells >= 1, "expected 3D world-space '$' particle cell");
        eprintln!(
            "[3D GPU TEST] {} ({}) rendered 120x40 3D frame ({braille_cells} Braille + {dollar_cells} '$' cells) in {avg_ms:.2} ms/frame avg",
            gpu.adapter_name, gpu.backend_name
        );
    }
}

