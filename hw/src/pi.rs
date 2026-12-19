// SPDX-License-Identifier: MIT
//! The processor interface: which interrupts there are and which are let through, and where in memory the
//! blocks from the graphics pipe go.

use rc_runtime::BLOCK;

/// The last of the console's graphics chips.
const REVISION: u32 = 0x2465_00b1;
/// "The reset button is not pressed."
const NO_RESET: u32 = 1 << 16;

#[derive(Default)]
pub struct Pi {
    pub mask: u32,
    base: u32,
    end: u32,
    to: u32,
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

    /// The ring's first and last block.
    pub fn ring(&self) -> (u32, u32) {
        (self.base, self.end)
    }

    /// Where the next block goes.
    pub fn next(&mut self) -> u32 {
        let to = self.to;
        self.to = if to == self.end {
            self.base
        } else {
            to + BLOCK as u32
        };
        to
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_goes_around() {
        let mut p = Pi::default();
        p.write(0x0c, 0x1000);
        p.write(0x10, 0x103c);
        p.write(0x14, 0x1000);
        assert_eq!([0; 3].map(|_| p.next()), [0x1000, 0x1020, 0x1000]);
    }
}
