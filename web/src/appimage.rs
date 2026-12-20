// SPDX-License-Identifier: MIT
//! Linux: one file with everything in it, an AppImage. That is a small program (the AppImage project's runtime), which mounts
//! what is behind it, a SquashFS image, and starts `AppRun` in there.
//!
//! The image is written here, with nothing packed and all files in one folder: so the player's file needs not be in memory,
//! and the browser takes it from where it is. What we have written can be read again, to put more files into it.
//!
//! It has, in this order: the superblock (96 bytes), the files' data, the table of inodes, the folder's list, the table of
//! owners. Tables are in blocks of 8 KiB at most, each after its length (the top bit: not packed).

/// A file: its name, its rights, and what is in it.
pub struct File {
    pub name: String,
    pub mode: u16,
    pub data: Data,
}

pub enum Data {
    Here(Vec<u8>),
    /// The player's, of so many bytes: it comes last.
    Elsewhere(u64),
}

const MAGIC: u32 = 0x7371_7368;
const SUPER: usize = 96;
const BLOCK_LOG: u16 = 17;
const BLOCK: u64 = 1 << BLOCK_LOG;
const META: usize = 8192;
/// Nothing is packed, no fragments, no more attributes.
const FLAGS: u16 = 0x0001 | 0x0002 | 0x0008 | 0x0010 | 0x0100 | 0x0200 | 0x0800;
const NONE: u64 = u64::MAX;
/// Of a block's size: it is not packed.
const PLAIN: u32 = 1 << 24;
const FOLDER: u16 = 1;
const FILE: u16 = 2;

/// A table in its blocks.
#[derive(Default)]
struct Table {
    out: Vec<u8>,
    block: Vec<u8>,
}

impl Table {
    /// Where the next byte will be: its block's place in the table, and its own in the block.
    fn place(&self) -> (u32, u16) {
        (self.out.len() as u32, self.block.len() as u16)
    }

    fn push(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            let n = (META - self.block.len()).min(data.len());
            self.block.extend(&data[..n]);
            data = &data[n..];
            if self.block.len() == META {
                self.flush();
            }
        }
    }

    fn flush(&mut self) {
        if !self.block.is_empty() {
            self.out
                .extend((self.block.len() as u16 | 0x8000).to_le_bytes());
            self.out.append(&mut self.block);
        }
    }

    fn end(mut self) -> Vec<u8> {
        self.flush();
        self.out
    }
}

/// What every inode begins with.
fn inode(kind: u16, mode: u16, number: u32) -> Vec<u8> {
    let mut out = Vec::new();
    // (The owner is the first one of the table, the time is none.)
    for v in [kind, mode, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    out.extend(number.to_le_bytes());
    out
}

/// The AppImage in two parts: what is before the player's file (or all that comes before the tables, if there is none) and
/// what is after it. None: it gets too large.
pub fn around(runtime: &[u8], mut files: Vec<File>) -> Option<[Vec<u8>; 2]> {
    // The list is by the names; the player's file has the last place among the data.
    files.sort_by(|a, b| a.name.cmp(&b.name));
    let mut before = vec![0; SUPER];
    let mut places = vec![(0, 0); files.len()];
    let mut elsewhere = 0;
    for (f, place) in files.iter().zip(&mut places) {
        if let Data::Here(data) = &f.data {
            *place = (before.len() as u64, data.len() as u64);
            before.extend(data);
        }
    }
    for (f, place) in files.iter().zip(&mut places) {
        if let Data::Elsewhere(size) = f.data {
            *place = (before.len() as u64, size);
            elsewhere += size;
        }
    }
    let data_end = before.len() as u64 + elsewhere;
    let root = files.len() as u32 + 1;
    // The inodes, and for the list where they are.
    let (mut inodes, mut list) = (Table::default(), Vec::new());
    let mut run: Option<(u32, u32, usize)> = None;
    for (i, (f, &(at, size))) in files.iter().zip(&places).enumerate() {
        let number = i as u32 + 1;
        let (block, offset) = inodes.place();
        // (Those in one block stand behind one head: how many, less one, the block, the first one's number.)
        match &mut run {
            Some((b, _, head)) if *b == block => {
                let count = u32::from_le_bytes(list[*head..*head + 4].try_into().ok()?) + 1;
                list[*head..*head + 4].copy_from_slice(&count.to_le_bytes());
            }
            _ => {
                run = Some((block, number, list.len()));
                for v in [0, block, number] {
                    list.extend(v.to_le_bytes());
                }
            }
        }
        let first = run.as_ref().map_or(number, |r| r.1);
        list.extend(offset.to_le_bytes());
        list.extend(((number - first) as i16).to_le_bytes());
        list.extend(FILE.to_le_bytes());
        list.extend((f.name.len() as u16 - 1).to_le_bytes());
        list.extend(f.name.bytes());
        let mut node = inode(FILE, f.mode, number);
        // Where its data begins; no fragment; its size; the sizes of its blocks.
        for v in [
            u32::try_from(at).ok()?,
            u32::MAX,
            0,
            u32::try_from(size).ok()?,
        ] {
            node.extend(v.to_le_bytes());
        }
        let mut left = size;
        while left > 0 {
            let n = left.min(BLOCK);
            node.extend((n as u32 | PLAIN).to_le_bytes());
            left -= n;
        }
        inodes.push(&node);
    }
    let root_place = inodes.place();
    let mut node = inode(FOLDER, 0o755, root);
    // The list's block, the folder's links, the list's size and three more, its place in the block, the folder above.
    node.extend(0u32.to_le_bytes());
    node.extend(2u32.to_le_bytes());
    node.extend(u16::try_from(list.len() + 3).ok()?.to_le_bytes());
    node.extend(0u16.to_le_bytes());
    node.extend((root + 1).to_le_bytes());
    inodes.push(&node);
    let mut listing = Table::default();
    listing.push(&list);
    let mut owners = Table::default();
    owners.push(&0u32.to_le_bytes());
    let mut after = inodes.end();
    let listing_at = data_end + after.len() as u64;
    after.extend(listing.end());
    let owner_at = data_end + after.len() as u64;
    after.extend(owners.end());
    let owners_at = data_end + after.len() as u64;
    after.extend(owner_at.to_le_bytes());
    let end = data_end + after.len() as u64;
    u32::try_from(end).ok()?;
    after.resize(after.len() + (end.next_multiple_of(4096) - end) as usize, 0);

    let mut head = Vec::new();
    for v in [MAGIC, root, 0, BLOCK as u32, 0] {
        head.extend(v.to_le_bytes());
    }
    // (The kind of packing that is not used; one owner; version 4.0.)
    for v in [1, BLOCK_LOG, FLAGS, 1, 4, 0] {
        head.extend(v.to_le_bytes());
    }
    let root_place = u64::from(root_place.0) << 16 | u64::from(root_place.1);
    for v in [
        root_place, end, owners_at, NONE, data_end, listing_at, NONE, NONE,
    ] {
        head.extend(v.to_le_bytes());
    }
    before[..SUPER].copy_from_slice(&head);
    Some([[runtime, &before].concat(), after])
}

/// An AppImage of ours apart: its runtime and its files.
pub fn open(image: &[u8]) -> Option<(&[u8], Vec<File>)> {
    // The runtime is a program, which ends with the table of its sections.
    let half = |b: &[u8], at: usize| Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?));
    let word = |b: &[u8], at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
    let long = |b: &[u8], at: usize| Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?));
    if image.get(..4)? != b"\x7fELF" {
        return None;
    }
    let sections = usize::from(half(image, 0x3a)?) * usize::from(half(image, 0x3c)?);
    let (runtime, all) = image.split_at_checked(long(image, 0x28)? as usize + sections)?;
    if word(all, 0)? != MAGIC || half(all, 24)? & 3 != 3 {
        return None;
    }
    let table = |from: u64, to: u64| {
        let mut rest = all.get(from as usize..to as usize)?;
        let mut out = Vec::new();
        while rest.len() > 2 {
            let n = usize::from(half(rest, 0)? & 0x7fff);
            out.extend(rest.get(2..2 + n)?);
            rest = &rest[2 + n..];
        }
        Some(out)
    };
    let (inodes_at, listing_at) = (long(all, 64)?, long(all, 72)?);
    let inodes = table(inodes_at, listing_at)?;
    let listing = table(listing_at, long(all, long(all, 48)? as usize)?)?;
    let (mut files, mut at) = (Vec::new(), 0);
    while at < listing.len() {
        let (count, block) = (word(&listing, at)? + 1, word(&listing, at + 4)? as usize);
        at += 12;
        for _ in 0..count {
            let offset = usize::from(half(&listing, at)?);
            let n = usize::from(half(&listing, at + 6)?) + 1;
            let name = String::from_utf8(listing.get(at + 8..at + 8 + n)?.to_vec()).ok()?;
            at += 8 + n;
            // (Each block has its length before it in the image, but not here.)
            let node = inodes.get(block / (META + 2) * META + offset..)?;
            let (from, size) = (word(node, 16)? as usize, word(node, 28)? as usize);
            files.push(File {
                name,
                mode: half(node, 2)?,
                data: Data::Here(all.get(from..from + size)?.to_vec()),
            });
        }
    }
    Some((runtime, files))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program that only says where it ends.
    fn runtime() -> Vec<u8> {
        let mut r = vec![0; 200];
        r[..4].copy_from_slice(b"\x7fELF");
        r[0x28..0x30].copy_from_slice(&72u64.to_le_bytes());
        r[0x3a..0x3c].copy_from_slice(&64u16.to_le_bytes());
        r[0x3c..0x3e].copy_from_slice(&2u16.to_le_bytes());
        r
    }

    fn file(name: &str, mode: u16, data: &[u8]) -> File {
        File {
            name: name.into(),
            mode,
            data: Data::Here(data.to_vec()),
        }
    }

    #[test]
    fn it_is_written_and_read_again() {
        let code: Vec<u8> = (0..300_000).map(|i| (i % 251) as u8).collect();
        let files = vec![
            file("AppRun", 0o755, &code),
            file("a.desktop", 0o644, b"text"),
        ];
        let alone = around(&runtime(), files).unwrap().concat();
        let (r, mut files) = open(&alone).unwrap();
        assert_eq!(r, runtime());
        // Another one is put in, larger than all of them: its inode goes over a block's end.
        let disc: Vec<u8> = (0..300_000_000u32).map(|i| (i >> 10) as u8).collect();
        files.push(File {
            name: "game.iso".into(),
            mode: 0o644,
            data: Data::Elsewhere(disc.len() as u64),
        });
        files.push(file("z", 0o600, b""));
        let [before, after] = around(r, files).unwrap();
        let all = [before, disc.clone(), after].concat();
        let (_, files) = open(&all).unwrap();
        let of = |name: &str| {
            let f = files.iter().find(|f| f.name == name).unwrap();
            let Data::Here(data) = &f.data else {
                panic!("it is here");
            };
            (f.mode, data)
        };
        assert!(of("AppRun") == (0o755, &code) && of("game.iso") == (0o644, &disc));
        assert_eq!(of("a.desktop"), (0o644, &b"text".to_vec()));
        assert_eq!(of("z"), (0o600, &Vec::new()));
        assert!(open(b"\x7fELF and no more").is_none());
        // What others make of it, where there is who can.
        let folder = std::env::temp_dir().join(format!("pkmnchannel-sqfs-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("image"), &all[200..]).unwrap();
        let run = std::process::Command::new("unsquashfs")
            .args(["-no-xattrs", "-d"])
            .arg(folder.join("out"))
            .arg(folder.join("image"))
            .output();
        if let Ok(run) = run {
            let said = String::from_utf8_lossy(&run.stderr);
            assert!(run.status.success(), "{said}");
            assert!(std::fs::read(folder.join("out/game.iso")).unwrap() == disc);
            assert!(std::fs::read(folder.join("out/AppRun")).unwrap() == code);
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
