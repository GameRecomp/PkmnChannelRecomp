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
    /// Those that are only entered to go on where it was interrupted: where its loops begin, and where it first
    /// needs the floating-point unit, which may be switched off.
    pub loops: Vec<u32>,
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
    let mut loops = BTreeSet::new();
    for &(start, end) in &functions {
        for pc in (start..end).step_by(4) {
            let target =
                flow(dol.instruction(pc).expect("in a section"), pc).and_then(|f| f.target);
            match target {
                // Other functions are entered from outside.
                Some(t) if !(start..end).contains(&t) => {
                    entries.insert(t);
                }
                // Where a loop begins time is looked at.
                Some(t) if t <= pc => {
                    loops.insert(t);
                }
                _ => {}
            }
        }
    }
    loops.retain(|l| !entries.contains(l));
    entries.extend(&loops);
    for &(start, end) in &functions {
        let needed = floats(dol, start, end, &entries);
        loops.extend(needed.iter().filter(|n| !entries.contains(n)));
        entries.extend(needed);
    }
    functions
        .into_iter()
        .map(|(start, end)| Function {
            start,
            end,
            entries: entries.range(start..end).copied().collect(),
            loops: loops.range(start..end).copied().collect(),
        })
        .collect()
}

/// The blocks of a function (from `start` to `end`) with floating-point instructions that can be come to without any
/// such before: there somebody has to look whether the unit is on. It can only be switched off
/// where the function is left and entered again.
fn floats(dol: &Dol, start: u32, end: u32, entries: &BTreeSet<u32>) -> Vec<u32> {
    let word = |pc| dol.instruction(pc).expect("in the code");
    let mut leaders: BTreeSet<u32> = entries.range(start..end).copied().collect();
    for pc in (start..end).step_by(4) {
        if let Some(f) = flow(word(pc), pc) {
            leaders.extend(f.target.filter(|t| (start..end).contains(t)));
            leaders.insert(pc + 4);
        }
    }
    leaders.remove(&end);
    // Each block: whether it has any, and where it goes.
    let leaders: Vec<u32> = leaders.into_iter().collect();
    let place = |a: u32| leaders.binary_search(&a).ok();
    let mut blocks = Vec::new();
    for (i, &from) in leaders.iter().enumerate() {
        let to = leaders.get(i + 1).copied().unwrap_or(end);
        let has = (from..to).step_by(4).any(|pc| Ins(word(pc)).is_float());
        let next = match flow(word(to - 4), to - 4) {
            None => vec![to],
            Some(f) if f.call => vec![],
            Some(f) => f.target.into_iter().chain(f.falls.then_some(to)).collect(),
        };
        blocks.push((has, next.into_iter().filter_map(place).collect::<Vec<_>>()));
    }
    // Where it may be off: at the entries, and behind blocks that do not need it.
    let mut off: Vec<bool> = leaders.iter().map(|l| entries.contains(l)).collect();
    let mut waiting: Vec<usize> = (0..off.len()).filter(|&i| off[i]).collect();
    while let Some(i) = waiting.pop() {
        let (has, next) = &blocks[i];
        if !has {
            for &n in next
                .iter()
                .filter(|&&n| !std::mem::replace(&mut off[n], true))
            {
                waiting.push(n);
            }
        }
    }
    let needed = leaders.iter().zip(&blocks).zip(&off);
    needed
        .filter(|((_, b), off)| b.0 && **off)
        .map(|((l, _), _)| *l)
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
    fn floating_point_is_looked_for_once() {
        let code = [
            0x2c03_0000, // 1000 cmpwi r3, 0
            0x4182_000c, // 1004 beq 1010
            0xc023_0000, // 1008 lfs f1, 0(r3)
            0xc043_0004, // 100c lfs f2, 4(r3)
            0xec21_102a, // 1010 fadds: also come to without
            0x4082_0008, // 1014 bne 101c
            0xec21_102a, // 1018 fadds: only from there
            BLR,
        ];
        let f = functions(&dol(&code, &[]));
        assert_eq!(f[0].entries, [0x1000, 0x1008, 0x1010]);
        assert_eq!(f[0].loops, [0x1008, 0x1010]);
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
