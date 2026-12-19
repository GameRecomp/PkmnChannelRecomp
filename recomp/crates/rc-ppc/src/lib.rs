// SPDX-License-Identifier: MIT
//! Gekko instructions: a word's fields ([`Ins`]) and what it does ([`Op`]), after IBM's manual of the
//! PowerPC 750CL, which describes the same processor.

/// An instruction's word. The manual counts bits from the top: its bit 31 is the lowest here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ins(pub u32);

macro_rules! fields {
    ($($(#[$doc:meta])* $name:ident = $low:literal, $bits:literal;)*) => {
        $($(#[$doc])* pub const fn $name(self) -> usize {
            (self.0 >> $low & ((1 << $bits) - 1)) as usize
        })*
    };
}

impl Ins {
    fields! {
        /// The destination, or what is stored.
        d = 21, 5;
        a = 16, 5;
        b = 11, 5;
        /// The third source of the floating-point instructions.
        c = 6, 5;
        crfd = 23, 3;
        crfs = 18, 3;
        crm = 12, 8;
        bo = 21, 5;
        bi = 16, 5;
        sh = 11, 5;
        mb = 6, 5;
        me = 1, 5;
        /// Which segment register.
        sr = 16, 4;
        /// `mtfsf`'s mask.
        fm = 17, 8;
        /// `mtfsfi`'s value.
        imm = 12, 4;
        primary = 26, 6;
        extended = 1, 10;
    }

    pub const fn simm(self) -> i32 {
        self.0 as u16 as i16 as i32
    }

    pub const fn uimm(self) -> u32 {
        self.0 & 0xffff
    }

    /// Whether the result is compared with zero into the first condition field (cr1 for the
    /// floating-point instructions).
    pub const fn rc(self) -> bool {
        self.0 & 1 != 0
    }

    /// Whether an integer instruction records overflow.
    pub const fn oe(self) -> bool {
        self.0 & 0x400 != 0
    }

    pub const fn lk(self) -> bool {
        self.0 & 1 != 0
    }

    pub const fn aa(self) -> bool {
        self.0 & 2 != 0
    }

    /// The special register, whose halves are swapped in the word.
    pub const fn spr(self) -> usize {
        (self.0 >> 16 & 0x1f | self.0 >> 6 & 0x3e0) as usize
    }

    /// Where `b` goes from `pc`.
    pub const fn target(self, pc: u32) -> u32 {
        let d = ((self.0 << 6) as i32 >> 6) as u32 & !3;
        if self.aa() {
            d
        } else {
            pc.wrapping_add(d)
        }
    }

    /// Where `bc` goes from `pc`.
    pub const fn conditional_target(self, pc: u32) -> u32 {
        let d = self.simm() as u32 & !3;
        if self.aa() {
            d
        } else {
            pc.wrapping_add(d)
        }
    }

    /// The bits `rlwinm` and its like keep.
    pub const fn mask(self) -> u32 {
        mask(self.mb() as u32, self.me() as u32)
    }

    /// A quantised access: (only one value, which GQR, the displacement).
    pub const fn quantised(self) -> (bool, usize, i32) {
        (
            self.0 & 0x8000 != 0,
            (self.0 >> 12 & 7) as usize,
            (self.0 << 20) as i32 >> 20,
        )
    }

    /// The same for the forms with an index register.
    pub const fn quantised_indexed(self) -> (bool, usize) {
        (self.0 & 0x400 != 0, (self.0 >> 7 & 7) as usize)
    }

    pub fn op(self) -> Op {
        decode(self)
    }

    /// Whether it needs the floating-point unit: an exception comes instead where that is switched off.
    pub fn is_float(self) -> bool {
        match self.primary() {
            4 | 48..=57 | 59..=61 | 63 => self.op() != Op::DcbzL,
            31 => self
                .op()
                .access()
                .is_some_and(|a| matches!(a.moves, Moves::Single | Moves::Double | Moves::LowWord)),
            _ => false,
        }
    }

    /// The general registers it may write, a bit for each (bit 0: r0); rather one too many.
    pub fn writes(self) -> u32 {
        use Op::*;
        let (d, a) = (1u32 << self.d(), 1u32 << self.a());
        let op = self.op();
        if let Some(access) = op.access() {
            let float = matches!(access.moves, Moves::Single | Moves::Double | Moves::LowWord);
            let loaded = if access.store || float { 0 } else { d };
            return loaded | if access.update { a } else { 0 };
        }
        match op {
            Lmw => u32::MAX << self.d(),
            PsqLu | PsqStu | PsqLux | PsqStux => a,
            Stmw | PsqL | PsqSt | PsqLx | PsqStx => 0,
            Cmp | Cmpi | Cmpl | Cmpli | Mtspr | Mtcrf | Mtmsr | Bc | B | Bclr | Bcctr => 0,
            _ if matches!(self.primary(), 4 | 19 | 59 | 63) => 0,
            _ => d | a,
        }
    }
}

/// Ones from bit `mb` to bit `me`, counted from the top, around the end if `me` is before `mb`.
pub const fn mask(mb: u32, me: u32) -> u32 {
    let from = u32::MAX >> mb;
    let to = u32::MAX << (31 - me);
    if mb <= me {
        from & to
    } else {
        from | to
    }
}

macro_rules! ops {
    ($($name:ident)*) => {
        /// What an instruction does, by the manual's names.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Op { $($name,)* }

        impl Op {
            pub const ALL: &'static [Op] = &[$(Op::$name,)*];
        }
    };
}

ops! {
    Illegal
    Twi Tw Mulli Subfic Cmpli Cmpi Addic AddicRc Addi Addis Bc Sc B
    Mcrf Bclr Bcctr Rfi Isync Crnor Crandc Crxor Crnand Crand Creqv Crorc Cror
    Rlwimi Rlwinm Rlwnm Ori Oris Xori Xoris Andi Andis
    Cmp Cmpl Subfc Addc Mulhwu Mulhw Mullw Subf Neg Subfe Adde Subfze Addze Subfme Addme Add Divwu Divw
    And Andc Nor Eqv Xor Orc Or Nand Slw Srw Sraw Srawi Cntlzw Extsh Extsb
    Mfcr Mtcrf Mfmsr Mtmsr Mtsr Mtsrin Mfsr Mfsrin Mfspr Mtspr Mftb Mcrxr
    Dcbst Dcbf Dcbtst Dcbt Dcbi Dcbz DcbzL Icbi Tlbie Tlbsync Sync Eieio
    Lwarx Stwcx
    Lwz Lwzu Lbz Lbzu Stw Stwu Stb Stbu Lhz Lhzu Lha Lhau Sth Sthu Lmw Stmw
    Lwzx Lwzux Lbzx Lbzux Stwx Stwux Stbx Stbux Lhzx Lhzux Lhax Lhaux Sthx Sthux
    Lwbrx Stwbrx Lhbrx Sthbrx
    Lfs Lfsu Lfd Lfdu Stfs Stfsu Stfd Stfdu Lfsx Lfsux Lfdx Lfdux Stfsx Stfsux Stfdx Stfdux Stfiwx
    Fdivs Fsubs Fadds Fres Fmuls Fmsubs Fmadds Fnmsubs Fnmadds
    Fcmpu Fcmpo Frsp Fctiw Fctiwz Fdiv Fsub Fadd Fsel Fmul Frsqrte Fmsub Fmadd Fnmsub Fnmadd
    Fneg Fmr Fnabs Fabs Mtfsb1 Mtfsb0 Mcrfs Mtfsfi Mffs Mtfsf
    PsqL PsqLu PsqSt PsqStu PsqLx PsqLux PsqStx PsqStux
    PsCmpu0 PsCmpo0 PsCmpu1 PsCmpo1 PsSum0 PsSum1 PsMuls0 PsMuls1 PsMadds0 PsMadds1
    PsDiv PsSub PsAdd PsSel PsRes PsMul PsRsqrte PsMsub PsMadd PsNmsub PsNmadd
    PsNeg PsMr PsNabs PsAbs PsMerge00 PsMerge01 PsMerge10 PsMerge11
}

fn decode(i: Ins) -> Op {
    use Op::*;
    // The short form of the floating-point instructions' second number; those have its top bit set.
    let short = i.extended() & 0x1f;
    match i.primary() {
        3 => Twi,
        4 => match short {
            6 if i.extended() & 0x20 != 0 => PsqLux,
            6 => PsqLx,
            7 if i.extended() & 0x20 != 0 => PsqStux,
            7 => PsqStx,
            10 => PsSum0,
            11 => PsSum1,
            12 => PsMuls0,
            13 => PsMuls1,
            14 => PsMadds0,
            15 => PsMadds1,
            18 => PsDiv,
            20 => PsSub,
            21 => PsAdd,
            23 => PsSel,
            24 => PsRes,
            25 => PsMul,
            26 => PsRsqrte,
            28 => PsMsub,
            29 => PsMadd,
            30 => PsNmsub,
            31 => PsNmadd,
            _ => match i.extended() {
                0 => PsCmpu0,
                32 => PsCmpo0,
                40 => PsNeg,
                64 => PsCmpu1,
                72 => PsMr,
                96 => PsCmpo1,
                136 => PsNabs,
                264 => PsAbs,
                528 => PsMerge00,
                560 => PsMerge01,
                592 => PsMerge10,
                624 => PsMerge11,
                1014 => DcbzL,
                _ => Illegal,
            },
        },
        7 => Mulli,
        8 => Subfic,
        10 => Cmpli,
        11 => Cmpi,
        12 => Addic,
        13 => AddicRc,
        14 => Addi,
        15 => Addis,
        16 => Bc,
        17 => Sc,
        18 => B,
        19 => match i.extended() {
            0 => Mcrf,
            16 => Bclr,
            33 => Crnor,
            50 => Rfi,
            129 => Crandc,
            150 => Isync,
            193 => Crxor,
            225 => Crnand,
            257 => Crand,
            289 => Creqv,
            417 => Crorc,
            449 => Cror,
            528 => Bcctr,
            _ => Illegal,
        },
        20 => Rlwimi,
        21 => Rlwinm,
        23 => Rlwnm,
        24 => Ori,
        25 => Oris,
        26 => Xori,
        27 => Xoris,
        28 => Andi,
        29 => Andis,
        31 => integer(i),
        32 => Lwz,
        33 => Lwzu,
        34 => Lbz,
        35 => Lbzu,
        36 => Stw,
        37 => Stwu,
        38 => Stb,
        39 => Stbu,
        40 => Lhz,
        41 => Lhzu,
        42 => Lha,
        43 => Lhau,
        44 => Sth,
        45 => Sthu,
        46 => Lmw,
        47 => Stmw,
        48 => Lfs,
        49 => Lfsu,
        50 => Lfd,
        51 => Lfdu,
        52 => Stfs,
        53 => Stfsu,
        54 => Stfd,
        55 => Stfdu,
        56 => PsqL,
        57 => PsqLu,
        59 => match short {
            18 => Fdivs,
            20 => Fsubs,
            21 => Fadds,
            24 => Fres,
            25 => Fmuls,
            28 => Fmsubs,
            29 => Fmadds,
            30 => Fnmsubs,
            31 => Fnmadds,
            _ => Illegal,
        },
        60 => PsqSt,
        61 => PsqStu,
        63 => match short {
            18 => Fdiv,
            20 => Fsub,
            21 => Fadd,
            23 => Fsel,
            25 => Fmul,
            26 => Frsqrte,
            28 => Fmsub,
            29 => Fmadd,
            30 => Fnmsub,
            31 => Fnmadd,
            _ => match i.extended() {
                0 => Fcmpu,
                12 => Frsp,
                14 => Fctiw,
                15 => Fctiwz,
                32 => Fcmpo,
                38 => Mtfsb1,
                40 => Fneg,
                64 => Mcrfs,
                70 => Mtfsb0,
                72 => Fmr,
                134 => Mtfsfi,
                136 => Fnabs,
                264 => Fabs,
                583 => Mffs,
                711 => Mtfsf,
                _ => Illegal,
            },
        },
        _ => Illegal,
    }
}

/// The instructions of primary number 31.
fn integer(i: Ins) -> Op {
    use Op::*;
    // (The arithmetic ones have the overflow bit in the number's place.)
    match i.extended() & 0x1ff {
        8 => return Subfc,
        10 => return Addc,
        40 => return Subf,
        104 => return Neg,
        136 => return Subfe,
        138 => return Adde,
        200 => return Subfze,
        202 => return Addze,
        232 => return Subfme,
        234 => return Addme,
        235 => return Mullw,
        266 => return Add,
        459 => return Divwu,
        491 => return Divw,
        _ => {}
    }
    match i.extended() {
        0 => Cmp,
        4 => Tw,
        11 => Mulhwu,
        19 => Mfcr,
        20 => Lwarx,
        23 => Lwzx,
        24 => Slw,
        26 => Cntlzw,
        28 => And,
        32 => Cmpl,
        54 => Dcbst,
        55 => Lwzux,
        60 => Andc,
        75 => Mulhw,
        83 => Mfmsr,
        86 => Dcbf,
        87 => Lbzx,
        119 => Lbzux,
        124 => Nor,
        144 => Mtcrf,
        146 => Mtmsr,
        150 => Stwcx,
        151 => Stwx,
        183 => Stwux,
        210 => Mtsr,
        215 => Stbx,
        242 => Mtsrin,
        246 => Dcbtst,
        247 => Stbux,
        278 => Dcbt,
        279 => Lhzx,
        284 => Eqv,
        306 => Tlbie,
        311 => Lhzux,
        316 => Xor,
        339 => Mfspr,
        343 => Lhax,
        371 => Mftb,
        375 => Lhaux,
        407 => Sthx,
        412 => Orc,
        439 => Sthux,
        444 => Or,
        467 => Mtspr,
        470 => Dcbi,
        476 => Nand,
        512 => Mcrxr,
        534 => Lwbrx,
        535 => Lfsx,
        536 => Srw,
        566 => Tlbsync,
        567 => Lfsux,
        595 => Mfsr,
        598 => Sync,
        599 => Lfdx,
        631 => Lfdux,
        659 => Mfsrin,
        662 => Stwbrx,
        663 => Stfsx,
        695 => Stfsux,
        727 => Stfdx,
        759 => Stfdux,
        790 => Lhbrx,
        792 => Sraw,
        824 => Srawi,
        854 => Eieio,
        918 => Sthbrx,
        922 => Extsh,
        954 => Extsb,
        982 => Icbi,
        983 => Stfiwx,
        1014 => Dcbz,
        _ => Illegal,
    }
}

/// What a plain load or store moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moves {
    /// To or from a general register, loads filled up with zeros.
    Word,
    Half,
    /// A load filled up with the sign.
    Signed,
    Byte,
    /// The bytes in the other order.
    WordReversed,
    HalfReversed,
    Single,
    Double,
    /// The lower word of a floating-point register as it is.
    LowWord,
}

impl Moves {
    pub const fn size(self) -> u32 {
        match self {
            Moves::Byte => 1,
            Moves::Half | Moves::Signed | Moves::HalfReversed => 2,
            Moves::Word | Moves::WordReversed | Moves::Single | Moves::LowWord => 4,
            Moves::Double => 8,
        }
    }
}

/// How a plain load or store works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Access {
    pub store: bool,
    pub moves: Moves,
    /// The address goes back to `a`.
    pub update: bool,
    /// The address is `a` plus `b`, not plus the displacement.
    pub indexed: bool,
}

impl Op {
    /// How it accesses memory, if it moves one value between memory and a register.
    pub fn access(self) -> Option<Access> {
        use Moves::*;
        use Op::*;
        let (store, moves, update, indexed) = match self {
            Lwz => (false, Word, false, false),
            Lwzu => (false, Word, true, false),
            Lwzx => (false, Word, false, true),
            Lwzux => (false, Word, true, true),
            Lbz => (false, Byte, false, false),
            Lbzu => (false, Byte, true, false),
            Lbzx => (false, Byte, false, true),
            Lbzux => (false, Byte, true, true),
            Lhz => (false, Half, false, false),
            Lhzu => (false, Half, true, false),
            Lhzx => (false, Half, false, true),
            Lhzux => (false, Half, true, true),
            Lha => (false, Signed, false, false),
            Lhau => (false, Signed, true, false),
            Lhax => (false, Signed, false, true),
            Lhaux => (false, Signed, true, true),
            Lwbrx => (false, WordReversed, false, true),
            Lhbrx => (false, HalfReversed, false, true),
            Lfs => (false, Single, false, false),
            Lfsu => (false, Single, true, false),
            Lfsx => (false, Single, false, true),
            Lfsux => (false, Single, true, true),
            Lfd => (false, Double, false, false),
            Lfdu => (false, Double, true, false),
            Lfdx => (false, Double, false, true),
            Lfdux => (false, Double, true, true),
            Stw => (true, Word, false, false),
            Stwu => (true, Word, true, false),
            Stwx => (true, Word, false, true),
            Stwux => (true, Word, true, true),
            Stb => (true, Byte, false, false),
            Stbu => (true, Byte, true, false),
            Stbx => (true, Byte, false, true),
            Stbux => (true, Byte, true, true),
            Sth => (true, Half, false, false),
            Sthu => (true, Half, true, false),
            Sthx => (true, Half, false, true),
            Sthux => (true, Half, true, true),
            Stwbrx => (true, WordReversed, false, true),
            Sthbrx => (true, HalfReversed, false, true),
            Stfs => (true, Single, false, false),
            Stfsu => (true, Single, true, false),
            Stfsx => (true, Single, false, true),
            Stfsux => (true, Single, true, true),
            Stfd => (true, Double, false, false),
            Stfdu => (true, Double, true, false),
            Stfdx => (true, Double, false, true),
            Stfdux => (true, Double, true, true),
            Stfiwx => (true, LowWord, false, true),
            _ => return None,
        };
        Some(Access {
            store,
            moves,
            update,
            indexed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_their_meaning() {
        for (word, op) in [
            (0x9421_ffe0, Op::Stwu),   // stwu r1, -32(r1)
            (0x7c08_02a6, Op::Mfspr),  // mflr r0
            (0x4e80_0020, Op::Bclr),   // blr
            (0x4e80_0421, Op::Bcctr),  // bctrl
            (0x3860_0000, Op::Addi),   // li r3, 0
            (0x5463_103a, Op::Rlwinm), // slwi r3, r3, 2
            (0x7c63_2214, Op::Add),    // add r3, r3, r4
            (0x7c63_2614, Op::Add),    // addo r3, r3, r4
            (0xec21_00b2, Op::Fmuls),  // fmuls f1, f1, f2
            (0xfc00_081e, Op::Fctiwz), // fctiwz f0, f1
            (0xe003_0000, Op::PsqL),   // psq_l f0, 0(r3), 0, qr0
            (0x1001_1420, Op::PsMerge00),
            (0x4c00_0064, Op::Rfi),
            (0x0000_0000, Op::Illegal),
        ] {
            assert_eq!(Ins(word).op(), op, "{word:#010x}");
        }
    }

    #[test]
    fn fields() {
        assert_eq!(Ins(0x9421_ffe0).simm(), -32);
        assert_eq!(Ins(0x7c08_02a6).spr(), 8);
        assert_eq!(Ins(0x4bff_fffd).target(0x8000_0010), 0x8000_000c);
        assert_eq!(Ins(0x4182_fff8).conditional_target(0x100), 0xf8);
        assert_eq!(Ins(0x5463_103a).mask(), 0xffff_fffc);
        assert_eq!(mask(24, 7), 0xff00_00ff);
        assert_eq!(Ins(0xe003_f7f8).quantised(), (true, 7, 0x7f8));
        assert_eq!(Ins(0xe003_0ff8).quantised(), (false, 0, -8));
    }

    #[test]
    fn every_load_and_store_has_a_size() {
        let n = Op::ALL
            .iter()
            .filter_map(|o| o.access())
            .map(|a| a.moves.size());
        assert_eq!(n.filter(|s| [1, 2, 4, 8].contains(s)).count(), 49);
    }
}
