//! Nintendo 3DS saves, in each of the three forms one reaches a producer.
//!
//! A 3DS game keeps its save in an archive, a small file system the console encrypts, and may keep
//! a second one, its extdata, on the SD card. What a producer gets depends on who read it:
//!
//! | Form | What it is | Kept by | Read with |
//! | ---- | ---------- | ------- | --------- |
//! | Files | Each file of the archives, decrypted | Checkpoint, JKSM, Citra, Azahar | [`read_backup`], back with [`write_backup`] |
//! | Card | The game card's save memory, encrypted | GodMode9, cartridge readers | [`read_dump`], back with [`write_dump`] |
//! | SD files | Each file the console keeps on its SD card, encrypted | the SD card itself | [`read_dump`], back with [`write_dump`] |
//!
//! Only the files form opens without the console's keys, so only it moves between consoles and
//! into an emulator. The other two are kept as they were read and go back where they came from: a
//! card's save memory onto a card, the SD files onto the SD card of the console that wrote them.
//! Nothing here turns one form into another, since that takes keys no producer holds.
//!
//! A card's save memory and the SD files of its extdata can be one bundle, which is how a console
//! that runs no homebrew gives up a card game's whole save. The files form never sits beside them.
//!
//! Nothing here touches a file system. A caller walks the directory a backup is in and hands over
//! the files, with their paths inside it.

use one_saves::extension::{ThreeDs, ThreeDsArchive, ThreeDsFormat};
use one_saves::{BoundTo, Bundle, Game, Header, Part, PartKind, Path, Shape, Slug, Source};

use crate::error::{Error, Result};

/// The system a 3DS game's saves are for.
pub const SYSTEM: &str = "3ds";

/// The system a game only a New 3DS runs saves for.
pub const NEW_SYSTEM: &str = "new-3ds";

/// The first segment of every path on a console's SD card that this reads.
pub const SD_ROOT: &str = "Nintendo 3DS";

/// The lengths a `card1` card's flash chip comes in: 128 KiB, 512 KiB and 1 MiB.
pub const CARD1_CHIPS: [usize; 3] = [128 * 1024, 512 * 1024, 1024 * 1024];

/// The `3ds` medium's keys this reads and fills.
const TITLE_ID: u64 = 9;
const CARD: u64 = 16;
const EXTDATA_ID: u64 = 18;
const NEW_3DS: u64 = 19;

/// The title ID's upper half for a game, the one a console keeps saves under.
const GAME_TITLES: &str = "00040000";

/// Which of a game's two archives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    /// The game's save archive.
    Savedata,
    /// Its extdata.
    Extdata,
}

impl ArchiveKind {
    /// The segment a part's path names the archive by.
    #[must_use]
    pub const fn segment(self) -> &'static str {
        match self {
            ArchiveKind::Savedata => "savedata",
            ArchiveKind::Extdata => "extdata",
        }
    }

    /// The archive a path's first segment names.
    #[must_use]
    pub fn from_segment(segment: &str) -> Option<Self> {
        match segment {
            "savedata" => Some(ArchiveKind::Savedata),
            "extdata" => Some(ArchiveKind::Extdata),
            _ => None,
        }
    }
}

/// One file, at its path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// Inside an archive, for the files form; from the SD card's root, for the SD files form.
    pub path: Path,
    /// What it holds.
    pub data: Vec<u8>,
}

impl File {
    /// A file at `path` holding `data`.
    #[must_use]
    pub fn new(path: Path, data: impl Into<Vec<u8>>) -> Self {
        File { path, data: data.into() }
    }
}

/// One archive as a save manager or an emulator keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Archive {
    /// Its files, each at its path inside the archive.
    pub files: Vec<File>,
    /// Its directories holding nothing, which no part can carry.
    pub empty: Vec<Path>,
    /// The format the console created it with, where the producer has it: the file Citra and
    /// Azahar keep it in ([`metadata`]), or what a save manager asked the console for.
    pub format: Option<ThreeDsFormat>,
}

/// A save in the files form: each archive's files, decrypted, as a save manager or an emulator
/// keeps them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Backup {
    /// The game's save archive.
    pub savedata: Option<Archive>,
    /// Its extdata.
    pub extdata: Option<Archive>,
    /// The value the console keeps outside the archive, for a game that checks one. Only a save
    /// manager that asked the console has it.
    pub secure_value: Option<u64>,
}

/// A save as a console that runs no homebrew gives it up: a game card's save memory, and the
/// encrypted files on its SD card.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Dump {
    /// Every byte of the game card's save memory, as a cartridge reader or GodMode9 reads it.
    pub card: Option<Vec<u8>>,
    /// Files off the SD card, each at its path from the card's root, under `Nintendo 3DS`.
    pub sd: Vec<File>,
}

/// How to wrap a 3DS save.
#[derive(Debug, Clone, Default)]
pub struct ThreeDsOptions {
    /// What is known about the game. A `3ds` medium in it names the card, the title and the
    /// extdata, and says whether only a New 3DS runs the game.
    pub game: Option<Game>,
    /// Who produced the files.
    pub source: Option<Source>,
    /// A human-readable note about the bundle.
    pub description: Option<String>,
    /// When the bundle was assembled, in whole epoch seconds.
    pub bundled_at: Option<i64>,
    /// `new-3ds` for a game only a New 3DS runs. Without it, the game's medium says, and
    /// otherwise the save is `3ds`'s.
    pub system: Option<Slug>,
}

/// Reads a save in the files form into a bundle.
///
/// Each file becomes a part whose path is the archive's segment and then the file's path inside
/// it. The parts go in path order, so the same backup makes the same bundle however it was
/// walked. What a part cannot carry, the archives' formats, their empty directories and the
/// secure value, goes in [`ThreeDs`] on the header.
///
/// # Errors
///
/// A backup holding no file; two files at one path; an empty directory that holds something; an
/// extdata archive with a `duplicate_data`, which extdata does not keep, or with no file, which
/// the format has nowhere to say; and options naming a system or medium that is not a 3DS one.
pub fn read_backup(backup: &Backup, options: &ThreeDsOptions) -> Result<Bundle> {
    let system = system_of(options)?;
    let mut parts = Vec::new();
    let mut extension = ThreeDs { secure_value: backup.secure_value, ..ThreeDs::default() };

    for (kind, archive) in
        [(ArchiveKind::Savedata, &backup.savedata), (ArchiveKind::Extdata, &backup.extdata)]
    {
        let Some(archive) = archive else { continue };
        let mut files: Vec<&File> = archive.files.iter().collect();
        files.sort_by(|a, b| a.path.segments().cmp(b.path.segments()));
        if let Some(pair) = files.windows(2).find(|pair| pair[0].path == pair[1].path) {
            return Err(not_convertible(format!("the {} holds {} twice", kind.segment(), pair[0].path)));
        }
        let mut empty = archive.empty.clone();
        empty.sort_by(|a, b| a.segments().cmp(b.segments()));
        empty.dedup();
        for directory in &empty {
            let holds = |path: &Path| path != directory && path.segments().starts_with(directory.segments());
            if files.iter().any(|file| holds(&file.path) || file.path == *directory)
                || empty.iter().any(holds)
            {
                return Err(not_convertible(format!(
                    "{directory} in the {} is listed as empty, and holds something",
                    kind.segment()
                )));
            }
        }
        if kind == ArchiveKind::Extdata {
            if archive.format.is_some_and(|format| format.duplicate_data.is_some()) {
                return Err(not_convertible(
                    "extdata keeps no second copy of its files, so it has no duplicate_data",
                ));
            }
            if files.is_empty() && (archive.format.is_some() || !empty.is_empty()) {
                return Err(not_convertible(
                    "the extdata holds no file, so a bundle has no part to carry its format or directories beside",
                ));
            }
        }
        for file in files {
            let path = Path::new(
                std::iter::once(kind.segment().to_owned()).chain(file.path.segments().iter().cloned()),
            )
            .map_err(|e| not_convertible(format!("{}: {e}", file.path)))?;
            parts.push(Part::new(parts.len() as u64, file.data.clone()).path(path));
        }
        let archive = ThreeDsArchive { format: archive.format, empty };
        if !archive.is_empty() {
            match kind {
                ArchiveKind::Savedata => extension.savedata = Some(archive),
                ArchiveKind::Extdata => extension.extdata = Some(archive),
            }
        }
    }
    if parts.is_empty() {
        return Err(not_convertible("the backup holds no file"));
    }

    let mut header = header_of(options, system);
    if !extension.is_empty() {
        header = header.extension(extension);
    }
    Ok(Bundle::new(header, parts))
}

/// Writes a bundle in the files form back out as the files it holds.
///
/// `aux` parts, a console's system saves among them, are no archive's and are left out.
///
/// # Errors
///
/// A bundle that is not a 3DS save, or whose save is in the card or SD files form, which only the
/// console that holds the keys can read.
pub fn write_backup(bundle: &Bundle) -> Result<Backup> {
    is_three_ds(bundle)?;
    let extension = bundle.header.extensions.get::<ThreeDs>();
    let mut backup =
        Backup { secure_value: extension.and_then(|value| value.secure_value), ..Backup::default() };
    for part in saves(bundle) {
        match part.role.as_ref().map(Slug::as_str) {
            None => {}
            Some(role) => {
                return Err(not_convertible(format!(
                    "this save is in the {} form, which is encrypted under the console's keys; write it with \
                     write_dump",
                    if role == "cartridge" { "card" } else { "SD files" }
                )));
            }
        }
        let path =
            part.path.as_ref().ok_or_else(|| not_convertible(format!("part {} has no path", part.id)))?;
        let (kind, inside) = match path.segments() {
            [first, rest @ ..] if !rest.is_empty() => (
                ArchiveKind::from_segment(first)
                    .ok_or_else(|| not_convertible(format!("{path} is in no archive")))?,
                Path::new(rest.iter().cloned()).map_err(|e| not_convertible(e.to_string()))?,
            ),
            _ => return Err(not_convertible(format!("{path} names an archive and no file in it"))),
        };
        archive_mut(&mut backup, kind).files.push(File::new(inside, part.payload.clone()));
    }
    if let Some(extension) = extension {
        for (kind, archive) in
            [(ArchiveKind::Savedata, &extension.savedata), (ArchiveKind::Extdata, &extension.extdata)]
        {
            if let Some(archive) = archive {
                let into = archive_mut(&mut backup, kind);
                into.format = archive.format;
                into.empty.clone_from(&archive.empty);
            }
        }
    }
    Ok(backup)
}

fn archive_mut(backup: &mut Backup, kind: ArchiveKind) -> &mut Archive {
    match kind {
        ArchiveKind::Savedata => backup.savedata.get_or_insert_with(Archive::default),
        ArchiveKind::Extdata => backup.extdata.get_or_insert_with(Archive::default),
    }
}

/// The size Azahar writes for an extdata archive a game created with no quota: `-1`, in 32 bits.
const NO_QUOTA: u32 = u32::MAX;

/// Reads the format Citra and Azahar keep for an archive: in `00000001.metadata` beside a save
/// archive's folder, and in `metadata` inside an extdata archive's.
///
/// Both files are the 16 bytes of the struct the emulator was handed. The archive's size, the
/// most directories and the most files it holds are little-endian numbers of 32 bits, and
/// `duplicate_data` is the byte after them. The last three bytes are the struct's padding, which
/// neither emulator clears, so they are passed over.
///
/// Extdata keeps no second copy of its files, and the emulators leave its byte unset where a game
/// creates the archive the older way, so on extdata that byte is passed over too. So is the size
/// Azahar writes for an extdata archive given no quota.
///
/// # Errors
///
/// A file too short for the four, or a save archive's whose `duplicate_data` is neither 0 nor 1.
pub fn metadata(kind: ArchiveKind, bytes: &[u8]) -> Result<ThreeDsFormat> {
    let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let corrupt = |why: String| Error::Corrupt { format: "3DS archive's metadata", why };
    let (Some(size), Some(directories), Some(files), Some(&duplicate)) =
        (word(0), word(4), word(8), bytes.get(12))
    else {
        return Err(corrupt(format!("it is {} bytes, and its four fields take 13", bytes.len())));
    };
    match kind {
        ArchiveKind::Savedata => {
            let duplicate_data = match duplicate {
                0 => false,
                1 => true,
                other => return Err(corrupt(format!("duplicate_data reads {other}, not 0 or 1"))),
            };
            Ok(ThreeDsFormat { size: Some(size), directories, files, duplicate_data: Some(duplicate_data) })
        }
        ArchiveKind::Extdata => Ok(ThreeDsFormat {
            size: (size != NO_QUOTA).then_some(size),
            directories,
            files,
            duplicate_data: None,
        }),
    }
}

/// The file Citra and Azahar keep an archive's format in, as [`metadata`] reads it, with its
/// padding cleared. An extdata archive with no size is given Azahar's no-quota size.
///
/// `None` for a save archive's format without its size or `duplicate_data`, since the file has
/// no way to leave either out.
#[must_use]
pub fn metadata_file(kind: ArchiveKind, format: &ThreeDsFormat) -> Option<[u8; 16]> {
    let (size, duplicate) = match kind {
        ArchiveKind::Savedata => (format.size?, u8::from(format.duplicate_data?)),
        ArchiveKind::Extdata => (format.size.unwrap_or(NO_QUOTA), 0),
    };
    let mut file = [0; 16];
    file[0..4].copy_from_slice(&size.to_le_bytes());
    file[4..8].copy_from_slice(&format.directories.to_le_bytes());
    file[8..12].copy_from_slice(&format.files.to_le_bytes());
    file[12] = duplicate;
    Some(file)
}

/// Reads a game card's save memory and SD files into a bundle.
///
/// The card's memory is a part with the role `cartridge`. Each SD file is a part with the role
/// `sd`, bound to the console its path names: the 16 bytes the `<id0>` directory's 32 hexadecimal
/// digits spell. Where the game's `3ds` medium has no title or extdata ID, the paths' are filled
/// in; where it has one, the paths have to agree with it.
///
/// # Errors
///
/// A dump holding nothing; an empty card, or one whose length is not a chip its medium allows; an
/// SD path not under `Nintendo 3DS/<id0>/<id1>/`, or files of two consoles or two games; and
/// options naming a system or medium that is not a 3DS one.
pub fn read_dump(dump: &Dump, options: &ThreeDsOptions) -> Result<Bundle> {
    let system = system_of(options)?;
    let mut options = options.clone();
    let mut parts = Vec::new();

    if let Some(card) = &dump.card {
        check_card(card, options.game.as_ref())?;
        parts.push(Part::new(0, card.clone()).role(slug("cartridge")));
    }

    let mut files: Vec<&File> = dump.sd.iter().collect();
    files.sort_by(|a, b| a.path.segments().cmp(b.path.segments()));
    if let Some(pair) = files.windows(2).find(|pair| pair[0].path == pair[1].path) {
        return Err(not_convertible(format!("the SD card holds {} twice", pair[0].path)));
    }
    let mut device: Option<[u8; 16]> = None;
    let (mut title, mut extdata) = (None, None);
    for file in files {
        let segments = file.path.segments();
        let (id0, rest) = match segments {
            [root, id0, _id1, rest @ ..] if root == SD_ROOT && !rest.is_empty() => (id0, rest),
            _ => {
                return Err(not_convertible(format!(
                    "{} is not a file under {SD_ROOT}/<id0>/<id1>/ on the SD card",
                    file.path
                )));
            }
        };
        let id = device_of_id0(id0)
            .ok_or_else(|| not_convertible(format!("{id0} is not a console's ID0, 32 hexadecimal digits")))?;
        if id == [0; 16] {
            return Err(not_convertible(
                "an ID0 of zeros is an emulator's, Citra's or Azahar's, whose files are decrypted: read them \
                 with read_backup",
            ));
        }
        if device.is_some_and(|device| device != id) {
            return Err(not_convertible("these files are from the SD cards of more than one console"));
        }
        device = Some(id);
        match rest {
            [t, high, low, ..] if t == "title" && high == GAME_TITLES => {
                let id = hex_u32(low).map(|low| (0x0004_0000_u64 << 32) | u64::from(low));
                agree(&mut title, id, "title")?;
            }
            [e, high, id, ..] if e == "extdata" && high == "00000000" => {
                agree(&mut extdata, hex_u32(id).map(u64::from), "extdata")?;
            }
            _ => {}
        }
        parts.push(
            Part::new(parts.len() as u64, file.data.clone())
                .role(slug("sd"))
                .path(file.path.clone())
                .binding(slug("device"))
                .bound_to(BoundTo::default().device(id.to_vec())),
        );
    }
    if parts.is_empty() {
        return Err(not_convertible("the dump holds neither a card's save nor a file off the SD card"));
    }
    fill_medium(&mut options, title, extdata)?;
    Ok(Bundle::new(header_of(&options, system), parts))
}

/// Writes a bundle in the card or SD files form back out, as the card's memory and the files to put
/// back on the SD card of the console that wrote them.
///
/// # Errors
///
/// A bundle that is not a 3DS save, or whose save is in the files form, which goes back with
/// [`write_backup`].
pub fn write_dump(bundle: &Bundle) -> Result<Dump> {
    is_three_ds(bundle)?;
    let mut dump = Dump::default();
    for part in saves(bundle) {
        match part.role.as_ref().map(Slug::as_str) {
            Some("cartridge") => dump.card = Some(part.payload.clone()),
            Some("sd") => {
                let path = part
                    .path
                    .clone()
                    .ok_or_else(|| not_convertible(format!("part {} has no path", part.id)))?;
                dump.sd.push(File::new(path, part.payload.clone()));
            }
            None => {
                return Err(not_convertible(
                    "this save is in the files form, decrypted; write it with write_backup",
                ));
            }
            Some(role) => return Err(not_convertible(format!("a 3DS save has no role {role}"))),
        }
    }
    Ok(dump)
}

/// Whether an `<id0>` names no console: Citra and Azahar keep their SD card's files under one of
/// zeros, decrypted, so a folder under it is the files form.
#[must_use]
pub fn is_emulator_id0(name: &str) -> bool {
    device_of_id0(name) == Some([0; 16])
}

/// The 16 bytes a console's `<id0>` directory names, in the order its 32 hexadecimal digits spell
/// them. `None` for a name that is not 32 such digits.
#[must_use]
pub fn device_of_id0(name: &str) -> Option<[u8; 16]> {
    // `from_str_radix` takes a leading `+`, which no directory name of a console's has.
    if name.len() != 32 || !name.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 16];
    for (byte, pair) in out.iter_mut().zip(name.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(out)
}

/// The `<id0>` directory name a console's 16 bytes spell, in lowercase as a console writes it.
#[must_use]
pub fn id0_of_device(device: &[u8; 16]) -> String {
    use std::fmt::Write as _;
    device.iter().fold(String::with_capacity(32), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// Whether a bundle is a 3DS save, and in which form: `None` where it is not one.
#[must_use]
pub fn form_of(bundle: &Bundle) -> Option<Form> {
    is_three_ds(bundle).ok()?;
    let mut roles = saves(bundle).map(|part| part.role.as_ref().map(Slug::as_str));
    match roles.next()? {
        None => Some(Form::Files),
        Some("cartridge" | "sd") => Some(Form::Dump),
        Some(_) => None,
    }
}

/// Which way a 3DS save goes back out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// The files form, through [`write_backup`].
    Files,
    /// The card or SD files form, or both, through [`write_dump`].
    Dump,
}

fn saves(bundle: &Bundle) -> impl Iterator<Item = &Part> {
    bundle.parts.iter().filter(|part| part.kind == PartKind::Save)
}

fn is_three_ds(bundle: &Bundle) -> Result<()> {
    let system = bundle.header.system.as_ref().map(Slug::as_str);
    if *bundle.shape() != Shape::Save || !matches!(system, Some(SYSTEM | NEW_SYSTEM)) {
        return Err(not_convertible("this bundle is not a 3DS save"));
    }
    Ok(())
}

/// Checks a card's save memory against what its medium says of the card.
fn check_card(card: &[u8], game: Option<&Game>) -> Result<()> {
    if card.is_empty() {
        return Err(not_convertible("the card's save memory is zero bytes"));
    }
    let Some(medium) = game.and_then(|game| game.medium.as_ref()) else { return Ok(()) };
    if let Some(save) = &medium.save {
        if save.is_empty() {
            return Err(not_convertible(
                "the game's medium says its card has no save memory; its save is all in extdata on the SD card",
            ));
        }
        if !save.iter().any(|memory| memory.size == card.len() as u64) {
            return Err(Error::WrongLength {
                format: "3DS card's save memory",
                expected: "the size its medium gives",
                found: card.len(),
            });
        }
    }
    let card1 = medium.kind_keys.get(&CARD).and_then(|value| value.as_text()) == Some("card1");
    if card1 && !CARD1_CHIPS.contains(&card.len()) {
        return Err(Error::WrongLength {
            format: "card1 card's save chip",
            expected: "128 KiB, 512 KiB or 1 MiB",
            found: card.len(),
        });
    }
    Ok(())
}

/// The system the options name, or the game's medium says, or `3ds`.
fn system_of(options: &ThreeDsOptions) -> Result<Slug> {
    let medium = options.game.as_ref().and_then(|game| game.medium.as_ref());
    if let Some(medium) = medium
        && medium.kind.as_str() != "3ds"
    {
        return Err(not_convertible(format!("the game's medium is a {}, not a 3ds", medium.kind.as_str())));
    }
    let exclusive =
        medium.and_then(|m| m.kind_keys.get(&NEW_3DS)).and_then(|v| v.as_text()) == Some("exclusive");
    match &options.system {
        Some(system) if !matches!(system.as_str(), SYSTEM | NEW_SYSTEM) => {
            Err(not_convertible(format!("a 3DS save's system is 3ds or new-3ds, not {}", system.as_str())))
        }
        Some(system) => Ok(system.clone()),
        None => Ok(slug(if exclusive { NEW_SYSTEM } else { SYSTEM })),
    }
}

fn header_of(options: &ThreeDsOptions, system: Slug) -> Header {
    let mut header = Header::new(Shape::Save)
        .bundled_at(options.bundled_at)
        .system(system)
        .game(options.game.clone())
        .source(options.source.clone());
    header.description.clone_from(&options.description);
    header
}

/// Puts the title and extdata IDs the SD paths name into the game's medium, where it has none, and
/// refuses paths that disagree with the one it has.
fn fill_medium(options: &mut ThreeDsOptions, title: Option<u64>, extdata: Option<u64>) -> Result<()> {
    if title.is_none() && extdata.is_none() {
        return Ok(());
    }
    let game = options.game.get_or_insert_with(Game::default);
    let medium = game.medium.get_or_insert_with(|| one_saves::Medium::new(slug("3ds")));
    for (key, found, what) in [(TITLE_ID, title, "title"), (EXTDATA_ID, extdata, "extdata")] {
        let Some(found) = found else { continue };
        match medium.kind_keys.get(&key).map(|value| u64::try_from(value.clone())) {
            None => {
                medium.kind_keys.insert(key, found.into());
            }
            Some(Ok(known)) if known == found => {}
            Some(_) => {
                return Err(not_convertible(format!(
                    "the SD files are under {what} ID {found:x}, and the game's medium names another"
                )));
            }
        }
    }
    Ok(())
}

/// Keeps the one ID every file names, and refuses a second.
fn agree(seen: &mut Option<u64>, found: Option<u64>, what: &str) -> Result<()> {
    let Some(found) = found else { return Ok(()) };
    match seen {
        Some(seen) if *seen != found => {
            Err(not_convertible(format!("these SD files are of more than one game's {what}")))
        }
        _ => {
            *seen = Some(found);
            Ok(())
        }
    }
}

fn hex_u32(text: &str) -> Option<u32> {
    (text.len() == 8 && text.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(text, 16).ok())
        .flatten()
}

fn slug(text: &str) -> Slug {
    Slug::parse(text).expect("a slug this module names")
}

fn not_convertible(why: impl Into<String>) -> Error {
    Error::NotConvertible(why.into())
}

#[cfg(test)]
mod tests {
    use one_saves::{Medium, Memory, MemoryType};

    use super::*;

    const ID0: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f90";

    fn path(segments: &[&str]) -> Path {
        Path::new(segments.iter().copied()).unwrap()
    }

    fn sd(rest: &[&str], data: &[u8]) -> File {
        let mut segments = vec![SD_ROOT, ID0, "00112233445566778899aabbccddeeff"];
        segments.extend_from_slice(rest);
        File::new(path(&segments), data)
    }

    /// Dragon Quest VIII's JKSM extdata backup, which keeps an empty directory.
    fn backup() -> Backup {
        Backup {
            savedata: Some(Archive {
                files: vec![File::new(path(&["main"]), [1, 2, 3]), File::new(path(&["dq8", "sys"]), [4])],
                empty: Vec::new(),
                format: Some(ThreeDsFormat {
                    size: Some(0x80000),
                    directories: 10,
                    files: 10,
                    duplicate_data: Some(true),
                }),
            }),
            extdata: Some(Archive {
                files: vec![File::new(path(&["HONEY001", "data"]), [5; 16])],
                empty: vec![path(&["HONEY000"])],
                format: None,
            }),
            secure_value: Some(0x0123_4567_89AB_CDEF),
        }
    }

    #[test]
    fn a_backup_round_trips_and_conforms() {
        let bundle = read_backup(&backup(), &ThreeDsOptions::default()).unwrap();
        let paths: Vec<String> = bundle.parts.iter().map(|p| p.path.as_ref().unwrap().to_string()).collect();
        assert_eq!(paths, ["savedata/dq8/sys", "savedata/main", "extdata/HONEY001/data"]);
        assert!(bundle.parts.iter().all(|p| p.role.is_none() && p.binding.is_none()));
        assert_eq!(bundle.header.system.as_ref().unwrap().as_str(), "3ds");
        let read = Bundle::from_slice(&bundle.to_vec().unwrap()).unwrap();
        assert_eq!(form_of(&read), Some(Form::Files));

        let mut expected = backup();
        expected.savedata.as_mut().unwrap().files.reverse();
        assert_eq!(write_backup(&read).unwrap(), expected);
    }

    #[test]
    fn a_backup_that_says_nothing_more_carries_no_extension() {
        let backup = Backup {
            savedata: Some(Archive { files: vec![File::new(path(&["main"]), [0])], ..Archive::default() }),
            ..Backup::default()
        };
        let bundle = read_backup(&backup, &ThreeDsOptions::default()).unwrap();
        assert!(bundle.header.extensions.get::<ThreeDs>().is_none());
        assert_eq!(write_backup(&bundle).unwrap(), backup);
    }

    #[test]
    fn a_backup_is_refused_where_it_cannot_be_carried() {
        let options = ThreeDsOptions::default();
        assert!(read_backup(&Backup::default(), &options).is_err(), "no file");

        let mut twice = backup();
        twice.savedata.as_mut().unwrap().files.push(File::new(path(&["main"]), [9]));
        assert!(read_backup(&twice, &options).is_err(), "one path twice");

        let mut holding = backup();
        holding.extdata.as_mut().unwrap().empty.push(path(&["HONEY001"]));
        assert!(read_backup(&holding, &options).is_err(), "an empty directory holding a file");

        let mut duplicated = backup();
        duplicated.extdata.as_mut().unwrap().format =
            Some(ThreeDsFormat { size: None, directories: 1, files: 1, duplicate_data: Some(false) });
        assert!(read_backup(&duplicated, &options).is_err(), "duplicate_data on extdata");

        let mut bare = backup();
        bare.extdata.as_mut().unwrap().files.clear();
        assert!(read_backup(&bare, &options).is_err(), "extdata with only an empty directory");

        let gba = ThreeDsOptions { system: Some(slug("gba")), ..ThreeDsOptions::default() };
        assert!(read_backup(&backup(), &gba).is_err(), "another system");
        let medium = Game::default().medium(Medium::new(slug("nds")));
        assert!(read_backup(&backup(), &ThreeDsOptions { game: Some(medium), ..options }).is_err());
    }

    #[test]
    fn a_new_3ds_exclusive_is_a_new_3ds_save() {
        let medium = Medium::new(slug("3ds")).kind_key(NEW_3DS, "exclusive");
        let options =
            ThreeDsOptions { game: Some(Game::default().medium(medium)), ..ThreeDsOptions::default() };
        let bundle = read_backup(&backup(), &options).unwrap();
        assert_eq!(bundle.header.system.as_ref().unwrap().as_str(), "new-3ds");
        bundle.to_vec().unwrap();
    }

    /// The 16 bytes Citra and Azahar write, padding and all.
    fn metadata_bytes(size: u32, directories: u32, files: u32, duplicate: u8, padding: [u8; 3]) -> Vec<u8> {
        let mut file = Vec::new();
        for word in [size, directories, files] {
            file.extend_from_slice(&word.to_le_bytes());
        }
        file.push(duplicate);
        file.extend_from_slice(&padding);
        file
    }

    #[test]
    fn citra_metadata_is_the_format() {
        // The padding after `duplicate_data` is whatever was on the emulator's stack.
        let mut file = metadata_bytes(0x8_0000, 10, 12, 1, [0xA5, 0x7F, 0x01]);
        let format =
            ThreeDsFormat { size: Some(0x8_0000), directories: 10, files: 12, duplicate_data: Some(true) };
        assert_eq!(metadata(ArchiveKind::Savedata, &file).unwrap(), format);
        assert_eq!(metadata(ArchiveKind::Savedata, &file[..13]).unwrap(), format);
        assert!(metadata(ArchiveKind::Savedata, &file[..12]).is_err());
        file[12] = 2;
        assert!(metadata(ArchiveKind::Savedata, &file).is_err());

        let format =
            ThreeDsFormat { size: Some(0x10_0000), directories: 30, files: 40, duplicate_data: None };
        assert_eq!(
            metadata(ArchiveKind::Extdata, &metadata_bytes(0x10_0000, 30, 40, 0, [0; 3])).unwrap(),
            format
        );
        // A game creating extdata the older way gives it no quota, and leaves the byte unset.
        assert_eq!(
            metadata(ArchiveKind::Extdata, &metadata_bytes(u32::MAX, 30, 40, 0xCC, [0xCC; 3])).unwrap(),
            ThreeDsFormat { size: None, ..format }
        );
    }

    #[test]
    fn citra_metadata_is_written_back() {
        let format =
            ThreeDsFormat { size: Some(0x8_0000), directories: 10, files: 12, duplicate_data: Some(true) };
        let file = metadata_file(ArchiveKind::Savedata, &format).unwrap();
        assert_eq!(file.to_vec(), metadata_bytes(0x8_0000, 10, 12, 1, [0; 3]));
        assert_eq!(metadata(ArchiveKind::Savedata, &file).unwrap(), format);
        assert_eq!(metadata_file(ArchiveKind::Savedata, &ThreeDsFormat { size: None, ..format }), None);
        assert_eq!(
            metadata_file(ArchiveKind::Savedata, &ThreeDsFormat { duplicate_data: None, ..format }),
            None
        );

        let format = ThreeDsFormat { size: None, directories: 30, files: 40, duplicate_data: None };
        let file = metadata_file(ArchiveKind::Extdata, &format).unwrap();
        assert_eq!(file.to_vec(), metadata_bytes(u32::MAX, 30, 40, 0, [0; 3]));
        assert_eq!(metadata(ArchiveKind::Extdata, &file).unwrap(), format);
    }

    #[test]
    fn a_console_dump_is_bound_to_its_console_and_names_its_game() {
        let dump = Dump {
            card: Some(vec![0xFF; 512 * 1024]),
            sd: vec![
                sd(&["extdata", "00000000", "00001132", "00000000", "00000002"], &[2]),
                sd(&["extdata", "00000000", "00001132", "00000000", "00000001"], &[1]),
            ],
        };
        let medium = Medium::new(slug("3ds"))
            .kind_key(CARD, "card1")
            .memory(Memory::new(MemoryType::Flash, 512 * 1024));
        let options =
            ThreeDsOptions { game: Some(Game::default().medium(medium)), ..ThreeDsOptions::default() };
        let bundle = read_dump(&dump, &options).unwrap();
        assert_eq!(bundle.parts[0].role.as_ref().unwrap().as_str(), "cartridge");
        assert!(bundle.parts[0].path.is_none() && bundle.parts[0].binding.is_none());
        let sd_part = &bundle.parts[1];
        assert_eq!(sd_part.role.as_ref().unwrap().as_str(), "sd");
        assert_eq!(sd_part.binding.as_ref().unwrap().as_str(), "device");
        let device = sd_part.bound_to.as_ref().unwrap().device.as_ref().unwrap();
        assert_eq!(device[..4], [0xA1, 0xB2, 0xC3, 0xD4]);
        assert_eq!(id0_of_device(device.as_slice().try_into().unwrap()), ID0);
        let medium = bundle.header.game.as_ref().unwrap().medium.as_ref().unwrap();
        assert_eq!(medium.kind_keys.get(&EXTDATA_ID), Some(&0x1132u64.into()));

        let read = Bundle::from_slice(&bundle.to_vec().unwrap()).unwrap();
        assert_eq!(form_of(&read), Some(Form::Dump));
        let mut expected = dump;
        expected.sd.reverse();
        assert_eq!(write_dump(&read).unwrap(), expected);
        assert!(write_backup(&read).is_err());
    }

    #[test]
    fn sd_files_name_the_title_they_are_under() {
        let dump = Dump {
            card: None,
            sd: vec![sd(&["title", "00040000", "00113200", "data", "00000001.sav"], &[7; 32])],
        };
        let bundle = read_dump(&dump, &ThreeDsOptions::default()).unwrap();
        let medium = bundle.header.game.as_ref().unwrap().medium.as_ref().unwrap();
        assert_eq!(medium.kind_keys.get(&TITLE_ID), Some(&0x0004_0000_0011_3200u64.into()));
        bundle.to_vec().unwrap();

        let other = Medium::new(slug("3ds")).kind_key(TITLE_ID, 0x0004_0000_0005_5D00u64);
        let options =
            ThreeDsOptions { game: Some(Game::default().medium(other)), ..ThreeDsOptions::default() };
        assert!(read_dump(&dump, &options).is_err(), "a title the medium does not name");
    }

    #[test]
    fn a_dump_is_refused_where_it_cannot_be_carried() {
        let options = ThreeDsOptions::default();
        assert!(read_dump(&Dump::default(), &options).is_err(), "nothing");
        assert!(
            read_dump(&Dump { card: Some(Vec::new()), sd: Vec::new() }, &options).is_err(),
            "an empty card"
        );

        let card1 = Medium::new(slug("3ds")).kind_key(CARD, "card1");
        let card1 = ThreeDsOptions { game: Some(Game::default().medium(card1)), ..ThreeDsOptions::default() };
        let odd = Dump { card: Some(vec![0; 300_000]), sd: Vec::new() };
        assert!(read_dump(&odd, &card1).is_err(), "a length no card1 chip has");
        assert!(read_dump(&odd, &options).is_ok(), "any length, where nothing says the card");

        let none = Medium::new(slug("3ds")).save(Vec::new());
        let none = ThreeDsOptions { game: Some(Game::default().medium(none)), ..ThreeDsOptions::default() };
        assert!(read_dump(&Dump { card: Some(vec![0; 128 * 1024]), sd: Vec::new() }, &none).is_err());

        let loose = Dump { card: None, sd: vec![File::new(path(&["JKSV", "Saves", "main"]), [0])] };
        assert!(read_dump(&loose, &options).is_err(), "not from the SD card's root");
        let short = Dump { card: None, sd: vec![File::new(path(&[SD_ROOT, ID0, "id1"]), [0])] };
        assert!(read_dump(&short, &options).is_err(), "a directory, not a file under it");
        let zeros = "00000000000000000000000000000000";
        let citra =
            Dump { card: None, sd: vec![File::new(path(&[SD_ROOT, zeros, zeros, "title", "x"]), [0])] };
        assert!(read_dump(&citra, &options).is_err(), "an emulator's decrypted files");
        assert!(is_emulator_id0(zeros) && !is_emulator_id0(ID0));
        let bad_id0 = Dump { card: None, sd: vec![File::new(path(&[SD_ROOT, "private", "id1", "x"]), [0])] };
        assert!(read_dump(&bad_id0, &options).is_err(), "not an ID0");

        let mut two = sd(&["extdata", "00000000", "00001132", "00000000", "00000001"], &[1]);
        let mut segments = two.path.segments().to_vec();
        segments[1] = "00000000000000000000000000000000".into();
        two.path = Path::new(segments).unwrap();
        let consoles =
            Dump { card: None, sd: vec![sd(&["extdata", "00000000", "00001132", "x"], &[0]), two] };
        assert!(read_dump(&consoles, &options).is_err(), "two consoles");
    }

    #[test]
    fn each_form_goes_back_out_its_own_way_alone() {
        let files = read_backup(&backup(), &ThreeDsOptions::default()).unwrap();
        let said = write_dump(&files).unwrap_err().to_string();
        assert!(said.contains("files form"), "{said}");

        let sd_only = Dump {
            card: None,
            sd: vec![sd(&["title", "00040000", "00113200", "data", "00000001.sav"], &[1])],
        };
        let sd_only = read_dump(&sd_only, &ThreeDsOptions::default()).unwrap();
        let said = write_backup(&sd_only).unwrap_err().to_string();
        assert!(said.contains("SD files form"), "{said}");

        // A system save rides as `aux`, which is no archive's and goes back out with neither.
        let mut with_aux = files.clone();
        with_aux.parts.push(Part::new(9, [0]).kind(PartKind::Aux).filename(path(&["00010011.sav"])));
        assert_eq!(write_backup(&with_aux).unwrap(), write_backup(&files).unwrap());

        // Not a 3DS save at all.
        let gba =
            Bundle::new(Header::new(Shape::Save).system(slug("gba")), vec![Part::new(0, vec![0; 32_768])]);
        assert_eq!(form_of(&gba), None);
        assert!(write_backup(&gba).is_err() && write_dump(&gba).is_err());

        // A system named outright wins over a medium that says nothing of the New 3DS.
        let new = ThreeDsOptions { system: Some(slug("new-3ds")), ..ThreeDsOptions::default() };
        assert_eq!(read_backup(&backup(), &new).unwrap().header.system.unwrap().as_str(), "new-3ds");
    }

    #[test]
    fn id0_is_its_digits_in_order() {
        assert_eq!(device_of_id0("000102030405060708090a0b0c0d0e0f").unwrap()[15], 0x0F);
        assert_eq!(device_of_id0("000102030405060708090A0B0C0D0E0F").unwrap()[10], 0x0A);
        assert!(device_of_id0("000102030405060708090a0b0c0d0e0").is_none());
        assert!(device_of_id0("zz0102030405060708090a0b0c0d0e0f").is_none());
        assert!(device_of_id0("+0102030405060708090a0b0c0d0e0f0").is_none());
    }
}
