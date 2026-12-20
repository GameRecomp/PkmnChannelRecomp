// SPDX-License-Identifier: MIT
//! A browser's page as the window. The program runs in a worker of it, on a canvas the page has given away, which wgpu draws
//! on with WebGL2.
//!
//! The page drives it (web/site/window.js): [`run`] only sets the stage up; then [`rc_turn`] is called for each picture and
//! [`rc_event`] for what the player does. What the program wants of the page is in `rcHost`, an object of the worker's.

use crate::{
    Button, Event, Frame, GamepadAxis, GamepadButton, Gpu, Key, Modifiers, Next, PointerPicture,
    Stage, WindowOptions,
};
use std::cell::RefCell;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = rcHost)]
    fn title(text: &str);
    #[wasm_bindgen(js_namespace = rcHost)]
    fn fullscreen(on: bool);
    /// Whether the pointer is shown over the canvas.
    #[wasm_bindgen(js_namespace = rcHost)]
    fn pointer(on: bool);
    /// What it looks like, each pixel one of the page's units; of no size: as it is elsewhere.
    #[wasm_bindgen(js_namespace = rcHost)]
    fn shape(rgba: &[u8], width: u32, height: u32, x: i32, y: i32);
    #[wasm_bindgen(js_namespace = rcHost)]
    fn rumble(on: bool);
    /// Sound of so many pairs of samples a second, asked for by `rc_sound`; 0: none.
    #[wasm_bindgen(js_namespace = rcHost, js_name = sound)]
    fn wants_sound(rate: u32);
    /// For the other worker: only a view, to be copied.
    #[wasm_bindgen(js_namespace = rcHost)]
    fn draw(orders: &[u32]);
    #[wasm_bindgen(js_namespace = rcHost)]
    fn say(text: &str);
    /// The player's languages, with commas.
    #[wasm_bindgen(js_namespace = rcHost)]
    fn languages() -> String;
    /// A file the program keeps, or nothing.
    #[wasm_bindgen(js_namespace = rcHost)]
    fn load(name: &str) -> Option<Vec<u8>>;
    /// False: it could not be kept.
    #[wasm_bindgen(js_namespace = rcHost)]
    fn keep(name: &str, data: &[u8]) -> bool;
    #[wasm_bindgen(js_namespace = rcHost)]
    fn canvas() -> web_sys::OffscreenCanvas;
}

pub fn log(text: &str) {
    say(text);
}

pub mod store {
    /// One of the program's files; none if there is none yet.
    pub fn read(name: &str) -> Option<Vec<u8>> {
        super::load(name)
    }

    pub fn write(name: &str, data: &[u8]) -> Result<(), String> {
        let kept = super::keep(name, data);
        kept.then_some(())
            .ok_or_else(|| format!("{name}: the browser does not keep it"))
    }
}

/// What a stage may change about the window it is shown in: the page does it.
pub struct Window {
    density: f32,
    fullscreen: bool,
    rumbles: bool,
}

impl Window {
    pub fn set_title(&mut self, text: &str) {
        title(text);
    }

    pub fn fullscreen(&self) -> bool {
        self.fullscreen
    }

    /// (The page asks for it with the player's next click: a browser wants one.)
    pub fn set_fullscreen(&mut self, on: bool) {
        self.fullscreen = on;
        fullscreen(on);
    }

    pub fn show_pointer(&self, on: bool) {
        pointer(on);
    }

    pub fn density(&self) -> f32 {
        self.density
    }

    pub fn set_pointer(
        &mut self,
        picture: &PointerPicture,
        _fine: Option<&PointerPicture>,
    ) -> Result<(), String> {
        /// Browsers take none that is larger.
        const MOST: u32 = 128;
        if picture.width > MOST || picture.height > MOST {
            return Err("too large for a browser".into());
        }
        let [x, y] = picture.hot;
        shape(&picture.rgba, picture.width, picture.height, x, y);
        Ok(())
    }

    pub fn usual_pointer(&mut self) {
        shape(&[], 0, 0, 0, 0);
    }

    pub fn rumble(&mut self, on: bool) {
        if on || self.rumbles {
            self.rumbles = on;
            rumble(on);
        }
    }

    /// (The page has the player's file before the window is there.)
    pub fn choose_file(&self, _name: &str, _ends: &[&str]) {}
}

/// Play what `source` gives, at `rate` pairs of samples a second, until the result is dropped. (It needs no window.)
pub fn sound(rate: u32, source: fn(&mut [f32])) -> Audio {
    SOUND.set(Some(source));
    wants_sound(rate);
    Audio(())
}

/// Give away what the worker with the canvas is to draw.
pub fn orders(all: &[u32]) {
    draw(all);
}

/// Sound that plays for as long as this is kept.
pub struct Audio(());

impl Drop for Audio {
    fn drop(&mut self) {
        SOUND.set(None);
        wants_sound(0);
    }
}

pub fn languages_of_the_player() -> Vec<String> {
    let all = languages();
    let short = |l: &str| l.split('-').next().unwrap_or(l).to_lowercase();
    all.split(',').map(short).collect()
}

/// Seconds since 1970 by the player's clock on the wall.
pub fn local_time() -> Option<i64> {
    let now = js_sys::Date::new_0();
    let local = now.get_time() - now.get_timezone_offset() * 60_000.0;
    Some((local / 1000.0) as i64)
}

pub fn message(_title: &str, text: &str) {
    say(text);
}

struct Shown {
    stage: Box<dyn Stage>,
    window: Window,
    gpu: Gpu,
    size: (u32, u32),
}

type Source = fn(&mut [f32]);

thread_local! {
    static SOUND: RefCell<Option<Source>> = const { RefCell::new(None) };
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
    /// What came from the page since the last turn.
    static CAME: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
}

/// Show `stage` on the page's canvas: the page's turns go on with it.
pub fn run(options: &WindowOptions, mut stage: Box<dyn Stage>) -> Result<(), String> {
    let canvas = canvas();
    let size = (canvas.width().max(1), canvas.height().max(1));
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::GL,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let surface = instance
        .create_surface(wgpu::SurfaceTarget::OffscreenCanvas(canvas))
        .map_err(|e| format!("the canvas: {e}"))?;
    let gpu = Gpu::on(&instance, surface, size)?;
    title(&options.title);
    let mut window = Window {
        density: 1.0,
        fullscreen: false,
        rumbles: false,
    };
    stage.enter(&mut window, &gpu);
    let (width, height) = gpu.size();
    stage.event(&Event::Resized { width, height });
    let shown = Shown {
        stage,
        window,
        gpu,
        size,
    };
    SHOWN.set(Some(shown));
    Ok(())
}

/// What came since the last one, and a picture if there is a new one. False: it is over.
#[wasm_bindgen]
pub fn rc_turn() -> bool {
    let events = CAME.take();
    SHOWN.with_borrow_mut(|shown| {
        let Some(s) = shown else { return false };
        for e in &events {
            match e {
                Event::Resized { width, height } => s.size = ((*width).max(1), (*height).max(1)),
                e => s.stage.event(e),
            }
        }
        if s.size != s.gpu.size() {
            s.gpu.resize(s.size);
            let (width, height) = s.gpu.size();
            s.stage.event(&Event::Resized { width, height });
        }
        if !s.stage.ready() {
            return true;
        }
        s.gpu.wait(s.stage.waits());
        let picture = match s.gpu.acquire() {
            Ok(Some(p)) => p,
            Ok(None) => return true,
            Err(e) => {
                say(&format!("[window] {e}"));
                *shown = None;
                return false;
            }
        };
        let mut frame = Frame {
            gpu: &s.gpu,
            view: picture.texture.create_view(&Default::default()),
            size: s.gpu.size(),
        };
        let next = s.stage.frame(&mut s.window, &mut frame);
        s.gpu.queue.present(picture);
        if next == Next::Quit {
            *shown = None;
            return false;
        }
        true
    })
}

/// So many numbers of sound, left and right in turn.
#[wasm_bindgen]
pub fn rc_sound(count: usize) -> Vec<f32> {
    let mut out = vec![0.0; count];
    if let Some(source) = SOUND.with_borrow(|s| *s) {
        source(&mut out);
    }
    out
}

/// A browser's standard gamepad, by its buttons' numbers.
const PADS: [Option<GamepadButton>; 16] = {
    use GamepadButton as G;
    [
        Some(G::South),
        Some(G::East),
        Some(G::West),
        Some(G::North),
        Some(G::LeftShoulder),
        Some(G::RightShoulder),
        // (The triggers are axes.)
        None,
        None,
        Some(G::Back),
        Some(G::Start),
        Some(G::LeftStick),
        Some(G::RightStick),
        Some(G::Up),
        Some(G::Down),
        Some(G::Left),
        Some(G::Right),
    ]
};

const AXES: [GamepadAxis; 6] = [
    GamepadAxis::LeftX,
    GamepadAxis::LeftY,
    GamepadAxis::RightX,
    GamepadAxis::RightY,
    GamepadAxis::LeftTrigger,
    GamepadAxis::RightTrigger,
];

/// What the player did, for the next turn:
///
/// | kind | what |
/// |---|---|
/// | 0 | the canvas' size: `a`, `b` in pixels, of which `c` are one of the page's units |
/// | 1 | the page has the keyboard: `a` |
/// | 2 | a key: `a` its place (USB's number), `b` down, `c` again, `d` with 1 shift, 2 ctrl, 4 alt, 8 meta |
/// | 3, 4 | the pointer to `a`, `b`; there its button `c` (the browser's number), `d` down |
/// | 5 | the pointer is gone |
/// | 6 | a finger more, or less: `a` |
/// | 7 | a gamepad's button `a`, `b` down |
/// | 8 | a gamepad's axis `a`, as far as `b` |
/// | 9 | the whole screen, or back |
#[wasm_bindgen]
pub fn rc_event(kind: u32, a: f32, b: f32, c: f32, d: f32) {
    let on = |v: f32| v != 0.0;
    let event = match kind {
        0 => {
            SHOWN.with_borrow_mut(|s| {
                if let Some(s) = s {
                    s.window.density = c.max(0.1);
                }
            });
            Event::Resized {
                width: a as u32,
                height: b as u32,
            }
        }
        1 => Event::Focus(on(a)),
        2 => {
            let m = d as u32;
            Event::Key {
                key: Key(a as u16),
                down: on(b),
                repeat: on(c),
                modifiers: Modifiers {
                    shift: m & 1 != 0,
                    ctrl: m & 2 != 0,
                    alt: m & 4 != 0,
                    gui: m & 8 != 0,
                },
            }
        }
        3 => Event::PointerMoved { x: a, y: b },
        4 => Event::PointerButton {
            x: a,
            y: b,
            button: match c as u32 {
                0 => Button::Left,
                1 => Button::Middle,
                2 => Button::Right,
                _ => return,
            },
            down: on(d),
        },
        5 => Event::PointerLeft,
        6 => Event::Finger { down: on(a) },
        7 => match PADS.get(a as usize) {
            Some(&Some(button)) => Event::GamepadButton {
                pad: 0,
                button,
                down: on(b),
            },
            _ => return,
        },
        8 => match AXES.get(a as usize) {
            Some(&axis) => Event::GamepadAxis {
                pad: 0,
                axis,
                value: b,
            },
            None => return,
        },
        9 => Event::Fullscreen,
        _ => return,
    };
    CAME.with_borrow_mut(|c| c.push(event));
}
