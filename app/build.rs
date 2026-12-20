// SPDX-License-Identifier: MIT
//! Link options where the translated code is in the program.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let is = |name: &str, value: &str| std::env::var(name).is_ok_and(|v| v == value);
    if is("CARGO_CFG_TARGET_VENDOR", "apple")
        && std::env::var("CARGO_FEATURE_CODE_IN_PROGRAM").is_ok()
    {
        println!("cargo:rustc-link-arg-bins=-Wl,-segprot,__RCODE,rx,rx");
    }
}
