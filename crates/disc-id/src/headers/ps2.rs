//! PlayStation 2: the disc's ISO 9660 primary volume descriptor, and, with `SYSTEM.CNF`, the
//! [`ps2`](https://docs.1retro.com/specifications/media/ps2/) medium the two describe.
//!
//! `SYSTEM.CNF`, in [`system_cnf`](super::system_cnf), names the boot file, the version and the
//! video mode. Whether the disc is a CD or a DVD, and how many layers it has, is a fact of the disc
//! rather than of a file on it, and an image's user data shows it only so far. The volume
//! descriptor at sector 16 gives the volume's size in sectors, and a volume larger than a CD's
//! addresses reach is a DVD's. A dual-layer disc keeps its second layer as a second volume, whose
//! own descriptor starts where the first volume ends, and PCSX2 finds the layer break by looking
//! for it there. A CD and a small DVD look the same in their user data, which is why this never
//! says CD.
//!
//! [ECMA-119](https://ecma-international.org/publications-and-standards/standards/ecma-119/) is the
//! reference for the descriptor, and PCSX2's `CDVDisoReader.cpp` for its second layer.

use super::HeaderReader;

/// A sector's user data.
const SECTOR: usize = 2048;
/// Where the descriptor sits: sector 16, after the system area.
const AT: usize = 16 * SECTOR;
/// The seven bytes every primary volume descriptor opens with: its type, `CD001` and its version.
const MAGIC: &[u8; 7] = b"\x01CD001\x01";
/// The most sectors a CD holds: its addresses run to 99:59:74, 100 minutes of 75 sectors a second.
const CD_SECTORS: u64 = 450_000;
/// The most sectors one layer of a DVD holds: 2,295,104 on a pressed DVD-ROM, and 2,298,496 on a
/// DVD-R, the larger.
const ONE_LAYER: u64 = 2_298_496;

/// A primary volume descriptor, all 2048 bytes of it, and what the user data around it shows.
///
/// Bytes 0 to 6 are always type 1, `CD001` and version 1, so they are not kept:
/// [`read`](HeaderReader::read) takes nothing else and [`to_bytes`](HeaderReader::to_bytes)
/// writes them back. A field ISO 9660 records both ways, little-endian then big-endian, is kept as
/// its bytes, so a disc whose halves disagree reads back as it was.
///
/// ```
/// use disc_id::headers::{HeaderReader, ps2::{DvdLayers, VolumeDescriptor}};
///
/// // The front of a DVD whose volume runs to 1,500,000 sectors.
/// let mut disc = vec![0u8; 17 * 2048];
/// disc[0x8000..0x8007].copy_from_slice(b"\x01CD001\x01");
/// disc[0x8050..0x8058].copy_from_slice(&[0x60, 0xE3, 0x16, 0x00, 0x00, 0x16, 0xE3, 0x60]);
/// let volume = VolumeDescriptor::read(&disc).unwrap();
/// assert_eq!(volume.volume_space_size(), 1_500_000);
/// // Only the front was read, so whether a second layer follows the volume is not known.
/// assert_eq!(volume.dvd(), None);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeDescriptor {
    /// How many whole sectors of user data it was read from. Not a field of the descriptor: it
    /// says whether the bytes reached the end of the volume, past which a second layer starts.
    pub sectors: u64,
    /// Whether another primary volume descriptor sat at the sector
    /// [`volume_space_size`](VolumeDescriptor::volume_space_size) names, where a dual-layer
    /// disc's second layer starts. Not a field of the descriptor.
    pub layer_one: bool,
    /// Byte 7: unused, $00.
    pub unused_7: u8,
    /// Byte 8: the system identifier, `PLAYSTATION` on a PlayStation disc, padded with spaces.
    pub system_id: [u8; 32],
    /// Byte 40: the volume identifier, padded with spaces.
    pub volume_id: [u8; 32],
    /// Byte 72: unused, $00.
    pub unused_72: [u8; 8],
    /// Byte 80: the volume's size in sectors, both ways: see
    /// [`volume_space_size`](VolumeDescriptor::volume_space_size).
    pub volume_space_size: [u8; 8],
    /// Byte 88: unused, $00.
    pub unused_88: [u8; 32],
    /// Byte 120: how many volumes the set has, both ways.
    pub volume_set_size: [u8; 4],
    /// Byte 124: this volume's number in its set, both ways.
    pub volume_sequence_number: [u8; 4],
    /// Byte 128: the logical block's size in bytes, both ways.
    pub logical_block_size: [u8; 4],
    /// Byte 132: the path table's size in bytes, both ways.
    pub path_table_size: [u8; 8],
    /// Byte 140: the little-endian path table's sector, little-endian.
    pub l_path_table: u32,
    /// Byte 144: the optional little-endian path table's sector, little-endian.
    pub optional_l_path_table: u32,
    /// Byte 148: the big-endian path table's sector, big-endian.
    pub m_path_table: u32,
    /// Byte 152: the optional big-endian path table's sector, big-endian.
    pub optional_m_path_table: u32,
    /// Byte 156: the root directory's record.
    pub root_directory: [u8; 34],
    /// Byte 190: the volume set identifier.
    pub volume_set_id: [u8; 128],
    /// Byte 318: the publisher identifier.
    pub publisher_id: [u8; 128],
    /// Byte 446: the data preparer identifier.
    pub data_preparer_id: [u8; 128],
    /// Byte 574: the application identifier.
    pub application_id: [u8; 128],
    /// Byte 702: the copyright file's name.
    pub copyright_file_id: [u8; 37],
    /// Byte 739: the abstract file's name.
    pub abstract_file_id: [u8; 37],
    /// Byte 776: the bibliographic file's name.
    pub bibliographic_file_id: [u8; 37],
    /// Byte 813: when the volume was created, as ISO 9660 writes a date and time.
    pub creation_date: [u8; 17],
    /// Byte 830: when the volume was last changed.
    pub modification_date: [u8; 17],
    /// Byte 847: when the volume is out of date.
    pub expiration_date: [u8; 17],
    /// Byte 864: when the volume may first be used.
    pub effective_date: [u8; 17],
    /// Byte 881: the file structure's version, 1.
    pub file_structure_version: u8,
    /// Byte 882: unused, $00.
    pub unused_882: u8,
    /// Byte 883: for the application's use. A CD-ROM XA disc marks itself at byte 1024 here.
    pub application_use: Box<[u8; 512]>,
    /// Byte 1395: reserved.
    pub reserved: Box<[u8; 653]>,
}

/// How many layers a DVD has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DvdLayers {
    /// One: a DVD-5.
    One,
    /// Two: a DVD-9.
    Two,
}

impl HeaderReader for VolumeDescriptor {
    /// Reads the descriptor at sector 16 of the disc's user data, and looks for a second one where
    /// the volume ends.
    ///
    /// Give it the whole disc to learn how many layers it has: what is not there, no reader can
    /// look at.
    fn read(file: &[u8]) -> Option<Self> {
        let b = file.get(AT..AT + SECTOR)?;
        if b[..7] != MAGIC[..] {
            return None;
        }
        let le = |at: usize| u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        let be = |at: usize| u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        // PCSX2 looks for the second layer's descriptor at the sector the first volume ends, and
        // checks its first six bytes. It has to come after this one to be another.
        let volume = usize::try_from(le(80)).ok()?;
        let layer_one = volume > AT / SECTOR
            && volume
                .checked_mul(SECTOR)
                .and_then(|at| file.get(at..at.checked_add(6)?))
                .is_some_and(|next| next == &MAGIC[..6]);
        Some(VolumeDescriptor {
            sectors: (file.len() / SECTOR) as u64,
            layer_one,
            unused_7: b[7],
            system_id: b[8..40].try_into().ok()?,
            volume_id: b[40..72].try_into().ok()?,
            unused_72: b[72..80].try_into().ok()?,
            volume_space_size: b[80..88].try_into().ok()?,
            unused_88: b[88..120].try_into().ok()?,
            volume_set_size: b[120..124].try_into().ok()?,
            volume_sequence_number: b[124..128].try_into().ok()?,
            logical_block_size: b[128..132].try_into().ok()?,
            path_table_size: b[132..140].try_into().ok()?,
            l_path_table: le(140),
            optional_l_path_table: le(144),
            m_path_table: be(148),
            optional_m_path_table: be(152),
            root_directory: b[156..190].try_into().ok()?,
            volume_set_id: b[190..318].try_into().ok()?,
            publisher_id: b[318..446].try_into().ok()?,
            data_preparer_id: b[446..574].try_into().ok()?,
            application_id: b[574..702].try_into().ok()?,
            copyright_file_id: b[702..739].try_into().ok()?,
            abstract_file_id: b[739..776].try_into().ok()?,
            bibliographic_file_id: b[776..813].try_into().ok()?,
            creation_date: b[813..830].try_into().ok()?,
            modification_date: b[830..847].try_into().ok()?,
            expiration_date: b[847..864].try_into().ok()?,
            effective_date: b[864..881].try_into().ok()?,
            file_structure_version: b[881],
            unused_882: b[882],
            application_use: Box::new(b[883..1395].try_into().ok()?),
            reserved: Box::new(b[1395..].try_into().ok()?),
        })
    }

    fn offset(&self) -> u64 {
        AT as u64
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(SECTOR);
        bytes.extend_from_slice(MAGIC);
        bytes.push(self.unused_7);
        bytes.extend_from_slice(&self.system_id);
        bytes.extend_from_slice(&self.volume_id);
        bytes.extend_from_slice(&self.unused_72);
        bytes.extend_from_slice(&self.volume_space_size);
        bytes.extend_from_slice(&self.unused_88);
        bytes.extend_from_slice(&self.volume_set_size);
        bytes.extend_from_slice(&self.volume_sequence_number);
        bytes.extend_from_slice(&self.logical_block_size);
        bytes.extend_from_slice(&self.path_table_size);
        bytes.extend_from_slice(&self.l_path_table.to_le_bytes());
        bytes.extend_from_slice(&self.optional_l_path_table.to_le_bytes());
        bytes.extend_from_slice(&self.m_path_table.to_be_bytes());
        bytes.extend_from_slice(&self.optional_m_path_table.to_be_bytes());
        bytes.extend_from_slice(&self.root_directory);
        bytes.extend_from_slice(&self.volume_set_id);
        bytes.extend_from_slice(&self.publisher_id);
        bytes.extend_from_slice(&self.data_preparer_id);
        bytes.extend_from_slice(&self.application_id);
        bytes.extend_from_slice(&self.copyright_file_id);
        bytes.extend_from_slice(&self.abstract_file_id);
        bytes.extend_from_slice(&self.bibliographic_file_id);
        bytes.extend_from_slice(&self.creation_date);
        bytes.extend_from_slice(&self.modification_date);
        bytes.extend_from_slice(&self.expiration_date);
        bytes.extend_from_slice(&self.effective_date);
        bytes.push(self.file_structure_version);
        bytes.push(self.unused_882);
        bytes.extend_from_slice(&self.application_use[..]);
        bytes.extend_from_slice(&self.reserved[..]);
        bytes
    }
}

impl VolumeDescriptor {
    /// The volume's size in sectors, from the little-endian half of byte 80, which PCSX2 reads.
    #[must_use]
    pub fn volume_space_size(&self) -> u32 {
        let [a, b, c, d, ..] = self.volume_space_size;
        u32::from_le_bytes([a, b, c, d])
    }

    /// The DVD the user data shows, and how many layers it has, as far as it shows them.
    ///
    /// Two where a second volume's descriptor starts where the first volume ends, as PCSX2 finds a
    /// layer break, or where the volume is larger than one layer holds. One where the volume is
    /// larger than a CD's addresses reach and the user data reaches its end, with no second
    /// volume after it. `None` otherwise: a volume a CD could hold may be a CD's or a small
    /// DVD's, and user data that stops before the volume's end cannot say what follows it.
    #[must_use]
    pub fn dvd(&self) -> Option<DvdLayers> {
        let volume = u64::from(self.volume_space_size());
        if self.layer_one || volume > ONE_LAYER {
            Some(DvdLayers::Two)
        } else if volume > CD_SECTORS && self.sectors >= volume {
            Some(DvdLayers::One)
        } else {
            None
        }
    }
}

/// What a `ps2` medium is read from: a disc's `SYSTEM.CNF` and its volume descriptor.
///
/// `Medium::try_from(Sources { .. })` gives the medium the two describe. `SYSTEM.CNF` alone gives
/// the medium without `disc`.
#[cfg(feature = "medium")]
#[derive(Debug, Clone, Copy)]
pub struct Sources<'a> {
    /// The disc's `SYSTEM.CNF`.
    pub system_cnf: &'a super::system_cnf::SystemCnf,
    /// The volume descriptor at the disc's sector 16, read from as much of the disc as there is.
    pub volume: &'a VolumeDescriptor,
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::{DvdLayers, Sources};
    use crate::headers::NoMedium;
    use crate::headers::system_cnf::Generation;

    /// The `ps2` medium a disc's `SYSTEM.CNF` and volume descriptor describe, keys 8 to 11.
    ///
    /// `boot`, `version` and `video` are `SYSTEM.CNF`'s. `disc` is `dvd-9` or `dvd-5` where the
    /// user data shows it, by [`VolumeDescriptor::dvd`](super::VolumeDescriptor::dvd), and is left
    /// out otherwise: in particular it is never `cd`, since a CD and a small DVD hold user data
    /// alike.
    ///
    /// `disc_number` and `disc_count` come only from a database, and are left out. A PlayStation
    /// 2 disc keeps no save and has no clock, so `save` is empty and `clock` absent.
    ///
    /// # Errors
    ///
    /// [`NoMedium`] for a `SYSTEM.CNF` with no `BOOT2` line, which is not a PlayStation 2's.
    impl TryFrom<Sources<'_>> for Medium {
        type Error = NoMedium;

        fn try_from(sources: Sources<'_>) -> Result<Medium, NoMedium> {
            if sources.system_cnf.generation() != Some(Generation::PlayStation2) {
                return Err(NoMedium("SYSTEM.CNF has no BOOT2 line, so the disc is no PlayStation 2's"));
            }
            let medium = Medium::try_from(sources.system_cnf)?;
            Ok(match sources.volume.dvd() {
                Some(DvdLayers::One) => medium.kind_key(11, "dvd-5"),
                Some(DvdLayers::Two) => medium.kind_key(11, "dvd-9"),
                None => medium,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// The user data of `sectors` sectors, with a descriptor at sector 16 whose volume runs to
    /// `volume` sectors, and its system identifier and creation date filled in.
    pub(crate) fn disc(sectors: usize, volume: u32) -> Vec<u8> {
        let mut disc = vec![0u8; sectors * SECTOR];
        put_descriptor(&mut disc, AT, volume);
        disc
    }

    fn put_descriptor(disc: &mut [u8], at: usize, volume: u32) {
        disc[at..at + 7].copy_from_slice(MAGIC);
        disc[at + 8..at + 40].copy_from_slice(b"PLAYSTATION                     ");
        disc[at + 80..at + 84].copy_from_slice(&volume.to_le_bytes());
        disc[at + 84..at + 88].copy_from_slice(&volume.to_be_bytes());
        disc[at + 128..at + 132].copy_from_slice(&[0x00, 0x08, 0x08, 0x00]);
        disc[at + 813..at + 830].copy_from_slice(b"2001052412000000\x24");
        disc[at + 881] = 1;
    }

    #[test]
    fn the_descriptor_reads_its_fields() {
        let volume: VolumeDescriptor = read_back(&disc(17, 200_000));
        assert_eq!((volume.volume_space_size(), volume.sectors, volume.layer_one), (200_000, 17, false));
        assert_eq!(&volume.system_id[..11], b"PLAYSTATION");
        assert_eq!(volume.logical_block_size, [0x00, 0x08, 0x08, 0x00]);
        assert_eq!(volume.creation_date[16], 0x24);
        assert_eq!(volume.file_structure_version, 1);
    }

    /// Sector counts here are scaled down: a test cannot hold a DVD. The rules are the same.
    #[test]
    fn the_user_data_says_a_dvd_only_where_a_cd_could_not_hold_it() {
        // A volume a CD could hold, read whole: a CD's or a small DVD's.
        let small: VolumeDescriptor = read_back(&disc(20, 20));
        assert_eq!(small.dvd(), None);

        let mut big: VolumeDescriptor = read_back(&disc(17, 1_500_000));
        assert_eq!(big.dvd(), None, "only the front was read, so a second layer may follow");
        big.sectors = 1_500_000;
        assert_eq!(big.dvd(), Some(DvdLayers::One), "the whole disc, and nothing after the volume");
        big.volume_space_size[..4].copy_from_slice(&3_000_000u32.to_le_bytes());
        big.sectors = 3_000_000;
        assert_eq!(big.dvd(), Some(DvdLayers::Two), "more than one layer holds");
    }

    #[test]
    fn a_second_volume_where_the_first_ends_is_a_second_layer() {
        let mut bytes = disc(24, 20);
        put_descriptor(&mut bytes, 20 * SECTOR, 4);
        let volume: VolumeDescriptor = read_back(&bytes);
        assert!(volume.layer_one);
        assert_eq!(volume.dvd(), Some(DvdLayers::Two));
        // A volume that claims to end at its own descriptor names no second one.
        let itself: VolumeDescriptor = read_back(&disc(17, 16));
        assert!(!itself.layer_one);
    }

    #[test]
    fn what_is_not_a_volume_descriptor_is_not_read() {
        let mut bytes = disc(17, 20);
        bytes[AT + 1] = b'B';
        assert_eq!(VolumeDescriptor::read(&bytes), None, "BEA01 is no primary volume descriptor");
        let mut bytes = disc(17, 20);
        bytes[AT] = 2;
        assert_eq!(VolumeDescriptor::read(&bytes), None, "a supplementary one is not either");
        assert_eq!(VolumeDescriptor::read(&disc(17, 20)[..17 * SECTOR - 1]), None, "too short");
    }

    #[test]
    fn any_descriptor_read_gives_its_bytes_back() {
        round_trips::<VolumeDescriptor>(200, |noise: &mut Noise| {
            let sectors = 17 + usize::from(noise.byte() & 7);
            let mut file = noise.bytes(sectors * SECTOR);
            file[AT..AT + 7].copy_from_slice(MAGIC);
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::disc;
        use crate::headers::ps2::{Sources, VolumeDescriptor};
        use crate::headers::system_cnf::SystemCnf;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        const CNF: &[u8] = b"BOOT2 = cdrom0:\\SLUS_200.62;1\r\nVER = 1.00\r\nVMODE = NTSC\r\n";

        fn medium(cnf: &[u8], volume: &VolumeDescriptor) -> Medium {
            let cnf: SystemCnf = read_back(cnf);
            let medium = Medium::try_from(Sources { system_cnf: &cnf, volume }).expect("a medium");
            conforms(&medium);
            medium
        }

        #[test]
        fn a_single_layer_dvd_read_whole_gives_the_pages_example() {
            let mut volume: VolumeDescriptor = read_back(&disc(17, 1_500_000));
            volume.sectors = 1_500_000;
            let expected = Medium::new(slug("ps2"))
                .save(vec![])
                .kind_key(8, "SLUS_200.62")
                .kind_key(9, "1.00")
                .kind_key(10, "ntsc")
                .kind_key(11, "dvd-5");
            assert_eq!(medium(CNF, &volume), expected);
            volume.layer_one = true;
            assert_eq!(medium(CNF, &volume).kind_keys.get(&11), Some(&"dvd-9".into()));
        }

        #[test]
        fn a_disc_a_cd_could_hold_leaves_disc_out() {
            let volume: VolumeDescriptor = read_back(&disc(20, 20));
            assert_eq!(medium(CNF, &volume).kind_keys.get(&11), None);
        }

        #[test]
        fn a_playstation_system_cnf_is_no_playstation_2_disc() {
            let cnf: SystemCnf = read_back(b"BOOT = cdrom:\\SCUS_941.63;1\n");
            let volume: VolumeDescriptor = read_back(&disc(17, 20));
            assert!(Medium::try_from(Sources { system_cnf: &cnf, volume: &volume }).is_err());
        }
    }
}
