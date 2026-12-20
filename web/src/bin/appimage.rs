// SPDX-License-Identifier: MIT
//! The program without the game as an AppImage (`tools/template.sh`):
//!
//! `appimage RUNTIME PROGRAM ICON.svg ICON.png OUT`: the PNG for who takes no SVG, as the AppImage's own icon.

use pkmnchannel_web::appimage::{around, Data, File};
use std::process::ExitCode;

const DESKTOP: &str =
    "[Desktop Entry]\nType=Application\nName=Pkmn Channel\nExec=AppRun\nIcon=pkmnchannel\n\
    Categories=Game;\nTerminal=false\n";

fn make(args: &[String]) -> Result<(), String> {
    let [runtime, program, icon, png, out] = args else {
        return Err("appimage RUNTIME PROGRAM ICON.svg ICON.png OUT".into());
    };
    let read = |path: &String| std::fs::read(path).map_err(|e| format!("{path}: {e}"));
    let file = |name: &str, mode, data| File {
        name: name.into(),
        mode,
        data: Data::Here(data),
    };
    let png = read(png)?;
    let files = vec![
        file("AppRun", 0o755, read(program)?),
        file("pkmnchannel.desktop", 0o644, DESKTOP.into()),
        file("pkmnchannel.svg", 0o644, read(icon)?),
        file("pkmnchannel.png", 0o644, png.clone()),
        file(".DirIcon", 0o644, png),
    ];
    let made = around(&read(runtime)?, files).ok_or("the program is too large")?;
    std::fs::write(out, made.concat()).map_err(|e| format!("{out}: {e}"))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match make(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
