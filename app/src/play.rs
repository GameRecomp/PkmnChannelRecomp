// SPDX-License-Identifier: MIT
//! The game in a window. It runs on a thread of its own at the console's speed; the window shows its last
//! picture and tells it what the player does.

use crate::cursor;
use crate::game::{self, Options};
use crate::headless::{pad, point, Press};
use crate::pad::Input;
use crate::present::{part, Present};
use crate::sound;
use crate::wide;
use rc_gfx::{Hand, Renderer, Screens, Shape};
use rc_hw::Pad;
use rc_platform::{Audio, Button, Event, Frame, Gpu, Key, Next, Stage, Window, WindowOptions};
use rc_runtime::CLOCK;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// What the two threads share.
#[derive(Default)]
struct Shared {
    pad: Pad,
    /// What the mouse did since the game's thread looked last, in its order.
    pointer: Vec<Pointed>,
    /// It is a finger: the system shows no pointer for it.
    finger: bool,
    hand: Where,
    /// The system does not take the hand's look for its pointer.
    refused: bool,
    /// The player wants a wide picture.
    wide: bool,
    quit: bool,
    /// The game has ended, and why.
    ended: Option<String>,
}

/// The hand in the game.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Where {
    #[default]
    Nowhere,
    /// Where the mouse is.
    AtTheMouse,
    Elsewhere,
}

/// The mouse, or a finger.
#[derive(Debug, Clone, Copy)]
enum Pointed {
    /// In parts of the picture.
    Moved([f32; 2]),
    Button(Button, bool),
    Left,
}

fn lock(s: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    // (What is shared is whole at any time, whatever thread has panicked.)
    s.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn run(
    options: &Options,
    fullscreen: bool,
    scale: Option<u32>,
    script: Vec<Press>,
) -> Result<(), String> {
    let shared = Arc::new(Mutex::new(Shared {
        wide: options.wide,
        ..Shared::default()
    }));
    let window = WindowOptions {
        title: "Pkmn Channel".into(),
        width: if options.wide { 1280 } else { 960 },
        height: 720,
        fullscreen,
    };
    let mut stage = Player {
        options: options.clone(),
        scale,
        script,
        shared: shared.clone(),
        screens: Screens::default(),
        input: Input::default(),
        size: (1, 1),
        fingers: 0,
        hand: Hand::default(),
        pointer: Look::Usual,
        usual: None,
        present: None,
        audio: None,
        game: None,
    };
    let shown = rc_platform::run(&window, &mut stage);
    lock(&shared).quit = true;
    let whole = stage.game.is_none_or(|g| g.join().is_ok());
    let ended = lock(&shared).ended.take();
    shown?;
    match ended {
        _ if !whole => Err("the game's thread has ended".into()),
        Some(e) if !e.is_empty() => Err(e),
        _ => Ok(()),
    }
}

/// The game's thread.
fn game(
    options: &Options,
    shared: &Mutex<Shared>,
    renderer: Renderer,
    script: &[Press],
    hand: Hand,
    screens: &Screens,
) -> Result<(), String> {
    let (mut machine, mut patches) = game::start(options).map_err(|e| e.to_string())?;
    hand.files(std::mem::take(&mut patches.hand_files));
    if let Some(p) = &patches.pointer {
        p.borrow_mut().drawn = hand;
    }
    machine.devices().gx.drawer = Some(Box::new(renderer));
    // A quarter of a field: so often the player is asked.
    const PART: u64 = CLOCK / 240;
    let mut began = Instant::now();
    let mut keep_at = CLOCK;
    let mut speed = options.speed.then(Speed::default);
    loop {
        {
            let mut s = lock(shared);
            if s.quit {
                break;
            }
            screens.widen(patches.widen(s.wide, machine.now()));
            let mut held = s.pad;
            let scripted = pad(script, machine.now());
            held.buttons |= scripted.buttons;
            if scripted.stick != Pad::default().stick {
                held.stick = scripted.stick;
            }
            let pointed = std::mem::take(&mut s.pointer);
            if let Some(p) = &patches.pointer {
                let (p, now) = (&mut *p.borrow_mut(), machine.now());
                for what in pointed {
                    match what {
                        Pointed::Moved(at) => p.moved(at),
                        Pointed::Button(b, down) => p.button(b, down),
                        Pointed::Left => p.left(),
                    }
                }
                point(script, now, now + PART, p);
                s.hand = match (p.has_hand(), p.follows() && !s.finger) {
                    (false, _) => Where::Nowhere,
                    (_, true) => Where::AtTheMouse,
                    (_, false) => Where::Elsewhere,
                };
                // The system's pointer is where the mouse is at once, the game's pictures come later.
                p.drawn.hide(s.hand == Where::AtTheMouse && !s.refused);
            }
            held = patches.pad(machine.now(), held);
            drop(s);
            machine.devices().set_pads([Some(held), None, None, None]);
        }
        let worked = Instant::now();
        machine.run(PART).map_err(|e| e.to_string())?;
        let (samples, rate) = machine.devices().take_sound();
        sound::put(&samples, rate);
        // (Once a second, for a save is many pages.)
        if machine.now() >= keep_at {
            keep_at = machine.now() + CLOCK;
            game::keep(&mut machine, options.user.as_deref())?;
        }
        if let Some(s) = &mut speed {
            s.tell(
                machine.now(),
                machine.devices().gx.counts.shown,
                worked.elapsed(),
            );
        }
        // Not faster than the console; what is lost is not made up for.
        let due = Duration::from_secs_f64(machine.now() as f64 / CLOCK as f64);
        let passed = began.elapsed();
        if passed < due {
            std::thread::sleep(due - passed);
        } else if passed > due + Duration::from_millis(100) {
            began += passed - due;
        }
    }
    game::keep(&mut machine, options.user.as_deref())
}

/// How fast it goes, once in two seconds.
struct Speed {
    since: Instant,
    from: (u64, u32),
    worked: Duration,
}

impl Default for Speed {
    fn default() -> Self {
        Speed {
            since: Instant::now(),
            from: (0, 0),
            worked: Duration::ZERO,
        }
    }
}

impl Speed {
    fn tell(&mut self, now: u64, pictures: u32, worked: Duration) {
        self.worked += worked;
        let passed = self.since.elapsed().as_secs_f64();
        if passed < 2.0 {
            return;
        }
        let game = (now - self.from.0) as f64 / CLOCK as f64;
        eprintln!(
            "[speed] {:.0} % of the console's, {:.0} pictures a second, {:.0} % of the time is work",
            game / passed * 100.0,
            f64::from(pictures - self.from.1) / passed,
            self.worked.as_secs_f64() / passed * 100.0
        );
        *self = Speed {
            from: (now, pictures),
            ..Speed::default()
        };
    }
}

/// The system's pointer.
#[derive(Clone)]
enum Look {
    Usual,
    Hidden,
    /// As the hand, for this size of the picture.
    Hand(Arc<Shape>, [u32; 2]),
}

impl PartialEq for Look {
    fn eq(&self, other: &Look) -> bool {
        match (self, other) {
            (Look::Usual, Look::Usual) | (Look::Hidden, Look::Hidden) => true,
            (Look::Hand(a, x), Look::Hand(b, y)) => a.like(b) && x == y,
            _ => false,
        }
    }
}

struct Player {
    options: Options,
    /// Pixels drawn for one of the console's, each way; none: what fits the GPU.
    scale: Option<u32>,
    /// For trials: what is pressed beside what the player presses.
    script: Vec<Press>,
    game: Option<std::thread::JoinHandle<()>>,
    shared: Arc<Mutex<Shared>>,
    screens: Screens,
    input: Input,
    hand: Hand,
    /// What the system's pointer looks like, and what the hand looked like first.
    pointer: Look,
    usual: Option<Arc<Shape>>,
    /// The window's size in pixels, and the fingers on it.
    size: (u32, u32),
    fingers: u32,
    present: Option<Present>,
    /// The sound plays for as long as this is there.
    audio: Option<Audio>,
}

impl Stage for Player {
    fn enter(&mut self, window: &mut Window, gpu: &Gpu) {
        // (Without a sound device the game runs all the same.)
        self.audio = window
            .play(sound::RATE, sound::take)
            .map_err(|e| eprintln!("[sound] {e}"))
            .ok();
        self.present = Some(Present::new(gpu));
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        let quiet = gpu.quiet.clone();
        let scale = self.scale.unwrap_or(if gpu.slow { 1 } else { 2 });
        let renderer = Renderer::new(
            device,
            queue,
            scale,
            !self.options.original,
            self.screens.clone(),
            self.hand.clone(),
            Box::new(move |work| quiet.work(work)),
        );
        let (options, shared) = (self.options.clone(), self.shared.clone());
        let script = std::mem::take(&mut self.script);
        let (hand, screens) = (self.hand.clone(), self.screens.clone());
        self.game = Some(std::thread::spawn(move || {
            let ended = game(&options, &shared, renderer, &script, hand, &screens).err();
            lock(&shared).ended = Some(ended.unwrap_or_default());
        }));
    }

    fn event(&mut self, event: &Event) {
        self.input.event(event);
        // Where the picture is in the window: in its middle, with bars beside or above it.
        let place = |x: f32, y: f32| {
            let [w, h] = part(self.size, self.ratio());
            let (x, y) = (x / self.size.0.max(1) as f32, y / self.size.1.max(1) as f32);
            Pointed::Moved([(x - 0.5) / w + 0.5, (y - 0.5) / h + 0.5])
        };
        let mut s = lock(&self.shared);
        match *event {
            Event::Key {
                key: Key::F10,
                down: true,
                repeat: false,
                ..
            } => s.wide = !s.wide,
            Event::Resized { width, height } => self.size = (width, height),
            Event::PointerMoved { x, y } => {
                s.finger = self.fingers > 0;
                let place = place(x, y);
                // (A fast mouse tells a thousand times a second.)
                match s.pointer.last_mut() {
                    Some(last @ Pointed::Moved(_)) => *last = place,
                    _ => s.pointer.push(place),
                }
            }
            Event::PointerButton { x, y, button, down } => {
                s.pointer
                    .extend([place(x, y), Pointed::Button(button, down)]);
                // A finger that is lifted is nowhere: it must not go on pushing.
                if self.fingers > 0 && !down {
                    s.pointer.push(Pointed::Left);
                }
            }
            Event::PointerLeft | Event::Focus(false) => s.pointer.push(Pointed::Left),
            // With one finger down a second one is the right button, a third the middle one.
            Event::Finger { down } => {
                let before = self.fingers;
                s.finger = true;
                self.fingers = if down {
                    before + 1
                } else {
                    before.saturating_sub(1)
                };
                let more = [(2, Button::Right), (3, Button::Middle)];
                for (n, button) in more.into_iter().filter(|m| m.0 == before.max(self.fingers)) {
                    s.pointer.push(Pointed::Button(button, self.fingers >= n));
                }
            }
            _ => {}
        }
    }

    fn ready(&mut self) -> bool {
        let mut s = lock(&self.shared);
        // (Here, as this is asked all the time.)
        s.pad = self.input.pad();
        self.screens.is_new() || s.ended.is_some()
    }

    fn frame(&mut self, window: &mut Window, frame: &mut Frame<'_>) -> Next {
        let hand = {
            let s = lock(&self.shared);
            if s.ended.is_some() {
                return Next::Quit;
            }
            s.hand
        };
        // One pointer is enough.
        let shape = self.hand.shape();
        self.usual = self.usual.take().or_else(|| shape.clone());
        let look = match (hand, shape) {
            // In between it does not become another.
            (Where::Nowhere, _) => match &self.usual {
                Some(shape) => Look::Hand(shape.clone(), self.shown()),
                None => Look::Usual,
            },
            (Where::AtTheMouse, Some(shape)) => Look::Hand(shape, self.shown()),
            _ => Look::Hidden,
        };
        if self.pointer != look {
            self.point(window, &look);
            self.pointer = look;
        }
        let ratio = self.ratio();
        let present = self.present.as_mut().expect("made in `enter`");
        if let Some(p) = self.screens.take() {
            present.take(frame.gpu, &p);
        }
        present.draw(frame.gpu, &frame.view, frame.size, ratio);
        Next::Stay
    }
}

impl Player {
    /// The picture's sides, the width by the height.
    fn ratio(&self) -> f32 {
        if self.screens.wide() {
            wide::WIDE
        } else {
            wide::USUAL
        }
    }

    /// How large the picture is in the window, in pixels.
    fn shown(&self) -> [u32; 2] {
        let [w, h] = part(self.size, self.ratio());
        [w * self.size.0 as f32, h * self.size.1 as f32].map(|v| v.round() as u32)
    }

    fn point(&self, window: &mut Window, look: &Look) {
        let (shape, size) = match look {
            Look::Usual => {
                window.usual_pointer();
                return window.show_pointer(true);
            }
            Look::Hidden => return window.show_pointer(false),
            Look::Hand(shape, size) => (shape, size),
        };
        // As large as the hand was in the picture: in the window's units, and in pixels where those are others.
        let density = window.density();
        let at = |units: f32| cursor::picture(shape, size.map(|v| v as f32 / units));
        let fine = if density > 1.0 { at(1.0) } else { None };
        let set = at(density)
            .ok_or_else(|| "no picture of that size".to_owned())
            .and_then(|usual| window.set_pointer(&usual, fine.as_ref()));
        window.show_pointer(set.is_ok());
        let before = std::mem::replace(&mut lock(&self.shared).refused, set.is_err());
        if let (Err(e), false) = (set, before) {
            eprintln!("[window] the hand is not the system's pointer: {e}");
        }
    }
}
