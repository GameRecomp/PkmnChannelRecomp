// SPDX-License-Identifier: MIT
//! The game: its disc, its translated code, and the console it runs on.

use rc_disc::Disc;
use rc_hw::{boot, Console, Pad};
use rc_lift::{blob, Compiler, Target};
use rc_manifest::Manifest;
use rc_runtime::{Code, Machine};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

type Error = Box<dyn std::error::Error>;

/// The languages in the order of the console's settings.
pub const LANGUAGES: [&str; 5] = ["en", "de", "fr", "es", "it"];

#[derive(Clone)]
pub struct Options {
    pub disc: PathBuf,
    /// Where translated code is kept.
    pub generated: PathBuf,
    /// An index into [`LANGUAGES`].
    pub language: u8,
    /// Let the interpreter do everything.
    pub interpret: bool,
    pub log: bool,
}

pub fn start(o: &Options) -> Result<Machine<Console>, Error> {
    let mut disc = Disc::open(&o.disc).map_err(|e| format!("{}: {e}", o.disc.display()))?;
    let manifest = Manifest::pkmn_channel();
    let title = &manifest.game.title;
    let variant = manifest.by_disc(&disc.id);
    let variant = variant.ok_or_else(|| format!("this disc ({}) is not {title}", disc.id))?;
    let Some(known) = variant.dol.as_ref().filter(|_| variant.supported) else {
        return Err(format!(
            "this version of {title} ({}) is not supported yet",
            variant.disc
        )
        .into());
    };
    let file = disc.executable()?;
    let hash: String = Sha256::digest(&file)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if hash != known.sha256 {
        return Err("the disc's executable was changed".into());
    }
    let code = if o.interpret {
        Code::default()
    } else {
        let folder = o.generated.join(&manifest.game.id).join(&variant.id);
        translated(&folder, &file)?
    };
    let mut console = Console::new(disc);
    console.log.on = o.log;
    console.set_language(o.language);
    console.set_pads([Some(Pad::default()), None, None, None]);
    let mut machine = Machine::new(console, code);
    boot::boot(&mut machine, &file, variant.region == "pal")?;
    Ok(machine)
}

/// The executable's translated code: what was kept, or made now and kept.
fn translated(folder: &Path, file: &[u8]) -> Result<Code, Error> {
    let target = Target::host().ok_or("no code can be made for this machine")?;
    let path = folder.join(format!("code-{}.blob", target.name()));
    let kept = std::fs::read(&path).ok();
    let blob = match kept.and_then(|b| blob::read(&b, file, target).ok()) {
        Some(b) => b,
        None => {
            eprintln!("[code] translating the game");
            let made = blob::make(file, &Compiler::new(target, false)?)?;
            std::fs::create_dir_all(folder)?;
            // (Whole or not at all, also if the program is ended now.)
            let new = path.with_extension("new");
            std::fs::write(&new, &made)?;
            std::fs::rename(&new, &path)?;
            blob::read(&made, file, target)?
        }
    };
    // SAFETY: `read` made sure that it is our lifter's, of this version and for this machine.
    Ok(unsafe { Code::new(&blob.entries, &blob.code)? })
}
