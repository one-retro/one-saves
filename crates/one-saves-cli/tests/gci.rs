//! `1saves` reading a GameCube card out of the folder Dolphin keeps one as, and writing it back as
//! that folder or as a raw card, end to end through the binary.
//!
//! The saves are ones F-Zero GX and Super Smash Bros. Melee wrote under Dolphin, in the files
//! Dolphin named.

#![cfg(feature = "gc")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use one_saves::Bundle;

const F_ZERO: &str = "8P-GFZE-f_zero.dat.gci";
const MELEE: &str = "01-GALE-SuperSmashBros0110290334.gci";

/// A directory of this test's own, empty.
fn scratch(name: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!("1saves-gci-{name}-{}", std::process::id()));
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

fn fixture(name: &str) -> Vec<u8> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/saves/macos/dolphin");
    std::fs::read(root.join(name)).unwrap()
}

/// Slot A as Dolphin keeps it, with what else ends up in the folder: a save deleted in a game, a
/// folder, and what macOS leaves behind.
fn card_a(root: &Path) -> PathBuf {
    let card = root.join("GC/USA/Card A");
    std::fs::create_dir_all(card.join("old.gci")).unwrap();
    for name in [F_ZERO, MELEE] {
        std::fs::write(card.join(name), fixture(name)).unwrap();
    }
    std::fs::write(card.join("01-GAFE-gone.gci.deleted"), b"deleted").unwrap();
    std::fs::write(card.join(format!("._{MELEE}")), b"\0\x05\x16\x07").unwrap();
    std::fs::write(card.join(".DS_Store"), b"Bud1").unwrap();
    card
}

/// Each file in a folder and what it holds, by name.
fn files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap())
        .map(|entry| (entry.file_name().into_string().unwrap(), std::fs::read(entry.path()).unwrap()))
        .collect();
    out.sort();
    out
}

fn bundle(path: &Path) -> Bundle {
    Bundle::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn dolphins_folder_goes_in_and_comes_back_out_the_same() {
    let root = scratch("round-trip");
    card_a(&root);
    let said = ok(&root, &["convert", "GC/USA/Card A", "--from", "dolphin", "--description", "slot A"]);
    assert!(said.contains("GameCube GCI folder, 2 save(s)"), "{said}");

    let card = bundle(&root.join("GC/USA/Card A.1saves"));
    assert_eq!(card.header.card.as_ref().unwrap().format.as_str(), "gc-mc");
    assert_eq!(card.header.source.as_ref().unwrap().core.as_ref().unwrap().to_string(), "dolphin-emu");
    assert_eq!(card.header.description.as_deref(), Some("slot A"));
    let serials: Vec<&str> =
        card.parts.iter().map(|part| part.game.as_ref().unwrap().serial.as_deref().unwrap()).collect();
    assert_eq!(serials, ["GALE01", "GFZE8P"]);
    assert!(card.parts.iter().all(|part| part.role.as_ref().unwrap().as_str() == "memcard-1"));

    // Under the names Dolphin gave them, and nothing beside them.
    ok(&root, &["extract", "GC/USA/Card A.1saves", "--to", "gci", "-o", "out"]);
    assert_eq!(files(&root.join("out")), [(MELEE.into(), fixture(MELEE)), (F_ZERO.into(), fixture(F_ZERO))]);

    // Which socket it was is the caller's to say, and never read out of the folder's name.
    ok(&root, &["convert", "GC/USA/Card A", "--role", "memcard-2", "-o", "b.1saves"]);
    assert_eq!(bundle(&root.join("b.1saves")).parts[0].role.as_ref().unwrap().as_str(), "memcard-2");
}

#[test]
fn a_folder_writes_out_as_a_raw_card_and_a_raw_card_as_a_folder() {
    let root = scratch("raw");
    card_a(&root);
    ok(&root, &["convert", "GC/USA/Card A", "-o", "folder.1saves"]);
    ok(&root, &["extract", "folder.1saves"]);
    ok(&root, &["convert", "folder.raw", "-o", "raw.1saves"]);
    let said = ok(&root, &["extract", "raw.1saves", "--to", "gci"]);
    assert!(said.contains("raw (GameCube GCI folder, 2 save(s))"), "{said}");

    let names: Vec<String> = files(&root.join("raw")).into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, [MELEE, F_ZERO]);
    // Melee's save is the same but for where it sits on the card, which is the card's to choose.
    let melee = std::fs::read(root.join("raw").join(MELEE)).unwrap();
    let theirs = fixture(MELEE);
    assert_eq!((&melee[..0x36], &melee[0x38..]), (&theirs[..0x36], &theirs[0x38..]));
}

#[test]
fn a_folder_already_there_is_written_into_only_when_told_to() {
    let root = scratch("force");
    card_a(&root);
    ok(&root, &["convert", "GC/USA/Card A", "-o", "x.1saves"]);

    // Melee's save under a name someone else gave it, older, and a file that is no save at all.
    let mut older = fixture(MELEE);
    older[0x28..0x2C].fill(0);
    let out = root.join("out");
    std::fs::create_dir(&out).unwrap();
    std::fs::write(out.join("melee, all characters.gci"), &older).unwrap();
    std::fs::write(out.join("notes.txt"), b"mine").unwrap();
    let before = files(&out);

    let said = refused(&root, &["extract", "x.1saves", "--to", "gci", "-o", "out"]);
    assert!(said.contains("--force"), "{said}");
    assert_eq!(files(&out), before, "and nothing was written");

    // Put beside it there would be two of one save, and Dolphin loads the first.
    ok(&root, &["extract", "x.1saves", "--to", "gci", "-o", "out", "--force"]);
    assert_eq!(
        files(&out),
        [
            (F_ZERO.to_owned(), fixture(F_ZERO)),
            ("melee, all characters.gci".to_owned(), fixture(MELEE)),
            ("notes.txt".to_owned(), b"mine".to_vec()),
        ]
    );
}

#[test]
fn a_folder_that_is_not_a_card_is_refused_in_words_that_say_why() {
    let root = scratch("refused");
    let card = card_a(&root);

    // Two files of one save, of which Dolphin would load the first and say nothing.
    std::fs::write(card.join("copy.gci"), fixture(MELEE)).unwrap();
    let said = refused(&root, &["convert", "GC/USA/Card A"]);
    assert!(said.contains(MELEE) && said.contains("copy.gci") && said.contains("same save"), "{said}");

    std::fs::write(card.join("copy.gci"), &fixture(MELEE)[..9000]).unwrap();
    let said = refused(&root, &["convert", "GC/USA/Card A"]);
    assert!(said.contains("copy.gci") && said.contains("not a GCI"), "{said}");
    assert!(!root.join("GC/USA/Card A.1saves").exists());

    // An empty folder is nothing until it is said to be a card's.
    std::fs::create_dir(root.join("empty")).unwrap();
    for named in [["--from", "gci"], ["--from", "gc"], ["--system", "gc"]] {
        let said = refused(&root, &["convert", "empty", named[0], named[1]]);
        assert!(said.contains("no .gci files"), "{said}");
    }
    let said = refused(&root, &["convert", "GC/USA/Card A", "--rtc-file", "x.rtc"]);
    assert!(said.contains("no clock"), "{said}");

    // A bundle that is no GameCube card makes no folder.
    std::fs::write(root.join("game.sav"), [7; 8192]).unwrap();
    ok(&root, &["convert", "game.sav", "--system", "gb"]);
    let said = refused(&root, &["extract", "game.1saves", "--to", "gci", "-o", "nothing"]);
    assert!(said.contains("not a card"), "{said}");
    assert!(!root.join("nothing").exists());
}

#[test]
fn a_3ds_folder_is_still_a_3ds_saves() {
    let root = scratch("3ds");
    std::fs::create_dir_all(root.join("saves/Game")).unwrap();
    std::fs::write(root.join("saves/Game/main"), [1; 16]).unwrap();
    ok(&root, &["convert", "saves/Game"]);
    assert_eq!(bundle(&root.join("saves/Game.1saves")).header.system.as_ref().unwrap().as_str(), "3ds");

    // Even one with a file of that name in it, where the flags say what the folder is.
    std::fs::write(root.join("saves/Game/x.gci"), [1; 16]).unwrap();
    ok(&root, &["convert", "saves/Game", "--archive", "savedata", "-o", "y.1saves"]);
    assert_eq!(bundle(&root.join("y.1saves")).parts.len(), 2);
}

#[test]
fn one_gci_goes_in_as_a_card_of_that_save_and_comes_back_out() {
    let root = scratch("single");
    std::fs::write(root.join("Melee, all characters.GCI"), fixture(MELEE)).unwrap();
    let said = ok(&root, &["convert", "Melee, all characters.GCI", "--role", "memcard-2"]);
    assert!(said.contains("(GameCube GCI, 1 save(s)"), "{said}");
    let card = bundle(&root.join("Melee, all characters.1saves"));
    assert_eq!(card.header.card.as_ref().unwrap().format.as_str(), "gc-mc");
    assert_eq!(card.parts[0].game.as_ref().unwrap().serial.as_deref(), Some("GALE01"));
    assert_eq!(card.parts[0].role.as_ref().unwrap().as_str(), "memcard-2");

    // As the file the output names, or in a folder under Dolphin's own name for it.
    ok(&root, &["extract", "Melee, all characters.1saves", "--to", "gci", "-o", "back.gci"]);
    assert_eq!(std::fs::read(root.join("back.gci")).unwrap(), fixture(MELEE));
    let said = refused(&root, &["extract", "Melee, all characters.1saves", "--to", "gci", "-o", "back.gci"]);
    assert!(said.contains("--force"), "{said}");
    ok(&root, &["extract", "Melee, all characters.1saves", "--to", "gci", "-o", "Card A"]);
    assert_eq!(files(&root.join("Card A")), [(MELEE.into(), fixture(MELEE))]);
    // And as a card a console reads.
    ok(&root, &["extract", "Melee, all characters.1saves", "-o", "card.raw"]);
    ok(&root, &["convert", "card.raw"]);
    assert_eq!(bundle(&root.join("card.1saves")).parts[0].sha256, card.parts[0].sha256);

    // Under any other name it has to be said, since nothing in the bytes does.
    std::fs::write(root.join("save.bin"), fixture(MELEE)).unwrap();
    refused(&root, &["convert", "save.bin"]);
    ok(&root, &["convert", "save.bin", "--from", "gci"]);
    assert_eq!(bundle(&root.join("save.1saves")), bundle_of_one(&root));
}

/// What `convert` makes of Melee's save with nothing else said.
fn bundle_of_one(root: &Path) -> Bundle {
    std::fs::write(root.join("one.gci"), fixture(MELEE)).unwrap();
    ok(root, &["convert", "one.gci"]);
    bundle(&root.join("one.1saves"))
}

#[test]
fn a_file_that_is_not_one_gci_is_refused_and_so_is_writing_two_saves_as_one() {
    let root = scratch("not-single");
    std::fs::write(root.join("cut.gci"), &fixture(MELEE)[..9000]).unwrap();
    let said = refused(&root, &["convert", "cut.gci"]);
    assert!(said.contains("not a GameCube GCI") && said.contains("9000 bytes"), "{said}");
    assert!(!root.join("cut.1saves").exists());
    // The name gives way to a format said outright.
    ok(&root, &["convert", "cut.gci", "--from", "raw"]);
    assert!(bundle(&root.join("cut.1saves")).header.card.is_none());

    card_a(&root);
    ok(&root, &["convert", "GC/USA/Card A", "-o", "two.1saves"]);
    let said = refused(&root, &["extract", "two.1saves", "--to", "gci", "-o", "two.gci"]);
    assert!(said.contains("this card has 2"), "{said}");
    assert!(!root.join("two.gci").exists());
}

#[cfg(unix)]
#[test]
fn a_link_is_neither_read_nor_written_through() {
    let root = scratch("links");
    let card = card_a(&root);
    ok(&root, &["convert", "GC/USA/Card A", "-o", "x.1saves"]);

    std::fs::write(root.join("private"), fixture(MELEE)).unwrap();
    std::fs::remove_file(card.join(MELEE)).unwrap();
    std::os::unix::fs::symlink(root.join("private"), card.join(MELEE)).unwrap();
    let said = refused(&root, &["convert", "GC/USA/Card A", "-o", "y.1saves"]);
    assert!(said.contains("not a regular file"), "{said}");
    let said = refused(&root, &["extract", "x.1saves", "--to", "gci", "-o", "GC/USA/Card A", "--force"]);
    assert!(said.contains("not a regular file"), "{said}");

    std::fs::create_dir(root.join("elsewhere")).unwrap();
    std::os::unix::fs::symlink(root.join("elsewhere"), root.join("out")).unwrap();
    let said = refused(&root, &["extract", "x.1saves", "--to", "gci", "-o", "out", "--force"]);
    assert!(said.contains("not a folder"), "{said}");
    assert_eq!(files(&root.join("elsewhere")), []);
}
