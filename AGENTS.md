# Orientation for a new working session

Static recompilation of Pkmn Channel (GameCube, European version) in Rust: the PowerPC code straight to machine code
with Cranelift, the console's hardware in Rust, wgpu for the picture, SDL3 for window, input and sound.

| Question | Read |
|---|---|
| What is done, what is next, why is something as it is | `docs/PLAN.md` (the decision log wins over older text) |
| What each version brought | `CHANGELOG.md` |
| How the parts work together | `docs/ARCHITECTURE.md` |
| Commands, options, scripted runs | `docs/DEVELOPMENT.md` |
| What is known about the disc and the executable | `docs/RESEARCH.md`, `docs/TARGETS.md`, `games/*/game.toml` |
| Rules | `CONTRIBUTING.md` |
| **What may be looked at and what must not** | `docs/SOURCES.md` |

## Facts that matter

- **Never use leaked material, the SDK's sources or headers, decompilations or libogc** (`docs/SOURCES.md`), not even to look
  something up.
- **One executable, no modules**: `default.dol` is all of the game's code. Nothing is loaded later but what the SDK
  copies to the exception vectors, which the interpreter runs.
- **The border is the hardware, not the SDK**: the game's own copy of the SDK is translated with it. Never replace
  one of its functions where a register can be made right instead.
- **No Rust is made of the game's code** (the maintainer's call): `rc-lift` gives machine code.
- A guest call is no host call: each function returns to the dispatcher with the next address. Guest threads and
  interrupts therefore need nothing special.

- **The time moves only in the dispatcher.** `cpu.cycles` is what is left until the next thing is due, so setting it to 0 is a jump in time. The
  SDK and the sound library measure time and act on it.
- What was found with a script can be found again: runs without a window are the same each time.

## Conventions

- Everything in the repository is in English; the maintainer writes in German or English.
- Commits step by step, each finished step at once: author **and** committer
  `TerminShock <357108427+TerminShock@users.noreply.github.com>`, never the local identity; the message describes the
  change only (`tools/hooks/` checks it). Push only when asked.
- Before each commit: `tools/check.sh` (`cargo fmt`, `clippy` with warnings as errors, the tests, the audit).
