// SPDX-License-Identifier: MIT
//! The window, its input and the sound through SDL3.

#[cfg(target_os = "android")]
pub mod android;
mod audio;
mod clock;
mod event;
#[cfg(target_os = "ios")]
mod ios;
mod key;
mod language;
mod message;
mod window;

pub use audio::Audio;
pub use clock::local_time;
#[cfg(target_os = "ios")]
pub use ios::begin;
pub use language::languages;
pub use message::message;
pub use window::{run, Window};
