// SPDX-License-Identifier: MIT
//! The GameCube's graphics with wgpu.
//!
//! [`vertex`] reads vertices out of the commands, [`transform`] does to them what the transform unit
//! does (matrices, light, texture coordinates) on the processor, for a [`batch`] of draws at a time, [`texture`] unpacks textures, [`tev`] makes a
//! fragment shader of the TEV's settings, and [`Renderer`] puts it together.
//! What it makes goes to a painter on a thread of its own, in a browser to one in another worker ([`wire`], [`Away`]).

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
mod wire;

pub use hand::{Corner, Hand, Image, Shape};
pub use paint::Away;
pub use render::{Pixels, Post, Renderer, Screens, Work};
pub use transform::WIDTH;
