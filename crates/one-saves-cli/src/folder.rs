//! A save that is a folder of files, as a 3DS's and a Wii's are: reading one and writing one.

use std::path::{Component, Path, PathBuf};

use crate::{Fallible, make_dir};

/// The most files and directories a folder is read to. A console's save holds tens.
const MAX_ENTRIES: usize = 4096;

/// The most a folder's files may come to together. A game's extdata can hold downloaded content,
/// which runs to tens of MiB; nothing a console keeps for one game comes near this.
pub(crate) const MAX_TOTAL: u64 = 512 * 1024 * 1024;

/// What a folder holds.
#[derive(Default)]
pub(crate) struct Folder {
    /// Every file under it, at its path inside it.
    pub(crate) files: Vec<(one_saves::Path, Vec<u8>)>,
    /// Every directory under it, and whether it holds anything.
    pub(crate) directories: Vec<(one_saves::Path, bool)>,
}

/// Everything under `dir`. `name` gives the name to know each file and directory by, for a tool that
/// spells them otherwise than its console does.
///
/// Nothing is followed: a link is refused, since what it points at is no part of the save and a
/// folder someone else put together could point it at anything of the user's. So is anything that is
/// neither a file nor a directory. The Finder's `.DS_Store` and the `._` files macOS writes beside
/// others on a card it cannot keep their attributes on are passed over: a console writes neither.
pub(crate) fn walk(dir: &Path, name: impl Fn(&str) -> String) -> Result<Folder, Box<dyn std::error::Error>> {
    if !std::fs::symlink_metadata(dir)?.is_dir() {
        return Err(format!("{} is not a folder", crate::printable(&dir.display().to_string())).into());
    }
    let mut found = Folder::default();
    let (mut entries, mut total) = (0usize, 0u64);
    let mut pending = vec![(dir.to_path_buf(), Vec::<String>::new())];
    while let Some((at, segments)) = pending.pop() {
        let mut holds_anything = false;
        for entry in std::fs::read_dir(&at)? {
            let entry = entry?;
            let named = entry.file_name();
            let shown = || crate::printable(&entry.path().display().to_string());
            let named = named.to_str().ok_or_else(|| format!("{} is not named in UTF-8", shown()))?;
            if named == ".DS_Store" || named.starts_with("._") {
                continue;
            }
            entries += 1;
            if entries > MAX_ENTRIES {
                return Err(format!(
                    "{} holds more than {MAX_ENTRIES} entries, which no console's save does",
                    dir.display()
                )
                .into());
            }
            holds_anything = true;
            let kind = entry.file_type()?;
            let mut path = segments.clone();
            path.push(name(named));
            if kind.is_dir() {
                pending.push((entry.path(), path));
            } else if kind.is_file() {
                let data = crate::read_beside(&entry.path(), MAX_TOTAL - total)?
                    .ok_or_else(|| format!("{} went away while it was read", shown()))?;
                total += data.len() as u64;
                found.files.push((one_saves::Path::new(path)?, data));
            } else {
                return Err(format!("{} is a link or a device, not a file of the save", shown()).into());
            }
        }
        if !segments.is_empty() {
            found.directories.push((one_saves::Path::new(segments)?, holds_anything));
        }
    }
    Ok(found)
}

/// The folder `segments` name under `root`, where every one of them is there and is a folder. A link
/// is not one, wherever on the way it is: the user named `root`, and what a link in it points at is
/// something they did not.
pub(crate) fn below(root: &Path, segments: &[&str]) -> Option<PathBuf> {
    let mut dir = root.to_path_buf();
    for segment in segments {
        dir.push(segment);
        if !std::fs::symlink_metadata(&dir).is_ok_and(|metadata| metadata.is_dir()) {
            return None;
        }
    }
    Some(dir)
}

/// Refuses a name out of a bundle that would not land in the folder it is joined onto, as itself.
///
/// A path's segments hold no separator and are never `.` or `..`, and on a Unix that is enough.
/// Windows takes more names than that for something else: see [`windows_keeps`].
pub(crate) fn plain_name(name: &str) -> Result<&str, String> {
    if is_plain_name(name, cfg!(windows)) {
        Ok(name)
    } else {
        Err(format!("refusing to write {name:?}, which is not a plain file name here"))
    }
}

fn is_plain_name(name: &str, windows: bool) -> bool {
    let mut components = Path::new(name).components();
    matches!((components.next(), components.next()), (Some(Component::Normal(only)), None) if only == name)
        && !(windows && windows_keeps(name))
}

/// Whether Windows holds `name` as anything but a file of that name.
///
/// `C:save` begins with a drive, so joining it leaves the folder altogether, and `a:b` is a stream
/// hidden behind the file `a`. `CON` and its like are devices in every folder, whatever extension
/// follows, so writing one writes to the device. A dot or a space on the end is dropped, which
/// would put `save.` in the file `save`. The rest are characters no name there holds.
fn windows_keeps(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ').to_uppercase();
    let numbered = |port: &str| {
        stem.strip_prefix(port).is_some_and(|number| {
            let mut number = number.chars();
            matches!((number.next(), number.next()), (Some('0'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}'), None))
        })
    };
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || numbered("COM")
        || numbered("LPT")
        || name.ends_with(['.', ' '])
        || name.contains(|c: char| c < ' ' || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
}

/// The name of each folder from the root down to `dir`.
pub(crate) fn names_of(dir: &Path) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let absolute = std::path::absolute(dir)?;
    Ok(absolute.components().map(|component| component.as_os_str().to_string_lossy().into_owned()).collect())
}

/// Writes a file at the path `segments` name under `root`, making the directories on the way.
pub(crate) fn write_file(root: &Path, segments: &[String], data: &[u8], force: bool) -> Fallible {
    let (name, parents) = segments.split_last().ok_or("a file with no name")?;
    let dir = make_path(root, parents)?;
    crate::write_out(&dir.join(plain_name(name)?), data, force)
}

/// Makes each directory of `segments` under `root`, and says where it ended.
///
/// Each is a [`plain_name`], so it lands inside the one before it. `root` is new, or the caller
/// passed `--force`, so a directory already there was made by an earlier file or is the caller's to
/// write into; one that is a link is still refused, since it would carry what is written under it
/// somewhere else.
pub(crate) fn make_path(root: &Path, segments: &[String]) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let mut dir = root.to_path_buf();
    for segment in segments {
        dir.push(plain_name(segment)?);
        make_dir(&dir, true)?;
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_leaves_its_folder_is_refused() {
        for windows in [false, true] {
            assert!(is_plain_name("st_080105_0000.bin", windows));
            assert!(is_plain_name("a b..c", windows));
            // Near a device's name, and none.
            for name in ["CONSOLE", "COM", "COM10", "com1x.bin", "auxiliary", ".nul", "NULL", "my con.bin"] {
                assert!(is_plain_name(name, windows), "{name:?}");
            }
            for name in ["", ".", "..", "/", "/etc", "a/b", "a/"] {
                assert!(!is_plain_name(name, windows), "{name:?}");
            }
        }
        // A drive, a path on one, a stream behind a file, a device under any extension, an ending
        // that is dropped, and characters no name takes.
        for name in [
            "C:",
            "C:save.bin",
            "save.bin:hidden",
            "CON",
            "con",
            "nul.bin",
            "Aux.tar.gz",
            "COM1",
            "lpt9.dat",
            "COM\u{b9}",
            "PRN .txt",
            "CONOUT$",
            "save.",
            "save ",
            "a?b",
            "a*",
            "<a>",
            "a|b",
            "a\"b",
            "a\nb",
        ] {
            assert!(!is_plain_name(name, true), "{name:?}");
            // On a Unix each is only a name.
            #[cfg(unix)]
            assert!(is_plain_name(name, false), "{name:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_drive_in_a_bundles_path_writes_nothing() {
        let root = std::env::temp_dir().join(format!("1saves-folder-drive-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        for segments in [
            &["C:escaped.bin"][..],
            &["C:", "escaped.bin"],
            &["save.bin:hidden"],
            &["NUL"],
            &["con.bin"],
            &["aux", "save.bin"],
            &["save."],
        ] {
            let segments: Vec<String> = segments.iter().map(|&segment| segment.to_owned()).collect();
            assert!(write_file(&root, &segments, b"x", true).is_err(), "{segments:?}");
        }
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    }
}
