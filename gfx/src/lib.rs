// SPDX-License-Identifier: MIT
//! The GameCube's graphics with wgpu.
//!
//! [`vertex`] reads vertices out of the commands, [`transform`] does to them what the transform unit
//! does (matrices, light, texture coordinates) on the processor, for a [`batch`] of draws at a time, [`texture`] unpacks textures, [`tev`] makes a
//! fragment shader of the TEV's settings, and [`Renderer`] puts it together.

mod batch;
mod hand;
mod paint;
mod quick;
mod render;
mod tev;
mod texture;
mod transform;
mod vertex;
mod wide;

pub use hand::{Corner, Hand, Image, Shape};
pub use render::{Pixels, Renderer, Screens, Work};
pub use transform::WIDTH;
