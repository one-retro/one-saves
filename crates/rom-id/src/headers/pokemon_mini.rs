//! Pokémon mini: the cartridge header at $2100, and the
//! [`pokemon-mini`](https://docs.1retro.com/specifications/media/pokemon-mini/) medium it describes.
//!
//! The first $2100 bytes of the cartridge's address space are the console's BIOS, RAM and
//! registers, so a cartridge's own bytes start to show at $2100, where its header is. A dump keeps
//! the ROM from 0, so the header is $2100 into the file. It holds the reset and interrupt handlers,
//! the `NINTENDO` the BIOS checks, and the game's code and title.
//!
//! [pm-dev-docs](https://github.com/pokemon-mini/pm-dev-docs/wiki/PM_Cartridge) is the reference
//! for every field.

use super::HeaderReader;
use super::values::{ascii, unpadded};

/// Where the header sits in the ROM.
const AT: usize = 0x2100;
/// The header's length, $2100 to $21CF.
const LEN: usize = 0xD0;
/// What the BIOS checks at $21A4.
const NINTENDO: &[u8; 8] = b"NINTENDO";
/// How many six-byte handlers there are, from $2102: the reset's, then 26 interrupts'.
const HANDLERS: usize = 27;

/// A Pokémon mini cartridge's header, $2100 to $21CF.
///
/// The `NINTENDO` at $21A4 is the same on every cartridge and is not kept:
/// [`to_bytes`](HeaderReader::to_bytes) writes it back.
///
/// ```
/// use rom_id::headers::{HeaderReader, pokemon_mini::PokemonMiniHeader};
///
/// let mut rom = vec![0u8; 0x8_0000];
/// rom[0x2100..0x2102].copy_from_slice(b"PM");
/// rom[0x21A4..0x21BC].copy_from_slice(b"NINTENDOMPBJPinball Mini");
/// let header = PokemonMiniHeader::read(&rom).unwrap();
/// assert_eq!((header.game_code, header.title_text().as_deref()), (*b"MPBJ", Some("Pinball Mini")));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PokemonMiniHeader {
    /// The ROM's length in bytes, which the header does not give. Not a field of the header.
    pub rom_len: u64,
    /// $2100: `PM`, which the BIOS does not check.
    pub marker: [u8; 2],
    /// $2102: six bytes for each handler, the reset's first, then each interrupt's.
    pub handlers: [[u8; 6]; HANDLERS],
    /// $21AC: the game's code, four ASCII characters.
    pub game_code: [u8; 4],
    /// $21B0: the title, padded with $00.
    pub title: [u8; 12],
    /// $21BC: `2P`, whose purpose is unknown.
    pub two_p: [u8; 2],
    /// $21BE: reserved, $00.
    pub reserved: [u8; 18],
}

impl HeaderReader for PokemonMiniHeader {
    /// Reads the header $2100 into a ROM dump. It has to hold `NINTENDO` at $21A4, which the BIOS
    /// checks before it starts the cartridge.
    fn read(file: &[u8]) -> Option<Self> {
        let b = file.get(AT..AT + LEN)?;
        if &b[0xA4..0xAC] != NINTENDO {
            return None;
        }
        let (handlers, _) = b[0x02..0xA4].as_chunks::<6>();
        let handlers = handlers.try_into().ok()?;
        Some(PokemonMiniHeader {
            rom_len: file.len() as u64,
            marker: [b[0], b[1]],
            handlers,
            game_code: b[0xAC..0xB0].try_into().ok()?,
            title: b[0xB0..0xBC].try_into().ok()?,
            two_p: [b[0xBC], b[0xBD]],
            reserved: b[0xBE..0xD0].try_into().ok()?,
        })
    }

    fn offset(&self) -> u64 {
        AT as u64
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(&self.marker);
        bytes.extend(self.handlers.iter().flatten());
        bytes.extend_from_slice(NINTENDO);
        bytes.extend_from_slice(&self.game_code);
        bytes.extend_from_slice(&self.title);
        bytes.extend_from_slice(&self.two_p);
        bytes.extend_from_slice(&self.reserved);
        bytes
    }
}

impl PokemonMiniHeader {
    /// The title as text, ASCII, without the $00 that pads it.
    #[must_use]
    pub fn title_text(&self) -> Option<String> {
        ascii(unpadded(&self.title, b"\0"))
    }

    /// The game's code as text, every character kept, where all four are printable ASCII.
    #[must_use]
    pub fn game_code_text(&self) -> Option<String> {
        self.game_code
            .iter()
            .all(|byte| (0x20..=0x7E).contains(byte))
            .then(|| self.game_code.iter().map(|&byte| char::from(byte)).collect())
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::PokemonMiniHeader;
    use crate::headers::values::slug;

    /// The `pokemon-mini` medium a cartridge's header describes, keys 8 to 10 as the page defines
    /// them.
    ///
    /// `rom` is the dump's size. `save` is empty, as the page says: a cartridge is ROM and nothing
    /// else, and games save in the console's EEPROM. The console's timer is not the cartridge's, so
    /// `clock` is absent.
    impl From<&PokemonMiniHeader> for Medium {
        fn from(header: &PokemonMiniHeader) -> Medium {
            let mut medium = Medium::new(slug("pokemon-mini")).save(vec![]);
            if let Some(title) = header.title_text() {
                medium = medium.kind_key(8, title);
            }
            if let Some(game_code) = header.game_code_text() {
                medium = medium.kind_key(9, game_code);
            }
            medium.kind_key(10, header.rom_len)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A ROM of `len` bytes with a header: this game code and title, a reset handler that jumps
    /// to $21D0, and the rest as commercial cartridges have it.
    fn rom(len: usize, game_code: &[u8], title: &[u8]) -> Vec<u8> {
        let mut rom = vec![0u8; len];
        rom[AT..AT + 2].copy_from_slice(b"PM");
        rom[AT + 2..AT + 8].copy_from_slice(&[0xCE, 0xC4, 0x00, 0xF3, 0xCC, 0x00]);
        rom[AT + 0xA4..AT + 0xAC].copy_from_slice(NINTENDO);
        rom[AT + 0xAC..AT + 0xB0].copy_from_slice(game_code);
        rom[AT + 0xB0..AT + 0xB0 + title.len()].copy_from_slice(title);
        rom[AT + 0xBC..AT + 0xBE].copy_from_slice(b"2P");
        rom
    }

    #[test]
    fn a_header_reads_its_fields() {
        let header: PokemonMiniHeader = read_back(&rom(0x8_0000, b"MPZE", b"Puzzle Coll"));
        assert_eq!((header.rom_len, header.marker, header.two_p), (0x8_0000, *b"PM", *b"2P"));
        assert_eq!(header.handlers[0], [0xCE, 0xC4, 0x00, 0xF3, 0xCC, 0x00]);
        assert_eq!(
            (header.game_code_text().as_deref(), header.title_text().as_deref()),
            (Some("MPZE"), Some("Puzzle Coll"))
        );
    }

    #[test]
    fn what_is_not_a_pokemon_mini_header_is_not_read() {
        let mut bytes = rom(0x8_0000, b"MPZE", b"Puzzle Coll");
        assert_eq!(PokemonMiniHeader::read(&bytes[..AT + LEN - 1]), None, "too short");
        bytes[AT + 0xA4] = b'n';
        assert_eq!(PokemonMiniHeader::read(&bytes), None, "the BIOS checks NINTENDO");
        // The PM marker is not checked, and a homebrew header may leave it out.
        let mut bytes = rom(0x8_0000, b"MPZE", b"Puzzle Coll");
        bytes[AT..AT + 2].fill(0);
        assert!(PokemonMiniHeader::read(&bytes).is_some());
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<PokemonMiniHeader>(300, |noise: &mut Noise| {
            let len = [AT + LEN, 0x1_0000][usize::from(noise.byte() & 1)];
            let mut file = noise.bytes(len);
            file[AT + 0xA4..AT + 0xAC].copy_from_slice(NINTENDO);
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::rom;
        use crate::headers::pokemon_mini::PokemonMiniHeader;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(rom: &[u8]) -> Medium {
            let header: PokemonMiniHeader = read_back(rom);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn a_commercial_cartridge_gives_the_pages_example() {
            // A code of $00 and no title, which the page's example leaves out with them.
            let expected = Medium::new(slug("pokemon-mini")).save(vec![]).kind_key(10, 524_288u64);
            assert_eq!(medium(&rom(0x8_0000, b"\0\0\0\0", b"")), expected);
        }

        #[test]
        fn a_header_gives_its_code_and_title() {
            let expected = Medium::new(slug("pokemon-mini"))
                .save(vec![])
                .kind_key(8, "Pinball Mini")
                .kind_key(9, "MPB ")
                .kind_key(10, 524_288u64);
            assert_eq!(medium(&rom(0x8_0000, b"MPB ", b"Pinball Mini")), expected);
        }
    }
}
