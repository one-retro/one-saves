//! Java ME: a MIDlet suite's JAR manifest and its JAD, and the
//! [`j2me`](https://docs.1retro.com/specifications/media/j2me/) medium they describe.
//!
//! A Java ME game is a MIDlet suite, a JAR whose manifest, `META-INF/MANIFEST.MF`, names it, its
//! vendor and its version, and says which profile and configuration it needs. A JAD, the
//! application descriptor, often sits beside the JAR and repeats those attributes. Both are lines
//! of `name: value`, and they differ in the details. A manifest's value starts after exactly one
//! space and can carry on onto lines that start with a space. A blank line ends the manifest's
//! main section. A JAD's value has the spaces around it trimmed, and has no continuation lines.
//!
//! [JSR 118](https://jcp.org/en/detail?id=118) defines the attributes and the JAD, and the
//! [JAR File Specification](https://docs.oracle.com/javase/8/docs/technotes/guides/jar/jar.html)
//! the manifest. JSR 118 makes attribute names case-sensitive, and so does this.

use super::HeaderReader;

/// A JAR's manifest: its bytes as they were, and the attributes of its main section.
///
/// ```
/// use rom_id::headers::{HeaderReader, j2me::JarManifest};
///
/// let manifest = JarManifest::read(b"Manifest-Version: 1.0\r\nMIDlet-Name: Example Game\r\nMIDlet-Version: 1.0.2\r\n\r\n").unwrap();
/// assert_eq!(manifest.get("MIDlet-Name"), Some("Example Game"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JarManifest {
    /// The file, every byte as it was read.
    pub file: Vec<u8>,
    /// The main section's attributes in order, each value with its continuation lines joined to
    /// it.
    pub attributes: Vec<(String, String)>,
}

/// A JAD, the descriptor beside a MIDlet suite's JAR: its bytes as they were, and its attributes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Jad {
    /// The file, every byte as it was read.
    pub file: Vec<u8>,
    /// Its attributes in order, each value without the spaces around it.
    pub attributes: Vec<(String, String)>,
}

impl HeaderReader for JarManifest {
    /// Reads a JAR's manifest, which the caller takes out of the JAR.
    ///
    /// The file has to be UTF-8, and its main section lines of `name: value` and their
    /// continuation lines. That section has to hold an attribute of a MIDlet suite, one whose name
    /// starts `MIDlet-` or `MicroEdition-`. The sections after the main one, one for each entry of
    /// the JAR, are kept in the bytes and not read.
    fn read(file: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(file).ok()?;
        let mut attributes: Vec<(String, String)> = Vec::new();
        for line in lines(text) {
            if line.is_empty() {
                break;
            }
            if let Some(more) = line.strip_prefix(' ') {
                attributes.last_mut()?.1.push_str(more);
                continue;
            }
            let (name, value) = line.split_once(": ")?;
            if !is_name(name) {
                return None;
            }
            attributes.push((name.to_owned(), value.to_owned()));
        }
        is_suite(&attributes).then(|| JarManifest { file: file.to_vec(), attributes })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        self.file.clone()
    }
}

impl HeaderReader for Jad {
    /// Reads a JAD.
    ///
    /// The file has to be UTF-8, JSR 118's default, every line that is not blank an attribute,
    /// `name:`, spaces and a value, and one of them an attribute of a MIDlet suite.
    fn read(file: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(file).ok()?;
        let mut attributes = Vec::new();
        for line in lines(text) {
            if line.trim().is_empty() {
                continue;
            }
            let (name, value) = line.split_once(':')?;
            if !is_name(name) {
                return None;
            }
            attributes.push((name.to_owned(), value.trim_matches([' ', '\t']).to_owned()));
        }
        is_suite(&attributes).then(|| Jad { file: file.to_vec(), attributes })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        self.file.clone()
    }
}

/// `text`'s lines, each without its end: CR LF, LF, or a CR alone.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    let text = text.strip_suffix("\r\n").or_else(|| text.strip_suffix(['\n', '\r'])).unwrap_or(text);
    text.split('\n').flat_map(|line| {
        let line = line.strip_suffix('\r').unwrap_or(line);
        line.split('\r')
    })
}

/// Whether `name` is an attribute's name as the JAR File Specification spells one: a letter or
/// digit, then up to 69 letters, digits, `-` and `_`.
fn is_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    (1..=70).contains(&bytes.len())
        && bytes[0].is_ascii_alphanumeric()
        && bytes.iter().all(|&byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// Whether `attributes` hold one of a MIDlet suite's.
fn is_suite(attributes: &[(String, String)]) -> bool {
    attributes.iter().any(|(name, _)| name.starts_with("MIDlet-") || name.starts_with("MicroEdition-"))
}

/// The value of `name` among `attributes`: the last, as Java keeps a name given twice.
fn get<'a>(attributes: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attributes.iter().rev().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
}

impl JarManifest {
    /// The value of the main section's attribute `name`.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        get(&self.attributes, name)
    }
}

impl Jad {
    /// The value of the attribute `name`.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        get(&self.attributes, name)
    }
}

/// A MIDlet suite's manifest, and the JAD beside it where there is one, which together describe
/// one medium.
#[derive(Debug, Clone, Copy)]
pub struct Suite<'a> {
    /// The JAR's manifest.
    pub manifest: &'a JarManifest,
    /// The JAD, where the suite still has one.
    pub jad: Option<&'a Jad>,
}

impl Suite<'_> {
    /// The attribute `name`, as the suite gives it: the manifest's, or the JAD's where the
    /// manifest has none. `None` where the two disagree. JSR 118 refuses to install a suite whose
    /// name, vendor or version differ between them. For the rest, which one a handset uses
    /// depends on whether the suite is signed, which neither file says.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        let manifest = self.manifest.get(name).map(str::trim);
        let jad = self.jad.and_then(|jad| jad.get(name));
        match (manifest, jad) {
            (Some(a), Some(b)) if a != b => None,
            (Some(value), _) | (None, Some(value)) => Some(value),
            (None, None) => None,
        }
    }

    /// `MIDlet-Version`, where it is JSR 118's `major.minor` or `major.minor.micro`, each of one
    /// or two digits.
    #[must_use]
    pub fn version(&self) -> Option<&str> {
        let version = self.get("MIDlet-Version")?;
        let parts: Vec<&str> = version.split('.').collect();
        let part = |part: &&str| (1..=2).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
        ((2..=3).contains(&parts.len()) && parts.iter().all(part)).then_some(version)
    }

    /// The MIDP version `MicroEdition-Profile` needs. JSR 118 lets it list several profiles, apart
    /// by spaces, and this is the one among them that is `MIDP-1.0`, `MIDP-2.0` or `MIDP-2.1`,
    /// where there is exactly one.
    #[must_use]
    pub fn profile(&self) -> Option<&str> {
        let mut midp = self
            .get("MicroEdition-Profile")?
            .split_ascii_whitespace()
            .filter(|profile| matches!(*profile, "MIDP-1.0" | "MIDP-2.0" | "MIDP-2.1"));
        let only = midp.next()?;
        midp.next().is_none().then_some(only)
    }

    /// `MicroEdition-Configuration`, where it is `CLDC-1.0` or `CLDC-1.1`.
    #[must_use]
    pub fn configuration(&self) -> Option<&str> {
        self.get("MicroEdition-Configuration")
            .filter(|configuration| matches!(*configuration, "CLDC-1.0" | "CLDC-1.1"))
    }

    /// `MIDlet-Data-Size`, in bytes, where it is a whole number in decimal digits.
    #[must_use]
    pub fn data_size(&self) -> Option<u64> {
        let size = self.get("MIDlet-Data-Size")?;
        size.bytes().all(|byte| byte.is_ascii_digit()).then(|| size.parse().ok()).flatten()
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::{JarManifest, Suite};
    use crate::headers::values::slug;

    /// The `j2me` medium a suite describes, keys 8 to 14 as the page defines them, each from
    /// [`Suite::get`].
    ///
    /// An attribute the suite leaves empty is left out. So is a version, a profile, a
    /// configuration or a data size out of the form the page gives it, and a data size of 0.
    impl From<Suite<'_>> for Medium {
        fn from(suite: Suite<'_>) -> Medium {
            let mut medium = Medium::new(slug("j2me"));
            let texts = [
                (8, suite.get("MIDlet-Name")),
                (9, suite.get("MIDlet-Vendor")),
                (10, suite.version()),
                (11, suite.get("MIDlet-Description")),
                (12, suite.profile()),
                (13, suite.configuration()),
            ];
            for (key, text) in texts {
                if let Some(text) = text.filter(|text| !text.is_empty()) {
                    medium = medium.kind_key(key, text);
                }
            }
            if let Some(size) = suite.data_size().filter(|&size| size > 0) {
                medium = medium.kind_key(14, size);
            }
            medium
        }
    }

    /// The `j2me` medium a manifest alone describes, which has every attribute the page reads.
    impl From<&JarManifest> for Medium {
        fn from(manifest: &JarManifest) -> Medium {
            Medium::from(Suite { manifest, jad: None })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// The page's example suite's manifest, with a second section and a long value continued.
    const MANIFEST: &[u8] =
        b"Manifest-Version: 1.0\r\nMIDlet-Name: Example Game\r\nMIDlet-Vendor: Example Mob\r\n ile\r\n\
        MIDlet-Version: 1.0.2\r\nMIDlet-1: Example Game, /icon.png, com.example.Game\r\n\
        MicroEdition-Profile: MIDP-2.0\r\nMicroEdition-Configuration: CLDC-1.1\r\n\r\n\
        Name: com/example/Game.class\r\nSHA1-Digest: AAAA\r\n\r\n";

    /// The JAD beside it.
    const JAD: &[u8] =
        b"MIDlet-Name:Example Game\nMIDlet-Vendor:   Example Mobile  \nMIDlet-Version: 1.0.2\n\
        MIDlet-Jar-URL: game.jar\nMIDlet-Jar-Size: 123456\nMIDlet-Data-Size: 2048\n";

    #[test]
    fn a_manifests_main_section_is_read_and_continued() {
        let manifest: JarManifest = read_back(MANIFEST);
        assert_eq!(manifest.get("MIDlet-Vendor"), Some("Example Mobile"));
        assert_eq!(manifest.get("MicroEdition-Profile"), Some("MIDP-2.0"));
        assert_eq!(manifest.get("SHA1-Digest"), None, "an entry's section is not the main one");
        assert_eq!(manifest.get("midlet-name"), None, "names are case-sensitive");
    }

    #[test]
    fn a_jads_values_lose_the_spaces_around_them() {
        let jad: Jad = read_back(JAD);
        assert_eq!(
            (jad.get("MIDlet-Name"), jad.get("MIDlet-Vendor")),
            (Some("Example Game"), Some("Example Mobile"))
        );
        assert_eq!(jad.get("MIDlet-Jar-URL"), Some("game.jar"));
    }

    #[test]
    fn a_suite_takes_each_attribute_from_either_and_none_they_disagree_on() {
        let manifest: JarManifest = read_back(MANIFEST);
        let jad: Jad = read_back(JAD);
        let suite = Suite { manifest: &manifest, jad: Some(&jad) };
        assert_eq!((suite.get("MIDlet-Name"), suite.data_size()), (Some("Example Game"), Some(2048)));
        assert_eq!(
            (suite.version(), suite.profile(), suite.configuration()),
            (Some("1.0.2"), Some("MIDP-2.0"), Some("CLDC-1.1"))
        );
        let other: Jad = read_back(b"MIDlet-Name: Another Game\nMIDlet-Version: 1.0.2\n");
        let disagreeing = Suite { manifest: &manifest, jad: Some(&other) };
        assert_eq!((disagreeing.get("MIDlet-Name"), disagreeing.version()), (None, Some("1.0.2")));
    }

    #[test]
    fn a_profile_among_several_is_the_midp_one() {
        let manifest: JarManifest =
            read_back(b"MicroEdition-Profile: VSCL-1.0 MIDP-2.0\nMIDlet-Version: 1.0.100\n");
        let suite = Suite { manifest: &manifest, jad: None };
        assert_eq!((suite.profile(), suite.version()), (Some("MIDP-2.0"), None));
        let both: JarManifest = read_back(b"MicroEdition-Profile: MIDP-1.0 MIDP-2.0\n");
        assert_eq!(Suite { manifest: &both, jad: None }.profile(), None);
    }

    #[test]
    fn what_is_not_a_suites_manifest_or_jad_is_not_read() {
        assert_eq!(
            JarManifest::read(b"Manifest-Version: 1.0\r\nMain-Class: App\r\n"),
            None,
            "no MIDlet attribute"
        );
        assert_eq!(JarManifest::read(b"MIDlet-Name:Game\r\n"), None, "no space after the colon");
        assert_eq!(JarManifest::read(b" MIDlet-Name: Game\r\n"), None, "a continuation of nothing");
        assert_eq!(Jad::read(b"MIDlet-Name Game\n"), None, "no colon");
        assert_eq!(Jad::read(b"[MIDlet]\nMIDlet-Name: Game\n"), None, "a line that is no attribute");
        assert_eq!(Jad::read(b"MIDlet-Name: \xFF\n"), None, "not UTF-8");
    }

    #[test]
    fn any_file_read_gives_its_bytes_back() {
        let names = ["MIDlet-Name", "MIDlet-Vendor", "MIDlet-Version", "MicroEdition-Profile", "X-Other"];
        let file = |noise: &mut Noise, continued: bool| {
            let mut file = Vec::new();
            for _ in 0..=noise.byte() % 6 {
                file.extend_from_slice(names[usize::from(noise.byte()) % names.len()].as_bytes());
                file.extend_from_slice(b": ");
                let len = noise.byte() % 20;
                file.extend((0..len).map(|_| b'!' + noise.byte() % 94));
                file.extend_from_slice(b"\r\n");
                if continued && noise.byte().is_multiple_of(4) {
                    file.extend_from_slice(b" more\r\n");
                }
            }
            file
        };
        round_trips::<JarManifest>(500, |noise| file(noise, true));
        round_trips::<Jad>(500, |noise| file(noise, false));
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{JAD, MANIFEST};
        use crate::headers::j2me::{Jad, JarManifest, Suite};
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        #[test]
        fn the_pages_example_from_the_manifest_alone() {
            let medium = Medium::from(&read_back::<JarManifest>(MANIFEST));
            conforms(&medium);
            let expected = Medium::new(slug("j2me"))
                .kind_key(8, "Example Game")
                .kind_key(9, "Example Mobile")
                .kind_key(10, "1.0.2")
                .kind_key(12, "MIDP-2.0")
                .kind_key(13, "CLDC-1.1");
            assert_eq!(medium, expected);
        }

        #[test]
        fn the_jad_adds_what_the_manifest_lacks() {
            let manifest: JarManifest = read_back(MANIFEST);
            let jad: Jad = read_back(JAD);
            let medium = Medium::from(Suite { manifest: &manifest, jad: Some(&jad) });
            conforms(&medium);
            assert_eq!(medium.kind_keys.get(&14), Some(&2048u64.into()));
            assert_eq!(medium.kind_keys.get(&8), Some(&"Example Game".into()));
        }

        #[test]
        fn values_out_of_form_are_left_out() {
            let manifest: JarManifest = read_back(
                b"MIDlet-Name: \r\nMIDlet-Version: 1.0b\r\nMicroEdition-Profile: MIDP-3.0\r\n\
                  MicroEdition-Configuration: CDC-1.0\r\nMIDlet-Data-Size: 0\r\n",
            );
            let medium = Medium::from(&manifest);
            conforms(&medium);
            assert_eq!(medium, Medium::new(slug("j2me")));
        }
    }
}
