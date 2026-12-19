// SPDX-License-Identifier: MIT
//! The sound processor's side: its own memory and the copies to and from it, the copies of finished
//! sound to the speakers, and the mailboxes to the DSP.
//!
//! The DSP's programs are not run. What is here of them is the loader every program goes through, and how the
//! sound library's answers; what that does is in `mixer.rs`.

use crate::ai::Ai;
use crate::mixer::Mixer;
use crate::{Log, NEVER};
use rc_runtime::{Ram, CLOCK};
use std::collections::VecDeque;

const SOUND_MEMORY: usize = 16 << 20;

const CONTROL: u32 = 0x0a;
const RESET: u16 = 1;
const ASSERT: u16 = 1 << 1;
const HALT: u16 = 1 << 2;
/// The three interrupts; each one's mask is the bit behind it.
const PLAYED: u16 = 1 << 3;
const COPIED: u16 = 1 << 5;
const MAIL: u16 = 1 << 7;
const FLAGS: u16 = PLAYED | COPIED | MAIL;
const COPYING: u16 = 1 << 9;

/// The loader in the DSP's own memory says it is there.
const READY: u32 = 0x8071_feed;
/// A program says it runs.
const STARTED: u32 = 0xdcd1_0000;
/// It has done what it was asked for and goes on.
const CONTINUES: u32 = 0xdcd1_0001;
/// The sound library's order: this, and the length of a list of commands; its address comes next.
const ORDER: u32 = 0xbabe_0000;
/// How long the program is given for a list: a block of sound is 5 ms.
const WORK: u64 = CLOCK / 1000;

pub struct Dsp {
    memory: Vec<u8>,
    control: u16,
    regs: [u16; 0x20],
    to_dsp: u16,
    from_dsp: VecDeque<u32>,
    program: Program,
    mixer: Mixer,
    /// When the list is done that the program works on.
    worked: u64,
    /// When the copy that runs is done.
    copied: u64,
    /// The block that is played: its end, and how many more like it there are in 32 bytes.
    played: u64,
    block: u16,
    /// What was played and nobody took yet.
    pub sound: Vec<i16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Program {
    Halted,
    /// The loader; the command whose number comes next, and where in memory the program is.
    Loader {
        command: u32,
        from: u32,
    },
    /// The length of the list whose address comes next, or 0.
    Runs {
        list: u32,
    },
}

impl Default for Dsp {
    fn default() -> Self {
        Dsp {
            memory: vec![0; SOUND_MEMORY],
            control: HALT,
            regs: [0; 0x20],
            to_dsp: 0,
            from_dsp: VecDeque::new(),
            program: Program::Halted,
            mixer: Mixer::default(),
            worked: NEVER,
            copied: NEVER,
            played: NEVER,
            block: 0,
            sound: Vec::new(),
        }
    }
}

impl Dsp {
    fn long(&self, at: u32) -> u32 {
        let i = at as usize / 2;
        u32::from(self.regs[i]) << 16 | u32::from(self.regs[i + 1])
    }

    pub fn read(&mut self, reg: u32, now: u64) -> u16 {
        match reg {
            // (The DSP takes what it gets at once: the top bit would say it has not.)
            0x00 => self.to_dsp & 0x7fff,
            0x04 => self.from_dsp.front().map_or(0, |m| (m >> 16) as u16),
            0x06 => self.from_dsp.pop_front().map_or(0, |m| m as u16),
            CONTROL => self.control | if self.copied != NEVER { COPYING } else { 0 },
            // "The sound memory is ready."
            0x16 => self.regs[0x0b] | 1,
            0x3a => {
                if self.played == NEVER {
                    return 0;
                }
                let left = self.played.saturating_sub(now);
                (left * 48_000 / CLOCK / 8).min(self.block.into()) as u16
            }
            _ => self.regs.get(reg as usize / 2).copied().unwrap_or(0),
        }
    }

    pub fn write(&mut self, ram: &Ram, ai: &Ai, log: &mut Log, reg: u32, v: u16, now: u64) {
        match reg {
            0x00 => self.to_dsp = v,
            0x02 => {
                let mail = u32::from(self.to_dsp) << 16 | u32::from(v);
                self.mail(ram, mail, log, now);
            }
            CONTROL => {
                let flags = self.control & FLAGS & !v;
                let was_halted = self.control & HALT != 0;
                self.control = v & !(FLAGS | RESET | ASSERT | COPYING) | flags;
                if v & RESET != 0 {
                    self.program = Program::Halted;
                    self.from_dsp.clear();
                    self.worked = NEVER;
                }
                let runs = v & HALT == 0;
                if runs && (was_halted || v & RESET != 0) && self.program == Program::Halted {
                    self.program = Program::Loader {
                        command: 0,
                        from: 0,
                    };
                    self.from_dsp.push_back(READY);
                }
            }
            _ => {
                let Some(place) = self.regs.get_mut(reg as usize / 2) else {
                    return;
                };
                let was = std::mem::replace(place, v);
                match reg {
                    0x2a => self.copy(ram, now),
                    0x36 if v & 0x8000 == 0 => self.played = NEVER,
                    0x36 if was & 0x8000 == 0 => self.play(ram, ai, now),
                    _ => {}
                }
            }
        }
    }

    /// Between memory and the sound memory.
    fn copy(&mut self, ram: &Ram, now: u64) {
        let (memory, sound) = (self.long(0x20) & 0x3fff_ffe0, self.long(0x24) & !31);
        let count = self.long(0x28);
        let (to_memory, size) = (count >> 31 != 0, (count & 0x7fff_ffe0) as usize);
        let mut block = vec![0; size];
        // (Behind its end there is nothing: writes are lost, reads give zeros.)
        let from = (sound as usize).min(SOUND_MEMORY);
        let there = size.min(SOUND_MEMORY - from);
        if to_memory {
            block[..there].copy_from_slice(&self.memory[from..from + there]);
            ram.write(memory, &block);
        } else {
            ram.read(memory, &mut block);
            self.memory[from..from + there].copy_from_slice(&block[..there]);
        }
        // About 80 MB a second.
        self.copied = now + 100 + size as u64 * 6;
    }

    /// The next block goes to the speakers.
    fn play(&mut self, ram: &Ram, ai: &Ai, now: u64) {
        let from = self.long(0x30) & 0x3fff_ffe0;
        self.block = self.regs[0x1b] & 0x7fff;
        let mut bytes = vec![0; usize::from(self.block) * 32];
        ram.read(from, &mut bytes);
        // Right before left in memory.
        for pair in bytes.as_chunks::<4>().0 {
            let right = i16::from_be_bytes([pair[0], pair[1]]);
            let left = i16::from_be_bytes([pair[2], pair[3]]);
            self.sound.extend([left, right]);
        }
        // What nobody takes must not grow for ever: a second is enough.
        let most = 96_000;
        if self.sound.len() > most {
            self.sound.drain(..self.sound.len() - most);
        }
        let pairs = (u64::from(self.block) * 8).max(1);
        self.played = now + pairs * CLOCK / u64::from(ai.rate());
        self.control |= PLAYED;
    }

    fn mail(&mut self, ram: &Ram, mail: u32, log: &mut Log, now: u64) {
        match self.program {
            Program::Halted => log.say(|| format!("[dsp] mail to nobody: {mail:#010x}")),
            Program::Loader { command: 0, from } => {
                self.program = Program::Loader {
                    command: mail,
                    from,
                };
            }
            Program::Loader { command, mut from } => {
                if command == 0x80f3_a001 {
                    from = mail;
                }
                self.program = Program::Loader { command: 0, from };
                // "Begin at."
                if command == 0x80f3_d001 {
                    log.say(|| format!("[dsp] a program begins, loaded from {from:#010x}"));
                    self.program = Program::Runs { list: 0 };
                    self.send(STARTED);
                }
            }
            Program::Runs { list: 0 } if mail & 0xffff_0000 == ORDER => {
                self.program = Program::Runs {
                    list: mail & 0xffff,
                };
            }
            Program::Runs { list: 0 } => {
                log.say(|| format!("[dsp] mail to the program: {mail:#010x}"));
            }
            Program::Runs { .. } => {
                self.program = Program::Runs { list: 0 };
                self.mixer.run(ram, &self.memory, mail, log);
                self.worked = now + WORK;
            }
        }
    }

    fn send(&mut self, mail: u32) {
        self.from_dsp.push_back(mail);
        self.control |= MAIL;
    }

    pub fn advance(&mut self, ram: &Ram, ai: &Ai, _log: &Log, now: u64) {
        if now >= self.worked {
            self.worked = NEVER;
            self.send(CONTINUES);
        }
        if now >= self.copied {
            self.copied = NEVER;
            self.control |= COPIED;
        }
        if now >= self.played {
            self.play(ram, ai, self.played);
        }
    }

    pub fn due(&self) -> u64 {
        self.copied.min(self.played).min(self.worked)
    }

    pub fn interrupt(&self) -> bool {
        self.control & self.control >> 1 & FLAGS != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_there_and_back() {
        let (mut d, ram, ai, mut log) = (
            Dsp::default(),
            Ram::default(),
            Ai::default(),
            Log::default(),
        );
        ram.write(0x1000, &[7; 64]);
        let mut copy = |memory: u32, sound: u32, count: u32| {
            for (reg, v) in [(0x20, memory), (0x24, sound), (0x28, count)] {
                d.write(&ram, &ai, &mut log, reg, (v >> 16) as u16, 0);
                d.write(&ram, &ai, &mut log, reg + 2, v as u16, 0);
            }
            assert!(d.read(CONTROL, 0) & COPYING != 0);
            d.advance(&ram, &ai, &log, d.due());
            assert_eq!(d.read(CONTROL, 0) & (COPYING | COPIED), COPIED);
        };
        copy(0x1000, 0x100, 64);
        copy(0x2000, 0x120, 1 << 31 | 64);
        assert_eq!((ram.word(0x2000), ram.word(0x2020)), (0x0707_0707, 0));
        // Behind the end.
        copy(0x1000, SOUND_MEMORY as u32, 32);
        copy(0x1000, SOUND_MEMORY as u32, 1 << 31 | 32);
        assert_eq!(ram.word(0x1000), 0);
    }

    #[test]
    fn a_program_is_loaded() {
        let (mut d, ram, ai, mut log) = (
            Dsp::default(),
            Ram::default(),
            Ai::default(),
            Log::default(),
        );
        d.write(&ram, &ai, &mut log, CONTROL, MAIL << 1, 0);
        assert_eq!((d.read(4, 0), d.read(6, 0)), (0x8071, 0xfeed));
        for mail in [0x80f3_a001u32, 0x1234, 0x80f3_d001, 0x10] {
            d.write(&ram, &ai, &mut log, 0, (mail >> 16) as u16, 0);
            d.write(&ram, &ai, &mut log, 2, mail as u16, 0);
        }
        assert!(d.interrupt());
        assert_eq!((d.read(4, 0), d.read(6, 0)), (0xdcd1, 0));
        assert_eq!(d.program, Program::Runs { list: 0 });
        for mail in [0xbabe_0030u32, 0x8000_1000] {
            d.write(&ram, &ai, &mut log, 0, (mail >> 16) as u16, 0);
            d.write(&ram, &ai, &mut log, 2, mail as u16, 0);
        }
        assert_eq!(d.read(4, 0), 0);
        d.advance(&ram, &ai, &log, d.due());
        assert_eq!((d.read(4, 0), d.read(6, 0)), (0xdcd1, 1));
    }
}
