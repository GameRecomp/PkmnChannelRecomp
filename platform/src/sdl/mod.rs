// SPDX-License-Identifier: MIT
//! The window, its input and the sound through SDL3.

mod audio;
mod event;
mod window;

pub use audio::Audio;
pub use window::{run, Window};
