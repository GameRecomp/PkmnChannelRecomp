// SPDX-License-Identifier: MIT
//! The player's saved game, in `save.json`: every part of it by its name. The game itself knows only its memory card,
//! so one is made of the file when it starts, and what it writes there is told in the file again. A card from before,
//! or from another program, is taken if there is no such file yet.

use crate::game::{read, write};
use rc_save::card::{self, Found};
use rc_save::json;
use std::path::Path;

const SAVE: &str = "save.json";
/// One somebody changed, and that cannot be read: it is not lost when the game saves.
const BROKEN: &str = "save.broken.json";
/// The whole card, as other programs keep it.
const CARD: &str = "memory-card-a.raw";
/// Its name when everything of it is in the file.
#[cfg(not(target_family = "wasm"))]
const TAKEN: &str = "memory-card-a.taken.raw";

/// The card for the console's slot: with the player's saved game, or ready for one.
pub fn card(user: Option<&Path>, slot: &[u8; 12]) -> Result<Vec<u8>, String> {
    let Some(user) = user else {
        return Ok(card::write(None, slot));
    };
    if let Some(file) = read(user, SAVE)? {
        let told = std::str::from_utf8(&file).map_err(|e| e.to_string());
        match told.and_then(json::read) {
            Ok((save, complaints)) => {
                for c in complaints {
                    eprintln!("[save] {SAVE}: {c}");
                }
                return Ok(card::write(Some(&save), slot));
            }
            Err(e) => {
                eprintln!("[save] {SAVE}: {e}; it is now {BROKEN}");
                write(user, BROKEN, &file)?;
            }
        }
    }
    let Some(kept) = read(user, CARD)? else {
        return Ok(card::write(None, slot));
    };
    Ok(match card::read(&kept) {
        Found::Save(save) => card::write(Some(&save), slot),
        Found::Nothing => card::write(None, slot),
        // (The game says what it thinks of it.)
        Found::Broken => kept,
    })
}

/// The card was written to: keep the saved game on it. While the game is still at it there is no whole one; then the
/// last one stays, and the next change comes soon.
pub fn keep(user: &Path, card: &[u8]) -> Result<(), String> {
    let Found::Save(save) = card::read(card) else {
        return Ok(());
    };
    write(user, SAVE, json::write(&save).as_bytes())?;
    // (A page cannot give a file another name. The new one counts there too.)
    #[cfg(not(target_family = "wasm"))]
    if let Err(e) = std::fs::rename(user.join(CARD), user.join(TAKEN)) {
        if e.kind() != std::io::ErrorKind::NotFound {
            eprintln!("[save] {CARD}: {e}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_becomes_a_file() {
        let user = std::env::temp_dir().join(format!("pkmnchannel-saves-{}", std::process::id()));
        std::fs::create_dir_all(&user).unwrap();
        let slot = [3; 12];
        let empty = card(Some(&user), &slot).unwrap();
        assert_eq!(card::read(&empty), Found::Nothing);
        // The game writes; it is only half done at first.
        keep(&user, &empty).unwrap();
        assert_eq!(read(&user, SAVE).unwrap(), None);
        let begin = r#"{"format": "pkmnchannel-save", "version": 1, "player": {"money": 70}}"#;
        let (save, _) = json::read(begin).unwrap();
        // A card from before.
        let old = card::write(Some(&save), &slot);
        write(&user, CARD, &old).unwrap();
        let taken = card(Some(&user), &slot).unwrap();
        assert_eq!(card::read(&taken), Found::Save(Box::new(save)));
        keep(&user, &taken).unwrap();
        assert!(read(&user, CARD).unwrap().is_none() && read(&user, TAKEN).unwrap().is_some());
        assert_eq!(card(Some(&user), &slot).unwrap(), taken);
        // A file that cannot be read is put aside.
        write(&user, SAVE, b"{").unwrap();
        assert_eq!(card(Some(&user), &slot).unwrap(), empty);
        assert_eq!(read(&user, BROKEN).unwrap().unwrap(), b"{");
        std::fs::remove_dir_all(&user).unwrap();
    }
}
