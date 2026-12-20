// SPDX-License-Identifier: MIT
//! All of a program's functions in one file.
//!
//! Little-endian: the header ([`HEADER`] bytes: magic, the lifter's [`VERSION`], [`mark`], the target, the number of entries, where the code begins, its size, 0, the SHA-256 of the executable);
//! the entries (address, offset in the code), by their addresses; the code. Nothing in it depends on where it is loaded.

// (The sources are longer than what a constant may usually take to calculate.)
#![allow(long_running_const_eval)]

use crate::{Compiler, Error, Target, Told};
use rc_disc::Dol;
use sha2::{Digest, Sha256};

const MAGIC: &[u8; 4] = b"RCGC";
/// The lifter's version: a number made of the sources that decide what code comes out, so that nobody has to
/// count it up, and no code of an older lifter is run by mistake.
pub const VERSION: u32 = {
    let sources = [
        include_bytes!("blob.rs").as_slice(),
        include_bytes!("emit.rs"),
        include_bytes!("float.rs"),
        include_bytes!("flow.rs"),
        include_bytes!("lib.rs"),
        include_bytes!("memory.rs"),
        include_bytes!("state.rs"),
        include_bytes!("wasm.rs"),
        include_bytes!("../../rc-discover/src/lib.rs"),
        include_bytes!("../../rc-ppc/src/lib.rs"),
        include_bytes!("../../../../runtime/abi/src/lib.rs"),
    ];
    // FNV-1a.
    let mut hash = 0x811c_9dc5u32;
    let mut i = 0;
    while i < sources.len() {
        let mut at = 0;
        while at < sources[i].len() {
            hash = (hash ^ sources[i][at] as u32).wrapping_mul(0x0100_0193);
            at += 1;
        }
        i += 1;
    }
    hash
};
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
pub fn make(file: &[u8], compiler: &Compiler, told: Told<'_>) -> Result<Vec<u8>, Error> {
    let dol = Dol::parse(file).map_err(|e| Error(e.to_string()))?;
    let functions = rc_discover::functions(&dol);
    let mut entries = Vec::new();
    let mut code = Vec::new();
    if compiler.target() == Target::Wasm {
        // (There a function has a number and no address.)
        for (i, f) in functions.iter().enumerate() {
            entries.extend(f.entries.iter().map(|&e| (e, i as u32)));
        }
        code = compiler.module(&dol, &functions, told)?;
    } else {
        let compiled = compiler.compile_all(&dol, &functions, told)?;
        for (f, c) in functions.iter().zip(&compiled) {
            code.resize(code.len().next_multiple_of(ALIGN), FILL);
            entries.extend(f.entries.iter().map(|&e| (e, code.len() as u32)));
            code.extend(c);
        }
    }
    let start = (HEADER + entries.len() * 8).next_multiple_of(ALIGN);
    let mut out = MAGIC.to_vec();
    for v in [
        VERSION,
        mark(compiler.target(), compiler.apart()),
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

/// A number made of the functions that only the dispatcher goes to: in WebAssembly others call them directly if they are
/// not among these. Elsewhere all goes by the dispatcher, and it is 0.
pub fn mark(target: Target, apart: &[u32]) -> u32 {
    if target != Target::Wasm {
        return 0;
    }
    let mut apart = apart.to_vec();
    apart.sort_unstable();
    let bytes = apart.iter().flat_map(|a| a.to_le_bytes());
    bytes.fold(0x811c_9dc5, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// The [`mark`] in a blob that was looked at.
pub fn apart(blob: &[u8]) -> u32 {
    blob.get(8..12)
        .map_or(0, |b| u32::from_le_bytes(b.try_into().expect("four")))
}

/// Read a blob, if it is of this executable, for this machine and this version of the program.
pub fn read(blob: &[u8], file: &[u8], target: Target) -> Result<Blob, Error> {
    let (entries, start) = look(blob, file, target)?;
    Ok(Blob {
        entries,
        code: blob[start..].to_vec(),
    })
}

/// The same for code that stays where it is: its entries, and where in the blob it begins.
pub fn look(blob: &[u8], file: &[u8], target: Target) -> Result<(Vec<(u32, u32)>, usize), Error> {
    let no = |what: &str| Err(Error(format!("the translated code is {what}")));
    let word = |at: usize| {
        let b = blob.get(at..at + 4)?;
        Some(u32::from_le_bytes(b.try_into().expect("four bytes")))
    };
    if blob.len() < HEADER || &blob[..4] != MAGIC {
        return no("not what it should be");
    }
    let header = |i: usize| word(4 + 4 * i).expect("the header is there");
    if header(0) != VERSION {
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
    Ok((entries, start))
}
