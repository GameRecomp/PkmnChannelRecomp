// SPDX-License-Identifier: MIT
//! Something the player must read, where nobody sees what a program writes.

use sdl3::sys::messagebox::{SDL_ShowSimpleMessageBox, SDL_MESSAGEBOX_ERROR};
use std::ffi::CString;

/// Show it in a box of its own and wait until it is read. False: the system cannot.
pub fn message(title: &str, text: &str) -> bool {
    let string = |s: &str| CString::new(s.replace('\0', " ")).unwrap_or_default();
    let (title, text) = (string(title), string(text));
    // SAFETY: both end with a zero and are there until it returns; no window is needed.
    unsafe {
        SDL_ShowSimpleMessageBox(
            SDL_MESSAGEBOX_ERROR,
            title.as_ptr(),
            text.as_ptr(),
            std::ptr::null_mut(),
        )
    }
}
