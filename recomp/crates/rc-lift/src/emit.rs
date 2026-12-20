// SPDX-License-Identifier: MIT
//! A function's blocks, its branches, and the integer instructions.

use crate::state::{trusted, Field, Known};
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{
    types, AbiParam, Block, ExtFuncData, ExternalName, FuncRef, Inst, InstBuilder, SigRef,
    Signature, UserExternalName, Value,
};
use cranelift_codegen::isa::CallConv;
use cranelift_frontend::{FunctionBuilder, Switch};
use rc_abi::{asks, at, msr, spr};
use rc_discover::{flow, Function};
use rc_ppc::{Ins, Op};
use std::collections::{BTreeSet, HashMap};

pub struct Emitter<'a, 'b> {
    pub b: &'a mut FunctionBuilder<'b>,
    pub cpu: Value,
    pub ram: Value,
    pub known: Known,
    function: &'a Function,
    blocks: HashMap<u32, Block>,
    signatures: Signatures,
    /// What is known of the registers where each block begins ([`constants`]).
    constants: HashMap<u32, Constants>,
    /// The block that is made only waits ([`waits`]).
    waits: bool,
    chain: Option<Chain<'a>>,
}

/// Functions call each other where they can (WebAssembly's), as the dispatcher would. A guest's call still is none of the
/// host's in one way: who called looks whether it was come back to, and if not, all of them go back to the dispatcher.
#[derive(Clone, Copy)]
pub struct Chain<'a> {
    /// The physical addresses the table of functions has.
    pub first: u32,
    pub end: u32,
    /// The numbers of the functions by their entries: those that may be called without the table.
    pub numbers: &'a HashMap<u32, u32>,
    /// The number of the first one that only calls a helper ([`HELPERS`]).
    pub helpers: u32,
}

/// Where the state has the helpers that are functions of their own there: they are called at every access to memory, in a way
/// that is hardly ever gone, so there must not be much of it.
pub const HELPERS: [i32; 4] = [at::READ, at::WRITE, at::PIPE_FULL, at::INTERPRET];

/// A function to go to: one whose number is known, or one from the table.
enum Next {
    Known(FuncRef),
    Found(Value),
}

/// Of the helpers.
struct Signatures {
    read: SigRef,
    write: SigRef,
    pipe: SigRef,
    fused: SigRef,
    interpret: SigRef,
    lifted: SigRef,
}

type Constants = [Option<u32>; 32];

pub fn function<'a>(
    b: &mut FunctionBuilder<'_>,
    f: &'a Function,
    word: &dyn Fn(u32) -> u32,
    convention: CallConv,
    chain: Option<Chain<'a>>,
) {
    let mut signature = |params: &[_], returns: &[_]| {
        let mut s = Signature::new(convention);
        s.params.extend(params.iter().map(|&t| AbiParam::new(t)));
        s.returns.extend(returns.iter().map(|&t| AbiParam::new(t)));
        b.import_signature(s)
    };
    use types::{F64, I32, I64};
    let signatures = Signatures {
        read: signature(&[I64, I32, I32], &[I64]),
        write: signature(&[I64, I32, I32, I64], &[]),
        pipe: signature(&[I64], &[]),
        fused: signature(&[F64; 3], &[F64]),
        interpret: signature(&[I64, I32], &[]),
        lifted: signature(&[I64, I64], &[]),
    };
    // Where blocks begin: at the entries, where branches go, and behind them.
    let mut leaders: BTreeSet<u32> = f.entries.iter().copied().collect();
    for pc in (f.start..f.end).step_by(4) {
        if let Some(flow) = flow(word(pc), pc) {
            leaders.extend(flow.target.filter(|t| (f.start..f.end).contains(t)));
            leaders.insert(pc + 4);
        }
    }
    leaders.remove(&f.end);
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let params = b.block_params(entry);
    let (cpu, ram) = (params[0], params[1]);
    let blocks = leaders.iter().map(|&pc| (pc, b.create_block())).collect();
    let mut e = Emitter {
        b,
        cpu,
        ram,
        known: Known::default(),
        function: f,
        blocks,
        signatures,
        constants: constants(f, &leaders, word),
        waits: false,
        chain,
    };
    e.enter();
    let mut leaders = leaders.into_iter().peekable();
    while let Some(start) = leaders.next() {
        let end = leaders.peek().copied().unwrap_or(f.end);
        e.block(start, end, word);
    }
}

/// The registers whose numbers are known where a block begins: every way to it has the same one. Nothing is
/// known where the function is entered, but for the places where it only goes on after an interruption, which
/// changes nothing.
fn constants(
    f: &Function,
    leaders: &BTreeSet<u32>,
    word: &dyn Fn(u32) -> u32,
) -> HashMap<u32, Constants> {
    let mut known: HashMap<u32, Constants> = HashMap::new();
    let entered = f
        .entries
        .iter()
        .filter(|e| f.loops.binary_search(e).is_err());
    known.extend(entered.map(|&e| (e, [None; 32])));
    let mut waiting: Vec<u32> = known.keys().copied().collect();
    waiting.sort_unstable();
    while let Some(start) = waiting.pop() {
        let mut c = known[&start];
        let mut pc = start;
        let mut next = Vec::new();
        loop {
            let w = word(pc);
            let after = pc + 4;
            if let Some(flow) = flow(w, pc) {
                // (Behind a call the function is entered anew.)
                if !flow.call {
                    next.extend(flow.target);
                    if flow.falls {
                        next.push(after);
                    }
                }
                break;
            }
            let i = Ins(w);
            let base = |r: usize| if r == 0 { Some(0) } else { c[r] };
            let made = match i.op() {
                Op::Addi => Some((i.d(), base(i.a()).map(|v| v.wrapping_add(i.simm() as u32)))),
                Op::Addis => Some((i.d(), base(i.a()).map(|v| v.wrapping_add(i.uimm() << 16)))),
                Op::Ori => Some((i.a(), c[i.d()].map(|v| v | i.uimm()))),
                _ => None,
            };
            if let Some((r, v)) = made {
                c[r] = v;
            } else {
                let writes = i.writes();
                for (r, v) in c.iter_mut().enumerate() {
                    if writes >> r & 1 != 0 {
                        *v = None;
                    }
                }
            }
            pc = after;
            if pc >= f.end || leaders.contains(&pc) {
                next.push(pc);
                break;
            }
        }
        for to in next.into_iter().filter(|t| (f.start..f.end).contains(t)) {
            let same = match known.get_mut(&to) {
                None => {
                    known.insert(to, c);
                    false
                }
                Some(there) => {
                    let before = *there;
                    for (t, v) in there.iter_mut().zip(&c) {
                        if t != v {
                            *t = None;
                        }
                    }
                    before == *there
                }
            };
            if !same {
                waiting.push(to);
            }
        }
    }
    known
}

/// Whether a block (its instructions, its address, its last one's) goes back to itself until something it
/// reads in memory is changed by others: it only loads and compares, and no turn depends on the one before.
fn waits(words: impl Iterator<Item = u32>, start: u32, last: u32) -> bool {
    use Op::*;
    let (mut read, mut written) = (0u32, 0u32);
    for word in words {
        let i = Ins(word);
        let (d, a, b) = (1 << i.d(), 1 << i.a(), 1 << i.b());
        // Register 0 as a base is none.
        let base = if i.a() == 0 { 0 } else { a };
        let op = i.op();
        let (reads, writes) = match op {
            B if !i.lk() => return i.target(last) == start && read & written == 0,
            // (One that counts does end.)
            Bc if !i.lk() && i.bo() & 4 != 0 => {
                return i.conditional_target(last) == start && read & written == 0;
            }
            Lwz | Lbz | Lhz | Lha => (base, d),
            Addi | Addis => (base, d),
            Cmpi | Cmpli => (a, 0),
            Cmp | Cmpl => (a | b, 0),
            Rlwinm | Andi | Andis | Extsh | Extsb | Ori | Cntlzw => (d, a),
            Or | And | Xor => (d | b, a),
            _ => return false,
        };
        // What was written in this turn already is not from the one before.
        read |= reads & !written;
        written |= writes;
    }
    false
}

impl Emitter<'_, '_> {
    /// To the entry `cpu.pc` names.
    fn enter(&mut self) {
        let f = self.function;
        if let [only] = f.entries[..] {
            let to = self.blocks[&only];
            self.b.ins().jump(to, &[]);
            return;
        }
        let pc = self.load_state(types::I32, at::PC);
        let mut switch = Switch::new();
        for e in &f.entries {
            switch.set_entry(u128::from(*e), self.blocks[e]);
        }
        // The dispatcher only comes for the entries: whatever else is here would be its mistake.
        let wrong = self.b.create_block();
        self.b.set_cold_block(wrong);
        switch.emit(self.b, pc, wrong);
        self.b.switch_to_block(wrong);
        self.b
            .ins()
            .trap(cranelift_codegen::ir::TrapCode::unwrap_user(1));
    }

    fn block(&mut self, start: u32, end: u32, word_at: &dyn Fn(u32) -> u32) {
        let block = self.blocks[&start];
        self.b.switch_to_block(block);
        self.forget();
        if let Some(c) = self.constants.get(&start) {
            self.known.constant = *c;
        }
        let floats = (start..end).step_by(4).map(word_at);
        if let Some(first) = floats.map(Ins).find(|i| i.is_float()) {
            // (Else the unit is on: `rc_discover` made sure.)
            if self.function.entries.binary_search(&start).is_ok() {
                self.need_float(first, start);
            }
        }
        let cycles = self.load_state(types::I64, at::CYCLES);
        let left = self
            .b
            .ins()
            .iadd_imm_s(cycles, -i64::from((end - start) / 4));
        self.store_state(left, at::CYCLES);
        for pc in (start..end).step_by(4) {
            let word = word_at(pc);
            if flow(word, pc).is_some() {
                // (It is the block's last one.)
                self.waits = waits((start..end).step_by(4).map(word_at), start, pc);
                return self.leave(Ins(word), pc);
            }
            self.instruction(Ins(word), pc);
        }
        self.flush();
        self.go(end, end - 4);
    }

    /// Where the floating-point unit is off, the block is not begun: the interpreter makes the exception, after
    /// which it is.
    fn need_float(&mut self, first: Ins, start: u32) {
        let msr = self.load_state(types::I32, at::MSR);
        let on = self.b.ins().band_imm_u(msr, i64::from(msr::FP));
        let (stop, go) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(stop);
        self.b.ins().brif(on, go, &[], stop, &[]);
        self.b.switch_to_block(stop);
        self.call_interpreter(first, start);
        self.b.ins().return_(&[]);
        self.b.switch_to_block(go);
    }

    /// Go on at an address that is known, from the instruction at `pc`. The state is up to date.
    fn go(&mut self, to: u32, pc: u32) {
        match self.blocks.get(&to) {
            Some(&block) if to > pc => {
                self.b.ins().jump(block, &[]);
            }
            Some(&block) => {
                if self.waits {
                    // The dispatcher knows whether anything can change before something is due.
                    let call = self.number(asks::WAITING);
                    self.store_state(call, at::ASKS);
                    let to = self.number(to);
                    return self.exit(to);
                }
                // A loop: the devices must get their turn.
                let left = self.load_state(types::I64, at::CYCLES);
                let due = self
                    .b
                    .ins()
                    .icmp_imm_s(IntCC::SignedLessThanOrEqual, left, 0);
                let leave = self.b.create_block();
                self.b.set_cold_block(leave);
                self.b.ins().brif(due, leave, &[], block, &[]);
                self.b.switch_to_block(leave);
                let to = self.number(to);
                self.exit(to);
            }
            None => {
                let v = self.number(to);
                self.onward(v, Some(to));
            }
        }
    }

    /// Back to the dispatcher, to go on at `to`. The state is up to date.
    fn exit(&mut self, to: Value) {
        self.store_state(to, at::PC);
        self.b.ins().return_(&[]);
    }

    /// To another function, for good: by the dispatcher, or without it if nothing is due. The state is up to date.
    fn onward(&mut self, to: Value, known: Option<u32>) {
        self.store_state(to, at::PC);
        if let Some(function) = self.next_function(to, known) {
            let args = [self.cpu, self.ram];
            match function {
                Next::Known(f) => self.b.ins().return_call(f, &args),
                Next::Found(f) => {
                    let of = self.signatures.lifted;
                    self.b.ins().return_call_indirect(of, f, &args)
                }
            };
            return;
        }
        self.b.ins().return_(&[]);
    }

    /// Call another function, and go on at `next`, which is here, if it was come back to. The state is up to date.
    fn call(&mut self, to: Value, known: Option<u32>, next: u32) {
        let there = self.blocks.get(&next).copied();
        let (Some(_), Some(there)) = (self.chain, there) else {
            return self.onward(to, known);
        };
        self.store_state(to, at::PC);
        if let Some(function) = self.next_function(to, known) {
            let args = [self.cpu, self.ram];
            match function {
                Next::Known(f) => self.b.ins().call(f, &args),
                Next::Found(f) => {
                    let of = self.signatures.lifted;
                    self.b.ins().call_indirect(of, f, &args)
                }
            };
            let at = self.load_state(types::I32, at::PC);
            let back = self
                .b
                .ins()
                .icmp_imm_s(IntCC::Equal, at, i64::from(next as i32));
            let on = self.nothing_due();
            let both = self.b.ins().band(back, on);
            let elsewhere = self.b.create_block();
            self.b.set_cold_block(elsewhere);
            self.b.ins().brif(both, there, &[], elsewhere, &[]);
            self.b.switch_to_block(elsewhere);
        }
        self.b.ins().return_(&[]);
    }

    fn nothing_due(&mut self) -> Value {
        let left = self.load_state(types::I64, at::CYCLES);
        let cc = IntCC::SignedGreaterThan;
        self.b.ins().icmp_imm_s(cc, left, 0)
    }

    /// The function at an address, if nothing is due and there is one; else back to the dispatcher. None: there never is.
    fn next_function(&mut self, to: Value, known: Option<u32>) -> Option<Next> {
        let chain = self.chain?;
        let on = self.nothing_due();
        let back = self.b.create_block();
        self.b.set_cold_block(back);
        let go = self.b.create_block();
        let number = known.and_then(|k| chain.numbers.get(&k));
        let next = if let Some(&number) = number {
            self.b.ins().brif(on, go, &[], back, &[]);
            Next::Known(self.named(number, self.signatures.lifted))
        } else {
            let physical = self.b.ins().band_imm_u(to, i64::from(rc_abi::PHYSICAL));
            let first = self.number(chain.first);
            let at = self.b.ins().isub(physical, first);
            let cc = IntCC::UnsignedLessThan;
            let size = i64::from(chain.end - chain.first);
            let there = self.b.ins().icmp_imm_u(cc, at, size);
            let both = self.b.ins().band(on, there);
            let look = self.b.create_block();
            self.b.ins().brif(both, look, &[], back, &[]);
            self.b.switch_to_block(look);
            // (A word for each address, as the instructions are: the same distance.)
            let table = self.load_state(types::I64, at::FUNCTIONS);
            let at = self.b.ins().uextend(types::I64, at);
            let place = self.b.ins().iadd(table, at);
            let function = self.b.ins().load(types::I32, trusted(), place, 0);
            self.b.ins().brif(function, go, &[], back, &[]);
            self.b.switch_to_block(go);
            Next::Found(self.b.ins().uextend(types::I64, function))
        };
        self.b.switch_to_block(back);
        self.b.ins().return_(&[]);
        self.b.switch_to_block(go);
        Some(next)
    }

    /// The instruction that ends a block.
    fn leave(&mut self, i: Ins, pc: u32) {
        let next = pc + 4;
        if i.op() == Op::Mtmsr {
            return self.allow(i, next);
        }
        let (target, conditional) = match i.op() {
            Op::B => (Some(i.target(pc)), false),
            Op::Bc => (Some(i.conditional_target(pc)), true),
            Op::Bclr | Op::Bcctr => (None, true),
            _ => {
                self.interpret(i, pc);
                self.b.ins().return_(&[]);
                return;
            }
        };
        let to = if target.is_some() {
            None
        } else {
            let to = if i.op() == Op::Bclr {
                self.lr()
            } else {
                self.ctr()
            };
            Some(self.b.ins().band_imm_u(to, 0xffff_fffc))
        };
        let condition = if conditional { self.condition(i) } else { None };
        if i.lk() {
            let next = self.number(next);
            self.set_lr(next);
        }
        self.flush();
        if let Some(c) = condition {
            let taken = self.b.create_block();
            let not = self.b.create_block();
            self.b.ins().brif(c, taken, &[], not, &[]);
            self.b.switch_to_block(not);
            self.go(next, pc);
            self.b.switch_to_block(taken);
        }
        match (target, to) {
            // (A call always leaves: what is called comes back through the dispatcher.)
            (Some(t), _) if !i.lk() => self.go(t, pc),
            (Some(t), _) => {
                let v = self.number(t);
                self.call(v, Some(t), next);
            }
            (None, to) => {
                let to = to.expect("one of the two");
                if i.lk() {
                    self.call(to, None, next);
                } else if i.op() == Op::Bclr {
                    // (Most often back to who called: that one looks.)
                    self.exit(to);
                } else {
                    self.onward(to, None);
                }
            }
        }
    }

    /// `mtmsr`: if it allows an exception that waits already, the dispatcher has to see to it.
    fn allow(&mut self, i: Ins, next: u32) {
        let v = self.gpr(i.d());
        self.store_state(v, at::MSR);
        self.flush();
        let pending = self.load_state(types::I32, at::PENDING);
        let allowed = self.b.ins().band_imm_u(v, i64::from(msr::EE));
        let nothing = self.number(0);
        let due = self.b.ins().select(pending, allowed, nothing);
        let (stop, on) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(stop);
        self.b.ins().brif(due, stop, &[], on, &[]);
        self.b.switch_to_block(stop);
        // (The cycles must stay as they are: they say what time it is.)
        let call = self.number(asks::EXCEPTION);
        self.store_state(call, at::ASKS);
        let to = self.number(next);
        self.exit(to);
        self.b.switch_to_block(on);
        self.go(next, next - 4);
    }

    /// Whether a conditional branch is taken; none: always.
    fn condition(&mut self, i: Ins) -> Option<Value> {
        let bo = i.bo();
        let counted = (bo & 4 == 0).then(|| {
            let ctr = self.ctr();
            let ctr = self.b.ins().iadd_imm_s(ctr, -1);
            self.set_ctr(ctr);
            let cc = if bo & 2 != 0 {
                IntCC::Equal
            } else {
                IntCC::NotEqual
            };
            self.b.ins().icmp_imm_s(cc, ctr, 0)
        });
        let holds = (bo & 16 == 0).then(|| {
            let bit = self.condition_bit(i.bi());
            let cc = if bo & 8 != 0 {
                IntCC::NotEqual
            } else {
                IntCC::Equal
            };
            self.b.ins().icmp_imm_s(cc, bit, 0)
        });
        match (counted, holds) {
            (Some(x), Some(y)) => Some(self.b.ins().band(x, y)),
            (x, y) => x.or(y),
        }
    }

    /// Call one of the helpers.
    fn help(&mut self, offset: i32, signature: SigRef, args: &[Value]) -> Inst {
        let place = HELPERS.iter().position(|&h| h == offset);
        if let (Some(chain), Some(place)) = (self.chain, place) {
            let f = self.named(chain.helpers + place as u32, signature);
            return self.b.ins().call(f, args);
        }
        let table = self.load_state(types::I64, at::HELPERS);
        let f = self.b.ins().load(types::I64, trusted(), table, offset);
        self.b.ins().call_indirect(signature, f, args)
    }

    /// The function of this number.
    fn named(&mut self, number: u32, signature: SigRef) -> FuncRef {
        let name = UserExternalName::new(0, number);
        let name = self.b.func.declare_imported_user_function(name);
        self.b.import_function(ExtFuncData {
            name: ExternalName::user(name),
            signature,
            colocated: true,
            patchable: false,
        })
    }

    /// Let the interpreter do it. Afterwards nothing is known.
    pub fn interpret(&mut self, i: Ins, pc: u32) {
        self.flush();
        self.call_interpreter(i, pc);
        self.forget();
    }

    /// The same when the state is up to date.
    pub fn call_interpreter(&mut self, i: Ins, pc: u32) {
        let pc = self.number(pc);
        self.store_state(pc, at::PC);
        let word = self.number(i.0);
        let args = [self.cpu, word];
        self.help(at::INTERPRET, self.signatures.interpret, &args);
    }

    pub fn call_read(&mut self, addr: Value, size: u32) -> Value {
        let size = self.number(size);
        let args = [self.cpu, addr, size];
        let call = self.help(at::READ, self.signatures.read, &args);
        self.b.inst_results(call)[0]
    }

    pub fn call_write(&mut self, addr: Value, size: u32, v: Value) {
        let size = self.number(size);
        let args = [self.cpu, addr, size, v];
        self.help(at::WRITE, self.signatures.write, &args);
    }

    pub fn call_pipe(&mut self) {
        let args = [self.cpu];
        self.help(at::PIPE_FULL, self.signatures.pipe, &args);
    }

    /// `x * y + z` of doubles, rounded once.
    pub fn call_fused(&mut self, args: [Value; 3]) -> Value {
        let call = self.help(at::FUSED, self.signatures.fused, &args);
        self.b.inst_results(call)[0]
    }

    fn instruction(&mut self, i: Ins, pc: u32) {
        let op = i.op();
        if self.memory(i, op, pc) || self.float(i, op) || self.integer(i, op) {
            return;
        }
        self.interpret(i, pc);
    }

    /// `x + y + more`, the carry kept.
    fn carry(&mut self, x: Value, y: Value, more: Option<Value>) -> Value {
        let x = self.b.ins().uextend(types::I64, x);
        let y = self.b.ins().uextend(types::I64, y);
        let mut sum = self.b.ins().iadd(x, y);
        if let Some(m) = more {
            let m = self.b.ins().uextend(types::I64, m);
            sum = self.b.ins().iadd(sum, m);
        }
        let ca = self.b.ins().ushr_imm_u(sum, 32);
        let ca = self.b.ins().ireduce(types::I32, ca);
        self.set_ca(ca);
        self.b.ins().ireduce(types::I32, sum)
    }

    fn compare_with_zero(&mut self, v: Value) {
        let zero = self.number(0);
        self.set_field(0, Field::Signed(v, zero));
    }

    fn integer(&mut self, i: Ins, op: Op) -> bool {
        use Op::*;
        let (d, a, b) = (i.d(), i.a(), i.b());
        match op {
            // No caches here, and one processor.
            Dcbst | Dcbf | Dcbtst | Dcbt | Dcbi | Icbi | Isync | Sync | Eieio | Tlbie | Tlbsync => {
            }
            Addi | Addis => {
                let n = if op == Addi {
                    i.simm() as u32
                } else {
                    i.uimm() << 16
                };
                let base = if a == 0 {
                    Some(0)
                } else {
                    self.known.constant[a]
                };
                if let Some(base) = base {
                    self.set_constant(d, base.wrapping_add(n));
                } else {
                    let base = self.gpr(a);
                    let v = self.b.ins().iadd_imm_s(base, i64::from(n as i32));
                    self.set_gpr(d, v);
                }
            }
            Ori | Oris | Xori | Xoris => {
                let n = if matches!(op, Ori | Xori) {
                    i.uimm()
                } else {
                    i.uimm() << 16
                };
                let or = matches!(op, Ori | Oris);
                if let Some(c) = self.known.constant[d] {
                    self.set_constant(a, if or { c | n } else { c ^ n });
                } else {
                    let s = self.gpr(d);
                    let v = match (n, or) {
                        (0, _) => s,
                        (n, true) => self.b.ins().bor_imm_u(s, i64::from(n)),
                        (n, false) => self.b.ins().bxor_imm_u(s, i64::from(n)),
                    };
                    self.set_gpr(a, v);
                }
            }
            Andi | Andis => {
                let n = if op == Andi { i.uimm() } else { i.uimm() << 16 };
                let s = self.gpr(d);
                let v = self.b.ins().band_imm_u(s, i64::from(n));
                self.set_gpr(a, v);
                self.compare_with_zero(v);
            }
            Mulli => {
                let x = self.gpr(a);
                let v = self.b.ins().imul_imm_s(x, i64::from(i.simm()));
                self.set_gpr(d, v);
            }
            Subfic | Addic | AddicRc => {
                let x = self.gpr(a);
                let n = self.number(i.simm() as u32);
                let v = if op == Subfic {
                    self.subtract_with_carry(x, n)
                } else {
                    self.carry(x, n, None)
                };
                self.set_gpr(d, v);
                if op == AddicRc {
                    self.compare_with_zero(v);
                }
            }
            Cmpi | Cmpli | Cmp | Cmpl => {
                let x = self.gpr(a);
                let field = match op {
                    Cmpi => Field::Signed(x, self.number(i.simm() as u32)),
                    Cmpli => Field::Unsigned(x, self.number(i.uimm())),
                    Cmp => Field::Signed(x, self.gpr(b)),
                    _ => Field::Unsigned(x, self.gpr(b)),
                };
                self.set_field(i.crfd(), field);
            }
            Mcrf => {
                let v = self.field(i.crfs());
                self.set_field(i.crfd(), Field::Value(v));
            }
            Crand | Crandc | Creqv | Crnand | Crnor | Cror | Crorc | Crxor => self.logic(i, op),
            Mfmsr => {
                let v = self.load_state(types::I32, at::MSR);
                self.set_gpr(d, v);
            }
            Mfspr => {
                let v = match i.spr() {
                    spr::LR => self.lr(),
                    spr::CTR => self.ctr(),
                    _ => return false,
                };
                self.set_gpr(d, v);
            }
            Mtspr => {
                let n = i.spr();
                if n != spr::LR && n != spr::CTR {
                    return false;
                }
                let v = self.gpr(d);
                if n == spr::LR {
                    self.set_lr(v);
                } else {
                    self.set_ctr(v);
                }
            }
            _ => {
                let Some((to, v)) = self.arithmetic(i, op) else {
                    return false;
                };
                self.set_gpr(to, v);
                if i.rc() {
                    self.compare_with_zero(v);
                }
            }
        }
        true
    }

    fn subtract_with_carry(&mut self, x: Value, y: Value) -> Value {
        let ca = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, y, x);
        let ca = self.b.ins().uextend(types::I32, ca);
        self.set_ca(ca);
        self.b.ins().isub(y, x)
    }

    /// The logic of the condition register's bits.
    fn logic(&mut self, i: Ins, op: Op) {
        use Op::*;
        let (d, a, b) = (i.d(), i.a(), i.b());
        let v = if a == b && matches!(op, Crxor | Creqv) {
            // Clear and set.
            self.b.ins().iconst(types::I8, i64::from(op == Creqv))
        } else {
            let mut truth = |n| {
                let v = self.condition_bit(n);
                self.b.ins().icmp_imm_s(IntCC::NotEqual, v, 0)
            };
            let (x, y) = (truth(a), truth(b));
            let ins = self.b.ins();
            let (v, not) = match op {
                Crand => (ins.band(x, y), false),
                Crnand => (ins.band(x, y), true),
                Cror => (ins.bor(x, y), false),
                Crnor => (ins.bor(x, y), true),
                Crxor => (ins.bxor(x, y), false),
                Creqv => (ins.bxor(x, y), true),
                Crandc | Crorc => {
                    let y = ins.bxor_imm_u(y, 1);
                    let ins = self.b.ins();
                    let v = if op == Crandc {
                        ins.band(x, y)
                    } else {
                        ins.bor(x, y)
                    };
                    (v, false)
                }
                _ => unreachable!("the caller asked"),
            };
            if not {
                self.b.ins().bxor_imm_u(v, 1)
            } else {
                v
            }
        };
        let place = 3 - (d & 3) as i64;
        let field = self.field(d >> 2);
        let rest = self.b.ins().band_imm_u(field, 15 & !(1 << place));
        let v = self.b.ins().ishl_imm_u(v, place);
        let v = self.b.ins().bor(rest, v);
        self.set_field(d >> 2, Field::Value(v));
    }

    /// The instructions with a result that may be compared with zero: (its register, the result).
    fn arithmetic(&mut self, i: Ins, op: Op) -> Option<(usize, Value)> {
        use Op::*;
        let (d, a, b) = (i.d(), i.a(), i.b());
        let to_d = matches!(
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
        if to_d && i.oe() {
            return None;
        }
        if to_d || matches!(op, Mulhw | Mulhwu) {
            let x = self.gpr(a);
            // (The others have no third register, and their field for it is 0.)
            let y = self.gpr(b);
            let v = match op {
                Add => self.b.ins().iadd(x, y),
                Subf => self.b.ins().isub(y, x),
                Neg => self.b.ins().ineg(x),
                Mullw => self.b.ins().imul(x, y),
                Mulhw => self.b.ins().smulhi(x, y),
                Mulhwu => self.b.ins().umulhi(x, y),
                Addc => self.carry(x, y, None),
                Subfc => self.subtract_with_carry(x, y),
                Divwu => {
                    let one = self.number(1);
                    let zero = self.number(0);
                    let safe = self.b.ins().select(y, y, one);
                    let q = self.b.ins().udiv(x, safe);
                    self.b.ins().select(y, q, zero)
                }
                Divw => self.divide(x, y),
                _ => {
                    let ca = self.ca();
                    let x = if matches!(op, Subfe | Subfze | Subfme) {
                        self.b.ins().bnot(x)
                    } else {
                        x
                    };
                    let y = match op {
                        Adde | Subfe => y,
                        Addze | Subfze => self.number(0),
                        _ => self.number(u32::MAX),
                    };
                    self.carry(x, y, Some(ca))
                }
            };
            return Some((d, v));
        }
        let s = self.gpr(d);
        let v = match op {
            Rlwinm | Rlwimi | Rlwnm => {
                let turned = if op == Rlwnm {
                    let by = self.gpr(b);
                    self.b.ins().rotl(s, by)
                } else if i.sh() == 0 {
                    s
                } else {
                    self.b.ins().rotl_imm_u(s, i.sh() as i64)
                };
                let mask = i.mask();
                let v = match mask {
                    u32::MAX => turned,
                    m => self.b.ins().band_imm_u(turned, i64::from(m)),
                };
                if op == Rlwimi {
                    let old = self.gpr(a);
                    let old = self.b.ins().band_imm_u(old, i64::from(!mask));
                    self.b.ins().bor(old, v)
                } else {
                    v
                }
            }
            Cntlzw => self.b.ins().clz(s),
            Extsh => {
                let v = self.b.ins().ireduce(types::I16, s);
                self.b.ins().sextend(types::I32, v)
            }
            Extsb => {
                let v = self.b.ins().ireduce(types::I8, s);
                self.b.ins().sextend(types::I32, v)
            }
            Or if d == b => s,
            And | Andc | Or | Orc | Xor | Nor | Nand | Eqv => {
                let y = self.gpr(b);
                let ins = self.b.ins();
                match op {
                    And => ins.band(s, y),
                    Andc => ins.band_not(s, y),
                    Or => ins.bor(s, y),
                    Orc => ins.bor_not(s, y),
                    Xor => ins.bxor(s, y),
                    Nor => {
                        let v = ins.bor(s, y);
                        self.b.ins().bnot(v)
                    }
                    Nand => {
                        let v = ins.band(s, y);
                        self.b.ins().bnot(v)
                    }
                    _ => ins.bxor_not(s, y),
                }
            }
            Slw | Srw | Sraw => {
                // In 64 bits a shift by up to 63 is what it says.
                let by = self.gpr(b);
                let by = self.b.ins().band_imm_u(by, 63);
                let v = match op {
                    Slw | Srw => {
                        let wide = self.b.ins().uextend(types::I64, s);
                        if op == Slw {
                            self.b.ins().ishl(wide, by)
                        } else {
                            self.b.ins().ushr(wide, by)
                        }
                    }
                    _ => {
                        let one = self.b.ins().iconst(types::I64, 1);
                        let lost = self.b.ins().ishl(one, by);
                        let lost = self.b.ins().iadd_imm_s(lost, -1);
                        self.shift_signed(s, by, lost)
                    }
                };
                self.b.ins().ireduce(types::I32, v)
            }
            Srawi => {
                let by = i.sh() as u32;
                let lost = self.b.ins().iconst(types::I64, (1i64 << by) - 1);
                let by = self.number(by);
                let v = self.shift_signed(s, by, lost);
                self.b.ins().ireduce(types::I32, v)
            }
            _ => return None,
        };
        Some((a, v))
    }

    /// Shift `s` right by `by`, filled with its sign. The carry: it is negative and ones of `lost` fell out.
    fn shift_signed(&mut self, s: Value, by: Value, lost: Value) -> Value {
        let wide = self.b.ins().sextend(types::I64, s);
        let fell = self.b.ins().band(wide, lost);
        let fell = self.b.ins().icmp_imm_s(IntCC::NotEqual, fell, 0);
        let negative = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, s, 0);
        let ca = self.b.ins().band(fell, negative);
        let ca = self.b.ins().uextend(types::I32, ca);
        self.set_ca(ca);
        self.b.ins().sshr(wide, by)
    }

    /// `rc_interp::divide`: the host's division must not see what it stops at.
    fn divide(&mut self, x: Value, y: Value) -> Value {
        let zero = self.b.ins().icmp_imm_s(IntCC::Equal, y, 0);
        let least = self
            .b
            .ins()
            .icmp_imm_s(IntCC::Equal, x, i64::from(i32::MIN));
        let minus = self.b.ins().icmp_imm_s(IntCC::Equal, y, -1);
        let large = self.b.ins().band(least, minus);
        let wrong = self.b.ins().bor(zero, large);
        let one = self.number(1);
        let safe = self.b.ins().select(wrong, one, y);
        let q = self.b.ins().sdiv(x, safe);
        let sign = self.b.ins().sshr_imm_u(x, 31);
        self.b.ins().select(wrong, sign, q)
    }
}

#[cfg(test)]
mod tests {
    use super::waits;

    #[test]
    fn loops_that_wait() {
        let wait = |words: &[u32]| {
            waits(
                words.iter().copied(),
                0x100,
                0x100 + 4 * (words.len() as u32 - 1),
            )
        };
        // lwz r0, 8(r3); cmpwi r0, 0; beq back
        assert!(wait(&[0x8003_0008, 0x2c00_0000, 0x4182_fff8]));
        assert!(wait(&[0x4800_0000]));
        // Not one that counts: addi r3, r3, 1; lwz r0, 8(r3); beq back; nor bdnz to itself
        assert!(!wait(&[0x3863_0001, 0x8003_0008, 0x4182_fff8]));
        assert!(!wait(&[0x4200_0000]));
        // Nor one that goes elsewhere, or stores.
        assert!(!wait(&[0x8003_0008, 0x4182_0008]));
        assert!(!wait(&[0x9003_0008, 0x4182_fffc]));
    }
}
