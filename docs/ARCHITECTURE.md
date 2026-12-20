# Architecture

## Layers

| Layer | Crates | Knows |
|---|---|---|
| Program | `app` (`pkmnchannel`) | puts the others together: the options, the window's stage, the run without a window |
| Games | `games/` | facts: manifests |
| Graphics | `gfx` (`rc-gfx`) | what the graphics chip's commands look like, with wgpu |
| Hardware | `hw` (`rc-hw`) | the GameCube's devices behind their registers |
| Saved games | `save` (`rc-save`) | the game's file on the memory card, and the same as JSON |
| Runtime | `runtime` (`rc-runtime`), `runtime/abi` (`rc-abi`) | the CPU's state, memory, the dispatcher, exceptions, time |
| Platform | `platform` (`rc-platform`) | the window, input, sound (SDL3) and the surface (wgpu) |
| Recompiler | `recomp/crates/*` | discs, executables, PowerPC to machine code |

Dependencies go downwards only. The platform layer knows nothing of games, the recompiler nothing of the host.

`web/` is beside them: the recompiler in a browser, for the converter page. It puts the player's image, the code translated from it and the
program into a ZIP archive without packing or copying the image (`web/src/zip.rs`). The code is the same byte for byte as made anywhere else; what it knows
of the state's layout is therefore counted for pointers of 64 bits (`rc_abi::at`).

### In a browser

The same program (`app`, as a library) is a WebAssembly module, twice, in two workers of the page. They share no memory: a page would need headers for that which
simple hosts do not send. What elsewhere are threads are messages here (`app/src/web.rs`):

| Worker | What it has |
|---|---|
| `web/site/window.js` (`play::Front`) | the canvas, the drawing (wgpu on WebGL2), the menu, what the player does, the settings |
| `web/site/game.js` (`play::Back`) | the game, its sound, the memory card; its translated code is a second module in the same memory and table of functions |

- The game tells the painter by bytes what to draw (`gfx/src/wire.rs`): a picture's draws would be some 12 MB, but only what changes from one to the next is
  written, which is one or two. One message a picture, as each costs a millisecond in some browsers. `gfx::Post` is the game's end, `gfx::Away` the painter's.
- The game never waits for the painter: if that has two pictures before it, the next one is left out.
- The window tells what the player does and wants (`Wish`), the game what the window has to know (`Told`), each when it changes.
- Pictures that come a little early wait for their turn (`Screens::in_turn`), so that they are shown evenly.
- Nobody can wait for the GPU: what the game looks at itself comes into memory later, and only then the game is told that everything is drawn
  (`Drawer::arrived`).

`platform/src/web.rs` is the window: the page (`player.js`) brings the player's input and does what is asked for.

The browser's storage for the page has two folders. `pkmnchannel` has the saved game and the settings. `pkmnchannel-disc` (`web/site/kept.js`) has what can be
made again: the player's image, copied by a worker of its own (`keep.js`) while the page goes on, with a note beside it once it is whole; and the translated code for each machine it was
wanted for, which packages use too. A blob says itself whether it is still right: by the executable, the lifter's sources and, in WebAssembly, the functions that
are patched, as others call them directly there. A new version of the page alone translates nothing again.

**Antialiasing** draws into a target with four samples for each pixel (`Painter::many`), which is resolved into the usual one after each batch: every copy reads
that, as before. Only copies of depth read the samples' first one (`samples.wgsl`): OpenGL cannot, so there is none with OpenGL or in a browser.
**Anisotropic filtering** (16 times) is for textures that are smooth in every way, as wgpu wants it.

**How many pictures a second** the window shows is a setting (`fps`). Without a limit a new picture is shown at once, without waiting for the display (wgpu's
`Mailbox` where there is one, else what does not wait); `vsync` waits for it. A limit is kept by `Limit` in `app/src/play.rs`, and with 30 the game leaves every second picture
out, as nobody would see it.

**Too slow for every picture** (on any system): `Pace` leaves some out, up to three of four, so that the game and its sound keep their speed. Not while the game
reads its pictures back.

## The recompiler (`recomp/`)

| Crate | Job |
|---|---|
| `rc-manifest` | `games/*/game.toml` |
| `rc-disc` | disc images (plain, GCZ), their files, the DOL |
| `rc-ppc` | decodes Gekko instructions |
| `rc-discover` | divides the code into functions and finds every place it can be entered |
| `rc-lift` | functions to machine code with Cranelift (x86-64, ARM64), in one blob |
| `rc-interp` | runs instructions one by one, with the same results |
| `rc-cli` | `recomp` |

### From PowerPC to machine code

There is no source in between: `rc-lift` makes Cranelift's own IR from each instruction and Cranelift makes machine code.

- **A guest call is no host call.** A lifted function has the signature `fn(state, memory)`. It starts at `state.pc`,
  runs until control leaves it (a call, a return, a jump elsewhere) and returns with the next address in
  `state.pc`. The dispatcher looks that up and goes on. So the guest's stack is only data: the SDK's threads, which
  change stacks, its `longjmp` and interrupts work as on the console, with the SDK's own code.
- **Entries** are the function's start, the places after calls, the targets of backward branches (where a run may be
  interrupted) and every address inside it that is written down anywhere (switch tables, callbacks).
- Guest registers are kept in host registers within a basic block and go back to the state at its end.
- **In a browser** (`rc-lift`, target `wasm32`) Cranelift has no machine to make code for, but its form of a function after all optimisations is the
  same: `wasm.rs` writes WebAssembly of that, `flow.rs` makes its flow one of nested blocks. There a guest's call is the host's, as coming back to the
  dispatcher costs too much: who called looks whether the function came back to where it should (`state.pc`) and nothing is due, and if not, all of
  them go back to the dispatcher. What is hardly ever done (an address that is no memory) is a call of a few bytes, and the module says which branches
  are not taken ("branch hints"): a draw goes through more code than the processor's first cache holds, so less of it in the way counts more than fewer
  instructions. So threads and interrupts need nothing special there either, and memory is the same after a run, byte for byte. Functions with a
  hook are always gone to by the dispatcher.
- **Memory**: an address is masked to its physical one; below 24 MiB it is RAM and accessed directly, else the bus is
  asked. So no access can leave the guest's memory, and no signal handler is needed.
- Rare instructions (system registers, quantised loads) call the interpreter for that one instruction.
- **Time** is the number of instructions run, so a run is the same each time. Each block takes its length from
  `state.cycles`; where it falls below zero at a backward branch or in the dispatcher, the devices get their turn.

### The blob

`generated/<game>/<variant>/code-<machine>.blob`: a header with a hash of the executable and the format's number, the table
(address, offset) of all entries, the code. It is position-independent: code reaches the runtime only through the
table of helpers in the state. Made by `recomp lift`, or by the program when it is missing.

## The hardware (`hw/`)

The game contains its SDK, so what we replace is what the SDK talks to: the registers at `0xCC000000`.

| Device | Module |
|---|---|
| Processor interface: interrupts, the graphics FIFO | `pi.rs` |
| Video: the beam, retrace interrupts, where the picture is | `vi.rs` |
| Disc drive | `di.rs` |
| Controllers | `si.rs` |
| Clock, settings memory, the memory card | `exi.rs`, `card.rs` |
| Sound: its memory, DMA, the DSP's mailboxes; what its program does | `dsp.rs`, `ai.rs`; `mixer.rs` |
| Graphics: command processor, pixel engine | `gx.rs` |

The DSP's programs are not translated but known by what they do, as the sound library expects.

## The graphics (`gfx/`)

`hw/src/gx.rs` divides the commands and keeps the registers; each draw and each copy goes to a `Drawer`, which is `rc_gfx::Renderer`.

1. `vertex.rs` reads the vertices. `batch.rs` keeps them with the matrices and lights of that moment; on the painter's side several
   threads give them their place, colour and texture coordinates (`transform.rs`).
2. `texture.rs` unpacks what the units are set to, once for each content; a place the picture was copied to is the copy.
3. `tev.rs` makes a shader of the TEV's settings, numbers (colours, references) apart, so there are few.
4. `render.rs` gathers draws, those with the same settings as one, until a copy.
5. `paint.rs`, on a thread of its own, makes a render pass of them. A draw binds only the textures its shader reads, and a vertex has only the two coordinates
   most shaders need; the others are a buffer of their own (`batch::More`). It alone talks to the GPU; textures have numbers the renderer gives
   them.

A copy for the screen goes to `Screens` under its address, where the window finds the one the video interface shows.

## The program (`app/`)

The window is the main thread's, as SDL demands. The game runs on a thread of its own, no faster than the console: after each
quarter of a field it takes what the player does and sleeps until that time has come. After each field it hands over the
picture the video interface shows; `present.wgsl` puts it on the window, in its own shape. `sound.rs` is between the game's thread and
the sound device. Once a second, if the game changed its memory card, the saved game on it is kept.

**Saved games** are `save.json` in the player's folder (`app/src/saves.rs`), everything by its name. The game knows nothing of it: at the start a whole card is made of the
file (`rc_save::card::write`), and what the game writes to the card is read back (`card::read`) and told as JSON (`rc_save::json`). While the game is still writing there is no whole saved
game on the card; then the file stays as it is. `memory-card-a.raw`, a card from before or from another program, is taken if there is no `save.json`, and gets another name once
its game is in there. `save/src/fields.rs` says where everything is and what it is called; what has no name is kept under `unnamed`.

`settings.rs` keeps what the player has set, `menu.rs` is the options menu (what is where and what happens, without drawing, so that it can be tested),
`overlay.rs` draws it over the picture with egui. While it is open the game's thread stands still; after a change to the picture it goes on for a tenth
of a second, to show it. The renderer takes another size or other textures when a picture begins (`Screens::draw_as`).

`first.rs` has the window before the game: it asks for the disc's image if none is found (in the system's dialog, or dropped on the window), says what is
wrong with one, and shows how far the code's translation is. The chosen image is kept in `settings.json`.

**In a browser** the game goes on with each of the display's pictures (`Runner::catch_up`), and its clock is moved by parts of a millisecond until fields end
in between them (`in_step`).

**Too slow?** Then pictures are left out (`Pace`), up to three in a row; if even that is not enough, only every other one, for then it jerks without being fast. The game draws every picture anew, so nothing is missing in the next one. Where
one was left out the painter still has an older one: that must not be shown (`Renderer::stale`).

### The systems

`platform/` is the same for all: a window, its events, sound, the GPU. `sdl/` is for the desktop, Android and iOS, `horizon/` for the Switch (its
system's libraries, OpenGL ES, no SDL), `web.rs` for the browser (two workers, above).

| | Where the code is | Where the image is |
|---|---|---|
| desktop | a file beside the program, or made by it | beside the program, or where the player says |
| AppImage | in it, mounted as files | in it, or beside it |
| macOS | in the app's `Resources` | there, or beside the app |
| Android | in the APK, as it is | in the APK; or chosen, and copied to the app's folder |
| iOS | in the program: `room.rs` keeps room for it, which the converter page fills | in the app's folder |
| Switch | the same | in the program: the file system behind it, `romfs:` |
| browser | made by the page, kept in its storage | the same, from the file the player chose |

`shipped.rs` finds them. The page makes each package without unpacking anything: `web/src/zip.rs`, `apk.rs` (Android's signature), `appimage.rs` (a file system
image, not compressed), `room.rs` and `nro.rs` (the Switch's program with its file system).

`headless.rs` is the same without a window and without waiting; the player is a script.

### Patches

`Machine::hook` calls something of ours when the game comes to a function: the function is taken out of the dispatcher's table, so nothing else
gets slower. The addresses are in the manifest, for each version of the game.

`pointer.rs`: where the game is about to move its hand, the hand is put where the mouse or the finger is. The button comes a
field later, as the game would take it for where the hand was. The rest stays the game's.

While the hand is where the mouse is, the system's pointer is the hand: `gfx/src/hand.rs` knows the hand's draws, leaves them out of the picture and
keeps what they look like; `cursor.rs` makes a picture of it as large as the hand is in the window, for SDL. If that is not possible, the game's hand
stays in the picture. A browser shows a pointer larger than 32 of its units only where all of it is in the page, else its own: there the system's
pointer is hidden near the edges, and the game draws its hand.

`own.rs`: the game's own settings are in our menu. Where its title's options tell their script that the settings were pressed, that is kept from the
script, and the menu is opened. What is set there is done by the game's own functions: a hook that sets another address lets the game go on there, and has it
come back to where it was. Runs without a window leave all that to the game.

`wide.rs`: a camera that is about to be used for the whole picture gets the window's ratio, or 16 to 9. All that the game makes of it follows: what is drawn at
the sides, where the hand can go and what it points at. What is flat and does not ask the camera is fitted by `gfx/src/wide.rs`: texts and films stay as
wide as they were, fades and bars reach the new sides, the wipe's balls wait beside them. Such models are known by their files, which the manifest
names; the disc drive notes where they come to (`gx::State::loaded`). The picture has as many more pixels from side to side. A ratio of
ours has a mark in its last bits: a camera may still have the one from before the window was changed. While the painting program
runs it is 4 to 3, since that reads back what it draws.

What is drawn is as large as in the window, to the pixel, with another number across than down: the console's pixels are not square. Only while the
painting program runs it is a whole number, as its pictures would lose their edges each time they are read back (`Screens::whole`).

`fields.rs`: the game is told of a restart where it would ask for 50 or 60 fields otherwise, with the answer noted.

`skip.rs`: where the game asks whether a video plays, the video is marked as done once START was held for two seconds, or, without the game's hand in the picture, A, the left mouse button or a finger.
