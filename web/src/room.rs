// SPDX-License-Identifier: MIT
//! Translated code put into a program that has room for it, for systems that let no program make code (`app/src/room.rs`).
//! In an archive the program stands as it is, not packed, so the room is found in there.

const EMPTY: &[u8; 8] = b"RCSPACE\0";
const FILLED: &[u8; 8] = b"RCCODES\0";
/// Where the code begins in the room.
const CODE: usize = 64;
const NO_ROOM: &str = "the program has no room for the code";

/// Put `code` into the room in `archive`, and set right what the archive says of the program's checksum. The error says what
/// is wrong.
pub fn fill(archive: &mut [u8], code: &[u8]) -> Result<(), &'static str> {
    let mut files = files(archive).into_iter();
    let file = files.find(|f| room(&archive[f.data.clone()]).is_some());
    let file = file.ok_or(NO_ROOM)?;
    fill_program(&mut archive[file.data.clone()], code)?;
    let mut sum = flate2::Crc::new();
    sum.update(&archive[file.data]);
    for place in file.sums {
        archive[place..place + 4].copy_from_slice(&sum.sum().to_le_bytes());
    }
    Ok(())
}

/// The same for a program that is in no archive.
pub fn fill_program(program: &mut [u8], code: &[u8]) -> Result<(), &'static str> {
    let at = room(program).ok_or(NO_ROOM)?;
    let size = u32::from_le_bytes(program[at + 8..at + 12].try_into().expect("four")) as usize;
    if CODE + code.len() > size {
        return Err("the code is larger than the room for it");
    }
    program[at..at + 8].copy_from_slice(FILLED);
    program[at + 8..at + 12].copy_from_slice(&(code.len() as u32).to_le_bytes());
    program[at + CODE..at + CODE + code.len()].copy_from_slice(code);
    Ok(())
}

/// Where the mark of an empty room is in a program.
fn room(program: &[u8]) -> Option<usize> {
    // (Its text says the mark too, but without a size behind it that fits.)
    let mut from = 0;
    while let Some(i) = program[from..].windows(8).position(|w| w == EMPTY) {
        let at = from + i;
        let size = program.get(at + 8..at + 12)?;
        let size = u32::from_le_bytes(size.try_into().expect("four")) as usize;
        if size > CODE
            && at + size <= program.len()
            && program[at + 16..at + size].iter().all(|b| *b == 0)
        {
            return Some(at);
        }
        from = at + 8;
    }
    None
}

struct File {
    data: std::ops::Range<usize>,
    /// Where its checksum stands.
    sums: [usize; 2],
}

/// The files of an archive that are not packed.
fn files(archive: &[u8]) -> Vec<File> {
    let half = |at: usize| usize::from(archive[at]) | usize::from(archive[at + 1]) << 8;
    let word = |at: usize| half(at) | half(at + 2) << 16;
    let Some(end) = archive.len().checked_sub(22) else {
        return Vec::new();
    };
    let (mut at, mut out) = (word(end + 16), Vec::new());
    while at + 46 <= end && word(at) == 0x0201_4b50 {
        let (size, local) = (word(at + 24), word(at + 42));
        if half(at + 10) == 0 && local + 30 <= end {
            let data = local + 30 + half(local + 26) + half(local + 28);
            if data + size <= end {
                out.push(File {
                    data: data..data + size,
                    sums: [local + 14, at + 16],
                });
            }
        }
        at += 46 + half(at + 28) + half(at + 30) + half(at + 32);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip::{around, Entry};

    /// An archive with one file.
    fn archive(data: &[u8]) -> Vec<u8> {
        let mut empty = 0x0605_4b50u32.to_le_bytes().to_vec();
        empty.resize(22, 0);
        let entry = Entry {
            name: "a/program".into(),
            size: data.len() as u32,
            crc: 0,
        };
        let parts = around(&empty, &[entry], 1).unwrap();
        [&parts[0], data, &parts[1]].concat()
    }

    fn program() -> Vec<u8> {
        let mut p = b"its text: RCSPACE\0 and more text, many bytes of it ...".to_vec();
        p.resize(100, 7);
        p.extend(EMPTY);
        p.extend(500u32.to_le_bytes());
        p.resize(600, 0);
        p.extend([9; 50]);
        p
    }

    #[test]
    fn the_code_goes_into_the_room() {
        let before = program();
        let mut all = archive(&before);
        fill(&mut all, b"the code").unwrap();
        let file = files(&all).remove(0);
        let now = &all[file.data.clone()];
        assert_eq!(&now[100..112], b"RCCODES\0\x08\0\0\0");
        assert_eq!(&now[164..172], b"the code");
        assert_eq!((&now[..100], &now[600..]), (&before[..100], &before[600..]));
        let mut sum = flate2::Crc::new();
        sum.update(now);
        for at in file.sums {
            assert_eq!(all[at..at + 4], sum.sum().to_le_bytes());
        }
        // It is full now; and another one is too small.
        assert!(fill(&mut all, b"").is_err());
        assert!(fill(&mut archive(&before), &[1; 437]).is_err());
        assert!(fill(&mut archive(&before), &[1; 436]).is_ok());
    }
}
