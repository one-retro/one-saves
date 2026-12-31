//! GameCube, and the header a Wii disc shares: `boot.bin` and `bi2.bin` at the start of the disc,
//! and the [`gc`](https://docs.1retro.com/specifications/media/gc/) medium they describe.
//!
//! A GameCube disc starts with two plain, big-endian headers: `boot.bin` from $000 to $43F, with
//! the game code, the maker, the disc's number and version and the game's name, and `bi2.bin`
//! from $440 to $243F, with the region at $458. A Wii disc starts with the same two, and tells
//! itself apart by a magic word at $018 where a GameCube disc has one at $01C. A Wii disc keeps its
//! region in a block at $4E000 instead, which [`DiscHeader`] keeps beside the headers. The input is
//! the disc's bytes from offset 0, which on these discs is all of its user data.
//!
//! A Triforce arcade game's disc starts with a GameCube's headers too, and nothing in them says so.
//! Their game code is not the game's, and `gc` is not its medium.
//! [`identify_seekable`](crate::identify_seekable) answers `mame` for one.
//!
//! [YAGCD](https://hitmen.c02.at/files/yagcd/yagcd/chap13.html) describes both headers,
//! [wiibrew](https://wiibrew.org/wiki/Wii_disc) the Wii's, and Dolphin decodes their regions and
//! text.

use super::HeaderReader;
use super::values::{ascii, code, shift_jis, unpadded, until_nul, windows_1252};
use super::wii::WiiRegion;

/// The magic word at $01C that makes a disc a GameCube's.
const GC_MAGIC: u32 = 0xC233_9F3D;
/// The magic word at $018 that makes a disc a Wii's.
const WII_MAGIC: u32 = 0x5D1C_9EA3;
/// `boot.bin`'s length.
const BOOT: usize = 0x440;
/// `bi2.bin`'s length.
const BI2: usize = 0x2000;
/// Where a Wii disc's region block sits.
pub(crate) const WII_REGION: usize = 0x4_E000;

/// A GameCube or Wii disc's `boot.bin` and `bi2.bin`, $000 to $243F, and a Wii disc's region
/// block.
///
/// ```
/// use disc_id::headers::{HeaderReader, gc::{DiscConsole, DiscHeader}};
///
/// let mut disc = vec![0u8; 0x2440];
/// disc[..6].copy_from_slice(b"GALE01");
/// disc[0x1C..0x20].copy_from_slice(&0xC233_9F3Du32.to_be_bytes());
/// disc[0x20..0x37].copy_from_slice(b"Super Smash Bros. Melee");
/// let header = DiscHeader::read(&disc).unwrap();
/// assert_eq!(header.console(), Some(DiscConsole::GameCube));
/// assert_eq!(header.title_text().as_deref(), Some("Super Smash Bros. Melee"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscHeader {
    /// A Wii disc's region block, 32 bytes at $4E000, where the disc is a Wii's and the bytes
    /// reach it. Not part of the headers: [`to_bytes`](HeaderReader::to_bytes) gives back
    /// `boot.bin` and `bi2.bin`, and this sits apart from them.
    pub wii_region: Option<WiiRegion>,
    /// $000: the game code: a console letter, two characters for the game and a country letter.
    pub game_code: [u8; 4],
    /// $004: the maker code, `01` for Nintendo.
    pub maker: [u8; 2],
    /// $006: the disc's number in its set, from 0.
    pub disc_number: u8,
    /// $007: the version, 0 for 1.00.
    pub version: u8,
    /// $008: whether the game streams audio from the disc, 0 for not.
    pub audio_streaming: u8,
    /// $009: the streaming buffer's size, 0 for the default.
    pub stream_buffer_size: u8,
    /// $00A: unused, $00.
    pub unused_0a: [u8; 14],
    /// $018: the Wii's magic word, $5D1C9EA3 on a Wii disc and 0 on a GameCube's.
    pub wii_magic: u32,
    /// $01C: the GameCube's magic word, $C2339F3D on a GameCube disc and 0 on a Wii's.
    pub gc_magic: u32,
    /// $020 to $3FF: the game's name, ending at a NUL. A Wii disc uses only its first 64 bytes for
    /// that, and keeps the flags that turn off hashing and encryption at $060 and $061.
    pub name: Box<[u8; 0x3E0]>,
    /// $400: where the debug monitor is on the disc.
    pub debug_monitor_offset: u32,
    /// $404: where in memory the debug monitor is loaded.
    pub debug_monitor_address: u32,
    /// $408: unused, $00.
    pub unused_408: [u8; 0x18],
    /// $420: where the main executable is on the disc.
    pub dol_offset: u32,
    /// $424: where the file system table is on the disc.
    pub fst_offset: u32,
    /// $428: the file system table's size.
    pub fst_size: u32,
    /// $42C: the largest file system table of the set's discs.
    pub fst_max_size: u32,
    /// $430: the user position.
    pub user_position: u32,
    /// $434: the user length.
    pub user_length: u32,
    /// $438: not documented.
    pub unknown_438: u32,
    /// $43C: unused, $00.
    pub unused_43c: u32,
    /// $440 to $243F: `bi2.bin`.
    pub bi2: Bi2,
}

/// `bi2.bin`, the disc header information, $440 to $243F of a GameCube or Wii disc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bi2 {
    /// $440: the debug monitor's size.
    pub debug_monitor_size: u32,
    /// $444: the simulated memory's size.
    pub simulated_memory_size: u32,
    /// $448: where the arguments are.
    pub argument_offset: u32,
    /// $44C: the debug flag.
    pub debug_flag: u32,
    /// $450: where the track is.
    pub track_location: u32,
    /// $454: the track's size.
    pub track_size: u32,
    /// $458: the region: 0 for NTSC-J, 1 for NTSC-U, 2 for PAL, 3 for none in particular.
    pub country_code: u32,
    /// $45C: not documented.
    pub unknown_45c: u32,
    /// $460 to $243F: the rest, not documented and usually $00.
    pub rest: Box<[u8; BI2 - 0x20]>,
}

/// Which console a disc header is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscConsole {
    /// A GameCube disc, the `gc` kind.
    GameCube,
    /// A Wii disc, the `wii` kind.
    Wii,
}

/// The region a disc is locked to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscRegion {
    /// NTSC-J: Japan, and Taiwan.
    NtscJ,
    /// NTSC-U: the Americas.
    NtscU,
    /// PAL.
    Pal,
    /// NTSC-K: South Korea, on a Wii disc only.
    NtscK,
}

impl DiscRegion {
    /// The region a Wii numbers so, in a disc's region block and in a TMD alike.
    pub(crate) fn of_wii(number: u32) -> Option<DiscRegion> {
        match number {
            0 => Some(DiscRegion::NtscJ),
            1 => Some(DiscRegion::NtscU),
            2 => Some(DiscRegion::Pal),
            4 => Some(DiscRegion::NtscK),
            _ => None,
        }
    }
}

impl HeaderReader for DiscHeader {
    /// Reads `boot.bin` and `bi2.bin` from the start of the disc, and a Wii disc's region block
    /// where the bytes reach it. One of the two magic words has to be in its place.
    fn read(file: &[u8]) -> Option<Self> {
        let b = file.get(..BOOT + BI2)?;
        let be = |at: usize| u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        let (wii_magic, gc_magic) = (be(0x18), be(0x1C));
        if wii_magic != WII_MAGIC && gc_magic != GC_MAGIC {
            return None;
        }
        let wii_region = if wii_magic == WII_MAGIC {
            file.get(WII_REGION..WII_REGION + 0x20).and_then(WiiRegion::of)
        } else {
            None
        };
        Some(DiscHeader {
            wii_region,
            game_code: b[..4].try_into().ok()?,
            maker: b[4..6].try_into().ok()?,
            disc_number: b[6],
            version: b[7],
            audio_streaming: b[8],
            stream_buffer_size: b[9],
            unused_0a: b[0x0A..0x18].try_into().ok()?,
            wii_magic,
            gc_magic,
            name: Box::new(b[0x20..0x400].try_into().ok()?),
            debug_monitor_offset: be(0x400),
            debug_monitor_address: be(0x404),
            unused_408: b[0x408..0x420].try_into().ok()?,
            dol_offset: be(0x420),
            fst_offset: be(0x424),
            fst_size: be(0x428),
            fst_max_size: be(0x42C),
            user_position: be(0x430),
            user_length: be(0x434),
            unknown_438: be(0x438),
            unused_43c: be(0x43C),
            bi2: Bi2 {
                debug_monitor_size: be(0x440),
                simulated_memory_size: be(0x444),
                argument_offset: be(0x448),
                debug_flag: be(0x44C),
                track_location: be(0x450),
                track_size: be(0x454),
                country_code: be(0x458),
                unknown_45c: be(0x45C),
                rest: Box::new(b[0x460..BOOT + BI2].try_into().ok()?),
            },
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(BOOT + BI2);
        bytes.extend_from_slice(&self.game_code);
        bytes.extend_from_slice(&self.maker);
        bytes.extend_from_slice(&[
            self.disc_number,
            self.version,
            self.audio_streaming,
            self.stream_buffer_size,
        ]);
        bytes.extend_from_slice(&self.unused_0a);
        bytes.extend_from_slice(&self.wii_magic.to_be_bytes());
        bytes.extend_from_slice(&self.gc_magic.to_be_bytes());
        bytes.extend_from_slice(&self.name[..]);
        bytes.extend_from_slice(&self.debug_monitor_offset.to_be_bytes());
        bytes.extend_from_slice(&self.debug_monitor_address.to_be_bytes());
        bytes.extend_from_slice(&self.unused_408);
        let bi2 = &self.bi2;
        for word in [
            self.dol_offset,
            self.fst_offset,
            self.fst_size,
            self.fst_max_size,
            self.user_position,
            self.user_length,
            self.unknown_438,
            self.unused_43c,
            bi2.debug_monitor_size,
            bi2.simulated_memory_size,
            bi2.argument_offset,
            bi2.debug_flag,
            bi2.track_location,
            bi2.track_size,
            bi2.country_code,
            bi2.unknown_45c,
        ] {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        bytes.extend_from_slice(&bi2.rest[..]);
        bytes
    }
}

impl DiscHeader {
    /// Which console the disc is for, by its magic word: the GameCube's where both are there.
    #[must_use]
    pub fn console(&self) -> Option<DiscConsole> {
        if self.gc_magic == GC_MAGIC {
            Some(DiscConsole::GameCube)
        } else if self.wii_magic == WII_MAGIC {
            Some(DiscConsole::Wii)
        } else {
            None
        }
    }

    /// The region the disc is locked to: `bi2.bin`'s on a GameCube disc, the region block's on a
    /// Wii disc. `None` for a value that names no region, as 3 does on either, and for a Wii disc
    /// whose region block was not read.
    #[must_use]
    pub fn region(&self) -> Option<DiscRegion> {
        match self.console()? {
            // A GameCube has no Korean region of its own.
            DiscConsole::GameCube => {
                DiscRegion::of_wii(self.bi2.country_code).filter(|region| *region != DiscRegion::NtscK)
            }
            DiscConsole::Wii => DiscRegion::of_wii(self.wii_region.as_ref()?.region),
        }
    }

    /// The game code, where it is four capital letters and digits.
    #[must_use]
    pub fn game_code_text(&self) -> Option<String> {
        code(&self.game_code)
    }

    /// The maker code, where it is two capital letters and digits.
    #[must_use]
    pub fn maker_text(&self) -> Option<String> {
        code(&self.maker)
    }

    /// The game's name as the console reads it: up to its NUL, and on a Wii disc within the
    /// first 64 bytes.
    #[must_use]
    pub fn title_bytes(&self) -> &[u8] {
        let len = if self.console() == Some(DiscConsole::Wii) { 0x40 } else { self.name.len() };
        until_nul(&self.name[..len])
    }

    /// The game's name as text, decoded as Dolphin decodes it: Shift JIS on a disc whose region
    /// is NTSC-J, and Windows-1252 on any other. On a Wii disc whose region block was not read,
    /// where it is ASCII, which both read alike. Without the spaces that pad it.
    ///
    /// Shift JIS is read one byte a character here: ASCII, with $5C a backslash and $7E a tilde,
    /// and halfwidth katakana. A name with a two-byte character is `None` here. The medium decodes
    /// it whole.
    #[must_use]
    pub fn title_text(&self) -> Option<String> {
        let title = unpadded(self.title_bytes(), b" ");
        match self.title_set()? {
            TitleSet::ShiftJis => shift_jis(title),
            TitleSet::Windows1252 => windows_1252(title),
            TitleSet::Ascii => ascii(title),
        }
    }

    /// The set the game's name is in, as [`title_text`](Self::title_text) reads it. `None` for a
    /// disc of neither console.
    fn title_set(&self) -> Option<TitleSet> {
        let japanese = match self.console()? {
            DiscConsole::GameCube => self.bi2.country_code == 0,
            DiscConsole::Wii => match &self.wii_region {
                Some(region) => region.region == 0,
                None => return Some(TitleSet::Ascii),
            },
        };
        Some(if japanese { TitleSet::ShiftJis } else { TitleSet::Windows1252 })
    }
}

/// The set a disc's name is decoded from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TitleSet {
    /// On a disc whose region is NTSC-J.
    ShiftJis,
    /// On a disc of any other region.
    Windows1252,
    /// On a Wii disc whose region block was not read, where both read ASCII alike.
    Ascii,
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::{DiscConsole, DiscHeader, DiscRegion, TitleSet};
    use crate::headers::NoMedium;
    use crate::headers::values::{decoded, slug, unpadded};
    use crate::headers::wii;

    /// The medium a disc's headers describe: `gc` for a GameCube disc, keys 8 to 14 as the page
    /// defines them, and for a Wii disc the `wii` medium without the keys its TMD gives, as
    /// [`wii::Sources`] reads it.
    ///
    /// `title` is decoded as [`DiscHeader::title_text`] decodes it, except that Shift JIS, on a
    /// disc whose region is NTSC-J, is decoded whole, two-byte characters and all. It is left out
    /// where its bytes are not well-formed in its set. `game_code` and `maker` are left
    /// out where they are not capital letters and digits. `region` is left out for $458's 3, which
    /// Dolphin reads as no region in particular. `audio_streaming` is written either way.
    ///
    /// A GameCube game keeps its saves on a memory card, so `save` is empty, and `clock` is absent.
    ///
    /// # Errors
    ///
    /// [`NoMedium`] for a header with neither magic word, which
    /// [`read`](crate::headers::HeaderReader::read) never gives.
    impl TryFrom<&DiscHeader> for Medium {
        type Error = NoMedium;

        fn try_from(header: &DiscHeader) -> Result<Medium, NoMedium> {
            match header.console() {
                Some(DiscConsole::GameCube) => Ok(gc(header)),
                Some(DiscConsole::Wii) => Medium::try_from(wii::Sources { header, tmd: None }),
                None => Err(NoMedium("the disc header has neither the GameCube's magic word nor the Wii's")),
            }
        }
    }

    /// Keys 8 to 12, which a GameCube disc and a Wii disc read the same way.
    pub(crate) fn shared(mut medium: Medium, header: &DiscHeader) -> Medium {
        let title = match header.title_set() {
            Some(TitleSet::ShiftJis) => decoded(encoding_rs::SHIFT_JIS, unpadded(header.title_bytes(), b" ")),
            _ => header.title_text(),
        };
        if let Some(title) = title {
            medium = medium.kind_key(8, title);
        }
        if let Some(game_code) = header.game_code_text() {
            medium = medium.kind_key(9, game_code);
        }
        if let Some(maker) = header.maker_text() {
            medium = medium.kind_key(10, maker);
        }
        medium.kind_key(11, u64::from(header.disc_number) + 1).kind_key(12, u64::from(header.version))
    }

    /// A region as the two pages name it.
    pub(crate) fn region(region: DiscRegion) -> &'static str {
        match region {
            DiscRegion::NtscJ => "ntsc-j",
            DiscRegion::NtscU => "ntsc-u",
            DiscRegion::Pal => "pal",
            DiscRegion::NtscK => "ntsc-k",
        }
    }

    fn gc(header: &DiscHeader) -> Medium {
        let mut medium = shared(Medium::new(slug("gc")).save(vec![]), header);
        if let Some(found) = header.region() {
            medium = medium.kind_key(13, region(found));
        }
        medium.kind_key(14, header.audio_streaming != 0)
    }
}

#[cfg(feature = "medium")]
pub(crate) use medium::{region as region_slug, shared as shared_keys};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// The first $2440 bytes of a GameCube disc: this game ID and name, version and region.
    pub(crate) fn disc(id: &[u8], name: &[u8], version: u8, country: u32) -> Vec<u8> {
        let mut disc = vec![0u8; BOOT + BI2];
        disc[..6].copy_from_slice(id);
        disc[7] = version;
        disc[0x1C..0x20].copy_from_slice(&GC_MAGIC.to_be_bytes());
        disc[0x20..0x20 + name.len()].copy_from_slice(name);
        disc[0x420..0x424].copy_from_slice(&0x1_E800u32.to_be_bytes());
        disc[0x444..0x448].copy_from_slice(&0x0180_0000u32.to_be_bytes());
        disc[0x458..0x45C].copy_from_slice(&country.to_be_bytes());
        disc
    }

    #[test]
    fn the_headers_read_their_fields() {
        let header: DiscHeader = read_back(&disc(b"GALE01", b"Super Smash Bros. Melee", 2, 1));
        assert_eq!(header.console(), Some(DiscConsole::GameCube));
        assert_eq!(
            (header.game_code_text().as_deref(), header.maker_text().as_deref()),
            (Some("GALE"), Some("01"))
        );
        assert_eq!((header.disc_number, header.version, header.dol_offset), (0, 2, 0x1_E800));
        assert_eq!(
            (header.bi2.simulated_memory_size, header.region()),
            (0x0180_0000, Some(DiscRegion::NtscU))
        );
        assert_eq!(header.wii_region, None);
    }

    #[test]
    fn a_title_is_decoded_by_its_region() {
        let japan: DiscHeader = read_back(&disc(b"GZLJ01", b"\xBE\xDE\xD9\xC0\xDE", 0, 0));
        assert_eq!(japan.title_text().as_deref(), Some("ｾﾞﾙﾀﾞ"));
        let europe: DiscHeader = read_back(&disc(b"GPOP8P", b"Pok\xE9mon Colosseum", 0, 2));
        assert_eq!(europe.title_text().as_deref(), Some("Pokémon Colosseum"));
        // The accessor reads one byte a character, with the feature or without it, so a name in
        // full-width kana is left unread here. The medium decodes it whole.
        let kanji: DiscHeader = read_back(&disc(b"GZLJ01", b"\x83\x5B\x83\x8B\x83\x5F", 0, 0));
        assert_eq!(kanji.title_text(), None);
        let unknown: DiscHeader = read_back(&disc(b"GALE01", b"", 0, 3));
        assert_eq!((unknown.title_text(), unknown.region()), (None, None));
    }

    #[test]
    fn what_is_not_a_disc_header_is_not_read() {
        let mut bytes = disc(b"GALE01", b"Melee", 0, 1);
        bytes[0x1F] ^= 1;
        assert_eq!(DiscHeader::read(&bytes), None, "the magic word is not there");
        assert_eq!(DiscHeader::read(&disc(b"GALE01", b"Melee", 0, 1)[..BOOT + BI2 - 1]), None, "too short");
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<DiscHeader>(200, |noise: &mut Noise| {
            let len = BOOT + BI2 + usize::from(noise.byte());
            let mut file = noise.bytes(len);
            let (at, magic) = if noise.byte() & 1 == 0 { (0x1C, GC_MAGIC) } else { (0x18, WII_MAGIC) };
            file[at..at + 4].copy_from_slice(&magic.to_be_bytes());
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::disc;
        use crate::headers::gc::DiscHeader;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(disc: &[u8]) -> Medium {
            let header: DiscHeader = read_back(disc);
            let medium = Medium::try_from(&header).expect("a medium");
            conforms(&medium);
            medium
        }

        #[test]
        fn melee_gives_the_pages_example_and_its_title() {
            let expected = Medium::new(slug("gc"))
                .save(vec![])
                .kind_key(8, "Super Smash Bros. Melee")
                .kind_key(9, "GALE")
                .kind_key(10, "01")
                .kind_key(11, 1u64)
                .kind_key(12, 2u64)
                .kind_key(13, "ntsc-u")
                .kind_key(14, false);
            assert_eq!(medium(&disc(b"GALE01", b"Super Smash Bros. Melee", 2, 1)), expected);
        }

        #[test]
        fn a_japanese_discs_title_is_shift_jis_decoded_whole() {
            // "日本" and "テスト", built here, on an NTSC-J disc.
            let japan = disc(b"GZZJ01", b"\x93\xFA\x96\x7B \x83\x65\x83\x58\x83\x67", 0, 0);
            let header: DiscHeader = read_back(&japan);
            assert_eq!(header.title_text(), None, "the accessor reads one byte a character");
            assert_eq!(medium(&japan).kind_keys.get(&8), Some(&"日本 テスト".into()));
            // The same bytes on a PAL disc are Windows-1252, as Dolphin reads them.
            let europe = medium(&disc(b"GZZP01", b"\x93\xFA\x96\x7B", 0, 2));
            assert_eq!(europe.kind_keys.get(&8), Some(&"“ú–{".into()));
            // A lead byte cut off by the NUL leaves the title out.
            let cut = medium(&disc(b"GZZJ01", b"AB\x93", 0, 0));
            assert_eq!(cut.kind_keys.get(&8), None);
        }

        #[test]
        fn a_second_disc_that_streams_audio_and_names_no_region() {
            let mut bytes = disc(b"GKBEAF", b"Baten Kaitos", 0, 3);
            bytes[6] = 1;
            bytes[8] = 1;
            let baten_kaitos = medium(&bytes);
            assert_eq!(baten_kaitos.kind_keys.get(&11), Some(&2u64.into()));
            assert_eq!(baten_kaitos.kind_keys.get(&13), None);
            assert_eq!(baten_kaitos.kind_keys.get(&14), Some(&true.into()));
        }

        #[test]
        fn codes_that_are_not_capitals_and_digits_are_left_out() {
            let odd = medium(&disc(b"ga e0\x01", b"", 0, 1));
            assert_eq!(
                (odd.kind_keys.get(&9), odd.kind_keys.get(&10), odd.kind_keys.get(&8)),
                (None, None, None)
            );
        }
    }
}
