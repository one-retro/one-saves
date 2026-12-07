//! [`x.1sav.icon`](https://docs.1retro.com/specifications/extensions/x.1sav.icon/).

use std::fmt;

use dcbor::{CBOR, Map};

use super::{Extension, only_keys, want_map, want_uint};
use crate::model::Aspect;
use crate::name::ReverseDnsName;

/// The image a console shows for a save, decoded to PNG.
///
/// At the size and in the order the console stored it: nothing here scales, recolours or
/// reorders the picture. The native bytes stay in the payload.
///
/// A still icon is one frame, which carries no hold. An animated icon is two frames or more, and
/// every one carries how long it shows, even where a format runs them all at one rate.
/// [`still`](Self::still) and [`animated`](Self::animated) build each, and reading a value that
/// is neither refuses it.
#[derive(Clone, PartialEq, Eq)]
pub struct Icon {
    /// The frames in display order: one with no hold, or two or more each with one.
    pub frames: Vec<IconFrame>,
    /// The ratio each frame shows at, width over height, where the producer knows it.
    pub aspect: Option<Aspect>,
    /// The wider still image, where a format keeps one.
    pub banner: Option<Vec<u8>>,
    /// The ratio the banner shows at. Only beside [`banner`](Self::banner).
    pub banner_aspect: Option<Aspect>,
}

impl Icon {
    /// An icon of these frames, with no banner.
    ///
    /// The frames are taken as they are; [`still`](Self::still) and [`animated`](Self::animated)
    /// are what keep to the schema.
    #[must_use]
    pub fn new(frames: Vec<IconFrame>) -> Self {
        Icon { frames, aspect: None, banner: None, banner_aspect: None }
    }

    /// A still icon: one frame, with no hold.
    #[must_use]
    pub fn still(png: Vec<u8>) -> Self {
        Icon::new(vec![IconFrame::new(png)])
    }

    /// An animated icon: each frame and how long it shows, in milliseconds.
    ///
    /// One frame is a still icon, whose hold says nothing, so it is dropped.
    #[must_use]
    pub fn animated(frames: impl IntoIterator<Item = (Vec<u8>, u64)>) -> Self {
        let mut frames: Vec<IconFrame> =
            frames.into_iter().map(|(png, hold)| IconFrame::new(png).hold_ms(hold)).collect();
        if let [frame] = frames.as_mut_slice() {
            frame.hold_ms = None;
        }
        Icon::new(frames)
    }

    /// Adds the banner.
    #[must_use]
    pub fn banner(mut self, png: Vec<u8>) -> Self {
        self.banner = Some(png);
        self
    }

    /// States the ratio each frame shows at.
    #[must_use]
    pub fn aspect(mut self, aspect: impl Into<Option<Aspect>>) -> Self {
        self.aspect = aspect.into();
        self
    }

    /// States the ratio the banner shows at. It goes beside a banner, and is refused without one.
    #[must_use]
    pub fn banner_aspect(mut self, aspect: impl Into<Option<Aspect>>) -> Self {
        self.banner_aspect = aspect.into();
        self
    }
}

/// One frame of an [`Icon`], and how long it shows before the next.
#[derive(Clone, PartialEq, Eq)]
pub struct IconFrame {
    /// The frame as a PNG, 1 to 65536 bytes.
    pub png: Vec<u8>,
    /// How long it shows before the next. Every frame of an animated icon has one, and the one
    /// frame of a still icon has none.
    pub hold_ms: Option<u64>,
}

impl IconFrame {
    /// A frame with no stated hold.
    #[must_use]
    pub fn new(png: Vec<u8>) -> Self {
        IconFrame { png, hold_ms: None }
    }

    /// States how long the frame shows.
    #[must_use]
    pub fn hold_ms(mut self, hold_ms: u64) -> Self {
        self.hold_ms = Some(hold_ms);
        self
    }
}

impl Extension for Icon {
    const KEY: ReverseDnsName = ReverseDnsName::from_static("x.1sav.icon");
}

impl From<Icon> for CBOR {
    fn from(icon: Icon) -> Self {
        let frames: Vec<CBOR> = icon
            .frames
            .into_iter()
            .map(|frame| match frame.hold_ms {
                Some(hold) => vec![CBOR::to_byte_string(frame.png), CBOR::from(hold)].into(),
                None => vec![CBOR::to_byte_string(frame.png)].into(),
            })
            .collect();
        let mut map = Map::new();
        map.insert(0u64, frames);
        if let Some(banner) = icon.banner {
            map.insert(1u64, CBOR::to_byte_string(banner));
        }
        if let Some(aspect) = icon.aspect {
            map.insert(2u64, aspect.to_cbor());
        }
        if let Some(aspect) = icon.banner_aspect {
            map.insert(3u64, aspect.to_cbor());
        }
        map.into()
    }
}

fn want_png(value: &CBOR) -> dcbor::Result<Vec<u8>> {
    let bytes = value.as_byte_string().ok_or(dcbor::Error::WrongType)?;
    if (1..=65_536).contains(&bytes.len()) { Ok(bytes.to_vec()) } else { Err(dcbor::Error::OutOfRange) }
}

/// `[width, height]`, above zero and in lowest terms.
fn want_aspect(value: &CBOR) -> dcbor::Result<Aspect> {
    let items = value.as_array().ok_or(dcbor::Error::WrongType)?;
    let [width, height] = items else { return Err(dcbor::Error::OutOfRange) };
    Aspect::exactly(want_uint(width)?, want_uint(height)?).ok_or(dcbor::Error::OutOfRange)
}

impl TryFrom<CBOR> for Icon {
    type Error = dcbor::Error;

    fn try_from(value: CBOR) -> dcbor::Result<Self> {
        let map = want_map(&value)?;
        only_keys(map, &[0, 1, 2, 3])?;
        let frames = map.get::<u64, CBOR>(0).ok_or(dcbor::Error::MissingMapKey)?;
        let frames = frames.as_array().ok_or(dcbor::Error::WrongType)?;
        if frames.is_empty() {
            return Err(dcbor::Error::OutOfRange);
        }
        // A still icon's one frame has no hold, and every frame of an animated one has one.
        let animated = frames.len() > 1;
        let frames = frames
            .iter()
            .map(|frame| {
                let frame = frame.as_array().ok_or(dcbor::Error::WrongType)?;
                match frame {
                    [png] if !animated => Ok(IconFrame::new(want_png(png)?)),
                    [png, hold] if animated => Ok(IconFrame::new(want_png(png)?).hold_ms(want_uint(hold)?)),
                    _ => Err(dcbor::Error::OutOfRange),
                }
            })
            .collect::<dcbor::Result<_>>()?;
        let banner = map.get::<u64, CBOR>(1).map(|value| want_png(&value)).transpose()?;
        let aspect = |key: u64| map.get::<u64, CBOR>(key).map(|value| want_aspect(&value)).transpose();
        let banner_aspect = aspect(3)?;
        // A ratio for a banner there is not says nothing.
        if banner_aspect.is_some() && banner.is_none() {
            return Err(dcbor::Error::MissingMapKey);
        }
        Ok(Icon { frames, aspect: aspect(2)?, banner, banner_aspect })
    }
}

/// A PNG in a `Debug` line: its length, since its bytes would run to thousands of numbers.
struct Png<'a>(&'a [u8]);

impl fmt::Debug for Png<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<{} bytes of PNG>", self.0.len())
    }
}

impl fmt::Debug for Icon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Icon")
            .field("frames", &self.frames)
            .field("aspect", &self.aspect)
            .field("banner", &self.banner.as_deref().map(Png))
            .field("banner_aspect", &self.banner_aspect)
            .finish()
    }
}

impl fmt::Debug for IconFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IconFrame").field("png", &Png(&self.png)).field("hold_ms", &self.hold_ms).finish()
    }
}

/// The pixel size a PNG states in its header, when it is a PNG.
fn dimensions(png: &[u8]) -> Option<(u32, u32)> {
    if png.get(..8)? != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let width = u32::from_be_bytes(png.get(16..20)?.try_into().ok()?);
    let height = u32::from_be_bytes(png.get(20..24)?.try_into().ok()?);
    Some((width, height))
}

impl fmt::Display for Icon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.frames.len();
        write!(f, "{count} frame{}", if count == 1 { "" } else { "s" })?;
        if let Some((width, height)) = self.frames.first().and_then(|frame| dimensions(&frame.png)) {
            write!(f, ", {width}x{height}")?;
        }
        if let Some(aspect) = self.aspect {
            write!(f, " at {aspect}")?;
        }
        if let Some(banner) = &self.banner {
            match dimensions(banner) {
                Some((width, height)) => write!(f, ", banner {width}x{height}")?,
                None => f.write_str(", banner")?,
            }
            if let Some(aspect) = self.banner_aspect {
                write!(f, " at {aspect}")?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first 24 bytes of a PNG, which are all a listing reads.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes
    }

    #[test]
    fn round_trips_and_shows_its_size() {
        let icon = Icon::animated([(png(16, 16), 166), (png(16, 16), 83)]).banner(png(96, 32));
        assert_eq!(Icon::try_from(CBOR::from(icon.clone())).unwrap(), icon);
        assert_eq!(icon.to_string(), "2 frames, 16x16, banner 96x32");
        // A picture's bytes are its length in a `Debug` line, not thousands of numbers.
        assert_eq!(
            format!("{:?}", icon.frames[0]),
            "IconFrame { png: <24 bytes of PNG>, hold_ms: Some(166) }"
        );
    }

    #[test]
    fn says_how_wide_its_frames_and_banner_show_in_lowest_terms() {
        let icon = Icon::still(png(16, 16))
            .aspect(Aspect::new(4, 3))
            .banner(png(96, 32))
            .banner_aspect(Aspect::new(6, 2));
        assert_eq!(Icon::try_from(CBOR::from(icon.clone())).unwrap(), icon);
        assert_eq!(icon.to_string(), "1 frame, 16x16 at 4:3, banner 96x32 at 3:1");

        let with = |key: u64, value: CBOR| {
            let mut map = CBOR::from(Icon::still(png(16, 16)).banner(png(96, 32))).as_map().unwrap().clone();
            map.insert(key, value);
            Icon::try_from(CBOR::from(map))
        };
        let pair = |w: u64, h: u64| CBOR::from(vec![CBOR::from(w), CBOR::from(h)]);
        assert!(with(2, pair(4, 3)).is_ok());
        assert!(with(2, pair(8, 6)).is_err(), "not in lowest terms");
        assert!(with(3, pair(4, 0)).is_err(), "a side of no length");
        assert!(with(2, CBOR::from(vec![CBOR::from(4u64)])).is_err(), "one side");

        let no_banner = Icon::still(png(16, 16)).banner_aspect(Aspect::new(3, 1));
        assert!(Icon::try_from(CBOR::from(no_banner)).is_err(), "a banner's ratio with no banner");
    }

    #[test]
    fn refuses_an_icon_with_no_frame() {
        assert!(Icon::try_from(CBOR::from(Icon::new(Vec::new()))).is_err());
    }

    #[test]
    fn a_still_has_no_hold_and_every_animated_frame_has_one() {
        let still = Icon::still(png(16, 16));
        assert_eq!(Icon::try_from(CBOR::from(still.clone())).unwrap(), still);
        assert_eq!(Icon::animated([(png(16, 16), 250)]), still, "one frame is a still");

        let held_still = Icon::new(vec![IconFrame::new(png(16, 16)).hold_ms(250)]);
        assert!(Icon::try_from(CBOR::from(held_still)).is_err(), "a still with a hold");
        let unheld = Icon::new(vec![IconFrame::new(png(16, 16)).hold_ms(250), IconFrame::new(png(16, 16))]);
        assert!(Icon::try_from(CBOR::from(unheld)).is_err(), "an animated frame without one");
    }
}
