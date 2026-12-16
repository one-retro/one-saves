//! Atari 8-bit computers and the Atari 5200: the CAR header atari800 puts in front of a cartridge's
//! ROM, and the [`atari-800`](https://docs.1retro.com/specifications/media/atari-800/) or
//! [`atari-5200`](https://docs.1retro.com/specifications/media/atari-5200/) medium it describes.
//!
//! Neither machine's cartridges carry a header that names the board, so a raw dump leaves an
//! emulator to guess it from the size. atari800's CAR format puts 16 bytes in front: `CART`, the
//! board's number in atari800's list, a checksum of the ROM, and four unused bytes. One list numbers
//! the boards of both machines, so the number says which machine the cartridge is for.
//!
//! [atari800's `cart.txt`](https://github.com/atari800/atari800/blob/master/DOC/cart.txt) is the
//! reference for the header and the list.

use super::HeaderReader;

/// The four bytes every CAR header opens with.
const MAGIC: &[u8; 4] = b"CART";
/// The header's length.
pub(crate) const LEN: usize = 16;

/// A CAR header, all sixteen bytes of it.
///
/// Bytes 0 to 3 are always `CART`, so they are not kept: [`read`](HeaderReader::read) takes nothing
/// else and [`to_bytes`](HeaderReader::to_bytes) writes them back.
///
/// ```
/// use rom_id::headers::{HeaderReader, car::{Car, CarMachine}};
///
/// // A standard 8 KiB computer cartridge.
/// let mut file = vec![0u8; 16 + 8192];
/// file[..8].copy_from_slice(b"CART\0\0\0\x01");
/// let car = Car::read(&file).unwrap();
/// assert_eq!((car.cart_type, car.machine()), (1, Some(CarMachine::Computer)));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Car {
    /// Bytes 4 to 7: the board, by its number in atari800's list, big-endian.
    pub cart_type: u32,
    /// Bytes 8 to 11: the checksum of the ROM that follows, big-endian: the sum of its bytes.
    pub checksum: u32,
    /// Bytes 12 to 15: unused, and zero as a rule.
    pub unused: [u8; 4],
}

/// Which machine a CAR board is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarMachine {
    /// An Atari 400, 800, XL or XE computer.
    Computer,
    /// An Atari 5200.
    Atari5200,
}

/// The numbers atari800's list gives the 5200's boards.
const ATARI_5200: [u32; 11] = [4, 6, 7, 16, 19, 20, 71, 72, 73, 74, 159];

impl HeaderReader for Car {
    /// Reads the header at the start of a `.car` file.
    fn read(file: &[u8]) -> Option<Self> {
        let header = file.get(..LEN)?;
        if header[..4] != MAGIC[..] {
            return None;
        }
        Some(Car {
            cart_type: u32::from_be_bytes(header[4..8].try_into().ok()?),
            checksum: u32::from_be_bytes(header[8..12].try_into().ok()?),
            unused: header[12..16].try_into().ok()?,
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&self.cart_type.to_be_bytes());
        bytes.extend_from_slice(&self.checksum.to_be_bytes());
        bytes.extend_from_slice(&self.unused);
        bytes
    }
}

impl Car {
    /// The machine the board is for, by the list's Machine column. `None` for a number the list
    /// does not have: 0, 113 to 158, and past 160.
    #[must_use]
    pub fn machine(&self) -> Option<CarMachine> {
        match self.cart_type {
            t if ATARI_5200.contains(&t) => Some(CarMachine::Atari5200),
            1..=112 | 160 => Some(CarMachine::Computer),
            _ => None,
        }
    }

    /// The checksum atari800 computes over the ROM after the header: the sum of its bytes, to compare
    /// with [`checksum`](Car::checksum).
    #[must_use]
    pub fn computed_checksum(file: &[u8]) -> u32 {
        file.get(LEN..).unwrap_or_default().iter().fold(0u32, |sum, &byte| sum.wrapping_add(u32::from(byte)))
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::{Medium, Memory, MemoryType};

    use super::{Car, CarMachine};
    use crate::headers::NoMedium;
    use crate::headers::values::slug;

    /// The boards that keep a save in flash only where the game rewrites it, which the number does
    /// not say: Atarimax's, the SIC! and SIC+, The!Cart, the Flash MegaCart, J(atari)Cart and DCart.
    const FLASH: &[u32] =
        &[41, 42, 54, 55, 56, 62, 63, 65, 66, 75, 83, 104, 105, 106, 107, 108, 109, 110, 111, 112];

    /// The `atari-800` or `atari-5200` medium a CAR header describes, picked by the board's
    /// machine. A number the list does not have is no medium.
    ///
    /// For a computer cartridge, `save` follows the page's list: the Telelink II's and the Pronto's
    /// 256 4-bit cells, the RAM a battery keeps on a Ram-Cart 64K and a SiDiCar, and a Corina's 8 KiB
    /// EEPROM. It is left out for a flash board, which saves only where its game rewrites the flash,
    /// and for the larger Ram-Carts, 95 to 102, which the page does not size. For a 5200 cartridge
    /// it is empty, and the title and year are the trailer's, whose conversion takes the board from
    /// this header too: see [`Atari5200Trailer`](crate::headers::atari_5200::Atari5200Trailer).
    impl TryFrom<&Car> for Medium {
        type Error = NoMedium;

        fn try_from(car: &Car) -> Result<Medium, NoMedium> {
            match car.machine() {
                Some(CarMachine::Atari5200) => {
                    Ok(Medium::new(slug("atari-5200")).save(vec![]).kind_key(10, car.cart_type))
                }
                Some(CarMachine::Computer) => {
                    Ok(Medium::new(slug("atari-800")).save(save(car.cart_type)).kind_key(8, car.cart_type))
                }
                None => Err(NoMedium("a CAR type atari800's list does not have")),
            }
        }
    }

    /// The memory a computer cartridge keeps a save in, or `None` where its number does not say.
    fn save(cart_type: u32) -> Option<Vec<Memory>> {
        Some(match cart_type {
            // 256 cells of four bits.
            78 | 79 => vec![Memory::new(MemoryType::Sram, 256).width(4)],
            94 => vec![Memory::new(MemoryType::Sram, 64 * 1024)],
            103 => vec![Memory::new(MemoryType::Sram, 32 * 1024)],
            84 | 85 => vec![Memory::new(MemoryType::Eeprom, 8 * 1024)],
            95..=102 => return None,
            t if FLASH.contains(&t) => return None,
            _ => vec![],
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A `.car` file: this type, and as many bytes of ROM.
    pub(crate) fn car(cart_type: u32, rom: &[u8]) -> Vec<u8> {
        let mut file = MAGIC.to_vec();
        file.extend_from_slice(&cart_type.to_be_bytes());
        let sum = rom.iter().fold(0u32, |sum, &byte| sum.wrapping_add(u32::from(byte)));
        file.extend_from_slice(&sum.to_be_bytes());
        file.extend_from_slice(&[0; 4]);
        file.extend_from_slice(rom);
        file
    }

    #[test]
    fn a_car_header_reads_its_fields() {
        let rom: Vec<u8> = (0..8192u32).map(|n| (n % 251) as u8).collect();
        let file = car(1, &rom);
        let header: Car = read_back(&file);
        assert_eq!((header.cart_type, header.unused), (1, [0; 4]));
        assert_eq!(header.checksum, Car::computed_checksum(&file));
        assert_eq!(header.machine(), Some(CarMachine::Computer));
    }

    #[test]
    fn the_number_says_the_machine() {
        let machine = |cart_type| read_back::<Car>(&car(cart_type, &[0; 16])).machine();
        assert_eq!(machine(4), Some(CarMachine::Atari5200));
        assert_eq!(machine(159), Some(CarMachine::Atari5200), "Bounty Bob, laid out the other way");
        assert_eq!(machine(160), Some(CarMachine::Computer));
        assert_eq!(machine(113), None, "a gap in the list");
        assert_eq!(machine(0), None);
    }

    #[test]
    fn what_is_not_a_car_header_is_not_read() {
        assert_eq!(Car::read(b"CART\0\0\0"), None, "too short");
        assert_eq!(Car::read(&[0u8; 32]), None);
        assert_eq!(Car::read(b"CRAT\0\0\0\x01\0\0\0\0\0\0\0\0"), None);
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<Car>(500, |noise: &mut Noise| {
            let mut file = MAGIC.to_vec();
            let rom = usize::from(noise.byte());
            file.extend(noise.bytes(12 + rom));
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::{Medium, Memory, MemoryType};

        use super::car;
        use crate::headers::NoMedium;
        use crate::headers::car::Car;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(cart_type: u32) -> Result<Medium, NoMedium> {
            let header: Car = read_back(&car(cart_type, &[0; 64]));
            let medium = Medium::try_from(&header)?;
            conforms(&medium);
            Ok(medium)
        }

        #[test]
        fn a_standard_8_kib_cartridge_gives_the_pages_example() {
            let expected = Medium::new(slug("atari-800")).save(vec![]).kind_key(8, 1u64);
            assert_eq!(medium(1), Ok(expected));
        }

        #[test]
        fn a_5200_board_is_an_atari_5200_medium() {
            let expected = Medium::new(slug("atari-5200")).save(vec![]).kind_key(10, 4u64);
            assert_eq!(medium(4), Ok(expected));
            assert_eq!(medium(74).map(|medium| medium.kind), Ok(slug("atari-5200")), "the Super Cart");
        }

        #[test]
        fn the_boards_that_keep_a_save_say_what_in() {
            let save = |cart_type| medium(cart_type).unwrap().save;
            assert_eq!(save(78), Some(vec![Memory::new(MemoryType::Sram, 256).width(4)]));
            assert_eq!(save(103), Some(vec![Memory::new(MemoryType::Sram, 32_768)]));
            assert_eq!(save(85), Some(vec![Memory::new(MemoryType::Eeprom, 8192)]));
            // A flash board saves only where its game rewrites the flash.
            assert_eq!(save(41), None);
            assert_eq!(save(96), None, "a Double Ram-Cart, which the page does not size");
        }

        #[test]
        fn a_number_the_list_does_not_have_is_no_medium() {
            assert!(medium(140).is_err());
            assert!(medium(0).is_err());
        }
    }
}
