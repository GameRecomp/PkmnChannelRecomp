// SPDX-License-Identifier: MIT
//! The options menu: what is in it, where that is, and what the player does with it. How it looks is `overlay.rs`' affair.
//!
//! Everything can be reached with the keyboard, a gamepad, the mouse and a finger: rows one below the other, some with
//! more than one column.

use crate::pad::{button_name, ACTIONS};
use crate::settings::{Aspect, Background, Rate, Settings, DEAD_ZONES, SYSTEM};
use crate::{game::LANGUAGES, words, words::Word};
use rc_platform::{Button, Event, GamepadAxis, GamepadButton, Key};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Picture,
    Sound,
    Controls,
    Game,
}

pub const PAGES: [(Page, Word); 4] = [
    (Page::Picture, words::PICTURE),
    (Page::Sound, words::SOUND),
    (Page::Controls, words::CONTROLS),
    (Page::Game, words::GAME),
];

/// A line of the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Pages,
    Fullscreen,
    Shape,
    Resolution,
    Smooth,
    Anisotropic,
    Antialiasing,
    Rate,
    Speed,
    Fps,
    Volume,
    Surround,
    Background,
    Mouse,
    DeadZone,
    Rumble,
    Language,
    /// One of `ACTIONS`: its key, its button.
    Action(usize),
    /// Go on; as it was at first; quit.
    End,
}

impl Row {
    fn columns(self) -> usize {
        match self {
            Row::Pages => PAGES.len(),
            Row::Action(_) => 2,
            Row::End => 3,
            _ => 1,
        }
    }

    /// Set by a bar that can be pulled: how far it is now, of 1.
    pub fn bar(self, s: &Settings) -> Option<f32> {
        let (from, to) = (*DEAD_ZONES.start() as f32, *DEAD_ZONES.end() as f32);
        match self {
            Row::Volume => Some(s.volume as f32 / 100.0),
            Row::DeadZone => Some((s.dead_zone as f32 - from) / (to - from)),
            _ => None,
        }
    }
}

/// What the menu wants of the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Done {
    Closed,
    Quit,
}

/// What the player does, whatever with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Up,
    Down,
    Left,
    Right,
    Press,
    Back,
    Page(bool),
}

/// Left, top, width, height in the menu's units.
pub type Rect = [f32; 4];

/// The menu's own size in its units; the window has room for more on one of its sides.
pub const SIZE: [f32; 2] = [720.0, 600.0];

fn inside([l, t, w, h]: Rect, [x, y]: [f32; 2]) -> bool {
    (l..l + w).contains(&x) && (t..t + h).contains(&y)
}

pub struct Menu {
    pub page: Page,
    pub row: usize,
    pub column: usize,
    /// For the key, or the button, of the row.
    pub waiting: bool,
    /// The player wants to quit, and is asked whether that is meant.
    pub sure: bool,
    /// The finest resolution this GPU can do.
    finest: u32,
    /// The bar that is pulled.
    pulled: bool,
    /// The stick was pushed already, to the side and up or down.
    pushed: [bool; 2],
}

impl Menu {
    pub fn new(finest: u32) -> Menu {
        Menu {
            page: Page::Picture,
            row: 1,
            column: 0,
            waiting: false,
            sure: false,
            finest,
            pulled: false,
            pushed: [false; 2],
        }
    }

    pub fn rows(&self) -> Vec<Row> {
        let mut rows = vec![Row::Pages];
        match self.page {
            Page::Picture => rows.extend([
                Row::Fullscreen,
                Row::Shape,
                Row::Resolution,
                Row::Smooth,
                Row::Anisotropic,
                Row::Antialiasing,
                Row::Rate,
                Row::Speed,
                Row::Fps,
            ]),
            Page::Sound => rows.extend([Row::Volume, Row::Surround, Row::Background]),
            Page::Controls => rows.extend((0..ACTIONS.len()).map(Row::Action)),
            Page::Game => rows.extend([Row::Mouse, Row::DeadZone, Row::Rumble, Row::Language]),
        }
        rows.push(Row::End);
        rows
    }

    /// How far down the menu goes.
    pub fn high(&self) -> f32 {
        let [_, top, _, high] = self.line(self.rows().len() - 1);
        top + high + 14.0
    }

    /// Where a row is.
    fn line(&self, row: usize) -> Rect {
        let last = self.rows().len() - 1;
        let (top, high) = if row == 0 {
            (14.0, 40.0)
        } else if row == last {
            // (Not farther down than it must be: the game's picture shows what was changed.)
            let top = if self.page == Page::Controls {
                546.0
            } else {
                106.0 + 44.0 * (row - 1) as f32
            };
            (top, 40.0)
        } else if self.page == Page::Controls {
            // (Below the columns' names.)
            (86.0 + 22.0 * (row - 1) as f32, 22.0)
        } else {
            (80.0 + 44.0 * (row - 1) as f32, 40.0)
        };
        [20.0, top, SIZE[0] - 40.0, high]
    }

    /// Where one of a row's columns is: what can be chosen in it, without its name.
    pub fn place(&self, row: usize, column: usize) -> Rect {
        let [left, top, width, high] = self.line(row);
        let rows = self.rows();
        let columns = rows[row].columns();
        let (left, width) = match rows[row] {
            Row::Pages | Row::End => (left, width),
            _ => (left + width * 0.46, width * 0.54),
        };
        let each = width / columns as f32;
        [
            left + each * column as f32 + 2.0,
            top + 1.0,
            each - 4.0,
            high - 2.0,
        ]
    }

    /// What is at a place.
    fn at(&self, at: [f32; 2]) -> Option<(usize, usize)> {
        let rows = self.rows();
        let all = (0..rows.len()).flat_map(|r| (0..rows[r].columns()).map(move |c| (r, c)));
        let mut all = all.filter(|&(r, c)| inside(self.place(r, c), at));
        // (A row with one thing to choose is that as a whole.)
        let line = |r: &usize| rows[*r].columns() == 1 && inside(self.line(*r), at);
        all.next()
            .or_else(|| (0..rows.len()).find(line).map(|r| (r, 0)))
    }

    /// Something happened; `at` makes a place in the window one in the menu's units.
    pub fn event(
        &mut self,
        e: &Event,
        at: impl Fn(f32, f32) -> [f32; 2],
        s: &mut Settings,
    ) -> Option<Done> {
        use GamepadButton as G;
        if self.waiting {
            self.choose(e, s);
            return None;
        }
        let step = match *e {
            Event::Key {
                key,
                down: true,
                repeat,
                modifiers,
            } => match key {
                Key::UP => Step::Up,
                Key::DOWN => Step::Down,
                Key::LEFT => Step::Left,
                Key::RIGHT => Step::Right,
                _ if repeat => return None,
                Key::ENTER | Key::SPACE => Step::Press,
                Key::ESCAPE => Step::Back,
                Key::TAB => Step::Page(!modifiers.shift),
                _ => return None,
            },
            Event::GamepadButton {
                button, down: true, ..
            } => match button {
                G::Up => Step::Up,
                G::Down => Step::Down,
                G::Left => Step::Left,
                G::Right => Step::Right,
                G::South => Step::Press,
                G::East => Step::Back,
                G::Back | G::Start => return Some(Done::Closed),
                G::LeftShoulder => Step::Page(false),
                G::RightShoulder => Step::Page(true),
                _ => return None,
            },
            Event::GamepadAxis { axis, value, .. } => {
                let far = value.abs() > 0.6;
                let (way, steps) = match axis {
                    GamepadAxis::LeftX => (0, [Step::Left, Step::Right]),
                    GamepadAxis::LeftY => (1, [Step::Up, Step::Down]),
                    _ => return None,
                };
                if far == self.pushed[way] || !far && value.abs() > 0.4 {
                    return None;
                }
                self.pushed[way] = far;
                if !far {
                    return None;
                }
                steps[usize::from(value > 0.0)]
            }
            Event::PointerMoved { x, y } => {
                let place = at(x, y);
                if self.pulled {
                    self.pull(place, s);
                } else if let Some((row, column)) = self.at(place) {
                    self.go(row, column);
                }
                return None;
            }
            Event::PointerButton {
                x,
                y,
                button: Button::Left,
                down,
            } => {
                self.pulled = false;
                return if down { self.click(at(x, y), s) } else { None };
            }
            Event::PointerButton {
                button: Button::Right,
                down: true,
                ..
            } => Step::Back,
            _ => return None,
        };
        self.step(step, s)
    }

    fn go(&mut self, row: usize, column: usize) {
        if (row, column) != (self.row, self.column) {
            (self.row, self.column, self.sure) = (row, column, false);
        }
    }

    fn turn(&mut self, page: usize) {
        self.page = PAGES[page].0;
        self.go(0, page);
    }

    fn page(&self) -> usize {
        let is = |p: &(Page, Word)| p.0 == self.page;
        PAGES.iter().position(is).expect("all are there")
    }

    fn click(&mut self, at: [f32; 2], s: &mut Settings) -> Option<Done> {
        let (row, column) = self.at(at)?;
        self.go(row, column);
        let what = self.rows()[row];
        if what.bar(s).is_some() {
            self.pulled = true;
            self.pull(at, s);
            return None;
        }
        let [left, _, width, _] = self.place(row, column);
        let choice = !matches!(what, Row::Pages | Row::Action(_) | Row::End);
        // (The arrow at the left goes back, all the rest on.)
        let back = choice && (left..left + width / 4.0).contains(&at[0]);
        self.step(if back { Step::Left } else { Step::Press }, s)
    }

    fn pull(&mut self, at: [f32; 2], s: &mut Settings) {
        let [left, _, width, _] = bar(self.place(self.row, 0));
        let part = ((at[0] - left) / width).clamp(0.0, 1.0);
        match self.rows()[self.row] {
            Row::Volume => s.volume = (part * 20.0).round() as u32 * 5,
            Row::DeadZone => {
                let (from, to) = (*DEAD_ZONES.start(), *DEAD_ZONES.end());
                s.dead_zone = from + (part * (to - from) as f32 / 4.0).round() as u32 * 4;
            }
            _ => {}
        }
    }

    fn step(&mut self, step: Step, s: &mut Settings) -> Option<Done> {
        let rows = self.rows();
        let columns = rows[self.row].columns();
        match step {
            Step::Back if self.sure => self.sure = false,
            Step::Back => return Some(Done::Closed),
            Step::Page(on) => {
                let by = if on { 1 } else { PAGES.len() - 1 };
                self.turn((self.page() + by) % PAGES.len());
            }
            Step::Up | Step::Down => {
                let by = if step == Step::Down {
                    1
                } else {
                    rows.len() - 1
                };
                let row = (self.row + by) % rows.len();
                let column = match rows[row] {
                    Row::Pages => self.page(),
                    r => self.column.min(r.columns() - 1),
                };
                // (From the pages to the first column, not to the one below.)
                let column = if self.row == 0 { 0 } else { column };
                self.go(row, column);
            }
            Step::Left | Step::Right if columns > 1 => {
                let by = if step == Step::Right { 1 } else { columns - 1 };
                let column = (self.column + by) % columns;
                if rows[self.row] == Row::Pages {
                    self.turn(column);
                } else {
                    self.go(self.row, column);
                }
            }
            Step::Left => self.set(rows[self.row], false, s),
            Step::Right => self.set(rows[self.row], true, s),
            Step::Press => match (rows[self.row], self.column) {
                (Row::Pages, c) => self.turn(c),
                (Row::Action(_), _) => self.waiting = true,
                (Row::End, 0) => return Some(Done::Closed),
                (Row::End, 1) => self.reset(s),
                (Row::End, _) if self.sure => return Some(Done::Quit),
                (Row::End, _) => self.sure = true,
                (row, _) => self.set(row, true, s),
            },
        }
        None
    }

    /// The next one of what can be chosen, or the one before.
    fn set(&self, row: Row, on: bool, s: &mut Settings) {
        // One of so many, around at the ends; or a number that ends there.
        let around = |now: usize, count: usize| (now + if on { 1 } else { count - 1 }) % count;
        let number = |now: u32, by: u32| if on { now + by } else { now.saturating_sub(by) };
        match row {
            Row::Fullscreen => s.fullscreen = !s.fullscreen,
            Row::Shape => {
                let all = [Aspect::Auto, Aspect::Usual, Aspect::Wide];
                let now = all.iter().position(|a| *a == s.aspect);
                s.aspect = all[around(now.unwrap_or(0), all.len())];
            }
            Row::Resolution => {
                let now = s.resolution.min(self.finest);
                s.resolution = around(now as usize, self.finest as usize + 1) as u32;
            }
            Row::Smooth => s.smooth_textures = !s.smooth_textures,
            Row::Anisotropic => s.anisotropic_filtering = !s.anisotropic_filtering,
            Row::Antialiasing => s.antialiasing = !s.antialiasing,
            Row::Rate => {
                let now = Rate::ALL.iter().position(|r| *r == s.fps);
                s.fps = Rate::ALL[around(now.unwrap_or(0), Rate::ALL.len())];
            }
            Row::Speed => s.show_speed = !s.show_speed,
            Row::Fps => s.show_fps = !s.show_fps,
            Row::Volume => s.volume = number(s.volume, 5).min(100),
            Row::Surround => s.surround = !s.surround,
            Row::Background => {
                let all = [Background::Runs, Background::Silent, Background::Paused];
                let now = all.iter().position(|b| *b == s.background);
                s.background = all[around(now.unwrap_or(0), all.len())];
            }
            Row::Mouse => s.mouse = !s.mouse,
            Row::DeadZone => {
                s.dead_zone = number(s.dead_zone, 4).clamp(*DEAD_ZONES.start(), *DEAD_ZONES.end());
            }
            Row::Rumble => s.rumble = !s.rumble,
            Row::Language => {
                let all = [&[SYSTEM][..], &LANGUAGES].concat();
                let now = all.iter().position(|l| *l == s.language);
                s.language = all[around(now.unwrap_or(0), all.len())].into();
            }
            Row::Pages | Row::Action(_) | Row::End => {}
        }
    }

    /// What is on this page is as at first.
    fn reset(&self, s: &mut Settings) {
        let new = Settings::default();
        match self.page {
            Page::Picture => {
                (s.fullscreen, s.aspect) = (new.fullscreen, new.aspect);
                (s.resolution, s.smooth_textures) = (new.resolution, new.smooth_textures);
                (s.fps, s.show_speed, s.show_fps) = (new.fps, new.show_speed, new.show_fps);
                (s.anisotropic_filtering, s.antialiasing) =
                    (new.anisotropic_filtering, new.antialiasing);
            }
            Page::Sound => {
                (s.volume, s.surround, s.background) = (new.volume, new.surround, new.background);
            }
            Page::Controls => (s.keyboard, s.gamepad) = (new.keyboard, new.gamepad),
            Page::Game => {
                (s.mouse, s.dead_zone) = (new.mouse, new.dead_zone);
                (s.rumble, s.language) = (new.rumble, new.language);
            }
        }
    }

    /// A key or a button for the row's action. Who had it gets the one that was here.
    fn choose(&mut self, e: &Event, s: &mut Settings) {
        let Row::Action(action) = self.rows()[self.row] else {
            self.waiting = false;
            return;
        };
        let (names, name) = match *e {
            Event::Key {
                key: Key::ESCAPE,
                down: true,
                ..
            }
            | Event::GamepadButton {
                button: GamepadButton::Back,
                down: true,
                ..
            }
            | Event::PointerButton { down: true, .. }
            | Event::Focus(false) => {
                self.waiting = false;
                return;
            }
            Event::Key {
                key,
                down: true,
                repeat: false,
                ..
            } if self.column == 0 && key != Key::F10 => (&mut s.keyboard, key.name()),
            Event::GamepadButton {
                button, down: true, ..
            } if self.column == 1 => (&mut s.gamepad, button_name(button).to_owned()),
            _ => return,
        };
        // (SDL has names for all keys that can be on a keyboard, but not for all numbers.)
        if name.is_empty() {
            return;
        }
        self.waiting = false;
        let here = ACTIONS[action].name;
        let before = names.insert(here.to_owned(), name.clone());
        let other = names.iter_mut().find(|(a, n)| *a != here && **n == name);
        if let Some((_, other)) = other {
            *other = before.unwrap_or_default();
        }
    }
}

/// Where the bar is in its place: the number is beside it.
pub fn bar([left, top, width, high]: Rect) -> Rect {
    [left + 12.0, top + high / 2.0 - 4.0, width - 90.0, 8.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            down: true,
            repeat: false,
            modifiers: Default::default(),
        }
    }

    struct Bench(Menu, Settings);

    impl Bench {
        fn new() -> Bench {
            Bench(Menu::new(4), Settings::default())
        }

        fn event(&mut self, e: &Event) -> Option<Done> {
            self.0.event(e, |x, y| [x, y], &mut self.1)
        }

        fn keys(&mut self, keys: &[Key]) -> Option<Done> {
            keys.iter().map(|k| self.event(&key(*k))).last().flatten()
        }

        fn click(&mut self, row: Row, column: usize, part: f32) -> Option<Done> {
            let i = self.0.rows().iter().position(|r| *r == row).unwrap();
            let [x, y, w, h] = self.0.place(i, column);
            let (x, y) = (x + w * part, y + h / 2.0);
            self.event(&Event::PointerMoved { x, y });
            let button = |down| Event::PointerButton {
                x,
                y,
                button: Button::Left,
                down,
            };
            let done = self.event(&button(true));
            self.event(&button(false));
            done
        }
    }

    #[test]
    fn with_the_keyboard() {
        let mut b = Bench::new();
        b.keys(&[Key::ENTER, Key::DOWN, Key::RIGHT, Key::DOWN, Key::LEFT]);
        // (The resolution goes from automatic around to the finest.)
        assert!(b.1.fullscreen && b.1.aspect == Aspect::Usual);
        assert_eq!(b.1.resolution, 4);
        // The next page: the first row is the pages'.
        b.keys(&[Key::TAB, Key::DOWN, Key::LEFT, Key::LEFT]);
        assert_eq!((b.0.page, b.1.volume), (Page::Sound, 90));
        assert_eq!(b.keys(&[Key::ESCAPE]), Some(Done::Closed));
    }

    #[test]
    fn with_the_mouse() {
        let mut b = Bench::new();
        b.click(Row::Shape, 0, 0.9);
        b.click(Row::Shape, 0, 0.9);
        assert_eq!(b.1.aspect, Aspect::Wide);
        b.click(Row::Resolution, 0, 0.9);
        b.click(Row::Resolution, 0, 0.9);
        b.click(Row::Resolution, 0, 0.1);
        assert_eq!(b.1.resolution, 1);
        b.click(Row::Pages, 1, 0.5);
        b.click(Row::Volume, 0, 0.0);
        assert_eq!(b.1.volume, 0);
        b.click(Row::End, 1, 0.5);
        assert_eq!(b.1.volume, 100);
        assert_eq!(b.click(Row::End, 0, 0.5), Some(Done::Closed));
    }

    #[test]
    fn quitting_is_asked_for_twice() {
        let mut b = Bench::new();
        assert_eq!(b.click(Row::End, 2, 0.5), None);
        // Elsewhere, and it is not meant any more.
        b.click(Row::Shape, 0, 0.5);
        assert_eq!(b.click(Row::End, 2, 0.5), None);
        assert_eq!(b.click(Row::End, 2, 0.5), Some(Done::Quit));
    }

    #[test]
    fn keys_are_chosen_and_given_back() {
        let mut b = Bench::new();
        b.click(Row::Pages, 2, 0.5);
        b.click(Row::Action(0), 0, 0.5);
        assert!(b.0.waiting);
        // (Z was B's: that gets X.)
        b.keys(&[Key::Z]);
        assert!(!b.0.waiting);
        assert_eq!((&*b.1.keyboard["a"], &*b.1.keyboard["b"]), ("Z", "X"));
        b.click(Row::Action(0), 0, 0.5);
        b.keys(&[Key::ESCAPE]);
        assert_eq!((b.0.waiting, &*b.1.keyboard["a"]), (false, "Z"));
        b.click(Row::Action(1), 1, 0.5);
        let button = GamepadButton::LeftStick;
        b.event(&Event::GamepadButton {
            pad: 0,
            button,
            down: true,
        });
        assert_eq!(b.1.gamepad["b"], "left_stick");
    }

    #[test]
    fn nothing_lies_over_another() {
        for (i, _) in PAGES.iter().enumerate() {
            let mut b = Bench::new();
            b.0.turn(i);
            let rows = b.0.rows();
            for r in 0..rows.len() {
                let [l, t, w, h] = b.0.line(r);
                assert!(l >= 0.0 && l + w <= SIZE[0] && t + h <= SIZE[1], "{r}");
                if r > 0 {
                    let above = b.0.line(r - 1);
                    assert!(above[1] + above[3] <= t, "{i} {r}");
                }
            }
        }
    }

    #[test]
    fn a_stick_goes_one_row_for_one_push() {
        let mut b = Bench::new();
        let push = |value| Event::GamepadAxis {
            pad: 0,
            axis: GamepadAxis::LeftY,
            value,
        };
        for v in [0.5, 0.7, 1.0, 0.5, 0.9, 0.1] {
            b.event(&push(v));
        }
        assert_eq!(b.0.row, 2);
        b.event(&push(-1.0));
        assert_eq!(b.0.row, 1);
    }
}
