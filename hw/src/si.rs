// SPDX-License-Identifier: MIT
//! The serial interface: the controllers.

use crate::{Log, NEVER};

/// A controller's buttons, as it sends them.
pub mod button {
    pub const LEFT: u16 = 0x0001;
    pub const RIGHT: u16 = 0x0002;
    pub const DOWN: u16 = 0x0004;
    pub const UP: u16 = 0x0008;
    pub const Z: u16 = 0x0010;
    pub const R: u16 = 0x0020;
    pub const L: u16 = 0x0040;
    pub const A: u16 = 0x0100;
    pub const B: u16 = 0x0200;
    pub const X: u16 = 0x0400;
    pub const Y: u16 = 0x0800;
    pub const START: u16 = 0x1000;
}

/// What a controller's parts do. The sticks are 128 in the middle, up and right more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pad {
    pub buttons: u16,
    pub stick: [u8; 2],
    pub c_stick: [u8; 2],
    pub triggers: [u8; 2],
}

impl Default for Pad {
    fn default() -> Self {
        Pad {
            buttons: 0,
            stick: [128; 2],
            c_stick: [128; 2],
            triggers: [0; 2],
        }
    }
}

impl Pad {
    /// Always set in what a controller sends: it knows where its middle is.
    const KNOWS: u16 = 0x0080;

    fn words(&self) -> [u32; 2] {
        let buttons = u32::from(self.buttons | Self::KNOWS) << 16;
        [
            buttons | u32::from(u16::from_be_bytes(self.stick)),
            u32::from_be_bytes([
                self.c_stick[0],
                self.c_stick[1],
                self.triggers[0],
                self.triggers[1],
            ]),
        ]
    }
}

/// The first half of the command for what the controller does.
const ASKED: u32 = 0x40;
/// "A standard controller."
const KIND: u32 = 0x0900_0000;
const TRANSFER: u64 = 40_000;

const POLL: u32 = 0x30;
const CONTROL: u32 = 0x34;
const STATUS: u32 = 0x38;
const BUFFER: u32 = 0x80;

/// The control register's bits: start, done, its mask, an error, an answer read, its mask.
const START: u32 = 1;
const DONE: u32 = 1 << 31;
const DONE_ALLOWED: u32 = 1 << 30;
const FAILED: u32 = 1 << 29;
const READ: u32 = 1 << 28;
const READ_ALLOWED: u32 = 1 << 27;

#[derive(Default)]
pub struct Si {
    pub pads: [Option<Pad>; 4],
    /// Each channel's command and the two words it answered.
    channels: [[u32; 3]; 4],
    poll: u32,
    control: u32,
    /// For each channel a byte, the first at the top: an answer is there (0x20), nobody answers (0x08).
    status: u32,
    buffer: [u32; 32],
    /// 0: nothing is being sent.
    due: u64,
}

const ANSWERED: u32 = 0x20;
const NOBODY: u32 = 0x08;

impl Si {
    pub fn read(&mut self, reg: u32) -> u32 {
        match reg {
            0..0x30 => {
                let (c, word) = (reg as usize / 12, reg as usize / 4 % 3);
                if word > 0 {
                    self.status &= !(ANSWERED << (24 - 8 * c));
                    if self.status & 0x2020_2020 == 0 {
                        self.control &= !READ;
                    }
                }
                self.channels[c][word]
            }
            POLL => self.poll,
            CONTROL => self.control,
            STATUS => self.status,
            BUFFER..0x100 => self.buffer[(reg - BUFFER) as usize / 4],
            _ => 0,
        }
    }

    pub fn write(&mut self, log: &mut Log, reg: u32, v: u32, now: u64) {
        match reg {
            0..0x30 if reg.is_multiple_of(12) => self.channels[reg as usize / 12][0] = v,
            POLL => self.poll = v,
            CONTROL => {
                let kept = self.control & (DONE | READ | FAILED);
                self.control = v & !(DONE | READ | FAILED) | kept & !(v & DONE);
                if v & START != 0 {
                    self.control &= !FAILED;
                    self.transfer(log);
                    self.due = now + TRANSFER;
                }
            }
            // (Errors are cleared by writing ones; "send the commands" is done at once.)
            STATUS => self.status &= !(v & 0x0f0f_0f0f),
            BUFFER..0x100 => self.buffer[(reg - BUFFER) as usize / 4] = v,
            _ => {}
        }
    }

    /// Whether a controller's motor is to turn: the command it is asked with each field says so.
    pub fn rumbles(&self, c: usize) -> bool {
        let command = self.channels[c][0];
        command >> 16 == ASKED && command & 3 == 1
    }

    /// Send what is in the buffer to a channel, and put its answer there.
    fn transfer(&mut self, log: &mut Log) {
        let c = (self.control >> 1 & 3) as usize;
        let shift = 24 - 8 * c;
        self.status &= !(0x0f << shift);
        let Some(pad) = self.pads[c] else {
            self.status |= NOBODY << shift;
            self.control |= FAILED;
            return;
        };
        match self.buffer[0] >> 24 {
            0x00 | 0xff => self.buffer[0] = KIND,
            // Where the middle is: as if the controller were left alone.
            0x41 | 0x42 => {
                let [x, y] = Pad::default().words();
                self.buffer[..3].copy_from_slice(&[x, y, 0]);
            }
            0x40 => self.buffer[..2].copy_from_slice(&pad.words()),
            n => log.once(format!(
                "[si] a controller does not know the command {n:#04x}"
            )),
        }
    }

    /// Once a field the controllers are asked what they do.
    pub fn poll(&mut self) {
        for (c, pad) in self.pads.iter().enumerate() {
            if self.poll & 0x80 >> c == 0 {
                continue;
            }
            let shift = 24 - 8 * c;
            match pad {
                Some(pad) => {
                    self.channels[c][1..].copy_from_slice(&pad.words());
                    self.status = self.status & !(NOBODY << shift) | ANSWERED << shift;
                }
                None => {
                    // (The answer's own error bit.)
                    self.channels[c][1..].copy_from_slice(&[0x8000_0000, 0]);
                    self.status |= (NOBODY | ANSWERED) << shift;
                }
            }
            self.control |= READ;
        }
    }

    pub fn advance(&mut self, now: u64) {
        if self.due != 0 && now >= self.due {
            self.due = 0;
            self.control = self.control & !START | DONE;
        }
    }

    pub fn due(&self) -> u64 {
        if self.due == 0 {
            NEVER
        } else {
            self.due
        }
    }

    pub fn interrupt(&self) -> bool {
        let both = |x| self.control & x == x;
        both(DONE | DONE_ALLOWED) || both(READ | READ_ALLOWED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_controller_answers_and_none_does_not() {
        let mut si = Si::default();
        si.pads[0] = Some(Pad {
            buttons: button::A,
            ..Pad::default()
        });
        let mut log = Log::default();
        for (channel, answer, failed) in [(0, KIND, false), (1, 0, true)] {
            si.write(&mut log, BUFFER, 0, 0);
            si.write(&mut log, CONTROL, START | DONE_ALLOWED | channel << 1, 0);
            assert!(!si.interrupt());
            si.advance(si.due());
            assert!(si.interrupt());
            assert_eq!(si.read(BUFFER), answer);
            assert_eq!(si.read(CONTROL) & FAILED != 0, failed);
            si.write(&mut log, CONTROL, DONE, 0);
            assert!(!si.interrupt());
        }
        assert!(!si.rumbles(0));
        for (command, rumbles) in [(0x0040_0301, true), (0x0040_0302, false)] {
            si.write(&mut log, 0, command, 0);
            assert_eq!(si.rumbles(0), rumbles);
        }
        si.write(&mut log, POLL, 0x80, 0);
        si.poll();
        assert_eq!(si.read(STATUS) >> 24, ANSWERED);
        assert_eq!(si.read(4), 0x0180_8080);
        assert_eq!(si.read(STATUS) >> 24, 0);
    }
}
