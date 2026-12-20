// SPDX-License-Identifier: MIT
//! Before the game: the player is asked for the image of their disc if there is none, and the game's code is translated if
//! that was not done. Then the game has the same window.

use crate::game::{self, Options, Wrong};
use crate::overlay::{self, Overlay};
use crate::words::{self, Word};
use rc_platform::{Button, Event, Frame, GamepadButton, Gpu, Key, Next, Stage, Window};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The ends of an image's name, for the system's dialog.
const ENDS: [&str; 3] = ["iso", "gcm", "gcz"];
/// So often it is drawn again: some systems lose what comes before the window has its size.
const AGAIN: Duration = Duration::from_millis(500);
/// What takes no longer is not shown.
const SHORT: Duration = Duration::from_millis(300);

/// The button for an image; the other one quits.
const CHOOSE: usize = 0;

/// What is shown.
pub enum Shown {
    /// What is wrong, as a sentence and a detail, and the button that is chosen.
    Ask(Option<(Word, String)>, usize),
    /// How much of the code is translated, of 1.
    Work(f32),
}

enum State {
    Ask {
        wrong: Option<(Word, String)>,
        button: usize,
        /// The dialog is to be opened.
        choose: bool,
        quit: bool,
    },
    Work {
        /// How many functions are done, of how many.
        done: Arc<[AtomicUsize; 2]>,
        since: Instant,
        thread: Option<JoinHandle<Result<PathBuf, Wrong>>>,
    },
    Over,
}

pub struct First<S> {
    /// The game.
    pub stage: S,
    /// Give it the image.
    begin: fn(&mut S, &Path),
    options: Options,
    state: State,
    size: (u32, u32),
    changed: bool,
    drawn: Instant,
    overlay: Option<Overlay>,
}

/// What to say to the player.
fn say(wrong: &Wrong) -> Option<(Word, String)> {
    let (word, detail) = match wrong {
        Wrong::Missing => return None,
        Wrong::Unreadable(e) => (words::DISC_UNREADABLE, e.clone()),
        Wrong::Packed(kind) => (words::DISC_PACKED, (*kind).to_owned()),
        Wrong::Other => (words::DISC_OTHER, String::new()),
        Wrong::Version(id) => (words::DISC_VERSION, id.clone()),
        Wrong::Changed => (words::DISC_CHANGED, String::new()),
        Wrong::Failed(e) => (words::NOT_TRANSLATED, e.clone()),
        Wrong::NoCode => (words::NO_CODE, String::new()),
    };
    Some((word, detail))
}

impl<S: Stage> First<S> {
    /// With the image the options name, or what is wrong with it.
    pub fn new(
        stage: S,
        begin: fn(&mut S, &Path),
        options: Options,
        disc: Result<(), Wrong>,
    ) -> Self {
        let mut first = First {
            stage,
            begin,
            state: State::Over,
            size: (1, 1),
            changed: true,
            drawn: Instant::now(),
            overlay: None,
            options,
        };
        match disc {
            Ok(()) => first.work(first.options.disc.clone()),
            Err(e) => first.ask(say(&e)),
        }
        first
    }

    fn ask(&mut self, wrong: Option<(Word, String)>) {
        self.changed = true;
        self.state = State::Ask {
            wrong,
            button: CHOOSE,
            choose: false,
            quit: false,
        };
    }

    /// Look at the image and translate the code, if that was not done.
    fn work(&mut self, disc: PathBuf) {
        let options = Options {
            disc,
            ..self.options.clone()
        };
        let done = Arc::new([AtomicUsize::new(0), AtomicUsize::new(1)]);
        let told = done.clone();
        let thread = std::thread::spawn(move || {
            game::prepare(&options, &|n, all| {
                // (After the translation the image may be copied: that begins anew.)
                if told[1].swap(all, Ordering::Relaxed) == all {
                    told[0].fetch_max(n, Ordering::Relaxed);
                } else {
                    told[0].store(n, Ordering::Relaxed);
                }
            })
        });
        self.changed = true;
        self.state = State::Work {
            done,
            since: Instant::now(),
            thread: Some(thread),
        };
    }

    /// Where the pointer is, in the menu's units: which button that is.
    fn button(&self, x: f32, y: f32) -> Option<usize> {
        let [x, y] = overlay::place(self.size, x, y);
        overlay::FIRST
            .iter()
            .position(|&[l, t, w, h]| (l..l + w).contains(&x) && (t..t + h).contains(&y))
    }
}

impl<S: Stage> Stage for First<S> {
    fn enter(&mut self, _: &mut Window, gpu: &Gpu) {
        self.overlay = Some(Overlay::new(gpu));
    }

    fn event(&mut self, event: &Event) {
        if matches!(self.state, State::Over) {
            return self.stage.event(event);
        }
        match event {
            Event::Resized { width, height } => {
                (self.size, self.changed) = ((*width, *height), true)
            }
            Event::File(file) if matches!(self.state, State::Ask { .. }) => {
                return self.work(file.clone());
            }
            _ => {}
        }
        // What is about the window the game must know later.
        if matches!(
            event,
            Event::Resized { .. } | Event::Focus(_) | Event::Fullscreen
        ) {
            self.stage.event(event);
        }
        let over = match event {
            Event::PointerMoved { x, y } | Event::PointerButton { x, y, .. } => self.button(*x, *y),
            _ => None,
        };
        let State::Ask {
            wrong,
            button,
            choose,
            quit,
        } = &mut self.state
        else {
            return;
        };
        self.changed = true;
        let pressed = match event {
            Event::PointerMoved { .. } => {
                *button = over.unwrap_or(*button);
                false
            }
            Event::PointerButton {
                button: Button::Left,
                down: false,
                ..
            } => {
                *button = over.unwrap_or(*button);
                over.is_some()
            }
            Event::Key {
                key, down: true, ..
            } => match *key {
                Key::LEFT | Key::RIGHT | Key::TAB => {
                    *button = 1 - *button;
                    false
                }
                Key::ESCAPE => {
                    *quit = true;
                    false
                }
                key => key == Key::ENTER || key == Key::SPACE,
            },
            Event::GamepadButton {
                button: pressed,
                down: true,
                ..
            } => match pressed {
                GamepadButton::Left | GamepadButton::Right => {
                    *button = 1 - *button;
                    false
                }
                pressed => *pressed == GamepadButton::South,
            },
            Event::NoDialog(e) => {
                *wrong = Some((words::NO_DIALOG, e.clone()));
                false
            }
            _ => false,
        };
        match *button {
            CHOOSE => *choose |= pressed,
            _ => *quit |= pressed,
        }
    }

    fn ready(&mut self) -> bool {
        match &self.state {
            State::Ask { .. } => std::mem::take(&mut self.changed) || self.drawn.elapsed() > AGAIN,
            State::Work { .. } => {
                // (Nobody sees more pictures than that of a bar.)
                std::thread::sleep(Duration::from_millis(15));
                true
            }
            State::Over => self.stage.ready(),
        }
    }

    fn waits(&self) -> bool {
        self.stage.waits()
    }

    fn frame(&mut self, window: &mut Window, frame: &mut Frame<'_>) -> Next {
        let ended = match &mut self.state {
            State::Work { thread, .. } => thread.take_if(|t| t.is_finished()).map(|t| {
                t.join()
                    .unwrap_or_else(|_| Err(Wrong::Failed(String::new())))
            }),
            _ => None,
        };
        match ended {
            Some(Ok(disc)) => {
                self.state = State::Over;
                self.overlay = None;
                (self.begin)(&mut self.stage, &disc);
                self.stage.enter(window, frame.gpu);
            }
            Some(Err(e)) => {
                eprintln!("[disc] {e}");
                self.ask(say(&e));
            }
            None => {}
        }
        let language = usize::from(self.options.language);
        let shown = match &mut self.state {
            State::Over => return self.stage.frame(window, frame),
            State::Ask { quit: true, .. } => return Next::Quit,
            State::Ask {
                wrong,
                button,
                choose,
                ..
            } => {
                if std::mem::take(choose) {
                    window.choose_file(words::DISC_IMAGE[language], &ENDS);
                }
                Some(Shown::Ask(wrong.clone(), *button))
            }
            State::Work { done, since, .. } => {
                let [done, all] = [0, 1].map(|i| done[i].load(Ordering::Relaxed) as f32);
                (since.elapsed() > SHORT).then_some(Shown::Work(done / all.max(1.0)))
            }
        };
        self.drawn = Instant::now();
        let overlay = self.overlay.as_mut().expect("made in `enter`");
        overlay.draw_first(frame, language, shown.as_ref());
        Next::Stay
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A game that counts what it hears.
    #[derive(Default)]
    struct Game(usize);

    impl Stage for Game {
        fn event(&mut self, _: &Event) {
            self.0 += 1;
        }

        fn frame(&mut self, _: &mut Window, _: &mut Frame<'_>) -> Next {
            Next::Quit
        }
    }

    fn first() -> First<Game> {
        let options = Options {
            disc: PathBuf::new(),
            generated: PathBuf::new(),
            language: 0,
            interpret: true,
            log: false,
            original: false,
            wide: false,
            speed: false,
            user: None,
            clock: 0,
        };
        First::new(Game::default(), |_, _| (), options, Err(Wrong::Missing))
    }

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            down: true,
            repeat: false,
            modifiers: Default::default(),
        }
    }

    fn asks(first: &First<Game>) -> (bool, bool, bool) {
        match &first.state {
            State::Ask {
                wrong,
                choose,
                quit,
                ..
            } => (wrong.is_some(), *choose, *quit),
            _ => panic!("it does not ask"),
        }
    }

    #[test]
    fn an_image_is_asked_for() {
        let mut f = first();
        f.event(&key(Key::ENTER));
        assert_eq!(asks(&f), (false, true, false));
        let mut f = first();
        f.event(&key(Key::RIGHT));
        f.event(&key(Key::ENTER));
        assert_eq!(asks(&f), (false, false, true));
        // With the mouse, and the game hears of the window only.
        let mut f = first();
        let [x, y, ..] = overlay::FIRST[CHOOSE].map(|v| v + 1.0);
        f.event(&Event::Resized {
            width: 720,
            height: 600,
        });
        let button = |x| Event::PointerButton {
            x,
            y,
            button: Button::Left,
            down: false,
        };
        f.event(&button(1.0));
        assert_eq!(asks(&f), (false, false, false));
        f.event(&button(x));
        assert_eq!(asks(&f), (false, true, false));
        assert_eq!(f.stage.0, 1);
    }

    #[test]
    fn what_is_no_disc_is_looked_at() {
        let mut f = first();
        f.event(&Event::File("no such file".into()));
        let State::Work { thread, .. } = &mut f.state else {
            panic!("it does not look");
        };
        let ended = thread.take().unwrap().join().unwrap();
        assert!(matches!(ended, Err(Wrong::Unreadable(_))));
    }
}
