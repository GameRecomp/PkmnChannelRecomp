# PkmnChannelRecomp

<p align="center"><img src="tools/icons/pkmnchannel.svg" width="128" height="128" alt=""></p>

**Play *Pkmn Channel* (GameCube, 2003) natively on Windows and Linux (x86-64 and ARM64), macOS, Android, iOS and the Nintendo Switch,
or right in the browser**, from an image of your own disc, in English, German, French, Spanish or Italian.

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

It is recognised by its checksum ([docs/TARGETS.md](docs/TARGETS.md)). The image can be an `.iso`, `.gcm` or `.gcz`; others, as `.rvz`, have
to be made an ISO first. Other versions of the game are not supported yet.

## Status

**Version 1.0.0**, the first release. Everything the game needs of the console is there. It was played step by step through the title, the
opening, the first day, saving and loading, and into the second day; nobody has played it to its end yet. What changed:
[CHANGELOG.md](CHANGELOG.md); what works and what comes next: [docs/PLAN.md](docs/PLAN.md).

| System | How far it was tried |
|---|---|
| Linux (x86-64) | played |
| Browser | Firefox, up to the title's menu; on a slow computer pictures are left out |
| Windows, macOS, Linux (ARM64), Android, iOS, Nintendo Switch (homebrew) | built and tested without the game; nobody has reported on them yet |

## Playing

On the [converter page](https://gamerecomp.github.io/PkmnChannelRecomp/) there are two ways:

- **Convert:** choose your system and your image and get the program, the image and the translated code in one file:

  | System | What you get |
  |---|---|
  | Windows | a ZIP: unpack it, start `pkmnchannel` |
  | Linux | an AppImage, one file with everything in it: allow it to be run, start it |
  | macOS | a ZIP with an app |
  | Android | an APK to install |
  | iOS | an IPA, to be signed and installed with a tool as AltStore or Sideloadly |
  | Nintendo Switch | one `.nro` with everything in it, for the folder `switch` on the SD card of a console that runs homebrew |
  | Browser | nothing: the game starts in the page |

- **Program only:** a small download with nothing of the game in it. It asks for your image when it starts, or finds it beside
  itself, and translates the code then. That takes a few seconds, once. iOS and the Switch
  let no program translate code, so there is none for them.

### Controls

The mouse is the hand in the game; at the picture's edge it turns the view. A finger does the same, and presses where the hand is
when it is lifted: not if it moved, nor if a second finger came. A gamepad works too, and every key and button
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

On a gamepad, Back opens the settings. Holding START, A, the left mouse button or a finger for two seconds skips a video; a ring shows how long is left.

## Improvements over the original

The game itself is the original's; around it, the program adds a few things:

- **Widescreen:** the picture is as wide as the window, up to 32:9. It shows more of the world at the sides, and nothing is stretched.
- **Resolution:** exactly as many pixels as the window has, or up to eight times the console's, with smoother small textures.
- **Mouse and touch:** they move the game's hand directly, and the system's pointer looks like it, so it follows without delay. In menus
  without a hand, dragging is the stick.
- **Settings over the game:** picture, sound, controls, rumble, surround sound and language in one place, opened at any time or with "Settings" in the game's
  own options. The game stands still meanwhile.
- **Videos can be skipped.**
- **No question for 50 or 60 Hz:** the game always runs with 60.
- **No question for the date and time:** the game takes the system's clock.
- **Anisotropic filtering and antialiasing** (four samples, not with OpenGL or in a browser) are on unless they are switched off.
- **The speed and the pictures a second** can be shown, and how many pictures a second there are at most: unlimited (each one at once, the
  default), 30, 50, 60, 120, or as the display takes them (VSync). The game itself makes 60.

## Your files

`save.json` is your saved game: everything the game keeps, by name, from the money to each card, so it can be read and edited. `settings.json` can
be edited too. A name that is left out means 0 or no. An image of a whole memory card ("raw") is taken too: put it beside them as
`memory-card-a.raw` while there is no `save.json` yet. They are in

| System | Folder |
|---|---|
| Linux | `~/.local/share/pkmnchannelrecomp` |
| Windows | `%APPDATA%\pkmnchannelrecomp` |
| macOS | `~/Library/Application Support/pkmnchannelrecomp` |
| Android, iOS | the app's own: they go when it is removed |
| Nintendo Switch | `switch/pkmnchannelrecomp` on the SD card |
| Browser | the browser's storage for the page, where your image and the translated code are kept too until you remove them there |

## For developers

How it works and how to build it: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md); what is known
about the game: [docs/RESEARCH.md](docs/RESEARCH.md); the rules: [CONTRIBUTING.md](CONTRIBUTING.md). All options of the program:
`pkmnchannel --help`.

Its converter page is shared with [TechnoMageRecomp](https://github.com/GameRecomp/TechnoMageRecomp).

## License

[MIT](LICENSE) applies to the code in this repository. The game, its characters and its names are the property of their rights holders.
Nintendo, GameCube and Nintendo Switch are trademarks of Nintendo; Windows, macOS, iOS, Android and all other trademarks named here
belong to their respective owners. They are named only to say what the program is for and what it runs on; this project is not
affiliated with or endorsed by any of them.
