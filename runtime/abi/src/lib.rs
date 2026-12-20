// SPDX-License-Identifier: MIT
//! The CPU's state as the translated code, the interpreter and the runtime share it.
//!
//! Translated code knows the fields by their offsets ([`at`]).

use std::ffi::c_void;

/// The console's memory, at physical address 0. Who allocates it adds [`RAM_SPARE`] bytes, so that an access
/// that begins within it ends within the allocation.
pub const RAM_SIZE: u32 = 24 << 20;
pub const RAM_SPARE: u32 = 256;

/// The physical address of a program's: the cached and the uncached view are the same memory.
pub const fn physical(addr: u32) -> u32 {
    addr & PHYSICAL
}
pub const PHYSICAL: u32 = 0x3fff_ffff;

/// A translated function: it goes on at `cpu.pc`, which must be one of its entries, and comes back with
/// where to go on in `cpu.pc`.
pub type Lifted = unsafe extern "C" fn(cpu: *mut Cpu, ram: *mut u8);

/// Special registers by their numbers.
pub mod spr {
    pub const XER: usize = 1;
    pub const LR: usize = 8;
    pub const CTR: usize = 9;
    pub const DEC: usize = 22;
    pub const SRR0: usize = 26;
    pub const SRR1: usize = 27;
    /// The time base, as `mftb` reads it.
    pub const TBL: usize = 268;
    pub const TBU: usize = 269;
    /// The time base, as `mtspr` writes it.
    pub const TBL_WRITE: usize = 284;
    pub const TBU_WRITE: usize = 285;
    pub const PVR: usize = 287;
    pub const GQR0: usize = 912;
    pub const HID2: usize = 920;
    pub const WPAR: usize = 921;
    pub const DMAU: usize = 922;
    pub const DMAL: usize = 923;
    pub const HID0: usize = 1008;
    pub const L2CR: usize = 1017;
}

/// The machine state register's bits.
pub mod msr {
    /// External interrupts and the decrementer's.
    pub const EE: u32 = 0x8000;
    /// The floating-point unit is on.
    pub const FP: u32 = 0x2000;
    /// What an exception keeps of the register.
    pub const KEPT: u32 = 0x87c0_ffff;
    /// What an exception clears: interrupts, privilege, floating point, tracing, translation.
    pub const CLEARED: u32 = 0x0004_ef36;
}

/// Why translated code came back, where the next address alone does not say it.
pub mod asks {
    /// From a loop that only waits for a change in memory.
    pub const WAITING: u32 = 1;
    /// An exception that waited is allowed now.
    pub const EXCEPTION: u32 = 2;
}

/// A condition field's bits.
pub mod cr {
    pub const LT: u8 = 8;
    pub const GT: u8 = 4;
    pub const EQ: u8 = 2;
    /// Overflow; not comparable.
    pub const SO: u8 = 1;
}

/// The functions translated code calls. `cpu` is the state they were entered with.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Helpers {
    /// Read `size` bytes that are not in plain memory.
    pub read: unsafe extern "C" fn(cpu: *mut Cpu, addr: u32, size: u32) -> u64,
    pub write: unsafe extern "C" fn(cpu: *mut Cpu, addr: u32, size: u32, value: u64),
    /// There are at least [`BLOCK`] bytes in the pipe.
    pub pipe: unsafe extern "C" fn(cpu: *mut Cpu),
    /// `x * y + z`, rounded once.
    pub fused: unsafe extern "C" fn(x: f64, y: f64, z: f64) -> f64,
    /// Do the instruction `word` at `cpu.pc` on the state, which goes on behind it.
    pub interpret: unsafe extern "C" fn(cpu: *mut Cpu, word: u32),
}

/// The pipe to the graphics chip, which takes what is written to [`PIPE_ADDRESS`] 32 bytes at a time. The
/// games write to it more often than to anything else, so translated code does it itself.
#[repr(C)]
pub struct Pipe {
    pub count: u32,
    pub bytes: [u8; 2 * BLOCK],
}

pub const BLOCK: usize = 32;
/// Physical; and as far as it goes, for any address within is the same.
pub const PIPE_ADDRESS: u32 = 0x0c00_8000;
pub const PIPE_SIZE: u32 = 0x1000;

impl Default for Pipe {
    fn default() -> Self {
        Pipe {
            count: 0,
            bytes: [0; 2 * BLOCK],
        }
    }
}

#[repr(C)]
pub struct Cpu {
    pub gpr: [u32; 32],
    /// The floating-point registers' two halves, as bits. Single values are kept as doubles.
    pub fpr: [[u64; 2]; 32],
    /// The condition fields, four bits each ([`cr`]).
    pub cr: [u8; 8],
    /// Where to go on.
    pub pc: u32,
    pub lr: u32,
    pub ctr: u32,
    pub msr: u32,
    /// The XER in its parts: carry, overflow, its summary (0 or 1 each), the count for strings.
    pub ca: u8,
    pub ov: u8,
    pub so: u8,
    pub count: u8,
    pub fpscr: u32,
    /// How long until something else is due: counted down by what runs.
    pub cycles: i64,
    /// What translated code that came back wants of the dispatcher ([`asks`]), or 0.
    pub asks: u32,
    /// Not 0: an exception waits for being allowed ([`msr::EE`]).
    pub pending: u32,
    /// What `lwarx` reserved, its lowest bit set; or 0.
    pub reserved: u32,
    pub segments: [u32; 16],
    /// Every other special register, by its number.
    pub spr: [u32; 1024],
    /// For translated code: the functions it calls, and whose state this is.
    pub helpers: *const Helpers,
    pub host: *mut c_void,
    pub pipe: *mut Pipe,
}

/// Where the fields are, for code that is made. That runs where a pointer has 64 bits; where it is made one may have 32, in
/// a browser, so what comes after a pointer is counted here.
pub mod at {
    use super::{Cpu, Helpers, Pipe};
    use std::mem::{offset_of, size_of};

    const POINTER: i32 = 8;

    pub const GPR: i32 = offset_of!(Cpu, gpr) as i32;
    pub const FPR: i32 = offset_of!(Cpu, fpr) as i32;
    pub const CR: i32 = offset_of!(Cpu, cr) as i32;
    pub const PC: i32 = offset_of!(Cpu, pc) as i32;
    pub const LR: i32 = offset_of!(Cpu, lr) as i32;
    pub const CTR: i32 = offset_of!(Cpu, ctr) as i32;
    pub const MSR: i32 = offset_of!(Cpu, msr) as i32;
    pub const PENDING: i32 = offset_of!(Cpu, pending) as i32;
    pub const PIPE: i32 = HELPERS + 2 * POINTER;
    pub const PIPE_COUNT: i32 = offset_of!(Pipe, count) as i32;
    pub const PIPE_BYTES: i32 = offset_of!(Pipe, bytes) as i32;
    pub const CA: i32 = offset_of!(Cpu, ca) as i32;
    pub const SO: i32 = offset_of!(Cpu, so) as i32;
    pub const CYCLES: i32 = offset_of!(Cpu, cycles) as i32;
    pub const ASKS: i32 = offset_of!(Cpu, asks) as i32;
    pub const SPR: i32 = offset_of!(Cpu, spr) as i32;
    pub const HELPERS: i32 = (SPR + 4 * 1024 + POINTER - 1) / POINTER * POINTER;
    /// Of the helpers.
    pub const READ: i32 = 0;
    pub const WRITE: i32 = POINTER;
    pub const PIPE_FULL: i32 = 2 * POINTER;
    pub const FUSED: i32 = 3 * POINTER;
    pub const INTERPRET: i32 = 4 * POINTER;

    // Wherever such code can run it is as the compiler has it.
    const _: () = assert!(
        size_of::<usize>() != POINTER as usize
            || offset_of!(Cpu, helpers) == HELPERS as usize
                && offset_of!(Cpu, pipe) == PIPE as usize
                && offset_of!(Helpers, read) == READ as usize
                && offset_of!(Helpers, write) == WRITE as usize
                && offset_of!(Helpers, pipe) == PIPE_FULL as usize
                && offset_of!(Helpers, fused) == FUSED as usize
                && offset_of!(Helpers, interpret) == INTERPRET as usize
    );
}

impl Default for Cpu {
    fn default() -> Self {
        Cpu {
            gpr: [0; 32],
            fpr: [[0; 2]; 32],
            cr: [0; 8],
            pc: 0,
            lr: 0,
            ctr: 0,
            msr: 0,
            ca: 0,
            ov: 0,
            so: 0,
            count: 0,
            fpscr: 0,
            cycles: 0,
            asks: 0,
            pending: 0,
            reserved: 0,
            segments: [0; 16],
            spr: [0; 1024],
            helpers: std::ptr::null(),
            host: std::ptr::null_mut(),
            pipe: std::ptr::null_mut(),
        }
    }
}

impl Cpu {
    /// A half of a floating-point register.
    pub fn f(&self, r: usize, half: usize) -> f64 {
        f64::from_bits(self.fpr[r][half])
    }

    pub fn set_f(&mut self, r: usize, half: usize, v: f64) {
        self.fpr[r][half] = v.to_bits();
    }

    /// The whole condition register, its first field at the top.
    pub fn cr_word(&self) -> u32 {
        self.cr.iter().fold(0, |w, &f| w << 4 | u32::from(f & 15))
    }

    pub fn set_cr_word(&mut self, w: u32) {
        for (i, f) in self.cr.iter_mut().enumerate() {
            *f = (w >> (28 - 4 * i) & 15) as u8;
        }
    }

    pub fn xer(&self) -> u32 {
        let bit = |b: u8, at: u32| u32::from(b & 1) << at;
        bit(self.so, 31) | bit(self.ov, 30) | bit(self.ca, 29) | u32::from(self.count & 0x7f)
    }

    pub fn set_xer(&mut self, v: u32) {
        self.so = (v >> 31) as u8;
        self.ov = (v >> 30 & 1) as u8;
        self.ca = (v >> 29 & 1) as u8;
        self.count = (v & 0x7f) as u8;
    }

    /// Enter the exception whose vector this is, to come back to `back`.
    pub fn exception(&mut self, vector: u32, back: u32) {
        self.spr[spr::SRR0] = back;
        self.spr[spr::SRR1] = self.msr & msr::KEPT;
        self.msr &= !msr::CLEARED;
        self.pc = vector;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_made_of_parts() {
        let mut c = Cpu::default();
        c.set_cr_word(0x1234_5678);
        assert_eq!(c.cr, [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(c.cr_word(), 0x1234_5678);
        c.set_xer(0xa000_0011);
        assert_eq!((c.so, c.ov, c.ca, c.count), (1, 0, 1, 0x11));
        assert_eq!(c.xer(), 0xa000_0011);
    }
}
