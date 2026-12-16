//! What the interface is looking at, with no interface in it.
//!
//! A card is a [`Bundle`] whose shape is `card` and whose parts are one nested bundle per save, so
//! every operation here is a part operation: deleting a save removes a part, moving one between
//! cards moves a part, and writing back rebuilds the card's filesystem from what is left. None of
//! that is format-specific, which is the point — the same code moves a save between two VMUs and
//! between two PS2 cards, because the format already made them the same shape.
//!
//! Keeping it here rather than in the drawing means the rules can be tested without a terminal.

use std::path::{Path, PathBuf};

use one_saves::extension::{Icon, Label};
use one_saves::{Bundle, PartKind};
use one_saves_convert::card::BlankOptions;
use one_saves_convert::{CardOptions, Format, card, detect};

/// What went wrong, in terms a person reading a status line can act on.
#[derive(Debug)]
pub enum Error {
    /// The file could not be read or written.
    Io(std::io::Error),
    /// The bytes are not a card this tool knows.
    NotACard(String),
    /// A card could not be read, or could not be written back.
    Convert(one_saves_convert::Error),
    /// A save cannot go on this card, and why.
    Refused(String),
    /// The card was read out of an archive, which this does not write back into.
    ReadOnly(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::NotACard(what) => write!(f, "not a memory card this tool reads: {what}"),
            Error::Convert(e) => write!(f, "{e}"),
            Error::Refused(why) => write!(f, "{why}"),
            Error::ReadOnly(what) => write!(
                f,
                "this card was read out of {what}, and an archive is not written back into; \
                 copy the saves onto a card and write that"
            ),
        }
    }
}

impl std::error::Error for Error {}

type Result<T> = std::result::Result<T, Error>;

/// One save on a card, as a list needs it.
pub struct Entry {
    /// Where it sits among the card's parts, which is what every operation names it by.
    pub index: usize,
    /// What the console calls it, where the card said. Falls back to the filename.
    pub title: String,
    /// What the console says about it beneath the title, where there is one.
    pub detail: Option<String>,
    /// How many of the card's blocks it occupies.
    pub blocks: u64,
    /// The save's icon, in display order. A still icon is one frame.
    pub icon: Vec<IconFrame>,
}

/// One frame of a save's icon.
pub struct IconFrame {
    /// The frame, as the PNG `x.1sav.icon` carries.
    pub png: Vec<u8>,
    /// How long it shows before the next, where the format says.
    ///
    /// A GameCube varies this per frame; a PlayStation keeps no timing of its own and leaves the
    /// rate to the console, which is why this is optional rather than defaulted at the source.
    pub hold_ms: Option<u64>,
    /// The ratio the frame shows at, where the icon says: it is drawn stretched to it.
    pub aspect: Option<one_saves::Aspect>,
}

/// A card, open and possibly edited.
pub struct Card {
    /// Where it came from, and where saving writes back to.
    pub path: PathBuf,
    /// What inside an archive this came from, when it came out of one.
    ///
    /// A card opened this way is read-only. The file on disk is the archive, and writing a bare
    /// card over it would destroy everything else it held.
    pub archived: Option<String>,
    /// Which layout it is, which decides how it is written back.
    pub format: Format,
    /// The card as a bundle: parts are saves.
    bundle: Bundle,
    /// Whether it has been edited since it was opened or last written.
    dirty: bool,
    /// Whether it was started here and has not been written yet, so there is no file behind it.
    new: bool,
}

impl Card {
    /// Opens a card, detecting its layout from the bytes and the file's extension.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let bytes = std::fs::read(&path).map_err(Error::Io)?;

        // An archive is unwrapped first, so what follows sees a card either way. Either it held
        // one, or it held loose saves and one was built to carry them.
        let (bytes, extension, archived) = if one_saves_convert::archive::is_archive(&bytes) {
            let unpacked = one_saves_convert::archive::unpack(&bytes).map_err(Error::Convert)?;
            // An assembled card never existed before now, so it is named for the archive rather
            // than for a member of it; one found whole is named for the member it was.
            let what = if unpacked.assembled {
                format!("the saves in {}", path.display())
            } else {
                format!("{} in {}", unpacked.source, path.display())
            };
            (unpacked.bytes, unpacked.extension, Some(what))
        } else {
            let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_owned();
            (bytes, extension, None)
        };

        let format = detect(&bytes, &extension).map_err(|_| Error::NotACard(path.display().to_string()))?;
        let bundle = card::read(format, &bytes, &CardOptions::default()).map_err(Error::Convert)?;
        // A MiSTer NeoGeo save whose cabinet RAM holds anything is that RAM and a card, and editing
        // the card here would write it back without the RAM.
        if *bundle.shape() == one_saves::Shape::Device {
            return Err(Error::Refused(format!(
                "{} holds a cabinet's backup RAM beside its card, two things rather than one card; \
                 this edits a card on its own",
                path.display()
            )));
        }
        Ok(Self { path, archived, format, bundle, dirty: false, new: false })
    }

    /// Starts an empty card that does not exist yet, to be written where `path` says.
    ///
    /// The kind of card is what the name says — `.mcr`, `.ps2`, `.raw`, `.mpk`, `.neo` —
    /// or, for a name that says nothing, as a VMU's `.bin` does not, the kind it is opened beside.
    /// Beside a card of its own kind it is made like that one, the same size and on a GameCube
    /// the same character set, since that is the card whose saves are about to be copied onto
    /// it. Otherwise it is the kind's standard card.
    ///
    /// Nothing is written until [`save`](Self::save), so it starts out with something to write.
    pub fn create(path: impl AsRef<Path>, beside: Option<&Card>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
        let named = detect(&[], extension).ok().filter(|format| format.card_format().is_some());
        let format = named.or(beside.map(|card| card.format)).ok_or_else(|| {
            Error::Refused(format!(
                "{} is not there, and its name does not say what kind of card to start: name it \
                 .mcr, .ps2, .raw, .mpk or .neo, or open it beside a card of the kind you want",
                path.display()
            ))
        })?;
        let bytes = match beside {
            Some(card) if card.format == format => card::blank_like(&card.bundle),
            _ => card::blank(format, &BlankOptions::default()),
        }
        .map_err(Error::Convert)?;
        let bundle = card::read(format, &bytes, &CardOptions::default()).map_err(Error::Convert)?;
        Ok(Self { path, archived: None, format, bundle, dirty: true, new: true })
    }

    /// Whether the card was started here and has no file yet.
    #[must_use]
    pub fn is_new(&self) -> bool {
        self.new
    }

    /// Whether the card has been edited since it was opened or last written.
    #[must_use]
    pub fn dirty(&self) -> bool {
        self.dirty
    }

    /// The card's data area in bytes, which is not the length of a dump of it.
    #[must_use]
    pub fn capacity(&self) -> u64 {
        self.bundle.header.card.as_ref().map_or(0, |card| card.capacity)
    }

    /// The size of the unit this card allocates a save in.
    ///
    /// Registry data rather than arithmetic here. `saturn-bup` is the one format whose number does
    /// not settle the question, and no Saturn card is read by this tool.
    #[must_use]
    pub fn block_size(&self) -> u64 {
        self.format
            .card_format()
            .and_then(one_saves_registry::card_format)
            .map_or(1, |format| format.block_size as u64)
    }

    /// How many blocks the card holds in total.
    #[must_use]
    pub fn blocks(&self) -> u64 {
        self.capacity() / self.block_size().max(1)
    }

    /// How many blocks the saves on it occupy, and the console's own files beside them.
    ///
    /// Those are not saves, so they are not listed, but a PS2's network settings take room on the
    /// card all the same.
    #[must_use]
    pub fn used_blocks(&self) -> u64 {
        let block = self.block_size().max(1);
        let system: u64 = self
            .bundle
            .parts
            .iter()
            .filter(|part| part.kind == PartKind::System)
            .map(|part| (part.payload.len() as u64).div_ceil(block))
            .sum();
        self.entries().iter().map(|entry| entry.blocks).sum::<u64>() + system
    }

    /// How many blocks are left.
    #[must_use]
    pub fn free_blocks(&self) -> u64 {
        self.blocks().saturating_sub(self.used_blocks())
    }

    /// The saves on the card, in the order the directory lists them.
    #[must_use]
    pub fn entries(&self) -> Vec<Entry> {
        let block = self.block_size().max(1);
        self.bundle
            .parts
            .iter()
            .enumerate()
            .filter(|(_, part)| part.kind == PartKind::Bundle)
            .map(|(index, part)| {
                let inner = Bundle::from_slice(&part.payload).ok();
                let label = inner.as_ref().and_then(read_label);
                Entry {
                    index,
                    // What to call it, best first. A save need not have a title: a Neo Geo
                    // game writes one only if it feels like it, and Fatal Fury 2 writes a
                    // binary header instead. The serial still says which game it belongs to,
                    // which beats calling it by its position on the card.
                    title: label
                        .as_ref()
                        .map(|(title, _)| title.clone())
                        .or_else(|| part.path.as_ref().map(ToString::to_string))
                        .or_else(|| inner.as_ref().and_then(|save| save.header.game.as_ref()?.serial.clone()))
                        .unwrap_or_else(|| format!("save {index}")),
                    detail: label.and_then(|(_, detail)| detail),
                    blocks: inner.as_ref().map_or(0, |save| blocks_of(save, block)),
                    icon: inner.as_ref().map(read_icon).unwrap_or_default(),
                }
            })
            .collect()
    }

    /// Removes a save.
    pub fn remove(&mut self, index: usize) -> Result<()> {
        if index >= self.bundle.parts.len() {
            return Err(Error::Refused("no such save".into()));
        }
        self.bundle.parts.remove(index);
        self.edited();
        Ok(())
    }

    /// Marks the card changed, and drops anything the change made untrue.
    ///
    /// A `card-image` part is the card's bytes as they were — what an empty one carries instead of
    /// saves, and what a producer may keep beside them. The moment a save is added or taken away
    /// that picture is of a card that no longer exists, so carrying it on would be carrying a
    /// lie, and rebuilding from it would undo the edit.
    fn edited(&mut self) {
        self.bundle.parts.retain(|part| part.kind != PartKind::CardImage);
        self.renumber();
        self.dirty = true;
    }

    /// Empties the card, as formatting it on a console does.
    ///
    /// Every save goes, and so does whatever the card said about itself — a pak's label, a VMU's
    /// colour — which a console writes afresh too. Its size stays, and on a GameCube its character
    /// set, which a console formats with its own. Nothing is written until [`save`](Self::save).
    pub fn format(&mut self) -> Result<()> {
        let bytes = card::blank_like(&self.bundle).map_err(Error::Convert)?;
        self.bundle = card::read(self.format, &bytes, &CardOptions::default()).map_err(Error::Convert)?;
        self.dirty = true;
        Ok(())
    }

    /// Copies a save from another card onto this one.
    ///
    /// Refused where it would not fit, and where the two cards are not for the same system: a
    /// PlayStation save on a VMU is not a thing a console could read, whatever the bytes say.
    pub fn copy_from(&mut self, source: &Card, index: usize) -> Result<()> {
        let part = source.bundle.parts.get(index).ok_or_else(|| Error::Refused("no such save".into()))?;

        if self.format.system() != source.format.system() {
            return Err(Error::Refused(format!(
                "a {} save does not go on a {}",
                source.format.label(),
                self.format.label()
            )));
        }
        let blocks = (part.payload.len() as u64).div_ceil(self.block_size().max(1));
        if blocks > self.free_blocks() {
            return Err(Error::Refused(format!("needs {blocks} blocks and {} are free", self.free_blocks())));
        }

        self.bundle.parts.push(part.clone());
        self.edited();
        Ok(())
    }

    /// Rebuilds the card and writes it back, leaving the original in place until it succeeds.
    pub fn save(&mut self) -> Result<()> {
        // Before anything is rebuilt: there is nowhere for this to go.
        if let Some(what) = &self.archived {
            return Err(Error::ReadOnly(what.clone()));
        }
        let bytes = card::write(self.format, &self.bundle).map_err(Error::Convert)?;

        // Read the rebuilt card before it replaces anything. This catches a card that came out
        // corrupt; it cannot catch a writer and a reader sharing a wrong assumption, which is what
        // the vendored cards in the test suite are for.
        let check = card::read(self.format, &bytes, &CardOptions::default())
            .map_err(|e| Error::Refused(format!("the rebuilt card does not read back: {e}")))?;
        // Saves, not parts: a card may carry an image of itself beside them, and whether the
        // writer reproduces one is its business rather than evidence that a save went missing.
        let saves =
            |bundle: &Bundle| bundle.parts.iter().filter(|part| part.kind == PartKind::Bundle).count();
        if saves(&check) != saves(&self.bundle) {
            return Err(Error::Refused(format!(
                "the rebuilt card holds {} of {} saves",
                saves(&check),
                saves(&self.bundle)
            )));
        }

        // A card started here has nothing to replace, and something that has turned up at its
        // path since is not this card's to replace either, so it is created where it goes. A card
        // that was opened is replaced by renaming a finished copy over it, so a failure part-way
        // leaves the original as it was.
        if self.new {
            create(&self.path, &bytes)?;
        } else {
            let temporary = self.path.with_extension("1cards-new");
            create(&temporary, &bytes)?;
            if let Err(error) = std::fs::rename(&temporary, &self.path) {
                let _ = std::fs::remove_file(&temporary);
                return Err(Error::Io(error));
            }
        }
        self.dirty = false;
        self.new = false;
        Ok(())
    }

    /// Parts address themselves by `id`, so removing one renumbers the rest.
    fn renumber(&mut self) {
        for (index, part) in self.bundle.parts.iter_mut().enumerate() {
            part.id = index as u64;
        }
    }
}

/// Writes a file that must not exist yet, and sees its bytes onto the disk.
///
/// Creating it new is what makes this safe beside files someone else put there. The temporary a
/// card is written to sits in the card's directory under a name anyone can guess, and a card
/// often arrives in a directory an archive was extracted into: `fs::write` follows a symbolic
/// link planted at that name and writes the card over whatever it points to, and the rename then
/// moves the link over the card. Created new, the open refuses anything already at the path, a
/// link included, without following it.
///
/// Something already there is refused rather than worked around with another name: it is either a
/// write that died before it could rename, or something nobody should be writing through, and
/// either way the person at the keyboard should hear about it. One this writes and then fails to
/// finish is removed, since it is known to be this one's.
fn create(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write as _;

    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            Error::Refused(format!(
                "something is in the way at {}, where this writes the card; move it aside and write \
                 again",
                path.display()
            ))
        } else {
            Error::Io(error)
        }
    })?;
    if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(Error::Io(error));
    }
    Ok(())
}

/// How many of a card's blocks a save occupies.
///
/// Counted over what the save actually holds rather than over the part carrying it: a `bundle`
/// part's payload is the save *encoded*, header and all, which rounds up to one block more than
/// the save takes. A card allocates each of a save's files its own whole block, so the count is
/// per file rather than over their total.
///
/// A PS2 save also spends a block on the directory naming it, which this does not add: it is the
/// card's overhead rather than the save's, and a consumer comparing a save against the space it
/// would need somewhere else wants what the save is, not what a particular card spends on it.
fn blocks_of(save: &Bundle, block: u64) -> u64 {
    save.parts.iter().map(|part| (part.payload.len() as u64).div_ceil(block)).sum()
}

/// The title and detail a save calls itself, from `x.1sav.label`.
fn read_label(save: &Bundle) -> Option<(String, Option<String>)> {
    let label = save.header.extensions.get::<Label>()?;
    Some((label.title.clone(), label.detail.clone()))
}

/// The save's icon frames, from `x.1sav.icon`, in display order.
fn read_icon(save: &Bundle) -> Vec<IconFrame> {
    let Some(icon) = save.header.extensions.get::<Icon>() else { return Vec::new() };
    icon.frames
        .iter()
        .map(|frame| IconFrame { png: frame.png.clone(), hold_ms: frame.hold_ms, aspect: icon.aspect })
        .collect()
}
