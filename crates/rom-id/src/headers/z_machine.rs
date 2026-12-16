//! Z-machine: a story file's 64-byte header, the IFID a modern story embeds, and the
//! [`z-machine`](https://docs.1retro.com/specifications/media/z-machine/) medium they describe.
//!
//! An Infocom game, or one Inform compiled, is a story file for the Z-machine, and it begins with
//! a header of 64 bytes, big-endian. Its version decides how the rest reads. Its release number,
//! serial code and checksum identify the release. A Quetzal save repeats all three, and an
//! interpreter refuses a save whose three differ from the story's. The header has no magic
//! number, so the reader checks what every story file has to hold.
//!
//! An Inform story built since 2006 also embeds its IFID, as `UUID://` and the IFID and `//`,
//! somewhere in its memory. The reader looks for it in the same file and keeps it beside the
//! header, as [`ZHeader::ifid`].
//!
//! Section 11 of the [Z-Machine Standard](https://inform-fiction.org/zmachine/standards/z1point1/sect11.html)
//! is the reference for the header, and §2.2.2 of the [Treaty of Babel](https://babel.ifarchive.org/)
//! for the IFID.

use super::HeaderReader;
use super::values::ascii;

/// The header's length.
const LEN: usize = 64;
/// What an embedded IFID follows.
const IFID_OPEN: &[u8; 7] = b"UUID://";
/// What an embedded IFID is followed by.
const IFID_CLOSE: &[u8; 2] = b"//";
/// The most characters an IFID has, by the Treaty of Babel.
const IFID_MAX: usize = 63;
/// The fewest characters an IFID has, by the Treaty of Babel.
const IFID_MIN: usize = 8;

/// A Z-machine story file's header, $00 to $3F, and the IFID the story embeds.
///
/// Bytes whose meaning depends on the version are kept by their address, and named for the
/// version that gives them one.
///
/// ```
/// use rom_id::headers::{HeaderReader, z_machine::ZHeader};
///
/// // A version 3 story, release 7, with static memory from $0400.
/// let mut story = vec![0u8; 0x1000];
/// story[0] = 3;
/// story[2..4].copy_from_slice(&7u16.to_be_bytes());
/// story[0x0E..0x10].copy_from_slice(&0x0400u16.to_be_bytes());
/// story[0x12..0x18].copy_from_slice(b"260101");
/// let header = ZHeader::read(&story).unwrap();
/// assert_eq!((header.version, header.release, header.serial_text().as_deref()), (3, 7, Some("260101")));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZHeader {
    /// $00: the Z-machine version, 1 to 8.
    pub version: u8,
    /// $01: flags 1, which say what the story wants from the interpreter's screen.
    pub flags1: u8,
    /// $02: the release number.
    pub release: u16,
    /// $04: where high memory starts.
    pub high_memory: u16,
    /// $06: where the first instruction is, or in version 6 the packed address of the main
    /// routine.
    pub initial_pc: u16,
    /// $08: where the dictionary is.
    pub dictionary: u16,
    /// $0A: where the object table is.
    pub object_table: u16,
    /// $0C: where the global variables are.
    pub globals: u16,
    /// $0E: where static memory starts, which is where dynamic memory, and so the part a save
    /// holds, ends.
    pub static_memory: u16,
    /// $10: flags 2, which the interpreter and the story both write.
    pub flags2: u16,
    /// $12: the serial code, six characters, by convention the date it was compiled, `YYMMDD`.
    pub serial: [u8; 6],
    /// $18: where the abbreviations table is, from version 2.
    pub abbreviations: u16,
    /// $1A: the file's length, divided by 2, 4 or 8 as the version says, from version 3.
    pub file_length: u16,
    /// $1C: the sum of the story's bytes from $40 on, modulo 65536, from version 3.
    pub checksum: u16,
    /// $1E: the interpreter's number, which the interpreter writes, from version 4.
    pub interpreter_number: u8,
    /// $1F: the interpreter's version, which the interpreter writes, from version 4.
    pub interpreter_version: u8,
    /// $20: the screen's height in lines, from version 4.
    pub screen_height_lines: u8,
    /// $21: the screen's width in characters, from version 4.
    pub screen_width_chars: u8,
    /// $22: the screen's width in units, from version 5.
    pub screen_width_units: u16,
    /// $24: the screen's height in units, from version 5.
    pub screen_height_units: u16,
    /// $26: the font's width in units in version 5, its height in version 6.
    pub font_26: u8,
    /// $27: the font's height in units in version 5, its width in version 6.
    pub font_27: u8,
    /// $28: the routines offset, in version 6 and 7.
    pub routines_offset: u16,
    /// $2A: the static strings offset, in version 6 and 7.
    pub static_strings_offset: u16,
    /// $2C: the default background colour, from version 5.
    pub default_background: u8,
    /// $2D: the default foreground colour, from version 5.
    pub default_foreground: u8,
    /// $2E: where the table of terminating characters is, from version 5.
    pub terminating_characters: u16,
    /// $30: the width in pixels of the text sent to output stream 3, in version 6.
    pub stream3_width: u16,
    /// $32: the revision of the Standard the interpreter keeps, major then minor, which the
    /// interpreter writes.
    pub standard_revision: u16,
    /// $34: where the alphabet table is, or 0 for the default one, from version 5.
    pub alphabet_table: u16,
    /// $36: where the header extension table is, from version 5.
    pub header_extension: u16,
    /// $38 to $3F, which the Standard leaves to the compiler. Inform puts its own version at $3C,
    /// as four ASCII characters.
    pub extra: [u8; 8],
    /// The IFID the story embeds. Not part of the header: it sits wherever the compiler put it,
    /// and its place is kept with it.
    pub ifid: Option<Ifid>,
}

/// An IFID a story file embeds, between `UUID://` and `//`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ifid {
    /// Where the `UUID://` before it sat in the file.
    pub offset: u64,
    /// The IFID: 8 to 63 digits, capital letters and hyphens.
    pub text: String,
}

impl HeaderReader for ZHeader {
    /// Reads the header at the start of a story file, and the first IFID the story embeds.
    ///
    /// A story in a Blorb, a `.zblorb`, is its `ZCOD` chunk, which the caller takes out. The
    /// header has no magic number, so a version from 1 to 8 and static memory that starts past
    /// the header and inside the file are what the reader takes for one. The bytes are a story
    /// file to begin with, as a `.z5` or a `.dat` says.
    fn read(file: &[u8]) -> Option<Self> {
        let b: &[u8; LEN] = file.get(..LEN)?.try_into().ok()?;
        let word = |at: usize| u16::from_be_bytes([b[at], b[at + 1]]);
        let static_memory = usize::from(word(0x0E));
        if !(1..=8).contains(&b[0]) || static_memory < LEN || static_memory > file.len() {
            return None;
        }
        Some(ZHeader {
            version: b[0x00],
            flags1: b[0x01],
            release: word(0x02),
            high_memory: word(0x04),
            initial_pc: word(0x06),
            dictionary: word(0x08),
            object_table: word(0x0A),
            globals: word(0x0C),
            static_memory: word(0x0E),
            flags2: word(0x10),
            serial: b[0x12..0x18].try_into().ok()?,
            abbreviations: word(0x18),
            file_length: word(0x1A),
            checksum: word(0x1C),
            interpreter_number: b[0x1E],
            interpreter_version: b[0x1F],
            screen_height_lines: b[0x20],
            screen_width_chars: b[0x21],
            screen_width_units: word(0x22),
            screen_height_units: word(0x24),
            font_26: b[0x26],
            font_27: b[0x27],
            routines_offset: word(0x28),
            static_strings_offset: word(0x2A),
            default_background: b[0x2C],
            default_foreground: b[0x2D],
            terminating_characters: word(0x2E),
            stream3_width: word(0x30),
            standard_revision: word(0x32),
            alphabet_table: word(0x34),
            header_extension: word(0x36),
            extra: b[0x38..0x40].try_into().ok()?,
            ifid: embedded_ifid(file),
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(&[self.version, self.flags1]);
        for word in [
            self.release,
            self.high_memory,
            self.initial_pc,
            self.dictionary,
            self.object_table,
            self.globals,
            self.static_memory,
            self.flags2,
        ] {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        bytes.extend_from_slice(&self.serial);
        for word in [self.abbreviations, self.file_length, self.checksum] {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        bytes.extend_from_slice(&[
            self.interpreter_number,
            self.interpreter_version,
            self.screen_height_lines,
            self.screen_width_chars,
        ]);
        bytes.extend_from_slice(&self.screen_width_units.to_be_bytes());
        bytes.extend_from_slice(&self.screen_height_units.to_be_bytes());
        bytes.extend_from_slice(&[self.font_26, self.font_27]);
        bytes.extend_from_slice(&self.routines_offset.to_be_bytes());
        bytes.extend_from_slice(&self.static_strings_offset.to_be_bytes());
        bytes.extend_from_slice(&[self.default_background, self.default_foreground]);
        for word in [
            self.terminating_characters,
            self.stream3_width,
            self.standard_revision,
            self.alphabet_table,
            self.header_extension,
        ] {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        bytes.extend_from_slice(&self.extra);
        bytes
    }
}

/// The first IFID `story` embeds as `UUID://`, the IFID and `//`, where it is one the Treaty of
/// Babel allows.
fn embedded_ifid(story: &[u8]) -> Option<Ifid> {
    let at = story.windows(IFID_OPEN.len()).position(|window| window == IFID_OPEN)?;
    let rest = &story[at + IFID_OPEN.len()..];
    let len = rest.iter().take(IFID_MAX + 1).position(|&byte| byte == b'/')?;
    let ifid = &rest[..len];
    let well_formed = (IFID_MIN..=IFID_MAX).contains(&len)
        && rest[len..].starts_with(IFID_CLOSE)
        && ifid.iter().all(|&byte| byte.is_ascii_digit() || byte.is_ascii_uppercase() || byte == b'-');
    well_formed.then(|| Ifid { offset: at as u64, text: ifid.iter().map(|&byte| char::from(byte)).collect() })
}

impl Ifid {
    /// The IFID as the story holds it, `UUID://` and `//` included: the bytes at
    /// [`offset`](Ifid::offset).
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        [IFID_OPEN.as_slice(), self.text.as_bytes(), IFID_CLOSE].concat()
    }
}

impl ZHeader {
    /// The serial code as text, all six characters: `None` where any is outside printable ASCII.
    #[must_use]
    pub fn serial_text(&self) -> Option<String> {
        ascii(&self.serial)
    }

    /// The checksum the Standard defines, from version 3: the header's own, which an interpreter
    /// checks and a Quetzal save repeats. `None` before version 3, which has none.
    #[must_use]
    pub fn checksum(&self) -> Option<u16> {
        (self.version >= 3).then_some(self.checksum)
    }

    /// The sum of `story`'s bytes from $40 to the end the header gives, modulo 65536: what
    /// `$1C` holds in a story file as it was compiled. `None` before version 3, whose header gives
    /// no length, and where the length is 0 or past the end of `story`.
    #[must_use]
    pub fn computed_checksum(&self, story: &[u8]) -> Option<u16> {
        let scale = match self.version {
            1..=3 => 2,
            4 | 5 => 4,
            _ => 8,
        };
        let end = usize::from(self.file_length) * scale;
        if self.version < 3 || end == 0 {
            return None;
        }
        let body = story.get(LEN..end)?;
        Some(body.iter().fold(0u16, |sum, &byte| sum.wrapping_add(u16::from(byte))))
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::ZHeader;
    use crate::headers::values::slug;

    /// The `z-machine` medium a story file's header describes, keys 8 to 12 as the page defines
    /// them.
    ///
    /// `checksum` is $1C's from version 3, 0 included, since that is the value a Quetzal save
    /// repeats, and is left out before it. `serial` is left out where a character is not
    /// printable ASCII, and `ifid` where the story embeds none.
    impl From<&ZHeader> for Medium {
        fn from(header: &ZHeader) -> Medium {
            let mut medium =
                Medium::new(slug("z-machine")).kind_key(8, header.version).kind_key(9, header.release);
            if let Some(serial) = header.serial_text() {
                medium = medium.kind_key(10, serial);
            }
            if let Some(checksum) = header.checksum() {
                medium = medium.kind_key(11, checksum);
            }
            if let Some(ifid) = &header.ifid {
                medium = medium.kind_key(12, ifid.text.clone());
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A story file of `len` bytes: this version, release and serial, static memory at $400.
    fn story(version: u8, release: u16, serial: [u8; 6], len: usize) -> Vec<u8> {
        let mut file = vec![0u8; len];
        file[0] = version;
        file[0x02..0x04].copy_from_slice(&release.to_be_bytes());
        file[0x0E..0x10].copy_from_slice(&0x400u16.to_be_bytes());
        file[0x12..0x18].copy_from_slice(&serial);
        file
    }

    #[test]
    fn every_field_is_read_where_the_standard_puts_it() {
        let mut file = story(5, 120, *b"060131", 0x1000);
        file[0x1A..0x1C].copy_from_slice(&0x0400u16.to_be_bytes());
        file[0x1C..0x1E].copy_from_slice(&0xBEEFu16.to_be_bytes());
        file[0x32..0x34].copy_from_slice(&[1, 1]);
        file[0x3C..0x40].copy_from_slice(b"6.31");
        let header: ZHeader = read_back(&file);
        assert_eq!(
            (header.version, header.release, header.serial_text().as_deref()),
            (5, 120, Some("060131"))
        );
        assert_eq!(
            (header.file_length, header.checksum(), header.standard_revision),
            (0x400, Some(0xBEEF), 0x0101)
        );
        assert_eq!(&header.extra[4..], b"6.31");
        assert_eq!(header.ifid, None);
    }

    #[test]
    fn the_checksum_is_from_version_3() {
        let mut file = story(3, 7, *b"260101", 0x800);
        file[0x1A..0x1C].copy_from_slice(&0x0400u16.to_be_bytes());
        file[0x40] = 0xFF;
        file[0x7FF] = 0x02;
        let header: ZHeader = read_back(&file);
        assert_eq!(header.computed_checksum(&file), Some(0x101));
        let old: ZHeader = read_back(&story(2, 1, *b"000000", 0x800));
        assert_eq!((old.checksum(), old.computed_checksum(&file)), (None, None));
    }

    #[test]
    fn an_embedded_ifid_is_found_and_kept_with_its_place() {
        let mut file = story(8, 1, *b"260101", 0x1000);
        let ifid = b"UUID://0123ABCD-4567-89EF-0123-456789ABCDEF//";
        file[0x600..0x600 + ifid.len()].copy_from_slice(ifid);
        let header: ZHeader = read_back(&file);
        let found = header.ifid.unwrap();
        assert_eq!((found.offset, found.text.as_str()), (0x600, "0123ABCD-4567-89EF-0123-456789ABCDEF"));
        assert_eq!(&file[0x600..0x600 + ifid.len()], &found.to_bytes()[..]);
        // A mention with no closing `//`, or with a character an IFID cannot have, is none.
        file[0x600 + ifid.len() - 1] = b' ';
        assert_eq!(read_back::<ZHeader>(&file).ifid, None);
        file[0x600..0x600 + 12].copy_from_slice(b"UUID://abcd/");
        assert_eq!(read_back::<ZHeader>(&file).ifid, None);
    }

    #[test]
    fn what_is_not_a_story_file_is_not_read() {
        assert_eq!(ZHeader::read(&story(0, 1, *b"000000", 0x800)), None, "no version 0");
        assert_eq!(ZHeader::read(&story(9, 1, *b"000000", 0x800)), None, "no version 9");
        assert_eq!(ZHeader::read(&story(3, 1, *b"000000", 0x3FF)), None, "static memory past the end");
        let mut inside = story(3, 1, *b"000000", 0x800);
        inside[0x0E..0x10].copy_from_slice(&0x20u16.to_be_bytes());
        assert_eq!(ZHeader::read(&inside), None, "static memory inside the header");
        assert_eq!(ZHeader::read(&story(3, 1, *b"000000", 0x800)[..63]), None, "too short");
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<ZHeader>(500, |noise: &mut Noise| {
            let mut file = noise.bytes(0x800);
            file[0] = 1 + noise.byte() % 8;
            file[0x0E] = noise.byte() % 8;
            file[0x0F] = 0x40 | noise.byte();
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::story;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;
        use crate::headers::z_machine::ZHeader;

        fn medium(file: &[u8]) -> Medium {
            let medium = Medium::from(&read_back::<ZHeader>(file));
            conforms(&medium);
            medium
        }

        #[test]
        fn the_pages_example() {
            let mut file = story(3, 88, *b"840726", 0x1000);
            file[0x1C..0x1E].copy_from_slice(&0xA129u16.to_be_bytes());
            let expected = Medium::new(slug("z-machine"))
                .kind_key(8, 3u64)
                .kind_key(9, 88u64)
                .kind_key(10, "840726")
                .kind_key(11, 0xA129u64);
            assert_eq!(medium(&file), expected);
        }

        #[test]
        fn a_checksum_of_0_is_written_from_version_3_and_none_before() {
            assert_eq!(medium(&story(3, 1, *b"830101", 0x800)).kind_keys.get(&11), Some(&0u64.into()));
            let early = medium(&story(1, 1, *b"\0\0\0\0\0\0", 0x800));
            assert_eq!(early, Medium::new(slug("z-machine")).kind_key(8, 1u64).kind_key(9, 1u64));
        }

        #[test]
        fn a_modern_story_gives_its_ifid() {
            let mut file = story(8, 3, *b"240615", 0x1000);
            let ifid = b"UUID://ABCDEF01-2345-6789-ABCD-EF0123456789//";
            file[0x900..0x900 + ifid.len()].copy_from_slice(ifid);
            let modern = medium(&file);
            assert_eq!(modern.kind_keys.get(&12), Some(&"ABCDEF01-2345-6789-ABCD-EF0123456789".into()));
        }
    }
}
