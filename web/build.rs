// SPDX-License-Identifier: MIT
//! Link options of the browser's module: the page puts the game's code into its table of functions.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_FAMILY").is_ok_and(|f| f == "wasm") {
        for arg in ["--export-table", "--growable-table", "-zstack-size=4194304"] {
            println!("cargo:rustc-cdylib-link-arg={arg}");
        }
    }
}
