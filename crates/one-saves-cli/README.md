# one-saves-cli

The `1saves` command-line tool: move retro saves and memory cards in and out of the
[Universal Saves Format][spec].

```console
$ cargo install one-saves-cli
```

## Commands

```console
$ 1saves convert card.mcr --from duckstation
card.mcr -> card.1saves (PS1 memory card, 3 save(s), 25525 bytes)

$ 1saves convert pokemon.srm --from mgba --rom pokemon_red.gb --dat No-Intro_GB.dat
identified as "Pokemon - Red Version (USA, Europe)"

$ 1saves inspect card.1saves     # everything it says, down to each save on a card
$ 1saves verify card.1saves      # structure, every digest, and the encoding
$ 1saves hash card.1saves        # content hash, which is the hash of the file
$ 1saves extract card.1saves     # write it back out as the card it came from
$ 1saves extract card.1saves --part 1   # pull one save out as its own bundle
$ 1saves profiles                # what --from accepts
```

A bundle is whatever file someone handed over, so `extract` checks it before writing any of it:
every digest, down to each save on a card, and nothing at all is written from a bundle that does not
match itself — `verify` says which part. An output is never written over an existing file without
`--force`, and never through a link: with `--force` a link at the output is replaced, not followed.
A clock or a thumbnail picked up from beside the input is read only when it is a plain file, since
the user named the input and not it.

A Saturn's internal memory brings the rest of its set along. Mednafen and Beetle Saturn keep a game's
cart in a `.bcr` and the console's clock in a `.smpc` beside it, and `convert` makes the three one
device, which `extract` writes back as the same three files:

```console
$ 1saves convert "NiGHTS.bkr"
read NiGHTS.bcr beside it
read NiGHTS.smpc beside it
NiGHTS.bkr -> NiGHTS.1saves (Saturn backup RAM, 2 component(s), 18454 bytes)
```

A 64DD disk's save is its RAM area. `convert` takes it as the `.ram` mupen64plus, Project64 and
MiSTer keep, or out of a whole copy of the disk, as another emulator keeps one, in the retail
layout or MAME's. Where ares's drive clock is beside it, as `Nintendo 64DD.rtc` in a saves folder,
the two make an N64 device. `extract` writes the `.ram` back, or with `--onto` and the disk's image,
a copy of the disk holding the save:

```console
$ 1saves convert "Mario Artist.ram" --rom "Mario Artist.ndd" --dat No-Intro_64DD.dat
$ 1saves extract "Mario Artist.1saves" --onto "Mario Artist.ndd" -o "Mario Artist.ndr"
```

A DS save names no chip, so it has to be as long as the card's. Where the file does not say,
`--rom` or the game's code does, and `extract` writes each core's file back:

```console
$ 1saves convert "Explorers of Sky.srm" --from retroarch --core skyemu --nds-game C2SE
$ 1saves extract "Explorers of Sky.1saves" --to retroarch --core desmume
Explorers of Sky.1saves -> Explorers of Sky.dsv (save for DeSmuME in RetroArch, 262266 bytes)
```

Dolphin keeps a GameCube card as a folder unless told otherwise, `GC/<region>/Card A`, with a `.gci`
in it for each save. `convert` takes the folder and makes the bundle a raw card of the same saves
would be, so `extract` writes a `.raw` from it, or with `--to gci` a folder, whichever the card came
as. `--role memcard-2` says the card was slot B's:

```console
$ 1saves convert "GC/USA/Card A" --from dolphin
GC/USA/Card A -> GC/USA/Card A.1saves (GameCube GCI folder, 2 save(s), 123702 bytes)
$ 1saves extract "GC/USA/Card A.1saves" --to gci -o "Card A"
GC/USA/Card A.1saves -> Card A (GameCube GCI folder, 2 save(s))
$ 1saves extract "GC/USA/Card A.1saves" -o card.raw
GC/USA/Card A.1saves -> card.raw (GameCube memory card, 16777216 bytes)
```

The files are named as Dolphin names them. With `--force` they go into a folder already there, where
a save it has already is written over in the file it is in, since Dolphin loads only the first of two.
A folder holding two files of one save, a file cut short or more than a card has room for is refused
rather than read in part. F-Zero GX and Phantasy Star Online sign a save for the card it is on and
refuse it on any other, so a `.raw` has theirs signed for it, as Dolphin signs them for a folder.

One `.gci` on its own, as Dolphin and card managers export a save and people share one, makes a card
holding that save. `extract --to gci` writes the file back where `--output` names a `.gci`, and a
folder with the file in it otherwise:

```console
$ 1saves convert melee.gci
melee.gci -> melee.1saves (GameCube GCI, 1 save(s), 90554 bytes)
$ 1saves extract melee.1saves --to gci -o back.gci
melee.1saves -> back.gci (GameCube GCI, 90176 bytes)
```

A 3DS save is a folder. One a save manager backed up is read as the archive the folders above it
name, JKSM's `Saves` or `ExtData` and Checkpoint's `saves` or `extdata`, and `--extdata` carries
the extdata beside the save archive. Citra's and Azahar's folders are read the same way, with the
format each emulator keeps for an archive: `00000001.metadata` beside the save archive's folder,
and `metadata` inside the extdata's. `extract` writes that format beside each folder, as
`savedata.metadata` and `extdata.metadata`, and reads it back from there. A folder off a
console's SD card, under `Nintendo 3DS`, is kept encrypted and bound to that console. A card's
save memory is a file `--system 3ds` names.
`extract` writes each back as the folders it came in:

```console
$ 1saves convert "JKSV/Saves/Dragon Quest VIII/2034.02.05_14.21.48" \
    --extdata "JKSV/ExtData/Dragon Quest VIII/2034.02.05_14.21.48" -o dq8.1saves
$ 1saves extract dq8.1saves -o dq8
dq8.1saves -> dq8 (3DS save, 2 file(s))
```

A Wii save is the files of one title. `convert` takes the title's folder out of Dolphin's NAND, or a
backup SaveGame Manager GX made, and names each file as the console does, where the tool spelled `:`
as `__3a__` or `&cl;`. A folder named for its title, as Dolphin's is, says which title it is, and the
`fst.bin` at the NAND's root has the files' permissions. It takes the `data.bin` a console exports to
its SD card too, by whatever name, and opens it for the files in it. Signing an export takes a
console's key, so one that has to go back through a Wii's own menu is carried whole, with
`--keep-export`. Some games keep files of their own on the card, and `--sd-files` carries those beside
the save:

```console
$ 1saves convert Wii/title/00010000/524d4745 -o galaxy.1saves
$ 1saves convert majora.bin
majora.bin -> majora.1saves (Wii save files, 2 part(s), 323986 bytes)
$ 1saves extract majora.1saves -o majora
note: a folder has no place for the files' permissions, which the bundle keeps; Dolphin gives them its own
majora.1saves -> majora (Wii save, 2 file(s))
$ 1saves convert card/private/wii/title/RSBE/data.bin --sd-files card/private/wii/app/RSBE
```

A Virtual Console title's save is a Wii's like any other, and `--system n64` or `--system snes` takes
the cartridge's save memory out of it instead, for an emulator of that console:

```console
$ 1saves convert majora.bin --system n64 -o majora-n64.1saves
majora.bin -> majora-n64.1saves (N64 flash-1m save out of a Virtual Console title, 1 part(s), 131229 bytes)
```

The emulator inside the title wrote that memory, so the bundle's `source` names it, `wii-vc-n64` or
`wii-vc-snes` in `virtual-console` on a `wii`, whatever ran the title.

Dolphin keeps what a Triforce arcade game saves in its `Triforce` folder, in files named for the game.
Name the game's `tribackup` for its cabinet, and the cards beside it come along as one device; or name a
`tricard` for one player's card, which is a save of its own. The folder will do where one game has
saved in it. `extract` writes the files back, into a new folder or with `--force` into Dolphin's:

```console
$ 1saves convert Triforce/tribackup_GGGE6E.bin --from dolphin -o fzero-ax.1saves
Triforce/tribackup_GGGE6E.bin -> fzero-ax.1saves (Triforce save, GGGE6E, 2 component(s), 3152076 bytes)
$ 1saves extract fzero-ax.1saves -o Triforce --force
fzero-ax.1saves -> Triforce (Triforce save, GGGE6E, 3 file(s))
$ 1saves convert Triforce/tricard_GLLP6E_slot1.bin --role ic-card-2   # for the other player's reader
```

An Action Replay DS file, DeSmuME's `.dsv`, a no$gba or DSXS file and a DraStic state are known
by what they open or end with. A DeSmuME state converts as a state; `--in-game-save` reads the save
inside it instead.

`new` makes an empty, formatted card, written as the file an emulator or a flash cart loads:

```console
$ 1saves new gc MemoryCardA.USA.raw --size 1019
empty GameCube memory card -> MemoryCardA.USA.raw (1019 blocks, 64 Mbit, 8388608 bytes)

$ 1saves new ps2 Mcd002.ps2              # Sony's 8 MB card, spare areas and all
$ 1saves new gc MemoryCardA.JAP.raw --shift-jis   # for a Japanese console
$ 1saves new saturn cart.bcr --size 512K --layout wide   # as Yabause keeps a cart
$ 1saves new neogeo game.sav --layout mister   # as the MiSTer core keeps a card
$ 1saves new vmu blank.1saves            # a bundle holding the card, rather than the card
```

`--from` names either a producer (`mgba`, `duckstation`, `pcsx2`, or any of the apps and 200 cores
in the registry) or an input format (`ps1`, `raw`). A producer says who wrote the bytes; the format
is still detected from the bytes themselves.

A bundle's `source` names three layers: the app, the core it ran, and the platform under it.
`--from retroarch` names only the app, so add the rest when you know them:

```console
$ 1saves convert crystal.srm --from retroarch --core gambatte --platform muos
```

Each is written as its registry slug, whatever it was called on the command line, and checked: a
core the app cannot run is refused. A producer neither registry lists — a flash cartridge, a
cartridge reader — is left out of `source` rather than given a reverse-DNS name `1saves` does not
own, so its profile settles only the device kind and the system. `1saves profiles` shows which is
which.

`--rom` reads a ROM's header for a title and product code and hashes it; `--dat` resolves that
digest against a No-Intro, Redump or TOSEC catalog to get a canonical name.

## Features

All on by default. Turning one off drops what it carries, and the dependencies under it, from the
binary.

| Feature | What it carries | What comes off |
| ------- | --------------- | -------------- |
| `cards` | all seven card formats | the seven crates below |
| `ps1` `n64` `gc` `vmu` `ps2` `neogeo` `saturn` | one card format each | that format's crate, and nothing else |
| `saturn-gzip` | a Saturn cart standalone Mednafen gzipped | `flate2` and `zlib-rs` |
| `wii-export` | the files in a Wii's `data.bin`; `--keep-export` works without it | `aes` |
| `archive` | a card, or loose saves, read straight out of a `.zip` | `zip` |
| `states` | RetroArch's, mGBA's and DuckStation's save states | `flate2` and `png` |
| `dat` | `--dat FILE` | `datary` and the XML reader, derive macro and proc-macro chain under it |
| `dat-cmpro` | the ClrMamePro syntax for `--dat` | `winnow` |
| `rom` | `--rom FILE` | `crc32fast`, `md-5`, `sha1` |
| `zstd` | reading an emulator state zstd compresses | `zstd` and the C library it compiles |

`dat` implies `rom`: a catalog is looked up by the ROM's digest, so `--dat` has nothing to resolve
without `--rom`. A bundle compresses nothing, so `zstd` is about emulator states alone.

A card format that is off is still **named**. `inspect`, `verify` and `hash` read a bundle of it
unchanged, and `convert` and `extract` refuse in these words rather than guessing:

```console
$ 1saves convert card.mcr
1saves: this is a PS1 memory card, and this build has the `ps1` feature off, so it can
        name the format and not read or write it
```

What such a build cannot do is tell that format's dump from a flat save when the extension is
ambiguous — `.bin`, `.srm` — because the reader that knows the signature is what came off.

```console
$ cargo install one-saves-cli --no-default-features --features ps1,zstd
```

[spec]: https://docs.1retro.com/specifications/universal-saves-format/
