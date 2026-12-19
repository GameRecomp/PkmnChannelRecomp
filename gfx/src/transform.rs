// SPDX-License-Identifier: MIT
//! What the transform unit does to a vertex: its place on the screen, the light, and the texture
//! coordinates it makes. On the processor: the game has some 4,000 vertices a picture.

use crate::vertex::Vertex;
use rc_hw::gx::State;

/// A vertex as the rasteriser gets it.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct Out {
    /// In wgpu's clip space of a target as large as the console's (640 by 528).
    pub position: [f32; 4],
    pub colours: [[f32; 4]; 2],
    /// s, t and q.
    pub coordinates: [[f32; 3]; 8],
}

impl Out {
    pub const NUMBERS: usize = 4 + 8 + 24;

    pub fn numbers(&self) -> impl Iterator<Item = f32> + '_ {
        let colours = self.colours.iter().flatten();
        let all = self.position.iter().chain(colours);
        all.chain(self.coordinates.iter().flatten()).copied()
    }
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

/// The transform unit's memory as numbers, and its settings.
pub struct Transform<'a> {
    xf: &'a [u32],
    /// Where the picture begins in the rasteriser's place.
    offset: [f32; 2],
    pub textures: usize,
    channels: usize,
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

impl<'a> Transform<'a> {
    pub fn new(state: &'a State) -> Transform<'a> {
        let xf = &state.xf[..];
        let offset = state.bp[0x59];
        Transform {
            xf,
            offset: [
                (offset & 0x3ff) as f32 * 2.0,
                (offset >> 10 & 0x3ff) as f32 * 2.0,
            ],
            textures: (xf[TEXTURES] as usize & 15).min(8),
            channels: (xf[CHANNELS] as usize & 3).min(2),
        }
    }

    fn f(&self, at: usize) -> f32 {
        f32::from_bits(self.xf[at])
    }

    /// A row of four from the memory, times a vector.
    fn row(&self, at: usize, v: [f32; 4]) -> f32 {
        (0..4).map(|i| self.f(at + i) * v[i]).sum()
    }

    fn rotated(&self, matrix: usize, v: Vector) -> Vector {
        let at = NORMAL_MATRICES + 3 * (matrix & 31);
        std::array::from_fn(|r| (0..3).map(|i| self.f(at + 3 * r + i) * v[i]).sum())
    }

    pub fn vertex(&self, v: &Vertex) -> Out {
        let [x, y, z] = v.position;
        let at = 4 * v.matrix.min(61);
        let eye = std::array::from_fn(|r| self.row(at + 4 * r, [x, y, z, 1.0]));
        let light = v.normals.map(|n| self.rotated(v.matrix, n));
        let mut out = Out {
            position: self.project(eye),
            colours: [[0.0; 4]; 2],
            coordinates: [[0.0, 0.0, 1.0]; 8],
        };
        let towards = normal(light[0]);
        for c in 0..self.channels {
            out.colours[c] = self.colour(c, eye, towards, v.colours[c]);
        }
        for i in 0..self.textures {
            out.coordinates[i] = self.coordinate(i, v, eye, &light, &out);
        }
        out
    }

    fn project(&self, [x, y, z]: Vector) -> [f32; 4] {
        let p: [f32; 6] = std::array::from_fn(|i| self.f(PROJECTION + i));
        let (x, y, z, w) = if self.xf[PROJECTION + 6] == 0 {
            (
                p[0] * x + p[1] * z,
                p[2] * y + p[3] * z,
                p[4] * z + p[5],
                -z,
            )
        } else {
            (p[0] * x + p[1], p[2] * y + p[3], p[4] * z + p[5], 1.0)
        };
        // The viewport: half the size and the middle of it, in pixels; depth as 24 bits.
        let v: [f32; 6] = std::array::from_fn(|i| self.f(VIEWPORT + i));
        let middle = [v[3] - self.offset[0], v[4] - self.offset[1]];
        let deepest = 16_777_215.0;
        [
            (v[0] * x + (middle[0] - WIDTH / 2.0) * w) / (WIDTH / 2.0),
            -(v[1] * y + (middle[1] - HEIGHT / 2.0) * w) / (HEIGHT / 2.0),
            (v[2] * z + v[5] * w) / deepest,
            w,
        ]
    }

    fn packed(&self, at: usize) -> [f32; 4] {
        self.xf[at].to_be_bytes().map(|b| f32::from(b) / 255.0)
    }

    fn colour(&self, c: usize, eye: Vector, n: Vector, vertex: [f32; 4]) -> [f32; 4] {
        let (ambient, material) = (self.packed(AMBIENT + c), self.packed(MATERIAL + c));
        let lit = |control: u32, parts: std::ops::Range<usize>, out: &mut [f32; 4]| {
            let material = if control & 1 != 0 { vertex } else { material };
            if control & 2 == 0 {
                out[parts.clone()].copy_from_slice(&material[parts]);
                return;
            }
            let mut sum = if control & 1 << 6 != 0 {
                vertex
            } else {
                ambient
            };
            let lights = control >> 2 & 15 | (control >> 11 & 15) << 4;
            for l in (0..8).filter(|l| lights >> l & 1 != 0) {
                let (strength, colour) = self.light(l, control, eye, n);
                for p in parts.clone() {
                    sum[p] += strength * colour[p];
                }
            }
            for p in parts {
                out[p] = material[p] * sum[p].clamp(0.0, 1.0);
            }
        };
        let mut out = [0.0; 4];
        lit(self.xf[COLOUR_CONTROL + c], 0..3, &mut out);
        lit(self.xf[ALPHA_CONTROL + c], 3..4, &mut out);
        out
    }

    /// How strongly a light shines on a place that looks to `n`, and its colour.
    fn light(&self, l: usize, control: u32, eye: Vector, n: Vector) -> (f32, [f32; 4]) {
        let at = LIGHTS + 16 * l;
        let three = |o: usize| -> Vector { std::array::from_fn(|i| self.f(at + o + i)) };
        let (angle, distance, position, direction) = (three(4), three(7), three(10), three(13));
        let curve = |c: Vector, x: f32| c[0] + c[1] * x + c[2] * x * x;
        let there: Vector = std::array::from_fn(|i| position[i] - eye[i]);
        let (attenuation, to_light) = match control >> 9 & 3 {
            // A highlight: the position is a direction, the other one the half way to the eye.
            1 => {
                let to = normal(position);
                let x = if dot(n, to) >= 0.0 {
                    dot(n, direction).max(0.0)
                } else {
                    0.0
                };
                (curve(angle, x).max(0.0) / curve(distance, x), to)
            }
            // A spot, weaker with the angle and with the distance.
            3 => {
                let far = dot(there, there).sqrt();
                let to = normal(there);
                let x = dot(to, direction).max(0.0);
                (curve(angle, x).max(0.0) / curve(distance, far), to)
            }
            _ => (1.0, normal(there)),
        };
        let diffuse = match control >> 7 & 3 {
            0 => 1.0,
            1 => dot(n, to_light),
            _ => dot(n, to_light).max(0.0),
        };
        let strength = attenuation * diffuse;
        let strength = if strength.is_finite() { strength } else { 0.0 };
        (strength, self.packed(at + 3))
    }

    fn coordinate(
        &self,
        i: usize,
        v: &Vertex,
        eye: Vector,
        light: &[Vector; 3],
        out: &Out,
    ) -> Vector {
        let how = self.xf[GENERATE + i];
        let source = |n: usize| -> Vector {
            match n {
                0 => v.position,
                1 => v.normals[0],
                3 => v.normals[1],
                4 => v.normals[2],
                5..=12 => [v.coordinates[n - 5][0], v.coordinates[n - 5][1], 1.0],
                _ => [0.0; 3],
            }
        };
        let mut made = match how >> 4 & 7 {
            0 => {
                let [x, y, z] = source((how >> 7 & 31) as usize);
                let z = if how & 4 != 0 { z } else { 1.0 };
                let at = 4 * v.texture_matrix[i].min(61);
                let row = |r: usize| self.row(at + 4 * r, [x, y, z, 1.0]);
                [row(0), row(1), if how & 2 != 0 { row(2) } else { 1.0 }]
            }
            // Another coordinate, moved by how the light falls across the surface. It is done: no matrix after it.
            1 => {
                let (from, l) = ((how >> 12 & 7) as usize, (how >> 15 & 7) as usize);
                let at = LIGHTS + 16 * l + 10;
                let to = normal(std::array::from_fn(|k| self.f(at + k) - eye[k]));
                let [s, t, q] = out.coordinates[from.min(7)];
                return [s + dot(to, light[1]), t + dot(to, light[2]), q];
            }
            n => {
                let c = out.colours[usize::from(n == 3)];
                [c[0], c[1], 1.0]
            }
        };
        if self.xf[TWICE] & 1 != 0 {
            let after = self.xf[AFTER + i];
            if after & 0x100 != 0 {
                made = normal(made);
            }
            let at = AFTER_MATRICES + 4 * (after as usize & 63).min(61);
            let [s, t, q] = made;
            made = std::array::from_fn(|r| self.row(at + 4 * r, [s, t, q, 1.0]));
        }
        made
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let t = Transform::new(&s);
        let place = |x, y, z| {
            t.vertex(&Vertex {
                position: [x, y, z],
                ..vertex()
            })
            .position
        };
        // Up is the top line, at the left; 480 of 528 lines are the viewport's.
        assert_eq!(place(-1.0, 1.0, -1.0), [-1.0, 1.0, 0.0, 1.0]);
        let low = place(1.0, -1.0, 0.0);
        assert_eq!((low[0], low[2]), (1.0, 1.0));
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
        let colour = |s: &State| Transform::new(s).vertex(&vertex()).colours[0];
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
        let c = Transform::new(&s).vertex(&vertex()).coordinates[0];
        assert_eq!(c, [0.25 * 2.0 + 0.5, 0.75, 1.0]);
    }
}
