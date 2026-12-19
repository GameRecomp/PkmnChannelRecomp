// SPDX-License-Identifier: MIT
//! Divides a DOL's code into functions and finds every place it can be entered.
//!
//! Every word of the code sections belongs to one function. How well the borders are guessed only
//! decides how fast the code is: a branch that leaves its function goes through the dispatcher, and its target is
//! made an entry. What must be complete are the entries, so every address that is written down
//! anywhere is one. A place that is missed all the same is run by the interpreter until it comes to an entry.

use rc_disc::Dol;
use rc_ppc::{Ins, Op};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    pub start: u32,
    /// Behind the last instruction.
    pub end: u32,
    /// Where it can be entered, in order; the start is the first.
    pub entries: Vec<u32>,
}

/// Where code goes after an instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flow {
    /// Where a branch goes, if the word says it.
    pub target: Option<u32>,
    /// It leaves the function to come back behind itself.
    pub call: bool,
    /// What is behind it may be next (for a call: after it).
    pub falls: bool,
    /// The dispatcher must look before the next instruction: an exception may be due, or it was the last one.
    pub returns: bool,
}

/// What an instruction that ends a block does; none if the next one simply follows.
pub fn flow(word: u32, pc: u32) -> Option<Flow> {
    let i = Ins(word);
    // "Branch always" in its conditional forms.
    let always = i.bo() & 0x14 == 0x14;
    let branch = |target, conditional: bool| Flow {
        target,
        call: i.lk(),
        falls: conditional || i.lk(),
        returns: false,
    };
    Some(match i.op() {
        Op::B => branch(Some(i.target(pc)), false),
        Op::Bc => branch(Some(i.conditional_target(pc)), !always),
        Op::Bclr | Op::Bcctr => branch(None, !always),
        Op::Sc | Op::Mtmsr | Op::Tw | Op::Twi => Flow {
            target: None,
            call: false,
            falls: true,
            returns: true,
        },
        Op::Rfi | Op::Illegal => Flow {
            target: None,
            call: false,
            falls: false,
            returns: true,
        },
        _ => return None,
    })
}

/// The functions, in order.
pub fn functions(dol: &Dol) -> Vec<Function> {
    let written = written(dol);
    let mut starts = BTreeSet::from([dol.entry]);
    let mut entries = written.clone();
    entries.insert(dol.entry);
    for s in dol.code() {
        starts.insert(s.addr);
        for (pc, word) in s.words() {
            let Some(f) = flow(word, pc) else { continue };
            if f.call {
                // (A call of the next instruction only asks where it is.)
                starts.extend(
                    f.target
                        .filter(|&t| t != pc + 4 && dol.instruction(t).is_some()),
                );
            }
            if f.call || f.returns {
                entries.insert(pc + 4);
            }
        }
    }
    entries.extend(&starts);
    split(dol, &mut starts, &written);
    let mut functions = Vec::new();
    for s in dol.code() {
        let end = s.addr + (s.data.len() as u32 & !3);
        let inside: Vec<u32> = starts.range(s.addr..end).copied().collect();
        for (i, &start) in inside.iter().enumerate() {
            let end = inside.get(i + 1).copied().unwrap_or(end);
            functions.push((start, end));
        }
    }
    for &(start, end) in &functions {
        for pc in (start..end).step_by(4) {
            let target =
                flow(dol.instruction(pc).expect("in a section"), pc).and_then(|f| f.target);
            // Where a loop begins time is looked at; other functions are entered from outside.
            entries.extend(target.filter(|&t| t <= pc || t >= end));
        }
    }
    functions
        .into_iter()
        .map(|(start, end)| Function {
            start,
            end,
            entries: entries.range(start..end).copied().collect(),
        })
        .collect()
}

/// Every address of an instruction that is written down: a word in the data, or put together by two
/// instructions.
fn written(dol: &Dol) -> BTreeSet<u32> {
    let is_code = |a: &u32| dol.instruction(*a).is_some();
    let mut found = BTreeSet::new();
    for s in dol.sections.iter().filter(|s| !s.code) {
        found.extend(s.words().map(|w| w.1).filter(is_code));
    }
    for s in dol.code() {
        // What each register's upper half was set to last. (Wrong guesses cost next to nothing.)
        let mut upper = [None::<u32>; 32];
        for (_, word) in s.words() {
            let i = Ins(word);
            match i.op() {
                Op::Addis => upper[i.d()] = (i.a() == 0).then_some(i.uimm() << 16),
                Op::Addi => {
                    let a = upper[i.a()].map(|u| u.wrapping_add(i.simm() as u32));
                    found.extend(a.filter(is_code));
                }
                Op::Ori => found.extend(upper[i.d()].map(|u| u | i.uimm()).filter(is_code)),
                _ => {}
            }
        }
    }
    found
}

/// Functions that are only reached through pointers begin at a written address behind the end of
/// another, over which no branch goes. (The cases of a `switch` are such addresses too, but for the branches.)
fn split(dol: &Dol, starts: &mut BTreeSet<u32>, written: &BTreeSet<u32>) {
    let known: Vec<u32> = starts.iter().copied().collect();
    for (i, &start) in known.iter().enumerate() {
        let s = dol
            .code()
            .find(|s| s.contains(start))
            .expect("a start is in the code");
        let end = known
            .get(i + 1)
            .copied()
            .unwrap_or(u32::MAX)
            .min(s.end() & !3);
        // How many branches go over each place between two instructions.
        let mut over = vec![0i32; (end - start) as usize / 4 + 1];
        let at = |a: u32| (a - start) as usize / 4;
        for pc in (start..end).step_by(4) {
            let f = flow(dol.instruction(pc).expect("in the code"), pc);
            // (A plain branch to the start is another function's last call.)
            let last_call = f.is_some_and(|f| !f.falls && f.target == Some(start));
            let inside = |t: &u32| (start..end).contains(t) && !last_call;
            if let Some(t) = f.and_then(|f| f.target).filter(inside) {
                let (from, to) = (at(pc.min(t)), at(pc.max(t)));
                over[from + 1] += 1;
                over[to + 1] -= 1;
            }
        }
        let mut open = 0;
        for pc in (start..end).step_by(4).skip(1) {
            open += over[at(pc)];
            let before = flow(dol.instruction(pc - 4).expect("in the code"), pc - 4);
            let ended = before.is_some_and(|f| !f.falls);
            if open == 0 && ended && written.contains(&pc) {
                starts.insert(pc);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rc_disc::Section;

    const BLR: u32 = 0x4e80_0020;
    const NOP: u32 = 0x6000_0000;

    fn dol(code: &[u32], data: &[u32]) -> Dol {
        let section = |code, addr, words: &[u32]| Section {
            code,
            addr,
            data: words.iter().flat_map(|w| w.to_be_bytes()).collect(),
        };
        Dol {
            sections: vec![section(true, 0x1000, code), section(false, 0x2000, data)],
            bss: (0, 0),
            entry: 0x1000,
        }
    }

    #[test]
    fn functions_begin_where_they_are_called() {
        let code = [
            0x4800_0009, // 1000 bl 1008
            BLR,         // 1004
            NOP,         // 1008
            0x4200_fffc, // 100c bdnz 1008
            BLR,         // 1010
            NOP,         // 1014 only a pointer leads here
            0x4bff_fff0, // 1018 b 1008
        ];
        let f = functions(&dol(&code, &[7, 0x1014, 0x1015]));
        let got: Vec<_> = f
            .iter()
            .map(|f| (f.start, f.end, f.entries.clone()))
            .collect();
        assert_eq!(
            got,
            [
                (0x1000, 0x1008, vec![0x1000, 0x1004]),
                (0x1008, 0x1014, vec![0x1008]),
                (0x1014, 0x101c, vec![0x1014]),
            ]
        );
    }

    #[test]
    fn cases_stay_in_their_function() {
        let code = [
            0x4e80_0420, // 1000 bctr
            0x4800_000c, // 1004 b 1010
            NOP,         // 1008
            0x4800_0004, // 100c b 1010
            BLR,         // 1010
        ];
        let f = functions(&dol(&code, &[0x1004, 0x1008]));
        // (The first case has nothing that holds it to the branch before it, and it is no harm.)
        assert!(f.iter().all(|f| f.start != 0x1008));
        assert!(f.iter().any(|f| f.entries.contains(&0x1008)));
    }

    #[test]
    fn addresses_put_together_are_entries() {
        let code = [
            0x3c60_0000, // lis r3, 0
            0x3863_100c, // addi r3, r3, 0x100c
            BLR,
            NOP,
            BLR,
        ];
        let f = functions(&dol(&code, &[]));
        assert_eq!(
            f.iter().map(|f| f.start).collect::<Vec<_>>(),
            [0x1000, 0x100c]
        );
    }
}
