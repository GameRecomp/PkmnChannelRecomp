// SPDX-License-Identifier: MIT
//! Floating point and paired singles.

use crate::Bus;
use rc_abi::{cr, spr, Cpu};
use rc_ppc::{Ins, Op};

/// The sign is changed after the rounding. The compiler must not see both at once: for ARM it makes one instruction
/// of them that changes the signs before, and then nothing left over is 0 instead of -0.
fn negated(v: f64) -> f64 {
    -std::hint::black_box(v)
}

/// Run `i` if it is one of these.
pub fn run(cpu: &mut Cpu, bus: &mut dyn Bus, i: Ins, op: Op) -> bool {
    use Op::*;
    let (d, a, b, c) = (i.d(), i.a(), i.b(), i.c());
    let (a0, b0, c0) = (cpu.f(a, 0), cpu.f(b, 0), cpu.f(c, 0));
    let (a1, b1, c1) = (cpu.f(a, 1), cpu.f(b, 1), cpu.f(c, 1));
    // A single result is in both halves, a double one only in the first.
    let single = |v: f64| [round(v), round(v)];
    let both = |x: f64, y: f64| [round(x), round(y)];
    let pair = match op {
        Fadds => single(a0 + b0),
        Fsubs => single(a0 - b0),
        Fmuls => single(a0 * c0),
        Fdivs => single(a0 / b0),
        Fres => single(1.0 / b0),
        // (The product of two singles is exact as a double: one rounding too many is none.)
        Fmadds => single(a0 * c0 + b0),
        Fmsubs => single(a0 * c0 - b0),
        Fnmadds => single(-(a0 * c0 + b0)),
        Fnmsubs => single(-(a0 * c0 - b0)),
        Frsp => single(b0),
        Fadd => [a0 + b0, a1_of(cpu, d)],
        Fsub => [a0 - b0, a1_of(cpu, d)],
        Fmul => [a0 * c0, a1_of(cpu, d)],
        Fdiv => [a0 / b0, a1_of(cpu, d)],
        Fmadd => [a0.mul_add(c0, b0), a1_of(cpu, d)],
        Fmsub => [a0.mul_add(c0, -b0), a1_of(cpu, d)],
        Fnmadd => [negated(a0.mul_add(c0, b0)), a1_of(cpu, d)],
        Fnmsub => [negated(a0.mul_add(c0, -b0)), a1_of(cpu, d)],
        Frsqrte => [1.0 / b0.sqrt(), a1_of(cpu, d)],
        PsAdd => both(a0 + b0, a1 + b1),
        PsSub => both(a0 - b0, a1 - b1),
        PsMul => both(a0 * c0, a1 * c1),
        PsDiv => both(a0 / b0, a1 / b1),
        PsRes => both(1.0 / b0, 1.0 / b1),
        PsRsqrte => both(1.0 / b0.sqrt(), 1.0 / b1.sqrt()),
        PsMadd => both(a0 * c0 + b0, a1 * c1 + b1),
        PsMsub => both(a0 * c0 - b0, a1 * c1 - b1),
        PsNmadd => both(-(a0 * c0 + b0), -(a1 * c1 + b1)),
        PsNmsub => both(-(a0 * c0 - b0), -(a1 * c1 - b1)),
        PsMuls0 => both(a0 * c0, a1 * c0),
        PsMuls1 => both(a0 * c1, a1 * c1),
        PsMadds0 => both(a0 * c0 + b0, a1 * c0 + b1),
        PsMadds1 => both(a0 * c1 + b0, a1 * c1 + b1),
        PsSum0 => both(a0 + b1, c1),
        PsSum1 => both(c0, a0 + b1),
        _ => return moved(cpu, bus, i, op),
    };
    cpu.fpr[d] = pair.map(f64::to_bits);
    if i.rc() {
        cpu.cr[1] = (cpu.fpscr >> 28) as u8;
    }
    true
}

fn a1_of(cpu: &Cpu, d: usize) -> f64 {
    cpu.f(d, 1)
}

fn round(v: f64) -> f64 {
    f64::from(v as f32)
}

const SIGN: u64 = 1 << 63;

/// What only moves bits, compares, converts or goes to memory.
fn moved(cpu: &mut Cpu, bus: &mut dyn Bus, i: Ins, op: Op) -> bool {
    use Op::*;
    let (d, a, b, c) = (i.d(), i.a(), i.b(), i.c());
    let (fa, fb, fc) = (cpu.fpr[a], cpu.fpr[b], cpu.fpr[c]);
    let choose = |h: usize| {
        if f64::from_bits(fa[h]) >= 0.0 {
            fc[h]
        } else {
            fb[h]
        }
    };
    match op {
        Fmr => cpu.fpr[d][0] = fb[0],
        Fneg => cpu.fpr[d][0] = fb[0] ^ SIGN,
        Fabs => cpu.fpr[d][0] = fb[0] & !SIGN,
        Fnabs => cpu.fpr[d][0] = fb[0] | SIGN,
        Fsel => cpu.fpr[d][0] = choose(0),
        PsMr => cpu.fpr[d] = fb,
        PsNeg => cpu.fpr[d] = fb.map(|v| v ^ SIGN),
        PsAbs => cpu.fpr[d] = fb.map(|v| v & !SIGN),
        PsNabs => cpu.fpr[d] = fb.map(|v| v | SIGN),
        PsSel => cpu.fpr[d] = [choose(0), choose(1)],
        PsMerge00 => cpu.fpr[d] = [fa[0], fb[0]],
        PsMerge01 => cpu.fpr[d] = [fa[0], fb[1]],
        PsMerge10 => cpu.fpr[d] = [fa[1], fb[0]],
        PsMerge11 => cpu.fpr[d] = [fa[1], fb[1]],
        Fctiw => cpu.fpr[d][0] = integer(f64::from_bits(fb[0]).round_ties_even()),
        Fctiwz => cpu.fpr[d][0] = integer(f64::from_bits(fb[0])),
        Fcmpu | Fcmpo | PsCmpu0 | PsCmpo0 => {
            cpu.cr[i.crfd()] = compare(cpu.f(a, 0), cpu.f(b, 0));
            return true;
        }
        PsCmpu1 | PsCmpo1 => {
            cpu.cr[i.crfd()] = compare(cpu.f(a, 1), cpu.f(b, 1));
            return true;
        }
        Mffs => cpu.fpr[d][0] = INTEGER | u64::from(cpu.fpscr),
        Mtfsf => {
            let mask = (0..8).filter(|n| i.fm() >> n & 1 != 0);
            let mask = mask.fold(0u32, |m, n| m | 15 << (4 * n));
            cpu.fpscr = cpu.fpscr & !mask | fb[0] as u32 & mask;
        }
        Mtfsfi => {
            let at = 28 - 4 * i.crfd();
            cpu.fpscr = cpu.fpscr & !(15 << at) | (i.imm() as u32) << at;
        }
        Mtfsb0 => cpu.fpscr &= !(1 << (31 - d)),
        Mtfsb1 => cpu.fpscr |= 1 << (31 - d),
        Mcrfs => {
            cpu.cr[i.crfd()] = (cpu.fpscr >> (28 - 4 * i.crfs()) & 15) as u8;
            return true;
        }
        PsqL | PsqLu | PsqSt | PsqStu => {
            let (one, gqr, offset) = i.quantised();
            let update = matches!(op, PsqLu | PsqStu);
            let store = matches!(op, PsqSt | PsqStu);
            return quantised(cpu, bus, i, (store, update), one, gqr, offset as u32);
        }
        PsqLx | PsqLux | PsqStx | PsqStux => {
            let (one, gqr) = i.quantised_indexed();
            let update = matches!(op, PsqLux | PsqStux);
            let store = matches!(op, PsqStx | PsqStux);
            return quantised(cpu, bus, i, (store, update), one, gqr, cpu.gpr[b]);
        }
        _ => return false,
    }
    if i.rc() {
        cpu.cr[1] = (cpu.fpscr >> 28) as u8;
    }
    true
}

/// What the upper half of a register holds after a conversion to an integer.
const INTEGER: u64 = 0xfff8_0000_0000_0000;

/// A number as `fctiwz` leaves it: too large ones become the largest, no number the smallest.
fn integer(v: f64) -> u64 {
    let n = if v.is_nan() { i32::MIN } else { v as i32 };
    INTEGER | u64::from(n as u32)
}

fn compare(x: f64, y: f64) -> u8 {
    match x.partial_cmp(&y) {
        Some(std::cmp::Ordering::Less) => cr::LT,
        Some(std::cmp::Ordering::Greater) => cr::GT,
        Some(std::cmp::Ordering::Equal) => cr::EQ,
        None => cr::SO,
    }
}

/// The kinds of numbers in memory, by a GQR's bits: how many bytes one has; none is a single.
fn kind(bits: u32) -> (u32, fn(u64) -> f64, f64, f64) {
    match bits & 7 {
        4 => (1, |v| f64::from(v as u8), 0.0, 255.0),
        5 => (2, |v| f64::from(v as u16), 0.0, 65535.0),
        6 => (1, |v| f64::from(v as i8), -128.0, 127.0),
        7 => (2, |v| f64::from(v as i16), -32768.0, 32767.0),
        _ => (4, |v| f64::from(f32::from_bits(v as u32)), 0.0, 0.0),
    }
}

/// Two to the power of a GQR's scale, which is a signed number of six bits.
fn scale(bits: u32) -> f64 {
    f64::powi(2.0, (bits << 26) as i32 >> 26)
}

fn quantised(
    cpu: &mut Cpu,
    bus: &mut dyn Bus,
    i: Ins,
    (store, update): (bool, bool),
    one: bool,
    gqr: usize,
    offset: u32,
) -> bool {
    let base = if i.a() == 0 && !update {
        0
    } else {
        cpu.gpr[i.a()]
    };
    let addr = base.wrapping_add(offset);
    let gqr = cpu.spr[spr::GQR0 + gqr];
    let halves = if one { 1 } else { 2 };
    if store {
        let (size, _, least, most) = kind(gqr);
        for h in 0..halves {
            let v = cpu.f(i.d(), h);
            let v = if size == 4 {
                (v as f32).to_bits().into()
            } else {
                // (No number becomes 0: `as` does that.)
                (v * scale(gqr >> 8)).clamp(least, most) as i64 as u64 & ((1 << (size * 8)) - 1)
            };
            bus.write(addr.wrapping_add(h as u32 * size), size, v);
        }
    } else {
        let (size, number, _, _) = kind(gqr >> 16);
        let mut pair = [1.0f64; 2];
        for (h, v) in pair.iter_mut().enumerate().take(halves) {
            let raw = bus.read(addr.wrapping_add(h as u32 * size), size);
            *v = number(raw);
            if size != 4 {
                *v = round(*v / scale(gqr >> 24));
            }
        }
        cpu.fpr[i.d()] = pair.map(f64::to_bits);
    }
    if update {
        cpu.gpr[i.a()] = addr;
    }
    true
}
