// SPDX-License-Identifier: MIT
//! A wide picture: 16 to 9, or as wide as the window.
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
/// The television's zoom: 3 is all of the picture. (Its programs are made for a television: there is nothing beside them.)
const ZOOM: u32 = 0x244;
const ZOOMED: u32 = 3;
/// The kind with an angle and a ratio.
const PERSPECTIVE: u64 = 1;

/// The whole picture's width in the console's pixels.
const WHOLE: f32 = 640.0;

pub const USUAL: f32 = 4.0 / 3.0;
pub const WIDE: f32 = 16.0 / 9.0;
/// Wider than this it does not get: two screens side by side.
pub const WIDEST: f32 = 32.0 / 9.0;

/// The last bits of every ratio that is ours, so that it is known again in a camera that was not used for long.
const OURS: u32 = 0xa5;

/// The picture's ratio where there is room of this one. Higher than the console's it is never: then there are bars.
pub fn within(room: f32) -> f32 {
    // (A pixel more or less makes nothing wide.)
    if room < USUAL * 1.005 {
        USUAL
    } else {
        f32::from_bits(room.min(WIDEST).to_bits() & !0xff | OURS)
    }
}

fn is_ours(ratio: f32) -> bool {
    ratio.to_bits() & 0xff == OURS && (USUAL..WIDEST + 0.01).contains(&ratio)
}

/// The game is about to use a camera.
fn used(ram: &Ram, camera: u32, wanted: f32) {
    let camera = physical(camera);
    if camera == 0 || ram.number(camera + KIND, 1) != PERSPECTIVE {
        return;
    }
    let [left, right, ratio] = [LEFT, RIGHT, RATIO].map(|o| f32::from_bits(ram.word(camera + o)));
    let is = |r: f32| (ratio - r).abs() < 1e-4;
    // (One that has a ratio of its own has a reason.)
    if (ratio - USUAL).abs() >= 0.005 && !is_ours(ratio) {
        return;
    }
    let now = if right - left >= WHOLE { wanted } else { USUAL };
    if !is(now) {
        ram.set_word(camera + RATIO, now.to_bits());
    }
}

/// So long after the painting program's last picture the next ones are wide again.
const AFTER: u64 = CLOCK / 4;

/// How wide a picture the cameras see.
pub struct Wide {
    ratio: Cell<f32>,
    /// The painting program has made a picture since somebody looked, and until when it is taken to go on. What it draws it
    /// reads back, so it must not be another size.
    paints: Cell<bool>,
    until: Cell<u64>,
    /// The television, once it has been zoomed, and whether it is now.
    television: Cell<u32>,
    zoomed: Cell<bool>,
}

impl Default for Wide {
    fn default() -> Wide {
        Wide {
            ratio: Cell::new(USUAL),
            paints: Cell::default(),
            until: Cell::default(),
            television: Cell::default(),
            zoomed: Cell::default(),
        }
    }
}

impl Wide {
    /// The painting program is at work: it reads back every picture it makes.
    pub fn paints(&self, now: u64) -> bool {
        self.paints.get() || now < self.until.get()
    }

    /// The player wants this ratio; which one it is now.
    pub fn set(&self, ratio: f32, now: u64) -> f32 {
        if self.paints.take() {
            self.until.set(now + AFTER);
        }
        let free = now >= self.until.get() && !self.zoomed.get();
        self.ratio.set(if free { within(ratio) } else { USUAL });
        self.ratio.get()
    }
}

/// Put it into the game, if its addresses are known.
pub fn install(machine: &mut Machine<Console>, at: &Patches) -> Option<Rc<Wide>> {
    let camera = at.camera?;
    let wide = Rc::new(Wide::default());
    let w = wide.clone();
    machine.hook(
        camera,
        Box::new(move |cpu, ram| {
            let tv = physical(w.television.get());
            let zoom = if tv == 0 { 0 } else { ram.word(tv + ZOOM) };
            // (Something else: it is gone.)
            if zoom > ZOOMED {
                w.television.set(0);
            }
            w.zoomed.set(zoom == ZOOMED);
            used(
                ram,
                cpu.gpr[3],
                if zoom == ZOOMED { USUAL } else { w.ratio.get() },
            );
        }),
    );
    for &zoom in &at.zoom {
        let w = wide.clone();
        machine.hook(zoom, Box::new(move |cpu, _| w.television.set(cpu.gpr[3])));
    }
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
        let wide = within(WIDE);
        assert_eq!((w.set(USUAL, 0), w.set(WIDE, 1)), (USUAL, wide));
        w.paints.set(true);
        assert_eq!((w.set(WIDE, 2), w.set(WIDE, AFTER)), (USUAL, USUAL));
        assert_eq!(w.set(WIDE, 2 + AFTER), wide);
    }

    #[test]
    fn within_what_is_possible() {
        assert_eq!([0.5, USUAL, 1.335].map(within), [USUAL; 3]);
        assert!([WIDE, 1.6, 21.0 / 9.0]
            .iter()
            .all(|&r| (within(r) - r).abs() < 1e-4 && is_ours(within(r))));
        assert!((within(9.0) - WIDEST).abs() < 1e-4 && is_ours(within(9.0)));
        assert!(!is_ours(USUAL) && !is_ours(WIDE));
    }

    #[test]
    fn only_cameras_for_the_whole_picture() {
        let ram = Ram::default();
        let ratio = |width: f32, kind: u64, before: f32, wanted: f32| {
            ram.set_word(0x1000 + RIGHT, width.to_bits());
            ram.set_number(0x1000 + KIND, 1, kind);
            ram.set_word(0x1000 + RATIO, before.to_bits());
            used(&ram, 0x8000_1000, wanted);
            f32::from_bits(ram.word(0x1000 + RATIO))
        };
        let (wide, wider) = (within(WIDE), within(2.4));
        assert_eq!(ratio(640.0, 1, USUAL, wide), wide);
        assert_eq!(ratio(640.0, 1, wide, wider), wider);
        assert_eq!(ratio(640.0, 1, wider, USUAL), USUAL);
        // The television's; one without a ratio; one with its own.
        assert_eq!(ratio(448.0, 1, USUAL, wide), USUAL);
        assert_eq!(ratio(640.0, 3, USUAL, wide), USUAL);
        assert_eq!(ratio(640.0, 1, 1.0, wide), 1.0);
        // It is used for the whole picture first, then for a part.
        assert_eq!(ratio(448.0, 1, wide, wide), USUAL);
    }
}
