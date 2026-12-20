// SPDX-License-Identifier: MIT
//! A function as Cranelift has it, made WebAssembly: for a browser, where Cranelift has no machine to make code for.
//!
//! It is the same function as for every other machine, after the same optimisations; only the last step is another. Values
//! are locals, but for constants and what is used once, which stand where they are used. Blocks become nested ones by the
//! tree of which dominates which (Ramsey, "Beyond Relooper", 2022), after [`crate::flow`].
//!
//! A pointer has 32 bits there. The state keeps room for 64 (`rc_abi::Slot`), so that its layout is the same everywhere.

use crate::emit::HELPERS;
use crate::flow::{Flow, Node};
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{
    types, AbiParam, Block, BlockCall, ExternalName, FuncRef, Function, Inst,
    InstructionData as Data, Opcode, SigRef, Signature, Type, Value, ValueDef,
};
use cranelift_codegen::Context;
use rc_abi::at;
use std::collections::HashMap;

const I32: u8 = 0x7f;
const I64: u8 = 0x7e;
const F32: u8 = 0x7d;
const F64: u8 = 0x7c;
const VOID: u8 = 0x40;

pub fn unsigned(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let byte = (v & 127) as u8;
        v >>= 7;
        if v == 0 {
            return out.push(byte);
        }
        out.push(byte | 128);
    }
}

fn signed(out: &mut Vec<u8>, mut v: i64) {
    loop {
        let byte = (v & 127) as u8;
        v >>= 7;
        if v == 0 && byte & 64 == 0 || v == -1 && byte & 64 != 0 {
            return out.push(byte);
        }
        out.push(byte | 128);
    }
}

/// The types of the functions: the lifted ones', and the helpers'.
#[derive(Default)]
pub struct Signatures(Vec<(Vec<u8>, Vec<u8>)>);

impl Signatures {
    fn index(&mut self, params: Vec<u8>, returns: Vec<u8>) -> u32 {
        let of = (params, returns);
        let at = self.0.iter().position(|s| *s == of).unwrap_or_else(|| {
            self.0.push(of);
            self.0.len() - 1
        });
        at as u32
    }
}

fn local_type(t: Type) -> u8 {
    match t {
        types::I8 | types::I16 | types::I32 => I32,
        types::I64 => I64,
        types::F32 => F32,
        types::F64 => F64,
        _ => unreachable!("the lifter makes no {t}"),
    }
}

/// Where a branch may go from here: places of the flow.
#[derive(Clone, Copy, PartialEq)]
enum Label {
    /// To this place, which follows the block that ends there.
    Before(usize),
    Loop(usize),
    Other,
}

enum Task {
    /// A place and all it is over.
    Tree(usize),
    /// From a place by its edge of this number.
    Go(usize, usize),
    End,
}

struct Writer<'a> {
    f: &'a Function,
    signatures: &'a mut Signatures,
    out: Vec<u8>,
    /// The number of each value's local.
    locals: HashMap<Value, u32>,
    types: Vec<u8>,
    /// How often each value is used, and in which block if that is one.
    uses: HashMap<Value, (u32, Block)>,
    labels: Vec<Label>,
    /// The function's blocks by their numbers in the flow.
    blocks: Vec<Block>,
    flow: Flow,
    /// The locals with the choosers' numbers.
    choosers: HashMap<usize, u32>,
    /// Where the branches are that are hardly ever taken.
    seldom: Vec<u32>,
}

/// A function as the module has it.
#[derive(Default)]
pub struct Body {
    code: Vec<u8>,
    seldom: Vec<u32>,
}

fn types_of(of: &Signature) -> (Vec<u8>, Vec<u8>) {
    let types = |p: &[AbiParam]| p.iter().map(|p| local_type(p.value_type)).collect();
    (types(&of.params), types(&of.returns))
}

/// A function that calls one of the state's helpers, whose place in their table is `offset`.
fn helper(offset: i32, signatures: &mut Signatures, (params, returns): (Vec<u8>, Vec<u8>)) -> Body {
    let mut code = vec![0];
    for i in 0..params.len() {
        code.push(0x20);
        unsigned(&mut code, i as u64);
    }
    // The table's address, then the helper's: both have room for 64 bits.
    code.extend([0x20, 0]);
    for at in [at::HELPERS, offset] {
        code.extend([0x28, 0]);
        unsigned(&mut code, at as u64);
    }
    code.push(0x11);
    unsigned(&mut code, signatures.index(params, returns).into());
    code.extend([0, 0x0b]);
    Body {
        code,
        seldom: Vec::new(),
    }
}

/// `ctx`'s function, optimised and with its flow known: the body as the code section has it.
pub fn body(ctx: &Context, signatures: &mut Signatures) -> Result<Body, String> {
    let f = &ctx.func;
    let blocks: Vec<Block> = ctx.domtree.cfg_rpo().copied().collect();
    let numbers: HashMap<Block, usize> = blocks.iter().enumerate().map(|(i, &b)| (b, i)).collect();
    let mut uses: HashMap<Value, (u32, Block)> = HashMap::new();
    let mut edges = Vec::new();
    for &b in &blocks {
        for inst in f.layout.block_insts(b) {
            for v in f.dfg.inst_values(inst) {
                let v = f.dfg.resolve_aliases(v);
                let use_ = uses.entry(v).or_insert((0, b));
                use_.0 += 1;
                // (Used in another block too: not once.)
                if use_.1 != b {
                    use_.0 += 1;
                }
            }
        }
        let calls = f.layout.last_inst(b).map_or(&[][..], |last| {
            f.dfg.insts[last].branch_destination(&f.dfg.jump_tables, &f.dfg.exception_tables)
        });
        let to = |c: &BlockCall| numbers[&c.block(&f.dfg.value_lists)];
        edges.push(calls.iter().map(to).collect());
    }
    let mut w = Writer {
        f,
        signatures,
        out: Vec::new(),
        locals: HashMap::new(),
        types: Vec::new(),
        uses,
        labels: Vec::new(),
        flow: Flow::new(edges),
        blocks,
        choosers: HashMap::new(),
        seldom: Vec::new(),
    };
    let params = f.dfg.block_params(w.blocks[0]);
    for (i, &p) in params.iter().enumerate() {
        w.locals.insert(p, i as u32);
    }
    w.tree()?;
    let mut body = Vec::new();
    // Locals of one type after another stand together.
    let mut runs: Vec<(u32, u8)> = Vec::new();
    for &t in &w.types {
        match runs.last_mut() {
            Some((n, of)) if *of == t => *n += 1,
            _ => runs.push((1, t)),
        }
    }
    unsigned(&mut body, runs.len() as u64);
    for (n, t) in runs {
        unsigned(&mut body, n.into());
        body.push(t);
    }
    let seldom = w.seldom.iter().map(|at| body.len() as u32 + at).collect();
    body.extend(w.out);
    body.push(0x0b);
    Ok(Body { code: body, seldom })
}

impl Writer<'_> {
    fn op(&mut self, op: u8) {
        self.out.push(op);
    }

    fn index(&mut self, op: u8, n: u32) {
        self.out.push(op);
        unsigned(&mut self.out, n.into());
    }

    fn number(&mut self, n: i32) {
        self.out.push(0x41);
        signed(&mut self.out, n.into());
    }

    fn long(&mut self, n: i64) {
        self.out.push(0x42);
        signed(&mut self.out, n);
    }

    fn ty(&self, v: Value) -> Type {
        self.f.dfg.value_type(v)
    }

    fn new_local(&mut self, t: u8) -> u32 {
        self.types.push(t);
        // (The parameters are the first two.)
        self.types.len() as u32 + 1
    }

    fn local(&mut self, v: Value) -> u32 {
        if let Some(&l) = self.locals.get(&v) {
            return l;
        }
        let l = self.new_local(local_type(self.ty(v)));
        self.locals.insert(v, l);
        l
    }

    /// The instruction that makes `v`, if it stands where `v` is used.
    fn inlined(&self, v: Value) -> Option<Inst> {
        let ValueDef::Result(inst, _) = self.f.dfg.value_def(v) else {
            return None;
        };
        let data = &self.f.dfg.insts[inst];
        use Opcode::*;
        match data.opcode() {
            Iconst | F32const | F64const => Some(inst),
            Call | CallIndirect | Udiv | Sdiv | Urem | Srem => None,
            op if op.can_load() => None,
            _ => {
                let once = self.uses.get(&v).is_some_and(|u| u.0 == 1);
                let here = self.f.layout.inst_block(inst) == self.uses.get(&v).map(|u| u.1);
                (once && here).then_some(inst)
            }
        }
    }

    /// Put a value on the stack. A small number has anything above its bits.
    fn get(&mut self, v: Value) -> Result<(), String> {
        let v = self.f.dfg.resolve_aliases(v);
        if let Some(inst) = self.inlined(v) {
            return self.compute(inst);
        }
        let l = self.local(v);
        // A pointer that was given is a number of 32 bits.
        if self.is_pointer(v) {
            self.index(0x20, l);
            self.op(0xad);
        } else {
            self.index(0x20, l);
        }
        Ok(())
    }

    /// One of the function's two parameters.
    fn is_pointer(&self, v: Value) -> bool {
        self.locals.get(&v).is_some_and(|&l| l < 2)
    }

    /// Whether a small number has nothing above its bits.
    fn is_clean(&self, v: Value) -> bool {
        let v = self.f.dfg.resolve_aliases(v);
        let ValueDef::Result(inst, _) = self.f.dfg.value_def(v) else {
            return false;
        };
        matches!(
            self.f.dfg.insts[inst].opcode(),
            Opcode::Icmp | Opcode::Fcmp | Opcode::Load | Opcode::Uload8
        )
    }

    /// As a number of 32 bits with nothing above its own.
    fn get_clean(&mut self, v: Value) -> Result<(), String> {
        self.get(v)?;
        let mask = match self.ty(v) {
            types::I8 => 0xff,
            types::I16 => 0xffff,
            _ => return Ok(()),
        };
        if !self.is_clean(v) {
            self.number(mask);
            self.op(0x71);
        }
        Ok(())
    }

    fn get_signed(&mut self, v: Value) -> Result<(), String> {
        self.get(v)?;
        match self.ty(v) {
            types::I8 => self.op(0xc0),
            types::I16 => self.op(0xc1),
            _ => {}
        }
        Ok(())
    }

    /// Whether `v` is zero or not, for `if` and the like.
    fn get_truth(&mut self, v: Value) -> Result<(), String> {
        if self.ty(v) == types::I64 {
            self.get(v)?;
            self.op(0x50);
            self.op(0x45);
            return Ok(());
        }
        self.get_clean(v)
    }

    /// A pointer with its offset taken out: 32 bits on the stack, and the offset.
    fn address(&mut self, v: Value, offset: i32) -> Result<u32, String> {
        let mut v = self.f.dfg.resolve_aliases(v);
        let mut offset = i64::from(offset);
        while let Some((of, by)) = self.sum(v) {
            if offset + by < 0 {
                break;
            }
            (v, offset) = (of, offset + by);
        }
        self.pointer(v)?;
        Ok(offset as u32)
    }

    /// `v` is another value plus a number, and is made only for this.
    fn sum(&self, v: Value) -> Option<(Value, i64)> {
        let inst = self.inlined(v)?;
        let Data::Binary {
            opcode: Opcode::Iadd,
            args: [a, b],
        } = self.f.dfg.insts[inst]
        else {
            return None;
        };
        let (a, b) = (self.f.dfg.resolve_aliases(a), self.f.dfg.resolve_aliases(b));
        match (self.constant(a), self.constant(b)) {
            (_, Some(n)) => Some((a, n)),
            (Some(n), _) => Some((b, n)),
            _ => None,
        }
    }

    fn constant(&self, v: Value) -> Option<i64> {
        let ValueDef::Result(inst, _) = self.f.dfg.value_def(v) else {
            return None;
        };
        match self.f.dfg.insts[inst] {
            Data::UnaryImm {
                opcode: Opcode::Iconst,
                imm,
            } => Some(imm.bits()),
            _ => None,
        }
    }

    /// The low 32 bits of a pointer.
    fn pointer(&mut self, v: Value) -> Result<(), String> {
        let v = self.f.dfg.resolve_aliases(v);
        if self.is_pointer(v) {
            let l = self.locals[&v];
            self.index(0x20, l);
            return Ok(());
        }
        if let Some(inst) = self.inlined(v) {
            match self.f.dfg.insts[inst] {
                Data::Binary {
                    opcode: Opcode::Iadd,
                    args: [a, b],
                } => {
                    self.pointer(a)?;
                    self.pointer(b)?;
                    self.op(0x6a);
                    return Ok(());
                }
                Data::Unary {
                    opcode: Opcode::Uextend,
                    arg,
                } => return self.get_clean(arg),
                Data::UnaryImm { imm, .. } => {
                    self.number(imm.bits() as i32);
                    return Ok(());
                }
                _ => {}
            }
        }
        self.get(v)?;
        self.op(0xa7);
        Ok(())
    }

    /// The access itself, unaligned as far as we know.
    fn access(&mut self, op: u8, offset: u32) {
        self.out.push(op);
        self.out.push(0);
        unsigned(&mut self.out, offset.into());
    }

    /// An instruction's result on the stack.
    fn compute(&mut self, inst: Inst) -> Result<(), String> {
        let f = self.f;
        let result = f.dfg.inst_results(inst).first().copied();
        let t = result.map_or(types::I32, |r| f.dfg.value_type(r));
        let wide = t == types::I64;
        let data = &f.dfg.insts[inst];
        let no = || {
            Err(format!(
                "no WebAssembly for {} of {t}",
                f.dfg.display_inst(inst)
            ))
        };
        use Opcode::*;
        match *data {
            Data::UnaryImm {
                opcode: Iconst,
                imm,
            } => {
                if wide {
                    self.long(imm.bits());
                } else {
                    let shift = 32 - t.bits();
                    self.number(((imm.bits() as u32) << shift >> shift) as i32);
                }
            }
            Data::UnaryIeee32 { imm, .. } => {
                self.op(0x43);
                self.out.extend(imm.bits().to_le_bytes());
            }
            Data::UnaryIeee64 { imm, .. } => {
                self.op(0x44);
                self.out.extend(imm.bits().to_le_bytes());
            }
            Data::Binary { opcode, args } => self.binary(opcode, args, t)?,
            Data::IntCompare { cond, args, .. } => self.compare(cond, args)?,
            Data::FloatCompare { cond, args, .. } => self.compare_floats(cond, args)?,
            Data::Ternary {
                opcode: Select,
                args: [c, x, y],
            } => {
                self.get(x)?;
                self.get(y)?;
                self.get_truth(c)?;
                self.op(0x1b);
            }
            Data::Ternary {
                opcode: Bitselect,
                args: [c, x, y],
            } => {
                let (and, xor) = if wide { (0x83, 0x85) } else { (0x71, 0x73) };
                // (x ^ y) & c ^ y
                self.get(x)?;
                self.get(y)?;
                self.op(xor);
                self.get(c)?;
                self.op(and);
                self.get(y)?;
                self.op(xor);
            }
            Data::Load {
                opcode,
                arg,
                offset,
                ..
            } => {
                let offset = self.address(arg, offset.into())?;
                let op = match (opcode, t) {
                    (Load, types::I8) | (Uload8, _) if !wide => 0x2d,
                    (Load, types::I16) | (Uload16, _) if !wide => 0x2f,
                    (Load, types::I32) => 0x28,
                    (Load, types::I64) => 0x29,
                    (Load, types::F32) => 0x2a,
                    (Load, types::F64) => 0x2b,
                    (Sload8, _) => [0x2c, 0x30][usize::from(wide)],
                    (Sload16, _) => [0x2e, 0x32][usize::from(wide)],
                    (Uload8, _) => 0x31,
                    (Uload16, _) => 0x33,
                    (Sload32, _) => 0x34,
                    (Uload32, _) => 0x35,
                    _ => return no(),
                };
                self.access(op, offset);
            }
            Data::Unary { opcode, arg } => self.unary(opcode, arg, t)?,
            Data::LoadNoOffset {
                opcode: Bitcast,
                arg,
                ..
            } => self.unary(Bitcast, arg, t)?,
            _ => return no(),
        }
        Ok(())
    }

    fn binary(&mut self, opcode: Opcode, [a, b]: [Value; 2], t: Type) -> Result<(), String> {
        use Opcode::*;
        let wide = t == types::I64;
        let either = |narrow, long| if wide { long } else { narrow };
        let float = |single, double| if t == types::F64 { double } else { single };
        if matches!(opcode, Ishl | Ushr | Sshr | Rotl | Rotr) {
            let small = t.bits() < 32;
            match opcode {
                Ushr => self.get_clean(a)?,
                Sshr => self.get_signed(a)?,
                Rotl | Rotr if small => {
                    // (Of a number of 16 bits, by a number that is known.)
                    let by = self.constant(self.f.dfg.resolve_aliases(b));
                    let (Some(by), types::I16) = (by, t) else {
                        return Err(format!("no WebAssembly for {opcode} of {t}"));
                    };
                    let by = (if opcode == Rotl { by } else { 16 - by } & 15) as i32;
                    self.get_clean(a)?;
                    self.number(by);
                    self.op(0x74);
                    self.get_clean(a)?;
                    self.number(16 - by);
                    self.op(0x76);
                    self.op(0x72);
                    return Ok(());
                }
                _ => self.get(a)?,
            }
            // The count: of any type, and only as many bits of it as count.
            let count = self.ty(b);
            self.get(b)?;
            if wide && count != types::I64 {
                self.op(0xad);
            } else if !wide && count == types::I64 {
                self.op(0xa7);
            }
            if small {
                self.number(t.bits() as i32 - 1);
                self.op(0x71);
            }
            self.op(match opcode {
                Ishl => either(0x74, 0x86),
                Ushr => either(0x76, 0x88),
                Sshr => either(0x75, 0x87),
                Rotl => either(0x77, 0x89),
                _ => either(0x78, 0x8a),
            });
            return Ok(());
        }
        if matches!(opcode, Umulhi | Smulhi) && t == types::I32 {
            let extend = if opcode == Umulhi { 0xad } else { 0xac };
            self.get(a)?;
            self.op(extend);
            self.get(b)?;
            self.op(extend);
            self.op(0x7e);
            self.long(32);
            self.op(0x88);
            self.op(0xa7);
            return Ok(());
        }
        if matches!(opcode, Smin | Smax | Umin | Umax) {
            let cond = match opcode {
                Smin => IntCC::SignedLessThan,
                Smax => IntCC::SignedGreaterThan,
                Umin => IntCC::UnsignedLessThan,
                _ => IntCC::UnsignedGreaterThan,
            };
            self.get(a)?;
            self.get(b)?;
            self.compare(cond, [a, b])?;
            self.op(0x1b);
            return Ok(());
        }
        match opcode {
            Udiv | Urem => {
                self.get_clean(a)?;
                self.get_clean(b)?;
            }
            Sdiv | Srem => {
                self.get_signed(a)?;
                self.get_signed(b)?;
            }
            _ => {
                self.get(a)?;
                self.get(b)?;
            }
        }
        let op = match opcode {
            Iadd => either(0x6a, 0x7c),
            Isub => either(0x6b, 0x7d),
            Imul => either(0x6c, 0x7e),
            Sdiv => either(0x6d, 0x7f),
            Udiv => either(0x6e, 0x80),
            Srem => either(0x6f, 0x81),
            Urem => either(0x70, 0x82),
            Band => either(0x71, 0x83),
            Bor => either(0x72, 0x84),
            Bxor => either(0x73, 0x85),
            Fadd => float(0x92, 0xa0),
            Fsub => float(0x93, 0xa1),
            Fmul => float(0x94, 0xa2),
            Fdiv => float(0x95, 0xa3),
            Fmin => float(0x96, 0xa4),
            Fmax => float(0x97, 0xa5),
            Fcopysign => float(0x98, 0xa6),
            _ => return Err(format!("no WebAssembly for {opcode}")),
        };
        self.op(op);
        Ok(())
    }

    fn compare(&mut self, cond: IntCC, [a, b]: [Value; 2]) -> Result<(), String> {
        let signed = cond != cond.unsigned();
        for v in [a, b] {
            if signed {
                self.get_signed(v)?;
            } else {
                self.get_clean(v)?;
            }
        }
        use IntCC::*;
        let op = match cond {
            Equal => 0x46,
            NotEqual => 0x47,
            SignedLessThan => 0x48,
            UnsignedLessThan => 0x49,
            SignedGreaterThan => 0x4a,
            UnsignedGreaterThan => 0x4b,
            SignedLessThanOrEqual => 0x4c,
            UnsignedLessThanOrEqual => 0x4d,
            SignedGreaterThanOrEqual => 0x4e,
            UnsignedGreaterThanOrEqual => 0x4f,
        };
        // (Those of 64 bits are eleven further.)
        self.op(if self.ty(a) == types::I64 {
            op + 11
        } else {
            op
        });
        Ok(())
    }

    fn compare_floats(&mut self, cond: FloatCC, [a, b]: [Value; 2]) -> Result<(), String> {
        let base = if self.ty(a) == types::F64 { 0x61 } else { 0x5b };
        let [eq, ne, lt, gt, le, ge] = [0, 1, 2, 3, 4, 5].map(|n| base + n);
        let one = |w: &mut Self, x, y, op| {
            w.get(x)?;
            w.get(y)?;
            w.op(op);
            Ok::<(), String>(())
        };
        use FloatCC::*;
        // With "or not comparable" it is the opposite of the opposite.
        let (op, not) = match cond {
            Equal => (eq, false),
            NotEqual => (ne, false),
            LessThan => (lt, false),
            GreaterThan => (gt, false),
            LessThanOrEqual => (le, false),
            GreaterThanOrEqual => (ge, false),
            UnorderedOrLessThan => (ge, true),
            UnorderedOrGreaterThan => (le, true),
            UnorderedOrLessThanOrEqual => (gt, true),
            UnorderedOrGreaterThanOrEqual => (lt, true),
            Ordered | Unordered => {
                let (op, with) = if cond == Ordered {
                    (eq, 0x71)
                } else {
                    (ne, 0x72)
                };
                one(self, a, a, op)?;
                one(self, b, b, op)?;
                self.op(with);
                return Ok(());
            }
            OrderedNotEqual | UnorderedOrEqual => {
                one(self, a, b, lt)?;
                one(self, a, b, gt)?;
                self.op(0x72);
                if cond == UnorderedOrEqual {
                    self.op(0x45);
                }
                return Ok(());
            }
        };
        one(self, a, b, op)?;
        if not {
            self.op(0x45);
        }
        Ok(())
    }

    fn unary(&mut self, opcode: Opcode, arg: Value, t: Type) -> Result<(), String> {
        use Opcode::*;
        let wide = t == types::I64;
        let from = self.ty(arg);
        let double = t == types::F64;
        match opcode {
            Uextend => {
                self.get_clean(arg)?;
                if wide {
                    self.op(0xad);
                }
            }
            Sextend => {
                self.get_signed(arg)?;
                if wide {
                    self.op(0xac);
                }
            }
            Ireduce => {
                self.get(arg)?;
                if from == types::I64 {
                    self.op(0xa7);
                }
            }
            Ineg => {
                if wide {
                    self.long(0);
                } else {
                    self.number(0);
                }
                self.get(arg)?;
                self.op(if wide { 0x7d } else { 0x6b });
            }
            Bnot => {
                self.get(arg)?;
                if wide {
                    self.long(-1);
                    self.op(0x85);
                } else {
                    self.number(-1);
                    self.op(0x73);
                }
            }
            Clz => {
                self.get_clean(arg)?;
                self.op(if wide { 0x79 } else { 0x67 });
                if t.bits() < 32 {
                    self.number(32 - t.bits() as i32);
                    self.op(0x6b);
                }
            }
            Popcnt => {
                self.get_clean(arg)?;
                self.op(if wide { 0x7b } else { 0x69 });
            }
            Bswap => self.swap(arg, t)?,
            Bitcast => {
                self.get(arg)?;
                match (from, t) {
                    (types::F32, types::I32) => self.op(0xbc),
                    (types::F64, types::I64) => self.op(0xbd),
                    (types::I32, types::F32) => self.op(0xbe),
                    (types::I64, types::F64) => self.op(0xbf),
                    (a, b) if a == b => {}
                    _ => return Err(format!("no WebAssembly for {from} as {t}")),
                }
            }
            Fneg | Fabs | Sqrt | Ceil | Floor | Trunc | Nearest => {
                self.get(arg)?;
                let op = match opcode {
                    Fabs => 0x8b,
                    Fneg => 0x8c,
                    Ceil => 0x8d,
                    Floor => 0x8e,
                    Trunc => 0x8f,
                    Nearest => 0x90,
                    _ => 0x91,
                };
                self.op(if double { op + 14 } else { op });
            }
            Fdemote => {
                self.get(arg)?;
                self.op(0xb6);
            }
            Fpromote => {
                self.get(arg)?;
                self.op(0xbb);
            }
            FcvtToSintSat | FcvtToUintSat => {
                self.get(arg)?;
                self.op(0xfc);
                let signed = opcode == FcvtToSintSat;
                let op = u8::from(!signed)
                    + if from == types::F64 { 2 } else { 0 }
                    + if wide { 4 } else { 0 };
                self.op(op);
            }
            FcvtFromSint | FcvtFromUint => {
                let signed = opcode == FcvtFromSint;
                if signed {
                    self.get_signed(arg)?;
                } else {
                    self.get_clean(arg)?;
                }
                let op = if double { 0xb7 } else { 0xb2 };
                self.op(op + u8::from(!signed) + if from == types::I64 { 2 } else { 0 });
            }
            _ => return Err(format!("no WebAssembly for {opcode}")),
        }
        Ok(())
    }

    /// The bytes the other way around: there is no instruction for it.
    fn swap(&mut self, arg: Value, t: Type) -> Result<(), String> {
        match t {
            types::I16 => {
                let l = self.kept(arg, I32)?;
                self.index(0x20, l);
                self.number(8);
                self.op(0x74);
                self.index(0x20, l);
                self.number(0xffff);
                self.op(0x71);
                self.number(8);
                self.op(0x76);
                self.op(0x72);
            }
            types::I32 => {
                let l = self.kept(arg, I32)?;
                for (by, mask) in [(8, 0x00ff_00ff), (24, 0xff00_ff00u32 as i32)] {
                    self.index(0x20, l);
                    self.number(by);
                    self.op(0x77);
                    self.number(mask);
                    self.op(0x71);
                }
                self.op(0x72);
            }
            _ => {
                // Each half of 32 bits, and the halves the other way around.
                let l = self.kept(arg, I64)?;
                let h = self.new_local(I64);
                for (shift, op, mask) in [
                    (8i64, 0x86, 0xff00_ff00_ff00_ff00u64),
                    (8, 0x88, 0x00ff_00ff_00ff_00ff),
                ] {
                    self.index(0x20, l);
                    self.long(shift);
                    self.op(op);
                    self.long(mask as i64);
                    self.op(0x83);
                }
                self.op(0x84);
                self.index(0x22, h);
                self.long(16);
                self.op(0x86);
                self.long(0xffff_0000_ffff_0000u64 as i64);
                self.op(0x83);
                self.index(0x20, h);
                self.long(16);
                self.op(0x88);
                self.long(0x0000_ffff_0000_ffff);
                self.op(0x83);
                self.op(0x84);
                self.long(32);
                self.op(0x89);
            }
        }
        Ok(())
    }

    /// A value in a local, to be used more than once.
    fn kept(&mut self, v: Value, t: u8) -> Result<u32, String> {
        let v = self.f.dfg.resolve_aliases(v);
        if self.inlined(v).is_none() && !self.is_pointer(v) {
            return Ok(self.local(v));
        }
        self.get(v)?;
        let l = self.new_local(t);
        self.index(0x21, l);
        Ok(l)
    }

    /// All of a block but how it ends.
    fn block(&mut self, b: Block) -> Result<Inst, String> {
        let f = self.f;
        for inst in f.layout.block_insts(b) {
            let data = &f.dfg.insts[inst];
            if data.opcode().is_terminator() {
                return Ok(inst);
            }
            match *data {
                Data::Store {
                    opcode:
                        opcode @ (Opcode::Store | Opcode::Istore8 | Opcode::Istore16 | Opcode::Istore32),
                    args: [v, at],
                    offset,
                    ..
                } => {
                    let offset = self.address(at, offset.into())?;
                    self.get(v)?;
                    // (The last ones are for part of a number.)
                    let op = match (opcode, self.ty(v)) {
                        (Opcode::Store, types::I8) => 0x3a,
                        (Opcode::Store, types::I16) => 0x3b,
                        (Opcode::Store, types::I32) => 0x36,
                        (Opcode::Store, types::I64) => 0x37,
                        (Opcode::Store, types::F32) => 0x38,
                        (Opcode::Store, _) => 0x39,
                        (Opcode::Istore8, types::I64) => 0x3c,
                        (Opcode::Istore16, types::I64) => 0x3d,
                        (Opcode::Istore8, _) => 0x3a,
                        (Opcode::Istore16, _) => 0x3b,
                        _ => 0x3e,
                    };
                    self.access(op, offset);
                }
                Data::Call {
                    ref args, func_ref, ..
                } => {
                    let sig_ref = f.dfg.ext_funcs[func_ref].signature;
                    self.arguments(sig_ref, args.as_slice(&f.dfg.value_lists))?;
                    let to = self.function(func_ref);
                    self.index(0x10, to);
                    self.result(inst);
                }
                Data::CallIndirect {
                    sig_ref, ref args, ..
                } => {
                    let args = args.as_slice(&f.dfg.value_lists);
                    let of = self.arguments(sig_ref, &args[1..])?;
                    self.pointer(args[0])?;
                    self.index(0x11, of);
                    self.op(0);
                    self.result(inst);
                }
                Data::CondTrap { opcode, arg, .. } => {
                    self.get_truth(arg)?;
                    if opcode == Opcode::Trapz {
                        self.op(0x45);
                    }
                    self.out.extend([0x04, VOID, 0x00, 0x0b]);
                }
                _ => {
                    let Some(&r) = f.dfg.inst_results(inst).first() else {
                        return Err(format!("no WebAssembly for {}", f.dfg.display_inst(inst)));
                    };
                    if self.inlined(r).is_none() && self.uses.contains_key(&r) {
                        self.compute(inst)?;
                        let l = self.local(r);
                        self.index(0x21, l);
                    }
                }
            }
        }
        Err("a block without an end".into())
    }

    /// What a function is given: the number of its type.
    fn arguments(&mut self, sig_ref: SigRef, args: &[Value]) -> Result<u32, String> {
        let of = &self.f.dfg.signatures[sig_ref];
        let (mut params, returns) = types_of(of);
        for (i, &arg) in args.iter().enumerate() {
            // The state's address comes first, and is a pointer.
            if i == 0 && params[0] == I64 || self.is_pointer(arg) {
                params[i] = I32;
                self.pointer(arg)?;
            } else {
                self.get(arg)?;
            }
        }
        Ok(self.signatures.index(params, returns))
    }

    /// Keep what a call gave.
    fn result(&mut self, call: Inst) {
        if let Some(&r) = self.f.dfg.inst_results(call).first() {
            let l = self.local(r);
            self.index(0x21, l);
        }
    }

    /// Give a block what it takes.
    fn hand(&mut self, call: &BlockCall) -> Result<(), String> {
        let f = self.f;
        let to = call.block(&f.dfg.value_lists);
        let args: Vec<Value> = call
            .args(&f.dfg.value_lists)
            .filter_map(|a| a.as_value())
            .collect();
        for &a in &args {
            self.get(a)?;
        }
        for &p in f.dfg.block_params(to)[..args.len()].iter().rev() {
            let l = self.local(p);
            self.index(0x21, l);
        }
        Ok(())
    }

    /// Whether a place is gone to from more than one, or by a table, so that it needs a label.
    fn is_met(&self, n: usize) -> bool {
        let over = self.flow.over[n];
        self.flow.ways[n] > 1 || self.by_table(over)
    }

    fn by_table(&self, n: usize) -> bool {
        match self.flow.nodes[n] {
            Node::Choose => true,
            Node::Set { .. } => false,
            Node::Block(b) => {
                let last = self.f.layout.last_inst(self.blocks[b]);
                last.is_some_and(|l| matches!(self.f.dfg.insts[l], Data::BranchTable { .. }))
            }
        }
    }

    /// The label to go to `to` from `from`; none: it stands here.
    fn label(&self, from: usize, to: usize) -> Option<u32> {
        let label = if self.flow.at[to] <= self.flow.at[from] {
            Label::Loop(to)
        } else if self.is_met(to) {
            Label::Before(to)
        } else {
            return None;
        };
        let at = self.labels.iter().rposition(|l| *l == label);
        Some((self.labels.len() - 1 - at.expect("it is around here")) as u32)
    }

    fn chooser(&mut self, n: usize) -> u32 {
        if let Some(&l) = self.choosers.get(&n) {
            return l;
        }
        let l = self.new_local(I32);
        self.choosers.insert(n, l);
        l
    }

    fn tree(&mut self) -> Result<(), String> {
        let f = self.f;
        let mut under: Vec<Vec<usize>> = vec![Vec::new(); self.flow.nodes.len()];
        for &n in &self.flow.order[1..] {
            if self.is_met(n) {
                under[self.flow.over[n]].push(n);
            }
        }
        let mut tasks = vec![Task::Tree(0)];
        while let Some(task) = tasks.pop() {
            match task {
                Task::End => {
                    self.op(0x0b);
                    self.labels.pop();
                }
                Task::Go(from, edge) => {
                    if let Node::Block(b) = self.flow.nodes[from] {
                        let last = f.layout.last_inst(self.blocks[b]).expect("it goes on");
                        let calls = f.dfg.insts[last]
                            .branch_destination(&f.dfg.jump_tables, &f.dfg.exception_tables);
                        self.hand(&calls[edge])?;
                    }
                    let to = self.flow.edges[from][edge];
                    match self.label(from, to) {
                        Some(n) => self.index(0x0c, n),
                        None => tasks.push(Task::Tree(to)),
                    }
                }
                Task::Tree(n) => {
                    if self.flow.begins[n] {
                        self.op(0x03);
                        self.op(VOID);
                        self.labels.push(Label::Loop(n));
                        tasks.push(Task::End);
                    }
                    for &u in under[n].iter().rev() {
                        self.op(0x02);
                        self.op(VOID);
                        self.labels.push(Label::Before(u));
                        tasks.push(Task::Tree(u));
                        tasks.push(Task::End);
                    }
                    match self.flow.nodes[n] {
                        Node::Block(b) => {
                            let last = self.block(self.blocks[b])?;
                            self.leave(last, n, &mut tasks)?;
                        }
                        Node::Set { chooser, number } => {
                            self.number(number as i32);
                            let l = self.chooser(chooser);
                            self.index(0x21, l);
                            tasks.push(Task::Go(n, 0));
                        }
                        Node::Choose => {
                            let l = self.chooser(n);
                            self.index(0x20, l);
                            let labels = self.labels_of(n);
                            // (Every other number is none: the last one will do.)
                            let last = labels[labels.len() - 1];
                            let all: Vec<u32> = std::iter::once(last).chain(labels).collect();
                            self.table(&all);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn labels_of(&self, n: usize) -> Vec<u32> {
        let edges = self.flow.edges[n].iter();
        edges
            .map(|&to| self.label(n, to).expect("a table's places have labels"))
            .collect()
    }

    /// How a block ends.
    fn leave(&mut self, inst: Inst, n: usize, tasks: &mut Vec<Task>) -> Result<(), String> {
        let f = self.f;
        match f.dfg.insts[inst] {
            Data::Jump { .. } => tasks.push(Task::Go(n, 0)),
            Data::Brif { arg, blocks, .. } => {
                let direct = |w: &Self, i: usize| {
                    let none = blocks[i].len(&f.dfg.value_lists) == 0;
                    w.label(n, w.flow.edges[n][i]).filter(|_| none)
                };
                // What only goes somewhere comes first, then what is seldom: the rest goes on without a level more.
                let first = (0..2).find(|&i| direct(self, i).is_some());
                let cold = |i: &usize| f.layout.is_cold(blocks[*i].block(&f.dfg.value_lists));
                let way = first.or_else(|| (0..2).find(cold)).unwrap_or(0);
                self.get_truth(arg)?;
                if way == 1 {
                    self.op(0x45);
                }
                if cold(&way) {
                    self.seldom.push(self.out.len() as u32);
                }
                if let Some(l) = direct(self, way) {
                    self.index(0x0d, l);
                    tasks.push(Task::Go(n, 1 - way));
                } else {
                    self.op(0x04);
                    self.op(VOID);
                    self.labels.push(Label::Other);
                    tasks.push(Task::Go(n, 1 - way));
                    tasks.push(Task::End);
                    tasks.push(Task::Go(n, way));
                }
            }
            Data::BranchTable { arg, table, .. } => {
                let calls = f.dfg.jump_tables[table].all_branches();
                if calls.iter().any(|c| c.len(&f.dfg.value_lists) != 0) {
                    return Err("a table of branches with values".into());
                }
                let labels = self.labels_of(n);
                self.get(arg)?;
                self.table(&labels);
            }
            Data::MultiAry {
                opcode: Opcode::Return,
                ..
            } => self.op(0x0f),
            Data::Trap { .. } => self.op(0x00),
            // To another function, for good.
            Data::CallIndirect {
                opcode: Opcode::ReturnCallIndirect,
                ref args,
                ..
            } => {
                let args = args.as_slice(&f.dfg.value_lists);
                self.pointer(args[1])?;
                self.pointer(args[2])?;
                self.pointer(args[0])?;
                let of = self.signatures.index(vec![I32, I32], Vec::new());
                self.index(0x13, of);
                self.op(0);
            }
            Data::Call {
                opcode: Opcode::ReturnCall,
                ref args,
                func_ref,
            } => {
                self.state_and_memory(args.as_slice(&f.dfg.value_lists))?;
                let to = self.function(func_ref);
                self.index(0x12, to);
            }
            _ => return Err(format!("no WebAssembly for {}", f.dfg.display_inst(inst))),
        }
        Ok(())
    }

    /// What every lifted function takes.
    fn state_and_memory(&mut self, args: &[Value]) -> Result<(), String> {
        self.pointer(args[0])?;
        self.pointer(args[1])
    }

    /// The number of a function that is called by its name, which is that.
    fn function(&self, of: FuncRef) -> u32 {
        match self.f.dfg.ext_funcs[of].name {
            ExternalName::User(name) => self.f.params.user_named_funcs()[name].index,
            _ => unreachable!("the lifter gives numbers"),
        }
    }

    /// The first label is for every other number.
    fn table(&mut self, labels: &[u32]) {
        self.op(0x0e);
        unsigned(&mut self.out, labels.len() as u64 - 1);
        for &l in &labels[1..] {
            unsigned(&mut self.out, l.into());
        }
        unsigned(&mut self.out, labels[0].into());
    }
}

/// All the functions in a module. It takes the program's memory and its table of functions, where it puts its own from
/// the number it is given on.
pub fn module(bodies: &[Body], mut signatures: Signatures) -> Vec<u8> {
    let lifted = signatures.index(vec![I32, I32], Vec::new());
    // As the lifter calls them (`emit::Signatures`), in the order of `emit::HELPERS`.
    let helpers = [
        (vec![I32, I32, I32], vec![I64]),
        (vec![I32, I32, I32, I64], vec![]),
        (vec![I32], vec![]),
        (vec![I32, I32], vec![]),
    ];
    let of: Vec<u32> = helpers
        .iter()
        .map(|(p, r)| signatures.index(p.clone(), r.clone()))
        .collect();
    let helpers: Vec<Body> = HELPERS
        .iter()
        .zip(helpers)
        .map(|(&at, types)| helper(at, &mut signatures, types))
        .collect();
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    let mut section = |id: u8, content: &[u8]| {
        out.push(id);
        unsigned(&mut out, content.len() as u64);
        out.extend(content);
    };
    let text = |out: &mut Vec<u8>, s: &str| {
        unsigned(out, s.len() as u64);
        out.extend(s.bytes());
    };
    let count = bodies.len() as u64;
    let mut s = Vec::new();
    unsigned(&mut s, signatures.0.len() as u64);
    for (params, returns) in &signatures.0 {
        s.push(0x60);
        for types in [params, returns] {
            unsigned(&mut s, types.len() as u64);
            s.extend(types);
        }
    }
    section(1, &s);
    let mut s = vec![3];
    for (name, of) in [
        ("memory", &[2, 0, 0][..]),
        ("table", &[1, 0x70, 0, 0]),
        ("base", &[3, I32, 0]),
    ] {
        text(&mut s, "program");
        text(&mut s, name);
        s.extend(of);
    }
    section(2, &s);
    let all = count + helpers.len() as u64;
    let mut s = Vec::new();
    unsigned(&mut s, all);
    for of in bodies.iter().map(|_| lifted).chain(of) {
        unsigned(&mut s, of.into());
    }
    section(3, &s);
    // From the imported number on.
    let mut s = vec![1, 0, 0x23, 0, 0x0b];
    unsigned(&mut s, count);
    for i in 0..count {
        unsigned(&mut s, i);
    }
    section(9, &s);
    // ("Branch Hinting": for each function the places of its branches, each with how many bytes say something, and 0: it is
    // hardly ever taken. Who does not know it leaves it out.)
    let mut s = Vec::new();
    text(&mut s, "metadata.code.branch_hint");
    let hinted = || bodies.iter().enumerate().filter(|b| !b.1.seldom.is_empty());
    unsigned(&mut s, hinted().count() as u64);
    for (i, b) in hinted() {
        unsigned(&mut s, i as u64);
        unsigned(&mut s, b.seldom.len() as u64);
        for &at in &b.seldom {
            unsigned(&mut s, at.into());
            s.extend([1, 0]);
        }
    }
    section(0, &s);
    let mut s = Vec::new();
    unsigned(&mut s, all);
    for b in bodies.iter().chain(&helpers) {
        unsigned(&mut s, b.code.len() as u64);
        s.extend(&b.code);
    }
    section(10, &s);
    out
}
