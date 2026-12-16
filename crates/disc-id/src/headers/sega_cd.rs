//! Mega-CD and Sega CD: the first sector of the disc's data track, and the
//! [`sega-cd`](https://docs.1retro.com/specifications/media/sega-cd/) medium it describes.
//!
//! The sector holds three things. A volume and system header at $000 names the disc and says
//! where its initial and sub programs are. A header laid out like a Mega Drive cartridge's, at
//! $100, names the game. The initial program starts at $200 and opens with Sega's security code,
//! which differs by region: the BIOS boots only a disc whose code it knows, so the code is the
//! region the disc boots in. [`SegaCdHeader`] keeps the first two, and which code follows them.
//!
//! Sonic CD's disassembly lays out the volume header, [plutiedev](https://plutiedev.com/rom-header)
//! the cartridge header, and ares's `mega-cd.cpp` tells the security codes apart by their CRC-32.
//! The cartridge header's fields are read as the
//! [`genesis`](https://docs.1retro.com/specifications/media/genesis/) page reads them.

use super::HeaderReader;
use super::values::{ascii, digits, shift_jis, unpadded};

/// What this reads: the volume header and the cartridge header, $000 to $1FF.
const LEN: usize = 0x200;
/// Each region's security code, as ares knows it: its length from $200 and its CRC-32, in the
/// order ares tries them.
const SECURITY_CODES: [(BootRegion, usize, u32); 3] = [
    (BootRegion::Japan, 340, 0x4571_F623),
    (BootRegion::Europe, 1390, 0x6FFB_4732),
    (BootRegion::Americas, 1412, 0xF361_AB57),
];

/// The first sector of a Mega-CD disc: its volume header, its cartridge header, and which region's
/// security code follows them.
///
/// ```
/// use disc_id::headers::{HeaderReader, sega_cd::SegaCdHeader};
///
/// let mut disc = vec![b' '; 2048];
/// disc[..16].copy_from_slice(b"SEGADISCSYSTEM  ");
/// disc[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
/// disc[0x180..0x18E].copy_from_slice(b"GM G-6021  -00");
/// let header = SegaCdHeader::read(&disc).unwrap();
/// assert_eq!(header.product_number_text().as_deref(), Some("G-6021"));
/// assert_eq!(header.revision(), Some(0));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegaCdHeader {
    /// Which region's security code starts at $200, and so which console's BIOS boots the disc.
    /// Not a field of the header: it is read from the bytes after it, and `None` where they are no
    /// code ares knows, or the sector stops short of them.
    pub boot_region: Option<BootRegion>,
    /// $000: the disc type, `SEGADISCSYSTEM  ` or `SEGABOOTDISC    `, the two the BIOS boots.
    pub disc_type: [u8; 16],
    /// $010: the volume's name, such as `SEGAIPSAMP `.
    pub volume_name: [u8; 11],
    /// $01B: the $00 after the volume's name.
    pub volume_name_end: u8,
    /// $01C: the volume's version.
    pub volume_version: u16,
    /// $01E: the volume's type, $0001 for a CD-ROM.
    pub volume_type: u16,
    /// $020: the system's name.
    pub system_name: [u8; 11],
    /// $02B: the $00 after the system's name.
    pub system_name_end: u8,
    /// $02C: the system's version.
    pub system_version: u16,
    /// $02E: always $0000.
    pub reserved_2e: u16,
    /// $030: where the initial program starts on the disc, in bytes.
    pub ip_address: u32,
    /// $034: the initial program's size.
    pub ip_size: u32,
    /// $038: where in the initial program it starts running.
    pub ip_entry: u32,
    /// $03C: the work RAM the initial program needs.
    pub ip_work_ram: u32,
    /// $040: where the sub program starts on the disc, in bytes.
    pub sp_address: u32,
    /// $044: the sub program's size.
    pub sp_size: u32,
    /// $048: where in the sub program it starts running.
    pub sp_entry: u32,
    /// $04C: the work RAM the sub program needs.
    pub sp_work_ram: u32,
    /// $050: the date the disc was built, `MMDDYYYY`, as only one source documents it.
    pub build_date: [u8; 8],
    /// $058 to $0FF: spaces.
    pub volume_padding: [u8; 0xA8],
    /// $100: the system type, `SEGA MEGA DRIVE ` or `SEGA GENESIS    `.
    pub system_type: [u8; 16],
    /// $110: the copyright line, `(C)SEGA 1993.AUG`.
    pub copyright: [u8; 16],
    /// $120: the title for Japan, ASCII or Shift JIS.
    pub domestic_title: [u8; 48],
    /// $150: the title for elsewhere.
    pub overseas_title: [u8; 48],
    /// $180: the serial, `GM G-6021  -00`: a type, a product number and a revision.
    pub serial: [u8; 14],
    /// $18E: a cartridge's checksum, which a disc does not use.
    pub checksum: u16,
    /// $190: the devices the game supports, a letter each.
    pub devices: [u8; 16],
    /// $1A0: a cartridge's ROM's first and last addresses.
    pub rom_range: [u8; 8],
    /// $1A8: a cartridge's RAM's first and last addresses.
    pub ram_range: [u8; 8],
    /// $1B0: a cartridge's extra memory, `RA` and its range, or spaces.
    pub extra_memory: [u8; 12],
    /// $1BC: the modem field.
    pub modem: [u8; 12],
    /// $1C8: notes, usually spaces.
    pub notes: [u8; 40],
    /// $1F0: the regions, as letters or as one hex digit.
    pub region: [u8; 3],
    /// $1F3: spaces, which some discs fill by spelling a region out, as in `EUROPE`.
    pub region_padding: [u8; 13],
}

/// The region whose security code a disc carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootRegion {
    /// Japan's, and Asia's.
    Japan,
    /// The Americas'.
    Americas,
    /// Europe's.
    Europe,
}

/// What the serial's first two letters say the disc is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SerialType {
    /// `GM`: a game.
    Game,
    /// `AI`: educational.
    Educational,
}

impl HeaderReader for SegaCdHeader {
    /// Reads the first sector of the disc's data track. It has to open with one of the two disc
    /// types the BIOS boots.
    ///
    /// The security code is looked for in the bytes after the header, up to $784, and the header
    /// reads without them.
    fn read(file: &[u8]) -> Option<Self> {
        let b = file.get(..LEN)?;
        if !(b.starts_with(b"SEGADISCSYSTEM  ") || b.starts_with(b"SEGABOOTDISC    ")) {
            return None;
        }
        let be16 = |at: usize| u16::from_be_bytes([b[at], b[at + 1]]);
        let be32 = |at: usize| u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        let boot_region = SECURITY_CODES
            .into_iter()
            .find_map(|(region, len, crc)| (crc32(file.get(LEN..LEN + len)?) == crc).then_some(region));
        Some(SegaCdHeader {
            boot_region,
            disc_type: b[..0x10].try_into().ok()?,
            volume_name: b[0x10..0x1B].try_into().ok()?,
            volume_name_end: b[0x1B],
            volume_version: be16(0x1C),
            volume_type: be16(0x1E),
            system_name: b[0x20..0x2B].try_into().ok()?,
            system_name_end: b[0x2B],
            system_version: be16(0x2C),
            reserved_2e: be16(0x2E),
            ip_address: be32(0x30),
            ip_size: be32(0x34),
            ip_entry: be32(0x38),
            ip_work_ram: be32(0x3C),
            sp_address: be32(0x40),
            sp_size: be32(0x44),
            sp_entry: be32(0x48),
            sp_work_ram: be32(0x4C),
            build_date: b[0x50..0x58].try_into().ok()?,
            volume_padding: b[0x58..0x100].try_into().ok()?,
            system_type: b[0x100..0x110].try_into().ok()?,
            copyright: b[0x110..0x120].try_into().ok()?,
            domestic_title: b[0x120..0x150].try_into().ok()?,
            overseas_title: b[0x150..0x180].try_into().ok()?,
            serial: b[0x180..0x18E].try_into().ok()?,
            checksum: be16(0x18E),
            devices: b[0x190..0x1A0].try_into().ok()?,
            rom_range: b[0x1A0..0x1A8].try_into().ok()?,
            ram_range: b[0x1A8..0x1B0].try_into().ok()?,
            extra_memory: b[0x1B0..0x1BC].try_into().ok()?,
            modem: b[0x1BC..0x1C8].try_into().ok()?,
            notes: b[0x1C8..0x1F0].try_into().ok()?,
            region: b[0x1F0..0x1F3].try_into().ok()?,
            region_padding: b[0x1F3..0x200].try_into().ok()?,
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(&self.disc_type);
        bytes.extend_from_slice(&self.volume_name);
        bytes.push(self.volume_name_end);
        bytes.extend_from_slice(&self.volume_version.to_be_bytes());
        bytes.extend_from_slice(&self.volume_type.to_be_bytes());
        bytes.extend_from_slice(&self.system_name);
        bytes.push(self.system_name_end);
        bytes.extend_from_slice(&self.system_version.to_be_bytes());
        bytes.extend_from_slice(&self.reserved_2e.to_be_bytes());
        for word in [
            self.ip_address,
            self.ip_size,
            self.ip_entry,
            self.ip_work_ram,
            self.sp_address,
            self.sp_size,
            self.sp_entry,
            self.sp_work_ram,
        ] {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        bytes.extend_from_slice(&self.build_date);
        bytes.extend_from_slice(&self.volume_padding);
        bytes.extend_from_slice(&self.system_type);
        bytes.extend_from_slice(&self.copyright);
        bytes.extend_from_slice(&self.domestic_title);
        bytes.extend_from_slice(&self.overseas_title);
        bytes.extend_from_slice(&self.serial);
        bytes.extend_from_slice(&self.checksum.to_be_bytes());
        bytes.extend_from_slice(&self.devices);
        bytes.extend_from_slice(&self.rom_range);
        bytes.extend_from_slice(&self.ram_range);
        bytes.extend_from_slice(&self.extra_memory);
        bytes.extend_from_slice(&self.modem);
        bytes.extend_from_slice(&self.notes);
        bytes.extend_from_slice(&self.region);
        bytes.extend_from_slice(&self.region_padding);
        bytes
    }
}

/// The CRC-32 of zlib and ares, reflected, over polynomial $04C11DB7.
fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, &byte| {
        (0..8).fold(
            crc ^ u32::from(byte),
            |crc, _| if crc & 1 == 1 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 },
        )
    })
}

/// The month a copyright line's three letters name, from 1.
fn month(letters: &[u8]) -> Option<u32> {
    const MONTHS: [&[u8; 3]; 12] =
        [b"JAN", b"FEB", b"MAR", b"APR", b"MAY", b"JUN", b"JUL", b"AUG", b"SEP", b"OCT", b"NOV", b"DEC"];
    let letters = letters.to_ascii_uppercase();
    MONTHS.iter().position(|name| name[..] == letters[..]).and_then(|at| u32::try_from(at + 1).ok())
}

impl SegaCdHeader {
    /// Whether $100 opens with `SEGA`, which is all the console checks of a cartridge's system
    /// type. Without it the bytes from $100 are not a cartridge header at all.
    #[must_use]
    pub fn has_cartridge_header(&self) -> bool {
        self.system_type.starts_with(b"SEGA")
    }

    /// The title for Japan, without the spaces and $00 that pad it, where every character is one
    /// Shift JIS writes in one byte: ASCII, with $5C a backslash and $7E a tilde, and halfwidth
    /// katakana. A title with a two-byte character is `None` here. The medium decodes it whole.
    #[must_use]
    pub fn domestic_title_text(&self) -> Option<String> {
        shift_jis(unpadded(&self.domestic_title, b" \0"))
    }

    /// The title for elsewhere, as ASCII.
    #[must_use]
    pub fn overseas_title_text(&self) -> Option<String> {
        ascii(unpadded(&self.overseas_title, b" \0"))
    }

    /// The region field, $1F0 to $1FF, as bits in the terms of the console's version register,
    /// read as a cartridge's is: see [`rom_id::headers::genesis::region_bits_in`].
    #[must_use]
    pub fn region_bits(&self) -> Option<u8> {
        let mut field = [0u8; 16];
        field[..3].copy_from_slice(&self.region);
        field[3..].copy_from_slice(&self.region_padding);
        rom_id::headers::genesis::region_bits_in(&field)
    }

    /// The maker in the copyright line, `SEGA` or a licensee's `T-50`, read as a cartridge's is:
    /// see [`rom_id::headers::genesis::maker_in`].
    #[must_use]
    pub fn maker_text(&self) -> Option<String> {
        rom_id::headers::genesis::maker_in(&self.copyright)
    }

    /// The year and month in the copyright line, `1993-08` for `1993.AUG`, where the line has them
    /// in their place.
    #[must_use]
    pub fn date_text(&self) -> Option<String> {
        let date = &self.copyright[8..];
        if !self.copyright[..3].eq_ignore_ascii_case(b"(C)") || date[4] != b'.' {
            return None;
        }
        let year = digits(&date[..4])?;
        Some(format!("{year:04}-{:02}", month(&date[5..])?))
    }

    /// What the serial's two letters say the disc is.
    #[must_use]
    pub fn serial_type(&self) -> Option<SerialType> {
        match &self.serial[..2] {
            b"GM" => Some(SerialType::Game),
            b"AI" => Some(SerialType::Educational),
            _ => None,
        }
    }

    /// The product number, $183 to $18A without the spaces at either end, where the hyphen at
    /// $18B that ends it is in its place. A serial that overruns its columns leaves it out.
    #[must_use]
    pub fn product_number_text(&self) -> Option<String> {
        if self.serial[0xB] != b'-' {
            return None;
        }
        ascii(self.serial[3..0xB].trim_ascii())
    }

    /// The two digits after the product number, where the hyphen before them is in its place.
    #[must_use]
    pub fn revision(&self) -> Option<u32> {
        (self.serial[0xB] == b'-').then(|| digits(&self.serial[0xC..])).flatten()
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::{BootRegion, SegaCdHeader, SerialType};
    use crate::headers::values::{decoded, slug, slug_set, unpadded};

    /// The console variants by their bit in the version register's terms, from bit 0.
    const REGIONS: [&str; 4] = ["domestic-ntsc", "domestic-pal", "overseas-ntsc", "overseas-pal"];

    /// The console variants the region field names, as the genesis page reads it, through
    /// [`SegaCdHeader::region_bits`]. `None` for a field the page does not read.
    fn regions(header: &SegaCdHeader) -> Option<Vec<&'static str>> {
        let bits = header.region_bits()?;
        Some(
            REGIONS
                .iter()
                .enumerate()
                .filter(|&(bit, _)| bits & (1 << bit) != 0)
                .map(|(_, &region)| region)
                .collect(),
        )
    }

    /// The device a letter at $190 names, by the genesis page's table.
    fn device(letter: u8) -> Option<&'static str> {
        Some(match letter {
            b'J' => "3-button-pad",
            b'6' => "6-button-pad",
            b'0' => "master-system-pad",
            b'A' => "analog-joystick",
            b'4' => "multitap",
            b'G' => "light-gun",
            b'L' => "activator",
            b'M' => "mouse",
            b'B' => "trackball",
            b'T' => "tablet",
            b'V' => "paddle",
            b'K' => "keyboard",
            b'R' => "rs-232",
            b'P' => "printer",
            b'C' => "cd-rom",
            b'F' => "floppy",
            _ => return None,
        })
    }

    /// The `sega-cd` medium a disc's first sector describes, keys 8 to 17 as the page defines them.
    ///
    /// Keys 8 to 16 come from the cartridge header, and are left out together where $100 does not
    /// open with `SEGA`. Each is left out where its field holds nothing the genesis page reads:
    /// a copyright line without `(C)`, a serial whose product number overruns its columns, a region
    /// field of letters it does not list. `domestic_title` is Shift JIS, decoded whole, and left
    /// out where its bytes are not well-formed; its characters of one byte read as
    /// [`SegaCdHeader::domestic_title_text`] reads them. `devices` is left out for Codemasters' `OJKRPTBVFCA`,
    /// which lists every letter whatever the game supports, as the genesis page asks. A device
    /// letter the page does not list is left out of the set.
    ///
    /// `boot_region` is the security code's, and is left out where the code is none ares knows.
    /// The disc keeps no save, so `save` is empty, and it has no clock.
    impl From<&SegaCdHeader> for Medium {
        fn from(header: &SegaCdHeader) -> Medium {
            let mut medium = Medium::new(slug("sega-cd")).save(vec![]);
            if header.has_cartridge_header() {
                let texts = [
                    (8, decoded(encoding_rs::SHIFT_JIS, unpadded(&header.domestic_title, b" \0"))),
                    (9, header.overseas_title_text()),
                    (10, header.maker_text()),
                    (11, header.date_text()),
                ];
                for (key, value) in texts {
                    if let Some(value) = value {
                        medium = medium.kind_key(key, value);
                    }
                }
                match header.serial_type() {
                    Some(SerialType::Game) => medium = medium.kind_key(12, "game"),
                    Some(SerialType::Educational) => medium = medium.kind_key(12, "educational"),
                    None => {}
                }
                if let Some(product_number) = header.product_number_text() {
                    medium = medium.kind_key(13, product_number);
                }
                if let Some(revision) = header.revision() {
                    medium = medium.kind_key(14, u64::from(revision));
                }
                if let Some(regions) = regions(header).and_then(slug_set) {
                    medium = medium.kind_key(15, regions);
                }
                let letters = unpadded(&header.devices, b" \0");
                if letters != b"OJKRPTBVFCA"
                    && let Some(devices) = slug_set(letters.iter().filter_map(|&letter| device(letter)))
                {
                    medium = medium.kind_key(16, devices);
                }
            }
            match header.boot_region {
                Some(BootRegion::Japan) => medium.kind_key(17, "japan"),
                Some(BootRegion::Americas) => medium.kind_key(17, "americas"),
                Some(BootRegion::Europe) => medium.kind_key(17, "europe"),
                None => medium,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// The CRC-32's table, for working one backwards.
    fn table() -> [u32; 256] {
        std::array::from_fn(|n| {
            (0..8).fold(
                u32::try_from(n).unwrap(),
                |c, _| if c & 1 == 1 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 },
            )
        })
    }

    /// `len` bytes of made-up code whose CRC-32 is `crc`: a pattern, then the four bytes that bring
    /// the CRC to it, found by running the CRC backwards. No real security code is in here.
    fn code_with_crc(len: usize, crc: u32) -> Vec<u8> {
        let table = table();
        let mut code: Vec<u8> = (0..len - 4).map(|i| u8::try_from(i * 7 % 251).unwrap()).collect();
        // The register after the pattern, before the final inversion.
        let mut state = !crc32(&code);
        // Each step's table index, from the last step back, by the top byte each entry is alone in.
        let mut want = !crc;
        let mut indexes = [0u8; 4];
        for index in indexes.iter_mut().rev() {
            let at = table.iter().position(|entry| entry >> 24 == want >> 24).unwrap();
            *index = u8::try_from(at).unwrap();
            want = (want ^ table[at]) << 8;
        }
        for index in indexes {
            let byte = u8::try_from(state & 0xFF).unwrap() ^ index;
            code.push(byte);
            state = (state >> 8) ^ table[usize::from(index)];
        }
        assert_eq!(crc32(&code), crc);
        code
    }

    /// A first sector with Sonic CD's volume header and this cartridge header's serial, devices
    /// and region, followed by a security code of `region`'s.
    pub(crate) fn sector(
        serial: &[u8; 14],
        devices: &[u8],
        region: &[u8],
        boot: Option<BootRegion>,
    ) -> Vec<u8> {
        let mut s = vec![b' '; 2048];
        s[..0x10].copy_from_slice(b"SEGADISCSYSTEM  ");
        s[0x10..0x1C].copy_from_slice(b"SEGAIPSAMP \0");
        s[0x1C..0x20].copy_from_slice(&[0x01, 0x00, 0x00, 0x01]);
        s[0x20..0x2C].copy_from_slice(b"SONICCD    \0");
        s[0x2C..0x50].fill(0);
        s[0x30..0x34].copy_from_slice(&0x800u32.to_be_bytes());
        s[0x34..0x38].copy_from_slice(&0x800u32.to_be_bytes());
        s[0x40..0x44].copy_from_slice(&0x1000u32.to_be_bytes());
        s[0x44..0x48].copy_from_slice(&0x7000u32.to_be_bytes());
        s[0x50..0x58].copy_from_slice(b"08061993");
        s[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        s[0x110..0x120].copy_from_slice(b"(C)SEGA 1993.AUG");
        s[0x120..0x135].copy_from_slice(b"SONIC THE HEDGEHOG-CD");
        s[0x150..0x165].copy_from_slice(b"SONIC THE HEDGEHOG-CD");
        s[0x180..0x18E].copy_from_slice(serial);
        s[0x18E..0x190].fill(0);
        s[0x190..0x190 + devices.len()].copy_from_slice(devices);
        s[0x1F0..0x1F0 + region.len()].copy_from_slice(region);
        if let Some(boot) = boot {
            let &(_, len, crc) = SECURITY_CODES.iter().find(|&&(r, _, _)| r == boot).unwrap();
            s[0x200..0x200 + len].copy_from_slice(&code_with_crc(len, crc));
        }
        s
    }

    #[test]
    fn the_sector_reads_its_fields() {
        let header: SegaCdHeader = read_back(&sector(b"GM G-6021  -00", b"J", b"J", Some(BootRegion::Japan)));
        assert_eq!(&header.volume_name, b"SEGAIPSAMP ");
        assert_eq!((header.volume_version, header.volume_type), (0x0100, 0x0001));
        assert_eq!((header.ip_address, header.ip_size, header.sp_size), (0x800, 0x800, 0x7000));
        assert_eq!(&header.build_date, b"08061993");
        assert_eq!(
            (header.maker_text().as_deref(), header.date_text().as_deref()),
            (Some("SEGA"), Some("1993-08"))
        );
        assert_eq!(header.domestic_title_text().as_deref(), Some("SONIC THE HEDGEHOG-CD"));
        assert_eq!(header.serial_type(), Some(SerialType::Game));
        assert_eq!((header.product_number_text().as_deref(), header.revision()), (Some("G-6021"), Some(0)));
        assert_eq!(header.boot_region, Some(BootRegion::Japan));
    }

    #[test]
    fn the_security_code_says_which_bios_boots_the_disc() {
        for region in [BootRegion::Japan, BootRegion::Americas, BootRegion::Europe] {
            let header: SegaCdHeader = read_back(&sector(b"GM MK-4407 -00", b"J", b"U", Some(region)));
            assert_eq!(header.boot_region, Some(region));
        }
        let unknown: SegaCdHeader = read_back(&sector(b"GM MK-4407 -00", b"J", b"U", None));
        assert_eq!(unknown.boot_region, None);
        let cut: SegaCdHeader =
            read_back(&sector(b"GM MK-4407 -00", b"J", b"U", Some(BootRegion::Americas))[..0x700]);
        assert_eq!(cut.boot_region, None, "the code runs past what was read");
    }

    #[test]
    fn a_copyright_line_or_serial_out_of_place_says_nothing() {
        let mut bytes = sector(b"GM TMM-00000-0", b"J", b"U", None);
        bytes[0x110..0x120].copy_from_slice(b"(C)T-145 1993.MA");
        let header: SegaCdHeader = read_back(&bytes);
        assert_eq!((header.maker_text().as_deref(), header.date_text()), (Some("T-145"), None));
        assert_eq!((header.product_number_text(), header.revision()), (None, None), "the serial overruns");
        bytes[0x110..0x120].copy_from_slice(b"SEGA 1993.AUG   ");
        assert_eq!(read_back::<SegaCdHeader>(&bytes).maker_text(), None);
    }

    #[test]
    fn a_region_field_reads_as_a_cartridges_does() {
        // The genesis page's rule, which `rom_id::headers::genesis::region_bits_in` keeps for both
        // kinds: padding before a word, capitals only, and no abbreviations.
        for field in [
            &b" USA"[..],
            b"JAPAN",
            b"Japan",
            b"jue",
            b"a",
            b"JAP",
            b"EUR",
            b"EUROPE  1993",
            b"\0\0J",
            b"JUE",
        ] {
            let header: SegaCdHeader = read_back(&sector(b"AI T-93175 -01", b"J", field, None));
            let mut cartridge = [b' '; 16];
            cartridge[..field.len()].copy_from_slice(field);
            let bits = rom_id::headers::genesis::region_bits_in(&cartridge);
            assert_eq!(header.region_bits(), bits, "{}", String::from_utf8_lossy(field));
        }
        let header: SegaCdHeader = read_back(&sector(b"AI T-93175 -01", b"J", b"JUE", None));
        assert_eq!(header.region_bits(), Some(0b1101));
    }

    #[test]
    fn what_is_not_a_boot_sector_is_not_read() {
        let mut bytes = sector(b"GM MK-4407 -00", b"J", b"U", None);
        bytes[..0x10].copy_from_slice(b"SEGADATADISC    ");
        assert_eq!(SegaCdHeader::read(&bytes), None, "a data disc the BIOS does not boot");
        assert_eq!(
            SegaCdHeader::read(&sector(b"GM MK-4407 -00", b"J", b"U", None)[..0x1FF]),
            None,
            "too short"
        );
        let mut boot = sector(b"GM MK-4407 -00", b"J", b"U", None);
        boot[..0x10].copy_from_slice(b"SEGABOOTDISC    ");
        assert!(SegaCdHeader::read(&boot).is_some());
    }

    #[test]
    fn any_sector_read_gives_its_bytes_back() {
        round_trips::<SegaCdHeader>(200, |noise: &mut Noise| {
            let len = LEN + usize::from(noise.byte()) * 8;
            let mut file = noise.bytes(len);
            file[..0x10].copy_from_slice(if noise.byte() & 1 == 0 {
                b"SEGADISCSYSTEM  "
            } else {
                b"SEGABOOTDISC    "
            });
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::sector;
        use crate::headers::sega_cd::{BootRegion, SegaCdHeader};
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(sector: &[u8]) -> Medium {
            let header: SegaCdHeader = read_back(sector);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn an_american_disc_gives_the_pages_example_and_its_header() {
            let disc = sector(b"GM MK-4407 -00", b"JC", b"U", Some(BootRegion::Americas));
            let expected = Medium::new(slug("sega-cd"))
                .save(vec![])
                .kind_key(8, "SONIC THE HEDGEHOG-CD")
                .kind_key(9, "SONIC THE HEDGEHOG-CD")
                .kind_key(10, "SEGA")
                .kind_key(11, "1993-08")
                .kind_key(12, "game")
                .kind_key(13, "MK-4407")
                .kind_key(14, 0u64)
                .kind_key(15, vec!["overseas-ntsc"])
                .kind_key(16, vec!["3-button-pad", "cd-rom"])
                .kind_key(17, "americas");
            assert_eq!(medium(&disc), expected);
        }

        #[test]
        fn a_region_field_is_letters_a_hex_digit_or_spelled_out() {
            let regions = |field: &[u8]| {
                medium(&sector(b"AI T-93175 -01", b"J", field, None)).kind_keys.get(&15).cloned()
            };
            assert_eq!(regions(b"JUE"), Some(vec!["domestic-ntsc", "overseas-ntsc", "overseas-pal"].into()));
            assert_eq!(regions(b"K"), Some(vec!["domestic-ntsc"].into()));
            assert_eq!(regions(b"E"), Some(vec!["overseas-pal"].into()), "E is the letter");
            assert_eq!(regions(b"4"), Some(vec!["overseas-ntsc"].into()));
            assert_eq!(regions(b"A"), Some(vec!["domestic-pal", "overseas-pal"].into()), "A is a hex digit");
            assert_eq!(
                regions(b"F"),
                Some(vec!["domestic-ntsc", "domestic-pal", "overseas-ntsc", "overseas-pal"].into())
            );
            assert_eq!(regions(b"EUROPE"), Some(vec!["overseas-pal"].into()));
            assert_eq!(regions(b"USA"), Some(vec!["overseas-ntsc"].into()));
            assert_eq!(regions(b"JX"), None, "a letter the page does not list");
            assert_eq!(regions(b"   "), None);
        }

        #[test]
        fn a_region_field_gives_its_variants_as_a_cartridges_does() {
            assert_eq!(regions_of(b" USA"), Some(vec!["overseas-ntsc"].into()));
            assert_eq!(regions_of(b"Japan"), None);
            assert_eq!(regions_of(b"EUR"), None);
        }

        fn regions_of(field: &[u8]) -> Option<one_saves::dcbor::CBOR> {
            medium(&sector(b"AI T-93175 -01", b"J", field, None)).kind_keys.get(&15).cloned()
        }

        #[test]
        fn a_domestic_title_in_shift_jis_is_decoded_whole() {
            // "テスト", built here, then a halfwidth "ｱ" and the padding.
            let mut disc = sector(b"GM MK-4407 -00", b"J", b"J", None);
            disc[0x120..0x150].fill(b' ');
            disc[0x120..0x127].copy_from_slice(b"\x83\x65\x83\x58\x83\x67\xB1");
            let header: SegaCdHeader = read_back(&disc);
            assert_eq!(header.domestic_title_text(), None, "the accessor reads one byte a character");
            assert_eq!(medium(&disc).kind_keys.get(&8), Some(&"テストｱ".into()));
            // A lead byte cut off leaves the title out, never half of it.
            disc[0x126] = 0x83;
            assert_eq!(medium(&disc).kind_keys.get(&8), None);
        }

        #[test]
        fn codemasters_every_letter_leaves_devices_out() {
            let disc = sector(b"GM T-120096-00", b"OJKRPTBVFCA", b"E", Some(BootRegion::Europe));
            let codemasters = medium(&disc);
            assert_eq!(codemasters.kind_keys.get(&16), None);
            assert_eq!(codemasters.kind_keys.get(&17), Some(&"europe".into()));
            let unknown = medium(&sector(b"GM T-120096-00", b"DJ6", b"E", None));
            assert_eq!(unknown.kind_keys.get(&16), Some(&vec!["3-button-pad", "6-button-pad"].into()));
            assert_eq!(unknown.kind_keys.get(&12), Some(&"game".into()));
        }

        #[test]
        fn without_a_cartridge_header_only_the_boot_region_is_left() {
            let mut disc = sector(b"GM MK-4407 -00", b"J", b"U", Some(BootRegion::Japan));
            disc[0x100..0x200].fill(0);
            let expected = Medium::new(slug("sega-cd")).save(vec![]).kind_key(17, "japan");
            assert_eq!(medium(&disc), expected);
        }
    }
}
