// SPDX-License-Identifier: MIT
//! The Switch's screen as the one window there is: libnx's `NWindow`, drawn on by wgpu through Mesa's
//! OpenGL ES ([`super::egl`]).

use super::audio::Audio;
use super::{clock, hid};
use crate::{Event, Frame, Gpu, Next, PointerPicture, Stage, WindowOptions};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, OhosDisplayHandle, OhosNdkWindowHandle,
    RawDisplayHandle, RawWindowHandle,
};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::time::{Duration, Instant};

unsafe extern "C" {
    /// libnx: the program's window.
    fn nwindowGetDefault() -> *mut c_void;
    /// libnx: sees to the system's messages (the home button, sleep, the end); false: end now.
    fn appletMainLoop() -> bool;
}

/// The screen in the hand; in the dock the system enlarges it.
const SIZE: (u32, u32) = (1280, 720);

/// What a stage may change about the window it is shown in: here nearly nothing.
#[derive(Default)]
pub struct Window {
    rumble: hid::Rumble,
}

impl Window {
    pub fn set_title(&mut self, _title: &str) {}

    pub fn fullscreen(&self) -> bool {
        true
    }

    pub fn set_fullscreen(&mut self, _on: bool) {}

    pub fn show_pointer(&self, _on: bool) {}

    pub fn density(&self) -> f32 {
        1.0
    }

    /// (The system has none: the game draws its hand.)
    pub fn set_pointer(
        &mut self,
        _picture: &PointerPicture,
        _fine: Option<&PointerPicture>,
    ) -> Result<(), String> {
        Err("the system has no pointer".into())
    }

    pub fn usual_pointer(&mut self) {}

    pub fn rumble(&mut self, on: bool) {
        self.rumble.set(on);
    }

    /// (There is no such dialog.)
    pub fn choose_file(&self, _name: &str, _ends: &[&str]) {}

    /// Play what `source` gives, at `rate` pairs of samples a second, until the result is dropped.
    pub fn play(&self, rate: u32, source: fn(&mut [f32])) -> Result<Audio, String> {
        Audio::new(rate, source)
    }
}

/// The display: none of the systems wgpu tells apart, so it takes EGL's default one.
#[derive(Debug)]
struct Display;

impl HasDisplayHandle for Display {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        // SAFETY: an empty handle.
        Ok(unsafe { DisplayHandle::borrow_raw(RawDisplayHandle::Ohos(OhosDisplayHandle::new())) })
    }
}

/// Show `stage` until it ends.
pub fn run(_options: &WindowOptions, stage: &mut dyn Stage) -> Result<(), String> {
    // SAFETY: a plain call into libnx.
    let native = NonNull::new(unsafe { nwindowGetDefault() }).ok_or("there is no window")?;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::GL,
        ..wgpu::InstanceDescriptor::new_with_display_handle(Box::new(Display))
    });
    // An OpenHarmony window: the one kind whose pointer wgpu hands to `eglCreateWindowSurface` as it
    // is on every system, and Mesa takes an `NWindow` there.
    let target = wgpu::SurfaceTargetUnsafe::RawHandle {
        raw_display_handle: Some(RawDisplayHandle::Ohos(OhosDisplayHandle::new())),
        raw_window_handle: RawWindowHandle::OhosNdk(OhosNdkWindowHandle::new(native)),
    };
    // SAFETY: the window is there as long as the program.
    let mut gpu = unsafe { Gpu::new(&instance, target, SIZE)? };
    let mut window = Window::default();
    let mut input = hid::Input::new();
    let mut events = Vec::new();
    let mut kept = Instant::now();
    stage.enter(&mut window, &gpu);
    let (width, height) = gpu.size();
    stage.event(&Event::Resized { width, height });
    loop {
        // SAFETY: a plain call into libnx.
        if !unsafe { appletMainLoop() } {
            return Ok(());
        }
        if kept.elapsed() > Duration::from_secs(3) {
            kept = Instant::now();
            clock::keep();
        }
        input.poll(&mut events);
        for e in events.drain(..) {
            stage.event(&e);
        }
        if !stage.ready() {
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        gpu.wait(stage.waits());
        let Some(picture) = gpu.acquire()? else {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        };
        let mut frame = Frame {
            gpu: &gpu,
            view: picture.texture.create_view(&Default::default()),
            size: gpu.size(),
        };
        let next = stage.frame(&mut window, &mut frame);
        gpu.queue.present(picture);
        if next == Next::Quit {
            return Ok(());
        }
    }
}
