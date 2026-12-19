// SPDX-License-Identifier: MIT
//! All of a program's functions in one file.
//!
//! Little-endian: the header ([`HEADER`] bytes: magic, the state's format ([`rc_abi::FORMAT`]), the version
//! of the lifter, the target, the number of entries, where the code begins, its size, 0, the SHA-256 of the executable);
//! the entries (address, offset in the code), by their addresses; the code. Nothing in it depends on where it is loaded.

use crate::{Compiler, Error, Target};
use rc_disc::Dol;
use sha2::{Digest, Sha256};

const MAGIC: &[u8; 4] = b"RCGC";
/// Counted up when the same executable gives other code.
pub const VERSION: u32 = 1;
const HEADER: usize = 64;
/// Functions begin at multiples of this.
const ALIGN: usize = 16;
/// What is between them stops whoever comes there: `int3`, and on ARM64 no instruction either.
const FILL: u8 = 0xcc;

/// A blob that was read.
pub struct Blob {
    /// (the guest's address, the offset of the function's code).
    pub entries: Vec<(u32, u32)>,
    pub code: Vec<u8>,
}

/// Translate all of an executable (`file`: the DOL as it is on the disc).
pub fn make(file: &[u8], compiler: &Compiler) -> Result<Vec<u8>, Error> {
    let dol = Dol::parse(file).map_err(|e| Error(e.to_string()))?;
    let functions = rc_discover::functions(&dol);
    let compiled = compiler.compile_all(&dol, &functions)?;
    let mut entries = Vec::new();
    let mut code = Vec::new();
    for (f, c) in functions.iter().zip(&compiled) {
        code.resize(code.len().next_multiple_of(ALIGN), FILL);
        entries.extend(f.entries.iter().map(|&e| (e, code.len() as u32)));
        code.extend(c);
    }
    let start = (HEADER + entries.len() * 8).next_multiple_of(ALIGN);
    let mut out = MAGIC.to_vec();
    for v in [
        rc_abi::FORMAT,
        VERSION,
        compiler.target().id(),
        entries.len() as u32,
        start as u32,
        code.len() as u32,
        0,
    ] {
        out.extend(v.to_le_bytes());
    }
    out.extend(Sha256::digest(file));
    for (addr, offset) in entries {
        out.extend(addr.to_le_bytes());
        out.extend(offset.to_le_bytes());
    }
    out.resize(start, 0);
    out.extend(code);
    Ok(out)
}

/// Read a blob, if it is of this executable, for this machine and this version of the program.
pub fn read(blob: &[u8], file: &[u8], target: Target) -> Result<Blob, Error> {
    let no = |what: &str| Err(Error(format!("the translated code is {what}")));
    let word = |at: usize| {
        let b = blob.get(at..at + 4)?;
        Some(u32::from_le_bytes(b.try_into().expect("four bytes")))
    };
    if blob.len() < HEADER || &blob[..4] != MAGIC {
        return no("not what it should be");
    }
    let header = |i: usize| word(4 + 4 * i).expect("the header is there");
    if [header(0), header(1)] != [rc_abi::FORMAT, VERSION] {
        return no("of another version of the program");
    }
    if header(2) != target.id() {
        return no("for another machine");
    }
    if blob[32..64] != Sha256::digest(file)[..] {
        return no("of another executable");
    }
    let (count, start, size) = (header(3) as usize, header(4) as usize, header(5) as usize);
    if HEADER + count * 8 > start || start + size != blob.len() {
        return no("not whole");
    }
    let mut entries = Vec::with_capacity(count);
    for i in 0..count {
        let at = HEADER + i * 8;
        match (word(at), word(at + 4)) {
            (Some(addr), Some(offset)) if (offset as usize) < size => entries.push((addr, offset)),
            _ => return no("damaged"),
        }
    }
    Ok(Blob {
        entries,
        code: blob[start..].to_vec(),
    })
}
