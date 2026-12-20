// SPDX-License-Identifier: MIT
//! Room in the program for the game's translated code (feature `code-in-program`), for systems that let no program make
//! code: iOS and the Switch. The converter page fills it (`web/src/room.rs`).

/// How much room. (The code for ARM64 has 16 million bytes.)
const SIZE: usize = 24 << 20;
/// What stands there: the page has written the code behind it, or not yet.
const EMPTY: &[u8; 8] = b"RCSPACE\0";
const FILLED: &[u8; 8] = b"RCCODES\0";
/// Where the code begins.
const CODE: usize = 64;

/// A whole page on every system.
#[repr(C, align(16384))]
struct Room {
    /// The mark, and the size of the room, or of what is in it.
    mark: [u8; 16],
    rest: [u8; SIZE - 16],
}

const fn mark() -> [u8; 16] {
    let size = (SIZE as u32).to_le_bytes();
    let mut m = [0; 16];
    let mut k = 0;
    while k < 12 {
        m[k] = if k < 8 { EMPTY[k] } else { size[k - 8] };
        k += 1;
    }
    m
}

// (On Apple's systems a segment of its own, which app/build.rs makes executable.)
#[used]
#[cfg_attr(target_vendor = "apple", link_section = "__RCODE,__rcode")]
#[cfg_attr(not(target_vendor = "apple"), link_section = ".text.rcode")]
static ROOM: Room = Room {
    mark: mark(),
    rest: [0; SIZE - 16],
};

/// The code, as [`rc_lift::blob`] has it, where it can be run; none if nobody has put it there.
pub fn code() -> Option<&'static [u8]> {
    let room = &raw const ROOM;
    // SAFETY: the static is there as long as the program, and nobody writes to it. Through a volatile pointer, as the
    // compiler sees zeros where the page has written.
    let room: *const Room = unsafe { std::ptr::read_volatile(&raw const room) };
    // SAFETY: it is one block of so many bytes.
    let room = unsafe { std::slice::from_raw_parts(room.cast::<u8>(), SIZE) };
    if room[..8] != FILLED[..] {
        return None;
    }
    let size = u32::from_le_bytes(room[8..12].try_into().expect("four bytes"));
    room[CODE..].get(..size as usize)
}
