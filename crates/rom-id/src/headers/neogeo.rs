//! Neo Geo MVS, AES and CD: the 68000 program header at $100, and the
//! [`neogeo`](https://docs.1retro.com/specifications/media/neogeo/) medium it describes.
//!
//! A Neo Geo game's program opens with a header at $100 that the BIOS reads: `NEO-GEO`, the game's
//! NGH number, its program ROM's size and the block of work RAM it saves. A cartridge carries it in
//! its P ROM, and a CD in the first program file its `IPL.TXT` lists, at the same offsets. MAME
//! keeps a P ROM with each pair of bytes swapped, and [`NeoGeoHeader::read`] takes either order.
//! MAME also keeps some P ROMs of 2 MiB with their second half first, which puts the header at
//! $100100 of the file, and the reader finds it there.
//!
//! [The NeoGeo Development Wiki](https://wiki.neogeodev.org/index.php?title=68k_program_header) is
//! the reference for every field.

use super::HeaderReader;

/// What the header opens with.
const MAGIC: &[u8; 7] = b"NEO-GEO";
/// Where the header sits in the program.
const AT: usize = 0x100;
/// The size of a P ROM file MAME may keep with its halves swapped.
const HALVES_SWAPPED_LEN: usize = 0x20_0000;
/// Where the program's first half starts in such a file.
const SECOND_HALF: usize = HALVES_SWAPPED_LEN / 2;
/// The header's length, $100 to $185: up to the security code's pointer, the last field every
/// game has.
const LEN: usize = 0x86;

/// A Neo Geo 68000 program header, $100 to $185, every field as the 68000 reads it.
///
/// The seven bytes `NEO-GEO` at its start are always there, so they are not kept:
/// [`read`](HeaderReader::read) takes nothing else, and [`to_bytes`](HeaderReader::to_bytes) writes
/// them back.
///
/// ```
/// use rom_id::headers::{HeaderReader, neogeo::NeoGeoHeader};
///
/// let mut p_rom = vec![0u8; 0x10_0000];
/// p_rom[0x100..0x114].copy_from_slice(b"NEO-GEO\0\x00\x62\x00\x10\x00\x00\x00\x10\x00\x00\x10\x00");
/// let header = NeoGeoHeader::read(&p_rom).unwrap();
/// assert_eq!((header.ngh_number(), header.p_rom_size, header.backup_ram_size), (Some(62), 0x10_0000, 0x1000));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NeoGeoHeader {
    /// Whether the file holds the program with each pair of bytes swapped, as MAME's sets do. Not
    /// a field of the header: the fields here are in the 68000's order, and
    /// [`to_bytes`](HeaderReader::to_bytes) swaps them back.
    pub swapped: bool,
    /// Whether the file is a P ROM of 2 MiB with its second half first, as MAME keeps some, so
    /// that the header sat at $100100 of the file rather than at $100. Not a field of the header:
    /// it is where the header sat, and [`offset`](HeaderReader::offset) says so.
    pub halves_swapped: bool,
    /// $107: the system version, 0 on a cartridge. A CD game uses the byte as a flag.
    pub system_version: u8,
    /// $108: the NGH number, in BCD. $0000 is not allowed.
    pub ngh: u16,
    /// $10A: the program ROM's size in bytes.
    pub p_rom_size: u32,
    /// $10E: where the block of work RAM the game saves starts.
    pub backup_ram_address: u32,
    /// $112: the block's size in bytes, 4096 at most.
    pub backup_ram_size: u16,
    /// $114: who shows the eyecatcher: 0 for the BIOS, 1 for the game, 2 for no one.
    pub eyecatcher: u8,
    /// $115: the sprite bank of the eyecatcher's logo, where the BIOS shows it.
    pub eyecatcher_bank: u8,
    /// $116: where the soft-DIP settings for Japan are.
    pub soft_dips_japan: u32,
    /// $11A: where the soft-DIP settings for the US are.
    pub soft_dips_us: u32,
    /// $11E: where the soft-DIP settings for Europe are.
    pub soft_dips_europe: u32,
    /// $122: a `jmp` to the game's USER routine, where it starts.
    pub user: [u8; 6],
    /// $128: a `jmp` to its PLAYER_START routine. A CD game's header can hold something else here.
    pub player_start: [u8; 6],
    /// $12E: a `jmp` to its DEMO_END routine, as `player_start`.
    pub demo_end: [u8; 6],
    /// $134: a `jmp` to its COIN_SOUND routine, as `player_start`.
    pub coin_sound: [u8; 6],
    /// $13A to $181, which the header does not define. A CD game puts the Z80's address for its
    /// CD audio commands at $13A, and a cartridge's code can run on into it.
    pub undefined: [u8; 0x48],
    /// $182: where the security code is, which the BIOS checks.
    pub security_code: u32,
}

impl HeaderReader for NeoGeoHeader {
    /// Reads the header at $100 of a P ROM or a CD's program file, in the 68000's byte order or
    /// in MAME's, where it opens with `NEO-GEO`, which the BIOS checks.
    ///
    /// The P ROM is as the 68000 sees it from $000000, or a file of 2 MiB with its two halves the
    /// other way round, as MAME keeps some: where such a file has no header at $100 and has one at
    /// $100100, that one is read, as the 68000 would see it with the halves put back in order.
    fn read(file: &[u8]) -> Option<Self> {
        if let Some(header) = Self::at(file, AT) {
            return Some(header);
        }
        if file.len() != HALVES_SWAPPED_LEN {
            return None;
        }
        Self::at(file, SECOND_HALF + AT).map(|header| NeoGeoHeader { halves_swapped: true, ..header })
    }

    fn offset(&self) -> u64 {
        let half = if self.halves_swapped { SECOND_HALF } else { 0 };
        (half + AT) as u64
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(MAGIC);
        bytes.push(self.system_version);
        bytes.extend_from_slice(&self.ngh.to_be_bytes());
        bytes.extend_from_slice(&self.p_rom_size.to_be_bytes());
        bytes.extend_from_slice(&self.backup_ram_address.to_be_bytes());
        bytes.extend_from_slice(&self.backup_ram_size.to_be_bytes());
        bytes.extend_from_slice(&[self.eyecatcher, self.eyecatcher_bank]);
        for pointer in [self.soft_dips_japan, self.soft_dips_us, self.soft_dips_europe] {
            bytes.extend_from_slice(&pointer.to_be_bytes());
        }
        for jump in [self.user, self.player_start, self.demo_end, self.coin_sound] {
            bytes.extend_from_slice(&jump);
        }
        bytes.extend_from_slice(&self.undefined);
        bytes.extend_from_slice(&self.security_code.to_be_bytes());
        if self.swapped {
            for pair in bytes.as_chunks_mut::<2>().0 {
                pair.swap(0, 1);
            }
        }
        bytes
    }
}

impl NeoGeoHeader {
    /// The header at `at` of `file`, in either byte order, where it opens with `NEO-GEO`.
    fn at(file: &[u8], at: usize) -> Option<Self> {
        let raw: &[u8; LEN] = file.get(at..at + LEN)?.try_into().ok()?;
        let unswapped = swap_pairs(raw);
        let (swapped, b) = if raw.starts_with(MAGIC) {
            (false, raw)
        } else if unswapped.starts_with(MAGIC) {
            (true, &unswapped)
        } else {
            return None;
        };
        let be16 = |at: usize| u16::from_be_bytes([b[at], b[at + 1]]);
        let be32 = |at: usize| u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        let jump = |at: usize| -> [u8; 6] { b[at..at + 6].try_into().expect("6 bytes") };
        Some(NeoGeoHeader {
            swapped,
            halves_swapped: false,
            system_version: b[0x07],
            ngh: be16(0x08),
            p_rom_size: be32(0x0A),
            backup_ram_address: be32(0x0E),
            backup_ram_size: be16(0x12),
            eyecatcher: b[0x14],
            eyecatcher_bank: b[0x15],
            soft_dips_japan: be32(0x16),
            soft_dips_us: be32(0x1A),
            soft_dips_europe: be32(0x1E),
            user: jump(0x22),
            player_start: jump(0x28),
            demo_end: jump(0x2E),
            coin_sound: jump(0x34),
            undefined: b[0x3A..0x82].try_into().ok()?,
            security_code: be32(0x82),
        })
    }
}

/// `block` with each pair of bytes swapped.
fn swap_pairs(block: &[u8; LEN]) -> [u8; LEN] {
    let mut swapped = *block;
    for pair in swapped.as_chunks_mut::<2>().0 {
        pair.swap(0, 1);
    }
    swapped
}

impl NeoGeoHeader {
    /// The NGH number, the game's own number, read from BCD: $0062 is 62. `None` for $0000, which
    /// is not allowed, and where a nibble is not a decimal digit.
    #[must_use]
    pub fn ngh_number(&self) -> Option<u16> {
        let digits = [self.ngh >> 12, (self.ngh >> 8) & 0xF, (self.ngh >> 4) & 0xF, self.ngh & 0xF];
        if self.ngh == 0 || digits.iter().any(|&digit| digit > 9) {
            return None;
        }
        Some(digits.iter().fold(0, |number, &digit| number * 10 + digit))
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::NeoGeoHeader;
    use crate::headers::values::slug;

    /// The most a game's block of backup RAM can be, in bytes.
    const BACKUP_RAM: u16 = 4096;

    /// The `neogeo` medium a program header describes, keys 8 to 10 as the page defines them.
    ///
    /// `save` is empty: a cartridge or a CD keeps no save of its own, and the console copies the
    /// game's block to its backup memory. `backup_size` is that block's size, and is left out where
    /// the header gives none or more than the 4096 bytes allowed. `ngh` is left out for $0000 and
    /// for a number that is not BCD, and `p_rom` for a size of 0. A cartridge has no clock.
    impl From<&NeoGeoHeader> for Medium {
        fn from(header: &NeoGeoHeader) -> Medium {
            let mut medium = Medium::new(slug("neogeo")).save(vec![]);
            if let Some(ngh) = header.ngh_number() {
                medium = medium.kind_key(8, ngh);
            }
            if header.p_rom_size > 0 {
                medium = medium.kind_key(9, header.p_rom_size);
            }
            if (1..=BACKUP_RAM).contains(&header.backup_ram_size) {
                medium = medium.kind_key(10, header.backup_ram_size);
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A P ROM of 1 MiB whose header gives this NGH number, P ROM size and backup block size, with
    /// the BIOS's eyecatcher, a jump table, and its security code at $186.
    fn p_rom(ngh: u16, size: u32, backup: u16) -> Vec<u8> {
        let mut rom = vec![0u8; 0x10_0000];
        rom[0x100..0x107].copy_from_slice(MAGIC);
        rom[0x108..0x10A].copy_from_slice(&ngh.to_be_bytes());
        rom[0x10A..0x10E].copy_from_slice(&size.to_be_bytes());
        rom[0x10E..0x112].copy_from_slice(&0x0010_F000u32.to_be_bytes());
        rom[0x112..0x114].copy_from_slice(&backup.to_be_bytes());
        rom[0x116..0x122].copy_from_slice(&[0, 0, 0x02, 0x00, 0, 0, 0x02, 0x40, 0, 0, 0x02, 0x80]);
        for (at, target) in [(0x122, 0x0400u32), (0x128, 0x0500), (0x12E, 0x0600), (0x134, 0x0700)] {
            rom[at..at + 2].copy_from_slice(&[0x4E, 0xF9]);
            rom[at + 2..at + 6].copy_from_slice(&target.to_be_bytes());
        }
        rom[0x182..0x186].copy_from_slice(&0x0186u32.to_be_bytes());
        rom
    }

    #[test]
    fn a_header_reads_its_fields() {
        let header: NeoGeoHeader = read_back(&p_rom(0x0062, 0x10_0000, 0x1000));
        assert!(!header.swapped);
        assert_eq!((header.ngh, header.ngh_number()), (0x0062, Some(62)));
        assert_eq!(
            (header.p_rom_size, header.backup_ram_address, header.backup_ram_size),
            (0x10_0000, 0x10_F000, 0x1000)
        );
        assert_eq!((header.soft_dips_japan, header.soft_dips_europe), (0x0200, 0x0280));
        assert_eq!(header.user, [0x4E, 0xF9, 0, 0, 0x04, 0x00]);
        assert_eq!(header.security_code, 0x0186);
    }

    #[test]
    fn the_ngh_number_is_bcd_and_never_0() {
        let ngh = |ngh: u16| read_back::<NeoGeoHeader>(&p_rom(ngh, 0x10_0000, 0x1000)).ngh_number();
        assert_eq!(ngh(0x0201), Some(201));
        assert_eq!(ngh(0x9999), Some(9999));
        assert_eq!(ngh(0x0000), None);
        assert_eq!(ngh(0x00A1), None);
    }

    #[test]
    fn a_rom_in_mames_byte_order_reads_swapped_back() {
        let mut bytes = p_rom(0x0062, 0x10_0000, 0x1000);
        for pair in bytes.as_chunks_mut::<2>().0 {
            pair.swap(0, 1);
        }
        assert_eq!(&bytes[0x100..0x107], b"EN-OEG\0");
        let header: NeoGeoHeader = read_back(&bytes);
        assert!(header.swapped);
        assert_eq!(NeoGeoHeader { swapped: false, ..header }, read_back(&p_rom(0x0062, 0x10_0000, 0x1000)));
    }

    /// A P ROM of 2 MiB with its halves the other way round, as MAME keeps some: `rom`'s first
    /// MiB, with a second MiB of code that is no header in front of it.
    fn halves_swapped(rom: &[u8]) -> Vec<u8> {
        let mut file: Vec<u8> = (0..0x10_0000).map(|i: u32| (i % 251).to_le_bytes()[0]).collect();
        file.extend_from_slice(&rom[..0x10_0000]);
        file
    }

    #[test]
    fn a_p_rom_with_its_halves_swapped_reads_its_header_at_100100() {
        let p_rom = p_rom(0x0062, 0x20_0000, 0x1000);
        let file = halves_swapped(&p_rom);
        assert_eq!(file.len(), 0x20_0000);
        let header: NeoGeoHeader = read_back(&file);
        assert!(header.halves_swapped);
        assert_eq!((header.offset(), header.range()), (0x10_0100, 0x10_0100..0x10_0186));
        assert_eq!(NeoGeoHeader { halves_swapped: false, ..header }, read_back(&p_rom));
        // In MAME's byte order as well.
        let mut file = file;
        for pair in file.as_chunks_mut::<2>().0 {
            pair.swap(0, 1);
        }
        let header: NeoGeoHeader = read_back(&file);
        assert!(header.swapped && header.halves_swapped);
        assert_eq!(header.ngh_number(), Some(62));
    }

    #[test]
    fn a_header_at_100_wins_and_only_a_2_mib_file_is_read_at_100100() {
        // A header at $100 is read there, whatever the second half holds.
        let mut both = p_rom(0x0062, 0x20_0000, 0x1000);
        both.extend_from_slice(&p_rom(0x0201, 0x20_0000, 0x1000));
        let header: NeoGeoHeader = read_back(&both);
        assert_eq!((header.halves_swapped, header.ngh_number()), (false, Some(62)));
        // Any other size with a header only at $100100 is no program this reads.
        let mut longer = halves_swapped(&p_rom(0x0062, 0x20_0000, 0x1000));
        longer.push(0);
        assert_eq!(NeoGeoHeader::read(&longer), None);
        assert_eq!(NeoGeoHeader::read(&longer[..0x1F_FFFE]), None);
    }

    #[test]
    fn what_is_not_a_program_header_is_not_read() {
        let mut bytes = p_rom(0x0062, 0x10_0000, 0x1000);
        bytes[0x106] = b'0';
        assert_eq!(NeoGeoHeader::read(&bytes), None);
        assert_eq!(NeoGeoHeader::read(&p_rom(0x0062, 0x10_0000, 0x1000)[..0x185]), None, "too short");
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<NeoGeoHeader>(1000, |noise: &mut Noise| {
            let mut file = noise.bytes(0x200);
            file[0x100..0x107].copy_from_slice(MAGIC);
            if noise.byte() & 1 == 0 {
                for pair in file.as_chunks_mut::<2>().0 {
                    pair.swap(0, 1);
                }
            }
            file
        });
    }

    #[test]
    fn any_header_read_from_swapped_halves_gives_its_bytes_back() {
        round_trips::<NeoGeoHeader>(50, |noise: &mut Noise| {
            let mut file = vec![0u8; 0x20_0000];
            let header = &mut file[0x10_0100..0x10_0200];
            header.copy_from_slice(&noise.bytes(0x100));
            header[..7].copy_from_slice(MAGIC);
            if noise.byte() & 1 == 0 {
                for pair in header.as_chunks_mut::<2>().0 {
                    pair.swap(0, 1);
                }
            }
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::p_rom;
        use crate::headers::neogeo::NeoGeoHeader;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(rom: &[u8]) -> Medium {
            let header: NeoGeoHeader = read_back(rom);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn the_pages_example() {
            let expected = Medium::new(slug("neogeo"))
                .save(vec![])
                .kind_key(8, 62u64)
                .kind_key(9, 1_048_576u64)
                .kind_key(10, 4096u64);
            assert_eq!(medium(&p_rom(0x0062, 0x10_0000, 0x1000)), expected);
        }

        #[test]
        fn swapped_halves_give_the_medium_the_header_gives() {
            let p_rom = p_rom(0x0062, 0x20_0000, 0x1000);
            assert_eq!(medium(&super::halves_swapped(&p_rom)), medium(&p_rom));
        }

        #[test]
        fn what_the_header_cannot_give_is_left_out() {
            let empty = medium(&p_rom(0x0000, 0, 0));
            assert_eq!(empty, Medium::new(slug("neogeo")).save(vec![]));
            let too_big = medium(&p_rom(0x0062, 0x10_0000, 0x1001));
            assert_eq!(too_big.kind_keys.get(&10), None);
        }
    }
}
