//! Vectrex: the cartridge header at $0000 the BIOS checks and shows, and the
//! [`vectrex`](https://docs.1retro.com/specifications/media/vectrex/) medium it describes.
//!
//! A cartridge opens with a copyright line, `g GCE` and a year, where `g` is the copyright sign in
//! the Vectrex's font, ended by $80. The address of the title music follows, big-endian as the
//! 6809 has it. Then come the title's lines: each a height, a width, a position and its text,
//! ended by $80. A $00 where a height would be ends the title. The BIOS refuses a cartridge that
//! does not open with `g GCE`, and so does MAME.
//!
//! [MAME's Vectrex cartridge slot](https://github.com/mamedev/mame/blob/master/src/devices/bus/vectrex/slot.cpp)
//! checks the opening, and the `SRAM` some homebrew puts in place of the year.

use super::HeaderReader;
use super::values::{ascii, unpadded};
use crate::Save;
use crate::source::Source;

/// The bytes every cartridge opens with.
const MAGIC: &[u8; 5] = b"g GCE";
/// What ends the copyright line and each line of the title.
const END: u8 = 0x80;
/// The most bytes of copyright line read.
const MAX_COPYRIGHT: usize = 32;
/// The most lines of title read.
const MAX_LINES: usize = 16;
/// The most bytes of text in a line read.
const MAX_TEXT: usize = 64;
/// The furthest a header can reach: the copyright line and its end, the music's address, every
/// title line with its four bytes and its end, and the $00 after the last.
const MAX_LEN: usize = MAX_COPYRIGHT + 1 + 2 + MAX_LINES * (4 + MAX_TEXT + 1) + 1;

/// A Vectrex cartridge header, from $0000 to the $00 that ends its title.
///
/// ```
/// use rom_id::headers::{HeaderReader, vectrex::VectrexHeader};
///
/// let mut rom = b"g GCE 1983\x80\xFD\x0D\xF8\x50\x20\xD0SPACE\x80\xF8\x50\x00\xD0MISSION\x80\x00".to_vec();
/// rom.resize(0x2000, 0);
/// let header = VectrexHeader::read(&rom).unwrap();
/// assert_eq!(header.lines.len(), 2);
/// assert_eq!(header.year_text().as_deref(), Some("1983"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VectrexHeader {
    /// $0000: the copyright line, `g GCE` and a year as a rule, without the $80 that ends it.
    pub copyright: Vec<u8>,
    /// After the copyright line: the address of the music the BIOS plays under the title.
    pub music: u16,
    /// The title's lines, top first.
    pub lines: Vec<TitleLine>,
}

/// One line of a Vectrex title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleLine {
    /// The characters' height, as a negative byte as a rule. Never $00, which ends the title.
    pub height: u8,
    /// The characters' width.
    pub width: u8,
    /// The line's vertical position.
    pub y: u8,
    /// The line's horizontal position.
    pub x: u8,
    /// The line's text in the Vectrex's font, without the $80 that ends it.
    pub text: Vec<u8>,
}

impl HeaderReader for VectrexHeader {
    /// Reads the header at the start of a cartridge dump.
    ///
    /// It has to open with `g GCE`, and every part of it has to end where the BIOS looks for the
    /// end: the copyright line within 32 bytes, each line's text within 64, and the title within
    /// 16 lines.
    fn read(file: &[u8]) -> Option<Self> {
        VectrexHeader::read_from(file)
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = self.copyright.clone();
        bytes.push(END);
        bytes.extend_from_slice(&self.music.to_be_bytes());
        for line in &self.lines {
            bytes.extend_from_slice(&[line.height, line.width, line.y, line.x]);
            bytes.extend_from_slice(&line.text);
            bytes.push(END);
        }
        bytes.push(0);
        bytes
    }
}

/// The bytes before the $80 that ends them, where it comes within `max` bytes.
fn ended(bytes: &[u8], max: usize) -> Option<&[u8]> {
    let end = bytes.iter().take(max + 1).position(|&byte| byte == END)?;
    Some(&bytes[..end])
}

impl VectrexHeader {
    /// The header at the start of `file`, as [`read`](HeaderReader::read) gives it: what the
    /// crate's identification reads too. A header reaches no further than its limits allow, so
    /// that much of the file is all it reads.
    pub(crate) fn read_from<S: Source + ?Sized>(file: &S) -> Option<Self> {
        let file = file.up_to(0, MAX_LEN)?;
        if !file.starts_with(MAGIC) {
            return None;
        }
        let copyright = ended(file, MAX_COPYRIGHT)?;
        let mut at = copyright.len() + 1;
        let music = u16::from_be_bytes([*file.get(at)?, *file.get(at + 1)?]);
        at += 2;
        let mut lines = Vec::new();
        while *file.get(at)? != 0 {
            if lines.len() == MAX_LINES {
                return None;
            }
            let [height, width, y, x]: [u8; 4] = file.get(at..at + 4)?.try_into().ok()?;
            let text = ended(&file[at + 4..], MAX_TEXT)?;
            at += 4 + text.len() + 1;
            lines.push(TitleLine { height, width, y, x, text: text.to_vec() });
        }
        Some(VectrexHeader { copyright: copyright.to_vec(), music, lines })
    }

    /// The title's lines as text, each without the spaces at its end, skipping a line that is only
    /// spaces, which spaces the title out rather than adding to it. `None` where a line has a byte
    /// outside printable ASCII, which in the Vectrex's font is a picture rather than a letter, and
    /// where no line has text.
    #[must_use]
    pub fn title_lines(&self) -> Option<Vec<String>> {
        let lines: Option<Vec<String>> = self
            .lines
            .iter()
            .map(|line| unpadded(&line.text, b" "))
            .filter(|text| !text.is_empty())
            .map(ascii)
            .collect();
        lines.filter(|lines| !lines.is_empty())
    }

    /// The memory the cartridge keeps its saves in: none, as the vectrex page has it, except on
    /// homebrew with the `SRAM` marker, whose size MAME does not know, which is `None`.
    #[must_use]
    pub fn save(&self) -> Option<Vec<Save>> {
        (!self.has_sram_marker()).then(Vec::new)
    }

    /// Whether the copyright line has `SRAM` where the year goes, which MAME reads as homebrew
    /// with SRAM of a size it does not know.
    #[must_use]
    pub fn has_sram_marker(&self) -> bool {
        self.copyright.get(6..10) == Some(b"SRAM")
    }

    /// The year: the four digits after `g GCE`, without the spaces around them. `None` where
    /// something else follows, the `SRAM` marker among them.
    #[must_use]
    pub fn year_text(&self) -> Option<String> {
        let year = self.copyright.get(MAGIC.len()..)?.trim_ascii();
        (year.len() == 4 && year.iter().all(u8::is_ascii_digit))
            .then(|| year.iter().map(|&b| char::from(b)).collect())
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::VectrexHeader;
    use crate::headers::values::{memories, slug};

    /// The `vectrex` medium a header describes: `title` from its lines and `year` from its
    /// copyright line.
    ///
    /// `title` is [`VectrexHeader::title_lines`], and `save` is [`VectrexHeader::save`]. `year` is
    /// left out on homebrew with the `SRAM` marker, which sits where the year goes.
    impl From<&VectrexHeader> for Medium {
        fn from(header: &VectrexHeader) -> Medium {
            let mut medium = Medium::new(slug("vectrex")).save(memories(header.save()));
            if let Some(lines) = header.title_lines() {
                medium = medium.kind_key(8, lines.iter().map(String::as_str).collect::<Vec<_>>());
            }
            if let Some(year) = header.year_text() {
                medium = medium.kind_key(9, year);
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// An 8 KiB cartridge with this copyright line and these lines of title.
    pub(crate) fn rom(copyright: &[u8], lines: &[&[u8]]) -> Vec<u8> {
        let mut rom = copyright.to_vec();
        rom.extend_from_slice(&[END, 0xFD, 0x0D]);
        for (n, text) in lines.iter().enumerate() {
            rom.extend_from_slice(&[0xF8, 0x50, 0x20 - u8::try_from(n).unwrap(), 0xD0]);
            rom.extend_from_slice(text);
            rom.push(END);
        }
        rom.push(0);
        rom.resize(0x2000, 0x01);
        rom
    }

    #[test]
    fn a_header_reads_its_lines() {
        let header: VectrexHeader = read_back(&rom(b"g GCE 1983", &[b"SPACE", b"MISSION"]));
        assert_eq!((header.copyright.as_slice(), header.music), (&b"g GCE 1983"[..], 0xFD0D));
        assert_eq!(
            header.lines[1],
            TitleLine { height: 0xF8, width: 0x50, y: 0x1F, x: 0xD0, text: b"MISSION".to_vec() }
        );
        assert_eq!(header.year_text().as_deref(), Some("1983"));
        assert!(!header.has_sram_marker());
    }

    #[test]
    fn homebrew_with_sram_has_no_year() {
        let header: VectrexHeader = read_back(&rom(b"g GCE SRAM", &[b"HOMEBREW"]));
        assert!(header.has_sram_marker());
        assert_eq!(header.year_text(), None);
        // A title of no lines is a title still.
        assert_eq!(read_back::<VectrexHeader>(&rom(b"g GCE 2001", &[])).lines, vec![]);
    }

    #[test]
    fn what_is_not_a_header_is_not_read() {
        assert_eq!(VectrexHeader::read(&rom(b"g GCF 1983", &[b"SPACE"])), None);
        assert_eq!(
            VectrexHeader::read(&[&b"g GCE 1983"[..], &[0u8; 64]].concat()),
            None,
            "no end to the line"
        );
        let mut open = rom(b"g GCE 1983", &[b"SPACE"]);
        open.truncate(open.iter().position(|&b| b == 0).unwrap());
        assert_eq!(VectrexHeader::read(&open), None, "no end to the title");
        let many: Vec<&[u8]> = vec![b"A"; 17];
        assert_eq!(VectrexHeader::read(&rom(b"g GCE 1983", &many)), None, "17 lines");
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<VectrexHeader>(500, |noise: &mut Noise| {
            let mut file = MAGIC.to_vec();
            let copyright = usize::from(noise.byte() % 28);
            file.extend(noise.bytes(copyright).into_iter().map(|b| b & 0x7F));
            file.push(END);
            file.extend(noise.bytes(2));
            for _ in 0..noise.byte() % 5 {
                file.extend(noise.bytes(4).into_iter().map(|b| b | 0x01));
                let text = usize::from(noise.byte() % 65);
                file.extend(noise.bytes(text).into_iter().map(|b| b & 0x7F));
                file.push(END);
            }
            file.push(0);
            file.extend(noise.bytes(16));
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::rom;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;
        use crate::headers::vectrex::VectrexHeader;

        fn medium(file: &[u8]) -> Medium {
            let header: VectrexHeader = read_back(file);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn a_two_line_title_gives_the_pages_example() {
            let expected = Medium::new(slug("vectrex"))
                .save(vec![])
                .kind_key(8, vec!["SPACE", "MISSION"])
                .kind_key(9, "1983");
            assert_eq!(medium(&rom(b"g GCE 1983", &[b"SPACE", b"MISSION"])), expected);
        }

        #[test]
        fn blank_lines_are_skipped_and_a_picture_leaves_the_title_out() {
            let spaced = medium(&rom(b"g GCE  1982 ", &[b"SPACE  ", b"   ", b"MISSION"]));
            assert_eq!(spaced.kind_keys.get(&8), Some(&vec!["SPACE", "MISSION"].into()));
            assert_eq!(spaced.kind_keys.get(&9), Some(&"1982".into()));
            let picture = medium(&rom(b"g GCE 1983", &[b"SPACE \x7F"]));
            assert_eq!(picture, Medium::new(slug("vectrex")).save(vec![]).kind_key(9, "1983"));
            assert_eq!(medium(&rom(b"g GCE 1983", &[b"  "])).kind_keys.get(&8), None);
        }

        #[test]
        fn the_sram_marker_gives_neither_year_nor_save() {
            let expected = Medium::new(slug("vectrex")).kind_key(8, vec!["HOMEBREW"]);
            assert_eq!(medium(&rom(b"g GCE SRAM", &[b"HOMEBREW"])), expected);
        }
    }
}
