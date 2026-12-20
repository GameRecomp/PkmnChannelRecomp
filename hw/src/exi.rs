// SPDX-License-Identifier: MIT
//! The expansion interface: the chip with the clock and the settings, and the slots for memory cards, of
//! which the second is empty.

use crate::card::Card;
use crate::{Log, NEVER};
use rc_runtime::{Ram, CLOCK};

/// A channel's registers: status, address, length, control, data.
const REGS: u32 = 5;

/// The status' bits; an interrupt's mask is the bit before it.
const EXTERNAL: u32 = 1 << 1;
const DONE: u32 = 1 << 3;
const INSERTED: u32 = 1 << 11;
const FLAGS: u32 = EXTERNAL | DONE | INSERTED;
/// "A device is in the slot."
const THERE: u32 = 1 << 12;

#[derive(Default)]
pub struct Exi {
    channels: [[u32; REGS as usize]; 3],
    chip: Chip,
    /// In the first slot.
    pub card: Option<Card>,
}

/// Bytes of the settings the console keeps.
pub const SETTINGS: usize = 64;

/// The chip on the first channel: which of its parts was asked for, and where it is in it.
struct Chip {
    command: Option<u32>,
    at: usize,
    settings: [u8; SETTINGS],
    /// The game has written to them since somebody asked last.
    changed: bool,
    /// Seconds since 2000 when the console was started.
    clock: u32,
    now: u64,
    /// A line for the developer, sent letter by letter.
    line: Vec<u8>,
}

impl Default for Chip {
    fn default() -> Self {
        let mut chip = Chip {
            command: None,
            at: 0,
            settings: [0; SETTINGS],
            changed: false,
            clock: 0,
            now: 0,
            line: Vec::new(),
        };
        // Set up once already, with stereo sound.
        chip.settings[0x13] = 0x08 | 0x04;
        // Of the two ways a PAL game may show its pictures the one with 60 a second, which every screen can do today.
        chip.settings[0x11] = 0x40;
        // The checksums of the two cards' numbers, which are all zeros.
        chip.settings[0x3a..0x3c].fill(0xff);
        chip.seal();
        chip
    }
}

impl Chip {
    /// The settings' two checksums.
    fn seal(&mut self) {
        let words = self.settings[0x0c..0x14].as_chunks::<2>().0;
        let (mut sum, mut inverse) = (0u16, 0u16);
        for w in words {
            let v = u16::from_be_bytes(*w);
            sum = sum.wrapping_add(v);
            inverse = inverse.wrapping_add(!v);
        }
        self.settings[..2].copy_from_slice(&sum.to_be_bytes());
        self.settings[2..4].copy_from_slice(&inverse.to_be_bytes());
    }

    /// Bytes to it and from it at the same time.
    fn transfer(&mut self, log: &mut Log, data: &mut [u8], write: bool) {
        let Some(command) = self.command else {
            // The first word says what is wanted.
            let mut word = [0; 4];
            let n = data.len().min(4);
            word[..n].copy_from_slice(&data[..n]);
            self.command = Some(u32::from_be_bytes(word));
            self.at = 0;
            return;
        };
        let place = command & 0x7fff_ffff;
        for b in data {
            match place {
                0x2000_0000 => {
                    let passed = (self.now / CLOCK) as u32;
                    let mut clock = self.clock.wrapping_add(passed).to_be_bytes();
                    let c = &mut clock[self.at & 3];
                    if write {
                        *c = *b;
                        self.clock = u32::from_be_bytes(clock).wrapping_sub(passed);
                    } else {
                        *b = *c;
                    }
                }
                0x2000_0100..0x2000_1100 => {
                    let at = ((place - 0x2000_0100) >> 6) as usize + self.at;
                    match self.settings.get_mut(at) {
                        Some(s) if write => {
                            self.changed |= *s != *b;
                            *s = *b;
                        }
                        Some(s) => *b = *s,
                        None => {}
                    }
                }
                0x2001_0000 if write => {
                    if matches!(*b, b'\r' | b'\n') {
                        let line = String::from_utf8_lossy(&self.line).into_owned();
                        log.say(|| format!("[game] {line}"));
                        self.line.clear();
                    } else if *b != 0 {
                        self.line.push(*b);
                    }
                }
                _ => {
                    log.once(format!("[exi] the chip has nothing at {command:#010x}"));
                    *b = 0;
                }
            }
            self.at += 1;
        }
    }
}

impl Exi {
    pub fn set_language(&mut self, language: u8) {
        self.chip.settings[0x12] = language;
        self.chip.seal();
    }

    /// The settings as they were kept; false: they are none, and it stays as it was.
    pub fn set_settings(&mut self, kept: &[u8]) -> bool {
        let Ok(kept) = <[u8; SETTINGS]>::try_from(kept) else {
            return false;
        };
        let before = std::mem::replace(&mut self.chip.settings, kept);
        self.chip.seal();
        // (The sums are right if nothing is changed by making them.)
        let whole = self.chip.settings == kept;
        if !whole {
            self.chip.settings = before;
        }
        whole
    }

    /// What the chip keeps about the first slot's card: a card's head is made with it.
    pub fn slot(&self) -> [u8; 12] {
        std::array::from_fn(|i| self.chip.settings[0x14 + i])
    }

    /// The settings, if the game has changed them since the last time.
    pub fn settings_changed(&mut self) -> Option<&[u8]> {
        std::mem::take(&mut self.chip.changed).then_some(&self.chip.settings)
    }

    /// What the clock says at the start: seconds since 2000.
    pub fn set_clock(&mut self, seconds: u32) {
        self.chip.clock = seconds;
    }

    pub fn read(&self, reg: u32) -> u32 {
        let (c, r) = ((reg / 4 / REGS) as usize, (reg / 4 % REGS) as usize);
        let there = if reg == 0 && self.card.is_some() {
            THERE
        } else {
            0
        };
        self.channels.get(c).map_or(0, |c| c[r]) | there
    }

    pub fn write(&mut self, ram: &Ram, log: &mut Log, reg: u32, v: u32, now: u64) {
        self.chip.now = now;
        let (c, r) = ((reg / 4 / REGS) as usize, (reg / 4 % REGS) as usize);
        let Some(channel) = self.channels.get_mut(c) else {
            return;
        };
        if r != 0 {
            channel[r] = v;
            if r == 3 && v & 1 != 0 {
                self.transfer(ram, log, c);
            }
            return;
        }
        let old = channel[0];
        channel[0] = v & !(FLAGS | THERE) | old & FLAGS & !v;
        // Another device is chosen, or none: what was begun is over.
        if c == 0 && (old ^ v) & 0x380 != 0 {
            self.chip.command = None;
            if let Some(card) = self.card.as_mut().filter(|_| old & 0x80 != 0) {
                card.deselect(now);
            }
        }
    }

    fn transfer(&mut self, ram: &Ram, log: &mut Log, c: usize) {
        let [status, to, length, control, data] = self.channels[c];
        let write = control >> 2 & 3 != 0;
        let dma = control & 2 != 0;
        let size = if dma {
            length as usize
        } else {
            (control >> 4 & 3) as usize + 1
        };
        let mut bytes = vec![0; size];
        let to = to & 0x3fff_ffe0;
        if dma && write {
            ram.read(to, &mut bytes);
        } else if !dma {
            bytes.copy_from_slice(&data.to_be_bytes()[..size]);
        }
        match (c, status >> 7 & 7) {
            (0, 2) => self.chip.transfer(log, &mut bytes, write),
            (0, 1) if self.card.is_some() => {
                let card = self.card.as_mut().expect("just seen");
                if write {
                    card.write(&bytes);
                } else {
                    card.read(&mut bytes);
                }
            }
            // Nobody there: the line is high.
            _ => bytes.fill(0xff),
        }
        let channel = &mut self.channels[c];
        if dma && !write {
            ram.write(to, &bytes);
        } else if !dma && control >> 2 & 3 != 1 {
            let mut word = [0; 4];
            word[..size].copy_from_slice(&bytes);
            channel[4] = u32::from_be_bytes(word);
        }
        channel[3] &= !1;
        channel[0] |= DONE;
    }

    pub fn advance(&mut self, now: u64) {
        if self.card.as_mut().is_some_and(|c| c.advance(now)) {
            self.channels[0][0] |= EXTERNAL;
        }
    }

    pub fn due(&self) -> u64 {
        self.card.as_ref().and_then(|c| c.due).unwrap_or(NEVER)
    }

    pub fn interrupt(&self) -> bool {
        self.channels.iter().any(|c| c[0] & c[0] << 1 & FLAGS != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_are_read_whole() {
        let (mut exi, ram, mut log) = (Exi::default(), Ram::default(), Log::default());
        exi.set_language(1);
        exi.write(&ram, &mut log, 0x00, 2 << 7, 0);
        exi.write(&ram, &mut log, 0x10, 0x2000_0100, 0);
        exi.write(&ram, &mut log, 0x0c, 3 << 4 | 1 << 2 | 1, 0);
        exi.write(&ram, &mut log, 0x04, 0x1000, 0);
        exi.write(&ram, &mut log, 0x08, 64, 0);
        exi.write(&ram, &mut log, 0x0c, 2 | 1, 0);
        assert_eq!(ram.number(0x1012, 1), 1);
        let sum = (0x100c..0x1014)
            .step_by(2)
            .fold(0, |s, a| s + ram.number(a, 2));
        assert_eq!(ram.number(0x1000, 2), sum);
        assert_eq!(exi.read(0) & DONE, DONE);
        assert!(exi.settings_changed().is_none());
    }

    #[test]
    fn settings_are_kept_if_they_are_whole() {
        let (mut exi, ram, mut log) = (Exi::default(), Ram::default(), Log::default());
        // One sound for both sides instead of two, as the game writes it.
        let mut new = exi.chip.settings;
        new[0x13] &= !4;
        ram.write(0x1000, &new);
        exi.write(&ram, &mut log, 0x00, 2 << 7, 0);
        exi.write(&ram, &mut log, 0x10, 0xa000_0100, 0);
        exi.write(&ram, &mut log, 0x0c, 3 << 4 | 1 << 2 | 1, 0);
        exi.write(&ram, &mut log, 0x04, 0x1000, 0);
        exi.write(&ram, &mut log, 0x08, 64, 0);
        exi.write(&ram, &mut log, 0x0c, 2 | 1 << 2 | 1, 0);
        let kept = exi.settings_changed().expect("just written").to_vec();
        assert!(exi.settings_changed().is_none());
        let mut other = Exi::default();
        // (The game makes the sums itself; here nobody did.)
        assert!(!other.set_settings(&kept) && other.chip.settings[0x13] & 4 != 0);
        exi.chip.seal();
        assert!(other.set_settings(&exi.chip.settings) && other.chip.settings[0x13] & 4 == 0);
        assert!(!other.set_settings(&[0; 3]));
    }
}
