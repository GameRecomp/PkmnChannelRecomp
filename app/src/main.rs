// SPDX-License-Identifier: MIT
//! The program on a computer, and on iPhone and iPad.

#[cfg(not(target_os = "ios"))]
fn main() -> std::process::ExitCode {
    pkmnchannel_app::main()
}

// (There the system has the first word, and calls the program.)
#[cfg(target_os = "ios")]
fn main() {
    rc_platform::begin(|| {
        // (What went wrong was said.)
        let _ = pkmnchannel_app::main();
    });
}
