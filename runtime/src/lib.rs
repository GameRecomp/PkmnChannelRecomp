// SPDX-License-Identifier: MIT
//! Runs translated code.
//!
//! [`Machine::run`] is the dispatcher: it enters the function at `cpu.pc`, which comes back with the next
//! address, and so on. An address that has no translated code is interpreted, one instruction at a time.
//!
//! Time is counted in the processor's cycles, one for each instruction. `cpu.cycles` is what is left until the
//! next thing is due ([`Devices::due`], the decrementer, the end of the run); when it is used up, the devices get their
//! turn. So a run is the same every time.

mod code;
mod ram;

pub use code::Code;
pub use ram::Ram;

pub use rc_abi::{physical, Cpu, BLOCK, RAM_SIZE};

use rc_abi::{asks, msr, spr, Helpers, Lifted, Pipe, Slot, PIPE_ADDRESS, PIPE_SIZE};
use rc_interp::{Bus, Stop};
use std::ffi::c_void;

/// Cycles in a second.
pub const CLOCK: u64 = 486_000_000;
/// Cycles between two ticks of the time base and the decrementer.
pub const TICK: u64 = 12;

/// Where the devices' registers begin, and how far they go (physical).
const REGISTERS: std::ops::Range<u32> = 0x0c00_0000..0x0c01_0000;
/// The processor's locked cache, at a place of its own.
const LOCKED: u32 = 0xe000_0000;
const LOCKED_SIZE: usize = 16 << 10;

/// What is behind the registers. `at` is an offset into them; `now` is in cycles.
pub trait Devices {
    fn read(&mut self, ram: &Ram, at: u32, size: u32, now: u64) -> u64;
    /// True: something may be due earlier now, or the processor be interrupted.
    fn write(&mut self, ram: &Ram, at: u32, size: u32, value: u64, now: u64) -> bool;
    /// The graphics pipe has a block. True as for [`Devices::write`].
    fn pipe(&mut self, ram: &Ram, block: &[u8; BLOCK]) -> bool;
    /// Do what was due until `now`.
    fn advance(&mut self, ram: &Ram, now: u64);
    /// When something is due next.
    fn due(&self) -> u64;
    /// Whether the processor is interrupted.
    fn interrupt(&self) -> bool;
    /// Something went wrong in a device.
    fn failure(&mut self) -> Option<String> {
        None
    }
}

/// Why a run ended before its time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    Stop(Stop),
    /// An address where nothing is: who accessed it (about), and what.
    Nowhere {
        pc: u32,
        addr: u32,
    },
    Device(String),
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fault::Stop(s) => s.fmt(f),
            Fault::Nowhere { pc, addr } => {
                write!(f, "nothing is at {addr:#010x}, accessed near {pc:#010x}")
            }
            Fault::Device(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for Fault {}

/// All but the CPU's state, which the translated code has.
struct Host<D> {
    ram: Ram,
    /// Translated code writes into it too: never a reference, always this pointer.
    pipe: *mut Pipe,
    locked: Box<[u8; LOCKED_SIZE]>,
    devices: D,
    /// The time when `cpu.cycles` will be 0.
    end: u64,
    /// The time of the access that is being done.
    now: u64,
    /// When the run ends.
    limit: u64,
    /// The time base's lead over the clock, in ticks.
    time: u64,
    /// The decrementer: the value it was set to and when, when it is below zero next, whether that happened.
    decrementer: (u32, u64),
    decrementer_due: u64,
    decremented: bool,
    fault: Option<Fault>,
    pc: u32,
    /// A device's register was accessed: what it says may depend on the time.
    asked: bool,
    /// What is due next must be looked for again.
    changed: bool,
}

impl<D: Devices> Host<D> {
    /// What changed may be due earlier than what was: let the code come back in time.
    fn schedule(&mut self, cpu: &mut Cpu) {
        self.changed = false;
        if self.fault.is_none() {
            self.fault = self.devices.failure().map(Fault::Device);
        }
        let now = self.now_of(cpu);
        let mut due = self.devices.due().min(self.limit).min(self.decrementer_due);
        let exception = self.decremented || self.devices.interrupt();
        cpu.pending = exception.into();
        if self.fault.is_some() || exception && cpu.msr & msr::EE != 0 {
            due = now;
        }
        self.end = due.max(now);
        cpu.cycles = (self.end - now) as i64;
    }

    /// After an instruction: look again if it may have changed what is due. `msr` is the register before it.
    #[inline]
    fn keep_up(&mut self, cpu: &mut Cpu, msr: u32) {
        if self.changed || self.fault.is_some() || cpu.msr != msr {
            self.schedule(cpu);
        }
    }

    fn now_of(&self, cpu: &Cpu) -> u64 {
        self.end.wrapping_sub(cpu.cycles as u64)
    }
}

impl<D: Devices> Host<D> {
    /// Hand over the blocks in the pipe.
    fn empty_pipe(&mut self) {
        // SAFETY: as in `write`.
        let pipe = unsafe { &mut *self.pipe };
        while pipe.count as usize >= BLOCK {
            let mut block = [0; BLOCK];
            block.copy_from_slice(&pipe.bytes[..BLOCK]);
            pipe.bytes.copy_within(BLOCK.., 0);
            pipe.count -= BLOCK as u32;
            self.changed |= self.devices.pipe(&self.ram, &block);
        }
    }
}

impl<D: Devices> Bus for Host<D> {
    fn read(&mut self, addr: u32, size: u32) -> u64 {
        let at = physical(addr);
        if at < RAM_SIZE && addr < LOCKED {
            return self.ram.number(at, size);
        }
        if let Some(place) = locked(addr, size) {
            let bytes = &self.locked[place];
            return bytes.iter().fold(0, |v, &b| v << 8 | u64::from(b));
        }
        if REGISTERS.contains(&at) {
            self.asked = true;
            if size == 8 {
                // The bus to the devices has 32 bits.
                return self.read(addr, 4) << 32 | self.read(addr + 4, 4);
            }
            return self
                .devices
                .read(&self.ram, at - REGISTERS.start, size, self.now);
        }
        self.nowhere(addr);
        0
    }

    fn write(&mut self, addr: u32, size: u32, value: u64) {
        let at = physical(addr);
        if at < RAM_SIZE && addr < LOCKED {
            self.ram.set_number(at, size, value);
        } else if let Some(place) = locked(addr, size) {
            let from = 8 - size as usize;
            self.locked[place].copy_from_slice(&value.to_be_bytes()[from..]);
        } else if (PIPE_ADDRESS..PIPE_ADDRESS + PIPE_SIZE).contains(&at) {
            // SAFETY: the machine's own pipe; nobody else has a reference to it, and no more than 8 bytes come to
            // less than a block.
            let pipe = unsafe { &mut *self.pipe };
            let (count, bytes) = (pipe.count as usize, value.to_be_bytes());
            let size = size as usize;
            pipe.bytes[count..count + size].copy_from_slice(&bytes[8 - size..]);
            pipe.count += size as u32;
            self.empty_pipe();
        } else if REGISTERS.contains(&at) && size == 8 {
            self.write(addr, 4, value >> 32);
            self.write(addr + 4, 4, value & 0xffff_ffff);
        } else if REGISTERS.contains(&at) {
            let at = at - REGISTERS.start;
            self.changed |= self.devices.write(&self.ram, at, size, value, self.now);
        } else {
            self.nowhere(addr);
        }
    }

    fn time(&mut self, cpu: &Cpu) -> u64 {
        (self.now_of(cpu) / TICK).wrapping_add(self.time)
    }

    fn set_time(&mut self, cpu: &Cpu, time: u64) {
        self.time = time.wrapping_sub(self.now_of(cpu) / TICK);
    }

    fn decrementer(&mut self, cpu: &Cpu) -> u32 {
        let (value, since) = self.decrementer;
        value.wrapping_sub(((self.now_of(cpu) - since) / TICK) as u32)
    }

    fn set_decrementer(&mut self, cpu: &mut Cpu, value: u32) {
        let now = self.now_of(cpu);
        self.decrementer = (value, now);
        // (Its exception comes when it goes from 0 to -1.)
        self.decrementer_due = now + (u64::from(value) + 1) * TICK;
        self.decremented = false;
        self.changed = true;
    }
}

impl<D> Drop for Host<D> {
    fn drop(&mut self) {
        // SAFETY: made from a box in `Machine::new`; the code that writes into it is not running.
        drop(unsafe { Box::from_raw(self.pipe) });
    }
}

impl<D> Host<D> {
    fn nowhere(&mut self, addr: u32) {
        let pc = self.pc;
        self.fault.get_or_insert(Fault::Nowhere { pc, addr });
    }
}

/// Where in the locked cache an access is.
fn locked(addr: u32, size: u32) -> Option<std::ops::Range<usize>> {
    let from = addr.wrapping_sub(LOCKED) as usize;
    let to = from.checked_add(size as usize)?;
    (to <= LOCKED_SIZE).then_some(from..to)
}

/// What a program of ours does when the game comes to an address: before the instruction there. If it sets another address
/// the game goes on at that one instead.
pub type Hook = Box<dyn FnMut(&mut Cpu, &Ram)>;

struct Hooked {
    pc: u32,
    hook: Hook,
    /// The translated function that begins there.
    function: Option<Lifted>,
}

pub struct Machine<D> {
    cpu: Box<Cpu>,
    hooks: Vec<Hooked>,
    host: Box<Host<D>>,
    code: Code,
    /// The state points to it.
    _helpers: Box<Helpers>,
}

/// SAFETY of the three helpers: translated code hands them the state it was entered with, whose `host` is the
/// machine's (`Machine::run`), and goes on only when they are done. No reference to either is alive then.
unsafe extern "C" fn read<D: Devices>(cpu: *mut Cpu, addr: u32, size: u32) -> u64 {
    // SAFETY: as above.
    let (cpu, host) = unsafe { (&mut *cpu, &mut *(*cpu).host.to.cast::<Host<D>>()) };
    host.now = host.now_of(cpu);
    let v = host.read(addr, size);
    // (What is read makes nothing due.)
    if host.fault.is_some() {
        host.schedule(cpu);
    }
    v
}

unsafe extern "C" fn write<D: Devices>(cpu: *mut Cpu, addr: u32, size: u32, value: u64) {
    // SAFETY: as above.
    let (cpu, host) = unsafe { (&mut *cpu, &mut *(*cpu).host.to.cast::<Host<D>>()) };
    host.now = host.now_of(cpu);
    host.write(addr, size, value);
    host.keep_up(cpu, cpu.msr);
}

unsafe extern "C" fn pipe<D: Devices>(cpu: *mut Cpu) {
    // SAFETY: as above.
    let (cpu, host) = unsafe { (&mut *cpu, &mut *(*cpu).host.to.cast::<Host<D>>()) };
    host.now = host.now_of(cpu);
    host.empty_pipe();
    host.keep_up(cpu, cpu.msr);
}

extern "C" fn fused(x: f64, y: f64, z: f64) -> f64 {
    // Two numbers of so few digits have a product that a double holds whole: then adding rounds once too. Nearly all are
    // singles, and not every host (no browser) has an instruction for the rest.
    const REST: u64 = (1 << 28) - 1;
    let product = x * y;
    let whole = (x.to_bits() | y.to_bits()) & REST == 0
        && product.is_finite()
        && (product.abs() > 1e-280 || x == 0.0 || y == 0.0);
    if whole {
        product + z
    } else {
        x.mul_add(y, z)
    }
}

unsafe extern "C" fn interpret<D: Devices>(cpu: *mut Cpu, word: u32) {
    // SAFETY: as above.
    let (cpu, host) = unsafe { (&mut *cpu, &mut *(*cpu).host.to.cast::<Host<D>>()) };
    host.now = host.now_of(cpu);
    host.pc = cpu.pc;
    let msr = cpu.msr;
    if let Err(stop) = rc_interp::run(cpu, host, word) {
        host.fault.get_or_insert(Fault::Stop(stop));
    }
    host.keep_up(cpu, msr);
}

impl<D: Devices> Machine<D> {
    pub fn new(devices: D, code: Code) -> Machine<D> {
        let helpers = Box::new(Helpers {
            read: Slot::new(read::<D>),
            write: Slot::new(write::<D>),
            pipe: Slot::new(pipe::<D>),
            fused: Slot::new(fused),
            interpret: Slot::new(interpret::<D>),
        });
        let pipe = Box::into_raw(Box::<Pipe>::default());
        let cpu = Box::new(Cpu {
            helpers: Slot::new(&*helpers),
            pipe: Slot::new(pipe),
            functions: Slot::new(code.table()),
            ..Cpu::default()
        });
        let host = Box::new(Host {
            pipe,
            ram: Ram::default(),
            locked: Box::new([0; LOCKED_SIZE]),
            devices,
            end: 0,
            now: 0,
            limit: 0,
            time: 0,
            decrementer: (u32::MAX, 0),
            decrementer_due: u64::MAX,
            decremented: false,
            fault: None,
            pc: 0,
            asked: false,
            changed: false,
        });
        Machine {
            cpu,
            hooks: Vec::new(),
            host,
            code,
            _helpers: helpers,
        }
    }

    pub fn cpu(&mut self) -> &mut Cpu {
        &mut self.cpu
    }

    pub fn ram(&self) -> &Ram {
        &self.host.ram
    }

    pub fn devices(&mut self) -> &mut D {
        &mut self.host.devices
    }

    /// In cycles since the start.
    pub fn now(&self) -> u64 {
        self.host.now_of(&self.cpu)
    }

    /// Set the time base, in ticks.
    pub fn set_time(&mut self, ticks: u64) {
        self.host.set_time(&self.cpu, ticks);
    }

    /// Run for about so many cycles.
    pub fn run(&mut self, cycles: u64) -> Result<(), Fault> {
        self.host.limit = self.now() + cycles;
        self.host.schedule(&mut self.cpu);
        loop {
            if self.cpu.cycles <= 0 && self.turn()? {
                return Ok(());
            }
            match self.code.at(self.cpu.pc) {
                Some(f) => {
                    self.enter(f);
                    match std::mem::take(&mut self.cpu.asks) {
                        0 => {}
                        asks::WAITING => self.wait(),
                        _ => self.host.schedule(&mut self.cpu),
                    }
                }
                None => self.hooked(),
            }
        }
    }

    /// Something is due, or went wrong. True: the run is over.
    fn turn(&mut self) -> Result<bool, Fault> {
        let (cpu, host) = (&mut *self.cpu, &mut *self.host);
        if let Some(fault) = host.fault.take() {
            return Err(fault);
        }
        let now = host.now_of(cpu);
        if now >= host.limit {
            return Ok(true);
        }
        host.devices.advance(&host.ram, now);
        if now >= host.decrementer_due {
            host.decrementer_due = u64::MAX;
            host.decremented = true;
        }
        if cpu.msr & msr::EE != 0 {
            let back = cpu.pc;
            if host.devices.interrupt() {
                cpu.exception(0x500, back);
            } else if host.decremented {
                host.decremented = false;
                cpu.exception(0x900, back);
            }
        }
        host.schedule(cpu);
        Ok(false)
    }

    #[inline]
    fn enter(&mut self, f: Lifted) {
        // (For messages: where it was about.)
        self.host.pc = self.cpu.pc;
        let ram = self.host.ram.pointer();
        self.cpu.host = Slot::new((&raw mut *self.host).cast::<c_void>());
        let cpu = &raw mut *self.cpu;
        // SAFETY: `code` gives functions for their own entries only; the state is this machine's, `host` is set, and the
        // memory has the size the code expects (`Ram`).
        unsafe { f(cpu, ram) };
    }

    /// Call `hook` each time the game comes to `pc`, where a function must begin: only those are come to by way of
    /// the dispatcher. It costs nothing elsewhere.
    pub fn hook(&mut self, pc: u32, hook: Hook) {
        let function = self.code.take(pc);
        self.hooks.push(Hooked { pc, hook, function });
    }

    /// There is no translated code: a hook has it, or it is interpreted.
    fn hooked(&mut self) {
        let pc = self.cpu.pc;
        let Some(h) = self
            .hooks
            .iter_mut()
            .find(|h| physical(h.pc) == physical(pc))
        else {
            return self.step();
        };
        (h.hook)(&mut self.cpu, &self.host.ram);
        if self.cpu.pc != pc {
            return;
        }
        match h.function {
            Some(f) => self.enter(f),
            None => self.step(),
        }
    }

    /// A loop only looks whether something changed. If that is memory, nothing does before something is due:
    /// go there at once. A device is asked again, as its answer may come with the time alone.
    fn wait(&mut self) {
        if !std::mem::take(&mut self.host.asked) {
            self.cpu.cycles = self.cpu.cycles.min(0);
        }
    }

    fn step(&mut self) {
        let (cpu, host) = (&mut *self.cpu, &mut *self.host);
        host.now = host.now_of(cpu);
        host.pc = cpu.pc;
        cpu.cycles -= 1;
        let msr = cpu.msr;
        if let Err(stop) = rc_interp::step(cpu, host) {
            host.fault.get_or_insert(Fault::Stop(stop));
        }
        host.keep_up(cpu, msr);
    }
}

/// The special registers' values a program finds when it is started.
pub fn started(cpu: &mut Cpu) {
    cpu.spr[spr::PVR] = 0x0008_3214;
    // Paired singles, the locked cache and the write gatherer are on.
    cpu.spr[spr::HID2] = 0xe000_0000;
    cpu.spr[spr::WPAR] = 0x0c00_8000;
    cpu.msr = 0x2030;
}

#[cfg(test)]
mod tests {
    /// Rounded once, however it is done: numbers of all sizes, singles and others, and what is none.
    #[test]
    fn fused_is_exact() {
        let mut seed = 1u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let odd = [
            0.0,
            -0.0,
            f64::INFINITY,
            f64::NAN,
            1e-300,
            f64::MIN_POSITIVE,
            1.0,
            -1.0,
        ];
        for i in 0..300_000u32 {
            let mut one = |n: u32| match (i + n) % 5 {
                0 => f64::from_bits(next()),
                1 => odd[next() as usize % odd.len()],
                _ => f64::from(f32::from_bits(next() as u32)),
            };
            let (x, y, z) = (one(0), one(1), one(2));
            let (a, b) = (super::fused(x, y, z), x.mul_add(y, z));
            let same = a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan();
            assert!(same, "{x:e} {y:e} {z:e}");
        }
    }
}
