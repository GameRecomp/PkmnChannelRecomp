// SPDX-License-Identifier: MIT
//! `games/*/game.toml`: what is known about a game's versions.

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u32,
    pub game: Game,
    #[serde(rename = "variant")]
    pub variants: Vec<Variant>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Game {
    pub id: String,
    pub title: String,
    pub console: String,
}

/// One version of the game: a disc.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variant {
    pub id: String,
    /// The first six letters on the disc.
    pub disc: String,
    pub region: String,
    pub languages: Vec<String>,
    /// Whether the program runs it.
    pub supported: bool,
    /// Of the whole disc.
    pub crc32: String,
    pub sha1: String,
    /// The executable, once it was looked at.
    pub dol: Option<File>,
    /// Where our patches take hold in it.
    #[serde(default)]
    pub patches: Patches,
}

/// Addresses in the executable. One that is missing leaves its patch out.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Patches {
    /// The two functions that move the hand, the one for everything and the one for the stick, and the place of the pointer
    /// to the scene.
    pub hand: Option<[u32; 3]>,
    /// How the paths of the files with the hand's models begin.
    pub hand_files: Option<String>,
    /// The one that says whether a video plays.
    pub video: Option<u32>,
    /// The one that makes a camera the one that is used.
    pub camera: Option<u32>,
    /// The one that makes the painting program's picture.
    pub painting: Option<u32>,
    /// Those that zoom the television to the whole picture, or back; the first argument is the television.
    #[serde(default)]
    pub zoom: Vec<u32>,
    /// How the paths of flat models begin that cover the whole picture, and of the one whose balls wait beside it.
    #[serde(default)]
    pub covers: Vec<String>,
    pub rolls: Option<String>,
    pub settings: Option<Settings>,
    /// The one that says how the console was started, and where it is asked whether that was by a restart.
    pub started: Option<[u32; 2]>,
    /// Bytes of files that are others when the file comes from the disc.
    #[serde(default)]
    pub mend: Vec<Mend>,
}

/// Bytes of a file on the disc that are others in memory, if they are as `was` says.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mend {
    pub file: String,
    /// Where in the file.
    pub at: u32,
    /// As hexadecimal digits.
    pub was: String,
    pub becomes: String,
    /// What it is for.
    pub why: String,
}

impl Patches {
    /// The functions something of ours is told of when they are come to.
    pub fn functions(&self) -> Vec<u32> {
        let mut all = Vec::new();
        all.extend(self.hand.iter().flat_map(|h| &h[..2]));
        all.extend(self.video.iter().chain(&self.camera).chain(&self.painting));
        all.extend(&self.zoom);
        all.extend(self.started.iter().map(|s| s[0]));
        if let Some(s) = &self.settings {
            all.extend([s.panel, s.pressed[0], s.hidden, s.step]);
        }
        all
    }
}

/// What the game's own settings need.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// The function that makes a panel with fields to press.
    pub panel: u32,
    /// The one that tells which field was pressed, and where a panel calls it from.
    pub pressed: [u32; 2],
    /// The one that hides a panel.
    pub hidden: u32,
    /// One that is called once for each of the game's steps, when no script runs.
    pub step: u32,
    /// The one that gives a text, and the number of the options' field for the settings.
    pub text: [u32; 2],
    /// The ones that set them.
    pub surround: u32,
    pub language: u32,
    /// Where the scripts' variables are that are kept with the game.
    pub variables: u32,
    /// Where it stands whether a panel is shown, which language it is, and whether that is being loaded.
    pub state: [u32; 3],
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub size: u64,
    pub sha256: String,
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Manifest, String> {
        let m: Manifest = toml::from_str(text).map_err(|e| e.to_string())?;
        if m.schema != 1 {
            return Err(format!("schema {} is not known", m.schema));
        }
        Ok(m)
    }

    /// Pkmn Channel's.
    pub fn pkmn_channel() -> &'static Manifest {
        static READ: std::sync::OnceLock<Manifest> = std::sync::OnceLock::new();
        READ.get_or_init(|| {
            Manifest::parse(include_str!("../../../../games/pkmnchannel/game.toml"))
                .expect("the manifest in the repository (a test reads it)")
        })
    }

    /// The version with these letters on its disc.
    pub fn by_disc(&self, id: &str) -> Option<&Variant> {
        self.variants.iter().find(|v| v.disc == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_games_manifest_is_whole() {
        let m = Manifest::pkmn_channel();
        assert_eq!(m.game.id, "pkmnchannel");
        for v in &m.variants {
            assert_eq!(v.disc.len(), 6, "{}", v.id);
            assert_eq!(v.crc32.len(), 8, "{}", v.id);
            assert_eq!(v.sha1.len(), 40, "{}", v.id);
            // What is run must be known.
            assert!(!v.supported || v.dol.is_some(), "{}", v.id);
        }
        assert!(m.by_disc("GPAP01").is_some_and(|v| v.supported));
    }
}
