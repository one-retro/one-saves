//! RPG Maker 2000 and 2003: a game's `RPG_RT.ini`, its database's header and its `RPG_RT.exe`'s
//! PE header, and the [`easyrpg`](https://docs.1retro.com/specifications/media/easyrpg/) medium
//! they describe together.
//!
//! An RPG Maker 2000 or 2003 game is a folder. Three of its files say what the game is, and each
//! has a type here:
//!
//! - [`RpgRtIni`]: `RPG_RT.ini`, whose `[RPG_RT]` section names the game.
//! - [`LcfDatabase`]: `RPG_RT.ldb`, the database, which opens with the signature `LcfDataBase`.
//!   Two of its fields say which editor wrote it.
//! - [`RpgRtExe`]: `RPG_RT.exe`, the engine the game shipped with. Its PE header, and the
//!   resources the header leads to, say which version of the engine it is.
//!
//! [`Sources`] puts what a caller has of the three together, and gives the medium.
//!
//! EasyRPG Player's `exe_reader.cpp` and `player.cpp` are the reference for how the engine is
//! told apart, and liblcf's `fields.csv` for the database's fields. The PE format is Microsoft's
//! [PE Format](https://learn.microsoft.com/en-us/windows/win32/debug/pe-format).

use super::HeaderReader;
use super::values::ascii;

/// What a database opens with: the signature's length, 11, then the signature.
const LDB_SIGNATURE: &[u8; 12] = b"\x0BLcfDataBase";
/// The database's chunk that holds the system settings.
const LDB_SYSTEM: u32 = 0x16;
/// The system settings' field that says which editor wrote the database: 2003 for RPG Maker 2003.
const SYSTEM_LDB_ID: u32 = 0x0A;
/// The database's chunk that holds its version: 1 for one RPG Maker 2000 1.61 converted.
const LDB_VERSION: u32 = 0x1A;
/// The most sections a PE file can have.
const MAX_SECTIONS: usize = 96;
/// How many sections EasyRPG Player looks at.
const SECTIONS_READ: usize = 11;
/// What a resource's name or data offset has set where it points at a directory or a name.
const SUBDIRECTORY: u32 = 0x8000_0000;
/// The resource type of version information.
const RT_VERSION: u32 = 16;
/// What `VS_FIXEDFILEINFO` opens with.
const FIXED_FILE_INFO: [u8; 4] = [0xBD, 0x04, 0xEF, 0xFE];

/// `RPG_RT.ini`: its bytes as they were.
///
/// The file is in the game's code page, which it does not name, so this keeps it as bytes and
/// reads what is ASCII in it.
///
/// ```
/// use rom_id::headers::{HeaderReader, easyrpg::RpgRtIni};
///
/// let ini = RpgRtIni::read(b"[RPG_RT]\r\nGameTitle=Example Game\r\nMapEditMode=1\r\n").unwrap();
/// assert_eq!(ini.title().as_deref(), Some("Example Game"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpgRtIni {
    /// The file, every byte as it was read.
    pub file: Vec<u8>,
}

impl HeaderReader for RpgRtIni {
    /// Reads an `RPG_RT.ini`.
    ///
    /// Every line that is not blank has to be a `[section]`, a `key=value` or a comment starting
    /// `;`, and one section has to be `[RPG_RT]`, in any case, as Windows reads the file.
    fn read(file: &[u8]) -> Option<Self> {
        let mut rpg_rt = false;
        for line in ini_lines(file) {
            match line {
                IniLine::Section(name) => rpg_rt |= name.eq_ignore_ascii_case(b"RPG_RT"),
                IniLine::Entry(..) | IniLine::Blank => {}
                IniLine::Other => return None,
            }
        }
        rpg_rt.then(|| RpgRtIni { file: file.to_vec() })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        self.file.clone()
    }
}

/// `bytes` without the spaces and tabs around them.
fn trim(bytes: &[u8]) -> &[u8] {
    let start = bytes.iter().position(|&b| b != b' ' && b != b'\t').unwrap_or(bytes.len());
    let end = bytes.iter().rposition(|&b| b != b' ' && b != b'\t').map_or(start, |end| end + 1);
    &bytes[start..end]
}

/// A line of an INI file.
enum IniLine<'a> {
    Blank,
    Section(&'a [u8]),
    Entry(&'a [u8], &'a [u8]),
    Other,
}

/// The lines of an INI file, each without its line end and the spaces around it.
fn ini_lines(file: &[u8]) -> impl Iterator<Item = IniLine<'_>> {
    file.split(|&byte| byte == b'\n').map(|line| {
        let line = trim(line.strip_suffix(b"\r").unwrap_or(line));
        if line.is_empty() || line.starts_with(b";") {
            IniLine::Blank
        } else if let Some(name) = line.strip_prefix(b"[").and_then(|rest| rest.strip_suffix(b"]")) {
            IniLine::Section(trim(name))
        } else if let Some(at) = line.iter().position(|&byte| byte == b'=') {
            IniLine::Entry(trim(&line[..at]), trim(&line[at + 1..]))
        } else {
            IniLine::Other
        }
    })
}

impl RpgRtIni {
    /// The value of `key` in `section`, as Windows finds it: the names in any case, the first
    /// section and the first key that match.
    #[must_use]
    pub fn get(&self, section: &str, key: &str) -> Option<&[u8]> {
        let mut inside = false;
        let mut seen = false;
        for line in ini_lines(&self.file) {
            match line {
                IniLine::Section(name) => {
                    if inside {
                        seen = true;
                    }
                    inside = !seen && name.eq_ignore_ascii_case(section.as_bytes());
                }
                IniLine::Entry(name, value) if inside && name.eq_ignore_ascii_case(key.as_bytes()) => {
                    return Some(value);
                }
                _ => {}
            }
        }
        None
    }

    /// `GameTitle` in `[RPG_RT]`, where it is printable ASCII: text in any other code page is not
    /// read, as the file does not name its code page.
    #[must_use]
    pub fn title(&self) -> Option<String> {
        ascii(self.get("RPG_RT", "GameTitle")?)
    }
}

/// The header of `RPG_RT.ldb`, the database: its signature, and two fields of the database
/// beside it.
///
/// The signature is always `LcfDataBase`, so it is not kept: [`read`](HeaderReader::read) takes
/// nothing else and [`to_bytes`](HeaderReader::to_bytes) writes it back. The two fields are not
/// part of the header, and each keeps where it sits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LcfDatabase {
    /// The system settings' `ldb_id`: 2003 for a database RPG Maker 2003 wrote.
    pub ldb_id: Option<LcfInt>,
    /// The database's `version`: 1 for one RPG Maker 2000 1.61 converted.
    pub version: Option<LcfInt>,
}

/// A number in the database, and where it sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LcfInt {
    /// Where its bytes start in the file.
    pub offset: u64,
    /// The number: a variable-length unsigned integer, 7 bits a byte, the high bit set on all
    /// bytes but the last, read as a signed 32-bit number as liblcf reads it.
    pub value: i32,
}

impl HeaderReader for LcfDatabase {
    /// Reads `RPG_RT.ldb`. The fields beside the signature are found by stepping through the
    /// database's chunks, each an id, a length and the data. The system settings are chunks of the
    /// same form. A field past where the chunks stop making sense is `None`.
    fn read(file: &[u8]) -> Option<Self> {
        if !file.starts_with(LDB_SIGNATURE) {
            return None;
        }
        let mut database = LcfDatabase { ldb_id: None, version: None };
        for (id, data) in chunks(file, LDB_SIGNATURE.len()) {
            match id {
                LDB_SYSTEM => {
                    database.ldb_id = chunks(file, data.start)
                        .take_while(|(_, field)| field.end <= data.end)
                        .find(|&(id, _)| id == SYSTEM_LDB_ID)
                        .and_then(|(_, field)| lcf_int(file, field));
                }
                LDB_VERSION => database.version = lcf_int(file, data),
                _ => {}
            }
        }
        Some(database)
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        LDB_SIGNATURE.to_vec()
    }
}

/// A variable-length number at `at` in `file`, and where it ends.
fn ber(file: &[u8], at: usize) -> Option<(u32, usize)> {
    let mut value: u32 = 0;
    for (i, &byte) in file.get(at..)?.iter().take(5).enumerate() {
        value = value.checked_mul(128)? | u32::from(byte & 0x7F);
        if byte & 0x80 == 0 {
            return Some((value, at + i + 1));
        }
    }
    None
}

/// The chunks from `at` on: each its id and where its data is. They stop at an id of 0, which
/// ends a run of chunks, or at the first chunk that does not fit in the file.
fn chunks(file: &[u8], mut at: usize) -> impl Iterator<Item = (u32, std::ops::Range<usize>)> + '_ {
    std::iter::from_fn(move || {
        let (id, after_id) = ber(file, at)?;
        if id == 0 {
            return None;
        }
        let (len, start) = ber(file, after_id)?;
        let end = start.checked_add(usize::try_from(len).ok()?).filter(|&end| end <= file.len())?;
        at = end;
        Some((id, start..end))
    })
}

/// The number that fills `data`.
fn lcf_int(file: &[u8], data: std::ops::Range<usize>) -> Option<LcfInt> {
    let (value, end) = ber(file, data.start)?;
    (end == data.end).then(|| LcfInt { offset: data.start as u64, value: value.cast_signed() })
}

/// `RPG_RT.exe`'s PE header, and what its resources say about the engine.
///
/// The header is the `PE` signature, the COFF header, the optional header and the section table,
/// where the DOS header's `e_lfanew` points. The optional header is kept as bytes: this reads
/// only its magic and where its resources are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpgRtExe {
    /// Where the header starts in the file, the DOS header's `e_lfanew`. Not part of the header.
    pub offset: u64,
    /// The machine the code is for: $014C for x86, $8664 for x86-64.
    pub machine: u16,
    /// How many sections the section table holds.
    pub number_of_sections: u16,
    /// When the linker built the file.
    pub time_date_stamp: u32,
    /// Where the COFF symbol table is, 0 for none.
    pub pointer_to_symbol_table: u32,
    /// How many symbols it holds.
    pub number_of_symbols: u32,
    /// How long the optional header is.
    pub size_of_optional_header: u16,
    /// The file's flags.
    pub characteristics: u16,
    /// The optional header, as bytes: see [`magic`](RpgRtExe::magic) and
    /// [`resource_table`](RpgRtExe::resource_table).
    pub optional_header: Vec<u8>,
    /// The section table.
    pub sections: Vec<PeSection>,
    /// What the resources say. Not part of the header.
    pub resources: RpgRtResources,
}

/// An entry of the section table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeSection {
    /// The section's name, NUL-padded.
    pub name: [u8; 8],
    /// Its size in memory.
    pub virtual_size: u32,
    /// Its address in memory, relative to the image's.
    pub virtual_address: u32,
    /// Its size in the file.
    pub size_of_raw_data: u32,
    /// Where it is in the file.
    pub pointer_to_raw_data: u32,
    /// Where its relocations are.
    pub pointer_to_relocations: u32,
    /// Where its line numbers are.
    pub pointer_to_linenumbers: u32,
    /// How many relocations it has.
    pub number_of_relocations: u16,
    /// How many line numbers it has.
    pub number_of_linenumbers: u16,
    /// Its flags.
    pub characteristics: u32,
}

impl PeSection {
    /// Its size as EasyRPG Player takes it: the larger of the two.
    #[must_use]
    pub fn size(&self) -> u32 {
        self.virtual_size.max(self.size_of_raw_data)
    }
}

/// What `RPG_RT.exe`'s resources say about the engine, as EasyRPG Player reads them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RpgRtResources {
    /// How many logos the `XYZ` resources hold, where the file's only named resource type is
    /// `XYZ`: 3 for RPG Maker 2000 1.0x, 1 for later ones.
    pub logos: Option<u16>,
    /// The product version `VS_FIXEDFILEINFO` gives: four numbers, most significant first.
    pub product_version: Option<[u16; 4]>,
    /// Whether the version information names EasyRPG Player, which is no RPG_RT.
    pub is_easyrpg_player: bool,
    /// The number after `Maniacs, v` in the version information, where it names the Maniac Patch:
    /// a date such as 211231, or 0 where no number follows.
    pub maniac_patch_version: Option<u32>,
}

impl HeaderReader for RpgRtExe {
    /// Reads the PE header of a Windows executable, `RPG_RT.exe`, and the resources it leads to.
    ///
    /// The file has to open with `MZ`, and `e_lfanew` has to point at `PE`, a COFF header, an
    /// optional header of PE32 or PE32+ and a whole section table.
    fn read(file: &[u8]) -> Option<Self> {
        let u16_at = |at: usize| Some(u16::from_le_bytes(file.get(at..at + 2)?.try_into().ok()?));
        let u32_at = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?));
        if !file.starts_with(b"MZ") {
            return None;
        }
        let pe = usize::try_from(u32_at(0x3C)?).ok()?;
        if file.get(pe..pe + 4)? != b"PE\0\0" {
            return None;
        }
        let number_of_sections = u16_at(pe + 6)?;
        let size_of_optional_header = u16_at(pe + 20)?;
        let optional = pe + 24;
        let optional_header = file.get(optional..optional + usize::from(size_of_optional_header))?.to_vec();
        if !matches!(optional_header.get(..2), Some([0x0B, 0x01 | 0x02]))
            || usize::from(number_of_sections) > MAX_SECTIONS
        {
            return None;
        }
        let table = optional + optional_header.len();
        let sections = (0..usize::from(number_of_sections))
            .map(|i| {
                let at = table + i * 40;
                Some(PeSection {
                    name: file.get(at..at + 8)?.try_into().ok()?,
                    virtual_size: u32_at(at + 8)?,
                    virtual_address: u32_at(at + 12)?,
                    size_of_raw_data: u32_at(at + 16)?,
                    pointer_to_raw_data: u32_at(at + 20)?,
                    pointer_to_relocations: u32_at(at + 24)?,
                    pointer_to_linenumbers: u32_at(at + 28)?,
                    number_of_relocations: u16_at(at + 32)?,
                    number_of_linenumbers: u16_at(at + 34)?,
                    characteristics: u32_at(at + 36)?,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let mut exe = RpgRtExe {
            offset: pe as u64,
            machine: u16_at(pe + 4)?,
            number_of_sections,
            time_date_stamp: u32_at(pe + 8)?,
            pointer_to_symbol_table: u32_at(pe + 12)?,
            number_of_symbols: u32_at(pe + 16)?,
            size_of_optional_header,
            characteristics: u16_at(pe + 22)?,
            optional_header,
            sections,
            resources: RpgRtResources::default(),
        };
        exe.resources = Resources::of(&exe, file).map(|resources| resources.read()).unwrap_or_default();
        Some(exe)
    }

    fn offset(&self) -> u64 {
        self.offset
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = b"PE\0\0".to_vec();
        bytes.extend_from_slice(&self.machine.to_le_bytes());
        bytes.extend_from_slice(&self.number_of_sections.to_le_bytes());
        for word in [self.time_date_stamp, self.pointer_to_symbol_table, self.number_of_symbols] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes.extend_from_slice(&self.size_of_optional_header.to_le_bytes());
        bytes.extend_from_slice(&self.characteristics.to_le_bytes());
        bytes.extend_from_slice(&self.optional_header);
        for section in &self.sections {
            bytes.extend_from_slice(&section.name);
            for word in [
                section.virtual_size,
                section.virtual_address,
                section.size_of_raw_data,
                section.pointer_to_raw_data,
                section.pointer_to_relocations,
                section.pointer_to_linenumbers,
            ] {
                bytes.extend_from_slice(&word.to_le_bytes());
            }
            bytes.extend_from_slice(&section.number_of_relocations.to_le_bytes());
            bytes.extend_from_slice(&section.number_of_linenumbers.to_le_bytes());
            bytes.extend_from_slice(&section.characteristics.to_le_bytes());
        }
        bytes
    }
}

/// The engines EasyRPG Player tells apart, by its names for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    /// RPG Maker 2000, 1.00 to 1.10.
    Rpg2k,
    /// RPG Maker 2000, 1.50 to 1.51.
    Rpg2kV150,
    /// RPG Maker 2000, English 1.61.
    Rpg2kE,
    /// RPG Maker 2003, 1.00 to 1.04.
    Rpg2k3,
    /// RPG Maker 2003, 1.05 to 1.09a.
    Rpg2k3V105,
    /// RPG Maker 2003, English 1.12.
    Rpg2k3E,
}

impl Engine {
    /// EasyRPG Player's name for the engine, which the page uses.
    #[must_use]
    pub fn slug(self) -> &'static str {
        match self {
            Engine::Rpg2k => "rpg2k",
            Engine::Rpg2kV150 => "rpg2kv150",
            Engine::Rpg2kE => "rpg2ke",
            Engine::Rpg2k3 => "rpg2k3",
            Engine::Rpg2k3V105 => "rpg2k3v105",
            Engine::Rpg2k3E => "rpg2k3e",
        }
    }
}

impl RpgRtExe {
    /// The optional header's magic: $010B for PE32, $020B for PE32+.
    #[must_use]
    pub fn magic(&self) -> u16 {
        u16::from_le_bytes([self.optional_header[0], self.optional_header[1]])
    }

    /// Where the resources are in memory, from the optional header's data directory: the address,
    /// relative to the image's, and the size. `None` where the header is too short to hold it.
    #[must_use]
    pub fn resource_table(&self) -> Option<(u32, u32)> {
        let at = if self.magic() == 0x010B { 0x60 } else { 0x70 } + 16;
        let word =
            |at: usize| Some(u32::from_le_bytes(self.optional_header.get(at..at + 4)?.try_into().ok()?));
        Some((word(at)?, word(at + 4)?))
    }

    /// The size of the last of the first 11 sections whose name starts with `name`, or 0 where
    /// there is none, as EasyRPG Player takes the sizes of `CODE`, `CHERRY` and `GEEP`.
    fn section_size(&self, name: [u8; 4]) -> u32 {
        self.sections
            .iter()
            .take(SECTIONS_READ)
            .rfind(|section| section.name[..4] == name)
            .map_or(0, PeSection::size)
    }

    /// The engine, as EasyRPG Player's `GetEngineType` tells it from the file. `None` where it
    /// cannot: a machine other than x86 or x86-64, EasyRPG Player itself, or logos and a version
    /// it does not know.
    #[must_use]
    pub fn engine(&self) -> Option<Engine> {
        if self.resources.is_easyrpg_player || !matches!(self.machine, 0x014C | 0x8664) {
            return None;
        }
        let code = self.section_size(*b"CODE");
        let logos = self.resources.logos.unwrap_or(0);
        let Some(version) = self.resources.product_version else {
            return match logos {
                3 => Some(Engine::Rpg2k),
                1 if code >= 0xC7400 => Some(Engine::Rpg2k3V105),
                1 if code > 0xB0000 => Some(Engine::Rpg2k3),
                1 => Some(Engine::Rpg2kV150),
                _ => None,
            };
        };
        // EasyRPG Player compares the low byte of each part.
        let ver = version.map(|part| part & 0xFF);
        match (logos, ver) {
            (0, [1, 1, 2, 1]) if code == 0 && self.section_size(*b"CHER") == 0 => Some(Engine::Rpg2k3E),
            (1, [1, 6, ..]) => Some(Engine::Rpg2kE),
            (1, [1, 0, minor, _]) if minor < 5 => Some(Engine::Rpg2k3),
            (1, [1, 0, ..]) => Some(Engine::Rpg2k3V105),
            (1, [1, 1, ..]) => Some(Engine::Rpg2k3E),
            _ => None,
        }
    }

    /// The Maniac Patch's version, where the file says it is patched with it. The version
    /// information can name the patch. Otherwise EasyRPG Player takes the English RPG Maker 2003
    /// 1.12 for patched where it has no logos, or where it has the patch's sections.
    #[must_use]
    pub fn maniac_patch_version(&self) -> Option<u32> {
        if !matches!(self.machine, 0x014C | 0x8664) {
            return None;
        }
        if let Some(version) = self.resources.maniac_patch_version.filter(|&version| version > 0) {
            return Some(version);
        }
        let ver = self.resources.product_version?.map(|part| part & 0xFF);
        let cherry = self.section_size(*b"CHER");
        let patched = ver == [1, 1, 2, 1]
            && match self.resources.logos.unwrap_or(0) {
                0 => self.section_size(*b"CODE") == 0 && cherry == 0,
                1 => self.section_size(*b"GEEP") > 0 || cherry > 0x1_0000,
                _ => false,
            };
        patched.then_some(1)
    }
}

/// The resources of an executable, where its sections place them.
struct Resources<'a> {
    file: &'a [u8],
    /// Where the resource directory starts in the file.
    base: u32,
    /// Where it starts in memory.
    rva: u32,
}

impl<'a> Resources<'a> {
    /// The resources, as EasyRPG Player finds them: in the first of the first 11 sections whose
    /// memory holds their address.
    fn of(exe: &RpgRtExe, file: &'a [u8]) -> Option<Self> {
        let (rva, _) = exe.resource_table().filter(|&(rva, _)| rva != 0)?;
        let section = exe.sections.iter().take(SECTIONS_READ).find(|section| {
            section.virtual_address <= rva
                && u64::from(section.virtual_address) + u64::from(section.size()) > u64::from(rva)
        })?;
        let base = section.pointer_to_raw_data.checked_add(rva - section.virtual_address)?;
        Some(Resources { file, base, rva })
    }

    fn u16(&self, at: u32) -> Option<u16> {
        let at = usize::try_from(at).ok()?;
        Some(u16::from_le_bytes(self.file.get(at..at + 2)?.try_into().ok()?))
    }

    fn u32(&self, at: u32) -> Option<u32> {
        let at = usize::try_from(at).ok()?;
        Some(u32::from_le_bytes(self.file.get(at..at + 4)?.try_into().ok()?))
    }

    /// Where an offset with its high bit set points, from the directory's start. EasyRPG Player
    /// flips the bit rather than clearing it, so one without the bit points nowhere.
    fn at(&self, offset: u32) -> Option<u32> {
        self.base.checked_add(offset ^ SUBDIRECTORY)
    }

    /// Whether the name at `at` is `name`: a 16-bit length, then UTF-16.
    fn named(&self, at: u32, name: &str) -> bool {
        self.u16(at) == u16::try_from(name.len()).ok()
            && name.bytes().enumerate().all(|(i, byte)| {
                u32::try_from(i).ok().and_then(|i| self.u16(at + 2 + 2 * i)) == Some(u16::from(byte))
            })
    }

    /// The entries of the directory at `at`: each its name or id and its offset.
    fn entries(&self, at: u32, named_only: bool) -> Vec<(u32, u32)> {
        let named = self.u16(at + 0x0C).unwrap_or(0);
        let ids = if named_only { 0 } else { self.u16(at + 0x0E).unwrap_or(0) };
        (0..u32::from(named) + u32::from(ids))
            .map_while(|i| Some((self.u32(at + 0x10 + 8 * i)?, self.u32(at + 0x14 + 8 * i)?)))
            .collect()
    }

    fn read(&self) -> RpgRtResources {
        let mut resources = RpgRtResources { logos: self.logos(), ..RpgRtResources::default() };
        if let Some(info) = self.version_info() {
            if let Some(at) = find(info, &FIXED_FILE_INFO) {
                let part = |at: usize| {
                    info.get(at..at + 4).and_then(|word| word.try_into().ok()).map(u32::from_le_bytes)
                };
                if let (Some(high), Some(low)) = (part(at + 16), part(at + 20)) {
                    let [h0, h1, h2, h3] = high.to_be_bytes();
                    let [l0, l1, l2, l3] = low.to_be_bytes();
                    resources.product_version = Some([
                        u16::from_be_bytes([h0, h1]),
                        u16::from_be_bytes([h2, h3]),
                        u16::from_be_bytes([l0, l1]),
                        u16::from_be_bytes([l2, l3]),
                    ]);
                }
            }
            if let Some(strings) = find(info, &utf16("StringFileInfo")) {
                let strings = &info[strings..];
                if find(strings, &utf16("EasyRPG Player")).is_some() {
                    resources.is_easyrpg_player = true;
                } else if let Some(at) = find(strings, &utf16("Maniacs, v")) {
                    resources.maniac_patch_version = strings.get(at + 20..at + 32).map(|digits| {
                        let text: String =
                            digits.iter().filter(|&&byte| byte != 0).map(|&byte| char::from(byte)).collect();
                        let number: String =
                            text.trim_start().chars().take_while(char::is_ascii_digit).collect();
                        number.parse().unwrap_or(0)
                    });
                }
            }
        }
        resources
    }

    /// How many logos the `XYZ` resources hold, where `XYZ` is the only named type.
    fn logos(&self) -> Option<u16> {
        if self.u16(self.base + 0x0C)? != 1 {
            return None;
        }
        let (name, offset) = *self.entries(self.base, true).first()?;
        (self.named(self.at(name)?, "XYZ")).then(|| self.u16(self.at(offset)? + 0x0C)).flatten()
    }

    /// The bytes of the version information whose id is 1.
    fn version_info(&self) -> Option<&'a [u8]> {
        let (_, versions) = self.entries(self.base, false).into_iter().find(|&(id, _)| id == RT_VERSION)?;
        let versions = self.at(versions)?;
        let (_, mut entry) = self.entries(versions, false).into_iter().find(|&(id, _)| id == 1)?;
        if entry & SUBDIRECTORY != 0 {
            entry = self.base.checked_add(self.u32(self.at(entry)? + 0x14)?)?;
        }
        let start = self.u32(entry)?.checked_sub(self.rva)?.checked_add(self.base)?;
        let len = self.u32(entry + 4)?;
        let start = usize::try_from(start).ok()?;
        self.file.get(start..start.checked_add(usize::try_from(len).ok()?)?)
    }
}

/// `text` in UTF-16, little-endian.
fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// Where `needle` first starts in `haystack`.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}

/// What a caller has of a game's three files, which together describe one medium.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sources<'a> {
    /// `RPG_RT.ini`.
    pub ini: Option<&'a RpgRtIni>,
    /// `RPG_RT.ldb`'s header.
    pub database: Option<&'a LcfDatabase>,
    /// `RPG_RT.exe`'s header.
    pub exe: Option<&'a RpgRtExe>,
}

impl Sources<'_> {
    /// The engine, as EasyRPG Player picks it: from the executable where it can tell, and
    /// otherwise from the database. From the database it can tell only the English RPG Maker 2000
    /// 1.61 for certain: for the others, EasyRPG Player also looks at which files the folder has.
    #[must_use]
    pub fn engine(&self) -> Option<Engine> {
        if let Some(engine) = self.exe.and_then(RpgRtExe::engine) {
            return Some(engine);
        }
        let database = self.database?;
        let rpg2003 = database.ldb_id.is_some_and(|id| id.value == 2003);
        let converted = database.version.is_some_and(|version| version.value >= 1);
        (!rpg2003 && converted).then_some(Engine::Rpg2kE)
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::Sources;
    use crate::headers::values::slug;

    /// The `easyrpg` medium a game's files describe: `title` from `RPG_RT.ini` and `engine` from
    /// [`Sources::engine`].
    ///
    /// `patches` is always left out, as no set these headers give is known to be whole. Common
    /// This and Pic Unlock leave no mark in any of the files. EasyRPG Player finds DynRPG and the
    /// Key Patch by the libraries beside the files. `codepage` is left out too: none of the files
    /// names it, and EasyRPG Player guesses it from the text. A title in a code page other than
    /// ASCII is left out with it.
    impl From<Sources<'_>> for Medium {
        fn from(sources: Sources<'_>) -> Medium {
            let mut medium = Medium::new(slug("easyrpg"));
            if let Some(title) = sources.ini.and_then(super::RpgRtIni::title) {
                medium = medium.kind_key(8, title);
            }
            if let Some(engine) = sources.engine() {
                medium = medium.kind_key(9, engine.slug());
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    const INI: &[u8] = b"; written by the editor\r\n[RPG_RT]\r\nGameTitle = Example Game \r\nMapEditMode=1\r\n\r\n[EasyRPG]\r\nEncoding=932\r\n";

    /// A variable-length number.
    fn ber(mut value: u32) -> Vec<u8> {
        let mut bytes = vec![u8::try_from(value & 0x7F).unwrap()];
        value >>= 7;
        while value > 0 {
            bytes.insert(0, 0x80 | u8::try_from(value & 0x7F).unwrap());
            value >>= 7;
        }
        bytes
    }

    /// A chunk: its id, its length and its data.
    fn chunk(id: u32, data: &[u8]) -> Vec<u8> {
        [ber(id), ber(u32::try_from(data.len()).unwrap()), data.to_vec()].concat()
    }

    /// A database with these fields, between others.
    fn ldb(ldb_id: Option<u32>, version: Option<u32>) -> Vec<u8> {
        let mut system = chunk(0x01, b"\x00");
        if let Some(id) = ldb_id {
            system.extend(chunk(SYSTEM_LDB_ID, &ber(id)));
        }
        system.extend(chunk(0x0B, b"title"));
        system.push(0);
        let mut file = LDB_SIGNATURE.to_vec();
        file.extend(chunk(0x0B, &[1, 2, 3, 0]));
        file.extend(chunk(LDB_SYSTEM, &system));
        if let Some(version) = version {
            file.extend(chunk(LDB_VERSION, &ber(version)));
        }
        file.push(0);
        file
    }

    /// The version information: `VS_FIXEDFILEINFO` with this product version, then strings.
    fn version_info(version: [u16; 4], strings: &str) -> Vec<u8> {
        let mut info = vec![0x5C, 0x03, 0x34, 0x00, 0x00, 0x00];
        info.extend(utf16("VS_VERSION_INFO"));
        info.extend_from_slice(&[0, 0, 0, 0]);
        info.extend_from_slice(&FIXED_FILE_INFO);
        info.extend_from_slice(&0x0001_0000u32.to_le_bytes());
        let pair = |a: u16, b: u16| ((u32::from(a) << 16) | u32::from(b)).to_le_bytes();
        info.extend_from_slice(&pair(version[0], version[1]));
        info.extend_from_slice(&pair(version[2], version[3]));
        info.extend_from_slice(&pair(version[0], version[1]));
        info.extend_from_slice(&pair(version[2], version[3]));
        info.extend_from_slice(&[0; 20]);
        info.extend(utf16("StringFileInfo"));
        info.extend(utf16(strings));
        info
    }

    /// An executable for `machine` with a `CODE` section of `code` bytes, `logos` logos and this
    /// version information, laid out as a linker lays one out.
    fn exe(machine: u16, code: u32, logos: Option<u16>, version: Option<&[u8]>) -> Vec<u8> {
        let mut file = vec![0u8; 0x1400];
        file[..2].copy_from_slice(b"MZ");
        file[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        let put16 = |file: &mut Vec<u8>, at: usize, value: u16| {
            file[at..at + 2].copy_from_slice(&value.to_le_bytes());
        };
        let put32 = |file: &mut Vec<u8>, at: usize, value: u32| {
            file[at..at + 4].copy_from_slice(&value.to_le_bytes());
        };
        file[0x80..0x84].copy_from_slice(b"PE\0\0");
        put16(&mut file, 0x84, machine);
        put16(&mut file, 0x86, 3);
        put32(&mut file, 0x88, 0x2A42_5E19);
        put16(&mut file, 0x94, 0xE0);
        put16(&mut file, 0x96, 0x818E);
        let optional = 0x98;
        put16(&mut file, optional, 0x010B);
        put32(&mut file, optional + 0x70, 0x2000);
        put32(&mut file, optional + 0x74, 0x1000);
        let table = optional + 0xE0;
        let sections: [(&[u8; 8], u32, u32, u32, u32); 3] = [
            (b"CODE\0\0\0\0", code, 0x10_0000, 0, 0),
            (b"DATA\0\0\0\0", 0x1000, 0x1000, 0x200, 0x200),
            (b".rsrc\0\0\0", 0x1000, 0x2000, 0x1000, 0x400),
        ];
        for (i, (name, size, rva, raw_size, raw)) in sections.into_iter().enumerate() {
            let at = table + 40 * i;
            file[at..at + 8].copy_from_slice(name);
            put32(&mut file, at + 8, size);
            put32(&mut file, at + 12, rva);
            put32(&mut file, at + 16, raw_size);
            put32(&mut file, at + 20, raw);
        }
        // The resource directory, at $400 in the file and $2000 in memory.
        let base = 0x400;
        put16(&mut file, base + 0x0C, u16::from(logos.is_some()));
        put16(&mut file, base + 0x0E, u16::from(version.is_some()));
        let mut entry = base + 0x10;
        if let Some(logos) = logos {
            put32(&mut file, entry, SUBDIRECTORY | 0x100);
            put32(&mut file, entry + 4, SUBDIRECTORY | 0x40);
            put16(&mut file, base + 0x40 + 0x0C, logos);
            put16(&mut file, base + 0x100, 3);
            file[base + 0x102..base + 0x108].copy_from_slice(&utf16("XYZ"));
            entry += 8;
        }
        if let Some(info) = version {
            put32(&mut file, entry, RT_VERSION);
            put32(&mut file, entry + 4, SUBDIRECTORY | 0x80);
            put16(&mut file, base + 0x80 + 0x0E, 1);
            put32(&mut file, base + 0x90, 1);
            put32(&mut file, base + 0x94, SUBDIRECTORY | 0xC0);
            put16(&mut file, base + 0xC0 + 0x0E, 1);
            put32(&mut file, base + 0xD0, 0x0411);
            put32(&mut file, base + 0xD4, 0xE0);
            put32(&mut file, base + 0xE0, 0x2200);
            put32(&mut file, base + 0xE4, u32::try_from(info.len()).unwrap());
            file[base + 0x200..base + 0x200 + info.len()].copy_from_slice(info);
        }
        file
    }

    #[test]
    fn the_ini_gives_its_title_as_windows_reads_it() {
        let ini: RpgRtIni = read_back(INI);
        assert_eq!(ini.title().as_deref(), Some("Example Game"));
        assert_eq!(ini.get("easyrpg", "ENCODING"), Some(b"932".as_slice()));
        let japanese: RpgRtIni = read_back(b"[RPG_RT]\r\nGameTitle=\x83T\x83\x93\x83v\x83\x8B\r\n");
        assert_eq!(japanese.title(), None, "a code page the file does not name");
        let twice: RpgRtIni = read_back(b"[RPG_RT]\nGameTitle=First\n[Other]\n[rpg_rt]\nGameTitle=Second\n");
        assert_eq!(twice.title().as_deref(), Some("First"));
    }

    #[test]
    fn the_database_gives_its_two_fields() {
        let database: LcfDatabase = read_back(&ldb(Some(2003), Some(1)));
        assert_eq!(database.ldb_id.map(|id| id.value), Some(2003));
        assert_eq!(database.version.map(|version| version.value), Some(1));
        let file = ldb(Some(2003), Some(1));
        let at = usize::try_from(database.ldb_id.unwrap().offset).unwrap();
        assert_eq!(&file[at..at + 2], &[0x8F, 0x53]);
        let old: LcfDatabase = read_back(&ldb(None, None));
        assert_eq!((old.ldb_id, old.version), (None, None));
        let cut: LcfDatabase = read_back(&ldb(Some(2003), Some(1))[..20]);
        assert_eq!(cut.ldb_id, None, "a chunk cut short");
    }

    #[test]
    fn the_exe_gives_its_header_and_resources() {
        let info = version_info([1, 0, 8, 0], "");
        let exe: RpgRtExe = read_back(&exe(0x014C, 0xC8E00, Some(1), Some(&info)));
        assert_eq!((exe.offset, exe.machine, exe.magic(), exe.sections.len()), (0x80, 0x014C, 0x010B, 3));
        assert_eq!(exe.resource_table(), Some((0x2000, 0x1000)));
        assert_eq!((exe.resources.logos, exe.resources.product_version), (Some(1), Some([1, 0, 8, 0])));
        assert_eq!((exe.engine(), exe.maniac_patch_version()), (Some(Engine::Rpg2k3V105), None));
    }

    #[test]
    fn the_engine_is_told_as_easyrpg_player_tells_it() {
        let engine = |code, logos, version: Option<[u16; 4]>, strings| {
            let info = version.map(|version| version_info(version, strings));
            read_back::<RpgRtExe>(&exe(0x014C, code, logos, info.as_deref())).engine()
        };
        assert_eq!(engine(0x9CC00, Some(3), None, ""), Some(Engine::Rpg2k));
        assert_eq!(engine(0x9CC00, Some(1), None, ""), Some(Engine::Rpg2kV150));
        assert_eq!(engine(0xB2000, Some(1), None, ""), Some(Engine::Rpg2k3));
        assert_eq!(engine(0xC8E00, Some(1), None, ""), Some(Engine::Rpg2k3V105));
        assert_eq!(engine(0x9CC00, Some(1), Some([1, 6, 1, 0]), ""), Some(Engine::Rpg2kE));
        assert_eq!(engine(0xB2000, Some(1), Some([1, 0, 4, 0]), ""), Some(Engine::Rpg2k3));
        assert_eq!(engine(0xC8E00, Some(1), Some([1, 1, 2, 1]), ""), Some(Engine::Rpg2k3E));
        assert_eq!(engine(0, None, Some([1, 1, 2, 1]), ""), Some(Engine::Rpg2k3E));
        assert_eq!(engine(0xC8E00, Some(2), None, ""), None);
        assert_eq!(engine(0xC8E00, Some(1), Some([0, 9, 0, 0]), "EasyRPG Player"), None);
        let arm: RpgRtExe = read_back(&exe(0xAA64, 0xC8E00, Some(3), None));
        assert_eq!(arm.engine(), None, "a machine EasyRPG Player does not read");
    }

    #[test]
    fn the_maniac_patch_is_told_from_the_exe() {
        let info = version_info([1, 1, 2, 1], "Maniacs, v211231");
        let named: RpgRtExe = read_back(&exe(0x014C, 0, None, Some(&info)));
        assert_eq!((named.engine(), named.maniac_patch_version()), (Some(Engine::Rpg2k3E), Some(211_231)));
        let bare = version_info([1, 1, 2, 1], "");
        let unnamed: RpgRtExe = read_back(&exe(0x014C, 0, None, Some(&bare)));
        assert_eq!(unnamed.maniac_patch_version(), Some(1));
        let official: RpgRtExe = read_back(&exe(0x014C, 0xC8E00, Some(1), Some(&bare)));
        assert_eq!(official.maniac_patch_version(), None);
    }

    #[test]
    fn sources_fall_back_on_the_database() {
        let english = read_back::<LcfDatabase>(&ldb(None, Some(1)));
        assert_eq!(Sources { database: Some(&english), ..Sources::default() }.engine(), Some(Engine::Rpg2kE));
        let rpg2003 = read_back::<LcfDatabase>(&ldb(Some(2003), None));
        assert_eq!(Sources { database: Some(&rpg2003), ..Sources::default() }.engine(), None);
        let unknown: RpgRtExe = read_back(&exe(0x014C, 0xC8E00, None, None));
        assert_eq!(
            Sources { database: Some(&english), exe: Some(&unknown), ..Sources::default() }.engine(),
            Some(Engine::Rpg2kE)
        );
    }

    #[test]
    fn what_is_not_these_files_is_not_read() {
        assert_eq!(RpgRtIni::read(b"[Other]\nGameTitle=x\n"), None, "no [RPG_RT]");
        assert_eq!(RpgRtIni::read(b"[RPG_RT]\nnot an entry\n"), None, "a line that is no entry");
        assert_eq!(LcfDatabase::read(b"\x0ALcfMapUnit"), None, "a map");
        let mut not_pe = exe(0x014C, 0, None, None);
        not_pe[0x80] = b'N';
        assert_eq!(RpgRtExe::read(&not_pe), None, "no PE signature");
        let mut rom = exe(0x014C, 0, None, None);
        rom[0x98] = 0x07;
        assert_eq!(RpgRtExe::read(&rom), None, "an optional header of neither PE32 nor PE32+");
        assert_eq!(RpgRtExe::read(&exe(0x014C, 0, None, None)[..0x1E0]), None, "a section table cut short");
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<RpgRtExe>(300, |noise: &mut Noise| {
            let mut file = exe(
                0x014C,
                noise.next().to_le_bytes()[0].into(),
                Some(1),
                Some(&version_info([1, 0, 8, 0], "")),
            );
            for _ in 0..16 {
                let at = 0x84 + usize::from(noise.byte()) * 2;
                if !(0x86..0x88).contains(&at) && !(0x94..0x9A).contains(&at) {
                    file[at] = noise.byte();
                }
            }
            let at = 0x400 + usize::from(noise.byte()) * 4;
            file[at] = noise.byte();
            file
        });
        round_trips::<LcfDatabase>(300, |noise: &mut Noise| {
            let len = usize::from(noise.byte());
            [LDB_SIGNATURE.as_slice(), &noise.bytes(len)].concat()
        });
        round_trips::<RpgRtIni>(300, |noise: &mut Noise| {
            let mut file = b"[RPG_RT]\r\n".to_vec();
            for _ in 0..noise.byte() % 6 {
                let len = noise.byte() % 12;
                file.extend((0..len).map(|_| b'A' + noise.byte() % 26));
                file.push(b'=');
                let len = noise.byte() % 12;
                file.extend(
                    noise.bytes(len.into()).into_iter().filter(|&byte| byte != b'\n' && byte != b'\r'),
                );
                file.extend_from_slice(b"\r\n");
            }
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{INI, exe, ldb, version_info};
        use crate::headers::easyrpg::{LcfDatabase, RpgRtExe, RpgRtIni, Sources};
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        #[test]
        fn the_three_files_together() {
            let ini: RpgRtIni = read_back(INI);
            let database: LcfDatabase = read_back(&ldb(Some(2003), None));
            let exe: RpgRtExe =
                read_back(&exe(0x014C, 0xC8E00, Some(1), Some(&version_info([1, 0, 8, 0], ""))));
            let medium =
                Medium::from(Sources { ini: Some(&ini), database: Some(&database), exe: Some(&exe) });
            conforms(&medium);
            let expected = Medium::new(slug("easyrpg")).kind_key(8, "Example Game").kind_key(9, "rpg2k3v105");
            assert_eq!(medium, expected);
        }

        #[test]
        fn a_title_in_shift_jis_and_an_engine_untold_are_left_out() {
            let ini: RpgRtIni = read_back(b"[RPG_RT]\r\nGameTitle=\x83T\x83\x93\x83v\x83\x8B\r\n");
            let database: LcfDatabase = read_back(&ldb(Some(2003), None));
            let medium = Medium::from(Sources { ini: Some(&ini), database: Some(&database), exe: None });
            conforms(&medium);
            assert_eq!(medium, Medium::new(slug("easyrpg")));
        }
    }
}
