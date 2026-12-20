// SPDX-License-Identifier: MIT
//! The GameCube's devices behind their registers at `0xcc000000`.
//!
//! The game brings its SDK along, so what is made here is what that talks to. What a register does is known from public
//! notes on the hardware and from what the game does with it (docs/SOURCES.md). A register nobody needed yet
//! keeps what is written to it, and is told of once in the log.

mod ai;
pub mod boot;
mod card;
mod di;
mod dsp;
mod exi;
pub mod gx;
mod mixer;
mod pi;
mod si;
mod vi;

pub use card::Card;
pub use si::{button, Pad};
pub use vi::Picture;

use rc_disc::Disc;
use rc_runtime::{Devices, Ram, BLOCK};
use std::collections::BTreeSet;

/// A device that has its turn never.
const NEVER: u64 = u64::MAX;

/// The interrupts' bits in the processor interface.
mod cause {
    pub const DISC: u32 = 1 << 2;
    pub const SERIAL: u32 = 1 << 3;
    pub const EXPANSION: u32 = 1 << 4;
    pub const STREAM: u32 = 1 << 5;
    pub const DSP: u32 = 1 << 6;
    pub const VIDEO: u32 = 1 << 8;
    pub const TOKEN: u32 = 1 << 9;
    pub const FINISH: u32 = 1 << 10;
    pub const COMMANDS: u32 = 1 << 11;
}

/// What a device says to the developer.
#[derive(Default)]
pub struct Log {
    pub on: bool,
    told: BTreeSet<String>,
}

impl Log {
    /// A line, if somebody wants them.
    pub fn say(&self, text: impl FnOnce() -> String) {
        if self.on {
            eprintln!("{}", text());
        }
    }

    /// The same only once.
    pub fn once(&mut self, text: String) {
        if self.on && !self.told.contains(&text) {
            eprintln!("{text}");
            self.told.insert(text);
        }
    }
}

pub struct Console {
    pub log: Log,
    pub gx: gx::Gx,
    pi: pi::Pi,
    vi: vi::Vi,
    di: di::Di,
    si: si::Si,
    exi: exi::Exi,
    dsp: dsp::Dsp,
    ai: ai::Ai,
    /// Why it cannot go on.
    failure: Option<String>,
}

impl Console {
    pub fn new(disc: Disc) -> Console {
        Console {
            log: Log::default(),
            gx: gx::Gx::default(),
            pi: pi::Pi::default(),
            vi: vi::Vi::default(),
            di: di::Di::new(disc),
            si: si::Si::default(),
            exi: exi::Exi::default(),
            dsp: dsp::Dsp::default(),
            ai: ai::Ai::default(),
            failure: None,
        }
    }

    /// What the four controllers do; none: not plugged in.
    pub fn set_pads(&mut self, pads: [Option<Pad>; 4]) {
        self.si.pads = pads;
    }

    /// Whether the first controller's motor turns.
    pub fn rumbles(&self) -> bool {
        self.si.rumbles(0)
    }

    /// Note where in memory the files are whose paths begin so: who draws is told (`gx::State::loaded`).
    pub fn watch(&mut self, begin: &str, flat: gx::Flat) {
        let files = self.di.disc().files.iter();
        let files = files.filter(|f| f.path.starts_with(begin)).map(|f| {
            let from = u64::from(f.offset);
            (from..from + u64::from(f.size), flat)
        });
        let files: Vec<_> = files.collect();
        self.di.watched.extend(files);
    }

    /// Bytes of a file that are others in memory whenever it is read, if they are `was` there. False: there is no such file.
    pub fn mend(&mut self, path: &str, at: u32, was: Vec<u8>, becomes: Vec<u8>) -> bool {
        let file = self.di.disc().files.iter().find(|f| f.path == path);
        let Some(file) = file.filter(|f| at as usize + was.len() <= f.size as usize) else {
            return false;
        };
        let place = u64::from(file.offset) + u64::from(at);
        self.di.mended.push((place, was, becomes));
        true
    }

    /// The settings the console keeps: its language, by the order en, de, fr, es, it, nl.
    pub fn set_language(&mut self, language: u8) {
        self.exi.set_language(language);
    }

    /// The settings as they were kept; false: they are broken, and it has those of a new console.
    pub fn set_settings(&mut self, kept: &[u8]) -> bool {
        self.exi.set_settings(kept)
    }

    /// What the console's chip keeps about the first slot's card.
    pub fn slot(&self) -> [u8; 12] {
        self.exi.slot()
    }

    /// The settings, if the game has changed them since the last time.
    pub fn settings_changed(&mut self) -> Option<&[u8]> {
        self.exi.settings_changed()
    }

    /// Put a memory card into the first slot.
    pub fn insert(&mut self, card: Card) {
        self.exi.card = Some(card);
    }

    /// The card's content, if the game has changed it since the last time.
    pub fn card_changed(&mut self) -> Option<&[u8]> {
        self.exi.card.as_mut()?.take_changed()
    }

    /// What is on the screen.
    pub fn picture(&self) -> Option<Picture> {
        self.vi.picture()
    }

    /// How often the beam was through since the start (a field each).
    pub fn fields(&self) -> u64 {
        self.vi.fields
    }

    /// The sound since the last time: left and right one after the other, and how many pairs a second.
    pub fn take_sound(&mut self) -> (Vec<i16>, u32) {
        (std::mem::take(&mut self.dsp.sound), self.ai.rate())
    }

    fn causes(&self) -> u32 {
        let of = |on: bool, bit: u32| if on { bit } else { 0 };
        of(self.di.interrupt(), cause::DISC)
            | of(self.si.interrupt(), cause::SERIAL)
            | of(self.exi.interrupt(), cause::EXPANSION)
            | of(self.ai.interrupt(), cause::STREAM)
            | of(self.dsp.interrupt(), cause::DSP)
            | of(self.vi.interrupt(), cause::VIDEO)
            | of(self.gx.token_interrupt(), cause::TOKEN)
            | of(self.gx.finish_interrupt(), cause::FINISH)
            | of(self.gx.command_interrupt(), cause::COMMANDS)
    }

    fn read16(&mut self, at: u32, now: u64) -> u16 {
        let reg = at & 0xfff;
        match at >> 12 {
            0 => self.gx.read_commands(reg),
            1 => self.gx.read_pixels(reg),
            2 => self.vi.read(reg, now),
            5 => self.dsp.read(reg, now),
            // (The memory interface: protection and counters, which report nothing.)
            _ => 0,
        }
    }

    fn write16(&mut self, ram: &Ram, at: u32, v: u16, now: u64) {
        let reg = at & 0xfff;
        match at >> 12 {
            0 => self.gx.write_commands(ram, reg, v),
            1 => self.gx.write_pixels(reg, v),
            2 => self.vi.write(reg, v, now),
            5 => self.dsp.write(ram, &self.ai, &mut self.log, reg, v, now),
            _ => {}
        }
    }

    fn read32(&mut self, at: u32, now: u64) -> u32 {
        match at {
            0x3000..0x4000 => {
                let causes = self.causes();
                self.pi.read(at & 0xfff, causes)
            }
            0x6000..0x6400 => self.di.read(at & 0x3ff),
            0x6400..0x6800 => self.si.read(at & 0x3ff),
            0x6800..0x6c00 => self.exi.read(at & 0x3ff),
            0x6c00..0x7000 => self.ai.read(at & 0x3ff, now),
            _ => {
                let high = self.read16(at, now);
                u32::from(high) << 16 | u32::from(self.read16(at + 2, now))
            }
        }
    }

    fn write32(&mut self, ram: &Ram, at: u32, v: u32, now: u64) {
        match at {
            0x3000..0x4000 => self.pi.write(at & 0xfff, v),
            0x6000..0x6400 => {
                if let Err(e) = self.di.write(&self.log, at & 0x3ff, v, now) {
                    self.failure = Some(e);
                }
            }
            0x6400..0x6800 => self.si.write(&mut self.log, at & 0x3ff, v, now),
            0x6800..0x6c00 => self.exi.write(ram, &mut self.log, at & 0x3ff, v, now),
            0x6c00..0x7000 => self.ai.write(at & 0x3ff, v, now),
            _ => {
                self.write16(ram, at, (v >> 16) as u16, now);
                self.write16(ram, at + 2, v as u16, now);
            }
        }
    }
}

impl Devices for Console {
    fn read(&mut self, _: &Ram, at: u32, size: u32, now: u64) -> u64 {
        match size {
            4 => self.read32(at, now).into(),
            2 if matches!(at >> 12, 0..=2 | 4 | 5) => self.read16(at, now).into(),
            // Part of a register.
            1 | 2 => {
                let word = self.read32(at & !3, now);
                (word >> (32 - 8 * size - 8 * (at & 3)) & ((1 << (8 * size)) - 1)).into()
            }
            _ => 0,
        }
    }

    fn write(&mut self, ram: &Ram, at: u32, size: u32, value: u64, now: u64) -> bool {
        match size {
            4 => self.write32(ram, at, value as u32, now),
            2 if matches!(at >> 12, 0..=2 | 4 | 5) => self.write16(ram, at, value as u16, now),
            _ => self.log.once(format!(
                "[hw] {size} bytes written to the register {at:#06x}"
            )),
        }
        true
    }

    fn pipe(&mut self, ram: &Ram, block: &[u8; BLOCK]) -> bool {
        let to = self.pi.next();
        ram.write(to, block);
        self.gx.written(ram, to, self.pi.ring());
        if let Some(e) = self.gx.failure.take() {
            self.failure = Some(e);
        }
        self.failure.is_some() || self.interrupt()
    }

    fn advance(&mut self, ram: &Ram, now: u64) {
        if self.vi.advance(now) {
            self.si.poll();
            if let (Some(p), Some(d)) = (self.vi.picture(), &mut self.gx.drawer) {
                d.field(p.address);
            }
        }
        self.si.advance(now);
        self.exi.advance(now);
        if let Err(e) = self.di.advance(ram, now, &mut self.gx.state.loaded) {
            self.failure = Some(e);
        }
        self.gx.look(ram);
        self.dsp.advance(ram, &self.ai, &self.log, now);
        self.ai.advance(now);
    }

    fn due(&self) -> u64 {
        [
            self.vi.due(),
            self.si.due(),
            self.exi.due(),
            self.di.due(),
            self.dsp.due(),
            self.ai.due(),
        ]
        .into_iter()
        .min()
        .expect("there are some")
    }

    fn interrupt(&self) -> bool {
        self.causes() & self.pi.mask != 0
    }

    fn failure(&mut self) -> Option<String> {
        self.failure.take()
    }
}
