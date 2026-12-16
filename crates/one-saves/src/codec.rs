//! Turning bytes into a [`Bundle`] and back.
//!
//! The deterministic encoding is dcbor's job; everything here is the layer above it, where a
//! well-formed CBOR map either is or is not a header.

use std::collections::BTreeMap;

use dcbor::Simple;
use dcbor::prelude::*;

use crate::archive::decode_archive;
use crate::error::{Error, ErrorKind};
use crate::extension::Extensions;
use crate::hash::{HashAlgorithm, HashValue};
use crate::model::{
    Aspect, BoundTo, Bundle, ByteOrder, Card, CatalogId, FirmwareFile, Game, Header, Medium, Memory,
    MemoryType, Origin, Part, PartKind, Recorded, Source, TakenWith, UnknownKeys, WordSize,
};
use crate::name::{Name, ReverseDnsName, Slug};
use crate::path::{Path, PathError};
use crate::shape::Shape;

/// How strictly to read a bundle.
///
/// The two differ over what only a later version could have written: an integer key this version
/// does not define, and a value it does not list in a vocabulary the specification owns — a shape,
/// a card `format`, a `binding`, a `device_kind`, an `origin` or a part's `kind`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Strictness {
    /// What a shipped decoder does: keep an unrecognised integer key or listed value and
    /// round-trip it unchanged, because the only thing it can be is a later version's.
    #[default]
    Decoder,
    /// What the schema does: reject an integer key or a listed value it does not know.
    ///
    /// A schema describes one version exactly and cannot state a rule about the next one, so
    /// this is the stricter reading and it is the one the conformance corpus tests. Do not ship
    /// a decoder in this mode; it will refuse bundles a later version writes.
    Schema,
}

/// The `device_kind` values this version lists.
pub(crate) const DEVICE_KINDS: [&str; 5] =
    ["console", "emulator", "cartridge-reader", "flashcart", "service"];

/// The card formats this version lists.
pub(crate) const CARD_FORMATS: [&str; 7] =
    ["ps1-mc", "ps2-mc", "n64-cpak", "gc-mc", "neogeo-mc", "vmu", "saturn-bup"];

/// The bindings this version lists, each with the keys of `bound_to` that name what it binds a
/// payload to.
pub(crate) const BINDINGS: [(&str, &[u64]); 4] =
    [("device", &[0]), ("account", &[1]), ("device-account", &[0, 1]), ("medium", &[2])];

/// Refuses, at [`Strictness::Schema`], a value a list the specification owns does not hold.
pub(crate) fn listed(
    strictness: Strictness,
    field: &'static str,
    value: &str,
    known: bool,
) -> Result<(), Error> {
    if strictness == Strictness::Schema && !known {
        return Err(Error::at(field, ErrorKind::UnknownValue { field, value: value.to_owned() }));
    }
    Ok(())
}

/// The keys of one map, split into the two namespaces the format defines.
///
/// Built from a whole map by [`split`](Fields::split), or a key at a time by
/// [`push`](Fields::push), which is how the [streaming reader](crate::stream) builds a part's
/// without ever holding its payload.
#[derive(Default, Clone)]
pub(crate) struct Fields {
    /// Integer keys, which belong to the specification.
    ints: BTreeMap<i64, CBOR>,
    /// Text keys, which belong to producers. Only the header, a part and `game` admit them.
    texts: Vec<(String, CBOR)>,
}

impl Fields {
    /// Splits a map, rejecting a key that is neither an integer nor text.
    pub(crate) fn split(map: &Map, path: &str) -> Result<Self, Error> {
        let mut fields = Fields::default();
        for (key, value) in map.iter() {
            fields.push(key, value.clone(), path)?;
        }
        Ok(fields)
    }

    /// Adds one key, rejecting a key that is neither an integer nor text.
    pub(crate) fn push(&mut self, key: &CBOR, value: CBOR, path: &str) -> Result<(), Error> {
        match key.as_case() {
            CBORCase::Unsigned(n) => {
                let n = i64::try_from(*n)
                    .map_err(|_| Error::at(path, ErrorKind::Type { expected: "an integer key" }))?;
                self.ints.insert(n, value);
            }
            CBORCase::Negative(n) => {
                // CBOR stores -1 - n, so the value is -(n + 1).
                let magnitude = i64::try_from(*n)
                    .map_err(|_| Error::at(path, ErrorKind::Type { expected: "an integer key" }))?;
                self.ints.insert(-1 - magnitude, value);
            }
            CBORCase::Text(text) => self.texts.push((text.clone(), value)),
            _ => {
                return Err(Error::at(path, ErrorKind::Type { expected: "an integer or text key" }));
            }
        }
        Ok(())
    }

    /// Takes one integer key out, leaving the rest to become `unknown`.
    pub(crate) fn take(&mut self, key: i64) -> Option<CBOR> {
        self.ints.remove(&key)
    }

    /// Takes every unsigned key from `first` up out, for a map whose keys from there on belong to
    /// someone else.
    pub(crate) fn take_from(&mut self, first: u64) -> BTreeMap<u64, CBOR> {
        let first = i64::try_from(first).unwrap_or(i64::MAX);
        self.ints
            .split_off(&first)
            .into_iter()
            .filter_map(|(key, value)| u64::try_from(key).ok().map(|key| (key, value)))
            .collect()
    }

    /// Whatever integer keys are left, which belong to a later minor version.
    pub(crate) fn unknown(self, path: &str, strictness: Strictness) -> Result<UnknownKeys, Error> {
        if strictness == Strictness::Schema
            && let Some((&key, _)) = self.ints.iter().next()
        {
            return Err(Error::at(path, ErrorKind::UnknownIntegerKey(key)));
        }
        Ok(self.ints)
    }

    /// The text keys as extensions, checking each is a well-formed reverse-DNS name.
    ///
    /// An extension key is a reverse-DNS name or it is nothing: without that there is no way to
    /// tell whose key it is, which is the one thing the namespace buys.
    pub(crate) fn extensions(&self, path: &str) -> Result<Extensions, Error> {
        let mut extensions = Extensions::new();
        for (key, value) in &self.texts {
            let name = ReverseDnsName::parse(key)
                .map_err(|e| Error::at(format!("{path}[{key:?}]"), ErrorKind::Name(e)))?;
            extensions.insert_cbor(name, value.clone());
        }
        Ok(extensions)
    }

    /// Rejects text keys, for the maps that do not admit extensions.
    pub(crate) fn no_extensions(&self, path: &str) -> Result<(), Error> {
        if let Some((key, _)) = self.texts.first() {
            return Err(Error::at(
                format!("{path}[{key:?}]"),
                ErrorKind::Type { expected: "only integer keys in this map" },
            ));
        }
        Ok(())
    }
}

// ---- reading CBOR ----------------------------------------------------------------------------

/// The deepest arrays, maps and tags may sit inside one another in a bundle's CBOR.
///
/// The specification sets no depth; this is the decoder's own limit. dcbor decodes by recursion
/// and sets none either, so without it a file of a couple of kilobytes, nothing but array heads,
/// overflows the stack: an abort, where every other malformed file is an error. A bundle's own
/// structure is a handful of levels — the tag, its envelope, the header, a map in it, an extension
/// value — and a nested bundle is a byte string that starts again from nothing, so this leaves an
/// extension's value a hundred levels and more to say whatever it says.
pub(crate) const MAX_NESTING: usize = 128;

/// Decodes `bytes` as deterministic CBOR, having first refused anything nested past
/// [`MAX_NESTING`].
pub(crate) fn decode_cbor(bytes: &[u8]) -> Result<CBOR, ErrorKind> {
    check_nesting(bytes)?;
    CBOR::try_from_data(bytes).map_err(|e| ErrorKind::Encoding(e.to_string()))
}

/// Walks the heads of the one CBOR value at the start of `bytes`, without recursing, and refuses
/// it if it nests deeper than [`MAX_NESTING`].
///
/// Depth is all this judges. Anything malformed — a truncated head, an indefinite length, a
/// reserved additional-information value — ends the walk and is left to dcbor, which refuses it at
/// that same point: it reads the value in the same order this does, so it never gets past it.
fn check_nesting(bytes: &[u8]) -> Result<(), ErrorKind> {
    // How many items each open array, map and tag has still to come, beneath one slot for the
    // value itself. The depth is how many are open past that slot.
    let mut open: Vec<u64> = vec![1];
    let mut at = 0usize;
    while let Some(remaining) = open.last_mut() {
        if *remaining == 0 {
            open.pop();
            continue;
        }
        *remaining -= 1;

        let Some(&initial) = bytes.get(at) else { return Ok(()) };
        at += 1;
        let width = match initial & 0x1F {
            0..=23 => 0,
            24 => 1,
            25 => 2,
            26 => 4,
            27 => 8,
            _ => return Ok(()),
        };
        let Some(head) = bytes.get(at..at + width) else { return Ok(()) };
        at += width;
        let argument = if width == 0 {
            u64::from(initial & 0x1F)
        } else {
            head.iter().fold(0u64, |value, &byte| (value << 8) | u64::from(byte))
        };

        let holds = match initial >> 5 {
            // Byte and text strings: skipped whole. A length past the end is truncation.
            2 | 3 => {
                match usize::try_from(argument).ok().and_then(|length| at.checked_add(length)) {
                    Some(end) if end <= bytes.len() => at = end,
                    _ => return Ok(()),
                }
                0
            }
            4 => argument,
            5 => argument.saturating_mul(2),
            6 => 1,
            _ => 0,
        };
        if holds > 0 {
            if open.len() > MAX_NESTING {
                return Err(ErrorKind::TooDeep { limit: MAX_NESTING });
            }
            open.push(holds);
        }
    }
    Ok(())
}

// ---- small readers ---------------------------------------------------------------------------

pub(crate) fn want_map<'a>(value: &'a CBOR, path: &str) -> Result<&'a Map, Error> {
    value.as_map().ok_or_else(|| Error::at(path, ErrorKind::Type { expected: "a map" }))
}

pub(crate) fn want_text(value: &CBOR, path: &str) -> Result<String, Error> {
    value
        .as_text()
        .map(ToOwned::to_owned)
        .ok_or_else(|| Error::at(path, ErrorKind::Type { expected: "a text string" }))
}

pub(crate) fn want_bytes(value: &CBOR, path: &str) -> Result<Vec<u8>, Error> {
    value
        .as_byte_string()
        .map(<[u8]>::to_vec)
        .ok_or_else(|| Error::at(path, ErrorKind::Type { expected: "a byte string" }))
}

/// An optional text string, which is absent rather than empty.
pub(crate) fn want_filled_text(value: &CBOR, path: &str) -> Result<String, Error> {
    let text = want_text(value, path)?;
    if text.is_empty() {
        return Err(Error::at(path, ErrorKind::EmptyContainer));
    }
    Ok(text)
}

/// An optional byte string, which is absent rather than empty.
pub(crate) fn want_filled_bytes(value: &CBOR, path: &str) -> Result<Vec<u8>, Error> {
    let bytes = want_bytes(value, path)?;
    if bytes.is_empty() {
        return Err(Error::at(path, ErrorKind::EmptyContainer));
    }
    Ok(bytes)
}

pub(crate) fn want_uint(value: &CBOR, path: &str) -> Result<u64, Error> {
    match value.as_case() {
        CBORCase::Unsigned(n) => Ok(*n),
        _ => Err(Error::at(path, ErrorKind::Type { expected: "an unsigned integer" })),
    }
}

/// Reads a ratio: `[width, height]`, both above zero and sharing no factor.
fn want_aspect(value: &CBOR, path: &str) -> Result<Aspect, Error> {
    let shape = || Error::at(path, ErrorKind::Type { expected: "`[width, height]`, each above zero" });
    let items = value.as_array().ok_or_else(shape)?;
    let [width, height] = items else { return Err(shape()) };
    let (width, height) = (want_uint(width, path)?, want_uint(height, path)?);
    if width == 0 || height == 0 {
        return Err(shape());
    }
    Aspect::exactly(width, height)
        .ok_or_else(|| Error::at(path, ErrorKind::AspectNotInLowestTerms { width, height }))
}

impl Aspect {
    /// Writes the ratio as `[width, height]`.
    #[must_use]
    pub fn to_cbor(self) -> CBOR {
        vec![CBOR::from(self.width()), CBOR::from(self.height())].into()
    }
}

pub(crate) fn want_slug(value: &CBOR, path: &str) -> Result<Slug, Error> {
    let text = want_text(value, path)?;
    Slug::parse(&text).map_err(|e| Error::at(path, ErrorKind::Name(e)))
}

pub(crate) fn want_name(value: &CBOR, path: &str) -> Result<Name, Error> {
    let text = want_text(value, path)?;
    Name::parse(&text).map_err(|e| Error::at(path, ErrorKind::Name(e)))
}

/// Reads an epoch field: CBOR tag 1 over a whole number of seconds.
///
/// Tag 1 also admits a float, which this format forbids. Left open, one instant would have two
/// conforming encodings and the content hash would depend on which a producer picked.
pub(crate) fn want_epoch(value: &CBOR, path: &str) -> Result<i64, Error> {
    let CBORCase::Tagged(tag, inner) = value.as_case() else {
        return Err(Error::at(path, ErrorKind::Type { expected: "CBOR tag 1 over whole seconds" }));
    };
    if tag.value() != 1 {
        return Err(Error::at(path, ErrorKind::Type { expected: "CBOR tag 1 over whole seconds" }));
    }
    match inner.as_case() {
        CBORCase::Unsigned(n) => {
            i64::try_from(*n).map_err(|_| Error::at(path, ErrorKind::Type { expected: "seconds in range" }))
        }
        CBORCase::Negative(n) => i64::try_from(*n)
            .map(|magnitude| -1 - magnitude)
            .map_err(|_| Error::at(path, ErrorKind::Type { expected: "seconds in range" })),
        CBORCase::Simple(Simple::Float(_)) => Err(Error::at(path, ErrorKind::FloatEpoch)),
        _ => Err(Error::at(path, ErrorKind::Type { expected: "whole seconds" })),
    }
}

/// Reads a hash value: a raw digest under a tag naming its algorithm.
pub(crate) fn want_hash(value: &CBOR, path: &str) -> Result<HashValue, Error> {
    let CBORCase::Tagged(tag, inner) = value.as_case() else {
        return Err(Error::at(path, ErrorKind::Type { expected: "a tagged digest" }));
    };
    let digest = want_bytes(inner, path)?;
    HashValue::from_tagged(tag.value(), digest).map_err(|e| Error::at(path, ErrorKind::Hash(e)))
}

/// Reads a part's `sha256`, where only that one tag is legal.
///
/// The tag is there so a generic CBOR tool can name the digest without knowing this format, and
/// pinning the algorithm is what gives identity and dedup one answer rather than a choice.
pub(crate) fn want_sha256(value: &CBOR, path: &str) -> Result<HashValue, Error> {
    let hash = want_hash(value, path)?;
    if hash.algorithm() != HashAlgorithm::Sha256 {
        return Err(Error::at(path, ErrorKind::Type { expected: "a sha256 digest under tag 18540" }));
    }
    Ok(hash)
}

// ---- decoding --------------------------------------------------------------------------------

impl Bundle {
    /// Reads a bundle from the bytes of a `.1saves` file.
    ///
    /// This is the lenient reading a shipped decoder wants: an integer key from a later minor
    /// version is kept and round-tripped rather than refused. Everything else the specification
    /// forbids is an error.
    pub fn from_slice(bytes: &[u8]) -> Result<Self, Error> {
        Bundle::from_slice_with(bytes, Strictness::Decoder)
    }

    /// Reads a bundle at a chosen [`Strictness`].
    pub fn from_slice_with(bytes: &[u8], strictness: Strictness) -> Result<Self, Error> {
        let cbor = decode_cbor(bytes).map_err(|kind| Error::at("", kind))?;
        let bundle = Bundle::from_cbor(&cbor, strictness)?;
        bundle.validate()?;
        Ok(bundle)
    }

    /// Reads a bundle out of an already-decoded CBOR value, without validating it.
    pub fn from_cbor(cbor: &CBOR, strictness: Strictness) -> Result<Self, Error> {
        let CBORCase::Tagged(tag, envelope) = cbor.as_case() else {
            return Err(Error::at("", ErrorKind::NotABundle { found: None }));
        };
        if tag.value() != crate::BUNDLE_TAG {
            return Err(Error::at("", ErrorKind::NotABundle { found: Some(tag.value()) }));
        }
        let items =
            envelope.as_array().ok_or_else(|| Error::at("", ErrorKind::Type { expected: ENVELOPE }))?;
        let [header, parts, later @ ..] = items else {
            return Err(Error::at("", ErrorKind::Type { expected: ENVELOPE }));
        };

        let header = decode_header(header, strictness)?;
        let parts = decode_parts(parts, strictness)?;
        let mut bundle = Bundle::new(header, parts);
        for (index, element) in later.iter().enumerate() {
            let index = index + 2;
            let last = index == items.len() - 1;
            if index == ARCHIVE {
                bundle.archive = decode_archive_element(element, last, strictness)?;
            } else {
                bundle.unknown.push(decode_later_element(element, index, last, strictness)?);
            }
        }
        Ok(bundle)
    }
}

/// What the top-level array is, as an error names it.
pub(crate) const ENVELOPE: &str = "an array of the header, the parts, and any elements after them";

/// Where the archive map sits in the top-level array.
pub(crate) const ARCHIVE: usize = 2;

/// Reads the third element of the top-level array: the archive map, or `null` where the bundle has
/// none and carries an element after it.
pub(crate) fn decode_archive_element(
    element: &CBOR,
    last: bool,
    strictness: Strictness,
) -> Result<Option<crate::archive::Archive>, Error> {
    if element.is_null() {
        // An element left out at the end is not written, so `null` is only ever a place kept.
        return if last { Err(Error::at("", ErrorKind::EndsInNull)) } else { Ok(None) };
    }
    decode_archive(element, strictness).map(Some)
}

/// Reads an element past the archive map, which only a later version can have added: kept as it
/// came by a decoder, and refused by the schema.
pub(crate) fn decode_later_element(
    element: &CBOR,
    index: usize,
    last: bool,
    strictness: Strictness,
) -> Result<CBOR, Error> {
    if last && element.is_null() {
        return Err(Error::at("", ErrorKind::EndsInNull));
    }
    if strictness == Strictness::Schema {
        return Err(Error::at("", ErrorKind::UnknownElement(index)));
    }
    Ok(element.clone())
}

pub(crate) fn decode_header(value: &CBOR, strictness: Strictness) -> Result<Header, Error> {
    let map = want_map(value, "header")?;
    let mut fields = Fields::split(map, "header")?;
    let extensions = fields.extensions("header")?;

    // Key 0 is required, and a slug this version does not define is a later version's shape
    // rather than a malformed bundle: it parses, round-trips, and is declined at the point of use.
    let shape = fields
        .take(0)
        .ok_or_else(|| Error::at("header", ErrorKind::MissingKey("shape")))
        .and_then(|v| want_slug(&v, "header.shape"))
        .map(Shape::from_slug)?;
    // The schema pins the six shapes this version defines, so validating against it says "this
    // is a conforming 0.6 bundle" rather than "some decoder can read this". A decoder is looser
    // on purpose, and declines at the point of use instead.
    if strictness == Strictness::Schema
        && let Shape::Unknown(slug) = &shape
    {
        return Err(Error::at("header", ErrorKind::UnknownShape(slug.as_str().to_owned())));
    }
    let system = fields.take(1).map(|v| want_slug(&v, "header.system")).transpose()?;
    let game = fields.take(2).map(|v| decode_game(&v, "header.game", strictness)).transpose()?;
    let source = fields.take(3).map(|v| decode_source(&v, "header.source", strictness)).transpose()?;
    let card = fields.take(4).map(|v| decode_card(&v, "header.card", strictness)).transpose()?;
    let description = fields.take(5).map(|v| want_filled_text(&v, "header.description")).transpose()?;
    let bundled_at = fields.take(6).map(|v| want_epoch(&v, "header.bundled_at")).transpose()?;
    let taken_at = fields.take(7).map(|v| want_epoch(&v, "header.taken_at")).transpose()?;
    let taken_with =
        fields.take(8).map(|v| decode_taken_with(&v, "header.taken_with", strictness)).transpose()?;
    let origin = fields.take(9).map(|v| want_slug(&v, "header.origin").map(Origin::from_slug)).transpose()?;
    if let Some(origin) = &origin {
        listed(strictness, "origin", origin.as_str(), !matches!(origin, Origin::Unknown(_)))?;
    }

    // Which keys each shape admits is checked by `validate`, which a bundle built rather than read
    // goes through as well, so a contradiction is refused on the way out as on the way in.
    Ok(Header {
        shape,
        bundled_at,
        system,
        game,
        source,
        card,
        description,
        taken_at,
        taken_with,
        origin,
        extensions,
        unknown: fields.unknown("header", strictness)?,
    })
}

/// Reads an entry of `taken_with`, where null says the producer does not know the value.
fn recorded<T>(
    value: &CBOR,
    path: &str,
    read: impl FnOnce(&CBOR, &str) -> Result<T, Error>,
) -> Result<Recorded<T>, Error> {
    if value.is_null() { Ok(Recorded::Unknown) } else { read(value, path).map(Recorded::Known) }
}

fn decode_taken_with(value: &CBOR, path: &str, strictness: Strictness) -> Result<TakenWith, Error> {
    let map = want_map(value, path)?;
    let mut fields = Fields::split(map, path)?;
    let extensions = fields.extensions(path)?;

    // Each entry takes only its own values, so that one setting has one spelling.
    let byte_order = fields
        .take(0)
        .map(|v| {
            recorded(&v, &format!("{path}.byte_order"), |v, path| match want_text(v, path)?.as_str() {
                "little" => Ok(ByteOrder::Little),
                "big" => Ok(ByteOrder::Big),
                _ => Err(Error::at(path, ErrorKind::Type { expected: r#""little" or "big""# })),
            })
        })
        .transpose()?;
    let word_size = fields
        .take(1)
        .map(|v| {
            recorded(&v, &format!("{path}.word_size"), |v, path| match want_uint(v, path)? {
                32 => Ok(WordSize::Bits32),
                64 => Ok(WordSize::Bits64),
                _ => Err(Error::at(path, ErrorKind::Type { expected: "32 or 64" })),
            })
        })
        .transpose()?;
    let firmware = fields
        .take(2)
        .map(|v| recorded(&v, &format!("{path}.firmware"), |v, path| decode_firmware(v, path, strictness)))
        .transpose()?;
    let language =
        fields.take(3).map(|v| recorded(&v, &format!("{path}.language"), want_text)).transpose()?;
    let options =
        fields.take(4).map(|v| recorded(&v, &format!("{path}.options"), decode_options)).transpose()?;
    let format_version =
        fields.take(5).map(|v| recorded(&v, &format!("{path}.format_version"), want_uint)).transpose()?;

    Ok(TakenWith {
        byte_order,
        word_size,
        firmware,
        language,
        options,
        format_version,
        extensions,
        unknown: fields.unknown(path, strictness)?,
    })
}

/// Reads the files a machine booted: each by the path the core loads it from, and its hash values.
///
/// Their order is `validate`'s to check, as `rom_hashes`' is.
fn decode_firmware(value: &CBOR, path: &str, strictness: Strictness) -> Result<Vec<FirmwareFile>, Error> {
    let items = value.as_array().ok_or_else(|| Error::at(path, ErrorKind::Type { expected: "an array" }))?;
    let mut firmware = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let at = format!("{path}[{index}]");
        let mut fields = Fields::split(want_map(item, &at)?, &at)?;
        fields.no_extensions(&at)?;
        let file = fields
            .take(0)
            .ok_or_else(|| Error::at(&at, ErrorKind::MissingKey("path")))
            .and_then(|v| want_path(&v, &format!("{at}.path"), PathError::Empty.into()))?;
        let hashes = fields
            .take(1)
            .ok_or_else(|| Error::at(&at, ErrorKind::MissingKey("hashes")))
            .and_then(|v| want_hashes(&v, &format!("{at}.hashes")))?;
        firmware.push(FirmwareFile { path: file, hashes, unknown: fields.unknown(&at, strictness)? });
    }
    Ok(firmware)
}

/// Reads a core's options, text to text.
fn decode_options(value: &CBOR, path: &str) -> Result<BTreeMap<String, String>, Error> {
    let mut options = BTreeMap::new();
    for (key, option) in want_map(value, path)?.iter() {
        let name = want_text(key, path)?;
        let option = want_text(option, &format!("{path}[{name:?}]"))?;
        options.insert(name, option);
    }
    Ok(options)
}

fn decode_game(value: &CBOR, path: &str, strictness: Strictness) -> Result<Game, Error> {
    let map = want_map(value, path)?;
    let mut fields = Fields::split(map, path)?;
    let extensions = fields.extensions(path)?;

    let game_id = fields
        .take(0)
        .map(|v| want_catalog_ids(&v, &format!("{path}.game_id")))
        .transpose()?
        .unwrap_or_default();

    let mut rom_hashes = Vec::new();
    if let Some(hashes) = fields.take(1) {
        let path = format!("{path}.rom_hashes");
        let items =
            hashes.as_array().ok_or_else(|| Error::at(&path, ErrorKind::Type { expected: "an array" }))?;
        if items.is_empty() {
            return Err(Error::at(&path, ErrorKind::EmptyContainer));
        }
        for (index, item) in items.iter().enumerate() {
            rom_hashes.push(want_hash(item, &format!("{path}[{index}]"))?);
        }
    }

    let rom_filename =
        fields.take(2).map(|v| want_filled_text(&v, &format!("{path}.rom_filename"))).transpose()?;
    let serial = fields.take(3).map(|v| want_filled_text(&v, &format!("{path}.serial"))).transpose()?;
    let title = fields.take(4).map(|v| want_filled_text(&v, &format!("{path}.title"))).transpose()?;
    let system = fields.take(5).map(|v| want_slug(&v, &format!("{path}.system"))).transpose()?;
    let medium =
        fields.take(6).map(|v| decode_medium(&v, &format!("{path}.medium"), strictness)).transpose()?;

    let game = Game {
        game_id,
        rom_hashes,
        rom_filename,
        serial,
        title,
        system,
        medium,
        extensions,
        unknown: fields.unknown(path, strictness)?,
    };
    // An optional container has exactly one encoding of empty, and that is not being there.
    if game.is_empty() {
        return Err(Error::at(path, ErrorKind::EmptyContainer));
    }
    Ok(game)
}

/// Reads what a game's medium is: its kind, the memory it keeps a save in and its clock, which this
/// version defines, and the kind's own keys from 8 up, kept as they came.
fn decode_medium(value: &CBOR, path: &str, strictness: Strictness) -> Result<Medium, Error> {
    let map = want_map(value, path)?;
    let mut fields = Fields::split(map, path)?;
    let extensions = fields.extensions(path)?;

    let kind = fields
        .take(0)
        .ok_or_else(|| Error::at(path, ErrorKind::MissingKey("kind")))
        .and_then(|v| want_slug(&v, &format!("{path}.kind")))?;
    let save = fields
        .take(1)
        .map(|v| {
            let at = format!("{path}.save");
            // Empty says the medium keeps no save, which is not what leaving the key out says.
            let items =
                v.as_array().ok_or_else(|| Error::at(&at, ErrorKind::Type { expected: "an array" }))?;
            items
                .iter()
                .enumerate()
                .map(|(index, item)| decode_memory(item, &format!("{at}[{index}]"), strictness))
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()?;
    let clock = fields.take(2).map(|v| want_slug(&v, &format!("{path}.clock"))).transpose()?;
    // The kind's keys are its page's to define, so this version keeps them whatever they hold.
    let kind_keys = fields.take_from(Medium::FIRST_KIND_KEY);

    Ok(Medium { kind, save, clock, kind_keys, extensions, unknown: fields.unknown(path, strictness)? })
}

/// Reads one chip a medium keeps a save in.
fn decode_memory(value: &CBOR, path: &str, strictness: Strictness) -> Result<Memory, Error> {
    let map = want_map(value, path)?;
    let mut fields = Fields::split(map, path)?;
    fields.no_extensions(path)?;

    let memory_type = fields
        .take(0)
        .ok_or_else(|| Error::at(path, ErrorKind::MissingKey("type")))
        .and_then(|v| want_slug(&v, &format!("{path}.type")))
        .map(MemoryType::from_slug)?;
    listed(strictness, "type", memory_type.as_str(), memory_type.is_known())?;
    let size = fields
        .take(1)
        .ok_or_else(|| Error::at(path, ErrorKind::MissingKey("size")))
        .and_then(|v| want_uint(&v, &format!("{path}.size")))?;
    if size == 0 {
        return Err(Error::at(
            format!("{path}.size"),
            ErrorKind::Type { expected: "a size of one byte or more" },
        ));
    }
    let part = fields.take(2).map(|v| want_filled_text(&v, &format!("{path}.part"))).transpose()?;
    // A width is 4, 8 or 16 bits, which a consumer reads the payload by, so any other is
    // malformed rather than a later version's.
    let width = fields
        .take(3)
        .map(|v| {
            let at = format!("{path}.width");
            want_uint(&v, &at)
                .ok()
                .and_then(|width| u8::try_from(width).ok())
                .filter(|width| Memory::WIDTHS.contains(width))
                .ok_or_else(|| Error::at(at, ErrorKind::Type { expected: "4, 8 or 16" }))
        })
        .transpose()?;
    let name = fields.take(4).map(|v| want_filled_text(&v, &format!("{path}.name"))).transpose()?;

    Ok(Memory { memory_type, size, part, width, name, unknown: fields.unknown(path, strictness)? })
}

fn decode_source(value: &CBOR, path: &str, strictness: Strictness) -> Result<Source, Error> {
    let map = want_map(value, path)?;
    let mut fields = Fields::split(map, path)?;
    fields.no_extensions(path)?;

    let text = |fields: &mut Fields, key: i64, name: &str| {
        fields.take(key).map(|v| want_filled_text(&v, &format!("{path}.{name}"))).transpose()
    };
    let device_kind = fields.take(0).map(|v| want_slug(&v, &format!("{path}.device_kind"))).transpose()?;
    if let Some(kind) = &device_kind {
        listed(strictness, "device_kind", kind.as_str(), DEVICE_KINDS.contains(&kind.as_str()))?;
    }
    let fingerprint = text(&mut fields, 1, "fingerprint")?;
    let app = fields.take(2).map(|v| want_name(&v, &format!("{path}.app"))).transpose()?;
    let app_version = text(&mut fields, 3, "app_version")?;
    let core = fields.take(4).map(|v| want_name(&v, &format!("{path}.core"))).transpose()?;
    let core_version = text(&mut fields, 5, "core_version")?;
    let platform = fields.take(6).map(|v| want_name(&v, &format!("{path}.platform"))).transpose()?;
    let platform_version = text(&mut fields, 7, "platform_version")?;
    let utc_offset =
        fields.take(8).map(|v| want_utc_offset(&v, &format!("{path}.utc_offset"))).transpose()?;

    let source = Source {
        device_kind,
        fingerprint,
        app,
        app_version,
        core,
        core_version,
        platform,
        platform_version,
        utc_offset,
        unknown: fields.unknown(path, strictness)?,
    };
    // An optional map has one encoding of empty, and that is not being there.
    if source.is_empty() {
        return Err(Error::at(path, ErrorKind::EmptyContainer));
    }
    Ok(source)
}

/// Reads a UTC offset: whole seconds east of UTC, within the span real zones occupy.
fn want_utc_offset(value: &CBOR, path: &str) -> Result<i32, Error> {
    let seconds = match value.as_case() {
        CBORCase::Unsigned(n) => i64::try_from(*n).ok(),
        CBORCase::Negative(n) => i64::try_from(*n).ok().map(|n| -1 - n),
        _ => return Err(Error::at(path, ErrorKind::Type { expected: "an integer" })),
    };
    // Zero is UTC, which is what leaving the key out says.
    if seconds == Some(0) {
        return Err(Error::at(path, ErrorKind::DefaultSpelledOut("UTC")));
    }
    seconds
        .filter(|seconds| Source::UTC_OFFSETS.contains(seconds))
        .and_then(|seconds| i32::try_from(seconds).ok())
        .ok_or_else(|| Error::at(path, ErrorKind::Type { expected: "seconds east of UTC, -43200 to 50400" }))
}

fn decode_card(value: &CBOR, path: &str, strictness: Strictness) -> Result<Card, Error> {
    let map = want_map(value, path)?;
    let mut fields = Fields::split(map, path)?;
    fields.no_extensions(path)?;

    let format = fields
        .take(0)
        .ok_or_else(|| Error::at(path, ErrorKind::MissingKey("format")))
        .and_then(|v| want_slug(&v, &format!("{path}.format")))?;
    listed(strictness, "format", format.as_str(), CARD_FORMATS.contains(&format.as_str()))?;
    let capacity = fields
        .take(1)
        .ok_or_else(|| Error::at(path, ErrorKind::MissingKey("capacity")))
        .and_then(|v| want_uint(&v, &format!("{path}.capacity")))?;
    let system_area =
        fields.take(2).map(|v| want_filled_bytes(&v, &format!("{path}.system_area"))).transpose()?;

    Ok(Card { format, capacity, system_area, unknown: fields.unknown(path, strictness)? })
}

fn decode_parts(value: &CBOR, strictness: Strictness) -> Result<Vec<Part>, Error> {
    let items =
        value.as_array().ok_or_else(|| Error::at("parts", ErrorKind::Type { expected: "an array" }))?;
    // A bundle holding no part carries nothing, and absence is not available for `parts`.
    if items.is_empty() {
        return Err(Error::at("parts", ErrorKind::EmptyContainer));
    }
    items
        .iter()
        .enumerate()
        .map(|(index, item)| decode_part(item, &format!("parts[{index}]"), strictness))
        .collect()
}

fn decode_part(value: &CBOR, path: &str, strictness: Strictness) -> Result<Part, Error> {
    let map = want_map(value, path)?;
    decode_part_fields(Fields::split(map, path)?, path, strictness)
}

/// Reads a part out of its keys, the payload's among them.
pub(crate) fn decode_part_fields(
    mut fields: Fields,
    path: &str,
    strictness: Strictness,
) -> Result<Part, Error> {
    let extensions = fields.extensions(path)?;
    let mut part = decode_part_keys(&mut fields, path, strictness)?;

    let payload_value = fields.take(-1).ok_or_else(|| Error::at(path, ErrorKind::MissingKey("payload")))?;
    part.payload = want_bytes(&payload_value, &format!("{path}.payload"))?;
    part.extensions = extensions;
    part.unknown = fields.unknown(path, strictness)?;
    Ok(part)
}

/// Takes the unsigned keys out of a part's map: everything but its payload, its extension keys and
/// any later version's negative key.
///
/// The part comes back with its payload empty and its extensions and unknown keys not yet read.
///
/// Every one of them sorts ahead of the payload at `-1`, so this is everything a part says before
/// its bytes, which is the point at which a [streaming reader](crate::stream) has to judge it.
pub(crate) fn decode_part_keys(
    fields: &mut Fields,
    path: &str,
    strictness: Strictness,
) -> Result<Part, Error> {
    let id = fields
        .take(0)
        .ok_or_else(|| Error::at(path, ErrorKind::MissingKey("id")))
        .and_then(|v| want_uint(&v, &format!("{path}.id")))?;

    let kind = match fields.take(1) {
        None => PartKind::Save,
        Some(v) => {
            let name = want_name(&v, &format!("{path}.kind"))?;
            // `kind` absent means `save`, so writing it out is a second spelling of one part.
            if name.as_str() == "save" {
                return Err(Error::at(format!("{path}.kind"), ErrorKind::DefaultSpelledOut("save")));
            }
            let kind = PartKind::from_name(name);
            // A minted kind is a reverse-DNS name, which no list holds; a slug is the spec's, and
            // one this version does not list is a later version's.
            if let PartKind::Other(name @ Name::Slug(_)) = &kind {
                listed(strictness, "kind", name.as_str(), false)?;
            }
            kind
        }
    };

    let role = match fields.take(2) {
        None => None,
        Some(v) => {
            let slug = want_slug(&v, &format!("{path}.role"))?;
            if slug.as_str() == "primary" {
                return Err(Error::at(format!("{path}.role"), ErrorKind::DefaultSpelledOut("primary")));
            }
            Some(slug)
        }
    };

    // No path at all is how a part says it has none, so a path of no segments spells that out.
    let path_field = fields
        .take(3)
        .map(|v| want_path(&v, &format!("{path}.path"), ErrorKind::DefaultSpelledOut("no path")))
        .transpose()?;

    let slot = fields.take(4).map(|v| want_uint(&v, &format!("{path}.slot"))).transpose()?;
    let dirent = fields.take(5).map(|v| want_filled_bytes(&v, &format!("{path}.dirent"))).transpose()?;
    let content_type =
        fields.take(6).map(|v| want_filled_text(&v, &format!("{path}.content_type"))).transpose()?;

    // `encoding` and `size` went with compression, and a retired key is never free again: unlike
    // an integer key nobody has assigned yet, neither can be a later version's.
    for retired in [7, 8] {
        if fields.take(retired).is_some() {
            return Err(Error::at(path, ErrorKind::RetiredKey(retired)));
        }
    }

    let sha256 = fields
        .take(9)
        .ok_or_else(|| Error::at(path, ErrorKind::MissingKey("sha256")))
        .and_then(|v| want_sha256(&v, &format!("{path}.sha256")))?;

    let source =
        fields.take(10).map(|v| decode_source(&v, &format!("{path}.source"), strictness)).transpose()?;
    let game = fields.take(11).map(|v| decode_game(&v, &format!("{path}.game"), strictness)).transpose()?;
    let system = fields.take(12).map(|v| want_slug(&v, &format!("{path}.system"))).transpose()?;
    let binding = fields.take(13).map(|v| want_slug(&v, &format!("{path}.binding"))).transpose()?;
    if let Some(binding) = &binding {
        let known = BINDINGS.iter().any(|(name, _)| *name == binding.as_str());
        listed(strictness, "binding", binding.as_str(), known)?;
    }
    let bound_to =
        fields.take(14).map(|v| decode_bound_to(&v, &format!("{path}.bound_to"), strictness)).transpose()?;
    let aspect = fields.take(15).map(|v| want_aspect(&v, &format!("{path}.aspect"))).transpose()?;
    let filename = fields
        .take(16)
        .map(|v| want_path(&v, &format!("{path}.filename"), ErrorKind::DefaultSpelledOut("no filename")))
        .transpose()?;
    let offset = fields.take(17).map(|v| want_uint(&v, &format!("{path}.offset"))).transpose()?;
    let address = fields.take(18).map(|v| want_uint(&v, &format!("{path}.address"))).transpose()?;
    let requested = fields.take(19).map(|v| want_uint(&v, &format!("{path}.requested"))).transpose()?;

    Ok(Part {
        id,
        kind,
        role,
        path: path_field,
        slot,
        dirent,
        content_type,
        sha256,
        source,
        game,
        system,
        binding,
        bound_to,
        aspect,
        filename,
        offset,
        address,
        requested,
        payload: Vec::new(),
        extensions: Extensions::new(),
        unknown: UnknownKeys::new(),
    })
}

/// Reads `bound_to`: the identifiers a bound payload is bound to, each a byte string.
///
/// Which of them a part may carry follows from its `binding`, which [`validate`](Bundle::validate)
/// holds it to, so a bundle a caller built is held to it too.
fn decode_bound_to(value: &CBOR, path: &str, strictness: Strictness) -> Result<BoundTo, Error> {
    let map = want_map(value, path)?;
    let mut fields = Fields::split(map, path)?;
    fields.no_extensions(path)?;
    let mut id = |key: i64, name: &str| {
        fields.take(key).map(|v| want_filled_bytes(&v, &format!("{path}.{name}"))).transpose()
    };
    let device = id(0, "device")?;
    let account = id(1, "account")?;
    let medium = id(2, "medium")?;
    let bound_to = BoundTo { device, account, medium, unknown: fields.unknown(path, strictness)? };
    if bound_to.is_empty() {
        return Err(Error::at(path, ErrorKind::EmptyContainer));
    }
    Ok(bound_to)
}

/// Reads a path: a list of text segments, each a name a filesystem holds as one.
///
/// A path of no segments is refused with `empty`, which is [`DefaultSpelledOut`] where leaving the
/// key out is how a part says it has no path, and [`Path`] wherever a path is required.
///
/// [`DefaultSpelledOut`]: ErrorKind::DefaultSpelledOut
/// [`Path`]: ErrorKind::Path
pub(crate) fn want_path(value: &CBOR, path: &str, empty: ErrorKind) -> Result<Path, Error> {
    let items = value.as_array().ok_or_else(|| {
        Error::at(path, ErrorKind::Type { expected: "a path, as an array of text segments" })
    })?;
    if items.is_empty() {
        return Err(Error::at(path, empty));
    }
    let segments = items
        .iter()
        .enumerate()
        .map(|(index, item)| want_text(item, &format!("{path}[{index}]")))
        .collect::<Result<Vec<_>, _>>()?;
    Path::new(segments).map_err(|e| Error::at(path, ErrorKind::Path(e)))
}

/// Writes a path as its list of segments.
pub(crate) fn path_cbor(path: &Path) -> CBOR {
    path.segments().iter().map(|segment| CBOR::from(segment.as_str())).collect::<Vec<_>>().into()
}

/// Reads one entry's ids in the catalogs that hold it: a catalog's reverse-DNS name to an unsigned
/// integer or a text string, never empty.
pub(crate) fn want_catalog_ids(
    value: &CBOR,
    path: &str,
) -> Result<BTreeMap<ReverseDnsName, CatalogId>, Error> {
    let mut ids = BTreeMap::new();
    // A catalog's name is minted exactly as an extension key is, so it is checked the same way.
    for (key, id) in want_map(value, path)?.iter() {
        let text = want_text(key, path)?;
        let at = format!("{path}[{text:?}]");
        let name = ReverseDnsName::parse(&text).map_err(|e| Error::at(&at, ErrorKind::Name(e)))?;
        let id = match id.as_case() {
            CBORCase::Unsigned(n) => CatalogId::Uint(*n),
            CBORCase::Text(t) if t.is_empty() => return Err(Error::at(at, ErrorKind::EmptyContainer)),
            CBORCase::Text(t) => CatalogId::Text(t.clone()),
            _ => {
                return Err(Error::at(
                    at,
                    ErrorKind::Type { expected: "an unsigned integer or a text string" },
                ));
            }
        };
        ids.insert(name, id);
    }
    if ids.is_empty() {
        return Err(Error::at(path, ErrorKind::EmptyContainer));
    }
    Ok(ids)
}

/// Writes one entry's ids in the catalogs that hold it.
pub(crate) fn catalog_ids_cbor(ids: &BTreeMap<ReverseDnsName, CatalogId>) -> CBOR {
    let mut map = Map::new();
    for (catalog, id) in ids {
        match id {
            CatalogId::Uint(n) => map.insert(catalog.as_str(), *n),
            CatalogId::Text(t) => map.insert(catalog.as_str(), t.as_str()),
        }
    }
    map.into()
}

/// Reads one file's hash values: a list that is never empty. Their order is `validate`'s.
pub(crate) fn want_hashes(value: &CBOR, path: &str) -> Result<Vec<HashValue>, Error> {
    let items = value.as_array().ok_or_else(|| Error::at(path, ErrorKind::Type { expected: "an array" }))?;
    if items.is_empty() {
        return Err(Error::at(path, ErrorKind::EmptyContainer));
    }
    items.iter().enumerate().map(|(index, item)| want_hash(item, &format!("{path}[{index}]"))).collect()
}

/// Reads a list that is never empty, each item by `read`.
pub(crate) fn want_list<T>(
    value: &CBOR,
    path: &str,
    mut read: impl FnMut(&CBOR, &str) -> Result<T, Error>,
) -> Result<Vec<T>, Error> {
    let items = value.as_array().ok_or_else(|| Error::at(path, ErrorKind::Type { expected: "an array" }))?;
    if items.is_empty() {
        return Err(Error::at(path, ErrorKind::EmptyContainer));
    }
    items.iter().enumerate().map(|(index, item)| read(item, &format!("{path}[{index}]"))).collect()
}

// ---- encoding --------------------------------------------------------------------------------

impl Bundle {
    /// Writes the bundle as the bytes of a `.1saves` file.
    ///
    /// The bundle is validated first, so this cannot produce a file that
    /// [`from_slice`](Bundle::from_slice) would refuse.
    pub fn to_vec(&self) -> Result<Vec<u8>, Error> {
        self.validate()?;
        Ok(self.to_cbor().to_cbor_data())
    }

    /// Writes the bundle as a CBOR value, without validating it.
    ///
    /// An element left out at the end of the top-level array is not written, and one left out
    /// before an element the bundle carries is `null`: a bundle with no archive and nothing after
    /// it is two elements.
    #[must_use]
    pub fn to_cbor(&self) -> CBOR {
        let mut elements = vec![self.header.to_cbor(), encode_parts(&self.parts)];
        if self.archive.is_some() || !self.unknown.is_empty() {
            elements.push(self.archive.as_ref().map_or_else(CBOR::null, crate::archive::Archive::to_cbor));
        }
        elements.extend(self.unknown.iter().cloned());
        let envelope: CBOR = elements.into();
        CBORCase::Tagged(Tag::new(crate::BUNDLE_TAG, "1sav"), envelope).into()
    }
}

/// Adds the integer keys a later minor version wrote, and the producer's own text keys.
///
/// Round-tripping these unchanged is the whole of what makes the format extensible: never drop
/// one just because you do not recognise it.
pub(crate) fn finish(mut map: Map, unknown: &UnknownKeys, extensions: &Extensions) -> CBOR {
    for (&key, value) in unknown {
        map.insert(key, value.clone());
    }
    for (name, value) in extensions.iter() {
        map.insert(name.as_str(), value);
    }
    map.into()
}

pub(crate) fn epoch_cbor(seconds: i64) -> CBOR {
    CBORCase::Tagged(Tag::new(1u64, "epoch"), seconds.into()).into()
}

pub(crate) fn hash_cbor(hash: &HashValue) -> CBOR {
    CBORCase::Tagged(Tag::new(hash.tag(), hash.algorithm().name()), CBOR::to_byte_string(hash.digest()))
        .into()
}

impl Header {
    /// Writes the header as a CBOR map.
    #[must_use]
    pub fn to_cbor(&self) -> CBOR {
        let mut map = Map::new();
        map.insert(0u64, self.shape.as_str());
        if let Some(bundled_at) = self.bundled_at {
            map.insert(6u64, epoch_cbor(bundled_at));
        }
        if let Some(taken_at) = self.taken_at {
            map.insert(7u64, epoch_cbor(taken_at));
        }
        if let Some(taken_with) = &self.taken_with {
            map.insert(8u64, taken_with.to_cbor());
        }
        if let Some(origin) = &self.origin {
            map.insert(9u64, origin.as_str());
        }
        if let Some(system) = &self.system {
            map.insert(1u64, system.as_str());
        }
        if let Some(game) = &self.game {
            map.insert(2u64, game.to_cbor());
        }
        if let Some(source) = &self.source {
            map.insert(3u64, source.to_cbor());
        }
        if let Some(card) = &self.card {
            map.insert(4u64, card.to_cbor());
        }
        if let Some(description) = &self.description {
            map.insert(5u64, description.as_str());
        }
        finish(map, &self.unknown, &self.extensions)
    }
}

impl TakenWith {
    /// Writes what a state was taken with as a CBOR map.
    #[must_use]
    pub fn to_cbor(&self) -> CBOR {
        fn put<T>(map: &mut Map, key: u64, entry: Option<&Recorded<T>>, write: impl FnOnce(&T) -> CBOR) {
            match entry {
                None => {}
                Some(Recorded::Unknown) => map.insert(key, CBOR::null()),
                Some(Recorded::Known(value)) => map.insert(key, write(value)),
            }
        }

        let mut map = Map::new();
        put(&mut map, 0, self.byte_order.as_ref(), |order| order.as_str().into());
        put(&mut map, 1, self.word_size.as_ref(), |size| size.bits().into());
        put(&mut map, 2, self.firmware.as_ref(), |firmware| {
            firmware
                .iter()
                .map(|file| {
                    let mut entry = Map::new();
                    entry.insert(0u64, path_cbor(&file.path));
                    entry.insert(1u64, file.hashes.iter().map(hash_cbor).collect::<Vec<_>>());
                    finish(entry, &file.unknown, &Extensions::new())
                })
                .collect::<Vec<_>>()
                .into()
        });
        put(&mut map, 3, self.language.as_ref(), |language| language.as_str().into());
        put(&mut map, 4, self.options.as_ref(), |options| {
            let mut names = Map::new();
            for (name, option) in options {
                names.insert(name.as_str(), option.as_str());
            }
            names.into()
        });
        put(&mut map, 5, self.format_version.as_ref(), |version| (*version).into());
        finish(map, &self.unknown, &self.extensions)
    }
}

impl Game {
    /// Writes the game hints as a CBOR map.
    #[must_use]
    pub fn to_cbor(&self) -> CBOR {
        let mut map = Map::new();
        if !self.game_id.is_empty() {
            map.insert(0u64, catalog_ids_cbor(&self.game_id));
        }
        if !self.rom_hashes.is_empty() {
            let hashes: Vec<CBOR> = self.rom_hashes.iter().map(hash_cbor).collect();
            map.insert(1u64, hashes);
        }
        if let Some(rom_filename) = &self.rom_filename {
            map.insert(2u64, rom_filename.as_str());
        }
        if let Some(serial) = &self.serial {
            map.insert(3u64, serial.as_str());
        }
        if let Some(title) = &self.title {
            map.insert(4u64, title.as_str());
        }
        if let Some(system) = &self.system {
            map.insert(5u64, system.as_str());
        }
        if let Some(medium) = &self.medium {
            map.insert(6u64, medium.to_cbor());
        }
        finish(map, &self.unknown, &self.extensions)
    }
}

impl Medium {
    /// Writes the medium as a CBOR map.
    #[must_use]
    pub fn to_cbor(&self) -> CBOR {
        let mut map = Map::new();
        map.insert(0u64, self.kind.as_str());
        if let Some(save) = &self.save {
            map.insert(1u64, save.iter().map(Memory::to_cbor).collect::<Vec<_>>());
        }
        if let Some(clock) = &self.clock {
            map.insert(2u64, clock.as_str());
        }
        for (key, value) in &self.kind_keys {
            map.insert(*key, value.clone());
        }
        finish(map, &self.unknown, &self.extensions)
    }
}

impl Memory {
    /// Writes the chip as a CBOR map.
    #[must_use]
    pub fn to_cbor(&self) -> CBOR {
        let mut map = Map::new();
        map.insert(0u64, self.memory_type.as_str());
        map.insert(1u64, self.size);
        if let Some(part) = &self.part {
            map.insert(2u64, part.as_str());
        }
        if let Some(width) = self.width {
            map.insert(3u64, u64::from(width));
        }
        if let Some(name) = &self.name {
            map.insert(4u64, name.as_str());
        }
        finish(map, &self.unknown, &Extensions::new())
    }
}

impl Source {
    /// Writes the source as a CBOR map.
    #[must_use]
    pub fn to_cbor(&self) -> CBOR {
        let mut map = Map::new();
        if let Some(device_kind) = &self.device_kind {
            map.insert(0u64, device_kind.as_str());
        }
        if let Some(fingerprint) = &self.fingerprint {
            map.insert(1u64, fingerprint.as_str());
        }
        if let Some(app) = &self.app {
            map.insert(2u64, app.as_str());
        }
        if let Some(app_version) = &self.app_version {
            map.insert(3u64, app_version.as_str());
        }
        if let Some(core) = &self.core {
            map.insert(4u64, core.as_str());
        }
        if let Some(core_version) = &self.core_version {
            map.insert(5u64, core_version.as_str());
        }
        if let Some(platform) = &self.platform {
            map.insert(6u64, platform.as_str());
        }
        if let Some(platform_version) = &self.platform_version {
            map.insert(7u64, platform_version.as_str());
        }
        if let Some(utc_offset) = self.utc_offset {
            map.insert(8u64, i64::from(utc_offset));
        }
        finish(map, &self.unknown, &Extensions::new())
    }
}

impl Card {
    /// Writes the card as a CBOR map.
    #[must_use]
    pub fn to_cbor(&self) -> CBOR {
        let mut map = Map::new();
        map.insert(0u64, self.format.as_str());
        map.insert(1u64, self.capacity);
        if let Some(system_area) = &self.system_area {
            map.insert(2u64, CBOR::to_byte_string(system_area));
        }
        finish(map, &self.unknown, &Extensions::new())
    }
}

fn encode_parts(parts: &[Part]) -> CBOR {
    parts.iter().map(Part::to_cbor).collect::<Vec<_>>().into()
}

impl Part {
    /// Writes the part as a CBOR map.
    #[must_use]
    pub fn to_cbor(&self) -> CBOR {
        let mut map = Map::new();
        map.insert(0u64, self.id);
        if let Some(kind) = self.kind.as_str() {
            map.insert(1u64, kind);
        }
        if let Some(role) = &self.role {
            map.insert(2u64, role.as_str());
        }
        if let Some(path) = &self.path {
            map.insert(3u64, path_cbor(path));
        }
        if let Some(slot) = self.slot {
            map.insert(4u64, slot);
        }
        if let Some(dirent) = &self.dirent {
            map.insert(5u64, CBOR::to_byte_string(dirent));
        }
        if let Some(content_type) = &self.content_type {
            map.insert(6u64, content_type.as_str());
        }
        map.insert(9u64, hash_cbor(&self.sha256));
        if let Some(source) = &self.source {
            map.insert(10u64, source.to_cbor());
        }
        if let Some(game) = &self.game {
            map.insert(11u64, game.to_cbor());
        }
        if let Some(system) = &self.system {
            map.insert(12u64, system.as_str());
        }
        if let Some(binding) = &self.binding {
            map.insert(13u64, binding.as_str());
        }
        if let Some(bound_to) = &self.bound_to {
            map.insert(14u64, bound_to.to_cbor());
        }
        if let Some(aspect) = self.aspect {
            map.insert(15u64, aspect.to_cbor());
        }
        if let Some(filename) = &self.filename {
            map.insert(16u64, path_cbor(filename));
        }
        for (key, value) in [(17u64, self.offset), (18, self.address), (19, self.requested)] {
            if let Some(value) = value {
                map.insert(key, value);
            }
        }
        map.insert(-1i64, CBOR::to_byte_string(&self.payload));
        finish(map, &self.unknown, &self.extensions)
    }
}

impl BoundTo {
    /// Writes what a payload is bound to as a CBOR map.
    #[must_use]
    pub fn to_cbor(&self) -> CBOR {
        let mut map = Map::new();
        for (key, id) in [(0u64, &self.device), (1, &self.account), (2, &self.medium)] {
            if let Some(id) = id {
                map.insert(key, CBOR::to_byte_string(id));
            }
        }
        finish(map, &self.unknown, &Extensions::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `depth` arrays of one element each, around a zero.
    fn nested(depth: usize) -> Vec<u8> {
        let mut bytes = vec![0x81; depth];
        bytes.push(0x00);
        bytes
    }

    #[test]
    fn a_value_as_deep_as_the_limit_reads() {
        assert!(check_nesting(&nested(MAX_NESTING)).is_ok());
        assert!(decode_cbor(&nested(MAX_NESTING)).is_ok());
    }

    #[test]
    fn a_value_past_the_limit_is_an_error_and_not_an_abort() {
        // A few kilobytes of these overflowed the stack inside dcbor in a debug build, a few tens
        // in release, before anything here had looked at what the value was.
        assert_eq!(check_nesting(&nested(MAX_NESTING + 1)), Err(ErrorKind::TooDeep { limit: MAX_NESTING }));
        let error = Bundle::from_slice(&nested(1_000_000)).unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::TooDeep { limit: MAX_NESTING });
    }

    #[test]
    fn maps_and_tags_count_toward_the_depth_as_arrays_do() {
        // A map of one entry whose value is the next map, and a tag around each.
        let mut bytes = Vec::new();
        for _ in 0..=MAX_NESTING / 2 {
            bytes.extend_from_slice(&[0xC1, 0xA1, 0x00]);
        }
        bytes.push(0x00);
        assert!(matches!(check_nesting(&bytes), Err(ErrorKind::TooDeep { .. })));
    }

    #[test]
    fn strings_are_skipped_whole_rather_than_read_as_heads() {
        // A byte string full of array heads is just bytes, however many there are.
        let mut bytes = vec![0x59, 0x10, 0x00];
        bytes.extend(std::iter::repeat_n(0x81, 0x1000));
        assert!(check_nesting(&bytes).is_ok());
    }

    #[test]
    fn a_malformed_value_is_left_to_dcbor_to_refuse() {
        // Truncated, indefinite and reserved heads end the walk; it is dcbor that says what is
        // wrong with them, so the error is the one it has always been.
        for bytes in [
            &[0x9A, 0xFF][..],
            &[0x9F, 0x00, 0xFF],
            &[0x1C],
            &[0x5B, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF],
        ] {
            assert!(check_nesting(bytes).is_ok());
            assert!(matches!(decode_cbor(bytes), Err(ErrorKind::Encoding(_))));
        }
    }
}
