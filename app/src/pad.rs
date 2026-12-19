// SPDX-License-Identifier: MIT
//! The player's keyboard and gamepad as the console's controller.

use rc_hw::{button, Pad};
use rc_platform::{Event, GamepadAxis, GamepadButton, Key};
use std::collections::HashSet;

/// What a key does. The sticks go all the way: 100 of 127, as far as the console's do.
enum Does {
    Button(u16),
    Stick(i8, i8),
    CStick(i8, i8),
}

const FAR: i8 = 100;

const KEYS: [(Key, Does); 20] = [
    (Key::UP, Does::Stick(0, FAR)),
    (Key::DOWN, Does::Stick(0, -FAR)),
    (Key::LEFT, Does::Stick(-FAR, 0)),
    (Key::RIGHT, Does::Stick(FAR, 0)),
    (Key::X, Does::Button(button::A)),
    (Key::Z, Does::Button(button::B)),
    (Key::S, Does::Button(button::X)),
    (Key::A, Does::Button(button::Y)),
    (Key::D, Does::Button(button::Z)),
    (Key::Q, Does::Button(button::L)),
    (Key::W, Does::Button(button::R)),
    (Key::ENTER, Does::Button(button::START)),
    (Key::T, Does::Button(button::UP)),
    (Key::G, Does::Button(button::DOWN)),
    (Key::F, Does::Button(button::LEFT)),
    (Key::H, Does::Button(button::RIGHT)),
    (Key::I, Does::CStick(0, FAR)),
    (Key::K, Does::CStick(0, -FAR)),
    (Key::J, Does::CStick(-FAR, 0)),
    (Key::L, Does::CStick(FAR, 0)),
];

/// The console's button for one of a gamepad's, by its place: the large A is the lowest here, B beside it at
/// the left.
fn gamepad_button(b: GamepadButton) -> u16 {
    use GamepadButton as G;
    match b {
        G::South => button::A,
        G::West => button::B,
        G::East => button::X,
        G::North => button::Y,
        G::RightShoulder => button::Z,
        G::Start => button::START,
        G::Up => button::UP,
        G::Down => button::DOWN,
        G::Left => button::LEFT,
        G::Right => button::RIGHT,
        G::Back | G::LeftStick | G::RightStick | G::LeftShoulder => 0,
    }
}

/// A stick this near its middle is in it.
const DEAD: f32 = 0.12;

#[derive(Default)]
pub struct Input {
    keys: HashSet<Key>,
    /// Of the gamepads: all play the first controller.
    buttons: u16,
    /// Left x and y, right x and y, the triggers.
    axes: [f32; 6],
}

impl Input {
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
                let b = gamepad_button(button);
                self.buttons = if down {
                    self.buttons | b
                } else {
                    self.buttons & !b
                };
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
            Event::GamepadRemoved(_) => (self.buttons, self.axes) = (0, [0.0; 6]),
            _ => {}
        }
    }

    pub fn pad(&self) -> Pad {
        let mut buttons = self.buttons;
        let (mut stick, mut c_stick) = ([0i8; 2], [0i8; 2]);
        for (key, does) in &KEYS {
            if !self.keys.contains(key) {
                continue;
            }
            let (place, x, y) = match *does {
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
            let v = if v.abs() < DEAD {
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
        let mut i = Input::default();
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
        let mut i = Input::default();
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
}
