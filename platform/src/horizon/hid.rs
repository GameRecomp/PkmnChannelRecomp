// SPDX-License-Identifier: MIT
//! The Switch's controllers and touch screen through libnx: the Joy-Cons (attached, held together or
//! one alone) and a Pro Controller as one gamepad, the touch screen's fingers (there are none in
//! the dock), the first one as the mouse.

use crate::{Button, Event, GamepadAxis, GamepadButton};

/// libnx's `PadState` (runtime/pad.h).
#[repr(C)]
#[derive(Default)]
struct PadState {
    id_mask: u8,
    active_id_mask: u8,
    read_handheld: bool,
    active_handheld: bool,
    style_set: u32,
    attributes: u32,
    buttons_cur: u64,
    buttons_old: u64,
    sticks: [[i32; 2]; 2],
    gc_triggers: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct TouchState {
    delta_time: u64,
    attributes: u32,
    finger_id: u32,
    x: u32,
    y: u32,
    diameter_x: u32,
    diameter_y: u32,
    rotation_angle: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct TouchScreenState {
    sampling_number: u64,
    count: i32,
    reserved: u32,
    touches: [TouchState; 16],
}

unsafe extern "C" {
    fn padConfigureInput(max_players: u32, style_set: u32);
    fn padInitializeWithMask(pad: *mut PadState, mask: u64);
    fn padUpdate(pad: *mut PadState);
    fn hidInitializeTouchScreen();
    fn hidGetTouchScreenStates(states: *mut TouchScreenState, count: usize) -> usize;
}

/// `HidNpadIdType`: the first player's controller, and the Joy-Cons attached to the console.
const PLAYER_1: u32 = 0;
const HANDHELD: u32 = 0x20;
/// `HidNpadStyleSet_NpadStandard`: Pro Controller, Joy-Cons attached, both held, one alone.
const STANDARD: u32 = 0x1f;

/// The bits of `HidNpadButton`, by place.
const BUTTONS: [(u32, GamepadButton); 14] = [
    (0, GamepadButton::East),  // A
    (1, GamepadButton::South), // B
    (2, GamepadButton::North), // X
    (3, GamepadButton::West),  // Y
    (4, GamepadButton::LeftStick),
    (5, GamepadButton::RightStick),
    (6, GamepadButton::LeftShoulder),
    (7, GamepadButton::RightShoulder),
    (10, GamepadButton::Start), // +
    (11, GamepadButton::Back),  // -
    (12, GamepadButton::Left),
    (13, GamepadButton::Up),
    (14, GamepadButton::Right),
    (15, GamepadButton::Down),
];
/// ZL and ZR.
const TRIGGERS: [(u32, GamepadAxis); 2] = [
    (8, GamepadAxis::LeftTrigger),
    (9, GamepadAxis::RightTrigger),
];
const STICKS: [[GamepadAxis; 2]; 2] = [
    [GamepadAxis::LeftX, GamepadAxis::LeftY],
    [GamepadAxis::RightX, GamepadAxis::RightY],
];

pub struct Input {
    pad: PadState,
    sticks: [[i32; 2]; 2],
    fingers: Vec<(u32, f32, f32)>,
    /// The finger that is the mouse.
    mouse: Option<u32>,
}

impl Input {
    pub fn new() -> Input {
        let mut pad = PadState::default();
        // SAFETY: plain calls into libnx, which has set up its input at the start.
        unsafe {
            padConfigureInput(1, STANDARD);
            padInitializeWithMask(&mut pad, 1 << PLAYER_1 | 1 << HANDHELD);
            hidInitializeTouchScreen();
        }
        Input {
            pad,
            sticks: [[0; 2]; 2],
            fingers: Vec::new(),
            mouse: None,
        }
    }

    /// What has happened since the last time.
    pub fn poll(&mut self, out: &mut Vec<Event>) {
        self.controller(out);
        self.touch(out);
    }

    fn controller(&mut self, out: &mut Vec<Event>) {
        let before = self.pad.buttons_cur;
        // SAFETY: the state set up in `new`.
        unsafe { padUpdate(&mut self.pad) };
        let now = self.pad.buttons_cur;
        let changed = |bit: u32| (before ^ now) >> bit & 1 != 0;
        let down = |bit: u32| now >> bit & 1 != 0;
        for (bit, button) in BUTTONS {
            if changed(bit) {
                out.push(Event::GamepadButton {
                    pad: 0,
                    button,
                    down: down(bit),
                });
            }
        }
        for (bit, axis) in TRIGGERS {
            if changed(bit) {
                out.push(Event::GamepadAxis {
                    pad: 0,
                    axis,
                    value: f32::from(down(bit)),
                });
            }
        }
        for ((now, before), axes) in self.pad.sticks.iter().zip(&mut self.sticks).zip(STICKS) {
            for k in 0..2 {
                if now[k] != before[k] {
                    before[k] = now[k];
                    // (libnx's y points up.)
                    let value = if k == 0 { now[k] } else { -now[k] };
                    out.push(Event::GamepadAxis {
                        pad: 0,
                        axis: axes[k],
                        value: (value as f32 / 32767.0).clamp(-1.0, 1.0),
                    });
                }
            }
        }
    }

    fn touch(&mut self, out: &mut Vec<Event>) {
        let mut state = TouchScreenState::default();
        // SAFETY: room for one state.
        if unsafe { hidGetTouchScreenStates(&mut state, 1) } == 0 {
            return;
        }
        let now: Vec<(u32, f32, f32)> = state.touches[..state.count.clamp(0, 16) as usize]
            .iter()
            .map(|t| (t.finger_id, t.x as f32, t.y as f32))
            .collect();
        let before = std::mem::take(&mut self.fingers);
        let button = |x, y, down| Event::PointerButton {
            x,
            y,
            button: Button::Left,
            down,
        };
        for &(id, x, y) in before.iter().filter(|b| now.iter().all(|n| n.0 != b.0)) {
            if self.mouse == Some(id) {
                self.mouse = None;
                out.push(button(x, y, false));
            }
            out.push(Event::Finger { down: false });
        }
        for &(id, x, y) in &now {
            let was = before.iter().find(|b| b.0 == id);
            if was.is_none() {
                out.push(Event::Finger { down: true });
                self.mouse = self.mouse.or(now.len().eq(&1).then_some(id));
            }
            if self.mouse == Some(id) && was.is_none_or(|w| (w.1, w.2) != (x, y)) {
                out.push(Event::PointerMoved { x, y });
            }
            if self.mouse == Some(id) && was.is_none() {
                out.push(button(x, y, true));
            }
        }
        self.fingers = now;
    }
}

/// libnx's `HidVibrationValue`: strength and frequency of the low and the high band.
#[repr(C)]
#[derive(Clone, Copy)]
struct VibrationValue([f32; 4]);

unsafe extern "C" {
    fn hidInitializeVibrationDevices(handles: *mut u32, count: i32, id: u32, style: u32) -> u32;
    fn hidSendVibrationValues(
        handles: *const u32,
        values: *const VibrationValue,
        count: i32,
    ) -> u32;
}

/// The motors of a Pro Controller, the Joy-Cons attached, and both held.
#[derive(Default)]
pub struct Rumble {
    /// (Opened when they are wanted first.)
    motors: Option<[[u32; 2]; 3]>,
    on: bool,
}

impl Rumble {
    pub fn set(&mut self, on: bool) {
        if on == self.on {
            return;
        }
        self.on = on;
        let motors = self.motors.get_or_insert_with(|| {
            [(PLAYER_1, 1), (HANDHELD, 2), (PLAYER_1, 4)].map(|(id, style)| {
                let mut handles = [0; 2];
                // SAFETY: room for two.
                unsafe { hidInitializeVibrationDevices(handles.as_mut_ptr(), 2, id, style) };
                handles
            })
        });
        let strength = if on { 0.6 } else { 0.0 };
        let value = VibrationValue([strength, 160.0, strength, 320.0]);
        for handles in motors {
            // SAFETY: two handles and two values. (What is not there does nothing.)
            unsafe { hidSendVibrationValues(handles.as_ptr(), [value; 2].as_ptr(), 2) };
        }
    }
}
