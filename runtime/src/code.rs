// SPDX-License-Identifier: MIT
//! Translated code in memory, and where each of its entries is.

use rc_abi::{physical, Lifted};

/// The functions by the guest's addresses. Empty: everything is interpreted.
#[derive(Default)]
pub struct Code {
    /// The address of the first entry, physical.
    base: u32,
    table: Vec<Option<Lifted>>,
    /// What the table points into.
    _memory: Option<memmap2::Mmap>,
}

impl Code {
    /// `entries`: the guest's addresses and where in `code` their functions begin.
    ///
    /// # Safety
    /// `code` must be what `rc-lift` made for this machine, and the entries its own.
    pub unsafe fn new(entries: &[(u32, u32)], code: &[u8]) -> Result<Code, String> {
        let addresses = || entries.iter().map(|e| physical(e.0));
        let (Some(base), Some(last)) = (addresses().min(), addresses().max()) else {
            return Ok(Code::default());
        };
        if entries
            .iter()
            .any(|e| e.1 as usize >= code.len() || e.0 % 4 != 0)
        {
            return Err("the translated code's table is wrong".into());
        }
        let failed = |e| format!("memory for the translated code: {e}");
        let mut memory = memmap2::MmapMut::map_anon(code.len()).map_err(failed)?;
        memory.copy_from_slice(code);
        // (On ARM64 this also makes the processor see it.)
        let memory = memory.make_exec().map_err(failed)?;
        let mut table = vec![None; ((last - base) / 4 + 1) as usize];
        for &(addr, offset) in entries {
            let at = &memory[offset as usize] as *const u8;
            // SAFETY: a function of this signature begins there (the caller's promise).
            let f = unsafe { std::mem::transmute::<*const u8, Lifted>(at) };
            table[((physical(addr) - base) / 4) as usize] = Some(f);
        }
        Ok(Code {
            base,
            table,
            _memory: Some(memory),
        })
    }

    /// Take a function out: from now on there is none at this address.
    pub fn take(&mut self, pc: u32) -> Option<Lifted> {
        let i = physical(pc).wrapping_sub(self.base) / 4;
        self.table.get_mut(i as usize)?.take()
    }

    #[inline]
    pub fn at(&self, pc: u32) -> Option<Lifted> {
        let i = physical(pc).wrapping_sub(self.base) / 4;
        self.table.get(i as usize).copied().flatten()
    }
}
