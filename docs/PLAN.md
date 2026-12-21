# Plan

**Where it stands (2026-12-21):** version 1.0.0, the first release ([CHANGELOG.md](../CHANGELOG.md)). M0 to M4 are done, and of M5 to M7 everything that is known to be needed. Played step by step, without a window and in a window on Linux: the
logos, the title, the opening, the professor's tutorial, the room with the partner, its wishes, the Pkmn pad, reports saved and
loaded, the channels of the first two days, among them shopping and the quiz. No fault so far. Not yet seen: the places outside, the painting
program, the Pkmn mini, the later days; Windows, macOS, Android, iOS and a Switch console. Next: playing on, and what players report.

## Goals

1. **Pkmn Channel's European version runs natively** from the player's own disc image, all five languages.
2. **Rust and wgpu only**, with SDL3 for the window, input and sound: the one library that is not Rust.
3. **From PowerPC straight to machine code** with Cranelift. No Rust or other source is made of the game's code.
4. Later: the other versions, packages, the other platforms.

### Not goals

- No game files, no downloads of them.
- Not all of the console. The hardware is made as far as this game uses it; what it does not use stops with a
  message.

## Milestones

- [x] **M0 Repository**: rules, audit, hooks, plan, CI
- [x] **M1 The disc**: read images, list and extract files, the DOL
- [x] **M2 Code**: decoder, discovery, interpreter, lifter, the two compared
- [x] **M3 Start**: runtime and the devices the SDK asks for until the game's main loop runs, without a window
- [x] **M4 Window**: SDL3 and wgpu, input to the controller, the picture in the external frame buffer
- [ ] **M5 Graphics**: wgpu draws what the commands say
  - [x] the command stream, vertices from it and from arrays, matrices, lights, texture coordinates (on the processor)
  - [x] depth, blending, culling, scissors, the viewport; lines and points
  - [x] textures of every format, palettes, smaller levels; kept until their memory changes
  - [x] the TEV as WGSL, a shader for each setting; depth from a texture
  - [x] copies to textures and to the screen, on the GPU only
  - [x] pictures of scripted runs
  - [x] copies the game reads back (the painting program, see RESEARCH.md): tested by itself, not yet seen in the game
  - [x] fog, indirect textures, copies of depth: tested by themselves; some effects have fog; a run tells what a scene uses
  - [x] the GPU on a thread of its own; about 1.4 times the console's speed in the opening's meadow, in a virtual machine
  - [ ] compared with the console's pictures by somebody who knows them; speed on a real GPU
  - [x] vertices transformed on other threads than the game's, which only reads them: 1.4 times the console's speed before the
    television, 1.2 before that
- [ ] **M6 Sound**: what the sound library asks of the DSP
  - [x] voices of all formats, pitch, volumes, the buses the game works on, the speakers
  - [x] a filter for pitches, in the DSP's form with numbers of ours (the game does not use the delay between the ears)
  - [ ] heard by a person
- [ ] **M7 Saving**
  - [x] a memory card, made of the saved game's file; the clock, from the system's
  - [x] saved and loaded; the settings memory kept; the language is the system's, or an option
- [ ] **M8 Played through**: by hand, in every language
  - [x] German up to the title's menu, English into the second day
  - [ ] the rest of the game; French, Spanish, Italian
- [ ] **M9 Release**
  - [x] packages for three systems, made by a tag; the image is found beside the program, or asked for in the window
  - [x] a converter page: the player's image, the program and the translated code in one archive; tried for Linux in Firefox
  - [x] the browser: WebAssembly of the game's code, wgpu with WebGL2; tried in Firefox up to the title's menu
  - [ ] the browser: how fast it is with a real GPU; other browsers; the sound heard
  - [x] Android, iOS and the Switch: built, the converter page fills them
  - [x] Linux as an AppImage, one file with everything in it
  - [x] version 1.0.0, with a changelog whose part for the version is the release's text
  - [ ] tried: Android and iOS on any device, the Switch on a console
  - [ ] tried on Windows, macOS and ARM64, which are only built and tested without the game so far
  - [ ] the other versions: each needs its disc, for the hashes and the patches' addresses

### What the lifter leaves for later

- In a browser the opening's meadow took all of one core where it was measured (a laptop's, in a virtual machine), for the game's code alone. The drawing is in another worker by now.
- Condition fields are written back at every block's end, also where the next block sets them again. (Tried: it gains nothing that can be measured.)
- A call goes to the dispatcher and back; `return_call` to a known function would save that.
- The quantised loads and stores of integers and the indexed ones go to the interpreter.

## Risks

| Risk | What we do |
|---|---|
| The TEV and the pixel engine's copies are the largest part | only what the game's command stream uses, measured first |
| Sound needs a DSP program | the sound library's is known by its commands; behaviour from our own measurements |
| Floating point differs in the last bit | the interpreter and the lifter share the rules; NaN payloads and the estimates' exact bits are left out until something needs them |
| The game waits in loops | known idle loops end the time slice at once |

## Decision log

| Date | Decision |
|---|---|
| 2026-12-19 | **Conventions and platform layer as in the maintainer's other projects**: SDL3 for window and input, wgpu for the picture, Cranelift, no generated Rust. No intermediate form of our own: a PowerPC instruction is as short in Cranelift's. |
| 2026-12-19 | **The border is the hardware's registers, not the SDK's functions.** The SDK is linked into the game, so it is translated with it. Its functions would have to be found in each version; registers are the same everywhere, and few. |
| 2026-12-19 | **Functions return to a dispatcher instead of calling each other.** The SDK switches threads and returns from interrupts by jumping to any address with another stack, which host calls could not follow. It costs a table lookup per call. |
| 2026-12-19 | **Time is counted in instructions**, one cycle each, so that runs can be repeated exactly. |
| 2026-12-19 | **The interpreter is kept for good**: for code the SDK copies to the exception vectors, for rare instructions, and to check the lifter. |
| 2026-12-19 | **No leaked material, and nothing that may be made from it** (the maintainer's rule; [SOURCES.md](SOURCES.md)). libogc and decompilations are left out too, as their origin is disputed or cannot be checked. |
| 2026-12-19 | **The DSP's programs are not translated.** The sound library's is known by the orders it gets; each is answered when its time is over. Loops that wait for memory to change end the time slice, those that ask a device do not: the SDK measures the sound's clock in one. |
| 2026-12-19 | **Vertices are transformed and lit on the processor**, not in a shader: it can be tested to the last number, each vertex may name its own matrices, and the game has some 26,000 a picture. Only the TEV is WGSL. |
| 2026-12-19 | **Copies of the picture stay on the GPU.** The console's memory keeps what was there; a texture at that place is the copy until the game writes to it. |
| 2026-12-19 | **The pipe to the graphics chip is written by translated code itself**, 32 bytes before the runtime is called: hundreds of millions of writes a minute go there. |
| 2026-12-19 | **The floating-point unit can be off**, as on the console: the SDK saves its registers only when somebody else uses them, and interrupts overwrote them without. Blocks that need it look first, where they can be entered. |
| 2026-12-19 | **Nothing but the dispatcher moves the time on.** Code that wants something of it says so (`rc_abi::asks`). |
| 2026-12-20 | **Debug builds draw with OpenGL first, releases with whatever there is** (the maintainer's call, as in the sister projects). In both an adapter that draws on the processor is taken only if there is no other: in a virtual machine Vulkan is such a one, while OpenGL reaches the host's GPU. `WGPU_BACKEND` decides when it is set. |
| 2026-12-20 | **The GPU belongs to one thread, the painter** (`gfx/src/paint.rs`): the driver's part took as long as the game's code. The game's thread reads what the draws need at the time the chip would, and gives it away in batches, whose memory comes back to be used again. |
| 2026-12-20 | **The window draws only when there is a new picture**, and does not wait for the display with OpenGL: it would keep the driver from the painter. |
| 2026-12-20 | **The painter says what is on the screen** (`Order::Field`), in the order things were ordered. The window asked for the picture at an address before and got the one from two pictures ago when the painter was not done: it flickered. A picture the window still shows is not drawn over. |
| 2026-12-20 | **The copies' filter is done at the distance of the lines that are drawn**, not of the console's: with twice as many it showed everything three times. The game sets it for every copy: without it flowers and fences twinkled. |
| 2026-12-20 | **Textures without smaller levels get some of ours** (`--original` leaves them out): the game has none for most, and what is small or seen from the side twinkled on the console too. |
| 2026-12-20 | **The mouse and the finger are the hand in the game** (asked for by the maintainer), by a patch that moves the game's own hand, not by making stick movements of the mouse's: it is where the pointer is at once. |
| 2026-12-20 | **The painter pauses while the window's surface is set up anew** (`Quiet` in `platform/src/gpu.rs`): wgpu waits for the GPU to come to rest for that, and gave up, which ended the program, when the window was pulled larger while the painter went on. While it is pulled, the surface follows at most twenty times a second. |
| 2026-12-20 | **START held for two seconds ends a video** (asked for by the maintainer), by the note the game itself makes at the last picture (`app/src/skip.rs`), so that its script ends the video as always. START waits in a video until it is let go, so that the game does not take the beginning of a long press for a short one. |
| 2026-12-20 | **A, the left mouse button and a finger end a video too, and a ring shows it** (asked for by the maintainer). A waits as START does, but only where the game shows no hand: there a press must arrive at once. A finger that strays counts as held, but is no press when it is lifted. |
| 2026-12-20 | **Auto is the window's own shape and size** (asked for by the maintainer), no longer the better one of 4 to 3 and 16 to 9, and no longer twice the console's pixels. Wider than 32 to 9 it does not get, and higher than 4 to 3 neither: the game's rooms are not made for that. |
| 2026-12-20 | **The page keeps the image and the translated code in the browser** (asked for by the maintainer, as the sister projects): chosen once, translated again only if the lifter or the patched functions are others. Nothing of it leaves the browser, and a button removes it. |
| 2026-12-20 | **In a browser the window and the drawing have a worker of their own** (asked for by the maintainer), as they have threads elsewhere. Without shared memory, which needs headers GitHub Pages does not send: the game's end writes what the painter is to do as bytes. In the same scene 18 pictures a second instead of 14, at 60 % speed instead of 50. |
| 2026-12-20 | **Measured in a browser, then changed** (the maintainer saw it stutter). What helped: no picture that nobody sees, a clock in step with the display, textures bound only where they are read, branch hints (a quarter less time for the game's code in V8). What did not, and was left out again: registers kept from block to block, condition fields that nobody reads, one look at an address for several accesses: processors and browsers do that themselves. |
| 2026-12-20 | **Automatic is exact** (asked for by the maintainer): as many pixels as the window shows, no longer the next whole number of the console's. |
| 2026-12-20 | **Always 60 fields, without the question** (asked for by the maintainer), by the game's own way after a restart. Runs without a window do the same, so scripts from before begin about 12 seconds earlier now. |
| 2026-12-20 | **A picture that was left out is never shown**: at its address there is an older one, and with every second one left out it was always the same old one. |
| 2026-12-20 | **Linux gets an AppImage** (asked for by the maintainer, as TechnoMageRecomp): one file. The page writes the file system image itself, not compressed, so that the player's image goes into it as it is. |
| 2026-12-20 | **On iOS and the Switch the code is part of the program**: neither lets a program make code. The program is built with room for it, and the page fills that. |
| 2026-12-20 | **The Switch gets one `.nro`** (asked for by the maintainer), with the image in the file system such a program can have behind it. Settings and saved games stay in `switch/pkmnchannelrecomp` on the SD card. |
| 2026-12-20 | **The system's pointer has the look of the game's hand** (asked for by the maintainer), instead of the hand in the picture, which comes a picture or two after the mouse. The hand is known by its place and by its texture being in the disc's files for it, not by an address: menus at the same place are never left out. |
| 2026-12-20 | **Without a hand the pointer is dragged** (the maintainer's idea), in steps, each a push of the stick: those scenes are menus that go on by one for a push. |
| 2026-12-20 | **The system's pointer is changed only for another look**, not for the hand's slight movement: it was made anew four times a second, which flickered. |
| 2026-12-20 | **The video interface runs when the game begins**, as the console's own program leaves it. Without it the SDK took the console for an NTSC one, and the game was in English with any language set. The game's question for 50 or 60 Hz at each start comes with it. |
| 2026-12-20 | **The language is the system's** in a window, if `--language` does not say another; the settings memory is a file beside the card. Runs without a window have neither, so that they stay the same everywhere. |
| 2026-12-20 | **A copy goes to the console's memory too if the game seems to look at it itself**: nothing was drawn with it when the game waits for "all is drawn", and it does not come with every picture. All others stay on the GPU; reading each back took half the speed. |
| 2026-12-20 | **The game's thread reads vertices, the painter's has them transformed** by up to four more. What memory, matrices and lights were at the time of the draw goes with them, so a run still is the same each time, however many threads there are. |
| 2026-12-20 | **A wide picture is the game's own** (asked for by the maintainer): its cameras get another ratio, so it draws what is at the sides and the hand goes there. Stretching the projection in the renderer would leave out what the game takes for unseen. What is flat is fitted by the renderer, by its model's file and not by its shape. Films stay 4 to 3. It is an option, not the rule: the game was made for 4 to 3. |
| 2026-12-20 | **An options menu over the game, its settings in `settings.json`** (asked for by the maintainer). egui draws texts and shapes, with the fonts it brings (Ubuntu and others, under free licences); rows, mouse and gamepad are ours, as its own controls are not made for a gamepad. The command line goes before the file and is not kept. |
| 2026-12-20 | **The game's own settings are in our menu**, and its options open that (asked for by the maintainer): rumble, surround sound and language, without its questions. `settings.json` goes before what is saved with the game. The language is changed only while the title's options are shown, as the game does it: elsewhere texts are in use that would be gone. The hint at the first start is left out again. |
| 2026-12-20 | **The picture is as wide as the window** if nothing else is set (asked for by the maintainer): 16 to 9 where that fills more of it, else 4 to 3. |
| 2026-12-20 | **A converter page as TechnoMageRecomp has it** (asked for by the maintainer), with one difference: the game is never downloaded, the player always chooses their own image. Besides the whole archive there is the program alone, which asks for the image itself. The archive is a plain ZIP with the image as it is, so the browser needs no storage for it. JavaScript only in `web/site`; new libraries: `wasm-bindgen`, `js-sys`. |
| 2026-12-20 | **In a browser the program is the same as elsewhere** (asked for by the maintainer), with wgpu and WebGL2. WebAssembly is made of Cranelift's form of each function, not by a second lifter: one set of rules for what an instruction does, and the same memory after a run. No threads, as they need headers GitHub Pages does not send. |
| 2026-12-20 | **Pictures are left out where there is no time for all**, rather than a slower game with broken sound. |
| 2026-12-20 | **Saved games are JSON** with a name for everything (asked for by the maintainer, as in TechnoMageRecomp), instead of the whole card. The game's own functions stay: the card is made of the file. A card is still read. With it nobody is asked to format one. |
| 2026-12-20 | **Pictures a second are a setting** (asked for by the maintainer): unlimited by default, 30, 50, 60, 120 or VSync. Unlimited does not wait for the display: what the game makes is seen at once. |
| 2026-12-20 | **A picture that is left out is drawn all the same, but not painted** unless the game copies a part of it to a texture. Before, such copies were lost with it: what the game copies once and keeps, as a part of a scene, was missing where the GPU was too slow for every picture, so at large sizes. |
| 2026-12-20 | **Anisotropic filtering and antialiasing are settings, both on** (asked for by the maintainer). Antialiasing has four samples for each pixel, resolved after each batch, so that the game's copies stay as they were. Where the samples' depth cannot be read in a shader (OpenGL, browsers) there is none. |
| 2026-12-20 | **In a browser the game draws its hand near the page's edges** (the maintainer saw the browser's own pointer there): browsers show a large pointer only where all of it is in the page. |
| 2026-12-20 | **The television's programs stay 4 to 3 when they fill the picture** (the maintainer saw holes beside the windmills): they are made for a television, and their worlds end where its picture does. The television is known by the functions that zoom it, its zoom by a field of it (`app/src/wide.rs`). |
| 2026-12-20 | **Rectangles the game clears end where scissors and copies do**: at pixels that are no whole numbers of the console's they were divided otherwise, and a line of the television's program stayed over the room. |
| 2026-12-20 | **What lies on something is drawn a little nearer** (blended, compared as less or equal, depth not written): the console finds the same depth for the same plane, a GPU in other triangles a little more or less, so flowers and paths came and went with Vulkan. |
| 2026-12-20 | **The date and time are not asked for** (asked for by the maintainer): the clock is the system's. Bytes of the title's script are others in memory as it is read from the disc, so the game's own question answers yes. The drive does it, and only where the bytes are what they were. |
| 2026-12-20 | **A finger presses when it is lifted** (asked for by the maintainer), where the game shows its hand: one that moved or that a second one followed presses nothing, so moving the view is no press. Without the hand, holding still and moving are told apart as before. |
| 2026-12-20 | **Fingers are taken from SDL as they are** (the menu's button did nothing with a finger, and came up at a mouse's click): SDL tells what a finger does as the mouse before it tells of the finger, and makes fingers of a mouse's clicks on Android. Both are left out; the first finger is the mouse, after it is told that it came, as in a browser and on the Switch. |
| 2026-12-20 | **Sharp icons everywhere** (the maintainer saw a coarse one): Android gets an adaptive icon (a background and the picture as a vector, in the launcher's own shape), the AppImage a PNG of 512 pixels beside the SVG, the window one of 128 pixels. The PNG and the JPEG had lost the antenna, as ImageMagick draws no round strokes of SVG: they are made anew with it drawn. |
| 2026-12-21 | **Version 1.0.0** (asked for by the maintainer): the first release. `CHANGELOG.md` says what each version brings; its part for a version is the text of the release a tag `v*` makes, so a tag needs nothing else. |
