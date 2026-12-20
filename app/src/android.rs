// SPDX-License-Identifier: MIT
//! Android's start: SDL's activity loads this library (`libmain.so`, `tools/build-android.sh`) and calls `SDL_main` on a
//! thread of its own.

use std::ffi::{c_char, c_int};
use std::process::ExitCode;

#[export_name = "SDL_main"]
pub extern "C" fn android_main(_argc: c_int, _argv: *mut *mut c_char) -> c_int {
    rc_platform::android::log_to(&rc_platform::android::folder());
    let ended = std::panic::catch_unwind(crate::main);
    // (The activity keeps the process, and a second start would find this one's leftovers.)
    std::process::exit(i32::from(!matches!(ended, Ok(ExitCode::SUCCESS))));
}
