// SPDX-License-Identifier: MIT
//! The window's surface and the device that draws on it.

/// The device.
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// The surface's format.
    pub format: wgpu::TextureFormat,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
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
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .map_err(|e| format!("no graphics adapter: {e}"))?;
        let about = adapter.get_info();
        eprintln!("[gpu] {} ({})", about.name, about.backend);
        // What every GPU has, but textures as large as this one takes.
        let limits = wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits());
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
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&device, &config);
        Ok(Gpu {
            device,
            queue,
            format: config.format,
            surface,
            config,
        })
    }

    pub(crate) fn resize(&mut self, size: (u32, u32)) {
        if size.0 > 0 && size.1 > 0 && size != (self.config.width, self.config.height) {
            (self.config.width, self.config.height) = size;
            self.surface.configure(&self.device, &self.config);
        }
    }

    /// The next picture of the surface; none while the window is hidden.
    pub(crate) fn acquire(&mut self) -> Result<Option<wgpu::SurfaceTexture>, String> {
        use wgpu::CurrentSurfaceTexture as T;
        match self.surface.get_current_texture() {
            T::Success(t) | T::Suboptimal(t) => Ok(Some(t)),
            T::Outdated => {
                self.surface.configure(&self.device, &self.config);
                Ok(None)
            }
            T::Timeout | T::Occluded => Ok(None),
            T::Lost => Err("the window's surface was lost".into()),
            T::Validation => Err("the window's surface is not valid".into()),
        }
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }
}

/// A device without a window, for pictures nobody looks at while they are made.
pub fn offscreen() -> Result<(wgpu::Device, wgpu::Queue), String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::from_env().unwrap_or(wgpu::Backends::all()),
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
        .map_err(|e| format!("no graphics adapter: {e}"))?;
    let device = wgpu::DeviceDescriptor {
        label: Some("pkmnchannel"),
        required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
        ..Default::default()
    };
    pollster::block_on(adapter.request_device(&device))
        .map_err(|e| format!("no graphics device: {e}"))
}
