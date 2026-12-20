// SPDX-License-Identifier: MIT
//! START held for two seconds ends a video.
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

/// How long START is held.
const HOLD: u64 = 2 * CLOCK;
/// A short press is given to the game for so long, once it is over.
const SHORT: u64 = CLOCK / 15;
/// Nobody asked for so long: there is no video.
const GONE: u64 = CLOCK / 4;

#[derive(Default)]
pub struct Skip {
    now: u64,
    /// When the game asked last, with a video playing.
    plays: Option<u64>,
    /// Since when START is held, as far as it began in a video.
    since: Option<u64>,
    /// The video is to end.
    ends: bool,
    /// START has ended one and is still held: the game must not see it.
    used: bool,
    /// Until when the game sees a short press.
    short: Option<u64>,
}

impl Skip {
    fn in_video(&self) -> bool {
        self.plays.is_some_and(|p| self.now < p + GONE)
    }

    /// What of the player's buttons the game gets. In a video START waits: whether it is held is only known later.
    pub fn buttons(&mut self, now: u64, buttons: u16) -> u16 {
        self.now = now;
        let start = buttons & button::START != 0;
        let others = buttons & !button::START;
        if self.short.is_some_and(|s| now >= s) {
            self.short = None;
        }
        let short = if self.short.is_some() {
            button::START
        } else {
            0
        };
        if !start {
            self.used = false;
            if self.since.take().is_some() {
                self.short = Some(now + SHORT);
                return buttons | button::START;
            }
            return others | short;
        }
        if self.used {
            return others;
        }
        match self.since {
            Some(since) if now >= since + HOLD => {
                (self.since, self.used) = (None, true);
                self.ends = self.in_video();
                others
            }
            Some(_) => others,
            None if self.in_video() => {
                self.since = Some(now);
                others
            }
            None => buttons,
        }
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

    /// The buttons held from `from` on for so long: whether the game got START, and after how long the video was done.
    fn hold(s: &mut Skip, ram: &Ram, from: u64, long: u64, buttons: u16) -> (bool, Option<u64>) {
        let (mut seen, mut done) = (false, None);
        for now in (from..from + long).step_by((CLOCK / 60) as usize) {
            let got = s.buttons(now, buttons);
            assert_eq!(got & button::A, buttons & button::A);
            seen |= got & button::START != 0;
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
        assert_eq!(s.buttons(6 * CLOCK, button::A), button::A);
    }
}
