//! Commander X16 cartridges: the header the emulator's `.crt` file puts in front of the banks, and
//! the [`commander-x16`](https://docs.1retro.com/specifications/media/commander-x16/) medium it
//! describes.
//!
//! A cartridge maps into ROM banks 32 to 255, and the only thing on it the KERNAL reads is `CX16` at
//! $C000 of bank 32. A `.crt` file names the cartridge and says what each bank holds: ROM, RAM, or
//! NVRAM that keeps a save, each with or without its first contents in the file. The file's banks
//! follow the header.
//!
//! The emulator's [`cartridge.h`](https://github.com/X16Community/x16-emulator/blob/master/src/cartridge.h)
//! and `cartridge.c` are the reference for every field.

use super::HeaderReader;
use super::values::unpadded;

/// The sixteen bytes a `.crt` file opens with.
const MAGIC: &[u8; 16] = b"CX16 CARTRIDGE\r\n";
/// The version the emulator writes, and the only one it loads.
const VERSION: &[u8; 16] = b"01.00           ";
/// The header's length.
const LEN: usize = 480;
/// The banks a cartridge can fill, 32 to 255.
const BANKS: usize = 224;
/// A bank's length.
const BANK: u64 = 16 * 1024;

/// A Commander X16 `.crt` file's header, all 480 bytes of it.
///
/// The magic and the version are not kept: [`read`](HeaderReader::read) takes nothing else, and
/// [`to_bytes`](HeaderReader::to_bytes) writes them back. Each text field is padded with spaces by
/// the emulator, and with NULs where it was never set.
///
/// ```
/// use rom_id::headers::{HeaderReader, commander_x16::X16CrtHeader};
///
/// let mut file = vec![b' '; 480];
/// file[..32].copy_from_slice(b"CX16 CARTRIDGE\r\n01.00           ");
/// file[32..44].copy_from_slice(b"Example Game");
/// file[256..260].copy_from_slice(&[1, 1, 1, 1]);
/// file[260..].fill(0);
/// let header = X16CrtHeader::read(&file).unwrap();
/// assert_eq!((header.description_text().as_deref(), header.bank_bytes(&[1])), (Some("Example Game"), 65_536));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct X16CrtHeader {
    /// Bytes 32 to 63: the description, the cartridge's name.
    pub description: [u8; 32],
    /// Bytes 64 to 95: the author.
    pub author: [u8; 32],
    /// Bytes 96 to 127: the copyright.
    pub copyright: [u8; 32],
    /// Bytes 128 to 159: the program's version.
    pub program_version: [u8; 32],
    /// Bytes 160 to 255: reserved.
    pub reserved: [u8; 96],
    /// Bytes 256 to 479: what each of banks 32 to 255 holds: 0 nothing, 1 ROM, 2 RAM, 3 RAM with
    /// its first contents in the file, 4 NVRAM, 5 NVRAM with its first contents in the file.
    pub banks: [u8; BANKS],
}

impl HeaderReader for X16CrtHeader {
    /// Reads the header at the start of a `.crt` file.
    ///
    /// The magic has to be there, and the version `01.00`, which are what the emulator checks
    /// before it loads a cartridge.
    fn read(file: &[u8]) -> Option<Self> {
        let b: &[u8; LEN] = file.get(..LEN)?.try_into().ok()?;
        if b[..16] != MAGIC[..] || b[16..32] != VERSION[..] {
            return None;
        }
        Some(X16CrtHeader {
            description: b[32..64].try_into().ok()?,
            author: b[64..96].try_into().ok()?,
            copyright: b[96..128].try_into().ok()?,
            program_version: b[128..160].try_into().ok()?,
            reserved: b[160..256].try_into().ok()?,
            banks: b[256..].try_into().ok()?,
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(VERSION);
        bytes.extend_from_slice(&self.description);
        bytes.extend_from_slice(&self.author);
        bytes.extend_from_slice(&self.copyright);
        bytes.extend_from_slice(&self.program_version);
        bytes.extend_from_slice(&self.reserved);
        bytes.extend_from_slice(&self.banks);
        bytes
    }
}

impl X16CrtHeader {
    /// The description as text.
    #[must_use]
    pub fn description_text(&self) -> Option<String> {
        text(&self.description)
    }

    /// The author as text.
    #[must_use]
    pub fn author_text(&self) -> Option<String> {
        text(&self.author)
    }

    /// The copyright as text.
    #[must_use]
    pub fn copyright_text(&self) -> Option<String> {
        text(&self.copyright)
    }

    /// The program's version as text.
    #[must_use]
    pub fn program_version_text(&self) -> Option<String> {
        text(&self.program_version)
    }

    /// The bytes of the banks that hold any of `kinds`, by the codes [`banks`](X16CrtHeader::banks)
    /// lists, 16 KiB each.
    #[must_use]
    pub fn bank_bytes(&self, kinds: &[u8]) -> u64 {
        self.banks.iter().filter(|bank| kinds.contains(bank)).count() as u64 * BANK
    }
}

/// A text field as text, without the spaces and NULs that pad it. The emulator takes it from its
/// command line, so it is UTF-8. `None` where that leaves nothing, or is not UTF-8, or holds a
/// control character.
fn text(field: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(unpadded(field, b" \0")).ok()?;
    (!text.is_empty() && !text.chars().any(char::is_control)).then(|| text.to_owned())
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::X16CrtHeader;
    use crate::headers::values::slug;

    /// The `commander-x16` medium a `.crt` header describes, keys 8 to 14 as the page defines them.
    ///
    /// A text field is left out where it holds only padding. Each size counts its banks with
    /// their first contents in the file and without, and is left out for none. A code past 5 is a
    /// bank the emulator does not know, and counts as none of them.
    ///
    /// The header does not say what keeps the NVRAM, so `save` is left out, as the page has a
    /// producer that does not know the chip do. The cartridge has no clock.
    impl From<&X16CrtHeader> for Medium {
        fn from(header: &X16CrtHeader) -> Medium {
            let mut medium = Medium::new(slug("commander-x16"));
            let texts = [
                header.description_text(),
                header.author_text(),
                header.copyright_text(),
                header.program_version_text(),
            ];
            for (key, text) in (8..).zip(texts) {
                if let Some(text) = text {
                    medium = medium.kind_key(key, text);
                }
            }
            for (key, kinds) in [(12, &[1][..]), (13, &[2, 3][..]), (14, &[4, 5][..])] {
                let size = header.bank_bytes(kinds);
                if size > 0 {
                    medium = medium.kind_key(key, size);
                }
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A header as the emulator writes one: each text field padded with spaces, and these banks
    /// from 32 on.
    fn header(texts: [&[u8]; 4], banks: &[u8]) -> Vec<u8> {
        let mut file = MAGIC.to_vec();
        file.extend_from_slice(VERSION);
        for text in texts {
            let mut field = [b' '; 32];
            field[..text.len()].copy_from_slice(text);
            file.extend_from_slice(&field);
        }
        file.resize(256, 0);
        file.extend_from_slice(banks);
        file.resize(LEN, 0);
        file
    }

    #[test]
    fn a_header_reads_its_names_and_banks() {
        let file = header([b"Example Game", b"A. Developer", b"(c) 2024", b"1.0"], &[1, 1, 1, 1, 0, 5]);
        let header: X16CrtHeader = read_back(&file);
        assert_eq!(header.description_text().as_deref(), Some("Example Game"));
        assert_eq!(header.author_text().as_deref(), Some("A. Developer"));
        assert_eq!(header.copyright_text().as_deref(), Some("(c) 2024"));
        assert_eq!(header.program_version_text().as_deref(), Some("1.0"));
        assert_eq!((header.bank_bytes(&[1]), header.bank_bytes(&[4, 5])), (65_536, 16_384));
    }

    #[test]
    fn a_field_never_set_is_nuls_and_reads_as_none() {
        let mut file = header([b"", b"", b"", b""], &[]);
        file[32..160].fill(0);
        let header: X16CrtHeader = read_back(&file);
        assert_eq!((header.description_text(), header.author_text()), (None, None));
        let mut control = file.clone();
        control[32..34].copy_from_slice(b"A\x07");
        assert_eq!(read_back::<X16CrtHeader>(&control).description_text(), None);
        // UTF-8, as the emulator's command line gives it.
        file[32..37].copy_from_slice("Café".as_bytes());
        assert_eq!(read_back::<X16CrtHeader>(&file).description_text().as_deref(), Some("Café"));
    }

    #[test]
    fn what_is_not_a_crt_header_is_not_read() {
        let file = header([b"", b"", b"", b""], &[1]);
        assert_eq!(X16CrtHeader::read(&file[..LEN - 1]), None, "too short");
        let mut other = file.clone();
        other[16..21].copy_from_slice(b"02.00");
        assert_eq!(X16CrtHeader::read(&other), None, "a version the emulator does not load");
        let mut c64 = file;
        c64[..16].copy_from_slice(b"C64 CARTRIDGE   ");
        assert_eq!(X16CrtHeader::read(&c64), None);
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<X16CrtHeader>(500, |noise: &mut Noise| {
            let mut file = MAGIC.to_vec();
            file.extend_from_slice(VERSION);
            let len = LEN - 32 + usize::from(noise.byte());
            file.extend(noise.bytes(len));
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::header;
        use crate::headers::commander_x16::X16CrtHeader;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(file: &[u8]) -> Medium {
            let header: X16CrtHeader = read_back(file);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn a_cartridge_gives_the_pages_example() {
            let file = header(
                [b"Example Game", b"A. Developer", b"(c) 2024 A. Developer", b"1.0"],
                &[1, 1, 1, 1, 4],
            );
            let expected = Medium::new(slug("commander-x16"))
                .kind_key(8, "Example Game")
                .kind_key(9, "A. Developer")
                .kind_key(10, "(c) 2024 A. Developer")
                .kind_key(11, "1.0")
                .kind_key(12, 65_536u64)
                .kind_key(14, 16_384u64);
            assert_eq!(medium(&file), expected);
        }

        #[test]
        fn initialised_banks_count_with_the_rest_and_unknown_ones_with_none() {
            let file = header([b"RAM", b"", b"", b""], &[1, 2, 3, 3, 5, 9]);
            let expected = Medium::new(slug("commander-x16"))
                .kind_key(8, "RAM")
                .kind_key(12, 16_384u64)
                .kind_key(13, 49_152u64)
                .kind_key(14, 16_384u64);
            assert_eq!(medium(&file), expected);
        }
    }
}
