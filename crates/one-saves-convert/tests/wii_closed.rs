//! A Wii's export in a build without `wii-export`, which carries one whole and opens none.

#![cfg(not(feature = "wii-export"))]

#[path = "support/wii.rs"]
mod support;

use one_saves_convert::Error;
use one_saves_convert::wii::{self, Content, WiiOptions, WiiSave};

use support::{DISC, banner, export, file};

#[test]
fn an_export_is_carried_whole_and_opening_it_names_the_feature() {
    let bytes = export(DISC, &banner("Super Mario Galaxy", ""), &[file("game.bin", b"stars")]);
    let error = wii::open_export(&bytes).unwrap_err();
    assert!(matches!(error, Error::Unsupported { feature: "wii-export", .. }), "{error}");

    let save = WiiSave { title_id: None, content: Content::Export(bytes.clone()), sd: Vec::new() };
    let bundle = wii::read(&save, &WiiOptions::default()).unwrap();
    bundle.validate().unwrap();
    // The title is in plain text, and what is under the cipher is left out.
    let written = wii::write(&bundle).unwrap();
    assert_eq!((written.title_id, written.content), (Some(DISC), Content::Export(bytes)));
    assert!(bundle.header.extensions.is_empty(), "no name was read out of a closed export");
}
