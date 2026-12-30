//! [`x.1sav.wii`](https://docs.1retro.com/specifications/extensions/x.1sav.wii/).

use std::collections::BTreeMap;
use std::fmt;

use dcbor::{CBOR, Map};

use super::{Extension, only_keys, want_map, want_uint};
use crate::Path;
use crate::name::ReverseDnsName;

/// What the files of a Wii save do not say about themselves: the permissions the console keeps for
/// each file and directory, and the directories that hold nothing.
///
/// It sits on the header of a `wii` save in the files form, whose parts carry the files of the
/// title's `data` directory one each. A path that is a part's is that file's entry, and any other is
/// a directory's.
///
/// One with no entry says nothing and is refused; a producer leaves the key out instead.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wii {
    /// Key 0, by path below the title's `data` directory. `None` is an empty directory's, from a
    /// producer that read no permissions: it says only that the directory exists.
    pub entries: BTreeMap<Path, Option<WiiAccess>>,
}

impl Wii {
    /// Whether it says nothing, which is when a producer leaves the key out.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Who may read and write a file or directory, and the byte the console keeps beside that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WiiAccess {
    /// Who may read and write it.
    pub permissions: WiiPermissions,
    /// The attribute byte. Nobody has documented what it means. 0 is also what a producer that
    /// could not read it writes, since the format leaves the key out for either.
    pub attributes: u8,
}

/// Six bits, two each for the owner, the group and everyone else, from the top down. In each pair,
/// 1 reads and 2 writes.
///
/// The owner is the title the save belongs to, and the group every title from its publisher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WiiPermissions(u8);

impl WiiPermissions {
    /// Everyone reads and writes, which is what a tool restoring a file it has no permissions for
    /// gives it.
    pub const EVERYONE: WiiPermissions = WiiPermissions(0x3F);

    /// The permissions in the low six bits. `None` where either bit above them is set, as in the
    /// console's own file table, which keeps them two bits higher.
    #[must_use]
    pub const fn new(bits: u8) -> Option<Self> {
        if bits <= Self::EVERYONE.0 { Some(WiiPermissions(bits)) } else { None }
    }

    /// The six bits.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }
}

/// `rw/rw/--`: the owner's, the group's and everyone else's.
impl fmt::Display for WiiPermissions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (nth, shift) in [4, 2, 0].into_iter().enumerate() {
            let pair = self.0 >> shift;
            let separator = if nth == 0 { "" } else { "/" };
            let (read, write) =
                (if pair & 1 == 0 { '-' } else { 'r' }, if pair & 2 == 0 { '-' } else { 'w' });
            write!(f, "{separator}{read}{write}")?;
        }
        Ok(())
    }
}

impl Extension for Wii {
    const KEY: ReverseDnsName = ReverseDnsName::from_static("x.1sav.wii");
}

impl From<Wii> for CBOR {
    fn from(value: Wii) -> Self {
        let entries: Vec<CBOR> = value
            .entries
            .iter()
            .map(|(path, access)| {
                let segments: Vec<CBOR> = path.segments().iter().map(|s| CBOR::from(s.as_str())).collect();
                let mut entry = Map::new();
                entry.insert(0u64, segments);
                if let Some(access) = access {
                    entry.insert(1u64, u64::from(access.permissions.bits()));
                    if access.attributes != 0 {
                        entry.insert(2u64, u64::from(access.attributes));
                    }
                }
                entry.into()
            })
            .collect();
        let mut map = Map::new();
        map.insert(0u64, entries);
        map.into()
    }
}

impl TryFrom<CBOR> for Wii {
    type Error = dcbor::Error;

    fn try_from(value: CBOR) -> dcbor::Result<Self> {
        let map = want_map(&value)?;
        only_keys(map, &[0])?;
        let list = map
            .get::<u64, CBOR>(0)
            .ok_or_else(|| dcbor::Error::msg("no entries, which a producer leaves out instead"))?
            .try_into_array()?;
        let mut entries = BTreeMap::new();
        for entry in &list {
            let (path, access) = entry_from_cbor(entry)?;
            if entries.last_key_value().is_some_and(|(last, _)| *last >= path) {
                return Err(dcbor::Error::msg("entries out of order, or two for one path"));
            }
            entries.insert(path, access);
        }
        if entries.is_empty() {
            return Err(dcbor::Error::msg("an empty list of entries"));
        }
        Ok(Wii { entries })
    }
}

fn entry_from_cbor(value: &CBOR) -> dcbor::Result<(Path, Option<WiiAccess>)> {
    let map = want_map(value)?;
    only_keys(map, &[0, 1, 2])?;
    let segments = map
        .get::<u64, CBOR>(0)
        .ok_or_else(|| dcbor::Error::msg("an entry with no path"))?
        .try_into_array()?
        .into_iter()
        .map(String::try_from)
        .collect::<dcbor::Result<Vec<_>>>()?;
    let path = Path::new(segments).map_err(|e| dcbor::Error::msg(e.to_string()))?;
    let byte = |key: u64| map.get::<u64, CBOR>(key).map(|v| want_uint::<u8>(&v)).transpose();
    let access = match (byte(1)?, byte(2)?) {
        (_, Some(0)) => return Err(dcbor::Error::msg("attributes of 0, which a producer leaves out")),
        (Some(bits), attributes) => Some(WiiAccess {
            permissions: WiiPermissions::new(bits)
                .ok_or_else(|| dcbor::Error::msg("permissions past their six bits"))?,
            attributes: attributes.unwrap_or_default(),
        }),
        (None, Some(_)) => return Err(dcbor::Error::msg("attributes with no permissions")),
        (None, None) => None,
    };
    Ok((path, access))
}

impl fmt::Display for Wii {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let known = self.entries.values().flatten().count();
        let bare = self.entries.len() - known;
        let mut said = Vec::new();
        if known > 0 {
            said.push(format!("permissions of {known} file(s) and dir(s)"));
        }
        if bare > 0 {
            said.push(format!("{bare} empty dir(s)"));
        }
        f.write_str(&said.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(segments: &[&str]) -> Path {
        Path::new(segments.iter().copied()).unwrap()
    }

    /// As an entry holds it, which is an `Option`.
    #[allow(clippy::unnecessary_wraps)]
    fn access(bits: u8, attributes: u8) -> Option<WiiAccess> {
        Some(WiiAccess { permissions: WiiPermissions::new(bits).unwrap(), attributes })
    }

    /// An entry as the wire holds it: its path, then whichever of keys 1 and 2 are given.
    fn entry(path: &[&str], rest: &[(u64, u64)]) -> CBOR {
        let mut map = Map::new();
        map.insert(0u64, path.iter().map(|s| CBOR::from(*s)).collect::<Vec<_>>());
        for (key, value) in rest {
            map.insert(*key, *value);
        }
        map.into()
    }

    fn read(entries: Vec<CBOR>) -> dcbor::Result<Wii> {
        let mut map = Map::new();
        map.insert(0u64, entries);
        Wii::try_from(CBOR::from(map))
    }

    #[test]
    fn round_trips_through_the_schema() {
        // Super Metroid on the Virtual Console, which keeps a directory named `nocopy`.
        let value = Wii {
            entries: [
                (path(&["savedata.bin"]), access(0x3C, 0)),
                (path(&["nocopy", "dummy"]), access(0x34, 1)),
                (path(&["nocopy"]), access(0x3C, 0)),
                (path(&["replay"]), None),
            ]
            .into(),
        };
        let cbor = CBOR::from(value.clone());
        assert_eq!(Wii::try_from(cbor.clone()).unwrap(), value);
        assert_eq!(value.to_string(), "permissions of 3 file(s) and dir(s), 1 empty dir(s)");
        // The order is the path's, whatever order the entries were put in.
        let listed = want_map(&cbor).unwrap().get::<u64, CBOR>(0).unwrap().try_into_array().unwrap();
        assert_eq!(listed[0], entry(&["nocopy"], &[(1, 0x3C)]));
        assert_eq!(listed[1], entry(&["nocopy", "dummy"], &[(1, 0x34), (2, 1)]));
        assert_eq!(listed[2], entry(&["replay"], &[]));
    }

    #[test]
    fn permissions_are_the_low_six_bits() {
        assert_eq!(WiiPermissions::new(0x3C).unwrap().to_string(), "rw/rw/--");
        assert_eq!(WiiPermissions::new(0x34).unwrap().to_string(), "rw/r-/--");
        assert_eq!(WiiPermissions::EVERYONE.to_string(), "rw/rw/rw");
        assert_eq!(WiiPermissions::new(0).unwrap().to_string(), "--/--/--");
        // As the console's file table keeps 0x3C, above the two bits of the file's type.
        assert_eq!(WiiPermissions::new(0xF1), None);
    }

    #[test]
    fn refuses_what_the_schema_does_not_admit() {
        let banner = &["banner.bin"][..];
        assert!(Wii::try_from(CBOR::from(Map::new())).is_err(), "an empty map");
        assert!(Wii::try_from(CBOR::from(1u64)).is_err(), "not a map");
        assert!(read(vec![]).is_err(), "no entry");
        let mut pathless = Map::new();
        pathless.insert(1u64, 0x3Cu64);
        assert!(read(vec![pathless.into()]).is_err(), "an entry with no path");
        assert!(read(vec![entry(banner, &[(1, 0xF1)])]).is_err(), "permissions as the file table keeps them");
        assert!(read(vec![entry(banner, &[(1, 0x3C), (2, 0)])]).is_err(), "attributes of 0");
        assert!(read(vec![entry(banner, &[(1, 0x3C), (2, 256)])]).is_err(), "attributes past a byte");
        assert!(read(vec![entry(banner, &[(2, 1)])]).is_err(), "attributes with no permissions");
        assert!(read(vec![entry(banner, &[(1, 0x3C), (3, 0x1000)])]).is_err(), "an owner");
        assert!(read(vec![entry(&["nocopy/dummy"], &[])]).is_err(), "a slash in a segment");
        assert!(read(vec![entry(&[".", "banner.bin"], &[])]).is_err(), "a segment that is a dot");
        assert!(read(vec![entry(&[], &[])]).is_err(), "a path of no segment");
        let named = entry(banner, &[(1, 0x3C)]);
        assert!(read(vec![named.clone(), named.clone()]).is_err(), "one path twice");
        assert!(read(vec![named.clone(), entry(&["a.bin"], &[(1, 0x3C)])]).is_err(), "out of order");
        assert!(read(vec![entry(&["a.bin"], &[(1, 0)]), named]).is_ok());
    }
}
