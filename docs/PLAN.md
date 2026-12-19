# Plan

**Where it stands (2026-12-19):** M0 to M4 are done. The game's own code, all of it translated, starts, loads its models and
sounds, streams its videos from the disc and draws some 5,000 times a second, for minutes and without a fault; in a dev build
about eight times as fast as the console. The window shows the console's picture, and the controller reaches the game. **The
picture is black**: the drawing itself is not done yet, and there is no sound. Next: the graphics (M5), the largest part.

## Goals

1. **Pkmn Channel's European version runs natively** from the player's own disc image, all five languages.
2. **Rust and wgpu only**, with SDL3 for the window, input and sound: the one library that is not Rust.
3. **From PowerPC straight to machine code** with Cranelift. No Rust or other source is made of the game's code.
4. Later: the other versions, higher resolutions and a wide picture, packages, the other platforms.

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
  - [x] the command stream divided into commands, the vertices' sizes, tokens and "all is drawn"
  - [ ] vertices read out of the stream and the arrays, transformed, drawn in one colour into a picture of 640 by 528
  - [ ] depth, blending, culling, scissors, the viewport
  - [ ] textures: the formats the game uses, palettes, mipmaps
  - [ ] the TEV and the transform unit's lights and texture coordinates as WGSL, a pipeline for each setting
  - [ ] copies to textures; the picture shown straight from the GPU, not through the console's memory
  - [ ] scripted pictures (`--screenshot`) to compare
- [ ] **M6 Sound**: what the sound library asks of the DSP, the videos' sound
- [ ] **M7 Saving**: memory cards as files, clock and settings
- [ ] **M8 Played through**: by hand, in every language; speed
- [ ] **M9 Release**: packages, other platforms, the other versions

### What the lifter leaves for later

- Condition fields are written back at every block's end, also where the next block sets them again.
- A call goes to the dispatcher and back; `return_call` to a known function would save that.
- `fmadd` and its like for doubles, the quantised loads of integers and the indexed ones go to the interpreter.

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
