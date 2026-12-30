//! Runs the Wii reader against every `data.bin` the corpus downloaded: Virtual Console saves of N64
//! and Super NES games, exported by consoles.
//!
//! None of them is in this repository, and none may be: they were shared on GameFAQs under their
//! uploaders' terms, not the corpus's CC0. So this reads them where they lie. `ONE_SAVES_WII_CORPUS`
//! names the corpus; with it unset, the test passes without reading anything.
//!
//! The corpus took the save memory out of each with a decryptor of its own, ran it in several
//! emulators, and recorded its SHA-1 in the entry's `provenance.json`. What this takes out has to be
//! those bytes.

#![cfg(all(feature = "rom", feature = "wii-export"))]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use one_saves::HashAlgorithm;
use one_saves::extension::{Label, Wii};
use one_saves_convert::n64::{self, N64Options, WordOrder};
use one_saves_convert::wii::{self, Content, WiiOptions, WiiSave};

const VARIABLE: &str = "ONE_SAVES_WII_CORPUS";

/// The SHA-1 a `provenance.json` gives after `key`.
fn sha1_after(provenance: &str, key: &str) -> Option<String> {
    let rest = &provenance[provenance.find(&format!("\"{key}\":"))?..];
    let rest = &rest[rest.find("\"sha1\":")? + 7..];
    let rest = &rest[rest.find('"')? + 1..];
    Some(rest[..rest.find('"')?].to_owned())
}

fn sha1_of(bytes: &[u8]) -> String {
    let hashes = one_saves_convert::rom::hashes(bytes);
    let sha1 = hashes.iter().find(|hash| hash.algorithm() == HashAlgorithm::Sha1).expect("a SHA-1");
    sha1.digest().iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

/// Every export a system's folder holds, with the entry it is in.
fn exports(root: &Path, system: &str) -> Vec<(PathBuf, PathBuf)> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(root.join(system).join("_wii-vc")).into_iter().flatten().flatten() {
        for file in std::fs::read_dir(entry.path()).into_iter().flatten().flatten() {
            if file.path().extension().is_some_and(|extension| extension == "bin") {
                found.push((entry.path(), file.path()));
            }
        }
    }
    found.sort();
    found
}

#[test]
fn every_downloaded_export_opens_to_the_save_memory_the_corpus_ran() {
    let Some(root) = std::env::var_os(VARIABLE) else {
        eprintln!("{VARIABLE} is unset, so no downloaded Wii export is read");
        return;
    };
    let mut read = 0;
    for system in ["n64", "snes"] {
        for (entry, path) in exports(Path::new(&root), system) {
            let name = entry.file_name().unwrap().to_string_lossy().into_owned();
            let provenance = std::fs::read_to_string(entry.join("provenance.json")).expect("provenance");
            let bytes = std::fs::read(&path).unwrap();
            assert!(wii::is_export(&bytes), "{name}");

            let mut save = wii::open_export(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
            let bundle = wii::read(&save, &WiiOptions::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
            bundle.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(bundle.header.extensions.get::<Label>().is_some(), "{name}: no title");
            assert!(bundle.header.extensions.get::<Wii>().is_some(), "{name}: no permissions");
            // A bundle has a save's files in path order, and an export in the console's.
            if let Content::Files(files) = &mut save.content {
                files.files.sort_by(|a, b| a.path.cmp(&b.path));
            }
            assert!(wii::write(&bundle).unwrap() == save, "{name}: written back otherwise");

            let whole = WiiSave { title_id: None, content: Content::Export(bytes), sd: Vec::new() };
            let bundle = wii::read(&whole, &WiiOptions::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
            bundle.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(wii::write(&bundle).unwrap().content == whole.content, "{name}: not the export it was");

            let Content::Files(files) = &save.content else { unreachable!() };
            let file = wii::virtual_console_file(files, system).unwrap_or_else(|| panic!("{name}: no file"));
            // The corpus's N64 chips are the files standalone Mupen64Plus keeps, words reversed.
            let (memory, expected) = if system == "n64" {
                let bundle = n64::wrap_virtual_console(
                    file.path.file_name(),
                    &file.data,
                    None,
                    &N64Options::default(),
                );
                let bundle = bundle.unwrap_or_else(|e| panic!("{name}: {e}"));
                let (_, memory) = n64::unwrap(&bundle, WordOrder::Swapped).unwrap();
                (memory, sha1_after(&provenance, "converted_standalone"))
            } else {
                (file.data.clone(), sha1_after(&provenance, "converted"))
            };
            assert_eq!(Some(sha1_of(&memory)), expected, "{name}");
            read += 1;
        }
    }
    println!("{read} downloaded exports opened to the save memory the corpus ran");
    assert!(read > 0, "{VARIABLE} names a folder holding no downloaded export");
}
