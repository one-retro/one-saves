//! Nintendo 3DS saves: a folder of a save manager's backup or an emulator's archive, a folder off a
//! console's SD card, or a game card's save memory.
//!
//! A backup folder is the files form. Which archive it holds is told by the folders above it,
//! JKSM's `Saves` and `ExtData`, Checkpoint's `saves` and `extdata`, and an emulator's `title` and
//! `extdata`, or by `--archive`. A folder under `Nintendo 3DS` is the SD files form, and a file named
//! `--system 3ds` is the card's save memory.
//!
//! Citra and Azahar keep each archive's format in a file of their own, which is read where they
//! keep it and written beside the folders `extract` writes.

use std::path::{Path, PathBuf};

use clap::ValueEnum;
use one_saves::Bundle;
use one_saves_convert::three_ds::{self, Archive, ArchiveKind, Backup, Dump, File, Form, ThreeDsOptions};

use crate::folder::{self, make_path, names_of, write_file};
use crate::{Convert, Extract, Fallible, make_dir};

/// What follows a folder's name in the file beside it that holds its archive's format, as
/// Citra's and Azahar's `00000001.metadata` sits beside the save archive's folder `00000001`.
const METADATA_SUFFIX: &str = ".metadata";

/// The file Citra and Azahar keep an extdata archive's format in, at the top of its folder.
const EXTDATA_METADATA: &str = "metadata";

/// How long either file is: the 16 bytes of the struct the emulator writes.
const METADATA_LEN: u64 = 16;

/// Which archive a backup folder holds, for `--archive`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum ArchiveArg {
    /// The game's save archive.
    Savedata,
    /// Its extdata.
    Extdata,
}

impl From<ArchiveArg> for ArchiveKind {
    fn from(arg: ArchiveArg) -> Self {
        match arg {
            ArchiveArg::Savedata => ArchiveKind::Savedata,
            ArchiveArg::Extdata => ArchiveKind::Extdata,
        }
    }
}

/// Converts what is a 3DS save's: a folder, unless it was already taken for a GameCube card's, and
/// a file `--system` names a 3DS save, which is a card's save memory. `None` for anything else,
/// which `--archive` and `--extdata` say nothing about.
pub(crate) fn convert(args: &Convert) -> Option<Fallible> {
    if std::fs::symlink_metadata(&args.input).is_ok_and(|metadata| metadata.is_dir()) {
        return Some(convert_dir(args));
    }
    if matches!(args.system.as_deref(), Some(three_ds::SYSTEM | three_ds::NEW_SYSTEM)) {
        return Some(
            std::fs::read(&args.input).map_err(Into::into).and_then(|bytes| convert_card(args, bytes)),
        );
    }
    if args.archive.is_some() || args.extdata.is_some() {
        return Some(Err("--archive and --extdata are for a folder of a 3DS save's files".into()));
    }
    None
}

/// The options a 3DS save is read with.
fn options_of(args: &Convert) -> Result<ThreeDsOptions, Box<dyn std::error::Error>> {
    #[cfg(feature = "rom")]
    let game = crate::identify(args)?.game;
    #[cfg(not(feature = "rom"))]
    let game = None;
    let profile = args.from.as_deref().and_then(one_saves_convert::profile);
    Ok(ThreeDsOptions {
        game,
        source: crate::source_of(args, profile.as_ref())?,
        description: args.description.clone(),
        system: args.system.as_deref().map(|system| crate::slug_flag("--system", system)).transpose()?,
        ..ThreeDsOptions::default()
    })
}

/// Refuses the flags that say something no 3DS save carries.
fn refuse_flags(args: &Convert) -> Fallible {
    if args.role.is_some() {
        return Err("a 3DS save's form decides its parts' roles, so --role has nothing to name".into());
    }
    if args.rtc_file.is_some() {
        return Err("a 3DS card keeps no clock; the console's is no part of a save".into());
    }
    Ok(())
}

/// Reads a game card's save memory, as GodMode9 or a cartridge reader dumps it.
fn convert_card(args: &Convert, bytes: Vec<u8>) -> Fallible {
    refuse_flags(args)?;
    if args.archive.is_some() || args.extdata.is_some() {
        return Err("--archive and --extdata are for a folder of a 3DS save's files".into());
    }
    let length = bytes.len();
    let bundle = three_ds::read_dump(&Dump { card: Some(bytes), sd: Vec::new() }, &options_of(args)?)?;
    crate::write_converted(args, &bundle, &format!("3DS card's save memory, {length} bytes"))
}

/// Reads a folder: a backup of an archive, or files off a console's SD card.
fn convert_dir(args: &Convert) -> Fallible {
    refuse_flags(args)?;
    let output = args.output.clone().unwrap_or_else(|| crate::bundle_beside(&args.input, "3ds"));
    let (bundle, label) = match sd_root_of(&args.input)? {
        Some(root) => from_sd(args, &root)?,
        None => from_backup(args)?,
    };
    let encoded = bundle.to_vec()?;
    crate::write_out(&output, &encoded, args.force)?;
    println!(
        "{} -> {} ({label}, {} part(s), {} bytes)",
        args.input.display(),
        output.display(),
        bundle.parts.len(),
        encoded.len()
    );
    Ok(())
}

type Read = Result<(Bundle, String), Box<dyn std::error::Error>>;

/// Reads a folder under `Nintendo 3DS` on a console's SD card, whose path from the card's root is
/// `root`.
fn from_sd(args: &Convert, root: &[String]) -> Read {
    if args.archive.is_some() || args.extdata.is_some() {
        return Err("a folder off the SD card holds the console's encrypted files, which name their \
                    own archives; --archive and --extdata are for a backup's"
            .into());
    }
    let sd = folder::walk(&args.input, str::to_owned)?
        .files
        .into_iter()
        .map(|(path, data)| Ok(File::new(join(root, &path)?, data)))
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
    let count = sd.len();
    let bundle = three_ds::read_dump(&Dump { card: None, sd }, &options_of(args)?)?;
    Ok((bundle, format!("3DS SD card files, {count} encrypted")))
}

/// Reads a folder of a save manager's or an emulator's backup of an archive, and the extdata's
/// beside it where `--extdata` names one.
fn from_backup(args: &Convert) -> Read {
    let kind = match args.archive {
        Some(kind) => kind.into(),
        None => archive_of(&args.input).ok_or(
            "cannot tell which archive this folder holds from the folders above it; pass --archive \
             savedata or --archive extdata",
        )?,
    };
    let mut backup = Backup::default();
    *slot(&mut backup, kind) = Some(read_archive(&args.input, kind)?);
    if let Some(extdata) = &args.extdata {
        if kind == ArchiveKind::Extdata {
            return Err("--extdata adds the extdata to a save archive, and this folder is the extdata".into());
        }
        backup.extdata = Some(read_archive(extdata, ArchiveKind::Extdata)?);
    }
    let count = |archive: &Option<Archive>| archive.as_ref().map_or(0, |archive| archive.files.len());
    let label = format!(
        "3DS save files, {} of the save archive and {} of extdata",
        count(&backup.savedata),
        count(&backup.extdata)
    );
    Ok((three_ds::read_backup(&backup, &options_of(args)?)?, label))
}

fn slot(backup: &mut Backup, kind: ArchiveKind) -> &mut Option<Archive> {
    match kind {
        ArchiveKind::Savedata => &mut backup.savedata,
        ArchiveKind::Extdata => &mut backup.extdata,
    }
}

/// The archive the folders above a backup say it holds: JKSM's `Saves` and `ExtData`, Checkpoint's
/// `saves` and `extdata`, and an emulator's `title` and `extdata`. The nearest says.
fn archive_of(dir: &Path) -> Option<ArchiveKind> {
    let absolute = std::path::absolute(dir).ok()?;
    absolute.ancestors().find_map(|ancestor| {
        let name = ancestor.file_name()?.to_str()?.to_ascii_lowercase();
        match name.as_str() {
            "saves" | "title" => Some(ArchiveKind::Savedata),
            "extdata" => Some(ArchiveKind::Extdata),
            _ => None,
        }
    })
}

/// The segments from the SD card's root down to `dir`, where it is under `Nintendo 3DS` on a
/// console's SD card.
fn sd_root_of(dir: &Path) -> Result<Option<Vec<String>>, Box<dyn std::error::Error>> {
    let names = names_of(dir)?;
    let Some(at) = names.iter().rposition(|name| name == three_ds::SD_ROOT) else { return Ok(None) };
    // Citra and Azahar keep an SD card of their own, under an ID0 of zeros, and its files are
    // decrypted: a folder there is a backup of an archive, which the folders above name.
    if names.get(at + 1).is_some_and(|id0| three_ds::is_emulator_id0(id0)) {
        return Ok(None);
    }
    Ok(Some(names[at..].to_vec()))
}

/// Whether `dir` is in the SD card Citra or Azahar keeps, under an ID0 of zeros.
fn in_emulator_sd(dir: &Path) -> Result<bool, Box<dyn std::error::Error>> {
    let names = names_of(dir)?;
    Ok(names
        .iter()
        .rposition(|name| name == three_ds::SD_ROOT)
        .is_some_and(|at| names.get(at + 1).is_some_and(|id0| three_ds::is_emulator_id0(id0))))
}

fn join(root: &[String], path: &one_saves::Path) -> Result<one_saves::Path, Box<dyn std::error::Error>> {
    Ok(one_saves::Path::new(root.iter().cloned().chain(path.segments().iter().cloned()))?)
}

/// An archive's files and empty directories, out of a folder, and its format where Citra or
/// Azahar kept it.
///
/// They keep a save archive's format beside its folder, as `00000001.metadata` beside
/// `00000001`, and `extract` writes each archive's that way too. They keep an extdata archive's
/// at the top of its folder, as `metadata`, which is read from there only in their own SD card.
/// That file is theirs rather than the game's, so it is not carried as a file of the archive. The
/// `icon` beside it is the save's, the one the game gave the console when it created the extdata,
/// so it is carried like any other file, as a PS2 save's `icon.sys` is.
fn read_archive(dir: &Path, kind: ArchiveKind) -> Result<Archive, Box<dyn std::error::Error>> {
    let found = folder::walk(dir, str::to_owned)?;
    let mut files: Vec<File> = found.files.into_iter().map(|(path, data)| File::new(path, data)).collect();
    let empty = found.directories.into_iter().filter(|(_, holds)| !holds).map(|(path, _)| path).collect();
    let mut format = None;
    if kind == ArchiveKind::Extdata
        && in_emulator_sd(dir)?
        && let Some(at) = files.iter().position(|file| file.path.segments() == [EXTDATA_METADATA])
    {
        let file = files.remove(at);
        let shown = dir.join(EXTDATA_METADATA);
        format = Some(format_of(&shown, kind, &file.data)?);
    }
    if format.is_none()
        && let Some(beside) = metadata_beside(dir)?
        && let Some(bytes) = crate::read_beside(&beside, METADATA_LEN)?
    {
        format = Some(format_of(&beside, kind, &bytes)?);
    }
    Ok(Archive { files, empty, format })
}

/// The file beside `dir` that holds its archive's format: `<folder>.metadata`.
fn metadata_beside(dir: &Path) -> Result<Option<PathBuf>, Box<dyn std::error::Error>> {
    let absolute = std::path::absolute(dir)?;
    let Some(name) = absolute.file_name() else { return Ok(None) };
    let mut name = name.to_os_string();
    name.push(METADATA_SUFFIX);
    Ok(Some(absolute.with_file_name(name)))
}

/// An archive's format out of the file at `path`, which holds `bytes`.
fn format_of(
    path: &Path,
    kind: ArchiveKind,
    bytes: &[u8],
) -> Result<one_saves::extension::ThreeDsFormat, Box<dyn std::error::Error>> {
    three_ds::metadata(kind, bytes)
        .map_err(|e| format!("{}: {e}", crate::printable(&path.display().to_string())).into())
}

/// Writes a 3DS save back out as a folder: the files form's archives under `savedata` and
/// `extdata`, ready to copy into a save manager's backup folder; or a card's save memory as
/// `cartridge.sav` and the SD files under `Nintendo 3DS`, ready to copy onto the SD card's root.
pub(crate) fn extract(args: &Extract, bundle: &Bundle, form: Form) -> Fallible {
    let output = args.output.clone().unwrap_or_else(|| args.input.with_extension(""));
    if output == args.input {
        return Err("the folder to write would be the bundle itself; pass --output".into());
    }
    make_dir(&output, args.force)?;
    let mut written = 0usize;
    match form {
        Form::Files => {
            let backup = three_ds::write_backup(bundle)?;
            for (kind, archive) in
                [(ArchiveKind::Savedata, &backup.savedata), (ArchiveKind::Extdata, &backup.extdata)]
            {
                let Some(archive) = archive else { continue };
                let root = output.join(kind.segment());
                make_dir(&root, args.force)?;
                for file in &archive.files {
                    write_file(&root, file.path.segments(), &file.data, args.force)?;
                    written += 1;
                }
                for directory in &archive.empty {
                    make_path(&root, directory.segments())?;
                }
                if let Some(format) = archive.format {
                    // Beside the folder rather than in it, so a save manager restoring the folder
                    // puts nothing in the archive that was not there.
                    if let Some(file) = three_ds::metadata_file(kind, &format) {
                        let name = format!("{}{METADATA_SUFFIX}", kind.segment());
                        crate::write_out(&output.join(&name), &file, args.force)?;
                        written += 1;
                        println!(
                            "note: {name} holds the {}'s format; Citra and Azahar keep it {}",
                            kind.segment(),
                            match kind {
                                ArchiveKind::Savedata => "beside the folder, as data/00000001.metadata",
                                ArchiveKind::Extdata => "inside the folder, as metadata",
                            }
                        );
                    } else {
                        println!(
                            "note: the {} was created for {} directories and {} files; the bundle keeps that \
                             for a save manager restoring it",
                            kind.segment(),
                            format.directories,
                            format.files
                        );
                    }
                }
            }
            if backup.secure_value.is_some() {
                println!(
                    "note: the bundle keeps the save's secure value, which no file holds; restoring it needs a save manager that sets one"
                );
            }
        }
        Form::Dump => {
            let dump = three_ds::write_dump(bundle)?;
            if let Some(card) = &dump.card {
                crate::write_out(&output.join("cartridge.sav"), card, args.force)?;
                written += 1;
            }
            for file in &dump.sd {
                write_file(&output, file.path.segments(), &file.data, args.force)?;
                written += 1;
            }
            if !dump.sd.is_empty() {
                println!(
                    "note: the SD files are encrypted for the console that wrote them, and open on no other"
                );
            }
        }
    }
    println!("{} -> {} (3DS save, {written} file(s))", args.input.display(), output.display());
    Ok(())
}
