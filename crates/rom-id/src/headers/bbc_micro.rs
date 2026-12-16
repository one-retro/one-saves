//! BBC Micro and Acorn Electron: a paged ROM's header, the machine a UEF tape names, and the
//! [`bbc-micro`](https://docs.1retro.com/specifications/media/bbc-micro/) medium each describes.
//!
//! A sideways ROM, or an Electron cartridge for the Plus 1, starts with a header the operating
//! system reads: its entry points, its type, its version, its title and a copyright string the
//! system checks for before it takes the ROM. [`PagedRomHeader`] reads it, from
//! [BeebWiki's page](https://beebwiki.mdfs.net/Paged_ROM).
//!
//! A tape has no header of the kind. A UEF file holding one can carry a chunk that says which
//! machine it is for, and [`Uef`] reads that, from the
//! [UEF specification](http://electrem.emuunlim.com/UEFSpecs.html). A UEF file is often
//! gzip-compressed: the reader takes the bytes after decompressing.

use super::HeaderReader;
use super::values::unpadded;

/// What the copyright string starts with, after the NUL the copyright offset points at.
const COPYRIGHT: &[u8; 3] = b"(C)";
/// Where the title starts.
const TITLE: usize = 9;
/// The bit of the ROM type byte that says a Tube transfer address follows the copyright string.
const TUBE: u8 = 0x20;

/// A paged ROM's header: from its first byte to the NUL that ends its copyright string, and the
/// Tube transfer address after it where the type byte says there is one.
///
/// ```
/// use rom_id::headers::{HeaderReader, bbc_micro::PagedRomHeader};
///
/// let mut rom = vec![0u8; 0x4000];
/// rom[..9].copy_from_slice(&[0, 0, 0, 0x4C, 0x20, 0x80, 0x82, 0x15, 1]);
/// rom[9..0x20].copy_from_slice(b"EXAMPLE\x001.00\x00(C)1984 Ex");
/// let header = PagedRomHeader::read(&rom).unwrap();
/// assert_eq!(header.title_text().as_deref(), Some("EXAMPLE"));
/// assert_eq!(header.copyright_text().as_deref(), Some("(C)1984 Ex"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PagedRomHeader {
    /// &00: the language entry, a `JMP`, or zeros in a ROM that is no language.
    pub language: [u8; 3],
    /// &03: the service entry, a `JMP`.
    pub service: [u8; 3],
    /// &06: the ROM type: a service entry (bit 7), a language entry (bit 6), a Tube transfer
    /// address (bit 5), Electron key expansions (bit 4), and the processor (bits 0 to 3).
    pub rom_type: u8,
    /// &07: where the copyright string's NUL is, from the ROM's start.
    pub copyright_offset: u8,
    /// &08: the binary version, for whoever reads it.
    pub version: u8,
    /// &09: the title, up to the NUL that ends it, or to the copyright string where that comes
    /// first.
    pub title: Vec<u8>,
    /// What follows the title's NUL up to the copyright string: a version string, and anything
    /// after a second NUL, which the system ignores. `None` where the title's NUL is the
    /// copyright string's.
    pub version_string: Option<Vec<u8>>,
    /// The copyright string, from its `(C)` to the NUL that ends it.
    pub copyright: Vec<u8>,
    /// The Tube transfer address, where the type byte's bit 5 says the ROM has one.
    pub tube_address: Option<[u8; 4]>,
}

impl HeaderReader for PagedRomHeader {
    /// Reads the header at the start of a paged ROM: a sideways ROM's 16 KiB, or one of an
    /// Electron cartridge's ROMs.
    ///
    /// The byte at the copyright offset has to be a NUL followed by `(C)`, which is what the
    /// operating system checks, and the copyright string has to end inside the file. The offset
    /// has to leave room for the fields before the title.
    fn read(file: &[u8]) -> Option<Self> {
        let cc = usize::from(*file.get(7)?);
        if cc < TITLE || *file.get(cc)? != 0 || file.get(cc + 1..cc + 4)? != COPYRIGHT {
            return None;
        }
        let end = cc + 1 + file.get(cc + 1..)?.iter().position(|&byte| byte == 0)?;
        let strings = &file[TITLE..cc];
        let (title, version_string) = match strings.iter().position(|&byte| byte == 0) {
            Some(nul) => (&strings[..nul], Some(strings[nul + 1..].to_vec())),
            None => (strings, None),
        };
        let tube_address = (file[6] & TUBE != 0).then(|| file.get(end + 1..end + 5)).flatten();
        Some(PagedRomHeader {
            language: file[..3].try_into().ok()?,
            service: file[3..6].try_into().ok()?,
            rom_type: file[6],
            copyright_offset: file[7],
            version: file[8],
            title: title.to_vec(),
            version_string,
            copyright: file[cc + 1..end].to_vec(),
            tube_address: tube_address.and_then(|address| address.try_into().ok()),
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(usize::from(self.copyright_offset) + self.copyright.len() + 6);
        bytes.extend_from_slice(&self.language);
        bytes.extend_from_slice(&self.service);
        bytes.extend_from_slice(&[self.rom_type, self.copyright_offset, self.version]);
        bytes.extend_from_slice(&self.title);
        if let Some(version_string) = &self.version_string {
            bytes.push(0);
            bytes.extend_from_slice(version_string);
        }
        bytes.push(0);
        bytes.extend_from_slice(&self.copyright);
        bytes.push(0);
        if let Some(address) = self.tube_address {
            bytes.extend_from_slice(&address);
        }
        bytes
    }
}

impl PagedRomHeader {
    /// The title as text, without the spaces that pad it. `None` where that leaves nothing, or a
    /// byte the machine's character set has no character for.
    #[must_use]
    pub fn title_text(&self) -> Option<String> {
        acorn_text(unpadded(&self.title, b" "))
    }

    /// The version string as text, up to the NUL after which the system ignores it.
    #[must_use]
    pub fn version_string_text(&self) -> Option<String> {
        let version_string = self.version_string.as_deref()?;
        let end = version_string.iter().position(|&byte| byte == 0).unwrap_or(version_string.len());
        acorn_text(unpadded(&version_string[..end], b" "))
    }

    /// The copyright string as text, from its `(C)`, without the spaces that pad it.
    #[must_use]
    pub fn copyright_text(&self) -> Option<String> {
        acorn_text(unpadded(&self.copyright, b" "))
    }
}

/// Printable ASCII as the BBC Micro and the Electron show it: as ASCII, but with a pound sign for
/// &60, which their character set puts there in every screen mode. `None` for no bytes at all, and
/// for a control code or a byte past &7E.
fn acorn_text(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    bytes
        .iter()
        .map(|&byte| match byte {
            0x60 => Some('£'),
            0x20..=0x7E => Some(char::from(byte)),
            _ => None,
        })
        .collect()
}

/// What a UEF file opens with: `UEF File!` and a NUL.
const UEF_MAGIC: &[u8; 10] = b"UEF File!\0";
/// The UEF header's length: the magic and the two version bytes.
const UEF_LEN: usize = 12;
/// A chunk's header: its ID and its length.
const CHUNK_HEADER: usize = 6;
/// The target machine chunk's ID.
const TARGET_MACHINE: u16 = 0x0005;

/// A UEF file's header, its first twelve bytes, and the target machine chunk the file holds.
///
/// The magic is not kept: [`read`](HeaderReader::read) takes nothing else and
/// [`to_bytes`](HeaderReader::to_bytes) writes it back.
///
/// ```
/// use rom_id::headers::{HeaderReader, bbc_micro::Uef};
///
/// // UEF 0.10, for an Electron.
/// let file = b"UEF File!\0\x0A\x00\x05\x00\x01\x00\x00\x00\x10";
/// let uef = Uef::read(file).unwrap();
/// assert_eq!(uef.target_machine.unwrap().data, [0x10]);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Uef {
    /// Byte 10: the format's minor version.
    pub minor: u8,
    /// Byte 11: the format's major version.
    pub major: u8,
    /// The first target machine chunk, &0005, in the file's list of chunks. Not part of the
    /// header's bytes: it sits where the chunks before it leave it, and [`UefChunk::to_bytes`]
    /// gives it back.
    pub target_machine: Option<UefChunk>,
}

/// One chunk of a UEF file: its ID, and its data, whose length its header gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UefChunk {
    /// Where the chunk started in the file. Not a field of the chunk.
    pub offset: u64,
    /// The chunk's ID, little-endian.
    pub id: u16,
    /// The chunk's data, as long as its header said.
    pub data: Vec<u8>,
}

impl UefChunk {
    /// The chunk, its header and its data, exactly as it was read.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let len = u32::try_from(self.data.len()).expect("a chunk's length fits its four bytes");
        let mut bytes = Vec::with_capacity(CHUNK_HEADER + self.data.len());
        bytes.extend_from_slice(&self.id.to_le_bytes());
        bytes.extend_from_slice(&len.to_le_bytes());
        bytes.extend_from_slice(&self.data);
        bytes
    }

    /// The machine a target machine chunk names: the high four bits of its one byte. `None` for
    /// any other chunk, or one of another length.
    #[must_use]
    pub fn machine(&self) -> Option<u8> {
        match self.data[..] {
            [byte] if self.id == TARGET_MACHINE => Some(byte >> 4),
            _ => None,
        }
    }
}

impl HeaderReader for Uef {
    /// Reads a UEF file's header, and walks its chunks for the target machine chunk. `file` is the
    /// UEF's bytes after any gzip compression is undone: a compressed file is not read.
    ///
    /// The walk stops at a chunk whose data runs past the end of the file.
    fn read(file: &[u8]) -> Option<Self> {
        let header: &[u8; UEF_LEN] = file.get(..UEF_LEN)?.try_into().ok()?;
        if header[..10] != UEF_MAGIC[..] {
            return None;
        }
        let mut at = UEF_LEN;
        let mut target_machine = None;
        while let Some(chunk) = file.get(at..at + CHUNK_HEADER) {
            let id = u16::from_le_bytes([chunk[0], chunk[1]]);
            let len = u32::from_le_bytes([chunk[2], chunk[3], chunk[4], chunk[5]]);
            let Some(data) =
                usize::try_from(len).ok().and_then(|len| file.get(at + CHUNK_HEADER..)?.get(..len))
            else {
                break;
            };
            if id == TARGET_MACHINE {
                target_machine = Some(UefChunk { offset: at as u64, id, data: data.to_vec() });
                break;
            }
            at += CHUNK_HEADER + data.len();
        }
        Some(Uef { minor: header[10], major: header[11], target_machine })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = UEF_MAGIC.to_vec();
        bytes.extend_from_slice(&[self.minor, self.major]);
        bytes
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::{PagedRomHeader, Uef};
    use crate::headers::NoMedium;
    use crate::headers::values::slug;

    /// The `bbc-micro` medium a paged ROM's header describes, keys 8 to 10 as the page defines
    /// them.
    ///
    /// `title` and `copyright` are left out where they hold only padding or a byte the machine has
    /// no character for. `machine` is a UEF's, and no ROM has it. A ROM has no memory to keep a
    /// save in, so `save` and `clock` are absent, as the page says.
    impl From<&PagedRomHeader> for Medium {
        fn from(header: &PagedRomHeader) -> Medium {
            let mut medium = Medium::new(slug("bbc-micro"));
            if let Some(title) = header.title_text() {
                medium = medium.kind_key(8, title);
            }
            medium = medium.kind_key(9, header.version);
            if let Some(copyright) = header.copyright_text() {
                medium = medium.kind_key(10, copyright);
            }
            medium
        }
    }

    /// The `bbc-micro` medium a UEF file's target machine chunk describes: key 11.
    ///
    /// A UEF file also holds an Atom's tapes, which no kind covers. So the file is a `bbc-micro`
    /// medium only where its chunk names a BBC Micro or an Electron, and [`NoMedium`] where it
    /// names the Atom, names a machine the UEF specification does not list, or has no chunk to
    /// name one. A tape has no memory of its own, so `save` and `clock` are absent.
    impl TryFrom<&Uef> for Medium {
        type Error = NoMedium;

        fn try_from(uef: &Uef) -> Result<Medium, NoMedium> {
            let chunk = uef.target_machine.as_ref();
            let machine = match chunk.and_then(super::UefChunk::machine) {
                Some(0) => "bbc-a",
                Some(1) => "electron",
                Some(2) => "bbc-b",
                Some(3) => "master",
                Some(4) => return Err(NoMedium("a UEF for the Acorn Atom, which no kind covers")),
                Some(_) => return Err(NoMedium("a UEF for a machine the UEF specification does not list")),
                None => return Err(NoMedium("a UEF that names no machine, which may be an Atom's")),
            };
            Ok(Medium::new(slug("bbc-micro")).kind_key(11, machine))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A 16 KiB sideways ROM: a service entry, this type, the copyright offset that fits these
    /// strings, version 1, and the strings from &09 on.
    fn rom(rom_type: u8, strings: &[u8], copyright: &[u8]) -> Vec<u8> {
        let mut rom = vec![0xFF; 0x4000];
        let cc = u8::try_from(TITLE + strings.len()).unwrap();
        rom[..9].copy_from_slice(&[0, 0, 0, 0x4C, 0x20, 0x80, rom_type, cc, 1]);
        rom[TITLE..usize::from(cc)].copy_from_slice(strings);
        let at = usize::from(cc);
        rom[at] = 0;
        rom[at + 1..at + 1 + copyright.len()].copy_from_slice(copyright);
        rom[at + 1 + copyright.len()] = 0;
        rom
    }

    #[test]
    fn a_paged_rom_reads_its_title_version_and_copyright() {
        let header: PagedRomHeader =
            read_back(&rom(0x82, b"VIEW\x00A3.0 (05 Jun 1984)", b"(C)1984 Acornsoft"));
        assert_eq!((header.rom_type, header.version, header.copyright_offset), (0x82, 1, 32));
        assert_eq!(header.title_text().as_deref(), Some("VIEW"));
        assert_eq!(header.version_string_text().as_deref(), Some("A3.0 (05 Jun 1984)"));
        assert_eq!(header.copyright_text().as_deref(), Some("(C)1984 Acornsoft"));
        assert_eq!(header.tube_address, None);

        // No version string: the title's NUL is the copyright string's.
        let header: PagedRomHeader = read_back(&rom(0xC2, b"ELITE", b"(C)Acornsoft"));
        assert_eq!((header.title, header.version_string), (b"ELITE".to_vec(), None));
    }

    #[test]
    fn what_follows_a_second_nul_is_kept_and_not_read() {
        let header: PagedRomHeader = read_back(&rom(0x82, b"TOOL\x001.00\x00\x12\x34", b"(C)Me"));
        assert_eq!(header.version_string.as_deref(), Some(&b"1.00\x00\x12\x34"[..]));
        assert_eq!(header.version_string_text().as_deref(), Some("1.00"));
    }

    #[test]
    fn a_tube_address_follows_the_copyright_where_bit_5_says() {
        let mut bytes = rom(0xE3, b"BASIC", b"(C)1982 Acorn");
        let end = 9 + 5 + 1 + 13 + 1;
        bytes[end..end + 4].copy_from_slice(&[0x00, 0x80, 0x00, 0x00]);
        let header: PagedRomHeader = read_back(&bytes);
        assert_eq!(header.tube_address, Some([0x00, 0x80, 0x00, 0x00]));
    }

    #[test]
    fn the_pound_sign_is_where_the_machine_puts_it() {
        let header: PagedRomHeader = read_back(&rom(0x82, b"PRICE`", b"(C)Me"));
        assert_eq!(header.title_text().as_deref(), Some("PRICE£"));
        let header: PagedRomHeader = read_back(&rom(0x82, b"BELL\x07", b"(C)Me"));
        assert_eq!(header.title_text(), None);
    }

    #[test]
    fn what_is_not_a_paged_rom_header_is_not_read() {
        let mut bytes = rom(0x82, b"VIEW", b"(C)1984 Acornsoft");
        bytes[15] = b'c';
        assert_eq!(PagedRomHeader::read(&bytes), None, "the system wants a capital C");
        let mut bytes = rom(0x82, b"VIEW", b"(C)1984 Acornsoft");
        bytes[13] = 1;
        assert_eq!(PagedRomHeader::read(&bytes), None, "no NUL before the (C)");
        let bytes = rom(0x82, b"VIEW", b"(C)1984 Acornsoft");
        assert_eq!(PagedRomHeader::read(&bytes[..20]), None, "a copyright string with no end");
        let mut bytes = vec![0u8; 0x4000];
        bytes[7] = 8;
        bytes[9..12].copy_from_slice(COPYRIGHT);
        assert_eq!(PagedRomHeader::read(&bytes), None, "an offset that leaves no room for the title");
    }

    #[test]
    fn any_paged_rom_header_read_gives_its_bytes_back() {
        round_trips::<PagedRomHeader>(1000, |noise: &mut Noise| {
            let mut file = noise.bytes(0x400);
            let cc = 9 + usize::from(noise.byte() % 200);
            file[7] = u8::try_from(cc).unwrap();
            file[cc] = 0;
            file[cc + 1..cc + 4].copy_from_slice(COPYRIGHT);
            // Most of them with a NUL somewhere after it.
            if noise.byte() > 16 {
                let at = cc + 4 + usize::from(noise.byte());
                file[at] = 0;
            }
            file.truncate(cc + 4 + usize::from(noise.byte()) + usize::from(noise.byte()));
            file
        });
    }

    /// A UEF 0.10 file: the header, then these chunks.
    fn uef(chunks: &[(u16, &[u8])]) -> Vec<u8> {
        let mut file = b"UEF File!\0\x0A\x00".to_vec();
        for (id, data) in chunks {
            file.extend_from_slice(&id.to_le_bytes());
            file.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
            file.extend_from_slice(data);
        }
        file
    }

    #[test]
    fn a_uef_finds_its_target_machine_chunk_past_the_others() {
        let file = uef(&[(0x0000, b"Made by hand\0"), (0x0005, &[0x21]), (0x0100, &[0x2A; 256])]);
        let uef: Uef = read_back(&file);
        assert_eq!((uef.minor, uef.major), (10, 0));
        let chunk = uef.target_machine.unwrap();
        assert_eq!((chunk.offset, chunk.machine()), (12 + 6 + 13, Some(2)));
        let at = usize::try_from(chunk.offset).unwrap();
        assert_eq!(&file[at..at + 7], &chunk.to_bytes()[..]);
    }

    #[test]
    fn a_uef_with_no_whole_target_machine_chunk_has_none() {
        assert_eq!(read_back::<Uef>(&uef(&[(0x0100, &[0x2A; 16])])).target_machine, None);
        // A chunk that claims more than the file holds ends the walk.
        let mut file = uef(&[(0x0100, &[0x2A; 16]), (0x0005, &[0x10])]);
        file[14] = 0xFF;
        assert_eq!(read_back::<Uef>(&file).target_machine, None);
    }

    #[test]
    fn what_is_not_a_uef_is_not_read() {
        assert_eq!(Uef::read(b"UEF File!\0\x0A"), None, "too short");
        assert_eq!(Uef::read(b"\x1F\x8B\x08\x00\x00\x00\x00\x00\x00\x03\x00\x00"), None, "still compressed");
    }

    #[test]
    fn any_uef_read_gives_its_bytes_back() {
        round_trips::<Uef>(1000, |noise: &mut Noise| {
            let mut file = UEF_MAGIC.to_vec();
            file.extend(noise.bytes(2));
            for _ in 0..noise.byte() & 3 {
                let id = if noise.byte() & 1 == 0 { 0x0005 } else { u16::from(noise.byte()) };
                let len = usize::from(noise.byte() & 3);
                let data = noise.bytes(len);
                file.extend_from_slice(&id.to_le_bytes());
                file.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
                file.extend(data);
            }
            let trailing = usize::from(noise.byte() & 7);
            file.extend(noise.bytes(trailing));
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{rom, uef};
        use crate::headers::NoMedium;
        use crate::headers::bbc_micro::{PagedRomHeader, Uef};
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        #[test]
        fn a_paged_rom_gives_the_pages_example() {
            let header: PagedRomHeader = read_back(&rom(0x82, b"EXAMPLE", b"(C)1984 Example"));
            let medium = Medium::from(&header);
            conforms(&medium);
            let expected = Medium::new(slug("bbc-micro"))
                .kind_key(8, "EXAMPLE")
                .kind_key(9, 1u64)
                .kind_key(10, "(C)1984 Example");
            assert_eq!(medium, expected);
        }

        #[test]
        fn a_rom_with_no_title_has_no_title_key() {
            let header: PagedRomHeader = read_back(&rom(0x82, b"   ", b"(C)"));
            let medium = Medium::from(&header);
            conforms(&medium);
            assert_eq!(medium, Medium::new(slug("bbc-micro")).kind_key(9, 1u64).kind_key(10, "(C)"));
        }

        #[test]
        fn a_uef_names_its_machine() {
            for (byte, machine) in [(0x00, "bbc-a"), (0x12, "electron"), (0x20, "bbc-b"), (0x31, "master")] {
                let uef: Uef = read_back(&uef(&[(0x0005, &[byte])]));
                let medium = Medium::try_from(&uef).unwrap();
                conforms(&medium);
                assert_eq!(medium, Medium::new(slug("bbc-micro")).kind_key(11, machine));
            }
        }

        #[test]
        fn an_atoms_uef_and_one_that_names_nothing_are_no_kinds() {
            for file in
                [uef(&[(0x0005, &[0x40])]), uef(&[(0x0005, &[0x50])]), uef(&[]), uef(&[(0x0005, &[0x10, 0])])]
            {
                let uef: Uef = read_back(&file);
                assert!(matches!(Medium::try_from(&uef), Err(NoMedium(_))));
            }
        }
    }
}
