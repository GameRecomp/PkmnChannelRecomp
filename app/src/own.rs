// SPDX-License-Identifier: MIT
//! The game's own settings are in our menu.
//!
//! The game has them in its title's options: rumble, surround sound, the language, each with questions. There our menu is
//! opened instead, and what is set in it is done as the game would do it, by its own functions (docs/RESEARCH.md,
//! "Settings").

use rc_manifest::Settings as At;
use rc_runtime::{physical, Cpu, Machine, Ram, CLOCK};
use std::cell::RefCell;
use std::rc::Rc;

/// What the scripts call global flags, 32 in a variable of five bytes: a kind, and a number. The first variable with some.
const FLAGS: u32 = 9;
const VARIABLE: u32 = 5;
const NO_RUMBLE: u32 = 524;
const SURROUND: u32 = 618;
/// How the first of a panel's fields is told.
const FIRST: u32 = 1;
/// B is held so long to leave the options.
const LEAVES: u64 = CLOCK / 15;

/// What the player has set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Wanted {
    pub rumble: bool,
    pub surround: bool,
    /// The console's number for it.
    pub language: u8,
}

/// The registers before a function of the game was called between two others.
struct Before {
    pc: u32,
    lr: u32,
    ctr: u32,
    gpr: [u32; 32],
    fpr: [[u64; 2]; 32],
    cr: [u8; 8],
    flags: [u8; 4],
    fpscr: u32,
}

pub struct Own {
    at: At,
    /// None: they are the game's affair.
    pub wanted: Option<Wanted>,
    /// The player has chosen the settings in the game's options.
    pub chosen: bool,
    /// The options are on the screen: the language can be changed now.
    pub here: bool,
    /// The panel that was made last is the options'.
    options: bool,
    before: Option<Before>,
    /// The panel is about to be hidden, and must not be.
    stays: bool,
    surround: bool,
    /// The options are in the language before, so they are left.
    old: bool,
    leaves: Option<u64>,
}

/// A text of the game's; none is like another if there is none.
fn same(ram: &Ram, a: u32, b: u32) -> bool {
    let at = |text: u32, i: u32| ram.number(physical(text) + i, 1);
    if a == 0 || b == 0 || at(a, 0) == 0 {
        return false;
    }
    (0..100)
        .take_while(|&i| i == 0 || at(a, i - 1) != 0)
        .all(|i| at(a, i) == at(b, i))
}

impl Own {
    fn new(at: At) -> Own {
        Own {
            at,
            wanted: None,
            chosen: false,
            here: false,
            options: false,
            before: None,
            stays: false,
            surround: false,
            old: false,
            leaves: None,
        }
    }

    /// Let the game run `function` before it goes on here: then it comes here again.
    fn call(&mut self, cpu: &mut Cpu, function: u32, with: [u32; 4]) {
        self.before = Some(Before {
            pc: cpu.pc,
            lr: cpu.lr,
            ctr: cpu.ctr,
            gpr: cpu.gpr,
            fpr: cpu.fpr,
            cr: cpu.cr,
            flags: [cpu.ca, cpu.ov, cpu.so, cpu.count],
            fpscr: cpu.fpscr,
        });
        cpu.gpr[3..7].copy_from_slice(&with);
        (cpu.lr, cpu.pc) = (cpu.pc, function);
    }

    /// What the function gave back that was called here, if one was; all is as before it then.
    fn called(&mut self, cpu: &mut Cpu) -> Option<u32> {
        let b = self.before.take_if(|b| b.pc == cpu.pc)?;
        let result = cpu.gpr[3];
        (cpu.lr, cpu.ctr, cpu.cr, cpu.fpscr) = (b.lr, b.ctr, b.cr, b.fpscr);
        (cpu.gpr, cpu.fpr) = (b.gpr, b.fpr);
        [cpu.ca, cpu.ov, cpu.so, cpu.count] = b.flags;
        Some(result)
    }

    /// A panel is made: the sixth register has its title, the eighth its fields' texts. The options' first one is for the
    /// settings, in whatever language.
    fn panel(&mut self, cpu: &mut Cpu, ram: &Ram) {
        let [function, text] = self.at.text;
        match self.called(cpu) {
            Some(settings) => {
                let first = ram.word(physical(cpu.gpr[8]));
                self.options = same(ram, settings, first);
            }
            None if self.wanted.is_some() => self.call(cpu, function, [text, 0, 0, 0]),
            None => self.options = false,
        }
    }

    /// A panel tells its script which field was pressed.
    fn pressed(&mut self, cpu: &mut Cpu) {
        let ours = self.wanted.is_some() && self.options;
        if ours && cpu.lr == self.at.pressed[1] && cpu.gpr[4] == FIRST {
            (self.chosen, self.stays) = (true, true);
            cpu.pc = cpu.lr;
        }
    }

    /// It is hidden then.
    fn hidden(&mut self, cpu: &mut Cpu) {
        if std::mem::take(&mut self.stays) {
            cpu.pc = cpu.lr;
        }
    }

    /// Set one of the global flags; whether it was another.
    fn flag(&self, ram: &Ram, flag: u32, on: bool) -> bool {
        let at = physical(self.at.variables) + (FLAGS + flag / 32) * VARIABLE;
        let bit = 1 << (flag % 32);
        let before = ram.number(at + 1, 4) as u32;
        if (before & bit != 0) == on {
            return false;
        }
        ram.set_number(at, 1, 0);
        ram.set_number(at + 1, 4, u64::from(before ^ bit));
        true
    }

    /// Once for each of the game's steps, between two parts of it.
    fn step(&mut self, cpu: &mut Cpu, ram: &Ram) {
        self.called(cpu);
        let Some(wanted) = self.wanted else { return };
        let [shown, language, busy] = self.at.state.map(physical);
        self.here = self.options && ram.number(shown, 1) != 0;
        // (They are kept with the game, which may have been another player's.)
        self.flag(ram, NO_RUMBLE, !wanted.rumble);
        let other = self.flag(ram, SURROUND, wanted.surround);
        if other || self.surround != wanted.surround {
            self.surround = wanted.surround;
            let on = u32::from(wanted.surround);
            return self.call(cpu, self.at.surround, [on, 0, 0, 0]);
        }
        if ram.word(busy) != 0 || !self.here {
            return;
        }
        if ram.word(language) != u32::from(wanted.language) {
            self.old = true;
            let to = u32::from(wanted.language);
            return self.call(cpu, self.at.language, [to, 0, 0, 0]);
        }
        if std::mem::take(&mut self.old) {
            self.leaves = Some(0);
        }
    }

    /// Whether B is pressed to leave the options.
    pub fn leaves(&mut self, now: u64) -> bool {
        match self.leaves {
            Some(0) => self.leaves = Some(now + LEAVES),
            Some(until) if now >= until => self.leaves = None,
            _ => {}
        }
        self.leaves.is_some()
    }
}

/// Put it into the game.
pub fn install<D: rc_runtime::Devices>(machine: &mut Machine<D>, at: &At) -> Rc<RefCell<Own>> {
    let own = Rc::new(RefCell::new(Own::new(at.clone())));
    let mut hook = |pc, what: fn(&mut Own, &mut Cpu, &Ram)| {
        let own = own.clone();
        machine.hook(
            pc,
            Box::new(move |cpu, ram| what(&mut own.borrow_mut(), cpu, ram)),
        );
    };
    hook(at.panel, Own::panel);
    hook(at.pressed[0], |own, cpu, _| own.pressed(cpu));
    hook(at.hidden, |own, cpu, _| own.hidden(cpu));
    hook(at.step, Own::step);
    own
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: At = At {
        panel: 0x8000_0100,
        pressed: [0x8000_0200, 0x8000_0210],
        hidden: 0x8000_0300,
        step: 0x8000_0400,
        text: [0x8000_0500, 77],
        surround: 0x8000_0600,
        language: 0x8000_0700,
        variables: 0x8000_1000,
        state: [0x8000_2000, 0x8000_2004, 0x8000_2008],
    };

    fn bench() -> (Own, Cpu, Ram) {
        let mut own = Own::new(AT);
        own.wanted = Some(Wanted {
            rumble: true,
            surround: false,
            language: 0,
        });
        (own, Cpu::default(), Ram::default())
    }

    /// A panel whose first field has this text; the game's text for the settings is "Set".
    fn panel(own: &mut Own, cpu: &mut Cpu, ram: &Ram, first: &[u8]) {
        ram.write(0x3000, b"Set\0");
        ram.write(0x3100, first);
        ram.set_word(0x3200, 0x8000_3100);
        (cpu.pc, cpu.lr, cpu.gpr[8]) = (AT.panel, 5, 0x8000_3200);
        own.panel(cpu, ram);
        assert_eq!((cpu.pc, cpu.lr, cpu.gpr[3]), (AT.text[0], AT.panel, 77));
        (cpu.pc, cpu.gpr[3], cpu.gpr[8]) = (AT.panel, 0x8000_3000, 0);
        own.panel(cpu, ram);
        assert_eq!((cpu.pc, cpu.lr, cpu.gpr[8]), (AT.panel, 5, 0x8000_3200));
    }

    #[test]
    fn the_games_settings_are_ours() {
        let (mut own, mut cpu, ram) = bench();
        let mut press = |own: &mut Own, first: &[u8], field| {
            panel(own, &mut cpu, &ram, first);
            (cpu.pc, cpu.lr, cpu.gpr[4]) = (AT.pressed[0], AT.pressed[1], field);
            own.pressed(&mut cpu);
            let skipped = cpu.pc == cpu.lr;
            (cpu.pc, cpu.lr) = (AT.hidden, 9);
            own.hidden(&mut cpu);
            assert_eq!(cpu.pc == cpu.lr, skipped);
            assert_eq!(std::mem::take(&mut own.chosen), skipped);
            skipped
        };
        assert!(press(&mut own, b"Set\0", 1));
        // Another field, another panel, one whose text only begins like that.
        assert!(!press(&mut own, b"Set\0", 2));
        assert!(!press(&mut own, b"Rumble\0", 1));
        assert!(!press(&mut own, b"Settle\0", 1));
        // Nobody has set anything: it is the game's affair.
        own.wanted = None;
        (own.options, cpu.pc, cpu.lr) = (true, AT.pressed[0], AT.pressed[1]);
        cpu.gpr[4] = 1;
        own.pressed(&mut cpu);
        assert_eq!((cpu.pc, own.chosen), (AT.pressed[0], false));
    }

    #[test]
    fn what_is_set_is_done() {
        let (mut own, mut cpu, ram) = bench();
        let mut step = |own: &mut Own| {
            (cpu.pc, cpu.lr) = (AT.step, 5);
            own.step(&mut cpu, &ram);
            let called = (cpu.pc != AT.step).then_some((cpu.pc, cpu.gpr[3]));
            if called.is_some() {
                // It comes back, and nothing else is to be done.
                assert_eq!(cpu.lr, AT.step);
                if cpu.pc == AT.language {
                    ram.set_word(0x2004, cpu.gpr[3]);
                    ram.set_word(0x2008, 1);
                }
                cpu.pc = AT.step;
                own.step(&mut cpu, &ram);
                assert_eq!(cpu.lr, 5);
            }
            called
        };
        let flag = |flag: u32| {
            let at = 0x1000 + 5 * (9 + flag / 32) + 1;
            ram.number(at, 4) >> (flag % 32) & 1
        };
        assert_eq!(step(&mut own), None);
        let set = |own: &mut Own, rumble, surround, language| {
            own.wanted = Some(Wanted {
                rumble,
                surround,
                language,
            });
        };
        set(&mut own, false, true, 3);
        assert_eq!(step(&mut own), Some((AT.surround, 1)));
        assert_eq!((flag(NO_RUMBLE), flag(SURROUND)), (1, 1));
        // The language waits until the options are shown, and they are left then.
        assert_eq!(step(&mut own), None);
        own.options = true;
        ram.set_number(0x2000, 1, 1);
        assert_eq!(step(&mut own), Some((AT.language, 3)));
        assert_eq!(step(&mut own), None);
        assert!(!own.leaves(1));
        ram.set_word(0x2008, 0);
        assert_eq!(step(&mut own), None);
        assert!(own.leaves(2) && own.leaves(3) && !own.leaves(2 + LEAVES));
        // A game of somebody who wants it otherwise.
        ram.write(0x1000, &[0; 200]);
        assert_eq!(step(&mut own), Some((AT.surround, 1)));
        assert_eq!((flag(NO_RUMBLE), flag(SURROUND)), (1, 1));
    }
}
