// SPDX-License-Identifier: MIT
//! The memory card around the game's file: the console's own way to keep files, and the 22 blocks of this one.
//!
//! Block 0 is the card's head, 1 and 2 the directory (twice, the newer one counts), 3 and 4 what follows on each block
//! (twice as well). In the file: a head with the pictures the console shows, the variables (2 blocks), the painted
//! picture (17), and the variables again.

use crate::block::{self, BLOCK};
use crate::{Save, SAVED_AT, SIZE, VARIABLES};

/// 2 MiB, as 251 blocks for files.
const CARD: usize = 2 << 20;
const DIRECTORY: [usize; 2] = [1, 2];
const CHAINS: [usize; 2] = [3, 4];
const FIRST: usize = 5;

/// A directory's entry.
const ENTRY: usize = 64;
const ENTRIES: usize = 127;
const GAME: &[u8; 6] = b"GPAP01";
const NAME: &[u8; 8] = b"PCH4.BIN";

const BLOCKS: usize = 22;
/// What is in front of each block's content: the sum, its number, its part, and the parts' table.
const HEAD: usize = 32;
const ROOM: usize = BLOCK - HEAD;
const VARIABLES_AT: [usize; 2] = [1, 20];
const VARIABLES_BLOCKS: usize = 2;
const PICTURE_AT: usize = 3;
const PICTURE_BLOCKS: usize = 17;
/// In front of the picture: its size, and nothing.
const PICTURE_HEAD: usize = 32;

/// What a card has for the game.
#[derive(Debug, PartialEq)]
pub enum Found {
    Save(Box<Save>),
    /// Nothing: a new card, or one with others' files only.
    Nothing,
    /// The game's file, but not a whole one.
    Broken,
}

fn half(data: &[u8], at: usize) -> usize {
    usize::from(data[at]) << 8 | usize::from(data[at + 1])
}

fn put(data: &mut [u8], at: usize, value: usize) {
    data[at..at + 2].copy_from_slice(&(value as u16).to_be_bytes());
}

/// The card's own sums: of all halves, and of all halves turned around.
fn sums(data: &[u8]) -> [usize; 2] {
    let (mut a, mut b) = (0u16, 0u16);
    for &h in data.as_chunks().0 {
        let h = u16::from_be_bytes(h);
        a = a.wrapping_add(h);
        b = b.wrapping_add(!h);
    }
    [a, b].map(|s| if s == 0xffff { 0 } else { s.into() })
}

/// The newer one of two blocks that are whole: where its sums are, what they are of, where its age is.
fn newest(card: &[u8], which: [usize; 2], sum: usize, of: [usize; 2], age: usize) -> Option<&[u8]> {
    which
        .iter()
        .filter_map(|&b| card.get(b * BLOCK..(b + 1) * BLOCK))
        .filter(|b| sums(&b[of[0]..of[1]]) == [half(b, sum), half(b, sum + 2)])
        .max_by_key(|b| half(b, age) as u16 as i16)
}

fn directory(card: &[u8]) -> Option<&[u8]> {
    newest(card, DIRECTORY, BLOCK - 4, [0, BLOCK - 4], BLOCK - 6)
}

pub fn read(card: &[u8]) -> Found {
    let chains = newest(card, CHAINS, 0, [4, BLOCK], 4);
    let (Some(directory), Some(chains)) = (directory(card), chains) else {
        return Found::Nothing;
    };
    let entry = directory.as_chunks::<ENTRY>().0.iter().take(ENTRIES);
    let mut ours =
        entry.filter(|e| &e[..6] == GAME && e[8..40].strip_prefix(NAME).is_some_and(|r| r[0] == 0));
    let Some(entry) = ours.next() else {
        return Found::Nothing;
    };
    file(card, chains, entry)
        .as_deref()
        .and_then(contents)
        .map_or(Found::Broken, |s| Found::Save(Box::new(s)))
}

/// The entry's blocks, one after the other.
fn file(card: &[u8], chains: &[u8], entry: &[u8]) -> Option<Vec<u8>> {
    let mut at = half(entry, 0x36);
    let mut file = Vec::new();
    for _ in 0..half(entry, 0x38) {
        if !(FIRST..BLOCK / 2).contains(&at) {
            return None;
        }
        file.extend(card.get(at * BLOCK..(at + 1) * BLOCK)?);
        at = half(chains, (at - FIRST) * 2 + 10);
    }
    (file.len() == BLOCKS * BLOCK).then_some(file)
}

/// One part of the file: its blocks' content, without their heads.
fn part(file: &[u8], at: usize, count: usize) -> Option<Vec<u8>> {
    let mut all = Vec::with_capacity(count * ROOM);
    for b in at..at + count {
        all.extend(&block::show(&file[b * BLOCK..(b + 1) * BLOCK])?[HEAD..]);
    }
    Some(all)
}

fn contents(file: &[u8]) -> Option<Save> {
    let mut save = VARIABLES_AT
        .iter()
        .filter_map(|&at| part(file, at, VARIABLES_BLOCKS))
        .find_map(|p| Save::from_bytes(&p[..VARIABLES * SIZE]))?;
    // (A game without its picture is still a game.)
    if let Some(p) = part(file, PICTURE_AT, PICTURE_BLOCKS) {
        let size = u32::from_be_bytes([p[0], p[1], p[2], p[3]]) as usize;
        if let Some(data) = p[PICTURE_HEAD..].get(..size) {
            save.picture = data.to_vec();
        }
    }
    Some(save)
}

/// How large a picture may be.
pub const PICTURE: usize = PICTURE_BLOCKS * ROOM - PICTURE_HEAD;

/// Put a part's blocks into the file.
fn put_part(file: &mut [u8], at: usize, count: usize, kind: u8, data: &[u8]) {
    let mut rest = data.chunks(ROOM);
    for i in 0..count {
        let b = &mut file[(at + i) * BLOCK..][..BLOCK];
        // (The variables' second copy has the first one's numbers.)
        let number = if at == VARIABLES_AT[1] {
            VARIABLES_AT[0] + i
        } else {
            at + i
        };
        put(b, 16, number);
        b[18] = kind;
        // The parts: number, how they are kept and how large they are. The head, the variables, the picture.
        for (part, kept, size) in [
            (0, 0, 0),
            (1, 0, VARIABLES * SIZE),
            (2, 3, PICTURE_BLOCKS * ROOM),
        ] {
            let word = part << 24 | kept << 22 | size as u32;
            b[19 + part as usize * 4..][..4].copy_from_slice(&word.to_be_bytes());
        }
        if let Some(d) = rest.next() {
            b[HEAD..][..d.len()].copy_from_slice(d);
        }
        block::hide(b);
    }
}

/// The twelve bytes the console makes of the time a card was formatted at, here 0, and of the number its own chip
/// keeps for the slot: they say that the card was formatted here.
fn serial(slot: &[u8; 12]) -> [u8; 12] {
    let next = |t: u64| t.wrapping_mul(1_103_515_245).wrapping_add(12_345) >> 16;
    let mut time = 0;
    slot.map(|own| {
        time = next(time);
        let byte = own.wrapping_add(time as u8);
        time = next(time) & 0x7fff;
        byte
    })
}

/// From the beginning of 2000, where the console's times begin, to that of 2050, where the game's do.
const YEARS: i32 = 18_263 * 24 * 60 * 60;

/// A card with a saved game, or with nothing. `slot` is what the console's chip keeps about the slot.
pub fn write(save: Option<&Save>, slot: &[u8; 12]) -> Vec<u8> {
    let seconds = save.map_or(0, |s| s.get(SAVED_AT).whole().wrapping_add(YEARS));
    let mut card = vec![0xff; CARD];
    let head = &mut card[..BLOCK];
    head[..34].fill(0);
    head[..12].copy_from_slice(&serial(slot));
    put(head, 34, CARD >> 17);
    put(head, 36, 0);
    let [a, b] = sums(&head[..508]);
    put(head, 508, a);
    put(head, 510, b);

    for (age, b) in DIRECTORY.into_iter().enumerate() {
        let directory = &mut card[b * BLOCK..][..BLOCK];
        if save.is_some() {
            let e = &mut directory[..ENTRY];
            e.fill(0);
            e[..6].copy_from_slice(GAME);
            e[6..8].copy_from_slice(&[0xff, 1]);
            e[8..16].copy_from_slice(NAME);
            e[0x28..0x2c].copy_from_slice(&seconds.to_be_bytes());
            // Where its pictures are, how they are made and how long each is shown, and that it stays on this card.
            e[0x2f] = 0x40;
            put(e, 0x30, 0x0a);
            put(e, 0x32, 0x0f);
            e[0x34] = 0x0c;
            put(e, 0x36, FIRST);
            put(e, 0x38, BLOCKS);
            put(e, 0x3a, 0xffff);
        }
        put(directory, BLOCK - 6, age);
        let [a, b] = sums(&directory[..BLOCK - 4]);
        put(directory, BLOCK - 4, a);
        put(directory, BLOCK - 2, b);
    }
    for (age, b) in CHAINS.into_iter().enumerate() {
        let chains = &mut card[b * BLOCK..][..BLOCK];
        chains.fill(0);
        let used = if save.is_some() { BLOCKS } else { 0 };
        put(chains, 4, age);
        put(chains, 6, CARD / BLOCK - FIRST - used);
        put(chains, 8, FIRST + used - 1);
        for i in 0..used {
            let next = if i + 1 == used { 0xffff } else { FIRST + i + 1 };
            put(chains, 10 + i * 2, next);
        }
        let [a, b] = sums(&chains[4..]);
        put(chains, 0, a);
        put(chains, 2, b);
    }
    if let Some(save) = save {
        let file = &mut card[FIRST * BLOCK..][..BLOCKS * BLOCK];
        file.fill(0);
        let variables = save.bytes();
        for at in VARIABLES_AT {
            put_part(file, at, VARIABLES_BLOCKS, 1, &variables);
        }
        let mut picture = Vec::new();
        if !save.picture.is_empty() && save.picture.len() <= PICTURE {
            picture.extend((save.picture.len() as u32).to_be_bytes());
            picture.resize(PICTURE_HEAD, 0);
            picture.extend(&save.picture);
        }
        // (As long as nothing was painted it is nobody's.)
        let kind = if picture.is_empty() { 0 } else { 2 };
        put_part(file, PICTURE_AT, PICTURE_BLOCKS, kind, &picture);
    }
    card
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Value;

    #[test]
    fn cards() {
        assert_eq!(read(&vec![0xff; CARD]), Found::Nothing);
        assert_eq!(read(&write(None, &[0; 12])), Found::Nothing);
        let mut save = Save::default();
        save.set(393, Value::Whole(3));
        save.set(284, Value::Real(12.25));
        save.picture = (0..PICTURE).map(|i| i as u8).collect();
        let mut card = write(Some(&save), &[0; 12]);
        assert_eq!(read(&card), Found::Save(Box::new(save.clone())));
        // One of the two is enough.
        card[(FIRST + 1) * BLOCK + 100] ^= 1;
        assert_eq!(read(&card), Found::Save(Box::new(save)));
        card[(FIRST + 20) * BLOCK + 100] ^= 1;
        assert_eq!(read(&card), Found::Broken);
    }
}
