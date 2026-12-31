//! Convert emulator saves, memory cards and save states to and from the Universal Saves Format.
//!
//! The format itself is [`one-saves`](https://docs.rs/one-saves); this crate is the half that
//! knows about real hardware. It reads what emulators and cartridge readers actually write, and
//! writes it back.
//!
//! | Format | Filesystem crate | Feature |
//! | ------ | ---------------- | ------- |
//! | Flat cartridge saves (`.srm`, `.sav`, `.eep`, `.fla`) | — | always |
//! | 64DD disk saves (`.ram`, or a whole disk in either layout), in [`n64dd`] | [`n64dd_disk`] | always |
//! | PS1 memory cards (`.mcr`, `.mcd`, `.gme`, `.vgs`, `.vmp`) | [`ps1_memcard`] | `ps1` |
//! | N64 Controller Paks (`.mpk`, `.pak`), of one bank or many | [`n64_cpak`] | `n64` |
//! | N64 cartridge saves (`.eep`, `.sra`, `.fla`), and a libretro core's `.srm` of every chip and pak | [`n64_cpak`], for the paks | always; the `.srm`, `n64` |
//! | DS card saves: the chip, DeSmuME's `.dsv`, SkyEmu's, Action Replay DS, no$gba and DSXS files, and a DraStic state's, in [`nds`] | — | always; DSXS and DraStic, `nds-zlib` |
//! | GameCube memory cards (`.raw`, `.gcp`), a save off one (`.gci`) in [`card::read_save`], and Dolphin's folder of them in [`card::read_folder`] | [`gc_memcard`] | `gc` |
//! | Dreamcast VMU (`.bin`) | [`dreamcast_vmu`] | `vmu` |
//! | PS2 memory cards (`.ps2`, with or without ECC) | [`ps2_memcard`] | `ps2` |
//! | Neo Geo memory cards and a Neo Geo CD's memory (`.neo`, bare or in a MiSTer save) | [`neogeo_memcard`] | `neogeo` |
//! | Saturn backup RAM (`.bkr`, `.bcr`), and Mednafen's three files a game as a device | [`saturn_backup`] | `saturn`; a gzipped cart, `saturn-gzip` |
//! | 3DS saves: a save manager's or an emulator's files, a card's save memory, a console's SD files, in [`three_ds`] | — | always |
//! | Wii saves: a title's files, as Dolphin and SaveGame Manager GX keep them, and a console's `data.bin` export, in [`wii`] | — | always; taking the files out of an export, `wii-export` |
//! | Triforce saves: an arcade cabinet's memory and its players' cards, as Dolphin keeps them, in [`triforce`] | — | always |
//! | RetroArch, mGBA and DuckStation save states, in [`state`] | — | `states` |
//! | Screenshots on their own (`.png`, `.jpg`), in [`screenshot`] | — | always |
//!
//! Every card format reads and writes. No filesystem is implemented here: each lives in a crate of
//! its own, because a memory card is a reusable format and nothing about reading one needs this
//! container. What [`card`] holds is the adapter per format — the mapping between a card's saves
//! and a bundle's nested parts — and nothing else.
//!
//! # Clock state
//!
//! Emulators append real-time-clock state to the saves of cartridges that have a clock — Pokémon
//! Crystal, the Zelda Oracle pair, Pokémon Ruby and friends — and nothing in the file says where
//! the save memory ends. That footer carries a live timestamp, so left inline it gives the save a
//! content hash that moves every time the clock does.
//!
//! [`rtc`] splits it out: the save part becomes the bare save memory, and the clock moves into
//! the header's extension keys — `x.1sav.rtc` for the portable instant and `x.1sav.rtc.mbc3` for
//! the chip's own state, so extraction hands the emulator back exactly the file it wrote.
//!
//! A console's own clock rides on a device's header instead, since every game on the console
//! reads it: a Saturn's SMPC beside its backup RAM, a 64DD drive's beside a disk's save. Where an
//! emulator keeps one in a file of its own, as ares does, [`console_clock`] reads it.
//!
//! Every card format here round-trips: a card read into a bundle and written back out is the
//! same card. What that does **not** promise is byte-exact fidelity through a *rebuild* on PS2,
//! where a writer reallocates the filesystem; keep a `card-image` part if you need that.
//!
//! # Features
//!
//! Everything optional is a feature. Those below are on by default but the ones marked off, which
//! compile something a consumer of saves alone has no use for.
//!
//! | Feature | What it is | What it brings |
//! | ------- | ---------- | -------------- |
//! | `cards` | All seven card formats at once | the seven below |
//! | `ps1` `n64` `gc` `vmu` `ps2` `neogeo` `saturn` | One card format each | that format's crate, and nothing else |
//! | `saturn-gzip` | A Saturn volume standalone Mednafen gzipped; brings `saturn` | `flate2` on `zlib-rs` |
//! | `nds-zlib` | A DS save a DSXS file gzipped or a DraStic state holds | `flate2` on `zlib-rs` |
//! | `dat` | The `dat` module: resolving a digest through a DAT catalog | `datary`, an XML reader and a derive macro |
//! | `dat-cmpro` | The ClrMamePro syntax as well as Logiqx XML | `winnow` |
//! | `rom` | The `rom` module: ROM headers and digests | `crc32fast`, `md-5`, `sha1`, `sha2` |
//! | `wii-export` | The files in a Wii's `data.bin` | `aes`, `md-5` |
//! | `shift-jis` | Titles a console stored in Shift-JIS | `encoding_rs` |
//! | `icon` (off) | Decoding a console's icon to PNG for `x.1sav.icon` | `png` |
//! | `archive` (off) | Reading a card, or loose saves, out of a `.zip` | `zip` |
//! | `states` (off) | Reading and writing save states | `flate2`, `png` |
//! | `zstd` (off) | The states an emulator compresses with zstd; brings `states` | `zstd`, and the C library it compiles |
//! | `multithread` (off) | Forwarded to [`one_saves`]: `Arc` rather than `Rc` under `dcbor` | nothing |
//!
//! Flat saves, 64DD disks, DS, 3DS, Wii and Triforce saves, detection, profiles and [`rtc`] are always present:
//! they are what this crate is, and they depend on nothing but [`one_saves`] and [`n64dd_disk`].
//!
//! [`Format`] keeps every variant whichever card features are on, so a downstream `match` compiles
//! the same way in every build. What a format's feature takes away is the reader and the writer:
//! [`card::read`] and [`card::write`] then return [`Error::Unsupported`], and
//! [`detect`](detect()) can no longer recognise that format by its **signature** — its extensions
//! still resolve, so a `.mcr` is named as a PS1 card and refused rather than misread.

// docs.rs builds with `--cfg docsrs` on nightly, which is what puts the feature badge on the two
// modules below. Nothing else sets it, so a stable build never sees the nightly attribute.
#![cfg_attr(docsrs, feature(doc_cfg))]

#[cfg(feature = "archive")]
pub mod archive;
pub mod card;
pub mod console_clock;
#[cfg(feature = "dat")]
#[cfg_attr(docsrs, doc(cfg(feature = "dat")))]
pub mod dat;
pub mod detect;
pub mod entries;
pub mod error;
#[cfg(feature = "icon")]
mod icon;
mod label;
pub mod layout;
pub mod n64;
pub mod n64dd;
pub mod nds;
pub mod pico8;
pub mod profile;
pub mod raw;
#[cfg(feature = "rom")]
#[cfg_attr(docsrs, doc(cfg(feature = "rom")))]
pub mod rom;
pub mod rtc;
pub mod screenshot;
pub mod state;
pub mod three_ds;
pub mod triforce;
pub mod wii;

pub use card::CardOptions;
pub use detect::{Format, detect};
pub use error::{Error, Result};
pub use profile::{Profile, profile};
pub use raw::RawOptions;

/// Refuses to act on a bundle of a shape this version does not define.
///
/// What such a bundle's parts mean is a later version's to say. A decoder keeps it, and nothing
/// here walks its parts, restores a save out of it or rebuilds a card from it on a guess.
/// [`raw::unwrap_part`] still hands over a part named by its `id`, which takes no guess.
pub(crate) fn refuse_an_unknown_shape(bundle: &one_saves::Bundle) -> Result<()> {
    match bundle.shape() {
        one_saves::Shape::Unknown(shape) => Err(Error::NotConvertible(format!(
            "its shape is `{shape}`, which version {} of the specification does not define, so nothing here \
             knows what it holds",
            one_saves::SPEC_VERSION
        ))),
        _ => Ok(()),
    }
}
