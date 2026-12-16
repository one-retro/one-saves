//! Neo Geo Pocket and Pocket Color: the cartridge header at $00, and the
//! [`ngp`](https://docs.1retro.com/specifications/media/ngp/) medium it describes.
//!
//! Every cartridge opens with a 64-byte header, little-endian as the TLCS-900H is, whose license
//! line the BIOS checks. A Pocket Color cartridge carries the same header with a flag set, so one
//! type serves both.
//!
//! NeoPop's `rom.h`, in [beetle-ngp](https://github.com/libretro/beetle-ngp-libretro), is the
//! reference for every field.

use super::HeaderReader;
use super::values::{ascii, unpadded};
use crate::source::Source;

/// The header's length.
const LEN: usize = 0x40;
/// The license line of a game SNK made.
const SNK: &[u8; 28] = b"COPYRIGHT BY SNK CORPORATION";
/// The license line of a game SNK licensed, after a space.
const THIRD_PARTY: &[u8; 28] = b" LICENSED BY SNK CORPORATION";

/// A Neo Geo Pocket cartridge header, $00 to $3F.
///
/// ```
/// use rom_id::headers::{HeaderReader, ngp::{NgpHeader, NgpLicense}};
///
/// let mut rom = vec![0u8; 0x10_0000];
/// rom[..0x30].copy_from_slice(b"COPYRIGHT BY SNK CORPORATION\0\0\x20\0\x01\0\0\x10EXAMPLE\0\0\0\0\0");
/// let header = NgpHeader::read(&rom).unwrap();
/// assert_eq!((header.license, header.title_text().as_deref()), (NgpLicense::Snk, Some("EXAMPLE")));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NgpHeader {
    /// $00: the license line, which is one of two the BIOS knows.
    pub license: NgpLicense,
    /// $1C: where the game starts, little-endian.
    pub start: u32,
    /// $20: the catalog number, the game's ID, little-endian.
    pub catalog: u16,
    /// $22: the sub-catalog number, which dumping.guide calls version information.
    pub sub_catalog: u8,
    /// $23: $10 for a Pocket Color game, $00 for a monochrome one.
    pub mode: u8,
    /// $24: the title, twelve characters, padded.
    pub title: [u8; 12],
    /// $30: reserved.
    pub reserved: [u8; 16],
}

/// Which license line a Neo Geo Pocket header opens with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NgpLicense {
    /// `COPYRIGHT BY SNK CORPORATION`: a game SNK made.
    Snk,
    /// ` LICENSED BY SNK CORPORATION`: a game SNK licensed.
    ThirdParty,
}

impl HeaderReader for NgpHeader {
    /// Reads the header at the start of a cartridge's ROM, where it opens with one of the two
    /// license lines the BIOS checks.
    fn read(file: &[u8]) -> Option<Self> {
        NgpHeader::read_from(file)
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(match self.license {
            NgpLicense::Snk => SNK,
            NgpLicense::ThirdParty => THIRD_PARTY,
        });
        bytes.extend_from_slice(&self.start.to_le_bytes());
        bytes.extend_from_slice(&self.catalog.to_le_bytes());
        bytes.extend_from_slice(&[self.sub_catalog, self.mode]);
        bytes.extend_from_slice(&self.title);
        bytes.extend_from_slice(&self.reserved);
        bytes
    }
}

impl NgpHeader {
    /// The header at the start of `file`, as [`read`](HeaderReader::read) gives it: what the
    /// crate's identification reads too.
    pub(crate) fn read_from<S: Source + ?Sized>(file: &S) -> Option<Self> {
        let b = file.bytes(0, LEN)?;
        let line: &[u8; 28] = b[..28].try_into().ok()?;
        let license = match line {
            SNK => NgpLicense::Snk,
            THIRD_PARTY => NgpLicense::ThirdParty,
            _ => return None,
        };
        Some(NgpHeader {
            license,
            start: u32::from_le_bytes([b[0x1C], b[0x1D], b[0x1E], b[0x1F]]),
            catalog: u16::from_le_bytes([b[0x20], b[0x21]]),
            sub_catalog: b[0x22],
            mode: b[0x23],
            title: b[0x24..0x30].try_into().ok()?,
            reserved: b[0x30..0x40].try_into().ok()?,
        })
    }

    /// The title as text, without the spaces and $00 that pad it. `None` where that leaves nothing
    /// or a byte that is not printable ASCII.
    #[must_use]
    pub fn title_text(&self) -> Option<String> {
        ascii(unpadded(&self.title, b" \0"))
    }

    /// Whether $23 says the game is a Pocket Color game, and `None` where it is neither $10 nor
    /// $00.
    #[must_use]
    pub fn color(&self) -> Option<bool> {
        match self.mode {
            0x10 => Some(true),
            0x00 => Some(false),
            _ => None,
        }
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::{NgpHeader, NgpLicense};
    use crate::headers::values::slug;

    /// The `ngp` medium a cartridge header describes, keys 8 to 12 as the page defines them.
    ///
    /// `save` is left out. It is the cartridge's flash chip at its full size, which the chip's
    /// device ID gives and no header holds, and a dump can be smaller than its chip. `color` is
    /// what $23 says, as the page has it, though NeoPop corrects it for a few games. A cartridge
    /// has no clock.
    impl From<&NgpHeader> for Medium {
        fn from(header: &NgpHeader) -> Medium {
            let mut medium = Medium::new(slug("ngp"));
            if let Some(title) = header.title_text() {
                medium = medium.kind_key(8, title);
            }
            medium = medium.kind_key(9, header.catalog).kind_key(10, header.sub_catalog);
            let license = match header.license {
                NgpLicense::Snk => "snk",
                NgpLicense::ThirdParty => "third-party",
            };
            medium = medium.kind_key(11, license);
            if let Some(color) = header.color() {
                medium = medium.kind_key(12, color);
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A ROM of 1 MiB with a header: this license line, catalog, sub-catalog, mode and title.
    fn rom(license: &[u8; 28], catalog: u16, sub_catalog: u8, mode: u8, title: &[u8]) -> Vec<u8> {
        let mut rom = vec![0u8; 0x10_0000];
        rom[..28].copy_from_slice(license);
        rom[0x1C..0x20].copy_from_slice(&0x0020_0040u32.to_le_bytes());
        rom[0x20..0x22].copy_from_slice(&catalog.to_le_bytes());
        rom[0x22] = sub_catalog;
        rom[0x23] = mode;
        rom[0x24..0x24 + title.len()].copy_from_slice(title);
        rom
    }

    #[test]
    fn a_header_reads_its_fields() {
        let header: NgpHeader = read_back(&rom(SNK, 0x0031, 0x02, 0x10, b"SONIC POCKET"));
        assert_eq!((header.license, header.start), (NgpLicense::Snk, 0x0020_0040));
        assert_eq!((header.catalog, header.sub_catalog, header.color()), (0x31, 2, Some(true)));
        assert_eq!(header.title_text().as_deref(), Some("SONIC POCKET"));
        let header: NgpHeader = read_back(&rom(THIRD_PARTY, 7, 0, 0x00, b"PUZZLE  \0\0\0\0"));
        assert_eq!(
            (header.license, header.color(), header.title_text().as_deref()),
            (NgpLicense::ThirdParty, Some(false), Some("PUZZLE"))
        );
    }

    #[test]
    fn what_is_not_a_cartridge_header_is_not_read() {
        let mut bytes = rom(SNK, 1, 0, 0x10, b"EXAMPLE");
        bytes[27] = b'X';
        assert_eq!(NgpHeader::read(&bytes), None);
        // The licensed line without its leading space.
        let mut bytes = rom(SNK, 1, 0, 0x10, b"EXAMPLE");
        bytes[..28].copy_from_slice(b"LICENSED BY SNK CORPORATION ");
        assert_eq!(NgpHeader::read(&bytes), None);
        assert_eq!(NgpHeader::read(&rom(SNK, 1, 0, 0x10, b"EXAMPLE")[..0x3F]), None, "too short");
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<NgpHeader>(1000, |noise: &mut Noise| {
            let len = 0x40 + usize::from(noise.byte() & 1);
            let mut file = noise.bytes(len);
            let license = if noise.byte() & 1 == 0 { SNK } else { THIRD_PARTY };
            file[..28].copy_from_slice(license);
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{SNK, THIRD_PARTY, rom};
        use crate::headers::ngp::NgpHeader;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(rom: &[u8]) -> Medium {
            let header: NgpHeader = read_back(rom);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn the_pages_example_without_the_chip() {
            // The page's example has the flash chip too, which only the chip's ID gives.
            let expected = Medium::new(slug("ngp"))
                .kind_key(8, "EXAMPLE")
                .kind_key(9, 1u64)
                .kind_key(10, 0u64)
                .kind_key(11, "snk")
                .kind_key(12, true);
            assert_eq!(medium(&rom(SNK, 1, 0, 0x10, b"EXAMPLE")), expected);
        }

        #[test]
        fn a_licensed_mono_game_and_a_mode_that_is_neither() {
            let mono = medium(&rom(THIRD_PARTY, 0x1234, 3, 0x00, b"MONO GAME"));
            assert_eq!(mono.kind_keys.get(&11), Some(&"third-party".into()));
            assert_eq!(mono.kind_keys.get(&12), Some(&false.into()));
            let odd = medium(&rom(SNK, 0x1234, 3, 0x20, b"\0\0\0\0"));
            assert_eq!((odd.kind_keys.get(&8), odd.kind_keys.get(&12)), (None, None));
        }
    }
}
