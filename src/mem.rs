//! glibc allocator settings for a long-running GUI that decodes and frees many images.
//!
//! By default glibc keeps up to 8 arenas per core and raises its mmap threshold every time a
//! large block is freed, so freed cover art ends up as heap the process keeps forever. A
//! fixed threshold sends image-sized buffers straight to mmap (returned to the system on
//! free), two arenas are plenty for this app's few busy threads, and `trim` hands back free
//! heap pages after the image cache lets covers go.

#[cfg(all(target_os = "linux", target_env = "gnu"))]
mod imp {
    use std::os::raw::c_int;

    unsafe extern "C" {
        fn mallopt(param: c_int, value: c_int) -> c_int;
        fn malloc_trim(pad: usize) -> c_int;
    }

    const M_TRIM_THRESHOLD: c_int = -1;
    const M_MMAP_THRESHOLD: c_int = -3;
    const M_ARENA_MAX: c_int = -8;

    pub fn tune() {
        // Each call only changes allocator parameters; safe before any threads start.
        unsafe {
            mallopt(M_ARENA_MAX, 2);
            mallopt(M_MMAP_THRESHOLD, 128 * 1024);
            mallopt(M_TRIM_THRESHOLD, 512 * 1024);
        }
        // Gaming Vulkan overlays (MangoHud, OBS vkcapture) hook every Vulkan app when
        // enabled globally in the session, spawning background NVML/hwmon polling threads
        // (~6-8% idle CPU + ~10-15 MB RSS). Disable unless explicitly opted in.
        if std::env::var_os("PEAR_MANGOHUD").is_none() {
            unsafe {
                std::env::set_var("DISABLE_MANGOHUD", "1");
                std::env::set_var("DISABLE_VK_LAYER_VALVE_steam_overlay_1", "1");
                std::env::set_var("DISABLE_VK_LAYER_VALVE_steam_fossilize_1", "1");
            }
        }
    }

    pub fn trim() {
        unsafe {
            malloc_trim(0);
        }
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
mod imp {
    pub fn tune() {}
    pub fn trim() {}
}

pub use imp::{trim, tune};
