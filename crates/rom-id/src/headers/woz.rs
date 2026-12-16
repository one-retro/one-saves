//! Apple II disks: a WOZ image's header and its `INFO` chunk, and the
//! [`apple-ii`](https://docs.1retro.com/specifications/media/apple-ii/) medium it describes.
//!
//! An Apple II disk carries nothing that names its release. A WOZ image of one records the disk's
//! bits, and its `INFO` chunk, which always comes first, says what whoever imaged the disk knew of
//! it: from INFO version 2 on, the machines it runs on, the RAM it needs and the sectors it boots
//! in. The rest of `INFO` describes the image, and is kept and not carried.
//!
//! [The WOZ 2.1 reference](https://applesaucefdc.com/woz/reference2/) is the reference for every
//! field. A field of more than one byte is little-endian.

use super::HeaderReader;

/// What follows the signature, to catch a file whose high bits or line endings were changed.
const CHECK: [u8; 4] = [0xFF, 0x0A, 0x0D, 0x0A];
/// The `INFO` chunk's ID.
const INFO: &[u8; 4] = b"INFO";
/// The `INFO` chunk's data's length, which the reference fixes.
const INFO_LEN: u32 = 60;
/// The file header and the `INFO` chunk, its ID, its size and its data.
const LEN: usize = 12 + 8 + 60;

/// Which version of the format a WOZ file's signature names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WozFormat {
    /// `WOZ1`.
    Woz1,
    /// `WOZ2`, which WOZ 2.0 and 2.1 both write.
    Woz2,
}

impl WozFormat {
    /// The four bytes a file of this version opens with.
    #[must_use]
    pub fn signature(self) -> &'static [u8; 4] {
        match self {
            WozFormat::Woz1 => b"WOZ1",
            WozFormat::Woz2 => b"WOZ2",
        }
    }
}

/// A WOZ file's twelve-byte header and the `INFO` chunk after it, 80 bytes in all.
///
/// The signature is kept as [`format`](WozInfo::format). The check bytes after it, the `INFO`
/// chunk's ID and its size of 60 are not kept: [`read`](HeaderReader::read) takes nothing else, and
/// [`to_bytes`](HeaderReader::to_bytes) writes them back. The fields INFO version 2 and 3 added are
/// kept whatever the version, and in an older `INFO` they hold its reserved bytes.
///
/// ```
/// use rom_id::headers::{HeaderReader, woz::WozInfo};
///
/// let mut file = vec![0u8; 80];
/// file[..8].copy_from_slice(b"WOZ2\xFF\x0A\x0D\x0A");
/// file[12..20].copy_from_slice(b"INFO\x3C\0\0\0");
/// file[20..22].copy_from_slice(&[2, 1]);
/// file[58] = 1;
/// let info = WozInfo::read(&file).unwrap();
/// assert_eq!((info.info_version, info.boot_sector_format), (2, 1));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WozInfo {
    /// Bytes 0 to 3: the signature, which names the format's version.
    pub format: WozFormat,
    /// Bytes 8 to 11: the CRC32 of the rest of the file, or 0 where none was computed.
    pub crc: u32,
    /// Byte 20: the `INFO` chunk's version, 1 to 3.
    pub info_version: u8,
    /// Byte 21: 1 for a 5.25-inch disk, 2 for a 3.5-inch one.
    pub disk_type: u8,
    /// Byte 22: 1 where the disk is write-protected.
    pub write_protected: u8,
    /// Byte 23: 1 where its tracks were imaged in sync with each other.
    pub synchronized: u8,
    /// Byte 24: 1 where the bits the drive's MC3470 invents were taken out.
    pub cleaned: u8,
    /// Bytes 25 to 56: the software that made the image, UTF-8 padded with spaces.
    pub creator: [u8; 32],
    /// Byte 57, from INFO version 2: the disk's sides.
    pub disk_sides: u8,
    /// Byte 58, from INFO version 2: the sectors the disk boots in: 0 for unknown, 1 for 16, 2
    /// for 13, 3 for both.
    pub boot_sector_format: u8,
    /// Byte 59, from INFO version 2: the time a bit takes, in units of 125 ns.
    pub optimal_bit_timing: u8,
    /// Bytes 60 and 61, from INFO version 2: the machines the disk runs on, a bit for each, and 0
    /// for unknown.
    pub compatible_hardware: u16,
    /// Bytes 62 and 63, from INFO version 2: the RAM the disk needs, in KiB, and 0 for unknown.
    pub required_ram: u16,
    /// Bytes 64 and 65, from INFO version 2: the 512-byte blocks the largest track takes.
    pub largest_track: u16,
    /// Bytes 66 and 67, from INFO version 3: the block the `FLUX` chunk starts at, and 0 for none.
    pub flux_block: u16,
    /// Bytes 68 and 69, from INFO version 3: the 512-byte blocks the largest flux track takes.
    pub largest_flux_track: u16,
    /// Bytes 70 to 79: reserved, and zero.
    pub reserved: [u8; 10],
}

impl HeaderReader for WozInfo {
    /// Reads a WOZ file's header and its `INFO` chunk.
    ///
    /// The signature has to be `WOZ1` or `WOZ2`, the check bytes after it intact, and the first
    /// chunk `INFO`, of 60 bytes. The CRC is not checked, which would take the whole file.
    fn read(file: &[u8]) -> Option<Self> {
        let b: &[u8; LEN] = file.get(..LEN)?.try_into().ok()?;
        let format =
            [WozFormat::Woz1, WozFormat::Woz2].into_iter().find(|format| b[..4] == format.signature()[..])?;
        if b[4..8] != CHECK || b[12..16] != INFO[..] || b[16..20] != INFO_LEN.to_le_bytes() {
            return None;
        }
        let word = |at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
        Some(WozInfo {
            format,
            crc: u32::from_le_bytes([b[8], b[9], b[10], b[11]]),
            info_version: b[20],
            disk_type: b[21],
            write_protected: b[22],
            synchronized: b[23],
            cleaned: b[24],
            creator: b[25..57].try_into().ok()?,
            disk_sides: b[57],
            boot_sector_format: b[58],
            optimal_bit_timing: b[59],
            compatible_hardware: word(60),
            required_ram: word(62),
            largest_track: word(64),
            flux_block: word(66),
            largest_flux_track: word(68),
            reserved: b[70..80].try_into().ok()?,
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(self.format.signature());
        bytes.extend_from_slice(&CHECK);
        bytes.extend_from_slice(&self.crc.to_le_bytes());
        bytes.extend_from_slice(INFO);
        bytes.extend_from_slice(&INFO_LEN.to_le_bytes());
        bytes.extend_from_slice(&[
            self.info_version,
            self.disk_type,
            self.write_protected,
            self.synchronized,
            self.cleaned,
        ]);
        bytes.extend_from_slice(&self.creator);
        bytes.extend_from_slice(&[self.disk_sides, self.boot_sector_format, self.optimal_bit_timing]);
        for word in [
            self.compatible_hardware,
            self.required_ram,
            self.largest_track,
            self.flux_block,
            self.largest_flux_track,
        ] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes.extend_from_slice(&self.reserved);
        bytes
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;
    use one_saves::dcbor::CBOR;

    use super::WozInfo;
    use crate::headers::values::{slug, slug_set};

    /// The machines bits 0 to 8 of the compatible hardware field name, in the reference's order.
    const MACHINES: [&str; 9] =
        ["ii", "ii-plus", "iie", "iic", "iie-enhanced", "iigs", "iic-plus", "iii", "iii-plus"];

    /// The `apple-ii` medium a WOZ image's `INFO` chunk describes, keys 8 to 10 as the page
    /// defines them.
    ///
    /// They come from fields INFO version 2 added, so an older `INFO` gives none of them. Each is
    /// left out where its field is 0, which `INFO` uses for unknown. `machines` holds the bits the
    /// reference names, and a bit past them, which the reference reserves, adds nothing. `sectors`
    /// is a 5.25-inch disk's alone. A game saves to a disk, so `save` and `clock` are absent, as
    /// the page says.
    impl From<&WozInfo> for Medium {
        fn from(info: &WozInfo) -> Medium {
            let mut medium = Medium::new(slug("apple-ii"));
            if info.info_version < 2 {
                return medium;
            }
            let machines = MACHINES
                .into_iter()
                .enumerate()
                .filter(|&(bit, _)| info.compatible_hardware & 1 << bit != 0)
                .map(|(_, machine)| machine);
            if let Some(machines) = slug_set(machines) {
                medium = medium.kind_key(8, machines);
            }
            if info.required_ram > 0 {
                medium = medium.kind_key(9, u64::from(info.required_ram) * 1024);
            }
            let sectors: &[u64] = match info.boot_sector_format {
                1 => &[16],
                2 => &[13],
                3 => &[13, 16],
                _ => &[],
            };
            if info.disk_type == 1 && !sectors.is_empty() {
                medium = medium.kind_key(10, CBOR::from(sectors.to_vec()));
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A WOZ2 image's first 80 bytes and a track's worth after them: INFO version 2 for a
    /// 5.25-inch disk, with this boot sector format, compatible hardware and required RAM.
    fn woz(boot: u8, hardware: u16, ram: u16) -> Vec<u8> {
        let mut file = vec![0u8; 80 + 512];
        file[..8].copy_from_slice(b"WOZ2\xFF\x0A\x0D\x0A");
        file[8..12].copy_from_slice(&0x1234_5678u32.to_le_bytes());
        file[12..20].copy_from_slice(b"INFO\x3C\0\0\0");
        file[20..25].copy_from_slice(&[2, 1, 1, 0, 0]);
        file[25..57].fill(b' ');
        file[25..37].copy_from_slice(b"Made by hand");
        file[57..60].copy_from_slice(&[1, boot, 32]);
        file[60..62].copy_from_slice(&hardware.to_le_bytes());
        file[62..64].copy_from_slice(&ram.to_le_bytes());
        file[64..66].copy_from_slice(&13u16.to_le_bytes());
        file
    }

    #[test]
    fn info_reads_its_fields() {
        let info: WozInfo = read_back(&woz(1, 0x0016, 48));
        assert_eq!(
            (info.format, info.crc, info.info_version, info.disk_type),
            (WozFormat::Woz2, 0x1234_5678, 2, 1)
        );
        assert_eq!((info.write_protected, info.boot_sector_format, info.optimal_bit_timing), (1, 1, 32));
        assert_eq!((info.compatible_hardware, info.required_ram, info.largest_track), (0x0016, 48, 13));
        assert_eq!(&info.creator[..12], b"Made by hand");
    }

    #[test]
    fn a_woz1_file_keeps_its_reserved_bytes() {
        let mut file = woz(0, 0, 0);
        file[3] = b'1';
        file[20] = 1;
        file[57..80].fill(0);
        let info: WozInfo = read_back(&file);
        assert_eq!((info.format, info.info_version, info.disk_sides), (WozFormat::Woz1, 1, 0));
    }

    #[test]
    fn what_is_not_a_woz_header_is_not_read() {
        let file = woz(1, 0, 0);
        assert_eq!(WozInfo::read(&file[..79]), None, "too short");
        let mut crlf = file.clone();
        crlf[4..8].copy_from_slice(b"\x7F\x0A\x0D\x0A");
        assert_eq!(WozInfo::read(&crlf), None, "a high bit lost on the way");
        let mut meta = file.clone();
        meta[12..16].copy_from_slice(b"META");
        assert_eq!(WozInfo::read(&meta), None, "INFO is always the first chunk");
        let mut long = file.clone();
        long[16] = 61;
        assert_eq!(WozInfo::read(&long), None);
        let mut woz3 = file;
        woz3[3] = b'3';
        assert_eq!(WozInfo::read(&woz3), None);
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<WozInfo>(1000, |noise: &mut Noise| {
            let len = 80 + usize::from(noise.byte());
            let mut file = noise.bytes(len);
            let signature = if noise.byte() & 1 == 0 { b"WOZ1" } else { b"WOZ2" };
            file[..4].copy_from_slice(signature);
            file[4..8].copy_from_slice(&CHECK);
            file[12..20].copy_from_slice(b"INFO\x3C\0\0\0");
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::woz;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;
        use crate::headers::woz::WozInfo;

        fn medium(file: &[u8]) -> Medium {
            let info: WozInfo = read_back(file);
            let medium = Medium::from(&info);
            conforms(&medium);
            medium
        }

        #[test]
        fn a_disk_gives_the_pages_example() {
            // A II Plus, an unenhanced IIe and an enhanced one; 48 KiB; 16 sectors.
            let expected = Medium::new(slug("apple-ii"))
                .kind_key(8, vec!["ii-plus", "iie", "iie-enhanced"])
                .kind_key(9, 49_152u64)
                .kind_key(10, vec![16u64]);
            assert_eq!(medium(&woz(1, 0x0016, 48)), expected);
        }

        #[test]
        fn every_machine_is_named_in_slug_order() {
            let every = medium(&woz(3, 0x01FF, 128));
            let machines =
                vec!["ii", "ii-plus", "iic", "iic-plus", "iie", "iie-enhanced", "iigs", "iii", "iii-plus"];
            assert_eq!(every.kind_keys.get(&8), Some(&machines.into()));
            assert_eq!(every.kind_keys.get(&10), Some(&vec![13u64, 16].into()));
            assert_eq!(medium(&woz(2, 0x0001, 32)).kind_keys.get(&10), Some(&vec![13u64].into()));
            // A reserved bit adds nothing.
            assert_eq!(medium(&woz(1, 0x0200, 0)).kind_keys.get(&8), None);
        }

        #[test]
        fn unknown_fields_and_old_info_give_no_keys() {
            assert_eq!(medium(&woz(0, 0, 0)), Medium::new(slug("apple-ii")));
            // A 3.5-inch disk has no sector format, whatever the byte says.
            let mut unidisk = woz(1, 0x0020, 512);
            unidisk[21] = 2;
            let unidisk = medium(&unidisk);
            assert_eq!(
                (unidisk.kind_keys.get(&10), unidisk.kind_keys.get(&9)),
                (None, Some(&524_288u64.into()))
            );
            // INFO version 1 has none of these fields.
            let mut old = woz(1, 0x0016, 48);
            old[20] = 1;
            assert_eq!(medium(&old), Medium::new(slug("apple-ii")));
        }
    }
}
