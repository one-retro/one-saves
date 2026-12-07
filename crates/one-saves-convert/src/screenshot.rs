//! Screenshots on their own, as a [`screenshot`](one_saves::Shape::Screenshot) bundle, and back.
//!
//! A screenshot bundle is one image of what a game showed, tied to the game and to what took it.
//! The image is kept as the emulator wrote it: a PNG stays a PNG and a JPEG a JPEG, since encoding
//! a JPEG again as PNG cannot recover what the first encode dropped and makes the file several
//! times larger. Those are the only two types a screenshot takes, because any image library reads
//! both, so anything else is refused here rather than carried under a type a consumer cannot show.
//!
//! A state's own picture is a `screenshot` part inside the state; see [`crate::state`].

use one_saves::{Aspect, Bundle, Game, Header, Part, PartKind, Shape, Slug, Source};

use crate::error::{Error, Result};

/// The media type of a PNG or a JPEG, from its first bytes, or `None` for anything else.
#[must_use]
pub fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else {
        None
    }
}

/// The extension a screenshot of a media type takes, without the dot.
#[must_use]
pub fn extension(content_type: &str) -> Option<&'static str> {
    match content_type {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        _ => None,
    }
}

/// The pixel size an image states: a PNG's in its header, a JPEG's in its frame header.
#[must_use]
pub fn dimensions(image: &[u8]) -> Option<(u32, u32)> {
    let be16 = |at: usize| image.get(at..at + 2).map(|b| u32::from(u16::from_be_bytes([b[0], b[1]])));
    if image.starts_with(b"\x89PNG\r\n\x1a\n") {
        let width = u32::from_be_bytes(image.get(16..20)?.try_into().ok()?);
        let height = u32::from_be_bytes(image.get(20..24)?.try_into().ok()?);
        return Some((width, height));
    }
    if !image.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    // Walk the segments to the first frame header, SOF0 to SOF15 less the three that are not one.
    let mut at = 2;
    loop {
        if *image.get(at)? != 0xFF {
            return None;
        }
        let marker = *image.get(at + 1)?;
        match marker {
            0xFF => at += 1,
            0x01 | 0xD0..=0xD7 => at += 2,
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                return Some((be16(at + 7)?, be16(at + 5)?));
            }
            0xD9 | 0xDA => return None,
            _ => at += 2 + usize::try_from(be16(at + 2)?).ok()?,
        }
    }
}

/// The ratio a system showed a picture at, where the picture is one of its frames at their own
/// size and that ratio is known.
///
/// A handheld's screen has square pixels, so its frame shows at its own width over height: a Game
/// Boy Advance's 240 by 160 at 3:2, a Game Boy's 160 by 144 at 10:9, one DS screen at 4:3 and both
/// stacked at 2:3, a PSP's 480 by 272 at 30:17. A Super Game Boy's 256 by 224, border and all, went
/// to a TV through a SNES. A SNES and a Mega Drive drew 224 lines of a 4:3 TV in each of their
/// widths. A picture of any other size is no frame this knows, and may be one an emulator already
/// stretched, so it has no ratio here.
#[must_use]
pub fn native_aspect(system: &str, width: u32, height: u32) -> Option<Aspect> {
    let tv = || Aspect::new(4, 3);
    let own = || Aspect::new(width.into(), height.into());
    match (system, width, height) {
        ("gba", 240, 160) | ("gb" | "gbc", 160, 144) | ("nds", 256, 192 | 384) | ("psp", 480, 272) => own(),
        ("gb" | "gbc" | "snes", 256, 224) | ("snes", 512, 224 | 448) | ("genesis", 256 | 320, 224) => tv(),
        _ => None,
    }
}

/// What a screenshot's header says beyond the image.
#[derive(Debug, Clone, Default)]
pub struct ScreenshotOptions {
    /// What took it: the app, and the core where one ran.
    pub source: Option<Source>,
    /// The system the game runs on.
    pub system: Option<Slug>,
    /// The game on the screen.
    pub game: Option<Game>,
    /// A note.
    pub description: Option<String>,
    /// When the bundle was assembled.
    pub bundled_at: Option<i64>,
    /// When the screenshot was taken: ordinarily the image file's modification time.
    pub taken_at: Option<i64>,
    /// The ratio the image shows at. Without one, it is the ratio [`native_aspect`] knows for the
    /// image's size on `system`, if any.
    pub aspect: Option<Aspect>,
}

/// Wraps a PNG or a JPEG as a screenshot bundle.
///
/// # Errors
///
/// [`Error::NotThisFormat`] for an image that is neither, which a producer would have to encode as
/// PNG first.
pub fn read(image: &[u8], options: &ScreenshotOptions) -> Result<Bundle> {
    let content_type = image_type(image).ok_or_else(|| Error::NotThisFormat {
        format: "screenshot",
        why: "it is neither a PNG nor a JPEG, the two types a screenshot takes".into(),
    })?;
    let mut header = Header::new(Shape::Screenshot)
        .system(options.system.clone())
        .game(options.game.clone())
        .source(options.source.clone())
        .bundled_at(options.bundled_at)
        .taken_at(options.taken_at);
    header.description.clone_from(&options.description);
    let aspect = options.aspect.or_else(|| {
        let (width, height) = dimensions(image)?;
        native_aspect(options.system.as_ref()?.as_str(), width, height)
    });
    let part =
        Part::new(0, image.to_vec()).kind(PartKind::Screenshot).content_type(content_type).aspect(aspect);
    let bundle = Bundle::new(header, vec![part]);
    bundle.validate()?;
    Ok(bundle)
}

/// The image a screenshot bundle holds, and its media type.
///
/// A state's picture comes out the same way, so this takes either shape.
///
/// # Errors
///
/// [`Error::NotConvertible`] for a bundle holding no screenshot.
pub fn write(bundle: &Bundle) -> Result<(Vec<u8>, String)> {
    let part = bundle
        .parts
        .iter()
        .find(|part| part.kind == PartKind::Screenshot)
        .ok_or_else(|| Error::NotConvertible("this bundle holds no screenshot".into()))?;
    let content_type = part.content_type.clone().unwrap_or_else(|| "image/png".to_owned());
    Ok((part.payload.clone(), content_type))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PNG's signature and header, which are all a size is read from.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes
    }

    #[test]
    fn a_frame_at_its_systems_own_size_shows_at_its_systems_ratio() {
        let snes = |image: &[u8], aspect| {
            let options =
                ScreenshotOptions { system: Slug::parse("snes").ok(), aspect, ..Default::default() };
            read(image, &options).unwrap().parts[0].aspect
        };
        assert_eq!(snes(&png(256, 224), None), Aspect::new(4, 3));
        // Stretched already, or a size this does not know: no ratio, rather than a guess.
        assert_eq!(snes(&png(1024, 768), None), None);
        // What the caller says wins.
        assert_eq!(snes(&png(256, 224), Aspect::new(8, 7)), Aspect::new(8, 7));
        assert_eq!(read(&png(256, 224), &ScreenshotOptions::default()).unwrap().parts[0].aspect, None);

        assert_eq!(native_aspect("gba", 240, 160), Aspect::new(3, 2));
        assert_eq!(native_aspect("gb", 160, 144), Aspect::new(10, 9));
        assert_eq!(native_aspect("gb", 256, 224), Aspect::new(4, 3), "a Super Game Boy, on a TV");
        assert_eq!(native_aspect("nds", 256, 384), Aspect::new(2, 3));
        assert_eq!(native_aspect("psx", 320, 240), None);
    }

    #[test]
    fn reads_the_size_of_a_png_and_of_a_jpeg() {
        assert_eq!(dimensions(&png(240, 160)), Some((240, 160)));
        // SOI, an APP0 of four bytes, then SOF0: length, precision, height 144, width 160.
        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0, 0xFF, 0xC0, 0, 17, 8, 0, 144, 0, 160, 3];
        assert_eq!(dimensions(&jpeg), Some((160, 144)));
        assert_eq!((dimensions(b"BM6\0"), dimensions(&jpeg[..10])), (None, None));
    }

    #[test]
    fn a_jpeg_stays_a_jpeg() {
        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10, b'J', b'F', b'I', b'F'];
        let bundle = read(&jpeg, &ScreenshotOptions::default()).unwrap();
        assert_eq!(bundle.header.shape, Shape::Screenshot);
        assert_eq!(bundle.parts[0].content_type.as_deref(), Some("image/jpeg"));
        assert_eq!(write(&bundle).unwrap(), (jpeg.to_vec(), "image/jpeg".to_owned()));
    }

    #[test]
    fn anything_else_is_refused_rather_than_mislabelled() {
        assert!(matches!(
            read(b"BM6\0\0\0", &ScreenshotOptions::default()),
            Err(Error::NotThisFormat { .. })
        ));
        assert_eq!(
            (extension("image/png"), extension("image/jpeg"), extension("image/webp")),
            (Some("png"), Some("jpg"), None)
        );
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\0IEND\xaeB`\x82";

    #[test]
    fn what_the_caller_says_of_a_screenshot_goes_in_its_header() {
        let mut game = Game::default();
        game.serial = Some("SCUS-94163".into());
        let options = ScreenshotOptions {
            source: Some(Source::default().app(one_saves::Name::parse("duckstation").ok())),
            system: Slug::parse("psx").ok(),
            game: Some(game),
            description: Some("the first save".into()),
            bundled_at: Some(1_800_000_000),
            taken_at: Some(1_793_380_000),
            aspect: None,
        };
        let header = read(PNG, &options).unwrap().header;
        assert_eq!(header.system, options.system);
        assert_eq!(header.game, options.game);
        assert_eq!(header.source, options.source);
        assert_eq!(header.description, options.description);
        assert_eq!((header.bundled_at, header.taken_at), (Some(1_800_000_000), Some(1_793_380_000)));
    }

    #[test]
    fn a_states_picture_comes_out_as_a_screenshots_does() {
        let source = Source::default().core(one_saves::Name::parse("duckstation").ok());
        let state = Bundle::new(
            Header::new(Shape::State).source(source),
            vec![
                Part::new(0, *b"CORE").kind(PartKind::State),
                Part::new(1, PNG.to_vec()).kind(PartKind::Screenshot).content_type("image/png"),
            ],
        );
        state.validate().unwrap();
        assert_eq!(write(&state).unwrap(), (PNG.to_vec(), "image/png".to_owned()));

        let mut bare = state;
        bare.parts.truncate(1);
        assert!(matches!(write(&bare), Err(Error::NotConvertible(_))), "a state with no picture");
    }
}
