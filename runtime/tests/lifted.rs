// SPDX-License-Identifier: MIT
//! Translated code compared with the interpreter: programs made at random, every kind of instruction the lifter
//! knows, the same start, the same end.

use rc_abi::Cpu;
use rc_disc::{Dol, Section};
use rc_interp::Stop;
use rc_lift::{Compiler, Scratch, Target};
use rc_ppc::{Ins, Op};
use rc_runtime::{Code, Devices, Fault, Machine, Ram};

/// Registers that answer with their address, and keep what is written.
#[derive(Default)]
struct Log(Vec<(u32, u32, u64)>);

impl Devices for Log {
    fn read(&mut self, _: &Ram, at: u32, size: u32, _: u64) -> u64 {
        let v = u64::from(at).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        v >> (64 - 8 * size)
    }
    fn write(&mut self, _: &Ram, at: u32, size: u32, value: u64, _: u64) -> bool {
        self.0.push((at, size, value));
        false
    }
    fn pipe(&mut self, _: &Ram, block: &[u8; rc_runtime::BLOCK]) -> bool {
        let words = block.as_chunks::<8>().0.iter();
        self.0
            .extend(words.map(|w| (0x8000, 8, u64::from_be_bytes(*w))));
        false
    }
    fn advance(&mut self, _: &Ram, _: u64) {}
    fn due(&self) -> u64 {
        u64::MAX
    }
    fn interrupt(&self) -> bool {
        false
    }
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as u32
    }
    fn below(&mut self, n: u32) -> u32 {
        self.next() % n
    }
    fn number(&mut self) -> u32 {
        match self.below(8) {
            0 => self.below(40),
            // (So that two are often the same.)
            4 | 5 => self.below(3).wrapping_sub(1),
            1 => self.below(40).wrapping_neg(),
            2 => 0x8000_0000,
            3 => 0x7fff_ffff,
            _ => self.next(),
        }
    }
    fn float(&mut self) -> f64 {
        match self.below(12) {
            0 => 0.0,
            1 => -0.0,
            2 => f64::INFINITY,
            3 => f64::NAN,
            4 => f64::from_bits(u64::from(self.next()) << 32 | u64::from(self.next())),
            5 => 1e10 * f64::from(self.next() as i32),
            6 => f64::from(f32::from_bits(self.next() & 0x007f_ffff)),
            7..9 => f64::from(self.next() as i32) / 7.0,
            _ => f64::from(self.next() as i32 as f32 / 1024.0),
        }
    }
}

const CODE: u32 = 0x8000_3000;
/// Where a program returns to: a trap.
const END: u32 = 0x8000_2000;
const TRAP: u32 = 0x7fe0_0008;

/// What the test makes of an operation: none for those that go elsewhere or are nothing to compare.
fn usable(op: Op) -> bool {
    use Op::*;
    !matches!(
        op,
        Illegal
            | Twi
            | Tw
            | Sc
            | Rfi
            | Bc
            | B
            | Bclr
            | Bcctr
            | Mtmsr
            | Mfspr
            | Mtspr
            | Mftb
            | Mffs
            | Mtfsf
            | Mtfsfi
            | Mtfsb0
            | Mtfsb1
            | Mcrfs
            | DcbzL
            | Lwarx
            | Stwcx
    )
}

/// An instruction at random, with what it needs before it.
fn instruction(r: &mut Random, out: &mut Vec<u32>) {
    loop {
        let primary = [4, 4, 10, 19, 31, 31, 31, 59, 63, r.below(64)][r.below(10) as usize];
        let mut w = primary << 26 | r.next() & 0x03ff_ffff;
        if matches!(primary, 31 | 59 | 63) && r.below(4) != 0 {
            w &= !1;
        }
        let mut i = Ins(w);
        let op = i.op();
        if !usable(op) {
            continue;
        }
        // (No overflow forms: they are not translated.)
        if primary == 31 && op.access().is_none() && i.oe() && Ins(w & !0x400).op() == op {
            w &= !0x400;
        }
        let indexed = op.access().is_some_and(|a| a.indexed)
            || matches!(
                op,
                Op::Dcbz | Op::PsqLx | Op::PsqLux | Op::PsqStx | Op::PsqStux
            );
        let memory = op.access().is_some()
            || indexed
            || matches!(
                op,
                Op::Lmw | Op::Stmw | Op::PsqL | Op::PsqLu | Op::PsqSt | Op::PsqStu
            );
        if memory {
            // A base in memory or at the registers, known to the lifter or not.
            let (a, b) = (3 + r.below(6), 9 + r.below(6));
            w = w & !(31 << 16) | a << 16;
            let number = r.below(0x4_0000) & !7;
            match r.below(4) {
                0 => out.extend([
                    0x3c00_8010 | a << 21,
                    0x6000_0000 | a << 21 | a << 16 | number & 0xffff,
                ]),
                1 if !matches!(op, Op::Lmw | Op::Stmw) => {
                    // lis a, 0xcc00 + 0x8000 in the middle of what a displacement reaches
                    out.extend([0x3c00_cc01 | a << 21, 0x3800_8000 | a << 21 | a << 16]);
                    if !indexed {
                        w = w & !0x8000
                            | if matches!(primary, 56 | 57 | 60 | 61) {
                                0
                            } else {
                                r.next() & 0x8000
                            };
                    }
                }
                // rlwinm a, a, 0, 12, 28; oris a, a, 0x8010
                _ => out.extend([
                    0x5400_0338 | a << 21 | a << 16,
                    0x6400_8010 | a << 21 | a << 16,
                ]),
            }
            if indexed {
                w = w & !(31 << 11) | b << 11;
                out.push(0x5400_0538 | b << 21 | b << 16); // rlwinm b, b, 0, 20, 28
            }
            if matches!(op, Op::Lmw) && i.d() as u32 <= a {
                continue;
            }
        }
        i = Ins(w);
        debug_assert!(usable(i.op()));
        out.push(w);
        return;
    }
}

fn program(r: &mut Random) -> Vec<u32> {
    let mut out = Vec::new();
    for _ in 0..12 {
        match r.below(8) {
            // Over the next instruction, or not.
            0 => {
                let bo = [4, 12, 20, 16, 18, 0, 2, 8, 10][r.below(9) as usize];
                out.push(0x4000_0008 | bo << 21 | r.below(32) << 16);
                out.push(0x3800_0000 | r.below(32) << 21 | r.next() & 0xffff);
            }
            // LR and CTR to registers and back.
            1 => {
                let reg = r.below(29) + 3;
                out.push([0x7c09_02a6, 0x7c09_03a6, 0x7c08_02a6][r.below(3) as usize] | reg << 21);
            }
            _ => instruction(r, &mut out),
        }
    }
    out.push(0x7c48_03a6); // mtlr r2, which nothing here writes... see `start`
    out.push(0x4e80_0020);
    out
}

fn start(cpu: &mut Cpu, r: &mut Random) {
    for g in &mut cpu.gpr {
        *g = r.number();
    }
    for f in 0..32 {
        let (x, y) = (r.float(), r.float());
        if r.below(3) == 0 {
            cpu.set_f(f, 0, x);
            cpu.set_f(f, 1, y);
        } else {
            cpu.set_f(f, 0, f64::from(x as f32));
            cpu.set_f(f, 1, f64::from(y as f32));
        }
    }
    cpu.set_cr_word(r.next());
    cpu.ctr = r.below(4);
    cpu.ca = r.below(2) as u8;
    cpu.so = r.below(2) as u8;
    for g in 1..8 {
        // Numbers of every kind; the first GQR is for singles, as everywhere.
        cpu.spr[rc_abi::spr::GQR0 + g] = r.next() & 0x3f07_3f07;
    }
    rc_runtime::started(cpu);
    cpu.pc = CODE;
}

struct After {
    fault: Fault,
    gpr: [u32; 32],
    fpr: Vec<f64>,
    rest: (u32, u32, u32, u8, u8),
    written: Vec<(u32, u32, u64)>,
    memory: Vec<u8>,
}

fn run(code: Code, words: &[u32], seed: u64) -> After {
    let mut m = Machine::new(Log::default(), code);
    let mut r = Random(seed);
    start(m.cpu(), &mut r);
    for (i, &w) in words.iter().enumerate() {
        m.ram().set_word(rc_abi::physical(CODE) + 4 * i as u32, w);
    }
    m.ram().set_word(rc_abi::physical(END), TRAP);
    let noise: Vec<u8> = (0..0x6_0000).map(|_| r.next() as u8).collect();
    m.ram().write(0x0f_0000, &noise);
    let fault = m.run(100_000).expect_err("the program ends in a trap");
    let mut memory = vec![0; 0x6_0000];
    m.ram().read(0x0f_0000, &mut memory);
    let written = std::mem::take(&mut m.devices().0);
    let cpu = m.cpu();
    After {
        fault,
        gpr: cpu.gpr,
        fpr: (0..64).map(|i| cpu.f(i / 2, i % 2)).collect(),
        rest: (cpu.cr_word(), cpu.ctr, cpu.lr, cpu.ca, cpu.so),
        written,
        memory,
    }
}

fn lift(compiler: &Compiler, words: &[u32]) -> Code {
    let dol = Dol {
        sections: vec![Section {
            code: true,
            addr: CODE,
            data: words.iter().flat_map(|w| w.to_be_bytes()).collect(),
        }],
        bss: (0, 0),
        entry: CODE,
    };
    let (mut entries, mut code) = (Vec::new(), Vec::new());
    for f in rc_discover::functions(&dol) {
        code.resize(code.len().next_multiple_of(16), 0xcc);
        entries.extend(f.entries.iter().map(|&e| (e, code.len() as u32)));
        let word = |pc| dol.instruction(pc).unwrap();
        code.extend(
            compiler
                .compile(&mut Scratch::default(), &f, &word)
                .unwrap(),
        );
    }
    // SAFETY: just made, for this machine.
    unsafe { Code::new(&entries, &code).unwrap() }
}

fn same(x: f64, y: f64) -> bool {
    x.to_bits() == y.to_bits() || x.is_nan() && y.is_nan()
}

#[test]
fn programs_end_as_interpreted() {
    let Some(target) = Target::host() else { return };
    let compiler = Compiler::new(target, true).unwrap();
    let mut r = Random(0x1234_5678_9abc_def1);
    let mut compared = 0;
    let mut seen = std::collections::BTreeSet::new();
    let count = std::env::var("RC_PROGRAMS").map_or(300, |n| n.parse().expect("a number"));
    for n in 0..count {
        let mut words = program(&mut r);
        // Back to the trap: r2 gets its address at the end.
        let at = words.len() - 2;
        words.splice(at..at, [0x3c40_8000, 0x6042_2000]);
        let seed = u64::from(r.next()) << 1 | 1;
        let want = run(Code::default(), &words, seed);
        let got = run(lift(&compiler, &words), &words, seed);
        let ended = Fault::Stop(Stop::Trap(END));
        if want.fault != ended {
            assert!(
                matches!(want.fault, Fault::Nowhere { .. }),
                "{n}: {}",
                want.fault
            );
            assert!(got.fault != ended, "{n}: {}", want.fault);
            continue;
        }
        compared += 1;
        seen.extend(words.iter().map(|&w| format!("{:?}", Ins(w).op())));
        let listing = || {
            let line = |w: &u32| format!("{w:08x} {:?}", Ins(*w).op());
            words.iter().map(line).collect::<Vec<_>>().join("\n")
        };
        assert_eq!(got.fault, ended, "program {n}:\n{}", listing());
        assert_eq!(got.rest, want.rest, "program {n}:\n{}", listing());
        for i in 0..32 {
            assert_eq!(got.gpr[i], want.gpr[i], "program {n}, r{i}:\n{}", listing());
        }
        for i in 0..64 {
            let (g, w) = (got.fpr[i], want.fpr[i]);
            assert!(
                same(g, w),
                "program {n}, f{}.{}: {g:?}, not {w:?}:\n{}",
                i / 2,
                i % 2,
                listing()
            );
        }
        assert_eq!(got.written, want.written, "program {n}:\n{}", listing());
        // (A NaN may be stored with other bits.)
        for at in (0..want.memory.len()).step_by(4) {
            let word = |m: &[u8]| u32::from_be_bytes(m[at..at + 4].try_into().unwrap());
            let (g, w) = (word(&got.memory), word(&want.memory));
            let nan = |w: u32| w & 0x7ff0_0000 == 0x7ff0_0000;
            assert!(
                g == w || nan(g) && nan(w),
                "program {n}, at {at:#x}: {g:08x}, not {w:08x}:\n{}",
                listing()
            );
        }
    }
    assert!(
        compared * 10 > count * 7,
        "only {compared} programs were compared"
    );
    assert!(
        seen.len() > 150,
        "only {} kinds of instructions: {seen:?}",
        seen.len()
    );
}

#[test]
fn a_loop_gives_the_devices_their_turn() {
    let Some(target) = Target::host() else { return };
    let compiler = Compiler::new(target, true).unwrap();
    // For ever: addi r3, r3, 1; b back. The run ends in time all the same, and can go on.
    let code = lift(&compiler, &[0x3863_0001, 0x4bff_fffc]);
    let mut m = Machine::new(Log::default(), code);
    m.cpu().pc = CODE;
    m.run(10_000).unwrap();
    let first = m.cpu().gpr[3];
    assert!((4_900..=5_100).contains(&first), "{first}");
    m.run(10_000).unwrap();
    assert!(m.cpu().gpr[3] > first + 4_900);
    assert!((20_000..20_010).contains(&m.now()));
}

#[test]
fn waiting_takes_no_time() {
    let Some(target) = Target::host() else { return };
    let compiler = Compiler::new(target, true).unwrap();
    let mut m = Machine::new(Log::default(), lift(&compiler, &[0x4800_0000]));
    m.cpu().pc = CODE;
    // (An hour of the console's time.)
    m.run(3600 * rc_runtime::CLOCK).unwrap();
    assert_eq!(m.cpu().pc, CODE);
}

#[test]
fn the_decrementer_interrupts() {
    // mtdec r3; mtmsr r4; b to itself. The vector: a trap.
    let words = [0x7c76_03a6, 0x7c80_0124, 0x4800_0000];
    let mut m = Machine::new(Log::default(), Code::default());
    for (i, w) in words.into_iter().enumerate() {
        m.ram().set_word(0x3000 + 4 * i as u32, w);
    }
    m.ram().set_word(0x900, TRAP);
    m.cpu().pc = CODE;
    (m.cpu().gpr[3], m.cpu().gpr[4]) = (100, 0x8000);
    let fault = m.run(1_000_000).unwrap_err();
    assert_eq!(fault, Fault::Stop(Stop::Trap(0x900)));
    assert!((1_200..1_230).contains(&m.now()), "{}", m.now());
    assert_eq!(m.cpu().spr[rc_abi::spr::SRR0], CODE + 8);
}

/// Each integer instruction with the operands where carries, signs and shifts turn over.
#[test]
fn the_edges_of_integers() {
    let Some(target) = Target::host() else { return };
    let compiler = Compiler::new(target, true).unwrap();
    const EDGES: [u32; 9] = [
        0,
        1,
        2,
        31,
        32,
        0x7fff_ffff,
        0x8000_0000,
        0xffff_fffe,
        u32::MAX,
    ];
    let mut kinds = 0;
    for extended in 0..1024 {
        // op. r5, r3, r4, or with the result in r5 and the source in r3
        let d_form = 31 << 26 | 5 << 21 | 3 << 16 | 4 << 11 | extended << 1 | 1;
        let a_form = 31 << 26 | 3 << 21 | 5 << 16 | 4 << 11 | extended << 1 | 1;
        let op = Ins(d_form).op();
        use Op::*;
        let word = match op {
            Subfc | Addc | Mulhwu | Mulhw | Mullw | Subf | Subfe | Adde | Add | Divwu | Divw
                if extended < 512 =>
            {
                d_form
            }
            Neg | Subfze | Addze | Subfme | Addme if extended < 512 => d_form & !(31 << 11),
            And | Andc | Nor | Eqv | Xor | Orc | Or | Nand | Slw | Srw | Sraw => a_form,
            Srawi | Cntlzw | Extsh | Extsb => a_form,
            Cmp | Cmpl => d_form & !(31 << 21) & !1,
            _ => continue,
        };
        kinds += 1;
        let words = [word, 0x3c40_8000, 0x6042_2000, 0x7c48_03a6, 0x4e80_0020];
        let code = [Code::default(), lift(&compiler, &words)];
        let mut machines = code.map(|c| Machine::new(Log::default(), c));
        for m in &machines {
            for (i, &w) in words.iter().enumerate() {
                m.ram().set_word(0x3000 + 4 * i as u32, w);
            }
            m.ram().set_word(0x2000, TRAP);
        }
        for (x, y, ca) in EDGES
            .iter()
            .flat_map(|&x| EDGES.iter().flat_map(move |&y| [(x, y, 0), (x, y, 1)]))
        {
            let [want, got] = machines.each_mut().map(|m| {
                let cpu = m.cpu();
                (cpu.gpr[3], cpu.gpr[4], cpu.ca, cpu.pc) = (x, y, ca, CODE);
                assert_eq!(m.run(100).unwrap_err(), Fault::Stop(Stop::Trap(END)));
                let cpu = m.cpu();
                (cpu.gpr[5], cpu.ca, cpu.cr_word())
            });
            assert_eq!(got, want, "{op:?} {x:#x}, {y:#x}, carry {ca}");
        }
    }
    assert_eq!(kinds, 33);
}

#[test]
fn an_interrupt_does_not_lose_floating_point_registers() {
    let Some(target) = Target::host() else { return };
    let compiler = Compiler::new(target, true).unwrap();
    // fadds f1, f1, f2 for ever, with the unit off at first; the exception switches it on.
    let mut m = Machine::new(Log::default(), lift(&compiler, &[0xec21_102a, 0x4bff_fffc]));
    let vector = [
        0x7c7b_02a6, // mfsrr1 r3
        0x6063_2000, // ori r3, r3, 0x2000
        0x7c7b_03a6, // mtsrr1 r3
        0x38a5_0001, // addi r5, r5, 1
        0x4c00_0064, // rfi
    ];
    for (i, w) in vector.into_iter().enumerate() {
        m.ram().set_word(0x800 + 4 * i as u32, w);
    }
    let cpu = m.cpu();
    cpu.pc = CODE;
    cpu.set_f(2, 0, 1.0);
    m.run(1_000).unwrap();
    assert_eq!(m.cpu().gpr[5], 1);
    assert!(
        (490.0..=500.0).contains(&m.cpu().f(1, 0)),
        "{}",
        m.cpu().f(1, 0)
    );
}

#[test]
fn allowing_an_interrupt_takes_no_time() {
    let Some(target) = Target::host() else { return };
    let compiler = Compiler::new(target, true).unwrap();
    // mtdec r3; bdnz to itself; mtmsr r4; b to itself. The decrementer is below zero long before it is allowed.
    let words = [0x7c76_03a6, 0x4200_0000, 0x7c80_0124, 0x4800_0000];
    let mut m = Machine::new(Log::default(), lift(&compiler, &words));
    m.ram().set_word(0x900, TRAP);
    let cpu = m.cpu();
    (cpu.pc, cpu.gpr[3], cpu.gpr[4], cpu.ctr) = (CODE, 10, 0x8000, 5_000);
    let fault = m.run(1_000_000).unwrap_err();
    assert_eq!(fault, Fault::Stop(Stop::Trap(0x900)));
    assert!((5_000..5_020).contains(&m.now()), "{}", m.now());
}

#[test]
fn a_hook_comes_before_the_function() {
    let Some(target) = Target::host() else { return };
    let compiler = Compiler::new(target, true).unwrap();
    // bl to the second function and stop; there: addi r3, r3, 1; blr.
    let words = [0x4800_0009, TRAP, 0x3863_0001, 0x4e80_0020];
    for code in [lift(&compiler, &words), Code::default()] {
        let mut m = Machine::new(Log::default(), code);
        for (i, w) in words.into_iter().enumerate() {
            m.ram().set_word(0x3000 + 4 * i as u32, w);
        }
        m.hook(CODE + 8, Box::new(|cpu, _| cpu.gpr[3] = 41));
        m.cpu().pc = CODE;
        assert_eq!(m.run(1_000).unwrap_err(), Fault::Stop(Stop::Trap(CODE + 4)));
        assert_eq!(m.cpu().gpr[3], 42);
    }
}
