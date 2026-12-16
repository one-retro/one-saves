//! Headers read whole: one type for each header format, holding every byte of it, and, with the
//! `medium` feature, the [`medium`] each one describes.
//!
//! This module reads all of a header, padding, reserved bytes and checksums included, into a type
//! whose fields are the header's own. The crate's identification reads each header with these
//! types, so its system, title, save memory and clock are what the type says. That is two layers:
//!
//! 1. **A header type, read losslessly.** [`nes::Ines`] covers iNES 1.0 and NES 2.0, and keeps an
//!    old header's junk bytes as they were. [`gb::GbHeader`] is a Game Boy's $0100 to $014F.
//!    [`snes::SnesHeader`] knows whether it sat at LoROM's $7FC0, HiROM's $FFC0 or ExHiROM's
//!    $40FFC0, and keeps the extension at $FFB0. Each implements [`HeaderReader`].
//! 2. **A medium, from a header.** With the `medium` feature, `one_saves::Medium::from(&header)`
//!    gives the kind's keys from 8 up, as the kind's page defines them. It follows the page's rules
//!    on what a header can vouch for: a key whose source no header holds, such as a board's name
//!    from a database, is left out.
//!
//! ```
//! use rom_id::headers::{HeaderReader, nes::Ines};
//!
//! // An NROM cartridge: 32 KiB of PRG ROM, 8 KiB of CHR ROM, wired for vertical mirroring.
//! let mut file = vec![0u8; 16 + 0x8000 + 0x2000];
//! file[..8].copy_from_slice(b"NES\x1A\x02\x01\x01\x00");
//! let ines = Ines::read(&file).expect("an iNES header");
//! assert_eq!((ines.mapper(), ines.prg_rom_size(), ines.chr_rom_size()), (0, Some(0x8000), Some(0x2000)));
//! // What it gives back is what it read, from where it read it.
//! assert_eq!(&file[ines.range()], &ines.to_bytes()[..]);
//! ```
//!
//! # The round trip
//!
//! For any bytes [`HeaderReader::read`] accepts, [`to_bytes`](HeaderReader::to_bytes) gives back
//! exactly the bytes it read, from [`offset`](HeaderReader::offset) on. Every reader's tests check
//! that, on headers built in the test and on random bytes behind the check the reader makes.
//! It is what makes a header type a faithful copy rather than a summary, so a byte no field
//! explains is kept in a field of its own rather than dropped.
//!
//! # Adding a family
//!
//! Each family of systems is one module here: `headers/<family>.rs`, or `headers/<family>/mod.rs`
//! with files beside it. Adding one touches no shared file but this one, by one `pub mod` line
//! below. The module holds:
//!
//! - a type for each header format, with public fields named for the header's own fields, and
//!   accessors for what the fields mean;
//! - `impl HeaderReader` for each type;
//! - under `#[cfg(feature = "medium")]`, `impl From<&Header> for one_saves::Medium`, or `TryFrom`
//!   with `NoMedium` where the header alone cannot say which kind it is;
//! - its tests, in the module, with the helpers in `headers/testing.rs`: the round trip on built
//!   headers (`read_back`) and on random bytes (`round_trips`), a refusal of bytes that are not
//!   that header, and each medium against an expected `Medium` and its kind's schema
//!   (`conforms`).
//!
//! A header format can serve several kinds. A C64 CRT header serves `c64`, `c128`,
//! `commodore-plus-4` and `vic-20`, and its signature says which, so one `From` picks the kind. A
//! kind can need several headers, as `nds` needs the DS card header and, on a DSi card, the DSi
//! header after it. Give each its own type and reader. Then, where one header's file shows the
//! other beside it, keep the second as a field of the first, the way the DS card header can hold
//! the DSi header it is followed by. Where the sources are separate files, give the kind's module
//! a struct of references, `pub struct Sources<'a>`, and implement `From<Sources<'_>> for
//! Medium`. A tuple will not do: it is not a type of this crate, so the orphan rule refuses
//! `From<(&A, &B)>` for a `Medium` that is not one either. A fact the file shows beside the
//! header, such as where the header sat, is a field of the type too, kept apart from the header's
//! bytes and documented as such: [`snes::SnesHeader::location`] and [`gb::GbHeader::location`] are
//! two.
//!
//! The value rules every kind shares, from the Media page's "Values", are in this module's
//! `values`: text without its padding, codes kept whole, JIS X 0201, Shift JIS, and sets of slugs.
//!
//! A header type's text accessors read the characters its set writes in one byte, and answer the
//! same with or without the `medium` feature. Where a page says a text is Shift JIS or GB2312, the
//! medium decodes it whole, with `encoding_rs`, and leaves it out where its bytes are not
//! well-formed, never writing a replacement character.
//!
//! [`medium`]: https://docs.1retro.com/specifications/media/

use std::ops::Range;

pub mod a78;
pub mod ags;
pub mod arduboy;
pub mod astrocade;
pub mod atari_5200;
pub mod bbc_micro;
pub mod car;
pub mod casio_loopy;
pub mod colecovision;
pub mod commander_x16;
pub mod crt;
pub mod easyrpg;
pub mod fds;
pub mod flash;
pub mod game_com;
pub mod gb;
pub mod gba;
pub mod genesis;
pub mod intellivision;
pub mod ique_player;
pub mod j2me;
pub mod lnx;
pub mod mastersystem;
pub mod msx;
pub mod n3ds;
pub mod n64;
pub mod n64dd;
pub mod n_gage;
pub mod nds;
pub mod neogeo;
pub mod nes;
pub mod nex;
pub mod ngp;
pub mod pico8;
pub mod playdate;
pub mod pokemon_mini;
pub mod ps5;
pub mod satellaview;
pub mod sfo;
pub mod snes;
pub mod solarus;
pub mod sufami_turbo;
pub mod switch;
pub mod ti99;
pub mod tic80;
pub mod uzebox;
pub mod vectrex;
pub mod vircon32;
pub mod virtualboy;
pub mod wii_u;
pub mod wonderswan;
pub mod woz;
pub mod xbe;
pub mod xex;
pub mod z_machine;

pub(crate) mod json;
#[cfg(test)]
pub(crate) mod testing;
pub(crate) mod values;
pub(crate) mod xml;

/// A header format: its type, read out of a file, and its bytes given back.
///
/// `read` returns an [`Option`] rather than a [`Result`]. A header that is not there is an ordinary
/// answer: a caller tries one reader, then another, and falls back to the file's name, as
/// [`identify_bytes`](crate::identify_bytes) does. There is no I/O in it to fail, and a reason
/// such as "checksum fails" or "too short" would not change what a caller does next. A shared
/// error type would also need a variant for every family's reasons, which every family would then
/// have to edit; an error type per reader would leave callers no common way to try them in turn.
pub trait HeaderReader: Sized {
    /// Reads the header out of `file`, the bytes the header sits in. For a cartridge that is the
    /// ROM as it was dumped, dumper's header and all. For a disc it is the disc's user data from
    /// its first sector on, 2048 bytes a sector, as `disc-id` gives it. For a header that is a file
    /// of its own inside a disc or a package, such as `SYSTEM.CNF` or `PARAM.SFO`, it is that
    /// file's bytes, which the caller takes out of the container. `None` where the bytes are not
    /// this header, or are too short to hold one.
    ///
    /// Every byte `read` takes into the header it gives back from
    /// [`to_bytes`](Self::to_bytes). It may look at more, as the SNES reader looks at the reset
    /// vector to tell where the header sits, but it keeps only the header.
    fn read(file: &[u8]) -> Option<Self>;

    /// Where the header's first byte sat in the bytes [`read`](Self::read) was given.
    fn offset(&self) -> u64;

    /// The header's bytes, exactly as they were read.
    fn to_bytes(&self) -> Vec<u8>;

    /// The bytes of the file the header sat in: [`offset`](Self::offset) on, as many as
    /// [`to_bytes`](Self::to_bytes) gives.
    fn range(&self) -> Range<usize> {
        let start = usize::try_from(self.offset()).expect("a header sits inside the bytes it was read from");
        start..start + self.to_bytes().len()
    }
}

/// Why a header gives no medium, for a family whose conversion is `TryFrom`: the header cannot say
/// which kind it is, or what it says is a medium of no kind this version defines.
#[cfg(feature = "medium")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoMedium(pub &'static str);

#[cfg(feature = "medium")]
impl std::fmt::Display for NoMedium {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "no medium: {}", self.0)
    }
}

#[cfg(feature = "medium")]
impl std::error::Error for NoMedium {}
