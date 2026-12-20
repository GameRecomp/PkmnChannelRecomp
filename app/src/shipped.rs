// SPDX-License-Identifier: MIT
//! What came with the program, if the converter page has put it there: the player's image and the translated code. They are
//! beside the program, or in the app itself (Android, the Switch), or the code in the program (iOS, the Switch:
//! [`crate::room`]).

use rc_disc::image::Source;
use std::path::{Path, PathBuf};

/// Between an archive's path and a file's name in it.
const WITHIN: char = '!';

/// The folder the program is in.
pub fn beside() -> Option<PathBuf> {
    // (The homebrew menu says where, but nothing else can be the case.)
    #[cfg(target_os = "horizon")]
    return Some(rc_platform::horizon::FOLDER.into());
    #[cfg(not(target_os = "horizon"))]
    {
        let program = std::env::current_exe().ok()?;
        let folder = program.parent()?;
        // (In an app on a Mac the files are beside the program's folder.)
        if cfg!(target_os = "macos") && folder.ends_with("Contents/MacOS") {
            return Some(folder.with_file_name("Resources"));
        }
        Some(folder.to_owned())
    }
}

/// The folder a program that is one file, or an app, is in: where the player sees it.
pub fn around() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        let app = beside()?.ancestors().nth(2)?.to_owned();
        return app
            .extension()
            .is_some_and(|e| e == "app")
            .then(|| app.with_file_name(""));
    }
    let image = std::env::var_os("APPIMAGE").map(PathBuf::from);
    image?.parent().map(Path::to_owned)
}

/// The files of the app: addresses [`source`] knows.
pub fn in_the_app() -> Vec<PathBuf> {
    #[cfg(target_os = "android")]
    if let Some(app) = rc_platform::android::app() {
        let name = |end: &str| format!("{}{WITHIN}assets/game.{end}", app.display()).into();
        return vec![name("gcz"), name("iso")];
    }
    if cfg!(target_os = "horizon") {
        return vec!["romfs:/game.gcz".into(), "romfs:/game.iso".into()];
    }
    Vec::new()
}

/// An image to be read: a file's, one within an archive, or on a phone another app's.
pub fn source(path: &Path) -> std::io::Result<Box<dyn Source>> {
    if let Some((archive, name)) = path.to_str().and_then(|p| p.split_once(WITHIN)) {
        if let Ok(archive) = std::fs::File::open(archive) {
            let part = rc_disc::archive::part(archive, name);
            let part = part.ok_or_else(|| std::io::Error::other("it is not in the app"))?;
            return Ok(Box::new(part));
        }
    }
    Ok(Box::new(rc_platform::open(path)?))
}

/// The translated code that came as a file.
#[cfg(not(feature = "code-in-program"))]
pub fn code(name: &str) -> Option<Vec<u8>> {
    #[cfg(target_os = "android")]
    {
        use std::io::Read;
        let app = std::fs::File::open(rc_platform::android::app()?).ok()?;
        let mut part = rc_disc::archive::part(app, &format!("assets/{name}"))?;
        let mut code = Vec::new();
        part.read_to_end(&mut code).ok()?;
        Some(code)
    }
    #[cfg(not(target_os = "android"))]
    std::fs::read(beside()?.join(name)).ok()
}
