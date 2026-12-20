// SPDX-License-Identifier: MIT
//! 60 fields a second, without being asked.
//!
//! The European game asks at each start whether the television can do that. Not after a restart: it has noted in its memory
//! then that the player was asked, and what was said. So it is told of a restart here, with the answer noted
//! (docs/RESEARCH.md, "How it starts").

use rc_runtime::{physical, Cpu, Machine, Ram};

/// How the SDK says that the game has started itself again.
const RESTART: u32 = 0x8000_0000;
/// The register with the place of the notes when it is asked for that: 60 fields, and that the player was asked.
const NOTES: usize = 30;

fn started(cpu: &mut Cpu, ram: &Ram, asked_at: u32) {
    // (Others ask too, and get the truth.)
    if cpu.lr != asked_at {
        return;
    }
    let notes = physical(cpu.gpr[NOTES]);
    ram.set_number(notes, 1, 1);
    ram.set_number(notes + 1, 1, 1);
    cpu.gpr[3] = RESTART;
    cpu.pc = cpu.lr;
}

/// Put it into the game: the function that says how the console was started, and where the answer goes.
pub fn install<D: rc_runtime::Devices>(machine: &mut Machine<D>, [function, asked_at]: [u32; 2]) {
    machine.hook(
        function,
        Box::new(move |cpu, ram| started(cpu, ram, asked_at)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_where_the_question_depends_on_it() {
        let (mut cpu, ram) = (Cpu::default(), Ram::default());
        (cpu.pc, cpu.lr, cpu.gpr[NOTES]) = (0x100, 0x200, 0x8000_1000);
        started(&mut cpu, &ram, 0x300);
        assert_eq!((cpu.pc, ram.number(0x1000, 2)), (0x100, 0));
        started(&mut cpu, &ram, 0x200);
        assert_eq!((cpu.pc, cpu.gpr[3]), (0x200, RESTART));
        assert_eq!(ram.number(0x1000, 2), 0x101);
    }
}
