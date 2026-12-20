// SPDX-License-Identifier: MIT
//! The disc drive. What is asked for is there soon, faster than the drive was.

use crate::gx::Flat;
use crate::{Log, NEVER};
use rc_disc::Disc;
use rc_runtime::{physical, Ram, CLOCK};
use std::ops::Range;

/// Bytes the drive reads in a second, and cycles before it begins.
const SPEED: u64 = 16 << 20;
const BEGIN: u64 = CLOCK / 10_000;

const STATUS: u32 = 0x00;
const COVER: u32 = 0x04;
const COMMAND: u32 = 0x08;
const TO: u32 = 0x14;
const LENGTH: u32 = 0x18;
const CONTROL: u32 = 0x1c;
const ANSWER: u32 = 0x20;

/// The status' bits: each interrupt's mask is the bit before it.
const ERROR: u32 = 1 << 2;
const DONE: u32 = 1 << 4;
const BROKEN: u32 = 1 << 6;
const COVER_CHANGED: u32 = 1 << 2;

pub struct Di {
    disc: Disc,
    regs: [u32; 10],
    due: u64,
    /// Files on the disc: where they come to is noted.
    pub watched: Vec<(Range<u64>, Flat)>,
    /// Bytes on the disc that are others in memory, if they are what was there: where, before, after.
    pub mended: Vec<(u64, Vec<u8>, Vec<u8>)>,
}

impl Di {
    pub fn new(disc: Disc) -> Di {
        Di {
            disc,
            regs: [0; 10],
            due: NEVER,
            watched: Vec::new(),
            mended: Vec::new(),
        }
    }

    pub fn disc(&mut self) -> &mut Disc {
        &mut self.disc
    }

    fn reg(&self, at: u32) -> u32 {
        self.regs[at as usize / 4]
    }

    pub fn read(&self, reg: u32) -> u32 {
        self.regs.get(reg as usize / 4).copied().unwrap_or(0)
    }

    pub fn write(&mut self, log: &Log, reg: u32, v: u32, now: u64) -> Result<(), String> {
        let flags = match reg {
            STATUS => ERROR | DONE | BROKEN,
            COVER => COVER_CHANGED,
            _ => 0,
        };
        let Some(place) = self.regs.get_mut(reg as usize / 4) else {
            return Ok(());
        };
        // (Interrupts are cleared by writing ones.)
        *place = v & !flags | *place & flags & !v;
        match reg {
            STATUS if v & 1 != 0 => {
                // Stop what is being done.
                self.regs[0] = self.regs[0] & !1 | BROKEN;
                self.due = NEVER;
            }
            COVER => self.regs[1] &= !1,
            TO => self.regs[5] = v & 0x3fff_ffe0,
            CONTROL if v & 1 != 0 => self.begin(log, now)?,
            _ => {}
        }
        Ok(())
    }

    fn begin(&mut self, log: &Log, now: u64) -> Result<(), String> {
        let command = self.reg(COMMAND);
        let (x, y) = (self.reg(COMMAND + 4), self.reg(COMMAND + 8));
        let at = now as f64 / CLOCK as f64;
        log.say(|| format!("[disc] {at:.3} {command:#010x} {x:#x} {y:#x}"));
        let length = if command >> 24 == 0xa8 {
            self.reg(LENGTH)
        } else {
            0
        };
        match command >> 24 {
            // Who are you; read; seek; what was wrong; stream sound; what streams; stop; set up streams.
            0x12 | 0xa8 | 0xab | 0xe0..=0xe4 => {}
            _ => {
                return Err(format!(
                    "the disc drive does not know the command {command:#010x}"
                ))
            }
        }
        self.due = now + BEGIN + u64::from(length) * CLOCK / SPEED;
        Ok(())
    }

    /// `loaded`: where in memory the watched files are.
    pub fn advance(
        &mut self,
        ram: &Ram,
        now: u64,
        loaded: &mut Vec<(Range<u32>, Flat)>,
    ) -> Result<(), String> {
        if now < self.due {
            return Ok(());
        }
        self.due = NEVER;
        let (command, to) = (self.reg(COMMAND), self.reg(TO));
        match command >> 24 {
            0x12 => {
                // The drive's model: a date and nothing the game asks for.
                let mut about = [0; 32];
                about[4..8].copy_from_slice(&0x2002_0402u32.to_be_bytes());
                ram.write(to, &about);
            }
            0xa8 => {
                // (The disc's header, with another number in the command, is at its begin.)
                let from = if command & 0xff == 0x40 {
                    0
                } else {
                    u64::from(self.reg(COMMAND + 4)) << 2
                };
                let length = self.reg(LENGTH);
                let mut at = 0;
                let mut part = vec![0; 1 << 16];
                while at < length {
                    let n = (length - at).min(1 << 16) as usize;
                    let read = self.disc.read(from + u64::from(at), &mut part[..n]);
                    read.map_err(|e| format!("the disc at {from:#x}: {e}"))?;
                    ram.write(to + at, &part[..n]);
                    at += n as u32;
                }
                self.regs[TO as usize / 4] = to + length;
                self.mend(ram, from, to, length);
                self.note(from, physical(to), length, loaded);
            }
            // No error, no stream.
            _ => self.regs[ANSWER as usize / 4] = 0,
        }
        self.regs[LENGTH as usize / 4] = 0;
        self.regs[CONTROL as usize / 4] &= !1;
        self.regs[STATUS as usize / 4] |= DONE;
        Ok(())
    }

    /// What is to be other of what was read, where all of it is read at once and is as expected.
    fn mend(&self, ram: &Ram, from: u64, to: u32, length: u32) {
        for (at, was, becomes) in &self.mended {
            let begin = *at;
            if begin < from || begin + was.len() as u64 > from + u64::from(length) {
                continue;
            }
            let place = to + (begin - from) as u32;
            let mut there = vec![0; was.len()];
            ram.read(place, &mut there);
            if there == *was {
                ram.write(place, becomes);
            }
        }
    }

    /// So much of the disc is in memory now, instead of what was there.
    fn note(&self, from: u64, to: u32, length: u32, loaded: &mut Vec<(Range<u32>, Flat)>) {
        loaded.retain(|(r, _)| r.end <= to || to + length <= r.start);
        for (file, flat) in &self.watched {
            let begin = file.start.max(from);
            let end = file.end.min(from + u64::from(length));
            if begin < end {
                let at = |place: u64| to + (place - from) as u32;
                loaded.push((at(begin)..at(end), *flat));
            }
        }
    }

    pub fn due(&self) -> u64 {
        self.due
    }

    pub fn interrupt(&self) -> bool {
        self.regs[0] & self.regs[0] << 1 & (ERROR | DONE | BROKEN) != 0
            || self.regs[1] & self.regs[1] << 1 & COVER_CHANGED != 0
    }
}
