// SPDX-License-Identifier: MIT
//! The audio interface: the sound's rates, and a counter of the samples that were played.

use crate::NEVER;
use rc_runtime::CLOCK;

const PLAYING: u32 = 1;
/// The counter counts 48,000 a second, not 32,000.
const FAST: u32 = 1 << 1;
const ALLOWED: u32 = 1 << 2;
const REACHED: u32 = 1 << 3;
const RESET: u32 = 1 << 5;
/// What the DSP gives is played at 32,000 a second, not 48,000.
const SLOW_DSP: u32 = 1 << 6;

#[derive(Default)]
pub struct Ai {
    control: u32,
    volume: u32,
    /// The counter when it was started or stopped last, and when that was.
    count: u32,
    since: u64,
    limit: u32,
}

impl Ai {
    /// Pairs of samples a second the DSP's sound is played with.
    pub fn rate(&self) -> u32 {
        if self.control & SLOW_DSP != 0 {
            32_000
        } else {
            48_000
        }
    }

    fn counts(&self) -> u64 {
        if self.control & FAST != 0 {
            48_000
        } else {
            32_000
        }
    }

    fn count(&self, now: u64) -> u32 {
        if self.control & PLAYING == 0 {
            return self.count;
        }
        let passed = u128::from(now - self.since) * u128::from(self.counts()) / u128::from(CLOCK);
        self.count.wrapping_add(passed as u32)
    }

    pub fn read(&self, reg: u32, now: u64) -> u32 {
        match reg {
            0x00 => self.control,
            0x04 => self.volume,
            0x08 => self.count(now),
            0x0c => self.limit,
            _ => 0,
        }
    }

    pub fn write(&mut self, reg: u32, v: u32, now: u64) {
        match reg {
            0x00 => {
                self.count = if v & RESET != 0 { 0 } else { self.count(now) };
                self.since = now;
                let reached = self.control & REACHED & !v;
                self.control = v & !(RESET | REACHED) | reached;
            }
            0x04 => self.volume = v,
            0x0c => self.limit = v,
            _ => {}
        }
    }

    pub fn advance(&mut self, now: u64) {
        if now >= self.due() {
            self.control |= REACHED;
        }
    }

    pub fn due(&self) -> u64 {
        let waits = self.control & (PLAYING | ALLOWED | REACHED) == PLAYING | ALLOWED;
        if !waits {
            return NEVER;
        }
        let ahead = u64::from(self.limit.wrapping_sub(self.count));
        self.since + (ahead * CLOCK).div_ceil(self.counts())
    }

    pub fn interrupt(&self) -> bool {
        self.control & (ALLOWED | REACHED) == ALLOWED | REACHED
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_counter_keeps_time() {
        let mut ai = Ai::default();
        ai.write(0x00, PLAYING | FAST, 100);
        assert_eq!(ai.read(0x08, 100 + CLOCK), 48_000);
        ai.write(0x00, 0, 100 + CLOCK);
        assert_eq!(ai.read(0x08, 9 * CLOCK), 48_000);
        ai.write(0x0c, 48_010, 0);
        ai.write(0x00, PLAYING | FAST | ALLOWED, 9 * CLOCK);
        assert!(!ai.interrupt());
        ai.advance(ai.due());
        assert!(ai.interrupt());
        assert_eq!(ai.due(), NEVER);
    }
}
