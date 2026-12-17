//! `1saves` reading a 3DS save out of the folders save managers and a console's SD card keep it in,
//! and writing it back as those folders, end to end through the binary.
//!
//! The folders are built here, laid out as JKSM and a console lay theirs out, rather than
//! vendored: what matters is where each file sits, and that is stated in the test that reads it.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use one_saves::Bundle;

/// A console's ID0, as its SD card names the folder.
const ID0: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f90";

/// A directory of this test's own, empty.
fn scratch(name: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!("1saves-3ds-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

fn run(directory: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_1saves"))
        .current_dir(directory)
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn ok(directory: &Path, arguments: &[&str]) -> String {
    let output = run(directory, arguments);
    assert!(
        output.status.success(),
        "1saves {arguments:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn refused(directory: &Path, arguments: &[&str]) -> String {
    let output = run(directory, arguments);
    assert!(!output.status.success(), "1saves {arguments:?} succeeded");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn put(root: &Path, path: &str, data: &[u8]) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, data).unwrap();
}

/// Every file and folder under `root`, by its path inside it, with what each file holds.
fn tree(root: &Path) -> Vec<(String, Option<Vec<u8>>)> {
    let mut out = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                out.push((name, None));
                pending.push(path);
            } else {
                out.push((name, Some(std::fs::read(&path).unwrap())));
            }
        }
    }
    out.sort();
    out
}

/// Dragon Quest VIII as JKSM backs it up: the save archive under `Saves`, the extdata under
/// `ExtData` with a folder holding nothing.
fn jksm(root: &Path) -> (PathBuf, PathBuf) {
    let saves = root.join("JKSV/Saves/Dragon Quest VIII/2034.02.05_14.21.48");
    let extdata = root.join("JKSV/ExtData/Dragon Quest VIII/2034.02.05_14.21.48");
    put(&saves, "honeySave.bin", &[0x48; 300]);
    put(&extdata, "linkage.bin", &[1, 0, 0, 0]);
    std::fs::create_dir_all(extdata.join("HONEY000")).unwrap();
    // What the Finder leaves behind, which no console writes.
    put(&extdata, ".DS_Store", b"Bud1");
    (saves, extdata)
}

#[test]
fn a_jksm_backup_goes_in_and_comes_back_out_the_same() {
    let root = scratch("jksm");
    let (saves, extdata) = jksm(&root);
    let saves_arg = saves.to_str().unwrap();
    let extdata_arg = extdata.to_str().unwrap();
    let printed = ok(&root, &["convert", saves_arg, "--extdata", extdata_arg, "-o", "dq8.1saves"]);
    assert!(printed.contains("1 of the save archive and 1 of extdata"), "{printed}");

    let bundle = Bundle::from_slice(&std::fs::read(root.join("dq8.1saves")).unwrap()).unwrap();
    assert_eq!(bundle.header.system.as_ref().unwrap().as_str(), "3ds");
    let paths: Vec<String> =
        bundle.parts.iter().map(|part| part.path.as_ref().unwrap().to_string()).collect();
    assert_eq!(paths, ["savedata/honeySave.bin", "extdata/linkage.bin"]);

    ok(&root, &["extract", "dq8.1saves", "-o", "out"]);
    std::fs::remove_file(extdata.join(".DS_Store")).unwrap();
    assert_eq!(tree(&root.join("out/savedata")), tree(&saves));
    assert_eq!(tree(&root.join("out/extdata")), tree(&extdata));

    // The folders above say which archive each is; a folder named nothing JKSM names needs it said.
    ok(&root, &["convert", extdata_arg, "-o", "ext.1saves"]);
    let ext = Bundle::from_slice(&std::fs::read(root.join("ext.1saves")).unwrap()).unwrap();
    assert_eq!(ext.parts[0].path.as_ref().unwrap().to_string(), "extdata/linkage.bin");
    put(&root, "loose/main", &[1]);
    let said = refused(&root, &["convert", "loose", "-o", "loose.1saves"]);
    assert!(said.contains("--archive"), "{said}");
    ok(&root, &["convert", "loose", "--archive", "savedata", "-o", "loose.1saves"]);

    // A folder named with a dot keeps all of its name.
    put(&root, "JKSV/Saves/Game (v1.1)/main", &[2]);
    ok(&root, &["convert", "JKSV/Saves/Game (v1.1)"]);
    assert!(root.join("JKSV/Saves/Game (v1.1).1saves").is_file());

    // Nothing is written over without --force.
    let said = refused(&root, &["extract", "dq8.1saves", "-o", "out"]);
    assert!(said.contains("--force"), "{said}");
}

#[test]
fn sd_card_files_are_bound_to_their_console() {
    let root = scratch("sd");
    let extdata = format!("Nintendo 3DS/{ID0}/00112233445566778899aabbccddeeff/extdata/00000000/00001132");
    put(&root, &format!("{extdata}/00000000/00000001"), &[1; 64]);
    put(&root, &format!("{extdata}/00000000/00000002"), &[2; 64]);
    ok(&root, &["convert", &extdata, "-o", "fl.1saves"]);

    let bundle = Bundle::from_slice(&std::fs::read(root.join("fl.1saves")).unwrap()).unwrap();
    for part in &bundle.parts {
        assert_eq!(part.role.as_ref().unwrap().as_str(), "sd");
        assert_eq!(part.path.as_ref().unwrap().segments()[0], "Nintendo 3DS");
        assert_eq!(part.bound_to.as_ref().unwrap().device.as_ref().unwrap()[0], 0xA1);
    }

    ok(&root, &["extract", "fl.1saves", "-o", "out"]);
    assert_eq!(
        tree(&root.join("out")),
        tree(&root).into_iter().filter(|(p, _)| p.starts_with("Nintendo 3DS")).collect::<Vec<_>>()
    );
    let said = refused(&root, &["convert", &extdata, "--archive", "extdata", "-o", "x.1saves"]);
    assert!(said.contains("--archive"), "{said}");
}

#[test]
fn an_emulators_sd_card_is_the_files_form() {
    let root = scratch("citra");
    let zeros = "00000000000000000000000000000000";
    let title = format!("sdmc/Nintendo 3DS/{zeros}/{zeros}/title/00040000/00055d00/data/00000001");
    let extdata = format!("sdmc/Nintendo 3DS/{zeros}/{zeros}/extdata/00000000/0000055d");
    put(&root, &format!("{title}/main"), &[3; 32]);
    put(&root, &format!("{extdata}/user/progress.bin"), &[4; 8]);
    ok(&root, &["convert", &title, "--extdata", &extdata, "-o", "x.1saves"]);
    let bundle = Bundle::from_slice(&std::fs::read(root.join("x.1saves")).unwrap()).unwrap();
    let paths: Vec<String> =
        bundle.parts.iter().map(|part| part.path.as_ref().unwrap().to_string()).collect();
    assert_eq!(paths, ["savedata/main", "extdata/user/progress.bin"]);
    assert!(bundle.parts.iter().all(|part| part.role.is_none() && part.binding.is_none()));
}

/// The 16 bytes Citra and Azahar keep an archive's format in. The three after `duplicate_data`
/// are padding the emulator never clears.
fn citra_metadata(size: u32, directories: u32, files: u32, duplicate: u8) -> Vec<u8> {
    let mut file: Vec<u8> = [size, directories, files].iter().flat_map(|word| word.to_le_bytes()).collect();
    file.extend_from_slice(&[duplicate, 0xA5, 0x5A, 0xFF]);
    file
}

#[test]
fn an_emulators_archive_formats_go_into_the_bundle_and_back_out() {
    use one_saves::extension::{ThreeDs, ThreeDsFormat};

    let root = scratch("citra-metadata");
    let zeros = "00000000000000000000000000000000";
    let title = format!("sdmc/Nintendo 3DS/{zeros}/{zeros}/title/00040000/00055d00/data/00000001");
    let extdata = format!("sdmc/Nintendo 3DS/{zeros}/{zeros}/extdata/00000000/0000055d");
    put(&root, &format!("{title}/main"), &[3; 32]);
    put(&root, &format!("{title}.metadata"), &citra_metadata(0x8_0000, 10, 12, 1));
    put(&root, &format!("{extdata}/user/progress.bin"), &[4; 8]);
    put(&root, &format!("{extdata}/metadata"), &citra_metadata(0x10_0000, 30, 40, 0));
    // The icon the game handed the console when it created the extdata: the save's, as a PS2
    // save's icon.sys is.
    let icon = [b"SMDH".as_slice(), &[0x5A; 0x36BC]].concat();
    put(&root, &format!("{extdata}/icon"), &icon);
    ok(&root, &["convert", &title, "--extdata", &extdata, "-o", "x.1saves"]);

    let bundle = Bundle::from_slice(&std::fs::read(root.join("x.1saves")).unwrap()).unwrap();
    let paths: Vec<String> =
        bundle.parts.iter().map(|part| part.path.as_ref().unwrap().to_string()).collect();
    assert_eq!(
        paths,
        ["savedata/main", "extdata/icon", "extdata/user/progress.bin"],
        "the emulator's metadata is no file of the save's, and the icon is one"
    );
    assert_eq!(bundle.parts[1].payload, icon);
    let extension = bundle.header.extensions.get::<ThreeDs>().unwrap();
    let savedata =
        ThreeDsFormat { size: Some(0x8_0000), directories: 10, files: 12, duplicate_data: Some(true) };
    let extdata_format =
        ThreeDsFormat { size: Some(0x10_0000), directories: 30, files: 40, duplicate_data: None };
    assert_eq!(extension.savedata.as_ref().unwrap().format, Some(savedata));
    assert_eq!(extension.extdata.as_ref().unwrap().format, Some(extdata_format));

    // Each goes beside its folder, padding cleared, and nothing joins the folders themselves.
    let said = ok(&root, &["extract", "x.1saves", "-o", "out"]);
    assert!(said.contains("savedata.metadata"), "{said}");
    let mut cleared = citra_metadata(0x8_0000, 10, 12, 1);
    cleared[13..].fill(0);
    assert_eq!(std::fs::read(root.join("out/savedata.metadata")).unwrap(), cleared);
    let mut cleared = citra_metadata(0x10_0000, 30, 40, 0);
    cleared[13..].fill(0);
    assert_eq!(std::fs::read(root.join("out/extdata.metadata")).unwrap(), cleared);
    assert!(!root.join("out/extdata/metadata").exists());
    assert_eq!(std::fs::read(root.join("out/extdata/icon")).unwrap(), icon);

    // And a folder `extract` wrote is read back with the format beside it.
    ok(
        &root,
        &["convert", "out/savedata", "--archive", "savedata", "--extdata", "out/extdata", "-o", "y.1saves"],
    );
    let again = Bundle::from_slice(&std::fs::read(root.join("y.1saves")).unwrap()).unwrap();
    assert_eq!(again.header.extensions.get::<ThreeDs>(), Some(extension));
}

#[test]
fn a_metadata_file_in_a_save_managers_extdata_is_a_file_of_the_archive() {
    use one_saves::extension::ThreeDs;

    // Only Citra and Azahar keep a file of their own inside the folder, so a file of that name in
    // a save manager's backup is the game's.
    let root = scratch("jksm-metadata");
    put(&root, "JKSV/ExtData/Game/2026-12-16/metadata", &citra_metadata(0x10_0000, 30, 40, 0));
    ok(&root, &["convert", "JKSV/ExtData/Game/2026-12-16", "-o", "x.1saves"]);
    let bundle = Bundle::from_slice(&std::fs::read(root.join("x.1saves")).unwrap()).unwrap();
    assert_eq!(bundle.parts[0].path.as_ref().unwrap().to_string(), "extdata/metadata");
    assert!(bundle.header.extensions.get::<ThreeDs>().is_none());

    put(&root, "bad/data.metadata", &[0; 12]);
    put(&root, "bad/data/main", &[1; 8]);
    let said = refused(&root, &["convert", "bad/data", "--archive", "savedata", "-o", "y.1saves"]);
    assert!(said.contains("data.metadata"), "{said}");
}

#[test]
fn a_card_is_its_save_memory() {
    let root = scratch("card");
    put(&root, "card.sav", &vec![0xFF; 512 * 1024]);
    ok(&root, &["convert", "card.sav", "--system", "3ds"]);
    let bundle = Bundle::from_slice(&std::fs::read(root.join("card.1saves")).unwrap()).unwrap();
    assert_eq!(bundle.parts[0].role.as_ref().unwrap().as_str(), "cartridge");
    ok(&root, &["extract", "card.1saves", "-o", "out"]);
    assert_eq!(std::fs::read(root.join("out/cartridge.sav")).unwrap(), vec![0xFF; 512 * 1024]);

    let said = refused(&root, &["convert", "card.sav", "--archive", "savedata"]);
    assert!(said.contains("folder"), "{said}");
    let said = refused(&root, &["convert", "card.sav", "--system", "3ds", "--role", "sd", "-o", "y.1saves"]);
    assert!(said.contains("--role"), "{said}");
}

#[cfg(unix)]
#[test]
fn a_link_is_neither_read_nor_written_through() {
    let root = scratch("links");
    let (saves, _) = jksm(&root);
    put(&root, "private/secret", b"the user's");
    std::os::unix::fs::symlink(root.join("private/secret"), saves.join("leak")).unwrap();
    let said = refused(&root, &["convert", saves.to_str().unwrap(), "-o", "dq8.1saves"]);
    assert!(said.contains("link"), "{said}");
    assert!(!root.join("dq8.1saves").exists());
    std::fs::remove_file(saves.join("leak")).unwrap();

    // With --force, an output folder already there is written into, but not through a link in it.
    ok(&root, &["convert", saves.to_str().unwrap(), "-o", "dq8.1saves"]);
    std::fs::create_dir(root.join("out")).unwrap();
    std::os::unix::fs::symlink(root.join("private"), root.join("out/savedata")).unwrap();
    let said = refused(&root, &["extract", "dq8.1saves", "-o", "out", "--force"]);
    assert!(said.contains("not a folder"), "{said}");
    assert!(!root.join("private/honeySave.bin").exists());
}
