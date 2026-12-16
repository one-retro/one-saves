//! The archive map: what an archive records about a bundle beyond its bytes.
//!
//! It is the third element of the top-level array, after the parts, on every shape: when the bytes
//! were read and off what, who took part, whether anything altered them, what others may do with
//! them, and the files kept beside them. Nothing in the parts depends on it, so a consumer
//! restoring a save reads the header and the parts and stops.
//!
//! One key binds everything a bundle holds, at any depth: [`Rights::restricted_until`], which each
//! bundle inside repeats, no earlier. Nothing else here reaches a nested bundle.
//!
//! ```
//! use one_saves::archive::{Alteration, Archive, Attachment, Item, Date};
//! use one_saves::Path;
//!
//! let archive = Archive::new()
//!     .captured_at(Date::edtf("1999-04?"))
//!     .alteration(Alteration::Unaltered)
//!     .item(Item::new().maker("Nintendo").image(Path::name("front.jpg").unwrap()))
//!     .attachment(Attachment::new(Path::name("front.jpg").unwrap(), "image/jpeg", vec![0xFF, 0xD8]));
//! assert!(archive.attachment_named(&Path::name("front.jpg").unwrap()).is_some());
//! ```

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use dcbor::prelude::*;

use crate::codec::{
    Fields, Strictness, catalog_ids_cbor, epoch_cbor, finish, hash_cbor, listed, path_cbor, want_bytes,
    want_catalog_ids, want_epoch, want_filled_text, want_hashes, want_list, want_map, want_path, want_sha256,
    want_slug, want_text, want_uint,
};
use crate::error::{Error, ErrorKind};
use crate::extension::{EntryTime, Extensions};
use crate::hash::{HashAlgorithm, HashValue};
use crate::model::{CatalogId, UnknownKeys, slug_list};
use crate::name::ReverseDnsName;
use crate::path::{Path, PathError};

/// One entry's ids in the catalogs that hold it, keyed by each catalog's reverse-DNS name.
pub type CatalogIds = BTreeMap<ReverseDnsName, CatalogId>;

/// What an archive records about a bundle beyond its bytes.
///
/// Every key is optional, and a map that records none of them is left out, along with the element.
/// A list or a map with nothing in it is written by leaving it out too, so an empty one here is
/// absent on the wire.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct Archive {
    /// Key 0, this bundle's entry in each catalog that holds it. An accession number goes here.
    pub ids: CatalogIds,
    /// Key 1, when the game was played to write these bytes, as far as anyone knows.
    pub played: Option<Date>,
    /// Key 2, when the bytes were read off the medium or out of the files they were in. Not
    /// `bundled_at`, which can come years later.
    pub captured_at: Option<Date>,
    /// Key 3, how many times the producer read the bytes and got these same bytes each time. At
    /// least 1.
    pub reads: Option<u64>,
    /// Key 4, the files the bytes were read out of, in ascending order of name, no name twice.
    pub files: Vec<ArchiveFile>,
    /// Key 5, the physical thing the bytes were read off: a cartridge, a card, a console.
    pub item: Option<Item>,
    /// Key 6, what has happened to the bytes since the game wrote them, at this bundle's level.
    pub alteration: Option<Alteration>,
    /// Key 7, the people and organisations who took part, by role, each list in the order to
    /// credit them.
    pub credits: BTreeMap<CreditRole, Vec<Agent>>,
    /// Key 8, who holds rights in the bundle, and what others may do with it.
    pub rights: Option<Rights>,
    /// Key 9, other bundles this one is related to, by content hash, each list in ascending order
    /// of digest with no digest twice.
    pub relations: BTreeMap<Relation, Vec<HashValue>>,
    /// Key 10, free-form index terms, in ascending order of their UTF-8 bytes, no term twice.
    pub subjects: Vec<String>,
    /// Key 11, files the archive keeps beside the bundle, in ascending order of name, no name
    /// twice.
    pub attachments: Vec<Attachment>,
    /// Integer keys from a later minor version.
    pub unknown: UnknownKeys,
}

impl Archive {
    /// An archive map that records nothing yet, which is not one a bundle can carry.
    #[must_use]
    pub fn new() -> Self {
        Archive::default()
    }

    /// Whether it records nothing, which the format writes by leaving the element out.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
            && self.played.is_none()
            && self.captured_at.is_none()
            && self.reads.is_none()
            && self.files.is_empty()
            && self.item.is_none()
            && self.alteration.is_none()
            && self.credits.is_empty()
            && self.rights.is_none()
            && self.relations.is_empty()
            && self.subjects.is_empty()
            && self.attachments.is_empty()
            && self.unknown.is_empty()
    }

    /// When the bundle may first be made public, where its rights say.
    #[must_use]
    pub fn restricted_until(&self) -> Option<i64> {
        self.rights.as_ref().and_then(|rights| rights.restricted_until)
    }

    /// The attachment of this name, where the map keeps one.
    #[must_use]
    pub fn attachment_named(&self, name: &Path) -> Option<&Attachment> {
        self.attachments.iter().find(|attachment| attachment.name == *name)
    }

    /// Adds the bundle's entry in one catalog, replacing any that catalog had.
    #[must_use]
    pub fn id(mut self, catalog: ReverseDnsName, id: impl Into<CatalogId>) -> Self {
        self.ids.insert(catalog, id.into());
        self
    }

    /// Sets when the game was played to write these bytes.
    #[must_use]
    pub fn played(mut self, played: impl Into<Option<Date>>) -> Self {
        self.played = played.into();
        self
    }

    /// Sets when the bytes were read.
    #[must_use]
    pub fn captured_at(mut self, captured_at: impl Into<Option<Date>>) -> Self {
        self.captured_at = captured_at.into();
        self
    }

    /// Sets how many reads gave these same bytes.
    #[must_use]
    pub fn reads(mut self, reads: impl Into<Option<u64>>) -> Self {
        self.reads = reads.into();
        self
    }

    /// Adds a file the bytes were read out of, in its place by name, replacing any of that name.
    #[must_use]
    pub fn file(mut self, file: ArchiveFile) -> Self {
        insert_by_name(&mut self.files, file, |file| &file.name);
        self
    }

    /// Sets the physical thing the bytes were read off.
    #[must_use]
    pub fn item(mut self, item: impl Into<Option<Item>>) -> Self {
        self.item = item.into();
        self
    }

    /// Sets what has happened to the bytes since the game wrote them.
    #[must_use]
    pub fn alteration(mut self, alteration: impl Into<Option<Alteration>>) -> Self {
        self.alteration = alteration.into();
        self
    }

    /// Credits someone with a role, after anyone already credited with it.
    #[must_use]
    pub fn credit(mut self, role: CreditRole, agent: Agent) -> Self {
        self.credits.entry(role).or_default().push(agent);
        self
    }

    /// Sets who holds rights in the bundle, and what others may do with it.
    #[must_use]
    pub fn rights(mut self, rights: impl Into<Option<Rights>>) -> Self {
        self.rights = rights.into();
        self
    }

    /// Relates the bundle to another, by that one's content hash, in its place in the list.
    #[must_use]
    pub fn relation(mut self, relation: Relation, content_hash: HashValue) -> Self {
        let hashes = self.relations.entry(relation).or_default();
        if let Err(at) = hashes.binary_search_by(|existing| existing.digest().cmp(content_hash.digest())) {
            hashes.insert(at, content_hash);
        }
        self
    }

    /// Adds an index term, in its place, once.
    #[must_use]
    pub fn subject(mut self, subject: impl Into<String>) -> Self {
        let subject = subject.into();
        if let Err(at) = self.subjects.binary_search(&subject) {
            self.subjects.insert(at, subject);
        }
        self
    }

    /// Adds a file kept beside the bundle, in its place by name, replacing any of that name.
    #[must_use]
    pub fn attachment(mut self, attachment: Attachment) -> Self {
        insert_by_name(&mut self.attachments, attachment, |attachment| &attachment.name);
        self
    }
}

/// Puts an entry into a list kept in ascending order of name, replacing one of the same name.
fn insert_by_name<T>(list: &mut Vec<T>, entry: T, name: impl Fn(&T) -> &Path) {
    match list.binary_search_by(|existing| name(existing).cmp(name(&entry))) {
        Ok(at) => list[at] = entry,
        Err(at) => list.insert(at, entry),
    }
}

/// When something happened: a moment known to the second, or a date known less exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Date {
    /// A moment known to the second, in whole seconds since the Unix epoch. Written under tag 1.
    Moment(i64),
    /// Anything known less exactly, as text in the Extended Date/Time Format of ISO 8601-2 at
    /// level 1, to the day or coarser: `"1998-11-21"`, `"1999~"`, `"1999-04?"`, `"199X"`,
    /// `"1998/2001"`, `"1998/.."`.
    ///
    /// A year is four digits, a month two and a day two. `X` stands for digits nobody knows,
    /// counted from the right: the last one or two of a year, which then names no month, the whole
    /// of a month, which then names no day but `XX`, or the whole of a day. `?`, `~` or `%`
    /// follows the date it qualifies. A time of day is a moment, and is never written here.
    Edtf(String),
}

impl Date {
    /// A date known less exactly than to the second, as EDTF text.
    ///
    /// Not checked here: [`validate`](crate::Bundle::validate) refuses text that is not EDTF as
    /// the format takes it, or that names a day the calendar does not have.
    #[must_use]
    pub fn edtf(text: impl Into<String>) -> Self {
        Date::Edtf(text.into())
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Date::Moment(seconds) => write!(f, "{} UTC", crate::extension::Civil(*seconds)),
            Date::Edtf(text) => f.write_str(text),
        }
    }
}

/// One file the bytes were read out of, by its name as found.
///
/// A file the bundle keeps names the part or the attachment holding its bytes, and nothing those
/// bytes already give. A file left behind gives its size, and its hash values where the producer
/// has them. So it carries exactly one of [`size`](ArchiveFile::size),
/// [`part`](ArchiveFile::part) and [`attachment`](ArchiveFile::attachment), and
/// [`hashes`](ArchiveFile::hashes) only beside `size`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ArchiveFile {
    /// Key 0, the file's name as found. A producer keeps a directory in it only where the
    /// directory says something about the file.
    pub name: Path,
    /// Key 1, the file's length in bytes, on a file the bundle does not keep.
    pub size: Option<u64>,
    /// Key 2, when the filesystem says the file was last written: the wall clock it records, read
    /// as though it were UTC, and the zone's offset where the producer knows it, as an
    /// [`x.1sav.dirent`](crate::extension::Dirent) time is.
    pub modified_at: Option<EntryTime>,
    /// Key 3, the file's hash values, at most one per algorithm, ascending by tag, on a file the
    /// bundle does not keep.
    pub hashes: Vec<HashValue>,
    /// Key 4, the `id` of the part whose payload is this file's bytes, exactly.
    pub part: Option<u64>,
    /// Key 5, the name of the attachment whose payload is this file's bytes, exactly.
    pub attachment: Option<Path>,
    /// Integer keys from a later minor version.
    pub unknown: UnknownKeys,
}

impl ArchiveFile {
    fn named(name: Path) -> Self {
        ArchiveFile {
            name,
            size: None,
            modified_at: None,
            hashes: Vec::new(),
            part: None,
            attachment: None,
            unknown: UnknownKeys::new(),
        }
    }

    /// A file whose bytes are the payload of the bundle's part `part`, exactly.
    #[must_use]
    pub fn in_part(name: Path, part: u64) -> Self {
        ArchiveFile { part: Some(part), ..ArchiveFile::named(name) }
    }

    /// A file whose bytes are the payload of the attachment named `attachment`, exactly.
    #[must_use]
    pub fn in_attachment(name: Path, attachment: Path) -> Self {
        ArchiveFile { attachment: Some(attachment), ..ArchiveFile::named(name) }
    }

    /// A file the bundle does not keep, `size` bytes long.
    #[must_use]
    pub fn left_behind(name: Path, size: u64) -> Self {
        ArchiveFile { size: Some(size), ..ArchiveFile::named(name) }
    }

    /// Adds a hash value of a file left behind, replacing any of the same algorithm.
    #[must_use]
    pub fn hash(mut self, hash: HashValue) -> Self {
        crate::model::insert_hash(&mut self.hashes, hash);
        self
    }

    /// Sets when the filesystem says the file was last written.
    #[must_use]
    pub fn modified_at(mut self, modified_at: impl Into<Option<EntryTime>>) -> Self {
        self.modified_at = modified_at.into();
        self
    }
}

/// The physical thing the bytes were read off: one cartridge, one memory card, one console.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Item {
    /// Key 0, the item's own entry in each catalog that holds it.
    pub ids: CatalogIds,
    /// Key 1, who made it, as it says: `"Nintendo"`, `"Mad Catz"`.
    pub maker: Option<String>,
    /// Key 2, its model or product code as printed on it: `"SCPH-1020"`, `"DMG-APAE-USA"`.
    pub model: Option<String>,
    /// Key 3, the number printed on this one unit, which no other unit shares.
    pub serial_number: Option<String>,
    /// Key 4, its circuit board's name and revision, as printed on the board.
    pub board: Option<String>,
    /// Key 5, the battery the save memory depends on.
    pub battery: Option<Battery>,
    /// Key 6, a free-form note on its physical state.
    pub condition: Option<String>,
    /// Key 7, the names of the attachments that picture it, in the order to show them. Each is an
    /// image, and none is named twice.
    pub images: Vec<Path>,
    /// Integer keys from a later minor version.
    pub unknown: UnknownKeys,
}

impl Item {
    /// An item described by nothing yet, which is not one an archive map can carry.
    #[must_use]
    pub fn new() -> Self {
        Item::default()
    }

    /// Whether it says nothing, which the format writes by leaving it out.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
            && self.maker.is_none()
            && self.model.is_none()
            && self.serial_number.is_none()
            && self.board.is_none()
            && self.battery.is_none()
            && self.condition.is_none()
            && self.images.is_empty()
            && self.unknown.is_empty()
    }

    /// Adds the item's entry in one catalog.
    #[must_use]
    pub fn id(mut self, catalog: ReverseDnsName, id: impl Into<CatalogId>) -> Self {
        self.ids.insert(catalog, id.into());
        self
    }

    /// Sets who made it.
    #[must_use]
    pub fn maker(mut self, maker: impl Into<String>) -> Self {
        self.maker = Some(maker.into());
        self
    }

    /// Sets its model or product code as printed on it.
    #[must_use]
    pub fn model(mut self, model: impl Into<String>) -> Self {
        self.model = Some(model.into());
        self
    }

    /// Sets the number printed on this one unit.
    #[must_use]
    pub fn serial_number(mut self, serial_number: impl Into<String>) -> Self {
        self.serial_number = Some(serial_number.into());
        self
    }

    /// Sets its circuit board's name and revision.
    #[must_use]
    pub fn board(mut self, board: impl Into<String>) -> Self {
        self.board = Some(board.into());
        self
    }

    /// Sets the battery the save memory depends on.
    #[must_use]
    pub fn battery(mut self, battery: impl Into<Option<Battery>>) -> Self {
        self.battery = battery.into();
        self
    }

    /// Sets a note on its physical state.
    #[must_use]
    pub fn condition(mut self, condition: impl Into<String>) -> Self {
        self.condition = Some(condition.into());
        self
    }

    /// Adds the name of an attachment picturing it, after those already there.
    #[must_use]
    pub fn image(mut self, name: Path) -> Self {
        self.images.push(name);
        self
    }
}

/// A person or an organisation credited with a role.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Agent {
    /// Key 0, the name they are credited under, which may be a handle.
    pub name: String,
    /// Key 1, their entry in each authority file: `org.wikidata`, `org.viaf`, `org.orcid`.
    pub ids: CatalogIds,
    /// Integer keys from a later minor version.
    pub unknown: UnknownKeys,
}

impl Agent {
    /// Someone credited under this name.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Agent { name: name.into(), ids: CatalogIds::new(), unknown: UnknownKeys::new() }
    }

    /// Adds their entry in one authority file.
    #[must_use]
    pub fn id(mut self, catalog: ReverseDnsName, id: impl Into<CatalogId>) -> Self {
        self.ids.insert(catalog, id.into());
        self
    }
}

/// Who holds rights in a bundle, and what others may do with it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Rights {
    /// Key 0, a URI naming a standard rights statement or a license, as its publisher spells it.
    pub statement: Option<String>,
    /// Key 1, who holds the rights, as they are to be named.
    pub holder: Option<String>,
    /// Key 2, free-form conditions the statement does not cover.
    pub terms: Option<String>,
    /// Key 3, when the bundle may first be made public, in whole seconds since the Unix epoch.
    ///
    /// It binds the bundle and everything it holds, at any depth, and each bundle inside carries
    /// its own, no earlier.
    pub restricted_until: Option<i64>,
    /// Integer keys from a later minor version.
    pub unknown: UnknownKeys,
}

impl Rights {
    /// Rights saying nothing yet, which is not what an archive map can carry.
    #[must_use]
    pub fn new() -> Self {
        Rights::default()
    }

    /// Whether they say nothing, which the format writes by leaving them out.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.statement.is_none()
            && self.holder.is_none()
            && self.terms.is_none()
            && self.restricted_until.is_none()
            && self.unknown.is_empty()
    }

    /// Sets the URI of the rights statement or license.
    #[must_use]
    pub fn statement(mut self, statement: impl Into<String>) -> Self {
        self.statement = Some(statement.into());
        self
    }

    /// Sets who holds the rights.
    #[must_use]
    pub fn holder(mut self, holder: impl Into<String>) -> Self {
        self.holder = Some(holder.into());
        self
    }

    /// Sets conditions the statement does not cover.
    #[must_use]
    pub fn terms(mut self, terms: impl Into<String>) -> Self {
        self.terms = Some(terms.into());
        self
    }

    /// Sets when the bundle may first be made public.
    #[must_use]
    pub fn restricted_until(mut self, seconds: impl Into<Option<i64>>) -> Self {
        self.restricted_until = seconds.into();
        self
    }
}

/// A file an archive keeps beside a bundle: a photo of the item, a scan of its manual, the file the
/// bytes were read out of.
///
/// An attachment is metadata, where a part is what the bundle is: a consumer restoring a save never
/// reads one. It has no `sha256` of its own, since the bundle's content hash covers it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Attachment {
    /// Key 0, the attachment's name.
    pub name: Path,
    /// Key 1, its media type: `image/tiff`, `application/pdf`, or `application/octet-stream` where
    /// none fits.
    pub content_type: String,
    /// Key -1, its bytes.
    pub payload: Vec<u8>,
    /// Integer keys from a later minor version.
    pub unknown: UnknownKeys,
}

impl Attachment {
    /// An attachment of this name, media type and bytes.
    #[must_use]
    pub fn new(name: Path, content_type: impl Into<String>, payload: impl Into<Vec<u8>>) -> Self {
        Attachment {
            name,
            content_type: content_type.into(),
            payload: payload.into(),
            unknown: UnknownKeys::new(),
        }
    }

    /// Whether its media type is an image type, one starting `image/`.
    #[must_use]
    pub fn is_image(&self) -> bool {
        self.content_type.starts_with("image/")
    }
}

slug_list! {
    /// Whether a bundle's bytes are still what the game wrote, at that bundle's own level.
    ///
    /// Spec-owned: a later minor version can add one, which is what `Unknown` holds.
    pub enum Alteration {
        /// The bytes are what the game wrote, as far as the producer can vouch.
        Unaltered => "unaltered",
        /// They were changed only to put back what the game wrote.
        Repaired => "repaired",
        /// They were changed by something other than the game played normally.
        Edited => "edited",
        /// No game wrote them. A tool made them.
        Constructed => "constructed",
    }
}

slug_list! {
    /// The battery an item's save memory depends on.
    ///
    /// Spec-owned: a later minor version can add one, which is what `Unknown` holds.
    pub enum Battery {
        /// It runs on the battery the item was made with.
        Original => "original",
        /// It runs on a later battery.
        Replaced => "replaced",
        /// It keeps its data without one: flash, EEPROM or FRAM.
        None => "none",
    }
}

slug_list! {
    /// A role someone took in what an archive map describes.
    ///
    /// Spec-owned: a later minor version can add one, which is what `Unknown` holds, and a
    /// consumer carries one it does not recognise as a label.
    pub enum CreditRole {
        /// Played the game that wrote the bytes, or took the state or the screenshot.
        Player => "player",
        /// Read the bytes off the item.
        Dumper => "dumper",
        /// Owned the item.
        Owner => "owner",
        /// Gave the item or the bytes to the archive.
        Donor => "donor",
        /// Changed the bytes after the game wrote them.
        Editor => "editor",
        /// Wrote the bundle's archive map.
        Curator => "curator",
    }
}

slug_list! {
    /// How a bundle relates to another, named by its content hash.
    ///
    /// Spec-owned: a later minor version can add one, which is what `Unknown` holds.
    pub enum Relation {
        /// This bundle was made from that one: converted, repaired, edited, described again, or
        /// merged with another.
        DerivedFrom => "derived-from",
        /// This bundle is a better capture of what that one holds.
        Replaces => "replaces",
        /// This bundle says what that one says, though their bytes differ.
        SameAs => "same-as",
    }
}

// ---- reading -----------------------------------------------------------------------------------

/// Reads an archive map.
pub(crate) fn decode_archive(value: &CBOR, strictness: Strictness) -> Result<Archive, Error> {
    let path = "archive";
    let map = want_map(value, path)?;
    let mut fields = Fields::split(map, path)?;
    fields.no_extensions(path)?;

    let ids = fields.take(0).map(|v| want_catalog_ids(&v, "archive.ids")).transpose()?.unwrap_or_default();
    let played = fields.take(1).map(|v| want_date(&v, "archive.played")).transpose()?;
    let captured_at = fields.take(2).map(|v| want_date(&v, "archive.captured_at")).transpose()?;
    let reads = fields.take(3).map(|v| want_reads(&v, "archive.reads")).transpose()?;
    let files = fields
        .take(4)
        .map(|v| want_list(&v, "archive.files", |v, path| decode_file(v, path, strictness)))
        .transpose()?
        .unwrap_or_default();
    let item = fields.take(5).map(|v| decode_item(&v, "archive.item", strictness)).transpose()?;
    let alteration = fields
        .take(6)
        .map(|v| {
            let alteration = Alteration::from_slug(want_slug(&v, "archive.alteration")?);
            listed(strictness, "alteration", alteration.as_str(), alteration.is_known())?;
            Ok::<_, Error>(alteration)
        })
        .transpose()?;
    let credits = fields.take(7).map(|v| decode_credits(&v, strictness)).transpose()?.unwrap_or_default();
    let rights = fields.take(8).map(|v| decode_rights(&v, "archive.rights", strictness)).transpose()?;
    let relations = fields.take(9).map(|v| decode_relations(&v, strictness)).transpose()?.unwrap_or_default();
    let subjects = fields
        .take(10)
        .map(|v| want_list(&v, "archive.subjects", want_filled_text))
        .transpose()?
        .unwrap_or_default();
    let attachments = fields
        .take(11)
        .map(|v| want_list(&v, "archive.attachments", |v, path| decode_attachment(v, path, strictness)))
        .transpose()?
        .unwrap_or_default();

    let archive = Archive {
        ids,
        played,
        captured_at,
        reads,
        files,
        item,
        alteration,
        credits,
        rights,
        relations,
        subjects,
        attachments,
        unknown: fields.unknown(path, strictness)?,
    };
    // A map that records nothing is written by leaving the element out.
    if archive.is_empty() {
        return Err(Error::at(path, ErrorKind::EmptyContainer));
    }
    Ok(archive)
}

/// Reads a date: a moment under tag 1, or EDTF text as the format takes it.
fn want_date(value: &CBOR, path: &str) -> Result<Date, Error> {
    match value.as_case() {
        CBORCase::Text(text) => {
            if !is_edtf(text) {
                return Err(Error::at(path, ErrorKind::DateMalformed(text.clone())));
            }
            Ok(Date::Edtf(text.clone()))
        }
        CBORCase::Tagged(..) => want_epoch(value, path).map(Date::Moment),
        _ => {
            Err(Error::at(path, ErrorKind::Type { expected: "CBOR tag 1 over whole seconds, or EDTF text" }))
        }
    }
}

/// Reads `reads`, which is at least one: zero reads is no capture at all.
fn want_reads(value: &CBOR, path: &str) -> Result<u64, Error> {
    match want_uint(value, path)? {
        0 => Err(Error::at(path, ErrorKind::Type { expected: "a count of at least one" })),
        reads => Ok(reads),
    }
}

fn decode_file(value: &CBOR, path: &str, strictness: Strictness) -> Result<ArchiveFile, Error> {
    let map = want_map(value, path)?;
    let mut fields = Fields::split(map, path)?;
    fields.no_extensions(path)?;
    let name = fields
        .take(0)
        .ok_or_else(|| Error::at(path, ErrorKind::MissingKey("name")))
        .and_then(|v| want_path(&v, &format!("{path}.name"), PathError::Empty.into()))?;
    let size = fields.take(1).map(|v| want_uint(&v, &format!("{path}.size"))).transpose()?;
    let modified_at =
        fields.take(2).map(|v| want_file_time(&v, &format!("{path}.modified_at"))).transpose()?;
    let hashes =
        fields.take(3).map(|v| want_hashes(&v, &format!("{path}.hashes"))).transpose()?.unwrap_or_default();
    let part = fields.take(4).map(|v| want_uint(&v, &format!("{path}.part"))).transpose()?;
    let attachment = fields
        .take(5)
        .map(|v| want_path(&v, &format!("{path}.attachment"), PathError::Empty.into()))
        .transpose()?;
    Ok(ArchiveFile {
        name,
        size,
        modified_at,
        hashes,
        part,
        attachment,
        unknown: fields.unknown(path, strictness)?,
    })
}

/// Reads a file's time: `[seconds]`, or `[seconds, utc_offset]` where the zone is known.
fn want_file_time(value: &CBOR, path: &str) -> Result<EntryTime, Error> {
    let shape = || Error::at(path, ErrorKind::Type { expected: "`[seconds]` or `[seconds, utc_offset]`" });
    let items = value.as_array().ok_or_else(shape)?;
    match items {
        [seconds] => Ok(EntryTime::new(want_epoch(seconds, &format!("{path}[0]"))?)),
        [seconds, offset] => {
            let seconds = want_epoch(seconds, &format!("{path}[0]"))?;
            let at = format!("{path}[1]");
            let offset = match offset.as_case() {
                CBORCase::Unsigned(n) => i64::try_from(*n).ok(),
                CBORCase::Negative(n) => i64::try_from(*n).ok().map(|n| -1 - n),
                _ => return Err(Error::at(at, ErrorKind::Type { expected: "an integer" })),
            };
            // Zero is allowed here, unlike a source's offset: it claims UTC, which NTFS, ext4 and
            // APFS record, where no offset says the zone is unknown.
            let offset = offset
                .filter(|offset| (-43_200..=50_400).contains(offset))
                .and_then(|offset| i32::try_from(offset).ok())
                .ok_or_else(|| {
                    Error::at(&at, ErrorKind::Type { expected: "seconds east of UTC, -43200 to 50400" })
                })?;
            Ok(EntryTime::new(seconds).utc_offset(offset))
        }
        _ => Err(shape()),
    }
}

fn decode_item(value: &CBOR, path: &str, strictness: Strictness) -> Result<Item, Error> {
    let map = want_map(value, path)?;
    let mut fields = Fields::split(map, path)?;
    fields.no_extensions(path)?;
    let mut text = |key: i64, name: &str| {
        fields.take(key).map(|v| want_filled_text(&v, &format!("{path}.{name}"))).transpose()
    };
    let maker = text(1, "maker")?;
    let model = text(2, "model")?;
    let serial_number = text(3, "serial_number")?;
    let board = text(4, "board")?;
    let condition = text(6, "condition")?;
    let ids =
        fields.take(0).map(|v| want_catalog_ids(&v, &format!("{path}.ids"))).transpose()?.unwrap_or_default();
    let battery = fields
        .take(5)
        .map(|v| {
            let battery = Battery::from_slug(want_slug(&v, &format!("{path}.battery"))?);
            listed(strictness, "battery", battery.as_str(), battery.is_known())?;
            Ok::<_, Error>(battery)
        })
        .transpose()?;
    let images = fields
        .take(7)
        .map(|v| {
            want_list(&v, &format!("{path}.images"), |v, path| want_path(v, path, PathError::Empty.into()))
        })
        .transpose()?
        .unwrap_or_default();
    let item = Item {
        ids,
        maker,
        model,
        serial_number,
        board,
        battery,
        condition,
        images,
        unknown: fields.unknown(path, strictness)?,
    };
    if item.is_empty() {
        return Err(Error::at(path, ErrorKind::EmptyContainer));
    }
    Ok(item)
}

fn decode_credits(value: &CBOR, strictness: Strictness) -> Result<BTreeMap<CreditRole, Vec<Agent>>, Error> {
    let path = "archive.credits";
    let mut credits = BTreeMap::new();
    for (key, agents) in want_map(value, path)?.iter() {
        let role = CreditRole::from_slug(want_slug(key, path)?);
        listed(strictness, "credit role", role.as_str(), role.is_known())?;
        let at = format!("{path}[{:?}]", role.as_str());
        let agents = want_list(agents, &at, |v, path| decode_agent(v, path, strictness))?;
        credits.insert(role, agents);
    }
    if credits.is_empty() {
        return Err(Error::at(path, ErrorKind::EmptyContainer));
    }
    Ok(credits)
}

fn decode_agent(value: &CBOR, path: &str, strictness: Strictness) -> Result<Agent, Error> {
    let map = want_map(value, path)?;
    let mut fields = Fields::split(map, path)?;
    fields.no_extensions(path)?;
    let name = fields
        .take(0)
        .ok_or_else(|| Error::at(path, ErrorKind::MissingKey("name")))
        .and_then(|v| want_filled_text(&v, &format!("{path}.name")))?;
    let ids =
        fields.take(1).map(|v| want_catalog_ids(&v, &format!("{path}.ids"))).transpose()?.unwrap_or_default();
    Ok(Agent { name, ids, unknown: fields.unknown(path, strictness)? })
}

fn decode_rights(value: &CBOR, path: &str, strictness: Strictness) -> Result<Rights, Error> {
    let map = want_map(value, path)?;
    let mut fields = Fields::split(map, path)?;
    fields.no_extensions(path)?;
    let statement = fields
        .take(0)
        .map(|v| {
            let at = format!("{path}.statement");
            let text = want_text(&v, &at)?;
            if !is_uri(&text) {
                return Err(Error::at(at, ErrorKind::StatementNotAUri(text)));
            }
            Ok(text)
        })
        .transpose()?;
    let holder = fields.take(1).map(|v| want_filled_text(&v, &format!("{path}.holder"))).transpose()?;
    let terms = fields.take(2).map(|v| want_filled_text(&v, &format!("{path}.terms"))).transpose()?;
    let restricted_until =
        fields.take(3).map(|v| want_epoch(&v, &format!("{path}.restricted_until"))).transpose()?;
    let rights =
        Rights { statement, holder, terms, restricted_until, unknown: fields.unknown(path, strictness)? };
    if rights.is_empty() {
        return Err(Error::at(path, ErrorKind::EmptyContainer));
    }
    Ok(rights)
}

fn decode_relations(
    value: &CBOR,
    strictness: Strictness,
) -> Result<BTreeMap<Relation, Vec<HashValue>>, Error> {
    let path = "archive.relations";
    let mut relations = BTreeMap::new();
    for (key, hashes) in want_map(value, path)?.iter() {
        let relation = Relation::from_slug(want_slug(key, path)?);
        listed(strictness, "relation", relation.as_str(), relation.is_known())?;
        let at = format!("{path}[{:?}]", relation.as_str());
        relations.insert(relation, want_list(hashes, &at, want_sha256)?);
    }
    if relations.is_empty() {
        return Err(Error::at(path, ErrorKind::EmptyContainer));
    }
    Ok(relations)
}

fn decode_attachment(value: &CBOR, path: &str, strictness: Strictness) -> Result<Attachment, Error> {
    let map = want_map(value, path)?;
    let mut fields = Fields::split(map, path)?;
    fields.no_extensions(path)?;
    let name = fields
        .take(0)
        .ok_or_else(|| Error::at(path, ErrorKind::MissingKey("name")))
        .and_then(|v| want_path(&v, &format!("{path}.name"), PathError::Empty.into()))?;
    let content_type = fields
        .take(1)
        .ok_or_else(|| Error::at(path, ErrorKind::MissingKey("content_type")))
        .and_then(|v| want_filled_text(&v, &format!("{path}.content_type")))?;
    let payload = fields
        .take(-1)
        .ok_or_else(|| Error::at(path, ErrorKind::MissingKey("payload")))
        .and_then(|v| want_bytes(&v, &format!("{path}.payload")))?;
    Ok(Attachment { name, content_type, payload, unknown: fields.unknown(path, strictness)? })
}

// ---- writing -----------------------------------------------------------------------------------

impl Archive {
    /// Writes the archive map as a CBOR map.
    #[must_use]
    pub fn to_cbor(&self) -> CBOR {
        let mut map = Map::new();
        if !self.ids.is_empty() {
            map.insert(0u64, catalog_ids_cbor(&self.ids));
        }
        if let Some(played) = &self.played {
            map.insert(1u64, date_cbor(played));
        }
        if let Some(captured_at) = &self.captured_at {
            map.insert(2u64, date_cbor(captured_at));
        }
        if let Some(reads) = self.reads {
            map.insert(3u64, reads);
        }
        if !self.files.is_empty() {
            map.insert(4u64, self.files.iter().map(ArchiveFile::to_cbor).collect::<Vec<_>>());
        }
        if let Some(item) = &self.item {
            map.insert(5u64, item.to_cbor());
        }
        if let Some(alteration) = &self.alteration {
            map.insert(6u64, alteration.as_str());
        }
        if !self.credits.is_empty() {
            let mut credits = Map::new();
            for (role, agents) in &self.credits {
                credits.insert(role.as_str(), agents.iter().map(Agent::to_cbor).collect::<Vec<_>>());
            }
            map.insert(7u64, credits);
        }
        if let Some(rights) = &self.rights {
            map.insert(8u64, rights.to_cbor());
        }
        if !self.relations.is_empty() {
            let mut relations = Map::new();
            for (relation, hashes) in &self.relations {
                relations.insert(relation.as_str(), hashes.iter().map(hash_cbor).collect::<Vec<_>>());
            }
            map.insert(9u64, relations);
        }
        if !self.subjects.is_empty() {
            map.insert(10u64, self.subjects.iter().map(|s| CBOR::from(s.as_str())).collect::<Vec<_>>());
        }
        if !self.attachments.is_empty() {
            map.insert(11u64, self.attachments.iter().map(Attachment::to_cbor).collect::<Vec<_>>());
        }
        finish(map, &self.unknown, &Extensions::new())
    }
}

fn date_cbor(date: &Date) -> CBOR {
    match date {
        Date::Moment(seconds) => epoch_cbor(*seconds),
        Date::Edtf(text) => text.as_str().into(),
    }
}

impl ArchiveFile {
    /// Writes the file as a CBOR map.
    #[must_use]
    pub fn to_cbor(&self) -> CBOR {
        let mut map = Map::new();
        map.insert(0u64, path_cbor(&self.name));
        if let Some(size) = self.size {
            map.insert(1u64, size);
        }
        if let Some(time) = self.modified_at {
            let mut reading = vec![epoch_cbor(time.seconds)];
            if let Some(offset) = time.utc_offset {
                reading.push(i64::from(offset).into());
            }
            map.insert(2u64, reading);
        }
        if !self.hashes.is_empty() {
            map.insert(3u64, self.hashes.iter().map(hash_cbor).collect::<Vec<_>>());
        }
        if let Some(part) = self.part {
            map.insert(4u64, part);
        }
        if let Some(attachment) = &self.attachment {
            map.insert(5u64, path_cbor(attachment));
        }
        finish(map, &self.unknown, &Extensions::new())
    }
}

impl Item {
    /// Writes the item as a CBOR map.
    #[must_use]
    pub fn to_cbor(&self) -> CBOR {
        let mut map = Map::new();
        if !self.ids.is_empty() {
            map.insert(0u64, catalog_ids_cbor(&self.ids));
        }
        for (key, text) in [
            (1u64, &self.maker),
            (2, &self.model),
            (3, &self.serial_number),
            (4, &self.board),
            (6, &self.condition),
        ] {
            if let Some(text) = text {
                map.insert(key, text.as_str());
            }
        }
        if let Some(battery) = &self.battery {
            map.insert(5u64, battery.as_str());
        }
        if !self.images.is_empty() {
            map.insert(7u64, self.images.iter().map(path_cbor).collect::<Vec<_>>());
        }
        finish(map, &self.unknown, &Extensions::new())
    }
}

impl Agent {
    /// Writes the agent as a CBOR map.
    #[must_use]
    pub fn to_cbor(&self) -> CBOR {
        let mut map = Map::new();
        map.insert(0u64, self.name.as_str());
        if !self.ids.is_empty() {
            map.insert(1u64, catalog_ids_cbor(&self.ids));
        }
        finish(map, &self.unknown, &Extensions::new())
    }
}

impl Rights {
    /// Writes the rights as a CBOR map.
    #[must_use]
    pub fn to_cbor(&self) -> CBOR {
        let mut map = Map::new();
        for (key, text) in [(0u64, &self.statement), (1, &self.holder), (2, &self.terms)] {
            if let Some(text) = text {
                map.insert(key, text.as_str());
            }
        }
        if let Some(until) = self.restricted_until {
            map.insert(3u64, epoch_cbor(until));
        }
        finish(map, &self.unknown, &Extensions::new())
    }
}

impl Attachment {
    /// Writes the attachment as a CBOR map.
    #[must_use]
    pub fn to_cbor(&self) -> CBOR {
        let mut map = Map::new();
        map.insert(0u64, path_cbor(&self.name));
        map.insert(1u64, self.content_type.as_str());
        map.insert(-1i64, CBOR::to_byte_string(&self.payload));
        finish(map, &self.unknown, &Extensions::new())
    }
}

// ---- the rules -----------------------------------------------------------------------------------

/// Checks the archive map's rules: what the schema says of each key, and what it cannot see, its
/// ordered lists, its references into the parts and into its own attachments, and its dates.
///
/// `holds_part` says whether the bundle holds a part of an `id`, which a file's `part` has to be.
pub(crate) fn check_archive(archive: &Archive, holds_part: impl Fn(u64) -> bool) -> Result<(), Error> {
    if archive.is_empty() {
        return Err(Error::at("archive", ErrorKind::EmptyContainer));
    }
    check_ids(&archive.ids, "archive.ids")?;
    for (field, date) in [("played", &archive.played), ("captured_at", &archive.captured_at)] {
        if let Some(date) = date {
            check_date(date, &format!("archive.{field}"))?;
        }
    }
    if archive.reads == Some(0) {
        return Err(Error::at("archive.reads", ErrorKind::Type { expected: "a count of at least one" }));
    }

    let attachments: HashMap<&Path, &Attachment> =
        archive.attachments.iter().map(|attachment| (&attachment.name, attachment)).collect();
    check_by_name(&archive.files, |file| &file.name, "archive.files")?;
    for (index, file) in archive.files.iter().enumerate() {
        check_file(file, &format!("archive.files[{index}]"), &holds_part, &attachments)?;
    }
    if let Some(item) = &archive.item {
        check_item(item, &attachments)?;
    }
    for (role, agents) in &archive.credits {
        let path = format!("archive.credits[{:?}]", role.as_str());
        if agents.is_empty() {
            return Err(Error::at(path, ErrorKind::EmptyContainer));
        }
        for (index, agent) in agents.iter().enumerate() {
            let path = format!("{path}[{index}]");
            if agent.name.is_empty() {
                return Err(Error::at(format!("{path}.name"), ErrorKind::EmptyContainer));
            }
            check_ids(&agent.ids, &format!("{path}.ids"))?;
        }
    }
    if let Some(rights) = &archive.rights {
        check_rights(rights)?;
    }
    for (relation, hashes) in &archive.relations {
        check_relation(hashes, &format!("archive.relations[{:?}]", relation.as_str()))?;
    }
    check_subjects(&archive.subjects)?;
    check_by_name(&archive.attachments, |attachment| &attachment.name, "archive.attachments")?;
    for (index, attachment) in archive.attachments.iter().enumerate() {
        if attachment.content_type.is_empty() {
            return Err(Error::at(
                format!("archive.attachments[{index}].content_type"),
                ErrorKind::EmptyContainer,
            ));
        }
    }
    Ok(())
}

/// A bundle held by one restricted until `until` carries a restriction of its own, no earlier.
pub(crate) fn check_restriction(until: Option<i64>, inner: Option<i64>, path: &str) -> Result<(), Error> {
    match (until, inner) {
        (Some(until), found) if found.is_none_or(|found| found < until) => {
            Err(Error::at(path, ErrorKind::RestrictionNotRepeated { until, found }))
        }
        _ => Ok(()),
    }
}

/// An entry's catalog ids name it, and a text id is never empty.
fn check_ids(ids: &CatalogIds, path: &str) -> Result<(), Error> {
    if ids.values().any(|id| matches!(id, CatalogId::Text(text) if text.is_empty())) {
        return Err(Error::at(path, ErrorKind::EmptyContainer));
    }
    Ok(())
}

/// A list keyed by path is in ascending order of path, no path twice.
fn check_by_name<T>(list: &[T], name: impl Fn(&T) -> &Path, path: &str) -> Result<(), Error> {
    for (index, pair) in list.windows(2).enumerate() {
        let [previous, next] = pair else { continue };
        let at = format!("{path}[{}]", index + 1);
        match name(previous).cmp(name(next)) {
            std::cmp::Ordering::Less => {}
            std::cmp::Ordering::Equal => {
                return Err(Error::at(at, ErrorKind::PathRepeated(name(next).to_string())));
            }
            std::cmp::Ordering::Greater => return Err(Error::at(at, ErrorKind::PathsOutOfOrder)),
        }
    }
    Ok(())
}

/// A file carries exactly one of `size`, `part` and `attachment`, `hashes` only beside `size`, and
/// names a part and an attachment that are there.
fn check_file(
    file: &ArchiveFile,
    path: &str,
    holds_part: impl Fn(u64) -> bool,
    attachments: &HashMap<&Path, &Attachment>,
) -> Result<(), Error> {
    let held = [file.size.is_some(), file.part.is_some(), file.attachment.is_some()];
    if held.iter().filter(|held| **held).count() != 1 {
        return Err(Error::at(
            path,
            ErrorKind::FileHolding("carries exactly one of `size`, `part` and `attachment`"),
        ));
    }
    if !file.hashes.is_empty() && file.size.is_none() {
        return Err(Error::at(
            path,
            ErrorKind::FileHolding("the bundle keeps carries no `hashes`, which its bytes give"),
        ));
    }
    crate::validate::check_hashes(&file.hashes, &format!("{path}.hashes"))?;
    if let Some(time) = file.modified_at
        && time.utc_offset.is_some_and(|offset| !(-43_200..=50_400).contains(&offset))
    {
        return Err(Error::at(
            format!("{path}.modified_at[1]"),
            ErrorKind::Type { expected: "seconds east of UTC, -43200 to 50400" },
        ));
    }
    if let Some(id) = file.part
        && !holds_part(id)
    {
        return Err(Error::at(format!("{path}.part"), ErrorKind::FileNamesNoPart(id)));
    }
    if let Some(name) = &file.attachment
        && !attachments.contains_key(name)
    {
        return Err(Error::at(format!("{path}.attachment"), ErrorKind::NamesNoAttachment(name.to_string())));
    }
    Ok(())
}

/// An item says something, and each of its images is an attachment holding one, named once.
fn check_item(item: &Item, attachments: &HashMap<&Path, &Attachment>) -> Result<(), Error> {
    let path = "archive.item";
    if item.is_empty() {
        return Err(Error::at(path, ErrorKind::EmptyContainer));
    }
    check_ids(&item.ids, &format!("{path}.ids"))?;
    for (field, text) in [
        ("maker", &item.maker),
        ("model", &item.model),
        ("serial_number", &item.serial_number),
        ("board", &item.board),
        ("condition", &item.condition),
    ] {
        if text.as_ref().is_some_and(String::is_empty) {
            return Err(Error::at(format!("{path}.{field}"), ErrorKind::EmptyContainer));
        }
    }
    let mut named = HashSet::new();
    for (index, image) in item.images.iter().enumerate() {
        let at = format!("{path}.images[{index}]");
        let Some(attachment) = attachments.get(image) else {
            return Err(Error::at(at, ErrorKind::NamesNoAttachment(image.to_string())));
        };
        if !attachment.is_image() {
            return Err(Error::at(
                at,
                ErrorKind::ImageNotAnImage {
                    name: image.to_string(),
                    content_type: attachment.content_type.clone(),
                },
            ));
        }
        if !named.insert(image) {
            return Err(Error::at(at, ErrorKind::Repeated("attachment among `images`")));
        }
    }
    Ok(())
}

/// Rights say something, their statement is a URI, and nothing in them is empty.
fn check_rights(rights: &Rights) -> Result<(), Error> {
    let path = "archive.rights";
    if rights.is_empty() {
        return Err(Error::at(path, ErrorKind::EmptyContainer));
    }
    if let Some(statement) = &rights.statement
        && !is_uri(statement)
    {
        return Err(Error::at(format!("{path}.statement"), ErrorKind::StatementNotAUri(statement.clone())));
    }
    for (field, text) in [("holder", &rights.holder), ("terms", &rights.terms)] {
        if text.as_ref().is_some_and(String::is_empty) {
            return Err(Error::at(format!("{path}.{field}"), ErrorKind::EmptyContainer));
        }
    }
    Ok(())
}

/// A relation names bundles by their SHA-256 content hash, in ascending order of digest, each once.
fn check_relation(hashes: &[HashValue], path: &str) -> Result<(), Error> {
    if hashes.is_empty() {
        return Err(Error::at(path, ErrorKind::EmptyContainer));
    }
    if let Some(index) = hashes.iter().position(|hash| hash.algorithm() != HashAlgorithm::Sha256) {
        return Err(Error::at(
            format!("{path}[{index}]"),
            ErrorKind::Type { expected: "a sha256 digest under tag 18540" },
        ));
    }
    for (index, pair) in hashes.windows(2).enumerate() {
        let [previous, next] = pair else { continue };
        let at = format!("{path}[{}]", index + 1);
        match previous.digest().cmp(next.digest()) {
            std::cmp::Ordering::Less => {}
            std::cmp::Ordering::Equal => return Err(Error::at(at, ErrorKind::Repeated("content hash"))),
            std::cmp::Ordering::Greater => return Err(Error::at(at, ErrorKind::OutOfOrder("digest"))),
        }
    }
    Ok(())
}

/// Subjects are filled, in ascending order of their UTF-8 bytes, each once.
fn check_subjects(subjects: &[String]) -> Result<(), Error> {
    let path = "archive.subjects";
    if let Some(index) = subjects.iter().position(String::is_empty) {
        return Err(Error::at(format!("{path}[{index}]"), ErrorKind::EmptyContainer));
    }
    for (index, pair) in subjects.windows(2).enumerate() {
        let [previous, next] = pair else { continue };
        let at = format!("{path}[{}]", index + 1);
        match previous.as_bytes().cmp(next.as_bytes()) {
            std::cmp::Ordering::Less => {}
            std::cmp::Ordering::Equal => return Err(Error::at(at, ErrorKind::Repeated("subject"))),
            std::cmp::Ordering::Greater => return Err(Error::at(at, ErrorKind::OutOfOrder("UTF-8 bytes"))),
        }
    }
    Ok(())
}

// ---- dates and URIs ------------------------------------------------------------------------------

/// Checks a date: EDTF as the format takes it, a day the calendar has on either side, and an
/// interval that runs forward between two different dates.
fn check_date(date: &Date, path: &str) -> Result<(), Error> {
    let Date::Edtf(text) = date else { return Ok(()) };
    if !is_edtf(text) {
        return Err(Error::at(path, ErrorKind::DateMalformed(text.clone())));
    }
    let unqualified = |side: &str| side.trim_end_matches(['?', '~', '%']).to_owned();
    let (start, end) = match text.split_once('/') {
        Some((start, end)) => (unqualified(start), Some(unqualified(end))),
        None => (unqualified(text), None),
    };
    for side in std::iter::once(&start).chain(end.as_ref()) {
        if !names_a_real_day(side) {
            return Err(Error::at(path, ErrorKind::DateMalformed(text.clone())));
        }
    }
    // Where an `X` hides a digit either order could be true, and an open or unknown end has no
    // date to compare. Otherwise the text compares as the dates do: a year sorts before every day
    // in it, so `1998/1998-05` runs forward and `1998-05/1998` does not.
    if let Some(end) = end
        && !start.is_empty()
        && !end.is_empty()
        && start != ".."
        && end != ".."
        && !start.contains('X')
        && !end.contains('X')
        && start >= end
    {
        return Err(Error::at(path, ErrorKind::IntervalBackwards(text.clone())));
    }
    Ok(())
}

/// Whether text is a date in EDTF at level 1 as the format writes one: one date, or an interval of
/// two with an end open (`..`) or unknown (empty), each to the day or coarser.
pub(crate) fn is_edtf(text: &str) -> bool {
    match text.split_once('/') {
        None => is_edtf_date(text),
        Some((start, end)) => match (start, end) {
            ("" | "..", end) => is_edtf_date(end),
            (start, "" | "..") => is_edtf_date(start),
            (start, end) => is_edtf_date(start) && is_edtf_date(end),
        },
    }
}

/// One date: a year, a month or a day, with `?`, `~` or `%` after it.
fn is_edtf_date(text: &str) -> bool {
    let date = text.strip_suffix(['?', '~', '%']).unwrap_or(text);
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let month =
        |text: &str| digits(text) && text.len() == 2 && (1..=12).contains(&text.parse::<u8>().unwrap_or(0));
    let day = |text: &str| {
        text == "XX"
            || (digits(text) && text.len() == 2 && (1..=31).contains(&text.parse::<u8>().unwrap_or(0)))
    };
    let parts: Vec<&str> = date.split('-').collect();
    match parts.as_slice() {
        // A year, or one with its last digit or two unknown, which then names no month.
        // Read as bytes, since a slice of the text could split a character.
        [year] => {
            let year = year.as_bytes();
            let known =
                |n: usize| year[..n].iter().all(u8::is_ascii_digit) && year[n..].iter().all(|&b| b == b'X');
            year.len() == 4 && (known(4) || known(3) || known(2))
        }
        [year, rest @ ..] if year.len() == 4 && digits(year) => match rest {
            [m] => month(m) || *m == "XX",
            // A month of `XX` names no day but `XX`.
            ["XX", "XX"] => true,
            [m, d] => month(m) && day(d),
            _ => false,
        },
        _ => false,
    }
}

/// Whether a day written in full, `YYYY-MM-DD`, is one the calendar has. Anything less exact has
/// nothing to check.
fn names_a_real_day(date: &str) -> bool {
    let parts: Vec<&str> = date.split('-').collect();
    let [year, month, day] = parts.as_slice() else { return true };
    let (Ok(year), Ok(month), Ok(day)) = (year.parse::<u32>(), month.parse::<u32>(), day.parse::<u32>())
    else {
        return true;
    };
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    (1..=days).contains(&day)
}

/// Whether text is a URI as the format takes one: a scheme of a lowercase letter and then lowercase
/// letters, digits, `+`, `.` or `-`, a colon, and at least one character that is not a space.
pub(crate) fn is_uri(text: &str) -> bool {
    let Some((scheme, rest)) = text.split_once(':') else { return false };
    let mut scheme = scheme.bytes();
    scheme.next().is_some_and(|first| first.is_ascii_lowercase())
        && scheme.all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'+' | b'.' | b'-')
        })
        && !rest.is_empty()
        && !rest.contains(' ')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_is_edtf_at_level_one_to_the_day() {
        for good in [
            "1998-11-21",
            "1999",
            "1999~",
            "1999-04?",
            "1999-04%",
            "199X",
            "19XX",
            "1998/2001",
            "1998/..",
            "../2001",
            "1998/",
            "/2001",
            "1999-XX",
            "1999-XX-XX",
            "1999-04-XX",
        ] {
            assert!(is_edtf(good), "{good}");
        }
        for bad in [
            "",
            "/",
            "..",
            "../..",
            "/..",
            "1998-11-21T10:00",
            "98",
            "1999-13",
            "1999-00",
            "199X-04",
            "1999-XX-05",
            "1999-04-32",
            "1999?~",
            "1999 ",
            "1998/2001/2002",
            // Four bytes, with a character a slice at 2 or 3 would split.
            "12\u{e9}",
            "1\u{e9}X",
        ] {
            assert!(!is_edtf(bad), "{bad}");
        }
    }

    #[test]
    fn a_date_names_a_day_the_calendar_has_and_runs_forward() {
        let check = |text: &str| check_date(&Date::edtf(text), "d").map_err(Error::into_kind);
        assert!(check("2000-02-29").is_ok());
        assert!(matches!(check("1999-02-29"), Err(ErrorKind::DateMalformed(_))));
        assert!(matches!(check("1999-02-30"), Err(ErrorKind::DateMalformed(_))));
        assert!(matches!(check("2001/1998"), Err(ErrorKind::IntervalBackwards(_))));
        assert!(matches!(check("1998/1998"), Err(ErrorKind::IntervalBackwards(_))));
        assert!(matches!(check("1998~/1998?"), Err(ErrorKind::IntervalBackwards(_))));
        assert!(check("1998/1998-05").is_ok());
        assert!(check("199X/1995").is_ok());
        assert!(check("../1998").is_ok());
    }

    #[test]
    fn a_statement_is_a_uri() {
        assert!(is_uri("http://rightsstatements.org/vocab/InC-EDU/1.0/"));
        assert!(is_uri("urn:isbn:0451450523"));
        assert!(!is_uri("In copyright"));
        assert!(!is_uri("Http://example.com"));
        assert!(!is_uri("http:"));
        assert!(!is_uri("http://a b"));
    }

    #[test]
    fn a_restriction_binds_what_a_bundle_holds() {
        assert!(check_restriction(None, None, "p").is_ok());
        assert!(check_restriction(Some(10), Some(10), "p").is_ok());
        assert!(check_restriction(Some(10), Some(11), "p").is_ok());
        assert!(check_restriction(Some(10), Some(9), "p").is_err());
        assert!(check_restriction(Some(10), None, "p").is_err());
    }
}
