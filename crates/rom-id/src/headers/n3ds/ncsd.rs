//! The NCSD header that opens a 3DS card image, and the card info after it.

use super::{Fields, MAGIC_AT, Out, media_unit};
use crate::headers::HeaderReader;
use crate::source::Source;

/// The NCSD header and the card info, $000 to $FFF.
const LEN: usize = 0x1000;
/// The magic at $100.
const MAGIC: &[u8; 4] = b"NCSD";

/// A 3DS card image's NCSD header, $000 to $1FF, and the card info after it, $200 to $FFF.
///
/// The magic at $100 is always `NCSD`, so it is not kept: [`read`](HeaderReader::read) takes
/// nothing else and [`to_bytes`](HeaderReader::to_bytes) writes it back. The initial data at
/// $1000, which belongs to one card, and the development card info after it are not part of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NcsdHeader {
    /// $000: the RSA-2048 signature over $100 to $1FF.
    pub signature: [u8; 0x100],
    /// $104: the image's size, in media units.
    pub image_size: u32,
    /// $108: the media ID, which is the first partition's ID.
    pub media_id: u64,
    /// $110: each partition's file system type.
    pub fs_types: [u8; 8],
    /// $118: each partition's crypt type.
    pub crypt_types: [u8; 8],
    /// $120: where each of the eight partitions sits, in media units.
    pub partitions: [NcsdPartition; 8],
    /// $160: the SHA-256 of the first partition's ExHeader.
    pub exheader_hash: [u8; 0x20],
    /// $180: the additional header's size.
    pub additional_header_size: u32,
    /// $184: sector zero's offset.
    pub sector_zero_offset: u32,
    /// $188: the partition flags: the backup write wait at 0, the save crypto at 1, the card
    /// device at 3 (or at 7 from an SDK 2 build), the platform at 4, the kind of card at 5, and the
    /// media unit's size at 6. See [`card`](NcsdHeader::card).
    pub flags: [u8; 8],
    /// $190: each partition's ID.
    pub partition_ids: [u64; 8],
    /// $1D0 to $1FD: reserved.
    pub reserved_1d0: [u8; 0x2E],
    /// $1FE: an anti-piracy check's flags, since 9.6.0-X.
    pub anti_piracy: u8,
    /// $1FF: which key the save is encrypted with, since 9.6.0-X.
    pub save_crypto: u8,
    /// $200 to $FFF: the card info.
    pub card_info: CardInfo,
}

/// Where one partition of a card image sits, in media units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NcsdPartition {
    /// Its first unit.
    pub offset: u32,
    /// How many units it takes.
    pub size: u32,
}

/// A card image's card info, $200 to $FFF of the NCSD.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardInfo {
    /// $200: on a card2 card, where its writable area starts, in media units. $FFFFFFFF on a card1
    /// card.
    pub writable_address: u32,
    /// $204: the card info bitmask, big-endian: the card type at bit 5 and its crypto at bits 6
    /// and 7, as makerom writes them.
    pub bitmask: [u8; 4],
    /// $208 to $2FF: reserved.
    pub reserved_208: [u8; 0xF8],
    /// $300: how much of the card the image fills, in bytes. makerom writes eight bytes here,
    /// where 3dbrew gives four.
    pub filled_size: u64,
    /// $308 to $30F: reserved.
    pub reserved_308: [u8; 8],
    /// $310: the title version.
    pub title_version: u16,
    /// $312: the card revision.
    pub card_revision: u16,
    /// $314 to $31F: reserved.
    pub reserved_314: [u8; 0xC],
    /// $320: the title ID of the system version the card bundles as an update.
    pub cver_title_id: u64,
    /// $328: that system version's version number.
    pub cver_version: u16,
    /// $32A to $FFF: reserved.
    pub reserved_32a: [u8; 0xCD6],
}

/// Which kind of card a 3DS game ships on, by $18D of its NCSD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardKind {
    /// A card that keeps its save on a flash chip of its own.
    Card1,
    /// A card that keeps its save in a writable area of its ROM chip, which
    /// [`CardInfo::writable_address`] locates.
    Card2,
}

impl HeaderReader for NcsdHeader {
    /// Reads the NCSD header at the start of a card image, and the card info after it.
    ///
    /// The magic has to be there, as the crate's identification requires, and the card info with
    /// it.
    fn read(file: &[u8]) -> Option<Self> {
        NcsdHeader::read_from(file)
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut out = Out(Vec::with_capacity(LEN));
        out.bytes(&self.signature)
            .bytes(MAGIC)
            .u32(self.image_size)
            .u64(self.media_id)
            .bytes(&self.fs_types)
            .bytes(&self.crypt_types);
        for partition in self.partitions {
            out.u32(partition.offset).u32(partition.size);
        }
        out.bytes(&self.exheader_hash)
            .u32(self.additional_header_size)
            .u32(self.sector_zero_offset)
            .bytes(&self.flags)
            .u64s(&self.partition_ids)
            .bytes(&self.reserved_1d0)
            .bytes(&[self.anti_piracy, self.save_crypto]);
        let info = &self.card_info;
        out.u32(info.writable_address)
            .bytes(&info.bitmask)
            .bytes(&info.reserved_208)
            .u64(info.filled_size)
            .bytes(&info.reserved_308)
            .u16(info.title_version)
            .u16(info.card_revision)
            .bytes(&info.reserved_314)
            .u64(info.cver_title_id)
            .u16(info.cver_version)
            .bytes(&info.reserved_32a);
        out.0
    }
}

impl NcsdHeader {
    /// The media unit the partition table counts in, `$200 << $18E`, which is $200 on every card.
    #[must_use]
    pub fn media_unit(&self) -> Option<u64> {
        media_unit(self.flags[6])
    }

    /// Which kind of card the image is of, by $18D: 1 for card1, 2 for card2, and `None` for the
    /// console's own NAND, 0, or anything else.
    #[must_use]
    pub fn card(&self) -> Option<CardKind> {
        match self.flags[5] {
            1 => Some(CardKind::Card1),
            2 => Some(CardKind::Card2),
            _ => None,
        }
    }

    /// The card's save device: 1 for NOR flash, 2 for none, 3 for "BT", as 3dbrew names them.
    /// $18B gives it on a card built with SDK 3 or later, and $18F on one built with SDK 2;
    /// `None` where neither does.
    #[must_use]
    pub fn card_device(&self) -> Option<u8> {
        [self.flags[3], self.flags[7]].into_iter().find(|&device| device != 0)
    }
}

impl NcsdHeader {
    /// The header at the start of `file`, as [`read`](HeaderReader::read) gives it: what the
    /// crate's identification reads too.
    pub(crate) fn read_from<S: Source + ?Sized>(file: &S) -> Option<Self> {
        let b: &[u8; LEN] = file.array(0)?;
        if b[MAGIC_AT..MAGIC_AT + 4] != MAGIC[..] {
            return None;
        }
        let mut f = Fields(b);
        let signature = f.bytes();
        let _magic: [u8; 4] = f.bytes();
        Some(NcsdHeader {
            signature,
            image_size: f.u32(),
            media_id: f.u64(),
            fs_types: f.bytes(),
            crypt_types: f.bytes(),
            partitions: std::array::from_fn(|_| NcsdPartition { offset: f.u32(), size: f.u32() }),
            exheader_hash: f.bytes(),
            additional_header_size: f.u32(),
            sector_zero_offset: f.u32(),
            flags: f.bytes(),
            partition_ids: f.u64s(),
            reserved_1d0: f.bytes(),
            anti_piracy: f.u8(),
            save_crypto: f.u8(),
            card_info: CardInfo {
                writable_address: f.u32(),
                bitmask: f.bytes(),
                reserved_208: f.bytes(),
                filled_size: f.u64(),
                reserved_308: f.bytes(),
                title_version: f.u16(),
                card_revision: f.u16(),
                reserved_314: f.bytes(),
                cver_title_id: f.u64(),
                cver_version: f.u16(),
                reserved_32a: f.bytes(),
            },
        })
    }
}
