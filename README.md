# PkmnChannelRecomp

<p align="center"><img src="tools/icons/pkmnchannel.svg" width="128" height="128" alt=""></p>

**Play *Pkmn Channel* (GameCube, 2003) natively on Windows, Linux (x86-64 and ARM64) and macOS**, from an image of your own
disc, in English, German, French, Spanish or Italian.

**→ [Open the converter in your browser](https://gamerecomp.github.io/PkmnChannelRecomp/)**: choose your system and your disc
image, and it builds the game for you. Nothing is uploaded.

PkmnChannelRecomp is an unofficial project that rebuilds the game as a native program for today's systems. The game's own
PowerPC code is translated ahead of time ("static recompilation") straight to machine code, and runs on a replacement for the
console's hardware written entirely in Rust, with wgpu for the picture and SDL3 for the window, input and sound.

> Unofficial fan project. Not affiliated with the rights holders.
> This repository contains **no game code and no game data**. You need an image of your own disc.
> All trademarks belong to their respective owners; they are named here only to say what the program is for.

## Supported releases

| Game | Disc | Languages |
|------|------|-----------|
| Pkmn Channel, European version | `GPAP01` | English, German, French, Spanish, Italian |

It is pinned by its checksum ([docs/TARGETS.md](docs/TARGETS.md)). The image can be an `.iso`, `.gcm` or `.gcz`; others, as `.rvz`, have to be
made an ISO first. Other versions of the game are not supported yet.

## State

**Early.** Everything the game needs of the console is there. It was played step by step through the title, the opening, the first
day, saving and loading, and into the second day; nobody has played it to its end yet. So far it was tried on Linux only: the
programs for Windows, macOS and ARM64 are built, but nobody has reported on them yet. What works and what comes next:
[docs/PLAN.md](docs/PLAN.md).

## Playing

On the [converter page](https://gamerecomp.github.io/PkmnChannelRecomp/) there are two ways:

- **Convert:** choose your image and get one ZIP with the program, the image and the translated code. Unpack it and start
  `pkmnchannel`.
- **Program only:** a small download with nothing of the game in it. It asks for your image when it starts, or finds it beside
  itself, and translates the code then. That takes a few seconds, once.

At the start the game asks for 50 or 60 Hz: 60 is right for today's screens. The memory card is new at first, so the game offers to format it.

### Controls

The mouse is the hand in the game; at the picture's edge it turns the view. A finger does the same. A gamepad works too, and every key and button
can be changed in the settings.

| In the game | Mouse | Touch | Keyboard |
|---|---|---|---|
| move the hand | move | one finger | arrows |
| A | left button | tap | X |
| B | right button | a second finger | Z |
| START | middle button | a third finger | Enter |
| X, Y, Z, L, R | | | S, A, D, Q, W |
| settings | | a fourth finger | Esc |
| full screen, 4:3 or 16:9 | | | F11, F10 |

On a gamepad, Back opens the settings. START held for two seconds skips a video.

## Improvements over the original

The game itself is the original's; around it, the program adds a few things:

- **Widescreen:** 16:9 shows more of the world at the sides, and nothing is stretched. By itself it follows the window's shape.
- **Resolution:** up to eight times the console's, with smoother small textures.
- **Mouse and touch:** they move the game's hand directly, and the system's pointer looks like it, so it follows without delay. In menus
  without a hand, dragging is the stick.
- **Settings over the game:** picture, sound, controls, rumble, surround sound and language in one place, opened at any time or with "Settings" in the game's
  own options. The game stands still meanwhile.
- **Videos can be skipped.**

## Your files

The memory card and `settings.json`, which can be edited too, are in

| System | Folder |
|---|---|
| Linux | `~/.local/share/pkmnchannelrecomp` |
| Windows | `%APPDATA%\pkmnchannelrecomp` |
| macOS | `~/Library/Application Support/pkmnchannelrecomp` |

## For developers

How it works and how to build it: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md); what is known
about the game: [docs/RESEARCH.md](docs/RESEARCH.md); the rules: [CONTRIBUTING.md](CONTRIBUTING.md). All options of the program:
`pkmnchannel --help`.

Its converter page is shared with [TechnoMageRecomp](https://github.com/GameRecomp/TechnoMageRecomp).

## License

[MIT](LICENSE) applies to the code in this repository. The game is the property of its rights holders.
