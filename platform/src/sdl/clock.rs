// SPDX-License-Identifier: MIT
//! The time of day where the player is.

use sdl3::sys::time;
use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds since 1970, as if the local time were the one of Greenwich; none if the system does not know.
pub fn local_time() -> Option<i64> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    let seconds = i64::try_from(since.as_secs()).ok()?;
    let mut date = std::mem::MaybeUninit::uninit();
    // SAFETY: SDL fills the date in if it says so; it needs no start for this.
    let date = unsafe {
        let nanoseconds = seconds.checked_mul(1_000_000_000)?;
        if !time::SDL_TimeToDateTime(nanoseconds, date.as_mut_ptr(), true) {
            return None;
        }
        date.assume_init()
    };
    Some(seconds + i64::from(date.utc_offset))
}
