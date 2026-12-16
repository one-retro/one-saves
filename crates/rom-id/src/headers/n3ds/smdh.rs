//! The SMDH, the icon file in a 3DS title's ExeFS: its names, its settings and its icons.

use super::{Fields, Out};
use crate::headers::HeaderReader;

/// The file's length, $0000 to $36BF.
const LEN: usize = 0x36C0;
/// The magic at $0000.
const MAGIC: &[u8; 4] = b"SMDH";

/// A 3DS SMDH, the whole file: $0000 to $36BF.
///
/// The magic at $0000 is always `SMDH`, so it is not kept: [`read`](HeaderReader::read) takes
/// nothing else and [`to_bytes`](HeaderReader::to_bytes) writes it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Smdh {
    /// $0004: the format's version.
    pub version: u16,
    /// $0006: reserved.
    pub reserved_0006: u16,
    /// $0008: the titles, one slot for each language: Japanese, English, French, German, Italian,
    /// Spanish, simplified Chinese, Korean, Dutch, Portuguese, Russian, traditional Chinese, and
    /// four unused.
    pub titles: [SmdhTitle; 16],
    /// $2008: the age ratings, one byte for each rating board.
    pub ratings: [u8; 0x10],
    /// $2018: the region lockout, a bit for each region: Japan, North America, Europe, Australia,
    /// China, Korea, Taiwan. $7FFFFFFF for region-free.
    pub region_lockout: u32,
    /// $201C: the match maker ID.
    pub match_maker_id: u32,
    /// $2020: the match maker bit ID.
    pub match_maker_bit_id: u64,
    /// $2028: the flags: visible, auto-boot, 3D, the EULA, and $1000 for a New 3DS only.
    pub flags: u32,
    /// $202C: the EULA's version, minor then major.
    pub eula_version: u16,
    /// $202E: reserved.
    pub reserved_202e: u16,
    /// $2030: the banner animation's default frame, a 32-bit float's bits.
    pub banner_frame: u32,
    /// $2034: the StreetPass ID.
    pub cec_id: u32,
    /// $2038: reserved.
    pub reserved_2038: u64,
    /// $2040: the small icon, 24 by 24 in RGB565 tiles.
    pub small_icon: [u8; 0x480],
    /// $24C0: the large icon, 48 by 48 in RGB565 tiles.
    pub large_icon: [u8; 0x1200],
}

/// One language's slot of an SMDH's titles, each UTF-16 and ended by a NUL where it is short of
/// its field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmdhTitle {
    /// The short title, 64 code units.
    pub short: [u16; 0x40],
    /// The long title, 128 code units.
    pub long: [u16; 0x80],
    /// The publisher, 64 code units.
    pub publisher: [u16; 0x40],
}

impl HeaderReader for Smdh {
    /// Reads an SMDH: the `icon` file of an NCCH's ExeFS, which the caller takes out of an ExeFS
    /// a tool has already decrypted. It has to open with `SMDH`, which an encrypted one does not.
    fn read(file: &[u8]) -> Option<Self> {
        let b: &[u8; LEN] = file.get(..LEN)?.try_into().ok()?;
        if b[..4] != MAGIC[..] {
            return None;
        }
        let mut f = Fields(&b[4..]);
        Some(Smdh {
            version: f.u16(),
            reserved_0006: f.u16(),
            titles: std::array::from_fn(|_| SmdhTitle {
                short: f.u16s(),
                long: f.u16s(),
                publisher: f.u16s(),
            }),
            ratings: f.bytes(),
            region_lockout: f.u32(),
            match_maker_id: f.u32(),
            match_maker_bit_id: f.u64(),
            flags: f.u32(),
            eula_version: f.u16(),
            reserved_202e: f.u16(),
            banner_frame: f.u32(),
            cec_id: f.u32(),
            reserved_2038: f.u64(),
            small_icon: f.bytes(),
            large_icon: f.bytes(),
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut out = Out(Vec::with_capacity(LEN));
        out.bytes(MAGIC).u16(self.version).u16(self.reserved_0006);
        for title in &self.titles {
            out.u16s(&title.short).u16s(&title.long).u16s(&title.publisher);
        }
        out.bytes(&self.ratings)
            .u32(self.region_lockout)
            .u32(self.match_maker_id)
            .u64(self.match_maker_bit_id)
            .u32(self.flags)
            .u16(self.eula_version)
            .u16(self.reserved_202e)
            .u32(self.banner_frame)
            .u32(self.cec_id)
            .u64(self.reserved_2038)
            .bytes(&self.small_icon)
            .bytes(&self.large_icon);
        out.0
    }
}

impl SmdhTitle {
    /// The short title as text, up to its NUL, and `None` where that leaves nothing or is not
    /// UTF-16.
    #[must_use]
    pub fn short_text(&self) -> Option<String> {
        utf16(&self.short)
    }

    /// The long title as text, as [`short_text`](SmdhTitle::short_text) gives the short one.
    #[must_use]
    pub fn long_text(&self) -> Option<String> {
        utf16(&self.long)
    }

    /// The publisher as text, as [`short_text`](SmdhTitle::short_text) gives the short title.
    #[must_use]
    pub fn publisher_text(&self) -> Option<String> {
        utf16(&self.publisher)
    }
}

/// UTF-16 code units as text, up to the first NUL, which ends a title short of its field. `None`
/// for nothing before it, and for a surrogate without its pair.
fn utf16(units: &[u16]) -> Option<String> {
    let end = units.iter().position(|&unit| unit == 0).unwrap_or(units.len());
    let text = char::decode_utf16(units[..end].iter().copied()).collect::<Result<String, _>>().ok()?;
    (!text.is_empty()).then_some(text)
}
