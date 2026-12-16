//! NES and Famicom: the iNES and NES 2.0 header a dump puts in front of the ROM, and the
//! [`nes`](https://docs.1retro.com/specifications/media/nes/) medium it describes.
//!
//! An NES cartridge carries no header the console reads. Its mapper, memory and wiring are the
//! board's, and a dump records them in sixteen bytes in front of the ROM. iNES 1.0 gives the
//! mapper's low eight bits, the two ROM sizes, the mirroring and a battery. NES 2.0 reuses bytes 7
//! to 15 for the rest: a 12-bit mapper and its submapper, every memory's size, the timing and the
//! console. Older headers hold junk in those bytes, `DiskDude!` the best known, and [`Ines`] keeps
//! it as it found it.
//!
//! [nesdev's NES 2.0 page](https://www.nesdev.org/wiki/NES_2.0) is the reference for every field.

use super::HeaderReader;
use crate::source::Source;
use crate::{Save, SaveKind};

/// The four bytes every iNES and NES 2.0 header opens with.
const MAGIC: &[u8; 4] = b"NES\x1A";
/// The header's length.
const LEN: usize = 16;
/// A trainer's length: 512 bytes between the header and the PRG ROM, where bit 2 of byte 6 says
/// there is one.
const TRAINER: u64 = 512;

/// An iNES or NES 2.0 header, all sixteen bytes of it.
///
/// Bytes 0 to 3 are always `NES` and $1A, so they are not kept: [`read`](HeaderReader::read)
/// takes nothing else and [`to_bytes`](HeaderReader::to_bytes) writes them back.
///
/// ```
/// use rom_id::headers::{HeaderReader, nes::{Ines, InesForm}};
///
/// // The Legend of Zelda, in NES 2.0: MMC1, 128 KiB of PRG ROM, CHR RAM, a battery.
/// let mut file = vec![0u8; 16 + 128 * 1024];
/// file[..16].copy_from_slice(b"NES\x1A\x08\x00\x12\x08\x00\x00\x70\x07\x00\x00\x00\x01");
/// let zelda = Ines::read(&file).unwrap();
/// assert_eq!(zelda.form(), InesForm::Nes2);
/// assert_eq!((zelda.mapper(), zelda.prg_nvram_size(), zelda.chr_ram_size()), (1, Some(8192), Some(8192)));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ines {
    /// Byte 4: PRG ROM in 16 KiB units, or, in NES 2.0, the low eight bits of that count or the
    /// exponent form with byte 9. See [`prg_rom_size`](Ines::prg_rom_size).
    pub prg_rom: u8,
    /// Byte 5: CHR ROM in 8 KiB units, read as byte 4 is.
    pub chr_rom: u8,
    /// Byte 6: the hard-wired mirroring (bit 0), a battery (bit 1), a trainer (bit 2), the
    /// alternative nametables (bit 3), and the mapper's low four bits (bits 4 to 7).
    pub flags6: u8,
    /// Bytes 7 to 15, read as the header's form says.
    pub tail: InesTail,
}

/// Bytes 7 to 15 of an iNES header, which NES 2.0 gave meanings iNES 1.0 did not have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InesTail {
    /// An iNES 1.0 header's bytes 7 to 15, as they were, junk and all. [`Ines::form`] says
    /// whether they can be trusted.
    Ines1([u8; 9]),
    /// A NES 2.0 header's bytes 7 to 15.
    Nes2(Nes2),
}

/// A NES 2.0 header's bytes 7 to 15, each as it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Nes2 {
    /// Byte 7: the console type (bits 0 and 1), the NES 2.0 mark (bits 2 and 3, always `10`), and
    /// the mapper's bits 4 to 7.
    pub flags7: u8,
    /// Byte 8: the mapper's bits 8 to 11 (low nibble) and the submapper (high nibble).
    pub mapper: u8,
    /// Byte 9: the PRG ROM size's high nibble (low nibble) and the CHR ROM size's (high nibble).
    pub rom_size: u8,
    /// Byte 10: PRG RAM (low nibble) and PRG NVRAM or EEPROM (high nibble), each `64 << n` bytes
    /// and none for 0.
    pub prg_ram: u8,
    /// Byte 11: CHR RAM (low nibble) and CHR NVRAM (high nibble), as byte 10.
    pub chr_ram: u8,
    /// Byte 12: the CPU and PPU timing (bits 0 and 1).
    pub timing: u8,
    /// Byte 13: a Vs. System's PPU (low nibble) and hardware (high nibble), or the extended console
    /// type (low nibble) where byte 7 says console type 3.
    pub system: u8,
    /// Byte 14: how many miscellaneous ROMs follow the CHR ROM (bits 0 and 1).
    pub misc_roms: u8,
    /// Byte 15: the default expansion device (bits 0 to 6).
    pub expansion: u8,
}

/// Which form an iNES header is, which decides what its bytes 7 to 15 can be trusted for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InesForm {
    /// NES 2.0.
    Nes2,
    /// iNES 1.0, with byte 7's NES 2.0 mark clear and bytes 12 to 15 zero: byte 7 gives the
    /// mapper's high nibble.
    Ines1,
    /// An older header, or one with junk in bytes 7 to 15, such as `DiskDude!`: only byte 6's
    /// low nibble of the mapper can be trusted.
    Archaic,
}

impl HeaderReader for Ines {
    /// Reads the header at the start of a `.nes` file.
    ///
    /// The NES 2.0 mark alone does not make a NES 2.0 header. As nesdev recommends, the ROM sizes
    /// it gives have to fit in the file as well, so a junk byte 7 that happens to carry the mark is
    /// read as the archaic header it is.
    fn read(file: &[u8]) -> Option<Self> {
        Ines::read_from(file)
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&[self.prg_rom, self.chr_rom, self.flags6]);
        match self.tail {
            InesTail::Ines1(rest) => bytes.extend_from_slice(&rest),
            InesTail::Nes2(nes2) => bytes.extend_from_slice(&<[u8; 9]>::from(nes2)),
        }
        bytes
    }
}

impl From<[u8; 9]> for Nes2 {
    fn from(b: [u8; 9]) -> Self {
        Nes2 {
            flags7: b[0],
            mapper: b[1],
            rom_size: b[2],
            prg_ram: b[3],
            chr_ram: b[4],
            timing: b[5],
            system: b[6],
            misc_roms: b[7],
            expansion: b[8],
        }
    }
}

impl From<Nes2> for [u8; 9] {
    fn from(n: Nes2) -> Self {
        [n.flags7, n.mapper, n.rom_size, n.prg_ram, n.chr_ram, n.timing, n.system, n.misc_roms, n.expansion]
    }
}

impl Ines {
    /// The header at the start of `file`, as [`read`](HeaderReader::read) gives it: what the
    /// crate's identification reads too.
    pub(crate) fn read_from<S: Source + ?Sized>(file: &S) -> Option<Self> {
        let header: &[u8; LEN] = file.array(0)?;
        if header[..4] != MAGIC[..] {
            return None;
        }
        let rest: [u8; 9] = header[7..].try_into().ok()?;
        let mut ines =
            Ines { prg_rom: header[4], chr_rom: header[5], flags6: header[6], tail: InesTail::Ines1(rest) };
        if rest[0] & 0x0C == 0x08 {
            let nes2 = Ines { tail: InesTail::Nes2(Nes2::from(rest)), ..ines };
            let trainer = if nes2.trainer() { TRAINER } else { 0 };
            let fits = nes2
                .prg_rom_size()
                .zip(nes2.chr_rom_size())
                .and_then(|(prg, chr)| prg.checked_add(chr)?.checked_add(trainer))
                .is_some_and(|rom| rom <= file.size() - LEN as u64);
            if fits {
                ines = nes2;
            }
        }
        Some(ines)
    }

    /// The memory the board keeps its saves in, largest first, as the nes page gives it: NES 2.0's
    /// PRG NVRAM, an EEPROM on the Bandai boards that have one, flash on a board that rewrites its
    /// own PRG ROM, and the RAM inside a Namco 163 or a Taito X1-017, which NES 2.0 counts nowhere.
    /// Empty where the board keeps none.
    ///
    /// An iNES 1.0 header says only that there is a battery, so for one it is `None` unless the
    /// mapper alone fixes what the battery keeps. A NES 2.0 battery that keeps nothing the header
    /// counts is `None` too.
    #[must_use]
    pub fn save(&self) -> Option<Vec<Save>> {
        save(self)
    }

    /// Which form the header is.
    #[must_use]
    pub fn form(&self) -> InesForm {
        match self.tail {
            InesTail::Nes2(_) => InesForm::Nes2,
            InesTail::Ines1(rest) if rest[0] & 0x0C == 0 && rest[5..] == [0; 4] => InesForm::Ines1,
            InesTail::Ines1(_) => InesForm::Archaic,
        }
    }

    /// The NES 2.0 fields, where the header is NES 2.0.
    #[must_use]
    pub fn nes2(&self) -> Option<&Nes2> {
        match &self.tail {
            InesTail::Nes2(nes2) => Some(nes2),
            InesTail::Ines1(_) => None,
        }
    }

    /// The mapper, by nesdev's number, as far as the form gives it: 12 bits from NES 2.0, 8 from
    /// iNES 1.0, and the low 4 from an archaic header.
    #[must_use]
    pub fn mapper(&self) -> u16 {
        let low = u16::from(self.flags6 >> 4);
        match (self.form(), self.tail) {
            (_, InesTail::Nes2(n)) => u16::from(n.mapper & 0x0F) << 8 | u16::from(n.flags7 & 0xF0) | low,
            (InesForm::Ines1, InesTail::Ines1(rest)) => u16::from(rest[0] & 0xF0) | low,
            _ => low,
        }
    }

    /// The submapper, which only NES 2.0 has.
    #[must_use]
    pub fn submapper(&self) -> Option<u8> {
        self.nes2().map(|n| n.mapper >> 4)
    }

    /// PRG ROM in bytes. `None` only for a NES 2.0 exponent form too large to count.
    #[must_use]
    pub fn prg_rom_size(&self) -> Option<u64> {
        let high = self.nes2().map(|n| n.rom_size & 0x0F);
        rom_size(self.prg_rom, high, 16 * 1024)
    }

    /// CHR ROM in bytes, 0 for none. `None` only for a NES 2.0 exponent form too large to count.
    #[must_use]
    pub fn chr_rom_size(&self) -> Option<u64> {
        let high = self.nes2().map(|n| n.rom_size >> 4);
        rom_size(self.chr_rom, high, 8 * 1024)
    }

    /// Whether byte 6 says the board has a battery.
    #[must_use]
    pub fn battery(&self) -> bool {
        self.flags6 & 0x02 != 0
    }

    /// Whether 512 bytes of trainer sit between the header and the PRG ROM.
    #[must_use]
    pub fn trainer(&self) -> bool {
        self.flags6 & 0x04 != 0
    }

    /// PRG RAM no battery keeps, in bytes, 0 for none: NES 2.0 only.
    #[must_use]
    pub fn prg_ram_size(&self) -> Option<u64> {
        self.nes2().map(|n| shifted(n.prg_ram & 0x0F))
    }

    /// PRG NVRAM or EEPROM, in bytes, 0 for none: NES 2.0 only.
    #[must_use]
    pub fn prg_nvram_size(&self) -> Option<u64> {
        self.nes2().map(|n| shifted(n.prg_ram >> 4))
    }

    /// CHR RAM no battery keeps, in bytes, 0 for none: NES 2.0 only.
    #[must_use]
    pub fn chr_ram_size(&self) -> Option<u64> {
        self.nes2().map(|n| shifted(n.chr_ram & 0x0F))
    }

    /// CHR RAM a battery keeps, in bytes, 0 for none: NES 2.0 only.
    #[must_use]
    pub fn chr_nvram_size(&self) -> Option<u64> {
        self.nes2().map(|n| shifted(n.chr_ram >> 4))
    }
}

/// A ROM's size from its low byte, its NES 2.0 high nibble where it has one, and its unit.
///
/// A high nibble of $F is the exponent form: the low byte is `EEEEEEMM`, for `2^E * (MM * 2 + 1)`
/// bytes.
fn rom_size(low: u8, high: Option<u8>, unit: u64) -> Option<u64> {
    match high {
        Some(0x0F) => 1u64.checked_shl(u32::from(low >> 2))?.checked_mul(u64::from(low & 0x03) * 2 + 1),
        high => Some((u64::from(high.unwrap_or(0)) << 8 | u64::from(low)) * unit),
    }
}

/// A NES 2.0 RAM size: `64 << n` bytes, and none for 0.
fn shifted(n: u8) -> u64 {
    if n == 0 { 0 } else { 64 << n }
}

/// The memory the board keeps a save in, largest first, or `None` where the header cannot say.
fn save(ines: &Ines) -> Option<Vec<Save>> {
    let (mapper, submapper, battery) = (ines.mapper(), ines.submapper(), ines.battery());
    let mut chips = Vec::new();
    if ines.form() == InesForm::Nes2 {
        let own = if battery { kept_by_the_mapper(mapper, ines) } else { None };
        // The X1-017's 5 KiB are the only RAM on its boards, and the CPU maps them, so a header
        // that counts PRG NVRAM on mapper 82 counts that chip, in a size NES 2.0 cannot write.
        let counted_as_own = mapper == 82 && own.is_some();
        if let Some(size) =
            ines.prg_nvram_size().and_then(|size| u32::try_from(size).ok()).filter(|&size| size > 0)
            && !counted_as_own
        {
            chips.push(prg_nvram(mapper, submapper, size));
        }
        if battery {
            chips.extend(own);
            if chips.is_empty() {
                // A battery that keeps nothing the header counts.
                return None;
            }
        }
    } else if battery || mapper == 159 {
        // iNES 1.0 has a battery and no size: only a mapper that fixes the whole of what it
        // keeps says how much. An EEPROM needs no battery, and every board on 159 has its
        // X24C01, whatever bit 1 says.
        chips.push(fixed_by_the_mapper(mapper, ines)?);
    }
    chips.sort_by_key(|chip| std::cmp::Reverse(chip.size));
    Some(chips)
}

/// NES 2.0's PRG NVRAM on a board that has it: SRAM, or the EEPROM on Bandai's boards.
fn prg_nvram(mapper: u16, submapper: Option<u8>, size: u32) -> Save {
    match (mapper, submapper, size) {
        // The LZ93D50 with a 24C02.
        (16, Some(5), 256) => Save::new(SaveKind::Eeprom, size).part("24C02"),
        // The LZ93D50 with an X24C01.
        (159, _, 128) => Save::new(SaveKind::Eeprom, size).part("X24C01"),
        // The FCG boards and the Datach keep no SRAM, only an EEPROM, of a part the header
        // does not name.
        (16 | 157 | 159, ..) => Save::new(SaveKind::Eeprom, size),
        _ => Save::new(SaveKind::Sram, size),
    }
}

/// What a battery keeps that NES 2.0 counts nowhere: the RAM inside a Namco 163 or a Taito
/// X1-017, and a PRG ROM that the game rewrites to save.
fn kept_by_the_mapper(mapper: u16, ines: &Ines) -> Option<Save> {
    match mapper {
        19 => Some(Save::new(SaveKind::Sram, 128)),
        82 => Some(Save::new(SaveKind::Sram, 5 * 1024)),
        30 | 111 => flash(ines),
        _ => None,
    }
}

/// What a battery keeps on a mapper that always keeps the same and nothing else, for an iNES
/// 1.0 header that gives no size. `None` for a mapper whose boards differ.
fn fixed_by_the_mapper(mapper: u16, ines: &Ines) -> Option<Save> {
    match mapper {
        // The X1-005's 128 bytes, and the X1-017's 5 KiB.
        80 | 207 => Some(Save::new(SaveKind::Sram, 128)),
        82 => Some(Save::new(SaveKind::Sram, 5 * 1024)),
        159 => Some(Save::new(SaveKind::Eeprom, 128).part("X24C01")),
        30 | 111 => flash(ines),
        _ => None,
    }
}

/// The PRG ROM as a flash chip, on a board that saves by rewriting it.
fn flash(ines: &Ines) -> Option<Save> {
    let size = ines.prg_rom_size().and_then(|size| u32::try_from(size).ok());
    size.filter(|&size| size > 0).map(|size| Save::new(SaveKind::Flash, size))
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::{Ines, InesForm, InesTail};
    use crate::headers::values::{memories, slug};

    /// The mappers that switch the nametable mirroring as the game runs, so the header's bits say
    /// nothing about it: the licensed mappers that do, the clones built on MMC1, MMC3 and the VRCs,
    /// the Sachen 8259s, and the multicart mappers with a mirroring bit, from nesdev's page on
    /// each. A mapper not here is read by its bits, as an emulator reads it, and that includes
    /// most of NES 2.0's mappers from 256 up, which this list does not reach. 30, 32, 71, 78, 210
    /// and 218 depend on their submapper or their bits, and [`mirroring`] takes them apart.
    const SWITCHED: &[u16] = &[
        1, 4, 5, 7, 9, 10, 12, 14, 15, 16, 17, 18, 19, 21, 22, 23, 24, 25, 26, 28, 32, 33, 37, 41, 44, 45,
        47, 48, 49, 52, 56, 57, 58, 61, 62, 64, 65, 67, 68, 69, 74, 75, 78, 80, 82, 83, 85, 89, 90, 95, 97,
        105, 106, 112, 113, 114, 115, 116, 117, 118, 119, 121, 134, 137, 138, 139, 141, 150, 152, 153, 154,
        155, 156, 157, 158, 159, 165, 176, 182, 183, 187, 189, 191, 192, 194, 195, 196, 197, 205, 207, 209,
        211, 215, 217, 219, 225, 226, 227, 228, 229, 230, 231, 233, 234, 235, 236, 238, 242, 243, 245, 249,
        250, 252, 253, 254, 255,
    ];

    /// The `nes` medium an iNES or NES 2.0 header describes, keys 8 to 22 as the page defines them.
    ///
    /// - **iNES 1.0** gives the mapper, the two ROM sizes, the mirroring and the console, from
    ///   byte 7's Vs. and PlayChoice bits. Its byte 8, PRG RAM, is rarely right, and the page says
    ///   not to write `prg_ram` from it. It has no CHR RAM size and no timing, so those are left
    ///   out.
    /// - **An archaic header**, with junk in bytes 7 to 15, gives only the low four bits of the
    ///   mapper, which the page says to take.
    /// - **NES 2.0** gives every key but `board`.
    ///
    /// `mapper` comes only with `prg_rom`, `chr_rom` and `mirroring`, as the page requires: where
    /// one of those cannot be vouched for, it is left out too. `board` is NesCartDB's, and no
    /// header holds it.
    ///
    /// `save` is [`Ines::save`]'s.
    impl From<&Ines> for Medium {
        fn from(ines: &Ines) -> Medium {
            let mut medium = Medium::new(slug("nes"));
            let nes2 = ines.nes2();
            let prg_rom = ines.prg_rom_size().filter(|&size| size > 0);
            let chr_rom = ines.chr_rom_size();
            let mirroring = mirroring(ines);
            if let (Some(_), Some(_), Some(_)) = (prg_rom, chr_rom, mirroring) {
                medium = medium.kind_key(8, ines.mapper());
                if let Some(submapper) = ines.submapper() {
                    medium = medium.kind_key(9, submapper);
                }
            }
            if let Some(size) = prg_rom {
                medium = medium.kind_key(11, size);
            }
            if let Some(size) = chr_rom {
                medium = medium.kind_key(12, size);
            }
            if let Some(size) = ines.prg_ram_size() {
                medium = medium.kind_key(13, size);
            }
            if let Some(size) = ines.chr_ram_size() {
                medium = medium.kind_key(14, size);
            }
            if let Some(size) = ines.chr_nvram_size().filter(|&size| size > 0) {
                medium = medium.kind_key(15, size);
            }
            if let Some(mirroring) = mirroring {
                medium = medium.kind_key(16, mirroring);
            }
            if let Some(nes2) = nes2 {
                medium = medium
                    .kind_key(17, ["ntsc", "pal", "multiple", "dendy"][usize::from(nes2.timing & 0x03)]);
                let console = match nes2.flags7 & 0x03 {
                    3 => EXTENDED_CONSOLES.get(usize::from(nes2.system & 0x0F)).copied(),
                    console => Some(EXTENDED_CONSOLES[usize::from(console)]),
                };
                if let Some(console) = console {
                    medium = medium.kind_key(18, console);
                }
                if nes2.flags7 & 0x03 == 1 {
                    if let Some(ppu) = vs_ppu(nes2.system & 0x0F) {
                        medium = medium.kind_key(19, ppu);
                    }
                    if let Some(&hardware) = VS_HARDWARE.get(usize::from(nes2.system >> 4)) {
                        medium = medium.kind_key(20, hardware);
                    }
                }
                if nes2.expansion & 0x7F != 0 {
                    medium = medium.kind_key(21, nes2.expansion & 0x7F);
                }
                if nes2.misc_roms & 0x03 != 0 {
                    medium = medium.kind_key(22, nes2.misc_roms & 0x03);
                }
            } else if let (InesForm::Ines1, InesTail::Ines1(rest)) = (ines.form(), &ines.tail) {
                // iNES 1.0 has byte 7's first two bits too, Vs. Unisystem and PlayChoice-10, and
                // no byte 13 for a third console or for a Vs. board's PPU.
                if let Some(&console) = EXTENDED_CONSOLES[..3].get(usize::from(rest[0] & 0x03)) {
                    medium = medium.kind_key(18, console);
                }
            }
            medium.save(memories(ines.save()))
        }
    }

    /// The consoles NES 2.0 numbers, by byte 13's extended console type; byte 7's own 0 to 2 are
    /// the first three.
    const EXTENDED_CONSOLES: [&str; 13] = [
        "nes",
        "vs-system",
        "playchoice-10",
        "famiclone-decimal",
        "epsm",
        "vt01",
        "vt02",
        "vt03",
        "vt09",
        "vt32",
        "vt369",
        "um6578",
        "famicom-network-system",
    ];

    /// A Vs. System's hardware, by the high nibble of byte 13.
    const VS_HARDWARE: [&str; 7] = [
        "unisystem",
        "unisystem-rbi-baseball",
        "unisystem-tko-boxing",
        "unisystem-super-xevious",
        "unisystem-ice-climber",
        "dual-system",
        "dual-system-raid-on-bungeling-bay",
    ];

    /// A Vs. System's PPU, by the low nibble of byte 13. NES 2.0 now gives every RP2C03 and
    /// RC2C03 0, and once gave revisions of them 1, 6 and 7, which are all `rp2c03`. $C, the
    /// RC2C05-05, is not one the page lists.
    fn vs_ppu(nibble: u8) -> Option<&'static str> {
        Some(match nibble {
            0 | 1 | 6 | 7 => "rp2c03",
            2 => "rp2c04-0001",
            3 => "rp2c04-0002",
            4 => "rp2c04-0003",
            5 => "rp2c04-0004",
            8 => "rc2c05-01",
            9 => "rc2c05-02",
            0xA => "rc2c05-03",
            0xB => "rc2c05-04",
            _ => return None,
        })
    }

    /// How the nametables are mirrored: bit 0 of byte 6 for a board that wires it, bit 3 for one
    /// that brings four nametables, and `mapper` for a mapper that switches it.
    ///
    /// Bit 3 is taken first, as it is on the boards that set it: an MMC3 on TR1ROM has the RAM for
    /// four nametables, and its mirroring register drives nothing. `None` where neither the mapper
    /// nor its submapper settles it: mapper 210 without a submapper is a Namco 175, which is wired,
    /// or a Namco 340, which switches.
    fn mirroring(ines: &Ines) -> Option<&'static str> {
        let (bit0, bit3) = (ines.flags6 & 0x01 != 0, ines.flags6 & 0x08 != 0);
        let wired = if bit0 { "vertical" } else { "horizontal" };
        let mapper = ines.mapper();
        let submapper = ines.submapper();
        Some(match mapper {
            // UNROM 512: submapper 3 switches between the two, and the rest read both bits.
            30 if submapper == Some(3) => "mapper",
            30 => match (bit3, bit0) {
                (true, true) => "four-screen",
                (true, false) => "mapper",
                _ => wired,
            },
            // Bit 3 is a single-screen board here, either nametable.
            218 if bit3 => "single-screen",
            218 => wired,
            // Holy Diver's iNES headers set bit 3 for its switching between the two arrangements,
            // and Cosmo Carrier switches between the two single screens: no board on 78 has four.
            78 => "mapper",
            _ if bit3 => "four-screen",
            // Major League's G-101 ties every nametable to one.
            32 if submapper == Some(1) => "single-screen",
            // Fire Hawk's BF9097 switches; every other board on 71 is wired.
            71 if submapper == Some(1) => "mapper",
            210 => match submapper {
                Some(1) => wired,
                Some(2) => "mapper",
                _ => return None,
            },
            _ if SWITCHED.contains(&mapper) => "mapper",
            _ => wired,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A `.nes` file: this header, and as many bytes of ROM as it asks for.
    fn file(header: [u8; 16], rom: usize) -> Vec<u8> {
        let mut file = header.to_vec();
        file.resize(16 + rom, 0);
        file
    }

    /// A header, from the twelve bytes after the magic.
    fn header(rest: [u8; 12]) -> [u8; 16] {
        let mut header = [0; 16];
        header[..4].copy_from_slice(MAGIC);
        header[4..].copy_from_slice(&rest);
        header
    }

    #[test]
    fn an_ines_header_reads_its_fields() {
        // NROM-256: 32 KiB of PRG ROM, 8 KiB of CHR ROM, vertical mirroring.
        let nrom: Ines = read_back(&file(header([2, 1, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0]), 0xA000));
        assert_eq!(nrom.form(), InesForm::Ines1);
        assert_eq!((nrom.mapper(), nrom.submapper()), (0, None));
        assert_eq!((nrom.prg_rom_size(), nrom.chr_rom_size()), (Some(0x8000), Some(0x2000)));
        assert_eq!((nrom.prg_ram_size(), nrom.chr_ram_size()), (None, None), "iNES 1.0 has neither");

        // Mapper 69, whose high nibble is in byte 7.
        let fme7: Ines = read_back(&file(header([16, 32, 0x52, 0x40, 0, 0, 0, 0, 0, 0, 0, 0]), 0));
        assert_eq!((fme7.mapper(), fme7.battery()), (69, true));
    }

    #[test]
    fn junk_in_bytes_7_to_15_is_kept_and_only_the_low_nibble_believed() {
        let mut bytes = header([8, 16, 0x41, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        bytes[7..].copy_from_slice(b"DiskDude!");
        let dude: Ines = read_back(&file(bytes, 0));
        assert_eq!(dude.form(), InesForm::Archaic);
        assert_eq!(dude.tail, InesTail::Ines1(*b"DiskDude!"));
        assert_eq!(dude.mapper(), 4, "'D' would make it 68");
    }

    #[test]
    fn nes_2_0_gives_a_12_bit_mapper_a_submapper_and_every_memory() {
        // Mapper 342, submapper 1, 2 MiB of PRG ROM, 8 KiB of PRG NVRAM and of CHR RAM.
        let bytes = header([0x80, 0, 0x62, 0x58, 0x11, 0x00, 0x70, 0x07, 1, 0, 0, 0]);
        let ines: Ines = read_back(&file(bytes, 2 * 1024 * 1024));
        assert_eq!(ines.form(), InesForm::Nes2);
        assert_eq!((ines.mapper(), ines.submapper()), (342, Some(1)));
        assert_eq!(ines.prg_rom_size(), Some(2 * 1024 * 1024));
        assert_eq!((ines.prg_ram_size(), ines.prg_nvram_size()), (Some(0), Some(8192)));
        assert_eq!((ines.chr_ram_size(), ines.chr_nvram_size()), (Some(8192), Some(0)));
    }

    #[test]
    fn the_exponent_form_counts_bytes() {
        // 2^7 * 3 = 384 bytes of PRG ROM, and 2^10 * 1 of CHR ROM.
        let bytes = header([7 << 2 | 1, 10 << 2, 0, 0x08, 0, 0xFF, 0, 0, 0, 0, 0, 0]);
        let ines: Ines = read_back(&file(bytes, 384 + 1024));
        assert_eq!((ines.prg_rom_size(), ines.chr_rom_size()), (Some(384), Some(1024)));
        // 2^63 * 7 does not fit in 64 bits.
        assert_eq!(rom_size(63 << 2 | 3, Some(0x0F), 1), None);
    }

    #[test]
    fn a_nes_2_0_mark_on_sizes_past_the_file_is_junk() {
        let bytes = header([8, 0, 0x10, 0x08, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(read_back::<Ines>(&file(bytes, 128 * 1024)).form(), InesForm::Nes2);
        let short: Ines = read_back(&file(bytes, 64 * 1024));
        assert_eq!(short.form(), InesForm::Archaic, "128 KiB of PRG ROM in a 64 KiB file");
    }

    #[test]
    fn what_is_not_an_ines_header_is_not_read() {
        assert_eq!(Ines::read(b"NES\x1A\x01\x01"), None, "too short");
        assert_eq!(Ines::read(&file(*b"NES\x1B\x02\x01\x01\0\0\0\0\0\0\0\0\0", 0)), None);
        assert_eq!(Ines::read(&file(*b"UNIF\x02\x01\x01\0\0\0\0\0\0\0\0\0", 0)), None);
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<Ines>(2000, |noise: &mut Noise| {
            let mut file = MAGIC.to_vec();
            file.extend(noise.bytes(12));
            // Half of them NES 2.0, with sizes small enough to fit.
            if noise.byte() & 1 == 0 {
                file[7] = file[7] & 0xF3 | 0x08;
                file[9] &= 0x11;
            }
            let rom = usize::from(noise.byte()) * 4096;
            file.resize(16 + rom, 0);
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::{Medium, Memory, MemoryType};

        use super::{file, header};
        use crate::headers::nes::Ines;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(header: [u8; 16], rom: usize) -> Medium {
            let ines: Ines = read_back(&file(header, rom));
            let medium = Medium::from(&ines);
            conforms(&medium);
            medium
        }

        #[test]
        fn an_ines_1_0_header_gives_its_mapper_sizes_and_mirroring() {
            // The Legend of Zelda in iNES 1.0: MMC1, 128 KiB of PRG ROM, CHR RAM, a battery.
            let zelda = medium(header([8, 0, 0x12, 0, 1, 0, 0, 0, 0, 0, 0, 0]), 128 * 1024);
            let expected = Medium::new(slug("nes"))
                .kind_key(8, 1u64)
                .kind_key(11, 131_072u64)
                .kind_key(12, 0u64)
                .kind_key(16, "mapper")
                .kind_key(18, "nes");
            // No `prg_ram` from byte 8, no CHR RAM size or timing, and a battery with no size,
            // since MMC1's boards keep 8, 16 or 32 KiB.
            assert_eq!(zelda, expected);

            // NROM with no battery keeps no save, and wires its mirroring.
            let nrom = medium(header([2, 1, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0]), 0xA000);
            let expected = Medium::new(slug("nes"))
                .save(vec![])
                .kind_key(8, 0u64)
                .kind_key(11, 32_768u64)
                .kind_key(12, 8192u64)
                .kind_key(16, "vertical")
                .kind_key(18, "nes");
            assert_eq!(nrom, expected);

            // A Vs. game in iNES 1.0 names its console, and has no byte 13 for its PPU.
            let vs = medium(header([2, 2, 0x00, 0x01, 0, 0, 0, 0, 0, 0, 0, 0]), 0xC000);
            assert_eq!(vs.kind_keys.get(&18), Some(&"vs-system".into()));
            assert_eq!(vs.kind_keys.get(&19), None);
            // DiskDude's junk in byte 7 says nothing of the console.
            let mut junk = header([2, 1, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            junk[7..16].copy_from_slice(b"DiskDude!");
            assert_eq!(medium(junk, 0xA000).kind_keys.get(&18), None);
        }

        #[test]
        fn a_nes_2_0_header_gives_every_key_but_the_board() {
            // The page's example, as NES 2.0 records it: 8 KiB of PRG NVRAM and of CHR RAM.
            let zelda = medium(header([8, 0, 0x12, 0x08, 0, 0, 0x70, 0x07, 0, 0, 0, 1]), 128 * 1024);
            let expected = Medium::new(slug("nes"))
                .memory(Memory::new(MemoryType::Sram, 8192))
                .kind_key(8, 1u64)
                .kind_key(9, 0u64)
                .kind_key(11, 131_072u64)
                .kind_key(12, 0u64)
                .kind_key(13, 0u64)
                .kind_key(14, 8192u64)
                .kind_key(16, "mapper")
                .kind_key(17, "ntsc")
                .kind_key(18, "nes")
                .kind_key(21, 1u64);
            assert_eq!(zelda, expected);
        }

        #[test]
        fn a_vs_system_board_names_its_ppu_and_hardware() {
            // Mapper 99, four nametables, an RP2C04-0001 on a Unisystem.
            let vs = medium(header([2, 1, 0x38, 0x69, 0, 0, 0, 0, 0, 0x02, 0, 0]), 0xA000);
            assert_eq!(vs.kind_keys.get(&8), Some(&99u64.into()));
            assert_eq!(vs.kind_keys.get(&16), Some(&"four-screen".into()));
            assert_eq!(vs.kind_keys.get(&18), Some(&"vs-system".into()));
            assert_eq!(vs.kind_keys.get(&19), Some(&"rp2c04-0001".into()));
            assert_eq!(vs.kind_keys.get(&20), Some(&"unisystem".into()));

            // An extended console type, and no Vs. keys for it.
            let vt = medium(header([2, 1, 0, 0x0B, 0, 0, 0, 0, 0, 0x07, 0, 0]), 0xA000);
            assert_eq!(vt.kind_keys.get(&18), Some(&"vt03".into()));
            assert_eq!(vt.kind_keys.get(&19), None);
        }

        #[test]
        fn a_bandai_eeprom_is_an_eeprom() {
            // Mapper 16, submapper 5: an LZ93D50 with a 24C02.
            let dragon_ball = medium(header([16, 16, 0x02, 0x18, 0x50, 0, 0x20, 0, 0, 0, 0, 0]), 0x6_0000);
            assert_eq!(dragon_ball.save, Some(vec![Memory::new(MemoryType::Eeprom, 256).part("24C02")]));
            // Mapper 159 in iNES 1.0: the X24C01 is all its battery bit can mean.
            let mapper_159 = medium(header([16, 16, 0xF2, 0x90, 0, 0, 0, 0, 0, 0, 0, 0]), 0x6_0000);
            assert_eq!(mapper_159.save, Some(vec![Memory::new(MemoryType::Eeprom, 128).part("X24C01")]));
        }

        #[test]
        fn a_mappers_own_ram_comes_after_the_boards_and_flash_is_the_prg_rom() {
            // A Namco 163 with 8 KiB of PRG NVRAM and its own 128 bytes, both kept.
            let namco = medium(header([16, 16, 0x32, 0x18, 0, 0, 0x70, 0, 0, 0, 0, 0]), 0x6_0000);
            let expected = vec![Memory::new(MemoryType::Sram, 8192), Memory::new(MemoryType::Sram, 128)];
            assert_eq!(namco.save, Some(expected));
            // UNROM 512 saving into its flash: four-screen as well, which bit 3 and bit 0 say.
            let unrom = medium(header([32, 0, 0xEB, 0x18, 0, 0, 0, 0x07, 0, 0, 0, 0]), 512 * 1024);
            assert_eq!(unrom.save, Some(vec![Memory::new(MemoryType::Flash, 512 * 1024)]));
            assert_eq!(unrom.kind_keys.get(&16), Some(&"four-screen".into()));
        }

        #[test]
        fn mirroring_follows_the_mapper() {
            let mirroring = |flags6: u8, flags7: u8, mapper_byte: u8| {
                let bytes = header([2, 1, flags6, flags7, mapper_byte, 0, 0, 0, 0, 0, 0, 0]);
                medium(bytes, 0xA000).kind_keys.get(&16).cloned()
            };
            // MMC3 switches it, and on TR1ROM brings four nametables instead.
            assert_eq!(mirroring(0x40, 0, 0), Some("mapper".into()));
            assert_eq!(mirroring(0x48, 0, 0), Some("four-screen".into()));
            // Mapper 218's bit 3 is a single nametable.
            assert_eq!(mirroring(0xA8, 0xD0, 0), Some("single-screen".into()));
            assert_eq!(mirroring(0xA1, 0xD0, 0), Some("vertical".into()));
            // Mapper 210 says which board only through NES 2.0's submapper.
            let namco_175 = medium(header([2, 1, 0x20, 0xD8, 0x10, 0, 0, 0, 0, 0, 0, 0]), 0xA000);
            assert_eq!(namco_175.kind_keys.get(&16), Some(&"horizontal".into()));
            let unknown = medium(header([2, 1, 0x21, 0xD0, 0, 0, 0, 0, 0, 0, 0, 0]), 0xA000);
            assert_eq!((unknown.kind_keys.get(&16), unknown.kind_keys.get(&8)), (None, None));
            assert!(unknown.kind_keys.contains_key(&11), "the sizes stay");
            // Holy Diver's header sets bit 3, and its board has no RAM for four nametables.
            assert_eq!(mirroring(0xE8, 0x40, 0), Some("mapper".into()));
            // Tengen's 800037 and mapper 113 switch, whatever bit 0 says.
            assert_eq!(mirroring(0xE1, 0x90, 0), Some("mapper".into()));
            assert_eq!(mirroring(0x10, 0x70, 0), Some("mapper".into()));
        }

        #[test]
        fn a_chip_is_counted_once_and_an_eeprom_needs_no_battery() {
            // The X1-017's 5 KiB, which a NES 2.0 header counts as 8 KiB of PRG NVRAM.
            let x1_017 = medium(header([8, 16, 0x22, 0x58, 0, 0, 0x70, 0, 0, 0, 0, 0]), 0x4_0000);
            assert_eq!(x1_017.save, Some(vec![Memory::new(MemoryType::Sram, 5 * 1024)]));
            // Mapper 159 in iNES 1.0 with no battery bit still has its X24C01.
            let mapper_159 = medium(header([16, 16, 0xF0, 0x90, 0, 0, 0, 0, 0, 0, 0, 0]), 0x6_0000);
            assert_eq!(mapper_159.save, Some(vec![Memory::new(MemoryType::Eeprom, 128).part("X24C01")]));
        }

        #[test]
        fn a_nes_2_0_battery_that_keeps_nothing_counted_gives_no_save() {
            let bytes = header([8, 0, 0x12, 0x08, 0, 0, 0, 0, 0, 0, 0, 0]);
            assert_eq!(medium(bytes, 128 * 1024).save, None);
        }
    }
}
