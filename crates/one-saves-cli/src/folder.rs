//! A save that is a folder of files, as a 3DS's and a Wii's are: reading one and writing one.

use std::path::{Path, PathBuf};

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

/// The name of each folder from the root down to `dir`.
pub(crate) fn names_of(dir: &Path) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let absolute = std::path::absolute(dir)?;
    Ok(absolute.components().map(|component| component.as_os_str().to_string_lossy().into_owned()).collect())
}

/// Writes a file at the path `segments` name under `root`, making the directories on the way.
pub(crate) fn write_file(root: &Path, segments: &[String], data: &[u8], force: bool) -> Fallible {
    let (name, parents) = segments.split_last().ok_or("a file with no name")?;
    let dir = make_path(root, parents)?;
    crate::write_out(&dir.join(name), data, force)
}

/// Makes each directory of `segments` under `root`, and says where it ended.
///
/// A path's segments are never `.` or `..` and hold no separator, so each lands inside the one
/// before it. `root` is new, or the caller passed `--force`, so a directory already there was made
/// by an earlier file or is the caller's to write into; one that is a link is still refused, since
/// it would carry what is written under it somewhere else.
pub(crate) fn make_path(root: &Path, segments: &[String]) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let mut dir = root.to_path_buf();
    for segment in segments {
        dir.push(segment);
        make_dir(&dir, true)?;
    }
    Ok(dir)
}
