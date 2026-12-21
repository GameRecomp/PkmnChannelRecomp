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
2. The SDK takes the television's kind from the video interface, which the console's own program leaves running: with PAL the
   game asks the console for its language and the player for 50 or 60 fields a second, each time (the settings memory has what is
   proposed: bit 6 of the byte at `0x11`). If nothing runs it is an NTSC console, in English, whatever is set. 640 by 448 with 60 fields, by 528
   with 50; there the second field has the first line.
   The question is left out after a restart: the game asks the SDK how it was started (`0x800cc39c`, at `0x80036050`), and if that was by itself
   (`0x80000000`) it keeps two bytes it has noted: 60 fields, and that the player was asked. Else it clears them.
3. The sound's list of samples is read, then about 60 models and motions, then a video is streamed in parts of 64 KB.

Two threads: the game's (priority 16) and one that reads the disc (15).

## Sound

Every 5 ms the sound library sends its DSP program the word `0xbabe0000` plus a length, then the address of a list of commands. It goes on when
the program answers `0xdcd10001`. The sound it made is played by the sound interface's DMA from blocks of 0x280 bytes
in turn, at 32,000 pairs of samples a second.

- Commands the game was seen to use: 0 (what the buses begin with), 2 and 3 (the voices' first block; mix them), 0x10 (the second
  other bus to memory, and back what came of it), 6 and 9 (the main bus to memory, add from memory), 0x11 (the last
  surround, one side turned around), 0x0e (finish), 0x0f (the end).
- A voice's block is the one of the AX family of programs; `hw/src/mixer.rs` names the halves.
- Voices seen so far are packed or have 16 bits, all with the filter for pitches (the halves 4 and 5 of their block: 0, and 1, the middle one
  of three), none with the delay between the ears (the half 27).
- **Voices are given up when time is short**: `0x8012c964` adds up what the list will cost the DSP, from the time that passed since the
  block before was played. 5 ms too late and every voice is ended, the stream of a video too, which then stands still for ever.
- A video's pictures follow its sound: without it they stop at the first seconds.

## Graphics

The ring for commands is 256 KB at `0x8047c0c0`; its end is given as the address of its last word. The game waits for "all is
drawn" after each picture.

- A scene has some 2,000 draws and 26,000 vertices, 60 pictures a second. What the television in the game shows is drawn first, 448 by
  336, and copied to a texture.
- Textures: mostly C4, C8 and CMPR, also I8, IA8, RGB5A3, RGBA8. Up to four TEV stages. Embossing is used, depth from a texture too; fog and
  indirect textures were not seen up to the title.
- Copies to textures are made at one place (`0x800ee384`). The main loop makes one for each picture, also when nothing is drawn with it. The
  other user, `0x800121f4`, belongs to the painting program (`pch/nurie.bin`): it copies 640 by 480 pixels as RGB565, waits, and reads them with
  the processor to pack them.
- **Addresses in the chip's registers have 21 bits** (in units of 32 bytes); the game leaves others above them for palettes.

## The hand

The hand the player points with is one object for all scenes. Each picture the main loop calls `0x8001fcf8` with it, which calls `0x8001ee10`
with the stick's way (the first two floating-point registers) unless the hand glides to a button by itself.

| Offset | What |
|---|---|
| `0x08`, `0x0c` | where it is: -4 to 4 to the right, -3 to 3 up, over the whole picture |
| `0x18`, `0x1c` | the camera's angle, and how far before it the hand is drawn for that |
| `0x3c` | a byte: there is a hand now |
| `0x3e` | a byte: it glides to a button; pushing the stick ends that |

The stick's way, if it is more than 0.125, times 0.25 is added to the place. The view turns by what goes over a border, which is 1.25 (`0x20`) from the
picture's side and 0.625 (`0x24`) from its upper and lower edge (in a wide picture 1.67 from the side, as large a part of it), but only if the hand was within it before: one that is put beyond it turns nothing. The
scene says whether the view can be turned: the word at `0xe4` of what `0x0c` of the object at `0x8033dac0` points to is 0 then. Before a question the
game puts the hand on an answer itself.

It is drawn in two strips with one texture, over everything, with a matrix that moves it to (`0x08`, `0x0c`, minus `0x1c`) from the camera. Menus and
texts are drawn at the same distance, so the place alone does not tell it apart; parts of a model may be some way from the hand's place, and it is never quite still. Its models, one for each thing the hand does, are the disc's
`pch/system_cursor_*.dat`; the textures are in there as the console has them in memory. (`??/pch/system_cursor_win_all.dat` are the words beside the hand.)

## Settings

The title's options are a panel with up to four fields, as is each menu of them. Its script makes it with `0x800a7674` (the title in the sixth
register, the number of fields in the seventh, their texts in the eighth). When one is pressed the panel calls `0x8007bad0` from `0x800a800c` with the field's number, from 1, and hides itself
(`0x800a7b88`). `0x80035944` gives a text by its number: 0xb53 is the options' field for the settings, shorter than their title (0xb5b) in some languages.

| Setting | What the game does |
|---|---|
| rumble | global flag 524: it is off |
| surround | `0x80014c10` with 1 or 0, and global flag 618 |
| language | `0x80035de4` with the console's number for it, which loads the texts; `0x8033bbe0` is not 0 until they are there. `0x8033daf8` is the language now |

The scripts' global flags are bits in variables that are saved with the game, from the ninth on, 32 in each. A variable has five bytes from `0x802b1130` on: a kind (0: a
whole number) and the value. A controller's motor turns while the lowest two bits of the command for its channel are 1.

## Cameras

The game has cameras as objects. Its function at `0x800f6fc8` makes one the camera that is used: it sets the viewport, the scissors and the
projection from it. The drawing of a picture (`0x800371b4`) does so some 20 times.

| Offset | What |
|---|---|
| `0x0c` to `0x18` | its part of the picture: left, right, top, low. The whole is 640 wide, the television's picture 448 |
| `0x38`, `0x3c` | near, far |
| `0x40`, `0x44` | the angle (41.54°), and the width by the height (4/3, the television's too) |
| `0x50` | a byte: 1 has an angle and a ratio, 2 and 3 have sides |

Everything asks for the ratio there: what need not be drawn (`0x80016ea4`), what is at a place of the picture (`0x80019c7c`, `0x80019d80`), how far
the hand goes (3 times the ratio), and what covers the picture far away. So one number makes the game wide. What does not ask:

- What covers the whole picture is a little too small for it: 0.9987 of it, less than half a pixel of the console's.
- Texts (`0x800a6284`), with a projection without depth: 640 units from side to side, 0 in the middle.
- Films (`0x8002851c`), from -1 to 1. The films are 4 to 3.
- The painting program (`0x800121f4` for each picture), with 640 units from the left corner.
- Flat models before the camera, made for 4 to 3, a unit of theirs as one of the hand's: `system_fade_*` and the logos' end at -4 and 4, the film's bars
  above and below (`t_system_cinesco`) at about -5 and 5. The balls of `t_wipe_ball` wait at -5 and 5 in every picture and roll to the other side, with a
  black band behind each.

A model's file is read from the disc to where it stays, so the place of a draw's vertices tells which file it is of.

## The television's zoom

`0x800a934c` and `0x800a9460` zoom the television to the whole picture or back (the first argument is the television; the scripts' `method_zoomScreen`
and `method_forceZoomScreen`). Its word at `0x244` is 3 while it fills the picture (`method_isZoomed`). The title's meadow is such a program: its ground and
its mountains end just beside a 4 to 3 picture.

## Videos

The scripts lead a video with commands of their own (the executable names them: `StartStream`, `GetStreamFrame`, `IsStreamDone` ...). One video
is an object, which the game's function at `0x800237e4` (does it play?) gets; scripts call it through several of the commands in each picture.

| Offset | What |
|---|---|
| `0x09` | a byte: it is done. Set when the last picture is shown, cleared when a video starts |
| `0x18` | the player, whose `0x3a0` says whether it plays, and whose `0x28` how many microseconds a picture is shown |
| `0x158`, `0x160` | the numbers of the group of pictures and of the picture that is shown |
| `0x16c` | the last picture's number |

A script waits for the byte at `0x09` and for nothing else: to stop the player, or to tell it the last picture's number, leaves it waiting
for ever. Once it is set the script halts the video and fades to what comes next.

## The player's way

**(open)** In the title's demo the partner jumps at 34.7 s and stands upright in the next picture, with nothing in between. The same in each run; whether
the console shows it so is not known.

Title, NEW GAME, the card (it offers to format one that is not; ours is), the date and time to confirm (left out by us), the opening, a name for the player,
then the first part of a film (`Apart.h4m`, from 2 to 8 minutes after the start).

## The scripts

Most of what happens is told by 129 scripts (`pch/scripts/*.pkc`), which the executable interprets. They are files of big-endian words: `0x504b1a20`,
the size of this head, 0, 0, the size of the stack, of the code and of the texts, how many texts there are; then one word, the code and the texts.

A value is a type byte (0 and 2 whole, 1 real, 3 a text's number, 4 a text's address, 5 a variable) and four bytes. A variable is a signed byte that says
whose it is (-1 everybody's, 0 the script's, 1 the function's) and 24 bits of number.

| Bytes | What |
|---|---|
| `0x01` | six bytes for the debugger, then the instruction |
| `0x03`-`0x09` | negative, not, plus, minus, times, by, the rest |
| `0x0a`, `0x39`-`0x43` | store, also with one of the operations |
| `0x0b`-`0x13` | `==` `!=` `>` `<` `>=` `<=`, not, and, or |
| `0x14`-`0x18` | bits: and, exclusive or, or, right, left |
| `0x19`, `0x1a`, `0x24`-`0x27` | a number (one byte, less 6, or a value), a variable, one that goes up or down by 1 |
| `0x22`, `0x23`, `0x28`-`0x2b` | the same for one of an array |
| `0x1b`, `0x38` | call a function |
| `0x1c`, `0x32` | call one of the 638 system functions, their table at `0x80230cb0`: function, name, how many arguments |
| `0x1d`, `0x1e`, `0x2c`-`0x2e`, `0x31`, `0x33` | jump; if 0; if not; for and/or; for one value; for some |
| `0x20`, `0x21` | back; a function's head |

Their debug menus say what many variables are for.

The title's script asks whether the console's date and time are right in a function at `0x305c7` of its code (`opening_demo.pkc`, byte `0x305fb`):
it answers 1 if they are, else it says how to set the clock. We make it begin with `19 07 1f` ("1, back"), as the disc is read
(`mend` in the manifest, `Console::mend`): nobody is asked.

## Saved games

What everybody's variables 1 to 3257 hold is saved, five bytes each: 16,285 at `0x802b1135`. All are whole (type 0) or real. Variable 1 is the version (32), 2 the
exclusive or of all bytes from variable 9 on, 3 how many there are. What each one means is in `save/src/fields.rs`; the larger parts are:

| Variables | What |
|---|---|
| 9-40 | 1024 flags, 32 in each, the lowest bit first |
| 41-168 | two bits for each thing: the player owns it, it stands in its place |
| 169-180, 3233 | Eggzamination, which goes on while the console is off |
| 186-189 | what was bought of what can be bought once |
| 190-249 | ten deliveries: ordered, thing, price, another thing, when, at once |
| 252-283, 356-387 | each channel: seconds watched; 1 announced, 3 on the air |
| 284-295 | statistics for Chum Chum Ranking |
| 296-317, 334-354, 3189-3230 | names: how many letters, then each in one variable. The player, the partner, the painted picture and the one before it |
| 318-333 | The partner: how well it sings, how far it trusts the player, what it wishes |
| 388-419 | the channel, when it was saved, the day, the garden, the snowman, what the news filmed |
| 420-2467 | 10,240 bytes, over the types as well: the Pkmn mini's memory. A head, six entries of 18 bytes from byte 4 on (four letters first), six saved games of 1280 bytes from byte 130 on |
| 2469-3044 | 2880 bytes in the same way: a pattern for painting that came from a card reader |

The flags 84, 194, 304 and 414 begin 110 each for the cards: platinum, multi and single ones, and which are new. Times are seconds from the beginning of 2050 on.

On the card it is one file, `PCH4.BIN`, of 22 blocks: the head with the console's pictures; two blocks of variables (part 1); 17 with the painted picture (part 2):
its size, 28 bytes of nothing and a JPEG stream without tables; the variables' two blocks again. Each block but the head begins with 32 bytes: a sum of 16, the block's number and the part's, then
for the parts 0, 1 and 2 a word with the number, two bits for how it is kept and the size.

The sum begins as `01 23 45 67 89 ab cd ef fe dc ba 98 76 54 32 10`; each byte of the block is added to the next of them in turn, and one that is the same as the one before it is turned around.
After it, each byte is mixed with the one before it as it is on the card: exclusive or with that and with one of 13 numbers, then its bits change places in one of seven ways; both are chosen by the byte before.

Not known for sure: what some of the film crew's and Eggzamination's numbers say in detail. What the mini games write into their 1280 bytes is their own.
