// SPDX-License-Identifier: MIT
//! Textures: in blocks of 32 bytes (64 for the largest format) in memory, as red, green, blue and alpha here.

use rc_hw::gx::{address, State};
use rc_runtime::Ram;

/// What a texture unit is set to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct About {
    /// Physical.
    pub address: u32,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    /// How many smaller pictures follow it, and itself.
    pub levels: u32,
    /// Where its palette is, and the palette's format.
    pub palette: (u32, u32),
}

/// Smaller and smaller pictures of one, down to a single pixel: the game has none for most textures, and then what is
/// far away or seen from the side twinkles. `alpha`: it is one of its own, so a clear pixel's colour does not count.
pub fn smaller((mut w, mut h): (u32, u32), first: Vec<u8>, alpha: bool) -> Vec<Vec<u8>> {
    let mut levels = vec![first];
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let from = levels.last().expect("the first one");
        let mut to = Vec::with_capacity((nw * nh * 4) as usize);
        for y in 0..nh {
            for x in 0..nw {
                let mut sum = [0u32; 4];
                let mut weights = 0;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (px, py) = ((2 * x + dx).min(w - 1), (2 * y + dy).min(h - 1));
                    let p = &from[((py * w + px) * 4) as usize..][..4];
                    let weight = if alpha { u32::from(p[3]) } else { 1 };
                    for (s, &c) in sum.iter_mut().zip(&p[..3]) {
                        *s += u32::from(c) * weight;
                    }
                    weights += weight;
                    sum[3] += u32::from(p[3]);
                }
                let colour = |c: u32| (c + weights / 2).checked_div(weights).unwrap_or(0) as u8;
                to.extend([
                    colour(sum[0]),
                    colour(sum[1]),
                    colour(sum[2]),
                    ((sum[3] + 2) / 4) as u8,
                ]);
            }
        }
        levels.push(to);
        (w, h) = (nw, nh);
    }
    levels
}

/// How it is read: the four registers' bits for wrapping and filtering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Reading {
    pub wrap: [u32; 2],
    pub smooth: bool,
    pub smooth_small: bool,
    pub levels: bool,
    pub smooth_levels: bool,
    /// The smaller levels are ours ([`smaller`]).
    pub ours: bool,
}

const C4: u32 = 8;
const C14: u32 = 10;

/// The register `first` (of units 0 to 3) for unit `n`.
fn register(state: &State, first: usize, n: usize) -> u32 {
    state.bp[first + (n & 3) + (n >> 2) * 0x20]
}

impl About {
    pub fn of(state: &State, unit: usize) -> About {
        let image = register(state, 0x88, unit);
        let (width, height) = ((image & 0x3ff) + 1, (image >> 10 & 0x3ff) + 1);
        let palette = register(state, 0x98, unit);
        let format = image >> 20 & 15;
        let reading = Reading::of(state, unit);
        // The smallest level used, in sixteenths.
        let most = (register(state, 0x84, unit) >> 8 & 0xff).div_ceil(16);
        let possible = width.max(height).ilog2();
        About {
            address: address(register(state, 0x94, unit)),
            width,
            height,
            format,
            levels: 1 + if reading.levels {
                most.min(possible)
            } else {
                0
            },
            palette: if (C4..=C14).contains(&format) {
                (palette & 0x3ff, palette >> 10 & 3)
            } else {
                (0, 0)
            },
        }
    }

    /// The bytes of a level in memory.
    pub fn size(&self, level: u32) -> usize {
        let (w, h) = self.level(level);
        let (bw, bh) = block(self.format);
        let bytes = if self.format == 6 { 64 } else { 32 };
        (w.div_ceil(bw) * h.div_ceil(bh)) as usize * bytes
    }

    pub fn level(&self, level: u32) -> (u32, u32) {
        ((self.width >> level).max(1), (self.height >> level).max(1))
    }

    /// The texture as it is in memory, all levels.
    pub fn read(&self, ram: &Ram) -> Vec<u8> {
        let mut out = vec![0; (0..self.levels).map(|l| self.size(l)).sum()];
        ram.read(self.address, &mut out);
        out
    }

    /// Its palette as it is in the texture memory.
    pub fn palette<'a>(&self, state: &'a State) -> &'a [u8] {
        let size = match self.format {
            C4 => 32,
            9 => 512,
            C14 => 32 << 10,
            _ => return &[],
        };
        let from = (self.palette.0 as usize) << 9;
        &state.palettes[from..(from + size).min(state.palettes.len())]
    }

    /// The levels, each as rows of red, green, blue, alpha.
    pub fn unpack(&self, data: &[u8], palette: &[u8]) -> Vec<Vec<u8>> {
        let mut at = 0;
        let mut levels = Vec::new();
        for l in 0..self.levels {
            let size = self.size(l);
            levels.push(unpack(
                self.format,
                self.level(l),
                &data[at..at + size],
                palette,
                self.palette.1,
            ));
            at += size;
        }
        levels
    }
}

impl About {
    /// The other way around, for what the chip can write: rows of blocks as they are in memory.
    pub fn pack(&self, rgba: &[u8]) -> Vec<Vec<u8>> {
        let (bw, bh) = block(self.format);
        let pixel = |x: u32, y: u32| -> [u8; 4] {
            let (x, y) = (x.min(self.width - 1), y.min(self.height - 1));
            let at = ((y * self.width + x) * 4) as usize;
            rgba[at..at + 4].try_into().expect("four bytes")
        };
        let row = |by: u32| {
            let mut out = Vec::new();
            for bx in 0..self.width.div_ceil(bw) {
                let of = |i: u32| pixel(bx * bw + i % bw, by * bh + i / bw);
                let all = (0..bw * bh).map(of);
                match self.format {
                    0 => {
                        let half: Vec<u8> = all.map(|p| p[0] >> 4).collect();
                        out.extend(half.as_chunks::<2>().0.iter().map(|[a, b]| a << 4 | b));
                    }
                    1 => out.extend(all.map(|p| p[0])),
                    2 => out.extend(all.map(|p| p[3] & 0xf0 | p[0] >> 4)),
                    3 => out.extend(all.flat_map(|p| [p[3], p[0]])),
                    6 => {
                        out.extend(all.clone().flat_map(|p| [p[3], p[0]]));
                        out.extend(all.flat_map(|p| [p[1], p[2]]));
                    }
                    f => out.extend(all.flat_map(|p| packed(f, p).to_be_bytes())),
                }
            }
            out
        };
        (0..self.height.div_ceil(bh)).map(row).collect()
    }
}

/// A pixel of 16 bits: with 5, 6 and 5 for the colours, or with alpha where it is not whole.
fn packed(format: u32, p: [u8; 4]) -> u16 {
    let [r, g, b, a] = p.map(u16::from);
    match format {
        5 if a >= 0xe0 => 0x8000 | (r >> 3) << 10 | (g >> 3) << 5 | b >> 3,
        5 => (a >> 5) << 12 | (r >> 4) << 8 | (g >> 4) << 4 | b >> 4,
        _ => (r >> 3) << 11 | (g >> 2) << 5 | b >> 3,
    }
}

impl Reading {
    pub fn of(state: &State, unit: usize) -> Reading {
        let mode = register(state, 0x80, unit);
        // Near; near in the nearest level, in two; linear; the same two.
        let small = mode >> 5 & 7;
        Reading {
            wrap: [mode & 3, mode >> 2 & 3],
            smooth: mode & 16 != 0,
            smooth_small: small & 4 != 0,
            levels: small & 3 != 0,
            smooth_levels: small & 3 == 2,
            ours: false,
        }
    }
}

/// A block's width and height.
fn block(format: u32) -> (u32, u32) {
    match format {
        0 | 8 | 14 => (8, 8),
        1 | 2 | 9 => (8, 4),
        _ => (4, 4),
    }
}

/// A number of `bits` bits as one of 8.
fn wide(v: u32, bits: u32) -> u8 {
    let v = v & ((1 << bits) - 1);
    (match bits {
        3 => v << 5 | v << 2 | v >> 1,
        4 => v << 4 | v,
        5 => v << 3 | v >> 2,
        _ => v << 2 | v >> 4,
    }) as u8
}

fn rgb565(v: u32) -> [u8; 4] {
    [wide(v >> 11, 5), wide(v >> 5, 6), wide(v, 5), 255]
}

fn rgb5a3(v: u32) -> [u8; 4] {
    if v & 0x8000 != 0 {
        [wide(v >> 10, 5), wide(v >> 5, 5), wide(v, 5), 255]
    } else {
        [
            wide(v >> 8, 4),
            wide(v >> 4, 4),
            wide(v, 4),
            wide(v >> 12, 3),
        ]
    }
}

/// Two bytes: alpha and intensity.
fn ia8(v: u32) -> [u8; 4] {
    let i = v as u8;
    [i, i, i, (v >> 8) as u8]
}

fn unpack(format: u32, (w, h): (u32, u32), data: &[u8], palette: &[u8], kind: u32) -> Vec<u8> {
    let (bw, bh) = block(format);
    let mut out = vec![0; (w * h * 4) as usize];
    let half = |b: &[u8], i: usize| u32::from(b[2 * i]) << 8 | u32::from(b[2 * i + 1]);
    let coloured = |n: usize| {
        if 2 * n + 2 > palette.len() {
            return [0; 4];
        }
        let v = half(palette, n);
        match kind {
            0 => ia8(v),
            1 => rgb565(v),
            _ => rgb5a3(v),
        }
    };
    let bytes = if format == 6 { 64 } else { 32 };
    let across = w.div_ceil(bw);
    for (n, b) in data.chunks_exact(bytes).enumerate() {
        let (bx, by) = (n as u32 % across * bw, n as u32 / across * bh);
        for i in 0..(bw * bh) as usize {
            let (x, y) = (bx + i as u32 % bw, by + i as u32 / bw);
            if x >= w || y >= h {
                continue;
            }
            let nibble = |b: &[u8]| u32::from(b[i / 2] >> (4 - 4 * (i & 1)) & 15);
            let grey = |v: u8| [v; 4];
            let pixel = match format {
                0 => grey(wide(nibble(b), 4)),
                1 => grey(b[i]),
                2 => {
                    let c = wide(u32::from(b[i]), 4);
                    [c, c, c, wide(u32::from(b[i] >> 4), 4)]
                }
                3 => ia8(half(b, i)),
                4 => rgb565(half(b, i)),
                5 => rgb5a3(half(b, i)),
                // Alpha and red of all 16, then green and blue.
                6 => [b[2 * i + 1], b[32 + 2 * i], b[33 + 2 * i], b[2 * i]],
                C4 => coloured(nibble(b) as usize),
                9 => coloured(b[i].into()),
                C14 => coloured((half(b, i) & 0x3fff) as usize),
                14 => compressed(b, i),
                _ => [255, 0, 255, 255],
            };
            let at = ((y * w + x) * 4) as usize;
            out[at..at + 4].copy_from_slice(&pixel);
        }
    }
    out
}

/// Pixel `i` of 8 by 8 in four blocks of 4 by 4: two colours, and for each pixel which of four between them.
fn compressed(b: &[u8], i: usize) -> [u8; 4] {
    let (x, y) = (i % 8, i / 8);
    let b = &b[8 * (x / 4 + y / 4 * 2)..];
    let (first, second) = (
        u32::from(b[0]) << 8 | u32::from(b[1]),
        u32::from(b[2]) << 8 | u32::from(b[3]),
    );
    let (c, d) = (rgb565(first), rgb565(second));
    // (The chip takes 3 and 5 eighths for a third and two.)
    let mix = |m: u32, n: u32| -> [u8; 4] {
        std::array::from_fn(|k| ((u32::from(c[k]) * m + u32::from(d[k]) * n) / (m + n)) as u8)
    };
    match (b[4 + y % 4] >> (6 - 2 * (x % 4)) & 3, first > second) {
        (0, _) => c,
        (1, _) => d,
        (2, true) => mix(5, 3),
        (3, true) => mix(3, 5),
        (2, false) => mix(1, 1),
        _ => {
            let [r, g, b, _] = mix(1, 1);
            [r, g, b, 0]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(p: &[u8], w: usize, x: usize, y: usize) -> [u8; 4] {
        p[(y * w + x) * 4..][..4].try_into().unwrap()
    }

    #[test]
    fn blocks_are_put_side_by_side() {
        // I8: blocks of 8 by 4, each with its number.
        let data: Vec<u8> = (0..4u8).flat_map(|n| [n; 32]).collect();
        let p = unpack(1, (12, 8), &data, &[], 0);
        assert_eq!(pixel(&p, 12, 7, 3), [0; 4]);
        assert_eq!(pixel(&p, 12, 8, 3), [1; 4]);
        assert_eq!(pixel(&p, 12, 0, 4), [2; 4]);
        assert_eq!(pixel(&p, 12, 11, 7), [3; 4]);
    }

    #[test]
    fn colours_of_each_format() {
        let mut rgba = [0; 64];
        (rgba[2], rgba[3], rgba[34], rgba[35]) = (1, 2, 3, 4);
        assert_eq!(
            pixel(&unpack(6, (4, 4), &rgba, &[], 0), 4, 1, 0),
            [2, 3, 4, 1]
        );
        assert_eq!(rgb5a3(0x7f00), [255, 0, 0, 255]);
        assert_eq!(rgb5a3(0x0fff), [255, 255, 255, 0]);
        assert_eq!(rgb565(0x07e0), [0, 255, 0, 255]);
        let palette = [0, 0, 0xf8, 0x00];
        assert_eq!(
            pixel(&unpack(9, (8, 4), &[1; 32], &palette, 1), 8, 0, 0),
            [255, 0, 0, 255]
        );
    }

    #[test]
    fn smaller_pictures() {
        // Two pixels: opaque red, and green that is not seen.
        let levels = smaller((2, 1), vec![200, 0, 0, 255, 0, 255, 0, 0], true);
        assert_eq!(levels[1], [200, 0, 0, 128]);
        let levels = smaller((4, 2), vec![100; 32], false);
        assert_eq!(levels.iter().map(Vec::len).collect::<Vec<_>>(), [32, 8, 4]);
        assert_eq!(levels[2], [100; 4]);
    }

    #[test]
    fn compressed_pixels() {
        let mut b = [0; 32];
        // White and black, the four kinds in the first row of the second block.
        b[8..13].copy_from_slice(&[0xff, 0xff, 0, 0, 0b0001_1011]);
        let row = [4, 5, 6, 7].map(|x| compressed(&b, x)[0]);
        assert_eq!(row, [255, 0, 159, 95]);
        // The other order: the fourth is clear.
        b[8..12].copy_from_slice(&[0, 0, 0xff, 0xff]);
        assert_eq!(compressed(&b, 7)[3], 0);
        assert_eq!(compressed(&b, 6), [127, 127, 127, 255]);
    }

    /// What is packed and unpacked again is the same, as far as the format goes.
    #[test]
    fn packed_and_unpacked() {
        let (width, height) = (10, 9);
        // Colours each format has: all bits of a part the same; intensity is what all three are.
        let colours = |n: u32| [n & 1, n >> 1 & 1, n >> 2 & 1, n >> 3 & 1].map(|b| b as u8 * 255);
        for format in 0..=6 {
            let about = About {
                address: 0,
                width,
                height,
                format,
                levels: 1,
                palette: (0, 0),
            };
            let of = |n: u32| {
                let [r, g, b, a] = colours(n);
                match format {
                    0 | 1 => [r; 4],
                    2 | 3 => [r, r, r, a],
                    4 => [r, g, b, 255],
                    _ => [r, g, b, a],
                }
            };
            let rgba: Vec<u8> = (0..width * height).flat_map(of).collect();
            let data = about.pack(&rgba).concat();
            assert_eq!(data.len(), about.size(0), "{format}");
            assert_eq!(about.unpack(&data, &[]), [rgba], "{format}");
        }
    }
}
