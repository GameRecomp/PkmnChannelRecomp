// SPDX-License-Identifier: MIT
//! The window's surface and the device that draws on it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// So that the GPU can come to rest while others have it busy: who gives it work holds the lock for that long, and lets
/// who wants it quiet go first. A surface can only be set up anew while nothing is being drawn anywhere.
#[derive(Default)]
pub struct Quiet {
    work: Mutex<()>,
    wanted: AtomicBool,
}

impl Quiet {
    /// Give the GPU work.
    pub fn work<T>(&self, work: impl FnOnce() -> T) -> T {
        while self.wanted.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_micros(100));
        }
        let _busy = self.work.lock().unwrap_or_else(PoisonError::into_inner);
        work()
    }

    /// Do something while nobody gives it any.
    fn rest<T>(&self, device: &wgpu::Device, then: impl FnOnce() -> T) -> T {
        self.wanted.store(true, Ordering::Release);
        let _quiet = self.work.lock().unwrap_or_else(PoisonError::into_inner);
        self.wanted.store(false, Ordering::Release);
        if let Err(e) = device.poll(wgpu::PollType::wait_indefinitely()) {
            eprintln!("[gpu] it does not come to rest: {e}");
        }
        then()
    }
}

/// The device.
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// Who else draws with the device does it through this.
    pub quiet: Arc<Quiet>,
    /// The surface's format.
    pub format: wgpu::TextureFormat,
    /// It draws on the processor.
    pub slow: bool,
    /// It can draw with several samples for each pixel, and read their depth in a shader: OpenGL cannot.
    pub samples: bool,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    /// How pictures come to the display without waiting for it.
    at_once: wgpu::PresentMode,
}

/// One frame being drawn.
pub struct Frame<'a> {
    pub gpu: &'a Gpu,
    pub view: wgpu::TextureView,
    /// The surface's size in pixels.
    pub size: (u32, u32),
}

impl Gpu {
    /// A device for a window of `size` pixels.
    ///
    /// # Safety
    /// The window must outlive the returned value.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) unsafe fn new(
        instance: &wgpu::Instance,
        window: wgpu::SurfaceTargetUnsafe,
        (width, height): (u32, u32),
    ) -> Result<Gpu, String> {
        // SAFETY: the window outlives the surface (the caller's promise).
        let surface = unsafe { instance.create_surface_unsafe(window) };
        let surface = surface.map_err(|e| format!("the window's surface: {e}"))?;
        Gpu::on(instance, surface, (width, height))
    }

    /// A device for `surface`, of `size` pixels.
    pub(crate) fn on(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'static>,
        (width, height): (u32, u32),
    ) -> Result<Gpu, String> {
        let adapter = adapter(instance, Some(&surface))?;
        // What every GPU has, but textures as large as this one takes.
        let least = if cfg!(target_family = "wasm") {
            wgpu::Limits::downlevel_webgl2_defaults()
        } else {
            wgpu::Limits::downlevel_defaults()
        };
        let limits = least.using_resolution(adapter.limits());
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("pkmnchannel"),
            required_limits: limits,
            ..Default::default()
        }))
        .map_err(|e| format!("no graphics device: {e}"))?;
        let mut config = surface
            .get_default_config(&adapter, width.max(1), height.max(1))
            .ok_or("the graphics adapter cannot draw on this window")?;
        // The game's colours are sRGB values already: no conversion on the way to the screen.
        config.format = config.format.remove_srgb_suffix();
        // The newest picture when the display takes one, without waiting; else at once, even in the middle of one.
        let there = surface.get_capabilities(&adapter).present_modes;
        let at_once = if there.contains(&wgpu::PresentMode::Mailbox) {
            wgpu::PresentMode::Mailbox
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        config.present_mode = at_once;
        surface.configure(&device, &config);
        Ok(Gpu {
            device,
            queue,
            quiet: Arc::default(),
            format: config.format,
            slow: slow(&adapter),
            samples: adapter.get_info().backend != wgpu::Backend::Gl
                && adapter.get_downlevel_capabilities().shader_model >= wgpu::ShaderModel::Sm5,
            surface,
            config,
            at_once,
        })
    }

    /// The window has another surface (an Android app that was away gets a new one).
    ///
    /// # Safety
    /// As for [`Gpu::new`].
    #[cfg(target_os = "android")]
    pub(crate) unsafe fn renew(
        &mut self,
        instance: &wgpu::Instance,
        window: wgpu::SurfaceTargetUnsafe,
    ) -> Result<(), String> {
        // SAFETY: the window outlives the surface (the caller's promise).
        let surface = unsafe { instance.create_surface_unsafe(window) };
        self.surface = surface.map_err(|e| format!("the window's surface: {e}"))?;
        self.configure();
        Ok(())
    }

    #[cfg(not(target_os = "horizon"))]
    pub(crate) fn resize(&mut self, size: (u32, u32)) {
        if size.0 > 0 && size.1 > 0 && size != (self.config.width, self.config.height) {
            (self.config.width, self.config.height) = size;
            self.configure();
        }
    }

    /// Pictures wait for the display from now on, or do not. (With OpenGL nobody else has the driver in the meantime.)
    pub(crate) fn wait(&mut self, waits: bool) {
        let mode = if waits {
            wgpu::PresentMode::AutoVsync
        } else {
            self.at_once
        };
        if mode != self.config.present_mode {
            self.config.present_mode = mode;
            self.configure();
        }
    }

    fn configure(&self) {
        let set = || self.surface.configure(&self.device, &self.config);
        self.quiet.rest(&self.device, set);
    }

    /// The next picture of the surface; none while the window is hidden.
    pub(crate) fn acquire(&mut self) -> Result<Option<wgpu::SurfaceTexture>, String> {
        use wgpu::CurrentSurfaceTexture as T;
        match self.surface.get_current_texture() {
            T::Success(t) | T::Suboptimal(t) => Ok(Some(t)),
            T::Outdated => {
                self.configure();
                Ok(None)
            }
            T::Timeout | T::Occluded => Ok(None),
            // (It comes back with `renew`.)
            T::Lost if cfg!(target_os = "android") => Ok(None),
            T::Lost => Err("the window's surface was lost".into()),
            T::Validation => Err("the window's surface is not valid".into()),
        }
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }
}

/// The ways to the graphics to try, one after the other. WGPU_BACKEND chooses one (vulkan, gl, metal, dx12).
///
/// A debug build begins with OpenGL: in the virtual machines we develop in, Vulkan is a program that draws on the
/// processor, while OpenGL reaches the host's GPU. A release takes whatever the system has.
pub(crate) fn ways() -> Vec<wgpu::Backends> {
    match wgpu::Backends::from_env() {
        Some(chosen) => vec![chosen],
        // An Android window takes one way at a time: OpenGL ES fails where Vulkan has only been tried.
        None if cfg!(target_os = "android") => vec![wgpu::Backends::VULKAN, wgpu::Backends::GL],
        None if cfg!(debug_assertions) => vec![wgpu::Backends::GL, wgpu::Backends::all()],
        None => vec![wgpu::Backends::all()],
    }
}

/// Whether an adapter draws on the processor.
fn slow(a: &wgpu::Adapter) -> bool {
    a.get_info().device_type == wgpu::DeviceType::Cpu
}

/// The best adapter: one that draws on the processor only if there is no other.
fn adapter(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'_>>,
) -> Result<wgpu::Adapter, String> {
    let best = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        compatible_surface: surface,
        ..Default::default()
    }))
    .map_err(|e| format!("no graphics adapter: {e}"))?;
    let mut chosen = best;
    if slow(&chosen) {
        let all = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
        let fits = |a: &wgpu::Adapter| surface.is_none_or(|s| a.is_surface_supported(s));
        if let Some(other) = all.into_iter().find(|a| !slow(a) && fits(a)) {
            chosen = other;
        }
    }
    let about = chosen.get_info();
    eprintln!(
        "[gpu] {} ({}, {:?})",
        about.name, about.backend, about.device_type
    );
    Ok(chosen)
}

/// A device without a window, for pictures nobody looks at while they are made.
pub fn offscreen() -> Result<(wgpu::Device, wgpu::Queue), String> {
    let mut failed = String::new();
    for way in ways() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: way,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let device = adapter(&instance, None).and_then(|adapter| {
            let device = wgpu::DeviceDescriptor {
                label: Some("pkmnchannel"),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            };
            pollster::block_on(adapter.request_device(&device))
                .map_err(|e| format!("no graphics device: {e}"))
        });
        match device {
            Ok(device) => return Ok(device),
            Err(e) => failed = e,
        }
    }
    Err(failed)
}
