// SPDX-License-Identifier: MIT
//! What the player has set, in `settings.json` beside the memory card: to be changed in the menu, or with an editor.

use crate::game::{self, LANGUAGES};
use crate::pad;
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub fullscreen: bool,
    /// 16 to 9.
    pub wide: bool,
    /// Pixels for one of the console's each way; 0: what fits the GPU.
    pub resolution: u32,
    pub smooth_textures: bool,
    pub show_speed: bool,
    /// In percent.
    pub volume: u32,
    pub background: Background,
    /// The mouse, or a finger, is the hand.
    pub mouse: bool,
    /// How far a gamepad's stick is moved for nothing, in percent.
    pub dead_zone: u32,
    /// `system`, or one of the game's. For the next start.
    pub language: String,
    /// The keys and the gamepad's buttons by what they do (`pad::ACTIONS`); empty: none.
    pub keyboard: BTreeMap<String, String>,
    pub gamepad: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Settings {
        let (keyboard, gamepad) = pad::defaults();
        Settings {
            fullscreen: false,
            wide: false,
            resolution: 0,
            smooth_textures: true,
            show_speed: false,
            volume: 100,
            background: Background::Runs,
            mouse: true,
            dead_zone: 12,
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
        for (name, value) in file {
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

    /// There was no file: the program is new here.
    pub fn is_new(&self) -> bool {
        self.folder.is_some() && self.written.is_none()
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
            wide: true,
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
            r#"{"wide": true, "volume": 300, "resolution": "much", "new": 1, "language": "xx",
                "keyboard": {"a": "Space", "b": "no key", "jump": "J"}}"#,
        );
        let s = s.unwrap();
        assert!(s.wide);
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
    fn the_command_line_is_not_kept() {
        let mut k = Kept::open(None).unwrap();
        k.now.wide = true;
        let mut new = k.now.clone();
        new.volume = 50;
        k.change(new);
        assert!(k.now.wide && !k.saved.wide);
        assert_eq!((k.now.volume, k.saved.volume), (50, 50));
        // Unless it is changed then.
        let mut new = k.now.clone();
        new.wide = false;
        k.change(new.clone());
        new.wide = true;
        k.change(new);
        assert!(k.saved.wide);
    }

    #[test]
    fn a_file() {
        let folder = std::env::temp_dir().join(format!("pkmnchannel-{}", std::process::id()));
        let mut k = Kept::open(Some(&folder)).unwrap();
        assert!(k.is_new());
        let mut new = k.now.clone();
        new.volume = 5;
        k.change(new.clone());
        k.write();
        let k = Kept::open(Some(&folder)).unwrap();
        assert!(!k.is_new() && k.now == new);
        std::fs::write(folder.join(FILE), "nonsense").unwrap();
        let k = Kept::open(Some(&folder)).unwrap();
        assert!(k.now == Settings::default());
        assert_eq!(std::fs::read(folder.join(BROKEN)).unwrap(), b"nonsense");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
