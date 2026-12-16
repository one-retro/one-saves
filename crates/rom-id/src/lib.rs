//! Identify a cartridge ROM dump: which system it is for, what its header says, and the hardware on
//! its cartridge.
//!
//! The cartridge counterpart of `disc-id`. A ROM's extension is a weak witness — `.bin` is half a
//! dozen systems, and a renamed file is any of them — but most consoles check something in the ROM
//! before they run it: a logo, a magic word, a checksum. This crate reads those, from a few fixed
//! places, and answers with the system, the title and code the header carries, and what the
//! cartridge holds besides the ROM: its save memory and its clock chip, which is what a save
//! manager needs to know to read the save beside it.
//!
//! ```
//! # let rom = vec![0u8; 0x8000];
//! if let Some(id) = rom_id::identify_bytes(Some("Tetris (World).gb"), &rom) {
//!     println!("{} ({:?})", id.system.slug, id.evidence);
//! }
//! ```
//!
//! # Two kinds of evidence
//!
//! A header the console checks settles the system, whatever the file is called:
//! [`Evidence::Header`]. Some consoles check nothing — an Atari 2600 or a PC Engine runs whatever is
//! mapped in — so their dumps say nothing about themselves, and the name is all there is:
//! [`Evidence::Name`], from the extension and, where the extension is shared, the folder the file
//! sits in. A caller filing a save on its own can insist on a header; one listing a library can
//! take either. When neither settles the system the answer is [`None`], never a guess.
//!
//! # I/O is the caller's
//!
//! Nearly every header this crate reads sits at one of a few fixed places near the start of the
//! file or at its very end, and which ones depends only on the file's length. So
//! [`Probe::windows`] lists them up front, a caller reads them however it reads — blocking, async,
//! out of an archive, over the network — and [`Probe::identify`] decides. They come to a few
//! kilobytes, whatever the ROM's size. A few headers send their reader further, to a place the
//! first bytes name, such as the instruction a SNES ROM's reset vector points at. So after a
//! caller supplies the windows, `windows` lists the bytes the readers looked for and missed. The
//! caller reads those too, until it lists none. [`identify_file`] does the reading for a caller
//! holding a [`RomFile`], and [`identify_bytes`] for one holding the whole ROM.
//!
//! # Every field of a header
//!
//! Identification reads each header with the [`headers`] module's reader for it. That reader
//! reads all of its fields, padding and checksums included, into a type per header format, which
//! gives its bytes back as it read them. The system, title, game code, save memory and clock an answer
//! carries are that type's, by the rules its kind's page gives, so the answer and the type cannot
//! disagree. With the `medium` feature, each type turns into the Universal Saves Format's
//! `medium`, the cartridge's description as its kind's page defines it, by the same rules.
//!
//! # Excerpts
//!
//! A save state can point at bytes of the ROM it does not hold, such as a SNES's HDMA tables. The
//! [`excerpt`] module finds those bytes and shapes them as the format's `excerpt` parts carry
//! them.

use std::borrow::Cow;
use std::cell::RefCell;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;

pub mod excerpt;
mod header;
pub mod headers;
pub mod n64;
mod name;
pub mod nds;
#[cfg(feature = "pico8")]
pub mod pico8;
mod source;

use source::{MAX_ROUNDS, View, slice};

pub use header::gba_save;
pub use name::candidates;
pub use one_saves_registry::System;

/// What a ROM turned out to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RomId {
    /// The system whose console runs this ROM, as the registry names it.
    pub system: System,
    /// How the system was told.
    pub evidence: Evidence,
    /// The title as the header spells it, which is often padded and shouty. `None` where the
    /// console's header has no title, and always for [`Evidence::Name`].
    pub title: Option<String>,
    /// The product code out of the header, where the console has one: a GBA's `AXVE`, an N64's
    /// `NSME`.
    pub serial: Option<String>,
    /// The mask ROM version the header states, where it states one.
    pub revision: Option<u8>,
    /// What the cartridge carries besides the ROM, as far as the header says.
    pub cartridge: Cartridge,
    /// The bytes of the file that are the ROM itself, which is what a catalog such as No-Intro
    /// hashes: everything but a dumper's or copier's header in front of it.
    pub payload: Range<u64>,
    /// How the file's bytes relate to the order the console reads them in.
    pub byte_order: ByteOrder,
}

/// How a ROM's system was told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Evidence {
    /// A header the console itself checks, or a dumper's container that names the system.
    Header,
    /// The file's name alone: its extension, narrowed by its folder where the extension is shared.
    /// What a headerless system's dump has to go on, and what a dump whose header does not parse
    /// falls back to.
    Name,
}

/// How a ROM file's bytes relate to the order the console reads them in.
///
/// Only Nintendo 64 dumps come in more than one: a cartridge is 16-bit words, and dumpers have
/// shipped them in all three orders. A catalog hashes the console's order, [`Native`](Self::Native).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ByteOrder {
    /// The console's own order. A `.z64`.
    #[default]
    Native,
    /// Each pair of bytes swapped. A `.v64`.
    Swapped16,
    /// Each four bytes reversed. A `.n64`.
    Swapped32,
}

/// What a cartridge carries besides its ROM.
///
/// Read from the header, by the rules its kind's page gives, or for the consoles that do not say,
/// an N64 and a DS among them, from the game's product code. `None` in a field means the header
/// does not say, which for most systems is all a header ever says about either.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cartridge {
    /// The memory that keeps the game's saves while the console is off, one entry for each chip,
    /// in the order the kind's page gives: a Game Boy MBC6's SRAM, then its flash. Empty where the
    /// header says the cartridge keeps no save, and `None` where it does not say.
    pub save: Option<Vec<Save>>,
    /// The real-time clock chip, when there is one.
    pub clock: Option<Clock>,
}

/// A cartridge's save memory: one chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Save {
    /// What kind of memory it is.
    pub kind: SaveKind,
    /// Its size in bytes, when the header states it. A chip of 4-bit cells counts each cell as one,
    /// so an MBC2's 512 cells are 512.
    pub size: Option<u32>,
    /// The byte lane of a 16-bit bus it sits on, for memory wired to one lane alone: most Mega
    /// Drive SRAM, on the odd one. `None` for memory as wide as its bus.
    pub lane: Option<Lane>,
    /// The chip's part number, where the board settles it: a Lynx cartridge's `93C46`, an MBC7's
    /// `93LC56`.
    pub part: Option<&'static str>,
    /// The bits in one cell, where that is not 8: 4 for an MBC2's RAM, 16 for an MBC7's EEPROM.
    pub width: Option<u8>,
}

impl Save {
    /// A chip of `kind`, `size` bytes, as wide as its bus, with no part number.
    #[must_use]
    pub const fn new(kind: SaveKind, size: u32) -> Save {
        Save { kind, size: Some(size), lane: None, part: None, width: None }
    }

    /// A chip of `kind` whose size the header does not state.
    #[must_use]
    pub const fn of_unknown_size(kind: SaveKind) -> Save {
        Save { kind, size: None, lane: None, part: None, width: None }
    }

    /// The same chip, with its part number.
    #[must_use]
    pub const fn part(self, part: &'static str) -> Save {
        Save { part: Some(part), ..self }
    }

    /// The same chip, with `width` bits in a cell.
    #[must_use]
    pub const fn width(self, width: u8) -> Save {
        Save { width: Some(width), ..self }
    }
}

/// One byte lane of a 16-bit bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    /// The odd addresses, the low byte of each word on a big-endian bus.
    Odd,
    /// The even addresses.
    Even,
}

/// A kind of save memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveKind {
    /// Static RAM, kept by a battery.
    Sram,
    /// EEPROM, which keeps its contents without one.
    Eeprom,
    /// Flash memory.
    Flash,
    /// NAND flash, which a DS card carries beside its ROM and a game reaches through commands of
    /// its own: WarioWare D.I.Y. and Jam with the Band.
    Nand,
}

/// A cartridge's real-time clock chip, one for each chip key the Universal Saves Format defines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clock {
    /// An MBC3 or MBC30 with its timer: Pokémon Gold, Silver and Crystal.
    Mbc3,
    /// The clock in a Hudson HuC-3: the Robopon games.
    Huc3,
    /// The Toshiba TC8521 on the Bandai TAMA5 board, which only the Tamagotchi game uses.
    Tc8521,
    /// The TPP1 mapper's clock, when the header asks for it.
    Tpp1,
    /// The Seiko S-3511A, on a GBA cartridge or behind a WonderSwan's Bandai 2003 mapper.
    S3511a,
    /// The Sharp S-RTC in Daikaijuu Monogatari II.
    Srtc,
    /// The Epson RTC-4513 beside the SPC7110 in Tengai Makyou Zero.
    Rtc4513,
    /// The clock an N64 cartridge answers on the Joybus: Doubutsu no Mori, or a homebrew ROM whose
    /// header asks for it.
    Joybus,
}

impl Clock {
    /// The extension key a bundle carries this chip's state under.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Clock::Mbc3 => "x.1sav.rtc.mbc3",
            Clock::Huc3 => "x.1sav.rtc.huc3",
            Clock::Tc8521 => "x.1sav.rtc.tc8521",
            Clock::Tpp1 => "x.1sav.rtc.tpp1",
            Clock::S3511a => "x.1sav.rtc.s3511a",
            Clock::Srtc => "x.1sav.rtc.srtc",
            Clock::Rtc4513 => "x.1sav.rtc.rtc4513",
            Clock::Joybus => "x.1sav.rtc.joybus",
        }
    }

    /// The chip's slug, as a `medium`'s `clock` names it: the key's last part.
    #[cfg_attr(not(feature = "medium"), allow(dead_code, reason = "only a medium names a clock by its slug"))]
    pub(crate) fn slug(self) -> &'static str {
        self.key().trim_start_matches("x.1sav.rtc.")
    }
}

/// The few reads identifying a ROM takes, gathered by a caller that does its own I/O.
///
/// Ask [`windows`](Probe::windows) for the ranges to read, [`supply`](Probe::supply) them, and ask
/// again, until it lists none. The first round is the fixed places a header can sit. A later one
/// is the bytes a header sent its reader to, such as the instruction a SNES ROM's reset vector
/// points at, which only the first round's bytes say where to find. Then
/// [`identify`](Probe::identify) answers as [`identify_bytes`] does for the whole file.
///
/// ```
/// let rom = vec![0u8; 0x8000];
/// let mut probe = rom_id::Probe::new(rom.len() as u64);
/// loop {
///     let windows = probe.windows();
///     if windows.is_empty() {
///         break;
///     }
///     for window in windows {
///         let range = window.start as usize..window.end as usize;
///         probe.supply(window.start, rom[range].to_vec());
///     }
/// }
/// assert_eq!(probe.identify(None), rom_id::identify_bytes(None, &rom));
/// ```
///
/// A caller that reads one round and stops still gets an answer, from the fixed places alone. It
/// names the same system, and differs only where a header's details lie past them: a SNES ROM
/// whose header could sit at two places, which the reset vector decides between, and a Game Boy
/// MBC1 multicart.
#[derive(Debug, Clone)]
pub struct Probe {
    len: u64,
    /// The bytes supplied, each run at its offset, sorted and apart.
    reads: Vec<(u64, Vec<u8>)>,
    /// Every range [`windows`](Probe::windows) has listed.
    asked: Vec<Range<u64>>,
    /// How many times [`windows`](Probe::windows) has been asked.
    rounds: u32,
}

impl Probe {
    /// A probe of a file `len` bytes long, holding nothing yet.
    #[must_use]
    pub fn new(len: u64) -> Self {
        Probe { len, reads: Vec::new(), asked: Vec::new(), rounds: 0 }
    }

    /// The ranges of the file to read next, clipped to the file, sorted and merged where they
    /// touch: first every place a header this crate knows can sit, a few kilobytes in all, then the
    /// bytes the headers found there sent their readers to. Empty once the readers have every byte
    /// they look at, which is when to [`identify`](Probe::identify).
    ///
    /// No range is listed twice, so a loop that reads until this is empty ends even where a read
    /// cannot be made. A range left unsupplied is a header's bytes not found. After a few rounds,
    /// which no real dump needs, it lists nothing more.
    pub fn windows(&mut self) -> Vec<Range<u64>> {
        if self.rounds >= MAX_ROUNDS {
            return Vec::new();
        }
        let mut wanted = if self.rounds == 0 { self.unread(header::windows(self.len)) } else { Vec::new() };
        if wanted.is_empty() {
            wanted = self.unread(self.missed());
        }
        self.rounds += 1;
        self.asked.extend(wanted.iter().cloned());
        wanted
    }

    /// Hands over bytes read from `offset`. Anything short of a window, or past it, is fine: a
    /// header the reads do not cover is a header not found.
    pub fn supply(&mut self, offset: u64, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        self.reads.push((offset, bytes));
        self.reads.sort_by_key(|(start, _)| *start);
        // Join runs that overlap or touch, so a lookup spanning two supplies finds its bytes.
        let mut joined: Vec<(u64, Vec<u8>)> = Vec::with_capacity(self.reads.len());
        for (start, bytes) in std::mem::take(&mut self.reads) {
            match joined.last_mut() {
                Some((last, run)) if start <= *last + run.len() as u64 => {
                    let overlap = usize::try_from(*last + run.len() as u64 - start).unwrap_or(usize::MAX);
                    run.extend_from_slice(bytes.get(overlap..).unwrap_or_default());
                }
                _ => joined.push((start, bytes)),
            }
        }
        self.reads = joined;
    }

    /// What the file is, from its name and the bytes supplied.
    #[must_use]
    pub fn identify(&self, name: Option<&str>) -> Option<RomId> {
        identify_view(name, self.view(None))
    }

    /// The bytes supplied, as the parsers read them, noting the lookups they miss in `missed`.
    fn view<'a>(&'a self, missed: Option<&'a RefCell<Vec<Range<u64>>>>) -> View<'a> {
        View { len: self.len, whole: None, reads: &self.reads, missed }
    }

    /// Every lookup inside the file the parsers make and the bytes supplied do not answer. Each
    /// parser runs, not just the first that holds, since the file's name decides which answers.
    fn missed(&self) -> Vec<Range<u64>> {
        let missed = RefCell::new(Vec::new());
        let view = self.view(Some(&missed));
        for (_, parse) in header::PARSERS {
            let _ = parse(view, &[]);
        }
        missed.into_inner()
    }

    /// `ranges` clipped to the file, less what was supplied and what was asked for already,
    /// sorted and merged.
    fn unread(&self, ranges: Vec<Range<u64>>) -> Vec<Range<u64>> {
        let had = self.reads.iter().map(|(start, bytes)| *start..*start + bytes.len() as u64);
        let had: Vec<Range<u64>> = had.chain(self.asked.iter().cloned()).collect();
        let mut left: Vec<Range<u64>> = Vec::new();
        for range in ranges {
            let mut pieces: Vec<Range<u64>> = Vec::with_capacity(2);
            pieces.push(range.start.min(self.len)..range.end.min(self.len));
            for done in &had {
                pieces = pieces.into_iter().flat_map(|piece| without(piece, done)).collect();
            }
            left.extend(pieces.into_iter().filter(|piece| !piece.is_empty()));
        }
        merged(left)
    }
}

/// `range` less `cut`: none, one or two pieces.
fn without(range: Range<u64>, cut: &Range<u64>) -> Vec<Range<u64>> {
    if cut.end <= range.start || cut.start >= range.end {
        return vec![range];
    }
    [range.start..cut.start, cut.end..range.end].into_iter().filter(|piece| !piece.is_empty()).collect()
}

/// `ranges` sorted, and merged where they overlap or touch.
pub(crate) fn merged(mut ranges: Vec<Range<u64>>) -> Vec<Range<u64>> {
    ranges.retain(|range| !range.is_empty());
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<u64>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

/// A file a ROM can be identified from: something with a length that can be read at an offset.
///
/// Implemented for a byte slice, for [`std::fs::File`], and through [`Seekable`] for anything
/// [`Read`] and [`Seek`]. A caller with a source of its own — an entry in an archive, a file on a
/// remote — implements the two methods, and [`identify_file`] asks it for a few kilobytes, more
/// only where a header points further.
pub trait RomFile {
    /// The file's length in bytes.
    fn size(&mut self) -> io::Result<u64>;
    /// Fills `buf` from `offset`. Never asked for bytes past the length [`size`](Self::size) gave.
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()>;
}

impl RomFile for [u8] {
    fn size(&mut self) -> io::Result<u64> {
        Ok(self.len() as u64)
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let bytes = slice(self, offset, buf.len()).ok_or(io::ErrorKind::UnexpectedEof)?;
        buf.copy_from_slice(bytes);
        Ok(())
    }
}

impl RomFile for std::fs::File {
    fn size(&mut self) -> io::Result<u64> {
        Ok(self.metadata()?.len())
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        Seekable(self).read_at(offset, buf)
    }
}

/// Anything [`Read`] and [`Seek`], as a [`RomFile`]: a [`Cursor`](std::io::Cursor), a buffered
/// file, a decompressor that can seek.
#[derive(Debug)]
pub struct Seekable<R>(pub R);

impl<R: Read + Seek> RomFile for Seekable<R> {
    fn size(&mut self) -> io::Result<u64> {
        let here = self.0.stream_position()?;
        let end = self.0.seek(SeekFrom::End(0))?;
        self.0.seek(SeekFrom::Start(here))?;
        Ok(end)
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        self.0.seek(SeekFrom::Start(offset))?;
        self.0.read_exact(buf)
    }
}

/// What a ROM file is, read through [`RomFile`].
///
/// `name` is the file's name or path, which is what settles a headerless dump. Reads only the
/// windows [`Probe::windows`] lists, round after round until it lists none, and answers as
/// [`identify_bytes`] does for the whole file.
pub fn identify_file<F: RomFile + ?Sized>(name: Option<&str>, file: &mut F) -> io::Result<Option<RomId>> {
    let mut probe = Probe::new(file.size()?);
    loop {
        let windows = probe.windows();
        if windows.is_empty() {
            break;
        }
        for window in windows {
            let len = usize::try_from(window.end - window.start).expect("a window is a few kilobytes");
            let mut buf = vec![0; len];
            file.read_at(window.start, &mut buf)?;
            probe.supply(window.start, buf);
        }
    }
    Ok(probe.identify(name))
}

/// The bytes of a ROM that a catalog such as No-Intro hashes: its [`payload`](RomId::payload),
/// put in the console's own [byte order](RomId::byte_order), and a 64DD disk in the form of its
/// retail dump, which is the form the Universal Saves Format hashes it in too.
///
/// Borrowed where the file already is that, which is most of the time.
#[must_use]
pub fn catalogued<'a>(id: &RomId, rom: &'a [u8]) -> Cow<'a, [u8]> {
    let start = usize::try_from(id.payload.start).unwrap_or(usize::MAX).min(rom.len());
    let end = usize::try_from(id.payload.end).unwrap_or(usize::MAX).clamp(start, rom.len());
    let payload = &rom[start..end];
    if id.system == one_saves_registry::systems::N64DD
        && let Ok(retail) = n64dd_disk::Disk::parse(payload).and_then(|disk| disk.to_retail())
    {
        return retail;
    }
    match id.byte_order {
        ByteOrder::Native => Cow::Borrowed(payload),
        ByteOrder::Swapped16 => Cow::Owned(swapped::<2>(payload)),
        ByteOrder::Swapped32 => Cow::Owned(swapped::<4>(payload)),
    }
}

/// Each run of `N` bytes reversed, and a tail too short for one left as it is.
fn swapped<const N: usize>(bytes: &[u8]) -> Vec<u8> {
    let (runs, tail) = bytes.as_chunks::<N>();
    runs.iter().flat_map(|run| run.iter().rev()).chain(tail).copied().collect()
}

/// What a ROM is, from the whole of it in memory.
#[must_use]
pub fn identify_bytes(name: Option<&str>, rom: &[u8]) -> Option<RomId> {
    identify_view(name, View::whole(rom))
}

/// The names a ROM keeps its saves under, for a system whose saves are named for the game rather
/// than for the ROM's file.
///
/// Most systems keep a save beside its ROM, or under the ROM's own name, so the ROM is all a save
/// manager needs to place one. Some do not: a PICO-8 cart saves under the id it passes to
/// `cartdata()`, in a folder every cart shares, and only the cart's code says which ids those are.
/// This is what the ROM says, so a save already held under one of those names can be put where the
/// game will find it before the game has ever saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveNames {
    /// The system whose saves these are.
    pub system: System,
    /// The names, each once, in the order the ROM first gives them.
    pub names: Vec<String>,
    /// The other ROMs this one runs, by the name it gives them, whose saves it keeps with its own
    /// where a runtime keeps a file per ROM: the P8 core runs a cart that `load()`s another with the
    /// first cart's save file. [`SaveNames::loaded`] finds each among the files beside it.
    pub loads: Vec<String>,
}

impl SaveNames {
    /// Which of `file_names`, the ROMs in this one's folder, the request `request` from
    /// [`loads`](Self::loads) runs.
    #[must_use]
    pub fn loaded<'a>(&self, request: &str, file_names: &'a [String]) -> Option<&'a String> {
        #[cfg(feature = "pico8")]
        if self.system.slug == "pico-8" {
            return pico8::load_target(request, file_names);
        }
        let _ = (request, file_names);
        None
    }
}

/// Whether a ROM named `name` keeps its saves under names its contents give and this build reads
/// them ([`save_names`]), which is to say its saves are not found by the ROM's own file name. Asked
/// of the name alone, so a caller can tell which ROMs to read before reading any. A PICO-8 cart in a
/// picture, `.p8.png`, is one only with the `pico8-png` feature.
#[must_use]
pub fn names_its_saves(name: &str) -> bool {
    #[cfg(feature = "pico8")]
    if pico8::reads_cart_named(name) {
        return true;
    }
    let _ = name;
    false
}

/// What `rom`, a ROM named `name`, says about the names its saves are kept under; `None` for a ROM
/// of a system whose saves are named for the ROM, and for one that cannot be read.
///
/// The name says which kind of ROM to read it as. A system answers here only with the feature
/// that reads it on: PICO-8 with `pico8`, and a PICO-8 cart in a picture with `pico8-png` as well.
#[must_use]
pub fn save_names(name: &str, rom: &[u8]) -> Option<SaveNames> {
    #[cfg(feature = "pico8")]
    if pico8::reads_cart_named(name) {
        let cart = pico8::read(rom).ok()?;
        let system = *one_saves_registry::system("pico-8").expect("the registry lists PICO-8");
        return Some(SaveNames { system, names: cart.ids, loads: cart.loads });
    }
    let _ = (name, rom);
    None
}

/// The decision itself: the first header that holds, else the name.
///
/// A strong header settles the system against anything the name says. A weak one — two bytes, or
/// a footer with nothing but its shape to check — counts only where the name does not point
/// elsewhere, so a `.a26` that happens to open with ColecoVision's magic stays a 2600.
fn identify_view(name: Option<&str>, view: View<'_>) -> Option<RomId> {
    let named = name.map(candidates).unwrap_or_default();
    for (strength, parse) in header::PARSERS {
        let Some(found) = parse(view, &named) else { continue };
        if *strength == header::Strength::Weak && !named.is_empty() && !named.contains(&found.system) {
            continue;
        }
        return Some(found);
    }
    match named.as_slice() {
        [only] => Some(RomId {
            system: *only,
            evidence: Evidence::Name,
            title: None,
            serial: None,
            revision: None,
            cartridge: Cartridge::default(),
            payload: 0..view.len,
            byte_order: ByteOrder::Native,
        }),
        _ => None,
    }
}
