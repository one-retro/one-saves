//! Super NES and Super Famicom: the cartridge header at $FFC0 and its extension at $FFB0, and the
//! [`snes`](https://docs.1retro.com/specifications/media/snes/) medium it describes.
//!
//! The CPU reads the header at $00:FFC0, which is $7FC0 into a LoROM, $FFC0 into a HiROM and
//! $40FFC0 into an ExHiROM. Nothing in a dump says which, so [`SnesHeader::read`] scores each
//! place, as [snes.nesdev](https://snes.nesdev.org/wiki/ROM_header) describes and bsnes does: the
//! checksum and its complement, the reset vector, the instruction it points at, and whether the
//! map mode byte agrees with where the header sits. A copier's 512 bytes in front of the ROM are
//! skipped, told by the file's length.
//!
//! [fullsnes](https://problemkaputt.de/fullsnes.htm) is the reference for every field.

use super::HeaderReader;
use super::values::{code, jis_x_0201, unpadded};
use crate::source::{Skip, Source};
use crate::{Clock, Save, SaveKind};

/// The header's length, $FFC0 to $FFDF.
const LEN: usize = 0x20;
/// The extension's length, $FFB0 to $FFBF.
const EXTENSION: usize = 0x10;
/// What a copier puts in front of the ROM.
const COPIER: u64 = 0x200;
/// The reset vector, from the header's start.
const RESET: usize = 0x3C;

/// Where in a ROM a SNES header sat, which is how the cartridge maps it. Not a field of the header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SnesLocation {
    /// $7FC0: LoROM, whose banks map 32 KiB of ROM each at $8000.
    LoRom,
    /// $FFC0: HiROM, whose banks map 64 KiB each.
    HiRom,
    /// $40FFC0: ExHiROM, a HiROM past 4 MiB.
    ExHiRom,
}

impl SnesLocation {
    /// Every place, in the order a tie between them goes.
    pub(crate) const ALL: [SnesLocation; 3] =
        [SnesLocation::LoRom, SnesLocation::HiRom, SnesLocation::ExHiRom];

    /// Where the header starts in the ROM, at $FFC0 of the bank the CPU reads it in.
    #[must_use]
    pub fn base(self) -> u64 {
        match self {
            SnesLocation::LoRom => 0x7FC0,
            SnesLocation::HiRom => 0xFFC0,
            SnesLocation::ExHiRom => 0x40_FFC0,
        }
    }
}

/// A SNES cartridge header, $FFC0 to $FFDF, with the extension at $FFB0 where it has one.
///
/// The vectors at $FFE0 are the CPU's, not the header's, and are not kept, though
/// [`read`](HeaderReader::read) looks at the reset vector to place the header.
///
/// ```
/// use rom_id::headers::{HeaderReader, snes::{SnesHeader, SnesLocation}};
///
/// // A LoROM: its header at $7FC0, its checksum and complement adding up, and a reset vector.
/// let mut rom = vec![0u8; 0x8_0000];
/// rom[0x7FC0..0x7FD5].copy_from_slice(b"SUPER MARIOWORLD     ");
/// rom[0x7FDC..0x7FE0].copy_from_slice(&[0xFF, 0xFF, 0x00, 0x00]);
/// rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000u16.to_le_bytes());
/// rom[0x0000] = 0x78; // sei
/// let header = SnesHeader::read(&rom).unwrap();
/// assert_eq!((header.location, header.title_text().as_deref()), (SnesLocation::LoRom, Some("SUPER MARIOWORLD")));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnesHeader {
    /// Where the header sat. Not a field of the header.
    pub location: SnesLocation,
    /// Whether a copier's 512 bytes came before the ROM in the file. Not a field of the header.
    pub copier: bool,
    /// The ROM's length in bytes: the file's, less a copier's header. Not a field of the header,
    /// whose $FFD7 rounds it up.
    pub rom_len: u64,
    /// $FFB0 to $FFBF, where $FFDA reads $33, or where $FFD4 reads $00, which marks the early form
    /// that uses only $FFBF.
    pub extension: Option<SnesExtension>,
    /// $FFC0: the title, ASCII or JIS X 0201, padded with spaces.
    pub title: [u8; 21],
    /// $FFD5: the map mode (low nibble), fast ROM (bit 4).
    pub map_mode: u8,
    /// $FFD6: what is on the cartridge beside the ROM (low nibble), and which coprocessor
    /// (high nibble).
    pub chipset: u8,
    /// $FFD7: the ROM's size, `1 << n` KiB, rounded up.
    pub rom_size: u8,
    /// $FFD8: the RAM's size, `1 << n` KiB, and none for 0.
    pub ram_size: u8,
    /// $FFD9: the country.
    pub country: u8,
    /// $FFDA: the old maker code, or $33 to say the extension has the new one.
    pub maker: u8,
    /// $FFDB: the ROM version.
    pub version: u8,
    /// $FFDC: the checksum's complement.
    pub complement: u16,
    /// $FFDE: the checksum.
    pub checksum: u16,
}

/// The extension to a SNES header, $FFB0 to $FFBF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnesExtension {
    /// $FFB0: the new maker code, two characters.
    pub maker: [u8; 2],
    /// $FFB2: the game code, four characters, or two and two spaces in its oldest form.
    pub game_code: [u8; 4],
    /// $FFB6: reserved, and $00.
    pub reserved: [u8; 6],
    /// $FFBC: flash beside the ROM, `1 << n` KiB, and none for 0.
    pub flash_size: u8,
    /// $FFBD: a GSU's RAM, `1 << n` KiB, and none for 0.
    pub expansion_ram_size: u8,
    /// $FFBE: the special version, almost always $00.
    pub special_version: u8,
    /// $FFBF: which custom chip a $Fx in $FFD6 is.
    pub chipset_subtype: u8,
}

impl HeaderReader for SnesHeader {
    /// Reads the header out of a ROM dump, with or without a copier's header in front.
    ///
    /// A place is a candidate where its checksum and complement add up to $FFFF, as the crate's
    /// identification requires too, and its reset vector points into ROM, at $8000 or above. The
    /// best scored wins, and LoROM wins a tie, then HiROM.
    fn read(file: &[u8]) -> Option<Self> {
        SnesHeader::read_from(file)
    }

    fn offset(&self) -> u64 {
        let copier = if self.copier { COPIER } else { 0 };
        let extension = if self.extension.is_some() { EXTENSION as u64 } else { 0 };
        copier + self.location.base() - extension
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(EXTENSION + LEN);
        if let Some(e) = self.extension {
            bytes.extend_from_slice(&e.maker);
            bytes.extend_from_slice(&e.game_code);
            bytes.extend_from_slice(&e.reserved);
            bytes.extend_from_slice(&[
                e.flash_size,
                e.expansion_ram_size,
                e.special_version,
                e.chipset_subtype,
            ]);
        }
        bytes.extend_from_slice(&self.title);
        bytes.extend_from_slice(&[
            self.map_mode,
            self.chipset,
            self.rom_size,
            self.ram_size,
            self.country,
            self.maker,
            self.version,
        ]);
        bytes.extend_from_slice(&self.complement.to_le_bytes());
        bytes.extend_from_slice(&self.checksum.to_le_bytes());
        bytes
    }
}

/// How likely `location` is to hold the ROM's header, or `None` where it cannot: bsnes's score,
/// over the candidates the checksum and the reset vector leave.
///
/// bsnes scores a checksum pair that adds up and does not require one. A SNES header has no magic
/// of its own, though, and the pair is what tells it from any 32 bytes, so here it is required, as
/// the crate's identification requires it. A ROM whose pair was never filled in, as some homebrew's
/// is, reads as no header.
fn score<S: Source + ?Sized>(rom: &S, location: SnesLocation) -> Option<i32> {
    let base = location.base();
    let header = rom.bytes(base, RESET + 2)?;
    let complement = u16::from_le_bytes([header[0x1C], header[0x1D]]);
    let checksum = u16::from_le_bytes([header[0x1E], header[0x1F]]);
    let reset = u16::from_le_bytes([header[RESET], header[RESET + 1]]);
    if complement ^ checksum != 0xFFFF || reset < 0x8000 {
        return None;
    }
    // The first instruction the CPU runs, in the bank the header was read in. A probe that has not
    // read it yet scores it as no opcode in particular, and asks for it.
    let at = base & !0x7FFF | u64::from(reset & 0x7FFF);
    let first = match rom.byte(at) {
        Some(first) => Some(first),
        None if at < rom.size() => None,
        None => return None,
    };
    let mut score = match first {
        // sei, clc, sec, stz, jmp, jml: how a game starts.
        Some(0x78 | 0x18 | 0x38 | 0x9C | 0x4C | 0x5C) => 8,
        // rep, sep, loads, jsr, jsl: plausible.
        Some(0xC2 | 0xE2 | 0xAD | 0xAE | 0xAC | 0xAF | 0xA9 | 0xA2 | 0xA0 | 0x20 | 0x22) => 4,
        // Returns and compares: implausible.
        Some(0x40 | 0x60 | 0x6B | 0xCD | 0xEC | 0xCC) => -4,
        // brk, cop, stp, wdm, and $FF: unlikely.
        Some(0x00 | 0x02 | 0xDB | 0x42 | 0xFF) => -8,
        _ => 0,
    };
    let mode = header[0x15] & 0x0F;
    let agrees = match location {
        SnesLocation::LoRom => matches!(mode, 0x0 | 0x2 | 0x3),
        SnesLocation::HiRom => matches!(mode, 0x1 | 0xA),
        SnesLocation::ExHiRom => mode == 0x5,
    };
    if agrees {
        score += 2;
    }
    // A point for each byte that holds a value a real header has.
    let plausible = [
        header[0x16] < 0x08,
        header[0x17] < 0x10,
        header[0x18] < 0x08,
        header[0x19] < 0x0E,
        header[0x1A] == 0x33,
    ];
    score += plausible.into_iter().map(i32::from).sum::<i32>();
    let score = score.max(0);
    // An ExHiROM's first bank holds a copy of a header at $FFC0 too, so where both read, the one
    // at $40FFC0 is the cartridge's.
    Some(if location == SnesLocation::ExHiRom && score > 0 { score + 4 } else { score })
}

impl SnesHeader {
    /// The header in `file`, at the place bsnes's score picks, behind a copier's header where the
    /// file's length says there is one. What [`read`](HeaderReader::read) and the crate's
    /// identification both read.
    pub(crate) fn read_from<S: Source + ?Sized>(file: &S) -> Option<Self> {
        let copier = file.size() % 1024 == COPIER;
        let rom = Skip { file, skip: if copier { COPIER } else { 0 } };
        let mut best: Option<(i32, SnesLocation)> = None;
        for location in SnesLocation::ALL {
            if let Some(score) = score(&rom, location)
                && best.is_none_or(|(high, _)| score > high)
            {
                best = Some((score, location));
            }
        }
        let (_, location) = best?;
        let base = location.base();
        let b = rom.bytes(base, LEN)?;
        let extended = b[0x1A] == 0x33 || b[0x14] == 0x00;
        let extension = if extended {
            let e = rom.bytes(base - EXTENSION as u64, EXTENSION)?;
            Some(SnesExtension {
                maker: [e[0], e[1]],
                game_code: [e[2], e[3], e[4], e[5]],
                reserved: [e[6], e[7], e[8], e[9], e[10], e[11]],
                flash_size: e[12],
                expansion_ram_size: e[13],
                special_version: e[14],
                chipset_subtype: e[15],
            })
        } else {
            None
        };
        Some(SnesHeader {
            location,
            copier,
            rom_len: rom.size(),
            extension,
            title: b[..0x15].try_into().ok()?,
            map_mode: b[0x15],
            chipset: b[0x16],
            rom_size: b[0x17],
            ram_size: b[0x18],
            country: b[0x19],
            maker: b[0x1A],
            version: b[0x1B],
            complement: u16::from_le_bytes([b[0x1C], b[0x1D]]),
            checksum: u16::from_le_bytes([b[0x1E], b[0x1F]]),
        })
    }

    /// The memory the cartridge keeps its saves in, as the snes page gives it: the RAM where a
    /// battery keeps it, then an ST010's or ST011's own RAM, of 16-bit cells, then the flash $FFBC
    /// gives. Empty for a cartridge that keeps none.
    ///
    /// `None` where the header cannot say what its battery keeps: a chipset nibble fullsnes does not
    /// list, RAM named and not sized or sized and not named, or a GSU's RAM in neither $FFD8 nor an
    /// extension.
    #[must_use]
    pub fn save(&self) -> Option<Vec<Save>> {
        Chips::of(self).memory(self).0
    }

    /// The clock chip: the S-RTC a chipset of $55 names, and the RTC-4513 a low nibble of 9 does.
    #[must_use]
    pub fn clock(&self) -> Option<Clock> {
        if self.chipset == 0x55 {
            Some(Clock::Srtc)
        } else if Chips::of(self).board == 0x9 {
            Some(Clock::Rtc4513)
        } else {
            None
        }
    }

    /// The extension, where it is the full one $FFDA's $33 marks.
    #[must_use]
    pub fn full_extension(&self) -> Option<&SnesExtension> {
        self.extension.as_ref().filter(|_| self.maker == 0x33)
    }

    /// Where the ROM starts in the file: after a copier's header, where there is one.
    #[must_use]
    pub fn rom_start(&self) -> u64 {
        if self.copier { COPIER } else { 0 }
    }

    /// The title as text, decoded from JIS X 0201, without the spaces or $00 that pad it.
    #[must_use]
    pub fn title_text(&self) -> Option<String> {
        jis_x_0201(unpadded(&self.title, b" \0"))
    }

    /// The game code in a full extension: four characters, or the two of its oldest form, whose
    /// padding is not part of it.
    #[must_use]
    pub fn game_code(&self) -> Option<String> {
        let code = code(unpadded(&self.full_extension()?.game_code, b" "))?;
        matches!(code.len(), 2 | 4).then_some(code)
    }

    /// The RAM's size in bytes by $FFD8, 0 for none, and `None` past 256 KiB, which no board has.
    #[must_use]
    pub fn ram_size_bytes(&self) -> Option<u64> {
        kib(self.ram_size)
    }

    /// How the cartridge maps the ROM onto the CPU's bus, where an address alone says which byte of
    /// the ROM it reads.
    ///
    /// That takes the header's map mode and its place to agree: $x0 at LoROM's $7FC0, $x1 at
    /// HiROM's $FFC0, $x5 at ExHiROM's $40FFC0. `None` for the map modes whose chip switches which
    /// part of the ROM a bank shows, an S-DD1's, an SA-1's and an SPC7110's, and for a header whose
    /// map mode and place disagree.
    #[must_use]
    pub fn mapping(&self) -> Option<SnesMapping> {
        match (self.location, self.map_mode & 0x0F) {
            (SnesLocation::LoRom, 0x0) => Some(SnesMapping::LoRom),
            (SnesLocation::HiRom, 0x1) => Some(SnesMapping::HiRom),
            (SnesLocation::ExHiRom, 0x5) => Some(SnesMapping::ExHiRom),
            _ => None,
        }
    }
}

/// `1 << n` KiB in bytes, 0 for none, and `None` past 256 KiB.
fn kib(n: u8) -> Option<u64> {
    match n {
        0 => Some(0),
        1..=8 => Some(1024 << n),
        _ => None,
    }
}

/// How a cartridge maps its ROM onto the CPU's 24-bit bus, where the address alone says which byte
/// it reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnesMapping {
    /// 32 KiB of ROM at $8000 of every bank but $7E and $7F, which are work RAM.
    LoRom,
    /// 64 KiB of ROM in each of banks $40 to $7D and $C0 to $FF, and its upper half at $8000 of
    /// banks $00 to $3F and $80 to $BF.
    HiRom,
    /// HiROM's first 4 MiB in banks $C0 to $FF and at $8000 of $80 to $BF, and the rest in $40 to
    /// $7D and at $8000 of $00 to $3F.
    ExHiRom,
}

impl SnesMapping {
    /// Where in the ROM the byte at `address` sits, a bank times 65536 plus the address within it.
    ///
    /// `None` where the bus has something else there: work RAM, the registers, a cartridge's RAM,
    /// or a LoROM bank's lower half, which boards wire differently. The offset can lie past the end
    /// of a ROM smaller than the mapping: a board mirrors its ROM there, in a way the address alone
    /// does not say.
    #[must_use]
    pub fn offset(self, address: u32) -> Option<u64> {
        let bank = (address >> 16) & 0xFF;
        let within = address & 0xFFFF;
        let upper = within >= 0x8000;
        // A HiROM's 64 KiB banks, which an ExHiROM's first 4 MiB are too.
        let hirom = (bank & 0x3F) << 16 | within;
        let offset = match (self, bank) {
            (_, 0x7E | 0x7F) => return None,
            (SnesMapping::LoRom, _) if upper => (bank & 0x7F) << 15 | (within & 0x7FFF),
            (SnesMapping::HiRom, 0x40..=0x7D | 0xC0..=0xFF) | (SnesMapping::ExHiRom, 0xC0..=0xFF) => hirom,
            (SnesMapping::HiRom, _) | (SnesMapping::ExHiRom, 0x80..=0xBF) if upper => hirom,
            (SnesMapping::ExHiRom, 0x40..=0x7D) => 0x40_0000 | hirom,
            (SnesMapping::ExHiRom, 0x00..=0x3F) if upper => 0x40_0000 | hirom,
            _ => return None,
        };
        Some(u64::from(offset))
    }
}

/// What $FFD6 says is on the cartridge.
struct Chips {
    /// The low nibble: the RAM, the battery and whether there is a coprocessor.
    board: u8,
    /// The high nibble: which coprocessor.
    chip: u8,
    /// $FFBF, which names the chip a $Fx names, from the extension in either form.
    subtype: Option<u8>,
}

impl Chips {
    fn of(header: &SnesHeader) -> Chips {
        Chips {
            board: header.chipset & 0x0F,
            chip: header.chipset >> 4,
            subtype: header.extension.map(|extension| extension.chipset_subtype),
        }
    }

    /// Whether fullsnes lists the low nibble at all.
    fn known(&self) -> bool {
        matches!(self.board, 0x0..=0x6 | 0x9 | 0xA)
    }

    fn has_coprocessor(&self) -> bool {
        matches!(self.board, 0x3..=0x6 | 0x9 | 0xA)
    }

    fn names_ram(&self) -> bool {
        matches!(self.board, 0x1 | 0x2 | 0x4 | 0x5 | 0x9 | 0xA)
    }

    fn has_battery(&self) -> bool {
        matches!(self.board, 0x2 | 0x5 | 0x6 | 0x9 | 0xA)
    }

    fn gsu(&self) -> bool {
        self.has_coprocessor() && self.chip == 0x1
    }

    /// An ST010 or an ST011, which share $FFBF's $01.
    fn st01x(&self) -> bool {
        self.has_coprocessor() && self.chip == 0xF && self.subtype == Some(0x01)
    }

    /// The chips the cartridge keeps a save in, and the RAM no battery keeps.
    fn memory(&self, header: &SnesHeader) -> (Option<Vec<Save>>, Option<u64>) {
        if !self.known() {
            return (None, None);
        }
        let extension = header.full_extension();
        // A GSU's RAM is sized in the extension, and $FFD6 does not always name it.
        let gsu = self.gsu();
        let ram = if gsu && header.ram_size == 0 {
            extension.and_then(|e| kib(e.expansion_ram_size)).filter(|&size| size > 0)
        } else {
            header.ram_size_bytes()
        };
        // No size `kib` gives is past 256 KiB.
        let ram = ram.and_then(|size| u32::try_from(size).ok());
        let battery = self.has_battery();
        let mut chips = Vec::new();
        let mut kept = None;
        match ram {
            // RAM named and not sized, or sized and not named.
            Some(0) if self.names_ram() && !gsu => return (None, None),
            Some(size) if size > 0 && !self.names_ram() && !gsu => return (None, None),
            None if self.names_ram() && battery => return (None, None),
            Some(size) if size > 0 && battery => chips.push(Save::new(SaveKind::Sram, size)),
            Some(size) if size > 0 => kept = Some(u64::from(size)),
            _ => {}
        }
        if self.st01x() && battery {
            chips.push(Save::new(SaveKind::Sram, 4096).width(16));
        }
        let flash = extension.and_then(|e| kib(e.flash_size)).and_then(|size| u32::try_from(size).ok());
        if let Some(flash) = flash.filter(|&size| size > 0) {
            chips.push(Save::new(SaveKind::Flash, flash));
        }
        if battery && chips.is_empty() {
            // A battery keeping something the header does not size.
            return (None, kept);
        }
        (Some(chips), kept)
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::{Chips, SnesHeader};
    use crate::headers::values::{clock, code, memories, slug};

    /// The countries $FFD9 names, from $00. $0E is not settled, and the page leaves it out.
    const COUNTRIES: [Option<&str>; 18] = [
        Some("japan"),
        Some("north-america"),
        Some("europe"),
        Some("scandinavia"),
        Some("finland"),
        Some("denmark"),
        Some("france"),
        Some("netherlands"),
        Some("spain"),
        Some("germany"),
        Some("italy"),
        Some("china"),
        Some("indonesia"),
        Some("south-korea"),
        None,
        Some("canada"),
        Some("brazil"),
        Some("australia"),
    ];

    /// The `snes` medium a cartridge header describes, keys 8 to 17 as the page defines them.
    ///
    /// `rom` is the ROM's own length, which the reader took from the file, since $FFD7 rounds it.
    /// `board` is in no header and is left out. So is `coprocessor` where the header cannot say
    /// which chip it is: an ST010 from an ST011, which share a byte, and the Super Game Boy's CPU
    /// from the Satellaview's MCC, which share $Ex. A DSP or a GSU is written `dsp` or `gsu`, since
    /// the header does not say which one.
    ///
    /// `save` and `clock` are [`SnesHeader::save`]'s and [`SnesHeader::clock`]'s.
    impl From<&SnesHeader> for Medium {
        fn from(header: &SnesHeader) -> Medium {
            let mut medium = Medium::new(slug("snes"));
            if let Some(title) = header.title_text() {
                medium = medium.kind_key(8, title);
            }
            if let Some(game_code) = header.game_code() {
                medium = medium.kind_key(9, game_code);
            }
            match header.full_extension() {
                Some(extension) => {
                    if let Some(maker) = code(&extension.maker) {
                        medium = medium.kind_key(10, maker);
                    }
                }
                None if header.maker != 0 && header.maker != 0x33 => {
                    medium = medium.kind_key(10, header.maker);
                }
                None => {}
            }
            medium = medium.kind_key(11, header.version);
            if let Some(&Some(country)) = COUNTRIES.get(usize::from(header.country)) {
                medium = medium.kind_key(12, country);
            }
            let map_mode = match header.map_mode & 0x0F {
                0x0 => Some("lorom"),
                0x1 => Some("hirom"),
                0x2 => Some("lorom-sdd1"),
                0x3 => Some("lorom-sa1"),
                0x5 => Some("exhirom"),
                0xA => Some("hirom-spc7110"),
                _ => None,
            };
            if let Some(map_mode) = map_mode {
                medium = medium.kind_key(13, map_mode);
            }
            medium = medium.kind_key(14, header.map_mode & 0x10 != 0);
            if header.rom_len > 0 {
                medium = medium.kind_key(15, header.rom_len);
            }
            let chips = Chips::of(header);
            let (save, ram) = chips.memory(header);
            if let Some(ram) = ram {
                medium = medium.kind_key(16, ram);
            }
            if let Some(coprocessor) = chips.coprocessor() {
                medium = medium.kind_key(17, coprocessor);
            }
            if let Some(chip) = header.clock() {
                medium = medium.clock(clock(chip));
            }
            medium.save(memories(save))
        }
    }

    impl Chips {
        /// The coprocessor, where the header names one the page lists and can tell from the rest.
        fn coprocessor(&self) -> Option<&'static str> {
            if !self.has_coprocessor() {
                return None;
            }
            Some(match (self.chip, self.subtype) {
                (0x0, _) => "dsp",
                (0x1, _) => "gsu",
                (0x2, _) => "obc1",
                (0x3, _) => "sa1",
                (0x4, _) => "sdd1",
                (0xF, Some(0x00)) => "spc7110",
                (0xF, Some(0x02)) => "st018",
                (0xF, Some(0x10)) => "cx4",
                _ => return None,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A ROM of `len` bytes with a header at `location`: this title, map mode, chipset and RAM
    /// size, a checksum pair, a reset vector to $8000 and a `sei` there.
    fn rom(
        len: usize,
        location: SnesLocation,
        title: &[u8; 21],
        map_mode: u8,
        chipset: u8,
        ram: u8,
    ) -> Vec<u8> {
        let mut rom = vec![0u8; len];
        let base = usize::try_from(location.base()).unwrap();
        rom[base..base + 21].copy_from_slice(title);
        rom[base + 0x15] = map_mode;
        rom[base + 0x16] = chipset;
        rom[base + 0x18] = ram;
        rom[base + 0x1C..base + 0x20].copy_from_slice(&[0x34, 0x12, 0xCB, 0xED]);
        rom[base + RESET..base + RESET + 2].copy_from_slice(&0x8000u16.to_le_bytes());
        rom[base & !0x7FFF] = 0x78;
        rom
    }

    const SMW: &[u8; 21] = b"SUPER MARIOWORLD     ";

    #[test]
    fn a_lorom_header_reads_its_fields() {
        let mut bytes = rom(0x8_0000, SnesLocation::LoRom, SMW, 0x20, 0x02, 1);
        bytes[0x7FD7] = 9;
        bytes[0x7FD9] = 1;
        bytes[0x7FDA] = 1;
        let header: SnesHeader = read_back(&bytes);
        assert_eq!((header.location, header.copier, header.rom_len), (SnesLocation::LoRom, false, 0x8_0000));
        assert_eq!(header.title_text().as_deref(), Some("SUPER MARIOWORLD"));
        assert_eq!((header.chipset, header.rom_size, header.ram_size_bytes()), (0x02, 9, Some(2048)));
        assert_eq!((header.complement, header.checksum), (0x1234, 0xEDCB));
        assert_eq!(header.extension, None);
        assert_eq!(header.mapping(), Some(SnesMapping::LoRom));
    }

    #[test]
    fn an_extension_is_kept_where_maker_33_or_an_empty_last_title_byte_marks_it() {
        let mut bytes = rom(0x30_0000, SnesLocation::HiRom, b"YOSHI'S ISLAND       ", 0x31, 0x15, 0);
        bytes[0xFFDA] = 0x33;
        bytes[0xFFB0..0xFFC0].copy_from_slice(b"01YIE \0\0\0\0\0\0\0\x05\0\0");
        let header: SnesHeader = read_back(&bytes);
        assert_eq!(header.offset(), 0xFFB0);
        let extension = header.extension.unwrap();
        assert_eq!((extension.maker, extension.expansion_ram_size), (*b"01", 5));
        assert_eq!(header.game_code(), None, "\"YIE \" is three characters");

        // The early form: $FFD4 reads $00, and only $FFBF counts.
        let mut title = *b"F1 ROC II            ";
        title[20] = 0;
        let mut bytes = rom(0x10_0000, SnesLocation::LoRom, &title, 0x30, 0xF6, 0);
        bytes[0x7FBF] = 0x01;
        let header: SnesHeader = read_back(&bytes);
        assert_eq!(header.extension.map(|e| e.chipset_subtype), Some(0x01));
        assert_eq!(header.full_extension(), None);
    }

    #[test]
    fn the_best_scored_place_wins() {
        // A HiROM whose bytes at $7FC0 also add up, but point at a `brk`.
        let mut bytes = rom(0x40_0000, SnesLocation::HiRom, b"HIROM GAME           ", 0x21, 0, 0);
        bytes[0x7FDC..0x7FE0].copy_from_slice(&[0, 0, 0xFF, 0xFF]);
        bytes[0x7FFC..0x7FFE].copy_from_slice(&0x9000u16.to_le_bytes());
        bytes[0x1000] = 0x00;
        bytes[0x8000] = 0x78;
        assert_eq!(read_back::<SnesHeader>(&bytes).location, SnesLocation::HiRom);

        // An ExHiROM's header, read in bank $40.
        let mut bytes = rom(0x60_0000, SnesLocation::ExHiRom, b"TALES OF PHANTASIA   ", 0x35, 0x05, 3);
        bytes[0x40_8000] = 0x78;
        let header: SnesHeader = read_back(&bytes);
        assert_eq!((header.location, header.mapping()), (SnesLocation::ExHiRom, Some(SnesMapping::ExHiRom)));
    }

    #[test]
    fn a_copiers_header_is_skipped() {
        let mut bytes = vec![0u8; 0x200];
        bytes.extend(rom(0x8_0000, SnesLocation::LoRom, SMW, 0x20, 0x02, 1));
        let header: SnesHeader = read_back(&bytes);
        assert_eq!((header.copier, header.offset(), header.rom_start()), (true, 0x81C0, 0x200));
        assert_eq!(header.rom_len, 0x8_0000);
    }

    #[test]
    fn what_is_not_a_snes_header_is_not_read() {
        let mut bytes = rom(0x8_0000, SnesLocation::LoRom, SMW, 0x20, 0x02, 1);
        bytes[0x7FDC] ^= 1;
        assert_eq!(SnesHeader::read(&bytes), None, "the complement does not add up");
        let mut bytes = rom(0x8_0000, SnesLocation::LoRom, SMW, 0x20, 0x02, 1);
        bytes[0x7FFD] = 0x7F;
        assert_eq!(SnesHeader::read(&bytes), None, "the reset vector points at RAM");
        assert_eq!(SnesHeader::read(&vec![0u8; 0x7FF0]), None, "too short");
    }

    #[test]
    fn a_title_decodes_katakana_and_the_yen() {
        let mut title = [b' '; 21];
        title[..6].copy_from_slice(b"\xCA\xDF\xDB\xC3\xA8\x5C");
        let header: SnesHeader = read_back(&rom(0x8_0000, SnesLocation::LoRom, &title, 0x20, 0, 0));
        assert_eq!(header.title_text().as_deref(), Some("ﾊﾟﾛﾃｨ¥"));
    }

    #[test]
    fn each_mapping_puts_an_address_where_the_cartridge_does() {
        let lorom = SnesMapping::LoRom;
        assert_eq!(lorom.offset(0x00_8000), Some(0));
        assert_eq!(lorom.offset(0x80_8000), Some(0), "FastROM's mirror");
        assert_eq!(lorom.offset(0x01_8000), Some(0x8000));
        assert_eq!(lorom.offset(0xFF_FFFF), Some(0x3F_FFFF));
        assert_eq!(lorom.offset(0x00_7FFF), None, "work RAM and registers");
        assert_eq!(lorom.offset(0x40_1234), None, "a lower half, which boards wire differently");
        assert_eq!(lorom.offset(0x7E_8000), None);
        let hirom = SnesMapping::HiRom;
        assert_eq!(hirom.offset(0xC3_4A10), Some(0x03_4A10));
        assert_eq!(hirom.offset(0x43_4A10), Some(0x03_4A10));
        assert_eq!(hirom.offset(0x03_CA10), Some(0x03_CA10));
        assert_eq!(hirom.offset(0x03_4A10), None);
        let exhirom = SnesMapping::ExHiRom;
        assert_eq!(exhirom.offset(0xC0_0000), Some(0));
        assert_eq!(exhirom.offset(0x40_0000), Some(0x40_0000));
        assert_eq!(exhirom.offset(0x00_FFC0), Some(0x40_FFC0), "where the CPU reads the header");
        assert_eq!(exhirom.offset(0x80_FFC0), Some(0xFFC0));
        assert_eq!(exhirom.offset(0x7F_0000), None);
    }

    #[test]
    fn a_chip_that_switches_banks_leaves_no_mapping() {
        let sa1: SnesHeader = read_back(&rom(0x40_0000, SnesLocation::LoRom, SMW, 0x23, 0x35, 3));
        assert_eq!(sa1.mapping(), None);
        let disagrees: SnesHeader = read_back(&rom(0x8_0000, SnesLocation::LoRom, SMW, 0x21, 0, 0));
        assert_eq!(disagrees.mapping(), None);
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<SnesHeader>(500, |noise: &mut Noise| {
            let len = [0x8000, 0x1_0000, 0x10_0000, 0x41_0000][usize::from(noise.byte() & 3)]
                + if noise.byte() & 1 == 0 { 0x200 } else { 0 };
            let mut file = vec![0u8; len];
            let start = len % 1024;
            let location = SnesLocation::ALL[usize::from(noise.byte()) % 3];
            let base = start + usize::try_from(location.base()).unwrap();
            if base + 0x40 > len {
                return file;
            }
            let random = noise.bytes(0x50);
            file[base - 0x10..base + 0x40].copy_from_slice(&random);
            let checksum = u16::from_le_bytes([file[base + 0x1E], file[base + 0x1F]]);
            file[base + 0x1C..base + 0x1E].copy_from_slice(&(!checksum).to_le_bytes());
            file[base + RESET + 1] |= 0x80;
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::{Medium, Memory, MemoryType};

        use super::{SMW, rom};
        use crate::headers::snes::{SnesHeader, SnesLocation};
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(rom: &[u8]) -> Medium {
            let header: SnesHeader = read_back(rom);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn super_mario_world_gives_the_pages_example() {
            let mut bytes = rom(0x8_0000, SnesLocation::LoRom, SMW, 0x20, 0x02, 1);
            bytes[0x7FD7] = 9;
            bytes[0x7FD9] = 1;
            bytes[0x7FDA] = 1;
            let expected = Medium::new(slug("snes"))
                .memory(Memory::new(MemoryType::Sram, 2048))
                .kind_key(8, "SUPER MARIOWORLD")
                .kind_key(10, 1u64)
                .kind_key(11, 0u64)
                .kind_key(12, "north-america")
                .kind_key(13, "lorom")
                .kind_key(14, false)
                .kind_key(15, 524_288u64);
            assert_eq!(medium(&bytes), expected);
        }

        #[test]
        fn an_extension_gives_the_new_maker_and_the_game_code() {
            let mut bytes = rom(0x30_0000, SnesLocation::HiRom, b"DONKEY KONG COUNTRY  ", 0x31, 0x02, 1);
            bytes[0xFFDA] = 0x33;
            bytes[0xFFD9] = 1;
            bytes[0xFFB0..0xFFB6].copy_from_slice(b"01ADKE");
            let dkc = medium(&bytes);
            assert_eq!(dkc.kind_keys.get(&9), Some(&"ADKE".into()));
            assert_eq!(dkc.kind_keys.get(&10), Some(&"01".into()));
            assert_eq!(dkc.kind_keys.get(&13), Some(&"hirom".into()));
            assert_eq!(dkc.kind_keys.get(&14), Some(&true.into()));
            // The oldest form of the code, two letters and their padding.
            bytes[0xFFB2..0xFFB6].copy_from_slice(b"MW  ");
            assert_eq!(medium(&bytes).kind_keys.get(&9), Some(&"MW".into()));
        }

        #[test]
        fn the_clocks_are_the_s_rtc_and_the_rtc_4513() {
            let mut daikaijuu =
                rom(0x50_0000, SnesLocation::ExHiRom, b"DAIKAIJYUMONOGATARI2 ", 0x35, 0x55, 3);
            daikaijuu[0x40_8000] = 0x78;
            let medium_ = medium(&daikaijuu);
            assert_eq!(medium_.clock, Some(slug("srtc")));
            assert_eq!(medium_.kind_keys.get(&17), None, "an S-RTC is no coprocessor");
            assert_eq!(medium_.save, Some(vec![Memory::new(MemoryType::Sram, 8192)]));

            let mut tengai = rom(0x60_0000, SnesLocation::HiRom, b"TENGAI MAKYO ZERO    ", 0x3A, 0xF9, 3);
            tengai[0xFFDA] = 0x33;
            tengai[0xFFBF] = 0x00;
            let medium_ = medium(&tengai);
            assert_eq!(medium_.clock, Some(slug("rtc4513")));
            assert_eq!(medium_.kind_keys.get(&17), Some(&"spc7110".into()));
            assert_eq!(medium_.kind_keys.get(&13), Some(&"hirom-spc7110".into()));
        }

        #[test]
        fn an_st010_keeps_a_save_in_itself_and_is_not_named() {
            let mut title = *b"F1 ROC II            ";
            title[20] = 0;
            let mut bytes = rom(0x10_0000, SnesLocation::LoRom, &title, 0x30, 0xF6, 0);
            bytes[0x7FBF] = 0x01;
            let st010 = medium(&bytes);
            assert_eq!(st010.save, Some(vec![Memory::new(MemoryType::Sram, 4096).width(16)]));
            assert_eq!(st010.kind_keys.get(&17), None, "an ST010 or an ST011");
        }

        #[test]
        fn a_gsus_ram_is_in_the_extension_or_nowhere() {
            // Yoshi's Island: 32 KiB a battery keeps, at $FFBD.
            let mut bytes = rom(0x20_0000, SnesLocation::LoRom, b"YOSHI'S ISLAND       ", 0x20, 0x15, 0);
            bytes[0x7FDA] = 0x33;
            bytes[0x7FB0..0x7FC0].copy_from_slice(b"01YIE \0\0\0\0\0\0\0\x05\0\0");
            let yoshi = medium(&bytes);
            assert_eq!(yoshi.save, Some(vec![Memory::new(MemoryType::Sram, 32_768)]));
            assert_eq!(yoshi.kind_keys.get(&17), Some(&"gsu".into()));
            // Star Fox: no extension, and no battery.
            let star_fox =
                medium(&rom(0x10_0000, SnesLocation::LoRom, b"STAR FOX             ", 0x20, 0x13, 0));
            assert_eq!((star_fox.save, star_fox.kind_keys.get(&16)), (Some(vec![]), None));
        }

        #[test]
        fn ram_with_no_battery_is_ram_and_a_header_at_odds_keeps_quiet() {
            let ram = medium(&rom(0x8_0000, SnesLocation::LoRom, SMW, 0x20, 0x01, 3));
            assert_eq!((ram.save, ram.kind_keys.get(&16)), (Some(vec![]), Some(&8192u64.into())));
            let odd = medium(&rom(0x8_0000, SnesLocation::LoRom, SMW, 0x20, 0x02, 0));
            assert_eq!(odd.save, None, "RAM a battery keeps, of no size");
            let unknown = medium(&rom(0x8_0000, SnesLocation::LoRom, SMW, 0x20, 0x07, 0));
            assert_eq!(unknown.save, None);
            // $Ex is a Super Game Boy or a Satellaview, which the byte cannot tell apart.
            let sgb = medium(&rom(0x4_0000, SnesLocation::LoRom, b"Super GAMEBOY        ", 0x20, 0xE3, 0));
            assert_eq!(sgb.kind_keys.get(&17), None);
        }
    }
}
