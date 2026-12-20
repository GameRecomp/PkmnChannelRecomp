// SPDX-License-Identifier: MIT
//! START, A, the left mouse button or a finger held for two seconds ends a video.
//!
//! The game notes in the video that it is done when its last picture is shown, and its script, which waits for that,
//! goes on. This makes the same note earlier (docs/RESEARCH.md, "Videos").

use rc_hw::button;
use rc_runtime::{physical, Machine, Ram, CLOCK};
use std::cell::RefCell;
use std::rc::Rc;

/// A video's fields: a byte that says it is done, and its player.
const DONE: u32 = 0x09;
const PLAYER: u32 = 0x18;
/// The player's: whether it plays.
const PLAYS: u32 = 0x3a0;

/// What is held, and how long.
const KEYS: u16 = button::START | button::A;
const HOLD: u64 = 2 * CLOCK;
/// The pointer, as far as this must know it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Touch {
    /// The game has its hand in the picture.
    pub hand: bool,
    /// The left button or a finger is down, whether or not it moves.
    pub down: bool,
}

/// Before that nothing is shown: it may be a short press.
const SHOWN: u64 = CLOCK / 5;
/// A short press is given to the game for so long, once it is over.
const SHORT: u64 = CLOCK / 15;
/// Nobody asked for so long: there is no video.
const GONE: u64 = CLOCK / 4;

#[derive(Default)]
pub struct Skip {
    now: u64,
    /// When the game asked last, with a video playing.
    plays: Option<u64>,
    /// Since when one of them is held, as far as it began in a video, and which.
    since: Option<(u64, u16)>,
    /// The video is to end.
    ends: bool,
    /// It has ended one and is still held: the game must not see it.
    used: bool,
    /// Until when the game sees a short press, and of what.
    short: Option<(u64, u16)>,
}

impl Skip {
    fn in_video(&self) -> bool {
        self.plays.is_some_and(|p| self.now < p + GONE)
    }

    /// How much of the time it was held, of 1, if a video is being ended so.
    pub fn held(&self) -> Option<f32> {
        let (since, _) = self.since.filter(|s| self.now > s.0 + SHOWN)?;
        let part = (self.now - since - SHOWN) as f32 / (HOLD - SHOWN) as f32;
        Some(part.min(1.0))
    }

    /// What of the player's buttons the game gets. In a video START and A wait: whether they are held is only known later.
    /// With the game's hand in the picture A is for that, and goes to the game at once.
    pub fn buttons(&mut self, now: u64, buttons: u16, touch: Touch) -> u16 {
        self.now = now;
        let others = buttons & !KEYS;
        if self.used {
            self.used = touch.down || buttons & KEYS != 0;
            return others;
        }
        self.short = self.short.filter(|s| now < s.0);
        let short = self.short.map_or(0, |s| s.1);
        let keys = if touch.hand { button::START } else { KEYS };
        let held = buttons & keys;
        if held == 0 && (touch.hand || !touch.down) {
            // (What only strayed over the picture was no press.)
            if let Some((_, which)) = self.since.take().filter(|s| s.1 != 0) {
                self.short = Some((now + SHORT, which));
                return buttons | which;
            }
            return buttons | short;
        }
        let Some((since, which)) = self.since else {
            if self.in_video() {
                self.since = Some((now, held));
                return buttons & !keys;
            }
            return buttons | short;
        };
        self.since = Some((since, which | held));
        if now >= since + HOLD || !self.in_video() {
            // (It may have ended by itself: what was held for it is not for what comes then.)
            (self.since, self.used) = (None, true);
            self.ends = self.in_video();
        }
        buttons & !keys
    }

    /// The game asks whether the video at `video` plays.
    fn asked(&mut self, ram: &Ram, video: u32) {
        let video = physical(video);
        let player = physical(ram.word(video + PLAYER));
        if player == 0 || ram.word(player + PLAYS) == 0 {
            return;
        }
        self.plays = Some(self.now);
        if std::mem::take(&mut self.ends) {
            ram.set_number(video + DONE, 1, 1);
        }
    }
}

/// Put it into the game, which asks at `at` whether a video plays.
pub fn install<D: rc_runtime::Devices>(machine: &mut Machine<D>, at: u32) -> Rc<RefCell<Skip>> {
    let skip = Rc::new(RefCell::new(Skip::default()));
    let s = skip.clone();
    machine.hook(
        at,
        Box::new(move |cpu, ram| s.borrow_mut().asked(ram, cpu.gpr[3])),
    );
    skip
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIDEO: u32 = 0x8000_1000;
    const BOTH: u16 = button::START | button::A;

    fn playing() -> (Skip, Ram) {
        let ram = Ram::default();
        ram.set_word(0x1000 + PLAYER, 0x8000_2000);
        ram.set_word(0x2000 + PLAYS, 1);
        (Skip::default(), ram)
    }

    /// The buttons held from `from` on for so long: whether the game got one of them, and after how long the video was done.
    fn hold(s: &mut Skip, ram: &Ram, from: u64, long: u64, buttons: u16) -> (bool, Option<u64>) {
        touch(s, ram, from, long, buttons, Touch::default())
    }

    fn touch(
        s: &mut Skip,
        ram: &Ram,
        from: u64,
        long: u64,
        buttons: u16,
        touch: Touch,
    ) -> (bool, Option<u64>) {
        let (mut seen, mut done) = (false, None);
        for now in (from..from + long).step_by((CLOCK / 60) as usize) {
            let got = s.buttons(now, buttons, touch);
            assert_eq!(got & button::B, buttons & button::B);
            seen |= got & KEYS != 0;
            s.asked(ram, VIDEO);
            if ram.number(0x1000 + DONE, 1) != 0 {
                done.get_or_insert(now - from);
            }
        }
        (seen, done)
    }

    #[test]
    fn held_it_ends_the_video() {
        let (mut s, ram) = playing();
        hold(&mut s, &ram, 0, CLOCK, 0);
        let (seen, done) = hold(&mut s, &ram, CLOCK, 4 * CLOCK, BOTH);
        assert!(!seen);
        let done = done.unwrap();
        assert!((HOLD..HOLD + CLOCK / 10).contains(&done), "{done}");
        // The next video is not ended with it, and the game does not get START afterwards either.
        ram.set_number(0x1000 + DONE, 1, 0);
        assert_eq!(
            hold(&mut s, &ram, 5 * CLOCK, 3 * CLOCK, BOTH),
            (false, None)
        );
        assert_eq!(hold(&mut s, &ram, 8 * CLOCK, CLOCK, 0), (false, None));
    }

    #[test]
    fn short_it_is_the_games() {
        let (mut s, ram) = playing();
        hold(&mut s, &ram, 0, CLOCK, 0);
        assert_eq!(hold(&mut s, &ram, CLOCK, CLOCK, BOTH), (false, None));
        assert_eq!(hold(&mut s, &ram, 2 * CLOCK, CLOCK / 5, 0), (true, None));
        assert_eq!(hold(&mut s, &ram, 3 * CLOCK, CLOCK, 0), (false, None));
    }

    #[test]
    fn without_a_video_nothing_changes() {
        let (mut s, ram) = (Skip::default(), Ram::default());
        assert_eq!(hold(&mut s, &ram, 0, 5 * CLOCK, BOTH), (true, None));
        assert_eq!(s.buttons(6 * CLOCK, button::A, Touch::default()), button::A);
    }

    #[test]
    fn a_finger_ends_it_even_if_it_strays() {
        let (mut s, ram) = playing();
        hold(&mut s, &ram, 0, CLOCK, 0);
        let down = Touch {
            hand: false,
            down: true,
        };
        // Not long enough: nothing is ended, and nothing was pressed.
        assert_eq!(touch(&mut s, &ram, CLOCK, CLOCK, 0, down), (false, None));
        assert!(s.held().is_some_and(|h| (0.3..0.6).contains(&h)));
        assert_eq!(hold(&mut s, &ram, 2 * CLOCK, CLOCK, 0), (false, None));
        assert_eq!(s.held(), None);
        let (seen, done) = touch(&mut s, &ram, 3 * CLOCK, 3 * CLOCK, 0, down);
        assert!(!seen && done.is_some());
    }

    #[test]
    fn with_a_hand_a_is_the_games() {
        let (mut s, ram) = playing();
        hold(&mut s, &ram, 0, CLOCK, 0);
        let hand = Touch {
            hand: true,
            down: true,
        };
        let got = touch(&mut s, &ram, CLOCK, 4 * CLOCK, button::A, hand);
        assert_eq!(got, (true, None));
    }
}
