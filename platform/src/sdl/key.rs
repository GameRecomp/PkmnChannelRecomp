// SPDX-License-Identifier: MIT
//! What keys are called.

use crate::Key;
use sdl3::sys::keyboard::{
    SDL_GetKeyFromScancode, SDL_GetKeyName, SDL_GetScancodeFromName, SDL_GetScancodeName,
};
use sdl3::sys::keycode::SDL_KMOD_NONE;
use sdl3::sys::scancode::SDL_Scancode;
use std::ffi::{c_char, CStr, CString};

/// # Safety
/// SDL has just given `name`: none, or a text that ends with a zero.
unsafe fn text(name: *const c_char) -> String {
    if name.is_null() {
        return String::new();
    }
    // SAFETY: the caller's promise.
    unsafe { CStr::from_ptr(name) }
        .to_string_lossy()
        .into_owned()
}

impl Key {
    /// The same on every keyboard: what is printed there on an American one. Empty if SDL has no name for it.
    pub fn name(self) -> String {
        // SAFETY: any number may be asked for, and the names stay.
        unsafe { text(SDL_GetScancodeName(SDL_Scancode(self.0.into()))) }
    }

    pub fn from_name(name: &str) -> Option<Key> {
        let name = CString::new(name).ok()?;
        // SAFETY: the text is there and ends with a zero.
        let code = unsafe { SDL_GetScancodeFromName(name.as_ptr()) };
        u16::try_from(code.0).ok().filter(|c| *c != 0).map(Key)
    }

    /// What is printed on it on the player's keyboard. Only for the window's thread.
    pub fn label(self) -> String {
        // SAFETY: as above; the name is copied before anything else is asked.
        let label = unsafe {
            let key = SDL_GetKeyFromScancode(SDL_Scancode(self.0.into()), SDL_KMOD_NONE, false);
            text(SDL_GetKeyName(key))
        };
        if label.is_empty() {
            self.name()
        } else {
            label
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_there_and_back() {
        for key in [Key::X, Key::ENTER, Key::UP, Key::SPACE] {
            assert_eq!(Key::from_name(&key.name()), Some(key), "{}", key.name());
        }
        assert_eq!(Key::X.name(), "X");
        assert_eq!(Key::from_name("no such key"), None);
        assert_eq!(Key::from_name(""), None);
        assert_eq!(Key(511).name(), "");
    }
}
