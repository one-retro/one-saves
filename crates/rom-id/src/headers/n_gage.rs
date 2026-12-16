//! N-Gage: the UIDs an application opens with, the header of the SIS file that installs one, and
//! the [`n-gage`](https://docs.1retro.com/specifications/media/n-gage/) medium they describe.
//!
//! An N-Gage game is a Symbian OS 6.1 application, an `.app` file sold on a memory card or
//! installed from a SIS file. Every Symbian file opens with three UIDs and a checksum of them. An
//! application's first UID says it is a library, its second that it is an application, and its
//! third is the application's own: what identifies the game. A SIS file opens with UIDs too, the
//! first of them the application's, and its header goes on to give a version.
//!
//! Symbian's `TCheckedUid` defines the UIDs and their checksum. [plptools](https://sources.debian.org/data/main/p/plptools/0.12-5/doc/api/SISFileHeader.html)
//! reads a SIS file's header for EPOC release 5, and Alexander Thoukydides's
//! [SIS file format](https://thoukydides.github.io/riscos-psifs/sis.html) adds the fields release
//! 6, the N-Gage's, puts after them. The two agree where both describe a field, but on the
//! installation drive: plptools reads four bytes there, and Thoukydides two and the number of
//! capabilities. This follows Thoukydides, whose layout is release 6's.

use super::HeaderReader;

/// The first UID of a library, which an application is in Symbian OS 6.
const KUID_DYNAMIC_LIBRARY: u32 = 0x1000_0079;
/// The second UID of an application.
const KUID_APP: u32 = 0x1000_39CE;
/// What an executable image's header holds after its UIDs.
const EPOC: &[u8; 4] = b"EPOC";
/// A SIS file's second UID for EPOC releases 3 to 5.
const SIS_UID2_ER5: u32 = 0x1000_006D;
/// A SIS file's second UID for EPOC release 6.
const SIS_UID2_ER6: u32 = 0x1000_3A12;
/// A SIS file's third UID.
const SIS_UID3: u32 = 0x1000_0419;
/// A SIS file's first UID where it installs no application.
const SIS_NO_APPLICATION: u32 = 0x1000_0000;
/// A SIS file header's length up to release 5.
const SIS_ER5_LEN: usize = 68;
/// A SIS file header's length in release 6.
const SIS_ER6_LEN: usize = 100;

/// The UIDs an application file opens with, and their checksum: its first sixteen bytes.
///
/// ```
/// use rom_id::headers::{HeaderReader, n_gage::AppUids};
///
/// let mut app = vec![0u8; 0x7C];
/// let uids = AppUids::new(0x1000_0079, 0x1000_39CE, 0x1000_5B91);
/// app[..16].copy_from_slice(&uids.to_bytes());
/// app[16..20].copy_from_slice(b"EPOC");
/// assert_eq!(AppUids::read(&app).map(|uids| uids.uid3), Some(0x1000_5B91));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppUids {
    /// The first UID: $10000079, a library.
    pub uid1: u32,
    /// The second UID: $100039CE, an application.
    pub uid2: u32,
    /// The third UID: the application's own.
    pub uid3: u32,
    /// The checksum of the three: see [`uid_checksum`].
    pub checksum: u32,
}

impl HeaderReader for AppUids {
    /// Reads the UIDs at the start of an application, an `.app` file.
    ///
    /// They have to name a library and an application, and their checksum has to hold, as
    /// Symbian's loader checks. The executable image's header goes on with `EPOC`, which the
    /// reader looks at and does not keep.
    fn read(file: &[u8]) -> Option<Self> {
        let word = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?));
        let uids = AppUids { uid1: word(0)?, uid2: word(4)?, uid3: word(8)?, checksum: word(12)? };
        let application = uids.uid1 == KUID_DYNAMIC_LIBRARY && uids.uid2 == KUID_APP;
        let checked = uids.checksum == uid_checksum(&file[..12]);
        (application && checked && file.get(16..20) == Some(EPOC.as_slice())).then_some(uids)
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        [self.uid1, self.uid2, self.uid3, self.checksum].iter().flat_map(|uid| uid.to_le_bytes()).collect()
    }
}

impl AppUids {
    /// Three UIDs and the checksum Symbian gives them.
    #[must_use]
    pub fn new(uid1: u32, uid2: u32, uid3: u32) -> Self {
        let bytes: Vec<u8> = [uid1, uid2, uid3].iter().flat_map(|uid| uid.to_le_bytes()).collect();
        AppUids { uid1, uid2, uid3, checksum: uid_checksum(&bytes) }
    }
}

/// The checksum Symbian keeps after three UIDs, as `TCheckedUid` and plptools compute it: the
/// CRC-16 of the bytes at even offsets in the low half, and of those at odd offsets in the high
/// half.
#[must_use]
pub fn uid_checksum(uids: &[u8]) -> u32 {
    let crc = |parity: usize| uids.iter().skip(parity).step_by(2).fold(0u16, |crc, &byte| crc16(crc, byte));
    (u32::from(crc(1)) << 16) | u32::from(crc(0))
}

/// One byte into a CRC-16 of polynomial $1021, most significant bit first, as Symbian's
/// `Mem::Crc` computes it.
fn crc16(crc: u16, byte: u8) -> u16 {
    let mut crc = crc ^ (u16::from(byte) << 8);
    for _ in 0..8 {
        crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x1021 } else { crc << 1 };
    }
    crc
}

/// A SIS file's header: 68 bytes up to EPOC release 5, and 100 in release 6.
///
/// The second and third UIDs are always what [`read`](HeaderReader::read) checks for, but the
/// second differs by release, so both are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SisHeader {
    /// $00: the UID of the application the file installs, or $10000000 for none.
    pub uid1: u32,
    /// $04: $1000006D for EPOC releases 3 to 5, $10003A12 for release 6.
    pub uid2: u32,
    /// $08: $10000419, a SIS file.
    pub uid3: u32,
    /// $0C: the checksum of the three UIDs: see [`uid_checksum`].
    pub uid4: u32,
    /// $10: the CRC-16 of the file but this field and any signature.
    pub checksum: u16,
    /// $12: how many languages the file installs in.
    pub languages: u16,
    /// $14: how many files it installs.
    pub files: u16,
    /// $16: how many other components it requires.
    pub requisites: u16,
    /// $18: the language it was installed in, which the installer writes.
    pub installation_language: u16,
    /// $1A: how many files were installed, which the installer writes.
    pub installation_files: u16,
    /// $1C: the drive it was installed on, which the installer writes.
    pub installation_drive: u16,
    /// $1E: how many capabilities it declares, in release 6.
    pub capabilities: u16,
    /// $20: the version of the installer it was made for.
    pub installer_version: u32,
    /// $24: its options.
    pub options: u16,
    /// $26: its type: an application, a system component, an option, and so on.
    pub kind: u16,
    /// $28: the application's major version.
    pub major: u16,
    /// $2A: the application's minor version.
    pub minor: u16,
    /// $2C: the variant, usually 0, which a component another one requires uses.
    pub variant: u32,
    /// $30: where the languages are.
    pub languages_pointer: u32,
    /// $34: where the file records are.
    pub files_pointer: u32,
    /// $38: where the requisites are.
    pub requisites_pointer: u32,
    /// $3C: where the certificates are.
    pub certificates_pointer: u32,
    /// $40: where the component's name is.
    pub component_name_pointer: u32,
    /// $44 to $63, release 6's fields.
    pub er6: Option<SisEr6>,
}

/// The fields a release 6 SIS file's header has after release 5's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SisEr6 {
    /// $44: where the signature is.
    pub signature_pointer: u32,
    /// $48: where the capabilities are.
    pub capabilities_pointer: u32,
    /// $4C: the space it takes installed.
    pub installed_space: u32,
    /// $50: the most space it can take installed.
    pub maximum_installed_space: u32,
    /// $54: sixteen bytes kept for later.
    pub reserved: [u8; 16],
}

impl HeaderReader for SisHeader {
    /// Reads the header at the start of a SIS file, of EPOC release 3 to 6.
    ///
    /// The second and third UIDs have to say SIS, and their checksum has to hold, as plptools
    /// checks.
    fn read(file: &[u8]) -> Option<Self> {
        let word = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?));
        let half = |at: usize| Some(u16::from_le_bytes(file.get(at..at + 2)?.try_into().ok()?));
        let (uid2, uid3, uid4) = (word(4)?, word(8)?, word(12)?);
        let er6 = match uid2 {
            SIS_UID2_ER5 => false,
            SIS_UID2_ER6 => true,
            _ => return None,
        };
        if uid3 != SIS_UID3 || uid4 != uid_checksum(&file[..12]) {
            return None;
        }
        file.get(..if er6 { SIS_ER6_LEN } else { SIS_ER5_LEN })?;
        let er6 = er6
            .then(|| {
                Some(SisEr6 {
                    signature_pointer: word(0x44)?,
                    capabilities_pointer: word(0x48)?,
                    installed_space: word(0x4C)?,
                    maximum_installed_space: word(0x50)?,
                    reserved: file.get(0x54..0x64)?.try_into().ok()?,
                })
            })
            .flatten();
        Some(SisHeader {
            uid1: word(0)?,
            uid2,
            uid3,
            uid4,
            checksum: half(0x10)?,
            languages: half(0x12)?,
            files: half(0x14)?,
            requisites: half(0x16)?,
            installation_language: half(0x18)?,
            installation_files: half(0x1A)?,
            installation_drive: half(0x1C)?,
            capabilities: half(0x1E)?,
            installer_version: word(0x20)?,
            options: half(0x24)?,
            kind: half(0x26)?,
            major: half(0x28)?,
            minor: half(0x2A)?,
            variant: word(0x2C)?,
            languages_pointer: word(0x30)?,
            files_pointer: word(0x34)?,
            requisites_pointer: word(0x38)?,
            certificates_pointer: word(0x3C)?,
            component_name_pointer: word(0x40)?,
            er6,
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(SIS_ER6_LEN);
        for word in [self.uid1, self.uid2, self.uid3, self.uid4] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        for half in [
            self.checksum,
            self.languages,
            self.files,
            self.requisites,
            self.installation_language,
            self.installation_files,
            self.installation_drive,
            self.capabilities,
        ] {
            bytes.extend_from_slice(&half.to_le_bytes());
        }
        bytes.extend_from_slice(&self.installer_version.to_le_bytes());
        for half in [self.options, self.kind, self.major, self.minor] {
            bytes.extend_from_slice(&half.to_le_bytes());
        }
        for word in [
            self.variant,
            self.languages_pointer,
            self.files_pointer,
            self.requisites_pointer,
            self.certificates_pointer,
            self.component_name_pointer,
        ] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        if let Some(er6) = self.er6 {
            for word in [
                er6.signature_pointer,
                er6.capabilities_pointer,
                er6.installed_space,
                er6.maximum_installed_space,
            ] {
                bytes.extend_from_slice(&word.to_le_bytes());
            }
            bytes.extend_from_slice(&er6.reserved);
        }
        bytes
    }
}

impl SisHeader {
    /// The UID of the application the file installs: `None` for $10000000, which says it
    /// installs none.
    #[must_use]
    pub fn application_uid(&self) -> Option<u32> {
        (self.uid1 != SIS_NO_APPLICATION).then_some(self.uid1)
    }

    /// The version, as the page writes it: major, minor and variant in decimal.
    #[must_use]
    pub fn version(&self) -> String {
        format!("{}.{}.{}", self.major, self.minor, self.variant)
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::{AppUids, SisHeader};
    use crate::headers::values::slug;

    /// The `n-gage` medium an application's UIDs describe: its UID3, and no version, which an
    /// application holds nowhere the page names. A UID of 0, which no application has, is left
    /// out.
    impl From<&AppUids> for Medium {
        fn from(uids: &AppUids) -> Medium {
            let medium = Medium::new(slug("n-gage"));
            if uids.uid3 == 0 { medium } else { medium.kind_key(8, uids.uid3) }
        }
    }

    /// The `n-gage` medium a SIS file's header describes, keys 8 and 9 as the page defines them.
    /// The UID is left out for a file that installs no application.
    impl From<&SisHeader> for Medium {
        fn from(header: &SisHeader) -> Medium {
            let mut medium = Medium::new(slug("n-gage"));
            if let Some(uid) = header.application_uid().filter(|&uid| uid != 0) {
                medium = medium.kind_key(8, uid);
            }
            medium.kind_key(9, header.version())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// An application's first bytes: its UIDs, `EPOC`, and the rest of an image header.
    fn app(uid3: u32) -> Vec<u8> {
        let mut file = AppUids::new(KUID_DYNAMIC_LIBRARY, KUID_APP, uid3).to_bytes();
        file.extend_from_slice(EPOC);
        file.resize(0x100, 0);
        file
    }

    /// A SIS file's first bytes: a header of release 5 or 6 for `uid1`, version `major.minor`.
    fn sis(uid1: u32, er6: bool, major: u16, minor: u16) -> Vec<u8> {
        let uid2 = if er6 { SIS_UID2_ER6 } else { SIS_UID2_ER5 };
        let mut file = AppUids::new(uid1, uid2, SIS_UID3).to_bytes();
        file.resize(0x200, 0);
        file[0x12..0x14].copy_from_slice(&1u16.to_le_bytes());
        file[0x20..0x24].copy_from_slice(&(if er6 { 200u32 } else { 68 }).to_le_bytes());
        file[0x28..0x2A].copy_from_slice(&major.to_le_bytes());
        file[0x2A..0x2C].copy_from_slice(&minor.to_le_bytes());
        file[0x4C..0x50].copy_from_slice(&0x1234u32.to_le_bytes());
        file
    }

    #[test]
    fn the_uid_checksum_is_symbians() {
        // CRC-16/XMODEM's check value, which is the CRC Symbian's checksum is built from.
        assert_eq!(b"123456789".iter().fold(0, |crc, &byte| crc16(crc, byte)), 0x31C3);
        let uids = AppUids::new(1, 2, 3);
        assert_eq!(uids.checksum, uid_checksum(&uids.to_bytes()[..12]));
    }

    #[test]
    fn an_application_gives_its_third_uid() {
        let uids: AppUids = read_back(&app(0x1000_5B91));
        assert_eq!((uids.uid1, uids.uid2, uids.uid3), (KUID_DYNAMIC_LIBRARY, KUID_APP, 0x1000_5B91));
    }

    #[test]
    fn a_sis_header_is_as_long_as_its_release() {
        let er5: SisHeader = read_back(&sis(0x1000_5B91, false, 1, 2));
        assert_eq!((er5.to_bytes().len(), er5.er6, er5.version()), (68, None, "1.2.0".to_owned()));
        let er6: SisHeader = read_back(&sis(0x1000_5B91, true, 1, 0));
        assert_eq!((er6.to_bytes().len(), er6.er6.map(|er6| er6.installed_space)), (100, Some(0x1234)));
        assert_eq!(
            (er6.application_uid(), er6.languages, er6.installer_version),
            (Some(0x1000_5B91), 1, 200)
        );
        assert_eq!(read_back::<SisHeader>(&sis(SIS_NO_APPLICATION, true, 1, 0)).application_uid(), None);
    }

    #[test]
    fn what_is_not_these_headers_is_not_read() {
        let mut bad = app(0x1000_5B91);
        bad[12] ^= 1;
        assert_eq!(AppUids::read(&bad), None, "a checksum that fails");
        let mut exe = app(0x1000_5B91);
        exe[16..20].copy_from_slice(b"EXE!");
        assert_eq!(AppUids::read(&exe), None, "no image header after the UIDs");
        assert_eq!(AppUids::read(&sis(0x1000_5B91, true, 1, 0)), None, "a SIS file is no application");
        assert_eq!(SisHeader::read(&app(0x1000_5B91)), None, "an application is no SIS file");
        let mut bad = sis(0x1000_5B91, true, 1, 0);
        bad[0] ^= 1;
        assert_eq!(SisHeader::read(&bad), None, "a checksum that fails");
        assert_eq!(SisHeader::read(&sis(0x1000_5B91, true, 1, 0)[..99]), None, "too short");
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<AppUids>(200, |noise: &mut Noise| {
            let uid3 = u32::from_le_bytes(noise.bytes(4).try_into().unwrap());
            let mut file = app(uid3);
            let len = 20 + usize::from(noise.byte());
            file.truncate(len.min(file.len()));
            file
        });
        round_trips::<SisHeader>(500, |noise: &mut Noise| {
            let len = 100 + usize::from(noise.byte() & 0x0F);
            let mut file = noise.bytes(len);
            let release = if noise.byte() & 1 == 0 { SIS_UID2_ER5 } else { SIS_UID2_ER6 };
            let checked = AppUids::new(u32::from(noise.byte()) << 24, release, SIS_UID3).to_bytes();
            file[..16].copy_from_slice(&checked);
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{app, sis};
        use crate::headers::n_gage::{AppUids, SisHeader};
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        #[test]
        fn a_sis_file_gives_the_pages_example() {
            let medium = Medium::from(&read_back::<SisHeader>(&sis(268_458_911, true, 1, 0)));
            conforms(&medium);
            assert_eq!(medium, Medium::new(slug("n-gage")).kind_key(8, 268_458_911u64).kind_key(9, "1.0.0"));
        }

        #[test]
        fn an_application_gives_its_uid_and_no_version() {
            let medium = Medium::from(&read_back::<AppUids>(&app(0x1000_5B91)));
            conforms(&medium);
            assert_eq!(medium, Medium::new(slug("n-gage")).kind_key(8, 0x1000_5B91u64));
        }
    }
}
