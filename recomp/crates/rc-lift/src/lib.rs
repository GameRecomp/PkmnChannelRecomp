// SPDX-License-Identifier: MIT
//! Gekko code to native machine code with Cranelift.
//!
//! Nothing is in between: each instruction becomes a few of Cranelift's own ([`emit`]), and Cranelift makes
//! the machine's of them. A lifted function has the signature [`rc_abi::Lifted`]. It calls no other one but
//! returns to the dispatcher with the next address, so the guest's stack and its threads are only data. It reaches the runtime
//! through the state alone (`Cpu::helpers`), which makes the code independent of where it is loaded ([`blob`]).
//!
//! The output is a function of the input only.

pub mod blob;
mod emit;
mod float;
mod flow;
mod memory;
mod state;
mod wasm;

use cranelift_codegen::control::ControlPlane;
use cranelift_codegen::ir::{types, AbiParam, Signature, UserFuncName};
use cranelift_codegen::isa::OwnedTargetIsa;
use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use rc_disc::Dol;
use rc_discover::Function;

/// The machines and calling conventions code is made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    /// Linux, macOS on Intel.
    X64SysV,
    X64Windows,
    Arm64Apple,
    /// Linux, Android, and Windows, whose convention is the same for what we call.
    Arm64,
    /// A browser: a module for the program's memory and its table of functions.
    Wasm,
}

impl Target {
    pub const ALL: [Target; 5] = [
        Target::X64SysV,
        Target::X64Windows,
        Target::Arm64Apple,
        Target::Arm64,
        Target::Wasm,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Target::X64SysV => "x86_64-sysv",
            Target::X64Windows => "x86_64-windows",
            Target::Arm64Apple => "arm64-apple",
            Target::Arm64 => "arm64",
            Target::Wasm => "wasm32",
        }
    }

    pub fn from_name(s: &str) -> Option<Target> {
        Target::ALL.into_iter().find(|t| t.name() == s)
    }

    /// The number in a blob's header.
    pub fn id(self) -> u32 {
        1 + self as u32
    }

    fn triple(self) -> &'static str {
        match self {
            Target::X64SysV => "x86_64-unknown-linux-gnu",
            Target::X64Windows => "x86_64-pc-windows-msvc",
            Target::Arm64Apple => "aarch64-apple-darwin",
            Target::Arm64 => "aarch64-unknown-linux-gnu",
            // (Only for what comes before the machine's own code.)
            Target::Wasm => "x86_64-unknown-linux-gnu",
        }
    }

    /// The machine this program runs on, if it is one of the targets.
    pub fn host() -> Option<Target> {
        if cfg!(target_arch = "x86_64") {
            Some(if cfg!(windows) {
                Target::X64Windows
            } else {
                Target::X64SysV
            })
        } else if cfg!(target_arch = "aarch64") {
            Some(if cfg!(target_vendor = "apple") {
                Target::Arm64Apple
            } else {
                Target::Arm64
            })
        } else if cfg!(target_arch = "wasm32") {
            Some(Target::Wasm)
        } else {
            None
        }
    }
}

#[derive(Debug)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// A compiler for one target; threads can share it.
pub struct Compiler {
    isa: OwnedTargetIsa,
    target: Target,
    apart: Vec<u32>,
}

/// Hears how far something is: so many of so many. Threads call it, in no order.
pub type Told<'a> = &'a (dyn Fn(usize, usize) + Sync);

/// What compiling a function needs of memory, to be used again for the next one: a thread's.
pub struct Scratch {
    function: FunctionBuilderContext,
    context: Context,
}

impl Default for Scratch {
    fn default() -> Self {
        Scratch {
            function: FunctionBuilderContext::new(),
            context: Context::new(),
        }
    }
}

impl Compiler {
    /// `verify`: let Cranelift check what we give it (slower; for tests).
    pub fn new(target: Target, verify: bool) -> Result<Compiler, Error> {
        let err = |e: &dyn std::fmt::Display| Error(format!("{}: {e}", target.name()));
        let mut b = settings::builder();
        for (name, value) in [
            ("opt_level", "speed"),
            ("enable_verifier", if verify { "true" } else { "false" }),
            // Nothing the code would have to be linked with.
            ("enable_probestack", "true"),
            ("probestack_strategy", "inline"),
            ("is_pic", "false"),
        ] {
            b.set(name, value).map_err(|e| err(&e))?;
        }
        let isa = cranelift_codegen::isa::lookup_by_name(target.triple())
            .map_err(|e| err(&e))?
            .finish(settings::Flags::new(b))
            .map_err(|e| err(&e))?;
        Ok(Compiler {
            isa,
            target,
            apart: Vec::new(),
        })
    }

    /// These functions are only gone to by the dispatcher, as somebody may want to be told (`rc_runtime::Machine::hook`).
    pub fn with_apart(mut self, apart: Vec<u32>) -> Compiler {
        self.apart = apart;
        self
    }

    pub fn apart(&self) -> &[u32] {
        &self.apart
    }

    pub fn target(&self) -> Target {
        self.target
    }

    /// Cranelift's own form of a function, in `scratch`.
    fn build(
        &self,
        scratch: &mut Scratch,
        f: &Function,
        word: &dyn Fn(u32) -> u32,
        chain: Option<emit::Chain<'_>>,
    ) {
        let pointer = self.isa.pointer_type();
        debug_assert_eq!(pointer, types::I64);
        let mut sig = Signature::new(self.isa.default_call_conv());
        sig.params.extend([AbiParam::new(pointer); 2]);
        let ctx = &mut scratch.context;
        ctx.clear();
        ctx.func.name = UserFuncName::user(0, f.start);
        ctx.func.signature = sig;
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut scratch.function);
        emit::function(&mut b, f, word, self.isa.default_call_conv(), chain);
        b.seal_all_blocks();
        b.finalize(self.isa.frontend_config());
    }

    /// A function's body in WebAssembly, for [`Target::Wasm`].
    fn compile_wasm(
        &self,
        scratch: &mut Scratch,
        f: &Function,
        word: &dyn Fn(u32) -> u32,
        chain: emit::Chain<'_>,
        signatures: &mut wasm::Signatures,
    ) -> Result<wasm::Body, Error> {
        self.build(scratch, f, word, Some(chain));
        let ctx = &mut scratch.context;
        let failed = |e: String| Error(format!("function {:#010x}: {e}", f.start));
        ctx.optimize(&*self.isa, &mut ControlPlane::default())
            .map_err(|e| failed(format!("{e:?}")))?;
        // (Its flow has changed.)
        ctx.compute_cfg();
        ctx.compute_domtree();
        wasm::body(ctx, signatures).map_err(failed)
    }

    /// The machine code of a function. `word` gives the instruction at an address of it.
    pub fn compile(
        &self,
        scratch: &mut Scratch,
        f: &Function,
        word: &dyn Fn(u32) -> u32,
    ) -> Result<Vec<u8>, Error> {
        self.build(scratch, f, word, None);
        let ctx = &mut scratch.context;
        let failed = |e: String| Error(format!("function {:#010x}: {e}", f.start));
        let code = ctx
            .compile(&*self.isa, &mut ControlPlane::default())
            .map_err(|e| failed(format!("{:?}", e.inner)))?;
        if let Some(r) = code.buffer.relocs().first() {
            return Err(failed(format!("it would have to be linked: {r:?}")));
        }
        Ok(code.code_buffer().to_vec())
    }

    /// The code of all `functions`, in their order, made by as many threads as there are processors. `told` hears how many
    /// are done.
    pub fn compile_all(
        &self,
        dol: &Dol,
        functions: &[Function],
        told: Told<'_>,
    ) -> Result<Vec<Vec<u8>>, Error> {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let next = AtomicUsize::new(0);
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        let work = || {
            let mut scratch = Scratch::default();
            let mut done = Vec::new();
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(f) = functions.get(i) else {
                    return Ok(done);
                };
                let word = |pc| dol.instruction(pc).unwrap_or(0);
                done.push((i, self.compile(&mut scratch, f, &word)?));
                told(i + 1, functions.len());
            }
        };
        let mut all = vec![Vec::new(); functions.len()];
        // (A browser has no threads for us.)
        if threads == 1 {
            let done: Result<Vec<(usize, Vec<u8>)>, Error> = work();
            return Ok(done?.into_iter().map(|(_, code)| code).collect());
        }
        std::thread::scope(|s| {
            let threads: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
            for t in threads {
                let done: Result<Vec<(usize, Vec<u8>)>, Error> =
                    t.join().unwrap_or_else(|p| std::panic::resume_unwind(p));
                for (i, code) in done? {
                    all[i] = code;
                }
            }
            Ok(all)
        })
    }

    /// All `functions` as one module: which is which is their order.
    pub fn module(
        &self,
        dol: &Dol,
        functions: &[Function],
        told: Told<'_>,
    ) -> Result<Vec<u8>, Error> {
        let mut scratch = Scratch::default();
        let mut signatures = wasm::Signatures::default();
        let word = |pc| dol.instruction(pc).unwrap_or(0);
        // (As `rc_runtime::Code` has them.)
        let entries = || functions.iter().flat_map(|f| &f.entries);
        let entries = || entries().map(|&e| rc_abi::physical(e));
        let numbered = functions.iter().enumerate();
        let numbers = numbered
            .flat_map(|(i, f)| f.entries.iter().map(move |&e| (e, i as u32)))
            .filter(|(e, _)| !self.apart.contains(e))
            .collect();
        let chain = emit::Chain {
            first: entries().min().unwrap_or(0),
            end: entries().max().map_or(0, |e| e + 4),
            numbers: &numbers,
            helpers: functions.len() as u32,
        };
        let mut bodies = Vec::new();
        for (i, f) in functions.iter().enumerate() {
            bodies.push(self.compile_wasm(&mut scratch, f, &word, chain, &mut signatures)?);
            told(i + 1, functions.len());
        }
        Ok(wasm::module(&bodies, signatures))
    }
}
