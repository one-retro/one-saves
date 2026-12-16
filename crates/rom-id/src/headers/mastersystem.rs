//! Master System and Game Gear: the TMR SEGA header, the SDSC or Codemasters header in the 16
//! bytes before it, and the [`mastersystem`](https://docs.1retro.com/specifications/media/mastersystem/)
//! medium they describe.
//!
//! A cartridge carries the TMR SEGA header in the last 16 bytes of its first 32 KiB, at $7FF0, or
//! of its first 16 or 8 KiB on a smaller ROM. The export Master System BIOS checks it, so most
//! export games have one, and some Japanese games have none. A Game Gear cartridge carries the same
//! header, which its console never checks, so its checksum and size code are often wrong. The 16
//! bytes before the header can hold homebrew's SDSC header or the one Codemasters put on their
//! games, and [`SmsHeader`] keeps either beside it, as [`snes::SnesHeader`](super::snes::SnesHeader)
//! keeps its extension.
//!
//! [SMS Power!](https://www.smspower.org/Development/ROMHeader) is the reference for every field,
//! with its pages on the [SDSC](https://www.smspower.org/Development/SDSCHeader) and
//! [Codemasters](https://www.smspower.org/Development/CodemastersHeader) headers.

use super::HeaderReader;
use crate::source::Source;

/// What the TMR SEGA header opens with.
const MAGIC: &[u8; 8] = b"TMR SEGA";
/// What an SDSC header opens with.
const SDSC: &[u8; 4] = b"SDSC";
/// Where the TMR SEGA header can sit, in the order they are tried: at the end of the first 32 KiB,
/// then of the first 16 KiB and 8 KiB, for a ROM that small.
pub(crate) const PLACES: [usize; 3] = [0x7FF0, 0x3FF0, 0x1FF0];
/// Each header's length.
pub(crate) const LEN: usize = 16;
/// Where a Codemasters header sits.
const CODEMASTERS: usize = 0x7FE0;
/// The Z80 sees the first 48 KiB of the ROM at $0000 to $BFFF when the game starts, and an SDSC
/// header's pointers are addresses there.
const Z80_ROM: usize = 0xC000;
/// How much of an SDSC string to read first.
const STRING_PIECE: u64 = 0x100;

/// A TMR SEGA header, the 16 bytes at $7FF0, $3FF0 or $1FF0, and the SDSC or Codemasters header
/// in the 16 bytes before it, where there is one.
///
/// The eight bytes `TMR SEGA` at its start are always there, so they are not kept:
/// [`read`](HeaderReader::read) takes nothing else, and [`to_bytes`](HeaderReader::to_bytes) writes
/// them back.
///
/// ```
/// use rom_id::headers::{HeaderReader, mastersystem::SmsHeader};
///
/// let mut rom = vec![0u8; 0x2_0000];
/// rom[0x7FF0..0x8000].copy_from_slice(b"TMR SEGA\0\0\x8F\x1A\x26\x70\x20\x4C");
/// let header = SmsHeader::read(&rom).unwrap();
/// assert_eq!((header.product_code_text().as_deref(), header.version(), header.region()), (Some("27026"), 0, 4));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmsHeader {
    /// Where the TMR SEGA header sat: $7FF0, $3FF0 or $1FF0. Not a field of the header.
    pub base: u64,
    /// The file's length in bytes, which is the ROM's. Not a field of the header, whose size code
    /// often understates it.
    pub rom_len: u64,
    /// The 16 bytes before the TMR SEGA header, where they are an SDSC or a Codemasters header.
    pub preceding: Option<Preceding>,
    /// $7FF8: reserved, often $00 $00, $FF $FF or two spaces.
    pub reserved: [u8; 2],
    /// $7FFA: the checksum the export Master System BIOS checks, little-endian.
    pub checksum: u16,
    /// $7FFC: the product code's last four digits in BCD, little-endian.
    pub product_code: [u8; 2],
    /// $7FFE: the product code's first digit (high nibble) and the version (low nibble).
    pub product_version: u8,
    /// $7FFF: the region (high nibble) and the ROM size code (low nibble).
    pub region_rom_size: u8,
}

/// The header in the 16 bytes before a TMR SEGA header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Preceding {
    /// Homebrew's SDSC header, which `SDSC` opens.
    Sdsc(Sdsc),
    /// The header Codemasters put on their games, at $7FE0.
    Codemasters(Codemasters),
}

impl HeaderReader for SmsHeader {
    /// Reads the first TMR SEGA header of $7FF0, $3FF0 and $1FF0, and the header before it.
    ///
    /// `TMR SEGA` is all the export BIOS needs to find the header, and all this needs. The 16
    /// bytes before it are an SDSC header where `SDSC` opens them. Before the header at $7FF0, they
    /// are a Codemasters header where its checksum and the word after it add up to $10000 and its
    /// reserved bytes are $00. A checksum of 0 has no inverse that fits, which keeps bytes of $00
    /// from reading as one.
    ///
    /// An SDSC header's pointers are addresses the Z80 sees the ROM at when the game starts, which
    /// are the ROM's own offsets below $C000. The strings they lead to have to end with a $00 below
    /// that.
    fn read(file: &[u8]) -> Option<Self> {
        SmsHeader::read_from(file)
    }

    fn offset(&self) -> u64 {
        if self.preceding.is_some() { self.base - LEN as u64 } else { self.base }
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(2 * LEN);
        match &self.preceding {
            Some(Preceding::Sdsc(sdsc)) => {
                bytes.extend_from_slice(SDSC);
                bytes.extend_from_slice(&[sdsc.version[0], sdsc.version[1], sdsc.day, sdsc.month]);
                bytes.extend_from_slice(&sdsc.year);
                for pointer in [sdsc.author_pointer, sdsc.name_pointer, sdsc.description_pointer] {
                    bytes.extend_from_slice(&pointer.to_le_bytes());
                }
            }
            Some(Preceding::Codemasters(c)) => {
                bytes.extend_from_slice(&[c.banks, c.day, c.month, c.year, c.hour, c.minute]);
                bytes.extend_from_slice(&c.checksum.to_le_bytes());
                bytes.extend_from_slice(&c.inverse_checksum.to_le_bytes());
                bytes.extend_from_slice(&c.reserved);
            }
            None => {}
        }
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&self.reserved);
        bytes.extend_from_slice(&self.checksum.to_le_bytes());
        bytes.extend_from_slice(&self.product_code);
        bytes.extend_from_slice(&[self.product_version, self.region_rom_size]);
        bytes
    }
}

/// The header in the 16 bytes before the TMR SEGA header at `base`, where they are one.
fn preceding<S: Source + ?Sized>(file: &S, base: usize) -> Option<Preceding> {
    let b = file.bytes((base - LEN) as u64, LEN)?;
    if b[..4] == SDSC[..] {
        let pointer = |at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
        let (author_pointer, name_pointer, description_pointer) = (pointer(10), pointer(12), pointer(14));
        return Some(Preceding::Sdsc(Sdsc {
            version: [b[4], b[5]],
            day: b[6],
            month: b[7],
            year: [b[8], b[9]],
            author_pointer,
            name_pointer,
            description_pointer,
            author: string_at(file, author_pointer),
            name: string_at(file, name_pointer),
            description: string_at(file, description_pointer),
        }));
    }
    let checksum = u16::from_le_bytes([b[6], b[7]]);
    let inverse_checksum = u16::from_le_bytes([b[8], b[9]]);
    let sums = u32::from(checksum) + u32::from(inverse_checksum) == 0x1_0000;
    if base != CODEMASTERS + LEN || !sums || b[10..] != [0; 6] {
        return None;
    }
    Some(Preceding::Codemasters(Codemasters {
        banks: b[0],
        day: b[1],
        month: b[2],
        year: b[3],
        hour: b[4],
        minute: b[5],
        checksum,
        inverse_checksum,
        reserved: b[10..].try_into().ok()?,
    }))
}

impl SmsHeader {
    /// The TMR SEGA header at the first of its places `file` holds one at, as
    /// [`read`](HeaderReader::read) gives it: what the crate's identification reads too.
    pub(crate) fn read_from<S: Source + ?Sized>(file: &S) -> Option<Self> {
        PLACES.into_iter().find_map(|at| {
            let b = file.bytes(at as u64, LEN)?;
            (b[..8] == MAGIC[..]).then(|| SmsHeader {
                base: at as u64,
                rom_len: file.size(),
                preceding: preceding(file, at),
                reserved: [b[8], b[9]],
                checksum: u16::from_le_bytes([b[10], b[11]]),
                product_code: [b[12], b[13]],
                product_version: b[14],
                region_rom_size: b[15],
            })
        })
    }

    /// The product code in decimal digits: the four BCD digits at $7FFC, after the first digit
    /// $7FFE's high nibble gives, from 0 to 15, where it is not 0. `26 70 20` is `27026`, and
    /// `26 70 A0` is `107026`. `None` where a nibble at $7FFC is not a decimal digit.
    #[must_use]
    pub fn product_code_text(&self) -> Option<String> {
        let digits = format!("{:02}{:02}", bcd(self.product_code[1])?, bcd(self.product_code[0])?);
        Some(match self.product_version >> 4 {
            0 => digits,
            first => format!("{first}{digits}"),
        })
    }

    /// The version, $7FFE's low nibble: 0 for the first release.
    #[must_use]
    pub fn version(&self) -> u8 {
        self.product_version & 0x0F
    }

    /// The region, $7FFF's high nibble: $3 and $4 for a Master System game for Japan or for export,
    /// $5, $6 and $7 for a Game Gear game for Japan, for export, or for everywhere.
    #[must_use]
    pub fn region(&self) -> u8 {
        self.region_rom_size >> 4
    }

    /// The ROM size code, $7FFF's low nibble, which says how much the export BIOS sums. It often
    /// understates the ROM.
    #[must_use]
    pub fn rom_size_code(&self) -> u8 {
        self.region_rom_size & 0x0F
    }

    /// The SDSC header before the TMR SEGA header, where there is one.
    #[must_use]
    pub fn sdsc(&self) -> Option<&Sdsc> {
        match &self.preceding {
            Some(Preceding::Sdsc(sdsc)) => Some(sdsc),
            _ => None,
        }
    }

    /// The Codemasters header before the TMR SEGA header, where there is one.
    #[must_use]
    pub fn codemasters(&self) -> Option<&Codemasters> {
        match &self.preceding {
            Some(Preceding::Codemasters(codemasters)) => Some(codemasters),
            _ => None,
        }
    }
}

/// An SDSC header, the 16 bytes before a TMR SEGA header, which homebrew carries.
///
/// The four bytes `SDSC` at its start are always there, so they are not kept. Its name, author and
/// description are strings elsewhere in the ROM, which its pointers lead to. They are not part of
/// the header and not in [`SmsHeader::to_bytes`](HeaderReader::to_bytes), but
/// [`SmsHeader::read`](HeaderReader::read) keeps them beside it, since the medium needs them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sdsc {
    /// $7FE4: the version, a BCD major and a BCD minor: `10 46` is 10.46.
    pub version: [u8; 2],
    /// $7FE6: the release date's day, in BCD.
    pub day: u8,
    /// $7FE7: the release date's month, in BCD.
    pub month: u8,
    /// $7FE8: the release date's year, four BCD digits, little-endian: `11 20` is 2011.
    pub year: [u8; 2],
    /// $7FEA: the author's address, little-endian, and none for $0000 or $FFFF.
    pub author_pointer: u16,
    /// $7FEC: the name's address, as the author's.
    pub name_pointer: u16,
    /// $7FEE: the description's address, as the author's.
    pub description_pointer: u16,
    /// The bytes [`author_pointer`](Sdsc::author_pointer) leads to, up to the $00 that ends them.
    /// `None` where it leads nowhere in the ROM, or to no $00. Not part of the header.
    pub author: Option<Vec<u8>>,
    /// The bytes the name's pointer leads to, as [`author`](Sdsc::author). Not part of the header.
    pub name: Option<Vec<u8>>,
    /// The bytes the description's pointer leads to, as [`author`](Sdsc::author). Not part of the
    /// header.
    pub description: Option<Vec<u8>>,
}

/// The bytes at `pointer` up to the $00 that ends them, where the pointer is not $0000 or $FFFF,
/// and the $00 is in the ROM and below $C000.
///
/// It reads a piece at a time, each twice the last, so a probe that holds only the header asks for
/// a few hundred bytes for a short string, and for no more than the ROM below $C000 in a few
/// rounds for a long one.
fn string_at<S: Source + ?Sized>(file: &S, pointer: u16) -> Option<Vec<u8>> {
    if matches!(pointer, 0x0000 | 0xFFFF) {
        return None;
    }
    let end = file.size().min(Z80_ROM as u64);
    let mut at = u64::from(pointer);
    let mut piece = STRING_PIECE;
    let mut string = Vec::new();
    while at < end {
        let len = usize::try_from((end - at).min(piece)).ok()?;
        let bytes = file.bytes(at, len)?;
        if let Some(stop) = bytes.iter().position(|&byte| byte == 0) {
            string.extend_from_slice(&bytes[..stop]);
            return Some(string);
        }
        string.extend_from_slice(bytes);
        at += len as u64;
        piece *= 2;
    }
    None
}

/// `bytes` as UTF-8 text, where it is some and has no control character but those `allowed`.
fn sdsc_text(bytes: Option<&[u8]>, allowed: &[char]) -> Option<String> {
    let text = std::str::from_utf8(bytes?).ok()?;
    let clean = !text.is_empty() && text.chars().all(|c| !c.is_control() || allowed.contains(&c));
    clean.then(|| text.to_owned())
}

impl Sdsc {
    /// The version as a major and a minor, `10.46`. `None` where a nibble is not a decimal digit.
    #[must_use]
    pub fn version_text(&self) -> Option<String> {
        Some(format!("{}.{:02}", bcd(self.version[0])?, bcd(self.version[1])?))
    }

    /// The release date, `2011-04-21`, or as much of it as is given: the day can be 0, and the
    /// month with it. `None` for a year of 0, for a nibble that is not a decimal digit, and for a
    /// day the month does not have.
    #[must_use]
    pub fn date_text(&self) -> Option<String> {
        let year = u16::from(bcd(self.year[1])?) * 100 + u16::from(bcd(self.year[0])?);
        date_text(year, bcd(self.month)?, bcd(self.day)?)
    }

    /// The name, as UTF-8, where it is not empty and has no control character.
    #[must_use]
    pub fn name_text(&self) -> Option<String> {
        sdsc_text(self.name.as_deref(), &[])
    }

    /// The author, as the name is read.
    #[must_use]
    pub fn author_text(&self) -> Option<String> {
        sdsc_text(self.author.as_deref(), &[])
    }

    /// The description, as UTF-8, where it is not empty and has no control character but the line
    /// breaks it may have.
    #[must_use]
    pub fn description_text(&self) -> Option<String> {
        sdsc_text(self.description.as_deref(), &['\r', '\n'])
    }
}

/// A Codemasters header, the 16 bytes at $7FE0, which Codemasters put on their Master System and
/// Game Gear games.
///
/// It has no signature. Its checksum and the word after it add up to $10000, which is how
/// [`SmsHeader::read`](HeaderReader::read) knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Codemasters {
    /// $7FE0: how many 16 KiB banks the checksum covers.
    pub banks: u8,
    /// $7FE1: the build's day, in BCD.
    pub day: u8,
    /// $7FE2: the build's month, in BCD.
    pub month: u8,
    /// $7FE3: the build's year, two BCD digits of 19xx.
    pub year: u8,
    /// $7FE4: the build's hour, in BCD, on a 24-hour clock.
    pub hour: u8,
    /// $7FE5: the build's minute, in BCD.
    pub minute: u8,
    /// $7FE6: the sum of the ROM's little-endian words but the TMR SEGA header's, little-endian.
    pub checksum: u16,
    /// $7FE8: $10000 less the checksum, little-endian.
    pub inverse_checksum: u16,
    /// $7FEA: reserved, and $00.
    pub reserved: [u8; 6],
}

impl Codemasters {
    /// The build's date, `1993-08-31`, its two-digit year read as 19xx. `None` for a nibble that
    /// is not a decimal digit, and for a day or month that does not exist.
    #[must_use]
    pub fn date_text(&self) -> Option<String> {
        let (day, month) = (bcd(self.day)?, bcd(self.month)?);
        if day == 0 || month == 0 {
            return None;
        }
        date_text(1900 + u16::from(bcd(self.year)?), month, day)
    }
}

/// A BCD byte's value, or `None` where a nibble is not a decimal digit.
fn bcd(byte: u8) -> Option<u8> {
    let (high, low) = (byte >> 4, byte & 0x0F);
    (high <= 9 && low <= 9).then_some(high * 10 + low)
}

/// A date as the format writes one: the year alone for a month and day of 0, the year and month
/// for a day of 0, or all three. `None` for a year of 0, or a month or day that does not exist.
fn date_text(year: u16, month: u8, day: u8) -> Option<String> {
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    match (month, day) {
        _ if year == 0 => None,
        (0, 0) => Some(format!("{year:04}")),
        (1..=12, 0) => Some(format!("{year:04}-{month:02}")),
        (1..=12, day) if day <= days => Some(format!("{year:04}-{month:02}-{day:02}")),
        _ => None,
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::{Preceding, SmsHeader};
    use crate::headers::values::slug;

    /// The regions $7FFF names, by its high nibble from $3.
    const REGIONS: [&str; 5] = ["sms-japan", "sms-export", "gg-japan", "gg-export", "gg-international"];

    /// The `mastersystem` medium a TMR SEGA header describes, keys 8 to 17 as the page defines
    /// them, with the SDSC or Codemasters header before it.
    ///
    /// The TMR SEGA header gives `product_code`, `version` and `region`, and `rom` is the ROM's own
    /// length, since the size code understates it. An SDSC header gives `title`, `author`,
    /// `description`, `program_version` and `date`, and a Codemasters header its build's `date`.
    ///
    /// No header names the mapper, the peripherals, the FM chip or Master System mode, or says
    /// whether the cartridge keeps a save, so `mapper`, `peripherals`, `fm`, `sms_mode` and `save`
    /// are left out. A Codemasters header hints at the Codemasters mapper, which is no proof of it.
    /// No cartridge of this kind has a clock.
    impl From<&SmsHeader> for Medium {
        fn from(header: &SmsHeader) -> Medium {
            let mut medium = Medium::new(slug("mastersystem"));
            if let Some(product_code) = header.product_code_text() {
                medium = medium.kind_key(8, product_code);
            }
            medium = medium.kind_key(9, header.version());
            if let Some(region) = REGIONS.get(usize::from(header.region()).wrapping_sub(3)) {
                medium = medium.kind_key(10, *region);
            }
            match &header.preceding {
                Some(Preceding::Sdsc(sdsc)) => {
                    let keys = [
                        (11, sdsc.name_text()),
                        (12, sdsc.author_text()),
                        (13, sdsc.description_text()),
                        (14, sdsc.version_text()),
                        (15, sdsc.date_text()),
                    ];
                    for (key, value) in keys {
                        if let Some(value) = value {
                            medium = medium.kind_key(key, value);
                        }
                    }
                }
                Some(Preceding::Codemasters(codemasters)) => {
                    if let Some(date) = codemasters.date_text() {
                        medium = medium.kind_key(15, date);
                    }
                }
                None => {}
            }
            if header.rom_len > 0 {
                medium = medium.kind_key(17, header.rom_len);
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A ROM of `len` bytes with a TMR SEGA header at `at` ending in these four bytes.
    fn rom(len: usize, at: usize, tail: [u8; 4]) -> Vec<u8> {
        let mut rom = vec![0u8; len];
        rom[at..at + 12].copy_from_slice(b"TMR SEGA\xFF\xFF\x8F\x1A");
        rom[at + 12..at + 16].copy_from_slice(&tail);
        rom
    }

    /// The page's example: product code 27026, the first version, a Master System game for export.
    const EXPORT: [u8; 4] = [0x26, 0x70, 0x20, 0x4C];

    #[test]
    fn a_tmr_sega_header_reads_its_fields() {
        let header: SmsHeader = read_back(&rom(0x4_0000, 0x7FF0, EXPORT));
        assert_eq!((header.base, header.rom_len, header.reserved), (0x7FF0, 0x4_0000, [0xFF, 0xFF]));
        assert_eq!((header.checksum, header.product_code_text().as_deref()), (0x1A8F, Some("27026")));
        assert_eq!((header.version(), header.region(), header.rom_size_code()), (0, 4, 0xC));
        assert_eq!(header.preceding, None);
        // A first digit past 9, and a second version.
        let header: SmsHeader = read_back(&rom(0x4_0000, 0x7FF0, [0x26, 0x70, 0xA1, 0x4C]));
        assert_eq!((header.product_code_text().as_deref(), header.version()), (Some("107026"), 1));
        // A first digit of 0 adds nothing.
        let header: SmsHeader = read_back(&rom(0x4_0000, 0x7FF0, [0x07, 0x50, 0x00, 0x6C]));
        assert_eq!(header.product_code_text().as_deref(), Some("5007"));
        // A nibble that is not a digit.
        let header: SmsHeader = read_back(&rom(0x4_0000, 0x7FF0, [0x2A, 0x70, 0x20, 0x4C]));
        assert_eq!(header.product_code_text(), None);
    }

    #[test]
    fn a_small_rom_has_its_header_at_the_end_of_its_first_16_or_8_kib() {
        assert_eq!(read_back::<SmsHeader>(&rom(0x4000, 0x3FF0, EXPORT)).base, 0x3FF0);
        assert_eq!(read_back::<SmsHeader>(&rom(0x2000, 0x1FF0, EXPORT)).base, 0x1FF0);
        // $7FF0 goes first.
        let mut bytes = rom(0x8000, 0x3FF0, EXPORT);
        bytes[0x7FF0..0x7FF8].copy_from_slice(MAGIC);
        assert_eq!(read_back::<SmsHeader>(&bytes).base, 0x7FF0);
    }

    /// A ROM with the page's TMR SEGA header and an SDSC header before it, whose strings sit at
    /// $1000, $1010 and $1020.
    fn homebrew() -> Vec<u8> {
        let mut bytes = rom(0x8000, 0x7FF0, EXPORT);
        bytes[0x7FE0..0x7FF0].copy_from_slice(b"SDSC\x10\x46\x21\x04\x11\x20\x00\x10\x10\x10\x20\x10");
        bytes[0x1000..0x1005].copy_from_slice(b"Maxim");
        bytes[0x1010..0x1019].copy_from_slice(b"ZEXALL\xE2\x84\xA2");
        bytes[0x1020..0x102B].copy_from_slice(b"Two\r\nlines.");
        bytes
    }

    #[test]
    fn an_sdsc_header_leads_to_its_strings() {
        let header: SmsHeader = read_back(&homebrew());
        assert_eq!(header.offset(), 0x7FE0);
        let sdsc = header.sdsc().unwrap();
        assert_eq!(
            (sdsc.version_text().as_deref(), sdsc.date_text().as_deref()),
            (Some("10.46"), Some("2011-04-21"))
        );
        assert_eq!(sdsc.author_text().as_deref(), Some("Maxim"));
        assert_eq!(sdsc.name_text().as_deref(), Some("ZEXALL™"));
        assert_eq!(sdsc.description_text().as_deref(), Some("Two\r\nlines."));
        // Line breaks are a description's only.
        assert_eq!(sdsc_text(sdsc.description.as_deref(), &[]), None);
        // Before a header at $3FF0, at $3FE0.
        let mut small = vec![0u8; 0x4000];
        small[0x3FE0..0x4000].copy_from_slice(&homebrew()[0x7FE0..0x8000]);
        small[0x1000..0x1030].copy_from_slice(&homebrew()[0x1000..0x1030]);
        let header: SmsHeader = read_back(&small);
        assert_eq!(
            (header.offset(), header.sdsc().and_then(Sdsc::author_text).as_deref()),
            (0x3FE0, Some("Maxim"))
        );
    }

    #[test]
    fn an_sdsc_pointer_of_none_or_of_nowhere_leads_to_nothing() {
        let mut bytes = homebrew();
        // $FFFF and $0000 are none, and $7FFC leads to no $00 before the ROM ends.
        bytes[0x7FEA..0x7FF0].copy_from_slice(&[0xFF, 0xFF, 0x00, 0x00, 0xFC, 0x7F]);
        bytes[0x7FFC..0x8000].fill(0xAA);
        let header: SmsHeader = read_back(&bytes);
        let sdsc = header.sdsc().unwrap();
        assert_eq!((&sdsc.author, &sdsc.name, &sdsc.description), (&None, &None, &None));
        // $C000 is the Z80's RAM.
        bytes.resize(0x1_0000, 0);
        bytes[0xC000] = b'X';
        bytes[0x7FEA..0x7FEC].copy_from_slice(&[0x00, 0xC0]);
        assert_eq!(read_back::<SmsHeader>(&bytes).sdsc().unwrap().author, None);
    }

    #[test]
    fn an_sdsc_date_gives_as_much_as_it_has() {
        let date = |day: u8, month: u8, year: [u8; 2]| {
            let mut bytes = homebrew();
            bytes[0x7FE6..0x7FEA].copy_from_slice(&[day, month, year[0], year[1]]);
            read_back::<SmsHeader>(&bytes).sdsc().unwrap().date_text()
        };
        assert_eq!(date(0x00, 0x00, [0x98, 0x19]).as_deref(), Some("1998"));
        assert_eq!(date(0x00, 0x12, [0x98, 0x19]).as_deref(), Some("1998-12"));
        assert_eq!(date(0x29, 0x02, [0x00, 0x20]).as_deref(), Some("2000-02-29"));
        assert_eq!(date(0x29, 0x02, [0x01, 0x20]), None, "2001 is no leap year");
        assert_eq!(date(0x31, 0x04, [0x11, 0x20]), None);
        assert_eq!(date(0x01, 0x13, [0x11, 0x20]), None);
        assert_eq!(date(0x00, 0x00, [0x00, 0x00]), None);
        assert_eq!(date(0x1A, 0x04, [0x11, 0x20]), None, "not BCD");
    }

    /// Cosmic Spacehead's Codemasters header, as SMS Power! gives its date and time: 31 August
    /// 1993, 10:59. The checksum here is made up.
    fn cosmic_spacehead() -> Vec<u8> {
        let mut bytes = rom(0x4_0000, 0x7FF0, [0x00, 0x00, 0x00, 0x40]);
        bytes[0x7FE0..0x7FEA].copy_from_slice(&[0x10, 0x31, 0x08, 0x93, 0x10, 0x59, 0x34, 0x12, 0xCC, 0xED]);
        bytes
    }

    #[test]
    fn a_codemasters_header_is_known_by_its_checksums() {
        let header: SmsHeader = read_back(&cosmic_spacehead());
        assert_eq!(header.offset(), 0x7FE0);
        let codemasters = header.codemasters().unwrap();
        assert_eq!(
            (codemasters.banks, codemasters.checksum, codemasters.inverse_checksum),
            (0x10, 0x1234, 0xEDCC)
        );
        assert_eq!((codemasters.hour, codemasters.minute), (0x10, 0x59));
        assert_eq!(codemasters.date_text().as_deref(), Some("1993-08-31"));
        let mut bytes = cosmic_spacehead();
        bytes[0x7FE8] ^= 1;
        assert_eq!(read_back::<SmsHeader>(&bytes).preceding, None, "the checksums do not add up");
        let mut bytes = cosmic_spacehead();
        bytes[0x7FEF] = 1;
        assert_eq!(read_back::<SmsHeader>(&bytes).preceding, None, "a reserved byte is not $00");
        // Only before the header at $7FF0.
        let mut small = vec![0u8; 0x4000];
        small[0x3FE0..0x4000].copy_from_slice(&cosmic_spacehead()[0x7FE0..0x8000]);
        assert_eq!(read_back::<SmsHeader>(&small).preceding, None);
    }

    #[test]
    fn what_is_not_a_tmr_sega_header_is_not_read() {
        let mut bytes = rom(0x8000, 0x7FF0, EXPORT);
        bytes[0x7FF0] = b'X';
        assert_eq!(SmsHeader::read(&bytes), None);
        assert_eq!(SmsHeader::read(&rom(0x8000, 0x7FF0, EXPORT)[..0x7FFF]), None, "too short");
        // An SDSC header alone is not read.
        let mut bytes = homebrew();
        bytes[0x7FF0] = b'X';
        assert_eq!(SmsHeader::read(&bytes), None);
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<SmsHeader>(3000, |noise: &mut Noise| {
            let mut file = noise.bytes(0x8000);
            let at = PLACES[usize::from(noise.byte()) % 3];
            file[at..at + 8].copy_from_slice(MAGIC);
            // A third with an SDSC header before it, and a third with a Codemasters header.
            match noise.byte() % 3 {
                0 => file[at - 16..at - 12].copy_from_slice(SDSC),
                1 => {
                    let checksum = u16::from_le_bytes([file[0x7FE6], file[0x7FE7]]) | 1;
                    file[0x7FE6..0x7FE8].copy_from_slice(&checksum.to_le_bytes());
                    file[0x7FE8..0x7FEA].copy_from_slice(&checksum.wrapping_neg().to_le_bytes());
                    file[0x7FEA..0x7FF0].fill(0);
                }
                _ => {}
            }
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{EXPORT, cosmic_spacehead, homebrew, rom};
        use crate::headers::mastersystem::{Preceding, SmsHeader};
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(rom: &[u8]) -> Medium {
            let header: SmsHeader = read_back(rom);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn the_pages_example_and_the_roms_size() {
            let expected = Medium::new(slug("mastersystem"))
                .kind_key(8, "27026")
                .kind_key(9, 0u64)
                .kind_key(10, "sms-export")
                .kind_key(17, 262_144u64);
            assert_eq!(medium(&rom(0x4_0000, 0x7FF0, EXPORT)), expected);
        }

        #[test]
        fn a_game_gear_header_names_its_console_and_a_region_out_of_range_nothing() {
            let region = |byte: u8| {
                medium(&rom(0x4_0000, 0x7FF0, [0x26, 0x23, 0x10, byte])).kind_keys.get(&10).cloned()
            };
            assert_eq!(region(0x3C), Some("sms-japan".into()));
            assert_eq!(region(0x5C), Some("gg-japan".into()));
            assert_eq!(region(0x6C), Some("gg-export".into()));
            assert_eq!(region(0x7C), Some("gg-international".into()));
            assert_eq!(region(0x2C), None);
            assert_eq!(region(0x8C), None);
            let game_gear = medium(&rom(0x4_0000, 0x7FF0, [0x26, 0x23, 0x13, 0x6C]));
            assert_eq!(
                (game_gear.kind_keys.get(&8), game_gear.kind_keys.get(&9)),
                (Some(&"12326".into()), Some(&3u64.into()))
            );
        }

        #[test]
        fn an_sdsc_header_gives_its_strings_version_and_date() {
            let expected = Medium::new(slug("mastersystem"))
                .kind_key(8, "27026")
                .kind_key(9, 0u64)
                .kind_key(10, "sms-export")
                .kind_key(11, "ZEXALL™")
                .kind_key(12, "Maxim")
                .kind_key(13, "Two\r\nlines.")
                .kind_key(14, "10.46")
                .kind_key(15, "2011-04-21")
                .kind_key(17, 32_768u64);
            assert_eq!(medium(&homebrew()), expected);
        }

        #[test]
        fn a_codemasters_header_gives_its_build_date_and_no_mapper() {
            let expected = Medium::new(slug("mastersystem"))
                .kind_key(8, "0000")
                .kind_key(9, 0u64)
                .kind_key(10, "sms-export")
                .kind_key(15, "1993-08-31")
                .kind_key(17, 262_144u64);
            assert_eq!(medium(&cosmic_spacehead()), expected);
            let mut header: SmsHeader = read_back(&cosmic_spacehead());
            if let Some(Preceding::Codemasters(codemasters)) = &mut header.preceding {
                codemasters.month = 0x00;
            }
            let undated = Medium::from(&header);
            conforms(&undated);
            assert_eq!(undated.kind_keys.get(&15), None);
        }
    }
}
