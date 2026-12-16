//! Reading what a ROM says about itself.
//!
//! Most consoles put a title and a product code in a fixed header, so a ROM alongside a save
//! answers questions the save cannot. [`rom_id`] reads that header; this module carries what it
//! says into a `game` map and computes the digests a catalog keys on. Turning either into a
//! canonical name is the `dat` module's job.
//!
//! Only a header counts here, never a file's name. A header read out of a file that is not that
//! console's ROM is worse than no header at all, because it produces a `game` map that looks
//! authoritative and is wrong, and `rom_id` checks a magic before it believes a field.

use one_saves::{Game, HashAlgorithm, HashValue};
use rom_id::headers::{HeaderReader, gba::GbaHeader, genesis::GenesisHeader};

/// What a ROM's own header says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RomInfo {
    /// The system the ROM is for, as a registry slug.
    pub system: Option<&'static str>,
    /// The title as the header spells it, which is often padded and shouty.
    pub title: Option<String>,
    /// The product code out of the header, where the console has one: an N64's as
    /// [`serial_of`](crate::n64::serial_of) spells it, `NUS-NSME`, which is what its Controller
    /// Pak notes name too.
    pub serial: Option<String>,
    /// The key of the clock chip the cartridge carries, where the header says, such as
    /// `x.1sav.rtc.huc3`, or for a GBA ROM, where it links the library that drives one: what
    /// [`RawOptions::clock_chip`](crate::raw::RawOptions::clock_chip) takes.
    pub clock: Option<&'static str>,
    /// The save chip an N64 cartridge carries: what a homebrew header says in the byte a retail one
    /// keeps its revision in, or for a retail game what [`rom_id::n64::cartridge`] holds for its
    /// game ID. `None` for a game with no chip, and for one the table does not hold.
    pub n64_save: Option<one_saves::extension::N64Save>,
    /// What a Mega Drive, GBA, Game Boy or DS cartridge keeps its saves in, which is what laying a
    /// save out for a core takes: a Mega Drive header's `RA` block declares SRAM and its byte lane,
    /// or an EEPROM's two lines, a GBA ROM links the library of its chip, a Game Boy header's type
    /// says an MBC7's EEPROM, and a DS card's game code names its chip in [`rom_id::nds`]'s table.
    pub memory: Option<crate::layout::SaveMemory>,
}

/// Identifies a ROM from its header.
///
/// Returns `None` when nothing recognises it, which is the honest answer for a headerless system
/// or a file that is not a ROM. The header is [`rom_id`]'s to read; this is the part of its answer
/// a `game` map carries, and only from a header, never from a name.
#[must_use]
pub fn identify(bytes: &[u8]) -> Option<RomInfo> {
    let id = rom_id::identify_bytes(None, bytes).filter(|id| id.evidence == rom_id::Evidence::Header)?;
    let n64 = id.system.slug == crate::n64::SYSTEM;
    let serial = match id.system.slug {
        crate::n64::SYSTEM => id.serial.as_deref().map(crate::n64::serial_of),
        // A disk's product code is its game code behind `NUD-`, as a cartridge's is behind `NUS-`.
        crate::n64dd::SYSTEM => id.serial.as_deref().map(|code| format!("NUD-{code}")),
        _ => id.serial,
    };
    // The first chip is the one a save file holds: an MBC6's SRAM rather than its flash.
    let chip = id.cartridge.save.as_ref().and_then(|chips| chips.first().copied());
    // A GBA's clock and chip come from the library strings anywhere in it, read once here.
    let gba = (id.system.slug == "gba").then(|| GbaHeader::read(bytes)).flatten();
    Some(RomInfo {
        system: Some(id.system.slug),
        title: id.title,
        clock: id.cartridge.clock.or_else(|| gba.as_ref()?.clock()).map(rom_id::Clock::key),
        n64_save: if n64 { chip.and_then(n64_save) } else { None },
        memory: match id.system.slug {
            // What the `RA` block declares, which a layout follows though no `medium` may.
            "genesis" => GenesisHeader::read(bytes).and_then(|header| header.backup_ram()?.save()),
            "gb" | "gbc" => chip,
            // A DS header names no chip; rom-id's table has one for the game code, NAND included,
            // which tells a layout how long the chip is.
            "nds" | "dsi" => serial.as_deref().and_then(rom_id::nds::cartridge).and_then(|cart| cart.save),
            // Identifying a GBA ROM reads none of the library strings that name its chip, which is
            // what `rom_id::gba_save` gives.
            "gba" => gba.as_ref().and_then(|header| header.save_library()?.chip()),
            _ => None,
        }
        .map(save_memory),
        serial,
    })
}

/// How long a DS card's save memory is, by its game code (`AMCE`, or a serial such as
/// `NTR-AMCE-USA`): `Some(None)` for a game known to keep none, and `None` for a code nobody knows.
/// NAND's length too, which a bundle carries only as the file it came in.
#[must_use]
pub fn nds_save_length(game_code: &str) -> Option<Option<usize>> {
    let cartridge = rom_id::nds::cartridge(game_code)?;
    Some(cartridge.save.and_then(|save| save.size).and_then(|size| usize::try_from(size).ok()))
}

/// What [`layout`](crate::layout) needs of a cartridge's save memory.
fn save_memory(save: rom_id::Save) -> crate::layout::SaveMemory {
    use crate::layout::SaveMemory;
    let size = save.size.and_then(|size| usize::try_from(size).ok());
    match (save.kind, save.lane) {
        (rom_id::SaveKind::Eeprom, _) => SaveMemory::Eeprom { size },
        (_, Some(lane)) => SaveMemory::ByteLane { odd: lane == rom_id::Lane::Odd, size },
        (_, None) => SaveMemory::Memory { size },
    }
}

/// The chip a header's save memory is, by its kind and size.
fn n64_save(save: rom_id::Save) -> Option<one_saves::extension::N64Save> {
    use one_saves::extension::N64Save;
    N64Save::ALL.into_iter().find(|chip| {
        let kind = match chip {
            N64Save::Eeprom4k | N64Save::Eeprom16k => rom_id::SaveKind::Eeprom,
            N64Save::Sram256k | N64Save::Sram768k | N64Save::Sram1m => rom_id::SaveKind::Sram,
            N64Save::Flash1m => rom_id::SaveKind::Flash,
        };
        save.kind == kind && save.size.and_then(|size| usize::try_from(size).ok()) == Some(chip.size())
    })
}

/// Every digest a retro catalog might key on.
///
/// All four are computed in one pass over the bytes, since a caller reaching for one usually
/// wants whichever its catalog carries and cannot know which that is in advance.
#[must_use]
pub fn hashes(bytes: &[u8]) -> Vec<HashValue> {
    // All three crates re-export the same `Digest` trait from `digest`, so one import serves.
    use sha2::Digest as _;

    let sha256 = sha2::Sha256::digest(bytes);
    let sha1 = sha1::Sha1::digest(bytes);
    let md5 = md5::Md5::digest(bytes);
    let crc32 = crc32fast::hash(bytes);

    // Ascending by tag number, which is the order a `rom_hashes` array holds.
    vec![
        HashValue::new(HashAlgorithm::Sha256, sha256.to_vec()).expect("sha256 is 32 bytes"),
        HashValue::new(HashAlgorithm::Sha1, sha1.to_vec()).expect("sha1 is 20 bytes"),
        HashValue::new(HashAlgorithm::Crc32, crc32.to_be_bytes().to_vec()).expect("crc32 is 4 bytes"),
        HashValue::new(HashAlgorithm::Md5, md5.to_vec()).expect("md5 is 16 bytes"),
    ]
}

/// Builds the `game` hints a ROM supports: its header fields, its filename, and its digests.
///
/// The digests are of the ROM as a catalog holds it, which is what the specification has a
/// producer hash: without a header a file format or a copier put in front of it, an N64 ROM
/// big-endian whatever order the file keeps, and a 64DD disk as its retail dump.
#[must_use]
pub fn game_from_rom(bytes: &[u8], filename: Option<&str>) -> Game {
    let info = identify(bytes).unwrap_or_default();
    let mut game = Game::default();
    game.rom_hashes = match rom_id::identify_bytes(filename, bytes) {
        Some(id) => hashes(&rom_id::catalogued(&id, bytes)),
        None => hashes(bytes),
    };
    game.rom_filename = filename.map(ToOwned::to_owned);
    game.serial = info.serial;
    game.title = info.title;
    // Which system's release these hints identify, which the ROM header is exactly the thing that
    // knows. Distinct from the header's `system`, which says what will load the save.
    game.system = info.system.and_then(|slug| slug.parse().ok());
    game
}

#[cfg(test)]
mod tests {
    use super::*;
    use one_saves::extension::N64Save;

    fn gb_rom(title: &[u8], cgb: u8) -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        // The Nintendo logo a Game Boy boot ROM checks.
        rom[0x104..0x134].copy_from_slice(&rom_id::headers::gb::GbHeader::LOGO);
        rom[0x134..0x134 + title.len()].copy_from_slice(title);
        rom[0x143] = cgb;
        rom
    }

    #[test]
    fn reads_a_game_boy_title() {
        let rom = gb_rom(b"POKEMON RED", 0x00);
        let info = identify(&rom).expect("a Game Boy ROM");
        assert_eq!(info.system, Some("gb"));
        assert_eq!(info.title.as_deref(), Some("POKEMON RED"));
    }

    #[test]
    fn a_colour_cartridge_does_not_take_the_flag_byte_as_a_title_character() {
        // The title field shrank to make room for the CGB flag, so reading 16 bytes would put a
        // stray 0x80 on the end of every Game Boy Color name.
        let mut rom = gb_rom(b"ZELDA DIN", 0xC0);
        rom[0x134..0x134 + 15].copy_from_slice(b"ZELDA DIN\0\0\0\0\0\0");
        let info = identify(&rom).expect("a Game Boy Color ROM");
        assert_eq!(info.system, Some("gbc"));
        assert_eq!(info.title.as_deref(), Some("ZELDA DIN"));
    }

    #[test]
    fn reads_a_gba_code_and_prefers_it_over_the_game_boy_parser() {
        // A GBA ROM has no Nintendo logo where a Game Boy one does, and its own logo and 0x96 at
        // 0xB2 are what the BIOS checks, so the two never collide.
        let mut rom = vec![0u8; 0x200];
        rom[0x04..0x0C].copy_from_slice(&[0x24, 0xFF, 0xAE, 0x51, 0x69, 0x9A, 0xA2, 0x21]);
        rom[0xA0..0xAC].copy_from_slice(b"POKEMON RUBY");
        rom[0xAC..0xB0].copy_from_slice(b"AXVE");
        rom[0xB2] = 0x96;
        let info = identify(&rom).expect("a GBA ROM");
        assert_eq!(info.system, Some("gba"));
        assert_eq!(info.title.as_deref(), Some("POKEMON RUBY"));
        assert_eq!(info.serial.as_deref(), Some("AXVE"));
    }

    #[test]
    fn reads_an_n64_header_in_all_three_byte_orders() {
        let mut native = vec![0u8; 0x40];
        native[..4].copy_from_slice(&0x8037_1240u32.to_be_bytes());
        native[0x20..0x20 + 14].copy_from_slice(b"SUPER MARIO 64");
        native[0x3B..0x3F].copy_from_slice(b"NSME");

        let byteswapped: Vec<u8> = native.as_chunks::<2>().0.iter().flat_map(|w| [w[1], w[0]]).collect();
        let little: Vec<u8> =
            native.as_chunks::<4>().0.iter().flat_map(|w| [w[3], w[2], w[1], w[0]]).collect();

        for (name, rom) in [("z64", &native), ("v64", &byteswapped), ("n64", &little)] {
            let info = identify(rom).unwrap_or_else(|| panic!("{name} should parse"));
            assert_eq!(info.system, Some("n64"), "{name}");
            assert_eq!(info.title.as_deref(), Some("SUPER MARIO 64"), "{name}");
            assert_eq!(info.serial.as_deref(), Some("NUS-NSME"), "{name}");
            assert_eq!(info.n64_save, Some(N64Save::Eeprom4k), "{name}: a retail game's chip, by its ID");
            // And hashed big-endian whichever order the file keeps, as No-Intro catalogs it.
            assert_eq!(game_from_rom(rom, None).rom_hashes, hashes(&native), "{name}");
        }
    }

    #[test]
    fn a_header_a_file_format_put_in_front_is_not_hashed() {
        let mut nes = b"NES\x1A\x02\x01\0\0\0\0\0\0\0\0\0\0".to_vec();
        nes.extend((0..0x8000 + 0x2000).map(|byte| u8::try_from(byte % 251).unwrap()));
        assert_eq!(game_from_rom(&nes, Some("game.nes")).rom_hashes, hashes(&nes[16..]));
    }

    #[test]
    fn a_retail_n64_game_with_no_chip_names_none() {
        let mut rom = vec![0u8; 0x40];
        rom[..4].copy_from_slice(&0x8037_1240u32.to_be_bytes());
        rom[0x3B..0x3F].copy_from_slice(b"ND3E");
        assert_eq!(identify(&rom).unwrap().n64_save, None, "Castlevania saves to a Controller Pak");
        rom[0x3B..0x3F].copy_from_slice(b"NK4J");
        rom[0x3F] = 1;
        assert_eq!(identify(&rom).unwrap().n64_save, Some(N64Save::Sram256k), "Hoshi no Kirby 64 1.1");
        rom[0x3F] = 2;
        assert_eq!(identify(&rom).unwrap().n64_save, Some(N64Save::Eeprom16k), "and 1.2");
    }

    #[test]
    fn reads_a_mega_drive_serial() {
        let mut rom = vec![0x20u8; 0x200];
        rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        rom[0x150..0x160].copy_from_slice(b"SONIC THE HEDGEH");
        rom[0x160..0x180].fill(0x20);
        rom[0x183..0x18E].copy_from_slice(b"GM 00001009");
        let info = identify(&rom).expect("a Mega Drive ROM");
        assert_eq!(info.system, Some("genesis"));
        assert_eq!(info.serial.as_deref(), Some("GM 00001009"));
    }

    #[test]
    fn finds_the_snes_header_only_where_the_checksum_agrees() {
        // The checksum and its complement have to add to all ones, which is what tells the real
        // header from the 32 bytes that happen to sit at the other candidate offset. A reset
        // vector into the ROM, and the instruction it points at, place it as bsnes does.
        let mut rom = vec![0u8; 0x10000];
        let at = 0x7FC0;
        rom[at..at + 21].copy_from_slice(b"SUPER MARIOWORLD     ");
        rom[at + 0x1C..at + 0x1E].copy_from_slice(&0x1234u16.to_le_bytes());
        rom[at + 0x1E..at + 0x20].copy_from_slice(&(!0x1234u16).to_le_bytes());
        rom[at + 0x3C..at + 0x3E].copy_from_slice(&0x8000u16.to_le_bytes());
        rom[0] = 0x78;

        let info = identify(&rom).expect("a SNES ROM");
        assert_eq!(info.system, Some("snes"));
        assert_eq!(info.title.as_deref(), Some("SUPER MARIOWORLD"));

        // Break the pair and the header stops being believed.
        rom[at + 0x1E] ^= 0xFF;
        assert_eq!(identify(&rom), None);
    }

    #[test]
    fn declines_a_file_that_is_not_a_rom() {
        assert_eq!(identify(&[0u8; 4096]), None);
        assert_eq!(identify(b"just some bytes"), None);
    }

    #[test]
    fn hashes_come_out_in_ascending_tag_order() {
        let hashes = hashes(b"");
        let tags: Vec<u64> = hashes.iter().map(HashValue::tag).collect();
        let mut sorted = tags.clone();
        sorted.sort_unstable();
        assert_eq!(tags, sorted, "a rom_hashes array is ascending by tag");

        // Known-good digests of the empty input, so a wired-up-wrong algorithm shows here.
        assert_eq!(
            hashes[0].to_string(),
            "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(hashes[1].to_string(), "sha1:da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(hashes[2].to_string(), "crc32:00000000");
        assert_eq!(hashes[3].to_string(), "md5:d41d8cd98f00b204e9800998ecf8427e");
    }

    #[test]
    fn a_game_map_from_a_rom_carries_everything_it_can() {
        let rom = gb_rom(b"POKEMON RED", 0x00);
        let game = game_from_rom(&rom, Some("pokemon_red.gb"));
        assert_eq!(game.title.as_deref(), Some("POKEMON RED"));
        assert_eq!(game.rom_filename.as_deref(), Some("pokemon_red.gb"));
        assert_eq!(game.rom_hashes.len(), 4);
        assert!(!game.is_empty());
    }
}
