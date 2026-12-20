// SPDX-License-Identifier: MIT
//! The player's keyboard and gamepad as the console's controller.

use crate::settings::Settings;
use rc_hw::{button, Pad};
use rc_platform::{Event, GamepadAxis, GamepadButton, Key};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

/// What a key does. The sticks go all the way: 100 of 127, as far as the console's do.
#[derive(Debug, Clone, Copy)]
enum Does {
    Button(u16),
    Stick(i8, i8),
    CStick(i8, i8),
}

const FAR: i8 = 100;

/// Something the console's controller can do, and what does it as long as the player has not chosen: a key, and one of a
/// gamepad's buttons. (Its sticks and triggers are the console's in any case.)
pub struct Action {
    /// In the settings' file.
    pub name: &'static str,
    does: Does,
    key: Key,
    button: Option<GamepadButton>,
}

const fn action(name: &'static str, does: Does, key: Key, button: Option<GamepadButton>) -> Action {
    Action {
        name,
        does,
        key,
        button,
    }
}

/// The large A is the lowest on a gamepad, B beside it at the left.
pub const ACTIONS: [Action; 20] = {
    use Does::{Button as B, CStick, Stick};
    use GamepadButton as G;
    [
        action("a", B(button::A), Key::X, Some(G::South)),
        action("b", B(button::B), Key::Z, Some(G::West)),
        action("x", B(button::X), Key::S, Some(G::East)),
        action("y", B(button::Y), Key::A, Some(G::North)),
        action("z", B(button::Z), Key::D, Some(G::RightShoulder)),
        action("l", B(button::L), Key::Q, None),
        action("r", B(button::R), Key::W, None),
        action("start", B(button::START), Key::ENTER, Some(G::Start)),
        action("stick_up", Stick(0, FAR), Key::UP, None),
        action("stick_down", Stick(0, -FAR), Key::DOWN, None),
        action("stick_left", Stick(-FAR, 0), Key::LEFT, None),
        action("stick_right", Stick(FAR, 0), Key::RIGHT, None),
        action("c_up", CStick(0, FAR), Key::I, None),
        action("c_down", CStick(0, -FAR), Key::K, None),
        action("c_left", CStick(-FAR, 0), Key::J, None),
        action("c_right", CStick(FAR, 0), Key::L, None),
        action("cross_up", B(button::UP), Key::T, Some(G::Up)),
        action("cross_down", B(button::DOWN), Key::G, Some(G::Down)),
        action("cross_left", B(button::LEFT), Key::F, Some(G::Left)),
        action("cross_right", B(button::RIGHT), Key::H, Some(G::Right)),
    ]
};

/// A gamepad's buttons as the settings' file names them, and as they are shown: after the most usual print.
const BUTTONS: [(GamepadButton, &str, &str); 14] = [
    (GamepadButton::South, "south", "A"),
    (GamepadButton::East, "east", "B"),
    (GamepadButton::West, "west", "X"),
    (GamepadButton::North, "north", "Y"),
    (GamepadButton::LeftShoulder, "left_shoulder", "LB"),
    (GamepadButton::RightShoulder, "right_shoulder", "RB"),
    (GamepadButton::LeftStick, "left_stick", "LS"),
    (GamepadButton::RightStick, "right_stick", "RS"),
    (GamepadButton::Back, "back", "Back"),
    (GamepadButton::Start, "start", "Start"),
    (GamepadButton::Up, "up", "+"),
    (GamepadButton::Down, "down", "+"),
    (GamepadButton::Left, "left", "+"),
    (GamepadButton::Right, "right", "+"),
];

pub fn button_name(b: GamepadButton) -> &'static str {
    BUTTONS.iter().find(|x| x.0 == b).map_or("", |x| x.1)
}

/// What is shown for a button's name, for the cross without the way; nothing for none.
pub fn button_label(name: &str) -> &'static str {
    BUTTONS.iter().find(|x| x.1 == name).map_or("", |x| x.2)
}

/// What the keyboard and the gamepad do as long as the player has not chosen.
pub fn defaults() -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let name = |a: &Action| a.name.to_owned();
    let button = |a: &Action| a.button.map_or("", button_name).to_owned();
    (
        ACTIONS.iter().map(|a| (name(a), a.key.name())).collect(),
        ACTIONS.iter().map(|a| (name(a), button(a))).collect(),
    )
}

/// Whether it names a key, or a button, or none of them; `device` is the settings' name for what has them.
pub fn is_name(device: &str, what: &Value) -> bool {
    what.as_str().is_some_and(|name| {
        name.is_empty()
            || if device == "keyboard" {
                Key::from_name(name).is_some()
            } else {
                !button_label(name).is_empty()
            }
    })
}

pub struct Input {
    /// What each key and each button does.
    by_key: Vec<(Key, Does)>,
    by_button: Vec<(GamepadButton, Does)>,
    /// A stick this near its middle is in it.
    dead: f32,
    keys: HashSet<Key>,
    /// Of the gamepads: all play the first controller.
    buttons: HashSet<GamepadButton>,
    /// Left x and y, right x and y, the triggers.
    axes: [f32; 6],
}

impl Input {
    pub fn new(settings: &Settings) -> Input {
        let mut input = Input {
            by_key: Vec::new(),
            by_button: Vec::new(),
            dead: 0.0,
            keys: HashSet::new(),
            buttons: HashSet::new(),
            axes: [0.0; 6],
        };
        input.set(settings);
        input
    }

    /// Do from now on what the player has chosen.
    pub fn set(&mut self, settings: &Settings) {
        let named = |names: &BTreeMap<String, String>, a: &Action| {
            names.get(a.name).cloned().unwrap_or_default()
        };
        let key = |a: &Action| Some((Key::from_name(&named(&settings.keyboard, a))?, a.does));
        let button = |a: &Action| {
            let name = named(&settings.gamepad, a);
            let b = BUTTONS.iter().find(|b| b.1 == name)?;
            Some((b.0, a.does))
        };
        self.by_key = ACTIONS.iter().filter_map(key).collect();
        self.by_button = ACTIONS.iter().filter_map(button).collect();
        self.dead = settings.dead_zone as f32 / 100.0;
    }

    /// What is held now was meant for somebody else.
    pub fn forget(&mut self) {
        self.keys.clear();
        self.buttons.clear();
    }

    pub fn event(&mut self, e: &Event) {
        match *e {
            Event::Key {
                key, down: true, ..
            } => {
                self.keys.insert(key);
            }
            Event::Key {
                key, down: false, ..
            } => {
                self.keys.remove(&key);
            }
            // (What is let go now is not told any more.)
            Event::Focus(false) => self.keys.clear(),
            Event::GamepadButton { button, down, .. } => {
                if down {
                    self.buttons.insert(button);
                } else {
                    self.buttons.remove(&button);
                }
            }
            Event::GamepadAxis { axis, value, .. } => {
                use GamepadAxis as A;
                let order = [
                    A::LeftX,
                    A::LeftY,
                    A::RightX,
                    A::RightY,
                    A::LeftTrigger,
                    A::RightTrigger,
                ];
                if let Some(i) = order.iter().position(|&a| a == axis) {
                    self.axes[i] = value;
                }
            }
            Event::GamepadRemoved(_) => {
                self.buttons.clear();
                self.axes = [0.0; 6];
            }
            _ => {}
        }
    }

    pub fn pad(&self) -> Pad {
        let mut buttons = 0;
        let (mut stick, mut c_stick) = ([0i8; 2], [0i8; 2]);
        let keys = self.by_key.iter().filter(|k| self.keys.contains(&k.0));
        let pressed = self
            .by_button
            .iter()
            .filter(|b| self.buttons.contains(&b.0));
        for does in keys.map(|k| k.1).chain(pressed.map(|b| b.1)) {
            let (place, x, y) = match does {
                Does::Button(b) => {
                    buttons |= b;
                    continue;
                }
                Does::Stick(x, y) => (&mut stick, x, y),
                Does::CStick(x, y) => (&mut c_stick, x, y),
            };
            // (Both ways at once is no way.)
            *place = [place[0].saturating_add(x), place[1].saturating_add(y)];
        }
        let [lx, ly, rx, ry, left, right] = self.axes;
        // SDL's y goes down.
        let axis = |keys: i8, v: f32| {
            let v = if v.abs() < self.dead {
                0.0
            } else {
                v * f32::from(FAR)
            };
            let v = if keys != 0 { f32::from(keys) } else { v };
            (128.0 + v) as u8
        };
        let trigger = |b: u16, v: f32| {
            if buttons & b != 0 {
                255
            } else {
                (v.clamp(0.0, 1.0) * 255.0) as u8
            }
        };
        let triggers = [trigger(button::L, left), trigger(button::R, right)];
        // The button at the end of a trigger's way.
        for (t, b) in triggers.iter().zip([button::L, button::R]) {
            if *t > 230 {
                buttons |= b;
            }
        }
        Pad {
            buttons,
            stick: [axis(stick[0], lx), axis(stick[1], -ly)],
            c_stick: [axis(c_stick[0], rx), axis(c_stick[1], -ry)],
            triggers,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: Key, down: bool) -> Event {
        Event::Key {
            key,
            down,
            repeat: false,
            modifiers: Default::default(),
        }
    }

    #[test]
    fn keys_and_back() {
        let mut i = Input::new(&Settings::default());
        assert_eq!(i.pad(), Pad::default());
        i.event(&key(Key::X, true));
        i.event(&key(Key::UP, true));
        i.event(&key(Key::Q, true));
        let p = i.pad();
        assert_eq!(p.buttons, button::A | button::L);
        assert_eq!((p.stick, p.triggers), ([128, 228], [255, 0]));
        i.event(&key(Key::DOWN, true));
        assert_eq!(i.pad().stick, [128, 128]);
        i.event(&Event::Focus(false));
        assert_eq!(i.pad(), Pad::default());
    }

    #[test]
    fn a_gamepads_stick_goes_up() {
        let mut i = Input::new(&Settings::default());
        for (axis, value) in [
            (GamepadAxis::LeftY, -1.0),
            (GamepadAxis::RightX, 0.05),
            (GamepadAxis::RightTrigger, 1.0),
        ] {
            i.event(&Event::GamepadAxis {
                pad: 0,
                axis,
                value,
            });
        }
        let p = i.pad();
        assert_eq!((p.stick, p.c_stick), ([128, 228], [128, 128]));
        assert_eq!((p.buttons, p.triggers), (button::R, [0, 255]));
    }

    #[test]
    fn as_the_player_has_chosen() {
        let mut s = Settings::default();
        s.keyboard.insert("a".into(), "Space".into());
        s.keyboard.insert("x".into(), String::new());
        s.gamepad.insert("stick_up".into(), "up".into());
        s.dead_zone = 50;
        let mut i = Input::new(&s);
        for e in [
            key(Key::X, true),
            key(Key::S, true),
            key(Key::SPACE, true),
            Event::GamepadButton {
                pad: 0,
                button: GamepadButton::Up,
                down: true,
            },
            Event::GamepadAxis {
                pad: 0,
                axis: GamepadAxis::LeftX,
                value: 0.4,
            },
        ] {
            i.event(&e);
        }
        let p = i.pad();
        assert_eq!((p.buttons, p.stick), (button::A | button::UP, [128, 228]));
        i.forget();
        assert_eq!(i.pad(), Pad::default());
    }
}
