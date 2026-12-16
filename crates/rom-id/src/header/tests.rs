use std::cell::Cell;
use std::io;

use super::*;
use crate::headers::HeaderReader;
use crate::headers::nds::crc16;
use crate::{Clock, Evidence, Lane, Probe, RomFile, SaveKind, catalogued, identify_bytes, identify_file};

/// Reads `rom` through a probe, round after round until it asks for nothing more: the answer, the
/// bytes it asked for, and how many rounds it took.
fn probe(name: Option<&str>, rom: &[u8]) -> (Option<RomId>, u64, u32) {
    let mut probe = Probe::new(rom.len() as u64);
    let (mut read, mut rounds) = (0, 0);
    loop {
        let windows = probe.windows();
        if windows.is_empty() {
            break;
        }
        rounds += 1;
        for window in windows {
            read += window.end - window.start;
            let range = usize::try_from(window.start).unwrap()..usize::try_from(window.end).unwrap();
            probe.supply(window.start, rom[range].to_vec());
        }
    }
    (probe.identify(name), read, rounds)
}

/// Identifies `rom` both ways, whole and through a probe, and checks they agree, so no parser can
/// read a byte a probe does not ask for. A probe reads a few kilobytes, and a 64DD image its first
/// system block as well.
fn identify(name: Option<&str>, rom: &[u8]) -> Option<RomId> {
    let whole = identify_bytes(name, rom);
    let (probed, read, _) = probe(name, rom);
    assert_eq!(probed, whole, "a probe reads what the parsers read");
    assert!(read <= 32 * 1024, "a probe read {read} bytes");
    whole
}

fn sram(size: u32) -> Save {
    Save::new(SaveKind::Sram, size)
}

fn gb_rom(kind: u8, ram: u8, cgb: u8) -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    rom[0x104..0x134].copy_from_slice(&GbHeader::LOGO);
    rom[0x134..0x13F].copy_from_slice(b"POKEMON SLV");
    rom[0x143] = cgb;
    rom[0x147] = kind;
    rom[0x149] = ram;
    rom
}

/// A GBA ROM's header: the logo's opening bytes and the fixed $96 the BIOS checks.
fn gba_rom(len: usize, title: &[u8], game_code: &[u8]) -> Vec<u8> {
    let mut rom = vec![0u8; len];
    rom[0x04..0x0C].copy_from_slice(&GbaHeader::LOGO_START);
    rom[0xA0..0xA0 + title.len()].copy_from_slice(title);
    rom[0xAC..0xB0].copy_from_slice(game_code);
    rom[0xB2] = 0x96;
    rom
}

/// A SNES header at `at`: this title and map mode, a checksum pair that adds up, and a reset
/// vector to `reset`, whose first instruction is `opcode`.
fn snes_header(rom: &mut [u8], at: usize, title: &[u8], map_mode: u8, reset: u16, opcode: u8) {
    rom[at..at + title.len()].copy_from_slice(title);
    rom[at + 0x15] = map_mode;
    rom[at + 0x1C..at + 0x1E].copy_from_slice(&0x1234u16.to_le_bytes());
    rom[at + 0x1E..at + 0x20].copy_from_slice(&(!0x1234u16).to_le_bytes());
    rom[at + 0x3C..at + 0x3E].copy_from_slice(&reset.to_le_bytes());
    rom[at & !0x7FFF | usize::from(reset & 0x7FFF)] = opcode;
}

/// A ColecoVision cartridge as its BIOS starts it: `AA 55`, a start address in the cartridge, and
/// the string it shows.
fn coleco_rom(string: &[u8]) -> Vec<u8> {
    let mut rom = vec![0u8; 0x2000];
    rom[..2].copy_from_slice(&[0xAA, 0x55]);
    rom[0x0A..0x0C].copy_from_slice(&0x8040u16.to_le_bytes());
    rom[0x24..0x24 + string.len()].copy_from_slice(string);
    rom
}

/// A retail dump with a Japanese disk's system record over block 0's 85 sectors and Mario
/// Artist: Paint Studio's code in its disk ID, and nothing else.
fn paint_studio() -> Vec<u8> {
    let mut image = vec![0u8; n64dd_disk::RETAIL_LEN];
    let mut record = [0u8; 0xE8];
    record[..4].copy_from_slice(&0xE848_D316u32.to_be_bytes());
    record[4] = 0x10;
    record[5] = 0x10;
    record[6..8].copy_from_slice(&0x0018u16.to_be_bytes());
    record[0x1C..0x20].copy_from_slice(&0x8000_0400u32.to_be_bytes());
    for sector in 0..n64dd_disk::SECTORS_PER_BLOCK {
        image[sector * 0xE8..(sector + 1) * 0xE8].copy_from_slice(&record);
    }
    let at = n64dd_disk::disk_id_offset(n64dd_disk::Layout::Retail);
    image[at..at + 5].copy_from_slice(b"DMPJ\x00");
    image
}

#[test]
fn the_first_windows_are_a_few_kilobytes_whatever_the_rom() {
    for len in [0, 15, 0x200, 0x8000, 0x10_0000, 0x80_0000, 64 << 20, 4 << 30] {
        let windows = windows(len);
        let total: u64 = windows.iter().map(|w| w.end - w.start).sum();
        assert!(total <= 6 * 1024, "{len}: {total} bytes");
        assert!(windows.iter().all(|w| w.end <= len), "{len}: nothing past the end");
        assert!(windows.windows(2).all(|pair| pair[0].end < pair[1].start), "{len}: merged and sorted");
    }
    // An image as long as a 64DD disk has its first system block and its disk ID read as well.
    let disk = windows(n64dd_disk::RETAIL_LEN as u64);
    let total: u64 = disk.iter().map(|w| w.end - w.start).sum();
    assert!(total <= 26 * 1024, "{total} bytes");
}

#[test]
fn a_game_boy_cartridge_says_which_clock_it_has() {
    let crystal = identify(None, &gb_rom(0x10, 3, 0x80)).expect("a Game Boy Color ROM");
    assert_eq!(crystal.system, systems::GBC);
    assert_eq!(crystal.title.as_deref(), Some("POKEMON SLV"));
    assert_eq!(crystal.cartridge, Cartridge { save: Some(vec![sram(32 * 1024)]), clock: Some(Clock::Mbc3) });

    // A cartridge for both is a Game Boy game only where its name says so.
    assert_eq!(
        identify(Some("Pokemon - Yellow Version.gb"), &gb_rom(0x1B, 3, 0x80)).unwrap().system,
        systems::GB
    );
    assert_eq!(
        identify(Some("Pokemon - Silver Version.gbc"), &gb_rom(0x10, 3, 0x80)).unwrap().system,
        systems::GBC
    );
    assert_eq!(
        identify(Some("Shantae.gb"), &gb_rom(0x1B, 3, 0xC0)).unwrap().system,
        systems::GBC,
        "Color only"
    );

    let robopon = identify(None, &gb_rom(0xFE, 3, 0x00)).unwrap();
    assert_eq!(robopon.system, systems::GB);
    assert_eq!(robopon.cartridge.clock, Some(Clock::Huc3));
    assert_eq!(identify(None, &gb_rom(0xFD, 0, 0)).unwrap().cartridge.clock, Some(Clock::Tc8521));
    // An MBC3 without its timer is no clock, and a cartridge with no battery keeps no save.
    assert_eq!(identify(None, &gb_rom(0x13, 2, 0)).unwrap().cartridge.clock, None);
    assert_eq!(identify(None, &gb_rom(0x12, 2, 0)).unwrap().cartridge.save, Some(vec![]));
    // An MBC2's RAM is 512 cells of four bits.
    assert_eq!(identify(None, &gb_rom(0x06, 0, 0)).unwrap().cartridge.save, Some(vec![sram(512).width(4)]));
    // An MBC6 keeps its saves in RAM and in flash.
    let flash = Save::new(SaveKind::Flash, 1 << 20).part("MX29F008");
    assert_eq!(
        identify(None, &gb_rom(0x20, 3, 0)).unwrap().cartridge.save,
        Some(vec![sram(32 * 1024), flash])
    );
}

#[test]
fn a_game_boy_header_needs_the_logo_every_boot_rom_checks() {
    // The top half of the logo, which a Game Boy Color and an Advance check, and no less.
    let mut rom = gb_rom(0x00, 0, 0);
    rom[0x104 + 24..0x134].fill(0);
    assert_eq!(identify(None, &rom).map(|id| id.system), Some(systems::GB));
    rom[0x104 + 23] ^= 0xFF;
    assert_eq!(identify(None, &rom), None);
}

#[test]
fn an_mbc7_keeps_its_saves_in_a_93lc56() {
    let eeprom = Cartridge {
        save: Some(vec![Save::new(SaveKind::Eeprom, 256).part("93LC56").width(16)]),
        clock: None,
    };
    // Kirby Tilt 'n' Tumble's, whatever its RAM byte says, which is nothing.
    assert_eq!(identify(None, &gb_rom(0x22, 0, 0xC0)).unwrap().cartridge, eeprom);
    // Command Master's board carries the same chip, as Gekkio's hardware database lists it.
    let mut command_master = gb_rom(0x22, 0, 0xC0);
    command_master[0x13F..0x143].copy_from_slice(b"KCEJ");
    assert_eq!(identify(None, &command_master).unwrap().cartridge, eeprom);
}

#[test]
fn tpp1_states_its_clock_past_the_usual_header() {
    let mut rom = gb_rom(0xBC, 0xC1, 0);
    rom[0x14A] = 0x65;
    rom[0x152] = 2;
    rom[0x153] = 0x0C;
    let cartridge = identify(None, &rom).unwrap().cartridge;
    assert_eq!(cartridge, Cartridge { save: Some(vec![sram(16 * 1024)]), clock: Some(Clock::Tpp1) });
    rom[0x153] = 0x08;
    assert_eq!(identify(None, &rom).unwrap().cartridge.clock, None, "the header did not ask for one");
}

#[test]
fn a_gba_clock_comes_from_the_library_that_drives_it() {
    let mut rom = gba_rom(0x400, b"POKEMON EMER", b"BPEE");
    let emerald = identify(None, &rom).expect("a GBA ROM");
    assert_eq!((emerald.system, emerald.serial.as_deref()), (systems::GBA, Some("BPEE")));
    // Its game code is no evidence of a clock, and identifying it reads no library string.
    assert_eq!(emerald.cartridge, Cartridge::default());
    rom[0x300..0x30B].copy_from_slice(b"SIIRTC_V001");
    assert_eq!(identify(None, &rom).unwrap().cartridge.clock, None);
    assert_eq!(GbaHeader::read(&rom).unwrap().clock(), Some(Clock::S3511a), "a caller holding the ROM");
    // Without the logo the fixed byte proves nothing.
    rom[0x04] = 0;
    assert_eq!(identify(None, &rom), None);
}

#[test]
fn an_n64_header_reads_the_same_in_all_three_byte_orders() {
    let mut native = vec![0u8; 0x1000];
    native[..4].copy_from_slice(&0x8037_1240u32.to_be_bytes());
    native[0x20..0x2E].copy_from_slice(b"DOUBUTSUNOMORI");
    native[0x3B..0x3F].copy_from_slice(b"NAFJ");
    let swapped16: Vec<u8> = native.chunks(2).flat_map(|w| [w[1], w[0]]).collect();
    let swapped32: Vec<u8> = native.chunks(4).flat_map(|w| [w[3], w[2], w[1], w[0]]).collect();
    for (rom, order) in
        [(&native, ByteOrder::Native), (&swapped16, ByteOrder::Swapped16), (&swapped32, ByteOrder::Swapped32)]
    {
        let id = identify(None, rom).expect("an N64 ROM");
        assert_eq!((id.title.as_deref(), id.serial.as_deref()), (Some("DOUBUTSUNOMORI"), Some("NAFJ")));
        assert_eq!((id.byte_order, id.cartridge.clock), (order, Some(Clock::Joybus)));
        let flash = Save::new(SaveKind::Flash, 128 * 1024);
        assert_eq!(id.cartridge.save, Some(vec![flash]), "the table's chip for the game");
    }
}

#[test]
fn a_homebrew_n64_header_says_its_save_and_clock() {
    let mut rom = vec![0u8; 0x1000];
    rom[..4].copy_from_slice(&0x8037_1240u32.to_be_bytes());
    rom[0x3B..0x3E].copy_from_slice(b"NED");
    rom[0x3F] = 0x31;
    let id = identify(None, &rom).unwrap();
    assert_eq!(id.cartridge, Cartridge { save: Some(vec![sram(32 * 1024)]), clock: Some(Clock::Joybus) });
    assert_eq!(id.revision, None, "that byte is the flags on a homebrew ROM");
    // n64brew's 6 is 128 KiB of SRAM, and 0 no save at all.
    rom[0x3F] = 0x60;
    assert_eq!(identify(None, &rom).unwrap().cartridge.save, Some(vec![sram(128 * 1024)]));
    rom[0x3F] = 0x00;
    assert_eq!(identify(None, &rom).unwrap().cartridge, Cartridge { save: Some(vec![]), clock: None });
}

#[test]
fn an_ines_dump_hashes_without_its_header() {
    let mut rom = vec![0u8; 16 + 0x8000];
    rom[..4].copy_from_slice(b"NES\x1A");
    rom[6] = 0x02;
    let id = identify(Some("Zelda.nes"), &rom).unwrap();
    assert_eq!((id.system, id.payload.clone()), (systems::NES, 16..rom.len() as u64));
    // iNES 1.0 says there is a battery and not what it keeps, which mapper 0 does not fix either.
    assert_eq!(id.cartridge.save, None);
    // NES 2.0 says how much.
    rom[7] = 0x08;
    rom[10] = 0x70;
    assert_eq!(identify(None, &rom).unwrap().cartridge.save, Some(vec![sram(8 * 1024)]));
}

#[test]
fn a_snes_header_names_the_clock_chip() {
    let mut rom = vec![0u8; 0x40_0000];
    snes_header(&mut rom, 0xFFC0, b"DAIKAIJYUMONOGATARI2 ", 0x35, 0x8000, 0x78);
    rom[0xFFC0 + 0x16] = 0x55;
    rom[0xFFC0 + 0x18] = 3;
    let id = identify(None, &rom).expect("a SNES ROM");
    assert_eq!(id.cartridge, Cartridge { save: Some(vec![sram(8 * 1024)]), clock: Some(Clock::Srtc) });

    // A copier header in front moves the header and the payload by its length.
    let mut copied = vec![0u8; 0x200];
    copied.extend_from_slice(&rom);
    let id = identify(None, &copied).unwrap();
    assert_eq!((id.system, id.payload.start), (systems::SNES, 0x200));

    // The RTC-4513 is a chipset whose low nibble is 9, beside an SPC7110.
    rom[0xFFC0 + 0x16] = 0xF9;
    assert_eq!(identify(None, &rom).unwrap().cartridge.clock, Some(Clock::Rtc4513));
    // $35 is an SA-1 with a battery: no clock.
    rom[0xFFC0 + 0x16] = 0x35;
    let sa1 = identify(None, &rom).unwrap().cartridge;
    assert_eq!(sa1, Cartridge { save: Some(vec![sram(8 * 1024)]), clock: None });
    // A board with RAM and no battery keeps no save.
    rom[0xFFC0 + 0x16] = 0x01;
    assert_eq!(identify(None, &rom).unwrap().cartridge.save, Some(vec![]));
}

#[test]
fn a_snes_header_is_believed_only_with_a_reset_vector_into_rom() {
    let mut rom = vec![0u8; 0x8_0000];
    snes_header(&mut rom, 0x7FC0, b"SUPER MARIOWORLD     ", 0x20, 0x8000, 0x78);
    assert_eq!(identify(None, &rom).map(|id| id.system), Some(systems::SNES));
    rom[0x7FC0 + 0x3D] = 0x00;
    assert_eq!(identify(None, &rom), None, "a reset vector below $8000 points at no ROM");
}

#[test]
fn a_weak_header_does_not_overrule_the_name() {
    // ColecoVision's magic is two bytes, which a 2600 dump can open with by chance.
    let rom = coleco_rom(b"DONKEY KONG/NINTENDO/1982");
    let id = identify(None, &rom).unwrap();
    assert_eq!((id.system, id.title.as_deref()), (systems::COLECOVISION, Some("DONKEY KONG")));
    assert_eq!(
        identify(Some("Pitfall.a26"), &rom).map(|id| (id.system, id.evidence)),
        Some((systems::ATARI_2600, Evidence::Name))
    );
}

#[test]
fn a_colecovision_header_starts_its_game_in_the_cartridge_and_names_it() {
    // `AA 55` and nothing else proves nothing.
    let mut rom = vec![0u8; 0x2000];
    rom[..2].copy_from_slice(&[0xAA, 0x55]);
    assert_eq!(identify(None, &rom), None);
    // A start address below the cartridge is no game's.
    let mut rom = coleco_rom(b"DONKEY KONG/NINTENDO/1982");
    rom[0x0A..0x0C].copy_from_slice(&0x7000u16.to_le_bytes());
    assert_eq!(identify(None, &rom), None);
}

#[test]
fn a_sega_8bit_header_tells_the_game_gear_by_its_region() {
    let mut rom = vec![0u8; 0x8000];
    rom[0x7FF0..0x7FF8].copy_from_slice(b"TMR SEGA");
    rom[0x7FFC..0x7FFF].copy_from_slice(&[0x26, 0x70, 0x02]);
    rom[0x7FFF] = 0x4C;
    let id = identify(None, &rom).unwrap();
    assert_eq!(
        (id.system, id.serial.as_deref(), id.revision),
        (systems::MASTERSYSTEM, Some("7026"), Some(2))
    );
    rom[0x7FFF] = 0x6C;
    assert_eq!(identify(None, &rom).unwrap().system, systems::SEGA_GG);
    // A Game Gear game in Master System mode says so, and its name says otherwise.
    rom[0x7FFF] = 0x4C;
    assert_eq!(identify(Some("Castle of Illusion.gg"), &rom).unwrap().system, systems::SEGA_GG);
}

#[test]
fn a_gba_rom_names_its_save_chip_by_the_one_library_it_links() {
    let mut rom = gba_rom(0x400, b"KLONOA      ", b"AKLE");
    assert_eq!(gba_save(&rom), None, "no library, no chip");
    rom[0x200..0x20B].copy_from_slice(b"EEPROM_V124");
    let eeprom = Save::of_unknown_size(SaveKind::Eeprom);
    assert_eq!(gba_save(&rom), Some(eeprom));
    // Identifying the ROM reads windows of it, and says nothing of the chip.
    assert_eq!(identify(None, &rom).unwrap().cartridge.save, None);
    // Two save libraries leave the chip uncertain.
    rom[0x300..0x30C].copy_from_slice(b"FLASH1M_V103");
    assert_eq!(gba_save(&rom), None);
    // A name with no version after it is text, not the library.
    rom[0x300..0x30C].copy_from_slice(b"FLASH1M_Vxyz");
    assert_eq!(gba_save(&rom), Some(eeprom));
    // So is one that is not word-aligned, and SRAM_F_V is no library's.
    rom[0x200..0x20B].fill(0);
    rom[0x301..0x30D].copy_from_slice(b"FLASH1M_V103");
    assert_eq!(gba_save(&rom), None);
    rom[0x380..0x38B].copy_from_slice(b"SRAM_F_V102");
    assert_eq!(gba_save(&rom), None);
    rom[0x380..0x389].copy_from_slice(b"SRAM_V113");
    assert_eq!(gba_save(&rom), Some(sram(32 * 1024)));
}

#[test]
fn a_mega_drive_header_declares_its_backup_ram_and_leaves_it_to_the_board() {
    let mut rom = vec![0x20u8; 0x200];
    rom[0x100..0x110].copy_from_slice(b"SEGA GENESIS    ");
    rom[0x150..0x160].copy_from_slice(b"PHANTASY STAR IV");
    rom[0x180..0x18E].copy_from_slice(b"GM MK-1116 -00");
    rom[0x1B0..0x1BC].copy_from_slice(b"RA\xF8\x20\x00\x20\x00\x01\x00\x20\x3F\xFF");
    let id = identify(None, &rom).unwrap();
    assert_eq!((id.system, id.title.as_deref()), (systems::GENESIS, Some("PHANTASY STAR IV")));
    assert_eq!((id.serial.as_deref(), id.revision), (Some("MK-1116"), Some(0)));
    // The genesis page leaves the block's save to the board, so identification does too.
    assert_eq!(id.cartridge.save, None);
    let declared = |rom: &[u8]| GenesisHeader::read(rom).unwrap().backup_ram().unwrap().save();
    let odd = Save { lane: Some(Lane::Odd), ..sram(8 * 1024) };
    assert_eq!(declared(&rom), Some(odd), "odd bytes only, so half the span");
    // Evander Holyfield's: an EEPROM's two lines, declared as the one word they sit in.
    rom[0x1B0..0x1BC].copy_from_slice(b"RA\xE8\x40\x00\x20\x00\x01\x00\x20\x00\x01");
    assert_eq!(declared(&rom), Some(Save::of_unknown_size(SaveKind::Eeprom)));
    rom[0x1B0..0x1BC].copy_from_slice(b"RA\xF8\x20\x00\x20\x00\x01\x00\x20\x3F\xFF");
    rom[0x100..0x110].copy_from_slice(b"SEGA 32X        ");
    assert_eq!(identify(None, &rom).unwrap().system, systems::SEGA_32X);
    rom[0x100..0x110].copy_from_slice(b"SEGA PICO       ");
    assert_eq!(identify(None, &rom).unwrap().system, systems::SEGA_PICO);
    // FIFA Soccer '96 calls itself a Mega Drive, and only the 32X header past it says otherwise.
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    rom.resize(0x400, 0);
    rom[0x3C0..0x3D0].copy_from_slice(b"MARS CHECK MODE ");
    assert_eq!(identify(Some("FIFA Soccer '96.32x"), &rom).unwrap().system, systems::SEGA_32X);
}

#[test]
fn a_mega_drive_header_can_start_late_or_read_swapped() {
    let mut rom = vec![0x20u8; 0x200];
    // Phelios: `SEGA` one byte in, which TMSS allows.
    rom[0x100..0x110].copy_from_slice(b" SEGA MEGA DRIVE");
    rom[0x150..0x156].copy_from_slice(b"PHELIO");
    let id = identify(Some("Phelios (USA).md"), &rom).unwrap();
    assert_eq!((id.system, id.evidence), (systems::GENESIS, Evidence::Header));

    // Triple Play 96, as its dump has it: the header in swapped pairs.
    rom[0x100..0x110].copy_from_slice(b"ESAGG NESESI    ");
    rom[0x150..0x168].copy_from_slice(b"rTpielP al yaBesabll    ");
    let id = identify(Some("Triple Play 96 (USA).md"), &rom).unwrap();
    assert_eq!((id.system, id.title.as_deref()), (systems::GENESIS, Some("Triple Play Baseball")));
    assert_eq!(id.byte_order, ByteOrder::Native, "the dump is hashed as it is");
}

#[test]
fn a_unif_is_a_nes_dump() {
    let mut rom = vec![0u8; 0x400];
    rom[..4].copy_from_slice(b"UNIF");
    let id = identify(Some("200-in-1 - Elfland (Unl) [U][!].unif"), &rom).unwrap();
    assert_eq!((id.system, id.evidence), (systems::NES, Evidence::Header));
}

#[test]
fn a_wonderswan_footer_says_its_save_and_no_clock() {
    let mut rom = vec![0u8; 0x10_0000];
    let end = rom.len();
    rom[end - 16] = 0xEA;
    rom[end - 9] = 1;
    rom[end - 7] = 0x83;
    rom[end - 5] = 0x02;
    rom[end - 3] = 1;
    let id = identify(Some("Dokodemo Hamster 3.wsc"), &rom).expect("a WonderSwan ROM");
    assert_eq!((id.system, id.revision), (systems::WONDERSWAN_COLOR, Some(3)));
    // A Bandai 2003 is the S-3511A's interface, not proof of one.
    assert_eq!(id.cartridge, Cartridge { save: Some(vec![sram(32 * 1024)]), clock: None });
    // $01 is documented as 8 KiB, and every cartridge known with it has 32.
    rom[end - 5] = 0x01;
    assert_eq!(identify(None, &rom).unwrap().cartridge.save, Some(vec![sram(32 * 1024)]));
    rom[end - 5] = 0x00;
    assert_eq!(identify(None, &rom).unwrap().cartridge.save, Some(vec![]));
}

#[test]
fn containers_and_checked_headers_name_their_systems() {
    let mut lynx = vec![0u8; 0x1000];
    lynx[..4].copy_from_slice(b"LYNX");
    lynx[0x0A..0x13].copy_from_slice(b"CHIPSCHAL");
    lynx[60] = 0x81;
    let id = identify(None, &lynx).unwrap();
    assert_eq!(
        (id.system, id.payload.start, id.title.as_deref()),
        (systems::ATARI_LYNX, 64, Some("CHIPSCHAL"))
    );
    let eeprom = Save::new(SaveKind::Eeprom, 128).part("93C46").width(8);
    assert_eq!(id.cartridge.save, Some(vec![eeprom]));
    // Handy checks four bytes, not a fifth.
    lynx[4] = 0x01;
    assert_eq!(identify(None, &lynx).map(|id| id.system), Some(systems::ATARI_LYNX));

    let mut a78 = vec![0u8; 0x1000];
    a78[1..10].copy_from_slice(b"ATARI7800");
    a78[17..23].copy_from_slice(b"KARATE");
    let id = identify(None, &a78).unwrap();
    assert_eq!(
        (id.system, id.payload.start, id.title.as_deref()),
        (systems::ATARI_7800, 128, Some("KARATE"))
    );
    assert_eq!(id.cartridge.save, Some(vec![]));

    let mut ngp = vec![0u8; 0x1000];
    ngp[..28].copy_from_slice(b"COPYRIGHT BY SNK CORPORATION");
    ngp[0x23] = 0x10;
    assert_eq!(identify(None, &ngp).unwrap().system, systems::NGPC);

    let mut nds = vec![0u8; 0x1000];
    nds[..9].copy_from_slice(b"POKEMON D");
    nds[0x0C..0x10].copy_from_slice(b"ADAE");
    let sign = |nds: &mut Vec<u8>| {
        nds[0x15C..0x15E].copy_from_slice(&0xCF56u16.to_le_bytes());
        let crc = crc16(&nds[..0x15E]);
        nds[0x15E..0x160].copy_from_slice(&crc.to_le_bytes());
    };
    sign(&mut nds);
    assert_eq!(
        identify(None, &nds).map(|id| (id.system, id.serial)),
        Some((systems::NDS, Some("ADAE".into())))
    );
    // The header names no chip, and the game code does: Diamond's 4 Mbit flash.
    let flash = Save::new(SaveKind::Flash, 512 * 1024);
    assert_eq!(identify(None, &nds).unwrap().cartridge, Cartridge { save: Some(vec![flash]), clock: None });
    nds[0x15E] ^= 1;
    assert_eq!(identify(None, &nds), None, "a header whose own CRC fails is not one");
    // A title for the DSi alone is the DSi's.
    nds[0x12] = 0x03;
    sign(&mut nds);
    assert_eq!(identify(None, &nds).unwrap().system, systems::DSI);

    let mut vectrex = b"g GCE 1982\x80\xFD\x0D\xF8\x50\x20\xD0MINE STORM\x80\x00".to_vec();
    vectrex.resize(0x2000, 0x01);
    let id = identify(None, &vectrex).unwrap();
    assert_eq!((id.system, id.title.as_deref()), (systems::VECTREX, Some("MINE STORM")));
    assert_eq!(id.cartridge.save, Some(vec![]));
}

#[test]
fn a_commodore_cartridge_names_its_machine() {
    let crt = |signature: &[u8; 16], hardware: u16| {
        let mut file = signature.to_vec();
        file.extend_from_slice(&0x40u32.to_be_bytes());
        file.extend_from_slice(&0x0100u16.to_be_bytes());
        file.extend_from_slice(&hardware.to_be_bytes());
        file.resize(0x20, 0);
        file.extend_from_slice(b"EASYFLASH");
        file.resize(0x40, 0);
        file.extend_from_slice(b"CHIP\0\0\x20\x10\0\0\0\0\x80\x00\x20\x00");
        file.resize(0x40 + 0x2010, 0);
        file
    };
    let id = identify(None, &crt(b"C64 CARTRIDGE   ", 32)).unwrap();
    assert_eq!((id.system, id.title.as_deref()), (systems::C64, Some("EASYFLASH")));
    assert_eq!(id.cartridge.save, Some(vec![Save::new(SaveKind::Flash, 1 << 20)]));
    assert_eq!(identify(None, &crt(b"C128 CARTRIDGE  ", 0)).unwrap().system, systems::C128);
    assert_eq!(identify(None, &crt(b"VIC20 CARTRIDGE ", 0)).unwrap().system, systems::VIC_20);
    assert_eq!(identify(None, &crt(b"PLUS4 CARTRIDGE ", 0)).unwrap().system, systems::COMMODORE_PLUS_4);
    // A CBM-II cartridge is of no system the registry lists.
    assert_eq!(identify(None, &crt(b"CBM2 CARTRIDGE  ", 0)), None);
    // A GMod3's flash is what its CHIP packets add up to, which identification does not walk.
    assert_eq!(identify(None, &crt(b"C64 CARTRIDGE   ", 62)).unwrap().cartridge.save, None);
}

#[test]
fn a_famicom_disk_names_its_game_by_its_code() {
    let mut disk = b"FDS\x1A\x01".to_vec();
    disk.resize(16, 0);
    disk.extend_from_slice(b"\x01*NINTENDO-HVC*\x01ZEL\x20\x01");
    disk.resize(16 + 65_500, 0);
    let id = identify(None, &disk).unwrap();
    assert_eq!((id.system, id.serial.as_deref(), id.revision), (systems::FDS, Some("ZEL"), Some(1)));
    assert_eq!(id.payload.start, 16);
}

#[test]
fn a_disk_names_its_game_by_the_code_its_disk_id_carries() {
    let image = paint_studio();
    let id = identify(None, &image).expect("a 64DD disk");
    assert_eq!((id.system, id.evidence), (systems::N64DD, Evidence::Header));
    assert_eq!((id.serial.as_deref(), id.revision), (Some("DMPJ"), Some(0)));

    // A record that is not repeated over its block is not the drive's.
    let mut broken = image.clone();
    broken[0xE8 * 84] ^= 1;
    assert_eq!(identify(None, &broken), None);
}

#[test]
fn a_development_disk_is_found_where_its_record_sits() {
    let mut image = vec![0u8; n64dd_disk::RETAIL_LEN];
    let mut record = [0u8; 0xC0];
    record[5] = 0x01;
    record[6..8].copy_from_slice(&0x0018u16.to_be_bytes());
    record[0x1C..0x20].copy_from_slice(&0x8000_0400u32.to_be_bytes());
    let block = n64dd_disk::block_len(0, 0);
    for sector in 0..n64dd_disk::SECTORS_PER_BLOCK {
        let at = 2 * block + sector * 0xC0;
        image[at..at + 0xC0].copy_from_slice(&record);
    }
    let at = n64dd_disk::disk_id_offset(n64dd_disk::Layout::Retail);
    image[at..at + 5].copy_from_slice(b"DEVJ\x00");
    // Block 2 is past the first round's windows, and a probe asks for its first record, then for
    // the block once that reads.
    let (id, read, rounds) = probe(None, &image);
    assert_eq!(id.as_ref().and_then(|id| id.serial.as_deref()), Some("DEVJ"));
    assert_eq!(id, identify_bytes(None, &image));
    assert_eq!(rounds, 3);
    assert!(read < 48 * 1024, "{read} bytes");
}

#[test]
fn a_rom_is_hashed_as_its_catalog_holds_it() {
    // An N64 ROM in each of its byte orders comes back big-endian.
    let mut z64 = vec![0u8; 0x1000];
    z64[..4].copy_from_slice(&0x8037_1240u32.to_be_bytes());
    z64[0x3B..0x3F].copy_from_slice(b"NSME");
    let v64: Vec<u8> = z64.chunks(2).flat_map(|w| [w[1], w[0]]).collect();
    let n64: Vec<u8> = z64.chunks(4).flat_map(|w| [w[3], w[2], w[1], w[0]]).collect();
    for (file, order) in
        [(&z64, ByteOrder::Native), (&v64, ByteOrder::Swapped16), (&n64, ByteOrder::Swapped32)]
    {
        let id = identify_bytes(None, file).expect("an N64 ROM");
        assert_eq!(id.byte_order, order);
        assert_eq!(catalogued(&id, file), z64.as_slice(), "{order:?}");
    }

    // An iNES header is the file's, not the cartridge's.
    let mut nes = b"NES\x1A\x02\x01\0\0\0\0\0\0\0\0\0\0".to_vec();
    nes.extend(vec![0xEA; 0x8000 + 0x2000]);
    let id = identify_bytes(None, &nes).expect("an NES ROM");
    assert_eq!(catalogued(&id, &nes), &nes[16..]);

    // A retail dump is already the form a disk is hashed in.
    let image = paint_studio();
    let id = identify_bytes(None, &image).unwrap();
    assert!(
        matches!(catalogued(&id, &image), std::borrow::Cow::Borrowed(bytes) if bytes.len() == image.len())
    );
}

#[test]
fn a_reader_that_looks_past_the_windows_gets_its_bytes_in_a_later_round() {
    // Two SNES headers whose checksums add up, each with a reset vector. The LoROM one's first
    // instruction is in the first round's windows and is a `nop`; the HiROM one's is at $8123,
    // past them, and is the `sei` a game starts with, which is what places the header.
    let mut rom = vec![0u8; 0x10_0000];
    snes_header(&mut rom, 0x7FC0, b"LOROM COPY           ", 0x20, 0x8456, 0xEA);
    snes_header(&mut rom, 0xFFC0, b"HIROM GAME           ", 0x21, 0x8123, 0x78);
    let whole = identify_bytes(None, &rom).unwrap();
    assert_eq!(whole.title.as_deref(), Some("HIROM GAME"));

    let mut probe = Probe::new(rom.len() as u64);
    let supply = |probe: &mut Probe, windows: Vec<Range<u64>>| {
        for window in windows {
            let range = usize::try_from(window.start).unwrap()..usize::try_from(window.end).unwrap();
            probe.supply(window.start, rom[range].to_vec());
        }
    };
    let first = probe.windows();
    assert!(!first.iter().any(|w| w.contains(&0x8123)), "the first round holds the fixed places");
    supply(&mut probe, first);
    // A caller that stops after one round gets the answer the fixed places give: a tie, which
    // LoROM wins.
    assert_eq!(probe.identify(None).unwrap().title.as_deref(), Some("LOROM COPY"));

    let second = probe.windows();
    assert!(second.iter().any(|w| w.contains(&0x8123)), "{second:x?}");
    let asked: u64 = second.iter().map(|w| w.end - w.start).sum();
    assert!(asked <= 64, "only what the readers looked for: {asked} bytes");
    supply(&mut probe, second);
    assert_eq!(probe.windows(), Vec::<Range<u64>>::new(), "nothing more to read");
    assert_eq!(probe.identify(None), Some(whole));
}

#[test]
fn an_sdsc_name_is_read_where_its_pointer_leads() {
    let mut rom = vec![0u8; 0x8000];
    rom[0x7FE0..0x7FE4].copy_from_slice(b"SDSC");
    rom[0x7FEC..0x7FEE].copy_from_slice(&0x5000u16.to_le_bytes());
    rom[0x7FF0..0x7FF8].copy_from_slice(b"TMR SEGA");
    rom[0x7FFF] = 0x4C;
    rom[0x5000..0x500A].copy_from_slice(b"Homebrew!\0");
    let (id, read, rounds) = probe(None, &rom);
    assert_eq!(id.as_ref().and_then(|id| id.title.as_deref()), Some("Homebrew!"));
    assert_eq!(id, identify_bytes(None, &rom));
    assert_eq!(rounds, 2);
    assert!(read < 6 * 1024, "{read} bytes");
}

#[test]
fn a_probe_whose_reads_fail_stops_asking() {
    let mut probe = Probe::new(1 << 30);
    let mut rounds = 0;
    while !probe.windows().is_empty() {
        rounds += 1;
        assert!(rounds <= 16, "a probe gives up");
    }
    assert_eq!((rounds, probe.identify(None)), (1, None), "nothing supplied is nothing missed again");

    // Bytes supplied in pieces, out of order and overlapping, are found as one run.
    let rom = gb_rom(0x10, 3, 0x80);
    let mut probe = Probe::new(rom.len() as u64);
    probe.windows();
    probe.supply(0x120, rom[0x120..0x200].to_vec());
    probe.supply(0, rom[..0x110].to_vec());
    probe.supply(0x100, rom[0x100..0x130].to_vec());
    assert_eq!(probe.identify(None), identify_bytes(None, &rom));
}

/// A file of `len` bytes, all $00 but `data` at its start, that counts every byte read from it.
struct Sparse {
    len: u64,
    data: Vec<u8>,
    read: Cell<u64>,
    calls: Cell<u32>,
}

impl RomFile for Sparse {
    fn size(&mut self) -> io::Result<u64> {
        Ok(self.len)
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        assert!(offset + buf.len() as u64 <= self.len, "a read past the end");
        self.read.set(self.read.get() + buf.len() as u64);
        self.calls.set(self.calls.get() + 1);
        for (at, byte) in (offset..).zip(buf.iter_mut()) {
            *byte = usize::try_from(at).ok().and_then(|at| self.data.get(at)).copied().unwrap_or(0);
        }
        Ok(())
    }
}

#[test]
fn identify_file_reads_a_few_kilobytes_of_a_large_sparse_file() {
    // Eight gibibytes of nothing: the first round, and no second.
    let mut nothing = Sparse { len: 8 << 30, data: Vec::new(), read: Cell::new(0), calls: Cell::new(0) };
    assert_eq!(identify_file(Some("nothing.bin"), &mut nothing).unwrap(), None);
    assert!(nothing.read.get() <= 6 * 1024, "{} bytes", nothing.read.get());

    // A 4 GiB file whose SNES header's reset vector points past the windows: two rounds, and the
    // second asks for the one byte the reader looked at.
    let mut front = vec![0u8; 0x10_0000];
    snes_header(&mut front, 0xFFC0, b"HIROM GAME           ", 0x21, 0x8123, 0x78);
    let mut snes = Sparse { len: 4 << 30, data: front, read: Cell::new(0), calls: Cell::new(0) };
    let id = identify_file(Some("game.sfc"), &mut snes).unwrap().expect("a SNES ROM");
    assert_eq!((id.system, id.title.as_deref()), (systems::SNES, Some("HIROM GAME")));
    assert!(snes.read.get() <= 6 * 1024, "{} bytes", snes.read.get());
    assert!(snes.calls.get() <= 16, "{} reads", snes.calls.get());
}
