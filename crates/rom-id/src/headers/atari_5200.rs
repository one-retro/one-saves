//! Atari 5200: the trailer at $BFE8 whose title and year the BIOS shows, and the
//! [`atari-5200`](https://docs.1retro.com/specifications/media/atari-5200/) medium it describes.
//!
//! A 5200 cartridge ends with 24 bytes at $BFE8: a title of 20 ANTIC screen codes, the year's last
//! two digits, and the address the BIOS starts the game at. A cartridge smaller than 32 KiB is
//! mirrored up to $BFFF, and a bank-switched one maps its last bank there at power-on, so the
//! trailer is the dump's last 24 bytes. The one exception is Bounty Bob Strikes Back in the layout
//! atari800 numbers 159, which puts the 8 KiB it maps at both $8000 and $A000 first. A dump in
//! atari800's CAR format says which board it is, and [`car`] reads that header; this one reads the
//! trailer of a raw dump and of a CAR file alike.
//!
//! [cc65's 5200 notes](https://cc65.github.io/doc/atari5200.html) describe the title and the year,
//! and [atari800's `cart.txt`](https://github.com/atari800/atari800/blob/master/DOC/cart.txt) the
//! boards' layouts.

use super::HeaderReader;
use super::car::{self, Car, CarMachine};

/// The trailer's length, $BFE8 to $BFFF.
const LEN: usize = 24;
/// The sizes of a raw 5200 dump: 4, 8, 16, 32 and 40 KiB, and the Super Cart's 64 to 512 KiB.
const RAW_SIZES: [usize; 9] =
    [0x1000, 0x2000, 0x4000, 0x8000, 0xA000, 0x1_0000, 0x2_0000, 0x4_0000, 0x8_0000];
/// atari800's number for Bounty Bob Strikes Back with its fixed 8 KiB first in the file.
const BOUNTY_BOB_ALTERNATIVE: u32 = 159;

/// A 5200 cartridge's trailer, $BFE8 to $BFFF.
///
/// ```
/// use rom_id::headers::{HeaderReader, atari_5200::Atari5200Trailer};
///
/// // A 32 KiB cartridge: a title, 83 in screen codes, and a start at $4000.
/// let mut rom = vec![0u8; 0x8000];
/// let title: Vec<u8> = b"    SPACE PATROL    ".iter().map(|c| c - 0x20).collect();
/// rom[0x7FE8..0x7FFC].copy_from_slice(&title);
/// rom[0x7FFC..0x8000].copy_from_slice(&[0x18, 0x13, 0x00, 0x40]);
/// let trailer = Atari5200Trailer::read(&rom).unwrap();
/// assert_eq!((trailer.title_text().as_deref(), trailer.year_text().as_deref()), (Some("SPACE PATROL"), Some("1983")));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Atari5200Trailer {
    /// Where the trailer sat in the file. Not a field of the trailer.
    pub offset: u64,
    /// The CAR header in front of the ROM, in a CAR file. Not part of the trailer: it is what told
    /// the reader where the trailer sits, and it numbers the board, which the trailer does not.
    pub car: Option<Car>,
    /// $BFE8: the title, 20 ANTIC screen codes with a colour in bits 6 and 7, centred with spaces.
    pub title: [u8; 20],
    /// $BFFC: the year's last two digits as screen codes, or $FF in the second byte for a
    /// diagnostic cartridge.
    pub year: [u8; 2],
    /// $BFFE: the address the BIOS starts the cartridge at, little-endian.
    pub start: u16,
}

impl HeaderReader for Atari5200Trailer {
    /// Reads the trailer of a raw 5200 dump, or of a CAR file whose board is a 5200's.
    ///
    /// A raw dump has to be one of the sizes a 5200 board comes in. The trailer has to hold what
    /// the BIOS needs of it: a start address in the cartridge's $4000 to $BFFF, and a year of two
    /// digits or the diagnostic mark.
    fn read(file: &[u8]) -> Option<Self> {
        let car = Car::read(file);
        let at = match car {
            Some(car) if car.machine() != Some(CarMachine::Atari5200) => return None,
            Some(car) if car.cart_type == BOUNTY_BOB_ALTERNATIVE => car::LEN + 0x2000 - LEN,
            Some(_) => file.len().checked_sub(LEN).filter(|&at| at >= car::LEN)?,
            None if RAW_SIZES.contains(&file.len()) => file.len() - LEN,
            None => return None,
        };
        let t = file.get(at..at + LEN)?;
        let trailer = Atari5200Trailer {
            offset: at as u64,
            car,
            title: t[..20].try_into().ok()?,
            year: [t[20], t[21]],
            start: u16::from_le_bytes([t[22], t[23]]),
        };
        let digits = trailer.year.iter().all(|&code| matches!(code & 0x3F, 0x10..=0x19));
        ((0x4000..=0xBFFF).contains(&trailer.start) && (trailer.diagnostic() || digits)).then_some(trailer)
    }

    fn offset(&self) -> u64 {
        self.offset
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(&self.title);
        bytes.extend_from_slice(&self.year);
        bytes.extend_from_slice(&self.start.to_le_bytes());
        bytes
    }
}

impl Atari5200Trailer {
    /// Whether $BFFD reads $FF, which marks a diagnostic cartridge: the BIOS skips its logo screen,
    /// and the trailer gives no year.
    #[must_use]
    pub fn diagnostic(&self) -> bool {
        self.year[1] == 0xFF
    }

    /// The title as text: each screen code's low six bits, 0 to 31 a space to `?` and 32 to 63 `@`
    /// to `_`, without the spaces on either side. `None` where that leaves nothing.
    #[must_use]
    pub fn title_text(&self) -> Option<String> {
        let text: String = self.title.iter().map(|&code| char::from((code & 0x3F) + 0x20)).collect();
        let text = text.trim_matches(' ');
        (!text.is_empty()).then(|| text.to_owned())
    }

    /// The year, 19 and the two digits, as the BIOS prints it. `None` for a diagnostic cartridge.
    #[must_use]
    pub fn year_text(&self) -> Option<String> {
        if self.diagnostic() {
            return None;
        }
        let [tens, ones] = self.year.map(|code| char::from((code & 0x3F) + 0x20));
        Some(format!("19{tens}{ones}"))
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::Atari5200Trailer;
    use crate::headers::values::slug;

    /// The `atari-5200` medium a trailer describes: its title and year, and in a CAR file the board
    /// the CAR header numbers. A 5200 cartridge keeps no save, so `save` is empty.
    impl From<&Atari5200Trailer> for Medium {
        fn from(trailer: &Atari5200Trailer) -> Medium {
            let mut medium = Medium::new(slug("atari-5200")).save(vec![]);
            if let Some(title) = trailer.title_text() {
                medium = medium.kind_key(8, title);
            }
            if let Some(year) = trailer.year_text() {
                medium = medium.kind_key(9, year);
            }
            // The reader takes no trailer behind a CAR header for another machine's board.
            if let Some(car) = trailer.car {
                medium = medium.kind_key(10, car.cart_type);
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// Screen codes for `text`, which has to be ASCII from a space to `_`, in playfield `colour`.
    pub(crate) fn screen(text: &[u8], colour: u8) -> Vec<u8> {
        text.iter().map(|&c| (c - 0x20) | colour << 6).collect()
    }

    /// A raw dump of `len` bytes ending with a trailer: this centred title, this year and a start.
    pub(crate) fn rom(len: usize, title: &[u8; 20], year: &[u8]) -> Vec<u8> {
        let mut rom = vec![0u8; len];
        rom[len - 24..len - 4].copy_from_slice(&screen(title, 0));
        rom[len - 4..len - 2].copy_from_slice(&screen(year, 1));
        rom[len - 2..].copy_from_slice(&0x4000u16.to_le_bytes());
        rom
    }

    pub(crate) const SPACE_PATROL: &[u8; 20] = b"    SPACE PATROL    ";

    #[test]
    fn a_trailer_reads_its_title_and_year() {
        let trailer: Atari5200Trailer = read_back(&rom(0x8000, SPACE_PATROL, b"83"));
        assert_eq!(trailer.offset, 0x7FE8);
        assert_eq!(trailer.title_text().as_deref(), Some("SPACE PATROL"));
        assert_eq!(trailer.year_text().as_deref(), Some("1983"));
        assert_eq!(trailer.start, 0x4000);
        // A 4 KiB cartridge is mirrored, and its trailer is its last 24 bytes too.
        assert_eq!(read_back::<Atari5200Trailer>(&rom(0x1000, SPACE_PATROL, b"83")).offset, 0x0FE8);
    }

    #[test]
    fn colour_bits_are_not_part_of_the_title() {
        let mut bytes = rom(0x4000, b"  PAC-MAN   @_?     ", b"82");
        bytes[0x4000 - 22] |= 0xC0;
        let trailer: Atari5200Trailer = read_back(&bytes);
        assert_eq!(trailer.title_text().as_deref(), Some("PAC-MAN   @_?"));
    }

    #[test]
    fn a_diagnostic_cartridge_has_no_year() {
        let mut bytes = rom(0x2000, b"DIAGNOSTIC          ", b"00");
        bytes[0x2000 - 3] = 0xFF;
        let trailer: Atari5200Trailer = read_back(&bytes);
        assert!(trailer.diagnostic());
        assert_eq!(trailer.year_text(), None);
    }

    #[test]
    fn a_car_file_says_where_the_trailer_is() {
        // Type 159 puts the 8 KiB the BIOS sees at $8000 first.
        let bounty: Vec<u8> =
            rom(0x2000, b"  BOUNTY BOB STRIKES", b"84").into_iter().chain(vec![0u8; 0x8000]).collect();
        let file = crate::headers::car::tests::car(159, &bounty);
        let trailer: Atari5200Trailer = read_back(&file);
        assert_eq!(trailer.offset, 16 + 0x1FE8);
        // Type 7, the other layout, ends with it.
        let bounty: Vec<u8> =
            vec![0u8; 0x8000].into_iter().chain(rom(0x2000, b"  BOUNTY BOB STRIKES", b"84")).collect();
        let file = crate::headers::car::tests::car(7, &bounty);
        assert_eq!(read_back::<Atari5200Trailer>(&file).offset, 16 + 0xA000 - 24);
    }

    #[test]
    fn what_is_not_a_5200_trailer_is_not_read() {
        let bytes = rom(0x8000, SPACE_PATROL, b"83");
        // A computer cartridge's CAR header says it is no 5200's.
        assert_eq!(Atari5200Trailer::read(&crate::headers::car::tests::car(2, &bytes)), None);
        // A raw dump of a size no 5200 board has.
        assert_eq!(Atari5200Trailer::read(&bytes[..0x7000]), None);
        let mut bad = bytes.clone();
        bad[0x7FFF] = 0x20;
        assert_eq!(Atari5200Trailer::read(&bad), None, "a start below the cartridge");
        let mut bad = bytes;
        bad[0x7FFC] = 0x21;
        assert_eq!(Atari5200Trailer::read(&bad), None, "a year that is no digit");
    }

    #[test]
    fn any_trailer_read_gives_its_bytes_back() {
        round_trips::<Atari5200Trailer>(1000, |noise: &mut Noise| {
            let len = RAW_SIZES[usize::from(noise.byte()) % RAW_SIZES.len()];
            let mut file = vec![0u8; len];
            file[len - 24..].copy_from_slice(&noise.bytes(24));
            // Digits in any colour, or the diagnostic mark, and a start in the cartridge.
            file[len - 4] = file[len - 4] & 0xC0 | (0x10 + noise.byte() % 10);
            file[len - 3] =
                if noise.byte() < 32 { 0xFF } else { file[len - 3] & 0xC0 | (0x10 + noise.byte() % 10) };
            file[len - 1] = 0x40 + noise.byte() % 0x80;
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{SPACE_PATROL, rom};
        use crate::headers::atari_5200::Atari5200Trailer;
        use crate::headers::car::tests::car;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        #[test]
        fn space_patrol_gives_the_pages_example() {
            let trailer: Atari5200Trailer = read_back(&car(4, &rom(0x8000, SPACE_PATROL, b"83")));
            let medium = Medium::from(&trailer);
            conforms(&medium);
            let expected = Medium::new(slug("atari-5200"))
                .save(vec![])
                .kind_key(8, "SPACE PATROL")
                .kind_key(9, "1983")
                .kind_key(10, 4u64);
            assert_eq!(medium, expected);
        }

        #[test]
        fn a_raw_dump_has_no_board_and_a_diagnostic_one_no_year() {
            let mut bytes = rom(0x4000, b"                    ", b"00");
            let medium = Medium::from(&read_back::<Atari5200Trailer>(&bytes));
            conforms(&medium);
            assert_eq!(medium, Medium::new(slug("atari-5200")).save(vec![]).kind_key(9, "1900"));
            bytes[0x4000 - 3] = 0xFF;
            let medium = Medium::from(&read_back::<Atari5200Trailer>(&bytes));
            conforms(&medium);
            assert_eq!(medium, Medium::new(slug("atari-5200")).save(vec![]), "no title, and no year");
        }
    }
}
