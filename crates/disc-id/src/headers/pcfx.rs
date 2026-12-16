//! PC-FX: the boot header at the start of the disc's data track, and the
//! [`pcfx`](https://docs.1retro.com/specifications/media/pcfx/) medium it describes.
//!
//! A PC-FX disc opens its data track with a signature and a copyright notice in its first sector,
//! and the game's title, its load parameters, its maker and its date in the second. The numbers
//! are little-endian, as the V810 reads them. The input is the data track's user data from its
//! first sector, and the header is its first $880 bytes.
//!
//! Aaru's `PCFX.cs` lays out every field. Some PC-FX discs carry a PC Engine CD's header instead,
//! which this does not read.

use super::HeaderReader;
use super::values::{date, shift_jis, unpadded, until_nul};

/// The signature a PC-FX disc's data track opens with.
const SIGNATURE: &[u8; 16] = b"PC-FX:Hu_CD-ROM ";
/// The header's length: the first sector, and $80 bytes of the second.
const LEN: usize = 0x880;

/// A PC-FX disc's boot header, $000 to $87F of its data track.
///
/// Bytes $000 to $00F are always the signature, `PC-FX:Hu_CD-ROM `, so they are not kept:
/// [`read`](HeaderReader::read) takes nothing else and [`to_bytes`](HeaderReader::to_bytes)
/// writes them back.
///
/// ```
/// use disc_id::headers::{HeaderReader, pcfx::PcfxBootHeader};
///
/// let mut track = vec![0u8; 4096];
/// track[..16].copy_from_slice(b"PC-FX:Hu_CD-ROM ");
/// track[0x878..0x880].copy_from_slice(b"19951223");
/// let header = PcfxBootHeader::read(&track).unwrap();
/// assert_eq!(header.date_text().as_deref(), Some("1995-12-23"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PcfxBootHeader {
    /// $010: the copyright notice.
    pub copyright: Box<[u8; 0xE0]>,
    /// $0F0 to $7FF: not documented.
    pub unknown: Box<[u8; 0x710]>,
    /// $800: the game's title, Shift JIS ending at a NUL.
    pub title: [u8; 0x20],
    /// $820: the sector the program loads from.
    pub load_offset: u32,
    /// $824: how many sectors it loads.
    pub load_count: u32,
    /// $828: where in memory it loads.
    pub load_address: u32,
    /// $82C: where it starts running.
    pub entry_point: u32,
    /// $830: the maker ID, four bytes whose form no source gives.
    pub maker_id: [u8; 4],
    /// $834: the maker's name, Shift JIS ending at a NUL.
    pub maker_name: [u8; 60],
    /// $870: the volume number.
    pub volume_number: u32,
    /// $874: the version, two bytes whose order the sources disagree on.
    pub version: [u8; 2],
    /// $876: the country code, whose values are not documented.
    pub country: u16,
    /// $878: the date, `YYYYMMDD`.
    pub date: [u8; 8],
}

impl HeaderReader for PcfxBootHeader {
    /// Reads the boot header at the start of the data track's user data. It has to open with the
    /// signature.
    fn read(file: &[u8]) -> Option<Self> {
        let b = file.get(..LEN)?;
        if b[..0x10] != SIGNATURE[..] {
            return None;
        }
        let le = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        Some(PcfxBootHeader {
            copyright: Box::new(b[0x10..0xF0].try_into().ok()?),
            unknown: Box::new(b[0xF0..0x800].try_into().ok()?),
            title: b[0x800..0x820].try_into().ok()?,
            load_offset: le(0x820),
            load_count: le(0x824),
            load_address: le(0x828),
            entry_point: le(0x82C),
            maker_id: b[0x830..0x834].try_into().ok()?,
            maker_name: b[0x834..0x870].try_into().ok()?,
            volume_number: le(0x870),
            version: b[0x874..0x876].try_into().ok()?,
            country: u16::from_le_bytes([b[0x876], b[0x877]]),
            date: b[0x878..0x880].try_into().ok()?,
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(SIGNATURE);
        bytes.extend_from_slice(&self.copyright[..]);
        bytes.extend_from_slice(&self.unknown[..]);
        bytes.extend_from_slice(&self.title);
        for word in [self.load_offset, self.load_count, self.load_address, self.entry_point] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes.extend_from_slice(&self.maker_id);
        bytes.extend_from_slice(&self.maker_name);
        bytes.extend_from_slice(&self.volume_number.to_le_bytes());
        bytes.extend_from_slice(&self.version);
        bytes.extend_from_slice(&self.country.to_le_bytes());
        bytes.extend_from_slice(&self.date);
        bytes
    }
}

impl PcfxBootHeader {
    /// The title, up to its NUL and without the spaces that pad it, where every character is one
    /// Shift JIS writes in one byte. A title with a two-byte character is `None` here. The medium
    /// decodes it whole.
    #[must_use]
    pub fn title_text(&self) -> Option<String> {
        shift_jis(title_bytes(&self.title))
    }

    /// The maker's name, read as [`title_text`](Self::title_text) reads the title.
    #[must_use]
    pub fn maker_text(&self) -> Option<String> {
        shift_jis(title_bytes(&self.maker_name))
    }

    /// The date as the format writes a full date, `1995-12-23`, where it is one.
    #[must_use]
    pub fn date_text(&self) -> Option<String> {
        date(self.date)
    }
}

/// A text field's bytes up to its NUL, without the spaces that pad it.
fn title_bytes(field: &[u8]) -> &[u8] {
    unpadded(until_nul(field), b" ")
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::{PcfxBootHeader, title_bytes};
    use crate::headers::values::{decoded, slug};

    /// The `pcfx` medium a boot header describes, keys 8 to 10 as the page defines them.
    ///
    /// `title` and `maker` are Shift JIS, decoded whole up to their NUL and without the spaces
    /// that pad them, and left out where their bytes are not well-formed. Their characters of one
    /// byte read as [`PcfxBootHeader::title_text`] reads them. The page names Shift JIS for the
    /// title and no encoding for the maker, which is read as the title is. `date` is left out
    /// where it is not a real date.
    ///
    /// The disc keeps no save, so `save` is empty, and it has no clock.
    impl From<&PcfxBootHeader> for Medium {
        fn from(header: &PcfxBootHeader) -> Medium {
            let mut medium = Medium::new(slug("pcfx")).save(vec![]);
            let text = |field: &[u8]| decoded(encoding_rs::SHIFT_JIS, title_bytes(field));
            let texts = [(8, text(&header.title)), (9, text(&header.maker_name)), (10, header.date_text())];
            for (key, value) in texts {
                if let Some(value) = value {
                    medium = medium.kind_key(key, value);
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

    /// The first two sectors of a data track with the page's example's three fields.
    pub(crate) fn example() -> Vec<u8> {
        let mut track = vec![0u8; 4096];
        track[..0x10].copy_from_slice(SIGNATURE);
        track[0x10..0x20].copy_from_slice(b"Copyright NEC HE");
        track[0x800..0x80D].copy_from_slice(b"Example Title");
        track[0x820..0x824].copy_from_slice(&2u32.to_le_bytes());
        track[0x828..0x82C].copy_from_slice(&0x8000u32.to_le_bytes());
        track[0x830..0x834].copy_from_slice(b"NEC ");
        track[0x834..0x848].copy_from_slice(b"NEC Home Electronics");
        track[0x870] = 1;
        track[0x878..0x880].copy_from_slice(b"19951223");
        track
    }

    #[test]
    fn the_boot_header_reads_its_fields() {
        let header: PcfxBootHeader = read_back(&example());
        assert_eq!(header.title_text().as_deref(), Some("Example Title"));
        assert_eq!(header.maker_text().as_deref(), Some("NEC Home Electronics"));
        assert_eq!(header.date_text().as_deref(), Some("1995-12-23"));
        assert_eq!((header.load_offset, header.load_address, header.volume_number), (2, 0x8000, 1));
    }

    #[test]
    fn a_title_in_kanji_is_left_unread() {
        let mut bytes = example();
        bytes[0x800..0x820].fill(0);
        bytes[0x800..0x804].copy_from_slice(b"\x83\x65\x83\x58");
        assert_eq!(read_back::<PcfxBootHeader>(&bytes).title_text(), None);
        bytes[0x800..0x804].copy_from_slice(b"\xC3\xBD\xC4\0");
        assert_eq!(read_back::<PcfxBootHeader>(&bytes).title_text().as_deref(), Some("ﾃｽﾄ"));
    }

    #[test]
    fn what_is_not_a_boot_header_is_not_read() {
        let mut bytes = example();
        bytes[..0x10].copy_from_slice(b"PC Engine CD-ROM");
        assert_eq!(PcfxBootHeader::read(&bytes), None, "a PC Engine CD's header");
        assert_eq!(PcfxBootHeader::read(&example()[..LEN - 1]), None, "too short");
    }

    #[test]
    fn any_boot_header_read_gives_its_bytes_back() {
        round_trips::<PcfxBootHeader>(200, |noise: &mut Noise| {
            let len = LEN + usize::from(noise.byte());
            let mut file = noise.bytes(len);
            file[..0x10].copy_from_slice(SIGNATURE);
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::example;
        use crate::headers::pcfx::PcfxBootHeader;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(track: &[u8]) -> Medium {
            let header: PcfxBootHeader = read_back(track);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn the_pages_example_reads_as_the_page_gives_it() {
            let expected = Medium::new(slug("pcfx"))
                .save(vec![])
                .kind_key(8, "Example Title")
                .kind_key(9, "NEC Home Electronics")
                .kind_key(10, "1995-12-23");
            assert_eq!(medium(&example()), expected);
        }

        #[test]
        fn a_title_and_maker_in_shift_jis_are_decoded_whole() {
            // "テスト" and "日本", built here, each ended by a NUL, the maker padded with spaces.
            let mut track = example();
            track[0x800..0x880].fill(0);
            track[0x800..0x807].copy_from_slice(b"\x83\x65\x83\x58\x83\x67\xB1");
            track[0x834..0x83A].copy_from_slice(b"\x93\xFA\x96\x7B  ");
            let header: PcfxBootHeader = read_back(&track);
            assert_eq!((header.title_text(), header.maker_text()), (None, None), "one byte a character");
            let decoded = medium(&track);
            assert_eq!(decoded.kind_keys.get(&8), Some(&"テストｱ".into()));
            assert_eq!(decoded.kind_keys.get(&9), Some(&"日本".into()));
            // A trail byte out of range leaves the title out, and the maker is read on its own.
            track[0x801] = 0x20;
            let bad = medium(&track);
            assert_eq!((bad.kind_keys.get(&8), bad.kind_keys.get(&9)), (None, Some(&"日本".into())));
        }

        #[test]
        fn fields_that_say_nothing_are_left_out() {
            let mut track = example();
            track[0x800..0x880].fill(0);
            assert_eq!(medium(&track), Medium::new(slug("pcfx")).save(vec![]));
        }
    }
}
