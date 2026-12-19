// SPDX-License-Identifier: MIT
//! A memory card: flash memory that is read, erased in blocks and written in pages. What is in it, its format
//! too, is the game's business.

/// What is erased and what is written at a time.
const BLOCK: usize = 8 << 10;
const PAGE: usize = 128;
/// Cycles an erasure and a page take. (Much less than in a real card.)
const ERASE: u64 = 100_000;
const WRITE: u64 = 20_000;

/// The status' bits: working; unlocked; ready.
const BUSY: u8 = 0x80;
const UNLOCKED: u8 = 0x40;
const READY: u8 = 0x01;

pub struct Card {
    data: Vec<u8>,
    /// What came since it was selected.
    got: Vec<u8>,
    /// How many bytes of the answer were read.
    given: usize,
    interrupts: bool,
    /// When the work that was begun is done.
    pub due: Option<u64>,
    /// It was written to since somebody asked last.
    changed: bool,
}

impl Card {
    /// The size of a new one: 2 MiB, which the console counts as 251 blocks.
    pub const USUAL: usize = 2 << 20;

    /// From what was kept, or a new one.
    pub fn new(data: Option<Vec<u8>>) -> Result<Card, String> {
        let data = data.unwrap_or_else(|| vec![0xff; Card::USUAL]);
        let mbits = data.len() >> 17;
        if !data.len().is_power_of_two() || !(4..=128).contains(&mbits) {
            return Err(format!("{} bytes are no memory card", data.len()));
        }
        Ok(Card {
            data,
            got: Vec::new(),
            given: 0,
            interrupts: false,
            due: None,
            changed: false,
        })
    }

    /// Its content, if it was changed and nothing is being written.
    pub fn take_changed(&mut self) -> Option<&[u8]> {
        if self.due.is_some() || !std::mem::take(&mut self.changed) {
            return None;
        }
        Some(&self.data)
    }

    /// The place in the memory the command's bytes name.
    fn place(&self) -> usize {
        let b = |i: usize| self.got.get(i).copied().unwrap_or(0) as usize;
        let at = match self.got[0] {
            // Only as far as blocks.
            0xf1 => (b(1) & 0x7f) << 17 | b(2) << 9,
            _ => (b(1) & 0x7f) << 17 | b(2) << 9 | (b(3) & 3) << 7 | b(4) & 0x7f,
        };
        at & (self.data.len() - 1)
    }

    pub fn write(&mut self, bytes: &[u8]) {
        self.got.extend(bytes);
        if let [0x81, on, ..] = self.got[..] {
            self.interrupts = on & 1 != 0;
        }
    }

    pub fn read(&mut self, bytes: &mut [u8]) {
        let size = self.data.len();
        let status = UNLOCKED | if self.due.is_some() { BUSY } else { READY };
        let from = match self.got.first() {
            Some(0x52) => self.place(),
            _ => 0,
        };
        // "How large are you": megabits.
        let id = ((size >> 17) as u32).to_be_bytes();
        for b in bytes {
            *b = match self.got.first() {
                Some(0x00) => id[self.given & 3],
                Some(0x52) => self.data[(from + self.given) & (size - 1)],
                Some(0x83) => status,
                // The maker's number.
                Some(0x85) => [0xc2, 0x21][self.given & 1],
                _ => 0xff,
            };
            self.given += 1;
        }
    }

    /// It is not selected any more: what was asked for begins.
    pub fn deselect(&mut self, now: u64) {
        match self.got.first() {
            Some(0xf1) => {
                let at = self.place() & !(BLOCK - 1);
                self.data[at..at + BLOCK].fill(0xff);
                self.begin(now + ERASE);
            }
            Some(0xf2) if self.got.len() > 5 => {
                let at = self.place();
                let (page, within) = (at & !(PAGE - 1), at & (PAGE - 1));
                for (i, &b) in self.got[5..].iter().enumerate().take(PAGE) {
                    self.data[page + (within + i) % PAGE] = b;
                }
                self.begin(now + WRITE);
            }
            Some(0xf4) => {
                self.data.fill(0xff);
                self.begin(now + ERASE);
            }
            _ => {}
        }
        self.got.clear();
        self.given = 0;
    }

    fn begin(&mut self, until: u64) {
        self.due = Some(until);
        self.changed = true;
    }

    /// True if work is done now and the console wants to be told.
    pub fn advance(&mut self, now: u64) -> bool {
        if self.due.is_none_or(|d| now < d) {
            return false;
        }
        self.due = None;
        self.interrupts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_written_and_read() {
        let mut c = Card::new(None).unwrap();
        c.write(&[0x81, 1]);
        c.deselect(0);
        // Page 3 of block 5.
        let at = 5 * BLOCK + 3 * PAGE;
        let place = [(at >> 17) as u8, (at >> 9) as u8, (at >> 7 & 3) as u8, 0];
        c.write(&[0xf2]);
        c.write(&place);
        c.write(&[7; PAGE]);
        c.deselect(100);
        let mut status = [0];
        c.write(&[0x83, 0]);
        c.read(&mut status);
        c.deselect(100);
        assert_eq!(status[0], BUSY | UNLOCKED);
        assert!(c.take_changed().is_none());
        assert!(c.advance(c.due.unwrap()));
        assert!(c.take_changed().is_some() && c.take_changed().is_none());
        let mut read = [0; 2 * PAGE];
        c.write(&[0x52]);
        c.write(&place);
        // (What it needs to get ready is sent to it.)
        c.write(&[0; 128]);
        c.read(&mut read[..PAGE]);
        c.read(&mut read[PAGE..]);
        c.deselect(0);
        assert_eq!((read[0], read[PAGE - 1], read[PAGE]), (7, 7, 0xff));
        c.write(&[0xf1, place[0], place[1]]);
        c.deselect(0);
        assert_eq!(c.data[at], 0xff);
    }

    #[test]
    fn sizes() {
        let mut c = Card::new(None).unwrap();
        let mut id = [1; 4];
        c.write(&[0, 0]);
        c.read(&mut id);
        assert_eq!(id, [0, 0, 0, 16]);
        assert!(Card::new(Some(vec![0; 1000])).is_err());
    }
}
