// SPDX-License-Identifier: MIT
//! The game in a window. It runs on a thread of its own at the console's speed; the window shows its last
//! picture and tells it what the player does.

use crate::cursor;
use crate::first::First;
use crate::game::{self, Options, Wrong};
use crate::headless::{pad, point, Press};
use crate::menu::{Done, Menu};
use crate::overlay::{self, Overlay, Scene};
use crate::own::Wanted;
use crate::pad::Input;
use crate::present::{part, Present};
use crate::settings::{Aspect, Background, Kept, Settings, FINEST};
use crate::sound;
use crate::wide;
use rc_gfx::{Hand, Renderer, Screens, Shape};
use rc_hw::Pad;
use rc_platform::{
    Audio, Button, Event, Frame, GamepadButton, Gpu, Key, Next, Stage, Window, WindowOptions,
};
use rc_runtime::CLOCK;
use std::path::Path;
use std::sync::atomic::Ordering;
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
    /// The game's own settings, as the player wants them; none before they are known.
    own: Option<Wanted>,
    /// The settings were chosen in the game's options.
    chosen: bool,
    /// Those options are shown: the language can be changed.
    title: bool,
    /// The controller's motor turns.
    rumbles: bool,
    /// The game stands still: for the menu, or as nobody looks.
    paused: bool,
    /// But goes on for so many of its parts, to show what was changed.
    parts: u32,
    /// In percent of the console's, and pictures a second.
    speed: Option<(u32, u32)>,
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
    /// What it did is no longer meant for the game.
    Forgotten,
}

fn lock(s: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    // (What is shared is whole at any time, whatever thread has panicked.)
    s.lock().unwrap_or_else(PoisonError::into_inner)
}

/// So many of the game's parts show what was changed: the picture that was begun, and the next one on the screen.
const SHOW: u32 = 24;

/// `disc`: whether the options' image can be played, or what is wrong.
pub fn run(
    options: &Options,
    settings: Kept,
    script: Vec<Press>,
    disc: Result<(), Wrong>,
) -> Result<(), String> {
    let now = &settings.now;
    let size = if now.aspect == Aspect::Wide {
        (1280, 720)
    } else {
        (960, 720)
    };
    let shared = Arc::new(Mutex::new(Shared {
        wide: now.wide(size),
        ..Shared::default()
    }));
    let window = WindowOptions {
        title: "Pkmn Channel".into(),
        width: size.0,
        height: size.1,
        fullscreen: now.fullscreen,
    };
    let mut stage = Player {
        options: options.clone(),
        finest: FINEST,
        fitting: 1,
        used: now.clone(),
        input: Input::new(now),
        settings,
        menu: None,
        overlay: None,
        speed: None,
        fullscreen: false,
        changed: false,
        away: false,
        script,
        shared: shared.clone(),
        screens: Screens::default(),
        size,
        language: options.language,
        fingers: 0,
        hand: Hand::default(),
        pointer: Look::Usual,
        usual: None,
        present: None,
        audio: None,
        game: None,
    };
    // (From the first sound on: the window may never tell that it has the keyboard.)
    sound::VOLUME.store(stage.settings.now.volume, Ordering::Relaxed);
    // (So there is a file for who looks for one.)
    stage.settings.write();
    let begin = |player: &mut Player, disc: &Path| {
        // (What was found, or named, is found or named again.)
        if player.options.disc != disc {
            player.options.disc = disc.to_owned();
            player.chosen(disc);
        }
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
    let mut speed = Speed::default();
    loop {
        {
            let mut s = lock(shared);
            if s.quit {
                break;
            }
            screens.widen(patches.widen(s.wide, machine.now()));
            if let Some(own) = &patches.own {
                let mut own = own.borrow_mut();
                own.wanted = s.own;
                s.chosen |= std::mem::take(&mut own.chosen);
                s.title = own.here;
            }
            s.rumbles = machine.devices().rumbles();
            let paused = s.paused;
            if paused && s.parts == 0 {
                drop(s);
                std::thread::sleep(Duration::from_millis(5));
                // (No time has passed, and none was lost.)
                let at = Duration::from_secs_f64(machine.now() as f64 / CLOCK as f64);
                began = Instant::now().checked_sub(at).unwrap_or(began);
                speed = Speed::since(machine.now(), machine.devices().gx.counts.shown);
                continue;
            }
            s.parts = s.parts.saturating_sub(1);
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
                        Pointed::Forgotten => p.forget(),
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
        if !lock(shared).paused {
            sound::put(&samples, rate);
        }
        // (Once a second, for a save is many pages.)
        if machine.now() >= keep_at {
            keep_at = machine.now() + CLOCK;
            game::keep(&mut machine, options.user.as_deref())?;
        }
        let shown = machine.devices().gx.counts.shown;
        if let Some(now) = speed.tell(machine.now(), shown, worked.elapsed(), options.speed) {
            lock(shared).speed = Some(now);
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
            eprintln!(
                "[speed] {speed:.0} % of the console's, {shown:.0} pictures a second, {:.0} % of the time is work",
                self.worked.as_secs_f64() / passed * 100.0
            );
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

struct Player {
    options: Options,
    settings: Kept,
    /// What of them the program has done already.
    used: Settings,
    /// Pixels drawn for one of the console's each way: what fits the GPU, and the most it can do.
    fitting: u32,
    finest: u32,
    menu: Option<Menu>,
    overlay: Option<Overlay>,
    /// The number of the language.
    language: u8,
    /// How fast it went when that was drawn last.
    speed: Option<(u32, u32)>,
    /// The window is to be as the settings say.
    fullscreen: bool,
    /// What is drawn over the picture is another.
    changed: bool,
    /// Another window has the keyboard.
    away: bool,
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
        self.overlay = Some(Overlay::new(gpu));
        // (A wide picture has 854 pixels from side to side for the console's 640.)
        let most = gpu.device.limits().max_texture_dimension_2d / 854;
        self.finest = most.clamp(1, FINEST);
        self.fitting = if gpu.slow { 1 } else { 2 };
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
        let script = std::mem::take(&mut self.script);
        let (hand, screens) = (self.hand.clone(), self.screens.clone());
        self.game = Some(std::thread::spawn(move || {
            let ended = game(&options, &shared, renderer, &script, hand, &screens).err();
            lock(&shared).ended = Some(ended.unwrap_or_default());
        }));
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
                let aspect = if self.settings.now.wide(self.size) {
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
            // (Three are the mouse's buttons.)
            Event::Finger { down: true } if self.fingers == 3 => return self.open(),
            _ => {}
        }
        self.input.event(event);
        // Where the picture is in the window: in its middle, with bars beside or above it.
        let place = |x: f32, y: f32| {
            let [w, h] = part(self.size, self.ratio());
            let (x, y) = (x / self.size.0.max(1) as f32, y / self.size.1.max(1) as f32);
            Pointed::Moved([(x - 0.5) / w + 0.5, (y - 0.5) / h + 0.5])
        };
        let mut s = lock(&self.shared);
        match *event {
            Event::PointerMoved { .. } | Event::PointerButton { .. }
                if !self.settings.now.mouse => {}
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
        let chosen = std::mem::take(&mut lock(&self.shared).chosen);
        if chosen && self.menu.is_none() {
            self.open();
        }
        let mut s = lock(&self.shared);
        // (Here, as this is asked all the time.)
        s.pad = self.input.pad();
        let over = std::mem::take(&mut self.changed)
            || self.settings.now.show_speed && s.speed != self.speed;
        over || self.screens.is_new() || s.ended.is_some()
    }

    fn frame(&mut self, window: &mut Window, frame: &mut Frame<'_>) -> Next {
        let (hand, title, rumbles) = {
            let s = lock(&self.shared);
            if s.ended.is_some() || s.quit {
                return Next::Quit;
            }
            self.speed = s.speed;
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
        let scene = Scene {
            menu: self.menu.as_ref(),
            settings: &self.settings.now,
            language: self.language,
            speed: self.speed.filter(|_| self.settings.now.show_speed),
            wide: self.settings.now.wide(self.size),
            title,
        };
        let overlay = self.overlay.as_mut().expect("made in `enter`");
        if scene.menu.is_some() || scene.speed.is_some() {
            overlay.draw(frame, &scene);
        }
        Next::Stay
    }
}

impl Player {
    fn scale(&self) -> u32 {
        match self.settings.now.resolution {
            0 => self.fitting,
            n => n.min(self.finest),
        }
    }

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
        self.screens.draw_as(self.scale(), now.smooth_textures);
        self.input.set(&now);
        if now.fullscreen != self.used.fullscreen {
            self.fullscreen = true;
        }
        // (What the command line says stays until it is changed.)
        if now.language != self.used.language {
            self.language = now.language();
        }
        let wide = now.wide(self.size);
        let picture = |s: &Settings| (s.resolution, s.smooth_textures);
        let mut s = lock(&self.shared);
        let other = s.wide != wide || picture(&now) != picture(&self.used);
        s.wide = wide;
        s.own = Some(Wanted {
            rumble: now.rumble,
            surround: now.surround,
            language: self.language,
        });
        s.paused = self.menu.is_some() || self.away && now.background == Background::Paused;
        if other {
            s.parts = SHOW;
        }
        if !now.mouse {
            s.pointer.push(Pointed::Left);
        }
        drop(s);
        self.used = now;
        self.changed = true;
    }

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
