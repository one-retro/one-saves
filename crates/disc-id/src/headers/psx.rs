//! PlayStation: the licence text in sector 4 of the disc, and, with `SYSTEM.CNF`, the
//! [`psx`](https://docs.1retro.com/specifications/media/psx/) medium the two describe.
//!
//! A PlayStation disc has no header that names the game. Sectors 0 to 15 are its system area, and
//! sector 4 of it holds a licence in two lines of text: `Licensed by`, and the Sony company the
//! disc was made for. The console reads its region lock from a string pressed into the disc's
//! groove, which an image does not keep, so the licence is the region an image can show.
//! `SYSTEM.CNF`, in [`system_cnf`](super::system_cnf), names the boot file.
//!
//! [psx-spx](https://psx-spx.consoledev.net/cdromformat/) is the reference for the sector.

use super::HeaderReader;

/// Where sector 4 starts in the disc's user data.
const AT: usize = 4 * 2048;
/// The sector's length.
const LEN: usize = 2048;
/// The licence's first line, the same on every disc.
const LICENSED_BY: &[u8; 32] = b"          Licensed  by          ";

/// The licence in sector 4 of a PlayStation disc, the whole sector of it.
///
/// Bytes $000 to $01F are always the first line, so they are not kept:
/// [`read`](HeaderReader::read) takes nothing else and [`to_bytes`](HeaderReader::to_bytes)
/// writes them back.
///
/// ```
/// use disc_id::headers::{HeaderReader, psx::{PsxLicence, PsxRegion}};
///
/// let mut disc = vec![0u8; 5 * 2048];
/// disc[0x2000..0x2020].copy_from_slice(b"          Licensed  by          ");
/// disc[0x2020..0x2046].copy_from_slice(b"Sony Computer Entertainment Amer  ica ");
/// let licence = PsxLicence::read(&disc).unwrap();
/// assert_eq!(licence.region(), Some(PsxRegion::America));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PsxLicence {
    /// $020: the second line's first 32 characters, which name the company:
    /// `Sony Computer Entertainment Inc.`, `...Amer` or `...Euro`.
    pub company: [u8; 32],
    /// $040 to $7FF: the rest of the sector. On a Japanese disc a line feed, then `0`s and line
    /// feeds as filler. On an American or European disc the rest of the company's name, `  ica `
    /// or ` pe   `, then zeros.
    pub rest: Box<[u8; LEN - 0x40]>,
}

/// Which Sony company a licence names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PsxRegion {
    /// Sony Computer Entertainment Inc., in Japan.
    Japan,
    /// Sony Computer Entertainment America.
    America,
    /// Sony Computer Entertainment Europe.
    Europe,
}

impl HeaderReader for PsxLicence {
    /// Reads sector 4 out of the disc's user data. Its first line has to be the licence's.
    fn read(file: &[u8]) -> Option<Self> {
        let sector = file.get(AT..AT + LEN)?;
        if sector[..0x20] != LICENSED_BY[..] {
            return None;
        }
        Some(PsxLicence {
            company: sector[0x20..0x40].try_into().ok()?,
            rest: Box::new(sector[0x40..].try_into().ok()?),
        })
    }

    fn offset(&self) -> u64 {
        AT as u64
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(LICENSED_BY);
        bytes.extend_from_slice(&self.company);
        bytes.extend_from_slice(&self.rest[..]);
        bytes
    }
}

impl PsxLicence {
    /// The company the second line names, by the 32 characters that tell the three apart. `None`
    /// for any other line: which one an Asian NTSC release carries is not documented.
    #[must_use]
    pub fn region(&self) -> Option<PsxRegion> {
        match &self.company {
            b"Sony Computer Entertainment Inc." => Some(PsxRegion::Japan),
            b"Sony Computer Entertainment Amer" => Some(PsxRegion::America),
            b"Sony Computer Entertainment Euro" => Some(PsxRegion::Europe),
            _ => None,
        }
    }
}

/// What a `psx` medium is read from: a disc's `SYSTEM.CNF`, where it has one, and its licence.
///
/// `Medium::try_from(Sources { .. })` gives the medium the two describe.
#[cfg(feature = "medium")]
#[derive(Debug, Clone, Copy)]
pub struct Sources<'a> {
    /// The disc's `SYSTEM.CNF`, or `None` for a disc that has none, which starts `PSX.EXE`. Not
    /// for a disc whose file could not be read: that disc's boot file is unknown, not `PSX.EXE`.
    pub system_cnf: Option<&'a super::system_cnf::SystemCnf>,
    /// The licence in the disc's sector 4.
    pub licence: &'a PsxLicence,
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::{PsxRegion, Sources};
    use crate::headers::NoMedium;
    use crate::headers::system_cnf::Generation;
    use crate::headers::values::slug;

    /// The `psx` medium a disc's `SYSTEM.CNF` and licence describe, keys 8 and 9.
    ///
    /// `boot` is `SYSTEM.CNF`'s, or `PSX.EXE` for a disc with none, which is what the console
    /// starts then. `regions` is the company the licence names, and is left out where it names
    /// none of the three.
    ///
    /// `disc_number` and `disc_count` come only from a database, and are left out. A PlayStation
    /// disc keeps no save and has no clock, so `save` is empty and `clock` absent.
    ///
    /// # Errors
    ///
    /// [`NoMedium`] for a `SYSTEM.CNF` with a `BOOT2` line, which is a PlayStation 2's.
    impl TryFrom<Sources<'_>> for Medium {
        type Error = NoMedium;

        fn try_from(sources: Sources<'_>) -> Result<Medium, NoMedium> {
            let mut medium = match sources.system_cnf {
                Some(cnf) if cnf.generation() == Some(Generation::PlayStation2) => {
                    return Err(NoMedium("SYSTEM.CNF has a BOOT2 line, so the disc is a PlayStation 2's"));
                }
                Some(cnf) => Medium::try_from(cnf)?,
                None => Medium::new(slug("psx")).save(vec![]).kind_key(8, "PSX.EXE"),
            };
            let region = match sources.licence.region() {
                Some(PsxRegion::Japan) => Some("japan"),
                Some(PsxRegion::America) => Some("america"),
                Some(PsxRegion::Europe) => Some("europe"),
                None => None,
            };
            if let Some(region) = region {
                medium = medium.kind_key(9, vec![region]);
            }
            Ok(medium)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// The user data of sectors 0 to 4, with this second line, and what psx-spx says follows it.
    pub(crate) fn disc(line: &[u8]) -> Vec<u8> {
        let mut disc = vec![0u8; 5 * 2048];
        disc[AT..AT + 0x20].copy_from_slice(LICENSED_BY);
        disc[AT + 0x20..AT + 0x20 + line.len()].copy_from_slice(line);
        if line.ends_with(b"\n") {
            // A Japanese disc's filler: 62 `0`s and a line feed, over and over.
            for (i, byte) in disc[AT + 0x41..AT + LEN].iter_mut().enumerate() {
                *byte = if i % 64 == 62 { b'\n' } else { b'0' };
            }
        }
        disc
    }

    #[test]
    fn the_licence_names_one_of_three_companies() {
        let japan: PsxLicence = read_back(&disc(b"Sony Computer Entertainment Inc.\n"));
        assert_eq!(japan.region(), Some(PsxRegion::Japan));
        assert_eq!((japan.rest[0], japan.rest[1]), (b'\n', b'0'));
        let america: PsxLicence = read_back(&disc(b"Sony Computer Entertainment Amer  ica "));
        assert_eq!(america.region(), Some(PsxRegion::America));
        let europe: PsxLicence = read_back(&disc(b"Sony Computer Entertainment Euro pe   "));
        assert_eq!(europe.region(), Some(PsxRegion::Europe));
        let other: PsxLicence = read_back(&disc(b"Sony Computer Entertainment Asia"));
        assert_eq!(other.region(), None);
    }

    #[test]
    fn what_is_not_a_licence_is_not_read() {
        let mut bytes = disc(b"Sony Computer Entertainment Inc.\n");
        bytes[AT + 10] = b'l';
        assert_eq!(PsxLicence::read(&bytes), None, "the first line is the licence's");
        // A PlayStation 2 disc keeps its logo in sector 4 instead.
        assert_eq!(PsxLicence::read(&vec![0x5A; 5 * 2048]), None);
        assert_eq!(PsxLicence::read(&disc(b"Sony")[..AT + LEN - 1]), None, "too short");
    }

    #[test]
    fn any_licence_read_gives_its_bytes_back() {
        round_trips::<PsxLicence>(200, |noise: &mut Noise| {
            let len = AT + LEN + usize::from(noise.byte());
            let mut file = noise.bytes(len);
            file[AT..AT + 0x20].copy_from_slice(LICENSED_BY);
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::disc;
        use crate::headers::psx::{PsxLicence, Sources};
        use crate::headers::system_cnf::SystemCnf;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(cnf: Option<&[u8]>, line: &[u8]) -> Medium {
            let cnf: Option<SystemCnf> = cnf.map(read_back);
            let licence: PsxLicence = read_back(&disc(line));
            let medium =
                Medium::try_from(Sources { system_cnf: cnf.as_ref(), licence: &licence }).expect("a medium");
            conforms(&medium);
            medium
        }

        #[test]
        fn final_fantasy_vii_gives_the_pages_example_but_its_place_in_the_set() {
            let cnf: &[u8] = b"BOOT = cdrom:\\SCUS_941.64;1\r\nTCB = 4\r\nEVENT = 10\r\nSTACK = 801FFFF0\r\n";
            let expected =
                Medium::new(slug("psx")).save(vec![]).kind_key(8, "SCUS_941.64").kind_key(9, vec!["america"]);
            assert_eq!(medium(Some(cnf), b"Sony Computer Entertainment Amer  ica "), expected);
        }

        #[test]
        fn a_disc_without_a_system_cnf_starts_psx_exe() {
            let expected =
                Medium::new(slug("psx")).save(vec![]).kind_key(8, "PSX.EXE").kind_key(9, vec!["japan"]);
            assert_eq!(medium(None, b"Sony Computer Entertainment Inc.\n"), expected);
        }

        #[test]
        fn a_licence_naming_no_known_company_leaves_regions_out() {
            let unknown = medium(None, b"Sony Computer Entertainment Asia");
            assert_eq!(unknown.kind_keys.get(&9), None);
        }

        #[test]
        fn a_playstation_2_system_cnf_is_no_playstation_disc() {
            let cnf: SystemCnf = read_back(b"BOOT2 = cdrom0:\\SLUS_200.62;1\n");
            let licence: PsxLicence = read_back(&disc(b"Sony Computer Entertainment Inc.\n"));
            assert!(Medium::try_from(Sources { system_cnf: Some(&cnf), licence: &licence }).is_err());
        }
    }
}
