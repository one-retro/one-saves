//! Saturn: the system ID in the first 256 bytes of the disc, and the
//! [`saturn`](https://docs.1retro.com/specifications/media/saturn/) medium it describes.
//!
//! A Saturn disc opens its first track with IP.BIN, the initial program, and the system ID is its
//! first 256 bytes: the maker, the product number, the version and date, the disc's place in its
//! set, the areas it may be sold in, the peripherals it supports and the game's name. Every text
//! field is ASCII padded with spaces, and every number is big-endian, as the SH-2 reads it.
//!
//! Sega's [Disc Format Standards][standards] define every field, and technical note [STN-31][stn]
//! the area symbols it abolished.
//!
//! [standards]: https://www.infochunk.com/saturn/segahtml_en/prgg/sofg/disc/hon/p04_10.htm
//! [stn]: https://www.infochunk.com/saturn/segahtml_en/info/hon/stn31.htm

use super::HeaderReader;
use super::values::{ascii, date, disc_of, unpadded};

/// The hardware identifier every Saturn disc opens with.
const HARDWARE_ID: &[u8; 16] = b"SEGA SEGASATURN ";
/// The system ID's length.
const LEN: usize = 0x100;

/// A Saturn disc's system ID, all 256 bytes of it.
///
/// Bytes $00 to $0F are always the hardware identifier, `SEGA SEGASATURN `, so they are not kept:
/// [`read`](HeaderReader::read) takes nothing else and [`to_bytes`](HeaderReader::to_bytes)
/// writes them back.
///
/// ```
/// use disc_id::headers::{HeaderReader, saturn::SaturnSystemId};
///
/// let mut disc = vec![b' '; 2048];
/// disc[..16].copy_from_slice(b"SEGA SEGASATURN ");
/// disc[0x38..0x3E].copy_from_slice(b"CD-1/2");
/// let id = SaturnSystemId::read(&disc).unwrap();
/// assert_eq!(id.disc(), Some((1, 2)));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaturnSystemId {
    /// $10: the maker ID, `SEGA ENTERPRISES`, or a licensee's `SEGA TP T-999`.
    pub maker_id: [u8; 16],
    /// $20: the product number: `GS-9099`, `T-99901G`.
    pub product_number: [u8; 10],
    /// $2A: the version, a `V`, a digit, a point and three digits: `V1.000` for a release.
    pub version: [u8; 6],
    /// $30: the date the master was made, `YYYYMMDD`.
    pub release_date: [u8; 8],
    /// $38: the device information, `CD-n/m` for the disc's place in its set.
    pub device_info: [u8; 8],
    /// $40: the area symbols, one letter for each area the disc may be sold in.
    pub areas: [u8; 10],
    /// $4A: spaces.
    pub area_padding: [u8; 6],
    /// $50: the peripheral symbols, one letter for each peripheral the disc supports.
    pub peripherals: [u8; 16],
    /// $60: the game's name, which can hold a name for each area: `J:TITLE1  U:TITLE2`.
    pub title: [u8; 112],
    /// $D0: reserved, $00.
    pub reserved_d0: [u8; 16],
    /// $E0: the initial program's size in bytes, $1000 to $8000.
    pub ip_size: u32,
    /// $E4: reserved, $00.
    pub reserved_e4: u32,
    /// $E8: the master SH-2's stack pointer, or 0 for the default.
    pub master_stack: u32,
    /// $EC: the slave SH-2's stack pointer, or 0 for the default.
    pub slave_stack: u32,
    /// $F0: where the first file read goes in work RAM, or 0 for none.
    pub first_read_address: u32,
    /// $F4: the first file read's size.
    pub first_read_size: u32,
    /// $F8: reserved, $00.
    pub reserved_f8: [u8; 8],
}

impl HeaderReader for SaturnSystemId {
    /// Reads the system ID at the start of the disc's user data. It has to open with the hardware
    /// identifier.
    fn read(file: &[u8]) -> Option<Self> {
        let b = file.get(..LEN)?;
        if b[..0x10] != HARDWARE_ID[..] {
            return None;
        }
        let be = |at: usize| u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        Some(SaturnSystemId {
            maker_id: b[0x10..0x20].try_into().ok()?,
            product_number: b[0x20..0x2A].try_into().ok()?,
            version: b[0x2A..0x30].try_into().ok()?,
            release_date: b[0x30..0x38].try_into().ok()?,
            device_info: b[0x38..0x40].try_into().ok()?,
            areas: b[0x40..0x4A].try_into().ok()?,
            area_padding: b[0x4A..0x50].try_into().ok()?,
            peripherals: b[0x50..0x60].try_into().ok()?,
            title: b[0x60..0xD0].try_into().ok()?,
            reserved_d0: b[0xD0..0xE0].try_into().ok()?,
            ip_size: be(0xE0),
            reserved_e4: be(0xE4),
            master_stack: be(0xE8),
            slave_stack: be(0xEC),
            first_read_address: be(0xF0),
            first_read_size: be(0xF4),
            reserved_f8: b[0xF8..0x100].try_into().ok()?,
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(HARDWARE_ID);
        bytes.extend_from_slice(&self.maker_id);
        bytes.extend_from_slice(&self.product_number);
        bytes.extend_from_slice(&self.version);
        bytes.extend_from_slice(&self.release_date);
        bytes.extend_from_slice(&self.device_info);
        bytes.extend_from_slice(&self.areas);
        bytes.extend_from_slice(&self.area_padding);
        bytes.extend_from_slice(&self.peripherals);
        bytes.extend_from_slice(&self.title);
        bytes.extend_from_slice(&self.reserved_d0);
        for word in [
            self.ip_size,
            self.reserved_e4,
            self.master_stack,
            self.slave_stack,
            self.first_read_address,
            self.first_read_size,
        ] {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        bytes.extend_from_slice(&self.reserved_f8);
        bytes
    }
}

/// A text field without the spaces that pad it, and `None` for one that is only padding or holds
/// a byte that is not printable ASCII.
fn text(bytes: &[u8]) -> Option<String> {
    ascii(unpadded(bytes, b" \0"))
}

impl SaturnSystemId {
    /// The maker ID as text.
    #[must_use]
    pub fn maker_text(&self) -> Option<String> {
        text(&self.maker_id)
    }

    /// The product number as text.
    #[must_use]
    pub fn product_number_text(&self) -> Option<String> {
        text(&self.product_number)
    }

    /// The version as text, as written.
    #[must_use]
    pub fn version_text(&self) -> Option<String> {
        text(&self.version)
    }

    /// The release date as the format writes a full date, `1994-11-22`, where it is one.
    #[must_use]
    pub fn date_text(&self) -> Option<String> {
        date(self.release_date)
    }

    /// The game's name, area prefixes and all.
    #[must_use]
    pub fn title_text(&self) -> Option<String> {
        text(&self.title)
    }

    /// The disc's number and how many the set has, from `CD-n/m`.
    #[must_use]
    pub fn disc(&self) -> Option<(u32, u32)> {
        disc_of(unpadded(&self.device_info, b" \0").strip_prefix(b"CD-")?)
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::SaturnSystemId;
    use crate::headers::values::{slug, slug_set};

    /// The area a symbol at $40 names, by Sega's table and STN-31's four abolished ones.
    fn area(symbol: u8) -> Option<&'static str> {
        Some(match symbol {
            b'J' => "japan",
            b'T' => "asia-ntsc",
            b'U' => "north-america",
            b'E' => "europe",
            b'K' => "korea",
            b'B' => "brazil",
            b'A' => "asia-pal",
            b'L' => "latin-america-pal",
            _ => return None,
        })
    }

    /// The peripheral a symbol at $50 names, by Sega's table.
    fn peripheral(symbol: u8) -> Option<&'static str> {
        Some(match symbol {
            b'A' => "mission-stick",
            b'C' => "link-cable",
            b'D' => "modem",
            b'E' => "multi-controller",
            b'F' => "floppy",
            b'G' => "gun",
            b'J' => "pad",
            b'K' => "keyboard",
            b'M' => "mouse",
            b'P' => "mpeg",
            b'R' => "data-cartridge",
            b'S' => "steering",
            b'T' => "multi-terminal",
            b'W' => "ram-cartridge",
            b'X' => "xband",
            _ => return None,
        })
    }

    /// The `saturn` medium a system ID describes, keys 8 to 16 as the page defines them.
    ///
    /// Each text field is left out where it holds only padding, or a byte that is not printable
    /// ASCII. `date` is left out where it is not a real date, and `disc` and `discs` where the
    /// device information is not `CD-n/m` with `n` within `m`. A symbol neither table lists is left
    /// out of `areas` and `peripherals`.
    ///
    /// The disc keeps no save, so `save` is empty. The clock is the console's, and `clock` is
    /// absent.
    impl From<&SaturnSystemId> for Medium {
        fn from(id: &SaturnSystemId) -> Medium {
            let mut medium = Medium::new(slug("saturn")).save(vec![]);
            let texts = [
                (8, id.title_text()),
                (9, id.maker_text()),
                (10, id.product_number_text()),
                (11, id.version_text()),
                (12, id.date_text()),
            ];
            for (key, value) in texts {
                if let Some(value) = value {
                    medium = medium.kind_key(key, value);
                }
            }
            if let Some((disc, discs)) = id.disc() {
                medium = medium.kind_key(13, u64::from(disc)).kind_key(14, u64::from(discs));
            }
            if let Some(areas) = slug_set(id.areas.iter().filter_map(|&symbol| area(symbol))) {
                medium = medium.kind_key(15, areas);
            }
            if let Some(peripherals) =
                slug_set(id.peripherals.iter().filter_map(|&symbol| peripheral(symbol)))
            {
                medium = medium.kind_key(16, peripherals);
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A sector holding the page's example: a licensee's first disc of two, for North America,
    /// played with a pad.
    pub(crate) fn example() -> Vec<u8> {
        let mut disc = vec![b' '; 2048];
        disc[..0x10].copy_from_slice(HARDWARE_ID);
        disc[0x10..0x1C].copy_from_slice(b"SEGA TP T-99");
        disc[0x20..0x28].copy_from_slice(b"T-99901G");
        disc[0x2A..0x30].copy_from_slice(b"V1.000");
        disc[0x30..0x38].copy_from_slice(b"19961122");
        disc[0x38..0x3E].copy_from_slice(b"CD-1/2");
        disc[0x40] = b'U';
        disc[0x50] = b'J';
        disc[0xD0..0x100].fill(0);
        disc[0xE0..0xE4].copy_from_slice(&0x1800u32.to_be_bytes());
        disc[0xF0..0xF4].copy_from_slice(&0x0600_4000u32.to_be_bytes());
        disc
    }

    #[test]
    fn the_system_id_reads_its_fields() {
        let id: SaturnSystemId = read_back(&example());
        assert_eq!(id.maker_text().as_deref(), Some("SEGA TP T-99"));
        assert_eq!(id.product_number_text().as_deref(), Some("T-99901G"));
        assert_eq!(
            (id.version_text().as_deref(), id.date_text().as_deref()),
            (Some("V1.000"), Some("1996-11-22"))
        );
        assert_eq!(id.disc(), Some((1, 2)));
        assert_eq!((id.ip_size, id.first_read_address), (0x1800, 0x0600_4000));
        assert_eq!(id.title_text(), None, "a name of spaces is no name");
    }

    #[test]
    fn a_set_names_its_discs_or_nothing() {
        let mut bytes = example();
        bytes[0x38..0x40].copy_from_slice(b"CD-3/2  ");
        assert_eq!(read_back::<SaturnSystemId>(&bytes).disc(), None);
        bytes[0x38..0x40].copy_from_slice(b"1/1     ");
        assert_eq!(read_back::<SaturnSystemId>(&bytes).disc(), None);
    }

    #[test]
    fn what_is_not_a_system_id_is_not_read() {
        let mut bytes = example();
        bytes[0x0E] = b'M';
        assert_eq!(SaturnSystemId::read(&bytes), None, "the hardware identifier is a Saturn's");
        // A Dreamcast's IP.BIN opens the same way, with another name.
        bytes[..0x10].copy_from_slice(b"SEGA SEGAKATANA ");
        assert_eq!(SaturnSystemId::read(&bytes), None);
        assert_eq!(SaturnSystemId::read(&example()[..0xFF]), None, "too short");
    }

    #[test]
    fn any_system_id_read_gives_its_bytes_back() {
        round_trips::<SaturnSystemId>(200, |noise: &mut Noise| {
            let len = LEN + usize::from(noise.byte());
            let mut file = noise.bytes(len);
            file[..0x10].copy_from_slice(HARDWARE_ID);
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::example;
        use crate::headers::saturn::SaturnSystemId;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(disc: &[u8]) -> Medium {
            let id: SaturnSystemId = read_back(disc);
            let medium = Medium::from(&id);
            conforms(&medium);
            medium
        }

        #[test]
        fn the_pages_example_reads_as_the_page_gives_it() {
            let expected = Medium::new(slug("saturn"))
                .save(vec![])
                .kind_key(9, "SEGA TP T-99")
                .kind_key(10, "T-99901G")
                .kind_key(11, "V1.000")
                .kind_key(12, "1996-11-22")
                .kind_key(13, 1u64)
                .kind_key(14, 2u64)
                .kind_key(15, vec!["north-america"])
                .kind_key(16, vec!["pad"]);
            assert_eq!(medium(&example()), expected);
        }

        #[test]
        fn every_symbol_and_the_abolished_ones_keep_their_own_values() {
            let mut disc = example();
            disc[0x40..0x4A].copy_from_slice(b"JTUEKBAL? ");
            disc[0x50..0x60].copy_from_slice(b"ACDEFGJKMPRSTWXZ");
            disc[0x60..0x75].copy_from_slice(b"J:NIGHTS  U:NiGHTS   ");
            let saturn = medium(&disc);
            let areas = vec![
                "asia-ntsc",
                "asia-pal",
                "brazil",
                "europe",
                "japan",
                "korea",
                "latin-america-pal",
                "north-america",
            ];
            assert_eq!(saturn.kind_keys.get(&15), Some(&areas.into()));
            let peripherals = vec![
                "data-cartridge",
                "floppy",
                "gun",
                "keyboard",
                "link-cable",
                "mission-stick",
                "modem",
                "mouse",
                "mpeg",
                "multi-controller",
                "multi-terminal",
                "pad",
                "ram-cartridge",
                "steering",
                "xband",
            ];
            assert_eq!(saturn.kind_keys.get(&16), Some(&peripherals.into()));
            assert_eq!(saturn.kind_keys.get(&8), Some(&"J:NIGHTS  U:NiGHTS".into()));
        }

        #[test]
        fn fields_that_say_nothing_are_left_out() {
            let mut disc = example();
            disc[0x10..0x60].fill(b' ');
            assert_eq!(medium(&disc), Medium::new(slug("saturn")).save(vec![]));
        }
    }
}
