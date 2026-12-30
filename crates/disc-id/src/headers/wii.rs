//! Wii: the region block at $4E000 and the game partition's TMD, and, with the disc header a
//! GameCube disc shares, the [`wii`](https://docs.1retro.com/specifications/media/wii/) medium
//! they describe.
//!
//! A Wii disc starts with a GameCube's `boot.bin` and `bi2.bin`, which
//! [`DiscHeader`](super::gc::DiscHeader) reads, and keeps a region block at $4E000, which it keeps
//! beside them. Its partitions are listed at $40000, and the game partition begins with a ticket
//! and a TMD, the title metadata, which name the title and the IOS it runs on. The partition table
//! and the TMD are plain, though the data after them is encrypted, so [`WiiTmd`] reads without a
//! key. Everything is big-endian. The input is the disc's bytes from offset 0.
//!
//! A title the console downloads has a TMD and no disc. [`WiiTmd::parse`] reads one on its own.
//!
//! [wiibrew](https://wiibrew.org/wiki/Wii_disc) describes the layout and the
//! [TMD](https://wiibrew.org/wiki/Title_metadata).

use super::HeaderReader;
use super::gc::DiscRegion;

/// The magic word at $018 that makes a disc a Wii's.
const WII_MAGIC: u32 = 0x5D1C_9EA3;
/// Where the four partition tables are listed.
const PARTITIONS: usize = 0x4_0000;
/// Where the TMD's size and place sit in a partition, after the ticket.
const TICKET: usize = 0x2A4;
/// RSA-2048 with SHA-1, the signature every TMD carries.
const RSA_2048: u32 = 0x0001_0001;
/// The TMD's main header, before the first content.
const TMD_HEADER: usize = 0x1E4;
/// One content's record in a TMD.
const CONTENT: usize = 0x24;

/// A Wii disc's region block, the 32 bytes at $4E000.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WiiRegion {
    /// $4E000: the region the System Menu holds the console to: 0 for NTSC-J, 1 for NTSC-U, 2
    /// for PAL and 4 for NTSC-K. Dolphin reads 3 as no region in particular.
    pub region: u32,
    /// $4E004: not documented.
    pub unknown: [u8; 12],
    /// $4E010: the age ratings, a byte for each rating board.
    pub age_ratings: [u8; 16],
}

impl WiiRegion {
    /// The block from its 32 bytes.
    pub(crate) fn of(bytes: &[u8]) -> Option<WiiRegion> {
        let bytes: &[u8; 0x20] = bytes.try_into().ok()?;
        Some(WiiRegion {
            region: u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            unknown: bytes[4..0x10].try_into().ok()?,
            age_ratings: bytes[0x10..].try_into().ok()?,
        })
    }

    /// The block's 32 bytes, as they were read.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; 0x20] {
        let mut bytes = [0u8; 0x20];
        bytes[..4].copy_from_slice(&self.region.to_be_bytes());
        bytes[4..0x10].copy_from_slice(&self.unknown);
        bytes[0x10..].copy_from_slice(&self.age_ratings);
        bytes
    }
}

/// The TMD at the start of a Wii disc's game partition, or a downloaded title's own, all of it.
///
/// ```
/// use disc_id::headers::{HeaderReader, wii::WiiTmd};
///
/// // A partition table at $40000 listing one game partition at $50000, whose TMD follows its
/// // ticket at $2C0.
/// let mut disc = vec![0u8; 0x5_0600];
/// disc[0x18..0x1C].copy_from_slice(&0x5D1C_9EA3u32.to_be_bytes());
/// disc[0x4_0000..0x4_0008].copy_from_slice(&[0, 0, 0, 1, 0x00, 0x01, 0x00, 0x08]);
/// disc[0x4_0020..0x4_0024].copy_from_slice(&(0x5_0000u32 >> 2).to_be_bytes());
/// disc[0x5_02A4..0x5_02AC].copy_from_slice(&[0, 0, 0x01, 0xE4, 0, 0, 0, 0xB0]);
/// disc[0x5_02C0..0x5_02C4].copy_from_slice(&0x0001_0001u32.to_be_bytes());
/// disc[0x5_044C..0x5_0454].copy_from_slice(b"\0\x01\0\0RMGE");
/// let tmd = WiiTmd::read(&disc).unwrap();
/// assert_eq!((tmd.offset(), tmd.title_id), (0x5_02C0, 0x0001_0000_524D_4745));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WiiTmd {
    /// Where the game partition starts on the disc. Not a field of the TMD: the partition table
    /// at $40000 gives it.
    pub partition: u64,
    /// Where the TMD starts in the partition. Not a field of the TMD: the partition's header gives
    /// it, after the ticket.
    pub tmd_offset: u64,
    /// $000: the signature's type, $00010001 for RSA-2048 with SHA-1.
    pub signature_type: u32,
    /// $004: the signature.
    pub signature: Box<[u8; 0x100]>,
    /// $104: padding to 64 bytes.
    pub signature_padding: [u8; 0x3C],
    /// $140: the certificate's issuer.
    pub issuer: [u8; 0x40],
    /// $180: the TMD's version.
    pub version: u8,
    /// $181: the CA's CRL version.
    pub ca_crl_version: u8,
    /// $182: the signer's CRL version.
    pub signer_crl_version: u8,
    /// $183: 1 for a vWii title.
    pub vwii: u8,
    /// $184: the system version, the title ID of the IOS the title runs on.
    pub system_version: u64,
    /// $18C: the title ID.
    pub title_id: u64,
    /// $194: the title's type.
    pub title_type: u32,
    /// $198: the group ID, the publisher.
    pub group_id: u16,
    /// $19A: zero.
    pub zero: u16,
    /// $19C: the region.
    pub region: u16,
    /// $19E: the age ratings.
    pub ratings: [u8; 16],
    /// $1AE: reserved.
    pub reserved_1ae: [u8; 12],
    /// $1BA: the IPC mask.
    pub ipc_mask: [u8; 12],
    /// $1C6: reserved.
    pub reserved_1c6: [u8; 18],
    /// $1D8: the access rights.
    pub access_rights: u32,
    /// $1DC: the title's version.
    pub title_version: u16,
    /// $1DE: how many contents the title has.
    pub content_count: u16,
    /// $1E0: which content boots.
    pub boot_index: u16,
    /// $1E2: the minor version, unused.
    pub minor_version: u16,
    /// $1E4: a record for each content.
    pub contents: Vec<TmdContent>,
    /// What the partition's header counts in the TMD's size past the last content.
    pub trailing: Vec<u8>,
}

/// One content's record in a TMD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TmdContent {
    /// Its ID.
    pub id: u32,
    /// Its index.
    pub index: u16,
    /// Its type: 1 for a normal content.
    pub content_type: u16,
    /// Its size in bytes.
    pub size: u64,
    /// Its SHA-1.
    pub hash: [u8; 20],
}

/// A big-endian word at `at`, where the bytes reach it.
fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    let word = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([word[0], word[1], word[2], word[3]]))
}

/// The first partition of type 0, a game's, in the four tables at $40000.
fn game_partition(file: &[u8]) -> Option<u64> {
    for group in 0..4 {
        let count = be32(file, PARTITIONS + 8 * group)?;
        let table = usize::try_from(u64::from(be32(file, PARTITIONS + 8 * group + 4)?) << 2).ok()?;
        for entry in 0..usize::try_from(count).ok()? {
            let at = table.checked_add(entry.checked_mul(8)?)?;
            let (Some(offset), Some(kind)) = (be32(file, at), be32(file, at + 4)) else { break };
            if kind == 0 {
                return Some(u64::from(offset) << 2);
            }
        }
    }
    None
}

impl HeaderReader for WiiTmd {
    /// Reads the game partition's TMD out of the disc: the first partition of type 0 the tables at
    /// $40000 list, the TMD's size and place in its header, and a TMD signed with RSA-2048 whose
    /// contents fit the size.
    ///
    /// It looks at the disc's magic word and the partition table, and keeps only the TMD.
    fn read(file: &[u8]) -> Option<Self> {
        if be32(file, 0x18)? != WII_MAGIC {
            return None;
        }
        let partition = game_partition(file)?;
        let start = usize::try_from(partition).ok()?;
        let size = usize::try_from(be32(file, start.checked_add(TICKET)?)?).ok()?;
        let tmd_offset = u64::from(be32(file, start.checked_add(TICKET + 4)?)?) << 2;
        let at = start.checked_add(usize::try_from(tmd_offset).ok()?)?;
        Some(WiiTmd { partition, tmd_offset, ..WiiTmd::parse(file.get(at..at.checked_add(size)?)?)? })
    }

    fn offset(&self) -> u64 {
        self.partition + self.tmd_offset
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(TMD_HEADER + CONTENT * self.contents.len() + self.trailing.len());
        bytes.extend_from_slice(&self.signature_type.to_be_bytes());
        bytes.extend_from_slice(&self.signature[..]);
        bytes.extend_from_slice(&self.signature_padding);
        bytes.extend_from_slice(&self.issuer);
        bytes.extend_from_slice(&[self.version, self.ca_crl_version, self.signer_crl_version, self.vwii]);
        bytes.extend_from_slice(&self.system_version.to_be_bytes());
        bytes.extend_from_slice(&self.title_id.to_be_bytes());
        bytes.extend_from_slice(&self.title_type.to_be_bytes());
        bytes.extend_from_slice(&self.group_id.to_be_bytes());
        bytes.extend_from_slice(&self.zero.to_be_bytes());
        bytes.extend_from_slice(&self.region.to_be_bytes());
        bytes.extend_from_slice(&self.ratings);
        bytes.extend_from_slice(&self.reserved_1ae);
        bytes.extend_from_slice(&self.ipc_mask);
        bytes.extend_from_slice(&self.reserved_1c6);
        bytes.extend_from_slice(&self.access_rights.to_be_bytes());
        for half in [self.title_version, self.content_count, self.boot_index, self.minor_version] {
            bytes.extend_from_slice(&half.to_be_bytes());
        }
        for content in &self.contents {
            bytes.extend_from_slice(&content.id.to_be_bytes());
            bytes.extend_from_slice(&content.index.to_be_bytes());
            bytes.extend_from_slice(&content.content_type.to_be_bytes());
            bytes.extend_from_slice(&content.size.to_be_bytes());
            bytes.extend_from_slice(&content.hash);
        }
        bytes.extend_from_slice(&self.trailing);
        bytes
    }
}

impl WiiTmd {
    /// A TMD on its own, which is what a title the console downloads has: `title.tmd` in the
    /// `content` directory of its place in the NAND. [`partition`](Self::partition) and
    /// [`tmd_offset`](Self::tmd_offset) are 0, as there is no disc for them to be places on.
    ///
    /// The bytes are the TMD's alone, with whatever certificates follow it kept as
    /// [`trailing`](Self::trailing). `None` for one not signed with RSA-2048 or cut short.
    #[must_use]
    pub fn parse(t: &[u8]) -> Option<WiiTmd> {
        if t.len() < TMD_HEADER || be32(t, 0)? != RSA_2048 {
            return None;
        }
        let be16 = |at: usize| u16::from_be_bytes([t[at], t[at + 1]]);
        let be64 = |at: usize| u64::from_be_bytes(t[at..at + 8].try_into().unwrap_or_default());
        let content_count = be16(0x1DE);
        let end = TMD_HEADER + CONTENT * usize::from(content_count);
        let contents = t
            .get(TMD_HEADER..end)?
            .as_chunks::<CONTENT>()
            .0
            .iter()
            .map(|c| TmdContent {
                id: u32::from_be_bytes([c[0], c[1], c[2], c[3]]),
                index: u16::from_be_bytes([c[4], c[5]]),
                content_type: u16::from_be_bytes([c[6], c[7]]),
                size: u64::from_be_bytes(c[8..16].try_into().unwrap_or_default()),
                hash: c[16..].try_into().unwrap_or_default(),
            })
            .collect();
        Some(WiiTmd {
            partition: 0,
            tmd_offset: 0,
            signature_type: be32(t, 0)?,
            signature: Box::new(t[4..0x104].try_into().ok()?),
            signature_padding: t[0x104..0x140].try_into().ok()?,
            issuer: t[0x140..0x180].try_into().ok()?,
            version: t[0x180],
            ca_crl_version: t[0x181],
            signer_crl_version: t[0x182],
            vwii: t[0x183],
            system_version: be64(0x184),
            title_id: be64(0x18C),
            title_type: be32(t, 0x194)?,
            group_id: be16(0x198),
            zero: be16(0x19A),
            region: be16(0x19C),
            ratings: t[0x19E..0x1AE].try_into().ok()?,
            reserved_1ae: t[0x1AE..0x1BA].try_into().ok()?,
            ipc_mask: t[0x1BA..0x1C6].try_into().ok()?,
            reserved_1c6: t[0x1C6..0x1D8].try_into().ok()?,
            access_rights: be32(t, 0x1D8)?,
            title_version: be16(0x1DC),
            content_count,
            boot_index: be16(0x1E0),
            minor_version: be16(0x1E2),
            contents,
            trailing: t[end..].to_vec(),
        })
    }

    /// Where the title's games are sold, where the region field names one place: 3 is every region.
    #[must_use]
    pub fn region(&self) -> Option<DiscRegion> {
        DiscRegion::of_wii(self.region.into())
    }

    /// The IOS the title runs on: the low 32 bits of the system version, where they are a number
    /// the page's schema takes, up to 255. The high 32 bits are 1 on every disc, for a system
    /// title, and are not looked at.
    #[must_use]
    pub fn ios(&self) -> Option<u8> {
        u8::try_from(self.system_version & 0xFFFF_FFFF).ok()
    }
}

/// What a `wii` medium is read from: a disc's header, with the region block it keeps, and the game
/// partition's TMD, where it was read.
///
/// `Medium::try_from(Sources { .. })` gives the medium the two describe. The header alone, through
/// `Medium::try_from(&header)`, gives the medium without the TMD's keys.
#[cfg(feature = "medium")]
#[derive(Debug, Clone, Copy)]
pub struct Sources<'a> {
    /// The disc's `boot.bin` and `bi2.bin`, and its region block.
    pub header: &'a super::gc::DiscHeader,
    /// The game partition's TMD.
    pub tmd: Option<&'a WiiTmd>,
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::{Sources, WiiTmd};
    use crate::headers::NoMedium;
    use crate::headers::gc::{DiscConsole, region_slug, shared_keys};
    use crate::headers::values::{code, slug};

    /// The upper halves of the title IDs of games on a disc, the second of which installs a channel.
    const DISC_TITLES: [u64; 2] = [0x0001_0000, 0x0001_0004];

    /// The `wii` medium a disc's header and its game partition's TMD describe, keys 8 to 16 as the
    /// page defines them.
    ///
    /// Keys 8 to 12 are read as a GameCube disc's are, and `title` is decoded by the region block's
    /// region: see [`DiscHeader::title_text`](crate::headers::gc::DiscHeader::title_text), except
    /// that Shift JIS is decoded whole, two-byte characters and all, and left out where its bytes
    /// are not well-formed.
    /// `region` is left out for 3, and for a disc whose region block was not read. `title_id`
    /// and `title_version` are the TMD's, and `ios` its system version's low 32 bits where it
    /// names an IOS. Without a TMD those three are left out.
    ///
    /// A Wii game keeps its saves in the console's NAND, so `save` is empty, and `clock` is absent.
    ///
    /// # Errors
    ///
    /// [`NoMedium`] for a GameCube disc's header.
    impl TryFrom<Sources<'_>> for Medium {
        type Error = NoMedium;

        fn try_from(Sources { header, tmd }: Sources<'_>) -> Result<Medium, NoMedium> {
            if header.console() != Some(DiscConsole::Wii) {
                return Err(NoMedium("the disc header is not a Wii disc's"));
            }
            let mut medium = shared_keys(Medium::new(slug("wii")).save(vec![]), header);
            if let Some(region) = header.region() {
                medium = medium.kind_key(13, region_slug(region));
            }
            Ok(match tmd {
                Some(tmd) => title_keys(medium, tmd),
                None => medium,
            })
        }
    }

    /// The `wii` medium of a title the console downloads, all of it from the TMD: `game_code` is the
    /// title ID's low half, and `maker` and `region` are the TMD's own fields. `maker` is left out
    /// where it is not two digits or capitals, as some channels hold 0, and `region` for 3.
    ///
    /// Such a title has no disc, so `save` is absent.
    ///
    /// # Errors
    ///
    /// [`NoMedium`] for a disc game's TMD, whose medium [`Sources`] gives with the disc's header, and
    /// for a title whose ID holds no game code, as the console's own software's does not.
    impl TryFrom<&WiiTmd> for Medium {
        type Error = NoMedium;

        fn try_from(tmd: &WiiTmd) -> Result<Medium, NoMedium> {
            if DISC_TITLES.contains(&(tmd.title_id >> 32)) {
                return Err(NoMedium("the TMD is a disc game's, and the disc's header is needed with it"));
            }
            let id = tmd.title_id.to_be_bytes();
            let game_code = code(&id[4..]).ok_or(NoMedium("the TMD's title ID holds no game code"))?;
            let mut medium = Medium::new(slug("wii")).kind_key(9, game_code);
            if let Some(maker) = code(&tmd.group_id.to_be_bytes()) {
                medium = medium.kind_key(10, maker);
            }
            if let Some(region) = tmd.region() {
                medium = medium.kind_key(13, region_slug(region));
            }
            Ok(title_keys(medium, tmd))
        }
    }

    /// Keys 14 to 16, which a disc's TMD and a download's give alike.
    fn title_keys(medium: Medium, tmd: &WiiTmd) -> Medium {
        let medium = medium.kind_key(14, tmd.title_id).kind_key(15, u64::from(tmd.title_version));
        match tmd.ios() {
            Some(ios) => medium.kind_key(16, u64::from(ios)),
            None => medium,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::gc::DiscHeader;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// Where the test discs put their game partition.
    const PARTITION: usize = 0x5_0000;

    /// The front of a Wii disc: this game ID and name, the region block's region, and a partition
    /// table listing an update partition and a game partition at [`PARTITION`], whose TMD names
    /// `title_id`, `title_version` and IOS `ios`, with one content.
    pub(crate) fn disc(id: &[u8], name: &[u8], region: u32, ios: u64) -> Vec<u8> {
        let mut disc = vec![0u8; PARTITION + 0x2C0 + TMD_HEADER + CONTENT];
        disc[..6].copy_from_slice(id);
        disc[0x18..0x1C].copy_from_slice(&WII_MAGIC.to_be_bytes());
        disc[0x20..0x20 + name.len()].copy_from_slice(name);
        disc[0x4_E000..0x4_E004].copy_from_slice(&region.to_be_bytes());
        disc[0x4_E010..0x4_E020].copy_from_slice(&[0x80; 16]);
        // Two partitions in the first table, which sits at $40020.
        disc[PARTITIONS..PARTITIONS + 8].copy_from_slice(&[0, 0, 0, 2, 0x00, 0x01, 0x00, 0x08]);
        disc[0x4_0020..0x4_0028].copy_from_slice(&[0x00, 0x01, 0x00, 0x00, 0, 0, 0, 1]);
        disc[0x4_0028..0x4_002C].copy_from_slice(&u32::try_from(PARTITION >> 2).unwrap().to_be_bytes());
        // The game partition's header: the TMD's size and place, after the ticket.
        let size = u32::try_from(TMD_HEADER + CONTENT).unwrap();
        disc[PARTITION + TICKET..PARTITION + TICKET + 4].copy_from_slice(&size.to_be_bytes());
        disc[PARTITION + TICKET + 4..PARTITION + TICKET + 8].copy_from_slice(&(0x2C0u32 >> 2).to_be_bytes());
        let t = PARTITION + 0x2C0;
        disc[t..t + 4].copy_from_slice(&RSA_2048.to_be_bytes());
        disc[t + 0x140..t + 0x151].copy_from_slice(b"Root-CA00000001-C");
        disc[t + 0x184..t + 0x18C].copy_from_slice(&(1u64 << 32 | ios).to_be_bytes());
        let title_id = 0x0001_0000_0000_0000 | u64::from(u32::from_be_bytes(id[..4].try_into().unwrap()));
        disc[t + 0x18C..t + 0x194].copy_from_slice(&title_id.to_be_bytes());
        disc[t + 0x1DC..t + 0x1E0].copy_from_slice(&[0, 1, 0, 1]);
        disc[t + 0x1E4..t + 0x1E8].copy_from_slice(&[0, 0, 0, 1]);
        disc[t + 0x1EA..t + 0x1EC].copy_from_slice(&[0, 3]);
        disc[t + 0x1EC..t + 0x1F4].copy_from_slice(&0xFF_8000u64.to_be_bytes());
        disc
    }

    #[test]
    fn the_tmd_is_found_through_the_partition_table() {
        let tmd: WiiTmd = read_back(&disc(b"RMGE01", b"SUPER MARIO GALAXY", 1, 53));
        assert_eq!((tmd.partition, tmd.tmd_offset, tmd.offset()), (0x5_0000, 0x2C0, 0x5_02C0));
        assert_eq!(tmd.title_id, 0x0001_0000_524D_4745);
        assert_eq!((tmd.ios(), tmd.content_count, tmd.contents.len()), (Some(53), 1, 1));
        assert_eq!((tmd.contents[0].content_type, tmd.contents[0].size), (3, 0xFF_8000));
        assert_eq!(tmd.trailing, Vec::<u8>::new());
    }

    #[test]
    fn the_disc_header_keeps_the_region_block_beside_it() {
        let header: DiscHeader = read_back(&disc(b"RMGE01", b"SUPER MARIO GALAXY", 4, 53));
        let region = header.wii_region.expect("the block");
        assert_eq!((region.region, region.age_ratings), (4, [0x80; 16]));
        let bytes = disc(b"RMGE01", b"", 4, 53);
        assert_eq!(region.to_bytes()[..], bytes[0x4_E000..0x4_E020]);
        assert_eq!(header.title_text().as_deref(), Some("SUPER MARIO GALAXY"));
        // Only the first 64 bytes are the name on a Wii disc; $60 is a flag.
        let mut long = disc(b"RMGE01", &[b'A'; 0x40], 1, 53);
        long[0x60] = 1;
        assert_eq!(read_back::<DiscHeader>(&long).title_text().map(|title| title.len()), Some(0x40));
    }

    #[test]
    fn an_ios_is_the_low_half_where_it_is_a_byte() {
        let mut tmd: WiiTmd = read_back(&disc(b"RMGE01", b"", 1, 53));
        tmd.system_version = 0x0001_0000_0000_0035;
        assert_eq!(tmd.ios(), Some(53), "the high half is not looked at");
        tmd.system_version = 0x0000_0001_0000_0100;
        assert_eq!(tmd.ios(), None);
    }

    #[test]
    fn a_tmd_on_its_own_reads_as_the_one_on_a_disc_does() {
        let bytes = disc(b"RMGE01", b"", 1, 53);
        let on_disc: WiiTmd = read_back(&bytes);
        let alone = WiiTmd::parse(&bytes[PARTITION + 0x2C0..]).expect("a TMD");
        assert_eq!((alone.partition, alone.tmd_offset, alone.offset()), (0, 0, 0));
        assert_eq!(alone.to_bytes(), on_disc.to_bytes());
        assert_eq!(WiiTmd { partition: 0x5_0000, tmd_offset: 0x2C0, ..alone }, on_disc);
        // The certificates a download is served with come after it.
        let served = [&bytes[PARTITION + 0x2C0..], &[7; 0x700]].concat();
        assert_eq!(WiiTmd::parse(&served).expect("a TMD").trailing, [7; 0x700]);
        assert_eq!(WiiTmd::parse(&served[..TMD_HEADER]), None, "cut before its content");
        assert_eq!(WiiTmd::parse(&[]), None);
    }

    #[test]
    fn what_has_no_game_partition_has_no_tmd() {
        let mut bytes = disc(b"RMGE01", b"", 1, 53);
        bytes[0x4_002C..0x4_0030].copy_from_slice(&[0, 0, 0, 1]);
        assert_eq!(WiiTmd::read(&bytes), None, "an update partition and a channel installer");
        let mut bytes = disc(b"RMGE01", b"", 1, 53);
        bytes[PARTITION + 0x2C3] = 0;
        assert_eq!(WiiTmd::read(&bytes), None, "a TMD that is not signed with RSA-2048");
        let mut bytes = disc(b"RMGE01", b"", 1, 53);
        bytes[PARTITION + 0x2C0 + 0x1DF] = 2;
        assert_eq!(WiiTmd::read(&bytes), None, "more contents than the TMD's size holds");
        let mut bytes = disc(b"RMGE01", b"", 1, 53);
        bytes[0x18] = 0;
        assert_eq!(WiiTmd::read(&bytes), None, "a GameCube disc");
        let bytes = disc(b"RMGE01", b"", 1, 53);
        assert_eq!(WiiTmd::read(&bytes[..bytes.len() - 1]), None, "too short");
    }

    #[test]
    fn any_tmd_read_gives_its_bytes_back() {
        round_trips::<WiiTmd>(100, |noise: &mut Noise| {
            let mut bytes = disc(b"RMGE01", b"", 1, 53);
            let t = PARTITION + 0x2C0;
            // Random contents of the TMD, whatever its size says, with its signature type and
            // a count of contents that fits.
            let extra = usize::from(noise.byte() & 0x3F);
            bytes.resize(bytes.len() + extra, 0);
            let size = u32::try_from(TMD_HEADER + CONTENT + extra).unwrap();
            bytes[PARTITION + TICKET..PARTITION + TICKET + 4].copy_from_slice(&size.to_be_bytes());
            let random = noise.bytes(bytes.len() - t - 4);
            bytes[t + 4..].copy_from_slice(&random);
            bytes[t + 0x1DE..t + 0x1E0].copy_from_slice(&[0, u8::from(noise.byte() & 1 == 1)]);
            bytes
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::disc;
        use crate::headers::gc::DiscHeader;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;
        use crate::headers::wii::{Sources, WiiTmd};

        fn medium(disc: &[u8], with_tmd: bool) -> Medium {
            let header: DiscHeader = read_back(disc);
            let tmd: Option<WiiTmd> = with_tmd.then(|| read_back(disc));
            let medium = Medium::try_from(Sources { header: &header, tmd: tmd.as_ref() }).expect("a medium");
            conforms(&medium);
            medium
        }

        #[test]
        fn super_mario_galaxy_gives_the_pages_example_and_its_tmd() {
            let bytes = disc(b"RMGE01", b"SUPER MARIO GALAXY", 1, 53);
            let without = Medium::new(slug("wii"))
                .save(vec![])
                .kind_key(8, "SUPER MARIO GALAXY")
                .kind_key(9, "RMGE")
                .kind_key(10, "01")
                .kind_key(11, 1u64)
                .kind_key(12, 0u64)
                .kind_key(13, "ntsc-u");
            assert_eq!(medium(&bytes, false), without);
            let with = without.kind_key(14, 0x0001_0000_524D_4745u64).kind_key(15, 1u64).kind_key(16, 53u64);
            assert_eq!(medium(&bytes, true), with);
            // The header alone gives the same as no TMD.
            let header: DiscHeader = read_back(&bytes);
            assert_eq!(Medium::try_from(&header).expect("a medium"), medium(&bytes, false));
        }

        #[test]
        fn a_japanese_discs_title_is_shift_jis_decoded_whole() {
            // "テスト", built here, on a disc whose region block says NTSC-J.
            let japan = disc(b"RZZJ01", b"\x83\x65\x83\x58\x83\x67 2", 0, 53);
            let header: DiscHeader = read_back(&japan);
            assert_eq!(header.title_text(), None, "the accessor reads one byte a character");
            assert_eq!(medium(&japan, false).kind_keys.get(&8), Some(&"テスト 2".into()));
            // Without the region block the set is not known, and only ASCII is read.
            let alone = Medium::try_from(&DiscHeader { wii_region: None, ..header }).expect("a medium");
            assert_eq!(alone.kind_keys.get(&8), None);
        }

        #[test]
        fn korea_is_a_region_and_three_is_none() {
            let korea = medium(&disc(b"RMGK01", b"", 4, 53), true);
            assert_eq!(korea.kind_keys.get(&13), Some(&"ntsc-k".into()));
            let none = medium(&disc(b"RMGE01", b"", 3, 53), true);
            assert_eq!(none.kind_keys.get(&13), None);
        }

        /// The TMD of a title the console downloads: this ID, maker, region and version.
        fn download(title_id: u64, maker: [u8; 2], region: u16) -> WiiTmd {
            let tmd: WiiTmd = read_back(&disc(b"RMGE01", b"", 1, 53));
            let maker = u16::from_be_bytes(maker);
            WiiTmd { partition: 0, tmd_offset: 0, title_id, group_id: maker, region, title_version: 2, ..tmd }
        }

        #[test]
        fn a_download_has_its_medium_from_its_tmd_alone() {
            // Super Metroid on the Virtual Console.
            let tmd = download(0x0001_0001_4A41_5645, *b"01", 1);
            let medium = Medium::try_from(&tmd).expect("a medium");
            conforms(&medium);
            let whole = Medium::new(slug("wii"))
                .kind_key(9, "JAVE")
                .kind_key(10, "01")
                .kind_key(13, "ntsc-u")
                .kind_key(14, 0x0001_0001_4A41_5645u64)
                .kind_key(15, 2u64)
                .kind_key(16, 53u64);
            assert_eq!(medium, whole);
            // A channel for every region that names no maker.
            let medium = Medium::try_from(&download(0x0001_0001_4841_4A41, [0, 0], 3)).expect("a medium");
            conforms(&medium);
            assert_eq!(medium.kind_keys.keys().copied().collect::<Vec<_>>(), [9, 14, 15, 16]);
        }

        #[test]
        fn a_disc_games_tmd_and_a_system_titles_give_none_alone() {
            assert!(Medium::try_from(&download(0x0001_0000_524D_4745, *b"01", 1)).is_err());
            assert!(Medium::try_from(&download(0x0001_0004_524D_4345, *b"01", 1)).is_err());
            assert!(Medium::try_from(&download(0x0000_0001_0000_0035, *b"01", 3)).is_err());
        }

        #[test]
        fn a_gamecube_disc_is_no_wii_disc() {
            let mut bytes = vec![0u8; 0x2440];
            bytes[0x1C..0x20].copy_from_slice(&0xC233_9F3Du32.to_be_bytes());
            let header: DiscHeader = read_back(&bytes);
            assert!(Medium::try_from(Sources { header: &header, tmd: None }).is_err());
        }
    }
}
