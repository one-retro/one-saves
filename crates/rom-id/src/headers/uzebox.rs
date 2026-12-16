//! Uzebox: the header a `.uze` file opens with, and the
//! [`uzebox`](https://docs.1retro.com/specifications/media/uzebox/) medium it describes.
//!
//! The SD bootloader and the emulators load a game from a `.uze` file, which `packrom` makes
//! from the game's program by putting 512 bytes in front of it, little-endian and signed `UZEBOX`.
//! They name the game and its author, give its year and icon, and say what hardware it wants: the
//! microcontroller, the peripherals, how a JAMMA cabinet's screen is turned, and SPI RAM.
//!
//! [`packrom.cpp`](https://github.com/Uzebox/uzebox/blob/master/tools/packrom/packrom.cpp)
//! defines the header, and is the reference for every field.

use super::HeaderReader;
use super::values::ascii;

/// The six bytes a `.uze` file opens with.
const MARKER: &[u8; 6] = b"UZEBOX";
/// The header's length.
const LEN: usize = 512;

/// A `.uze` header, the file's first 512 bytes.
///
/// The marker is always `UZEBOX`, so it is not kept: [`read`](HeaderReader::read) takes nothing
/// else and [`to_bytes`](HeaderReader::to_bytes) writes it back.
///
/// ```
/// use rom_id::headers::{HeaderReader, uzebox::UzeHeader};
///
/// let mut file = vec![0u8; 512];
/// file[..6].copy_from_slice(b"UZEBOX");
/// file[0x0E..0x14].copy_from_slice(b"Megatr");
/// let header = UzeHeader::read(&file).unwrap();
/// assert_eq!(header.name_text().as_deref(), Some("Megatr"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UzeHeader {
    /// $06: the header's version, 1 for every `packrom` so far.
    pub version: u8,
    /// $07: the microcontroller the game is built for, 0 for an ATmega644 and 1 for an
    /// ATmega1284.
    pub target: u8,
    /// $08: the size of the program, in bytes, not counting data appended after it.
    pub prog_size: u32,
    /// $0C: the year of release, 0 for none.
    pub year: u16,
    /// $0E: the game's name, which ends at its first NUL or fills the field.
    pub name: [u8; 32],
    /// $2E: the author's name, as `name` is kept.
    pub author: [u8; 32],
    /// $4E: a 16 by 16 icon in the Uzebox palette.
    pub icon: [u8; 256],
    /// $14E: the CRC-32 of the program.
    pub crc32: u32,
    /// $152: the peripherals the game supports, a bit each: see [`Peripheral`].
    pub psupport: u8,
    /// $153: a description, as `name` is kept.
    pub description: [u8; 64],
    /// $193: the peripherals an emulator turns on when the game starts, as `psupport` gives them.
    pub pdefault: u8,
    /// $194: how a JAMMA cabinet's screen is turned (bits 0 to 2, 90, 180 and 270 degrees) and
    /// mirrored (bit 3 horizontally, bit 4 vertically). Bits 5 to 7 are kept for later.
    pub jamma: u8,
    /// $195: the length of the data appended after the program, in bytes.
    pub dependency_len: u32,
    /// $199: the SPI RAM the game wants, in 64 KiB banks.
    pub spi_ram_banks: u8,
    /// $19A: how fast to drive the SD card: 0 unspecified, 1 slow, 2 normal, 3 fast.
    pub sd_timing: u8,
    /// $19B: the UART links the game supports (low nibble) and turns on (high nibble).
    pub uart: u8,
    /// $19C: video hints: interlace (bit 0), weave (bit 1) and area-weighted sampling (bit 2).
    pub video: u8,
    /// $19D: 99 bytes kept for later.
    pub reserved: [u8; 99],
}

/// A peripheral a `.uze` header's $152 and $193 name, by its bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Peripheral {
    /// Bit 0: a mouse.
    Mouse,
    /// Bit 1: a keyboard.
    Keyboard,
    /// Bit 2: a light gun.
    LightGun,
    /// Bit 3: a multitap.
    Multitap,
    /// Bit 4: SPI RAM.
    SpiRam,
    /// Bit 5: an ESP8266 Wi-Fi module.
    Esp8266,
    /// Bit 6: an ESP8266 Wi-Fi module, as an access point.
    Esp8266Ap,
}

impl Peripheral {
    /// Every peripheral, in the order of its bit.
    pub const ALL: [Peripheral; 7] = [
        Peripheral::Mouse,
        Peripheral::Keyboard,
        Peripheral::LightGun,
        Peripheral::Multitap,
        Peripheral::SpiRam,
        Peripheral::Esp8266,
        Peripheral::Esp8266Ap,
    ];

    /// The bit that names it.
    #[must_use]
    pub fn mask(self) -> u8 {
        1 << (self as u8)
    }

    /// The page's slug for it.
    #[must_use]
    pub fn slug(self) -> &'static str {
        match self {
            Peripheral::Mouse => "mouse",
            Peripheral::Keyboard => "keyboard",
            Peripheral::LightGun => "light-gun",
            Peripheral::Multitap => "multitap",
            Peripheral::SpiRam => "spi-ram",
            Peripheral::Esp8266 => "esp8266",
            Peripheral::Esp8266Ap => "esp8266-ap",
        }
    }

    /// The peripherals `bits` names, or `None` where it sets bit 7, which `packrom` keeps for one
    /// not yet defined.
    #[must_use]
    pub fn set(bits: u8) -> Option<Vec<Peripheral>> {
        (bits & 0x80 == 0).then(|| Self::ALL.into_iter().filter(|p| bits & p.mask() != 0).collect())
    }
}

impl HeaderReader for UzeHeader {
    /// Reads the header at the start of a `.uze` file, which has to open with `UZEBOX`.
    fn read(file: &[u8]) -> Option<Self> {
        let b: &[u8; LEN] = file.get(..LEN)?.try_into().ok()?;
        if b[..6] != MARKER[..] {
            return None;
        }
        let word = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        Some(UzeHeader {
            version: b[0x06],
            target: b[0x07],
            prog_size: word(0x08),
            year: u16::from_le_bytes([b[0x0C], b[0x0D]]),
            name: b[0x0E..0x2E].try_into().ok()?,
            author: b[0x2E..0x4E].try_into().ok()?,
            icon: b[0x4E..0x14E].try_into().ok()?,
            crc32: word(0x14E),
            psupport: b[0x152],
            description: b[0x153..0x193].try_into().ok()?,
            pdefault: b[0x193],
            jamma: b[0x194],
            dependency_len: word(0x195),
            spi_ram_banks: b[0x199],
            sd_timing: b[0x19A],
            uart: b[0x19B],
            video: b[0x19C],
            reserved: b[0x19D..].try_into().ok()?,
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(MARKER);
        bytes.extend_from_slice(&[self.version, self.target]);
        bytes.extend_from_slice(&self.prog_size.to_le_bytes());
        bytes.extend_from_slice(&self.year.to_le_bytes());
        bytes.extend_from_slice(&self.name);
        bytes.extend_from_slice(&self.author);
        bytes.extend_from_slice(&self.icon);
        bytes.extend_from_slice(&self.crc32.to_le_bytes());
        bytes.push(self.psupport);
        bytes.extend_from_slice(&self.description);
        bytes.extend_from_slice(&[self.pdefault, self.jamma]);
        bytes.extend_from_slice(&self.dependency_len.to_le_bytes());
        bytes.extend_from_slice(&[self.spi_ram_banks, self.sd_timing, self.uart, self.video]);
        bytes.extend_from_slice(&self.reserved);
        bytes
    }
}

impl UzeHeader {
    /// The name as text: `None` where it is empty or holds a byte outside printable ASCII.
    #[must_use]
    pub fn name_text(&self) -> Option<String> {
        text(&self.name)
    }

    /// The author as text, as [`name_text`](UzeHeader::name_text) reads the name.
    #[must_use]
    pub fn author_text(&self) -> Option<String> {
        text(&self.author)
    }

    /// The description as text, as [`name_text`](UzeHeader::name_text) reads the name.
    #[must_use]
    pub fn description_text(&self) -> Option<String> {
        text(&self.description)
    }

    /// How far a JAMMA cabinet's screen is turned, in degrees: `Some(0)` where $194 turns it not
    /// at all, and `None` where it sets more than one of the three bits, which is no one angle.
    #[must_use]
    pub fn rotation(&self) -> Option<u16> {
        match self.jamma & 0x07 {
            0 => Some(0),
            0x01 => Some(90),
            0x02 => Some(180),
            0x04 => Some(270),
            _ => None,
        }
    }

    /// The SPI RAM the game wants, in bytes.
    #[must_use]
    pub fn spi_ram_size(&self) -> u64 {
        u64::from(self.spi_ram_banks) * 0x1_0000
    }
}

/// A text field as text: its bytes before the first NUL, which `packrom` writes after the text
/// unless the text fills the field, as printable ASCII.
fn text(field: &[u8]) -> Option<String> {
    let end = field.iter().position(|&byte| byte == 0).unwrap_or(field.len());
    ascii(&field[..end])
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::{Peripheral, UzeHeader};
    use crate::headers::values::{slug, slug_set};

    /// The `uzebox` medium a `.uze` header describes, keys 8 to 17 as the page defines them.
    ///
    /// A year of 0, an empty set, a screen that is not turned and no SPI RAM are left out, as the
    /// page says. So is the microcontroller for a target other than 0 and 1, a set of peripherals
    /// with bit 7 set, which names one no one has defined, and a rotation of more than one angle.
    impl From<&UzeHeader> for Medium {
        fn from(header: &UzeHeader) -> Medium {
            let mut medium = Medium::new(slug("uzebox"));
            let texts = [(8, header.name_text()), (9, header.author_text())];
            for (key, text) in texts {
                if let Some(text) = text {
                    medium = medium.kind_key(key, text);
                }
            }
            if (1..=9999).contains(&header.year) {
                medium = medium.kind_key(10, format!("{:04}", header.year));
            }
            if let Some(description) = header.description_text() {
                medium = medium.kind_key(11, description);
            }
            match header.target {
                0 => medium = medium.kind_key(12, "atmega644"),
                1 => medium = medium.kind_key(12, "atmega1284"),
                _ => {}
            }
            for (key, bits) in [(13, header.psupport), (14, header.pdefault)] {
                let set =
                    Peripheral::set(bits).and_then(|set| slug_set(set.into_iter().map(Peripheral::slug)));
                if let Some(set) = set {
                    medium = medium.kind_key(key, set);
                }
            }
            if let Some(rotation) = header.rotation().filter(|&degrees| degrees != 0) {
                medium = medium.kind_key(15, rotation);
            }
            let flips = [("horizontal", header.jamma & 0x08 != 0), ("vertical", header.jamma & 0x10 != 0)];
            if let Some(flip) = slug_set(flips.into_iter().filter(|(_, set)| *set).map(|(flip, _)| flip)) {
                medium = medium.kind_key(16, flip);
            }
            if header.spi_ram_banks > 0 {
                medium = medium.kind_key(17, header.spi_ram_size());
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A `.uze` header with this name, author, year and target, and a program of 4 KiB behind it.
    fn uze(name: &[u8], author: &[u8], year: u16, target: u8) -> Vec<u8> {
        let mut file = vec![0u8; LEN + 0x1000];
        file[..6].copy_from_slice(b"UZEBOX");
        file[0x06] = 1;
        file[0x07] = target;
        file[0x08..0x0C].copy_from_slice(&0x1000u32.to_le_bytes());
        file[0x0C..0x0E].copy_from_slice(&year.to_le_bytes());
        file[0x0E..0x0E + name.len()].copy_from_slice(name);
        file[0x2E..0x2E + author.len()].copy_from_slice(author);
        file
    }

    #[test]
    fn every_field_is_read_where_packrom_puts_it() {
        let mut file = uze(b"Example Game", b"A. Developer", 2012, 0);
        file[0x14E..0x152].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
        file[0x152] = 0x11;
        file[0x153..0x15A].copy_from_slice(b"A test.");
        file[0x193] = 0x01;
        file[0x194] = 0x0A;
        file[0x195..0x199].copy_from_slice(&0x2000u32.to_le_bytes());
        file[0x199] = 2;
        file[0x19C] = 0x05;
        let header: UzeHeader = read_back(&file);
        assert_eq!(header.name_text().as_deref(), Some("Example Game"));
        assert_eq!(header.author_text().as_deref(), Some("A. Developer"));
        assert_eq!(header.description_text().as_deref(), Some("A test."));
        assert_eq!((header.year, header.prog_size, header.crc32), (2012, 0x1000, 0xDEAD_BEEF));
        assert_eq!(Peripheral::set(header.psupport), Some(vec![Peripheral::Mouse, Peripheral::SpiRam]));
        assert_eq!((header.rotation(), header.jamma & 0x08), (Some(180), 0x08));
        assert_eq!((header.dependency_len, header.spi_ram_size(), header.video), (0x2000, 0x2_0000, 0x05));
    }

    #[test]
    fn a_name_can_fill_its_field() {
        let header: UzeHeader = read_back(&uze(&[b'A'; 32], b"", 0, 0));
        assert_eq!(header.name_text(), Some("A".repeat(32)));
        assert_eq!(header.author_text(), None);
    }

    #[test]
    fn what_is_not_a_uze_header_is_not_read() {
        let mut file = uze(b"GAME", b"", 0, 0);
        file[5] = b'Y';
        assert_eq!(UzeHeader::read(&file), None);
        assert_eq!(UzeHeader::read(&uze(b"GAME", b"", 0, 0)[..511]), None, "too short");
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<UzeHeader>(500, |noise: &mut Noise| {
            let len = LEN + usize::from(noise.byte());
            let mut file = noise.bytes(len);
            file[..6].copy_from_slice(b"UZEBOX");
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::uze;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::uzebox::UzeHeader;
        use crate::headers::values::slug;

        fn medium(file: &[u8]) -> Medium {
            let medium = Medium::from(&read_back::<UzeHeader>(file));
            conforms(&medium);
            medium
        }

        #[test]
        fn the_pages_example() {
            let mut file = uze(b"Example Game", b"A. Developer", 2012, 0);
            file[0x152] = 0x01;
            file[0x193] = 0x01;
            let expected = Medium::new(slug("uzebox"))
                .kind_key(8, "Example Game")
                .kind_key(9, "A. Developer")
                .kind_key(10, "2012")
                .kind_key(12, "atmega644")
                .kind_key(13, vec!["mouse"])
                .kind_key(14, vec!["mouse"]);
            assert_eq!(medium(&file), expected);
        }

        #[test]
        fn a_cabinet_game_gives_its_screen_and_its_ram() {
            let mut file = uze(b"Arcade", b"", 0, 1);
            file[0x152] = 0x7F;
            file[0x194] = 0x04 | 0x08 | 0x10;
            file[0x199] = 2;
            let expected = Medium::new(slug("uzebox"))
                .kind_key(8, "Arcade")
                .kind_key(12, "atmega1284")
                .kind_key(
                    13,
                    vec!["esp8266", "esp8266-ap", "keyboard", "light-gun", "mouse", "multitap", "spi-ram"],
                )
                .kind_key(15, 270u64)
                .kind_key(16, vec!["horizontal", "vertical"])
                .kind_key(17, 131_072u64);
            assert_eq!(medium(&file), expected);
        }

        #[test]
        fn what_the_header_cannot_say_is_left_out() {
            let mut file = uze(b"Odd", b"", 0, 7);
            // A peripheral no one has defined, and a screen turned two ways at once.
            file[0x152] = 0x81;
            file[0x194] = 0x03;
            let odd = medium(&file);
            assert_eq!(odd, Medium::new(slug("uzebox")).kind_key(8, "Odd"));
        }
    }
}
