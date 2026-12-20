// SPDX-License-Identifier: MIT
//! What the converter page (`web/site`) does with the player's disc image, in a worker of the browser: look whether it is
//! the game, translate its code, and say how both go into a program's archive. Nothing leaves the player's machine.

#[cfg(target_family = "wasm")]
mod play;
mod zip;

use js_sys::{Array, Function, Uint8Array};
use rc_disc::{Disc, Error, Image};
use rc_lift::{blob, Compiler, Target};
use rc_manifest::Manifest;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::io::{self, Read, Seek, SeekFrom};
use wasm_bindgen::prelude::*;

thread_local! {
    /// Gives so many bytes of the image from a place on: `(offset, size) => Uint8Array`.
    static READ: RefCell<Option<Function>> = const { RefCell::new(None) };
    /// Hears how far something is: `(done, all) => void`.
    static TELL: RefCell<Option<Function>> = const { RefCell::new(None) };
}

/// The player's file. It is a worker's, which may wait for a part of it.
struct File {
    at: u64,
    size: u64,
}

/// So much is asked for at once: each time costs.
const PART: usize = 1 << 20;

fn part(at: u64, size: usize) -> io::Result<Vec<u8>> {
    let given = READ.with_borrow(|read| {
        let read = read.as_ref()?;
        let given = read.call2(&JsValue::NULL, &(at as f64).into(), &(size as f64).into());
        given.ok()?.dyn_into::<Uint8Array>().ok()
    });
    let given = given.ok_or_else(|| io::Error::other("the browser does not give the file"))?;
    Ok(given.to_vec())
}

impl Read for File {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let left = self.size.saturating_sub(self.at);
        let size = (out.len() as u64).min(left) as usize;
        if size == 0 {
            return Ok(0);
        }
        let given = part(self.at, size)?;
        let size = given.len().min(size);
        out[..size].copy_from_slice(&given[..size]);
        self.at += size as u64;
        Ok(size)
    }
}

impl Seek for File {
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

fn tell(done: f64, all: f64) {
    TELL.with_borrow(|tell| {
        if let Some(tell) = tell {
            // (It only shows something.)
            let _ = tell.call2(&JsValue::NULL, &done.into(), &all.into());
        }
    });
}

/// The player's file, of `size` bytes: how it is read, and who hears how far something is.
#[wasm_bindgen]
pub fn take(read: Function, tell: Function) {
    READ.set(Some(read));
    TELL.set(Some(tell));
}

/// The game's executable on the image. An error is a word for the page, and what there is to say more: `packed RVZ`.
#[wasm_bindgen]
pub fn executable(size: f64) -> Result<Vec<u8>, String> {
    let file = File {
        at: 0,
        size: size as u64,
    };
    look(Box::new(file))
}

fn look(file: Box<dyn rc_disc::image::Source>) -> Result<Vec<u8>, String> {
    let wrong = |e| match e {
        Error::Packed(kind) => format!("packed {kind}"),
        Error::Other => "other ".to_owned(),
        e => format!("unreadable {e}"),
    };
    let mut disc = Image::new(file).and_then(Disc::new).map_err(wrong)?;
    let manifest = Manifest::pkmn_channel();
    let Some(variant) = manifest.by_disc(&disc.id) else {
        return Err(format!("other {}", disc.id));
    };
    let Some(dol) = variant.dol.as_ref().filter(|_| variant.supported) else {
        return Err(format!("version {}", disc.id));
    };
    let file = disc.executable().map_err(wrong)?;
    let hash: String = Sha256::digest(&file)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if hash != dol.sha256 {
        return Err("changed ".to_owned());
    }
    Ok(file)
}

/// The executable's code for a machine (`rc_lift::Target::name`), as the program reads it.
#[wasm_bindgen]
pub fn translate(executable: &[u8], machine: &str) -> Result<Vec<u8>, String> {
    let target = Target::from_name(machine).ok_or("no such machine")?;
    let compiler = Compiler::new(target, false).map_err(|e| e.to_string())?;
    let manifest = Manifest::pkmn_channel();
    let ours = manifest.variants.iter().find(|v| v.supported);
    let compiler = compiler.with_apart(ours.map_or_else(Vec::new, |v| v.patches.functions()));
    let told = |done: usize, all: usize| {
        if done.is_multiple_of(64) || done == all {
            tell(done as f64, all as f64);
        }
    };
    blob::make(executable, &compiler, &told).map_err(|e| e.to_string())
}

/// The checksum a ZIP archive wants of the player's whole file.
#[wasm_bindgen]
pub fn checksum(size: f64) -> Result<u32, String> {
    let size = size as u64;
    let mut sum = flate2::Crc::new();
    let mut at = 0;
    while at < size {
        let n = (size - at).min(8 * PART as u64) as usize;
        let given = part(at, n).map_err(|e| e.to_string())?;
        if given.is_empty() {
            return Err("the file is shorter than it was".to_owned());
        }
        sum.update(&given);
        at += given.len() as u64;
        tell(at as f64, size as f64);
    }
    Ok(sum.sum())
}

#[wasm_bindgen]
pub fn checksum_of(data: &[u8]) -> u32 {
    let mut sum = flate2::Crc::new();
    sum.update(data);
    sum.sum()
}

/// Whether the whole image is as it is known from this disc: its checksum is the one of the manifest.
#[wasm_bindgen]
pub fn is_known(checksum: u32) -> bool {
    let of = format!("{checksum:08x}");
    let manifest = Manifest::pkmn_channel();
    manifest
        .variants
        .iter()
        .any(|v| v.supported && v.crc32 == of)
}

/// What stands before each file that is put into `archive`, and after them all. The files go between.
#[wasm_bindgen]
pub fn around(
    archive: &[u8],
    names: Vec<String>,
    sizes: &[f64],
    sums: &[u32],
) -> Result<Array, String> {
    let entries: Option<Vec<_>> = names
        .into_iter()
        .zip(sizes.iter().zip(sums))
        .map(|(name, (&size, &crc))| {
            let size = (size < f64::from(u32::MAX)).then_some(size as u32)?;
            Some(zip::Entry { name, size, crc })
        })
        .collect();
    let made = entries.and_then(|e| zip::around(archive, &e));
    let made = made.ok_or("the program's archive cannot be added to")?;
    Ok(made
        .iter()
        .map(|p| Uint8Array::from(p.as_slice()))
        .collect())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    #[test]
    fn what_is_wrong_has_a_word() {
        let look = |begin: &[u8], at: usize| {
            let mut image = vec![0; 0x1000];
            image[at..at + begin.len()].copy_from_slice(begin);
            image[..4].copy_from_slice(if at == 0 { &begin[..4] } else { b"GXXE" });
            super::look(Box::new(Cursor::new(image))).unwrap_err()
        };
        assert_eq!(look(b"RVZ\x01", 0), "packed RVZ");
        assert_eq!(look(b"none", 0x20), "other ");
        let magic = 0xc233_9f3du32.to_be_bytes();
        // (With a list of files of no size.)
        assert!(look(&magic, 0x1c).starts_with("unreadable "));
    }
}
