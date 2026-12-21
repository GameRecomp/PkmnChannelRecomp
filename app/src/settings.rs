// SPDX-License-Identifier: MIT
//! What the player has set, in `settings.json` beside the memory card: to be changed in the menu, or with an editor.

use crate::game::{self, LANGUAGES};
use crate::{pad, wide};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The file, and where one goes that cannot be read.
const FILE: &str = "settings.json";
const BROKEN: &str = "settings.broken.json";

/// The language of the player's system, if the game has it.
pub const SYSTEM: &str = "system";

/// So many pixels for one of the console's, at most.
pub const FINEST: u32 = 8;
/// In percent.
pub const DEAD_ZONES: std::ops::RangeInclusive<u32> = 4..=60;

/// What the game does while another window has the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Background {
    Runs,
    Silent,
    Paused,
}

/// The picture's sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Aspect {
    /// What fills more of the window.
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "4:3")]
    Usual,
    #[serde(rename = "16:9")]
    Wide,
}

/// How many pictures a second the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rate {
    /// Each one at once.
    #[serde(rename = "unlimited")]
    Unlimited,
    #[serde(rename = "30")]
    R30,
    #[serde(rename = "50")]
    R50,
    #[serde(rename = "60")]
    R60,
    #[serde(rename = "120")]
    R120,
    /// As the display takes them.
    #[serde(rename = "vsync")]
    Vsync,
}

impl Rate {
    pub const ALL: [Rate; 6] = [
        Rate::Unlimited,
        Rate::R30,
        Rate::R50,
        Rate::R60,
        Rate::R120,
        Rate::Vsync,
    ];

    /// So many at most.
    pub fn most(self) -> Option<u32> {
        match self {
            Rate::Unlimited | Rate::Vsync => None,
            Rate::R30 => Some(30),
            Rate::R50 => Some(50),
            Rate::R60 => Some(60),
            Rate::R120 => Some(120),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// The image of the disc the player has chosen; empty: none.
    pub disc: String,
    pub fullscreen: bool,
    pub aspect: Aspect,
    /// Pixels for one of the console's each way; 0: as many as the window has.
    pub resolution: u32,
    pub smooth_textures: bool,
    /// Textures seen from the side stay sharp.
    pub anisotropic_filtering: bool,
    /// Edges are made smooth (MSAA, four samples).
    pub antialiasing: bool,
    pub fps: Rate,
    /// How fast the game goes, and how many pictures a second there are.
    pub show_speed: bool,
    pub show_fps: bool,
    /// In percent.
    pub volume: u32,
    /// The game mixes for surround sound (four channels in two).
    pub surround: bool,
    pub background: Background,
    /// The mouse, or a finger, is the hand.
    pub mouse: bool,
    /// How far a gamepad's stick is moved for nothing, in percent.
    pub dead_zone: u32,
    pub rumble: bool,
    /// `system`, or one of the game's.
    pub language: String,
    /// The keys and the gamepad's buttons by what they do (`pad::ACTIONS`); empty: none.
    pub keyboard: BTreeMap<String, String>,
    pub gamepad: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Settings {
        let (keyboard, gamepad) = pad::defaults();
        Settings {
            disc: String::new(),
            fullscreen: false,
            aspect: Aspect::Auto,
            resolution: 0,
            smooth_textures: true,
            anisotropic_filtering: true,
            antialiasing: true,
            fps: Rate::Unlimited,
            show_speed: false,
            show_fps: false,
            volume: 100,
            surround: false,
            background: Background::Runs,
            mouse: true,
            dead_zone: 12,
            rumble: true,
            language: SYSTEM.into(),
            keyboard,
            gamepad,
        }
    }
}

impl Settings {
    /// The console's number for the language.
    pub fn language(&self) -> u8 {
        let known = LANGUAGES.iter().position(|l| self.language == **l);
        known.map_or_else(game::language, |n| n as u8)
    }

    /// How many times its height the picture is wide in a window of this size.
    pub fn ratio(&self, (width, height): (u32, u32)) -> f32 {
        match self.aspect {
            Aspect::Auto => wide::within(width as f32 / height.max(1) as f32),
            Aspect::Usual => wide::USUAL,
            Aspect::Wide => wide::within(wide::WIDE),
        }
    }

    /// Something is told about the speed.
    pub fn counts(&self) -> bool {
        self.show_speed || self.show_fps
    }

    fn map(&self) -> Map<String, Value> {
        match serde_json::to_value(self) {
            Ok(Value::Object(map)) => map,
            _ => unreachable!("a structure with names is an object"),
        }
    }

    /// What can be read of `text`, the rest as it usually is and told to `wrong`. None: it is no JSON object.
    fn read(text: &str, mut wrong: impl FnMut(&str)) -> Option<Settings> {
        let Ok(Value::Object(file)) = serde_json::from_str(text) else {
            return None;
        };
        let mut settings = Settings::default();
        for (mut name, mut value) in file {
            // (As it was first.)
            if let ("wide", Value::Bool(wide)) = (&*name, &value) {
                let aspect = if *wide { "16:9" } else { "4:3" };
                (name, value) = ("aspect".into(), aspect.into());
            }
            let mut map = settings.map();
            match (map.get_mut(&name), value) {
                // (One that is missing there is as usual.)
                (Some(Value::Object(usual)), Value::Object(value)) => {
                    for (action, what) in value {
                        match usual.get_mut(&action) {
                            Some(usual) if pad::is_name(&name, &what) => *usual = what,
                            _ => wrong(&format!("{name}.{action}")),
                        }
                    }
                }
                (Some(place), value) => *place = value,
                (None, _) => {
                    wrong(&name);
                    continue;
                }
            }
            match serde_json::from_value::<Settings>(Value::Object(map)) {
                Ok(s) if s.is_possible() => settings = s,
                _ => wrong(&name),
            }
        }
        Some(settings)
    }

    fn is_possible(&self) -> bool {
        self.resolution <= FINEST
            && self.volume <= 100
            && DEAD_ZONES.contains(&self.dead_zone)
            && (self.language == SYSTEM || LANGUAGES.contains(&self.language.as_str()))
    }
}

/// The settings that are in use, and those in the file: what the command line says is for this time only.
pub struct Kept {
    pub now: Settings,
    saved: Settings,
    /// As the file is.
    written: Option<Settings>,
    folder: Option<PathBuf>,
}

impl Kept {
    /// From the player's folder; none: they are not kept.
    pub fn open(folder: Option<&Path>) -> Result<Kept, String> {
        let mut saved = None;
        if let Some(folder) = folder {
            if let Some(file) = game::read(folder, FILE)? {
                let text = String::from_utf8_lossy(&file);
                // (Some editors put a mark before it.)
                let text = text.trim_start_matches('\u{feff}');
                saved = Settings::read(text, |what| {
                    eprintln!("[settings] {FILE}: {what} is not understood");
                });
                if saved.is_none() {
                    eprintln!(
                        "[settings] {FILE} is broken: it is {BROKEN} now, and they begin anew"
                    );
                    game::write(folder, BROKEN, &file)?;
                }
            }
        }
        let written = saved.clone();
        let saved = saved.unwrap_or_default();
        Ok(Kept {
            now: saved.clone(),
            saved,
            written,
            folder: folder.map(Path::to_owned),
        })
    }

    /// The player has changed them: what is different goes to the file too, what the command line said does not.
    pub fn change(&mut self, new: Settings) {
        let (before, after) = (self.now.map(), new.map());
        let mut saved = self.saved.map();
        for (name, value) in after {
            if before.get(&name) != Some(&value) {
                saved.insert(name, value);
            }
        }
        self.saved = serde_json::from_value(Value::Object(saved)).expect("made of two whole ones");
        self.now = new;
    }

    /// Write them if the file is another.
    pub fn write(&mut self) {
        let Some(folder) = &self.folder else { return };
        if self.written.as_ref() == Some(&self.saved) {
            return;
        }
        let mut text = serde_json::to_string_pretty(&self.saved).expect("texts and numbers");
        text.push('\n');
        match game::write(folder, FILE, text.as_bytes()) {
            Ok(()) => self.written = Some(self.saved.clone()),
            Err(e) => eprintln!("[settings] {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> (Option<Settings>, Vec<String>) {
        let mut wrong = Vec::new();
        let s = Settings::read(text, |w| wrong.push(w.to_owned()));
        (s, wrong)
    }

    #[test]
    fn there_and_back() {
        let s = Settings {
            aspect: Aspect::Wide,
            background: Background::Paused,
            language: "de".into(),
            ..Settings::default()
        };
        let text = serde_json::to_string_pretty(&s).unwrap();
        assert_eq!(read(&text), (Some(s.clone()), vec![]));
        assert_eq!(s.language(), 1);
    }

    #[test]
    fn what_is_wrong_is_as_usual() {
        let (s, wrong) = read(
            r#"{"aspect": "16:9", "volume": 300, "resolution": "much", "new": 1, "language": "xx",
                "keyboard": {"a": "Space", "b": "no key", "jump": "J"}}"#,
        );
        let s = s.unwrap();
        assert_eq!(s.aspect, Aspect::Wide);
        assert_eq!(
            (s.volume, s.resolution, s.language.as_str()),
            (100, 0, SYSTEM)
        );
        assert_eq!((&*s.keyboard["a"], &*s.keyboard["b"]), ("Space", "Z"));
        let mut wrong = wrong;
        wrong.sort();
        let all = [
            "keyboard.b",
            "keyboard.jump",
            "language",
            "new",
            "resolution",
            "volume",
        ];
        assert_eq!(wrong, all);
        for broken in ["", "{", "[1]"] {
            assert_eq!(read(broken).0, None);
        }
    }

    #[test]
    fn as_wide_as_the_window() {
        let mut s = Settings::default();
        let ratio = |s: &Settings| {
            [
                (960, 720),
                (1280, 720),
                (1280, 800),
                (2520, 1080),
                (720, 1280),
            ]
            .map(|w| (s.ratio(w) * 1000.0).round())
        };
        assert_eq!(ratio(&s), [1333.0, 1778.0, 1600.0, 2333.0, 1333.0]);
        s.aspect = Aspect::Wide;
        assert_eq!(ratio(&s), [1778.0; 5]);
        for (text, aspect) in [("true", Aspect::Wide), ("false", Aspect::Usual)] {
            let (s, wrong) = read(&format!("{{\"wide\": {text}}}"));
            assert_eq!((s.unwrap().aspect, wrong), (aspect, vec![]));
        }
    }

    #[test]
    fn the_command_line_is_not_kept() {
        let mut k = Kept::open(None).unwrap();
        k.now.aspect = Aspect::Wide;
        let mut new = k.now.clone();
        new.volume = 50;
        k.change(new);
        assert_eq!((k.now.aspect, k.saved.aspect), (Aspect::Wide, Aspect::Auto));
        assert_eq!((k.now.volume, k.saved.volume), (50, 50));
        // Unless it is changed then.
        let mut new = k.now.clone();
        new.aspect = Aspect::Usual;
        k.change(new.clone());
        new.aspect = Aspect::Wide;
        k.change(new);
        assert_eq!(k.saved.aspect, Aspect::Wide);
    }

    #[test]
    fn a_file() {
        let folder = std::env::temp_dir().join(format!("pkmnchannel-{}", std::process::id()));
        let mut k = Kept::open(Some(&folder)).unwrap();
        let mut new = k.now.clone();
        new.volume = 5;
        k.change(new.clone());
        k.write();
        let k = Kept::open(Some(&folder)).unwrap();
        assert!(k.now == new);
        std::fs::write(folder.join(FILE), "nonsense").unwrap();
        let k = Kept::open(Some(&folder)).unwrap();
        assert!(k.now == Settings::default());
        assert_eq!(std::fs::read(folder.join(BROKEN)).unwrap(), b"nonsense");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
