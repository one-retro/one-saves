//! GameCube memory cards.
//!
//! The filesystem itself lives in [`gc_memcard`], which is a standalone crate because a GameCube
//! card is a genuinely reusable format and nothing about reading one needs this container. What is
//! here is the adapter: the mapping between a card's saves and a bundle's nested parts.
//!
//! Slot A is [`memcard-1`](one_saves_registry::role) and Slot B is `memcard-2`. The registry keeps
//! one numbering convention rather than mirroring each console's silkscreen.
//!
//! # A GCI folder
//!
//! Dolphin keeps a card as a folder unless told otherwise, `GC/<region>/Card A`, with each save in a
//! `.gci` of its own: the directory entry, then the save's blocks. [`read_folder`] reads one into
//! the bundle the card would be and [`write_folder`] writes any GameCube card as one. The folder is
//! the card less its header, which Dolphin makes afresh each time a game boots, so the bundle has no
//! `system_area`.
//!
//! One `.gci` on its own is how a single save is passed around: Dolphin and most card managers
//! export one. [`read_save`] reads it as a folder holding that file alone.

use std::collections::HashSet;

use gc_memcard::{
    BLOCK, CardBuilder, ENTRY_LEN, KNOWN_SIZES, MAX_ENTRIES, MemoryCard, RESERVED_BLOCKS, Save,
};
use one_saves::extension::{Dirent, DirentGcMc};
use one_saves::{Bundle, Game, Part};

use crate::CardOptions;
use crate::card::{
    SaveFile, card_header, card_image_part, image_only, modified_only, nested_saves, path_of_name,
    save_part_with,
};
use crate::detect::Format;
use crate::error::{Error, Result};
use crate::label::{ascii_field, value as label};

/// What the format is called, for error messages.
const FORMAT: &str = Format::GcCard.label();

/// What a folder of them is called, for the same.
const FOLDER: &str = "GameCube GCI folder";

/// What one of its files is called.
const GCI: &str = "GameCube GCI";

/// How many blocks a GCI folder has for saves. Dolphin presents one to a game as the largest card
/// there is, unless its settings were edited to say otherwise.
const FOLDER_BLOCKS: usize = KNOWN_SIZES[KNOWN_SIZES.len() - 1] - RESERVED_BLOCKS;

/// The card format slug a bundle carries.
pub const CARD_FORMAT: &str = match Format::GcCard.card_format() {
    Some(slug) => slug,
    None => panic!("a GameCube card is a card format"),
};

/// The system slug these saves are for.
pub const SYSTEM: &str = match Format::GcCard.system() {
    Some(slug) => slug,
    None => panic!("a GameCube card holds saves for a system"),
};

/// Whether these bytes look like a GameCube card.
#[must_use]
pub fn detect(bytes: &[u8]) -> bool {
    gc_memcard::detect(bytes)
}

/// Where the entry points at the pictures, and what shape it says they are.
///
/// `image_offset` is where the banner and the icon frames sit inside the save's own payload;
/// `banner_flags` and `icon_format` say which of the two pixel formats each is in, two bits per
/// picture; `anim_speed` says how long each frame shows, again two bits each.
#[cfg(feature = "icon")]
mod image {
    /// The entry's `banner_flags`, whose low two bits are the banner's format.
    pub(super) const BANNER_FLAGS: usize = 0x07;
    /// Where the pictures start, as an offset into the save's payload.
    pub(super) const IMAGE_OFFSET: usize = 0x2c;
    /// Two bits per icon frame.
    pub(super) const ICON_FORMAT: usize = 0x30;
    /// Two bits per icon frame, in twelfths of a second.
    pub(super) const ANIM_SPEED: usize = 0x32;

    /// A banner is 96x32 and an icon frame 32x32, both fixed by the console.
    pub(super) const BANNER: (usize, usize) = (96, 32);
    pub(super) const ICON: (usize, usize) = (32, 32);

    /// Two bits saying how a picture is stored: a palette index, a colour, or nothing at all,
    /// which is every other value and so needs no name.
    pub(super) const CI8: u16 = 1;
    pub(super) const RGB5A3: u16 = 2;
    /// The number of entries in the palette a CI8 picture indexes into.
    pub(super) const PALETTE: usize = 256;
}

/// Decodes the pictures a GameCube save carries, as `x.1sav.icon` wants them.
///
/// The frames come out at 32x32 and the banner at 96x32, in the console's own order and colours.
/// A CI8 picture indexes a 256-entry RGB5A3 palette that follows the last frame using it; an
/// RGB5A3 picture carries its colours inline. Both are tiled, and the geometry follows the pixel
/// size: 4x4 for two bytes a pixel, 8x4 for one.
#[cfg(feature = "icon")]
fn pictures(dirent: &[u8], data: &[u8]) -> Option<one_saves::extension::Icon> {
    use crate::icon::{Rgba, be16, rgb5a3, value};
    use image as gc;
    use one_saves::extension::IconFrame;

    let at = usize::try_from(u32::from_be_bytes(
        dirent.get(gc::IMAGE_OFFSET..gc::IMAGE_OFFSET + 4)?.try_into().ok()?,
    ))
    .ok()?;
    let formats = u16::from_be_bytes(dirent.get(gc::ICON_FORMAT..gc::ICON_FORMAT + 2)?.try_into().ok()?);
    let speeds = u16::from_be_bytes(dirent.get(gc::ANIM_SPEED..gc::ANIM_SPEED + 2)?.try_into().ok()?);

    // The banner comes first where there is one, and the frames follow it.
    let mut cursor = at;
    let banner = match u16::from(*dirent.get(gc::BANNER_FLAGS)?) & 3 {
        gc::RGB5A3 => {
            let (w, h) = gc::BANNER;
            let bytes = data.get(cursor..cursor + w * h * 2)?;
            cursor += w * h * 2;
            Rgba::from_tiles(w, h, (4, 4), |i| rgb5a3(be16(bytes, i))).to_png()
        }
        gc::CI8 => {
            let (w, h) = gc::BANNER;
            let bytes = data.get(cursor..cursor + w * h)?.to_vec();
            cursor += w * h;
            let palette = data.get(cursor..cursor + gc::PALETTE * 2)?;
            cursor += gc::PALETTE * 2;
            Rgba::from_tiles(w, h, (8, 4), |i| rgb5a3(be16(palette, usize::from(bytes[i])))).to_png()
        }
        _ => None,
    };

    // Each frame reads its own two bits. A frame set to nothing ends the animation.
    let (w, h) = gc::ICON;
    let mut frames = Vec::new();
    for slot in 0..8 {
        // Twelfths of a second, which is the unit the console counts an icon's hold in.
        let hold = u64::from((speeds >> (2 * slot)) & 3) * 1000 / 12;
        match (formats >> (2 * slot)) & 3 {
            gc::RGB5A3 => {
                let bytes = data.get(cursor..cursor + w * h * 2)?;
                cursor += w * h * 2;
                let png = Rgba::from_tiles(w, h, (4, 4), |i| rgb5a3(be16(bytes, i))).to_png()?;
                frames.push(IconFrame { png, hold_ms: (hold > 0).then_some(hold) });
            }
            gc::CI8 => {
                let bytes = data.get(cursor..cursor + w * h)?.to_vec();
                cursor += w * h;
                // The palette follows the run of frames that share it, so it is read from where
                // the last of them ended rather than from after this one.
                let palette = data.get(cursor..cursor + gc::PALETTE * 2)?;
                let png = Rgba::from_tiles(w, h, (8, 4), |i| rgb5a3(be16(palette, usize::from(bytes[i]))))
                    .to_png()?;
                frames.push(IconFrame { png, hold_ms: (hold > 0).then_some(hold) });
            }
            _ => break,
        }
    }
    value(frames, banner)
}

/// Where the entry points at the two lines a GameCube shows for a save.
///
/// A four-byte offset into the save's payload, at which sit two 32-byte fields: what the console
/// lists the save under, and what it says about it beneath that.
const COMMENTS_OFFSET: usize = 0x3c;
/// Each comment is a fixed 32 bytes, padded.
const COMMENT: usize = 32;

/// The two lines the console shows, as `x.1sav.label` wants them.
fn comments(dirent: &[u8], data: &[u8]) -> Option<one_saves::extension::Label> {
    let at = usize::try_from(u32::from_be_bytes(
        dirent.get(COMMENTS_OFFSET..COMMENTS_OFFSET + 4)?.try_into().ok()?,
    ))
    .ok()?;
    // An entry that points nowhere is how a save says it has no comments.
    if at == usize::try_from(u32::MAX).unwrap_or(usize::MAX) {
        return None;
    }
    let title = ascii_field(data.get(at..at + COMMENT)?);
    let detail = ascii_field(data.get(at + COMMENT..at + 2 * COMMENT)?);
    label(title, detail)
}

/// Where a GameCube directory entry keeps the time the console last wrote the save.
///
/// Four big-endian bytes at 0x28, counting seconds from 2000-01-01. The offset is the one field
/// the entry's 64 bytes leave unclaimed by everything else that reads them — the specification's
/// own `x.1sav.dirent.gc-mc` schema enumerates 0x00, 0x04, 0x07, 0x08, 0x2c, 0x30, 0x32, 0x34,
/// 0x35 and 0x3c, and `gc-memcard` takes 0x36 and 0x38 — and it was confirmed against cards
/// Dolphin wrote, whose decoded times matched the host clock to the second.
const MODIFIED_AT: usize = 0x28;

/// 2000-01-01T00:00:00 as a Unix second, which is what the entry counts from.
const GC_EPOCH: i64 = 946_684_800;

/// The entry's modify time, as a wall-clock reading on the Unix scale.
///
/// A GameCube has no notion of a zone: the IPL sets a date and a time of day and nothing else, so
/// what comes back fixes when the console thought it was and not which instant that was. That is
/// exactly the reading `x.1sav.dirent` asks for, and it is why no offset rides beside it.
fn modified_at(dirent: &[u8]) -> Option<i64> {
    let field = dirent.get(MODIFIED_AT..MODIFIED_AT + 4)?;
    let seconds = u32::from_be_bytes(field.try_into().expect("four bytes"));
    // A zero is an entry that never had the field written rather than midnight on new year 2000.
    (seconds != 0).then(|| GC_EPOCH + i64::from(seconds))
}

/// The part one save becomes, `id` being its place in the bundle and `slot` its place in the
/// card's directory.
fn part_of(save: &Save, id: usize, slot: usize, options: &CardOptions) -> Result<Part> {
    // A GameCube save is opened by game code plus maker code plus filename, so the serial is
    // the pair rather than either alone. A save with no game code has no game, rather than an
    // empty one, which the format refuses.
    let game = (!save.game_code.is_empty())
        .then(|| Game::default().serial(format!("{}{}", save.game_code, save.maker_code)));

    // The picture travels with the save, so it goes in the header of the bundle that *is* the
    // save rather than on the card's part naming it.
    let mut inner = one_saves::Extensions::new();
    #[cfg(feature = "icon")]
    if let Some(icon) = pictures(&save.dirent, &save.data) {
        inner.insert(icon);
    }
    if let Some(label) = comments(&save.dirent, &save.data) {
        inner.insert(label);
    }
    let mut part = save_part_with(Format::GcCard, id, save.data.clone(), game, options, inner)?
        .slot(u64::try_from(slot).expect("slot fits"))
        .dirent(save.dirent.clone());
    part.path = path_of_name(&save.filename);
    // The directory's own record of the save, which is the card's rather than the save's, so
    // it rides on the part beside the raw entry rather than in the nested bundle's header.
    if let Some(seconds) = modified_at(&save.dirent) {
        part.extensions.insert(modified_only(seconds, None));
    }
    // And the entry field by field, for a writer that has to build one.
    if let Some(fields) =
        <&[u8; ENTRY_LEN]>::try_from(save.dirent.as_slice()).ok().and_then(DirentGcMc::from_entry)
    {
        part.extensions.insert(fields);
    }
    Ok(part)
}

/// Reads a card into a bundle: one nested bundle per save.
pub fn read(bytes: &[u8], options: &CardOptions) -> Result<Bundle> {
    let card = MemoryCard::parse(bytes).map_err(into_error)?;

    let mut parts = Vec::new();
    for save in card.saves() {
        parts.push(part_of(save, parts.len(), save.slot, options)?);
    }

    if parts.is_empty() {
        parts.push(card_image_part(0, card.image(), &options.role_for(Format::GcCard)));
    }

    Ok(Bundle::new(
        card_header(
            Format::GcCard,
            card.capacity(),
            // The header block carries the card's flash serial, which is what a Phantasy Star
            // Online save is signed against, so it is worth keeping across a split.
            Some(card.header_block().to_vec()),
            options,
        ),
        parts,
    ))
}

/// Reads one `.gci` into the bundle of a card holding that save and nothing else.
///
/// The file says nothing of the card it came off, so the bundle is the one a GCI folder holding only
/// this file makes: its card is the largest there is, and has no header.
pub fn read_save(bytes: &[u8], options: &CardOptions) -> Result<Bundle> {
    let save = gc_memcard::read_gci(bytes).map_err(|e| match e {
        gc_memcard::Error::NotAGci(why) => Error::NotThisFormat { format: GCI, why },
        other => into_error(other),
    })?;
    folder_bundle(&[save], options)
}

/// Reads a GCI folder into the bundle its card would be: one nested bundle per `.gci`.
///
/// The files are taken in the order of their names, which is the order Dolphin files them in the
/// directory it shows a game, and each save's `slot` is its place in that. The names say nothing
/// else: a save is what its entry says it is.
///
/// Dolphin passes over a file it cannot use and a second one holding the same save, and leaves out
/// what does not fit. Here each is an error naming the file, since a save left out quietly is one
/// its owner believes they have kept.
pub fn read_folder(files: &[SaveFile], options: &CardOptions) -> Result<Bundle> {
    let refuse = |why: String| Error::NotThisFormat { format: FOLDER, why };
    if files.is_empty() {
        return Err(refuse("it holds no .gci files".into()));
    }
    if files.len() > MAX_ENTRIES {
        return Err(refuse(format!("it holds {} saves, and a card holds {MAX_ENTRIES}", files.len())));
    }
    let mut files: Vec<&SaveFile> = files.iter().collect();
    files.sort_by(|a, b| a.name.cmp(&b.name));

    let mut saves: Vec<Save> = Vec::new();
    for (index, file) in files.iter().enumerate() {
        let save = gc_memcard::read_gci(&file.data)
            .map_err(|e| Error::Corrupt { format: FOLDER, why: format!("{}: {e}", file.name) })?;
        // One save is read per file, so a save's place among them is its file's.
        if let Some(twin) =
            saves[..index].iter().position(|other| gc_memcard::is_same_save(&other.dirent, &save.dirent))
        {
            return Err(refuse(format!(
                "{} and {} are the same save to a GameCube, which loads only the first; take one of \
                 them out",
                files[twin].name, file.name
            )));
        }
        saves.push(save);
    }
    let blocks: usize = saves.iter().map(|save| save.data.len() / BLOCK).sum();
    if blocks > FOLDER_BLOCKS {
        return Err(refuse(format!(
            "its saves take {blocks} blocks, and the largest card has {FOLDER_BLOCKS}"
        )));
    }

    folder_bundle(&saves, options)
}

/// The bundle a GCI folder of these saves is, in this order.
fn folder_bundle(saves: &[Save], options: &CardOptions) -> Result<Bundle> {
    let parts = saves
        .iter()
        .enumerate()
        .map(|(index, save)| part_of(save, index, index, options))
        .collect::<Result<_>>()?;
    Ok(Bundle::new(card_header(Format::GcCard, FOLDER_BLOCKS * BLOCK, None, options), parts))
}

/// Writes a bundle back out as a raw card image.
///
/// The directory, the allocation table, both their mirrors and every checksum are regenerated. The
/// header block is kept from `system_area` when the bundle carries one, so the card's flash serial
/// survives. One that carries none, as a GCI folder's does not, gets a header made for it, and the
/// saves a game signs for the card they are on are signed for that one.
pub fn write(bundle: &Bundle) -> Result<Vec<u8>> {
    // A card with nothing on it carries a whole-card image rather than nested saves, and writing
    // it back is a byte copy.
    if let Some(image) = image_only(bundle)? {
        return Ok(image);
    }

    let saves = saves_of(bundle)?;
    let mut builder = CardBuilder::new();
    // Only read where there is no header block to say.
    builder.shift_jis(is_shift_jis(bundle, &saves));
    if let Some(card) = bundle.header.card.as_ref() {
        if let Some(area) = card.system_area.as_ref() {
            builder.header_block(area.clone());
        }
        if let Ok(capacity) = usize::try_from(card.capacity) {
            builder.capacity(capacity);
        }
    }
    for save in saves {
        builder.add(save);
    }
    builder.build().map_err(into_error)
}

/// Writes a GameCube card as a GCI folder: one `.gci` per save, named as Dolphin names a new one,
/// `<maker>-<game>-<name>.gci`.
///
/// `there` is what the folder already holds. A save that is among them goes in the file it is in,
/// under whatever name that has, as Dolphin writes one back: put beside it, there would be two of
/// the save and Dolphin would load the first. A name another save's file has is not taken.
///
/// The card's header has no place in a folder. Dolphin makes one when a game boots, and signs the
/// saves that need it for that.
pub fn write_folder(bundle: &Bundle, there: &[SaveFile]) -> Result<Vec<SaveFile>> {
    match bundle.header.card.as_ref().map(|card| card.format.as_str()) {
        Some(CARD_FORMAT) => {}
        Some(other) => {
            return Err(Error::NotConvertible(format!("it is a {other}, and a {FOLDER} is a {CARD_FORMAT}")));
        }
        None => return Err(Error::NotConvertible(format!("it is not a card, which a {FOLDER} is"))),
    }
    let saves = match image_only(bundle)? {
        Some(image) => MemoryCard::parse(&image).map_err(into_error)?.into_saves(),
        None => saves_of(bundle)?,
    };
    let shift_jis = is_shift_jis(bundle, &saves);

    let mut there: Vec<&SaveFile> = there.iter().collect();
    there.sort_by(|a, b| a.name.cmp(&b.name));
    // Lowercase, since the folder may be on a filesystem that takes two cases for one name.
    let mut taken: HashSet<String> = there.iter().map(|file| file.name.to_lowercase()).collect();
    let mut files = Vec::with_capacity(saves.len());
    for save in &saves {
        let data = gc_memcard::write_gci(save);
        let name = if let Some(at) = there.iter().position(|file| gc_memcard::is_same_save(&file.data, &data))
        {
            there.remove(at).name.clone()
        } else {
            let mut stem = gci_stem(&data[..ENTRY_LEN], shift_jis);
            // Dolphin's own way out of a name that is taken.
            while !taken.insert(format!("{stem}.gci").to_lowercase()) {
                stem.push('0');
            }
            format!("{stem}.gci")
        };
        files.push(SaveFile { name, data });
    }
    Ok(files)
}

/// What Dolphin names the file it keeps a new save in, without the extension.
///
/// The codes and the name are the entry's, up to the first NUL of each, with what a filesystem will
/// not take written as `__3a__`, the character's number between underscores, and a `__` that was
/// there already as two of those.
fn gci_stem(entry: &[u8], shift_jis: bool) -> String {
    use std::fmt::Write as _;
    let field = |range: std::ops::Range<usize>| {
        let field = &entry[range];
        file_name_text(field.split(|&byte| byte == 0).next().unwrap_or_default(), shift_jis)
    };
    let name = format!("{}-{}-{}", field(4..6), field(0..4), field(8..40)).replace("__", "__5f____5f__");
    name.chars().fold(String::with_capacity(name.len()), |mut out, character| {
        if character.is_control() || r#""*/:<>?\|"#.contains(character) {
            write!(out, "__{:02x}__", u32::from(character)).expect("writing to a String");
        } else {
            out.push(character);
        }
        out
    })
}

/// Text off a card for a file's name, in the character set the card is formatted for: Shift-JIS on a
/// Japanese console, and Windows-1252 everywhere else.
#[cfg(feature = "shift-jis")]
fn file_name_text(bytes: &[u8], shift_jis: bool) -> String {
    let encoding = if shift_jis { encoding_rs::SHIFT_JIS } else { encoding_rs::WINDOWS_1252 };
    encoding.decode_without_bom_handling(bytes).0.into_owned()
}

/// Without a decoder, each byte is the character of that number. Only the file's name is at stake,
/// which Dolphin does not read: it takes the save's from the entry.
#[cfg(not(feature = "shift-jis"))]
fn file_name_text(bytes: &[u8], _: bool) -> String {
    bytes.iter().copied().map(char::from).collect()
}

/// Whether the card is formatted for Shift-JIS, as a Japanese console formats one.
///
/// Its header says. One with no header, which is what a GCI folder is, is a Japanese console's when
/// every save on it is a Japanese game's, by the region its game code ends in: a console opens only
/// its own region's games, and refuses a card formatted for the other character set, offering to
/// format it.
fn is_shift_jis(bundle: &Bundle, saves: &[Save]) -> bool {
    if let Some(area) = bundle.header.card.as_ref().and_then(|card| card.system_area.as_ref()) {
        return gc_memcard::is_shift_jis(area);
    }
    let region = |save: &Save| save.dirent.get(3).or_else(|| save.game_code.as_bytes().get(3)).copied();
    !saves.is_empty() && saves.iter().all(|save| region(save) == Some(b'J'))
}

/// The saves a card bundle holds, each with the entry to write for it where it has one.
fn saves_of(bundle: &Bundle) -> Result<Vec<Save>> {
    let mut saves = Vec::new();
    for save in nested_saves(bundle)? {
        // Only reached for a save that arrived without an entry; one that has an entry carries its
        // codes inside it, verbatim.
        let serial = save.inner.header.game.as_ref().and_then(|game| game.serial.clone()).unwrap_or_default();
        let dirent = save.dirent.or_else(|| entry_from_fields(&save.extensions)).unwrap_or_default();
        // The codes are four ASCII characters and two, which is what the entry has room for and
        // the console shows. A serial is free text, though, and one that is not ASCII names
        // neither code — splitting it at byte four can land inside a character.
        if dirent.is_empty() && !serial.is_ascii() {
            return Err(Error::NotConvertible(format!(
                "{serial:?} is not a GameCube serial: its game and maker codes are ASCII"
            )));
        }
        let (game_code, maker_code) = serial.split_at_checked(serial.len().min(4)).unwrap_or((&serial, ""));
        saves.push(Save {
            slot: 0,
            game_code: game_code.to_owned(),
            maker_code: maker_code.to_owned(),
            filename: save.path.map(|path| path.to_string()).unwrap_or_default(),
            dirent,
            data: save.bytes,
        });
    }
    Ok(saves)
}

/// The entry a save's [`x.1sav.dirent.gc-mc`](DirentGcMc) fields make, dated by its
/// `x.1sav.dirent` reading where it carries one, for a save that arrived without the entry itself.
fn entry_from_fields(extensions: &one_saves::Extensions) -> Option<Vec<u8>> {
    let fields = extensions.get::<DirentGcMc>()?;
    // A time the entry cannot count is no time to it, which is what zero says.
    let modtime = extensions
        .get::<Dirent>()
        .and_then(|dirent| dirent.modified_at.as_ref())
        .and_then(|at| u32::try_from(at.seconds - GC_EPOCH).ok())
        .unwrap_or(0);
    Some(fields.to_entry(modtime).to_vec())
}

fn into_error(source: gc_memcard::Error) -> Error {
    match source {
        gc_memcard::Error::WrongLength(found) => Error::WrongLength {
            format: FORMAT,
            expected: "a whole number of 8 KiB blocks, in a size the console formats",
            found,
        },
        gc_memcard::Error::NotAMemoryCard => Error::NotThisFormat {
            format: FORMAT,
            why: "neither the directory nor its mirror checksums".into(),
        },
        gc_memcard::Error::Corrupt(why) => Error::Corrupt { format: FORMAT, why },
        other => Error::NotConvertible(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use one_saves::extension::Dirent;

    use super::*;

    /// Builds a card holding the given saves, each of the given block count.
    fn card_with(blocks: usize, saves: &[(&str, &str, usize)]) -> Vec<u8> {
        let mut builder = CardBuilder::new();
        builder.capacity((blocks - gc_memcard::RESERVED_BLOCKS) * gc_memcard::BLOCK);
        for (code, name, count) in saves {
            let (game_code, maker_code) = code.split_at(4);
            builder.add(Save {
                slot: 0,
                game_code: game_code.to_owned(),
                maker_code: maker_code.to_owned(),
                filename: (*name).to_owned(),
                dirent: Vec::new(),
                data: (0..count * gc_memcard::BLOCK)
                    .map(|byte| u8::try_from(byte & 0xff).expect("masked to a byte"))
                    .collect(),
            });
        }
        builder.build().expect("builds")
    }

    #[test]
    fn reads_saves_and_keeps_the_header_block() {
        let card = card_with(64, &[("GAFE01", "super_mario_sunshine", 2), ("GM4E01", "PSO_SYSTEM", 1)]);
        let bundle = read(&card, &CardOptions::default()).expect("reads");

        assert_eq!(bundle.parts.len(), 2);
        let card_map = bundle.header.card.as_ref().unwrap();
        assert_eq!(card_map.format.as_str(), "gc-mc");
        // The data capacity is the card minus the five blocks structure takes.
        assert_eq!(card_map.capacity, ((64 - 5) * gc_memcard::BLOCK) as u64);
        // The header block carries the flash serial a PSO save is signed against.
        assert_eq!(card_map.system_area.as_ref().map(Vec::len), Some(gc_memcard::BLOCK));

        assert_eq!(
            bundle.parts[0].path.as_ref().map(ToString::to_string).as_deref(),
            Some("super_mario_sunshine")
        );
        assert_eq!(bundle.parts[0].dirent.as_ref().map(Vec::len), Some(64));
        // A save is opened by game code plus maker code, so the serial is the pair.
        assert_eq!(bundle.parts[0].game.as_ref().unwrap().serial.as_deref(), Some("GAFE01"));

        let inner = Bundle::from_slice(&bundle.parts[0].payload).unwrap();
        assert_eq!(inner.parts[0].payload.len(), 2 * gc_memcard::BLOCK);
        bundle.validate().expect("valid bundle");
    }

    /// A save with no game code is named for no game, so it carries no game, and its card still
    /// encodes: an empty game, which this once gave it, is one the format refuses.
    #[test]
    fn a_save_with_no_game_code_has_no_game_and_its_card_still_encodes() {
        let card = card_with(64, &[("\0\0\0\0\0\0", "nameless", 1), ("GAFE01", "super_mario_sunshine", 1)]);
        let bundle = read(&card, &CardOptions::default()).expect("reads");

        assert_eq!(bundle.parts[0].path.as_ref().map(ToString::to_string).as_deref(), Some("nameless"));
        assert_eq!(bundle.parts[0].game, None);
        assert_eq!(bundle.parts[1].game.as_ref().unwrap().serial.as_deref(), Some("GAFE01"));
        bundle.to_vec().expect("encodes");
    }

    /// A filename is what a game wrote, and one that is no path goes without one rather than
    /// making the card one the format refuses. Its slot and its entry still say which save it is.
    #[test]
    fn a_save_whose_name_is_no_path_goes_without_one() {
        let card = card_with(64, &[("GAFE01", "..", 1), ("GAFE01", "/root", 1), ("GM4E01", "PSO_SYSTEM", 1)]);
        let bundle = read(&card, &CardOptions::default()).expect("reads");
        let paths: Vec<Option<String>> =
            bundle.parts.iter().map(|part| part.path.as_ref().map(ToString::to_string)).collect();
        assert_eq!(paths, [None, None, Some("PSO_SYSTEM".to_owned())]);
        bundle.to_vec().expect("encodes");
        assert_eq!(write(&bundle).expect("writes"), card, "and comes back from its entries");
    }

    #[test]
    fn a_card_round_trips_through_a_bundle() {
        let card = card_with(64, &[("GAFE01", "super_mario_sunshine", 2), ("GM4E01", "PSO_SYSTEM", 1)]);
        let bundle = read(&card, &CardOptions::default()).expect("reads");
        assert_eq!(write(&bundle).expect("writes"), card);
    }

    #[test]
    fn the_card_keeps_the_size_it_came_in_rather_than_shrinking_to_fit() {
        // A 128-block card holding one save must not be rebuilt as the 64-block card the save
        // would fit on: the capacity is the card's, not the saves'.
        let card = card_with(128, &[("GAFE01", "one", 1)]);
        let bundle = read(&card, &CardOptions::default()).expect("reads");
        assert_eq!(write(&bundle).expect("writes").len(), 128 * gc_memcard::BLOCK);
    }

    #[test]
    fn a_card_with_nothing_on_it_becomes_a_card_image() {
        let card = card_with(64, &[]);
        let bundle = read(&card, &CardOptions::default()).expect("an empty card is still a card");
        assert_eq!(bundle.parts.len(), 1);
        assert_eq!(bundle.parts[0].kind, one_saves::PartKind::CardImage);
        assert_eq!(write(&bundle).expect("writes"), card);
    }

    /// Every save carries its entry's fields, and one that arrives with the fields and its date
    /// alone, as a writer that dropped the opaque bytes would leave it, is written back as it was.
    #[test]
    fn a_save_s_entry_rides_as_fields_and_is_rebuilt_from_them() {
        let mut dirent = vec![0u8; ENTRY_LEN];
        dirent[..6].copy_from_slice(b"GALE01");
        dirent[6] = 0xFF;
        dirent[7] = 2;
        dirent[8..22].copy_from_slice(b"SuperSmashBros");
        dirent[MODIFIED_AT..MODIFIED_AT + 4].copy_from_slice(&842_979_996u32.to_be_bytes());
        dirent[0x2c..0x30].fill(0xFF);
        dirent[0x30..0x36].copy_from_slice(&[0x00, 0x02, 0x00, 0x03, 0x04, 0x01]);
        dirent[0x3A..0x3C].fill(0xFF);
        dirent[0x3c..0x40].copy_from_slice(&0x200u32.to_be_bytes());
        let mut builder = CardBuilder::new();
        builder.capacity((64 - gc_memcard::RESERVED_BLOCKS) * gc_memcard::BLOCK);
        builder.add(Save {
            slot: 0,
            game_code: "GALE".into(),
            maker_code: "01".into(),
            filename: "SuperSmashBros".into(),
            dirent,
            data: vec![7u8; gc_memcard::BLOCK],
        });
        let card = builder.build().expect("builds");

        let mut bundle = read(&card, &CardOptions::default()).expect("reads");
        let fields = bundle.parts[0].extensions.get::<DirentGcMc>().expect("the fields ride");
        assert_eq!((fields.image_offset, fields.comments_offset), (None, Some(0x200)));
        assert_eq!((fields.permissions, fields.copy_counter), (4, 1));
        bundle.parts[0].dirent = None;
        bundle.validate().expect("the fields need no entry beside them");
        assert_eq!(write(&bundle).expect("writes"), card);
    }

    #[test]
    fn something_that_is_not_a_card_is_refused_in_this_format_s_words() {
        assert!(matches!(read(&[1, 2, 3], &CardOptions::default()), Err(Error::WrongLength { .. })));
        assert!(matches!(
            read(&vec![0u8; 64 * gc_memcard::BLOCK], &CardOptions::default()),
            Err(Error::NotThisFormat { .. })
        ));
    }

    #[test]
    fn a_save_whose_entry_is_dated_carries_the_reading_on_its_part() {
        // The decoder is checked below; this is the wiring, which the other cards here cannot
        // reach because a builder-written entry has no time in it and `modified_at` then reports
        // absence rather than midnight in 2000.
        let mut dirent = vec![0u8; 64];
        dirent[..6].copy_from_slice(b"GALE01");
        dirent[6] = 0xFF;
        dirent[8..22].copy_from_slice(b"SuperSmashBros");
        // What a real card held, to the second.
        dirent[MODIFIED_AT..MODIFIED_AT + 4].copy_from_slice(&842_979_996u32.to_be_bytes());

        let mut builder = CardBuilder::new();
        builder.capacity((64 - gc_memcard::RESERVED_BLOCKS) * gc_memcard::BLOCK);
        builder.add(Save {
            slot: 0,
            game_code: "GALE".into(),
            maker_code: "01".into(),
            filename: "SuperSmashBros".into(),
            dirent,
            data: vec![7u8; gc_memcard::BLOCK],
        });
        let bundle = read(&builder.build().expect("builds"), &CardOptions::default()).expect("reads");

        let dirent =
            bundle.parts[0].extensions.get::<Dirent>().expect("a dated entry puts its reading on the part");
        assert!(dirent.created_at.is_none(), "a GameCube dates no creation");
        let modified = dirent.modified_at.expect("the write time");
        assert_eq!(modified.utc_offset, None, "a GameCube reading is unqualified: the console has no zone");
        assert_eq!(modified.seconds, 1_789_664_796);

        // And a save the card never dated puts no key on its part at all.
        let plain =
            read(&card_with(64, &[("GAFE01", "sunshine", 1)]), &CardOptions::default()).expect("reads");
        assert!(plain.parts[0].extensions.get::<Dirent>().is_none());
    }

    #[test]
    fn a_serial_that_is_not_ascii_is_refused_rather_than_split_inside_a_character() {
        // A save that brings no entry of its own takes its codes from its serial, split after the
        // fourth byte — which in `ABCé01` is the middle of the `é`, and panicked.
        let card = card_with(64, &[("GAFE01", "sunshine", 1)]);
        let mut bundle = read(&card, &CardOptions::default()).expect("reads");
        let entry = bundle.parts[0].dirent.clone();
        let game = Game::default().serial("ABC\u{e9}01");
        bundle.parts[0] = save_part_with(
            Format::GcCard,
            0,
            vec![1u8; gc_memcard::BLOCK],
            Some(game),
            &CardOptions::default(),
            one_saves::Extensions::new(),
        )
        .expect("a part")
        .path(one_saves::Path::name("sunshine").unwrap());

        let error = write(&bundle).expect_err("no codes to write");
        assert!(matches!(&error, Error::NotConvertible(why) if why.contains("ASCII")), "{error:?}");

        // The same serial beside an entry is never read, since the entry carries the codes.
        bundle.parts[0].dirent = entry;
        let rebuilt = MemoryCard::parse(&write(&bundle).expect("writes")).expect("reads");
        assert_eq!(rebuilt.saves()[0].game_code, "GAFE");
    }

    #[test]
    fn the_entry_time_is_the_wall_clock_the_console_showed() {
        // Both values came off real cards: the raw field, and the reading it decodes to. A
        // GameCube counts from 2000-01-01, so the conversion is the epoch and nothing else.
        for (raw, reading) in [
            // Super Smash Bros. Melee, whose card said 2026-09-17 17:06:36.
            (842_979_996u32, 1_789_664_796i64),
            // F-Zero GX, 2026-08-20 14:51:35.
            (840_552_695, 1_787_237_495),
        ] {
            let mut dirent = vec![0u8; 64];
            dirent[MODIFIED_AT..MODIFIED_AT + 4].copy_from_slice(&raw.to_be_bytes());
            assert_eq!(modified_at(&dirent), Some(reading), "{raw}");
        }

        // Those readings are seven hours off the instant each card was actually written at, which
        // is the whole reason no offset rides beside them: the console's clock was set in a menu
        // with no notion of a zone, and nothing in the entry says which one it was.

        // A field nothing ever wrote is absence rather than midnight on new year 2000.
        assert_eq!(modified_at(&[0u8; 64]), None);
        // And an entry too short to hold the field has none to read.
        assert_eq!(modified_at(&[0u8; 8]), None);
    }
}
