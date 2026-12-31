//! A Triforce game's saves through the binary: Dolphin's folder in, a bundle, and the folder back.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use one_saves::{Bundle, Shape, Slug};

/// Saves Dolphin wrote on macOS: F-Zero AX's backup memory and a licence card, and the two cards of
/// Virtua Striker 4 Ver.2006 with one player, whose second is the blank one Dolphin makes.
fn real() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/saves/macos/dolphin/Triforce")
}

/// A directory of this test's own, empty.
fn scratch(name: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!("1saves-triforce-{name}-{}", std::process::id()));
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

/// What a command that worked printed, notes and all.
fn ok(directory: &Path, arguments: &[&str]) -> String {
    let output = run(directory, arguments);
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "1saves {arguments:?} failed: {error}");
    format!("{}{error}", String::from_utf8_lossy(&output.stdout))
}

fn refused(directory: &Path, arguments: &[&str]) -> String {
    let output = run(directory, arguments);
    assert!(!output.status.success(), "1saves {arguments:?} succeeded");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn put(root: &Path, path: &str, bytes: &[u8]) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn bundle(root: &Path, name: &str) -> Bundle {
    let bundle = Bundle::from_slice(&std::fs::read(root.join(name)).unwrap()).unwrap();
    bundle.validate().unwrap();
    bundle
}

fn roles(bundle: &Bundle) -> Vec<&str> {
    bundle.parts.iter().map(|part| part.role.as_ref().map_or("primary", Slug::as_str)).collect()
}

fn files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|path| (path.file_name().unwrap().to_str().unwrap().to_owned(), std::fs::read(&path).unwrap()))
        .collect();
    files.sort();
    files
}

/// Dolphin's folder after a game: its saves, the empty files it makes for each game, and the media
/// board's own.
fn dolphin(root: &Path, id: &str) {
    for name in ["trinetcfg.bin", "trinetctrl.bin", "triextra.bin"] {
        put(root, &format!("Triforce/{name}"), &[]);
    }
    for name in ["backup", "tridimm"] {
        put(root, &format!("Triforce/{name}_{id}.bin"), &[]);
    }
    for (name, data) in files(&real()) {
        if name.contains(id) {
            put(root, &format!("Triforce/{name}"), &data);
        }
    }
}

#[test]
fn a_cabinet_and_its_players_card_make_a_device_and_come_back() {
    let root = scratch("device");
    dolphin(&root, "GGGE6E");
    // The DIMM memory F-Zero AX keeps its records in.
    put(&root, "Triforce/tridimm_GGGE6E.bin", &[3; 4096]);
    let backup = "Triforce/tribackup_GGGE6E.bin";
    let said = ok(&root, &["convert", backup, "--from", "dolphin", "-o", "f.1saves"]);
    assert!(said.contains("Triforce save, GGGE6E, 2 component(s)"), "{said}");
    let device = bundle(&root, "f.1saves");
    assert_eq!(*device.shape(), Shape::Device);
    assert_eq!(roles(&device), ["internal", "magnetic-card"]);
    let core = device.header.source.as_ref().and_then(|source| source.core.as_ref()).unwrap();
    assert_eq!(core.to_string(), "dolphin-emu");

    // The folder says the same, and so does the other of the cabinet's two files.
    for (input, output) in [("Triforce", "folder.1saves"), ("Triforce/tridimm_GGGE6E.bin", "dimm.1saves")] {
        ok(&root, &["convert", input, "--from", "dolphin", "-o", output]);
        assert_eq!(bundle(&root, output), device, "{input}");
    }

    ok(&root, &["extract", "f.1saves", "-o", "back"]);
    let mut expected = files(&root.join("Triforce"));
    expected.retain(|(_, data)| !data.is_empty());
    assert_eq!(files(&root.join("back")), expected);
    // Into the folder Dolphin has, where only this game's files change.
    assert!(refused(&root, &["extract", "f.1saves", "-o", "Triforce"]).contains("--force"));
    let before = files(&root.join("Triforce"));
    ok(&root, &["extract", "f.1saves", "-o", "Triforce", "--force"]);
    assert_eq!(files(&root.join("Triforce")), before);
}

#[test]
fn a_players_card_goes_alone_and_can_go_in_the_other_reader() {
    let root = scratch("card");
    dolphin(&root, "GGGE6E");
    dolphin(&root, "GLLP6E");
    ok(&root, &["convert", "Triforce/tricard_GGGE6E.bin", "-o", "licence.1saves"]);
    let licence = bundle(&root, "licence.1saves");
    assert_eq!((licence.shape(), roles(&licence)), (&Shape::Save, vec!["magnetic-card"]));
    assert_eq!(licence.parts[0].payload.len(), 207);
    ok(&root, &["extract", "licence.1saves", "-o", "licence.bin"]);
    assert_eq!(std::fs::read(root.join("licence.bin")).unwrap(), licence.parts[0].payload);

    let player = "Triforce/tricard_GLLP6E_slot1.bin";
    ok(&root, &["convert", player, "-o", "one.1saves"]);
    assert_eq!(roles(&bundle(&root, "one.1saves")), ["ic-card-1"]);
    ok(&root, &["convert", player, "--role", "ic-card-2", "-o", "two.1saves"]);
    ok(&root, &["extract", "two.1saves", "-o", "two"]);
    assert_eq!(
        files(&root.join("two")),
        [("tricard_GLLP6E_slot2.bin".to_owned(), std::fs::read(root.join(player)).unwrap())]
    );
    let error = refused(&root, &["convert", player, "--role", "magnetic-card"]);
    assert!(error.contains("IC card reader"), "{error}");
}

#[test]
fn a_blank_card_is_left_out_and_said_to_be() {
    let root = scratch("blank");
    dolphin(&root, "GLLP6E");
    put(&root, "Triforce/tribackup_GLLP6E.bin", &vec![1; 32768]);
    let said = ok(&root, &["convert", "Triforce", "-o", "vs4.1saves"]);
    assert!(said.contains("the card in ic-card-2 is the blank one"), "{said}");
    assert_eq!(roles(&bundle(&root, "vs4.1saves")), ["internal", "ic-card-1"]);
    let error = refused(&root, &["convert", "Triforce/tricard_GLLP6E_slot2.bin"]);
    assert!(error.contains("nothing has been saved"), "{error}");

    // One place's save alone.
    ok(&root, &["convert", "Triforce", "--role", "internal", "-o", "cabinet.1saves"]);
    let cabinet = bundle(&root, "cabinet.1saves");
    assert_eq!((cabinet.shape(), roles(&cabinet)), (&Shape::Save, vec!["internal"]));
    assert!(refused(&root, &["convert", "Triforce", "--role", "magnetic-card"]).contains("no file here"));
    assert!(refused(&root, &["convert", "Triforce", "--role", "cartridge"]).contains("magnetic-card"));
}

#[test]
fn what_is_not_one_games_save_is_refused() {
    let root = scratch("refused");
    // A folder no game has saved in, which used to be taken for a 3DS save's.
    std::fs::create_dir(root.join("Triforce")).unwrap();
    assert!(refused(&root, &["convert", "Triforce"]).contains("no Triforce game has saved"));
    for name in ["trinetcfg.bin", "trinetctrl.bin", "triextra.bin", "backup_GGGE6E.bin"] {
        put(&root, &format!("Triforce/{name}"), &[]);
    }
    assert!(refused(&root, &["convert", "Triforce"]).contains("no Triforce game has saved"));
    put(&root, "Triforce/tridimm_GGGE6E.bin", &[]);
    assert!(refused(&root, &["convert", "Triforce"]).contains("nothing has been saved"));

    dolphin(&root, "GGGE6E");
    dolphin(&root, "GLLP6E");
    let error = refused(&root, &["convert", "Triforce"]);
    assert!(error.contains("2 games (GGGE6E, GLLP6E)"), "{error}");
    ok(&root, &["convert", "Triforce/tribackup_GGGE6E.bin", "-o", "f.1saves"]);
    let error = refused(&root, &["extract", "f.1saves", "-o", "f.bin"]);
    assert!(error.contains("2 files"), "{error}");
    assert!(!root.join("f.bin").exists());
    assert!(refused(&root, &["extract", "f.1saves", "--to", "dolphin"]).contains("--to"));
    let error = refused(&root, &["convert", "Triforce/tribackup_GGGE6E.bin", "--n64-save", "flash-1m"]);
    assert!(error.contains("--n64-save"), "{error}");
}

/// A folder someone else put together could link to the user's own files, and the user share the
/// bundle believing it held what they were given.
#[cfg(unix)]
#[test]
fn a_link_beside_the_file_named_is_refused() {
    let root = scratch("links");
    dolphin(&root, "GGGE6E");
    put(&root, "secret", &[9; 69]);
    let card = root.join("Triforce/tricard_GGGE6E.bin");
    std::fs::remove_file(&card).unwrap();
    std::os::unix::fs::symlink(root.join("secret"), &card).unwrap();
    for input in ["Triforce", "Triforce/tribackup_GGGE6E.bin"] {
        assert!(refused(&root, &["convert", input]).contains("not a regular file"), "{input}");
    }
    // The one named is the user's own choice.
    ok(&root, &["convert", "Triforce/tricard_GGGE6E.bin", "-o", "c.1saves"]);
}
