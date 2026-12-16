//! CD-i: the disc label at block 16, and the
//! [`cd-i`](https://docs.1retro.com/specifications/media/cd-i/) medium it describes.
//!
//! A CD-i disc's first track starts its file structure with a disc label at block 16, laid out
//! like an ISO 9660 primary volume descriptor but with every number written once, big-endian, as
//! the 68000 reads it. Its first record is the file structure volume descriptor, which names the
//! album, the volume, the publisher and the program the player starts, and gives the disc's place
//! in its album and the dates. The input is the first track's user data from its first sector.
//!
//! The Green Book, section III.2, lays out every field. Its byte positions count from 1; the
//! offsets here count from 0.

use super::HeaderReader;
use super::values::{ascii, date, unpadded};

/// Where the disc label starts: block 16, 2048 bytes a block.
const AT: usize = 16 * 2048;
/// The label's length, a block.
const LEN: usize = 2048;
/// The standard identifier at byte 2.
const STANDARD: &[u8; 5] = b"CD-I ";
/// The record type of the file structure volume descriptor, the label's first record.
const STANDARD_RECORD: u8 = 1;

/// A CD-i disc's file structure volume descriptor, the first record of its disc label, all 2048
/// bytes of it.
///
/// Byte 1, the record type, is always 1, and bytes 2 to 6 the standard identifier, `CD-I `, so
/// they are not kept: [`read`](HeaderReader::read) takes nothing else and
/// [`to_bytes`](HeaderReader::to_bytes) writes them back.
///
/// ```
/// use disc_id::headers::{HeaderReader, cd_i::DiscLabel};
///
/// let mut track = vec![b' '; 17 * 2048];
/// track[16 * 2048..16 * 2048 + 6].copy_from_slice(b"\x01CD-I ");
/// track[16 * 2048 + 122..16 * 2048 + 124].copy_from_slice(&2u16.to_be_bytes());
/// track[16 * 2048 + 126..16 * 2048 + 128].copy_from_slice(&1u16.to_be_bytes());
/// let label = DiscLabel::read(&track).unwrap();
/// assert_eq!(label.disc(), Some((1, 2)));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscLabel {
    /// Byte 7: the volume structure's version, 1.
    pub version: u8,
    /// Byte 8: the volume flags: bit 0 set where the coded character set is not ISO 646.
    pub volume_flags: u8,
    /// Byte 9: the system identifier, `CD-RTOS`.
    pub system_id: [u8; 32],
    /// Byte 41: the volume identifier.
    pub volume_id: [u8; 32],
    /// Byte 73: reserved.
    pub reserved_73: [u8; 12],
    /// Byte 85: the volume's size in blocks.
    pub volume_space_size: u32,
    /// Byte 89: the coded character set's identifier.
    pub coded_character_set: [u8; 32],
    /// Byte 121: reserved.
    pub reserved_121: [u8; 2],
    /// Byte 123: the number of volumes in the album.
    pub album_volumes: u16,
    /// Byte 125: reserved.
    pub reserved_125: [u8; 2],
    /// Byte 127: the album set sequence number, which volume of the album this is, from 1.
    pub album_sequence: u16,
    /// Byte 129: reserved.
    pub reserved_129: [u8; 2],
    /// Byte 131: the logical block's size, 2048.
    pub block_size: u16,
    /// Byte 133: reserved.
    pub reserved_133: [u8; 4],
    /// Byte 137: the path table's size in bytes.
    pub path_table_size: u32,
    /// Byte 141: reserved.
    pub reserved_141: [u8; 8],
    /// Byte 149: the path table's address.
    pub path_table_address: u32,
    /// Byte 153: reserved.
    pub reserved_153: [u8; 38],
    /// Byte 191: the album identifier.
    pub album_id: Box<[u8; 128]>,
    /// Byte 319: the publisher identifier.
    pub publisher_id: Box<[u8; 128]>,
    /// Byte 447: the data preparer identifier.
    pub data_preparer_id: Box<[u8; 128]>,
    /// Byte 575: the application identifier, the path of the program the player starts.
    pub application_id: Box<[u8; 128]>,
    /// Byte 703: the copyright file's name.
    pub copyright_file: [u8; 32],
    /// Byte 735: reserved.
    pub reserved_735: [u8; 5],
    /// Byte 740: the abstract file's name.
    pub abstract_file: [u8; 32],
    /// Byte 772: reserved.
    pub reserved_772: [u8; 5],
    /// Byte 777: the bibliographic file's name.
    pub bibliographic_file: [u8; 32],
    /// Byte 809: reserved.
    pub reserved_809: [u8; 5],
    /// Byte 814: the volume creation date, `YYYYMMDDHHMMSStt`.
    pub created: [u8; 16],
    /// Byte 830: reserved.
    pub reserved_830: u8,
    /// Byte 831: the volume modification date.
    pub modified: [u8; 16],
    /// Byte 847: reserved.
    pub reserved_847: u8,
    /// Byte 848: the volume expiration date.
    pub expires: [u8; 16],
    /// Byte 864: reserved.
    pub reserved_864: u8,
    /// Byte 865: the volume effective date.
    pub effective: [u8; 16],
    /// Byte 881: reserved.
    pub reserved_881: u8,
    /// Byte 882: the file structure's version, 1.
    pub file_structure_version: u8,
    /// Byte 883: reserved.
    pub reserved_883: u8,
    /// Byte 884: for the application's own use.
    pub application_use: Box<[u8; 512]>,
    /// Byte 1396: reserved.
    pub reserved_1396: Box<[u8; 653]>,
}

impl HeaderReader for DiscLabel {
    /// Reads the record at block 16 of the first track's user data. It has to be a file structure
    /// volume descriptor, record type 1, with the standard identifier `CD-I `.
    fn read(file: &[u8]) -> Option<Self> {
        let b = file.get(AT..AT + LEN)?;
        if b[0] != STANDARD_RECORD || b[1..6] != STANDARD[..] {
            return None;
        }
        let be16 = |at: usize| u16::from_be_bytes([b[at], b[at + 1]]);
        let be32 = |at: usize| u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        Some(DiscLabel {
            version: b[6],
            volume_flags: b[7],
            system_id: b[8..40].try_into().ok()?,
            volume_id: b[40..72].try_into().ok()?,
            reserved_73: b[72..84].try_into().ok()?,
            volume_space_size: be32(84),
            coded_character_set: b[88..120].try_into().ok()?,
            reserved_121: b[120..122].try_into().ok()?,
            album_volumes: be16(122),
            reserved_125: b[124..126].try_into().ok()?,
            album_sequence: be16(126),
            reserved_129: b[128..130].try_into().ok()?,
            block_size: be16(130),
            reserved_133: b[132..136].try_into().ok()?,
            path_table_size: be32(136),
            reserved_141: b[140..148].try_into().ok()?,
            path_table_address: be32(148),
            reserved_153: b[152..190].try_into().ok()?,
            album_id: Box::new(b[190..318].try_into().ok()?),
            publisher_id: Box::new(b[318..446].try_into().ok()?),
            data_preparer_id: Box::new(b[446..574].try_into().ok()?),
            application_id: Box::new(b[574..702].try_into().ok()?),
            copyright_file: b[702..734].try_into().ok()?,
            reserved_735: b[734..739].try_into().ok()?,
            abstract_file: b[739..771].try_into().ok()?,
            reserved_772: b[771..776].try_into().ok()?,
            bibliographic_file: b[776..808].try_into().ok()?,
            reserved_809: b[808..813].try_into().ok()?,
            created: b[813..829].try_into().ok()?,
            reserved_830: b[829],
            modified: b[830..846].try_into().ok()?,
            reserved_847: b[846],
            expires: b[847..863].try_into().ok()?,
            reserved_864: b[863],
            effective: b[864..880].try_into().ok()?,
            reserved_881: b[880],
            file_structure_version: b[881],
            reserved_883: b[882],
            application_use: Box::new(b[883..1395].try_into().ok()?),
            reserved_1396: Box::new(b[1395..LEN].try_into().ok()?),
        })
    }

    fn offset(&self) -> u64 {
        AT as u64
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.push(STANDARD_RECORD);
        bytes.extend_from_slice(STANDARD);
        bytes.extend_from_slice(&[self.version, self.volume_flags]);
        bytes.extend_from_slice(&self.system_id);
        bytes.extend_from_slice(&self.volume_id);
        bytes.extend_from_slice(&self.reserved_73);
        bytes.extend_from_slice(&self.volume_space_size.to_be_bytes());
        bytes.extend_from_slice(&self.coded_character_set);
        bytes.extend_from_slice(&self.reserved_121);
        bytes.extend_from_slice(&self.album_volumes.to_be_bytes());
        bytes.extend_from_slice(&self.reserved_125);
        bytes.extend_from_slice(&self.album_sequence.to_be_bytes());
        bytes.extend_from_slice(&self.reserved_129);
        bytes.extend_from_slice(&self.block_size.to_be_bytes());
        bytes.extend_from_slice(&self.reserved_133);
        bytes.extend_from_slice(&self.path_table_size.to_be_bytes());
        bytes.extend_from_slice(&self.reserved_141);
        bytes.extend_from_slice(&self.path_table_address.to_be_bytes());
        bytes.extend_from_slice(&self.reserved_153);
        for id in [&self.album_id, &self.publisher_id, &self.data_preparer_id, &self.application_id] {
            bytes.extend_from_slice(&id[..]);
        }
        bytes.extend_from_slice(&self.copyright_file);
        bytes.extend_from_slice(&self.reserved_735);
        bytes.extend_from_slice(&self.abstract_file);
        bytes.extend_from_slice(&self.reserved_772);
        bytes.extend_from_slice(&self.bibliographic_file);
        bytes.extend_from_slice(&self.reserved_809);
        for (date, reserved) in [
            (&self.created, self.reserved_830),
            (&self.modified, self.reserved_847),
            (&self.expires, self.reserved_864),
            (&self.effective, self.reserved_881),
        ] {
            bytes.extend_from_slice(date);
            bytes.push(reserved);
        }
        bytes.extend_from_slice(&[self.file_structure_version, self.reserved_883]);
        bytes.extend_from_slice(&self.application_use[..]);
        bytes.extend_from_slice(&self.reserved_1396[..]);
        bytes
    }
}

/// A text field without the spaces that pad it, and `None` for one that is only padding or holds
/// a byte that is not printable ASCII.
fn text(bytes: &[u8]) -> Option<String> {
    ascii(unpadded(bytes, b" \0"))
}

impl DiscLabel {
    /// The album identifier.
    #[must_use]
    pub fn album_text(&self) -> Option<String> {
        text(&self.album_id[..])
    }

    /// The volume identifier.
    #[must_use]
    pub fn volume_text(&self) -> Option<String> {
        text(&self.volume_id)
    }

    /// The publisher identifier.
    #[must_use]
    pub fn publisher_text(&self) -> Option<String> {
        text(&self.publisher_id[..])
    }

    /// The application identifier.
    #[must_use]
    pub fn application_text(&self) -> Option<String> {
        text(&self.application_id[..])
    }

    /// The disc's place in its album and how many volumes the album has, where the place is within
    /// the album.
    #[must_use]
    pub fn disc(&self) -> Option<(u16, u16)> {
        let (disc, discs) = (self.album_sequence, self.album_volumes);
        (1 <= disc && disc <= discs).then_some((disc, discs))
    }

    /// The date part of the creation date, `1993-06-14`, where it is a real date.
    #[must_use]
    pub fn created_text(&self) -> Option<String> {
        date(self.created[..8].try_into().ok()?)
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::DiscLabel;
    use crate::headers::values::slug;

    /// The `cd-i` medium a disc label describes, keys 8 to 14 as the page defines them.
    ///
    /// Each text field is left out where it holds only padding, or a byte that is not printable
    /// ASCII. `disc_number` and `disc_count` are written both or neither, and neither where the
    /// disc's place is not within its album. `created` is left out where its date part is not a
    /// real date.
    ///
    /// A CD-i disc keeps no save, and has no clock: `save` is empty and `clock` absent.
    impl From<&DiscLabel> for Medium {
        fn from(label: &DiscLabel) -> Medium {
            let mut medium = Medium::new(slug("cd-i")).save(vec![]);
            let texts = [(8, label.album_text()), (9, label.volume_text()), (10, label.publisher_text())];
            for (key, value) in texts {
                if let Some(value) = value {
                    medium = medium.kind_key(key, value);
                }
            }
            if let Some((disc, discs)) = label.disc() {
                medium = medium.kind_key(11, u64::from(disc)).kind_key(12, u64::from(discs));
            }
            if let Some(created) = label.created_text() {
                medium = medium.kind_key(13, created);
            }
            if let Some(application) = label.application_text() {
                medium = medium.kind_key(14, application);
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A first track up to its disc label: the page's example, the first of two discs in an album.
    pub(crate) fn example() -> Vec<u8> {
        let mut track = vec![0u8; AT + LEN];
        let label = &mut track[AT..];
        label[..LEN].fill(b' ');
        label[..8].copy_from_slice(b"\x01CD-I \x01\x00");
        label[8..15].copy_from_slice(b"CD-RTOS");
        label[40..54].copy_from_slice(b"EXAMPLE DISC 1");
        label[84..88].copy_from_slice(&150_000u32.to_be_bytes());
        label[120..136].fill(0);
        label[122..124].copy_from_slice(&2u16.to_be_bytes());
        label[126..128].copy_from_slice(&1u16.to_be_bytes());
        label[130..132].copy_from_slice(&2048u16.to_be_bytes());
        label[190..203].copy_from_slice(b"EXAMPLE ALBUM");
        label[318..335].copy_from_slice(b"EXAMPLE PUBLISHER");
        label[574..583].copy_from_slice(b"/CDI/PLAY");
        label[813..829].copy_from_slice(b"1993061412000000");
        label[881] = 1;
        track
    }

    #[test]
    fn the_label_reads_its_fields() {
        let label: DiscLabel = read_back(&example());
        assert_eq!(label.offset(), 0x8000);
        assert_eq!(label.album_text().as_deref(), Some("EXAMPLE ALBUM"));
        assert_eq!(label.volume_text().as_deref(), Some("EXAMPLE DISC 1"));
        assert_eq!(label.publisher_text().as_deref(), Some("EXAMPLE PUBLISHER"));
        assert_eq!(label.application_text().as_deref(), Some("/CDI/PLAY"));
        assert_eq!((label.disc(), label.created_text().as_deref()), (Some((1, 2)), Some("1993-06-14")));
        assert_eq!((label.volume_space_size, label.block_size), (150_000, 2048));
    }

    #[test]
    fn a_disc_out_of_its_album_has_no_place() {
        let mut bytes = example();
        bytes[AT + 126..AT + 128].copy_from_slice(&3u16.to_be_bytes());
        assert_eq!(read_back::<DiscLabel>(&bytes).disc(), None);
        bytes[AT + 126..AT + 128].copy_from_slice(&0u16.to_be_bytes());
        assert_eq!(read_back::<DiscLabel>(&bytes).disc(), None);
    }

    #[test]
    fn what_is_not_a_disc_label_is_not_read() {
        let mut bytes = example();
        bytes[AT..AT + 6].copy_from_slice(b"\x01CD001");
        assert_eq!(DiscLabel::read(&bytes), None, "an ISO 9660 volume descriptor");
        let mut bytes = example();
        bytes[AT] = 2;
        assert_eq!(DiscLabel::read(&bytes), None, "a coded character set's record");
        assert_eq!(DiscLabel::read(&example()[..AT + LEN - 1]), None, "too short");
    }

    #[test]
    fn any_label_read_gives_its_bytes_back() {
        round_trips::<DiscLabel>(100, |noise: &mut Noise| {
            let len = AT + LEN + usize::from(noise.byte());
            let mut file = noise.bytes(len);
            file[AT..AT + 6].copy_from_slice(b"\x01CD-I ");
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{AT, example};
        use crate::headers::cd_i::DiscLabel;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(track: &[u8]) -> Medium {
            let label: DiscLabel = read_back(track);
            let medium = Medium::from(&label);
            conforms(&medium);
            medium
        }

        #[test]
        fn the_pages_example_reads_as_the_page_gives_it() {
            let expected = Medium::new(slug("cd-i"))
                .save(vec![])
                .kind_key(8, "EXAMPLE ALBUM")
                .kind_key(9, "EXAMPLE DISC 1")
                .kind_key(10, "EXAMPLE PUBLISHER")
                .kind_key(11, 1u64)
                .kind_key(12, 2u64)
                .kind_key(13, "1993-06-14")
                .kind_key(14, "/CDI/PLAY");
            assert_eq!(medium(&example()), expected);
        }

        #[test]
        fn fields_that_say_nothing_are_left_out() {
            let mut track = example();
            track[AT + 8..AT + 1395].fill(b' ');
            track[AT + 120..AT + 136].fill(0);
            assert_eq!(medium(&track), Medium::new(slug("cd-i")).save(vec![]));
        }
    }
}
