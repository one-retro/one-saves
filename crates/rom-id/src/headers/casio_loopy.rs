//! Casio Loopy: the cartridge header at the start of the ROM, and the
//! [`casio-loopy`](https://docs.1retro.com/specifications/media/casio-loopy/) medium it describes.
//!
//! A Loopy cartridge's ROM sits at $0E000000 and starts with seven big-endian words: the first and
//! last addresses the checksum covers, the checksum, a reserved word, the first and last
//! addresses of the SRAM a battery keeps, and another reserved word. The copyright and version
//! text some cartridges put after it has no fixed layout, so it is not part of the header.
//!
//! The [homebrew template](https://github.com/kasamikona/loopy-homebrew-template) lays the header
//! out and computes its checksum, and [LoopyMSE](https://github.com/PSI-Rockin/LoopyMSE) sizes
//! the SRAM from it.

use super::HeaderReader;

/// The address the ROM's first byte sits at.
const ROM_BASE: u32 = 0x0E00_0000;
/// The end of the cartridge's ROM space.
const ROM_END: u32 = 0x1000_0000;
/// The header's length.
const LEN: usize = 0x1C;

/// A Loopy cartridge header, $0E000000 to $0E00001B.
///
/// ```
/// use rom_id::headers::{HeaderReader, casio_loopy::LoopyHeader};
///
/// let mut rom = vec![0u8; 0x1000];
/// for (n, word) in [0x0E00_0000u32, 0x0E00_0FFE, 0, 0xFFFF_FFFF, 0x0200_0000, 0x0200_1FFF, 0xFFFF_FFFE].iter().enumerate() {
///     rom[4 * n..4 * n + 4].copy_from_slice(&word.to_be_bytes());
/// }
/// let header = LoopyHeader::read(&rom).unwrap();
/// assert_eq!(header.sram_size(), Some(0x2000));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoopyHeader {
    /// $00: the first address the checksum covers.
    pub rom_first: u32,
    /// $04: the address of the last 16-bit word the checksum covers.
    pub rom_last: u32,
    /// $08: the checksum: the sum of the big-endian 16-bit words from `rom_first` to `rom_last`.
    pub checksum: u32,
    /// $0C: reserved, $FFFFFFFF in the template.
    pub reserved_0c: u32,
    /// $10: the SRAM's first address, $02000000 as a rule.
    pub sram_first: u32,
    /// $14: the SRAM's last address.
    pub sram_last: u32,
    /// $18: reserved, $FFFFFFFE in the template.
    pub reserved_18: u32,
}

impl HeaderReader for LoopyHeader {
    /// Reads the header at the start of a cartridge dump. The range the checksum covers has to be
    /// in the cartridge's ROM space and in the dump.
    fn read(file: &[u8]) -> Option<Self> {
        let b = file.get(..LEN)?;
        let word = |n: usize| u32::from_be_bytes([b[4 * n], b[4 * n + 1], b[4 * n + 2], b[4 * n + 3]]);
        let header = LoopyHeader {
            rom_first: word(0),
            rom_last: word(1),
            checksum: word(2),
            reserved_0c: word(3),
            sram_first: word(4),
            sram_last: word(5),
            reserved_18: word(6),
        };
        let in_rom = (ROM_BASE..ROM_END).contains(&header.rom_first) && header.rom_first <= header.rom_last;
        let in_dump =
            header.rom_last.checked_sub(ROM_BASE).is_some_and(|last| (last as usize) + 2 <= file.len());
        (in_rom && in_dump).then_some(header)
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        [
            self.rom_first,
            self.rom_last,
            self.checksum,
            self.reserved_0c,
            self.sram_first,
            self.sram_last,
            self.reserved_18,
        ]
        .iter()
        .flat_map(|word| word.to_be_bytes())
        .collect()
    }
}

impl LoopyHeader {
    /// The SRAM's size: the last address less the first, plus 1. `None` where the last comes
    /// before the first.
    #[must_use]
    pub fn sram_size(&self) -> Option<u64> {
        self.sram_last.checked_sub(self.sram_first).map(|span| u64::from(span) + 1)
    }

    /// The checksum the template computes over `file`, a dump starting at $0E000000, to compare
    /// with [`checksum`](LoopyHeader::checksum). `None` where the range is not in the dump.
    #[must_use]
    pub fn computed_checksum(&self, file: &[u8]) -> Option<u32> {
        let first = self.rom_first.checked_sub(ROM_BASE)? as usize;
        let last = self.rom_last.checked_sub(ROM_BASE)? as usize;
        let words = file.get(first..last.checked_add(2)?)?;
        Some(words.chunks(2).fold(0u32, |sum, word| {
            let word = u16::from_be_bytes([word[0], *word.get(1).unwrap_or(&0)]);
            sum.wrapping_add(u32::from(word))
        }))
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::{Medium, Memory, MemoryType};

    use super::LoopyHeader;
    use crate::headers::values::slug;

    /// The `casio-loopy` medium a header describes. The kind has no keys of its own: the header's
    /// one fact is the SRAM, written as `save` where its last address is not before its first,
    /// and left out where it is.
    impl From<&LoopyHeader> for Medium {
        fn from(header: &LoopyHeader) -> Medium {
            let medium = Medium::new(slug("casio-loopy"));
            match header.sram_size() {
                Some(size) => medium.memory(Memory::new(MemoryType::Sram, size)),
                None => medium,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A dump of `len` bytes whose checksum covers all of it after the header's 128 bytes, with
    /// SRAM from `sram_first` to `sram_last`, and the checksum the template would write.
    pub(crate) fn rom(len: u32, sram_first: u32, sram_last: u32) -> Vec<u8> {
        let mut rom: Vec<u8> = (0..len).map(|n| (n % 253) as u8).collect();
        let words = [ROM_BASE + 0x80, ROM_BASE + len - 2, 0, 0xFFFF_FFFF, sram_first, sram_last, 0xFFFF_FFFE];
        for (n, word) in words.iter().enumerate() {
            rom[4 * n..4 * n + 4].copy_from_slice(&word.to_be_bytes());
        }
        let sum = LoopyHeader::read(&rom).unwrap().computed_checksum(&rom).unwrap();
        rom[8..12].copy_from_slice(&sum.to_be_bytes());
        rom
    }

    #[test]
    fn a_header_reads_its_words() {
        let file = rom(0x8000, 0x0200_0000, 0x0200_1FFF);
        let header: LoopyHeader = read_back(&file);
        assert_eq!((header.rom_first, header.rom_last), (0x0E00_0080, 0x0E00_7FFE));
        assert_eq!((header.reserved_0c, header.reserved_18), (0xFFFF_FFFF, 0xFFFF_FFFE));
        assert_eq!(header.sram_size(), Some(8192));
        assert_eq!(header.computed_checksum(&file), Some(header.checksum));
    }

    #[test]
    fn what_is_not_a_header_is_not_read() {
        let file = rom(0x8000, 0x0200_0000, 0x0200_1FFF);
        assert_eq!(LoopyHeader::read(&file[..0x1B]), None, "too short");
        assert_eq!(LoopyHeader::read(&file[..0x4000]), None, "a range past the dump");
        let mut swapped = file.clone();
        for pair in swapped.chunks_mut(2) {
            pair.swap(0, 1);
        }
        assert_eq!(LoopyHeader::read(&swapped), None, "a dump with its bytes swapped");
        assert_eq!(LoopyHeader::read(&[0u8; 0x100]), None);
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<LoopyHeader>(500, |noise: &mut Noise| {
            let mut file = noise.bytes(0x400);
            let last = ROM_BASE + 0x20 + u32::from(noise.byte()) * 3;
            file[..4].copy_from_slice(&ROM_BASE.to_be_bytes());
            file[4..8].copy_from_slice(&last.to_be_bytes());
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::{Medium, Memory, MemoryType};

        use super::rom;
        use crate::headers::casio_loopy::LoopyHeader;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(file: &[u8]) -> Medium {
            let header: LoopyHeader = read_back(file);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn an_8_kib_sram_gives_the_pages_example() {
            let expected = Medium::new(slug("casio-loopy")).memory(Memory::new(MemoryType::Sram, 8192));
            assert_eq!(medium(&rom(0x8000, 0x0200_0000, 0x0200_1FFF)), expected);
            let pasokon = medium(&rom(0x8000, 0x0200_0000, 0x0200_7FFF));
            assert_eq!(pasokon.save, Some(vec![Memory::new(MemoryType::Sram, 32_768)]));
        }

        #[test]
        fn a_range_that_runs_backwards_gives_no_save() {
            assert_eq!(medium(&rom(0x8000, 0x0200_1FFF, 0x0200_0000)), Medium::new(slug("casio-loopy")));
        }
    }
}
