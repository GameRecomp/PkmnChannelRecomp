# Contributing

Once per clone: `git config core.hooksPath tools/hooks` (an audit before each commit, a check of its message).

## Rules

1. **No copyrighted material, anywhere**: no file from `orig/` or `generated/`, no disassembly or decompiled listings, no
   screenshots or text of the game, in commits, issues or pull requests. Behaviour described in your own words and
   addresses are fine.
   **Leaked material is strictly forbidden**, and so are the SDK's sources, headers and manuals and whatever is made from
   them, decompilations and libogc among it. What may be used: [docs/SOURCES.md](docs/SOURCES.md).
2. **English** in code, comments, documents and commit messages. The game and its series are always called **Pkmn**, never by the full word.
   Nor are its creatures, characters or other trademarks named: creatures are numbered, the player's own is the partner;
   platforms are named only to say what the program runs on.
3. **No personal data**: no real or user names, addresses or paths of your machine, in files as in commits. The audit
   looks for your own.
4. **Rust only**, but for the converter page's own scripts (`web/site`), which a browser wants as JavaScript. `tools/audit.sh` refuses C, C++ and assembly sources. SDL3 is the one library that is not Rust; another
   needs an entry in the decision log of [docs/PLAN.md](docs/PLAN.md) first.
5. **The game's code goes straight to machine code.** No back end writes Rust (or any other source) of it.
6. **`SPDX-License-Identifier: MIT`** in the first five lines of each source file.
7. **The recompiler, the runtime and the hardware stay general**: what only this game needs is in `games/` or `app/`.
8. **Deterministic**: the recompiler's output depends on nothing but its input, and a run without a window on nothing but
   the disc and the scripted input.
9. Tests come with the change. They make their own input: none needs the game.

## Commits

Step by step: each finished and checked step at once, one topic each. The message describes the change only. Author and
committer are the project's, `TerminShock <357108427+TerminShock@users.noreply.github.com>`; the hook refuses others.
Documents are kept current in the same commit: ticks in PLAN.md, findings in RESEARCH.md, decisions in the log, and what a
player notices in CHANGELOG.md, under the next version with the day it is planned for (there is no part for changes without one).
