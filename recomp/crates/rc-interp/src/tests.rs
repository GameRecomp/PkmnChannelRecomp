// SPDX-License-Identifier: MIT

use super::*;

/// 64 KiB at address 0.
struct Memory(Vec<u8>);

impl Bus for Memory {
    fn read(&mut self, addr: u32, size: u32) -> u64 {
        let at = addr as usize;
        let bytes = &self.0[at..at + size as usize];
        bytes.iter().fold(0, |v, &b| v << 8 | u64::from(b))
    }
    fn write(&mut self, addr: u32, size: u32, value: u64) {
        let at = addr as usize;
        let bytes = value.to_be_bytes();
        self.0[at..at + size as usize].copy_from_slice(&bytes[8 - size as usize..]);
    }
    fn time(&mut self, _: &Cpu) -> u64 {
        0x1_2345_6789
    }
    fn set_time(&mut self, _: &Cpu, _: u64) {}
    fn decrementer(&mut self, _: &Cpu) -> u32 {
        7
    }
    fn set_decrementer(&mut self, _: &mut Cpu, _: u32) {}
}

fn machine() -> (Cpu, Memory) {
    let cpu = Cpu {
        msr: msr::FP,
        ..Cpu::default()
    };
    (cpu, Memory(vec![0; 0x1_0000]))
}

fn run_all(cpu: &mut Cpu, m: &mut Memory, words: &[u32]) {
    for &w in words {
        run(cpu, m, w).unwrap();
    }
}

#[test]
fn a_loop_from_memory() {
    let (mut c, mut m) = machine();
    let program: [u32; 6] = [
        0x3860_0000, // li r3, 0
        0x3880_000a, // li r4, 10
        0x7c89_03a6, // mtctr r4
        0x7c63_2214, // add r3, r3, r4
        0x4200_fffc, // bdnz back one
        0x4e80_0020, // blr
    ];
    for (i, w) in program.iter().enumerate() {
        m.write(0x100 + i as u32 * 4, 4, (*w).into());
    }
    (c.pc, c.lr) = (0x100, 0x2000);
    let mut n = 0;
    while c.pc != 0x2000 {
        step(&mut c, &mut m).unwrap();
        n += 1;
    }
    assert_eq!((c.gpr[3], c.ctr, n), (100, 0, 24));
}

#[test]
fn carries() {
    let (mut c, mut m) = machine();
    // addc r5, r3, r4; adde r6, r3, r4; subfc r7, r3, r4
    (c.gpr[3], c.gpr[4]) = (0xffff_ffff, 2);
    run_all(&mut c, &mut m, &[0x7ca3_2014, 0x7cc3_2114]);
    assert_eq!((c.gpr[5], c.gpr[6], c.ca), (1, 2, 1));
    run_all(&mut c, &mut m, &[0x7ce3_2010]);
    assert_eq!((c.gpr[7], c.ca), (3, 0));
    // srawi r5, r3, 1 of an odd negative number, then of an even one
    run_all(&mut c, &mut m, &[0x7c65_0e70]);
    assert_eq!((c.gpr[5], c.ca), (0xffff_ffff, 1));
    c.gpr[3] = 0xffff_fffe;
    run_all(&mut c, &mut m, &[0x7c65_0e70]);
    assert_eq!((c.gpr[5], c.ca), (0xffff_ffff, 0));
}

#[test]
fn shifts_by_more_than_there_is() {
    let (mut c, mut m) = machine();
    (c.gpr[3], c.gpr[4]) = (0x8000_0001, 32);
    // slw, srw, sraw r5..r7, r3, r4
    run_all(&mut c, &mut m, &[0x7c65_2030, 0x7c66_2430, 0x7c67_2630]);
    assert_eq!(c.gpr[5..8], [0, 0, 0xffff_ffff]);
    assert_eq!(c.ca, 1);
}

#[test]
fn divisions_the_manual_leaves_open() {
    assert_eq!(divide(7, 0), 0);
    assert_eq!(divide(-7, 0), -1);
    assert_eq!(divide(i32::MIN, -1), -1);
    assert_eq!(divide(-7, 2), -3);
}

#[test]
fn quantised_numbers() {
    let (mut c, mut m) = machine();
    // Signed halves with 8 bits behind the point, both ways.
    c.spr[spr::GQR0 + 1] = 0x0807_0807;
    c.gpr[3] = 0x200;
    m.write(0x200, 4, 0x0180_ff00);
    run_all(&mut c, &mut m, &[0xe023_1000]); // psq_l f1, 0(r3), 0, qr1
    assert_eq!((c.f(1, 0), c.f(1, 1)), (1.5, -1.0));
    c.set_f(1, 0, 1000.0);
    run_all(&mut c, &mut m, &[0xf023_1004]); // psq_st f1, 4(r3), 0, qr1
    assert_eq!(m.read(0x204, 4), 0x7fff_ff00);
    run_all(&mut c, &mut m, &[0xe043_9000]); // one value: the other is 1
    assert_eq!((c.f(2, 0), c.f(2, 1)), (1.5, 1.0));
}

#[test]
fn single_results_are_in_both_halves() {
    let (mut c, mut m) = machine();
    c.set_f(1, 0, 1.0);
    c.set_f(2, 0, 3.0);
    c.set_f(3, 1, 9.0);
    c.set_f(4, 1, 9.0);
    run_all(&mut c, &mut m, &[0xec61_1024, 0xfc81_1024]); // fdivs f3, fdiv f4
    assert_eq!(
        (c.f(3, 0), c.f(3, 1)),
        (f64::from(1f32 / 3.), f64::from(1f32 / 3.))
    );
    assert_eq!((c.f(4, 0), c.f(4, 1)), (1. / 3., 9.0));
}

#[test]
fn nothing_left_over_is_negated_too() {
    let (mut c, mut m) = machine();
    c.set_f(1, 0, 1.0);
    c.set_f(3, 0, 1.0);
    // fnmsub and fnmsubs f6 = -(f1 * f3 - f2), fnmadd and fnmadds f6 = -(f1 * f3 + f2)
    for (b, word) in [
        (1.0, 0xfcc1_10fc),
        (1.0, 0xecc1_10fc),
        (-1.0, 0xfcc1_10fe),
        (-1.0, 0xecc1_10fe),
    ] {
        c.set_f(2, 0, b);
        c.set_f(6, 0, 5.0);
        run_all(&mut c, &mut m, &[word]);
        assert_eq!(c.f(6, 0).to_bits(), (-0f64).to_bits(), "{word:08x}");
    }
}

#[test]
fn conversion_to_integers() {
    let (mut c, mut m) = machine();
    for (v, want) in [
        (-1.9, -1),
        (1e10, i32::MAX),
        (-1e10, i32::MIN),
        (f64::NAN, i32::MIN),
    ] {
        c.set_f(1, 0, v);
        run_all(&mut c, &mut m, &[0xfc00_081e]); // fctiwz f0, f1
        assert_eq!(c.fpr[0][0] as u32 as i32, want, "{v}");
    }
}

#[test]
fn an_exception_and_back() {
    let (mut c, mut m) = machine();
    (c.pc, c.msr) = (0x8000_1000, 0x9032);
    run_all(&mut c, &mut m, &[0x4400_0002]); // sc
    assert_eq!((c.pc, c.msr), (0xc00, 0x1000));
    run_all(&mut c, &mut m, &[0x4c00_0064]); // rfi
    assert_eq!((c.pc, c.msr), (0x8000_1004, 0x9032));
}

#[test]
fn what_is_no_instruction_stops() {
    let (mut c, mut m) = machine();
    c.pc = 0x100;
    assert_eq!(step(&mut c, &mut m), Err(Stop::Unknown(0x100, 0)));
    assert_eq!(run(&mut c, &mut m, 0x7fe0_0008), Err(Stop::Trap(0x104)));
}

#[test]
fn the_locked_caches_dma() {
    let (mut c, mut m) = machine();
    for i in 0..64u32 {
        m.write(0x1000 + i, 1, i.into());
    }
    // Two lines from memory.
    (c.gpr[3], c.gpr[4]) = (0x1000, 0x4000 | 16 | 2 << 2 | 2);
    run_all(&mut c, &mut m, &[0x7c7a_e3a6, 0x7c9b_e3a6]); // mtspr DMAU, r3; DMAL, r4
    assert_eq!(m.0[0x4000..0x4040], m.0[0x1000..0x1040]);
    assert_eq!(m.0[0x4040], 0);
    assert_eq!(c.spr[spr::DMAL] & 2, 0);
}

#[test]
fn the_floating_point_unit_may_be_off() {
    let (mut c, mut m) = machine();
    (c.pc, c.msr) = (0x8000_1000, 0x9032);
    // An integer instruction does not mind, lfs f1, 0(r3) does.
    run_all(&mut c, &mut m, &[0x3860_0000, 0xc023_0000]);
    assert_eq!((c.pc, c.spr[spr::SRR0]), (0x800, 0x8000_1004));
    assert_eq!(c.spr[spr::SRR1], 0x9032);
}
