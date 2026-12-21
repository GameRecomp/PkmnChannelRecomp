# Changelog

What changed from one version to the next. Versions follow semantic versioning; the version is in `Cargo.toml`, and every
package takes it from there.

## 1.0.0 (2026-12-21)

The first release. Pkmn Channel's European version (`GPAP01`, English, German, French, Spanish and Italian) runs as a native
program, from an image of the player's own disc.

### The game

- The game's PowerPC code is translated ahead of time to machine code with Cranelift, or to WebAssembly for a browser. An interpreter
  runs the few pieces the console's system copies elsewhere, and rare instructions.
- The console's hardware in Rust: processor and memory, the interrupts, the disc drive, the video interface, the graphics chip, the
  sound's DSP as the game's sound library uses it, the memory card and the clock, the controllers.
- Played through the logos, the title, the opening, the tutorial, the room with the partner, the Pkmn pad, saving and loading, and the
  channels of the first two days, among them shopping and the quiz.

### Picture

- wgpu draws what the graphics chip is told: vertices, matrices and light, textures of every format, the TEV as shaders, fog,
  indirect textures, copies to textures and to the screen.
- Widescreen: the picture is as wide as the window, up to 32:9, and shows more of the world at the sides. The television's programs and
  the videos stay 4:3.
- Resolution: exactly as many pixels as the window has (the default), or up to eight times the console's.
- Anisotropic filtering and antialiasing with four samples, both on (no antialiasing with OpenGL or in a browser).
- Smaller levels for textures that have none, against twinkling (`--original` leaves them out).
- Pictures a second: unlimited (the default), 30, 50, 60, 120 or VSync, and a display of the speed and the pictures a second.
- Always 60 Hz, without the game's question for 50 or 60 Hz.

### Sound

- All voices of the game's sound library, their pitch and volumes, the buses it works on, surround sound; to the speakers, or a run's
  sound to a file.

### Controls

- The mouse and a finger move the game's hand directly; the system's pointer looks like it. At the picture's edge the view turns, and
  where there is no hand, dragging is the stick.
- A finger presses when it is lifted, not if it moved or a second one came.
- Keyboard and gamepad, every key and button can be changed, rumble.
- Videos can be skipped by holding START, A, the left mouse button or a finger for two seconds; a ring shows how long is left.

### Settings and saved games

- Settings over the game, opened at any time or by "Settings" in the game's own options: picture, sound, controls, rumble, surround
  sound and language. The game stands still meanwhile. They are kept in `settings.json`.
- Saved games are `save.json`, with a name for everything the game keeps. An image of a whole memory card (`memory-card-a.raw`) is
  read once and then replaced by `save.json`.
- The date and time are not asked for: the clock is the system's. The language is the system's unless it is set.

### Systems

- Windows (x86-64 and ARM64), Linux (x86-64 and ARM64, also as an AppImage), macOS, Android, iOS, the Nintendo Switch (one `.nro`) and the browser.
- A converter page: the player's image and the program become one package for the chosen system, in the browser, without uploading
  anything. Or the program alone, which asks for the image at its first start and translates the code then.
- In a browser the image and the translated code are kept, and translated again only when the translator changes.

### Known limits

- Nobody has played the game to its end yet. English was played into the second day, German up to the title's menu; French,
  Spanish and Italian not yet.
- Tried by a person only on Linux (x86-64) and in Firefox. Windows, macOS, ARM64, Android, iOS and the Switch are built
  and tested without the game.
- Only the European version. The others need their discs, for the patches' addresses.
