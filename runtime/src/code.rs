// SPDX-License-Identifier: MIT
//! Translated code in memory, and where each of its entries is.

use rc_abi::{physical, Lifted};

const WRONG: &str = "the translated code's table is wrong";

/// The functions by the guest's addresses. Empty: everything is interpreted.
#[derive(Default)]
pub struct Code {
    /// The address of the first entry, physical.
    base: u32,
    table: Vec<Option<Lifted>>,
    /// What the table points into, if it is ours.
    #[cfg(not(any(target_family = "wasm", target_os = "horizon")))]
    _memory: Option<memmap2::Mmap>,
}

impl Code {
    /// `entries`: the guest's addresses and where in `code` their functions begin.
    ///
    /// # Safety
    /// `code` must be what `rc-lift` made for this machine, and the entries its own.
    #[cfg(not(any(target_family = "wasm", target_os = "horizon")))]
    pub unsafe fn new(entries: &[(u32, u32)], code: &[u8]) -> Result<Code, String> {
        if entries.is_empty() {
            return Ok(Code::default());
        }
        if entries.iter().any(|e| e.1 as usize >= code.len()) {
            return Err(WRONG.into());
        }
        let failed = |e| format!("memory for the translated code: {e}");
        let mut memory = memmap2::MmapMut::map_anon(code.len()).map_err(failed)?;
        memory.copy_from_slice(code);
        // (On ARM64 this also makes the processor see it.)
        let memory = memory.make_exec().map_err(failed)?;
        // SAFETY: a function of this signature begins there (the caller's promise).
        let mut code = unsafe { Code::at_place(entries, memory.as_ptr() as usize)? };
        code._memory = Some(memory);
        Ok(code)
    }

    /// The same where the code is in place already: in the program itself, or in a browser, whose functions have numbers
    /// and no addresses. `place` is the code's address, or the number of its first function.
    ///
    /// # Safety
    /// What `rc-lift` made for this machine must be there for as long as this is used, and the entries be its own.
    pub unsafe fn at_place(entries: &[(u32, u32)], place: usize) -> Result<Code, String> {
        let addresses = || entries.iter().map(|e| physical(e.0));
        let (Some(base), Some(last)) = (addresses().min(), addresses().max()) else {
            return Ok(Code::default());
        };
        if entries.iter().any(|e| e.0 % 4 != 0) {
            return Err(WRONG.into());
        }
        let mut table = vec![None; ((last - base) / 4 + 1) as usize];
        for &(addr, offset) in entries {
            // SAFETY: the caller's promise.
            let f = unsafe { std::mem::transmute::<usize, Lifted>(place + offset as usize) };
            table[((physical(addr) - base) / 4) as usize] = Some(f);
        }
        Ok(Code {
            base,
            table,
            #[cfg(not(any(target_family = "wasm", target_os = "horizon")))]
            _memory: None,
        })
    }

    /// Take a function out: from now on there is none at this address.
    pub fn take(&mut self, pc: u32) -> Option<Lifted> {
        let i = physical(pc).wrapping_sub(self.base) / 4;
        self.table.get_mut(i as usize)?.take()
    }

    /// For the state: see `rc_abi::Cpu::functions`.
    pub(crate) fn table(&self) -> *const Option<Lifted> {
        self.table.as_ptr()
    }

    #[inline]
    pub fn at(&self, pc: u32) -> Option<Lifted> {
        let i = physical(pc).wrapping_sub(self.base) / 4;
        self.table.get(i as usize).copied().flatten()
    }
}
