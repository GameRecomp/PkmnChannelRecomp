// SPDX-License-Identifier: MIT
//! A run without a window, for trials: so many seconds of the console's time, as fast as it goes.

use crate::game::{keep, Patches};
use crate::pointer::Pointer;
use crate::sound::wav;
use rc_gfx::{Hand, Renderer, Screens};
use rc_hw::{button, Console, Pad};
use rc_platform::{wgpu, Button};
use rc_runtime::{Machine, CLOCK};
use std::io::BufRead;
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
    /// The game's hand in the pictures.
    pub hand: Hand,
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
        scale: [f32; 2],
        smooth: bool,
        wider: f32,
    ) -> Result<Camera, String> {
        let (device, queue) = rc_platform::offscreen()?;
        let hand = Hand::default();
        let screens = Screens::default();
        screens.widen(wider);
        let renderer = Renderer::new(
            device.clone(),
            queue.clone(),
            scale,
            smooth,
            screens.clone(),
            hand.clone(),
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
            hand,
        })
    }

    /// So many pictures are left out after each, as where the GPU is too slow for all.
    pub fn leave_out(&self, pictures: u32) {
        self.screens.skip(pictures);
    }

    /// Edges are made smooth.
    pub fn antialiasing(&self, on: bool) {
        self.screens.refine(true, on);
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

/// A run without a window, as far as it has come.
pub struct Run<'a> {
    pub machine: &'a mut Machine<Console>,
    pub patches: &'a Patches,
    pub script: Vec<Press>,
    pub camera: Option<Camera>,
    /// What was heard, if it is wanted, and how many pairs of samples a second.
    pub heard: Option<Vec<i16>>,
    pub rate: u32,
    /// The picture's ratio, where the game can do that.
    ratio: f32,
    began: Instant,
}

impl<'a> Run<'a> {
    pub fn new(
        machine: &'a mut Machine<Console>,
        patches: &'a Patches,
        script: Vec<Press>,
        camera: Option<Camera>,
        sound: bool,
        ratio: f32,
    ) -> Run<'a> {
        Run {
            machine,
            patches,
            script,
            camera,
            heard: sound.then(Vec::new),
            rate: 0,
            ratio,
            began: Instant::now(),
        }
    }

    /// So many seconds of the console's time.
    pub fn go(&mut self, seconds: f64) -> Result<(), String> {
        let machine = &mut *self.machine;
        let mut left = (seconds * CLOCK as f64) as u64;
        while left > 0 {
            // (Four times in a field: none is missed.)
            let part = left.min(CLOCK / 240);
            let now = machine.now();
            if let Some(c) = &self.camera {
                c.screens.widen(self.patches.widen(self.ratio, now));
            }
            let pad = pad(&self.script, now);
            if let Some(p) = &self.patches.pointer {
                point(&self.script, now, now + part, &mut p.borrow_mut());
            }
            let pad = self.patches.pad(now, pad);
            machine.devices().set_pads([Some(pad), None, None, None]);
            if let Err(fault) = machine.run(part) {
                report(machine, self.began);
                return Err(format!("{fault}{}", registers(machine)));
            }
            left -= part;
            // (Taken in any case, or it would be kept for nothing.)
            let (samples, now) = machine.devices().take_sound();
            if let Some(heard) = &mut self.heard {
                heard.extend(samples);
                self.rate = now;
            }
            if let Some(c) = &mut self.camera {
                c.look(machine)?;
            }
        }
        Ok(())
    }

    /// Played step by step: each line of `lines` has what is pressed from now on, how many seconds then pass, and where
    /// a picture of the end goes: `click@320,240 2.5 a.ppm`. `end` is the last one. The card is kept after each in `user`.
    /// What was played is given back as a script for `--input`.
    pub fn steps(&mut self, lines: impl BufRead, user: Option<&Path>) -> Result<String, String> {
        let mut played = String::new();
        for line in lines.lines() {
            let line = line.map_err(|e| e.to_string())?;
            if line.trim() == "end" {
                break;
            }
            let now = self.machine.now();
            // (Rounded up, as it is written: what is in the past is not pressed.)
            let at = (now as f64 / CLOCK as f64 * 1000.0).ceil() / 1000.0;
            let Some((presses, seconds, picture)) = step(&line, at) else {
                eprintln!("[step] not understood: {line}");
                continue;
            };
            self.script = script(&presses).expect("`step` has looked");
            played.push_str(&presses);
            if let (Some(path), Some(c)) = (picture, &mut self.camera) {
                let end = now + (seconds * CLOCK as f64) as u64;
                c.shots.push((end, path));
            }
            let before = self.machine.devices().gx.seldom.clone();
            self.go(seconds)?;
            keep(self.machine, user)?;
            let at = self.machine.now() as f64 / CLOCK as f64;
            // What this step alone used of it.
            let mut seldom = self.machine.devices().gx.seldom.clone();
            seldom.retain(|what, n| {
                *n -= before.get(what).copied().unwrap_or(0);
                *n > 0
            });
            eprintln!("[step] {at:.2} s {seldom:?}");
        }
        Ok(played)
    }

    pub fn end(&mut self, sound: Option<&Path>) -> Result<(), String> {
        if let (Some(path), Some(heard)) = (sound, &self.heard) {
            std::fs::write(path, wav(heard, self.rate))
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
        report(self.machine, self.began);
        Ok(())
    }
}

/// A line of [`Run::steps`] at this time: the script, the seconds, the picture.
fn step(line: &str, at: f64) -> Option<(String, f64, Option<PathBuf>)> {
    let mut presses = String::new();
    let mut words = line.split_whitespace();
    let seconds = loop {
        let word = words.next()?;
        match word.parse::<f64>() {
            Ok(s) => break s,
            Err(_) => presses.push_str(&format!("{at:.3}:{word} ")),
        }
    };
    let picture = words.next().map(PathBuf::from);
    let whole = words.next().is_none() && (0.0..=3600.0).contains(&seconds);
    (whole && script(&presses).is_some()).then_some((presses, seconds, picture))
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
    if !console.gx.seldom.is_empty() {
        eprintln!("seldom used: {:?}", console.gx.seldom);
    }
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

    #[test]
    fn a_step_is_read() {
        let (presses, seconds, picture) = step("a*0.5 click@3,4 2.5 b.ppm", 7.0).unwrap();
        assert_eq!(presses, "7.000:a*0.5 7.000:click@3,4 ");
        assert_eq!((seconds, picture), (2.5, Some("b.ppm".into())));
        assert!(step("1", 0.0).is_some());
        assert!(step("a", 0.0).is_none() && step("what 1", 0.0).is_none());
    }
}
