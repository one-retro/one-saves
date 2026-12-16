//! Tiger game.com: the cartridge header the kernel checks, and the
//! [`game-com`](https://docs.1retro.com/specifications/media/game-com/) medium it describes.
//!
//! A cartridge's header is 32 bytes: where its program starts, flags, `TigerDMGC`, where its icon
//! is, the program's name and ID, a checksum of the ID, and padding. The console keeps every
//! game's save in its own memory under that ID. Fields of two bytes are big-endian.
//!
//! The header starts a dump of 2 MiB or less. A 2 MiB chip's first 256 KiB are hidden behind the
//! kernel, so a full 2 MiB image puts 256 KiB of padding first, and the header after it. MAME takes
//! a dump of the other 1.75 MiB, which starts with the header.
//!
//! [gcdocs](https://github.com/simontime/gcdocs/blob/main/cart.md) is the reference for the header.

use super::HeaderReader;

/// The text at $05 that marks a cartridge.
const MAGIC: &[u8; 9] = b"TigerDMGC";
/// The header's length.
const LEN: usize = 0x20;
/// Where the header sits in a full 2 MiB image.
const PADDED_AT: usize = 0x4_0000;
/// A full 2 MiB image.
const FULL: usize = 0x20_0000;

/// A game.com cartridge header, all 32 bytes of it.
///
/// Bytes $05 to $0D are always `TigerDMGC`, so they are not kept: [`read`](HeaderReader::read)
/// takes nothing else and [`to_bytes`](HeaderReader::to_bytes) writes them back.
///
/// ```
/// use rom_id::headers::{HeaderReader, game_com::GameComHeader};
///
/// let mut rom = vec![0u8; 0x4_0000];
/// rom[..0x20].copy_from_slice(b"\x00\x20\x40\x20\x03TigerDMGC\x00\x00\x00PUZZLE   \x12\x34\xE3\x00\x00\x00");
/// let header = GameComHeader::read(&rom).unwrap();
/// assert_eq!((header.program_id, header.data_only()), (0x1234, false));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameComHeader {
    /// Where the header sat in the file: 0, or $40000 in a full 2 MiB image. Not a field of the
    /// header.
    pub offset: u64,
    /// $00: a byte the kernel does not read.
    pub unknown: u8,
    /// $01: the 8 KiB bank the program starts in.
    pub entry_bank: u8,
    /// $02: the address the program starts at, in that bank as mapped at $4000.
    pub entry_address: u16,
    /// $04: the flags: allowed in slot 1 (bit 0) and in slot 2 (bit 1), data for the console's own
    /// programs (bit 2), and a compressed icon (bit 3).
    pub flags: u8,
    /// $0E: the bank the icon is in, or 0 for no icon.
    pub icon_bank: u8,
    /// $0F: where the icon is in that bank: its x and y in an image bank, or its address for a
    /// compressed icon.
    pub icon_location: [u8; 2],
    /// $11: the program's name, which the console lists where it has no icon.
    pub program: [u8; 9],
    /// $1A: the program's ID, which the console keeps its save under.
    pub program_id: u16,
    /// $1C: the security checksum: the ID's two bytes summed, exclusive-or $A5.
    pub checksum: u8,
    /// $1D: padding, zeros as a rule.
    pub padding: [u8; 3],
}

impl HeaderReader for GameComHeader {
    /// Reads the header at the start of a dump, or $40000 into a full 2 MiB image. It has to carry
    /// `TigerDMGC` at $05, and the checksum the kernel checks.
    fn read(file: &[u8]) -> Option<Self> {
        let at = [0, PADDED_AT]
            .into_iter()
            .filter(|&at| at == 0 || file.len() == FULL)
            .find(|&at| file.get(at + 5..at + 14) == Some(MAGIC))?;
        let b = file.get(at..at + LEN)?;
        let header = GameComHeader {
            offset: at as u64,
            unknown: b[0],
            entry_bank: b[1],
            entry_address: u16::from_be_bytes([b[2], b[3]]),
            flags: b[4],
            icon_bank: b[0x0E],
            icon_location: [b[0x0F], b[0x10]],
            program: b[0x11..0x1A].try_into().ok()?,
            program_id: u16::from_be_bytes([b[0x1A], b[0x1B]]),
            checksum: b[0x1C],
            padding: [b[0x1D], b[0x1E], b[0x1F]],
        };
        (header.checksum == header.expected_checksum()).then_some(header)
    }

    fn offset(&self) -> u64 {
        self.offset
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(&[self.unknown, self.entry_bank]);
        bytes.extend_from_slice(&self.entry_address.to_be_bytes());
        bytes.push(self.flags);
        bytes.extend_from_slice(MAGIC);
        bytes.push(self.icon_bank);
        bytes.extend_from_slice(&self.icon_location);
        bytes.extend_from_slice(&self.program);
        bytes.extend_from_slice(&self.program_id.to_be_bytes());
        bytes.push(self.checksum);
        bytes.extend_from_slice(&self.padding);
        bytes
    }
}

impl GameComHeader {
    /// Whether the cartridge holds data for the console's own programs rather than a program:
    /// bit 2 of $04.
    #[must_use]
    pub fn data_only(&self) -> bool {
        self.flags & 0x04 != 0
    }

    /// The checksum the kernel expects at $1C: the ID's two bytes summed, exclusive-or $A5.
    #[must_use]
    pub fn expected_checksum(&self) -> u8 {
        let [high, low] = self.program_id.to_be_bytes();
        high.wrapping_add(low) ^ 0xA5
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::GameComHeader;
    use crate::headers::values::{ascii, slug, unpadded};

    /// The `game-com` medium a header describes: `program`, `program_id`, and `data_only` either
    /// way. `program` is the name without the spaces and NULs at its end, and is left out where
    /// that is nothing or not printable ASCII. The console keeps every game's save in its own
    /// memory, so `save` is empty.
    impl From<&GameComHeader> for Medium {
        fn from(header: &GameComHeader) -> Medium {
            let mut medium = Medium::new(slug("game-com")).save(vec![]);
            if let Some(program) = ascii(unpadded(&header.program, b" \0")) {
                medium = medium.kind_key(8, program);
            }
            medium.kind_key(9, header.program_id).kind_key(10, header.data_only())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// The 32 bytes of a header naming `program`, with this ID and these flags.
    pub(crate) fn header(program: &[u8; 9], id: u16, flags: u8) -> Vec<u8> {
        let mut header = vec![0x00, 0x20, 0x40, 0x20, flags];
        header.extend_from_slice(MAGIC);
        header.extend_from_slice(&[0, 0, 0]);
        header.extend_from_slice(program);
        header.extend_from_slice(&id.to_be_bytes());
        let [high, low] = id.to_be_bytes();
        header.push(high.wrapping_add(low) ^ 0xA5);
        header.extend_from_slice(&[0, 0, 0]);
        header
    }

    /// A dump of `len` bytes with the header at `at`.
    pub(crate) fn rom(len: usize, at: usize, header: &[u8]) -> Vec<u8> {
        let mut rom = vec![0xFFu8; len];
        rom[at..at + LEN].copy_from_slice(header);
        rom
    }

    #[test]
    fn a_header_reads_its_fields() {
        let file = rom(0x4_0000, 0, &header(b"PUZZLE   ", 0x1234, 0x03));
        let read: GameComHeader = read_back(&file);
        assert_eq!((read.offset, read.entry_bank, read.entry_address, read.flags), (0, 0x20, 0x4020, 0x03));
        assert_eq!((&read.program, read.program_id, read.checksum), (b"PUZZLE   ", 0x1234, 0xE3));
        assert!(!read.data_only());
    }

    #[test]
    fn a_full_2_mib_image_has_the_header_after_its_padding() {
        let file = rom(FULL, PADDED_AT, &header(b"LIGHTSOUT", 0x0042, 0x07));
        let read: GameComHeader = read_back(&file);
        assert_eq!(read.offset, 0x4_0000);
        assert!(read.data_only());
        // A dump of 1.75 MiB starts with it.
        assert_eq!(
            read_back::<GameComHeader>(&rom(0x1C_0000, 0, &header(b"LIGHTSOUT", 0x0042, 0x07))).offset,
            0
        );
    }

    #[test]
    fn what_is_not_a_header_is_not_read() {
        let good = header(b"PUZZLE   ", 0x1234, 0x03);
        assert_eq!(GameComHeader::read(&good[..0x1F]), None, "too short");
        let mut bad = good.clone();
        bad[0x1C] ^= 1;
        assert_eq!(GameComHeader::read(&rom(0x4_0000, 0, &bad)), None, "a wrong checksum");
        let mut bad = good.clone();
        bad[5] = b't';
        assert_eq!(GameComHeader::read(&rom(0x4_0000, 0, &bad)), None);
        assert_eq!(
            GameComHeader::read(&rom(0x10_0000, PADDED_AT, &good)),
            None,
            "past padding in a smaller dump"
        );
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<GameComHeader>(500, |noise: &mut Noise| {
            let rom = usize::from(noise.byte());
            let mut file = noise.bytes(LEN + rom);
            file[5..14].copy_from_slice(MAGIC);
            file[0x1C] = file[0x1A].wrapping_add(file[0x1B]) ^ 0xA5;
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{header, rom};
        use crate::headers::game_com::GameComHeader;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(file: &[u8]) -> Medium {
            let header: GameComHeader = read_back(file);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn puzzle_gives_the_pages_example() {
            let expected = Medium::new(slug("game-com"))
                .save(vec![])
                .kind_key(8, "PUZZLE")
                .kind_key(9, 4660u64)
                .kind_key(10, false);
            assert_eq!(medium(&rom(0x4_0000, 0, &header(b"PUZZLE   ", 4660, 0x03))), expected);
        }

        #[test]
        fn a_data_cartridge_with_no_name() {
            let expected = Medium::new(slug("game-com")).save(vec![]).kind_key(9, 0u64).kind_key(10, true);
            assert_eq!(medium(&rom(0x4_0000, 0, &header(b"\0\0\0\0\0\0\0\0\0", 0, 0x07))), expected);
        }
    }
}
