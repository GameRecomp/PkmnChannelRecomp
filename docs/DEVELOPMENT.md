# Development

Needed: Rust (stable) and SDL3 (`libsdl3-dev`; or `--features pkmnchannel/bundled-sdl`, which builds it in and needs CMake and a C
compiler).

```sh
git config core.hooksPath tools/hooks             # once
cargo build -p pkmnchannel
target/debug/pkmnchannel orig/GPAP01.gcz          # the first start translates the game: a second
tools/check.sh                                    # before each commit
```

The image may be anywhere; `orig/` is git-ignored. Dev builds are fast enough: what runs for each instruction is
optimised in them too.

## The program

| Option | What |
|---|---|
| `--language en\|de\|fr\|es\|it` | the console's language: the system's in a window, else English |
| `--clock 2004-07-01T12:30` | what the console's clock says at the start: the system's time in a window, else that day at noon. The game has something new for each day |
| `--headless <seconds>` | no window: so many seconds of the console's time, as fast as it goes, then what was counted |
| `--input '5:start 7.5:a'` | what the player does, in a window too: seconds and buttons (or `stick-left` and so on, or `click@320,240` and `move@320,240` in a picture of 640 by 480), each held for 0.2 s, or as long as `146:start*2.5` says; `31:drag@200,240,400,240*0.5` drags the pointer |
| `--screenshot '5:a.ppm 7.5:b.ppm'` | pictures of such a run; only what is near one is drawn |
| `--film 12.5:60:folder` | every field from then on, so many, as pictures with numbers: to look for what flickers |
| `--steps` | after `--headless <seconds>` the run goes on by lines of the standard input, below |
| `--sound <file>` | its sound as a WAV file |
| `--user <folder>` | where the saved game is; without a window nowhere if not given |
| `--scale <n>` | n times as many pixels each way (in the window as many as it has); `--scale 1920x1080`: as many as in a window of that size |
| `--antialiasing` | edges are made smooth (in a window as the settings say) |
| `--leave-out <n>` | so many pictures are left out after each, as where the GPU is too slow for all |
| `--original` | textures as the console reads them |
| `--wide` | a wide picture, 16 to 9: more is seen at the sides, nothing is stretched. F10 switches it. Places in a script stay parts of the picture, so others are there |
| `--fullscreen` | F11 and Alt+Enter switch it |
| `--log` | what the devices are asked for |
| `--interpret` | nothing translated: slow, to tell the lifter's mistakes from others |
| `--dump <file>` | the console's memory at the end of such a run |
| `--generated <folder>` | where translated code is kept: `generated`; in a window beside the saved game if there is no such folder |

Without an image it looks for one beside itself, where it was started and in the player's folder. Started without a terminal, it shows what went
wrong in a box.

In the window the **mouse** is the hand: left is A, right B, the middle button START. At the picture's edge it turns the view, where the game lets
the hand do that: the nearer to the edge, the faster. A **finger** is the same: a second one is B, a third START. Where the game waits for START before
there was a hand, a click is that too.

Where there is no hand, as when the language is chosen, the pointer is **dragged**: each tenth of the picture is one push of the stick that way. A click
without moving is A.

The system's own pointer has the hand's look, so it is where the mouse is at once. When the stick or a finger moves the hand, the game draws it as
always. Whoever was used last has the hand: after a button of the controller the game may put it on an answer, after the mouse it stays there.

**START, A, the left mouse button or a finger held for two seconds ends a video**, and a ring in the corner fills meanwhile. A shorter
press in a video is given to the game when it is let go. While the game shows its hand, A and the pointer are for that, and only START
ends a video.

**Esc**, a gamepad's Back or a fourth finger opens the options menu (`app/src/menu.rs`), and the game stands still. So does "Settings" in the options of
the game's title. Its settings are in `settings.json` in
the player's folder, written when the menu is closed:

| Setting | What |
|---|---|
| `fullscreen` | F11 |
| `anisotropic_filtering` | textures seen from the side stay sharp (16 times) |
| `antialiasing` | edges are made smooth: four samples for each pixel (MSAA). Not with OpenGL and in a browser: those cannot read the samples' depth, which the game copies |
| `fps` | how many pictures a second the window shows: `unlimited` (each at once), `30`, `50`, `60`, `120`, or `vsync` (as the display takes them). The game makes 60 |
| `show_speed`, `show_fps` | in a corner: how fast the game goes, in percent; how many pictures a second it shows |
| `aspect` | `auto`: as wide as the window, from 4:3 to 32:9; `4:3`; `16:9`. F10 goes from one of the last two to the other |
| `disc` | the image the player has chosen; one that is beside the program goes before it |
| `resolution` | as `--scale`; 0: exactly as many pixels as the picture has in the window, but not fewer than the console's (1 if there is no GPU) |
| `smooth_textures` | `false` is `--original` |
| `volume` | 0 to 100 |
| `surround` | the game mixes for surround sound |
| `background` | while another window has the keyboard: `runs`, `silent`, `paused` |
| `mouse` | whether the mouse, or a finger, is the hand |
| `dead_zone` | of a gamepad's sticks, 4 to 60 percent |
| `rumble` | whether the game may let a gamepad rumble |
| `language` | `system`, `en`, `de`, `fr`, `es`, `it`; at once in the title's options, else when they are next opened, or at the next start |
| `keyboard`, `gamepad` | what does what: keys by SDL's names for an American keyboard, buttons by their places (`south` ...); `""` is none |

What is not understood there is told and left as usual; a file that is no JSON is kept as `settings.broken.json`. Options of the command line go before
the file, for that time only. Runs without a window do not read it.

With a gamepad by its buttons' places (A is the lowest), or the keyboard, if nothing else was chosen:

| Controller | Keys |
|---|---|
| stick, C stick, cross | arrows; I J K L; T F G H |
| A, B, X, Y, Z | X, Z, S, A, D |
| L, R, start | Q, W, Enter |

`WGPU_BACKEND` (`vulkan`, `gl`, `dx12`, `metal`) chooses how wgpu draws. Without it a debug build tries OpenGL first, a release takes what
the system has; a renderer on the processor (`llvmpipe`) only if there is no other. The program says which (`[gpu]`).

**Too slow?** `--speed` tells every two seconds how fast the game goes and how much of the time its thread works. `--scale 1` draws as
many pixels as the console. Without a window, `--headless 21 --draw` against `--headless 14 --draw` measures the opening's meadow.

In the window the saved game is `save.json`, the console's settings `settings.raw` in `~/.local/share/pkmnchannelrecomp` (`%APPDATA%`, `~/Library/Application Support`).
Use `--user target/try` for trials.

Translated code is made again by itself when the lifter's sources change.

**Played step by step**: with `--steps` each line says what is pressed now, how many seconds then pass, and where a picture of the end
goes: `click@320,240 a*0.5 2.5 target/a.ppm`. `end`, or the end of the input, ends the run, which then tells the same play as a script for
`--input`. The saved game is kept after each line. A pipe (`mkfifo`) as the input lets somebody look at a picture before the next line.

The title is there after about 13 seconds; nothing is asked before.

**What a scene needs** of what games seldom use (fog, indirect textures, copies of depth ...) is told at the end of a run: `seldom used`.

A run without a window is the same each time, so two of them can be compared by their dumps.

**What flickers** is found by comparing pictures: one that differs from the one before and the one after, while those two are the same. Do
it without a window (`--film`) and with one (`xvfb-run`, recorded with ffmpeg's `x11grab`): what is only in the second is the way to
the window, not the drawing. Never open windows on somebody's desktop for trials.

## `recomp`

```sh
cargo run -p rc-cli -- info orig/GPAP01.gcz       # the disc, the executable, whether it is known
cargo run -p rc-cli -- files orig/GPAP01.gcz
cargo run -p rc-cli -- extract orig/GPAP01.gcz target/files pch/scripts
cargo run -p rc-cli -- code orig/GPAP01.gcz       # functions, and how often each instruction is there
cargo run -p rc-cli -- lift orig/GPAP01.gcz arm64 # for another machine
```

## The converter page

`web/`: the player's image and the program become one archive, in the browser. `web/site` is the page, `web/src` its module (the same crates as the
program's, for `wasm32-unknown-unknown`). It offers no download of the game: it asks for the image once, and keeps it in the browser until the player removes it there.

```sh
tools/template.sh target/release/pkmnchannel linux target/templates   # the program without the game, for one system
tools/build-web.sh target/site target/templates                       # needs the wasm-bindgen-cli of Cargo.lock's version
python3 -m http.server -d target/site
```

`.github/workflows/pages.yml` makes the programs for all systems of `platforms.json` and publishes the page with each push to `main`. Playing in the
browser needs no server either: the program, the translator and the page are one set of files.

`?speed` in the page's address is `--speed`: every two seconds the browser's console is told how fast the game goes. What counts for the eye is
the time between two pictures that are shown, not how many there are.

## Android, iOS, the Switch

```sh
ANDROID_HOME=~/Android/Sdk tools/build-android.sh target/shell.apk web arm64-v8a x86_64   # needs the NDK and a JDK
docker run --rm -v "$PWD":/src -w /src devkitpro/devkita64 tools/build-switch.sh target/shell.nro
tools/template.sh target/shell.apk android target/templates                              # the same with `switch`, and `ios`
```

iOS can be built on a Mac only: `cargo build --release -p pkmnchannel --target aarch64-apple-ios --features bundled-sdl,code-in-program`
(`cargo check` works anywhere). The workflow pins the Switch's image by its digest.

## Releases

A tag `v*` makes one (`.github/workflows/release.yml`): the program for Linux, Windows and macOS with SDL3 built in, README, changelog and
licence. There is nothing of the game in it. The release's text is the part of `CHANGELOG.md` under the tag's version (`## 1.0.0 (date)` for
`v1.0.0`); the workflow stops if there is none.

Before a tag: the version in `Cargo.toml` (`[workspace.package]`, every crate and package takes it from there: the APK, the iOS app, the
Switch's `.nro`), `cargo update -w` for `Cargo.lock`, and the version's part in `CHANGELOG.md` with the day of the release.

## Tests

None needs the game. `runtime/tests/lifted.rs` compares translated code with the interpreter: programs made at random
(`RC_PROGRAMS=10000` for more of them), and every integer instruction at the edges of its operands.
