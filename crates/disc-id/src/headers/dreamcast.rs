//! Dreamcast: the first 256 bytes of IP.BIN, which describe the disc, and the
//! [`dreamcast`](https://docs.1retro.com/specifications/media/dreamcast/) medium they describe.
//!
//! A Dreamcast disc opens the system area of its first data track with IP.BIN, and a GD-ROM
//! repeats it at the start of its high-density area, which is what the console boots. Its first
//! 256 bytes name the product, its version and date, the disc's place in its set, the areas it may
//! be sold in, and a 28-bit field of what the game requires of a controller and what it supports.
//! Every field is ASCII padded with spaces.
//!
//! [Marcus Comstedt](http://mc.pp.se/dc/ip0000.bin.html) documents every field, and the CRC.

use super::HeaderReader;
use super::values::{ascii, date, disc_of, unpadded};

/// The hardware ID every Dreamcast disc opens with.
const HARDWARE_ID: &[u8; 16] = b"SEGA SEGAKATANA ";
/// The meta's length.
const LEN: usize = 0x100;

/// The first 256 bytes of a Dreamcast disc's IP.BIN.
///
/// Bytes $00 to $0F are always the hardware ID, `SEGA SEGAKATANA `, so they are not kept:
/// [`read`](HeaderReader::read) takes nothing else and [`to_bytes`](HeaderReader::to_bytes)
/// writes them back.
///
/// ```
/// use disc_id::headers::{HeaderReader, dreamcast::IpBin};
///
/// let mut track = vec![b' '; 2048];
/// track[..16].copy_from_slice(b"SEGA SEGAKATANA ");
/// track[0x20..0x2E].copy_from_slice(b"0000 GD-ROM1/1");
/// track[0x38..0x3F].copy_from_slice(b"0151000");
/// let ip = IpBin::read(&track).unwrap();
/// assert_eq!((ip.disc(), ip.peripherals()), (Some((1, 1)), Some(0x0015_1000)));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IpBin {
    /// $10: the maker ID, `SEGA ENTERPRISES` on every disc.
    pub maker_id: [u8; 16],
    /// $20: the CRC of the product number and version, four hex digits: see
    /// [`crc_matches`](IpBin::crc_matches).
    pub crc: [u8; 4],
    /// $24: the medium, ` GD-ROM` after a space on a GD-ROM.
    pub media: [u8; 7],
    /// $2B: the disc's place in its set, `n/m`, padded with spaces.
    pub disc: [u8; 5],
    /// $30: the area symbols, `J`, `U` and `E` in the first three places, or spaces.
    pub areas: [u8; 8],
    /// $38: the peripherals, seven hex digits of a 28-bit field, then a space.
    pub peripherals: [u8; 8],
    /// $40: the product number: `HDR-0001`, `MK-51000`, `T-36803N`.
    pub product_number: [u8; 10],
    /// $4A: the product version: `V1.000`.
    pub version: [u8; 6],
    /// $50: the release date, `YYYYMMDD`, then spaces.
    pub release_date: [u8; 16],
    /// $60: the file the console boots, usually `1ST_READ.BIN`.
    pub boot_file: [u8; 16],
    /// $70: the company that produced the disc, in its own words.
    pub company: [u8; 16],
    /// $80: the software's name.
    pub title: [u8; 128],
}

impl HeaderReader for IpBin {
    /// Reads IP.BIN at the start of the data track's user data. It has to open with the hardware
    /// ID.
    fn read(file: &[u8]) -> Option<Self> {
        let b = file.get(..LEN)?;
        if b[..0x10] != HARDWARE_ID[..] {
            return None;
        }
        Some(IpBin {
            maker_id: b[0x10..0x20].try_into().ok()?,
            crc: b[0x20..0x24].try_into().ok()?,
            media: b[0x24..0x2B].try_into().ok()?,
            disc: b[0x2B..0x30].try_into().ok()?,
            areas: b[0x30..0x38].try_into().ok()?,
            peripherals: b[0x38..0x40].try_into().ok()?,
            product_number: b[0x40..0x4A].try_into().ok()?,
            version: b[0x4A..0x50].try_into().ok()?,
            release_date: b[0x50..0x60].try_into().ok()?,
            boot_file: b[0x60..0x70].try_into().ok()?,
            company: b[0x70..0x80].try_into().ok()?,
            title: b[0x80..0x100].try_into().ok()?,
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(HARDWARE_ID);
        bytes.extend_from_slice(&self.maker_id);
        bytes.extend_from_slice(&self.crc);
        bytes.extend_from_slice(&self.media);
        bytes.extend_from_slice(&self.disc);
        bytes.extend_from_slice(&self.areas);
        bytes.extend_from_slice(&self.peripherals);
        bytes.extend_from_slice(&self.product_number);
        bytes.extend_from_slice(&self.version);
        bytes.extend_from_slice(&self.release_date);
        bytes.extend_from_slice(&self.boot_file);
        bytes.extend_from_slice(&self.company);
        bytes.extend_from_slice(&self.title);
        bytes
    }
}

/// A text field without the spaces that pad it, and `None` for one that is only padding or holds
/// a byte that is not printable ASCII.
fn text(bytes: &[u8]) -> Option<String> {
    ascii(unpadded(bytes, b" \0"))
}

impl IpBin {
    /// The software's name.
    #[must_use]
    pub fn title_text(&self) -> Option<String> {
        text(&self.title)
    }

    /// The company name, in its own words.
    #[must_use]
    pub fn company_text(&self) -> Option<String> {
        text(&self.company)
    }

    /// The product number.
    #[must_use]
    pub fn product_number_text(&self) -> Option<String> {
        text(&self.product_number)
    }

    /// The product version, as written.
    #[must_use]
    pub fn version_text(&self) -> Option<String> {
        text(&self.version)
    }

    /// The release date as the format writes a full date, `1999-09-09`, where it is one.
    #[must_use]
    pub fn date_text(&self) -> Option<String> {
        date(self.release_date[..8].try_into().ok()?)
    }

    /// The disc's number and how many the set has, from `n/m` at $2B.
    #[must_use]
    pub fn disc(&self) -> Option<(u32, u32)> {
        disc_of(unpadded(&self.disc, b" \0"))
    }

    /// The 28-bit peripherals field, where its seven hex digits are all there.
    #[must_use]
    pub fn peripherals(&self) -> Option<u32> {
        let digits = std::str::from_utf8(&self.peripherals[..7]).ok()?;
        if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(digits, 16).ok()
    }

    /// The CRC the header's $20 should hold: CRC-16/CCITT from $FFFF over the product number and
    /// the version, as Marcus Comstedt gives it.
    #[must_use]
    pub fn computed_crc(&self) -> u16 {
        self.product_number.iter().chain(&self.version).fold(0xFFFF, |crc, &byte| {
            (0..8).fold(crc ^ (u16::from(byte) << 8), |crc, _| {
                if crc & 0x8000 == 0 { crc << 1 } else { (crc << 1) ^ 0x1021 }
            })
        })
    }

    /// Whether $20 holds the CRC of the product number and the version, in four hex digits.
    #[must_use]
    pub fn crc_matches(&self) -> bool {
        std::str::from_utf8(&self.crc)
            .ok()
            .filter(|digits| digits.bytes().all(|digit| digit.is_ascii_hexdigit()))
            .and_then(|digits| u16::from_str_radix(digits, 16).ok())
            == Some(self.computed_crc())
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::IpBin;
    use crate::headers::values::{slug, slug_set};

    /// The expansion units a bit from 8 to 11 names.
    const EXPANSIONS: [(u32, &str); 4] =
        [(8, "other"), (9, "vibration-pack"), (10, "microphone"), (11, "memory-card")];
    /// What a controller must have, by a bit from 12 to 24.
    const CONTROLS: [(u32, &str); 13] = [
        (12, "start-a-b-direction"),
        (13, "c-button"),
        (14, "d-button"),
        (15, "x-button"),
        (16, "y-button"),
        (17, "z-button"),
        (18, "expanded-direction"),
        (19, "analog-r"),
        (20, "analog-l"),
        (21, "analog-horizontal"),
        (22, "analog-vertical"),
        (23, "expanded-analog-horizontal"),
        (24, "expanded-analog-vertical"),
    ];
    /// The optional peripherals a bit from 25 to 27 names.
    const PERIPHERALS: [(u32, &str); 3] = [(25, "gun"), (26, "keyboard"), (27, "mouse")];

    /// The set of the slugs whose bits `field` has.
    fn bits(field: u32, names: &[(u32, &'static str)]) -> Option<one_saves::dcbor::CBOR> {
        slug_set(names.iter().filter(|(bit, _)| field & (1 << bit) != 0).map(|&(_, name)| name))
    }

    /// The `dreamcast` medium IP.BIN describes, keys 8 to 20 as the page defines them.
    ///
    /// Each text field is left out where it holds only padding, or a byte that is not printable
    /// ASCII, and `date` where it is not a real date. `disc` and `discs` are left out where $2B is
    /// not `n/m` with `n` within `m`. Where $38 is seven hex digits, `windows_ce` and `vga` are
    /// written, `true` or `false`, and each group of bits is a set, left out where it is empty; a
    /// bit the page does not list is left out. Where $38 is anything else, keys 16 to 20 are all
    /// left out.
    ///
    /// The disc keeps no save, so `save` is empty, and it has no clock.
    impl From<&IpBin> for Medium {
        fn from(ip: &IpBin) -> Medium {
            let mut medium = Medium::new(slug("dreamcast")).save(vec![]);
            let texts = [
                (8, ip.title_text()),
                (9, ip.company_text()),
                (10, ip.product_number_text()),
                (11, ip.version_text()),
                (12, ip.date_text()),
            ];
            for (key, value) in texts {
                if let Some(value) = value {
                    medium = medium.kind_key(key, value);
                }
            }
            if let Some((disc, discs)) = ip.disc() {
                medium = medium.kind_key(13, u64::from(disc)).kind_key(14, u64::from(discs));
            }
            let areas = [(0, b'J', "japan"), (1, b'U', "usa"), (2, b'E', "europe")];
            if let Some(areas) = slug_set(
                areas.into_iter().filter(|&(at, symbol, _)| ip.areas[at] == symbol).map(|(_, _, area)| area),
            ) {
                medium = medium.kind_key(15, areas);
            }
            if let Some(field) = ip.peripherals() {
                medium = medium.kind_key(16, field & 1 != 0).kind_key(17, field & (1 << 4) != 0);
                for (key, names) in [(18, &EXPANSIONS[..]), (19, &CONTROLS[..]), (20, &PERIPHERALS[..])] {
                    if let Some(set) = bits(field, names) {
                        medium = medium.kind_key(key, set);
                    }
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

    /// The page's example: a single disc for the United States and Europe, needing an analog
    /// stick, supporting the VMU and the Puru Puru Pack and the VGA box, without Windows CE.
    pub(crate) fn example() -> Vec<u8> {
        let mut track = vec![b' '; 2048];
        track[..0x10].copy_from_slice(HARDWARE_ID);
        track[0x10..0x20].copy_from_slice(b"SEGA ENTERPRISES");
        track[0x20..0x2E].copy_from_slice(b"0000 GD-ROM1/1");
        track[0x31..0x33].copy_from_slice(b"UE");
        // Bits 4, 9, 11, 12, 21 and 22.
        track[0x38..0x3F].copy_from_slice(b"0601A10");
        track[0x40..0x48].copy_from_slice(b"MK-51000");
        track[0x4A..0x50].copy_from_slice(b"V1.000");
        track[0x50..0x58].copy_from_slice(b"19990909");
        track[0x60..0x6C].copy_from_slice(b"1ST_READ.BIN");
        track[0x70..0x80].copy_from_slice(b"SEGA ENTERPRISES");
        track
    }

    #[test]
    fn ip_bin_reads_its_fields() {
        let ip: IpBin = read_back(&example());
        assert_eq!(ip.product_number_text().as_deref(), Some("MK-51000"));
        assert_eq!(
            (ip.version_text().as_deref(), ip.date_text().as_deref()),
            (Some("V1.000"), Some("1999-09-09"))
        );
        assert_eq!((ip.disc(), ip.peripherals()), (Some((1, 1)), Some(0x0060_1A10)));
        assert_eq!(&ip.media, b" GD-ROM");
        assert_eq!(ip.title_text(), None, "a name of spaces is no name");
    }

    #[test]
    fn the_crc_covers_the_product_number_and_version() {
        let mut bytes = example();
        let ip: IpBin = read_back(&bytes);
        assert!(!ip.crc_matches());
        let crc = format!("{:04X}", ip.computed_crc());
        bytes[0x20..0x24].copy_from_slice(crc.as_bytes());
        assert!(read_back::<IpBin>(&bytes).crc_matches());
        bytes[0x40] = b'H';
        assert!(!read_back::<IpBin>(&bytes).crc_matches(), "a changed product number");
    }

    #[test]
    fn what_is_not_ip_bin_is_not_read() {
        let mut bytes = example();
        bytes[..0x10].copy_from_slice(b"SEGA SEGASATURN ");
        assert_eq!(IpBin::read(&bytes), None, "a Saturn's system ID");
        assert_eq!(IpBin::read(&example()[..0xFF]), None, "too short");
    }

    #[test]
    fn any_ip_bin_read_gives_its_bytes_back() {
        round_trips::<IpBin>(200, |noise: &mut Noise| {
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
        use crate::headers::dreamcast::IpBin;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(track: &[u8]) -> Medium {
            let ip: IpBin = read_back(track);
            let medium = Medium::from(&ip);
            conforms(&medium);
            medium
        }

        #[test]
        fn the_pages_example_reads_as_the_page_gives_it() {
            let expected = Medium::new(slug("dreamcast"))
                .save(vec![])
                .kind_key(9, "SEGA ENTERPRISES")
                .kind_key(10, "MK-51000")
                .kind_key(11, "V1.000")
                .kind_key(12, "1999-09-09")
                .kind_key(13, 1u64)
                .kind_key(14, 1u64)
                .kind_key(15, vec!["europe", "usa"])
                .kind_key(16, false)
                .kind_key(17, true)
                .kind_key(18, vec!["memory-card", "vibration-pack"])
                .kind_key(19, vec!["analog-horizontal", "analog-vertical", "start-a-b-direction"]);
            assert_eq!(medium(&example()), expected);
        }

        #[test]
        fn every_bit_the_page_lists_lands_in_its_group() {
            let mut track = example();
            track[0x30..0x33].copy_from_slice(b"JUE");
            track[0x38..0x3F].copy_from_slice(b"FFFFFFF");
            track[0x80..0x8A].copy_from_slice(b"SHENMUE II");
            let all = medium(&track);
            assert_eq!(all.kind_keys.get(&8), Some(&"SHENMUE II".into()));
            assert_eq!(all.kind_keys.get(&15), Some(&vec!["europe", "japan", "usa"].into()));
            assert_eq!(
                (all.kind_keys.get(&16), all.kind_keys.get(&17)),
                (Some(&true.into()), Some(&true.into()))
            );
            assert_eq!(
                all.kind_keys.get(&18),
                Some(&vec!["memory-card", "microphone", "other", "vibration-pack"].into())
            );
            assert_eq!(all.kind_keys.get(&20), Some(&vec!["gun", "keyboard", "mouse"].into()));
            let controls = vec![
                "analog-horizontal",
                "analog-l",
                "analog-r",
                "analog-vertical",
                "c-button",
                "d-button",
                "expanded-analog-horizontal",
                "expanded-analog-vertical",
                "expanded-direction",
                "start-a-b-direction",
                "x-button",
                "y-button",
                "z-button",
            ];
            assert_eq!(all.kind_keys.get(&19), Some(&controls.into()));
        }

        #[test]
        fn a_field_that_is_not_hex_says_nothing_of_the_peripherals() {
            let mut track = example();
            track[0x38..0x3F].copy_from_slice(b"06Z1A10");
            let none = medium(&track);
            assert!((16..=20).all(|key| !none.kind_keys.contains_key(&key)));
            // A disc that requires nothing writes its two flags and no sets.
            track[0x38..0x3F].copy_from_slice(b"0000000");
            let nothing = medium(&track);
            assert_eq!((nothing.kind_keys.get(&16), nothing.kind_keys.get(&18)), (Some(&false.into()), None));
        }
    }
}
