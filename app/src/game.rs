// SPDX-License-Identifier: MIT
//! The game: its disc, its translated code, and the console it runs on.

use crate::pointer::{self, Pointer};
use crate::skip::{self, Skip};
use rc_disc::Disc;
use rc_hw::{boot, Card, Console, Pad};
use rc_lift::{blob, Compiler, Target};
use rc_manifest::Manifest;
use rc_runtime::{Code, Machine};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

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
    /// Draw as the console does, without what makes it look better.
    pub original: bool,
    /// Tell how fast it goes.
    pub speed: bool,
    /// Where the player's files are; none: nothing is kept.
    pub user: Option<PathBuf>,
    /// The local time in seconds since 2000.
    pub clock: u32,
}

/// What we add to the game; none where this version of it has no addresses for it.
#[derive(Default)]
pub struct Patches {
    /// The mouse as the hand.
    pub pointer: Option<Rc<RefCell<Pointer>>>,
    /// The files with the hand's models.
    pub hand_files: Vec<Vec<u8>>,
    /// START ends a video.
    skip: Option<Rc<RefCell<Skip>>>,
}

impl Patches {
    /// What the game gets of what the player does with a controller, and with the pointer.
    pub fn pad(&self, now: u64, mut held: Pad) -> Pad {
        if let Some(p) = &self.pointer {
            let mut p = p.borrow_mut();
            if held.buttons != 0 {
                p.rests();
            }
            held.buttons |= p.buttons(now);
            // (A stick that is let go is hardly ever quite in the middle.)
            let free = held.stick.iter().all(|v| v.abs_diff(128) < 24);
            if let Some(way) = p.way(now).filter(|_| free) {
                held.stick = way.map(|w| (128 + 100 * i16::from(w)) as u8);
            }
        }
        if let Some(s) = &self.skip {
            held.buttons = s.borrow_mut().buttons(now, held.buttons);
        }
        held
    }
}

/// The game, ready to run.
pub type Started = (Machine<Console>, Patches);

pub fn start(o: &Options) -> Result<Started, Error> {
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
    let at = &variant.patches;
    let hand_files = match &at.hand_files {
        Some(begin) => disc.all(begin)?,
        None => Vec::new(),
    };
    let mut console = Console::new(disc);
    console.log.on = o.log;
    console.set_language(o.language);
    console.set_pads([Some(Pad::default()), None, None, None]);
    let kept = o.user.as_deref().map(read_card).transpose()?.flatten();
    console.insert(Card::new(kept)?);
    let mut machine = Machine::new(console, code);
    boot::boot(&mut machine, &file, variant.region == "pal", o.clock)?;
    let patches = Patches {
        hand_files,
        pointer: at.hand.map(|at| pointer::install(&mut machine, at)),
        skip: at.video.map(|at| skip::install(&mut machine, at)),
    };
    Ok((machine, patches))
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

/// The memory card in the player's folder, as it is in the console's: other programs can read it.
const CARD: &str = "memory-card-a.raw";

fn read_card(user: &Path) -> Result<Option<Vec<u8>>, String> {
    let path = user.join(CARD);
    match std::fs::read(&path) {
        Ok(data) => Ok(Some(data)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        // (Not a new one: it would be written over the player's.)
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Keep the card if the game has changed it.
pub fn keep_card(machine: &mut Machine<Console>, user: Option<&Path>) -> Result<(), String> {
    let (Some(data), Some(user)) = (machine.devices().card_changed(), user) else {
        return Ok(());
    };
    let path = user.join(CARD);
    let new = path.with_extension("new");
    let written = std::fs::create_dir_all(user)
        .and_then(|()| std::fs::write(&new, data))
        .and_then(|()| std::fs::rename(&new, &path));
    written.map_err(|e| format!("{}: {e}", path.display()))
}

/// Where the player's files are if nobody says otherwise.
pub fn user_folder() -> Option<PathBuf> {
    let variable = |name| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(windows) {
        variable("APPDATA")
    } else if cfg!(target_os = "macos") {
        variable("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        variable("XDG_DATA_HOME").or_else(|| variable("HOME").map(|h| h.join(".local/share")))
    };
    base.map(|b| b.join("pkmnchannelrecomp"))
}

/// The local time as the console counts it, from 2000 on.
pub fn clock() -> u32 {
    const YEAR_2000: i64 = 946_684_800;
    let now = rc_platform::local_time().unwrap_or(YEAR_2000);
    (now - YEAR_2000).clamp(0, u32::MAX.into()) as u32
}
