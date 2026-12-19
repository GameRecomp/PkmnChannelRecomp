// SPDX-License-Identifier: MIT
//! The commands that look into a disc.

use rc_disc::{Disc, Dol};
use rc_manifest::Manifest;
use sha2::{Digest, Sha256};
use std::path::{Component, Path};

pub type Done = Result<(), Box<dyn std::error::Error>>;

pub fn sha256(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn info(image: &Path) -> Done {
    let mut disc = Disc::open(image)?;
    println!(
        "{}, disc {}, revision {}: {}",
        disc.id, disc.number, disc.revision, disc.title
    );
    println!("{} files, {} bytes", disc.files.len(), disc.size());
    let file = disc.executable()?;
    let dol = Dol::parse(&file)?;
    let hash = sha256(&file);
    println!("executable: {} bytes, SHA-256 {hash}", file.len());
    for s in &dol.sections {
        let kind = if s.code { "code" } else { "data" };
        println!("  {kind}  {:#010x}  {:>9} bytes", s.addr, s.data.len());
    }
    println!("  zero  {:#010x}  {:>9} bytes", dol.bss.0, dol.bss.1);
    println!("  entry {:#010x}", dol.entry);
    let manifest = Manifest::pkmn_channel();
    match manifest.by_disc(&disc.id) {
        None => println!("This is not {}.", manifest.game.title),
        Some(v) => match &v.dol {
            Some(d) if d.sha256 == hash => println!("Known: {} ({})", v.id, v.languages.join(", ")),
            Some(_) => println!(
                "The executable is not the one of `{}`: was it changed?",
                v.id
            ),
            None => println!("{} ({}) is not supported yet.", manifest.game.title, v.id),
        },
    }
    Ok(())
}

pub fn files(image: &Path) -> Done {
    for f in &Disc::open(image)?.files {
        println!("{:#010x} {:>10} {}", f.offset, f.size, f.path);
    }
    Ok(())
}

pub fn extract(image: &Path, folder: &Path, part: &str) -> Done {
    let mut disc = Disc::open(image)?;
    let files = disc.files.clone();
    let mut count = 0;
    for f in files.iter().filter(|f| f.path.starts_with(part)) {
        // A name on a disc must not lead out of the folder.
        let safe = Path::new(&f.path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
        if !safe {
            return Err(format!("{}: not a path to write to", f.path).into());
        }
        let to = folder.join(&f.path);
        std::fs::create_dir_all(to.parent().expect("a file in the folder"))?;
        let mut out = std::fs::File::create(&to)?;
        let (mut at, end) = (u64::from(f.offset), u64::from(f.offset) + u64::from(f.size));
        while at < end {
            let n = (end - at).min(1 << 20);
            std::io::Write::write_all(&mut out, &disc.bytes(at, n as usize)?)?;
            at += n;
        }
        count += 1;
    }
    println!("{count} files");
    Ok(())
}
