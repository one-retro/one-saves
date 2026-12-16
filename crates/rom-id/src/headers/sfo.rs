//! PlayStation's `PARAM.SFO`: the table of named values a PSP UMD, a PS3 disc, a Vita application
//! and a PS4 application describe themselves in, and the
//! [`psp`](https://docs.1retro.com/specifications/media/psp/),
//! [`ps3`](https://docs.1retro.com/specifications/media/ps3/),
//! [`psvita`](https://docs.1retro.com/specifications/media/psvita/) and
//! [`ps4`](https://docs.1retro.com/specifications/media/ps4/) media it describes.
//!
//! Sony calls the format PSF. A 20-byte header gives where two tables start. An index follows it,
//! 16 bytes to a value: where its key sits in the key table, how the value is stored, how many
//! bytes it uses, how many its slot holds, and where its slot sits in the data table. The key
//! table holds the keys, each ended by a NUL. The data table holds the values. All of it is
//! little-endian.
//!
//! The file is one of its own inside a disc or a package: `PSP_GAME/PARAM.SFO` on a UMD,
//! `PS3_GAME/PARAM.SFO` on a PS3 disc, and `sce_sys/param.sfo` in a Vita or PS4 application. The
//! caller takes it out. A PS4 package keeps it among its entries that are not encrypted.
//!
//! [psdevwiki](https://www.psdevwiki.com/ps3/PARAM.SFO) is the reference for the layout. The keys
//! each kind reads are the ones its page names, from PPSSPP, RPCS3, Vita3K and shadPS4.

use super::HeaderReader;

/// The four bytes every PSF file opens with: a NUL, then `PSF`.
const MAGIC: &[u8; 4] = b"\0PSF";
/// The header's length, before the index.
const HEADER: usize = 0x14;
/// One index entry's length.
const ENTRY: usize = 0x10;

/// A value stored as UTF-8 with no NUL after it, which Sony calls `utf8-S`.
pub const FORMAT_TEXT_UNENDED: u16 = 0x0004;
/// A value stored as UTF-8 ended by a NUL, which its length counts.
pub const FORMAT_TEXT: u16 = 0x0204;
/// A value stored as a 32-bit integer.
pub const FORMAT_INTEGER: u16 = 0x0404;

/// A `PARAM.SFO`, every byte of it: the header, the index, the two tables and the padding in them.
///
/// The tables are kept as the bytes they are, since an index entry points into them by offset and
/// a slot can be longer than its value. [`text`](Sfo::text) and [`integer`](Sfo::integer) read a
/// value by its key.
///
/// ```
/// use rom_id::headers::{HeaderReader, sfo::{Sfo, SfoKind}};
///
/// // One value, CATEGORY, a UMD game's.
/// let mut file = b"\0PSF\x01\x01\0\0\x24\0\0\0\x30\0\0\0\x01\0\0\0".to_vec();
/// file.extend_from_slice(&[0, 0, 0x04, 0x02, 3, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0]);
/// file.extend_from_slice(b"CATEGORY\0\0\0\0UG\0\0");
/// let sfo = Sfo::read(&file).unwrap();
/// assert_eq!((sfo.text("CATEGORY").as_deref(), sfo.kind()), (Some("UG"), Some(SfoKind::Psp)));
/// assert_eq!(sfo.to_bytes(), file);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sfo {
    /// $04: the format's version, $00000101 for 1.1.
    pub version: u32,
    /// $08: where the key table starts, from the file's start.
    pub key_table_start: u32,
    /// $0C: where the data table starts, from the file's start.
    pub data_table_start: u32,
    /// $14: the index, one entry per value, in the file's order. $10, the number of entries, is
    /// its length.
    pub index: Vec<SfoIndexEntry>,
    /// The bytes between the index and the key table. Sony's tools leave none, and a file another
    /// tool made can have some.
    pub gap: Vec<u8>,
    /// The key table: each key ended by a NUL, and NULs that pad the table to a multiple of 4.
    pub key_table: Vec<u8>,
    /// The data table, to the end of the file: each value in a slot of its own, padded with NULs.
    pub data_table: Vec<u8>,
}

/// One entry of a `PARAM.SFO`'s index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SfoIndexEntry {
    /// Where the key starts, from the key table's start.
    pub key_offset: u16,
    /// How the value is stored: [`FORMAT_TEXT`], [`FORMAT_TEXT_UNENDED`] or [`FORMAT_INTEGER`].
    pub format: u16,
    /// How many bytes of its slot the value uses.
    pub len: u32,
    /// How many bytes its slot holds.
    pub max_len: u32,
    /// Where the slot starts, from the data table's start.
    pub data_offset: u32,
}

/// Which medium a `PARAM.SFO` describes, as its keys tell it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SfoKind {
    /// A PSP UMD: `CATEGORY` is `UG`.
    Psp,
    /// A PlayStation 3 disc: `CATEGORY` is `DG`.
    Ps3,
    /// A Vita application: `CATEGORY` is `gd`, beside `PSP2_SYSTEM_VER`.
    PsVita,
    /// A PlayStation 4 application: `CATEGORY` is `gd`, beside `SYSTEM_VER`.
    Ps4,
}

impl SfoKind {
    /// The medium kind's slug.
    #[must_use]
    pub fn slug(self) -> &'static str {
        match self {
            SfoKind::Psp => "psp",
            SfoKind::Ps3 => "ps3",
            SfoKind::PsVita => "psvita",
            SfoKind::Ps4 => "ps4",
        }
    }
}

impl HeaderReader for Sfo {
    /// Reads a whole `PARAM.SFO`, the data table running to the end of `file`.
    ///
    /// The magic has to be there, the index and the two tables in that order, and every entry's
    /// key and slot inside its table, the key ended by a NUL and the value no longer than its
    /// slot.
    fn read(file: &[u8]) -> Option<Self> {
        if file.get(..4)? != MAGIC || file.len() < HEADER {
            return None;
        }
        let count = usize::try_from(le32(file, 0x10)).ok()?;
        let index_end = count.checked_mul(ENTRY)?.checked_add(HEADER)?;
        let key_table_start = le32(file, 0x08);
        let data_table_start = le32(file, 0x0C);
        let keys = usize::try_from(key_table_start).ok()?;
        let data = usize::try_from(data_table_start).ok()?;
        if index_end > keys || keys > data || data > file.len() {
            return None;
        }
        let sfo = Sfo {
            version: le32(file, 0x04),
            key_table_start,
            data_table_start,
            index: file[HEADER..index_end]
                .as_chunks::<ENTRY>()
                .0
                .iter()
                .map(SfoIndexEntry::from_bytes)
                .collect(),
            gap: file[index_end..keys].to_vec(),
            key_table: file[keys..data].to_vec(),
            data_table: file[data..].to_vec(),
        };
        sfo.index
            .iter()
            .all(|entry| sfo.key_of(entry).is_some() && sfo.value_of(entry).is_some())
            .then_some(sfo)
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(
            HEADER + self.index.len() * ENTRY + self.gap.len() + self.key_table.len() + self.data_table.len(),
        );
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&self.version.to_le_bytes());
        bytes.extend_from_slice(&self.key_table_start.to_le_bytes());
        bytes.extend_from_slice(&self.data_table_start.to_le_bytes());
        let count = u32::try_from(self.index.len()).expect("an index read from a file fits its count");
        bytes.extend_from_slice(&count.to_le_bytes());
        for entry in &self.index {
            bytes.extend_from_slice(&entry.to_bytes());
        }
        bytes.extend_from_slice(&self.gap);
        bytes.extend_from_slice(&self.key_table);
        bytes.extend_from_slice(&self.data_table);
        bytes
    }
}

impl SfoIndexEntry {
    fn from_bytes(b: &[u8; ENTRY]) -> Self {
        SfoIndexEntry {
            key_offset: u16::from_le_bytes([b[0], b[1]]),
            format: u16::from_le_bytes([b[2], b[3]]),
            len: le32(b, 4),
            max_len: le32(b, 8),
            data_offset: le32(b, 12),
        }
    }

    fn to_bytes(self) -> [u8; ENTRY] {
        let mut b = [0u8; ENTRY];
        b[0..2].copy_from_slice(&self.key_offset.to_le_bytes());
        b[2..4].copy_from_slice(&self.format.to_le_bytes());
        b[4..8].copy_from_slice(&self.len.to_le_bytes());
        b[8..12].copy_from_slice(&self.max_len.to_le_bytes());
        b[12..16].copy_from_slice(&self.data_offset.to_le_bytes());
        b
    }
}

impl Sfo {
    /// The keys, in the index's order.
    pub fn keys(&self) -> impl Iterator<Item = &[u8]> {
        self.index.iter().filter_map(|entry| self.key_of(entry))
    }

    /// The first index entry whose key is `key`, and the bytes its value uses.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<(&SfoIndexEntry, &[u8])> {
        let entry = self.index.iter().find(|entry| self.key_of(entry) == Some(key.as_bytes()))?;
        Some((entry, self.value_of(entry)?))
    }

    /// The value under `key` as text: UTF-8 up to its first NUL, and `None` where it is stored as
    /// something else, is not UTF-8, or is empty.
    #[must_use]
    pub fn text(&self, key: &str) -> Option<String> {
        let (entry, value) = self.get(key)?;
        if !matches!(entry.format, FORMAT_TEXT | FORMAT_TEXT_UNENDED) {
            return None;
        }
        let end = value.iter().position(|&byte| byte == 0).unwrap_or(value.len());
        let text = std::str::from_utf8(&value[..end]).ok()?;
        (!text.is_empty()).then(|| text.to_owned())
    }

    /// The value under `key` as an integer, where it is stored as one.
    #[must_use]
    pub fn integer(&self, key: &str) -> Option<u32> {
        let (entry, value) = self.get(key)?;
        (entry.format == FORMAT_INTEGER && value.len() == 4).then(|| le32(value, 0))
    }

    /// Which medium the file describes. `CATEGORY` tells a UMD game, `UG`, from a PS3 disc game,
    /// `DG`. A Vita application and a PS4 application are both `gd`, and the system version key
    /// each requires tells them apart: `PSP2_SYSTEM_VER` on a Vita, `SYSTEM_VER` on a PS4.
    ///
    /// `None` for anything else: a save's `PARAM.SFO`, a patch, a game bought as a download for a
    /// PSP or a PS3, which is no UMD or disc, and a `gd` that has both keys or neither.
    #[must_use]
    pub fn kind(&self) -> Option<SfoKind> {
        match self.text("CATEGORY")?.as_str() {
            "UG" => Some(SfoKind::Psp),
            "DG" => Some(SfoKind::Ps3),
            "gd" => match (self.get("PSP2_SYSTEM_VER").is_some(), self.get("SYSTEM_VER").is_some()) {
                (true, false) => Some(SfoKind::PsVita),
                (false, true) => Some(SfoKind::Ps4),
                _ => None,
            },
            _ => None,
        }
    }

    /// The key an entry points at, without its NUL. `None` where no NUL ends it inside the table.
    fn key_of(&self, entry: &SfoIndexEntry) -> Option<&[u8]> {
        let rest = self.key_table.get(usize::from(entry.key_offset)..)?;
        Some(&rest[..rest.iter().position(|&byte| byte == 0)?])
    }

    /// The bytes an entry's value uses. `None` where its slot runs past the data table, or the
    /// value past its slot.
    fn value_of(&self, entry: &SfoIndexEntry) -> Option<&[u8]> {
        if entry.len > entry.max_len {
            return None;
        }
        let start = usize::try_from(entry.data_offset).ok()?;
        let slot = self.data_table.get(start..start.checked_add(usize::try_from(entry.max_len).ok()?)?)?;
        slot.get(..usize::try_from(entry.len).ok()?)
    }
}

/// A little-endian 32-bit number at `at`.
fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Whether `text` is a product code as Sony's files spell it: four capital letters and five
/// digits, with no hyphen, as in `BLUS30001`. The `ps5` module's conversion uses it too.
#[cfg(feature = "medium")]
pub(crate) fn is_title_id(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 9 && b[..4].iter().all(u8::is_ascii_uppercase) && b[4..].iter().all(u8::is_ascii_digit)
}

/// A system software version from the two binary-coded decimal bytes Sony stores it in, major then
/// minor, as a console shows it: `$03` and `$60` are `3.60`, and `$10` and `$00` are `10.00`.
/// `None` where a nibble is not a decimal digit. The `ps5` module's conversion uses it too.
#[cfg(feature = "medium")]
pub(crate) fn bcd_version(major: u8, minor: u8) -> Option<String> {
    let digits = |byte: u8| (byte >> 4 <= 9 && byte & 0x0F <= 9).then_some((byte >> 4, byte & 0x0F));
    let (major_tens, major_ones) = digits(major)?;
    let (minor_tens, minor_ones) = digits(minor)?;
    Some(format!("{}.{minor_tens}{minor_ones}", major_tens * 10 + major_ones))
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;
    use one_saves::dcbor::CBOR;

    use super::{Sfo, SfoKind, bcd_version, is_title_id};
    use crate::headers::NoMedium;
    use crate::headers::values::{slug, slug_set};

    /// The highest `PARENTAL_LEVEL` a PSP or a PS3 has.
    const HIGHEST_PARENTAL_LEVEL: u32 = 11;

    /// `RESOLUTION`'s bits, as the `ps3` page names them.
    const RESOLUTIONS: [(u32, &str); 6] = [
        (0x01, "480"),
        (0x02, "576"),
        (0x04, "720"),
        (0x08, "1080"),
        (0x10, "480-widescreen"),
        (0x20, "576-widescreen"),
    ];

    /// `SOUND_FORMAT`'s bits, as the `ps3` page names them.
    const SOUND_FORMATS: [(u32, &str); 5] = [
        (0x001, "lpcm-2"),
        (0x004, "lpcm-5-1"),
        (0x010, "lpcm-7-1"),
        (0x100, "dolby-digital"),
        (0x200, "dts"),
    ];

    /// The bits of a PS4's `ATTRIBUTE` that say what a game supports, as the `ps4` page names them.
    const PS4_FEATURES: [(u32, &str); 5] = [
        (1 << 3, "stereoscopic-3d"),
        (1 << 14, "vr"),
        (1 << 23, "pro"),
        (1 << 26, "vr-required"),
        (1 << 29, "hdr"),
    ];

    /// The medium a `PARAM.SFO` describes: `psp`, `ps3`, `psvita` or `ps4`, as
    /// [`Sfo::kind`] tells it from `CATEGORY` and the system version key. The file says which, so
    /// this is a `TryFrom` rather than a conversion from the file and a kind.
    ///
    /// Every key holds the value its page names, as the file holds it, where the file has it and
    /// it fits the page. A product code has to be four letters and five digits, and a parental
    /// level of a PSP or a PS3 at most 11. A disc's number and its set's count are written both or
    /// neither, and only where the number is in the set. None of these media keeps a save or has a
    /// clock. A UMD and a PS3 disc game are discs, so `save` is empty. A Vita or PS4 application
    /// can be a card's, a disc's or a download's, and the file does not say which, so `save` is
    /// left out. `clock` is always absent.
    ///
    /// A PS3 disc's number and its set's count come from a database, not the file, so they are
    /// left out. A Vita's `save_title_id` is written where `INSTALL_DIR_SAVEDATA` names another
    /// game's folder: naming its own says nothing `title_id` does not.
    impl TryFrom<&Sfo> for Medium {
        type Error = NoMedium;

        fn try_from(sfo: &Sfo) -> Result<Medium, NoMedium> {
            let kind = sfo.kind().ok_or(NoMedium(
                "not a UMD game, a PS3 disc game, or a Vita or PS4 application by its CATEGORY",
            ))?;
            let text = |key| sfo.text(key).map(CBOR::from);
            let title_id = |key| sfo.text(key).filter(|id| is_title_id(id)).map(CBOR::from);
            let content_id = || sfo.text("CONTENT_ID").filter(|id| is_content_id(id)).map(CBOR::from);
            let keys: Vec<(u64, Option<CBOR>)> = match kind {
                SfoKind::Psp => {
                    let disc = sfo
                        .integer("DISC_NUMBER")
                        .zip(sfo.integer("DISC_TOTAL"))
                        .filter(|&(number, count)| (1..=count).contains(&number));
                    vec![
                        (8, title_id("DISC_ID")),
                        (9, text("TITLE")),
                        (10, text("DISC_VERSION")),
                        (11, text("APP_VER")),
                        (12, disc.map(|(number, _)| number.into())),
                        (13, disc.map(|(_, count)| count.into())),
                        (14, parental_level(sfo, Some(HIGHEST_PARENTAL_LEVEL))),
                        (
                            15,
                            sfo.text("PSP_SYSTEM_VER").filter(|version| is_firmware(version)).map(CBOR::from),
                        ),
                    ]
                }
                SfoKind::Ps3 => vec![
                    (8, title_id("TITLE_ID")),
                    (9, text("TITLE")),
                    (10, text("VERSION")),
                    (11, text("APP_VER")),
                    (14, parental_level(sfo, Some(HIGHEST_PARENTAL_LEVEL))),
                    (
                        15,
                        sfo.text("PS3_SYSTEM_VER").and_then(|version| ps3_firmware(&version)).map(CBOR::from),
                    ),
                    (16, bits(sfo, "RESOLUTION", &RESOLUTIONS)),
                    (17, bits(sfo, "SOUND_FORMAT", &SOUND_FORMATS)),
                ],
                SfoKind::PsVita => vec![
                    (8, title_id("TITLE_ID")),
                    (9, content_id()),
                    (10, text("TITLE")),
                    (11, text("VERSION")),
                    (12, text("APP_VER")),
                    (13, parental_level(sfo, None)),
                    (14, sfo.integer("PSP2_SYSTEM_VER").and_then(firmware).map(CBOR::from)),
                    // The quota is in KiB, and a key holds a size in bytes.
                    (
                        15,
                        sfo.integer("SAVEDATA_MAX_SIZE")
                            .filter(|&kib| kib > 0)
                            .map(|kib| (u64::from(kib) * 1024).into()),
                    ),
                    (
                        16,
                        title_id("INSTALL_DIR_SAVEDATA")
                            .filter(|id| Some(id) != title_id("TITLE_ID").as_ref()),
                    ),
                ],
                SfoKind::Ps4 => vec![
                    (8, title_id("TITLE_ID")),
                    (9, content_id()),
                    (10, text("TITLE")),
                    (11, text("VERSION")),
                    (12, text("APP_VER")),
                    (13, parental_level(sfo, None)),
                    (14, sfo.integer("SYSTEM_VER").and_then(firmware).map(CBOR::from)),
                    (15, bits(sfo, "ATTRIBUTE", &PS4_FEATURES)),
                ],
            };
            let medium = Medium::new(slug(kind.slug()));
            let on_a_disc = match kind {
                SfoKind::Psp | SfoKind::Ps3 => medium.save(vec![]),
                SfoKind::PsVita | SfoKind::Ps4 => medium,
            };
            Ok(keys
                .into_iter()
                .filter_map(|(key, value)| Some((key, value?)))
                .fold(on_a_disc, |medium, (key, value)| medium.kind_key(key, value)))
        }
    }

    /// `PARENTAL_LEVEL`, where it is no higher than `highest`.
    fn parental_level(sfo: &Sfo, highest: Option<u32>) -> Option<CBOR> {
        let level = sfo.integer("PARENTAL_LEVEL")?;
        highest.is_none_or(|highest| level <= highest).then(|| level.into())
    }

    /// The set of slugs whose bits are set in the integer under `key`, and `None` for none.
    fn bits(sfo: &Sfo, key: &str, names: &[(u32, &'static str)]) -> Option<CBOR> {
        let value = sfo.integer(key)?;
        slug_set(names.iter().filter(|(bit, _)| value & bit != 0).map(|&(_, name)| name))
    }

    /// A Vita's or a PS4's system version, binary-coded decimal in its top two bytes:
    /// `$03600000` is `3.60`.
    fn firmware(version: u32) -> Option<String> {
        let [major, minor, _, _] = version.to_be_bytes();
        bcd_version(major, minor)
    }

    /// A PS3's `PS3_SYSTEM_VER`, two digits, a point and four: `04.4000` is `4.40`.
    fn ps3_firmware(version: &str) -> Option<String> {
        let b = version.as_bytes();
        let shaped = b.len() == 7 && b[2] == b'.' && b[..2].iter().chain(&b[3..]).all(u8::is_ascii_digit);
        shaped.then(|| format!("{}.{}", (b[0] - b'0') * 10 + (b[1] - b'0'), &version[3..5]))
    }

    /// Whether `version` reads as a console shows it: one or two digits, the first not 0 where
    /// there are two, a point, and two digits.
    fn is_firmware(version: &str) -> bool {
        let Some((major, minor)) = version.split_once('.') else { return false };
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
        digits(major)
            && digits(minor)
            && minor.len() == 2
            && (major.len() == 1 || (major.len() == 2 && !major.starts_with('0')))
    }

    /// Whether `id` is a content id: the store region, the publisher, the title id, and a label of
    /// 16, as in `UP9000-PCSE00001_00-EXAMPLE000000000`.
    fn is_content_id(id: &str) -> bool {
        let b = id.as_bytes();
        let digits = |range: std::ops::Range<usize>| b[range].iter().all(u8::is_ascii_digit);
        // ASCII first, so slicing the title id out of the text cannot split a character.
        b.len() == 36
            && id.is_ascii()
            && b[..2].iter().all(u8::is_ascii_uppercase)
            && digits(2..6)
            && b[6] == b'-'
            && is_title_id(&id[7..16])
            && b[16] == b'_'
            && digits(17..19)
            && b[19] == b'-'
            && b[20..].iter().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
    }

    #[cfg(test)]
    mod tests {
        use super::{is_content_id, is_firmware, ps3_firmware};

        #[test]
        fn versions_and_ids_read_as_the_pages_spell_them() {
            assert_eq!(ps3_firmware("04.4000").as_deref(), Some("4.40"));
            assert_eq!(ps3_firmware("10.0000").as_deref(), Some("10.00"));
            assert_eq!(ps3_firmware("4.40"), None);
            assert!(is_firmware("6.60") && is_firmware("10.00"));
            assert!(!is_firmware("06.60") && !is_firmware("6.6") && !is_firmware("6.60a"));
            assert!(is_content_id("UP9000-PCSE00001_00-EXAMPLE000000000"));
            assert!(!is_content_id("UP9000-PCSE00001_00-EXAMPLE00000000"));
            // 36 bytes with a character across the title id's end, which a slice would split.
            assert!(!is_content_id("UP9000-PCSE0000\u{e9}00-EXAMPLE000000000"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A value to put in a built file.
    #[derive(Clone, Copy)]
    pub(super) enum V<'a> {
        Text(&'a str),
        Int(u32),
    }

    /// A `PARAM.SFO` laid out as Sony's tools lay one out: each text in a slot rounded up to 4
    /// bytes, and the key table padded to 4.
    pub(super) fn sfo(values: &[(&str, V<'_>)]) -> Vec<u8> {
        let mut index = Vec::new();
        let mut keys = Vec::new();
        let mut data = Vec::new();
        for &(key, value) in values {
            let (format, bytes) = match value {
                V::Text(text) => (FORMAT_TEXT, [text.as_bytes(), b"\0"].concat()),
                V::Int(n) => (FORMAT_INTEGER, n.to_le_bytes().to_vec()),
            };
            let slot = bytes.len().next_multiple_of(4);
            let entry = SfoIndexEntry {
                key_offset: u16::try_from(keys.len()).unwrap(),
                format,
                len: u32::try_from(bytes.len()).unwrap(),
                max_len: u32::try_from(slot).unwrap(),
                data_offset: u32::try_from(data.len()).unwrap(),
            };
            index.extend_from_slice(&entry.to_bytes());
            keys.extend_from_slice(key.as_bytes());
            keys.push(0);
            data.extend_from_slice(&bytes);
            data.resize(data.len() + slot - bytes.len(), 0);
        }
        keys.resize(keys.len().next_multiple_of(4), 0);
        let key_table = HEADER + index.len();
        let mut file = MAGIC.to_vec();
        file.extend_from_slice(&0x0101u32.to_le_bytes());
        file.extend_from_slice(&u32::try_from(key_table).unwrap().to_le_bytes());
        file.extend_from_slice(&u32::try_from(key_table + keys.len()).unwrap().to_le_bytes());
        file.extend_from_slice(&u32::try_from(values.len()).unwrap().to_le_bytes());
        [file, index, keys, data].concat()
    }

    /// A UMD's `PARAM.SFO`, with the values the `psp` page's example gives.
    pub(super) fn umd() -> Vec<u8> {
        sfo(&[
            ("APP_VER", V::Text("01.00")),
            ("ATTRIBUTE", V::Int(0)),
            ("BOOTABLE", V::Int(1)),
            ("CATEGORY", V::Text("UG")),
            ("DISC_ID", V::Text("ULUS10041")),
            ("DISC_NUMBER", V::Int(1)),
            ("DISC_TOTAL", V::Int(1)),
            ("DISC_VERSION", V::Text("1.00")),
            ("PARENTAL_LEVEL", V::Int(3)),
            ("PSP_SYSTEM_VER", V::Text("2.00")),
            ("REGION", V::Int(0x8000)),
            ("TITLE", V::Text("Example Game")),
        ])
    }

    #[test]
    fn values_read_by_their_keys() {
        let umd: Sfo = read_back(&umd());
        assert_eq!(umd.kind(), Some(SfoKind::Psp));
        assert_eq!(umd.text("DISC_ID").as_deref(), Some("ULUS10041"));
        assert_eq!(umd.integer("REGION"), Some(0x8000));
        // A text is not an integer, nor the other way round.
        assert_eq!((umd.integer("TITLE"), umd.text("REGION")), (None, None));
        assert_eq!(umd.keys().count(), 12);
        assert_eq!(umd.text("NOT_THERE"), None);
    }

    #[test]
    fn padding_in_and_between_the_tables_is_kept() {
        let mut file = umd();
        // Move the tables 8 bytes on, with bytes in the gap, and pad the data table at its end.
        let key_table = usize::try_from(le32(&file, 8)).unwrap();
        file.splice(key_table..key_table, *b"\xAA\xBB\xCC\xDD\xEE\xFF\x00\x11");
        for at in [8, 12] {
            let moved = le32(&file, at) + 8;
            file[at..at + 4].copy_from_slice(&moved.to_le_bytes());
        }
        file.extend_from_slice(&[0; 12]);
        let moved: Sfo = read_back(&file);
        assert_eq!(moved.gap, b"\xAA\xBB\xCC\xDD\xEE\xFF\x00\x11");
        assert_eq!(moved.text("TITLE").as_deref(), Some("Example Game"));
    }

    #[test]
    fn the_category_and_the_system_version_tell_the_kind() {
        let kind = |values: &[(&str, V<'_>)]| read_back::<Sfo>(&sfo(values)).kind();
        assert_eq!(kind(&[("CATEGORY", V::Text("DG"))]), Some(SfoKind::Ps3));
        let vita = [("CATEGORY", V::Text("gd")), ("PSP2_SYSTEM_VER", V::Int(0x0360_0000))];
        assert_eq!(kind(&vita), Some(SfoKind::PsVita));
        let ps4 = [("CATEGORY", V::Text("gd")), ("SYSTEM_VER", V::Int(0x0505_0000))];
        assert_eq!(kind(&ps4), Some(SfoKind::Ps4));
        // A save's, a game from the PlayStation Store, and a gd that says neither system.
        assert_eq!(kind(&[("CATEGORY", V::Text("MS"))]), None);
        assert_eq!(kind(&[("CATEGORY", V::Text("HG"))]), None);
        assert_eq!(kind(&[("CATEGORY", V::Text("gd"))]), None);
    }

    #[test]
    fn what_is_not_a_param_sfo_is_not_read() {
        let file = umd();
        let mut magic = file.clone();
        magic[1] = b'Q';
        assert_eq!(Sfo::read(&magic), None);
        assert_eq!(Sfo::read(&file[..0x13]), None, "too short for a header");
        // The data table cut short, so the last slot runs past it.
        assert_eq!(Sfo::read(&file[..file.len() - 1]), None);
        // A key offset past the key table.
        let mut key = file.clone();
        key[HEADER..HEADER + 2].copy_from_slice(&0x7FFFu16.to_le_bytes());
        assert_eq!(Sfo::read(&key), None);
        // A value longer than its slot.
        let mut value = file;
        value[HEADER + 4..HEADER + 8].copy_from_slice(&64u32.to_le_bytes());
        assert_eq!(Sfo::read(&value), None);
    }

    #[test]
    fn any_param_sfo_read_gives_its_bytes_back() {
        round_trips::<Sfo>(2000, |noise: &mut Noise| {
            let count = usize::from(noise.byte() % 8);
            let gap = usize::from(noise.byte() % 3) * 4;
            let mut keys = Vec::new();
            let mut index = Vec::new();
            let data_len = usize::from(noise.byte()) + 64;
            for _ in 0..count {
                let key_offset = keys.len();
                keys.extend((0..=noise.byte() % 12).map(|_| b'A' + noise.byte() % 26));
                keys.push(0);
                let max_len = u32::from(noise.byte() % 32);
                let entry = SfoIndexEntry {
                    key_offset: u16::try_from(key_offset).unwrap(),
                    format: [FORMAT_TEXT, FORMAT_TEXT_UNENDED, FORMAT_INTEGER, 0x1234]
                        [usize::from(noise.byte() & 3)],
                    len: max_len - u32::from(noise.byte()) % (max_len + 1),
                    max_len,
                    data_offset: u32::from(noise.byte() % 32),
                };
                index.extend_from_slice(&entry.to_bytes());
            }
            // Random padding after the keys, up to a multiple of 4 and sometimes more.
            let padded = keys.len().next_multiple_of(4) + usize::from(noise.byte() % 2) * 4;
            keys.extend(noise.bytes(padded - keys.len()));
            let key_table = HEADER + index.len() + gap;
            let mut file = MAGIC.to_vec();
            file.extend_from_slice(&noise.bytes(4));
            file.extend_from_slice(&u32::try_from(key_table).unwrap().to_le_bytes());
            file.extend_from_slice(&u32::try_from(key_table + keys.len()).unwrap().to_le_bytes());
            file.extend_from_slice(&u32::try_from(count).unwrap().to_le_bytes());
            [file, index, noise.bytes(gap), keys, noise.bytes(data_len)].concat()
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{V, sfo, umd};
        use crate::headers::NoMedium;
        use crate::headers::sfo::Sfo;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(file: &[u8]) -> Medium {
            let sfo: Sfo = read_back(file);
            let medium = Medium::try_from(&sfo).expect("a medium");
            conforms(&medium);
            medium
        }

        #[test]
        fn a_umd_gives_the_pages_example() {
            let expected = Medium::new(slug("psp"))
                .save(vec![])
                .kind_key(8, "ULUS10041")
                .kind_key(9, "Example Game")
                .kind_key(10, "1.00")
                .kind_key(11, "01.00")
                .kind_key(12, 1u64)
                .kind_key(13, 1u64)
                .kind_key(14, 3u64)
                .kind_key(15, "2.00");
            assert_eq!(medium(&umd()), expected);
        }

        #[test]
        fn a_umd_leaves_out_what_does_not_fit_its_page() {
            let file = sfo(&[
                ("CATEGORY", V::Text("UG")),
                ("DISC_ID", V::Text("ULUS-10041")),
                ("DISC_NUMBER", V::Int(2)),
                ("DISC_TOTAL", V::Int(1)),
                ("PARENTAL_LEVEL", V::Int(12)),
                ("PSP_SYSTEM_VER", V::Text("06.60")),
                ("TITLE", V::Text("")),
            ]);
            assert_eq!(medium(&file), Medium::new(slug("psp")).save(vec![]));
        }

        #[test]
        fn a_ps3_disc_gives_the_pages_example() {
            let file = sfo(&[
                ("APP_VER", V::Text("01.00")),
                ("ATTRIBUTE", V::Int(0)),
                ("BOOTABLE", V::Int(1)),
                ("CATEGORY", V::Text("DG")),
                ("LICENSE", V::Text("Some legal text.")),
                ("PARENTAL_LEVEL", V::Int(9)),
                ("PS3_SYSTEM_VER", V::Text("01.0000")),
                // 480, 720 and 1080, and a bit the page does not name.
                ("RESOLUTION", V::Int(0x8D)),
                // Two-channel and 5.1 linear PCM.
                ("SOUND_FORMAT", V::Int(0x005)),
                ("TITLE", V::Text("Example Game")),
                ("TITLE_ID", V::Text("BLUS30001")),
                ("VERSION", V::Text("01.00")),
            ]);
            let expected = Medium::new(slug("ps3"))
                .save(vec![])
                .kind_key(8, "BLUS30001")
                .kind_key(9, "Example Game")
                .kind_key(10, "01.00")
                .kind_key(11, "01.00")
                .kind_key(14, 9u64)
                .kind_key(15, "1.00")
                .kind_key(16, vec!["1080", "480", "720"])
                .kind_key(17, vec!["lpcm-2", "lpcm-5-1"]);
            assert_eq!(medium(&file), expected);
        }

        #[test]
        fn a_vita_game_gives_the_pages_example_and_its_save_folder() {
            let mut values = vec![
                ("APP_VER", V::Text("01.00")),
                ("CATEGORY", V::Text("gd")),
                ("CONTENT_ID", V::Text("UP9000-PCSE00001_00-EXAMPLE000000000")),
                ("PARENTAL_LEVEL", V::Int(5)),
                ("PSP2_DISP_VER", V::Text("03.600")),
                ("PSP2_SYSTEM_VER", V::Int(0x0360_0000)),
                ("SAVEDATA_MAX_SIZE", V::Int(1024)),
                ("STITLE", V::Text("Example")),
                ("TITLE", V::Text("Example Game")),
                ("TITLE_ID", V::Text("PCSE00001")),
                ("VERSION", V::Text("01.00")),
            ];
            let expected = Medium::new(slug("psvita"))
                .kind_key(8, "PCSE00001")
                .kind_key(9, "UP9000-PCSE00001_00-EXAMPLE000000000")
                .kind_key(10, "Example Game")
                .kind_key(11, "01.00")
                .kind_key(12, "01.00")
                .kind_key(13, 5u64)
                .kind_key(14, "3.60")
                .kind_key(15, 1_048_576u64);
            assert_eq!(medium(&sfo(&values)), expected);
            // An edition that keeps its saves in another's folder.
            // One that names its own folder says nothing more.
            values.push(("INSTALL_DIR_SAVEDATA", V::Text("PCSE00001")));
            assert_eq!(medium(&sfo(&values)), expected);
            values.pop();
            values.push(("INSTALL_DIR_SAVEDATA", V::Text("PCSE00002")));
            assert_eq!(medium(&sfo(&values)), expected.kind_key(16, "PCSE00002"));
        }

        #[test]
        fn a_ps4_game_gives_the_pages_example_and_its_features() {
            let mut values = vec![
                ("APP_TYPE", V::Int(1)),
                ("APP_VER", V::Text("01.00")),
                ("ATTRIBUTE", V::Int(0)),
                ("CATEGORY", V::Text("gd")),
                ("CONTENT_ID", V::Text("UP9000-CUSA00068_00-KNACK00000000000")),
                ("PARENTAL_LEVEL", V::Int(3)),
                ("SYSTEM_VER", V::Int(0x0162_0000)),
                ("TITLE", V::Text("Example Game")),
                ("TITLE_ID", V::Text("CUSA00068")),
                ("VERSION", V::Text("01.00")),
            ];
            let expected = Medium::new(slug("ps4"))
                .kind_key(8, "CUSA00068")
                .kind_key(9, "UP9000-CUSA00068_00-KNACK00000000000")
                .kind_key(10, "Example Game")
                .kind_key(11, "01.00")
                .kind_key(12, "01.00")
                .kind_key(13, 3u64)
                .kind_key(14, "1.62");
            assert_eq!(medium(&sfo(&values)), expected);
            // HDR, the Pro and PlayStation VR, beside bits that set how the console treats it.
            values[2] = ("ATTRIBUTE", V::Int((1 << 29) | (1 << 23) | (1 << 14) | 0x3));
            values[6] = ("SYSTEM_VER", V::Int(0x1000_0000));
            let enhanced = medium(&sfo(&values));
            assert_eq!(enhanced.kind_keys.get(&15), Some(&vec!["hdr", "pro", "vr"].into()));
            assert_eq!(enhanced.kind_keys.get(&14), Some(&"10.00".into()));
        }

        #[test]
        fn a_save_or_a_download_is_no_medium() {
            let save = sfo(&[("CATEGORY", V::Text("MS")), ("TITLE", V::Text("Example Game"))]);
            assert!(matches!(Medium::try_from(&read_back::<Sfo>(&save)), Err(NoMedium(_))));
            let download = sfo(&[("CATEGORY", V::Text("HG")), ("TITLE_ID", V::Text("NPUB30001"))]);
            assert!(Medium::try_from(&read_back::<Sfo>(&download)).is_err());
        }
    }
}
