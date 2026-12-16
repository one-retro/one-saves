//! Nintendo DS and DSi: the card header at $000, the DSi header after it at $180, and the
//! [`nds`](https://docs.1retro.com/specifications/media/nds/) medium they describe.
//!
//! Every DS card carries its header at $000 to $17F, little-endian, and the console checks two
//! CRCs in it: the logo's, which is always $CF56, and the header's own. A card made for the DSi,
//! and every DSiWare title, carries a second header after it, $180 to $FFF, which a DS never reads.
//! Each has a type of its own here. The file shows the DSi header beside the DS header, so
//! [`NdsHeader`] reads it too and holds it, and the medium comes from that one value.
//!
//! Neither header names the save chip. The conversion looks the game code up in the table
//! [`crate::nds`] keeps, which is melonDS's, a source the page names.
//!
//! GBATEK is the reference for the [DS header](https://problemkaputt.de/gbatek-ds-cartridge-header.htm)
//! and the [DSi header](https://problemkaputt.de/gbatek-dsi-cartridge-header.htm).

use super::HeaderReader;
use super::values::{ascii, code, unpadded};
use crate::source::Source;
use crate::{Save, SaveKind};

/// The DS header's length, $000 to $17F.
const LEN: usize = 0x180;
/// Where the DSi header ends, after $FFF.
const DSI_END: usize = 0x1000;
/// The logo's CRC at $15C, the same on every card, which the BIOS checks in place of the logo.
const LOGO_CRC: u16 = 0xCF56;
/// The byte of the DSi header's title ID, $236, that marks a DSi title rather than a Wii or 3DS
/// one.
const DSI_TITLE: u8 = 0x03;
/// The largest $014 a card can have: 128 KiB shifted by 15 is 4 GiB, all a card's 32-bit address
/// reaches.
const LARGEST_CAPACITY: u8 = 15;

/// A DS card header, $000 to $17F, and the DSi header after it on a title made for the DSi.
///
/// ```
/// use rom_id::headers::{HeaderReader, nds::NdsHeader};
///
/// let mut rom = vec![0u8; 0x200];
/// rom[..9].copy_from_slice(b"POKEMON D");
/// rom[0x0C..0x10].copy_from_slice(b"ADAE");
/// rom[0x15C..0x15E].copy_from_slice(&0xCF56u16.to_le_bytes());
/// let crc = NdsHeader::crc16(&rom[..0x15E]);
/// rom[0x15E..0x160].copy_from_slice(&crc.to_le_bytes());
/// let diamond = NdsHeader::read(&rom).unwrap();
/// assert_eq!(diamond.game_code_text().as_deref(), Some("ADAE"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NdsHeader {
    /// $000: the title, upper-case ASCII padded with $00.
    pub title: [u8; 12],
    /// $00C: the game code, four characters: `ADAE`. Zeros on homebrew.
    pub game_code: [u8; 4],
    /// $010: the maker code, two characters: `01` for Nintendo. Zeros on homebrew.
    pub maker: [u8; 2],
    /// $012: the unit code, $00 for a DS, $02 for a DS and a DSi, $03 for a DSi alone.
    pub unit_code: u8,
    /// $013: which encryption seed the card's KEY2 uses, usually $00.
    pub encryption_seed: u8,
    /// $014: the ROM chip's capacity, `128 KiB << n`.
    pub device_capacity: u8,
    /// $015 to $01B: reserved, and $00.
    pub reserved_015: [u8; 7],
    /// $01C: reserved on a DS card, and on a DSi title its flags: a TWL area, modcrypt, and which
    /// key.
    pub dsi_flags: u8,
    /// $01D: on a DS card, the region: $00 for any, $80 for China, $40 for Korea. On a DSi title,
    /// which jumps it permits.
    pub region: u8,
    /// $01E: the ROM version.
    pub version: u8,
    /// $01F: the autostart flags.
    pub autostart: u8,
    /// $020: the ARM9's program.
    pub arm9: NdsBinary,
    /// $030: the ARM7's program.
    pub arm7: NdsBinary,
    /// $040: the file name table.
    pub file_names: NdsTable,
    /// $048: the file allocation table.
    pub file_allocation: NdsTable,
    /// $050: the ARM9's overlay table.
    pub arm9_overlays: NdsTable,
    /// $058: the ARM7's overlay table.
    pub arm7_overlays: NdsTable,
    /// $060: the card control setting for normal commands.
    pub normal_card_control: u32,
    /// $064: the card control setting for KEY1 commands.
    pub key1_card_control: u32,
    /// $068: where the icon and title sit, or 0 for none.
    pub icon_offset: u32,
    /// $06C: the secure area's CRC-16.
    pub secure_area_crc: u16,
    /// $06E: the secure area's delay, in 131 kHz units.
    pub secure_area_delay: u16,
    /// $070: the ARM9's auto-load list hook.
    pub arm9_autoload_hook: u32,
    /// $074: the ARM7's auto-load list hook.
    pub arm7_autoload_hook: u32,
    /// $078: the secure area disable, zero on most cards.
    pub secure_area_disable: [u8; 8],
    /// $080: how much of the ROM the game fills, which tells a trimmed dump from a whole one.
    pub used_rom_size: u32,
    /// $084: the header's own size, $4000.
    pub header_size: u32,
    /// $088: unknown on a DS card, and on a DSi title its ARM9 parameters table's offset.
    pub arm9_parameters: u32,
    /// $08C: reserved on a DS card, and on a DSi title its ARM7 parameters table's offset.
    pub arm7_parameters: u32,
    /// $090: reserved on a DS card, and on a DSi title where its DS area ends, in 512 KiB units.
    pub ntr_region_end: u16,
    /// $092: reserved on a DS card, and on a DSi title where its DSi area starts, in 512 KiB
    /// units.
    pub twl_region_start: u16,
    /// $094: on a NAND card, where the ROM area ends.
    pub nand_rom_end: u16,
    /// $096: on a NAND card, where the writable area starts.
    pub nand_rw_start: u16,
    /// $098 to $0BF: reserved, and $00 but on a homebrew launcher's fast boot.
    pub reserved_098: [u8; 0x28],
    /// $0C0: the logo, the same compressed bitmap as a GBA's.
    pub logo: [u8; 0x9C],
    /// $15C: the logo's CRC-16, $CF56.
    pub logo_crc: u16,
    /// $15E: the CRC-16 of $000 to $15D, which the console checks.
    pub header_crc: u16,
    /// $160: where a debug build's extra ROM sits, or 0.
    pub debug_rom_offset: u32,
    /// $164: the debug ROM's size.
    pub debug_size: u32,
    /// $168: where the debug ROM is loaded.
    pub debug_ram_address: u32,
    /// $16C to $17F: reserved, and $00.
    pub reserved_16c: [u8; 0x14],
    /// $180 to $FFF: the DSi header, where bit 1 of the unit code says the title is made for the
    /// DSi and the file holds one. A header of its own, which a DS never reads, and the bytes
    /// [`to_bytes`](HeaderReader::to_bytes) gives back after the DS header's.
    pub dsi: Option<DsiHeader>,
}

/// One processor's program, as a DS header locates it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NdsBinary {
    /// Where it sits in the ROM.
    pub rom_offset: u32,
    /// Where the processor starts it.
    pub entry_address: u32,
    /// Where it is loaded in RAM.
    pub ram_address: u32,
    /// Its size in bytes.
    pub size: u32,
}

/// A table a DS header locates in the ROM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NdsTable {
    /// Where it sits.
    pub offset: u32,
    /// Its size in bytes.
    pub size: u32,
}

/// A DSi header, $180 to $FFF, which a card made for the DSi and every DSiWare title carries
/// after the DS header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DsiHeader {
    /// $180: the global MBK1 to MBK5 settings, the shared WRAM's slots.
    pub mbk_slots: [u8; 0x14],
    /// $194: MBK6 to MBK8 for the ARM9, its WRAM areas.
    pub mbk_arm9: [u8; 0x0C],
    /// $1A0: MBK6 to MBK8 for the ARM7.
    pub mbk_arm7: [u8; 0x0C],
    /// $1AC: MBK9, which slots are write-protected.
    pub mbk9: [u8; 3],
    /// $1AF: the WRAMCNT setting, usually $03.
    pub wramcnt: u8,
    /// $1B0: the regions the title runs in, a bit each: Japan, the USA, Europe, Australia, China,
    /// Korea. $FFFFFFFF for region-free.
    pub region_flags: u32,
    /// $1B4: access control: which AES keys, and what of the card, NAND and SD card it may use.
    pub access_control: u32,
    /// $1B8: the ARM7's SCFG_EXT7 setting.
    pub scfg_ext7: u32,
    /// $1BC to $1BE: reserved, and $00.
    pub reserved_1bc: [u8; 3],
    /// $1BF: flags: the touchscreen mode, the EULA, a custom icon, the wireless icons.
    pub flags: u8,
    /// $1C0: where the ARM9's DSi program sits in the ROM.
    pub arm9i_rom_offset: u32,
    /// $1C4: reserved, and 0.
    pub reserved_1c4: u32,
    /// $1C8: where the ARM9's DSi program is loaded.
    pub arm9i_ram_address: u32,
    /// $1CC: the ARM9's DSi program's size.
    pub arm9i_size: u32,
    /// $1D0: where the ARM7's DSi program sits in the ROM.
    pub arm7i_rom_offset: u32,
    /// $1D4: where the ARM7's SD and eMMC device list is put in RAM.
    pub device_list_address: u32,
    /// $1D8: where the ARM7's DSi program is loaded.
    pub arm7i_ram_address: u32,
    /// $1DC: the ARM7's DSi program's size.
    pub arm7i_size: u32,
    /// $1E0 to $207: the digests' layout: the DS area's offset and length, the DSi area's, the
    /// sector hash table's and the block hash table's, the sector size, and sectors per block.
    pub digest: [u32; 10],
    /// $208: the icon and title's size.
    pub icon_size: u32,
    /// $20C and $20D: the sizes of the `shared2/0000` and `shared2/0001` files, in 16 KiB units.
    pub shared2_first: [u8; 2],
    /// $20E: the EULA's version.
    pub eula_version: u8,
    /// $20F: whether the title uses the age ratings.
    pub use_ratings: u8,
    /// $210: how much of the ROM the game fills, the DSi area included.
    pub used_rom_size: u32,
    /// $214 to $217: the sizes of the `shared2/0002` to `shared2/0005` files, in 16 KiB units.
    pub shared2_rest: [u8; 4],
    /// $218: the ARM9's DSi parameters table's offset.
    pub arm9i_parameters: u32,
    /// $21C: the ARM7's DSi parameters table's offset.
    pub arm7i_parameters: u32,
    /// $220 to $22F: the two modcrypt areas, each an offset and a size.
    pub modcrypt: [u32; 4],
    /// $230: the title ID: the game code reversed, then the filetype at $234 and $03 at $236.
    pub title_id: u64,
    /// $238: the size of the `public.sav` a DSiWare title keeps, in bytes, 0 for none.
    pub public_sav_size: u32,
    /// $23C: the size of the `private.sav` a DSiWare title keeps, in bytes, 0 for none.
    pub private_sav_size: u32,
    /// $240 to $2EF: reserved, and $00.
    pub reserved_240: [u8; 0xB0],
    /// $2F0: the age ratings, one byte for each rating board.
    pub age_ratings: [u8; 0x10],
    /// $300 to $3B3: nine SHA1-HMACs, of the ARM9, the ARM7, the digest master, the icon and
    /// title, the ARM9's and the ARM7's DSi programs, two reserved, and the ARM9 without its
    /// secure area.
    pub hmacs: [[u8; 0x14]; 9],
    /// $3B4 to $DFF: reserved, and $00.
    pub reserved_3b4: [u8; 0xA4C],
    /// $E00 to $F7F: reserved and unchecked, where a debugger passes arguments.
    pub debug_arguments: [u8; 0x180],
    /// $F80: the RSA-SHA1 signature over $000 to $DFF.
    pub signature: [u8; 0x80],
}

impl HeaderReader for NdsHeader {
    /// Reads the header at the start of a ROM, or of a DSiWare title's file, and the DSi header
    /// after it where the unit code says there is one.
    ///
    /// The logo's CRC has to be $CF56 and the header's own CRC has to match, which is what the
    /// console checks and what the crate's identification requires. The DSi header's title ID has
    /// to carry the $03 at $236 that marks a DSi title, or the DS header is read alone. Its RSA
    /// signature is not checked, which takes Nintendo's key.
    fn read(file: &[u8]) -> Option<Self> {
        NdsHeader::read_from(file)
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut out = Out(Vec::with_capacity(LEN));
        out.bytes(&self.title)
            .bytes(&self.game_code)
            .bytes(&self.maker)
            .bytes(&[self.unit_code, self.encryption_seed, self.device_capacity])
            .bytes(&self.reserved_015)
            .bytes(&[self.dsi_flags, self.region, self.version, self.autostart])
            .binary(self.arm9)
            .binary(self.arm7)
            .table(self.file_names)
            .table(self.file_allocation)
            .table(self.arm9_overlays)
            .table(self.arm7_overlays)
            .u32(self.normal_card_control)
            .u32(self.key1_card_control)
            .u32(self.icon_offset)
            .u16(self.secure_area_crc)
            .u16(self.secure_area_delay)
            .u32(self.arm9_autoload_hook)
            .u32(self.arm7_autoload_hook)
            .bytes(&self.secure_area_disable)
            .u32(self.used_rom_size)
            .u32(self.header_size)
            .u32(self.arm9_parameters)
            .u32(self.arm7_parameters)
            .u16(self.ntr_region_end)
            .u16(self.twl_region_start)
            .u16(self.nand_rom_end)
            .u16(self.nand_rw_start)
            .bytes(&self.reserved_098)
            .bytes(&self.logo)
            .u16(self.logo_crc)
            .u16(self.header_crc)
            .u32(self.debug_rom_offset)
            .u32(self.debug_size)
            .u32(self.debug_ram_address)
            .bytes(&self.reserved_16c);
        if let Some(dsi) = &self.dsi {
            out.bytes(&dsi.to_bytes());
        }
        out.0
    }
}

impl HeaderReader for DsiHeader {
    /// Reads the DSi header out of a ROM, or a DSiWare title's file, as [`NdsHeader`]'s reader
    /// does: where the DS header at $000 reads and has bit 1 of its unit code set.
    fn read(file: &[u8]) -> Option<Self> {
        NdsHeader::read(file)?.dsi
    }

    fn offset(&self) -> u64 {
        LEN as u64
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut out = Out(Vec::with_capacity(DSI_END - LEN));
        out.bytes(&self.mbk_slots)
            .bytes(&self.mbk_arm9)
            .bytes(&self.mbk_arm7)
            .bytes(&self.mbk9)
            .bytes(&[self.wramcnt])
            .u32(self.region_flags)
            .u32(self.access_control)
            .u32(self.scfg_ext7)
            .bytes(&self.reserved_1bc)
            .bytes(&[self.flags])
            .u32(self.arm9i_rom_offset)
            .u32(self.reserved_1c4)
            .u32(self.arm9i_ram_address)
            .u32(self.arm9i_size)
            .u32(self.arm7i_rom_offset)
            .u32(self.device_list_address)
            .u32(self.arm7i_ram_address)
            .u32(self.arm7i_size)
            .u32s(&self.digest)
            .u32(self.icon_size)
            .bytes(&self.shared2_first)
            .bytes(&[self.eula_version, self.use_ratings])
            .u32(self.used_rom_size)
            .bytes(&self.shared2_rest)
            .u32(self.arm9i_parameters)
            .u32(self.arm7i_parameters)
            .u32s(&self.modcrypt)
            .u64(self.title_id)
            .u32(self.public_sav_size)
            .u32(self.private_sav_size)
            .bytes(&self.reserved_240)
            .bytes(&self.age_ratings)
            .bytes(self.hmacs.as_flattened())
            .bytes(&self.reserved_3b4)
            .bytes(&self.debug_arguments)
            .bytes(&self.signature);
        out.0
    }
}

impl NdsHeader {
    /// The card header at the start of `file`, and the DSi header after it where the title has
    /// one, as [`read`](HeaderReader::read) gives them: what the crate's identification reads too.
    pub(crate) fn read_from<S: Source + ?Sized>(file: &S) -> Option<Self> {
        let b: &[u8; LEN] = file.array(0)?;
        let logo_crc = u16::from_le_bytes([b[0x15C], b[0x15D]]);
        let header_crc = u16::from_le_bytes([b[0x15E], b[0x15F]]);
        if logo_crc != LOGO_CRC || crc16(&b[..0x15E]) != header_crc {
            return None;
        }
        let dsi = if b[0x12] & 0x02 == 0 { None } else { DsiHeader::after(file) };
        let mut f = Fields(b);
        Some(NdsHeader {
            title: f.bytes(),
            game_code: f.bytes(),
            maker: f.bytes(),
            unit_code: f.u8(),
            encryption_seed: f.u8(),
            device_capacity: f.u8(),
            reserved_015: f.bytes(),
            dsi_flags: f.u8(),
            region: f.u8(),
            version: f.u8(),
            autostart: f.u8(),
            arm9: f.binary(),
            arm7: f.binary(),
            file_names: f.table(),
            file_allocation: f.table(),
            arm9_overlays: f.table(),
            arm7_overlays: f.table(),
            normal_card_control: f.u32(),
            key1_card_control: f.u32(),
            icon_offset: f.u32(),
            secure_area_crc: f.u16(),
            secure_area_delay: f.u16(),
            arm9_autoload_hook: f.u32(),
            arm7_autoload_hook: f.u32(),
            secure_area_disable: f.bytes(),
            used_rom_size: f.u32(),
            header_size: f.u32(),
            arm9_parameters: f.u32(),
            arm7_parameters: f.u32(),
            ntr_region_end: f.u16(),
            twl_region_start: f.u16(),
            nand_rom_end: f.u16(),
            nand_rw_start: f.u16(),
            reserved_098: f.bytes(),
            logo: f.bytes(),
            logo_crc: f.u16(),
            header_crc: f.u16(),
            debug_rom_offset: f.u32(),
            debug_size: f.u32(),
            debug_ram_address: f.u32(),
            reserved_16c: f.bytes(),
            dsi,
        })
    }

    /// Whether the title ships on a card: the DSi header's filetype where there is one, and
    /// otherwise a card where the unit code is $00 or $02, since DSiWare runs on a DSi alone.
    /// `None` where neither tells.
    #[must_use]
    pub fn on_card(&self) -> Option<bool> {
        match &self.dsi {
            Some(dsi) => dsi.on_card(),
            None => matches!(self.unit_code, 0x00 | 0x02).then_some(true),
        }
    }

    /// The memory a card keeps its saves in, as the nds page gives it: the chip the table in
    /// [`crate::nds`] gives its game code, melonDS's, which the page names, and empty where the
    /// table holds the game with no save memory.
    ///
    /// `None` for a title the console keeps on its NAND, where the table does not hold the game,
    /// and where it gives NAND: melonDS builds a card with 8 MiB of flash as NAND, as the page
    /// says, and its NAND sizes are not the writable area the page asks for. `None` too for a game
    /// whose chip the databases disagree on, Art Academy's `VAAE`, where the table's 1 MiB of
    /// flash is backed by no other source. No chip has a `part`, which would take the chip in
    /// hand, and FRAM is not told from EEPROM, which the table does not do either.
    #[must_use]
    pub fn save(&self) -> Option<Vec<Save>> {
        if self.on_card() == Some(false) {
            return None;
        }
        chip(self)
    }

    /// CRC-16/MODBUS, which both of a DS header's CRCs are: the header's own over $000 to $15D,
    /// and the logo's over $0C0 to $15B.
    #[must_use]
    pub fn crc16(bytes: &[u8]) -> u16 {
        crc16(bytes)
    }

    /// The title as text, without the $00 and spaces that pad it, and `None` where that leaves
    /// nothing or a byte that is not printable ASCII.
    #[must_use]
    pub fn title_text(&self) -> Option<String> {
        ascii(unpadded(&self.title, b"\0 "))
    }

    /// The game code, where it is four capital letters and digits, as a homebrew header's zeros
    /// are not.
    #[must_use]
    pub fn game_code_text(&self) -> Option<String> {
        code(&self.game_code)
    }

    /// The maker code, where it is two capital letters and digits.
    #[must_use]
    pub fn maker_text(&self) -> Option<String> {
        code(&self.maker)
    }

    /// The ROM chip's capacity in bytes, `128 KiB << $014`, and `None` past the 4 GiB a card's
    /// address reaches.
    #[must_use]
    pub fn rom_size_bytes(&self) -> Option<u64> {
        (self.device_capacity <= LARGEST_CAPACITY).then(|| 0x2_0000 << self.device_capacity)
    }
}

impl DsiHeader {
    /// The DSi header at $180 of `file`, where the file holds one and its title ID's byte $236
    /// is the $03 that marks a DSi title. The DS header's reader asks this where its unit code
    /// says the title is made for the DSi.
    fn after<S: Source + ?Sized>(file: &S) -> Option<Self> {
        let b = file.bytes(LEN as u64, DSI_END - LEN)?;
        if b[0x236 - LEN] != DSI_TITLE {
            return None;
        }
        let mut f = Fields(b);
        Some(DsiHeader {
            mbk_slots: f.bytes(),
            mbk_arm9: f.bytes(),
            mbk_arm7: f.bytes(),
            mbk9: f.bytes(),
            wramcnt: f.u8(),
            region_flags: f.u32(),
            access_control: f.u32(),
            scfg_ext7: f.u32(),
            reserved_1bc: f.bytes(),
            flags: f.u8(),
            arm9i_rom_offset: f.u32(),
            reserved_1c4: f.u32(),
            arm9i_ram_address: f.u32(),
            arm9i_size: f.u32(),
            arm7i_rom_offset: f.u32(),
            device_list_address: f.u32(),
            arm7i_ram_address: f.u32(),
            arm7i_size: f.u32(),
            digest: f.u32s(),
            icon_size: f.u32(),
            shared2_first: f.bytes(),
            eula_version: f.u8(),
            use_ratings: f.u8(),
            used_rom_size: f.u32(),
            shared2_rest: f.bytes(),
            arm9i_parameters: f.u32(),
            arm7i_parameters: f.u32(),
            modcrypt: f.u32s(),
            title_id: f.u64(),
            public_sav_size: f.u32(),
            private_sav_size: f.u32(),
            reserved_240: f.bytes(),
            age_ratings: f.bytes(),
            hmacs: std::array::from_fn(|_| f.bytes()),
            reserved_3b4: f.bytes(),
            debug_arguments: f.bytes(),
            signature: f.bytes(),
        })
    }

    /// The title ID's filetype, $234: $00 for a card, $04 for DSiWare, $05, $15 and $17 for the
    /// system's own titles.
    #[must_use]
    pub fn filetype(&self) -> u8 {
        self.title_id.to_le_bytes()[4]
    }

    /// Whether the title ships on a card, by its filetype: `Some(false)` for one the console keeps
    /// on its NAND, DSiWare or the system's own, and `None` for a filetype GBATEK does not list.
    #[must_use]
    pub fn on_card(&self) -> Option<bool> {
        match self.filetype() {
            0x00 => Some(true),
            0x04 | 0x05 | 0x15 | 0x17 => Some(false),
            _ => None,
        }
    }
}

/// CRC-16/MODBUS, which both of a DS header's checks are.
pub(crate) fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0xFFFF, |crc, &byte| {
        (0..8).fold(crc ^ u16::from(byte), |crc, _| if crc & 1 == 0 { crc >> 1 } else { crc >> 1 ^ 0xA001 })
    })
}

/// A header's bytes, taken from the front one field at a time, little-endian.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    /// The next `N` bytes. The reader checks the header's length before it takes any.
    fn bytes<const N: usize>(&mut self) -> [u8; N] {
        let bytes: &'a [u8] = self.0;
        let (field, rest) = bytes.split_first_chunk::<N>().expect("the reader checked the header's length");
        self.0 = rest;
        *field
    }

    fn u8(&mut self) -> u8 {
        self.bytes::<1>()[0]
    }

    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.bytes())
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.bytes())
    }

    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.bytes())
    }

    fn u32s<const N: usize>(&mut self) -> [u32; N] {
        std::array::from_fn(|_| self.u32())
    }

    fn binary(&mut self) -> NdsBinary {
        NdsBinary {
            rom_offset: self.u32(),
            entry_address: self.u32(),
            ram_address: self.u32(),
            size: self.u32(),
        }
    }

    fn table(&mut self) -> NdsTable {
        NdsTable { offset: self.u32(), size: self.u32() }
    }
}

/// A header's bytes, put back one field at a time, little-endian.
struct Out(Vec<u8>);

impl Out {
    fn bytes(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.extend_from_slice(bytes);
        self
    }

    fn u16(&mut self, value: u16) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    fn u32(&mut self, value: u32) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    fn u64(&mut self, value: u64) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    fn u32s(&mut self, values: &[u32]) -> &mut Self {
        values.iter().fold(self, |out, &value| out.u32(value))
    }

    fn binary(&mut self, binary: NdsBinary) -> &mut Self {
        self.u32(binary.rom_offset).u32(binary.entry_address).u32(binary.ram_address).u32(binary.size)
    }

    fn table(&mut self, table: NdsTable) -> &mut Self {
        self.u32(table.offset).u32(table.size)
    }
}

/// The game codes whose chip the page says the databases disagree on, checked before the
/// table, whose rows `games.py` writes. melonDS gives Art Academy's North American release,
/// `VAAE`, 1 MiB of flash, GBATEK gives its European card an 8 MiB chip, and no source backs
/// the 1 MiB, so a size from the table alone would be a guess.
const DISPUTED: [[u8; 4]; 1] = [*b"VAAE"];

/// The chip the table gives the card's game code, or `None` where it cannot be vouched for.
fn chip(header: &NdsHeader) -> Option<Vec<Save>> {
    if DISPUTED.contains(&header.game_code) {
        return None;
    }
    let cartridge = crate::nds::lookup(header.game_code)?;
    let Some(save) = cartridge.save else { return Some(vec![]) };
    match save.kind {
        SaveKind::Eeprom | SaveKind::Flash => Some(vec![Save::new(save.kind, save.size?)]),
        SaveKind::Nand | SaveKind::Sram => None,
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::NdsHeader;
    use crate::headers::values::{memories, slug, slug_set};

    /// The regions $1B0 of the DSi header names, from bit 0.
    const DSI_REGIONS: [&str; 6] = ["japan", "usa", "europe", "australia", "china", "korea"];

    /// The `nds` medium a DS header describes, with the DSi header it holds where the title has
    /// one, keys 8 to 18 as the page defines them.
    ///
    /// `region` comes only where the unit code is $00, as the page says, and `dsi_regions` only
    /// with a DSi header. `infrared` comes with a card whose game code begins with `I`, the letter
    /// GBATEK gives a card with an infrared port.
    ///
    /// Whether the title ships on a card is the DSi header's filetype, and without a DSi header it
    /// is a card where the unit code is $00 or $02, since DSiWare runs on a DSi alone. A title the
    /// console keeps on its NAND has no `save`, and `public_save` and `private_save` where the DSi
    /// header gives them. A card leaves those two out.
    ///
    /// A card's `save` is [`NdsHeader::save`]'s.
    impl From<&NdsHeader> for Medium {
        fn from(header: &NdsHeader) -> Medium {
            let dsi = header.dsi.as_ref();
            let mut medium = Medium::new(slug("nds"));
            if let Some(title) = header.title_text() {
                medium = medium.kind_key(8, title);
            }
            let game_code = header.game_code_text();
            if let Some(game_code) = &game_code {
                medium = medium.kind_key(9, game_code.as_str());
            }
            if let Some(maker) = header.maker_text() {
                medium = medium.kind_key(10, maker);
            }
            medium = medium.kind_key(11, header.version);
            let unit = match header.unit_code {
                0x00 => Some("nds"),
                0x02 => Some("dsi-enhanced"),
                0x03 => Some("dsi-exclusive"),
                _ => None,
            };
            if let Some(unit) = unit {
                medium = medium.kind_key(12, unit);
            }
            let region = match header.region {
                0x00 => Some("any"),
                0x80 => Some("china"),
                0x40 => Some("korea"),
                _ => None,
            };
            if let (0x00, Some(region)) = (header.unit_code, region) {
                medium = medium.kind_key(13, region);
            }
            if let Some(dsi) = dsi {
                let set = DSI_REGIONS.iter().enumerate().filter(|&(bit, _)| dsi.region_flags >> bit & 1 != 0);
                if let Some(regions) = slug_set(set.map(|(_, &region)| region)) {
                    medium = medium.kind_key(14, regions);
                }
            }
            if let Some(rom) = header.rom_size_bytes() {
                medium = medium.kind_key(15, rom);
            }

            let on_card = header.on_card();
            if on_card == Some(true) && game_code.is_some_and(|code| code.starts_with('I')) {
                medium = medium.kind_key(16, true);
            }
            if let (Some(false), Some(dsi)) = (on_card, dsi) {
                if dsi.public_sav_size > 0 {
                    medium = medium.kind_key(17, dsi.public_sav_size);
                }
                if dsi.private_sav_size > 0 {
                    medium = medium.kind_key(18, dsi.private_sav_size);
                }
            }
            medium.save(memories(header.save()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A ROM of `len` bytes with a DS header: this title, game code and unit code, 16 MiB of ROM
    /// chip, and both CRCs.
    fn rom(len: usize, title: &[u8], game_code: &[u8], unit: u8) -> Vec<u8> {
        let mut rom = vec![0u8; len];
        rom[..title.len()].copy_from_slice(title);
        rom[0x0C..0x10].copy_from_slice(game_code);
        rom[0x10..0x12].copy_from_slice(b"01");
        rom[0x12] = unit;
        rom[0x14] = 7;
        rom[0x84..0x88].copy_from_slice(&0x4000u32.to_le_bytes());
        seal(&mut rom);
        rom
    }

    /// Puts the logo's CRC and the header's own in place, once the header's bytes are set.
    fn seal(rom: &mut [u8]) {
        rom[0x15C..0x15E].copy_from_slice(&LOGO_CRC.to_le_bytes());
        let crc = crc16(&rom[..0x15E]);
        rom[0x15E..0x160].copy_from_slice(&crc.to_le_bytes());
    }

    /// Fills in a DSi header: these region flags, the title ID with this filetype, and the
    /// DSiWare save sizes.
    fn dsi(rom: &mut [u8], regions: u32, filetype: u8, public: u32, private: u32) {
        rom[0x1B0..0x1B4].copy_from_slice(&regions.to_le_bytes());
        let reversed = [rom[0x0F], rom[0x0E], rom[0x0D], rom[0x0C]];
        rom[0x230..0x234].copy_from_slice(&reversed);
        rom[0x234..0x238].copy_from_slice(&[filetype, 0, DSI_TITLE, 0]);
        rom[0x238..0x23C].copy_from_slice(&public.to_le_bytes());
        rom[0x23C..0x240].copy_from_slice(&private.to_le_bytes());
    }

    #[test]
    fn a_card_header_reads_its_fields() {
        let mut bytes = rom(0x1000, b"POKEMON D", b"ADAE", 0x00);
        bytes[0x1E] = 1;
        seal(&mut bytes);
        let diamond: NdsHeader = read_back(&bytes);
        assert_eq!(diamond.title_text().as_deref(), Some("POKEMON D"));
        assert_eq!(
            (diamond.game_code_text().as_deref(), diamond.maker_text().as_deref()),
            (Some("ADAE"), Some("01"))
        );
        assert_eq!(
            (diamond.version, diamond.rom_size_bytes(), diamond.header_size),
            (1, Some(16 << 20), 0x4000)
        );
        assert_eq!((diamond.to_bytes().len(), diamond.dsi.as_ref()), (0x180, None));
        // No DSi header on a card for the DS alone, whatever follows the DS header.
        bytes[0x236] = DSI_TITLE;
        assert_eq!(DsiHeader::read(&bytes), None);
    }

    #[test]
    fn a_dsi_header_follows_on_a_title_made_for_the_dsi() {
        let mut bytes = rom(0x4000, b"ART ACADEMY", b"VAAE", 0x02);
        dsi(&mut bytes, 0x02, 0x00, 0, 0);
        let both: NdsHeader = read_back(&bytes);
        assert_eq!(both.to_bytes().len(), 0x1000, "the DS header and the DSi header after it");
        let header: DsiHeader = read_back(&bytes);
        assert_eq!(both.dsi.as_ref(), Some(&header));
        assert_eq!((header.offset(), header.to_bytes().len()), (0x180, 0xE80));
        assert_eq!((header.region_flags, header.filetype(), header.on_card()), (0x02, 0x00, Some(true)));
        assert_eq!(header.title_id, 0x0003_0000_5641_4145, "VAAE reversed, then a card's filetype");

        let mut dsiware = rom(0x1000, b"FLIPNOTE", b"KGUE", 0x03);
        dsi(&mut dsiware, 0x02, 0x04, 0x4000, 0);
        let header: DsiHeader = read_back(&dsiware);
        assert_eq!((header.on_card(), header.public_sav_size), (Some(false), 0x4000));
    }

    #[test]
    fn what_is_not_a_ds_header_is_not_read() {
        let mut bytes = rom(0x1000, b"POKEMON D", b"ADAE", 0x00);
        bytes[0x15E] ^= 1;
        assert_eq!(NdsHeader::read(&bytes), None, "the header's CRC fails");
        let mut bytes = rom(0x1000, b"POKEMON D", b"ADAE", 0x00);
        bytes[0x15C..0x15E].copy_from_slice(&0xCF57u16.to_le_bytes());
        seal_header_only(&mut bytes);
        assert_eq!(NdsHeader::read(&bytes), None, "the logo's CRC is not $CF56");
        assert_eq!(NdsHeader::read(&rom(0x1000, b"A", b"ADAE", 0)[..0x17F]), None, "too short");

        let mut bytes = rom(0x1000, b"ART ACADEMY", b"VAAE", 0x02);
        dsi(&mut bytes, 0x02, 0x00, 0, 0);
        bytes[0x236] = 0x01;
        assert_eq!(DsiHeader::read(&bytes), None, "a title ID that is not a DSi title's");
        assert_eq!(read_back::<NdsHeader>(&bytes).dsi, None, "and the DS header reads alone");
        assert_eq!(DsiHeader::read(&rom(0x0FFF, b"A", b"VAAE", 0x02)), None, "too short");
    }

    /// Puts only the header's CRC in place, whatever the logo's says.
    fn seal_header_only(rom: &mut [u8]) {
        let crc = crc16(&rom[..0x15E]);
        rom[0x15E..0x160].copy_from_slice(&crc.to_le_bytes());
    }

    #[test]
    fn crc16_is_modbus() {
        assert_eq!(NdsHeader::crc16(b"123456789"), 0x4B37);
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<NdsHeader>(1000, |noise: &mut Noise| {
            let len = [0x180, 0x200, 0x1000, 0x4000][usize::from(noise.byte() & 3)];
            let mut file = noise.bytes(len);
            // Half of those long enough with a DSi header behind the DS header.
            if len >= 0x1000 && noise.byte() & 1 == 0 {
                file[0x12] |= 0x02;
                file[0x236] = DSI_TITLE;
            }
            seal(&mut file);
            file
        });
        round_trips::<DsiHeader>(500, |noise: &mut Noise| {
            let mut file = noise.bytes(0x1000);
            file[0x12] |= 0x02;
            file[0x236] = DSI_TITLE;
            seal(&mut file);
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::{Medium, Memory, MemoryType};

        use super::{dsi, rom};
        use crate::headers::nds::NdsHeader;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        /// The medium of the DS header in `rom`, and of the DSi header after it where it reads.
        fn medium(rom: &[u8]) -> Medium {
            let header: NdsHeader = read_back(rom);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn super_mario_64_ds_gives_the_pages_example() {
            let bytes = rom(0x1000, b"SUPERMARIO64", b"ASME", 0x00);
            // The page's example, and the title and ROM size it leaves out.
            let expected = Medium::new(slug("nds"))
                .memory(Memory::new(MemoryType::Eeprom, 8192))
                .kind_key(8, "SUPERMARIO64")
                .kind_key(9, "ASME")
                .kind_key(10, "01")
                .kind_key(11, 0u64)
                .kind_key(12, "nds")
                .kind_key(13, "any")
                .kind_key(15, 16_777_216u64);
            assert_eq!(medium(&bytes), expected);
        }

        #[test]
        fn heartgold_has_an_infrared_port_and_its_flash() {
            let heartgold = medium(&rom(0x1000, b"POKEMON HG", b"IPKE", 0x00));
            assert_eq!(heartgold.kind_keys.get(&16), Some(&true.into()));
            assert_eq!(heartgold.save, Some(vec![Memory::new(MemoryType::Flash, 524_288)]));
            let diamond = medium(&rom(0x1000, b"POKEMON D", b"ADAE", 0x00));
            assert_eq!(diamond.kind_keys.get(&16), None, "no port, no key");
        }

        #[test]
        fn a_dsi_enhanced_card_gives_its_dsi_regions_and_no_ds_region() {
            let mut bytes = rom(0x1000, b"ART ACADEMY", b"VAAV", 0x02);
            dsi(&mut bytes, 0x04, 0x00, 0, 0);
            let art_academy = medium(&bytes);
            assert_eq!(art_academy.kind_keys.get(&12), Some(&"dsi-enhanced".into()));
            assert_eq!(art_academy.kind_keys.get(&13), None, "$01D means something else on a DSi title");
            assert_eq!(art_academy.kind_keys.get(&14), Some(&vec!["europe"].into()));
            // The table gives this release NAND, which is how melonDS builds a card with 8 MiB of
            // flash, so no chip is vouched for.
            assert_eq!(art_academy.save, None);
        }

        #[test]
        fn a_chip_the_databases_disagree_on_is_left_out() {
            // The table gives the North American Art Academy 1 MiB of flash, and no other source
            // backs it, so the medium writes no save.
            assert_eq!(
                crate::nds::cartridge("VAAE").and_then(|card| card.save).map(|save| save.size),
                Some(Some(1_048_576)),
                "what the table says"
            );
            let mut bytes = rom(0x1000, b"ART ACADEMY", b"VAAE", 0x02);
            dsi(&mut bytes, 0x02, 0x00, 0, 0);
            let art_academy = medium(&bytes);
            assert_eq!(art_academy.save, None);
            assert_eq!(art_academy.kind_keys.get(&9), Some(&"VAAE".into()), "the rest is read");
            // A game the table gives 1 MiB of flash that no source disputes keeps it.
            let picross = medium(&rom(0x1000, b"PICROSS 3D", b"C6PE", 0x00));
            assert_eq!(picross.save, Some(vec![Memory::new(MemoryType::Flash, 1_048_576)]));
        }

        #[test]
        fn a_dsiware_title_has_its_save_files_and_no_card() {
            let mut bytes = rom(0x1000, b"FLIPNOTE", b"KGUE", 0x03);
            dsi(&mut bytes, 0xFFFF_FFFF, 0x04, 0x4_0000, 0x4000);
            let expected = Medium::new(slug("nds"))
                .kind_key(8, "FLIPNOTE")
                .kind_key(9, "KGUE")
                .kind_key(10, "01")
                .kind_key(11, 0u64)
                .kind_key(12, "dsi-exclusive")
                .kind_key(14, vec!["australia", "china", "europe", "japan", "korea", "usa"])
                .kind_key(15, 16_777_216u64)
                .kind_key(17, 262_144u64)
                .kind_key(18, 16_384u64);
            assert_eq!(medium(&bytes), expected);
        }

        #[test]
        fn a_dsi_card_needs_its_dsi_header_to_be_known_for_one() {
            let mut bytes = rom(0x1000, b"DSI ONLY", b"DSYE", 0x03);
            dsi(&mut bytes, 0x01, 0x00, 0, 0);
            let card = medium(&bytes);
            assert_eq!(card.save, Some(vec![Memory::new(MemoryType::Eeprom, 512)]));
            assert_eq!(card.kind_keys.get(&17), None, "a card leaves both sizes out");
            // Without its DSi header a DSi-only title could be DSiWare, and the table still names
            // the card's chip.
            let header: NdsHeader = read_back(&bytes);
            let alone = Medium::from(&NdsHeader { dsi: None, ..header });
            conforms(&alone);
            assert_eq!(alone.save, card.save);
            assert_eq!(alone.kind_keys.get(&14), None);
        }

        #[test]
        fn the_table_says_which_games_keep_nothing_and_does_not_hold_homebrew() {
            let nothing = medium(&rom(0x1000, b"NO SAVE", b"A36J", 0x00));
            assert_eq!(nothing.save, Some(vec![]));
            let homebrew = medium(&rom(0x1000, b"HOMEBREW", b"\0\0\0\0", 0x00));
            assert_eq!((homebrew.save, homebrew.kind_keys.get(&9)), (None, None));
            // A NAND card's writable area is not the table's size.
            assert_eq!(medium(&rom(0x1000, b"WARIOWARE", b"UORE", 0x00)).save, None);
        }

        #[test]
        fn the_ds_region_byte_names_china_and_korea() {
            let mut bytes = rom(0x1000, b"CHINESE", b"ADAC", 0x00);
            bytes[0x1D] = 0x80;
            super::seal(&mut bytes);
            assert_eq!(medium(&bytes).kind_keys.get(&13), Some(&"china".into()));
            bytes[0x1D] = 0x20;
            super::seal(&mut bytes);
            assert_eq!(medium(&bytes).kind_keys.get(&13), None, "a value no DS reads");
        }
    }
}
