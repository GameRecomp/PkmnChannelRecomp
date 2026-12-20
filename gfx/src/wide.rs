// SPDX-License-Identifier: MIT
//! What is flat in a wide picture.
//!
//! The game's cameras see more to the sides then, and what they see needs nothing. But what lies flat before the camera
//! was made for a picture of 4 to 3: texts and films would be drawn too wide, and what was to cover the picture, or to
//! wait beside it, does so no more (docs/RESEARCH.md, "Cameras").

use crate::transform::{Out, WIDTH};
use rc_hw::gx::{Flat, State, XF};

const VIEWPORT: usize = 0x101a;
const PROJECTION: usize = 0x1020;
/// The kind of the vertices' places, and where they are in memory.
const PLACES: (usize, usize) = (0x50, 0xa0);

/// The old picture's side, a little less, in its halves.
const SIDE: f32 = 0.993;
/// The balls of the wipe, in the game's units: how far from the middle they wait beside the old picture, and half their width.
const WAIT: f32 = 5.0;
const BALL: f32 = 1.0;
/// The old picture's half width in the same.
const HALF: f32 = 4.0;

/// What is done to a draw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fit {
    /// As wide as it was, in the middle.
    Narrow,
    /// The same, and black beside it.
    Film,
    /// What was at the old picture's sides goes to the new ones.
    Across,
    /// A ball goes as much farther as the picture is wider; what it draws along is longer.
    Ball,
    Band,
}

impl Fit {
    /// None: nothing needs to be done.
    pub fn of(state: &State) -> Option<Fit> {
        let f: &[f32; XF] = bytemuck::cast_ref(&*state.xf);
        // (What is only for a part of the picture becomes a texture: the television's.)
        if 2.0 * f[VIEWPORT] < WIDTH {
            return None;
        }
        if state.xf[PROJECTION + 6] != 0 {
            // Films are drawn from -1 to 1, texts in pixels from the middle. (The painting program has them from the corner:
            // what it draws it reads back.)
            return match [f[PROJECTION], f[PROJECTION + 1]].map(f32::abs) {
                [1.0, 0.0] => Some(Fit::Film),
                [scale, 0.0] if (scale - 2.0 / WIDTH).abs() < 1e-6 => Some(Fit::Narrow),
                _ => None,
            };
        }
        if state.cp[PLACES.0] >> 9 & 3 < 2 {
            return None;
        }
        let at = state.cp[PLACES.1] & 0x1ff_ffff;
        let (_, flat) = state.loaded.iter().find(|(r, _)| r.contains(&at))?;
        Some(match flat {
            Flat::Covers => Fit::Across,
            // (Only the bands write how deep they are.)
            Flat::Rolls if state.bp[0x40] & 16 == 0 => Fit::Ball,
            Flat::Rolls => Fit::Band,
        })
    }

    /// `middle`: where the model is, to the right of the camera, in the picture's halves at the distance 1. `wider`: how much
    /// wider than the console's the picture is.
    pub fn apply(self, out: &mut Out, middle: f32, wider: f32) {
        let [x, _, _, w] = &mut out.position;
        // So far the balls go now, to wait just outside.
        let farther = (HALF * wider + BALL) / WAIT;
        // (Longer than that: the bands begin behind the balls, and end where the picture does.)
        let longer = (2.0 * HALF * wider + BALL) / (2.0 * HALF + BALL) * 1.036;
        match self {
            Fit::Narrow | Fit::Film => *x /= wider,
            Fit::Across if x.abs() * wider >= SIDE * *w => *x *= wider,
            Fit::Across => {}
            Fit::Ball => *x += middle * (farther - 1.0),
            Fit::Band => *x = middle * farther + (*x - middle) * longer,
        }
    }
}

/// Where a draw's model is, as [`Fit::apply`] wants it.
pub fn middle(state: &State, matrix: u8) -> f32 {
    let f: &[f32; XF] = bytemuck::cast_ref(&*state.xf);
    f[4 * usize::from(matrix.min(61)) + 3] * f[PROJECTION]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(perspective: bool, scale: f32) -> State {
        let mut s = State::default();
        s.xf[VIEWPORT] = 320f32.to_bits();
        s.xf[PROJECTION] = scale.to_bits();
        s.xf[PROJECTION + 6] = u32::from(!perspective);
        s
    }

    fn moved(fit: Fit, x: f32, middle: f32) -> f32 {
        let mut out = Out {
            position: [x, 0.0, 0.0, 8.0],
            ..Out::default()
        };
        fit.apply(&mut out, middle, 4.0 / 3.0);
        out.position[0]
    }

    #[test]
    fn what_is_flat() {
        assert_eq!(Fit::of(&state(false, 1.0)), Some(Fit::Film));
        assert_eq!(Fit::of(&state(false, 2.0 / 640.0)), Some(Fit::Narrow));
        let mut corner = state(false, 2.0 / 640.0);
        corner.xf[PROJECTION + 1] = (-1f32).to_bits();
        assert_eq!(Fit::of(&corner), None);
        let mut part = state(false, 1.0);
        part.xf[VIEWPORT] = 224f32.to_bits();
        assert_eq!(Fit::of(&part), None);
        // By the file the places are from.
        let mut s = state(true, 1.5);
        s.cp[PLACES.0] = 2 << 9;
        s.cp[PLACES.1] = 0x1020;
        assert_eq!(Fit::of(&s), None);
        s.loaded = vec![
            (0x1000..0x2000, Flat::Covers),
            (0x2000..0x3000, Flat::Rolls),
        ];
        assert_eq!(Fit::of(&s), Some(Fit::Across));
        s.cp[PLACES.1] = 0x2020;
        assert_eq!(Fit::of(&s), Some(Fit::Ball));
        s.bp[0x40] = 16;
        assert_eq!(Fit::of(&s), Some(Fit::Band));
    }

    #[test]
    fn where_it_goes() {
        assert_eq!(moved(Fit::Narrow, 8.0, 0.0), 6.0);
        // What was at the side is there again, what was in the middle stays.
        assert_eq!(moved(Fit::Across, 6.0, 0.0), 8.0);
        assert_eq!(moved(Fit::Across, -6.0, 0.0), -8.0);
        assert_eq!(moved(Fit::Across, 3.0, 0.0), 3.0);
        // A ball that waited beside the old picture (6 of 8 units wide, so 1.5 for each of its own) waits beside the new one.
        let near = moved(Fit::Ball, 6.0, 7.5);
        assert!((near - 8.0).abs() < 1e-5, "{near}");
        let far = moved(Fit::Ball, 9.0, 7.5);
        assert!((far - near - 3.0).abs() < 1e-5, "{far}");
    }
}
