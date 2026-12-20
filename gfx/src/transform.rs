// SPDX-License-Identifier: MIT
//! What the transform unit does to a vertex: its place on the screen, the light, and the texture
//! coordinates it makes. On the processor: the game has some 4,000 vertices a picture.

use crate::vertex::Vertex;
use rc_hw::gx::{State, XF};

/// A vertex as the rasteriser gets it.
#[derive(Debug, Clone, Copy, PartialEq, Default, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Out {
    /// In wgpu's clip space of a target as large as the console's (640 by 528).
    pub position: [f32; 4],
    pub colours: [[f32; 4]; 2],
    /// s, t and q.
    pub coordinates: [[f32; 3]; 8],
}

pub const WIDTH: f32 = 640.0;
pub const HEIGHT: f32 = 528.0;

type Vector = [f32; 3];

fn dot(x: Vector, y: Vector) -> f32 {
    x[0] * y[0] + x[1] * y[1] + x[2] * y[2]
}

fn normal(v: Vector) -> Vector {
    let length = dot(v, v).sqrt();
    if length > 0.0 {
        v.map(|c| c / length)
    } else {
        v
    }
}

/// The matrices for places and for normals, which games change all the time.
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Matrices {
    places: [f32; 0x100],
    normals: [f32; 0x60],
}

impl Matrices {
    pub fn of(state: &State) -> Matrices {
        let f: &[f32; XF] = bytemuck::cast_ref(&*state.xf);
        Matrices {
            places: std::array::from_fn(|i| f[i]),
            normals: std::array::from_fn(|i| f[NORMAL_MATRICES + i]),
        }
    }
}

/// All else the transform unit is told.
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Settings {
    /// From a place before the eye to wgpu's: what x, y, z and 1 (or -z) are taken times.
    x: [f32; 4],
    y: [f32; 4],
    z: [f32; 3],
    perspective: u32,
    textures: u32,
    channels: [Channel; 2],
    lit: u32,
    lights: [Light; 8],
    /// Where they all are, for embossing.
    places: [Vector; 8],
    /// How each coordinate is made, and what is done to it then, if anything is.
    generate: [u32; 8],
    twice: u32,
    after: [u32; 8],
    after_matrices: [f32; 0x100],
}

/// Both together.
pub struct Transform<'a> {
    m: &'a Matrices,
    s: &'a Settings,
}

/// How a channel's colour is made.
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Channel {
    ambient: [f32; 4],
    material: [f32; 4],
    /// For red, green and blue, and for alpha.
    control: [u32; 2],
}

#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Light {
    colour: [f32; 4],
    angle: Vector,
    distance: Vector,
    position: Vector,
    direction: Vector,
}

/// The registers' places.
const CHANNELS: usize = 0x1009;
const AMBIENT: usize = 0x100a;
const MATERIAL: usize = 0x100c;
const COLOUR_CONTROL: usize = 0x100e;
const ALPHA_CONTROL: usize = 0x1010;
const TWICE: usize = 0x1012;
const VIEWPORT: usize = 0x101a;
const PROJECTION: usize = 0x1020;
const TEXTURES: usize = 0x103f;
const GENERATE: usize = 0x1040;
const AFTER: usize = 0x1050;

const NORMAL_MATRICES: usize = 0x400;
const AFTER_MATRICES: usize = 0x500;
const LIGHTS: usize = 0x600;

fn packed(v: u32) -> [f32; 4] {
    v.to_be_bytes().map(|b| f32::from(b) / 255.0)
}

/// The lights a control register chooses, a bit for each.
fn chosen(control: u32) -> u32 {
    control >> 2 & 15 | (control >> 11 & 15) << 4
}

impl Settings {
    pub fn of(state: &State) -> Settings {
        let xf: &[u32; XF] = &state.xf;
        let f: &[f32; XF] = bytemuck::cast_ref(xf);
        let offset = state.bp[0x59];
        let offset = [
            (offset & 0x3ff) as f32 * 2.0,
            (offset >> 10 & 0x3ff) as f32 * 2.0,
        ];
        let p: [f32; 6] = std::array::from_fn(|i| f[PROJECTION + i]);
        // The viewport: half the size and the middle of it, in pixels; depth as 24 bits.
        let v: [f32; 6] = std::array::from_fn(|i| f[VIEWPORT + i]);
        let (wide, high, deep) = (WIDTH / 2.0, HEIGHT / 2.0, 16_777_215.0);
        let middle = [
            (v[3] - offset[0]) / wide - 1.0,
            (v[4] - offset[1]) / high - 1.0,
        ];
        let perspective = xf[PROJECTION + 6] == 0;
        let (sx, sy) = (v[0] / wide, -v[1] / high);
        // In perspective the second number is taken times z, else it is added.
        let pair = |scale: f32, first: f32, second: f32, middle: f32| {
            if perspective {
                [scale * first, scale * second, 0.0, middle]
            } else {
                [scale * first, 0.0, scale * second, middle]
            }
        };
        let mut t = Settings {
            x: pair(sx, p[0], p[1], middle[0]),
            y: pair(sy, p[2], p[3], -middle[1]),
            z: [v[2] / deep * p[4], v[2] / deep * p[5], v[5] / deep],
            perspective: perspective.into(),
            textures: (xf[TEXTURES] & 15).min(8),
            channels: Default::default(),
            lit: (xf[CHANNELS] & 3).min(2),
            lights: Default::default(),
            places: std::array::from_fn(|l| std::array::from_fn(|i| f[LIGHTS + 16 * l + 10 + i])),
            generate: std::array::from_fn(|i| xf[GENERATE + i]),
            twice: xf[TWICE] & 1,
            after: std::array::from_fn(|i| xf[AFTER + i]),
            after_matrices: std::array::from_fn(|i| f[AFTER_MATRICES + i]),
        };
        let mut used = 0;
        for c in 0..t.lit as usize {
            let control = [xf[COLOUR_CONTROL + c], xf[ALPHA_CONTROL + c]];
            for control in control.into_iter().filter(|c| c & 2 != 0) {
                used |= chosen(control);
            }
            t.channels[c] = Channel {
                ambient: packed(xf[AMBIENT + c]),
                material: packed(xf[MATERIAL + c]),
                control,
            };
        }
        for (l, light) in t
            .lights
            .iter_mut()
            .enumerate()
            .filter(|(l, _)| used >> l & 1 != 0)
        {
            let at = LIGHTS + 16 * l;
            let three = |o: usize| -> Vector { std::array::from_fn(|i| f[at + o + i]) };
            *light = Light {
                colour: packed(xf[at + 3]),
                angle: three(4),
                distance: three(7),
                position: three(10),
                direction: three(13),
            };
        }
        t
    }
}

/// A row of four out of some matrices, times a vector.
#[inline(always)]
fn row(matrices: &[f32; 0x100], at: usize, v: [f32; 4]) -> f32 {
    let m = &matrices[at..at + 4];
    m[0] * v[0] + m[1] * v[1] + m[2] * v[2] + m[3] * v[3]
}

impl<'a> Transform<'a> {
    pub fn new(m: &'a Matrices, s: &'a Settings) -> Transform<'a> {
        Transform { m, s }
    }

    #[inline(always)]
    fn rotated(&self, matrix: u8, v: Vector) -> Vector {
        let at = 3 * usize::from(matrix & 31).min(29);
        let m = &self.m.normals[at..at + 9];
        std::array::from_fn(|r| m[3 * r] * v[0] + m[3 * r + 1] * v[1] + m[3 * r + 2] * v[2])
    }

    #[inline(always)]
    pub fn vertex(&self, v: &Vertex) -> Out {
        let [x, y, z] = v.position;
        let at = 4 * usize::from(v.matrix.min(61));
        let eye = std::array::from_fn(|r| row(&self.m.places, at + 4 * r, [x, y, z, 1.0]));
        let mut out = Out {
            position: self.project(eye),
            colours: [[0.0; 4]; 2],
            coordinates: [[0.0, 0.0, 1.0]; 8],
        };
        if self.s.lit > 0 {
            let towards = normal(self.rotated(v.matrix, v.normals[0]));
            for c in 0..self.s.lit as usize {
                out.colours[c] = self.colour(&self.s.channels[c], eye, towards, v.colours[c]);
            }
        }
        for i in 0..self.s.textures as usize {
            out.coordinates[i] = self.coordinate(i, v, eye, &out);
        }
        out
    }

    #[inline(always)]
    fn project(&self, [x, y, z]: Vector) -> [f32; 4] {
        let s = self.s;
        let w = if s.perspective != 0 { -z } else { 1.0 };
        let on = |m: &[f32; 4], a: f32| m[0] * a + m[1] * z + m[2] + m[3] * w;
        [
            on(&s.x, x),
            on(&s.y, y),
            s.z[0] * z + s.z[1] + s.z[2] * w,
            w,
        ]
    }

    #[inline(always)]
    fn colour(&self, channel: &Channel, eye: Vector, n: Vector, vertex: [f32; 4]) -> [f32; 4] {
        let lit = |control: u32| -> [f32; 4] {
            let material = if control & 1 != 0 {
                vertex
            } else {
                channel.material
            };
            if control & 2 == 0 {
                return material;
            }
            let mut sum = if control & 1 << 6 != 0 {
                vertex
            } else {
                channel.ambient
            };
            let mut lights = chosen(control);
            while lights != 0 {
                let light = &self.s.lights[lights.trailing_zeros() as usize & 7];
                lights &= lights - 1;
                let strength = light.on(control, eye, n);
                for (s, c) in sum.iter_mut().zip(light.colour) {
                    *s += strength * c;
                }
            }
            std::array::from_fn(|i| material[i] * sum[i].clamp(0.0, 1.0))
        };
        let [colour, alpha] = channel.control;
        let [r, g, b, a] = lit(colour);
        // (Mostly both are made in the same way.)
        [r, g, b, if alpha == colour { a } else { lit(alpha)[3] }]
    }

    fn coordinate(&self, i: usize, v: &Vertex, eye: Vector, out: &Out) -> Vector {
        let how = self.s.generate[i];
        let mut made = match how >> 4 & 7 {
            0 => {
                let [x, y, z] = match (how >> 7 & 31) as usize {
                    0 => v.position,
                    1 => v.normals[0],
                    3 => v.normals[1],
                    4 => v.normals[2],
                    n @ 5..=12 => [v.coordinates[n - 5][0], v.coordinates[n - 5][1], 1.0],
                    _ => [0.0; 3],
                };
                let z = if how & 4 != 0 { z } else { 1.0 };
                let at = 4 * usize::from(v.texture_matrix[i].min(61));
                let row = |r: usize| row(&self.m.places, at + 4 * r, [x, y, z, 1.0]);
                [row(0), row(1), if how & 2 != 0 { row(2) } else { 1.0 }]
            }
            // Another coordinate, moved by how the light falls across the surface. It is done: no matrix after it.
            1 => {
                let (from, l) = ((how >> 12 & 7) as usize, (how >> 15 & 7) as usize);
                let place = self.s.places[l];
                let to = normal(std::array::from_fn(|k| place[k] - eye[k]));
                let across = [1, 2].map(|n| dot(to, self.rotated(v.matrix, v.normals[n])));
                let [s, t, q] = out.coordinates[from];
                return [s + across[0], t + across[1], q];
            }
            n => {
                let c = out.colours[usize::from(n == 3)];
                [c[0], c[1], 1.0]
            }
        };
        if self.s.twice != 0 {
            let after = self.s.after[i];
            if after & 0x100 != 0 {
                made = normal(made);
            }
            let at = 4 * (after as usize & 63).min(61);
            let [s, t, q] = made;
            made = std::array::from_fn(|r| row(&self.s.after_matrices, at + 4 * r, [s, t, q, 1.0]));
        }
        made
    }
}

impl Light {
    /// How strongly it shines on a place that looks to `n`.
    #[inline(always)]
    fn on(&self, control: u32, eye: Vector, n: Vector) -> f32 {
        let curve = |c: Vector, x: f32| c[0] + c[1] * x + c[2] * x * x;
        let (attenuation, to) = match control >> 9 & 3 {
            // A highlight: the position is a direction, the other one the half way to the eye.
            1 => {
                let to = normal(self.position);
                let x = if dot(n, to) >= 0.0 {
                    dot(n, self.direction).max(0.0)
                } else {
                    0.0
                };
                (curve(self.angle, x).max(0.0) / curve(self.distance, x), to)
            }
            how => {
                let there: Vector = std::array::from_fn(|i| self.position[i] - eye[i]);
                let far = dot(there, there).sqrt();
                let to = if far > 0.0 {
                    there.map(|c| c / far)
                } else {
                    there
                };
                if how == 3 {
                    // A spot, weaker with the angle and with the distance.
                    let x = dot(to, self.direction).max(0.0);
                    (
                        curve(self.angle, x).max(0.0) / curve(self.distance, far),
                        to,
                    )
                } else {
                    (1.0, to)
                }
            }
        };
        let diffuse = match control >> 7 & 3 {
            0 => 1.0,
            1 => dot(n, to),
            _ => dot(n, to).max(0.0),
        };
        let strength = attenuation * diffuse;
        if strength.is_finite() {
            strength
        } else {
            0.0
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn transformed(s: &State, v: &Vertex) -> Out {
        Transform::new(&Matrices::of(s), &Settings::of(s)).vertex(v)
    }

    /// No matrix does anything; a viewport over 640 by 480; depth from 0 to 1.
    pub(crate) fn plain() -> State {
        let mut s = State::default();
        let mut set = |at: usize, v: f32| s.xf[at] = v.to_bits();
        for i in 0..3 {
            set(4 * i + i, 1.0);
            set(NORMAL_MATRICES + 4 * i, 1.0);
            set(AFTER_MATRICES + 4 * i + i, 1.0);
        }
        for (i, v) in [
            320.0,
            -240.0,
            16_777_215.0,
            320.0 + 342.0,
            240.0 + 342.0,
            16_777_215.0,
        ]
        .into_iter()
        .enumerate()
        {
            set(VIEWPORT + i, v);
        }
        for (i, v) in [1.0, 0.0, 1.0, 0.0, 1.0, 0.0].into_iter().enumerate() {
            set(PROJECTION + i, v);
        }
        s.xf[PROJECTION + 6] = 1;
        // The picture begins where the rasteriser's place has its 342nd pixel.
        s.bp[0x59] = 171 | 171 << 10;
        s.xf[CHANNELS] = 1;
        s
    }

    fn vertex() -> Vertex {
        Vertex {
            unused: [0; 3],
            matrix: 0,
            texture_matrix: [0; 8],
            position: [0.0; 3],
            normals: [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            colours: [[0.5; 4]; 2],
            coordinates: [[0.25, 0.75]; 8],
        }
    }

    #[test]
    fn corners_of_the_viewport() {
        let s = plain();
        let place = |x, y, z| {
            let v = Vertex {
                position: [x, y, z],
                ..vertex()
            };
            transformed(&s, &v).position
        };
        // Up is the top line, at the left; 480 of 528 lines are the viewport's.
        let top = place(-1.0, 1.0, -1.0);
        assert!(
            top.iter()
                .zip([-1.0, 1.0, 0.0, 1.0])
                .all(|(a, b)| (a - b).abs() < 1e-6),
            "{top:?}"
        );
        let low = place(1.0, -1.0, 0.0);
        assert!(
            (low[0] - 1.0).abs() < 1e-6 && (low[2] - 1.0).abs() < 1e-6,
            "{low:?}"
        );
        assert!((low[1] - (1.0 - 2.0 * 480.0 / 528.0)).abs() < 1e-6);
    }

    #[test]
    fn light_from_the_front() {
        let mut s = plain();
        s.xf[AMBIENT] = 0x3300_00ff;
        s.xf[MATERIAL] = 0xffff_ffff;
        // Lit by the first light, diffuse and not below zero, no attenuation; alpha is the vertex'.
        s.xf[COLOUR_CONTROL] = 2 | 1 << 2 | 2 << 7;
        s.xf[ALPHA_CONTROL] = 1;
        s.xf[LIGHTS + 3] = 0x0080_0000;
        s.xf[LIGHTS + 12] = 5f32.to_bits();
        let colour = |s: &State| transformed(s, &vertex()).colours[0];
        let c = colour(&s);
        assert!(
            (c[0] - 0.2).abs() < 1e-6 && (c[1] - 128.0 / 255.0).abs() < 1e-6,
            "{c:?}"
        );
        assert_eq!((c[2], c[3]), (0.0, 0.5));
        // From behind it does nothing.
        s.xf[LIGHTS + 12] = (-5f32).to_bits();
        assert_eq!(colour(&s)[1], 0.0);
    }

    #[test]
    fn coordinates_go_through_both_matrices() {
        let mut s = plain();
        s.xf[TEXTURES] = 1;
        s.xf[GENERATE] = 5 << 7;
        s.xf[TWICE] = 1;
        s.xf[0] = 2f32.to_bits();
        s.xf[AFTER_MATRICES + 2] = 0.5f32.to_bits();
        let c = transformed(&s, &vertex()).coordinates[0];
        assert_eq!(c, [0.25 * 2.0 + 0.5, 0.75, 1.0]);
    }
}
