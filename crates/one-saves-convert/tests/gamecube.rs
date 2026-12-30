//! GameCube saves a console actually wrote: what they are called, and what they look like.
//!
//! The two fixtures cover both pixel formats between them: F-Zero GX stores its icon as RGB5A3,
//! which carries its colours inline, and Melee stores one as CI8 against a palette that follows
//! the frames. Both keep a 96x32 banner. A decoder that muddled the tile geometry would still
//! produce a plausibly sized picture, so the pixels are hashed rather than the shape checked.
//!
//! The labels need no feature: a GameCube writes its two comment lines in plain text.

#![cfg(feature = "gc")]

use one_saves::Bundle;
#[cfg(feature = "icon")]
use one_saves::extension::Icon;
use one_saves::extension::Label;
use one_saves_convert::card::{self, SaveFile};
use one_saves_convert::{CardOptions, Format};

/// Wraps a `.gci` — a 64-byte directory entry and the save's payload — as a one-save card.
fn card_from_gci(path: &str) -> Vec<u8> {
    let gci = std::fs::read(format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"))).expect("a vendored .gci");
    let (dirent, data) = gci.split_at(64);
    let mut builder = gc_memcard::CardBuilder::new();
    builder.capacity((251 - gc_memcard::RESERVED_BLOCKS) * gc_memcard::BLOCK);
    builder.add(gc_memcard::Save {
        slot: 0,
        game_code: String::from_utf8_lossy(&dirent[0..4]).into_owned(),
        maker_code: String::from_utf8_lossy(&dirent[4..6]).into_owned(),
        filename: String::from_utf8_lossy(&dirent[8..40]).trim_end_matches('\0').into(),
        dirent: dirent.to_vec(),
        data: data.to_vec(),
    });
    builder.build().expect("builds a card")
}

/// The pixels a PNG decodes to, so a change of encoder is not a change of picture.
#[cfg(feature = "icon")]
fn pixels(png: &[u8]) -> (u32, u32, Vec<u8>) {
    let decoder = png::Decoder::new(std::io::Cursor::new(png));
    let mut reader = decoder.read_info().expect("a PNG");
    let mut buf = vec![0; reader.output_buffer_size().expect("a bounded image")];
    let info = reader.next_frame(&mut buf).expect("one frame");
    buf.truncate(info.buffer_size());
    (info.width, info.height, buf)
}

#[cfg(feature = "icon")]
fn digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;
    Sha256::digest(bytes).iter().take(8).fold(String::new(), |mut out, byte| {
        write!(out, "{byte:02x}").expect("writing to a String");
        out
    })
}

#[cfg(feature = "icon")]
#[test]
fn a_gamecube_save_carries_its_icon_and_banner_as_png() {
    for (path, frame_digest, banner_digest) in [
        ("data/saves/macos/dolphin/8P-GFZE-f_zero.dat.gci", "9b587ad1c35b8e1e", "3953a42ad0a9b6a8"),
        (
            "data/saves/macos/dolphin/01-GALE-SuperSmashBros0110290334.gci",
            "aec55b9f51c1a738",
            "2c34ebbfdb330623",
        ),
    ] {
        let card = card_from_gci(path);
        let bundle = one_saves_convert::card::read(Format::GcCard, &card, &CardOptions::default())
            .expect("reads the card");

        // The picture belongs to the save, so it is in the header of the bundle that is the save
        // and not on the card's part naming it: it has to survive the save being sliced out.
        let save = Bundle::from_slice(&bundle.parts[0].payload).expect("a save");
        assert!(
            bundle.parts[0].extensions.get::<Icon>().is_none(),
            "{path}: the icon does not ride on the card's part"
        );
        let icon = save.header.extensions.get::<Icon>().expect("a decoded icon");
        assert_eq!(icon.frames.len(), 1, "{path}: both saves keep a still icon");

        let frame = &icon.frames[0];
        let (w, h, px) = pixels(&frame.png);
        assert_eq!((w, h), (32, 32), "{path}: an icon is 32x32");
        assert_eq!(digest(&px), frame_digest, "{path}: icon pixels");
        // The entry's `anim_speed` asks three twelfths of a second for the frame, but a still icon's
        // one frame shows for as long as the icon does, so it carries no hold.
        assert_eq!(frame.hold_ms, None, "{path}");

        let banner = icon.banner.as_ref().expect("a banner");
        let (w, h, px) = pixels(banner);
        assert_eq!((w, h), (96, 32), "{path}: a banner is 96x32");
        assert_eq!(digest(&px), banner_digest, "{path}: banner pixels");
    }
}

/// What the console lists a save under, out of the two comment strings the entry points at.
#[test]
fn a_gamecube_save_is_labelled_by_the_lines_the_console_shows() {
    for (path, title, detail) in [
        ("data/saves/macos/dolphin/8P-GFZE-f_zero.dat.gci", "F-ZERO GX", "26/08/20 HANS"),
        (
            "data/saves/macos/dolphin/01-GALE-SuperSmashBros0110290334.gci",
            "Super Smash Bros. Melee",
            "Game Data 2026/09/17",
        ),
    ] {
        let card = card_from_gci(path);
        let bundle = one_saves_convert::card::read(Format::GcCard, &card, &CardOptions::default())
            .expect("reads the card");
        let save = Bundle::from_slice(&bundle.parts[0].payload).expect("a save");

        let label = save.header.extensions.get::<Label>().expect("a label");
        assert_eq!(label.title, title, "{path}");
        assert_eq!(label.detail.as_deref(), Some(detail), "{path}");

        // The padding a fixed-width field pads with goes; the text itself is untouched.
        assert!(!title.ends_with(' '), "trimmed");
        // And it is the save's, so it is in the save's header rather than on the card's part.
        assert!(bundle.parts[0].extensions.get::<Label>().is_none(), "{path}");
    }
}

#[test]
fn a_card_read_without_the_feature_still_reads() {
    // The key is optional to carry, so its absence is not a degraded read. This asserts the shape
    // of the bundle is the same either way, which is what lets the feature default to off.
    let card = card_from_gci("data/saves/macos/dolphin/8P-GFZE-f_zero.dat.gci");
    let bundle =
        one_saves_convert::card::read(Format::GcCard, &card, &CardOptions::default()).expect("reads");
    assert_eq!(bundle.parts.len(), 1);
    bundle.validate().expect("a card with an icon is an ordinary card");
}

const F_ZERO: &str = "8P-GFZE-f_zero.dat.gci";
const MELEE: &str = "01-GALE-SuperSmashBros0110290334.gci";

/// The two saves as the folder Dolphin kept them in.
fn dolphins_folder() -> Vec<SaveFile> {
    [F_ZERO, MELEE]
        .into_iter()
        .map(|name| SaveFile {
            name: name.to_owned(),
            data: std::fs::read(format!(
                "{}/../../data/saves/macos/dolphin/{name}",
                env!("CARGO_MANIFEST_DIR")
            ))
            .expect("a vendored .gci"),
        })
        .collect()
}

fn read_folder(files: &[SaveFile]) -> one_saves_convert::Result<Bundle> {
    card::read_folder(Format::GcCard, files, &CardOptions::default())
}

/// Melee's save under another game code and name, which makes it another save.
fn renamed(code: [u8; 6], name: &[u8]) -> SaveFile {
    let mut data = dolphins_folder().remove(1).data;
    data[..6].copy_from_slice(&code);
    data[8..40].fill(0);
    data[8..8 + name.len()].copy_from_slice(name);
    SaveFile { name: "x.gci".into(), data }
}

/// The names a folder of these is written under.
fn names_of(files: &[SaveFile], there: &[SaveFile]) -> Vec<String> {
    let bundle = read_folder(files).expect("reads");
    let written = card::write_folder(Format::GcCard, &bundle, there).expect("writes");
    written.into_iter().map(|file| file.name).collect()
}

#[test]
fn a_gci_folder_is_the_bundle_a_card_of_the_same_saves_is() {
    let folder = dolphins_folder();
    let bundle = read_folder(&folder).expect("reads");
    bundle.validate().expect("valid");
    assert_eq!(Bundle::from_slice(&bundle.to_vec().expect("encodes")).expect("decodes"), bundle);

    // In the order of the names, whatever order they were handed over in.
    let paths: Vec<String> =
        bundle.parts.iter().map(|part| part.path.as_ref().unwrap().to_string()).collect();
    assert_eq!(paths, ["SuperSmashBros0110290334", "f_zero.dat"]);
    assert_eq!(bundle.parts.iter().map(|part| part.slot).collect::<Vec<_>>(), [Some(0), Some(1)]);
    // Dolphin shows a folder as the largest card, and keeps no header of it to carry.
    let map = bundle.header.card.as_ref().unwrap();
    assert_eq!((map.capacity, map.system_area.as_ref()), (2043 * 8192, None));

    // Melee's save is the one a card holding it gives, to the hash. F-Zero GX's is signed for the
    // card it is on, so on another it is another save.
    let card = card_from_gci(&format!("data/saves/macos/dolphin/{MELEE}"));
    let alone = card::read(Format::GcCard, &card, &CardOptions::default()).expect("reads the card");
    assert_eq!(bundle.parts[0].sha256, alone.parts[0].sha256);
    assert_eq!(bundle.parts[0].extensions, alone.parts[0].extensions);

    // And it goes back out as Dolphin wrote it, names and all.
    let mut written = card::write_folder(Format::GcCard, &bundle, &[]).expect("writes");
    written.sort_by(|a, b| b.name.cmp(&a.name));
    assert_eq!(written, folder);
}

/// F-Zero GX signs its save for the card it is on, and refuses it on any other. A folder has no
/// header for it to be signed against, so writing one as a card signs it for the header that gets.
#[test]
fn a_save_signed_for_its_card_is_signed_for_the_one_a_folder_is_written_to() {
    let bundle = read_folder(&dolphins_folder()).expect("reads");
    let image = card::write(Format::GcCard, &bundle).expect("writes");
    assert_eq!(image.len(), 2048 * 8192);

    let on_card = |image: &[u8]| {
        let saves = gc_memcard::MemoryCard::parse(image).expect("reads").into_saves();
        saves.into_iter().find(|save| save.filename == "f_zero.dat").expect("on the card").data
    };
    // The header's 32 bytes, every other word folded together, in the four places the game looks.
    let folded: Vec<u8> = (0..8).map(|at| (0..4).fold(0, |x, row| x ^ image[row * 8 + at])).collect();
    let data = on_card(&image);
    for (at, half) in [(0x2066, 0..2), (0x2060, 2..4), (0x7580, 4..6), (0x2200, 6..8)] {
        assert_eq!(data[at..at + 2], folded[half], "{at:#x}");
    }
    let theirs = &dolphins_folder()[0].data[64..];
    assert_ne!(data[0x2060..0x2068], theirs[0x2060..0x2068], "signed for Dolphin's card before");

    // Nothing else in it moved but the checksum, and a card's own save stays as it is.
    let moved: Vec<usize> = (0..data.len()).filter(|&at| data[at] != theirs[at]).collect();
    let allowed = [0, 1, 0x2060, 0x2061, 0x2066, 0x2067, 0x2200, 0x2201, 0x7580, 0x7581];
    assert!(moved.iter().all(|at| allowed.contains(at)), "{moved:x?}");
    let again = card::read(Format::GcCard, &image, &CardOptions::default()).expect("reads");
    assert_eq!(card::write(Format::GcCard, &again).expect("writes"), image);
}

/// A console refuses a card formatted for the other character set and offers to format it, which
/// would take every save on it.
#[test]
fn a_japanese_folder_is_written_as_a_japanese_console_s_card() {
    let is_japanese = |files: &[SaveFile]| {
        let image = card::write(Format::GcCard, &read_folder(files).expect("reads")).expect("writes");
        gc_memcard::is_shift_jis(&image[..8192])
    };
    let japanese = renamed(*b"GM4J01", b"MarioKart Double Dash!!");
    assert!(is_japanese(std::slice::from_ref(&japanese)));
    assert!(!is_japanese(&dolphins_folder()));
    let mut mixed = dolphins_folder();
    mixed.push(japanese);
    assert!(!is_japanese(&mixed));
}

#[test]
fn a_file_is_named_as_dolphin_names_one() {
    let one = |code: [u8; 6], name: &[u8]| names_of(&[renamed(code, name)], &[]).remove(0);
    assert_eq!(one(*b"GM4E01", b"MarioKart Double Dash!!"), "01-GM4E-MarioKart Double Dash!!.gci");
    // What no filesystem takes, and the escape's own underscores.
    assert_eq!(one(*b"GM4E01", br"5#R%#*EV/31\"), "01-GM4E-5#R%#__2a__EV__2f__31__5c__.gci");
    assert_eq!(one(*b"GM4E01", b"a__b\x01"), "01-GM4E-a__5f____5f__b__01__.gci");
    #[cfg(feature = "shift-jis")]
    {
        assert_eq!(one(*b"GM4J01", b"\x83\x5a\x81\x5b\x83\x75"), "01-GM4J-セーブ.gci");
        assert_eq!(one(*b"GM4P01", b"Donn\xe9es"), "01-GM4P-Données.gci");
    }
}

#[test]
fn a_name_that_is_taken_gets_another_and_a_save_already_there_keeps_its_own() {
    let save = renamed(*b"GM4E01", b"kart");
    let other = SaveFile { name: "01-GM4E-KART.gci".into(), ..renamed(*b"GM4E01", b"someone else's") };
    // As on a disk that takes two cases for one name.
    assert_eq!(names_of(std::slice::from_ref(&save), std::slice::from_ref(&other)), ["01-GM4E-kart0.gci"]);
    let there = SaveFile { name: "my kart.gci".into(), ..save.clone() };
    assert_eq!(names_of(&[save], &[other, there]), ["my kart.gci"]);
    // Two saves whose names differ only in case are two files.
    let two = [renamed(*b"GM4E01", b"a"), SaveFile { name: "y.gci".into(), ..renamed(*b"GM4E01", b"A") }];
    assert_eq!(names_of(&two, &[]), ["01-GM4E-a.gci", "01-GM4E-A0.gci"]);
}

#[test]
fn a_folder_no_card_could_be_is_refused() {
    let refused = |files: &[SaveFile]| read_folder(files).expect_err("refused").to_string();
    assert!(refused(&[]).contains("no .gci files"));

    let mut two = dolphins_folder();
    two.push(SaveFile { name: "copy.gci".into(), ..two[1].clone() });
    let said = refused(&two);
    assert!(said.contains(MELEE) && said.contains("copy.gci"), "{said}");

    let mut cut = dolphins_folder();
    cut[0].data.truncate(64 + 8192);
    assert!(refused(&cut).contains("8P-GFZE-f_zero.dat.gci: not a GCI"), "{}", refused(&cut));

    let many: Vec<SaveFile> = (0..128)
        .map(|n| SaveFile { name: format!("{n}.gci"), ..renamed(*b"GM4E01", format!("{n}").as_bytes()) })
        .collect();
    assert!(refused(&many).contains("128 saves"));
    // Within the count, and past the blocks.
    let large: Vec<SaveFile> = (0..3)
        .map(|n| {
            let mut file = renamed(*b"GM4E01", format!("{n}").as_bytes());
            file.data.resize(64 + 700 * 8192, 0);
            file.data[0x38..0x3A].copy_from_slice(&700u16.to_be_bytes());
            SaveFile { name: format!("{n}.gci"), ..file }
        })
        .collect();
    assert!(refused(&large).contains("2100 blocks"));

    // Nothing but a GameCube card is kept as a folder.
    assert!(card::read_folder(Format::Ps1Card, &dolphins_folder(), &CardOptions::default()).is_err());
    let mut bundle = read_folder(&dolphins_folder()).expect("reads");
    bundle.header.card.as_mut().unwrap().format = one_saves::Slug::parse("ps1-mc").unwrap();
    assert!(card::write_folder(Format::GcCard, &bundle, &[]).unwrap_err().to_string().contains("ps1-mc"));
}

#[test]
fn an_empty_card_is_an_empty_folder() {
    let image = card::blank(Format::GcCard, &card::BlankOptions::default()).expect("builds");
    let bundle = card::read(Format::GcCard, &image, &CardOptions::default()).expect("reads");
    assert_eq!(card::write_folder(Format::GcCard, &bundle, &[]).expect("writes"), []);
}

#[test]
fn one_gci_is_the_card_a_folder_of_it_alone_is() {
    for file in dolphins_folder() {
        let read = |bytes: &[u8]| card::read_save(Format::GcCard, bytes, &CardOptions::default());
        let bundle = read(&file.data).expect("reads");
        assert_eq!(bundle, read_folder(std::slice::from_ref(&file)).expect("reads"), "{}", file.name);
        let written = card::write_folder(Format::GcCard, &bundle, &[]).expect("writes");
        assert_eq!(written, std::slice::from_ref(&file));

        let said = read(&file.data[..64 + 8192]).expect_err("cut short").to_string();
        assert!(said.starts_with("not a GameCube GCI: its entry says"), "{said}");
    }
    assert!(card::read_save(Format::Ps2Card, &[], &CardOptions::default()).is_err());
}
