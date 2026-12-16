//! A SNES's HDMA: the tables its channels read from the ROM over one frame.
//!
//! The function takes the registers in and leaves the save state's layout out. Each emulator, and
//! each MiSTer core, keeps a channel's registers in a layout of its own, which a caller reading the
//! state already knows. It hands over what the registers hold, and [`hdma`] walks the tables as the
//! console would.

use super::{Error, Excerpt, Read, excerpts};
use crate::headers::snes::SnesHeader;

/// How many lines HDMA runs on in a frame, at most: 240 with overscan, 225 without.
pub const LINES: u32 = 240;

/// How many bytes one transfer moves in each of DMAP's eight transfer modes.
const UNIT: [u16; 8] = [1, 2, 2, 4, 4, 4, 2, 4];

/// One DMA channel's registers, as far as HDMA reads them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HdmaChannel {
    /// $43x0, DMAP: the transfer mode (bits 0 to 2), indirect addressing (bit 6), and the
    /// direction (bit 7), set where the channel writes to the table's side of the bus rather than
    /// reading from it.
    pub dmap: u8,
    /// $43x2 and $43x3, A1T: where the table starts in its bank.
    pub a1t: u16,
    /// $43x4, A1B: the table's bank.
    pub a1b: u8,
    /// $43x7, DASB: the bank an indirect table's entries point into.
    pub dasb: u8,
}

/// The registers HDMA runs on: which channels run, and each channel's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HdmaRegisters {
    /// $420C, HDMAEN: bit `n` runs channel `n`.
    pub hdmaen: u8,
    /// Channels 0 to 7, $4300 to $437F.
    pub channels: [HdmaChannel; 8],
}

/// The excerpts of the ROM that the HDMA channels `registers` runs read over one frame.
///
/// `file` is the ROM file `header` was read from, a copier's header and all. Each channel that
/// HDMAEN runs is walked from its table's start, A1T in bank A1B, for up to [`LINES`] lines, as a
/// frame starts it: a line count, then a transfer's bytes in a direct table or a pointer into bank
/// DASB in an indirect one, a transfer on each line where the count's top bit repeats it and on
/// the first otherwise, until a count of 0 ends the table.
///
/// - **What is not ROM is skipped.** A byte in work RAM, a register or the cartridge's RAM is in
///   the state already, and has no excerpt. Where a line count or a pointer is not in the ROM, the
///   walk cannot know what comes next, and that channel stops there: a table in work RAM gives no
///   excerpt at all, even where its entries point into the ROM.
/// - **Where the ROM ends inside a run**, the excerpt holds what is there and its `requested`
///   says how much was read. A walk that reaches past the end stops, since it cannot read the next
///   count, but carries what it asked for.
/// - **Every excerpt has its address**, and splits where the addresses stop being consecutive: a
///   table wraps within its bank, and a LoROM bank's last byte is not next to the next bank's
///   first on the bus.
/// - **The cap is an error.** No eight channels in one frame can read more than 13,440 bytes, so
///   [`Error::TooLarge`] means the registers are not ones a console holds.
///
/// [`Error::Unmapped`] where the header's mapping lets a chip switch banks: an SA-1, an S-DD1 or an
/// SPC7110 board, whose bank registers this does not have.
///
/// ```
/// use rom_id::excerpt::snes::{HdmaChannel, HdmaRegisters, hdma};
/// use rom_id::headers::{HeaderReader, snes::SnesHeader};
///
/// # let mut rom = vec![0u8; 0x8_0000];
/// # rom[0x7FC0..0x7FD5].copy_from_slice(b"HDMA                 ");
/// # rom[0x7FDC..0x7FE0].copy_from_slice(&[0xFF, 0xFF, 0x00, 0x00]);
/// # rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000u16.to_le_bytes());
/// # rom[0] = 0x78;
/// // A table at $00:9000: 32 lines of one value, 32 of another, then the end.
/// rom[0x1000..0x1005].copy_from_slice(&[32, 0x0F, 32, 0x08, 0]);
/// let header = SnesHeader::read(&rom).unwrap();
/// let mut registers = HdmaRegisters { hdmaen: 0b1, ..Default::default() };
/// registers.channels[0] = HdmaChannel { dmap: 0x00, a1t: 0x9000, a1b: 0x00, dasb: 0 };
/// let excerpts = hdma(&rom, &header, &registers)?;
/// assert_eq!((excerpts[0].offset, excerpts[0].address), (0x1000, Some(0x00_9000)));
/// assert_eq!(excerpts[0].bytes, [32, 0x0F, 32, 0x08, 0]);
/// # Ok::<(), rom_id::excerpt::Error>(())
/// ```
pub fn hdma(file: &[u8], header: &SnesHeader, registers: &HdmaRegisters) -> Result<Vec<Excerpt>, Error> {
    let mapping = header.mapping().ok_or(Error::Unmapped)?;
    let start = usize::try_from(header.rom_start()).unwrap_or(usize::MAX).min(file.len());
    let rom = &file[start..];
    let mut reads = Vec::new();
    // A byte at a bank and an address within it: what it is, where it is ROM the file holds, and
    // whether it is ROM at all, which is noted as read either way.
    let mut read = |bank: u8, within: u16| -> Option<Option<u8>> {
        let address = u32::from(bank) << 16 | u32::from(within);
        let offset = mapping.offset(address)?;
        reads.push(Read { offset, address: Some(u64::from(address)) });
        Some(usize::try_from(offset).ok().and_then(|offset| rom.get(offset)).copied())
    };
    for (n, channel) in registers.channels.iter().enumerate() {
        if registers.hdmaen & 1 << n == 0 {
            continue;
        }
        let unit = UNIT[usize::from(channel.dmap & 0x07)];
        let indirect = channel.dmap & 0x40 != 0;
        // A channel set to write to the A bus reads only its table's counts and pointers.
        let reads_data = channel.dmap & 0x80 == 0;
        let mut table = channel.a1t;
        let mut line = 0;
        while line < LINES {
            let Some(Some(count)) = read(channel.a1b, table) else { break };
            table = table.wrapping_add(1);
            if count == 0 {
                break;
            }
            let lines = match u32::from(count & 0x7F) {
                0 => 128,
                lines => lines,
            };
            let repeat = count & 0x80 != 0;
            let transfers = if repeat { lines.min(LINES - line) } else { 1 };
            let bytes = u16::try_from(transfers).expect("a frame's lines") * unit;
            if indirect {
                let (Some(Some(low)), Some(Some(high))) =
                    (read(channel.a1b, table), read(channel.a1b, table.wrapping_add(1)))
                else {
                    break;
                };
                table = table.wrapping_add(2);
                let pointer = u16::from_le_bytes([low, high]);
                if reads_data {
                    for i in 0..bytes {
                        read(channel.dasb, pointer.wrapping_add(i));
                    }
                }
            } else {
                if reads_data {
                    for i in 0..bytes {
                        read(channel.a1b, table.wrapping_add(i));
                    }
                }
                table = table.wrapping_add(bytes);
            }
            line += lines;
        }
    }
    excerpts(rom, reads)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::HeaderReader;
    use crate::headers::snes::SnesLocation;

    /// A ROM of `len` bytes with a header at `location` in the map mode `map_mode`, holding
    /// `tables`, each some bytes at an offset.
    fn rom(len: usize, location: SnesLocation, map_mode: u8, tables: &[(usize, &[u8])]) -> Vec<u8> {
        let mut rom = vec![0u8; len];
        let base = usize::try_from(location.base()).unwrap();
        rom[base..base + 21].copy_from_slice(b"HDMA TEST            ");
        rom[base + 0x15] = map_mode;
        rom[base + 0x1C..base + 0x20].copy_from_slice(&[0xFF, 0xFF, 0x00, 0x00]);
        rom[base + 0x3C..base + 0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
        rom[base & !0x7FFF] = 0x78;
        for (at, bytes) in tables {
            rom[*at..*at + bytes.len()].copy_from_slice(bytes);
        }
        rom
    }

    fn lorom(tables: &[(usize, &[u8])]) -> Vec<u8> {
        rom(0x10_0000, SnesLocation::LoRom, 0x20, tables)
    }

    /// Registers running these channels, by number.
    fn run(channels: &[(usize, HdmaChannel)]) -> HdmaRegisters {
        let mut registers = HdmaRegisters::default();
        for &(n, channel) in channels {
            registers.hdmaen |= 1 << n;
            registers.channels[n] = channel;
        }
        registers
    }

    /// An excerpt as a tuple, to compare whole: offset, address, bytes, requested.
    type Run = (u64, Option<u64>, Vec<u8>, Option<u64>);

    fn walk(rom: &[u8], registers: &HdmaRegisters) -> Vec<Run> {
        let header = SnesHeader::read(rom).expect("a SNES header");
        let excerpts = hdma(rom, &header, registers).expect("excerpts");
        excerpts.into_iter().map(|e| (e.offset, e.address, e.bytes, e.requested)).collect()
    }

    fn direct(a1b: u8, a1t: u16, mode: u8) -> HdmaChannel {
        HdmaChannel { dmap: mode, a1t, a1b, dasb: 0 }
    }

    #[test]
    fn a_direct_table_is_its_counts_and_values() {
        // Non-repeat: one value for 100 lines, one for 100 more, then the end.
        let table: &[u8] = &[100, 0x11, 100, 0x22, 0];
        let rom = lorom(&[(0x1000, table)]);
        assert_eq!(
            walk(&rom, &run(&[(0, direct(0x00, 0x9000, 0))])),
            [(0x1000, Some(0x00_9000), table.to_vec(), None)]
        );

        // Repeat: a value on each of three lines, two bytes each in mode 1, then the end.
        let table: &[u8] = &[0x83, 1, 2, 3, 4, 5, 6, 0];
        let rom = lorom(&[(0x2000, table)]);
        assert_eq!(
            walk(&rom, &run(&[(3, direct(0x80, 0xA000, 1))])),
            [(0x2000, Some(0x80_A000), table.to_vec(), None)]
        );
    }

    #[test]
    fn an_indirect_table_points_at_its_data() {
        // Two entries: 16 lines of the 4 bytes at $01:8100, then a repeat of 2 lines from $01:8200.
        let table: &[u8] = &[16, 0x00, 0x81, 0x82, 0x00, 0x82, 0];
        let first: &[u8] = &[1, 2, 3, 4];
        let second: &[u8] = &[5, 6, 7, 8, 9, 10, 11, 12];
        let rom = lorom(&[(0x1000, table), (0x8100, first), (0x8200, second)]);
        let channel = HdmaChannel { dmap: 0x40 | 4, a1t: 0x9000, a1b: 0x00, dasb: 0x01 };
        assert_eq!(
            walk(&rom, &run(&[(1, channel)])),
            [
                (0x1000, Some(0x00_9000), table.to_vec(), None),
                (0x8100, Some(0x01_8100), first.to_vec(), None),
                (0x8200, Some(0x01_8200), second.to_vec(), None),
            ]
        );
    }

    #[test]
    fn a_table_at_the_end_of_a_lorom_bank_splits_from_the_next() {
        // Two one-line entries end at $01:FFFF, whose next count would be at $01:0000, which is not
        // ROM. A second table at $02:8000 is the next byte of the ROM, and not of the bus.
        let rom = lorom(&[(0xFFFB, &[1, 0xAA, 1, 0xBB, 1]), (0x1_0000, &[0])]);
        let registers = run(&[(0, direct(0x01, 0xFFFB, 0)), (1, direct(0x02, 0x8000, 0))]);
        assert_eq!(
            walk(&rom, &registers),
            [
                (0xFFFB, Some(0x01_FFFB), vec![1, 0xAA, 1, 0xBB, 1], None),
                (0x1_0000, Some(0x02_8000), vec![0], None)
            ]
        );
    }

    #[test]
    fn a_hirom_table_wraps_within_its_bank() {
        let mut rom = rom(0x40_0000, SnesLocation::HiRom, 0x21, &[(0x3_FFFE, &[1, 0xAA])]);
        rom[0x3_0000..0x3_0002].copy_from_slice(&[1, 0xBB]);
        let registers = run(&[(0, direct(0xC3, 0xFFFE, 0))]);
        assert_eq!(
            walk(&rom, &registers),
            [
                (0x3_0000, Some(0xC3_0000), vec![1, 0xBB, 0], None),
                (0x3_FFFE, Some(0xC3_FFFE), vec![1, 0xAA], None)
            ]
        );
    }

    #[test]
    fn what_is_not_rom_gives_no_excerpt() {
        let rom = lorom(&[(0x1000, &[16, 0x00, 0x81, 0])]);
        // A table in work RAM, whose counts the state holds: nothing to walk.
        assert_eq!(walk(&rom, &run(&[(0, direct(0x7E, 0x2000, 0))])), []);
        // An indirect table in the ROM pointing into work RAM: the table alone.
        let channel = HdmaChannel { dmap: 0x40, a1t: 0x9000, a1b: 0x00, dasb: 0x7E };
        assert_eq!(
            walk(&rom, &run(&[(0, channel)])),
            [(0x1000, Some(0x00_9000), vec![16, 0x00, 0x81, 0], None)]
        );
    }

    #[test]
    fn a_channel_hdmaen_leaves_off_is_not_walked() {
        let rom = lorom(&[(0x1000, &[16, 0x11, 0])]);
        let mut registers = run(&[(2, direct(0x00, 0x9000, 0))]);
        registers.hdmaen = 0b1111_1011;
        assert_eq!(walk(&rom, &registers), []);
    }

    #[test]
    fn a_frame_ends_the_walk() {
        // A repeat of 128 lines, then another: the second runs only 112 more lines, and the table
        // goes on past what a frame reads.
        let mut table = vec![0x80];
        table.extend(std::iter::repeat_n(1, 128));
        table.push(0x80);
        table.extend(std::iter::repeat_n(2, 128));
        let rom = lorom(&[(0x1000, &table)]);
        let runs = walk(&rom, &run(&[(0, direct(0x00, 0x9000, 0))]));
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].2.len(), 1 + 128 + 1 + 112);
    }

    #[test]
    fn a_channel_writing_to_the_table_reads_only_its_counts() {
        let rom = lorom(&[(0x1000, &[2, 0x11, 0x22, 2, 0x33, 0x44, 0])]);
        let runs = walk(&rom, &run(&[(0, direct(0x00, 0x9000, 0x80 | 1))]));
        let places: Vec<_> = runs.iter().map(|(offset, _, bytes, _)| (*offset, bytes.clone())).collect();
        assert_eq!(places, [(0x1000, vec![2]), (0x1003, vec![2]), (0x1006, vec![0])]);
    }

    #[test]
    fn a_table_past_the_end_of_the_rom_is_requested() {
        // A 512 KiB LoROM, a table in its last bank whose data runs past the end, and a table in a
        // bank past it.
        let mut small = rom(0x8_0000, SnesLocation::LoRom, 0x20, &[]);
        small[0x7_FFFC..].copy_from_slice(&[0x84, 1, 2, 3]);
        let registers = run(&[(0, direct(0x0F, 0xFFFC, 0)), (1, direct(0x20, 0x8000, 0))]);
        assert_eq!(
            walk(&small, &registers),
            [
                (0x7_FFFC, Some(0x0F_FFFC), vec![0x84, 1, 2, 3], None),
                (0x10_0000, Some(0x20_8000), vec![], Some(1)),
            ]
        );
        // A run that starts inside and ends outside: a 96 KiB HiROM ends halfway through bank $C1,
        // and an indirect entry reads eight bytes from four before that.
        let hirom = rom(
            0x1_8000,
            SnesLocation::HiRom,
            0x21,
            &[(0x1000, &[0x88, 0xFC, 0x7F, 0]), (0x1_7FFC, &[9, 8, 7, 6])],
        );
        let channel = HdmaChannel { dmap: 0x40, a1t: 0x1000, a1b: 0xC0, dasb: 0xC1 };
        let runs = walk(&hirom, &run(&[(0, channel)]));
        assert_eq!(runs[1], (0x1_7FFC, Some(0xC1_7FFC), vec![9, 8, 7, 6], Some(8)));
    }

    #[test]
    fn mirrors_of_one_table_stay_apart() {
        let rom = lorom(&[(0x1000, &[16, 0x11, 0])]);
        let registers = run(&[(0, direct(0x00, 0x9000, 0)), (1, direct(0x80, 0x9000, 0))]);
        let addresses: Vec<_> = walk(&rom, &registers).into_iter().map(|run| (run.0, run.1)).collect();
        assert_eq!(addresses, [(0x1000, Some(0x00_9000)), (0x1000, Some(0x80_9000))]);
    }

    #[test]
    fn a_chip_that_switches_banks_is_refused() {
        let rom = rom(0x40_0000, SnesLocation::LoRom, 0x23, &[]);
        let header = SnesHeader::read(&rom).unwrap();
        assert_eq!(hdma(&rom, &header, &run(&[(0, direct(0, 0x9000, 0))])), Err(Error::Unmapped));
    }

    #[test]
    fn a_copiers_header_does_not_move_the_offsets() {
        let mut file = vec![0u8; 0x200];
        file.extend(lorom(&[(0x1000, &[16, 0x11, 0])]));
        let runs = walk(&file, &run(&[(0, direct(0x00, 0x9000, 0))]));
        assert_eq!(runs, [(0x1000, Some(0x00_9000), vec![16, 0x11, 0], None)]);
    }

    #[cfg(feature = "medium")]
    #[test]
    fn the_excerpts_are_parts_a_state_takes() {
        use one_saves::{
            Bundle, Game, HashAlgorithm, HashValue, Header, Name, Part, PartKind, Shape, Source,
        };

        let table: &[u8] = &[16, 0x00, 0x81, 0x82, 0x00, 0x82, 0];
        let rom = lorom(&[(0x1000, table), (0xFFFB, &[1, 0xAA, 1, 0xBB, 1]), (0x8100, &[1, 2])]);
        let registers = run(&[
            (0, HdmaChannel { dmap: 0x40 | 1, a1t: 0x9000, a1b: 0x00, dasb: 0x01 }),
            (1, direct(0x01, 0xFFFB, 0)),
            (2, direct(0x81, 0xFFFB, 0)),
        ]);
        let header = SnesHeader::read(&rom).unwrap();
        let excerpts = hdma(&rom, &header, &registers).unwrap();
        let mut parts = vec![Part::new(0, *b"the core's data").kind(PartKind::State)];
        parts.extend(super::super::parts(&excerpts, 1));
        assert_eq!(parts.len(), 1 + excerpts.len());
        let game = Game::default().rom_hash(HashValue::new(HashAlgorithm::Sha256, vec![0; 32]).unwrap());
        let source = Source::default().core(Name::parse("snes9x").unwrap());
        let state = Bundle::new(Header::new(Shape::State).source(source).game(game), parts);
        state.validate().expect("a state the format takes");
        let encoded = state.to_vec().unwrap();
        assert_eq!(Bundle::from_slice(&encoded).unwrap().excerpts().count(), excerpts.len());
    }
}
