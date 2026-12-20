// SPDX-License-Identifier: MIT
//! The game: its disc, its translated code, and the console it runs on.

use crate::fields;
use crate::own::{self, Own};
use crate::pointer::{self, Pointer};
use crate::saves;
#[cfg(not(target_family = "wasm"))]
use crate::shipped;
use crate::skip::{self, Skip};
use crate::wide::{self, Wide};
use rc_disc::Disc;
use rc_hw::{boot, button, Card, Console, Pad};
#[cfg(not(target_family = "wasm"))]
use rc_lift::{blob, Target, Told};
use rc_manifest::{Manifest, Variant};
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
    pub skip: Option<Rc<RefCell<Skip>>>,
    /// Whether its cameras see a wide picture.
    wide: Option<Rc<Wide>>,
    /// Its own settings.
    pub own: Option<Rc<RefCell<Own>>>,
}

impl Patches {
    /// The player wants a picture of this ratio; how much wider than the console's it is now: not every version of the game
    /// can do that, nor does all of it.
    pub fn widen(&self, ratio: f32, now: u64) -> f32 {
        let wide = self.wide.as_ref();
        let ratio = wide.map_or(wide::USUAL, |w| w.set(ratio, now));
        if let Some(p) = &self.pointer {
            p.borrow_mut().ratio = ratio;
        }
        ratio / wide::USUAL
    }

    /// Whether every picture has to be drawn now, as the game looks at them itself.
    pub fn needs_all(&self, now: u64) -> bool {
        self.wide.as_ref().is_none_or(|w| w.paints(now))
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
            let touch = self.pointer.as_ref().map(|p| p.borrow().touch());
            held.buttons = s
                .borrow_mut()
                .buttons(now, held.buttons, touch.unwrap_or_default());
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

/// Why there is no game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wrong {
    /// There is no image.
    Missing,
    /// The image cannot be read.
    Unreadable(String),
    /// It is packed in this way.
    Packed(&'static str),
    /// It is no GameCube disc, or another game's.
    Other,
    /// It is a version we do not run yet.
    Version(String),
    /// The disc's executable was changed.
    Changed,
    /// The code could not be translated.
    Failed(String),
    /// This system lets no program make code, and there is none in it.
    #[cfg_attr(not(feature = "code-in-program"), allow(dead_code))]
    NoCode,
}

impl std::fmt::Display for Wrong {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Wrong::Missing => f.write_str(
                "There is no image of the game's disc.\n\
                 Put yours beside the program, or drag it onto the program:\n\
                 the European version (GPAP01), as .iso, .gcm or .gcz.",
            ),
            Wrong::Unreadable(e) => write!(f, "the disc's image cannot be read: {e}"),
            Wrong::Packed(kind) => {
                write!(f, "an image as {kind} cannot be read: make an ISO of it")
            }
            Wrong::Other => f.write_str("this is not the disc of Pkmn Channel"),
            Wrong::Version(id) => write!(f, "this version of the game ({id}) is not supported yet"),
            Wrong::Changed => f.write_str("the disc's executable was changed"),
            Wrong::Failed(e) => write!(f, "the game's code cannot be translated: {e}"),
            Wrong::NoCode => f.write_str(
                "this system lets no program translate the game: the converter page has to do it",
            ),
        }
    }
}

impl std::error::Error for Wrong {}

impl From<rc_disc::Error> for Wrong {
    fn from(e: rc_disc::Error) -> Wrong {
        match e {
            rc_disc::Error::Packed(kind) => Wrong::Packed(kind),
            rc_disc::Error::Other => Wrong::Other,
            e => Wrong::Unreadable(e.to_string()),
        }
    }
}

/// The disc in a file.
#[cfg(not(target_family = "wasm"))]
fn open(path: &Path) -> Result<(Disc, Variant, Vec<u8>), Wrong> {
    let source = shipped::source(path).map_err(rc_disc::Error::from);
    let disc = source.and_then(|s| Disc::new(rc_disc::Image::new(s)?));
    let opened = disc.map_err(Wrong::from).and_then(known);
    opened.map_err(|e| match e {
        Wrong::Unreadable(e) => Wrong::Unreadable(format!("{}: {e}", path.display())),
        e => e,
    })
}

/// A disc we can run, its version, and its executable.
pub fn known(mut disc: Disc) -> Result<(Disc, Variant, Vec<u8>), Wrong> {
    let manifest = Manifest::pkmn_channel();
    let variant = manifest.by_disc(&disc.id).ok_or(Wrong::Other)?.clone();
    let Some(dol) = variant.dol.as_ref().filter(|_| variant.supported) else {
        return Err(Wrong::Version(disc.id));
    };
    let file = disc.executable().map_err(Wrong::from)?;
    let hash: String = Sha256::digest(&file)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if hash != dol.sha256 {
        return Err(Wrong::Changed);
    }
    Ok((disc, variant, file))
}

#[cfg(not(target_family = "wasm"))]
/// Make everything ready that takes long: `told` hears how much of the code is translated.
pub fn prepare(o: &Options, told: Told<'_>) -> Result<PathBuf, Wrong> {
    let (_, variant, file) = open(&o.disc)?;
    if !o.interpret {
        translated(&folder(o, &variant), &file, told).map_err(|e| {
            // (What is wrong may be said already.)
            match e.downcast::<Wrong>() {
                Ok(wrong) => *wrong,
                Err(e) => Wrong::Failed(e.to_string()),
            }
        })?;
    }
    if cfg!(any(target_os = "android", target_os = "ios")) {
        return fetched(&o.disc, told).map_err(|e| Wrong::Unreadable(e.to_string()));
    }
    Ok(o.disc.clone())
}

/// On a phone an image the player has chosen is another app's, and may be read only now: it is copied to the player's folder,
/// where it is found again.
#[cfg(not(target_family = "wasm"))]
fn fetched(disc: &Path, told: Told<'_>) -> std::io::Result<PathBuf> {
    use std::io::{Read, Seek, SeekFrom, Write};
    let user = user_folder().unwrap_or_default();
    if disc.starts_with(&user) || shipped::in_the_app().iter().any(|a| a == disc) {
        return Ok(disc.to_owned());
    }
    let mut from = shipped::source(disc)?;
    let all = from.seek(SeekFrom::End(0))?;
    from.seek(SeekFrom::Start(0))?;
    std::fs::create_dir_all(&user)?;
    let new = user.join("game.new");
    let mut to = std::fs::File::create(&new)?;
    let mut block = vec![0; 1 << 20];
    let (mut done, mut packed) = (0, false);
    loop {
        let n = from.read(&mut block)?;
        if n == 0 {
            break;
        }
        if done == 0 {
            packed = block.starts_with(&rc_disc::image::GCZ.to_le_bytes());
        }
        to.write_all(&block[..n])?;
        done += n as u64;
        told((done >> 20) as usize, (all >> 20).max(1) as usize);
    }
    to.sync_all()?;
    let disc = user.join(if packed { "game.gcz" } else { "game.iso" });
    std::fs::rename(&new, &disc)?;
    Ok(disc)
}

/// Where the translated code of a version is.
fn folder(o: &Options, variant: &Variant) -> PathBuf {
    let game = &Manifest::pkmn_channel().game.id;
    o.generated.join(game).join(&variant.id)
}

#[cfg(not(target_family = "wasm"))]
pub fn start(o: &Options) -> Result<Started, Error> {
    let (disc, variant, file) = open(&o.disc)?;
    let code = if o.interpret {
        Code::default()
    } else {
        translated(&folder(o, &variant), &file, &|_, _| ())?
    };
    begin(o, disc, &variant, &file, code)
}

/// The machine with the disc in it, as the console leaves it to the game.
pub fn begin(
    o: &Options,
    mut disc: Disc,
    variant: &Variant,
    file: &[u8],
    code: Code,
) -> Result<Started, Error> {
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
    for m in &at.mend {
        let hex = |t: &str| -> Option<Vec<u8>> {
            let byte = |i| u8::from_str_radix(t.get(i..i + 2)?, 16).ok();
            (0..t.len()).step_by(2).map(byte).collect()
        };
        let mended = match (hex(&m.was), hex(&m.becomes)) {
            (Some(was), Some(becomes)) if was.len() == becomes.len() => {
                console.mend(&m.file, m.at, was, becomes)
            }
            _ => false,
        };
        if !mended {
            eprintln!("[patch] {} at {:#x} is left as it is", m.file, m.at);
        }
    }
    console.set_pads([Some(Pad::default()), None, None, None]);
    let card = saves::card(o.user.as_deref(), &console.slot())?;
    console.insert(Card::new(Some(card))?);
    let mut machine = Machine::new(console, code);
    boot::boot(&mut machine, file, variant.region == "pal", o.clock)?;
    if let Some(at) = at.started {
        fields::install(&mut machine, at);
    }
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

#[cfg(not(target_family = "wasm"))]
/// The executable's translated code: what was kept, or came with the program, or made now and kept.
#[cfg_attr(feature = "code-in-program", allow(unused_variables))]
fn translated(folder: &Path, file: &[u8], told: Told<'_>) -> Result<Code, Error> {
    let target = Target::host().ok_or("no code can be made for this machine")?;
    #[cfg(feature = "code-in-program")]
    {
        let code = crate::room::code().ok_or(Wrong::NoCode)?;
        let (entries, start) = blob::look(code, file, target)?;
        // SAFETY: it is our lifter's, for this machine, and stays in the program.
        return Ok(unsafe { Code::at_place(&entries, code[start..].as_ptr() as usize)? });
    }
    #[cfg(not(feature = "code-in-program"))]
    made(target, folder, file, told)
}

#[cfg(not(any(target_family = "wasm", feature = "code-in-program")))]
fn made(target: Target, folder: &Path, file: &[u8], told: Told<'_>) -> Result<Code, Error> {
    let name = format!("code-{}.blob", target.name());
    let path = folder.join(&name);
    let whole = |code: Option<Vec<u8>>| blob::read(&code?, file, target).ok();
    let kept = whole(std::fs::read(&path).ok()).or_else(|| whole(shipped::code(&name)));
    let blob = match kept {
        Some(b) => b,
        None => {
            eprintln!("[code] translating the game");
            let made = blob::make(file, &rc_lift::Compiler::new(target, false)?, told)?;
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

/// What the console's own chip keeps: whether the sound has two sides, among others.
const SETTINGS: &str = "settings.raw";

#[cfg(not(target_family = "wasm"))]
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

/// In a browser the page keeps them.
#[cfg(target_family = "wasm")]
pub fn read(_: &Path, name: &str) -> Result<Option<Vec<u8>>, String> {
    Ok(rc_platform::store::read(name))
}

/// Keep the saved game and the settings if the game has changed them.
pub fn keep(machine: &mut Machine<Console>, user: Option<&Path>) -> Result<(), String> {
    let Some(user) = user else { return Ok(()) };
    let console = machine.devices();
    if let Some(data) = console.card_changed() {
        saves::keep(user, data)?;
    }
    if let Some(data) = console.settings_changed() {
        write(user, SETTINGS, data)?;
    }
    Ok(())
}

#[cfg(target_family = "wasm")]
pub fn write(_: &Path, name: &str, data: &[u8]) -> Result<(), String> {
    rc_platform::store::write(name, data)
}

/// Write one of the player's files: whole or not at all.
#[cfg(not(target_family = "wasm"))]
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
    #[cfg(target_os = "android")]
    return Some(rc_platform::android::folder());
    #[cfg(target_os = "horizon")]
    return Some(rc_platform::horizon::FOLDER.into());
    // (What the player sees of it in "Files".)
    #[cfg(target_os = "ios")]
    return std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Documents"));
    #[cfg(not(any(target_os = "android", target_os = "horizon", target_os = "ios")))]
    folder_of_the_player()
}

#[cfg(not(any(target_os = "android", target_os = "horizon", target_os = "ios")))]
fn folder_of_the_player() -> Option<PathBuf> {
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

/// An image of the disc: in the app, beside the program, where it was started, or in the player's folder.
#[cfg(not(target_family = "wasm"))]
pub fn find_disc() -> Option<PathBuf> {
    let app = shipped::in_the_app();
    if let Some(disc) = app.into_iter().find(|p| open(p).is_ok()) {
        return Some(disc);
    }
    let folders = [
        shipped::beside(),
        shipped::around(),
        Some(".".into()),
        user_folder(),
    ];
    let is_it = |path: &PathBuf| {
        let end = path.extension().and_then(|e| e.to_str());
        end.is_some_and(|e| ["gcz", "iso", "gcm"].contains(&e.to_lowercase().as_str()))
            && open(path).is_ok()
    };
    folders.into_iter().flatten().find_map(|folder| {
        let files = std::fs::read_dir(folder).ok()?;
        let mut files: Vec<_> = files.filter_map(|f| Some(f.ok()?.path())).collect();
        // (The same one each time.)
        files.sort();
        files.into_iter().find(is_it)
    })
}

#[cfg(not(target_family = "wasm"))]
/// Whether the image can be played.
pub fn look(disc: &Path) -> Result<(), Wrong> {
    if disc.as_os_str().is_empty() {
        return Err(Wrong::Missing);
    }
    open(disc).map(|_| ())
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
