// SPDX-License-Identifier: MIT
//! The Nintendo Switch's start: libnx calls `main` of the program that `tools/build-switch.sh` links from this library.

use std::ffi::{c_char, c_int};
use std::process::ExitCode;

#[export_name = "main"]
pub extern "C" fn switch_main(_argc: c_int, _argv: *mut *mut c_char) -> c_int {
    rc_platform::horizon::start();
    // On a thread with room: the main thread has the small stack the loader gave it, and nothing stops one that grows over
    // its end.
    let program = std::thread::Builder::new()
        .name("window".into())
        .stack_size(16 << 20)
        .spawn(|| crate::main() == ExitCode::SUCCESS);
    let ended_well = program.map(|t| t.join());
    eprintln!("switch: the end ({ended_well:?})");
    c_int::from(!matches!(ended_well, Ok(Ok(true))))
}
