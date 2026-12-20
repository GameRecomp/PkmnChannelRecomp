# PkmnChannelRecomp

**Pkmn Channel (GameCube, 2003) as a native program**, from your own disc image.

The game's PowerPC code is translated ahead of time ("static recompilation") straight to machine code and runs on a
replacement for the GameCube's hardware, written in Rust: wgpu for the picture, SDL3 for the window, input and sound.

> Unofficial fan project. Not affiliated with Nintendo, The Pkmn Company, Creatures, GAME FREAK or Ambrella.
> This repository contains **no game code and no game data**. You need an image of your own disc.

## State

**Early.** The game starts, with graphics and sound, and was run by a script through the title, the menu, the opening and the first
episode. Nobody has played it by hand yet, and saving is not tried. What works and what comes next: [docs/PLAN.md](docs/PLAN.md).

The mouse or a finger is the hand in the game; a gamepad and the keyboard work too. START held for two seconds skips a video.

It takes the European version (`GPAP01`), as `.iso` or `.gcz`.

## For developers

[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) (building and running), [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md),
[docs/RESEARCH.md](docs/RESEARCH.md), [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE) for the code in this repository. The game belongs to its rights holders.
