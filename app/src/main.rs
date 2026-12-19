// SPDX-License-Identifier: MIT
//! Pkmn Channel from the player's own disc.

mod game;
mod headless;

use game::{Options, LANGUAGES};
use std::process::ExitCode;

const USAGE: &str = "\
usage: pkmnchannel [options] <disc image>

  --language <en|de|fr|es|it>  the console's language (en)
  --headless <seconds>         run without a window for so many seconds of the console's time
  --interpret                  do not use translated code (slow, for trials)
  --log                        tell what the devices are asked for
  --generated <folder>         where translated code is kept (generated)
";

struct Arguments {
    options: Options,
    headless: Option<f64>,
}

fn arguments() -> Option<Arguments> {
    let mut a = Arguments {
        options: Options {
            disc: Default::default(),
            generated: "generated".into(),
            language: 0,
            interpret: false,
            log: false,
        },
        headless: None,
    };
    let mut args = std::env::args_os().skip(1);
    let mut disc = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--language") => {
                let name = args.next()?;
                let n = LANGUAGES.iter().position(|l| name == **l)?;
                a.options.language = n as u8;
            }
            Some("--headless") => a.headless = Some(args.next()?.to_str()?.parse().ok()?),
            Some("--interpret") => a.options.interpret = true,
            Some("--log") => a.options.log = true,
            Some("--generated") => a.options.generated = args.next()?.into(),
            Some(o) if o.starts_with("--") => return None,
            _ if disc.is_some() => return None,
            _ => disc = Some(arg.into()),
        }
    }
    a.options.disc = disc?;
    Some(a)
}

fn run(a: &Arguments) -> Result<(), Box<dyn std::error::Error>> {
    let mut machine = game::start(&a.options)?;
    headless::run(&mut machine, a.headless.unwrap_or(1.0))?;
    Ok(())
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
