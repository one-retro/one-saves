//! The bundle data model: what a `.1saves` file says.
//!
//! Fields are public, because a bundle is data rather than a machine with an invariant to
//! protect. What invariants there are hold *across* fields — no two parts sharing an address, a
//! nested bundle's hash matching what it carries — so they are checked by
//! [`Bundle::validate`](crate::Bundle::validate) when a bundle is read or written, not by every
//! setter along the way.
//!
//! Every struct here is `#[non_exhaustive]`, because a later version of the specification adds
//! fields to them. Build one by chaining its setters, which take the field's name. A setter for an
//! optional field that is not text takes the value or an `Option` of it, so a value a caller may
//! not have chains the same as one it does:
//!
//! ```
//! use one_saves::{Bundle, Game, Header, Part, PartKind, Shape};
//!
//! let save = Bundle::new(Header::new(Shape::Save), vec![Part::new(0, *b"SAVE")]);
//! let part = Part::new(0, save.to_vec()?)
//!     .kind(PartKind::Bundle)
//!     .path("BASLUS-00594")
//!     .game(Game::default().serial("SLUS-00594").title("Metal Gear Solid"));
//! assert_eq!(part.game.as_ref().and_then(|game| game.serial.as_deref()), Some("SLUS-00594"));
//! # Ok::<(), one_saves::Error>(())
//! ```

use std::collections::BTreeMap;

use dcbor::CBOR;

use crate::extension::{Extension, Extensions};
use crate::hash::HashValue;
use crate::name::{Name, ReverseDnsName, Slug};
use crate::shape::Shape;

/// Integer keys this version does not define, preserved verbatim.
///
/// The only thing such a key can be is a field a later minor version assigned, so a decoder
/// ignores it and round-trips it unchanged rather than refusing the bundle.
pub type UnknownKeys = BTreeMap<i64, CBOR>;

/// A complete bundle: what it is, and the bytes.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct Bundle {
    /// What this bundle says about itself. Every field is optional; an empty header describes a
    /// bundle whose parts are all a consumer knows about it.
    pub header: Header,
    /// The bytes, as typed parts in ascending `id` order. Never empty.
    pub parts: Vec<Part>,
}

impl Bundle {
    /// A bundle of this header and these parts.
    #[must_use]
    pub fn new(header: Header, parts: Vec<Part>) -> Self {
        Bundle { header, parts }
    }
}

/// Everything the bundle says about itself.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct Header {
    /// What this bundle is. Required, and the first key on the wire.
    ///
    /// Read rather than derived: since 0.2 the bundle names its own shape, and what its parts mean
    /// is that shape's document. A shape this version does not define is
    /// [`Unknown`](Shape::Unknown) and round-trips; see there before acting on one.
    pub shape: Shape,
    /// When the bundle was assembled, in whole epoch seconds.
    ///
    /// Never when the bytes inside it were made: a save written decades ago can be bundled today.
    /// When a state or a screenshot was taken is [`taken_at`](Header::taken_at). Before 0.6 this
    /// key was named `created_at`; nothing on the wire changed.
    pub bundled_at: Option<i64>,
    /// The system **these bytes are a save for**: the one that reads them natively, whatever
    /// happened to write them.
    ///
    /// Read it as "who will load these bytes", never as "who wrote them". An N64 Transfer Pak
    /// lets a game write a Game Boy cartridge's SRAM, and that is a `gb` save whatever produced
    /// it.
    pub system: Option<Slug>,
    /// Clues to which game this is. Absent means the bundle is unidentified.
    pub game: Option<Game>,
    /// Who assembled the bundle, and the default source for every part.
    pub source: Option<Source>,
    /// Present when the bundle *is* a memory card.
    pub card: Option<Card>,
    /// A free-form human-readable note.
    ///
    /// Where an emulator lets the player name a state, the name goes here.
    pub description: Option<String>,
    /// When a state or a screenshot was taken, in whole epoch seconds.
    ///
    /// On those two shapes only. It is what a list of slots shows, and it is not
    /// [`bundled_at`](Header::bundled_at), which can come long after.
    pub taken_at: Option<i64>,
    /// What a state was taken with, where that bears on loading it anywhere else.
    ///
    /// On a state only.
    pub taken_with: Option<TakenWith>,
    /// Who made a state, when it was not the player.
    ///
    /// On a state only. Absent means the player made it.
    pub origin: Option<Origin>,
    /// Extension keys, flat alongside the integer ones.
    pub extensions: Extensions,
    /// Integer keys from a later minor version.
    pub unknown: UnknownKeys,
}

impl Header {
    /// A header naming its shape and nothing else.
    #[must_use]
    pub fn new(shape: Shape) -> Self {
        Header { shape, ..Header::default() }
    }

    /// Whether this header identifies a game at all.
    #[must_use]
    pub fn is_identified(&self) -> bool {
        self.game.is_some()
    }

    /// Sets when the bundle was assembled, in whole epoch seconds.
    #[must_use]
    pub fn bundled_at(mut self, seconds: impl Into<Option<i64>>) -> Self {
        self.bundled_at = seconds.into();
        self
    }

    /// Sets the system these bytes are a save for.
    #[must_use]
    pub fn system(mut self, system: impl Into<Option<Slug>>) -> Self {
        self.system = system.into();
        self
    }

    /// Sets the clues to which game this is.
    #[must_use]
    pub fn game(mut self, game: impl Into<Option<Game>>) -> Self {
        self.game = game.into();
        self
    }

    /// Sets who assembled the bundle.
    #[must_use]
    pub fn source(mut self, source: impl Into<Option<Source>>) -> Self {
        self.source = source.into();
        self
    }

    /// Sets the card this bundle is.
    #[must_use]
    pub fn card(mut self, card: impl Into<Option<Card>>) -> Self {
        self.card = card.into();
        self
    }

    /// Sets the human-readable note.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets when a state or a screenshot was taken, in whole epoch seconds.
    #[must_use]
    pub fn taken_at(mut self, seconds: impl Into<Option<i64>>) -> Self {
        self.taken_at = seconds.into();
        self
    }

    /// Sets what a state was taken with.
    #[must_use]
    pub fn taken_with(mut self, taken_with: impl Into<Option<TakenWith>>) -> Self {
        self.taken_with = taken_with.into();
        self
    }

    /// Sets who made a state, when it was not the player.
    #[must_use]
    pub fn origin(mut self, origin: impl Into<Option<Origin>>) -> Self {
        self.origin = origin.into();
        self
    }

    /// Puts an extension value under its key.
    #[must_use]
    pub fn extension<T: Extension>(mut self, value: T) -> Self {
        self.extensions.insert(value);
        self
    }

    /// Replaces every extension key with these.
    #[must_use]
    pub fn extensions(mut self, extensions: Extensions) -> Self {
        self.extensions = extensions;
        self
    }
}

/// Who made a state, when it was not the player.
///
/// Spec-owned, like a binding: an origin names a category everyone shares, so a producer may not
/// mint one. A later minor version can still assign one, which is what
/// [`Unknown`](Origin::Unknown) holds.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Origin {
    /// The emulator made it on its own, to resume from: on exit, on sleep or on a timer.
    ///
    /// RetroArch's `.state.auto`, the resume states of PCSX2 and DuckStation, and the state an
    /// Analogue Pocket takes when it sleeps.
    Auto,
    /// The emulator kept it so the player can undo taking or loading a state.
    ///
    /// With a `slot` on the state part, it is what that slot held before a new state replaced it.
    /// Without one, it is the game just before a state was loaded, as Snes9x's `.oops` is.
    Undo,
    /// An origin a later minor version assigned.
    ///
    /// A consumer **must not** show such a state as one the player made.
    Unknown(Slug),
}

impl Origin {
    /// The slug this origin is written as.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Origin::Auto => "auto",
            Origin::Undo => "undo",
            Origin::Unknown(slug) => slug.as_str(),
        }
    }

    /// The origin a slug names, taking one this version does not define as
    /// [`Unknown`](Origin::Unknown).
    #[must_use]
    pub fn from_slug(slug: Slug) -> Self {
        match slug.as_str() {
            "auto" => Origin::Auto,
            "undo" => Origin::Undo,
            _ => Origin::Unknown(slug),
        }
    }
}

impl std::fmt::Display for Origin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a state was taken with, where that bears on loading it anywhere else.
///
/// Every entry is optional, and each says one of three things. Absent (`None`) means the entry
/// does not apply: the core's states do not depend on the host's byte order, or the machine
/// booted no firmware. [`Recorded::Unknown`] means it applies and the producer does not know it,
/// which is null on the wire. [`Recorded::Known`] is the value.
///
/// A consumer compares each entry it recognises with what it would load the state with, and
/// warns on a difference. The core has the last word: it can load a state that differs or refuse
/// one that matches.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct TakenWith {
    /// The host's byte order, where the core's states depend on it.
    pub byte_order: Option<Recorded<ByteOrder>>,
    /// The host's word size, where the core's states depend on it.
    pub word_size: Option<Recorded<WordSize>>,
    /// Each file the machine booted, keyed by the path the core loads it from, to its hash
    /// values: at most one per algorithm, ascending by tag. Never empty when known.
    pub firmware: Option<Recorded<BTreeMap<String, Vec<HashValue>>>>,
    /// The machine's language setting, as a BCP 47 tag in its canonical case: `ja`, `en-US`,
    /// `zh-Hans`.
    ///
    /// The language is in lower case, a script in title case and a region in upper case, so one
    /// setting has one spelling; and the tag stops at the region.
    pub language: Option<Recorded<String>>,
    /// The core's options, under the names the core gives them. Never empty when known.
    pub options: Option<Recorded<BTreeMap<String, String>>>,
    /// The version an emulator stamps on its states outside the core's data, as DuckStation does
    /// in its file's header.
    pub format_version: Option<Recorded<u64>>,
    /// Extension keys, flat alongside the integer ones, for a condition none of the fields names.
    pub extensions: Extensions,
    /// Integer keys from a later minor version.
    pub unknown: UnknownKeys,
}

impl TakenWith {
    /// Whether every entry is absent, which is a shape the format forbids on the wire.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.byte_order.is_none()
            && self.word_size.is_none()
            && self.firmware.is_none()
            && self.language.is_none()
            && self.options.is_none()
            && self.format_version.is_none()
            && self.extensions.is_empty()
            && self.unknown.is_empty()
    }

    /// Sets the host's byte order, or that it is not known.
    #[must_use]
    pub fn byte_order(mut self, byte_order: impl Into<Recorded<ByteOrder>>) -> Self {
        self.byte_order = Some(byte_order.into());
        self
    }

    /// Sets the host's word size, or that it is not known.
    #[must_use]
    pub fn word_size(mut self, word_size: impl Into<Recorded<WordSize>>) -> Self {
        self.word_size = Some(word_size.into());
        self
    }

    /// Sets the files the machine booted, or that they are not known.
    #[must_use]
    pub fn firmware(mut self, firmware: impl Into<Recorded<BTreeMap<String, Vec<HashValue>>>>) -> Self {
        self.firmware = Some(firmware.into());
        self
    }

    /// Sets the machine's language setting, or that it is not known.
    #[must_use]
    pub fn language(mut self, language: impl Into<Recorded<String>>) -> Self {
        self.language = Some(language.into());
        self
    }

    /// Sets the core's options, or that they are not known.
    #[must_use]
    pub fn options(mut self, options: impl Into<Recorded<BTreeMap<String, String>>>) -> Self {
        self.options = Some(options.into());
        self
    }

    /// Sets the version the emulator stamped outside the core's data, or that it is not known.
    #[must_use]
    pub fn format_version(mut self, format_version: impl Into<Recorded<u64>>) -> Self {
        self.format_version = Some(format_version.into());
        self
    }

    /// Puts an extension value under its key.
    #[must_use]
    pub fn extension<T: Extension>(mut self, value: T) -> Self {
        self.extensions.insert(value);
        self
    }
}

/// An entry a producer knows, or knows applies without knowing its value.
///
/// The second is null on the wire. It says something absence cannot: a DuckStation state whose
/// producer could not tell which BIOS the machine booted still booted one, and leaving the entry
/// out would say it booted none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recorded<T> {
    /// The entry applies, and the producer's source did not keep its value.
    Unknown,
    /// The value.
    Known(T),
}

impl<T> Recorded<T> {
    /// The value, where it is known.
    #[must_use]
    pub fn known(&self) -> Option<&T> {
        match self {
            Recorded::Unknown => None,
            Recorded::Known(value) => Some(value),
        }
    }
}

impl<T> From<T> for Recorded<T> {
    fn from(value: T) -> Self {
        Recorded::Known(value)
    }
}

impl From<&str> for Recorded<String> {
    fn from(value: &str) -> Self {
        Recorded::Known(value.to_owned())
    }
}

/// A host's byte order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ByteOrder {
    /// Least significant byte first, as x86 and most ARM hosts run.
    Little,
    /// Most significant byte first.
    Big,
}

impl ByteOrder {
    /// The text this byte order is written as.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            ByteOrder::Little => "little",
            ByteOrder::Big => "big",
        }
    }
}

/// A host's word size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WordSize {
    /// A 32-bit host.
    Bits32,
    /// A 64-bit host.
    Bits64,
}

impl WordSize {
    /// The size in bits, which is what the format writes.
    #[must_use]
    pub fn bits(self) -> u64 {
        match self {
            WordSize::Bits32 => 32,
            WordSize::Bits64 => 64,
        }
    }
}

/// Clues to which game a bundle or a part holds.
///
/// A producer fills in as many as it has; a consumer matches with whatever its catalog can
/// resolve. There is no resolution order here on purpose: the hints answer different questions
/// rather than one question with different confidence. A `sha256` identifies one dump, a
/// `serial` identifies one release that many dumps share, and a filename narrows the field
/// without settling it.
///
/// Start from [`Game::default`] and set what you have.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct Game {
    /// This game's id in one or more catalogs, keyed by resolver name. Never empty when present.
    pub game_id: BTreeMap<ReverseDnsName, GameId>,
    /// Known ROM hashes, at most one per algorithm, ascending by tag. Never empty when present.
    pub rom_hashes: Vec<HashValue>,
    /// The original ROM filename or stem.
    pub rom_filename: Option<String>,
    /// A per-system serial code out of the ROM header, such as `SLUS-00404`.
    pub serial: Option<String>,
    /// The best-known game title, as a free string.
    pub title: Option<String>,
    /// Which system's release these hints identify.
    ///
    /// Distinct from the header's [`system`](Header::system), which says what will load the bytes.
    /// The two answer different questions even where they agree.
    pub system: Option<Slug>,
    /// Extension keys, flat alongside the integer ones: a clue none of the fields above names,
    /// such as the revision byte a ROM header carries beside its serial.
    ///
    /// A key here describes the game and says nothing about this save, so two saves of one game
    /// still carry the same hints. A clock reading stays on the header. A consumer matching
    /// against a catalog skips a key it does not recognise, as it skips an unknown resolver in
    /// [`game_id`](Game::game_id).
    pub extensions: Extensions,
    /// Integer keys from a later minor version.
    pub unknown: UnknownKeys,
}

impl Game {
    /// Whether every field is absent, which is a shape the format forbids on the wire.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.game_id.is_empty()
            && self.rom_hashes.is_empty()
            && self.rom_filename.is_none()
            && self.serial.is_none()
            && self.title.is_none()
            && self.system.is_none()
            && self.extensions.is_empty()
            && self.unknown.is_empty()
    }

    /// Adds this game's id in one catalog, replacing any the same resolver had.
    #[must_use]
    pub fn game_id(mut self, resolver: ReverseDnsName, id: impl Into<GameId>) -> Self {
        self.game_id.insert(resolver, id.into());
        self
    }

    /// Adds a ROM hash, replacing any of the same algorithm.
    ///
    /// The list stays ascending by tag, which is the order the format writes it in, so hashes can
    /// be added in whatever order a producer computed them.
    #[must_use]
    pub fn rom_hash(mut self, hash: HashValue) -> Self {
        self.rom_hashes.retain(|existing| existing.algorithm() != hash.algorithm());
        let at = self.rom_hashes.partition_point(|existing| existing.tag() < hash.tag());
        self.rom_hashes.insert(at, hash);
        self
    }

    /// Sets the original ROM filename or stem.
    #[must_use]
    pub fn rom_filename(mut self, rom_filename: impl Into<String>) -> Self {
        self.rom_filename = Some(rom_filename.into());
        self
    }

    /// Sets the serial out of the ROM header.
    #[must_use]
    pub fn serial(mut self, serial: impl Into<String>) -> Self {
        self.serial = Some(serial.into());
        self
    }

    /// Sets the best-known title.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Sets which system's release these hints identify.
    #[must_use]
    pub fn system(mut self, system: impl Into<Option<Slug>>) -> Self {
        self.system = system.into();
        self
    }

    /// Puts an extension value under its key: a clue none of the fields names.
    #[must_use]
    pub fn extension<T: Extension>(mut self, value: T) -> Self {
        self.extensions.insert(value);
        self
    }

    /// Replaces every extension key with these.
    #[must_use]
    pub fn extensions(mut self, extensions: Extensions) -> Self {
        self.extensions = extensions;
        self
    }
}

/// A game's id in one catalog, in whichever form that catalog publishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameId {
    /// An integer id.
    Uint(u64),
    /// A string id.
    Text(String),
}

impl From<u64> for GameId {
    fn from(id: u64) -> Self {
        GameId::Uint(id)
    }
}

impl From<String> for GameId {
    fn from(id: String) -> Self {
        GameId::Text(id)
    }
}

impl From<&str> for GameId {
    fn from(id: &str) -> Self {
        GameId::Text(id.to_owned())
    }
}

/// Who produced some bytes.
///
/// The same map attaches in two places: on the header it names the producer that assembled the
/// bundle and serves as the default for every part, and on a part it names that part's own
/// producer. Provenance belongs to each save, not just to the file around it — a bundle can hold
/// one save read from a real cartridge and another exported by an emulator.
///
/// `platform`, `app` and `core` are three fields because each comes apart from the others. One
/// app runs many cores and ships on many platforms: RetroArch running mGBA on a muOS handheld is
/// `platform: muos`, `app: retroarch`, `core: mgba`, and the same game on its Gambatte core
/// differs only in `core`. A device whose firmware loads cores itself, such as the Analogue
/// Pocket, is the app, with no platform beneath it. A producer that runs no core — a cartridge
/// reader, a flashcart, a service — leaves `core` out.
///
/// All three take the same rule. A name listed in the field's registry **must** be written as its
/// slug, and one with no entry is a reverse-DNS name its owner mints. A tool reporting what it
/// *observed* leaves out a field it has no entry for rather than mint a name in a namespace it
/// does not hold.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct Source {
    /// What kind of producer read the bytes: `console`, `emulator`, `cartridge-reader`,
    /// `flashcart` or `service`. Spec-owned; a producer may not mint one.
    pub device_kind: Option<Slug>,
    /// An opaque stable identifier for the specific device or install. Should carry no personal
    /// information.
    pub fingerprint: Option<String>,
    /// The producing software or device: a frontend that loads cores, an FPGA device, a
    /// standalone emulator, or a producer that runs no core at all.
    ///
    /// An app listed in the Apps registry **must** write its slug rather than a reverse-DNS name,
    /// even when it holds a domain. RetroArch is `retroarch`, never `com.libretro.retroarch`.
    ///
    /// Under 0.3 this held a core's slug. An `app` of `mgba` now means an app, and the core
    /// belongs in [`core`](Source::core).
    pub app: Option<Name>,
    /// The version of `app`, in whatever scheme that app uses.
    pub app_version: Option<String>,
    /// The emulator core `app` ran to produce the bytes, for an app that runs one.
    ///
    /// A core listed in the Emulator Cores registry **must** write its slug, so mGBA is `mgba`,
    /// never `io.mgba`. Where a core also exists as a standalone emulator the slug covers both,
    /// since the engine is the same.
    pub core: Option<Name>,
    /// The version of `core`, in whatever scheme that core uses. A libretro core reports it as
    /// `library_version`.
    pub core_version: Option<String>,
    /// The operating system or firmware `app` ran on: a handheld firmware such as muOS, or a
    /// general-purpose system such as Windows.
    ///
    /// A platform listed in the Platforms registry **must** write its slug. A producer names the
    /// most specific one it knows, so a handheld running KNULLI is `knulli` and not `linux`.
    pub platform: Option<Name>,
    /// The version of `platform`, in whatever scheme that platform uses.
    pub platform_version: Option<String>,
    /// How far the scale this producer's clock anchors are on runs ahead of UTC, in seconds: an
    /// anchor minus this is the instant.
    ///
    /// Most producers stamp an anchor with the host's own Unix time and leave this out. MiSTer
    /// hands its cores local standard time counted as though it were UTC, so a save from a MiSTer
    /// in Pacific time carries -28800, in summer as in winter. Never zero for a scale nobody knows,
    /// since zero claims UTC.
    pub utc_offset: Option<i32>,
    /// Integer keys from a later minor version.
    pub unknown: UnknownKeys,
}

impl Source {
    /// The offsets real zones occupy, -12:00 through +14:00.
    pub const UTC_OFFSETS: std::ops::RangeInclusive<i64> = -43_200..=50_400;

    /// Whether every field is absent.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.device_kind.is_none()
            && self.fingerprint.is_none()
            && self.app.is_none()
            && self.app_version.is_none()
            && self.core.is_none()
            && self.core_version.is_none()
            && self.platform.is_none()
            && self.platform_version.is_none()
            && self.utc_offset.is_none()
            && self.unknown.is_empty()
    }

    /// Sets what kind of producer read the bytes.
    #[must_use]
    pub fn device_kind(mut self, device_kind: impl Into<Option<Slug>>) -> Self {
        self.device_kind = device_kind.into();
        self
    }

    /// Sets the opaque identifier for the device or install.
    #[must_use]
    pub fn fingerprint(mut self, fingerprint: impl Into<String>) -> Self {
        self.fingerprint = Some(fingerprint.into());
        self
    }

    /// Sets the producing software or device.
    #[must_use]
    pub fn app(mut self, app: impl Into<Option<Name>>) -> Self {
        self.app = app.into();
        self
    }

    /// Sets the version of `app`.
    #[must_use]
    pub fn app_version(mut self, app_version: impl Into<String>) -> Self {
        self.app_version = Some(app_version.into());
        self
    }

    /// Sets the emulator core `app` ran.
    #[must_use]
    pub fn core(mut self, core: impl Into<Option<Name>>) -> Self {
        self.core = core.into();
        self
    }

    /// Sets the version of `core`.
    #[must_use]
    pub fn core_version(mut self, core_version: impl Into<String>) -> Self {
        self.core_version = Some(core_version.into());
        self
    }

    /// Sets the operating system or firmware `app` ran on.
    #[must_use]
    pub fn platform(mut self, platform: impl Into<Option<Name>>) -> Self {
        self.platform = platform.into();
        self
    }

    /// Sets the version of `platform`.
    #[must_use]
    pub fn platform_version(mut self, platform_version: impl Into<String>) -> Self {
        self.platform_version = Some(platform_version.into());
        self
    }

    /// Sets how far the scale this producer's clock anchors are on runs ahead of UTC.
    #[must_use]
    pub fn utc_offset(mut self, utc_offset: impl Into<Option<i32>>) -> Self {
        self.utc_offset = utc_offset.into();
        self
    }
}

/// The card a bundle is, when it is one.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Card {
    /// The card's layout: `ps1-mc`, `ps2-mc`, `n64-cpak`, `gc-mc`, `neogeo-mc`, `vmu` or
    /// `saturn-bup`. Spec-owned; a producer may not mint one, because a consumer that does not
    /// know a format cannot rebuild the card and must not try.
    pub format: Slug,
    /// The size of the card's **data area** in bytes, the blocks its filesystem keeps for itself
    /// included: not the room left for saves.
    ///
    /// Never the length of a dump. A PS2 card holds 8388608 bytes of data and dumps to 8650752,
    /// because every 512-byte page carries 16 further bytes of spare area; the two are supposed
    /// to disagree.
    pub capacity: u64,
    /// The card-level bytes belonging to no save, verbatim and opaque.
    ///
    /// A controller pak's label, a Neo Geo card's 64-byte header block, a VMU's colour and icon.
    /// None of it belongs to any save, so splitting a card would otherwise drop it.
    pub system_area: Option<Vec<u8>>,
    /// Integer keys from a later minor version.
    pub unknown: UnknownKeys,
}

impl Card {
    /// A card of this layout and data capacity.
    #[must_use]
    pub fn new(format: Slug, capacity: u64) -> Self {
        Card { format, capacity, system_area: None, unknown: UnknownKeys::new() }
    }

    /// Sets the card-level bytes belonging to no save.
    #[must_use]
    pub fn system_area(mut self, system_area: impl Into<Vec<u8>>) -> Self {
        self.system_area = Some(system_area.into());
        self
    }
}

/// What role a part's bytes play.
///
/// Absent on the wire means [`Save`](PartKind::Save), which is the vast majority of parts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub enum PartKind {
    /// An in-game save: what a game wrote to its medium. The default, and never written out.
    #[default]
    Save,
    /// A save state's own data, as the core that took it loads it.
    ///
    /// Only in a [state](crate::Shape::State), which holds exactly one. It names no
    /// `content_type`, since the data has no media type, and takes `slot` and nothing else of a
    /// part's addressing: the slot is the number the emulator gave the state.
    State,
    /// An image of the game's screen, `image/png` or `image/jpeg`.
    ///
    /// Only in a [state](crate::Shape::State), which holds at most one, or as the one part of a
    /// [screenshot](crate::Shape::Screenshot). `content_type` is required, and the part takes no
    /// addressing at all.
    Screenshot,
    /// A complete memory-card image, kept whole instead of split into its saves.
    CardImage,
    /// The payload is itself a complete bundle. This is how a card holds its saves.
    Bundle,
    /// One file or directory on a card that belongs to the card or the console, not to a game.
    ///
    /// A PS2's network settings and browser history are ordinary entries in its filesystem, which
    /// no game wrote. They are not saves, so they are not nested bundles: a part per entry, its
    /// [`path`](Part::path) the entry's place on the card and its [`dirent`](Part::dirent) the
    /// entry, with a directory's payload empty and coming before what it holds. Only in a
    /// [card](crate::Shape::Card), and never naming a game: the header's does not describe it
    /// either, even on a card of one game.
    System,
    /// Anything else binary. `content_type` should be set.
    Aux,
    /// A kind this crate does not know.
    ///
    /// Handled as [`Aux`](PartKind::Aux) — never drop a part because you do not know what it is.
    Other(Name),
}

impl PartKind {
    /// The kind a name denotes, mapping the six the spec writes and keeping anything else.
    #[must_use]
    pub fn from_name(name: Name) -> Self {
        match name.as_str() {
            "state" => PartKind::State,
            "screenshot" => PartKind::Screenshot,
            "card-image" => PartKind::CardImage,
            "bundle" => PartKind::Bundle,
            "system" => PartKind::System,
            "aux" => PartKind::Aux,
            _ => PartKind::Other(name),
        }
    }

    /// The name this kind is written as, or `None` for the default.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            PartKind::Save => None,
            PartKind::State => Some("state"),
            PartKind::Screenshot => Some("screenshot"),
            PartKind::CardImage => Some("card-image"),
            PartKind::Bundle => Some("bundle"),
            PartKind::System => Some("system"),
            PartKind::Aux => Some("aux"),
            PartKind::Other(name) => Some(name.as_str()),
        }
    }

    /// Whether a consumer should treat this part as auxiliary data.
    ///
    /// True for [`Aux`](PartKind::Aux) and for any kind this crate does not know, which is the
    /// rule that keeps an unfamiliar kind from being dropped.
    #[must_use]
    pub fn is_aux(&self) -> bool {
        matches!(self, PartKind::Aux | PartKind::Other(_))
    }
}

/// One typed blob, and everything said about it.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Part {
    /// A stable identifier within the bundle. Parts are stored in ascending `id` order, always.
    ///
    /// Ids are never reused: a part removed from a bundle takes its `id` with it, so a stored
    /// reference dangles rather than silently pointing at something else.
    pub id: u64,
    /// What role these bytes play.
    pub kind: PartKind,
    /// Which socket these bytes came out of, not what medium they are on.
    ///
    /// Absent means `primary`. A consumer meeting a role it does not recognise **must not** guess
    /// which socket is meant: restoring a controller pak's save into a cartridge slot is worse
    /// than declining to restore it.
    pub role: Option<Slug>,
    /// Where these bytes sat in the container they came from, as a relative path.
    ///
    /// On a card's `bundle` part this is the name the card's directory holds for that save,
    /// which is what tells two saves of one game apart.
    pub path: Option<String>,
    /// The index this part occupied in whatever container it came out of.
    ///
    /// Display order, not an address. A writer that packs the parts into different slots has not
    /// done anything wrong.
    pub slot: Option<u64>,
    /// That container's own directory entry for this part, verbatim and fully opaque.
    ///
    /// This specification never says what a byte inside it means, which is what keeps a
    /// card-format parser out of the container.
    pub dirent: Option<Vec<u8>>,
    /// The media type of the payload.
    pub content_type: Option<String>,
    /// SHA-256 over the payload.
    ///
    /// A decoder refuses a part whose payload does not hash to it, and so does
    /// [`to_vec`](Bundle::to_vec): [`Part::new`] computes it, and a caller that replaces
    /// [`payload`](Part::payload) by hand recomputes it with [`Part::rehash`].
    pub sha256: HashValue,
    /// Who produced this part's bytes, when that differs from the bundle's source.
    pub source: Option<Source>,
    /// Which game this part's bytes belong to, when that differs from the bundle's.
    pub game: Option<Game>,
    /// An index copy of a nested bundle's `system`. Meaningless on a part that is not a bundle.
    pub system: Option<Slug>,
    /// Present when this payload is bound to the console, account or medium it came from.
    ///
    /// Its presence is what a consumer acts on; the value only names what the payload is bound
    /// to, so a consumer that has never seen the value still knows not to treat it as portable.
    pub binding: Option<Slug>,
    /// What a bound payload is bound to, by the identifiers its system binds the bytes with.
    ///
    /// Only beside [`binding`](Part::binding), and only with the identifiers that binding names.
    pub bound_to: Option<BoundTo>,
    /// The ratio a screenshot shows at, width over height. Only on a `screenshot` part.
    ///
    /// The image keeps its own pixels: a SNES frame is 256 by 224 and showed at 4:3, so its part
    /// holds the 256 by 224 image and `[4, 3]`. Absent means the producer does not know.
    pub aspect: Option<Aspect>,
    /// The bytes, inline and uncompressed: the format compresses nothing.
    pub payload: Vec<u8>,
    /// Extension keys, flat alongside the integer ones.
    pub extensions: Extensions,
    /// Integer keys from a later minor version.
    pub unknown: UnknownKeys,
}

impl Part {
    /// Builds an ordinary save part around some bytes, computing its digest.
    #[must_use]
    pub fn new(id: u64, payload: impl Into<Vec<u8>>) -> Self {
        let bytes = payload.into();
        Part {
            id,
            kind: PartKind::Save,
            role: None,
            path: None,
            slot: None,
            dirent: None,
            content_type: None,
            sha256: HashValue::sha256_of(&bytes),
            source: None,
            game: None,
            system: None,
            binding: None,
            bound_to: None,
            aspect: None,
            payload: bytes,
            extensions: Extensions::new(),
            unknown: UnknownKeys::new(),
        }
    }

    /// The address a consumer names this part by: its role, path and slot together.
    ///
    /// No two parts of one kind in a bundle may share it, because those three are how a part is
    /// named to a user and matched against a target. Parts of different kinds never clash, so a
    /// state part and its screenshot need no address at all.
    #[must_use]
    pub fn address(&self) -> (Option<&Slug>, Option<&str>, Option<u64>) {
        (self.role.as_ref(), self.path.as_deref(), self.slot)
    }

    /// Sets what role these bytes play.
    #[must_use]
    pub fn kind(mut self, kind: PartKind) -> Self {
        self.kind = kind;
        self
    }

    /// Sets which socket these bytes came out of.
    #[must_use]
    pub fn role(mut self, role: impl Into<Option<Slug>>) -> Self {
        self.role = role.into();
        self
    }

    /// Sets where these bytes sat in the container they came from.
    #[must_use]
    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// Sets the index this part occupied in its container.
    #[must_use]
    pub fn slot(mut self, slot: impl Into<Option<u64>>) -> Self {
        self.slot = slot.into();
        self
    }

    /// Sets the container's own directory entry for this part, verbatim.
    #[must_use]
    pub fn dirent(mut self, dirent: impl Into<Vec<u8>>) -> Self {
        self.dirent = Some(dirent.into());
        self
    }

    /// Sets the media type of the payload.
    #[must_use]
    pub fn content_type(mut self, content_type: impl Into<String>) -> Self {
        self.content_type = Some(content_type.into());
        self
    }

    /// Sets who produced this part's bytes.
    #[must_use]
    pub fn source(mut self, source: impl Into<Option<Source>>) -> Self {
        self.source = source.into();
        self
    }

    /// Sets which game this part's bytes belong to.
    #[must_use]
    pub fn game(mut self, game: impl Into<Option<Game>>) -> Self {
        self.game = game.into();
        self
    }

    /// Sets the index copy of a nested bundle's `system`.
    #[must_use]
    pub fn system(mut self, system: impl Into<Option<Slug>>) -> Self {
        self.system = system.into();
        self
    }

    /// Sets what the console that wrote this payload bound it to.
    #[must_use]
    pub fn binding(mut self, binding: impl Into<Option<Slug>>) -> Self {
        self.binding = binding.into();
        self
    }

    /// Sets what a bound payload is bound to. It goes beside [`binding`](Part::binding).
    #[must_use]
    pub fn bound_to(mut self, bound_to: impl Into<Option<BoundTo>>) -> Self {
        self.bound_to = bound_to.into();
        self
    }

    /// Sets the ratio a screenshot shows at.
    #[must_use]
    pub fn aspect(mut self, aspect: impl Into<Option<Aspect>>) -> Self {
        self.aspect = aspect.into();
        self
    }

    /// Recomputes [`sha256`](Part::sha256) from the payload, for a caller that replaced it.
    pub fn rehash(&mut self) {
        self.sha256 = HashValue::sha256_of(&self.payload);
    }

    /// Whether [`sha256`](Part::sha256) is the digest of the payload.
    ///
    /// Always so for a part a decoder handed back, since it refuses one that is not.
    #[must_use]
    pub fn verify(&self) -> bool {
        HashValue::sha256_of(&self.payload) == self.sha256
    }

    /// Puts an extension value under its key.
    #[must_use]
    pub fn extension<T: Extension>(mut self, value: T) -> Self {
        self.extensions.insert(value);
        self
    }

    /// Replaces every extension key with these.
    #[must_use]
    pub fn extensions(mut self, extensions: Extensions) -> Self {
        self.extensions = extensions;
        self
    }
}

/// What a bound payload is bound to: the console, the account or the medium, each by the
/// identifier its system binds the bytes with.
///
/// Each is the bytes the system stores that identifier as, which a consumer compares byte for byte
/// with its target's and reads nothing else into. Which of them a part may carry follows from its
/// [`binding`](Part::binding): `device` names the console, `account` the account, `device-account`
/// either or both, and `medium` the medium.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct BoundTo {
    /// Key 0, the console's identifier, such as a Wii's console ID.
    pub device: Option<Vec<u8>>,
    /// Key 1, the account's identifier, such as a PSN account ID.
    pub account: Option<Vec<u8>>,
    /// Key 2, the medium's identifier, such as an amiibo tag's NFC UID.
    pub medium: Option<Vec<u8>>,
    /// Integer keys from a later version.
    pub unknown: UnknownKeys,
}

impl BoundTo {
    /// Names the console.
    #[must_use]
    pub fn device(mut self, id: impl Into<Vec<u8>>) -> Self {
        self.device = Some(id.into());
        self
    }

    /// Names the account.
    #[must_use]
    pub fn account(mut self, id: impl Into<Vec<u8>>) -> Self {
        self.account = Some(id.into());
        self
    }

    /// Names the medium.
    #[must_use]
    pub fn medium(mut self, id: impl Into<Vec<u8>>) -> Self {
        self.medium = Some(id.into());
        self
    }

    /// The keys this names a target under: 0 for the console, 1 for the account, 2 for the medium.
    pub(crate) fn keys(&self) -> impl Iterator<Item = u64> + '_ {
        [(0, &self.device), (1, &self.account), (2, &self.medium)]
            .into_iter()
            .filter(|(_, id)| id.is_some())
            .map(|(key, _)| key)
    }

    /// Whether it names nothing, which the format writes by leaving it out.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys().next().is_none() && self.unknown.is_empty()
    }
}

/// The ratio a picture shows at, as width over height in lowest terms: 4:3 and never 8:6.
///
/// Most systems these specs cover drew pixels that are not square, so a picture's own width and
/// height do not say how wide it looked. A ratio has one spelling, or one screenshot would have
/// two content hashes, so [`new`](Self::new) reduces what it is given and there is no other way to
/// build one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Aspect {
    width: u64,
    height: u64,
}

impl Aspect {
    /// The ratio of `width` to `height`, in lowest terms. `None` where either is zero, which is no
    /// ratio.
    #[must_use]
    pub fn new(width: u64, height: u64) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        let common = gcd(width, height);
        Some(Aspect { width: width / common, height: height / common })
    }

    /// The ratio's width, in lowest terms.
    #[must_use]
    pub fn width(self) -> u64 {
        self.width
    }

    /// The ratio's height, in lowest terms.
    #[must_use]
    pub fn height(self) -> u64 {
        self.height
    }

    /// The ratio of exactly `width` to `height`, as a bundle spells it: `None` where either is
    /// zero or the two share a factor, since those are no ratio and a second spelling of one.
    pub(crate) fn exactly(width: u64, height: u64) -> Option<Self> {
        Self::new(width, height).filter(|aspect| (aspect.width, aspect.height) == (width, height))
    }
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl std::fmt::Display for Aspect {
    /// `4:3`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.width, self.height)
    }
}

impl std::str::FromStr for Aspect {
    type Err = String;

    /// `4:3`, `4/3` or `256x224`, each reduced to lowest terms.
    fn from_str(text: &str) -> Result<Self, String> {
        let wrong = || format!("`{text}` is not a ratio such as 4:3");
        let (width, height) = text.split_once([':', '/', 'x']).ok_or_else(wrong)?;
        let side = |side: &str| side.trim().parse::<u64>().map_err(|_| wrong());
        Aspect::new(side(width)?, side(height)?).ok_or_else(|| format!("`{text}` has a side of no length"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ratio_has_one_spelling_its_lowest_terms() {
        assert_eq!(Aspect::new(8, 6), Aspect::new(4, 3));
        assert_eq!(Aspect::new(256, 224).map(|a| (a.width(), a.height())), Some((8, 7)));
        assert_eq!((Aspect::new(0, 3), Aspect::new(4, 0)), (None, None));
        assert_eq!((Aspect::exactly(4, 3), Aspect::exactly(8, 6)), (Aspect::new(4, 3), None));
        assert_eq!("4:3".parse::<Aspect>().unwrap().to_string(), "4:3");
        assert_eq!("240x160".parse::<Aspect>().unwrap().to_string(), "3:2");
        assert!("4:0".parse::<Aspect>().is_err() && "wide".parse::<Aspect>().is_err());
    }

    #[test]
    fn an_unknown_kind_is_handled_as_aux() {
        // Never drop a part because you do not know what it is.
        let minted = PartKind::from_name(Name::parse("io.mgba.rewind").unwrap());
        assert!(minted.is_aux());
        assert_eq!(minted.as_str(), Some("io.mgba.rewind"));
    }

    #[test]
    fn the_default_kind_is_never_written_out() {
        assert_eq!(PartKind::default(), PartKind::Save);
        assert_eq!(PartKind::Save.as_str(), None);
    }

    #[test]
    fn a_spec_kind_round_trips_through_its_name() {
        for text in ["state", "screenshot", "card-image", "bundle", "system", "aux"] {
            let kind = PartKind::from_name(Name::parse(text).unwrap());
            assert_eq!(kind.as_str(), Some(text));
            assert!(!matches!(kind, PartKind::Other(_)), "{text} should be a known kind");
        }
    }

    #[test]
    fn a_game_holding_only_an_extension_key_is_not_empty() {
        // An empty `game` is malformed, and a map with a key in it is not empty, whichever
        // namespace that key is in.
        let mut game = Game::default();
        assert!(game.is_empty());
        game.extensions.insert_cbor(ReverseDnsName::parse("x.example.revision").unwrap(), CBOR::from(1u64));
        assert!(!game.is_empty());
    }

    #[test]
    fn a_new_part_hashes_its_own_payload() {
        let mut part = Part::new(0, *b"SAVE");
        assert_eq!(part.sha256, HashValue::sha256_of(b"SAVE"));
        assert_eq!(part.payload.len(), 4);
        assert!(part.verify());

        part.payload = b"LOAD".to_vec();
        assert!(!part.verify(), "a payload replaced by hand no longer matches its digest");
        part.rehash();
        assert!(part.verify());
    }
}
