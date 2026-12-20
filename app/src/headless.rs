// SPDX-License-Identifier: MIT
//! A run without a window, for trials: so many seconds of the console's time, as fast as it goes.

use crate::game::Patches;
use crate::pointer::Pointer;
use crate::sound::wav;
use rc_gfx::{Hand, Renderer, Screens};
use rc_hw::{button, Console, Pad};
use rc_platform::{wgpu, Button};
use rc_runtime::{Machine, CLOCK};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// A button that is held for a while: when, in cycles, and which.
#[derive(Clone)]
pub struct Press {
    at: u64,
    long: u64,
    buttons: u16,
    /// Which way the stick is pushed: right and up.
    stick: (i8, i8),
    /// Where the pointer goes, in parts of the picture.
    point: Option<[f32; 2]>,
    click: bool,
    /// Where it is dragged to, pressed.
    to: Option<[f32; 2]>,
}

/// How long a button is held, if the script does not say so.
const HELD: u64 = CLOCK / 5;

/// What the player does: `5:start 7.5:stick-left`, each a time in seconds and a button, or a way of the stick.
pub fn script(text: &str) -> Option<Vec<Press>> {
    let press = |word: &str| {
        let (at, name) = word.split_once(':')?;
        let at = at.parse::<f64>().ok().filter(|t| *t >= 0.0)?;
        let at = (at * CLOCK as f64) as u64;
        // The pointer, in a picture of 640 by 480.
        // `start*2.5`: held for so long.
        let (name, long) = match name.split_once('*') {
            Some((name, long)) => (name, (long.parse::<f64>().ok()? * CLOCK as f64) as u64),
            None => (name, HELD),
        };
        if let Some((what, places)) = name.split_once('@') {
            let n: Vec<f32> = places
                .split(',')
                .map(|n| n.parse().ok())
                .collect::<Option<_>>()?;
            let place = |n: &[f32]| [n[0] / 640.0, n[1] / 480.0];
            let (click, to) = match (what, n.len()) {
                ("move", 2) => (false, None),
                ("click", 2) => (true, None),
                ("drag", 4) => (true, Some(place(&n[2..]))),
                _ => return None,
            };
            return Some(Press {
                at,
                long,
                buttons: 0,
                stick: (0, 0),
                point: Some(place(&n)),
                click,
                to,
            });
        }
        let stick = match name {
            "stick-left" => (-100, 0),
            "stick-right" => (100, 0),
            "stick-up" => (0, 100),
            "stick-down" => (0, -100),
            _ => (0, 0),
        };
        let buttons = match name {
            _ if stick != (0, 0) => 0,
            "a" => button::A,
            "b" => button::B,
            "x" => button::X,
            "y" => button::Y,
            "z" => button::Z,
            "l" => button::L,
            "r" => button::R,
            "start" => button::START,
            "up" => button::UP,
            "down" => button::DOWN,
            "left" => button::LEFT,
            "right" => button::RIGHT,
            _ => return None,
        };
        Some(Press {
            at,
            long,
            buttons,
            stick,
            point: None,
            click: false,
            to: None,
        })
    };
    text.split_whitespace().map(press).collect()
}

/// Pictures to write: when, in cycles, and where to.
pub fn shots(text: &str) -> Option<Vec<(u64, PathBuf)>> {
    let shot = |word: &str| {
        let (at, path) = word.split_once(':')?;
        let at = at.parse::<f64>().ok().filter(|t| *t >= 0.0)?;
        Some(((at * CLOCK as f64) as u64, path.into()))
    };
    text.split_whitespace().map(shot).collect()
}

/// What draws in such a run, if pictures are wanted.
pub struct Camera {
    device: wgpu::Device,
    queue: wgpu::Queue,
    screens: Screens,
    shots: Vec<(u64, PathBuf)>,
    /// Draw every picture, not only what is looked at: to measure.
    all: bool,
    film: Option<Film>,
}

/// Every field from a time on, as files with numbers: to look for what flickers.
#[derive(Clone)]
pub struct Film {
    from: u64,
    left: u32,
    folder: PathBuf,
    /// The field that was written last, and how many were.
    last: u64,
    count: u32,
}

/// `12.5:60:folder`: from when, how many, where to.
pub fn film(text: &str) -> Option<Film> {
    let mut parts = text.splitn(3, ':');
    let from = parts.next()?.parse::<f64>().ok().filter(|t| *t >= 0.0)?;
    Some(Film {
        from: (from * CLOCK as f64) as u64,
        left: parts.next()?.parse().ok()?,
        folder: parts.next()?.into(),
        last: 0,
        count: 0,
    })
}

impl Camera {
    pub fn new(
        machine: &mut Machine<Console>,
        shots: Vec<(u64, PathBuf)>,
        all: bool,
        film: Option<Film>,
        scale: u32,
        smooth: bool,
    ) -> Result<Camera, String> {
        let (device, queue) = rc_platform::offscreen()?;
        let screens = Screens::default();
        let renderer = Renderer::new(
            device.clone(),
            queue.clone(),
            scale,
            smooth,
            screens.clone(),
            Hand::default(),
            Box::new(|work| work()),
        );
        machine.devices().gx.drawer = Some(Box::new(renderer));
        Ok(Camera {
            device,
            queue,
            screens,
            shots,
            all,
            film,
        })
    }

    /// Write the pictures whose time has come, as PPM.
    fn look(&mut self, machine: &mut Machine<Console>) -> Result<(), String> {
        let now = machine.now();
        // Drawing takes longer than all the rest: only what is looked at, and a little before.
        let filmed = self
            .film
            .as_ref()
            .is_some_and(|f| f.left > 0 && f.from < now + CLOCK / 4);
        let soon = filmed || self.shots.iter().any(|s| s.0 < now + CLOCK / 4);
        self.screens.ignore(!soon && !self.all);
        let field = machine.devices().fields();
        if let Some(f) = self
            .film
            .as_mut()
            .filter(|f| f.left > 0 && f.from <= now && f.last != field)
        {
            (f.last, f.left, f.count) = (field, f.left - 1, f.count + 1);
            let path = f.folder.join(format!("{:04}.ppm", f.count));
            self.shots.push((0, path));
        }
        while let Some(i) = self.shots.iter().position(|s| s.0 <= now) {
            let (_, path) = self.shots.remove(i);
            if let Some(d) = &mut machine.devices().gx.drawer {
                d.finish();
            }
            let Some(shown) = self.screens.take() else {
                eprintln!("{}: nothing is on the screen", path.display());
                continue;
            };
            let p = Renderer::pixels(&self.device, &self.queue, &shown)?;
            let mut file = format!("P6\n{} {}\n255\n", p.width, p.height).into_bytes();
            file.extend(
                p.rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|c| [c[0], c[1], c[2]]),
            );
            std::fs::write(&path, file).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(())
    }
}

pub fn pad(script: &[Press], now: u64) -> Pad {
    let held = script
        .iter()
        .filter(|p| (p.at..p.at + p.long).contains(&now));
    let mut pad = Pad::default();
    for p in held {
        pad.buttons |= p.buttons;
        pad.stick[0] = pad.stick[0].saturating_add_signed(p.stick.0);
        pad.stick[1] = pad.stick[1].saturating_add_signed(p.stick.1);
    }
    pad
}

/// What the script's pointer does between two times.
pub fn point(script: &[Press], from: u64, to: u64, pointer: &mut Pointer) {
    for p in script {
        let Some(at) = p.point else { continue };
        if (from..to).contains(&p.at) {
            pointer.moved(at);
            if p.click {
                pointer.button(Button::Left, true);
            }
        }
        if let Some(end) = p.to.filter(|_| (p.at..p.at + p.long).contains(&from)) {
            let much = (to - p.at) as f32 / p.long as f32;
            let on = |i: usize| at[i] + (end[i] - at[i]) * much.min(1.0);
            pointer.moved([on(0), on(1)]);
        }
        if p.click && (from..to).contains(&(p.at + p.long)) {
            pointer.button(Button::Left, false);
        }
    }
}

pub fn run(
    machine: &mut Machine<Console>,
    patches: &Patches,
    seconds: f64,
    script: &[Press],
    mut camera: Option<Camera>,
    sound: Option<&Path>,
) -> Result<(), String> {
    let began = Instant::now();
    let (mut heard, mut rate) = (Vec::new(), 0);
    let mut left = (seconds * CLOCK as f64) as u64;
    while left > 0 {
        // (Four times in a field: none is missed.)
        let part = left.min(CLOCK / 240);
        let now = machine.now();
        let pad = pad(script, now);
        if let Some(p) = &patches.pointer {
            point(script, now, now + part, &mut p.borrow_mut());
        }
        machine
            .devices()
            .set_pads([Some(patches.pad(now, pad)), None, None, None]);
        if let Err(fault) = machine.run(part) {
            report(machine, began);
            return Err(format!("{fault}{}", registers(machine)));
        }
        left -= part;
        // (Taken in any case, or it would be kept for nothing.)
        let (samples, now) = machine.devices().take_sound();
        if sound.is_some() {
            heard.extend(samples);
            rate = now;
        }
        if let Some(c) = &mut camera {
            c.look(machine)?;
        }
    }
    if let Some(path) = sound {
        std::fs::write(path, wav(&heard, rate)).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    report(machine, began);
    Ok(())
}

fn report(machine: &mut Machine<Console>, began: Instant) {
    let guest = machine.now() as f64 / CLOCK as f64;
    let host = began.elapsed().as_secs_f64();
    let pc = machine.cpu().pc;
    let console = machine.devices();
    let c = console.gx.counts;
    eprintln!("{guest:.2} s of the console in {host:.2} s, now at {pc:#010x}");
    eprintln!(
        "{} fields, {} pictures shown, {} copied, {} draws with {} vertices",
        console.fields(),
        c.shown,
        c.copied,
        c.draws,
        c.vertices
    );
    eprintln!("graphics commands: {}", console.gx.state());
    eprintln!("on the screen: {:?}", console.picture());
}

/// The state, and who called whom, as far as the stack says.
fn registers(machine: &mut Machine<Console>) -> String {
    use std::fmt::Write;
    let cpu = machine.cpu();
    let mut out = format!(
        "\npc {:08x} lr {:08x} ctr {:08x} msr {:08x}",
        cpu.pc, cpu.lr, cpu.ctr, cpu.msr
    );
    for (i, r) in cpu.gpr.iter().enumerate() {
        let gap = if i % 8 == 0 { '\n' } else { ' ' };
        let _ = write!(out, "{gap}{r:08x}");
    }
    let mut frame = cpu.gpr[1];
    out.push_str("\ncalled from");
    for _ in 0..12 {
        frame = machine.ram().word(rc_runtime::physical(frame));
        if frame < 0x8000_0000 {
            break;
        }
        let _ = write!(
            out,
            " {:08x}",
            machine.ram().word(rc_runtime::physical(frame + 4))
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_is_read() {
        let s = script("1:a 1.1:start").unwrap();
        assert_eq!(pad(&s, 0).buttons, 0);
        assert_eq!(pad(&s, CLOCK + CLOCK / 20).buttons, button::A);
        assert_eq!(
            pad(&s, CLOCK + CLOCK / 8).buttons,
            button::A | button::START
        );
        let s = script("1:stick-left 1:stick-up").unwrap();
        assert_eq!(pad(&s, CLOCK).stick, [28, 228]);
        assert!(script("1:nothing").is_none());
        assert!(script("-1:a").is_none());
    }
}
