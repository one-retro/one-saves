//! Runs the vendored conformance corpus.
//!
//! The corpus is copied from the specifications repository and pinned to the `spec_version` it
//! records; re-copy it when that spec moves. Do not edit anything under `tests/conformance/` by
//! hand — it is generated, and a hand edit shows up here as a mismatched digest.
//!
//! A green run is deliberately not full coverage. Valid cases prove a decoder accepts what it
//! must; they cannot prove properties that no single file expresses. The three the corpus README
//! names as its own blind spots — determinism, nesting depth, and whether an unknown value
//! round-trips — are covered by the tests at the bottom of this file rather than by the corpus.
//! [`Bundle::shape`] is checked there too: the corpus is the one place that has a file per tier,
//! with the spec's own note on each saying which tier it is.

use std::fs;
use std::path::{Path, PathBuf};

use one_saves::{Bundle, Name, Shape, Strictness};
use serde_json::Value;

fn corpus_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/conformance")
}

struct Case {
    name: String,
    expect: Expect,
    expect_valid: bool,
    file: PathBuf,
    sha256: String,
    note: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expect {
    Valid,
    RoundTrip,
    Invalid,
}

fn cases() -> Vec<Case> {
    let manifest = fs::read_to_string(corpus_dir().join("manifest.json")).expect("read manifest");
    let manifest: Value = serde_json::from_str(&manifest).expect("parse manifest");

    assert_eq!(
        manifest["spec_version"].as_str(),
        Some(one_saves::SPEC_VERSION),
        "the vendored corpus was built from a different version of the specification than this \
         crate implements"
    );

    manifest["cases"]
        .as_array()
        .expect("cases array")
        .iter()
        .map(|case| Case {
            name: case["name"].as_str().expect("name").to_owned(),
            expect: match case["expect"].as_str() {
                Some("valid") => Expect::Valid,
                Some("round-trip") => Expect::RoundTrip,
                Some("invalid") => Expect::Invalid,
                other => panic!("a case expecting {other:?}, which this harness does not know"),
            },
            expect_valid: case["expect"].as_str() == Some("valid"),
            file: corpus_dir().join(case["file"].as_str().expect("file")),
            sha256: case["sha256"].as_str().expect("sha256").to_owned(),
            note: case["note"].as_str().unwrap_or_default().to_owned(),
        })
        .collect()
}

/// The corpus, each case read as its category says.
///
/// A `valid` case is accepted at [`Strictness::Schema`] and an `invalid` one refused there. A
/// `round-trip` case is what a later version wrote: the schema refuses it, and a shipped decoder
/// accepts it and gives back the bytes it came from.
#[test]
fn corpus() {
    let mut failures = Vec::new();
    let cases = cases();

    // A manifest this harness failed to read would otherwise pass by testing nothing.
    let count = |expect| cases.iter().filter(|c| c.expect == expect).count();
    assert_eq!(
        [Expect::Valid, Expect::RoundTrip, Expect::Invalid].map(count),
        [79, 18, 245],
        "the corpus is not the size it should be"
    );

    for case in cases {
        let bytes = fs::read(&case.file).unwrap_or_else(|e| panic!("read {}: {e}", case.name));

        // The manifest's digest is over the file's bytes, so a vendored copy can be checked for
        // corruption without re-encoding anything.
        let digest = one_saves::HashValue::sha256_of(&bytes).to_string();
        let digest = digest.strip_prefix("sha256:").unwrap_or(&digest);
        assert_eq!(digest, case.sha256, "{} is corrupt in the vendored copy", case.name);

        let result = Bundle::from_slice_with(&bytes, Strictness::Schema);
        match (case.expect, &result) {
            (Expect::Valid, Err(e)) => {
                failures.push(format!("{} should be valid, rejected: {e}\n    {}", case.name, case.note));
            }
            (Expect::Invalid, Ok(_)) => {
                failures.push(format!("{} should be invalid, accepted\n    {}", case.name, case.note));
            }
            (Expect::RoundTrip, Ok(_)) => {
                failures.push(format!("{} should fail the schema, accepted\n    {}", case.name, case.note));
            }
            _ => {}
        }
        if case.expect == Expect::RoundTrip {
            match Bundle::from_slice(&bytes).map(|bundle| bundle.to_vec()) {
                Ok(Ok(again)) if again == bytes => {}
                Ok(Ok(_)) => {
                    failures.push(format!("{} changed on re-encoding\n    {}", case.name, case.note));
                }
                Ok(Err(e)) => {
                    failures.push(format!("{} did not re-encode: {e}\n    {}", case.name, case.note));
                }
                Err(e) => {
                    failures.push(format!(
                        "{} should be kept by a decoder, rejected: {e}\n    {}",
                        case.name, case.note
                    ));
                }
            }
        }
    }

    assert!(failures.is_empty(), "{} case(s) failed:\n\n{}", failures.len(), failures.join("\n\n"));
}

/// Determinism: two encoders given the same logical bundle must produce the same bytes.
///
/// No single corpus file can demonstrate that, so it is tested directly: decode each valid case,
/// re-encode it, and assert the bytes are identical. This is the property most likely to be
/// quietly wrong in a new implementation, and the one the content hash depends on.
#[test]
fn valid_cases_re_encode_to_the_bytes_they_came_from() {
    let mut failures = Vec::new();

    for case in cases().into_iter().filter(|c| c.expect_valid) {
        let bytes = fs::read(&case.file).expect("read case");
        let bundle = Bundle::from_slice(&bytes).unwrap_or_else(|e| panic!("{}: {e}", case.name));
        match bundle.to_vec() {
            Ok(round_tripped) if round_tripped == bytes => {}
            Ok(round_tripped) => failures.push(format!(
                "{}: re-encoded to {} bytes, not the {} it came from",
                case.name,
                round_tripped.len(),
                bytes.len()
            )),
            Err(e) => failures.push(format!("{}: re-encoding failed: {e}", case.name)),
        }
    }

    assert!(failures.is_empty(), "{} case(s) failed:\n{}", failures.len(), failures.join("\n"));
}

/// The other half of the round-trip guarantee: the decoder is strict on the way *in*.
///
/// `from_slice(&bytes)?.to_vec()? == bytes` only holds because a file spelled any other way is
/// refused rather than quietly re-spelled. The corpus runs at [`Strictness::Schema`], which would
/// leave open whether a *shipped* decoder — the lenient one, which keeps integer keys it does not
/// know — is equally strict about the encoding beneath the data model. It is, and these are the
/// cases that say so.
#[test]
fn a_decoder_refuses_every_non_deterministic_encoding() {
    for name in [
        "non-preferred-key-head",
        "non-preferred-value-head",
        "map-keys-out-of-order",
        "duplicate-map-key",
        "indefinite-length-parts",
        "indefinite-length-part-map",
        "text-not-nfc",
    ] {
        let bytes = fs::read(corpus_dir().join(format!("invalid/{name}.cbor"))).expect("read case");
        assert!(
            Bundle::from_slice(&bytes).is_err(),
            "{name} must be refused by a shipped decoder, not re-spelled on re-encoding"
        );
    }
}

/// Whether an unknown value round-trips.
///
/// Several valid cases carry a name or key the spec expects a decoder *not* to recognise.
/// Accepting them is only half the requirement; the other half is that re-encoding preserves
/// them unchanged, which the round-trip above proves for these four by name.
#[test]
fn unknown_names_and_keys_survive_a_round_trip() {
    for name in ["third-party-kind", "part-extension-keys", "game-extension-keys", "game-ids"] {
        let path = corpus_dir().join(format!("valid/{name}.cbor"));
        let bytes = fs::read(&path).unwrap_or_else(|e| panic!("read {name}: {e}"));
        let bundle = Bundle::from_slice(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(bundle.to_vec().expect("re-encode"), bytes, "{name} did not round-trip");
    }
}

/// A shape a later minor version assigned is round-tripped, not rejected.
///
/// The corpus covers half of this — `shape-unknown` is invalid against the schema, which pins the
/// six shapes 0.7 defines. It cannot cover the other half: the harness runs everything at
/// [`Strictness::Schema`], and the manifest has no category for "invalid to the schema, fine for a
/// decoder". So the accepting side is built here, exactly as it is for the two unknown-integer-key
/// cases below.
#[test]
fn a_decoder_round_trips_a_shape_a_later_version_defined() {
    use one_saves::{Header, Part, Shape};

    let later = Bundle::new(
        Header::new("disc-set".parse::<one_saves::Slug>().map(Shape::from_slug).unwrap()),
        vec![Part::new(0, *b"SAVE")],
    );
    let bytes = later.to_vec().expect("encodes");

    // The schema pins the six this version defines, so it refuses.
    assert!(
        Bundle::from_slice_with(&bytes, Strictness::Schema).is_err(),
        "the schema must refuse a shape it does not define"
    );

    // A shipped decoder parses it, keeps the slug, and gives the bytes back unchanged.
    let read = Bundle::from_slice(&bytes).expect("a decoder must accept a later version's shape");
    assert_eq!(read.shape().as_str(), "disc-set");
    assert!(!read.shape().is_known(), "and must know it cannot act on it");
    assert_eq!(read.to_vec().expect("re-encode"), bytes, "an unknown shape must round-trip");
}

/// A shipped decoder keeps an integer key a later version wrote, where the schema refuses it.
///
/// The corpus's `round-trip` cases say so of the bundle; these say which key it kept, and that it
/// was kept as a key nobody here knows rather than read as one of this version's.
#[test]
fn a_decoder_keeps_integer_keys_a_later_version_wrote() {
    for name in ["header-unknown-integer-key", "part-unknown-integer-key"] {
        let bytes = fs::read(corpus_dir().join(format!("round-trip/{name}.cbor"))).expect("read case");

        assert!(
            Bundle::from_slice_with(&bytes, Strictness::Schema).is_err(),
            "{name} must fail against the version 0.13 schema"
        );

        let bundle = Bundle::from_slice(&bytes)
            .unwrap_or_else(|e| panic!("{name} must be accepted by a shipped decoder: {e}"));
        assert_eq!(
            bundle.to_vec().expect("re-encode"),
            bytes,
            "{name}: an unrecognised integer key must round-trip unchanged"
        );
    }
}
/// `core` and `platform` are read as fields, not carried as integer keys nobody knows.
///
/// A decoder that predated 0.4 would pass the corpus's two new invalid cases at the schema level
/// for the wrong reason — keys 4 and 6 unknown — and accept both in decoder mode, keeping `mGBA`
/// as an opaque value. So the decoder is held to rejecting them in its loose mode too, which it
/// can only do by reading the names, and the valid case is checked for what it says.
#[test]
fn a_source_names_its_core_and_platform_apart_from_its_app() {
    let bytes = fs::read(corpus_dir().join("valid/source-provenance.cbor")).expect("read case");
    let bundle = Bundle::from_slice_with(&bytes, Strictness::Schema).expect("source-provenance is valid");

    // The cartridge reader runs no core and sits on no platform worth naming.
    let reader = bundle.header.source.as_ref().expect("a header source");
    assert_eq!(reader.app.as_ref().map(Name::as_str), Some("io.epilogue"));
    assert_eq!((&reader.core, &reader.platform), (&None, &None));

    // The emulator is all three layers: muOS, running RetroArch, running mGBA.
    let emulator = bundle.parts[1].source.as_ref().expect("a part source");
    let layers = [&emulator.platform, &emulator.app, &emulator.core].map(|n| n.as_ref().map(Name::as_str));
    assert_eq!(layers, [Some("muos"), Some("retroarch"), Some("mgba")]);
    let versions = [&emulator.platform_version, &emulator.app_version, &emulator.core_version];
    assert_eq!(versions.map(Option::as_deref), [Some("2502.0"), Some("1.19.1"), Some("0.10.3")]);
    assert!(emulator.unknown.is_empty(), "keys 4 to 7 are fields now, not a later version's");

    for name in ["core-as-library-name", "platform-as-display-name"] {
        let bytes = fs::read(corpus_dir().join(format!("invalid/{name}.cbor"))).expect("read case");
        assert!(Bundle::from_slice(&bytes).is_err(), "{name}: a display name is not a slug in either mode");
    }
}

/// A source says how far its clock anchors are from UTC in key 8, which a 0.7 decoder carried as
/// an unknown key and a 0.8 one reads.
#[test]
fn a_source_says_how_far_its_clock_anchors_are_from_utc() {
    let bytes = fs::read(corpus_dir().join("valid/source-utc-offset.cbor")).expect("read case");
    let bundle = Bundle::from_slice(&bytes).expect("source-utc-offset is valid");
    let source = bundle.header.source.as_ref().expect("a header source");
    assert_eq!(source.utc_offset, Some(-28_800), "a MiSTer in Pacific time, eight hours west");
    assert!(source.unknown.is_empty(), "key 8 is a field now, not a later version's");
    assert_eq!(bundle.to_vec().expect("encodes"), bytes, "and it goes back as it came");

    let bytes = fs::read(corpus_dir().join("invalid/utc-offset-out-of-range.cbor")).expect("read case");
    assert!(Bundle::from_slice(&bytes).is_err(), "a day east is no zone");
}

/// What each shape may hold, which is what replaced the depth cap in 0.2.
///
/// A save, a state and a screenshot hold no nested bundle, a card holds saves, a device holds
/// cards and saves, and a collection holds anything but another collection. Nesting is bounded by those rules rather
/// than by counting, so the check is that each refusal names the shape that refused.
#[test]
fn a_shape_holds_only_what_its_document_allows() {
    use one_saves::{Header, Part, PartKind};

    fn wrap(inner: &Bundle, outer: Shape) -> Bundle {
        let payload = inner.to_vec().expect("inner bundle encodes");
        let mut part = Part::new(0, payload);
        part.kind = PartKind::Bundle;
        let mut header = Header::new(outer);
        // Each shape admits a different header; give it the least that makes it well-formed.
        match &header.shape {
            Shape::Device => {
                header.system = Some("n64".parse().unwrap());
                // A device tells its components apart by `role`, and requires one on every part.
                part.role = Some("cartridge".parse().unwrap());
            }
            Shape::Card => panic!("this helper does not build the card map a card needs"),
            _ => {}
        }
        Bundle::new(header, vec![part])
    }

    let save = Bundle::new(Header::default(), vec![Part::new(0, *b"SAVE")]);
    assert_eq!(save.shape(), &Shape::Save);
    save.validate().expect("a bare save is valid");

    // A collection may hold a save or a device, and not another collection.
    wrap(&save, Shape::Collection).validate().expect("a collection holds a save");
    let device = wrap(&save, Shape::Device);
    device.validate().expect("a device holds a save");
    wrap(&device, Shape::Collection).validate().expect("a collection holds a device");

    let collection = wrap(&save, Shape::Collection);
    let nested = wrap(&collection, Shape::Collection);
    assert!(nested.validate().is_err(), "a collection may not hold another collection");

    // A device holds cards and saves, never a collection.
    assert!(wrap(&collection, Shape::Device).validate().is_err(), "a device holds no collection");

    // A state travels beside an in-game save in a collection, and inside nothing else.
    let source = one_saves::Source::default().core(Name::parse("mgba").unwrap());
    let state = Bundle::new(
        Header::new(Shape::State).source(source),
        vec![Part::new(0, *b"CORE").kind(PartKind::State)],
    );
    state.validate().expect("a bare state is valid");
    wrap(&state, Shape::Collection).validate().expect("a collection holds a state");
    assert!(wrap(&state, Shape::Device).validate().is_err(), "a device holds no state");
    let mut holding = wrap(&save, Shape::Collection);
    holding.header.shape = Shape::State;
    holding.header.source = state.header.source.clone();
    holding.parts.insert(0, Part::new(0, *b"CORE").kind(PartKind::State));
    holding.parts[1].id = 1;
    assert!(holding.validate().is_err(), "a state holds no nested bundle");

    // And every one of a device's parts names a role, since that is the only thing telling two
    // components apart: without it both would fall back to `primary`.
    let mut roleless = wrap(&save, Shape::Device);
    roleless.parts[0].role = None;
    assert!(roleless.validate().is_err(), "a device names a role on every part");
}

/// What each corpus case *is*, checked against the shapes the corpus was written to demonstrate.
///
/// Since 0.2 a bundle names its own shape, so this is no longer a test of a derivation. What it
/// pins is the mapping from the slug on the wire to [`Shape`], and that the corpus still exercises
/// all six: a decoder that silently read every shape as `save` would pass a round-trip test and
/// fail this one.
#[test]
fn valid_cases_carry_the_shapes_the_corpus_describes() {
    let exemplars = [
        // "An empty header and one bare save. The floor of what a bundle is."
        ("minimal", Shape::Save),
        ("transfer-pak", Shape::Save),
        ("ps1-card", Shape::Card),
        // "A `card_image` is the only part it can have, since there is no save to nest."
        ("empty-formatted-card", Shape::Card),
        // "One console's storage read whole. A Sega CD carries internal backup RAM and a Backup
        // RAM Cart." Two places, one console.
        ("device", Shape::Device),
        // One game whose save spans a cartridge and a Controller Pak. Before 0.2 this was the
        // case that fell through every tier; it is a device, because the console is what keeps
        // the two halves together.
        ("cartridge-and-pak", Shape::Device),
        // "No system, no game, no card of its own, and entries that do not agree on a system."
        ("collection", Shape::Collection),
        // "A save state at its smallest: the core it loads into, and the core's own data."
        ("state-minimal", Shape::State),
        // "mGBA's own state file is a PNG": a state part, a screenshot and an ordinary save part,
        // which is still one state rather than a save with a state beside it.
        ("state-with-in-game-save", Shape::State),
        // "A screenshot on its own, linked to its game and the emulator that took it."
        ("screenshot", Shape::Screenshot),
        // "One game's in-game save beside a state and a screenshot of it. Each stays a bundle of
        // its own."
        ("collection-of-one-game", Shape::Collection),
    ];

    let mut failures = Vec::new();
    for (name, want) in exemplars {
        let bytes = fs::read(corpus_dir().join(format!("valid/{name}.cbor")))
            .unwrap_or_else(|e| panic!("read {name}: {e}"));
        let bundle = Bundle::from_slice(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        if bundle.shape() != &want {
            failures.push(format!("{name}: carries {}, not {want}", bundle.shape()));
        }
    }
    assert!(failures.is_empty(), "{} case(s) failed:\n{}", failures.len(), failures.join("\n"));

    // Every valid case names a shape this version defines, and between them they cover all six.
    let mut seen = std::collections::BTreeSet::new();
    for case in cases().into_iter().filter(|c| c.expect_valid) {
        let bytes = fs::read(&case.file).unwrap_or_else(|e| panic!("read {}: {e}", case.name));
        let bundle = Bundle::from_slice(&bytes).unwrap_or_else(|e| panic!("{}: {e}", case.name));
        assert!(
            bundle.shape().is_known(),
            "{} names {}, which this version does not define",
            case.name,
            bundle.shape()
        );
        seen.insert(bundle.shape().to_string());
    }
    assert_eq!(
        seen.iter().map(String::as_str).collect::<Vec<_>>(),
        ["card", "collection", "device", "save", "screenshot", "state"],
        "the corpus should exercise every shape"
    );
}

/// The keys 0.6 gave a state are read as fields, not carried as integer keys nobody knows.
///
/// The schema refuses `taken_at` on a save because key 7 is not in a save's header, and a decoder
/// that predated 0.6 would pass the case at the schema level for that reason while accepting it
/// in decoder mode, keeping key 7 as a later version's. So a shipped decoder is held to refusing
/// these too, which it can only do by knowing what each key is, and the valid cases are checked
/// for what they say.
#[test]
fn a_state_says_when_and_with_what_it_was_taken() {
    use one_saves::extension::{CheatsMgba, Rtc, RtcS3511a};
    use one_saves::{ByteOrder, Origin, PartKind, Recorded, WordSize};

    let read = |name: &str| {
        let bytes = fs::read(corpus_dir().join(format!("valid/{name}.cbor"))).expect("read case");
        Bundle::from_slice_with(&bytes, Strictness::Schema).unwrap_or_else(|e| panic!("{name}: {e}"))
    };

    let taken = read("state-taken-with");
    assert_eq!(taken.header.taken_at, Some(1_793_000_000));
    let with = taken.header.taken_with.as_ref().expect("taken_with");
    assert_eq!(with.byte_order, Some(Recorded::Known(ByteOrder::Little)));
    assert_eq!(with.word_size, Some(Recorded::Known(WordSize::Bits64)));
    assert_eq!(with.language, Some(Recorded::Known("ja".to_owned())));
    let firmware = with.firmware.as_ref().and_then(Recorded::known).expect("a known BIOS");
    let paths: Vec<String> = firmware.iter().map(|file| file.path.to_string()).collect();
    assert_eq!(paths, ["dc/dc_boot.bin", "dc/dc_flash.bin"]);
    assert_eq!(firmware[0].path.segments(), ["dc", "dc_boot.bin"]);
    let options = with.options.as_ref().and_then(Recorded::known).expect("the core's options");
    assert_eq!(options.get("reicast_region").map(String::as_str), Some("Japan"));
    assert!(with.unknown.is_empty(), "every key in it is a field");

    // Null and absence say different things: DuckStation booted a BIOS nobody could name, and its
    // state does not depend on the host's byte order.
    let duckstation = read("state-duckstation");
    let with = duckstation.header.taken_with.as_ref().expect("taken_with");
    assert_eq!(with.firmware, Some(Recorded::Unknown));
    assert_eq!(with.format_version, Some(Recorded::Known(72)));
    assert_eq!(with.byte_order, None);

    assert_eq!(read("state-auto").header.origin, Some(Origin::Auto));
    assert_eq!(read("state-undo").header.origin, Some(Origin::Undo));
    assert_eq!(read("state-undo").parts[0].slot, Some(2));

    // The mGBA case: the cheats on the state part, the clock on the header, and an ordinary save
    // beside the core's data.
    let mgba = read("state-with-in-game-save");
    let kinds: Vec<&PartKind> = mgba.parts.iter().map(|part| &part.kind).collect();
    assert_eq!(kinds, [&PartKind::State, &PartKind::Screenshot, &PartKind::Save]);
    let cheats = mgba.parts[0].extensions.get::<CheatsMgba>().expect("mGBA's cheats");
    assert_eq!(cheats.sets[0].name.as_deref(), Some("Infinite money"));
    assert_eq!(cheats.sets[0].directives, ["GSAv1"]);
    assert!(mgba.header.extensions.get::<Rtc>().is_some(), "the clock's reading");
    assert!(mgba.header.extensions.get::<RtcS3511a>().is_some(), "and its chip");

    for name in ["taken-at-on-a-save", "taken-with-on-a-screenshot", "origin-on-a-save", "origin-reverse-dns"]
    {
        let bytes = fs::read(corpus_dir().join(format!("invalid/{name}.cbor"))).expect("read case");
        assert!(
            Bundle::from_slice(&bytes).is_err(),
            "{name}: keys 7 to 9 are fields now, not a later version's"
        );
    }
}

/// The smallest state, with this header on it: the core it loads into, and the core's data.
fn state_with(header: impl FnOnce(one_saves::Header) -> one_saves::Header) -> Bundle {
    use one_saves::{Header, Part, PartKind, Source};
    let source = Source::default().core(Name::parse("duckstation").unwrap());
    Bundle::new(
        header(Header::new(Shape::State).source(source)),
        vec![Part::new(0, *b"CORE").kind(PartKind::State)],
    )
}

/// An origin a later version assigned is kept and written back as it came.
///
/// Since 0.10 the schema pins `origin` to the two this version defines, so it refuses a third, and
/// a shipped decoder keeps it, as the corpus's `origin-unknown` says of the bundle.
#[test]
fn an_origin_a_later_version_assigned_round_trips() {
    use one_saves::{Origin, Slug};

    let rewind = Slug::parse("rewind").unwrap();
    let bytes =
        state_with(|header| header.origin(Origin::from_slug(rewind.clone()))).to_vec().expect("encodes");
    assert!(
        Bundle::from_slice_with(&bytes, Strictness::Schema).is_err(),
        "the schema lists `auto` and `undo` and nothing else"
    );
    let read = Bundle::from_slice(&bytes).expect("a decoder keeps a later version's origin");
    assert_eq!(
        read.header.origin,
        Some(Origin::Unknown(rewind)),
        "neither auto nor undo, and not the player"
    );
    assert_eq!(read.to_vec().expect("re-encode"), bytes, "an unknown origin must round-trip");
}

/// What a state was taken with keeps a later version's keys and anyone's extension keys.
///
/// It is a map like any other in the format, so the asymmetry the corpus's two unknown-key cases
/// show holds inside it too: the schema refuses an integer key it does not define, and a shipped
/// decoder keeps it.
#[test]
fn taken_with_keeps_keys_a_later_version_or_a_third_party_wrote() {
    use dcbor::CBOR;
    use one_saves::{ReverseDnsName, TakenWith};

    let mut with = TakenWith::default().format_version(93);
    with.extensions
        .insert_cbor(ReverseDnsName::parse("org.duckstation.renderer").unwrap(), CBOR::from("vulkan"));
    let bytes = state_with(|header| header.taken_with(with.clone())).to_vec().expect("encodes");
    let read =
        Bundle::from_slice_with(&bytes, Strictness::Schema).expect("an extension key is valid anywhere");
    assert_eq!(read.header.taken_with.as_ref(), Some(&with));
    assert_eq!(read.to_vec().expect("re-encode"), bytes);

    with.unknown.insert(6, CBOR::from(true));
    let bytes = state_with(|header| header.taken_with(with.clone())).to_vec().expect("encodes");
    let error = Bundle::from_slice_with(&bytes, Strictness::Schema).expect_err("key 6 is not 0.7's");
    assert_eq!(error.path(), "header.taken_with", "{error}");
    let read = Bundle::from_slice(&bytes).expect("a decoder keeps a later version's key");
    assert_eq!(read.header.taken_with.as_ref().map(|with| &with.unknown), Some(&with.unknown));
    assert_eq!(read.to_vec().expect("re-encode"), bytes, "and writes it back unchanged");
}

/// A `taken_with` built in code reads back as it was built, every entry known and every entry
/// null.
///
/// The corpus has one of each spelling between its cases, read off the wire; this is the encoder's
/// half, entry by entry, since a value written under the wrong key or a null written as absence
/// would read back as something else.
#[test]
fn a_taken_with_built_in_code_reads_back_as_built() {
    use std::collections::BTreeMap;

    use one_saves::{ByteOrder, FirmwareFile, HashAlgorithm, HashValue, Recorded, TakenWith, WordSize};

    let bios = FirmwareFile::new(one_saves::Path::parse("bios/scph5501.bin").unwrap())
        .hash(HashValue::new(HashAlgorithm::Sha1, vec![0x5A; 20]).unwrap())
        .hash(HashValue::sha256_of(b"SCPH-5501"));
    let known = TakenWith::default()
        .byte_order(ByteOrder::Big)
        .word_size(WordSize::Bits32)
        .firmware(vec![bios])
        .language("pt-BR")
        .options(BTreeMap::from([("duckstation.gpu".to_owned(), "software".to_owned())]))
        .format_version(93);
    let unknown = TakenWith::default()
        .byte_order(Recorded::Unknown)
        .word_size(Recorded::Unknown)
        .firmware(Recorded::Unknown)
        .language(Recorded::Unknown)
        .options(Recorded::Unknown)
        .format_version(Recorded::Unknown);

    for with in [known, unknown] {
        let bytes = state_with(|header| header.taken_with(with.clone())).to_vec().expect("encodes");
        let read =
            Bundle::from_slice_with(&bytes, Strictness::Schema).unwrap_or_else(|e| panic!("{with:?}: {e}"));
        assert_eq!(read.header.taken_with, Some(with));
        assert_eq!(read.to_vec().expect("re-encode"), bytes);
    }
}

/// A malformed bundle fails the file it sits in, however deep, and a decoder keeps none of it.
///
/// The corpus runs at [`Strictness::Schema`]. The rule is a decoder's, so it is held to it in its
/// loose mode too.
#[test]
fn one_malformed_save_fails_the_card_it_sits_on() {
    let bytes =
        fs::read(corpus_dir().join("invalid/nested-save-spelling-out-a-default.cbor")).expect("read case");
    let error = Bundle::from_slice(&bytes).expect_err("a card holding a malformed save is malformed");
    assert!(error.path().starts_with("parts[1]"), "names the save that broke it: {error}");
}

fn case(path: &str) -> Vec<u8> {
    fs::read(corpus_dir().join(format!("{path}.cbor"))).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// A medium is read for its keys every kind shares, and its kind's own keys are carried as they
/// came: checking them is the kind's page's business, not this crate's.
#[test]
fn a_game_says_what_it_ships_on() {
    use one_saves::MemoryType;

    let bundle = Bundle::from_slice(&case("valid/game-medium")).expect("valid");
    let medium = bundle.header.game.as_ref().and_then(|game| game.medium.as_ref()).expect("a medium");
    assert_eq!(medium.kind.as_str(), "gb");
    let save = medium.save.as_deref().expect("what it saves to");
    assert_eq!((&save[0].memory_type, save[0].size), (&MemoryType::Sram, 32_768));
    assert_eq!(medium.clock.as_ref().map(one_saves::Slug::as_str), Some("mbc3"));
    assert_eq!(medium.kind_keys.keys().copied().collect::<Vec<_>>(), [8, 13, 15], "the kind's keys, kept");

    // A medium that saves nothing says so with an empty list, which is not an absent one.
    let bundle = Bundle::from_slice(&case("valid/game-medium-saves-nothing")).expect("valid");
    let medium = bundle.header.game.as_ref().and_then(|game| game.medium.as_ref()).expect("a medium");
    assert_eq!(medium.save.as_deref(), Some(&[][..]));

    // Keys 3 to 7, a new memory type and a new key on a memory are a later version's, which a
    // decoder keeps and the schema refuses.
    for name in [
        "game-medium-key-kept-for-every-kind",
        "game-medium-memory-type-unknown",
        "game-medium-memory-unknown-key",
    ] {
        let bytes = case(&format!("round-trip/{name}"));
        assert!(Bundle::from_slice_with(&bytes, Strictness::Schema).is_err(), "{name}");
        let bundle = Bundle::from_slice(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(bundle.to_vec().unwrap(), bytes, "{name}");
    }

    // And one built in code reads back as built.
    let medium = one_saves::Medium::new(one_saves::Slug::parse("gb").unwrap())
        .memory(one_saves::Memory::new(MemoryType::Sram, 8192))
        .clock(one_saves::Slug::parse("mbc3").unwrap())
        .kind_key(8, one_saves::dcbor::CBOR::from("POKEMON RED"));
    let game = one_saves::Game::default().title("Pokemon Red").medium(medium);
    let bundle =
        Bundle::new(one_saves::Header::default().game(game), vec![one_saves::Part::new(0, vec![0; 8192])]);
    assert_eq!(Bundle::from_slice(&bundle.to_vec().unwrap()).unwrap(), bundle);
}

/// A state's excerpts are read with their place in the ROM, and a byte of the ROM is looked up
/// through them.
#[test]
fn a_state_carries_the_rom_its_data_points_at() {
    let bundle = Bundle::from_slice(&case("valid/state-excerpts")).expect("valid");
    let places: Vec<_> =
        bundle.excerpts().map(|part| (part.offset, part.address, part.payload.len())).collect();
    assert_eq!(places, [(Some(0x03_4A10), Some(0xC3_4A10), 412), (Some(0x03_4C00), Some(0xC3_4C00), 96)]);
    let first = &bundle.excerpts().next().unwrap().payload;
    assert_eq!(bundle.rom_byte_at_address(0xC3_4A10), Some(first[0]));
    assert_eq!(bundle.rom_byte_at_offset(0x03_4A10), Some(first[0]));
    assert_eq!(bundle.rom_byte_at_offset(0x03_4BB0), None, "between the runs, which nothing carries");

    // The same run at two mirrors is two excerpts, each at its own address.
    let bundle = Bundle::from_slice(&case("valid/state-excerpts-mirrored")).expect("valid");
    let addresses: Vec<_> = bundle.excerpts().map(|part| part.address).collect();
    assert_eq!(addresses.len(), 2);
    assert_ne!(addresses[0], addresses[1]);
}

/// The archive map follows the parts, and what it says of the file a save came in is read.
#[test]
fn an_archive_map_says_how_the_save_was_kept() {
    use one_saves::archive::{Alteration, ArchiveFile, Attachment, CreditRole, Date};

    let bundle = Bundle::from_slice(&case("valid/archived-file-kept")).expect("valid");
    let archive = bundle.archive.as_ref().expect("an archive map");
    let [file] = archive.files.as_slice() else { panic!("one file") };
    let kept_in = file.attachment.as_ref().expect("kept in an attachment");
    assert!(archive.attachment_named(kept_in).is_some(), "names an attachment the map holds");

    let bundle = Bundle::from_slice(&case("valid/archived-file-left-behind")).expect("valid");
    let file = &bundle.archive.as_ref().unwrap().files[0];
    assert_eq!(file.name.segments(), ["gpsp", "Pokemon Emerald.sav"]);
    assert_eq!((file.part, file.attachment.as_ref(), file.size), (None, None, Some(131_072)));

    // A restriction binds what the bundle holds, which carries one of its own, no earlier.
    let bundle = Bundle::from_slice(&case("valid/archive-restriction-later-inside")).expect("valid");
    let inner = Bundle::from_slice(&bundle.parts[0].payload).unwrap();
    assert!(inner.restricted_until() >= bundle.restricted_until() && bundle.restricted_until().is_some());

    // And one built in code reads back as built.
    let archive = one_saves::Archive::new()
        .played(Date::edtf("1999~"))
        .file(ArchiveFile::in_attachment(
            one_saves::Path::name("Red.sav").unwrap(),
            one_saves::Path::name("Red.sav").unwrap(),
        ))
        .alteration(Alteration::Unaltered)
        .credit(CreditRole::Dumper, one_saves::archive::Agent::new("A. Dumper"))
        .attachment(Attachment::new(
            one_saves::Path::name("Red.sav").unwrap(),
            "application/octet-stream",
            vec![1; 32],
        ));
    let bundle =
        Bundle::new(one_saves::Header::default(), vec![one_saves::Part::new(0, *b"SAVE")]).archive(archive);
    bundle.validate().expect("a valid archive");
    assert_eq!(Bundle::from_slice(&bundle.to_vec().unwrap()).unwrap(), bundle);
}

/// An element a later version puts after the archive map is kept by a decoder, `null` and all
/// where the archive is left out before it, and refused by the schema.
#[test]
fn a_decoder_keeps_elements_a_later_version_put_after_the_archive() {
    for (name, archive) in
        [("top-level-element-unknown", true), ("top-level-element-after-no-archive", false)]
    {
        let bytes = case(&format!("round-trip/{name}"));
        let error = Bundle::from_slice_with(&bytes, Strictness::Schema).expect_err(name);
        assert!(matches!(error.kind(), one_saves::ErrorKind::UnknownElement(3)), "{name}: {error}");
        let bundle = Bundle::from_slice(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((bundle.archive.is_some(), bundle.unknown.len()), (archive, 1), "{name}");
        assert_eq!(bundle.to_vec().unwrap(), bytes, "{name}");
    }
}
