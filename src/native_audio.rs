//! In-process ultra-low-RAM/CPU native Linux audio engine.
//!
//! Replaces the ~87 MB `mpv` child process (which pulls in LLVM/Mesa/FFmpeg) and the ~50 MB
//! `ffmpeg` spectrum-analysis subprocess with streaming native decoding + zero-allocation Rust
//! DSP + direct PipeWire/PulseAudio (`libpulse-simple.so.0`) output + a live 24-band FFT tap.
//!
//! All system audio libraries are loaded lazily at runtime via `dlopen`, so there are zero new
//! Cargo dependencies or build-time link requirements. Supports stereo formats (Opus, WebM,
//! MP4/M4A AAC, ADTS AAC, MP3, FLAC, Vorbis, WAV) AND discrete 5.1 Dolby Digital AC-3 via
//! `liba52.so.0` (67 KB!). Any unsupported format (e.g. ALAC or unlinked pitch-shift) cleanly
//! returns `Err` so `MpvPlayer` falls back to `mpv`.

#![cfg(target_os = "linux")]

use crate::{
    censor::Style as CensorStyle,
    dsp::{AudioDsp, ReverbMode, StereoMode, ToneFilter},
    eq::{Equalizer, BANDS as EQ_BANDS, FREQS as EQ_FREQS},
    player::PlaybackState,
    tempo::Tune,
    visualizer::{fft_in_place, SPECTRUM_BANDS},
};
use std::{
    ffi::{c_char, c_int, c_long, c_uchar, c_ulong, c_void, CString},
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
    ptr,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex, OnceLock,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const OUT_RATE: u32 = 48_000;
const OUT_RATE_F64: f64 = 48_000.0;
const BLOCK_FRAMES: usize = 512; // ~10.67 ms per DSP/output block
const PAUSE_STREAM_RELEASE: Duration = Duration::from_secs(3);

// ============================================================================
// Dynamic library loading (dlopen/dlsym)
// ============================================================================

const RTLD_LAZY: c_int = 1;
const RTLD_LOCAL: c_int = 0;
const SEEK_SET: c_int = 0;

extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

struct DynLib(*mut c_void);
unsafe impl Send for DynLib {}
unsafe impl Sync for DynLib {}

impl DynLib {
    fn open(names: &[&str]) -> Option<Self> {
        for &name in names {
            let Ok(c) = CString::new(name) else { continue };
            let ptr = unsafe { dlopen(c.as_ptr(), RTLD_LAZY | RTLD_LOCAL) };
            if !ptr.is_null() {
                return Some(Self(ptr));
            }
        }
        None
    }

    unsafe fn sym<T: Copy>(&self, name: &str) -> Option<T> {
        let c = CString::new(name).ok()?;
        let p = unsafe { dlsym(self.0, c.as_ptr()) };
        if p.is_null() {
            return None;
        }
        Some(unsafe { std::mem::transmute_copy::<*mut c_void, T>(&p) })
    }
}

// --- PulseAudio Simple (PipeWire pulse-compat) ---

#[repr(C)]
struct PaSampleSpec {
    format: c_int,
    rate: u32,
    channels: u8,
}

#[repr(C)]
struct PaBufferAttr {
    maxlength: u32,
    tlength: u32,
    prebuf: u32,
    minreq: u32,
    fragsize: u32,
}

#[repr(C)]
struct PaChannelMap {
    channels: u8,
    map: [c_int; 32],
}

const PA_STREAM_PLAYBACK: c_int = 1;
const PA_SAMPLE_FLOAT32LE: c_int = 5;
const PA_CHANNEL_POSITION_FRONT_LEFT: c_int = 1;
const PA_CHANNEL_POSITION_FRONT_RIGHT: c_int = 2;
const PA_CHANNEL_POSITION_FRONT_CENTER: c_int = 3;
const PA_CHANNEL_POSITION_REAR_LEFT: c_int = 5;
const PA_CHANNEL_POSITION_REAR_RIGHT: c_int = 6;
const PA_CHANNEL_POSITION_LFE: c_int = 7;

struct PulseLib {
    _lib: DynLib,
    simple_new: unsafe extern "C" fn(
        *const c_char,
        *const c_char,
        c_int,
        *const c_char,
        *const c_char,
        *const PaSampleSpec,
        *const c_void,
        *const PaBufferAttr,
        *mut c_int,
    ) -> *mut c_void,
    simple_free: unsafe extern "C" fn(*mut c_void),
    simple_write: unsafe extern "C" fn(*mut c_void, *const c_void, usize, *mut c_int) -> c_int,
    simple_flush: unsafe extern "C" fn(*mut c_void, *mut c_int) -> c_int,
    simple_drain: unsafe extern "C" fn(*mut c_void, *mut c_int) -> c_int,
    simple_get_latency: unsafe extern "C" fn(*mut c_void, *mut c_int) -> u64,
}

fn pulse_lib() -> Option<&'static PulseLib> {
    static LIB: OnceLock<Option<PulseLib>> = OnceLock::new();
    LIB.get_or_init(|| {
        let lib = DynLib::open(&["libpulse-simple.so.0", "libpulse-simple.so"])?;
        unsafe {
            Some(PulseLib {
                simple_new: lib.sym("pa_simple_new")?,
                simple_free: lib.sym("pa_simple_free")?,
                simple_write: lib.sym("pa_simple_write")?,
                simple_flush: lib.sym("pa_simple_flush")?,
                simple_drain: lib.sym("pa_simple_drain")?,
                simple_get_latency: lib.sym("pa_simple_get_latency")?,
                _lib: lib,
            })
        }
    })
    .as_ref()
}

struct PulseOut {
    lib: &'static PulseLib,
    handle: *mut c_void,
    channels: u8,
}

impl PulseOut {
    fn open(channels: u8) -> Result<Self, String> {
        let lib = pulse_lib().ok_or_else(|| "libpulse-simple.so.0 unavailable".to_string())?;
        let channels = if channels == 6 { 6 } else { 2 };
        let app = c"Pear Music";
        let stream = if channels == 6 { c"Music (5.1)" } else { c"Music" };
        let spec = PaSampleSpec {
            format: PA_SAMPLE_FLOAT32LE,
            rate: OUT_RATE,
            channels,
        };
        let cmap = PaChannelMap {
            channels: 6,
            map: [
                PA_CHANNEL_POSITION_FRONT_LEFT,
                PA_CHANNEL_POSITION_FRONT_RIGHT,
                PA_CHANNEL_POSITION_FRONT_CENTER,
                PA_CHANNEL_POSITION_LFE,
                PA_CHANNEL_POSITION_REAR_LEFT,
                PA_CHANNEL_POSITION_REAR_RIGHT,
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            ],
        };
        let cmap_ptr = if channels == 6 {
            (&cmap as *const PaChannelMap).cast::<c_void>()
        } else {
            ptr::null()
        };
        // ~48ms target buffer: responsive seek/pause with zero underruns.
        let tlength = (OUT_RATE / 20) * (channels as u32) * 4;
        let attr = PaBufferAttr {
            maxlength: u32::MAX,
            tlength,
            prebuf: u32::MAX,
            minreq: u32::MAX,
            fragsize: u32::MAX,
        };
        let mut err: c_int = 0;
        let handle = unsafe {
            (lib.simple_new)(
                ptr::null(),
                app.as_ptr(),
                PA_STREAM_PLAYBACK,
                ptr::null(),
                stream.as_ptr(),
                &spec,
                cmap_ptr,
                &attr,
                &mut err,
            )
        };
        if handle.is_null() {
            return Err(format!("pa_simple_new failed (ch={channels}, err={err})"));
        }
        Ok(Self { lib, handle, channels })
    }

    fn write(&mut self, samples: &[f32]) -> Result<(), String> {
        if samples.is_empty() {
            return Ok(());
        }
        let mut err: c_int = 0;
        let bytes = std::mem::size_of_val(samples);
        let rc = unsafe {
            (self.lib.simple_write)(self.handle, samples.as_ptr().cast(), bytes, &mut err)
        };
        if rc < 0 {
            return Err(format!("pa_simple_write failed (err={err})"));
        }
        Ok(())
    }

    fn flush(&mut self) {
        let mut err: c_int = 0;
        unsafe {
            (self.lib.simple_flush)(self.handle, &mut err);
        }
    }

    fn drain(&mut self) {
        let mut err: c_int = 0;
        unsafe {
            (self.lib.simple_drain)(self.handle, &mut err);
        }
    }

    fn latency_sec(&self) -> f64 {
        let mut err: c_int = 0;
        let usec = unsafe { (self.lib.simple_get_latency)(self.handle, &mut err) };
        if err != 0 || usec == u64::MAX {
            0.045
        } else {
            (usec as f64 / 1_000_000.0).clamp(0.0, 0.5)
        }
    }
}

impl Drop for PulseOut {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                (self.lib.simple_free)(self.handle);
            }
            self.handle = ptr::null_mut();
        }
    }
}

// --- libopus ---

const OPUS_RESET_STATE: c_int = 4028;

struct OpusLib {
    _lib: DynLib,
    decoder_create: unsafe extern "C" fn(i32, c_int, *mut c_int) -> *mut c_void,
    decoder_destroy: unsafe extern "C" fn(*mut c_void),
    decode_float: unsafe extern "C" fn(*mut c_void, *const u8, i32, *mut f32, c_int, c_int) -> c_int,
    decoder_ctl: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
}

fn opus_lib() -> Option<&'static OpusLib> {
    static LIB: OnceLock<Option<OpusLib>> = OnceLock::new();
    LIB.get_or_init(|| {
        let lib = DynLib::open(&["libopus.so.0", "libopus.so"])?;
        unsafe {
            Some(OpusLib {
                decoder_create: lib.sym("opus_decoder_create")?,
                decoder_destroy: lib.sym("opus_decoder_destroy")?,
                decode_float: lib.sym("opus_decode_float")?,
                decoder_ctl: lib.sym("opus_decoder_ctl")?,
                _lib: lib,
            })
        }
    })
    .as_ref()
}

// --- libmpg123 ---

const MPG123_OK: c_int = 0;
const MPG123_DONE: c_int = -12;
const MPG123_NEW_FORMAT: c_int = -11;
const MPG123_ADD_FLAGS: c_int = 2;
const MPG123_QUIET: c_long = 32;
const MPG123_FORCE_FLOAT: c_long = 1024;

struct Mpg123Lib {
    _lib: DynLib,
    new: unsafe extern "C" fn(*const c_char, *mut c_int) -> *mut c_void,
    delete: unsafe extern "C" fn(*mut c_void),
    param: unsafe extern "C" fn(*mut c_void, c_int, c_long, f64) -> c_int,
    open: unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int,
    close: unsafe extern "C" fn(*mut c_void) -> c_int,
    getformat: unsafe extern "C" fn(*mut c_void, *mut c_long, *mut c_int, *mut c_int) -> c_int,
    read: unsafe extern "C" fn(*mut c_void, *mut u8, usize, *mut usize) -> c_int,
    seek: unsafe extern "C" fn(*mut c_void, i64, c_int) -> i64,
    length: unsafe extern "C" fn(*mut c_void) -> i64,
}

fn mpg123_lib() -> Option<&'static Mpg123Lib> {
    static LIB: OnceLock<Option<Mpg123Lib>> = OnceLock::new();
    LIB.get_or_init(|| {
        let lib = DynLib::open(&["libmpg123.so.0", "libmpg123.so"])?;
        unsafe {
            let init: unsafe extern "C" fn() -> c_int = lib.sym("mpg123_init")?;
            let _ = init();
            Some(Mpg123Lib {
                new: lib.sym("mpg123_new")?,
                delete: lib.sym("mpg123_delete")?,
                param: lib.sym("mpg123_param")?,
                open: lib.sym("mpg123_open")?,
                close: lib.sym("mpg123_close")?,
                getformat: lib.sym("mpg123_getformat")?,
                read: lib.sym("mpg123_read")?,
                seek: lib.sym("mpg123_seek")?,
                length: lib.sym("mpg123_length")?,
                _lib: lib,
            })
        }
    })
    .as_ref()
}

// --- libFLAC ---

const FLAC_INIT_OK: c_int = 0;
const FLAC_WRITE_CONTINUE: c_int = 0;
const FLAC_STATE_END_OF_STREAM: c_int = 4;
const FLAC_METADATA_STREAMINFO: u32 = 0;

#[repr(C)]
struct FlacFrameHeaderPrefix {
    blocksize: u32,
    sample_rate: u32,
    channels: u32,
    channel_assignment: u32,
    bits_per_sample: u32,
}

#[repr(C)]
struct FlacStreamInfoPrefix {
    meta_type: u32,
    is_last: c_int,
    length: u32,
    _pad0: u32,
    min_blocksize: u32,
    max_blocksize: u32,
    min_framesize: u32,
    max_framesize: u32,
    sample_rate: u32,
    channels: u32,
    bits_per_sample: u32,
    _pad1: u32,
    total_samples: u64,
}

type FlacWriteCb = unsafe extern "C" fn(
    *const c_void,
    *const FlacFrameHeaderPrefix,
    *const *const i32,
    *mut c_void,
) -> c_int;
type FlacMetaCb = unsafe extern "C" fn(*const c_void, *const FlacStreamInfoPrefix, *mut c_void);
type FlacErrCb = unsafe extern "C" fn(*const c_void, c_int, *mut c_void);

struct FlacLib {
    _lib: DynLib,
    new: unsafe extern "C" fn() -> *mut c_void,
    delete: unsafe extern "C" fn(*mut c_void),
    init_file: unsafe extern "C" fn(
        *mut c_void,
        *const c_char,
        FlacWriteCb,
        Option<FlacMetaCb>,
        FlacErrCb,
        *mut c_void,
    ) -> c_int,
    process_until_end_of_metadata: unsafe extern "C" fn(*mut c_void) -> c_int,
    process_single: unsafe extern "C" fn(*mut c_void) -> c_int,
    seek_absolute: unsafe extern "C" fn(*mut c_void, u64) -> c_int,
    get_state: unsafe extern "C" fn(*const c_void) -> c_int,
    finish: unsafe extern "C" fn(*mut c_void) -> c_int,
}

fn flac_lib() -> Option<&'static FlacLib> {
    static LIB: OnceLock<Option<FlacLib>> = OnceLock::new();
    LIB.get_or_init(|| {
        let lib = DynLib::open(&["libFLAC.so.14", "libFLAC.so.12", "libFLAC.so.8", "libFLAC.so"])?;
        unsafe {
            Some(FlacLib {
                new: lib.sym("FLAC__stream_decoder_new")?,
                delete: lib.sym("FLAC__stream_decoder_delete")?,
                init_file: lib.sym("FLAC__stream_decoder_init_file")?,
                process_until_end_of_metadata: lib
                    .sym("FLAC__stream_decoder_process_until_end_of_metadata")?,
                process_single: lib.sym("FLAC__stream_decoder_process_single")?,
                seek_absolute: lib.sym("FLAC__stream_decoder_seek_absolute")?,
                get_state: lib.sym("FLAC__stream_decoder_get_state")?,
                finish: lib.sym("FLAC__stream_decoder_finish")?,
                _lib: lib,
            })
        }
    })
    .as_ref()
}

// --- libvorbisfile ---

#[repr(C)]
struct VorbisInfoPrefix {
    version: c_int,
    channels: c_int,
    rate: c_long,
}

struct VorbisLib {
    _lib: DynLib,
    ov_fopen: unsafe extern "C" fn(*const c_char, *mut c_void) -> c_int,
    ov_clear: unsafe extern "C" fn(*mut c_void) -> c_int,
    ov_info: unsafe extern "C" fn(*mut c_void, c_int) -> *const VorbisInfoPrefix,
    ov_time_total: unsafe extern "C" fn(*mut c_void, c_int) -> f64,
    ov_time_seek: unsafe extern "C" fn(*mut c_void, f64) -> c_int,
    ov_read_float:
        unsafe extern "C" fn(*mut c_void, *mut *mut *mut f32, c_int, *mut c_int) -> c_long,
}

fn vorbis_lib() -> Option<&'static VorbisLib> {
    static LIB: OnceLock<Option<VorbisLib>> = OnceLock::new();
    LIB.get_or_init(|| {
        let lib = DynLib::open(&["libvorbisfile.so.3", "libvorbisfile.so"])?;
        unsafe {
            Some(VorbisLib {
                ov_fopen: lib.sym("ov_fopen")?,
                ov_clear: lib.sym("ov_clear")?,
                ov_info: lib.sym("ov_info")?,
                ov_time_total: lib.sym("ov_time_total")?,
                ov_time_seek: lib.sym("ov_time_seek")?,
                ov_read_float: lib.sym("ov_read_float")?,
                _lib: lib,
            })
        }
    })
    .as_ref()
}

// --- libfaad (AAC) ---

const FAAD_FMT_16BIT: c_uchar = 1;

#[repr(C)]
struct FaadConfig {
    def_object_type: c_uchar,
    def_sample_rate: c_ulong,
    output_format: c_uchar,
    down_matrix: c_uchar,
    use_old_adts_format: c_uchar,
    dont_upsample_implicit_sbr: c_uchar,
}

#[repr(C)]
struct FaadFrameInfo {
    bytesconsumed: c_ulong,
    samples: c_ulong,
    channels: c_uchar,
    error: c_uchar,
    samplerate: c_ulong,
    sbr: c_uchar,
    object_type: c_uchar,
    header_type: c_uchar,
    num_front_channels: c_uchar,
    num_side_channels: c_uchar,
    num_back_channels: c_uchar,
    num_lfe_channels: c_uchar,
    channel_position: [c_uchar; 64],
    ps: c_uchar,
}

impl Default for FaadFrameInfo {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

struct FaadLib {
    _lib: DynLib,
    open: unsafe extern "C" fn() -> *mut c_void,
    close: unsafe extern "C" fn(*mut c_void),
    get_config: unsafe extern "C" fn(*mut c_void) -> *mut FaadConfig,
    set_config: unsafe extern "C" fn(*mut c_void, *mut FaadConfig) -> c_uchar,
    init: unsafe extern "C" fn(*mut c_void, *mut u8, c_ulong, *mut c_ulong, *mut u8) -> c_long,
    init2: unsafe extern "C" fn(*mut c_void, *mut u8, c_ulong, *mut c_ulong, *mut u8) -> c_char,
    decode: unsafe extern "C" fn(*mut c_void, *mut FaadFrameInfo, *mut u8, c_ulong) -> *mut c_void,
}

fn faad_lib() -> Option<&'static FaadLib> {
    static LIB: OnceLock<Option<FaadLib>> = OnceLock::new();
    LIB.get_or_init(|| {
        let lib = DynLib::open(&["libfaad.so.2", "libfaad.so"])?;
        unsafe {
            Some(FaadLib {
                open: lib.sym("NeAACDecOpen")?,
                close: lib.sym("NeAACDecClose")?,
                get_config: lib.sym("NeAACDecGetCurrentConfiguration")?,
                set_config: lib.sym("NeAACDecSetConfiguration")?,
                init: lib.sym("NeAACDecInit")?,
                init2: lib.sym("NeAACDecInit2")?,
                decode: lib.sym("NeAACDecDecode")?,
                _lib: lib,
            })
        }
    })
    .as_ref()
}

// --- liba52 (Dolby Digital AC-3 / 5.1 Surround, ~67 KB library!) ---

const A52_STEREO: c_int = 2;
const A52_3F2R: c_int = 7;
const A52_CHANNEL_MASK: c_int = 15;
const A52_LFE: c_int = 16;
const A52_ADJUST_LEVEL: c_int = 32;

struct A52Lib {
    _lib: DynLib,
    init: unsafe extern "C" fn(u32) -> *mut c_void,
    samples: unsafe extern "C" fn(*mut c_void) -> *mut f32,
    syncinfo: unsafe extern "C" fn(*mut u8, *mut c_int, *mut c_int, *mut c_int) -> c_int,
    frame: unsafe extern "C" fn(*mut c_void, *mut u8, *mut c_int, *mut f32, f32) -> c_int,
    dynrng: unsafe extern "C" fn(*mut c_void, *const c_void, *mut c_void),
    block: unsafe extern "C" fn(*mut c_void) -> c_int,
    free: unsafe extern "C" fn(*mut c_void),
}

fn a52_lib() -> Option<&'static A52Lib> {
    static LIB: OnceLock<Option<A52Lib>> = OnceLock::new();
    LIB.get_or_init(|| {
        let lib = DynLib::open(&["liba52.so.0", "liba52.so"])?;
        unsafe {
            Some(A52Lib {
                init: lib.sym("a52_init")?,
                samples: lib.sym("a52_samples")?,
                syncinfo: lib.sym("a52_syncinfo")?,
                frame: lib.sym("a52_frame")?,
                dynrng: lib.sym("a52_dynrng")?,
                block: lib.sym("a52_block")?,
                free: lib.sym("a52_free")?,
                _lib: lib,
            })
        }
    })
    .as_ref()
}

// ============================================================================
// Decoder trait + helpers
// ============================================================================

trait AudioDecoder: Send {
    fn sample_rate(&self) -> u32;
    fn channels(&self) -> usize {
        2
    }
    fn duration_sec(&self) -> f64;
    /// Exact timestamp (seconds) of the next frame that `decode_frames`/`decode_stereo` will emit.
    fn position_sec(&self) -> f64;
    /// Appends interleaved stereo `[L, R, ...]` f32 samples to `out`.
    /// Returns `Ok(true)` if samples were produced or stream continues, `Ok(false)` on EOF.
    fn decode_stereo(&mut self, out: &mut Vec<f32>) -> Result<bool, String>;
    /// Appends interleaved `self.channels()`-channel f32 samples to `out`.
    /// Defaults to stereo `decode_stereo`.
    fn decode_frames(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        self.decode_stereo(out)
    }
    fn seek(&mut self, target_sec: f64) -> Result<(), String>;
}

/// Mixes interleaved `channels`-channel `f32` PCM into stereo `[L, R]` pairs appended to `out`.
fn push_interleaved_to_stereo(src: &[f32], channels: usize, out: &mut Vec<f32>) {
    match channels {
        0 => {}
        1 => {
            out.reserve(src.len() * 2);
            for &s in src {
                out.push(s);
                out.push(s);
            }
        }
        2 => out.extend_from_slice(src),
        ch => {
            let frames = src.len() / ch;
            out.reserve(frames * 2);
            for f in 0..frames {
                let base = f * ch;
                out.push(src[base]);
                out.push(src[base + 1]);
            }
        }
    }
}

fn open_decoder(path: &Path) -> Result<Box<dyn AudioDecoder>, String> {
    let mut probe = [0u8; 16];
    let n = {
        let mut f = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
        f.read(&mut probe).unwrap_or(0)
    };
    let head = &probe[..n];

    // Sniff container magic first so misnamed extensions still work.
    if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WAVE" {
        return Ok(Box::new(WavDecoder::open(path)?));
    }
    if head.len() >= 4 && &head[0..4] == b"fLaC" {
        return Ok(Box::new(FlacDecoder::open(path)?));
    }
    if head.len() >= 4 && &head[0..4] == b"\x1A\x45\xDF\xA3" {
        return Ok(Box::new(WebmDecoder::open(path)?));
    }
    if head.len() >= 8 && &head[4..8] == b"ftyp" {
        return Ok(Box::new(Mp4AacDecoder::open(path)?));
    }
    if head.len() >= 4 && &head[0..4] == b"OggS" {
        // Distinguish Ogg Opus vs Ogg Vorbis by first packet signature.
        if let Ok(dec) = OggOpusDecoder::open(path) {
            return Ok(Box::new(dec));
        }
        return Ok(Box::new(VorbisDecoder::open(path)?));
    }
    if head.len() >= 7 && head[0] == 0x0B && head[1] == 0x77 {
        return Ok(Box::new(Ac3Decoder::open(path)?));
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "ac3" => Ok(Box::new(Ac3Decoder::open(path)?)),
        "mp3" => Ok(Box::new(Mpg123Decoder::open(path)?)),
        "wav" => Ok(Box::new(WavDecoder::open(path)?)),
        "flac" => Ok(Box::new(FlacDecoder::open(path)?)),
        "ogg" => Ok(Box::new(VorbisDecoder::open(path)?)),
        "opus" => Ok(Box::new(OggOpusDecoder::open(path)?)),
        "webm" | "mka" | "mkv" => Ok(Box::new(WebmDecoder::open(path)?)),
        "m4a" | "mp4" => Ok(Box::new(Mp4AacDecoder::open(path)?)),
        "aac" => Ok(Box::new(AdtsAacDecoder::open(path)?)),
        _ => {
            // Try mpg123 for raw MP3 frame sync (0xFF 0xE0)
            if head.len() >= 2 && head[0] == 0xFF && (head[1] & 0xE0) == 0xE0 {
                return Ok(Box::new(Mpg123Decoder::open(path)?));
            }
            Err(format!("unsupported native audio format: {ext}"))
        }
    }
}

// ============================================================================
// 1. WAV Decoder (pure Rust)
// ============================================================================

struct WavDecoder {
    reader: BufReader<File>,
    sample_rate: u32,
    channels: u16,
    bits_per_sample: u16,
    is_float: bool,
    data_offset: u64,
    data_len: u64,
    bytes_read: u64,
    block_align: usize,
    raw_buf: Vec<u8>,
}

impl WavDecoder {
    fn open(path: &Path) -> Result<Self, String> {
        let mut f = File::open(path).map_err(|e| e.to_string())?;
        let mut hdr = [0u8; 12];
        f.read_exact(&mut hdr).map_err(|e| e.to_string())?;
        if &hdr[0..4] != b"RIFF" || &hdr[8..12] != b"WAVE" {
            return Err("not a RIFF WAVE file".into());
        }
        let mut fmt_tag = 0u16;
        let mut channels = 0u16;
        let mut sample_rate = 0u32;
        let mut bits = 0u16;
        let mut block_align = 0u16;
        let mut data_offset = 0u64;
        let mut data_len = 0u64;
        let mut chdr = [0u8; 8];
        while f.read_exact(&mut chdr).is_ok() {
            let cid = &chdr[0..4];
            let csz = u32::from_le_bytes([chdr[4], chdr[5], chdr[6], chdr[7]]) as u64;
            let pos = f.stream_position().unwrap_or(0);
            if cid == b"fmt " && csz >= 16 {
                let mut fb = vec![0u8; csz.min(64) as usize];
                f.read_exact(&mut fb).map_err(|e| e.to_string())?;
                fmt_tag = u16::from_le_bytes([fb[0], fb[1]]);
                channels = u16::from_le_bytes([fb[2], fb[3]]);
                sample_rate = u32::from_le_bytes([fb[4], fb[5], fb[6], fb[7]]);
                block_align = u16::from_le_bytes([fb[12], fb[13]]);
                bits = u16::from_le_bytes([fb[14], fb[15]]);
                // WAVE_FORMAT_EXTENSIBLE (0xFFFE): subformat GUID first 2 bytes at offset 24
                if fmt_tag == 0xFFFE && fb.len() >= 26 {
                    fmt_tag = u16::from_le_bytes([fb[24], fb[25]]);
                }
            } else if cid == b"data" {
                data_offset = pos;
                data_len = csz;
                break;
            }
            let next = pos + csz + (csz & 1);
            if f.seek(SeekFrom::Start(next)).is_err() {
                break;
            }
        }
        let is_float = fmt_tag == 3;
        if (fmt_tag != 1 && fmt_tag != 3) || channels == 0 || sample_rate == 0 || data_len == 0 {
            return Err("unsupported WAV format".into());
        }
        let block_align = (block_align as usize).max(channels as usize * (bits as usize / 8).max(1));
        f.seek(SeekFrom::Start(data_offset)).map_err(|e| e.to_string())?;
        Ok(Self {
            reader: BufReader::with_capacity(16 * 1024, f),
            sample_rate,
            channels,
            bits_per_sample: bits,
            is_float,
            data_offset,
            data_len,
            bytes_read: 0,
            block_align,
            raw_buf: vec![0u8; block_align * 1024],
        })
    }
}

impl AudioDecoder for WavDecoder {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn duration_sec(&self) -> f64 {
        let total_frames = self.data_len / self.block_align.max(1) as u64;
        total_frames as f64 / self.sample_rate as f64
    }

    fn position_sec(&self) -> f64 {
        let frames = self.bytes_read / self.block_align.max(1) as u64;
        frames as f64 / self.sample_rate as f64
    }

    fn decode_stereo(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        let rem = self.data_len.saturating_sub(self.bytes_read) as usize;
        if rem < self.block_align {
            return Ok(false);
        }
        let want = (rem.min(self.raw_buf.len()) / self.block_align) * self.block_align;
        let mut got = 0usize;
        while got < want {
            let n = self.reader.read(&mut self.raw_buf[got..want]).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            got += n;
        }
        got = (got / self.block_align) * self.block_align;
        if got == 0 {
            return Ok(false);
        }
        self.bytes_read += got as u64;

        let ch = self.channels as usize;
        let bps = (self.bits_per_sample / 8) as usize;
        let frames = got / self.block_align;
        out.reserve(frames * 2);
        let read_sample = |b: &[u8]| -> f32 {
            if self.is_float && bps == 4 {
                f32::from_le_bytes([b[0], b[1], b[2], b[3]])
            } else {
                match bps {
                    1 => (b[0] as f32 - 128.0) / 128.0,
                    2 => i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
                    3 => {
                        let v = ((b[2] as i8 as i32) << 16) | ((b[1] as i32) << 8) | (b[0] as i32);
                        v as f32 / 8_388_608.0
                    }
                    4 => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
                    _ => 0.0,
                }
            }
        };
        for f in 0..frames {
            let off = f * self.block_align;
            let l = read_sample(&self.raw_buf[off..off + bps]);
            let r = if ch >= 2 {
                read_sample(&self.raw_buf[off + bps..off + bps * 2])
            } else {
                l
            };
            out.push(l);
            out.push(r);
        }
        Ok(true)
    }

    fn seek(&mut self, target_sec: f64) -> Result<(), String> {
        let frame = (target_sec.max(0.0) * self.sample_rate as f64).round() as u64;
        let byte_off = (frame * self.block_align as u64).min(self.data_len);
        self.reader
            .seek(SeekFrom::Start(self.data_offset + byte_off))
            .map_err(|e| e.to_string())?;
        self.bytes_read = byte_off;
        Ok(())
    }
}

// ============================================================================
// 2. Ogg Opus Decoder (pure-Rust Ogg demuxer + libopus.so.0)
// ============================================================================

struct OpusHandle {
    lib: &'static OpusLib,
    raw: *mut c_void,
    channels: usize,
    pcm_buf: Vec<f32>,
}

unsafe impl Send for OpusHandle {}

impl OpusHandle {
    fn new(channels: usize) -> Result<Self, String> {
        let lib = opus_lib().ok_or_else(|| "libopus.so.0 unavailable".to_string())?;
        let ch = channels.clamp(1, 2);
        let mut err: c_int = 0;
        let raw = unsafe { (lib.decoder_create)(48_000, ch as c_int, &mut err) };
        if raw.is_null() || err != 0 {
            return Err(format!("opus_decoder_create failed ({err})"));
        }
        // Max Opus frame is 120ms @ 48kHz = 5760 samples/ch
        Ok(Self {
            lib,
            raw,
            channels: ch,
            pcm_buf: vec![0.0f32; 5760 * ch],
        })
    }

    fn reset(&mut self) {
        unsafe {
            (self.lib.decoder_ctl)(self.raw, OPUS_RESET_STATE);
        }
    }

    fn decode_packet(&mut self, pkt: &[u8], gain: f32, out: &mut Vec<f32>) -> Result<usize, String> {
        if pkt.is_empty() {
            return Ok(0);
        }
        let n = unsafe {
            (self.lib.decode_float)(
                self.raw,
                pkt.as_ptr(),
                pkt.len() as i32,
                self.pcm_buf.as_mut_ptr(),
                5760,
                0,
            )
        };
        if n < 0 {
            return Err(format!("opus_decode_float error {n}"));
        }
        let n = n as usize;
        let slice = &self.pcm_buf[..n * self.channels];
        if (gain - 1.0).abs() > 1e-4 {
            out.reserve(n * 2);
            if self.channels == 1 {
                for &s in slice {
                    let v = s * gain;
                    out.push(v);
                    out.push(v);
                }
            } else {
                for &s in slice {
                    out.push(s * gain);
                }
            }
        } else {
            push_interleaved_to_stereo(slice, self.channels, out);
        }
        Ok(n)
    }
}

impl Drop for OpusHandle {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe {
                (self.lib.decoder_destroy)(self.raw);
            }
        }
    }
}

struct OggPage {
    granule: i64,
    serial: u32,
    header_type: u8,
    segments: Vec<u8>,
    body: Vec<u8>,
}

fn read_ogg_page<R: Read>(r: &mut R) -> Option<OggPage> {
    let mut hdr = [0u8; 27];
    r.read_exact(&mut hdr).ok()?;
    if &hdr[0..4] != b"OggS" {
        return None;
    }
    let header_type = hdr[5];
    let granule = i64::from_le_bytes(hdr[6..14].try_into().ok()?);
    let serial = u32::from_le_bytes(hdr[14..18].try_into().ok()?);
    let nseg = hdr[26] as usize;
    let mut segments = vec![0u8; nseg];
    r.read_exact(&mut segments).ok()?;
    let body_len: usize = segments.iter().map(|&s| s as usize).sum();
    let mut body = vec![0u8; body_len];
    r.read_exact(&mut body).ok()?;
    Some(OggPage {
        granule,
        serial,
        header_type,
        segments,
        body,
    })
}

fn find_next_ogg_page(f: &mut BufReader<File>) -> Option<(u64, OggPage)> {
    let mut buf = [0u8; 4096];
    loop {
        let base = f.stream_position().ok()?;
        let n = f.read(&mut buf).ok()?;
        if n < 27 {
            return None;
        }
        for i in 0..=n - 4 {
            if &buf[i..i + 4] == b"OggS" {
                let page_off = base + i as u64;
                f.seek(SeekFrom::Start(page_off)).ok()?;
                if let Some(page) = read_ogg_page(f) {
                    return Some((page_off, page));
                }
                f.seek(SeekFrom::Start(page_off + 1)).ok()?;
                break;
            }
        }
        let next = base + (n - 3) as u64;
        f.seek(SeekFrom::Start(next)).ok()?;
    }
}

struct OggOpusDecoder {
    reader: BufReader<File>,
    file_len: u64,
    data_start: u64,
    serial: u32,
    pre_skip: u64,
    gain: f32,
    total_samples: u64,
    decoded_samples: u64,
    skip_remaining: usize,
    opus: OpusHandle,
    pending_pkts: Vec<Vec<u8>>,
    pkt_cursor: usize,
    partial_pkt: Vec<u8>,
}

impl OggOpusDecoder {
    fn open(path: &Path) -> Result<Self, String> {
        let mut f = BufReader::with_capacity(16 * 1024, File::open(path).map_err(|e| e.to_string())?);
        let file_len = f.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
        f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;

        // Page 0: OpusHead
        let p0 = read_ogg_page(&mut f).ok_or("not a valid Ogg file")?;
        if p0.body.len() < 19 || &p0.body[0..8] != b"OpusHead" {
            return Err("not an Ogg Opus stream".into());
        }
        let channels = p0.body[9] as usize;
        if channels == 0 || channels > 2 {
            return Err(format!("unsupported Opus channel count: {channels}"));
        }
        let pre_skip = u16::from_le_bytes([p0.body[10], p0.body[11]]) as u64;
        let out_gain_q78 = i16::from_le_bytes([p0.body[16], p0.body[17]]) as f32;
        let gain = 10.0f32.powf(out_gain_q78 / (20.0 * 256.0));
        let serial = p0.serial;

        // Skip OpusTags header packet(s) until first audio page
        let mut data_start = f.stream_position().unwrap_or(0);
        let mut saw_tags = false;
        while let Some(page) = read_ogg_page(&mut f) {
            if page.serial != serial {
                continue;
            }
            if !saw_tags && page.body.starts_with(b"OpusTags") {
                saw_tags = true;
            }
            // If packet finishes on this page and tags were seen, next page starts audio
            if saw_tags && page.segments.last().copied().unwrap_or(0) < 255 {
                data_start = f.stream_position().unwrap_or(data_start);
                break;
            }
        }

        // Scan tail for exact last granule position -> duration
        let tail_start = file_len.saturating_sub(65_536);
        let mut last_granule = 0u64;
        if f.seek(SeekFrom::Start(tail_start)).is_ok() {
            let mut tail = Vec::new();
            let _ = f.read_to_end(&mut tail);
            let mut i = 0usize;
            while i + 27 <= tail.len() {
                if &tail[i..i + 4] == b"OggS" {
                    let s = u32::from_le_bytes([tail[i + 14], tail[i + 15], tail[i + 16], tail[i + 17]]);
                    let g = i64::from_le_bytes(tail[i + 6..i + 14].try_into().unwrap());
                    if s == serial && g > 0 {
                        last_granule = g as u64;
                    }
                    i += 27;
                } else {
                    i += 1;
                }
            }
        }
        let total_samples = last_granule.saturating_sub(pre_skip);
        f.seek(SeekFrom::Start(data_start)).map_err(|e| e.to_string())?;
        let opus = OpusHandle::new(channels)?;

        Ok(Self {
            reader: f,
            file_len,
            data_start,
            serial,
            pre_skip,
            gain,
            total_samples,
            decoded_samples: 0,
            skip_remaining: pre_skip as usize,
            opus,
            pending_pkts: Vec::new(),
            pkt_cursor: 0,
            partial_pkt: Vec::new(),
        })
    }

    fn refill_packets(&mut self) -> bool {
        self.pending_pkts.clear();
        self.pkt_cursor = 0;
        while self.pending_pkts.is_empty() {
            let Some(page) = read_ogg_page(&mut self.reader) else {
                return false;
            };
            if page.serial != self.serial {
                continue;
            }
            if (page.header_type & 0x01) == 0 {
                self.partial_pkt.clear();
            }
            let mut off = 0usize;
            for &seg_len in &page.segments {
                let len = seg_len as usize;
                let end = (off + len).min(page.body.len());
                self.partial_pkt.extend_from_slice(&page.body[off..end]);
                off = end;
                if seg_len < 255 {
                    self.pending_pkts.push(std::mem::take(&mut self.partial_pkt));
                }
            }
        }
        true
    }
}

impl AudioDecoder for OggOpusDecoder {
    fn sample_rate(&self) -> u32 {
        48_000
    }

    fn duration_sec(&self) -> f64 {
        self.total_samples as f64 / 48_000.0
    }

    fn position_sec(&self) -> f64 {
        self.decoded_samples as f64 / 48_000.0
    }

    fn decode_stereo(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        let start_len = out.len();
        while out.len() == start_len {
            if self.pkt_cursor >= self.pending_pkts.len() && !self.refill_packets() {
                return Ok(false);
            }
            let pkt = &self.pending_pkts[self.pkt_cursor];
            self.pkt_cursor += 1;
            let before = out.len();
            let frames = self.opus.decode_packet(pkt, self.gain, out)?;
            if self.skip_remaining > 0 {
                let drop_frames = self.skip_remaining.min(frames);
                self.skip_remaining -= drop_frames;
                out.drain(before..before + drop_frames * 2);
                self.decoded_samples += (frames - drop_frames) as u64;
            } else {
                self.decoded_samples += frames as u64;
            }
        }
        Ok(true)
    }

    fn seek(&mut self, target_sec: f64) -> Result<(), String> {
        let target_samples = ((target_sec.max(0.0) * 48_000.0).round() as u64).min(self.total_samples);
        let target_granule = target_samples + self.pre_skip;
        // Back up by 80ms (3840 samples) per RFC 7845 pre-roll for clean Opus MDCT overlap.
        let search_granule = target_granule.saturating_sub(3840);

        self.pending_pkts.clear();
        self.pkt_cursor = 0;
        self.partial_pkt.clear();
        self.opus.reset();

        if target_samples == 0 || self.total_samples == 0 {
            self.reader.seek(SeekFrom::Start(self.data_start)).map_err(|e| e.to_string())?;
            self.decoded_samples = 0;
            self.skip_remaining = self.pre_skip as usize;
            return Ok(());
        }

        // Binary search byte range [data_start, file_len] for page with granule <= search_granule.
        let mut lo = self.data_start;
        let mut hi = self.file_len;
        let mut best_off = self.data_start;
        let mut best_granule = self.pre_skip;

        for _ in 0..16 {
            if hi.saturating_sub(lo) < 4096 {
                break;
            }
            let mid = lo + (hi - lo) / 2;
            self.reader.seek(SeekFrom::Start(mid)).map_err(|e| e.to_string())?;
            let Some((off, page)) = find_next_ogg_page(&mut self.reader) else {
                hi = mid;
                continue;
            };
            if page.serial != self.serial || page.granule < 0 {
                hi = mid;
                continue;
            }
            let g = page.granule as u64;
            if g <= search_granule {
                best_off = off;
                best_granule = g;
                lo = off + 27;
            } else {
                hi = mid;
            }
        }

        // Step one page earlier (or start from best_off) and decode forward discarding pre-roll.
        let start_off = if best_off > self.data_start + 4096 {
            best_off.saturating_sub(4096).max(self.data_start)
        } else {
            self.data_start
        };
        self.reader.seek(SeekFrom::Start(start_off)).map_err(|e| e.to_string())?;
        if start_off > self.data_start {
            // Align to next clean page boundary
            if let Some((aligned_off, _)) = find_next_ogg_page(&mut self.reader) {
                self.reader.seek(SeekFrom::Start(aligned_off)).map_err(|e| e.to_string())?;
            }
        }
        // Read pages until we pass best_granule to prime decoder accurately
        let mut cur_granule = if start_off == self.data_start { 0 } else { best_granule };
        let mut tmp = Vec::with_capacity(4096);
        while cur_granule < target_granule {
            let Some(page) = read_ogg_page(&mut self.reader) else {
                break;
            };
            if page.serial != self.serial {
                continue;
            }
            if page.granule > 0 && (page.granule as u64) <= search_granule {
                cur_granule = page.granule as u64;
                continue;
            }
            if (page.header_type & 0x01) == 0 {
                self.partial_pkt.clear();
            }
            let mut off = 0usize;
            for &seg_len in &page.segments {
                let len = seg_len as usize;
                let end = (off + len).min(page.body.len());
                self.partial_pkt.extend_from_slice(&page.body[off..end]);
                off = end;
                if seg_len < 255 {
                    let pkt = std::mem::take(&mut self.partial_pkt);
                    tmp.clear();
                    let _ = self.opus.decode_packet(&pkt, self.gain, &mut tmp);
                }
            }
            if page.granule > 0 {
                cur_granule = page.granule as u64;
            }
        }
        self.decoded_samples = cur_granule.saturating_sub(self.pre_skip);
        self.skip_remaining = 0;
        Ok(())
    }
}

// ============================================================================
// 3. WebM / Matroska Streaming Demuxer + Opus / AAC Decoder (pure Rust + libopus/libfaad)
// ============================================================================

fn read_vint_id<R: Read>(r: &mut R) -> Option<(u32, usize)> {
    let mut b0 = [0u8; 1];
    r.read_exact(&mut b0).ok()?;
    let first = b0[0];
    if first == 0 {
        return None;
    }
    let len = first.leading_zeros() as usize + 1;
    if len > 4 {
        return None;
    }
    let mut val = first as u32;
    let mut rest = [0u8; 3];
    if len > 1 {
        r.read_exact(&mut rest[..len - 1]).ok()?;
        for &b in &rest[..len - 1] {
            val = (val << 8) | b as u32;
        }
    }
    Some((val, len))
}

fn read_vint_size<R: Read>(r: &mut R) -> Option<(Option<u64>, usize)> {
    let mut b0 = [0u8; 1];
    r.read_exact(&mut b0).ok()?;
    let first = b0[0];
    if first == 0 {
        return None;
    }
    let len = first.leading_zeros() as usize + 1;
    if len > 8 {
        return None;
    }
    let mask = if len == 8 { 0u8 } else { 0xFF >> len };
    let mut val = (first & mask) as u64;
    let mut all_ones = val == mask as u64;
    let mut rest = [0u8; 7];
    if len > 1 {
        r.read_exact(&mut rest[..len - 1]).ok()?;
        for &b in &rest[..len - 1] {
            if b != 0xFF {
                all_ones = false;
            }
            val = (val << 8) | b as u64;
        }
    }
    Some((if all_ones { None } else { Some(val) }, len))
}

fn read_vint_slice(data: &[u8]) -> Option<(u64, usize)> {
    let first = *data.first()?;
    if first == 0 {
        return None;
    }
    let len = first.leading_zeros() as usize + 1;
    if len > 8 || data.len() < len {
        return None;
    }
    let mask = if len == 8 { 0u8 } else { 0xFF >> len };
    let mut val = (first & mask) as u64;
    for &b in &data[1..len] {
        val = (val << 8) | b as u64;
    }
    Some((val, len))
}

fn read_ebml_uint(bytes: &[u8]) -> u64 {
    let mut v = 0u64;
    for &b in bytes {
        v = (v << 8) | b as u64;
    }
    v
}

fn read_ebml_float(bytes: &[u8]) -> f64 {
    match bytes.len() {
        4 => f32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f64,
        8 => f64::from_be_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]),
        _ => 0.0,
    }
}

struct FaadHandle {
    lib: &'static FaadLib,
    raw: *mut c_void,
    sample_rate: u32,
    channels: usize,
}

unsafe impl Send for FaadHandle {}

impl FaadHandle {
    fn from_asc(asc: &[u8]) -> Result<Self, String> {
        let lib = faad_lib().ok_or_else(|| "libfaad.so.2 unavailable".to_string())?;
        let raw = unsafe { (lib.open)() };
        if raw.is_null() {
            return Err("NeAACDecOpen failed".into());
        }
        unsafe {
            let cfg = (lib.get_config)(raw);
            if !cfg.is_null() {
                (*cfg).output_format = FAAD_FMT_16BIT;
                (*cfg).down_matrix = 1;
                (lib.set_config)(raw, cfg);
            }
        }
        let mut asc_mut = asc.to_vec();
        let mut rate: c_ulong = 0;
        let mut ch: u8 = 0;
        let rc = unsafe {
            (lib.init2)(
                raw,
                asc_mut.as_mut_ptr(),
                asc_mut.len() as c_ulong,
                &mut rate,
                &mut ch,
            )
        };
        if rc < 0 || rate == 0 || ch == 0 {
            unsafe { (lib.close)(raw) };
            return Err(format!("NeAACDecInit2 failed (rc={rc})"));
        }
        Ok(Self {
            lib,
            raw,
            sample_rate: rate as u32,
            channels: ch as usize,
        })
    }

    fn decode_frame(&mut self, pkt: &[u8], out: &mut Vec<f32>) -> Result<usize, String> {
        if pkt.is_empty() {
            return Ok(0);
        }
        let mut info = FaadFrameInfo::default();
        let ptr = unsafe {
            (self.lib.decode)(
                self.raw,
                &mut info,
                pkt.as_ptr() as *mut u8,
                pkt.len() as c_ulong,
            )
        };
        if info.error != 0 || ptr.is_null() || info.samples == 0 {
            return Ok(0);
        }
        if info.samplerate > 0 {
            self.sample_rate = info.samplerate as u32;
        }
        let ch = (info.channels as usize).max(1);
        self.channels = ch;
        let total_samples = info.samples as usize;
        let frames = total_samples / ch;
        let pcm = unsafe { std::slice::from_raw_parts(ptr as *const i16, total_samples) };
        out.reserve(frames * 2);
        match ch {
            1 => {
                for &s in pcm {
                    let f = s as f32 / 32768.0;
                    out.push(f);
                    out.push(f);
                }
            }
            2 => {
                for &s in pcm {
                    out.push(s as f32 / 32768.0);
                }
            }
            _ => {
                for f in 0..frames {
                    out.push(pcm[f * ch] as f32 / 32768.0);
                    out.push(pcm[f * ch + 1] as f32 / 32768.0);
                }
            }
        }
        Ok(frames)
    }
}

impl Drop for FaadHandle {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe {
                (self.lib.close)(self.raw);
            }
        }
    }
}

enum WebmCodec {
    Opus(OpusHandle, f32),
    Aac(FaadHandle),
}

struct WebmDecoder {
    reader: BufReader<File>,
    file_len: u64,
    first_cluster_off: u64,
    timestamp_scale_ns: u64,
    duration_sec: f64,
    audio_track_num: u64,
    sample_rate: u32,
    codec_delay_samples: usize,
    skip_remaining: usize,
    cues: Vec<(f64, u64)>, // (time_sec, absolute file offset of Cluster)
    cluster_end: u64,
    cluster_timecode: u64,
    pos_sec: f64,
    codec: WebmCodec,
    block_buf: Vec<u8>,
    frame_queue: Vec<Vec<u8>>,
    frame_idx: usize,
}

impl WebmDecoder {
    fn open(path: &Path) -> Result<Self, String> {
        let mut f = BufReader::with_capacity(32 * 1024, File::open(path).map_err(|e| e.to_string())?);
        let file_len = f.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
        f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;

        // Validate EBML header (0x1A45DFA3)
        let (id, _) = read_vint_id(&mut f).ok_or("invalid EBML header")?;
        if id != 0x1A45_DFA3 {
            return Err("not an EBML/WebM file".into());
        }
        let (Some(ebml_sz), _) = read_vint_size(&mut f).ok_or("bad EBML size")? else {
            return Err("indeterminate EBML header".into());
        };
        f.seek(SeekFrom::Current(ebml_sz as i64)).map_err(|e| e.to_string())?;

        // Segment (0x18538067)
        let (seg_id, _) = read_vint_id(&mut f).ok_or("missing Segment")?;
        if seg_id != 0x1853_8067 {
            return Err("missing Matroska Segment".into());
        }
        let (seg_sz, _) = read_vint_size(&mut f).ok_or("bad Segment size")?;
        let segment_data_start = f.stream_position().map_err(|e| e.to_string())?;
        let segment_end = seg_sz.map(|s| segment_data_start.saturating_add(s).min(file_len)).unwrap_or(file_len);

        let mut timestamp_scale_ns = 1_000_000u64;
        let mut raw_duration = 0.0f64;
        let mut audio_track_num = 0u64;
        let mut codec_id = String::new();
        let mut codec_private = Vec::new();
        let mut codec_delay_ns = 0u64;
        let mut sample_rate = 48_000u32;
        let mut channels = 2usize;
        let mut cues_off: Option<u64> = None;
        let mut cues: Vec<(f64, u64)> = Vec::new();
        let mut first_cluster_off: Option<u64> = None;

        // Parse top-level elements until first Cluster (and follow SeekHead for Cues)
        while f.stream_position().unwrap_or(segment_end) < segment_end {
            let elem_off = f.stream_position().unwrap_or(segment_end);
            let Some((eid, _)) = read_vint_id(&mut f) else { break };
            let Some((esz, _)) = read_vint_size(&mut f) else { break };
            let data_off = f.stream_position().unwrap_or(segment_end);
            match eid {
                0x114D_9B74 => {
                    // SeekHead: locate Cues offset if placed at end of file
                    if let Some(sz) = esz {
                        let mut buf = vec![0u8; sz.min(16_384) as usize];
                        if f.read_exact(&mut buf).is_ok() {
                            parse_seek_head(&buf, segment_data_start, &mut cues_off);
                        }
                        let _ = f.seek(SeekFrom::Start(data_off + sz));
                    } else {
                        break;
                    }
                }
                0x1549_A966 => {
                    // Info
                    if let Some(sz) = esz {
                        let mut buf = vec![0u8; sz.min(65_536) as usize];
                        if f.read_exact(&mut buf).is_ok() {
                            parse_webm_info(&buf, &mut timestamp_scale_ns, &mut raw_duration);
                        }
                        let _ = f.seek(SeekFrom::Start(data_off + sz));
                    } else {
                        break;
                    }
                }
                0x1654_AE6B => {
                    // Tracks
                    if let Some(sz) = esz {
                        let mut buf = vec![0u8; sz.min(131_072) as usize];
                        if f.read_exact(&mut buf).is_ok() {
                            parse_webm_tracks(
                                &buf,
                                &mut audio_track_num,
                                &mut codec_id,
                                &mut codec_private,
                                &mut codec_delay_ns,
                                &mut sample_rate,
                                &mut channels,
                            );
                        }
                        let _ = f.seek(SeekFrom::Start(data_off + sz));
                    } else {
                        break;
                    }
                }
                0x1C53_BB6B => {
                    // Cues right before Clusters
                    if let Some(sz) = esz {
                        let mut buf = vec![0u8; sz.min(512 * 1024) as usize];
                        if f.read_exact(&mut buf).is_ok() {
                            parse_webm_cues(&buf, segment_data_start, timestamp_scale_ns, &mut cues);
                        }
                        let _ = f.seek(SeekFrom::Start(data_off + sz));
                    } else {
                        break;
                    }
                }
                0x1F43_B675 => {
                    // First Cluster!
                    first_cluster_off = Some(elem_off);
                    break;
                }
                _ => {
                    if let Some(sz) = esz {
                        if f.seek(SeekFrom::Start(data_off + sz)).is_err() {
                            break;
                        }
                    } else {
                        break;
                    }
                }
            }
        }

        let first_cluster_off = first_cluster_off.ok_or("WebM has no Clusters")?;
        if audio_track_num == 0 {
            return Err("WebM has no audio track".into());
        }

        // Load Cues from SeekHead offset if located at tail of file
        if cues.is_empty() {
            if let Some(coff) = cues_off {
                if coff < file_len && f.seek(SeekFrom::Start(coff)).is_ok() {
                    if let (Some((0x1C53_BB6B, _)), Some((Some(sz), _))) =
                        (read_vint_id(&mut f), read_vint_size(&mut f))
                    {
                        let mut buf = vec![0u8; sz.min(512 * 1024) as usize];
                        if f.read_exact(&mut buf).is_ok() {
                            parse_webm_cues(&buf, segment_data_start, timestamp_scale_ns, &mut cues);
                        }
                    }
                }
            }
        }
        cues.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut duration_sec = raw_duration * (timestamp_scale_ns as f64 / 1e9);
        if duration_sec <= 0.0 {
            if let Some(&(t, _)) = cues.last() {
                duration_sec = t;
            }
        }

        let (codec, actual_sr, codec_delay_samples) = match codec_id.as_str() {
            "A_OPUS" => {
                let mut pre_skip = ((codec_delay_ns as f64 / 1e9) * 48_000.0).round() as usize;
                let mut gain = 1.0f32;
                let mut ch = channels;
                if codec_private.len() >= 19 && &codec_private[0..8] == b"OpusHead" {
                    ch = (codec_private[9] as usize).clamp(1, 2);
                    if pre_skip == 0 {
                        pre_skip = u16::from_le_bytes([codec_private[10], codec_private[11]]) as usize;
                    }
                    let q78 = i16::from_le_bytes([codec_private[16], codec_private[17]]) as f32;
                    gain = 10.0f32.powf(q78 / (20.0 * 256.0));
                }
                (WebmCodec::Opus(OpusHandle::new(ch)?, gain), 48_000, pre_skip)
            }
            "A_AAC" | "A_AAC/MPEG4/LC" | "A_AAC/MPEG4/SBR" => {
                let faad = FaadHandle::from_asc(&codec_private)?;
                let sr = faad.sample_rate;
                (WebmCodec::Aac(faad), sr, 0)
            }
            other => return Err(format!("unsupported WebM audio codec: {other}")),
        };

        f.seek(SeekFrom::Start(first_cluster_off)).map_err(|e| e.to_string())?;
        Ok(Self {
            reader: f,
            file_len,
            first_cluster_off,
            timestamp_scale_ns,
            duration_sec,
            audio_track_num,
            sample_rate: actual_sr,
            codec_delay_samples,
            skip_remaining: codec_delay_samples,
            cues,
            cluster_end: 0,
            cluster_timecode: 0,
            pos_sec: 0.0,
            codec,
            block_buf: Vec::with_capacity(4096),
            frame_queue: Vec::new(),
            frame_idx: 0,
        })
    }

    fn next_block_frames(&mut self) -> bool {
        self.frame_queue.clear();
        self.frame_idx = 0;

        loop {
            let pos = self.reader.stream_position().unwrap_or(self.file_len);
            if pos >= self.file_len {
                return false;
            }
            // If outside current cluster, scan for next Cluster (0x1F43B675)
            if pos >= self.cluster_end {
                let Some((eid, _)) = read_vint_id(&mut self.reader) else { return false };
                let Some((esz, _)) = read_vint_size(&mut self.reader) else { return false };
                let data_off = self.reader.stream_position().unwrap_or(self.file_len);
                if eid == 0x1F43_B675 {
                    self.cluster_end = esz.map(|s| data_off.saturating_add(s).min(self.file_len)).unwrap_or(self.file_len);
                    self.cluster_timecode = 0;
                    continue;
                }
                if let Some(sz) = esz {
                    if self.reader.seek(SeekFrom::Start(data_off + sz)).is_err() {
                        return false;
                    }
                } else {
                    return false;
                }
                continue;
            }

            let Some((eid, _)) = read_vint_id(&mut self.reader) else { return false };
            let Some((esz, _)) = read_vint_size(&mut self.reader) else { return false };
            let data_off = self.reader.stream_position().unwrap_or(self.file_len);
            match eid {
                0xE7 => {
                    // Cluster Timecode
                    if let Some(sz) = esz {
                        let mut b = [0u8; 8];
                        let n = (sz as usize).min(8);
                        if self.reader.read_exact(&mut b[..n]).is_err() {
                            return false;
                        }
                        self.cluster_timecode = read_ebml_uint(&b[..n]);
                        let _ = self.reader.seek(SeekFrom::Start(data_off + sz));
                    }
                }
                0xA3 => {
                    // SimpleBlock
                    if let Some(sz) = esz {
                        let sz_usize = sz as usize;
                        if sz_usize > 4 * 1024 * 1024 {
                            let _ = self.reader.seek(SeekFrom::Start(data_off + sz));
                            continue;
                        }
                        self.block_buf.resize(sz_usize, 0);
                        if self.reader.read_exact(&mut self.block_buf).is_err() {
                            return false;
                        }
                        if self.extract_block_frames() {
                            return true;
                        }
                    }
                }
                0xA0 => {
                    // BlockGroup: search inside for Block (0xA1)
                    if let Some(sz) = esz {
                        let group_end = (data_off + sz).min(self.file_len);
                        let mut found = false;
                        while self.reader.stream_position().unwrap_or(group_end) < group_end {
                            let Some((gid, _)) = read_vint_id(&mut self.reader) else { break };
                            let Some((gsz, _)) = read_vint_size(&mut self.reader) else { break };
                            let gdata = self.reader.stream_position().unwrap_or(group_end);
                            if gid == 0xA1 {
                                if let Some(bsz) = gsz {
                                    let bsz_u = bsz as usize;
                                    if bsz_u <= 4 * 1024 * 1024 {
                                        self.block_buf.resize(bsz_u, 0);
                                        if self.reader.read_exact(&mut self.block_buf).is_ok()
                                            && self.extract_block_frames()
                                        {
                                            found = true;
                                        }
                                    }
                                }
                            }
                            if let Some(s) = gsz {
                                let _ = self.reader.seek(SeekFrom::Start(gdata + s));
                            } else {
                                break;
                            }
                        }
                        let _ = self.reader.seek(SeekFrom::Start(group_end));
                        if found {
                            return true;
                        }
                    }
                }
                0x1F43_B675 => {
                    // Indeterminate previous Cluster ended, new Cluster started!
                    self.cluster_end = esz.map(|s| data_off.saturating_add(s).min(self.file_len)).unwrap_or(self.file_len);
                    self.cluster_timecode = 0;
                }
                _ => {
                    if let Some(sz) = esz {
                        if self.reader.seek(SeekFrom::Start(data_off + sz)).is_err() {
                            return false;
                        }
                    } else {
                        return false;
                    }
                }
            }
        }
    }

    fn extract_block_frames(&mut self) -> bool {
        let Some((track_num, tlen)) = read_vint_slice(&self.block_buf) else {
            return false;
        };
        if track_num != self.audio_track_num || self.block_buf.len() < tlen + 3 {
            return false;
        }
        let rel_tc = i16::from_be_bytes([self.block_buf[tlen], self.block_buf[tlen + 1]]) as i64;
        let flags = self.block_buf[tlen + 2];
        let lacing = (flags >> 1) & 0x03;
        let payload = &self.block_buf[tlen + 3..];
        let abs_tc = (self.cluster_timecode as i64 + rel_tc).max(0) as u64;
        self.pos_sec = abs_tc as f64 * (self.timestamp_scale_ns as f64 / 1e9);

        match lacing {
            0 => {
                // No lacing: single frame
                self.frame_queue.push(payload.to_vec());
            }
            1 => {
                // Xiph lacing
                if payload.is_empty() {
                    return false;
                }
                let nframes = payload[0] as usize + 1;
                let mut idx = 1usize;
                let mut sizes = Vec::with_capacity(nframes);
                for _ in 0..nframes - 1 {
                    let mut sz = 0usize;
                    while idx < payload.len() {
                        let b = payload[idx] as usize;
                        idx += 1;
                        sz += b;
                        if b < 255 {
                            break;
                        }
                    }
                    sizes.push(sz);
                }
                let mut pos = idx;
                for sz in sizes {
                    let end = (pos + sz).min(payload.len());
                    self.frame_queue.push(payload[pos..end].to_vec());
                    pos = end;
                }
                if pos <= payload.len() {
                    self.frame_queue.push(payload[pos..].to_vec());
                }
            }
            2 => {
                // Fixed-size lacing
                if payload.is_empty() {
                    return false;
                }
                let nframes = payload[0] as usize + 1;
                let data = &payload[1..];
                let fsz = data.len() / nframes;
                if fsz == 0 {
                    return false;
                }
                for i in 0..nframes {
                    self.frame_queue.push(data[i * fsz..(i + 1) * fsz].to_vec());
                }
            }
            3 => {
                // EBML lacing
                if payload.is_empty() {
                    return false;
                }
                let nframes = payload[0] as usize + 1;
                let mut idx = 1usize;
                let Some((first_sz, used)) = read_vint_slice(&payload[idx..]) else {
                    return false;
                };
                idx += used;
                let mut sizes = vec![first_sz as usize];
                let mut prev = first_sz as i64;
                for _ in 1..nframes - 1 {
                    let Some((raw, u)) = read_vint_slice(&payload[idx..]) else {
                        return false;
                    };
                    idx += u;
                    // Signed EBML VINT bias = (2^(7*u - 1)) - 1
                    let bias = (1i64 << (7 * u - 1)) - 1;
                    let delta = raw as i64 - bias;
                    prev = (prev + delta).max(0);
                    sizes.push(prev as usize);
                }
                let mut pos = idx;
                for sz in sizes {
                    let end = (pos + sz).min(payload.len());
                    self.frame_queue.push(payload[pos..end].to_vec());
                    pos = end;
                }
                if pos <= payload.len() {
                    self.frame_queue.push(payload[pos..].to_vec());
                }
            }
            _ => unreachable!(),
        }
        !self.frame_queue.is_empty()
    }
}

fn parse_ebml_children(mut data: &[u8], mut f: impl FnMut(u32, &[u8])) {
    while !data.is_empty() {
        let Some((id, ilen)) = read_vint_slice_id(data) else { break };
        data = &data[ilen..];
        let Some((sz, slen)) = read_vint_slice(data) else { break };
        data = &data[slen..];
        let sz = (sz as usize).min(data.len());
        f(id, &data[..sz]);
        data = &data[sz..];
    }
}

fn read_vint_slice_id(data: &[u8]) -> Option<(u32, usize)> {
    let first = *data.first()?;
    if first == 0 {
        return None;
    }
    let len = first.leading_zeros() as usize + 1;
    if len > 4 || data.len() < len {
        return None;
    }
    let mut val = first as u32;
    for &b in &data[1..len] {
        val = (val << 8) | b as u32;
    }
    Some((val, len))
}

fn parse_seek_head(data: &[u8], seg_start: u64, cues_off: &mut Option<u64>) {
    parse_ebml_children(data, |id, body| {
        if id == 0x4DBB {
            let mut seek_id = 0u32;
            let mut seek_pos = None;
            parse_ebml_children(body, |sid, sbody| match sid {
                0x53AB => seek_id = read_ebml_uint(sbody) as u32,
                0x53AC => seek_pos = Some(read_ebml_uint(sbody)),
                _ => {}
            });
            if seek_id == 0x1C53_BB6B {
                if let Some(p) = seek_pos {
                    *cues_off = Some(seg_start.saturating_add(p));
                }
            }
        }
    });
}

fn parse_webm_info(data: &[u8], ts_scale: &mut u64, duration: &mut f64) {
    parse_ebml_children(data, |id, body| match id {
        0x2A_D7B1 => {
            let v = read_ebml_uint(body);
            if v > 0 {
                *ts_scale = v;
            }
        }
        0x4489 => *duration = read_ebml_float(body),
        _ => {}
    });
}

fn parse_webm_tracks(
    data: &[u8],
    audio_track_num: &mut u64,
    codec_id: &mut String,
    codec_private: &mut Vec<u8>,
    codec_delay_ns: &mut u64,
    sample_rate: &mut u32,
    channels: &mut usize,
) {
    parse_ebml_children(data, |id, body| {
        if id != 0xAE || *audio_track_num != 0 {
            return;
        }
        let mut tnum = 0u64;
        let mut ttype = 0u64;
        let mut cid = String::new();
        let mut cpriv = Vec::new();
        let mut delay = 0u64;
        let mut sr = 48_000u32;
        let mut ch = 2usize;
        parse_ebml_children(body, |tid, tbody| match tid {
            0xD7 => tnum = read_ebml_uint(tbody),
            0x83 => ttype = read_ebml_uint(tbody),
            0x86 => cid = String::from_utf8_lossy(tbody).into_owned(),
            0x63A2 => cpriv = tbody.to_vec(),
            0x56AA => delay = read_ebml_uint(tbody),
            0xE1 => {
                parse_ebml_children(tbody, |aid, abody| match aid {
                    0xB5 => {
                        let r = read_ebml_float(abody);
                        if r > 0.0 {
                            sr = r.round() as u32;
                        }
                    }
                    0x9F => ch = (read_ebml_uint(abody) as usize).max(1),
                    _ => {}
                });
            }
            _ => {}
        });
        if ttype == 2 && tnum > 0 {
            *audio_track_num = tnum;
            *codec_id = cid;
            *codec_private = cpriv;
            *codec_delay_ns = delay;
            *sample_rate = sr;
            *channels = ch;
        }
    });
}

fn parse_webm_cues(data: &[u8], seg_start: u64, ts_scale_ns: u64, out: &mut Vec<(f64, u64)>) {
    parse_ebml_children(data, |id, body| {
        if id != 0xBB {
            return;
        }
        let mut cue_time = None;
        let mut cluster_pos = None;
        parse_ebml_children(body, |cid, cbody| match cid {
            0xB3 => cue_time = Some(read_ebml_uint(cbody)),
            0xB7 => {
                parse_ebml_children(cbody, |pid, pbody| {
                    if pid == 0xF1 && cluster_pos.is_none() {
                        cluster_pos = Some(read_ebml_uint(pbody));
                    }
                });
            }
            _ => {}
        });
        if let (Some(t), Some(p)) = (cue_time, cluster_pos) {
            let sec = t as f64 * (ts_scale_ns as f64 / 1e9);
            out.push((sec, seg_start.saturating_add(p)));
        }
    });
}

impl AudioDecoder for WebmDecoder {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn duration_sec(&self) -> f64 {
        self.duration_sec
    }

    fn position_sec(&self) -> f64 {
        self.pos_sec
    }

    fn decode_stereo(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        let start_len = out.len();
        while out.len() == start_len {
            if self.frame_idx >= self.frame_queue.len() && !self.next_block_frames() {
                return Ok(false);
            }
            let pkt = &self.frame_queue[self.frame_idx];
            self.frame_idx += 1;
            let before = out.len();
            let frames = match &mut self.codec {
                WebmCodec::Opus(op, gain) => op.decode_packet(pkt, *gain, out)?,
                WebmCodec::Aac(faad) => faad.decode_frame(pkt, out)?,
            };
            if self.skip_remaining > 0 {
                let drop_n = self.skip_remaining.min(frames);
                self.skip_remaining -= drop_n;
                out.drain(before..before + drop_n * 2);
            }
            self.pos_sec += frames as f64 / self.sample_rate.max(1) as f64;
        }
        Ok(true)
    }

    fn seek(&mut self, target_sec: f64) -> Result<(), String> {
        let target = target_sec.clamp(0.0, self.duration_sec.max(target_sec));
        self.frame_queue.clear();
        self.frame_idx = 0;
        self.cluster_end = 0;
        if let WebmCodec::Opus(op, _) = &mut self.codec {
            op.reset();
        }
        if target <= 0.01 {
            self.reader.seek(SeekFrom::Start(self.first_cluster_off)).map_err(|e| e.to_string())?;
            self.pos_sec = 0.0;
            self.skip_remaining = self.codec_delay_samples;
            return Ok(());
        }

        // Jump to latest Cue at or before target - 0.08s (80ms pre-roll)
        let pre_target = (target - 0.08).max(0.0);
        let start_off = if !self.cues.is_empty() {
            let idx = self.cues.partition_point(|&(t, _)| t <= pre_target).saturating_sub(1);
            self.cues[idx].1
        } else {
            self.first_cluster_off
        };
        self.reader.seek(SeekFrom::Start(start_off)).map_err(|e| e.to_string())?;
        self.skip_remaining = 0;

        // Decode/skip blocks until we reach target (priming Opus/AAC on the final ~80ms)
        let mut discard = Vec::with_capacity(4096);
        while self.next_block_frames() {
            if self.pos_sec >= target {
                break;
            }
            if target - self.pos_sec <= 0.12 {
                // Prime codec state during pre-roll
                while self.frame_idx < self.frame_queue.len() {
                    let pkt = &self.frame_queue[self.frame_idx];
                    self.frame_idx += 1;
                    discard.clear();
                    let _ = match &mut self.codec {
                        WebmCodec::Opus(op, gain) => op.decode_packet(pkt, *gain, &mut discard),
                        WebmCodec::Aac(faad) => faad.decode_frame(pkt, &mut discard),
                    };
                }
            }
        }
        Ok(())
    }
}

// ============================================================================
// 4. MP4 / M4A (AAC) Streaming Demuxer + libfaad.so.2
// ============================================================================

struct Mp4SampleTable {
    timescale: u32,
    duration_ticks: u64,
    asc: Vec<u8>,
    /// Cumulative sample index, sample_delta pairs from `stts`
    stts: Vec<(u32, u32)>,
    /// `(first_chunk_1based, samples_per_chunk)`
    stsc: Vec<(u32, u32)>,
    sample_sizes: Vec<u32>,
    uniform_sample_size: u32,
    chunk_offsets: Vec<u64>,
}

impl Mp4SampleTable {
    fn total_samples(&self) -> usize {
        self.sample_sizes.len()
    }

    fn sample_size(&self, idx: usize) -> u32 {
        if self.uniform_sample_size > 0 {
            self.uniform_sample_size
        } else {
            self.sample_sizes.get(idx).copied().unwrap_or(0)
        }
    }

    /// Computes exact byte offset in file for `sample_idx`.
    fn locate_sample(&self, sample_idx: usize) -> Option<(u64, u32)> {
        if self.chunk_offsets.is_empty() || self.stsc.is_empty() {
            return None;
        }
        let mut remaining = sample_idx;
        let n_chunks = self.chunk_offsets.len();
        for (i, &(first_chunk, spc)) in self.stsc.iter().enumerate() {
            let start_c = (first_chunk as usize).saturating_sub(1);
            let end_c = self
                .stsc
                .get(i + 1)
                .map(|&(nc, _)| (nc as usize).saturating_sub(1))
                .unwrap_or(n_chunks)
                .min(n_chunks);
            let run_chunks = end_c.saturating_sub(start_c);
            let run_samples = run_chunks.saturating_mul(spc as usize);
            if remaining < run_samples {
                let chunk_in_run = remaining / spc as usize;
                let offset_in_chunk = remaining % spc as usize;
                let chunk_idx = start_c + chunk_in_run;
                let mut byte_off = *self.chunk_offsets.get(chunk_idx)?;
                let first_sample_of_chunk = sample_idx - offset_in_chunk;
                for s in first_sample_of_chunk..sample_idx {
                    byte_off += self.sample_size(s) as u64;
                }
                return Some((byte_off, self.sample_size(sample_idx)));
            }
            remaining -= run_samples;
        }
        None
    }

    fn time_to_sample(&self, target_sec: f64) -> usize {
        let target_ticks = (target_sec.max(0.0) * self.timescale as f64).round() as u64;
        let mut ticks = 0u64;
        let mut sample = 0usize;
        for &(count, delta) in &self.stts {
            let span = count as u64 * delta as u64;
            if ticks + span > target_ticks && delta > 0 {
                let step = ((target_ticks - ticks) / delta as u64) as usize;
                return (sample + step).min(self.total_samples());
            }
            ticks += span;
            sample += count as usize;
        }
        sample.min(self.total_samples())
    }

    fn sample_to_time(&self, sample_idx: usize) -> f64 {
        let mut rem = sample_idx as u64;
        let mut ticks = 0u64;
        for &(count, delta) in &self.stts {
            let take = rem.min(count as u64);
            ticks += take * delta as u64;
            rem -= take;
            if rem == 0 {
                break;
            }
        }
        ticks as f64 / self.timescale.max(1) as f64
    }
}

fn read_u32_be(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

fn read_u64_be(b: &[u8]) -> u64 {
    u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}

fn iter_mp4_boxes(data: &[u8], mut f: impl FnMut([u8; 4], &[u8])) {
    let mut off = 0usize;
    while off + 8 <= data.len() {
        let sz32 = read_u32_be(&data[off..off + 4]) as u64;
        let kind: [u8; 4] = [data[off + 4], data[off + 5], data[off + 6], data[off + 7]];
        let (hdr, total) = if sz32 == 1 {
            if off + 16 > data.len() {
                break;
            }
            (16usize, read_u64_be(&data[off + 8..off + 16]) as usize)
        } else if sz32 == 0 {
            (8usize, data.len() - off)
        } else {
            (8usize, sz32 as usize)
        };
        if total < hdr || off + total > data.len() {
            break;
        }
        f(kind, &data[off + hdr..off + total]);
        off += total;
    }
}

/// Parses MPEG-4 `esds` descriptor tree to extract AudioSpecificConfig (tag 0x05).
fn parse_esds_asc(data: &[u8]) -> Option<Vec<u8>> {
    // FullBox: 4 bytes version+flags
    if data.len() < 8 {
        return None;
    }
    let mut p = 4usize;
    fn read_desc_len(buf: &[u8], p: &mut usize) -> Option<usize> {
        let mut len = 0usize;
        for _ in 0..4 {
            let b = *buf.get(*p)?;
            *p += 1;
            len = (len << 7) | (b & 0x7F) as usize;
            if (b & 0x80) == 0 {
                break;
            }
        }
        Some(len)
    }
    while p < data.len() {
        let tag = data[p];
        p += 1;
        let len = read_desc_len(data, &mut p)?;
        if p + len > data.len() {
            break;
        }
        match tag {
            0x03 => {
                // ES_Descriptor: 2 bytes ES_ID + 1 byte flags (+ optional fields)
                if len < 3 {
                    return None;
                }
                let flags = data[p + 2];
                p += 3;
                if flags & 0x80 != 0 {
                    p += 2;
                }
                if flags & 0x40 != 0 {
                    let ulen = *data.get(p)? as usize;
                    p += 1 + ulen;
                }
                if flags & 0x20 != 0 {
                    p += 2;
                }
            }
            0x04 => {
                // DecoderConfigDescriptor: 13 bytes fixed header before DecoderSpecificInfo
                if len < 13 {
                    return None;
                }
                let obj_type = data[p];
                // 0x40 = MPEG-4 Audio (AAC), 0x67 = MPEG-2 AAC LC
                if obj_type != 0x40 && obj_type != 0x67 {
                    return None;
                }
                p += 13;
            }
            0x05 => {
                // DecoderSpecificInfo = AudioSpecificConfig!
                return Some(data[p..p + len].to_vec());
            }
            _ => {
                p += len;
            }
        }
    }
    None
}

fn parse_mp4_moov(moov: &[u8]) -> Result<Mp4SampleTable, String> {
    let mut found: Option<Mp4SampleTable> = None;
    iter_mp4_boxes(moov, |kind, body| {
        if &kind != b"trak" || found.is_some() {
            return;
        }
        let mut is_audio = false;
        let mut timescale = 0u32;
        let mut duration_ticks = 0u64;
        let mut asc = Vec::new();
        let mut stts = Vec::new();
        let mut stsc = Vec::new();
        let mut sample_sizes = Vec::new();
        let mut uniform_sample_size = 0u32;
        let mut chunk_offsets = Vec::new();

        iter_mp4_boxes(body, |tk, tbody| {
            if &tk != b"mdia" {
                return;
            }
            iter_mp4_boxes(tbody, |mk, mbody| match &mk {
                b"mdhd" => {
                    if mbody.len() >= 24 {
                        let ver = mbody[0];
                        if ver == 0 {
                            timescale = read_u32_be(&mbody[12..16]);
                            duration_ticks = read_u32_be(&mbody[16..20]) as u64;
                        } else if ver == 1 && mbody.len() >= 32 {
                            timescale = read_u32_be(&mbody[20..24]);
                            duration_ticks = read_u64_be(&mbody[24..32]);
                        }
                    }
                }
                b"hdlr" => {
                    if mbody.len() >= 12 && &mbody[8..12] == b"soun" {
                        is_audio = true;
                    }
                }
                b"minf" => {
                    iter_mp4_boxes(mbody, |ik, ibody| {
                        if &ik != b"stbl" {
                            return;
                        }
                        iter_mp4_boxes(ibody, |sk, sbody| match &sk {
                            b"stsd" => {
                                // 4 bytes ver/flags + 4 bytes count, then SampleEntry boxes
                                if sbody.len() > 8 {
                                    iter_mp4_boxes(&sbody[8..], |ek, ebody| {
                                        if &ek == b"mp4a" && ebody.len() > 28 {
                                            // AudioSampleEntry is 28 bytes before child boxes (esds)
                                            iter_mp4_boxes(&ebody[28..], |ck, cbody| {
                                                if &ck == b"esds" {
                                                    if let Some(a) = parse_esds_asc(cbody) {
                                                        asc = a;
                                                    }
                                                }
                                            });
                                        }
                                    });
                                }
                            }
                            b"stts" => {
                                if sbody.len() >= 8 {
                                    let count = read_u32_be(&sbody[4..8]) as usize;
                                    let mut p = 8;
                                    for _ in 0..count {
                                        if p + 8 > sbody.len() {
                                            break;
                                        }
                                        stts.push((
                                            read_u32_be(&sbody[p..p + 4]),
                                            read_u32_be(&sbody[p + 4..p + 8]),
                                        ));
                                        p += 8;
                                    }
                                }
                            }
                            b"stsc" => {
                                if sbody.len() >= 8 {
                                    let count = read_u32_be(&sbody[4..8]) as usize;
                                    let mut p = 8;
                                    for _ in 0..count {
                                        if p + 12 > sbody.len() {
                                            break;
                                        }
                                        stsc.push((
                                            read_u32_be(&sbody[p..p + 4]),
                                            read_u32_be(&sbody[p + 4..p + 8]),
                                        ));
                                        p += 12;
                                    }
                                }
                            }
                            b"stsz" => {
                                if sbody.len() >= 12 {
                                    uniform_sample_size = read_u32_be(&sbody[4..8]);
                                    let count = read_u32_be(&sbody[8..12]) as usize;
                                    if uniform_sample_size == 0 {
                                        sample_sizes.reserve(count);
                                        let mut p = 12;
                                        for _ in 0..count {
                                            if p + 4 > sbody.len() {
                                                break;
                                            }
                                            sample_sizes.push(read_u32_be(&sbody[p..p + 4]));
                                            p += 4;
                                        }
                                    } else {
                                        sample_sizes.resize(count, uniform_sample_size);
                                    }
                                }
                            }
                            b"stco" => {
                                if sbody.len() >= 8 {
                                    let count = read_u32_be(&sbody[4..8]) as usize;
                                    chunk_offsets.reserve(count);
                                    let mut p = 8;
                                    for _ in 0..count {
                                        if p + 4 > sbody.len() {
                                            break;
                                        }
                                        chunk_offsets.push(read_u32_be(&sbody[p..p + 4]) as u64);
                                        p += 4;
                                    }
                                }
                            }
                            b"co64" => {
                                if sbody.len() >= 8 {
                                    let count = read_u32_be(&sbody[4..8]) as usize;
                                    chunk_offsets.reserve(count);
                                    let mut p = 8;
                                    for _ in 0..count {
                                        if p + 8 > sbody.len() {
                                            break;
                                        }
                                        chunk_offsets.push(read_u64_be(&sbody[p..p + 8]));
                                        p += 8;
                                    }
                                }
                            }
                            _ => {}
                        });
                    });
                }
                _ => {}
            });
        });

        if is_audio && !asc.is_empty() && !chunk_offsets.is_empty() && !sample_sizes.is_empty() {
            found = Some(Mp4SampleTable {
                timescale: timescale.max(1),
                duration_ticks,
                asc,
                stts,
                stsc,
                sample_sizes,
                uniform_sample_size,
                chunk_offsets,
            });
        }
    });
    found.ok_or_else(|| "no AAC audio track in MP4/M4A".to_string())
}

struct Mp4AacDecoder {
    reader: BufReader<File>,
    table: Mp4SampleTable,
    faad: FaadHandle,
    sample_idx: usize,
    cur_file_pos: u64,
    pkt_buf: Vec<u8>,
}

impl Mp4AacDecoder {
    fn open(path: &Path) -> Result<Self, String> {
        let mut f = File::open(path).map_err(|e| e.to_string())?;
        let file_len = f.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
        f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;

        // Locate top-level `moov` box without reading `mdat` into memory!
        let mut moov_bytes = None;
        let mut off = 0u64;
        let mut hdr = [0u8; 8];
        while off + 8 <= file_len {
            f.seek(SeekFrom::Start(off)).map_err(|e| e.to_string())?;
            if f.read_exact(&mut hdr).is_err() {
                break;
            }
            let sz32 = read_u32_be(&hdr[0..4]) as u64;
            let kind = &hdr[4..8];
            let (hdr_sz, total) = if sz32 == 1 {
                let mut ext = [0u8; 8];
                f.read_exact(&mut ext).map_err(|e| e.to_string())?;
                (16u64, read_u64_be(&ext))
            } else if sz32 == 0 {
                (8u64, file_len - off)
            } else {
                (8u64, sz32)
            };
            if total < hdr_sz {
                break;
            }
            if kind == b"moov" {
                let body_sz = (total - hdr_sz) as usize;
                if body_sz > 16 * 1024 * 1024 {
                    return Err("moov atom too large".into());
                }
                let mut buf = vec![0u8; body_sz];
                f.read_exact(&mut buf).map_err(|e| e.to_string())?;
                moov_bytes = Some(buf);
                break;
            }
            off = off.saturating_add(total);
        }
        let moov = moov_bytes.ok_or("MP4 missing moov atom")?;
        let table = parse_mp4_moov(&moov)?;
        let faad = FaadHandle::from_asc(&table.asc)?;
        Ok(Self {
            reader: BufReader::with_capacity(32 * 1024, f),
            table,
            faad,
            sample_idx: 0,
            cur_file_pos: u64::MAX,
            pkt_buf: Vec::with_capacity(2048),
        })
    }
}

impl AudioDecoder for Mp4AacDecoder {
    fn sample_rate(&self) -> u32 {
        self.faad.sample_rate
    }

    fn duration_sec(&self) -> f64 {
        self.table.duration_ticks as f64 / self.table.timescale.max(1) as f64
    }

    fn position_sec(&self) -> f64 {
        self.table.sample_to_time(self.sample_idx)
    }

    fn decode_stereo(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        let start_len = out.len();
        while out.len() == start_len {
            if self.sample_idx >= self.table.total_samples() {
                return Ok(false);
            }
            let Some((off, sz)) = self.table.locate_sample(self.sample_idx) else {
                return Ok(false);
            };
            self.sample_idx += 1;
            if sz == 0 || sz > 256 * 1024 {
                continue;
            }
            if self.cur_file_pos != off {
                self.reader.seek(SeekFrom::Start(off)).map_err(|e| e.to_string())?;
                self.cur_file_pos = off;
            }
            self.pkt_buf.resize(sz as usize, 0);
            if self.reader.read_exact(&mut self.pkt_buf).is_err() {
                return Ok(false);
            }
            self.cur_file_pos += sz as u64;
            let _ = self.faad.decode_frame(&self.pkt_buf, out)?;
        }
        Ok(true)
    }

    fn seek(&mut self, target_sec: f64) -> Result<(), String> {
        let target = self.table.time_to_sample(target_sec);
        // Prime 1 AAC frame before target for clean MDCT windowing
        let prime = target.saturating_sub(1);
        self.sample_idx = prime;
        self.cur_file_pos = u64::MAX;
        if prime < target {
            let mut discard = Vec::with_capacity(4096);
            let _ = self.decode_stereo(&mut discard);
        }
        Ok(())
    }
}

// ============================================================================
// 4b. Raw ADTS .aac Decoder (libfaad.so.2)
// ============================================================================

struct AdtsAacDecoder {
    reader: BufReader<File>,
    file_len: u64,
    bytes_read: u64,
    faad: FaadHandle,
    buf: Vec<u8>,
    buf_pos: usize,
    decoded_frames: u64,
    avg_bitrate: f64,
}

impl AdtsAacDecoder {
    fn open(path: &Path) -> Result<Self, String> {
        let lib = faad_lib().ok_or_else(|| "libfaad.so.2 unavailable".to_string())?;
        let mut f = BufReader::with_capacity(16 * 1024, File::open(path).map_err(|e| e.to_string())?);
        let file_len = f.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
        f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;

        let mut buf = vec![0u8; 8192];
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        buf.truncate(n);
        if n < 16 {
            return Err("ADTS file too short".into());
        }
        let raw = unsafe { (lib.open)() };
        if raw.is_null() {
            return Err("NeAACDecOpen failed".into());
        }
        unsafe {
            let cfg = (lib.get_config)(raw);
            if !cfg.is_null() {
                (*cfg).output_format = FAAD_FMT_16BIT;
                (*cfg).down_matrix = 1;
                (lib.set_config)(raw, cfg);
            }
        }
        let mut sr: c_ulong = 0;
        let mut ch: u8 = 0;
        let consumed = unsafe {
            (lib.init)(raw, buf.as_mut_ptr(), buf.len() as c_ulong, &mut sr, &mut ch)
        };
        if consumed < 0 || sr == 0 || ch == 0 {
            unsafe { (lib.close)(raw) };
            return Err("NeAACDecInit failed".into());
        }
        let faad = FaadHandle {
            lib,
            raw,
            sample_rate: sr as u32,
            channels: ch as usize,
        };
        Ok(Self {
            reader: f,
            file_len,
            bytes_read: n as u64,
            faad,
            buf,
            buf_pos: consumed as usize,
            decoded_frames: 0,
            avg_bitrate: 16_000.0, // refined as frames decode
        })
    }

    fn refill(&mut self) {
        if self.buf_pos > 0 {
            let rem = self.buf.len().saturating_sub(self.buf_pos);
            self.buf.copy_within(self.buf_pos.., 0);
            self.buf.truncate(rem);
            self.buf_pos = 0;
        }
        if self.buf.len() < 4096 {
            let old = self.buf.len();
            self.buf.resize(old + 8192, 0);
            if let Ok(n) = self.reader.read(&mut self.buf[old..]) {
                self.buf.truncate(old + n);
                self.bytes_read += n as u64;
            } else {
                self.buf.truncate(old);
            }
        }
    }
}

impl AudioDecoder for AdtsAacDecoder {
    fn sample_rate(&self) -> u32 {
        self.faad.sample_rate
    }

    fn duration_sec(&self) -> f64 {
        (self.file_len as f64 / self.avg_bitrate.max(4000.0)).max(0.0)
    }

    fn position_sec(&self) -> f64 {
        self.decoded_frames as f64 / self.faad.sample_rate.max(1) as f64
    }

    fn decode_stereo(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        self.refill();
        if self.buf_pos >= self.buf.len() {
            return Ok(false);
        }
        let mut info = FaadFrameInfo::default();
        let avail = &mut self.buf[self.buf_pos..];
        let ptr = unsafe {
            (self.faad.lib.decode)(
                self.faad.raw,
                &mut info,
                avail.as_mut_ptr(),
                avail.len() as c_ulong,
            )
        };
        let used = (info.bytesconsumed as usize).max(1).min(avail.len());
        self.buf_pos += used;
        if info.error != 0 || ptr.is_null() || info.samples == 0 {
            return Ok(self.buf_pos < self.buf.len() || self.bytes_read < self.file_len);
        }
        let ch = (info.channels as usize).max(1);
        let frames = info.samples as usize / ch;
        self.decoded_frames += frames as u64;
        if frames > 0 {
            let sec = frames as f64 / self.faad.sample_rate.max(1) as f64;
            let inst_bps = used as f64 / sec;
            self.avg_bitrate = self.avg_bitrate * 0.95 + inst_bps * 0.05;
        }
        let pcm = unsafe { std::slice::from_raw_parts(ptr as *const i16, info.samples as usize) };
        out.reserve(frames * 2);
        for f in 0..frames {
            let l = pcm[f * ch] as f32 / 32768.0;
            let r = if ch >= 2 { pcm[f * ch + 1] as f32 / 32768.0 } else { l };
            out.push(l);
            out.push(r);
        }
        Ok(true)
    }

    fn seek(&mut self, target_sec: f64) -> Result<(), String> {
        let dur = self.duration_sec().max(1.0);
        let frac = (target_sec / dur).clamp(0.0, 0.99);
        let off = (frac * self.file_len as f64) as u64;
        self.reader.seek(SeekFrom::Start(off)).map_err(|e| e.to_string())?;
        self.buf.clear();
        self.buf_pos = 0;
        self.bytes_read = off;
        self.refill();
        // Resync to ADTS 12-bit syncword 0xFFF
        for i in 0..self.buf.len().saturating_sub(2) {
            if self.buf[i] == 0xFF && (self.buf[i + 1] & 0xF0) == 0xF0 {
                self.buf_pos = i;
                break;
            }
        }
        self.decoded_frames = (target_sec.max(0.0) * self.faad.sample_rate as f64).round() as u64;
        Ok(())
    }
}

// ============================================================================
// 5. MP3 Decoder (libmpg123.so.0)
// ============================================================================

struct Mpg123Decoder {
    lib: &'static Mpg123Lib,
    handle: *mut c_void,
    sample_rate: u32,
    channels: usize,
    total_frames: u64,
    pos_frames: u64,
    buf: Vec<f32>,
}

unsafe impl Send for Mpg123Decoder {}

impl Mpg123Decoder {
    fn open(path: &Path) -> Result<Self, String> {
        let lib = mpg123_lib().ok_or_else(|| "libmpg123.so.0 unavailable".to_string())?;
        let cpath = CString::new(path.to_str().ok_or("invalid path")?).map_err(|e| e.to_string())?;
        let mut err: c_int = 0;
        let handle = unsafe { (lib.new)(ptr::null(), &mut err) };
        if handle.is_null() {
            return Err(format!("mpg123_new failed ({err})"));
        }
        unsafe {
            (lib.param)(handle, MPG123_ADD_FLAGS, MPG123_FORCE_FLOAT | MPG123_QUIET, 0.0);
        }
        if unsafe { (lib.open)(handle, cpath.as_ptr()) } != MPG123_OK {
            unsafe { (lib.delete)(handle) };
            return Err("mpg123_open failed".into());
        }
        let mut rate: c_long = 0;
        let mut ch: c_int = 0;
        let mut enc: c_int = 0;
        if unsafe { (lib.getformat)(handle, &mut rate, &mut ch, &mut enc) } != MPG123_OK
            || rate <= 0
            || ch <= 0
        {
            unsafe {
                (lib.close)(handle);
                (lib.delete)(handle);
            }
            return Err("mpg123_getformat failed".into());
        }
        let len = unsafe { (lib.length)(handle) }.max(0) as u64;
        Ok(Self {
            lib,
            handle,
            sample_rate: rate as u32,
            channels: ch as usize,
            total_frames: len,
            pos_frames: 0,
            buf: vec![0.0f32; 2048 * ch as usize],
        })
    }
}

impl Drop for Mpg123Decoder {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                (self.lib.close)(self.handle);
                (self.lib.delete)(self.handle);
            }
            self.handle = ptr::null_mut();
        }
    }
}

impl AudioDecoder for Mpg123Decoder {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn duration_sec(&self) -> f64 {
        self.total_frames as f64 / self.sample_rate.max(1) as f64
    }

    fn position_sec(&self) -> f64 {
        self.pos_frames as f64 / self.sample_rate.max(1) as f64
    }

    fn decode_stereo(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        let mut done: usize = 0;
        let max_bytes = self.buf.len() * std::mem::size_of::<f32>();
        let rc = unsafe {
            (self.lib.read)(
                self.handle,
                self.buf.as_mut_ptr() as *mut u8,
                max_bytes,
                &mut done,
            )
        };
        if rc == MPG123_NEW_FORMAT {
            let mut rate: c_long = 0;
            let mut ch: c_int = 0;
            let mut enc: c_int = 0;
            unsafe {
                (self.lib.getformat)(self.handle, &mut rate, &mut ch, &mut enc);
            }
            if rate > 0 {
                self.sample_rate = rate as u32;
            }
            if ch > 0 {
                self.channels = ch as usize;
            }
        }
        let floats = done / std::mem::size_of::<f32>();
        if floats > 0 {
            let frames = floats / self.channels.max(1);
            push_interleaved_to_stereo(&self.buf[..floats], self.channels, out);
            self.pos_frames += frames as u64;
            return Ok(true);
        }
        if rc == MPG123_DONE {
            return Ok(false);
        }
        Ok(rc == MPG123_OK || rc == MPG123_NEW_FORMAT)
    }

    fn seek(&mut self, target_sec: f64) -> Result<(), String> {
        let target = (target_sec.max(0.0) * self.sample_rate as f64).round() as i64;
        let actual = unsafe { (self.lib.seek)(self.handle, target, SEEK_SET) };
        if actual < 0 {
            return Err("mpg123_seek failed".into());
        }
        self.pos_frames = actual as u64;
        Ok(())
    }
}

// ============================================================================
// 6. FLAC Decoder (libFLAC.so.14)
// ============================================================================

struct FlacCbState {
    sample_rate: u32,
    channels: u32,
    total_samples: u64,
    pos_samples: u64,
    pending: Vec<f32>,
}

unsafe extern "C" fn flac_write_cb(
    _dec: *const c_void,
    frame: *const FlacFrameHeaderPrefix,
    buffer: *const *const i32,
    client_data: *mut c_void,
) -> c_int {
    let st = unsafe { &mut *(client_data as *mut FlacCbState) };
    let hdr = unsafe { &*frame };
    let n = hdr.blocksize as usize;
    let ch = hdr.channels as usize;
    let bps = hdr.bits_per_sample.clamp(8, 32);
    let scale = 1.0f32 / (1u64 << (bps - 1)) as f32;
    if hdr.sample_rate > 0 {
        st.sample_rate = hdr.sample_rate;
    }
    st.channels = hdr.channels;
    st.pending.reserve(n * 2);
    if ch == 1 {
        let c0 = unsafe { std::slice::from_raw_parts(*buffer, n) };
        for &s in c0 {
            let f = s as f32 * scale;
            st.pending.push(f);
            st.pending.push(f);
        }
    } else if ch >= 2 {
        let c0 = unsafe { std::slice::from_raw_parts(*buffer, n) };
        let c1 = unsafe { std::slice::from_raw_parts(*buffer.add(1), n) };
        for i in 0..n {
            st.pending.push(c0[i] as f32 * scale);
            st.pending.push(c1[i] as f32 * scale);
        }
    }
    st.pos_samples += n as u64;
    FLAC_WRITE_CONTINUE
}

unsafe extern "C" fn flac_meta_cb(
    _dec: *const c_void,
    meta: *const FlacStreamInfoPrefix,
    client_data: *mut c_void,
) {
    let m = unsafe { &*meta };
    if m.meta_type == FLAC_METADATA_STREAMINFO {
        let st = unsafe { &mut *(client_data as *mut FlacCbState) };
        st.sample_rate = m.sample_rate;
        st.channels = m.channels;
        st.total_samples = m.total_samples;
    }
}

unsafe extern "C" fn flac_err_cb(_dec: *const c_void, _status: c_int, _client_data: *mut c_void) {}

struct FlacDecoder {
    lib: &'static FlacLib,
    handle: *mut c_void,
    state: Box<FlacCbState>,
}

unsafe impl Send for FlacDecoder {}

impl FlacDecoder {
    fn open(path: &Path) -> Result<Self, String> {
        let lib = flac_lib().ok_or_else(|| "libFLAC unavailable".to_string())?;
        let cpath = CString::new(path.to_str().ok_or("invalid path")?).map_err(|e| e.to_string())?;
        let handle = unsafe { (lib.new)() };
        if handle.is_null() {
            return Err("FLAC__stream_decoder_new failed".into());
        }
        let mut state = Box::new(FlacCbState {
            sample_rate: 44_100,
            channels: 2,
            total_samples: 0,
            pos_samples: 0,
            pending: Vec::with_capacity(8192),
        });
        let st_ptr: *mut FlacCbState = &mut *state;
        let rc = unsafe {
            (lib.init_file)(
                handle,
                cpath.as_ptr(),
                flac_write_cb,
                Some(flac_meta_cb),
                flac_err_cb,
                st_ptr.cast(),
            )
        };
        if rc != FLAC_INIT_OK {
            unsafe { (lib.delete)(handle) };
            return Err(format!("FLAC init_file failed ({rc})"));
        }
        unsafe {
            (lib.process_until_end_of_metadata)(handle);
        }
        if state.sample_rate == 0 {
            unsafe {
                (lib.finish)(handle);
                (lib.delete)(handle);
            }
            return Err("FLAC invalid metadata".into());
        }
        Ok(Self { lib, handle, state })
    }
}

impl Drop for FlacDecoder {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                (self.lib.finish)(self.handle);
                (self.lib.delete)(self.handle);
            }
            self.handle = ptr::null_mut();
        }
    }
}

impl AudioDecoder for FlacDecoder {
    fn sample_rate(&self) -> u32 {
        self.state.sample_rate
    }

    fn duration_sec(&self) -> f64 {
        self.state.total_samples as f64 / self.state.sample_rate.max(1) as f64
    }

    fn position_sec(&self) -> f64 {
        self.state.pos_samples as f64 / self.state.sample_rate.max(1) as f64
    }

    fn decode_stereo(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        self.state.pending.clear();
        while self.state.pending.is_empty() {
            let st = unsafe { (self.lib.get_state)(self.handle) };
            if st == FLAC_STATE_END_OF_STREAM {
                return Ok(false);
            }
            let ok = unsafe { (self.lib.process_single)(self.handle) };
            if ok == 0 {
                return Ok(false);
            }
            if unsafe { (self.lib.get_state)(self.handle) } == FLAC_STATE_END_OF_STREAM
                && self.state.pending.is_empty()
            {
                return Ok(false);
            }
        }
        out.extend_from_slice(&self.state.pending);
        self.state.pending.clear();
        Ok(true)
    }

    fn seek(&mut self, target_sec: f64) -> Result<(), String> {
        let target = ((target_sec.max(0.0) * self.state.sample_rate as f64).round() as u64)
            .min(self.state.total_samples.saturating_sub(1));
        self.state.pending.clear();
        let ok = unsafe { (self.lib.seek_absolute)(self.handle, target) };
        if ok == 0 {
            return Err("FLAC seek failed".into());
        }
        self.state.pos_samples = target;
        Ok(())
    }
}

// ============================================================================
// 7. Ogg Vorbis Decoder (libvorbisfile.so.3)
// ============================================================================

struct VorbisDecoder {
    lib: &'static VorbisLib,
    vf: Box<[u64; 128]>, // 1024 bytes (>= 944 sizeof(OggVorbis_File)), 8-byte aligned
    sample_rate: u32,
    channels: usize,
    duration: f64,
    pos_frames: u64,
}

unsafe impl Send for VorbisDecoder {}

impl VorbisDecoder {
    fn open(path: &Path) -> Result<Self, String> {
        let lib = vorbis_lib().ok_or_else(|| "libvorbisfile.so.3 unavailable".to_string())?;
        let cpath = CString::new(path.to_str().ok_or("invalid path")?).map_err(|e| e.to_string())?;
        let mut vf = Box::new([0u64; 128]);
        let rc = unsafe { (lib.ov_fopen)(cpath.as_ptr(), vf.as_mut_ptr().cast()) };
        if rc != 0 {
            return Err(format!("ov_fopen failed ({rc})"));
        }
        let info = unsafe { (lib.ov_info)(vf.as_mut_ptr().cast(), -1) };
        if info.is_null() {
            unsafe { (lib.ov_clear)(vf.as_mut_ptr().cast()) };
            return Err("ov_info failed".into());
        }
        let (sr, ch) = unsafe { ((*info).rate as u32, (*info).channels as usize) };
        let dur = unsafe { (lib.ov_time_total)(vf.as_mut_ptr().cast(), -1) };
        Ok(Self {
            lib,
            vf,
            sample_rate: sr.max(1),
            channels: ch.max(1),
            duration: if dur > 0.0 { dur } else { 0.0 },
            pos_frames: 0,
        })
    }
}

impl Drop for VorbisDecoder {
    fn drop(&mut self) {
        unsafe {
            (self.lib.ov_clear)(self.vf.as_mut_ptr().cast());
        }
    }
}

impl AudioDecoder for VorbisDecoder {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn duration_sec(&self) -> f64 {
        self.duration
    }

    fn position_sec(&self) -> f64 {
        self.pos_frames as f64 / self.sample_rate.max(1) as f64
    }

    fn decode_stereo(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        let mut pcm_ptr: *mut *mut f32 = ptr::null_mut();
        let mut section: c_int = 0;
        let n = unsafe {
            (self.lib.ov_read_float)(self.vf.as_mut_ptr().cast(), &mut pcm_ptr, 1024, &mut section)
        };
        if n <= 0 {
            return Ok(false);
        }
        let frames = n as usize;
        out.reserve(frames * 2);
        unsafe {
            let c0 = std::slice::from_raw_parts(*pcm_ptr, frames);
            if self.channels >= 2 {
                let c1 = std::slice::from_raw_parts(*pcm_ptr.add(1), frames);
                for i in 0..frames {
                    out.push(c0[i]);
                    out.push(c1[i]);
                }
            } else {
                for &s in c0 {
                    out.push(s);
                    out.push(s);
                }
            }
        }
        self.pos_frames += frames as u64;
        Ok(true)
    }

    fn seek(&mut self, target_sec: f64) -> Result<(), String> {
        let t = target_sec.clamp(0.0, self.duration.max(target_sec));
        let rc = unsafe { (self.lib.ov_time_seek)(self.vf.as_mut_ptr().cast(), t) };
        if rc != 0 {
            return Err(format!("ov_time_seek failed ({rc})"));
        }
        self.pos_frames = (t * self.sample_rate as f64).round() as u64;
        Ok(())
    }
}

// ============================================================================
// 8. Dolby Digital AC-3 / 5.1 Surround Decoder (via 67 KB liba52.so.0)
// ============================================================================

struct Ac3Decoder {
    lib: &'static A52Lib,
    state: *mut c_void,
    file: File,
    file_len: u64,
    first_sync: u64,
    frame_bytes: usize,
    sample_rate: u32,
    out_channels: usize,
    req_flags: c_int,
    duration: f64,
    pos_frames: u64,
    buf: Vec<u8>,
    cursor: usize,
    valid: usize,
    scratch_6ch: Vec<f32>,
}

unsafe impl Send for Ac3Decoder {}

impl Ac3Decoder {
    fn open(path: &Path) -> Result<Self, String> {
        let lib = a52_lib().ok_or_else(|| "liba52.so.0 unavailable".to_string())?;
        let mut file = File::open(path).map_err(|e| e.to_string())?;
        let file_len = file.metadata().map(|m| m.len()).unwrap_or(0);
        if file_len < 7 {
            return Err("AC-3 file too short".into());
        }

        // Scan up to 64 KiB for the first valid AC-3 sync frame (0x0B 0x77).
        let probe_len = (file_len as usize).min(65536);
        let mut probe = vec![0u8; probe_len];
        let n = file.read(&mut probe).map_err(|e| e.to_string())?;
        probe.truncate(n);

        let mut found: Option<(u64, usize, c_int, u32)> = None;
        let mut i = 0usize;
        while i + 7 <= probe.len() {
            if probe[i] == 0x0B && probe[i + 1] == 0x77 {
                let mut flags: c_int = 0;
                let mut sr: c_int = 0;
                let mut br: c_int = 0;
                let fsize = unsafe {
                    (lib.syncinfo)(probe[i..].as_mut_ptr(), &mut flags, &mut sr, &mut br)
                };
                if fsize >= 7 && fsize <= 3840 && sr > 0 {
                    found = Some((i as u64, fsize as usize, flags, sr as u32));
                    break;
                }
            }
            i += 1;
        }
        let (first_sync, frame_bytes, src_flags, sample_rate) =
            found.ok_or_else(|| "no valid AC-3 sync frame found".to_string())?;

        let is_51 = (src_flags & A52_CHANNEL_MASK) == A52_3F2R && (src_flags & A52_LFE) != 0;
        let (out_channels, req_flags) = if is_51 {
            (6usize, A52_3F2R | A52_LFE)
        } else {
            (2usize, A52_STEREO | A52_ADJUST_LEVEL)
        };

        let total_ac3_frames = file_len.saturating_sub(first_sync) / frame_bytes as u64;
        let duration = (total_ac3_frames * 1536) as f64 / sample_rate as f64;

        file.seek(SeekFrom::Start(first_sync)).map_err(|e| e.to_string())?;
        let state = unsafe { (lib.init)(0) };
        if state.is_null() {
            return Err("a52_init failed".into());
        }

        Ok(Self {
            lib,
            state,
            file,
            file_len,
            first_sync,
            frame_bytes,
            sample_rate,
            out_channels,
            req_flags,
            duration,
            pos_frames: 0,
            buf: vec![0u8; 16384],
            cursor: 0,
            valid: 0,
            scratch_6ch: Vec::new(),
        })
    }

    fn refill(&mut self, need: usize) -> bool {
        if self.valid - self.cursor >= need {
            return true;
        }
        if self.cursor > 0 {
            let rem = self.valid - self.cursor;
            if rem > 0 {
                self.buf.copy_within(self.cursor..self.valid, 0);
            }
            self.valid = rem;
            self.cursor = 0;
        }
        if self.buf.len() < need {
            self.buf.resize(need.max(8192), 0);
        }
        while self.valid < need {
            match self.file.read(&mut self.buf[self.valid..]) {
                Ok(0) => break,
                Ok(n) => self.valid += n,
                Err(_) => break,
            }
        }
        self.valid >= need
    }
}

impl Drop for Ac3Decoder {
    fn drop(&mut self) {
        if !self.state.is_null() {
            unsafe {
                (self.lib.free)(self.state);
            }
            self.state = ptr::null_mut();
        }
    }
}

impl AudioDecoder for Ac3Decoder {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn channels(&self) -> usize {
        self.out_channels
    }

    fn duration_sec(&self) -> f64 {
        self.duration
    }

    fn position_sec(&self) -> f64 {
        self.pos_frames as f64 / self.sample_rate.max(1) as f64
    }

    fn decode_frames(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        loop {
            if !self.refill(7) {
                return Ok(false);
            }
            if self.buf[self.cursor] != 0x0B || self.buf[self.cursor + 1] != 0x77 {
                self.cursor += 1;
                continue;
            }
            let mut flags: c_int = 0;
            let mut sr: c_int = 0;
            let mut br: c_int = 0;
            let fsize = unsafe {
                (self.lib.syncinfo)(
                    self.buf[self.cursor..].as_mut_ptr(),
                    &mut flags,
                    &mut sr,
                    &mut br,
                )
            };
            if fsize < 7 || fsize > 3840 || sr <= 0 {
                self.cursor += 1;
                continue;
            }
            let fsize = fsize as usize;
            if !self.refill(fsize) {
                return Ok(false);
            }

            let mut out_flags = self.req_flags;
            let mut level: f32 = 1.0;
            let rc = unsafe {
                (self.lib.frame)(
                    self.state,
                    self.buf[self.cursor..].as_mut_ptr(),
                    &mut out_flags,
                    &mut level,
                    0.0,
                )
            };
            self.cursor += fsize;
            if rc != 0 {
                continue;
            }
            // Disable dynamic range compression so music plays with full dynamic range.
            unsafe {
                (self.lib.dynrng)(self.state, ptr::null(), ptr::null_mut());
            }

            let samples_ptr = unsafe { (self.lib.samples)(self.state) };
            out.reserve(1536 * self.out_channels);

            let has_lfe = (out_flags & A52_LFE) != 0;
            let ch_mode = out_flags & A52_CHANNEL_MASK;

            for _blk in 0..6 {
                let brc = unsafe { (self.lib.block)(self.state) };
                if brc != 0 || samples_ptr.is_null() {
                    out.resize(out.len() + 256 * self.out_channels, 0.0);
                    continue;
                }
                let s = unsafe { std::slice::from_raw_parts(samples_ptr, 6 * 256) };
                if self.out_channels == 6 {
                    if ch_mode == A52_3F2R && has_lfe {
                        // liba52 channel order for A52_3F2R | A52_LFE:
                        // [0]=LFE, [1]=FL, [2]=FC, [3]=FR, [4]=BL, [5]=BR
                        // Output order matching FFmpeg/PulseAudio 5.1:
                        // [FL, FR, FC, LFE, BL, BR]
                        for i in 0..256 {
                            out.push(s[256 + i]);  // FL
                            out.push(s[768 + i]);  // FR
                            out.push(s[512 + i]);  // FC
                            out.push(s[i]);        // LFE
                            out.push(s[1024 + i]); // BL
                            out.push(s[1280 + i]); // BR
                        }
                    } else {
                        // Fallback mapping if a frame inside a 5.1 stream lacks LFE or surrounds
                        let base = if has_lfe { 256 } else { 0 };
                        for i in 0..256 {
                            let lfe = if has_lfe { s[i] } else { 0.0 };
                            let fl = s[base + i];
                            let fr = s[base + 256 + i];
                            out.push(fl);
                            out.push(fr);
                            out.push(0.0);
                            out.push(lfe);
                            out.push(0.0);
                            out.push(0.0);
                        }
                    }
                } else {
                    let base = if has_lfe { 256 } else { 0 };
                    for i in 0..256 {
                        out.push(s[base + i]);
                        out.push(s[base + 256 + i]);
                    }
                }
            }
            self.pos_frames += 1536;
            return Ok(true);
        }
    }

    fn decode_stereo(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        if self.out_channels == 2 {
            return self.decode_frames(out);
        }
        let mut scratch = std::mem::take(&mut self.scratch_6ch);
        scratch.clear();
        let got = self.decode_frames(&mut scratch);
        if matches!(got, Ok(true)) {
            out.reserve(scratch.len() / 6 * 2);
            for f in scratch.chunks_exact(6) {
                // ITU-R BS.775 5.1 -> stereo downmix
                out.push(f[0] + 0.7071 * f[2] + 0.7071 * f[4]);
                out.push(f[1] + 0.7071 * f[2] + 0.7071 * f[5]);
            }
        }
        self.scratch_6ch = scratch;
        got
    }

    fn seek(&mut self, target_sec: f64) -> Result<(), String> {
        let t = target_sec.clamp(0.0, self.duration.max(target_sec));
        let frame_idx = ((t * self.sample_rate as f64) / 1536.0).floor() as u64;
        let byte_off = (self.first_sync + frame_idx * self.frame_bytes as u64).min(self.file_len);
        self.file.seek(SeekFrom::Start(byte_off)).map_err(|e| e.to_string())?;
        self.cursor = 0;
        self.valid = 0;
        self.pos_frames = frame_idx * 1536;
        // Re-init liba52 IMDCT overlap state so no pre-seek audio bleeds through.
        let fresh = unsafe { (self.lib.init)(0) };
        if !fresh.is_null() {
            unsafe {
                (self.lib.free)(self.state);
            }
            self.state = fresh;
        }
        Ok(())
    }
}

// ============================================================================
// Real-time Zero-Allocation Pure-Rust DSP Engine
// ============================================================================

/// Direct Form II Transposed biquad filter (numerically stable down to 20 Hz at 48 kHz).
#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    fn bypass() -> Self {
        Self { b0: 1.0, ..Self::default() }
    }

    fn set_peaking(&mut self, freq: f64, sr: f64, bw_oct: f64, gain_db: f64) {
        if gain_db.abs() < 0.05 {
            self.b0 = 1.0;
            self.b1 = 0.0;
            self.b2 = 0.0;
            self.a1 = 0.0;
            self.a2 = 0.0;
            return;
        }
        let a = 10.0f64.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * (freq / sr).clamp(0.0001, 0.49);
        let (sin_w, cos_w) = w0.sin_cos();
        let alpha = sin_w * (std::f64::consts::LN_2 * 0.5 * bw_oct * w0 / sin_w.max(1e-6)).sinh();
        let a0 = 1.0 + alpha / a;
        self.b0 = (1.0 + alpha * a) / a0;
        self.b1 = (-2.0 * cos_w) / a0;
        self.b2 = (1.0 - alpha * a) / a0;
        self.a1 = (-2.0 * cos_w) / a0;
        self.a2 = (1.0 - alpha / a) / a0;
    }

    fn set_lowpass(&mut self, freq: f64, sr: f64, q: f64) {
        let w0 = 2.0 * std::f64::consts::PI * (freq / sr).clamp(0.0001, 0.49);
        let (sin_w, cos_w) = w0.sin_cos();
        let alpha = sin_w / (2.0 * q);
        let a0 = 1.0 + alpha;
        self.b0 = ((1.0 - cos_w) * 0.5) / a0;
        self.b1 = (1.0 - cos_w) / a0;
        self.b2 = self.b0;
        self.a1 = (-2.0 * cos_w) / a0;
        self.a2 = (1.0 - alpha) / a0;
    }

    fn set_highpass(&mut self, freq: f64, sr: f64, q: f64) {
        let w0 = 2.0 * std::f64::consts::PI * (freq / sr).clamp(0.0001, 0.49);
        let (sin_w, cos_w) = w0.sin_cos();
        let alpha = sin_w / (2.0 * q);
        let a0 = 1.0 + alpha;
        self.b0 = ((1.0 + cos_w) * 0.5) / a0;
        self.b1 = -(1.0 + cos_w) / a0;
        self.b2 = self.b0;
        self.a1 = (-2.0 * cos_w) / a0;
        self.a2 = (1.0 - alpha) / a0;
    }

    fn set_low_shelf(&mut self, freq: f64, sr: f64, gain_db: f64, slope: f64) {
        let a = 10.0f64.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * (freq / sr).clamp(0.0001, 0.49);
        let (sin_w, cos_w) = w0.sin_cos();
        let alpha = sin_w * 0.5 * ((a + 1.0 / a) * (1.0 / slope - 1.0) + 2.0).max(0.01).sqrt();
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
        let a0 = (a + 1.0) + (a - 1.0) * cos_w + two_sqrt_a_alpha;
        self.b0 = (a * ((a + 1.0) - (a - 1.0) * cos_w + two_sqrt_a_alpha)) / a0;
        self.b1 = (2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w)) / a0;
        self.b2 = (a * ((a + 1.0) - (a - 1.0) * cos_w - two_sqrt_a_alpha)) / a0;
        self.a1 = (-2.0 * ((a - 1.0) + (a + 1.0) * cos_w)) / a0;
        self.a2 = ((a + 1.0) + (a - 1.0) * cos_w - two_sqrt_a_alpha) / a0;
    }

    #[inline(always)]
    fn process(&mut self, x: f32) -> f32 {
        let xd = x as f64;
        let y = self.b0 * xd + self.z1;
        self.z1 = self.b1 * xd - self.a1 * y + self.z2;
        self.z2 = self.b2 * xd - self.a2 * y;
        y as f32
    }

    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

#[derive(Clone, Copy)]
struct MultiBiquad {
    ch: [Biquad; 6],
    active: bool,
}

impl Default for MultiBiquad {
    fn default() -> Self {
        Self { ch: [Biquad::bypass(); 6], active: false }
    }
}

impl MultiBiquad {
    fn set_peaking(&mut self, freq: f64, sr: f64, bw_oct: f64, gain_db: f64) {
        let mut b = Biquad::bypass();
        b.set_peaking(freq, sr, bw_oct, gain_db);
        for c in &mut self.ch {
            c.b0 = b.b0;
            c.b1 = b.b1;
            c.b2 = b.b2;
            c.a1 = b.a1;
            c.a2 = b.a2;
        }
    }

    fn set_lowpass(&mut self, freq: f64, sr: f64, q: f64) {
        let mut b = Biquad::bypass();
        b.set_lowpass(freq, sr, q);
        for c in &mut self.ch {
            c.b0 = b.b0;
            c.b1 = b.b1;
            c.b2 = b.b2;
            c.a1 = b.a1;
            c.a2 = b.a2;
        }
    }

    fn set_highpass(&mut self, freq: f64, sr: f64, q: f64) {
        let mut b = Biquad::bypass();
        b.set_highpass(freq, sr, q);
        for c in &mut self.ch {
            c.b0 = b.b0;
            c.b1 = b.b1;
            c.b2 = b.b2;
            c.a1 = b.a1;
            c.a2 = b.a2;
        }
    }

    fn set_low_shelf(&mut self, freq: f64, sr: f64, gain_db: f64, slope: f64) {
        let mut b = Biquad::bypass();
        b.set_low_shelf(freq, sr, gain_db, slope);
        for c in &mut self.ch {
            c.b0 = b.b0;
            c.b1 = b.b1;
            c.b2 = b.b2;
            c.a1 = b.a1;
            c.a2 = b.a2;
        }
    }

    #[inline(always)]
    fn process_stereo(&mut self, l: f32, r: f32) -> (f32, f32) {
        if !self.active {
            return (l, r);
        }
        (self.ch[0].process(l), self.ch[1].process(r))
    }

    #[inline(always)]
    fn process_6ch(&mut self, s: &mut [f32; 6]) {
        if !self.active {
            return;
        }
        for i in 0..6 {
            s[i] = self.ch[i].process(s[i]);
        }
    }

    fn reset(&mut self) {
        for c in &mut self.ch {
            c.reset();
        }
    }
}

/// Multi-tap feed-forward echo delay line matching FFmpeg's `aecho` presets.
struct EchoLine {
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write_pos: usize,
    in_gain: f32,
    out_gain: f32,
    taps: [(usize, f32); 3],
    tap_count: usize,
}

impl EchoLine {
    fn new(in_gain: f32, out_gain: f32, taps_ms: &[(usize, f32)]) -> Self {
        let mut taps = [(0usize, 0.0f32); 3];
        let mut max_delay = 1usize;
        let tap_count = taps_ms.len().min(3);
        for i in 0..tap_count {
            let d = (taps_ms[i].0 * OUT_RATE as usize) / 1000;
            taps[i] = (d.max(1), taps_ms[i].1);
            max_delay = max_delay.max(d + 2);
        }
        Self {
            buf_l: vec![0.0; max_delay],
            buf_r: vec![0.0; max_delay],
            write_pos: 0,
            in_gain,
            out_gain,
            taps,
            tap_count,
        }
    }

    #[inline(always)]
    fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let len = self.buf_l.len();
        self.buf_l[self.write_pos] = l;
        self.buf_r[self.write_pos] = r;
        let mut wl = l * self.in_gain;
        let mut wr = r * self.in_gain;
        for i in 0..self.tap_count {
            let (d, g) = self.taps[i];
            let idx = (self.write_pos + len - d) % len;
            wl += self.buf_l[idx] * g;
            wr += self.buf_r[idx] * g;
        }
        self.write_pos += 1;
        if self.write_pos == len {
            self.write_pos = 0;
        }
        (wl * self.out_gain, wr * self.out_gain)
    }

    fn reset(&mut self) {
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
        self.write_pos = 0;
    }
}

/// Smooth soft-knee compressor matching `acompressor`.
struct Compressor {
    threshold_db: f32,
    ratio: f32,
    env: f32,
    attack_k: f32,
    release_k: f32,
}

impl Compressor {
    fn new(threshold_db: f32, ratio: f32) -> Self {
        Self {
            threshold_db,
            ratio,
            env: 1e-5,
            attack_k: 1.0 - (-1.0 / (0.012 * OUT_RATE as f32)).exp(),
            release_k: 1.0 - (-1.0 / (0.18 * OUT_RATE as f32)).exp(),
        }
    }

    #[inline(always)]
    fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let peak = l.abs().max(r.abs());
        let k = if peak > self.env { self.attack_k } else { self.release_k };
        self.env += (peak - self.env) * k;
        let db = 20.0 * self.env.max(1e-6).log10();
        if db > self.threshold_db {
            let over = db - self.threshold_db;
            let reduction = over * (1.0 - 1.0 / self.ratio);
            let gain = 10.0f32.powf(-reduction / 20.0);
            (l * gain, r * gain)
        } else {
            (l, r)
        }
    }

    fn reset(&mut self) {
        self.env = 1e-5;
    }
}

/// Smooth adaptive loudness normalizer matching `dynaudnorm`.
struct LoudnessNorm {
    rms_sq: f32,
    gain: f32,
}

impl Default for LoudnessNorm {
    fn default() -> Self {
        Self { rms_sq: 0.04, gain: 1.0 }
    }
}

impl LoudnessNorm {
    #[inline(always)]
    fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let p = 0.5 * (l * l + r * r);
        self.rms_sq += (p - self.rms_sq) * 0.00025;
        let rms = self.rms_sq.sqrt().max(0.008);
        let desired = (0.20 / rms).clamp(0.4, 3.2);
        let k = if desired < self.gain { 0.002 } else { 0.0003 };
        self.gain += (desired - self.gain) * k;
        let ol = l * self.gain;
        let or = r * self.gain;
        let peak = ol.abs().max(or.abs());
        if peak > 0.92 {
            let lim = 0.92 / peak;
            self.gain *= lim;
            (ol * lim, or * lim)
        } else {
            (ol, or)
        }
    }

    fn reset(&mut self) {
        self.rms_sq = 0.04;
        self.gain = 1.0;
    }
}

/// 4-point Catmull-Rom cubic Hermite resampler (handles 2ch/6ch sample-rate conversion + varispeed,
/// with a zero-math memcpy fast path when `ratio == 1.0` for 48 kHz Opus and 48 kHz 5.1 AC-3!).
struct CubicResampler {
    buf: Vec<f32>, // interleaved [ch0, ch1, ...]
    pos: f64,      // fractional frame index inside `buf`
    channels: usize,
}

impl CubicResampler {
    fn new() -> Self {
        Self {
            buf: Vec::with_capacity(8192),
            pos: 0.0,
            channels: 2,
        }
    }

    fn reset(&mut self) {
        self.buf.clear();
        self.pos = 0.0;
    }

    fn set_channels(&mut self, ch: usize) {
        let ch = ch.max(1);
        if self.channels != ch {
            self.channels = ch;
            self.buf.clear();
            self.pos = 0.0;
        }
    }

    fn push_frames(&mut self, samples: &[f32]) {
        self.buf.extend_from_slice(samples);
    }

    #[cfg(test)]
    fn push_stereo(&mut self, samples: &[f32]) {
        self.set_channels(2);
        self.push_frames(samples);
    }

    fn available_frames(&self) -> usize {
        self.buf.len() / self.channels.max(1)
    }

    /// Produces up to `max_out_frames` frames into `out` at step `ratio = (src_sr/48000)*speed`.
    /// Returns `(frames_emitted, source_frames_consumed)`.
    fn process(&mut self, ratio: f64, max_out_frames: usize, out: &mut Vec<f32>) -> (usize, f64) {
        let ch = self.channels;
        let avail = self.available_frames();
        // Fast path: native 48 kHz @ 1.0x speed (all WebM Opus + all 5.1 AC-3) -> zero interpolation!
        if (ratio - 1.0).abs() < 1e-6 && (self.pos - self.pos.round()).abs() < 1e-6 {
            let start = self.pos.round() as usize;
            let n = max_out_frames.min(avail.saturating_sub(start));
            if n == 0 {
                return (0, 0.0);
            }
            out.extend_from_slice(&self.buf[start * ch..(start + n) * ch]);
            self.pos += n as f64;
            let drop_frames = (self.pos.floor() as usize).saturating_sub(1);
            if drop_frames > 0 {
                self.buf.drain(..drop_frames * ch);
                self.pos -= drop_frames as f64;
            }
            return (n, n as f64);
        }

        if avail < 4 {
            return (0, 0.0);
        }
        let start_pos = self.pos;
        let mut emitted = 0usize;
        let limit = (avail - 2) as f64;
        out.reserve(max_out_frames * ch);
        while emitted < max_out_frames && self.pos < limit {
            let idx = self.pos.floor() as usize;
            let t = (self.pos - idx as f64) as f32;
            let i0 = idx.saturating_sub(1) * ch;
            let i1 = idx * ch;
            let i2 = (idx + 1).min(avail - 1) * ch;
            let i3 = (idx + 2).min(avail - 1) * ch;

            for c in 0..ch {
                out.push(hermite(
                    self.buf[i0 + c],
                    self.buf[i1 + c],
                    self.buf[i2 + c],
                    self.buf[i3 + c],
                    t,
                ));
            }
            self.pos += ratio;
            emitted += 1;
        }
        let consumed = self.pos - start_pos;
        // Drop fully consumed prefix while keeping 1 lookbehind frame for Catmull-Rom
        let drop_frames = (self.pos.floor() as usize).saturating_sub(1);
        if drop_frames > 0 {
            self.buf.drain(..drop_frames * ch);
            self.pos -= drop_frames as f64;
        }
        (emitted, consumed)
    }
}

#[inline(always)]
fn hermite(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
    let c0 = y1;
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * t + c2) * t + c1) * t + c0
}

struct DspChain {
    eq: Equalizer,
    eq_preamp: f32,
    eq_bands: [MultiBiquad; EQ_BANDS],
    dsp: AudioDsp,
    tone_f1: MultiBiquad,
    tone_f2: MultiBiquad,
    tone_gain: f32,
    tone_comp: Option<Compressor>,
    tone_echo: Option<EchoLine>,
    reverb_echo: Option<EchoLine>,
    pan_phase: f64,
    norm: LoudnessNorm,
    // Censor
    censored: Vec<(f64, f64)>,
    censor_style: CensorStyle,
    censor_lp1: MultiBiquad,
    censor_lp2: MultiBiquad,
    censor_side_eq: Biquad,
    // Volume
    vol_gain: f32,
}

impl DspChain {
    fn new() -> Self {
        let mut me = Self {
            eq: Equalizer::default(),
            eq_preamp: 1.0,
            eq_bands: [MultiBiquad::default(); EQ_BANDS],
            dsp: AudioDsp::default(),
            tone_f1: MultiBiquad::default(),
            tone_f2: MultiBiquad::default(),
            tone_gain: 1.0,
            tone_comp: None,
            tone_echo: None,
            reverb_echo: None,
            pan_phase: 0.0,
            norm: LoudnessNorm::default(),
            censored: Vec::new(),
            censor_style: CensorStyle::default(),
            censor_lp1: MultiBiquad::default(),
            censor_lp2: MultiBiquad::default(),
            censor_side_eq: Biquad::bypass(),
            vol_gain: vol_to_gain(65),
        };
        let q = std::f64::consts::FRAC_1_SQRT_2;
        me.censor_lp1.set_lowpass(550.0, OUT_RATE_F64, q);
        me.censor_lp1.active = true;
        me.censor_lp2.set_lowpass(550.0, OUT_RATE_F64, q);
        me.censor_lp2.active = true;
        me.censor_side_eq.set_peaking(1300.0, OUT_RATE_F64, 2.6, -12.0);
        me
    }

    fn set_volume(&mut self, vol: i32) {
        self.vol_gain = vol_to_gain(vol);
    }

    fn set_eq(&mut self, eq: Equalizer) {
        self.eq = eq;
        if !eq.is_active() {
            self.eq_preamp = 1.0;
            for b in &mut self.eq_bands {
                b.active = false;
            }
            return;
        }
        let max_boost = eq.gains.iter().copied().fold(0.0f64, f64::max);
        self.eq_preamp = if max_boost > 0.5 {
            let db = -(max_boost * 0.65).min(9.0);
            10.0f64.powf(db / 20.0) as f32
        } else {
            1.0
        };
        for i in 0..EQ_BANDS {
            let g = eq.gains[i];
            let active = g.abs() >= 0.05;
            self.eq_bands[i].active = active;
            if active {
                self.eq_bands[i].set_peaking(EQ_FREQS[i] as f64, OUT_RATE_F64, 1.0, g);
            }
        }
    }

    fn set_dsp(&mut self, dsp: AudioDsp) {
        let tone_changed = dsp.tone != self.dsp.tone;
        let rev_changed = dsp.reverb != self.dsp.reverb;
        self.dsp = dsp;

        if tone_changed {
            let q = std::f64::consts::FRAC_1_SQRT_2;
            self.tone_f1 = MultiBiquad::default();
            self.tone_f2 = MultiBiquad::default();
            self.tone_gain = 1.0;
            self.tone_comp = None;
            self.tone_echo = None;
            match dsp.tone {
                ToneFilter::Clean => {}
                ToneFilter::LoFi => {
                    self.tone_f1.set_highpass(140.0, OUT_RATE_F64, q);
                    self.tone_f1.active = true;
                    self.tone_f2.set_lowpass(3600.0, OUT_RATE_F64, q);
                    self.tone_f2.active = true;
                    self.tone_comp = Some(Compressor::new(-18.0, 2.8));
                }
                ToneFilter::Underwater => {
                    self.tone_f1.set_lowpass(480.0, OUT_RATE_F64, q);
                    self.tone_f1.active = true;
                    self.tone_echo = Some(EchoLine::new(0.85, 0.85, &[(55, 0.32)]));
                }
                ToneFilter::ClubBass => {
                    self.tone_gain = 10.0f32.powf(-3.5 / 20.0);
                    self.tone_f1.set_low_shelf(72.0, OUT_RATE_F64, 6.5, 0.65);
                    self.tone_f1.active = true;
                    self.tone_comp = Some(Compressor::new(-16.0, 2.5));
                }
                ToneFilter::Radio => {
                    self.tone_f1.set_highpass(420.0, OUT_RATE_F64, q);
                    self.tone_f1.active = true;
                    self.tone_f2.set_lowpass(2400.0, OUT_RATE_F64, q);
                    self.tone_f2.active = true;
                    self.tone_comp = Some(Compressor::new(-20.0, 4.0));
                }
            }
        }
        if rev_changed {
            self.reverb_echo = match dsp.reverb {
                ReverbMode::Off => None,
                ReverbMode::Room => Some(EchoLine::new(0.85, 0.86, &[(45, 0.30), (75, 0.20)])),
                ReverbMode::Hall => {
                    Some(EchoLine::new(0.82, 0.88, &[(85, 0.40), (145, 0.28), (210, 0.18)]))
                }
                ReverbMode::Cathedral => {
                    Some(EchoLine::new(0.80, 0.90, &[(120, 0.46), (220, 0.34), (360, 0.24)]))
                }
            };
        }
    }

    fn set_censored(&mut self, ranges: Vec<(f64, f64)>, style: CensorStyle) {
        self.censored = ranges;
        self.censor_style = style;
    }

    fn reset_state(&mut self) {
        for b in &mut self.eq_bands {
            b.reset();
        }
        self.tone_f1.reset();
        self.tone_f2.reset();
        if let Some(c) = &mut self.tone_comp {
            c.reset();
        }
        if let Some(e) = &mut self.tone_echo {
            e.reset();
        }
        if let Some(e) = &mut self.reverb_echo {
            e.reset();
        }
        self.norm.reset();
        self.censor_lp1.reset();
        self.censor_lp2.reset();
        self.censor_side_eq.reset();
    }

    #[inline]
    fn censor_amount(&self, t: f64) -> f32 {
        if self.censored.is_empty() {
            return 0.0;
        }
        const FADE_IN: f64 = 0.10;
        const FADE_OUT: f64 = 0.12;
        let idx = self.censored.partition_point(|&(_, end)| end + FADE_OUT < t);
        let mut amt = 0.0f64;
        for &(a, b) in self.censored.get(idx..).unwrap_or(&[]) {
            if a - FADE_IN > t {
                break;
            }
            let r = ((t - (a - FADE_IN)) / FADE_IN).min(((b + FADE_OUT) - t) / FADE_OUT).clamp(0.0, 1.0);
            if r > amt {
                amt = r;
            }
        }
        amt as f32
    }

    #[cfg(test)]
    fn process_block(&mut self, stereo: &mut [f32], block_start_sec: f64, speed: f64) {
        self.process_block_ch(stereo, 2, block_start_sec, speed);
    }

    fn process_block_ch(&mut self, buf: &mut [f32], ch: usize, block_start_sec: f64, speed: f64) {
        let eq_on = self.eq.is_active();
        let dsp_on = self.dsp.is_active();
        let censor_on = !self.censored.is_empty();
        let dt = speed / OUT_RATE_F64;
        let vol = self.vol_gain;

        // Fast path: no EQ, no DSP, no Censor -> pure volume + soft clip for BOTH 2ch & 6ch!
        if !eq_on && !dsp_on && !censor_on {
            for s in buf.iter_mut() {
                *s = soft_clip(*s * vol);
            }
            return;
        }

        if ch == 6 {
            self.process_block_6ch(buf, block_start_sec, dt, eq_on, dsp_on, censor_on, vol);
            return;
        }

        let frames = buf.len() / 2;
        for f in 0..frames {
            let mut l = buf[f * 2];
            let mut r = buf[f * 2 + 1];

            // 1. Timed censor filter
            if censor_on {
                let t = block_start_sec + f as f64 * dt;
                let amt = self.censor_amount(t);
                if amt > 1e-4 {
                    let (wl, wr) = match self.censor_style {
                        CensorStyle::VocalDip => {
                            let mid = 0.5 * (l + r);
                            let side = 0.5 * (l - r);
                            let mid_f = self.censor_lp2.ch[0].process(self.censor_lp1.ch[0].process(mid));
                            let side_f = self.censor_side_eq.process(side);
                            (mid_f + side_f, mid_f - side_f)
                        }
                        CensorStyle::Underwater => (
                            self.censor_lp2.ch[0].process(self.censor_lp1.ch[0].process(l)),
                            self.censor_lp2.ch[1].process(self.censor_lp1.ch[1].process(r)),
                        ),
                    };
                    l = l * (1.0 - amt) + wl * amt;
                    r = r * (1.0 - amt) + wr * amt;
                }
            }

            // 2. 10-band graphic EQ
            if eq_on {
                l *= self.eq_preamp;
                r *= self.eq_preamp;
                for band in &mut self.eq_bands {
                    if band.active {
                        (l, r) = band.process_stereo(l, r);
                    }
                }
            }

            // 3. DSP effects rack (matches AudioDsp::filter_graph_for_channels order)
            if dsp_on {
                if self.dsp.vocal_cut {
                    let mid = 0.5 * (l + r) * 0.05;
                    let side = 0.5 * (l - r);
                    l = mid + side;
                    r = mid - side;
                }
                if self.dsp.tone != ToneFilter::Clean {
                    l *= self.tone_gain;
                    r *= self.tone_gain;
                    (l, r) = self.tone_f1.process_stereo(l, r);
                    (l, r) = self.tone_f2.process_stereo(l, r);
                    if let Some(c) = &mut self.tone_comp {
                        (l, r) = c.process(l, r);
                    }
                    if let Some(e) = &mut self.tone_echo {
                        (l, r) = e.process(l, r);
                    }
                }
                match self.dsp.stereo {
                    StereoMode::Normal => {}
                    StereoMode::Wide => {
                        let m = 0.5 * (l + r);
                        let s = 0.5 * (l - r) * 1.65;
                        l = m + s;
                        r = m - s;
                    }
                    StereoMode::Mono => {
                        let m = 0.5 * (l + r);
                        l = m;
                        r = m;
                    }
                }
                if let Some(rev) = &mut self.reverb_echo {
                    (l, r) = rev.process(l, r);
                }
                if self.dsp.spatial_8d {
                    // 0.14 Hz sine auto-pan (amount = 0.85)
                    let s = self.pan_phase.sin() as f32;
                    self.pan_phase += 2.0 * std::f64::consts::PI * 0.14 / OUT_RATE_F64;
                    if self.pan_phase > 2.0 * std::f64::consts::PI {
                        self.pan_phase -= 2.0 * std::f64::consts::PI;
                    }
                    let gl = (1.0 - 0.85 * (0.5 + 0.5 * s)).max(0.12);
                    let gr = (1.0 - 0.85 * (0.5 - 0.5 * s)).max(0.12);
                    l *= gl;
                    r *= gr;
                }
                if self.dsp.normalize {
                    (l, r) = self.norm.process(l, r);
                }
            }

            buf[f * 2] = soft_clip(l * vol);
            buf[f * 2 + 1] = soft_clip(r * vol);
        }
    }

    /// Full discrete 5.1 `[FL, FR, FC, LFE, BL, BR]` DSP processing chain.
    #[allow(clippy::too_many_arguments)]
    fn process_block_6ch(
        &mut self,
        buf: &mut [f32],
        block_start_sec: f64,
        dt: f64,
        eq_on: bool,
        dsp_on: bool,
        censor_on: bool,
        vol: f32,
    ) {
        let frames = buf.len() / 6;
        for f in 0..frames {
            let base = f * 6;
            let mut s = [
                buf[base],
                buf[base + 1],
                buf[base + 2],
                buf[base + 3],
                buf[base + 4],
                buf[base + 5],
            ];

            // 1. Timed censor filter (FC carries discrete vocals in 5.1!)
            if censor_on {
                let t = block_start_sec + f as f64 * dt;
                let amt = self.censor_amount(t);
                if amt > 1e-4 {
                    match self.censor_style {
                        CensorStyle::VocalDip => {
                            let fc_lp = self.censor_lp2.ch[2].process(self.censor_lp1.ch[2].process(s[2]));
                            let mid = 0.5 * (s[0] + s[1]);
                            let side = 0.5 * (s[0] - s[1]);
                            let mid_f = self.censor_lp2.ch[0].process(self.censor_lp1.ch[0].process(mid));
                            let side_f = self.censor_side_eq.process(side);
                            s[0] = s[0] * (1.0 - amt) + (mid_f + side_f) * amt;
                            s[1] = s[1] * (1.0 - amt) + (mid_f - side_f) * amt;
                            s[2] = s[2] * (1.0 - amt) + fc_lp * amt;
                        }
                        CensorStyle::Underwater => {
                            let mut w = s;
                            self.censor_lp1.process_6ch(&mut w);
                            self.censor_lp2.process_6ch(&mut w);
                            for c in 0..6 {
                                if c != 3 {
                                    s[c] = s[c] * (1.0 - amt) + w[c] * amt;
                                }
                            }
                        }
                    }
                }
            }

            // 2. 10-band graphic EQ across all 6 channels
            if eq_on {
                for x in &mut s {
                    *x *= self.eq_preamp;
                }
                for band in &mut self.eq_bands {
                    if band.active {
                        band.process_6ch(&mut s);
                    }
                }
            }

            // 3. DSP effects rack in discrete 5.1
            if dsp_on {
                if self.dsp.vocal_cut {
                    s[2] *= 0.05; // Center channel holds isolated lead vocals in 5.1!
                    let mid = 0.5 * (s[0] + s[1]) * 0.25;
                    let side = 0.5 * (s[0] - s[1]);
                    s[0] = mid + side;
                    s[1] = mid - side;
                }
                if self.dsp.tone != ToneFilter::Clean {
                    for x in &mut s {
                        *x *= self.tone_gain;
                    }
                    self.tone_f1.process_6ch(&mut s);
                    self.tone_f2.process_6ch(&mut s);
                    if let Some(c) = &mut self.tone_comp {
                        let (fl, fr) = c.process(s[0], s[1]);
                        let g = if s[0].abs().max(s[1].abs()) > 1e-5 {
                            (fl.abs().max(fr.abs()) / s[0].abs().max(s[1].abs())).clamp(0.1, 1.0)
                        } else {
                            1.0
                        };
                        s[0] = fl;
                        s[1] = fr;
                        s[2] *= g;
                        s[4] *= g;
                        s[5] *= g;
                    }
                    if let Some(e) = &mut self.tone_echo {
                        let (fl, fr) = e.process(s[0], s[1]);
                        s[0] = fl;
                        s[1] = fr;
                    }
                }
                match self.dsp.stereo {
                    StereoMode::Normal => {}
                    StereoMode::Wide => {
                        let m = 0.5 * (s[0] + s[1]);
                        let side = 0.5 * (s[0] - s[1]) * 1.45;
                        s[0] = m + side;
                        s[1] = m - side;
                        s[4] *= 1.25;
                        s[5] *= 1.25;
                    }
                    StereoMode::Mono => {
                        let m = 0.4 * (s[0] + s[1]) + 0.4 * s[2] + 0.1 * (s[4] + s[5]);
                        s[0] = m;
                        s[1] = m;
                        s[2] = m;
                        s[4] = m * 0.5;
                        s[5] = m * 0.5;
                    }
                }
                if let Some(rev) = &mut self.reverb_echo {
                    let (rl, rr) = rev.process(s[0] + 0.5 * s[2], s[1] + 0.5 * s[2]);
                    s[0] = 0.7 * s[0] + 0.3 * rl;
                    s[1] = 0.7 * s[1] + 0.3 * rr;
                    // Feed diffused reverb energy into rear surrounds for lush 5.1 hall ambience!
                    s[4] = 0.75 * s[4] + 0.35 * rl;
                    s[5] = 0.75 * s[5] + 0.35 * rr;
                }
                if self.dsp.spatial_8d {
                    // 360-degree 5.1 surround orbit across FL -> FR -> BR -> BL!
                    let (sin_p, cos_p) = self.pan_phase.sin_cos();
                    self.pan_phase += 2.0 * std::f64::consts::PI * 0.14 / OUT_RATE_F64;
                    if self.pan_phase > 2.0 * std::f64::consts::PI {
                        self.pan_phase -= 2.0 * std::f64::consts::PI;
                    }
                    let sx = sin_p as f32;
                    let cy = cos_p as f32;
                    let g_l = (0.55 - 0.45 * sx).max(0.12);
                    let g_r = (0.55 + 0.45 * sx).max(0.12);
                    let g_f = (0.60 + 0.40 * cy).max(0.18);
                    let g_b = (0.60 - 0.40 * cy).max(0.18);
                    s[0] *= g_l * g_f;
                    s[1] *= g_r * g_f;
                    s[2] *= g_f;
                    s[4] *= g_l * g_b;
                    s[5] *= g_r * g_b;
                }
                if self.dsp.normalize {
                    let (fl, fr) = self.norm.process(s[0], s[1]);
                    let g = self.norm.gain;
                    s[0] = fl;
                    s[1] = fr;
                    s[2] *= g;
                    s[3] *= g;
                    s[4] *= g;
                    s[5] *= g;
                }
            }

            for c in 0..6 {
                buf[base + c] = soft_clip(s[c] * vol);
            }
        }
    }
}

#[inline(always)]
fn vol_to_gain(vol: i32) -> f32 {
    let v = vol.clamp(0, 100) as f32 / 100.0;
    // Cubic perceptual volume curve matching mpv/PulseAudio
    v * v * v
}

#[inline(always)]
fn soft_clip(x: f32) -> f32 {
    if x.abs() <= 0.96 {
        x
    } else {
        0.96 * x.signum() + 0.04 * ((x - 0.96 * x.signum()) * 25.0).tanh()
    }
}

// ============================================================================
// Live 24-Band FFT Tap (zero subprocesses, ~4 KB RAM, ~0.03% CPU)
// ============================================================================

const LIVE_FFT_SIZE: usize = 512;
const LIVE_FFT_RATE: f32 = 24_000.0; // 2:1 decimated from 48 kHz

struct LiveFft {
    ring: [f32; LIVE_FFT_SIZE],
    ring_pos: usize,
    decim_toggle: bool,
    hop_counter: usize,
    window: [f32; LIVE_FFT_SIZE],
    edges: [usize; SPECTRUM_BANDS + 1],
    re: [f32; LIVE_FFT_SIZE],
    im: [f32; LIVE_FFT_SIZE],
    band_ceil: [f32; SPECTRUM_BANDS],
    bass_ceil: f32,
}

impl LiveFft {
    fn new() -> Self {
        let mut window = [0.0f32; LIVE_FFT_SIZE];
        for (i, w) in window.iter_mut().enumerate() {
            *w = 0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / (LIVE_FFT_SIZE - 1) as f32).cos());
        }
        let f_min = 35.0f32;
        let f_max = 9800.0f32;
        let bin_hz = LIVE_FFT_RATE / LIVE_FFT_SIZE as f32;
        let mut edges = [0usize; SPECTRUM_BANDS + 1];
        for i in 0..=SPECTRUM_BANDS {
            let t = i as f32 / SPECTRUM_BANDS as f32;
            let hz = f_min * (f_max / f_min).powf(t);
            let mut bin = (hz / bin_hz).round() as usize;
            bin = bin.clamp(1, LIVE_FFT_SIZE / 2 - 1);
            if i > 0 && bin <= edges[i - 1] {
                bin = (edges[i - 1] + 1).min(LIVE_FFT_SIZE / 2 - 1);
            }
            edges[i] = bin;
        }
        Self {
            ring: [0.0; LIVE_FFT_SIZE],
            ring_pos: 0,
            decim_toggle: false,
            hop_counter: 0,
            window,
            edges,
            re: [0.0; LIVE_FFT_SIZE],
            im: [0.0; LIVE_FFT_SIZE],
            band_ceil: [0.45; SPECTRUM_BANDS],
            bass_ceil: 0.45,
        }
    }

    fn reset(&mut self) {
        self.ring.fill(0.0);
        self.ring_pos = 0;
        self.hop_counter = 0;
        self.band_ceil.fill(0.45);
        self.bass_ceil = 0.45;
    }

    /// Feeds post-DSP (pre-volume) 2ch or 6ch 48 kHz samples; returns a new 24-band snapshot every ~33ms.
    fn feed_ch(&mut self, samples: &[f32], ch: usize, inv_vol: f32) -> Option<([f32; SPECTRUM_BANDS], f32)> {
        let ch = ch.max(1);
        let frames = samples.len() / ch;
        for f in 0..frames {
            self.decim_toggle = !self.decim_toggle;
            if self.decim_toggle {
                let base = f * ch;
                let mono = if ch == 6 {
                    (0.35 * (samples[base] + samples[base + 1])
                        + 0.25 * samples[base + 2]
                        + 0.25 * samples[base + 3]
                        + 0.15 * (samples[base + 4] + samples[base + 5]))
                        * inv_vol
                } else if ch >= 2 {
                    0.5 * (samples[base] + samples[base + 1]) * inv_vol
                } else {
                    samples[base] * inv_vol
                };
                self.ring[self.ring_pos] = mono.clamp(-2.0, 2.0);
                self.ring_pos = (self.ring_pos + 1) & (LIVE_FFT_SIZE - 1);
                self.hop_counter += 1;
            }
        }
        // ~30 Hz update rate (768 decimated samples @ 24 kHz = 32ms)
        if self.hop_counter < 768 {
            return None;
        }
        self.hop_counter = 0;

        for i in 0..LIVE_FFT_SIZE {
            let idx = (self.ring_pos + i) & (LIVE_FFT_SIZE - 1);
            self.re[i] = self.ring[idx] * self.window[i];
            self.im[i] = 0.0;
        }
        fft_in_place(&mut self.re, &mut self.im);

        let mut bands = [0.0f32; SPECTRUM_BANDS];
        for b in 0..SPECTRUM_BANDS {
            let lo = self.edges[b];
            let hi = self.edges[b + 1].max(lo + 1).min(LIVE_FFT_SIZE / 2);
            let mut sum_sq = 0.0f32;
            for k in lo..hi {
                sum_sq += self.re[k] * self.re[k] + self.im[k] * self.im[k];
            }
            let rms = (sum_sq / (hi - lo) as f32).sqrt() / (LIVE_FFT_SIZE as f32 * 0.25);
            let tilt = 1.0 + (b as f32 / SPECTRUM_BANDS as f32).powf(1.2) * 2.4;
            let raw = (1.0 + rms * tilt * 14.0).ln();
            // Smooth adaptive AGC ceiling so quiet intros and loud drops both animate cleanly
            if raw > self.band_ceil[b] {
                self.band_ceil[b] = self.band_ceil[b] * 0.72 + raw * 0.28;
            } else {
                self.band_ceil[b] = (self.band_ceil[b] * 0.994).max(0.28);
            }
            bands[b] = (raw / (self.band_ceil[b] * 1.06)).clamp(0.0, 1.0).powf(0.88);
        }
        let raw_bass = (bands[0] + bands[1] + bands[2] + bands[3]) * 0.25;
        if raw_bass > self.bass_ceil {
            self.bass_ceil = self.bass_ceil * 0.75 + raw_bass * 0.25;
        } else {
            self.bass_ceil = (self.bass_ceil * 0.992).max(0.22);
        }
        let bass = (raw_bass / self.bass_ceil).clamp(0.0, 1.0).powf(1.1);
        Some((bands, bass))
    }
}

// ============================================================================
// NativeAudio Controller + Dedicated Playback Thread
// ============================================================================

enum AudioCmd {
    Load {
        decoder: Box<dyn AudioDecoder>,
        start_pos: f64,
        paused: bool,
    },
    SetPause(bool),
    TogglePause,
    SeekAbs(f64),
    SeekRel(f64),
    SeekPct(f64),
    SetVolume(i32),
    SetEq(Equalizer),
    SetDsp(AudioDsp),
    SetTune(Tune),
    SetCensored(Vec<(f64, f64)>, CensorStyle),
    Stop,
    Shutdown,
}

struct CmdQueue {
    cmds: Vec<AudioCmd>,
}

pub struct NativeAudio {
    queue: Arc<(Mutex<CmdQueue>, Condvar)>,
    pb_slot: Arc<Mutex<Option<(PlaybackState, Instant)>>>,
    live_fft: Arc<Mutex<Option<([f32; SPECTRUM_BANDS], f32)>>>,
    active_flag: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    tune_speed: f64,
    volume: i32,
}

impl NativeAudio {
    pub fn is_available() -> bool {
        pulse_lib().is_some()
    }

    pub fn new() -> Self {
        Self {
            queue: Arc::new((Mutex::new(CmdQueue { cmds: Vec::new() }), Condvar::new())),
            pb_slot: Arc::new(Mutex::new(None)),
            live_fft: Arc::new(Mutex::new(None)),
            active_flag: Arc::new(AtomicBool::new(false)),
            worker: None,
            tune_speed: 1.0,
            volume: 65,
        }
    }

    fn ensure_worker(&mut self) {
        if self.worker.is_some() {
            return;
        }
        let queue = Arc::clone(&self.queue);
        let pb_slot = Arc::clone(&self.pb_slot);
        let live_fft = Arc::clone(&self.live_fft);
        let active_flag = Arc::clone(&self.active_flag);
        self.worker = Some(
            thread::Builder::new()
                .name("pear-audio".into())
                .spawn(move || audio_thread_main(queue, pb_slot, live_fft, active_flag))
                .expect("spawn pear-audio"),
        );
    }

    fn push(&self, cmd: AudioCmd) {
        let (lock, cv) = &*self.queue;
        if let Ok(mut q) = lock.lock() {
            q.cmds.push(cmd);
            cv.notify_one();
        }
    }

    /// Tries to open `path` with the native decoder stack and start playback.
    /// Returns `Err` cleanly if format or PipeWire is unsupported (caller falls back to `mpv`).
    pub fn play_file(
        &mut self,
        path: &Path,
        start_pos: f64,
        paused: bool,
        volume: i32,
        eq: Equalizer,
        dsp: AudioDsp,
        tune: Tune,
        censored: Vec<(f64, f64)>,
        style: CensorStyle,
    ) -> Result<(), String> {
        if !Self::is_available() {
            return Err("libpulse-simple unavailable".into());
        }
        // Only handle linked varispeed or 1.0x pitch in-process; unlinked pitch-shift falls back to mpv.
        if !tune.linked && ((tune.speed - 1.0).abs() > 1e-4 || tune.semitones.abs() > 1e-4) {
            return Err("unlinked pitch-shift uses mpv".into());
        }
        let mut decoder = open_decoder(path)?;
        if start_pos > 0.05 {
            let _ = decoder.seek(start_pos);
        }
        let dur = decoder.duration_sec();
        let pos = decoder.position_sec();

        self.ensure_worker();
        self.volume = volume;
        self.tune_speed = tune.speed;
        self.active_flag.store(true, Ordering::Release);
        if let Ok(mut g) = self.pb_slot.lock() {
            *g = Some((
                PlaybackState {
                    active: true,
                    paused,
                    pos,
                    dur,
                    idle: false,
                },
                Instant::now(),
            ));
        }

        let (lock, cv) = &*self.queue;
        if let Ok(mut q) = lock.lock() {
            q.cmds.push(AudioCmd::SetVolume(volume));
            q.cmds.push(AudioCmd::SetEq(eq));
            q.cmds.push(AudioCmd::SetDsp(dsp));
            q.cmds.push(AudioCmd::SetTune(tune));
            q.cmds.push(AudioCmd::SetCensored(censored, style));
            q.cmds.push(AudioCmd::Load { decoder, start_pos, paused });
            cv.notify_one();
        }
        Ok(())
    }

    pub fn set_volume(&mut self, vol: i32) {
        self.volume = vol;
        if self.worker.is_some() {
            self.push(AudioCmd::SetVolume(vol));
        }
    }

    pub fn set_eq(&self, eq: Equalizer) {
        if self.worker.is_some() {
            self.push(AudioCmd::SetEq(eq));
        }
    }

    pub fn set_dsp(&self, dsp: AudioDsp) {
        if self.worker.is_some() {
            self.push(AudioCmd::SetDsp(dsp));
        }
    }

    pub fn set_tune(&mut self, tune: Tune) {
        self.tune_speed = tune.speed;
        if self.worker.is_some() {
            self.push(AudioCmd::SetTune(tune));
        }
    }

    pub fn set_censored(&self, ranges: Vec<(f64, f64)>, style: CensorStyle) {
        if self.worker.is_some() {
            self.push(AudioCmd::SetCensored(ranges, style));
        }
    }

    pub fn toggle_pause(&self) {
        if self.worker.is_some() {
            self.push(AudioCmd::TogglePause);
        }
    }

    pub fn set_pause(&self, paused: bool) {
        if self.worker.is_some() {
            self.push(AudioCmd::SetPause(paused));
        }
    }

    pub fn seek_abs(&self, target_sec: f64) {
        if self.worker.is_some() {
            self.push(AudioCmd::SeekAbs(target_sec));
        }
    }

    pub fn seek_rel(&self, delta_sec: f64) {
        if self.worker.is_some() {
            self.push(AudioCmd::SeekRel(delta_sec));
        }
    }

    pub fn seek_percent(&self, pct: f64) {
        if self.worker.is_some() {
            self.push(AudioCmd::SeekPct(pct));
        }
    }

    pub fn stop(&mut self) {
        self.active_flag.store(false, Ordering::Release);
        if self.worker.is_some() {
            self.push(AudioCmd::Stop);
        }
        if let Ok(mut g) = self.pb_slot.lock() {
            *g = None;
        }
        if let Ok(mut f) = self.live_fft.lock() {
            *f = None;
        }
    }

    pub fn is_active(&self) -> bool {
        self.active_flag.load(Ordering::Acquire)
    }

    pub fn poll_state(&self) -> PlaybackState {
        if let Ok(guard) = self.pb_slot.lock() {
            if let Some((ref pb, ts)) = *guard {
                let mut out = pb.clone();
                if out.active && !out.paused {
                    out.pos += ts.elapsed().as_secs_f64() * self.tune_speed;
                    if out.dur > 0.0 {
                        out.pos = out.pos.min(out.dur);
                    }
                }
                return out;
            }
        }
        PlaybackState::default()
    }

    pub fn live_spectrum(&self) -> Option<([f32; SPECTRUM_BANDS], f32)> {
        self.live_fft.lock().ok().and_then(|g| *g)
    }
}

impl Drop for NativeAudio {
    fn drop(&mut self) {
        if let Some(handle) = self.worker.take() {
            self.push(AudioCmd::Shutdown);
            let _ = handle.join();
        }
    }
}

fn audio_thread_main(
    queue: Arc<(Mutex<CmdQueue>, Condvar)>,
    pb_slot: Arc<Mutex<Option<(PlaybackState, Instant)>>>,
    live_fft_slot: Arc<Mutex<Option<([f32; SPECTRUM_BANDS], f32)>>>,
    active_flag: Arc<AtomicBool>,
) {
    let mut pulse: Option<PulseOut> = None;
    let mut decoder: Option<Box<dyn AudioDecoder>> = None;
    let mut paused = false;
    let mut paused_since: Option<Instant> = None;
    let mut speed = 1.0f64;
    let mut vol_gain = vol_to_gain(65);
    let mut dur_sec = 0.0f64;
    let mut written_pos_sec = 0.0f64;

    let mut resampler = CubicResampler::new();
    let mut dsp = DspChain::new();
    let mut fft = LiveFft::new();
    let mut decode_buf: Vec<f32> = Vec::with_capacity(8192);
    let mut out_buf: Vec<f32> = Vec::with_capacity(BLOCK_FRAMES * 2);
    let mut pending_cmds: Vec<AudioCmd> = Vec::new();

    let publish = |pb_slot: &Mutex<Option<(PlaybackState, Instant)>>,
                   active: bool,
                   paused: bool,
                   pos: f64,
                   dur: f64,
                   idle: bool| {
        if let Ok(mut g) = pb_slot.lock() {
            *g = Some((
                PlaybackState { active, paused, pos: pos.max(0.0), dur: dur.max(0.0), idle },
                Instant::now(),
            ));
        }
    };

    loop {
        // 1. Drain commands (blocking when idle or paused so CPU = 0.00%!)
        {
            let (lock, cv) = &*queue;
            let Ok(mut q) = lock.lock() else { break };
            if q.cmds.is_empty() && (decoder.is_none() || paused) {
                if let (Some(_), Some(since)) = (&pulse, paused_since) {
                    let rem = PAUSE_STREAM_RELEASE.saturating_sub(since.elapsed());
                    if rem.is_zero() {
                        drop(q);
                        pulse = None; // Release PipeWire stream after 3s paused!
                        continue;
                    }
                    let Ok((g, _)) = cv.wait_timeout(q, rem) else { break };
                    q = g;
                } else {
                    if decoder.is_none() {
                        drop(q);
                        pulse = None;
                        let Ok(g) = lock.lock() else { break };
                        q = g;
                        if q.cmds.is_empty() {
                            let Ok(g2) = cv.wait(q) else { break };
                            q = g2;
                        }
                    } else {
                        let Ok(g) = cv.wait(q) else { break };
                        q = g;
                    }
                }
            }
            pending_cmds.extend(q.cmds.drain(..));
        }

        // 2. Process queued commands
        let mut shutdown = false;
        for cmd in pending_cmds.drain(..) {
            match cmd {
                AudioCmd::Shutdown => {
                    shutdown = true;
                    break;
                }
                AudioCmd::Stop => {
                    if let Some(p) = &mut pulse {
                        p.flush();
                    }
                    pulse = None;
                    decoder = None;
                    paused = false;
                    paused_since = None;
                    resampler.reset();
                    dsp.reset_state();
                    fft.reset();
                    if let Ok(mut f) = live_fft_slot.lock() {
                        *f = None;
                    }
                    publish(&pb_slot, false, false, 0.0, 0.0, true);
                }
                AudioCmd::Load { decoder: dec, start_pos, paused: start_paused } => {
                    let dec_ch = dec.channels();
                    if let Some(p) = &mut pulse {
                        p.flush();
                        if p.channels as usize != dec_ch {
                            pulse = None; // Reopen PipeWire stream with new channel count (2ch <-> 5.1!)
                        }
                    }
                    resampler.reset();
                    resampler.set_channels(dec_ch);
                    dsp.reset_state();
                    fft.reset();
                    dur_sec = dec.duration_sec();
                    written_pos_sec = if start_pos > 0.05 { dec.position_sec() } else { 0.0 };
                    decoder = Some(dec);
                    paused = start_paused;
                    paused_since = if paused { Some(Instant::now()) } else { None };
                    publish(&pb_slot, true, paused, written_pos_sec, dur_sec, false);
                }
                AudioCmd::SetPause(p) => {
                    if paused != p {
                        paused = p;
                        if paused {
                            if let Some(po) = &mut pulse {
                                let lat = po.latency_sec();
                                written_pos_sec = (written_pos_sec - lat * speed).max(0.0);
                                po.flush();
                            }
                            paused_since = Some(Instant::now());
                            if let Ok(mut f) = live_fft_slot.lock() {
                                *f = None;
                            }
                        } else {
                            paused_since = None;
                        }
                        if decoder.is_some() {
                            publish(&pb_slot, true, paused, written_pos_sec, dur_sec, false);
                        }
                    }
                }
                AudioCmd::TogglePause => {
                    paused = !paused;
                    if paused {
                        if let Some(po) = &mut pulse {
                            let lat = po.latency_sec();
                            written_pos_sec = (written_pos_sec - lat * speed).max(0.0);
                            po.flush();
                        }
                        paused_since = Some(Instant::now());
                        if let Ok(mut f) = live_fft_slot.lock() {
                            *f = None;
                        }
                    } else {
                        paused_since = None;
                    }
                    if decoder.is_some() {
                        publish(&pb_slot, true, paused, written_pos_sec, dur_sec, false);
                    }
                }
                AudioCmd::SeekAbs(t) => {
                    if let Some(dec) = &mut decoder {
                        let clamped = t.clamp(0.0, dur_sec.max(t));
                        if dec.seek(clamped).is_ok() {
                            resampler.reset();
                            dsp.reset_state();
                            fft.reset();
                            if let Some(po) = &mut pulse {
                                po.flush();
                            }
                            written_pos_sec = dec.position_sec();
                            publish(&pb_slot, true, paused, written_pos_sec, dur_sec, false);
                        }
                    }
                }
                AudioCmd::SeekRel(delta) => {
                    if let Some(dec) = &mut decoder {
                        let lat = if !paused {
                            pulse.as_ref().map(|p| p.latency_sec()).unwrap_or(0.0)
                        } else {
                            0.0
                        };
                        let cur = (written_pos_sec - lat * speed).max(0.0);
                        let target = (cur + delta).clamp(0.0, dur_sec.max(0.0));
                        if dec.seek(target).is_ok() {
                            resampler.reset();
                            dsp.reset_state();
                            fft.reset();
                            if let Some(po) = &mut pulse {
                                po.flush();
                            }
                            written_pos_sec = dec.position_sec();
                            publish(&pb_slot, true, paused, written_pos_sec, dur_sec, false);
                        }
                    }
                }
                AudioCmd::SeekPct(pct) => {
                    if let Some(dec) = &mut decoder {
                        let target = (pct.clamp(0.0, 100.0) / 100.0) * dur_sec;
                        if dec.seek(target).is_ok() {
                            resampler.reset();
                            dsp.reset_state();
                            fft.reset();
                            if let Some(po) = &mut pulse {
                                po.flush();
                            }
                            written_pos_sec = dec.position_sec();
                            publish(&pb_slot, true, paused, written_pos_sec, dur_sec, false);
                        }
                    }
                }
                AudioCmd::SetVolume(v) => {
                    vol_gain = vol_to_gain(v);
                    dsp.set_volume(v);
                }
                AudioCmd::SetEq(eq) => dsp.set_eq(eq),
                AudioCmd::SetDsp(d) => dsp.set_dsp(d),
                AudioCmd::SetTune(t) => speed = t.speed.clamp(0.25, 4.0),
                AudioCmd::SetCensored(ranges, style) => dsp.set_censored(ranges, style),
            }
        }
        if shutdown {
            break;
        }

        // 3. If playing, decode + resample + DSP + write one 10.67ms block
        if paused || decoder.is_none() {
            continue;
        }
        let dec_ch = decoder.as_ref().map(|d| d.channels()).unwrap_or(2);
        if pulse.as_ref().is_some_and(|p| p.channels as usize != dec_ch) {
            pulse = None;
        }
        if pulse.is_none() {
            match PulseOut::open(dec_ch as u8) {
                Ok(p) => pulse = Some(p),
                Err(_) => {
                    // Audio device unavailable; stop cleanly
                    decoder = None;
                    active_flag.store(false, Ordering::Release);
                    publish(&pb_slot, false, false, 0.0, 0.0, true);
                    continue;
                }
            }
        }

        let Some(dec) = decoder.as_mut() else { continue };
        let src_sr = dec.sample_rate().max(1) as f64;
        let ratio = (src_sr / OUT_RATE_F64) * speed;
        let need_src_frames = ((BLOCK_FRAMES as f64 * ratio).ceil() as usize) + 8;

        let mut eof = false;
        while resampler.available_frames() < need_src_frames {
            decode_buf.clear();
            match dec.decode_frames(&mut decode_buf) {
                Ok(true) => {
                    if !decode_buf.is_empty() {
                        resampler.push_frames(&decode_buf);
                    }
                }
                Ok(false) | Err(_) => {
                    eof = true;
                    break;
                }
            }
        }

        out_buf.clear();
        let (emitted, src_consumed) = resampler.process(ratio, BLOCK_FRAMES, &mut out_buf);
        if emitted == 0 && eof {
            // Drain final buffered audio so last 50ms of the song plays cleanly
            if let Some(po) = &mut pulse {
                po.drain();
            }
            pulse = None;
            decoder = None;
            if let Ok(mut f) = live_fft_slot.lock() {
                *f = None;
            }
            publish(&pb_slot, false, false, dur_sec, dur_sec, true);
            continue;
        }

        let block_start_sec = written_pos_sec;
        dsp.process_block_ch(&mut out_buf, dec_ch, block_start_sec, speed);

        // Tap live 24-band FFT (undo volume scaling so visualizer stays lively at low volume!)
        let inv_vol = if vol_gain > 0.005 { 1.0 / vol_gain } else { 0.0 };
        if let Some(snap) = fft.feed_ch(&out_buf, dec_ch, inv_vol) {
            if let Ok(mut f) = live_fft_slot.lock() {
                *f = Some(snap);
            }
        }

        if let Some(po) = &mut pulse {
            if po.write(&out_buf).is_err() {
                pulse = None;
                continue;
            }
            written_pos_sec += src_consumed / src_sr;
            if dur_sec <= 0.0 {
                dur_sec = dec.duration_sec();
            }
            let lat = po.latency_sec();
            let audible_pos = (written_pos_sec - lat * speed).max(0.0);
            publish(&pb_slot, true, false, audible_pos, dur_sec, false);
        }
    }
}

/// Checks if a file path can likely be handled natively (used to avoid spinning up mpv).
pub fn supports_path(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "alac" => false,
        "ac3" => a52_lib().is_some(),
        _ => true,
    }
}

/// Decodes a local audio file directly in-process into 15ms vocal-band `(mid_rms, side_rms, hf_rms)`
/// frames for `AudioEnvelope`, eliminating the 50 MB `ffmpeg` subprocess on track changes.
pub fn extract_vocal_envelope_native(path: &Path) -> Option<(Vec<f32>, Vec<f32>, Vec<f32>)> {
    let mut dec = open_decoder(path).ok()?;
    let sr = dec.sample_rate().max(1) as f64;
    let q = std::f64::consts::FRAC_1_SQRT_2;
    let mut mid_hp = Biquad::bypass();
    let mut mid_lp = Biquad::bypass();
    let mut side_hp = Biquad::bypass();
    let mut side_lp = Biquad::bypass();
    mid_hp.set_highpass(350.0, sr, q);
    mid_lp.set_lowpass(4200.0, sr, q);
    side_hp.set_highpass(350.0, sr, q);
    side_lp.set_lowpass(4200.0, sr, q);

    let samples_per_frame = (sr * 0.015).round().max(1.0) as usize;
    let diff_stride = (sr / 16_000.0).round().max(1.0) as usize;
    let est_frames = ((dec.duration_sec() / 0.015).ceil() as usize).clamp(16, 120_000);
    let mut mid_rms = Vec::with_capacity(est_frames);
    let mut side_rms = Vec::with_capacity(est_frames);
    let mut hf_rms = Vec::with_capacity(est_frames);

    let mut buf = Vec::with_capacity(8192);
    let mut m_sq = 0.0f64;
    let mut s_sq = 0.0f64;
    let mut diff_sq = 0.0f64;
    let mut diff_n = 0usize;
    let mut prev_m = 0.0f64;
    let mut count = 0usize;

    loop {
        buf.clear();
        match dec.decode_stereo(&mut buf) {
            Ok(true) => {
                for pair in buf.chunks_exact(2) {
                    let mid_in = 0.5 * (pair[0] + pair[1]);
                    let side_in = 0.5 * (pair[0] - pair[1]);
                    let m = mid_lp.process(mid_hp.process(mid_in)) as f64;
                    let si = side_lp.process(side_hp.process(side_in)) as f64;
                    m_sq += m * m;
                    s_sq += si * si;
                    if count % diff_stride == 0 {
                        let dm = m - prev_m;
                        diff_sq += dm * dm;
                        prev_m = m;
                        diff_n += 1;
                    }
                    count += 1;
                    if count >= samples_per_frame {
                        mid_rms.push((m_sq / count as f64).sqrt() as f32);
                        side_rms.push((s_sq / count as f64).sqrt() as f32);
                        hf_rms.push((diff_sq / diff_n.max(1) as f64).sqrt() as f32);
                        m_sq = 0.0;
                        s_sq = 0.0;
                        diff_sq = 0.0;
                        diff_n = 0;
                        count = 0;
                    }
                }
            }
            Ok(false) => break,
            Err(_) => return None,
        }
    }
    if mid_rms.len() < 12 {
        None
    } else {
        Some((mid_rms, side_rms, hf_rms))
    }
}

/// Decodes a local audio file directly in-process into downsampled 100 Hz RMS amplitude bins
/// (`AudioEnvelope`), avoiding spawning a 50 MB `ffmpeg` subprocess!
#[allow(dead_code)]
pub fn extract_envelope_native(path: &Path, step_sec: f64) -> Option<Vec<f32>> {
    let mut dec = open_decoder(path).ok()?;
    let sr = dec.sample_rate().max(1) as f64;
    let samples_per_bin = (sr * step_sec).round().max(1.0) as usize;
    let mut bins = Vec::with_capacity(((dec.duration_sec() / step_sec) as usize).min(120_000));
    let mut buf = Vec::with_capacity(8192);
    let mut sum_sq = 0.0f64;
    let mut count = 0usize;
    loop {
        buf.clear();
        match dec.decode_stereo(&mut buf) {
            Ok(true) => {
                for pair in buf.chunks_exact(2) {
                    let mono = 0.5 * (pair[0] as f64 + pair[1] as f64);
                    sum_sq += mono * mono;
                    count += 1;
                    if count >= samples_per_bin {
                        bins.push((sum_sq / count as f64).sqrt() as f32);
                        sum_sq = 0.0;
                        count = 0;
                    }
                }
            }
            Ok(false) => break,
            Err(_) => return None,
        }
    }
    if count > 0 {
        bins.push((sum_sq / count as f64).sqrt() as f32);
    }
    if bins.is_empty() { None } else { Some(bins) }
}

/// Helper to read a file path as a `PathBuf` test fixture or check available codecs.
#[allow(dead_code)]
pub fn probe_path(path: &Path) -> Result<(u32, f64), String> {
    let d = open_decoder(path)?;
    Ok((d.sample_rate(), d.duration_sec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_test_wav(path: &Path, sr: u32, frames: usize) {
        let data_len = (frames * 4) as u32;
        let mut bytes = Vec::with_capacity(44 + data_len as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
        bytes.extend_from_slice(&2u16.to_le_bytes()); // stereo
        bytes.extend_from_slice(&sr.to_le_bytes());
        bytes.extend_from_slice(&(sr * 4).to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..frames {
            let s = (2.0 * std::f32::consts::PI * 440.0 * i as f32 / sr as f32).sin();
            let v = (s * 16000.0) as i16;
            bytes.extend_from_slice(&v.to_le_bytes());
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn wav_decoder_reads_seeks_and_envelopes() {
        let p = std::env::temp_dir().join(format!("pear-test-{}.wav", std::process::id()));
        write_test_wav(&p, 44_100, 44_100); // 1.0s stereo 440 Hz
        let mut dec = WavDecoder::open(&p).unwrap();
        assert_eq!(dec.sample_rate(), 44_100);
        assert!((dec.duration_sec() - 1.0).abs() < 1e-3);

        let mut out = Vec::new();
        assert!(dec.decode_stereo(&mut out).unwrap());
        assert!(!out.is_empty());

        dec.seek(0.5).unwrap();
        assert!((dec.position_sec() - 0.5).abs() < 1e-3);

        let env = extract_envelope_native(&p, 0.01).unwrap();
        assert!(env.len() >= 95 && env.len() <= 105);
        assert!(env[50] > 0.25);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn dsp_chain_biquad_eq_reverb_censor_and_fft_stay_finite() {
        let mut chain = DspChain::new();
        let mut eq = Equalizer::default();
        eq.apply_preset(1); // Bass Boost
        chain.set_eq(eq);
        chain.set_dsp(AudioDsp {
            reverb: ReverbMode::Hall,
            spatial_8d: true,
            stereo: StereoMode::Wide,
            tone: ToneFilter::LoFi,
            vocal_cut: false,
            normalize: true,
        });
        chain.set_censored(vec![(0.0, 0.5)], CensorStyle::VocalDip);
        chain.set_volume(80);

        let mut block = vec![0.0f32; BLOCK_FRAMES * 2];
        for i in 0..BLOCK_FRAMES {
            let s = (2.0 * std::f32::consts::PI * 220.0 * i as f32 / OUT_RATE as f32).sin() * 0.5;
            block[i * 2] = s;
            block[i * 2 + 1] = s;
        }
        chain.process_block(&mut block, 0.2, 1.0);
        assert!(block.iter().all(|v| v.is_finite() && v.abs() <= 1.01));

        let mut fft = LiveFft::new();
        let mut got = None;
        for _ in 0..5 {
            if let Some(s) = fft.feed_ch(&block, 2, 1.0) {
                got = Some(s);
            }
        }
        let (bands, bass) = got.expect("fft produces snapshot");
        assert!(bands.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0));
        assert!(bass.is_finite() && (0.0..=1.0).contains(&bass));

        // Also test 6-channel 5.1 DSP + 6-channel FFT path
        let mut block_6ch = vec![0.0f32; BLOCK_FRAMES * 6];
        for i in 0..BLOCK_FRAMES {
            let s = (2.0 * std::f32::consts::PI * 220.0 * i as f32 / OUT_RATE as f32).sin() * 0.4;
            for c in 0..6 {
                block_6ch[i * 6 + c] = s * (0.5 + 0.1 * c as f32);
            }
        }
        chain.process_block_ch(&mut block_6ch, 6, 0.2, 1.0);
        assert!(block_6ch.iter().all(|v| v.is_finite() && v.abs() <= 1.01));
        fft.reset();
        let mut got6 = None;
        for _ in 0..5 {
            if let Some(s) = fft.feed_ch(&block_6ch, 6, 1.0) {
                got6 = Some(s);
            }
        }
        let (bands6, bass6) = got6.expect("6ch fft produces snapshot");
        assert!(bands6.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0));
        assert!(bass6.is_finite() && (0.0..=1.0).contains(&bass6));
    }

    #[test]
    fn ac3_51_decoder_maps_all_six_discrete_channels_accurately() {
        if a52_lib().is_none() {
            return;
        }
        // Encode a 0.35s 5.1 AC-3 file where ONLY ONE channel at a time or distinct amplitudes
        // verify our exact [FL, FR, FC, LFE, BL, BR] channel order against FFmpeg's 5.1 encoder.
        let p = std::env::temp_dir().join(format!("pear-test-51-{}.ac3", std::process::id()));
        let sr = 48_000usize;
        let frames = sr / 3; // ~0.33s
        // Distinct target amplitudes per channel: FL=0.50, FR=0.35, FC=0.22, LFE=0.40 (60Hz), BL=0.14, BR=0.07
        let freqs = [440.0f32, 660.0, 880.0, 60.0, 1100.0, 1320.0];
        let amps = [0.50f32, 0.35, 0.22, 0.40, 0.14, 0.07];
        let mut pcm = Vec::with_capacity(frames * 6 * 4);
        for i in 0..frames {
            for c in 0..6 {
                let v = (2.0 * std::f32::consts::PI * freqs[c] * i as f32 / sr as f32).sin() * amps[c];
                pcm.extend_from_slice(&v.to_le_bytes());
            }
        }
        let Ok(mut child) = std::process::Command::new("ffmpeg")
            .args([
                "-v", "error", "-y",
                "-f", "f32le", "-ar", "48000", "-ac", "6", "-channel_layout", "5.1",
                "-i", "pipe:0",
                "-c:a", "ac3", "-b:a", "640k", "-ar", "48000", "-dialnorm", "-31",
                "-f", "ac3",
                p.to_str().unwrap(),
            ])
            .stdin(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
        else {
            return;
        };
        use std::io::Write;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(&pcm);
        }
        let ok = child.wait().map(|s| s.success()).unwrap_or(false);
        if !ok {
            let _ = std::fs::remove_file(&p);
            return;
        }

        let mut dec = Ac3Decoder::open(&p).expect("open 5.1 AC-3");
        assert_eq!(dec.channels(), 6);
        assert_eq!(dec.sample_rate(), 48_000);
        assert!(dec.duration_sec() > 0.25 && dec.duration_sec() < 0.45);

        let mut decoded = Vec::new();
        while dec.decode_frames(&mut decoded).unwrap() {}
        assert!(decoded.len() >= 6 * 6000);

        // Skip first 1024 frames (encoder/IMDCT warmup) and measure RMS per channel
        let skip = 1024;
        let end = (decoded.len() / 6).saturating_sub(1024);
        let mut rms = [0.0f64; 6];
        for f in skip..end {
            for c in 0..6 {
                let v = decoded[f * 6 + c] as f64;
                rms[c] += v * v;
            }
        }
        let count = (end - skip) as f64;
        for c in 0..6 {
            rms[c] = (rms[c] / count).sqrt();
            let expected = amps[c] as f64 / std::f64::consts::SQRT_2;
            assert!(
                (rms[c] - expected).abs() < 0.04,
                "ch {c} RMS mismatch: got {:.4}, expected {:.4} (all rms={rms:?})",
                rms[c],
                expected
            );
        }

        // Verify seek works cleanly
        dec.seek(0.1).unwrap();
        assert!((dec.position_sec() - 0.096).abs() < 0.04);
        let mut after_seek = Vec::new();
        assert!(dec.decode_frames(&mut after_seek).unwrap());
        assert_eq!(after_seek.len(), 1536 * 6);

        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn resampler_varispeed_conserves_source_time() {
        let mut rs = CubicResampler::new();
        let mut src = Vec::with_capacity(4800 * 2);
        for i in 0..4800 {
            let v = (i as f32 * 0.02).sin();
            src.push(v);
            src.push(v);
        }
        rs.push_stereo(&src);
        let mut out = Vec::new();
        let (emitted, consumed) = rs.process(1.25, 512, &mut out);
        assert_eq!(emitted, 512);
        assert!((consumed - 512.0 * 1.25).abs() < 1e-4);
        assert!(out.iter().all(|v| v.is_finite()));
    }

    /// Decodes real library files natively and compares them against ffmpeg's decode.
    /// Run with `PEAR_AUDIO_DIR=~/.local/share/itmp cargo test -- --ignored real_library`.
    #[test]
    #[ignore]
    fn real_library_matches_ffmpeg() {
        let Some(dir) = std::env::var_os("PEAR_AUDIO_DIR") else { return };
        let mut by_ext: std::collections::BTreeMap<String, Vec<std::path::PathBuf>> = Default::default();
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if matches!(ext.as_str(), "webm" | "m4a" | "ac3" | "mp3" | "flac" | "opus" | "ogg") {
                by_ext.entry(ext).or_default().push(p);
            }
        }
        let mut failures = Vec::new();
        for (ext, mut files) in by_ext {
            files.sort();
            for p in files.iter().step_by((files.len() / 4).max(1)).take(4) {
                let mut dec = open_decoder(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
                let ch = dec.channels();
                let sr = dec.sample_rate();
                let secs = 8.0;
                let want = (secs * sr as f64) as usize * ch;
                let mut native = Vec::with_capacity(want + 8192);
                while native.len() < want && dec.decode_frames(&mut native).unwrap() {}
                native.truncate(want);
                let out = std::process::Command::new("ffmpeg")
                    .args(["-v", "error", "-i"])
                    .arg(p)
                    .args(["-t", "8", "-f", "f32le", "-ac", &ch.to_string(), "-ar", &sr.to_string(), "-"])
                    .output()
                    .unwrap();
                let reference: Vec<f32> =
                    out.stdout.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
                // Best normalized correlation over small lags (decoder priming differs).
                let n = native.len().min(reference.len()).saturating_sub(4096 * ch);
                let mut best = (f64::MIN, 0i64);
                for lag in -2048i64..=2048 {
                    let off = lag * ch as i64;
                    let (mut xy, mut xx, mut yy) = (0.0f64, 0.0f64, 0.0f64);
                    let mut i = 2048 * ch;
                    while i < n {
                        let j = (i as i64 + off) as usize;
                        let (x, y) = (native[i] as f64, reference[j] as f64);
                        xy += x * y;
                        xx += x * x;
                        yy += y * y;
                        i += 7;
                    }
                    let c = xy / (xx.sqrt() * yy.sqrt()).max(1e-12);
                    if c > best.0 {
                        best = (c, lag);
                    }
                }
                let dur_ff = std::process::Command::new("ffprobe")
                    .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"])
                    .arg(p)
                    .output()
                    .ok()
                    .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<f64>().ok())
                    .unwrap_or(0.0);
                eprintln!(
                    "{ext:5} {ch}ch {sr}Hz corr={:.5} lag={:+} dur native={:.2} ffprobe={:.2}  {}",
                    best.0,
                    best.1,
                    dec.duration_sec(),
                    dur_ff,
                    p.file_name().unwrap().to_string_lossy()
                );
                if best.0 < 0.99 || (dec.duration_sec() - dur_ff).abs() > 1.0 {
                    failures.push(p.display().to_string());
                }
                // Seek accuracy: native position after seek vs requested.
                dec.seek(30.0f64.min(dur_ff / 2.0)).unwrap();
                let pos = dec.position_sec();
                if (pos - 30.0f64.min(dur_ff / 2.0)).abs() > 0.1 {
                    failures.push(format!("seek {}: {pos}", p.display()));
                }
            }
        }
        assert!(failures.is_empty(), "mismatches: {failures:#?}");
    }

    #[test]
    fn ebml_vint_decodes_ids_and_sizes() {
        let data = [0x1A, 0x45, 0xDF, 0xA3];
        assert_eq!(read_vint_slice_id(&data), Some((0x1A45_DFA3, 4)));
        let sz = [0x85]; // 5
        assert_eq!(read_vint_slice(&sz), Some((5, 1)));
    }
}
