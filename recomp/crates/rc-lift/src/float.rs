// SPDX-License-Identifier: MIT
//! Floating point and paired singles.
//!
//! The processor calculates singles as doubles and rounds. For a sum, a product or a quotient of two singles
//! that is the same as calculating with singles, so where both are known to be such, singles it is.

use crate::emit::Emitter;
use crate::state::{Field, Half};
use cranelift_codegen::ir::condcodes::FloatCC;
use cranelift_codegen::ir::{types, InstBuilder, Value};
use rc_ppc::{Ins, Op};

#[derive(Clone, Copy)]
enum Two {
    Add,
    Subtract,
    Multiply,
    Divide,
}

impl Emitter<'_, '_> {
    pub fn float(&mut self, i: Ins, op: Op) -> bool {
        use Op::*;
        // (cr1 would get the status' bits, which are only kept by the interpreter.)
        if i.rc() && matches!(i.primary(), 4 | 59 | 63) {
            return false;
        }
        let (d, a, b, c) = (i.d(), i.a(), i.b(), i.c());
        match op {
            Fadds | Fsubs | Fmuls | Fdivs => {
                let (how, y) = match op {
                    Fadds => (Two::Add, b),
                    Fsubs => (Two::Subtract, b),
                    Fmuls => (Two::Multiply, c),
                    _ => (Two::Divide, b),
                };
                let v = self.two(how, (a, 0), (y, 0));
                self.set_singles(d, [v, v]);
            }
            Fadd | Fsub | Fmul | Fdiv => {
                let x = self.double(a, 0);
                let y = self.double(if op == Fmul { c } else { b }, 0);
                let ins = self.b.ins();
                let v = match op {
                    Fadd => ins.fadd(x, y),
                    Fsub => ins.fsub(x, y),
                    Fmul => ins.fmul(x, y),
                    _ => ins.fdiv(x, y),
                };
                self.set_double(d, v);
            }
            Fmadds | Fmsubs | Fnmadds | Fnmsubs => {
                let subtract = matches!(op, Fmsubs | Fnmsubs);
                let negate = matches!(op, Fnmadds | Fnmsubs);
                let v = self.three((a, 0), (c, 0), (b, 0), subtract, negate);
                self.set_singles(d, [v, v]);
            }
            // (Rounded once, which not every host can: the runtime does it.)
            Fmadd | Fmsub | Fnmadd | Fnmsub => {
                let (x, y) = (self.double(a, 0), self.double(c, 0));
                let mut z = self.double(b, 0);
                if matches!(op, Fmsub | Fnmsub) {
                    z = self.b.ins().fneg(z);
                }
                let mut v = self.call_fused([x, y, z]);
                if matches!(op, Fnmadd | Fnmsub) {
                    v = self.b.ins().fneg(v);
                }
                self.set_double(d, v);
            }
            Fres => {
                let v = self.reciprocal(b, 0);
                self.set_singles(d, [v, v]);
            }
            Frsqrte => {
                let x = self.double(b, 0);
                let v = self.reciprocal_root(x);
                self.set_double(d, v);
            }
            Frsp => {
                let v = self.single(b, 0);
                self.set_singles(d, [v, v]);
            }
            Fmr => {
                let v = self.half(b, 0);
                self.set_half(d, 0, v);
            }
            Fneg => self.sign(d, b, 0, Sign::Other),
            Fabs => self.sign(d, b, 0, Sign::Plus),
            Fnabs => self.sign(d, b, 0, Sign::Minus),
            Fsel => {
                let v = self.choose(a, b, c, 0);
                self.set_half(d, 0, v);
            }
            Fctiwz => {
                let x = self.double(b, 0);
                let n = self.b.ins().fcvt_to_sint_sat(types::I32, x);
                let none = self.b.ins().fcmp(FloatCC::Unordered, x, x);
                let least = self.number(i32::MIN as u32);
                let n = self.b.ins().select(none, least, n);
                let n = self.b.ins().uextend(types::I64, n);
                let n = self.b.ins().bor_imm_u(n, 0xfff8_0000_0000_0000u64 as i64);
                let v = self.bits(types::F64, n);
                self.set_double(d, v);
            }
            Fcmpu | Fcmpo | PsCmpu0 | PsCmpo0 => self.compare(i, 0),
            PsCmpu1 | PsCmpo1 => self.compare(i, 1),
            PsAdd | PsSub | PsMul | PsDiv => {
                let (how, y) = match op {
                    PsAdd => (Two::Add, b),
                    PsSub => (Two::Subtract, b),
                    PsMul => (Two::Multiply, c),
                    _ => (Two::Divide, b),
                };
                let v = [0, 1].map(|h| self.two(how, (a, h), (y, h)));
                self.set_singles(d, v);
            }
            PsMuls0 | PsMuls1 => {
                let k = usize::from(op == PsMuls1);
                let v = [0, 1].map(|h| self.two(Two::Multiply, (a, h), (c, k)));
                self.set_singles(d, v);
            }
            PsMadd | PsMsub | PsNmadd | PsNmsub => {
                let subtract = matches!(op, PsMsub | PsNmsub);
                let negate = matches!(op, PsNmadd | PsNmsub);
                let v = [0, 1].map(|h| self.three((a, h), (c, h), (b, h), subtract, negate));
                self.set_singles(d, v);
            }
            PsMadds0 | PsMadds1 => {
                let k = usize::from(op == PsMadds1);
                let v = [0, 1].map(|h| self.three((a, h), (c, k), (b, h), false, false));
                self.set_singles(d, v);
            }
            PsSum0 => {
                let v = [self.two(Two::Add, (a, 0), (b, 1)), self.single(c, 1)];
                self.set_singles(d, v);
            }
            PsSum1 => {
                let v = [self.single(c, 0), self.two(Two::Add, (a, 0), (b, 1))];
                self.set_singles(d, v);
            }
            PsRes => {
                let v = [0, 1].map(|h| self.reciprocal(b, h));
                self.set_singles(d, v);
            }
            PsRsqrte => {
                let v = [0, 1].map(|h| {
                    let x = self.double(b, h);
                    let v = self.reciprocal_root(x);
                    self.b.ins().fdemote(types::F32, v)
                });
                self.set_singles(d, v);
            }
            PsMr => {
                let v = [0, 1].map(|h| self.half(b, h));
                self.set_halves(d, v);
            }
            PsNeg | PsAbs | PsNabs => {
                let how = match op {
                    PsNeg => Sign::Other,
                    PsAbs => Sign::Plus,
                    _ => Sign::Minus,
                };
                self.sign(d, b, 0, how);
                self.sign(d, b, 1, how);
            }
            PsSel => {
                let v = [0, 1].map(|h| self.choose(a, b, c, h));
                self.set_halves(d, v);
            }
            PsMerge00 | PsMerge01 | PsMerge10 | PsMerge11 => {
                let x = usize::from(matches!(op, PsMerge10 | PsMerge11));
                let y = usize::from(matches!(op, PsMerge01 | PsMerge11));
                let v = [self.half(a, x), self.half(b, y)];
                self.set_halves(d, v);
            }
            _ => return false,
        }
        true
    }

    fn set_halves(&mut self, d: usize, v: [Half; 2]) {
        self.set_half(d, 0, v[0]);
        self.set_half(d, 1, v[1]);
    }

    /// Half a register as it is known best.
    fn half(&mut self, r: usize, h: usize) -> Half {
        if !self.is_single(r, h) {
            self.double(r, h);
        }
        self.known.fpr[r][h]
    }

    /// One operation on two halves, rounded to a single.
    fn two(&mut self, how: Two, x: (usize, usize), y: (usize, usize)) -> Value {
        let singles = self.is_single(x.0, x.1) && self.is_single(y.0, y.1);
        let (x, y) = if singles {
            (self.single(x.0, x.1), self.single(y.0, y.1))
        } else {
            (self.double(x.0, x.1), self.double(y.0, y.1))
        };
        let ins = self.b.ins();
        let v = match how {
            Two::Add => ins.fadd(x, y),
            Two::Subtract => ins.fsub(x, y),
            Two::Multiply => ins.fmul(x, y),
            Two::Divide => ins.fdiv(x, y),
        };
        if singles {
            v
        } else {
            self.b.ins().fdemote(types::F32, v)
        }
    }

    /// `x * y + z`, or `- z`, or the negative of it, rounded to a single. (The product of two singles is exact as a
    /// double.)
    fn three(
        &mut self,
        x: (usize, usize),
        y: (usize, usize),
        z: (usize, usize),
        subtract: bool,
        negate: bool,
    ) -> Value {
        let (x, y) = (self.double(x.0, x.1), self.double(y.0, y.1));
        let z = self.double(z.0, z.1);
        let v = self.b.ins().fmul(x, y);
        let v = if subtract {
            self.b.ins().fsub(v, z)
        } else {
            self.b.ins().fadd(v, z)
        };
        let v = self.b.ins().fdemote(types::F32, v);
        if negate {
            self.b.ins().fneg(v)
        } else {
            v
        }
    }

    fn reciprocal(&mut self, r: usize, h: usize) -> Value {
        let x = self.double(r, h);
        let one = self.b.ins().f64const(1.0);
        let v = self.b.ins().fdiv(one, x);
        self.b.ins().fdemote(types::F32, v)
    }

    fn reciprocal_root(&mut self, x: Value) -> Value {
        let root = self.b.ins().sqrt(x);
        let one = self.b.ins().f64const(1.0);
        self.b.ins().fdiv(one, root)
    }

    /// `c` where `a` is not negative, else `b` (also where `a` is no number).
    fn choose(&mut self, a: usize, b: usize, c: usize, h: usize) -> Half {
        let x = self.double(a, h);
        let zero = self.b.ins().f64const(0.0);
        let yes = self.b.ins().fcmp(FloatCC::GreaterThanOrEqual, x, zero);
        if self.is_single(b, h) && self.is_single(c, h) {
            let (b, c) = (self.single(b, h), self.single(c, h));
            let single = Some(self.b.ins().select(yes, c, b));
            return Half {
                double: None,
                single,
            };
        }
        let (b, c) = (self.double(b, h), self.double(c, h));
        let double = Some(self.b.ins().select(yes, c, b));
        Half {
            double,
            single: None,
        }
    }

    fn sign(&mut self, d: usize, b: usize, h: usize, how: Sign) {
        let v = self.half(b, h);
        let mut change = |v: Value| {
            let v = if how == Sign::Other {
                v
            } else {
                self.b.ins().fabs(v)
            };
            if how == Sign::Plus {
                v
            } else {
                self.b.ins().fneg(v)
            }
        };
        // (One is enough: the other is made of it when it is needed.)
        let v = match v.single {
            Some(v) => Half {
                double: None,
                single: Some(change(v)),
            },
            None => Half {
                double: v.double.map(change),
                single: None,
            },
        };
        self.set_half(d, h, v);
    }

    fn compare(&mut self, i: Ins, h: usize) {
        let (x, y) = (self.double(i.a(), h), self.double(i.b(), h));
        self.set_field(i.crfd(), Field::Float(x, y));
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Sign {
    Plus,
    Minus,
    Other,
}
