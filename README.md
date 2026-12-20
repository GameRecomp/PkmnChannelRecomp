# PkmnChannelRecomp

**Pkmn Channel (GameCube, 2003) as a native program**, from your own disc image.

The game's PowerPC code is translated ahead of time ("static recompilation") straight to machine code and runs on a
replacement for the GameCube's hardware, written in Rust: wgpu for the picture, SDL3 for the window, input and sound.

> Unofficial fan project. Not affiliated with Nintendo, The Pkmn Company, Creatures, GAME FREAK or Ambrella.
> This repository contains **no game code and no game data**. You need an image of your own disc.

## Playing

1. Make an image of your own disc: the European version (`GPAP01`), as `.iso`, `.gcm` or `.gcz`.
2. Put it beside the program and start that, or drag it onto the program, or `pkmnchannel <image>`.

The first start takes a few seconds longer: the game's code is translated then. The game is in your system's language (`--language de` for
another) and asks for 50 or 60 Hz; 60 is right for today's screens. A saved game keeps the language it was begun in.

- The **mouse** or a finger is the hand in the game: left A, right B, the middle button START. A **gamepad** and the keyboard (arrows, X, Z, S, A,
  Enter) work too.
- START held for two seconds skips a video. F11 is the whole screen, F10 (or `--wide`) a wide picture, 16 to 9.
- The memory card lies in `~/.local/share/pkmnchannelrecomp`, on Windows in `%APPDATA%`, on macOS in `~/Library/Application Support`. It is new at
  first: the game offers to format it.

All options: `pkmnchannel --help`, or [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

## State

**Early.** Everything the game needs of the console is there. It was played step by step through the title, the opening, the first day with
the partner, saving and loading, and into the second day; nobody has played it to its end yet. What works and what comes next:
[docs/PLAN.md](docs/PLAN.md).

## For developers

[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) (building and running), [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md),
[docs/RESEARCH.md](docs/RESEARCH.md), [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE) for the code in this repository. The game belongs to its rights holders.
