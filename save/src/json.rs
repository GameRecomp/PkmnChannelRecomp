// SPDX-License-Identifier: MIT
//! A saved game as JSON: everything the game keeps, each thing by its name.
//!
//! A name that is left out means 0, no or none, so a file may be as short as one likes. What has no name, as the game
//! never uses it, is told under `unnamed` if there is something in it, so nothing is ever lost.

use crate::fields::{fields, At, MINI, MINI_SIZE};
use crate::{card, time, Save, Value, COUNT, SIZE, SUM, VARIABLES, VERSION};
use serde_json::{json, Map, Value as Json};
use std::fmt::Write;

const FORMAT: &str = "pkmnchannel-save";
const FORMAT_VERSION: i64 = 1;
const UNNAMED: &str = "unnamed";

/// The letters 0x80 to 0x9f of the console's western texts; the others are Unicode's first 256.
const LETTERS: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

/// What is asked of a saved game while it is told: the bits that are still to be told are kept.
struct Teller<'a> {
    save: &'a Save,
    left: Vec<u32>,
}

impl Teller<'_> {
    /// The variable's value; nothing of it is left to be told.
    fn take(&mut self, v: usize) -> Value {
        self.left[v] = 0;
        self.save.get(v)
    }

    fn value(&mut self, at: At) -> Json {
        match at {
            At::Number(v) => number(self.take(v)),
            At::Time(v) => match self.take(v) {
                Value::Whole(0) => Json::Null,
                Value::Whole(n) => time::told(n).into(),
                real => number(real),
            },
            At::Choice(v, names) => match self.take(v) {
                Value::Whole(n) => match usize::try_from(n).ok().and_then(|n| names.get(n)) {
                    // (Number 0 is the first one's, or nobody's.)
                    Some(&name) if !name.is_empty() => name.into(),
                    _ if n == 0 => Json::Null,
                    _ => n.into(),
                },
                real => number(real),
            },
            At::Yes(v) => match self.take(v) {
                Value::Whole(n @ (0 | 1)) => (n == 1).into(),
                other => number(other),
            },
            At::Text(v, most) => {
                let length = self.take(v);
                let letters: Vec<Value> = (v + 1..=v + most).map(|v| self.take(v)).collect();
                let used = usize::try_from(length.whole()).unwrap_or(0).min(most);
                text(&letters[..used])
            }
            At::Bit(v, bit) => {
                self.left[v] &= !(1 << bit);
                (self.save.get(v).bits() >> bit & 1 == 1).into()
            }
            At::Bytes(v, from, count) => {
                let bytes = self.bytes(v, from, count);
                let used = bytes.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
                let mut hex = String::new();
                for b in &bytes[..used] {
                    write!(hex, "{b:02x}").expect("a text takes everything");
                }
                hex.into()
            }
            At::Letters(v, from) => {
                let bytes = self.bytes(v, from, 4);
                if bytes == [0; 4] {
                    return "".into();
                }
                bytes
                    .iter()
                    .map(|&b| char::from(b))
                    .collect::<String>()
                    .into()
            }
        }
    }

    /// Bytes over variables: their types are some of them.
    fn bytes(&mut self, v: usize, from: usize, count: usize) -> Vec<u8> {
        let one = |at: usize| {
            let n = v + at / SIZE;
            self.left[n] = 0;
            self.save.raw(n)[at % SIZE]
        };
        (from..from + count).map(one).collect()
    }
}

fn number(v: Value) -> Json {
    match v {
        Value::Whole(n) => n.into(),
        // As short as it can be said, and with a point: so it is a real number again.
        Value::Real(x) => format!("{x:?}").parse::<f64>().map_or(0.into(), Json::from),
        Value::Other(_, four) => i32::from_be_bytes(four).into(),
    }
}

/// Letters as a text; as numbers if they are none of ours.
fn text(letters: &[Value]) -> Json {
    let one = |v: &Value| match v.whole() {
        n @ (0x20..0x80 | 0xa0..0x100) => char::from_u32(n as u32),
        n @ 0x80..0xa0 => Some(LETTERS[n as usize - 0x80]),
        _ => None,
    };
    match letters.iter().map(one).collect::<Option<String>>() {
        Some(t) => t.into(),
        None => letters.iter().map(|&v| number(v)).collect(),
    }
}

/// Put it where its path says.
fn put(file: &mut Map<String, Json>, path: &str, value: Json) {
    match path.split_once('.') {
        None => {
            file.insert(path.into(), value);
        }
        Some((first, rest)) => {
            let inner = file.entry(first).or_insert_with(|| json!({}));
            put(
                inner
                    .as_object_mut()
                    .expect("no name is a thing and a group"),
                rest,
                value,
            );
        }
    }
}

pub fn write(save: &Save) -> String {
    let left = (0..=VARIABLES).map(|v| save.variables[v].bits());
    let mut teller = Teller {
        save,
        left: left.collect(),
    };
    let mut file = Map::new();
    put(&mut file, "format", FORMAT.into());
    put(&mut file, "version", FORMAT_VERSION.into());
    put(
        &mut file,
        "version_of_the_game",
        number(teller.take(VERSION)),
    );
    teller.take(SUM);
    teller.take(COUNT);
    for f in fields() {
        let value = teller.value(f.at);
        put(&mut file, &f.path, value);
    }
    put(&mut file, "paint.picture", base64(&save.picture).into());
    for v in 1..=VARIABLES {
        match (teller.left[v], save.get(v)) {
            (0, _) => {}
            (bits, value) if bits == value.bits() => {
                put(&mut file, &format!("{UNNAMED}.variable_{v}"), number(value))
            }
            (bits, _) => {
                for b in (0..32).filter(|b| bits >> b & 1 == 1) {
                    put(
                        &mut file,
                        &format!("{UNNAMED}.variable_{v}_bit_{b}"),
                        true.into(),
                    );
                }
            }
        }
    }
    let mut text = serde_json::to_string_pretty(&file).expect("texts and numbers");
    text.push('\n');
    text
}

/// What was wrong with a file that could be read: names nobody knows, and values that make no sense there.
pub type Complaints = Vec<String>;

pub fn read(text: &str) -> Result<(Save, Complaints), String> {
    let file: Json = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if file["format"] != FORMAT {
        return Err(format!("it is no {FORMAT}"));
    }
    if file["version"].as_i64().is_none_or(|v| v > FORMAT_VERSION) {
        return Err("it is from a newer version of the program".into());
    }
    let mut values = Vec::new();
    flatten(&file, String::new(), &mut values);
    let mut save = Save::default();
    let mut complaints = Complaints::new();
    let known: std::collections::HashMap<String, At> =
        fields().into_iter().map(|f| (f.path, f.at)).collect();
    for (path, value) in values {
        let understood = match path.as_str() {
            "format" | "version" => Some(()),
            "version_of_the_game" => save.take(At::Number(VERSION), value),
            "paint.picture" => picture(&mut save, value),
            _ => match known.get(&path).copied().or_else(|| unnamed(&path)) {
                Some(at) => save.take(at, value),
                None => {
                    complaints.push(format!("{path}: nobody knows this name"));
                    continue;
                }
            },
        };
        if understood.is_none() {
            complaints.push(format!("{path}: {value} makes no sense here"));
        }
    }
    Ok((save, complaints))
}

/// Every value with its path. (A list of numbers is one: a text of letters nobody knows.)
fn flatten<'a>(value: &'a Json, path: String, all: &mut Vec<(String, &'a Json)>) {
    let Some(group) = value.as_object() else {
        all.push((path, value));
        return;
    };
    for (name, v) in group {
        let inner = if path.is_empty() {
            name.clone()
        } else {
            format!("{path}.{name}")
        };
        flatten(v, inner, all);
    }
}

fn picture(save: &mut Save, value: &Json) -> Option<()> {
    save.picture = match value {
        Json::Null => Vec::new(),
        v => from_base64(v.as_str()?).filter(|p| p.len() <= card::PICTURE)?,
    };
    Some(())
}

/// `unnamed.variable_7`, `unnamed.variable_7_bit_3`
fn unnamed(path: &str) -> Option<At> {
    let rest = path.strip_prefix(UNNAMED)?.strip_prefix(".variable_")?;
    let (v, bit) = match rest.split_once("_bit_") {
        Some((v, bit)) => (v, Some(bit.parse().ok().filter(|b| *b < 32)?)),
        None => (rest, None),
    };
    let v = v
        .parse()
        .ok()
        .filter(|v| (COUNT + 1..=VARIABLES).contains(v))?;
    Some(bit.map_or(At::Number(v), |b| At::Bit(v, b)))
}

impl Value {
    fn bits(self) -> u32 {
        match self {
            Value::Whole(n) => n as u32,
            // (A real 0 is told too if it is nobody's: it costs nothing to say nothing.)
            Value::Real(x) => x.to_bits(),
            Value::Other(_, four) => u32::from_be_bytes(four),
        }
    }
}

fn as_number(value: &Json) -> Option<Value> {
    if let Some(n) = value.as_i64() {
        return i32::try_from(n).ok().map(Value::Whole);
    }
    value.as_f64().map(|x| Value::Real(x as f32))
}

impl Save {
    pub(crate) fn raw(&self, v: usize) -> [u8; SIZE] {
        let (kind, four) = match self.get(v) {
            Value::Whole(n) => (0, n.to_be_bytes()),
            Value::Real(x) => (1, x.to_be_bytes()),
            Value::Other(kind, four) => (kind, four),
        };
        [kind, four[0], four[1], four[2], four[3]]
    }

    /// Take a value from a file; none if it makes no sense there.
    fn take(&mut self, at: At, value: &Json) -> Option<()> {
        if value.is_null() {
            return Some(());
        }
        match at {
            At::Number(v) => self.set(v, as_number(value)?),
            At::Time(v) => {
                let told = value.as_str().map(|t| time::read(t).map(Value::Whole));
                self.set(v, told.unwrap_or_else(|| as_number(value))?);
            }
            At::Choice(v, names) => {
                let named = |t| {
                    names
                        .iter()
                        .position(|n| *n == t)
                        .map(|i| Value::Whole(i as i32))
                };
                self.set(v, value.as_str().map_or_else(|| as_number(value), named)?);
            }
            At::Yes(v) => {
                let yes = value.as_bool().map(|b| Value::Whole(b.into()));
                self.set(v, yes.or_else(|| as_number(value))?);
            }
            At::Text(v, most) => {
                let letters: Vec<Value> = match value {
                    Json::Array(all) => all.iter().map(as_number).collect::<Option<_>>()?,
                    _ => value.as_str()?.chars().map(letter).collect::<Option<_>>()?,
                };
                if letters.len() > most {
                    return None;
                }
                self.set(v, Value::Whole(letters.len() as i32));
                for (i, &l) in letters.iter().enumerate() {
                    self.set(v + 1 + i, l);
                }
            }
            At::Bit(v, bit) => {
                let on = value.as_bool().or_else(|| value.as_i64().map(|n| n != 0))?;
                let others = self.get(v).bits() & !(1 << bit);
                self.set(v, Value::Whole((others | u32::from(on) << bit) as i32));
            }
            At::Bytes(v, from, count) => {
                let t = value.as_str()?;
                if !t.is_ascii() || t.len() % 2 != 0 || t.len() / 2 > count {
                    return None;
                }
                let byte = |i| u8::from_str_radix(&t[i * 2..i * 2 + 2], 16).ok();
                let bytes: Vec<u8> = (0..t.len() / 2).map(byte).collect::<Option<_>>()?;
                self.set_bytes(v, from, &bytes);
            }
            At::Letters(v, from) => {
                let bytes = value.as_str()?.chars().map(|c| u8::try_from(c).ok());
                let bytes: Vec<u8> = bytes.collect::<Option<_>>()?;
                if !matches!(bytes.len(), 0 | 4) {
                    return None;
                }
                self.set_bytes(v, from, &bytes);
            }
        }
        Some(())
    }

    fn set_bytes(&mut self, v: usize, from: usize, bytes: &[u8]) {
        for (i, &b) in bytes.iter().enumerate() {
            let at = from + i;
            let mut raw = self.raw(v + at / SIZE);
            raw[at % SIZE] = b;
            self.set(v + at / SIZE, Value::from_raw(raw));
        }
    }
}

fn letter(c: char) -> Option<Value> {
    let n = match LETTERS.iter().position(|&l| l == c) {
        Some(i) => 0x80 + i as i32,
        None => i32::from(u8::try_from(c).ok().filter(|&b| b >= 0x20)?),
    };
    Some(Value::Whole(n))
}

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(data: &[u8]) -> String {
    let mut text = String::with_capacity(data.len().div_ceil(3) * 4);
    for three in data.chunks(3) {
        let all = (0..3).fold(0, |all, i| {
            all << 8 | u32::from(*three.get(i).unwrap_or(&0))
        });
        for i in 0..4 {
            let digit = DIGITS[(all >> (18 - 6 * i) & 63) as usize];
            text.push(if i > three.len() { '=' } else { digit.into() });
        }
    }
    text
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let digits = text
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'=');
    let (mut data, mut all, mut bits) = (Vec::new(), 0u32, 0);
    for d in digits {
        all = all << 6 | DIGITS.iter().position(|&x| x == d)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            data.push((all >> bits) as u8);
        }
    }
    Some(data)
}

// The memory of the cartridges ends where the color begins.
const _: () = assert!(MINI + MINI_SIZE / SIZE == 2468);

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything something else: nothing may be lost on the way.
    #[test]
    fn there_and_back() {
        let mut save = Save::default();
        let mut n = 1u32;
        for v in COUNT + 1..=VARIABLES {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            save.set(v, Value::Whole(n as i32));
        }
        save.set(252, Value::Real(106.133_33));
        save.set(284, Value::Real(0.0));
        save.set(MINI + 3, Value::Other(7, [1, 2, 3, 4]));
        // Texts: what is behind their ends is nobody's.
        for (v, most, letters) in [
            (296, 21, "Zoë"),
            (334, 20, ""),
            (3189, 20, "œuvre"),
            (3210, 20, "a b"),
        ] {
            (v..=v + most).for_each(|v| save.set(v, Value::default()));
            save.set(v, Value::Whole(letters.chars().count() as i32));
            for (i, c) in letters.chars().enumerate() {
                save.set(v + 1 + i, letter(c).unwrap());
            }
        }
        save.picture = vec![1, 2, 3, 4, 5];
        let text = write(&save);
        let (again, complaints) = read(&text).unwrap();
        assert_eq!(complaints, Complaints::new());
        for v in 1..=VARIABLES {
            assert_eq!(again.get(v), save.get(v), "variable {v}");
        }
        assert_eq!(again, save);
        assert_eq!(write(&again), text);
    }

    #[test]
    fn short_and_wrong_ones() {
        let begin = r#""format": "pkmnchannel-save", "version": 1"#;
        let (save, _) = read(&format!("{{{begin}}}")).unwrap();
        assert_eq!(save, Save::default());
        let wrong =
            r#""player": {"name": "ab", "money": "much", "hat": 1}, "tv": {"channel": "quiz"}"#;
        let (save, complaints) = read(&format!("{{{begin}, {wrong}}}")).unwrap();
        assert_eq!(
            (save.get(296), save.get(388)),
            (Value::Whole(2), Value::Whole(10))
        );
        assert_eq!(complaints.len(), 2);
        assert!(read("{}").is_err());
        assert!(read(r#"{"format": "pkmnchannel-save", "version": 2}"#).is_err());
    }

    #[test]
    fn sixty_four() {
        for data in [&b""[..], b"a", b"ab", b"abc", b"abcd"] {
            assert_eq!(from_base64(&base64(data)).unwrap(), data);
        }
        assert_eq!(base64(b"ab"), "YWI=");
    }
}
