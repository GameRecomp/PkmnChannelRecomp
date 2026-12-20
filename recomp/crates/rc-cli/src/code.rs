// SPDX-License-Identifier: MIT
//! The commands for the code: what it is made of, and its translation.

use crate::disc::{sha256, Done};
use rc_disc::{Disc, Dol};
use rc_lift::{blob, Compiler, Target};
use rc_manifest::Manifest;
use rc_ppc::{Ins, Op};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub fn survey(image: &Path) -> Done {
    let dol = Dol::parse(&Disc::open(image)?.executable()?)?;
    let functions = rc_discover::functions(&dol);
    let entries: usize = functions.iter().map(|f| f.entries.len()).sum();
    let longest = functions.iter().max_by_key(|f| f.end - f.start);
    println!("{} functions, {entries} entries", functions.len());
    if let Some(f) = longest {
        println!("the longest: {:#010x}, {} bytes", f.start, f.end - f.start);
    }
    let mut kinds: BTreeMap<String, (usize, u32)> = BTreeMap::new();
    for (pc, word) in dol.code().flat_map(|s| s.words()) {
        let k = kinds.entry(format!("{:?}", Ins(word).op()));
        k.and_modify(|k| k.0 += 1).or_insert((1, pc));
    }
    let mut kinds: Vec<_> = kinds.into_iter().collect();
    kinds.sort_by_key(|k| std::cmp::Reverse(k.1 .0));
    for (name, (count, first)) in kinds {
        println!("{count:>8} {name:<10} first at {first:#010x}");
    }
    // What has no meaning and is no filling: data between the code, or something the decoder lacks.
    for (pc, word) in dol.code().flat_map(|s| s.words()) {
        if word != 0 && Ins(word).op() == Op::Illegal {
            println!("unknown: {word:#010x} at {pc:#010x}");
        }
    }
    Ok(())
}

pub fn lift(image: &Path, machine: Option<&str>) -> Done {
    let mut disc = Disc::open(image)?;
    let file = disc.executable()?;
    let target = match machine {
        Some(name) => Target::from_name(name).ok_or_else(|| {
            let names = Target::ALL.map(Target::name).join(", ");
            format!("{name}: not one of {names}")
        })?,
        None => Target::host().ok_or("no code can be made for this machine")?,
    };
    let manifest = Manifest::pkmn_channel();
    let variant = manifest.by_disc(&disc.id).ok_or("this is another game")?;
    if variant
        .dol
        .as_ref()
        .is_none_or(|d| d.sha256 != sha256(&file))
    {
        println!("(This executable is not one that was looked at.)");
    }
    let began = Instant::now();
    let blob = blob::make(
        &file,
        &Compiler::new(target, false)?.with_apart(variant.patches.functions()),
        &|_, _| (),
    )?;
    let mut to = PathBuf::from("generated");
    to.extend([&manifest.game.id, &variant.id]);
    std::fs::create_dir_all(&to)?;
    to.push(format!("code-{}.blob", target.name()));
    std::fs::write(&to, &blob)?;
    let seconds = began.elapsed().as_secs_f32();
    println!("{}: {} bytes in {seconds:.1} s", to.display(), blob.len());
    Ok(())
}
