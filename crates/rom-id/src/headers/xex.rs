//! Xbox 360: the headers of `default.xex`, and the
//! [`xbox-360`](https://docs.1retro.com/specifications/media/xbox-360/) medium they describe.
//!
//! An Xbox 360 disc starts its game from `default.xex`. The file opens with its headers, which
//! run to where the executable's data starts: a fixed header of 24 bytes, a directory of optional
//! headers, and the data those point at, the security info among it. The executable's data after
//! them is encrypted, and the headers are not. All of it is big-endian.
//!
//! Each optional header is a key and a value. The key's low byte says what the value is: the
//! header's data itself where it is $00 or $01, and otherwise where the data sits, from the
//! file's start. That data is the low byte times 4 bytes long, or, where the low byte is $FF, as
//! long as its first word says.
//!
//! The file is one of its own on the disc. The caller takes it out.
//!
//! [Xenia's `xex2_info.h`](https://github.com/xenia-project/xenia/blob/master/src/xenia/kernel/util/xex2_info.h)
//! and [idaxex](https://github.com/emoose/idaxex) are the references for the layout. They read a
//! version's bit fields in opposite orders on a little-endian machine: this module follows idaxex,
//! and the `xbox-360` page, which put the major version in the top 4 bits.

use std::fmt;

use super::HeaderReader;

/// The four bytes a retail XEX opens with.
const MAGIC: &[u8; 4] = b"XEX2";
/// The fixed header's length, before the directory.
const FIXED: usize = 0x18;
/// One directory entry's length.
const ENTRY: usize = 8;

/// The execution ID's key.
pub const EXECUTION_ID: u32 = 0x0004_0006;
/// The multidisc media IDs' key: the media IDs of the set's other discs.
pub const MULTIDISC_MEDIA_IDS: u32 = 0x0004_06FF;
/// The alternate title IDs' key.
pub const ALTERNATE_TITLE_IDS: u32 = 0x0004_07FF;

/// Where the security info gives the regions the game plays in.
const SECURITY_REGION: usize = 0x178;

/// The headers of an XEX: the fixed header, the directory of optional headers, and the bytes after
/// them up to the executable's data.
///
/// The bytes after the directory hold the optional headers' data and the security info, which
/// the directory and the fixed header point into by offset. They are kept as they are, and
/// [`optional_header`](XexHeaders::optional_header), [`execution_id`](XexHeaders::execution_id)
/// and [`region`](XexHeaders::region) read them.
///
/// ```
/// use rom_id::headers::{HeaderReader, xex::{XexHeaders, XexOptionalHeader}};
///
/// // Headers of 32 bytes with one optional header, the entry point, held in the directory.
/// let mut xex = b"XEX2\0\0\0\x01\0\0\0\x20\0\0\0\0\0\0\0\0\0\0\0\x01".to_vec();
/// xex.extend_from_slice(&[0x00, 0x01, 0x01, 0x00, 0x82, 0x00, 0x00, 0x00]);
/// let headers = XexHeaders::read(&xex).unwrap();
/// assert_eq!(headers.optional_headers, vec![XexOptionalHeader { key: 0x0001_0100, value: 0x8200_0000 }]);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XexHeaders {
    /// $04: the module's flags: a title, a DLL, a patch.
    pub module_flags: u32,
    /// $08: where the executable's data starts, which is the headers' length.
    pub header_size: u32,
    /// $0C: reserved.
    pub reserved: u32,
    /// $10: where the security info sits, from the file's start.
    pub security_info_offset: u32,
    /// $18: the directory of optional headers, in the file's order. $14, their number, is its
    /// length.
    pub optional_headers: Vec<XexOptionalHeader>,
    /// From the end of the directory to [`header_size`](XexHeaders::header_size): the optional
    /// headers' data, the security info and its page descriptors, and whatever pads them.
    pub data: Vec<u8>,
}

/// One entry of an XEX's directory of optional headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XexOptionalHeader {
    /// Which header it is, with the size of its data in its low byte.
    pub key: u32,
    /// The header's data, where the key's low byte is $00 or $01, and otherwise where the data
    /// sits, from the file's start.
    pub value: u32,
}

/// An optional header's data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XexOptionalValue<'a> {
    /// Held in the directory itself.
    Inline(u32),
    /// Held among the headers' data. For a key whose low byte is $FF, its first word is its
    /// length, and is included.
    Data(&'a [u8]),
}

/// The execution ID, optional header $40006: which title, disc and version this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XexExecutionId {
    /// $00: the media ID, which names this disc.
    pub media_id: u32,
    /// $04: the version, which a title update raises.
    pub version: XexVersion,
    /// $08: the version the disc shipped with.
    pub base_version: XexVersion,
    /// $0C: the title ID, two letters naming the publisher in its high 16 bits.
    pub title_id: u32,
    /// $10: the platform.
    pub platform: u8,
    /// $11: the executable table.
    pub executable_table: u8,
    /// $12: the disc's number.
    pub disc_number: u8,
    /// $13: how many discs the set has.
    pub disc_count: u8,
    /// $14: the savegame ID, whose meaning is not documented.
    pub savegame_id: u32,
}

/// A version as an XEX packs one: a major version in the top 4 bits, a minor in the next 4, a
/// build in the next 16, and a QFE in the low 8. It reads as `2.0.17559.0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XexVersion(pub u32);

impl XexVersion {
    /// The major version.
    #[must_use]
    pub fn major(self) -> u32 {
        self.0 >> 28
    }

    /// The minor version.
    #[must_use]
    pub fn minor(self) -> u32 {
        (self.0 >> 24) & 0x0F
    }

    /// The build.
    #[must_use]
    pub fn build(self) -> u32 {
        (self.0 >> 8) & 0xFFFF
    }

    /// The QFE, a fix to the build.
    #[must_use]
    pub fn qfe(self) -> u32 {
        self.0 & 0xFF
    }
}

impl fmt::Display for XexVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}.{}", self.major(), self.minor(), self.build(), self.qfe())
    }
}

impl HeaderReader for XexHeaders {
    /// Reads the headers at the start of an XEX: the magic has to be there, and the directory has
    /// to fit inside headers that fit inside `file`.
    fn read(file: &[u8]) -> Option<Self> {
        if file.get(..4)? != MAGIC {
            return None;
        }
        let header_size = be32(file, 0x08)?;
        let end = usize::try_from(header_size).ok()?;
        let count = usize::try_from(be32(file, 0x14)?).ok()?;
        let directory_end = count.checked_mul(ENTRY)?.checked_add(FIXED)?;
        if directory_end > end || end > file.len() {
            return None;
        }
        let optional_headers = file[FIXED..directory_end]
            .as_chunks::<ENTRY>()
            .0
            .iter()
            .map(|entry| XexOptionalHeader {
                key: u32::from_be_bytes([entry[0], entry[1], entry[2], entry[3]]),
                value: u32::from_be_bytes([entry[4], entry[5], entry[6], entry[7]]),
            })
            .collect();
        Some(XexHeaders {
            module_flags: be32(file, 0x04)?,
            header_size,
            reserved: be32(file, 0x0C)?,
            security_info_offset: be32(file, 0x10)?,
            optional_headers,
            data: file[directory_end..end].to_vec(),
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(FIXED + self.optional_headers.len() * ENTRY + self.data.len());
        bytes.extend_from_slice(MAGIC);
        let count =
            u32::try_from(self.optional_headers.len()).expect("a directory read from a file fits its count");
        for word in [self.module_flags, self.header_size, self.reserved, self.security_info_offset, count] {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        for header in &self.optional_headers {
            bytes.extend_from_slice(&header.key.to_be_bytes());
            bytes.extend_from_slice(&header.value.to_be_bytes());
        }
        bytes.extend_from_slice(&self.data);
        bytes
    }
}

impl XexHeaders {
    /// The bytes of the headers from `offset`, counted from the file's start, `len` long. `None`
    /// where they are not all in [`data`](XexHeaders::data).
    fn at(&self, offset: u32, len: usize) -> Option<&[u8]> {
        let start = usize::try_from(offset).ok()?.checked_sub(FIXED + self.optional_headers.len() * ENTRY)?;
        self.data.get(start..start.checked_add(len)?)
    }

    /// The data of the first optional header whose key is `key`. `None` where there is none, or
    /// its data does not sit inside the headers.
    #[must_use]
    pub fn optional_header(&self, key: u32) -> Option<XexOptionalValue<'_>> {
        let header = self.optional_headers.iter().find(|header| header.key == key)?;
        Some(match key & 0xFF {
            0x00 | 0x01 => XexOptionalValue::Inline(header.value),
            0xFF => {
                let len = usize::try_from(be32(self.at(header.value, 4)?, 0)?).ok()?;
                XexOptionalValue::Data(self.at(header.value, len.max(4))?)
            }
            words => XexOptionalValue::Data(self.at(header.value, usize::try_from(words).ok()? * 4)?),
        })
    }

    /// The execution ID, optional header $40006.
    #[must_use]
    pub fn execution_id(&self) -> Option<XexExecutionId> {
        let XexOptionalValue::Data(b) = self.optional_header(EXECUTION_ID)? else { return None };
        Some(XexExecutionId {
            media_id: be32(b, 0x00)?,
            version: XexVersion(be32(b, 0x04)?),
            base_version: XexVersion(be32(b, 0x08)?),
            title_id: be32(b, 0x0C)?,
            platform: *b.get(0x10)?,
            executable_table: *b.get(0x11)?,
            disc_number: *b.get(0x12)?,
            disc_count: *b.get(0x13)?,
            savegame_id: be32(b, 0x14)?,
        })
    }

    /// The words of an optional header whose data is a length and a list of words, as the
    /// alternate title IDs and the multidisc media IDs are. `None` where the list is not whole
    /// words.
    #[must_use]
    pub fn words(&self, key: u32) -> Option<Vec<u32>> {
        let XexOptionalValue::Data(data) = self.optional_header(key)? else { return None };
        let list = data.get(4..)?;
        (list.len() % 4 == 0)
            .then(|| list.as_chunks::<4>().0.iter().map(|w| u32::from_be_bytes(*w)).collect())
    }

    /// The regions the game plays in, from the security info: a byte for each of North America,
    /// Japan and the rest of NTSC Asia, the PAL regions, and the rest of the world, from the low.
    #[must_use]
    pub fn region(&self) -> Option<u32> {
        let offset = self.security_info_offset.checked_add(u32::try_from(SECURITY_REGION).ok()?)?;
        be32(self.at(offset, 4)?, 0)
    }
}

/// A big-endian 32-bit number at `at`, where `bytes` reach that far.
fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::{ALTERNATE_TITLE_IDS, MULTIDISC_MEDIA_IDS, XexHeaders};
    use crate::headers::values::{slug, slug_set};

    /// The region's bytes, as the `xbox-360` page names them.
    const REGIONS: [(u32, &str); 4] =
        [(0x0000_00FF, "ntsc-u"), (0x0000_FF00, "ntsc-j"), (0x00FF_0000, "pal"), (0xFF00_0000, "other")];

    /// The `xbox-360` medium an XEX's headers describe, keys 8 to 16 as the page defines them.
    ///
    /// Keys 8 to 13 come from the execution ID, as it holds them, and are left out where the
    /// headers have none. `regions` has a value for each byte of the security info's region with
    /// a bit set. The two lists are the optional headers' words in their order, and are left out
    /// where the header is missing or empty. A disc keeps no save and has no clock, so `save` and
    /// `clock` are absent.
    impl From<&XexHeaders> for Medium {
        fn from(headers: &XexHeaders) -> Medium {
            let mut medium = Medium::new(slug("xbox-360"));
            if let Some(id) = headers.execution_id() {
                medium = medium
                    .kind_key(8, id.title_id)
                    .kind_key(9, id.media_id)
                    .kind_key(10, id.version.to_string())
                    .kind_key(11, id.base_version.to_string())
                    .kind_key(12, id.disc_number)
                    .kind_key(13, id.disc_count);
            }
            if let Some(region) = headers.region() {
                let regions = REGIONS.iter().filter(|(byte, _)| region & byte != 0);
                if let Some(regions) = slug_set(regions.map(|&(_, region)| region)) {
                    medium = medium.kind_key(14, regions);
                }
            }
            for (key, header) in [(15, ALTERNATE_TITLE_IDS), (16, MULTIDISC_MEDIA_IDS)] {
                if let Some(words) = headers.words(header).filter(|words| !words.is_empty()) {
                    medium = medium.kind_key(key, words);
                }
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// Where the built headers put the security info.
    const SECURITY: usize = 0x200;

    /// An XEX's headers: the execution ID, the region, and the two lists where they are given, in
    /// that order after the directory, the security info at $200, and $400 bytes in all.
    pub(super) fn xex(execution_id: Option<[u8; 24]>, region: u32, lists: &[(u32, &[u32])]) -> Vec<u8> {
        let mut directory = Vec::new();
        let mut data = Vec::new();
        let count = 2 + usize::from(execution_id.is_some()) + lists.len();
        let data_at = FIXED + count * ENTRY;
        let mut put = |key: u32, value: u32| {
            directory.extend_from_slice(&key.to_be_bytes());
            directory.extend_from_slice(&value.to_be_bytes());
        };
        // An entry point held in the directory, and a base address too.
        put(0x0001_0100, 0x8200_0000);
        put(0x0001_0201, 0x8200_0000);
        if let Some(id) = execution_id {
            put(EXECUTION_ID, u32::try_from(data_at + data.len()).unwrap());
            data.extend_from_slice(&id);
        }
        for &(key, words) in lists {
            put(key, u32::try_from(data_at + data.len()).unwrap());
            data.extend_from_slice(&u32::try_from(4 + 4 * words.len()).unwrap().to_be_bytes());
            data.extend(words.iter().flat_map(|word| word.to_be_bytes()));
        }
        let mut file = MAGIC.to_vec();
        for word in [1u32, 0x400, 0, u32::try_from(SECURITY).unwrap(), u32::try_from(count).unwrap()] {
            file.extend_from_slice(&word.to_be_bytes());
        }
        file.extend_from_slice(&directory);
        file.extend_from_slice(&data);
        file.resize(SECURITY, 0);
        let mut security = vec![0u8; 0x184];
        security[..4].copy_from_slice(&0x184u32.to_be_bytes());
        security[8..0x108].fill(0xA5);
        security[SECURITY_REGION..SECURITY_REGION + 4].copy_from_slice(&region.to_be_bytes());
        security[0x17C..0x180].copy_from_slice(&0x0000_0004u32.to_be_bytes());
        file.extend_from_slice(&security);
        file.resize(0x400, 0);
        // The executable's data, which the headers end before.
        file.extend_from_slice(&[0xEE; 64]);
        file
    }

    /// An execution ID: this title and media ID, version and base version, disc n of m.
    pub(super) fn execution_id(
        title: u32,
        media: u32,
        version: u32,
        base: u32,
        disc: u8,
        discs: u8,
    ) -> [u8; 24] {
        let mut id = [0u8; 24];
        id[0..4].copy_from_slice(&media.to_be_bytes());
        id[4..8].copy_from_slice(&version.to_be_bytes());
        id[8..12].copy_from_slice(&base.to_be_bytes());
        id[12..16].copy_from_slice(&title.to_be_bytes());
        id[18] = disc;
        id[19] = discs;
        id
    }

    #[test]
    fn the_execution_id_and_the_lists_read_from_their_offsets() {
        let id = execution_id(0x4D53_0802, 0x2A8F_7A41, 0x2044_9700, 0x2044_9700, 1, 2);
        let file = xex(
            Some(id),
            0x00FF_00FF,
            &[(ALTERNATE_TITLE_IDS, &[0x4D53_0801]), (MULTIDISC_MEDIA_IDS, &[7, 8])],
        );
        let headers: XexHeaders = read_back(&file);
        assert_eq!(headers.to_bytes().len(), 0x400, "the headers end where the executable starts");
        let read = headers.execution_id().unwrap();
        assert_eq!(
            (read.title_id, read.media_id, read.disc_number, read.disc_count),
            (0x4D53_0802, 0x2A8F_7A41, 1, 2)
        );
        assert_eq!(read.version.to_string(), "2.0.17559.0");
        assert_eq!(headers.words(ALTERNATE_TITLE_IDS), Some(vec![0x4D53_0801]));
        assert_eq!(headers.words(MULTIDISC_MEDIA_IDS), Some(vec![7, 8]));
        assert_eq!(headers.region(), Some(0x00FF_00FF));
        assert_eq!(headers.optional_header(0x0001_0100), Some(XexOptionalValue::Inline(0x8200_0000)));
    }

    #[test]
    fn a_version_packs_four_numbers() {
        let version = XexVersion(0x1F12_34AB);
        assert_eq!((version.major(), version.minor(), version.build(), version.qfe()), (1, 15, 0x1234, 0xAB));
        assert_eq!(version.to_string(), "1.15.4660.171");
    }

    #[test]
    fn what_is_not_xex_headers_is_not_read() {
        let file = xex(None, 0xFFFF_FFFF, &[]);
        let mut magic = file.clone();
        magic[3] = b'1';
        assert_eq!(XexHeaders::read(&magic), None);
        // Headers longer than the file, and a directory longer than the headers.
        assert_eq!(XexHeaders::read(&file[..0x3FF]), None);
        let mut directory = file.clone();
        directory[0x14..0x18].copy_from_slice(&0x100u32.to_be_bytes());
        assert_eq!(XexHeaders::read(&directory), None);
        // An optional header that points outside the headers reads as none.
        let mut outside = file;
        outside[0x1C..0x20].copy_from_slice(&0x8000u32.to_be_bytes());
        outside[0x18..0x1C].copy_from_slice(&EXECUTION_ID.to_be_bytes());
        assert_eq!(read_back::<XexHeaders>(&outside).execution_id(), None);
    }

    #[test]
    fn any_xex_headers_read_give_their_bytes_back() {
        round_trips::<XexHeaders>(1000, |noise: &mut Noise| {
            let count = usize::from(noise.byte() % 16);
            let size = FIXED + count * ENTRY + usize::from(noise.byte()) * 4;
            let len = size + usize::from(noise.byte());
            let mut file = noise.bytes(len);
            file[..4].copy_from_slice(MAGIC);
            file[0x08..0x0C].copy_from_slice(&u32::try_from(size).unwrap().to_be_bytes());
            file[0x14..0x18].copy_from_slice(&u32::try_from(count).unwrap().to_be_bytes());
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{execution_id, xex};
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;
        use crate::headers::xex::{ALTERNATE_TITLE_IDS, MULTIDISC_MEDIA_IDS, XexHeaders};

        fn medium(file: &[u8]) -> Medium {
            let headers: XexHeaders = read_back(file);
            let medium = Medium::from(&headers);
            conforms(&medium);
            medium
        }

        #[test]
        fn a_region_free_disc_gives_the_pages_example() {
            let id = execution_id(1_297_287_170, 714_017_857, 0x2044_9700, 0x2044_9700, 1, 1);
            let expected = Medium::new(slug("xbox-360"))
                .kind_key(8, 1_297_287_170u64)
                .kind_key(9, 714_017_857u64)
                .kind_key(10, "2.0.17559.0")
                .kind_key(11, "2.0.17559.0")
                .kind_key(12, 1u64)
                .kind_key(13, 1u64)
                .kind_key(14, vec!["ntsc-j", "ntsc-u", "other", "pal"]);
            assert_eq!(medium(&xex(Some(id), 0xFFFF_FFFF, &[])), expected);
        }

        #[test]
        fn a_set_names_its_other_discs_and_its_alternate_titles() {
            let id = execution_id(0x4D53_0802, 0x1111_1111, 0x2044_9701, 0x2044_9700, 2, 2);
            let lists: &[(u32, &[u32])] =
                &[(ALTERNATE_TITLE_IDS, &[0x4D53_0801, 0x4D53_0803]), (MULTIDISC_MEDIA_IDS, &[0x2222_2222])];
            // Japan alone, a bit within the NTSC-J byte, and Australia, a bit within PAL's.
            let set = medium(&xex(Some(id), 0x0001_0100, lists));
            assert_eq!(set.kind_keys.get(&10), Some(&"2.0.17559.1".into()));
            assert_eq!(set.kind_keys.get(&14), Some(&vec!["ntsc-j", "pal"].into()));
            assert_eq!(set.kind_keys.get(&15), Some(&vec![0x4D53_0801u32, 0x4D53_0803].into()));
            assert_eq!(set.kind_keys.get(&16), Some(&vec![0x2222_2222u32].into()));
        }

        #[test]
        fn headers_without_an_execution_id_or_a_region_give_little() {
            assert_eq!(medium(&xex(None, 0, &[(MULTIDISC_MEDIA_IDS, &[])])), Medium::new(slug("xbox-360")));
        }
    }
}
