//! Game Boy Advance: the cartridge header at $000, the library ID strings in the ROM behind it, and
//! the [`gba`](https://docs.1retro.com/specifications/media/gba/) medium they describe.
//!
//! Every cartridge carries its header at $000 to $0BF, and the BIOS checks the logo and a fixed
//! byte in it before it runs the game. The header names the game and says nothing of the save
//! chip or the clock. Nintendo's SDK links a library to drive each, and each library leaves an ID
//! string in the ROM, word-aligned: `FLASH1M_V103`, `SIIRTC_V001`. The reader looks for those as
//! well, and keeps what it finds beside the header.
//!
//! [GBATEK](https://problemkaputt.de/gbatek-gba-cartridge-header.htm) is the reference for every
//! field.

use super::HeaderReader;
use super::values::{ascii, code, unpadded};
use crate::source::Source;
use crate::{Clock, Save, SaveKind};

/// The header's length, $000 to $0BF.
const LEN: usize = 0xC0;
/// The value the BIOS checks at $0B2.
const FIXED: u8 = 0x96;
/// The logo's opening bytes, which the crate's identification checks as well.
const LOGO_START: [u8; 8] = [0x24, 0xFF, 0xAE, 0x51, 0x69, 0x9A, 0xA2, 0x21];
/// The libraries whose ID strings the reader looks for: the five save libraries the page lists,
/// and the one that drives a Seiko S-3511A clock. No name here is the start of another followed by
/// `_V`, so at most one matches at a place.
const LIBRARIES: [&[u8]; 6] = [b"EEPROM", b"SRAM", b"FLASH", b"FLASH512", b"FLASH1M", b"SIIRTC"];
/// The clock's library, the last of [`LIBRARIES`].
const RTC_LIBRARY: &str = "SIIRTC";

/// A Game Boy Advance cartridge header, $000 to $0BF, and the library ID strings in the ROM
/// behind it.
///
/// ```
/// use rom_id::headers::{HeaderReader, gba::GbaHeader};
///
/// let mut rom = vec![0u8; 0x1000];
/// rom[0x04..0x0C].copy_from_slice(&GbaHeader::LOGO_START);
/// rom[0xA0..0xAC].copy_from_slice(b"POKEMON RUBY");
/// rom[0xAC..0xB0].copy_from_slice(b"AXVE");
/// rom[0xB2] = 0x96;
/// rom[0x800..0x80C].copy_from_slice(b"FLASH1M_V103");
/// let ruby = GbaHeader::read(&rom).unwrap();
/// assert_eq!(ruby.title_text().as_deref(), Some("POKEMON RUBY"));
/// assert_eq!(ruby.save_library().map(|library| library.id.as_str()), Some("FLASH1M_V103"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GbaHeader {
    /// The ROM's length in bytes, which is the file's. Not a field of the header, which does not
    /// give the ROM's size.
    pub rom_len: u64,
    /// The ID strings of the libraries in [`GbaLibrary`]'s list that the ROM holds past the
    /// header, each once, in the order they first appear. Not part of the header.
    pub libraries: Vec<GbaLibrary>,
    /// $000: the entry point, an ARM branch to the game's start.
    pub entry: [u8; 4],
    /// $004: the logo the BIOS checks, a compressed bitmap.
    pub logo: [u8; 156],
    /// $0A0: the title, uppercase ASCII padded with $00.
    pub title: [u8; 12],
    /// $0AC: the game code, four characters: `AXVE`.
    pub game_code: [u8; 4],
    /// $0B0: the maker code, two characters: `01` for Nintendo.
    pub maker: [u8; 2],
    /// $0B2: $96, which the BIOS checks.
    pub fixed: u8,
    /// $0B3: the main unit code, $00 for every model.
    pub unit: u8,
    /// $0B4: the device type, usually $00, whose bit 7 a debugging handler uses.
    pub device_type: u8,
    /// $0B5 to $0BB: reserved, and $00.
    pub reserved: [u8; 7],
    /// $0BC: the software version.
    pub version: u8,
    /// $0BD: the complement check over $0A0 to $0BC, which the BIOS checks.
    pub complement: u8,
    /// $0BE and $0BF: reserved, and $00.
    pub reserved_end: [u8; 2],
}

/// An ID string one of Nintendo's libraries left in a GBA ROM: one of the five save libraries,
/// `EEPROM`, `SRAM`, `FLASH`, `FLASH512` and `FLASH1M`, or `SIIRTC`, which drives a clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GbaLibrary {
    /// Where its first byte sat in the ROM, a multiple of 4.
    pub offset: u64,
    /// The string: the library's name, `_V`, and its version in three digits, `FLASH1M_V103`.
    pub id: String,
}

impl GbaLibrary {
    /// The library's name, the ID string before its `_V`: `FLASH1M`.
    #[must_use]
    pub fn name(&self) -> &str {
        self.id.rsplit_once("_V").map_or(&self.id, |(name, _)| name)
    }

    /// Whether it is a save library rather than the clock's.
    #[must_use]
    pub fn drives_a_save(&self) -> bool {
        self.name() != RTC_LIBRARY
    }

    /// The chip a save library drives, as far as its name says: a flash of 64 KiB for `FLASH` and
    /// `FLASH512`, of 128 KiB for `FLASH1M`, 32 KiB of SRAM for `SRAM`, and an EEPROM of a size the
    /// name does not give for `EEPROM`. `None` for the clock's library.
    ///
    /// `SRAM` drives FRAM as well, and `EEPROM` both sizes of EEPROM, so the gba page lets a
    /// `medium` name only the flash: see [`GbaHeader::save`].
    #[must_use]
    pub fn chip(&self) -> Option<Save> {
        Some(match self.name() {
            "FLASH" | "FLASH512" => Save::new(SaveKind::Flash, 64 * 1024),
            "FLASH1M" => Save::new(SaveKind::Flash, 128 * 1024),
            "SRAM" => Save::new(SaveKind::Sram, 32 * 1024),
            "EEPROM" => Save::of_unknown_size(SaveKind::Eeprom),
            _ => return None,
        })
    }
}

impl HeaderReader for GbaHeader {
    /// Reads the header at the start of a ROM, and the library ID strings past it.
    ///
    /// The logo's opening bytes and the fixed $96 have to be there, as the crate's identification
    /// requires. The complement is not required, so a hacked ROM's header still reads: see
    /// [`complement_matches`](GbaHeader::complement_matches).
    fn read(file: &[u8]) -> Option<Self> {
        Some(GbaHeader { libraries: libraries(file), ..GbaHeader::read_header(file)? })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(&self.entry);
        bytes.extend_from_slice(&self.logo);
        bytes.extend_from_slice(&self.title);
        bytes.extend_from_slice(&self.game_code);
        bytes.extend_from_slice(&self.maker);
        bytes.extend_from_slice(&[self.fixed, self.unit, self.device_type]);
        bytes.extend_from_slice(&self.reserved);
        bytes.extend_from_slice(&[self.version, self.complement]);
        bytes.extend_from_slice(&self.reserved_end);
        bytes
    }
}

/// Every library ID string in the ROM past the header, at a word-aligned offset, each once.
///
/// An ID string is a name from [`LIBRARIES`], `_V` and three digits. Word-aligned is where the
/// SDK puts them, and where VBA-M looks for them too, so a name that happens to sit in the game's
/// text elsewhere is not taken for one.
fn libraries(rom: &[u8]) -> Vec<GbaLibrary> {
    let mut found: Vec<GbaLibrary> = Vec::new();
    for at in (LEN..rom.len()).step_by(4) {
        if !matches!(rom[at], b'E' | b'F' | b'S') {
            continue;
        }
        let Some(len) = LIBRARIES.iter().find_map(|name| id_len(&rom[at..], name)) else { continue };
        let id: String = rom[at..at + len].iter().map(|&byte| char::from(byte)).collect();
        if !found.iter().any(|library| library.id == id) {
            found.push(GbaLibrary { offset: at as u64, id });
        }
    }
    found
}

/// How long `name`'s ID string is where `bytes` open with one: the name, `_V` and three digits.
fn id_len(bytes: &[u8], name: &[u8]) -> Option<usize> {
    let version = bytes.strip_prefix(name)?.strip_prefix(b"_V")?.get(..3)?;
    version.iter().all(u8::is_ascii_digit).then_some(name.len() + 5)
}

impl GbaHeader {
    /// The logo's opening bytes, at $004, which the reader checks.
    pub const LOGO_START: [u8; 8] = LOGO_START;

    /// The header at the start of `file`, without the library ID strings the ROM behind it holds,
    /// which take a read of the whole ROM to find: what the crate's identification reads.
    pub(crate) fn read_header<S: Source + ?Sized>(file: &S) -> Option<Self> {
        let b: &[u8; LEN] = file.array(0)?;
        if b[0x04..0x0C] != LOGO_START || b[0xB2] != FIXED {
            return None;
        }
        Some(GbaHeader {
            rom_len: file.size(),
            libraries: Vec::new(),
            entry: b[..0x04].try_into().ok()?,
            logo: b[0x04..0xA0].try_into().ok()?,
            title: b[0xA0..0xAC].try_into().ok()?,
            game_code: b[0xAC..0xB0].try_into().ok()?,
            maker: b[0xB0..0xB2].try_into().ok()?,
            fixed: b[0xB2],
            unit: b[0xB3],
            device_type: b[0xB4],
            reserved: b[0xB5..0xBC].try_into().ok()?,
            version: b[0xBC],
            complement: b[0xBD],
            reserved_end: [b[0xBE], b[0xBF]],
        })
    }

    /// The memory the cartridge keeps its saves in, as far as the gba page lets the ROM say: a flash
    /// chip, where the one save library the ROM links is a flash one. `None` for every other ROM:
    /// `SRAM_V` is SRAM or FRAM and `EEPROM_V` an EEPROM of 512 bytes or 8 KiB, so only the
    /// cartridge or a database says, and a ROM with no save library or two says nothing certain.
    #[must_use]
    pub fn save(&self) -> Option<Vec<Save>> {
        let chip = self.save_library()?.chip()?;
        (chip.kind == SaveKind::Flash).then(|| vec![chip])
    }

    /// The Seiko S-3511A, where the ROM links `SIIRTC_V`, the library that drives it. A game that
    /// drives the clock some other way is known only to a database, and has none here.
    #[must_use]
    pub fn clock(&self) -> Option<Clock> {
        self.links_rtc_library().then_some(Clock::S3511a)
    }

    /// The title as text, without the $00 and spaces that pad it, and `None` where that leaves
    /// nothing or a byte that is not printable ASCII.
    #[must_use]
    pub fn title_text(&self) -> Option<String> {
        ascii(unpadded(&self.title, b"\0 "))
    }

    /// The game code, where it is four capital letters and digits.
    #[must_use]
    pub fn game_code_text(&self) -> Option<String> {
        code(&self.game_code)
    }

    /// The maker code, where it is two capital letters and digits.
    #[must_use]
    pub fn maker_text(&self) -> Option<String> {
        code(&self.maker)
    }

    /// The save library the ROM links, where it holds exactly one save library's ID string. A ROM
    /// that holds two, even two versions of one library, says nothing certain.
    #[must_use]
    pub fn save_library(&self) -> Option<&GbaLibrary> {
        let mut saves = self.libraries.iter().filter(|library| library.drives_a_save());
        match (saves.next(), saves.next()) {
            (Some(library), None) => Some(library),
            _ => None,
        }
    }

    /// Whether the ROM links `SIIRTC_V`, the library that drives a Seiko S-3511A clock.
    #[must_use]
    pub fn links_rtc_library(&self) -> bool {
        self.libraries.iter().any(|library| !library.drives_a_save())
    }

    /// The complement the BIOS computes over $0A0 to $0BC, to compare with $0BD.
    #[must_use]
    pub fn computed_complement(&self) -> u8 {
        let bytes = self.to_bytes();
        bytes[0xA0..0xBD].iter().fold(0u8, |sum, &byte| sum.wrapping_sub(byte)).wrapping_sub(0x19)
    }

    /// Whether $0BD holds the complement the BIOS computes, as it does on every licensed cartridge.
    #[must_use]
    pub fn complement_matches(&self) -> bool {
        self.computed_complement() == self.complement
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::GbaHeader;
    use crate::headers::values::{clock, memories, slug};

    /// The `gba` medium a cartridge header and the ROM behind it describe, keys 8 to 13 as the
    /// page defines them.
    ///
    /// `rom` is the dump's length, since the header does not give one. `library` is the save
    /// library's ID string where the ROM holds exactly one. `features` comes from the cartridge
    /// or a database: the page forbids reading it off the game code's first letter, and nothing
    /// else in the ROM says, so it is left out.
    ///
    /// `save` and `clock` are [`GbaHeader::save`]'s and [`GbaHeader::clock`]'s. No entry has a
    /// `part`, which only the chip gives.
    impl From<&GbaHeader> for Medium {
        fn from(header: &GbaHeader) -> Medium {
            let mut medium = Medium::new(slug("gba"));
            if let Some(title) = header.title_text() {
                medium = medium.kind_key(8, title);
            }
            if let Some(game_code) = header.game_code_text() {
                medium = medium.kind_key(9, game_code);
            }
            if let Some(maker) = header.maker_text() {
                medium = medium.kind_key(10, maker);
            }
            medium = medium.kind_key(11, header.version).kind_key(12, header.rom_len);
            if let Some(library) = header.save_library() {
                medium = medium.kind_key(13, library.id.as_str());
            }
            if let Some(chip) = header.clock() {
                medium = medium.clock(clock(chip));
            }
            medium.save(memories(header.save()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A ROM of `len` bytes with a header: this title, game code and maker, and the library ID
    /// strings at the offsets given.
    fn rom(len: usize, title: &[u8], game_code: &[u8], libraries: &[(usize, &[u8])]) -> Vec<u8> {
        let mut rom = vec![0u8; len];
        // b rom_start, at $0C0.
        rom[..4].copy_from_slice(&[0x2E, 0x00, 0x00, 0xEA]);
        rom[0x04..0x0C].copy_from_slice(&LOGO_START);
        rom[0xA0..0xA0 + title.len()].copy_from_slice(title);
        rom[0xAC..0xB0].copy_from_slice(game_code);
        rom[0xB0..0xB2].copy_from_slice(b"01");
        rom[0xB2] = FIXED;
        for &(at, id) in libraries {
            rom[at..at + id.len()].copy_from_slice(id);
        }
        rom
    }

    #[test]
    fn a_header_reads_its_fields() {
        let mut bytes = rom(0x4000, b"KLONOA", b"AKLE", &[]);
        bytes[0xBC] = 1;
        let klonoa: GbaHeader = read_back(&bytes);
        assert_eq!(klonoa.title_text().as_deref(), Some("KLONOA"));
        assert_eq!(
            (klonoa.game_code_text().as_deref(), klonoa.maker_text().as_deref()),
            (Some("AKLE"), Some("01"))
        );
        assert_eq!((klonoa.version, klonoa.rom_len, klonoa.libraries.len()), (1, 0x4000, 0));
    }

    #[test]
    fn the_complement_is_the_bios() {
        let mut bytes = rom(0x400, b"KLONOA", b"AKLE", &[]);
        let header: GbaHeader = read_back(&bytes);
        assert!(!header.complement_matches());
        bytes[0xBD] = header.computed_complement();
        assert!(read_back::<GbaHeader>(&bytes).complement_matches());
    }

    #[test]
    fn library_strings_are_found_word_aligned_each_once() {
        let bytes = rom(
            0x1000,
            b"POKEMON RUBY",
            b"AXVE",
            &[
                (0x400, b"FLASH1M_V103"),
                (0x800, b"SIIRTC_V001"),
                (0x900, b"FLASH1M_V103"),
                (0xA02, b"SRAM_V113"),
            ],
        );
        let ruby: GbaHeader = read_back(&bytes);
        let found: Vec<(u64, &str)> =
            ruby.libraries.iter().map(|library| (library.offset, library.id.as_str())).collect();
        // The repeat is kept once, and the SRAM string off a word boundary is not the library's.
        assert_eq!(found, [(0x400, "FLASH1M_V103"), (0x800, "SIIRTC_V001")]);
        assert_eq!(ruby.save_library().map(GbaLibrary::name), Some("FLASH1M"));
        assert!(ruby.links_rtc_library());
    }

    #[test]
    fn a_string_with_no_version_or_another_name_is_not_a_library() {
        let bytes = rom(
            0x1000,
            b"TEST",
            b"ATSE",
            &[
                (0x400, b"FLASH_Vxyz"),
                (0x500, b"SRAM_F_V100"),
                (0x600, b"EEPROM_124"),
                (0x700, b"FLASH64_V100"),
            ],
        );
        assert_eq!(read_back::<GbaHeader>(&bytes).libraries, []);
    }

    #[test]
    fn two_save_libraries_leave_none_certain() {
        let bytes = rom(0x1000, b"TEST", b"ATSE", &[(0x400, b"FLASH_V126"), (0x500, b"FLASH512_V131")]);
        let header: GbaHeader = read_back(&bytes);
        assert_eq!(header.libraries.len(), 2);
        assert_eq!(header.save_library(), None);
    }

    #[test]
    fn what_is_not_a_gba_header_is_not_read() {
        let mut bytes = rom(0x400, b"KLONOA", b"AKLE", &[]);
        bytes[0xB2] = 0x00;
        assert_eq!(GbaHeader::read(&bytes), None, "the fixed byte is not $96");
        let mut bytes = rom(0x400, b"KLONOA", b"AKLE", &[]);
        bytes[0x05] ^= 1;
        assert_eq!(GbaHeader::read(&bytes), None, "the logo is not Nintendo's");
        let bytes = rom(0x400, b"KLONOA", b"AKLE", &[]);
        assert_eq!(GbaHeader::read(&bytes[..0xBF]), None, "too short");
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<GbaHeader>(1000, |noise: &mut Noise| {
            let len = [0xC0, 0x100, 0x400, 0x1000][usize::from(noise.byte() & 3)];
            let mut file = noise.bytes(len);
            file[0x04..0x0C].copy_from_slice(&LOGO_START);
            file[0xB2] = FIXED;
            if len >= 0x400 && noise.byte() & 1 == 0 {
                file[0x200..0x20B].copy_from_slice(b"EEPROM_V124");
            }
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::{Medium, Memory, MemoryType};

        use super::rom;
        use crate::headers::gba::GbaHeader;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(rom: &[u8]) -> Medium {
            let header: GbaHeader = read_back(rom);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn pokemon_ruby_gives_the_pages_example_and_its_library() {
            let bytes = rom(
                16 << 20,
                b"POKEMON RUBY",
                b"AXVE",
                &[(0x1_0000, b"FLASH1M_V103"), (0x2_0000, b"SIIRTC_V001")],
            );
            let expected = Medium::new(slug("gba"))
                .memory(Memory::new(MemoryType::Flash, 131_072))
                .clock(slug("s3511a"))
                .kind_key(8, "POKEMON RUBY")
                .kind_key(9, "AXVE")
                .kind_key(10, "01")
                .kind_key(11, 0u64)
                .kind_key(12, 16_777_216u64)
                .kind_key(13, "FLASH1M_V103");
            assert_eq!(medium(&bytes), expected);
        }

        #[test]
        fn a_flash_library_gives_64_kib_by_either_name() {
            for id in [&b"FLASH_V126"[..], b"FLASH512_V131"] {
                let bytes = rom(0x1000, b"TEST", b"ATSE", &[(0x400, id)]);
                assert_eq!(medium(&bytes).save, Some(vec![Memory::new(MemoryType::Flash, 65_536)]));
            }
        }

        #[test]
        fn sram_and_eeprom_libraries_name_no_chip() {
            let f_zero = medium(&rom(0x1000, b"F-ZERO", b"AFZE", &[(0x400, b"SRAM_V113")]));
            assert_eq!((f_zero.save, f_zero.kind_keys.get(&13)), (None, Some(&"SRAM_V113".into())));
            let mario = medium(&rom(0x1000, b"SUPER MARIO", b"AMAE", &[(0x400, b"EEPROM_V122")]));
            assert_eq!((mario.save, mario.kind_keys.get(&13)), (None, Some(&"EEPROM_V122".into())));
        }

        #[test]
        fn no_library_or_two_say_nothing_of_the_save() {
            let none = medium(&rom(0x1000, b"HOMEBREW", b"\0\0\0\0", &[]));
            let expected = Medium::new(slug("gba"))
                .kind_key(8, "HOMEBREW")
                .kind_key(10, "01")
                .kind_key(11, 0u64)
                .kind_key(12, 4096u64);
            assert_eq!(none, expected);
            let two =
                medium(&rom(0x1000, b"TEST", b"ATSE", &[(0x400, b"FLASH_V126"), (0x500, b"EEPROM_V124")]));
            assert_eq!((two.save, two.kind_keys.get(&13)), (None, None));
        }
    }
}
