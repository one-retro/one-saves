//! Memory card formats, and what they share.
//!
//! Every format here follows the same shape: a card is a bundle whose `card` map holds the
//! card's own properties and whose parts are one nested bundle per save, each carrying that
//! save's directory entry. What differs between them is the layout, the `dirent` length and what
//! a writer has to regenerate.
//!
//! That representation is enough to write the saves back onto a card of the same kind. It is not
//! enough to reproduce the original card byte for byte, and it is not meant to be: a producer
//! that wants that keeps a [`card-image`](one_saves::PartKind::CardImage) part alongside.
//!
//! A card with **nothing on it** takes the other shape. A formatted card is still a real card and
//! worth carrying, so it becomes a single `card-image` part — the only part it can have, since
//! there is no save to nest — and writing it back is a byte copy rather than a rebuild.
//!
//! # Where the filesystems live
//!
//! None of them is here. Each is its own crate — [`ps1_memcard`], [`n64_cpak`], [`gc_memcard`],
//! [`dreamcast_vmu`], [`ps2_memcard`], [`neogeo_memcard`] — because a memory card is a reusable
//! format and nothing
//! about reading one needs this container. What is in this module is the adapter per format: the
//! mapping between a card's saves and a bundle's nested parts, and nothing else.
//!
//! Each adapter is behind the feature of the same name, and [`read`] and [`write`](write()) are
//! the one place that knows which are on.

/// Applies "this build has at least one card format" to everything it wraps.
///
/// `cfg` has no way to say "any feature in this group", so the list is written here once rather
/// than on each of the items below.
macro_rules! with_a_card_format {
    ($($item:item)*) => {
        $(
            #[cfg(any(
                feature = "gc",
                feature = "n64",
                feature = "ps1",
                feature = "neogeo",
                feature = "ps2",
                feature = "saturn",
                feature = "vmu"
            ))]
            $item
        )*
    };
}

mod blank;
#[cfg(feature = "gc")]
pub mod gc;
#[cfg(feature = "n64")]
pub mod n64;
#[cfg(feature = "neogeo")]
pub mod neogeo;
#[cfg(feature = "ps1")]
pub mod ps1;
#[cfg(feature = "ps2")]
pub mod ps2;
#[cfg(feature = "saturn")]
pub mod saturn;
#[cfg(feature = "vmu")]
pub mod vmu;

#[cfg(any(feature = "gc", feature = "ps2", feature = "saturn"))]
use one_saves::extension::{Dirent, EntryTime};
use one_saves::{Bundle, Part, PartKind, Slug};

use crate::Format;
use crate::error::{Error, Result};

pub use blank::{BlankOptions, Layout, Size, blank, blank_like, size, sizes};

/// Reads a card into a bundle: one nested bundle per save.
///
/// `format` is what [`detect`](crate::detect()) worked out. A format this build was not compiled
/// with is [`Unsupported`](Error::Unsupported) rather than misread.
// A build with no card format at all reads neither argument, since every arm that would have is
// gone. That is the point of the configuration rather than an oversight in it.
#[cfg_attr(
    not(any(
        feature = "gc",
        feature = "n64",
        feature = "neogeo",
        feature = "ps1",
        feature = "ps2",
        feature = "saturn",
        feature = "vmu"
    )),
    allow(unused_variables)
)]
pub fn read(format: Format, bytes: &[u8], options: &CardOptions) -> Result<Bundle> {
    match format {
        #[cfg(feature = "ps1")]
        Format::Ps1Card => ps1::read(bytes, options),
        #[cfg(feature = "n64")]
        Format::N64Pak => n64::read(bytes, options),
        #[cfg(feature = "gc")]
        Format::GcCard => gc::read(bytes, options),
        #[cfg(feature = "vmu")]
        Format::Vmu => vmu::read(bytes, options),
        #[cfg(feature = "ps2")]
        Format::Ps2Card => ps2::read(bytes, options),
        #[cfg(feature = "neogeo")]
        Format::NeoGeoCard => neogeo::read(bytes, options),
        #[cfg(feature = "saturn")]
        Format::SaturnBup => saturn::read(bytes, options),
        Format::Bundle | Format::Raw => {
            Err(Error::NotConvertible(format!("a {} is not a card", format.label())))
        }
        #[cfg_attr(
            all(
                feature = "gc",
                feature = "n64",
                feature = "neogeo",
                feature = "ps1",
                feature = "ps2",
                feature = "saturn",
                feature = "vmu"
            ),
            allow(unreachable_patterns)
        )]
        other => Err(other.unsupported()),
    }
}

/// Writes a bundle back out as a card of the given format.
#[cfg_attr(
    not(any(
        feature = "gc",
        feature = "n64",
        feature = "neogeo",
        feature = "ps1",
        feature = "ps2",
        feature = "saturn",
        feature = "vmu"
    )),
    allow(unused_variables)
)]
pub fn write(format: Format, bundle: &Bundle) -> Result<Vec<u8>> {
    refuse_a_device(format, bundle)?;
    match format {
        #[cfg(feature = "ps1")]
        Format::Ps1Card => ps1::write(bundle),
        #[cfg(feature = "n64")]
        Format::N64Pak => n64::write(bundle),
        #[cfg(feature = "gc")]
        Format::GcCard => gc::write(bundle),
        #[cfg(feature = "vmu")]
        Format::Vmu => vmu::write(bundle),
        // With the spare areas and their ECC, which is what a PS2 card is on hardware: every
        // 512-byte page is followed by sixteen further bytes, and a console handed an image
        // without them does not see a card at all. `ps2::write` still writes the bare pages for
        // a caller that wants only the data area.
        #[cfg(feature = "ps2")]
        Format::Ps2Card => ps2::write_with_spare(bundle),
        #[cfg(feature = "neogeo")]
        Format::NeoGeoCard => neogeo::write(bundle),
        #[cfg(feature = "saturn")]
        Format::SaturnBup => saturn::write(bundle),
        Format::Bundle | Format::Raw => {
            Err(Error::NotConvertible(format!("a {} is not a card", format.label())))
        }
        #[cfg_attr(
            all(
                feature = "gc",
                feature = "n64",
                feature = "neogeo",
                feature = "ps1",
                feature = "ps2",
                feature = "saturn",
                feature = "vmu"
            ),
            allow(unreachable_patterns)
        )]
        other => Err(other.unsupported()),
    }
}

/// Writes a bundle as a card in place of the one already there, keeping what of that card the
/// bundle does not carry.
///
/// Only a Controller Pak has any: the ID block a console knows the pak by, which no bundle holds,
/// so a pak written over its own file is still the same pak. Every other format's card is all its
/// bundle says, so writing one onto a file would be writing it afresh, and is refused rather than
/// pretended.
#[cfg_attr(not(feature = "n64"), allow(unused_variables))]
pub fn write_onto(format: Format, bundle: &Bundle, there: &[u8]) -> Result<Vec<u8>> {
    refuse_a_device(format, bundle)?;
    match format {
        #[cfg(feature = "n64")]
        Format::N64Pak => n64::write_onto(bundle, there),
        #[cfg(not(feature = "n64"))]
        Format::N64Pak => Err(format.unsupported()),
        other => Err(Error::NotConvertible(format!(
            "a {} keeps nothing of the card it is written over, so there is nothing to write it onto",
            other.label()
        ))),
    }
}

/// A save in a file of its own, as an emulator that keeps a card as a folder keeps each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveFile {
    /// The file's name, its extension included.
    pub name: String,
    /// What it holds.
    pub data: Vec<u8>,
}

/// Reads one save in a file of its own, as the card it would be alone on.
///
/// Only a GameCube save is read that way: a `.gci`, which carries the card's own entry for the save
/// and so all a card needs to take it. Every other format is refused.
#[cfg_attr(not(feature = "gc"), allow(unused_variables))]
pub fn read_save(format: Format, bytes: &[u8], options: &CardOptions) -> Result<Bundle> {
    match format {
        #[cfg(feature = "gc")]
        Format::GcCard => gc::read_save(bytes, options),
        #[cfg(not(feature = "gc"))]
        Format::GcCard => Err(format.unsupported()),
        other => {
            Err(Error::NotConvertible(format!("one save off a {} is not a file this reads", other.label())))
        }
    }
}

/// Reads a card an emulator keeps as a folder, one file per save, into the bundle the card would be.
///
/// Only a GameCube card is kept that way by anything this reads: Dolphin's GCI folder, whose files
/// are its `.gci`s. Every other format is refused.
#[cfg_attr(not(feature = "gc"), allow(unused_variables))]
pub fn read_folder(format: Format, files: &[SaveFile], options: &CardOptions) -> Result<Bundle> {
    match format {
        #[cfg(feature = "gc")]
        Format::GcCard => gc::read_folder(files, options),
        #[cfg(not(feature = "gc"))]
        Format::GcCard => Err(format.unsupported()),
        other => Err(not_a_folder(other)),
    }
}

/// Writes a card bundle as the folder an emulator keeps the card as, one file per save.
///
/// `there` is what the folder holds already, which is nothing for a new one. A save that is among
/// them is written over in the file it is in, whatever that is called, and no other file is taken.
/// Only each one's directory entry is looked at, so its first 64 bytes are enough.
#[cfg_attr(not(feature = "gc"), allow(unused_variables))]
pub fn write_folder(format: Format, bundle: &Bundle, there: &[SaveFile]) -> Result<Vec<SaveFile>> {
    refuse_a_device(format, bundle)?;
    match format {
        #[cfg(feature = "gc")]
        Format::GcCard => gc::write_folder(bundle, there),
        #[cfg(not(feature = "gc"))]
        Format::GcCard => Err(format.unsupported()),
        other => Err(not_a_folder(other)),
    }
}

fn not_a_folder(format: Format) -> Error {
    Error::NotConvertible(format!("a {} is kept as one file, not as a folder", format.label()))
}

/// A device is several components, and only a MiSTer NeoGeo save is one file holding more than a
/// card. Any other format handed one would read its components as saves.
fn refuse_a_device(format: Format, bundle: &Bundle) -> Result<()> {
    crate::refuse_an_unknown_shape(bundle)?;
    if *bundle.shape() == one_saves::Shape::Device && format != Format::NeoGeoCard {
        return Err(Error::NotConvertible(format!(
            "this bundle is a device, several components rather than one {}; take the card out \
             with --part",
            format.label()
        )));
    }
    Ok(())
}

// What the adapters share. A build with no card format has no adapter to use any of it.
with_a_card_format! {
    /// The header a card bundle carries: the system, the card's own properties and who produced it.
    ///
    /// Every format builds the same shape out of its own three values, so it is written once here.
    pub(crate) fn card_header(
        format: Format,
        capacity: usize,
        system_area: Option<Vec<u8>>,
        options: &CardOptions,
    ) -> one_saves::Header {
        let mut card = one_saves::Card::new(
            slug(format.card_format().expect("a card format names a slug")),
            capacity as u64,
        );
        card.system_area = system_area;
        // The card map is what makes it a card, and the shape says so outright since 0.2.
        one_saves::Header::new(one_saves::Shape::Card)
            .card(card)
            .system(format.system().map(slug))
            .source(options.source.clone())
    }

}

/// Days from 1970-01-01 to a civil date, by Howard Hinnant's algorithm.
///
/// Spelled out rather than taken from a date crate: this is the only arithmetic of its kind here,
/// and `one-saves-convert` is not worth a dependency for it.
#[cfg(feature = "ps2")]
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let day_of_year =
        (153 * (i64::from(month) + if month > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// A calendar reading on the Unix scale, by reading it as though it were UTC.
///
/// Which is what the reading in `x.1sav.dirent` is: a date and a time of day, with the zone it was
/// kept in carried separately where a producer knows it.
#[cfg(feature = "ps2")]
pub(crate) fn civil_seconds(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> Option<i64> {
    // Range-checked rather than trusted: these come off a card, and a field a game never wrote is
    // usually zero, which is not a date.
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    Some(
        days_from_civil(i64::from(year), u32::from(month), u32::from(day)) * 86_400
            + i64::from(hour) * 3_600
            + i64::from(minute) * 60
            + i64::from(second),
    )
}

/// The `x.1sav.dirent` value for an entry recording both a creation and a write.
///
/// `utc_offset` is the zone the console kept, where it keeps one, and never the zone the *dump*
/// happened in.
#[cfg(feature = "ps2")]
pub(crate) fn created_and_modified(created: i64, modified: i64, utc_offset: Option<i32>) -> Dirent {
    Dirent {
        created_at: Some(EntryTime { seconds: created, utc_offset }),
        modified_at: Some(EntryTime { seconds: modified, utc_offset }),
    }
}

/// The `x.1sav.dirent` value for an entry that records a write and no creation.
///
/// GameCube is this shape, and so is Saturn: the entry dates the last write and nothing else,
/// which is why the schema admits a map holding key 1 alone rather than making key 0 optional.
#[cfg(any(feature = "gc", feature = "saturn"))]
pub(crate) fn modified_only(seconds: i64, utc_offset: Option<i32>) -> Dirent {
    Dirent { created_at: None, modified_at: Some(EntryTime { seconds, utc_offset }) }
}

/// Parses a slug the specification defines, which is always well-formed.
pub(crate) fn slug(text: &str) -> Slug {
    Slug::parse(text).expect("a spec slug is well-formed")
}

/// The `bundle` part one save becomes: its bytes nested, and its address on the outside.
///
/// Nothing is inherited across the nesting boundary, so the inner bundle repeats the system and
/// game. That is exactly what lets a save be sliced out as a byte copy and still say what it
/// belongs to; the outer copy is the index, so a consumer can list a card's contents from the head
/// region without stepping into payloads.
///
/// PS2 is not in the list below and does not use this: a PS2 save is a *directory*, so its nested
/// bundle has a part per file rather than the one part every other format's save is.
#[cfg(any(
    feature = "gc",
    feature = "n64",
    feature = "neogeo",
    feature = "ps1",
    feature = "saturn",
    feature = "vmu"
))]
#[cfg(feature = "vmu")]
pub(crate) fn save_part(
    format: Format,
    id: usize,
    payload: Vec<u8>,
    game: Option<one_saves::Game>,
    options: &CardOptions,
) -> Result<Part> {
    save_part_with(format, id, payload, game, options, one_saves::Extensions::new())
}

/// The same, with keys that belong to the save rather than to the card's record of it.
///
/// A picture and a name travel with the save when it is sliced out, so they go in the header of
/// the bundle that *is* the save. A directory's times do not, and ride on the part instead.
#[cfg(any(feature = "gc", feature = "n64", feature = "ps1", feature = "saturn", feature = "vmu"))]
pub(crate) fn save_part_with(
    format: Format,
    id: usize,
    payload: Vec<u8>,
    game: Option<one_saves::Game>,
    options: &CardOptions,
    extensions: one_saves::Extensions,
) -> Result<Part> {
    save_part_as(format.system(), options.role_for(format), id, payload, game, extensions)
}

/// A name a card's directory holds, as a `path`: the name itself as the path's one segment, or
/// `None` where it is no segment, being empty, `.` or `..`, holding `/` or `\`, or running past 255
/// bytes. A name can spell any of those, since a card takes what a game writes. The save's slot and
/// entry still say which save it is.
#[cfg(any(
    feature = "gc",
    feature = "n64",
    feature = "ps1",
    feature = "ps2",
    feature = "saturn",
    feature = "vmu"
))]
pub(crate) fn path_of_name(name: &str) -> Option<one_saves::Path> {
    one_saves::Path::name(name).ok()
}

/// The same, for a format that does not settle the save's system or socket by itself: a Neo Geo
/// card can be a Neo Geo CD's.
#[cfg(any(
    feature = "gc",
    feature = "n64",
    feature = "neogeo",
    feature = "ps1",
    feature = "saturn",
    feature = "vmu"
))]
pub(crate) fn save_part_as(
    system: Option<&str>,
    role: Slug,
    id: usize,
    payload: Vec<u8>,
    game: Option<one_saves::Game>,
    extensions: one_saves::Extensions,
) -> Result<Part> {
    let system = system.map(slug);
    let header = one_saves::Header::new(one_saves::Shape::Save)
        .system(system.clone())
        .game(game.clone())
        .extensions(extensions);
    let inner = Bundle::new(header, vec![Part::new(0, payload)]);

    Ok(Part::new(u64::try_from(id).expect("part count fits"), inner.to_vec()?)
        .kind(PartKind::Bundle)
        .role(role)
        .game(game)
        .system(system))
}

/// One save pulled out of a card bundle, ready to be written back onto a card.
pub struct NestedSave {
    /// The save's bytes: the concatenated payloads of its nested bundle's parts.
    pub bytes: Vec<u8>,
    /// The name the card's directory held for it, as the path's one segment.
    pub path: Option<one_saves::Path>,
    /// The directory slot it occupied, which a writer is free to change.
    pub slot: Option<u64>,
    /// The directory entry itself, verbatim.
    pub dirent: Option<Vec<u8>>,
    /// The inner bundle, for the formats that need to look at its parts individually.
    pub inner: Bundle,
    /// The part's own extension keys.
    ///
    /// For a format whose entry is a record beside the payload this is a convenience. For
    /// `saturn-bup` it is the only way back: that format keeps its entry *inside* the save's
    /// first block, so what the reader lifted out of it has nowhere else to have been kept.
    pub extensions: one_saves::Extensions,
}

/// The card format a bundle writes back as: its own, or the one card a device holds.
///
/// A device is several components, and a file holding one is usually one component's. A MiSTer
/// NeoGeo save is the exception, a cabinet's backup RAM and the card in its slot, and writing that
/// device back is writing its card in the container both came out of. A Neo Geo device holding no
/// card, only the RAM or a cartridge's RAM beside it, is still that file. Any other device holding
/// no card, or more than one, writes back as none.
pub fn card_format_of(bundle: &Bundle) -> Result<Option<Slug>> {
    crate::refuse_an_unknown_shape(bundle)?;
    if let Some(card) = &bundle.header.card {
        return Ok(Some(card.format.clone()));
    }
    if *bundle.shape() != one_saves::Shape::Device {
        return Ok(None);
    }
    let mut formats = Vec::new();
    for part in bundle.parts.iter().filter(|part| part.kind == PartKind::Bundle) {
        if let Some(card) = Bundle::from_slice(&part.payload)?.header.card {
            formats.push(card.format);
        }
    }
    let neogeo = bundle.header.system.as_ref().map(Slug::as_str) == Format::NeoGeoCard.system();
    Ok(match formats.as_slice() {
        [format] => Some(format.clone()),
        [] if neogeo => Format::NeoGeoCard.card_format().map(slug),
        _ => None,
    })
}

/// Pulls the saves out of a card bundle, in part order.
///
/// A card's saves are its `bundle` parts. Anything else — a `card-image` kept alongside, an
/// `aux` blob — is not a save and is skipped here rather than written back onto the card.
pub fn nested_saves(bundle: &Bundle) -> Result<Vec<NestedSave>> {
    crate::refuse_an_unknown_shape(bundle)?;
    let mut saves = Vec::new();
    for part in &bundle.parts {
        if part.kind != PartKind::Bundle {
            continue;
        }
        let payload = part.payload.as_slice();
        let inner = Bundle::from_slice(payload)?;
        crate::refuse_an_unknown_shape(&inner)?;
        // A save made of several files is one run of bytes on the card; the files are told apart
        // by `path` inside the nested bundle, and their order is the part order.
        let mut bytes = Vec::new();
        for inner_part in &inner.parts {
            bytes.extend_from_slice(&inner_part.payload);
        }
        saves.push(NestedSave {
            bytes,
            path: part.path.clone(),
            slot: part.slot,
            dirent: part.dirent.clone(),
            extensions: part.extensions.clone(),
            inner,
        });
    }
    // No saves is a card with nothing on it, which is a card. Whether this bundle is one at all is
    // the `shape` field's question since 0.2, and it was answered before anything got here; what
    // used to be refused here was a person deleting their last save.
    Ok(saves)
}

/// The `card-image` part a card with nothing on it becomes.
///
/// A formatted card with no saves is still a real card and worth carrying, and a whole-card image
/// is the only part it can have, since there is no save to nest.
#[must_use]
pub fn card_image_part(id: u64, image: &[u8], role: &Slug) -> Part {
    // `content_type` stays absent: a raw card dump has no registered media type to name.
    Part::new(id, image).kind(PartKind::CardImage).role(role.clone())
}

/// The whole-card image to write back, for a bundle that carries one and no saves.
///
/// Returns `Ok(None)` when the bundle has nested saves, which is the ordinary case and means the
/// card is rebuilt from them. A producer may carry an image *beside* the splits, and then the
/// splits are what a writer works from — the image is the archive, not the source.
pub fn image_only(bundle: &Bundle) -> Result<Option<Vec<u8>>> {
    crate::refuse_an_unknown_shape(bundle)?;
    if bundle.parts.iter().any(|part| part.kind == PartKind::Bundle) {
        return Ok(None);
    }
    match bundle.parts.iter().find(|part| part.kind == PartKind::CardImage) {
        Some(image) => Ok(Some(image.payload.clone())),
        None => Ok(None),
    }
}

/// How to read a card.
#[derive(Debug, Clone, Default)]
pub struct CardOptions {
    /// Which socket the card came out of, which becomes each part's `role`.
    ///
    /// A dump does not say which slot the card was in, so this is the caller's to state. Left
    /// unset, each format falls back to the socket it is normally read from — see
    /// [`Format::default_role`].
    pub role: Option<Slug>,
    /// The system the card's saves are for, where its format alone does not say.
    ///
    /// Only a Neo Geo card's format serves two systems, the cartridge consoles' and the Neo Geo
    /// CD's, so that reader is the one that takes this, and only when it names one of the two.
    /// Every other format names its own system. A system a format does not hold saves for is
    /// not taken either: it comes from a core or a ROM as often as from the caller, and a core
    /// can list systems other than the one a card is for.
    pub system: Option<Slug>,
    /// Who produced the bytes.
    pub source: Option<one_saves::Source>,
}

impl CardOptions {
    /// The role to put on this format's parts: what the caller said, or the format's own socket.
    #[must_use]
    pub fn role_for(&self, format: Format) -> Slug {
        self.role.clone().unwrap_or_else(|| slug(format.default_role()))
    }
}

// Both tests here exercise the calendar, which only a format that records a dirent time compiles.
#[cfg(all(test, feature = "ps2"))]
mod tests {
    use super::*;

    #[test]
    fn a_calendar_reading_lands_on_the_unix_scale() {
        // Date arithmetic is where an off-by-one hides, and a wrong leap year would move a card's
        // timestamp by a day without ever looking wrong. The awkward cases are pinned outright:
        // both sides of the epoch, a leap day in a year divisible by 400, and the day after
        // February in 2100, which is *not* a leap year despite being divisible by 4.
        for (y, mo, d, h, mi, s, want) in [
            (1970u16, 1u8, 1u8, 0u8, 0u8, 0u8, 0i64),
            (1999, 12, 31, 23, 59, 59, 946_684_799),
            (2000, 1, 1, 0, 0, 0, 946_684_800),
            (2000, 2, 29, 12, 0, 0, 951_825_600),
            (2024, 2, 29, 23, 59, 59, 1_709_251_199),
            (2100, 3, 1, 0, 0, 0, 4_107_542_400),
            // The instant a card in `data/saves` was formatted, read as the console wrote it.
            (2026, 9, 18, 12, 55, 10, 1_789_736_110),
        ] {
            assert_eq!(civil_seconds(y, mo, d, h, mi, s), Some(want), "{y}-{mo}-{d} {h}:{mi}:{s}");
        }
    }

    #[test]
    fn a_field_that_is_not_a_date_is_absence_rather_than_a_guess() {
        // Zero is what an entry holds where a game never wrote one, and month zero is the tell.
        assert_eq!(civil_seconds(0, 0, 0, 0, 0, 0), None);
        assert_eq!(civil_seconds(2026, 13, 1, 0, 0, 0), None, "month past December");
        assert_eq!(civil_seconds(2026, 1, 32, 0, 0, 0), None, "day past the longest month");
        assert_eq!(civil_seconds(2026, 1, 1, 24, 0, 0), None, "hour past 23");
        assert_eq!(civil_seconds(2026, 1, 1, 0, 60, 0), None, "minute past 59");
        // A leap second is a real reading rather than a malformed one.
        assert!(civil_seconds(2026, 1, 1, 23, 59, 60).is_some());
    }
}
