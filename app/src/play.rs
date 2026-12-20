// SPDX-License-Identifier: MIT
//! The game in a window. It runs on a thread of its own at the console's speed; the window shows its last
//! picture and tells it what the player does.

use crate::cursor;
#[cfg(not(target_family = "wasm"))]
use crate::first::First;
#[cfg(not(target_family = "wasm"))]
use crate::game::Wrong;
use crate::game::{self, Options, Patches};
use crate::headless::{pad, point, Press};
use crate::menu::{Done, Menu};
use crate::overlay::{self, Overlay, Scene};
use crate::own::Wanted;
use crate::pad::Input;
use crate::present::{part, Present};
use crate::settings::{Aspect, Background, Kept, Rate, Settings, FINEST};
use crate::sound;
use crate::wide;
#[cfg(target_family = "wasm")]
use rc_gfx::{Away, Post};
use rc_gfx::{Hand, Renderer, Screens, Shape};
use rc_hw::{Console, Pad};
use rc_platform::{
    Audio, Button, Event, Frame, GamepadButton, Gpu, Instant, Key, Next, Stage, Window,
    WindowOptions, MOBILE,
};
use rc_runtime::{Machine, CLOCK};
use serde::{Deserialize, Serialize};
#[cfg(target_family = "wasm")]
use std::cell::RefCell;
#[cfg(not(target_family = "wasm"))]
use std::path::Path;
use std::path::PathBuf;
#[cfg(target_family = "wasm")]
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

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
    /// How many times its height the picture is to be wide.
    ratio: f32,
    /// The game's own settings, as the player wants them; none before they are known.
    own: Option<Wanted>,
    /// The settings were chosen in the game's options.
    chosen: bool,
    /// Those options are shown: the language can be changed.
    title: bool,
    /// The controller's motor turns.
    rumbles: bool,
    /// How much of the time is over that ends a video, of 1.
    skips: Option<f32>,
    /// The game stands still: for the menu, or as nobody looks.
    paused: bool,
    /// But goes on for so many of its parts, to show what was changed.
    parts: u32,
    /// So many pictures are left out after each in any case: nobody wants to see them.
    sparse: u32,
    /// In percent of the console's, and pictures a second.
    speed: Option<(u32, u32)>,
    quit: bool,
    /// The game has ended, and why.
    ended: Option<String>,
}

/// The hand in the game.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Where {
    #[default]
    Nowhere,
    /// Where the mouse is.
    AtTheMouse,
    Elsewhere,
}

/// The mouse, or a finger.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Pointed {
    /// In parts of the picture.
    Moved([f32; 2]),
    Button(Button, bool),
    Left,
    /// What it did is no longer meant for the game.
    Forgotten,
}

#[cfg(any(target_family = "wasm", test))]
/// What of it the window tells the game where they share no memory, as two workers of a browser.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wish {
    buttons: u16,
    sticks: [[u8; 2]; 3],
    pointer: Vec<Pointed>,
    finger: bool,
    refused: bool,
    ratio: f32,
    own: Option<Wanted>,
    paused: bool,
    parts: u32,
    sparse: u32,
    quit: bool,
    volume: u32,
    /// How pictures are to be drawn.
    scale: [f32; 2],
    smooth: bool,
    refined: [bool; 2],
}

#[cfg(any(target_family = "wasm", test))]
/// And what the game tells the window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Told {
    hand: Where,
    chosen: bool,
    title: bool,
    rumbles: bool,
    skips: Option<f32>,
    speed: Option<(u32, u32)>,
}

#[cfg(any(target_family = "wasm", test))]
impl Shared {
    /// What happened since the last time is in it once.
    fn wish(&mut self, screens: &Screens) -> Wish {
        let (scale, smooth) = screens.drawn_as();
        let refined = screens.refined();
        Wish {
            buttons: self.pad.buttons,
            sticks: [self.pad.stick, self.pad.c_stick, self.pad.triggers],
            pointer: std::mem::take(&mut self.pointer),
            finger: self.finger,
            refused: self.refused,
            ratio: self.ratio,
            own: self.own,
            paused: self.paused,
            parts: std::mem::take(&mut self.parts),
            sparse: self.sparse,
            quit: self.quit,
            volume: sound::VOLUME.load(Ordering::Relaxed),
            scale,
            smooth,
            refined: [refined.anisotropic, refined.edges],
        }
    }

    fn follow(&mut self, wish: Wish, screens: &Screens) {
        let [stick, c_stick, triggers] = wish.sticks;
        self.pad = Pad {
            buttons: wish.buttons,
            stick,
            c_stick,
            triggers,
        };
        self.pointer.extend(wish.pointer);
        (self.finger, self.refused) = (wish.finger, wish.refused);
        (self.ratio, self.own) = (wish.ratio, wish.own);
        (self.paused, self.quit) = (wish.paused, wish.quit);
        self.parts = self.parts.max(wish.parts);
        self.sparse = wish.sparse;
        sound::VOLUME.store(wish.volume, Ordering::Relaxed);
        screens.draw_as(wish.scale, wish.smooth);
        screens.refine(wish.refined[0], wish.refined[1]);
    }

    fn told(&mut self) -> Told {
        Told {
            hand: self.hand,
            chosen: std::mem::take(&mut self.chosen),
            title: self.title,
            rumbles: self.rumbles,
            skips: self.skips,
            speed: self.speed,
        }
    }

    fn hear(&mut self, told: Told) {
        self.chosen |= told.chosen;
        (self.hand, self.title) = (told.hand, told.title);
        (self.rumbles, self.skips) = (told.rumbles, told.skips);
        self.speed = told.speed;
    }
}

fn lock(s: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    // (What is shared is whole at any time, whatever thread has panicked.)
    s.lock().unwrap_or_else(PoisonError::into_inner)
}

/// So many of the game's parts show what was changed: the picture that was begun, and the next one on the screen.
const SHOW: u32 = 24;

/// `disc`: whether the options' image can be played, or what is wrong.
#[cfg(not(target_family = "wasm"))]
pub fn run(
    options: &Options,
    settings: Kept,
    script: Vec<Press>,
    disc: Result<(), Wrong>,
) -> Result<(), String> {
    let (window, mut stage) = player(options, settings, script);
    let shared = stage.shared.clone();
    // (So there is a file for who looks for one.)
    stage.settings.write();
    let begin = |player: &mut Player, disc: &Path| {
        // (What was found, or named, is found or named again.)
        if player.options.disc != disc {
            player.options.disc = disc.to_owned();
            player.chosen(disc);
        }
        let options = player.options.clone();
        player.make = Some(Box::new(move || {
            game::start(&options).map_err(|e| e.to_string())
        }));
    };
    let mut first = First::new(stage, begin, options.clone(), disc);
    let shown = rc_platform::run(&window, &mut first);
    let mut stage = first.stage;
    stage.settings.write();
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

/// The window in a browser, whose game is in another worker.
#[cfg(target_family = "wasm")]
pub struct Front {
    shared: Arc<Mutex<Shared>>,
    screens: Screens,
    hand: Hand,
    painter: Rc<RefCell<Option<Away>>>,
}

#[cfg(target_family = "wasm")]
impl Front {
    pub fn show(options: &Options, settings: Kept) -> Result<Front, String> {
        let (window, mut stage) = player(options, settings, Vec::new());
        stage.settings.write();
        stage.screens.in_turn();
        let front = Front {
            shared: stage.shared.clone(),
            screens: stage.screens.clone(),
            hand: stage.hand.clone(),
            painter: stage.painter.clone(),
        };
        rc_platform::run(&window, Box::new(stage))?;
        Ok(front)
    }

    pub fn wish(&self) -> Wish {
        lock(&self.shared).wish(&self.screens)
    }

    pub fn hear(&self, told: Told) {
        lock(&self.shared).hear(told);
    }

    pub fn hand(&self, shape: Option<Shape>) {
        self.hand.looks(shape.map(Arc::new));
    }

    /// Draw: how many pictures there were by now.
    pub fn follow(&self, orders: &[u32]) -> u32 {
        let mut painter = self.painter.borrow_mut();
        painter.as_mut().map_or(0, |p| p.follow(orders))
    }

    pub fn answers(&self) -> Vec<(u32, Vec<u8>)> {
        let mut painter = self.painter.borrow_mut();
        painter.as_mut().map_or_else(Vec::new, Away::answers)
    }
}

/// The game in a browser, whose window is in another worker.
#[cfg(target_family = "wasm")]
pub struct Back {
    runner: Runner,
    shared: Arc<Mutex<Shared>>,
    screens: Screens,
    hand: Hand,
    post: Post,
    /// What the hand looked like when that was told last.
    shape: Option<Arc<Shape>>,
}

#[cfg(target_family = "wasm")]
impl Back {
    pub fn new(options: &Options, wish: Wish, post: Post, make: Make) -> Result<Back, String> {
        let (shared, screens) = (Arc::<Mutex<Shared>>::default(), Screens::default());
        lock(&shared).follow(wish, &screens);
        let hand = Hand::default();
        let renderer = Renderer::posting(post.clone(), screens.clone(), hand.clone());
        Ok(Back {
            runner: Runner::new(
                make,
                options,
                shared.clone(),
                renderer,
                Vec::new(),
                hand.clone(),
                screens.clone(),
            )?,
            shared,
            screens,
            hand,
            post,
            shape: None,
        })
    }

    /// Go on for as long as is due: then there is time, or there is none and it wants to go on at once; none: it is over.
    pub fn turn(&mut self) -> Result<Option<bool>, String> {
        self.runner.in_step();
        Ok(match self.runner.catch_up()? {
            Turn::After(left) => Some(!left.is_zero()),
            Turn::Over => None,
        })
    }

    pub fn follow(&self, wish: Wish) {
        lock(&self.shared).follow(wish, &self.screens);
    }

    pub fn told(&self) -> Told {
        lock(&self.shared).told()
    }

    /// What the hand looks like, if it is another look than before.
    pub fn shape(&mut self) -> Option<Option<Arc<Shape>>> {
        let now = self.hand.shape();
        let same = match (&now, &self.shape) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        (!same).then(|| {
            self.shape = now.clone();
            now
        })
    }

    pub fn post(&self) -> &Post {
        &self.post
    }
}

/// Makes the game's machine, on the thread it runs on.
pub type Make = Box<dyn FnOnce() -> Result<game::Started, String> + Send>;

fn player(options: &Options, settings: Kept, script: Vec<Press>) -> (WindowOptions, Player) {
    let now = &settings.now;
    let size = if now.aspect == Aspect::Wide {
        (1280, 720)
    } else {
        (960, 720)
    };
    let shared = Arc::new(Mutex::new(Shared {
        ratio: now.ratio(size),
        ..Shared::default()
    }));
    let window = WindowOptions {
        title: "Pkmn Channel".into(),
        width: size.0,
        height: size.1,
        fullscreen: now.fullscreen,
    };
    let stage = Player {
        options: options.clone(),
        finest: FINEST,
        drawn: [0.0; 2],
        side: 8192,
        slow: false,
        used: now.clone(),
        input: Input::new(now),
        settings,
        menu: None,
        overlay: None,
        speed: None,
        skips: None,
        fullscreen: false,
        changed: false,
        away: false,
        samples: false,
        mouse: [0.0; 2],
        box_of_hand: None,
        density: 1.0,
        script,
        shared,
        screens: Screens::default(),
        limit: Limit::default(),
        seen: (Instant::now(), 0),
        fps: 0,
        size,
        language: options.language,
        fingers: 0,
        touched: cfg!(any(target_os = "android", target_os = "ios")),
        tap: None,
        hand: Hand::default(),
        pointer: Look::Usual,
        usual: None,
        present: None,
        audio: None,
        game: None,
        #[cfg(target_family = "wasm")]
        painter: Rc::default(),
        make: None,
    };
    // (From the first sound on: the window may never tell that it has the keyboard.)
    sound::VOLUME.store(stage.settings.now.volume, Ordering::Relaxed);
    (window, stage)
}

/// The game, a part of its time after the other.
struct Runner {
    machine: Machine<Console>,
    patches: Patches,
    user: Option<PathBuf>,
    /// Say how fast it goes.
    aloud: bool,
    shared: Arc<Mutex<Shared>>,
    script: Vec<Press>,
    screens: Screens,
    began: Instant,
    keep_at: u64,
    speed: Speed,
    pace: Pace,
    /// It stands still.
    rests: bool,
    /// The fields so far, and when the last one ended in the game's time.
    fields: u64,
    field_at: u64,
    /// So far it is behind.
    late: Duration,
}

/// Leaves out pictures where not all of them can be made in time, so that the game and its sound keep theirs.
struct Pace {
    since: Instant,
    /// The game's time then.
    from: u64,
    worked: Duration,
    skip: u32,
    /// So many times more it is not tried again to leave out as many as possible: that was not enough.
    hopeless: u32,
}

impl Pace {
    /// No more than that: what moves would only jump.
    const MOST: u32 = 3;
    /// So many are left out where even that does not help: the game is slow then anyhow, and it should not jerk too.
    const ENOUGH: u32 = 1;
    /// For so many times half a second.
    const REST: u32 = 20;

    fn new(now: u64) -> Pace {
        Pace {
            since: Instant::now(),
            from: now,
            worked: Duration::ZERO,
            skip: 0,
            hopeless: 0,
        }
    }

    /// So much work has brought the game to this time. How many pictures are to be left out after each.
    fn worked(&mut self, now: u64, worked: Duration) -> u32 {
        self.worked += worked;
        let passed = self.since.elapsed();
        if passed >= Duration::from_millis(500) {
            let passed = passed.as_secs_f64();
            let game = (now - self.from) as f64 / CLOCK as f64;
            let (speed, busy) = (game / passed, self.worked.as_secs_f64() / passed);
            let (skip, hopeless) = next_pace(self.skip, self.hopeless, speed, busy);
            *self = Pace {
                skip,
                hopeless,
                ..Pace::new(now)
            };
        }
        self.skip
    }
}

/// The same with a memory for what did not help.
fn next_pace(skip: u32, hopeless: u32, speed: f64, busy: f64) -> (u32, u32) {
    if skip == Pace::MOST && speed < 0.85 && busy > 0.8 {
        return (Pace::ENOUGH, Pace::REST);
    }
    let next = next_skip(skip, speed, busy);
    if hopeless > 0 {
        (next.min(Pace::ENOUGH), hopeless - 1)
    } else {
        (next, 0)
    }
}

/// `speed`: of the console's, of 1; `busy`: how much of the time was work.
fn next_skip(skip: u32, speed: f64, busy: f64) -> u32 {
    // (One picture more in the same time is that much more work, at most.)
    let more = f64::from(skip + 1) / f64::from(skip.max(1));
    if speed < 0.95 && busy > 0.8 {
        (skip + 1).min(Pace::MOST)
    } else if skip > 0 && busy * more < 0.85 {
        skip - 1
    } else {
        skip
    }
}

#[cfg(any(target_family = "wasm", test))]
/// How far the clock is moved, in fields, when so much of one has passed: to the middle of it, and not so fast that it is seen.
fn shift(passed: f64) -> f64 {
    ((passed - 0.5) * 0.04).clamp(-0.012, 0.012)
}

/// What comes after a part.
enum Turn {
    /// The next one, after so long.
    After(Duration),
    /// Nothing: the player has ended it.
    Over,
}

/// A quarter of a field: so often the player is asked.
const PART: u64 = CLOCK / 240;

impl Runner {
    fn new(
        make: Make,
        options: &Options,
        shared: Arc<Mutex<Shared>>,
        renderer: Renderer,
        script: Vec<Press>,
        hand: Hand,
        screens: Screens,
    ) -> Result<Runner, String> {
        let (mut machine, mut patches) = make()?;
        hand.files(std::mem::take(&mut patches.hand_files));
        if let Some(p) = &patches.pointer {
            p.borrow_mut().drawn = hand;
        }
        machine.devices().gx.drawer = Some(Box::new(renderer));
        Ok(Runner {
            machine,
            patches,
            user: options.user.clone(),
            aloud: options.speed,
            shared,
            script,
            screens,
            began: Instant::now(),
            keep_at: CLOCK,
            speed: Speed::default(),
            pace: Pace::new(0),
            rests: false,
            fields: 0,
            field_at: 0,
            late: Duration::ZERO,
        })
    }

    fn turn(&mut self) -> Result<Turn, String> {
        let Runner {
            machine, patches, ..
        } = self;
        let (all, sparse);
        {
            let mut s = lock(&self.shared);
            if s.quit {
                drop(s);
                game::keep(machine, self.user.as_deref())?;
                return Ok(Turn::Over);
            }
            self.screens.widen(patches.widen(s.ratio, machine.now()));
            if let Some(own) = &patches.own {
                let mut own = own.borrow_mut();
                own.wanted = s.own;
                s.chosen |= std::mem::take(&mut own.chosen);
                s.title = own.here;
            }
            s.rumbles = machine.devices().rumbles();
            let paused = s.paused;
            if paused && s.parts == 0 {
                // (Nobody knows whether the program will be there again: what is saved is kept now.)
                if !std::mem::replace(&mut self.rests, true) {
                    drop(s);
                    game::keep(machine, self.user.as_deref())?;
                }
                // (No time has passed, and none was lost.)
                let at = Duration::from_secs_f64(machine.now() as f64 / CLOCK as f64);
                self.began = Instant::now().checked_sub(at).unwrap_or(self.began);
                self.speed = Speed::since(machine.now(), machine.devices().gx.counts.shown);
                self.pace = Pace {
                    skip: self.pace.skip,
                    hopeless: self.pace.hopeless,
                    ..Pace::new(machine.now())
                };
                return Ok(Turn::After(Duration::from_millis(5)));
            }
            self.rests = false;
            s.parts = s.parts.saturating_sub(1);
            all = s.parts > 0;
            sparse = s.sparse;
            let mut held = s.pad;
            let scripted = pad(&self.script, machine.now());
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
                        Pointed::Forgotten => p.forget(),
                    }
                }
                point(&self.script, now, now + PART, p);
                s.hand = match (p.has_hand(), p.follows() && !s.finger) {
                    (false, _) => Where::Nowhere,
                    (_, true) => Where::AtTheMouse,
                    (_, false) => Where::Elsewhere,
                };
                // The system's pointer is where the mouse is at once, the game's pictures come later.
                p.drawn.hide(s.hand == Where::AtTheMouse && !s.refused);
            }
            held = patches.pad(machine.now(), held);
            s.skips = patches.skip.as_ref().and_then(|s| s.borrow().held());
            drop(s);
            machine.devices().set_pads([Some(held), None, None, None]);
        }
        let worked = Instant::now();
        machine.run(PART).map_err(|e| e.to_string())?;
        let (samples, rate) = machine.devices().take_sound();
        if !lock(&self.shared).paused {
            sound::put(&samples, rate);
        }
        // (Once a second, for a save is many pages.)
        if machine.now() >= self.keep_at {
            self.keep_at = machine.now() + CLOCK;
            game::keep(machine, self.user.as_deref())?;
        }
        let skip = self.pace.worked(machine.now(), worked.elapsed());
        // (What was changed is to be seen at once.)
        self.screens.whole(patches.needs_all(machine.now()));
        self.screens
            .skip(if all || patches.needs_all(machine.now()) {
                0
            } else {
                skip.max(sparse)
            });
        let fields = machine.devices().fields();
        if fields != self.fields {
            (self.fields, self.field_at) = (fields, machine.now());
        }
        let shown = machine.devices().gx.counts.shown;
        let speed = &mut self.speed;
        if let Some(now) = speed.tell(machine.now(), shown, worked.elapsed(), self.aloud) {
            lock(&self.shared).speed = Some(now);
        }
        // Not faster than the console; what is lost is not made up for.
        let due = Duration::from_secs_f64(machine.now() as f64 / CLOCK as f64);
        let passed = self.began.elapsed();
        if passed > due + Duration::from_millis(100) {
            self.began += passed - due;
        }
        self.late = passed.saturating_sub(due);
        Ok(Turn::After(due.saturating_sub(passed)))
    }

    /// On a thread of its own, until it is over.
    fn run(mut self) -> Result<(), String> {
        while let Turn::After(left) = self.turn()? {
            if !left.is_zero() {
                std::thread::sleep(left);
            }
        }
        Ok(())
    }

    /// Where there is no thread for it alone: as much as is due, but for a while only, as what others tell it waits.
    #[cfg(target_family = "wasm")]
    fn catch_up(&mut self) -> Result<Turn, String> {
        const WHILE: Duration = Duration::from_millis(12);
        let began = Instant::now();
        loop {
            match self.turn()? {
                Turn::After(left) if left.is_zero() && began.elapsed() < WHILE => {}
                turn => return Ok(turn),
            }
        }
    }

    /// This comes with each picture of the display's. Where that is about when a field ends, now none has ended and now two
    /// have, and what moves jerks. So the clock is moved a little each time, until it comes in between.
    #[cfg(target_family = "wasm")]
    fn in_step(&mut self) {
        const FIELD: f64 = CLOCK as f64 / 60.0;
        let now = self.began.elapsed().as_secs_f64() * CLOCK as f64;
        let since = (now - self.field_at as f64) / FIELD;
        // (Who is late has other cares.)
        if (0.0..2.0).contains(&since) {
            let by = shift(since.fract()) / 60.0;
            let moved = Duration::from_secs_f64(by.abs());
            let began = if by > 0.0 {
                self.began.checked_add(moved)
            } else {
                self.began.checked_sub(moved)
            };
            self.began = began.unwrap_or(self.began);
        }
    }
}

/// (A browser has no place for what is printed.)
fn say(line: &str) {
    #[cfg(target_family = "wasm")]
    rc_platform::log(line);
    #[cfg(not(target_family = "wasm"))]
    eprintln!("{line}");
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
    /// Counted from here on.
    fn since(now: u64, pictures: u32) -> Speed {
        Speed {
            from: (now, pictures),
            ..Speed::default()
        }
    }

    /// In percent of the console's, and pictures a second, if it is time for that.
    fn tell(
        &mut self,
        now: u64,
        pictures: u32,
        worked: Duration,
        aloud: bool,
    ) -> Option<(u32, u32)> {
        self.worked += worked;
        let passed = self.since.elapsed().as_secs_f64();
        if passed < 2.0 {
            return None;
        }
        let game = (now - self.from.0) as f64 / CLOCK as f64;
        let speed = game / passed * 100.0;
        let shown = f64::from(pictures - self.from.1) / passed;
        if aloud {
            say(&format!(
                "[speed] {speed:.0} % of the console's, {shown:.0} pictures a second, {:.0} % of the time is work",
                self.worked.as_secs_f64() / passed * 100.0
            ));
        }
        *self = Speed::since(now, pictures);
        Some((speed.round() as u32, shown.round() as u32))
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

/// Whether a pointer that begins so far from the mouse and is so large is not all in the window, and too large for a browser to
/// show it then (all in pixels; `density`: pixels for one of the page's units).
fn cut(
    [x, y, w, h]: [f32; 4],
    [mx, my]: [f32; 2],
    (width, height): (f32, f32),
    density: f32,
) -> bool {
    /// Larger than that in a page's units.
    const LARGE: f32 = 32.0;
    let [left, top] = [mx + x, my + y];
    let large = w.max(h) > LARGE * density;
    large && (left < 0.0 || top < 0.0 || left + w > width || top + h > height)
}

/// The console's lines that are shown.
const LINES: f32 = 448.0;

/// How many pixels are drawn for one of the console's, across and down, so that the picture has as many as the window shows.
pub fn filling([width, height]: [u32; 2], ratio: f32) -> [f32; 2] {
    let across = rc_gfx::WIDTH * ratio / wide::USUAL;
    [width as f32 / across, height as f32 / LINES].map(|s| s.max(1.0))
}

/// How large a picture of this ratio is in a window, in pixels.
pub fn shown(window: (u32, u32), ratio: f32) -> [u32; 2] {
    let [w, h] = part(window, ratio);
    [w * window.0 as f32, h * window.1 as f32].map(|v| v.round() as u32)
}

/// Keeps the window from showing more pictures than the player wants.
#[derive(Default)]
struct Limit {
    /// When the next one may come.
    next: Option<Instant>,
}

impl Limit {
    fn allows(&mut self, most: Option<u32>, now: Instant) -> bool {
        let Some(most) = most else { return true };
        let each = Duration::from_secs(1) / most;
        // (About as often as the game makes them one or the other comes a little early: it is not to wait for that.)
        let early = Duration::from_millis(1);
        let next = self.next.unwrap_or(now);
        if now + early < next {
            return false;
        }
        // In step with the last ones, if it is not long ago.
        self.next = Some(next.max(now.checked_sub(each).unwrap_or(now)) + each);
        true
    }
}

/// A finger that may become a press when it is lifted, and where it began, in pixels.
struct Tap {
    from: [f32; 2],
    /// It has moved, or another finger came.
    gone: bool,
}

/// So far, of the window's height, a finger may move and still press.
const TAP: f32 = 0.03;

struct Player {
    options: Options,
    settings: Kept,
    /// What of them the program has done already.
    used: Settings,
    /// Pixels drawn for one of the console's each way, as it was said last, and the most the GPU can do.
    drawn: [f32; 2],
    finest: u32,
    /// Its largest picture's side; it is the processor, which needs long for each pixel.
    side: u32,
    slow: bool,
    menu: Option<Menu>,
    overlay: Option<Overlay>,
    /// The number of the language.
    language: u8,
    /// How fast it went when that was drawn last.
    speed: Option<(u32, u32)>,
    /// And how much of the ring around the sign for the end of a video.
    skips: Option<f32>,
    /// The window is to be as the settings say.
    fullscreen: bool,
    /// What is drawn over the picture is another.
    changed: bool,
    /// Another window has the keyboard.
    away: bool,
    /// The GPU can make edges smooth.
    samples: bool,
    /// Where the mouse is, in pixels; where the system's pointer as the hand begins and how large it is, from there.
    mouse: [f32; 2],
    box_of_hand: Option<[f32; 4]>,
    /// The window's pixels for one of its units.
    density: f32,
    /// For trials: what is pressed beside what the player presses.
    script: Vec<Press>,
    make: Option<Make>,
    game: Option<std::thread::JoinHandle<()>>,
    /// The painter for a game in another worker.
    #[cfg(target_family = "wasm")]
    painter: Rc<RefCell<Option<Away>>>,
    shared: Arc<Mutex<Shared>>,
    screens: Screens,
    limit: Limit,
    /// Pictures shown since then.
    seen: (Instant, u32),
    /// And in a second before that.
    fps: u32,
    input: Input,
    hand: Hand,
    /// What the system's pointer looks like, and what the hand looked like first.
    pointer: Look,
    usual: Option<Arc<Shape>>,
    /// The window's size in pixels, and the fingers on it.
    size: (u32, u32),
    fingers: u32,
    /// The player plays with fingers.
    touched: bool,
    tap: Option<Tap>,
    present: Option<Present>,
    /// The sound plays for as long as this is there.
    audio: Option<Audio>,
}

impl Stage for Player {
    #[cfg_attr(target_family = "wasm", allow(unused_variables))]
    fn enter(&mut self, window: &mut Window, gpu: &Gpu) {
        self.present = Some(Present::new(gpu));
        self.overlay = Some(Overlay::new(gpu));
        // (A wide picture has 854 pixels from side to side for the console's 640.)
        let most = gpu.device.limits().max_texture_dimension_2d / 854;
        self.finest = most.clamp(1, FINEST);
        (self.side, self.slow) = (gpu.device.limits().max_texture_dimension_2d, gpu.slow);
        self.samples = gpu.samples;
        self.settle();
        // (There the game is in another worker, and the sound is the game's.)
        #[cfg(target_family = "wasm")]
        self.painter.replace(Some(Away::new(
            gpu.device.clone(),
            gpu.queue.clone(),
            self.screens.clone(),
        )));
        #[cfg(not(target_family = "wasm"))]
        self.begin(window, gpu);
    }

    fn event(&mut self, event: &Event) {
        match *event {
            Event::Resized { width, height } => {
                self.size = (width, height);
                self.settle();
            }
            Event::Focus(on) => {
                self.away = !on;
                self.settle();
            }
            Event::Fullscreen => {
                return self.change(|s| s.fullscreen = !s.fullscreen);
            }
            _ => {}
        }
        // A finger, or a mouse: who plays with fingers gets a button for the menu.
        let touched = match event {
            Event::Finger { down: true } => Some(true),
            Event::PointerMoved { .. } if self.fingers == 0 => Some(false),
            Event::Key { .. } | Event::GamepadButton { .. } => Some(false),
            _ => None,
        };
        if let Some(touched) = touched.filter(|t| *t != self.touched) {
            (self.touched, self.changed) = (touched, true);
        }
        if self.menu.is_some() {
            return self.in_menu(event);
        }
        match *event {
            Event::Key {
                key: Key::F10,
                down: true,
                repeat: false,
                ..
            } => {
                let aspect = if self.settings.now.ratio(self.size) > wide::USUAL {
                    Aspect::Usual
                } else {
                    Aspect::Wide
                };
                return self.change(|s| s.aspect = aspect);
            }
            Event::Key {
                key: Key::ESCAPE,
                down: true,
                repeat: false,
                ..
            }
            | Event::GamepadButton {
                button: GamepadButton::Back,
                down: true,
                ..
            } => return self.open(),
            Event::PointerButton {
                x, y, down: true, ..
            } if self.touched && overlay::on_button(self.size, x, y) => return self.open(),
            // (Three are the mouse's buttons.)
            Event::Finger { down: true } if self.fingers == 3 => return self.open(),
            _ => {}
        }
        self.input.event(event);
        if let Event::PointerMoved { x, y } = *event {
            self.mouse = [x, y];
        }
        // Where the picture is in the window: in its middle, with bars beside or above it.
        let (size, ratio) = (self.size, self.ratio());
        let place = |x: f32, y: f32| {
            let [w, h] = part(size, ratio);
            let (x, y) = (x / size.0.max(1) as f32, y / size.1.max(1) as f32);
            Pointed::Moved([(x - 0.5) / w + 0.5, (y - 0.5) / h + 0.5])
        };
        let mut s = lock(&self.shared);
        match *event {
            Event::PointerMoved { .. } | Event::PointerButton { .. }
                if !self.settings.now.mouse => {}
            Event::PointerMoved { x, y } => {
                if let Some(t) = &mut self.tap {
                    let far = (x - t.from[0]).hypot(y - t.from[1]);
                    t.gone |= far > TAP * self.size.1 as f32;
                }
                s.finger = self.fingers > 0;
                let place = place(x, y);
                // (A fast mouse tells a thousand times a second.)
                match s.pointer.last_mut() {
                    Some(last @ Pointed::Moved(_)) => *last = place,
                    _ => s.pointer.push(place),
                }
            }
            // A finger on the hand presses when it is lifted: not if it moved, nor if a second one came.
            Event::PointerButton {
                x,
                y,
                button: Button::Left,
                down: true,
            } if self.fingers > 0 && s.hand != Where::Nowhere => {
                s.pointer.push(place(x, y));
                self.tap = Some(Tap {
                    from: [x, y],
                    gone: false,
                });
            }
            Event::PointerButton {
                x,
                y,
                button: Button::Left,
                down: false,
            } if self.tap.is_some() => {
                if !self.tap.take().is_some_and(|t| t.gone) {
                    s.pointer.extend([
                        place(x, y),
                        Pointed::Button(Button::Left, true),
                        Pointed::Button(Button::Left, false),
                    ]);
                }
                s.pointer.push(Pointed::Left);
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
                if let (Some(t), true) = (&mut self.tap, down) {
                    t.gone = true;
                }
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
        let chosen = std::mem::take(&mut lock(&self.shared).chosen);
        if chosen && self.menu.is_none() {
            self.open();
        }
        let mut s = lock(&self.shared);
        // (Here, as this is asked all the time.)
        s.pad = self.input.pad();
        if s.ended.is_some() {
            return true;
        }
        let new = self.changed
            || s.skips != self.skips
            || self.settings.now.counts() && s.speed != self.speed
            || self.screens.is_new();
        if !new
            || !self
                .limit
                .allows(self.settings.now.fps.most(), Instant::now())
        {
            return false;
        }
        self.changed = false;
        true
    }

    fn waits(&self) -> bool {
        self.settings.now.fps == Rate::Vsync
    }

    fn frame(&mut self, window: &mut Window, frame: &mut Frame<'_>) -> Next {
        // (Whatever the system has told, or not: this is what there is.)
        if self.size != frame.size {
            self.size = frame.size;
            self.settle();
        }
        let (hand, title, rumbles) = {
            let s = lock(&self.shared);
            if s.ended.is_some() || s.quit {
                return Next::Quit;
            }
            self.skips = s.skips;
            if s.speed != self.speed || self.seen.0.elapsed() > Duration::from_secs(2) {
                self.speed = s.speed;
                let (since, seen) = std::mem::replace(&mut self.seen, (Instant::now(), 0));
                self.fps = (f64::from(seen) / since.elapsed().as_secs_f64()).round() as u32;
            }
            (s.hand, s.title, s.rumbles && !s.paused)
        };
        window.rumble(rumbles);
        if std::mem::take(&mut self.fullscreen) {
            window.set_fullscreen(self.settings.now.fullscreen);
        }
        // One pointer is enough.
        let shape = self.hand.shape();
        self.usual = self.usual.take().or_else(|| shape.clone());
        let look = match (hand, shape) {
            _ if self.menu.is_some() => Look::Usual,
            (Where::Nowhere, _) if !self.settings.now.mouse => Look::Usual,
            // In between it does not become another.
            (Where::Nowhere, _) => match &self.usual {
                Some(shape) => Look::Hand(shape.clone(), self.shown()),
                None => Look::Usual,
            },
            // (A browser shows a large pointer only where all of it is in the page, else its own: then the game's hand is drawn.)
            (Where::AtTheMouse, Some(_)) if self.cut() => {
                lock(&self.shared).refused = true;
                Look::Hidden
            }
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
            self.seen.1 += 1;
        }
        present.draw(frame.gpu, &frame.view, frame.size, ratio);
        let scene = Scene {
            menu: self.menu.as_ref(),
            settings: &self.settings.now,
            language: self.language,
            speed: self
                .speed
                .filter(|_| self.settings.now.counts())
                .map(|(speed, _)| (speed, self.fps)),
            ratio: self.settings.now.ratio(self.size),
            pixels: self.pixels(),
            title,
            button: self.touched && self.menu.is_none(),
            skips: self.skips.filter(|_| self.menu.is_none()),
        };
        let overlay = self.overlay.as_mut().expect("made in `enter`");
        if scene.menu.is_some() || scene.speed.is_some() || scene.button || scene.skips.is_some() {
            overlay.draw(frame, &scene);
        }
        Next::Stay
    }
}

impl Player {
    /// The game, on a thread of its own, and its sound.
    #[cfg(not(target_family = "wasm"))]
    fn begin(&mut self, window: &mut Window, gpu: &Gpu) {
        // (Without a sound device the game runs all the same.)
        self.audio = window
            .play(sound::RATE, sound::take)
            .map_err(|e| eprintln!("[sound] {e}"))
            .ok();
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        let quiet = gpu.quiet.clone();
        let renderer = Renderer::new(
            device,
            queue,
            self.scale(),
            self.settings.now.smooth_textures,
            self.screens.clone(),
            self.hand.clone(),
            Box::new(move |work| quiet.work(work)),
        );
        let (options, shared) = (self.options.clone(), self.shared.clone());
        let make = self.make.take().expect("set before the window is there");
        let script = std::mem::take(&mut self.script);
        let (hand, screens) = (self.hand.clone(), self.screens.clone());
        self.game = Some(std::thread::spawn(move || {
            let game = Runner::new(
                make,
                &options,
                shared.clone(),
                renderer,
                script,
                hand,
                screens,
            );
            let ended = game.and_then(Runner::run).err();
            lock(&shared).ended = Some(ended.unwrap_or_default());
        }));
    }

    /// How many pixels are drawn for one of the console's, across and down.
    fn scale(&self) -> [f32; 2] {
        let ratio = self.settings.now.ratio(self.size);
        let scale = match self.settings.now.resolution {
            0 if self.slow => [1.0; 2],
            0 => filling(shown(self.size, ratio), ratio),
            n => [n as f32; 2],
        };
        let most = self.side as f32 / (rc_gfx::WIDTH * ratio / wide::USUAL);
        scale.map(|s| s.min(self.finest as f32).min(most))
    }

    /// How many that are in all.
    fn pixels(&self) -> [u32; 2] {
        let wider = self.settings.now.ratio(self.size) / wide::USUAL;
        let [x, y] = self.scale();
        [rc_gfx::WIDTH * wider * x, LINES * y].map(|v| v.round() as u32)
    }

    #[cfg(not(target_family = "wasm"))]
    /// Keep which image the player has chosen, if it would not be found without that.
    fn chosen(&mut self, disc: &Path) {
        if game::find_disc().is_some() {
            return;
        }
        let whole = std::path::absolute(disc).unwrap_or_else(|_| disc.to_owned());
        if let Some(disc) = whole.to_str() {
            self.change(|s| s.disc = disc.to_owned());
        }
    }

    fn open(&mut self) {
        self.menu = Some(Menu::new(self.finest));
        self.fingers = 0;
        self.input.forget();
        {
            // What is pressed is let go.
            let mut s = lock(&self.shared);
            s.pointer.push(Pointed::Forgotten);
        }
        self.settle();
    }

    fn in_menu(&mut self, event: &Event) {
        // (The sticks and triggers are where they are when the menu is closed.)
        if matches!(event, Event::GamepadAxis { .. }) {
            self.input.event(event);
        }
        let Some(menu) = &mut self.menu else { return };
        let (size, mut new) = (self.size, self.settings.now.clone());
        let done = menu.event(event, |x, y| overlay::place(size, x, y), &mut new);
        self.changed = true;
        if new != self.settings.now {
            self.change(|s| *s = new);
        }
        match done {
            Some(Done::Closed) => {
                self.menu = None;
                self.settings.write();
                self.settle();
            }
            Some(Done::Quit) => lock(&self.shared).quit = true,
            None => {}
        }
    }

    /// The player changes a setting.
    fn change(&mut self, how: impl FnOnce(&mut Settings)) {
        let mut new = self.settings.now.clone();
        how(&mut new);
        self.settings.change(new);
        if self.menu.is_none() {
            self.settings.write();
        }
        self.settle();
    }

    /// Do what the settings say now, as far as it is not done.
    fn settle(&mut self) {
        let now = self.settings.now.clone();
        let muted = self.away && now.background != Background::Runs;
        sound::VOLUME.store(if muted { 0 } else { now.volume }, Ordering::Relaxed);
        self.input.set(&now);
        if now.fullscreen != self.used.fullscreen {
            self.fullscreen = true;
        }
        // (What the command line says stays until it is changed.)
        if now.language != self.used.language {
            self.language = now.language();
        }
        let (ratio, scale) = (now.ratio(self.size), self.scale());
        let smooth = now.smooth_textures != self.used.smooth_textures;
        let mut s = lock(&self.shared);
        let other = s.ratio != ratio || self.drawn != scale || smooth;
        s.ratio = ratio;
        // (The game makes 60.)
        s.sparse = now
            .fps
            .most()
            .map_or(0, |most| (60 / most).saturating_sub(1));
        s.own = Some(Wanted {
            rumble: now.rumble,
            surround: now.surround,
            language: self.language,
        });
        let rests = MOBILE || now.background == Background::Paused;
        s.paused = self.menu.is_some() || self.away && rests;
        if other {
            s.parts = SHOW;
        }
        if !now.mouse {
            s.pointer.push(Pointed::Left);
        }
        drop(s);
        self.screens.draw_as(scale, now.smooth_textures);
        let edges = now.antialiasing && self.samples;
        self.screens.refine(now.anisotropic_filtering, edges);
        self.drawn = scale;
        self.used = now;
        self.changed = true;
    }

    /// The picture's sides, the width by the height.
    fn ratio(&self) -> f32 {
        self.screens.wider() * wide::USUAL
    }

    /// How large the picture is in the window, in pixels.
    fn shown(&self) -> [u32; 2] {
        shown(self.size, self.ratio())
    }

    /// The system's pointer would not be all in the window, and it is one that a browser does not show then.
    fn cut(&self) -> bool {
        let window = (self.size.0 as f32, self.size.1 as f32);
        cfg!(target_family = "wasm")
            && self
                .box_of_hand
                .is_some_and(|b| cut(b, self.mouse, window, self.density))
    }

    fn point(&mut self, window: &mut Window, look: &Look) {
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
        self.density = density;
        let at = |units: f32| cursor::picture(shape, size.map(|v| v as f32 / units));
        let fine = if density > 1.0 { at(1.0) } else { None };
        let usual = at(density);
        self.box_of_hand = usual.as_ref().map(|p| {
            let at = |v: i32| v as f32 * density;
            [
                -at(p.hot[0]),
                -at(p.hot[1]),
                at(p.width as i32),
                at(p.height as i32),
            ]
        });
        let set = usual
            .ok_or_else(|| "no picture of that size".to_owned())
            .and_then(|usual| window.set_pointer(&usual, fine.as_ref()));
        window.show_pointer(set.is_ok());
        let before = std::mem::replace(&mut lock(&self.shared).refused, set.is_err());
        if let (Err(e), false) = (set, before) {
            eprintln!("[window] the hand is not the system's pointer: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_two_workers_tell_each_other() {
        let (here, there) = (Screens::default(), Screens::default());
        here.draw_as([1.4375, 1.607_142_9], true);
        let mut window = Shared {
            pointer: vec![
                Pointed::Moved([0.25, 0.1]),
                Pointed::Button(Button::Left, true),
            ],
            ratio: 1.6,
            paused: true,
            parts: SHOW,
            ..Shared::default()
        };
        window.pad.stick = [1, 255];
        let text = serde_json::to_string(&window.wish(&here)).unwrap();
        let mut game = Shared::default();
        game.follow(serde_json::from_str(&text).unwrap(), &there);
        assert_eq!((game.pad, game.ratio, game.parts), (window.pad, 1.6, SHOW));
        assert_eq!((game.pointer.len(), game.paused), (2, true));
        assert_eq!(there.drawn_as(), here.drawn_as());
        // What happened is told once, and what is not yet done is not forgotten by the next wish.
        let next = window.wish(&here);
        assert_eq!((next.pointer.len(), next.parts), (0, 0));
        game.follow(next, &there);
        assert_eq!((game.pointer.len(), game.parts), (2, SHOW));
        (game.chosen, game.skips) = (true, Some(0.5));
        window.hear(game.told());
        assert_eq!((window.chosen, window.skips), (true, Some(0.5)));
        assert!(!game.told().chosen);
    }

    #[test]
    fn a_finger_presses_when_it_is_lifted() {
        let options = Options {
            disc: PathBuf::new(),
            generated: PathBuf::new(),
            language: 0,
            interpret: false,
            log: false,
            original: false,
            wide: false,
            speed: false,
            user: None,
            clock: 0,
        };
        let (_, mut p) = player(&options, Kept::open(None).unwrap(), Vec::new());
        p.size = (800, 600);
        lock(&p.shared).hand = Where::AtTheMouse;
        let presses = |p: &mut Player| {
            let all = std::mem::take(&mut lock(&p.shared).pointer);
            all.iter()
                .filter(|e| matches!(e, Pointed::Button(Button::Left, true)))
                .count()
        };
        let button = |x, down| Event::PointerButton {
            x,
            y: 300.0,
            button: Button::Left,
            down,
        };
        let moved = |x| Event::PointerMoved { x, y: 300.0 };
        // Down: nothing yet; up: the press.
        p.event(&Event::Finger { down: true });
        p.event(&button(400.0, true));
        assert_eq!(presses(&mut p), 0);
        p.event(&moved(405.0));
        p.event(&button(405.0, false));
        p.event(&Event::Finger { down: false });
        assert_eq!(presses(&mut p), 1);
        // Moved far: none.
        p.event(&Event::Finger { down: true });
        p.event(&button(400.0, true));
        p.event(&moved(500.0));
        p.event(&button(500.0, false));
        p.event(&Event::Finger { down: false });
        assert_eq!(presses(&mut p), 0);
        // A second finger: none.
        p.event(&Event::Finger { down: true });
        p.event(&button(400.0, true));
        p.event(&Event::Finger { down: true });
        p.event(&Event::Finger { down: false });
        p.event(&button(400.0, false));
        p.event(&Event::Finger { down: false });
        assert_eq!(presses(&mut p), 0);
    }

    #[test]
    fn a_large_pointer_at_the_edge() {
        let (hand, window) = ([-20.0, -4.0, 64.0, 64.0], (800.0, 600.0));
        assert!(!cut(hand, [400.0, 300.0], window, 1.0));
        assert!(cut(hand, [10.0, 300.0], window, 1.0));
        assert!(cut(hand, [780.0, 300.0], window, 1.0));
        assert!(cut(hand, [400.0, 560.0], window, 1.0));
        // Small enough where the page has two pixels for one of its units.
        assert!(!cut(hand, [10.0, 300.0], window, 2.0));
    }

    #[test]
    fn no_more_than_wanted() {
        // Asked each millisecond, with a new picture 60 times a second.
        let shown = |most| {
            let (mut limit, begin) = (Limit::default(), Instant::now());
            let (mut made, mut taken, mut count) = (0, 0, 0);
            for ms in 0..10_000 {
                made = made.max(ms * 60 / 1000 + 1);
                if made > taken && limit.allows(most, begin + Duration::from_millis(ms)) {
                    (taken, count) = (made, count + 1);
                }
            }
            count
        };
        assert_eq!(
            (shown(None), shown(Some(120)), shown(Some(60))),
            (600, 600, 600)
        );
        assert!(
            (498..=502).contains(&shown(Some(50))),
            "{}",
            shown(Some(50))
        );
        assert!(
            (299..=302).contains(&shown(Some(30))),
            "{}",
            shown(Some(30))
        );
    }

    #[test]
    fn the_clock_gets_into_step() {
        // A display with 60 pictures a second, whose picture comes just when a field ends.
        let mut passed = 0.01;
        for _ in 0..600 {
            passed -= shift(passed);
        }
        assert!((passed - 0.5f64).abs() < 0.01, "{passed}");
        assert_eq!(shift(0.0), -0.012);
    }

    #[test]
    fn as_many_pixels_as_the_window() {
        let of = |window, ratio| {
            let [x, y] = filling(shown(window, ratio), ratio);
            let across = rc_gfx::WIDTH * ratio / wide::USUAL;
            [(x * across).round(), (y * LINES).round()]
        };
        for window in [
            (960, 720),
            (1001, 751),
            (1920, 1080),
            (2560, 1600),
            (3840, 1633),
        ] {
            let all = [window.0 as f32, window.1 as f32];
            assert_eq!(of(window, wide::within(all[0] / all[1])), all);
        }
        assert_eq!(of((1920, 1080), wide::USUAL), [1440.0, 1080.0]);
        // Not less than the console.
        assert_eq!(of((320, 240), wide::USUAL), [640.0, 448.0]);
    }

    #[test]
    fn pictures_are_not_left_out_for_nothing() {
        // Too slow whatever is left out: for a while it is every other one.
        let mut pace = (0, 0);
        let mut seen = Vec::new();
        for _ in 0..30 {
            pace = next_pace(pace.0, pace.1, 0.6, 0.97);
            seen.push(pace.0);
        }
        assert_eq!(seen[..5], [1, 2, 3, 1, 1]);
        assert!(seen.iter().filter(|s| **s == 1).count() > 22);
        // Enough as it is.
        assert_eq!(next_pace(Pace::MOST, 0, 0.97, 0.95), (Pace::MOST, 0));
    }

    #[test]
    fn pictures_are_left_out_and_come_back() {
        // Fast enough, whatever the work; too slow for other reasons than work.
        assert_eq!(next_skip(0, 1.0, 0.99), 0);
        assert_eq!(next_skip(0, 0.5, 0.3), 0);
        assert_eq!(next_skip(0, 0.6, 1.0), 1);
        assert_eq!(next_skip(1, 0.9, 1.0), 2);
        assert_eq!(next_skip(Pace::MOST, 0.5, 1.0), Pace::MOST);
        // Not back where it would be too slow again.
        assert_eq!(next_skip(1, 1.0, 0.6), 1);
        assert_eq!(next_skip(1, 1.0, 0.4), 0);
        assert_eq!(next_skip(3, 1.0, 0.6), 2);
    }
}
