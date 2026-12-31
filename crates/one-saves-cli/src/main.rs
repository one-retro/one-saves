//! The `1saves` command-line tool.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use one_saves::extension::{Civil, SHOWN_BYTES, SHOWN_CHARS};
use one_saves::{Archive, Bundle, Game, Name, Origin, Part, PartKind, Recorded, Source, TakenWith};
use one_saves_convert::{Format, Profile, card, detect, n64dd, raw};

mod folder;
mod gci;
mod n64;
mod nds;
mod state;
mod three_ds;
mod triforce;
mod wii;

/// Move retro saves and memory cards in and out of the Universal Saves Format.
#[derive(Parser)]
#[command(name = "1saves", version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Wrap a save, a memory card, a save state or a screenshot into a .1saves bundle.
    ///
    /// The input may be a .zip holding a card, or holding loose PlayStation saves, in which
    /// case a card is built to carry them. A RetroArch, mGBA or DuckStation state is recognised
    /// as one, and RetroArch's thumbnail beside it is taken along. A Saturn's internal memory
    /// takes the `.bcr` cart and `.smpc` clock Mednafen keeps beside it along, as one device.
    ///
    /// A `.gci`, one GameCube save on its own, makes a card holding that save.
    ///
    /// The input may be a folder too: a GameCube card as Dolphin keeps one, a `.gci` for each save,
    /// or the files of a Wii's or a 3DS's save. A Wii's `data.bin`, the export its menu writes to an SD
    /// card, is opened for the files in it.
    ///
    /// For a Triforce arcade game, name its `tribackup` in Dolphin's `Triforce` folder, and the cards
    /// beside it come along as one device; or a `tricard`, for one player's card.
    Convert(Box<Convert>),
    /// Write a bundle back out in the format it came from: a save, a card, an emulator's state
    /// file, or a screenshot's image.
    Extract(Extract),
    /// Make an empty, formatted memory card.
    ///
    /// Written as the card's own file, which is what an emulator or a flash cart loads and what
    /// `extract` writes for a card. Name the output .1saves for a bundle holding it instead.
    New(New),
    /// Show what a bundle is and what it holds.
    Inspect(FileArg),
    /// Check a bundle's structure and every part's digest.
    Verify(FileArg),
    /// Print a bundle's content hash, which is the hash of its file.
    Hash(FileArg),
    /// List the emulator profiles `--from` accepts.
    Profiles,
}

#[derive(Args)]
struct FileArg {
    /// The bundle to read.
    file: PathBuf,
}

// Each is a flag of its own, and what clap reads flags into is a struct of them.
#[allow(clippy::struct_excessive_bools)]
#[derive(Args)]
struct Convert {
    /// The save or card to read, or the folder an emulator or a save manager keeps it as.
    input: PathBuf,
    /// Where to write the bundle. Defaults to the input with a .1saves extension.
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// The app, core or device the save came from, or the input format.
    #[arg(long, value_name = "NAME")]
    from: Option<String>,
    /// The system these bytes are a save for, as a registry slug.
    #[arg(long, value_name = "SLUG", value_parser = listed_system)]
    system: Option<String>,
    /// The socket they came out of, as a registry slug. Absent means `primary`.
    #[arg(long, value_name = "SLUG", value_parser = listed_role)]
    role: Option<String>,
    /// The version of the app `--from` names, recorded as `source.app_version`.
    #[arg(long, value_name = "VERSION")]
    app_version: Option<String>,
    /// The emulator core the app ran, for an app such as RetroArch that runs many.
    ///
    /// A RetroArch state needs it, since only that core loads the state and the file does not say
    /// which it was. Where RetroArch sorted its states into a folder per core, the folder says.
    ///
    /// A listed core is written as its registry slug, so `mGBA` and `mgba` both write `mgba`. One
    /// the registry does not list has to be given as its owner's reverse-DNS name.
    #[arg(long, value_name = "NAME")]
    core: Option<String>,
    /// The version of the core, recorded as `source.core_version`.
    #[arg(long, value_name = "VERSION")]
    core_version: Option<String>,
    /// The operating system or firmware the app ran on, such as `muos` or `windows`.
    ///
    /// Name the most specific one: a handheld running KNULLI is `knulli`, not `linux`.
    #[arg(long, value_name = "NAME")]
    platform: Option<String>,
    /// The version of the platform, recorded as `source.platform_version`.
    #[arg(long, value_name = "VERSION")]
    platform_version: Option<String>,
    /// A human-readable note about this bundle.
    #[arg(long)]
    description: Option<String>,
    /// The game's ROM, read for its header fields and hashed for `rom_hashes`. Its header also
    /// says which clock chip the cartridge has, which is what reads a MiSTer HuC-3's clock.
    #[cfg(feature = "rom")]
    #[arg(long, value_name = "FILE")]
    rom: Option<PathBuf>,
    /// A No-Intro, Redump or TOSEC DAT to resolve the ROM's digest into a canonical name.
    #[cfg(feature = "dat")]
    #[arg(long, value_name = "FILE")]
    dat: Option<PathBuf>,
    /// A sidecar clock file written beside the save, such as Gambatte's or mincer_ray's `.rtc`.
    ///
    /// Found automatically next to the input when it is named after it; pass this to point
    /// somewhere else, or to supply one that has been moved away from its save.
    #[arg(long, value_name = "FILE")]
    rtc_file: Option<PathBuf>,
    /// The moment to read the sidecar clock at, in epoch seconds. Defaults to now.
    ///
    /// Gambatte's sidecar stores the instant the clock counts *from*, not what it reads. Its
    /// cartridge clock follows the host's, so the counters at any moment are the time since then,
    /// and the bundle carries them as they stand at this moment, with this moment as the anchor.
    ///
    /// The origin round-trips whatever this is; only the reading moves with it. mincer_ray's
    /// sidecar records its own instant, and takes none.
    #[arg(long, value_name = "EPOCH")]
    rtc_captured_at: Option<i64>,
    /// For an N64 cartridge save, the chip the cartridge has: eeprom-4k, eeprom-16k, sram-256k,
    /// sram-768k or flash-1m.
    ///
    /// Neither a file's bytes nor its length always say, and the chip is what a restore writes.
    /// `--rom` settles it for a homebrew ROM, whose header names it.
    #[arg(long, value_name = "CHIP")]
    n64_save: Option<String>,
    /// For an N64 SRAM or FlashRAM save, the order the file keeps the chip's words in: `console`,
    /// as an EverDrive writes it, or `swapped`, as mupen64plus, Project64 and the MiSTer core do.
    ///
    /// `--from everdrive`, `--from mupen64plus` and `--from mister` say the same, so this is for a
    /// file that came from somewhere else.
    #[arg(long, value_name = "ORDER")]
    n64_order: Option<String>,
    /// For a file holding Controller Paks, keep only this game's notes beside its cartridge, by the
    /// four-character code its ROM header and its notes carry, such as `NKTE`, or the serial its
    /// saves name, `NUS-NKTE`.
    ///
    /// The file may be a libretro `.srm`, mupen64plus's `.mpk` of four paks, or one pak alone,
    /// whose notes go back to the port `--role` names: `controller-pak-1` unless told otherwise.
    /// Without it the paks are kept whole, other games' notes and all.
    #[arg(long, value_name = "CODE")]
    n64_game: Option<String>,
    /// For a DS save, the game it is for, by the four-character code its card's header carries,
    /// such as `AMCE`, or a serial such as `NTR-AMCE-USA`. Its card's save chip is looked up from it.
    ///
    /// A DS save names no chip, and some files do not say how long it is: SkyEmu pads every save
    /// to 8 MiB, and an Action Replay file is often 256 KiB whatever the chip. `--rom` says the same
    /// from the ROM's header.
    #[cfg(feature = "rom")]
    #[arg(long, value_name = "CODE")]
    nds_game: Option<String>,
    /// For a screenshot, or a state's, the ratio it shows at, width over height: `4:3`, or `256x224`
    /// for a picture whose pixels are square, which comes to 8:7.
    ///
    /// Without it, a picture at its system's own frame size takes that system's ratio, such as 3:2
    /// for a Game Boy Advance's 240 by 160, and any other has none. The image is never resampled.
    #[arg(long, value_name = "RATIO")]
    aspect: Option<one_saves::Aspect>,
    /// For a DeSmuME state, read the game's in-game save out of it as a save, rather than the state.
    ///
    /// The state holds the card's save memory inside the core's data, as it stood when the state
    /// was taken.
    #[cfg(feature = "states")]
    #[arg(long)]
    in_game_save: bool,
    /// For a producer that stamps its clock in local time, as every MiSTer core does, how far that
    /// time runs ahead of UTC: `-08:00` for Pacific, `+09:00` for Japan, or seconds.
    ///
    /// MiSTer hands its cores the zone's standard time counted as though it were UTC, summer and
    /// winter alike, so this is the zone's standard offset. The bundle records it, and a clock then
    /// moves to an emulator that stamps UTC at the right hour rather than off by the zone.
    #[arg(long, value_name = "OFFSET", allow_hyphen_values = true, value_parser = utc_offset)]
    utc_offset: Option<i32>,
    /// Keep an appended real-time-clock footer inside the save rather than splitting it out.
    ///
    /// Splitting is the default because the footer carries a live timestamp, so leaving it inline
    /// gives the save a content hash that changes every time the clock does.
    #[arg(long)]
    keep_rtc_inline: bool,
    /// For a folder of a 3DS save's files, which archive it holds: `savedata`, the game's save
    /// archive, or `extdata`.
    ///
    /// Without it, the folders above say: JKSM's `Saves` and `ExtData`, Checkpoint's `saves` and
    /// `extdata`, an emulator's `title` and `extdata`.
    #[arg(long, value_name = "ARCHIVE")]
    archive: Option<three_ds::ArchiveArg>,
    /// For a folder of a 3DS game's save archive, the folder of its extdata, carried beside it in
    /// one bundle.
    #[arg(long, value_name = "DIR")]
    extdata: Option<PathBuf>,
    /// For a Wii's `data.bin`, carry the export whole rather than the files in it.
    ///
    /// The files are what an emulator loads, and what stays the same from one export to the next. But
    /// signing an export takes a console's key, so one that has to go back through a Wii's own menu
    /// is kept as it came.
    #[arg(long)]
    keep_export: bool,
    /// For a Wii save, a folder of the files its game keeps on the SD card for itself, such as
    /// `private/wii/app/RSBE`, carried beside the save in one bundle.
    #[arg(long, value_name = "DIR")]
    sd_files: Option<PathBuf>,
    /// Overwrite the output if it exists.
    #[arg(long)]
    force: bool,
}

#[derive(Args)]
struct Extract {
    /// The bundle to read.
    input: PathBuf,
    /// Where to write the result.
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// The format to write, or the app or core that will read it. Defaults to the file the bundle
    /// came from.
    ///
    /// For a cartridge save, an app or a core lays its clock out the way that reader keeps one:
    /// `--to retroarch --core mgba` writes the save memory and a `.rtc` beside it, `--to mgba` the
    /// mGBA app's `.sav` with the clock on the end, `--to mister` the MiSTer core's for the save's
    /// system. A name that is both an app and a core, as `mgba` is, means the app. An app that runs
    /// several cores for the system needs `--core` only where they would write the save
    /// differently.
    ///
    /// For a GameCube card, `gci` writes the folder Dolphin keeps one as, a file for each save, into
    /// a new folder or with `--force` into one already there. With `--output` naming a `.gci`, it
    /// writes the card's one save as that file. Anything else writes a `.raw`.
    ///
    /// For a state, the emulator to rebuild its file for: retroarch, mgba or duckstation. A state
    /// loads only into the core that took it, so it is refused for an emulator that does not run
    /// that core.
    #[arg(long, value_name = "NAME")]
    to: Option<String>,
    /// With `--to` naming an app that runs many cores, such as RetroArch, the one that will read
    /// the save.
    #[arg(long, value_name = "NAME")]
    core: Option<String>,
    /// Extract one part's payload by id, rather than the whole thing.
    #[arg(long, value_name = "ID")]
    part: Option<u64>,
    /// For an N64 save, the emulator or cartridge to write it out for, which decides the files and
    /// their names.
    #[arg(long, value_name = "TARGET")]
    n64: Option<n64::Target>,
    /// For an N64 save, the file to write it onto: a `.srm` for RetroArch, an `.mpk` otherwise.
    /// For a Controller Pak, the pak's own file. For a 64DD disk's save, the disk's image, which
    /// comes out as a copy holding the save, as an emulator that keeps the disk whole keeps it.
    ///
    /// What the bundle says nothing about is kept from it, so one game's notes go onto a pak without
    /// taking the others off, and a pak keeps the ID block a console knows it by.
    #[arg(long, value_name = "FILE")]
    onto: Option<PathBuf>,
    /// Write the clock to this file beside the save instead of appending it.
    ///
    /// With `--to`, where the reader keeps its clock in a file, the name to give that file, which is
    /// otherwise the save's with a `.rtc` extension. Without it, the file the bundle's producer
    /// keeps, or for one that appends, Gambatte's under libretro for a Game Boy clock and
    /// mincer_ray's for a GBA one.
    #[arg(long, value_name = "FILE")]
    rtc_file: Option<PathBuf>,
    /// For a reader that stamps its clock in local time, as a MiSTer does, how far that time runs
    /// ahead of UTC: `-08:00` for Pacific, or seconds. The clock's anchor is moved onto that scale.
    ///
    /// Without it, a MiSTer is taken to run on the scale the bundle records, which is right for a
    /// save going back to the MiSTer it came from.
    #[arg(long, value_name = "OFFSET", allow_hyphen_values = true, value_parser = utc_offset)]
    utc_offset: Option<i32>,
    /// The game's ROM, whose header says what the cartridge keeps its saves in: SRAM or an EEPROM
    /// on a Mega Drive, the chip on a GBA. Laying a Mega Drive save out for Genesis Plus GX or
    /// PicoDrive needs it for an EEPROM larger than 256 bytes.
    #[cfg(feature = "rom")]
    #[arg(long, value_name = "FILE")]
    rom: Option<PathBuf>,
    /// Overwrite the output if it exists.
    #[arg(long)]
    force: bool,
}

/// Reads a UTC offset: `+09:00`, `-08:00`, `-0800`, or a number of seconds, within the span real
/// zones occupy.
fn utc_offset(text: &str) -> Result<i32, String> {
    let seconds = if let Ok(seconds) = text.parse::<i64>() {
        seconds
    } else {
        let (sign, rest) = match text.split_at_checked(1) {
            Some(("+", rest)) => (1, rest),
            Some(("-", rest)) => (-1, rest),
            _ => return Err(format!("{text:?} is not an offset such as -08:00, +09:00 or -28800")),
        };
        let digits: String = rest.chars().filter(|c| *c != ':').collect();
        let (hours, minutes) = match digits.len() {
            2 => (digits.as_str(), "0"),
            4 if digits.is_ascii() => digits.split_at(2),
            _ => return Err(format!("{text:?} is not an offset such as -08:00, +09:00 or -28800")),
        };
        let parse = |part: &str| part.parse::<i64>().map_err(|_| format!("{text:?} is not an offset"));
        let (hours, minutes) = (parse(hours)?, parse(minutes)?);
        if minutes >= 60 {
            return Err(format!("{text:?} has {minutes} minutes"));
        }
        sign * (hours * 3600 + minutes * 60)
    };
    if !one_saves::Source::UTC_OFFSETS.contains(&seconds) {
        return Err(format!("{text:?} is outside -12:00 to +14:00, where every zone is"));
    }
    i32::try_from(seconds).map_err(|e| e.to_string())
}

#[derive(Args)]
struct New {
    /// The kind of card: ps1, ps2, gc, n64, vmu, saturn or neogeo.
    kind: String,
    /// Where to write it.
    output: PathBuf,
    /// How big a card, for a kind that comes in more than one size. Defaults to the kind's
    /// standard one.
    ///
    /// PS2: 8M, Sony's own, or 16M, 32M or 64M. GameCube: 59, 123, 251, 507, 1019 or 2043 blocks,
    /// 251 unless told. Saturn: 32K, the console's own memory, or a 512K, 1M, 2M or 4M cart. Neo
    /// Geo: 2K, SNK's own, up to 16K in steps of 2K.
    #[arg(long)]
    size: Option<String>,
    /// For a GameCube card, format it as a Japanese console does: for Shift-JIS names.
    ///
    /// A game compares a card's character set with the console's and offers to format a card
    /// that disagrees, so a card for a Japanese console needs this and any other refuses it.
    #[arg(long)]
    shift_jis: bool,
    /// How the card sits in its file, where an emulator wraps it: `wide` for a Saturn volume as
    /// Yabause keeps it, `mister` for a Neo Geo card as the MiSTer core's save. Defaults to
    /// `bare`, the card and nothing else.
    #[arg(long)]
    layout: Option<String>,
    /// Overwrite the output if it exists.
    #[arg(long)]
    force: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprint!("{}", report(&*error));
            ExitCode::FAILURE
        }
    }
}

/// What a failure prints: the error, then every error beneath it.
///
/// Errors nest — a bad part inside a nested bundle inside a card — and the chain is where the
/// actual fault usually is. Each is escaped like any other text out of the file, since an error
/// can quote some: a content type, an encoding, a member's name in an archive.
fn report(error: &dyn std::error::Error) -> String {
    let mut out = format!("1saves: {}\n", printable(&error.to_string()));
    let mut source = error.source();
    while let Some(inner) = source {
        let _ = writeln!(out, "  caused by: {}", printable(&inner.to_string()));
        source = inner.source();
    }
    out
}

type Fallible = Result<(), Box<dyn std::error::Error>>;

fn run(cli: Cli) -> Fallible {
    match cli.command {
        // A folder is a GameCube card Dolphin keeps as one, or a Triforce's, a Wii's or a 3DS's save.
        // A `.gci` is a save out of the first, a `data.bin` a Wii's export, a Triforce's file is known
        // by its name, and `--system` names a 3DS card's memory. Each goes its own way.
        Command::Convert(args) => triforce::convert(&args)
            .or_else(|| wii::convert(&args))
            .or_else(|| gci::convert(&args))
            .or_else(|| three_ds::convert(&args))
            .unwrap_or_else(|| convert(*args)),
        Command::Extract(args) => extract(args),
        Command::New(args) => new_card(&args),
        Command::Inspect(args) => inspect(&args.file),
        Command::Verify(args) => verify(&args.file),
        Command::Hash(args) => hash(&args.file),
        Command::Profiles => {
            profiles();
            Ok(())
        }
    }
}

fn extension_of(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase()
}

/// Writes `bytes` to `path`, refusing to clobber an existing file unless told to.
///
/// Neither way writes through a link already at `path`. An output lands beside its input unless
/// the caller says otherwise, and an input that came out of an archive can have a link beside it,
/// named for the output and pointing anywhere the user can write: following it would put bytes the
/// file chose wherever the file's author liked. Without `force`, the file is created only where
/// nothing is — a dangling link counts as something. With it, the bytes go to a new file beside
/// `path` that is then renamed over it, and a rename replaces a link rather than following it.
fn write_out(path: &Path, bytes: &[u8], force: bool) -> Fallible {
    if !force {
        return create_new(path, bytes).map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => format!(
                "{} already exists; pass --force to overwrite",
                printable(&path.display().to_string())
            )
            .into(),
            _ => e.into(),
        });
    }

    let name = path.file_name().ok_or_else(|| format!("{} names no file", path.display()))?;
    let mut temporary = std::ffi::OsString::from(".");
    temporary.push(name);
    temporary.push(format!(".{}.1saves-partial", std::process::id()));
    let temporary = path.with_file_name(temporary);
    create_new(&temporary, bytes)?;
    std::fs::rename(&temporary, path).map_err(|e| {
        let _ = std::fs::remove_file(&temporary);
        e.into()
    })
}

/// Creates `path` with `bytes` in it, failing if anything at all is there, a link included.
///
/// `create_new` is `O_CREAT | O_EXCL`, which refuses an existing path without following it. A
/// write that fails partway takes the file it made with it, rather than leaving half of one.
fn create_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes).and_then(|()| file.sync_all()).inspect_err(|_| {
        let _ = std::fs::remove_file(path);
    })
}

/// `<folder>.1saves` beside a folder, or `<unnamed>.1saves` for one whose path ends in no name, as
/// `.` does. Not `with_extension`, which would cut a name such as `Fantasy Life (v1.1)` at its dot.
fn bundle_beside(dir: &Path, unnamed: &str) -> PathBuf {
    let mut name = dir.file_name().map_or_else(|| unnamed.into(), std::ffi::OsStr::to_os_string);
    name.push(".");
    name.push(one_saves::EXTENSION);
    dir.with_file_name(name)
}

/// Makes a folder to write into. One already there is an error without `force`, and one that is a
/// link always is, since it would carry what is written under it somewhere else.
fn make_dir(dir: &Path, force: bool) -> Fallible {
    match std::fs::create_dir(dir) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            let metadata = std::fs::symlink_metadata(dir)?;
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(format!(
                    "{} is in the way, and is not a folder",
                    printable(&dir.display().to_string())
                )
                .into());
            }
            if force {
                Ok(())
            } else {
                Err(format!(
                    "{} already exists; pass --force to write into it",
                    printable(&dir.display().to_string())
                )
                .into())
            }
        }
        Err(error) => Err(error.into()),
    }
}

/// A file found beside the input rather than named on the command line, or `None` when there is
/// none.
///
/// The user named the input and not this, so it is held to more than `fs::read` would. It has to
/// be a regular file in its own right and not a link, because a link is how a directory someone
/// else put together reaches a file of the user's they never meant to carry off in a bundle they
/// share; a FIFO would be waited on forever. And it has to be no longer than `limit`, so nothing
/// under the expected name is read without end. Turned down, the error says why.
///
/// It is opened first and judged by the handle, not looked at by name and then opened: between
/// the look and the open, whoever put the directory together could put something else there.
fn read_beside(path: &Path, limit: u64) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read as _;
    let shown = || printable(&path.display().to_string());
    let file = match open_beside(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) if is_a_link_refused(&e) => return Err(format!("{} is not a regular file", shown())),
        Err(e) => return Err(format!("{} cannot be read: {e}", shown())),
    };
    let metadata = file.metadata().map_err(|e| format!("{} cannot be read: {e}", shown()))?;
    if !metadata.file_type().is_file() {
        return Err(format!("{} is not a regular file", shown()));
    }
    if metadata.len() > limit {
        return Err(format!("{} is {} bytes, more than the {limit} it could be", shown(), metadata.len()));
    }

    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).map_err(|e| format!("{} cannot be read: {e}", shown()))?;
    if bytes.len() as u64 > limit {
        return Err(format!("{} grew past the {limit} bytes it could be while it was read", shown()));
    }
    Ok(Some(bytes))
}

/// Opens a file found beside the input for [`read_beside`] to judge, without following a link at
/// its name or waiting on a FIFO.
///
/// `O_NOFOLLOW` refuses a link outright, with `ELOOP`, and `O_NONBLOCK` opens a FIFO at once rather
/// than waiting for a writer to turn up. Neither changes how a regular file reads.
#[cfg(unix)]
fn open_beside(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt as _;
    std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)
}

/// Opens a file found beside the input for [`read_beside`] to judge, without following a link at
/// its name.
///
/// `FILE_FLAG_OPEN_REPARSE_POINT` opens a link as itself, whose handle then reads as no regular
/// file, and `FILE_FLAG_BACKUP_SEMANTICS` lets a directory open at all, to be turned down the same
/// way rather than with an access error.
#[cfg(windows)]
fn open_beside(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt as _;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(not(any(unix, windows)))]
fn open_beside(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::File::open(path)
}

/// Whether opening failed because `O_NOFOLLOW` found a link, which is a refusal and not a fault.
#[cfg(unix)]
fn is_a_link_refused(error: &std::io::Error) -> bool {
    error.raw_os_error() == Some(libc::ELOOP)
}

/// Whether opening failed because it found a link. Never, where a link opens as itself.
#[cfg(not(unix))]
fn is_a_link_refused(_: &std::io::Error) -> bool {
    false
}

/// The bytes to convert and the extension to detect them by, with any archive taken off first.
///
/// A card shared as an archive is read out of it rather than through a temporary directory. An
/// archive of loose saves comes back as a card built to carry them, which is a card that never
/// existed before now — so it is said out loud rather than passed off as what was read.
#[cfg(feature = "archive")]
fn unwrap_archive(
    input: &std::path::Path,
    bytes: Vec<u8>,
) -> Result<(Vec<u8>, String), Box<dyn std::error::Error>> {
    if !one_saves_convert::archive::is_archive(&bytes) {
        return Ok((bytes, extension_of(input)));
    }
    let unpacked = one_saves_convert::archive::unpack(&bytes)?;
    if unpacked.assembled {
        // `source` lists the members' names, which are the archive's to choose.
        eprintln!("{}: built a card from {}", input.display(), printable(&unpacked.source));
    }
    Ok((unpacked.bytes, unpacked.extension))
}

/// The clock kept beside a save, and the instant it was read at when the file needs one.
///
/// A clock in its own file has to be found, since the save does not mention it. Gambatte's records
/// an origin rather than a reading, so an instant is what turns one into the other; every other
/// producer's records the instant itself, and has none here.
type Sidecar = (std::path::PathBuf, Vec<u8>, Option<i64>);

/// The longest a clock kept in a file of its own could be, with room to spare: the longest any
/// producer writes is MiSTer's, at 512 bytes.
const MAX_SIDECAR_CLOCK: u64 = 64 << 10;

/// The clock beside the save, and the instant to read it at when it holds an origin: as the
/// producer `source` names keeps it, or by its length where nobody said.
fn sidecar_clock(
    args: &Convert,
    source: Option<&Source>,
) -> Result<Option<Sidecar>, Box<dyn std::error::Error>> {
    // A clock named on the command line is read as given. One found beside the input is read only
    // as a file, since the user never named it.
    let found = if let Some(path) = &args.rtc_file {
        Some((path.clone(), std::fs::read(path)?))
    } else {
        let beside = args.input.with_extension("rtc");
        read_beside(&beside, MAX_SIDECAR_CLOCK)
            .map_err(|why| format!("{why}, so it is not read as the save's clock; name it with --rtc-file"))?
            .map(|bytes| (beside, bytes))
    };
    let Some((path, bytes)) = found else {
        // VisualBoyAdvance-M appends a HuC-3's origin rather than keeping it beside the save.
        let footer_origin =
            one_saves_convert::rtc::huc3_layout_of(source) == Some(one_saves_convert::rtc::Huc3Layout::Vbam);
        if args.rtc_captured_at.is_some() && !footer_origin {
            return Err("--rtc-captured-at was given, but there is no sidecar clock to apply it to".into());
        }
        return Ok(None);
    };

    let record = one_saves_convert::rtc::sidecar_record_of(source);
    if !one_saves_convert::rtc::sidecar_takes_instant(record, bytes.len()) {
        if args.rtc_captured_at.is_some() {
            return Err(format!(
                "--rtc-captured-at was given, but {} records its own instant",
                path.display()
            )
            .into());
        }
        return Ok(Some((path, bytes, None)));
    }
    // The counters are taken as they stand when they are read, which is now. The file's
    // modification time would be a guess at an earlier moment, and one that copying, unzipping or
    // checking out resets.
    let captured_at = if let Some(stated) = args.rtc_captured_at {
        stated
    } else {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| format!("the system clock is before 1970: {e}"))?
            .as_secs();
        i64::try_from(now)?
    };
    Ok(Some((path, bytes, Some(captured_at))))
}

fn convert(args: Convert) -> Fallible {
    #[cfg(feature = "archive")]
    let (bytes, extension) = unwrap_archive(&args.input, std::fs::read(&args.input)?)?;
    // Without `archive`, a file is only ever itself.
    #[cfg(not(feature = "archive"))]
    let (bytes, extension) = (std::fs::read(&args.input)?, extension_of(&args.input));

    // `--from` names either a producer (mgba, duckstation) or a format (ps1, raw). A producer
    // says who wrote the bytes; the format is still detected from the bytes themselves.
    // A save state or an image is its own thing, and looks like a save to the detection below: a
    // DuckStation state is a `.sav`, and an mGBA one a PNG.
    if let Some(kind) = state::kind_of(&args.input, &bytes) {
        return state::convert(&args, kind, &bytes);
    }
    nds::refuse_in_game_save(&args)?;
    state::refuse_aspect(&args)?;

    let profile = args.from.as_deref().and_then(one_saves_convert::profile);
    let format = match args.from.as_deref().and_then(Format::from_name) {
        Some(format) => format,
        None if nds::is_flat(&args, &bytes, &extension) => Format::Raw,
        None => detect::detect(&bytes, &extension)?,
    };

    if format == Format::Bundle {
        return Err("this file is already a bundle".into());
    }

    #[cfg(feature = "rom")]
    let Identified { mut game, system: rom_system, clock: rom_clock, n64_save: rom_n64_save, memory } =
        identify(&args)?;
    // Without `rom` there is no `--rom` to read, so there is nothing a ROM could have said.
    #[cfg(not(feature = "rom"))]
    let Identified { mut game, system: rom_system, clock: rom_clock, n64_save: rom_n64_save, memory } =
        Identified::default();

    let source = source_of(&args, profile.as_ref())?;
    let system = system_of(&args, rom_system, profile.as_ref(), source.as_ref(), &extension, bytes.len());
    if nds::is_nds(system.as_deref(), &bytes) {
        return nds::convert_and_write(&args, &bytes, source, game.clone(), memory);
    }
    let sidecar = sidecar_clock(&args, source.as_ref())?;
    let sidecar_path = sidecar.as_ref().map(|(path, _, at)| (path.clone(), at.is_some()));
    // A sidecar that records its own instant ignores the one passed beside it.
    let sidecar = sidecar.map(|(_, bytes, at)| (bytes, at.unwrap_or_default()));

    let mut label = format.label().to_owned();
    let mut bundle = if n64::is_n64(system.as_deref(), &extension, &bytes) {
        let (bundle, read_as) = n64::convert(&args, &bytes, &extension, source, game.clone(), rom_n64_save)?;
        label = read_as;
        bundle
    } else if format == Format::Raw {
        let options = raw::RawOptions {
            // Ahead of `system`, which moves: a producer no registry lists, a cartridge reader,
            // has its layout on its profile.
            layout: profile.as_ref().and_then(|profile| profile.layout_in(system.as_deref()?)),
            system,
            role: args.role.clone(),
            source,
            game: game.clone(),
            description: args.description.clone(),
            split_rtc: !args.keep_rtc_inline,
            rtc_sidecar: sidecar,
            clock_chip: rom_clock.map(ToOwned::to_owned),
            captured_at: args.rtc_captured_at,
            memory,
            ..raw::RawOptions::default()
        };
        read_flat(&args.input, &bytes, options)?
    } else {
        read_card(&args, format, &bytes, &extension, system.as_deref(), source)?
    };
    // On a card, a header `game` would claim the whole card is that game, which is only true when
    // every save on it is. Naming one is the caller's doing, so it is honoured rather than guessed.
    if bundle.header.card.is_some()
        && let Some(game) = game.take()
    {
        bundle.header.game = Some(game);
    }
    // One game's notes come out of whatever held them, a whole console's paks or a lone pak read
    // as a card. The pak is cut after it is named, so a save cut out of one is named by the ROM.
    if let Some(code) = args.n64_game.as_deref() {
        (bundle, label) = n64::cut(&bundle, &label, code)?;
    }
    if let Some(description) = args.description {
        bundle.header.description = Some(description);
    }

    let output = args.output.unwrap_or_else(|| args.input.with_extension(one_saves::EXTENSION));
    let encoded = bundle.to_vec()?;
    write_out(&output, &encoded, args.force)?;

    report_clock(sidecar_path.as_ref(), args.rtc_captured_at.is_some(), &bundle);
    if has_clock(&bundle) && one_saves_convert::rtc::scale_of(&bundle).is_none() {
        println!(
            "note: this clock was stamped in the MiSTer's local time, and nothing said how far that is from"
        );
        println!(
            "      UTC; pass --utc-offset (-08:00 for Pacific) so it reaches other emulators at the right hour"
        );
    }

    // A backup RAM is a flat save to this build, but saying "flat cartridge save" about one would
    // be wrong twice over: the internal RAM is not a cartridge, and the cart is not a game. What
    // the bundle says settles it rather than the bytes, so a volume the caller filed under another
    // system with `--system` is described as what was written and not as what it looks like.
    let backup_ram = raw::is_segacd_bram(&bytes)
        && bundle.header.system.as_ref().is_some_and(|system| system.as_str() == "sega-cd");

    // A console with two sockets is the case an absent role gets wrong: it means `primary`, which
    // says this is the only place a save could have come from, and on a Sega CD it is not.
    if args.role.is_none() && backup_ram {
        eprintln!("note: a Sega CD carries internal backup RAM and a Backup RAM Cart at once; pass");
        eprintln!("      --role internal or --role ram-cart to say which socket this came out of");
    }

    println!(
        "{} -> {} ({}, {}, {} bytes)",
        args.input.display(),
        output.display(),
        match () {
            () if backup_ram => "Sega CD backup RAM",
            () if n64dd::is_disk_save(&bundle) => "64DD disk save",
            () if n64dd::is_drive(&bundle) => "64DD disk save and the drive's clock",
            () => label.as_str(),
        },
        parts_of(&bundle),
        encoded.len()
    );
    Ok(())
}

/// How many of what a bundle holds, for the line `convert` prints. A device's parts are components
/// rather than saves: a cabinet's RAM and what is in its slot.
fn parts_of(bundle: &Bundle) -> String {
    let saves = bundle.parts.iter().filter(|p| p.kind == PartKind::Bundle).count();
    if *bundle.shape() == one_saves::Shape::Device {
        format!("{} component(s)", bundle.parts.len())
    } else if saves > 0 {
        format!("{saves} save(s)")
    } else {
        format!("{} part(s)", bundle.parts.len())
    }
}

/// Writes a bundle `convert` made where the input says, and says what it was read as.
fn write_converted(args: &Convert, bundle: &Bundle, label: &str) -> Fallible {
    let output = args.output.clone().unwrap_or_else(|| args.input.with_extension(one_saves::EXTENSION));
    write_converted_to(args, &output, bundle, label)
}

/// The same, for an input whose bundle is not named by swapping its extension.
fn write_converted_to(args: &Convert, output: &Path, bundle: &Bundle, label: &str) -> Fallible {
    let encoded = bundle.to_vec()?;
    write_out(output, &encoded, args.force)?;
    println!(
        "{} -> {} ({label}, {}, {} bytes)",
        args.input.display(),
        output.display(),
        parts_of(bundle),
        encoded.len()
    );
    Ok(())
}

/// A flat save; or a 64DD disk's, from its RAM area or a whole copy of the disk, with the drive's
/// clock when ares keeps one beside it, under the name it gives the file in a saves folder.
fn read_flat(
    input: &Path,
    bytes: &[u8],
    mut options: raw::RawOptions,
) -> Result<Bundle, Box<dyn std::error::Error>> {
    if !n64dd::is_image(bytes) && options.system.as_deref() != Some(n64dd::SYSTEM) {
        return Ok(raw::wrap(bytes, &options)?);
    }
    if options.rtc_sidecar.is_none() {
        let beside = input.with_file_name(one_saves_convert::console_clock::ARES_N64DD_RTC);
        if let Some(clock) = read_beside(&beside, MAX_SIDECAR_CLOCK)? {
            println!("read {} beside it", beside.display());
            options.rtc_sidecar = Some((clock, 0));
        }
    }
    Ok(n64dd::read(bytes, &options)?)
}

/// A card, read as the caller described it; or for a Saturn's internal memory with an emulator's
/// files beside it, the device they make.
fn read_card(
    args: &Convert,
    format: Format,
    bytes: &[u8],
    extension: &str,
    system: Option<&str>,
    source: Option<Source>,
) -> Result<Bundle, Box<dyn std::error::Error>> {
    let options = card::CardOptions {
        role: args.role.as_deref().map(|role| slug_flag("--role", role)).transpose()?,
        // A format names its own system, except a Neo Geo card's, which can be a Neo Geo CD's.
        system: system.map(|system| slug_flag("--system", system)).transpose()?,
        source,
    };
    match saturn_device(args, format, bytes, extension, &options)? {
        Some(device) => Ok(device),
        None => Ok(card::read(format, bytes, &options)?),
    }
}

/// The longest a Saturn cart's file beside the internal memory could be: the largest volume, which
/// gzipped is shorter still, with room to spare.
#[cfg(feature = "saturn")]
const MAX_SATURN_CART: u64 = 8 << 20;

/// The longest an SMPC's file could be, with room to spare: Mednafen's is twelve bytes.
#[cfg(feature = "saturn")]
const MAX_SMPC: u64 = 64 << 10;

/// A Saturn's internal memory with the files Mednafen or Beetle Saturn keeps beside it, as the
/// device they make: the cart's volume and the SMPC, found under the internal memory's name.
///
/// `None` when the input is not the internal memory itself, read straight off the disk, or when
/// nothing is beside it. A cart's volume named on its own stays the card it is.
#[cfg(feature = "saturn")]
fn saturn_device(
    args: &Convert,
    format: Format,
    bytes: &[u8],
    extension: &str,
    options: &card::CardOptions,
) -> Result<Option<Bundle>, Box<dyn std::error::Error>> {
    use one_saves_convert::card::saturn;
    // What came out of an archive has nothing beside it here, whatever is beside the archive.
    if format != Format::SaturnBup || extension != extension_of(&args.input) || !saturn::is_internal(bytes) {
        return Ok(None);
    }
    let beside = |extension: &str, limit: u64| -> Result<Option<(PathBuf, Vec<u8>)>, String> {
        let path = args.input.with_extension(extension);
        Ok(read_beside(&path, limit)?.map(|bytes| (path, bytes)))
    };
    let cart = beside(saturn::CART_EXTENSION, MAX_SATURN_CART)?;
    let smpc = beside(saturn::SMPC_EXTENSION, MAX_SMPC)?;
    if cart.is_none() && smpc.is_none() {
        return Ok(None);
    }
    for (path, _) in cart.iter().chain(&smpc) {
        println!("read {} beside it", path.display());
    }
    let files = saturn::DeviceFiles {
        internal: bytes.to_vec(),
        cart: cart.map(|(_, bytes)| bytes),
        smpc: smpc.map(|(_, bytes)| bytes),
    };
    Ok(Some(saturn::read_device(&files, options)?))
}

/// Without `saturn`, a Saturn volume is refused before anything would look beside it.
#[cfg(not(feature = "saturn"))]
#[allow(clippy::unnecessary_wraps)]
fn saturn_device(
    _: &Convert,
    _: Format,
    _: &[u8],
    _: &str,
    _: &card::CardOptions,
) -> Result<Option<Bundle>, Box<dyn std::error::Error>> {
    Ok(None)
}

/// What is written as something other than one file in a format: a Saturn's internal memory, its
/// cart and its clock, which an emulator keeps as three, and a 64DD disk's save written into a
/// copy of the disk. `None` for everything else.
fn extract_apart(args: &Extract, bundle: &Bundle) -> Option<Fallible> {
    #[cfg(feature = "saturn")]
    if one_saves_convert::card::saturn::is_device(bundle)
        && args.to.as_deref().is_none_or(|to| Format::from_name(to) == Some(Format::SaturnBup))
    {
        return Some(extract_saturn(args, bundle));
    }
    if n64dd::is_drive(bundle) {
        return Some(extract_drive(args, bundle));
    }
    let onto = args.onto.as_deref().filter(|_| n64dd::is_disk_save(bundle))?;
    Some(extract_disk_copy(args, bundle, onto))
}

/// A 64DD drive's disk and clock, written as ares keeps them in a saves folder: the disk's save,
/// as a `.ram` or with `--onto` a copy of the disk, and `Nintendo 64DD.rtc` beside it.
fn extract_drive(args: &Extract, bundle: &Bundle) -> Fallible {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(i64::MAX));
    let (save, clock) = n64dd::split_drive(bundle, now)?;
    let (output, bytes, what) = match args.onto.as_deref() {
        Some(onto) => {
            let output = args.output.clone().unwrap_or_else(|| args.input.with_extension("ndr"));
            let copy = disk_copy(&save, onto, &output)?;
            (output, copy, "64DD disk holding the save")
        }
        None => (
            args.output.clone().unwrap_or_else(|| args.input.with_extension(n64dd::EXTENSION)),
            save.parts.first().map(|part| part.payload.clone()).unwrap_or_default(),
            "64DD disk save",
        ),
    };
    write_out(&output, &bytes, args.force)?;
    println!("{} -> {} ({what}, {} bytes)", args.input.display(), output.display(), bytes.len());
    if let Some(clock) = clock {
        let path = output.with_file_name(one_saves_convert::console_clock::ARES_N64DD_RTC);
        write_out(&path, &clock, args.force)?;
        println!("clock -> {} ({} bytes)", path.display(), clock.len());
    }
    Ok(())
}

/// A 64DD disk's save written into a copy of the disk's image, in the image's own layout: what an
/// emulator that keeps the disk whole reads, mupen64plus's `.ndr`, ares's `.disk` or
/// Mupen64Plus-Next's `.disk_save`.
fn extract_disk_copy(args: &Extract, bundle: &Bundle, onto: &Path) -> Fallible {
    // mupen64plus and Project64 call a copy `.ndr`; another emulator's name is the caller's to
    // give.
    let output = args.output.clone().unwrap_or_else(|| args.input.with_extension("ndr"));
    let copy = disk_copy(bundle, onto, &output)?;
    write_out(&output, &copy, args.force)?;
    println!(
        "{} -> {} (64DD disk holding the save, {} bytes)",
        args.input.display(),
        output.display(),
        copy.len()
    );
    Ok(())
}

/// A copy of the disk image at `onto` holding a disk's save: in the image's own layout, or in
/// MAME's for an output named as ares names its copy, which it reads in no other.
fn disk_copy(save: &Bundle, onto: &Path, output: &Path) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let image = std::fs::read(onto)?;
    Ok(if extension_of(output) == n64dd::ARES_DISK_EXTENSION {
        n64dd::write_ares_disk(save, &image)?
    } else {
        n64dd::write_image(save, &image)?
    })
}

/// Writes a Saturn device back out as the files Mednafen and Beetle Saturn keep: the internal
/// memory where the output goes, and the cart's volume and the SMPC beside it under its name.
#[cfg(feature = "saturn")]
fn extract_saturn(args: &Extract, bundle: &Bundle) -> Fallible {
    use one_saves_convert::card::saturn;
    if args.onto.is_some() {
        return Err("--onto is for an N64 save, with --n64, or a Controller Pak".into());
    }
    let files = saturn::write_device(bundle)?;
    let output =
        args.output.clone().unwrap_or_else(|| args.input.with_extension(Format::SaturnBup.extension()));
    let cart = files.cart.map(|cart| (output.with_extension(saturn::CART_EXTENSION), cart));
    let smpc = files.smpc.map(|smpc| (output.with_extension(saturn::SMPC_EXTENSION), smpc));
    write_out(&output, &files.internal, args.force)?;
    println!(
        "{} -> {} (Saturn internal memory, {} bytes)",
        args.input.display(),
        output.display(),
        files.internal.len()
    );
    for (what, (path, bytes)) in
        [("cart", cart), ("clock", smpc)].into_iter().filter_map(|(what, file)| Some((what, file?)))
    {
        write_out(&path, &bytes, args.force)?;
        println!("{what} -> {} ({} bytes)", path.display(), bytes.len());
    }
    Ok(())
}

/// Says where a save's clock came from, when it had one.
fn report_clock(sidecar: Option<&(PathBuf, bool)>, instant_given: bool, bundle: &Bundle) {
    if let Some((path, _)) = sidecar
        && !has_clock(bundle)
    {
        println!(
            "note: {} holds no clock for this cartridge, since what wrote it keeps none of its chip there",
            path.display()
        );
    } else if let Some((path, needed_instant)) = sidecar {
        let how = if !needed_instant {
            "the instant it records"
        } else if instant_given {
            "the instant given"
        } else {
            "the time it was read"
        };
        println!("read the clock from {}, using {how}", path.display());
    } else if one_saves_convert::rtc::footer_of(bundle).is_some() {
        println!("split a real-time-clock footer off the save, so its bytes hash the same over time");
    }
}

/// The `source` a bundle carries: what `--from` names, and what the other flags add to it.
///
/// Every layer is checked against the registry before it is written, since `source` sits in the
/// header and a misspelt name changes the content hash as surely as a different one.
/// A flag's value as a slug, or an error naming the flag.
/// The system the bytes are for: what the user said, else what the ROM's header names, else the one
/// system a profile or a core covers, when it covers exactly one, else the one system the file's
/// extension belongs to.
///
/// The extension comes last because a name is the weakest thing here. It is still worth asking:
/// a MiSTer runs every system, so `--from mister` says nothing about which, and an N64 chip's
/// file read as nobody's would keep its words swapped rather than in the order the console reads.
fn system_of(
    args: &Convert,
    rom_system: Option<&str>,
    profile: Option<&Profile>,
    source: Option<&Source>,
    extension: &str,
    len: usize,
) -> Option<String> {
    let core_system = source
        .and_then(|source| source.core.as_ref())
        .and_then(|core| one_saves_registry::core(core.as_str()))
        .and_then(|core| match core.systems {
            [only] => Some(*only),
            _ => None,
        });
    args.system
        .clone()
        .or_else(|| rom_system.map(ToOwned::to_owned))
        .or_else(|| nds::named_by_game(args).map(ToOwned::to_owned))
        .or_else(|| profile.and_then(Profile::only_system).map(ToOwned::to_owned))
        .or_else(|| core_system.map(ToOwned::to_owned))
        .or_else(|| n64::system_of_extension(extension).map(ToOwned::to_owned))
        .or_else(|| nds::system_of_extension(extension).map(ToOwned::to_owned))
        // A `.ram` is a 64DD disk's RAM area when its length is one a disk type gives.
        .or_else(|| {
            (extension == n64dd::EXTENSION && n64dd::disk_type(len).is_some())
                .then(|| n64dd::SYSTEM.to_owned())
        })
}

fn slug_flag(flag: &str, text: &str) -> Result<one_saves::Slug, String> {
    one_saves::Slug::parse(text).map_err(|e| format!("{flag} {text:?} is not a slug: {e}"))
}

fn source_of(
    args: &Convert,
    profile: Option<&Profile>,
) -> Result<Option<Source>, Box<dyn std::error::Error>> {
    let mut source = profile.map(Profile::source).unwrap_or_default();

    if let Some(text) = &args.core {
        let core =
            listed_name(text, "--core", |name| one_saves_registry::core_by_any_name(name).map(|c| c.slug))?;
        if let Some(named) = &source.core
            && named != &core
        {
            return Err(format!("--from names the core {named}, and --core says {core}").into());
        }
        // A listed app says what it runs, so a core it cannot have run is a slip rather than news.
        let app = source.app.as_ref().and_then(|app| one_saves_registry::app(app.as_str()));
        if let Some(app) = app
            && let Some(listed) = one_saves_registry::core(core.as_str())
            && !app.runs(listed)
        {
            return Err(format!(
                "{} does not run {}, so --core {text} cannot be right",
                app.name, listed.name
            )
            .into());
        }
        source.core = Some(core);
    }
    if let Some(text) = &args.platform {
        let platform = listed_name(text, "--platform", |name| {
            one_saves_registry::platform_by_any_name(name).map(|p| p.slug)
        })?;
        source.platform = Some(platform);
    }

    // A version says which build of something, so it needs the something. `--from mgba` names the
    // core rather than an app, which is the slip this catches most.
    for (flag, version, named, what) in [
        ("--app-version", &args.app_version, source.app.is_some(), "an app"),
        ("--core-version", &args.core_version, source.core.is_some(), "a core"),
        ("--platform-version", &args.platform_version, source.platform.is_some(), "a platform"),
    ] {
        if version.is_some() && !named {
            let hint = if flag == "--app-version" && source.core.is_some() {
                "; --from names a core here, so its version is --core-version"
            } else {
                ""
            };
            return Err(format!(
                "{flag} was given, but nothing names {what} for it to be the version of{hint}"
            )
            .into());
        }
    }
    source.app_version.clone_from(&args.app_version);
    source.core_version.clone_from(&args.core_version);
    source.platform_version.clone_from(&args.platform_version);

    // Zero claims UTC and so does leaving it out, so an offset is recorded only for a producer that
    // stamps something else.
    if let Some(offset) = args.utc_offset {
        let core = source.core.as_ref().and_then(|core| one_saves_registry::core(core.as_str()));
        match core {
            Some(core) if one_saves_convert::rtc::stamps_local_time(core) => source.utc_offset = Some(offset),
            Some(core) => {
                return Err(format!(
                    "{} stamps its clock in UTC, so --utc-offset has nothing to say about it",
                    core.name
                )
                .into());
            }
            None => {
                return Err(
                    "--utc-offset needs --from or --core to name the core that stamped the clock".into()
                );
            }
        }
    }

    Ok((!source.is_empty()).then_some(source))
}

/// The system someone typed, as its registry slug: `famicom` is `nes`, whoever calls it which.
///
/// Every system a bundle names comes off the list, which grows by a PR against it, so a name that is
/// not on it is refused rather than written as a slug nobody registered.
fn listed_system(text: &str) -> Result<String, String> {
    one_saves_registry::system_by_any_name(text)
        .map(|system| system.slug.to_owned())
        .ok_or_else(|| "not a system the registry lists".to_owned())
}

/// The role someone typed, where the registry lists it or the kind of socket it numbers.
fn listed_role(text: &str) -> Result<String, String> {
    match one_saves_registry::role(text) {
        one_saves_registry::RoleMatch::Unknown => Err("not a role the registry lists".to_owned()),
        _ => Ok(text.to_owned()),
    }
}

/// The name to write for a core or platform someone typed.
///
/// A listed one is written as its registry slug, whatever it was called. One the registry does not
/// list may only be a reverse-DNS name, which is its owner's to mint, so a bare word that matches
/// nothing is refused rather than written as a slug nobody registered.
fn listed_name(
    text: &str,
    flag: &str,
    lookup: impl Fn(&str) -> Option<&'static str>,
) -> Result<Name, String> {
    if let Some(slug) = lookup(text) {
        return Name::parse(slug).map_err(|e| format!("the registry slug {slug:?} is malformed: {e}"));
    }
    match Name::parse(text) {
        Ok(name @ Name::ReverseDns(_)) => Ok(name),
        Ok(Name::Slug(_)) => Err(format!(
            "{flag} {text:?} is not one the registry lists; an unlisted one is written as its owner's \
             reverse-DNS name"
        )),
        Err(e) => Err(format!("{flag} {text:?} is neither listed nor a well-formed name: {e}")),
    }
}

/// What a ROM and a catalog were able to say about the save.
///
/// A build without the `rom` feature has neither flag to say it with, so both stay empty and the
/// bundle carries whatever `--system` and `--from` gave it.
#[derive(Default)]
struct Identified {
    /// The `game` map, when a ROM was given.
    game: Option<one_saves::Game>,
    /// The system the ROM's header names, as a registry slug.
    system: Option<&'static str>,
    /// The key of the clock chip the ROM's header says the cartridge has.
    clock: Option<&'static str>,
    /// The save chip an N64 ROM's header says the cartridge has.
    n64_save: Option<one_saves::extension::N64Save>,
    /// What a Mega Drive or GBA ROM says the cartridge keeps its saves in.
    memory: Option<one_saves_convert::layout::SaveMemory>,
}

/// Works out what game a save belongs to, from a ROM's header and a catalog.
///
/// A ROM says what the save cannot: its header gives a title, a system and often a product code,
/// and its digests are what a catalog is keyed on.
#[cfg(feature = "rom")]
fn identify(args: &Convert) -> Result<Identified, Box<dyn std::error::Error>> {
    let Some(rom_path) = args.rom.as_deref() else {
        return Ok(Identified::default());
    };
    let bytes = std::fs::read(rom_path)?;
    let filename = rom_path.file_name().and_then(|n| n.to_str());
    // The header is the whole of it without `dat`; a catalog is the only thing that revises it.
    #[cfg_attr(not(feature = "dat"), allow(unused_mut))]
    let mut game = one_saves_convert::rom::game_from_rom(&bytes, filename);
    let info = one_saves_convert::rom::identify(&bytes).unwrap_or_default();

    #[cfg(feature = "dat")]
    if let Some(dat) = args.dat.as_deref() {
        let catalog = one_saves_convert::dat::Catalog::open(dat)?;
        if catalog.enrich(&mut game) {
            println!("identified as {:?}", game.title.as_deref().unwrap_or_default());
        } else {
            eprintln!("note: this ROM is not in {}", dat.display());
        }
    }
    Ok(Identified {
        game: Some(game),
        system: info.system,
        clock: info.clock,
        n64_save: info.n64_save,
        memory: info.memory,
    })
}

fn extract(args: Extract) -> Fallible {
    let bytes = std::fs::read(&args.input)?;
    // Decoding checks every part's digest, so nothing goes out that is not the save it says it is.
    let bundle = Bundle::from_slice(&bytes)?;
    let part = args.part;
    extract_from(args, &bundle)?;
    for note in bound_notes(&bundle, part)? {
        println!("{note}");
    }
    Ok(())
}

/// What to say of the payloads just written that only one target takes back: the parts of a bundle
/// that carry `binding`, at any depth, or the one part that was asked for.
///
/// Such a file looks like any other save, and restoring it anywhere else fails or does harm. A
/// `binding` this build does not know still says that much.
///
/// It looks [`MAX_DEPTH`] bundles down, as a listing does, and only inside a shape it knows: what a
/// part of any other holds is a later version's to say, and need not be a bundle this one reads.
fn bound_notes(bundle: &Bundle, only: Option<u64>) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    fn collect(
        bundle: &Bundle,
        only: Option<u64>,
        depth: usize,
        found: &mut Vec<(String, usize)>,
    ) -> Result<(), one_saves::Error> {
        for part in bundle.parts.iter().filter(|part| only.is_none_or(|id| part.id == id)) {
            if part.kind == PartKind::Bundle && bundle.shape().is_known() && depth < MAX_DEPTH {
                collect(&Bundle::from_slice(&part.payload)?, None, depth + 1, found)?;
            }
            let Some(binding) = &part.binding else { continue };
            let mut to = match binding.as_str() {
                "device" => "the console that wrote it".to_owned(),
                "account" => "the account that wrote it".to_owned(),
                "device-account" => "the console and the account that wrote it".to_owned(),
                "medium" => "the thing it was read off".to_owned(),
                other => format!("one target, by a binding this build does not know, `{other}`"),
            };
            if let Some(ids) = &part.bound_to {
                for (label, id) in
                    [("console", &ids.device), ("account", &ids.account), ("medium", &ids.medium)]
                {
                    if let Some(id) = id {
                        write!(to, ", {label} {}", shown_bytes(id)).expect("a String takes any write");
                    }
                }
            }
            match found.iter_mut().find(|(there, _)| *there == to) {
                Some((_, count)) => *count += 1,
                None => found.push((to, 1)),
            }
        }
        Ok(())
    }
    let mut found = Vec::new();
    collect(bundle, only, 0, &mut found)?;
    Ok(found
        .into_iter()
        .map(|(to, count)| {
            let parts = if count == 1 { "1 part is".to_owned() } else { format!("{count} parts are") };
            format!("note: {parts} bound to {to}, and will not restore anywhere else")
        })
        .collect())
}

fn extract_from(args: Extract, bundle: &Bundle) -> Fallible {
    // A part named by id is a straight payload dump, whatever the bundle is.
    if let Some(id) = args.part {
        let payload = raw::unwrap_part(bundle, id)?;
        let output = args.output.unwrap_or_else(|| args.input.with_extension(format!("part{id}.bin")));
        write_out(&output, &payload, args.force)?;
        println!("part {id} -> {} ({} bytes)", output.display(), payload.len());
        return Ok(());
    }

    // A state rebuilds as its emulator's file, and a screenshot comes out as its image.
    if matches!(bundle.shape(), one_saves::Shape::State | one_saves::Shape::Screenshot) {
        return state::extract(&args, bundle);
    }

    // A 3DS save is a folder of files, or a card's memory and the SD files beside it.
    if let Some(form) = one_saves_convert::three_ds::form_of(bundle) {
        return three_ds::extract(&args, bundle, form);
    }

    // A Wii save is a folder of files, or the export a console made of them.
    if one_saves_convert::wii::is_wii(bundle) {
        return wii::extract(&args, bundle);
    }

    // A Triforce save is the files Dolphin keeps for the game.
    if one_saves_convert::triforce::is_triforce(bundle) {
        return triforce::extract(&args, bundle);
    }

    // A GameCube card writes back as a card unless the folder Dolphin keeps one as is asked for.
    if gci::is_asked_for(&args) {
        return gci::extract(&args, bundle);
    }

    // A drive's disk and clock, and a Saturn's three files, are written as their emulators keep
    // them, ahead of the N64 cartridge saves that need a target named.
    if args.n64.is_none()
        && let Some(done) = extract_apart(&args, bundle)
    {
        return done;
    }
    // An N64 save is several files or one, in either word order, depending on what reads it, so
    // which is the caller's to say.
    if let Some(target) = args.n64 {
        if !n64::is_n64_bundle(bundle) {
            return Err("--n64 writes an N64 save, and this bundle is not one".into());
        }
        let base = args.output.unwrap_or_else(|| args.input.with_extension(""));
        return n64::extract(bundle, target, &base, args.onto.as_deref(), args.force);
    }
    if n64::is_n64_bundle(bundle) && args.to.is_none() {
        return Err("an N64 save is written differently for each emulator; pass --n64 retroarch, \
                    mupen64plus, project64 or everdrive"
            .into());
    }
    // Otherwise the bundle says what it is: a card writes back as that card, a device holding one
    // card as that card in the container they came out of together, and anything else is a flat
    // save.
    let card_format = card::card_format_of(bundle)?.map(|format| format.as_str().to_owned());
    let device = *bundle.shape() == one_saves::Shape::Device;

    // A save laid out for the app or core that will read it, rather than written as a format.
    if let Some(name) = args.to.clone()
        && Format::from_name(&name).is_none()
    {
        if card_format.is_some() || device || n64::is_n64_bundle(bundle) {
            return Err(format!(
                "--to {name} lays a cartridge save out for the app or core that reads it; a card is written \
                 as its own format, and an N64 save with --n64"
            )
            .into());
        }
        return extract_for(&args, bundle, &name);
    }
    if args.core.is_some() {
        return Err("--core names the core an app given with --to runs".into());
    }

    let target = match args.to.as_deref() {
        Some(name) => Format::from_name(name).ok_or_else(|| format!("unknown format {name:?}"))?,
        None => match card_format.as_deref() {
            // A slug nothing here knows is not a card this build can lay out, and rebuilding one
            // it cannot lay out would corrupt it. A slug it does know but was not compiled with
            // gets a different message, out of the writer below.
            Some(slug) => Format::from_card_format(slug)
                .ok_or_else(|| format!("this bundle is a {slug}, which this build cannot write"))?,
            None => Format::Raw,
        },
    };

    // A Controller Pak is the one card with something of its own no bundle carries, the ID block a
    // console knows it by, so it is the one a card can be written onto.
    if args.onto.is_some() && target != Format::N64Pak {
        return Err("--onto is for an N64 save, with --n64, a Controller Pak, or a 64DD disk's save".into());
    }
    let reader = reader_of(&args, None)?;
    let unwrapped = (target == Format::Raw).then(|| raw::unwrap_as(bundle, &reader)).transpose()?;
    let payload = match target {
        Format::Raw => unwrapped.as_ref().map(|laid| laid.save.clone()).unwrap_or_default(),
        Format::Bundle => return Err("extracting a bundle as a bundle is a copy".into()),
        card => match args.onto.as_deref() {
            Some(onto) => card::write_onto(card, bundle, &std::fs::read(onto)?)?,
            // A PS2 dump's spare area is regenerated rather than stored, so writing one back is a
            // choice the caller makes rather than something the bundle records.
            None => card::write(card, bundle)?,
        },
    };
    // `Format::Raw` covers every flat save and names the commonest of them, so a backup RAM would
    // otherwise go back out as `.srm`. The bundle knows better.
    let (suffix, what) = written_as(target, bundle, args.to.is_none());
    let output = args.output.unwrap_or_else(|| args.input.with_extension(suffix));

    let (payload, beside) = clock_beside(bundle, unwrapped.as_ref(), payload, args.rtc_file, &output)?;

    write_out(&output, &payload, args.force)?;
    println!("{} -> {} ({}, {} bytes)", args.input.display(), output.display(), what, payload.len());
    if let Some((path, sidecar)) = beside {
        write_out(&path, &sidecar, args.force)?;
        println!("clock -> {} ({} bytes)", path.display(), sidecar.len());
    }
    if let Some(unwrapped) = &unwrapped {
        report_unwrapped(unwrapped, "its producer");
    }
    Ok(())
}

/// The extension a bundle written as `target` takes, and what to call the file in saying so.
///
/// `Format::Raw` covers every flat save and names the commonest of them, so a backup RAM or a
/// 64DD disk's RAM area would otherwise go back out as `.srm`. The bundle knows better. A device
/// written as one file is a MiSTer NeoGeo save, which the core names `.sav`. A flat save written
/// back as its producer wrote it, with no `--to` saying otherwise, takes the name that producer
/// gives it: `.sav` off a MiSTer, `.srm` out of RetroArch.
fn written_as(target: Format, bundle: &Bundle, as_produced: bool) -> (&'static str, &'static str) {
    let device = *bundle.shape() == one_saves::Shape::Device;
    match (target, producer_of(bundle)) {
        (Format::Raw, _) if bundle.header.system.as_ref().is_some_and(|s| s.as_str() == "sega-cd") => {
            ("brm", "Sega CD backup RAM")
        }
        (Format::Raw, _) if n64dd::is_disk_save(bundle) => (n64dd::EXTENSION, "64DD disk save"),
        (Format::Raw, Some((core, app))) if as_produced => {
            (save_suffix(core, app, system_of_bundle(bundle)), target.label())
        }
        (Format::NeoGeoCard, _) if device => ("sav", "MiSTer NeoGeo save"),
        _ => (target.extension(), target.label()),
    }
}

/// What `--utc-offset` and `--rom` say about the reader and the cartridge, for writing a save.
///
/// Only reading the ROM can fail, so a build without `rom` never returns an error; the signature
/// stays the one the callers share.
#[cfg_attr(not(feature = "rom"), allow(clippy::unnecessary_wraps))]
fn reader_of(
    args: &Extract,
    core: Option<(&'static one_saves_registry::Core, Option<&'static one_saves_registry::App>)>,
) -> Result<raw::Reader, Box<dyn std::error::Error>> {
    #[cfg(feature = "rom")]
    let memory = match args.rom.as_deref() {
        Some(rom) => one_saves_convert::rom::identify(&std::fs::read(rom)?).and_then(|info| info.memory),
        None => None,
    };
    #[cfg(not(feature = "rom"))]
    let memory = None;
    Ok(raw::Reader { core, utc_offset: args.utc_offset, memory, layout: None, clock: None })
}

/// Says what writing a save took that the bundle did not say.
fn report_unwrapped(unwrapped: &raw::Unwrapped, reader: &str) {
    if unwrapped.rescaled_by != 0 {
        let hours = f64::from(i32::try_from(unwrapped.rescaled_by).unwrap_or(i32::MAX)) / 3600.0;
        println!("moved the clock's anchor {hours:+} h, from the scale it was stamped on to {reader}'s");
    }
    if unwrapped.scale_unknown {
        println!(
            "note: the clock was stamped in a MiSTer's local time, or is going to one, and nothing said how"
        );
        println!("      far that is from UTC, so it may be off by the zone's offset; --utc-offset says");
    }
    if unwrapped.memory_assumed {
        println!(
            "note: laid out as SRAM, since nothing said what the cartridge keeps; pass --rom if it has an"
        );
        println!("      EEPROM larger than 256 bytes");
    }
}

/// A clock file to write, and where.
type ClockFile = (PathBuf, Vec<u8>);

/// The save to write, and the clock file to write beside it with its path, when there is one.
///
/// A clock kept in its own file is written back to one beside the save, and left off the save:
/// the two forms are alternatives, and a save carrying both would have its clock read twice over.
/// That is where the producer kept it, when it keeps one there, and `--rtc-file` asks for it there
/// whatever the producer did.
fn clock_beside(
    bundle: &Bundle,
    unwrapped: Option<&raw::Unwrapped>,
    payload: Vec<u8>,
    rtc_file: Option<PathBuf>,
    output: &Path,
) -> Result<(Vec<u8>, Option<ClockFile>), Box<dyn std::error::Error>> {
    Ok(match (rtc_file, unwrapped) {
        (Some(path), unwrapped) => {
            let sidecar = one_saves_convert::rtc::sidecar_of(bundle)
                .ok_or("this bundle carries no clock to write to a sidecar")?;
            let save = match unwrapped {
                Some(unwrapped) => unwrapped.save[..unwrapped.memory_len].to_vec(),
                None => raw::unwrap_save_only(bundle)?,
            };
            (save, Some((path, sidecar)))
        }
        (None, Some(unwrapped)) => {
            (payload, unwrapped.sidecar.clone().map(|sidecar| (output.with_extension("rtc"), sidecar)))
        }
        (None, None) => (payload, None),
    })
}

/// Writes a flat save for the reader `--to` names: its save memory, under the name that reader
/// gives a save, and its clock laid out the way that reader keeps one, on the end of the save or in
/// a `.rtc` beside it.
///
/// An app that runs many cores and was not told which with `--core` is taken at its word where it
/// can be: when every core it runs for the save's system would write the same files, which is
/// MiSTer's one Game Boy layout across its Gameboy and SGB cores, or any libretro core for a save
/// with no clock.
fn extract_for(args: &Extract, bundle: &Bundle, name: &str) -> Fallible {
    use one_saves_registry::{App, Core};
    /// The extension a reader gives the save, and the save written for it.
    type Written = (&'static str, raw::Unwrapped);
    let system = system_of_bundle(bundle);
    if let Some(reader) =
        one_saves_convert::profile(name).filter(|profile| profile.device_kind == "cartridge-reader")
    {
        return extract_for_cartridge_reader(args, bundle, &reader);
    }
    let (app, cores) = readers_of(name, args.core.as_deref(), system)?;
    if let (Some(system), [core]) = (system, cores.as_slice())
        && !core.systems.contains(&system)
    {
        return Err(
            format!("{} runs {}, and this save is for {system}", core.name, core.systems.join(", ")).into()
        );
    }

    // What each core would write, and whether they agree.
    let written =
        |core: &'static Core, app: Option<&'static App>| -> Result<Written, Box<dyn std::error::Error>> {
            let unwrapped = raw::unwrap_as(bundle, &reader_of(args, Some((core, app)))?)?;
            Ok((save_suffix(core, app, system), unwrapped))
        };
    let first = cores.first().ok_or("no core to write the save for")?;
    let (suffix, unwrapped) = written(first, app)?;
    for other in &cores[1..] {
        let (other_suffix, other) = written(other, app)?;
        if (other_suffix, &other.save, &other.sidecar) != (suffix, &unwrapped.save, &unwrapped.sidecar) {
            let names: Vec<&str> = cores.iter().map(|core| core.slug).collect();
            let app = app.map_or("", |app| app.name);
            return Err(format!(
                "{app} runs {} for this save, and they do not write it alike; name the one that will read it \
                 with --core",
                names.join(", ")
            )
            .into());
        }
    }
    let reader = match (app, cores.as_slice()) {
        (Some(app), [_, _, ..]) => app.name.to_owned(),
        (Some(app), _) if app.name != first.name => format!("{} in {}", first.name, app.name),
        _ => first.name.to_owned(),
    };

    if unwrapped.sidecar.is_none() && args.rtc_file.is_some() {
        return Err(format!(
            "{reader} keeps no clock beside the save, so there is nothing to write to --rtc-file"
        )
        .into());
    }
    let output = args.output.clone().unwrap_or_else(|| args.input.with_extension(suffix));
    let payload = &unwrapped.save;
    write_out(&output, payload, args.force)?;
    println!("{} -> {} (save for {reader}, {} bytes)", args.input.display(), output.display(), payload.len());

    if let Some(beside) = &unwrapped.sidecar {
        let path = args.rtc_file.clone().unwrap_or_else(|| output.with_extension("rtc"));
        write_out(&path, beside, args.force)?;
        println!("clock -> {} ({} bytes)", path.display(), beside.len());
    } else if has_clock(bundle) && unwrapped.save.len() == unwrapped.memory_len {
        println!("note: {reader} keeps no clock for this cartridge, so the save's clock was left out");
    }
    report_unwrapped(&unwrapped, &reader);
    Ok(())
}

/// Writes a flat save for a cartridge reader to write back to the cartridge: the save memory, laid
/// out as its profile says the reader keeps it, under `.sav`.
///
/// A reader runs no core and no registry lists it, so nothing says how it keeps a cartridge's
/// clock. The memory is written alone, and a clock the save carries is said to be left out.
fn extract_for_cartridge_reader(
    args: &Extract,
    bundle: &Bundle,
    reader: &one_saves_convert::Profile,
) -> Fallible {
    if args.core.is_some() {
        return Err(format!("{} runs no core, so --core has nothing to name", reader.label).into());
    }
    if args.rtc_file.is_some() {
        return Err(format!(
            "{} keeps no clock file, so there is nothing to write to --rtc-file",
            reader.label
        )
        .into());
    }
    let system = system_of_bundle(bundle);
    if let Some(system) = system
        && !reader.systems.contains(&system)
    {
        return Err(format!(
            "{} reads {}, and this save is for {system}",
            reader.label,
            reader.systems.join(", ")
        )
        .into());
    }
    let unwrapped = raw::unwrap_as(
        bundle,
        &raw::Reader { layout: system.and_then(|system| reader.layout_in(system)), ..reader_of(args, None)? },
    )?;
    let save = &unwrapped.save[..unwrapped.memory_len];
    let output = args.output.clone().unwrap_or_else(|| args.input.with_extension("sav"));
    write_out(&output, save, args.force)?;
    println!(
        "{} -> {} (save for {}, {} bytes)",
        args.input.display(),
        output.display(),
        reader.label,
        save.len()
    );
    if has_clock(bundle) {
        println!(
            "note: nothing says how {} keeps a cartridge's clock, so the save's clock was left out",
            reader.label
        );
    }
    report_unwrapped(&unwrapped, reader.label);
    Ok(())
}

/// The extension `core`, run by `app`, gives a flat save.
///
/// A libretro frontend writes `.srm` whatever the core; a MiSTer, a Pocket, a standalone engine
/// and an app's own build write `.sav`. A Sega CD's backup RAM is the exception everywhere, and the
/// DS cores that write their own files are another: DeSmuME's `.dsv`, melonDS's and NooDS's `.sav`.
fn save_suffix(
    core: &one_saves_registry::Core,
    app: Option<&one_saves_registry::App>,
    system: Option<&str>,
) -> &'static str {
    let libretro = core.kind == one_saves_registry::CoreKind::Libretro
        && app.is_none_or(|app| !app.cores.builds.contains(&core.slug));
    match system {
        Some("sega-cd") => "brm",
        // DeSmuME, and melonDS and NooDS under libretro, write a DS save themselves, by names of
        // their own; melonDS DS and SkyEmu hand it to the frontend.
        Some("nds") if matches!(core.slug, "desmume" | "desmume-2015") => "dsv",
        Some("nds") if matches!(core.slug, "melonds" | "noods") => "sav",
        _ if libretro => "srm",
        _ => "sav",
    }
}

/// The listed core, and the listed app running it, that a bundle says wrote it.
fn producer_of(
    bundle: &Bundle,
) -> Option<(&'static one_saves_registry::Core, Option<&'static one_saves_registry::App>)> {
    let source = bundle.header.source.as_ref()?;
    let core = one_saves_registry::core(source.core.as_ref()?.as_str())?;
    Some((core, source.app.as_ref().and_then(|app| one_saves_registry::app(app.as_str()))))
}

/// The system a bundle says its save is for.
fn system_of_bundle(bundle: &Bundle) -> Option<&str> {
    bundle.header.system.as_ref().map(one_saves::Slug::as_str)
}

/// Whether a bundle records a cartridge clock, under any chip's key.
fn has_clock(bundle: &Bundle) -> bool {
    use one_saves::extension::{RtcHuc3, RtcMbc3, RtcN64dd, RtcS3511a};
    let extensions = &bundle.header.extensions;
    extensions.get::<RtcMbc3>().is_some()
        || extensions.get::<RtcS3511a>().is_some()
        || extensions.get::<RtcHuc3>().is_some()
        || extensions.get::<RtcN64dd>().is_some()
}

/// The readers `--to` and `--core` can mean for a save of `system`: one core, and the app running
/// it when one was named; or, for an app that runs many and was not told which, every core it runs
/// for the system.
///
/// An app is looked for first, since a name both lists, as `mgba` is, means the app to someone
/// naming what will read the file. An app that runs one build of its own runs that.
fn readers_of(
    name: &str,
    core: Option<&str>,
    system: Option<&str>,
) -> Result<(Option<&'static one_saves_registry::App>, Vec<&'static one_saves_registry::Core>), String> {
    let listed_core = |name: &str| {
        one_saves_registry::core_by_any_name(name).ok_or_else(|| format!("{name:?} is not a listed core"))
    };
    let Some(app) = one_saves_registry::app_by_any_name(name) else {
        let reader = one_saves_registry::core_by_any_name(name)
            .ok_or_else(|| format!("{name:?} is neither a format nor a listed app or core"))?;
        if core.is_some() {
            return Err(format!("--core names the core an app runs, and {} is a core", reader.name));
        }
        return Ok((None, vec![reader]));
    };
    let readers = match (core, app.cores.builds, system) {
        (Some(core), _, _) => vec![listed_core(core)?],
        (None, [only], _) if app.cores.kind.is_none() => vec![listed_core(only)?],
        (None, _, Some(system)) => {
            let readers: Vec<_> =
                one_saves_registry::cores_for_system(system).filter(|core| app.runs(core)).collect();
            if readers.is_empty() {
                return Err(format!("{} runs no listed core for {system}", app.name));
            }
            readers
        }
        (None, _, None) => {
            return Err(format!(
                "{} runs many cores and this save names no system; name the one that will read it with --core",
                app.name
            ));
        }
    };
    if let Some(reader) = readers.iter().find(|reader| !app.runs(reader)) {
        return Err(format!("{} does not run {}", app.name, reader.name));
    }
    Ok((Some(app), readers))
}

fn new_card(args: &New) -> Fallible {
    let format =
        Format::from_name(&args.kind).filter(|format| !card::sizes(*format).is_empty()).ok_or_else(|| {
            format!("{:?} is not a kind of memory card: ps1, ps2, gc, n64, vmu, saturn or neogeo", args.kind)
        })?;
    let size = match &args.size {
        Some(name) => card::size(format, name).ok_or_else(|| {
            let sizes: Vec<String> =
                card::sizes(format).iter().map(|size| format!("{} ({})", size.name, size.label)).collect();
            let (last, rest) = sizes.split_last().expect("every card has a size");
            let listed =
                if rest.is_empty() { last.clone() } else { format!("{} or {last}", rest.join(", ")) };
            format!("a {} comes in {listed}", format.label())
        })?,
        None => {
            card::sizes(format).iter().find(|size| size.standard).expect("every card has a standard size")
        }
    };
    let layout = match args.layout.as_deref() {
        Some(name) => card::Layout::from_name(name)
            .ok_or_else(|| format!("{name:?} is not a layout: bare, wide or mister"))?,
        None => card::Layout::Bare,
    };

    // A bundle records the card rather than the file an emulator keeps it in, so a wrapping asked
    // for here would be dropped on the way in. Better said than done quietly.
    let as_bundle = extension_of(&args.output) == one_saves::EXTENSION;
    if as_bundle && layout != card::Layout::Bare {
        return Err(
            "--layout is how an emulator's file wraps a card, and a bundle holds the card itself".into()
        );
    }

    let options = card::BlankOptions { capacity: Some(size.capacity), shift_jis: args.shift_jis, layout };
    let bytes = card::blank(format, &options)?;
    let bytes =
        if as_bundle { card::read(format, &bytes, &card::CardOptions::default())?.to_vec()? } else { bytes };
    write_out(&args.output, &bytes, args.force)?;
    println!("empty {} -> {} ({}, {} bytes)", format.label(), args.output.display(), size.label, bytes.len());
    Ok(())
}

fn inspect(path: &Path) -> Fallible {
    let bytes = std::fs::read(path)?;
    let bundle = Bundle::from_slice(&bytes)?;

    println!("{}", path.display());
    println!("  {} bytes, spec version {}", bytes.len(), one_saves::SPEC_VERSION);
    describe(&bundle, 2, 0);
    Ok(())
}

/// How wide the labels down the left of a listing are: `content type` and a space.
const LABEL_WIDTH: usize = 13;

/// How many bundles deep a listing goes beneath the file's own.
///
/// The shapes this version defines nest three deep at most — a collection holding a device holding
/// a card holding a save — and validation holds a bundle to that. It does not look inside a shape
/// it does not know, though, so a file built to nest without end is cut off here rather than
/// taking the stack with it. One level past the defined shapes leaves room for a later version's.
const MAX_DEPTH: usize = 4;

/// One line of a listing: a label, and a value lined up after it.
///
/// An empty label continues the field above, which is how a field's further facts sit beneath its
/// first line. Trimmed because a value can be empty: a game can hold nothing its first line names,
/// only a resolver, say, which is listed beneath it.
fn field(indent: usize, label: &str, value: &str) {
    println!("{}", format!("{:indent$}{label:LABEL_WIDTH$}{value}", "").trim_end());
}

/// Everything a bundle says about itself, then each of its parts beneath it.
///
/// A part that is itself a bundle is described the same way under its own line, so a card lists
/// what each save's own header says — its label and icon among it — and not only the card's
/// record of it. `depth` counts the bundles above this one, up to [`MAX_DEPTH`].
fn describe(bundle: &Bundle, indent: usize, depth: usize) {
    let header = &bundle.header;

    // What the bundle *is*, which decides how the parts below it should be read. It comes from
    // the container crate rather than from a rule spelled out here, so this listing and any other
    // consumer classify the same file the same way.
    let shape = bundle.shape();
    if shape.is_known() {
        field(indent, "shape", shape.as_str());
    } else {
        field(indent, "shape", &format!("{shape} (not a shape spec {} defines)", one_saves::SPEC_VERSION));
    }
    if let Some(system) = &header.system {
        field(indent, "system", &system_name(system));
    }
    if let Some(card) = &header.card {
        field(indent, "card", &format!("{}, capacity {} bytes", card.format, card.capacity));
        if let Some(area) = &card.system_area {
            field(indent, "", &format!("system area {}", shown_bytes(area)));
        }
        for line in unknown_keys(&card.unknown) {
            field(indent, "", &format!("unknown {line}"));
        }
    }
    // Where the bytes came from goes ahead of which game they are thought to be: the one is a
    // record of what happened, the other a set of clues.
    if let Some(source) = &header.source {
        describe_source(indent, source);
    }
    if let Some(seconds) = header.bundled_at {
        field(indent, "bundled", &format!("{} UTC", Civil(seconds)));
    }
    // When a state or a screenshot was taken, and by whom when the player did not take it, are
    // what a list of slots shows, so they go beside when the bundle was made.
    if let Some(seconds) = header.taken_at {
        field(indent, "taken", &format!("{} UTC", Civil(seconds)));
    }
    if let Some(origin) = &header.origin {
        let what = match origin {
            Origin::Auto => "the emulator took it to resume from".to_owned(),
            Origin::Undo => "the emulator kept it to undo a save or a load".to_owned(),
            // Never shown as the player's: that is the one reading a consumer must not give it.
            Origin::Unknown(_) => format!("not an origin spec {} defines", one_saves::SPEC_VERSION),
        };
        field(indent, "origin", &format!("{origin} ({what})"));
    }
    if let Some(taken_with) = &header.taken_with {
        describe_taken_with(indent, taken_with);
    }
    match &header.game {
        Some(game) => describe_game(indent, game),
        // A device and a collection hold saves for many games, so neither has one to identify.
        None if matches!(shape, one_saves::Shape::Device | one_saves::Shape::Collection) => {}
        None => field(indent, "game", "unidentified"),
    }
    if let Some(description) = &header.description {
        field(indent, "description", &printable(description));
    }
    for key in header.extensions.keys() {
        field(indent, "extension", &describe_extension(&header.extensions, key));
    }
    for line in unknown_keys(&header.unknown) {
        field(indent, "unknown", &line);
    }

    field(indent, "parts", &bundle.parts.len().to_string());
    for part in &bundle.parts {
        describe_part(part, indent + 2, depth);
    }
    if let Some(archive) = &bundle.archive {
        describe_archive(indent, archive);
    }
    // Elements a later version put after the archive, which nothing here knows how to read.
    for value in &bundle.unknown {
        field(indent, "unknown", &cut_diagnostic(value));
    }
}

/// What an archive map says of how the save came to be kept, one fact a line.
///
/// The files are listed by name with where their bytes went, and the attachments by name with
/// their type and size: what they hold is the reason to extract them, not to read them here.
fn describe_archive(indent: usize, archive: &Archive) {
    let mut lines = Vec::new();
    for (catalog, id) in &archive.ids {
        lines.push(format!("{catalog} = {}", printable(&id.to_string())));
    }
    if let Some(played) = &archive.played {
        lines.push(format!("played {}", printable(&played.to_string())));
    }
    if let Some(captured) = &archive.captured_at {
        lines.push(format!("captured {}", printable(&captured.to_string())));
    }
    if let Some(reads) = archive.reads {
        lines.push(format!("read {reads} time(s) to make the dump"));
    }
    for file in &archive.files {
        let name = printable(&file.name.to_string());
        let held = match (file.part, &file.attachment) {
            (Some(part), _) => format!("in part {part}"),
            (None, Some(attachment)) => format!("in attachment {}", printable(&attachment.to_string())),
            (None, None) => "not kept".to_owned(),
        };
        let size = file.size.map_or_else(String::new, |size| format!(", {size} bytes"));
        lines.push(format!("file {name} ({held}{size})"));
    }
    if let Some(item) = &archive.item {
        let bits: Vec<String> = [&item.maker, &item.model, &item.serial_number, &item.board]
            .into_iter()
            .flatten()
            .map(|text| printable(text))
            .collect();
        lines.push(format!("item {}", bits.join(", ")).trim_end().to_owned());
        if let Some(battery) = &item.battery {
            lines.push(format!("battery {battery}"));
        }
        if let Some(condition) = &item.condition {
            lines.push(format!("condition {}", printable(condition)));
        }
        for image in &item.images {
            lines.push(format!("image {}", printable(&image.to_string())));
        }
    }
    if let Some(alteration) = &archive.alteration {
        lines.push(format!("alteration {alteration}"));
    }
    for (role, agents) in &archive.credits {
        for agent in agents {
            lines.push(format!("{role} {}", printable(&agent.name)));
        }
    }
    if let Some(rights) = &archive.rights {
        for (label, text) in
            [("rights", &rights.statement), ("held by", &rights.holder), ("terms", &rights.terms)]
        {
            if let Some(text) = text {
                lines.push(format!("{label} {}", printable(text)));
            }
        }
        if let Some(until) = rights.restricted_until {
            lines.push(format!("restricted until {} UTC", Civil(until)));
        }
    }
    for (relation, hashes) in &archive.relations {
        for hash in hashes {
            lines.push(format!("{relation} {hash}"));
        }
    }
    for subject in &archive.subjects {
        lines.push(format!("subject {}", printable(subject)));
    }
    for attachment in &archive.attachments {
        lines.push(format!(
            "attachment {} ({}, {} bytes)",
            printable(&attachment.name.to_string()),
            printable(&attachment.content_type),
            attachment.payload.len()
        ));
    }
    lines.extend(unknown_keys(&archive.unknown).map(|line| format!("unknown {line}")));
    for (index, line) in lines.iter().enumerate() {
        field(indent, if index == 0 { "archive" } else { "" }, line);
    }
}

/// A part's line, and beneath it everything else the part says, down to the bundle it holds if it
/// holds one. `depth` is the depth of the bundle the part is in.
fn describe_part(part: &Part, indent: usize, depth: usize) {
    let kind = part.kind.as_str().unwrap_or("save");
    // A state's data, its picture and its pieces of the ROM take no role, so they come out of no
    // socket to name.
    let role = match (&part.role, &part.kind) {
        (Some(role), _) => role.as_str(),
        (None, PartKind::State | PartKind::Screenshot | PartKind::Excerpt) => "",
        (None, _) => "primary",
    };
    // A save's own product code, where the card carried one. It is what identifies a part
    // whose format writes no name — a Neo Geo card has no filenames at all, and a game that
    // skips the BIOS's title convention leaves `path` empty with nothing else to go on.
    let serial = printable(part.game.as_ref().and_then(|game| game.serial.as_deref()).unwrap_or(""));
    let path = printable(&part.path.as_ref().map(ToString::to_string).unwrap_or_default());
    let slot = part.slot.map_or_else(String::new, |s| format!("slot {s}"));
    // A card can hold 200 saves, so the id is padded as a token rather than as a number: a
    // bracket that moves is worse to read down a column than one that does not.
    let id = format!("[{}]", part.id);
    // The head of the digest is enough to see at a glance that two parts hold the same bytes,
    // which is the question a reader comparing two bundles is usually asking.
    let digest = part.sha256.to_string();
    let short = digest.strip_prefix("sha256:").unwrap_or(&digest);
    // Every column is fixed-width except the last, and `path` is last because it is the one
    // with no bound worth padding to: a GameCube filename runs to 32 characters where a VMU's
    // stops at 12. Padding it would misalign every line a long name appears on, so it goes
    // where nothing follows it instead.
    //
    // Trimmed because the tail columns are all optional — a flat save has no serial, no slot
    // and no path — and the line would otherwise end in the padding for all three.
    let line = format!(
        "{:indent$}{id:<5} {kind:10} {role:16} {:>9} bytes  {}  {serial:12} {slot:8} {path}",
        "",
        part.payload.len(),
        &short[..16]
    );
    println!("{}", line.trim_end());

    // What the part says about itself beyond its columns, one field a line, under the id.
    let indent = indent + 6;
    // Validation reads a nested bundle of a shape it knows, so opening one fails only where the
    // shape around it is a later version's and its payload is not a bundle this one reads. The
    // error is escaped like any other text out of the file, since it can quote some.
    let inner = if part.kind != PartKind::Bundle {
        None
    } else if depth >= MAX_DEPTH {
        Some(Err(format!("not listed, being more than {MAX_DEPTH} deep")))
    } else {
        Some(
            Bundle::from_slice(&part.payload)
                .map_err(|e| format!("cannot be opened: {}", printable(&e.to_string()))),
        )
    };
    let held = inner.as_ref().and_then(|inner| inner.as_ref().ok()).map(|inner| &inner.header);

    if let Some(source) = &part.source {
        describe_source(indent, source);
    }
    // On a `bundle` part, `game` and `system` are index copies of the header it holds, which is
    // listed below. A copy that agrees with it says nothing new; one that does not is worth seeing.
    if let Some(game) = &part.game
        && held.is_none_or(|held| held.game.as_ref() != Some(game))
    {
        describe_game(indent, game);
    }
    if let Some(system) = &part.system
        && held.is_none_or(|held| held.system.as_ref() != Some(system))
    {
        field(indent, "system", &system_name(system));
    }
    if let Some(binding) = &part.binding {
        let listed = if one_saves_registry::is_binding(binding.as_str()) { "" } else { " (unlisted)" };
        field(indent, "binding", &format!("{binding}{listed}"));
    }
    if let Some(bound_to) = &part.bound_to {
        for (label, id) in
            [("console", &bound_to.device), ("account", &bound_to.account), ("medium", &bound_to.medium)]
        {
            if let Some(id) = id {
                field(indent, "bound to", &format!("{label} {}", shown_bytes(id)));
            }
        }
        for line in unknown_keys(&bound_to.unknown) {
            field(indent, "bound to", &line);
        }
    }
    if let Some(content_type) = &part.content_type {
        field(indent, "content type", &printable(content_type));
    }
    if let Some(aspect) = part.aspect {
        field(indent, "shows at", &aspect.to_string());
    }
    if let Some(dirent) = &part.dirent {
        field(indent, "dirent", &shown_bytes(dirent));
    }
    if let Some(filename) = &part.filename {
        field(indent, "filename", &printable(&filename.to_string()));
    }
    // An excerpt's place in the ROM, and how much of it a producer asked for where that is more
    // than the bytes it holds.
    if let Some(offset) = part.offset {
        let address = part.address.map_or_else(String::new, |address| format!(", address {address:#x}"));
        field(indent, "rom offset", &format!("{offset:#x}{address}"));
    }
    if let Some(requested) = part.requested {
        field(indent, "requested", &format!("{requested} bytes"));
    }
    for key in part.extensions.keys() {
        field(indent, "extension", &describe_extension(&part.extensions, key));
    }
    for line in unknown_keys(&part.unknown) {
        field(indent, "unknown", &line);
    }
    match inner {
        Some(Ok(inner)) => describe(&inner, indent + 2, depth + 1),
        Some(Err(why)) => field(indent, "bundle", &why),
        None => {}
    }
}

/// What a state was taken with, one entry a line.
///
/// An entry the producer knows applies without knowing its value is said to be unknown, which is
/// not the same as an entry left out: a state that booted a BIOS nobody could name still booted
/// one.
fn describe_taken_with(indent: usize, taken_with: &TakenWith) {
    fn entry<T>(
        lines: &mut Vec<String>,
        name: &str,
        value: Option<&Recorded<T>>,
        show: impl Fn(&T) -> Vec<String>,
    ) {
        match value {
            None => {}
            Some(Recorded::Unknown) => lines.push(format!("{name} unknown")),
            Some(Recorded::Known(value)) => {
                lines.extend(show(value).into_iter().map(|line| format!("{name} {line}")));
            }
        }
    }

    let mut lines = Vec::new();
    entry(&mut lines, "byte order", taken_with.byte_order.as_ref(), |order| vec![order.as_str().to_owned()]);
    entry(&mut lines, "word size", taken_with.word_size.as_ref(), |size| {
        vec![format!("{} bits", size.bits())]
    });
    entry(&mut lines, "firmware", taken_with.firmware.as_ref(), |files| {
        files
            .iter()
            .map(|file| {
                let hashes: Vec<String> = file.hashes.iter().map(ToString::to_string).collect();
                format!("{} {}", printable(&file.path.to_string()), hashes.join(" "))
            })
            .collect()
    });
    entry(&mut lines, "language", taken_with.language.as_ref(), |language| vec![printable(language)]);
    entry(&mut lines, "option", taken_with.options.as_ref(), |options| {
        options.iter().map(|(name, value)| format!("{} = {}", printable(name), printable(value))).collect()
    });
    entry(&mut lines, "format version", taken_with.format_version.as_ref(), |version| {
        vec![version.to_string()]
    });
    lines.extend(
        taken_with
            .extensions
            .keys()
            .map(|key| format!("extension {}", describe_extension(&taken_with.extensions, key))),
    );
    lines.extend(unknown_keys(&taken_with.unknown).map(|line| format!("unknown {line}")));

    for (index, line) in lines.iter().enumerate() {
        field(indent, if index == 0 { "taken with" } else { "" }, line);
    }
}

/// Who produced some bytes: the app, the core it ran, the platform it ran on and what kind of
/// producer it is on one line, each with its version, and the rest beneath.
fn describe_source(indent: usize, source: &Source) {
    let app = layer("app", "", source.app.as_ref(), source.app_version.as_deref(), |slug| {
        one_saves_registry::app(slug).map(|app| app.name)
    });
    let core = layer("core", "core ", source.core.as_ref(), source.core_version.as_deref(), |slug| {
        one_saves_registry::core(slug).map(|core| core.name)
    });
    let platform = layer(
        "platform",
        "platform ",
        source.platform.as_ref(),
        source.platform_version.as_deref(),
        |slug| one_saves_registry::platform(slug).map(|platform| platform.name),
    );
    let kind = source.device_kind.as_ref().map(|kind| {
        let listed = if one_saves_registry::is_device_kind(kind.as_str()) { "" } else { " (unlisted)" };
        format!("{kind}{listed}")
    });
    let bits: Vec<String> = [app, core, platform, kind].into_iter().flatten().collect();
    field(indent, "source", &bits.join(", "));
    if let Some(fingerprint) = &source.fingerprint {
        field(indent, "", &format!("fingerprint {}", printable(fingerprint)));
    }
    for line in unknown_keys(&source.unknown) {
        field(indent, "", &format!("unknown {line}"));
    }
}

/// One layer of a `source`: the name with what its registry calls it, and the version beside it.
///
/// A listed name has to be written as its slug, so a slug is always one to look up, and one that
/// finds nothing is said to be unlisted. The app goes unlabelled, being the producer itself.
fn layer(
    what: &str,
    label: &str,
    name: Option<&Name>,
    version: Option<&str>,
    lookup: impl Fn(&str) -> Option<&'static str>,
) -> Option<String> {
    let name = name.map(|name| match name.as_slug() {
        Some(slug) => format!("{name} ({})", lookup(slug.as_str()).unwrap_or("unlisted")),
        None => name.to_string(),
    });
    match (name, version.map(printable)) {
        (Some(name), Some(version)) => Some(format!("{label}{name} {version}")),
        (Some(name), None) => Some(format!("{label}{name}")),
        // A version of nothing named is odd, but it is what the bundle says.
        (None, Some(version)) => Some(format!("{what} version {version}")),
        (None, None) => None,
    }
}

/// The clues to a game: what a person knows it by on the first line, and the rest beneath.
fn describe_game(indent: usize, game: &Game) {
    // Everything a producer wrote as free text goes through `printable`; slugs and names have
    // a grammar that keeps them safe to print already.
    let bits: Vec<String> = [&game.title, &game.serial, &game.rom_filename]
        .into_iter()
        .flatten()
        .map(|text| printable(text))
        .collect();
    field(indent, "game", &bits.join(", "));
    // Which system's release this is, which need not be the system that loads the save.
    if let Some(system) = &game.system {
        field(indent, "", &format!("system {}", system_name(system)));
    }
    for hash in &game.rom_hashes {
        field(indent, "", &hash.to_string());
    }
    for (resolver, id) in &game.game_id {
        field(indent, "", &format!("{resolver} = {}", printable(&id.to_string())));
    }
    // What the game ships on: its kind, then each memory it saves to.
    if let Some(medium) = &game.medium {
        field(indent, "", &format!("medium {}", medium.kind));
        for memory in medium.save.iter().flatten() {
            let width = memory.width.map_or_else(String::new, |width| format!(", {width}-bit"));
            let name: String = [&memory.part, &memory.name]
                .into_iter()
                .flatten()
                .map(|text| ", ".to_owned() + &printable(text))
                .collect();
            field(
                indent,
                "",
                &format!("saves to {} of {} bytes{width}{name}", memory.memory_type, memory.size),
            );
        }
        if let Some(clock) = &medium.clock {
            field(indent, "", &format!("clock {clock}"));
        }
        for (key, value) in &medium.kind_keys {
            field(indent, "", &format!("medium key {key} = {}", cut_diagnostic(value)));
        }
        for key in medium.extensions.keys() {
            field(indent, "", &format!("medium extension {}", describe_extension(&medium.extensions, key)));
        }
        for line in unknown_keys(&medium.unknown) {
            field(indent, "", &format!("medium unknown {line}"));
        }
    }
    // Clues none of the fields above name, such as a ROM header's revision byte.
    for key in game.extensions.keys() {
        field(indent, "", &format!("extension {}", describe_extension(&game.extensions, key)));
    }
    for line in unknown_keys(&game.unknown) {
        field(indent, "", &format!("unknown {line}"));
    }
}

/// A system slug, and the name the registry knows it by.
fn system_name(system: &one_saves::Slug) -> String {
    format!("{system} ({})", one_saves_registry::system(system.as_str()).map_or("unlisted", |s| s.name))
}

/// Integer keys from a later minor version, one `key N = value` each.
///
/// Nothing here knows what such a key means, so its value is CBOR in diagnostic notation, cut at
/// the length an extension value is.
fn unknown_keys(keys: &one_saves::UnknownKeys) -> impl Iterator<Item = String> + '_ {
    keys.iter().map(|(key, value)| format!("key {key} = {}", cut_diagnostic(value)))
}

/// A value nothing here knows how to read, in diagnostic notation, cut at the length an extension
/// value is and escaped like any other text out of the file.
fn cut_diagnostic(value: &one_saves::dcbor::CBOR) -> String {
    let text = value.diagnostic_flat();
    let text = match text.char_indices().nth(SHOWN_CHARS - 1) {
        Some((cut, _)) if text.chars().nth(SHOWN_CHARS).is_some() => format!("{}…", &text[..cut]),
        _ => text,
    };
    printable(&text)
}

/// Bytes the format keeps opaque, as the head of them in hex and how many there are.
///
/// The form a long byte string in an extension value takes, so the two read alike in one listing.
fn shown_bytes(bytes: &[u8]) -> String {
    let mut head = String::new();
    for byte in bytes.iter().take(SHOWN_BYTES) {
        write!(head, "{byte:02x}").expect("a String takes any write");
    }
    let more = if bytes.len() > SHOWN_BYTES { "…" } else { "" };
    format!("h'{head}{more}' ({} bytes)", bytes.len())
}

/// An extension key and its value on one line: the value's own line where it is typed, its CBOR
/// in diagnostic notation where it is not, cut short either way.
fn describe_extension(extensions: &one_saves::Extensions, key: &one_saves::ReverseDnsName) -> String {
    match extensions.display(key) {
        Some(value) => format!("{key} = {}", printable(&value.to_string())),
        None => key.to_string(),
    }
}

/// Text out of a bundle, made safe to write to a terminal.
///
/// A bundle is whatever file someone handed over, and a title in it can hold an escape sequence
/// that moves the cursor, retitles the window or rewrites what was printed before it. Every
/// control character is written as its escape instead, the way `{:?}` would. So is every one that
/// reorders text — the bidirectional overrides, embeddings, isolates and marks — which would let a
/// name show as something it is not, an `exe.sav` that reads as `vas.exe`.
fn printable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_control() || is_bidi_control(character) {
            out.extend(character.escape_default());
        } else {
            out.push(character);
        }
    }
    out
}

/// The format characters that change the order text is shown in.
fn is_bidi_control(character: char) -> bool {
    matches!(character, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

fn verify(path: &Path) -> Fallible {
    let bytes = std::fs::read(path)?;
    // Decoding runs every rule, every part's digest among them, all the way down.
    let bundle = Bundle::from_slice(&bytes)?;

    // Re-encoding must reproduce the file byte for byte. That is the property the content hash
    // rests on, and the one most likely to be quietly wrong.
    if bundle.to_vec()? != bytes {
        eprintln!("  this file is not the deterministic encoding of what it says");
        return Err(format!("1 problem in {}", path.display()).into());
    }
    println!("{}: ok ({} part(s))", path.display(), bundle.parts.len());
    Ok(())
}

fn hash(path: &Path) -> Fallible {
    let bytes = std::fs::read(path)?;
    // A bundle compresses nothing, so the hash of the file is its content hash, once the file is
    // known to be one.
    Bundle::from_slice(&bytes)?;
    println!("content {}", one_saves::HashValue::sha256_of(&bytes));
    Ok(())
}

fn profiles() {
    println!("{:<14} {:<18} {:<12} {:<18} SYSTEMS", "NAME", "DEVICE KIND", "APP", "CORE");
    for profile in one_saves_convert::profile::profiles() {
        let systems =
            if profile.systems.is_empty() { "(any)".to_owned() } else { profile.systems.join(", ") };
        println!(
            "{:<14} {:<18} {:<12} {:<18} {systems}",
            profile.key,
            profile.device_kind,
            profile.app.unwrap_or("-"),
            profile.core.unwrap_or("-")
        );
    }
    println!(
        "\nA dash is a name neither registry lists, which a bundle leaves out rather than invent one for.\n\
         Any of the {} apps and {} cores in the registry also works by slug or name, and --core and\n\
         --platform name the core an app ran and the firmware it ran on.",
        one_saves_registry::apps().len(),
        one_saves_registry::cores().len()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_offset_reads_in_each_spelling_and_refuses_the_rest() {
        assert_eq!(utc_offset("+09:00"), Ok(32_400));
        assert_eq!(utc_offset("-28800"), Ok(-28_800));
        // Four bytes, with a character a split at 2 would cut.
        assert!(utc_offset("+1\u{e9}1").is_err());
    }

    #[test]
    fn a_reader_is_an_app_first_and_a_core_otherwise() {
        let slugs = |name, core, system| {
            readers_of(name, core, system).map(|(app, cores)| {
                (app.map(|app| app.slug), cores.iter().map(|core| core.slug).collect::<Vec<_>>())
            })
        };
        // `mgba` is both, and someone naming what will read a file means the app.
        assert_eq!(slugs("mgba", None, None), Ok((Some("mgba"), vec!["mgba"])));
        assert_eq!(slugs("retroarch", Some("mGBA"), None), Ok((Some("retroarch"), vec!["mgba"])));
        assert_eq!(slugs("gambatte", None, None), Ok((None, vec!["gambatte"])));
        assert_eq!(slugs("Gameboy_MiSTer", None, None), Ok((None, vec!["gameboy-mister"])));
        assert_eq!(slugs("openemu", Some("gambatte"), None), Ok((Some("openemu"), vec!["gambatte"])));
        // An app that runs many, told no core, means every one it runs for the save's system.
        assert_eq!(slugs("mister", None, Some("gbc")), Ok((Some("mister"), vec!["gameboy-mister"])));
        assert_eq!(
            slugs("mister", None, Some("gb")),
            Ok((Some("mister"), vec!["gameboy-mister", "sgb-mister"]))
        );
        // And with no system to go by, it has to be told.
        assert!(slugs("retroarch", None, None).unwrap_err().contains("--core"));
        assert!(slugs("retroarch", Some("gameboy-mister"), None).unwrap_err().contains("does not run"));
        assert!(slugs("gambatte", Some("mgba"), None).is_err(), "--core is for an app");
        assert!(slugs("nonesuch", None, None).is_err());
    }

    #[test]
    fn text_from_a_bundle_cannot_drive_the_terminal() {
        assert_eq!(printable("FINAL FANTASY VII"), "FINAL FANTASY VII");
        assert_eq!(printable("ＴＥＫＫＥＮ　４"), "ＴＥＫＫＥＮ　４");
        assert_eq!(printable("\u{1b}]0;owned\u{7}\u{1b}[2J"), r"\u{1b}]0;owned\u{7}\u{1b}[2J");
        assert_eq!(printable("two\nlines\u{9b}"), r"two\nlines\u{9b}");
    }

    #[test]
    fn text_from_a_bundle_cannot_reorder_itself_either() {
        // RIGHT-TO-LEFT OVERRIDE shows `exe.sav` as `vas.exe`; every bidirectional control is
        // escaped, and nothing else outside ASCII is.
        assert_eq!(printable("save\u{202e}vas.exe"), r"save\u{202e}vas.exe");
        assert_eq!(printable("\u{2066}a\u{2069}\u{200f}\u{61c}"), r"\u{2066}a\u{2069}\u{200f}\u{61c}");
        assert_eq!(printable("ポケモン"), "ポケモン");
    }

    #[test]
    fn an_error_quoting_the_file_cannot_drive_the_terminal() {
        #[derive(Debug)]
        struct Quoting(&'static str, Option<Box<Quoting>>);
        impl std::fmt::Display for Quoting {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.0)
            }
        }
        impl std::error::Error for Quoting {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                self.1.as_deref().map(|inner| inner as &(dyn std::error::Error + 'static))
            }
        }

        let error =
            Quoting("`\u{1b}]0;owned\u{7}` is not an encoding", Some(Box::new(Quoting("\u{1b}[2J", None))));
        let report = report(&error);
        assert!(!report.contains('\u{1b}') && !report.contains('\u{7}'), "{report:?}");
        assert_eq!(report, "1saves: `\\u{1b}]0;owned\\u{7}` is not an encoding\n  caused by: \\u{1b}[2J\n");
    }

    /// A directory of this test's own, empty.
    fn scratch(name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!("1saves-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        directory
    }

    #[test]
    fn writing_refuses_whatever_is_already_there() {
        let directory = scratch("write-refuses");
        let path = directory.join("out.mcd");
        write_out(&path, b"first", false).unwrap();
        let error = write_out(&path, b"second", false).unwrap_err();
        assert!(error.to_string().contains("already exists; pass --force"), "{error}");
        assert_eq!(std::fs::read(&path).unwrap(), b"first");

        write_out(&path, b"second", true).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1, "no temporary is left behind");
    }

    #[cfg(unix)]
    #[test]
    fn writing_never_follows_a_link_planted_at_the_output() {
        // An archive extracted with its links can leave `save.srm -> somewhere` beside the bundle
        // it ships, and `extract` writes `save.srm` by default.
        let directory = scratch("write-links");
        let victim = directory.join("victim");
        let output = directory.join("save.srm");

        // Dangling: following it would create the victim.
        std::os::unix::fs::symlink(&victim, &output).unwrap();
        assert!(write_out(&output, b"payload", false).is_err());
        assert!(!victim.exists(), "the link's target was created");

        // Pointing at a file: --force replaces the link, and the file it pointed at is untouched.
        std::fs::write(&victim, b"precious").unwrap();
        write_out(&output, b"payload", true).unwrap();
        assert_eq!(std::fs::read(&victim).unwrap(), b"precious");
        assert!(std::fs::symlink_metadata(&output).unwrap().file_type().is_file());
        assert_eq!(std::fs::read(&output).unwrap(), b"payload");
    }

    #[test]
    fn a_file_beside_the_input_is_read_when_it_is_a_small_regular_file() {
        let directory = scratch("beside-regular");
        assert_eq!(read_beside(&directory.join("absent.rtc"), 64), Ok(None));

        let clock = directory.join("save.rtc");
        std::fs::write(&clock, [1, 2, 3, 4]).unwrap();
        assert_eq!(read_beside(&clock, 64), Ok(Some(vec![1, 2, 3, 4])));

        std::fs::write(&clock, [0; 65]).unwrap();
        let why = read_beside(&clock, 64).unwrap_err();
        assert!(why.contains("more than the 64"), "{why}");

        assert!(read_beside(&directory, 64).is_err(), "a directory is not a file to read");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_beside_the_input_is_not_a_link_or_a_fifo() {
        let directory = scratch("beside-special");

        // A link to a file of the user's would carry it off in a bundle they share.
        let private = directory.join("private.png");
        std::fs::write(&private, b"\x89PNG private").unwrap();
        let thumbnail = directory.join("game.state.png");
        std::os::unix::fs::symlink(&private, &thumbnail).unwrap();
        assert!(read_beside(&thumbnail, 1 << 20).unwrap_err().contains("not a regular file"));

        // A FIFO would be waited on forever, so it must be turned down without waiting for a
        // writer: it opens at once, and its handle says what it is. So must a link to one.
        let fifo = directory.join("game.rtc");
        let made = std::process::Command::new("mkfifo").arg(&fifo).status().unwrap();
        assert!(made.success());
        assert!(read_beside(&fifo, 64).unwrap_err().contains("not a regular file"));
        let linked = directory.join("other.rtc");
        std::os::unix::fs::symlink(&fifo, &linked).unwrap();
        assert!(read_beside(&linked, 64).unwrap_err().contains("not a regular file"));
    }

    /// A collection holding one save, with the save's own part's digest wrong and everything
    /// around it consistent: the file a byte flipped and resealed at the outer level makes.
    #[test]
    fn a_digest_inside_a_nested_bundle_is_checked_on_the_way_in() {
        let mut save = Bundle::new(one_saves::Header::default(), vec![Part::new(0, *b"SAVE")]);
        save.parts[0].sha256 = one_saves::HashValue::sha256_of(b"EVAS");
        let nested = Part::new(0, save.to_cbor().to_cbor_data()).kind(PartKind::Bundle);
        let bundle = Bundle::new(one_saves::Header::new(one_saves::Shape::Collection), vec![nested]);
        let error = Bundle::from_slice(&bundle.to_cbor().to_cbor_data()).unwrap_err();
        assert_eq!(error.kind(), &one_saves::ErrorKind::PayloadHashMismatch, "{error}");
    }

    fn convert_args(line: &[&str]) -> Convert {
        let Command::Convert(args) = Cli::try_parse_from(line).expect("parses").command else {
            panic!("not a convert");
        };
        *args
    }

    #[test]
    fn a_chip_s_file_names_its_system_only_when_nothing_else_does() {
        // A MiSTer runs every system, so `--from mister` leaves it to the file's own name.
        let args = convert_args(&["1saves", "convert", "--from", "mister", "Paper Mario (USA).fla"]);
        assert_eq!(system_of(&args, None, None, None, "fla", 0).as_deref(), Some("n64"));
        assert_eq!(system_of(&args, None, None, None, "sav", 0), None);
        // A `.ram` is a 64DD disk's RAM area only at a length a disk type gives it.
        assert_eq!(system_of(&args, None, None, None, "ram", 1_942_080).as_deref(), Some("n64dd"));
        assert_eq!(system_of(&args, None, None, None, "ram", 32_768), None);

        // Anything that does say comes first, down to a profile covering one system.
        let args = convert_args(&["1saves", "convert", "--system", "gba", "save.fla"]);
        assert_eq!(system_of(&args, None, None, None, "fla", 0).as_deref(), Some("gba"));
        let args = convert_args(&["1saves", "convert", "save.fla"]);
        let duckstation = one_saves_convert::profile("duckstation");
        assert_eq!(system_of(&args, None, duckstation.as_ref(), None, "fla", 0).as_deref(), Some("psx"));
    }
}
