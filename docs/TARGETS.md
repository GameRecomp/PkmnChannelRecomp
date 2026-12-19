# Targets

Machine-readable: `games/pkmnchannel/game.toml`. Players bring the image; `.iso`, `.gcm` and `.gcz` are read.

| Variant | Disc | Languages | CRC32 of the disc | Supported |
|---|---|---|---|---|
| `eu` | `GPAP01` | en, fr, de, es, it | `58ae95aa` | **yes, the one worked on** |
| `us` | `GPAE01` | en | `5d1bb3f9` | not yet |
| `au` | `GPAU01` | en | `bbda6e33` | not yet |
| `jp` | `GPAJ01` | ja | `d1ae9f88` | not yet |

The hashes are redump.org's (datfile of 2026-06-13). The European disc was checked against them in full: CRC32, MD5 and
SHA-1 agree. Japan also has a bonus disc (`D56J01`), a program of its own and no target.

## The European executable

`default.dol`, 2,745,728 bytes, entry `0x80003154`.

| Section | Address | Size |
|---|---|---:|
| text 0 | `0x80003100` | 9,664 |
| data 0, 1 | `0x800056c0`, `0x80005760` | 384 |
| text 1 | `0x80005840` | 1,437,760 |
| data 2, 3 | `0x80164880`, `0x801648a0` | 64 |
| data 4 | `0x801648c0` | 543,488 |
| data 5 | `0x801e93c0` | 737,664 |
| zeros | `0x8029d540` | 666,448 |
| data 6, 7 (small data) | `0x8033b420`, `0x8033e580` | 16,448 |

## Platforms

Linux on x86-64 first. Windows, macOS and ARM64 are kept possible: Cranelift, wgpu and SDL3 know them, and nothing in the
runtime depends on the system but making memory executable.
