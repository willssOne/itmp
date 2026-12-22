//! Optional AI spatial surround encoder.
//!
//! Runs `scripts/surround51.py` (Meta HTDemucs 6-stem neural source separation + per-stem
//! spatial localization + FFmpeg encoding) in its own virtualenv, one song at a time, and
//! caches the upmix beside the track, rendered for the sound server's speaker layout:
//!
//! - 5.1 outputs: `<stem>.51.ac3` (Dolby Digital AC-3 640 kbps, the original format).
//! - every other layout: `<stem>.<label without dots>.flac` (24-bit FLAC, e.g. `.71.flac`,
//!   `.512.flac`). Its channel order is the render map, see [`Layout::render_positions`].

use crate::cache::home_dir;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::{
    collections::VecDeque,
    env, fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Condvar, Mutex},
    thread,
};

const SCRIPT: &str = include_str!("../scripts/surround51.py");

/// Most channels one rendered file carries; wider outputs get the best subset.
const MAX_RENDER_CHANNELS: usize = 8;

#[cfg(target_os = "linux")]
extern "C" {
    fn prctl(option: i32, arg2: usize, arg3: usize, arg4: usize, arg5: usize) -> i32;
}

#[derive(Debug, Clone)]
pub struct EncodeInfo {
    pub device: String,
    pub elapsed_sec: f64,
    pub bitrate: String,
}

/// A speaker position, named like PulseAudio's channel map (`pactl list sinks`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pos {
    FrontLeft,
    FrontRight,
    FrontCenter,
    Lfe,
    RearLeft,
    RearRight,
    RearCenter,
    SideLeft,
    SideRight,
    FrontLeftOfCenter,
    FrontRightOfCenter,
    Mono,
    TopCenter,
    TopFrontLeft,
    TopFrontRight,
    TopFrontCenter,
    TopRearLeft,
    TopRearRight,
    TopRearCenter,
    /// Anything else (`aux0`.., unknown names).
    Aux,
}

impl Pos {
    pub fn from_pactl(name: &str) -> Pos {
        match name.trim() {
            "front-left" => Pos::FrontLeft,
            "front-right" => Pos::FrontRight,
            "front-center" => Pos::FrontCenter,
            "lfe" => Pos::Lfe,
            "rear-left" => Pos::RearLeft,
            "rear-right" => Pos::RearRight,
            "rear-center" => Pos::RearCenter,
            "side-left" => Pos::SideLeft,
            "side-right" => Pos::SideRight,
            "front-left-of-center" => Pos::FrontLeftOfCenter,
            "front-right-of-center" => Pos::FrontRightOfCenter,
            "mono" => Pos::Mono,
            "top-center" => Pos::TopCenter,
            "top-front-left" => Pos::TopFrontLeft,
            "top-front-right" => Pos::TopFrontRight,
            "top-front-center" => Pos::TopFrontCenter,
            "top-rear-left" => Pos::TopRearLeft,
            "top-rear-right" => Pos::TopRearRight,
            "top-rear-center" => Pos::TopRearCenter,
            _ => Pos::Aux,
        }
    }

    /// The pactl name, as `scripts/surround51.py --layout` expects it.
    pub fn pactl_name(self) -> &'static str {
        match self {
            Pos::FrontLeft => "front-left",
            Pos::FrontRight => "front-right",
            Pos::FrontCenter => "front-center",
            Pos::Lfe => "lfe",
            Pos::RearLeft => "rear-left",
            Pos::RearRight => "rear-right",
            Pos::RearCenter => "rear-center",
            Pos::SideLeft => "side-left",
            Pos::SideRight => "side-right",
            Pos::FrontLeftOfCenter => "front-left-of-center",
            Pos::FrontRightOfCenter => "front-right-of-center",
            Pos::Mono => "mono",
            Pos::TopCenter => "top-center",
            Pos::TopFrontLeft => "top-front-left",
            Pos::TopFrontRight => "top-front-right",
            Pos::TopFrontCenter => "top-front-center",
            Pos::TopRearLeft => "top-rear-left",
            Pos::TopRearRight => "top-rear-right",
            Pos::TopRearCenter => "top-rear-center",
            Pos::Aux => "aux0",
        }
    }

    fn is_lfe(self) -> bool {
        self == Pos::Lfe
    }

    fn is_top(self) -> bool {
        matches!(
            self,
            Pos::TopCenter
                | Pos::TopFrontLeft
                | Pos::TopFrontRight
                | Pos::TopFrontCenter
                | Pos::TopRearLeft
                | Pos::TopRearRight
                | Pos::TopRearCenter
        )
    }
}

/// Speaker layout of an output, e.g. 5.1 or 7.1.4.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub positions: Vec<Pos>,
}

impl Layout {
    /// The 5.1 layout (FL FR FC LFE RL RR), used where the output can't be inspected.
    pub fn default_51() -> Layout {
        Layout { positions: canonical(5, 1, 0) }
    }

    pub fn from_pactl(names: &[&str]) -> Layout {
        Layout { positions: names.iter().map(|n| Pos::from_pactl(n)).collect() }
    }

    /// (bed, LFE, top) counts. Two LFE-like entries count as `.2`.
    fn counts(&self) -> (usize, usize, usize) {
        let lfe = self.positions.iter().filter(|p| p.is_lfe()).count().min(2);
        let tops = self.positions.iter().filter(|p| p.is_top()).count();
        let bed = self.positions.iter().filter(|p| !p.is_lfe() && !p.is_top()).count();
        (bed, lfe, tops)
    }

    /// `<bed>.<lfe>[.<tops>]`, e.g. "7.1", "5.1.2", "4.0".
    pub fn label(&self) -> String {
        let (bed, lfe, tops) = self.counts();
        if tops > 0 {
            format!("{bed}.{lfe}.{tops}")
        } else {
            format!("{bed}.{lfe}")
        }
    }

    /// The label without dots, as cache file names carry it ("71", "512").
    pub fn tag(&self) -> String {
        let (bed, lfe, tops) = self.counts();
        if tops > 0 {
            format!("{bed}{lfe}{tops}")
        } else {
            format!("{bed}{lfe}")
        }
    }

    /// 5.1 keeps the original AC-3 file and render path.
    pub fn is_51(&self) -> bool {
        self.counts() == (5, 1, 0)
    }

    /// The canonical layout a cache tag was rendered for (`"71"` -> 7.1, `"512"` -> 5.1.2).
    pub fn from_tag(tag: &str) -> Option<Layout> {
        let digits = tag.chars().map(|c| c.to_digit(10).map(|d| d as usize)).collect::<Option<Vec<usize>>>()?;
        let (bed, lfe, tops) = match digits.as_slice() {
            [b, l] => (*b, *l, 0),
            [b, l, t] => (*b, *l, *t),
            _ => return None,
        };
        (bed >= 1 && bed + lfe + tops >= 3).then(|| Layout { positions: canonical(bed, lfe, tops) })
    }

    /// Channels a surround file carries, in file order. Wider layouts keep the bed, then the
    /// LFE, then the top front pair, up to [`MAX_RENDER_CHANNELS`]. Depends only on the counts,
    /// so the player can recover the order from the file name.
    pub fn render_positions(&self) -> Vec<Pos> {
        let (bed, lfe, tops) = self.counts();
        let mut positions = canonical(bed, lfe, tops);
        positions.truncate(MAX_RENDER_CHANNELS);
        positions
    }

    /// `render_positions` as the comma list `--layout` takes.
    pub fn render_arg(&self) -> String {
        self.render_positions().iter().map(|p| p.pactl_name()).collect::<Vec<_>>().join(",")
    }
}

/// Canonical speaker order for a bed/LFE/top count: front bed, LFE, rear and side bed, tops.
/// This is the FLAC channel order, so it must not change once files exist.
fn canonical(bed: usize, lfe: usize, tops: usize) -> Vec<Pos> {
    use Pos::*;
    let bed_list = match bed {
        0 => vec![],
        1 => vec![FrontCenter],
        2 => vec![FrontLeft, FrontRight],
        3 => vec![FrontLeft, FrontRight, FrontCenter],
        4 => vec![FrontLeft, FrontRight, RearLeft, RearRight],
        5 => vec![FrontLeft, FrontRight, FrontCenter, RearLeft, RearRight],
        6 => vec![FrontLeft, FrontRight, FrontCenter, RearLeft, RearCenter, RearRight],
        7 => vec![FrontLeft, FrontRight, FrontCenter, RearLeft, RearRight, SideLeft, SideRight],
        _ => {
            let mut v = vec![FrontLeft, FrontRight, FrontCenter, RearLeft, RearRight, SideLeft, SideRight, RearCenter];
            v.resize(bed, Aux);
            v
        }
    };
    let (front, rear): (Vec<Pos>, Vec<Pos>) =
        bed_list.into_iter().partition(|p| matches!(p, FrontLeft | FrontRight | FrontCenter));
    let top_list = [TopFrontLeft, TopFrontRight, TopRearLeft, TopRearRight, TopCenter, TopFrontCenter, TopRearCenter];
    let tops_v: Vec<Pos> = if tops == 1 {
        vec![TopCenter]
    } else {
        top_list.iter().copied().take(tops).collect()
    };
    let mut v = front;
    v.extend(std::iter::repeat(Lfe).take(lfe));
    v.extend(rear);
    v.extend(tops_v);
    v
}

/// Speaker order assumed for an unlabelled stream with `channels` channels (FFmpeg's defaults).
pub fn default_positions(channels: usize) -> Vec<Pos> {
    use Pos::*;
    match channels {
        1 => vec![Mono],
        2 => vec![FrontLeft, FrontRight],
        3 => vec![FrontLeft, FrontRight, FrontCenter],
        4 => vec![FrontLeft, FrontRight, RearLeft, RearRight],
        5 => vec![FrontLeft, FrontRight, FrontCenter, RearLeft, RearRight],
        6 => vec![FrontLeft, FrontRight, FrontCenter, Lfe, RearLeft, RearRight],
        7 => vec![FrontLeft, FrontRight, FrontCenter, Lfe, RearCenter, SideLeft, SideRight],
        8 => vec![FrontLeft, FrontRight, FrontCenter, Lfe, RearLeft, RearRight, SideLeft, SideRight],
        n => vec![Aux; n],
    }
}

fn surround_home() -> PathBuf {
    if let Ok(xdg) = env::var("XDG_DATA_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("itmp-surround");
        }
    }
    #[cfg(windows)]
    if let Ok(local) = env::var("LOCALAPPDATA") {
        if !local.trim().is_empty() {
            return PathBuf::from(local).join("itmp-surround");
        }
    }
    home_dir().join(".local/share").join("itmp-surround")
}

fn python() -> PathBuf {
    #[cfg(windows)]
    {
        surround_home().join("venv").join("Scripts").join("python.exe")
    }
    #[cfg(not(windows))]
    {
        surround_home().join("venv/bin/python")
    }
}

fn ready_marker() -> PathBuf {
    surround_home().join(".ready")
}

/// GPU backend a PyTorch build targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuBackend {
    /// NVIDIA, through CUDA.
    Cuda,
    /// AMD Radeon, through ROCm/HIP (Linux only). PyTorch exposes it as the "cuda" device.
    Rocm,
}

impl GpuBackend {
    pub fn label(self) -> &'static str {
        match self {
            GpuBackend::Cuda => "CUDA",
            GpuBackend::Rocm => "ROCm",
        }
    }

    pub fn vendor(self) -> &'static str {
        match self {
            GpuBackend::Cuda => "NVIDIA",
            GpuBackend::Rocm => "AMD",
        }
    }
}

/// CUDA version the NVIDIA driver supports (from `nvidia-smi`), or `None` without an
/// NVIDIA GPU. Checked once per run.
pub fn nvidia_cuda() -> Option<(u32, u32)> {
    static CUDA: std::sync::OnceLock<Option<(u32, u32)>> = std::sync::OnceLock::new();
    *CUDA.get_or_init(|| {
        if cfg!(target_os = "macos") {
            return None;
        }
        let mut cmd = crate::proc::cmd("nvidia-smi");
        cmd.stdin(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let out = cmd.output().ok().filter(|o| o.status.success())?;
        parse_cuda_version(&String::from_utf8_lossy(&out.stdout))
    })
}

/// Finds "CUDA Version: 13.2" (or the newer "CUDA UMD Version: 13.5") in `nvidia-smi` output.
fn parse_cuda_version(text: &str) -> Option<(u32, u32)> {
    let i = text.find("CUDA Version:").map(|i| i + "CUDA Version:".len()).or_else(|| {
        text.find("CUDA UMD Version:").map(|i| i + "CUDA UMD Version:".len())
    })?;
    let v = text[i..].split_whitespace().next()?;
    let (maj, min) = v.split_once('.')?;
    Some((maj.parse().ok()?, min.trim_end_matches(|c: char| !c.is_ascii_digit()).parse().ok()?))
}

/// PyTorch's CUDA wheel index for a driver, newest build the driver can run.
fn torch_cuda_index(cuda: (u32, u32)) -> Option<&'static str> {
    const BUILDS: [((u32, u32), &str); 7] = [
        ((13, 2), "cu132"),
        ((13, 0), "cu130"),
        ((12, 8), "cu128"),
        ((12, 6), "cu126"),
        ((12, 4), "cu124"),
        ((12, 1), "cu121"),
        ((11, 8), "cu118"),
    ];
    BUILDS.iter().find(|(v, _)| *v <= cuda).map(|(_, tag)| *tag)
}

/// PyTorch's ROCm wheel index. rocm7.2 ships kernels for RDNA2 (gfx1030), RDNA3
/// (gfx1100-1103), RDNA3.5 (gfx1150/1151) and RDNA4 (gfx1200/1201); the newer rocm10.x
/// builds dropped RDNA2, so don't bump this without checking the wheel's gfx list.
/// The wheels bundle the ROCm runtime: only the in-kernel amdgpu driver is needed.
const TORCH_ROCM_INDEX: &str = "rocm7.2";

/// An AMD GPU that ROCm can drive, read from the amdgpu KFD topology in sysfs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AmdGpu {
    /// LLVM target, e.g. "gfx1100".
    pub gfx: String,
    /// Position among the GPU agents, as `ROCR_VISIBLE_DEVICES` counts them.
    pub index: usize,
    /// How many GPU agents ROCm sees in total.
    pub count: usize,
}

/// The AMD GPU AI Surround should use: the one with the most SIMDs (the discrete card over
/// an APU's iGPU). `None` without an AMD GPU, without `/dev/kfd`, or off Linux x86_64
/// (PyTorch has no ROCm wheels elsewhere). Checked once per run.
pub fn amd_gpu() -> Option<AmdGpu> {
    static AMD: std::sync::OnceLock<Option<AmdGpu>> = std::sync::OnceLock::new();
    AMD.get_or_init(|| {
        if !cfg!(all(target_os = "linux", target_arch = "x86_64")) || !Path::new("/dev/kfd").exists() {
            return None;
        }
        let mut nodes: Vec<(u32, String)> = fs::read_dir("/sys/class/kfd/kfd/topology/nodes")
            .ok()?
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_str()?.parse::<u32>().ok()?;
                Some((n, fs::read_to_string(e.path().join("properties")).ok()?))
            })
            .collect();
        nodes.sort_by_key(|(n, _)| *n);
        pick_amd_gpu(nodes.iter().map(|(_, p)| p.as_str()))
    })
    .clone()
}

/// Picks the AMD GPU from KFD node `properties` files, given in node order.
fn pick_amd_gpu<'a>(nodes: impl Iterator<Item = &'a str>) -> Option<AmdGpu> {
    let prop = |text: &str, key: &str| -> u64 {
        text.lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix(' ')?.trim().parse().ok())
            .unwrap_or(0)
    };
    // CPU agents report gfx_target_version 0 and aren't counted by ROCR_VISIBLE_DEVICES.
    let gpus: Vec<(u64, u64, u64)> = nodes
        .map(|p| (prop(p, "gfx_target_version"), prop(p, "simd_count"), prop(p, "vendor_id")))
        .filter(|(gfx, _, _)| *gfx != 0)
        .collect();
    let (index, &(gfx, _, _)) = gpus
        .iter()
        .enumerate()
        .filter(|(_, (_, _, vendor))| *vendor == 0x1002)
        .max_by_key(|(i, (_, simds, _))| (*simds, std::cmp::Reverse(*i)))?;
    // gfx_target_version is major*10000 + minor*100 + stepping; the name spells minor and
    // stepping as hex digits (gfx90a is 90010, gfx1031 is 100301).
    let gfx = format!("gfx{}{:x}{:x}", gfx / 10000, gfx / 100 % 100, gfx % 100);
    Some(AmdGpu { gfx, index, count: gpus.len() })
}

/// `HSA_OVERRIDE_GFX_VERSION` for RDNA chips PyTorch ships no kernels for, pointing ROCm at
/// a sibling of the same ISA that it does have (e.g. RX 6700 XT gfx1031 runs gfx1030 code).
fn hsa_override(gfx: &str) -> Option<&'static str> {
    const NATIVE: [&str; 9] = [
        "gfx1030", "gfx1100", "gfx1101", "gfx1102", "gfx1103", "gfx1150", "gfx1151", "gfx1200", "gfx1201",
    ];
    if NATIVE.contains(&gfx) {
        return None;
    }
    if gfx.starts_with("gfx103") {
        Some("10.3.0")
    } else if gfx.starts_with("gfx110") {
        Some("11.0.0")
    } else if gfx.starts_with("gfx115") {
        Some("11.5.0")
    } else if gfx.starts_with("gfx120") {
        Some("12.0.0")
    } else {
        None
    }
}

/// Points ROCm at the right AMD GPU for an AI Surround Python process. Leaves anything the
/// user already set alone, and does nothing without an AMD GPU.
fn apply_gpu_env(cmd: &mut Command) {
    let Some(gpu) = amd_gpu() else { return };
    let unset = |k: &str| env::var_os(k).is_none();
    if gpu.count > 1 && unset("ROCR_VISIBLE_DEVICES") && unset("HIP_VISIBLE_DEVICES") {
        cmd.env("ROCR_VISIBLE_DEVICES", gpu.index.to_string());
    }
    if let Some(v) = hsa_override(&gpu.gfx) {
        if unset("HSA_OVERRIDE_GFX_VERSION") {
            cmd.env("HSA_OVERRIDE_GFX_VERSION", v);
        }
    }
    // MIOpen's exhaustive kernel search can stall the first encode for minutes.
    if unset("MIOPEN_FIND_MODE") {
        cmd.env("MIOPEN_FIND_MODE", "FAST");
    }
}

/// The GPU PyTorch can use on this machine and the wheel index tag to install it from.
/// NVIDIA wins when both are present.
pub fn machine_gpu() -> Option<(GpuBackend, &'static str)> {
    if let Some(tag) = nvidia_cuda().and_then(torch_cuda_index) {
        return Some((GpuBackend::Cuda, tag));
    }
    amd_gpu().map(|_| (GpuBackend::Rocm, TORCH_ROCM_INDEX))
}

/// Which GPU backend the installed PyTorch was built for: `None` when it isn't installed,
/// `Some(None)` for a CPU-only build. Reads `torch/version.py` instead of importing torch,
/// so it's instant.
pub fn torch_backend() -> Option<Option<GpuBackend>> {
    let venv = surround_home().join("venv");
    let candidates: Vec<PathBuf> = if cfg!(windows) {
        vec![venv.join("Lib").join("site-packages")]
    } else {
        fs::read_dir(venv.join("lib"))
            .map(|rd| rd.flatten().map(|e| e.path().join("site-packages")).collect())
            .unwrap_or_default()
    };
    let text = candidates
        .iter()
        .find_map(|sp| fs::read_to_string(sp.join("torch").join("version.py")).ok())?;
    Some(parse_torch_backend(&text))
}

fn parse_torch_backend(version_py: &str) -> Option<GpuBackend> {
    let set = |key: &str| {
        version_py.lines().any(|l| {
            l.trim_start()
                .strip_prefix(key)
                .filter(|rest| rest.starts_with([':', ' ', '=']))
                .is_some_and(|rest| !rest.contains("None"))
        })
    };
    if set("hip") || set("rocm") {
        Some(GpuBackend::Rocm)
    } else if set("cuda") {
        Some(GpuBackend::Cuda)
    } else {
        None
    }
}

/// Whether the installed PyTorch can use this machine's GPU (`None` when it isn't
/// installed). A CUDA build on an AMD machine (or the other way round) counts as `false`,
/// so setup swaps it.
pub fn torch_has_gpu() -> Option<bool> {
    let installed = torch_backend()?;
    Some(match (installed, machine_gpu()) {
        (None, _) => false,
        (Some(b), Some((m, _))) => b == m,
        (Some(_), None) => true,
    })
}

/// The backend AI Surround runs on right now, for status text.
pub fn active_gpu() -> Option<GpuBackend> {
    if torch_has_gpu() == Some(true) {
        torch_backend().flatten()
    } else {
        None
    }
}

/// AI Surround is installed on a PyTorch build that can't use this machine's GPU (NVIDIA
/// or AMD): running setup again swaps in the matching GPU build.
pub fn gpu_upgrade_available() -> bool {
    available() && torch_has_gpu() == Some(false) && machine_gpu().is_some()
}

/// Speaker layout of the sound server's default output, checked at most every few seconds
/// (`None` when it can't be told, e.g. without PulseAudio/PipeWire).
pub fn output_layout() -> Option<Layout> {
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};
    static CACHE: OnceLock<Mutex<Option<(Instant, Option<Layout>)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some((at, layout)) = &*guard {
            if at.elapsed() < Duration::from_secs(5) {
                return layout.clone();
            }
        }
    }
    let layout = query_output_layout();
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((Instant::now(), layout.clone()));
    }
    layout
}

/// The layout the surround upmix renders for: the detected output, or 5.1 where the output
/// can't be inspected (Windows, macOS), which keeps the original AC-3 behaviour.
pub fn target_layout() -> Layout {
    output_layout().unwrap_or_else(Layout::default_51)
}

#[cfg(target_os = "linux")]
fn query_output_layout() -> Option<Layout> {
    let run = |args: &[&str]| {
        crate::proc::cmd("pactl")
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let default = run(&["get-default-sink"])?.trim().to_string();
    sink_layout(&run(&["-f", "json", "list", "sinks"])?, &default)
}

/// The speakers set up for the default output in Windows' sound settings.
#[cfg(windows)]
fn query_output_layout() -> Option<Layout> {
    use windows::Win32::{
        Media::{
            Audio::{eConsole, eRender, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEXTENSIBLE},
            KernelStreaming::WAVE_FORMAT_EXTENSIBLE,
        },
        System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED},
    };
    /// In the order of the channel mask's bits.
    const SPEAKERS: [Pos; 18] = [
        Pos::FrontLeft, Pos::FrontRight, Pos::FrontCenter, Pos::Lfe, Pos::RearLeft, Pos::RearRight,
        Pos::FrontLeftOfCenter, Pos::FrontRightOfCenter, Pos::RearCenter, Pos::SideLeft, Pos::SideRight,
        Pos::TopCenter, Pos::TopFrontLeft, Pos::TopFrontCenter, Pos::TopFrontRight,
        Pos::TopRearLeft, Pos::TopRearCenter, Pos::TopRearRight,
    ];
    let (channels, mask) = unsafe {
        // Fine if this thread has COM already.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let client: IAudioClient = all.GetDefaultAudioEndpoint(eRender, eConsole).ok()?.Activate(CLSCTX_ALL, None).ok()?;
        let format = client.GetMixFormat().ok()?;
        let plain = format.read_unaligned();
        let mask = if u32::from(plain.wFormatTag) == WAVE_FORMAT_EXTENSIBLE {
            format.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned().dwChannelMask
        } else {
            0
        };
        CoTaskMemFree(Some(format as *const _));
        (usize::from(plain.nChannels), mask)
    };
    let positions: Vec<Pos> = SPEAKERS.iter().enumerate().filter(|(i, _)| mask >> i & 1 == 1).map(|(_, p)| *p).collect();
    Some(match channels {
        6 => Layout::default_51(),
        n if positions.len() == n => Layout { positions },
        n => Layout { positions: vec![Pos::Aux; n.max(1)] },
    })
}

#[cfg(not(any(target_os = "linux", windows)))]
fn query_output_layout() -> Option<Layout> {
    None
}

/// Layout of sink `name` in `pactl -f json list sinks` output: its `channel_map`
/// ("front-left,front-right,..."), or just anonymous channels when the map is missing.
fn sink_layout(json: &str, name: &str) -> Option<Layout> {
    let sinks: serde_json::Value = serde_json::from_str(json).ok()?;
    let sink = sinks.as_array()?.iter().find(|s| s["name"].as_str() == Some(name))?;
    let names: Vec<String> = match &sink["channel_map"] {
        serde_json::Value::String(s) => s.split(',').map(|p| p.trim().to_string()).collect(),
        serde_json::Value::Array(a) => a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
        _ => Vec::new(),
    };
    let names: Vec<&str> = names.iter().map(String::as_str).filter(|n| !n.is_empty()).collect();
    if !names.is_empty() {
        return Some(Layout::from_pactl(&names));
    }
    let channels: usize = sink["sample_specification"]
        .as_str()?
        .split_whitespace()
        .find_map(|w| w.strip_suffix("ch")?.parse().ok())?;
    (channels > 0).then(|| Layout { positions: vec![Pos::Aux; channels] })
}

/// Whether the 5.1 or wider upmix is worth playing: the output has more than two channels. A
/// stereo output would only get it folded back down, so the original plays instead. Unknown
/// outputs keep the surround version.
pub fn output_is_surround() -> bool {
    output_is_surround_for(output_layout().as_ref())
}

fn output_is_surround_for(layout: Option<&Layout>) -> bool {
    layout.map_or(true, |l| l.positions.len() > 2)
}

pub fn available() -> bool {
    python().is_file() && ready_marker().is_file()
}

fn stem_of(filename: &str) -> &str {
    Path::new(filename).file_stem().and_then(|s| s.to_str()).unwrap_or(filename)
}

fn ac3_path(dir: &Path, filename: &str) -> PathBuf {
    dir.join(format!("{}.51.ac3", stem_of(filename)))
}

/// Cached surround file for a library track, rendered for `layout`.
pub fn surround_path(dir: &Path, filename: &str, layout: &Layout) -> PathBuf {
    if layout.is_51() {
        return ac3_path(dir, filename);
    }
    dir.join(format!("{}.{}.flac", stem_of(filename), layout.tag()))
}

pub fn has_surround(dir: &Path, filename: &str, layout: &Layout) -> bool {
    surround_path(dir, filename, layout).is_file()
}

pub fn needs_encode(dir: &Path, filename: &str, layout: &Layout) -> bool {
    !has_surround(dir, filename, layout)
}

/// Channel order of a cached multichannel FLAC (`<stem>.<tag>.flac`), `None` for any other file.
pub fn flac_positions(path: &Path) -> Option<Vec<Pos>> {
    let name = path.file_name()?.to_str()?;
    let (stem, ext) = name.rsplit_once('.')?;
    if !ext.eq_ignore_ascii_case("flac") {
        return None;
    }
    let (_, tag) = stem.rsplit_once('.')?;
    Some(Layout::from_tag(tag)?.render_positions())
}

/// `{"progress": 0.4, "stage": "Mixing"}` lines from the encoder; `None` for any other line.
fn progress_line(line: &str) -> Option<(f32, String)> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let frac = v.get("progress")?.as_f64()? as f32;
    let stage = v.get("stage").and_then(|s| s.as_str()).unwrap_or("").to_string();
    Some((frac, stage))
}

/// Encodes any local audio file to `output`, rendered for `layout`: 6-channel 48 kHz AC-3 for
/// 5.1, 24-bit FLAC in the layout's channel order otherwise.
pub fn encode_file(input: &Path, output: &Path, layout: &Layout) -> Result<EncodeInfo, String> {
    if !available() {
        return Err("AI Surround is not installed (run `pear-music setup-surround`)".into());
    }
    if !input.is_file() {
        return Err(format!("input audio file not found: {}", input.display()));
    }
    let home = surround_home();
    fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    let script = home.join("surround51.py");
    fs::write(&script, SCRIPT).map_err(|e| e.to_string())?;

    let title = input.file_stem().and_then(|s| s.to_str()).unwrap_or("Song");
    let guard = crate::jobs::Guard::new(crate::jobs::Kind::Surround, title);

    let mut cmd = crate::proc::cmd(python());
    cmd.args(["-I", "-X", "utf8"])
        .arg(&script)
        .arg(input)
        .arg(output)
        .arg("--layout")
        .arg(layout.render_arg())
        .arg("--progress")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_gpu_env(&mut cmd);

    #[cfg(unix)]
    unsafe {
        cmd.pre_exec(|| {
            #[cfg(target_os = "linux")]
            prctl(1, 9, 0, 0, 0);
            extern "C" {
                fn nice(inc: i32) -> i32;
            }
            nice(10);
            Ok(())
        });
    }
    #[cfg(windows)]
    {
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        cmd.creation_flags(BELOW_NORMAL_PRIORITY_CLASS | crate::proc::CREATE_NO_WINDOW);
    }

    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    // Drain stderr on its own thread so a chatty encoder can't block on a full pipe.
    let stderr_reader = child.stderr.take().map(|mut pipe| {
        thread::spawn(move || {
            let mut text = String::new();
            let _ = pipe.read_to_string(&mut text);
            text
        })
    });
    let mut stdout = String::new();
    if let Some(pipe) = child.stdout.take() {
        for line in BufReader::new(pipe).lines().map_while(Result::ok) {
            match progress_line(&line) {
                Some((frac, stage)) => guard.update(Some(frac), &stage),
                None => {
                    stdout.push_str(&line);
                    stdout.push('\n');
                }
            }
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let stderr = stderr_reader.and_then(|h| h.join().ok()).unwrap_or_default();
    if !status.success() {
        let line = stderr
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("AI Surround encoding failed");
        return Err(line.to_string());
    }
    if !output.is_file() {
        return Err("AI Surround encoder did not produce a surround file".into());
    }
    let parsed: Option<serde_json::Value> = stdout
        .lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .find(|v| v.get("progress").is_none());
    Ok(EncodeInfo {
        device: parsed
            .as_ref()
            .and_then(|v| v["device"].as_str())
            .unwrap_or("cpu")
            .to_string(),
        elapsed_sec: parsed
            .as_ref()
            .and_then(|v| v["elapsed_sec"].as_f64())
            .unwrap_or(0.0),
        bitrate: parsed
            .as_ref()
            .and_then(|v| v["bitrate"].as_str())
            .unwrap_or("640k")
            .to_string(),
    })
}

/// Encodes one library track into its cached surround file for `layout`.
pub fn encode_track(dir: &Path, filename: &str, layout: &Layout) -> Result<EncodeInfo, String> {
    encode_file(&dir.join(filename), &surround_path(dir, filename, layout), layout)
}

/// Encodes many library tracks in a single Python process (loads HTDemucs onto GPU once).
pub fn encode_batch(dir: &Path, filenames: &[String], layout: &Layout) -> Result<(), String> {
    if filenames.is_empty() {
        return Ok(());
    }
    if !available() {
        return Err("Run `pear-music setup-surround` first.".into());
    }
    let home = surround_home();
    fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    let script = home.join("surround51.py");
    fs::write(&script, SCRIPT).map_err(|e| e.to_string())?;

    let jobs: Vec<serde_json::Value> = filenames
        .iter()
        .map(|f| {
            serde_json::json!({
                "name": f,
                "audio": dir.join(f),
                "out": surround_path(dir, f, layout),
            })
        })
        .collect();
    let manifest = home.join(format!("batch-{}.json", std::process::id()));
    let body = serde_json::to_string(&jobs).map_err(|e| e.to_string())?;
    fs::write(&manifest, body).map_err(|e| e.to_string())?;

    let guard = crate::jobs::Guard::new(crate::jobs::Kind::Surround, format!("{} songs", filenames.len()));
    let mut cmd = crate::proc::cmd(python());
    apply_gpu_env(&mut cmd);
    let status = cmd
        .args(["-I", "-X", "utf8"])
        .arg(&script)
        .arg("--batch")
        .arg(&manifest)
        .arg("--layout")
        .arg(layout.render_arg())
        .arg("--progress")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())
        .and_then(|mut child| {
            if let Some(pipe) = child.stdout.take() {
                for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                    match progress_line(&line) {
                        Some((frac, stage)) => guard.update(Some(frac), &stage),
                        None => println!("{line}"),
                    }
                }
            }
            child.wait().map_err(|e| e.to_string())
        });
    let _ = fs::remove_file(&manifest);
    match status? {
        s if s.success() => Ok(()),
        s => Err(format!("batch AI Surround encoding failed: {s}")),
    }
}

type Queue = Arc<(Mutex<VecDeque<String>>, Condvar)>;
type DoneFn = Box<dyn Fn(String, Result<EncodeInfo, String>) + Send + 'static>;

pub struct SurroundEncoder {
    queue: Queue,
    starter: Mutex<Option<(PathBuf, DoneFn)>>,
}

impl SurroundEncoder {
    pub fn start(
        dir: PathBuf,
        done: impl Fn(String, Result<EncodeInfo, String>) + Send + 'static,
    ) -> Self {
        Self {
            queue: Arc::default(),
            starter: Mutex::new(Some((dir, Box::new(done)))),
        }
    }

    fn ensure_worker(&self) {
        let Some((dir, done)) = self.starter.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return;
        };
        let jobs = self.queue.clone();
        thread::spawn(move || loop {
            let next = {
                let (lock, wake) = &*jobs;
                let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
                while q.is_empty() {
                    q = wake.wait(q).unwrap_or_else(|e| e.into_inner());
                }
                q.front().cloned()
            };
            let Some(name) = next else { continue };
            let layout = target_layout();
            if available() && needs_encode(&dir, &name, &layout) {
                let result = encode_track(&dir, &name, &layout);
                done(name.clone(), result);
            }
            let (lock, _) = &*jobs;
            lock.lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|f| f != &name);
        });
    }

    /// Prioritizes a track right behind the currently running job (if any).
    pub fn request(&self, filename: &str) {
        self.ensure_worker();
        let (lock, wake) = &*self.queue;
        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
        if q.front().map(String::as_str) != Some(filename) {
            q.retain(|f| f != filename);
            let at = q.len().min(1);
            q.insert(at, filename.to_string());
        }
        wake.notify_one();
    }

    /// Queues a track behind everything already waiting.
    pub fn request_later(&self, filename: &str) {
        self.ensure_worker();
        let (lock, wake) = &*self.queue;
        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
        if !q.iter().any(|f| f == filename) {
            q.push_back(filename.to_string());
        }
        wake.notify_one();
    }

    pub fn is_pending(&self, filename: &str) -> bool {
        let (lock, _) = &*self.queue;
        lock.lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|f| f == filename)
    }
}

/// `itmp setup-surround`: installs the isolated AI Surround venv (HTDemucs + SciPy + PyTorch CUDA/ROCm)
/// and pre-downloads the 6-stem Transformer weights so encoding works immediately.
pub fn setup() -> Result<(), String> {
    let home = surround_home();
    fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    let venv = home.join("venv");
    let run = |cmd: &mut Command| -> Result<(), String> {
        match cmd.status() {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => Err(format!("command failed: {s}")),
            Err(e) => Err(e.to_string()),
        }
    };

    // uv brings its own Python, so this works on a PC without one (Windows' `python` is often
    // only the Microsoft Store stub, which exits with code 9009). Downloaded if missing.
    let has_uv = crate::deps::require("uv", |_| {}).is_ok();
    if !has_uv && !crate::deps::has_python() {
        return Err("Python is not installed and uv could not be downloaded. Check your internet connection and try again.".into());
    }

    let upgrade_only = available() && torch_has_gpu() == Some(false);

    if !python().is_file() {
        if has_uv {
            run(crate::proc::cmd("uv").args(["venv", "--python", "3.12"]).arg(&venv))?;
        } else {
            let py = if cfg!(windows) { "python" } else { "python3" };
            run(crate::proc::cmd(py).args(["-m", "venv"]).arg(&venv))?;
        }
    }

    // PyPI only ships CUDA-enabled torch for Linux x86_64; Windows gets a CPU-only build
    // that never touches the GPU, and nothing on PyPI runs on AMD. With an NVIDIA or AMD
    // GPU, install the matching CUDA or ROCm build from PyTorch's own index. torchaudio is
    // left out: Demucs doesn't need it and the ROCm/new CUDA indexes don't carry it.
    if torch_has_gpu() != Some(true) {
        if let Some((backend, tag)) = machine_gpu() {
            let index = format!("https://download.pytorch.org/whl/{tag}");
            let label = backend.label();
            eprintln!("Installing GPU PyTorch ({label}, {tag}) for AI Surround...");
            let reinstall = torch_backend().is_some();
            let res = if has_uv {
                let mut cmd = crate::proc::cmd("uv");
                cmd.args(["pip", "install", "--python"])
                    .arg(python())
                    .args(["--index-url", &index]);
                if reinstall {
                    cmd.args(["--reinstall-package", "torch"]);
                }
                cmd.arg("torch");
                run(&mut cmd)
            } else {
                let mut cmd = crate::proc::cmd(python());
                cmd.args(["-m", "pip", "install", "--index-url", &index]);
                if reinstall {
                    cmd.arg("--force-reinstall");
                }
                cmd.arg("torch");
                run(&mut cmd)
            };
            if let Err(e) = res {
                if upgrade_only {
                    return Err(format!("GPU PyTorch ({label}, {tag}) install failed: {e}"));
                }
                eprintln!("GPU PyTorch install failed, falling back to CPU: {e}");
            }
        }
    }

    if !upgrade_only {
        // Omit torch when GPU PyTorch is already installed so uv/pip doesn't replace the
        // +cuXXX/+rocmX.Y build with CPU wheels from PyPI.
        let pkgs: &[&str] = if torch_backend().flatten().is_some() {
            &["scipy", "numpy", "demucs"]
        } else {
            &["torch", "torchaudio", "scipy", "numpy", "demucs"]
        };
        if has_uv {
            run(crate::proc::cmd("uv")
                .args(["pip", "install", "--python"])
                .arg(python())
                .args(pkgs))?;
        } else {
            run(crate::proc::cmd(python())
                .args(["-m", "pip", "install"])
                .args(pkgs))?;
        }
    }

    let script = home.join("surround51.py");
    fs::write(&script, SCRIPT).map_err(|e| e.to_string())?;
    let mut warmup = crate::proc::cmd(python());
    warmup.args(["-I", "-X", "utf8"]).arg(&script).arg("--warmup");
    apply_gpu_env(&mut warmup);
    run(&mut warmup)?;

    fs::write(ready_marker(), "htdemucs_6s\n").map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_newest_cuda_build_the_driver_supports() {
        let smi = "| NVIDIA-SMI 621.40   KMD Version: 621.40   CUDA UMD Version: 13.5     |";
        assert_eq!(parse_cuda_version(smi), Some((13, 5)));
        assert_eq!(parse_cuda_version("| Driver Version: 560.94   CUDA Version: 12.6  |"), Some((12, 6)));
        assert_eq!(torch_cuda_index((13, 5)), Some("cu132"));
        assert_eq!(torch_cuda_index((12, 7)), Some("cu126"));
        assert_eq!(torch_cuda_index((11, 4)), None);
    }

    #[test]
    fn picks_the_discrete_radeon_over_the_igpu_and_names_its_target() {
        let cpu = "cpu_cores_count 16\nsimd_count 0\ngfx_target_version 0\nvendor_id 0\n";
        let igpu = "simd_count 4\ngfx_target_version 100306\nvendor_id 4098\n";
        let rx6700 = "simd_count 80\ngfx_target_version 100301\nvendor_id 4098\n";
        let rx7900 = "simd_count 192\ngfx_target_version 110000\nvendor_id 4098\n";
        let gpu = pick_amd_gpu([cpu, igpu, rx7900].into_iter()).unwrap();
        assert_eq!(gpu, AmdGpu { gfx: "gfx1100".into(), index: 1, count: 2 });
        let gpu = pick_amd_gpu([cpu, rx6700].into_iter()).unwrap();
        assert_eq!((gpu.gfx.as_str(), gpu.index, gpu.count), ("gfx1031", 0, 1));
        let mi = "simd_count 440\ngfx_target_version 90010\nvendor_id 4098\n";
        assert_eq!(pick_amd_gpu([mi].into_iter()).unwrap().gfx, "gfx90a");
        assert_eq!(pick_amd_gpu([cpu].into_iter()), None);
    }

    #[test]
    fn overrides_only_rdna_chips_without_their_own_kernels() {
        assert_eq!(hsa_override("gfx1030"), None);
        assert_eq!(hsa_override("gfx1100"), None);
        assert_eq!(hsa_override("gfx1201"), None);
        assert_eq!(hsa_override("gfx1031"), Some("10.3.0"));
        assert_eq!(hsa_override("gfx1036"), Some("10.3.0"));
        assert_eq!(hsa_override("gfx1152"), Some("11.5.0"));
        assert_eq!(hsa_override("gfx90c"), None);
    }

    #[test]
    fn reads_the_backend_of_installed_torch() {
        let cuda = "__version__ = '2.15.0+cu132'\ncuda: Optional[str] = '13.2'\nhip: Optional[str] = None\nrocm: Optional[str] = None\n";
        let rocm = "__version__ = '2.14.1+rocm7.2'\ncuda: Optional[str] = None\nhip: Optional[str] = '7.2.26015'\nrocm: Optional[str] = '7.2'\n";
        let cpu = "__version__ = '2.14.1+cpu'\ncuda: Optional[str] = None\nhip: Optional[str] = None\n";
        let old = "__version__ = '2.5.0+rocm6.2'\ncuda = None\nhip = '6.2.41133'\n";
        assert_eq!(parse_torch_backend(cuda), Some(GpuBackend::Cuda));
        assert_eq!(parse_torch_backend(rocm), Some(GpuBackend::Rocm));
        assert_eq!(parse_torch_backend(old), Some(GpuBackend::Rocm));
        assert_eq!(parse_torch_backend(cpu), None);
    }

    #[test]
    fn sidecar_ac3_path_replaces_audio_extension() {
        let dir = Path::new("/tmp/music");
        let five_one = Layout::default_51();
        assert_eq!(
            surround_path(dir, "Daft-Punk-Get-Lucky-4D7u5KF7SP8.webm", &five_one),
            PathBuf::from("/tmp/music/Daft-Punk-Get-Lucky-4D7u5KF7SP8.51.ac3")
        );
        assert_eq!(
            surround_path(dir, "01-Cmon.m4a", &five_one),
            PathBuf::from("/tmp/music/01-Cmon.51.ac3")
        );
    }

    /// Sink JSON in the shape `pactl -f json list sinks` prints.
    fn sinks_json(name: &str, channel_map: &str, spec: &str) -> String {
        format!(
            r#"[{{"name":"{name}","sample_specification":"{spec}","channel_map":"{channel_map}"}},
               {{"name":"alsa_output.analog-stereo","sample_specification":"s32le 2ch 48000Hz","channel_map":"front-left,front-right"}}]"#
        )
    }

    fn detect(channel_map: &str, channels: usize) -> Layout {
        let json = sinks_json("virtual", channel_map, &format!("float32le {channels}ch 48000Hz"));
        sink_layout(&json, "virtual").expect("sink found")
    }

    const LAYOUTS: &[(&str, &str, &str, &str)] = &[
        // (channel_map, label, tag, render map)
        ("front-left,front-right", "2.0", "20", "front-left,front-right"),
        ("front-left,front-right,lfe", "2.1", "21", "front-left,front-right,lfe"),
        ("front-left,front-right,rear-left,rear-right", "4.0", "40", "front-left,front-right,rear-left,rear-right"),
        (
            "front-left,front-right,lfe,rear-left,rear-right",
            "4.1",
            "41",
            "front-left,front-right,lfe,rear-left,rear-right",
        ),
        (
            "front-left,front-right,front-center,lfe,rear-left,rear-right",
            "5.1",
            "51",
            "front-left,front-right,front-center,lfe,rear-left,rear-right",
        ),
        (
            "front-left,front-right,front-center,lfe,rear-center,rear-left,rear-right",
            "6.1",
            "61",
            "front-left,front-right,front-center,lfe,rear-left,rear-center,rear-right",
        ),
        (
            "front-left,front-right,front-center,lfe,rear-left,rear-right,side-left,side-right",
            "7.1",
            "71",
            "front-left,front-right,front-center,lfe,rear-left,rear-right,side-left,side-right",
        ),
        (
            "front-left,front-right,front-center,lfe,rear-left,rear-right,top-front-left,top-front-right",
            "5.1.2",
            "512",
            "front-left,front-right,front-center,lfe,rear-left,rear-right,top-front-left,top-front-right",
        ),
        (
            "front-left,front-right,front-center,lfe,rear-left,rear-right,side-left,side-right,top-front-left,top-front-right,top-rear-left,top-rear-right",
            "7.1.4",
            "714",
            "front-left,front-right,front-center,lfe,rear-left,rear-right,side-left,side-right",
        ),
        (
            "front-left,front-right,front-center,lfe,rear-left,rear-right,top-front-left,top-front-right,top-rear-left,top-rear-right",
            "5.1.4",
            "514",
            "front-left,front-right,front-center,lfe,rear-left,rear-right,top-front-left,top-front-right",
        ),
        (
            "front-left,front-right,front-center,lfe,rear-left,rear-right,side-left,side-right,top-front-left,top-front-right",
            "7.1.2",
            "712",
            "front-left,front-right,front-center,lfe,rear-left,rear-right,side-left,side-right",
        ),
    ];

    #[test]
    fn detected_layouts_get_labels_tags_and_render_maps() {
        for &(map, label, tag, render) in LAYOUTS {
            let channels = map.split(',').count();
            let layout = detect(map, channels);
            assert_eq!(layout.label(), label, "label for {map}");
            assert_eq!(layout.tag(), tag, "tag for {map}");
            assert_eq!(layout.render_arg(), render, "render map for {label}");
            assert!(layout.render_positions().len() <= MAX_RENDER_CHANNELS);
            // The player recovers the same render map from the file name alone (stereo is never a tag).
            if channels > 2 {
                let from_name = Layout::from_tag(tag).expect("tag parses");
                assert_eq!(from_name.render_positions(), layout.render_positions(), "round trip for {label}");
            } else {
                assert_eq!(Layout::from_tag(tag), None);
            }
        }
    }

    #[test]
    fn only_5_1_keeps_the_ac3_file() {
        let dir = Path::new("/music");
        assert!(detect(LAYOUTS[4].0, 6).is_51());
        assert_eq!(
            surround_path(dir, "Song.flac", &detect(LAYOUTS[4].0, 6)),
            PathBuf::from("/music/Song.51.ac3")
        );
        let seven_one = detect(LAYOUTS[6].0, 8);
        assert!(!seven_one.is_51());
        assert_eq!(surround_path(dir, "Song.flac", &seven_one), PathBuf::from("/music/Song.71.flac"));
        assert_eq!(
            surround_path(dir, "Song.flac", &detect(LAYOUTS[8].0, 12)),
            PathBuf::from("/music/Song.714.flac")
        );
    }

    #[test]
    fn wide_layouts_render_bed_lfe_and_top_front_pair() {
        let seven_one_four = detect(LAYOUTS[8].0, 12).render_positions();
        assert_eq!(seven_one_four.len(), 8);
        assert_eq!(seven_one_four[3], Pos::Lfe);
        let five_one_four = detect(LAYOUTS[9].0, 10).render_positions();
        assert_eq!(
            five_one_four,
            vec![
                Pos::FrontLeft,
                Pos::FrontRight,
                Pos::FrontCenter,
                Pos::Lfe,
                Pos::RearLeft,
                Pos::RearRight,
                Pos::TopFrontLeft,
                Pos::TopFrontRight,
            ]
        );
    }

    #[test]
    fn two_lfe_entries_label_as_dot_two_and_unknown_names_count_as_bed() {
        let two_lfe = Layout::from_pactl(&["front-left", "front-right", "front-center", "rear-left", "rear-right", "lfe", "lfe"]);
        assert_eq!(two_lfe.label(), "5.2");
        let unnamed = Layout::from_pactl(&["front-left", "front-right", "aux0"]);
        assert_eq!(unnamed.label(), "3.0");
        assert_eq!(unnamed.render_positions(), vec![Pos::FrontLeft, Pos::FrontRight, Pos::FrontCenter]);
    }

    #[test]
    fn sink_without_channel_map_is_anonymous_channels() {
        let json = r#"[{"name":"s","sample_specification":"s16le 8ch 48000Hz"}]"#;
        let layout = sink_layout(json, "s").expect("sink found");
        assert_eq!(layout.positions, vec![Pos::Aux; 8]);
        assert_eq!(layout.label(), "8.0");
        assert_eq!(sink_layout(json, "missing"), None);
        assert_eq!(sink_layout("not json", "s"), None);
    }

    #[test]
    fn array_channel_maps_parse_too() {
        let json = r#"[{"name":"s","sample_specification":"float32le 4ch 48000Hz",
                        "channel_map":["front-left","front-right","rear-left","rear-right"]}]"#;
        assert_eq!(sink_layout(json, "s").expect("sink").label(), "4.0");
    }

    #[test]
    fn output_is_surround_only_above_stereo() {
        assert!(!output_is_surround_for(Some(&detect(LAYOUTS[0].0, 2))));
        assert!(output_is_surround_for(Some(&detect(LAYOUTS[1].0, 3))));
        assert!(output_is_surround_for(None));
    }

    #[test]
    fn flac_name_gives_the_channel_order_back() {
        assert_eq!(
            flac_positions(Path::new("/music/Song.71.flac")).map(|v| v.len()),
            Some(8)
        );
        assert_eq!(flac_positions(Path::new("/music/Song.21.flac")).map(|v| v.len()), Some(3));
        assert_eq!(flac_positions(Path::new("/music/Song.51.ac3")), None);
        assert_eq!(flac_positions(Path::new("/music/Mr.Brightside.flac")), None);
        assert_eq!(flac_positions(Path::new("/music/Track.2.flac")), None);
        assert_eq!(flac_positions(Path::new("/music/Song.71.wav")), None);
    }

    #[test]
    fn default_positions_follow_ffmpeg_order() {
        assert_eq!(default_positions(6), Layout::default_51().positions);
        assert_eq!(default_positions(4).len(), 4);
        assert_eq!(default_positions(10), vec![Pos::Aux; 10]);
    }

    #[test]
    fn progress_lines_are_separated_from_the_result() {
        assert_eq!(progress_line(r#"{"progress": 0.5, "stage": "Mixing"}"#), Some((0.5, "Mixing".into())));
        assert_eq!(progress_line(r#"{"device": "cuda"}"#), None);
        assert_eq!(progress_line("[1/3] AI 5.1 AC-3: x ..."), None);
    }
}

#[cfg(test)]
mod output_tests {
    use super::*;

    #[test]
    fn reads_default_sink_layout() {
        let json = r#"[{"name":"virtual_ac3","sample_specification":"float32le 6ch 48000Hz",
                        "channel_map":"front-left,front-right,front-center,lfe,rear-left,rear-right"},
                       {"name":"alsa_output.analog-stereo","sample_specification":"s32le 2ch 48000Hz",
                        "channel_map":"front-left,front-right"}]"#;
        assert_eq!(sink_layout(json, "virtual_ac3").map(|l| l.label()), Some("5.1".to_string()));
        assert_eq!(sink_layout(json, "alsa_output.analog-stereo").map(|l| l.label()), Some("2.0".to_string()));
        assert_eq!(sink_layout(json, "missing"), None);
    }
}
