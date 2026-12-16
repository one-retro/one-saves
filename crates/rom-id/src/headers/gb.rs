//! Game Boy and Game Boy Color: the cartridge header at $0100, and the
//! [`gb`](https://docs.1retro.com/specifications/media/gb/) medium it describes.
//!
//! Every cartridge carries its header at $0100 to $014F of its first bank, and the boot ROM checks
//! the logo in it before it runs the game. A Color cartridge carries the same header with a flag
//! set, so one type serves both. Two boards put a second header in the ROM, and the reader looks
//! for both: an MMM01's menu sits in the last 32 KiB, which the board maps first, and an MBC1M
//! multicart has a game with a header of its own at bank $10.
//!
//! [Pan Docs](https://gbdev.io/pandocs/The_Cartridge_Header.html) is the reference for every field.

use super::HeaderReader;
use super::values::{ascii, code, unpadded};
use crate::source::Source;
use crate::{Clock, Save, SaveKind};

/// The logo every licensed cartridge carries at $0104, which the boot ROM compares with its own.
const LOGO: [u8; 48] = [
    0xCE, 0xED, 0x66, 0x66, 0xCC, 0x0D, 0x00, 0x0B, 0x03, 0x73, 0x00, 0x83, 0x00, 0x0C, 0x00, 0x0D, 0x00,
    0x08, 0x11, 0x1F, 0x88, 0x89, 0x00, 0x0E, 0xDC, 0xCC, 0x6E, 0xE6, 0xDD, 0xDD, 0xD9, 0x99, 0xBB, 0xBB,
    0x67, 0x63, 0x6E, 0x0E, 0xEC, 0xCC, 0xDD, 0xDC, 0x99, 0x9F, 0xBB, 0xB9, 0x33, 0x3E,
];
/// How much of the logo every boot ROM checks: a Game Boy checks all of it, and a Game Boy Color
/// and an Advance only its top half, so a cartridge that runs on all of them has at least that.
const LOGO_CHECKED: usize = 24;
/// Where the header sits in a bank.
const AT: u64 = 0x100;
/// The header's length, $0100 to $014F.
pub(crate) const LEN: usize = 0x50;
/// The bytes a TPP1 cartridge adds after the header.
pub(crate) const TPP1_LEN: usize = 4;
/// An MMM01 maps the last 32 KiB of its ROM first, so its menu's header is this far from the end,
/// less [`AT`].
const MMM01_MENU: u64 = 0x8000;
/// Where an MBC1M multicart's second game's header sits: $0100 of bank $10.
pub(crate) const MBC1M_HEADER: u64 = 0x4_0000 + AT;

/// Where an MMM01's menu would keep its header in a file of `len` bytes: $0100 of the last 32 KiB,
/// in a file of two banks of that or more.
pub(crate) fn mmm01_menu(len: u64) -> Option<u64> {
    (len >= 2 * MMM01_MENU).then(|| len - MMM01_MENU + AT)
}

/// A Game Boy cartridge header, $0100 to $014F, and the four bytes a TPP1 cartridge adds after it.
///
/// ```
/// use rom_id::headers::{HeaderReader, gb::GbHeader};
///
/// let mut rom = vec![0u8; 0x8000];
/// rom[0x104..0x134].copy_from_slice(&GbHeader::LOGO);
/// rom[0x134..0x13A].copy_from_slice(b"TETRIS");
/// let tetris = GbHeader::read(&rom).unwrap();
/// assert_eq!((tetris.title_text().as_deref(), tetris.rom_size_bytes()), (Some("TETRIS"), Some(0x8000)));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GbHeader {
    /// Which of the file's headers this is, and so where it sat. Not a field of the header.
    pub location: GbLocation,
    /// The file's length in bytes. Not a field of the header: it tells a ROM larger than its
    /// header says, as an unlicensed multicart's is.
    pub file_len: u64,
    /// $0100: the entry point, usually a `nop` and a jump.
    pub entry: [u8; 4],
    /// $0104: the logo the boot ROM checks.
    pub logo: [u8; 48],
    /// $0134 to $0143: the title. Later cartridges took its last byte for the Color flag, and the
    /// four before that for a game code: see [`title_text`](GbHeader::title_text),
    /// [`game_code`](GbHeader::game_code) and [`cgb_flag`](GbHeader::cgb_flag).
    pub title: [u8; 16],
    /// $0144: the new licensee code, two characters, used where $014B reads $33.
    pub new_licensee: [u8; 2],
    /// $0146: $03 where the game uses the Super Game Boy.
    pub sgb: u8,
    /// $0147: the mapper, and what the cartridge has beside it.
    pub cartridge_type: u8,
    /// $0148: the ROM's size, `32 KiB << n`.
    pub rom_size: u8,
    /// $0149: the RAM's size, by a code: see [`ram_size_bytes`](GbHeader::ram_size_bytes).
    pub ram_size: u8,
    /// $014A: $00 for Japan, $01 for everywhere else.
    pub destination: u8,
    /// $014B: the old licensee code, or $33 to say the new one is used.
    pub old_licensee: u8,
    /// $014C: the mask ROM version.
    pub version: u8,
    /// $014D: the checksum of $0134 to $014C, which the boot ROM checks.
    pub header_checksum: u8,
    /// $014E: the checksum of the whole ROM, big-endian, which nothing checks.
    pub global_checksum: u16,
    /// $0150 to $0153, on a TPP1 cartridge only.
    pub tpp1: Option<Tpp1>,
}

/// Which of a file's headers a [`GbHeader`] is, which is also where it sat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GbLocation {
    /// $0100 of the first bank, where every cartridge's header sits but an MMM01's.
    First,
    /// $0100 of the first bank of an MBC1M multicart, whose second game has a header of its own at
    /// bank $10. Its $0147 says MBC1, which only that second header shows to be wired otherwise.
    Mbc1Multicart,
    /// $0100 of the last 32 KiB, `offset` bytes into the file: an MMM01's menu, which its board
    /// maps first. The header at $0100 of such a file is one game's.
    Mmm01Menu {
        /// Where the header sat in the file.
        offset: u64,
    },
}

/// The four bytes a TPP1 cartridge puts after the header, at $0150.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tpp1 {
    /// $0150: the TPP1 major version.
    pub major: u8,
    /// $0151: the TPP1 minor version.
    pub minor: u8,
    /// $0152: the RAM's size, `8 KiB << (n - 1)`, and none for 0.
    pub ram_size: u8,
    /// $0153: rumble (bit 0), rumble at several speeds (bit 1), a clock (bit 2) and a battery
    /// (bit 3).
    pub features: u8,
}

impl HeaderReader for GbHeader {
    /// Reads the cartridge's header: the one at $0100, or on an MMM01, its menu's in the last
    /// 32 KiB.
    ///
    /// The top half of the logo has to be there, which is what every boot ROM checks. The header
    /// checksum is not required, so a hacked ROM's header still reads: see
    /// [`header_checksum_matches`](GbHeader::header_checksum_matches).
    fn read(file: &[u8]) -> Option<Self> {
        GbHeader::read_from(file)
    }

    fn offset(&self) -> u64 {
        match self.location {
            GbLocation::First | GbLocation::Mbc1Multicart => AT,
            GbLocation::Mmm01Menu { offset } => offset,
        }
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN + TPP1_LEN);
        bytes.extend_from_slice(&self.entry);
        bytes.extend_from_slice(&self.logo);
        bytes.extend_from_slice(&self.title);
        bytes.extend_from_slice(&self.new_licensee);
        bytes.extend_from_slice(&[
            self.sgb,
            self.cartridge_type,
            self.rom_size,
            self.ram_size,
            self.destination,
            self.old_licensee,
            self.version,
            self.header_checksum,
        ]);
        bytes.extend_from_slice(&self.global_checksum.to_be_bytes());
        if let Some(tpp1) = self.tpp1 {
            bytes.extend_from_slice(&[tpp1.major, tpp1.minor, tpp1.ram_size, tpp1.features]);
        }
        bytes
    }
}

/// The header at `at`, where the logo there is the one the boot ROM checks.
fn at_offset<S: Source + ?Sized>(file: &S, at: u64) -> Option<GbHeader> {
    let b = file.bytes(at, LEN)?;
    if b[0x04..0x04 + LOGO_CHECKED] != LOGO[..LOGO_CHECKED] {
        return None;
    }
    // TPP1 gives its type, RAM size and destination values no other cartridge uses, and four bytes
    // more after the header.
    let tpp1 = (b[0x47] == 0xBC && b[0x49] == 0xC1 && b[0x4A] == 0x65)
        .then(|| file.array::<TPP1_LEN>(at + LEN as u64))
        .flatten()
        .map(|t| Tpp1 { major: t[0], minor: t[1], ram_size: t[2], features: t[3] });
    Some(GbHeader {
        location: GbLocation::First,
        file_len: file.size(),
        entry: b[..0x04].try_into().ok()?,
        logo: b[0x04..0x34].try_into().ok()?,
        title: b[0x34..0x44].try_into().ok()?,
        new_licensee: b[0x44..0x46].try_into().ok()?,
        sgb: b[0x46],
        cartridge_type: b[0x47],
        rom_size: b[0x48],
        ram_size: b[0x49],
        destination: b[0x4A],
        old_licensee: b[0x4B],
        version: b[0x4C],
        header_checksum: b[0x4D],
        global_checksum: u16::from_be_bytes([b[0x4E], b[0x4F]]),
        tpp1,
    })
}

/// What $0147 says the cartridge has: its mapper, and what sits beside it.
#[derive(Clone, Copy, Default)]
#[allow(clippy::struct_excessive_bools, reason = "a row of Pan Docs's table, one column to a flag")]
struct Board {
    mapper: &'static str,
    ram: bool,
    battery: bool,
    timer: bool,
    #[cfg_attr(not(feature = "medium"), allow(dead_code, reason = "a feature, which only the medium names"))]
    rumble: bool,
}

/// The board $0147 names, by Pan Docs's list. `None` for a byte it does not list.
fn board(cartridge_type: u8) -> Option<Board> {
    let mapper = |mapper| Board { mapper, ..Board::default() };
    let ram = |board: Board| Board { ram: true, ..board };
    let battery = |board: Board| Board { battery: true, ..board };
    let timer = |board: Board| Board { timer: true, ..board };
    let rumble = |board: Board| Board { rumble: true, ..board };
    Some(match cartridge_type {
        0x00 => mapper("none"),
        0x01 => mapper("mbc1"),
        0x02 => ram(mapper("mbc1")),
        0x03 => battery(ram(mapper("mbc1"))),
        // An MBC2's RAM is inside it, and $0149 does not count it.
        0x05 => mapper("mbc2"),
        0x06 => battery(mapper("mbc2")),
        0x08 => ram(mapper("none")),
        0x09 => battery(ram(mapper("none"))),
        0x0B => mapper("mmm01"),
        0x0C => ram(mapper("mmm01")),
        0x0D => battery(ram(mapper("mmm01"))),
        0x0F => battery(timer(mapper("mbc3"))),
        0x10 => battery(ram(timer(mapper("mbc3")))),
        0x11 => mapper("mbc3"),
        0x12 => ram(mapper("mbc3")),
        0x13 => battery(ram(mapper("mbc3"))),
        0x19 => mapper("mbc5"),
        0x1A => ram(mapper("mbc5")),
        0x1B => battery(ram(mapper("mbc5"))),
        0x1C => rumble(mapper("mbc5")),
        0x1D => rumble(ram(mapper("mbc5"))),
        0x1E => rumble(battery(ram(mapper("mbc5")))),
        0x20 => battery(ram(mapper("mbc6"))),
        // The MBC7's save is an EEPROM, which the board's battery has nothing to do with.
        0x22 => mapper("mbc7"),
        0xBC => mapper("tpp1"),
        0xFC => battery(ram(mapper("camera"))),
        0xFD => timer(mapper("tama5")),
        0xFE => battery(ram(timer(mapper("huc3")))),
        0xFF => battery(ram(mapper("huc1"))),
        _ => return None,
    })
}

/// The chips the cartridge keeps a save in, and the RAM it has that no battery keeps.
fn memory(header: &GbHeader, board: Board) -> (Option<Vec<Save>>, Option<u32>) {
    let sram = |size| Save::new(SaveKind::Sram, size);
    match board.mapper {
        "mbc2" if board.battery => (Some(vec![sram(512).width(4)]), None),
        "mbc2" => (Some(vec![]), Some(512)),
        // Both MBC7 games, Kirby Tilt 'n' Tumble and Command Master, carry the same 93LC56 on
        // the boards Gekkio's hardware database lists, though FlashGBX and ares give Command
        // Master 512 bytes.
        "mbc7" => (Some(vec![Save::new(SaveKind::Eeprom, 256).part("93LC56").width(16)]), None),
        "tama5" => (None, None),
        "tpp1" => {
            let Some(tpp1) = header.tpp1 else { return (None, None) };
            let ram = match tpp1.ram_size {
                0 => 0,
                n @ 1..=9 => 8192 << (n - 1),
                _ => return (None, None),
            };
            match (ram, tpp1.features & 0x08 != 0) {
                (0, _) => (Some(vec![]), None),
                (ram, true) => (Some(vec![sram(ram)]), None),
                (ram, false) => (Some(vec![]), Some(ram)),
            }
        }
        _ => {
            // $0149's $01 is a size no licensed cartridge has, and a code past $05 none at all.
            let ram = match header.ram_size_bytes().and_then(|ram| u32::try_from(ram).ok()) {
                Some(0x800) | None => return (None, None),
                Some(ram) => ram,
            };
            // $0147 and $0149 have to agree on whether there is RAM.
            if board.ram != (ram > 0) {
                return (None, None);
            }
            let mut chips = Vec::new();
            let mut kept = None;
            if ram > 0 && board.battery {
                chips.push(sram(ram));
            } else if ram > 0 {
                kept = Some(ram);
            }
            if board.mapper == "mbc6" {
                chips.push(Save::new(SaveKind::Flash, 1024 * 1024).part("MX29F008"));
            }
            (Some(chips), kept)
        }
    }
}

impl GbHeader {
    /// The logo every licensed cartridge carries at $0104.
    pub const LOGO: [u8; 48] = LOGO;

    /// The cartridge's header in `file`: the one at $0100, or on an MMM01, its menu's in the last
    /// 32 KiB. What [`read`](HeaderReader::read) and the crate's identification both read.
    pub(crate) fn read_from<S: Source + ?Sized>(file: &S) -> Option<Self> {
        if let Some(at) = mmm01_menu(file.size())
            && let Some(menu) = at_offset(file, at)
            && matches!(menu.cartridge_type, 0x0B..=0x0D)
        {
            return Some(GbHeader { location: GbLocation::Mmm01Menu { offset: at }, ..menu });
        }
        let header = at_offset(file, AT)?;
        let multicart =
            matches!(header.cartridge_type, 0x01..=0x03) && at_offset(file, MBC1M_HEADER).is_some();
        Some(GbHeader {
            location: if multicart { GbLocation::Mbc1Multicart } else { GbLocation::First },
            ..header
        })
    }

    /// The memory the cartridge keeps its saves in, as the gb page gives it: the RAM where a
    /// battery keeps it, the RAM an MBC2 holds, of 4-bit cells, the EEPROM an MBC7 holds, and an
    /// MBC6's flash after its RAM. Empty for a cartridge that keeps none.
    ///
    /// `None` where the header cannot say: a $0147 Pan Docs does not list, $0147 and $0149
    /// disagreeing about whether there is RAM, $0149's $01, a TPP1 type without TPP1's bytes, and a
    /// TAMA5, whose save no one has documented.
    #[must_use]
    pub fn save(&self) -> Option<Vec<Save>> {
        memory(self, board(self.cartridge_type)?).0
    }

    /// The clock the mapper carries: an MBC3's where $0147 names its timer, a HuC-3's, a TAMA5's
    /// TC8521, and a TPP1's where its features byte asks for one.
    #[must_use]
    pub fn clock(&self) -> Option<Clock> {
        let board = board(self.cartridge_type)?;
        match board.mapper {
            "mbc3" if board.timer => Some(Clock::Mbc3),
            "huc3" => Some(Clock::Huc3),
            "tama5" => Some(Clock::Tc8521),
            "tpp1" if self.tpp1.is_some_and(|tpp1| tpp1.features & 0x04 != 0) => Some(Clock::Tpp1),
            _ => None,
        }
    }

    /// $0143, the last byte of the title field: $80 for a game that uses the Color and runs
    /// without it, $C0 for one that runs only on a Color, and otherwise part of the title or $00.
    #[must_use]
    pub fn cgb_flag(&self) -> u8 {
        self.title[15]
    }

    /// Whether $0143 holds the Color flag rather than a character of the title.
    fn has_cgb_flag(&self) -> bool {
        matches!(self.cgb_flag(), 0x80 | 0xC0)
    }

    /// The four characters at $013F, where the header splits its title to make room for a game
    /// code: it has the Color flag, and they are capital letters and digits.
    #[must_use]
    pub fn game_code(&self) -> Option<String> {
        self.has_cgb_flag().then(|| code(&self.title[11..15])).flatten()
    }

    /// The title as text, as long as the header allows: 16 bytes, 15 beside the Color flag, and 11
    /// beside a game code. Without the $00 and the spaces that pad it, and `None` where that leaves
    /// nothing or a byte that is not printable ASCII.
    #[must_use]
    pub fn title_text(&self) -> Option<String> {
        let len = if self.game_code().is_some() {
            11
        } else if self.has_cgb_flag() {
            15
        } else {
            16
        };
        ascii(unpadded(&self.title[..len], b"\0 "))
    }

    /// The ROM's size in bytes, for a code from $00 to $08, and on TPP1, which goes to 1 GiB, to
    /// $0F.
    #[must_use]
    pub fn rom_size_bytes(&self) -> Option<u64> {
        let largest = if self.tpp1.is_some() { 0x0F } else { 0x08 };
        (self.rom_size <= largest).then(|| 0x8000 << self.rom_size)
    }

    /// The RAM's size in bytes, 0 for none, by the codes Pan Docs lists. $01, 2 KiB, is a size no
    /// licensed cartridge uses.
    #[must_use]
    pub fn ram_size_bytes(&self) -> Option<u64> {
        Some(match self.ram_size {
            0x00 => 0,
            0x01 => 2 * 1024,
            0x02 => 8 * 1024,
            0x03 => 32 * 1024,
            0x04 => 128 * 1024,
            0x05 => 64 * 1024,
            _ => return None,
        })
    }

    /// The checksum the boot ROM computes over $0134 to $014C, to compare with $014D.
    #[must_use]
    pub fn computed_header_checksum(&self) -> u8 {
        let bytes = self.to_bytes();
        bytes[0x34..0x4D].iter().fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1))
    }

    /// Whether $014D holds the checksum the boot ROM computes, as it does on every licensed
    /// cartridge.
    #[must_use]
    pub fn header_checksum_matches(&self) -> bool {
        self.computed_header_checksum() == self.header_checksum
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::{GbHeader, GbLocation, board, memory};
    use crate::headers::values::{clock, code, memories, slug, slug_set};

    /// The `gb` medium a cartridge header describes, keys 8 to 18 as the page defines them.
    ///
    /// `board` is gbhwdb's name for the board, which no header holds, so it is left out.
    /// `mapper` is $0147's, told apart from an MBC1M by the second header the reader looked for,
    /// and from an MBC30 by $0149. It is left out where $0147 is a byte Pan Docs does not list, a
    /// TPP1 type without TPP1's bytes, or no mapper beside more than 32 KiB of ROM, by $0148 or by
    /// the file's length, which only an unlicensed header claims. A Mani 4-in-1's 74HC161 and
    /// Wisdom Tree's mapper are in no header, so they come out with no mapper. `rom` is $0148's
    /// whatever $0147 holds.
    ///
    /// `save` and `clock` are [`GbHeader::save`]'s and [`GbHeader::clock`]'s.
    impl From<&GbHeader> for Medium {
        fn from(header: &GbHeader) -> Medium {
            let mut medium = Medium::new(slug("gb"));
            if let Some(title) = header.title_text() {
                medium = medium.kind_key(8, title);
            }
            if let Some(game_code) = header.game_code() {
                medium = medium.kind_key(9, game_code);
            }
            if header.old_licensee == 0x33 {
                if let Some(licensee) = code(&header.new_licensee) {
                    medium = medium.kind_key(10, licensee);
                }
            } else if header.old_licensee != 0x00 {
                // An old code of $00 is Pan Docs' "None": no licensee to name.
                medium = medium.kind_key(10, header.old_licensee);
            }
            medium = medium.kind_key(11, header.version);
            match header.destination {
                0x00 => medium = medium.kind_key(12, "japan"),
                0x01 => medium = medium.kind_key(12, "overseas"),
                _ => {}
            }
            let cgb = match header.cgb_flag() {
                0x80 => "enhanced",
                0xC0 => "only",
                _ => "none",
            };
            medium = medium.kind_key(13, cgb).kind_key(14, header.sgb == 0x03 && header.old_licensee == 0x33);

            if let Some(rom) = header.rom_size_bytes() {
                medium = medium.kind_key(16, rom);
            }

            let Some(board) = board(header.cartridge_type) else { return medium };
            let tpp1 = header.tpp1.filter(|_| board.mapper == "tpp1");
            let mapper = match board.mapper {
                "mbc1" if header.location == GbLocation::Mbc1Multicart => Some("mbc1m"),
                "mbc3" if header.ram_size == 0x05 => Some("mbc30"),
                // No mapper means 32 KiB. A header that says so on a larger ROM is an unlicensed
                // board's, Wisdom Tree's or a multicart's, which the header cannot name.
                "none" if header.rom_size != 0 || header.file_len > 0x8000 => None,
                "tpp1" if tpp1.is_none() => None,
                mapper => Some(mapper),
            };
            if let Some(mapper) = mapper {
                medium = medium.kind_key(15, mapper);
            }

            let (save, ram) = memory(header, board);
            if let Some(ram) = ram {
                medium = medium.kind_key(17, u64::from(ram));
            }
            if let Some(chip) = header.clock() {
                medium = medium.clock(clock(chip));
            }
            let features = [
                ("accelerometer", board.mapper == "mbc7"),
                ("camera", board.mapper == "camera"),
                ("infrared", matches!(board.mapper, "huc1" | "huc3")),
                ("rumble", board.rumble || tpp1.is_some_and(|tpp1| tpp1.features & 0x03 != 0)),
                ("speaker", board.mapper == "huc3"),
            ];
            if let Some(features) =
                slug_set(features.into_iter().filter(|(_, has)| *has).map(|(feature, _)| feature))
            {
                medium = medium.kind_key(18, features);
            }
            medium.save(memories(save))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A 32 KiB ROM with a header: this title area, cartridge type, ROM size and RAM size.
    fn rom(title: &[u8], cartridge_type: u8, rom_size: u8, ram: u8) -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        header_at(&mut rom, 0x100, title, cartridge_type, rom_size, ram);
        rom
    }

    fn header_at(rom: &mut [u8], at: usize, title: &[u8], cartridge_type: u8, rom_size: u8, ram: u8) {
        rom[at..at + 4].copy_from_slice(&[0x00, 0xC3, 0x50, 0x01]);
        rom[at + 4..at + 0x34].copy_from_slice(&LOGO);
        rom[at + 0x34..at + 0x34 + title.len()].copy_from_slice(title);
        rom[at + 0x47] = cartridge_type;
        rom[at + 0x48] = rom_size;
        rom[at + 0x49] = ram;
    }

    /// Pokemon Crystal's title area: an 11-character title, a game code, and the Color-only flag.
    const CRYSTAL: &[u8; 16] = b"PM_CRYSTAL\0BYTE\xC0";

    #[test]
    fn the_title_is_as_long_as_the_flag_and_the_game_code_leave_it() {
        let crystal: GbHeader = read_back(&rom(CRYSTAL, 0x10, 6, 3));
        assert_eq!(crystal.title_text().as_deref(), Some("PM_CRYSTAL"));
        assert_eq!((crystal.game_code().as_deref(), crystal.cgb_flag()), (Some("BYTE"), 0xC0));

        // A 15-character title beside the flag, whose last four characters are no game code.
        let yellow: GbHeader = read_back(&rom(b"POKEMON YELLOW\0\x80", 0x1B, 5, 3));
        assert_eq!((yellow.title_text().as_deref(), yellow.game_code()), (Some("POKEMON YELLOW"), None));

        // Sixteen bytes on an old cartridge, whose last four can look like a code.
        let mario: GbHeader = read_back(&rom(b"SUPER MARIOLAND\0", 0x01, 1, 0));
        assert_eq!((mario.title_text().as_deref(), mario.game_code()), (Some("SUPER MARIOLAND"), None));
    }

    #[test]
    fn the_header_checksum_is_the_boot_roms() {
        let mut bytes = rom(b"TETRIS", 0, 0, 0);
        let header: GbHeader = read_back(&bytes);
        assert!(!header.header_checksum_matches());
        bytes[0x14D] = header.computed_header_checksum();
        assert!(read_back::<GbHeader>(&bytes).header_checksum_matches());
    }

    #[test]
    fn tpp1_keeps_its_four_bytes_past_the_header() {
        let mut bytes = rom(b"TPP1TEST", 0xBC, 1, 0xC1);
        bytes[0x14A] = 0x65;
        bytes[0x150..0x154].copy_from_slice(&[1, 0, 2, 0x0D]);
        let header: GbHeader = read_back(&bytes);
        assert_eq!(header.tpp1, Some(Tpp1 { major: 1, minor: 0, ram_size: 2, features: 0x0D }));
        assert_eq!(header.to_bytes().len(), 0x54);
    }

    #[test]
    fn an_mmm01_menu_in_the_last_32_kib_is_the_cartridges_header() {
        let mut bytes = vec![0u8; 0x2_0000];
        // A game's header at $0100, as the dump has it, and the menu's at the end.
        header_at(&mut bytes, 0x100, b"GAME ONE", 0x01, 2, 0);
        header_at(&mut bytes, 0x1_8100, b"MOMOCOL2", 0x0D, 2, 3);
        let menu: GbHeader = read_back(&bytes);
        assert_eq!(menu.location, GbLocation::Mmm01Menu { offset: 0x1_8100 });
        assert_eq!(menu.title_text().as_deref(), Some("MOMOCOL2"));
    }

    #[test]
    fn an_mbc1_multicart_has_a_second_game_at_bank_16() {
        let mut bytes = vec![0u8; 0x10_0000];
        header_at(&mut bytes, 0x100, b"BOMCOL", 0x01, 5, 0);
        assert_eq!(read_back::<GbHeader>(&bytes).location, GbLocation::First);
        header_at(&mut bytes, 0x4_0100, b"BOMBERMAN", 0x01, 3, 0);
        assert_eq!(read_back::<GbHeader>(&bytes).location, GbLocation::Mbc1Multicart);
    }

    #[test]
    fn what_is_not_a_game_boy_header_is_not_read() {
        let mut bytes = rom(b"TETRIS", 0, 0, 0);
        // The boot ROM checks the top half of the logo, and so does this.
        bytes[0x104 + 23] ^= 1;
        assert_eq!(GbHeader::read(&bytes), None);
        // The bottom half only a Game Boy checks.
        let mut bytes = rom(b"TETRIS", 0, 0, 0);
        bytes[0x104 + 24] ^= 1;
        assert!(GbHeader::read(&bytes).is_some());
        assert_eq!(GbHeader::read(&bytes[..0x14F]), None, "too short");
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<GbHeader>(2000, |noise: &mut Noise| {
            let len = [0x150, 0x8000, 0x1_0000, 0x4_0200][usize::from(noise.byte() & 3)];
            let mut file = noise.bytes(len);
            file[0x104..0x134].copy_from_slice(&LOGO);
            // Some of them TPP1, some of them an MMM01 with its menu at the end.
            if noise.byte() < 64 {
                file[0x147] = 0xBC;
                file[0x149] = 0xC1;
                file[0x14A] = 0x65;
            }
            if len >= 0x1_0000 && noise.byte() & 1 == 0 {
                let at = len - 0x8000 + 0x100;
                file[at + 4..at + 0x34].copy_from_slice(&LOGO);
                file[at + 0x47] = 0x0B + noise.byte() % 3;
            }
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::{Medium, Memory, MemoryType};

        use super::{CRYSTAL, header_at, rom};
        use crate::headers::gb::GbHeader;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(rom: &[u8]) -> Medium {
            let header: GbHeader = read_back(rom);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn pokemon_crystal_gives_the_pages_example() {
            let mut bytes = rom(CRYSTAL, 0x10, 6, 3);
            bytes[0x144..0x146].copy_from_slice(b"01");
            bytes[0x14A] = 0x01;
            bytes[0x14B] = 0x33;
            let expected = Medium::new(slug("gb"))
                .memory(Memory::new(MemoryType::Sram, 32_768))
                .clock(slug("mbc3"))
                .kind_key(8, "PM_CRYSTAL")
                .kind_key(9, "BYTE")
                .kind_key(10, "01")
                .kind_key(11, 0u64)
                .kind_key(12, "overseas")
                .kind_key(13, "only")
                .kind_key(14, false)
                .kind_key(15, "mbc3")
                .kind_key(16, 2_097_152u64);
            assert_eq!(medium(&bytes), expected);
            // The Japanese release: an MBC30 with 64 KiB.
            bytes[0x149] = 0x05;
            let japanese = medium(&bytes);
            assert_eq!(japanese.kind_keys.get(&15), Some(&"mbc30".into()));
            assert_eq!(japanese.save, Some(vec![Memory::new(MemoryType::Sram, 65_536)]));
        }

        #[test]
        fn tetris_has_an_old_licensee_and_keeps_no_save() {
            let mut bytes = rom(b"TETRIS", 0x00, 0, 0);
            bytes[0x14B] = 0x01;
            bytes[0x146] = 0x03;
            let expected = Medium::new(slug("gb"))
                .save(vec![])
                .kind_key(8, "TETRIS")
                .kind_key(10, 1u64)
                .kind_key(11, 0u64)
                .kind_key(12, "japan")
                .kind_key(13, "none")
                // $0146 says Super Game Boy, which counts only beside the new licensee's $33.
                .kind_key(14, false)
                .kind_key(15, "none")
                .kind_key(16, 32_768u64);
            assert_eq!(medium(&bytes), expected);
        }

        #[test]
        fn an_old_licensee_of_none_names_no_licensee() {
            let homebrew = medium(&rom(b"HOMEBREW", 0x00, 0, 0));
            assert_eq!(homebrew.kind_keys.get(&10), None);
        }

        #[test]
        fn the_memory_a_mapper_holds_itself_is_in_save() {
            let mbc2 = medium(&rom(b"ZELDA", 0x06, 2, 0));
            assert_eq!(mbc2.save, Some(vec![Memory::new(MemoryType::Sram, 512).width(4)]));
            let mbc7 = medium(&rom(b"KIRBY TNT\0\0KTNE\xC0", 0x22, 4, 0));
            let eeprom = Memory::new(MemoryType::Eeprom, 256).part("93LC56").width(16);
            assert_eq!(mbc7.save, Some(vec![eeprom]));
            assert_eq!(mbc7.kind_keys.get(&18), Some(&vec!["accelerometer"].into()));
            let command_master = medium(&rom(b"CMASTER\0\0\0\0KCEJ\xC0", 0x22, 4, 0));
            assert_eq!(command_master.save, mbc7.save);
            let mbc6 = medium(&rom(b"NET DE GET\0\0\0\0\0\xC0", 0x20, 4, 3));
            let flash = Memory::new(MemoryType::Flash, 1024 * 1024).part("MX29F008");
            assert_eq!(mbc6.save, Some(vec![Memory::new(MemoryType::Sram, 32_768), flash]));
        }

        #[test]
        fn ram_with_no_battery_keeps_no_save() {
            let mbc1 = medium(&rom(b"ALLEYWAY", 0x02, 1, 2));
            assert_eq!((mbc1.save, mbc1.kind_keys.get(&17)), (Some(vec![]), Some(&8192u64.into())));
        }

        #[test]
        fn a_header_that_disagrees_with_itself_says_nothing_of_its_save() {
            // A battery and RAM, and a size of none.
            assert_eq!(medium(&rom(b"BROKEN", 0x03, 1, 0)).save, None);
            // The 2 KiB no licensed cartridge has.
            assert_eq!(medium(&rom(b"HOMEBREW", 0x03, 1, 1)).save, None);
            // No mapper, and more than 32 KiB of ROM to reach.
            let unlicensed = medium(&rom(b"EXODUS", 0x00, 2, 0));
            assert_eq!(unlicensed.kind_keys.get(&15), None);
            // No mapper and 32 KiB by the header, on a file of 64 KiB, as Wisdom Tree's are.
            let mut wisdom_tree = rom(b"JOSHUA", 0x00, 0, 0);
            wisdom_tree.resize(0x1_0000, 0);
            let wisdom_tree = medium(&wisdom_tree);
            assert_eq!(
                (wisdom_tree.kind_keys.get(&15), wisdom_tree.kind_keys.get(&16)),
                (None, Some(&32_768u64.into()))
            );
            // A type Pan Docs does not list says nothing of the board, and its ROM size still reads.
            let unlisted = medium(&rom(b"UNLISTED", 0x44, 2, 0));
            assert_eq!(
                (unlisted.kind_keys.get(&15), unlisted.kind_keys.get(&16)),
                (None, Some(&131_072u64.into()))
            );
            assert_eq!(unlisted.save, None);
        }

        #[test]
        fn clocks_and_features_come_with_their_mappers() {
            let robopon = medium(&rom(b"ROBOPON", 0xFE, 5, 3));
            assert_eq!(robopon.clock, Some(slug("huc3")));
            assert_eq!(robopon.kind_keys.get(&18), Some(&vec!["infrared", "speaker"].into()));
            let tamagotchi = medium(&rom(b"TAMA5", 0xFD, 3, 0));
            assert_eq!((tamagotchi.clock, tamagotchi.save), (Some(slug("tc8521")), None));
            let pinball = medium(&rom(b"POKEMON PINBALL", 0x1E, 5, 2));
            assert_eq!(pinball.kind_keys.get(&18), Some(&vec!["rumble"].into()));
            let camera = medium(&rom(b"GAMEBOYCAMERA", 0xFC, 5, 4));
            assert_eq!(camera.kind_keys.get(&18), Some(&vec!["camera"].into()));
            // An MBC3 without its timer has no clock.
            assert_eq!(medium(&rom(b"POKEMON RED", 0x13, 5, 3)).clock, None);
        }

        #[test]
        fn tpp1_gives_its_ram_clock_and_rumble_from_its_own_bytes() {
            let mut bytes = rom(b"TPP1TEST", 0xBC, 1, 0xC1);
            bytes[0x14A] = 0x65;
            bytes[0x150..0x154].copy_from_slice(&[1, 0, 2, 0x0D]);
            let tpp1 = medium(&bytes);
            assert_eq!(tpp1.kind_keys.get(&15), Some(&"tpp1".into()));
            assert_eq!(tpp1.save, Some(vec![Memory::new(MemoryType::Sram, 16_384)]));
            assert_eq!(tpp1.clock, Some(slug("tpp1")));
            assert_eq!(tpp1.kind_keys.get(&18), Some(&vec!["rumble"].into()));
            assert_eq!(tpp1.kind_keys.get(&12), None, "$65 is TPP1's mark, not a destination");
            // TPP1's ROM goes past the 8 MiB of $08.
            bytes[0x148] = 0x0B;
            assert_eq!(medium(&bytes).kind_keys.get(&16), Some(&(64u64 << 20).into()));
        }

        #[test]
        fn a_second_header_names_the_board() {
            let mut multicart = vec![0u8; 0x10_0000];
            header_at(&mut multicart, 0x100, b"BOMCOL", 0x03, 5, 2);
            header_at(&mut multicart, 0x4_0100, b"BOMBERMAN", 0x01, 3, 0);
            assert_eq!(medium(&multicart).kind_keys.get(&15), Some(&"mbc1m".into()));

            let mut mmm01 = vec![0u8; 0x2_0000];
            header_at(&mut mmm01, 0x100, b"GAME ONE", 0x01, 2, 0);
            header_at(&mut mmm01, 0x1_8100, b"MOMOCOL2", 0x0D, 2, 3);
            let menu = medium(&mmm01);
            assert_eq!(menu.kind_keys.get(&15), Some(&"mmm01".into()));
            assert_eq!(menu.save, Some(vec![Memory::new(MemoryType::Sram, 32_768)]));
        }
    }
}
