# Where our knowledge may come from

**Leaked material is strictly forbidden** (the maintainer's rule), directly or through somebody else's project. When in doubt
about where something comes from, it is not used. If something already in the tree turns out to come from such a source,
it is removed and written anew from an allowed one.

## Allowed

| Source | For |
|---|---|
| The player's own disc: the executable and files on it, our own analysis and measurements | everything; the SDK the game was linked with is in it and is translated, not rewritten |
| IBM's public *PowerPC 750CL User's Manual* and the PowerPC architecture books | the processor, its paired singles and its locked cache |
| Nintendo's published patents on the console's graphics system (US 6,411,301; 6,811,489; 6,867,781; 7,071,945; 7,701,461 and their family) | the command stream, the pixel engine, tokens, the TEV |
| *Yet Another GameCube Documentation* and other hardware notes written from tests on the console | the registers |
| redump.org | the discs' hashes |

## Forbidden

- Nintendo's SDK in any form but the code inside the player's own game: its sources, headers, libraries, manuals.
- Anything from the leaks of Nintendo's or its partners' servers, and what is made from it.
- **libogc/devkitPro's library**: said since 2025 to contain code decompiled from the SDK. The dispute is not settled, so it
  is no source here.
- Decompilations, of this game, of others and of the SDK: their code, names, addresses and headers. Whether one was
  written without leaked material cannot be checked from outside.
- Other recompilers' runtimes whose own sources are not named.

## In practice

- A fact about the hardware that is not evident from the game names its source in a comment or in RESEARCH.md.
- Names of the game's functions are ours, after what they do, or the ones its own texts give.
