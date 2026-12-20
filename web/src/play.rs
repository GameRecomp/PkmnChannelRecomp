// SPDX-License-Identifier: MIT
//! The game in the page itself (`web/site/player.js`).

use crate::File;
use rc_lift::{blob, Target};
use wasm_bindgen::prelude::*;

/// Say what went wrong, as nobody else will.
#[wasm_bindgen(start)]
fn begin() {
    std::panic::set_hook(Box::new(|what| rc_platform::log(&what.to_string())));
}

/// The module in the translated code; none if that is not for this executable and this version of the program.
#[wasm_bindgen]
pub fn module_of(code: &[u8], executable: &[u8]) -> Option<Vec<u8>> {
    let (_, start) = crate::current(code, executable, Target::Wasm).ok()?;
    Some(code[start..].to_vec())
}

/// How many functions it has at most.
#[wasm_bindgen]
pub fn functions_of(code: &[u8], executable: &[u8]) -> Result<u32, String> {
    let code = blob::read(code, executable, Target::Wasm).map_err(|e| e.to_string())?;
    let last = code.entries.iter().map(|e| e.1).max();
    Ok(last.map_or(0, |n| n + 1))
}

/// Show the game on the canvas of the page. The image has `size` bytes; the code's functions are in the table from the
/// number `first` on.
#[wasm_bindgen]
pub fn play(
    size: f64,
    code: &[u8],
    executable: &[u8],
    first: u32,
    language: Option<String>,
    speed: bool,
) -> Result<(), String> {
    let code = blob::read(code, executable, Target::Wasm).map_err(|e| e.to_string())?;
    let file = File {
        at: 0,
        size: size as u64,
    };
    // SAFETY: the page has put them there (player.js), and takes none away.
    unsafe {
        pkmnchannel_app::web::start(
            Box::new(file),
            &code,
            first as usize,
            language.as_deref(),
            speed,
        )
    }
}
