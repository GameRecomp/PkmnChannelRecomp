// SPDX-License-Identifier: MIT
//! The host: one window, its input, its sound and its surface.
//!
//! SDL3 gives the window, the input and the sound device, wgpu draws. What is shown is a [`Stage`]. Nothing
//! above this crate names an SDL type.

mod event;
mod gpu;
#[cfg(target_family = "wasm")]
mod names;
#[cfg(not(target_family = "wasm"))]
mod sdl;
#[cfg(target_family = "wasm")]
mod web;

pub use event::{Button, Event, GamepadAxis, GamepadButton, Key, Modifiers};
pub use gpu::{offscreen, Frame, Gpu, Quiet};
#[cfg(not(target_family = "wasm"))]
pub use sdl::{languages, local_time, message, run, Audio, Window};
/// The clock that only goes on: the system's, or the browser's.
#[cfg(not(target_family = "wasm"))]
pub use std::time::Instant;
#[cfg(target_family = "wasm")]
pub use web::{
    languages_of_the_player as languages, local_time, log, message, run, store, Audio, Window,
};
#[cfg(target_family = "wasm")]
pub use web_time::Instant;
/// wgpu as this crate uses it, so that the stages draw with the same version.
pub use wgpu;

/// A picture for the system's pointer.
pub struct PointerPicture {
    pub width: u32,
    pub height: u32,
    /// The pixel that points.
    pub hot: [i32; 2],
    /// Rows of red, green, blue, alpha.
    pub rgba: Vec<u8>,
}

pub struct WindowOptions {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub fullscreen: bool,
}

/// What to do after a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Stay,
    /// Close the window.
    Quit,
}

/// Something that fills the window.
pub trait Stage {
    /// Called once before the first event and frame.
    fn enter(&mut self, window: &mut Window, gpu: &Gpu) {
        let _ = (window, gpu);
    }

    /// Input, and the window's changes, in the order they came.
    fn event(&mut self, event: &Event);

    /// Whether there is something new to draw. Nothing is drawn for nothing: with OpenGL only one thread at a time has
    /// the driver, and a stage may have others that draw.
    fn ready(&mut self) -> bool {
        true
    }

    /// Draw one frame.
    fn frame(&mut self, window: &mut Window, frame: &mut Frame<'_>) -> Next;
}
