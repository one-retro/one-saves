//! Playdate: a game's `pdxinfo` file, and the
//! [`playdate`](https://docs.1retro.com/specifications/media/playdate/) medium it describes.
//!
//! A Playdate game is a `.pdx` bundle, a folder or a ZIP of one, with a `pdxinfo` file at its
//! root: UTF-8 text, one `key=value` pair a line. The developer writes it beside the game's
//! source, and the compiler copies it into the bundle with lines of its own added, `pdxversion`
//! and `buildtime` among them.
//!
//! [Inside Playdate](https://sdk.play.date/inside-playdate/)'s "Game metadata" defines the keys.
//! It says nothing of comments or of spaces around a key or a value, so this reads none of the
//! former, and takes the latter as padding.

use super::HeaderReader;

/// The keys the page reads, one of which a file has to give to be taken for a `pdxinfo`.
const KEYS: [&str; 6] = ["name", "author", "description", "bundleID", "version", "buildNumber"];

/// A `pdxinfo` file: its bytes as they were, and the pairs they hold.
///
/// ```
/// use rom_id::headers::{HeaderReader, playdate::Pdxinfo};
///
/// let info = Pdxinfo::read(b"name=Example Game\nbundleID=com.example.game\nbuildNumber=2\n").unwrap();
/// assert_eq!((info.get("name"), info.build_number()), (Some("Example Game"), Some(2)));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pdxinfo {
    /// The file, every byte as it was read.
    pub file: Vec<u8>,
    /// Each `key=value` line, in the file's order, the key and the value without the spaces
    /// around them.
    pub entries: Vec<(String, String)>,
}

impl HeaderReader for Pdxinfo {
    /// Reads a `pdxinfo` file, which the caller takes out of the bundle.
    ///
    /// The file has to be UTF-8, every line that is not blank a key of letters and digits, `=`,
    /// and a value, each key once, and one of them a key the page reads.
    fn read(file: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(file).ok()?;
        let mut entries: Vec<(String, String)> = Vec::new();
        for line in text.split('\n') {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if line.trim().is_empty() {
                continue;
            }
            let (key, value) = line.split_once('=')?;
            let key = key.trim();
            let named = !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_alphanumeric());
            if !named || entries.iter().any(|(seen, _)| seen == key) {
                return None;
            }
            entries.push((key.to_owned(), value.trim().to_owned()));
        }
        entries
            .iter()
            .any(|(key, _)| KEYS.contains(&key.as_str()))
            .then(|| Pdxinfo { file: file.to_vec(), entries })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        self.file.clone()
    }
}

impl Pdxinfo {
    /// The value of `key`, as the file spells the key.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.iter().find(|(name, _)| name == key).map(|(_, value)| value.as_str())
    }

    /// `bundleID`, where it is reverse-DNS in form: two or more labels of letters, digits, `_`
    /// and `-`, joined by dots.
    #[must_use]
    pub fn bundle_id(&self) -> Option<&str> {
        let id = self.get("bundleID")?;
        let label = |label: &str| {
            !label.is_empty() && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        };
        (id.contains('.') && id.split('.').all(label)).then_some(id)
    }

    /// `buildNumber`, where it is a whole number in decimal digits.
    #[must_use]
    pub fn build_number(&self) -> Option<u64> {
        let build = self.get("buildNumber")?;
        build.bytes().all(|byte| byte.is_ascii_digit()).then(|| build.parse().ok()).flatten()
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::Pdxinfo;
    use crate::headers::values::slug;

    /// The `playdate` medium a `pdxinfo` describes, keys 8 to 13 as the page defines them.
    ///
    /// A key the file leaves empty is left out, and so are a `bundleID` that is not reverse-DNS in
    /// form and a `buildNumber` that is not a whole number.
    impl From<&Pdxinfo> for Medium {
        fn from(info: &Pdxinfo) -> Medium {
            let mut medium = Medium::new(slug("playdate"));
            let texts = [
                (8, info.get("name")),
                (9, info.get("author")),
                (10, info.get("description")),
                (11, info.bundle_id()),
                (12, info.get("version")),
            ];
            for (key, text) in texts {
                if let Some(text) = text.filter(|text| !text.is_empty()) {
                    medium = medium.kind_key(key, text);
                }
            }
            if let Some(build) = info.build_number() {
                medium = medium.kind_key(13, build);
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// The page's example, as the compiler leaves it, with its own lines and Windows line ends.
    const EXAMPLE: &[u8] = b"name=Example Game\r\nauthor=A. Developer\r\nbundleID=com.example.game\r\n\
        version=1.2\r\nbuildNumber=12\r\nimagePath=launcher\r\npdxversion=20000\r\nbuildtime=750000000\r\n";

    #[test]
    fn every_pair_is_read_and_the_file_kept() {
        let info: Pdxinfo = read_back(EXAMPLE);
        assert_eq!((info.get("name"), info.get("imagePath")), (Some("Example Game"), Some("launcher")));
        assert_eq!((info.bundle_id(), info.build_number()), (Some("com.example.game"), Some(12)));
        assert_eq!(info.entries.len(), 8);
    }

    #[test]
    fn spaces_around_a_key_or_a_value_are_padding() {
        let info: Pdxinfo = read_back(b"  name = Spaced Out  \n\nversion=v 2 = final\n");
        assert_eq!((info.get("name"), info.get("version")), (Some("Spaced Out"), Some("v 2 = final")));
    }

    #[test]
    fn a_bundle_id_or_a_build_out_of_form_is_none() {
        let info: Pdxinfo = read_back(b"bundleID=game\nbuildNumber=12a\n");
        assert_eq!((info.bundle_id(), info.build_number()), (None, None));
        let info: Pdxinfo = read_back(b"bundleID=Com.Example.Game_2\nbuildNumber=007\n");
        assert_eq!((info.bundle_id(), info.build_number()), (Some("Com.Example.Game_2"), Some(7)));
    }

    #[test]
    fn what_is_not_a_pdxinfo_is_not_read() {
        assert_eq!(Pdxinfo::read(b"[RPG_RT]\nGameTitle=Not One\n"), None, "a line without `=`");
        assert_eq!(Pdxinfo::read(b"width=320\nheight=240\n"), None, "no key the page reads");
        assert_eq!(Pdxinfo::read(b"name=One\nname=Two\n"), None, "a key twice");
        assert_eq!(Pdxinfo::read(b"game name=One\n"), None, "a key with a space in it");
        assert_eq!(Pdxinfo::read(b"name=\xFF\n"), None, "not UTF-8");
    }

    #[test]
    fn any_file_read_gives_its_bytes_back() {
        round_trips::<Pdxinfo>(500, |noise: &mut Noise| {
            let mut file = Vec::new();
            for _ in 0..=noise.byte() % 8 {
                let key = KEYS[usize::from(noise.byte()) % KEYS.len()];
                let value: Vec<u8> = (0..noise.byte() % 16).map(|_| b' ' + noise.byte() % 95).collect();
                if !file.windows(key.len() + 1).any(|window| window == [key.as_bytes(), b"="].concat()) {
                    file.extend_from_slice(key.as_bytes());
                    file.push(b'=');
                    file.extend(value.iter().filter(|&&byte| byte != b'\n'));
                    file.extend_from_slice(if noise.byte() & 1 == 0 { b"\n" } else { b"\r\n" });
                }
            }
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::EXAMPLE;
        use crate::headers::playdate::Pdxinfo;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(file: &[u8]) -> Medium {
            let medium = Medium::from(&read_back::<Pdxinfo>(file));
            conforms(&medium);
            medium
        }

        #[test]
        fn the_pages_example() {
            let expected = Medium::new(slug("playdate"))
                .kind_key(8, "Example Game")
                .kind_key(9, "A. Developer")
                .kind_key(11, "com.example.game")
                .kind_key(12, "1.2")
                .kind_key(13, 12u64);
            assert_eq!(medium(EXAMPLE), expected);
        }

        #[test]
        fn an_empty_value_and_a_value_out_of_form_are_left_out() {
            let expected = Medium::new(slug("playdate")).kind_key(10, "A game.");
            assert_eq!(medium(b"name=\ndescription=A game.\nbundleID=nodots\nbuildNumber=-1\n"), expected);
        }
    }
}
