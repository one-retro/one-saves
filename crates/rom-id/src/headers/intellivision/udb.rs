//! The universal data block at $5000, and the title record its word at $500A points at.

use super::{Spans, words};
use crate::headers::HeaderReader;

/// Where the EXEC reads the universal data block.
const UDB_AT: u32 = 0x5000;
/// The block's length, in words.
const UDB_WORDS: usize = 20;
/// The most characters of title jzIntv reads.
const MAX_TITLE: usize = 64;
/// The years jzIntv takes a record's first word for, less 1900.
const YEARS: std::ops::RangeInclusive<u16> = 77..=150;

/// The universal data block, $5000 to $5013, which a cartridge written for the EXEC starts with.
///
/// Six of its fields are addresses split over two words: the low byte in the first word's low 8
/// bits, and the high byte in the second's. The fields keep both words whole.
///
/// ```
/// use rom_id::headers::{HeaderReader, intellivision::Udb};
///
/// // A `.bin` whose block points at a title at $5014.
/// let mut words = vec![0u16; 0x100];
/// words[4..6].copy_from_slice(&[0x80, 0x51]);
/// words[10..12].copy_from_slice(&[0x14, 0x50]);
/// let bin: Vec<u8> = words.iter().flat_map(|word| word.to_be_bytes()).collect();
/// let udb = Udb::read(&bin).unwrap();
/// assert_eq!((udb.start_address(), udb.title_address()), (Some(0x5180), Some(0x5014)));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Udb {
    /// Where the block sat in the file. Not part of the block.
    pub offset: u64,
    /// $5000: the moving objects' pictures.
    pub mob_pictures: [u16; 2],
    /// $5002: the process table.
    pub process_table: [u16; 2],
    /// $5004: where the game starts.
    pub start: [u16; 2],
    /// $5006: the background's pictures.
    pub background_pictures: [u16; 2],
    /// $5008: the pictures the EXEC loads into GRAM.
    pub gram_pictures: [u16; 2],
    /// $500A: the record of the year and the title.
    pub title: [u16; 2],
    /// $500C: the EXEC's flags.
    pub flags: u16,
    /// $500D: the border's extension into the screen.
    pub border_extension: u16,
    /// $500E: the colour stack's mode.
    pub color_stack_mode: u16,
    /// $500F to $5012: the colour stack.
    pub color_stack: [u16; 4],
    /// $5013: the border's colour.
    pub border_color: u16,
}

impl HeaderReader for Udb {
    /// Reads the block at $5000 of a `.rom` file, by its segments, or of a `.bin` file, by
    /// jzIntv's map. Each of the six addresses has to hold a byte in each word, and the game has to
    /// start somewhere other than $0000.
    fn read(file: &[u8]) -> Option<Self> {
        let (at, available) = Spans::of(file).find(file, UDB_AT)?;
        if available < UDB_WORDS {
            return None;
        }
        let w: Vec<u16> = words(&file[at..at + 2 * UDB_WORDS]).collect();
        let pair = |n: usize| [w[n], w[n + 1]];
        let udb = Udb {
            offset: at as u64,
            mob_pictures: pair(0),
            process_table: pair(2),
            start: pair(4),
            background_pictures: pair(6),
            gram_pictures: pair(8),
            title: pair(10),
            flags: w[12],
            border_extension: w[13],
            color_stack_mode: w[14],
            color_stack: [w[15], w[16], w[17], w[18]],
            border_color: w[19],
        };
        let bytes = w[..12].iter().all(|&word| word <= 0xFF);
        (bytes && udb.start_address().is_some_and(|start| start != 0)).then_some(udb)
    }

    fn offset(&self) -> u64 {
        self.offset
    }

    fn to_bytes(&self) -> Vec<u8> {
        let pairs =
            [self.mob_pictures, self.process_table, self.start, self.background_pictures, self.gram_pictures];
        pairs
            .iter()
            .chain([&self.title])
            .flatten()
            .chain([&self.flags, &self.border_extension, &self.color_stack_mode])
            .chain(&self.color_stack)
            .chain([&self.border_color])
            .flat_map(|word| word.to_be_bytes())
            .collect()
    }
}

/// An address split over two words, where each holds a byte.
fn address([low, high]: [u16; 2]) -> Option<u16> {
    Some(u16::from_be_bytes([u8::try_from(high).ok()?, u8::try_from(low).ok()?]))
}

impl Udb {
    /// Where the game starts.
    #[must_use]
    pub fn start_address(&self) -> Option<u16> {
        address(self.start)
    }

    /// Where the record of the year and the title is.
    #[must_use]
    pub fn title_address(&self) -> Option<u16> {
        address(self.title)
    }
}

/// The record of a year and a title the universal data block points at, which the console shows
/// after "Mattel Electronics presents".
///
/// ```
/// use rom_id::headers::{HeaderReader, intellivision::IntvTitle};
///
/// let mut words = vec![0u16; 0x100];
/// words[4..6].copy_from_slice(&[0x80, 0x51]);
/// words[10..12].copy_from_slice(&[0x14, 0x50]);
/// words[0x14] = 80;
/// for (n, c) in b"ASTROSMASH".iter().enumerate() {
///     words[0x15 + n] = u16::from(*c);
/// }
/// let bin: Vec<u8> = words.iter().flat_map(|word| word.to_be_bytes()).collect();
/// let title = IntvTitle::read(&bin).unwrap();
/// assert_eq!((title.year_text(), title.text_ascii().as_deref()), ("1980".to_owned(), Some("ASTROSMASH")));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntvTitle {
    /// Where the record sat in the file. Not part of the record.
    pub offset: u64,
    /// Where the console sees the record, as the block gives it. Not part of the record.
    pub address: u16,
    /// The first word: the year, less 1900.
    pub year: u16,
    /// The title's characters, a word each, without the word of 0 that ends them.
    pub text: Vec<u16>,
}

impl HeaderReader for IntvTitle {
    /// Reads the record the block at $5000 points at. As jzIntv requires, its first word has to
    /// give a year from 1977 to 2050. A word of 0 has to end the title within 64 characters, and
    /// the record has to sit in one range of the file's words.
    fn read(file: &[u8]) -> Option<Self> {
        let address = Udb::read(file)?.title_address()?;
        let (at, available) = Spans::of(file).find(file, u32::from(address))?;
        let mut record = words(&file[at..at + 2 * available]);
        let year = record.next().filter(|year| YEARS.contains(year))?;
        let text: Vec<u16> = record.by_ref().take(MAX_TITLE + 1).take_while(|&c| c != 0).collect();
        if text.len() > MAX_TITLE || text.len() + 2 > available {
            return None;
        }
        Some(IntvTitle { offset: at as u64, address, year, text })
    }

    fn offset(&self) -> u64 {
        self.offset
    }

    fn to_bytes(&self) -> Vec<u8> {
        [self.year].iter().chain(&self.text).chain([&0]).flat_map(|word| word.to_be_bytes()).collect()
    }
}

impl IntvTitle {
    /// The year, 1900 and the first word.
    #[must_use]
    pub fn year_text(&self) -> String {
        (1900 + u32::from(self.year)).to_string()
    }

    /// The title as text, where every character is printable ASCII. `None` where one is not.
    #[must_use]
    pub fn text_ascii(&self) -> Option<String> {
        self.text
            .iter()
            .map(|&c| u8::try_from(c).ok().filter(|c| (0x20..=0x7E).contains(c)).map(char::from))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{bin, cartridge, rom};
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    #[test]
    fn a_bins_block_and_title_read() {
        let file = bin(&cartridge(0x5014, 80, b"ASTROSMASH"));
        let udb: Udb = read_back(&file);
        assert_eq!((udb.offset, udb.start_address(), udb.title_address()), (0, Some(0x5180), Some(0x5014)));
        assert_eq!((udb.flags, udb.color_stack, udb.border_color), (0x00C1, [1, 2, 3, 4], 5));
        let title: IntvTitle = read_back(&file);
        assert_eq!((title.offset, title.address, title.year), (0x28, 0x5014, 80));
        assert_eq!(title.text_ascii().as_deref(), Some("ASTROSMASH"));
    }

    #[test]
    fn a_rom_files_segments_place_them() {
        let file = rom(0x50, &cartridge(0x5100, 119, b"Example Quest"), &[]);
        assert_eq!(read_back::<Udb>(&file).offset, 5);
        let title: IntvTitle = read_back(&file);
        assert_eq!((title.offset, title.year_text()), (5 + 0x200, "2019".to_owned()));
    }

    #[test]
    fn what_is_not_a_block_or_a_record_is_not_read() {
        assert_eq!(Udb::read(&[0u8; 0x400]), None, "a game that starts at $0000");
        let mut words = cartridge(0x5014, 80, b"ASTROSMASH");
        words[1] = 0x0151;
        assert_eq!(Udb::read(&bin(&words)), None, "an address word with more than a byte");
        assert_eq!(Udb::read(&bin(&cartridge(0x5014, 80, b"A"))[..38]), None, "too short");
        assert_eq!(IntvTitle::read(&bin(&cartridge(0x5014, 76, b"A"))), None, "a year before 1977");
        assert_eq!(IntvTitle::read(&bin(&cartridge(0x5014, 151, b"A"))), None, "a year after 2050");
        assert_eq!(IntvTitle::read(&bin(&cartridge(0x5014, 80, &[b'A'; 65]))), None, "a title past 64");
        assert_eq!(
            IntvTitle::read(&bin(&cartridge(0x51FF, 80, b"A"))[..0x402]),
            None,
            "an end past the file"
        );
    }

    #[test]
    fn any_block_or_record_read_gives_its_bytes_back() {
        let make = |noise: &mut Noise| {
            let mut words: Vec<u16> =
                (0..0x200).map(|_| u16::from_le_bytes([noise.byte(), noise.byte()])).collect();
            for word in &mut words[..12] {
                *word &= 0xFF;
            }
            words[5] |= 0x50;
            let title = 0x14 + u16::from(noise.byte());
            words[10..12].copy_from_slice(&[title & 0xFF, 0x50 + (title >> 8)]);
            let title = usize::from(title);
            words[title] = 77 + u16::from(noise.byte() % 74);
            let end = title + 1 + usize::from(noise.byte() % 65);
            for word in &mut words[title + 1..end] {
                *word |= 1;
            }
            words[end] = 0;
            bin(&words)
        };
        round_trips::<Udb>(500, make);
        round_trips::<IntvTitle>(500, make);
    }
}
