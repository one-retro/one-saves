//! Virtual Boy: the game pak's header near the end of its ROM, and the
//! [`virtualboy`](https://docs.1retro.com/specifications/media/virtualboy/) medium it describes.
//!
//! The header sits at $FFFFFDE0 to $FFFFFDFF, just before the CPU's exception handlers at the top
//! of the address space. A game pak's ROM mirrors up to there, so a dump of any size has its header
//! $220 bytes from its end. Nothing in it is a magic number, so the reader checks what every
//! commercial pak's has: a ROM whose size is a power of two, five reserved bytes of zero, and codes
//! of printable ASCII.
//!
//! [The Sacred Tech Scroll](http://perfectkiosk.net/stsvb.html) is the reference for every field.

use super::HeaderReader;
use super::values::{code, shift_jis, unpadded};

/// How far from the end of the ROM the header starts.
const FROM_END: usize = 0x220;
/// The header's length.
const LEN: usize = 0x20;
/// The smallest ROM that holds the header and the handlers after it, as a power of two.
const SMALLEST: usize = 0x400;
/// The largest ROM a game pak can map: 16 MiB.
const LARGEST: usize = 0x100_0000;

/// A Virtual Boy game pak's header, $FFFFFDE0 to $FFFFFDFF.
///
/// ```
/// use rom_id::headers::{HeaderReader, virtualboy::VirtualBoyHeader};
///
/// let mut rom = vec![0u8; 0x20_0000];
/// let at = rom.len() - 0x220;
/// rom[at..at + 0x20].copy_from_slice(b"MARIO CLASH         \0\0\0\0\001VMCJ\0");
/// let header = VirtualBoyHeader::read(&rom).unwrap();
/// assert_eq!((header.title_text().as_deref(), header.game_code_text().as_deref()), (Some("MARIO CLASH"), Some("VMCJ")));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VirtualBoyHeader {
    /// The ROM's length in bytes, which places the header and which the header does not give. Not
    /// a field of the header.
    pub rom_len: u64,
    /// $FFFFFDE0: the title, in Shift JIS.
    pub title: [u8; 20],
    /// $FFFFFDF4: reserved, $00.
    pub reserved: [u8; 5],
    /// $FFFFFDF9: the maker's code, two characters, `01` for Nintendo.
    pub maker: [u8; 2],
    /// $FFFFFDFB: the game's code, four characters, which the label prints after `VUE-`.
    pub game_code: [u8; 4],
    /// $FFFFFDFF: the minor version. The major version is always 1.
    pub version: u8,
}

impl HeaderReader for VirtualBoyHeader {
    /// Reads the header $220 bytes from the end of a ROM dump.
    ///
    /// The dump's size has to be a power of two from 1 KiB to 16 MiB, the reserved bytes zero, and
    /// the maker's and game's codes printable ASCII, as every commercial pak's are.
    fn read(file: &[u8]) -> Option<Self> {
        if !file.len().is_power_of_two() || !(SMALLEST..=LARGEST).contains(&file.len()) {
            return None;
        }
        let at = file.len() - FROM_END;
        let b = &file[at..at + LEN];
        let printable = b[0x19..0x1F].iter().all(|byte| (0x20..=0x7E).contains(byte));
        if b[0x14..0x19] != [0; 5] || !printable {
            return None;
        }
        Some(VirtualBoyHeader {
            rom_len: file.len() as u64,
            title: b[..0x14].try_into().ok()?,
            reserved: b[0x14..0x19].try_into().ok()?,
            maker: [b[0x19], b[0x1A]],
            game_code: b[0x1B..0x1F].try_into().ok()?,
            version: b[0x1F],
        })
    }

    fn offset(&self) -> u64 {
        self.rom_len - FROM_END as u64
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(&self.title);
        bytes.extend_from_slice(&self.reserved);
        bytes.extend_from_slice(&self.maker);
        bytes.extend_from_slice(&self.game_code);
        bytes.push(self.version);
        bytes
    }
}

impl VirtualBoyHeader {
    /// The title as text, without the spaces or $00 that pad it, where every character is one
    /// Shift JIS writes in one byte: ASCII, with $5C a backslash and $7E a tilde, and halfwidth
    /// katakana. A title with a two-byte character is `None` here. The medium decodes it whole.
    #[must_use]
    pub fn title_text(&self) -> Option<String> {
        shift_jis(unpadded(&self.title, b" \0"))
    }

    /// The game's code as text, where it is four capital letters or digits.
    #[must_use]
    pub fn game_code_text(&self) -> Option<String> {
        code(&self.game_code)
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::VirtualBoyHeader;
    use crate::headers::values::{code, decoded, slug, unpadded};

    /// The `virtualboy` medium a game pak's header describes, keys 8 to 12 as the page defines them.
    ///
    /// `title` is Shift JIS, as the page says, decoded whole without the spaces or $00 that pad it,
    /// and left out where its bytes are not well-formed. Its characters of one byte read as
    /// [`VirtualBoyHeader::title_text`] reads them.
    ///
    /// `rom` is the dump's size. `save` is left out: the header says neither whether a pak has RAM
    /// nor how much, and the page takes it only from the pak in hand or a database. A pak has no
    /// clock.
    impl From<&VirtualBoyHeader> for Medium {
        fn from(header: &VirtualBoyHeader) -> Medium {
            let mut medium = Medium::new(slug("virtualboy"));
            if let Some(title) = decoded(encoding_rs::SHIFT_JIS, unpadded(&header.title, b" \0")) {
                medium = medium.kind_key(8, title);
            }
            if let Some(game_code) = header.game_code_text() {
                medium = medium.kind_key(9, game_code);
            }
            if let Some(maker) = code(&header.maker) {
                medium = medium.kind_key(10, maker);
            }
            medium.kind_key(11, header.version).kind_key(12, header.rom_len)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A ROM of `len` bytes with a header at its end: this title, maker, game code and version.
    fn rom(len: usize, title: &[u8], maker: &[u8], game_code: &[u8], version: u8) -> Vec<u8> {
        let mut rom = vec![0xFFu8; len];
        let at = len - FROM_END;
        rom[at..at + 0x20].fill(0);
        rom[at..at + 0x14].fill(b' ');
        rom[at..at + title.len()].copy_from_slice(title);
        rom[at + 0x19..at + 0x1B].copy_from_slice(maker);
        rom[at + 0x1B..at + 0x1F].copy_from_slice(game_code);
        rom[at + 0x1F] = version;
        rom
    }

    #[test]
    fn a_header_reads_its_fields_from_the_end_of_any_size() {
        for len in [0x8_0000, 0x10_0000, 0x20_0000] {
            let header: VirtualBoyHeader = read_back(&rom(len, b"MARIO'S TENNIS", b"01", b"VMTJ", 0));
            assert_eq!((header.rom_len, header.offset()), (len as u64, (len - 0x220) as u64));
            assert_eq!(header.title_text().as_deref(), Some("MARIO'S TENNIS"));
            assert_eq!((header.maker, header.game_code_text().as_deref()), (*b"01", Some("VMTJ")));
        }
    }

    #[test]
    fn a_title_in_katakana_decodes_and_one_in_kanji_does_not() {
        let katakana: VirtualBoyHeader = read_back(&rom(0x8_0000, b"\xCA\xDF\xD8\xB5", b"01", b"VTBJ", 0));
        assert_eq!(katakana.title_text().as_deref(), Some("ﾊﾟﾘｵ"));
        // The accessor reads one byte a character, with the feature or without it.
        let kanji: VirtualBoyHeader = read_back(&rom(0x8_0000, b"\x89\xD8\x8B\x43", b"01", b"VTBJ", 0));
        assert_eq!(kanji.title_text(), None);
        // Shift JIS's $5C and $7E, as the medium reads them too.
        let marks: VirtualBoyHeader = read_back(&rom(0x8_0000, b"A\\B~", b"01", b"VTBJ", 0));
        assert_eq!(marks.title_text().as_deref(), Some("A\\B~"));
    }

    #[test]
    fn what_is_not_a_virtual_boy_header_is_not_read() {
        let bytes = rom(0x8_0000, b"MARIO CLASH", b"01", b"VMCJ", 0);
        assert_eq!(VirtualBoyHeader::read(&bytes[..0x7_FFFF]), None, "not a power of two");
        let mut odd = bytes.clone();
        odd[0x8_0000 - 0x220 + 0x15] = 1;
        assert_eq!(VirtualBoyHeader::read(&odd), None, "a reserved byte set");
        let mut odd = bytes;
        odd[0x8_0000 - 0x220 + 0x1B] = 0x00;
        assert_eq!(VirtualBoyHeader::read(&odd), None, "a game code that is not text");
        assert_eq!(VirtualBoyHeader::read(&[0u8; 0x200]), None, "too short");
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<VirtualBoyHeader>(300, |noise: &mut Noise| {
            let len = [0x400, 0x1000, 0x8_0000][usize::from(noise.byte() % 3)];
            let mut file = noise.bytes(len);
            let at = len - FROM_END;
            file[at + 0x14..at + 0x19].fill(0);
            for byte in &mut file[at + 0x19..at + 0x1F] {
                *byte = 0x20 + *byte % 0x5F;
            }
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::rom;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;
        use crate::headers::virtualboy::VirtualBoyHeader;

        fn medium(rom: &[u8]) -> Medium {
            let header: VirtualBoyHeader = read_back(rom);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn a_pak_of_2_mib_gives_the_pages_example_but_its_save() {
            // The page's example has `save` from the pak in hand, which no header gives.
            let expected = Medium::new(slug("virtualboy"))
                .kind_key(10, "01")
                .kind_key(11, 0u64)
                .kind_key(12, 2_097_152u64);
            assert_eq!(medium(&rom(0x20_0000, b"", b"01", b"    ", 0)), expected);
        }

        #[test]
        fn a_title_in_shift_jis_is_decoded_whole() {
            // "日本" and "テスト", built here, with a halfwidth "ｱ" between them.
            let title = b"\x93\xFA\x96\x7B\xB1\x83\x65\x83\x58\x83\x67";
            let pak = medium(&rom(0x10_0000, title, b"01", b"VTBJ", 0));
            assert_eq!(pak.kind_keys.get(&8), Some(&"日本ｱテスト".into()));
            // A trail byte out of range leaves the title out, never a replacement character.
            let bad = medium(&rom(0x10_0000, b"\x93\x20AB", b"01", b"VTBJ", 0));
            assert_eq!((bad.kind_keys.get(&8), bad.kind_keys.get(&9)), (None, Some(&"VTBJ".into())));
        }

        #[test]
        fn a_header_gives_its_title_and_codes() {
            let expected = Medium::new(slug("virtualboy"))
                .kind_key(8, "MARIO CLASH")
                .kind_key(9, "VMCJ")
                .kind_key(10, "01")
                .kind_key(11, 1u64)
                .kind_key(12, 1_048_576u64);
            assert_eq!(medium(&rom(0x10_0000, b"MARIO CLASH", b"01", b"VMCJ", 1)), expected);
        }
    }
}
