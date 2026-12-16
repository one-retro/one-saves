//! Mega Drive, Genesis, 32X and Pico: the cartridge header at $100, and the
//! [`genesis`](https://docs.1retro.com/specifications/media/genesis/) medium it describes.
//!
//! Every cartridge carries its header at $100 to $1FF. A console with TMSS refuses one that does not
//! start with `SEGA` there or a byte later, and nothing checks the rest. A 32X cartridge and a Pico
//! cartridge carry the same header with their own system type, so one type serves the three. A
//! Mega-CD disc carries one too, behind a volume header of its own, and is another kind:
//! [`GenesisHeader::read`] leaves it alone.
//!
//! [plutiedev](https://plutiedev.com/rom-header) is the reference for every field.

use super::HeaderReader;
use super::values::{ascii, shift_jis, unpadded};
use crate::source::Source;
use crate::{Lane, Save, SaveKind};

/// Where the header sits in the ROM.
const AT: u64 = 0x100;
/// The header's length, $100 to $1FF.
const LEN: usize = 0x100;
/// What a Mega-CD disc's first sector opens with: the volume header's disc type, for a game disc
/// and a boot disc. Behind it, at $100, is a header laid out like a cartridge's.
const DISCS: [&[u8]; 2] = [b"SEGADISCSYSTEM", b"SEGABOOTDISC"];

/// A Mega Drive cartridge header, $100 to $1FF, every field as the console's 68000 reads it.
///
/// ```
/// use rom_id::headers::{HeaderReader, genesis::GenesisHeader};
///
/// let mut rom = vec![b' '; 0x8_0000];
/// rom[0x100..0x10C].copy_from_slice(b"SEGA GENESIS");
/// rom[0x150..0x168].copy_from_slice(b"SONIC THE      HEDGEHOG ");
/// let sonic = GenesisHeader::read(&rom).unwrap();
/// assert_eq!(sonic.overseas_title_text().as_deref(), Some("SONIC THE      HEDGEHOG"));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GenesisHeader {
    /// Whether the file holds the header with each pair of bytes swapped, as the dumps of Triple
    /// Play 96 and its Gold Edition do. Not a field of the header: the fields here are in the
    /// console's order, and [`to_bytes`](HeaderReader::to_bytes) swaps them back.
    pub swapped: bool,
    /// $100: the system type, such as `SEGA MEGA DRIVE` or `SEGA GENESIS`, padded with spaces.
    pub system_type: [u8; 16],
    /// $110: the copyright line, `(C)SEGA 1991.APR`: a maker, a year and a month.
    pub copyright: [u8; 16],
    /// $120: the title for Japan, ASCII or Shift JIS, padded with spaces.
    pub domestic_title: [u8; 48],
    /// $150: the title for elsewhere, ASCII padded with spaces.
    pub overseas_title: [u8; 48],
    /// $180: the serial, `GM MK-1079 -00`: a type, a product number and a revision.
    pub serial: [u8; 14],
    /// $18E: the sum of every word from $200 to the ROM's end, which some games check at boot.
    pub checksum: u16,
    /// $190: the devices the game supports, a letter each, padded with spaces.
    pub devices: [u8; 16],
    /// $1A0: the ROM's first address, $000000.
    pub rom_start: u32,
    /// $1A4: the ROM's last address.
    pub rom_end: u32,
    /// $1A8: the console's RAM's first address, $FF0000.
    pub ram_start: u32,
    /// $1AC: the console's RAM's last address, $FFFFFF.
    pub ram_end: u32,
    /// $1B0: the extra memory, an `RA` block or spaces. See
    /// [`backup_ram`](GenesisHeader::backup_ram).
    pub extra_memory: [u8; 12],
    /// $1BC: the Mega Modem's field, `MO` and the game's number for matchmaking, or spaces.
    pub modem: [u8; 12],
    /// $1C8: reserved, and spaces, except that `SV` at its start marks a cartridge with an SVP.
    pub reserved: [u8; 40],
    /// $1F0: the regions, as letters or as one hex digit, padded with spaces.
    pub regions: [u8; 3],
    /// $1F3: reserved, and spaces, except where a region spelled out runs on into it.
    pub reserved_end: [u8; 13],
}

/// The maker in a copyright line laid out as `(C)SEGA 1991.APR`, as a Mega Drive cartridge and a
/// Mega-CD disc both hold it at $110: what follows `(C)`, up to the first space or to where a year
/// of four digits and a `.` starts, whichever comes first.
///
/// The layout gives the maker four characters, but licensees wrote longer ones: `(C)T-145` runs
/// into the year's place, and `(C)KONAMI 1994` pushes the year out of it. Stopping at a space or a
/// year keeps what is there, as the Genesis page asks. `None` where the line does not open with
/// `(C)`, or the maker is empty or not printable ASCII.
#[must_use]
pub fn maker_in(copyright: &[u8; 16]) -> Option<String> {
    if !copyright[..3].eq_ignore_ascii_case(b"(C)") {
        return None;
    }
    let rest = &copyright[3..];
    let year = |at: usize| {
        rest.get(at..at + 5).is_some_and(|y| y[..4].iter().all(u8::is_ascii_digit) && y[4] == b'.')
    };
    let end = (0..rest.len()).find(|&at| rest[at] == b' ' || rest[at] == 0 || year(at)).unwrap_or(rest.len());
    ascii(&rest[..end])
}

impl HeaderReader for GenesisHeader {
    /// Reads the header at $100 of a ROM dump, as a `.bin` or `.md` file holds it.
    ///
    /// The header has to start with `SEGA` at $100 or $101, as TMSS requires. A header that reads
    /// `ESAG` there is in swapped pairs, and is read swapped back. A file that opens with a
    /// Mega-CD's volume header is a disc's first sector, and is not read. A `.smd` dump interleaves
    /// its bytes in blocks of 16 KiB behind a copier's header, so it has to be put back in order
    /// first.
    fn read(file: &[u8]) -> Option<Self> {
        GenesisHeader::read_from(file)
    }

    fn offset(&self) -> u64 {
        AT
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(&self.system_type);
        bytes.extend_from_slice(&self.copyright);
        bytes.extend_from_slice(&self.domestic_title);
        bytes.extend_from_slice(&self.overseas_title);
        bytes.extend_from_slice(&self.serial);
        bytes.extend_from_slice(&self.checksum.to_be_bytes());
        bytes.extend_from_slice(&self.devices);
        for address in [self.rom_start, self.rom_end, self.ram_start, self.ram_end] {
            bytes.extend_from_slice(&address.to_be_bytes());
        }
        bytes.extend_from_slice(&self.extra_memory);
        bytes.extend_from_slice(&self.modem);
        bytes.extend_from_slice(&self.reserved);
        bytes.extend_from_slice(&self.regions);
        bytes.extend_from_slice(&self.reserved_end);
        if self.swapped {
            for pair in bytes.as_chunks_mut::<2>().0 {
                pair.swap(0, 1);
            }
        }
        bytes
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

/// A 32-bit big-endian number at `at` in `block`.
fn be32(block: &[u8; LEN], at: usize) -> u32 {
    u32::from_be_bytes([block[at], block[at + 1], block[at + 2], block[at + 3]])
}

/// The three-letter months the copyright line ends with, from January.
const MONTHS: [&[u8; 3]; 12] =
    [b"JAN", b"FEB", b"MAR", b"APR", b"MAY", b"JUN", b"JUL", b"AUG", b"SEP", b"OCT", b"NOV", b"DEC"];

/// The regions the genesis page names spelled out at $1F0, and the bit of the letter each stands
/// for.
const SPELLED_REGIONS: [(&[u8], u8); 3] = [(b"JAPAN", 0x1), (b"USA", 0x4), (b"EUROPE", 0x8)];

/// The console variants a region field names, as bits in the terms of the console's version
/// register: 60 Hz domestic (bit 0), 50 Hz domestic (bit 1), 60 Hz overseas (bit 2) and 50 Hz
/// overseas (bit 3). A Mega Drive cartridge and a Mega-CD disc both hold the field at $1F0, and
/// both are read by this, as the Genesis page's "Regions" reads it.
///
/// `field` is $1F0 to $1FF: the field's three bytes, and the thirteen after them that a region
/// spelled out runs on into.
///
/// - `JAPAN`, `USA` or `EUROPE`, with nothing else in `field` but the spaces and $00 around it,
///   is the letter it stands for. These are the forms the page names.
/// - Otherwise the three bytes at $1F0 alone count, without their spaces and $00. One hex digit,
///   `0` to `9` or `A` to `F`, is a bit for each variant, except `E`, which is the letter, as
///   plutiedev, Genesis Plus GX and ares read it. Anything else is letters in any order: `J` or
///   `K` for Japan, `U` for the Americas and `E` for Europe.
///
/// `None` where the three bytes hold any other character, even beside letters it knows, and for a
/// field of nothing but padding. The page writes the letters as capitals and names no other case,
/// so a small letter is another character, and so are `JAP` and `EUR`, which the page does not
/// name.
#[must_use]
pub fn region_bits_in(field: &[u8; 16]) -> Option<u8> {
    let padding = |byte: &u8| *byte == b' ' || *byte == 0;
    let start = field.iter().position(|byte| !padding(byte))?;
    let word = unpadded(&field[start..], b" \0");
    if let Some(&(_, bit)) = SPELLED_REGIONS.iter().find(|(name, _)| word == *name) {
        return Some(bit);
    }
    let characters: Vec<u8> = field[..3].iter().copied().filter(|byte| !padding(byte)).collect();
    match characters[..] {
        [] => None,
        [digit @ (b'0'..=b'9' | b'A'..=b'D' | b'F')] => {
            char::from(digit).to_digit(16).and_then(|bits| u8::try_from(bits).ok())
        }
        _ => characters.iter().try_fold(0u8, |bits, &letter| match letter {
            b'J' | b'K' => Some(bits | 0x1),
            b'U' => Some(bits | 0x4),
            b'E' => Some(bits | 0x8),
            _ => None,
        }),
    }
}

/// The system types the page lists, by $100's text without its padding.
const SYSTEM_TYPES: [(&str, &str); 11] = [
    ("SEGA MEGA DRIVE", "mega-drive"),
    ("SEGA GENESIS", "genesis"),
    ("SEGA 32X", "32x"),
    ("SEGA PICO", "pico"),
    ("SEGA TERA68K", "tera68k"),
    ("SEGA TERA286", "tera286"),
    ("SEGA SSF", "ssf"),
    ("SEGA SSF2", "ssf2"),
    ("SEGA MEGASD", "megasd"),
    ("SEGA EVERDRIVE", "everdrive"),
    ("SEGA MEGAWIFI", "megawifi"),
];

impl GenesisHeader {
    /// The cartridge header at $100 of `file`, as [`read`](HeaderReader::read) gives it: what the
    /// crate's identification reads too.
    pub(crate) fn read_from<S: Source + ?Sized>(file: &S) -> Option<Self> {
        let raw: &[u8; LEN] = file.array(AT)?;
        if DISCS.iter().any(|disc| file.holds(0, disc)) {
            return None;
        }
        let swapped = raw.starts_with(b"ESAG");
        let block = if swapped { swap_pairs(raw) } else { *raw };
        if !(block.starts_with(b"SEGA") || block[1..].starts_with(b"SEGA")) {
            return None;
        }
        Some(GenesisHeader { swapped, ..GenesisHeader::parse(&block) })
    }

    /// The system type's slug, as the genesis page lists them: `genesis` for `SEGA GENESIS`, `32x`
    /// for `SEGA 32X`, `pico` for `SEGA PICO`. `None` for a system type the page does not list.
    #[must_use]
    pub fn system_type_slug(&self) -> Option<&'static str> {
        let text = self.system_type_text()?;
        SYSTEM_TYPES.iter().find(|(name, _)| *name == text).map(|&(_, slug)| slug)
    }

    /// The header in `block`, $100 to $1FF in the console's order, whatever its first bytes say.
    ///
    /// [`read`](HeaderReader::read) checks those first. A Mega-CD disc's header at $100 is laid out
    /// the same way, and another family's reader can take it from here.
    #[must_use]
    pub(crate) fn parse(block: &[u8; LEN]) -> GenesisHeader {
        let field = |at: usize, len: usize| &block[at..at + len];
        GenesisHeader {
            swapped: false,
            system_type: field(0x00, 16).try_into().expect("16 bytes"),
            copyright: field(0x10, 16).try_into().expect("16 bytes"),
            domestic_title: field(0x20, 48).try_into().expect("48 bytes"),
            overseas_title: field(0x50, 48).try_into().expect("48 bytes"),
            serial: field(0x80, 14).try_into().expect("14 bytes"),
            checksum: u16::from_be_bytes([block[0x8E], block[0x8F]]),
            devices: field(0x90, 16).try_into().expect("16 bytes"),
            rom_start: be32(block, 0xA0),
            rom_end: be32(block, 0xA4),
            ram_start: be32(block, 0xA8),
            ram_end: be32(block, 0xAC),
            extra_memory: field(0xB0, 12).try_into().expect("12 bytes"),
            modem: field(0xBC, 12).try_into().expect("12 bytes"),
            reserved: field(0xC8, 40).try_into().expect("40 bytes"),
            regions: field(0xF0, 3).try_into().expect("3 bytes"),
            reserved_end: field(0xF3, 13).try_into().expect("13 bytes"),
        }
    }

    /// The system type without the spaces around it, `SEGA GENESIS`. Namco's and Masaya's games
    /// put a space before it, which TMSS allows.
    #[must_use]
    pub fn system_type_text(&self) -> Option<String> {
        let end = unpadded(&self.system_type, b" \0");
        let start = end.iter().position(|&byte| byte != b' ').unwrap_or(end.len());
        ascii(&end[start..])
    }

    /// The title for Japan as text, without the spaces and $00 that pad it, where every character
    /// is one Shift JIS writes in one byte: ASCII, with $5C a backslash and $7E a tilde, and
    /// halfwidth katakana. A title with a two-byte character is `None` here, as is one that is
    /// only padding. The medium decodes it whole.
    #[must_use]
    pub fn domestic_title_text(&self) -> Option<String> {
        shift_jis(unpadded(&self.domestic_title, b" \0"))
    }

    /// The title for elsewhere as text, without the spaces and $00 that pad it. `None` where that
    /// leaves nothing or a byte that is not printable ASCII.
    #[must_use]
    pub fn overseas_title_text(&self) -> Option<String> {
        ascii(unpadded(&self.overseas_title, b" \0"))
    }

    /// The maker in the copyright line, such as `SEGA` or `T-50`: see [`maker_in`].
    #[must_use]
    pub fn maker(&self) -> Option<String> {
        maker_in(&self.copyright)
    }

    /// The year and month in the copyright line, `1991` and `4` for `1991.APR`: four digits at
    /// $118 and a month's three letters at $11D.
    #[must_use]
    pub fn date(&self) -> Option<(u16, u8)> {
        let line = &self.copyright;
        let digits = &line[8..12];
        if !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let year = digits.iter().fold(0u16, |year, &digit| year * 10 + u16::from(digit - b'0'));
        let month = MONTHS.iter().position(|month| line[13..16].eq_ignore_ascii_case(*month))?;
        Some((year, u8::try_from(month).ok()? + 1))
    }

    /// The serial's type, its first two characters: `GM` for a game, `AI` for an aid, `OS` and
    /// `BR` for Sega's boot ROMs.
    #[must_use]
    pub fn serial_type(&self) -> [u8; 2] {
        [self.serial[0], self.serial[1]]
    }

    /// The product number and the revision in the serial, which reads `TT NNNNNNNN-RR`.
    ///
    /// The product number's spacing varies, and it holds dashes of its own, so the revision is
    /// what follows the last dash where that is one or two digits. Without it, the whole is the
    /// product number. The product number loses the spaces at either end.
    fn product_and_revision(&self) -> (Option<String>, Option<u8>) {
        let rest = &self.serial[3..];
        let trim = |bytes: &[u8]| {
            let end = unpadded(bytes, b" \0");
            let start = end.iter().position(|&byte| byte != b' ').unwrap_or(end.len());
            ascii(&end[start..])
        };
        if let Some(dash) = rest.iter().rposition(|&byte| byte == b'-') {
            let after = trim(&rest[dash + 1..]);
            if let Some(after) = after.filter(|after| (1..=2).contains(&after.len()))
                && after.bytes().all(|byte| byte.is_ascii_digit())
            {
                return (trim(&rest[..dash]), after.parse().ok());
            }
        }
        (trim(rest), None)
    }

    /// The product number in the serial, `MK-1079` or `T-50086`, without the spaces around it.
    #[must_use]
    pub fn product_number(&self) -> Option<String> {
        self.product_and_revision().0
    }

    /// The revision after the product number, 0 for the first release.
    #[must_use]
    pub fn revision(&self) -> Option<u8> {
        self.product_and_revision().1
    }

    /// The console variants the region field names, as bits in the terms of the console's version
    /// register, read from $1F0 to $1FF by [`region_bits_in`].
    #[must_use]
    pub fn region_bits(&self) -> Option<u8> {
        let mut field = [0u8; 16];
        field[..3].copy_from_slice(&self.regions);
        field[3..].copy_from_slice(&self.reserved_end);
        region_bits_in(&field)
    }

    /// The `RA` block at $1B0, where there is one.
    #[must_use]
    pub fn backup_ram(&self) -> Option<BackupRam> {
        let b = &self.extra_memory;
        (b[..2] == *b"RA").then(|| BackupRam {
            flags: b[2],
            memory: b[3],
            start: u32::from_be_bytes([b[4], b[5], b[6], b[7]]),
            end: u32::from_be_bytes([b[8], b[9], b[10], b[11]]),
        })
    }

    /// Whether the modem field names the Mega Modem, by its `MO`.
    #[must_use]
    pub fn has_modem(&self) -> bool {
        self.modem[..2] == *b"MO"
    }

    /// Whether the modem field says a microphone is used in some region. The field reads
    /// `MOxxxxyy,zww`, and `ww` is `10`, `30`, `50`, `60` or `70` for a game with one, and `00`,
    /// `20` or `40` for one without. plutiedev does not say what `80` and `90` mean.
    #[must_use]
    pub fn modem_microphone(&self) -> Option<bool> {
        if !self.has_modem() || self.modem[11] != b'0' {
            return None;
        }
        match self.modem[10] {
            b'1' | b'3' | b'5' | b'6' | b'7' => Some(true),
            b'0' | b'2' | b'4' => Some(false),
            _ => None,
        }
    }

    /// Whether `SV` at $1C8 marks a cartridge with an SVP, as Virtua Racing's is.
    #[must_use]
    pub fn has_svp(&self) -> bool {
        self.reserved[..2] == *b"SV"
    }
}

/// The extra memory an `RA` block at $1B0 declares: what the developer typed, which is not always
/// what is on the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackupRam {
    /// Byte 2, `%1x1yz000`: whether the memory keeps its contents (x), and which bytes of the bus
    /// it sits on (yz).
    pub flags: u8,
    /// Byte 3: $20 for SRAM, $40 for EEPROM.
    pub memory: u8,
    /// Bytes 4 to 7: the first address.
    pub start: u32,
    /// Bytes 8 to 11: the last address.
    pub end: u32,
}

/// Which bytes of the 68000's 16-bit bus a cartridge's memory sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lanes {
    /// The odd addresses, the low byte of each word, as most retail SRAM is.
    Odd,
    /// The even addresses, the high byte of each word.
    Even,
    /// Both, a whole word at each address.
    Both,
}

impl BackupRam {
    /// Whether the block says the memory keeps its contents, by bit 6 of its flags. It never says
    /// whether a battery is what keeps them.
    #[must_use]
    pub fn keeps_contents(&self) -> bool {
        self.flags & 0x40 != 0
    }

    /// Which bytes the memory sits on: `yz` is `10` for even, `11` for odd and `00` for both.
    /// `None` for `01`, neither, which is how a serial EEPROM is declared.
    #[must_use]
    pub fn lanes(&self) -> Option<Lanes> {
        match (self.flags >> 3) & 0x3 {
            0b00 => Some(Lanes::Both),
            0b10 => Some(Lanes::Even),
            0b11 => Some(Lanes::Odd),
            _ => None,
        }
    }

    /// The size the block declares, in bytes: `(end - start + 2) / 2` on one lane, and
    /// `end - start + 1` on both. `None` for memory on neither lane, whose size the block does not
    /// give, and for an end before the start.
    #[must_use]
    pub fn size(&self) -> Option<u64> {
        let span = u64::from(self.end.checked_sub(self.start)?);
        match self.lanes()? {
            Lanes::Both => Some(span + 1),
            Lanes::Odd | Lanes::Even => Some(span / 2 + 1),
        }
    }

    /// The save memory the block declares, for a caller laying a save out as the developer meant
    /// it: an EEPROM, of a size the block does not give, where byte 3 is $40 or the memory sits on
    /// neither lane, and otherwise SRAM of [`size`](BackupRam::size) bytes on its lane. `None`
    /// where the block says the memory does not keep its contents, which is no save, or gives an
    /// end before its start.
    ///
    /// It is what the block says, and the genesis page leaves `save` out of a `medium` unless the
    /// board or a table of the block's known errors vouches for it, so no `medium` carries this.
    #[must_use]
    pub fn save(&self) -> Option<Save> {
        if !self.keeps_contents() {
            return None;
        }
        let lane = match self.lanes() {
            _ if self.memory == 0x40 => return Some(Save::of_unknown_size(SaveKind::Eeprom)),
            None => return Some(Save::of_unknown_size(SaveKind::Eeprom)),
            Some(Lanes::Both) => None,
            Some(Lanes::Odd) => Some(Lane::Odd),
            Some(Lanes::Even) => Some(Lane::Even),
        };
        let size = u32::try_from(self.size()?).ok()?;
        Some(Save { lane, ..Save::new(SaveKind::Sram, size) })
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::GenesisHeader;
    use crate::headers::values::{decoded, slug, slug_set, unpadded};

    /// The devices the page lists, by their letter at $190.
    const DEVICES: [(u8, &str); 16] = [
        (b'J', "3-button-pad"),
        (b'6', "6-button-pad"),
        (b'0', "master-system-pad"),
        (b'A', "analog-joystick"),
        (b'4', "multitap"),
        (b'G', "light-gun"),
        (b'L', "activator"),
        (b'M', "mouse"),
        (b'B', "trackball"),
        (b'T', "tablet"),
        (b'V', "paddle"),
        (b'K', "keyboard"),
        (b'R', "rs-232"),
        (b'P', "printer"),
        (b'C', "cd-rom"),
        (b'F', "floppy"),
    ];

    /// The letters Codemasters' headers list whatever the game supports. The first is an `O` on
    /// the page, which a `0` stands in for too.
    const CODEMASTERS_DEVICES: &[u8] = b"JKRPTBVFCA";

    /// The console variants by their bit in the version register's terms, from bit 0.
    const REGIONS: [&str; 4] = ["domestic-ntsc", "domestic-pal", "overseas-ntsc", "overseas-pal"];

    /// The `genesis` medium a cartridge header describes, keys 8 to 21 as the page defines them.
    ///
    /// `domestic_title` is Shift JIS, decoded whole, and left out where its bytes are not
    /// well-formed. Its characters of one byte read as [`GenesisHeader::domestic_title_text`]
    /// reads them.
    ///
    /// `save` and `lanes` are left out. The `RA` block is what the developer typed, and the page
    /// says to write them only where the board or a table of the block's known errors vouches for
    /// it, which no header does: [`GenesisHeader::backup_ram`] gives the block, and
    /// [`BackupRam::save`](super::BackupRam::save) what it declares, to a caller that has one. `mapper`, `eeprom_wiring` and the J-Cart are the board's, and are left out too.
    /// `features` has the modem, its microphone and the SVP, which the header names. `devices` is
    /// left out for a header that lists every letter, as Codemasters' do. No cartridge of this kind
    /// has a clock.
    impl From<&GenesisHeader> for Medium {
        fn from(header: &GenesisHeader) -> Medium {
            let mut medium = Medium::new(slug("genesis"));
            if let Some(title) = decoded(encoding_rs::SHIFT_JIS, unpadded(&header.domestic_title, b" \0")) {
                medium = medium.kind_key(8, title);
            }
            if let Some(title) = header.overseas_title_text() {
                medium = medium.kind_key(9, title);
            }
            if let Some(maker) = header.maker() {
                medium = medium.kind_key(10, maker);
            }
            if let Some((year, month)) = header.date() {
                medium = medium.kind_key(11, format!("{year:04}-{month:02}"));
            }
            match &header.serial_type() {
                b"GM" => medium = medium.kind_key(12, "game"),
                b"AI" => medium = medium.kind_key(12, "educational"),
                _ => {}
            }
            if let Some(product_number) = header.product_number() {
                medium = medium.kind_key(13, product_number);
            }
            if let Some(revision) = header.revision() {
                medium = medium.kind_key(14, revision);
            }
            let regions = header.region_bits().unwrap_or(0);
            let regions = REGIONS.iter().enumerate().filter(|(bit, _)| regions & (1 << bit) != 0);
            if let Some(regions) = slug_set(regions.map(|(_, &region)| region)) {
                medium = medium.kind_key(15, regions);
            }
            if let Some(devices) = devices(&header.devices) {
                medium = medium.kind_key(16, devices);
            }
            if let Some(system_type) = header.system_type_slug() {
                medium = medium.kind_key(17, system_type);
            }
            let features = [
                ("microphone", header.modem_microphone() == Some(true)),
                ("modem", header.has_modem()),
                ("svp", header.has_svp()),
            ];
            if let Some(features) =
                slug_set(features.into_iter().filter(|(_, has)| *has).map(|(feature, _)| feature))
            {
                medium = medium.kind_key(21, features);
            }
            medium
        }
    }

    /// The devices the letters at $190 name, without a letter the page does not list, and `None`
    /// for none, or for a header that lists every letter whatever the game supports.
    fn devices(field: &[u8; 16]) -> Option<one_saves::dcbor::CBOR> {
        let every = CODEMASTERS_DEVICES.iter().all(|letter| field.contains(letter))
            && (field.contains(&b'O') || field.contains(&b'0'));
        if every {
            return None;
        }
        slug_set(DEVICES.iter().filter(|(letter, _)| field.contains(letter)).map(|&(_, device)| device))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A ROM of 512 KiB whose header is all spaces but these fields, each written at its offset.
    fn rom(fields: &[(usize, &[u8])]) -> Vec<u8> {
        let mut rom = vec![0u8; 0x8_0000];
        rom[0x100..0x200].fill(b' ');
        for &(at, bytes) in fields {
            rom[at..at + bytes.len()].copy_from_slice(bytes);
        }
        rom
    }

    /// Sonic the Hedgehog's header, as plutiedev's fields lay it out.
    fn sonic() -> Vec<u8> {
        rom(&[
            (0x100, b"SEGA MEGA DRIVE "),
            (0x110, b"(C)SEGA 1991.APR"),
            (0x120, b"SONIC THE               HEDGEHOG"),
            (0x150, b"SONIC THE               HEDGEHOG"),
            (0x180, b"GM 00001009-00"),
            (0x18E, &[0x26, 0x4A]),
            (0x190, b"J"),
            (0x1A0, &[0, 0, 0, 0, 0, 0x07, 0xFF, 0xFF, 0, 0xFF, 0, 0, 0, 0xFF, 0xFF, 0xFF]),
            (0x1F0, b"JUE"),
        ])
    }

    #[test]
    fn a_header_reads_its_fields() {
        let header: GenesisHeader = read_back(&sonic());
        assert!(!header.swapped);
        assert_eq!(header.system_type_text().as_deref(), Some("SEGA MEGA DRIVE"));
        assert_eq!(header.domestic_title_text().as_deref(), Some("SONIC THE               HEDGEHOG"));
        assert_eq!((header.maker().as_deref(), header.date()), (Some("SEGA"), Some((1991, 4))));
        assert_eq!((header.serial_type(), header.product_number().as_deref()), (*b"GM", Some("00001009")));
        assert_eq!(header.revision(), Some(0));
        assert_eq!((header.checksum, header.rom_end, header.ram_start), (0x264A, 0x7_FFFF, 0xFF_0000));
        assert_eq!(header.region_bits(), Some(0b1101));
        assert_eq!(header.backup_ram(), None);
    }

    #[test]
    fn a_serials_spacing_varies_and_its_revision_follows_the_last_dash() {
        let serial = |serial: &[u8; 14]| {
            let header: GenesisHeader = read_back(&rom(&[(0x100, b"SEGA GENESIS"), (0x180, serial)]));
            (header.product_number(), header.revision())
        };
        assert_eq!(serial(b"GM MK-1079 -00"), (Some("MK-1079".into()), Some(0)));
        assert_eq!(serial(b"GM T-50086 -01"), (Some("T-50086".into()), Some(1)));
        assert_eq!(serial(b"GM T-14076-00 "), (Some("T-14076".into()), Some(0)));
        // No revision: the dash is the product number's own.
        assert_eq!(serial(b"GM T-120096   "), (Some("T-120096".into()), None));
        assert_eq!(serial(b"              "), (None, None));
    }

    #[test]
    fn regions_are_letters_one_hex_digit_or_a_word() {
        let regions = |field: &[u8]| {
            let header: GenesisHeader = read_back(&rom(&[(0x100, b"SEGA GENESIS"), (0x1F0, field)]));
            header.region_bits()
        };
        assert_eq!(regions(b"U  "), Some(0b0100));
        assert_eq!(regions(b" EJ"), Some(0b1001));
        assert_eq!(regions(b"K"), Some(0b0001));
        // A hex digit, of the version register's bits. `E` is Europe, the letter.
        assert_eq!(regions(b"4  "), Some(0b0100));
        assert_eq!(regions(b"F  "), Some(0b1111));
        assert_eq!(regions(b"A  "), Some(0b1010));
        assert_eq!(regions(b"E  "), Some(0b1000));
        // Spelled out, past the field's three bytes, and with padding before it.
        assert_eq!(regions(b"EUROPE"), Some(0b1000));
        assert_eq!(regions(b"JAPAN"), Some(0b0001));
        assert_eq!(regions(b" USA"), Some(0b0100));
        // Neither.
        assert_eq!(regions(b"JX "), None);
        assert_eq!(regions(b"4U "), None);
        assert_eq!(regions(b"   "), None);
    }

    #[test]
    fn a_region_the_page_does_not_name_is_no_region() {
        let field = |bytes: &[u8]| {
            let mut field = [b' '; 16];
            field[..bytes.len()].copy_from_slice(bytes);
            region_bits_in(&field)
        };
        // The page writes the letters and words as capitals, and names no abbreviation.
        assert_eq!(field(b"Japan"), None);
        assert_eq!(field(b"jue"), None);
        assert_eq!(field(b"a"), None, "a hex digit in small letters");
        assert_eq!(field(b"JAP"), None);
        assert_eq!(field(b"EUR"), None);
        // A word is the field's alone: one with more after it reads as its first three letters.
        assert_eq!(field(b"EUROPE  1993"), None);
        assert_eq!(field(b"USA JAPAN"), None);
        // Letters read from the field's three bytes, and what follows them is not the field's.
        assert_eq!(field(b"JUE  1993"), Some(0b1101));
        assert_eq!(field(b"\0\0J"), Some(0b0001));
    }

    #[test]
    fn the_copyright_line_gives_a_maker_and_a_date_where_it_is_laid_out_so() {
        let line = |line: &[u8; 16]| {
            let header: GenesisHeader = read_back(&rom(&[(0x100, b"SEGA GENESIS"), (0x110, line)]));
            (header.maker(), header.date())
        };
        assert_eq!(line(b"(C)T-50 1991.JUN"), (Some("T-50".into()), Some((1991, 6))));
        assert_eq!(line(b"(C)EA   1993 sep"), (Some("EA".into()), Some((1993, 9))));
        // Longer than four characters: the maker runs to the space, or to the year.
        assert_eq!(line(b"(C)KONAMI 1994  "), (Some("KONAMI".into()), None));
        assert_eq!(line(b"(C)T-1451994.DEC"), (Some("T-145".into()), Some((1994, 12))));
        assert_eq!(line(b"SEGA 1991.APR   "), (None, None));
        assert_eq!(line(b"(C)SEGA 1991.XYZ"), (Some("SEGA".into()), None));
    }

    #[test]
    fn an_ra_block_declares_its_lanes_and_size() {
        let block = |flags: u8, memory: u8, start: u32, end: u32| {
            let mut bytes = [0u8; 12];
            bytes[..4].copy_from_slice(&[b'R', b'A', flags, memory]);
            bytes[4..8].copy_from_slice(&start.to_be_bytes());
            bytes[8..].copy_from_slice(&end.to_be_bytes());
            let header: GenesisHeader = read_back(&rom(&[(0x100, b"SEGA GENESIS"), (0x1B0, &bytes)]));
            header.backup_ram().unwrap()
        };
        let odd = block(0xF8, 0x20, 0x20_0001, 0x20_3FFF);
        assert_eq!((odd.keeps_contents(), odd.lanes(), odd.size()), (true, Some(Lanes::Odd), Some(8192)));
        let even = block(0xB0, 0x20, 0x20_0000, 0x20_3FFE);
        assert_eq!(
            (even.keeps_contents(), even.lanes(), even.size()),
            (false, Some(Lanes::Even), Some(8192))
        );
        let both = block(0xE0, 0x20, 0x20_0000, 0x20_FFFF);
        assert_eq!((both.lanes(), both.size()), (Some(Lanes::Both), Some(65_536)));
        // A serial EEPROM, on neither lane, whose size the block does not give.
        let eeprom = block(0xE8, 0x40, 0x20_0001, 0x20_0001);
        assert_eq!((eeprom.keeps_contents(), eeprom.lanes(), eeprom.size()), (true, None, None));
    }

    #[test]
    fn a_header_in_swapped_pairs_reads_swapped_back() {
        let mut bytes = sonic();
        for pair in bytes[0x100..0x200].as_chunks_mut::<2>().0 {
            pair.swap(0, 1);
        }
        assert_eq!(&bytes[0x100..0x104], b"ESAG");
        let header: GenesisHeader = read_back(&bytes);
        assert!(header.swapped);
        assert_eq!(GenesisHeader { swapped: false, ..header }, read_back(&sonic()));
    }

    #[test]
    fn tmss_takes_sega_one_byte_in() {
        let header: GenesisHeader = read_back(&rom(&[(0x100, b" SEGA MEGA DRIVE")]));
        assert_eq!(header.system_type_text().as_deref(), Some("SEGA MEGA DRIVE"));
    }

    #[test]
    fn what_is_not_a_cartridge_header_is_not_read() {
        assert_eq!(GenesisHeader::read(&rom(&[(0x100, b"SAGE MEGA DRIVE ")])), None);
        assert_eq!(GenesisHeader::read(&sonic()[..0x1FF]), None, "too short");
        // A Mega-CD disc's first sector, whose header at $100 is laid out the same.
        let mut disc = sonic();
        disc[..16].copy_from_slice(b"SEGADISCSYSTEM  ");
        assert_eq!(GenesisHeader::read(&disc), None);
    }

    #[test]
    fn a_domestic_title_in_katakana_reads_and_one_in_kanji_does_not() {
        let header: GenesisHeader =
            read_back(&rom(&[(0x100, b"SEGA MEGA DRIVE"), (0x120, b"\xBF\xC6\xAF\xB8 2")]));
        assert_eq!(header.domestic_title_text().as_deref(), Some("ｿﾆｯｸ 2"));
        // The accessor reads one byte a character, with the feature or without it.
        let header: GenesisHeader =
            read_back(&rom(&[(0x100, b"SEGA MEGA DRIVE"), (0x120, b"\x83\x5C\x83\x6A")]));
        assert_eq!(header.domestic_title_text(), None);
        let header: GenesisHeader = read_back(&rom(&[(0x100, b"SEGA MEGA DRIVE"), (0x120, b"C:\\~")]));
        assert_eq!(header.domestic_title_text().as_deref(), Some("C:\\~"));
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<GenesisHeader>(1000, |noise: &mut Noise| {
            let len = 0x200 + usize::from(noise.byte());
            let mut file = noise.bytes(len);
            let at = 0x100 + usize::from(noise.byte() & 1);
            file[at..at + 4].copy_from_slice(b"SEGA");
            // Some of them in swapped pairs.
            if noise.byte() < 64 {
                file[0x100..0x104].copy_from_slice(b"ESAG");
            }
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{rom, sonic};
        use crate::headers::genesis::GenesisHeader;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(rom: &[u8]) -> Medium {
            let header: GenesisHeader = read_back(rom);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn sonic_gives_its_titles_serial_regions_and_device() {
            let expected = Medium::new(slug("genesis"))
                .kind_key(8, "SONIC THE               HEDGEHOG")
                .kind_key(9, "SONIC THE               HEDGEHOG")
                .kind_key(10, "SEGA")
                .kind_key(11, "1991-04")
                .kind_key(12, "game")
                .kind_key(13, "00001009")
                .kind_key(14, 0u64)
                .kind_key(15, vec!["domestic-ntsc", "overseas-ntsc", "overseas-pal"])
                .kind_key(16, vec!["3-button-pad"])
                .kind_key(17, "mega-drive");
            assert_eq!(medium(&sonic()), expected);
        }

        #[test]
        fn the_pages_example_leaves_its_save_to_the_board() {
            // The page's example: an RA block of 8 KiB on odd bytes, `JUE`, `J`, `SEGA GENESIS`.
            // The board is what vouches for the save, so from the header alone there is none.
            let bytes = rom(&[
                (0x100, b"SEGA GENESIS    "),
                (0x190, b"J"),
                (0x1B0, b"RA\xF8\x20\x00\x20\x00\x01\x00\x20\x3F\xFF"),
                (0x1F0, b"JUE"),
            ]);
            let expected = Medium::new(slug("genesis"))
                .kind_key(15, vec!["domestic-ntsc", "overseas-ntsc", "overseas-pal"])
                .kind_key(16, vec!["3-button-pad"])
                .kind_key(17, "genesis");
            assert_eq!(medium(&bytes), expected);
        }

        #[test]
        fn the_modem_field_and_the_svp_mark_are_features() {
            let modem = medium(&rom(&[(0x100, b"SEGA MEGA DRIVE"), (0x1BC, b"MOSEGA01,030")]));
            assert_eq!(modem.kind_keys.get(&21), Some(&vec!["microphone", "modem"].into()));
            let modem = medium(&rom(&[(0x100, b"SEGA MEGA DRIVE"), (0x1BC, b"MOT-2501.240")]));
            assert_eq!(modem.kind_keys.get(&21), Some(&vec!["modem"].into()));
            let svp = medium(&rom(&[(0x100, b"SEGA MEGA DRIVE"), (0x150, b"Virtua Racing"), (0x1C8, b"SV")]));
            assert_eq!(svp.kind_keys.get(&21), Some(&vec!["svp"].into()));
        }

        #[test]
        fn a_header_that_lists_every_device_lists_none() {
            let codemasters = medium(&rom(&[(0x100, b"SEGA GENESIS"), (0x190, b"OJKRPTBVFCA")]));
            assert_eq!(codemasters.kind_keys.get(&16), None);
            // A letter no source settles is left out, and the rest kept.
            let some = medium(&rom(&[(0x100, b"SEGA GENESIS"), (0x190, b"J6D4")]));
            assert_eq!(
                some.kind_keys.get(&16),
                Some(&vec!["3-button-pad", "6-button-pad", "multitap"].into())
            );
        }

        #[test]
        fn the_32x_the_pico_and_homebrew_have_system_types_of_their_own() {
            let system_type = |text: &[u8]| medium(&rom(&[(0x100, text)])).kind_keys.get(&17).cloned();
            assert_eq!(system_type(b"SEGA 32X"), Some("32x".into()));
            assert_eq!(system_type(b"SEGA PICO"), Some("pico".into()));
            assert_eq!(system_type(b"SEGA SSF"), Some("ssf".into()));
            assert_eq!(system_type(b" SEGA GENESIS"), Some("genesis".into()));
            assert_eq!(system_type(b"SEGA_GENESIS"), None);
        }

        #[test]
        fn a_domestic_title_in_shift_jis_is_decoded_whole() {
            // "テスト" and "２", built here, with a halfwidth "ｱ" and the padding after them.
            let title = b"\x83\x65\x83\x58\x83\x67 \x82\x51\xB1  \0";
            let test = medium(&rom(&[(0x100, b"SEGA MEGA DRIVE"), (0x120, title)]));
            assert_eq!(test.kind_keys.get(&8), Some(&"テスト ２ｱ".into()));
            // $5C and $7E are a backslash and a tilde in the medium as in the accessor, and $5C as
            // a trail byte is half of "ソ".
            let marks = medium(&rom(&[(0x100, b"SEGA MEGA DRIVE"), (0x120, b"\x83\x5C\\~")]));
            assert_eq!(marks.kind_keys.get(&8), Some(&"ソ\\~".into()));
            // A lead byte with no trail byte after it leaves the title out, never half of it.
            let cut = medium(&rom(&[(0x100, b"SEGA MEGA DRIVE"), (0x120, b"AB\x83"), (0x150, b"AB")]));
            assert_eq!((cut.kind_keys.get(&8), cut.kind_keys.get(&9)), (None, Some(&"AB".into())));
        }

        #[test]
        fn an_aid_is_educational_and_a_boot_rom_has_no_serial_type() {
            let aid = medium(&rom(&[(0x100, b"SEGA PICO"), (0x180, b"AI MK-49046-00")]));
            assert_eq!(aid.kind_keys.get(&12), Some(&"educational".into()));
            let boot = medium(&rom(&[(0x100, b"SEGA MEGA DRIVE"), (0x180, b"BR 00000000-00")]));
            assert_eq!((boot.kind_keys.get(&12), boot.kind_keys.get(&13)), (None, Some(&"00000000".into())));
        }
    }
}
