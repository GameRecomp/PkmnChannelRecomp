// SPDX-License-Identifier: MIT
//! The game in the page itself: what its two workers call (`web/site/window.js`, `web/site/game.js`).

use crate::File;
use js_sys::{Array, Uint8Array};
use pkmnchannel_app::web::{Game, Window};
use rc_lift::{blob, Target};
use std::cell::RefCell;
use wasm_bindgen::prelude::*;

/// Say what went wrong, as nobody else will.
#[wasm_bindgen(start)]
fn begin() {
    std::panic::set_hook(Box::new(|what| rc_platform::log(&what.to_string())));
}

/// The module in the translated code; none if that is not for this executable and this version of the program.
#[wasm_bindgen]
pub fn module_of(code: &[u8], executable: &[u8]) -> Option<Vec<u8>> {
    let (_, start) = crate::current(code, executable, Target::Wasm).ok()?;
    Some(code[start..].to_vec())
}

/// How many functions it has at most.
#[wasm_bindgen]
pub fn functions_of(code: &[u8], executable: &[u8]) -> Result<u32, String> {
    let code = blob::read(code, executable, Target::Wasm).map_err(|e| e.to_string())?;
    let last = code.entries.iter().map(|e| e.1).max();
    Ok(last.map_or(0, |n| n + 1))
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
    static GAME: RefCell<Option<Game>> = const { RefCell::new(None) };
}

/// In the worker with the canvas: the window. The number of the game's language.
#[wasm_bindgen]
pub fn window_show(language: Option<String>) -> Result<u8, String> {
    let (window, language) = Window::show(language.as_deref())?;
    WINDOW.set(Some(window));
    Ok(language)
}

fn window<T>(then: impl FnOnce(&mut Window) -> T) -> Option<T> {
    WINDOW.with_borrow_mut(|w| w.as_mut().map(then))
}

/// What the game is to be told, if there is something.
#[wasm_bindgen]
pub fn window_wish() -> Option<String> {
    window(Window::wish).flatten()
}

#[wasm_bindgen]
pub fn window_hear(told: &str) -> Result<(), String> {
    window(|w| w.hear(told)).unwrap_or(Ok(()))
}

#[wasm_bindgen]
pub fn window_hand(look: &str) {
    window(|w| w.hand(look));
}

/// Draw: how many pictures there were by now.
#[wasm_bindgen]
pub fn window_follow(orders: &[u32]) -> u32 {
    window(|w| w.follow(orders)).unwrap_or(0)
}

/// Pairs of a question's number and pixels.
#[wasm_bindgen]
pub fn window_answers() -> Array {
    let all = window(|w| w.answers()).unwrap_or_default();
    let pair = |(question, pixels): (u32, Vec<u8>)| {
        Array::of2(&question.into(), &Uint8Array::from(pixels.as_slice()))
    };
    all.into_iter().map(pair).collect()
}

/// In the other worker: the game. The image has `size` bytes; the code's functions are in the table from the number `first`
/// on. `wish`: what the window told first.
#[wasm_bindgen]
pub fn game_start(
    size: f64,
    code: &[u8],
    executable: &[u8],
    first: u32,
    language: u8,
    speed: bool,
    wish: &str,
) -> Result<(), String> {
    let code = blob::read(code, executable, Target::Wasm).map_err(|e| e.to_string())?;
    let file = File {
        at: 0,
        size: size as u64,
    };
    let how = (language, speed);
    // SAFETY: the page has put them there (game.js), and takes none away.
    let game = unsafe { Game::start(Box::new(file), &code, first as usize, how, wish)? };
    GAME.set(Some(game));
    Ok(())
}

fn game<T>(then: impl FnOnce(&mut Game) -> T) -> Option<T> {
    GAME.with_borrow_mut(|g| g.as_mut().map(then))
}

/// As much as is due: 0: it is over; 1: there is time now; 2: there is none.
#[wasm_bindgen]
pub fn game_turn() -> Result<u32, String> {
    let turn = game(Game::turn).unwrap_or(Ok(None))?;
    Ok(turn.map_or(0, |time| if time { 1 } else { 2 }))
}

#[wasm_bindgen]
pub fn game_follow(wish: &str) -> Result<(), String> {
    game(|g| g.follow(wish)).unwrap_or(Ok(()))
}

#[wasm_bindgen]
pub fn game_told() -> Option<String> {
    game(Game::told).flatten()
}

#[wasm_bindgen]
pub fn game_hand() -> Option<String> {
    game(Game::hand).flatten()
}

#[wasm_bindgen]
pub fn game_drawn(pictures: u32) {
    game(|g| g.drawn(pictures));
}

#[wasm_bindgen]
pub fn game_answer(question: u32, pixels: Vec<u8>) {
    game(|g| g.answer(question, pixels));
}
