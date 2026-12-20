// SPDX-License-Identifier: MIT
//! Vertices as the commands have them: each part is there itself, or as the number of one in an array, in
//! one of several formats.

use rc_hw::gx::{Draw, State};
use rc_runtime::{physical, Ram};

/// A vertex before it is transformed.
#[derive(Debug, Clone, Copy, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Vertex {
    /// The numbers of its matrices: the position's, and each texture coordinate's.
    pub matrix: u8,
    pub texture_matrix: [u8; 8],
    pub unused: [u8; 3],
    pub position: [f32; 3],
    /// The normal, and two more across it for embossing.
    pub normals: [[f32; 3]; 3],
    pub colours: [[f32; 4]; 2],
    pub coordinates: [[f32; 2]; 8],
}

/// The arrays' numbers.
const NORMALS: usize = 1;
const COLOURS: usize = 2;
const COORDINATES: usize = 4;

/// Where a part's bytes come from.
struct Reader<'a> {
    ram: &'a Ram,
    cp: &'a [u32; 256],
    bytes: &'a [u8],
}

impl Reader<'_> {
    /// The next `n` bytes of the commands, of 16 that are looked at.
    #[inline(always)]
    fn take(&mut self, n: usize) -> [u8; 16] {
        let mut out = [0; 16];
        match self.bytes.first_chunk::<16>() {
            Some(b) => out = *b,
            None => out[..self.bytes.len()].copy_from_slice(self.bytes),
        }
        self.bytes = &self.bytes[n.min(self.bytes.len())..];
        out
    }

    /// A part of `size` bytes (16 at most); none: it is not there, or its number is the one for "no vertex".
    #[inline(always)]
    fn part(&mut self, how: u32, array: usize, size: usize, offset: u32) -> Option<[u8; 16]> {
        let n = match how & 3 {
            0 => return None,
            1 => return Some(self.take(size)),
            2 => match self.take(1)[0] {
                0xff => return None,
                n => u32::from(n),
            },
            _ => {
                let b = self.take(2);
                match u16::from_be_bytes([b[0], b[1]]) {
                    0xffff => return None,
                    n => u32::from(n),
                }
            }
        };
        let at = self.cp[0xa0 + array] + n * self.cp[0xb0 + array] + offset;
        Some(self.ram.sixteen(physical(at)))
    }
}

/// How many bytes a number of this kind has: u8, i8, u16, i16, f32.
fn size(kind: u32) -> usize {
    [1, 1, 2, 2, 4][(kind & 7).min(4) as usize]
}

/// The `i`th number of 16 bytes, with so many bits behind the point.
#[inline(always)]
fn number(b: &[u8; 16], i: usize, kind: u32, shift: u32) -> f32 {
    let half = |i: usize| u16::from_be_bytes([b[2 * i & 15], b[(2 * i + 1) & 15]]);
    let v: f32 = match kind & 7 {
        0 => b[i & 15].into(),
        1 => (b[i & 15] as i8).into(),
        2 => half(i).into(),
        3 => (half(i) as i16).into(),
        _ => {
            let i = 4 * i & 15;
            return f32::from_be_bytes([b[i], b[(i + 1) & 15], b[(i + 2) & 15], b[(i + 3) & 15]]);
        }
    };
    // (One over a power of two: exact.)
    v * f32::from_bits((127 - shift) << 23)
}

/// The kinds of colours and their sizes: 565, 888, 888 and one to skip, 4444, 6666, 8888.
fn colour_size(kind: u32) -> usize {
    [2, 3, 4, 2, 3, 4][(kind & 7).min(5) as usize]
}

fn colour(b: &[u8; 16], kind: u32) -> [f32; 4] {
    let part = |v: u32, bits: u32| (v & ((1 << bits) - 1)) as f32 / ((1 << bits) - 1) as f32;
    let word = |n: usize| b[..n].iter().fold(0, |w, &b| w << 8 | u32::from(b));
    match kind & 7 {
        0 => {
            let w = word(2);
            [part(w >> 11, 5), part(w >> 5, 6), part(w, 5), 1.0]
        }
        1 | 2 => {
            let w = word(3);
            [part(w >> 16, 8), part(w >> 8, 8), part(w, 8), 1.0]
        }
        3 => {
            let w = word(2);
            [
                part(w >> 12, 4),
                part(w >> 8, 4),
                part(w >> 4, 4),
                part(w, 4),
            ]
        }
        4 => {
            let w = word(3);
            [
                part(w >> 18, 6),
                part(w >> 12, 6),
                part(w >> 6, 6),
                part(w, 6),
            ]
        }
        _ => {
            let w = word(4);
            [
                part(w >> 24, 8),
                part(w >> 16, 8),
                part(w >> 8, 8),
                part(w, 8),
            ]
        }
    }
}

/// (how many numbers it has above its least, their kind, the bits behind the point) of each texture coordinate.
fn coordinate_formats(a: u32, b: u32, c: u32) -> [(u32, u32, u32); 8] {
    [
        (a >> 21 & 1, a >> 22 & 7, a >> 25 & 31),
        (b & 1, b >> 1 & 7, b >> 4 & 31),
        (b >> 9 & 1, b >> 10 & 7, b >> 13 & 31),
        (b >> 18 & 1, b >> 19 & 7, b >> 22 & 31),
        (b >> 27 & 1, b >> 28 & 7, c & 31),
        (c >> 5 & 1, c >> 6 & 7, c >> 9 & 31),
        (c >> 14 & 1, c >> 15 & 7, c >> 18 & 31),
        (c >> 23 & 1, c >> 24 & 7, c >> 27 & 31),
    ]
}

/// Read a draw's vertices, one after the other. One whose position is missing is none.
pub fn read<'a>(
    ram: &'a Ram,
    state: &'a State,
    draw: &Draw<'a>,
) -> impl Iterator<Item = Option<Vertex>> + 'a {
    let cp = &state.cp;
    let (low, high) = (cp[0x50], cp[0x60]);
    let n = draw.format;
    let (a, b, c) = (cp[0x70 + n], cp[0x80 + n], cp[0x90 + n]);
    let coordinates = coordinate_formats(a, b, c);
    let (first, second) = (cp[0x30], cp[0x40]);
    let usual = Vertex {
        unused: [0; 3],
        matrix: (first & 63) as u8,
        texture_matrix: std::array::from_fn(|i| {
            let w = if i < 4 {
                first >> (6 + 6 * i)
            } else {
                second >> (6 * (i - 4))
            };
            (w & 63) as u8
        }),
        position: [0.0; 3],
        normals: [[0.0; 3]; 3],
        colours: [[1.0; 4]; 2],
        coordinates: [[0.0; 2]; 8],
    };
    let mut r = Reader {
        ram,
        cp,
        bytes: draw.bytes,
    };
    let vertex = move |_| {
        let mut v = usual;
        if low & 1 != 0 {
            v.matrix = r.take(1)[0] & 63;
        }
        if low & 0x1fe != 0 {
            for (i, m) in v.texture_matrix.iter_mut().enumerate() {
                if low >> (1 + i) & 1 != 0 {
                    *m = r.take(1)[0] & 63;
                }
            }
        }
        let (count, kind, shift) = (2 + (a & 1) as usize, a >> 1 & 7, a >> 4 & 31);
        let position = r.part(low >> 9, 0, count * size(kind), 0);
        if let Some(b) = position {
            for i in 0..count {
                v.position[i] = number(&b, i, kind, shift);
            }
        }
        read_normals(&mut r, low >> 11 & 3, a, &mut v.normals);
        for i in 0..2 {
            let kind = a >> (14 + 4 * i);
            let how = low >> (13 + 2 * i);
            if let Some(b) = r.part(how, COLOURS + i, colour_size(kind), 0) {
                v.colours[i] = colour(&b, kind);
            }
        }
        // (As a rule there are one or two.)
        let there = (32 - high.leading_zeros() as usize).div_ceil(2).min(8);
        for (i, &(two, kind, shift)) in coordinates.iter().enumerate().take(there) {
            let count = 1 + two as usize;
            if let Some(b) = r.part(high >> (2 * i), COORDINATES + i, count * size(kind), 0) {
                for (k, c) in v.coordinates[i].iter_mut().enumerate().take(count) {
                    *c = number(&b, k, kind, shift);
                }
            }
        }
        position.map(|_| v)
    };
    (0..draw.count).map(vertex)
}

fn read_normals(r: &mut Reader<'_>, how: u32, a: u32, out: &mut [[f32; 3]; 3]) {
    if how == 0 {
        return;
    }
    let kind = a >> 10 & 7;
    // (Their point is at a place of its own: 1 is as large as they get, but for a bit.)
    let shift = if size(kind) == 1 { 6 } else { 14 };
    let one = 3 * size(kind);
    let count = if a >> 9 & 1 != 0 { 3 } else { 1 };
    // In an array the three have a number each, or one for all.
    let numbers = how > 1 && a >> 31 != 0;
    let before = r.bytes;
    for (n, normal) in out.iter_mut().enumerate().take(count) {
        if how > 1 && !numbers {
            r.bytes = before;
        }
        let offset = if how > 1 { n * one } else { 0 };
        if let Some(b) = r.part(how, NORMALS, one, offset as u32) {
            *normal = std::array::from_fn(|i| number(&b, i, kind, shift));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_from_the_commands_and_from_arrays() {
        let ram = Ram::default();
        let mut s = State::default();
        // A matrix' number, a position by a short number, a colour of 565 itself, one coordinate by a byte.
        s.cp[0x50] = 1 | 3 << 9 | 1 << 13;
        s.cp[0x60] = 2;
        // Positions: three i16 with 8 bits behind the point; coordinates: two u8 with 4.
        s.cp[0x71] = 1 | 3 << 1 | 8 << 4 | 1 << 21 | 4 << 25;
        (s.cp[0xa0], s.cp[0xb0]) = (0x1000, 6);
        (s.cp[0xa4], s.cp[0xb4]) = (0x2000, 2);
        ram.write(0x1006, &[1, 0, 0xff, 0x80, 0, 0x40]);
        ram.write(0x2004, &[8, 24]);
        let bytes = [9, 0, 1, 0xf8, 0x00, 2, 9, 0xff, 0xff, 0, 0, 2];
        assert_eq!(rc_hw::gx::vertex_size(&s.cp, 1), 6);
        let draw = Draw {
            primitive: 0x90,
            format: 1,
            count: 2,
            bytes: &bytes,
        };
        let v: Vec<_> = read(&ram, &s, &draw).collect();
        let first = v[0].as_ref().unwrap();
        assert_eq!((first.matrix, first.position), (9, [1.0, -0.5, 0.25]));
        assert_eq!(first.colours[0], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(first.coordinates[0], [0.5, 1.5]);
        assert_eq!(v[1], None);
    }
}
