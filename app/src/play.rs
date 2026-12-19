// SPDX-License-Identifier: MIT
//! The game in a window. It runs on a thread of its own at the console's speed; the window shows its last
//! picture and tells it what the player does.

use crate::game::{self, Options};
use crate::pad::Input;
use crate::present::Present;
use rc_hw::{Pad, Picture};
use rc_platform::{Event, Frame, Gpu, Next, Stage, Window, WindowOptions};
use rc_runtime::{physical, CLOCK};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// What the two threads share.
#[derive(Default)]
struct Shared {
    /// The last picture the window has not taken yet.
    picture: Option<(Picture, Vec<u8>)>,
    pad: Pad,
    quit: bool,
    /// The game has ended, and why.
    ended: Option<String>,
}

fn lock(s: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    // (What is shared is whole at any time, whatever thread has panicked.)
    s.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn run(options: &Options, fullscreen: bool) -> Result<(), String> {
    let shared = Arc::new(Mutex::new(Shared::default()));
    let game = {
        let (options, shared) = (options.clone(), shared.clone());
        std::thread::spawn(move || {
            let ended = game(&options, &shared).err();
            lock(&shared).ended = Some(ended.unwrap_or_default());
        })
    };
    let window = WindowOptions {
        title: "Pkmn Channel".into(),
        width: 960,
        height: 720,
        fullscreen,
    };
    let mut stage = Player {
        shared: shared.clone(),
        input: Input::default(),
        present: None,
    };
    let shown = rc_platform::run(&window, &mut stage);
    lock(&shared).quit = true;
    let whole = game.join().is_ok();
    let ended = lock(&shared).ended.take();
    shown?;
    match ended {
        _ if !whole => Err("the game's thread has ended".into()),
        Some(e) if !e.is_empty() => Err(e),
        _ => Ok(()),
    }
}

/// The game's thread.
fn game(options: &Options, shared: &Mutex<Shared>) -> Result<(), String> {
    let mut machine = game::start(options).map_err(|e| e.to_string())?;
    // A quarter of a field: so often the player is asked.
    const PART: u64 = CLOCK / 240;
    let mut fields = 0;
    let mut began = Instant::now();
    loop {
        {
            let s = lock(shared);
            if s.quit {
                return Ok(());
            }
            machine.devices().set_pads([Some(s.pad), None, None, None]);
        }
        machine.run(PART).map_err(|e| e.to_string())?;
        if machine.devices().fields() != fields {
            fields = machine.devices().fields();
            if let Some(p) = machine.devices().picture() {
                let mut bytes = vec![0; (p.stride * p.height) as usize];
                machine.ram().read(physical(p.address), &mut bytes);
                lock(shared).picture = Some((p, bytes));
            }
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
}

struct Player {
    shared: Arc<Mutex<Shared>>,
    input: Input,
    present: Option<Present>,
}

impl Stage for Player {
    fn enter(&mut self, _: &mut Window, gpu: &Gpu) {
        self.present = Some(Present::new(gpu));
    }

    fn event(&mut self, event: &Event) {
        self.input.event(event);
    }

    fn frame(&mut self, _: &mut Window, frame: &mut Frame<'_>) -> Next {
        let picture = {
            let mut s = lock(&self.shared);
            if s.ended.is_some() {
                return Next::Quit;
            }
            s.pad = self.input.pad();
            s.picture.take()
        };
        let present = self.present.as_mut().expect("made in `enter`");
        if let Some((about, bytes)) = picture {
            present.take(frame.gpu, about, &bytes);
        }
        present.draw(frame.gpu, &frame.view, frame.size);
        Next::Stay
    }
}
