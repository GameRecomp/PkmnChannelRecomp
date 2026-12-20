// SPDX-License-Identifier: MIT
//! A wide picture, 16 to 9.
//!
//! The game asks its camera for its sides' ratio wherever that matters: what is seen, what need not be drawn, how far the
//! hand goes, what it points at. So this is the one number that is changed, whenever a camera is about to be used for the
//! whole picture (docs/RESEARCH.md, "Cameras"). Others, as the television's, stay as they are.

use rc_hw::gx::Flat;
use rc_hw::Console;
use rc_manifest::Patches;
use rc_runtime::{physical, Machine, Ram, CLOCK};
use std::cell::Cell;
use std::rc::Rc;

/// A camera's fields: the left and the right side of its part of the picture, its ratio, and whether it has one.
const LEFT: u32 = 0x0c;
const RIGHT: u32 = 0x10;
const RATIO: u32 = 0x44;
const KIND: u32 = 0x50;
/// The kind with an angle and a ratio.
const PERSPECTIVE: u64 = 1;

/// The whole picture's width in the console's pixels.
const WHOLE: f32 = 640.0;

pub const USUAL: f32 = 4.0 / 3.0;
pub const WIDE: f32 = 16.0 / 9.0;
/// In a window of this ratio both are as large.
pub const MIDDLE: f32 = 1.5396;

/// The game is about to use a camera.
fn used(ram: &Ram, camera: u32, on: bool) {
    let camera = physical(camera);
    if camera == 0 || ram.number(camera + KIND, 1) != PERSPECTIVE {
        return;
    }
    let [left, right, ratio] = [LEFT, RIGHT, RATIO].map(|o| f32::from_bits(ram.word(camera + o)));
    let is = |r: f32| (ratio - r).abs() < 0.01;
    // (One that has a ratio of its own has a reason.)
    if !is(USUAL) && !is(WIDE) {
        return;
    }
    let now = if on && right - left >= WHOLE {
        WIDE
    } else {
        USUAL
    };
    if !is(now) {
        ram.set_word(camera + RATIO, now.to_bits());
    }
}

/// So long after the painting program's last picture the next ones are wide again.
const AFTER: u64 = CLOCK / 4;

/// Whether the cameras see a wide picture.
#[derive(Default)]
pub struct Wide {
    on: Cell<bool>,
    /// The painting program has made a picture since somebody looked, and until when it is taken to go on. What it draws it
    /// reads back, so it must not be another size.
    paints: Cell<bool>,
    until: Cell<u64>,
}

impl Wide {
    /// The painting program is at work: it reads back every picture it makes.
    pub fn paints(&self, now: u64) -> bool {
        self.paints.get() || now < self.until.get()
    }

    /// The player wants it, or not; whether it is wide now.
    pub fn set(&self, on: bool, now: u64) -> bool {
        if self.paints.take() {
            self.until.set(now + AFTER);
        }
        self.on.set(on && now >= self.until.get());
        self.on.get()
    }
}

/// Put it into the game, if its addresses are known.
pub fn install(machine: &mut Machine<Console>, at: &Patches) -> Option<Rc<Wide>> {
    let camera = at.camera?;
    let wide = Rc::new(Wide::default());
    let w = wide.clone();
    machine.hook(
        camera,
        Box::new(move |cpu, ram| used(ram, cpu.gpr[3], w.on.get())),
    );
    if let Some(painting) = at.painting {
        let w = wide.clone();
        machine.hook(painting, Box::new(move |_, _| w.paints.set(true)));
    }
    for begin in &at.covers {
        machine.devices().watch(begin, Flat::Covers);
    }
    if let Some(begin) = &at.rolls {
        machine.devices().watch(begin, Flat::Rolls);
    }
    Some(wide)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_while_painting() {
        let w = Wide::default();
        assert!(!w.set(false, 0) && w.set(true, 1));
        w.paints.set(true);
        assert!(!w.set(true, 2) && !w.set(true, AFTER));
        assert!(w.set(true, 2 + AFTER));
    }

    #[test]
    fn only_cameras_for_the_whole_picture() {
        let ram = Ram::default();
        let ratio = |width: f32, kind: u64, before: f32, on: bool| {
            ram.set_word(0x1000 + RIGHT, width.to_bits());
            ram.set_number(0x1000 + KIND, 1, kind);
            ram.set_word(0x1000 + RATIO, before.to_bits());
            used(&ram, 0x8000_1000, on);
            f32::from_bits(ram.word(0x1000 + RATIO))
        };
        assert_eq!(ratio(640.0, 1, USUAL, true), WIDE);
        assert_eq!(ratio(640.0, 1, WIDE, false), USUAL);
        // The television's; one without a ratio; one with its own.
        assert_eq!(ratio(448.0, 1, USUAL, true), USUAL);
        assert_eq!(ratio(640.0, 3, USUAL, true), USUAL);
        assert_eq!(ratio(640.0, 1, 1.0, true), 1.0);
        // It is used for the whole picture first, then for a part.
        assert_eq!(ratio(448.0, 1, WIDE, true), USUAL);
    }
}
