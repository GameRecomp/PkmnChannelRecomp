// SPDX-License-Identifier: MIT
//! The game: its disc, its translated code, and the console it runs on.

use crate::own::{self, Own};
use crate::pointer::{self, Pointer};
use crate::skip::{self, Skip};
use crate::wide::{self, Wide};
use rc_disc::Disc;
use rc_hw::{boot, button, Card, Console, Pad};
use rc_lift::{blob, Compiler, Target};
use rc_manifest::Manifest;
use rc_runtime::{Code, Machine};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

type Error = Box<dyn std::error::Error>;

/// The folder for translated code.
pub const GENERATED: &str = "generated";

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
    /// The picture is wide, 16 to 9.
    pub wide: bool,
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
    /// Whether its cameras see a wide picture.
    wide: Option<Rc<Wide>>,
    /// Its own settings.
    pub own: Option<Rc<RefCell<Own>>>,
}

impl Patches {
    /// Whether the picture is wide now, if the player wants it: not every version of the game can, nor does all of it.
    pub fn widen(&self, on: bool, now: u64) -> bool {
        let Some(wide) = &self.wide else {
            return false;
        };
        let on = wide.set(on, now);
        if let Some(p) = &self.pointer {
            p.borrow_mut().ratio = if on { wide::WIDE } else { wide::USUAL };
        }
        on
    }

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
        if self
            .own
            .as_ref()
            .is_some_and(|o| o.borrow_mut().leaves(now))
        {
            held.buttons |= button::B;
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
    let kept = o.user.as_deref().map(|u| read(u, SETTINGS));
    if kept
        .transpose()?
        .flatten()
        .is_some_and(|k| !console.set_settings(&k))
    {
        eprintln!("[settings] {SETTINGS} is broken: they begin anew");
    }
    console.set_language(o.language);
    console.set_pads([Some(Pad::default()), None, None, None]);
    let kept = o.user.as_deref().map(|u| read(u, CARD));
    let kept = kept.transpose()?.flatten();
    console.insert(Card::new(kept)?);
    let mut machine = Machine::new(console, code);
    boot::boot(&mut machine, &file, variant.region == "pal", o.clock)?;
    let patches = Patches {
        hand_files,
        pointer: at.hand.map(|at| pointer::install(&mut machine, at)),
        skip: at.video.map(|at| skip::install(&mut machine, at)),
        wide: wide::install(&mut machine, at),
        own: at
            .settings
            .as_ref()
            .map(|at| own::install(&mut machine, at)),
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
/// What the console's own chip keeps: whether the sound has two sides, among others.
const SETTINGS: &str = "settings.raw";

/// One of the player's files; none if there is none yet.
pub fn read(user: &Path, name: &str) -> Result<Option<Vec<u8>>, String> {
    let path = user.join(name);
    match std::fs::read(&path) {
        Ok(data) => Ok(Some(data)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        // (Not a new one: it would be written over the player's.)
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Keep the card and the settings if the game has changed them.
pub fn keep(machine: &mut Machine<Console>, user: Option<&Path>) -> Result<(), String> {
    let Some(user) = user else { return Ok(()) };
    let console = machine.devices();
    if let Some(data) = console.card_changed() {
        write(user, CARD, data)?;
    }
    if let Some(data) = console.settings_changed() {
        write(user, SETTINGS, data)?;
    }
    Ok(())
}

/// Write one of the player's files: whole or not at all.
pub fn write(user: &Path, name: &str, data: &[u8]) -> Result<(), String> {
    let path = user.join(name);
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

/// The first of the system's languages the game has; English if it has none of them.
pub fn language() -> u8 {
    let find = |name: String| LANGUAGES.iter().position(|l| name == **l);
    rc_platform::languages()
        .into_iter()
        .find_map(find)
        .unwrap_or(0) as u8
}

/// `2004-07-01T12:30` as the console counts it: seconds since 2000.
pub fn date(text: &str) -> Option<u32> {
    let (date, time) = text.split_once('T').unwrap_or((text, "12:00"));
    let mut date = date.splitn(3, '-').map(|n| n.parse::<u32>().ok());
    let (year, month, day) = (date.next()??, date.next()??, date.next()??);
    let (hour, minute) = time.split_once(':')?;
    let (hour, minute) = (hour.parse::<u32>().ok()?, minute.parse::<u32>().ok()?);
    let leap = |y: u32| y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    let long = |m: u32| match m {
        2 => 28 + u32::from(leap(year)),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let valid = (2000..2100).contains(&year) && (1..=12).contains(&month) && hour < 24;
    if !valid || minute > 59 || !(1..=long(month)).contains(&day) {
        return None;
    }
    let years: u32 = (2000..year).map(|y| 365 + u32::from(leap(y))).sum();
    let days = years + (1..month).map(long).sum::<u32>() + day - 1;
    Some(((days * 24 + hour) * 60 + minute) * 60)
}

/// The game's disc image, if the player said none: beside the program, where it was started, or in the player's folder.
pub fn find_disc() -> Option<PathBuf> {
    let program = std::env::current_exe().ok();
    let beside = program.as_deref().and_then(Path::parent);
    let folders = [beside.map(Path::to_owned), Some(".".into()), user_folder()];
    let manifest = Manifest::pkmn_channel();
    let is_it = |path: &PathBuf| {
        let end = path.extension().and_then(|e| e.to_str());
        end.is_some_and(|e| ["gcz", "iso", "gcm"].contains(&e.to_lowercase().as_str()))
            && Disc::open(path).is_ok_and(|d| manifest.by_disc(&d.id).is_some_and(|v| v.supported))
    };
    folders.into_iter().flatten().find_map(|folder| {
        let files = std::fs::read_dir(folder).ok()?;
        let mut files: Vec<_> = files.filter_map(|f| Some(f.ok()?.path())).collect();
        // (The same one each time.)
        files.sort();
        files.into_iter().find(is_it)
    })
}

/// Where translated code is kept if nobody says: in the project's folder for who works on it, else in the player's.
pub fn generated_folder() -> PathBuf {
    let here = PathBuf::from(GENERATED);
    match user_folder() {
        Some(user) if !here.is_dir() => user.join(GENERATED),
        _ => here,
    }
}

/// The local time as the console counts it, from 2000 on.
pub fn clock() -> u32 {
    const YEAR_2000: i64 = 946_684_800;
    let now = rc_platform::local_time().unwrap_or(YEAR_2000);
    (now - YEAR_2000).clamp(0, u32::MAX.into()) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(date("2000-01-01T00:00"), Some(0));
        assert_eq!(date("2004-07-01"), Some(141_998_400));
        assert_eq!(
            date("2004-03-01T00:01"),
            date("2004-02-29T00:01").map(|d| d + 86_400)
        );
        for wrong in [
            "2003-02-29",
            "2004-13-01",
            "2004-07-01T24:00",
            "1999-01-01",
            "today",
        ] {
            assert_eq!(date(wrong), None, "{wrong}");
        }
    }
}
