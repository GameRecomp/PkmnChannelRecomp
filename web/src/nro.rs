// SPDX-License-Identifier: MIT
//! The Nintendo Switch: one file with everything in it, the program itself (`.nro`).
//!
//! Behind the program are its assets: a head that says where they are, its icon, its title, and a file system the program
//! finds as `romfs:`. That is written here, with the player's file as the only one, at the end: so the file needs not be in
//! memory. The translated code goes into the program's room (`room.rs`).

/// The assets' head: its mark, a version, and a place and a size each for the icon, the title and the file system.
const ASSETS: &[u8; 4] = b"ASET";
const HEAD: usize = 56;
/// The file system's head, and where its files begin.
const FS_HEAD: u64 = 80;
const FILES: u64 = 0x200;
const NONE: u32 = u32::MAX;
/// So many lists of names there are in each table of them: the least there may be.
const LISTS: u32 = 3;

fn word(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// What is before the player's file, of so many bytes, and what is after it. None: this is no program for the Switch.
pub fn around(program: &[u8], name: &str, size: u64) -> Option<[Vec<u8>; 2]> {
    if program.get(0x10..0x14)? != b"NRO0" {
        return None;
    }
    let (code, assets) = program.split_at_checked(word(program, 0x18)?)?;
    if assets.get(..4)? != ASSETS {
        return None;
    }
    // (Places and sizes have eight bytes, but nothing is so large here.)
    let part = |at: usize| {
        let from = word(assets, at)?;
        assets.get(from..from.checked_add(word(assets, at + 8)?)?)
    };
    let (icon, title) = (part(8)?, part(24)?);

    // The file system's tables: which folder has which name, the folders, the same for the files.
    let mut after = vec![0; (size.next_multiple_of(16) - size) as usize];
    let mut places = Vec::new();
    let mut table = |words: &[u32], name: &str| {
        places.push(size + FILES + after.len() as u64);
        let before = after.len();
        after.extend(words.iter().flat_map(|w| w.to_le_bytes()));
        after.extend(name.bytes());
        places.push((after.len() - before) as u64);
        after.resize(after.len().next_multiple_of(4), 0);
    };
    let lists = |parent: u32, name: &str| {
        let mix = |h: u32, c: u8| h.rotate_right(5) ^ u32::from(c);
        let mut lists = [NONE; LISTS as usize];
        lists[(name.bytes().fold(parent ^ 123_456_789, mix) % LISTS) as usize] = 0;
        lists
    };
    table(&lists(0, ""), "");
    // The root: the folder above (itself), the next one, its first folder, its first file, the next of its list, its name.
    table(&[0, NONE, NONE, 0, NONE, 0], "");
    table(&lists(0, name), "");
    // The file: its folder, the next one, where it is among the files, its size, the next of its list, its name.
    let [low, high] = [size as u32, (size >> 32) as u32];
    let long = name.len() as u32;
    table(&[0, NONE, 0, 0, low, high, NONE, long], name);

    let mut before = [code, ASSETS, &[0; 4]].concat();
    let icon_at = HEAD as u64;
    let title_at = icon_at + icon.len() as u64;
    let end = title_at + title.len() as u64;
    let files_at = end.next_multiple_of(16);
    let whole = FILES + size + after.len() as u64;
    for v in [
        icon_at,
        icon.len() as u64,
        title_at,
        title.len() as u64,
        files_at,
        whole,
    ] {
        before.extend(v.to_le_bytes());
    }
    before.extend([icon, title].concat());
    before.resize(code.len() + files_at as usize, 0);
    for v in [FS_HEAD].iter().chain(&places).chain(&[FILES]) {
        before.extend(v.to_le_bytes());
    }
    before.resize(code.len() + (files_at + FILES) as usize, 0);
    Some([before, after])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_found_again() {
        let mut program = vec![7; 100];
        program[0x10..0x14].copy_from_slice(b"NRO0");
        program[0x18..0x1c].copy_from_slice(&100u32.to_le_bytes());
        let code = program.clone();
        program.extend(b"ASET\0\0\0\0");
        for v in [56u64, 4, 60, 5, 65, 0] {
            program.extend(v.to_le_bytes());
        }
        program.extend(b"icontitle");
        let file = b"the player's file";
        let [before, after] = around(&program, "game.gcz", file.len() as u64).unwrap();
        let all = [&before[..], file, &after].concat();
        let long = |b: &[u8], at: usize| word(b, at).unwrap();
        assert_eq!(all[..100], code);
        let assets = &all[100..];
        assert_eq!(&assets[long(assets, 8)..][..4], b"icon");
        assert_eq!(&assets[long(assets, 24)..][..5], b"title");
        let fs = &assets[long(assets, 40)..];
        assert_eq!(fs.len(), long(fs, 0) - 80 + long(assets, 48));
        // As the console's library does it: by the root's first file, and by its name's list.
        let (root, names, files) = (long(fs, 24), long(fs, 40), long(fs, 56));
        assert_eq!((long(fs, root + 12), long(fs, 48)), (0, 12));
        let first = (0..3).filter(|i| long(fs, names + 4 * i) == 0).count();
        assert_eq!(first, 1);
        assert_eq!(&fs[files + 32..][..long(fs, files + 28)], b"game.gcz");
        let data = long(fs, 72) + long(fs, files + 8);
        assert_eq!(&fs[data..][..long(fs, files + 16)], file);
        assert!(around(&code, "x", 1).is_none() && around(b"none", "x", 1).is_none());
    }
}
