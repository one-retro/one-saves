//! The 64DD: a disk's system data and its disk ID, and the
//! [`n64dd`](https://docs.1retro.com/specifications/media/n64dd/) medium they describe.
//!
//! A disk keeps two records in its system area, big-endian, each repeated over every sector of its
//! block. The system data gives the disk's region and type, which the drive needs before it reads
//! anything else. A retail disk keeps it in blocks 0, 1, 8 and 9, and a development disk, in a
//! shorter form, in blocks 2, 3, 10 and 11. The disk ID, in block 14, names the game.
//! [`N64ddSystemData`] reads the first, and [`N64ddDiskId`] the second with the first beside it.
//!
//! An image is a retail dump in block order or MAME's image in physical order, told apart by its
//! length. Both keep the system area's blocks at the same places, so a record is found the same way
//! in either, and the `n64dd-disk` crate says where the disk ID sits in each.
//!
//! The layouts are the shipped libleo's, as [LuigiBlood's leo64dd](https://github.com/LuigiBlood/leo64dd_python)
//! reads them.

use n64dd_disk::{Layout, SECTORS_PER_BLOCK, block_len, disk_id_offset};

use super::HeaderReader;
use super::values::code;
use crate::source::Source;

/// A retail disk's system data: $E8 bytes, a sector's length in the first zone.
const RETAIL_RECORD: usize = 0xE8;
/// A development disk's system data: $C0 bytes.
const DEVELOPMENT_RECORD: usize = 0xC0;
/// The disk ID's length.
const DISK_ID: usize = 0x20;
/// The region codes a system record opens with.
const JAPAN: u32 = 0xE848_D316;
const USA: u32 = 0x2263_EE56;
const DEVELOPMENT: u32 = 0;
/// The blocks a system record may sit in, and how long a record each holds: a retail disk's first,
/// as the drive tries them, then a development disk's.
const SLOTS: [(usize, usize); 8] = [
    (0, RETAIL_RECORD),
    (1, RETAIL_RECORD),
    (8, RETAIL_RECORD),
    (9, RETAIL_RECORD),
    (2, DEVELOPMENT_RECORD),
    (3, DEVELOPMENT_RECORD),
    (10, DEVELOPMENT_RECORD),
    (11, DEVELOPMENT_RECORD),
];

/// A 64DD disk's system data, the record at the start of the system area.
///
/// ```
/// use rom_id::headers::{HeaderReader, n64dd::N64ddSystemData};
///
/// // A retail dump, its system data in block 0: Japan, disk type 0, and a boot program to load.
/// let mut image = vec![0u8; n64dd_disk::RETAIL_LEN];
/// let mut record = [0u8; 0xE8];
/// record[..8].copy_from_slice(&[0xE8, 0x48, 0xD3, 0x16, 0x10, 0x10, 0x00, 0x18]);
/// record[0x1C..0x20].copy_from_slice(&0x8000_0400u32.to_be_bytes());
/// for sector in 0..85 {
///     image[sector * 0xE8..(sector + 1) * 0xE8].copy_from_slice(&record);
/// }
/// let system = N64ddSystemData::read(&image).unwrap();
/// assert_eq!((system.region_name(), system.disk_type_number()), (Some("japan"), 0));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct N64ddSystemData {
    /// Where the record sat in the image: the start of the system area's block it was read from.
    /// Not a field of the record.
    pub offset: u64,
    /// $00: the region's code, which the drive checks: $E848D316 for Japan, $2263EE56 for the USA,
    /// and zero for a development disk.
    pub region: u32,
    /// $04: the format type, $10 on a retail disk.
    pub format_type: u8,
    /// $05: the disk type, 0 to 6, plus the format type on a retail disk.
    pub disk_type: u8,
    /// $06: how many blocks of the boot program the drive loads.
    pub ipl_load_size: u16,
    /// $08: where each zone's list of defect tracks ends.
    pub defect_zone_ends: [u8; 16],
    /// $18: reserved, $FFFFFFFF on a retail disk.
    pub reserved_18: [u8; 4],
    /// $1C: where in RAM the boot program is loaded.
    pub ipl_load_address: u32,
    /// $20 to the record's end, which a retail record and a development one lay out apart.
    pub tail: SystemTail,
}

/// The system data from $20 on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SystemTail {
    /// A retail record's, to $E7.
    Retail {
        /// $20: each zone's defect tracks.
        defects: [u8; 192],
        /// $E0: the last block of the area the game is written in, counted from block 24.
        rom_end_lba: u16,
        /// $E2: the first block of the writable area, counted from block 24, or $FFFF for none.
        ram_start_lba: u16,
        /// $E4: the last block of the writable area, counted from block 24, or $FFFF for none.
        ram_end_lba: u16,
        /// $E6: reserved, $FFFF on a retail disk.
        reserved_e6: [u8; 2],
    },
    /// A development record's, to $BF, whose fields no source lays out.
    Development([u8; DEVELOPMENT_RECORD - 0x20]),
}

impl HeaderReader for N64ddSystemData {
    /// Reads the system data out of a disk image, a retail dump or MAME's: the first copy the drive
    /// would find, in the blocks a retail disk keeps it in, then a development disk's.
    ///
    /// The image has to be one of the two lengths. A record has to open with a region code, give a
    /// disk type from 0 to 6, a boot program from 1 to 4290 blocks long loaded into RAM, and repeat
    /// over every sector of its block, as the drive writes it. These are the checks the
    /// `n64dd-disk` crate makes.
    fn read(file: &[u8]) -> Option<Self> {
        N64ddSystemData::read_from(file)
    }

    fn offset(&self) -> u64 {
        self.offset
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(RETAIL_RECORD);
        bytes.extend_from_slice(&self.region.to_be_bytes());
        bytes.extend_from_slice(&[self.format_type, self.disk_type]);
        bytes.extend_from_slice(&self.ipl_load_size.to_be_bytes());
        bytes.extend_from_slice(&self.defect_zone_ends);
        bytes.extend_from_slice(&self.reserved_18);
        bytes.extend_from_slice(&self.ipl_load_address.to_be_bytes());
        match &self.tail {
            SystemTail::Retail { defects, rom_end_lba, ram_start_lba, ram_end_lba, reserved_e6 } => {
                bytes.extend_from_slice(defects);
                bytes.extend_from_slice(&rom_end_lba.to_be_bytes());
                bytes.extend_from_slice(&ram_start_lba.to_be_bytes());
                bytes.extend_from_slice(&ram_end_lba.to_be_bytes());
                bytes.extend_from_slice(reserved_e6);
            }
            SystemTail::Development(rest) => bytes.extend_from_slice(rest),
        }
        bytes
    }
}

/// The system record in the block at `offset` of `file`, a record of `len` bytes repeated over its
/// sectors.
///
/// The first sector's record is checked before the rest of the block is read, so a probe asks for
/// a block only where its first record reads.
fn record<S: Source + ?Sized>(file: &S, offset: u64, len: usize) -> Option<N64ddSystemData> {
    let r = file.bytes(offset, len)?;
    let region = u32::from_be_bytes(r[..4].try_into().ok()?);
    let development = match region {
        JAPAN | USA => false,
        DEVELOPMENT => true,
        _ => return None,
    };
    if development != (len == DEVELOPMENT_RECORD) {
        return None;
    }
    let ipl_load_size = u16::from_be_bytes([r[6], r[7]]);
    let ipl_load_address = u32::from_be_bytes(r[0x1C..0x20].try_into().ok()?);
    // The low nibble is the type, and a retail disk adds $10 to it.
    if r[5] & 0xEF > 6
        || !(1..0x10C3).contains(&ipl_load_size)
        || !(0x8000_0000..0x8080_0000).contains(&ipl_load_address)
    {
        return None;
    }
    let block = file.bytes(offset, SECTORS_PER_BLOCK * len)?;
    if !block.chunks_exact(len).all(|sector| sector == r) {
        return None;
    }
    let tail = if development {
        SystemTail::Development(r[0x20..DEVELOPMENT_RECORD].try_into().ok()?)
    } else {
        SystemTail::Retail {
            defects: r[0x20..0xE0].try_into().ok()?,
            rom_end_lba: u16::from_be_bytes([r[0xE0], r[0xE1]]),
            ram_start_lba: u16::from_be_bytes([r[0xE2], r[0xE3]]),
            ram_end_lba: u16::from_be_bytes([r[0xE4], r[0xE5]]),
            reserved_e6: [r[0xE6], r[0xE7]],
        }
    };
    Some(N64ddSystemData {
        offset,
        region,
        format_type: r[4],
        disk_type: r[5],
        ipl_load_size,
        defect_zone_ends: r[0x08..0x18].try_into().ok()?,
        reserved_18: r[0x18..0x1C].try_into().ok()?,
        ipl_load_address,
        tail,
    })
}

impl N64ddSystemData {
    /// The system data in a disk image, from the first block of the system area that holds it, as
    /// [`read`](HeaderReader::read) gives it.
    pub(crate) fn read_from<S: Source + ?Sized>(file: &S) -> Option<Self> {
        Layout::of_len(usize::try_from(file.size()).ok()?)?;
        let block = block_len(0, 0) as u64;
        SLOTS.iter().find_map(|&(slot, len)| record(file, slot as u64 * block, len))
    }

    /// The disk type, 0 to 6, from the low four bits of $05.
    #[must_use]
    pub fn disk_type_number(&self) -> u8 {
        self.disk_type & 0x0F
    }

    /// The region as the page names it: `japan`, `usa` or `development`.
    #[must_use]
    pub fn region_name(&self) -> Option<&'static str> {
        match self.region {
            JAPAN => Some("japan"),
            USA => Some("usa"),
            DEVELOPMENT => Some("development"),
            _ => None,
        }
    }

    /// How many bytes the disk type leaves writable: the RAM area, as the `n64dd-disk` crate sizes
    /// it. 0 for a type 6 disk, which has none.
    #[must_use]
    pub fn ram_area(&self) -> u64 {
        n64dd_disk::ram_area_of(self.disk_type_number()).map_or(0, |(_, len)| len as u64)
    }
}

/// How an image lays the disk out, which places its disk ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskLayout {
    /// Every block in block order, as a retail dump holds it.
    Retail,
    /// The disk in physical order, as MAME's image holds it.
    Mame,
}

/// A 64DD disk's ID, the first $20 bytes of block 14, and the system data the image holds beside
/// it.
///
/// ```
/// use rom_id::headers::{HeaderReader, n64dd::N64ddDiskId};
///
/// let mut image = vec![0u8; n64dd_disk::RETAIL_LEN];
/// let mut record = [0u8; 0xE8];
/// record[..8].copy_from_slice(&[0xE8, 0x48, 0xD3, 0x16, 0x10, 0x10, 0x00, 0x18]);
/// record[0x1C..0x20].copy_from_slice(&0x8000_0400u32.to_be_bytes());
/// for sector in 0..85 {
///     image[sector * 0xE8..(sector + 1) * 0xE8].copy_from_slice(&record);
/// }
/// // Mario Artist: Paint Studio, made by Nintendo.
/// let at = n64dd_disk::disk_id_offset(n64dd_disk::Layout::Retail);
/// image[at..at + 4].copy_from_slice(b"DMPJ");
/// image[at + 0x18..at + 0x1A].copy_from_slice(b"01");
/// let disk_id = N64ddDiskId::read(&image).unwrap();
/// assert_eq!((disk_id.game_code, disk_id.company), (*b"DMPJ", *b"01"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct N64ddDiskId {
    /// The disk's system data, which gives its region and type. Not a field of the disk ID: the
    /// image holds it at the start of the system area.
    pub system: N64ddSystemData,
    /// The image's layout, told by its length, which places the disk ID. Not a field of the disk ID.
    pub layout: DiskLayout,
    /// $00: the game's code, four characters, such as `DMPJ`.
    pub game_code: [u8; 4],
    /// $04: the game's version.
    pub game_version: u8,
    /// $05: the disk's number, for a game on several disks.
    pub disk_number: u8,
    /// $06: $01 where the writable area holds an MFS file system, $00 where it does not.
    pub ram_use: u8,
    /// $07: what the disk is used for, $00 for a game.
    pub disk_use: u8,
    /// $08: the factory line that wrote this disk.
    pub factory_line: [u8; 8],
    /// $10: when this disk was written, in BCD.
    pub production_time: [u8; 8],
    /// $18: the maker's code, two characters, `01` for Nintendo.
    pub company: [u8; 2],
    /// $1A: free for the developer's use.
    pub free_area: [u8; 6],
}

impl HeaderReader for N64ddDiskId {
    /// Reads the disk ID out of a disk image, a retail dump or MAME's, where the image's system
    /// data reads too: that is what makes the image a 64DD disk.
    fn read(file: &[u8]) -> Option<Self> {
        N64ddDiskId::read_from(file)
    }

    fn offset(&self) -> u64 {
        disk_id_offset(match self.layout {
            DiskLayout::Retail => Layout::Retail,
            DiskLayout::Mame => Layout::Mame,
        }) as u64
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(DISK_ID);
        bytes.extend_from_slice(&self.game_code);
        bytes.extend_from_slice(&[self.game_version, self.disk_number, self.ram_use, self.disk_use]);
        bytes.extend_from_slice(&self.factory_line);
        bytes.extend_from_slice(&self.production_time);
        bytes.extend_from_slice(&self.company);
        bytes.extend_from_slice(&self.free_area);
        bytes
    }
}

impl N64ddDiskId {
    /// The disk ID in a disk image, with the system data beside it, as
    /// [`read`](HeaderReader::read) gives it: what the crate's identification reads too.
    pub(crate) fn read_from<S: Source + ?Sized>(file: &S) -> Option<Self> {
        let system = N64ddSystemData::read_from(file)?;
        let layout = Layout::of_len(usize::try_from(file.size()).ok()?)?;
        let d = file.bytes(disk_id_offset(layout) as u64, DISK_ID)?;
        Some(N64ddDiskId {
            system,
            layout: match layout {
                Layout::Retail => DiskLayout::Retail,
                Layout::Mame => DiskLayout::Mame,
            },
            game_code: d[..4].try_into().ok()?,
            game_version: d[4],
            disk_number: d[5],
            ram_use: d[6],
            disk_use: d[7],
            factory_line: d[0x08..0x10].try_into().ok()?,
            production_time: d[0x10..0x18].try_into().ok()?,
            company: [d[0x18], d[0x19]],
            free_area: d[0x1A..0x20].try_into().ok()?,
        })
    }

    /// Whether the writable area holds an MFS file system, by $06. `None` for a value other than
    /// $00 and $01.
    #[must_use]
    pub fn mfs(&self) -> Option<bool> {
        match self.ram_use {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    /// The game code as text, where it is four capital letters or digits.
    #[must_use]
    pub fn game_code_text(&self) -> Option<String> {
        code(&self.game_code)
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::N64ddDiskId;
    use crate::headers::values::{code, slug};

    /// The `n64dd` medium a disk's ID and system data describe, keys 8 to 15 as the page defines
    /// them.
    ///
    /// `ram_area` is the size the disk type fixes. `save` and `clock` are absent, as the page says:
    /// the disk keeps its save on itself, and the clock is the drive's.
    impl From<&N64ddDiskId> for Medium {
        fn from(disk_id: &N64ddDiskId) -> Medium {
            let mut medium = Medium::new(slug("n64dd"));
            if let Some(game_code) = disk_id.game_code_text() {
                medium = medium.kind_key(8, game_code);
            }
            if let Some(company) = code(&disk_id.company) {
                medium = medium.kind_key(9, company);
            }
            medium = medium.kind_key(10, disk_id.game_version).kind_key(11, disk_id.disk_number);
            let system = &disk_id.system;
            if let Some(region) = system.region_name() {
                medium = medium.kind_key(12, region);
            }
            medium = medium.kind_key(13, system.disk_type_number()).kind_key(14, system.ram_area());
            if let Some(mfs) = disk_id.mfs() {
                medium = medium.kind_key(15, mfs);
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use n64dd_disk::{MAME_LEN, RETAIL_LEN};

    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A system record: this region, disk type and form, with a boot program to load.
    fn system_record(region: u32, disk_type: u8) -> Vec<u8> {
        let development = region == DEVELOPMENT;
        let mut record = vec![0u8; if development { DEVELOPMENT_RECORD } else { RETAIL_RECORD }];
        record[..4].copy_from_slice(&region.to_be_bytes());
        record[4] = if development { 0 } else { 0x10 };
        record[5] = record[4] + disk_type;
        record[6..8].copy_from_slice(&0x0018u16.to_be_bytes());
        record[0x18..0x1C].fill(0xFF);
        record[0x1C..0x20].copy_from_slice(&0x8000_0400u32.to_be_bytes());
        if !development {
            record[0xE0..0xE8].copy_from_slice(&[0x05, 0x89, 0x05, 0x8A, 0x10, 0xC3, 0xFF, 0xFF]);
        }
        record
    }

    /// `record` written over every sector of `slot`'s block.
    fn put_system(image: &mut [u8], slot: usize, record: &[u8]) {
        let at = slot * block_len(0, 0);
        for sector in 0..SECTORS_PER_BLOCK {
            image[at + sector * record.len()..at + (sector + 1) * record.len()].copy_from_slice(record);
        }
    }

    /// An image of `len` bytes with this system record in block 0 or, for a development one, block
    /// 2, and this disk ID.
    fn image(len: usize, record: &[u8], disk_id: &[u8; 0x20]) -> Vec<u8> {
        let mut image = vec![0u8; len];
        put_system(&mut image, if record.len() == DEVELOPMENT_RECORD { 2 } else { 0 }, record);
        let at = disk_id_offset(Layout::of_len(len).unwrap());
        image[at..at + DISK_ID].copy_from_slice(disk_id);
        image
    }

    /// Mario Artist: Paint Studio's disk ID, with one disk's serial number in it.
    const PAINT_STUDIO: &[u8; 0x20] =
        b"DMPJ\0\0\x01\0PTN64\0\0\0\0\x19\x99\x12\x11\x10\x00\x0001\0\0\0\0\0\0";

    #[test]
    fn a_retail_dump_reads_its_system_data_and_disk_id() {
        let image = image(RETAIL_LEN, &system_record(JAPAN, 3), PAINT_STUDIO);
        let system: N64ddSystemData = read_back(&image);
        assert_eq!((system.offset, system.region_name(), system.disk_type_number()), (0, Some("japan"), 3));
        assert_eq!((system.ipl_load_size, system.ipl_load_address), (0x18, 0x8000_0400));
        assert!(matches!(system.tail, SystemTail::Retail { ram_end_lba: 0x10C3, .. }));
        let disk_id: N64ddDiskId = read_back(&image);
        assert_eq!((disk_id.layout, disk_id.game_code_text().as_deref()), (DiskLayout::Retail, Some("DMPJ")));
        assert_eq!((disk_id.company, disk_id.mfs()), (*b"01", Some(true)));
        assert_eq!(disk_id.system, system);
    }

    #[test]
    fn mames_image_keeps_the_disk_id_elsewhere() {
        let image = image(MAME_LEN, &system_record(USA, 0), PAINT_STUDIO);
        let disk_id: N64ddDiskId = read_back(&image);
        assert_eq!(disk_id.layout, DiskLayout::Mame);
        assert_eq!(disk_id.offset(), disk_id_offset(Layout::Mame) as u64);
        assert_eq!(disk_id.system.region_name(), Some("usa"));
    }

    #[test]
    fn a_damaged_copy_is_passed_over_for_the_next() {
        let record = system_record(JAPAN, 1);
        let mut image = image(RETAIL_LEN, &record, PAINT_STUDIO);
        image[5 * RETAIL_RECORD] ^= 0xFF;
        assert_eq!(N64ddSystemData::read(&image), None, "the only copy no longer repeats");
        put_system(&mut image, 8, &record);
        let system: N64ddSystemData = read_back(&image);
        assert_eq!(system.offset, 8 * block_len(0, 0) as u64);
    }

    #[test]
    fn a_development_disk_keeps_a_shorter_record_further_in() {
        let image = image(RETAIL_LEN, &system_record(DEVELOPMENT, 2), PAINT_STUDIO);
        let system: N64ddSystemData = read_back(&image);
        assert_eq!((system.offset, system.region_name()), (2 * block_len(0, 0) as u64, Some("development")));
        assert_eq!(system.to_bytes().len(), DEVELOPMENT_RECORD);
        assert!(matches!(system.tail, SystemTail::Development(_)));
    }

    #[test]
    fn what_is_not_a_64dd_disk_is_not_read() {
        let record = system_record(JAPAN, 0);
        let mut image = image(RETAIL_LEN, &record, PAINT_STUDIO);
        image.push(0);
        assert_eq!(N64ddSystemData::read(&image), None, "neither layout's length");
        assert_eq!(N64ddDiskId::read(&image), None);
        let mut bad = record.clone();
        bad[..4].copy_from_slice(&0x1234_5678u32.to_be_bytes());
        assert_eq!(N64ddDiskId::read(&self::image(RETAIL_LEN, &bad, PAINT_STUDIO)), None, "no region code");
        let mut bad = record.clone();
        bad[5] = 0x17;
        assert_eq!(N64ddSystemData::read(&self::image(RETAIL_LEN, &bad, PAINT_STUDIO)), None, "disk type 7");
        let mut bad = record;
        bad[0x1C] = 0x00;
        assert_eq!(
            N64ddSystemData::read(&self::image(RETAIL_LEN, &bad, PAINT_STUDIO)),
            None,
            "loads outside RAM"
        );
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        let random = |noise: &mut Noise| {
            let len = if noise.byte() & 1 == 0 { RETAIL_LEN } else { MAME_LEN };
            let mut image = vec![0u8; len];
            let region = [JAPAN, USA, DEVELOPMENT][usize::from(noise.byte() % 3)];
            let mut record =
                noise.bytes(if region == DEVELOPMENT { DEVELOPMENT_RECORD } else { RETAIL_RECORD });
            record[..4].copy_from_slice(&region.to_be_bytes());
            record[5] = (record[5] & 0x10) | (noise.byte() % 7);
            record[6] = noise.byte() & 0x0F;
            record[7] |= 1;
            record[0x1C..0x1E].copy_from_slice(&[0x80, noise.byte() & 0x7F]);
            let slots: Vec<usize> =
                SLOTS.iter().filter(|(_, len)| *len == record.len()).map(|&(slot, _)| slot).collect();
            put_system(&mut image, slots[usize::from(noise.byte() & 3)], &record);
            let at = disk_id_offset(Layout::of_len(len).unwrap());
            image[at..at + DISK_ID].copy_from_slice(&noise.bytes(DISK_ID));
            image
        };
        round_trips::<N64ddSystemData>(12, random);
        round_trips::<N64ddDiskId>(12, random);
    }

    #[cfg(feature = "medium")]
    mod medium {
        use n64dd_disk::RETAIL_LEN;
        use one_saves::Medium;

        use super::{JAPAN, PAINT_STUDIO, image, system_record};
        use crate::headers::n64dd::N64ddDiskId;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(image: &[u8]) -> Medium {
            let disk_id: N64ddDiskId = read_back(image);
            let medium = Medium::from(&disk_id);
            conforms(&medium);
            medium
        }

        #[test]
        fn paint_studio_gives_the_pages_example_and_the_rest_of_its_keys() {
            let expected = Medium::new(slug("n64dd"))
                .kind_key(8, "DMPJ")
                .kind_key(9, "01")
                .kind_key(10, 0u64)
                .kind_key(11, 0u64)
                .kind_key(12, "japan")
                .kind_key(13, 0u64)
                .kind_key(14, 38_444_480u64)
                .kind_key(15, true);
            assert_eq!(medium(&image(RETAIL_LEN, &system_record(JAPAN, 0), PAINT_STUDIO)), expected);
        }

        #[test]
        fn the_writable_area_is_the_pages_for_each_disk_type() {
            let page = [38_444_480u64, 29_501_120, 21_303_040, 13_850_240, 7_142_720, 1_942_080, 0];
            for (disk_type, ram_area) in (0u8..).zip(page) {
                let medium = medium(&image(RETAIL_LEN, &system_record(JAPAN, disk_type), PAINT_STUDIO));
                assert_eq!(medium.kind_keys.get(&14), Some(&ram_area.into()), "disk type {disk_type}");
            }
        }

        #[test]
        fn a_disk_id_with_no_codes_and_an_unknown_ram_use_leaves_them_out() {
            let mut disk_id = *PAINT_STUDIO;
            disk_id[..4].copy_from_slice(b"\0\0\0\0");
            disk_id[6] = 0x4D;
            disk_id[0x18..0x1A].copy_from_slice(b"  ");
            let medium = medium(&image(RETAIL_LEN, &system_record(JAPAN, 6), &disk_id));
            for key in [8, 9, 15] {
                assert_eq!(medium.kind_keys.get(&key), None, "key {key}");
            }
            assert_eq!(medium.kind_keys.get(&14), Some(&0u64.into()));
            assert_eq!((medium.save, medium.clock), (None, None));
        }
    }
}
