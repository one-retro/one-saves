//! `SYSTEM.CNF`, the text file at the root of a PlayStation or PlayStation 2 disc that names the
//! program the console starts, and the [`psx`](https://docs.1retro.com/specifications/media/psx/)
//! or [`ps2`](https://docs.1retro.com/specifications/media/ps2/) medium it describes.
//!
//! Each line reads `KEY = VALUE`. `BOOT` names a PlayStation's boot file and `BOOT2` a PlayStation
//! 2's, which is the only thing in the file that tells the two apart. A PlayStation 2 disc adds
//! `VER`, its software version, and `VMODE`, its video standard. Its input is the file's bytes,
//! which [`iso9660::read_root_file`](crate::iso9660::read_root_file) takes out of the disc.
//!
//! [psx-spx](https://psx-spx.consoledev.net/cdromfileformats/) describes the file, and PCSX2's
//! `GetPS2ElfName` reads it as this does: lines split at line feeds, an assignment's key and value
//! without the spaces around them. [`psx`](super::psx) and [`ps2`](super::ps2) add what the rest of
//! the disc says.

use super::HeaderReader;
use super::values::ascii;

/// A `SYSTEM.CNF`, kept as its bytes beside the assignments read out of them.
///
/// ```
/// use disc_id::headers::{HeaderReader, system_cnf::{SystemCnf, Generation}};
///
/// let file = b"BOOT2 = cdrom0:\\SLUS_200.62;1\r\nVER = 1.00\r\nVMODE = NTSC\r\n";
/// let cnf = SystemCnf::read(file).unwrap();
/// assert_eq!(cnf.generation(), Some(Generation::PlayStation2));
/// assert_eq!((cnf.boot_file().as_deref(), cnf.version()), (Some("SLUS_200.62"), Some("1.00")));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemCnf {
    /// The file's bytes, exactly as read. A line that is not an assignment is kept only here.
    pub bytes: Vec<u8>,
    /// Each line that reads `KEY = VALUE`, in the file's order.
    pub entries: Vec<CnfEntry>,
}

/// One assignment in a `SYSTEM.CNF`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CnfEntry {
    /// What is left of the `=`, without the spaces around it: `BOOT2`.
    pub key: String,
    /// What is right of the `=`, without the spaces around it: `cdrom0:\SLUS_200.62;1`.
    pub value: String,
}

/// Which console a `SYSTEM.CNF` starts a program on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Generation {
    /// A `BOOT` line and no `BOOT2`: a PlayStation disc, the `psx` kind.
    PlayStation,
    /// A `BOOT2` line: a PlayStation 2 disc, the `ps2` kind.
    PlayStation2,
}

/// The video standard `VMODE` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoMode {
    /// `NTSC`, for North America and Japan alike.
    Ntsc,
    /// `PAL`.
    Pal,
}

impl HeaderReader for SystemCnf {
    /// Reads `file` as a `SYSTEM.CNF`: it has to have a `BOOT` or a `BOOT2` line.
    ///
    /// Text that is not UTF-8 is read with each bad byte replaced, so a stray byte in a line the
    /// console never reads does not refuse the file. The bytes are kept as they came either way.
    fn read(file: &[u8]) -> Option<Self> {
        let text = String::from_utf8_lossy(file);
        let entries: Vec<CnfEntry> = text
            .split('\n')
            .filter_map(|line| {
                let (key, value) = line.split_once('=')?;
                let key = trim(key);
                (!key.is_empty()).then(|| CnfEntry { key: key.to_owned(), value: trim(value).to_owned() })
            })
            .collect();
        let cnf = SystemCnf { bytes: file.to_vec(), entries };
        cnf.generation().is_some().then_some(cnf)
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        self.bytes.clone()
    }
}

/// `text` without the white space, carriage returns and NULs around it.
fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\0')
}

impl SystemCnf {
    /// The value of the first line whose key is `key`, compared without regard to case, as this
    /// crate's identification compares them.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|entry| entry.key.eq_ignore_ascii_case(key))
            .map(|entry| entry.value.as_str())
    }

    /// Which console the file starts a program on: a PlayStation 2 where it has a `BOOT2` line,
    /// and a PlayStation where it has a `BOOT` line and no `BOOT2`.
    #[must_use]
    pub fn generation(&self) -> Option<Generation> {
        if self.get("BOOT2").is_some() {
            Some(Generation::PlayStation2)
        } else if self.get("BOOT").is_some() {
            Some(Generation::PlayStation)
        } else {
            None
        }
    }

    /// The line naming the boot file: `BOOT2`'s on a PlayStation 2 disc, `BOOT`'s otherwise.
    #[must_use]
    pub fn boot(&self) -> Option<&str> {
        match self.generation()? {
            Generation::PlayStation2 => self.get("BOOT2"),
            Generation::PlayStation => self.get("BOOT"),
        }
    }

    /// The name of the boot file, as the line writes it: without the device, the folders above
    /// it, the `;1` version or an argument after it. `cdrom:\SLUS_005.94;1` gives `SLUS_005.94`.
    /// `None` where that leaves nothing, or a character that is not printable ASCII.
    #[must_use]
    pub fn boot_file(&self) -> Option<String> {
        file_name(self.boot()?)
    }

    /// `VER`, the software version, as written: `1.00`. `None` where there is no such line, or
    /// it is empty.
    #[must_use]
    pub fn version(&self) -> Option<&str> {
        self.get("VER").filter(|version| !version.is_empty())
    }

    /// The video standard `VMODE` names, `NTSC` or `PAL` in either case.
    #[must_use]
    pub fn video_mode(&self) -> Option<VideoMode> {
        let mode = self.get("VMODE")?;
        if mode.eq_ignore_ascii_case("NTSC") {
            Some(VideoMode::Ntsc)
        } else if mode.eq_ignore_ascii_case("PAL") {
            Some(VideoMode::Pal)
        } else {
            None
        }
    }
}

/// The file a `BOOT` or `BOOT2` value names, without its device, folders, version or argument.
fn file_name(value: &str) -> Option<String> {
    // psx-spx: an argument follows the path after a space.
    let path = value.split_whitespace().next()?;
    let name = path.rsplit(['\\', '/', ':']).next()?;
    let name = name.split(';').next()?;
    ascii(name.as_bytes())
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::{Generation, SystemCnf, VideoMode};
    use crate::headers::NoMedium;
    use crate::headers::values::slug;

    /// The medium `SYSTEM.CNF` alone describes: a `psx` disc's `boot`, or a `ps2` disc's `boot`,
    /// `version` and `video`.
    ///
    /// The licence in a PlayStation's sector 4 gives its `regions`, and a PlayStation 2's volume
    /// descriptor whether it is a DVD: the conversions from [`psx::Sources`] and
    /// [`ps2::Sources`] add those. No header numbers the discs of a set, so
    /// `disc_number` and `disc_count`, which only a database gives, are left out of both kinds.
    /// Neither disc keeps a save or has a clock, so `save` is empty and `clock` absent.
    ///
    /// [`psx::Sources`]: crate::headers::psx::Sources
    /// [`ps2::Sources`]: crate::headers::ps2::Sources
    impl TryFrom<&SystemCnf> for Medium {
        type Error = NoMedium;

        fn try_from(cnf: &SystemCnf) -> Result<Medium, NoMedium> {
            let generation = cnf.generation().ok_or(NoMedium("SYSTEM.CNF has no BOOT or BOOT2 line"))?;
            let kind = match generation {
                Generation::PlayStation => "psx",
                Generation::PlayStation2 => "ps2",
            };
            let mut medium = Medium::new(slug(kind)).save(vec![]);
            if let Some(boot) = cnf.boot_file() {
                medium = medium.kind_key(8, boot);
            }
            if generation == Generation::PlayStation2 {
                if let Some(version) = cnf.version() {
                    medium = medium.kind_key(9, version);
                }
                match cnf.video_mode() {
                    Some(VideoMode::Ntsc) => medium = medium.kind_key(10, "ntsc"),
                    Some(VideoMode::Pal) => medium = medium.kind_key(10, "pal"),
                    None => {}
                }
            }
            Ok(medium)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// Final Fantasy VII's second disc, with the lines every PlayStation disc carries.
    pub(crate) const FF7_DISC_2: &[u8] =
        b"BOOT = cdrom:\\SCUS_941.64;1\r\nTCB = 4\r\nEVENT = 10\r\nSTACK = 801FFFF0\r\n";
    /// A PlayStation 2 disc's three lines.
    pub(crate) const PS2_DISC: &[u8] = b"BOOT2 = cdrom0:\\SLUS_200.62;1\r\nVER = 1.00\r\nVMODE = NTSC\r\n";

    #[test]
    fn a_playstation_disc_names_its_boot_file() {
        let cnf: SystemCnf = read_back(FF7_DISC_2);
        assert_eq!(cnf.generation(), Some(Generation::PlayStation));
        assert_eq!(cnf.boot(), Some("cdrom:\\SCUS_941.64;1"));
        assert_eq!(cnf.boot_file().as_deref(), Some("SCUS_941.64"));
        assert_eq!(cnf.get("stack"), Some("801FFFF0"), "keys are compared without regard to case");
        assert_eq!((cnf.version(), cnf.video_mode()), (None, None));
    }

    #[test]
    fn a_playstation_2_disc_adds_its_version_and_video_mode() {
        let cnf: SystemCnf = read_back(PS2_DISC);
        assert_eq!(cnf.generation(), Some(Generation::PlayStation2));
        assert_eq!(cnf.boot_file().as_deref(), Some("SLUS_200.62"));
        assert_eq!((cnf.version(), cnf.video_mode()), (Some("1.00"), Some(VideoMode::Ntsc)));
        let pal: SystemCnf = read_back(b"BOOT2=cdrom0:\\SCES_500.51;1\nVER=1.01\nVMODE=pal\n");
        assert_eq!(pal.video_mode(), Some(VideoMode::Pal));
    }

    #[test]
    fn the_boot_file_loses_its_device_folders_version_and_argument() {
        let cases: [(&[u8], &str); 5] = [
            (b"BOOT = cdrom:\\abcd_123.45;1 arg", "abcd_123.45"),
            (b"BOOT = cdrom:\\EXE\\SCUS_946.06;1", "SCUS_946.06"),
            (b"BOOT = cdrom:PSX.EXE;1", "PSX.EXE"),
            (b"BOOT2 = cdrom0:\\SLES_123.45", "SLES_123.45"),
            (b"BOOT2 = cdrom0:/SLPM_654.32;2", "SLPM_654.32"),
        ];
        for (file, name) in cases {
            let cnf: SystemCnf = read_back(file);
            assert_eq!(cnf.boot_file().as_deref(), Some(name), "{}", String::from_utf8_lossy(file));
        }
        let empty: SystemCnf = read_back(b"BOOT = cdrom:\\;1");
        assert_eq!(empty.boot_file(), None);
    }

    #[test]
    fn what_is_not_a_system_cnf_is_not_read() {
        assert_eq!(SystemCnf::read(b"VER = 1.00\nVMODE = NTSC\n"), None, "no boot line");
        assert_eq!(SystemCnf::read(b"BOOT cdrom:\\SLUS_005.94;1"), None, "no assignment");
        assert_eq!(SystemCnf::read(b""), None);
        assert!(SystemCnf::read(b"\xFF\xFE\nBOOT = cdrom:\\SLUS_005.94;1\n\0\0").is_some(), "stray bytes");
    }

    #[test]
    fn any_file_read_gives_its_bytes_back() {
        round_trips::<SystemCnf>(500, |noise: &mut Noise| {
            let len = usize::from(noise.byte());
            let mut file = noise.bytes(len);
            let line: &[u8] = if noise.byte() & 1 == 0 { b"\nBOOT = cdrom:\\X;1\n" } else { b"\nboot2=y\n" };
            let at = usize::from(noise.byte()).min(len);
            file.splice(at..at, line.iter().copied());
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{FF7_DISC_2, PS2_DISC};
        use crate::headers::system_cnf::{CnfEntry, SystemCnf};
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(file: &[u8]) -> Medium {
            let cnf: SystemCnf = read_back(file);
            let medium = Medium::try_from(&cnf).expect("a medium");
            conforms(&medium);
            medium
        }

        #[test]
        fn a_playstation_disc_gives_its_boot_file() {
            assert_eq!(medium(FF7_DISC_2), Medium::new(slug("psx")).save(vec![]).kind_key(8, "SCUS_941.64"));
        }

        #[test]
        fn a_playstation_2_disc_gives_the_pages_example_but_the_disc() {
            let expected = Medium::new(slug("ps2"))
                .save(vec![])
                .kind_key(8, "SLUS_200.62")
                .kind_key(9, "1.00")
                .kind_key(10, "ntsc");
            assert_eq!(medium(PS2_DISC), expected);
            // A video mode the page does not list, and an empty version, are left out.
            let odd = medium(b"BOOT2 = cdrom0:\\SLPS_250.01;1\nVER =\nVMODE = SECAM\n");
            assert_eq!(odd, Medium::new(slug("ps2")).save(vec![]).kind_key(8, "SLPS_250.01"));
        }

        #[test]
        fn a_file_without_a_boot_line_gives_no_medium() {
            let cnf = SystemCnf {
                bytes: b"VER = 1.00".to_vec(),
                entries: vec![CnfEntry { key: "VER".into(), value: "1.00".into() }],
            };
            assert!(Medium::try_from(&cnf).is_err());
        }
    }
}
