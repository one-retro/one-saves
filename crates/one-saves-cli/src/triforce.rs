//! Triforce saves: the files Dolphin keeps for an arcade game in its `Triforce` folder.
//!
//! A game's `tribackup` or `tridimm` is its cabinet's memory, and brings the cards beside it along as
//! one device. A `tricard` on its own is that player's card. The folder is the cabinet of the one game
//! in it. Each file's name says whose it is, by the ID Dolphin gives the game, and which reader a card
//! was in; `--role` takes one place's save alone, or says that a card goes in another reader.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use one_saves::Bundle;
use one_saves_convert::Format;
use one_saves_convert::triforce::{self, File, Memory, Place, TriforceOptions, TriforceSave};

use crate::folder::write_file;
use crate::{Convert, Extract, Fallible, make_dir};

/// The media board's settings, which Dolphin makes for whichever game runs first, and which so tell its
/// folder from any other before a game has saved in it.
const BOARD_SETTINGS: &str = "trinetcfg.bin";

/// A game's file: its name's word on the game and the memory, and where it is.
struct Found {
    id: String,
    memory: Memory,
    path: PathBuf,
}

/// Converts one of a Triforce game's files, or a folder of them. `None` for anything else.
pub(crate) fn convert(args: &Convert) -> Option<Fallible> {
    // A format or a system named outright is the caller's word on what the file is, and so are a 3DS's
    // flags.
    if args.archive.is_some()
        || args.extdata.is_some()
        || args.from.as_deref().and_then(Format::from_name).is_some()
        || args.system.as_deref().is_some_and(|system| system != triforce::SYSTEM)
    {
        return None;
    }
    if args.input.is_dir() {
        return match files_in(&args.input) {
            Ok((found, is_dolphins)) if !found.is_empty() || is_dolphins => Some(convert_folder(args, found)),
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        };
    }
    let (id, memory) = triforce::parse_name(args.input.file_name()?.to_str()?)?;
    Some(convert_file(args, id, memory))
}

fn convert_folder(args: &Convert, found: Vec<Found>) -> Fallible {
    let games: BTreeSet<&str> = found.iter().map(|file| file.id.as_str()).collect();
    let id = match games.into_iter().collect::<Vec<_>>().as_slice() {
        [] => return Err(format!("no Triforce game has saved in {} yet", shown(&args.input)).into()),
        [only] => (*only).to_owned(),
        several => {
            return Err(format!(
                "{} holds the files of {} games ({}), and a bundle holds one's; name a file of the game's, \
                 such as {}",
                shown(&args.input),
                several.len(),
                several.join(", "),
                triforce::file_name(several[0], Memory::Backup).unwrap_or_default()
            )
            .into());
        }
    };
    let place = args.role.as_deref().map(place_of).transpose()?;
    convert_places(args, id, found, place, &crate::bundle_beside(&args.input, "triforce"))
}

fn convert_file(args: &Convert, id: &str, memory: Memory) -> Fallible {
    let beside = args.input.with_extension(one_saves::EXTENSION);
    let named = Found { id: id.to_owned(), memory, path: args.input.clone() };
    let dir = match args.input.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    let mut found = files_in(dir)?.0;
    found.retain(|file| file.id == id && file.memory != memory);
    found.push(named);

    let role = args.role.as_deref().map(place_of).transpose()?;
    let place = memory.place();
    if place == Place::Cabinet {
        return convert_places(args, id.to_owned(), found, role, &beside);
    }
    // One card, and any other chip it has. Which reader it was in is Dolphin's word, or the caller's.
    found.retain(|file| file.memory.place() == place);
    if let Some(role) = role {
        for file in &mut found {
            file.memory = match (file.memory, role) {
                (Memory::IcCard { chip, .. }, Place::IcCard(player)) => Memory::IcCard { player, chip },
                (Memory::MagneticCard, Place::MagneticCard) => Memory::MagneticCard,
                _ => {
                    return Err(format!(
                        "{} is a card for the {}, and --role says {}",
                        shown(&args.input),
                        if place == Place::MagneticCard { "magnetic card reader" } else { "IC card reader" },
                        role.role()
                    )
                    .into());
                }
            };
        }
    }
    convert_places(args, id.to_owned(), found, None, &beside)
}

/// Converts a game's files, or with `only` those of one place.
fn convert_places(
    args: &Convert,
    id: String,
    mut found: Vec<Found>,
    only: Option<Place>,
    beside: &Path,
) -> Fallible {
    refuse_strays(args)?;
    if let Some(only) = only {
        found.retain(|file| file.memory.place() == only);
        if found.is_empty() {
            return Err(format!("{id} has no file here for {}", only.role()).into());
        }
    }
    let mut files = Vec::with_capacity(found.len());
    for file in found {
        // The one the caller named may be a link; one found beside it may not.
        let data = if file.path == args.input {
            std::fs::read(&file.path)?
        } else {
            crate::read_beside(&file.path, file.memory.capacity() as u64)?
                .ok_or_else(|| format!("{} went away while it was read", shown(&file.path)))?
        };
        files.push(File { memory: file.memory, data });
    }
    let save = TriforceSave { id, files };

    let profile = args.from.as_deref().and_then(one_saves_convert::profile);
    #[cfg(feature = "rom")]
    let game = crate::identify(args)?.game;
    #[cfg(not(feature = "rom"))]
    let game = None;
    let options = TriforceOptions {
        game,
        source: crate::source_of(args, profile.as_ref())?,
        description: args.description.clone(),
        bundled_at: None,
    };
    for place in save.blank_cards() {
        eprintln!(
            "note: the card in {} is the blank one Dolphin gives a player with none, and is left out",
            place.role()
        );
    }
    let bundle = triforce::read(&save, &options)?;
    let output = args.output.clone().unwrap_or_else(|| beside.to_path_buf());
    crate::write_converted_to(args, &output, &bundle, &format!("Triforce save, {}", save.id))
}

/// Refuses the flags that say something no Triforce save has.
fn refuse_strays(args: &Convert) -> Fallible {
    let stray = [
        (args.keep_export, "--keep-export"),
        (args.sd_files.is_some(), "--sd-files"),
        (args.rtc_file.is_some(), "--rtc-file"),
        (args.n64_save.is_some(), "--n64-save"),
        (args.n64_order.is_some(), "--n64-order"),
        (args.n64_game.is_some(), "--n64-game"),
    ];
    match stray.into_iter().find(|(given, _)| *given) {
        Some((_, flag)) => Err(format!("{flag} has nothing to say about a Triforce save").into()),
        None => Ok(()),
    }
}

fn place_of(role: &str) -> Result<Place, String> {
    Place::of_role(role).ok_or_else(|| {
        format!(
            "a Triforce keeps nothing in {role}; its places are internal, magnetic-card and an ic-card- for \
             each player"
        )
    })
}

/// The games' files directly in `dir`, by name, and whether Dolphin made the folder: it holds the media
/// board's settings, or it is a `Triforce` nothing has run in yet.
fn files_in(dir: &Path) -> Result<(Vec<Found>, bool), Box<dyn std::error::Error>> {
    let (mut found, mut is_dolphins, mut is_empty) = (Vec::new(), false, true);
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        is_empty = false;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if entry.file_type()?.is_dir() {
            continue;
        }
        is_dolphins |= name == BOARD_SETTINGS;
        if let Some((id, memory)) = triforce::parse_name(name) {
            found.push(Found { id: id.to_owned(), memory, path: entry.path() });
        }
    }
    is_dolphins |= is_empty && dir.file_name().is_some_and(|name| name == "Triforce");
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((found, is_dolphins))
}

/// Writes a Triforce save as the files Dolphin keeps, into a new folder or with `--force` into one
/// already there; or one that is a single file as the `.bin` `--output` names.
pub(crate) fn extract(args: &Extract, bundle: &Bundle) -> Fallible {
    if args.to.is_some()
        || args.core.is_some()
        || args.onto.is_some()
        || args.rtc_file.is_some()
        || args.n64.is_some()
    {
        return Err("a Triforce save is written back as the files Dolphin keeps, so --to, --core, --onto, \
                    --rtc-file and --n64 have nothing to say about one"
            .into());
    }
    let save = triforce::write(bundle)?;
    let output = args.output.clone().unwrap_or_else(|| args.input.with_extension(""));
    if output == args.input {
        return Err("the folder to write would be the bundle itself; pass --output".into());
    }
    // Every name is known before anything is written.
    let named = save
        .files
        .iter()
        .map(|file| {
            let name = triforce::file_name(&save.id, file.memory)
                .ok_or("this card has more chips than Dolphin has names for")?;
            Ok((name, &file.data))
        })
        .collect::<Result<Vec<_>, &str>>()?;
    if crate::extension_of(&output) == "bin" && !output.is_dir() {
        let [(_, data)] = named.as_slice() else {
            return Err(format!(
                "this save is {} files; name a folder with --output, such as Dolphin's Triforce",
                named.len()
            )
            .into());
        };
        crate::write_out(&output, data, args.force)?;
    } else {
        make_dir(&output, args.force)?;
        for (name, data) in &named {
            write_file(&output, std::slice::from_ref(name), data, args.force)?;
        }
    }
    println!(
        "{} -> {} (Triforce save, {}, {} file(s))",
        args.input.display(),
        output.display(),
        save.id,
        named.len()
    );
    Ok(())
}

fn shown(path: &Path) -> String {
    crate::printable(&path.display().to_string())
}
