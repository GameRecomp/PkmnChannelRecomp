// SPDX-License-Identifier: MIT
//! SDL's events as ours.

use crate::{Button, Event, GamepadAxis, GamepadButton, Key, Modifiers};
use sdl3::event::{Event as Sdl, WindowEvent};
use sdl3::gamepad::{Axis as SdlAxis, Button as SdlPad};
use sdl3::keyboard::{Mod, Scancode};
use sdl3::mouse::MouseButton;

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
        // (SDL makes these of the first finger too.)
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
        Sdl::FingerDown { .. } => Event::Finger { down: true },
        Sdl::FingerUp { .. } | Sdl::FingerCanceled { .. } => Event::Finger { down: false },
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
