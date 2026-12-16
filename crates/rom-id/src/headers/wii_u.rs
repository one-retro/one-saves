//! Wii U: a title's `meta/meta.xml` and its TMD, and the
//! [`wii-u`](https://docs.1retro.com/specifications/media/wii-u/) medium they describe.
//!
//! `meta.xml` is an XML file that names the title, its product code, the regions it runs in, the
//! save data the console makes for it and the controllers it supports. The TMD, the title's
//! metadata, is a signed binary file that gives its title ID and version, among what the console
//! needs to install it. A disc holds both in its game partition, which is encrypted with the
//! disc's own key. An installed title holds them as files. The readers take each file's bytes as
//! the caller found them: on a disc, after it has decrypted the partition. No key is in this
//! module.
//!
//! The crate has no XML library, so `headers::xml`, a small and strict reader the TI-99/4A's RPK
//! layouts are read with too, reads it. A `meta.xml` is flat, a root element holding elements of
//! text, and this takes that much and refuses the rest.
//!
//! [WiiUBrew](https://wiiubrew.org/wiki/Meta.xml) is the reference for `meta.xml`, and its
//! [title metadata](https://wiiubrew.org/wiki/Title_metadata) page for the TMD.

use super::HeaderReader;
use super::xml::{self, Content};

/// A title's `meta/meta.xml`, verbatim, and the elements read from it.
///
/// [`to_bytes`](HeaderReader::to_bytes) gives back [`bytes`](WiiUMeta::bytes). The other fields
/// are what those bytes parse to, and are not written back.
///
/// ```
/// use rom_id::headers::{HeaderReader, wii_u::WiiUMeta};
///
/// let xml = br#"<?xml version="1.0" encoding="utf-8"?>
/// <menu type="complex" access="777">
///   <product_code type="string" length="32">WUP-P-AMKE</product_code>
///   <title_id type="hexBinary" length="8">000500001010EC00</title_id>
///   <longname_en type="string" length="512">Mario Kart 8</longname_en>
/// </menu>"#;
/// let meta = WiiUMeta::read(xml).unwrap();
/// assert_eq!(meta.text("product_code"), Some("WUP-P-AMKE"));
/// assert_eq!(meta.number("title_id"), Some(0x0005_0000_1010_EC00));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WiiUMeta {
    /// The file, as it was.
    pub bytes: Vec<u8>,
    /// The root element's name: `menu`, or `app` where a title's `meta.xml` is a copy of its
    /// `app.xml`, as WiiUBrew says a few are.
    pub root: String,
    /// The root element's attributes, in the file's order.
    pub attributes: Vec<(String, String)>,
    /// The elements inside the root, in the file's order.
    pub elements: Vec<MetaElement>,
}

/// One element of a `meta.xml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaElement {
    /// The element's name, such as `title_id`.
    pub name: String,
    /// Its attributes, in the file's order: `type`, and `length`.
    pub attributes: Vec<(String, String)>,
    /// Its text, its references to characters decoded and its line ends made `\n`, as XML reads
    /// them.
    pub text: String,
}

impl MetaElement {
    /// The value of the attribute named `name`.
    #[must_use]
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }
}

impl HeaderReader for WiiUMeta {
    /// Reads a `meta.xml`: UTF-8, a byte order mark or none, an XML declaration or none, and one
    /// root element named `menu` or `app` that holds elements of text and nothing deeper. No two
    /// elements inside the root share a name. Comments may sit between elements, and $00 bytes
    /// after the root, as some titles' files end. Anything else XML allows, such as a DOCTYPE,
    /// CDATA or an entity of the file's own, is refused, as `headers::xml` refuses it.
    fn read(file: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(file).ok()?;
        let root = xml::parse(text.trim_end_matches('\0'))?;
        if !matches!(root.name.as_str(), "menu" | "app") {
            return None;
        }
        let children = match root.content {
            Content::Elements(children) => children,
            Content::Space(_) => Vec::new(),
            Content::Text(_) => return None,
        };
        let mut elements: Vec<MetaElement> = Vec::with_capacity(children.len());
        for xml::Element { name, attributes, content } in children {
            let text = match content {
                Content::Text(text) | Content::Space(text) => text,
                Content::Elements(_) => return None,
            };
            if elements.iter().any(|element| element.name == name) {
                return None;
            }
            elements.push(MetaElement { name, attributes, text });
        }
        Some(WiiUMeta { bytes: file.to_vec(), root: root.name, attributes: root.attributes, elements })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        self.bytes.clone()
    }
}

impl WiiUMeta {
    /// The element named `name`.
    #[must_use]
    pub fn element(&self, name: &str) -> Option<&MetaElement> {
        self.elements.iter().find(|element| element.name == name)
    }

    /// The text of the element named `name`. `None` where there is no such element, or its text is
    /// empty.
    #[must_use]
    pub fn text(&self, name: &str) -> Option<&str> {
        Some(self.element(name)?.text.as_str()).filter(|text| !text.is_empty())
    }

    /// The element named `name` as a number, read as its `type` says: `hexBinary` in hexadecimal,
    /// `unsignedInt` in decimal. `None` for any other type, or text that is not such a number
    /// with nothing around it.
    #[must_use]
    pub fn number(&self, name: &str) -> Option<u64> {
        let element = self.element(name)?;
        let text = element.text.as_str();
        match element.attribute("type")? {
            "hexBinary" if (1..=16).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit()) => {
                u64::from_str_radix(text, 16).ok()
            }
            "unsignedInt" if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) => {
                text.parse().ok()
            }
            _ => None,
        }
    }
}

/// A Wii U title's TMD: its signature, its header, its content info records and its content
/// records, every byte of them.
///
/// The certificates a downloaded `title.tmd` carries after the content records are not the TMD's,
/// and are not read.
///
/// ```
/// use rom_id::headers::{HeaderReader, wii_u::WiiUTmd};
///
/// // A TMD of no contents, signed with RSA-2048 and SHA-256, for title $000500001010EC00 v64.
/// let mut tmd = vec![0u8; 0xB04];
/// tmd[..4].copy_from_slice(&0x0001_0004u32.to_be_bytes());
/// tmd[0x140..0x15A].copy_from_slice(b"Root-CA00000003-CP0000000b");
/// tmd[0x180] = 1;
/// tmd[0x18C..0x194].copy_from_slice(&0x0005_0000_1010_EC00u64.to_be_bytes());
/// tmd[0x1DC..0x1DE].copy_from_slice(&64u16.to_be_bytes());
/// let tmd = WiiUTmd::read(&tmd).unwrap();
/// assert_eq!((tmd.title_id, tmd.title_version), (0x0005_0000_1010_EC00, 64));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WiiUTmd {
    /// $000: the signature's type, $00010004 for RSA-2048 with SHA-256 on a Wii U.
    pub signature_type: u32,
    /// The signature, as long as its type says, and the padding after it that ends it on a
    /// multiple of 64 bytes.
    pub signature: Vec<u8>,
    /// The issuer, such as `Root-CA00000003-CP0000000b`, padded with NULs.
    pub issuer: [u8; 64],
    /// The TMD's own version: 1 on a Wii U.
    pub version: u8,
    /// The version of the CA's certificate revocation list.
    pub ca_crl_version: u8,
    /// The version of the signer's certificate revocation list.
    pub signer_crl_version: u8,
    /// Padding.
    pub padding: u8,
    /// The system version: the title ID of the OS the title runs on.
    pub system_version: u64,
    /// The title ID.
    pub title_id: u64,
    /// The title's type.
    pub title_type: u32,
    /// The group ID.
    pub group_id: u16,
    /// Reserved: 62 bytes, which the Wii used for a region and ratings.
    pub reserved: [u8; 62],
    /// The access rights.
    pub access_rights: u32,
    /// The title version.
    pub title_version: u16,
    /// The index of the content the title boots from. The number of contents, before it, is the
    /// length of [`contents`](WiiUTmd::contents).
    pub boot_index: u16,
    /// The minor version.
    pub minor_version: u16,
    /// The SHA-256 hash of the content info records.
    pub content_info_hash: [u8; 32],
    /// The 64 content info records.
    pub content_info: Vec<TmdContentInfo>,
    /// The content records, one per content.
    pub contents: Vec<TmdContent>,
}

/// A content info record: a group of content records, and their hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TmdContentInfo {
    /// Which content record the group starts at.
    pub index_offset: u16,
    /// How many content records the group has.
    pub command_count: u16,
    /// The SHA-256 hash of the group's records.
    pub hash: [u8; 32],
}

/// A content record: one of the title's contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TmdContent {
    /// The content's ID, which names its file.
    pub id: u32,
    /// The content's index.
    pub index: u16,
    /// The content's type.
    pub content_type: u16,
    /// The content's size in bytes.
    pub size: u64,
    /// The content's hash: SHA-1, padded with zeros to the length of SHA-256.
    pub hash: [u8; 32],
}

/// A TMD's header, from the issuer to the content info hash, after the signature.
const TMD_HEADER: usize = 0xC4;
/// How many content info records a Wii U TMD has.
const CONTENT_INFOS: usize = 64;
/// A content info record's length.
const CONTENT_INFO: usize = 0x24;
/// A content record's length.
const CONTENT: usize = 0x30;

/// How long a signature of each type is, with the padding after it.
fn signature_len(signature_type: u32) -> Option<usize> {
    Some(match signature_type {
        // RSA-4096, with SHA-1 and with SHA-256.
        0x0001_0000 | 0x0001_0003 => 0x200 + 0x3C,
        // RSA-2048.
        0x0001_0001 | 0x0001_0004 => 0x100 + 0x3C,
        // ECDSA.
        0x0001_0002 | 0x0001_0005 => 0x3C + 0x40,
        _ => return None,
    })
}

impl HeaderReader for WiiUTmd {
    /// Reads a TMD: a signature of a type the console knows, an issuer that starts at the root
    /// of Nintendo's certificates, `Root-`, version 1, and every content record the header counts.
    fn read(file: &[u8]) -> Option<Self> {
        let signature_type = u32::from_be_bytes(file.get(..4)?.try_into().ok()?);
        let at = 4 + signature_len(signature_type)?;
        let h = file.get(at..at + TMD_HEADER)?;
        let count = usize::from(u16::from_be_bytes([h[0x9E], h[0x9F]]));
        let infos = at + TMD_HEADER;
        let records = infos + CONTENT_INFOS * CONTENT_INFO;
        let end = records + count * CONTENT;
        if !h.starts_with(b"Root-") || h[0x40] != 1 || file.len() < end {
            return None;
        }
        let be16 = |b: &[u8], from: usize| u16::from_be_bytes([b[from], b[from + 1]]);
        let be32 =
            |b: &[u8], from: usize| u32::from_be_bytes([b[from], b[from + 1], b[from + 2], b[from + 3]]);
        let be64 = |b: &[u8], from: usize| (u64::from(be32(b, from)) << 32) | u64::from(be32(b, from + 4));
        let hash = |b: &[u8], from: usize| -> [u8; 32] { b[from..from + 32].try_into().expect("32 bytes") };
        Some(WiiUTmd {
            signature_type,
            signature: file[4..at].to_vec(),
            issuer: h[..0x40].try_into().ok()?,
            version: h[0x40],
            ca_crl_version: h[0x41],
            signer_crl_version: h[0x42],
            padding: h[0x43],
            system_version: be64(h, 0x44),
            title_id: be64(h, 0x4C),
            title_type: be32(h, 0x54),
            group_id: be16(h, 0x58),
            reserved: h[0x5A..0x98].try_into().ok()?,
            access_rights: be32(h, 0x98),
            title_version: be16(h, 0x9C),
            boot_index: be16(h, 0xA0),
            minor_version: be16(h, 0xA2),
            content_info_hash: hash(h, 0xA4),
            content_info: file[infos..records]
                .as_chunks::<CONTENT_INFO>()
                .0
                .iter()
                .map(|r| TmdContentInfo {
                    index_offset: be16(r, 0),
                    command_count: be16(r, 2),
                    hash: hash(r, 4),
                })
                .collect(),
            contents: file[records..end]
                .as_chunks::<CONTENT>()
                .0
                .iter()
                .map(|r| TmdContent {
                    id: be32(r, 0),
                    index: be16(r, 4),
                    content_type: be16(r, 6),
                    size: be64(r, 8),
                    hash: hash(r, 0x10),
                })
                .collect(),
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(
            4 + self.signature.len()
                + TMD_HEADER
                + CONTENT_INFOS * CONTENT_INFO
                + self.contents.len() * CONTENT,
        );
        bytes.extend_from_slice(&self.signature_type.to_be_bytes());
        bytes.extend_from_slice(&self.signature);
        bytes.extend_from_slice(&self.issuer);
        bytes.extend_from_slice(&[self.version, self.ca_crl_version, self.signer_crl_version, self.padding]);
        bytes.extend_from_slice(&self.system_version.to_be_bytes());
        bytes.extend_from_slice(&self.title_id.to_be_bytes());
        bytes.extend_from_slice(&self.title_type.to_be_bytes());
        bytes.extend_from_slice(&self.group_id.to_be_bytes());
        bytes.extend_from_slice(&self.reserved);
        bytes.extend_from_slice(&self.access_rights.to_be_bytes());
        bytes.extend_from_slice(&self.title_version.to_be_bytes());
        let count = u16::try_from(self.contents.len()).expect("contents read from a TMD fit its count");
        for half in [count, self.boot_index, self.minor_version] {
            bytes.extend_from_slice(&half.to_be_bytes());
        }
        bytes.extend_from_slice(&self.content_info_hash);
        for info in &self.content_info {
            bytes.extend_from_slice(&info.index_offset.to_be_bytes());
            bytes.extend_from_slice(&info.command_count.to_be_bytes());
            bytes.extend_from_slice(&info.hash);
        }
        for content in &self.contents {
            bytes.extend_from_slice(&content.id.to_be_bytes());
            bytes.extend_from_slice(&content.index.to_be_bytes());
            bytes.extend_from_slice(&content.content_type.to_be_bytes());
            bytes.extend_from_slice(&content.size.to_be_bytes());
            bytes.extend_from_slice(&content.hash);
        }
        bytes
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;
    use one_saves::dcbor::{CBOR, Map};

    use super::{WiiUMeta, WiiUTmd};
    use crate::headers::NoMedium;
    use crate::headers::values::{slug, slug_set};

    /// The headers a `wii-u` medium is read from: the title's `meta.xml`, and its TMD where the
    /// caller has it, which gives the title version where the two disagree.
    #[derive(Debug, Clone, Copy)]
    pub struct Sources<'a> {
        /// The title's `meta/meta.xml`.
        pub meta: &'a WiiUMeta,
        /// The title's TMD.
        pub tmd: Option<&'a WiiUTmd>,
    }

    /// The suffix of each `longname_` and `publisher_` element, and the language tag the page
    /// gives it.
    const LANGUAGES: [(&str, &str); 12] = [
        ("ja", "ja"),
        ("en", "en"),
        ("fr", "fr"),
        ("de", "de"),
        ("it", "it"),
        ("es", "es"),
        ("zhs", "zh-Hans"),
        ("ko", "ko"),
        ("nl", "nl"),
        ("pt", "pt"),
        ("ru", "ru"),
        ("zht", "zh-Hant"),
    ];

    /// `region`'s bits, as the page names them.
    const REGIONS: [(u64, &str); 7] = [
        (0x01, "japan"),
        (0x02, "usa"),
        (0x04, "europe"),
        (0x08, "australia"),
        (0x10, "china"),
        (0x20, "korea"),
        (0x40, "taiwan"),
    ];

    /// The `ext_dev_` elements, and the accessory each names.
    const ACCESSORIES: [(&str, &str); 5] = [
        ("ext_dev_board", "balance-board"),
        ("ext_dev_classic", "classic-controller"),
        ("ext_dev_nunchaku", "nunchuk"),
        ("ext_dev_urcc", "pro-controller"),
        ("ext_dev_usb_keyboard", "usb-keyboard"),
    ];

    /// The product code a file carries where it has none of its own.
    const PLACEHOLDER: &str = "WUP-P-ABCD";

    /// The `wii-u` medium a title's `meta.xml` and TMD describe, keys 8 to 18 as the page defines
    /// them.
    ///
    /// Every key but `version` is `meta.xml`'s, read as its page says, and is left out where the
    /// element is missing or does not read: a product code that is not `WUP`, a letter and four
    /// characters, or is the placeholder, and a number that is not one in the type its element
    /// gives. `version` is the TMD's title version where there is a TMD, and `title_version`
    /// otherwise. The save sizes are written as the file gives them, 0 included.
    ///
    /// `save` is left out. A disc's is an empty array and an eShop title's is absent, and neither
    /// file says which one it came from: a caller that read them off a disc sets it. Every Wii U
    /// has a clock of its own, so `clock` is absent.
    ///
    /// It is a `TryFrom` because the two files can disagree about which title they are: a TMD
    /// whose title ID is not `meta.xml`'s gives [`NoMedium`]. An update's TMD is one, beside the
    /// `meta.xml` that carries its base title's ID.
    impl TryFrom<Sources<'_>> for Medium {
        type Error = NoMedium;

        fn try_from(sources: Sources<'_>) -> Result<Medium, NoMedium> {
            let meta = sources.meta;
            let title_id = meta.number("title_id");
            if let (Some(tmd), Some(title_id)) = (sources.tmd, title_id)
                && tmd.title_id != title_id
            {
                return Err(NoMedium("the TMD is another title's than meta.xml's"));
            }
            let mut medium = Medium::new(slug("wii-u"));
            if let Some(code) = meta.text("product_code").filter(|code| is_product_code(code)) {
                medium = medium.kind_key(8, code);
            }
            if let Some(title_id) = title_id {
                medium = medium.kind_key(9, title_id);
            }
            let version =
                sources.tmd.map(|tmd| u64::from(tmd.title_version)).or_else(|| meta.number("title_version"));
            if let Some(version) = version {
                medium = medium.kind_key(10, version);
            }
            if let Some(company) = meta.text("company_code") {
                medium = medium.kind_key(11, company);
            }
            for (key, prefix) in [(12, "longname_"), (13, "publisher_")] {
                if let Some(texts) = texts(meta, prefix) {
                    medium = medium.kind_key(key, texts);
                }
            }
            if let Some(region) = meta.number("region") {
                let regions = REGIONS.iter().filter(|(bit, _)| region & bit != 0).map(|&(_, region)| region);
                if let Some(regions) = slug_set(regions) {
                    medium = medium.kind_key(14, regions);
                }
            }
            for (key, element) in [(15, "os_version"), (16, "common_save_size"), (17, "account_save_size")] {
                if let Some(number) = meta.number(element) {
                    medium = medium.kind_key(key, number);
                }
            }
            let accessories = ACCESSORIES.iter().filter(|(element, _)| meta.number(element) == Some(1));
            if let Some(accessories) = slug_set(accessories.map(|&(_, accessory)| accessory)) {
                medium = medium.kind_key(18, accessories);
            }
            Ok(medium)
        }
    }

    /// The elements named `prefix` and a language's suffix, as a map from the language's tag to
    /// the text. `None` where every one is missing or empty.
    fn texts(meta: &WiiUMeta, prefix: &str) -> Option<CBOR> {
        let mut map = Map::new();
        for (suffix, tag) in LANGUAGES {
            if let Some(text) = meta.text(&format!("{prefix}{suffix}")) {
                map.insert(tag, text);
            }
        }
        (!map.is_empty()).then(|| map.into())
    }

    /// Whether `code` is `WUP`, a letter, and four capital letters or digits, and not the
    /// placeholder.
    fn is_product_code(code: &str) -> bool {
        let b = code.as_bytes();
        b.len() == 10
            && code.starts_with("WUP-")
            && b[4].is_ascii_uppercase()
            && b[5] == b'-'
            && b[6..].iter().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
            && code != PLACEHOLDER
    }
}

#[cfg(feature = "medium")]
pub use medium::Sources;

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A `meta.xml` holding these elements, each `(name, type, text)`, laid out as a title's is.
    pub(super) fn meta(elements: &[(&str, &str, &str)]) -> Vec<u8> {
        let mut xml = String::from(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<menu type=\"complex\" access=\"777\">\r\n",
        );
        for (name, kind, text) in elements {
            write!(xml, "  <{name} type=\"{kind}\" length=\"4\">{text}</{name}>\r\n").unwrap();
        }
        xml.push_str("</menu>");
        xml.into_bytes()
    }

    /// Mario Kart 8's elements, as far as the page's example goes, and a few around them.
    pub(super) fn mario_kart() -> Vec<u8> {
        meta(&[
            ("version", "unsignedInt", "33"),
            ("product_code", "string", "WUP-P-AMKE"),
            ("company_code", "string", "0001"),
            ("title_version", "unsignedInt", "0"),
            ("title_id", "hexBinary", "000500001010EC00"),
            ("os_version", "hexBinary", "000500101000400A"),
            ("common_save_size", "hexBinary", "0000000000000000"),
            ("account_save_size", "hexBinary", "0000000003200000"),
            ("region", "hexBinary", "00000002"),
            ("ext_dev_nunchaku", "unsignedInt", "0"),
            ("ext_dev_classic", "unsignedInt", "1"),
            ("ext_dev_urcc", "unsignedInt", "1"),
            ("ext_dev_board", "unsignedInt", "0"),
            ("ext_dev_usb_keyboard", "unsignedInt", "0"),
            ("ext_dev_etc", "unsignedInt", "0"),
            ("longname_ja", "string", "マリオカート８"),
            ("longname_en", "string", "Mario Kart 8"),
            ("longname_fr", "string", ""),
            ("publisher_en", "string", "Nintendo"),
        ])
    }

    /// A TMD for `title_id` at `version`, signed with RSA-2048 and SHA-256, with `contents`
    /// contents and the certificates after them that a downloaded one carries.
    pub(super) fn tmd(title_id: u64, version: u16, contents: u16) -> Vec<u8> {
        let mut tmd = vec![0u8; 0xB04 + usize::from(contents) * CONTENT + 0x700];
        tmd[..4].copy_from_slice(&0x0001_0004u32.to_be_bytes());
        tmd[4..0x104].fill(0x5A);
        tmd[0x140..0x15A].copy_from_slice(b"Root-CA00000003-CP0000000b");
        tmd[0x180] = 1;
        tmd[0x184..0x18C].copy_from_slice(&0x0005_0010_1000_400Au64.to_be_bytes());
        tmd[0x18C..0x194].copy_from_slice(&title_id.to_be_bytes());
        tmd[0x194..0x198].copy_from_slice(&0x0000_0100u32.to_be_bytes());
        tmd[0x1DC..0x1DE].copy_from_slice(&version.to_be_bytes());
        tmd[0x1DE..0x1E0].copy_from_slice(&contents.to_be_bytes());
        tmd[0x204..0x208].copy_from_slice(&[0, 0, 0, 1]);
        for n in 0..usize::from(contents) {
            let record = &mut tmd[0xB04 + n * CONTENT..];
            record[..4].copy_from_slice(&u32::try_from(n).unwrap().to_be_bytes());
            record[8..16].copy_from_slice(&0x8000u64.to_be_bytes());
            record[16..36].fill(0xC3);
        }
        tmd
    }

    #[test]
    fn meta_xml_reads_its_elements_by_their_types() {
        let mario_kart: WiiUMeta = read_back(&mario_kart());
        assert_eq!(mario_kart.root, "menu");
        assert_eq!(
            mario_kart.attributes,
            vec![("type".into(), "complex".into()), ("access".into(), "777".into())]
        );
        assert_eq!(mario_kart.number("title_id"), Some(0x0005_0000_1010_EC00));
        assert_eq!(mario_kart.number("version"), Some(33));
        assert_eq!(mario_kart.text("longname_ja"), Some("マリオカート８"));
        assert_eq!((mario_kart.text("longname_fr"), mario_kart.number("product_code")), (None, None));
        assert_eq!(mario_kart.element("region").and_then(|region| region.attribute("length")), Some("4"));
    }

    #[test]
    fn meta_xml_text_reads_as_xml_reads_it() {
        let xml = "\u{FEFF}<menu><!-- a comment -->\n<longname_en type='string'>Line one\r\nA &amp; B &#x2605;&#9733;</longname_en>\
                   <ext_dev_etc_name type=\"string\" length=\"512\" /></menu>\n";
        let meta: WiiUMeta = read_back(xml.as_bytes());
        assert_eq!(meta.text("longname_en"), Some("Line one\nA & B ★★"));
        assert_eq!(meta.element("ext_dev_etc_name").map(|element| element.text.as_str()), Some(""));
    }

    #[test]
    fn what_is_not_a_meta_xml_is_not_read() {
        for bad in [
            "<other><title_id/></other>",
            "<menu><a><b/></a></menu>",
            "<menu><a>1</a><a>2</a></menu>",
            "<menu><a>&nbsp;</a></menu>",
            "<menu><a>x</b></menu>",
            "<menu><a x='1' x='2'/></menu>",
            "<menu>text</menu>",
            "<menu><![CDATA[x]]></menu>",
            "<!DOCTYPE menu><menu/>",
            "<menu></menu><menu></menu>",
            "<menu><!-- a -- b --></menu>",
            "<menu><a>&#0;</a></menu>",
            "<menu>",
        ] {
            assert_eq!(WiiUMeta::read(bad.as_bytes()), None, "{bad}");
        }
        assert_eq!(WiiUMeta::read(b"<menu><a>\xFF</a></menu>"), None, "not UTF-8");
        assert!(WiiUMeta::read(b"<app></app>\0\0").is_some(), "an app.xml's root, and NULs after it");
    }

    #[test]
    fn any_meta_xml_read_gives_its_bytes_back() {
        round_trips::<WiiUMeta>(500, |noise: &mut Noise| {
            let names = ["title_id", "region", "longname_en", "x", "y-z", "ns:q"];
            let texts = ["0005000010101A00", "", "A &amp; B", "&#xFF;", "\r\n", "マリオ"];
            let mut xml = String::new();
            if noise.byte() & 1 == 0 {
                xml.push_str("<?xml version=\"1.0\"?>");
            }
            xml.push_str(["<menu>", "<menu a=\"1\" >", "<app\n>"][usize::from(noise.byte() % 3)]);
            for name in names {
                if noise.byte() & 1 == 0 {
                    let text = texts[usize::from(noise.byte()) % texts.len()];
                    let before = ["", "\n  ", "<!-- - -->"][usize::from(noise.byte() % 3)];
                    write!(xml, "{before}<{name} type='string'>{text}</{name}>").unwrap();
                }
            }
            xml.push_str(if xml.contains("<app") { "</app >" } else { "</menu>" });
            let mut bytes = xml.into_bytes();
            bytes.extend((0..noise.byte() % 4).map(|_| [b'\n', 0][usize::from(noise.byte() & 1)]));
            bytes
        });
    }

    #[test]
    fn a_tmd_reads_its_header_and_its_contents() {
        let bytes = tmd(0x0005_0000_1010_EC00, 64, 3);
        let tmd: WiiUTmd = read_back(&bytes);
        assert_eq!((tmd.title_id, tmd.title_version, tmd.contents.len()), (0x0005_0000_1010_EC00, 64, 3));
        assert_eq!(tmd.to_bytes().len(), 0xB04 + 3 * 0x30, "the certificates after it are not the TMD's");
        assert_eq!((tmd.contents[2].id, tmd.contents[2].size), (2, 0x8000));
        assert_eq!(tmd.content_info[0].command_count, 1);
        assert_eq!(tmd.system_version, 0x0005_0010_1000_400A);
    }

    #[test]
    fn what_is_not_a_tmd_is_not_read() {
        let bytes = tmd(0x0005_0000_1010_EC00, 0, 2);
        let mut signature = bytes.clone();
        signature[3] = 0x09;
        assert_eq!(WiiUTmd::read(&signature), None);
        let mut issuer = bytes.clone();
        issuer[0x140] = b'X';
        assert_eq!(WiiUTmd::read(&issuer), None);
        let mut wii = bytes.clone();
        wii[0x180] = 0;
        assert_eq!(WiiUTmd::read(&wii), None, "the Wii's TMD, version 0");
        assert_eq!(WiiUTmd::read(&bytes[..0xB04 + 0x5F]), None, "cut inside the second content record");
    }

    #[test]
    fn any_tmd_read_gives_its_bytes_back() {
        round_trips::<WiiUTmd>(300, |noise: &mut Noise| {
            let signature = [0x0001_0000u32, 0x0001_0001, 0x0001_0002, 0x0001_0003, 0x0001_0004, 0x0001_0005]
                [usize::from(noise.byte()) % 6];
            let at = 4 + signature_len(signature).unwrap();
            let contents = usize::from(noise.byte() % 4);
            let mut bytes =
                noise.bytes(at + TMD_HEADER + CONTENT_INFOS * CONTENT_INFO + contents * CONTENT + 16);
            bytes[..4].copy_from_slice(&signature.to_be_bytes());
            bytes[at..at + 5].copy_from_slice(b"Root-");
            bytes[at + 0x40] = 1;
            bytes[at + 0x9E..at + 0xA0].copy_from_slice(&u16::try_from(contents).unwrap().to_be_bytes());
            bytes
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;
        use one_saves::dcbor::{CBOR, Map};

        use super::{mario_kart, meta, tmd};
        use crate::headers::NoMedium;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;
        use crate::headers::wii_u::{Sources, WiiUMeta, WiiUTmd};

        fn medium(meta: &[u8], tmd: Option<&[u8]>) -> Medium {
            let meta: WiiUMeta = read_back(meta);
            let tmd: Option<WiiUTmd> = tmd.map(read_back);
            let medium = Medium::try_from(Sources { meta: &meta, tmd: tmd.as_ref() }).expect("a medium");
            conforms(&medium);
            medium
        }

        fn texts(texts: &[(&str, &str)]) -> CBOR {
            let mut map = Map::new();
            for &(tag, text) in texts {
                map.insert(tag, text);
            }
            map.into()
        }

        #[test]
        fn mario_kart_8_gives_the_pages_example_and_the_rest() {
            let expected = Medium::new(slug("wii-u"))
                .kind_key(8, "WUP-P-AMKE")
                .kind_key(9, 1_407_375_153_097_728u64)
                .kind_key(10, 0u64)
                .kind_key(11, "0001")
                .kind_key(12, texts(&[("en", "Mario Kart 8"), ("ja", "マリオカート８")]))
                .kind_key(13, texts(&[("en", "Nintendo")]))
                .kind_key(14, vec!["usa"])
                .kind_key(15, 0x0005_0010_1000_400Au64)
                .kind_key(16, 0u64)
                .kind_key(17, 0x0320_0000u64)
                .kind_key(18, vec!["classic-controller", "pro-controller"]);
            assert_eq!(medium(&mario_kart(), None), expected);
            // The TMD's title version wins.
            let with_tmd = medium(&mario_kart(), Some(&tmd(0x0005_0000_1010_EC00, 64, 1)));
            assert_eq!(with_tmd.kind_keys.get(&10), Some(&64u64.into()));
        }

        #[test]
        fn a_region_free_title_lists_every_region() {
            let free = medium(&meta(&[("region", "hexBinary", "FFFFFFFF")]), None);
            let all = vec!["australia", "china", "europe", "japan", "korea", "taiwan", "usa"];
            assert_eq!(free.kind_keys.get(&14), Some(&all.into()));
        }

        #[test]
        fn what_does_not_read_is_left_out() {
            let odd = meta(&[
                ("product_code", "string", "WUP-P-ABCD"),
                ("title_id", "unsignedInt", "000500001010EC0G"),
                ("region", "string", "2"),
                ("ext_dev_urcc", "unsignedInt", "2"),
                ("longname_en", "string", ""),
            ]);
            assert_eq!(medium(&odd, None), Medium::new(slug("wii-u")));
        }

        #[test]
        fn another_titles_tmd_is_no_medium() {
            let meta: WiiUMeta = read_back(&mario_kart());
            let update: WiiUTmd = read_back(&tmd(0x0005_000E_1010_EC00, 64, 1));
            let result = Medium::try_from(Sources { meta: &meta, tmd: Some(&update) });
            assert!(matches!(result, Err(NoMedium(_))));
        }
    }
}
