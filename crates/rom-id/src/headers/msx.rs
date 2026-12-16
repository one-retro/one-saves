//! MSX cartridges: the `AB` header the BIOS looks for at the start of a 16 KiB page, and the
//! [`msx`](https://docs.1retro.com/specifications/media/msx/) medium it describes.
//!
//! At boot the BIOS looks at $4000 and $8000 of every slot for `AB`, and calls the addresses the
//! header gives. That is all the header holds: no title, no maker and no mapper. The mapper is what
//! the page wants most, and no header has it. openMSX and blueMSX look it up by the ROM's hash, and
//! guess from the code where the hash is unknown, which the page does not take. So the medium this
//! header gives says only whether the cartridge holds a BASIC program.
//!
//! [The MSX wiki's page on cartridge ROMs](https://www.msx.org/wiki/Develop_a_program_in_cartridge_ROM)
//! is the reference for every field.

use super::HeaderReader;

/// The two bytes the BIOS looks for.
const MAGIC: &[u8; 2] = b"AB";
/// The header's length.
const LEN: usize = 16;
/// A page's length, and so where a ROM that starts at $0000 has its header.
const PAGE: usize = 0x4000;

/// Where in the file an [`MsxHeader`] sat. Not a field of the header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MsxLocation {
    /// The file's first byte: the ROM starts at $4000 or $8000, where the header is.
    First,
    /// $4000 into the file: the ROM starts at $0000, and its header is at the start of page 1.
    SecondPage,
}

/// An MSX cartridge's `AB` header, all sixteen bytes of it.
///
/// The `AB` is not kept: [`read`](HeaderReader::read) takes nothing else, and
/// [`to_bytes`](HeaderReader::to_bytes) writes it back. Each address is little-endian, and 0 where
/// the cartridge has no such routine.
///
/// ```
/// use rom_id::headers::{HeaderReader, msx::MsxHeader};
///
/// // A 16 KiB game whose INIT is at $4010.
/// let mut rom = vec![0u8; 0x4000];
/// rom[..4].copy_from_slice(b"AB\x10\x40");
/// let header = MsxHeader::read(&rom).unwrap();
/// assert_eq!((header.init, header.text), (0x4010, 0));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MsxHeader {
    /// Which page of the file the header sat at. Not a field of the header.
    pub location: MsxLocation,
    /// +2: INIT, the routine the BIOS calls at boot, where a game starts.
    pub init: u16,
    /// +4: STATEMENT, the routine BASIC calls for a `CALL` it does not know.
    pub statement: u16,
    /// +6: DEVICE, the routine BASIC calls for a device name it does not know.
    pub device: u16,
    /// +8: TEXT, where a BASIC program in the ROM starts, which BASIC runs at boot.
    pub text: u16,
    /// +10 to +15: reserved, and $00.
    pub reserved: [u8; 6],
}

impl HeaderReader for MsxHeader {
    /// Reads the header at the start of a ROM, or $4000 into it where the ROM starts at $0000
    /// and its first byte is not `AB`.
    ///
    /// `AB` is all the BIOS checks, and all this checks. It is two bytes, which many files that
    /// are no MSX ROM hold, so a caller that does not already know the file is an MSX ROM should
    /// not take the header's word for it.
    fn read(file: &[u8]) -> Option<Self> {
        at(file, 0, MsxLocation::First).or_else(|| at(file, PAGE, MsxLocation::SecondPage))
    }

    fn offset(&self) -> u64 {
        match self.location {
            MsxLocation::First => 0,
            MsxLocation::SecondPage => PAGE as u64,
        }
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(MAGIC);
        for address in [self.init, self.statement, self.device, self.text] {
            bytes.extend_from_slice(&address.to_le_bytes());
        }
        bytes.extend_from_slice(&self.reserved);
        bytes
    }
}

/// The header at `offset`, where `AB` is there.
fn at(file: &[u8], offset: usize, location: MsxLocation) -> Option<MsxHeader> {
    let b: &[u8; LEN] = file.get(offset..offset + LEN)?.try_into().ok()?;
    if b[..2] != MAGIC[..] {
        return None;
    }
    let word = |at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
    Some(MsxHeader {
        location,
        init: word(2),
        statement: word(4),
        device: word(6),
        text: word(8),
        reserved: b[10..].try_into().ok()?,
    })
}

impl MsxHeader {
    /// Whether the header points at a BASIC program in the ROM: TEXT is not 0.
    #[must_use]
    pub fn basic(&self) -> bool {
        self.text != 0
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::MsxHeader;
    use crate::headers::values::slug;

    /// The `msx` medium an `AB` header describes: key 9, which the page has a producer that read
    /// the header write either way.
    ///
    /// `mapper` is openMSX's name for the ROM type, from its database, and no header holds it. The
    /// page gives `save` by the mapper, so with no mapper it is left out too.
    impl From<&MsxHeader> for Medium {
        fn from(header: &MsxHeader) -> Medium {
            Medium::new(slug("msx")).kind_key(9, header.basic())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A ROM of `len` bytes with an `AB` header at `offset`, giving these INIT and TEXT.
    fn rom(len: usize, offset: usize, init: u16, text: u16) -> Vec<u8> {
        let mut rom = vec![0xFF; len];
        rom[offset..offset + LEN].fill(0);
        rom[offset..offset + 2].copy_from_slice(MAGIC);
        rom[offset + 2..offset + 4].copy_from_slice(&init.to_le_bytes());
        rom[offset + 8..offset + 10].copy_from_slice(&text.to_le_bytes());
        rom
    }

    #[test]
    fn a_header_reads_its_addresses() {
        let game: MsxHeader = read_back(&rom(0x8000, 0, 0x4010, 0));
        assert_eq!(
            (game.location, game.init, game.text, game.basic()),
            (MsxLocation::First, 0x4010, 0, false)
        );
        // A BASIC program in page 2, with no INIT.
        let basic: MsxHeader = read_back(&rom(0x4000, 0, 0, 0x8010));
        assert!(basic.basic());
    }

    #[test]
    fn a_rom_that_starts_at_0000_has_its_header_in_its_second_page() {
        let header: MsxHeader = read_back(&rom(0x8000, 0x4000, 0x4100, 0));
        assert_eq!((header.location, header.offset()), (MsxLocation::SecondPage, 0x4000));
        // The first page wins where both have one.
        let mut both = rom(0x8000, 0x4000, 0x4100, 0);
        both[..2].copy_from_slice(MAGIC);
        assert_eq!(read_back::<MsxHeader>(&both).location, MsxLocation::First);
    }

    #[test]
    fn what_is_not_an_ab_header_is_not_read() {
        assert_eq!(MsxHeader::read(&rom(0x4000, 0, 0x4010, 0)[..15]), None, "too short");
        assert_eq!(MsxHeader::read(&vec![0xFF; 0x8000]), None);
        let mut cd = rom(0x4000, 0, 0x4010, 0);
        cd[..2].copy_from_slice(b"CD");
        assert_eq!(MsxHeader::read(&cd), None, "a sub-ROM's mark, not a cartridge's");
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<MsxHeader>(1000, |noise: &mut Noise| {
            let len = [0x2000, 0x4000, 0x8000, 0x2_0000][usize::from(noise.byte() & 3)];
            let mut file = noise.bytes(len);
            let at = if len > PAGE && noise.byte() & 1 == 0 { PAGE } else { 0 };
            file[at..at + 2].copy_from_slice(MAGIC);
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::rom;
        use crate::headers::msx::MsxHeader;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(rom: &[u8]) -> Medium {
            let header: MsxHeader = read_back(rom);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn a_header_says_whether_it_holds_a_basic_program_and_nothing_of_its_mapper() {
            let game = medium(&rom(0x2_0000, 0, 0x4010, 0));
            assert_eq!(game, Medium::new(slug("msx")).kind_key(9, false));
            let basic = medium(&rom(0x4000, 0, 0, 0x8010));
            assert_eq!(basic, Medium::new(slug("msx")).kind_key(9, true));
        }
    }
}
