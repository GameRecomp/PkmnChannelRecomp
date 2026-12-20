// SPDX-License-Identifier: MIT
//! The game's saved games. It writes one file to the memory card: its own variables and flags, and a picture. Here that
//! is read from a card ([`card::read`]), told as JSON with a name for everything ([`json`]), and put on a card again
//! ([`card::write`]). What each part means was worked out from the game's scripts: docs/RESEARCH.md, "Saved games".

mod block;
pub mod card;
mod fields;
pub mod json;
pub mod names;
mod time;

/// How many of its variables the game keeps. They have numbers from 1 on.
pub const VARIABLES: usize = 3257;
/// The first three are about the others.
const VERSION: usize = 1;
const SUM: usize = 2;
const COUNT: usize = 3;
/// When it was saved.
const SAVED_AT: usize = 389;
/// The version of the European game's saved games.
const THIS_VERSION: i32 = 32;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    Whole(i32),
    Real(f32),
    /// Not one of the game's: where it keeps bytes over its variables, their types are some as well.
    Other(u8, [u8; 4]),
}

impl Default for Value {
    fn default() -> Value {
        Value::Whole(0)
    }
}

impl Value {
    fn whole(self) -> i32 {
        match self {
            Value::Whole(n) => n,
            Value::Real(x) => x as i32,
            Value::Other(..) => 0,
        }
    }

    fn from_raw([kind, a, b, c, d]: [u8; SIZE]) -> Value {
        let four = [a, b, c, d];
        match kind {
            0 => Value::Whole(i32::from_be_bytes(four)),
            1 => Value::Real(f32::from_be_bytes(four)),
            _ => Value::Other(kind, four),
        }
    }
}

/// A saved game.
#[derive(Debug, Clone, PartialEq)]
pub struct Save {
    /// By number; the first is not used.
    variables: Vec<Value>,
    /// What was painted last, as the game packs it: JPEG's data without its tables.
    pub picture: Vec<u8>,
}

impl Default for Save {
    fn default() -> Save {
        let mut save = Save {
            variables: vec![Value::default(); VARIABLES + 1],
            picture: Vec::new(),
        };
        save.set(VERSION, Value::Whole(THIS_VERSION));
        save.set(COUNT, Value::Whole(VARIABLES as i32));
        save
    }
}

/// A variable on the card: its type and four bytes.
const SIZE: usize = 5;
/// What the sum is made of begins here.
const SUMMED: usize = 8 * SIZE;

impl Save {
    pub fn get(&self, number: usize) -> Value {
        self.variables[number]
    }

    pub fn set(&mut self, number: usize, value: Value) {
        self.variables[number] = value;
    }

    /// The variables as the game has them in its memory.
    fn bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(VARIABLES * SIZE);
        for v in 1..=VARIABLES {
            bytes.extend(self.raw(v));
        }
        let sum = bytes[SUMMED..].iter().fold(0, |a, b| a ^ b);
        bytes[(SUM - 1) * SIZE..][..SIZE].copy_from_slice(&[0, 0, 0, 0, sum]);
        bytes
    }

    /// Back from them; none if their sum is another.
    fn from_bytes(bytes: &[u8]) -> Option<Save> {
        let mut save = Save::default();
        for (i, b) in bytes.as_chunks().0.iter().take(VARIABLES).enumerate() {
            save.variables[i + 1] = Value::from_raw(*b);
        }
        // (An older game may have kept fewer; the game takes the others as 0.)
        let count = usize::try_from(save.get(COUNT).whole()).ok()?;
        if !(SUMMED / SIZE..=VARIABLES).contains(&count) {
            return None;
        }
        let sum = bytes[SUMMED..count * SIZE].iter().fold(0, |a, b| a ^ b);
        if save.get(SUM).whole() != i32::from(sum) {
            return None;
        }
        save.variables[count + 1..].fill(Value::default());
        save.set(COUNT, Value::Whole(VARIABLES as i32));
        save.set(SUM, Value::default());
        Some(save)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_as_bytes() {
        let mut save = Save::default();
        save.set(251, Value::Whole(-3));
        save.set(252, Value::Real(1.5));
        let mut bytes = save.bytes();
        assert_eq!(bytes.len(), 16285);
        assert_eq!(Save::from_bytes(&bytes), Some(save));
        bytes[5000] ^= 4;
        assert_eq!(Save::from_bytes(&bytes), None);
    }
}
