// SPDX-License-Identifier: MIT
//! The processor interface: which interrupts there are and which are let through, and the pipe the
//! processor writes graphics commands into, which puts them into memory 32 bytes at a time.

/// The last of the console's graphics chips.
const REVISION: u32 = 0x2465_00b1;
/// "The reset button is not pressed."
const NO_RESET: u32 = 1 << 16;
pub const BLOCK: usize = 32;

#[derive(Default)]
pub struct Pi {
    pub mask: u32,
    base: u32,
    end: u32,
    to: u32,
    /// What was written and is no whole block yet.
    waiting: Vec<u8>,
}

impl Pi {
    pub fn read(&mut self, reg: u32, causes: u32) -> u32 {
        match reg {
            0x00 => causes | NO_RESET,
            0x04 => self.mask,
            0x0c => self.base,
            0x10 => self.end,
            0x14 => self.to,
            0x2c => REVISION,
            _ => 0,
        }
    }

    pub fn write(&mut self, reg: u32, v: u32) {
        match reg {
            0x04 => self.mask = v,
            0x0c => self.base = v & 0x3fff_ffe0,
            0x10 => self.end = v & 0x3fff_ffe0,
            0x14 => self.to = v & 0x3fff_ffe0,
            _ => {}
        }
    }

    pub fn wraps_to(&self) -> (u32, u32) {
        (self.base, self.end)
    }

    /// Bytes come into the pipe: the blocks that are whole now, and where they go.
    pub fn gather(&mut self, bytes: &[u8]) -> Option<(u32, [u8; BLOCK])> {
        self.waiting.extend(bytes);
        if self.waiting.len() < BLOCK {
            return None;
        }
        let mut block = [0; BLOCK];
        block.copy_from_slice(&self.waiting[..BLOCK]);
        self.waiting.drain(..BLOCK);
        let to = self.to;
        // (The end is the last block's address.)
        self.to = if to == self.end {
            self.base
        } else {
            to + BLOCK as u32
        };
        Some((to, block))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pipe_goes_around() {
        let mut p = Pi::default();
        p.write(0x0c, 0x1000);
        p.write(0x10, 0x1020);
        p.write(0x14, 0x1000);
        let mut places = Vec::new();
        for i in 0..24u32 {
            places.extend(p.gather(&i.to_be_bytes()).map(|b| (b.0, b.1[3])));
        }
        assert_eq!(places, [(0x1000, 0), (0x1020, 8), (0x1000, 16)]);
    }
}
