// SPDX-License-Identifier: MIT
//! Pkmn Channel from the player's own disc.

// (A browser has no command line, and no runs without a window.)
#![cfg_attr(target_family = "wasm", allow(dead_code))]

#[cfg(target_os = "android")]
mod android;
#[cfg(not(target_family = "wasm"))]
mod command;
mod cursor;
mod fields;
#[cfg(not(target_family = "wasm"))]
mod first;
mod game;
mod headless;
mod menu;
mod overlay;
mod own;
mod pad;
mod play;
mod pointer;
mod present;
#[cfg(feature = "code-in-program")]
mod room;
mod saves;
mod settings;
#[cfg(not(target_family = "wasm"))]
mod shipped;
mod skip;
mod sound;
#[cfg(target_os = "horizon")]
mod switch;
#[cfg(target_family = "wasm")]
pub mod web;
mod wide;
mod words;

#[cfg(not(target_family = "wasm"))]
pub use command::main;
