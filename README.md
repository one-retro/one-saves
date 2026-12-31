# one-saves

Rust implementation of the [Universal Saves Format][spec] (`.1saves`, `1SAV`): a portable,
self-describing CBOR container for retro console save files and everything attached to them.

A retro save is a bare binary dump with no agreed way to say what game it belongs to, what wrote
it, or what else belongs with it. Every emulator invented its own convention. This is the
container that fixes that, plus the tools to move real saves and memory cards in and out of it,
and the save states and screenshots an emulator keeps beside them.

```console
$ 1saves convert card.mcr --from duckstation
card.mcr -> card.1saves (PS1 memory card, 2 save(s), 58034 bytes)

$ 1saves inspect card.1saves
card.1saves
  58034 bytes, spec version 0.14
  shape        card
  system       psx (PlayStation)
  card         ps1-mc, capacity 131072 bytes
               system area h'4d430000000000000000000000000000…' (8192 bytes)
  source       core duckstation (DuckStation), emulator
  game         unidentified
  parts        2
    [0]   bundle     memcard-1            41038 bytes  f78b86a6953ca4ce  SCUS-94194   slot 1   BASCUS-94194GT
          dirent       h'5100000000a000000100424153435553…' (128 bytes)
            shape        save
            system       psx (PlayStation)
            game         SCUS-94194
            parts        1
              [0]   save       primary              40960 bytes  2360ed4a31caa17b
    [1]   bundle     memcard-1             8270 bytes  d97147227506d5bc  SCUS-94154   slot 6   BASCUS-9415400827918
          dirent       h'5100000000200000ffff424153435553…' (128 bytes)
            shape        save
            system       psx (PlayStation)
            game         SCUS-94154
            parts        1
              [0]   save       primary               8192 bytes  67e275405e9e84ee
```

Each part line is its id, kind, socket, size, the head of its digest, the game's product code, the
slot it sat in and the name the card held. The name goes last because it is the one field with no
useful bound — a GameCube filename runs to 32 characters — so everything before it stays in column.
Two saves of one game share a product code and are told apart by the rest.

Beneath each part line is everything else the part says: here the card's own directory entry,
elsewhere its producer where that differs from the bundle's, its extension keys, a binding. A save
on a card is a bundle of its own, so beneath that comes the bundle it holds, listed the same way.
After the parts comes the archive map, where a bundle has one. It lists when the save was played
and captured, the files it came in, the object it was read from and who is credited. Last come the
files kept with it, each by name, type and size.

## The crates

| Crate | What it is |
| ----- | ---------- |
| [`one-saves`](crates/one-saves) | The format: decode, encode, validate, content hash, and a streaming reader. |
| [`one-saves-registry`](crates/one-saves-registry) | Systems, emulator cores, apps, platforms, save roles, vendor names. |
| [`one-saves-convert`](crates/one-saves-convert) | Emulator saves and memory cards, both directions. |
| [`one-saves-cli`](crates/one-saves-cli) | The `1saves` command-line tool. |

Every memory card filesystem is a crate of its own, because a memory card is a reusable format and
nothing about reading one needs this container. Each depends on nothing at all — not on the rest of
this workspace, not on anything outside it — so a program that just wants to read a card takes one
and stops there.

| Crate | Format |
| ----- | ------ |
| [`ps1-memcard`](crates/ps1-memcard) | PlayStation memory cards, and the containers they ship in |
| [`ps2-memcard`](crates/ps2-memcard) | PlayStation 2 memory cards, ECC and all |
| [`n64-cpak`](crates/n64-cpak) | Nintendo 64 Controller Paks |
| [`neogeo-memcard`](crates/neogeo-memcard) | Neo Geo memory cards, MVS and AES alike, and the one a Neo Geo CD keeps built in |
| [`gc-memcard`](crates/gc-memcard) | GameCube memory cards, and the `.gci` one save travels in |
| [`dreamcast-vmu`](crates/dreamcast-vmu) | Dreamcast Visual Memory Units |
| [`saturn-backup`](crates/saturn-backup) | Sega Saturn backup RAM, internal and Backup RAM Cart |

What `one-saves-convert` holds for each is the adapter — the mapping between a card's saves and a
bundle's nested parts — and nothing else.

Two more read what a game's own media says about it, for a program sorting a library of dumps or
pairing a save with the game it belongs to. Each depends on `one-saves-registry`, for the systems
it names; `rom-id` on `n64dd-disk` as well, to hash a 64DD disk in the form No-Intro catalogs it.

| Crate | What it identifies |
| ----- | ------------------ |
| [`rom-id`](crates/rom-id) | A cartridge ROM or a 64DD disk: its system, its header, its save memory and clock chip, and the save chip of every retail N64 and DS game by its code |
| [`disc-id`](crates/disc-id) | A CD or DVD image: its system and the serial printed on the disc |

A 64DD disk is a medium a game writes its saves onto, so it has a crate like a card's, which depends
on nothing at all.

| Crate | Format |
| ----- | ------ |
| [`n64dd-disk`](crates/n64dd-disk) | 64DD disk images, retail and MAME's, and the RAM area a game writes |

## Features

Everything optional is a feature, and all of them are on by default except `multithread`, so a
consumer pays for what it uses. Reading and writing bundles needs none of them.

| Feature | On | What it brings |
| ------- | -- | -------------- |
| `cards` | `one-saves-convert`, `one-saves-cli` | all seven card formats below |
| `ps1` `ps2` `n64` `gc` `vmu` `neogeo` `saturn` | `one-saves-convert`, `one-saves-cli` | one card crate each, and nothing else |
| `dat` | `one-saves-convert`, `one-saves-cli` | `datary`, `quick-xml`, `serde` and its derive |
| `dat-cmpro` | `one-saves-convert`, `one-saves-cli` | `winnow` |
| `rom` | `one-saves-convert`, `one-saves-cli` | `crc32fast`, `md-5`, `sha1` |
| `states` | `one-saves-cli`; off in `one-saves-convert` | `flate2` and `png`, for the state files emulators compress and the framebuffers they keep |
| `zstd` | `one-saves-cli`; off in `one-saves-convert`, where it brings `states` | `zstd`, and the C library it compiles, for the state files emulators compress with it; a bundle compresses nothing |
| `multithread` | off; `one-saves-convert` and `one-saves` | nothing — `Arc` rather than `Rc` under `dcbor`, so a `Bundle` is `Send` and `Sync` |

`multithread` is the one that is off by default: it buys nothing unless a bundle has to cross a
thread or sit in a `Send` future, and it makes `dcbor`'s reference counts atomic. Turning every
*other* one off takes 19 crates out of a `1saves` build, the C compile among them:

```console
cargo install one-saves-cli --no-default-features
```

A card format that is off is still **named**: `inspect`, `verify` and `hash` read a bundle of it,
and `convert` and `extract` say which feature would have handled it rather than guessing. What such
a build cannot do is tell that format's dump from a flat save when the extension is ambiguous —
`.bin`, `.srm` — because the reader that knows the signature is what came off.

Each crate's README has the detail.

## What converts

| Format | Extensions | Both directions |
| ------ | ---------- | --------------- |
| Flat cartridge saves | `.srm` `.sav` `.eep` `.fla` `.sa1` | yes |
| Sega CD backup RAM | `.brm` | yes, whole |
| DS card saves: the chip, DeSmuME's, SkyEmu's, Action Replay DS, no$gba and DSXS files, and a DraStic state's | `.sav` `.srm` `.dsv` `.duc` `.dss` | yes, for the six libretro cores; the others read |
| 3DS saves: JKSM's, Checkpoint's, Citra's and Azahar's folders, a card's save memory, a console's SD files | a folder; `.sav` with `--system 3ds` | yes, as the folders they came in |
| Wii saves: a title's files, as Dolphin and SaveGame Manager GX keep them, and a console's SD card export | a folder; `data.bin`, by any name | the files yes; an export is opened, or carried whole, and never made |
| Triforce saves: an arcade cabinet's memory and its players' cards, as Dolphin keeps them | `tribackup_*.bin` `tridimm_*.bin` `tricard_*.bin`, or the folder of them | yes |
| PS1 memory cards | `.mcr` `.mcd` `.gme` `.vgs` `.vmp` | yes |
| N64 Controller Paks | `.mpk` `.pak` | yes |
| GameCube memory cards, and single saves off one | `.raw` `.gcp`; `.gci`, or Dolphin's folder of them | yes |
| Dreamcast VMU | `.bin` | yes |
| PS2 memory cards | `.ps2`, with or without ECC spare | yes |
| Neo Geo memory cards and a Neo Geo CD's memory | `.neo`, bare or in a MiSTer save | yes |
| Saturn backup RAM | `.bkr` `.bcr`, internal and Backup RAM Cart | yes |
| RetroArch save states | `.state`, `.state1`…, `.state.auto`, and the `.png` beside | yes |
| mGBA save states | `.ss0`…`.ss9` | yes |
| DuckStation save states | `.sav` and `.bak` under `savestates` | yes |
| DeSmuME save states | `.ds0`…`.ds9`, `.dst` | yes |
| Screenshots | `.png` `.jpg` | yes, as written |

Detection reads the bytes before the extension, because the extension is the less reliable of the
two: the same PS1 card ships as `.mcr`, `.mcd`, `.bin` and `.srm`, and that last one is also what
most libretro cores call a flat cartridge save.

Saturn is the one card whose block size is not a property of its format: the console's internal
memory allocates in 64-byte blocks and a Backup RAM Cart in 512-byte ones. The volume states which
— `BackUpRam Format` repeats to fill block 0 exactly, so the repeat count is the block size over
sixteen — so a dump of either is read without being told which it is. A Saturn save also carries its own entry, and
its own list of the blocks it occupies, at the head of its first block rather than in a directory
region — so a writer renumbers that list while the entry ahead of it rides as an ordinary
`dirent`.

A backup RAM is the one flat save that names itself. A volume ends in a 64-byte footer whose
second half never varies — the volume name and the free-block and file counts are in the first
half, and those move as saves come and go — so a dump converts with its `system` already filled in
whatever the file is called — and a Sega CD dump under `.bin` is a file nothing else here would have recognised. What
that does *not* do is read the volume's filesystem: the bundle holds the whole 8 KiB, or the whole
Backup RAM Cart, as one part rather than one part per save. A console carries both sockets at once,
so say which one a dump came out of with `--role internal` or `--role ram-cart`.

A format this build cannot write declines rather than guessing. A consumer that does not know a
card format cannot rebuild the card and **must not** attempt the write.

A card with nothing saved on it converts too, as a single `card-image` part: a formatted card is
still a real card, and an image is the only part it can have when there is no save to nest.

Not everything on a card is a save. A PS2 keeps its browser history, its network settings and any
system update in folders of its own, and those ride beside the saves as `system` parts, so every
save on a card names the game it belongs to. A MiSTer NeoGeo save whose cabinet RAM holds anything
converts as a `device` of the RAM and whatever sits beside it, the card or a cartridge's own RAM,
and extracts back to the MiSTer save.

## Save states and screenshots

A save state is not a save. The game wrote a save, and anything that runs the game reads it; an
emulator took a state, the whole machine at one moment, and only the core that took it loads it.
The format carries a state as a shape of its own, so a consumer restoring a save never meets one,
and its `source` names the core it loads into.

```console
$ 1saves convert "states/Genesis Plus GX Wide/Sonic CD (USA).state" --system sega-cd
states/Genesis Plus GX Wide/Sonic CD (USA).state: took the core genesis-plus-gx-wide from the folder RetroArch filed it in
states/Genesis Plus GX Wide/Sonic CD (USA).state -> states/Genesis Plus GX Wide/Sonic CD (USA).state.1saves (RetroArch state, slot 0, loads into genesis-plus-gx-wide, 1 part(s), 1036411 bytes)
```

| Emulator | Its files | In the bundle |
| -------- | --------- | ------------- |
| RetroArch | `X.state`, `X.state1`…, `X.state.auto`, and a `.png` thumbnail beside | the core's data, unwrapped and decompressed; the thumbnail as the screenshot; the achievement and replay blocks as `aux` parts |
| mGBA | `X.ss1`…`X.ss9`, and `X.ss0` to resume from | the core's data with the player's cheats on it, the screenshot, the in-game save as a save part, and when and by which mGBA it was taken |
| DuckStation | `SERIAL_N.sav`, `SERIAL_resume.sav`, and `SERIAL_N.bak` for what a slot held before | the core's data decompressed, the version DuckStation stamped on it, the game's title and serial, and the screenshot as a PNG |
| DeSmuME | `X.ds0`…`X.ds9`, and `X.dst` for one saved to a file | the core's data decompressed, the card's save memory inside it, the versions DeSmuME stamped, and the game's code and title; `convert --in-game-save` reads that save out as a save of its own |

The slot is in each file's name, and becomes the state part's `slot`; a state the emulator took on
its own to resume from has none, and an `origin` of `auto`. RetroArch's file does not say which
core took it, so `--core` does, or the folder RetroArch filed the state in when it sorts states by
core. Pass `--rom` as for a save: a state loads only against the ROM it was taken with, and the
ROM's hashes are what finds it again.

`extract` rebuilds the emulator's file, named for its slot, and RetroArch's thumbnail beside it. It
refuses to write a state for an emulator that does not run the core the state names. A rebuilt file
loads, and is not promised byte for byte; a RetroArch state comes back identical once decompressed.

A PNG or a JPEG on its own converts to a `screenshot` bundle, kept exactly as it was written. Any
other image would have to be encoded as PNG first, which is a choice of the producer's rather than
something a converter should do quietly, so it is refused.

A screenshot, on its own or a state's, also says the ratio it showed at, since most of these systems
drew pixels that are not square. A picture at its system's own frame size takes that system's ratio:
3:2 for a Game Boy Advance's 240 by 160, 10:9 for a Game Boy's 160 by 144, 4:3 for a SNES's 256 by
224. Any other size may be an image the emulator already stretched, so it gets no ratio unless
`--aspect` gives one (`--aspect 4:3`). The image itself is never resampled.

## Clock state

Emulators append real-time-clock state to the saves of cartridges that have a clock — the Game Boy
MBC3 behind Pokémon Gold, Silver and Crystal, the Seiko S-3511A behind the GBA Pokémon titles —
and nothing in the file says where the save memory ends. That footer holds a live timestamp, so leaving it
inline gives the save a content hash that moves on its own — which is the one thing a
content-addressable store cannot have.

`1saves` splits it out. The save part becomes the bare save memory and the clock moves into the
header's extension keys, which is where the spec puts it: one cartridge keeps one clock, so it is
said once for the bundle rather than repeated onto every part.

```console
$ 1saves convert crystal.sav --from sameboy --system gb
split a real-time-clock footer off the save, so its bytes hash the same over time

  extension    x.1sav.rtc = 1970-01-01 00:02:13 UTC
  extension    x.1sav.rtc.mbc3 = day 0 00:02:13, taken 2026-08-12 18:24:34
  parts        1
    [0]   save       primary              32768 bytes  fb495f5a287b3ac5
```

Where the clock lives varies by emulator, and by what ran it, and the bundle hides that. The mGBA
app and standalone SameBoy and VBA-M append it to the save; the MiSTer Gameboy and GBA cores and the
Gameboy core's Analogue Pocket ports append it bit-packed. RetroArch appends nothing: it writes a
libretro core's save memory to the `.srm` and whatever the core keeps of its clock to a `.rtc`
beside it, a record of the core's own, so mGBA there keeps the forty-eight bytes its app appends,
SameBoy thirty-two of its own and Gambatte the eight-byte instant its clock counts from.
mincer_ray's Pocket GBA core keeps a `.rtc` too. All of them arrive as the same two keys, and
`extract` puts each back in the shape its producer writes — down to the reserved size, which is a
whole 512-byte SD block on MiSTer and sixteen bytes on the Pocket, and the `.rtc` beside the save
where that is where the clock was. `convert` picks up a `.rtc` named after the save on its own, as
long as it is a plain file and not a link, and reads it as the core that `--from` and `--core` name
keeps it; `--rtc-file` names one anywhere.

To hand the save to something else, name it with `--to`: an app, a core, or an app and the core it
runs. Each gets its own file and its own clock layout, and its own `.rtc` where it keeps one.

```console
$ 1saves extract crystal.1saves --to retroarch --core mgba
crystal.1saves -> crystal.srm (save for mGBA in RetroArch, 32768 bytes)
clock -> crystal.rtc (48 bytes)
$ 1saves extract crystal.1saves --to mgba
crystal.1saves -> crystal.sav (save for mGBA, 32816 bytes)
```

Gambatte's `.rtc` is a special case worth knowing about. It stores the instant the clock counts
*from* rather than what it reads, in eight little-endian bytes under libretro and four big-endian
ones in OpenEmu's build (`--from openemu --core gambatte`). The cartridge clock follows the host's,
so `1saves` takes the counters as they stand when it reads the file, and carries that moment as the
anchor. Pass `--rtc-captured-at <epoch>` to read them at another moment. The choice moves the
reading, never the bytes: writing the sidecar back computes `captured_at − elapsed`, which cancels
the instant out. Every other `.rtc` records the instant itself, so it needs none of this. SameBoy's
also counts the CPU cycles into the current second, which no bundle keeps, so its clock comes back
up to a second behind where it was.

Two keys go on together, as `x.1sav.rtc` prescribes: that key for the portable reading anyone can
read, and `x.1sav.rtc.mbc3` or `x.1sav.rtc.s3511a` for the chip's own state, from which the footer
is regenerated byte for byte on the way out. Two dumps of that save taken hours apart now agree on
the save's digest and differ only on the clock, which is the truth about them. `--keep-rtc-inline`
restores the naive behaviour.

The reading is the chip's own clock on the Unix scale: an MBC3's counters as that long after 1970,
a Seiko chip's calendar as though it were UTC. It is never the host time stored beside them, which
is what the emulator advances the clock from and is on its own scale. That host time goes in the
chip's key, where rebuilding the footer needs it.

Most emulators stamp it in UTC. A MiSTer stamps it in local standard time counted as though it were
UTC, the zone's standard offset summer and winter alike, so a clock moved from a MiSTer to RetroArch
as it is runs a zone's worth of hours fast or slow. `--utc-offset` says how far a MiSTer's time is
from UTC, and the bundle keeps it in `source`, as the specification's `utc_offset`. Writing the
clock for an emulator on another scale then moves its anchor by the difference:

```console
$ 1saves convert crystal.sav --from gameboy-mister --system gbc --utc-offset -08:00
$ 1saves extract crystal.1saves --to retroarch --core mgba
crystal.1saves -> crystal.srm (save for mGBA in RetroArch, 32768 bytes)
clock -> crystal.rtc (48 bytes)
moved the clock's anchor +8 h, from the scale it was stamped on to mGBA in RetroArch's
```

Without it the clock goes as it always has, and `convert` and `extract` say what that costs. A
MiSTer save going back to a MiSTer needs nothing: it runs on the scale the bundle records. To write
for a MiSTer in another zone than the one the save came from, pass `--utc-offset` to `extract`.

A source that keeps less than the chip holds says so with null rather than a made-up value.
Gambatte's `.rtc` and the MiSTer core's packed footer keep no latched copy of the MBC3's
registers, and none of the GBA producers keeps the Seiko chip's alarm. A rebuild fills each null
the way the chip's page says to: the live registers for the latched copy, the power-on value for
the alarm.

A HuC-3 (Robopon, Pocket Family) is kept differently again, by every core that keeps one at all.
The MiSTer Gameboy cores and their Pocket ports pack its counters into the footer they keep an MBC3
in; Gambatte and VBA-M under RetroArch keep the instant its clock counts from in the `.rtc`, eight
bytes, the shape Gambatte keeps for an MBC3 too; the mGBA app appends the controller's whole
window, 136 bytes; the SameBoy app appends seventeen of its own, the counters and the alarm, and
VisualBoyAdvance-M 24, its origin first (read at a moment, as Gambatte's is, with
`--rtc-captured-at`). RetroArch's mGBA and SameBoy keep none, and OpenEmu's Gambatte will not load
a HuC-3 cartridge at all. Nothing in any of those bytes says
which chip wrote them. The cartridge does: pass the game's ROM with `--rom` and its header names the
chip, so `convert` reads a HuC-3's counters into `x.1sav.rtc.huc3` and `extract` puts them back
where each reader keeps them. Without the ROM, a clock is read as an MBC3's where its bits allow,
and a footer left in the save where they do not.

```console
$ 1saves convert robopon.srm --from retroarch --core gambatte --rom robopon.gbc
read the clock from robopon.rtc, using the time it was read
robopon.srm -> robopon.1saves (flat cartridge save, 1 part(s), 33292 bytes)
$ 1saves extract robopon.1saves --to mister
robopon.1saves -> robopon.sav (save for MiSTer, 33280 bytes)
```

`--to mister` needs no `--core`: the save's system says which cores, and MiSTer's Gameboy and SGB
cores lay a Game Boy save out alike. Any app that runs several cores for a system is taken at its
word the same way when they would all write the save alike, as every core RetroArch runs does for a
save with no clock.

The specification keys every other cartridge clock too: TPP1 and TAMA5 on the Game Boy, the Epson
and Sharp chips on the Super Famicom, and the N64's Joybus clock. `one-saves` has a type for each,
so `inspect` shows them and a producer can write them, but `convert` reads none of their emulators'
files yet. A footer for one of them stays in the save, as any tail this crate cannot identify does.

## Save memory layouts

A bundle holds the cartridge's save memory and nothing else, in the order the console addresses it,
and a medium addressed only in whole words, such as a serial EEPROM, with each word most significant
byte first. Cores keep it in files of their own shapes, and for four systems the shapes stop a
save moving:

- **Mega Drive.** Most cartridges put their SRAM on the odd byte lane of the 16-bit bus. Genesis
  Plus GX, PicoDrive and clownmdemu keep the whole address window with the other lane filled;
  BlastEm and MiSTer keep the SRAM's own bytes. A MiSTer handed Genesis Plus GX's file sees no save,
  and Genesis Plus GX handed a MiSTer's sees garbage. Every core keeps an EEPROM as its own bytes.
- **GBA.** gpSP and SkyEmu pad every save to 128 KiB, SkyEmu keeps an EEPROM's eight-byte blocks
  back to front, VBA Next keeps an EEPROM 128 KiB into its file, and a MiSTer reads a 4 Kbit EEPROM
  only from a file of 8 KiB.
- **DS.** melonDS, melonDS DS and NooDS keep the card's chip as it is. DeSmuME pads it to a size
  of its own and appends 122 bytes, and keeps a 1 Mbit EEPROM as 256 KiB; SkyEmu pads every chip
  to 8 MiB with 0x00. A DS save names no chip, so its length has to be right, and only the game
  says it for those two: pass `--rom`, or the game's code with `--nds-game AMCE`. Without either, a
  file whose length says nothing goes into the bundle as it came, as an `aux` part whose `filename`
  is the file's name, rather than as a save of the wrong chip. That includes a dump from a tool
  `--from` does not name whose upper half is erased or repeats its lower, which a chip half its
  length makes too.
- **Game Boy MBC7.** Kirby Tilt 'n' Tumble and Command Master keep their saves in a serial EEPROM of
  16-bit words, which the chip shifts out most significant bit first. mGBA, the MiSTer and Pocket
  cores and a GBxCart RW keep each word in that order; SameBoy, Gearboy and Epilogue's GB Operator
  keep it the other way round, and TGB Dual and DoubleCherryGB pad the chip to 8 KiB. `--from
  gboperator` and `--to gboperator` read and write the Operator's.

`convert` takes the memory out of the file its core keeps, and `extract` lays it out as the reader
keeps it, from `one-saves-registry`'s record of each core. Each core gets its own file back byte for
byte, and a save goes from any of them to any other:

```console
$ 1saves convert psiv.srm --from retroarch --core genesis-plus-gx --system genesis
$ 1saves extract psiv.1saves --to mister
psiv.1saves -> psiv.sav (save for MegaDrive_MiSTer in MiSTer, 65536 bytes)
```

Spreading a Mega Drive save out for Genesis Plus GX or PicoDrive needs to know whether the cartridge
has SRAM or an EEPROM, which its header says and the save does not. Pass the ROM with `--rom`, to
`convert` or to `extract`. Without it, a save of 256 bytes or less is taken for an EEPROM, which
covers the 128- and 256-byte chips nearly every EEPROM cartridge has, and anything longer for SRAM,
and `extract` says so; Frank Thomas Big Hurt Baseball's 8 KiB EEPROM is one that needs the ROM. A
GBA ROM says which chip it links the library of, which is what cuts gpSP's and SkyEmu's padding off.
A Game Boy save of 256 bytes is an MBC7's EEPROM whatever else is known, but TGB Dual's and
DoubleCherryGB's 8 KiB is told from a cartridge's 8 KiB of RAM only by the ROM.

A bundle written before this kept Genesis Plus GX's file as it was. `extract` recognises one by the
lane its core fills and lays it out like any other. An MBC7 bundle written before this from SameBoy, Gearboy or
the Operator holds each word the other way round, and nothing in it says so; converting the
original file again puts it right.

## Conformance

`one-saves` passes the [conformance corpus][corpus] published alongside the specification: all 79
valid cases, all 18 round-trip ones and all 245 invalid ones, vendored under
[`crates/one-saves/tests/conformance/`](crates/one-saves/tests/conformance).

A green corpus run is deliberately not full coverage, and its README says so. The four properties
no single file can express are tested directly:

- **Determinism** — every valid case is decoded, re-encoded, and asserted byte-identical.
- **Nesting depth** — a bundle one level past the cap is built and asserted rejected.
- **Unknown values round-trip** — a name or key the decoder does not recognise survives re-encoding.
- **Decoder versus schema** — an integer key from a later minor version is *rejected* by the schema
  of the version this crate implements and *accepted and round-tripped* by a shipped decoder. The
  crate has both modes.

## Determinism

A bundle's content hash is the identifier a content-addressable store keys on, so it has to be a
function of what the bundle says and not of how a producer chose to say it. Two things get it
there, and both are enforced:

- the encoding is deterministic per [RFC 8949 §4.2][det], so a given value has one spelling;
- the data model offers one way to say each thing, so absence is the only empty and the only
  default, and every epoch is whole seconds.

Breaking either is malformed rather than merely unusual, because a consumer that accepted both
spellings would compute two content hashes for one save.

The deterministic CBOR layer is [`dcbor`], which implements the dCBOR application profile. One
divergence is worth knowing: dCBOR adds rules on top of RFC 8949 §4.2 — numeric reduction and a
restricted simple-value set — so a bundle whose *extension value* carries a float or `undefined`
is valid per the specification and rejected by this crate.

## Building

```console
cargo build --workspace
cargo test --workspace
```

There is a [`just`](https://just.systems) file for the rest. `just check` runs what CI runs, in
the order CI runs it, so a green run locally means a green run there:

```console
just            # list the recipes
just check      # fmt, lint, tests, docs, and the registry drift check
just fixtures   # the converters against the real emulator saves under data/
just states ~/ROMs:~/states   # the state readers against real states, read where they lie
```

States stay out of the repository, since a state holds the game's own code beside the player's
progress, so `just states` reads them from the folders it is given, separated as `PATH` is.

The registry data under `crates/one-saves-registry/data/` is synced from the registry pages at
[docs.1retro.com][spec], whose source the recipe fetches into `target/spec`:

```console
just sync-registries              # fetch the specifications, then sync from them
just sync-registries ../my-docs   # or sync from a checkout of your own
```

`just registries` rebuilds the Rust tables from the JSON already in the repository instead, which
is what CI checks. Nothing at build time needs either form.

## Status

Tracking version 0.14 of the specification, which is **not yet stabilized**. Until the spec reaches
1.0, breaking changes happen in place under the same bundle tag.

## License

Apache-2.0. See [LICENSE](LICENSE).

[spec]: https://docs.1retro.com/specifications/universal-saves-format/
[corpus]: https://github.com/one-retro/docs/tree/main/conformance
[det]: https://datatracker.ietf.org/doc/html/rfc8949#name-deterministically-encoded-c
[`dcbor`]: https://docs.rs/dcbor
