// SPDX-License-Identifier: MIT
//! What keys are called where SDL is not there to say it: by SDL's names, so that settings are the same everywhere.

use crate::Key;

const NAMES: [(u16, &str); 48] = [
    (40, "Return"),
    (41, "Escape"),
    (42, "Backspace"),
    (43, "Tab"),
    (44, "Space"),
    (45, "-"),
    (46, "="),
    (47, "["),
    (48, "]"),
    (49, "\\"),
    (51, ";"),
    (52, "'"),
    (53, "`"),
    (54, ","),
    (55, "."),
    (56, "/"),
    (57, "CapsLock"),
    (70, "PrintScreen"),
    (71, "ScrollLock"),
    (72, "Pause"),
    (73, "Insert"),
    (74, "Home"),
    (75, "PageUp"),
    (76, "Delete"),
    (77, "End"),
    (78, "PageDown"),
    (79, "Right"),
    (80, "Left"),
    (81, "Down"),
    (82, "Up"),
    (83, "Numlock"),
    (84, "Keypad /"),
    (85, "Keypad *"),
    (86, "Keypad -"),
    (87, "Keypad +"),
    (88, "Keypad Enter"),
    (98, "Keypad 0"),
    (99, "Keypad ."),
    (100, "NonUSBackslash"),
    (101, "Application"),
    (224, "Left Ctrl"),
    (225, "Left Shift"),
    (226, "Left Alt"),
    (227, "Left GUI"),
    (228, "Right Ctrl"),
    (229, "Right Shift"),
    (230, "Right Alt"),
    (231, "Right GUI"),
];

impl Key {
    /// The same on every keyboard: what is printed there on an American one. Empty if there is no name for it.
    pub fn name(self) -> String {
        match self.0 {
            n @ 4..=29 => char::from(b'A' + (n - 4) as u8).to_string(),
            n @ 30..=38 => (n - 29).to_string(),
            39 => "0".into(),
            n @ 58..=69 => format!("F{}", n - 57),
            n @ 89..=97 => format!("Keypad {}", n - 88),
            n => {
                let found = NAMES.iter().find(|k| k.0 == n);
                found.map_or(String::new(), |k| k.1.to_owned())
            }
        }
    }

    pub fn from_name(name: &str) -> Option<Key> {
        let all = (1..=231).map(Key);
        all.into_iter()
            .find(|k| !name.is_empty() && k.name().eq_ignore_ascii_case(name))
    }

    pub fn label(self) -> String {
        self.name()
    }
}
