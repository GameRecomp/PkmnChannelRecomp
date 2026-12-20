// SPDX-License-Identifier: MIT
//! What the console does before a game's own code runs: the executable and the disc's file list go to
//! memory, and what the game must know of the console to the memory's begin.

use crate::Console;
use rc_disc::Dol;
use rc_runtime::{Machine, CLOCK, RAM_SIZE, TICK};

/// The disc's second header, which the game finds through a pointer.
const SECOND_HEADER: (u64, usize) = (0x440, 0x2000);

fn cached(physical: u32) -> u32 {
    0x8000_0000 | physical
}

/// Make the machine ready to run the disc's executable (`file`).
/// `clock`: the local time in seconds since 2000.
pub fn boot(m: &mut Machine<Console>, file: &[u8], pal: bool, clock: u32) -> Result<(), String> {
    let dol = Dol::parse(file).map_err(|e| e.to_string())?;
    let disc = m.devices().di.disc();
    let fst = disc.fst;
    let failed = |e: rc_disc::Error| e.to_string();
    let header = disc.bytes(0, 0x20).map_err(failed)?;
    let second = disc
        .bytes(SECOND_HEADER.0, SECOND_HEADER.1)
        .map_err(failed)?;
    let list = disc.bytes(fst.0.into(), fst.1 as usize).map_err(failed)?;
    // At the memory's end: the file list, with room for the longest; below it the second header.
    let list_at = (RAM_SIZE - fst.2.max(fst.1)) & !31;
    let second_at = list_at - SECOND_HEADER.1 as u32;
    let ram = m.ram();
    ram.write(list_at, &list);
    ram.write(second_at, &second);
    ram.write(0, &header);
    for s in &dol.sections {
        if rc_runtime::physical(s.end()) > second_at {
            return Err("the executable does not fit into memory".into());
        }
        ram.write(rc_runtime::physical(s.addr), &s.data);
    }
    for (at, v) in [
        (0x20, 0x0d15_ea5e), // started by the console
        (0x24, 1),
        (0x28, RAM_SIZE),
        (0x2c, 3), // the console's revision
        (0x30, 0),
        (0x34, cached(second_at)),
        (0x38, cached(list_at)),
        (0x3c, fst.2),
        (0xcc, u32::from(pal)),
        (0xd0, 16 << 20), // the sound memory
        (0xf0, RAM_SIZE),
        (0xf4, cached(second_at)),
        (0xf8, (CLOCK / 3) as u32),
        (0xfc, CLOCK as u32),
    ] {
        ram.set_word(at, v);
    }
    // The console's own program shows its picture before the game's: the SDK takes the television's kind from what it
    // finds running, and NTSC if nothing is.
    m.devices().vi.start(pal);
    rc_runtime::started(m.cpu());
    m.cpu().pc = dol.entry;
    // The time goes on from what the clock says.
    m.devices().exi.set_clock(clock);
    m.set_time(u64::from(clock) * (CLOCK / TICK));
    Ok(())
}
