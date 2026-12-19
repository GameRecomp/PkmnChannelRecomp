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
