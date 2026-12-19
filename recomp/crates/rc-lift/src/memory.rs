// SPDX-License-Identifier: MIT
//! Loads and stores. An address in plain memory is accessed directly, every other one by the bus.

use crate::emit::Emitter;
use crate::state::{trusted, Half};
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, BlockArg, InstBuilder, MemFlagsData, Type, Value};
use rc_abi::{at, physical, spr, BLOCK, PHYSICAL, PIPE_ADDRESS, PIPE_SIZE, RAM_SIZE};
use rc_ppc::{Ins, Moves, Op};

/// An address: the value, and the number if it is known now.
#[derive(Clone, Copy)]
struct Address {
    v: Value,
    known: Option<u32>,
}

/// The guest's memory: unaligned accesses are fine.
fn guest() -> MemFlagsData {
    MemFlagsData::new().with_notrap()
}

fn integer(size: u32) -> Type {
    match size {
        1 => types::I8,
        2 => types::I16,
        4 => types::I32,
        _ => types::I64,
    }
}

impl Emitter<'_, '_> {
    pub fn memory(&mut self, i: Ins, op: Op, pc: u32) -> bool {
        if let Some(access) = op.access() {
            let addr = self.address(i, access.indexed, access.update);
            if access.store {
                let v = self.value_to_store(i.d(), access.moves);
                self.store(addr, access.moves.size(), v);
            } else {
                let v = self.load(addr, access.moves.size());
                self.loaded(i.d(), access.moves, v);
            }
            if access.update {
                self.update(i.a(), addr);
            }
            return true;
        }
        match op {
            Op::PsqL | Op::PsqLu | Op::PsqSt | Op::PsqStu => self.quantised(i, op, pc),
            Op::Lmw | Op::Stmw => self.multiple(i, op, pc),
            _ => return false,
        }
        true
    }

    fn address(&mut self, i: Ins, indexed: bool, update: bool) -> Address {
        let a = i.a();
        let base = if a == 0 && !update {
            Some(0)
        } else {
            self.known.constant[a]
        };
        let offset = if indexed {
            self.known.constant[i.b()]
        } else {
            Some(i.simm() as u32)
        };
        self.sum(a, base, offset, indexed.then(|| i.b()))
    }

    /// Register `a` (or a number) plus a number or register `b`.
    fn sum(
        &mut self,
        a: usize,
        base: Option<u32>,
        offset: Option<u32>,
        b: Option<usize>,
    ) -> Address {
        if let (Some(x), Some(y)) = (base, offset) {
            let known = x.wrapping_add(y);
            return Address {
                v: self.number(known),
                known: Some(known),
            };
        }
        let x = match base {
            Some(n) => self.number(n),
            None => self.gpr(a),
        };
        let v = match (offset, b) {
            (Some(0), _) => x,
            (Some(n), _) => self.b.ins().iadd_imm_s(x, i64::from(n as i32)),
            (None, b) => {
                let y = self.gpr(b.expect("an index register"));
                self.b.ins().iadd(x, y)
            }
        };
        Address { v, known: None }
    }

    fn update(&mut self, a: usize, addr: Address) {
        match addr.known {
            Some(n) => self.set_constant(a, n),
            None => self.set_gpr(a, addr.v),
        }
    }

    /// Whether the address is in plain memory (as far as it is not known now), and where that is in the host's.
    fn plain(&mut self, addr: Address) -> (Result<bool, Value>, Value) {
        if let Some(n) = addr.known {
            let n = rc_abi::physical(n);
            let at = self.b.ins().iadd_imm_s(self.ram, i64::from(n));
            return (Ok(n < RAM_SIZE), at);
        }
        let physical = self.b.ins().band_imm_u(addr.v, i64::from(PHYSICAL));
        let cc = IntCC::UnsignedLessThan;
        let plain = self.b.ins().icmp_imm_u(cc, physical, i64::from(RAM_SIZE));
        let offset = self.b.ins().uextend(types::I64, physical);
        (Err(plain), self.b.ins().iadd(self.ram, offset))
    }

    /// Two ways that meet again: `usual`, and `rare` away from it, each with what it gives.
    pub fn either(
        &mut self,
        condition: Value,
        types: &[Type],
        usual: impl FnOnce(&mut Self) -> Vec<Value>,
        rare: impl FnOnce(&mut Self) -> Vec<Value>,
    ) -> Vec<Value> {
        let (yes, no) = (self.b.create_block(), self.b.create_block());
        let on = self.b.create_block();
        for &t in types {
            self.b.append_block_param(on, t);
        }
        self.b.set_cold_block(no);
        self.b.ins().brif(condition, yes, &[], no, &[]);
        // What one of them makes is not there for the other, nor behind them.
        let known = self.known.clone();
        self.b.switch_to_block(yes);
        let v: Vec<BlockArg> = usual(self).into_iter().map(BlockArg::from).collect();
        self.b.ins().jump(on, &v);
        self.known = known.clone();
        self.b.switch_to_block(no);
        let v: Vec<BlockArg> = rare(self).into_iter().map(BlockArg::from).collect();
        self.b.ins().jump(on, &v);
        self.known = known;
        self.b.switch_to_block(on);
        self.b.block_params(on).to_vec()
    }

    /// `size` bytes as a number of as many, in the host's order.
    fn load_plain(&mut self, at: Value, offset: i32, size: u32) -> Value {
        let v = self.b.ins().load(integer(size), guest(), at, offset);
        if size == 1 {
            v
        } else {
            self.b.ins().bswap(v)
        }
    }

    fn store_plain(&mut self, at: Value, offset: i32, size: u32, v: Value) {
        let v = if size == 1 { v } else { self.b.ins().bswap(v) };
        self.b.ins().store(guest(), v, at, offset);
    }

    fn load_bus(&mut self, addr: Address, size: u32) -> Value {
        let v = self.call_read(addr.v, size);
        if size == 8 {
            v
        } else {
            self.b.ins().ireduce(integer(size), v)
        }
    }

    fn store_bus(&mut self, addr: Address, size: u32, v: Value) {
        let v = if size == 8 {
            v
        } else {
            self.b.ins().uextend(types::I64, v)
        };
        self.call_write(addr.v, size, v);
    }

    fn load(&mut self, addr: Address, size: u32) -> Value {
        let (plain, at) = self.plain(addr);
        match plain {
            Ok(true) => self.load_plain(at, 0, size),
            Ok(false) => self.load_bus(addr, size),
            Err(plain) => self.either(
                plain,
                &[integer(size)],
                |e| vec![e.load_plain(at, 0, size)],
                |e| vec![e.load_bus(addr, size)],
            )[0],
        }
    }

    /// Into the pipe to the graphics chip.
    fn store_pipe(&mut self, size: u32, v: Value) {
        let pipe = self.load_state(types::I64, at::PIPE);
        let count = self
            .b
            .ins()
            .load(types::I32, trusted(), pipe, at::PIPE_COUNT);
        let offset = self.b.ins().uextend(types::I64, count);
        let to = self.b.ins().iadd(pipe, offset);
        self.store_plain(to, at::PIPE_BYTES, size, v);
        let count = self.b.ins().iadd_imm_s(count, i64::from(size));
        self.b.ins().store(trusted(), count, pipe, at::PIPE_COUNT);
        let room = self
            .b
            .ins()
            .icmp_imm_u(IntCC::UnsignedLessThan, count, BLOCK as i64);
        let full = |e: &mut Self| {
            e.call_pipe();
            vec![]
        };
        self.either(room, &[], |_| vec![], full);
    }

    fn store(&mut self, addr: Address, size: u32, v: Value) {
        let pipe = PIPE_ADDRESS..PIPE_ADDRESS + PIPE_SIZE;
        if addr.known.is_some_and(|a| pipe.contains(&physical(a))) {
            return self.store_pipe(size, v);
        }
        let (plain, at) = self.plain(addr);
        match plain {
            Ok(true) => self.store_plain(at, 0, size, v),
            Ok(false) => self.store_bus(addr, size, v),
            Err(plain) => {
                let usual = |e: &mut Self| {
                    e.store_plain(at, 0, size, v);
                    vec![]
                };
                let rare = |e: &mut Self| {
                    e.store_bus(addr, size, v);
                    vec![]
                };
                self.either(plain, &[], usual, rare);
            }
        }
    }

    /// What is stored of register `r`, as a number of its size.
    fn value_to_store(&mut self, r: usize, moves: Moves) -> Value {
        match moves {
            Moves::Word => self.gpr(r),
            Moves::Half | Moves::Signed => {
                let v = self.gpr(r);
                self.b.ins().ireduce(types::I16, v)
            }
            Moves::Byte => {
                let v = self.gpr(r);
                self.b.ins().ireduce(types::I8, v)
            }
            Moves::WordReversed => {
                let v = self.gpr(r);
                self.b.ins().bswap(v)
            }
            Moves::HalfReversed => {
                let v = self.gpr(r);
                let v = self.b.ins().ireduce(types::I16, v);
                self.b.ins().bswap(v)
            }
            Moves::Single => {
                let v = self.single(r, 0);
                self.bits(types::I32, v)
            }
            Moves::Double => {
                let v = self.double(r, 0);
                self.bits(types::I64, v)
            }
            Moves::LowWord => {
                let v = self.double(r, 0);
                let v = self.bits(types::I64, v);
                self.b.ins().ireduce(types::I32, v)
            }
        }
    }

    fn loaded(&mut self, r: usize, moves: Moves, v: Value) {
        let v = match moves {
            Moves::Word | Moves::LowWord => v,
            Moves::Half | Moves::Byte => self.b.ins().uextend(types::I32, v),
            Moves::Signed => self.b.ins().sextend(types::I32, v),
            Moves::WordReversed => self.b.ins().bswap(v),
            Moves::HalfReversed => {
                let v = self.b.ins().bswap(v);
                self.b.ins().uextend(types::I32, v)
            }
            Moves::Single => {
                let v = self.bits(types::F32, v);
                return self.set_singles(r, [v, v]);
            }
            Moves::Double => {
                let v = self.bits(types::F64, v);
                return self.set_double(r, v);
            }
        };
        self.set_gpr(r, v);
    }

    /// The same bits as another type.
    pub fn bits(&mut self, t: Type, v: Value) -> Value {
        self.b.ins().bitcast(t, MemFlagsData::new(), v)
    }

    /// `psq_l` and `psq_st`: singles in plain memory are moved here, the other kinds of numbers by the interpreter.
    fn quantised(&mut self, i: Ins, op: Op, pc: u32) {
        let (one, gqr, offset) = i.quantised();
        let update = matches!(op, Op::PsqLu | Op::PsqStu);
        let store = matches!(op, Op::PsqSt | Op::PsqStu);
        let (d, a) = (i.d(), i.a());
        let base = if a == 0 && !update {
            Some(0)
        } else {
            self.known.constant[a]
        };
        let addr = self.sum(a, base, Some(offset as u32), None);
        let gqr = self.load_state(types::I32, at::SPR + 4 * (spr::GQR0 + gqr) as i32);
        // The kinds with bit 2 are the integers.
        let kind = if store { 4 } else { 4 << 16 };
        let kind = self.b.ins().band_imm_u(gqr, kind);
        let usual = self.b.ins().icmp_imm_s(IntCC::Equal, kind, 0);
        let size = if one { 4 } else { 8 };
        if store {
            let v = self.single(d, 0);
            let mut v = self.bits(types::I32, v);
            if !one {
                let w = self.single(d, 1);
                let w = self.bits(types::I32, w);
                // The first one at the top.
                let first = self.b.ins().uextend(types::I64, v);
                let first = self.b.ins().ishl_imm_u(first, 32);
                let w = self.b.ins().uextend(types::I64, w);
                v = self.b.ins().bor(first, w);
            }
            let here = |e: &mut Self| {
                e.store(addr, size, v);
                vec![]
            };
            let there = |e: &mut Self| {
                e.flush();
                e.call_interpreter(i, pc);
                vec![]
            };
            self.either(usual, &[], here, there);
        } else {
            let here = |e: &mut Self| {
                let v = e.load(addr, size);
                if one {
                    let first = e.bits(types::F32, v);
                    return vec![first, e.b.ins().f32const(1.0)];
                }
                let first = e.b.ins().ushr_imm_u(v, 32);
                [first, v]
                    .map(|w| {
                        let w = e.b.ins().ireduce(types::I32, w);
                        e.bits(types::F32, w)
                    })
                    .to_vec()
            };
            let there = |e: &mut Self| {
                e.flush();
                e.call_interpreter(i, pc);
                (0..2)
                    .map(|h| {
                        let v = e.load_state(types::F64, at::FPR + (16 * d + 8 * h) as i32);
                        e.b.ins().fdemote(types::F32, v)
                    })
                    .collect()
            };
            let v = self.either(usual, &[types::F32; 2], here, there);
            for (h, v) in v.into_iter().enumerate() {
                let single = Some(v);
                self.set_half(
                    d,
                    h,
                    Half {
                        double: None,
                        single,
                    },
                );
            }
        }
        if update {
            self.update(a, addr);
        }
    }

    /// `lmw` and `stmw`, whose words are all in plain memory if the first is (it has spare room at its end).
    fn multiple(&mut self, i: Ins, op: Op, pc: u32) {
        let addr = self.address(i, false, false);
        let (plain, at) = self.plain(addr);
        let registers = i.d()..32;
        let plain = match plain {
            Ok(false) => return self.interpret(i, pc),
            Ok(true) => None,
            Err(v) => Some(v),
        };
        let place = |r: usize| 4 * (r - i.d()) as i32;
        if op == Op::Stmw {
            let v: Vec<Value> = registers.clone().map(|r| self.gpr(r)).collect();
            let here = |e: &mut Self| {
                for (r, &v) in registers.clone().zip(&v) {
                    e.store_plain(at, place(r), 4, v);
                }
                vec![]
            };
            match plain {
                None => {
                    here(self);
                }
                Some(plain) => {
                    let there = |e: &mut Self| {
                        e.flush();
                        e.call_interpreter(i, pc);
                        vec![]
                    };
                    self.either(plain, &[], here, there);
                }
            }
            return;
        }
        let here = |e: &mut Self| -> Vec<Value> {
            let words = registers.clone();
            words.map(|r| e.load_plain(at, place(r), 4)).collect()
        };
        let v = match plain {
            None => here(self),
            Some(plain) => {
                let there = |e: &mut Self| {
                    e.flush();
                    e.call_interpreter(i, pc);
                    let words = registers.clone();
                    words
                        .map(|r| e.load_state(types::I32, at::GPR + 4 * r as i32))
                        .collect()
                };
                let kinds = vec![types::I32; registers.len()];
                self.either(plain, &kinds, here, there)
            }
        };
        for (r, v) in registers.zip(v) {
            self.set_gpr(r, v);
        }
    }
}
