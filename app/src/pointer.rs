// SPDX-License-Identifier: MIT
//! The mouse, or a finger, as the hand in the game.
//!
//! The game moves its hand with the stick. Where it is about to, this puts the hand where the pointer is instead and
//! lets the game go on as always: what the hand is over, what it may do there and how the view turns when it is pushed
//! against the edge are the game's own affairs (docs/RESEARCH.md, "The hand").
//!
//! Where there is no hand, the game wants the stick or the cross: there the pointer is dragged.

use crate::skip::Touch;
use crate::wide::USUAL;
use rc_gfx::Hand;
use rc_hw::button;
use rc_platform::Button;
use rc_runtime::{physical, Cpu, Machine, Ram, CLOCK};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

/// The hand's fields: where it is, whether it glides to a button by itself, whether there is one.
const X: u32 = 0x08;
const Y: u32 = 0x0c;
const DEPTH: u32 = 0x1c;
/// How much of the usual picture's half is beyond the places from where the hand turns the view, each way; of a wide one
/// it is as large a part.
const MARGIN: [u32; 2] = [0x20, 0x24];
const THERE: u32 = 0x3c;
const GLIDES: u32 = 0x3e;
/// How far the picture reaches up from its middle in the hand's units, and as many times its ratio to the side.
const REACH: f32 = 3.0;
/// So near to the picture's edge (of 1) the hand is pushed against it, which turns the view where it can be turned.
const EDGE: f32 = 0.85;
/// The stick's way where that begins (the game takes no less than an eighth), and at the very edge.
const PUSH: [f32; 2] = [0.15, 0.8];
/// So far, in halves of the picture, the pointer is dragged for one push of the stick; the last ones are let go.
const STEP: f32 = 0.2;
const STEPS: usize = 6;
/// Moved by more than this it is dragged, and no press any more.
const STRAY: f32 = 0.05;
/// How long such a push is, and the pause after it.
const PUSHED: [u64; 2] = [CLOCK / 10, CLOCK / 8];
/// Held for so long without being dragged, a button is held for the game too.
const HOLD: u64 = CLOCK / 4;
/// A button is down at least so long, or the game could miss it, and comes so long after the hand got there.
const LEAST: u64 = CLOCK / 15;
const AFTER: u64 = CLOCK / 50;
/// So near to the pointer, in its units, the hand is where that is.
const NEAR: f32 = 0.1;
/// Without a hand for so long the pointer has none.
const GONE: u64 = CLOCK / 8;

/// The left button, or a finger, is down where there is no hand.
struct Drag {
    from: [f32; 2],
    since: u64,
    /// It was moved: it is no press.
    strayed: bool,
}

/// What the pointer wants, and what became of it.
pub struct Pointer {
    /// From the picture's middle: -1 to 1, right and up.
    at: Option<[f32; 2]>,
    /// It has moved since the hand was there last.
    moved: bool,
    /// The buttons that are down, as the console's.
    held: u16,
    /// What is pressed, and until when: none while it is held.
    pressed: u16,
    until: Option<u64>,
    /// When the hand got to where the pointer is; when there was one last; whether there ever was.
    arrived: Option<u64>,
    seen: Option<u64>,
    now: u64,
    /// The player used the pointer last, and no controller: the hand stays with it, wherever the game puts it.
    leads: bool,
    /// The hand is where the pointer is.
    follows: bool,
    /// It pushes the hand against the edge, to turn the view.
    turns: bool,
    /// Where the game says what its scene allows.
    scene: u32,
    drag: Option<Drag>,
    /// The stick's pushes, right and up, and since when the first one is on.
    pushes: VecDeque<[i8; 2]>,
    pushed: Option<u64>,
    /// The picture's sides, the width by the height.
    pub ratio: f32,
    /// Who draws it is told where it is.
    pub drawn: Hand,
}

impl Default for Pointer {
    fn default() -> Pointer {
        Pointer {
            at: None,
            moved: false,
            held: 0,
            pressed: 0,
            until: None,
            arrived: None,
            seen: None,
            now: 0,
            leads: false,
            follows: false,
            turns: false,
            scene: 0,
            drag: None,
            pushes: VecDeque::new(),
            pushed: None,
            ratio: USUAL,
            drawn: Hand::default(),
        }
    }
}

/// The console's button for one of the mouse's.
fn of(b: Button) -> u16 {
    match b {
        Button::Left => button::A,
        Button::Right => button::B,
        Button::Middle => button::START,
    }
}

impl Pointer {
    /// `at`: in parts of the picture, from its upper left corner.
    pub fn moved(&mut self, at: [f32; 2]) {
        let at = [at[0] * 2.0 - 1.0, 1.0 - at[1] * 2.0].map(|v| v.clamp(-1.0, 1.0));
        if self.at != Some(at) {
            (self.at, self.moved, self.arrived) = (Some(at), true, None);
            self.leads = true;
        }
        let Some(drag) = &mut self.drag else { return };
        for i in 0..2 {
            drag.strayed |= (at[i] - drag.from[i]).abs() > STRAY;
            while (at[i] - drag.from[i]).abs() >= STEP {
                let way = (at[i] - drag.from[i]).signum();
                drag.from[i] += way * STEP;
                let mut push = [0; 2];
                push[i] = way as i8;
                if self.pushes.len() < STEPS {
                    self.pushes.push_back(push);
                }
            }
        }
    }

    /// It is not over the window any more: nothing is pushed.
    pub fn left(&mut self) {
        self.at = None;
        self.moved = false;
        self.turns = false;
    }

    /// Everything is let go, and that is no press.
    pub fn forget(&mut self) {
        self.left();
        (self.held, self.pressed, self.until) = (0, 0, None);
        (self.drag, self.pushed) = (None, None);
        self.pushes.clear();
    }

    pub fn button(&mut self, b: Button, down: bool) {
        let b = of(b);
        if b == button::A {
            // Where there is no hand it is known later whether it is a press.
            if let (true, false, Some(from)) = (down, self.has_hand(), self.at) {
                self.drag = Some(Drag {
                    from,
                    since: self.now,
                    strayed: false,
                });
                return;
            }
            match self.drag.take().map(|d| d.strayed) {
                Some(false) => return self.press(b),
                Some(true) => return,
                None => {}
            }
        }
        if down {
            self.held |= b;
            self.press(b);
        } else {
            self.held &= !b;
        }
    }

    fn press(&mut self, b: u16) {
        self.pressed |= b;
        self.until = None;
        // (The hand may be elsewhere, by the stick.)
        self.moved = self.at.is_some();
        self.leads |= self.moved;
        self.arrived = None;
    }

    /// The player has pressed something else: the game may put the hand where it wants.
    pub fn rests(&mut self) {
        self.leads = false;
    }

    /// What of the stick's way, right and up, is the pointer's at this time.
    pub fn way(&mut self, now: u64) -> Option<[i8; 2]> {
        let push = *self.pushes.front()?;
        let since = *self.pushed.get_or_insert(now);
        if now < since + PUSHED[0] {
            return Some(push);
        }
        if now >= since + PUSHED[0] + PUSHED[1] {
            self.pushes.pop_front();
            self.pushed = None;
        }
        None
    }

    /// Whether the hand follows the pointer now.
    pub fn has_hand(&self) -> bool {
        self.seen.is_some_and(|s| self.now < s + GONE)
    }

    /// Whether it is where the pointer is, too.
    pub fn follows(&self) -> bool {
        self.has_hand() && self.follows && self.at.is_some()
    }

    /// The buttons for the game, at this time.
    pub fn buttons(&mut self, now: u64) -> u16 {
        self.now = now;
        if let Some(d) = &self.drag {
            if !d.strayed && now >= d.since + HOLD {
                self.drag = None;
                self.held |= button::A;
                self.press(button::A);
            }
        }
        if self.pressed == 0 {
            return 0;
        }
        // The hand first: the game would take the press for where it was.
        if self.has_hand() && self.moved {
            return 0;
        }
        if self.arrived.is_some_and(|a| now < a + AFTER) {
            return 0;
        }
        let until = *self.until.get_or_insert(now + LEAST);
        if now >= until {
            self.pressed &= self.held;
        }
        // Before there ever was a hand the game waits for START, which a finger does not have.
        let first = self.seen.is_none() && self.pressed & button::A != 0;
        self.pressed | if first { button::START } else { 0 }
    }

    /// What the end of a video must know.
    pub fn touch(&self) -> Touch {
        Touch {
            hand: self.has_hand(),
            down: self.drag.is_some() || self.held & button::A != 0,
        }
    }

    /// The game is about to see to its hand, which is the object at `hand`.
    fn hand(&mut self, ram: &Ram, hand: u32) {
        let hand = physical(hand);
        if ram.number(hand + THERE, 1) == 0 {
            return;
        }
        self.seen = Some(self.now);
        let [x, y, depth] = [X, Y, DEPTH].map(|o| f32::from_bits(ram.word(hand + o)));
        self.drawn.is_at([x, y, depth]);
        if ram.number(hand + GLIDES, 1) != 0 && !self.moved {
            self.leads = false;
        }
        let reach = self.reach();
        let at = self.at.map(|at| [at[0] * reach[0], at[1] * reach[1]]);
        let near = |at: [f32; 2]| (at[0] - x).abs().max((at[1] - y).abs()) < NEAR;
        // (It may have been moved while there was no hand.)
        let leads = self.leads || self.moved;
        self.follows = at.is_some_and(|at| leads || near(at));
        // (A new scene puts it elsewhere, or on an answer: it comes back.)
        let Some(at) = at.filter(|_| leads) else {
            return;
        };
        ram.set_number(hand + GLIDES, 1, 0);
        ram.set_word(hand + X, at[0].to_bits());
        ram.set_word(hand + Y, at[1].to_bits());
        self.drawn.is_at([at[0], at[1], depth]);
        if std::mem::take(&mut self.moved) {
            self.arrived = Some(self.now);
        }
    }

    /// The game is about to move it by the stick: the first two floating-point registers.
    fn stick(&mut self, cpu: &mut Cpu, ram: &Ram) {
        let hand = physical(cpu.gpr[3]);
        let pushed = |cpu: &Cpu| [1, 2].map(|r| cpu.f(r, 0) != 0.0);
        self.turns = false;
        let stick = pushed(cpu);
        self.leads &= stick == [false; 2];
        let Some(at) = self.at.filter(|_| self.turnable(ram)) else {
            if stick != [false; 2] {
                self.drawn.moves_on();
            }
            return;
        };
        let reach = self.reach();
        for i in 0..2 {
            let over = (at[i].abs() - EDGE) / (1.0 - EDGE);
            if over <= 0.0 || stick[i] {
                continue;
            }
            // The view turns when the hand comes over a border from within, so it has to be there first.
            let margin = f32::from_bits(ram.word(hand + MARGIN[i]));
            let border = reach[i] * (1.0 - margin / [REACH * USUAL, REACH][i]);
            let place = border * 0.999 * at[i].signum();
            ram.set_word(hand + [X, Y][i], place.to_bits());
            let push = f64::from((PUSH[0] + (PUSH[1] - PUSH[0]) * over) * at[i].signum());
            cpu.set_f(1 + i, 0, push);
            cpu.set_f(1 + i, 1, push);
            self.turns = true;
        }
        if self.turns {
            let [x, y, depth] = [X, Y, DEPTH].map(|o| f32::from_bits(ram.word(hand + o)));
            self.drawn.is_at([x, y, depth]);
        }
        if pushed(cpu) != [false; 2] {
            self.drawn.moves_on();
        }
    }

    /// How far the picture reaches to the side and up, in the hand's units.
    fn reach(&self) -> [f32; 2] {
        [REACH * self.ratio, REACH]
    }

    /// Whether the scene lets the hand turn the view.
    fn turnable(&self, ram: &Ram) -> bool {
        let follow = |at: u32| match ram.word(physical(at)) {
            0 => None,
            next => Some(next),
        };
        let scene = follow(self.scene).and_then(|s| follow(s + 0x0c));
        scene.is_some_and(|s| ram.word(physical(s + 0xe4)) == 0)
    }
}

/// Put it into the game, whose two functions for the hand are at `at`, followed by where it keeps its scene.
pub fn install<D: rc_runtime::Devices>(
    machine: &mut Machine<D>,
    at: [u32; 3],
) -> Rc<RefCell<Pointer>> {
    let pointer = Rc::new(RefCell::new(Pointer {
        scene: at[2],
        ..Pointer::default()
    }));
    let p = pointer.clone();
    machine.hook(
        at[0],
        Box::new(move |cpu, ram| p.borrow_mut().hand(ram, cpu.gpr[3])),
    );
    let p = pointer.clone();
    machine.hook(
        at[1],
        Box::new(move |cpu, ram| p.borrow_mut().stick(cpu, ram)),
    );
    pointer
}

#[cfg(test)]
mod tests {
    use super::*;

    const HAND: u32 = 0x8000_1000;

    fn place(ram: &Ram) -> [f32; 2] {
        [X, Y].map(|o| f32::from_bits(ram.word(0x1000 + o)))
    }

    #[test]
    fn the_hand_goes_first_and_then_the_button() {
        let (mut p, ram) = (Pointer::default(), Ram::default());
        ram.set_number(0x1000 + THERE, 1, 1);
        ram.set_number(0x1000 + GLIDES, 1, 1);
        p.buttons(1000);
        p.hand(&ram, HAND);
        assert!(p.has_hand());
        assert_eq!(place(&ram), [0.0, 0.0]);
        p.moved([0.75, 0.25]);
        p.button(Button::Left, true);
        p.button(Button::Left, false);
        assert_eq!(p.buttons(2000), 0);
        p.hand(&ram, HAND);
        assert_eq!(
            (place(&ram), ram.number(0x1000 + GLIDES, 1)),
            ([2.0, 1.5], 0)
        );
        assert!(p.follows());
        // A field later it is pressed, long enough, though it was let go at once; then no more.
        let then = 2000 + AFTER;
        assert_eq!(p.buttons(then), button::A);
        assert_eq!(p.buttons(then + LEAST / 2), button::A);
        p.buttons(then + LEAST);
        assert_eq!(p.buttons(then + LEAST + 1), 0);
        // A new scene puts it elsewhere: it comes back.
        ram.set_word(0x1000 + X, 1f32.to_bits());
        p.hand(&ram, HAND);
        assert_eq!(place(&ram)[0], 2.0);
        // The stick moves it on, until the pointer is moved again.
        let mut cpu = Cpu::default();
        cpu.set_f(1, 0, 0.5);
        p.stick(&mut cpu, &ram);
        ram.set_word(0x1000 + X, 1f32.to_bits());
        p.hand(&ram, HAND);
        assert!(!p.follows());
        assert_eq!(place(&ram)[0], 1.0);
        p.moved([0.5, 0.25]);
        p.hand(&ram, HAND);
        assert_eq!(place(&ram)[0], 0.0);
        // So it is when a controller's button was pressed, but it has not gone yet.
        p.moved([0.25, 0.25]);
        p.rests();
        p.hand(&ram, HAND);
        assert_eq!(place(&ram)[0], -2.0);
        p.hand(&ram, HAND);
        assert!(p.follows());
        ram.set_word(0x1000 + X, 1f32.to_bits());
        p.hand(&ram, HAND);
        assert!(!p.follows());
    }

    #[test]
    fn as_far_as_the_picture_is_wide() {
        let (mut p, ram) = (Pointer::default(), Ram::default());
        ram.set_number(0x1000 + THERE, 1, 1);
        p.ratio = 2.0;
        p.moved([1.0, 0.0]);
        p.hand(&ram, HAND);
        assert_eq!(place(&ram), [6.0, 3.0]);
    }

    #[test]
    fn without_a_hand() {
        let (mut p, ram) = (Pointer::default(), Ram::default());
        p.moved([0.5, 0.5]);
        p.button(Button::Left, true);
        p.hand(&ram, HAND);
        assert!(!p.has_hand());
        // It could still be dragged.
        assert_eq!(p.buttons(5), 0);
        p.button(Button::Left, false);
        assert_eq!(p.buttons(6), button::A | button::START);
        p.buttons(6 + LEAST);
        assert_eq!(p.buttons(7 + LEAST), 0);
        // Held for long it is held.
        p.button(Button::Left, true);
        let then = 7 + LEAST + HOLD;
        assert_eq!(p.buttons(then), button::A | button::START);
        assert_eq!(p.buttons(then + 10 * LEAST), button::A | button::START);
        p.button(Button::Left, false);
        p.buttons(then + 11 * LEAST);
        assert_eq!(p.buttons(then + 12 * LEAST), 0);
    }

    #[test]
    fn dragged_it_is_the_stick() {
        let mut p = Pointer::default();
        p.moved([0.5, 0.5]);
        p.button(Button::Left, true);
        p.moved([0.5 + 0.45 * STEP, 0.5]);
        assert_eq!(p.way(0), None);
        // Slowly, too.
        p.buttons(0);
        assert_eq!(p.buttons(2 * HOLD), 0);
        // Two steps to the right, and one down.
        p.moved([0.5 + 1.05 * STEP, 0.5 + 0.55 * STEP]);
        p.button(Button::Left, false);
        let mut ways = Vec::new();
        for now in (0..2 * CLOCK).step_by(CLOCK as usize / 240) {
            assert_eq!(p.buttons(now), 0);
            let way = p.way(now);
            if ways.last() != Some(&way) {
                ways.push(way);
            }
        }
        let right = Some([1, 0]);
        assert_eq!(ways, [right, None, right, None, Some([0, -1]), None]);
    }

    #[test]
    fn forgotten_it_is_no_press() {
        let mut p = Pointer::default();
        p.moved([0.5, 0.5]);
        p.button(Button::Left, true);
        p.button(Button::Right, true);
        p.forget();
        p.button(Button::Left, false);
        assert_eq!((p.buttons(HOLD), p.way(HOLD)), (0, None));
        p.moved([0.5, 0.5]);
        p.button(Button::Left, true);
        p.moved([0.9, 0.5]);
        p.forget();
        assert_eq!((p.buttons(2 * HOLD), p.way(2 * HOLD)), (0, None));
    }

    /// A scene whose view can be turned, or not.
    fn scene(turnable: bool) -> (Pointer, Cpu, Ram) {
        let ram = Ram::default();
        ram.set_word(0x3000, 0x8000_3100);
        ram.set_word(0x310c, 0x8000_3200);
        ram.set_word(0x32e4, u32::from(!turnable));
        ram.set_word(0x1000 + MARGIN[0], 1.25f32.to_bits());
        ram.set_word(0x1000 + X, 3.9f32.to_bits());
        let mut cpu = Cpu::default();
        cpu.gpr[3] = HAND;
        let p = Pointer {
            scene: 0x8000_3000,
            ..Pointer::default()
        };
        (p, cpu, ram)
    }

    #[test]
    fn the_edge_turns_the_view() {
        let (mut p, mut cpu, ram) = scene(true);
        p.moved([1.0, 0.5]);
        p.stick(&mut cpu, &ram);
        // From just within the border to beyond it.
        let x = place(&ram)[0];
        assert!(x < 2.75 && x + cpu.f(1, 0) as f32 * 0.25 > 2.75, "{x}");
        assert!(cpu.f(1, 0) > 0.7 && cpu.f(2, 0) == 0.0);
        // In a wide picture the border is farther out.
        p.ratio = crate::wide::WIDE;
        cpu.set_f(1, 0, 0.0);
        p.stick(&mut cpu, &ram);
        let x = place(&ram)[0];
        assert!(x < 3.667 && x + cpu.f(1, 0) as f32 * 0.25 > 3.667, "{x}");
        p.ratio = USUAL;
        // Not against the stick itself, and not from outside.
        cpu.set_f(1, 0, -1.0);
        p.stick(&mut cpu, &ram);
        assert_eq!(cpu.f(1, 0), -1.0);
        cpu.set_f(1, 0, 0.0);
        p.left();
        p.stick(&mut cpu, &ram);
        assert_eq!(cpu.f(1, 0), 0.0);
    }

    #[test]
    fn where_the_view_is_fixed_the_hand_goes_to_the_edge() {
        let (mut p, mut cpu, ram) = scene(false);
        p.moved([1.0, 0.5]);
        p.stick(&mut cpu, &ram);
        assert_eq!((cpu.f(1, 0), place(&ram)[0]), (0.0, 3.9));
    }
}
