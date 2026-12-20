// SPDX-License-Identifier: MIT
//! The window, its input and the sound through SDL3.

mod audio;
mod clock;
mod event;
mod key;
mod language;
mod message;
mod window;

pub use audio::Audio;
pub use clock::local_time;
pub use language::languages;
pub use message::message;
pub use window::{run, Window};
