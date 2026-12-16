//! Nintendo 64: the cartridge header at $00 and the boot code after it, and the
//! [`n64`](https://docs.1retro.com/specifications/media/n64/) medium they describe.
//!
//! A cartridge's first 64 bytes are its header, big-endian, and $40 to $FFF its boot code. A dump
//! keeps them in one of three byte orders, which the header's first word tells apart, as the crate's
//! identification tells them. [`N64Header`] holds each field as the console reads it, and records
//! the order the file used, so it gives back the file's own bytes.
//!
//! The header names no CIC, the lockout chip, but the boot code was made for one. The console's
//! boot ROM runs a checksum over the boot code with a seed the CIC gives it, and the CIC compares
//! the result with a value of its own. [`N64Header::read`] runs that checksum with each chip's seed,
//! and records whose value it meets as a [`BootCode`].
//!
//! [n64brew](https://n64brew.dev/wiki/ROM_Header) is the reference for every field. The checksum is
//! the one [jago85's PifChecksum](https://github.com/jago85/PifChecksum) gives, which n64brew links.
//! Each chip's seed and value are [ares's](https://github.com/ares-emulator/ares/blob/master/ares/n64/cic/cic.cpp),
//! which agree with n64brew's for every chip n64brew lists.

use super::HeaderReader;
use super::values::{code, jis_x_0201, unpadded};
use crate::source::Source;
use crate::{ByteOrder, Clock, Save, SaveKind};

/// The header's length, $00 to $3F.
const LEN: usize = 0x40;
/// The boot code: $40 to $FFF.
const BOOT_CODE: std::ops::Range<usize> = 0x40..0x1000;
/// The first word of every header, as the console reads it: the settings for the ROM's bus.
const PI_CONFIG: u32 = 0x8037_1240;
/// The constant the boot ROM's checksum multiplies by.
const MAGIC: u32 = 0x6C07_8965;

/// A Nintendo 64 cartridge header, $00 to $3F, with each field as the console reads it.
///
/// $00 is always $80371240, which is how the reader tells the file's byte order, so it is not kept:
/// [`to_bytes`](HeaderReader::to_bytes) writes it back, in that order.
///
/// ```
/// use rom_id::ByteOrder;
/// use rom_id::headers::{HeaderReader, n64::N64Header};
///
/// let mut rom = vec![0u8; 0x1000];
/// rom[..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
/// rom[0x20..0x2E].copy_from_slice(b"SUPER MARIO 64");
/// rom[0x3B..0x3F].copy_from_slice(b"NSME");
/// // The same ROM as a `.v64` keeps each pair of bytes swapped.
/// let v64: Vec<u8> = rom.chunks(2).flat_map(|pair| [pair[1], pair[0]]).collect();
/// let header = N64Header::read(&v64).unwrap();
/// assert_eq!(header.byte_order, ByteOrder::Swapped16);
/// assert_eq!((header.title_text().as_deref(), header.game_code().as_deref()), (Some("SUPER MARIO 64"), Some("NSME")));
/// assert_eq!(header.to_bytes(), &v64[..0x40]);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct N64Header {
    /// The order the file kept the ROM's bytes in. Not a field of the header.
    pub byte_order: ByteOrder,
    /// Which CIC's check the boot code at $40 passes. `None` where it passes none this crate knows,
    /// or where the file ends before $1000. Not a field of the header.
    pub boot_code: Option<BootCode>,
    /// $04: the clock rate, which libultra 2.0I and older read.
    pub clock_rate: u32,
    /// $08: the address the boot code jumps to.
    pub boot_address: u32,
    /// $0C: the libultra version the game was built with.
    pub libultra_version: [u8; 4],
    /// $10: the check code the boot code verifies over the megabyte after $1000.
    pub check_code: u64,
    /// $18: reserved.
    pub reserved_18: [u8; 8],
    /// $20: the title, ASCII or JIS X 0201, padded with spaces.
    pub title: [u8; 20],
    /// $34: reserved on a retail header. An advanced homebrew header gives what each controller port
    /// has plugged in, one byte to a port: see [`accessories`](N64Header::accessories).
    pub controllers: [u8; 4],
    /// $38: reserved.
    pub reserved_38: [u8; 3],
    /// $3B: the category, `N` for a cartridge and `C` for the cartridge half of an expandable game.
    pub category: u8,
    /// $3C: two characters naming the game, or `ED` on an advanced homebrew header.
    pub unique_code: [u8; 2],
    /// $3E: where the release was sold, by a letter.
    pub destination: u8,
    /// $3F: the ROM version on a retail header. An advanced homebrew header keeps its save type in
    /// the high nibble and its flags in the low one instead.
    pub version: u8,
}

/// Which CIC's check a boot code passes, which is the chip it was made for.
///
/// A pair of chips, one NTSC and one PAL, shares one boot code and one value, so the boot code
/// alone cannot tell them apart: [`N64Header::cic`] goes by the destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootCode {
    /// The CIC-NUS-5101, on the Aleck64 arcade board.
    Cic5101,
    /// The CIC-NUS-6101, which only Star Fox 64 has.
    Cic6101,
    /// The CIC-NUS-7102, which only Lylat Wars has.
    Cic7102,
    /// The CIC-NUS-6102 in NTSC, or the 7101 in PAL: most games.
    Cic6102Or7101,
    /// The CIC-NUS-6103 in NTSC, or the 7103 in PAL.
    Cic6103Or7103,
    /// The CIC-NUS-6105 in NTSC, or the 7105 in PAL.
    Cic6105Or7105,
    /// The CIC-NUS-6106 in NTSC, or the 7106 in PAL.
    Cic6106Or7106,
    /// The CIC-NUS-8303: the 64DD's retail boot code.
    Cic8303,
    /// The CIC-NUS-8401: the 64DD's development boot code.
    Cic8401,
}

/// Each chip, the seed it gives the boot ROM, and the value it expects back. Chips that share a
/// seed are next to each other, so the checksum is run once for each seed.
const CHIPS: [(BootCode, u8, u64); 9] = [
    (BootCode::Cic6101, 0x3F, 0x45CC_73EE_317A),
    (BootCode::Cic6102Or7101, 0x3F, 0xA536_C0F1_D859),
    (BootCode::Cic7102, 0x3F, 0x4416_0EC5_D9AF),
    (BootCode::Cic6103Or7103, 0x78, 0x586F_D470_9867),
    (BootCode::Cic6105Or7105, 0x91, 0x8618_A45B_C2D3),
    (BootCode::Cic6106Or7106, 0x85, 0x2BBA_D4E6_EB74),
    (BootCode::Cic5101, 0xAC, 0x93E9_83A8_F152),
    (BootCode::Cic8303, 0xDD, 0x32B2_94E2_AB90),
    (BootCode::Cic8401, 0xDD, 0x6EE8_D9E8_4970),
];

impl BootCode {
    /// The chip whose check `boot_code`, $40 to $FFF in the console's byte order, passes.
    fn of(boot_code: &[u8]) -> Option<BootCode> {
        let mut last: Option<(u8, u64)> = None;
        for (chip, seed, value) in CHIPS {
            let sum = match last {
                Some((same, sum)) if same == seed => sum,
                _ => checksum(boot_code, seed),
            };
            last = Some((seed, sum));
            if sum == value {
                return Some(chip);
            }
        }
        None
    }
}

impl HeaderReader for N64Header {
    /// Reads the header at the start of a ROM in any of its three byte orders, and finds the CIC
    /// its boot code was made for.
    ///
    /// The first word has to be $80371240 in one of the orders, as the crate's identification
    /// requires. A file shorter than $1000 still has a header, and no boot code to check.
    fn read(file: &[u8]) -> Option<Self> {
        N64Header::read_from(file)
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(&PI_CONFIG.to_be_bytes());
        bytes.extend_from_slice(&self.clock_rate.to_be_bytes());
        bytes.extend_from_slice(&self.boot_address.to_be_bytes());
        bytes.extend_from_slice(&self.libultra_version);
        bytes.extend_from_slice(&self.check_code.to_be_bytes());
        bytes.extend_from_slice(&self.reserved_18);
        bytes.extend_from_slice(&self.title);
        bytes.extend_from_slice(&self.controllers);
        bytes.extend_from_slice(&self.reserved_38);
        bytes.push(self.category);
        bytes.extend_from_slice(&self.unique_code);
        bytes.extend_from_slice(&[self.destination, self.version]);
        in_order(&bytes, self.byte_order)
    }
}

/// `bytes` swapped between the console's order and `order`, which is the same swap either way.
fn in_order(bytes: &[u8], order: ByteOrder) -> Vec<u8> {
    match order {
        ByteOrder::Native => bytes.to_vec(),
        ByteOrder::Swapped16 => bytes.chunks(2).flat_map(|pair| pair.iter().rev().copied()).collect(),
        ByteOrder::Swapped32 => bytes.chunks(4).flat_map(|word| word.iter().rev().copied()).collect(),
    }
}

/// The step the boot ROM's checksum repeats: the high word of `a` times `b`, less its low word, or
/// `a` where they are equal. A `b` of zero counts as `c`.
fn mix(a: u32, b: u32, c: u32) -> u32 {
    let b = if b == 0 { c } else { b };
    let product = u64::from(a) * u64::from(b);
    #[allow(clippy::cast_possible_truncation, reason = "the two halves of a 64-bit product")]
    let (high, low) = ((product >> 32) as u32, product as u32);
    match high.wrapping_sub(low) {
        0 => a,
        difference => difference,
    }
}

/// The 48-bit checksum the boot ROM runs over the boot code with a CIC's seed, as PifChecksum
/// gives it. `boot_code` is $40 to $FFF in the console's byte order: 1008 words.
fn checksum(boot_code: &[u8], seed: u8) -> u64 {
    // The word after the last is read, and never used.
    let word = |at: u32| {
        let at = at as usize * 4;
        boot_code.get(at..at + 4).map_or(0, |w| u32::from_be_bytes([w[0], w[1], w[2], w[3]]))
    };
    let mut buf = [MAGIC.wrapping_mul(u32::from(seed)).wrapping_add(1) ^ word(0); 16];
    let mut data = word(0);
    for round in 1..=1008 {
        let last = data;
        data = word(round - 1);
        let next = word(round);
        buf[0] = buf[0].wrapping_add(mix(1007u32.wrapping_sub(round), data, round));
        buf[1] = mix(buf[1], data, round);
        buf[2] ^= data;
        buf[3] = buf[3].wrapping_add(mix(data.wrapping_add(5), MAGIC, round));
        buf[9] = if last < data { mix(buf[9], data, round) } else { buf[9].wrapping_add(data) };
        let right = data.rotate_right(last & 0x1F);
        buf[4] = buf[4].wrapping_add(right);
        buf[7] = mix(buf[7], data.rotate_left(last & 0x1F), round);
        buf[6] = if data < buf[6] {
            buf[3].wrapping_add(buf[6]) ^ data.wrapping_add(round)
        } else {
            buf[4].wrapping_add(data) ^ buf[6]
        };
        let left = data.rotate_left(last >> 27);
        buf[5] = buf[5].wrapping_add(left);
        buf[8] = mix(buf[8], data.rotate_right(last >> 27), round);
        if round == 1008 {
            break;
        }
        buf[15] = mix(mix(buf[15], left, round), next.rotate_left(data >> 27), round);
        buf[14] = mix(mix(buf[14], right, round), next.rotate_right(data & 0x1F), round);
        buf[13] =
            buf[13].wrapping_add(data.rotate_right(data & 0x1F).wrapping_add(next.rotate_right(next & 0x1F)));
        buf[10] = mix(buf[10].wrapping_add(data), next, round);
        buf[11] = mix(buf[11] ^ data, next, round);
        buf[12] = buf[12].wrapping_add(buf[8] ^ data);
    }
    let mut sums = [buf[0]; 4];
    for (round, data) in (0..).zip(buf) {
        sums[0] = sums[0].wrapping_add(data.rotate_right(data & 0x1F));
        sums[1] = if data < sums[0] { sums[1].wrapping_add(data) } else { mix(sums[1], data, round) };
        sums[2] =
            if (data & 2) >> 1 == data & 1 { sums[2].wrapping_add(data) } else { mix(sums[2], data, round) };
        sums[3] = if data & 1 == 1 { sums[3] ^ data } else { mix(sums[3], data, round) };
    }
    (u64::from(mix(sums[0], sums[1], 16)) << 32 | u64::from(sums[3] ^ sums[2])) & 0xFFFF_FFFF_FFFF
}

impl N64Header {
    /// The header at the start of `file`, in any of the three byte orders, and the CIC its boot
    /// code passes where the file holds it. What [`read`](HeaderReader::read) and the crate's
    /// identification both read.
    pub(crate) fn read_from<S: Source + ?Sized>(file: &S) -> Option<Self> {
        let head = file.bytes(0, LEN)?;
        let byte_order = match u32::from_be_bytes(head[..4].try_into().ok()?) {
            0x8037_1240 => ByteOrder::Native,
            0x3780_4012 => ByteOrder::Swapped16,
            0x4012_3780 => ByteOrder::Swapped32,
            _ => return None,
        };
        let b = in_order(head, byte_order);
        let boot_code = file
            .bytes(BOOT_CODE.start as u64, BOOT_CODE.len())
            .and_then(|code| BootCode::of(&in_order(code, byte_order)));
        Some(N64Header {
            byte_order,
            boot_code,
            clock_rate: u32::from_be_bytes(b[0x04..0x08].try_into().ok()?),
            boot_address: u32::from_be_bytes(b[0x08..0x0C].try_into().ok()?),
            libultra_version: b[0x0C..0x10].try_into().ok()?,
            check_code: u64::from_be_bytes(b[0x10..0x18].try_into().ok()?),
            reserved_18: b[0x18..0x20].try_into().ok()?,
            title: b[0x20..0x34].try_into().ok()?,
            controllers: b[0x34..0x38].try_into().ok()?,
            reserved_38: b[0x38..0x3B].try_into().ok()?,
            category: b[0x3B],
            unique_code: [b[0x3C], b[0x3D]],
            destination: b[0x3E],
            version: b[0x3F],
        })
    }

    /// The memory the cartridge keeps its saves in, as the n64 page gives it.
    ///
    /// A retail header says nothing of it, so it comes from the crate's table of games, by the game
    /// code and version, as [`n64::cartridge`](crate::n64::cartridge) gives it: the chip, or none
    /// for a game the table holds without one. `None` for a game the table does not hold.
    ///
    /// An advanced homebrew header gives it in $3F's high nibble, by n64brew's numbers: 0 for none,
    /// and `None` for a number n64brew does not define.
    #[must_use]
    pub fn save(&self) -> Option<Vec<Save>> {
        if !self.homebrew() {
            return Some(self.retail()?.save.into_iter().collect());
        }
        let chip = |kind, size| Some(vec![Save::new(kind, size)]);
        match self.version >> 4 {
            0 => Some(vec![]),
            1 => chip(SaveKind::Eeprom, 512),
            2 => chip(SaveKind::Eeprom, 2048),
            3 => chip(SaveKind::Sram, 32_768),
            4 => chip(SaveKind::Sram, 98_304),
            5 => chip(SaveKind::Flash, 131_072),
            6 => chip(SaveKind::Sram, 131_072),
            _ => None,
        }
    }

    /// The Joybus clock: on a retail cartridge where the crate's table of games has one, which is
    /// Doubutsu no Mori alone, and on an advanced homebrew header where $3F's bit 0 asks for it.
    #[must_use]
    pub fn clock(&self) -> Option<Clock> {
        if self.homebrew() { (self.version & 1 != 0).then_some(Clock::Joybus) } else { self.retail()?.clock }
    }

    /// The crate's table's row for a retail header's game code and version.
    fn retail(&self) -> Option<crate::n64::N64Cartridge> {
        crate::n64::cartridge(&self.game_code()?, Some(self.version))
    }

    /// Whether this is n64brew's advanced homebrew header, which $3C's `ED` marks. Its $34 to $37
    /// and $3F say what no retail header does.
    #[must_use]
    pub fn homebrew(&self) -> bool {
        self.unique_code == *b"ED"
    }

    /// The title as text, decoded from JIS X 0201, without the spaces or $00 that pad it.
    #[must_use]
    pub fn title_text(&self) -> Option<String> {
        jis_x_0201(unpadded(&self.title, b" \0"))
    }

    /// The game code a label prints, $3B to $3E: category, game and destination, such as `NSME`.
    /// `None` where any of the four is not a capital letter or a digit.
    #[must_use]
    pub fn game_code(&self) -> Option<String> {
        code(&[self.category, self.unique_code[0], self.unique_code[1], self.destination])
    }

    /// The CIC the boot code was made for, by its number: `6102`, `7101`. A pair of chips shares a
    /// boot code, and the destination tells the NTSC chip from the PAL one. `None` where the boot
    /// code passes no check this crate knows, or the destination is NTSC and PAL in neither table.
    #[must_use]
    pub fn cic(&self) -> Option<&'static str> {
        let ntsc = || ntsc(self.destination);
        Some(match self.boot_code? {
            BootCode::Cic5101 => "5101",
            BootCode::Cic6101 => "6101",
            BootCode::Cic7102 => "7102",
            BootCode::Cic8303 => "8303",
            BootCode::Cic8401 => "8401",
            BootCode::Cic6102Or7101 => pick(ntsc()?, "6102", "7101"),
            BootCode::Cic6103Or7103 => pick(ntsc()?, "6103", "7103"),
            BootCode::Cic6105Or7105 => pick(ntsc()?, "6105", "7105"),
            BootCode::Cic6106Or7106 => pick(ntsc()?, "6106", "7106"),
        })
    }

    /// What the advanced homebrew header says is plugged into each port, $34 to $37: an accessory's
    /// slug, or `None` for no information, nothing, a plain controller, or a value n64brew does not
    /// list. Empty on a retail header, whose bytes there are reserved.
    #[must_use]
    pub fn accessories(&self) -> Vec<&'static str> {
        if !self.homebrew() {
            return Vec::new();
        }
        self.controllers
            .iter()
            .filter_map(|&port| match port {
                0x01 => Some("rumble-pak"),
                0x02 => Some("controller-pak"),
                0x03 => Some("transfer-pak"),
                0x80 => Some("mouse"),
                0x81 => Some("vru"),
                0x82 => Some("gamecube-controller"),
                0x83 => Some("randnet-keyboard"),
                0x84 => Some("gamecube-keyboard"),
                _ => None,
            })
            .collect()
    }
}

/// The first of two values where `first` holds, the second otherwise.
fn pick(first: bool, a: &'static str, b: &'static str) -> &'static str {
    if first { a } else { b }
}

/// Whether a destination's consoles are NTSC, by the letter at $3E. `None` for one that is not
/// settled: `A`, which n64brew reads as every region, and Brazil and China, which sold no retail
/// cartridges of their own to say.
fn ntsc(destination: u8) -> Option<bool> {
    match destination {
        b'E' | b'J' | b'N' | b'K' | b'G' => Some(true),
        b'P' | b'X' | b'Y' | b'Z' | b'D' | b'F' | b'I' | b'S' | b'H' | b'W' | b'U' | b'L' => Some(false),
        _ => None,
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::N64Header;
    use crate::headers::values::{clock, memories, slug, slug_set};

    /// The slug for the destination letter at $3E, as the page lists them. `A` and the letters
    /// the page does not list give none.
    pub(crate) fn destination(letter: u8) -> Option<&'static str> {
        Some(match letter {
            b'U' => "australia",
            b'B' => "brazil",
            b'N' => "canada",
            b'C' => "china",
            b'P' | b'X' | b'Y' | b'Z' => "europe",
            b'F' => "france",
            b'G' => "gateway-ntsc",
            b'L' => "gateway-pal",
            b'D' => "germany",
            b'I' => "italy",
            b'J' => "japan",
            b'K' => "korea",
            b'H' => "netherlands",
            b'E' => "north-america",
            b'W' => "scandinavia",
            b'S' => "spain",
            _ => return None,
        })
    }

    /// The `n64` medium a cartridge header describes, keys 8 to 14 as the page defines them.
    ///
    /// `cic` is the chip whose check the boot code passes, as [`N64Header::cic`] tells it.
    ///
    /// On a retail header, `save` and `clock` come from the crate's table of games, looked up by
    /// the game code and version, as the page allows. A game the table does not hold leaves both
    /// out. The table knows whether a game uses a Controller Pak, and no other accessory, so
    /// `accessories` is left out rather than written as a set known to be short. `expansion_pak`
    /// is in no retail header and no table here.
    ///
    /// On an advanced homebrew header, $3F gives `save`, `clock` and `expansion_pak`, and $34 to
    /// $37 give `accessories`. `version` is left out, as $3F is no version there.
    impl From<&N64Header> for Medium {
        fn from(header: &N64Header) -> Medium {
            let mut medium = Medium::new(slug("n64"));
            if let Some(title) = header.title_text() {
                medium = medium.kind_key(8, title);
            }
            let game_code = header.game_code();
            if let Some(game_code) = &game_code {
                medium = medium.kind_key(9, game_code.as_str());
            }
            if let Some(destination) = destination(header.destination) {
                medium = medium.kind_key(10, destination);
            }
            if !header.homebrew() {
                medium = medium.kind_key(11, header.version);
            }
            if let Some(cic) = header.cic() {
                medium = medium.kind_key(12, cic);
            }
            if header.homebrew() {
                medium = homebrew(medium, header);
            }
            if let Some(chip) = header.clock() {
                medium = medium.clock(clock(chip));
            }
            medium.save(memories(header.save()))
        }
    }

    /// The keys only an advanced homebrew header has: its Expansion Pak from $3F, and its
    /// accessories from $34 to $37.
    fn homebrew(mut medium: Medium, header: &N64Header) -> Medium {
        if let Some(accessories) = slug_set(header.accessories()) {
            medium = medium.kind_key(13, accessories);
        }
        let expansion_pak = match (header.version >> 2) & 3 {
            1 => Some("unused"),
            2 => Some("recommended"),
            3 => Some("required"),
            // 0 says nothing either way.
            _ => None,
        };
        if let Some(expansion_pak) = expansion_pak {
            medium = medium.kind_key(14, expansion_pak);
        }
        medium
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A ROM of `len` bytes in the console's order with a header: this title, game code and
    /// version, and the rest as a retail cartridge has it.
    fn rom(len: usize, title: &[u8], game_code: &[u8], version: u8) -> Vec<u8> {
        let mut rom = vec![0u8; len];
        rom[..0x10].copy_from_slice(&[
            0x80, 0x37, 0x12, 0x40, 0x00, 0x00, 0x00, 0x0F, 0x80, 0x24, 0x60, 0x00, 0x00, 0x00, 0x14, 0x49,
        ]);
        rom[0x10..0x18].copy_from_slice(&0x635A_2BFF_8B02_2326u64.to_be_bytes());
        rom[0x20..0x34].fill(b' ');
        rom[0x20..0x20 + title.len()].copy_from_slice(title);
        rom[0x3B..0x3F].copy_from_slice(game_code);
        rom[0x3F] = version;
        rom
    }

    /// The same ROM in another byte order.
    fn ordered(rom: &[u8], order: ByteOrder) -> Vec<u8> {
        in_order(rom, order)
    }

    #[test]
    fn a_header_reads_its_fields() {
        let header: N64Header = read_back(&rom(0x1000, b"SUPER MARIO 64", b"NSME", 0));
        assert_eq!(header.byte_order, ByteOrder::Native);
        assert_eq!(
            (header.clock_rate, header.boot_address, header.check_code),
            (0xF, 0x8024_6000, 0x635A_2BFF_8B02_2326)
        );
        assert_eq!(header.libultra_version, *b"\0\0\x14I");
        assert_eq!(header.title_text().as_deref(), Some("SUPER MARIO 64"));
        assert_eq!(header.game_code().as_deref(), Some("NSME"));
        assert!(!header.homebrew());
    }

    #[test]
    fn every_byte_order_reads_the_same_header_and_gives_its_own_bytes_back() {
        let z64 = rom(0x1000, b"ZELDA MAJORA'S MASK", b"NZSE", 1);
        let native: N64Header = read_back(&z64);
        for order in [ByteOrder::Swapped16, ByteOrder::Swapped32] {
            let file = ordered(&z64, order);
            let header: N64Header = read_back(&file);
            assert_eq!(header, N64Header { byte_order: order, ..native });
        }
    }

    #[test]
    fn the_checksum_is_pifchecksums() {
        // Values from jago85's PifChecksum, built from its source, over boot codes made here.
        let zeros = vec![0u8; 0xFC0];
        let pattern: Vec<u8> = (0..0xFC0u32).map(|i| (i * 7 + 3).to_le_bytes()[0]).collect();
        let expected = [
            (0x3F, 0x2982_AD8C_201D, 0x25B1_2A31_7036),
            (0x78, 0xB30F_78D0_CAD9, 0xCB17_211E_44DD),
            (0x91, 0x3108_5BBE_1381, 0x16BD_3E39_F1BB),
            (0x85, 0xBB2A_F8DB_9C3A, 0xF05E_5AD3_32D9),
            (0xAC, 0x3B49_2E70_5C47, 0x3E7D_DF65_E145),
            (0xDD, 0x81AE_C452_3E0F, 0x180B_79AA_7442),
        ];
        for (seed, of_zeros, of_pattern) in expected {
            assert_eq!(checksum(&zeros, seed), of_zeros, "zeros, seed {seed:02X}");
            assert_eq!(checksum(&pattern, seed), of_pattern, "pattern, seed {seed:02X}");
        }
    }

    #[test]
    fn a_boot_code_that_passes_no_check_names_no_chip() {
        let header: N64Header = read_back(&rom(0x1000, b"HOMEBREW", b"NEDE", 0));
        assert_eq!((header.boot_code, header.cic()), (None, None));
        // Too short for a boot code, and still a header.
        let header: N64Header = read_back(&rom(0x40, b"SHORT", b"NSHE", 0));
        assert_eq!(header.boot_code, None);
    }

    #[test]
    fn the_destination_tells_the_ntsc_chip_of_a_pair_from_the_pal_one() {
        let mut header: N64Header = read_back(&rom(0x1000, b"SUPER MARIO 64", b"NSME", 0));
        // No boot code a test can build meets a chip's value, so the fact is set by hand.
        header.boot_code = Some(BootCode::Cic6102Or7101);
        assert_eq!(header.cic(), Some("6102"));
        header.destination = b'P';
        assert_eq!(header.cic(), Some("7101"));
        header.destination = b'A';
        assert_eq!(header.cic(), None, "every region is neither");
        header.boot_code = Some(BootCode::Cic7102);
        assert_eq!(header.cic(), Some("7102"), "a chip with no twin needs no destination");
    }

    #[test]
    fn a_homebrew_header_names_what_is_plugged_into_each_port() {
        let mut bytes = rom(0x1000, b"HOMEBREW", b"NEDE", 0x32);
        bytes[0x34..0x38].copy_from_slice(&[0x01, 0x02, 0x00, 0x7F]);
        let header: N64Header = read_back(&bytes);
        assert!(header.homebrew());
        assert_eq!(header.accessories(), ["rumble-pak", "controller-pak"]);
        // A retail header's bytes there are reserved, whatever they hold.
        bytes[0x3C..0x3E].copy_from_slice(b"SM");
        assert_eq!(read_back::<N64Header>(&bytes).accessories(), Vec::<&str>::new());
    }

    #[test]
    fn what_is_not_an_n64_header_is_not_read() {
        let mut bytes = rom(0x1000, b"SUPER MARIO 64", b"NSME", 0);
        bytes[3] = 0x41;
        assert_eq!(N64Header::read(&bytes), None, "the first word is the bus's settings");
        assert_eq!(N64Header::read(&rom(0x1000, b"", b"NSME", 0)[..0x3F]), None, "too short");
        assert_eq!(N64Header::read(b"NES\x1A\x02\x01\0\0\0\0\0\0\0\0\0\0"), None);
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<N64Header>(300, |noise: &mut Noise| {
            let len = [0x40, 0x800, 0x1000, 0x2000][usize::from(noise.byte() & 3)];
            let mut file = noise.bytes(len);
            file[..4].copy_from_slice(&PI_CONFIG.to_be_bytes());
            let order = [ByteOrder::Native, ByteOrder::Swapped16, ByteOrder::Swapped32]
                [usize::from(noise.byte() % 3)];
            in_order(&file, order)
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::{Medium, Memory, MemoryType};

        use super::rom;
        use crate::headers::HeaderReader;
        use crate::headers::n64::{BootCode, N64Header};
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(header: &N64Header) -> Medium {
            let medium = Medium::from(header);
            conforms(&medium);
            medium
        }

        #[test]
        fn super_mario_64_gives_the_pages_example() {
            let mut header: N64Header = read_back(&rom(0x1000, b"SUPER MARIO 64", b"NSME", 0));
            header.boot_code = Some(BootCode::Cic6102Or7101);
            let expected = Medium::new(slug("n64"))
                .memory(Memory::new(MemoryType::Eeprom, 512))
                .kind_key(8, "SUPER MARIO 64")
                .kind_key(9, "NSME")
                .kind_key(10, "north-america")
                .kind_key(11, 0u64)
                .kind_key(12, "6102");
            assert_eq!(medium(&header), expected);
        }

        #[test]
        fn the_table_answers_for_a_retail_header_and_says_when_it_cannot() {
            // Mortal Kombat Trilogy: in the table, with no chip.
            let trilogy = medium(&read_back(&rom(0x1000, b"MORTAL KOMBAT", b"NMKE", 0)));
            assert_eq!(trilogy.save, Some(vec![]));
            // Doubutsu no Mori: flash, and the one retail clock.
            let mori = medium(&read_back(&rom(0x1000, b"DOUBUTSUNOMORI", b"NAFJ", 0)));
            assert_eq!(mori.save, Some(vec![Memory::new(MemoryType::Flash, 131_072)]));
            assert_eq!(mori.clock, Some(slug("joybus")));
            // Hoshi no Kirby 64: the version decides.
            let kirby = |version| medium(&read_back(&rom(0x1000, b"KIRBY64", b"NK4J", version))).save;
            assert_eq!(kirby(0), Some(vec![Memory::new(MemoryType::Sram, 32_768)]));
            assert_eq!(kirby(2), Some(vec![Memory::new(MemoryType::Eeprom, 2048)]));
            // A game the table does not hold says nothing of its save.
            let unknown = medium(&read_back(&rom(0x1000, b"NOBODY", b"NQQE", 0)));
            assert_eq!((unknown.save, unknown.clock), (None, None));
            assert_eq!(unknown.kind_keys.get(&13), None, "no retail accessories");
        }

        #[test]
        fn a_homebrew_header_gives_its_save_clock_accessories_and_expansion_pak() {
            let mut bytes = rom(0x1000, b"HOMEBREW", b"NEDE", 0x5B);
            bytes[0x34..0x38].copy_from_slice(&[0x02, 0x01, 0x82, 0xFF]);
            let header: N64Header = read_back(&bytes);
            let expected = Medium::new(slug("n64"))
                .memory(Memory::new(MemoryType::Flash, 131_072))
                .clock(slug("joybus"))
                .kind_key(8, "HOMEBREW")
                .kind_key(9, "NEDE")
                .kind_key(10, "north-america")
                .kind_key(13, vec!["controller-pak", "gamecube-controller", "rumble-pak"])
                .kind_key(14, "recommended");
            assert_eq!(medium(&header), expected);
            // No save type is an empty save, and a type past n64brew's list is none at all.
            bytes[0x3F] = 0x00;
            assert_eq!(medium(&read_back(&bytes)).save, Some(vec![]));
            bytes[0x3F] = 0x70;
            assert_eq!(medium(&read_back(&bytes)).save, None);
        }

        #[test]
        fn a_code_or_destination_the_page_does_not_take_is_left_out() {
            // A homebrew header with no region: $00 as its destination.
            let mut bytes = rom(0x1000, b"", b"NED\0", 0x10);
            bytes[0x20..0x34].fill(b' ');
            let header = N64Header::read(&bytes).unwrap();
            let medium = medium(&header);
            assert_eq!(
                (medium.kind_keys.get(&8), medium.kind_keys.get(&9), medium.kind_keys.get(&10)),
                (None, None, None)
            );
            assert_eq!(medium.save, Some(vec![Memory::new(MemoryType::Eeprom, 512)]));
            // `A`, every region, keeps its letter in the code and has no destination.
            let all = self::medium(&read_back(&rom(0x1000, b"WORLDWIDE", b"NWWA", 0)));
            assert_eq!((all.kind_keys.get(&9), all.kind_keys.get(&10)), (Some(&"NWWA".into()), None));
        }
    }
}
