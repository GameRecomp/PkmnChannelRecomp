# Research

Our own findings about the European version. What is not known is marked **(open)**.

## The executable

- CodeWarrior, no modules (no `.rel` on the disc). The SDK's libraries name themselves with their build dates: OS of
  2003-03-17, GX of 2003-02-07, the others of September and October 2002; CARD and MOU (a mouse) are among them.
- Instructions: 360,000 words of code. Of the special ones: 33 kinds of paired singles, about 1,700 places, most of them
  loads and stores; no instruction that IBM's manual of the 750CL does not name. No `fctiw`, no string or multiple loads but
  `lmw`/`stmw`.
- Our division of the code: 5,144 functions with 32,915 entries. Translated: 16 MB for x86-64, in about a second.
- The C library is Metrowerks'.

## The disc

| Files | What |
|---|---|
| `*.h4m`, `*.g4m` (12 each) | the videos, HVQM4 1.5 by Hudson, decoded by the game's own code; `.g4m` beside each **(open)** |
| `pch/pchsound.{proj,pool,sdir,samp}` | the sound, for the game's sound library: a project, its samples 166 MB |
| `pch/*.dat` (1,756) | models, motions, stages **(open)** |
| `pch/scripts/*.pkc` (129) | scripts **(open)** |
| `<language>/pch/*.bmg` | the texts, five languages |
| `*.bin` in `pch` | what the Pkmn mini in the game needs, among others **(open)** |
| `pch/*.tpl`, `*.rgb`, `*.tzm` | pictures; `.tzm` **(open)** |

## How it starts

1. The SDK asks the drive who it is, measures the sound's sample rates against the time base (again and again until the
   result is plausible, so time must be right), and loads the sound library's DSP program, which is inside the executable at `0x802986c0`.
2. The video mode is set to 60 fields a second, although the disc is a PAL one: 640 by 448, one picture for two fields, so 30
   pictures a second.
3. The sound's list of samples is read, then about 60 models and motions, then a video is streamed in parts of 64 KB.

Two threads: the game's (priority 16) and one that reads the disc (15).

## Sound

Every 5 ms the sound library sends its DSP program the word `0xbabe0000` plus a length, then the address of a list of commands. It goes on when
the program answers `0xdcd10001`. The sound it made is played by the sound interface's DMA from two blocks of 0x280 bytes
in turn, at 32,000 pairs of samples a second. What the list says **(open)**.

## Graphics

The ring for commands is 256 KB at `0x8047c0c0`; its end is given as the address of its last word. The game waits for "all is
drawn" after each picture.
