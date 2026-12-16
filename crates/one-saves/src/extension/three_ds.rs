//! [`x.1sav.3ds`](https://docs.1retro.com/specifications/extensions/x.1sav.3ds/).

use std::fmt::{self, Write as _};

use dcbor::{CBOR, Map};

use super::{Extension, only_keys, want_map, want_uint};
use crate::Path;
use crate::name::ReverseDnsName;

/// What a console needs to rebuild a 3DS save's archives, beyond the files they hold.
///
/// It sits on the header of a `3ds` or `new-3ds` save in the files form, whose parts carry the
/// archives' files one each. What the parts cannot carry is here: the format the console created
/// each archive with, the directories that hold nothing, and the secure value a console keeps
/// outside the archive for a game that checks one, as the Pokémon games do.
///
/// An empty value says nothing and is refused; a producer leaves the key out instead.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThreeDs {
    /// Key 0, the game's save archive.
    pub savedata: Option<ThreeDsArchive>,
    /// Key 1, its extdata. Extdata keeps no second copy of its files, so its `duplicate_data` is
    /// always `None`.
    pub extdata: Option<ThreeDsArchive>,
    /// Key 2, the value the console keeps for the save outside the archive.
    pub secure_value: Option<u64>,
}

impl ThreeDs {
    /// Whether it says nothing, which is when a producer leaves the key out.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.savedata.is_none() && self.extdata.is_none() && self.secure_value.is_none()
    }
}

/// One archive: the format the console created it with, where it is known, and its empty
/// directories.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThreeDsArchive {
    /// The format, which a backup that keeps only the files does not have.
    pub format: Option<ThreeDsFormat>,
    /// The directories holding no file or directory, by path inside the archive.
    pub empty: Vec<Path>,
}

impl ThreeDsArchive {
    /// Whether it says nothing, which the schema does not admit.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.format.is_none() && self.empty.is_empty()
    }
}

/// The format a console fixes when it creates an archive.
///
/// Citra and Azahar keep it in a file of their own: `00000001.metadata` beside a save archive's
/// folder, and `metadata` inside an extdata archive's. A save manager on a 3DS asks the console
/// for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThreeDsFormat {
    /// The archive's size in bytes, or the quota an extdata archive was given.
    pub size: Option<u32>,
    /// The most directories it holds.
    pub directories: u32,
    /// The most files it holds.
    pub files: u32,
    /// Whether it keeps a second copy of each file. A save archive's only.
    pub duplicate_data: Option<bool>,
}

impl Extension for ThreeDs {
    const KEY: ReverseDnsName = ReverseDnsName::from_static("x.1sav.3ds");
}

impl From<ThreeDs> for CBOR {
    fn from(value: ThreeDs) -> Self {
        let mut map = Map::new();
        if let Some(savedata) = value.savedata {
            map.insert(0u64, archive_to_cbor(&savedata));
        }
        if let Some(extdata) = value.extdata {
            map.insert(1u64, archive_to_cbor(&extdata));
        }
        if let Some(secure_value) = value.secure_value {
            map.insert(2u64, secure_value);
        }
        map.into()
    }
}

fn archive_to_cbor(archive: &ThreeDsArchive) -> CBOR {
    let mut map = Map::new();
    if let Some(format) = archive.format {
        if let Some(size) = format.size {
            map.insert(0u64, u64::from(size));
        }
        map.insert(1u64, u64::from(format.directories));
        map.insert(2u64, u64::from(format.files));
        if let Some(duplicate_data) = format.duplicate_data {
            map.insert(3u64, duplicate_data);
        }
    }
    if !archive.empty.is_empty() {
        let paths: Vec<CBOR> = archive
            .empty
            .iter()
            .map(|path| path.segments().iter().map(|s| CBOR::from(s.as_str())).collect::<Vec<_>>().into())
            .collect();
        map.insert(4u64, paths);
    }
    map.into()
}

impl TryFrom<CBOR> for ThreeDs {
    type Error = dcbor::Error;

    fn try_from(value: CBOR) -> dcbor::Result<Self> {
        let map = want_map(&value)?;
        only_keys(map, &[0, 1, 2])?;
        let value = ThreeDs {
            savedata: map.get::<u64, CBOR>(0).map(|v| archive_from_cbor(&v, true)).transpose()?,
            extdata: map.get::<u64, CBOR>(1).map(|v| archive_from_cbor(&v, false)).transpose()?,
            secure_value: map.get::<u64, CBOR>(2).map(|v| want_uint::<u64>(&v)).transpose()?,
        };
        if value.is_empty() {
            return Err(dcbor::Error::msg("an empty map, which a producer leaves out instead"));
        }
        Ok(value)
    }
}

fn archive_from_cbor(value: &CBOR, savedata: bool) -> dcbor::Result<ThreeDsArchive> {
    let map = want_map(value)?;
    only_keys(map, if savedata { &[0, 1, 2, 3, 4] } else { &[0, 1, 2, 4] })?;
    let uint = |key: u64| map.get::<u64, CBOR>(key).map(|v| want_uint::<u32>(&v)).transpose();
    let (size, directories, files) = (uint(0)?, uint(1)?, uint(2)?);
    let duplicate_data = map.get::<u64, CBOR>(3).map(bool::try_from).transpose()?;
    let format = match (directories, files) {
        (Some(directories), Some(files)) => Some(ThreeDsFormat { size, directories, files, duplicate_data }),
        (None, None) if size.is_none() && duplicate_data.is_none() => None,
        // A format without the most files and directories is no format: a console cannot create
        // the archive from it.
        _ => return Err(dcbor::Error::msg("a format without both of its limits")),
    };
    let empty = match map.get::<u64, CBOR>(4) {
        None => Vec::new(),
        Some(list) => {
            let list = list.try_into_array()?;
            if list.is_empty() {
                return Err(dcbor::Error::msg("an empty list of empty directories"));
            }
            list.into_iter().map(path_from_cbor).collect::<dcbor::Result<_>>()?
        }
    };
    let archive = ThreeDsArchive { format, empty };
    if archive.is_empty() {
        return Err(dcbor::Error::msg("an archive saying nothing"));
    }
    Ok(archive)
}

fn path_from_cbor(value: CBOR) -> dcbor::Result<Path> {
    let segments =
        value.try_into_array()?.into_iter().map(String::try_from).collect::<dcbor::Result<Vec<_>>>()?;
    Path::new(segments).map_err(|e| dcbor::Error::msg(e.to_string()))
}

impl fmt::Display for ThreeDs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut said = Vec::new();
        for (name, archive) in [("savedata", &self.savedata), ("extdata", &self.extdata)] {
            let Some(archive) = archive else { continue };
            let mut line = name.to_owned();
            if let Some(format) = archive.format {
                let _ = write!(line, " {} dirs {} files", format.directories, format.files);
                if let Some(size) = format.size {
                    let _ = write!(line, " {size} bytes");
                }
                if format.duplicate_data == Some(true) {
                    line.push_str(" duplicated");
                }
            }
            if !archive.empty.is_empty() {
                let _ = write!(line, " {} empty dir(s)", archive.empty.len());
            }
            said.push(line);
        }
        if self.secure_value.is_some() {
            said.push("secure value".to_owned());
        }
        f.write_str(&said.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pokemon_x() -> ThreeDs {
        ThreeDs {
            savedata: Some(ThreeDsArchive {
                format: Some(ThreeDsFormat {
                    size: Some(0xE5000),
                    directories: 0,
                    files: 1,
                    duplicate_data: Some(false),
                }),
                empty: Vec::new(),
            }),
            extdata: None,
            secure_value: Some(0x0123_4567_89AB_CDEF),
        }
    }

    #[test]
    fn round_trips_through_the_schema() {
        let value = pokemon_x();
        assert_eq!(ThreeDs::try_from(CBOR::from(value.clone())).unwrap(), value);
        assert_eq!(value.to_string(), "savedata 0 dirs 1 files 937984 bytes, secure value");

        let bare = ThreeDs {
            extdata: Some(ThreeDsArchive { format: None, empty: vec![Path::name("HONEY000").unwrap()] }),
            ..ThreeDs::default()
        };
        assert_eq!(ThreeDs::try_from(CBOR::from(bare.clone())).unwrap(), bare);
        assert_eq!(bare.to_string(), "extdata 1 empty dir(s)");
    }

    fn map(entries: Vec<(u64, CBOR)>) -> CBOR {
        let mut map = Map::new();
        for (key, value) in entries {
            map.insert(key, value);
        }
        map.into()
    }

    fn paths(paths: &[&[&str]]) -> CBOR {
        paths
            .iter()
            .map(|path| path.iter().map(|s| CBOR::from(*s)).collect::<Vec<_>>().into())
            .collect::<Vec<CBOR>>()
            .into()
    }

    #[test]
    fn refuses_what_the_schema_does_not_admit() {
        let read = |value: CBOR| ThreeDs::try_from(value);
        let limits = || vec![(1, CBOR::from(1u64)), (2, CBOR::from(1u64))];
        assert!(read(map(vec![])).is_err(), "an empty map");
        assert!(read(map(vec![(0, map(vec![]))])).is_err(), "an empty archive");
        assert!(
            read(map(vec![(0, map(vec![(0, 524_288u64.into())]))])).is_err(),
            "a size without the limits"
        );
        assert!(read(map(vec![(0, map(vec![(2, 1u64.into())]))])).is_err(), "files without directories");
        let mut extdata = limits();
        extdata.push((3, false.into()));
        assert!(read(map(vec![(1, map(extdata))])).is_err(), "duplicate_data on extdata");
        assert!(read(map(vec![(3, 1373u64.into())])).is_err(), "an extdata ID");
        let text: CBOR = vec![CBOR::from("dlc/pack1")].into();
        assert!(read(map(vec![(0, map(vec![(4, text)]))])).is_err(), "a path as text");
        assert!(
            read(map(vec![(0, map(vec![(4, paths(&[&["dlc/pack1"]]))]))])).is_err(),
            "a slash in a segment"
        );
        assert!(read(map(vec![(0, map(vec![(4, paths(&[&[]]))]))])).is_err(), "a path of no segment");
        assert!(read(map(vec![(0, map(vec![(4, paths(&[]))]))])).is_err(), "no empty directory");
        assert!(read(map(vec![(2, CBOR::to_byte_string([1u8; 8]))])).is_err(), "a secure value as bytes");
        let wide = map(vec![(1, (1u64 << 32).into()), (2, 1u64.into())]);
        assert!(read(map(vec![(0, wide)])).is_err(), "a limit past 32 bits");

        let mut both = limits();
        both.push((4, paths(&[&["dlc", "pack1"]])));
        assert!(read(map(vec![(0, map(both)), (2, 1u64.into())])).is_ok());
    }
}
