//! A GameCube card as Dolphin keeps one by default: a folder with a `.gci` in it for each save.
//!
//! A folder holding a `.gci` is one. It is read into the bundle a raw card with the same saves would
//! be, so `extract` writes either back out as either: the `.raw` a card always is, or with
//! `--to gci` the folder.
//!
//! One `.gci` alone, which is how a single save is passed around, is the card holding just that save.
//! `extract` writes one back where the output is named `.gci`.

use std::path::{Path, PathBuf};

use one_saves::Bundle;
use one_saves_convert::card::{self, SaveFile};
use one_saves_convert::{Format, three_ds};

use crate::{Convert, Extract, Fallible};

/// What `--from` and `--to` call the folder or one of its files, and the extension of the files.
const NAME: &str = "gci";

/// How long a save's directory entry is, which a `.gci` opens with.
const ENTRY: usize = 64;

/// The most a folder's files can come to: every block and every entry of the largest card there is,
/// 2043 blocks of 8 KiB and 127 entries.
const MAX_TOTAL: u64 = 2043 * 8192 + 127 * ENTRY as u64;

/// Whether `--to` asks for the folder, or for one of its files.
pub(crate) fn is_asked_for(args: &Extract) -> bool {
    args.to.as_deref().is_some_and(|to| to.eq_ignore_ascii_case(NAME))
}

/// Converts a GCI folder, a folder the flags say is one, or one `.gci`. `None` for anything else.
pub(crate) fn convert(args: &Convert) -> Option<Fallible> {
    if is_named_3ds(args) {
        return None;
    }
    if !args.input.is_dir() {
        return is_a_gci(args).then(|| convert_save(args));
    }
    match gcis_in(&args.input) {
        Ok(found) if found.is_empty() && !is_named_gamecube(args) => None,
        Ok(found) => Some(convert_folder(args, &found)),
        Err(error) => Some(Err(error)),
    }
}

/// Whether the input is one `.gci`: by its name, unless `--from` names another format, or because
/// `--from` says so.
///
/// Nothing in the bytes is a signature, so a file by any other name is left to be told what it is.
fn is_a_gci(args: &Convert) -> bool {
    let from = args.from.as_deref();
    from.is_some_and(|name| name.eq_ignore_ascii_case(NAME))
        || (crate::extension_of(&args.input) == NAME
            && from.and_then(Format::from_name).is_none_or(|format| format == Format::GcCard))
}

/// Whether the flags say the input is a 3DS save's, whatever is in it.
fn is_named_3ds(args: &Convert) -> bool {
    args.archive.is_some()
        || args.extdata.is_some()
        || matches!(args.system.as_deref(), Some(three_ds::SYSTEM | three_ds::NEW_SYSTEM))
}

/// Whether the flags say it is a GameCube card's, so one with no `.gci` in it is refused as that
/// rather than as whatever else a folder can be.
fn is_named_gamecube(args: &Convert) -> bool {
    let from = args.from.as_deref();
    args.system.as_deref() == Format::GcCard.system()
        || from.is_some_and(|name| {
            name.eq_ignore_ascii_case(NAME) || Format::from_name(name) == Some(Format::GcCard)
        })
}

fn convert_save(args: &Convert) -> Fallible {
    let options = options_of(args)?;
    let bundle = card::read_save(Format::GcCard, &std::fs::read(&args.input)?, &options)?;
    let output = args.output.clone().unwrap_or_else(|| args.input.with_extension(one_saves::EXTENSION));
    finish(args, &output, bundle, "GameCube GCI")
}

fn convert_folder(args: &Convert, found: &[(String, PathBuf)]) -> Fallible {
    let options = options_of(args)?;
    let mut files = Vec::with_capacity(found.len());
    let mut total = 0u64;
    for (name, path) in found {
        let data = read_gci(path)?;
        total += data.len() as u64;
        if total > MAX_TOTAL {
            return Err(format!(
                "{} holds more .gci files than the largest GameCube card has room for",
                crate::printable(&args.input.display().to_string())
            )
            .into());
        }
        files.push(SaveFile { name: name.clone(), data });
    }
    let bundle = card::read_folder(Format::GcCard, &files, &options)?;
    let output = args.output.clone().unwrap_or_else(|| crate::bundle_beside(&args.input, NAME));
    finish(args, &output, bundle, "GameCube GCI folder")
}

/// The options either is read with, refusing the flag that says something neither carries.
fn options_of(args: &Convert) -> Result<card::CardOptions, Box<dyn std::error::Error>> {
    if args.rtc_file.is_some() {
        return Err("a GameCube card keeps no clock, so --rtc-file has nothing to add to one".into());
    }
    let profile = args.from.as_deref().and_then(one_saves_convert::profile);
    Ok(card::CardOptions {
        role: args.role.as_deref().map(|role| crate::slug_flag("--role", role)).transpose()?,
        system: None,
        source: crate::source_of(args, profile.as_ref())?,
    })
}

/// Puts what the flags say of the whole card on the bundle, and writes it.
fn finish(args: &Convert, output: &Path, mut bundle: Bundle, label: &str) -> Fallible {
    // As on any card: a game in the header claims every save on it, which is the caller's to say.
    #[cfg(feature = "rom")]
    if let Some(game) = crate::identify(args)?.game {
        bundle.header.game = Some(game);
    }
    bundle.header.description.clone_from(&args.description);
    crate::write_converted_to(args, output, &bundle, label)
}

/// Writes a GameCube card as a GCI folder: a new one, or with `--force` into one already there,
/// where a save it has already is written over in the file it is in. Or as one `.gci`, where that is
/// what `--output` names and the card holds one save.
///
/// The output's name says which rather than how many saves there are, so what a command writes does
/// not change with what is on the card.
pub(crate) fn extract(args: &Extract, bundle: &Bundle) -> Fallible {
    if args.core.is_some() || args.onto.is_some() || args.rtc_file.is_some() {
        return Err("--core, --onto and --rtc-file have nothing to say about a GCI".into());
    }
    let output = args.output.clone().unwrap_or_else(|| args.input.with_extension(""));
    if output == args.input {
        return Err("the folder to write would be the bundle itself; pass --output".into());
    }
    // Asked for before anything is made, so a bundle that is no GameCube card leaves no folder.
    let new = card::write_folder(Format::GcCard, bundle, &[])?;
    if crate::extension_of(&output) == NAME && !output.is_dir() {
        let [save] = new.as_slice() else {
            return Err(format!(
                "a .gci holds one save and this card has {}; name a folder with --output for a file each",
                new.len()
            )
            .into());
        };
        crate::write_out(&output, &save.data, args.force)?;
        println!(
            "{} -> {} (GameCube GCI, {} bytes)",
            args.input.display(),
            output.display(),
            save.data.len()
        );
        return Ok(());
    }
    crate::make_dir(&output, args.force)?;

    let mut there = Vec::new();
    for (name, path) in gcis_in(&output)? {
        let mut data = read_gci(&path)?;
        data.truncate(ENTRY);
        there.push(SaveFile { name, data });
    }
    let files = card::write_folder(Format::GcCard, bundle, &there)?;
    for file in &files {
        crate::write_out(&output.join(&file.name), &file.data, args.force)?;
    }
    println!(
        "{} -> {} (GameCube GCI folder, {} save(s))",
        args.input.display(),
        output.display(),
        files.len()
    );
    Ok(())
}

/// The `.gci` files directly in `dir`, by name, in the order of their names.
///
/// Those are all Dolphin looks at: not a folder inside it, nor a save deleted in a game, which it
/// renames `.gci.deleted`. The `._` files macOS writes beside others on a disk it cannot keep their
/// attributes on end in `.gci` too, and are passed over.
fn gcis_in(dir: &Path) -> Result<Vec<(String, PathBuf)>, Box<dyn std::error::Error>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let shown = name.to_string_lossy();
        if !shown.to_ascii_lowercase().ends_with(".gci")
            || shown.starts_with("._")
            || entry.file_type()?.is_dir()
        {
            continue;
        }
        let name = name
            .to_str()
            .ok_or_else(|| {
                format!("{} is not named in UTF-8", crate::printable(&entry.path().display().to_string()))
            })?
            .to_owned();
        found.push((name, entry.path()));
    }
    found.sort();
    Ok(found)
}

/// One of the folder's files, which has to be a plain file: a link is refused, since what it points
/// at is not in the folder the user named.
fn read_gci(path: &Path) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    Ok(crate::read_beside(path, MAX_TOTAL)?.ok_or_else(|| {
        format!("{} went away while it was read", crate::printable(&path.display().to_string()))
    })?)
}
