// SPDX-License-Identifier: MIT
//! Files put into a ZIP archive that is there already.
//!
//! They are not packed and not even looked at: only what stands around them is made here. So an image of more than a
//! gigabyte never is in memory, the browser takes it from the player's file when the archive is saved.

/// A new file.
pub struct Entry {
    pub name: String,
    pub size: u32,
    pub crc: u32,
}

const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
/// The end's size, without a remark.
const TAIL: usize = 22;
/// The first of January 1980: the same archive each time.
const DATE: u16 = 0x0021;
/// The version that is needed (1.0), and who made it: Unix, so that the files' rights count.
const NEEDS: u16 = 10;
const MADE: u16 = 3 << 8 | 20;
/// A file everybody may read.
const RIGHTS: u32 = 0o100_644 << 16;
/// Names are UTF-8.
const UTF8: u16 = 1 << 11;

/// What stands before each new file, and last what stands after them all. None: `archive` is no archive we can add to, or
/// it gets too large.
///
/// Each file's data begins at a multiple of `whole`: Android wants that of its apps.
pub fn around(archive: &[u8], entries: &[Entry], whole: usize) -> Option<Vec<Vec<u8>>> {
    let tail = archive.len().checked_sub(TAIL)?;
    let end = &archive[tail..];
    let word = |at: usize| u32::from_le_bytes(end[at..at + 4].try_into().expect("four"));
    let half = |at: usize| u16::from_le_bytes(end[at..at + 2].try_into().expect("two"));
    // (No remark, one part.)
    if word(0) != END || half(20) != 0 || half(8) != half(10) {
        return None;
    }
    let (count, size, start) = (half(10), word(12) as usize, word(16) as usize);
    if start.checked_add(size)? != tail {
        return None;
    }
    let mut central = archive[start..tail].to_vec();
    let mut out = Vec::new();
    // What was before goes on up to its list of files.
    let mut before = archive[..start].to_vec();
    let mut at = start as u64;
    for e in entries {
        let offset = u32::try_from(at).ok()?;
        // From "version needed" to the name's length, the same in both places.
        let mut head = Vec::new();
        for v in [NEEDS, UTF8, 0, 0, DATE] {
            head.extend(v.to_le_bytes());
        }
        for v in [e.crc, e.size, e.size] {
            head.extend(v.to_le_bytes());
        }
        head.extend(u16::try_from(e.name.len()).ok()?.to_le_bytes());
        let local = before.len();
        before.extend(LOCAL.to_le_bytes());
        before.extend(&head);
        // (Something is put between the name and the data: at least the four bytes that say what it is.)
        let data = (at as usize + 30 + e.name.len()) % whole;
        let fill = match (whole - data) % whole {
            0 => 0,
            n if n < 4 => n + whole,
            n => n,
        };
        before.extend(u16::try_from(fill).ok()?.to_le_bytes());
        before.extend(e.name.bytes());
        if fill > 0 {
            // (Android's own tool calls it so.)
            before.extend(0xd935u16.to_le_bytes());
            before.extend((fill as u16 - 4).to_le_bytes());
            before.resize(before.len() + fill - 4, 0);
        }
        at += (before.len() - local) as u64 + u64::from(e.size);
        out.push(std::mem::take(&mut before));
        central.extend(CENTRAL.to_le_bytes());
        central.extend(MADE.to_le_bytes());
        central.extend(&head);
        // Nothing after the name, no remark, the first part, nothing about what is in it.
        central.extend([0; 8]);
        central.extend(RIGHTS.to_le_bytes());
        central.extend(offset.to_le_bytes());
        central.extend(e.name.bytes());
    }
    let count = count.checked_add(u16::try_from(entries.len()).ok()?)?;
    let size = u32::try_from(central.len()).ok()?;
    before.extend(central);
    before.extend(END.to_le_bytes());
    before.extend([0; 4]);
    before.extend([count, count].map(u16::to_le_bytes).concat());
    before.extend(size.to_le_bytes());
    before.extend(u32::try_from(at).ok()?.to_le_bytes());
    before.extend([0; 2]);
    out.push(before);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(b: &[u8], at: usize) -> usize {
        u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize
    }

    fn half(b: &[u8], at: usize) -> usize {
        u16::from_le_bytes(b[at..at + 2].try_into().unwrap()).into()
    }

    /// The names and contents, by the list at the end.
    fn read(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
        let end = zip.len() - TAIL;
        assert_eq!(word(zip, end), END as usize);
        let mut at = word(zip, end + 16);
        let files = (0..half(zip, end + 10)).map(|_| {
            assert_eq!(word(zip, at), CENTRAL as usize);
            let (size, name, local) = (word(zip, at + 24), half(zip, at + 28), word(zip, at + 42));
            let name = &zip[at + 46..at + 46 + name];
            at += 46 + name.len();
            assert_eq!(word(zip, local), LOCAL as usize);
            assert_eq!(&zip[local + 30..local + 30 + name.len()], name);
            let data = local + 30 + name.len();
            let name = String::from_utf8(name.to_vec()).unwrap();
            (name, zip[data..data + size].to_vec())
        });
        let files = files.collect();
        assert_eq!(at, end);
        files
    }

    fn add(zip: &[u8], files: &[(&str, &[u8])]) -> Vec<u8> {
        let entries: Vec<_> = files
            .iter()
            .map(|(name, data)| Entry {
                name: (*name).into(),
                size: data.len() as u32,
                crc: 0,
            })
            .collect();
        let around = around(zip, &entries, 1).unwrap();
        let data = files.iter().map(|f| f.1).chain([&[][..]]);
        around.iter().zip(data).fold(Vec::new(), |mut all, (a, d)| {
            all.extend(a);
            all.extend(d);
            all
        })
    }

    #[test]
    fn files_are_added() {
        let mut empty = END.to_le_bytes().to_vec();
        empty.resize(TAIL, 0);
        let first = add(&empty, &[("a/program", b"1234")]);
        let all = add(&first, &[("a/disc.iso", b"the disc"), ("a/code", b"")]);
        let want: [(&str, &[u8]); 3] = [
            ("a/program", b"1234"),
            ("a/disc.iso", b"the disc"),
            ("a/code", b""),
        ];
        assert_eq!(read(&all), want.map(|(n, d)| (n.to_owned(), d.to_vec())));
    }

    #[test]
    fn what_cannot_be_added_to() {
        assert!(around(b"nothing", &[], 1).is_none());
        let mut empty = END.to_le_bytes().to_vec();
        empty.resize(TAIL, 0);
        let large = || Entry {
            name: "x".into(),
            size: 3 << 30,
            crc: 0,
        };
        assert!(around(&empty, &[large()], 1).is_some());
        assert!(around(&empty, &[large(), large(), large()], 1).is_none());
        // A list that is not there.
        empty[16] = 1;
        assert!(around(&empty, &[], 1).is_none());
    }
}
