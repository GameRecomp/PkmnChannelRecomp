// SPDX-License-Identifier: MIT
//! The video interface: the beam that goes over the screen, the interrupts it makes, and where in memory
//! the picture is it shows.

use crate::NEVER;

/// Cycles for one of the beam's samples (13.5 MHz).
const SAMPLE: u64 = 36;

pub struct Vi {
    regs: [u16; 0x40],
    /// When the beam was at the first half line, and at which it is.
    began: u64,
    half: u64,
    on: bool,
    pub fields: u64,
}

impl Default for Vi {
    fn default() -> Self {
        Vi {
            regs: [0; 0x40],
            began: 0,
            half: 0,
            on: false,
            fields: 0,
        }
    }
}

/// A picture in memory: pairs of pixels as Y U Y V.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Picture {
    /// Physical.
    pub address: u32,
    pub width: u32,
    pub height: u32,
    /// Bytes from one line to the next.
    pub stride: u32,
}

const ENABLE: u16 = 1;
const RESET: u16 = 2;
/// The four interrupts, 4 bytes each: their upper halves have the line and these bits.
const INTERRUPTS: u32 = 0x30;
const STATUS: u16 = 0x8000;
const ALLOWED: u16 = 0x1000;

/// The registers from 0 on for a picture of PAL's or NTSC's lines: how many there are, how long the sync is, the
/// lines' parts in samples, and what is black before and after each field.
const PAL_LINES: [u16; 10] = [0x11f5, 0x0101, 0x4b6a, 0x01b0, 0x02f8, 0x5640, 1, 35, 0, 36];
const NTSC_LINES: [u16; 10] = [0x0f06, 0x0001, 0x4769, 0x01ad, 0x02ea, 0x5140, 3, 24, 2, 25];

impl Vi {
    /// As the console's own program leaves it: it runs, and shows nothing.
    pub fn start(&mut self, pal: bool) {
        let lines = if pal { PAL_LINES } else { NTSC_LINES };
        for (i, v) in lines.into_iter().enumerate() {
            self.write(2 * i as u32, v, 0);
        }
        // Its two interrupts: in the middle of the two fields' lines, and at their begin.
        let (half, all) = (lines[3], if pal { 625 } else { 525 });
        for (i, v) in [ALLOWED | (all / 2 + 1), half + 1, ALLOWED | 1, 1]
            .into_iter()
            .enumerate()
        {
            self.write(INTERRUPTS + 2 * i as u32, v, 0);
        }
    }

    fn reg(&self, at: u32) -> u64 {
        self.regs[at as usize / 2].into()
    }

    /// Half lines of the two fields, and cycles of one.
    fn timing(&self) -> Option<([u64; 2], u64)> {
        let half = (self.reg(0x06) & 0x1ff) * SAMPLE;
        let equalise = self.reg(0) & 15;
        let active = self.reg(0) >> 4 & 0x3ff;
        let field = |blanks: u32| {
            let after = self.reg(blanks) & 0x3ff;
            let before = self.reg(blanks + 2) & 0x3ff;
            3 * equalise + before + 2 * active + after
        };
        let fields = [field(0x0c), field(0x10)];
        (self.on && half > 0 && fields[0] > 0 && fields[1] > 0).then_some((fields, half))
    }

    /// The half line interrupt `n` comes at; none if it is off.
    fn place(&self, n: u32) -> Option<u64> {
        let at = INTERRUPTS + 4 * n;
        let (line, sample) = (self.reg(at) & 0x7ff, self.reg(at + 2) & 0x7ff);
        let second = sample > self.reg(0x06) & 0x1ff;
        (self.reg(at) as u16 & ALLOWED != 0 && line > 0).then(|| (line - 1) * 2 + u64::from(second))
    }

    pub fn read(&mut self, reg: u32, now: u64) -> u16 {
        match reg {
            0x2c | 0x2e => {
                let Some((_, half)) = self.timing() else {
                    return 1;
                };
                let beam = now.saturating_sub(self.began);
                if reg == 0x2c {
                    (beam / half / 2 + 1) as u16
                } else {
                    (beam % (half * 2) / SAMPLE + 1) as u16
                }
            }
            0..0x80 => self.regs[reg as usize / 2],
            _ => 0,
        }
    }

    pub fn write(&mut self, reg: u32, v: u16, now: u64) {
        let Some(place) = self.regs.get_mut(reg as usize / 2) else {
            return;
        };
        let interrupt = (INTERRUPTS..INTERRUPTS + 16).contains(&reg) && reg.is_multiple_of(4);
        *place = if interrupt {
            // (The status is only cleared.)
            v & !STATUS | *place & v & STATUS
        } else {
            v
        };
        if reg == 0x02 {
            let on = v & ENABLE != 0 && v & RESET == 0;
            if on && !self.on {
                (self.began, self.half) = (now, 0);
            }
            self.on = on;
        }
    }

    /// The beam moves on. True when a field has ended.
    pub fn advance(&mut self, now: u64) -> bool {
        let Some((fields, cycles)) = self.timing() else {
            return false;
        };
        let mut ended = false;
        let frame = fields[0] + fields[1];
        while self.began + (self.half + 1) * cycles <= now {
            self.half += 1;
            if self.half == fields[0] || self.half >= frame {
                self.fields += 1;
                ended = true;
            }
            if self.half >= frame {
                self.began += self.half * cycles;
                self.half = 0;
            }
            for n in 0..4 {
                if self.place(n) == Some(self.half) {
                    self.regs[(INTERRUPTS / 2 + 2 * n) as usize] |= STATUS;
                }
            }
        }
        ended
    }

    pub fn due(&self) -> u64 {
        let Some((fields, cycles)) = self.timing() else {
            return NEVER;
        };
        let frame = fields[0] + fields[1];
        let places = (0..4).filter_map(|n| self.place(n)).filter(|&p| p < frame);
        let next = places.chain([fields[0], frame]).map(|p| {
            let ahead = if p > self.half { p } else { p + frame };
            self.began + ahead * cycles
        });
        next.min().expect("the fields' ends")
    }

    pub fn interrupt(&self) -> bool {
        (0..4).any(|n| {
            self.regs[(INTERRUPTS / 2 + 2 * n) as usize] & (STATUS | ALLOWED) == STATUS | ALLOWED
        })
    }

    pub fn picture(&self) -> Option<Picture> {
        let (fields, _) = self.timing()?;
        debug_assert!(fields[0] > 0);
        let address = |at: u32| {
            let (high, low) = (self.reg(at) as u32, self.reg(at + 2) as u32);
            let a = (high & 0xff) << 16 | low;
            // "The address is in units of 32 bytes."
            if high & 0x1000 != 0 {
                a << 5
            } else {
                a
            }
        };
        let top = address(0x1c);
        let bottom = address(0x24);
        // The steps from one line of the field to the next, and the width, in units of 16 pixels.
        let steps = self.reg(0x48) as u32;
        let (step, width) = ((steps & 0xff) * 32, (steps >> 8 & 0x7f) * 16);
        let active = (self.reg(0) >> 4 & 0x3ff) as u32;
        if top == 0 || width == 0 || step == 0 {
            return None;
        }
        // Two fields of one picture: each takes every other line.
        // (Which of the two begins with the first line differs between PAL's two ways.)
        let first = top.min(bottom);
        let both = top.max(bottom) == first + step / 2;
        Some(Picture {
            address: if both { first } else { top },
            width,
            height: if both { active * 2 } else { active },
            stride: if both { step / 2 } else { step },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PAL's timing.
    fn pal() -> Vi {
        let mut v = Vi::default();
        for (reg, x) in [
            (0x00, 287 << 4 | 5),
            (0x06, 432),
            (0x0c, 1),
            (0x0e, 35),
            (0x10, 0),
            (0x12, 36),
        ] {
            v.write(reg, x, 0);
        }
        v
    }

    #[test]
    fn it_runs_when_the_game_begins() {
        for (pal, half_lines, rate) in [(true, 625, 50.0), (false, 525, 59.94)] {
            let mut v = Vi::default();
            v.start(pal);
            let (fields, half) = v.timing().unwrap();
            assert_eq!(fields, [half_lines; 2]);
            let a_second = rc_runtime::CLOCK as f64 / (half * half_lines) as f64;
            assert!((a_second - rate).abs() < 0.01, "{a_second}");
            assert_eq!(v.picture(), None);
            v.advance(half * half_lines);
            assert!(v.interrupt());
        }
    }

    #[test]
    fn fields_take_their_time() {
        let mut v = pal();
        assert_eq!(v.due(), NEVER);
        v.write(0x30, 313 | 0x1000, 0);
        v.write(0x32, 1, 0);
        v.write(0x02, 1, 1000);
        let (fields, half) = v.timing().unwrap();
        assert_eq!(fields, [625, 625]);
        assert_eq!(half * 1250 * 25, rc_runtime::CLOCK);
        // The interrupt at line 313, and not before.
        let at = 1000 + 624 * half;
        assert_eq!(v.due(), at);
        v.advance(at - 1);
        assert!(!v.interrupt());
        v.advance(at);
        assert!(v.interrupt());
        assert_eq!(v.read(0x2c, at), 313);
        // Read and written back with the status clear: gone.
        let r = v.read(0x30, at);
        v.write(0x30, r & 0x7fff, at);
        assert!(!v.interrupt());
        v.advance(1000 + rc_runtime::CLOCK);
        assert_eq!(v.fields, 50);
    }

    #[test]
    fn the_picture_in_two_fields() {
        let mut v = pal();
        v.write(0x02, 1, 0);
        v.write(0x1c, 0x1000 | 0x0001, 0);
        v.write(0x1e, 0x0000, 0);
        v.write(0x24, 0x1000 | 0x0001, 0);
        v.write(0x26, 1280 / 32, 0);
        v.write(0x48, 40 << 8 | 80, 0);
        let want = Picture {
            address: 0x20_0000,
            width: 640,
            height: 574,
            stride: 1280,
        };
        assert_eq!(v.picture(), Some(want));
        // The other field has the first line.
        v.write(0x26, 0, 0);
        v.write(0x1e, 1280 / 32, 0);
        assert_eq!(v.picture(), Some(want));
    }
}
