# one-saves-convert

Convert emulator saves, memory cards and save states to and from the [Universal Saves Format][spec].

[`one-saves`](https://docs.rs/one-saves) is the container; this crate is the half that knows about
real hardware.

| Format | Extensions | Filesystem crate | Feature |
| ------ | ---------- | ---------------- | ------- |
| Flat cartridge saves | `.srm` `.sav` `.eep` `.fla` `.sa1` | — | always |
| Sega CD backup RAM | `.brm` | — | always |
| DS card saves: the chip, DeSmuME's `.dsv`, SkyEmu's, Action Replay DS, no$gba and DSXS files, a DraStic state's | `.sav` `.srm` `.dsv` `.duc` `.dss` | — | always; DSXS and DraStic, `nds-zlib` |
| 3DS saves: a save manager's or an emulator's files, a card's save memory, a console's SD files, in `three_ds` | a folder; `.sav` for a card | — | always |
| Wii saves: a title's files, and a console's `data.bin` export, in `wii` | a folder; `.bin` for an export | — | always; the files in an export, `wii-export` |
| Triforce saves: an arcade cabinet's memory and its players' cards, as Dolphin keeps them, in `triforce` | `tribackup_*.bin` `tridimm_*.bin` `tricard_*.bin` | — | always |
| 64DD disk saves | `.ram`, or a whole disk: `.ndd` `.ndr` `.disk` `.disk_save` | [`n64dd-disk`](https://docs.rs/n64dd-disk) | always |
| PS1 memory cards | `.mcr` `.mcd` `.gme` `.vgs` `.vmp` | [`ps1-memcard`](https://docs.rs/ps1-memcard) | `ps1` |
| N64 Controller Paks, of one bank or many | `.mpk` `.pak` | [`n64-cpak`](https://docs.rs/n64-cpak) | `n64` |
| GameCube memory cards | `.raw` `.gcp`; `.gci` through `card::read_save`, or a folder of them through `card::read_folder` | [`gc-memcard`](https://docs.rs/gc-memcard) | `gc` |
| Dreamcast VMU | `.bin` | [`dreamcast-vmu`](https://docs.rs/dreamcast-vmu) | `vmu` |
| PS2 memory cards | `.ps2`, with or without ECC spare | [`ps2-memcard`](https://docs.rs/ps2-memcard) | `ps2` |
| Neo Geo memory cards and a Neo Geo CD's memory | `.neo`, bare or in a MiSTer save | [`neogeo-memcard`](https://docs.rs/neogeo-memcard) | `neogeo` |
| RetroArch, mGBA, DuckStation and DeSmuME save states | `.state*`, `.ss0`…`.ss9`, DuckStation's `.sav`, `.ds0`…`.ds9` `.dst` | — | `states` |
| Screenshots | `.png` `.jpg` | — | always |

A backup RAM is wrapped whole: its volume footer is read as a signature, which settles `system`
and nothing else, and its filesystem is not taken apart. That is why it sits with the flat saves
and has no crate of its own.

A Neo Geo CD takes no card and keeps its saves in an 8 KiB one built into the console. A card is
read as that, under `neogeo-cd` and the `internal` role, when `CardOptions::system` says so, or
when it is the 8 KiB card in a MiSTer save, which the core holds only in CD mode. A bare card does
not say what wrote it, so without either it is read as a cartridge console's, under `neogeo`.

Every format reads and writes. No filesystem is implemented here: each lives in a crate of its own,
because a memory card is a reusable format and nothing about reading one needs this container. What
is here for each is the adapter — the mapping between a card's saves and a bundle's nested parts.

A save state is not a save, and `state` keeps them apart: it reads an emulator's state file into a
`state` bundle naming the core the state loads into, and rebuilds the file only for an emulator
that runs that core. The core's data is the state part, uncompressed and out of whatever the
emulator wrapped around it. A screenshot rides beside it as an image, a PNG where the emulator kept
a bare framebuffer; mGBA's in-game save is a save part of its own, and its cheats an extension key
on the state part. RetroArch's file does not name its core, so `StateOptions::source` has to.

A DS save names no chip, so its payload is the whole chip and its length says which. `nds` takes
the chip out of whatever it arrived in and fits it to the card: from the game where `NdsOptions::chip`
says, which `rom::nds_save_length` answers from the game code. Otherwise the file's length says it
only for a core that keeps the chip at its own length (melonDS, melonDS DS and NooDS), or where no
chip half as long could have made the file: one whose upper half is erased, or repeats its lower,
could be either. A file it cannot tell the chip of, such as SkyEmu's 8 MiB, is carried as it came,
as an `aux` part, and so is a NAND card's.

A 3DS save reaches a producer in one of three forms, and `three_ds` reads and writes each as it
came. `read_backup` takes the decrypted files of the save archive and extdata, as Checkpoint, JKSM,
Citra and Azahar keep them, with the archives' formats, empty directories and secure value where
the caller has them. `metadata` reads the file each emulator keeps an archive's format in, and
`metadata_file` writes one. `read_dump` takes a game card's save memory and the encrypted files off a
console's SD card, which it binds to that console by the `<id0>` in their path. Nothing here turns
one form into another: that takes the console's keys. The crate touches no file system, so a
caller walks the folder and hands over each file with its path.

A Wii save is the files of its title's directory, or the `data.bin` a console exports to its SD card,
and `wii` reads and writes each. `open_export` takes the files out of an export, which is encrypted
under a key every Wii shares. They are the form to carry: a console signs each export with a new key,
so two exports of one save never hash alike. Nothing here makes an export, which only a console's own
key signs. `dolphin_permissions` reads the permissions Dolphin keeps beside its NAND. A Virtual Console
title's save holds another system's save memory: `virtual_console_file` finds it for the N64 and the
Super NES, and `n64::wrap_virtual_console` reads the N64's. The emulator in the title is what wrote that
memory, and `virtual_console_source` is the `source` that says so.

A Triforce is an arcade board built on the GameCube, and `triforce` reads and writes the files Dolphin
keeps for its games. The cabinet's memory is a save, and so is each player's card, since a player takes
one from cabinet to cabinet; the cabinet with the cards in it is a device of them. `parse_name` says
which game a file is for and what it holds. A file shorter than its memory is carried as it is, and an
empty one, or the blank IC card Dolphin gives a player who has none, is left out.

Also here: ROM header parsing for Game Boy, GBC, GBA, N64, DS, SNES, NES and Mega Drive; DAT catalog
resolution in both the Logiqx XML and ClrMamePro shapes; and emulator profiles, so `--from mgba`
knows what to write in a bundle's `source`.

## What a card becomes

A card is a bundle whose `card` map holds the card's own properties and whose parts are one nested
bundle per save, each carrying that save's directory entry verbatim. Extracting one save is then a
byte copy rather than a re-encode. What a console keeps on the card for itself — a PS2's browser
history, its network settings, a system update — is no game's save, so it rides beside them as
`system` parts, one per file or directory, and every save on a card is a game's.

Every format round-trips: a card read into a bundle and written back out is one a console loads
exactly as it loaded the original — every directory in its order, every entry, every byte of every
file. It is not the same bytes. A writer allocates its own blocks, where a console's placement
depends on everything ever written to the card, and leaves free blocks erased rather than holding
whatever a deleted save left — keep a `card-image` part if you need those.

A MiSTer NeoGeo save holds a cabinet's backup RAM as well as its card. Where the RAM holds anything,
the save reads as a `device`: the RAM, naming the game the BIOS recorded in it, and the card, or
for the two cartridges with RAM of their own that RAM instead. It writes back as the MiSTer save.
The card in it is 2 KiB, which is all the core addresses in cart mode, whatever its header claims.

A card with nothing on it is carried as a single `card-image` part, and `card::blank` makes one
from nothing: any size the format comes in (`card::sizes`), a GameCube card for a Japanese console's
Shift-JIS, and a Saturn volume or Neo Geo card wrapped as Yabause or a MiSTer keeps it.
`card::blank_like` empties a card the way formatting it on a console would, keeping its size.

A PICO-8 save is a cart's data, the 256 bytes of PICO-8's memory at `0x5e00`, and that memory is
what a bundle holds. Every runtime that keeps a file of it writes it as `<id>.p8d.txt`, 8 lines of
hex, so that is the file it is written as for any reader (`pico8`). The P8 core for the MiSTer
keeps a block per id in each cart's `.sav`, which is a file of several games' saves rather than a
layout: `entries::read` hands each block over as the `.p8d.txt` it would be on its own, and
`entries::write` puts one back where it was, the others untouched.

## Features

Everything optional is a feature. `icon`, `archive`, `states`, `zstd` and `multithread` are off by
default; the rest are on. The five that are off are the ones that would make a consumer compile
something it may have no use for — compression libraries, a PNG encoder and a set of atomic
refcounts. `saturn-gzip` is a compression library that is on, because without it a Saturn cart
standalone Mednafen wrote cannot be read at all.

| Feature | What it is | What it brings |
| ------- | ---------- | -------------- |
| `cards` | All seven card formats at once | the seven below |
| `ps1` `n64` `gc` `vmu` `ps2` `neogeo` `saturn` | One card format each | that format's crate, and nothing else |
| `saturn-gzip` | A Saturn volume that arrived gzipped, as standalone Mednafen writes a Backup RAM Cart; brings `saturn` with it | `flate2` on `zlib-rs`, pure Rust |
| `dat` | The `dat` module: resolving a digest through a DAT catalog | `datary`, and the XML reader, derive macro and proc-macro chain under it |
| `dat-cmpro` | The ClrMamePro syntax as well as Logiqx XML | `winnow` |
| `rom` | The `rom` module: ROM headers and digests | `crc32fast`, `md-5`, `sha1`, `sha2` |
| `shift-jis` | Titles a console stored in Shift-JIS | `encoding_rs` |
| `zstd` (off) | The states an emulator compresses with zstd; brings `states` with it | `zstd`, and the C library it compiles |
| `icon` (off) | Decoding a console's icon to PNG for `x.1sav.icon` | `png`, and a deflate encoder |
| `archive` (off) | The `archive` module: reading a card, or the loose saves off one, out of a `.zip` | `zip`, and a deflate decoder |
| `nds-zlib` | A DS save a DSXS file gzipped or a DraStic state holds | `flate2` on `zlib-rs` |
| `wii-export` | The files in a Wii's `data.bin`; without it an export is still carried whole | `aes`, `md-5` |
| `states` (off) | Reading and writing RetroArch's, mGBA's, DuckStation's and DeSmuME's save states | `flate2` and `png`; with `zstd`, a DuckStation state as DuckStation compresses it by default |
| `multithread` (off) | Forwarded to `one-saves`: `Arc` rather than `Rc` under `dcbor` | nothing — it makes what this crate returns `Send` and `Sync` |

Flat saves, detection, profiles and clock handling are always present: they are what this crate is,
and they depend on nothing but `one-saves`. With everything off, the crate builds against
`one-saves`, `one-saves-registry` and `dcbor` alone.

`Format` keeps every variant whichever card features are on, so a downstream `match` compiles the
same way in every build. What a format's feature takes away is the reader and the writer:
`card::read` and `card::write` then return `Error::Unsupported`, and `detect` can no longer
recognise that format by its **signature**. Its extensions still resolve, so a `.mcr` handed to a
build without `ps1` is named as a PS1 card and refused rather than misread; what such a build
cannot do is tell a card dumped under an ambiguous name — `.bin`, `.srm` — from the flat save those
usually mean.

Without `dat-cmpro` a ClrMamePro catalog is refused, and the error names the feature that would
have read it rather than reporting the file as broken.

```toml
one-saves-convert = { version = "0.13", default-features = false, features = ["ps1", "zstd"] }
```

[spec]: https://docs.1retro.com/specifications/universal-saves-format/
