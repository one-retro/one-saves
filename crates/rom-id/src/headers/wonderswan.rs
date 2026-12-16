//! WonderSwan, WonderSwan Color and Pocket Challenge V2: the footer in the last 16 bytes of the
//! ROM, and the [`wonderswan`](https://docs.1retro.com/specifications/media/wonderswan/) medium it
//! describes.
//!
//! The console starts a cartridge at the top of its address space, where the ROM's last 16 bytes
//! are, so the header is a footer that opens with the far jump the CPU runs first. The three
//! consoles' cartridges carry the same one, so one type serves them all. A dump smaller than a
//! power of two is padded at its start, which keeps the footer at the end.
//!
//! [The WSdev wiki](https://ws.nesdev.org/wiki/ROM_header) is the reference for every field.

use super::HeaderReader;
use crate::source::Source;
use crate::{Save, SaveKind};

/// The footer's length.
const LEN: usize = 16;
/// The far jump, `jmp ptr16:16`, every footer opens with.
const JMPF: u8 = 0xEA;

/// A WonderSwan footer, the last 16 bytes of the ROM.
///
/// The `jmp` opcode at its start is always there, so it is not kept:
/// [`read`](HeaderReader::read) takes nothing else, and [`to_bytes`](HeaderReader::to_bytes) writes
/// it back.
///
/// ```
/// use rom_id::headers::{HeaderReader, wonderswan::WonderSwanFooter};
///
/// let mut rom = vec![0xFFu8; 0x40_0000];
/// let footer = rom.len() - 16;
/// rom[footer..].copy_from_slice(&[0xEA, 0, 0, 0, 0x40, 0, 0x01, 0x01, 0x01, 0, 0x06, 0x02, 0x04, 0x01, 0, 0]);
/// let header = WonderSwanFooter::read(&rom).unwrap();
/// assert_eq!((header.publisher, header.game_id_number(), header.supports_color()), (1, Some(1), true));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WonderSwanFooter {
    /// The file's length in bytes, which is the ROM's, and puts the footer 16 bytes before its
    /// end. Not a field of the footer.
    pub rom_len: u64,
    /// $1: the far jump's offset, little-endian.
    pub jump_offset: u16,
    /// $3: the far jump's segment, little-endian.
    pub jump_segment: u16,
    /// $5: maintenance. Bits 0 to 3 are $0, or the console refuses the cartridge, and bit 7 skips a
    /// Color's custom splash.
    pub maintenance: u8,
    /// $6: the publisher's ID, by the WSdev wiki's table: 1 for Bandai.
    pub publisher: u8,
    /// $7: whether the game supports the WonderSwan Color (bit 0).
    pub color: u8,
    /// $8: the game's ID, in BCD.
    pub game_id: u8,
    /// $9: the game's version (bits 0 to 6) and whether the console's own EEPROM may be written
    /// past its user area (bit 7).
    pub version: u8,
    /// $A: the ROM's size, by a code.
    pub rom_size: u8,
    /// $B: the save memory's type and size, by a code.
    pub save: u8,
    /// $C: the orientation the game starts in (bit 0), the ROM's bus width (bit 2) and wait state
    /// (bit 3).
    pub flags: u8,
    /// $D: the mapper, $00 for a Bandai 2001 or a KARNAK and $01 for a Bandai 2003. Bits 4 to 7 are
    /// $0, or the console refuses the cartridge.
    pub mapper: u8,
    /// $E: the sum of every byte of the ROM but these two, little-endian.
    pub checksum: u16,
}

impl HeaderReader for WonderSwanFooter {
    /// Reads the footer in the last 16 bytes of a ROM dump, where it opens with a far jump and the
    /// bits the console refuses a cartridge for, in $5 and $D, are clear.
    fn read(file: &[u8]) -> Option<Self> {
        WonderSwanFooter::read_from(file)
    }

    fn offset(&self) -> u64 {
        self.rom_len - LEN as u64
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.push(JMPF);
        bytes.extend_from_slice(&self.jump_offset.to_le_bytes());
        bytes.extend_from_slice(&self.jump_segment.to_le_bytes());
        bytes.extend_from_slice(&[
            self.maintenance,
            self.publisher,
            self.color,
            self.game_id,
            self.version,
            self.rom_size,
            self.save,
            self.flags,
            self.mapper,
        ]);
        bytes.extend_from_slice(&self.checksum.to_le_bytes());
        bytes
    }
}

impl WonderSwanFooter {
    /// The footer's length.
    pub(crate) const LEN: usize = LEN;

    /// The footer in the last 16 bytes of `file`, as [`read`](HeaderReader::read) gives it: what
    /// the crate's identification reads too.
    pub(crate) fn read_from<S: Source + ?Sized>(file: &S) -> Option<Self> {
        let b = file.bytes(file.size().checked_sub(LEN as u64)?, LEN)?;
        if b[0] != JMPF || b[5] & 0x0F != 0 || b[13] & 0xF0 != 0 {
            return None;
        }
        Some(WonderSwanFooter {
            rom_len: file.size(),
            jump_offset: u16::from_le_bytes([b[1], b[2]]),
            jump_segment: u16::from_le_bytes([b[3], b[4]]),
            maintenance: b[5],
            publisher: b[6],
            color: b[7],
            game_id: b[8],
            version: b[9],
            rom_size: b[10],
            save: b[11],
            flags: b[12],
            mapper: b[13],
            checksum: u16::from_le_bytes([b[14], b[15]]),
        })
    }

    /// The game's version, bits 0 to 6 of $9, without the bit that says whether the console's own
    /// EEPROM may be written.
    #[must_use]
    pub fn version_number(&self) -> u8 {
        self.version & 0x7F
    }

    /// The memory the cartridge keeps its saves in, by $B's code and the wonderswan page's table.
    /// Empty for $00, and `None` for a code the table does not list. $01 is often documented as 8
    /// KiB, but every cartridge known with it has 32 KiB.
    ///
    /// The footer names no clock: a Bandai 2003 at $D is the S-3511A's interface, not proof of one,
    /// and the page says not to infer one from it.
    #[must_use]
    pub fn save(&self) -> Option<Vec<Save>> {
        let (kind, size) = match self.save {
            0x00 => return Some(vec![]),
            0x01 | 0x02 => (SaveKind::Sram, 32 * 1024),
            0x03 => (SaveKind::Sram, 128 * 1024),
            0x04 => (SaveKind::Sram, 256 * 1024),
            0x05 => (SaveKind::Sram, 512 * 1024),
            0x10 => (SaveKind::Eeprom, 128),
            0x20 => (SaveKind::Eeprom, 2048),
            0x50 => (SaveKind::Eeprom, 1024),
            _ => return None,
        };
        Some(vec![Save::new(kind, size)])
    }

    /// The game's ID, read from BCD: $12 is 12. `None` where a nibble is not a decimal digit.
    #[must_use]
    pub fn game_id_number(&self) -> Option<u8> {
        let (high, low) = (self.game_id >> 4, self.game_id & 0x0F);
        (high <= 9 && low <= 9).then_some(high * 10 + low)
    }

    /// Whether bit 0 of $7 says the game supports the WonderSwan Color.
    #[must_use]
    pub fn supports_color(&self) -> bool {
        self.color & 0x01 != 0
    }

    /// Whether bit 0 of $C says the game starts with the console held vertically.
    #[must_use]
    pub fn vertical(&self) -> bool {
        self.flags & 0x01 != 0
    }

    /// The ROM's size in bytes by $A's code, from 128 KiB to 64 MiB. The WSdev wiki infers some of
    /// the codes rather than seeing them on a cartridge, and the file's length is the ROM's real
    /// size: see [`rom_len`](WonderSwanFooter::rom_len).
    #[must_use]
    pub fn rom_size_bytes(&self) -> Option<u64> {
        const MIB: u64 = 1024 * 1024;
        Some(match self.rom_size {
            0x00 => MIB / 8,
            0x01 => MIB / 4,
            0x02 => MIB / 2,
            0x03 => MIB,
            0x04 => 2 * MIB,
            0x05 => 3 * MIB,
            0x06 => 4 * MIB,
            0x07 => 6 * MIB,
            0x08 => 8 * MIB,
            0x09 => 16 * MIB,
            0x0A => 32 * MIB,
            0x0B => 64 * MIB,
            _ => return None,
        })
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::WonderSwanFooter;
    use crate::headers::values::{memories, slug};

    /// The `wonderswan` medium a footer describes, keys 8 to 13 as the page defines them.
    ///
    /// `rom` is the ROM's own length, which the reader took from the file. `mapper` is
    /// `bandai-2003` for $D's $01. $D's $00 is a Bandai 2001 or a KARNAK, which only some Pocket
    /// Challenge V2 cartridges have, and the page says not to write `bandai-2001` for one of those
    /// from $D alone. No footer says it is a Pocket Challenge V2's, so `bandai-2001` is written
    /// only where $7 says the game supports the WonderSwan Color, which no Pocket Challenge V2
    /// game is made for, and left out otherwise.
    ///
    /// `save` is [`WonderSwanFooter::save`]'s. `clock` is left out: a Bandai 2003 is the
    /// S-3511A's interface, not proof of one, and the page says not to write it from $D.
    impl From<&WonderSwanFooter> for Medium {
        fn from(footer: &WonderSwanFooter) -> Medium {
            let mut medium = Medium::new(slug("wonderswan")).kind_key(8, footer.publisher);
            if let Some(game_id) = footer.game_id_number() {
                medium = medium.kind_key(9, game_id);
            }
            medium = medium
                .kind_key(10, footer.supports_color())
                .kind_key(11, if footer.vertical() { "vertical" } else { "horizontal" });
            if footer.rom_len > 0 {
                medium = medium.kind_key(12, footer.rom_len);
            }
            let mapper = match footer.mapper {
                0x00 if footer.supports_color() => Some("bandai-2001"),
                0x01 => Some("bandai-2003"),
                _ => None,
            };
            if let Some(mapper) = mapper {
                medium = medium.kind_key(13, mapper);
            }
            medium.save(memories(footer.save()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A ROM of `len` bytes, $FF but its footer: this publisher, color byte, game ID, save code,
    /// flags and mapper, a jump to $4000:0000, and a ROM size code of 4 MiB.
    fn rom(len: usize, publisher: u8, color: u8, game_id: u8, save: u8, flags: u8, mapper: u8) -> Vec<u8> {
        let mut rom = vec![0xFF; len];
        let at = len - 16;
        rom[at..at + 6].copy_from_slice(&[JMPF, 0x00, 0x00, 0x00, 0x40, 0x00]);
        rom[at + 6..at + 14].copy_from_slice(&[publisher, color, game_id, 0x00, 0x06, save, flags, mapper]);
        rom[at + 14..].copy_from_slice(&[0x34, 0x12]);
        rom
    }

    #[test]
    fn a_footer_reads_its_fields() {
        let footer: WonderSwanFooter = read_back(&rom(0x40_0000, 0x01, 0x01, 0x12, 0x02, 0x04, 0x01));
        assert_eq!((footer.rom_len, footer.offset()), (0x40_0000, 0x3F_FFF0));
        assert_eq!((footer.jump_offset, footer.jump_segment), (0x0000, 0x4000));
        assert_eq!((footer.publisher, footer.game_id_number(), footer.supports_color()), (1, Some(12), true));
        assert_eq!(
            (footer.vertical(), footer.rom_size_bytes(), footer.checksum),
            (false, Some(0x40_0000), 0x1234)
        );
        let footer: WonderSwanFooter = read_back(&rom(0x10_0000, 0x12, 0x00, 0x3A, 0x10, 0x01, 0x00));
        assert_eq!(
            (footer.supports_color(), footer.vertical(), footer.game_id_number()),
            (false, true, None)
        );
    }

    #[test]
    fn what_is_not_a_footer_is_not_read() {
        let mut bytes = rom(0x2_0000, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00);
        bytes[0x1_FFF0] = 0xE9;
        assert_eq!(WonderSwanFooter::read(&bytes), None, "no far jump");
        let mut bytes = rom(0x2_0000, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00);
        bytes[0x1_FFF5] = 0x01;
        assert_eq!(WonderSwanFooter::read(&bytes), None, "the console refuses $5's low bits");
        let mut bytes = rom(0x2_0000, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00);
        bytes[0x1_FFFD] = 0x10;
        assert_eq!(WonderSwanFooter::read(&bytes), None, "and $D's high bits");
        assert_eq!(WonderSwanFooter::read(&[JMPF; 15]), None, "too short");
    }

    #[test]
    fn any_footer_read_gives_its_bytes_back() {
        round_trips::<WonderSwanFooter>(1000, |noise: &mut Noise| {
            let len = 16 + usize::from(noise.byte());
            let mut file = noise.bytes(len);
            let at = len - 16;
            file[at] = JMPF;
            file[at + 5] &= 0xF0;
            file[at + 13] &= 0x0F;
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::{Medium, Memory, MemoryType};

        use super::rom;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;
        use crate::headers::wonderswan::WonderSwanFooter;

        fn medium(rom: &[u8]) -> Medium {
            let footer: WonderSwanFooter = read_back(rom);
            let medium = Medium::from(&footer);
            conforms(&medium);
            medium
        }

        #[test]
        fn the_pages_example_without_the_clock() {
            // The page's example has an S-3511A too, which only the board shows.
            let expected = Medium::new(slug("wonderswan"))
                .memory(Memory::new(MemoryType::Sram, 32_768))
                .kind_key(8, 1u64)
                .kind_key(9, 1u64)
                .kind_key(10, true)
                .kind_key(11, "horizontal")
                .kind_key(12, 4_194_304u64)
                .kind_key(13, "bandai-2003");
            assert_eq!(medium(&rom(0x40_0000, 0x01, 0x01, 0x01, 0x02, 0x04, 0x01)), expected);
        }

        #[test]
        fn a_mono_game_on_mapper_0_could_be_a_karnak() {
            let mono = medium(&rom(0x10_0000, 0x01, 0x00, 0x23, 0x10, 0x01, 0x00));
            assert_eq!(mono.kind_keys.get(&13), None);
            assert_eq!(mono.kind_keys.get(&11), Some(&"vertical".into()));
            assert_eq!(mono.save, Some(vec![Memory::new(MemoryType::Eeprom, 128)]));
            // A Color game is no Pocket Challenge V2's.
            let color = medium(&rom(0x10_0000, 0x01, 0x01, 0x23, 0x10, 0x01, 0x00));
            assert_eq!(color.kind_keys.get(&13), Some(&"bandai-2001".into()));
        }

        #[test]
        fn each_save_code_gives_the_pages_memory() {
            let save = |code: u8| medium(&rom(0x10_0000, 0x01, 0x01, 0x01, code, 0x00, 0x01)).save;
            assert_eq!(save(0x00), Some(vec![]));
            assert_eq!(save(0x01), Some(vec![Memory::new(MemoryType::Sram, 32_768)]), "not 8 KiB");
            assert_eq!(save(0x05), Some(vec![Memory::new(MemoryType::Sram, 524_288)]));
            assert_eq!(save(0x20), Some(vec![Memory::new(MemoryType::Eeprom, 2048)]));
            assert_eq!(save(0x50), Some(vec![Memory::new(MemoryType::Eeprom, 1024)]));
            assert_eq!(save(0x06), None);
        }

        #[test]
        fn a_game_id_that_is_not_bcd_and_an_unknown_mapper_are_left_out() {
            let odd = medium(&rom(0x10_0000, 0xFF, 0x01, 0xA0, 0x00, 0x00, 0x02));
            assert_eq!((odd.kind_keys.get(&8), odd.kind_keys.get(&9)), (Some(&255u64.into()), None));
            assert_eq!(odd.kind_keys.get(&13), None);
        }
    }
}
