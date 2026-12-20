// SPDX-License-Identifier: MIT
//! The Nintendo Switch (Horizon; homebrew on libnx and devkitA64's newlib): what Rust's std and its
//! crates ask of the C library that newlib and libnx lack, the program's start, and what SDL3 is
//! elsewhere: the window (`window`, drawn on through `egl`), the controllers and the touch screen
//! (`hid`), the sound (`audio`); and the CPU's clock (`clock`).
//!
//! std is built for the Switch from source (`tools/build-switch`): threads, files and clocks go
//! through newlib, which libnx backs with the system's threads, the SD card (`sdmc:`) and its
//! clocks.

mod audio;
mod clock;
mod egl;
mod hid;
mod window;

pub use audio::Audio;
pub use window::{run, Window};

use std::ffi::{c_char, c_int, c_long, c_void};

unsafe extern "C" {
    /// libnx: fills `buf` from the kernel's random source.
    fn randomGet(buf: *mut c_void, len: usize);
    /// newlib.
    fn dup2(old: c_int, new: c_int) -> c_int;
    /// libnx: the language the system is set to, as letters that end with a zero (`en-GB`), in 8 bytes.
    fn setInitialize() -> u32;
    fn setGetSystemLanguage(code: *mut u64) -> u32;
    fn setExit();
    /// libnx: the file system within the program, from here on under this name.
    fn romfsMountSelf(name: *const c_char) -> u32;
}

/// std's random numbers (the keys of `HashMap`): the kernel's.
///
/// # Safety
///
/// `buf` points to `len` writable bytes (std's caller guarantees it).
#[no_mangle]
pub unsafe extern "C" fn getrandom(buf: *mut c_void, len: usize, _flags: u32) -> isize {
    // SAFETY: the caller's buffer, as above.
    unsafe { randomGet(buf, len) };
    len as isize
}

/// The `getrandom` crate's random numbers (versions 0.3 and 0.4, both built with
/// `--cfg getrandom_backend="custom"` by `tools/build-switch`): the kernel's. Both declare this
/// function returning `Result<(), getrandom::Error>`, an error being a non-zero `i32`; never an
/// error here.
///
/// # Safety
///
/// `dest` points to `len` writable bytes (the crate's caller guarantees it).
#[no_mangle]
pub unsafe fn __getrandom_v03_custom(
    dest: *mut u8,
    len: usize,
) -> Result<(), std::num::NonZeroI32> {
    // SAFETY: the caller's buffer, as above.
    unsafe { randomGet(dest.cast(), len) };
    Ok(())
}

/// What std asks `sysconf` for: the page size and the cores (homebrew runs on cores 0 to 2; the
/// fourth is the system's). newlib's numbers.
#[no_mangle]
pub extern "C" fn sysconf(name: c_int) -> c_long {
    const SC_PAGESIZE: c_int = 8;
    const SC_NPROCESSORS_CONF: c_int = 9;
    const SC_NPROCESSORS_ONLN: c_int = 10;
    match name {
        SC_PAGESIZE => 0x1000,
        SC_NPROCESSORS_CONF | SC_NPROCESSORS_ONLN => 3,
        _ => -1,
    }
}

/// The player's folder on the SD card: settings, saved games and the log.
pub const FOLDER: &str = "sdmc:/switch/pkmnchannelrecomp";

/// The language the console is set to.
pub fn languages() -> Vec<String> {
    let mut code = 0u64;
    // SAFETY: plain calls into libnx, with room for the answer.
    let known = unsafe {
        let known = setInitialize() == 0 && setGetSystemLanguage(&mut code) == 0;
        setExit();
        known
    };
    let letters = code.to_le_bytes();
    let short = letters.iter().take_while(|c| c.is_ascii_lowercase());
    let short: String = short.map(|&c| char::from(c)).collect();
    if known && !short.is_empty() {
        vec![short]
    } else {
        Vec::new()
    }
}

/// Seconds since 1970 by the console's clock on the wall.
pub fn local_time() -> Option<i64> {
    let mut now = 0;
    // SAFETY: plain calls into newlib; the answer of the second one stays.
    unsafe {
        libc_time(&mut now);
        let tm = localtime(&now);
        if tm.is_null() {
            return None;
        }
        // (As if it were Greenwich's: the difference to what the clock says is the place's.)
        let tm = &*tm;
        let days = days(
            i64::from(tm.year) + 1900,
            i64::from(tm.month),
            i64::from(tm.day),
        );
        let of_day = i64::from(tm.hour) * 3600 + i64::from(tm.minute) * 60 + i64::from(tm.second);
        Some(days * 86_400 + of_day)
    }
}

/// newlib's `struct tm`.
#[repr(C)]
struct Tm {
    second: c_int,
    minute: c_int,
    hour: c_int,
    day: c_int,
    /// From 0 on.
    month: c_int,
    /// Since 1900.
    year: c_int,
    rest: [c_int; 3],
}

unsafe extern "C" {
    #[link_name = "time"]
    fn libc_time(to: *mut i64) -> i64;
    fn localtime(time: *const i64) -> *const Tm;
}

/// The days from the first of January 1970 to a date, its month counted from 0.
fn days(year: i64, month: i64, day: i64) -> i64 {
    // (The year begins in March: the day more then is its last one.)
    let (y, m) = if month < 2 {
        (year - 1, month + 10)
    } else {
        (year, month - 2)
    };
    365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day - 1 - 719_468
}

pub fn message(title: &str, text: &str) {
    eprintln!("{title}: {text}");
}

/// Before anything else: the folder made, what is printed written to `log.txt` there (a homebrew
/// program has no console), the files within the program found as `romfs:`, the environment read from `env.txt`.
pub fn start() {
    use std::os::fd::IntoRawFd;
    let _ = std::fs::create_dir_all(FOLDER);
    if let Ok(log) = std::fs::File::create(format!("{FOLDER}/log.txt")) {
        let fd = log.into_raw_fd();
        // SAFETY: newlib's dup2 on a file this program keeps open for good.
        unsafe {
            dup2(fd, 1);
            dup2(fd, 2);
        }
    }
    // Threads get little room for their stacks here unless it is said: as much as elsewhere.
    // SAFETY: before any other thread starts, nothing reads the environment meanwhile.
    unsafe { std::env::set_var("RUST_MIN_STACK", "4194304") };
    // SAFETY: a plain call into libnx, before any other thread starts.
    let within = unsafe { romfsMountSelf(c"romfs".as_ptr()) };
    if within != 0 {
        eprintln!("switch: no files in the program ({within:#x})");
    }
    environment();
    clock::boost();
}

/// The homebrew menu starts a program without an environment: `env.txt` in the folder
/// gives it one, a `NAME=value` a line (docs/DEVELOPMENT.md, "Environment"; `#` begins
/// a comment).
fn environment() {
    let Ok(text) = std::fs::read_to_string(format!("{FOLDER}/env.txt")) else {
        return;
    };
    for line in text.lines().map(str::trim) {
        if line.starts_with('#') {
            continue;
        }
        if let Some((name, value)) = line.split_once('=') {
            eprintln!("switch: {name}={value} (env.txt)");
            // SAFETY: before any other thread starts, nothing reads the environment meanwhile.
            unsafe { std::env::set_var(name.trim(), value.trim()) };
        }
    }
}
