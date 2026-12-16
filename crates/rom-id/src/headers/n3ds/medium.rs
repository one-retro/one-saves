//! The `3ds` medium, from the headers a title's files hold.

use one_saves::Medium;
use one_saves::dcbor::Map;

use super::{CardKind, ExHeader, NcchHeader, NcsdHeader, Smdh, SmdhTitle};
use crate::headers::values::{slug, slug_set};

/// The language each of an SMDH's first twelve title slots is in, as the page tags it.
const LANGUAGES: [&str; 12] =
    ["ja", "en", "fr", "de", "it", "es", "zh-Hans", "ko", "nl", "pt", "ru", "zh-Hant"];
/// The regions an SMDH's $2018 names, from bit 0.
const REGIONS: [&str; 7] = ["japan", "usa", "europe", "australia", "china", "korea", "taiwan"];
/// The content platform at $18C of the NCCH header of a title for the New 3DS alone.
const NEW_3DS_PLATFORM: u8 = 2;
/// The SMDH flag of a title for the New 3DS alone.
const NEW_3DS_ONLY: u32 = 0x1000;
/// The card device, at $18B or $18F of the NCSD, of a card with no save chip.
const NO_SAVE_DEVICE: u8 = 2;

/// The headers a `3ds` medium is read from, which sit in different places.
///
/// The NCCH header is the one every title has. A card image adds its NCSD, where the NCCH is the
/// first partition. The ExHeader follows the NCCH header and the SMDH is a file in its ExeFS, and
/// both are there only once a tool has decrypted them. Each one given adds the keys it holds.
///
/// ```
/// # use rom_id::headers::{HeaderReader, n3ds::{NcchHeader, Sources}};
/// # let mut cxi = vec![0u8; 0x400];
/// # cxi[0x100..0x104].copy_from_slice(b"NCCH");
/// let ncch = NcchHeader::read(&cxi).unwrap();
/// let medium = one_saves::Medium::from(Sources::new(&ncch));
/// assert_eq!(medium.kind.as_str(), "3ds");
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Sources<'a> {
    /// The NCCH header, of the card image's first partition or of the title on its own.
    pub ncch: &'a NcchHeader,
    /// The NCSD header, where the title is on a card.
    pub ncsd: Option<&'a NcsdHeader>,
    /// The decrypted ExHeader after the NCCH header.
    pub exheader: Option<&'a ExHeader>,
    /// The decrypted SMDH out of the NCCH's ExeFS.
    pub smdh: Option<&'a Smdh>,
}

impl<'a> Sources<'a> {
    /// The NCCH header alone, to which the others can be added.
    #[must_use]
    pub fn new(ncch: &'a NcchHeader) -> Self {
        Sources { ncch, ncsd: None, exheader: None, smdh: None }
    }
}

/// The `3ds` medium the headers describe, keys 8 to 19 as the page defines them.
///
/// The NCCH header gives `product_code`, where it has the form the page gives, `title_id` and
/// `maker`. The NCSD gives `version` and `card_revision` from its card info, and `card`. The SMDH
/// gives `names`, `publishers` and `regions`, and the ExHeader `save_size` and `extdata_id`. A
/// key whose header is not given is left out.
///
/// `new_3ds` is `exclusive` where the NCCH's content platform, the product code's `KTR` and the
/// SMDH's flag, as many of them as there are, all say so. Where they disagree it is left out.
/// Where none says so, it is `enhanced` where the ExHeader asks a New 3DS for more, and left out
/// otherwise, and without an ExHeader too.
///
/// `save` is empty for a card1 card whose NCSD says it has no save device. It is left out
/// otherwise: a card1 card's flash chip holds 128 KiB, 512 KiB or 1 MiB, which no header says,
/// and a card2 card's writable area has no size or type the page gives. makerom writes no save
/// device on every card2 card, so there that says nothing. A title from the eShop has no card,
/// and no `save`. `clock` is always absent, since no card has one.
impl From<Sources<'_>> for Medium {
    fn from(sources: Sources<'_>) -> Medium {
        let mut medium = Medium::new(slug("3ds"));
        let ncch = sources.ncch;
        let product_code = ncch.product_code_text().filter(|code| is_product_code(code));
        if let Some(product_code) = &product_code {
            medium = medium.kind_key(8, product_code.as_str());
        }
        medium = medium.kind_key(9, ncch.program_id);
        if let Some(maker) = ncch.maker_text() {
            medium = medium.kind_key(10, maker);
        }
        if let Some(ncsd) = sources.ncsd {
            medium =
                medium.kind_key(11, ncsd.card_info.title_version).kind_key(12, ncsd.card_info.card_revision);
        }
        if let Some(smdh) = sources.smdh {
            if let Some(names) = texts(smdh, SmdhTitle::short_text) {
                medium = medium.kind_key(13, names);
            }
            if let Some(publishers) = texts(smdh, SmdhTitle::publisher_text) {
                medium = medium.kind_key(14, publishers);
            }
            let set = REGIONS.iter().enumerate().filter(|&(bit, _)| smdh.region_lockout >> bit & 1 != 0);
            if let Some(regions) = slug_set(set.map(|(_, &region)| region)) {
                medium = medium.kind_key(15, regions);
            }
        }
        let card = sources.ncsd.and_then(NcsdHeader::card);
        match card {
            Some(CardKind::Card1) => medium = medium.kind_key(16, "card1"),
            Some(CardKind::Card2) => medium = medium.kind_key(16, "card2"),
            None => {}
        }
        if let Some(exheader) = sources.exheader {
            medium = medium.kind_key(17, exheader.save_data_size);
            if let Some(extdata) = exheader.extdata() {
                medium = medium.kind_key(18, extdata);
            }
        }
        if let Some(new_3ds) = new_3ds(&sources, product_code.as_deref()) {
            medium = medium.kind_key(19, new_3ds);
        }
        let no_save_device = sources.ncsd.is_some_and(|ncsd| ncsd.card_device() == Some(NO_SAVE_DEVICE));
        if card == Some(CardKind::Card1) && no_save_device {
            medium = medium.save(vec![]);
        }
        medium
    }
}

/// Whether `code` has a product code's form: `CTR` or `KTR`, a letter, and four capital letters
/// and digits, `CTR-P-AJRE`.
fn is_product_code(code: &str) -> bool {
    let b = code.as_bytes();
    let alphanumeric = |byte: &u8| byte.is_ascii_uppercase() || byte.is_ascii_digit();
    b.len() == 10
        && (b.starts_with(b"CTR-") || b.starts_with(b"KTR-"))
        && b[4].is_ascii_uppercase()
        && b[5] == b'-'
        && b[6..].iter().all(alphanumeric)
}

/// One text of each of the SMDH's language slots, as a map from the language's tag. `None` where
/// every slot is empty.
fn texts(smdh: &Smdh, text: fn(&SmdhTitle) -> Option<String>) -> Option<Map> {
    let mut map = Map::new();
    for (title, language) in smdh.titles.iter().zip(LANGUAGES) {
        if let Some(text) = text(title) {
            map.insert(language, text);
        }
    }
    (!map.is_empty()).then_some(map)
}

/// What the title makes of a New 3DS: `exclusive` where every sign of it there is says so,
/// `enhanced` where none does and the ExHeader asks for more, and `None` where the signs disagree
/// or nothing says.
fn new_3ds(sources: &Sources<'_>, product_code: Option<&str>) -> Option<&'static str> {
    let signs = [
        Some(sources.ncch.content_platform() == NEW_3DS_PLATFORM),
        product_code.map(|code| code.starts_with("KTR")),
        sources.smdh.map(|smdh| smdh.flags & NEW_3DS_ONLY != 0),
    ];
    let mut known = signs.into_iter().flatten();
    if known.clone().all(|sign| sign) {
        return Some("exclusive");
    }
    if known.any(|sign| sign) {
        return None;
    }
    sources.exheader.filter(|exheader| exheader.asks_more_of_a_new_3ds()).map(|_| "enhanced")
}
