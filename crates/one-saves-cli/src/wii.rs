//! Wii saves: a title's folder out of Dolphin's NAND or SaveGame Manager GX's backups, or the
//! `data.bin` a console exports to its SD card.
//!
//! Dolphin's folder names the title, `title/00010000/524d4745/data`, and `fst.bin` at the root of
//! its NAND has the permissions. A backup's names neither, and is known by the `banner.bin` in it. An
//! export is known by what it holds, whatever it is called, and its files are taken out of it unless
//! `--keep-export` says to carry it whole.
//!
//! A Virtual Console title's save is a Wii's unless `--system` asks for the save memory inside it.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use one_saves_convert::n64::N64Options;
use one_saves_convert::raw::RawOptions;
use one_saves_convert::wii::{self, Content, File, Files, SdFile, WiiOptions, WiiSave};
use one_saves_convert::{Format, n64, raw, three_ds};

use crate::folder::{self, make_path, names_of, write_file};
use crate::{Convert, Extract, Fallible, make_dir};

/// The Super NES's slug, whose save memory a Virtual Console title keeps as it is.
const SNES: &str = "snes";

/// The longest Dolphin's file table is read to. A console's own NAND has room for 6143 entries.
const MAX_FST: u64 = 6143 * 32;

/// The most of a `banner.bin` or a `data.bin` that is looked at to tell what it is.
const MAX_PEEK: usize = wii::EXPORT_PLAIN_END;

/// Where a save was found.
enum Found {
    /// The folder of a title's files, and the title where the folders above it name one.
    Title { data: PathBuf, title_id: Option<u64> },
    /// An export.
    Export(PathBuf),
    /// The input is the file a Virtual Console title keeps an N64 cartridge's save in, by this name.
    N64(String),
}

/// Converts what is a Wii save's: a title's folder, a folder holding one save, an export, or a
/// Virtual Console title's N64 file. `None` for anything else, which `--sd-files` and
/// `--keep-export` say nothing about.
pub(crate) fn convert(args: &Convert) -> Option<Fallible> {
    // A format named outright is the caller's word on what the file is, and so are a 3DS's flags.
    if args.archive.is_some()
        || args.extdata.is_some()
        || args.from.as_deref().and_then(Format::from_name).is_some()
        || matches!(args.system.as_deref(), Some(three_ds::SYSTEM | three_ds::NEW_SYSTEM))
    {
        return refuse_strays(args);
    }
    match find(args) {
        Ok(Some(found)) => Some(convert_found(args, &found)),
        Ok(None) => refuse_strays(args),
        Err(error) => Some(Err(error)),
    }
}

/// Refuses the flags only a Wii save takes, on anything else.
fn refuse_strays(args: &Convert) -> Option<Fallible> {
    (args.keep_export || args.sd_files.is_some())
        .then(|| Err("--keep-export and --sd-files are for a Wii save, and this is not one".into()))
}

/// Works out where the input keeps a save.
fn find(args: &Convert) -> Result<Option<Found>, Box<dyn std::error::Error>> {
    let input = &args.input;
    let is_wii = args.system.as_deref() == Some(wii::SYSTEM);
    if !std::fs::symlink_metadata(input).is_ok_and(|metadata| metadata.is_dir()) {
        if peek(input).is_some_and(|bytes| wii::is_export(&bytes)) {
            return Ok(Some(Found::Export(input.clone())));
        }
        if let Some(name) = input.file_name().and_then(|name| name.to_str())
            && n64::virtual_console_code(name).is_some()
            && args.system.as_deref().is_none_or(|system| system == n64::SYSTEM)
        {
            return Ok(Some(Found::N64(name.to_owned())));
        }
        if is_wii {
            return Err("a Wii save is the folder of its title's files, or the data.bin a console exports; \
                        this file is neither"
                .into());
        }
        return Ok(None);
    }

    let names = names_of(input)?;
    let title_of = |above: &[String]| match above {
        [.., title, high, low] if title == "title" => wii::title_id_of_names(high, low),
        _ => None,
    };
    if let [above @ .., last] = names.as_slice()
        && last == "data"
        && let Some(id) = title_of(above)
    {
        return Ok(Some(Found::Title { data: input.clone(), title_id: Some(id) }));
    }
    if let Some(id) = title_of(&names) {
        let data = input.join("data");
        if !data.is_dir() {
            return Err(format!("{} has no data folder, where a title keeps its save", shown(input)).into());
        }
        return Ok(Some(Found::Title { data, title_id: Some(id) }));
    }
    if peek(&input.join(wii::BANNER)).is_some_and(|bytes| wii::is_banner(&bytes)) {
        return Ok(Some(Found::Title { data: input.clone(), title_id: None }));
    }

    let mut below = saves_below(input)?;
    match below.len() {
        0 if is_wii => Ok(Some(Found::Title { data: input.clone(), title_id: None })),
        0 => Ok(None),
        1 => Ok(below.pop()),
        several => Err(format!(
            "{} holds {several} Wii saves, and a bundle here holds one; name the title's own folder, or its \
             data.bin",
            shown(input)
        )
        .into()),
    }
}

/// The saves below a folder: an export in it, as SaveGame Manager GX and a title's folder on an SD
/// card keep one, a title of a NAND whose root it is, and an export on an SD card whose root it is.
/// `extract` writes the last two, so it reads back what it wrote.
///
/// Every folder looked in is a real one, not a link: see [`folder::below`].
fn saves_below(root: &Path) -> Result<Vec<Found>, Box<dyn std::error::Error>> {
    let mut found = Vec::new();
    let mut add_export = |dir: &Path| {
        let path = dir.join("data.bin");
        if peek(&path).is_some_and(|bytes| wii::is_export(&bytes)) {
            found.push(Found::Export(path));
        }
    };
    add_export(root);
    for (_, title) in folders_in(root, &["private", "wii", "title"])? {
        add_export(&title);
    }
    for (high, group) in folders_in(root, &["title"])? {
        for (low, title) in folders_in(&group, &[])? {
            if let Some(id) = wii::title_id_of_names(&high, &low)
                && let Some(data) = folder::below(&title, &["data"])
                && std::fs::read_dir(&data).is_ok_and(|mut entries| entries.next().is_some())
            {
                found.push(Found::Title { data, title_id: Some(id) });
            }
        }
    }
    // `extract` writes the files of a title it has no ID for in a folder of their own.
    if let Some(data) = folder::below(root, &["data"])
        && peek(&data.join(wii::BANNER)).is_some_and(|bytes| wii::is_banner(&bytes))
    {
        found.push(Found::Title { data, title_id: None });
    }
    Ok(found)
}

/// The folders in the one `segments` name under `root`, by name, in the order of their names. None
/// where it is not there. A link is not one, whatever it points at.
fn folders_in(root: &Path, segments: &[&str]) -> Result<Vec<(String, PathBuf)>, Box<dyn std::error::Error>> {
    let Some(dir) = folder::below(root, segments) else { return Ok(Vec::new()) };
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir()
            && let Ok(name) = entry.file_name().into_string()
        {
            found.push((name, entry.path()));
        }
    }
    found.sort();
    Ok(found)
}

/// The start of a file, or `None` where there is no file to read there.
fn peek(path: &Path) -> Option<Vec<u8>> {
    if !std::fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(MAX_PEEK as u64).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn shown(path: &Path) -> String {
    crate::printable(&path.display().to_string())
}

fn convert_found(args: &Convert, found: &Found) -> Fallible {
    if args.role.is_some() {
        return Err("a Wii save's form decides its parts' roles, so --role has nothing to name".into());
    }
    if args.rtc_file.is_some() {
        return Err("a Wii's clock is the console's, and no part of a save".into());
    }
    let system = args.system.as_deref().unwrap_or(match found {
        Found::N64(_) => n64::SYSTEM,
        _ => wii::SYSTEM,
    });
    if system != wii::SYSTEM && (args.keep_export || args.sd_files.is_some()) {
        return Err(
            format!("--keep-export and --sd-files are for a Wii's save, and --system says {system}").into()
        );
    }
    if system != n64::SYSTEM
        && (args.n64_save.is_some() || args.n64_order.is_some() || args.n64_game.is_some())
    {
        return Err("the --n64 flags are for a cartridge's save memory; --system n64 takes that out of a \
                    Virtual Console title's save"
            .into());
    }

    let save = match found {
        Found::N64(name) => return convert_n64(args, name, &std::fs::read(&args.input)?),
        Found::Export(path) => {
            // One found in a folder is a file the user never named, so a link there is refused.
            let bytes = if *path == args.input {
                std::fs::read(path)?
            } else {
                crate::read_beside(path, folder::MAX_TOTAL)?
                    .ok_or_else(|| format!("{} went away while it was read", shown(path)))?
            };
            if args.keep_export {
                WiiSave { title_id: None, content: Content::Export(bytes), sd: Vec::new() }
            } else {
                wii::open_export(&bytes)?
            }
        }
        Found::Title { data, title_id } => {
            if args.keep_export {
                return Err("--keep-export is for a console's data.bin, and this is a folder of files".into());
            }
            WiiSave {
                title_id: *title_id,
                content: Content::Files(read_title(data, *title_id)?),
                sd: Vec::new(),
            }
        }
    };
    if system != wii::SYSTEM {
        return convert_virtual_console(args, &save, system);
    }

    let mut save = save;
    if let Some(dir) = &args.sd_files {
        save.sd = read_sd(dir)?;
    }
    let options = WiiOptions {
        game: game_of(args)?,
        source: source_of(args)?,
        description: args.description.clone(),
        bundled_at: None,
    };
    let bundle = wii::read(&save, &options)?;
    let mut label = match &save.content {
        Content::Export(_) => "Wii save export".to_owned(),
        Content::Files(_) => "Wii save files".to_owned(),
    };
    if !save.sd.is_empty() {
        label = format!("{label} and {} on the SD card", save.sd.len());
    }
    crate::write_converted_to(args, &output_of(args), &bundle, &label)?;
    if let Found::Export(path) = found
        && args.sd_files.is_none()
        && let Some(own) = own_sd_files(path)?
    {
        println!(
            "note: this game keeps files of its own on the SD card, in {}; --sd-files carries them too",
            shown(&own)
        );
    }
    if save.title_id.is_none() && matches!(save.content, Content::Files(_)) {
        println!(
            "note: nothing here names the title, so the bundle does not either; a folder named for it, as \
             Dolphin's title/00010000/524d4745/data is, says which"
        );
    }
    Ok(())
}

/// The bundle beside the input: a file's by its extension, a folder's by its whole name. A title's
/// `data` folder and an export are all named alike, but the caller named one of them.
fn output_of(args: &Convert) -> PathBuf {
    args.output.clone().unwrap_or_else(|| {
        if args.input.is_dir() {
            crate::bundle_beside(&args.input, wii::SYSTEM)
        } else {
            args.input.with_extension(one_saves::EXTENSION)
        }
    })
}

// Only reading a ROM can fail, so without `rom` nothing here does.
#[cfg_attr(not(feature = "rom"), allow(clippy::unnecessary_wraps))]
fn game_of(args: &Convert) -> Result<Option<one_saves::Game>, Box<dyn std::error::Error>> {
    #[cfg(feature = "rom")]
    return Ok(crate::identify(args)?.game);
    #[cfg(not(feature = "rom"))]
    {
        let _ = args;
        Ok(None)
    }
}

fn source_of(args: &Convert) -> Result<Option<one_saves::Source>, Box<dyn std::error::Error>> {
    let profile = args.from.as_deref().and_then(one_saves_convert::profile);
    crate::source_of(args, profile.as_ref())
}

/// The source of save memory out of a Virtual Console title, which is the emulator in the title
/// whatever ran the title. The flags can say which versions those were, and name nothing else.
fn virtual_console_source_of(
    args: &Convert,
    system: &str,
) -> Result<one_saves::Source, Box<dyn std::error::Error>> {
    let title = wii::virtual_console_source(system);
    let Some(given) = source_of(args)? else { return Ok(title) };
    let agrees =
        |given: &Option<one_saves::Name>, own: &Option<one_saves::Name>| given.is_none() || given == own;
    if !agrees(&given.app, &title.app)
        || !agrees(&given.core, &title.core)
        || !agrees(&given.platform, &title.platform)
        || given.device_kind != title.device_kind && given.device_kind.is_some()
    {
        return Err(
            "the emulator in a Virtual Console title is what wrote the save memory in it, so --from, \
                    --core and --platform have nothing else to say about where that came from"
                .into(),
        );
    }
    Ok(given.device_kind(title.device_kind).app(title.app).core(title.core).platform(title.platform))
}

/// A title's files and directories, as the console names them, with the permissions Dolphin keeps
/// for them where the folder is in its NAND.
fn read_title(data: &Path, title_id: Option<u64>) -> Result<Files, Box<dyn std::error::Error>> {
    let found = folder::walk(data, wii::console_name)?;
    let mut permissions = match title_id {
        Some(id) => dolphin_permissions(data, id)?,
        None => std::collections::BTreeMap::default(),
    };
    let files = found
        .files
        .into_iter()
        .map(|(path, data)| File { access: permissions.remove(&path), path, data })
        .collect();
    let directories = found
        .directories
        .into_iter()
        .map(|(path, _)| {
            let access = permissions.remove(&path);
            (path, access)
        })
        .collect();
    Ok(Files { files, directories })
}

/// What `fst.bin` says of a title's files, at the root of the NAND four folders above its `data`.
///
/// One Dolphin could not read either is passed over with a note, since Dolphin starts a new one
/// then and the files are still the save.
fn dolphin_permissions(
    data: &Path,
    title_id: u64,
) -> Result<
    std::collections::BTreeMap<one_saves::Path, one_saves::extension::WiiAccess>,
    Box<dyn std::error::Error>,
> {
    let absolute = std::path::absolute(data)?;
    let Some(nand) = absolute.ancestors().nth(4) else { return Ok(std::collections::BTreeMap::default()) };
    let path = nand.join("fst.bin");
    let read = crate::read_beside(&path, MAX_FST).and_then(|bytes| match bytes {
        Some(bytes) => wii::dolphin_permissions(&bytes, title_id).map_err(|e| e.to_string()),
        None => Ok(std::collections::BTreeMap::default()),
    });
    Ok(read.unwrap_or_else(|why| {
        eprintln!("note: {}: {why}, so the files' permissions are left out", shown(&path));
        std::collections::BTreeMap::default()
    }))
}

/// The folder a game keeps files of its own in, on the SD card its export was found on:
/// `private/wii/app/<code>`, beside the export's `private/wii/title/<code>`.
fn own_sd_files(export: &Path) -> Result<Option<PathBuf>, Box<dyn std::error::Error>> {
    let names = names_of(export)?;
    let [.., private, wii, title, code, _] = names.as_slice() else { return Ok(None) };
    if private != "private" || wii != "wii" || title != "title" {
        return Ok(None);
    }
    let export = std::path::absolute(export)?;
    let own = export.ancestors().nth(3).map(|wii| wii.join("app").join(code));
    Ok(own.filter(|dir| dir.is_dir()))
}

/// The files under a folder on an SD card, at their paths from the card's root, which is the folder
/// holding `private/wii`. `private` alone is not enough to go by: macOS keeps folders of its own
/// under a `/private`.
fn read_sd(dir: &Path) -> Result<Vec<SdFile>, Box<dyn std::error::Error>> {
    let names = names_of(dir)?;
    let (dir, root) = if let Some(at) = names.windows(2).rposition(|pair| pair == ["private", "wii"]) {
        (dir.to_path_buf(), names[at..].to_vec())
    } else if let Some(wii) = folder::below(dir, &["private", "wii"]) {
        (wii, vec!["private".to_owned(), "wii".to_owned()])
    } else {
        return Err(format!(
            "{} is not in an SD card's private/wii folder, where a game's own files are",
            shown(dir)
        )
        .into());
    };
    folder::walk(&dir, str::to_owned)?
        .files
        .into_iter()
        .map(|(path, data)| {
            let path = one_saves::Path::new(root.iter().chain(path.segments()).cloned())?;
            Ok(SdFile { path, data })
        })
        .collect()
}

/// Takes another system's save memory out of a Virtual Console title's files, as `--system` asks.
fn convert_virtual_console(args: &Convert, save: &WiiSave, system: &str) -> Fallible {
    if !matches!(system, n64::SYSTEM | SNES) {
        return Err(format!(
            "this is a Wii title's save; the save memory in a Virtual Console title's can be taken out with \
             --system n64 or --system snes, and not for {system}"
        )
        .into());
    }
    let Content::Files(files) = &save.content else {
        return Err("the save memory in an export is in its files, which --keep-export leaves shut".into());
    };
    let file = wii::virtual_console_file(files, system).ok_or_else(|| {
        format!("this title keeps no {system} save memory; leave --system out to carry it as a Wii's save")
    })?;
    if system == n64::SYSTEM {
        return convert_n64(args, file.path.file_name(), &file.data);
    }
    let options = RawOptions {
        system: Some(system.to_owned()),
        source: Some(virtual_console_source_of(args, system)?),
        game: game_of(args)?,
        description: args.description.clone(),
        ..RawOptions::default()
    };
    let bundle = raw::wrap(&file.data, &options)?;
    crate::write_converted_to(
        args,
        &output_of(args),
        &bundle,
        "Super NES save out of a Virtual Console title",
    )
}

/// Reads the file a Virtual Console title keeps an N64 cartridge's save in.
fn convert_n64(args: &Convert, name: &str, bytes: &[u8]) -> Fallible {
    if args.n64_order.is_some() || args.n64_game.is_some() {
        return Err("a Virtual Console title keeps the console's word order and no Controller Paks, so \
                    --n64-order and --n64-game have nothing to say about one"
            .into());
    }
    let chip = args.n64_save.as_deref().map(crate::n64::parse_chip).transpose()?;
    let options = N64Options {
        source: Some(virtual_console_source_of(args, n64::SYSTEM)?),
        game: game_of(args)?,
        description: args.description.clone(),
        bundled_at: None,
    };
    let bundle = n64::wrap_virtual_console(name, bytes, chip, &options)?;
    let chip = n64::cartridge(&bundle)?.map_or_else(String::new, |(save, _)| format!("{save} "));
    let label = format!("N64 {chip}save out of a Virtual Console title");
    crate::write_converted_to(args, &output_of(args), &bundle, &label)
}

/// Writes a Wii save back out: its files as Dolphin keeps them, under `title/<high>/<low>/data`, or
/// `data` where nothing names the title; or its export as `private/wii/title/<code>/data.bin`, where
/// a console looks for it on an SD card, or as the `.bin` `--output` names. The files the game keeps
/// on the SD card go where they are on one.
pub(crate) fn extract(args: &Extract, bundle: &one_saves::Bundle) -> Fallible {
    if args.to.is_some() || args.core.is_some() || args.onto.is_some() || args.rtc_file.is_some() {
        return Err(
            "a Wii save is written back as the files it holds, so --to, --core, --onto and --rtc-file \
                    have nothing to say about one"
                .into(),
        );
    }
    let save = wii::write(bundle)?;
    let output = args.output.clone().unwrap_or_else(|| args.input.with_extension(""));
    if output == args.input {
        return Err("the folder to write would be the bundle itself; pass --output".into());
    }
    let one_file = crate::extension_of(&output) == "bin" && !output.is_dir();
    let mut written = save.sd.len();
    match &save.content {
        Content::Export(bytes) if one_file => {
            if !save.sd.is_empty() {
                return Err(format!(
                    "this save holds {} file(s) of its game's beside the export; name a folder with --output",
                    save.sd.len()
                )
                .into());
            }
            crate::write_out(&output, bytes, args.force)?;
            println!(
                "{} -> {} (Wii save export, {} bytes)",
                args.input.display(),
                output.display(),
                bytes.len()
            );
            return Ok(());
        }
        Content::Files(_) if one_file => {
            return Err("this bundle holds a save's files, and an export of them takes a console's key to \
                        sign; name a folder with --output"
                .into());
        }
        Content::Export(bytes) => {
            make_dir(&output, args.force)?;
            let path = wii::export_part(bundle).and_then(|part| part.path.as_ref());
            let path = path.ok_or("the export has no path")?;
            write_file(&output, path.segments(), bytes, args.force)?;
            written += 1;
        }
        Content::Files(files) => {
            make_dir(&output, args.force)?;
            if !files.files.is_empty() || !files.directories.is_empty() {
                let data = match save.title_id {
                    Some(id) => make_path(&output, &wii::data_directory(id))?,
                    None => make_path(&output, &["data".to_owned()])?,
                };
                let named = |path: &one_saves::Path| -> Vec<String> {
                    path.segments().iter().map(|segment| wii::dolphin_name(segment)).collect()
                };
                for path in files.directories.keys() {
                    make_path(&data, &named(path))?;
                }
                for file in &files.files {
                    write_file(&data, &named(&file.path), &file.data, args.force)?;
                }
                written += files.files.len();
                if files.files.iter().any(|file| file.access.is_some()) {
                    println!(
                        "note: a folder has no place for the files' permissions, which the bundle keeps; \
                         Dolphin gives them its own"
                    );
                }
            }
        }
    }
    for file in &save.sd {
        write_file(&output, file.path.segments(), &file.data, args.force)?;
    }
    println!("{} -> {} (Wii save, {written} file(s))", args.input.display(), output.display());
    Ok(())
}
