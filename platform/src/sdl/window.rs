// SPDX-License-Identifier: MIT
//! The window and the loop that shows the stage in it.

use super::event;
use super::Audio;
use crate::{Event, Frame, Gpu, Key, Next, PointerPicture, Stage, WindowOptions};
use sdl3::dialog::{show_open_file_dialog, DialogError, DialogFileFilter};
use sdl3::event::Event as Sdl;
use sdl3::gamepad::Gamepad;
use sdl3::mouse::{Cursor, SystemCursor};
use sdl3::pixels::PixelFormat;
use sdl3::surface::Surface;
use sdl3::sys::surface::SDL_AddSurfaceAlternateImage;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use wgpu::rwh::{DisplayHandle, HandleError, HasDisplayHandle, RawDisplayHandle};
use wgpu::wgt::WgpuHasDisplayHandle;

/// What a stage may change about the window it is shown in.
pub struct Window {
    inner: sdl3::video::Window,
    sdl: sdl3::Sdl,
    /// Set for as long as it is kept.
    pointer: Option<Cursor>,
    /// Kept for as long as they are used.
    pads: Vec<Gamepad>,
    rumbles: bool,
    /// What was chosen in a dialog, which tells on another thread.
    files: (Sender<Event>, Receiver<Event>),
}

impl Window {
    pub fn set_title(&mut self, title: &str) {
        // Only a title with a zero byte is refused.
        let _ = self.inner.set_title(title);
    }

    pub fn fullscreen(&self) -> bool {
        self.inner.fullscreen_state() != sdl3::video::FullscreenType::Off
    }

    pub fn set_fullscreen(&mut self, on: bool) {
        if let Err(e) = self.inner.set_fullscreen(on) {
            eprintln!("[window] full screen: {e}");
        }
    }

    /// Let the player choose a file in the system's dialog, one whose name ends so. It comes as [`Event::File`]; nothing
    /// does if none is chosen.
    pub fn choose_file(&self, name: &str, ends: &[&str]) {
        let give = self.files.0.clone();
        let chosen = move |files: Result<Vec<PathBuf>, DialogError>| {
            let event = match files {
                Err(DialogError::Canceled) => return,
                Err(e) => Event::NoDialog(e.to_string()),
                Ok(files) => match files.into_iter().next() {
                    Some(file) => Event::File(file),
                    None => return,
                },
            };
            // (Nobody listens any more if the window is gone.)
            let _ = give.send(event);
        };
        let pattern = ends.join(";");
        let filters = [DialogFileFilter {
            name,
            pattern: &pattern,
        }];
        let shown = show_open_file_dialog(
            &filters,
            None::<PathBuf>,
            false,
            &self.inner,
            Box::new(move |files, _| chosen(files)),
        );
        if let Err(e) = shown {
            let _ = self.files.0.send(Event::NoDialog(e.to_string()));
        }
    }

    /// Let the gamepads rumble, or not. They stop by themselves if this is not said again soon.
    pub fn rumble(&mut self, on: bool) {
        if !on && !self.rumbles {
            return;
        }
        self.rumbles = on;
        let (strong, long) = if on { (0xc000, 400) } else { (0, 0) };
        for pad in &mut self.pads {
            // (Not every one can.)
            let _ = pad.set_rumble(strong, strong, long);
        }
    }

    /// Whether the system's pointer is shown over the window.
    pub fn show_pointer(&self, on: bool) {
        self.sdl.mouse().show_cursor(on);
    }

    /// How many pixels one of the window's units has.
    pub fn density(&self) -> f32 {
        self.inner.pixel_density()
    }

    /// The system's pointer looks like this, in the window's units; `fine` is the same in pixels, where there are more.
    pub fn set_pointer(
        &mut self,
        picture: &PointerPicture,
        fine: Option<&PointerPicture>,
    ) -> Result<(), String> {
        let surface = surface(picture)?;
        if let Some(fine) = fine {
            let fine = self::surface(fine)?;
            // SAFETY: both are there, and SDL counts who uses the second one.
            if !unsafe { SDL_AddSurfaceAlternateImage(surface.raw(), fine.raw()) } {
                return Err(sdl3::get_error().to_string());
            }
        }
        let [x, y] = picture.hot;
        let pointer = Cursor::from_surface(&surface, x, y).map_err(|e| e.to_string())?;
        pointer.set();
        self.pointer = Some(pointer);
        Ok(())
    }

    /// The system's pointer as it is elsewhere.
    pub fn usual_pointer(&mut self) {
        self.pointer = Cursor::from_system(SystemCursor::Arrow).ok();
        if let Some(p) = &self.pointer {
            p.set();
        }
    }

    /// Play what `source` gives, at `rate` pairs of samples a second, until the result is dropped.
    pub fn play(&self, rate: u32, source: fn(&mut [f32])) -> Result<Audio, String> {
        let audio = self.sdl.audio().map_err(|e| format!("SDL3's sound: {e}"))?;
        Audio::new(&audio, rate, source)
    }
}

/// The program's icon, 128 pixels each way as red, green, blue and alpha: `tools/icons/pkmnchannel.svg`.
const ICON: &[u8] = include_bytes!("../../../tools/icons/pkmnchannel-128.rgba");

fn surface(p: &PointerPicture) -> Result<Surface<'static>, String> {
    let mut surface = Surface::new(p.width, p.height, PixelFormat::RGBA32)
        .map_err(|e| format!("a picture for the pointer: {e}"))?;
    let pitch = surface.pitch() as usize;
    let row = 4 * p.width as usize;
    surface.with_lock_mut(|to| {
        for (to, from) in to.chunks_mut(pitch).zip(p.rgba.chunks_exact(row)) {
            to[..row].copy_from_slice(from);
        }
    });
    Ok(surface)
}

/// The connection to the system's display: OpenGL draws on a window of Linux only with the one that
/// made it.
#[derive(Debug)]
struct Display(RawDisplayHandle);

// SAFETY: SDL keeps the connection until the program ends its video, after the device, and the libraries of X11
// (SDL calls XInitThreads) and Wayland let threads share one.
unsafe impl Send for Display {}
// SAFETY: as above.
unsafe impl Sync for Display {}

impl HasDisplayHandle for Display {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        // SAFETY: as above.
        Ok(unsafe { DisplayHandle::borrow_raw(self.0) })
    }
}

fn display(window: &Window) -> Option<Box<dyn WgpuHasDisplayHandle>> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let display = window.inner.display_handle().ok()?.as_raw();
    Some(Box::new(Display(display)))
}

/// The device for a window, by the first way that has one.
fn graphics(window: &Window) -> Result<(wgpu::Instance, Gpu), String> {
    let mut failed = String::new();
    for way in crate::gpu::ways() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: way,
            display: display(window),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        // SAFETY: the window is there for as long as the program shows anything: `run` drops it after the device.
        let gpu = unsafe {
            wgpu::SurfaceTargetUnsafe::from_display_and_window(&window.inner, &window.inner)
                .map_err(|e| format!("the window's handle: {e}"))
                .and_then(|t| Gpu::new(&instance, t, window.inner.size_in_pixels()))
        };
        match gpu {
            Ok(gpu) => return Ok((instance, gpu)),
            Err(e) => failed = e,
        }
    }
    Err(failed)
}

/// Open the window and show `stage` until it ends or the player closes the window.
pub fn run(options: &WindowOptions, stage: &mut dyn Stage) -> Result<(), String> {
    if crate::MOBILE {
        // The button "back" is a key, and the screen stays on its side.
        sdl3::hint::set("SDL_ANDROID_TRAP_BACK_BUTTON", "1");
        sdl3::hint::set("SDL_ORIENTATIONS", "LandscapeLeft LandscapeRight");
    }
    let sdl = sdl3::init().map_err(|e| format!("SDL3: {e}"))?;
    let video = sdl.video().map_err(|e| format!("SDL3's video: {e}"))?;
    // Kept for as long as the window is there: without it no gamepad is reported.
    let pads = sdl
        .gamepad()
        .map_err(|e| eprintln!("[input] no gamepads: {e}"))
        .ok();
    let mut builder = video.window(&options.title, options.width, options.height);
    builder.position_centered().resizable().high_pixel_density();
    if options.fullscreen || crate::MOBILE {
        builder.fullscreen();
    }
    let mut inner = builder.build().map_err(|e| format!("the window: {e}"))?;
    // (Where nothing else names one: a program that is not installed, as an AppImage.)
    let mut icon = ICON.to_vec();
    let side = 128;
    if let Ok(picture) = Surface::from_data(&mut icon, side, side, side * 4, PixelFormat::RGBA32) {
        inner.set_icon(&picture);
    }
    let mut window = Window {
        inner,
        sdl: sdl.clone(),
        pointer: None,
        pads: Vec::new(),
        rumbles: false,
        files: channel(),
    };
    #[cfg_attr(not(target_os = "android"), allow(unused_variables))]
    let (instance, mut gpu) = graphics(&window)?;
    #[cfg(target_os = "android")]
    let mut drawn_on = super::android::surface(&window.inner);
    let mut pump = sdl
        .event_pump()
        .map_err(|e| format!("SDL3's events: {e}"))?;
    stage.enter(&mut window, &gpu);
    let resized = |gpu: &Gpu| {
        let (width, height) = gpu.size();
        Event::Resized { width, height }
    };
    stage.event(&resized(&gpu));
    // The window's content is lost: it is drawn again without being asked for.
    let mut lost = true;
    let mut sized = Instant::now();
    let mut touch = event::Touch::default();
    loop {
        for e in pump.poll_iter() {
            if let (Sdl::GamepadAdded { which, .. }, Some(pads)) = (&e, &pads) {
                window.pads.extend(pads.open(*which).ok());
            }
            if matches!(e, Sdl::Quit { .. }) {
                return Ok(());
            }
            // (Moved, uncovered, another size.)
            lost |= matches!(e, Sdl::Window { .. });
            let fingers = touch.translate(&e, window.inner.size_in_pixels());
            let Some(e) = event::translate(&e, window.inner.pixel_density()) else {
                for e in &fingers {
                    stage.event(e);
                }
                continue;
            };
            if let Event::Key {
                key,
                down: true,
                repeat: false,
                modifiers,
            } = e
            {
                if key == Key::F11 || (key == Key::ENTER && modifiers.alt) {
                    stage.event(&Event::Fullscreen);
                    continue;
                }
            }
            stage.event(&e);
        }
        while let Ok(e) = window.files.1.try_recv() {
            stage.event(&e);
        }
        #[cfg(target_os = "android")]
        {
            let Some(there) = super::android::surface(&window.inner) else {
                // Away: there is nothing to draw on.
                std::thread::sleep(Duration::from_millis(20));
                continue;
            };
            if drawn_on != Some(there) {
                let target = wgpu::SurfaceTargetUnsafe::from_display_and_window;
                // SAFETY: as in `graphics`.
                unsafe {
                    let target = target(&window.inner, &window.inner)
                        .map_err(|e| format!("the window's handle: {e}"))?;
                    gpu.renew(&instance, target)?;
                }
                drawn_on = Some(there);
                lost = true;
            }
        }
        let size = window.inner.size_in_pixels();
        // (While it is pulled, it has another size all the time: some of them are enough.)
        if size != gpu.size() && sized.elapsed() > Duration::from_millis(50) {
            sized = Instant::now();
            gpu.resize(size);
            stage.event(&resized(&gpu));
            lost = true;
        }
        if !stage.ready() && !lost {
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        gpu.wait(stage.waits());
        let Some(picture) = gpu.acquire()? else {
            // Hidden: nothing paces the loop.
            std::thread::sleep(Duration::from_millis(10));
            continue;
        };
        lost = false;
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
