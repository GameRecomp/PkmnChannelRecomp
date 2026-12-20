// SPDX-License-Identifier: MIT
//! Pkmn Channel from the player's own disc.

mod cursor;
mod game;
mod headless;
mod pad;
mod play;
mod pointer;
mod present;
mod skip;
mod sound;

use game::{Options, LANGUAGES};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
usage: pkmnchannel [options] <disc image>

  --language <en|de|fr|es|it>  the console's language (the system's; without a window: en)
  --clock <date and time>      what the console's clock says at the start, as 2004-07-01T12:30
                               (the system's time; without a window: that day at noon)
  --fullscreen                 (F11 and Alt+Enter switch it)
  --headless <seconds>         run without a window for so many seconds of the console's time
  --input <script>             the player in trials, as '5:start 7.5:a 9:click@320,240 12:start*2.5 15:drag@320,240,420,240'
  --screenshot <list>          pictures of such a run, as '5:a.ppm 7.5:b.ppm'
  --steps                      then play on by lines of the input, as 'click@320,240 2.5 a.ppm'
  --draw                       draw every picture of such a run, to measure
  --sound <file>               the sound of such a run as a WAV file
  --film <from:count:folder>   pictures of such a run one after the other, as '12.5:60:target/film'
  --scale <n>                  draw n times as many pixels each way (in the window 2 with a GPU, else 1)
  --interpret                  do not use translated code (slow, for trials)
  --original                   textures as the console reads them: they twinkle where they are small
  --speed                      tell every two seconds how fast it goes (in the window)
  --log                        tell what the devices are asked for
  --dump <file>                write the console's memory there when a run without a window ends
  --user <folder>              where the memory card is kept (without a window: nowhere if not given)
  --generated <folder>         where translated code is kept (generated)
";

struct Arguments {
    options: Options,
    /// None: the system's.
    language: Option<u8>,
    clock: Option<u32>,
    headless: Option<f64>,
    dump: Option<PathBuf>,
    fullscreen: bool,
    script: Vec<headless::Press>,
    shots: Vec<(u64, PathBuf)>,
    scale: Option<u32>,
    sound: Option<PathBuf>,
    draw: bool,
    steps: bool,
    film: Option<headless::Film>,
}

fn arguments() -> Option<Arguments> {
    let mut a = Arguments {
        options: Options {
            disc: Default::default(),
            generated: "generated".into(),
            language: 0,
            interpret: false,
            log: false,
            speed: false,
            original: false,
            user: None,
            // Noon of the first of July 2004, for runs that are the same each time.
            clock: 141_998_400,
        },
        language: None,
        clock: None,
        headless: None,
        dump: None,
        fullscreen: false,
        script: Vec::new(),
        shots: Vec::new(),
        scale: None,
        sound: None,
        draw: false,
        steps: false,
        film: None,
    };
    let mut args = std::env::args_os().skip(1);
    let mut disc = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--language") => {
                let name = args.next()?;
                let n = LANGUAGES.iter().position(|l| name == **l)?;
                a.language = Some(n as u8);
            }
            Some("--clock") => a.clock = Some(game::date(args.next()?.to_str()?)?),
            Some("--headless") => a.headless = Some(args.next()?.to_str()?.parse().ok()?),
            Some("--input") => a.script = headless::script(args.next()?.to_str()?)?,
            Some("--screenshot") => a.shots = headless::shots(args.next()?.to_str()?)?,
            Some("--film") => a.film = Some(headless::film(args.next()?.to_str()?)?),
            Some("--steps") => a.steps = true,
            Some("--draw") => a.draw = true,
            Some("--sound") => a.sound = Some(args.next()?.into()),
            Some("--scale") => {
                let n = args.next()?.to_str()?.parse().ok();
                a.scale = Some(n.filter(|n| (1..=8).contains(n))?);
            }
            Some("--interpret") => a.options.interpret = true,
            Some("--fullscreen") => a.fullscreen = true,
            Some("--dump") => a.dump = Some(args.next()?.into()),
            Some("--original") => a.options.original = true,
            Some("--speed") => a.options.speed = true,
            Some("--log") => a.options.log = true,
            Some("--user") => a.options.user = Some(args.next()?.into()),
            Some("--generated") => a.options.generated = args.next()?.into(),
            Some(o) if o.starts_with("--") => return None,
            _ if disc.is_some() => return None,
            _ => disc = Some(arg.into()),
        }
    }
    a.options.disc = disc?;
    // (A run without a window depends on nothing but what it is told.)
    if let Some(l) = a.language {
        a.options.language = l;
    }
    if let Some(c) = a.clock {
        a.options.clock = c;
    }
    Some(a)
}

fn run(a: &Arguments) -> Result<(), Box<dyn std::error::Error>> {
    let Some(seconds) = a.headless else {
        let options = Options {
            user: a.options.user.clone().or_else(game::user_folder),
            clock: a.clock.unwrap_or_else(game::clock),
            language: a.language.unwrap_or_else(game::language),
            ..a.options.clone()
        };
        return Ok(play::run(
            &options,
            a.fullscreen,
            a.scale,
            a.script.clone(),
        )?);
    };
    let (mut machine, patches) = game::start(&a.options)?;
    let camera = if a.shots.is_empty() && !a.steps && !a.draw && a.film.is_none() {
        None
    } else {
        let (shots, scale) = (a.shots.clone(), a.scale.unwrap_or(1));
        Some(headless::Camera::new(
            &mut machine,
            shots,
            a.draw,
            a.film.clone(),
            scale,
            !a.options.original,
        )?)
    };
    let script = a.script.clone();
    let mut run = headless::Run::new(&mut machine, &patches, script, camera, a.sound.is_some());
    let ended = run.go(seconds).and_then(|()| {
        if a.steps {
            let played = run.steps(std::io::stdin().lock(), a.options.user.as_deref())?;
            eprintln!("played: {played}");
        }
        run.end(a.sound.as_deref())
    });
    game::keep(&mut machine, a.options.user.as_deref())?;
    if let Some(path) = &a.dump {
        let mut memory = vec![0; rc_runtime::RAM_SIZE as usize];
        machine.ram().read(0, &mut memory);
        std::fs::write(path, memory)?;
    }
    Ok(ended?)
}

fn main() -> ExitCode {
    let Some(arguments) = arguments() else {
        eprint!("{USAGE}");
        return ExitCode::from(2);
    };
    match run(&arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pkmnchannel: {e}");
            ExitCode::FAILURE
        }
    }
}
