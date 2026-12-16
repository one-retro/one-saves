//! Identification: which header a file holds, read with the [`headers`](crate::headers) module's
//! reader for it, and the answer that header gives.
//!
//! Each parser here calls a reader and takes the system, title, game code, save memory and clock
//! from the type it reads, through that type's own methods. None of them reads a header byte of
//! its own, so what identification answers and what a header type says cannot disagree. What is
//! left here is identification's own business: which parsers are tried in what order, how much
//! each one's check proves, and where the file's name decides between two systems a header
//! serves.
//!
//! Every reader checks what the console or its dumper checks before it believes a field. A title
//! read out of a file that is not that console's ROM is worse than none, since it looks
//! authoritative and is wrong.

use std::ops::Range;

use one_saves_registry::{System, systems};

use crate::headers::{
    a78::A78,
    colecovision::ColecoHeader,
    crt::{Crt, CrtMachine},
    fds::FdsDiskInfo,
    gb::{self, GbHeader},
    gba::GbaHeader,
    genesis::GenesisHeader,
    lnx::Lnx,
    mastersystem::{self, Sdsc, SmsHeader},
    n3ds::NcsdHeader,
    n64::N64Header,
    n64dd::N64ddDiskId,
    nds::NdsHeader,
    nes::Ines,
    ngp::NgpHeader,
    snes::{SnesHeader, SnesLocation},
    vectrex::VectrexHeader,
    wonderswan::WonderSwanFooter,
};
use crate::source::{Source, View};
use crate::{ByteOrder, Cartridge, Evidence, RomId, Save};

/// How much a header's check proves on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Strength {
    /// A logo, a magic word of four bytes or more, or a checksum the console verifies: enough to
    /// overrule the file's name.
    Strong,
    /// Two bytes, or a footer with only its shape to check: believed only where the name does not
    /// point at another system.
    Weak,
}

/// A parser: the file, and the systems its name allows, which the Game Boy's and the Master
/// System's need to tell two systems their header serves apart.
pub(crate) type Parser = fn(View<'_>, &[System]) -> Option<RomId>;

/// Every parser, strongest first, so a weak check never shadows a strong one.
pub(crate) static PARSERS: &[(Strength, Parser)] = &[
    (Strength::Strong, n64),
    (Strength::Strong, n64dd),
    (Strength::Strong, ines),
    (Strength::Strong, unif),
    (Strength::Strong, fds),
    (Strength::Strong, lynx),
    (Strength::Strong, atari_7800),
    (Strength::Strong, crt),
    (Strength::Strong, ncsd),
    (Strength::Strong, nds),
    (Strength::Strong, gba),
    (Strength::Strong, gameboy),
    (Strength::Strong, neogeo_pocket),
    (Strength::Strong, mega_drive),
    (Strength::Strong, master_system),
    (Strength::Strong, vectrex),
    (Strength::Weak, snes),
    (Strength::Weak, colecovision),
    (Strength::Weak, wonderswan),
];

/// The front of the file: every header that sits in its first 4 KiB, which is most of them, with
/// a DS card's DSi header, a 3DS card's card info and an N64 ROM's boot code whole.
const FRONT: u64 = 0x1000;
/// Where a 32X cartridge keeps the header its own boot code reads, past the Mega Drive's.
const MARS_HEADER: u64 = 0x3C0;
/// The module name a 32X header opens with.
const MARS_CHECK: &[u8; 15] = b"MARS CHECK MODE";
/// What a copier puts in front of a SNES ROM.
const SNES_COPIER: u64 = 0x200;
/// A SNES header's extension in front of it, and the header and the CPU's vectors behind it.
const SNES_AROUND: Range<u64> = 0x10..0x40;
/// How much of a 64DD disk's ID to read.
const DISK_ID: u64 = 0x20;

/// The places a header can sit that depend only on the file's length, clipped to the file and
/// merged: the first round a [`Probe`](crate::Probe) asks for. A few kilobytes, more only for an
/// image as long as a 64DD disk, whose first system block is 19,720 bytes.
///
/// The readers find every byte they look at whatever this lists: a later round asks for what they
/// missed. This list is what keeps that to one round for nearly every file, and what a caller that
/// reads a single round gets.
pub(crate) fn windows(len: u64) -> Vec<Range<u64>> {
    let mut ranges: Vec<Range<u64>> = Vec::with_capacity(16);
    ranges.push(0..FRONT);
    let header = mastersystem::LEN as u64;
    ranges.extend(mastersystem::PLACES.map(|at| at as u64 - header..at as u64 + header));
    for base in [0, SNES_COPIER] {
        ranges.extend(
            SnesLocation::ALL
                .map(|at| base + at.base() - SNES_AROUND.start..base + at.base() + SNES_AROUND.end),
        );
    }
    ranges.push(len.saturating_sub(WonderSwanFooter::LEN as u64)..len);
    let gb_header = gb::LEN as u64 + gb::TPP1_LEN as u64;
    if let Some(at) = gb::mmm01_menu(len) {
        ranges.push(at..at + gb_header);
    }
    ranges.push(gb::MBC1M_HEADER..gb::MBC1M_HEADER + gb_header);
    if let Some(layout) = usize::try_from(len).ok().and_then(n64dd_disk::Layout::of_len) {
        ranges.push(0..n64dd_disk::block_len(0, 0) as u64);
        let at = n64dd_disk::disk_id_offset(layout) as u64;
        ranges.push(at..at + DISK_ID);
    }
    crate::merged(ranges.into_iter().map(|range| range.start.min(len)..range.end.min(len)).collect())
}

/// A ROM a header identified, before the header's own fields are filled in.
fn found(system: System, view: View<'_>) -> RomId {
    RomId {
        system,
        evidence: Evidence::Header,
        title: None,
        serial: None,
        revision: None,
        cartridge: Cartridge::default(),
        payload: 0..view.size(),
        byte_order: ByteOrder::Native,
    }
}

/// Nintendo 64, in any of the three byte orders its dumps come in.
///
/// A retail header's version byte is a homebrew header's save type and flags, so a homebrew ROM
/// has no revision.
fn n64(view: View<'_>, _: &[System]) -> Option<RomId> {
    let header = N64Header::read_from(&view)?;
    Some(RomId {
        title: header.title_text(),
        serial: header.game_code(),
        revision: (!header.homebrew()).then_some(header.version),
        cartridge: Cartridge { save: header.save(), clock: header.clock() },
        byte_order: header.byte_order,
        ..found(systems::N64, view)
    })
}

/// A 64DD disk, in either layout, development disks included.
fn n64dd(view: View<'_>, _: &[System]) -> Option<RomId> {
    let disk = N64ddDiskId::read_from(&view)?;
    Some(RomId {
        serial: disk.game_code_text(),
        revision: Some(disk.game_version),
        ..found(systems::N64DD, view)
    })
}

/// NES, in the iNES or NES 2.0 container.
///
/// The header describes the cartridge's wiring and says nothing about the game, so there is no
/// title or code to read; that needs a hash and a catalog, over the bytes after the header.
fn ines(view: View<'_>, _: &[System]) -> Option<RomId> {
    let ines = Ines::read_from(&view)?;
    Some(RomId {
        cartridge: Cartridge { save: ines.save(), clock: None },
        payload: 16..view.size(),
        ..found(systems::NES, view)
    })
}

/// NES, in the UNIF container, which unlicensed and multicart dumps use for boards iNES had no
/// number for. No reader reads its chunks, and this takes nothing from them.
///
/// Its ROM is split across chunks rather than kept in one run, so the payload is the whole file;
/// no catalog hashes a UNIF anyway.
fn unif(view: View<'_>, _: &[System]) -> Option<RomId> {
    view.holds(0, b"UNIF").then(|| found(systems::NES, view))
}

/// Famicom Disk System, as a raw disk or behind fwNES's header.
fn fds(view: View<'_>, _: &[System]) -> Option<RomId> {
    let info = FdsDiskInfo::read_from(&view, false)?;
    let start = if info.fwnes.is_some() { FdsDiskInfo::FWNES_LEN as u64 } else { 0 };
    Some(RomId {
        serial: info.game_code(),
        revision: Some(info.game_version),
        payload: start..view.size(),
        ..found(systems::FDS, view)
    })
}

/// Atari Lynx, in Handy's `LYNX` container.
fn lynx(view: View<'_>, _: &[System]) -> Option<RomId> {
    let lnx = Lnx::read_from(&view)?;
    Some(RomId {
        title: lnx.name_text(),
        cartridge: Cartridge { save: lnx.save(), clock: None },
        payload: Lnx::LEN as u64..view.size(),
        ..found(systems::ATARI_LYNX, view)
    })
}

/// Atari 7800, in the `.a78` container.
fn atari_7800(view: View<'_>, _: &[System]) -> Option<RomId> {
    let a78 = A78::read_from(&view)?;
    Some(RomId {
        title: a78.title_text(),
        cartridge: Cartridge { save: a78.save(), clock: None },
        payload: A78::LEN as u64..view.size(),
        ..found(systems::ATARI_7800, view)
    })
}

/// A Commodore cartridge in VICE's `.crt` container, which is itself the format catalogs hash: a
/// C64's, a C128's, a Plus/4's or a VIC-20's. A CBM-II cartridge is of no system the registry
/// lists, and goes by its name.
///
/// The header alone, without the CHIP packets after it, which a large cartridge has hundreds of.
/// A GMod3's flash, which they add up to, is the one save that leaves unsaid.
fn crt(view: View<'_>, _: &[System]) -> Option<RomId> {
    let crt = Crt::read_header(&view)?;
    let system = match crt.machine {
        CrtMachine::C64 => systems::C64,
        CrtMachine::C128 => systems::C128,
        CrtMachine::Vic20 => systems::VIC_20,
        CrtMachine::Plus4 => systems::COMMODORE_PLUS_4,
        CrtMachine::Cbm2 => return None,
    };
    Some(RomId {
        title: crt.name_text(),
        cartridge: Cartridge { save: crt.save(), clock: None },
        ..found(system, view)
    })
}

/// Nintendo 3DS cartridge image, whose NCSD header opens 0x100 bytes in.
#[allow(
    clippy::used_underscore_items,
    reason = "a slug that starts with a digit takes a const that starts with an underscore"
)]
fn ncsd(view: View<'_>, _: &[System]) -> Option<RomId> {
    NcsdHeader::read_from(&view).map(|_| found(systems::_3DS, view))
}

/// Nintendo DS and DSi, whose header carries the logo's CRC and its own, both of which the
/// console checks. The header names no save chip, so its game code is looked up for one.
///
/// The unit code says which: $03 runs on a DSi alone, and the nds page files it under `dsi`.
/// Every other runs on a DS.
fn nds(view: View<'_>, _: &[System]) -> Option<RomId> {
    let header = NdsHeader::read_from(&view)?;
    Some(RomId {
        title: header.title_text(),
        serial: header.game_code_text(),
        revision: Some(header.version),
        cartridge: Cartridge { save: header.save(), clock: None },
        ..found(if header.unit_code == 0x03 { systems::DSI } else { systems::NDS }, view)
    })
}

/// Game Boy Advance.
///
/// The header alone: the save library and the clock's come from ID strings anywhere in the ROM,
/// which identifying one never reads whole. [`gba_save`] and [`GbaHeader::read`] read them from a
/// ROM held whole.
///
/// [`GbaHeader::read`]: crate::headers::HeaderReader::read
fn gba(view: View<'_>, _: &[System]) -> Option<RomId> {
    let header = GbaHeader::read_header(&view)?;
    Some(RomId {
        title: header.title_text(),
        serial: header.game_code_text(),
        revision: Some(header.version),
        cartridge: Cartridge { save: header.save(), clock: header.clock() },
        ..found(systems::GBA, view)
    })
}

/// The save chip a GBA ROM was built for, by the library it links: Nintendo's SDK leaves the
/// library's name and version in the ROM, word-aligned, `EEPROM_V124`, `SRAM_V113`,
/// `FLASH1M_V103`. `None` where the ROM holds no save library's string, or more than one.
///
/// It reads the whole ROM, which identifying one never does: a [`Probe`](crate::Probe) reads a few
/// windows and has to reach the same answer. So this is asked for apart, by a caller holding the
/// ROM in memory. It is [`GbaLibrary::chip`](crate::headers::gba::GbaLibrary::chip) for the one
/// library [`GbaHeader::save_library`] finds. An EEPROM's size is not in its name: 512 bytes and 8
/// KiB link the same library. `SRAM_V` is SRAM or FRAM, and is given as SRAM.
///
/// ```
/// let mut rom = vec![0u8; 0x400];
/// rom[0x04..0x0C].copy_from_slice(&rom_id::headers::gba::GbaHeader::LOGO_START);
/// rom[0xB2] = 0x96;
/// rom[0x200..0x20B].copy_from_slice(b"EEPROM_V124");
/// assert_eq!(rom_id::gba_save(&rom).map(|save| save.kind), Some(rom_id::SaveKind::Eeprom));
/// ```
#[must_use]
pub fn gba_save(rom: &[u8]) -> Option<Save> {
    use crate::headers::HeaderReader;
    GbaHeader::read(rom)?.save_library()?.chip()
}

/// Game Boy and Game Boy Color.
///
/// $0143's $C0 is a Color-only cartridge. $80 runs on both, so it is a Game Boy game where its
/// name says so — No-Intro files Pokémon Yellow there — and a Color one otherwise, as the gb
/// page's `game.system` has it: as the release was sold.
fn gameboy(view: View<'_>, named: &[System]) -> Option<RomId> {
    let header = GbHeader::read_from(&view)?;
    let named_gb = named.contains(&systems::GB) && !named.contains(&systems::GBC);
    let gbc = match header.cgb_flag() {
        0xC0 => true,
        0x80 => !named_gb,
        _ => false,
    };
    Some(RomId {
        title: header.title_text(),
        serial: header.game_code(),
        revision: Some(header.version),
        cartridge: Cartridge { save: header.save(), clock: header.clock() },
        ..found(if gbc { systems::GBC } else { systems::GB }, view)
    })
}

/// Neo Geo Pocket and Pocket Color, whose BIOS checks the license line the header opens with.
fn neogeo_pocket(view: View<'_>, _: &[System]) -> Option<RomId> {
    let header = NgpHeader::read_from(&view)?;
    let system = if header.color() == Some(true) { systems::NGPC } else { systems::NGP };
    Some(RomId { title: header.title_text(), ..found(system, view) })
}

/// Mega Drive, Genesis, 32X and Pico.
///
/// The system type at $100 names a 32X or a Pico cartridge. The 32X protos, the SDK builds and
/// some retail games (FIFA Soccer '96) give the Mega Drive's there, and all of them carry the
/// 32X's own header at $3C0, whose module name its boot code checks. The save is left to the
/// board, as the genesis page says of an `RA` block no board vouches for:
/// [`BackupRam::save`](crate::headers::genesis::BackupRam::save) gives what the block declares.
fn mega_drive(view: View<'_>, _: &[System]) -> Option<RomId> {
    let header = GenesisHeader::read_from(&view)?;
    let mars = view.holds(MARS_HEADER, MARS_CHECK);
    let system = match header.system_type_slug() {
        Some("32x") => systems::SEGA_32X,
        Some("pico") => systems::SEGA_PICO,
        _ if mars => systems::SEGA_32X,
        _ => systems::GENESIS,
    };
    Some(RomId {
        // The international name is the one in Latin script on a Japanese cartridge too.
        title: header.overseas_title_text().or_else(|| header.domestic_title_text()),
        serial: header.product_number(),
        revision: header.revision(),
        ..found(system, view)
    })
}

/// Master System and Game Gear, which share the `TMR SEGA` header at one of three places.
///
/// The region nibble says which console the game is for. A Game Gear game that runs in the Master
/// System mode says Master System there, so where the name says Game Gear and only that, the name
/// is believed.
fn master_system(view: View<'_>, named: &[System]) -> Option<RomId> {
    let header = SmsHeader::read_from(&view)?;
    let gear = matches!(header.region(), 5..=7)
        || (named.contains(&systems::SEGA_GG) && !named.contains(&systems::MASTERSYSTEM));
    Some(RomId {
        title: header.sdsc().and_then(Sdsc::name_text),
        serial: header.product_code_text(),
        revision: Some(header.version()),
        ..found(if gear { systems::SEGA_GG } else { systems::MASTERSYSTEM }, view)
    })
}

/// Vectrex, whose cartridges open with the copyright line the BIOS checks and the title it shows.
fn vectrex(view: View<'_>, _: &[System]) -> Option<RomId> {
    let header = VectrexHeader::read_from(&view)?;
    Some(RomId {
        title: header.title_lines().map(|lines| lines.join(" ")),
        cartridge: Cartridge { save: header.save(), clock: None },
        ..found(systems::VECTREX, view)
    })
}

/// Super Nintendo, whose header sits at one of three places and may be behind a copier header.
///
/// The reader scores each place as bsnes does, by its checksum pair, its reset vector and the
/// instruction that points at. Two bytes of checksum prove little on their own, which is why this
/// is a weak check.
fn snes(view: View<'_>, _: &[System]) -> Option<RomId> {
    let header = SnesHeader::read_from(&view)?;
    Some(RomId {
        title: header.title_text(),
        serial: header.game_code(),
        revision: Some(header.version),
        cartridge: Cartridge { save: header.save(), clock: header.clock() },
        payload: header.rom_start()..view.size(),
        ..found(systems::SNES, view)
    })
}

/// ColecoVision, whose BIOS starts a cartridge that opens with either byte order of `AA 55` and
/// starts its game in the cartridge.
fn colecovision(view: View<'_>, _: &[System]) -> Option<RomId> {
    let header = ColecoHeader::read_from(&view)?;
    Some(RomId { title: header.title(), ..found(systems::COLECOVISION, view) })
}

/// WonderSwan and WonderSwan Color, whose header is the last ten bytes of the ROM, behind the jump
/// the console starts at.
fn wonderswan(view: View<'_>, _: &[System]) -> Option<RomId> {
    let footer = WonderSwanFooter::read_from(&view)?;
    let system = if footer.supports_color() { systems::WONDERSWAN_COLOR } else { systems::WONDERSWAN };
    Some(RomId {
        revision: Some(footer.version_number()),
        cartridge: Cartridge { save: footer.save(), clock: None },
        ..found(system, view)
    })
}

#[cfg(test)]
mod tests;
