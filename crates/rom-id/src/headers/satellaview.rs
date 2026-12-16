//! Satellaview: the header of a program written into a Memory Pack, and the
//! [`satellaview`](https://docs.1retro.com/specifications/media/satellaview/) medium it describes.
//!
//! A Satellaview program was broadcast to the BS-X and written into a Memory Pack. It carries a
//! header at $FFB0 to $FFDF of bank $00, which is $7FB0 into a LoROM program and $FFB0 into a HiROM
//! one. The header looks like a Super NES cartridge's, and its checksum is what tells it apart: a
//! program's leaves $FFB0 to $FFDF out of the sum, and a cartridge's does not.
//!
//! [fullsnes](https://problemkaputt.de/fullsnes.htm) is the reference for every field, in its
//! "SNES Cart Satellaview FLASH File Header".

use super::HeaderReader;
use super::values::{shift_jis, unpadded};

/// The header's length, $FFB0 to $FFDF.
const LEN: usize = 0x30;
/// One of the 32 blocks $FFD0 marks: 128 KiB.
const BLOCK: u64 = 0x2_0000;
/// $FFB2's value for a program of tokens for the BS-X's interpreter.
const INTERPRETER: u32 = 0x100;

/// Where in a program a Satellaview header sat, which is how the BS-X maps it. Not a field of the
/// header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SatellaviewLocation {
    /// $7FB0: LoROM, whose map mode at $FFD8 is $20 or $30.
    LoRom,
    /// $FFB0: HiROM, whose map mode at $FFD8 is $21 or $31.
    HiRom,
}

impl SatellaviewLocation {
    /// Where the header starts in the program.
    #[must_use]
    pub fn base(self) -> u64 {
        match self {
            SatellaviewLocation::LoRom => 0x7FB0,
            SatellaviewLocation::HiRom => 0xFFB0,
        }
    }
}

/// A Satellaview program's header, $FFB0 to $FFDF.
///
/// ```
/// use rom_id::headers::{HeaderReader, satellaview::{SatellaviewHeader, SatellaviewLocation}};
///
/// // A LoROM program of 128 KiB that fills one block, its checksum leaving its header out.
/// let mut program = vec![0u8; 0x2_0000];
/// program[0x7FC0..0x7FD0].copy_from_slice(b"BS ZELDA        ");
/// program[0x7FD0] = 0x01;
/// program[0x7FD8] = 0x20;
/// program[0x7FDA] = 0x33;
/// program[0x7FDC..0x7FE0].copy_from_slice(&[0xFF, 0xFF, 0x00, 0x00]);
/// let header = SatellaviewHeader::read(&program).unwrap();
/// assert_eq!((header.location, header.title_text().as_deref()), (SatellaviewLocation::LoRom, Some("BS ZELDA")));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SatellaviewHeader {
    /// Where the header sat. Not a field of the header.
    pub location: SatellaviewLocation,
    /// $FFB0: the maker's code, two characters, garbage where $FFDB reads $01.
    pub maker: [u8; 2],
    /// $FFB2: what the program is: $00000100, little-endian, for the BS-X's tokens, and anything
    /// else for 65C816 code.
    pub program_type: [u8; 4],
    /// $FFB6: reserved, $00.
    pub reserved: [u8; 10],
    /// $FFC0: the title, 7-bit ASCII, 8-bit JIS and Shift JIS, padded with spaces.
    pub title: [u8; 16],
    /// $FFD0: which of a Memory Pack's 32 blocks of 128 KiB the program fills, a bit for each.
    pub blocks: u32,
    /// $FFD4: how many more times a limited program starts, or unlimited with bit 15 clear.
    pub limited_starts: u16,
    /// $FFD6: the month in the high nibble, then the day in the top five bits of $FFD7.
    pub date: [u8; 2],
    /// $FFD8: the map mode, $20 or $30 for LoROM and $21 or $31 for HiROM.
    pub map_mode: u8,
    /// $FFD9: the receiver's power (bit 4), where the program runs (bits 5 and 6), and skipping
    /// St.GIGA's intro (bit 7).
    pub execution: u8,
    /// $FFDA: $33, or a deleted program.
    pub fixed: u8,
    /// $FFDB: unknown, usually $02, and $01 where the maker's code is garbage.
    pub unknown_db: u8,
    /// $FFDC: the checksum's complement.
    pub complement: u16,
    /// $FFDE: the checksum, of every byte but the header's.
    pub checksum: u16,
}

impl HeaderReader for SatellaviewHeader {
    /// Reads the header out of a program, at LoROM's $7FB0 or, failing that, HiROM's $FFB0.
    ///
    /// The map mode has to agree with the place, and the checksum and its complement have to add
    /// up. The checksum has to be the sum of every byte but $FFB0 to $FFDF's: over the whole file,
    /// or over the blocks $FFD0 marks where they are fewer, as they are in a Memory Pack's dump of
    /// a program smaller than the pack.
    fn read(file: &[u8]) -> Option<Self> {
        [SatellaviewLocation::LoRom, SatellaviewLocation::HiRom]
            .into_iter()
            .find_map(|location| at(file, location))
    }

    fn offset(&self) -> u64 {
        self.location.base()
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(&self.maker);
        bytes.extend_from_slice(&self.program_type);
        bytes.extend_from_slice(&self.reserved);
        bytes.extend_from_slice(&self.title);
        bytes.extend_from_slice(&self.blocks.to_le_bytes());
        bytes.extend_from_slice(&self.limited_starts.to_le_bytes());
        bytes.extend_from_slice(&self.date);
        bytes.extend_from_slice(&[self.map_mode, self.execution, self.fixed, self.unknown_db]);
        bytes.extend_from_slice(&self.complement.to_le_bytes());
        bytes.extend_from_slice(&self.checksum.to_le_bytes());
        bytes
    }
}

/// The header at `location`, where its checks pass.
fn at(file: &[u8], location: SatellaviewLocation) -> Option<SatellaviewHeader> {
    let base = usize::try_from(location.base()).ok()?;
    let b = file.get(base..base + LEN)?;
    let complement = u16::from_le_bytes([b[0x2C], b[0x2D]]);
    let checksum = u16::from_le_bytes([b[0x2E], b[0x2F]]);
    let map_mode = b[0x28];
    let agrees = match location {
        SatellaviewLocation::LoRom => map_mode & 0xEF == 0x20,
        SatellaviewLocation::HiRom => map_mode & 0xEF == 0x21,
    };
    if complement ^ checksum != 0xFFFF || !agrees {
        return None;
    }
    let blocks = u32::from_le_bytes([b[0x20], b[0x21], b[0x22], b[0x23]]);
    let header = sum(b);
    let whole = sum(file).wrapping_sub(header);
    let marked = usize::try_from(u64::from(blocks.count_ones()) * BLOCK).ok()?;
    let of_blocks =
        (marked > base + LEN && marked < file.len()).then(|| sum(&file[..marked]).wrapping_sub(header));
    if whole != checksum && of_blocks != Some(checksum) {
        return None;
    }
    Some(SatellaviewHeader {
        location,
        maker: [b[0], b[1]],
        program_type: [b[2], b[3], b[4], b[5]],
        reserved: b[0x06..0x10].try_into().ok()?,
        title: b[0x10..0x20].try_into().ok()?,
        blocks,
        limited_starts: u16::from_le_bytes([b[0x24], b[0x25]]),
        date: [b[0x26], b[0x27]],
        map_mode,
        execution: b[0x29],
        fixed: b[0x2A],
        unknown_db: b[0x2B],
        complement,
        checksum,
    })
}

/// Every byte added together, in 16 bits.
fn sum(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0u16, |sum, &byte| sum.wrapping_add(u16::from(byte)))
}

impl SatellaviewHeader {
    /// The title as text, without the spaces that pad it, where every character takes one byte:
    /// 7-bit ASCII, with $5C a backslash and $7E a tilde, and 8-bit JIS's halfwidth katakana, which
    /// Shift JIS writes alike. A title with a two-byte character of Shift JIS is `None` here. The
    /// medium decodes it whole.
    #[must_use]
    pub fn title_text(&self) -> Option<String> {
        shift_jis(unpadded(&self.title, b" "))
    }

    /// Whether the program is tokens for the BS-X's interpreter rather than 65C816 code.
    #[must_use]
    pub fn interpreter(&self) -> bool {
        u32::from_le_bytes(self.program_type) == INTERPRETER
    }

    /// The program's size in bytes: 128 KiB for each block $FFD0 marks.
    #[must_use]
    pub fn size(&self) -> u64 {
        u64::from(self.blocks.count_ones()) * BLOCK
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::SatellaviewHeader;
    use crate::headers::values::{code, decoded, slug, unpadded};

    /// The `satellaview` medium a program's header describes, keys 8 to 15 as the page defines them.
    ///
    /// `title` is the 16 bytes at $FFC0 alone, as the page says, without the spaces that pad them.
    /// 7-bit ASCII, 8-bit JIS and Shift JIS are one encoding byte for byte, Shift JIS, and the title
    /// is decoded as that, whole, and left out where its bytes are not well-formed, as a two-byte
    /// character cut off at $FFD0 is. Its characters of one byte read as
    /// [`SatellaviewHeader::title_text`] reads them. `maker` is left out where $FFDB reads $01. `runs_from` is left out for bits 5 and 6 reading 2 or 3, which the
    /// BS-X refuses, and `size` where $FFD0 marks no block. `save` and `clock` are absent, as the
    /// page says: a save is the BS-X cartridge's or the pack's, and a program has no clock.
    impl From<&SatellaviewHeader> for Medium {
        fn from(header: &SatellaviewHeader) -> Medium {
            let mut medium = Medium::new(slug("satellaview"));
            if let Some(title) = decoded(encoding_rs::SHIFT_JIS, unpadded(&header.title, b" ")) {
                medium = medium.kind_key(8, title);
            }
            if header.unknown_db != 0x01
                && let Some(maker) = code(&header.maker)
            {
                medium = medium.kind_key(9, maker);
            }
            medium = medium.kind_key(10, if header.interpreter() { "interpreter" } else { "65c816" });
            medium = medium.kind_key(11, if header.map_mode & 1 == 0 { "lorom" } else { "hirom" });
            match (header.execution >> 5) & 3 {
                0 => medium = medium.kind_key(12, "flash"),
                1 => medium = medium.kind_key(12, "psram"),
                _ => {}
            }
            medium =
                medium.kind_key(13, header.execution & 0x10 != 0).kind_key(14, header.execution & 0x80 != 0);
            if header.size() > 0 {
                medium = medium.kind_key(15, header.size());
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A program of `len` bytes, filled with a pattern, with a header at `location`: this title,
    /// map mode, execution byte and block flags, and its checksum.
    fn program(
        len: usize,
        location: SatellaviewLocation,
        title: &[u8; 16],
        map_mode: u8,
        execution: u8,
        blocks: u32,
    ) -> Vec<u8> {
        let mut program: Vec<u8> = (0..len).map(|i| (i % 251).to_le_bytes()[0]).collect();
        let base = usize::try_from(location.base()).unwrap();
        let header = &mut program[base..base + LEN];
        header.fill(0);
        header[..2].copy_from_slice(b"01");
        header[0x10..0x20].copy_from_slice(title);
        header[0x20..0x24].copy_from_slice(&blocks.to_le_bytes());
        header[0x28..0x2C].copy_from_slice(&[map_mode, execution, 0x33, 0x02]);
        seal(&mut program, base, len);
        program
    }

    /// Writes the checksum of the first `len` bytes, the header's left out, and its complement.
    fn seal(program: &mut [u8], base: usize, len: usize) {
        program[base + 0x2C..base + 0x30].fill(0);
        let checksum = sum(&program[..len]).wrapping_sub(sum(&program[base..base + LEN]));
        program[base + 0x2C..base + 0x2E].copy_from_slice(&(!checksum).to_le_bytes());
        program[base + 0x2E..base + 0x30].copy_from_slice(&checksum.to_le_bytes());
    }

    const TITLE: &[u8; 16] = b"BS ZELDA MAP2   ";

    #[test]
    fn a_lorom_program_reads_its_fields() {
        let header: SatellaviewHeader =
            read_back(&program(0x10_0000, SatellaviewLocation::LoRom, TITLE, 0x20, 0x00, 0xFF));
        assert_eq!(
            (header.location, header.title_text().as_deref()),
            (SatellaviewLocation::LoRom, Some("BS ZELDA MAP2"))
        );
        assert_eq!((header.maker, header.interpreter(), header.size()), (*b"01", false, 0x10_0000));
    }

    #[test]
    fn a_hirom_program_has_its_header_at_ffb0() {
        let header: SatellaviewHeader =
            read_back(&program(0x8_0000, SatellaviewLocation::HiRom, TITLE, 0x31, 0x20, 0x0F));
        assert_eq!((header.location, header.offset()), (SatellaviewLocation::HiRom, 0xFFB0));
    }

    #[test]
    fn the_checksum_may_cover_only_the_blocks_the_program_fills() {
        // A program of one block in a dump of the whole pack, the rest of it blank.
        let mut pack = program(0x2_0000, SatellaviewLocation::LoRom, TITLE, 0x20, 0x00, 0x01);
        pack.resize(0x10_0000, 0xFF);
        let header: SatellaviewHeader = read_back(&pack);
        assert_eq!(header.size(), 0x2_0000);
    }

    #[test]
    fn a_super_nes_header_is_not_a_programs() {
        let mut bytes = program(0x10_0000, SatellaviewLocation::LoRom, TITLE, 0x20, 0x00, 0xFF);
        // A cartridge's checksum counts its header's bytes, so a program's no longer adds up.
        let checksum = sum(&bytes);
        bytes[0x7FDC..0x7FDE].copy_from_slice(&(!checksum).to_le_bytes());
        bytes[0x7FDE..0x7FE0].copy_from_slice(&checksum.to_le_bytes());
        assert_eq!(SatellaviewHeader::read(&bytes), None);
        let mut bytes = program(0x10_0000, SatellaviewLocation::LoRom, TITLE, 0x21, 0x00, 0xFF);
        assert_eq!(SatellaviewHeader::read(&bytes), None, "a HiROM map mode at LoROM's place");
        bytes[0x7FD8] = 0x20;
        bytes[0x7FDC] ^= 1;
        assert_eq!(SatellaviewHeader::read(&bytes), None, "the complement does not add up");
        assert_eq!(SatellaviewHeader::read(&bytes[..0x7FDF]), None, "too short");
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<SatellaviewHeader>(200, |noise: &mut Noise| {
            let len = [0x1_0000, 0x2_0000][usize::from(noise.byte() & 1)];
            let mut file = noise.bytes(len);
            let location =
                if noise.byte() & 1 == 0 { SatellaviewLocation::LoRom } else { SatellaviewLocation::HiRom };
            let base = usize::try_from(location.base()).unwrap();
            file[base + 0x28] =
                (file[base + 0x28] & 0x10) | 0x20 | u8::from(location == SatellaviewLocation::HiRom);
            file[base + 0x20..base + 0x24].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
            seal(&mut file, base, len);
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{TITLE, program};
        use crate::headers::satellaview::{SatellaviewHeader, SatellaviewLocation};
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(program: &[u8]) -> Medium {
            let header: SatellaviewHeader = read_back(program);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn a_program_of_one_mebibyte_gives_the_pages_example() {
            // A title of spaces, and a maker $FFDB calls garbage.
            let mut bytes = program(0x10_0000, SatellaviewLocation::LoRom, &[b' '; 16], 0x20, 0x00, 0xFF);
            bytes[0x7FDB] = 0x01;
            let len = bytes.len();
            super::seal(&mut bytes, 0x7FB0, len);
            let expected = Medium::new(slug("satellaview"))
                .kind_key(10, "65c816")
                .kind_key(11, "lorom")
                .kind_key(12, "flash")
                .kind_key(13, false)
                .kind_key(14, false)
                .kind_key(15, 1_048_576u64);
            assert_eq!(medium(&bytes), expected);
        }

        #[test]
        fn the_execution_byte_gives_the_flags_and_where_it_runs() {
            let mut bytes = program(0x8_0000, SatellaviewLocation::HiRom, TITLE, 0x31, 0xB0, 0x0F);
            bytes[0xFFB2..0xFFB6].copy_from_slice(&0x100u32.to_le_bytes());
            let len = bytes.len();
            super::seal(&mut bytes, 0xFFB0, len);
            let expected = Medium::new(slug("satellaview"))
                .kind_key(8, "BS ZELDA MAP2")
                .kind_key(9, "01")
                .kind_key(10, "interpreter")
                .kind_key(11, "hirom")
                .kind_key(12, "psram")
                .kind_key(13, true)
                .kind_key(14, true)
                .kind_key(15, 524_288u64);
            assert_eq!(medium(&bytes), expected);
        }

        #[test]
        fn a_title_mixing_ascii_katakana_and_shift_jis_is_decoded_whole() {
            // "BS", a halfwidth "ｱ", and "テスト", built here, padded with spaces.
            let title = b"BS \xB1\x83\x65\x83\x58\x83\x67      ";
            let bytes = program(0x2_0000, SatellaviewLocation::LoRom, title, 0x20, 0x00, 0x01);
            assert_eq!(read_back::<SatellaviewHeader>(&bytes).title_text(), None, "one byte a character");
            assert_eq!(medium(&bytes).kind_keys.get(&8), Some(&"BS ｱテスト".into()));
        }

        #[test]
        fn what_the_header_cannot_say_is_left_out() {
            // A two-byte character cut off at the title's end, an execution area the BS-X refuses,
            // and no block marked.
            let mut title = *TITLE;
            title[15] = 0x83;
            let odd = medium(&program(0x2_0000, SatellaviewLocation::LoRom, &title, 0x30, 0x40, 0));
            for key in [8, 12, 15] {
                assert_eq!(odd.kind_keys.get(&key), None, "key {key}");
            }
            assert_eq!((odd.save, odd.clock), (None, None));
        }
    }
}
