// SPDX-License-Identifier: MIT
//! `recomp`: looks into discs and translates their code.

mod disc;

use std::process::ExitCode;

const USAGE: &str = "\
usage: recomp <command> …

  info <image>                     what disc it is, its executable
  files <image>                    the files on it
  extract <image> <folder> [part]  write the files whose path begins with <part>, or all
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["info", image] => disc::info(image.as_ref()),
        ["files", image] => disc::files(image.as_ref()),
        ["extract", image, folder] => disc::extract(image.as_ref(), folder.as_ref(), ""),
        ["extract", image, folder, part] => disc::extract(image.as_ref(), folder.as_ref(), part),
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("recomp: {e}");
            ExitCode::FAILURE
        }
    }
}
