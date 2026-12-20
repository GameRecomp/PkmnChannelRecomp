// SPDX-License-Identifier: MIT
//! The graphics chip's command processor: it takes the commands out of memory and divides them into
//! what they are. Registers are kept in [`State`]; what is to be drawn goes to a [`Drawer`], if there is one. What
//! the game waits for (tokens, "all is drawn") is answered as soon as it is read.

use rc_runtime::{physical, Ram};
use std::collections::BTreeMap;
use std::ops::Range;

/// Control register of the command processor: read commands; stop at the breakpoint; its interrupt.
const READING: u16 = 1;
const BREAKPOINT: u16 = 1 << 1;
const LINKED: u16 = 1 << 4;
const BREAK_ALLOWED: u16 = 1 << 5;
/// Its status: nothing to read, nothing to do, stopped at the breakpoint.
const IDLE: u16 = 1 << 2 | 1 << 3;
const STOPPED: u16 = 1 << 4;

/// The pixel engine's interrupts: allowed, and there.
const TOKEN_ALLOWED: u16 = 1;
const FINISH_ALLOWED: u16 = 1 << 1;
const TOKEN: u16 = 1 << 2;
const FINISH: u16 = 1 << 3;

/// What was counted since the last time somebody looked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub draws: u32,
    pub vertices: u32,
    /// Pictures copied to where the screen shows them, and to textures.
    pub shown: u32,
    pub copied: u32,
}

/// Words in the transform unit, its registers behind its memory.
pub const XF: usize = 0x1058;

/// The registers everything is drawn by.
pub struct State {
    /// The rasteriser's, the TEV's and the pixel engine's.
    pub bp: [u32; 256],
    /// The TEV's colours (the last one's result, then three to keep things in) and constants: red, green,
    /// blue, alpha.
    pub colours: [[i32; 4]; 4],
    pub constants: [[i32; 4]; 4],
    /// The command processor's own: matrix indices, vertex formats, arrays.
    pub cp: [u32; 256],
    /// The transform unit's memory and registers.
    pub xf: Box<[u32; XF]>,
    /// The upper half of the texture memory, where the palettes are.
    pub palettes: Vec<u8>,
    /// Counted up whenever something changes that is not a vertex' business: all but the matrices, the lights and the
    /// vertex formats.
    pub version: u64,
    /// Counted up when the transform unit's memory changes: its matrices for places and normals; all the rest of it.
    pub moved: [u64; 2],
    /// Where in memory the files are that somebody wants to know the draws of.
    pub loaded: Vec<(Range<u32>, Flat)>,
}

/// What a flat model is for, whose file is watched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flat {
    /// It covers the picture from one side to the other.
    Covers,
    /// The balls of the wipe, which wait beside the picture, and what they draw along.
    Rolls,
}

/// The words of the matrices for places and normals end here.
const MATRICES: usize = 0x460;

impl State {
    fn set_xf(&mut self, at: usize, v: u32) {
        if let Some(x) = self.xf.get_mut(at).filter(|x| **x != v) {
            *x = v;
            self.moved[usize::from(at >= MATRICES)] += 1;
        }
    }
}

impl Default for State {
    fn default() -> Self {
        let mut bp = [0; 256];
        // All bits of the next register are meant.
        bp[0xfe] = 0x00ff_ffff;
        State {
            bp,
            colours: [[0; 4]; 4],
            constants: [[0; 4]; 4],
            cp: [0; 256],
            xf: Box::new([0; XF]),
            palettes: vec![0; 512 << 10],
            version: 0,
            moved: [0; 2],
            loaded: Vec::new(),
        }
    }
}

/// The address in a register of the chip's, which counts in 32 bytes. It has no more lines than for 64 MiB,
/// and the game leaves other bits above them.
pub const fn address(register: u32) -> u32 {
    (register & 0x1f_ffff) << 5
}

/// Vertices as they are in the commands.
pub struct Draw<'a> {
    /// Quads, triangles, a strip, a fan, lines, a strip of them, points: 0x80, 0x90, 0x98, 0xa0, 0xa8, 0xb0, 0xb8.
    pub primitive: u8,
    /// Which of the eight vertex formats.
    pub format: usize,
    pub count: usize,
    pub bytes: &'a [u8],
}

/// Who makes pictures of it.
pub trait Drawer {
    fn draw(&mut self, ram: &Ram, state: &State, what: Draw<'_>);
    /// What is drawn goes to a texture or to the screen's picture, as the command's value says.
    fn copy(&mut self, ram: &Ram, state: &State, control: u32);
    /// Textures in memory may be others now.
    fn changed(&mut self);
    /// A field begins, and the screen shows the picture at this address.
    fn field(&mut self, address: u32);
    /// The game waits until everything is drawn: what it may look at then has to be in memory. How many copies that were.
    fn awaited(&mut self) -> u32;
    /// Whether all of that is in memory now. Where nobody can wait for it, the game does: it is told later that everything is
    /// drawn.
    fn arrived(&mut self, ram: &Ram) -> bool;
    /// Come back when everything is drawn.
    fn finish(&mut self);
}

pub struct Gx {
    pub state: State,
    pub drawer: Option<Box<dyn Drawer>>,
    pub counts: Counts,
    /// What was used that games seldom do, and how often: for who looks what a scene needs.
    pub seldom: BTreeMap<&'static str, u32>,
    control: u16,
    stopped: bool,
    regs: [u16; 0x40],
    pixel: [u16; 8],
    /// The game waits until everything is drawn.
    waits: bool,
    token: u16,
    /// The bytes of a command that is not whole yet.
    begun: Vec<u8>,
    /// How long that must at least be, if it is known.
    needed: usize,
    pub failure: Option<String>,
}

impl Default for Gx {
    fn default() -> Self {
        Gx {
            state: State::default(),
            drawer: None,
            counts: Counts::default(),
            seldom: BTreeMap::new(),
            control: 0,
            stopped: false,
            regs: [0; 0x40],
            pixel: [0; 8],
            waits: false,
            token: 0,
            begun: Vec::new(),
            needed: 0,
            failure: None,
        }
    }
}

/// The places in the command processor's registers: pairs of halves, the lower one first.
const BASE: usize = 0x20;
const END: usize = 0x24;
const DISTANCE: usize = 0x30;
const WRITTEN: usize = 0x34;
const READ: usize = 0x38;
const BREAK: usize = 0x3c;

impl Gx {
    /// Where it stands, in a line for the developer.
    pub fn state(&self) -> String {
        format!(
            "control {:#06x}{}, {} bytes to read from {:#x}, written to {:#x}, ring {:#x} to {:#x}; {} bytes of a command: {:02x?}",
            self.control,
            if self.stopped { " (stopped)" } else { "" },
            self.pair(DISTANCE),
            self.pair(READ),
            self.pair(WRITTEN),
            self.pair(BASE),
            self.pair(END),
            self.begun.len(),
            &self.begun[..self.begun.len().min(16)],
        )
    }

    fn pair(&self, at: usize) -> u32 {
        u32::from(self.regs[at / 2]) | u32::from(self.regs[at / 2 + 1]) << 16
    }

    /// A place in the ring: the block of 32 bytes it is in. (The game gives the end as the last word's address.)
    fn place(&self, at: usize) -> u32 {
        self.pair(at) & 0x3fff_ffe0
    }

    fn set_pair(&mut self, at: usize, v: u32) {
        self.regs[at / 2] = v as u16;
        self.regs[at / 2 + 1] = (v >> 16) as u16;
    }

    pub fn read_commands(&mut self, reg: u32) -> u16 {
        match reg {
            0x00 => IDLE | if self.stopped { STOPPED } else { 0 },
            0x02 => self.control,
            _ => self.regs.get(reg as usize / 2).copied().unwrap_or(0),
        }
    }

    pub fn write_commands(&mut self, ram: &Ram, reg: u32, v: u16) {
        match reg {
            0x02 => {
                self.control = v;
                if v & BREAKPOINT == 0 {
                    self.stopped = false;
                }
                self.consume(ram);
            }
            0x04 => {}
            _ => {
                if let Some(place) = self.regs.get_mut(reg as usize / 2) {
                    *place = v;
                }
            }
        }
    }

    pub fn read_pixels(&mut self, reg: u32) -> u16 {
        match reg {
            0x0e => self.token,
            _ => self.pixel.get(reg as usize / 2).copied().unwrap_or(0),
        }
    }

    pub fn write_pixels(&mut self, reg: u32, v: u16) {
        match reg {
            // (The interrupts are cleared by writing ones.)
            0x0a => {
                let there = self.pixel[5] & (TOKEN | FINISH) & !v;
                self.pixel[5] = v & (TOKEN_ALLOWED | FINISH_ALLOWED) | there;
            }
            0..0x0e => self.pixel[reg as usize / 2] = v,
            _ => {}
        }
    }

    pub fn token_interrupt(&self) -> bool {
        self.pixel[5] & (TOKEN | TOKEN_ALLOWED) == TOKEN | TOKEN_ALLOWED
    }

    /// Tell the game that everything is drawn, if it waits for that and it is so.
    pub fn look(&mut self, ram: &Ram) {
        if self.waits && self.drawer.as_mut().is_none_or(|d| d.arrived(ram)) {
            self.waits = false;
            self.pixel[5] |= FINISH;
        }
    }

    pub fn finish_interrupt(&self) -> bool {
        self.pixel[5] & (FINISH | FINISH_ALLOWED) == FINISH | FINISH_ALLOWED
    }

    pub fn command_interrupt(&self) -> bool {
        self.stopped && self.control & BREAK_ALLOWED != 0
    }

    /// The processor's pipe put a block of 32 bytes into memory, into the ring from `ring.0` to `ring.1`.
    pub fn written(&mut self, ram: &Ram, at: u32, ring: (u32, u32)) {
        // It is ours if the two are told to share the ring.
        if self.control & LINKED == 0 || self.place(BASE) != ring.0 {
            return;
        }
        let next = if at == ring.1 { ring.0 } else { at + 32 };
        self.set_pair(WRITTEN, next);
        self.set_pair(DISTANCE, self.pair(DISTANCE) + 32);
        self.consume(ram);
    }

    /// Read and do what is in the ring.
    fn consume(&mut self, ram: &Ram) {
        while self.control & READING != 0 && self.pair(DISTANCE) >= 32 && !self.stopped {
            let at = self.place(READ);
            if self.control & BREAKPOINT != 0 && at == self.place(BREAK) {
                self.stopped = true;
                return;
            }
            let mut block = [0; 32];
            ram.read(at, &mut block);
            let next = if at == self.place(END) {
                self.place(BASE)
            } else {
                at + 32
            };
            self.set_pair(READ, next);
            self.set_pair(DISTANCE, self.pair(DISTANCE) - 32);
            let mut bytes = std::mem::take(&mut self.begun);
            bytes.extend(block);
            // A long command that is not whole yet need not be looked at again for each block of it.
            if bytes.len() < self.needed {
                self.begun = bytes;
                continue;
            }
            self.needed = 0;
            let done = self.run(ram, &bytes, false);
            bytes.drain(..done);
            self.begun = bytes;
        }
    }

    /// Do the whole commands in `bytes`: how many bytes they are.
    fn run(&mut self, ram: &Ram, bytes: &[u8], in_list: bool) -> usize {
        let mut at = 0;
        while at < bytes.len() && self.failure.is_none() {
            let Some(size) = self.command(ram, &bytes[at..], in_list) else {
                break;
            };
            at += size;
        }
        at
    }

    /// Do the command at the begin of `b`: its size; none if it is not whole.
    fn command(&mut self, ram: &Ram, b: &[u8], in_list: bool) -> Option<usize> {
        let half = |at: usize| Some(u32::from(*b.get(at)?) << 8 | u32::from(*b.get(at + 1)?));
        let word = |at: usize| Some(half(at)? << 16 | half(at + 2)?);
        Some(match b[0] {
            // Nothing; forget the vertices that were kept.
            0x00 | 0x48 => 1,
            0x08 => {
                let v = word(2)?;
                self.state.cp[usize::from(b[1])] = v;
                6
            }
            0x10 => {
                let (count, to) = (half(1)? as usize + 1, half(3)? as usize);
                if b.len() < 5 + 4 * count {
                    return None;
                }
                for i in 0..count {
                    let v = word(5 + 4 * i)?;
                    self.state.set_xf(to + i, v);
                }
                5 + 4 * count
            }
            // Matrices and lights out of one of four arrays.
            0x20 | 0x28 | 0x30 | 0x38 => {
                let v = word(1)?;
                let array = 12 + usize::from(b[0] >> 3 & 3);
                let (index, count, to) = (v >> 16, (v >> 12 & 15) + 1, v & 0xfff);
                let from = self.state.cp[0xa0 + array] + index * self.state.cp[0xb0 + array];
                for i in 0..count {
                    let v = ram.word(physical(from + 4 * i));
                    self.state.set_xf((to + i) as usize, v);
                }
                5
            }
            0x40 => {
                let (from, size) = (word(1)?, word(5)?);
                if in_list {
                    self.failure = Some("a list of graphics commands calls another".into());
                    return None;
                }
                let mut list = vec![0; (size & 0x00ff_ffe0) as usize];
                ram.read(physical(from), &mut list);
                self.run(ram, &list, true);
                9
            }
            0x61 => {
                let v = word(1)?;
                self.pixel_register(ram, (v >> 24) as usize, v & 0x00ff_ffff);
                5
            }
            0x80..=0xbf => {
                let count = half(1)?;
                let size =
                    3 + (count * vertex_size(&self.state.cp, usize::from(b[0] & 7))) as usize;
                if b.len() < size {
                    self.needed = size;
                    return None;
                }
                self.counts.draws += 1;
                self.counts.vertices += count;
                self.notice();
                if let Some(d) = self.drawer.as_mut().filter(|_| count > 0) {
                    let what = Draw {
                        primitive: b[0] & 0xf8,
                        format: usize::from(b[0] & 7),
                        count: count as usize,
                        bytes: &b[3..size],
                    };
                    d.draw(ram, &self.state, what);
                }
                size
            }
            n => {
                self.failure = Some(format!("{n:#04x} is no graphics command"));
                return None;
            }
        })
    }

    fn pixel_register(&mut self, ram: &Ram, n: usize, v: u32) {
        // (0xfe says which bits of the next one are meant.)
        let mask = std::mem::replace(&mut self.state.bp[0xfe], 0x00ff_ffff);
        let before = self.state.bp[n];
        self.state.bp[n] = if n == 0xfe {
            v
        } else {
            self.state.bp[n] & !mask | v & mask
        };
        let v = self.state.bp[n];
        // (The colours share their registers with the constants, palettes come from memory: those always count.)
        if v != before || matches!(n, 0xe0..=0xe7 | 0x65) {
            self.state.version += 1;
        }
        match n {
            // (The colours and the constants have the same numbers: a bit tells them apart.)
            0xe0..=0xe7 => {
                let i = (n - 0xe0) / 2;
                let to = if v >> 23 != 0 {
                    &mut self.state.constants[i]
                } else {
                    &mut self.state.colours[i]
                };
                let signed = |v: u32| (v << 21) as i32 >> 21;
                let places = if n & 1 == 0 { [0, 3] } else { [2, 1] };
                to[places[0]] = signed(v);
                to[places[1]] = signed(v >> 12);
            }
            0x65 => {
                let from = address(self.state.bp[0x64]);
                let to = (v as usize & 0x3ff) << 9;
                let size = ((v >> 10 & 0x7ff) as usize) << 5;
                let end = (to + size).min(self.state.palettes.len());
                ram.read(from, &mut self.state.palettes[to..end]);
            }
            0x66 => {
                if let Some(d) = &mut self.drawer {
                    d.changed();
                }
            }
            0x45 if v & 2 != 0 => {
                let read = self.drawer.as_mut().map_or(0, |d| d.awaited());
                if read > 0 {
                    *self.seldom.entry("copies for the game itself").or_default() += read;
                }
                self.waits = true;
                self.look(ram);
            }
            0x47 => self.token = v as u16,
            0x48 => {
                self.token = v as u16;
                self.pixel[5] |= TOKEN;
            }
            0x52 if v & 1 << 14 != 0 => {
                self.counts.shown += 1;
                match &mut self.drawer {
                    Some(d) => d.copy(ram, &self.state, v),
                    None => self.show(ram),
                }
            }
            0x52 => {
                self.counts.copied += 1;
                if self.state.bp[0x43] & 7 == 3 {
                    *self.seldom.entry("copies of depth").or_default() += 1;
                }
                if let Some(d) = &mut self.drawer {
                    d.copy(ram, &self.state, v);
                }
            }
            _ => {}
        }
    }

    /// Look whether a draw uses something that is seldom used.
    fn notice(&mut self) {
        let bp = &self.state.bp;
        let stages = (bp[0] >> 10 & 15) as usize + 1;
        for (what, used) in [
            ("fog", bp[0xf1] >> 21 & 7 != 0),
            (
                "indirect textures",
                bp[0] >> 16 & 7 != 0 && bp[0x10..0x10 + stages].iter().any(|s| *s != 0),
            ),
            ("depth from a texture", bp[0xf5] >> 2 & 3 != 0),
            ("a constant alpha", bp[0x42] & 0x100 != 0),
            (
                "logical operations",
                bp[0x41] & 3 == 2 && !matches!(bp[0x41] >> 12 & 15, 0 | 3 | 5),
            ),
        ] {
            if used {
                *self.seldom.entry(what).or_default() += 1;
            }
        }
    }

    /// Without a drawer: all of the screen's picture has the colour that pictures are cleared with.
    fn show(&mut self, ram: &Ram) {
        let (red, green_blue) = (self.state.bp[0x4f] & 0xff, self.state.bp[0x50]);
        let [r, g, b] = [red, green_blue >> 8 & 0xff, green_blue & 0xff].map(|c| c as f32);
        // (BT.601, as the screen has it.)
        let y = 16.0 + 0.257 * r + 0.504 * g + 0.098 * b;
        let u = 128.0 - 0.148 * r - 0.291 * g + 0.439 * b;
        let v = 128.0 + 0.439 * r - 0.368 * g - 0.071 * b;
        let to = address(self.state.bp[0x4b]);
        let stride = (self.state.bp[0x4d] & 0x3ff) << 5;
        let size = self.state.bp[0x4a];
        let (width, height) = ((size & 0x3ff) + 1, (size >> 10 & 0x3ff) + 1);
        let line = [y as u8, u as u8, y as u8, v as u8].repeat(width as usize / 2);
        for i in 0..height {
            ram.write(to + i * stride, &line);
        }
    }
}

/// How many bytes a vertex of format `n` has in the commands.
pub fn vertex_size(cp: &[u32; 256], n: usize) -> u32 {
    let (low, high) = (cp[0x50], cp[0x60]);
    let [a, b, c] = [cp[0x70 + n], cp[0x80 + n], cp[0x90 + n]];
    // How an attribute is there: not at all, itself, or the number (one byte or two) of one in an array.
    let part = |how: u32, size: u32| match how & 3 {
        0 => 0,
        1 => size,
        n => n - 1,
    };
    let number = |kind: u32| [1, 1, 2, 2, 4, 4, 4, 4][(kind & 7) as usize];
    // A byte for each matrix' number.
    let mut size = (low & 0x1ff).count_ones();
    size += part(low >> 9, (2 + (a & 1)) * number(a >> 1));
    let normal = low >> 11 & 3;
    let one = 3 * number(a >> 10);
    size += match (a >> 9 & 1, a >> 31) {
        (0, _) => part(normal, one),
        // Three of them, in an array with one number or with three.
        (_, 1) if normal > 1 => 3 * part(normal, one),
        _ => part(normal, 3 * one),
    };
    let colour = |kind: u32| [2, 3, 4, 2, 3, 4, 4, 4][(kind & 7) as usize];
    size += part(low >> 13, colour(a >> 14));
    size += part(low >> 15, colour(a >> 18));
    let texture = [
        (a >> 21 & 1, a >> 22),
        (b & 1, b >> 1),
        (b >> 9 & 1, b >> 10),
        (b >> 18 & 1, b >> 19),
        (b >> 27 & 1, b >> 28),
        (c >> 5 & 1, c >> 6),
        (c >> 14 & 1, c >> 15),
        (c >> 23 & 1, c >> 24),
    ];
    for (i, (two, kind)) in texture.into_iter().enumerate() {
        size += part(high >> (2 * i), (1 + two) * number(kind));
    }
    size
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ring of 64 bytes at 0x1000, and the commands written into it as the pipe does.
    fn send(g: &mut Gx, ram: &Ram, mut commands: Vec<u8>) {
        commands.resize(commands.len().next_multiple_of(32), 0);
        for block in commands.chunks(32) {
            let at = g.pair(WRITTEN);
            ram.write(at, block);
            g.written(ram, at, (0x1000, 0x1020));
        }
    }

    fn started() -> (Gx, Ram) {
        let (mut g, ram) = (Gx::default(), Ram::default());
        for (at, v) in [
            (BASE, 0x1000),
            (END, 0x103c),
            (WRITTEN, 0x1000),
            (READ, 0x1000),
        ] {
            g.set_pair(at, v);
        }
        g.write_commands(&ram, 0x02, READING | LINKED);
        (g, ram)
    }

    #[test]
    fn commands_over_the_blocks_borders() {
        let (mut g, ram) = started();
        let mut c = Vec::new();
        // Vertices: a position of three singles and a colour of four bytes.
        for (reg, v) in [(0x50, 1u32 << 9 | 1 << 13), (0x70, 1 | 4 << 1 | 5 << 14)] {
            c.extend([0x08, reg]);
            c.extend(v.to_be_bytes());
        }
        c.extend([0x80, 0, 4]);
        c.extend([0x55; 64]);
        c.extend([0x61, 0x45, 0, 0, 2, 0x61, 0x47, 0, 0x12, 0x34]);
        send(&mut g, &ram, c);
        assert_eq!(g.failure, None);
        assert_eq!((g.counts.draws, g.counts.vertices), (1, 4));
        assert_eq!(g.read_pixels(0x0e), 0x1234);
        assert!(!g.finish_interrupt());
        g.write_pixels(0x0a, FINISH_ALLOWED);
        assert!(g.finish_interrupt());
        g.write_pixels(0x0a, FINISH_ALLOWED | FINISH);
        assert!(!g.finish_interrupt());
        assert_eq!(g.pair(DISTANCE), 0);
    }

    #[test]
    fn lists_and_masks() {
        let (mut g, ram) = started();
        ram.write(
            0x2000,
            &[
                0x61, 0xfe, 0, 0, 0xf0, 0x61, 0x10, 0, 0, 0xab, 0x61, 0x11, 0, 0, 0xcd,
            ],
        );
        send(&mut g, &ram, vec![0x40, 0x80, 0, 0x20, 0, 0, 0, 0, 32]);
        assert_eq!((g.state.bp[0x10], g.state.bp[0x11]), (0xa0, 0xcd));
    }

    #[test]
    fn what_is_no_command_is_told() {
        let (mut g, ram) = started();
        send(&mut g, &ram, vec![0x77]);
        assert!(g.failure.is_some());
    }
}
