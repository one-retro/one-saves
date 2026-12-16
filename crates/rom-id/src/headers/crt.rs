//! Commodore cartridges in VICE's CRT format: the header in front of the dump and the CHIP packets
//! after it, and the [`c64`](https://docs.1retro.com/specifications/media/c64/),
//! [`c128`](https://docs.1retro.com/specifications/media/c128/),
//! [`commodore-plus-4`](https://docs.1retro.com/specifications/media/commodore-plus-4/) and
//! [`vic-20`](https://docs.1retro.com/specifications/media/vic-20/) media it describes.
//!
//! A Commodore cartridge carries no header that names its hardware. A CRT file records it: 64 bytes
//! that give the hardware type, then one CHIP packet for each chip or bank of the cartridge. CCS64
//! made the format for the C64, and VICE 2.0 extended it to its other machines, so the header's
//! first sixteen bytes say which machine's list the type is from. One type, [`Crt`], serves the
//! four kinds, and a fifth machine, the CBM-II, which has no kind.
//!
//! [VICE's manual](https://vice-emu.sourceforge.io/vice_17.html) is the reference for every field,
//! and VICE's `crt.c` for what a reader checks. A field of more than one byte is big-endian.

use super::HeaderReader;
use super::values::{ascii, unpadded};
use crate::source::Source;
use crate::{Save, SaveKind};

/// The length of the header the format defines.
const LEN: usize = 0x40;
/// The four bytes every CHIP packet opens with.
const CHIP: &[u8; 4] = b"CHIP";

/// The machine whose cartridge a CRT file holds, by the signature in its first sixteen bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrtMachine {
    /// `C64 CARTRIDGE`: a Commodore 64 cartridge, or a C128 one that runs in C64 mode.
    C64,
    /// `C128 CARTRIDGE`: a cartridge that works only in a Commodore 128's own mode.
    C128,
    /// `CBM2 CARTRIDGE`: a CBM-II cartridge.
    Cbm2,
    /// `VIC20 CARTRIDGE`: a VIC-20 cartridge.
    Vic20,
    /// `PLUS4 CARTRIDGE`: a Commodore 16 or Plus/4 cartridge.
    Plus4,
}

impl CrtMachine {
    /// Every machine, in the order VICE checks their signatures.
    const ALL: [CrtMachine; 5] =
        [CrtMachine::C64, CrtMachine::C128, CrtMachine::Cbm2, CrtMachine::Vic20, CrtMachine::Plus4];

    /// The signature a CRT file for this machine opens with, padded with spaces to sixteen bytes.
    #[must_use]
    pub fn signature(self) -> &'static [u8; 16] {
        match self {
            CrtMachine::C64 => b"C64 CARTRIDGE   ",
            CrtMachine::C128 => b"C128 CARTRIDGE  ",
            CrtMachine::Cbm2 => b"CBM2 CARTRIDGE  ",
            CrtMachine::Vic20 => b"VIC20 CARTRIDGE ",
            CrtMachine::Plus4 => b"PLUS4 CARTRIDGE ",
        }
    }
}

/// A CRT file's header, $00 to $3F and any bytes a longer header holds, and the CHIP packets'
/// headers after it.
///
/// The signature at $00 is kept as [`machine`](Crt::machine), which
/// [`to_bytes`](HeaderReader::to_bytes) writes back.
///
/// ```
/// use rom_id::headers::{HeaderReader, crt::{Crt, CrtMachine}};
///
/// // An 8 KiB generic C64 cartridge: EXROM active, GAME inactive, one chip at $8000.
/// let mut file = b"C64 CARTRIDGE   \0\0\0\x40\x01\x00\0\0\0\x01".to_vec();
/// file.resize(0x40, 0);
/// file.extend_from_slice(b"CHIP\0\0\x20\x10\0\0\0\0\x80\x00\x20\x00");
/// file.resize(0x40 + 0x2010, 0);
/// let crt = Crt::read(&file).unwrap();
/// assert_eq!((crt.machine, crt.hardware_type, crt.chips.len()), (CrtMachine::C64, 0, 1));
/// assert_eq!(&file[crt.range()], &crt.to_bytes()[..]);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crt {
    /// $00: the machine, which the signature names.
    pub machine: CrtMachine,
    /// $10: the header's length, at least $40, where the first CHIP packet starts.
    pub header_len: u32,
    /// $14: the format's version, major in the high byte: $0100, $0101 for VICE's 1.1, which
    /// added $1A, or $0200 for VICE's 2.0, which added the other machines.
    pub version: u16,
    /// $16: the hardware type, by VICE's number for it in the machine's list.
    pub hardware_type: u16,
    /// $18: the EXROM line a C64 cartridge starts with, 0 for active and 1 for inactive.
    pub exrom: u8,
    /// $19: the GAME line a C64 cartridge starts with, read as $18 is.
    pub game: u8,
    /// $1A: the hardware's revision, from version 1.1 on.
    pub subtype: u8,
    /// $1B to $1F: reserved.
    pub reserved: [u8; 5],
    /// $20: the cartridge's name, as whoever made the file typed it, padded with NULs.
    pub name: [u8; 32],
    /// $40 on, up to [`header_len`](Crt::header_len): what a header longer than the format's holds
    /// past it, which VICE skips.
    pub extra: Vec<u8>,
    /// The CHIP packets after the header, in the file's order, as far as they read whole. Not part
    /// of the header's bytes: each packet's own header sits in front of its chip's contents, and
    /// [`CrtChip::to_bytes`] gives it back.
    pub chips: Vec<CrtChip>,
}

/// A CHIP packet's header: the sixteen bytes in front of one chip's contents in a CRT file.
///
/// The `CHIP` at $00 is not kept, and [`to_bytes`](CrtChip::to_bytes) writes it back. Nor are the
/// chip's contents, which are the ROM rather than a header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrtChip {
    /// Where the packet started in the file. Not a field of the packet.
    pub offset: u64,
    /// $04: the packet's length, these sixteen bytes and the chip's contents together.
    pub packet_len: u32,
    /// $08: what the chip is: 0 for ROM, 1 for RAM, 2 for flash and 3 for EEPROM. The format
    /// calls this informal.
    pub chip_type: u16,
    /// $0A: the bank the chip's contents appear in, by its logical number.
    pub bank: u16,
    /// $0C: the address the contents load at, within the bank.
    pub load_address: u16,
    /// $0E: the contents' length in bytes.
    pub size: u16,
}

impl CrtChip {
    /// A packet header's length.
    pub const LEN: usize = 16;

    /// The packet's header, exactly as it was read.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; CrtChip::LEN] {
        let mut bytes = [0; CrtChip::LEN];
        bytes[..4].copy_from_slice(CHIP);
        bytes[4..8].copy_from_slice(&self.packet_len.to_be_bytes());
        bytes[8..10].copy_from_slice(&self.chip_type.to_be_bytes());
        bytes[10..12].copy_from_slice(&self.bank.to_be_bytes());
        bytes[12..14].copy_from_slice(&self.load_address.to_be_bytes());
        bytes[14..16].copy_from_slice(&self.size.to_be_bytes());
        bytes
    }
}

impl HeaderReader for Crt {
    /// Reads the header at the start of a `.crt` file, and the CHIP packets after it.
    ///
    /// The signature has to be one of the five, and the header's length at least $40 and inside
    /// the file, which is what VICE checks: it refuses the files that give $20. A CHIP packet is
    /// kept where VICE would read it, its contents inside its packet and below $10000, and the
    /// whole packet inside the file. The first that is not ends the list.
    fn read(file: &[u8]) -> Option<Self> {
        let crt = Crt::read_header(file)?;
        let end = usize::try_from(crt.header_len).ok()?;
        Some(Crt { extra: file.get(LEN..end)?.to_vec(), chips: chips(file, end), ..crt })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN + self.extra.len());
        bytes.extend_from_slice(self.machine.signature());
        bytes.extend_from_slice(&self.header_len.to_be_bytes());
        bytes.extend_from_slice(&self.version.to_be_bytes());
        bytes.extend_from_slice(&self.hardware_type.to_be_bytes());
        bytes.extend_from_slice(&[self.exrom, self.game, self.subtype]);
        bytes.extend_from_slice(&self.reserved);
        bytes.extend_from_slice(&self.name);
        bytes.extend_from_slice(&self.extra);
        bytes
    }
}

/// The CHIP packets from `at` on, as far as each reads whole.
fn chips(file: &[u8], mut at: usize) -> Vec<CrtChip> {
    let mut chips = Vec::new();
    while let Some(b) = file.get(at..at + CrtChip::LEN) {
        if b[..4] != CHIP[..] {
            break;
        }
        let packet_len = u32::from_be_bytes([b[4], b[5], b[6], b[7]]);
        let load_address = u16::from_be_bytes([b[12], b[13]]);
        let size = u16::from_be_bytes([b[14], b[15]]);
        // What VICE's crt_read_chip_header refuses: contents larger than their packet, or that
        // run past the top of the address space.
        let fits = u64::from(size) + CrtChip::LEN as u64 <= u64::from(packet_len)
            && u32::from(load_address) + u32::from(size) <= 0x1_0000;
        let Some(end) = usize::try_from(packet_len).ok().and_then(|len| at.checked_add(len)) else { break };
        if !fits || end > file.len() {
            break;
        }
        chips.push(CrtChip {
            offset: at as u64,
            packet_len,
            chip_type: u16::from_be_bytes([b[8], b[9]]),
            bank: u16::from_be_bytes([b[10], b[11]]),
            load_address,
            size,
        });
        at = end;
    }
    chips
}

impl Crt {
    /// The header at the start of `file`, without the bytes a longer header holds past $40 or the
    /// CHIP packets after it: what the crate's identification reads, since a cartridge of many
    /// banks has hundreds of packets. The header's length is checked as
    /// [`read`](HeaderReader::read) checks it, and [`extra`](Crt::extra) and
    /// [`chips`](Crt::chips) are empty.
    pub(crate) fn read_header<S: Source + ?Sized>(file: &S) -> Option<Self> {
        let header: &[u8; LEN] = file.array(0)?;
        let machine = CrtMachine::ALL.into_iter().find(|machine| header[..16] == machine.signature()[..])?;
        let header_len = u32::from_be_bytes(header[0x10..0x14].try_into().ok()?);
        usize::try_from(header_len).ok().filter(|&end| end >= LEN && end as u64 <= file.size())?;
        Some(Crt {
            machine,
            header_len,
            version: u16::from_be_bytes([header[0x14], header[0x15]]),
            hardware_type: u16::from_be_bytes([header[0x16], header[0x17]]),
            exrom: header[0x18],
            game: header[0x19],
            subtype: header[0x1A],
            reserved: header[0x1B..0x20].try_into().ok()?,
            name: header[0x20..0x40].try_into().ok()?,
            extra: Vec::new(),
            chips: Vec::new(),
        })
    }

    /// The memory the cartridge keeps its saves in, as each kind's page gives it: an EasyFlash's
    /// flash, a GMod2's EEPROM, a GMod3's flash at the size its CHIP packets add up to, a C128
    /// cartridge's EEPROM on type 5, a Mega-Cart's RAM, and empty for a cartridge with no memory
    /// that keeps anything.
    ///
    /// `None` for a type whose memory VICE writes back and the page does not size, for a GMod3
    /// whose packets are not a size VICE takes, for a type past the end of VICE's list, and for a
    /// CBM-II cartridge, which no kind covers.
    #[must_use]
    pub fn save(&self) -> Option<Vec<Save>> {
        save(self)
    }

    /// Whether the header has the subtype at $1A, which version 1.1 added.
    #[must_use]
    pub fn has_subtype(&self) -> bool {
        self.version >= 0x0101
    }

    /// The name as text, without the NULs and spaces that pad it. `None` where that leaves
    /// nothing, or a byte that is not printable ASCII.
    #[must_use]
    pub fn name_text(&self) -> Option<String> {
        ascii(unpadded(&self.name, b"\0 "))
    }
}

/// The last type in each machine's list, as VICE's current sources number them. A type past it
/// is one this module cannot say anything of but its number.
const C64_LAST: u16 = 87;
const C128_LAST: u16 = 5;
const PLUS4_LAST: u16 = 4;
const VIC20_LAST: u16 = 10;

/// The C64 types whose memory VICE writes back to its file, flash, an EEPROM or RAM a battery
/// keeps, that the page does not size: Expert, Retro Replay, MMC64, MMC Replay, RR-Net MK3, REX
/// RAM-Floppy, RAMLink, Megabyter and Magic Desk Plus. They keep something, so their `save`
/// is not `[]`, and they are left out rather than sized from nothing.
const C64_WRITABLE: [u16; 9] = [6, 36, 37, 38, 58, 67, 73, 86, 87];

/// The VIC-20 types VICE writes back to their file that the page does not size: the Vic Flash
/// Plugin, UltiMem and Final Expansion, which are flash, and Minimon.
const VIC20_WRITABLE: [u16; 4] = [3, 4, 5, 10];

/// The sizes VICE takes a GMod3's flash to be, from the CHIP packets it holds.
const GMOD3_SIZES: [u32; 4] = [2 << 20, 4 << 20, 8 << 20, 16 << 20];

/// The memory the cartridge keeps a save in, by its machine's list and type.
fn save(crt: &Crt) -> Option<Vec<Save>> {
    let m93c86 = || Save::new(SaveKind::Eeprom, 2048).part("M93C86");
    let hardware = crt.hardware_type;
    Some(match crt.machine {
        CrtMachine::C64 => match hardware {
            32 => vec![Save::new(SaveKind::Flash, 1 << 20)],
            60 => vec![m93c86()],
            62 => vec![Save::new(SaveKind::Flash, gmod3_flash(crt)?)],
            _ if C64_WRITABLE.contains(&hardware) || hardware > C64_LAST => return None,
            _ => vec![],
        },
        CrtMachine::C128 => match hardware {
            5 => vec![m93c86()],
            _ if hardware > C128_LAST => return None,
            _ => vec![],
        },
        CrtMachine::Plus4 if hardware <= PLUS4_LAST => vec![],
        CrtMachine::Vic20 => match hardware {
            1 => vec![Save::new(SaveKind::Sram, 8192)],
            _ if VIC20_WRITABLE.contains(&hardware) || hardware > VIC20_LAST => return None,
            _ => vec![],
        },
        CrtMachine::Plus4 | CrtMachine::Cbm2 => return None,
    })
}

/// A GMod3's flash, as VICE's gmod3_crt_attach takes it: 8 KiB for each CHIP packet, all of
/// 8 KiB, adding up to 2, 4, 8 or 16 MiB.
fn gmod3_flash(crt: &Crt) -> Option<u32> {
    if crt.chips.iter().any(|chip| chip.size != 0x2000) {
        return None;
    }
    let size = u32::try_from(crt.chips.len()).ok()?.checked_mul(0x2000)?;
    GMOD3_SIZES.contains(&size).then_some(size)
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::{Crt, CrtMachine};
    use crate::headers::NoMedium;
    use crate::headers::values::{memories, slug};

    /// The C64 types whose CRT VICE reads $1A for, the ones with more than one revision: Comal-80,
    /// Retro Replay and Nordic Replay, RGCD and Hucky, and Magic Desk Plus's five.
    const C64_REVISIONS: [u16; 4] = [21, 36, 57, 87];

    /// The medium a CRT header describes, keys 8 to 10 as each kind's page defines them.
    ///
    /// The signature picks the kind, and a CBM-II cartridge, which no kind covers, gives
    /// [`NoMedium`]. `crt_type` is $16 whatever it holds. `subtype` comes from a header of version
    /// 1.1 or later, for a type VICE reads it for: every other type has one revision, and the
    /// pages leave the key out for it. `startup` is a C64 generic cartridge's alone, from $18 and
    /// $19, and left out where both lines read 1, or either reads something else.
    /// `ram_expansion` is in no header, and left out.
    ///
    /// `save` is [`Crt::save`]'s.
    impl TryFrom<&Crt> for Medium {
        type Error = NoMedium;

        fn try_from(crt: &Crt) -> Result<Medium, NoMedium> {
            let kind = match crt.machine {
                CrtMachine::C64 => "c64",
                CrtMachine::C128 => "c128",
                CrtMachine::Plus4 => "commodore-plus-4",
                CrtMachine::Vic20 => "vic-20",
                CrtMachine::Cbm2 => return Err(NoMedium("a CBM-II cartridge, which no kind covers")),
            };
            let hardware = crt.hardware_type;
            let mut medium = Medium::new(slug(kind)).kind_key(8, hardware);
            let revisions = crt.machine == CrtMachine::C64 && C64_REVISIONS.contains(&hardware);
            if crt.has_subtype() && revisions {
                medium = medium.kind_key(9, crt.subtype);
            }
            if crt.machine == CrtMachine::C64 && hardware == 0 {
                let startup = match (crt.exrom, crt.game) {
                    (0, 1) => Some("8k"),
                    (0, 0) => Some("16k"),
                    (1, 0) => Some("ultimax"),
                    _ => None,
                };
                if let Some(startup) = startup {
                    medium = medium.kind_key(10, startup);
                }
            }
            Ok(medium.save(memories(crt.save())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A CRT header for `machine`: this version, hardware type, EXROM, GAME and subtype, and the
    /// name `ATTACK OF THE MUTANT CAMELS`.
    fn header(
        machine: CrtMachine,
        version: u16,
        hardware_type: u16,
        lines: (u8, u8),
        subtype: u8,
    ) -> Vec<u8> {
        let mut header = machine.signature().to_vec();
        header.extend_from_slice(&0x40u32.to_be_bytes());
        header.extend_from_slice(&version.to_be_bytes());
        header.extend_from_slice(&hardware_type.to_be_bytes());
        header.extend_from_slice(&[lines.0, lines.1, subtype]);
        header.resize(0x20, 0);
        header.extend_from_slice(b"ATTACK OF THE MUTANT CAMELS");
        header.resize(0x40, 0);
        header
    }

    /// Adds a CHIP packet to `file`: a chip of this type, bank, load address and size, filled with
    /// its bank's number.
    fn chip(file: &mut Vec<u8>, chip_type: u16, bank: u16, load_address: u16, size: u16) {
        file.extend_from_slice(CHIP);
        file.extend_from_slice(&(u32::from(size) + 16).to_be_bytes());
        file.extend_from_slice(&chip_type.to_be_bytes());
        file.extend_from_slice(&bank.to_be_bytes());
        file.extend_from_slice(&load_address.to_be_bytes());
        file.extend_from_slice(&size.to_be_bytes());
        file.resize(file.len() + usize::from(size), bank.to_be_bytes()[1]);
    }

    /// Every packet's header is the bytes at its offset.
    #[track_caller]
    fn chips_read_back(file: &[u8], crt: &Crt) {
        for chip in &crt.chips {
            let at = usize::try_from(chip.offset).unwrap();
            assert_eq!(&file[at..at + CrtChip::LEN], &chip.to_bytes()[..]);
        }
    }

    #[test]
    fn a_generic_c64_cartridge_reads_its_fields() {
        let mut file = header(CrtMachine::C64, 0x0100, 0, (0, 1), 0);
        chip(&mut file, 0, 0, 0x8000, 0x2000);
        let crt: Crt = read_back(&file);
        assert_eq!((crt.machine, crt.header_len, crt.version), (CrtMachine::C64, 0x40, 0x0100));
        assert_eq!((crt.hardware_type, crt.exrom, crt.game, crt.has_subtype()), (0, 0, 1, false));
        assert_eq!(crt.name_text().as_deref(), Some("ATTACK OF THE MUTANT CAMELS"));
        let expected = CrtChip {
            offset: 0x40,
            packet_len: 0x2010,
            chip_type: 0,
            bank: 0,
            load_address: 0x8000,
            size: 0x2000,
        };
        assert_eq!(crt.chips, vec![expected]);
        chips_read_back(&file, &crt);
    }

    #[test]
    fn each_signature_names_its_machine() {
        for machine in CrtMachine::ALL {
            let crt: Crt = read_back(&header(machine, 0x0200, 1, (0, 0), 0));
            assert_eq!((crt.machine, crt.chips.len()), (machine, 0));
        }
    }

    #[test]
    fn a_longer_header_keeps_what_it_holds_past_the_formats() {
        let mut file = header(CrtMachine::Vic20, 0x0200, 1, (0, 0), 0);
        file[0x13] = 0x48;
        file.extend_from_slice(b"EXTRA!!!");
        chip(&mut file, 0, 0, 0xA000, 0x2000);
        chip(&mut file, 1, 1, 0xA000, 0x2000);
        let crt: Crt = read_back(&file);
        assert_eq!((crt.header_len, crt.extra.as_slice()), (0x48, &b"EXTRA!!!"[..]));
        assert_eq!(crt.chips.iter().map(|chip| chip.offset).collect::<Vec<_>>(), [0x48, 0x48 + 0x2010]);
        chips_read_back(&file, &crt);
    }

    #[test]
    fn the_packets_end_at_the_first_that_does_not_read_whole() {
        let mut file = header(CrtMachine::C64, 0x0100, 5, (0, 0), 0);
        chip(&mut file, 0, 0, 0x8000, 0x2000);
        chip(&mut file, 0, 1, 0x8000, 0x2000);
        // Cut into the second packet's contents.
        file.truncate(file.len() - 1);
        assert_eq!(read_back::<Crt>(&file).chips.len(), 1);

        // Contents larger than their packet.
        let mut file = header(CrtMachine::C64, 0x0100, 5, (0, 0), 0);
        chip(&mut file, 0, 0, 0x8000, 0x2000);
        file[0x47] = 0x0F;
        assert_eq!(read_back::<Crt>(&file).chips, vec![]);

        // Contents that would run past $FFFF.
        let mut file = header(CrtMachine::C64, 0x0100, 5, (0, 0), 0);
        chip(&mut file, 0, 0, 0xE001, 0x2000);
        assert_eq!(read_back::<Crt>(&file).chips, vec![]);

        // Something after the last packet that is not one.
        let mut file = header(CrtMachine::C64, 0x0100, 5, (0, 0), 0);
        chip(&mut file, 0, 0, 0x8000, 0x2000);
        file.extend_from_slice(b"CHOP\0\0\0\x10\0\0\0\0\0\0\0\0");
        assert_eq!(read_back::<Crt>(&file).chips.len(), 1);
    }

    #[test]
    fn what_is_not_a_crt_header_is_not_read() {
        let file = header(CrtMachine::C64, 0x0100, 0, (0, 1), 0);
        assert_eq!(Crt::read(&file[..0x3F]), None, "too short");
        let mut wrong = file.clone();
        wrong[..16].copy_from_slice(b"C64 CARTRIDGE\0\0\0");
        assert_eq!(Crt::read(&wrong), None, "a signature padded with NULs");
        let mut short = file.clone();
        short[0x13] = 0x20;
        assert_eq!(Crt::read(&short), None, "a header length of $20, which VICE refuses");
        let mut long = file;
        long[0x13] = 0x50;
        assert_eq!(Crt::read(&long), None, "a header longer than the file");
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<Crt>(1000, |noise: &mut Noise| {
            let machine = CrtMachine::ALL[usize::from(noise.byte()) % 5];
            let mut file = machine.signature().to_vec();
            let extra = usize::from(noise.byte() & 0x0F);
            file.extend_from_slice(&(0x40 + u32::try_from(extra).unwrap()).to_be_bytes());
            file.extend(noise.bytes(0x2C + extra));
            for _ in 0..noise.byte() & 3 {
                let size = u16::from(noise.byte()) * 32;
                chip(&mut file, u16::from(noise.byte() & 3), u16::from(noise.byte()), 0x8000, size);
            }
            // Sometimes a packet cut short, or bytes that are no packet.
            match noise.byte() & 3 {
                0 => file.truncate(file.len().saturating_sub(5).max(0x40 + extra)),
                1 => file.extend(noise.bytes(20)),
                _ => {}
            }
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::{Medium, Memory, MemoryType};

        use super::{chip, header};
        use crate::headers::NoMedium;
        use crate::headers::crt::{Crt, CrtMachine};
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(file: &[u8]) -> Medium {
            let crt: Crt = read_back(file);
            let medium = Medium::try_from(&crt).expect("a kind's medium");
            conforms(&medium);
            medium
        }

        #[test]
        fn a_generic_c64_cartridge_says_how_it_starts() {
            let mut file = header(CrtMachine::C64, 0x0100, 0, (0, 1), 0);
            chip(&mut file, 0, 0, 0x8000, 0x2000);
            let expected = Medium::new(slug("c64")).save(vec![]).kind_key(8, 0u64).kind_key(10, "8k");
            assert_eq!(medium(&file), expected);

            let startup =
                |lines| medium(&header(CrtMachine::C64, 0x0100, 0, lines, 0)).kind_keys.get(&10).cloned();
            assert_eq!(startup((0, 0)), Some("16k".into()));
            assert_eq!(startup((1, 0)), Some("ultimax".into()));
            assert_eq!(startup((1, 1)), None, "a cartridge that starts switched off");
            assert_eq!(startup((2, 0)), None);
            // Only a generic cartridge's lines are read.
            let ocean = medium(&header(CrtMachine::C64, 0x0100, 5, (0, 0), 0));
            assert_eq!(ocean.kind_keys.get(&10), None);
        }

        #[test]
        fn an_easyflash_gives_the_pages_example() {
            let mut file = header(CrtMachine::C64, 0x0100, 32, (1, 0), 0);
            chip(&mut file, 2, 0, 0x8000, 0x2000);
            chip(&mut file, 2, 0, 0xA000, 0x2000);
            let expected =
                Medium::new(slug("c64")).memory(Memory::new(MemoryType::Flash, 1_048_576)).kind_key(8, 32u64);
            assert_eq!(medium(&file), expected);
        }

        #[test]
        fn a_gmod2_saves_to_its_eeprom_and_a_gmod3_to_its_flash() {
            let gmod2 = medium(&header(CrtMachine::C64, 0x0100, 60, (0, 1), 0));
            assert_eq!(gmod2.save, Some(vec![Memory::new(MemoryType::Eeprom, 2048).part("M93C86")]));

            let mut file = header(CrtMachine::C64, 0x0100, 62, (0, 1), 0);
            for bank in 0..255 {
                chip(&mut file, 2, bank, 0x8000, 0x2000);
            }
            assert_eq!(medium(&file).save, None, "255 banks are no size of flash VICE takes");
            chip(&mut file, 2, 255, 0x8000, 0x2000);
            assert_eq!(medium(&file).save, Some(vec![Memory::new(MemoryType::Flash, 2 << 20)]));
        }

        #[test]
        fn a_subtype_is_written_only_for_a_type_with_revisions() {
            // A Nordic Replay, in a header that has $1A.
            let nordic = medium(&header(CrtMachine::C64, 0x0101, 36, (0, 0), 1));
            assert_eq!(nordic.kind_keys.get(&9), Some(&1u64.into()));
            assert_eq!(nordic.save, None, "a Retro Replay's flash, which the page does not size");
            // A 1.0 header has no $1A.
            let old = medium(&header(CrtMachine::C64, 0x0100, 36, (0, 0), 1));
            assert_eq!(old.kind_keys.get(&9), None);
            // An Ocean cartridge has one revision.
            let ocean = medium(&header(CrtMachine::C64, 0x0200, 5, (0, 0), 0));
            assert_eq!((ocean.kind_keys.get(&9), ocean.save), (None, Some(vec![])));
        }

        #[test]
        fn a_type_past_vices_list_says_nothing_of_its_save() {
            let future = medium(&header(CrtMachine::C64, 0x0200, 200, (0, 0), 0));
            assert_eq!((future.kind_keys.get(&8), future.save), (Some(&200u64.into()), None));
        }

        #[test]
        fn a_c128_cartridge_is_numbered_from_its_own_list() {
            let generic = medium(&header(CrtMachine::C128, 0x0200, 0, (0, 0), 0));
            assert_eq!(generic, Medium::new(slug("c128")).save(vec![]).kind_key(8, 0u64));
            let gmod2 = medium(&header(CrtMachine::C128, 0x0200, 5, (0, 0), 0));
            assert_eq!(gmod2.save, Some(vec![Memory::new(MemoryType::Eeprom, 2048).part("M93C86")]));
            // A C128 header's lines say nothing: there is no startup key on its page.
            assert_eq!(generic.kind_keys.get(&10), None);
        }

        #[test]
        fn a_plus_4_cartridge_keeps_no_save() {
            let generic = medium(&header(CrtMachine::Plus4, 0x0200, 0, (0, 0), 0));
            assert_eq!(generic, Medium::new(slug("commodore-plus-4")).save(vec![]).kind_key(8, 0u64));
            let speedy = medium(&header(CrtMachine::Plus4, 0x0200, 4, (0, 0), 0));
            assert_eq!(speedy.save, Some(vec![]));
        }

        #[test]
        fn a_vic_20_mega_cart_keeps_ram_and_a_flash_cartridge_says_nothing() {
            let generic = medium(&header(CrtMachine::Vic20, 0x0200, 0, (0, 0), 0));
            assert_eq!(generic, Medium::new(slug("vic-20")).save(vec![]).kind_key(8, 0u64));
            let mega_cart = medium(&header(CrtMachine::Vic20, 0x0200, 1, (0, 0), 0));
            assert_eq!(mega_cart.save, Some(vec![Memory::new(MemoryType::Sram, 8192)]));
            let final_expansion = medium(&header(CrtMachine::Vic20, 0x0200, 5, (0, 0), 0));
            assert_eq!(final_expansion.save, None);
        }

        #[test]
        fn a_cbm_ii_cartridge_is_no_kinds() {
            let crt: Crt = read_back(&header(CrtMachine::Cbm2, 0x0200, 0, (0, 0), 0));
            assert!(matches!(Medium::try_from(&crt), Err(NoMedium(_))));
        }
    }
}
