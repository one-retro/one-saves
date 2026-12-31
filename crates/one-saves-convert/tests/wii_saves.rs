//! Wii saves in both forms: the files of a title's directory, and the `data.bin` a console exports.
//!
//! The exports are built by `support/wii.rs`, so what is in one is stated in the test that reads it.
//! `wii_corpus` runs the same reader against real ones.

#![cfg(feature = "wii-export")]

#[path = "support/wii.rs"]
mod support;

use one_saves::extension::{Label, Wii, WiiAccess, WiiPermissions};
use one_saves::{Bundle, Game, Medium, Path, Slug};
use one_saves_convert::Error;
use one_saves_convert::wii::{self, Content, File, Files, SdFile, WiiOptions, WiiSave};

use support::{DISC, DOWNLOAD, Record, banner, directory, export, file, fst, fst_record};

fn path(text: &str) -> Path {
    Path::parse(text).unwrap()
}

/// As a file holds it, which is an `Option`.
#[allow(clippy::unnecessary_wraps)]
fn access(permissions: u8, attributes: u8) -> Option<WiiAccess> {
    Some(WiiAccess { permissions: WiiPermissions::new(permissions).unwrap(), attributes })
}

/// A save in the files form, holding these files with no permissions read.
fn files(title_id: Option<u64>, files: &[(&str, &[u8])]) -> WiiSave {
    let files = files.iter().map(|(name, data)| File::new(path(name), *data)).collect();
    WiiSave { title_id, content: Content::Files(Files { files, ..Files::default() }), sd: Vec::new() }
}

/// Reads a save, and checks the bundle is one the format takes and survives its own encoding.
fn read(save: &WiiSave) -> Bundle {
    let bundle = wii::read(save, &WiiOptions::default()).expect("a bundle");
    bundle.validate().expect("a valid bundle");
    let bytes = bundle.to_vec().expect("bytes");
    assert_eq!(Bundle::from_slice(&bytes).expect("the same bundle"), bundle);
    bundle
}

fn refused(save: &WiiSave) -> String {
    wii::read(save, &WiiOptions::default()).expect_err("a refusal").to_string()
}

fn paths(bundle: &Bundle) -> Vec<String> {
    bundle.parts.iter().map(|part| part.path.as_ref().unwrap().to_string()).collect()
}

fn medium(bundle: &Bundle) -> &Medium {
    bundle.header.game.as_ref().unwrap().medium.as_ref().unwrap()
}

#[test]
fn an_export_opens_into_the_files_it_holds() {
    let banner = banner("Super Metroid", " ");
    let save = [0x5A; 100];
    let bytes = export(
        DOWNLOAD,
        &banner,
        &[
            directory("nocopy"),
            Record { permissions: 0x30, attributes: 7, ..file("nocopy/dummy", &[1, 2, 3]) },
            file("savedata.bin", &save),
            directory("empty"),
        ],
    );
    assert!(wii::is_export(&bytes));
    assert!(wii::is_export(&bytes[..wii::EXPORT_PLAIN_END]));
    assert_eq!(wii::export_title_id(&bytes), Some(DOWNLOAD));

    let opened = wii::open_export(&bytes).unwrap();
    assert_eq!(opened.title_id, Some(DOWNLOAD));
    let Content::Files(found) = &opened.content else { panic!("an export opens into files") };
    let held: Vec<_> = found.files.iter().map(|f| (f.path.to_string(), &f.data[..], f.access)).collect();
    assert_eq!(
        held,
        [
            ("banner.bin".to_owned(), &banner[..], access(0x34, 0)),
            ("nocopy/dummy".to_owned(), &[1, 2, 3][..], access(0x30, 7)),
            ("savedata.bin".to_owned(), &save[..], access(0x3C, 0)),
        ]
    );

    let bundle = read(&opened);
    assert_eq!(paths(&bundle), ["banner.bin", "nocopy/dummy", "savedata.bin"]);
    assert!(bundle.parts.iter().all(|part| part.role.is_none() && part.binding.is_none()));
    let extension = bundle.header.extensions.get::<Wii>().unwrap();
    assert_eq!(extension.entries.len(), 5, "every file and both directories");
    assert_eq!(bundle.header.extensions.get::<Label>(), Some(&Label::new("Super Metroid")));

    // A bundle gives back the same save, whatever order the export listed it in.
    let written = wii::write(&bundle).unwrap();
    assert_eq!(written, opened);
}

#[test]
fn a_medium_says_what_the_title_id_does() {
    let bundle = read(&files(Some(DISC), &[("banner.bin", b"")]));
    assert_eq!(bundle.header.system, Some(Slug::parse("wii").unwrap()));
    let disc = medium(&bundle);
    assert_eq!(disc.save.as_deref(), Some(&[][..]), "a disc holds no save memory");
    assert_eq!(disc.kind_keys.get(&14), Some(&DISC.into()));
    assert_eq!(disc.kind_keys.get(&9), Some(&"RMGE".into()));

    let bundle = read(&files(Some(DOWNLOAD), &[("savedata.bin", b"x")]));
    assert_eq!(medium(&bundle).save, None, "a download has no disc to say so of");

    // A homebrew title's code is not one the schema takes, and its ID is still its own.
    let bundle = read(&files(Some(0x0001_0001_6162_6364), &[("a", b"x")]));
    assert_eq!(medium(&bundle).kind_keys.keys().collect::<Vec<_>>(), [&14]);

    // Nothing named the title, so nothing here does.
    assert_eq!(read(&files(None, &[("a", b"x")])).header.game, None);
}

#[test]
fn a_medium_naming_another_title_or_another_system_is_refused() {
    let save = files(Some(DISC), &[("a", b"x")]);
    let with = |medium: Medium| {
        let options = WiiOptions { game: Some(Game::default().medium(medium)), ..WiiOptions::default() };
        wii::read(&save, &options)
    };
    let kind = |name: &str| Medium::new(Slug::parse(name).unwrap());
    let error = with(kind("wii").kind_key(14, DOWNLOAD)).unwrap_err().to_string();
    assert!(error.contains("names another"), "{error}");
    let error = with(kind("gc")).unwrap_err().to_string();
    assert!(error.contains("is a gc"), "{error}");
    // One the caller read off the disc keeps all it says.
    let bundle = with(kind("wii").save(vec![]).kind_key(9, "RMGE").kind_key(16, 53u64)).unwrap();
    assert_eq!(medium(&bundle).kind_keys.keys().collect::<Vec<_>>(), [&9, &14, &16]);
}

#[test]
fn an_export_is_carried_whole_where_a_console_puts_it() {
    let bytes = export(DISC, &banner("Super Mario Galaxy", "File 1"), &[file("game.bin", &[9; 70])]);
    let save = WiiSave { title_id: None, content: Content::Export(bytes.clone()), sd: Vec::new() };
    let bundle = read(&save);
    assert_eq!(paths(&bundle), ["private/wii/title/RMGE/data.bin"]);
    assert_eq!(bundle.parts[0].role.as_ref().unwrap().as_str(), "sd");
    assert_eq!(bundle.parts[0].payload, bytes);
    assert!(bundle.header.extensions.get::<Wii>().is_none(), "the export has the permissions");
    let label = Label::new("Super Mario Galaxy").detail("File 1");
    assert_eq!(bundle.header.extensions.get::<Label>(), Some(&label));
    assert_eq!(medium(&bundle).kind_keys.get(&14), Some(&DISC.into()));

    let written = wii::write(&bundle).unwrap();
    assert_eq!((written.title_id, written.content), (Some(DISC), Content::Export(bytes)));

    let named = WiiSave { title_id: Some(DOWNLOAD), ..save };
    assert!(refused(&named).contains("not the one named"));
}

#[test]
fn a_games_own_sd_files_ride_beside_either_form() {
    let sd = vec![
        SdFile { path: path("private/wii/app/RSBE/st/st_2.bin"), data: vec![2] },
        SdFile { path: path("private/wii/app/RSBE/st/st_1.bin"), data: vec![1] },
    ];
    for content in
        [files(None, &[("save", b"x")]).content, Content::Export(export(DISC, &[], &[file("save", b"x")]))]
    {
        let save = WiiSave { title_id: Some(DISC), content: content.clone(), sd: sd.clone() };
        let bundle = read(&save);
        assert_eq!(
            paths(&bundle)[1..],
            ["private/wii/app/RSBE/st/st_1.bin", "private/wii/app/RSBE/st/st_2.bin"]
        );
        assert!(bundle.parts[1..].iter().all(|part| part.role.as_ref().unwrap().as_str() == "sd"));
        let written = wii::write(&bundle).unwrap();
        assert_eq!((written.content, written.sd.len()), (content, 2));
    }

    let mut save = files(Some(DISC), &[("save", b"x")]);
    save.sd = vec![SdFile { path: path("private/wii/title/RMGE/data.bin"), data: vec![0] }];
    assert!(refused(&save).contains("the export of a whole save"));
    save.sd = vec![sd[0].clone(), sd[0].clone()];
    assert!(refused(&save).contains("twice"));
}

#[test]
fn a_directory_is_listed_where_it_is_empty_or_its_permissions_were_read() {
    let mut save = files(Some(DISC), &[("held/a", b"x")]);
    let Content::Files(found) = &mut save.content else { unreachable!() };
    found.directories.insert(path("held"), None);
    found.directories.insert(path("empty"), None);
    found.directories.insert(path("outer"), None);
    found.directories.insert(path("outer/inner"), None);
    let bundle = read(&save);
    let entries = &bundle.header.extensions.get::<Wii>().unwrap().entries;
    let listed: Vec<_> = entries.iter().map(|(path, access)| (path.to_string(), *access)).collect();
    assert_eq!(listed, [("empty".to_owned(), None), ("outer/inner".to_owned(), None)]);

    let Content::Files(found) = &mut save.content else { unreachable!() };
    found.directories.insert(path("held"), access(0x3C, 0));
    let bundle = read(&save);
    let entries = &bundle.header.extensions.get::<Wii>().unwrap().entries;
    assert_eq!(entries.get(&path("held")), Some(&access(0x3C, 0)));
}

#[test]
fn a_save_that_makes_no_tree_is_refused() {
    assert!(refused(&files(Some(DISC), &[])).contains("no file"));
    assert!(refused(&files(Some(DISC), &[("a", b"1"), ("a", b"2")])).contains("twice"));
    assert!(refused(&files(Some(DISC), &[("a", b"1"), ("a/b", b"2")])).contains("something inside it"));
    // A name that only begins like a file's is another name.
    read(&files(Some(DISC), &[("a", b"1"), ("a.b", b"2"), ("ab/c", b"3")]));
}

#[test]
fn a_damaged_export_is_refused_in_words() {
    let whole = export(DISC, &banner("A", ""), &[file("game.bin", &[9; 70])]);
    let open = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut bytes = whole.clone();
        change(&mut bytes);
        wii::open_export(&bytes).expect_err("a refusal").to_string()
    };
    assert!(open(&|b| b[0x100] ^= 1).contains("MD5"));
    assert!(open(&|b| b[0xF127] ^= 1).contains("different titles"));
    assert!(open(&|b| b.truncate(b.len() - 1)).contains("it says it runs"));
    assert!(open(&|b| b[0xF140] ^= 1).contains("no file record"));
    assert!(open(&|b| b[0xF14A] = 9).contains("type 9"));
    assert!(open(&|b| b[0xF144] = 0xFF).contains("runs past its end"));
    assert!(open(&|b| b[0xF0CF] = 200).contains("no file record"), "a count past the files");
    assert!(open(&|b| b[0xF14B..0xF14E].copy_from_slice(b"..\0")).contains("name"));
    assert!(open(&|b| b[0xF14B] = 0xFF).contains("name"), "not UTF-8");
    assert!(open(&|b| b.truncate(0xF0C8)).contains("no backup header"));
    assert!(matches!(wii::open_export(b"RIFF"), Err(Error::NotThisFormat { .. })));
    // Every cut and every flipped byte of the plain part is an error or a save, and never a panic.
    for at in 0xF0C0..0xF1C0 {
        let mut bytes = whole.clone();
        bytes[at] = !bytes[at];
        let _ = wii::open_export(&bytes);
        let _ = wii::open_export(&whole[..at]);
    }
}

#[test]
fn permissions_no_console_has_are_left_out() {
    let record = Record { permissions: 0xFF, ..file("a", b"x") };
    let opened = wii::open_export(&export(DISC, &[], &[record])).unwrap();
    let Content::Files(found) = &opened.content else { unreachable!() };
    assert_eq!(found.files[0].access, None);
    assert!(read(&opened).header.extensions.get::<Wii>().is_none());
}

#[test]
fn dolphins_table_gives_a_titles_permissions() {
    let found = wii::dolphin_permissions(&fst(), DISC).unwrap();
    let found: Vec<_> = found.iter().map(|(path, access)| (path.to_string(), Some(*access))).collect();
    assert_eq!(
        found,
        [
            ("a:b.dat".to_owned(), access(0x3C, 1)),
            ("banner.bin".to_owned(), access(0x34, 0)),
            ("replay".to_owned(), access(0x3C, 0)),
        ]
    );
    assert!(wii::dolphin_permissions(&fst(), DOWNLOAD).unwrap().is_empty());
    assert!(wii::dolphin_permissions(&[], DISC).unwrap().is_empty());

    let fst = fst();
    assert!(wii::dolphin_permissions(&fst[..fst.len() - 1], DISC).is_err(), "half a record");
    assert!(wii::dolphin_permissions(&fst[..fst.len() - 32], DISC).is_err(), "a record short");
    let more = [&fst[..], &fst_record("stray", 0, true, [3, 3, 0], 0)].concat();
    assert!(wii::dolphin_permissions(&more, DISC).is_err(), "a record too many");
}

#[test]
fn names_are_spelled_as_the_console_does() {
    for (tool, console) in [
        ("a__3a__b.dat", "a:b.dat"),
        ("__2e__", "."),
        ("a__5f____5f__b", "a__b"),
        ("score&cl;1&qm;", "score:1?"),
        ("&st;&qt;&vb;&lt;&gt;", "*\"|<>"),
        // Neither tool wrote these, so they are the names.
        ("a__zz__b", "a__zz__b"),
        ("a__3a_b", "a__3a_b"),
        ("&amp;&", "&amp;&"),
        ("é__3", "é__3"),
        ("__é__", "__é__"),
    ] {
        assert_eq!(wii::console_name(tool), console, "{tool}");
    }
    for name in ["a:b", "a__b", "..", "a?*\"<>|\\", "plain.bin", "é", "\u{1}"] {
        assert_eq!(wii::console_name(&wii::dolphin_name(name)), name);
    }
    assert_eq!(wii::dolphin_name("a:b__c"), "a__3a__b__5f____5f__c");
}

#[test]
fn a_directorys_names_give_the_title() {
    assert_eq!(wii::title_id_of_names("00010000", "524d4745"), Some(DISC));
    assert_eq!(wii::title_id_of_names("00010000", "524D4745"), Some(DISC));
    assert_eq!(wii::title_id_of_names("00040000", "524d4745"), None, "a 3DS title");
    assert_eq!(wii::title_id_of_names("00000001", "00000002"), None, "the System Menu");
    assert_eq!(wii::title_id_of_names("00010000", "+24d4745"), None);
    assert_eq!(wii::data_directory(DISC), ["title", "00010000", "524d4745", "data"]);
}

#[test]
fn virtual_console_memory_is_from_the_emulator_in_the_title() {
    for (system, core) in [("n64", Some("wii-vc-n64")), ("snes", Some("wii-vc-snes")), ("nes", None)] {
        let source = wii::virtual_console_source(system);
        assert_eq!(source.device_kind.as_ref().map(ToString::to_string).as_deref(), Some("emulator"));
        assert_eq!(source.app.as_ref().map(ToString::to_string).as_deref(), Some("virtual-console"));
        assert_eq!(source.platform.as_ref().map(ToString::to_string).as_deref(), Some("wii"));
        assert_eq!(source.core.as_ref().map(ToString::to_string).as_deref(), core, "{system}");
        // Every name is one the registries list, and the app runs the core.
        let app = one_saves_registry::app("virtual-console").unwrap();
        assert!(one_saves_registry::platform("wii").is_some());
        if let Some(core) = core {
            let core = one_saves_registry::core(core).unwrap();
            assert!(app.runs(core) && core.systems.contains(&system), "{system}");
        }
    }
}

#[test]
fn virtual_console_files_are_named_for_the_system_whose_memory_they_hold() {
    let save = files(Some(DOWNLOAD), &[("banner.bin", b""), ("RAM_NZLE", b"z"), ("savedata.bin", b"s")]);
    let Content::Files(found) = &save.content else { unreachable!() };
    let of = |system| wii::virtual_console_file(found, system).map(|file| file.path.to_string());
    assert_eq!(of("n64").as_deref(), Some("RAM_NZLE"));
    assert_eq!(of("snes").as_deref(), Some("savedata.bin"));
    assert_eq!(of("pce"), None);
}

#[cfg(feature = "icon")]
#[test]
fn the_banner_and_the_icon_are_the_ones_the_menu_shows() {
    let bundle = read(&files(Some(DISC), &[("banner.bin", &banner("A", ""))]));
    let icon = bundle.header.extensions.get::<one_saves::extension::Icon>().unwrap();
    let size = |png: &[u8]| {
        let edge = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
        (edge(16), edge(20))
    };
    assert_eq!(icon.frames.len(), 1);
    assert_eq!(size(&icon.frames[0].png), (48, 48));
    assert_eq!(size(icon.banner.as_ref().unwrap()), (192, 64));

    // One cut before its icon has no icon to show, and a picture is not made up for it.
    let cut = &banner("A", "")[..0x60A0];
    let bundle = read(&files(Some(DISC), &[("banner.bin", cut)]));
    assert!(bundle.header.extensions.get::<one_saves::extension::Icon>().is_none());
}
