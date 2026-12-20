// SPDX-License-Identifier: MIT
//! The program in a browser: the page (web/site/play.js) has the player's image and the translated code already.

use crate::game::{self, Options, LANGUAGES};
use crate::play;
use crate::settings::Kept;
use rc_disc::image::Source;
use rc_disc::Image;
use rc_lift::blob::Blob;
use rc_runtime::Code;
use std::path::{Path, PathBuf};

/// Show the game on the page's canvas. `code`: its translated code, whose functions are in the browser's table from the number
/// `first` on.
///
/// # Safety
/// They are.
pub unsafe fn start(
    image: Box<dyn Source>,
    code: &Blob,
    first: usize,
    language: Option<&str>,
    speed: bool,
) -> Result<(), String> {
    // SAFETY: the caller's promise.
    let code = unsafe { Code::at_place(&code.entries, first)? };
    let image = Image::new(image).map_err(|e| e.to_string())?;
    // (There are no folders: the files have only names.)
    let user = PathBuf::new();
    let settings = Kept::open(Some(Path::new("")))?;
    let known = language.and_then(|l| LANGUAGES.iter().position(|k| *k == l));
    let language = known.map_or_else(|| settings.now.language(), |n| n as u8);
    let options = Options {
        disc: PathBuf::new(),
        generated: PathBuf::new(),
        language,
        interpret: false,
        log: false,
        original: false,
        wide: false,
        speed,
        user: Some(user),
        clock: game::clock(),
    };
    let of = options.clone();
    play::show(
        &options,
        settings,
        Box::new(move || {
            let disc = rc_disc::Disc::new(image).map_err(|e| e.to_string())?;
            let (disc, variant, file) = game::known(disc).map_err(|e| e.to_string())?;
            game::begin(&of, disc, &variant, &file, code).map_err(|e| e.to_string())
        }),
    )
}
