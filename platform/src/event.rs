// SPDX-License-Identifier: MIT
//! Input as the program sees it.

use std::path::PathBuf;

/// A key by its place on the keyboard (SDL's scancode, which is the USB usage id): what matters is
/// where it is, not what is printed on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key(pub u16);

impl Key {
    pub const A: Key = Key(4);
    pub const C: Key = Key(6);
    pub const D: Key = Key(7);
    pub const F: Key = Key(9);
    pub const G: Key = Key(10);
    pub const H: Key = Key(11);
    pub const I: Key = Key(12);
    pub const J: Key = Key(13);
    pub const K: Key = Key(14);
    pub const L: Key = Key(15);
    pub const Q: Key = Key(20);
    pub const S: Key = Key(22);
    pub const T: Key = Key(23);
    pub const W: Key = Key(26);
    pub const X: Key = Key(27);
    pub const Z: Key = Key(29);
    pub const ENTER: Key = Key(40);
    pub const ESCAPE: Key = Key(41);
    pub const TAB: Key = Key(43);
    pub const SPACE: Key = Key(44);
    pub const F10: Key = Key(67);
    pub const F11: Key = Key(68);
    pub const RIGHT: Key = Key(79);
    pub const LEFT: Key = Key(80);
    pub const DOWN: Key = Key(81);
    pub const UP: Key = Key(82);
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// Command on a Mac, the Windows key elsewhere.
    pub gui: bool,
}

/// The mouse's, or a finger's: the first one on the screen is the left button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Button {
    Left,
    Middle,
    Right,
}

/// A gamepad's buttons by their place, not by what is printed on them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GamepadButton {
    South,
    East,
    West,
    North,
    Back,
    Start,
    LeftStick,
    RightStick,
    LeftShoulder,
    RightShoulder,
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GamepadAxis {
    LeftX,
    LeftY,
    RightX,
    RightY,
    LeftTrigger,
    RightTrigger,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The surface's new size in pixels.
    Resized {
        width: u32,
        height: u32,
    },
    Focus(bool),
    /// F11, or Alt and Enter: the player wants the whole screen, or the window back.
    Fullscreen,
    Key {
        key: Key,
        down: bool,
        repeat: bool,
        modifiers: Modifiers,
    },
    /// In pixels of the window's surface.
    PointerMoved {
        x: f32,
        y: f32,
    },
    PointerButton {
        x: f32,
        y: f32,
        button: Button,
        down: bool,
    },
    /// The pointer is not over the window any more.
    PointerLeft,
    /// One more finger is on the screen, or one less.
    Finger {
        down: bool,
    },
    GamepadButton {
        pad: u32,
        button: GamepadButton,
        down: bool,
    },
    /// -1 to 1 (a trigger 0 to 1), y down.
    GamepadAxis {
        pad: u32,
        axis: GamepadAxis,
        value: f32,
    },
    GamepadAdded(u32),
    GamepadRemoved(u32),
    /// A file was dropped on the window, or chosen ([`crate::Window::choose_file`]).
    File(PathBuf),
    /// The system has no dialog to choose one: why.
    NoDialog(String),
}
