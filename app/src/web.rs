// SPDX-License-Identifier: MIT
//! The program in a browser, in two workers that share no memory: the window (the canvas, the drawing, the menu, what the
//! player does), and the game, which tells the window what to draw. The page brings their messages (web/site/player.js).

use crate::game::{self, Options, LANGUAGES};
use crate::play::{Back, Front};
use crate::settings::Kept;
use crate::sound;
use rc_disc::image::Source;
use rc_disc::Image;
use rc_gfx::{Post, Shape};
use rc_lift::blob::Blob;
use rc_platform::Audio;
use rc_runtime::Code;
use std::path::{Path, PathBuf};

fn options(language: u8, speed: bool) -> Options {
    Options {
        disc: PathBuf::new(),
        generated: PathBuf::new(),
        language,
        interpret: false,
        log: false,
        original: false,
        wide: false,
        speed,
        // (There are no folders: the files have only names.)
        user: Some(PathBuf::new()),
        clock: game::clock(),
    }
}

fn told<T: serde::Serialize>(what: &T) -> String {
    serde_json::to_string(what).expect("it has only numbers")
}

fn heard<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    serde_json::from_str(text).map_err(|e| format!("a message between the workers: {e}"))
}

/// The worker with the canvas.
pub struct Window {
    front: Front,
    /// What the game was told last.
    wish: String,
}

impl Window {
    /// The window, and the number of the language the game is to have.
    pub fn show(language: Option<&str>) -> Result<(Window, u8), String> {
        let settings = Kept::open(Some(Path::new("")))?;
        let known = language.and_then(|l| LANGUAGES.iter().position(|k| *k == l));
        let language = known.map_or_else(|| settings.now.language(), |n| n as u8);
        let front = Front::show(&options(language, false), settings)?;
        let wish = String::new();
        Ok((Window { front, wish }, language))
    }

    /// What the game is to be told, if it is not what it knows.
    pub fn wish(&mut self) -> Option<String> {
        let wish = told(&self.front.wish());
        (wish != self.wish).then(|| {
            self.wish.clone_from(&wish);
            wish
        })
    }

    pub fn hear(&self, text: &str) -> Result<(), String> {
        self.front.hear(heard(text)?);
        Ok(())
    }

    /// What the game's hand looks like; nothing: there is none.
    pub fn hand(&self, text: &str) {
        self.front.hand(Shape::heard(text));
    }

    /// Draw what the game ordered: how many pictures there were by now.
    pub fn follow(&self, orders: &[u32]) -> u32 {
        self.front.follow(orders)
    }

    /// What the game asked for: the number of the question, and the pixels.
    pub fn answers(&self) -> Vec<(u32, Vec<u8>)> {
        self.front.answers()
    }
}

/// The worker with the game.
pub struct Game {
    back: Back,
    told: String,
    /// The sound plays for as long as this is there.
    _audio: Audio,
}

impl Game {
    /// `code`: its translated code, whose functions are in the browser's table from the number `first` on. `wish`: what the
    /// window told first.
    ///
    /// # Safety
    /// They are.
    pub unsafe fn start(
        image: Box<dyn Source>,
        code: &Blob,
        first: usize,
        (language, speed): (u8, bool),
        wish: &str,
    ) -> Result<Game, String> {
        // SAFETY: the caller's promise.
        let code = unsafe { Code::at_place(&code.entries, first)? };
        let image = Image::new(image).map_err(|e| e.to_string())?;
        let options = options(language, speed);
        let of = options.clone();
        let make = Box::new(move || {
            let disc = rc_disc::Disc::new(image).map_err(|e| e.to_string())?;
            let (disc, variant, file) = game::known(disc).map_err(|e| e.to_string())?;
            game::begin(&of, disc, &variant, &file, code).map_err(|e| e.to_string())
        });
        let post = Post::new(Box::new(|orders| rc_platform::orders(&orders)));
        Ok(Game {
            back: Back::new(&options, heard(wish)?, post, make)?,
            told: String::new(),
            _audio: rc_platform::sound(sound::RATE, sound::take),
        })
    }

    /// As much as is due; whether there is time now. None: it is over.
    pub fn turn(&mut self) -> Result<Option<bool>, String> {
        self.back.turn()
    }

    pub fn follow(&self, wish: &str) -> Result<(), String> {
        self.back.follow(heard(wish)?);
        Ok(())
    }

    /// What the window is to be told, if it is not what it knows.
    pub fn told(&mut self) -> Option<String> {
        let now = told(&self.back.told());
        (now != self.told).then(|| {
            self.told.clone_from(&now);
            now
        })
    }

    /// What the hand looks like now, if it is another look; nothing: there is none.
    pub fn hand(&mut self) -> Option<String> {
        let shape = self.back.shape()?;
        Some(shape.map_or_else(String::new, |s| s.told()))
    }

    /// So many pictures are drawn by now.
    pub fn drawn(&self, pictures: u32) {
        self.back.post().done(pictures);
    }

    pub fn answer(&self, question: u32, pixels: Vec<u8>) {
        self.back.post().answer(question, pixels);
    }
}
