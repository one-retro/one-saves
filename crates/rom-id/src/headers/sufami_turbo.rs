//! Sufami Turbo: a minicart's header at the start of its ROM, and the
//! [`sufami-turbo`](https://docs.1retro.com/specifications/media/sufami-turbo/) medium it describes.
//!
//! A minicart plugs into Bandai's base cassette, whose BIOS compares the 14 bytes at the start of
//! the minicart's ROM with its own `BANDAI SFC-ADX`. The 64 bytes from there are the minicart's
//! header. Many dumps put the base cassette's 256 KiB in front, often with three mirrors of it, so
//! the game starts 1 MiB in. The base cassette's ROM opens with the same 14 bytes, then
//! `SFC-ADX BACKUP` where a minicart has its title, and [`SufamiTurboHeader::read`] steps past it.
//!
//! [fullsnes](https://problemkaputt.de/fullsnes.htm) is the reference for every field, in its
//! "SNES Cart Sufami Turbo ROM/RAM Headers".

use super::HeaderReader;
use super::values::{jis_x_0201, unpadded};

/// What every minicart's ROM, and the base cassette's, opens with.
const ID: &[u8; 14] = b"BANDAI SFC-ADX";
/// What the base cassette's ROM has at $10, where a minicart has its title.
const BASE_CASSETTE: &[u8; 14] = b"SFC-ADX BACKUP";
/// The base cassette's ROM: 256 KiB.
const BASE_LEN: usize = 0x4_0000;
/// The furthest a dump puts a minicart: after the base cassette and three mirrors of it.
const FURTHEST: usize = 4 * BASE_LEN;
/// The header's length.
const LEN: usize = 0x40;

/// A Sufami Turbo minicart's header, the first 64 bytes of its ROM.
///
/// The ID at $00 is the same on every minicart and is not kept:
/// [`to_bytes`](HeaderReader::to_bytes) writes it back.
///
/// ```
/// use rom_id::headers::{HeaderReader, sufami_turbo::SufamiTurboHeader};
///
/// // The first of the SD Gundam Generations: 512 KiB of ROM and 8 KiB of SRAM.
/// let mut rom = vec![0u8; 0x8_0000];
/// rom[..0x1E].copy_from_slice(b"BANDAI SFC-ADX\0\0SDGUNDAMGCOLUM");
/// rom[0x30..0x38].copy_from_slice(&[0x01, 0x00, 0x00, 0x01, 0x00, 0x01, 0x04, 0x04]);
/// let header = SufamiTurboHeader::read(&rom).unwrap();
/// assert_eq!((header.series_id(), header.index, header.sram_size_bytes()), (1, 1, 8192));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SufamiTurboHeader {
    /// Where the minicart's ROM starts in the file: 0, or past the base cassette's ROM and the
    /// mirrors of it a dump puts in front. Not a field of the header.
    pub offset: u64,
    /// $0E: $00.
    pub reserved_0e: [u8; 2],
    /// $10: the title, ASCII and JIS X 0201, padded with spaces.
    pub title: [u8; 14],
    /// $1E: $00.
    pub reserved_1e: [u8; 2],
    /// $20: where the game starts, then its NMI, IRQ, COP, BRK and ABT handlers, in bank $20.
    pub vectors: [u16; 6],
    /// $2C: $00.
    pub reserved_2c: [u8; 4],
    /// $30: the series the game belongs to, 24 bits, least significant first.
    pub series: [u8; 3],
    /// $33: the game's place in its series, from 1.
    pub index: u8,
    /// $34: the ROM's speed, $00 for 2.68 MHz and $01 for 3.58.
    pub speed: u8,
    /// $35: features, $00, $01 or $03, which nobody has settled.
    pub features: u8,
    /// $36: the ROM's size in units of 128 KiB.
    pub rom_size: u8,
    /// $37: the SRAM's size in units of 2 KiB.
    pub sram_size: u8,
    /// $38: $00.
    pub reserved_38: [u8; 8],
}

impl HeaderReader for SufamiTurboHeader {
    /// Reads the minicart's header at the start of the file, or past the base cassette's ROM and
    /// its mirrors, 256 KiB each, where a dump puts them in front. The header has to open with
    /// `BANDAI SFC-ADX`, which the BIOS checks. The base cassette's ROM alone is not a minicart, and
    /// gives `None`.
    fn read(file: &[u8]) -> Option<Self> {
        let mut at = 0;
        let b = loop {
            let b = file.get(at..at + LEN)?;
            if !b.starts_with(ID) {
                return None;
            }
            if &b[0x10..0x1E] != BASE_CASSETTE {
                break b;
            }
            at += BASE_LEN;
            if at > FURTHEST {
                return None;
            }
        };
        let vector = |at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
        Some(SufamiTurboHeader {
            offset: at as u64,
            reserved_0e: [b[0x0E], b[0x0F]],
            title: b[0x10..0x1E].try_into().ok()?,
            reserved_1e: [b[0x1E], b[0x1F]],
            vectors: [vector(0x20), vector(0x22), vector(0x24), vector(0x26), vector(0x28), vector(0x2A)],
            reserved_2c: b[0x2C..0x30].try_into().ok()?,
            series: [b[0x30], b[0x31], b[0x32]],
            index: b[0x33],
            speed: b[0x34],
            features: b[0x35],
            rom_size: b[0x36],
            sram_size: b[0x37],
            reserved_38: b[0x38..0x40].try_into().ok()?,
        })
    }

    fn offset(&self) -> u64 {
        self.offset
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(ID);
        bytes.extend_from_slice(&self.reserved_0e);
        bytes.extend_from_slice(&self.title);
        bytes.extend_from_slice(&self.reserved_1e);
        for vector in self.vectors {
            bytes.extend_from_slice(&vector.to_le_bytes());
        }
        bytes.extend_from_slice(&self.reserved_2c);
        bytes.extend_from_slice(&self.series);
        bytes.extend_from_slice(&[self.index, self.speed, self.features, self.rom_size, self.sram_size]);
        bytes.extend_from_slice(&self.reserved_38);
        bytes
    }
}

impl SufamiTurboHeader {
    /// The title as text, decoded from JIS X 0201, without the spaces or $00 that pad it.
    #[must_use]
    pub fn title_text(&self) -> Option<String> {
        jis_x_0201(unpadded(&self.title, b" \0"))
    }

    /// The series, $30 to $32 read least significant first.
    #[must_use]
    pub fn series_id(&self) -> u32 {
        u32::from_le_bytes([self.series[0], self.series[1], self.series[2], 0])
    }

    /// Whether the ROM is fast, by $34: `None` for a value other than $00 and $01.
    #[must_use]
    pub fn fast(&self) -> Option<bool> {
        match self.speed {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    /// The ROM's size in bytes, by $36.
    #[must_use]
    pub fn rom_size_bytes(&self) -> u64 {
        u64::from(self.rom_size) * 0x2_0000
    }

    /// The SRAM's size in bytes, by $37, 0 for none.
    #[must_use]
    pub fn sram_size_bytes(&self) -> u64 {
        u64::from(self.sram_size) * 0x800
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::{Medium, Memory, MemoryType};

    use super::SufamiTurboHeader;
    use crate::headers::values::slug;

    /// The `sufami-turbo` medium a minicart's header describes, keys 8 to 12 as the page defines
    /// them.
    ///
    /// `fast` is left out for a $34 other than $00 and $01, and `rom` for a $36 of none. `save` is
    /// the SRAM $37 sizes, which a battery keeps, and empty for none. A minicart has no clock.
    impl From<&SufamiTurboHeader> for Medium {
        fn from(header: &SufamiTurboHeader) -> Medium {
            let mut medium = Medium::new(slug("sufami-turbo"));
            if let Some(title) = header.title_text() {
                medium = medium.kind_key(8, title);
            }
            medium = medium.kind_key(9, header.series_id()).kind_key(10, header.index);
            if let Some(fast) = header.fast() {
                medium = medium.kind_key(11, fast);
            }
            if header.rom_size_bytes() > 0 {
                medium = medium.kind_key(12, header.rom_size_bytes());
            }
            match header.sram_size_bytes() {
                0 => medium.save(vec![]),
                size => medium.memory(Memory::new(MemoryType::Sram, size)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A minicart's ROM of `rom_size` units with a header: this title, series, index, speed and SRAM.
    fn minicart(title: &[u8; 14], series: u32, index: u8, speed: u8, rom_size: u8, sram_size: u8) -> Vec<u8> {
        let mut rom = vec![0u8; usize::from(rom_size.max(1)) * 0x2_0000];
        rom[..14].copy_from_slice(ID);
        rom[0x10..0x1E].copy_from_slice(title);
        rom[0x20..0x2C].copy_from_slice(&[0x00, 0x80, 0x10, 0x80, 0x20, 0x80, 0, 0, 0, 0, 0, 0]);
        rom[0x30..0x33].copy_from_slice(&series.to_le_bytes()[..3]);
        rom[0x33..0x38].copy_from_slice(&[index, speed, u8::from(sram_size > 0), rom_size, sram_size]);
        rom
    }

    /// The base cassette's ROM, as a dump puts it in front: 256 KiB, and `mirrors` more copies.
    fn base_cassette(mirrors: usize) -> Vec<u8> {
        let mut bios = vec![0u8; BASE_LEN];
        bios[..14].copy_from_slice(ID);
        bios[0x10..0x1E].copy_from_slice(BASE_CASSETTE);
        bios.repeat(1 + mirrors)
    }

    const GUNDAM: &[u8; 14] = b"SDGUNDAMGCOLUM";

    #[test]
    fn a_minicart_reads_its_fields() {
        let header: SufamiTurboHeader = read_back(&minicart(GUNDAM, 1, 1, 0, 4, 4));
        assert_eq!((header.offset, header.title_text().as_deref()), (0, Some("SDGUNDAMGCOLUM")));
        assert_eq!((header.series_id(), header.index, header.fast()), (1, 1, Some(false)));
        assert_eq!((header.rom_size_bytes(), header.sram_size_bytes()), (0x8_0000, 0x2000));
        assert_eq!(header.vectors[..3], [0x8000, 0x8010, 0x8020]);
    }

    #[test]
    fn the_base_cassette_in_front_is_stepped_past() {
        for mirrors in [0, 3] {
            let mut file = base_cassette(mirrors);
            file.extend(minicart(GUNDAM, 1, 2, 1, 4, 4));
            let header: SufamiTurboHeader = read_back(&file);
            assert_eq!(header.offset, ((1 + mirrors) * BASE_LEN) as u64);
            assert_eq!(header.index, 2);
        }
        assert_eq!(SufamiTurboHeader::read(&base_cassette(3)), None, "the base cassette alone");
    }

    #[test]
    fn what_is_not_a_minicart_is_not_read() {
        let mut rom = minicart(GUNDAM, 1, 1, 0, 4, 4);
        assert_eq!(SufamiTurboHeader::read(&rom[..LEN - 1]), None, "too short");
        rom[6] = b'-';
        assert_eq!(SufamiTurboHeader::read(&rom), None, "the ID the BIOS checks");
        let mut file = base_cassette(0);
        file.extend(vec![0xFF; 0x8_0000]);
        assert_eq!(SufamiTurboHeader::read(&file), None, "no minicart after the base cassette");
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<SufamiTurboHeader>(200, |noise: &mut Noise| {
            let mut file =
                if noise.byte() & 1 == 0 { Vec::new() } else { base_cassette(usize::from(noise.byte() & 3)) };
            let mut minicart = noise.bytes(0x1000);
            minicart[..14].copy_from_slice(ID);
            file.extend(minicart);
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::{Medium, Memory, MemoryType};

        use super::{GUNDAM, minicart};
        use crate::headers::sufami_turbo::SufamiTurboHeader;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(rom: &[u8]) -> Medium {
            let header: SufamiTurboHeader = read_back(rom);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn a_first_game_with_8_kib_of_sram_gives_the_pages_example() {
            let expected = Medium::new(slug("sufami-turbo"))
                .memory(Memory::new(MemoryType::Sram, 8192))
                .kind_key(9, 1u64)
                .kind_key(10, 1u64)
                .kind_key(11, false)
                .kind_key(12, 524_288u64);
            assert_eq!(medium(&minicart(&[b' '; 14], 1, 1, 0, 4, 4)), expected);
        }

        #[test]
        fn no_sram_is_an_empty_save_and_an_odd_speed_is_left_out() {
            let none = medium(&minicart(GUNDAM, 0x03_0002, 1, 1, 8, 0));
            assert_eq!(none.save, Some(vec![]));
            assert_eq!(none.kind_keys.get(&8), Some(&"SDGUNDAMGCOLUM".into()));
            assert_eq!(none.kind_keys.get(&9), Some(&0x03_0002u64.into()));
            assert_eq!(none.kind_keys.get(&11), Some(&true.into()));
            let odd = medium(&minicart(GUNDAM, 1, 1, 2, 0, 1));
            assert_eq!((odd.kind_keys.get(&11), odd.kind_keys.get(&12)), (None, None));
            assert_eq!(odd.clock, None);
        }
    }
}
