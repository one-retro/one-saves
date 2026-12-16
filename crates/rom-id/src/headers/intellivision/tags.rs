//! The metadata tags at the end of a `.rom` file.

use super::{Spans, crc16};
use crate::headers::HeaderReader;

/// The type of the tag that says what hardware a game needs, uses or cannot run with.
const COMPATIBILITY: u8 = 0x06;

/// The tags after a `.rom` file's enable tables.
///
/// Each tag is a length of one to four bytes, a type, a body, and a CRC-16 of all three. A NUL, a
/// single $00, can end the list; jzIntv reads tags to the end of the file instead.
///
/// ```
/// use rom_id::headers::{HeaderReader, intellivision::IntvTags};
///
/// // A `.rom` file of no segments, its enable tables, and a compatibility tag.
/// let mut file = vec![0xA8, 0, 0xFF];
/// file.extend_from_slice(&[0; 48]);
/// file.extend_from_slice(&[0xDF, 0x9D]);
/// file.extend_from_slice(&[0x03, 0x06, 0x80, 0x00, 0x00, 0xE3, 0x1D]);
/// let tags = IntvTags::read(&file).unwrap();
/// assert_eq!(tags.compatibility(), Some(&[0x80, 0x00, 0x00][..]));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntvTags {
    /// Where the tags started in the file, right after the enable tables. Not part of the tags.
    pub offset: u64,
    /// The tags, in the file's order.
    pub tags: Vec<Tag>,
    /// Whether a NUL ended the list, rather than the end of the file.
    pub terminated: bool,
}

/// One metadata tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    /// How many bytes the length took, 1 to 4: the top two bits of its first byte, plus 1.
    pub length_bytes: u8,
    /// The tag's type: 1 the title, 5 the release date, 6 compatibility, and so on.
    pub tag_type: u8,
    /// The tag's body, as long as its length says.
    pub body: Vec<u8>,
    /// The CRC-16 of the length, the type and the body, big-endian.
    pub crc: u16,
}

impl HeaderReader for IntvTags {
    /// Reads the tags of a `.rom` file whose header, segments and enable tables check out. There
    /// has to be at least a byte after the tables, and every tag's CRC has to match, as jzIntv
    /// requires.
    fn read(file: &[u8]) -> Option<Self> {
        let start = Spans::of_rom(file)?.tags_at?;
        if start >= file.len() {
            return None;
        }
        let mut at = start;
        let mut tags = Vec::new();
        let mut terminated = false;
        while at < file.len() {
            if file[at] == 0 {
                terminated = true;
                break;
            }
            let length_bytes = (file[at] >> 6) + 1;
            let head = file.get(at..at + usize::from(length_bytes) + 1)?;
            let length = head[1..usize::from(length_bytes)]
                .iter()
                .enumerate()
                .fold(usize::from(head[0] & 0x3F), |length, (n, &byte)| {
                    length | usize::from(byte) << (6 + 8 * n)
                });
            let body_at = at + head.len();
            let crc_at = body_at.checked_add(length)?;
            let crc = u16::from_be_bytes([*file.get(crc_at)?, *file.get(crc_at + 1)?]);
            if crc16(&file[at..crc_at]) != crc {
                return None;
            }
            tags.push(Tag {
                length_bytes,
                tag_type: head[head.len() - 1],
                body: file[body_at..crc_at].to_vec(),
                crc,
            });
            at = crc_at + 2;
        }
        Some(IntvTags { offset: start as u64, tags, terminated })
    }

    fn offset(&self) -> u64 {
        self.offset
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for tag in &self.tags {
            let length = tag.body.len();
            bytes.push(((tag.length_bytes - 1) << 6) | (length & 0x3F).to_le_bytes()[0]);
            for n in 0..usize::from(tag.length_bytes) - 1 {
                bytes.push((length >> (6 + 8 * n)).to_le_bytes()[0]);
            }
            bytes.push(tag.tag_type);
            bytes.extend_from_slice(&tag.body);
            bytes.extend_from_slice(&tag.crc.to_be_bytes());
        }
        if self.terminated {
            bytes.push(0);
        }
        bytes
    }
}

impl IntvTags {
    /// The body of the last compatibility tag with at least its three required bytes, as jzIntv
    /// takes it. Byte 0 gives the ECS (bits 6 and 7), the Intellivoice (2 and 3) and the Keyboard
    /// Component (0 and 1); byte 1 the TutorVision (2 and 3) and the Intellivision II (0 and 1).
    /// Byte 3, where there is one, gives the JLP board (bits 6 and 7), the LTO Flash! mapper (bit
    /// 5), and the top of the JLP flash's sectors (0 and 1), whose bottom is byte 4.
    #[must_use]
    pub fn compatibility(&self) -> Option<&[u8]> {
        self.tags
            .iter()
            .rev()
            .find(|tag| tag.tag_type == COMPATIBILITY && tag.body.len() >= 3)
            .map(|tag| &tag.body[..])
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::tests::{cartridge, rom};
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A tag of this type and body, its length in `length_bytes` bytes, with its CRC.
    pub(in super::super) fn tag(length_bytes: u8, tag_type: u8, body: &[u8]) -> Vec<u8> {
        let tag = Tag { length_bytes, tag_type, body: body.to_vec(), crc: 0 };
        let mut bytes = IntvTags { offset: 0, tags: vec![tag], terminated: false }.to_bytes();
        bytes.truncate(bytes.len() - 2);
        bytes.extend_from_slice(&crc16(&bytes).to_be_bytes());
        bytes
    }

    #[test]
    fn a_rom_files_tags_read() {
        let tags =
            [tag(1, 0x01, b"Example Quest"), tag(2, 0x06, &[0x84, 0x00, 0x00, 0xC0, 0x04]), vec![0]].concat();
        let file = rom(0x50, &cartridge(0x5014, 119, b"Example Quest"), &tags);
        let read: IntvTags = read_back(&file);
        assert_eq!(read.tags.len(), 2);
        assert_eq!((read.tags[1].length_bytes, read.tags[1].tag_type), (2, 0x06));
        assert!(read.terminated);
        assert_eq!(read.compatibility(), Some(&[0x84, 0x00, 0x00, 0xC0, 0x04][..]));
    }

    #[test]
    fn a_list_can_run_to_the_end_of_the_file() {
        let file = rom(0x50, &[0x00; 16], &tag(4, 0x05, &[119, 5, 1]));
        let read: IntvTags = read_back(&file);
        assert_eq!((read.tags.len(), read.terminated, read.compatibility()), (1, false, None));
        // A NUL alone is a list of no tags.
        assert_eq!(read_back::<IntvTags>(&rom(0x50, &[0x00; 16], &[0])).tags, vec![]);
    }

    #[test]
    fn what_is_not_a_list_of_tags_is_not_read() {
        assert_eq!(IntvTags::read(&rom(0x50, &[0x00; 16], &[])), None, "no tags at all");
        let mut broken = rom(0x50, &[0x00; 16], &tag(1, 0x01, b"TITLE"));
        let last = broken.len() - 1;
        broken[last] ^= 1;
        assert_eq!(IntvTags::read(&broken), None, "a CRC that does not match");
        let cut = rom(0x50, &[0x00; 16], &tag(1, 0x01, b"TITLE"));
        assert_eq!(IntvTags::read(&cut[..cut.len() - 1]), None, "a tag cut short");
        assert_eq!(IntvTags::read(&[0x00u8; 0x800]), None, "a `.bin` file");
    }

    #[test]
    fn any_list_read_gives_its_bytes_back() {
        round_trips::<IntvTags>(300, |noise: &mut Noise| {
            let mut tags = Vec::new();
            for _ in 0..=noise.byte() % 4 {
                let width = 1 + noise.byte() % 4;
                let body_len = usize::from(noise.byte() % 80);
                let tag_type = noise.byte();
                tags.extend(tag(width, tag_type, &noise.bytes(body_len)));
            }
            if noise.byte() < 128 {
                tags.push(0);
            }
            rom(0x50, &[0x00; 16], &tags)
        });
    }
}
