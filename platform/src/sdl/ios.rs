// SPDX-License-Identifier: MIT
//! iPhone and iPad: the system's own loop begins the program.

use sdl3::sys::main::SDL_RunApp;
use std::ffi::{c_char, c_int};
use std::sync::OnceLock;

static PROGRAM: OnceLock<fn()> = OnceLock::new();

unsafe extern "C" fn called(_: c_int, _: *mut *mut c_char) -> c_int {
    if let Some(program) = PROGRAM.get() {
        program();
    }
    0
}

/// Let the system start, and then `program` run.
pub fn begin(program: fn()) {
    let _ = PROGRAM.set(program);
    // SAFETY: no arguments, and a function that takes them.
    unsafe { SDL_RunApp(0, std::ptr::null_mut(), Some(called), std::ptr::null_mut()) };
}
