//! Disc headers read whole: one type for each header format a disc carries, holding every byte of
//! it, and, with the `medium` feature, the [`medium`] each one describes.
//!
//! The crate's identification reads a header only far enough to name the system and the serial.
//! This module reads all of it, padding, reserved bytes and checksums included, into a type whose
//! fields are the header's own. Each type implements `rom-id`'s [`HeaderReader`], the trait the
//! cartridge headers implement, so the round trip it promises holds here too: for any bytes
//! [`read`](HeaderReader::read) accepts, [`to_bytes`](HeaderReader::to_bytes) gives back exactly
//! the bytes it read, from [`offset`](HeaderReader::offset) on.
//!
//! A fact about where a header sat, or about bytes beside it that the header does not hold, is a
//! field of its own, documented as one, and is not part of what `to_bytes` gives back: a
//! PlayStation 2 volume descriptor's image size, a Mega-CD's security code, a Wii disc's region
//! block, the place of a Wii TMD.
//!
//! With the `medium` feature, `one_saves::Medium::from` or `Medium::try_from` turns a header into
//! the kind's keys from 8 up, as the kind's page defines them, with `save` where the page says to
//! write it. Where a kind reads separate sources, its module has a `Sources` struct of references
//! to them, and the medium comes from that. A key whose source no header holds, such as a
//! PlayStation disc's place in its set, which only a database says, is left out.
//!
//! # What a reader takes
//!
//! Each reader takes the bytes its header sits in, as [`HeaderReader::read`] defines them:
//!
//! - **A header in the disc's sectors**: the disc's user data from its first sector on, 2048
//!   bytes a sector, as [`sector::user_data_upto`](crate::sector::user_data_upto) gives it, and
//!   `chd::user_data_upto` for a CHD. A Saturn's system ID ([`saturn`]), a Mega-CD's first sector
//!   ([`sega_cd`]), a Dreamcast's IP.BIN ([`dreamcast`]), a PC-FX's boot header ([`pcfx`]), a CD-i
//!   disc label ([`cd_i`]), a PlayStation's licence ([`psx`]) and a PlayStation 2's volume
//!   descriptor ([`ps2`]) are read this way. On a disc of several tracks, sector 0 is the first
//!   sector of the data track the header is on.
//! - **A GameCube or Wii disc**: its bytes from offset 0, which is all of its user data, in a flat
//!   image ([`gc`], [`wii`]).
//! - **A file on the disc**: that file's bytes. [`system_cnf`] reads `SYSTEM.CNF`, which
//!   [`iso9660::read_root_file`](crate::iso9660::read_root_file) takes out of the disc.
//!
//! ```
//! use disc_id::headers::{HeaderReader, saturn::SaturnSystemId};
//! use disc_id::sector;
//!
//! // A cooked image whose first sector opens with a Saturn's system ID.
//! let mut image = vec![b' '; 2048];
//! image[..16].copy_from_slice(b"SEGA SEGASATURN ");
//! image[0x20..0x28].copy_from_slice(b"GS-9099 ");
//! image[0x30..0x38].copy_from_slice(b"19941122");
//! let user_data = sector::user_data_upto(&image, 1);
//! let id = SaturnSystemId::read(&user_data).expect("a system ID");
//! assert_eq!(id.product_number_text().as_deref(), Some("GS-9099"));
//! assert_eq!(id.date_text().as_deref(), Some("1994-11-22"));
//! // What it gives back is what it read, from where it read it.
//! assert_eq!(&user_data[id.range()], &id.to_bytes()[..]);
//! ```
//!
//! # The kinds
//!
//! Modules are named for the kind they serve, or for the header format where one serves several.
//! `SYSTEM.CNF` serves `psx` and `ps2`, and a GameCube's `boot.bin` serves `gc` and `wii`.
//!
//! | Kind        | Header types                                         | The medium from  |
//! | ----------- | ---------------------------------------------------- | ---------------- |
//! | `psx`       | [`system_cnf::SystemCnf`], [`psx::PsxLicence`]       | `psx::Sources`   |
//! | `ps2`       | [`system_cnf::SystemCnf`], [`ps2::VolumeDescriptor`] | `ps2::Sources`   |
//! | `saturn`    | [`saturn::SaturnSystemId`]                           | the header       |
//! | `sega-cd`   | [`sega_cd::SegaCdHeader`]                            | the header       |
//! | `dreamcast` | [`dreamcast::IpBin`]                                 | the header       |
//! | `gc`        | [`gc::DiscHeader`]                                   | the header       |
//! | `wii`       | [`gc::DiscHeader`], [`wii::WiiTmd`]                  | `wii::Sources`   |
//! | `pcfx`      | [`pcfx::PcfxBootHeader`]                             | the header       |
//! | `cd-i`      | [`cd_i::DiscLabel`]                                  | the header       |
//!
//! [`gc::DiscHeader`] keeps `bi2.bin` as its [`bi2`](gc::DiscHeader::bi2) field, and a Wii disc's
//! region block as its [`wii_region`](gc::DiscHeader::wii_region). A `SystemCnf` alone gives the
//! `ps2` medium without `disc`, and a Wii disc's `DiscHeader` alone gives the `wii` medium without
//! the TMD's keys. A title a Wii downloads has no disc, and its [`wii::WiiTmd`] alone gives its whole
//! medium.
//!
//! [`medium`]: https://docs.1retro.com/specifications/media/

pub use rom_id::headers::HeaderReader;
#[cfg(feature = "medium")]
pub use rom_id::headers::NoMedium;

pub mod cd_i;
pub mod dreamcast;
pub mod gc;
pub mod pcfx;
pub mod ps2;
pub mod psx;
pub mod saturn;
pub mod sega_cd;
pub mod system_cnf;
pub mod wii;

#[cfg(test)]
pub(crate) mod testing;
pub(crate) mod values;
