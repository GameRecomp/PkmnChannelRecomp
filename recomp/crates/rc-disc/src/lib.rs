// SPDX-License-Identifier: MIT
//! A GameCube disc: the image it comes in ([`image`]), the files on it, and the executable ([`dol`]).

pub mod archive;
pub mod dol;
pub mod image;

pub use dol::{Dol, Section};
pub use image::Image;

use std::fmt;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    /// The image is packed in a way we do not read: its name.
    Packed(&'static str),
    /// It is no GameCube disc.
    Other,
    /// What is wrong with the image.
    Bad(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => e.fmt(f),
            Error::Packed(what) => write!(f, "an image as {what} cannot be read"),
            Error::Other => f.write_str("this is no GameCube disc"),
            Error::Bad(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

pub(crate) fn bad<T>(what: impl Into<String>) -> Result<T, Error> {
    Err(Error::Bad(what.into()))
}

pub(crate) fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The word at 0x1c of every GameCube disc.
const MAGIC: u32 = 0xc233_9f3d;

/// A file on the disc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// From the root, with `/` between the folders and none before the first.
    pub path: String,
    pub offset: u32,
    pub size: u32,
}

/// A disc whose header and list of files were read.
pub struct Disc {
    image: Image,
    /// The game's and its maker's letters.
    pub id: String,
    pub number: u8,
    pub revision: u8,
    pub title: String,
    /// Where the executable is.
    pub dol: u32,
    /// The file list: where, how long, and how long the longest of all the game's discs.
    pub fst: (u32, u32, u32),
    pub files: Vec<File>,
}

impl Disc {
    pub fn open(path: &std::path::Path) -> Result<Disc, Error> {
        Disc::new(Image::open(path)?)
    }

    pub fn new(mut image: Image) -> Result<Disc, Error> {
        let head = image.bytes(0, 0x440)?;
        if be32(&head, 0x1c) != MAGIC {
            return Err(Error::Other);
        }
        let id = head[..6]
            .iter()
            .map(|&b| if b.is_ascii_graphic() { b as char } else { '?' })
            .collect();
        let end = head[0x20..0x400].iter().position(|&b| b == 0);
        let title = String::from_utf8_lossy(&head[0x20..0x20 + end.unwrap_or(0x3e0)]).into_owned();
        let fst = (be32(&head, 0x424), be32(&head, 0x428), be32(&head, 0x42c));
        if fst.1 > 16 << 20 {
            return bad("the disc's file list is too long");
        }
        let list = image.bytes(fst.0.into(), fst.1 as usize)?;
        Ok(Disc {
            id,
            number: head[6],
            revision: head[7],
            title,
            dol: be32(&head, 0x420),
            fst,
            files: files(&list)?,
            image,
        })
    }

    pub fn size(&self) -> u64 {
        self.image.size()
    }

    /// Fill `out` with what is at `offset`.
    pub fn read(&mut self, offset: u64, out: &mut [u8]) -> Result<(), Error> {
        self.image.read(offset, out)
    }

    pub fn bytes(&mut self, offset: u64, size: usize) -> Result<Vec<u8>, Error> {
        self.image.bytes(offset, size)
    }

    /// The file of this path, whatever its case.
    pub fn file(&self, path: &str) -> Option<&File> {
        self.files
            .iter()
            .find(|f| f.path.eq_ignore_ascii_case(path))
    }

    /// The content of all files whose path begins so.
    pub fn all(&mut self, begin: &str) -> Result<Vec<Vec<u8>>, Error> {
        let files = self.files.iter().filter(|f| f.path.starts_with(begin));
        let places: Vec<_> = files.map(|f| (f.offset.into(), f.size as usize)).collect();
        places
            .into_iter()
            .map(|(offset, size)| self.bytes(offset, size))
            .collect()
    }

    /// The executable the console starts.
    pub fn executable(&mut self) -> Result<Vec<u8>, Error> {
        let head = self.bytes(self.dol.into(), dol::HEADER)?;
        let size = dol::size(&head)?;
        self.bytes(self.dol.into(), size)
    }
}

/// The list of files: entries of 12 bytes (a byte that says folder, three for the name's place; for a file
/// its offset and size, for a folder its parent and the entry after its last), then the names.
fn files(list: &[u8]) -> Result<Vec<File>, Error> {
    let broken = || Error::Bad("the disc's file list is broken".into());
    if list.len() < 12 {
        return Err(broken());
    }
    let count = be32(list, 8) as usize;
    let names = count.checked_mul(12).filter(|&n| n <= list.len());
    let names = &list[names.ok_or_else(broken)?..];
    let mut files = Vec::new();
    // The folders we are in: where each ends, and how long the path was before it.
    let mut open: Vec<(usize, usize)> = Vec::new();
    let mut path = String::new();
    for i in 1..count {
        while open.last().is_some_and(|&(end, _)| i >= end) {
            path.truncate(open.pop().expect("just looked at").1);
        }
        let e = &list[i * 12..i * 12 + 12];
        let name = names
            .get((be32(e, 0) & 0xff_ffff) as usize..)
            .ok_or_else(broken)?;
        let end = name.iter().position(|&b| b == 0).ok_or_else(broken)?;
        let name = String::from_utf8_lossy(&name[..end]);
        if e[0] != 0 {
            open.push((be32(e, 8) as usize, path.len()));
            path.push_str(&name);
            path.push('/');
        } else {
            files.push(File {
                path: format!("{path}{name}"),
                offset: be32(e, 4),
                size: be32(e, 8),
            });
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list: a file, a folder with a folder with a file, and a file after them.
    pub(crate) fn list() -> Vec<u8> {
        let mut names = Vec::new();
        let mut name = |s: &str| {
            let at = names.len() as u32;
            names.extend(s.bytes());
            names.push(0);
            at
        };
        const D: u32 = 1 << 24;
        let entries = [
            [D, 0, 6],
            [name("a.bin"), 0x1000, 5],
            [D | name("pch"), 0, 5],
            [D | name("x"), 2, 5],
            [name("deep"), 0x2000, 6],
            [name("last"), 0x3000, 7],
        ];
        let mut out: Vec<u8> = entries
            .iter()
            .flatten()
            .flat_map(|w| w.to_be_bytes())
            .collect();
        out.extend(names);
        out
    }

    #[test]
    fn files_have_their_folders() {
        let f: Vec<_> = files(&list())
            .unwrap()
            .into_iter()
            .map(|f| (f.path, f.offset))
            .collect();
        let want = [("a.bin", 0x1000), ("pch/x/deep", 0x2000), ("last", 0x3000)];
        assert_eq!(f, want.map(|(p, o)| (p.to_string(), o)));
    }

    #[test]
    fn a_broken_list_is_an_error() {
        let whole = list();
        for n in 0..whole.len() {
            // (Only the last name's end can be missing unseen.)
            let _ = files(&whole[..n]);
        }
        assert!(files(&whole[..40]).is_err());
    }
}
