//! Nintendo Switch: a title's CNMT and NACP, and the
//! [`switch`](https://docs.1retro.com/specifications/media/switch/) medium they describe.
//!
//! A Switch title is a set of NCAs, on a game card or from the eShop. Its meta NCA holds the
//! packaged content meta, the `.cnmt` file, which gives the title's ID, its version and the system
//! it needs. Its control NCA holds `control.nacp`, which gives its names, its displayed version and
//! the save data the console makes for it. Every NCA is encrypted with keys the console holds. The
//! readers here take each file's bytes after the caller has decrypted the NCA and taken the file
//! out of it. No key is in this module. All of it is little-endian.
//!
//! [switchbrew](https://switchbrew.org/wiki/CNMT) is the reference for the CNMT, and its
//! [NACP](https://switchbrew.org/wiki/NACP) page for the NACP.

use super::HeaderReader;

/// The CNMT's header, before the extended header.
const CNMT_HEADER: usize = 0x20;
/// A packaged content info's length.
const CONTENT_INFO: usize = 0x38;
/// A content meta info's length.
const CONTENT_META_INFO: usize = 0x10;
/// The digest that ends a CNMT.
const DIGEST: usize = 0x20;

/// The content meta type of an application, as opposed to a patch, add-on content or the system.
pub const APPLICATION: u8 = 0x80;

/// A title's packaged content meta, the `.cnmt` file in its meta NCA, every byte of it.
///
/// ```
/// use rom_id::headers::{HeaderReader, switch::{APPLICATION, Cnmt}};
///
/// // An application's CNMT with no contents listed: its header, its extended header, its digest.
/// let mut cnmt = vec![0u8; 0x20 + 0x10 + 0x20];
/// cnmt[..8].copy_from_slice(&0x0100_7EF0_0011_E000u64.to_le_bytes());
/// cnmt[0x0C] = APPLICATION;
/// cnmt[0x0E] = 0x10;
/// cnmt[0x28..0x2C].copy_from_slice(&0x0400_0000u32.to_le_bytes());
/// let cnmt = Cnmt::read(&cnmt).unwrap();
/// assert_eq!(cnmt.application().map(|app| app.required_system_version), Some(0x0400_0000));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cnmt {
    /// $00: the title's ID.
    pub id: u64,
    /// $08: the title's version.
    pub version: u32,
    /// $0C: what the title is: [`APPLICATION`], or a patch, add-on content, a delta or a part of
    /// the system.
    pub content_meta_type: u8,
    /// $0D: the platform, from 17.0.0, and reserved before.
    pub content_meta_platform: u8,
    /// $14: the content meta's attributes. $0E, $10 and $12, the lengths of the three tables after
    /// the header, are the lengths of [`extended_header`](Cnmt::extended_header),
    /// [`contents`](Cnmt::contents) and [`content_metas`](Cnmt::content_metas).
    pub content_meta_attributes: u8,
    /// $15: reserved.
    pub reserved: [u8; 3],
    /// $18: the system version a download of the title needs.
    pub required_download_system_version: u32,
    /// $1C: reserved.
    pub reserved_1c: [u8; 4],
    /// $20: the extended header, whose layout goes by the content meta type. See
    /// [`application`](Cnmt::application).
    pub extended_header: Vec<u8>,
    /// The packaged content infos: one for each of the title's NCAs.
    pub contents: Vec<CnmtContentInfo>,
    /// The content meta infos, which a system update uses to list the titles it holds.
    pub content_metas: Vec<CnmtContentMetaInfo>,
    /// The extended data of a patch, a delta or a system update, as long as its extended header
    /// says. Empty for the rest.
    pub extended_data: Vec<u8>,
    /// The digest that ends the file.
    pub digest: [u8; 32],
}

/// One of a title's NCAs, as its CNMT lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CnmtContentInfo {
    /// The NCA's SHA-256 hash.
    pub hash: [u8; 32],
    /// The NCA's content ID, which names its file.
    pub content_id: [u8; 16],
    /// The NCA's size in bytes, a 40-bit number.
    pub size: [u8; 5],
    /// The content's attributes, from 15.0.0. Before it, the size's sixth byte, which was 0.
    pub content_attributes: u8,
    /// What the NCA holds: the program, the meta, the control data, a manual.
    pub content_type: u8,
    /// The ID offset, for a title of several programs.
    pub id_offset: u8,
}

impl CnmtContentInfo {
    /// The NCA's size in bytes.
    #[must_use]
    pub fn size_bytes(&self) -> u64 {
        let mut le = [0u8; 8];
        le[..5].copy_from_slice(&self.size);
        u64::from_le_bytes(le)
    }
}

/// A title a CNMT lists, as a system update lists the titles it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CnmtContentMetaInfo {
    /// The title's ID.
    pub id: u64,
    /// The title's version.
    pub version: u32,
    /// The title's content meta type.
    pub content_meta_type: u8,
    /// The title's content meta attributes.
    pub content_meta_attributes: u8,
    /// Reserved.
    pub reserved: [u8; 2],
}

/// An application's extended header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CnmtApplication {
    /// The ID of the application's patches.
    pub patch_id: u64,
    /// The lowest system version the application runs on.
    pub required_system_version: u32,
    /// The lowest version of itself the application needs, for a title of several programs.
    pub required_application_version: u32,
}

impl HeaderReader for Cnmt {
    /// Reads a `.cnmt` file. Its content meta type has to be one switchbrew lists, and the file
    /// exactly as long as its header, its extended header, its tables, its extended data and its
    /// digest make it, since nothing else in it marks it as a CNMT.
    fn read(file: &[u8]) -> Option<Self> {
        let h = file.get(..CNMT_HEADER)?;
        let content_meta_type = h[0x0C];
        if !matches!(content_meta_type, 0x01..=0x05 | 0x80..=0x84) {
            return None;
        }
        let extended = usize::from(u16::from_le_bytes([h[0x0E], h[0x0F]]));
        let contents = usize::from(u16::from_le_bytes([h[0x10], h[0x11]]));
        let metas = usize::from(u16::from_le_bytes([h[0x12], h[0x13]]));
        let contents_at = CNMT_HEADER + extended;
        let metas_at = contents_at + contents * CONTENT_INFO;
        let data_at = metas_at + metas * CONTENT_META_INFO;
        let extended_header = file.get(CNMT_HEADER..contents_at)?;
        let data_len = usize::try_from(extended_data_size(content_meta_type, extended_header)?).ok()?;
        let digest_at = data_at.checked_add(data_len)?;
        if file.len() != digest_at.checked_add(DIGEST)? {
            return None;
        }
        Some(Cnmt {
            id: le64(h, 0x00),
            version: le32(h, 0x08),
            content_meta_type,
            content_meta_platform: h[0x0D],
            content_meta_attributes: h[0x14],
            reserved: h[0x15..0x18].try_into().ok()?,
            required_download_system_version: le32(h, 0x18),
            reserved_1c: h[0x1C..0x20].try_into().ok()?,
            extended_header: extended_header.to_vec(),
            contents: file[contents_at..metas_at]
                .as_chunks::<CONTENT_INFO>()
                .0
                .iter()
                .map(|c| CnmtContentInfo {
                    hash: c[..0x20].try_into().expect("32 bytes"),
                    content_id: c[0x20..0x30].try_into().expect("16 bytes"),
                    size: c[0x30..0x35].try_into().expect("5 bytes"),
                    content_attributes: c[0x35],
                    content_type: c[0x36],
                    id_offset: c[0x37],
                })
                .collect(),
            content_metas: file[metas_at..data_at]
                .as_chunks::<CONTENT_META_INFO>()
                .0
                .iter()
                .map(|m| CnmtContentMetaInfo {
                    id: le64(m, 0),
                    version: le32(m, 8),
                    content_meta_type: m[0x0C],
                    content_meta_attributes: m[0x0D],
                    reserved: [m[0x0E], m[0x0F]],
                })
                .collect(),
            extended_data: file[data_at..digest_at].to_vec(),
            digest: file[digest_at..].try_into().ok()?,
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let len = |items: usize| u16::try_from(items).expect("a table read from a CNMT fits its count");
        let mut bytes = Vec::with_capacity(
            CNMT_HEADER
                + self.extended_header.len()
                + self.contents.len() * CONTENT_INFO
                + self.content_metas.len() * CONTENT_META_INFO
                + self.extended_data.len()
                + DIGEST,
        );
        bytes.extend_from_slice(&self.id.to_le_bytes());
        bytes.extend_from_slice(&self.version.to_le_bytes());
        bytes.extend_from_slice(&[self.content_meta_type, self.content_meta_platform]);
        for count in [self.extended_header.len(), self.contents.len(), self.content_metas.len()] {
            bytes.extend_from_slice(&len(count).to_le_bytes());
        }
        bytes.push(self.content_meta_attributes);
        bytes.extend_from_slice(&self.reserved);
        bytes.extend_from_slice(&self.required_download_system_version.to_le_bytes());
        bytes.extend_from_slice(&self.reserved_1c);
        bytes.extend_from_slice(&self.extended_header);
        for content in &self.contents {
            bytes.extend_from_slice(&content.hash);
            bytes.extend_from_slice(&content.content_id);
            bytes.extend_from_slice(&content.size);
            bytes.extend_from_slice(&[content.content_attributes, content.content_type, content.id_offset]);
        }
        for meta in &self.content_metas {
            bytes.extend_from_slice(&meta.id.to_le_bytes());
            bytes.extend_from_slice(&meta.version.to_le_bytes());
            bytes.extend_from_slice(&[meta.content_meta_type, meta.content_meta_attributes]);
            bytes.extend_from_slice(&meta.reserved);
        }
        bytes.extend_from_slice(&self.extended_data);
        bytes.extend_from_slice(&self.digest);
        bytes
    }
}

impl Cnmt {
    /// The extended header, read as an application's. `None` where the title is not an
    /// application, or the extended header is too short to be an application's.
    #[must_use]
    pub fn application(&self) -> Option<CnmtApplication> {
        let x = &self.extended_header;
        (self.content_meta_type == APPLICATION && x.len() >= 0x10).then(|| CnmtApplication {
            patch_id: le64(x, 0),
            required_system_version: le32(x, 8),
            required_application_version: le32(x, 12),
        })
    }
}

/// How long the extended data after the tables is, as the extended header gives it: a system
/// update's at $00, a patch's at $0C, a delta's at $08, a data patch's at $14, and none for the
/// rest. `None` where the extended header is too short to give it.
fn extended_data_size(content_meta_type: u8, extended_header: &[u8]) -> Option<u32> {
    let at = match content_meta_type {
        0x03 => 0x00,
        0x81 => 0x0C,
        0x83 => 0x08,
        0x84 => 0x14,
        _ => return Some(0),
    };
    let b = extended_header.get(at..at + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// The NACP's length.
const NACP: usize = 0x4000;
/// Where the fields this type names end, and the ones later firmware added start.
const NACP_NAMED: usize = 0x3190;
/// Where TitlesDataFormat sits.
const TITLES_DATA_FORMAT: usize = 0x3215;

/// A title's `control.nacp`, every byte of it: its names and publishers in sixteen languages,
/// and the settings the console runs it with.
///
/// The fields up to $318F, which every firmware has, are named. The ones after, which later
/// firmware keeps adding to, are kept as bytes in [`rest`](Nacp::rest).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nacp {
    /// $0000: sixteen languages' names and publishers. From 21.0.0, where
    /// [`titles_data_format`](Nacp::titles_data_format) is 1, the area holds them compressed
    /// instead, and these are its bytes.
    pub titles: Vec<NacpTitle>,
    /// $3000.
    pub isbn: [u8; 0x25],
    /// $3025: 0 where the title needs no user account, 1 where it does, and 2 where it needs one
    /// linked to a Nintendo Account.
    pub startup_user_account: u8,
    /// $3026.
    pub user_account_switch_lock: u8,
    /// $3027.
    pub add_on_content_registration_type: u8,
    /// $3028.
    pub attribute_flag: u32,
    /// $302C: the languages the title supports, a bit each.
    pub supported_language_flag: u32,
    /// $3030.
    pub parental_control_flag: u32,
    /// $3034.
    pub screenshot: u8,
    /// $3035.
    pub video_capture: u8,
    /// $3036.
    pub data_loss_confirmation: u8,
    /// $3037.
    pub play_log_policy: u8,
    /// $3038.
    pub presence_group_id: u64,
    /// $3040: an age for each ratings board.
    pub rating_age: [u8; 0x20],
    /// $3060: the version the console shows, ASCII ended by a NUL: `1.0.2`.
    pub display_version: [u8; 0x10],
    /// $3070.
    pub add_on_content_base_id: u64,
    /// $3078: the title whose save data this one uses, usually itself.
    pub save_data_owner_id: u64,
    /// $3080: the size of the save data each user account gets.
    pub user_account_save_data_size: i64,
    /// $3088: the size of its journal.
    pub user_account_save_data_journal_size: i64,
    /// $3090: the size of the save data the console gets, shared by every account.
    pub device_save_data_size: i64,
    /// $3098: the size of its journal.
    pub device_save_data_journal_size: i64,
    /// $30A0.
    pub bcat_delivery_cache_storage_size: i64,
    /// $30A8.
    pub application_error_code_category: [u8; 8],
    /// $30B0.
    pub local_communication_ids: [u64; 8],
    /// $30F0.
    pub logo_type: u8,
    /// $30F1.
    pub logo_handling: u8,
    /// $30F2.
    pub runtime_add_on_content_install: u8,
    /// $30F3.
    pub runtime_parameter_delivery: u8,
    /// $30F4.
    pub appropriate_age_for_china: u8,
    /// $30F5: reserved.
    pub reserved_30f5: u8,
    /// $30F6.
    pub crash_report: u8,
    /// $30F7.
    pub hdcp: u8,
    /// $30F8.
    pub seed_for_pseudo_device_id: u64,
    /// $3100.
    pub bcat_passphrase: [u8; 0x41],
    /// $3141.
    pub startup_user_account_option: u8,
    /// $3142: reserved.
    pub reserved_for_user_account_save_data_operation: [u8; 6],
    /// $3148: the most a game may extend each account's save data to.
    pub user_account_save_data_size_max: i64,
    /// $3150: the most it may extend that save data's journal to.
    pub user_account_save_data_journal_size_max: i64,
    /// $3158: the most a game may extend the console's save data to.
    pub device_save_data_size_max: i64,
    /// $3160: the most it may extend that save data's journal to.
    pub device_save_data_journal_size_max: i64,
    /// $3168.
    pub temporary_storage_size: i64,
    /// $3170.
    pub cache_storage_size: i64,
    /// $3178.
    pub cache_storage_journal_size: i64,
    /// $3180.
    pub cache_storage_data_and_journal_size_max: i64,
    /// $3188.
    pub cache_storage_index_max: u16,
    /// $318A: reserved.
    pub reserved_318a: u8,
    /// $318B.
    pub runtime_upgrade: u8,
    /// $318C.
    pub supporting_limited_application_licenses: u32,
    /// $3190 to $3FFF: the fields later firmware added, from PlayLogQueryableApplicationId on.
    pub rest: Vec<u8>,
}

/// One language's name and publisher in a NACP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NacpTitle {
    /// The title's name, UTF-8 ended by a NUL.
    pub name: [u8; 0x200],
    /// The publisher's name, UTF-8 ended by a NUL.
    pub publisher: [u8; 0x100],
}

/// Reads fixed fields one after another, little-endian.
struct Fields<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Fields<'_> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let field = self.bytes[self.at..self.at + N].try_into().expect("a field inside the NACP");
        self.at += N;
        field
    }

    fn u8(&mut self) -> u8 {
        self.take::<1>()[0]
    }

    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.take())
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take())
    }

    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.take())
    }

    fn i64(&mut self) -> i64 {
        i64::from_le_bytes(self.take())
    }
}

impl HeaderReader for Nacp {
    /// Reads a `control.nacp`: exactly $4000 bytes, its displayed version ASCII ended by a NUL.
    /// Nothing else in it marks it as a NACP.
    fn read(file: &[u8]) -> Option<Self> {
        if file.len() != NACP {
            return None;
        }
        let display_version = &file[0x3060..0x3070];
        let end = display_version.iter().position(|&byte| byte == 0)?;
        if !display_version[..end].iter().all(|byte| (0x20..=0x7E).contains(byte)) {
            return None;
        }
        let mut f = Fields { bytes: file, at: 0 };
        let titles = (0..16).map(|_| NacpTitle { name: f.take(), publisher: f.take() }).collect();
        Some(Nacp {
            titles,
            isbn: f.take(),
            startup_user_account: f.u8(),
            user_account_switch_lock: f.u8(),
            add_on_content_registration_type: f.u8(),
            attribute_flag: f.u32(),
            supported_language_flag: f.u32(),
            parental_control_flag: f.u32(),
            screenshot: f.u8(),
            video_capture: f.u8(),
            data_loss_confirmation: f.u8(),
            play_log_policy: f.u8(),
            presence_group_id: f.u64(),
            rating_age: f.take(),
            display_version: f.take(),
            add_on_content_base_id: f.u64(),
            save_data_owner_id: f.u64(),
            user_account_save_data_size: f.i64(),
            user_account_save_data_journal_size: f.i64(),
            device_save_data_size: f.i64(),
            device_save_data_journal_size: f.i64(),
            bcat_delivery_cache_storage_size: f.i64(),
            application_error_code_category: f.take(),
            local_communication_ids: std::array::from_fn(|_| f.u64()),
            logo_type: f.u8(),
            logo_handling: f.u8(),
            runtime_add_on_content_install: f.u8(),
            runtime_parameter_delivery: f.u8(),
            appropriate_age_for_china: f.u8(),
            reserved_30f5: f.u8(),
            crash_report: f.u8(),
            hdcp: f.u8(),
            seed_for_pseudo_device_id: f.u64(),
            bcat_passphrase: f.take(),
            startup_user_account_option: f.u8(),
            reserved_for_user_account_save_data_operation: f.take(),
            user_account_save_data_size_max: f.i64(),
            user_account_save_data_journal_size_max: f.i64(),
            device_save_data_size_max: f.i64(),
            device_save_data_journal_size_max: f.i64(),
            temporary_storage_size: f.i64(),
            cache_storage_size: f.i64(),
            cache_storage_journal_size: f.i64(),
            cache_storage_data_and_journal_size_max: f.i64(),
            cache_storage_index_max: f.u16(),
            reserved_318a: f.u8(),
            runtime_upgrade: f.u8(),
            supporting_limited_application_licenses: f.u32(),
            rest: file[NACP_NAMED..].to_vec(),
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(NACP);
        for title in &self.titles {
            b.extend_from_slice(&title.name);
            b.extend_from_slice(&title.publisher);
        }
        b.extend_from_slice(&self.isbn);
        b.extend_from_slice(&[
            self.startup_user_account,
            self.user_account_switch_lock,
            self.add_on_content_registration_type,
        ]);
        for word in [self.attribute_flag, self.supported_language_flag, self.parental_control_flag] {
            b.extend_from_slice(&word.to_le_bytes());
        }
        b.extend_from_slice(&[
            self.screenshot,
            self.video_capture,
            self.data_loss_confirmation,
            self.play_log_policy,
        ]);
        b.extend_from_slice(&self.presence_group_id.to_le_bytes());
        b.extend_from_slice(&self.rating_age);
        b.extend_from_slice(&self.display_version);
        b.extend_from_slice(&self.add_on_content_base_id.to_le_bytes());
        b.extend_from_slice(&self.save_data_owner_id.to_le_bytes());
        for size in [
            self.user_account_save_data_size,
            self.user_account_save_data_journal_size,
            self.device_save_data_size,
            self.device_save_data_journal_size,
            self.bcat_delivery_cache_storage_size,
        ] {
            b.extend_from_slice(&size.to_le_bytes());
        }
        b.extend_from_slice(&self.application_error_code_category);
        for id in self.local_communication_ids {
            b.extend_from_slice(&id.to_le_bytes());
        }
        b.extend_from_slice(&[
            self.logo_type,
            self.logo_handling,
            self.runtime_add_on_content_install,
            self.runtime_parameter_delivery,
            self.appropriate_age_for_china,
            self.reserved_30f5,
            self.crash_report,
            self.hdcp,
        ]);
        b.extend_from_slice(&self.seed_for_pseudo_device_id.to_le_bytes());
        b.extend_from_slice(&self.bcat_passphrase);
        b.push(self.startup_user_account_option);
        b.extend_from_slice(&self.reserved_for_user_account_save_data_operation);
        for size in [
            self.user_account_save_data_size_max,
            self.user_account_save_data_journal_size_max,
            self.device_save_data_size_max,
            self.device_save_data_journal_size_max,
            self.temporary_storage_size,
            self.cache_storage_size,
            self.cache_storage_journal_size,
            self.cache_storage_data_and_journal_size_max,
        ] {
            b.extend_from_slice(&size.to_le_bytes());
        }
        b.extend_from_slice(&self.cache_storage_index_max.to_le_bytes());
        b.extend_from_slice(&[self.reserved_318a, self.runtime_upgrade]);
        b.extend_from_slice(&self.supporting_limited_application_licenses.to_le_bytes());
        b.extend_from_slice(&self.rest);
        b
    }
}

impl Nacp {
    /// $3215, TitlesDataFormat, from 21.0.0: 0 where [`titles`](Nacp::titles) are sixteen
    /// languages' names as they are, and 1 where the area holds them compressed. 0 before 21.0.0,
    /// which left the byte reserved.
    #[must_use]
    pub fn titles_data_format(&self) -> u8 {
        self.rest[TITLES_DATA_FORMAT - NACP_NAMED]
    }

    /// The name and the publisher in language slot `slot`, as text: UTF-8 up to the first NUL,
    /// and `None` where that is nothing or not UTF-8. `None` for both where the titles are
    /// compressed.
    #[must_use]
    pub fn title(&self, slot: usize) -> (Option<String>, Option<String>) {
        let Some(title) = self.titles.get(slot).filter(|_| self.titles_data_format() == 0) else {
            return (None, None);
        };
        (c_string(&title.name), c_string(&title.publisher))
    }

    /// The version the console shows, `1.0.2`. `None` where it is empty.
    #[must_use]
    pub fn display_version_text(&self) -> Option<String> {
        c_string(&self.display_version)
    }
}

/// UTF-8 up to the first NUL, and `None` where that is nothing or not UTF-8.
fn c_string(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|&byte| byte == 0).unwrap_or(bytes.len());
    String::from_utf8(bytes[..end].to_vec()).ok().filter(|text| !text.is_empty())
}

/// A little-endian 32-bit number at `at`.
fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// A little-endian 64-bit number at `at`.
fn le64(b: &[u8], at: usize) -> u64 {
    u64::from(le32(b, at)) | u64::from(le32(b, at + 4)) << 32
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;
    use one_saves::dcbor::{CBOR, Map};

    use super::{APPLICATION, Cnmt, Nacp};
    use crate::headers::NoMedium;
    use crate::headers::values::slug;

    /// The headers a `switch` medium is read from: the application's CNMT, and its NACP where the
    /// caller has it.
    #[derive(Debug, Clone, Copy)]
    pub struct Sources<'a> {
        /// The application's packaged content meta, from its meta NCA.
        pub cnmt: &'a Cnmt,
        /// The application's `control.nacp`, from its control NCA.
        pub nacp: Option<&'a Nacp>,
    }

    /// The language tag of each of the NACP's sixteen slots, as the page gives them.
    const LANGUAGES: [&str; 16] = [
        "en-US", "en-GB", "ja", "fr", "de", "es-419", "es", "it", "nl", "fr-CA", "pt", "ru", "ko", "zh-Hant",
        "zh-Hans", "pt-BR",
    ];

    /// The `switch` medium an application's CNMT and NACP describe, keys 8 to 17 as the page
    /// defines them.
    ///
    /// `title_id`, `version` and `required_system` are the CNMT's, the last from its application
    /// header. The rest are the NACP's, and are left out without one. `names` and `publishers`
    /// leave out an empty slot, and are left out where the NACP keeps its titles compressed, as
    /// 21.0.0 lets it. `save_owner_id` is left out where it is 0, which is no title. `account` is
    /// left out for a value switchbrew does not list. `user_save` and `device_save` are left out
    /// where their size is 0, since the console then makes no such save data, and where a size is
    /// negative. Each maximum is written where it is above 0.
    ///
    /// `save` is left out. A card's is an empty array and an eShop title's is absent, and neither
    /// file says which one it came from: a caller that read them off a card sets it. Every Switch
    /// has a clock of its own, so `clock` is absent.
    ///
    /// It is a `TryFrom` because a CNMT need not be an application's: a patch's, an add-on's or the
    /// system's gives [`NoMedium`].
    impl TryFrom<Sources<'_>> for Medium {
        type Error = NoMedium;

        fn try_from(sources: Sources<'_>) -> Result<Medium, NoMedium> {
            let cnmt = sources.cnmt;
            if cnmt.content_meta_type != APPLICATION {
                return Err(NoMedium("the CNMT is not an application's"));
            }
            let mut medium = Medium::new(slug("switch")).kind_key(8, cnmt.id).kind_key(9, cnmt.version);
            if let Some(application) = cnmt.application() {
                medium = medium.kind_key(17, application.required_system_version);
            }
            let Some(nacp) = sources.nacp else { return Ok(medium) };
            if let Some(version) = nacp.display_version_text() {
                medium = medium.kind_key(10, version);
            }
            let mut names = Map::new();
            let mut publishers = Map::new();
            for (slot, tag) in LANGUAGES.iter().enumerate() {
                let (name, publisher) = nacp.title(slot);
                if let Some(name) = name {
                    names.insert(*tag, name);
                }
                if let Some(publisher) = publisher {
                    publishers.insert(*tag, publisher);
                }
            }
            for (key, map) in [(11, names), (12, publishers)] {
                if !map.is_empty() {
                    medium = medium.kind_key(key, map);
                }
            }
            if nacp.save_data_owner_id != 0 {
                medium = medium.kind_key(13, nacp.save_data_owner_id);
            }
            let account = match nacp.startup_user_account {
                0 => Some("none"),
                1 => Some("required"),
                2 => Some("required-with-nsa"),
                _ => None,
            };
            if let Some(account) = account {
                medium = medium.kind_key(14, account);
            }
            let user = save_data(
                nacp.user_account_save_data_size,
                nacp.user_account_save_data_journal_size,
                nacp.user_account_save_data_size_max,
                nacp.user_account_save_data_journal_size_max,
            );
            let device = save_data(
                nacp.device_save_data_size,
                nacp.device_save_data_journal_size,
                nacp.device_save_data_size_max,
                nacp.device_save_data_journal_size_max,
            );
            for (key, save) in [(15, user), (16, device)] {
                if let Some(save) = save {
                    medium = medium.kind_key(key, save);
                }
            }
            Ok(medium)
        }
    }

    /// One kind of save data, as the page's `save-data` map: its size and its journal's, and the
    /// most each may grow to where that is above 0. `None` where the size is 0, or it or its
    /// journal's is negative.
    fn save_data(size: i64, journal: i64, size_max: i64, journal_max: i64) -> Option<CBOR> {
        let size = u64::try_from(size).ok().filter(|&size| size > 0)?;
        let mut map = Map::new();
        map.insert(0u64, size);
        map.insert(1u64, u64::try_from(journal).ok()?);
        for (key, max) in [(2u64, size_max), (3, journal_max)] {
            if let Some(max) = u64::try_from(max).ok().filter(|&max| max > 0) {
                map.insert(key, max);
            }
        }
        Some(map.into())
    }
}

#[cfg(feature = "medium")]
pub use medium::Sources;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// Breath of the Wild's title ID.
    pub(super) const ZELDA: u64 = 0x0100_7EF0_0011_E000;

    /// An application's CNMT: its ID and version, the system it needs, and `contents` NCAs.
    pub(super) fn application(id: u64, version: u32, required_system: u32, contents: u16) -> Vec<u8> {
        let mut cnmt = vec![0u8; CNMT_HEADER];
        cnmt[..8].copy_from_slice(&id.to_le_bytes());
        cnmt[8..12].copy_from_slice(&version.to_le_bytes());
        cnmt[0x0C] = APPLICATION;
        cnmt[0x0E] = 0x10;
        cnmt[0x10..0x12].copy_from_slice(&contents.to_le_bytes());
        cnmt.extend_from_slice(&(id + 0x800).to_le_bytes());
        cnmt.extend_from_slice(&required_system.to_le_bytes());
        cnmt.extend_from_slice(&0u32.to_le_bytes());
        for n in 0..contents {
            let mut info = [0u8; CONTENT_INFO];
            info[..0x20].fill(0x11);
            info[0x20..0x30].fill(u8::try_from(n).unwrap());
            info[0x30..0x35].copy_from_slice(&[0x00, 0x10, 0x00, 0x00, 0x01]);
            info[0x36] = u8::try_from(n).unwrap();
            cnmt.extend_from_slice(&info);
        }
        cnmt.extend_from_slice(&[0xDD; DIGEST]);
        cnmt
    }

    /// A NACP with these names and publishers in their slots, this displayed version, and the
    /// rest as Breath of the Wild has it.
    pub(super) fn nacp(titles: &[(usize, &str, &str)], display_version: &str) -> Vec<u8> {
        let mut nacp = vec![0u8; NACP];
        for &(slot, name, publisher) in titles {
            nacp[slot * 0x300..][..name.len()].copy_from_slice(name.as_bytes());
            nacp[slot * 0x300 + 0x200..][..publisher.len()].copy_from_slice(publisher.as_bytes());
        }
        nacp[0x3025] = 1;
        nacp[0x3060..][..display_version.len()].copy_from_slice(display_version.as_bytes());
        nacp[0x3078..0x3080].copy_from_slice(&ZELDA.to_le_bytes());
        nacp[0x3080..0x3088].copy_from_slice(&0x0040_0000i64.to_le_bytes());
        nacp[0x3088..0x3090].copy_from_slice(&0x0010_0000i64.to_le_bytes());
        nacp[0x3168..0x3170].copy_from_slice(&0x0100_0000i64.to_le_bytes());
        nacp[0x3400] = 1;
        nacp
    }

    #[test]
    fn a_cnmt_reads_its_tables() {
        let bytes = application(ZELDA, 0x0003_0000, 0x0400_0000, 3);
        let cnmt: Cnmt = read_back(&bytes);
        assert_eq!((cnmt.id, cnmt.version, cnmt.contents.len()), (ZELDA, 0x0003_0000, 3));
        let application = cnmt.application().unwrap();
        assert_eq!((application.patch_id, application.required_system_version), (ZELDA + 0x800, 0x0400_0000));
        assert_eq!(cnmt.contents[2].content_type, 2);
        assert_eq!(cnmt.contents[0].size_bytes(), 0x01_0000_1000);
        assert_eq!(cnmt.digest, [0xDD; 32]);
    }

    #[test]
    fn a_patch_keeps_its_extended_data() {
        let mut patch = vec![0u8; CNMT_HEADER];
        patch[..8].copy_from_slice(&(ZELDA + 0x800).to_le_bytes());
        patch[0x0C] = 0x81;
        patch[0x0E] = 0x18;
        let mut extended = [0u8; 0x18];
        extended[..8].copy_from_slice(&ZELDA.to_le_bytes());
        extended[0x0C..0x10].copy_from_slice(&0x1Cu32.to_le_bytes());
        patch.extend_from_slice(&extended);
        patch.extend_from_slice(&[0x77; 0x1C]);
        patch.extend_from_slice(&[0xDD; DIGEST]);
        let cnmt: Cnmt = read_back(&patch);
        assert_eq!((cnmt.extended_data.len(), cnmt.application()), (0x1C, None));
    }

    #[test]
    fn what_is_not_a_cnmt_is_not_read() {
        let bytes = application(ZELDA, 0, 0, 2);
        let mut kind = bytes.clone();
        kind[0x0C] = 0x42;
        assert_eq!(Cnmt::read(&kind), None, "a content meta type switchbrew does not list");
        assert_eq!(Cnmt::read(&bytes[..bytes.len() - 1]), None, "a byte short");
        assert_eq!(Cnmt::read(&[&bytes[..], &[0]].concat()), None, "a byte long");
        assert_eq!(Cnmt::read(&bytes[..0x1F]), None);
    }

    #[test]
    fn any_cnmt_read_gives_its_bytes_back() {
        round_trips::<Cnmt>(1000, |noise: &mut Noise| {
            let kind = [0x01, 0x03, 0x80, 0x81, 0x82, 0x83, 0x84][usize::from(noise.byte()) % 7];
            let extended = [0usize, 4, 0x10, 0x18, 0x10, 0x10, 0x20]
                [[0x01, 0x03, 0x80, 0x81, 0x82, 0x83, 0x84].iter().position(|&k| k == kind).unwrap()];
            let contents = usize::from(noise.byte() % 4);
            let metas = usize::from(noise.byte() % 3);
            let data = usize::from(noise.byte() % 64);
            let mut header = noise.bytes(CNMT_HEADER);
            header[0x0C] = kind;
            header[0x0E..0x10].copy_from_slice(&u16::try_from(extended).unwrap().to_le_bytes());
            header[0x10..0x12].copy_from_slice(&u16::try_from(contents).unwrap().to_le_bytes());
            header[0x12..0x14].copy_from_slice(&u16::try_from(metas).unwrap().to_le_bytes());
            let mut extended_header = noise.bytes(extended);
            let at = match kind {
                0x03 => Some(0),
                0x81 => Some(0x0C),
                0x83 => Some(0x08),
                0x84 => Some(0x14),
                _ => None,
            };
            let data = at.map_or(0, |at| {
                extended_header[at..at + 4].copy_from_slice(&u32::try_from(data).unwrap().to_le_bytes());
                data
            });
            let tables = noise.bytes(contents * CONTENT_INFO + metas * CONTENT_META_INFO + data + DIGEST);
            [header, extended_header, tables].concat()
        });
    }

    #[test]
    fn a_nacp_reads_its_fields_where_switchbrew_puts_them() {
        let bytes = nacp(&[(0, "The Legend of Zelda", "Nintendo"), (2, "ゼルダの伝説", "任天堂")], "1.0.0");
        let nacp: Nacp = read_back(&bytes);
        assert_eq!(nacp.title(0), (Some("The Legend of Zelda".into()), Some("Nintendo".into())));
        assert_eq!(nacp.title(2), (Some("ゼルダの伝説".into()), Some("任天堂".into())));
        assert_eq!(nacp.title(1), (None, None));
        assert_eq!(nacp.display_version_text().as_deref(), Some("1.0.0"));
        assert_eq!((nacp.startup_user_account, nacp.save_data_owner_id), (1, ZELDA));
        assert_eq!(nacp.user_account_save_data_size, 0x0040_0000);
        assert_eq!(nacp.temporary_storage_size, 0x0100_0000);
        assert_eq!(nacp.rest[0x3400 - 0x3190], 1);
        // From 21.0.0 the titles can be compressed, and then are not read as text.
        let mut compressed = bytes;
        compressed[0x3215] = 1;
        assert_eq!(read_back::<Nacp>(&compressed).title(0), (None, None));
    }

    #[test]
    fn what_is_not_a_nacp_is_not_read() {
        let bytes = nacp(&[], "1.0.0");
        assert_eq!(Nacp::read(&bytes[..NACP - 1]), None);
        assert_eq!(Nacp::read(&[&bytes[..], &[0]].concat()), None);
        assert_eq!(Nacp::read(&vec![0xFF; NACP]), None, "no NUL ends the displayed version");
        let mut control = bytes;
        control[0x3061] = 0x07;
        assert_eq!(Nacp::read(&control), None, "a control character in the displayed version");
    }

    #[test]
    fn any_nacp_read_gives_its_bytes_back() {
        round_trips::<Nacp>(200, |noise: &mut Noise| {
            let mut bytes = noise.bytes(NACP);
            let len = usize::from(noise.byte() % 16);
            for byte in &mut bytes[0x3060..0x3060 + len] {
                *byte = b'0' + noise.byte() % 10;
            }
            bytes[0x3060 + len] = 0;
            bytes
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;
        use one_saves::dcbor::{CBOR, Map};

        use super::{ZELDA, application, nacp};
        use crate::headers::NoMedium;
        use crate::headers::switch::{Cnmt, Nacp, Sources};
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(cnmt: &[u8], nacp: Option<&[u8]>) -> Medium {
            let cnmt: Cnmt = read_back(cnmt);
            let nacp: Option<Nacp> = nacp.map(read_back);
            let medium = Medium::try_from(Sources { cnmt: &cnmt, nacp: nacp.as_ref() }).expect("a medium");
            conforms(&medium);
            medium
        }

        fn map(entries: &[(CBOR, CBOR)]) -> CBOR {
            let mut map = Map::new();
            for (key, value) in entries {
                map.insert(key.clone(), value.clone());
            }
            map.into()
        }

        #[test]
        fn breath_of_the_wild_gives_the_pages_example_and_the_rest() {
            let cnmt = application(ZELDA, 0, 0x0400_0000, 3);
            let nacp =
                nacp(&[(0, "The Legend of Zelda", "Nintendo"), (2, "ゼルダの伝説", "任天堂")], "1.0.0");
            let user = map(&[(0u64.into(), 0x0040_0000u64.into()), (1u64.into(), 0x0010_0000u64.into())]);
            let expected = Medium::new(slug("switch"))
                .kind_key(8, ZELDA)
                .kind_key(9, 0u64)
                .kind_key(10, "1.0.0")
                .kind_key(
                    11,
                    map(&[
                        ("en-US".into(), "The Legend of Zelda".into()),
                        ("ja".into(), "ゼルダの伝説".into()),
                    ]),
                )
                .kind_key(12, map(&[("en-US".into(), "Nintendo".into()), ("ja".into(), "任天堂".into())]))
                .kind_key(13, ZELDA)
                .kind_key(14, "required")
                .kind_key(15, user)
                .kind_key(17, 0x0400_0000u64);
            assert_eq!(medium(&cnmt, Some(&nacp)), expected);
            // The CNMT alone.
            let alone =
                Medium::new(slug("switch")).kind_key(8, ZELDA).kind_key(9, 0u64).kind_key(17, 0x0400_0000u64);
            assert_eq!(medium(&cnmt, None), alone);
        }

        #[test]
        fn save_data_the_console_makes_and_may_extend() {
            let mut bytes = nacp(&[], "");
            // No user account needed, and no save data for one.
            bytes[0x3025] = 0;
            bytes[0x3080..0x3090].fill(0);
            bytes[0x3090..0x3098].copy_from_slice(&0x8000i64.to_le_bytes());
            bytes[0x3098..0x30A0].copy_from_slice(&0x4000i64.to_le_bytes());
            bytes[0x3158..0x3160].copy_from_slice(&0x0010_0000i64.to_le_bytes());
            bytes[0x3078..0x3080].fill(0);
            let device = map(&[
                (0u64.into(), 0x8000u64.into()),
                (1u64.into(), 0x4000u64.into()),
                (2u64.into(), 0x0010_0000u64.into()),
            ]);
            let medium = medium(&application(ZELDA, 0x0001_0000, 0, 0), Some(&bytes));
            assert_eq!(medium.kind_keys.get(&14), Some(&"none".into()));
            assert_eq!((medium.kind_keys.get(&15), medium.kind_keys.get(&16)), (None, Some(&device)));
            assert_eq!((medium.kind_keys.get(&10), medium.kind_keys.get(&13)), (None, None));
        }

        #[test]
        fn a_patch_is_no_medium() {
            let mut patch = application(ZELDA + 0x800, 0x0001_0000, 0, 0);
            patch[0x0C] = 0x81;
            let cnmt: Cnmt = read_back(&patch);
            assert!(matches!(Medium::try_from(Sources { cnmt: &cnmt, nacp: None }), Err(NoMedium(_))));
        }
    }
}
