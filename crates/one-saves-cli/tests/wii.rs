//! `1saves` reading a Wii save out of Dolphin's NAND, a save manager's backup or a console's export,
//! and writing it back, end to end through the binary.
//!
//! The folders and the exports are built here, laid out as each tool lays its own out, rather than
//! vendored: the ones people share are their uploaders'.

#![cfg(feature = "wii-export")]

#[path = "../../one-saves-convert/tests/support/wii.rs"]
mod support;

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use one_saves::Bundle;
use one_saves::extension::{Label, Wii};

use support::{DISC, DOWNLOAD, banner, directory, export, file, fst};

/// A directory of this test's own, empty.
fn scratch(name: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!("1saves-wii-{name}-{}", std::process::id()));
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

fn bundle(root: &Path, name: &str) -> Bundle {
    Bundle::from_slice(&std::fs::read(root.join(name)).unwrap()).unwrap()
}

fn paths(bundle: &Bundle) -> Vec<String> {
    bundle.parts.iter().map(|part| part.path.as_ref().unwrap().to_string()).collect()
}

fn title_id(bundle: &Bundle) -> Option<u64> {
    let medium = bundle.header.game.as_ref()?.medium.as_ref()?;
    medium.kind_keys.get(&14).and_then(|id| u64::try_from(id.clone()).ok())
}

const TITLE: &str = "title/00010000/524d4745";

/// Dolphin's NAND with Super Mario Galaxy's save in it, as Dolphin names the files.
fn nand(root: &Path) {
    put(root, "fst.bin", &fst());
    put(root, &format!("{TITLE}/data/banner.bin"), &banner("Super Mario Galaxy", "Mario"));
    put(root, &format!("{TITLE}/data/a__3a__b.dat"), b"stars");
    std::fs::create_dir_all(root.join(TITLE).join("data/replay")).unwrap();
    std::fs::create_dir_all(root.join(TITLE).join("content")).unwrap();
    put(root, &format!("{TITLE}/content/title.tmd"), b"not the save's");
}

#[test]
fn a_title_of_dolphins_nand_goes_in_and_comes_back_out_the_same() {
    let root = scratch("nand");
    nand(&root.join("Wii"));
    let data = format!("Wii/{TITLE}/data");
    // The title's data, the title, and the NAND whose one save it is all name the same save.
    for (nth, input) in [data.clone(), format!("Wii/{TITLE}"), "Wii".to_owned()].iter().enumerate() {
        let out = format!("{nth}.1saves");
        let printed = ok(&root, &["convert", input, "-o", &out]);
        assert!(printed.contains("Wii save files, 2 part(s)"), "{printed}");
        assert!(!printed.contains("note:"), "{printed}");
        ok(&root, &["verify", &out]);
        assert_eq!(std::fs::read(root.join(&out)).unwrap(), std::fs::read(root.join("0.1saves")).unwrap());
    }

    let save = bundle(&root, "0.1saves");
    assert_eq!(save.header.system.as_ref().unwrap().as_str(), "wii");
    assert_eq!(paths(&save), ["a:b.dat", "banner.bin"], "spelled as the console does");
    assert_eq!(title_id(&save), Some(DISC));
    let label = Label::new("Super Mario Galaxy").detail("Mario");
    assert_eq!(save.header.extensions.get::<Label>(), Some(&label));
    let access = &save.header.extensions.get::<Wii>().unwrap().entries;
    let listed: Vec<_> =
        access.iter().map(|(path, access)| (path.to_string(), access.unwrap().permissions.bits())).collect();
    assert_eq!(
        listed,
        [("a:b.dat".to_owned(), 0x3C), ("banner.bin".to_owned(), 0x34), ("replay".to_owned(), 0x3C)]
    );

    let printed = ok(&root, &["extract", "0.1saves", "-o", "out"]);
    assert!(printed.contains("permissions"), "{printed}");
    assert_eq!(tree(&root.join("out").join(TITLE).join("data")), tree(&root.join(&data)));
    // What it wrote reads back, and into a NAND that is there already with --force.
    ok(&root, &["convert", "out", "-o", "again.1saves"]);
    assert_eq!(title_id(&bundle(&root, "again.1saves")), Some(DISC));
    assert!(refused(&root, &["extract", "0.1saves", "-o", "Wii"]).contains("--force"));
    ok(&root, &["extract", "0.1saves", "-o", "Wii", "--force"]);
}

#[test]
fn a_damaged_table_leaves_the_permissions_out_and_says_so() {
    let root = scratch("fst");
    nand(&root);
    std::fs::write(root.join("fst.bin"), b"half a record").unwrap();
    let output = run(&root, &["convert", TITLE, "-o", "a.1saves"]);
    assert!(output.status.success());
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(said.contains("permissions are left out"), "{said}");
    // The empty directory is still listed, and nothing else has anything to say.
    let save = bundle(&root, "a.1saves");
    let entries = &save.header.extensions.get::<Wii>().unwrap().entries;
    assert_eq!(
        entries.iter().map(|(p, a)| (p.to_string(), *a)).collect::<Vec<_>>(),
        [("replay".into(), None)]
    );
}

#[test]
fn a_backup_is_known_by_its_banner_and_names_no_title() {
    let root = scratch("backup");
    put(&root, "Mario/banner.bin", &banner("Super Mario Galaxy", ""));
    put(&root, "Mario/score&cl;1.dat", b"stars");
    let printed = ok(&root, &["convert", "Mario"]);
    assert!(printed.contains("nothing here names the title"), "{printed}");
    let save = bundle(&root, "Mario.1saves");
    assert_eq!((paths(&save), title_id(&save)), (vec!["banner.bin".into(), "score:1.dat".into()], None));

    ok(&root, &["extract", "Mario.1saves", "-o", "out"]);
    assert_eq!(std::fs::read(root.join("out/data/score__3a__1.dat")).unwrap(), b"stars");
    ok(&root, &["convert", "out", "-o", "again.1saves"]);
    assert_eq!(paths(&bundle(&root, "again.1saves")), paths(&save));

    // Without a banner a folder is not known for a save until it is said to be one.
    put(&root, "bare/game.sav", b"x");
    refused(&root, &["convert", "bare"]);
    ok(&root, &["convert", "bare", "--system", "wii"]);
    assert_eq!(paths(&bundle(&root, "bare.1saves")), ["game.sav"]);
}

#[test]
fn an_export_opens_into_its_files_or_is_kept_whole() {
    let root = scratch("export");
    let bytes = export(
        DISC,
        &banner("Super Mario Galaxy", ""),
        &[directory("replay"), file("replay/1.bin", &[1; 99]), file("game.bin", b"stars")],
    );
    // Whatever it is called, since the ones people share are named for the game.
    put(&root, "galaxy.12345.bin", &bytes);
    ok(&root, &["convert", "galaxy.12345.bin"]);
    let save = bundle(&root, "galaxy.12345.1saves");
    assert_eq!(paths(&save), ["banner.bin", "game.bin", "replay/1.bin"]);
    assert_eq!(title_id(&save), Some(DISC));
    let error = refused(&root, &["extract", "galaxy.12345.1saves", "-o", "back.bin"]);
    assert!(error.contains("takes a console's key to sign"), "{error}");
    ok(&root, &["extract", "galaxy.12345.1saves", "-o", "files"]);
    assert_eq!(std::fs::read(root.join("files").join(TITLE).join("data/replay/1.bin")).unwrap(), [1; 99]);

    ok(&root, &["convert", "galaxy.12345.bin", "--keep-export", "-o", "whole.1saves"]);
    let whole = bundle(&root, "whole.1saves");
    assert_eq!(paths(&whole), ["private/wii/title/RMGE/data.bin"]);
    ok(&root, &["extract", "whole.1saves", "-o", "back.bin"]);
    assert_eq!(std::fs::read(root.join("back.bin")).unwrap(), bytes);
    ok(&root, &["extract", "whole.1saves", "-o", "card"]);
    assert_eq!(std::fs::read(root.join("card/private/wii/title/RMGE/data.bin")).unwrap(), bytes);
    // The card reads back as the export on it.
    ok(&root, &["convert", "card", "-o", "card.1saves"]);
    assert_eq!(paths(&bundle(&root, "card.1saves")), paths(&save));

    let mut damaged = bytes;
    damaged[0x40] ^= 1;
    put(&root, "damaged.bin", &damaged);
    assert!(refused(&root, &["convert", "damaged.bin"]).contains("MD5"));
    assert!(refused(&root, &["convert", "damaged.bin", "--keep-export"]).contains("MD5"));
}

#[test]
fn a_games_own_files_on_the_card_come_along_when_asked_for() {
    let root = scratch("sd");
    put(&root, "card/private/wii/title/RMGE/data.bin", &export(DISC, &[], &[file("game.bin", b"stars")]));
    put(&root, "card/private/wii/app/RMGE/st/st_1.bin", b"stage");
    let printed = ok(&root, &["convert", "card", "-o", "a.1saves"]);
    assert!(printed.contains("--sd-files"), "{printed}");
    assert_eq!(paths(&bundle(&root, "a.1saves")), ["game.bin"]);

    let printed =
        ok(&root, &["convert", "card", "--sd-files", "card/private/wii/app/RMGE", "-o", "b.1saves"]);
    assert!(printed.contains("and 1 on the SD card") && !printed.contains("note:"), "{printed}");
    let save = bundle(&root, "b.1saves");
    assert_eq!(paths(&save), ["game.bin", "private/wii/app/RMGE/st/st_1.bin"]);
    assert_eq!(save.parts[1].role.as_ref().unwrap().as_str(), "sd");
    ok(&root, &["extract", "b.1saves", "-o", "out"]);
    assert_eq!(std::fs::read(root.join("out/private/wii/app/RMGE/st/st_1.bin")).unwrap(), b"stage");
    assert_eq!(std::fs::read(root.join("out").join(TITLE).join("data/game.bin")).unwrap(), b"stars");

    // A whole card holds the export as well, which is no file of the game's own.
    let error = refused(&root, &["convert", "card", "--sd-files", "card", "-o", "c.1saves"]);
    assert!(error.contains("the export of a whole save"), "{error}");
    put(&root, "elsewhere/x", b"x");
    let error = refused(&root, &["convert", "card", "--sd-files", "elsewhere", "-o", "c.1saves"]);
    assert!(error.contains("private/wii folder"), "{error}");
}

/// A bundle's `source` with no versions: the kind of device, the app, the core and the platform.
fn source(bundle: &Bundle) -> [String; 4] {
    let source = bundle.header.source.as_ref().expect("a source");
    let name = |name: &Option<one_saves::Name>| name.as_ref().map(ToString::to_string).unwrap_or_default();
    let kind = source.device_kind.as_ref().map(ToString::to_string).unwrap_or_default();
    [kind, name(&source.app), name(&source.core), name(&source.platform)]
}

#[test]
fn the_save_memory_in_a_virtual_console_title_comes_out_as_the_other_systems() {
    let root = scratch("vc");
    let mut flash = vec![0xAA; 0x4_0000];
    flash[..4].copy_from_slice(b"ZELD");
    let title = banner("Zelda: Majora's Mask", " ");
    put(&root, "mm.bin", &export(0x0001_0001_4E41_5250, &title, &[file("EEP_NZSP", &flash)]));
    ok(&root, &["convert", "mm.bin", "-o", "wii.1saves"]);
    assert_eq!(paths(&bundle(&root, "wii.1saves")), ["EEP_NZSP", "banner.bin"], "a Wii's save by default");
    ok(&root, &["convert", "mm.bin", "--system", "n64", "-o", "n64.1saves"]);
    let n64 = bundle(&root, "n64.1saves");
    assert_eq!(n64.header.system.as_ref().unwrap().as_str(), "n64");
    assert_eq!(n64.header.game.as_ref().unwrap().serial.as_deref(), Some("NUS-NZSP"));
    assert_eq!(n64.parts[0].payload, flash[..0x2_0000]);
    assert_eq!(source(&n64), ["emulator", "virtual-console", "wii-vc-n64", "wii"]);
    assert_eq!(
        bundle(&root, "wii.1saves").header.source,
        None,
        "nothing said who made the title's own files"
    );

    // The file on its own, as a tool that opens an export leaves it.
    put(&root, "EEP_NZSP", &flash);
    ok(&root, &["convert", "EEP_NZSP", "-o", "alone.1saves"]);
    assert_eq!(bundle(&root, "alone.1saves").parts, n64.parts);

    put(
        &root,
        "sm.bin",
        &export(DOWNLOAD, &banner("Super Metroid", " "), &[file("savedata.bin", &[5; 8192])]),
    );
    ok(&root, &["convert", "sm.bin", "--system", "snes", "-o", "snes.1saves"]);
    let snes = bundle(&root, "snes.1saves");
    assert_eq!(snes.header.system.as_ref().unwrap().as_str(), "snes");
    assert_eq!(snes.parts[0].payload, [5; 8192]);
    assert_eq!(source(&snes), ["emulator", "virtual-console", "wii-vc-snes", "wii"]);

    // What the flags say has to be the same, and can say more.
    let same = ["--from", "virtual-console", "--core", "wii-vc-snes", "--platform", "wii"];
    let more = ["--platform-version", "4.3U", "-o", "same.1saves"];
    ok(&root, &[&["convert", "sm.bin", "--system", "snes"][..], &same, &more].concat());
    let same = bundle(&root, "same.1saves");
    assert_eq!(source(&same), source(&snes));
    assert_eq!(same.header.source.unwrap().platform_version.as_deref(), Some("4.3U"));
    // Dolphin ran the title, and the title's emulator wrote the save.
    for other in [["--from", "dolphin"], ["--core", "wii-vc-n64"], ["--platform", "macos"]] {
        let error = refused(&root, &[&["convert", "sm.bin", "--system", "snes"][..], &other].concat());
        assert!(error.contains("emulator in a Virtual Console title"), "{error}");
    }

    assert!(refused(&root, &["convert", "sm.bin", "--system", "n64"]).contains("no n64 save memory"));
    assert!(refused(&root, &["convert", "sm.bin", "--system", "pce"]).contains("not for pce"));
    let error = refused(&root, &["convert", "mm.bin", "--n64-save", "flash-1m"]);
    assert!(error.contains("--system n64"), "{error}");
}

#[test]
fn what_is_not_one_wii_save_is_refused() {
    let root = scratch("refused");
    nand(&root.join("Wii"));
    put(&root, "Wii/title/00010001/4a415645/data/savedata.bin", b"x");
    let error = refused(&root, &["convert", "Wii"]);
    assert!(error.contains("2 Wii saves"), "{error}");
    ok(&root, &["convert", "Wii/title/00010001/4a415645", "-o", "one.1saves"]);
    assert_eq!(title_id(&bundle(&root, "one.1saves")), Some(DOWNLOAD));

    put(&root, "game.srm", &[0; 8192]);
    assert!(refused(&root, &["convert", "game.srm", "--keep-export"]).contains("for a Wii save"));
    assert!(refused(&root, &["convert", "game.srm", "--system", "wii"]).contains("neither"));
    assert!(refused(&root, &["convert", "Wii", "--keep-export"]).contains("2 Wii saves"));
    let one = format!("Wii/{TITLE}");
    assert!(refused(&root, &["convert", &one, "--keep-export"]).contains("a folder of files"));
    assert!(refused(&root, &["convert", &one, "--role", "sd"]).contains("--role"));
}

#[cfg(unix)]
#[test]
fn a_link_in_a_save_is_refused() {
    let root = scratch("links");
    nand(&root.join("Wii"));
    put(&root, "secret", b"not the save's");
    let link = root.join("Wii").join(TITLE).join("data/link");
    std::os::unix::fs::symlink(root.join("secret"), &link).unwrap();
    assert!(refused(&root, &["convert", "Wii"]).contains("a link"));
}

/// A folder someone else put together could link to the user's own NAND or SD card, and the user
/// share the bundle believing it held what they were given.
#[cfg(unix)]
#[test]
fn a_link_on_the_way_to_a_save_is_not_followed() {
    use std::os::unix::fs::symlink;

    let root = scratch("links-above");
    nand(&root.join("mine"));
    put(&root, "mine/private/wii/title/RMGE/data.bin", &export(DISC, &[], &[file("game.bin", b"mine")]));
    put(&root, "mine/private/wii/app/RMGE/x.bin", b"mine");
    put(&root, "mine/data/banner.bin", &banner("Mine", ""));
    let mine = root.join("mine");

    // Each folder holds one link, at each place on the way to a save.
    for (nth, (at, to)) in [
        ("title", "title"),
        ("title/00010000", "title/00010000"),
        ("title/00010000/524d4745", "title/00010000/524d4745"),
        ("title/00010000/524d4745/data", "title/00010000/524d4745/data"),
        ("private", "private"),
        ("private/wii", "private/wii"),
        ("private/wii/title", "private/wii/title"),
        ("private/wii/title/RMGE", "private/wii/title/RMGE"),
        ("private/wii/title/RMGE/data.bin", "private/wii/title/RMGE/data.bin"),
        ("data", "data"),
    ]
    .into_iter()
    .enumerate()
    {
        let given = root.join(format!("given-{nth}"));
        std::fs::create_dir_all(given.join(at).parent().unwrap()).unwrap();
        symlink(mine.join(to), given.join(at)).unwrap();
        let given = given.to_str().unwrap();
        for arguments in [&["convert", given, "-o", "out.1saves"][..], &["convert", given, "--system", "wii"]]
        {
            refused(&root, arguments);
        }
        assert!(!root.join("out.1saves").exists(), "{at}");
    }

    // Nor by --sd-files, from the card's root.
    put(&root, "save/banner.bin", &banner("Given", ""));
    for (name, at) in [("card-private", "private"), ("card-wii", "private/wii")] {
        let card = root.join(name);
        std::fs::create_dir_all(card.join(at).parent().unwrap()).unwrap();
        symlink(mine.join(at), card.join(at)).unwrap();
        let error = refused(&root, &["convert", "save", "--sd-files", name, "-o", "out.1saves"]);
        assert!(error.contains("private/wii folder"), "{error}");
    }
}
