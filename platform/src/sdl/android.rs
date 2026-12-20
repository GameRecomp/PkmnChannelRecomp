// SPDX-License-Identifier: MIT
//! Android, where SDL's activity runs the program as a library (`tools/build-android`): where its files
//! are, its log, and the files the player chooses, which are no files but addresses of another
//! app's (`content://`).

use sdl3::sys::iostream::{
    SDL_CloseIO, SDL_GetIOStatus, SDL_IOFromFile, SDL_IOStream, SDL_ReadIO, SDL_SeekIO,
    SDL_IO_SEEK_CUR, SDL_IO_SEEK_END, SDL_IO_SEEK_SET, SDL_IO_STATUS_ERROR,
};
use sdl3::sys::properties::SDL_GetPointerProperty;
use sdl3::sys::system::{SDL_GetAndroidExternalStoragePath, SDL_GetAndroidInternalStoragePath};
use sdl3::sys::video::{SDL_GetWindowProperties, SDL_PROP_WINDOW_ANDROID_WINDOW_POINTER};
use std::ffi::{c_int, CStr, CString};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::fd::IntoRawFd;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;

/// The program's own folder: on the part of the storage a computer sees over USB
/// (`Android/data/<package>/files`), if there is one.
pub fn folder() -> PathBuf {
    // SAFETY: SDL runs (its activity started this program); both texts stay.
    let path = unsafe {
        let shared = SDL_GetAndroidExternalStoragePath();
        let path = if shared.is_null() {
            SDL_GetAndroidInternalStoragePath()
        } else {
            shared
        };
        if path.is_null() {
            return PathBuf::from("/data/local/tmp");
        }
        CStr::from_ptr(path)
    };
    PathBuf::from(path.to_string_lossy().into_owned())
}

/// The app's own file, the `.apk`: in the folder this library was put into.
pub fn app() -> Option<PathBuf> {
    // (Android maps the file too, as it has the app's classes and pictures.)
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    let library = maps.lines().find(|l| l.ends_with("/libmain.so"))?;
    let library = Path::new(&library[library.find('/')?..]);
    let app = library.ancestors().nth(3)?.join("base.apk");
    app.is_file().then_some(app)
}

/// The surface (`ANativeWindow`) the window has now, to tell it from another: none while the app is
/// away.
pub fn surface(window: &sdl3::video::Window) -> Option<usize> {
    // SAFETY: the window is there; its properties are SDL's.
    let at = unsafe {
        SDL_GetPointerProperty(
            SDL_GetWindowProperties(window.raw()),
            SDL_PROP_WINDOW_ANDROID_WINDOW_POINTER,
            std::ptr::null_mut(),
        )
    };
    (!at.is_null()).then(|| at as usize)
}

unsafe extern "C" {
    fn dup2(old: c_int, new: c_int) -> c_int;
}

/// What the program says goes into `log.txt` in `folder`; Android throws it away.
pub fn log_to(folder: &Path) {
    let file = std::fs::create_dir_all(folder)
        .and_then(|()| std::fs::File::create(folder.join("log.txt")));
    if let Ok(f) = file {
        let f = f.into_raw_fd();
        // SAFETY: an open file takes the place of what is written to.
        unsafe {
            dup2(f, 1);
            dup2(f, 2);
        }
    }
}

/// A file through SDL, which also reads `content://`.
pub struct File(NonNull<SDL_IOStream>);

// SAFETY: SDL's streams belong to no thread.
unsafe impl Send for File {}

fn failed() -> io::Error {
    io::Error::other(sdl3::get_error().to_string())
}

pub fn open(path: &Path) -> io::Result<File> {
    let name = CString::new(path.to_string_lossy().into_owned())?;
    // SAFETY: two texts that end in a zero.
    let stream = unsafe { SDL_IOFromFile(name.as_ptr(), c"rb".as_ptr()) };
    NonNull::new(stream).map(File).ok_or_else(failed)
}

impl Read for File {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        // SAFETY: an open stream, and room for what is asked for.
        let n = unsafe { SDL_ReadIO(self.0.as_ptr(), out.as_mut_ptr().cast(), out.len()) };
        // SAFETY: an open stream.
        if n == 0
            && !out.is_empty()
            && unsafe { SDL_GetIOStatus(self.0.as_ptr()) } == SDL_IO_STATUS_ERROR
        {
            return Err(failed());
        }
        Ok(n)
    }
}

impl Seek for File {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let (by, from) = match to {
            SeekFrom::Start(n) => (n as i64, SDL_IO_SEEK_SET),
            SeekFrom::Current(n) => (n, SDL_IO_SEEK_CUR),
            SeekFrom::End(n) => (n, SDL_IO_SEEK_END),
        };
        // SAFETY: an open stream.
        let at = unsafe { SDL_SeekIO(self.0.as_ptr(), by, from) };
        u64::try_from(at).map_err(|_| failed())
    }
}

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: opened by `open`, closed once.
        unsafe { SDL_CloseIO(self.0.as_ptr()) };
    }
}
