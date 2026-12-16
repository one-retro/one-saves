//! PlayStation 5: a disc's `bd/param.json`, and the
//! [`ps5`](https://docs.1retro.com/specifications/media/ps5/) medium it describes.
//!
//! The file is a binary prefix, then a JSON object. Neither is documented by Sony. The only
//! description is [one disc's analysis](https://raleighlittles.github.io/blog/ps5-game-disc-analysis),
//! which found the prefix's magic, `SCECDF`, and the JSON starting at $800. [`Ps5Param`] keeps the
//! prefix as it found it, the JSON as the file spells it, and the JSON parsed beside it. The
//! crate has no JSON library, so `headers::json`, the small parser an Arduboy package's
//! `info.json` is read with too, reads it. It takes RFC 8259 as it is written, and refuses
//! whatever RFC 8259 does not allow, and a name given twice in one object.
//!
//! The file is one of its own on the disc. The caller takes it out.

use super::HeaderReader;
pub use super::json::Json;
use super::json::{self, member};

/// Where the JSON starts, after the binary prefix.
const JSON_AT: usize = 0x800;

/// A PS5 disc's `bd/param.json`: its binary prefix, and the JSON object after it.
///
/// [`to_bytes`](HeaderReader::to_bytes) gives back [`prefix`](Ps5Param::prefix),
/// [`json`](Ps5Param::json) and [`padding`](Ps5Param::padding).
/// [`object`](Ps5Param::object) is what `json` parses to, and the accessors read the members the
/// page names from it.
///
/// ```
/// use rom_id::headers::{HeaderReader, ps5::Ps5Param};
///
/// let mut file = b"SCECDF".to_vec();
/// file.resize(0x800, 0);
/// file.extend_from_slice(br#"{"disc":[{"masterDataId":"PPSA07783","role":"Play Disc"}],"discTotal":1}"#);
/// let param = Ps5Param::read(&file).unwrap();
/// assert_eq!((param.master_data_id(), param.disc_total()), (Some("PPSA07783"), Some(1)));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ps5Param {
    /// $000 to $7FF: the binary prefix, opening with `SCECDF`. Nothing else in it is understood,
    /// so it is kept as it was.
    pub prefix: Vec<u8>,
    /// From $800 to the object's closing brace: the JSON, as the file spells it, whitespace before
    /// the object included.
    pub json: String,
    /// What follows the object to the end of the file: JSON's whitespace, or NULs.
    pub padding: Vec<u8>,
    /// The object [`json`](Ps5Param::json) holds, its members in the file's order. Read from
    /// `json`, and not written back: `to_bytes` gives `json` itself.
    pub object: Vec<(String, Json)>,
}

impl HeaderReader for Ps5Param {
    /// Reads a `bd/param.json`: $800 bytes of prefix, then a JSON object, then nothing but
    /// whitespace or NULs to the end of `file`.
    fn read(file: &[u8]) -> Option<Self> {
        let (prefix, rest) = file.split_at_checked(JSON_AT)?;
        let (Json::Object(object), end) = json::parse_prefix(rest)? else { return None };
        let (json, padding) = rest.split_at(end);
        if !padding.iter().all(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0)) {
            return None;
        }
        Some(Ps5Param {
            prefix: prefix.to_vec(),
            json: String::from_utf8(json.to_vec()).ok()?,
            padding: padding.to_vec(),
            object,
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        [&self.prefix[..], self.json.as_bytes(), &self.padding].concat()
    }
}

impl Ps5Param {
    /// The member of the object named `name`.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Json> {
        member(&self.object, name)
    }

    /// `masterDataId`, the product code. The analysed disc gives it in each entry of `disc`, an
    /// array with an entry for each disc of the set, rather than at the top. So this is the one
    /// every `masterDataId` in either place gives, and `None` where they differ, where one is not
    /// a string, or where there is none.
    #[must_use]
    pub fn master_data_id(&self) -> Option<&str> {
        let discs = match self.get("disc") {
            Some(Json::Array(discs)) => &discs[..],
            Some(_) => return None,
            None => &[],
        };
        let mut ids = self
            .get("masterDataId")
            .into_iter()
            .chain(discs.iter().filter_map(|disc| disc.get("masterDataId")));
        let first = ids.next()?.as_str()?;
        ids.all(|id| id.as_str() == Some(first)).then_some(first)
    }

    /// `masterVersion`, the disc master's version, as written: `01.00`.
    #[must_use]
    pub fn master_version(&self) -> Option<&str> {
        self.get("masterVersion")?.as_str()
    }

    /// `discNumber`. Whether it counts from 0 or from 1 is not known.
    #[must_use]
    pub fn disc_number(&self) -> Option<u64> {
        self.get("discNumber")?.as_u64()
    }

    /// `discTotal`, how many discs the set has.
    #[must_use]
    pub fn disc_total(&self) -> Option<u64> {
        self.get("discTotal")?.as_u64()
    }

    /// `requiredSystemSoftwareVersion` as the file writes it: `0x0700000000000000`.
    #[must_use]
    pub fn required_system_software_version(&self) -> Option<&str> {
        self.get("requiredSystemSoftwareVersion")?.as_str()
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::Ps5Param;
    use crate::headers::sfo::{bcd_version, is_title_id};
    use crate::headers::values::slug;

    /// The `ps5` medium a disc's `bd/param.json` describes, keys 8 to 11 as the page defines them.
    ///
    /// `title_id` is the one `masterDataId` the file gives, where it is four letters and five
    /// digits. `disc_count` is `discTotal` where it is 1 or more. `firmware` is
    /// `requiredSystemSoftwareVersion`'s first two bytes, where it is `0x` and sixteen hexadecimal
    /// digits whose first four are binary-coded decimal. `discNumber` is not carried, as the page
    /// says. A disc keeps no save and has no clock, so `save` and `clock` are absent.
    impl From<&Ps5Param> for Medium {
        fn from(param: &Ps5Param) -> Medium {
            let mut medium = Medium::new(slug("ps5"));
            if let Some(id) = param.master_data_id().filter(|id| is_title_id(id)) {
                medium = medium.kind_key(8, id);
            }
            if let Some(version) = param.master_version().filter(|version| !version.is_empty()) {
                medium = medium.kind_key(9, version);
            }
            if let Some(total) = param.disc_total().filter(|&total| total >= 1) {
                medium = medium.kind_key(10, total);
            }
            if let Some(firmware) = param.required_system_software_version().and_then(firmware) {
                medium = medium.kind_key(11, firmware);
            }
            medium
        }
    }

    /// `0x0700000000000000` as `7.00`.
    fn firmware(version: &str) -> Option<String> {
        let digits = version.strip_prefix("0x").filter(|digits| digits.len() == 16)?;
        let [major, minor, ..] = u64::from_str_radix(digits, 16).ok()?.to_be_bytes();
        // `from_str_radix` takes a sign, which the file never writes.
        digits.bytes().all(|byte| byte.is_ascii_hexdigit()).then(|| bcd_version(major, minor)).flatten()
    }

    #[cfg(test)]
    mod tests {
        use super::firmware;

        #[test]
        fn the_system_version_is_its_first_two_bytes() {
            assert_eq!(firmware("0x0700000000000000").as_deref(), Some("7.00"));
            assert_eq!(firmware("0x1002000000000000").as_deref(), Some("10.02"));
            assert_eq!(firmware("0x0A00000000000000"), None, "not binary-coded decimal");
            assert_eq!(firmware("0x07000000"), None);
            assert_eq!(firmware("0x+700000000000000"), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// The JSON the analysed disc holds.
    pub(super) const JEDI: &str = r#"{
  "disc": [
    {
      "masterDataId": "PPSA07783",
      "role": "Play Disc"
    }
  ],
  "discNumber": 0,
  "discTotal": 1,
  "masterVersion": "01.00",
  "pubtoolsVersion": "1.89",
  "requiredSystemSoftwareVersion": "0x0700000000000000"
}"#;

    /// A `bd/param.json` holding `json`, with a prefix that opens with the magic.
    pub(super) fn file(json: &str) -> Vec<u8> {
        let mut file = b"SCECDF\0\0\x02\x01".to_vec();
        file.resize(JSON_AT, 0);
        file.extend_from_slice(json.as_bytes());
        file
    }

    #[test]
    fn the_members_the_page_names_read() {
        let mut bytes = file(JEDI);
        bytes.extend_from_slice(b"\n\0\0\0");
        let param: Ps5Param = read_back(&bytes);
        assert_eq!(param.master_data_id(), Some("PPSA07783"));
        assert_eq!(param.master_version(), Some("01.00"));
        assert_eq!((param.disc_number(), param.disc_total()), (Some(0), Some(1)));
        assert_eq!(param.required_system_software_version(), Some("0x0700000000000000"));
        assert_eq!(param.padding, b"\n\0\0\0");
        assert_eq!(param.get("pubtoolsVersion"), Some(&Json::String("1.89".into())));
    }

    #[test]
    fn a_product_code_given_twice_has_to_agree() {
        let two = r#"{"disc":[{"masterDataId":"PPSA01234"},{"masterDataId":"PPSA01235"}]}"#;
        assert_eq!(read_back::<Ps5Param>(&file(two)).master_data_id(), None);
        let same =
            r#"{"masterDataId":"PPSA01234","disc":[{"masterDataId":"PPSA01234"},{"role":"Data Disc"}]}"#;
        assert_eq!(read_back::<Ps5Param>(&file(same)).master_data_id(), Some("PPSA01234"));
    }

    #[test]
    fn json_reads_as_rfc_8259_writes_it() {
        let parse = |json: &str| Ps5Param::read(&file(json)).map(|param| param.object);
        let object = parse(r#" {"a":"é😀\n\"","b":[-0.5e+3,true,false,null,{}],"c":[]}"#).unwrap();
        assert_eq!(object[0], ("a".into(), Json::String("é😀\n\"".into())));
        let b = Json::Array(vec![
            Json::Number("-0.5e+3".into()),
            Json::Bool(true),
            Json::Bool(false),
            Json::Null,
            Json::Object(vec![]),
        ]);
        assert_eq!(object[1], ("b".into(), b));
        assert_eq!(Json::Number("1".into()).as_u64(), Some(1));
        assert_eq!(Json::Number("-1".into()).as_u64(), None);
        for bad in [
            r#"{"a":01}"#,
            r#"{"a":1.}"#,
            r#"{"a":"\x"}"#,
            r#"{"a":"\ud83d"}"#,
            "{\"a\":\"tab\there\"}",
            r#"{"a":1,}"#,
            r#"{"a":1,"a":2}"#,
            r#"{"a":tru}"#,
            r#"["not an object"]"#,
            r#"{"a":1} {}"#,
            r#"{"a":1"#,
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        let deep = format!("{{\"a\":{}{}}}", "[".repeat(40), "]".repeat(40));
        assert_eq!(parse(&deep), None, "nested too deep");
    }

    #[test]
    fn what_is_not_a_bd_param_json_is_not_read() {
        let bytes = file(JEDI);
        // The object a byte early or late, and a file that ends inside the prefix.
        assert_eq!(Ps5Param::read(&bytes[1..]), None);
        assert_eq!(Ps5Param::read(&[&[0][..], &bytes].concat()), None);
        assert_eq!(Ps5Param::read(&bytes[..JSON_AT]), None);
        // Something after the object that is not padding.
        assert_eq!(Ps5Param::read(&[&bytes[..], b"\0x"].concat()), None);
        // Bytes that are not UTF-8 inside a string.
        let mut latin1 = file(r#"{"a":"caf_"}"#);
        let at = latin1.len() - 3;
        latin1[at] = 0xE9;
        assert_eq!(Ps5Param::read(&latin1), None);
    }

    #[test]
    fn any_param_json_read_gives_its_bytes_back() {
        round_trips::<Ps5Param>(500, |noise: &mut Noise| {
            let mut bytes = noise.bytes(JSON_AT);
            let spaces = [" ", "\n", "\t", "\r\n", ""];
            let space = |noise: &mut Noise| spaces[usize::from(noise.byte()) % spaces.len()];
            let members =
                ["\"discTotal\":2", "\"masterVersion\":\"01.\\u0030\"", "\"x\":[1,2.5,-3e2]", "\"y\":null"];
            let mut json = format!("{}{{", space(noise));
            let mut first = true;
            for member in members {
                if noise.byte() & 1 == 0 {
                    let comma = if first { "" } else { "," };
                    let (before, after) = (space(noise), space(noise));
                    write!(json, "{comma}{before}{member}{after}").unwrap();
                    first = false;
                }
            }
            json.push('}');
            bytes.extend_from_slice(json.as_bytes());
            bytes.extend((0..noise.byte() % 8).map(|_| [0, b' ', b'\n'][usize::from(noise.byte() % 3)]));
            bytes
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{JEDI, file};
        use crate::headers::ps5::Ps5Param;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(json: &str) -> Medium {
            let param: Ps5Param = read_back(&file(json));
            let medium = Medium::from(&param);
            conforms(&medium);
            medium
        }

        #[test]
        fn the_analysed_disc_gives_the_pages_example() {
            let expected = Medium::new(slug("ps5"))
                .kind_key(8, "PPSA07783")
                .kind_key(9, "01.00")
                .kind_key(10, 1u64)
                .kind_key(11, "7.00");
            assert_eq!(medium(JEDI), expected);
        }

        #[test]
        fn what_does_not_fit_the_page_is_left_out() {
            let odd = r#"{"masterDataId":"PPSA-07783","masterVersion":"","discTotal":0,
                "requiredSystemSoftwareVersion":"7.00"}"#;
            assert_eq!(medium(odd), Medium::new(slug("ps5")));
        }
    }
}
