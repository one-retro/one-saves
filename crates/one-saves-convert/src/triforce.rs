//! Triforce saves: what an arcade cabinet built on the GameCube keeps, as Dolphin's `Triforce` folder
//! has it.
//!
//! There are three places, and each holds a save of its own, which names [`SYSTEM`] and its place as
//! the `role` of its parts:
//!
//! - The cabinet's memory, [`Place::Cabinet`]: the baseboard's backup memory in the part `backup`, and
//!   what the game keeps in the media board's DIMM memory in `dimm`.
//! - The magnetic card a player of F-Zero AX or Mario Kart Arcade GP keeps, [`Place::MagneticCard`].
//! - The IC card a player of Virtua Striker 4, Gekitou Pro Yakyuu or The Key of Avalon does,
//!   [`Place::IcCard`]. One with several chips has a part for each, `chip-1` on.
//!
//! [`read`] makes the save of one place, or where the cabinet's memory came with cards the device they
//! are together, and [`write`](fn@write) gives back the files. [`parse_name`] says what one of
//! Dolphin's files holds, and [`file_name`] what Dolphin calls it.
//!
//! Dolphin writes a file only as far as the game has, and a short one is carried as it is. An empty
//! file is nothing saved, and so is the blank card Dolphin gives a player who has none: [`read`] leaves
//! both out.

use one_saves::{Bundle, Game, Header, Part, PartKind, Path, Shape, Slug, Source};

use crate::error::{Error, Result};

/// The system a Triforce save names, as every arcade board's does.
pub const SYSTEM: &str = "mame";

/// How long a magnetic card's track is, of which one has up to three.
const TRACK: usize = 69;

/// Where an IC card's chip keeps its serial number and how often it can still be used, which a card
/// nobody has saved to has as well.
const CHIP_OWN: core::ops::Range<usize> = 32..48;

/// The role of the cabinet's own memory.
const INTERNAL: &str = "internal";
/// The role of the magnetic card reader.
const MAGNETIC_CARD: &str = "magnetic-card";
/// What an IC card reader's role starts with, before the player's number.
const IC_CARD: &str = "ic-card-";
/// What the `path` of one of several chips on a card starts with, before its number.
const CHIP: &str = "chip-";
/// The `path` of the baseboard's backup memory.
const BACKUP: &str = "backup";
/// The `path` of the media board's DIMM memory.
const DIMM: &str = "dimm";

/// Where on a cabinet a save is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Place {
    /// The cabinet's own memory.
    Cabinet,
    /// The magnetic card in its reader.
    MagneticCard,
    /// The IC card in the reader of this player, counted from 1.
    IcCard(u8),
}

impl Place {
    /// The role the parts of a save from here have.
    #[must_use]
    pub fn role(self) -> String {
        match self {
            Place::Cabinet => INTERNAL.to_owned(),
            Place::MagneticCard => MAGNETIC_CARD.to_owned(),
            Place::IcCard(player) => format!("{IC_CARD}{player}"),
        }
    }

    /// The place a role names, or `None` for a role no place on a cabinet has.
    #[must_use]
    pub fn of_role(role: &str) -> Option<Place> {
        match role {
            INTERNAL => Some(Place::Cabinet),
            MAGNETIC_CARD => Some(Place::MagneticCard),
            _ => role.strip_prefix(IC_CARD).and_then(number).map(Place::IcCard),
        }
    }
}

/// What one file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Memory {
    /// The baseboard's backup memory.
    Backup,
    /// What the game keeps in the media board's DIMM memory.
    Dimm,
    /// A magnetic card's tracks.
    MagneticCard,
    /// A chip on an IC card.
    IcCard {
        /// Whose reader the card is in, counted from 1.
        player: u8,
        /// Which of the card's chips, counted from 1. Most cards have the one.
        chip: u8,
    },
}

impl Memory {
    /// The place this is part of.
    #[must_use]
    pub fn place(self) -> Place {
        match self {
            Memory::Backup | Memory::Dimm => Place::Cabinet,
            Memory::MagneticCard => Place::MagneticCard,
            Memory::IcCard { player, .. } => Place::IcCard(player),
        }
    }

    /// The most there is of it, which is the longest its file can be.
    #[must_use]
    pub fn capacity(self) -> usize {
        match self {
            Memory::Backup => 32 << 10,
            Memory::Dimm => 8 << 20,
            Memory::MagneticCard => 3 * TRACK,
            Memory::IcCard { .. } => 2 << 10,
        }
    }

    /// Refuses bytes that cannot be this memory's.
    fn check(self, data: &[u8]) -> Result<()> {
        if data.len() > self.capacity() {
            return Err(not_convertible(format!(
                "{} holds up to {} bytes, and this is {}",
                self.described(),
                self.capacity(),
                data.len()
            )));
        }
        if self == Memory::MagneticCard && !data.len().is_multiple_of(TRACK) {
            return Err(not_convertible(format!(
                "a magnetic card is one, two or three tracks of {TRACK} bytes, and this is {} bytes",
                data.len()
            )));
        }
        Ok(())
    }

    fn described(self) -> &'static str {
        match self {
            Memory::Backup => "a Triforce's backup memory",
            Memory::Dimm => "what a game keeps in a Triforce's DIMM memory",
            Memory::MagneticCard => "a magnetic card",
            Memory::IcCard { .. } => "a chip on an IC card",
        }
    }
}

/// One of a game's files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// What it holds.
    pub memory: Memory,
    /// Its bytes.
    pub data: Vec<u8>,
}

/// What one game has saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriforceSave {
    /// The game's ID, as Dolphin makes it from the `boot.id` in the game's image: `GGGE6E` for F-Zero
    /// AX. Not the ID in the disc's header, which games share.
    pub id: String,
    /// Its files, in any order.
    pub files: Vec<File>,
}

impl TriforceSave {
    /// The IC cards here that hold nothing but what a blank one does. [`read`] leaves them out.
    #[must_use]
    pub fn blank_cards(&self) -> Vec<Place> {
        self.places().into_iter().filter(|(_, files)| is_blank_card(files)).map(|(place, _)| place).collect()
    }

    /// The files of each place, in order, without the empty ones.
    fn places(&self) -> Vec<(Place, Vec<&File>)> {
        let mut files: Vec<&File> = self.files.iter().filter(|file| !file.data.is_empty()).collect();
        files.sort_by_key(|file| (file.memory.place(), file.memory));
        files
            .chunk_by(|a, b| a.memory.place() == b.memory.place())
            .map(|files| (files[0].memory.place(), files.to_vec()))
            .collect()
    }
}

fn is_blank_card(files: &[&File]) -> bool {
    files.iter().all(|file| {
        matches!(file.memory, Memory::IcCard { .. })
            && file.data.iter().enumerate().all(|(at, byte)| *byte == 0 || CHIP_OWN.contains(&at))
    })
}

/// What a bundle says beside the save itself.
#[derive(Debug, Clone, Default)]
pub struct TriforceOptions {
    /// What is known about the game. Its serial is always the save's [`id`](TriforceSave::id).
    pub game: Option<Game>,
    /// Who produced the bytes.
    pub source: Option<Source>,
    /// A human-readable note about the bundle.
    pub description: Option<String>,
    /// When the bundle was assembled, in whole epoch seconds.
    pub bundled_at: Option<i64>,
}

/// Whether text is a game's ID as Dolphin makes one: `G`, the last two characters of the game's code,
/// a letter for the region and two characters for the maker.
#[must_use]
pub fn is_id(text: &str) -> bool {
    let capital = |byte: &u8| byte.is_ascii_uppercase() || byte.is_ascii_digit();
    matches!(text.as_bytes(), [b'G', a, b, b'J' | b'W' | b'E' | b'P', c, d]
        if [a, b, c, d].into_iter().all(capital))
}

/// The game's ID and what the file holds, from the name Dolphin gives one of a game's files.
///
/// `None` for any other name, including the files in its `Triforce` folder that are no save: the media
/// board's settings, `backup_<id>.bin`, which it never reads back, and the deck a user writes.
///
/// ```
/// use one_saves_convert::triforce::{Memory, parse_name};
///
/// assert_eq!(parse_name("tribackup_GGGE6E.bin"), Some(("GGGE6E", Memory::Backup)));
/// assert_eq!(parse_name("tricard_GLLP6E_slot2.bin"), Some(("GLLP6E", Memory::IcCard { player: 2, chip: 1 })));
/// assert_eq!(parse_name("backup_GGGE6E.bin"), None);
/// ```
#[must_use]
pub fn parse_name(name: &str) -> Option<(&str, Memory)> {
    let (kind, rest) = name.strip_suffix(".bin")?.split_once('_')?;
    let (id, slot) = rest.split_once('_').map_or((rest, None), |(id, slot)| (id, Some(slot)));
    let memory = match (kind, slot) {
        ("tribackup", None) => Memory::Backup,
        ("tridimm", None) => Memory::Dimm,
        ("tricard", None) => Memory::MagneticCard,
        ("tricard", Some(slot)) => {
            // `slot1` is the card's first chip, `slot1b` its second.
            let slot = slot.strip_prefix("slot")?;
            let (player, chip) = match slot.as_bytes().last()? {
                letter @ b'b'..=b'z' => (&slot[..slot.len() - 1], letter - b'a' + 1),
                _ => (slot, 1),
            };
            Memory::IcCard { player: number(player)?, chip }
        }
        _ => return None,
    };
    is_id(id).then_some((id, memory))
}

/// What Dolphin calls the file of a game that holds `memory`. `None` for a chip past the 26th, which
/// it has no letter for.
#[must_use]
pub fn file_name(id: &str, memory: Memory) -> Option<String> {
    Some(match memory {
        Memory::Backup => format!("tribackup_{id}.bin"),
        Memory::Dimm => format!("tridimm_{id}.bin"),
        Memory::MagneticCard => format!("tricard_{id}.bin"),
        Memory::IcCard { player, chip: 1 } => format!("tricard_{id}_slot{player}.bin"),
        Memory::IcCard { player, chip: chip @ 2..=26 } => {
            format!("tricard_{id}_slot{player}{}.bin", char::from(b'a' + chip - 1))
        }
        Memory::IcCard { .. } => return None,
    })
}

/// A count from 1, written as it is said: no sign and no leading zero.
fn number(text: &str) -> Option<u8> {
    (text.bytes().all(|byte| byte.is_ascii_digit()) && !text.starts_with('0')).then(|| text.parse().ok())?
}

/// Reads what a game has saved: one place's save, or the device the cabinet's memory and the cards read
/// with it are.
///
/// # Errors
///
/// Files that hold nothing saved; one longer than its memory, or a magnetic card cut short; two of one
/// memory; an ID that is not one Dolphin makes; and cards of several readers with no cabinet, which are
/// no device.
pub fn read(save: &TriforceSave, options: &TriforceOptions) -> Result<Bundle> {
    if !is_id(&save.id) {
        return Err(not_convertible(format!(
            "{:?} is not a Triforce game's ID, such as GGGE6E for F-Zero AX",
            save.id
        )));
    }
    for file in &save.files {
        file.memory.check(&file.data)?;
    }
    let mut places = save.places();
    places.retain(|(_, files)| !is_blank_card(files));
    let several = places.len() > 1;
    if several && places[0].0 != Place::Cabinet {
        return Err(not_convertible(
            "several cards are a device only with the memory of the cabinet they were in; convert each card \
             on its own"
                .to_owned(),
        ));
    }

    let mut game = options.game.clone().unwrap_or_default();
    game.serial = Some(save.id.clone());
    let mut saves = Vec::with_capacity(places.len());
    for (place, files) in places {
        let header = Header::new(Shape::Save)
            .system(slug(SYSTEM))
            .game(Some(game.clone()))
            .source(options.source.clone());
        saves.push((place, Bundle::new(header, parts_of(place, &files)?)));
    }

    let mut bundle = match saves.as_mut_slice() {
        [] => return Err(not_convertible("nothing has been saved here yet".to_owned())),
        [_] => saves.remove(0).1,
        _ => {
            let mut parts = Vec::with_capacity(saves.len());
            for (id, (place, save)) in (0..).zip(&saves) {
                parts.push(
                    Part::new(id, save.to_vec()?)
                        .kind(PartKind::Bundle)
                        .role(slug(&place.role()))
                        .system(slug(SYSTEM))
                        .game(save.header.game.clone()),
                );
            }
            Bundle::new(Header::new(Shape::Device).system(slug(SYSTEM)).source(options.source.clone()), parts)
        }
    };
    bundle.header.bundled_at = options.bundled_at;
    bundle.header.description.clone_from(&options.description);
    Ok(bundle)
}

/// The parts of one place's save, from its files in order.
fn parts_of(place: Place, files: &[&File]) -> Result<Vec<Part>> {
    let mut parts = Vec::with_capacity(files.len());
    for (nth, file) in files.iter().enumerate() {
        if nth > 0 && files[nth - 1].memory == file.memory {
            return Err(not_convertible(format!("{} is here twice", file.memory.described())));
        }
        let mut part = Part::new(nth as u64, file.data.clone()).role(slug(&place.role()));
        part.path = match file.memory {
            Memory::Backup => Some(path(BACKUP)),
            Memory::Dimm => Some(path(DIMM)),
            Memory::MagneticCard => None,
            // The one chip of a card needs no telling apart.
            Memory::IcCard { chip: 1, .. } if files.len() == 1 => None,
            Memory::IcCard { chip, .. } => Some(path(&format!("{CHIP}{chip}"))),
        };
        parts.push(part);
    }
    Ok(parts)
}

/// Whether a bundle is a Triforce save, or a device of them, which [`write`](fn@write) gives back the
/// files of.
///
/// Every arcade board's save names [`SYSTEM`], so what tells these is the place their parts name and
/// the game's ID.
#[must_use]
pub fn is_triforce(bundle: &Bundle) -> bool {
    write(bundle).is_ok()
}

/// Gives back what a game saved, from the bundle [`read`] makes of it.
///
/// # Errors
///
/// A bundle that is not a Triforce save or a device of one game's.
pub fn write(bundle: &Bundle) -> Result<TriforceSave> {
    let is_ours = bundle.header.system.as_ref().is_some_and(|system| system.as_str() == SYSTEM);
    match bundle.shape() {
        Shape::Save if is_ours => write_save(bundle),
        Shape::Device if is_ours => {
            let mut whole: Option<TriforceSave> = None;
            for part in &bundle.parts {
                let role = part.role.as_ref().map_or("primary", Slug::as_str);
                let component = Bundle::from_slice(&part.payload)?;
                if *component.shape() != Shape::Save {
                    return Err(not_convertible(format!(
                        "this device's {role} component is no Triforce save"
                    )));
                }
                let mut save = write_save(&component)?;
                // The component's role is where it was; one that was read alone says the same.
                if save.files.iter().any(|file| file.memory.place().role() != role) {
                    return Err(not_convertible(format!(
                        "this device's {role} component is from another place"
                    )));
                }
                match &mut whole {
                    None => whole = Some(save),
                    Some(whole) if whole.id == save.id => whole.files.append(&mut save.files),
                    Some(whole) => {
                        return Err(not_convertible(format!(
                            "this device holds saves of two games, {} and {}",
                            whole.id, save.id
                        )));
                    }
                }
            }
            whole.ok_or_else(|| not_convertible("this device holds nothing".to_owned()))
        }
        _ => Err(not_convertible("this bundle is not a Triforce save".to_owned())),
    }
}

fn write_save(bundle: &Bundle) -> Result<TriforceSave> {
    let id = bundle
        .header
        .game
        .as_ref()
        .and_then(|game| game.serial.clone())
        .filter(|serial| is_id(serial))
        .ok_or_else(|| {
            not_convertible(
                "this save does not name a Triforce game, and its files are named for one".to_owned(),
            )
        })?;
    let mut files = Vec::with_capacity(bundle.parts.len());
    for part in bundle.parts.iter().filter(|part| part.kind == PartKind::Save) {
        let memory = memory_of(part).ok_or_else(|| {
            not_convertible(format!("part {} is no memory a Triforce cabinet or its cards have", part.id))
        })?;
        memory.check(&part.payload)?;
        files.push(File { memory, data: part.payload.clone() });
    }
    if files.is_empty() {
        return Err(not_convertible("this save holds nothing".to_owned()));
    }
    Ok(TriforceSave { id, files })
}

/// What a part of a save holds, by its role and path.
fn memory_of(part: &Part) -> Option<Memory> {
    let place = Place::of_role(part.role.as_ref()?.as_str())?;
    let name = match &part.path {
        None => None,
        Some(path) => match path.segments() {
            [name] => Some(name.as_str()),
            _ => return None,
        },
    };
    match (place, name) {
        (Place::Cabinet, Some(BACKUP)) => Some(Memory::Backup),
        (Place::Cabinet, Some(DIMM)) => Some(Memory::Dimm),
        (Place::MagneticCard, None) => Some(Memory::MagneticCard),
        (Place::IcCard(player), None) => Some(Memory::IcCard { player, chip: 1 }),
        (Place::IcCard(player), Some(name)) => {
            Some(Memory::IcCard { player, chip: name.strip_prefix(CHIP).and_then(number)? })
        }
        _ => None,
    }
}

fn not_convertible(why: String) -> Error {
    Error::NotConvertible(why)
}

fn path(name: &str) -> Path {
    Path::new([name]).expect("a name this module makes is a path")
}

fn slug(text: &str) -> Slug {
    Slug::parse(text).expect("a spec slug is well-formed")
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "GGGE6E";

    fn file(memory: Memory, data: &[u8]) -> File {
        File { memory, data: data.to_vec() }
    }

    fn save(files: Vec<File>) -> TriforceSave {
        TriforceSave { id: ID.to_owned(), files }
    }

    fn chip(player: u8, chip: u8) -> Memory {
        Memory::IcCard { player, chip }
    }

    /// The card Dolphin makes for a player with none.
    fn blank() -> Vec<u8> {
        let mut data = vec![0; 48];
        data[32..36].copy_from_slice(&[0x95, 0x71, 0x44, 0]);
        data[40..42].copy_from_slice(&[0xFF; 2]);
        data
    }

    fn read(save: &TriforceSave) -> Result<Bundle> {
        let bundle = super::read(save, &TriforceOptions::default())?;
        bundle.validate()?;
        Ok(bundle)
    }

    fn told_apart_by(bundle: &Bundle) -> Vec<(String, Option<String>)> {
        let role = |part: &Part| part.role.as_ref().unwrap().to_string();
        bundle.parts.iter().map(|part| (role(part), part.path.as_ref().map(ToString::to_string))).collect()
    }

    #[test]
    fn the_names_dolphin_gives_say_what_a_file_holds() {
        for (name, memory) in [
            ("tribackup_GGGE6E.bin", Memory::Backup),
            ("tridimm_GGGE6E.bin", Memory::Dimm),
            ("tricard_GGGE6E.bin", Memory::MagneticCard),
            ("tricard_GGGE6E_slot1.bin", chip(1, 1)),
            ("tricard_GGGE6E_slot2.bin", chip(2, 1)),
            ("tricard_GGGE6E_slot1b.bin", chip(1, 2)),
            ("tricard_GGGE6E_slot12z.bin", chip(12, 26)),
        ] {
            assert_eq!(parse_name(name), Some((ID, memory)), "{name}");
            assert_eq!(file_name(ID, memory).as_deref(), Some(name));
        }
        assert_eq!(file_name(ID, chip(1, 27)), None);
        for name in [
            "backup_GGGE6E.bin",
            "tribackup_GGGE6E.bin.bak",
            // What Dolphin falls back on when another of itself has the file, and never opens again.
            "tribackup_tmp_1804289383GGGE6E.bin",
            "tribackup_.bin",
            "tribackup_GALE01.bin.bin",
            "tridimm_GGGX6E.bin",
            "tridimm_ggge6e.bin",
            "trinetcfg.bin",
            "trinetctrl.bin",
            "triextra.bin",
            "tricard_GGGE6E_deck.json",
            "tricard_GGGE6E_slot.bin",
            "tricard_GGGE6E_slot0.bin",
            "tricard_GGGE6E_slot01.bin",
            "tricard_GGGE6E_slot1a.bin",
            "tricard_GGGE6E_slotb.bin",
            "tricard_GGGE6E_slot+1.bin",
            "tricard_GGGE6E_slot1é.bin",
            "tricard_GGGE6E_slot1_2.bin",
        ] {
            assert_eq!(parse_name(name), None, "{name}");
        }
    }

    #[test]
    fn the_cabinets_two_memories_are_one_save() {
        // Dolphin's file stops where the game's last write does, and stays that long.
        let files = vec![file(Memory::Dimm, &[2; 300]), file(Memory::Backup, &[1; 5632])];
        let bundle = read(&save(files.clone())).unwrap();
        assert_eq!(*bundle.shape(), Shape::Save);
        assert_eq!(bundle.header.system.as_ref().map(Slug::as_str), Some("mame"));
        assert_eq!(bundle.header.game.as_ref().and_then(|game| game.serial.as_deref()), Some(ID));
        let internal = |path: &str| ("internal".to_owned(), Some(path.to_owned()));
        assert_eq!(told_apart_by(&bundle), [internal("backup"), internal("dimm")]);
        assert_eq!(bundle.parts[0].payload.len(), 5632);
        let mut back = write(&bundle).unwrap();
        back.files.reverse();
        assert_eq!(back, save(files));

        // A game that keeps nothing in the DIMM memory has an empty file for it.
        let bundle = read(&save(vec![file(Memory::Backup, &[1; 64]), file(Memory::Dimm, &[])])).unwrap();
        assert_eq!(told_apart_by(&bundle), [internal("backup")]);
    }

    #[test]
    fn a_card_is_a_save_of_its_own() {
        let card = save(vec![file(Memory::MagneticCard, &[7; 207])]);
        let bundle = read(&card).unwrap();
        assert_eq!(*bundle.shape(), Shape::Save);
        assert_eq!(told_apart_by(&bundle), [("magnetic-card".to_owned(), None)]);
        assert_eq!(write(&bundle).unwrap(), card);

        let card = save(vec![file(chip(2, 1), &[7; 992])]);
        let bundle = read(&card).unwrap();
        assert_eq!(told_apart_by(&bundle), [("ic-card-2".to_owned(), None)]);
        assert_eq!(write(&bundle).unwrap(), card);
    }

    #[test]
    fn a_cards_chips_are_the_parts_of_one_save() {
        let card =
            save(vec![file(chip(1, 1), &[1; 2048]), file(chip(1, 2), &[2; 100]), file(chip(1, 3), &blank())]);
        let bundle = read(&card).unwrap();
        let of = |chip: &str| ("ic-card-1".to_owned(), Some(chip.to_owned()));
        // The third has nothing on it, and is still a chip of a card that does.
        assert_eq!(told_apart_by(&bundle), [of("chip-1"), of("chip-2"), of("chip-3")]);
        assert_eq!(write(&bundle).unwrap(), card);

        // A second chip whose first was empty is still the second.
        let bundle = read(&save(vec![file(chip(1, 1), &[]), file(chip(1, 2), &[2; 100])])).unwrap();
        assert_eq!(told_apart_by(&bundle), [of("chip-2")]);
        assert_eq!(write(&bundle).unwrap().files, [file(chip(1, 2), &[2; 100])]);
    }

    #[test]
    fn a_cabinet_and_the_cards_in_it_are_a_device_of_the_saves_each_is_alone() {
        let backup = file(Memory::Backup, &vec![1; 32768]);
        let card = file(Memory::MagneticCard, &[2; 69]);
        let player = file(chip(1, 1), &[3; 992]);
        let whole = save(vec![backup.clone(), card.clone(), player.clone()]);
        let options = TriforceOptions {
            description: Some("the whole cabinet".to_owned()),
            ..TriforceOptions::default()
        };
        let device = super::read(&whole, &options).unwrap();
        device.validate().unwrap();
        assert_eq!(*device.shape(), Shape::Device);
        assert_eq!(device.header.game, None);
        assert_eq!(device.header.description, options.description);
        let roles: Vec<_> = told_apart_by(&device).into_iter().map(|(role, _)| role).collect();
        assert_eq!(roles, ["internal", "magnetic-card", "ic-card-1"]);
        for (part, alone) in device.parts.iter().zip([backup, card, player]) {
            assert_eq!(part.payload, read(&save(vec![alone])).unwrap().to_vec().unwrap());
        }
        assert!(is_triforce(&device));
        assert_eq!(write(&device).unwrap(), whole);
    }

    #[test]
    fn a_blank_card_is_no_save() {
        let cabinet = file(Memory::Backup, &[1; 64]);
        let with_blank = save(vec![cabinet.clone(), file(chip(2, 1), &blank())]);
        assert_eq!(with_blank.blank_cards(), [Place::IcCard(2)]);
        assert_eq!(read(&with_blank).unwrap(), read(&save(vec![cabinet])).unwrap());
        assert!(read(&save(vec![file(chip(1, 1), &blank())])).unwrap_err().to_string().contains("nothing"));

        // A byte on either side of the chip's own is something a game wrote.
        for at in [31, 48] {
            let mut data = blank();
            data.resize(49, 0);
            data[at] = 1;
            let card = save(vec![file(chip(1, 1), &data)]);
            assert!(card.blank_cards().is_empty(), "{at}");
            assert!(read(&card).is_ok(), "{at}");
        }
        // Zeros in the cabinet's memory are what it holds.
        assert!(read(&save(vec![file(Memory::Backup, &[0; 64])])).is_ok());
    }

    #[test]
    fn what_is_not_one_games_save_is_refused() {
        let refused = |save: &TriforceSave| read(save).unwrap_err().to_string();
        assert!(refused(&save(vec![])).contains("nothing"));
        for (memory, len) in [
            (Memory::Backup, 32769),
            (Memory::MagneticCard, 276),
            (chip(1, 1), 2049),
            (Memory::Dimm, (8 << 20) + 1),
        ] {
            assert!(refused(&save(vec![file(memory, &vec![1; len])])).contains("holds up to"), "{memory:?}");
        }
        assert!(refused(&save(vec![file(Memory::MagneticCard, &[1; 70])])).contains("tracks"));
        let twice = vec![file(Memory::Backup, &[1]), file(Memory::Backup, &[2])];
        assert!(refused(&save(twice)).contains("twice"));
        let cards = vec![file(chip(1, 1), &[1; 64]), file(chip(2, 1), &[2; 64])];
        assert!(refused(&save(cards)).contains("on its own"));
        // The code in F-Zero AX's `boot.id`, which is only part of an ID.
        let other = TriforceSave { id: "SBGG".to_owned(), files: vec![file(Memory::Backup, &[1])] };
        assert!(refused(&other).contains("ID"));
    }

    #[test]
    fn another_arcade_boards_save_is_none_of_these() {
        let game = |serial: &str| {
            let mut game = Game::default();
            game.serial = Some(serial.to_owned());
            Some(game)
        };
        let header = || Header::new(Shape::Save).system(slug("mame")).game(game(ID));
        let backup = || Part::new(0, [1]).role(slug("internal")).path(path("backup"));
        assert!(is_triforce(&Bundle::new(header(), vec![backup()])));
        for bundle in [
            Bundle::new(header(), vec![Part::new(0, [1]).path(path("nvram"))]),
            Bundle::new(header(), vec![Part::new(0, [1]).role(slug("internal")).path(path("nvram"))]),
            Bundle::new(header(), vec![Part::new(0, [1]).role(slug("internal"))]),
            Bundle::new(header().game(None), vec![backup()]),
            Bundle::new(header().game(game("sf2ce")), vec![backup()]),
            Bundle::new(header().system(slug("gc")), vec![backup()]),
        ] {
            assert!(!is_triforce(&bundle), "{bundle:?}");
        }
    }
}
