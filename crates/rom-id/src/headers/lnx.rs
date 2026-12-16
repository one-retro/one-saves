//! Atari Lynx: the LNX header a dump puts in front of the ROM, and the
//! [`atari-lynx`](https://docs.1retro.com/specifications/media/atari-lynx/) medium it describes.
//!
//! A Lynx cartridge has no header of its own: the boot ROM decrypts a loader from its first block,
//! and the title lives in the game's own data. A dump records the board in 64 bytes in front of
//! the ROM: the page size of each of the two banks, the screen's rotation, the AUDIN pin's use and
//! the EEPROM. Fields of two bytes are little-endian.
//!
//! [Handy's `cart.h`](https://github.com/libretro/libretro-handy/blob/master/lynx/cart.h) defines
//! the header.

use super::HeaderReader;
use super::values::{ascii, unpadded};
use crate::source::Source;
use crate::{Save, SaveKind};

/// The four bytes every LNX header opens with.
const MAGIC: &[u8; 4] = b"LYNX";
/// The header's length.
const LEN: usize = 64;

/// An LNX header, all 64 bytes of it.
///
/// Bytes 0 to 3 are always `LYNX`, so they are not kept: [`read`](HeaderReader::read) takes nothing
/// else and [`to_bytes`](HeaderReader::to_bytes) writes them back.
///
/// ```
/// use rom_id::headers::{HeaderReader, lnx::Lnx};
///
/// // A 256 KiB cartridge: 256 pages of 1 KiB on the first strobe.
/// let mut file = vec![0u8; 64 + 0x4_0000];
/// file[..10].copy_from_slice(b"LYNX\x00\x04\x00\x00\x01\x00");
/// let lnx = Lnx::read(&file).unwrap();
/// assert_eq!((lnx.bank0_size(), lnx.bank1_size()), (Some(0x4_0000), None));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lnx {
    /// Bytes 4 and 5: the page size of the bank on the first strobe, in bytes: 256, 512, 1024 or
    /// 2048, and 0 for no bank.
    pub bank0_page_size: u16,
    /// Bytes 6 and 7: the page size of the bank on the second strobe, as bytes 4 and 5.
    pub bank1_page_size: u16,
    /// Bytes 8 and 9: the header's version, 1 as a rule.
    pub version: u16,
    /// Bytes 10 to 41: the cartridge's name, which whoever made the header typed, NUL-padded.
    pub name: [u8; 32],
    /// Bytes 42 to 57: the manufacturer's name, as the name.
    pub manufacturer: [u8; 16],
    /// Byte 58: the screen's rotation: 0 none, 1 left, 2 right.
    pub rotation: u8,
    /// Byte 59: AUDIN selects banks (bit 0). Spare, and 0, in the first LNX files.
    pub aud_bits: u8,
    /// Byte 60: the EEPROM (bits 0 to 2), the save kept in a file on a flash cartridge (bit 6), and
    /// organised as bytes rather than 16-bit words (bit 7). Spare, and 0, in the first LNX files.
    pub eeprom: u8,
    /// Bytes 61 to 63: spare.
    pub spare: [u8; 3],
}

/// The EEPROMs, by the low three bits of byte 60, from 1: their part and size.
const EEPROMS: [(&str, u32); 5] =
    [("93C46", 128), ("93C56", 256), ("93C66", 512), ("93C76", 1024), ("93C86", 2048)];

impl Lnx {
    /// The header's length, which the ROM follows.
    pub(crate) const LEN: usize = LEN;

    /// The header at the start of `file`, as [`read`](HeaderReader::read) gives it: what the
    /// crate's identification reads too.
    pub(crate) fn read_from<S: Source + ?Sized>(file: &S) -> Option<Self> {
        let b = file.bytes(0, LEN)?;
        if b[..4] != MAGIC[..] {
            return None;
        }
        Some(Lnx {
            bank0_page_size: u16::from_le_bytes([b[4], b[5]]),
            bank1_page_size: u16::from_le_bytes([b[6], b[7]]),
            version: u16::from_le_bytes([b[8], b[9]]),
            name: b[10..42].try_into().ok()?,
            manufacturer: b[42..58].try_into().ok()?,
            rotation: b[58],
            aud_bits: b[59],
            eeprom: b[60],
            spare: [b[61], b[62], b[63]],
        })
    }

    /// The cartridge's name, bytes 10 to 41, without the $00 and spaces that pad it. `None` where
    /// that leaves nothing or a byte that is not printable ASCII.
    #[must_use]
    pub fn name_text(&self) -> Option<String> {
        ascii(unpadded(&self.name, b"\0 "))
    }

    /// The EEPROM byte 60 names, as the atari-lynx page gives it: its part and size by the low
    /// three bits, and its width, 8 bits where bit 7 is set and 16 where it is not, which decides
    /// the saved image's byte order. `None` for a 0 there, which the first LNX files left spare and
    /// so says nothing, and for a value past the list.
    #[must_use]
    pub fn save(&self) -> Option<Vec<Save>> {
        let &(part, size) = usize::from(self.eeprom & 0x07).checked_sub(1).and_then(|n| EEPROMS.get(n))?;
        let width = if self.eeprom & 0x80 != 0 { 8 } else { 16 };
        Some(vec![Save::new(SaveKind::Eeprom, size).part(part).width(width)])
    }
}

impl HeaderReader for Lnx {
    /// Reads the header at the start of a `.lnx` file, which `LYNX` marks. Handy also requires
    /// version 1; this keeps any version, as it keeps any other byte.
    fn read(file: &[u8]) -> Option<Self> {
        Lnx::read_from(file)
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&self.bank0_page_size.to_le_bytes());
        bytes.extend_from_slice(&self.bank1_page_size.to_le_bytes());
        bytes.extend_from_slice(&self.version.to_le_bytes());
        bytes.extend_from_slice(&self.name);
        bytes.extend_from_slice(&self.manufacturer);
        bytes.extend_from_slice(&[self.rotation, self.aud_bits, self.eeprom]);
        bytes.extend_from_slice(&self.spare);
        bytes
    }
}

impl Lnx {
    /// The first bank's size in bytes: 256 pages of its page size. `None` for no bank, and for a
    /// page size Handy does not take.
    #[must_use]
    pub fn bank0_size(&self) -> Option<u64> {
        bank_size(self.bank0_page_size)
    }

    /// The second bank's size in bytes, as [`bank0_size`](Lnx::bank0_size).
    #[must_use]
    pub fn bank1_size(&self) -> Option<u64> {
        bank_size(self.bank1_page_size)
    }
}

/// A bank of 256 pages of `page` bytes, where `page` is one Handy takes.
fn bank_size(page: u16) -> Option<u64> {
    matches!(page, 256 | 512 | 1024 | 2048).then(|| 256 * u64::from(page))
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::Lnx;
    use crate::headers::values::{memories, slug};

    /// The `atari-lynx` medium an LNX header describes, keys 8 to 11 as the page defines them.
    ///
    /// Bytes 59 and 60 were spare in the first LNX files, so a 0 there says nothing. `save` is
    /// [`Lnx::save`]'s. `audin` is written true where bit 0 of byte 59 is set, and false
    /// only where byte 60 is not 0, which shows a header that knows both bytes.
    impl From<&Lnx> for Medium {
        fn from(lnx: &Lnx) -> Medium {
            let mut medium = Medium::new(slug("atari-lynx"));
            if let Some(&rotation) = ["none", "left", "right"].get(usize::from(lnx.rotation)) {
                medium = medium.kind_key(8, rotation);
            }
            if let Some(size) = lnx.bank0_size() {
                medium = medium.kind_key(9, size);
            }
            if let Some(size) = lnx.bank1_size() {
                medium = medium.kind_key(10, size);
            }
            if lnx.aud_bits & 0x01 != 0 {
                medium = medium.kind_key(11, true);
            } else if lnx.eeprom != 0 {
                medium = medium.kind_key(11, false);
            }
            medium.save(memories(lnx.save()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// An `.lnx` file: these page sizes, rotation, AUDIN byte and EEPROM byte, and the ROM behind.
    pub(crate) fn file(bank0: u16, bank1: u16, rotation: u8, aud: u8, eeprom: u8) -> Vec<u8> {
        let mut file = vec![0u8; LEN + 256 * usize::from(bank0 + bank1)];
        file[..4].copy_from_slice(MAGIC);
        file[4..6].copy_from_slice(&bank0.to_le_bytes());
        file[6..8].copy_from_slice(&bank1.to_le_bytes());
        file[8..10].copy_from_slice(&1u16.to_le_bytes());
        file[10..19].copy_from_slice(b"Chip's Ch");
        file[42..46].copy_from_slice(b"Epyx");
        file[58..61].copy_from_slice(&[rotation, aud, eeprom]);
        file
    }

    #[test]
    fn an_lnx_header_reads_its_fields() {
        let header: Lnx = read_back(&file(1024, 0, 0, 0, 0));
        assert_eq!((header.version, header.bank0_size(), header.bank1_size()), (1, Some(0x4_0000), None));
        assert_eq!((&header.name[..9], &header.manufacturer[..4]), (&b"Chip's Ch"[..], &b"Epyx"[..]));
        let header: Lnx = read_back(&file(2048, 2048, 2, 1, 0x83));
        assert_eq!((header.bank1_size(), header.rotation, header.eeprom), (Some(0x8_0000), 2, 0x83));
        assert_eq!(bank_size(300), None);
    }

    #[test]
    fn what_is_not_an_lnx_header_is_not_read() {
        assert_eq!(Lnx::read(&file(1024, 0, 0, 0, 0)[..63]), None, "too short");
        assert_eq!(Lnx::read(&vec![0u8; 0x1000]), None);
        // A homebrew's BS93 file, which Handy loads apart.
        let mut bs93 = vec![0u8; 0x1000];
        bs93[..4].copy_from_slice(b"BS93");
        assert_eq!(Lnx::read(&bs93), None);
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<Lnx>(500, |noise: &mut Noise| {
            let rom = usize::from(noise.byte());
            let mut file = noise.bytes(LEN + rom);
            file[..4].copy_from_slice(MAGIC);
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::{Medium, Memory, MemoryType};

        use super::file;
        use crate::headers::lnx::Lnx;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(file: &[u8]) -> Medium {
            let header: Lnx = read_back(file);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn a_256_kib_cartridge_with_a_93c46_gives_the_pages_example() {
            let expected = Medium::new(slug("atari-lynx"))
                .memory(Memory::new(MemoryType::Eeprom, 128).part("93C46").width(16))
                .kind_key(8, "none")
                .kind_key(9, 262_144u64)
                .kind_key(11, false);
            assert_eq!(medium(&file(1024, 0, 0, 0, 0x01)), expected);
        }

        #[test]
        fn a_first_lnx_file_says_nothing_of_its_save_or_audin() {
            let expected = Medium::new(slug("atari-lynx")).kind_key(8, "left").kind_key(9, 131_072u64);
            assert_eq!(medium(&file(512, 0, 1, 0, 0)), expected);
        }

        #[test]
        fn a_byte_wide_eeprom_and_both_banks() {
            let both = medium(&file(2048, 256, 2, 1, 0xC5));
            let eeprom = Memory::new(MemoryType::Eeprom, 2048).part("93C86").width(8);
            assert_eq!(
                both.save,
                Some(vec![eeprom]),
                "bit 6, a flash cartridge's file, is not the release's"
            );
            assert_eq!(both.kind_keys.get(&10), Some(&65_536u64.into()));
            assert_eq!(both.kind_keys.get(&11), Some(&true.into()));
            // A rotation and an EEPROM past the lists.
            let odd = medium(&file(1024, 0, 3, 0, 0x06));
            assert_eq!((odd.kind_keys.get(&8), odd.save), (None, None));
        }
    }
}
