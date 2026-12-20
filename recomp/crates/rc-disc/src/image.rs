// SPDX-License-Identifier: MIT
//! What a disc comes in: the plain image, or GCZ (blocks packed with zlib).
//!
//! GCZ, all numbers little-endian: magic, kind, the packed size (u64), the size (u64), the block's size, the
//! number of blocks; then for each block where it begins (u64, its top bit: not packed), then each block's Adler-32 as
//! it is in the file, then the blocks.

use crate::{bad, Error};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub const GCZ: u32 = 0xb10b_c001;
const PLAIN: u64 = 1 << 63;
const HEADER: u64 = 32;

/// How other kinds begin.
const PACKED: [(&[u8], &str); 8] = [
    (b"RVZ\x01", "RVZ"),
    (b"WIA\x01", "WIA"),
    (b"CISO", "CISO"),
    (b"WBFS", "WBFS"),
    (b"PK\x03\x04", "ZIP"),
    (b"7z\xbc\xaf", "7z"),
    (b"Rar!", "RAR"),
    (b"MComprHD", "CHD"),
];

pub struct Image {
    source: Box<dyn Source>,
    kind: Kind,
}

/// Where an image is read from.
pub trait Source: Read + Seek + Send {}
impl<T: Read + Seek + Send> Source for T {}

enum Kind {
    Plain { size: u64 },
    Gcz(Gcz),
}

struct Gcz {
    size: u64,
    block: usize,
    /// Where each block begins, and the last one's end.
    starts: Vec<u64>,
    sums: Vec<u32>,
    data: u64,
    /// The blocks read last, the newest at the end.
    recent: Vec<(usize, Vec<u8>)>,
}

/// How many blocks are kept.
const RECENT: usize = 16;

impl Image {
    pub fn open(path: &Path) -> Result<Image, Error> {
        Image::new(Box::new(File::open(path)?))
    }

    pub fn new(mut source: Box<dyn Source>) -> Result<Image, Error> {
        let length = source.seek(SeekFrom::End(0))?;
        source.seek(SeekFrom::Start(0))?;
        let mut head = [0; HEADER as usize];
        if length < HEADER {
            return bad("the image is empty");
        }
        source.read_exact(&mut head)?;
        let u32_at = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().expect("four"));
        let u64_at = |at: usize| u64::from_le_bytes(head[at..at + 8].try_into().expect("eight"));
        if let Some((_, name)) = PACKED.iter().find(|p| head.starts_with(p.0)) {
            return Err(Error::Packed(name));
        }
        if u32_at(0) != GCZ {
            return Ok(Image {
                source,
                kind: Kind::Plain { size: length },
            });
        }
        let (packed, size, block, count) = (u64_at(8), u64_at(16), u32_at(24), u32_at(28));
        let data = HEADER + u64::from(count) * 12;
        if block == 0
            || block > 16 << 20
            || u64::from(count) != size.div_ceil(block.into())
            || data.checked_add(packed).is_none_or(|end| end > length)
        {
            return bad("the GCZ image is not whole");
        }
        let mut table = vec![0; count as usize * 12];
        source.read_exact(&mut table)?;
        let (starts, sums) = table.split_at(count as usize * 8);
        let starts = starts.as_chunks::<8>().0.iter();
        let mut starts: Vec<u64> = starts.map(|b| u64::from_le_bytes(*b)).collect();
        starts.push(packed);
        let sums = sums.as_chunks::<4>().0.iter();
        Ok(Image {
            kind: Kind::Gcz(Gcz {
                size,
                block: block as usize,
                starts,
                sums: sums.map(|b| u32::from_le_bytes(*b)).collect(),
                data,
                recent: Vec::new(),
            }),
            source,
        })
    }

    /// Of the disc, not of the file.
    pub fn size(&self) -> u64 {
        match &self.kind {
            Kind::Plain { size } => *size,
            Kind::Gcz(g) => g.size,
        }
    }

    pub fn bytes(&mut self, offset: u64, size: usize) -> Result<Vec<u8>, Error> {
        let mut out = vec![0; size];
        self.read(offset, &mut out)?;
        Ok(out)
    }

    pub fn read(&mut self, mut offset: u64, mut out: &mut [u8]) -> Result<(), Error> {
        let end = offset.checked_add(out.len() as u64);
        if end.is_none_or(|end| end > self.size()) {
            return bad(format!("{offset:#x} is behind the disc's end"));
        }
        match &mut self.kind {
            Kind::Plain { .. } => {
                self.source.seek(SeekFrom::Start(offset))?;
                self.source.read_exact(out)?;
            }
            Kind::Gcz(g) => {
                while !out.is_empty() {
                    let within = (offset % g.block as u64) as usize;
                    let block = g.get((offset / g.block as u64) as usize, &mut self.source)?;
                    let n = out.len().min(block.len() - within);
                    out[..n].copy_from_slice(&block[within..within + n]);
                    out = &mut out[n..];
                    offset += n as u64;
                }
            }
        }
        Ok(())
    }
}

impl Gcz {
    fn get(&mut self, n: usize, source: &mut dyn Source) -> Result<&[u8], Error> {
        if let Some(i) = self.recent.iter().position(|b| b.0 == n) {
            let b = self.recent.remove(i);
            self.recent.push(b);
        } else {
            let block = self.unpack(n, source)?;
            if self.recent.len() == RECENT {
                self.recent.remove(0);
            }
            self.recent.push((n, block));
        }
        Ok(&self.recent.last().expect("just put there").1)
    }

    fn unpack(&self, n: usize, source: &mut dyn Source) -> Result<Vec<u8>, Error> {
        let broken = |what: &str| Error::Bad(format!("block {n} of the image {what}"));
        let (from, to) = (self.starts[n] & !PLAIN, self.starts[n + 1] & !PLAIN);
        let size = to.checked_sub(from).filter(|&s| s <= self.block as u64 * 2);
        let mut raw = vec![0; size.ok_or_else(|| broken("has no sensible size"))? as usize];
        source.seek(SeekFrom::Start(self.data + from))?;
        source.read_exact(&mut raw)?;
        if adler32(&raw) != self.sums[n] {
            return Err(broken("is damaged"));
        }
        let mut block = if self.starts[n] & PLAIN != 0 {
            raw
        } else {
            let mut block = Vec::with_capacity(self.block);
            let mut unpacked = flate2::read::ZlibDecoder::new(&raw[..]).take(self.block as u64);
            unpacked
                .read_to_end(&mut block)
                .map_err(|_| broken("cannot be unpacked"))?;
            block
        };
        // The last one may hold less than a whole block.
        block.resize(self.block, 0);
        Ok(block)
    }
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    // As many as cannot overflow.
    for part in data.chunks(5552) {
        for &d in part {
            a += u32::from(d);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    b << 16 | a
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn gcz(disc: &[u8], block: usize) -> Vec<u8> {
        let (mut starts, mut sums, mut data) = (Vec::new(), Vec::new(), Vec::new());
        for (i, b) in disc.chunks(block).enumerate() {
            let mut b = b.to_vec();
            b.resize(block, 0);
            let mut start = data.len() as u64;
            // (Every third block as it is.)
            if i % 3 == 2 {
                start |= PLAIN;
            } else {
                let mut z = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
                z.write_all(&b).unwrap();
                b = z.finish().unwrap();
            }
            starts.push(start);
            sums.push(adler32(&b));
            data.extend(b);
        }
        let mut out = GCZ.to_le_bytes().to_vec();
        out.extend(0u32.to_le_bytes());
        out.extend((data.len() as u64).to_le_bytes());
        out.extend((disc.len() as u64).to_le_bytes());
        out.extend((block as u32).to_le_bytes());
        out.extend((starts.len() as u32).to_le_bytes());
        out.extend(starts.iter().flat_map(|s| s.to_le_bytes()));
        out.extend(sums.iter().flat_map(|s| s.to_le_bytes()));
        out.extend(data);
        out
    }

    fn disc() -> Vec<u8> {
        (0..10_000u32).map(|i| ((i * i) >> 5) as u8).collect()
    }

    #[test]
    fn a_packed_image_reads_as_the_plain_one() {
        let disc = disc();
        let mut plain = Image::new(Box::new(Cursor::new(disc.clone()))).unwrap();
        let mut packed = Image::new(Box::new(Cursor::new(gcz(&disc, 512)))).unwrap();
        assert_eq!(packed.size(), disc.len() as u64);
        for (at, n) in [(0, 10_000), (511, 2), (9_000, 1_000), (3, 0), (1024, 512)] {
            let want = &disc[at..at + n];
            assert_eq!(plain.bytes(at as u64, n).unwrap(), want);
            assert_eq!(packed.bytes(at as u64, n).unwrap(), want);
        }
        assert!(packed.bytes(9_999, 2).is_err());
        assert!(plain.bytes(u64::MAX, 2).is_err());
    }

    #[test]
    fn damage_is_noticed() {
        let mut file = gcz(&disc(), 512);
        assert!(Image::new(Box::new(Cursor::new(file[..file.len() - 1].to_vec()))).is_err());
        let at = file.len() - 10;
        file[at] ^= 1;
        let mut image = Image::new(Box::new(Cursor::new(file))).unwrap();
        assert!(image.bytes(0, 512).is_ok());
        assert!(image.bytes(9_900, 10).is_err());
    }

    #[test]
    fn other_kinds_are_named() {
        let mut file = vec![0; 2000];
        let open = |file: &[u8]| Image::new(Box::new(Cursor::new(file.to_vec())));
        assert!(open(&file).is_ok());
        file[..4].copy_from_slice(b"RVZ\x01");
        assert!(matches!(open(&file), Err(Error::Packed("RVZ"))));
    }

    #[test]
    fn the_checksum_is_adlers() {
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
    }
}
