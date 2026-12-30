//! One save on its own, as a `.gci` file holds it.

use crate::build::directory_entry;
use crate::{BLOCK, ENTRY_LEN, Error, KNOWN_SIZES, RESERVED_BLOCKS, Result, Save, u16_at};

/// The most blocks a save can have: every one the largest card leaves for saves.
const MAX_BLOCKS: usize = KNOWN_SIZES[KNOWN_SIZES.len() - 1] - RESERVED_BLOCKS;

/// Reads a save that arrived on its own rather than on a card.
///
/// A `.gci` is the save's 64-byte directory entry verbatim, then its blocks. Dolphin's GCI folder
/// keeps one per save, and most card managers export the same bytes.
///
/// The entry says how many blocks follow it, and a file holding any other number is refused, as
/// Dolphin refuses it. The entry's first block is where the save sat on the card it came off, which
/// means nothing here: a [`CardBuilder`](crate::CardBuilder) allocates blocks of its own.
pub fn read_gci(bytes: &[u8]) -> Result<Save> {
    let blocks = bytes.len().saturating_sub(ENTRY_LEN);
    if blocks == 0 || !blocks.is_multiple_of(BLOCK) {
        return Err(Error::NotAGci(format!(
            "it is {} bytes, and one is a {ENTRY_LEN}-byte entry followed by blocks of {BLOCK}",
            bytes.len()
        )));
    }
    let (entry, data) = bytes.split_at(ENTRY_LEN);
    let (claimed, held) = (usize::from(u16_at(entry, 0x38)), blocks / BLOCK);
    if claimed != held {
        return Err(Error::NotAGci(format!("its entry says {claimed} blocks and it holds {held}")));
    }
    if held > MAX_BLOCKS {
        return Err(Error::NotAGci(format!(
            "it holds {held} blocks, and no card has more than {MAX_BLOCKS}"
        )));
    }
    // What an erased entry reads as, so a card given this one would list no save there.
    if entry[..4] == [0xFF; 4] {
        return Err(Error::NotAGci("its entry is erased".into()));
    }
    Ok(Save::from_entry(0, entry, data.to_vec()))
}

/// Writes a save as a `.gci`: its directory entry, then its blocks.
///
/// Only the entry's block count is rewritten, to say what follows it. A save with no entry of its
/// own gets the one a [`CardBuilder`](crate::CardBuilder) would give it.
#[must_use]
pub fn write_gci(save: &Save) -> Vec<u8> {
    let mut out = directory_entry(save);
    out.resize(ENTRY_LEN, 0);
    let count = save.data.len().div_ceil(BLOCK);
    out[0x38..0x3A].copy_from_slice(&u16::try_from(count).unwrap_or(u16::MAX).to_be_bytes());
    out.extend_from_slice(&save.data);
    // The rest of a block a save does not fill is erased, as it is on a card.
    out.resize(ENTRY_LEN + count * BLOCK, 0xFF);
    out
}

/// Whether two directory entries name one save, so that a card holds only one of them.
///
/// A game opens its save by game code, maker code and name, and reads the name up to its first
/// NUL, so whatever follows that is not part of it. An entry too short to hold all three names
/// nothing.
#[must_use]
pub fn is_same_save(a: &[u8], b: &[u8]) -> bool {
    let name = |entry: &[u8]| -> Option<([u8; 6], Vec<u8>)> {
        let codes = entry.get(..6)?.try_into().ok()?;
        Some((codes, entry.get(0x08..0x28)?.iter().copied().take_while(|&byte| byte != 0).collect()))
    };
    name(a).is_some_and(|a| name(b) == Some(a))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CardBuilder, MemoryCard, tests::card_with};

    fn sunshine() -> Save {
        let card = card_with(64, &[("GAFE01", "super_mario_sunshine", 2)]);
        MemoryCard::parse(&card).expect("reads").into_saves().remove(0)
    }

    #[test]
    fn a_save_goes_out_as_a_gci_and_comes_back_the_same() {
        let save = sunshine();
        let gci = write_gci(&save);
        assert_eq!(gci.len(), ENTRY_LEN + 2 * BLOCK);
        assert_eq!(gci[..ENTRY_LEN], save.dirent, "the entry is the card's, verbatim");
        assert_eq!(read_gci(&gci).expect("reads"), save);
    }

    #[test]
    fn a_save_with_no_entry_gets_one_and_its_last_block_is_filled_out() {
        let save = Save { dirent: Vec::new(), data: vec![5; BLOCK + 1], ..sunshine() };
        let read = read_gci(&write_gci(&save)).expect("reads what it wrote");
        assert_eq!((read.game_code.as_str(), read.maker_code.as_str()), ("GAFE", "01"));
        assert_eq!(read.filename, "super_mario_sunshine");
        assert_eq!(read.data.len(), 2 * BLOCK);
        assert_eq!(read.data[BLOCK..BLOCK + 2], [5, 0xFF]);

        // Which is the save a card would hold, padding and all.
        let card = CardBuilder::new().add(save).build().expect("builds");
        assert_eq!(MemoryCard::parse(&card).expect("reads").saves()[0].data, read.data);
    }

    #[test]
    fn what_is_not_a_gci_is_refused() {
        let gci = write_gci(&sunshine());
        let refused = |bytes: &[u8]| match read_gci(bytes) {
            Err(Error::NotAGci(why)) => why,
            other => panic!("{other:?}"),
        };
        assert!(refused(&[]).contains("0 bytes"));
        assert!(refused(&gci[..ENTRY_LEN]).contains("64 bytes"), "an entry and no save");
        assert!(refused(&gci[..gci.len() - 1]).contains("16447 bytes"));
        assert!(refused(&gci[..ENTRY_LEN + BLOCK]).contains("says 2 blocks and it holds 1"));
        let mut erased = gci;
        erased[..4].fill(0xFF);
        assert!(refused(&erased).contains("erased"));
    }

    #[test]
    fn a_save_is_named_by_its_codes_and_its_name_up_to_the_first_nul() {
        let entry = sunshine().dirent;
        assert!(is_same_save(&entry, &entry));
        let with = |at: usize, byte: u8| {
            let mut other = entry.clone();
            other[at] = byte;
            other
        };
        assert!(is_same_save(&entry, &with(0x27, b'x')), "past the name's NUL");
        assert!(is_same_save(&entry, &with(0x28, 9)), "its date is not its name");
        assert!(!is_same_save(&entry, &with(0x03, b'P')), "another region's");
        assert!(!is_same_save(&entry, &with(0x05, b'2')), "another maker's");
        assert!(!is_same_save(&entry, &with(0x08, b'S')), "another name");
        assert!(!is_same_save(&[], &[]));
    }
}
