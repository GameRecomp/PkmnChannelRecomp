// SPDX-License-Identifier: MIT
//! What the converter page (`web/site`) does with the player's disc image, in a worker of the browser: look whether it is
//! the game, translate its code, and say how both go into a program's archive. Nothing leaves the player's machine.

mod apk;
pub mod appimage;
mod nro;
#[cfg(target_family = "wasm")]
mod play;
mod room;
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
    let compiler = compiler.with_apart(hooked());
    let told = |done: usize, all: usize| {
        if done.is_multiple_of(64) || done == all {
            tell(done as f64, all as f64);
        }
    };
    blob::make(executable, &compiler, &told).map_err(|e| e.to_string())
}

/// Whether translated code from before is of this executable, for this machine, and as it would be made now.
#[wasm_bindgen]
pub fn is_current(code: &[u8], executable: &[u8], machine: &str) -> bool {
    let target = Target::from_name(machine);
    target.is_some_and(|t| current(code, executable, t).is_ok())
}

/// Its entries and where it begins, if it is.
fn current(
    code: &[u8],
    executable: &[u8],
    target: Target,
) -> Result<(Vec<(u32, u32)>, usize), String> {
    let found = blob::look(code, executable, target).map_err(|e| e.to_string())?;
    if blob::apart(code) != blob::mark(target, &hooked()) {
        return Err("the translated code goes past functions that were patched since".into());
    }
    Ok(found)
}

/// The functions something of ours is told of.
fn hooked() -> Vec<u32> {
    let mut all = Manifest::pkmn_channel().variants.iter();
    all.find(|v| v.supported)
        .map_or_else(Vec::new, |v| v.patches.functions())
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
    let made = parts(archive, names, sizes, sums, 1)?;
    Ok(array(&made))
}

fn parts(
    archive: &[u8],
    names: Vec<String>,
    sizes: &[f64],
    sums: &[u32],
    whole: usize,
) -> Result<Vec<Vec<u8>>, String> {
    let entries: Option<Vec<_>> = names
        .into_iter()
        .zip(sizes.iter().zip(sums))
        .map(|(name, (&size, &crc))| {
            let size = (size < f64::from(u32::MAX)).then_some(size as u32)?;
            Some(zip::Entry { name, size, crc })
        })
        .collect();
    let made = entries.and_then(|e| zip::around(archive, &e, whole));
    made.ok_or_else(|| "the program's archive cannot be added to".to_owned())
}

fn array(parts: &[Vec<u8>]) -> Array {
    parts
        .iter()
        .map(|p| Uint8Array::from(p.as_slice()))
        .collect()
}

/// The same for an AppImage of ours: two parts, between which the player's file goes. `codes` are the other files.
#[wasm_bindgen]
pub fn around_appimage(
    image: &[u8],
    names: Vec<String>,
    size: f64,
    codes: Vec<Uint8Array>,
) -> Result<Array, String> {
    let (runtime, mut files) = appimage::open(image).ok_or("this is no AppImage of ours")?;
    let all = std::iter::once(appimage::Data::Elsewhere(size as u64));
    let all = all.chain(codes.iter().map(|c| appimage::Data::Here(c.to_vec())));
    files.extend(
        names
            .into_iter()
            .zip(all)
            .map(|(name, data)| appimage::File {
                name,
                mode: 0o644,
                data,
            }),
    );
    let made = appimage::around(runtime, files).ok_or("the AppImage gets too large")?;
    Ok(array(&made))
}

/// The same for a program for the Switch: the code goes into it, the player's file between the two parts.
#[wasm_bindgen]
pub fn around_nro(
    mut program: Vec<u8>,
    name: &str,
    size: f64,
    code: &[u8],
) -> Result<Array, String> {
    room::fill_program(&mut program, code)?;
    let made = nro::around(&program, name, size as u64).ok_or("this is no program of ours")?;
    Ok(array(&made))
}

/// An archive whose program has the translated code in it.
#[wasm_bindgen]
pub fn filled(mut archive: Vec<u8>, code: &[u8]) -> Result<Vec<u8>, String> {
    room::fill(&mut archive, code)?;
    Ok(archive)
}

/// [`around`] for an Android app, signed: the first of the files is the player's, of `sizes[0]` bytes, the others are
/// `codes`.
#[wasm_bindgen]
pub fn around_app(
    app: &[u8],
    names: Vec<String>,
    sizes: &[f64],
    sums: &[u32],
    codes: Vec<Uint8Array>,
) -> Result<Array, String> {
    let app = apk::unsigned(app).ok_or("this is no app")?;
    let mut made = parts(&app, names, sizes, sums, 4096)?;
    let last = made.pop().ok_or("this is no app")?;
    let mut digests = apk::Digests::default();
    let mut at = 0;
    for (i, before) in made.iter().enumerate() {
        digests.add(before);
        at += before.len() as u64;
        if i == 0 {
            let size = sizes[0] as u64;
            let mut from = 0;
            while from < size {
                let n = (size - from).min(8 * PART as u64) as usize;
                let given = part(from, n).map_err(|e| e.to_string())?;
                if given.is_empty() {
                    return Err("the file is shorter than it was".to_owned());
                }
                digests.add(&given);
                from += given.len() as u64;
                tell(from as f64, size as f64);
            }
            at += size;
        } else {
            let code = codes[i - 1].to_vec();
            digests.add(&code);
            at += code.len() as u64;
        }
    }
    let at = u32::try_from(at).map_err(|_| "the app is too large")?;
    made.push(apk::sign(digests, at, &last).ok_or("the app cannot be signed")?);
    Ok(array(&made))
}

#[cfg(test)]
mod tests {
    use rc_lift::{blob, Target};
    use std::io::Cursor;

    #[test]
    fn other_patches_make_other_code() {
        let (some, more) = ([0x8000_1000, 0x8000_2000], [0x8000_1000, 0x8000_3000]);
        let mark = |f: &[u32]| blob::mark(Target::Wasm, f);
        assert_ne!(mark(&some), mark(&more));
        assert_eq!(mark(&some), mark(&[some[1], some[0]]));
        // Elsewhere every call goes by the dispatcher: no matter which are patched.
        let machine = Target::from_name("arm64").unwrap();
        assert_eq!(blob::mark(machine, &some), blob::mark(machine, &more));
    }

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
