//! The NCCH header that opens a 3DS title's content, on its own or as a card image's first
//! partition.

use super::{Fields, MAGIC_AT, Out, media_unit};
use crate::headers::HeaderReader;
use crate::headers::values::{ascii, code, unpadded};

/// The header's length, $000 to $1FF.
pub(super) const LEN: usize = 0x200;
/// The magic at $100.
const MAGIC: &[u8; 4] = b"NCCH";
/// The NCSD magic, where a card image holds the NCCH as its first partition.
const NCSD: &[u8; 4] = b"NCSD";
/// The bit of $18F that says the content is not encrypted.
const NO_CRYPTO: u8 = 0x04;

/// Where an NCCH sat in the file it was read from. Not a field of the header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NcchLocation {
    /// At the start of the file: an NCCH on its own, as a `.cxi`, a `.cfa` or an eShop title's
    /// `.app` is.
    Own,
    /// The first partition of a card image, `offset` bytes into the file, as the NCSD's partition
    /// table places it.
    Card {
        /// Where the NCCH starts in the file.
        offset: u64,
    },
}

impl NcchLocation {
    /// Where the NCCH starts in the file.
    #[must_use]
    pub fn offset(self) -> u64 {
        match self {
            NcchLocation::Own => 0,
            NcchLocation::Card { offset } => offset,
        }
    }
}

/// A 3DS NCCH header, $000 to $1FF.
///
/// The magic at $100 is always `NCCH`, so it is not kept: [`read`](HeaderReader::read) takes
/// nothing else and [`to_bytes`](HeaderReader::to_bytes) writes it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NcchHeader {
    /// Where the NCCH sat in the file. Not a field of the header.
    pub location: NcchLocation,
    /// $000: the RSA-2048 signature over $100 to $1FF.
    pub signature: [u8; 0x100],
    /// $104: the content's size, in media units.
    pub content_size: u32,
    /// $108: the partition ID.
    pub partition_id: u64,
    /// $110: the maker code, two characters: `01` for Nintendo.
    pub maker: [u8; 2],
    /// $112: the NCCH format's version, not the title's.
    pub ncch_version: u16,
    /// $114: since 9.6.0-X, a check on the seed that encrypts the content.
    pub seed_check: u32,
    /// $118: the program ID, which is the title ID.
    pub program_id: u64,
    /// $120 to $12F: reserved.
    pub reserved_120: [u8; 0x10],
    /// $130: the SHA-256 of the logo region.
    pub logo_hash: [u8; 0x20],
    /// $150: the product code, ASCII padded with $00: `CTR-P-AJRE`.
    pub product_code: [u8; 0x10],
    /// $160: the SHA-256 of the ExHeader's first $400 bytes.
    pub exheader_hash: [u8; 0x20],
    /// $180: the ExHeader's size, $400, or 0 for content with none.
    pub exheader_size: u32,
    /// $184 to $187: reserved.
    pub reserved_184: [u8; 4],
    /// $188: the flags: the crypto method at 3, the content platform at 4 (2 for a New 3DS
    /// title), the content type at 5, the unit size at 6, and at 7 the fixed key (bit 0), no
    /// RomFS (bit 1) and no crypto (bit 2).
    pub flags: [u8; 8],
    /// $190: the plain region, in media units.
    pub plain_region: NcchRegion,
    /// $198: the logo region, in media units.
    pub logo_region: NcchRegion,
    /// $1A0: the ExeFS, in media units.
    pub exefs: NcchRegion,
    /// $1A8: how much of the ExeFS its hash covers, in media units.
    pub exefs_hash_size: u32,
    /// $1AC to $1AF: reserved.
    pub reserved_1ac: [u8; 4],
    /// $1B0: the RomFS, in media units.
    pub romfs: NcchRegion,
    /// $1B8: how much of the RomFS its hash covers, in media units.
    pub romfs_hash_size: u32,
    /// $1BC to $1BF: reserved.
    pub reserved_1bc: [u8; 4],
    /// $1C0: the SHA-256 of the ExeFS's superblock.
    pub exefs_hash: [u8; 0x20],
    /// $1E0: the SHA-256 of the RomFS's superblock.
    pub romfs_hash: [u8; 0x20],
}

/// A region of an NCCH, in media units from the NCCH's start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NcchRegion {
    /// Its first unit.
    pub offset: u32,
    /// How many units it takes.
    pub size: u32,
}

/// Where the NCCH sits in `file`: at its start, or where a card image's NCSD puts its first
/// partition. `None` where neither holds the NCCH magic.
pub(super) fn locate(file: &[u8]) -> Option<NcchLocation> {
    let magic = |at: usize| file.get(at.checked_add(MAGIC_AT)?..at.checked_add(MAGIC_AT + 4)?);
    let first = magic(0)?;
    if first == MAGIC {
        return Some(NcchLocation::Own);
    }
    if first != NCSD {
        return None;
    }
    let unit = media_unit(*file.get(0x18E)?)?;
    let partition = u32::from_le_bytes(file.get(0x120..0x124)?.try_into().ok()?);
    let offset = u64::from(partition).checked_mul(unit)?;
    (magic(usize::try_from(offset).ok()?)? == MAGIC).then_some(NcchLocation::Card { offset })
}

impl HeaderReader for NcchHeader {
    /// Reads the NCCH header at the start of the file, or, in a card image, the one the NCSD's
    /// partition table puts first. The header is plain on every dump, so the bytes need not be
    /// decrypted.
    ///
    /// The `NCCH` magic has to be there. The signature is not checked, which takes Nintendo's
    /// key.
    fn read(file: &[u8]) -> Option<Self> {
        let location = locate(file)?;
        let at = usize::try_from(location.offset()).ok()?;
        let b: &[u8; LEN] = file.get(at..at.checked_add(LEN)?)?.try_into().ok()?;
        let mut f = Fields(b);
        let signature = f.bytes();
        let _magic: [u8; 4] = f.bytes();
        let region = |f: &mut Fields<'_>| NcchRegion { offset: f.u32(), size: f.u32() };
        Some(NcchHeader {
            location,
            signature,
            content_size: f.u32(),
            partition_id: f.u64(),
            maker: f.bytes(),
            ncch_version: f.u16(),
            seed_check: f.u32(),
            program_id: f.u64(),
            reserved_120: f.bytes(),
            logo_hash: f.bytes(),
            product_code: f.bytes(),
            exheader_hash: f.bytes(),
            exheader_size: f.u32(),
            reserved_184: f.bytes(),
            flags: f.bytes(),
            plain_region: region(&mut f),
            logo_region: region(&mut f),
            exefs: region(&mut f),
            exefs_hash_size: f.u32(),
            reserved_1ac: f.bytes(),
            romfs: region(&mut f),
            romfs_hash_size: f.u32(),
            reserved_1bc: f.bytes(),
            exefs_hash: f.bytes(),
            romfs_hash: f.bytes(),
        })
    }

    fn offset(&self) -> u64 {
        self.location.offset()
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut out = Out(Vec::with_capacity(LEN));
        let region = |out: &mut Out, region: NcchRegion| {
            out.u32(region.offset).u32(region.size);
        };
        out.bytes(&self.signature)
            .bytes(MAGIC)
            .u32(self.content_size)
            .u64(self.partition_id)
            .bytes(&self.maker)
            .u16(self.ncch_version)
            .u32(self.seed_check)
            .u64(self.program_id)
            .bytes(&self.reserved_120)
            .bytes(&self.logo_hash)
            .bytes(&self.product_code)
            .bytes(&self.exheader_hash)
            .u32(self.exheader_size)
            .bytes(&self.reserved_184)
            .bytes(&self.flags);
        region(&mut out, self.plain_region);
        region(&mut out, self.logo_region);
        region(&mut out, self.exefs);
        out.u32(self.exefs_hash_size).bytes(&self.reserved_1ac);
        region(&mut out, self.romfs);
        out.u32(self.romfs_hash_size)
            .bytes(&self.reserved_1bc)
            .bytes(&self.exefs_hash)
            .bytes(&self.romfs_hash);
        out.0
    }
}

impl NcchHeader {
    /// The product code as text, without the $00 that pad it, and `None` where that leaves
    /// nothing or a byte that is not printable ASCII.
    #[must_use]
    pub fn product_code_text(&self) -> Option<String> {
        ascii(unpadded(&self.product_code, b"\0"))
    }

    /// The maker code, where it is two capital letters and digits.
    #[must_use]
    pub fn maker_text(&self) -> Option<String> {
        code(&self.maker)
    }

    /// The content platform at $18C: 1 for every 3DS, 2 for a New 3DS only.
    #[must_use]
    pub fn content_platform(&self) -> u8 {
        self.flags[4]
    }

    /// Whether $18F says the content is not encrypted, which a tool that decrypts an NCCH marks it
    /// with, GodMode9 among them.
    #[must_use]
    pub fn is_decrypted(&self) -> bool {
        self.flags[7] & NO_CRYPTO != 0
    }
}
