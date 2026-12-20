// SPDX-License-Identifier: MIT
//! A file in a ZIP archive that is there as it is, not packed: an image in an app, which is such an archive.

use crate::image::Source;
use std::io::{self, Read, Seek, SeekFrom};

/// A part of another file.
pub struct Part<S> {
    inner: S,
    from: u64,
    size: u64,
    at: u64,
}

impl<S: Read + Seek> Read for Part<S> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = (out.len() as u64).min(self.size.saturating_sub(self.at)) as usize;
        if n == 0 {
            return Ok(0);
        }
        self.inner.seek(SeekFrom::Start(self.from + self.at))?;
        let n = self.inner.read(&mut out[..n])?;
        self.at += n as u64;
        Ok(n)
    }
}

impl<S> Seek for Part<S> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.size.checked_add_signed(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
        };
        self.at = at.ok_or_else(|| io::Error::other("before the file's beginning"))?;
        Ok(self.at)
    }
}

/// The file `name` of an archive; none if it is not there, or packed, or this is no archive.
pub fn part<S: Source>(mut archive: S, name: &str) -> Option<Part<S>> {
    let half = |b: &[u8], at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
    let word = |b: &[u8], at: usize| u32::from(half(b, at)) | u32::from(half(b, at + 2)) << 16;
    let read = |archive: &mut S, at: u64, size: usize| {
        let mut b = vec![0; size];
        archive.seek(SeekFrom::Start(at)).ok()?;
        archive.read_exact(&mut b).ok()?;
        Some(b)
    };
    // The end: 22 bytes and a remark.
    let length = archive.seek(SeekFrom::End(0)).ok()?;
    let tail = length.min(22 + 0xffff);
    let end = read(&mut archive, length - tail, tail as usize)?;
    let last = end.len().checked_sub(22)?;
    let at = (0..=last).rev().find(|&i| word(&end, i) == 0x0605_4b50)?;
    let (size, from) = (word(&end, at + 12), word(&end, at + 16));
    let list = read(&mut archive, from.into(), size as usize)?;
    let mut at = 0;
    while at + 46 <= list.len() && word(&list, at) == 0x0201_4b50 {
        let long = |i: usize| usize::from(half(&list, at + i));
        let (n, more) = (long(28), long(30) + long(32));
        let packed = half(&list, at + 10) != 0;
        if list.get(at + 46..at + 46 + n)? == name.as_bytes() && !packed {
            let size = word(&list, at + 24).into();
            let local = u64::from(word(&list, at + 42));
            let head = read(&mut archive, local, 30)?;
            let before = 30 + u64::from(half(&head, 26)) + u64::from(half(&head, 28));
            return Some(Part {
                inner: archive,
                from: local + before,
                size,
                at: 0,
            });
        }
        at += 46 + n + more;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// An archive of files that are not packed.
    fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
        let (mut out, mut list) = (Vec::new(), Vec::new());
        for (name, data) in files {
            let mut head = vec![0; 22];
            head[14..18].copy_from_slice(&(data.len() as u32).to_le_bytes());
            head[18..22].copy_from_slice(&(data.len() as u32).to_le_bytes());
            head.extend((name.len() as u16).to_le_bytes());
            // (Four bytes more, as they are put there to bring the data to a whole address.)
            let at = out.len() as u32;
            out.extend(0x0403_4b50u32.to_le_bytes());
            out.extend(&head);
            out.extend([4, 0]);
            out.extend(name.bytes());
            out.extend([0; 4]);
            out.extend(*data);
            list.extend(0x0201_4b50u32.to_le_bytes());
            list.extend([0; 2]);
            list.extend(&head);
            list.extend([0; 16]);
            let end = list.len();
            list[end - 4..].copy_from_slice(&at.to_le_bytes());
            list.extend(name.bytes());
        }
        let (from, size) = (out.len() as u32, list.len() as u32);
        out.extend(list);
        out.extend(0x0605_4b50u32.to_le_bytes());
        out.extend([0; 8]);
        out.extend(size.to_le_bytes());
        out.extend(from.to_le_bytes());
        out.extend([0; 2]);
        out
    }

    #[test]
    fn a_file_is_found_and_read() {
        let all = archive(&[
            ("a", b"first"),
            ("assets/game.iso", b"the image"),
            ("z", b""),
        ]);
        let mut p = part(Cursor::new(all.clone()), "assets/game.iso").unwrap();
        let mut text = String::new();
        p.read_to_string(&mut text).unwrap();
        assert_eq!(text, "the image");
        assert_eq!(p.seek(SeekFrom::End(-5)).unwrap(), 4);
        text.clear();
        p.read_to_string(&mut text).unwrap();
        assert_eq!(text, "image");
        assert!(part(Cursor::new(all), "assets/other").is_none());
        assert!(part(Cursor::new(b"no archive".to_vec()), "a").is_none());
    }
}
