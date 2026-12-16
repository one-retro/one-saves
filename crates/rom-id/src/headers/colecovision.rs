//! ColecoVision: the cartridge header at $8000, and the
//! [`colecovision`](https://docs.1retro.com/specifications/media/colecovision/) medium it
//! describes.
//!
//! The cartridge's first bytes are a header the BIOS reads. $AA $55 sends the BIOS through its
//! title screen, and $55 $AA, a test cartridge's, straight to the game. Pointers to the tables the
//! BIOS's routines use follow, then the address the game starts at, then a jump for each restart
//! and interrupt. At $8024 the title screen's string gives the game's name, its maker and a year,
//! as `DONKEY KONG/NINTENDO/1982`. The BIOS reads the name up to the first `/`, the maker up to the
//! second, and the four bytes after that. Addresses are little-endian.
//!
//! The [ColecoVision Coding
//! Guide](https://cdn.hackaday.io/files/1959548383695936/COLECOVISION%20CODING%20GUIDE.pdf) is the
//! reference for the header, and its listing of the BIOS for how the string is read.

use super::HeaderReader;
use super::values::{ascii, unpadded};
use crate::source::Source;

/// The bytes that send the BIOS through its title screen.
const TITLE_SCREEN: [u8; 2] = [0xAA, 0x55];
/// The bytes of a test cartridge, which skips it.
const TEST: [u8; 2] = [0x55, 0xAA];
/// The header's length before the string.
const FIXED_LEN: usize = 0x24;
/// The most bytes of a name or a maker taken: a line of the screen.
const MAX_PART: usize = 32;
/// The furthest a header can reach: the fixed fields, and a string whose two slashes each come
/// within [`MAX_PART`] bytes of what is before them, then the four bytes of the year.
const MAX_LEN: usize = FIXED_LEN + 2 * (MAX_PART + 1) + 4;

/// A ColecoVision cartridge header: $8000 to $8023, and the string at $8024 the BIOS reads.
///
/// ```
/// use rom_id::headers::{HeaderReader, colecovision::ColecoHeader};
///
/// let mut rom = vec![0u8; 0x2000];
/// rom[..2].copy_from_slice(&[0xAA, 0x55]);
/// rom[0x0A..0x0C].copy_from_slice(&0x8100u16.to_le_bytes());
/// rom[0x24..0x3D].copy_from_slice(b"DONKEY KONG/NINTENDO/1982");
/// let header = ColecoHeader::read(&rom).unwrap();
/// assert_eq!(header.parts(), Some((&b"DONKEY KONG"[..], &b"NINTENDO"[..], &b"1982"[..])));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColecoHeader {
    /// $8000: $AA $55 for the title screen, $55 $AA for a test cartridge.
    pub test: [u8; 2],
    /// $8002: the sprite table in RAM the BIOS's routines use.
    pub local_spr_table: u16,
    /// $8004: the sprite order table.
    pub sprite_order: u16,
    /// $8006: the work buffer.
    pub work_buffer: u16,
    /// $8008: the controller map.
    pub controller_map: u16,
    /// $800A: where the game starts.
    pub start_game: u16,
    /// $800C to $8023: three bytes each, a jump as a rule, for RST $08, $10, $18, $20, $28 and
    /// $30, the maskable interrupt, and the non-maskable one.
    pub vectors: [[u8; 3]; 8],
    /// $8024: the title screen's string, from the name through the four bytes after the second
    /// `/`. Empty for a test cartridge, whose string the BIOS does not read.
    pub game_name: Vec<u8>,
}

impl HeaderReader for ColecoHeader {
    /// Reads the header at the start of a cartridge dump.
    ///
    /// It has to start $AA $55 or $55 $AA, and start the game in the cartridge, from $8000 up.
    /// After $AA $55 the string has to be there: a name and a maker of at most 32 bytes each, each
    /// ended by a `/`, and four bytes more.
    fn read(file: &[u8]) -> Option<Self> {
        ColecoHeader::read_from(file)
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(FIXED_LEN + self.game_name.len());
        bytes.extend_from_slice(&self.test);
        for word in
            [self.local_spr_table, self.sprite_order, self.work_buffer, self.controller_map, self.start_game]
        {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes.extend(self.vectors.iter().flatten());
        bytes.extend_from_slice(&self.game_name);
        bytes
    }
}

/// The string as the BIOS reads it: up to a `/`, up to another, and four bytes.
fn string(bytes: &[u8]) -> Option<&[u8]> {
    let slash = |from: usize| {
        bytes
            .get(from..)
            .and_then(|rest| rest.iter().take(MAX_PART + 1).position(|&b| b == b'/'))
            .map(|n| from + n)
    };
    let first = slash(0)?;
    let second = slash(first + 1)?;
    bytes.get(..second + 5)
}

impl ColecoHeader {
    /// The header at the start of `file`, as [`read`](HeaderReader::read) gives it: what the
    /// crate's identification reads too. A header reaches no further than its limits allow, so
    /// that much of the file is all it reads.
    pub(crate) fn read_from<S: Source + ?Sized>(file: &S) -> Option<Self> {
        let file = file.up_to(0, MAX_LEN)?;
        let b = file.get(..FIXED_LEN)?;
        let test: [u8; 2] = [b[0], b[1]];
        if test != TITLE_SCREEN && test != TEST {
            return None;
        }
        let word = |at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
        let start_game = word(0x0A);
        if start_game < 0x8000 {
            return None;
        }
        let mut vectors = [[0u8; 3]; 8];
        for (n, vector) in vectors.iter_mut().enumerate() {
            vector.copy_from_slice(&b[0x0C + 3 * n..0x0F + 3 * n]);
        }
        let game_name = if test == TITLE_SCREEN { string(&file[FIXED_LEN..])?.to_vec() } else { Vec::new() };
        Some(ColecoHeader {
            test,
            local_spr_table: word(0x02),
            sprite_order: word(0x04),
            work_buffer: word(0x06),
            controller_map: word(0x08),
            start_game,
            vectors,
            game_name,
        })
    }

    /// The name, the maker and the year in the string at $8024, as text: the name and the maker
    /// without the spaces that end them, all three printable ASCII, and the year four digits.
    /// `None` where any of them is not, since a header alone cannot tell which part is which
    /// otherwise, and for a test cartridge.
    #[must_use]
    pub fn title_maker_year(&self) -> Option<(String, String, String)> {
        let (name, maker, year) = self.parts()?;
        let year = year.iter().all(u8::is_ascii_digit).then(|| ascii(year))??;
        Some((ascii(unpadded(name, b" "))?, ascii(unpadded(maker, b" "))?, year))
    }

    /// The name in the string at $8024, where [`title_maker_year`](ColecoHeader::title_maker_year)
    /// gives all three.
    #[must_use]
    pub fn title(&self) -> Option<String> {
        self.title_maker_year().map(|(title, _, _)| title)
    }

    /// Whether the header starts $55 $AA, a test cartridge's, for which the BIOS skips the title
    /// screen.
    #[must_use]
    pub fn is_test(&self) -> bool {
        self.test == TEST
    }

    /// The string's three parts as the BIOS shows them: the name, the maker and the year's four
    /// bytes. `None` for a test cartridge.
    #[must_use]
    pub fn parts(&self) -> Option<(&[u8], &[u8], &[u8])> {
        let mut parts = self.game_name.splitn(3, |&b| b == b'/');
        Some((parts.next()?, parts.next()?, parts.next()?))
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::ColecoHeader;
    use crate::headers::values::slug;

    /// The `colecovision` medium a header describes: `title`, `maker` and `year` from the string at
    /// $8024.
    ///
    /// The three are written together or not at all: only where the name and the maker are
    /// printable ASCII and the year is four digits. The page asks a producer that cannot tell
    /// which part is which to leave all three out; a header alone shows only that the string has
    /// the Coding Guide's shape. A test cartridge leaves them out. `board` comes from a database,
    /// not a header, and `save` depends on the board, so both are left out.
    impl From<&ColecoHeader> for Medium {
        fn from(header: &ColecoHeader) -> Medium {
            let mut medium = Medium::new(slug("colecovision"));
            if let Some((title, maker, year)) = header.title_maker_year() {
                medium = medium.kind_key(8, title).kind_key(9, maker).kind_key(10, year);
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// An 8 KiB cartridge whose header starts with `test`, and whose string at $8024 is `string`.
    pub(crate) fn rom(test: [u8; 2], string: &[u8]) -> Vec<u8> {
        let mut rom = vec![0xFFu8; 0x2000];
        rom[..FIXED_LEN].fill(0);
        rom[..2].copy_from_slice(&test);
        rom[0x02..0x0C].copy_from_slice(&[0x00, 0x70, 0x80, 0x70, 0x00, 0x71, 0x6B, 0x70, 0x50, 0x80]);
        for (n, at) in (0x0Cu8..0x24).step_by(3).enumerate() {
            let target = 0x8040 + 4 * u16::try_from(n).unwrap();
            rom[usize::from(at)] = 0xC3;
            rom[usize::from(at) + 1..usize::from(at) + 3].copy_from_slice(&target.to_le_bytes());
        }
        rom[FIXED_LEN..FIXED_LEN + string.len()].copy_from_slice(string);
        rom
    }

    #[test]
    fn a_header_reads_its_fields_and_string() {
        let header: ColecoHeader = read_back(&rom(TITLE_SCREEN, b"DONKEY KONG/NINTENDO/1982"));
        assert_eq!((header.local_spr_table, header.start_game), (0x7000, 0x8050));
        assert_eq!(header.vectors[7], [0xC3, 0x5C, 0x80]);
        assert_eq!(header.parts(), Some((&b"DONKEY KONG"[..], &b"NINTENDO"[..], &b"1982"[..])));
        assert!(!header.is_test());
    }

    #[test]
    fn a_test_cartridge_has_no_string_to_read() {
        let header: ColecoHeader = read_back(&rom(TEST, b""));
        assert!(header.is_test());
        assert_eq!((header.game_name.len(), header.parts()), (0, None));
    }

    #[test]
    fn what_is_not_a_header_is_not_read() {
        assert_eq!(ColecoHeader::read(&[0xAA, 0x55, 0, 0]), None, "too short");
        assert_eq!(ColecoHeader::read(&rom([0xAA, 0x56], b"A/B/1983")), None);
        let mut low = rom(TITLE_SCREEN, b"A/B/1983");
        low[0x0B] = 0x20;
        assert_eq!(ColecoHeader::read(&low), None, "a start below the cartridge");
        assert_eq!(ColecoHeader::read(&rom(TITLE_SCREEN, b"NO SLASHES AT ALL")), None);
        let long = [&[b'A'; 33][..], b"/B/1983"].concat();
        assert_eq!(ColecoHeader::read(&rom(TITLE_SCREEN, &long)), None, "a name past a line");
        assert_eq!(ColecoHeader::read(&rom(TITLE_SCREEN, b"A/B/1983")[..FIXED_LEN + 6]), None, "a cut year");
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<ColecoHeader>(500, |noise: &mut Noise| {
            let mut file = noise.bytes(0x100);
            let test = if noise.byte() < 128 { TITLE_SCREEN } else { TEST };
            file[..2].copy_from_slice(&test);
            file[0x0B] |= 0x80;
            // Slashes somewhere in the first 32 bytes of each part.
            let first = FIXED_LEN + usize::from(noise.byte() % 33);
            file[first] = b'/';
            file[first + 1 + usize::from(noise.byte() % 33)] = b'/';
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{TEST, TITLE_SCREEN, rom};
        use crate::headers::colecovision::ColecoHeader;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(file: &[u8]) -> Medium {
            let header: ColecoHeader = read_back(file);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn donkey_kong_gives_the_pages_example_but_the_board() {
            let expected = Medium::new(slug("colecovision"))
                .kind_key(8, "DONKEY KONG")
                .kind_key(9, "NINTENDO")
                .kind_key(10, "1982");
            assert_eq!(medium(&rom(TITLE_SCREEN, b"DONKEY KONG/NINTENDO/1982")), expected);
        }

        #[test]
        fn a_string_of_another_shape_gives_none_of_the_three() {
            let bare = Medium::new(slug("colecovision"));
            assert_eq!(medium(&rom(TITLE_SCREEN, b"COLECO PRESENTS/A GAME/'83!")), bare, "no year");
            assert_eq!(medium(&rom(TITLE_SCREEN, b"/NINTENDO/1982")), bare, "no name");
            assert_eq!(medium(&rom(TITLE_SCREEN, b"DONKEY\x1DKONG/NINTENDO/1982")), bare, "a BIOS glyph");
            assert_eq!(medium(&rom(TEST, b"DONKEY KONG/NINTENDO/1982")), bare, "a test cartridge");
        }
    }
}
