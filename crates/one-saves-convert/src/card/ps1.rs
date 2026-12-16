//! PlayStation memory cards.
//!
//! The filesystem itself lives in [`ps1_memcard`], which is a standalone crate because a PS1 card
//! is a genuinely reusable format and nothing about reading one needs this container. What is here
//! is the adapter: the mapping between a card's saves and a bundle's nested parts.
//!
//! A save's directory entry is its [`dirent`](one_saves::Part::dirent), verbatim and opaque; its
//! filename is the [`path`](one_saves::Part::path), which is what tells two saves of one game
//! apart; and the directory index it occupied is the [`slot`](one_saves::Part::slot).
//!
//! What the bundle does *not* record is where a save's blocks sat. No console addresses a save by
//! block and every tool that moves saves between cards throws that field away, so a writer
//! allocates fresh blocks at the destination.

use one_saves::{Bundle, Game};
use ps1_memcard::{CardBuilder, MemoryCard, Save};

use crate::CardOptions;
use crate::card::{card_header, card_image_part, image_only, nested_saves, path_of_name, save_part_with};
use crate::detect::Format;
use crate::error::{Error, Result};
use crate::label::{shift_jis_field, value as label};

/// What the format is called, for error messages.
const FORMAT: &str = Format::Ps1Card.label();

/// The card format slug a bundle carries.
pub const CARD_FORMAT: &str = match Format::Ps1Card.card_format() {
    Some(slug) => slug,
    None => panic!("a PS1 card is a card format"),
};

/// The system slug these saves are for.
pub const SYSTEM: &str = match Format::Ps1Card.system() {
    Some(slug) => slug,
    None => panic!("a PS1 card holds saves for a system"),
};

/// Whether these bytes look like a PS1 card, in any of its containers.
#[must_use]
pub fn detect(bytes: &[u8]) -> bool {
    ps1_memcard::detect(bytes)
}

/// Where a PS1 save keeps what the console shows for it, all of it in the save's first block.
mod header {
    /// What a save block starts with, so a block that is not one is not read as one.
    pub(super) const MAGIC: &[u8] = b"SC";
    /// The title, in Shift-JIS, padded to its full width.
    pub(super) const TITLE: usize = 0x04;
    pub(super) const TITLE_LEN: usize = 64;

    // The rest of the block describes the icon, so without `icon` nothing reads it.
    #[cfg(feature = "icon")]
    pub(super) use icon::*;

    #[cfg(feature = "icon")]
    mod icon {
        /// How many icon frames the save carries, in the low nibble.
        pub(crate) const FRAMES: usize = 0x02;
        /// Sixteen colours, each a little-endian BGR555.
        pub(crate) const CLUT: usize = 0x60;
        /// Where the frames start, each 16x16 at four bits a pixel.
        pub(crate) const ICON: usize = 0x80;
        pub(crate) const FRAME_LEN: usize = 128;
        pub(crate) const SIDE: usize = 16;
        /// The most a save may carry, which is what the frame count is masked against.
        pub(crate) const MAX_FRAMES: u8 = 3;
    }
}

/// The title the console lists a save under.
fn title_of(data: &[u8]) -> Option<one_saves::extension::Label> {
    if !data.starts_with(header::MAGIC) {
        return None;
    }
    label(shift_jis_field(data.get(header::TITLE..header::TITLE + header::TITLE_LEN)?), None)
}

/// The icon a PS1 save carries: up to three frames of 16x16, against sixteen colours.
///
/// Four bits a pixel, and the **high** nibble is the left one of each pair. That is not what a
/// reader of the PS1's texture formats would assume, and reading it the other way round gives a
/// picture that still looks like something: every pair of pixels is swapped, which combs each
/// solid shape into stripes a pixel wide. The order here is the one that draws the Gran Turismo
/// card under `data/saves` as solid shapes rather than as a comb.
///
/// A save states no hold for its frames: the console runs them at a rate of its own, which no
/// source this follows writes down. An animated icon's every frame carries one, so each is given
/// [`FRAME_HOLD_MS`], the rate 1cards has always animated them at.
#[cfg(feature = "icon")]
fn pictures(data: &[u8]) -> Option<one_saves::extension::Icon> {
    let mut frames = frames(data)?;
    if frames.len() > 1 {
        for frame in &mut frames {
            frame.hold_ms = Some(FRAME_HOLD_MS);
        }
    }
    crate::icon::value(frames, None)
}

/// How long each frame of an animated PS1 icon shows, in milliseconds.
///
/// Not the console's figure, which nothing this follows records, but the four frames a second
/// 1cards animates them at.
#[cfg(feature = "icon")]
const FRAME_HOLD_MS: u64 = 250;

/// Every frame of a PS1 save's icon, in display order.
#[cfg(feature = "icon")]
fn frames(data: &[u8]) -> Option<Vec<one_saves::extension::IconFrame>> {
    use crate::icon::Rgba;
    use one_saves::extension::IconFrame;

    if !data.starts_with(header::MAGIC) {
        return None;
    }
    let count = (data.get(header::FRAMES)? & 0x0f).min(header::MAX_FRAMES);
    let clut = data.get(header::CLUT..header::CLUT + 32)?;

    let mut frames = Vec::new();
    for index in 0..usize::from(count) {
        let at = header::ICON + index * header::FRAME_LEN;
        let bytes = data.get(at..at + header::FRAME_LEN)?;
        let side = header::SIDE;
        // Not tiled: a PS1 icon is scanlines, so the tile is the whole row.
        let rgba = Rgba::from_tiles(side, side, (side, 1), |pixel| {
            let byte = bytes[pixel / 2];
            let entry = if pixel % 2 == 0 { byte >> 4 } else { byte & 0x0f };
            bgr555(u16::from_le_bytes([clut[usize::from(entry) * 2], clut[usize::from(entry) * 2 + 1]]))
        });
        // A PS1 icon holds no timing of its own; the console runs the frames at its own rate.
        frames.push(IconFrame::new(rgba.to_png()?));
    }
    Some(frames)
}

/// One BGR555 colour, in which an all-zero entry is transparent rather than black.
#[cfg(feature = "icon")]
fn bgr555(value: u16) -> [u8; 4] {
    if value == 0 {
        return [0, 0, 0, 0];
    }
    let scale = |channel: u16| u8::try_from(u32::from(channel) * 255 / 31).expect("a byte");
    [scale(value & 31), scale((value >> 5) & 31), scale((value >> 10) & 31), 255]
}

/// Reads a card into a bundle: one nested bundle per save.
pub fn read(bytes: &[u8], options: &CardOptions) -> Result<Bundle> {
    let card = MemoryCard::parse(bytes).map_err(into_error)?;

    let mut parts = Vec::new();
    for save in card.saves() {
        let game = ps1_memcard::serial_from_filename(&save.name).map(|serial| Game::default().serial(serial));

        // The title and the picture are both in the save's first block, so both travel with it.
        let mut inner = one_saves::Extensions::new();
        if let Some(title) = title_of(&save.data) {
            inner.insert(title);
        }
        #[cfg(feature = "icon")]
        if let Some(icon) = pictures(&save.data) {
            inner.insert(icon);
        }
        let mut part = save_part_with(Format::Ps1Card, parts.len(), save.data.clone(), game, options, inner)?
            .slot(u64::try_from(save.slot).expect("slot fits"))
            .dirent(save.dirent.clone());
        part.path = path_of_name(&save.name);
        parts.push(part);
    }

    if parts.is_empty() {
        parts.push(card_image_part(0, card.image(), &options.role_for(Format::Ps1Card)));
    }

    Ok(Bundle::new(
        card_header(Format::Ps1Card, card.capacity(), card.system_area().map(<[u8]>::to_vec), options),
        parts,
    ))
}

/// Writes a bundle back out as a raw 128 KiB card.
///
/// Everything structural is regenerated: the block chains, the directory, every checksum and the
/// header block.
pub fn write(bundle: &Bundle) -> Result<Vec<u8>> {
    // A card with nothing on it carries a whole-card image rather than nested saves, and writing
    // it back is a byte copy.
    if let Some(image) = image_only(bundle)? {
        return Ok(image);
    }

    let mut builder = CardBuilder::new();
    if let Some(area) = bundle.header.card.as_ref().and_then(|card| card.system_area.as_ref()) {
        builder.system_area(area.clone());
    }
    for save in nested_saves(bundle)? {
        builder.add(Save {
            slot: 0,
            name: save.path.map(|path| path.to_string()).unwrap_or_default(),
            dirent: save.dirent.unwrap_or_default(),
            data: save.bytes,
        });
    }
    builder.build().map_err(into_error)
}

fn into_error(source: ps1_memcard::Error) -> Error {
    match source {
        ps1_memcard::Error::WrongLength(found) => Error::WrongLength {
            format: FORMAT,
            expected: "131072 bytes, or that behind a DexDrive, VGS or PSP header",
            found,
        },
        ps1_memcard::Error::NotAMemoryCard => {
            Error::NotThisFormat { format: FORMAT, why: "the header block does not open with \"MC\"".into() }
        }
        ps1_memcard::Error::Corrupt(why) => Error::Corrupt { format: FORMAT, why },
        other => Error::NotConvertible(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use one_saves::PartKind;

    /// A title frame asking for three icon frames, each a solid block of colour `n`, its first two
    /// alike, as Gran Turismo's are.
    #[cfg(feature = "icon")]
    fn three_frame_title() -> Vec<u8> {
        let mut data = vec![0u8; header::ICON + 3 * header::FRAME_LEN];
        data[..2].copy_from_slice(header::MAGIC);
        data[header::FRAMES] = 0x13;
        // A grey of a different shade for each colour.
        for colour in 1u16..4 {
            let at = header::CLUT + usize::from(colour) * 2;
            data[at..at + 2].copy_from_slice(&(colour * 8 * 0x0421).to_le_bytes());
        }
        for (frame, colour) in [1u8, 1, 2].into_iter().enumerate() {
            let at = header::ICON + frame * header::FRAME_LEN;
            data[at..at + header::FRAME_LEN].fill(colour << 4 | colour);
        }
        data
    }

    #[cfg(feature = "icon")]
    #[test]
    fn every_frame_is_walked_and_each_holds_as_long_as_the_next() {
        let data = three_frame_title();
        let icon = pictures(&data).expect("an icon");
        assert_eq!(icon.frames.len(), 3, "the header asks for three");
        assert_eq!(icon.frames[0].png, icon.frames[1].png, "the first two frames are one picture");
        assert_ne!(icon.frames[2].png, icon.frames[0].png, "and the third is another, so they are walked");
        assert!(
            icon.frames.iter().all(|frame| frame.hold_ms == Some(FRAME_HOLD_MS)),
            "an animated icon's every frame holds"
        );

        // One frame is a still, which holds for as long as it is shown.
        let mut still = data;
        still[header::FRAMES] = 0x11;
        let icon = pictures(&still).expect("an icon");
        assert_eq!((icon.frames.len(), icon.frames[0].hold_ms), (1, None));
    }

    /// Builds a card holding the given saves, each of the given block count.
    fn card_with(saves: &[(&str, usize)]) -> Vec<u8> {
        let mut builder = CardBuilder::new();
        for (name, blocks) in saves {
            builder.add(Save {
                slot: 0,
                name: (*name).to_owned(),
                dirent: Vec::new(),
                // Patterned payload, so an off-by-one that copied the wrong block shows up.
                data: (0..blocks * ps1_memcard::BLOCK)
                    .map(|byte| u8::try_from(byte & 0xff).expect("masked to a byte"))
                    .collect(),
            });
        }
        builder.build().expect("builds")
    }

    /// Final Fantasy VIII names its saves with the PocketStation's `P` where the dash goes. The
    /// save names the disc's serial, and goes back onto a card under the name it came off with,
    /// since that is the one the game looks for.
    #[test]
    fn a_pocketstation_save_names_the_discs_serial_and_keeps_its_own_name() {
        let card = card_with(&[("BASLUSP00892042600", 1)]);
        let bundle = read(&card, &CardOptions::default()).expect("reads");

        assert_eq!(bundle.parts[0].game.as_ref().unwrap().serial.as_deref(), Some("SLUS-00892"));
        assert_eq!(
            bundle.parts[0].path.as_ref().map(ToString::to_string).as_deref(),
            Some("BASLUSP00892042600")
        );

        let written = MemoryCard::parse(&write(&bundle).expect("writes")).expect("parses");
        let names: Vec<&str> = written.saves().iter().map(|save| save.name.as_str()).collect();
        assert_eq!(names, ["BASLUSP00892042600"]);
    }

    #[test]
    fn reads_a_card_of_three_saves_two_for_one_game() {
        // The worked example from the Memory Cards specification.
        let card = card_with(&[("BASCUS-94163FF7-S01", 1), ("BASCUS-94163FF7-S03", 1), ("BASLUS-00594", 1)]);
        let bundle = read(&card, &CardOptions::default()).expect("reads");

        assert_eq!(bundle.header.system.as_ref().unwrap().as_str(), "psx");
        let card_map = bundle.header.card.as_ref().expect("is a card");
        assert_eq!(card_map.format.as_str(), "ps1-mc");
        assert_eq!(card_map.capacity, 131_072);
        // The card holds three saves and no header game, because none of them describes the card.
        assert_eq!(bundle.parts.len(), 3);
        assert!(bundle.header.game.is_none());

        assert_eq!(
            bundle.parts[0].path.as_ref().map(ToString::to_string).as_deref(),
            Some("BASCUS-94163FF7-S01")
        );
        assert_eq!(bundle.parts[0].slot, Some(1));
        assert_eq!(bundle.parts[0].dirent.as_ref().map(Vec::len), Some(128));
        assert_eq!(bundle.parts[2].game.as_ref().unwrap().serial.as_deref(), Some("SLUS-00594"));

        // The two Final Fantasy VII entries carry byte-identical game maps and are told apart only
        // by path and slot.
        assert_eq!(bundle.parts[0].game, bundle.parts[1].game);
        assert_ne!(bundle.parts[0].path, bundle.parts[1].path);
        bundle.validate().expect("a card is a valid bundle");
    }

    #[test]
    fn a_save_spanning_two_blocks_is_one_part_of_both() {
        let card = card_with(&[("BASLUS-00594", 2)]);
        let bundle = read(&card, &CardOptions::default()).expect("reads");
        assert_eq!(bundle.parts.len(), 1);

        let inner = Bundle::from_slice(&bundle.parts[0].payload).expect("inner bundle");
        // Every block the save occupied, and the fact that they were not adjacent is not recorded.
        assert_eq!(inner.parts[0].payload.len(), 16384);
    }

    #[test]
    fn a_card_round_trips_through_a_bundle() {
        let card = card_with(&[("BASCUS-94163FF7-S01", 1), ("BASLUS-00594", 2)]);
        let bundle = read(&card, &CardOptions::default()).expect("reads");
        let rebuilt = write(&bundle).expect("writes");
        assert_eq!(rebuilt.len(), ps1_memcard::CAPACITY);
        assert_eq!(rebuilt, card, "a card a writer regenerates should match what it read");
    }

    #[test]
    fn a_formatted_card_with_nothing_on_it_becomes_a_card_image() {
        // A real card with all fifteen slots free. It is still a card and worth carrying, and a
        // whole-card image is the only part it can have, since there is no save to nest.
        let card = card_with(&[]);
        let bundle = read(&card, &CardOptions::default()).expect("an empty card is still a card");

        assert_eq!(bundle.parts.len(), 1);
        assert_eq!(bundle.parts[0].kind, PartKind::CardImage);
        assert_eq!(bundle.parts[0].payload.len(), ps1_memcard::CAPACITY);
        assert_eq!(bundle.header.card.as_ref().unwrap().format.as_str(), "ps1-mc");
        bundle.validate().expect("valid bundle");

        // Writing it back is a byte copy rather than a rebuild.
        assert_eq!(write(&bundle).expect("writes"), card);
    }

    #[test]
    fn an_image_kept_beside_the_splits_is_not_what_a_writer_rebuilds_from() {
        // The spec allows both: the image as a byte-exact archive, the splits for portability.
        // The splits are the source; the image is the archive.
        let card = card_with(&[("BASLUS-00594", 1)]);
        let mut bundle = read(&card, &CardOptions::default()).expect("reads");
        let role = bundle.parts[0].role.clone().unwrap();
        bundle.parts.push(card_image_part(1, &card, &role));

        // Still rebuilt from the nested save, not short-circuited to the image.
        assert_eq!(image_only(&bundle).unwrap(), None);
        assert_eq!(write(&bundle).expect("writes"), card);
    }

    #[test]
    fn a_container_reads_the_same_as_the_bare_card() {
        let card = card_with(&[("BASLUS-00594", 1)]);
        let mut vgs = vec![0u8; 64];
        vgs[..4].copy_from_slice(b"VgsM");
        vgs.extend_from_slice(&card);

        let bundle = read(&vgs, &CardOptions::default()).expect("reads");
        assert_eq!(bundle.parts[0].path.as_ref().map(ToString::to_string).as_deref(), Some("BASLUS-00594"));
        // The wrapper is not part of the card, so writing back gives the bare bytes.
        assert_eq!(write(&bundle).expect("writes"), card);
    }

    #[test]
    fn something_that_is_not_a_card_is_refused_in_this_format_s_words() {
        assert!(matches!(
            read(&[1, 2, 3], &CardOptions::default()),
            Err(Error::WrongLength { format: FORMAT, .. })
        ));
        assert!(matches!(
            read(&vec![0u8; ps1_memcard::CAPACITY], &CardOptions::default()),
            Err(Error::NotThisFormat { .. })
        ));
    }
}
