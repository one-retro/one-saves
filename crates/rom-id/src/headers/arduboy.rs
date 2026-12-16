//! Arduboy: an `.arduboy` package's `info.json`, an Arduboy FX slot's header, and the
//! [`arduboy`](https://docs.1retro.com/specifications/media/arduboy/) medium they describe.
//!
//! An `.arduboy` package is a ZIP holding a game's binaries and an `info.json` that names the
//! game and the device each binary is built for. A game on an Arduboy FX sits in a slot of the FX
//! flash chip instead, behind a 256-byte header signed `ARDUBOY`. The header gives the slot's
//! place on the chip and four strings: the title, the version, the developer and a line of
//! information. A slot whose program page is $FFFF holds a category of the chip's menu rather
//! than a game, and its strings are the category's title and information.
//!
//! [ardugotools](https://pkg.go.dev/github.com/randomouscrap98/ardugotools/arduboy) reads both,
//! and is the reference for the slot header and for the keys of `info.json`. This crate has no
//! JSON dependency, so `headers::json`, the small, strict parser of RFC 8259 a PS5 disc's
//! `bd/param.json` is read with too, reads `info.json`.

use super::HeaderReader;
use super::json::{self, Json, member};
use super::values::unpadded;

/// What an FX slot's header opens with.
const FX_SIGNATURE: &[u8; 7] = b"ARDUBOY";
/// An FX slot header's length.
const FX_LEN: usize = 256;
/// Where an FX slot header's strings start.
const FX_META: usize = 57;

/// An `.arduboy` package's `info.json`: its bytes as they were, and the fields the page reads.
///
/// ```
/// use rom_id::headers::{HeaderReader, arduboy::ArduboyInfo};
///
/// let json = br#"{"title": "Example Game", "binaries": [{"filename": "game.hex", "device": "ArduboyFX"}]}"#;
/// let info = ArduboyInfo::read(json).unwrap();
/// assert_eq!(info.title.as_deref(), Some("Example Game"));
/// assert_eq!(info.binaries[0].device.as_deref(), Some("ArduboyFX"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArduboyInfo {
    /// The file, every byte as it was read.
    pub file: Vec<u8>,
    /// `title`, where it is a string.
    pub title: Option<String>,
    /// `author`, where it is a string.
    pub author: Option<String>,
    /// `version`, where it is a string.
    pub version: Option<String>,
    /// `description`, where it is a string.
    pub description: Option<String>,
    /// `binaries`, each entry that is an object, in order.
    pub binaries: Vec<ArduboyBinary>,
}

/// An entry of `info.json`'s `binaries`: one binary in the package, its own ROM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArduboyBinary {
    /// `title`, where it is a string.
    pub title: Option<String>,
    /// `filename`, the binary's file in the package, where it is a string.
    pub filename: Option<String>,
    /// `device`, what the binary is built for, where it is a string: `Arduboy`, `ArduboyFX` or
    /// `ArduboyMini`.
    pub device: Option<String>,
}

impl ArduboyBinary {
    /// The page's slug for the device the binary is built for. ardugotools compares the name
    /// ignoring case, and so does this.
    #[must_use]
    pub fn device_slug(&self) -> Option<&'static str> {
        let device = self.device.as_deref()?;
        [("Arduboy", "arduboy"), ("ArduboyFX", "arduboy-fx"), ("ArduboyMini", "arduboy-mini")]
            .into_iter()
            .find(|(name, _)| device.eq_ignore_ascii_case(name))
            .map(|(_, slug)| slug)
    }
}

impl HeaderReader for ArduboyInfo {
    /// Reads an `info.json`, which the caller takes out of the package.
    ///
    /// The file has to be JSON as RFC 8259 defines it, in UTF-8 with no byte order mark, nested no
    /// more than 32 deep. No object in it can give a key twice. Its top has to be an object with a
    /// `binaries` array, which every package has.
    fn read(file: &[u8]) -> Option<Self> {
        let Json::Object(fields) = json::parse(file)? else { return None };
        let Json::Array(entries) = member(&fields, "binaries")? else { return None };
        let text = |fields: &[(String, Json)], key: &str| {
            member(fields, key).and_then(Json::as_str).map(str::to_owned)
        };
        let binaries = entries
            .iter()
            .filter_map(|entry| match entry {
                Json::Object(binary) => Some(ArduboyBinary {
                    title: text(binary, "title"),
                    filename: text(binary, "filename"),
                    device: text(binary, "device"),
                }),
                _ => None,
            })
            .collect();
        Some(ArduboyInfo {
            file: file.to_vec(),
            title: text(&fields, "title"),
            author: text(&fields, "author"),
            version: text(&fields, "version"),
            description: text(&fields, "description"),
            binaries,
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        self.file.clone()
    }
}

/// An Arduboy FX slot's header: 256 bytes, big-endian, signed `ARDUBOY`.
///
/// The signature is always `ARDUBOY`, so it is not kept: [`read`](HeaderReader::read) takes
/// nothing else and [`to_bytes`](HeaderReader::to_bytes) writes it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FxSlotHeader {
    /// $07: the category the slot is in, an index into the chip's menu.
    pub category: u8,
    /// $08: the page the previous slot starts at.
    pub previous_page: u16,
    /// $0A: the page the next slot starts at.
    pub next_page: u16,
    /// $0C: the slot's size, in 256-byte pages.
    pub slot_pages: u16,
    /// $0E: the program's size, in units of 128 bytes.
    pub program_pages: u8,
    /// $0F: the page the program starts at, or $FFFF for a category's slot.
    pub program_page: u16,
    /// $11: the page the FX data starts at, or $FFFF for none.
    pub data_page: u16,
    /// $13: the page the FX save starts at, or $FFFF for none.
    pub save_page: u16,
    /// $15: the FX data's size, in 256-byte pages.
    pub data_pages: u16,
    /// $17: two bytes ardugotools gives no meaning.
    pub reserved: [u8; 2],
    /// $19: the SHA-256 of the program and the data.
    pub hash: [u8; 32],
    /// $39: the strings, each ending at a NUL, and the $FF the rest of the page is erased to: see
    /// [`strings`](FxSlotHeader::strings).
    pub meta: [u8; 199],
}

impl HeaderReader for FxSlotHeader {
    /// Reads a slot header at the start of `file`: a slot as it sits on the FX chip, or a chip's
    /// image from the slot on.
    fn read(file: &[u8]) -> Option<Self> {
        let b: &[u8; FX_LEN] = file.get(..FX_LEN)?.try_into().ok()?;
        if b[..7] != FX_SIGNATURE[..] {
            return None;
        }
        let half = |at: usize| u16::from_be_bytes([b[at], b[at + 1]]);
        Some(FxSlotHeader {
            category: b[0x07],
            previous_page: half(0x08),
            next_page: half(0x0A),
            slot_pages: half(0x0C),
            program_pages: b[0x0E],
            program_page: half(0x0F),
            data_page: half(0x11),
            save_page: half(0x13),
            data_pages: half(0x15),
            reserved: [b[0x17], b[0x18]],
            hash: b[0x19..FX_META].try_into().ok()?,
            meta: b[FX_META..].try_into().ok()?,
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(FX_LEN);
        bytes.extend_from_slice(FX_SIGNATURE);
        bytes.extend_from_slice(&[self.category]);
        for half in [self.previous_page, self.next_page, self.slot_pages] {
            bytes.extend_from_slice(&half.to_be_bytes());
        }
        bytes.push(self.program_pages);
        for half in [self.program_page, self.data_page, self.save_page, self.data_pages] {
            bytes.extend_from_slice(&half.to_be_bytes());
        }
        bytes.extend_from_slice(&self.reserved);
        bytes.extend_from_slice(&self.hash);
        bytes.extend_from_slice(&self.meta);
        bytes
    }
}

impl FxSlotHeader {
    /// Whether the slot holds a category of the chip's menu rather than a game.
    #[must_use]
    pub fn is_category(&self) -> bool {
        self.program_page == 0xFFFF
    }

    /// The strings, in order: a game's title, version, developer and information, or a
    /// category's title and information. Each is UTF-8, as the tools that build a chip write it,
    /// and `None` where it is empty or not UTF-8.
    #[must_use]
    pub fn strings(&self) -> Vec<Option<String>> {
        unpadded(&self.meta, b"\0\xFF")
            .split(|&byte| byte == 0)
            .map(|text| std::str::from_utf8(text).ok().filter(|text| !text.is_empty()).map(str::to_owned))
            .collect()
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::{ArduboyBinary, ArduboyInfo, FxSlotHeader};
    use crate::headers::NoMedium;
    use crate::headers::values::slug;

    /// A package's `info.json` and the binary in it whose hashes the `game` map holds.
    #[derive(Debug, Clone, Copy)]
    pub struct PackageBinary<'a> {
        /// The package's `info.json`.
        pub info: &'a ArduboyInfo,
        /// The binary, one of `info.binaries`.
        pub binary: &'a ArduboyBinary,
    }

    /// The `arduboy` medium a package describes: keys 8 to 11 from `info.json`'s top. `device` is
    /// there only where every binary in the package is built for the one device, so that it is
    /// the device of whichever binary was hashed. [`PackageBinary`] names the binary where they
    /// differ.
    impl From<&ArduboyInfo> for Medium {
        fn from(info: &ArduboyInfo) -> Medium {
            let mut medium = package(info);
            let mut devices = info.binaries.iter().map(ArduboyBinary::device_slug);
            if let Some(Some(device)) = devices.next()
                && devices.all(|other| other == Some(device))
            {
                medium = medium.kind_key(12, device);
            }
            medium
        }
    }

    /// The `arduboy` medium one binary of a package describes: keys 8 to 11 from `info.json`'s
    /// top, and `device` from the binary's entry.
    impl From<PackageBinary<'_>> for Medium {
        fn from(of: PackageBinary<'_>) -> Medium {
            let medium = package(of.info);
            match of.binary.device_slug() {
                Some(device) => medium.kind_key(12, device),
                None => medium,
            }
        }
    }

    /// Keys 8 to 11 from `info.json`'s top, each left out where it is empty.
    fn package(info: &ArduboyInfo) -> Medium {
        let mut medium = Medium::new(slug("arduboy"));
        let texts = [(8, &info.title), (9, &info.author), (10, &info.version), (11, &info.description)];
        for (key, text) in texts {
            if let Some(text) = text.as_deref().filter(|text| !text.is_empty()) {
                medium = medium.kind_key(key, text);
            }
        }
        medium
    }

    /// The `arduboy` medium a game's FX slot describes: its title, version, developer and
    /// information as keys 8, 10, 9 and 11.
    ///
    /// `device` is left out: a slot holds an Arduboy game as readily as one built for the FX, and
    /// says not which. A category's slot is no game, and gives no medium.
    impl TryFrom<&FxSlotHeader> for Medium {
        type Error = NoMedium;

        fn try_from(header: &FxSlotHeader) -> Result<Medium, NoMedium> {
            if header.is_category() {
                return Err(NoMedium("an FX slot that holds a category of the menu, not a game"));
            }
            let mut medium = Medium::new(slug("arduboy"));
            for (key, text) in [8, 10, 9, 11].into_iter().zip(header.strings()) {
                if let Some(text) = text {
                    medium = medium.kind_key(key, text);
                }
            }
            Ok(medium)
        }
    }
}

#[cfg(feature = "medium")]
pub use medium::PackageBinary;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// The page's example package, built for the FX alone.
    const INFO: &[u8] = br#"{
  "schemaVersion": 3,
  "title": "Example Game",
  "author": "A. Developer",
  "version": "1.1",
  "description": "",
  "date": "2024-01-01",
  "binaries": [
    { "title": "Example Game", "filename": "game.hex", "device": "ArduboyFX", "cartimage": "cart.png" }
  ]
}
"#;

    /// An FX slot's header for a game with these strings, its program at page $0123.
    fn slot(strings: &[&str]) -> Vec<u8> {
        let mut file = vec![0xFFu8; FX_LEN + 0x100];
        file[..7].copy_from_slice(FX_SIGNATURE);
        file[0x07] = 2;
        file[0x0C..0x0E].copy_from_slice(&0x0040u16.to_be_bytes());
        file[0x0E] = 0x40;
        file[0x0F..0x11].copy_from_slice(&0x0123u16.to_be_bytes());
        file[0x19..FX_META].copy_from_slice(&[0xAB; 32]);
        let mut at = FX_META;
        for text in strings {
            file[at..at + text.len()].copy_from_slice(text.as_bytes());
            file[at + text.len()] = 0;
            at += text.len() + 1;
        }
        file
    }

    #[test]
    fn info_json_gives_the_package_and_each_binary() {
        let info: ArduboyInfo = read_back(INFO);
        assert_eq!((info.title.as_deref(), info.version.as_deref()), (Some("Example Game"), Some("1.1")));
        assert_eq!(info.description.as_deref(), Some(""));
        assert_eq!(info.binaries.len(), 1);
        assert_eq!(
            (info.binaries[0].filename.as_deref(), info.binaries[0].device_slug()),
            (Some("game.hex"), Some("arduboy-fx"))
        );
    }

    #[test]
    fn json_escapes_are_read() {
        let info: ArduboyInfo =
            read_back(br#"{"title":"Caf\u00e9 \ud83c\udfae \"Go\"\/","binaries":[],"n":-1.5e+3}"#);
        assert_eq!(info.title.as_deref(), Some("Caf\u{e9} \u{1F3AE} \"Go\"/"));
    }

    #[test]
    fn what_is_not_strict_json_with_binaries_is_not_read() {
        let refused: [&[u8]; 9] = [
            br#"{"title": "No binaries"}"#,
            br#"[{"binaries": []}]"#,
            br#"{"binaries": [],}"#,
            br#"{"binaries": [], "binaries": []}"#,
            br#"{"binaries": []} trailing"#,
            br#"{"binaries": [01]}"#,
            b"{\"binaries\": [], \"t\": \"tab\there\"}",
            br#"{"binaries": [], "t": "\ud800"}"#,
            b"\xEF\xBB\xBF{\"binaries\": []}",
        ];
        for json in refused {
            assert_eq!(ArduboyInfo::read(json), None, "{}", String::from_utf8_lossy(json));
        }
        let deep = format!("{{\"binaries\": {}{}}}", "[".repeat(40), "]".repeat(40));
        assert_eq!(ArduboyInfo::read(deep.as_bytes()), None, "nested too deep");
    }

    #[test]
    fn an_fx_slot_gives_its_strings() {
        let header: FxSlotHeader = read_back(&slot(&["Example Game", "1.1", "A. Developer", "A game."]));
        let strings = header.strings();
        let strings: Vec<Option<&str>> = strings.iter().map(Option::as_deref).collect();
        assert_eq!(strings, [Some("Example Game"), Some("1.1"), Some("A. Developer"), Some("A game.")]);
        assert_eq!(
            (header.category, header.program_page, header.data_page, header.is_category()),
            (2, 0x123, 0xFFFF, false)
        );
        let mut category = slot(&["Arcade", "Fast games."]);
        category[0x0F..0x11].copy_from_slice(&[0xFF, 0xFF]);
        assert!(read_back::<FxSlotHeader>(&category).is_category());
    }

    #[test]
    fn what_is_not_an_fx_slot_header_is_not_read() {
        let mut file = slot(&["Game"]);
        file[6] = b'X';
        assert_eq!(FxSlotHeader::read(&file), None);
        assert_eq!(FxSlotHeader::read(&slot(&["Game"])[..255]), None, "too short");
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<FxSlotHeader>(500, |noise: &mut Noise| {
            let mut file = noise.bytes(FX_LEN);
            file[..7].copy_from_slice(FX_SIGNATURE);
            file
        });
        round_trips::<ArduboyInfo>(500, |noise: &mut Noise| {
            let mut json = String::from("{\"binaries\": [");
            for i in 0..noise.byte() % 3 {
                let device = ["Arduboy", "ArduboyFX", "ArduboyMini", "Other"][usize::from(noise.byte() % 4)];
                json.push_str(if i > 0 { "," } else { "" });
                json.push_str("{\"device\": \"");
                json.push_str(device);
                json.push_str("\", \"size\": ");
                json.push_str(&noise.byte().to_string());
                json.push('}');
            }
            json.push_str("], \"title\": \"");
            json.extend((0..noise.byte() % 16).map(|_| char::from(b'a' + noise.byte() % 26)));
            json.push_str("\"}");
            json.into_bytes()
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{INFO, slot};
        use crate::headers::arduboy::{ArduboyInfo, FxSlotHeader, PackageBinary};
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        #[test]
        fn the_pages_example() {
            let medium = Medium::from(&read_back::<ArduboyInfo>(INFO));
            conforms(&medium);
            let expected = Medium::new(slug("arduboy"))
                .kind_key(8, "Example Game")
                .kind_key(9, "A. Developer")
                .kind_key(10, "1.1")
                .kind_key(12, "arduboy-fx");
            assert_eq!(medium, expected);
        }

        #[test]
        fn a_package_for_several_devices_names_the_hashed_binarys() {
            let info: ArduboyInfo = read_back(
                br#"{"title": "Two", "binaries": [{"device": "Arduboy"}, {"device": "arduboymini"}]}"#,
            );
            let package = Medium::from(&info);
            conforms(&package);
            assert_eq!(package, Medium::new(slug("arduboy")).kind_key(8, "Two"));
            let mini = Medium::from(PackageBinary { info: &info, binary: &info.binaries[1] });
            conforms(&mini);
            assert_eq!(mini.kind_keys.get(&12), Some(&"arduboy-mini".into()));
        }

        #[test]
        fn a_game_slot_gives_its_strings_and_a_category_none() {
            let header: FxSlotHeader = read_back(&slot(&["Example Game", "1.1", "A. Developer"]));
            let medium = Medium::try_from(&header).unwrap();
            conforms(&medium);
            let expected = Medium::new(slug("arduboy"))
                .kind_key(8, "Example Game")
                .kind_key(9, "A. Developer")
                .kind_key(10, "1.1");
            assert_eq!(medium, expected);
            let mut category = slot(&["Arcade"]);
            category[0x0F..0x11].copy_from_slice(&[0xFF, 0xFF]);
            assert!(Medium::try_from(&read_back::<FxSlotHeader>(&category)).is_err());
        }
    }
}
