// SPDX-License-Identifier: MIT
//! The languages the player's system is set to.

use sdl3::sys::{locale, stdinc};
use std::ffi::CStr;

/// As two or three small letters (`de`), the one that is liked best first.
pub fn languages() -> Vec<String> {
    let mut count = 0;
    let mut out = Vec::new();
    // SAFETY: SDL gives a list of `count` pointers that are valid until it is freed, or none at all; the names end
    // with a zero.
    unsafe {
        let list = locale::SDL_GetPreferredLocales(&mut count);
        if list.is_null() {
            return out;
        }
        for i in 0..usize::try_from(count).unwrap_or(0) {
            let name = (**list.add(i)).language;
            if !name.is_null() {
                out.push(CStr::from_ptr(name).to_string_lossy().into_owned());
            }
        }
        stdinc::SDL_free(list.cast());
    }
    out
}
