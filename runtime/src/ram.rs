// SPDX-License-Identifier: MIT
//! The console's memory. Translated code writes to it through a pointer of its own, so nobody ever holds a
//! reference into it: everything goes through these functions, which take physical addresses.

use rc_abi::{RAM_SIZE, RAM_SPARE};
use std::alloc::{alloc_zeroed, dealloc, handle_alloc_error, Layout};

pub struct Ram(*mut u8);

// SAFETY: the memory is the value's own; it is used by the thread that has the value.
unsafe impl Send for Ram {}

// (With a larger alignment the allocator would write the zeros itself, all 24 MiB.)
const LAYOUT: Layout = match Layout::from_size_align((RAM_SIZE + RAM_SPARE) as usize, 16) {
    Ok(l) => l,
    Err(_) => panic!("16 is a power of two"),
};

impl Default for Ram {
    fn default() -> Self {
        // SAFETY: the size is not zero.
        let p = unsafe { alloc_zeroed(LAYOUT) };
        if p.is_null() {
            handle_alloc_error(LAYOUT);
        }
        Ram(p)
    }
}

impl Drop for Ram {
    fn drop(&mut self) {
        // SAFETY: allocated with this layout in `default`.
        unsafe { dealloc(self.0, LAYOUT) };
    }
}

impl Ram {
    pub fn pointer(&self) -> *mut u8 {
        self.0
    }

    /// Where `size` bytes from `at` are, if they are in the memory.
    fn place(&self, at: u32, size: usize) -> Option<*mut u8> {
        let end = at as usize + size;
        // SAFETY: not behind the allocation's end.
        (end <= RAM_SIZE as usize).then(|| unsafe { self.0.add(at as usize) })
    }

    /// Copy from memory; what is behind its end reads as zeros.
    pub fn read(&self, at: u32, out: &mut [u8]) {
        let there = (RAM_SIZE as usize)
            .saturating_sub(at as usize)
            .min(out.len());
        let (out, behind) = out.split_at_mut(there);
        behind.fill(0);
        if let Some(p) = self.place(at, there) {
            // SAFETY: `place` looked at the range; `out` is nobody else's.
            unsafe { p.copy_to_nonoverlapping(out.as_mut_ptr(), there) };
        }
    }

    /// 16 bytes, in one go: zeros if they begin behind the memory's end.
    #[inline]
    pub fn sixteen(&self, at: u32) -> [u8; 16] {
        const { assert!(RAM_SPARE >= 16) };
        if at >= RAM_SIZE {
            return [0; 16];
        }
        // SAFETY: they begin within the memory, behind which the allocation has spare room for them.
        unsafe { self.0.add(at as usize).cast::<[u8; 16]>().read_unaligned() }
    }

    /// Copy to memory, as far as it goes.
    pub fn write(&self, at: u32, data: &[u8]) {
        let there = (RAM_SIZE as usize)
            .saturating_sub(at as usize)
            .min(data.len());
        if let Some(p) = self.place(at, there) {
            // SAFETY: as in `read`.
            unsafe { p.copy_from_nonoverlapping(data.as_ptr(), there) };
        }
    }

    /// `size` bytes (up to 8) as a number, the first at its top.
    pub fn number(&self, at: u32, size: u32) -> u64 {
        let mut b = [0; 8];
        self.read(at, &mut b[8 - size as usize..]);
        u64::from_be_bytes(b)
    }

    pub fn set_number(&self, at: u32, size: u32, v: u64) {
        self.write(at, &v.to_be_bytes()[8 - size as usize..]);
    }

    pub fn word(&self, at: u32) -> u32 {
        self.number(at, 4) as u32
    }

    pub fn set_word(&self, at: u32, v: u32) {
        self.write(at, &v.to_be_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_the_end() {
        let r = Ram::default();
        r.set_word(0x100, 0x1234_5678);
        assert_eq!(r.number(0x101, 2), 0x3456);
        r.set_number(RAM_SIZE - 2, 4, 0xaabb_ccdd);
        assert_eq!(r.number(RAM_SIZE - 2, 4), 0xaabb_0000);
        assert_eq!(r.word(u32::MAX), 0);
        r.set_word(u32::MAX - 1, 1);
    }
}
