// SPDX-License-Identifier: MIT
//! The guest's registers while a block of code is made: what is known of them stays in host registers
//! and goes back to the state at the block's end ([`Emitter::flush`]).

use crate::emit::Emitter;
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{types, InstBuilder, MemFlagsData, Value};
use rc_abi::{at, cr};

/// Half a floating-point register. Single values are kept as doubles in the state; while one is known to be single
/// it is calculated with as such.
#[derive(Clone, Copy, Default)]
pub struct Half {
    pub double: Option<Value>,
    pub single: Option<Value>,
}

/// A condition field: as it is in the state, or the comparison it comes from.
#[derive(Clone, Copy)]
pub enum Field {
    Value(Value),
    Signed(Value, Value),
    Unsigned(Value, Value),
    Float(Value, Value),
}

/// A register of the state that is one value: what it holds, and whether the state does not yet.
#[derive(Clone, Copy, Default)]
pub struct Cached {
    pub value: Option<Value>,
    pub dirty: bool,
}

#[derive(Clone, Default)]
pub struct Known {
    pub gpr: [Cached; 32],
    /// The numbers that are known while the code is made.
    pub constant: [Option<u32>; 32],
    pub fpr: [[Half; 2]; 32],
    pub fpr_dirty: [[bool; 2]; 32],
    pub cr: [Option<Field>; 8],
    pub cr_dirty: [bool; 8],
    pub lr: Cached,
    pub ctr: Cached,
    /// The carry: 0 or 1, as 32 bits.
    pub ca: Cached,
}

pub fn trusted() -> MemFlagsData {
    MemFlagsData::trusted()
}

impl Emitter<'_, '_> {
    pub fn load_state(&mut self, ty: cranelift_codegen::ir::Type, offset: i32) -> Value {
        self.b.ins().load(ty, trusted(), self.cpu, offset)
    }

    pub fn store_state(&mut self, v: Value, offset: i32) {
        self.b.ins().store(trusted(), v, self.cpu, offset);
    }

    pub fn number(&mut self, v: u32) -> Value {
        self.b.ins().iconst(types::I32, i64::from(v))
    }

    pub fn gpr(&mut self, r: usize) -> Value {
        if let Some(v) = self.known.gpr[r].value {
            return v;
        }
        let v = self.load_state(types::I32, at::GPR + 4 * r as i32);
        self.known.gpr[r].value = Some(v);
        v
    }

    pub fn set_gpr(&mut self, r: usize, v: Value) {
        self.known.gpr[r] = Cached {
            value: Some(v),
            dirty: true,
        };
        self.known.constant[r] = None;
    }

    pub fn set_constant(&mut self, r: usize, v: u32) {
        let n = self.number(v);
        self.set_gpr(r, n);
        self.known.constant[r] = Some(v);
    }

    pub fn lr(&mut self) -> Value {
        if self.known.lr.value.is_none() {
            self.known.lr.value = Some(self.load_state(types::I32, at::LR));
        }
        self.known.lr.value.expect("just set")
    }

    pub fn set_lr(&mut self, v: Value) {
        self.known.lr = Cached {
            value: Some(v),
            dirty: true,
        };
    }

    pub fn ctr(&mut self) -> Value {
        if self.known.ctr.value.is_none() {
            self.known.ctr.value = Some(self.load_state(types::I32, at::CTR));
        }
        self.known.ctr.value.expect("just set")
    }

    pub fn set_ctr(&mut self, v: Value) {
        self.known.ctr = Cached {
            value: Some(v),
            dirty: true,
        };
    }

    pub fn ca(&mut self) -> Value {
        if self.known.ca.value.is_none() {
            let byte = self.load_state(types::I8, at::CA);
            self.known.ca.value = Some(self.b.ins().uextend(types::I32, byte));
        }
        self.known.ca.value.expect("just set")
    }

    /// `v`: 0 or 1, of 32 bits.
    pub fn set_ca(&mut self, v: Value) {
        self.known.ca = Cached {
            value: Some(v),
            dirty: true,
        };
    }

    /// Half `h` of a floating-point register as a double.
    pub fn double(&mut self, r: usize, h: usize) -> Value {
        let half = self.known.fpr[r][h];
        if let Some(v) = half.double {
            return v;
        }
        let v = match half.single {
            Some(s) => self.b.ins().fpromote(types::F64, s),
            None => self.load_state(types::F64, at::FPR + (16 * r + 8 * h) as i32),
        };
        self.known.fpr[r][h].double = Some(v);
        v
    }

    /// The same rounded to a single.
    pub fn single(&mut self, r: usize, h: usize) -> Value {
        match self.known.fpr[r][h].single {
            Some(v) => v,
            None => {
                let v = self.double(r, h);
                self.b.ins().fdemote(types::F32, v)
            }
        }
    }

    pub fn is_single(&self, r: usize, h: usize) -> bool {
        self.known.fpr[r][h].single.is_some()
    }

    pub fn set_half(&mut self, r: usize, h: usize, v: Half) {
        self.known.fpr[r][h] = v;
        self.known.fpr_dirty[r][h] = true;
    }

    /// A double result: the second half stays as it was.
    pub fn set_double(&mut self, r: usize, v: Value) {
        let double = Some(v);
        self.set_half(
            r,
            0,
            Half {
                double,
                single: None,
            },
        );
    }

    pub fn set_singles(&mut self, r: usize, v: [Value; 2]) {
        for (h, v) in v.into_iter().enumerate() {
            let single = Some(v);
            self.set_half(
                r,
                h,
                Half {
                    double: None,
                    single,
                },
            );
        }
    }

    pub fn set_field(&mut self, f: usize, v: Field) {
        self.known.cr[f] = Some(v);
        self.known.cr_dirty[f] = true;
    }

    fn summary_overflow(&mut self) -> Value {
        self.load_state(types::I8, at::SO)
    }

    /// A condition field as the state has it: a byte.
    pub fn field(&mut self, f: usize) -> Value {
        let known = match self.known.cr[f] {
            None => {
                let v = self.load_state(types::I8, at::CR + f as i32);
                self.known.cr[f] = Some(Field::Value(v));
                return v;
            }
            Some(known) => known,
        };
        let (less, greater, rest) = match known {
            Field::Value(v) => return v,
            Field::Signed(x, y) | Field::Unsigned(x, y) => {
                let (lt, gt) = if matches!(known, Field::Signed(..)) {
                    (IntCC::SignedLessThan, IntCC::SignedGreaterThan)
                } else {
                    (IntCC::UnsignedLessThan, IntCC::UnsignedGreaterThan)
                };
                let less = self.b.ins().icmp(lt, x, y);
                let greater = self.b.ins().icmp(gt, x, y);
                (
                    less,
                    greater,
                    self.b.ins().iconst(types::I8, i64::from(cr::EQ)),
                )
            }
            Field::Float(x, y) => {
                let less = self.b.ins().fcmp(FloatCC::LessThan, x, y);
                let greater = self.b.ins().fcmp(FloatCC::GreaterThan, x, y);
                let equal = self.b.ins().fcmp(FloatCC::Equal, x, y);
                let eq = self.b.ins().iconst(types::I8, i64::from(cr::EQ));
                let none = self.b.ins().iconst(types::I8, i64::from(cr::SO));
                (less, greater, self.b.ins().select(equal, eq, none))
            }
        };
        let gt = self.b.ins().iconst(types::I8, i64::from(cr::GT));
        let lt = self.b.ins().iconst(types::I8, i64::from(cr::LT));
        let v = self.b.ins().select(greater, gt, rest);
        let mut v = self.b.ins().select(less, lt, v);
        if !matches!(known, Field::Float(..)) {
            let so = self.summary_overflow();
            v = self.b.ins().bor(v, so);
        }
        v
    }

    /// Whether a bit of the condition register, counted from the top, is set: a value that is zero or not.
    pub fn condition_bit(&mut self, n: usize) -> Value {
        let (f, n) = (n >> 2, n & 3);
        match self.known.cr[f] {
            Some(known @ (Field::Signed(x, y) | Field::Unsigned(x, y))) if n < 3 => {
                let cc = match (n, known) {
                    (2, _) => IntCC::Equal,
                    (0, Field::Signed(..)) => IntCC::SignedLessThan,
                    (_, Field::Signed(..)) => IntCC::SignedGreaterThan,
                    (0, _) => IntCC::UnsignedLessThan,
                    _ => IntCC::UnsignedGreaterThan,
                };
                self.b.ins().icmp(cc, x, y)
            }
            Some(Field::Float(x, y)) => {
                let cc = [
                    FloatCC::LessThan,
                    FloatCC::GreaterThan,
                    FloatCC::Equal,
                    FloatCC::Unordered,
                ][n];
                self.b.ins().fcmp(cc, x, y)
            }
            _ => {
                let v = self.field(f);
                self.b.ins().band_imm_u(v, 8 >> n)
            }
        }
    }

    /// Bring the state up to date. What is known stays known, so the code may go on.
    pub fn flush(&mut self) {
        for r in 0..32 {
            let c = self.known.gpr[r];
            if let (Some(v), true) = (c.value, c.dirty) {
                self.store_state(v, at::GPR + 4 * r as i32);
                self.known.gpr[r].dirty = false;
            }
        }
        for r in 0..32 {
            for h in 0..2 {
                if self.known.fpr_dirty[r][h] {
                    let v = self.double(r, h);
                    self.store_state(v, at::FPR + (16 * r + 8 * h) as i32);
                    self.known.fpr_dirty[r][h] = false;
                }
            }
        }
        for f in 0..8 {
            if self.known.cr_dirty[f] {
                let v = self.field(f);
                self.store_state(v, at::CR + f as i32);
                self.known.cr_dirty[f] = false;
            }
        }
        if let (Some(v), true) = (self.known.lr.value, self.known.lr.dirty) {
            self.store_state(v, at::LR);
            self.known.lr.dirty = false;
        }
        if let (Some(v), true) = (self.known.ctr.value, self.known.ctr.dirty) {
            self.store_state(v, at::CTR);
            self.known.ctr.dirty = false;
        }
        if let (Some(v), true) = (self.known.ca.value, self.known.ca.dirty) {
            self.b.ins().istore8(trusted(), v, self.cpu, at::CA);
            self.known.ca.dirty = false;
        }
    }

    /// Nothing is known any more: the state was changed by others, or another block begins.
    pub fn forget(&mut self) {
        self.known = Known::default();
    }
}
