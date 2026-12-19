// SPDX-License-Identifier: MIT
//! Runs Gekko instructions one by one.
//!
//! It is the reference the translated code is compared with, runs the code that is not translated (what
//! the SDK copies to the exception vectors), and the instructions too rare to be translated.
//!
//! Not kept as the console does it, until something needs it: the floating-point status beside the
//! value `mtfsf` wrote, the bits of a NaN, and the estimates' last bits (ours are exact).

mod float;
#[cfg(test)]
mod tests;

use rc_abi::{cr, msr, spr, Cpu};
use rc_ppc::{Ins, Moves, Op};

/// What the processor is connected to. Addresses are the program's.
pub trait Bus {
    /// `size` bytes (1, 2, 4 or 8), the first at the top.
    fn read(&mut self, addr: u32, size: u32) -> u64;
    fn write(&mut self, addr: u32, size: u32, value: u64);
    /// The time base now.
    fn time(&mut self, cpu: &Cpu) -> u64;
    fn set_time(&mut self, cpu: &Cpu, time: u64);
    /// The decrementer.
    fn decrementer(&mut self, cpu: &Cpu) -> u32;
    fn set_decrementer(&mut self, cpu: &mut Cpu, value: u32);
}

/// Why it cannot go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// No instruction of this processor, or none a game uses: at, what.
    Unknown(u32, u32),
    /// A trap instruction whose condition holds.
    Trap(u32),
}

impl std::fmt::Display for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Stop::Unknown(at, word) => write!(f, "unknown instruction {word:#010x} at {at:#010x}"),
            Stop::Trap(at) => write!(f, "trap at {at:#010x}"),
        }
    }
}

/// Run the instruction at `cpu.pc`.
pub fn step(cpu: &mut Cpu, bus: &mut dyn Bus) -> Result<(), Stop> {
    let word = bus.read(cpu.pc, 4) as u32;
    run(cpu, bus, word)
}

/// Run `word` as if it were at `cpu.pc`.
pub fn run(cpu: &mut Cpu, bus: &mut dyn Bus, word: u32) -> Result<(), Stop> {
    let i = Ins(word);
    let pc = cpu.pc;
    let next = pc.wrapping_add(4);
    let op = i.op();
    if cpu.msr & msr::FP == 0 && i.is_float() {
        // The system saves the registers only when somebody else wants them.
        cpu.exception(0x800, pc);
        return Ok(());
    }
    cpu.pc = next;
    if let Some(a) = op.access() {
        let offset = if a.indexed {
            cpu.gpr[i.b()]
        } else {
            i.simm() as u32
        };
        // (With the update, register 0 is a register.)
        let base = if i.a() == 0 && !a.update {
            0
        } else {
            cpu.gpr[i.a()]
        };
        let addr = base.wrapping_add(offset);
        if a.store {
            let v = stored(cpu, a.moves, i.d());
            bus.write(addr, a.moves.size(), v);
        } else {
            let v = bus.read(addr, a.moves.size());
            loaded(cpu, a.moves, i.d(), v);
        }
        if a.update {
            cpu.gpr[i.a()] = addr;
        }
        return Ok(());
    }
    if float::run(cpu, bus, i, op) {
        return Ok(());
    }
    let (d, a, b) = (i.d(), i.a(), i.b());
    let (ra, rb, rs) = (cpu.gpr[a], cpu.gpr[b], cpu.gpr[d]);
    // Register 0 as a base means no base.
    let base = if a == 0 { 0 } else { ra };
    let unknown = Err(Stop::Unknown(pc, word));
    // What each arm gives goes to `d` or `a`, and is compared with zero if the instruction says so.
    enum To {
        D(u32),
        A(u32),
        /// Always compared.
        Compared(usize, u32),
    }
    use Op::*;
    let arithmetic = matches!(
        op,
        Subfc
            | Addc
            | Subf
            | Neg
            | Subfe
            | Adde
            | Subfze
            | Addze
            | Subfme
            | Addme
            | Mullw
            | Add
            | Divwu
            | Divw
    );
    if arithmetic && i.oe() {
        return unknown;
    }
    let to = match op {
        Mulli => {
            cpu.gpr[d] = ra.wrapping_mul(i.simm() as u32);
            return Ok(());
        }
        Subfic => {
            cpu.gpr[d] = carry(cpu, !ra, i.simm() as u32, 1);
            return Ok(());
        }
        Addic => {
            cpu.gpr[d] = carry(cpu, ra, i.simm() as u32, 0);
            return Ok(());
        }
        AddicRc => To::Compared(d, carry(cpu, ra, i.simm() as u32, 0)),
        Addi => {
            cpu.gpr[d] = base.wrapping_add(i.simm() as u32);
            return Ok(());
        }
        Addis => {
            cpu.gpr[d] = base.wrapping_add(i.uimm() << 16);
            return Ok(());
        }
        Ori => {
            cpu.gpr[a] = rs | i.uimm();
            return Ok(());
        }
        Oris => {
            cpu.gpr[a] = rs | i.uimm() << 16;
            return Ok(());
        }
        Xori => {
            cpu.gpr[a] = rs ^ i.uimm();
            return Ok(());
        }
        Xoris => {
            cpu.gpr[a] = rs ^ i.uimm() << 16;
            return Ok(());
        }
        Andi => To::Compared(a, rs & i.uimm()),
        Andis => To::Compared(a, rs & i.uimm() << 16),
        Cmpi => {
            cpu.cr[i.crfd()] = compare(cpu, (ra as i32).cmp(&i.simm()));
            return Ok(());
        }
        Cmpli => {
            cpu.cr[i.crfd()] = compare(cpu, ra.cmp(&i.uimm()));
            return Ok(());
        }
        Cmp => {
            cpu.cr[i.crfd()] = compare(cpu, (ra as i32).cmp(&(rb as i32)));
            return Ok(());
        }
        Cmpl => {
            cpu.cr[i.crfd()] = compare(cpu, ra.cmp(&rb));
            return Ok(());
        }
        Rlwimi => To::A(rs.rotate_left(i.sh() as u32) & i.mask() | ra & !i.mask()),
        Rlwinm => To::A(rs.rotate_left(i.sh() as u32) & i.mask()),
        Rlwnm => To::A(rs.rotate_left(rb & 31) & i.mask()),
        Subfc => To::D(carry(cpu, !ra, rb, 1)),
        Addc => To::D(carry(cpu, ra, rb, 0)),
        Subfe => To::D(carry(cpu, !ra, rb, cpu.ca)),
        Adde => To::D(carry(cpu, ra, rb, cpu.ca)),
        Subfze => To::D(carry(cpu, !ra, 0, cpu.ca)),
        Addze => To::D(carry(cpu, ra, 0, cpu.ca)),
        Subfme => To::D(carry(cpu, !ra, u32::MAX, cpu.ca)),
        Addme => To::D(carry(cpu, ra, u32::MAX, cpu.ca)),
        Subf => To::D(rb.wrapping_sub(ra)),
        Neg => To::D(ra.wrapping_neg()),
        Add => To::D(ra.wrapping_add(rb)),
        Mullw => To::D(ra.wrapping_mul(rb)),
        Mulhw => To::D((i64::from(ra as i32) * i64::from(rb as i32) >> 32) as u32),
        Mulhwu => To::D((u64::from(ra) * u64::from(rb) >> 32) as u32),
        Divw => To::D(divide(ra as i32, rb as i32) as u32),
        Divwu => To::D(ra.checked_div(rb).unwrap_or(0)),
        And => To::A(rs & rb),
        Andc => To::A(rs & !rb),
        Or => To::A(rs | rb),
        Orc => To::A(rs | !rb),
        Xor => To::A(rs ^ rb),
        Nor => To::A(!(rs | rb)),
        Nand => To::A(!(rs & rb)),
        Eqv => To::A(!(rs ^ rb)),
        Slw => To::A(rs.checked_shl(rb & 63).unwrap_or(0)),
        Srw => To::A(rs.checked_shr(rb & 63).unwrap_or(0)),
        Sraw => To::A(shift_signed(cpu, rs, rb & 63)),
        Srawi => To::A(shift_signed(cpu, rs, i.sh() as u32)),
        Cntlzw => To::A(rs.leading_zeros()),
        Extsh => To::A(rs as i16 as u32),
        Extsb => To::A(rs as i8 as u32),
        B => {
            if i.lk() {
                cpu.lr = next;
            }
            cpu.pc = i.target(pc);
            return Ok(());
        }
        Bc | Bclr | Bcctr => {
            let to = match op {
                Bc => i.conditional_target(pc),
                Bclr => cpu.lr & !3,
                _ => cpu.ctr & !3,
            };
            let taken = condition(cpu, i);
            if i.lk() {
                cpu.lr = next;
            }
            if taken {
                cpu.pc = to;
            }
            return Ok(());
        }
        Crand | Crandc | Creqv | Crnand | Crnor | Cror | Crorc | Crxor => {
            let (x, y) = (bit(cpu, a), bit(cpu, b));
            let v = match op {
                Crand => x & y,
                Crandc => x & !y,
                Creqv => !(x ^ y),
                Crnand => !(x & y),
                Crnor => !(x | y),
                Cror => x | y,
                Crorc => x | !y,
                _ => x ^ y,
            };
            let place = 8 >> (d & 3);
            let field = &mut cpu.cr[d >> 2];
            *field = if v { *field | place } else { *field & !place };
            return Ok(());
        }
        Mcrf => {
            cpu.cr[i.crfd()] = cpu.cr[i.crfs()];
            return Ok(());
        }
        Mcrxr => {
            cpu.cr[i.crfd()] = cpu.so << 3 | cpu.ov << 2 | cpu.ca << 1;
            (cpu.so, cpu.ov, cpu.ca) = (0, 0, 0);
            return Ok(());
        }
        Mfcr => {
            cpu.gpr[d] = cpu.cr_word();
            return Ok(());
        }
        Mtcrf => {
            for f in 0..8 {
                if i.crm() & 0x80 >> f != 0 {
                    cpu.cr[f] = (rs >> (28 - 4 * f) & 15) as u8;
                }
            }
            return Ok(());
        }
        Mfmsr => {
            cpu.gpr[d] = cpu.msr;
            return Ok(());
        }
        Mtmsr => {
            cpu.msr = rs;
            return Ok(());
        }
        Mfsr => {
            cpu.gpr[d] = cpu.segments[i.sr()];
            return Ok(());
        }
        Mtsr => {
            cpu.segments[i.sr()] = rs;
            return Ok(());
        }
        Mfsrin => {
            cpu.gpr[d] = cpu.segments[(rb >> 28) as usize];
            return Ok(());
        }
        Mtsrin => {
            cpu.segments[(rb >> 28) as usize] = rs;
            return Ok(());
        }
        Mfspr => {
            cpu.gpr[d] = match i.spr() {
                spr::XER => cpu.xer(),
                spr::LR => cpu.lr,
                spr::CTR => cpu.ctr,
                spr::DEC => bus.decrementer(cpu),
                n => cpu.spr[n],
            };
            return Ok(());
        }
        Mtspr => {
            write_special(cpu, bus, i.spr(), rs);
            return Ok(());
        }
        Mftb => {
            let now = bus.time(cpu);
            cpu.gpr[d] = if i.spr() == spr::TBU {
                (now >> 32) as u32
            } else {
                now as u32
            };
            return Ok(());
        }
        Rfi => {
            cpu.msr = cpu.msr & !msr::KEPT & !0x4_0000 | cpu.spr[spr::SRR1] & msr::KEPT;
            cpu.pc = cpu.spr[spr::SRR0] & !3;
            return Ok(());
        }
        Sc => {
            cpu.exception(0xc00, next);
            return Ok(());
        }
        Tw | Twi => {
            let y = if op == Tw { rb } else { i.simm() as u32 };
            let (sx, sy) = (ra as i32, y as i32);
            let holds = [sx < sy, sx > sy, ra == y, ra < y, ra > y];
            let trap = (0..5).any(|n| i.bo() & 16 >> n != 0 && holds[n]);
            return if trap { Err(Stop::Trap(pc)) } else { Ok(()) };
        }
        Dcbz | DcbzL => {
            let line = base.wrapping_add(rb) & !31;
            for n in 0..4 {
                bus.write(line + n * 8, 8, 0);
            }
            return Ok(());
        }
        // There are no caches here.
        Dcbst | Dcbf | Dcbtst | Dcbt | Dcbi | Icbi | Isync | Sync | Eieio | Tlbie | Tlbsync => {
            return Ok(())
        }
        Lmw => {
            let mut addr = base.wrapping_add(i.simm() as u32);
            for r in d..32 {
                cpu.gpr[r] = bus.read(addr, 4) as u32;
                addr = addr.wrapping_add(4);
            }
            return Ok(());
        }
        Stmw => {
            let mut addr = base.wrapping_add(i.simm() as u32);
            for r in d..32 {
                bus.write(addr, 4, cpu.gpr[r].into());
                addr = addr.wrapping_add(4);
            }
            return Ok(());
        }
        Lwarx => {
            let addr = base.wrapping_add(rb);
            cpu.gpr[d] = bus.read(addr, 4) as u32;
            cpu.reserved = addr | 1;
            return Ok(());
        }
        Stwcx => {
            let addr = base.wrapping_add(rb);
            let kept = cpu.reserved == addr | 1;
            if kept {
                bus.write(addr, 4, rs.into());
            }
            cpu.reserved = 0;
            cpu.cr[0] = if kept { cr::EQ } else { 0 } | cpu.so;
            return Ok(());
        }
        _ => return unknown,
    };
    let (r, v, compared) = match to {
        To::D(v) => (d, v, i.rc()),
        To::A(v) => (a, v, i.rc()),
        To::Compared(r, v) => (r, v, true),
    };
    cpu.gpr[r] = v;
    if compared {
        cpu.cr[0] = compare(cpu, (v as i32).cmp(&0));
    }
    Ok(())
}

fn compare(cpu: &Cpu, o: std::cmp::Ordering) -> u8 {
    let f = match o {
        std::cmp::Ordering::Less => cr::LT,
        std::cmp::Ordering::Greater => cr::GT,
        std::cmp::Ordering::Equal => cr::EQ,
    };
    f | cpu.so
}

/// The sum, its carry kept.
fn carry(cpu: &mut Cpu, x: u32, y: u32, more: u8) -> u32 {
    let sum = u64::from(x) + u64::from(y) + u64::from(more);
    cpu.ca = (sum >> 32) as u8;
    sum as u32
}

/// `sraw`: the carry says that ones were lost from a negative number.
fn shift_signed(cpu: &mut Cpu, v: u32, by: u32) -> u32 {
    let shifted = (i64::from(v as i32) >> by.min(32)) as u32;
    let lost = u64::from(v) & ((1u64 << by.min(32)) - 1);
    cpu.ca = u8::from((v as i32) < 0 && lost != 0);
    shifted
}

/// `divw`. The manual leaves open what comes of a division by zero, or of one whose result is too
/// large; the processor gives the dividend's sign everywhere.
pub fn divide(x: i32, y: i32) -> i32 {
    x.checked_div(y).unwrap_or(x >> 31)
}

/// Bit `n` of the condition register, counted from the top.
fn bit(cpu: &Cpu, n: usize) -> bool {
    cpu.cr[n >> 2] & 8 >> (n & 3) != 0
}

/// Whether a conditional branch is taken; it counts CTR down if it says so.
fn condition(cpu: &mut Cpu, i: Ins) -> bool {
    let bo = i.bo();
    let counted = bo & 4 != 0 || {
        cpu.ctr = cpu.ctr.wrapping_sub(1);
        (cpu.ctr == 0) == (bo & 2 != 0)
    };
    counted && (bo & 16 != 0 || bit(cpu, i.bi()) == (bo & 8 != 0))
}

fn write_special(cpu: &mut Cpu, bus: &mut dyn Bus, n: usize, v: u32) {
    match n {
        spr::XER => cpu.set_xer(v),
        spr::LR => cpu.lr = v,
        spr::CTR => cpu.ctr = v,
        spr::DEC => bus.set_decrementer(cpu, v),
        spr::PVR => {}
        spr::TBL_WRITE => {
            let now = bus.time(cpu);
            bus.set_time(cpu, now & !0xffff_ffff | u64::from(v));
        }
        spr::TBU_WRITE => {
            let now = bus.time(cpu);
            bus.set_time(cpu, now & 0xffff_ffff | u64::from(v) << 32);
        }
        // The locked cache's DMA: done at once.
        spr::DMAL if v & 2 != 0 => {
            cpu.spr[n] = v & !2;
            let upper = cpu.spr[spr::DMAU];
            let (memory, cache) = (upper & !31, v & !31);
            let lines = match (upper & 31) << 2 | v >> 2 & 3 {
                0 => 128,
                n => n,
            };
            let (from, to) = if v & 16 != 0 {
                (memory, cache)
            } else {
                (cache, memory)
            };
            for at in (0..lines * 32).step_by(8) {
                let v = bus.read(from.wrapping_add(at), 8);
                bus.write(to.wrapping_add(at), 8, v);
            }
        }
        // The caches' orders are done when they are given.
        spr::L2CR => cpu.spr[n] = v & !0x0020_0001,
        spr::HID0 => cpu.spr[n] = v & !0x0c00,
        n => cpu.spr[n] = v,
    }
}

fn stored(cpu: &Cpu, moves: Moves, r: usize) -> u64 {
    match moves {
        Moves::Word => cpu.gpr[r].into(),
        Moves::Half | Moves::Signed => (cpu.gpr[r] & 0xffff).into(),
        Moves::Byte => (cpu.gpr[r] & 0xff).into(),
        Moves::WordReversed => cpu.gpr[r].swap_bytes().into(),
        Moves::HalfReversed => (cpu.gpr[r] as u16).swap_bytes().into(),
        Moves::Single => (cpu.f(r, 0) as f32).to_bits().into(),
        Moves::Double => cpu.fpr[r][0],
        Moves::LowWord => cpu.fpr[r][0] & 0xffff_ffff,
    }
}

fn loaded(cpu: &mut Cpu, moves: Moves, r: usize, v: u64) {
    match moves {
        Moves::Word | Moves::Half | Moves::Byte | Moves::LowWord => cpu.gpr[r] = v as u32,
        Moves::Signed => cpu.gpr[r] = v as i16 as u32,
        Moves::WordReversed => cpu.gpr[r] = (v as u32).swap_bytes(),
        Moves::HalfReversed => cpu.gpr[r] = (v as u16).swap_bytes().into(),
        Moves::Single => cpu.fpr[r] = [f64::from(f32::from_bits(v as u32)).to_bits(); 2],
        Moves::Double => cpu.fpr[r][0] = v,
    }
}
