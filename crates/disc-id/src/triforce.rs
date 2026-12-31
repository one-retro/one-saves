//! A Triforce arcade game's disc, told apart from a GameCube's.
//!
//! The Triforce is an arcade board built on the GameCube, and its games' images open with a
//! GameCube disc's header, magic word and all. The ID in that header is no use either: several
//! games can share one. What says a disc is a Triforce's is a file at its root, `boot.id`, which
//! opens with `BTID` and holds the game's code, region and maker. The disc's file table says where
//! it is, which on real discs is from 5 to 130 MB in.
//!
//! The ID here is the one Dolphin builds out of `boot.id` and names a game's save files by, which is
//! what the specification has a bundle carry as the game's `serial`.

use std::borrow::Cow;
use std::io::{self, Read, Seek, SeekFrom};

use one_saves_registry::systems;

use crate::{DiscId, nintendo, sector};

/// Where the disc header says the file table is: its offset, then its length.
const FILE_TABLE: usize = 0x424;
/// An entry of the file table: a type and the name's offset, then two numbers the type gives a
/// meaning to.
const ENTRY: usize = 12;
/// The name of the file to find, with the NUL that ends it in the table.
const NAME: &[u8] = b"boot.id\0";
/// The first bytes of a `boot.id`.
const MAGIC: &[u8] = b"BTID";
/// Where `boot.id` keeps the game's code, four characters.
const CODE: usize = 0x30;
/// Where it keeps the region, one byte.
const REGION: usize = 0x38;
/// Where it keeps the maker's name.
const MAKER: usize = 0x60;

/// Identify a Triforce game's image, or `None` for any other.
///
/// `head` is the image's opening bytes, however many are held, and `reader` is the image itself,
/// which starts at `base`. What `head` holds is not read again.
pub(crate) fn identify<R: Read + Seek>(mut reader: R, base: u64, head: &[u8]) -> io::Result<Option<DiscId>> {
    if nintendo(head).is_none_or(|id| id.system != systems::GC) {
        return Ok(None);
    }
    let (Some(at), Some(len)) = (word(head, FILE_TABLE), word(head, FILE_TABLE + 4)) else {
        return Ok(None);
    };
    // A real table is a few hundred kilobytes. One said to be longer than this crate ever buffers
    // is not read.
    if len as usize > sector::MAX_PREFIX {
        return Ok(None);
    }
    let table = read_at(&mut reader, base, head, at, len as usize)?;
    let Some(at) = find(&table) else { return Ok(None) };
    let boot_id = read_at(&mut reader, base, head, at, MAKER + 1)?;
    if !boot_id.starts_with(MAGIC) {
        return Ok(None);
    }
    Ok(Some(DiscId { system: systems::MAME, serial: serial(head, &boot_id) }))
}

/// A big-endian word.
fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// `len` bytes of the image from `at`, or as many as it has.
fn read_at<'a, R: Read + Seek>(
    reader: &mut R,
    base: u64,
    head: &'a [u8],
    at: u32,
    len: usize,
) -> io::Result<Cow<'a, [u8]>> {
    let start = at as usize;
    if let Some(held) = start.checked_add(len).and_then(|end| head.get(start..end)) {
        return Ok(Cow::Borrowed(held));
    }
    let mut bytes = Vec::new();
    if let Some(at) = base.checked_add(u64::from(at)) {
        reader.seek(SeekFrom::Start(at))?;
        // Grown as it is read, since the length is the image's say.
        reader.take(len as u64).read_to_end(&mut bytes)?;
    }
    Ok(Cow::Owned(bytes))
}

/// Where the file table says the root's `boot.id` is.
///
/// The first entry is the root, whose second number is how many entries there are; the names come
/// after the last. A file's first number is its offset on the disc. A folder's second is the entry
/// after everything in it, so what a folder holds is stepped over.
fn find(table: &[u8]) -> Option<u32> {
    let count = word(table, 8)? as usize;
    let names = count.checked_mul(ENTRY)?;
    let mut index = 1;
    while index < count {
        let entry = table.get(index * ENTRY..(index + 1) * ENTRY)?;
        if entry[0] != 0 {
            // A folder that ends at or before itself would be walked for ever.
            index = (word(entry, 8)? as usize).max(index + 1);
            continue;
        }
        let name = names.checked_add((word(entry, 0)? & 0x00FF_FFFF) as usize)?;
        let name = name.checked_add(NAME.len()).and_then(|end| table.get(name..end));
        if name.is_some_and(|name| name.eq_ignore_ascii_case(NAME)) {
            return word(entry, 4);
        }
        index += 1;
    }
    None
}

/// The ID Dolphin builds: `G`, the last two characters of the game's code, a letter for the region
/// and two characters for the maker. `None` where any is not a capital or a digit.
fn serial(head: &[u8], boot_id: &[u8]) -> Option<String> {
    let code = boot_id.get(CODE + 2..CODE + 4)?;
    let region = match boot_id.get(REGION)? {
        0x08 => b'W',
        0x0C => b'P',
        0x0E => b'E',
        // 0x02 is Japan's, and Dolphin takes any other for it.
        _ => b'J',
    };
    let maker = match boot_id.get(MAKER)? {
        // SEGA CORPORATION, and its studio Hitmaker.
        b'S' | b'H' => b"6E",
        // NAMCO CORPORATION.
        b'N' => b"82",
        // Dolphin falls back to the disc header's.
        _ => head.get(4..6)?,
    };
    let id = [b'G', code[0], code[1], region, maker[0], maker[1]];
    id.iter()
        .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
        .then(|| id.iter().map(|&byte| char::from(byte)).collect())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::{identify_bytes, identify_prefix, identify_seekable};

    /// Where the made images keep `boot.id`: past what is ever buffered, as on a real disc.
    const FAR: u32 = 5 << 20;

    /// A file table of these entries: a folder and how many of the entries after it are in it, or a
    /// file and its offset.
    fn table(entries: &[(&str, Option<u32>, u32)]) -> Vec<u8> {
        let count = u32::try_from(entries.len() + 1).unwrap();
        let mut table = [&[1, 0, 0, 0, 0, 0, 0, 0][..], &count.to_be_bytes()].concat();
        let mut names = Vec::new();
        for (index, (name, folder, at)) in (1u32..).zip(entries) {
            let name_at = u32::try_from(names.len()).unwrap();
            let kind = u32::from(folder.is_some()) << 24;
            table.extend((kind | name_at).to_be_bytes());
            table.extend(at.to_be_bytes());
            table.extend(folder.map_or(480, |holds| index + 1 + holds).to_be_bytes());
            names.extend(name.bytes().chain([0]));
        }
        table.extend(names);
        table
    }

    fn boot_id(code: [u8; 4], region: u8, maker: &[u8]) -> Vec<u8> {
        let mut file = vec![0; 480];
        file[..4].copy_from_slice(MAGIC);
        file[CODE..CODE + 4].copy_from_slice(&code);
        file[REGION] = region;
        file[MAKER..MAKER + maker.len()].copy_from_slice(maker);
        file
    }

    /// An image with F-Zero AX's disc header, `table` at `table_at`, and `file` at `file_at`.
    fn image(table_at: u32, table: &[u8], file_at: u32, file: &[u8]) -> Vec<u8> {
        let mut image = vec![0; (file_at as usize + file.len()).max(table_at as usize + table.len())];
        image[..6].copy_from_slice(b"GFZJ8P");
        image[0x1C..0x20].copy_from_slice(&0xC233_9F3Du32.to_be_bytes());
        image[FILE_TABLE..FILE_TABLE + 4].copy_from_slice(&table_at.to_be_bytes());
        let len = u32::try_from(table.len()).unwrap();
        image[FILE_TABLE + 4..FILE_TABLE + 8].copy_from_slice(&len.to_be_bytes());
        image[table_at as usize..][..table.len()].copy_from_slice(table);
        image[file_at as usize..][..file.len()].copy_from_slice(file);
        image
    }

    fn seek(image: &[u8]) -> (&'static str, Option<String>) {
        let id = identify_seekable(Cursor::new(image)).unwrap().expect("a disc");
        (id.system.slug, id.serial)
    }

    const GAMECUBE: (&str, Option<&str>) = ("gc", Some("GFZJ8P"));

    #[track_caller]
    fn is(image: &[u8], expected: (&str, Option<&str>)) {
        let (system, serial) = seek(image);
        assert_eq!((system, serial.as_deref()), expected);
    }

    #[test]
    fn a_triforce_game_is_known_by_its_boot_id() {
        let files = table(&[("sys", Some(1), 0), ("a.bin", None, 9), ("BOOT.ID", None, FAR)]);
        // The four games these were read from, with the ID Dolphin gave each one's files.
        for (code, region, maker, id) in [
            (b"SBGG", 0x0E, &b"SEGA CORPORATION"[..], "GGGE6E"),
            (b"SBKP", 0x02, b"SEGA CORPORATION", "GKPJ6E"),
            (b"SBNL", 0x0E, b"NAMCO CORPORATION", "GNLE82"),
            (b"SBLL", 0x0C, b"SEGA CORPORATION", "GLLP6E"),
            // And the rest of Dolphin's rule: Asia, Hitmaker, a region and a maker it does not know.
            (b"SBXX", 0x08, b"Hitmaker co,ltd", "GXXW6E"),
            (b"SBXX", 0x01, b"ACME", "GXXJ8P"),
        ] {
            let file = boot_id(*code, region, maker);
            // The table is among the buffered bytes on one disc, and past them on another.
            for table_at in [0x3000, (4 << 20) + 0x100] {
                is(&image(table_at, &files, FAR, &file), ("mame", Some(id)));
            }
        }
    }

    #[test]
    fn an_image_partway_into_a_file_is_read_from_its_own_start() {
        let file = boot_id(*b"SBGG", 0x0E, b"SEGA");
        let image = image(0x3000, &table(&[("boot.id", None, FAR)]), FAR, &file);
        let mut reader = Cursor::new([&[0xFF; 777][..], &image].concat());
        reader.set_position(777);
        let id = identify_seekable(reader).unwrap().unwrap();
        assert_eq!((id.system, id.serial.as_deref()), (systems::MAME, Some("GGGE6E")));
    }

    #[test]
    fn a_gamecube_disc_stays_one() {
        let file = boot_id(*b"SBGG", 0x0E, b"SEGA");
        let named = |name| table(&[(name, None, FAR)]);
        is(&image(0x3000, &named("opening.bnr"), FAR, &file), GAMECUBE);
        is(&image(0x3000, &named("boot.idx"), FAR, &file), GAMECUBE);
        // One in a folder is not the disc's own.
        let inside = table(&[("sys", Some(1), 0), ("boot.id", None, FAR), ("a.bin", None, 9)]);
        is(&image(0x3000, &inside, FAR, &file), GAMECUBE);
        // One that is another program's file by that name.
        is(&image(0x3000, &named("boot.id"), FAR, &[7; 480]), GAMECUBE);
    }

    #[test]
    fn a_damaged_table_leaves_the_disc_a_gamecubes() {
        let file = boot_id(*b"SBGG", 0x0E, b"SEGA");
        let good = table(&[("sys", Some(0), 0), ("boot.id", None, FAR)]);
        let whole = image(0x3000, &good, FAR, &file);
        is(&whole, ("mame", Some("GGGE6E")));
        let with = |at: usize, value: u32| {
            let mut bad = whole.clone();
            bad[at..at + 4].copy_from_slice(&value.to_be_bytes());
            bad
        };
        // The table past the end, longer than is read, and empty; and a count past the table.
        for bad in [
            with(FILE_TABLE, u32::MAX),
            with(FILE_TABLE + 4, u32::MAX),
            with(FILE_TABLE + 4, 0),
            with(0x3008, u32::MAX),
        ] {
            is(&bad, GAMECUBE);
        }
        // A folder that ends before itself is passed rather than walked for ever.
        is(&with(0x3000 + ENTRY + 8, 0), ("mame", Some("GGGE6E")));
        // The image cut short of the file, and in the middle of the table.
        is(&whole[..FAR as usize], GAMECUBE);
        is(&whole[..0x3010], GAMECUBE);
    }

    #[test]
    fn a_code_that_is_no_code_gives_no_serial() {
        let file = boot_id(*b"SB/\0", 0x0E, b"SEGA");
        is(&image(0x3000, &table(&[("boot.id", None, FAR)]), FAR, &file), ("mame", None));
    }

    #[test]
    fn the_front_alone_says_gamecube_and_the_whole_image_says_triforce() {
        let file = boot_id(*b"SBGG", 0x0E, b"SEGA");
        let image = image(0x3000, &table(&[("boot.id", None, FAR)]), FAR, &file);
        let front = identify_prefix(&image[..64 * 1024]).break_value().flatten().unwrap();
        assert_eq!(front.system, systems::GC);
        assert_eq!(identify_bytes(&image).unwrap().system, systems::MAME);
    }
}
