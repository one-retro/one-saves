//! Vircon32: the header a cartridge file opens with, and the
//! [`vircon32`](https://docs.1retro.com/specifications/media/vircon32/) medium it describes.
//!
//! A `.v32` file begins with 128 bytes, little-endian, signed `V32-CART`: the console version the
//! game targets, its title, its own version, and where each of its three ROMs sits in the file. A
//! BIOS file has the same header signed `V32-BIOS`, and is not a cartridge, so it is not read.
//!
//! [`FileFormats.hpp`](https://github.com/vircon32/ComputerSoftware/blob/master/VirconDefinitions/FileFormats.hpp)
//! is the reference for every field.

use super::HeaderReader;
use super::values::ascii;

/// The eight bytes a cartridge file opens with.
const SIGNATURE: &[u8; 8] = b"V32-CART";
/// The header's length.
const LEN: usize = 128;

/// A Vircon32 cartridge's header, the file's first 128 bytes.
///
/// The signature is always `V32-CART`, so it is not kept: [`read`](HeaderReader::read) takes
/// nothing else and [`to_bytes`](HeaderReader::to_bytes) writes it back.
///
/// ```
/// use rom_id::headers::{HeaderReader, vircon32::V32Header};
///
/// let mut file = vec![0u8; 128];
/// file[..8].copy_from_slice(b"V32-CART");
/// file[16..23].copy_from_slice(b"Example");
/// let header = V32Header::read(&file).unwrap();
/// assert_eq!(header.title_text().as_deref(), Some("Example"));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct V32Header {
    /// $08: the version of the console the game targets.
    pub vircon_version: u32,
    /// $0C: the revision of the console the game targets.
    pub vircon_revision: u32,
    /// $10: the title, which ends at its first NUL: see [`title_text`](V32Header::title_text).
    pub title: [u8; 64],
    /// $50: the game's own version.
    pub rom_version: u32,
    /// $54: the game's own revision.
    pub rom_revision: u32,
    /// $58: how many textures the video ROM holds.
    pub number_of_textures: u32,
    /// $5C: how many sounds the audio ROM holds.
    pub number_of_sounds: u32,
    /// $60: where the program ROM sits.
    pub program_rom: SectionLocation,
    /// $68: where the video ROM sits.
    pub video_rom: SectionLocation,
    /// $70: where the audio ROM sits.
    pub audio_rom: SectionLocation,
    /// $78: eight bytes kept for a later version.
    pub reserved: [u8; 8],
}

/// Where one of a cartridge's ROMs sits in its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SectionLocation {
    /// Its first byte, counted from the start of the file.
    pub start_offset: u32,
    /// Its length in bytes, 0 for a ROM the cartridge does not have.
    pub length: u32,
}

impl HeaderReader for V32Header {
    /// Reads the header at the start of a `.v32` file, which has to be signed `V32-CART`.
    fn read(file: &[u8]) -> Option<Self> {
        let b: &[u8; LEN] = file.get(..LEN)?.try_into().ok()?;
        if b[..8] != SIGNATURE[..] {
            return None;
        }
        let word = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        let section = |at: usize| SectionLocation { start_offset: word(at), length: word(at + 4) };
        Some(V32Header {
            vircon_version: word(0x08),
            vircon_revision: word(0x0C),
            title: b[0x10..0x50].try_into().ok()?,
            rom_version: word(0x50),
            rom_revision: word(0x54),
            number_of_textures: word(0x58),
            number_of_sounds: word(0x5C),
            program_rom: section(0x60),
            video_rom: section(0x68),
            audio_rom: section(0x70),
            reserved: b[0x78..0x80].try_into().ok()?,
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(SIGNATURE);
        bytes.extend_from_slice(&self.vircon_version.to_le_bytes());
        bytes.extend_from_slice(&self.vircon_revision.to_le_bytes());
        bytes.extend_from_slice(&self.title);
        for word in [self.rom_version, self.rom_revision, self.number_of_textures, self.number_of_sounds] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        for section in [self.program_rom, self.video_rom, self.audio_rom] {
            bytes.extend_from_slice(&section.start_offset.to_le_bytes());
            bytes.extend_from_slice(&section.length.to_le_bytes());
        }
        bytes.extend_from_slice(&self.reserved);
        bytes
    }
}

impl V32Header {
    /// The title as text: the bytes before its first NUL, or all 64 where it has none, as
    /// printable ASCII. `None` where that leaves nothing, or a byte outside ASCII, whose character
    /// the format does not say.
    #[must_use]
    pub fn title_text(&self) -> Option<String> {
        let end = self.title.iter().position(|&byte| byte == 0).unwrap_or(self.title.len());
        ascii(&self.title[..end])
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::V32Header;
    use crate::headers::values::slug;

    /// The `vircon32` medium a cartridge header describes, keys 8 to 12 as the page defines them.
    /// Every key but the title is a number the header holds as it is.
    impl From<&V32Header> for Medium {
        fn from(header: &V32Header) -> Medium {
            let mut medium = Medium::new(slug("vircon32"));
            if let Some(title) = header.title_text() {
                medium = medium.kind_key(8, title);
            }
            medium
                .kind_key(9, header.rom_version)
                .kind_key(10, header.rom_revision)
                .kind_key(11, header.vircon_version)
                .kind_key(12, header.vircon_revision)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A cartridge's header: this title, the game's version and revision, and the console's.
    fn cartridge(title: &[u8], rom: (u32, u32), vircon: (u32, u32)) -> Vec<u8> {
        let mut file = vec![0u8; 0x200];
        file[..8].copy_from_slice(b"V32-CART");
        file[0x08..0x0C].copy_from_slice(&vircon.0.to_le_bytes());
        file[0x0C..0x10].copy_from_slice(&vircon.1.to_le_bytes());
        file[0x10..0x10 + title.len()].copy_from_slice(title);
        file[0x50..0x54].copy_from_slice(&rom.0.to_le_bytes());
        file[0x54..0x58].copy_from_slice(&rom.1.to_le_bytes());
        // A program ROM right after the header.
        file[0x60..0x64].copy_from_slice(&0x80u32.to_le_bytes());
        file[0x64..0x68].copy_from_slice(&0x180u32.to_le_bytes());
        file
    }

    #[test]
    fn every_field_is_read_where_the_format_puts_it() {
        let header: V32Header = read_back(&cartridge(b"Example Game", (1, 2), (1, 0)));
        assert_eq!(header.title_text().as_deref(), Some("Example Game"));
        assert_eq!((header.rom_version, header.rom_revision), (1, 2));
        assert_eq!((header.vircon_version, header.vircon_revision), (1, 0));
        assert_eq!(header.program_rom, SectionLocation { start_offset: 0x80, length: 0x180 });
        assert_eq!(header.video_rom, SectionLocation::default());
    }

    #[test]
    fn the_title_ends_at_its_first_nul() {
        let header: V32Header = read_back(&cartridge(b"SHORT\0junk", (0, 0), (1, 0)));
        assert_eq!(header.title_text().as_deref(), Some("SHORT"));
        assert_eq!(read_back::<V32Header>(&cartridge(b"", (0, 0), (1, 0))).title_text(), None);
        assert_eq!(read_back::<V32Header>(&cartridge(b"Caf\xE9", (0, 0), (1, 0))).title_text(), None);
    }

    #[test]
    fn what_is_not_a_cartridge_header_is_not_read() {
        let mut bios = cartridge(b"BIOS", (0, 0), (1, 0));
        bios[4..8].copy_from_slice(b"BIOS");
        assert_eq!(V32Header::read(&bios), None);
        assert_eq!(V32Header::read(&cartridge(b"X", (0, 0), (1, 0))[..127]), None, "too short");
        assert_eq!(V32Header::read(&[0u8; 128]), None);
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<V32Header>(500, |noise: &mut Noise| {
            let len = 128 + usize::from(noise.byte());
            let mut file = noise.bytes(len);
            file[..8].copy_from_slice(b"V32-CART");
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::cartridge;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;
        use crate::headers::vircon32::V32Header;

        fn medium(file: &[u8]) -> Medium {
            let medium = Medium::from(&read_back::<V32Header>(file));
            conforms(&medium);
            medium
        }

        #[test]
        fn the_pages_example() {
            let expected = Medium::new(slug("vircon32"))
                .kind_key(8, "Example Game")
                .kind_key(9, 1u64)
                .kind_key(10, 2u64)
                .kind_key(11, 1u64)
                .kind_key(12, 0u64);
            assert_eq!(medium(&cartridge(b"Example Game", (1, 2), (1, 0))), expected);
        }

        #[test]
        fn a_title_of_nothing_is_left_out() {
            let untitled = medium(&cartridge(b"", (u32::MAX, 0), (1, 0)));
            assert_eq!(untitled.kind_keys.get(&8), None);
            assert_eq!(untitled.kind_keys.get(&9), Some(&u64::from(u32::MAX).into()));
        }
    }
}
