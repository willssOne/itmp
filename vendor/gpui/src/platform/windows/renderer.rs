use std::{
    num::NonZeroIsize,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context as _, Result};
use raw_window_handle as rwh;
use ::util::ResultExt;
use windows::Win32::{
    Foundation::{HWND, RECT},
    UI::WindowsAndMessaging::GetClientRect,
};

use crate::{
    platform::blade::{BladeContext, BladeRenderer, BladeSurfaceConfig},
    *,
};

static PREFER_DIRECTX: AtomicBool = AtomicBool::new(false);

/// Leaves Vulkan alone, for machines whose driver can't be trusted. Films, stages and shader
/// animations aren't drawn then. Call it before the app starts.
pub fn prefer_directx(yes: bool) {
    PREFER_DIRECTX.store(yes, Ordering::Relaxed);
}

/// Whether [`prefer_directx`] was asked for.
pub fn directx_preferred() -> bool {
    PREFER_DIRECTX.load(Ordering::Relaxed)
}

/// The Vulkan device, unless this computer lacks a proper one.
pub(crate) fn blade_context() -> Option<BladeContext> {
    let asked = std::env::var("GPUI_RENDERER").unwrap_or_default();
    if asked == "dx" || (asked.is_empty() && directx_preferred()) {
        return None;
    }
    let context = BladeContext::new()
        .context("No Vulkan, drawing with DirectX")
        .log_err()?;
    let device = context.gpu.device_information();
    // Drawing on the processor, or Vulkan translated to DirectX: plain DirectX does better.
    let slow = device.is_software_emulated || device.driver_name.contains("Dozen");
    (!slow || asked == "vulkan").then_some(context)
}

struct RawWindow(HWND);

impl rwh::HasWindowHandle for RawWindow {
    fn window_handle(&self) -> std::result::Result<rwh::WindowHandle<'_>, rwh::HandleError> {
        let hwnd = NonZeroIsize::new(self.0.0 as isize).ok_or(rwh::HandleError::Unavailable)?;
        let mut raw = rwh::Win32WindowHandle::new(hwnd);
        raw.hinstance = NonZeroIsize::new(super::window::get_module_handle().0 as isize);
        Ok(unsafe { rwh::WindowHandle::borrow_raw(raw.into()) })
    }
}

impl rwh::HasDisplayHandle for RawWindow {
    fn display_handle(&self) -> std::result::Result<rwh::DisplayHandle<'_>, rwh::HandleError> {
        Ok(rwh::DisplayHandle::windows())
    }
}

/// Draws a window: with Vulkan like on Linux, or with DirectX where that isn't possible.
pub(crate) enum WindowRenderer {
    Blade(Box<BladeRenderer>),
    DirectX(DirectXRenderer),
}

impl WindowRenderer {
    pub(crate) fn new(
        hwnd: HWND,
        blade: Option<&BladeContext>,
        directx_devices: &DirectXDevices,
        disable_direct_composition: bool,
    ) -> Result<Self> {
        if let Some(context) = blade {
            let mut rect = RECT::default();
            unsafe { GetClientRect(hwnd, &mut rect) }.log_err();
            let config = BladeSurfaceConfig {
                size: blade_graphics::Extent {
                    width: (rect.right - rect.left).max(1) as u32,
                    height: (rect.bottom - rect.top).max(1) as u32,
                    depth: 1,
                },
                transparent: false,
            };
            let renderer = BladeRenderer::new(context, &RawWindow(hwnd), config)
                .context("Creating Vulkan renderer")
                .log_err();
            if let Some(renderer) = renderer {
                crate::stage::set_supported(true);
                return Ok(Self::Blade(Box::new(renderer)));
            }
        }
        crate::stage::set_supported(false);
        // A window made for Vulkan lacks the style that DirectComposition needs.
        let plain = disable_direct_composition || blade.is_some();
        DirectXRenderer::new(hwnd, directx_devices, plain)
            .context("Creating DirectX renderer")
            .map(Self::DirectX)
    }

    pub(crate) fn draw(&mut self, scene: &Scene) -> Result<()> {
        match self {
            Self::Blade(renderer) => {
                renderer.draw(scene);
                Ok(())
            }
            Self::DirectX(renderer) => renderer.draw(scene),
        }
    }

    pub(crate) fn resize(&mut self, size: Size<DevicePixels>) -> Result<()> {
        match self {
            Self::Blade(renderer) => {
                renderer.update_drawable_size(size);
                Ok(())
            }
            Self::DirectX(renderer) => renderer.resize(size),
        }
    }

    pub(crate) fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        match self {
            Self::Blade(renderer) => renderer.sprite_atlas().clone(),
            Self::DirectX(renderer) => renderer.sprite_atlas(),
        }
    }

    pub(crate) fn gpu_specs(&self) -> Result<GpuSpecs> {
        match self {
            Self::Blade(renderer) => Ok(renderer.gpu_specs()),
            Self::DirectX(renderer) => renderer.gpu_specs(),
        }
    }

    pub(crate) fn handle_device_lost(&mut self, directx_devices: &DirectXDevices) {
        if let Self::DirectX(renderer) = self {
            renderer.handle_device_lost(directx_devices);
        }
    }

    /// Lets go of the window before it is gone.
    pub(crate) fn destroy(&mut self) {
        if let Self::Blade(renderer) = self {
            renderer.destroy();
        }
    }
}
