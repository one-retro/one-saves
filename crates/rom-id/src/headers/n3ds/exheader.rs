//! The ExHeader after a 3DS NCCH header: the system control info and the access control info.

use super::ncch::{self, NcchHeader, NcchLocation};
use super::{Fields, Out};
use crate::headers::HeaderReader;

/// The ExHeader's length: the system control info and the access control info, $000 to $3FF, then
/// the access descriptor, $400 to $7FF.
const LEN: usize = 0x800;
/// The ExHeader size an NCCH header gives at $180, which covers the first two parts.
const DECLARED: u32 = 0x400;

/// A 3DS ExHeader, $000 to $7FF after the NCCH header: the system control info, the access
/// control info, and the access descriptor that bounds it.
///
/// It is encrypted on most dumps, and the reader takes it decrypted: see
/// [`read`](ExHeader::read).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExHeader {
    /// Where the NCCH it follows sat in the file, whose header is $200 bytes before it. Not a field
    /// of the ExHeader.
    pub location: NcchLocation,
    /// $000: the application's title, ASCII padded with $00.
    pub title: [u8; 8],
    /// $008 to $00C: reserved.
    pub reserved_008: [u8; 5],
    /// $00D: the flags: the code is compressed (bit 0), it is an SD application (bit 1).
    pub sci_flags: u8,
    /// $00E: the remaster version.
    pub remaster_version: u16,
    /// $010: the text segment.
    pub text: CodeSegment,
    /// $01C: the stack's size.
    pub stack_size: u32,
    /// $020: the read-only segment.
    pub read_only: CodeSegment,
    /// $02C to $02F: reserved.
    pub reserved_02c: [u8; 4],
    /// $030: the data segment.
    pub data: CodeSegment,
    /// $03C: the BSS's size.
    pub bss_size: u32,
    /// $040: the program IDs of the 48 modules it depends on, 0 for none.
    pub dependencies: [u64; 48],
    /// $1C0: the save data's size, in bytes.
    pub save_data_size: u64,
    /// $1C8: the jump ID.
    pub jump_id: u64,
    /// $1D0 to $1FF: reserved.
    pub reserved_1d0: [u8; 0x30],
    /// $200: the program ID the access control info is for.
    pub program_id: u64,
    /// $208: the core version, the title ID low of the firmware it needs.
    pub core_version: u32,
    /// $20C: what it asks of a New 3DS: the L2 cache (bit 0) and the 804 MHz clock (bit 1).
    pub new3ds_flags: u8,
    /// $20D: the New 3DS system mode, in bits 0 to 3: 0 for the old one, otherwise more memory.
    pub new3ds_mode: u8,
    /// $20E: the ideal processor, the affinity mask, and the old 3DS's system mode.
    pub flags0: u8,
    /// $20F: the main thread's priority.
    pub priority: u8,
    /// $210: the resource limit descriptors, sixteen of two bytes.
    pub resource_limits: [u8; 0x20],
    /// $230: the extdata ID, or, where bit 1 of $24F is set, save data IDs the title may open.
    pub extdata_id: u64,
    /// $238: the system save data IDs.
    pub system_save_ids: [u8; 8],
    /// $240: the unique IDs of the storage it may reach.
    pub accessible_unique_ids: [u8; 8],
    /// $248: the file system access flags.
    pub fs_access: [u8; 7],
    /// $24F: other attributes: no RomFS (bit 0), extended save data access (bit 1).
    pub other_attributes: u8,
    /// $250: the services it may use, 32 names of eight bytes.
    pub services: [u8; 0x100],
    /// $350: two more service names.
    pub extended_services: [u8; 0x10],
    /// $360 to $36E: reserved.
    pub reserved_360: [u8; 0xF],
    /// $36F: the resource limit category.
    pub resource_limit_category: u8,
    /// $370: the ARM11 kernel capabilities.
    pub kernel_capabilities: [u8; 0x80],
    /// $3F0: the ARM9 access control.
    pub arm9_access: [u8; 0x10],
    /// $400: the access descriptor's RSA-2048 signature.
    pub access_desc_signature: [u8; 0x100],
    /// $500: the RSA-2048 public key the NCCH header's signature is checked with.
    pub ncch_public_key: [u8; 0x100],
    /// $600: the access control info the descriptor allows, $200 bytes laid out as $200 to $3FF.
    pub access_desc: [u8; 0x200],
}

/// A code segment, as the ExHeader's system control info describes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodeSegment {
    /// Where it is loaded.
    pub address: u32,
    /// How many pages it takes at most.
    pub pages: u32,
    /// Its size in bytes.
    pub size: u32,
}

impl HeaderReader for ExHeader {
    /// Reads the ExHeader after an NCCH header, in an NCCH on its own or a card image's first
    /// partition, out of bytes a tool has already decrypted. No key is in this crate.
    ///
    /// The NCCH header has to say it is not encrypted, by the NoCrypto bit at $18F, which
    /// GodMode9 and the other tools set when they decrypt one. An NCCH still encrypted is
    /// refused, since its ExHeader would read as noise. The NCCH has to declare $400 bytes of
    /// ExHeader, which content with no program, a manual's or an update's, does not.
    fn read(file: &[u8]) -> Option<Self> {
        let ncch = NcchHeader::read(file)?;
        if !ncch.is_decrypted() || ncch.exheader_size != DECLARED {
            return None;
        }
        let at = usize::try_from(ncch.location.offset()).ok()?.checked_add(ncch::LEN)?;
        let b: &[u8; LEN] = file.get(at..at.checked_add(LEN)?)?.try_into().ok()?;
        let mut f = Fields(b);
        let segment = |f: &mut Fields<'_>| CodeSegment { address: f.u32(), pages: f.u32(), size: f.u32() };
        Some(ExHeader {
            location: ncch.location,
            title: f.bytes(),
            reserved_008: f.bytes(),
            sci_flags: f.u8(),
            remaster_version: f.u16(),
            text: segment(&mut f),
            stack_size: f.u32(),
            read_only: segment(&mut f),
            reserved_02c: f.bytes(),
            data: segment(&mut f),
            bss_size: f.u32(),
            dependencies: f.u64s(),
            save_data_size: f.u64(),
            jump_id: f.u64(),
            reserved_1d0: f.bytes(),
            program_id: f.u64(),
            core_version: f.u32(),
            new3ds_flags: f.u8(),
            new3ds_mode: f.u8(),
            flags0: f.u8(),
            priority: f.u8(),
            resource_limits: f.bytes(),
            extdata_id: f.u64(),
            system_save_ids: f.bytes(),
            accessible_unique_ids: f.bytes(),
            fs_access: f.bytes(),
            other_attributes: f.u8(),
            services: f.bytes(),
            extended_services: f.bytes(),
            reserved_360: f.bytes(),
            resource_limit_category: f.u8(),
            kernel_capabilities: f.bytes(),
            arm9_access: f.bytes(),
            access_desc_signature: f.bytes(),
            ncch_public_key: f.bytes(),
            access_desc: f.bytes(),
        })
    }

    fn offset(&self) -> u64 {
        self.location.offset() + ncch::LEN as u64
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut out = Out(Vec::with_capacity(LEN));
        let segment = |out: &mut Out, segment: CodeSegment| {
            out.u32(segment.address).u32(segment.pages).u32(segment.size);
        };
        out.bytes(&self.title).bytes(&self.reserved_008).bytes(&[self.sci_flags]).u16(self.remaster_version);
        segment(&mut out, self.text);
        out.u32(self.stack_size);
        segment(&mut out, self.read_only);
        out.bytes(&self.reserved_02c);
        segment(&mut out, self.data);
        out.u32(self.bss_size)
            .u64s(&self.dependencies)
            .u64(self.save_data_size)
            .u64(self.jump_id)
            .bytes(&self.reserved_1d0)
            .u64(self.program_id)
            .u32(self.core_version)
            .bytes(&[self.new3ds_flags, self.new3ds_mode, self.flags0, self.priority])
            .bytes(&self.resource_limits)
            .u64(self.extdata_id)
            .bytes(&self.system_save_ids)
            .bytes(&self.accessible_unique_ids)
            .bytes(&self.fs_access)
            .bytes(&[self.other_attributes])
            .bytes(&self.services)
            .bytes(&self.extended_services)
            .bytes(&self.reserved_360)
            .bytes(&[self.resource_limit_category])
            .bytes(&self.kernel_capabilities)
            .bytes(&self.arm9_access)
            .bytes(&self.access_desc_signature)
            .bytes(&self.ncch_public_key)
            .bytes(&self.access_desc);
        out.0
    }
}

impl ExHeader {
    /// The extdata ID, the extra data a game keeps on the SD card beside its save. `None` where
    /// bit 1 of $24F is set, and the same bytes list save data IDs instead, and where it is 0.
    #[must_use]
    pub fn extdata(&self) -> Option<u64> {
        (self.other_attributes & 0x02 == 0 && self.extdata_id != 0).then_some(self.extdata_id)
    }

    /// Whether the title asks a New 3DS for more than an old one gives: the faster clock or the
    /// L2 cache at $20C, or more memory at $20D.
    #[must_use]
    pub fn asks_more_of_a_new_3ds(&self) -> bool {
        self.new3ds_flags & 0x03 != 0 || self.new3ds_mode & 0x0F != 0
    }
}
