//! Wii saves, in each of the two forms one reaches a producer.
//!
//! A Wii keeps its saves in the NAND storage inside the console, in a directory for each title,
//! `title/<high>/<low>/data/`, whose name is the title ID. A disc game, a download and a channel all
//! keep theirs the same way.
//!
//! | Form | What it is | Kept by |
//! | ---- | ---------- | ------- |
//! | Files | Each file of the title's directory, as the game reads it | Dolphin, SaveGame Manager GX |
//! | Export | `data.bin`, the file a console writes when it copies a save to an SD card | the Wii Menu, Dolphin, SaveGame Manager GX |
//!
//! [`read`] makes a bundle of either and [`write`](write()) gives back the form it holds. An export
//! holds the same files, encrypted under a key every Wii shares, and [`open_export`] takes them out.
//! That is the form to prefer: the console signs each export with a new key, so two exports of one
//! save never hash alike, and an export names the console that wrote it. Nothing here goes the other
//! way, since an export is signed with a console's own key.
//!
//! Some games keep files of their own on the SD card, as Super Smash Bros. Brawl keeps its stages.
//! They ride beside either form, as [`WiiSave::sd`].
//!
//! A Virtual Console title keeps another system's save memory in one of its files. Left there it is
//! a Wii's save, since a Wii is what loads it. Taken out it is the other system's, which
//! [`virtual_console_file`] and [`n64::wrap_virtual_console`](crate::n64::wrap_virtual_console) do.
//!
//! Nothing here touches a file system. A caller walks the directory a save is in and hands over the
//! files, with their paths inside it.

use std::collections::BTreeMap;

use one_saves::extension::{Wii, WiiAccess, WiiPermissions};
use one_saves::{Bundle, Game, Header, Medium, Name, Part, PartKind, Path, Shape, Slug, Source};
use one_saves_registry::{apps, cores, platforms};

use crate::error::{Error, Result};

/// The system a Wii title's saves are for.
pub const SYSTEM: &str = "wii";

/// The role of a file from the SD card, an export included.
const SD: &str = "sd";

/// The file the Wii Menu lists a save by: its title, its subtitle, its banner and its icon.
pub const BANNER: &str = "banner.bin";

/// The `wii` medium's keys this reads and fills.
const GAME_CODE: u64 = 9;
const TITLE_ID: u64 = 14;

/// The upper halves of the title IDs of games that come on a disc.
const DISC_TITLES: [u32; 2] = [0x0001_0000, 0x0001_0004];

/// What an export is called, for error messages.
const EXPORT: &str = "Wii save export";

/// How long an export's encrypted header is, with the room it keeps for `banner.bin`.
const HEADER_LEN: usize = 0xF0C0;

/// What the plain header after it begins with: its own length, `Bk` and its version.
const BACKUP_MAGIC: [u8; 8] = [0, 0, 0, 0x70, b'B', b'k', 0, 1];

/// Where the title ID is in plain text.
const EXPORT_TITLE_ID: usize = 0xF120;

/// How far into an export a caller has to read for [`is_export`] and [`export_title_id`] to answer.
pub const EXPORT_PLAIN_END: usize = EXPORT_TITLE_ID + 8;

/// One file of a title's directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// Its path below the title's `data` directory, spelled as the console spells it.
    pub path: Path,
    /// What it holds, decrypted.
    pub data: Vec<u8>,
    /// The permissions the console keeps for it, where the producer read them.
    pub access: Option<WiiAccess>,
}

impl File {
    /// A file at `path` holding `data`, whose permissions nobody read.
    #[must_use]
    pub fn new(path: Path, data: impl Into<Vec<u8>>) -> Self {
        File { path, data: data.into(), access: None }
    }
}

/// The files of a title's directory, and its directories.
///
/// A directory with neither permissions nor anything missing from the files says nothing: one that
/// holds a file is in that file's path. So only an empty one has to be listed without its
/// permissions, and any other listed so is passed over.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Files {
    /// Its files.
    pub files: Vec<File>,
    /// Its directories, with the permissions the console keeps for each, where the producer read
    /// them.
    pub directories: BTreeMap<Path, Option<WiiAccess>>,
}

/// Which form a save is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// The files of the title's directory in NAND.
    Files(Files),
    /// The whole of the `data.bin` a console exports, as it was found.
    Export(Vec<u8>),
}

/// One file a game keeps on the SD card for itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SdFile {
    /// Its path from the SD card's root.
    pub path: Path,
    /// What it holds.
    pub data: Vec<u8>,
}

/// A Wii title's save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WiiSave {
    /// The title's ID, both halves, where the producer knows it. An export gives its own.
    pub title_id: Option<u64>,
    /// The save.
    pub content: Content,
    /// The files its game keeps on the SD card.
    pub sd: Vec<SdFile>,
}

/// How to wrap a Wii save.
#[derive(Debug, Clone, Default)]
pub struct WiiOptions {
    /// What is known about the game. A `wii` medium in it names the title.
    pub game: Option<Game>,
    /// Who produced the files.
    pub source: Option<Source>,
    /// A human-readable note about the bundle.
    pub description: Option<String>,
    /// When the bundle was assembled, in whole epoch seconds.
    pub bundled_at: Option<i64>,
}

/// Reads a save into a bundle.
///
/// In the files form each file is a part of its own, in path order, so the same save makes the same
/// bundle however it was walked. The permissions and the empty directories, which no part can
/// carry, go in [`Wii`] on the header. An export is one part, whole.
///
/// The title ID goes in the game's `wii` medium, with the game code it holds. Where the medium has a
/// title ID already, the two have to agree. The save's name, and its picture in a build with the
/// `icon` feature, come out of `banner.bin`.
///
/// # Errors
///
/// A save holding nothing; two files at one path, or a file where another's directory is; an export
/// that is not one or does not open; a file on the SD card at the path of an export; and options
/// naming a medium that is not a Wii one, or another title.
pub fn read(save: &WiiSave, options: &WiiOptions) -> Result<Bundle> {
    let mut parts = Vec::new();
    let mut extension = Wii::default();
    let mut title_id = save.title_id;
    let banner = match &save.content {
        Content::Files(files) => {
            extension.entries = entries_of(files)?;
            let mut files: Vec<&File> = files.files.iter().collect();
            files.sort_by(|a, b| a.path.cmp(&b.path));
            for file in &files {
                parts.push(Part::new(parts.len() as u64, file.data.clone()).path(file.path.clone()));
            }
            banner_of(files.into_iter()).map(<[u8]>::to_vec)
        }
        Content::Export(bytes) => {
            let id = export_title_id(bytes).ok_or_else(|| Error::NotThisFormat {
                format: EXPORT,
                why: "it has no backup header at 0xF0C0".into(),
            })?;
            if title_id.is_some_and(|known| known != id) {
                return Err(not_convertible(format!("this export is title {id:016x}'s, not the one named")));
            }
            title_id = Some(id);
            parts.push(Part::new(0, bytes.clone()).role(slug(SD)).path(export_path(id)?));
            banner_of_export(bytes)?
        }
    };

    let mut sd: Vec<&SdFile> = save.sd.iter().collect();
    sd.sort_by(|a, b| a.path.cmp(&b.path));
    if let Some(pair) = sd.windows(2).find(|pair| pair[0].path == pair[1].path) {
        return Err(not_convertible(format!("the SD card holds {} twice", pair[0].path)));
    }
    for file in sd {
        if export_code(&file.path).is_some() {
            return Err(not_convertible(format!(
                "{} is where a console puts the export of a whole save, so it is no file of this one's",
                file.path
            )));
        }
        parts.push(Part::new(parts.len() as u64, file.data.clone()).role(slug(SD)).path(file.path.clone()));
    }
    if parts.is_empty() {
        return Err(not_convertible("this save holds no file"));
    }

    let mut header = Header::new(Shape::Save)
        .bundled_at(options.bundled_at)
        .system(slug(SYSTEM))
        .game(game_of(options.game.clone(), title_id)?)
        .source(options.source.clone());
    header.description.clone_from(&options.description);
    if !extension.is_empty() {
        header = header.extension(extension);
    }
    if let Some(banner) = banner {
        if let Some(label) = label_of(&banner) {
            header = header.extension(label);
        }
        #[cfg(feature = "icon")]
        if let Some(icon) = pictures(&banner) {
            header = header.extension(icon);
        }
    }
    Ok(Bundle::new(header, parts))
}

/// Writes a bundle's save back out, in the form it is in.
///
/// `aux` parts, the settings out of a whole NAND among them, are no title's save and are left out.
///
/// # Errors
///
/// A bundle that is not a Wii save, or one with a part no form has a place for.
pub fn write(bundle: &Bundle) -> Result<WiiSave> {
    if !is_wii(bundle) {
        return Err(not_convertible("this bundle is not a Wii save"));
    }
    let mut files = Files::default();
    let mut export = None;
    let mut sd = Vec::new();
    for part in bundle.parts.iter().filter(|part| part.kind == PartKind::Save) {
        let path =
            part.path.clone().ok_or_else(|| not_convertible(format!("part {} has no path", part.id)))?;
        let data = part.payload.clone();
        match part.role.as_ref().map(Slug::as_str) {
            None => files.files.push(File::new(path, data)),
            Some(SD) if export_code(&path).is_some() => export = Some(data),
            Some(SD) => sd.push(SdFile { path, data }),
            Some(role) => return Err(not_convertible(format!("a Wii save has no role {role}"))),
        }
    }
    if let Some(extension) = bundle.header.extensions.get::<Wii>() {
        for (path, access) in &extension.entries {
            match files.files.iter_mut().find(|file| file.path == *path) {
                Some(file) => file.access = *access,
                None => {
                    files.directories.insert(path.clone(), *access);
                }
            }
        }
    }
    let title_id = bundle.header.game.as_ref().and_then(|game| game.medium.as_ref()).and_then(title_id_of);
    let content = export.map_or(Content::Files(files), Content::Export);
    Ok(WiiSave { title_id, content, sd })
}

/// Whether a bundle is a Wii save this module writes back out.
#[must_use]
pub fn is_wii(bundle: &Bundle) -> bool {
    *bundle.shape() == Shape::Save
        && bundle.header.system.as_ref().map(Slug::as_str) == Some(SYSTEM)
        && bundle.parts.iter().any(|part| part.kind == PartKind::Save)
}

/// The part of a bundle that is a console's export, which its path says.
#[must_use]
pub fn export_part(bundle: &Bundle) -> Option<&Part> {
    bundle.parts.iter().find(|part| {
        part.kind == PartKind::Save
            && part.role.as_ref().map(Slug::as_str) == Some(SD)
            && part.path.as_ref().is_some_and(|path| export_code(path).is_some())
    })
}

/// Whether bytes open as the `data.bin` a console exports, which the plain header after the
/// encrypted one says. It takes the first [`EXPORT_PLAIN_END`] bytes of the file to tell.
#[must_use]
pub fn is_export(bytes: &[u8]) -> bool {
    bytes.get(HEADER_LEN..HEADER_LEN + BACKUP_MAGIC.len()) == Some(&BACKUP_MAGIC[..])
}

/// The title an export says it is for, which it gives in plain text. `None` for a file that is not
/// an export.
#[must_use]
pub fn export_title_id(bytes: &[u8]) -> Option<u64> {
    let id = bytes.get(EXPORT_TITLE_ID..EXPORT_PLAIN_END)?;
    is_export(bytes).then(|| u64::from_be_bytes(id.try_into().expect("eight bytes")))
}

/// Where a console puts a title's export on its SD card: `private/wii/title/<code>/data.bin`.
///
/// # Errors
///
/// A title ID whose low half is not four characters a path can hold, which names no directory.
pub fn export_path(title_id: u64) -> Result<Path> {
    let code = halves(title_id).1.to_be_bytes();
    std::str::from_utf8(&code)
        .ok()
        .filter(|code| code.bytes().all(|byte| byte.is_ascii_graphic()))
        .and_then(|code| Path::new(["private", "wii", "title", code, "data.bin"]).ok())
        .ok_or_else(|| not_convertible(format!("title {title_id:016x} has no four-character code")))
}

/// The title's code in the path of an export, or `None` for any other file on the SD card.
fn export_code(path: &Path) -> Option<&str> {
    match path.segments() {
        [private, wii, title, code, data]
            if private == "private"
                && wii == "wii"
                && title == "title"
                && code.chars().count() == 4
                && data == "data.bin" =>
        {
            Some(code)
        }
        _ => None,
    }
}

/// The directory a title's save is in, from the NAND's root: `["title", "00010000", "524d4745",
/// "data"]`.
#[must_use]
pub fn data_directory(title_id: u64) -> [String; 4] {
    let (high, low) = halves(title_id);
    ["title".into(), format!("{high:08x}"), format!("{low:08x}"), "data".into()]
}

/// A title ID's two halves: what kind of title it is, and which.
fn halves(title_id: u64) -> (u32, u32) {
    let bytes = title_id.to_be_bytes();
    let half = |at: usize| u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    (half(0), half(4))
}

/// The title the names of a save's two directories spell, `00010000` and `524d4745`. `None` where
/// either is not eight hexadecimal digits, or the first is no Wii title's.
///
/// A 3DS keeps its titles under directories of the same shape, whose first half begins `0004`.
#[must_use]
pub fn title_id_of_names(high: &str, low: &str) -> Option<u64> {
    let half = |text: &str| {
        // `from_str_radix` takes a leading `+`, which no directory name of a console's has.
        (text.len() == 8 && text.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| u64::from_str_radix(text, 16).ok())
            .flatten()
    };
    let (high, low) = (half(high)?, half(low)?);
    (high >> 16 == 1).then_some(high << 32 | low)
}

/// The files an export holds, with the permissions it gives for each.
///
/// The console pads every file and encrypts it under a key all Wiis share, so each comes out
/// decrypted and cut to its size. The export's own signature is not checked: a Wii accepts one
/// whichever console signed it.
///
/// # Errors
///
/// A file that is not an export; one cut short, or whose header does not match its MD5; one holding
/// a record that is neither a file nor a directory or whose name is no path; and a build without the
/// `wii-export` feature.
#[cfg(feature = "wii-export")]
pub fn open_export(bytes: &[u8]) -> Result<WiiSave> {
    export::open(bytes)
}

/// The files an export holds. This build has the `wii-export` feature off, so it opens none.
///
/// # Errors
///
/// Always.
#[cfg(not(feature = "wii-export"))]
pub fn open_export(_: &[u8]) -> Result<WiiSave> {
    Err(Error::Unsupported { format: EXPORT, feature: "wii-export" })
}

#[cfg(feature = "wii-export")]
mod export {
    use aes::Aes128;
    use aes::cipher::{BlockCipherDecrypt as _, KeyInit as _};
    use md5::{Digest as _, Md5};
    use one_saves::Path;
    use one_saves::extension::{WiiAccess, WiiPermissions};

    use super::{BANNER, Content, EXPORT, File, Files, HEADER_LEN, WiiSave, export_title_id};
    use crate::error::{Error, Result};

    /// The key every Wii encrypts an export under, and the vector its header starts from.
    const KEY: [u8; 16] =
        [0xAB, 0x01, 0xB9, 0xD8, 0xE1, 0x62, 0x2B, 0x08, 0xAF, 0xBA, 0xD8, 0x4D, 0xBF, 0xC2, 0xA5, 0x5D];
    const HEADER_IV: [u8; 16] =
        [0x21, 0x67, 0x12, 0xE6, 0xAA, 0x1F, 0x68, 0x9F, 0x95, 0xC5, 0xA2, 0x23, 0x24, 0xDC, 0x6A, 0x98];
    /// What the header's MD5 is taken with in the MD5's own place.
    const MD5_BLANK: [u8; 16] =
        [0x0E, 0x65, 0x37, 0x81, 0x99, 0xBE, 0x45, 0x17, 0xAB, 0x06, 0xEC, 0x22, 0x45, 0x1A, 0x57, 0x93];
    const MD5_AT: usize = 0x0E;

    /// Where `banner.bin` starts in the decrypted header.
    const BANNER_AT: usize = 0x20;
    /// How long the plain header after the encrypted one is, padding included, and how long the
    /// record before each file.
    const BACKUP_LEN: usize = 0x80;
    const RECORD_LEN: usize = 0x80;
    const RECORD_MAGIC: u32 = 0x03AD_F17E;
    /// What a file is padded to a multiple of.
    const FILE_ALIGN: usize = 0x40;

    fn corrupt(why: impl Into<String>) -> Error {
        Error::Corrupt { format: EXPORT, why: why.into() }
    }

    /// AES-128 in CBC mode, over whole blocks. A tail shorter than one is left as it is; every
    /// length here is a multiple of a block.
    fn decrypt(iv: [u8; 16], bytes: &[u8]) -> Vec<u8> {
        let cipher = Aes128::new(&KEY.into());
        let mut out = bytes.to_vec();
        let mut previous = iv;
        for (block, sealed) in out.as_chunks_mut::<16>().0.iter_mut().zip(bytes.as_chunks::<16>().0) {
            let mut open = (*block).into();
            cipher.decrypt_block(&mut open);
            for ((byte, plain), before) in block.iter_mut().zip(open).zip(previous) {
                *byte = plain ^ before;
            }
            previous = *sealed;
        }
        out
    }

    fn be32(bytes: &[u8], at: usize) -> u32 {
        u32::from_be_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
    }

    /// Permissions as a record gives them. A byte with either of the top two bits set is none this
    /// format can carry, so it is as if nobody read it.
    fn access(permissions: u8, attributes: u8) -> Option<WiiAccess> {
        WiiPermissions::new(permissions).map(|permissions| WiiAccess { permissions, attributes })
    }

    pub(super) fn open(bytes: &[u8]) -> Result<WiiSave> {
        let title_id = export_title_id(bytes).ok_or_else(|| Error::NotThisFormat {
            format: EXPORT,
            why: "it has no backup header at 0xF0C0".into(),
        })?;
        let backup = bytes
            .get(HEADER_LEN..HEADER_LEN + BACKUP_LEN)
            .ok_or_else(|| corrupt("it ends inside its headers"))?;
        // The size counts the plain header, the files and the certificates after them, so a file
        // that stops short of it lost its end.
        let (count, size) = (be32(backup, 0x0C), be32(backup, 0x1C));
        if (bytes.len() as u64) < HEADER_LEN as u64 + u64::from(size) {
            return Err(corrupt(format!(
                "it says it runs {} bytes, and is {}",
                HEADER_LEN as u64 + u64::from(size),
                bytes.len()
            )));
        }

        let header = decrypt(HEADER_IV, &bytes[..HEADER_LEN]);
        let mut blanked = header.clone();
        blanked[MD5_AT..MD5_AT + 16].copy_from_slice(&MD5_BLANK);
        if Md5::digest(&blanked)[..] != header[MD5_AT..MD5_AT + 16] {
            return Err(corrupt("its header does not match the MD5 in it"));
        }
        if header[..8] != title_id.to_be_bytes() {
            return Err(corrupt("its two headers name different titles"));
        }

        let mut save = Files::default();
        let banner = usize::try_from(be32(&header, 0x08))
            .ok()
            .and_then(|size| header.get(BANNER_AT..BANNER_AT.checked_add(size)?))
            .ok_or_else(|| corrupt("its banner runs past its header"))?;
        if !banner.is_empty() {
            save.files.push(File {
                path: Path::name(BANNER).expect("a file name"),
                data: banner.to_vec(),
                // Nobody has said which byte the console keeps this file's attributes in.
                access: access(header[0x0C], 0),
            });
        }

        let mut at = HEADER_LEN + BACKUP_LEN;
        for nth in 0..count {
            let record = bytes
                .get(at..at + RECORD_LEN)
                .ok_or_else(|| corrupt(format!("it ends before file {nth} of {count}")))?;
            if be32(record, 0) != RECORD_MAGIC {
                return Err(corrupt(format!("it has no file record at {at:#x}")));
            }
            at += RECORD_LEN;
            let name = &record[0x0B..0x50];
            let name = name.split(|&byte| byte == 0).next().unwrap_or_default();
            let path = std::str::from_utf8(name)
                .map_err(|e| e.to_string())
                .and_then(|name| Path::parse(name).map_err(|e| e.to_string()))
                .map_err(|why| corrupt(format!("file {nth}'s name: {why}")))?;
            let access = access(record[0x08], record[0x09]);
            match record[0x0A] {
                1 => {
                    let size = usize::try_from(be32(record, 0x04)).unwrap_or(usize::MAX);
                    let sealed = size
                        .checked_next_multiple_of(FILE_ALIGN)
                        .and_then(|padded| bytes.get(at..at.checked_add(padded)?))
                        .ok_or_else(|| corrupt(format!("{path} runs past its end")))?;
                    let iv = record[0x50..0x60].try_into().expect("sixteen bytes");
                    let mut data = decrypt(iv, sealed);
                    data.truncate(size);
                    at += sealed.len();
                    save.files.push(File { path, data, access });
                }
                2 => {
                    save.directories.insert(path, access);
                }
                other => return Err(corrupt(format!("{path} is of type {other}, not a file or directory"))),
            }
        }
        Ok(WiiSave { title_id: Some(title_id), content: Content::Files(save), sd: Vec::new() })
    }
}

/// `banner.bin` out of an export, where this build opens one. An export that does not open is
/// refused rather than carried: a console would not take it back.
#[cfg(feature = "wii-export")]
fn banner_of_export(bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    let Content::Files(files) = open_export(bytes)?.content else { return Ok(None) };
    Ok(banner_of(files.files.iter()).map(<[u8]>::to_vec))
}

#[cfg(not(feature = "wii-export"))]
#[allow(clippy::unnecessary_wraps)]
fn banner_of_export(_: &[u8]) -> Result<Option<Vec<u8>>> {
    Ok(None)
}

/// The permissions Dolphin keeps for a title's files and directories, by path below its `data`
/// directory, out of the `fst.bin` at the root of Dolphin's NAND.
///
/// The file is 32-byte records, each a directory's followed by those of what it holds. A title it
/// has nothing for gives nothing: Dolphin writes a record when the title's files are made through
/// it, and has none for files copied in.
///
/// # Errors
///
/// A file whose records do not make one tree.
pub fn dolphin_permissions(fst: &[u8], title_id: u64) -> Result<BTreeMap<Path, WiiAccess>> {
    const RECORD: usize = 32;
    let corrupt = |why: &str| Error::Corrupt { format: "Dolphin NAND file table", why: why.into() };
    let (records, rest) = fst.as_chunks::<RECORD>();
    if !rest.is_empty() {
        return Err(corrupt("it is not a whole number of records"));
    }
    let data = data_directory(title_id);
    let mut found = BTreeMap::new();
    // The directories the next record is inside, the root first, and how many more each holds.
    let mut inside: Vec<(String, u32)> = Vec::new();
    for (nth, record) in records.iter().enumerate() {
        while inside.last().is_some_and(|(_, left)| *left == 0) {
            inside.pop();
        }
        match inside.last_mut() {
            Some((_, left)) => *left -= 1,
            None if nth == 0 => {}
            None => return Err(corrupt("it holds records past the end of its tree")),
        }
        let name = record[..12].split(|&byte| byte == 0).next().unwrap_or_default();
        let name = String::from_utf8_lossy(name).into_owned();
        let children = u32::from_be_bytes([record[28], record[29], record[30], record[31]]);

        let above = inside.iter().skip(1).map(|(name, _)| name);
        if inside.len() > data.len() && above.clone().take(data.len()).eq(&data) {
            // Two bits each, the owner's first. A value past them is none a console keeps.
            let modes = &record[19..22];
            let bits = modes[0] << 4 | modes[1] << 2 | modes[2];
            if modes.iter().all(|&mode| mode <= 3)
                && let Some(permissions) = WiiPermissions::new(bits)
                && let Ok(path) = Path::new(above.skip(data.len()).cloned().chain([name.clone()]))
            {
                found.insert(path, WiiAccess { permissions, attributes: record[22] });
            }
        }
        inside.push((name, children));
    }
    if inside.iter().any(|(_, left)| *left > 0) {
        return Err(corrupt("it ends inside a directory"));
    }
    Ok(found)
}

/// A name as the console spells it, from the one a tool gave the file on a computer.
///
/// Dolphin writes a character its host cannot name a file with as its code between double
/// underscores, `__3a__` for `:`. SaveGame Manager GX writes one as a name between `&` and `;`,
/// `&cl;`.
#[must_use]
pub fn console_name(name: &str) -> String {
    const NAMED: [(&str, char); 7] =
        [("cl", ':'), ("st", '*'), ("qt", '"'), ("qm", '?'), ("vb", '|'), ("lt", '<'), ("gt", '>')];
    let mut out = String::with_capacity(name.len());
    let mut rest = name;
    while let Some(first) = rest.chars().next() {
        let coded = rest.strip_prefix("__").and_then(|after| {
            let code = after.get(..2).filter(|code| code.bytes().all(|b| b.is_ascii_hexdigit()))?;
            let byte = u8::from_str_radix(code, 16).ok().filter(u8::is_ascii)?;
            Some((char::from(byte), after[2..].strip_prefix("__")?))
        });
        let named = || {
            let after = rest.strip_prefix('&')?;
            NAMED.iter().find_map(|(name, character)| {
                Some((*character, after.strip_prefix(name)?.strip_prefix(';')?))
            })
        };
        let (character, after) = coded.or_else(named).unwrap_or((first, &rest[first.len_utf8()..]));
        out.push(character);
        rest = after;
    }
    out
}

/// A console's name for a file as Dolphin spells it on a computer, which [`console_name`] undoes.
#[must_use]
pub fn dolphin_name(name: &str) -> String {
    use std::fmt::Write as _;
    if name.bytes().all(|byte| byte == b'.') {
        return name.replace('.', "__2e__");
    }
    name.replace("__", "__5f____5f__").chars().fold(String::with_capacity(name.len()), |mut out, c| {
        if c.is_ascii_control() || "\"*/:<>?\\|".contains(c) {
            let _ = write!(out, "__{:02x}__", u32::from(c));
        } else {
            out.push(c);
        }
        out
    })
}

/// The file a Virtual Console title keeps `system`'s save memory in: `RAM_<code>` or `EEP_<code>`
/// for an N64 cartridge, and `savedata.bin` for a Super NES one.
///
/// `None` where there is no such file, and for any other system. A PC Engine title scrambles its
/// save memory, and the rest say nowhere what they add to theirs, so those stay a Wii's save.
#[must_use]
pub fn virtual_console_file<'a>(files: &'a Files, system: &str) -> Option<&'a File> {
    files.files.iter().find(|file| match file.path.segments() {
        [name] if system == crate::n64::SYSTEM => crate::n64::virtual_console_code(name).is_some(),
        [name] if system == "snes" => name == "savedata.bin",
        _ => false,
    })
}

/// The [`Source`] of save memory out of a Virtual Console title: the emulator in the title, which wrote
/// it, on the Wii the title is for.
///
/// Its core is the one the registry lists for `system`, and is left out for a system it lists none for.
#[must_use]
pub fn virtual_console_source(system: &str) -> Source {
    let name = |slug: &str| Name::parse(slug).ok();
    let core = match system {
        crate::n64::SYSTEM => name(cores::WII_VC_N64.slug),
        "snes" => name(cores::WII_VC_SNES.slug),
        _ => None,
    };
    Source::default()
        .device_kind(Slug::parse("emulator").ok())
        .app(name(apps::VIRTUAL_CONSOLE.slug))
        .core(core)
        .platform(name(platforms::WII.slug))
}

/// The entries of the header's extension: every file and directory whose permissions were read, and
/// every directory with nothing in it. Refuses two things at one path, and a file with something
/// under it.
fn entries_of(files: &Files) -> Result<BTreeMap<Path, Option<WiiAccess>>> {
    let mut all: Vec<(&Path, Option<WiiAccess>, bool)> =
        files.files.iter().map(|file| (&file.path, file.access, true)).collect();
    all.extend(files.directories.iter().map(|(path, access)| (path, *access, false)));
    all.sort_by(|a, b| a.0.cmp(b.0));

    let mut entries = BTreeMap::new();
    for (nth, (path, access, is_file)) in all.iter().enumerate() {
        // In path order, whatever a path holds comes right after it.
        let next = all.get(nth + 1).map(|(next, ..)| *next);
        if next == Some(*path) {
            return Err(not_convertible(format!("the save holds {path} twice")));
        }
        let holds = next.is_some_and(|next| next.segments().starts_with(path.segments()));
        if *is_file && holds {
            return Err(not_convertible(format!("{path} is a file, and the save holds something inside it")));
        }
        if access.is_some() || !(*is_file || holds) {
            entries.insert((*path).clone(), *access);
        }
    }
    Ok(entries)
}

fn banner_of<'a>(mut files: impl Iterator<Item = &'a File>) -> Option<&'a [u8]> {
    files.find(|file| file.path.segments() == [BANNER]).map(|file| &file.data[..])
}

/// What a banner opens with.
const BANNER_MAGIC: &[u8] = b"WIBN";

/// Whether bytes are a `banner.bin`, which is how a folder of a save's files is told from any other.
#[must_use]
pub fn is_banner(bytes: &[u8]) -> bool {
    bytes.starts_with(BANNER_MAGIC)
}

/// The title and subtitle the Wii Menu lists a save by. A Virtual Console title can write a single
/// space for a subtitle, which says nothing.
fn label_of(banner: &[u8]) -> Option<one_saves::extension::Label> {
    let line = |at: usize| {
        let units = banner.get(at..at + 64)?.as_chunks::<2>().0.iter().map(|pair| u16::from_be_bytes(*pair));
        let text: std::result::Result<String, _> =
            char::decode_utf16(units.take_while(|&unit| unit != 0)).collect();
        let text = text.ok()?.trim().to_owned();
        (!text.is_empty()).then_some(text)
    };
    if !is_banner(banner) {
        return None;
    }
    crate::label::value(line(0x20), line(0x60))
}

/// The save's banner and icon as PNGs.
///
/// Only the icon's first frame is carried. The banner gives each frame a speed from 1 to 3, in a
/// unit nobody has documented, and a frame with no hold cannot be shown in turn. The rest stay in
/// the payload.
#[cfg(feature = "icon")]
fn pictures(banner: &[u8]) -> Option<one_saves::extension::Icon> {
    use crate::icon::{Rgba, be16, rgb5a3, value};
    use one_saves::extension::IconFrame;

    const BANNER_AT: usize = 0xA0;
    const BANNER_SIZE: (usize, usize) = (192, 64);
    const ICON_AT: usize = BANNER_AT + BANNER_SIZE.0 * BANNER_SIZE.1 * 2;
    const ICON_SIZE: (usize, usize) = (48, 48);

    if !is_banner(banner) {
        return None;
    }
    let picture = |at: usize, (width, height): (usize, usize)| {
        let bytes = banner.get(at..at + width * height * 2)?;
        Rgba::from_tiles(width, height, (4, 4), |i| rgb5a3(be16(bytes, i))).to_png()
    };
    let frame = IconFrame { png: picture(ICON_AT, ICON_SIZE)?, hold_ms: None };
    value(vec![frame], picture(BANNER_AT, BANNER_SIZE))
}

/// The game with the title ID in its `wii` medium, and what the ID says of the title: its code, and
/// that a disc holds no save memory.
fn game_of(game: Option<Game>, title_id: Option<u64>) -> Result<Option<Game>> {
    let medium = game.as_ref().and_then(|game| game.medium.as_ref());
    if let Some(medium) = medium
        && medium.kind.as_str() != SYSTEM
    {
        return Err(not_convertible(format!("the game's medium is a {}, not a wii", medium.kind.as_str())));
    }
    let Some(title_id) = title_id else { return Ok(game) };
    if medium.is_some_and(|medium| {
        medium.kind_keys.contains_key(&TITLE_ID) && title_id_of(medium) != Some(title_id)
    }) {
        return Err(not_convertible(format!(
            "the save is title {title_id:016x}'s, and the game's medium names another"
        )));
    }

    let mut game = game.unwrap_or_default();
    let medium = game.medium.get_or_insert_with(|| Medium::new(slug(SYSTEM)));
    if medium.save.is_none() && DISC_TITLES.contains(&halves(title_id).0) {
        medium.save = Some(Vec::new());
    }
    medium.kind_keys.insert(TITLE_ID, title_id.into());
    let code = halves(title_id).1.to_be_bytes();
    if code.iter().all(|byte| byte.is_ascii_digit() || byte.is_ascii_uppercase()) {
        let code = String::from_utf8_lossy(&code).into_owned();
        medium.kind_keys.entry(GAME_CODE).or_insert_with(|| code.into());
    }
    Ok(Some(game))
}

fn title_id_of(medium: &Medium) -> Option<u64> {
    if medium.kind.as_str() != SYSTEM {
        return None;
    }
    medium.kind_keys.get(&TITLE_ID).and_then(|value| u64::try_from(value.clone()).ok())
}

fn slug(text: &str) -> Slug {
    Slug::parse(text).expect("a slug this module names")
}

fn not_convertible(why: impl Into<String>) -> Error {
    Error::NotConvertible(why.into())
}
