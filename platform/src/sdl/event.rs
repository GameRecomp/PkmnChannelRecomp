// SPDX-License-Identifier: MIT
//! SDL's events as ours.

use crate::{Button, Event, GamepadAxis, GamepadButton, Key, Modifiers};
use sdl3::event::{Event as Sdl, WindowEvent};
use sdl3::gamepad::{Axis as SdlAxis, Button as SdlPad};
use sdl3::keyboard::{Mod, Scancode};
use sdl3::mouse::MouseButton;

/// The mouse of fingers, and the finger of a mouse.
const FROM_A_FINGER: u32 = u32::MAX;
const FROM_A_MOUSE: u64 = u64::MAX;

/// The fingers on the window: the first one is the mouse, as in a browser, and the others are counted.
#[derive(Default)]
pub(crate) struct Touch {
    first: Option<u64>,
}

impl Touch {
    /// Ours of a finger's event, in their order: the finger first. `size`: the window's pixels.
    pub(crate) fn translate(&mut self, e: &Sdl, (width, height): (u32, u32)) -> Vec<Event> {
        let at = |x: f32, y: f32| (x * width as f32, y * height as f32);
        match *e {
            Sdl::FingerDown {
                touch_id,
                finger_id,
                x,
                y,
                ..
            } if touch_id != FROM_A_MOUSE => {
                let mut all = vec![Event::Finger { down: true }];
                if self.first.is_none() {
                    self.first = Some(finger_id);
                    let (x, y) = at(x, y);
                    all.extend([
                        Event::PointerMoved { x, y },
                        Event::PointerButton {
                            x,
                            y,
                            button: Button::Left,
                            down: true,
                        },
                    ]);
                }
                all
            }
            Sdl::FingerMotion {
                touch_id,
                finger_id,
                x,
                y,
                ..
            } if touch_id != FROM_A_MOUSE && self.first == Some(finger_id) => {
                let (x, y) = at(x, y);
                vec![Event::PointerMoved { x, y }]
            }
            Sdl::FingerUp {
                touch_id,
                finger_id,
                x,
                y,
                ..
            }
            | Sdl::FingerCanceled {
                touch_id,
                finger_id,
                x,
                y,
                ..
            } if touch_id != FROM_A_MOUSE => {
                let mut all = Vec::new();
                if self.first == Some(finger_id) {
                    self.first = None;
                    let (x, y) = at(x, y);
                    all.push(Event::PointerButton {
                        x,
                        y,
                        button: Button::Left,
                        down: false,
                    });
                }
                all.push(Event::Finger { down: false });
                all
            }
            _ => Vec::new(),
        }
    }
}

/// `density`: the surface's pixels for one of the window's units.
pub(crate) fn translate(e: &Sdl, density: f32) -> Option<Event> {
    Some(match e {
        Sdl::Window { win_event, .. } => match win_event {
            WindowEvent::FocusGained => Event::Focus(true),
            WindowEvent::FocusLost => Event::Focus(false),
            WindowEvent::MouseLeave => Event::PointerLeft,
            _ => return None,
        },
        Sdl::KeyDown {
            scancode: Some(s),
            keymod,
            repeat,
            ..
        } => key(*s, true, *repeat, *keymod),
        Sdl::KeyUp {
            scancode: Some(s),
            keymod,
            ..
        } => key(*s, false, false, *keymod),
        // What SDL makes of a finger, before it tells of the finger: fingers are taken as they are (`Touch`).
        Sdl::MouseMotion { which, .. }
        | Sdl::MouseButtonDown { which, .. }
        | Sdl::MouseButtonUp { which, .. }
            if *which == FROM_A_FINGER =>
        {
            return None
        }
        Sdl::MouseMotion { x, y, .. } => Event::PointerMoved {
            x: x * density,
            y: y * density,
        },
        Sdl::MouseButtonDown {
            mouse_btn, x, y, ..
        } => Event::PointerButton {
            x: x * density,
            y: y * density,
            button: mouse_button(*mouse_btn)?,
            down: true,
        },
        Sdl::MouseButtonUp {
            mouse_btn, x, y, ..
        } => Event::PointerButton {
            x: x * density,
            y: y * density,
            button: mouse_button(*mouse_btn)?,
            down: false,
        },
        Sdl::GamepadButtonDown { which, button, .. } => Event::GamepadButton {
            pad: (*which).into(),
            button: pad_button(*button)?,
            down: true,
        },
        Sdl::GamepadButtonUp { which, button, .. } => Event::GamepadButton {
            pad: (*which).into(),
            button: pad_button(*button)?,
            down: false,
        },
        Sdl::GamepadAxisMotion {
            which, axis, value, ..
        } => Event::GamepadAxis {
            pad: (*which).into(),
            axis: pad_axis(*axis)?,
            value: (f32::from(*value) / 32767.0).max(-1.0),
        },
        Sdl::GamepadAdded { which, .. } => Event::GamepadAdded((*which).into()),
        Sdl::GamepadRemoved { which, .. } => Event::GamepadRemoved((*which).into()),
        Sdl::DropFile { filename, .. } => Event::File(filename.into()),
        _ => return None,
    })
}

fn key(s: Scancode, down: bool, repeat: bool, m: Mod) -> Event {
    // (A phone's button "back".)
    let key = match s {
        Scancode::AcBack => Key::ESCAPE,
        s => Key(s as i32 as u16),
    };
    Event::Key {
        key,
        down,
        repeat,
        modifiers: Modifiers {
            shift: m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD),
            ctrl: m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD),
            alt: m.intersects(Mod::LALTMOD | Mod::RALTMOD),
            gui: m.intersects(Mod::LGUIMOD | Mod::RGUIMOD),
        },
    }
}

fn mouse_button(b: MouseButton) -> Option<Button> {
    Some(match b {
        MouseButton::Left => Button::Left,
        MouseButton::Middle => Button::Middle,
        MouseButton::Right => Button::Right,
        _ => return None,
    })
}

fn pad_button(b: SdlPad) -> Option<GamepadButton> {
    Some(match b {
        SdlPad::South => GamepadButton::South,
        SdlPad::East => GamepadButton::East,
        SdlPad::West => GamepadButton::West,
        SdlPad::North => GamepadButton::North,
        SdlPad::Back => GamepadButton::Back,
        SdlPad::Start => GamepadButton::Start,
        SdlPad::LeftStick => GamepadButton::LeftStick,
        SdlPad::RightStick => GamepadButton::RightStick,
        SdlPad::LeftShoulder => GamepadButton::LeftShoulder,
        SdlPad::RightShoulder => GamepadButton::RightShoulder,
        SdlPad::DPadUp => GamepadButton::Up,
        SdlPad::DPadDown => GamepadButton::Down,
        SdlPad::DPadLeft => GamepadButton::Left,
        SdlPad::DPadRight => GamepadButton::Right,
        _ => return None,
    })
}

fn pad_axis(a: SdlAxis) -> Option<GamepadAxis> {
    Some(match a {
        SdlAxis::LeftX => GamepadAxis::LeftX,
        SdlAxis::LeftY => GamepadAxis::LeftY,
        SdlAxis::RightX => GamepadAxis::RightX,
        SdlAxis::RightY => GamepadAxis::RightY,
        SdlAxis::TriggerLeft => GamepadAxis::LeftTrigger,
        SdlAxis::TriggerRight => GamepadAxis::RightTrigger,
        #[allow(unreachable_patterns)]
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_named_keys_are_sdls() {
        for (key, code) in [
            (Key::A, Scancode::A),
            (Key::C, Scancode::C),
            (Key::D, Scancode::D),
            (Key::F, Scancode::F),
            (Key::G, Scancode::G),
            (Key::H, Scancode::H),
            (Key::I, Scancode::I),
            (Key::J, Scancode::J),
            (Key::K, Scancode::K),
            (Key::L, Scancode::L),
            (Key::Q, Scancode::Q),
            (Key::S, Scancode::S),
            (Key::T, Scancode::T),
            (Key::W, Scancode::W),
            (Key::X, Scancode::X),
            (Key::Z, Scancode::Z),
            (Key::ENTER, Scancode::Return),
            (Key::ESCAPE, Scancode::Escape),
            (Key::TAB, Scancode::Tab),
            (Key::SPACE, Scancode::Space),
            (Key::F10, Scancode::F10),
            (Key::F11, Scancode::F11),
            (Key::RIGHT, Scancode::Right),
            (Key::LEFT, Scancode::Left),
            (Key::DOWN, Scancode::Down),
            (Key::UP, Scancode::Up),
        ] {
            assert_eq!(key, Key(code as i32 as u16), "{code:?}");
        }
    }
}

#[cfg(test)]
mod finger_tests {
    use super::*;

    fn finger(down: Option<bool>, touch_id: u64, finger_id: u64, x: f32) -> Sdl {
        let (timestamp, y, dx, dy, pressure, window_id) = (0, 0.5, 0.0, 0.0, 1.0, 1);
        match down {
            Some(true) => Sdl::FingerDown {
                timestamp,
                touch_id,
                finger_id,
                x,
                y,
                dx,
                dy,
                pressure,
                window_id,
            },
            Some(false) => Sdl::FingerUp {
                timestamp,
                touch_id,
                finger_id,
                x,
                y,
                dx,
                dy,
                pressure,
                window_id,
            },
            None => Sdl::FingerMotion {
                timestamp,
                touch_id,
                finger_id,
                x,
                y,
                dx,
                dy,
                pressure,
                window_id,
            },
        }
    }

    /// The finger comes before what it does as the mouse, and a mouse's own fingers are none.
    #[test]
    fn fingers_in_their_order() {
        let (mut t, size) = (Touch::default(), (800, 600));
        let down = t.translate(&finger(Some(true), 1, 7, 0.5), size);
        assert!(matches!(
            down[..],
            [
                Event::Finger { down: true },
                Event::PointerMoved { x: 400.0, y: 300.0 },
                Event::PointerButton { down: true, .. }
            ]
        ));
        assert!(matches!(
            t.translate(&finger(Some(true), 1, 8, 0.1), size)[..],
            [Event::Finger { down: true }]
        ));
        assert!(t.translate(&finger(None, 1, 8, 0.2), size).is_empty());
        assert!(matches!(
            t.translate(&finger(None, 1, 7, 0.25), size)[..],
            [Event::PointerMoved { x: 200.0, .. }]
        ));
        assert!(matches!(
            t.translate(&finger(Some(false), 1, 8, 0.2), size)[..],
            [Event::Finger { down: false }]
        ));
        let up = t.translate(&finger(Some(false), 1, 7, 0.25), size);
        assert!(matches!(
            up[..],
            [
                Event::PointerButton { down: false, .. },
                Event::Finger { down: false }
            ]
        ));
        assert!(t
            .translate(&finger(Some(true), FROM_A_MOUSE, 1, 0.5), size)
            .is_empty());
    }
}
