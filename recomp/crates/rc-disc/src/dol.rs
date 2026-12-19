// SPDX-License-Identifier: MIT
//! The DOL, the console's executable: up to 7 sections of code and 11 of data, zeros, and where to start.

use crate::{bad, be32, Error};

pub const HEADER: usize = 0x100;
const CODE: usize = 7;
const SECTIONS: usize = 18;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub code: bool,
    pub addr: u32,
    pub data: Vec<u8>,
}

impl Section {
    pub fn end(&self) -> u32 {
        self.addr + self.data.len() as u32
    }

    pub fn contains(&self, addr: u32) -> bool {
        (self.addr..self.end()).contains(&addr)
    }

    /// The whole words in it, with their addresses.
    pub fn words(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        let words = self.data.as_chunks::<4>().0.iter().enumerate();
        words.map(|(i, w)| (self.addr + i as u32 * 4, be32(w, 0)))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dol {
    /// By their addresses.
    pub sections: Vec<Section>,
    /// What is set to zero: where, and how many bytes. Sections may lie within and come later.
    pub bss: (u32, u32),
    pub entry: u32,
}

/// (file offset, address, size) of section `i`.
fn section(head: &[u8], i: usize) -> (usize, u32, usize) {
    let at = |table: usize| be32(head, table + i * 4);
    (at(0) as usize, at(0x48), at(0x90) as usize)
}

/// How long the file is whose header this is.
pub fn size(head: &[u8]) -> Result<usize, Error> {
    if head.len() < HEADER {
        return bad("the executable's header is not whole");
    }
    let ends = (0..SECTIONS).map(|i| section(head, i));
    let end = ends.filter(|s| s.2 != 0).map(|s| s.0 + s.2).max();
    match end {
        Some(n) if n <= 32 << 20 => Ok(n.max(HEADER)),
        _ => bad("the executable's header makes no sense"),
    }
}

impl Dol {
    pub fn parse(file: &[u8]) -> Result<Dol, Error> {
        if size(file)? > file.len() {
            return bad("the executable is not whole");
        }
        let mut sections = Vec::new();
        for i in 0..SECTIONS {
            let (from, addr, size) = section(file, i);
            if size == 0 {
                continue;
            }
            if !addr.is_multiple_of(4) || addr.checked_add(size as u32).is_none() {
                return bad(format!("section {i} of the executable is at {addr:#x}"));
            }
            sections.push(Section {
                code: i < CODE,
                addr,
                data: file[from..from + size].to_vec(),
            });
        }
        sections.sort_by_key(|s| s.addr);
        if sections.windows(2).any(|w| w[0].end() > w[1].addr) {
            return bad("the executable's sections lie over each other");
        }
        Ok(Dol {
            sections,
            bss: (be32(file, 0xd8), be32(file, 0xdc)),
            entry: be32(file, 0xe0),
        })
    }

    pub fn code(&self) -> impl Iterator<Item = &Section> {
        self.sections.iter().filter(|s| s.code)
    }

    /// The instruction at `addr`, if code is there.
    pub fn instruction(&self, addr: u32) -> Option<u32> {
        let s = self.code().find(|s| s.contains(addr))?;
        let at = (addr - s.addr) as usize;
        (addr.is_multiple_of(4) && at + 4 <= s.data.len()).then(|| be32(&s.data, at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> Vec<u8> {
        let mut f = vec![0; HEADER + 12];
        let mut put = |at: usize, v: u32| f[at..at + 4].copy_from_slice(&v.to_be_bytes());
        put(0, 0x100); // code 0
        put(0x48, 0x8000_4000);
        put(0x90, 8);
        put(7 * 4, 0x108); // data 0
        put(0x48 + 7 * 4, 0x8000_3000);
        put(0x90 + 7 * 4, 4);
        put(0xd8, 0x8000_5000);
        put(0xdc, 0x20);
        put(0xe0, 0x8000_4004);
        put(0x100, 1);
        put(0x104, 2);
        put(0x108, 3);
        f
    }

    #[test]
    fn sections_are_read() {
        let f = file();
        assert_eq!(size(&f).unwrap(), f.len());
        let d = Dol::parse(&f).unwrap();
        assert_eq!((d.entry, d.bss), (0x8000_4004, (0x8000_5000, 0x20)));
        assert_eq!(d.sections[0].addr, 0x8000_3000);
        assert!(!d.sections[0].code);
        assert_eq!(d.instruction(0x8000_4004), Some(2));
        assert_eq!(d.instruction(0x8000_4008), None);
        assert_eq!(d.instruction(0x8000_3000), None);
        let words: Vec<_> = d.sections[1].words().collect();
        assert_eq!(words, [(0x8000_4000, 1), (0x8000_4004, 2)]);
    }

    #[test]
    fn half_a_file_is_an_error() {
        let f = file();
        assert!(Dol::parse(&f[..f.len() - 1]).is_err());
        assert!(Dol::parse(&f[..10]).is_err());
        assert!(Dol::parse(&[0xff; 0x200]).is_err());
    }
}
