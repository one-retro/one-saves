//! Famicom Disk System: the disk info block that starts each side of a disk, and the
//! [`fds`](https://docs.1retro.com/specifications/media/fds/) medium it describes.
//!
//! Every side opens with a disk info block: 56 bytes naming the game, its licensee and its
//! version. A dump holds the sides one after another, 65500 bytes each in fwNES's format and 65536
//! in a QD image. fwNES puts 16 bytes of its own in front, which say how many sides follow. The
//! disk is the same either way, so [`FdsDiskInfo`] reads the first side's block with or without
//! them, and keeps them where they are.
//!
//! [nesdev](https://www.nesdev.org/wiki/FDS_disk_format) is the reference for every field.

use super::HeaderReader;
use crate::source::Source;

/// What every disk info block opens with: its block code, $01, and the string the BIOS checks.
const BLOCK_START: &[u8; 15] = b"\x01*NINTENDO-HVC*";
/// The disk info block's length, without the CRC a QD image keeps after it.
const LEN: usize = 0x38;
/// What fwNES's header opens with.
const FWNES_MAGIC: &[u8; 4] = b"FDS\x1A";
/// fwNES's header's length.
const FWNES: usize = 16;
/// A side's length in fwNES's format, and in a QD image.
const SIDES: [usize; 2] = [65_500, 65_536];

/// The disk info block at the start of a Famicom Disk System disk's first side, and fwNES's header
/// where the file has one in front.
///
/// The block code and `*NINTENDO-HVC*` are the same on every disk and are not kept:
/// [`to_bytes`](HeaderReader::to_bytes) writes them back.
///
/// ```
/// use rom_id::headers::{HeaderReader, fds::FdsDiskInfo};
///
/// // The Legend of Zelda's first side, with fwNES's header saying there are two.
/// let mut file = vec![0u8; 16 + 2 * 65_500];
/// file[..5].copy_from_slice(b"FDS\x1A\x02");
/// file[16..35].copy_from_slice(b"\x01*NINTENDO-HVC*\x01ZEL");
/// let zelda = FdsDiskInfo::read(&file).unwrap();
/// assert_eq!((zelda.game_name, zelda.licensee, zelda.sides()), (*b"ZEL", 1, 2));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FdsDiskInfo {
    /// fwNES's 16 bytes in front of the first side, where the file has them. Not a field of the
    /// disk: they describe the file. They come first in the bytes the block gives back.
    pub fwnes: Option<FwNes>,
    /// How many sides the file holds, each opening with a disk info block. Not a field of the block.
    pub sides_in_file: u32,
    /// $0F: the licensee, by nesdev's code.
    pub licensee: u8,
    /// $10: the game's three-character code, such as `ZEL`.
    pub game_name: [u8; 3],
    /// $13: what kind of release the disk is: $20 normal, $45 an event's, $52 sold for less.
    pub game_type: u8,
    /// $14: the game's version, from 0.
    pub game_version: u8,
    /// $15: the side, $00 for side A.
    pub side_number: u8,
    /// $16: the disk, $00 for the first.
    pub disk_number: u8,
    /// $17: $01 for an FMC blue-disk release, $00 otherwise.
    pub fmc_disk_type: u8,
    /// $18: unknown, $00 on every known game.
    pub unknown_18: u8,
    /// $19: the highest file ID the BIOS loads at boot.
    pub boot_file: u8,
    /// $1A: unknown, $FF on every known game.
    pub unknown_1a: [u8; 5],
    /// $1F: the manufacturing date, a year, a month and a day in BCD.
    pub manufactured: [u8; 3],
    /// $22: the country, $49 for Japan.
    pub country: u8,
    /// $23: unknown, $61.
    pub unknown_23: u8,
    /// $24: unknown, $00.
    pub unknown_24: u8,
    /// $25: unknown, $00 $02.
    pub unknown_25: [u8; 2],
    /// $27: unknown.
    pub unknown_27: [u8; 5],
    /// $2C: the date a Disk Writer rewrote this disk, in BCD.
    pub rewritten: [u8; 3],
    /// $2F: unknown.
    pub unknown_2f: u8,
    /// $30: unknown, $80.
    pub unknown_30: u8,
    /// $31: the serial number of the Disk Writer that rewrote this disk.
    pub writer_serial: [u8; 2],
    /// $33: unknown, $07.
    pub unknown_33: u8,
    /// $34: how many times this disk was rewritten, in BCD.
    pub rewrite_count: u8,
    /// $35: the side this really is, $00 for side A.
    pub actual_side: u8,
    /// $36: the disk: $00 yellow, $FF blue, $FE a prototype's.
    pub disk_type: u8,
    /// $37: the disk version, which nobody has told apart from $14.
    pub disk_version: u8,
}

/// fwNES's header: `FDS` and $1A, then how many sides follow, then padding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FwNes {
    /// Byte 4: how many sides the file holds.
    pub sides: u8,
    /// Bytes 5 to 15: padding, $00.
    pub padding: [u8; 11],
}

impl HeaderReader for FdsDiskInfo {
    /// Reads the first side's disk info block, at the start of the file or after fwNES's header.
    /// It has to open with $01 and `*NINTENDO-HVC*`, which the BIOS checks before it reads further.
    fn read(file: &[u8]) -> Option<Self> {
        FdsDiskInfo::read_from(file, true)
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(FWNES + LEN);
        if let Some(fwnes) = self.fwnes {
            bytes.extend_from_slice(FWNES_MAGIC);
            bytes.push(fwnes.sides);
            bytes.extend_from_slice(&fwnes.padding);
        }
        bytes.extend_from_slice(BLOCK_START);
        bytes.push(self.licensee);
        bytes.extend_from_slice(&self.game_name);
        bytes.extend_from_slice(&[
            self.game_type,
            self.game_version,
            self.side_number,
            self.disk_number,
            self.fmc_disk_type,
            self.unknown_18,
            self.boot_file,
        ]);
        bytes.extend_from_slice(&self.unknown_1a);
        bytes.extend_from_slice(&self.manufactured);
        bytes.extend_from_slice(&[self.country, self.unknown_23, self.unknown_24]);
        bytes.extend_from_slice(&self.unknown_25);
        bytes.extend_from_slice(&self.unknown_27);
        bytes.extend_from_slice(&self.rewritten);
        bytes.extend_from_slice(&[self.unknown_2f, self.unknown_30]);
        bytes.extend_from_slice(&self.writer_serial);
        bytes.extend_from_slice(&[
            self.unknown_33,
            self.rewrite_count,
            self.actual_side,
            self.disk_type,
            self.disk_version,
        ]);
        bytes
    }
}

impl FdsDiskInfo {
    /// fwNES's header's length, which the first side follows.
    pub(crate) const FWNES_LEN: usize = FWNES;

    /// The first side's disk info block in `file`. With `count_sides`, the sides the file holds are
    /// counted, one after another, as [`read`](HeaderReader::read) counts them; without, as the
    /// crate's identification reads it, [`sides_in_file`](FdsDiskInfo::sides_in_file) is 0, since
    /// counting them takes a read at each side's start.
    pub(crate) fn read_from<S: Source + ?Sized>(file: &S, count_sides: bool) -> Option<Self> {
        let fwnes = file.holds(0, FWNES_MAGIC).then(|| FwNes {
            sides: file.byte(4).unwrap_or(0),
            padding: file.array(5).copied().unwrap_or_default(),
        });
        let first = if fwnes.is_some() { FWNES as u64 } else { 0 };
        let b = file.bytes(first, LEN)?;
        if !b.starts_with(BLOCK_START) {
            return None;
        }
        let sides_in_file = if count_sides {
            SIDES
                .into_iter()
                .map(|side| {
                    let side = side as u64;
                    let opens = |n: u64| file.holds(first + n * side, BLOCK_START);
                    (0..=file.size() / side).take_while(|&n| opens(n)).count()
                })
                .max()
                .and_then(|sides| u32::try_from(sides).ok())?
        } else {
            0
        };
        Some(FdsDiskInfo {
            fwnes,
            sides_in_file,
            licensee: b[0x0F],
            game_name: [b[0x10], b[0x11], b[0x12]],
            game_type: b[0x13],
            game_version: b[0x14],
            side_number: b[0x15],
            disk_number: b[0x16],
            fmc_disk_type: b[0x17],
            unknown_18: b[0x18],
            boot_file: b[0x19],
            unknown_1a: b[0x1A..0x1F].try_into().ok()?,
            manufactured: [b[0x1F], b[0x20], b[0x21]],
            country: b[0x22],
            unknown_23: b[0x23],
            unknown_24: b[0x24],
            unknown_25: [b[0x25], b[0x26]],
            unknown_27: b[0x27..0x2C].try_into().ok()?,
            rewritten: [b[0x2C], b[0x2D], b[0x2E]],
            unknown_2f: b[0x2F],
            unknown_30: b[0x30],
            writer_serial: [b[0x31], b[0x32]],
            unknown_33: b[0x33],
            rewrite_count: b[0x34],
            actual_side: b[0x35],
            disk_type: b[0x36],
            disk_version: b[0x37],
        })
    }

    /// How many sides the release has, as far as the file says: fwNES's count, or, without one, a
    /// side for each the file holds.
    #[must_use]
    pub fn sides(&self) -> u32 {
        match self.fwnes {
            Some(fwnes) if fwnes.sides > 0 => u32::from(fwnes.sides),
            _ => self.sides_in_file,
        }
    }

    /// The game's code as text, every character kept, where all three are printable ASCII.
    #[must_use]
    pub fn game_code(&self) -> Option<String> {
        self.game_name
            .iter()
            .all(|byte| (0x20..=0x7E).contains(byte))
            .then(|| self.game_name.iter().map(|&byte| char::from(byte)).collect())
    }

    /// The manufacturing date, where its era can be told: `"1986-02-21"`, or less where the month
    /// or the day is not a real one.
    ///
    /// The block does not name the era, so only the years the page gives one for are read: $61 to
    /// $63 in Showa years, 1986 to 1988, $01 to $03 in Heisei years, 1989 to 1991, and $85 and $86
    /// as the Gregorian year's last two digits. Any other year is `None`. A Disk Writer kiosk
    /// counted Showa years past the era's end, and $01 to $03 could be 2001 to 2003 as well, so a
    /// wider reading could give a date the disk does not mean.
    #[must_use]
    pub fn manufactured_date(&self) -> Option<String> {
        let [year, month, day] = self.manufactured.map(bcd);
        let year = u16::from(year?);
        let year = match year {
            61..=63 => 1925 + year,
            1..=3 => 1988 + year,
            85 | 86 => 1900 + year,
            _ => return None,
        };
        Some(match month.filter(|month| (1..=12).contains(month)) {
            Some(month) => match day.filter(|&day| day >= 1 && day <= days_in(year, month)) {
                Some(day) => format!("{year}-{month:02}-{day:02}"),
                None => format!("{year}-{month:02}"),
            },
            None => format!("{year}"),
        })
    }
}

/// How many days a month of a year has.
fn days_in(year: u16, month: u8) -> u8 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => 29,
        2 => 28,
        _ => 31,
    }
}

/// A byte of binary-coded decimal, or `None` where a nibble is not a digit.
fn bcd(byte: u8) -> Option<u8> {
    let (high, low) = (byte >> 4, byte & 0x0F);
    (high < 10 && low < 10).then_some(high * 10 + low)
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::FdsDiskInfo;
    use crate::headers::values::slug;

    /// The `fds` medium a disk's first disk info block describes, keys 8 to 14 as the page defines
    /// them.
    ///
    /// `manufactured` is left out where the year's era cannot be told, `game_type` for $4A, whose
    /// meaning nobody has confirmed, and `disk_type` for a value the page does not list. `sides` is
    /// fwNES's count, or the sides the file holds. `save` and `clock` are absent, as the page says:
    /// the disk is the save, and it has no clock.
    impl From<&FdsDiskInfo> for Medium {
        fn from(info: &FdsDiskInfo) -> Medium {
            let mut medium = Medium::new(slug("fds"));
            if let Some(game_code) = info.game_code() {
                medium = medium.kind_key(8, game_code);
            }
            medium = medium.kind_key(9, info.licensee).kind_key(10, info.game_version);
            let game_type = match info.game_type {
                0x20 => Some("normal"),
                0x45 => Some("event"),
                0x52 => Some("reduced-price"),
                _ => None,
            };
            if let Some(game_type) = game_type {
                medium = medium.kind_key(11, game_type);
            }
            if let Some(date) = info.manufactured_date() {
                medium = medium.kind_key(12, date);
            }
            medium = medium.kind_key(13, info.sides());
            let disk_type = match info.disk_type {
                0x00 => Some("yellow"),
                0xFF => Some("blue"),
                0xFE => Some("prototype"),
                _ => None,
            };
            if let Some(disk_type) = disk_type {
                medium = medium.kind_key(14, disk_type);
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A side's disk info block: this game, licensee, game type, manufacturing date and disk type,
    /// and the rest as nesdev gives it for a disk never rewritten.
    fn block(game: &[u8], licensee: u8, game_type: u8, date: [u8; 3], disk_type: u8) -> [u8; LEN] {
        let mut block = [0u8; LEN];
        block[..15].copy_from_slice(BLOCK_START);
        block[0x0F] = licensee;
        block[0x10..0x13].copy_from_slice(game);
        block[0x13] = game_type;
        block[0x19] = 0x0F;
        block[0x1A..0x1F].fill(0xFF);
        block[0x1F..0x22].copy_from_slice(&date);
        block[0x22..0x24].copy_from_slice(&[0x49, 0x61]);
        block[0x25..0x27].copy_from_slice(&[0x00, 0x02]);
        block[0x2C..0x2F].copy_from_slice(&date);
        block[0x30] = 0x80;
        block[0x33] = 0x07;
        block[0x36] = disk_type;
        block
    }

    /// A file of `sides` sides of `side` bytes each, each opening with `block`, behind fwNES's
    /// header where `fwnes` is the count it gives.
    fn disk(block: &[u8; LEN], sides: usize, side: usize, fwnes: Option<u8>) -> Vec<u8> {
        let mut file = Vec::new();
        if let Some(count) = fwnes {
            file.extend_from_slice(FWNES_MAGIC);
            file.push(count);
            file.extend_from_slice(&[0; 11]);
        }
        for n in 0..sides {
            let mut this = vec![0u8; side];
            this[..LEN].copy_from_slice(block);
            this[0x15] = u8::try_from(n & 1).unwrap();
            this[0x35] = this[0x15];
            file.extend(this);
        }
        file
    }

    const ZELDA_DATE: [u8; 3] = [0x61, 0x02, 0x21];

    #[test]
    fn a_fwnes_file_keeps_its_header_and_the_first_sides_block() {
        let file = disk(&block(b"ZEL", 0x01, 0x20, ZELDA_DATE, 0x00), 2, 65_500, Some(2));
        let info: FdsDiskInfo = read_back(&file);
        assert_eq!(info.fwnes, Some(FwNes { sides: 2, padding: [0; 11] }));
        assert_eq!((info.sides_in_file, info.sides()), (2, 2));
        assert_eq!((info.game_code().as_deref(), info.licensee, info.side_number), (Some("ZEL"), 0x01, 0));
        assert_eq!(info.to_bytes().len(), FWNES + LEN);
        assert_eq!(info.manufactured_date().as_deref(), Some("1986-02-21"));
    }

    #[test]
    fn a_bare_dump_or_a_qd_image_counts_its_own_sides() {
        let zelda = block(b"ZEL", 0x01, 0x20, ZELDA_DATE, 0x00);
        let bare: FdsDiskInfo = read_back(&disk(&zelda, 4, 65_500, None));
        assert_eq!((bare.fwnes, bare.sides()), (None, 4));
        let qd: FdsDiskInfo = read_back(&disk(&zelda, 2, 65_536, None));
        assert_eq!(qd.sides(), 2);
        // fwNES's count of zero says nothing, and the file does.
        assert_eq!(read_back::<FdsDiskInfo>(&disk(&zelda, 2, 65_500, Some(0))).sides(), 2);
    }

    #[test]
    fn the_era_decides_the_year_where_it_can_be_told() {
        let date = |bcd: [u8; 3]| {
            read_back::<FdsDiskInfo>(&disk(&block(b"ZEL", 1, 0x20, bcd, 0), 1, 65_500, None))
                .manufactured_date()
        };
        assert_eq!(date([0x02, 0x11, 0x30]).as_deref(), Some("1990-11-30"), "Heisei 2");
        assert_eq!(date([0x86, 0x07, 0x01]).as_deref(), Some("1986-07-01"), "the Gregorian year");
        assert_eq!(date([0x62, 0x04, 0x00]).as_deref(), Some("1987-04"), "no day");
        assert_eq!(date([0x01, 0x02, 0x29]).as_deref(), Some("1989-02"), "1989 has no 29 February");
        assert_eq!(date([0x63, 0x02, 0x29]).as_deref(), Some("1988-02-29"), "1988 does");
        assert_eq!(date([0x70, 0x04, 0x01]), None, "a kiosk's Showa 70, which the page gives no era");
        assert_eq!(date([0x04, 0x04, 0x01]), None, "Heisei 4 or 2004, which the page does not settle");
        assert_eq!(date([0x63, 0x13, 0x01]).as_deref(), Some("1988"), "no month");
        assert_eq!(date([0x40, 0x01, 0x01]), None, "no era puts a year 40 in the system's years");
        assert_eq!(date([0x6A, 0x01, 0x01]), None, "not BCD");
    }

    #[test]
    fn what_is_not_a_disk_info_block_is_not_read() {
        let mut file = disk(&block(b"ZEL", 1, 0x20, ZELDA_DATE, 0), 1, 65_500, Some(1));
        assert_eq!(FdsDiskInfo::read(&file[..FWNES + LEN - 1]), None, "too short");
        file[FWNES + 3] = b'X';
        assert_eq!(FdsDiskInfo::read(&file), None, "the BIOS's string is wrong");
        assert_eq!(FdsDiskInfo::read(b"NES\x1A\x02\x01\0\0\0\0\0\0\0\0\0\0"), None);
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<FdsDiskInfo>(500, |noise: &mut Noise| {
            let len = if noise.byte() & 1 == 0 { 65_500 } else { 2 * 65_536 + 16 };
            let mut file = noise.bytes(len);
            let first = if noise.byte() & 1 == 0 {
                file[..4].copy_from_slice(FWNES_MAGIC);
                FWNES
            } else {
                0
            };
            file[first..first + 15].copy_from_slice(BLOCK_START);
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{ZELDA_DATE, block, disk};
        use crate::headers::fds::FdsDiskInfo;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(file: &[u8]) -> Medium {
            let info: FdsDiskInfo = read_back(file);
            let medium = Medium::from(&info);
            conforms(&medium);
            medium
        }

        #[test]
        fn the_legend_of_zelda_gives_the_pages_example() {
            // A date of no era, which the page's example leaves out with it.
            let zelda = block(b"ZEL", 0x01, 0x20, [0, 0, 0], 0x00);
            let expected = Medium::new(slug("fds"))
                .kind_key(8, "ZEL")
                .kind_key(9, 1u64)
                .kind_key(10, 0u64)
                .kind_key(11, "normal")
                .kind_key(13, 2u64)
                .kind_key(14, "yellow");
            assert_eq!(medium(&disk(&zelda, 2, 65_500, Some(2))), expected);
            let dated = medium(&disk(&block(b"ZEL", 0x01, 0x20, ZELDA_DATE, 0x00), 2, 65_500, Some(2)));
            assert_eq!(dated.kind_keys.get(&12), Some(&"1986-02-21".into()));
        }

        #[test]
        fn a_type_the_page_does_not_list_is_left_out() {
            let odd = medium(&disk(&block(b"N A", 0xA4, 0x4A, ZELDA_DATE, 0x01), 1, 65_500, None));
            assert_eq!(odd.kind_keys.get(&8), Some(&"N A".into()), "a code keeps its spaces");
            assert_eq!((odd.kind_keys.get(&11), odd.kind_keys.get(&14)), (None, None));
            assert_eq!(odd.kind_keys.get(&13), Some(&1u64.into()));
            let event = medium(&disk(&block(b"FSC", 0x01, 0x45, ZELDA_DATE, 0xFE), 1, 65_500, None));
            assert_eq!(
                (event.kind_keys.get(&11), event.kind_keys.get(&14)),
                (Some(&"event".into()), Some(&"prototype".into()))
            );
            let blue = medium(&disk(&block(b"KDM", 0x01, 0x52, ZELDA_DATE, 0xFF), 1, 65_500, None));
            assert_eq!(
                (blue.kind_keys.get(&11), blue.kind_keys.get(&14)),
                (Some(&"reduced-price".into()), Some(&"blue".into()))
            );
            assert_eq!((blue.save, blue.clock), (None, None));
        }
    }
}
