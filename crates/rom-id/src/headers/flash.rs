//! Flash: a SWF movie's header and its `FileAttributes` tag, and the
//! [`flash`](https://docs.1retro.com/specifications/media/flash/) medium they describe.
//!
//! A SWF file opens with a signature, the SWF version and the file's length. In an uncompressed
//! movie, `FWS`, the stage's size, the frame rate and the frame count follow, and then the tags.
//! Since SWF 8 the first tag is `FileAttributes`, whose flags say whether the movie's code is
//! ActionScript 3. A `CWS` movie is compressed with zlib after its first eight bytes, and a `ZWS`
//! one with LZMA, so only those eight bytes can be read as they are.
//!
//! The [SWF File Format Specification](https://open-flash.github.io/mirrors/swf-spec-19.pdf),
//! version 19, is the reference for every field.

use super::HeaderReader;

/// The `FileAttributes` tag's code.
const FILE_ATTRIBUTES: u16 = 69;
/// `FileAttributes`'s flag for ActionScript 3, in its first byte.
const ACTION_SCRIPT_3: u8 = 0x08;
/// The longest `FileAttributes` body the reader keeps. The specification's is four bytes, and a
/// longer one is kept whole, up to this.
const MAX_ATTRIBUTES: usize = 64;

/// A SWF movie's header, and its first tag where that is `FileAttributes`.
///
/// ```
/// use rom_id::headers::{HeaderReader, flash::SwfHeader};
///
/// // SWF 10, a 640 by 480 stage in 15-bit twips, 24 fps, one frame, and ActionScript 3.
/// let movie = b"FWS\x0A\x1B\x00\x00\x00\x78\x00\x06\x40\x00\x00\x12\xC0\x00\x00\x18\x01\x00\x44\x11\x08\x00\x00\x00";
/// let header = SwfHeader::read(movie).unwrap();
/// assert_eq!((header.version, header.stage_size(), header.avm()), (10, Some((640, 480)), Some(2)));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwfHeader {
    /// The signature: `FWS` for an uncompressed movie, `CWS` for one zlib compresses and `ZWS`
    /// for one LZMA compresses.
    pub signature: [u8; 3],
    /// The SWF version.
    pub version: u8,
    /// The length of the whole movie, uncompressed, in bytes.
    pub file_length: u32,
    /// What follows in an uncompressed movie. `None` for a compressed one, whose rest the reader
    /// does not read.
    pub movie: Option<SwfMovie>,
}

/// What an uncompressed movie's header holds after its first eight bytes, and its first tag where
/// that is `FileAttributes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwfMovie {
    /// The stage, in twips.
    pub frame_size: Rect,
    /// The frame rate, an 8.8 fixed-point number of frames a second.
    pub frame_rate: u16,
    /// How many frames the movie has.
    pub frame_count: u16,
    /// The first tag, where it is `FileAttributes`. `None` for a movie whose first tag is any
    /// other, or that has none.
    pub file_attributes: Option<FileAttributes>,
}

/// A rectangle as SWF packs one: a 5-bit field width and four signed fields of that many bits,
/// padded to a whole byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    /// How many bits each field takes, 0 to 31.
    pub bits: u8,
    /// The left edge.
    pub x_min: i32,
    /// The right edge.
    pub x_max: i32,
    /// The top edge.
    pub y_min: i32,
    /// The bottom edge.
    pub y_max: i32,
    /// The bits that pad the last byte, as they were, in its low bits.
    pub padding: u8,
}

/// A `FileAttributes` tag: its record header as it was written, and its body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileAttributes {
    /// The record header's first field: the tag's code (69) in the top ten bits and its length,
    /// or `0x3F` for a long one, in the bottom six.
    pub tag_code_and_length: u16,
    /// The length that follows a long record header.
    pub long_length: Option<u32>,
    /// The tag's body, four bytes in the specification: ActionScript 3 is bit 3 of the first.
    pub flags: Vec<u8>,
}

impl HeaderReader for SwfHeader {
    /// Reads the header at the start of a SWF file.
    ///
    /// The reader takes a movie uncompressed, `FWS`, as a player does once it has inflated one:
    /// the first eight bytes, with `F` for the signature's first letter, and the rest
    /// uncompressed. Given a compressed `CWS` or `ZWS` file as it is, it reads its first eight
    /// bytes alone.
    fn read(file: &[u8]) -> Option<Self> {
        let head = file.get(..8)?;
        if !matches!(head[0], b'F' | b'C' | b'Z') || head[1..3] != *b"WS" {
            return None;
        }
        let mut header = SwfHeader {
            signature: head[..3].try_into().ok()?,
            version: head[3],
            file_length: u32::from_le_bytes(head[4..8].try_into().ok()?),
            movie: None,
        };
        if head[0] != b'F' {
            return Some(header);
        }
        let (frame_size, rect_len) = Rect::read(&file[8..])?;
        let at = 8 + rect_len;
        let rest = file.get(at..at + 4)?;
        let frame_rate = u16::from_le_bytes([rest[0], rest[1]]);
        let frame_count = u16::from_le_bytes([rest[2], rest[3]]);
        let file_attributes = FileAttributes::read(&file[at + 4..]);
        header.movie = Some(SwfMovie { frame_size, frame_rate, frame_count, file_attributes });
        Some(header)
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = self.signature.to_vec();
        bytes.push(self.version);
        bytes.extend_from_slice(&self.file_length.to_le_bytes());
        if let Some(movie) = &self.movie {
            bytes.extend(movie.frame_size.to_bytes());
            bytes.extend_from_slice(&movie.frame_rate.to_le_bytes());
            bytes.extend_from_slice(&movie.frame_count.to_le_bytes());
            if let Some(attributes) = &movie.file_attributes {
                bytes.extend_from_slice(&attributes.tag_code_and_length.to_le_bytes());
                if let Some(long) = attributes.long_length {
                    bytes.extend_from_slice(&long.to_le_bytes());
                }
                bytes.extend_from_slice(&attributes.flags);
            }
        }
        bytes
    }
}

impl Rect {
    /// The rectangle at the start of `bytes`, and how many bytes it took.
    fn read(bytes: &[u8]) -> Option<(Rect, usize)> {
        let bits = bytes.first()? >> 3;
        let total = 5 + 4 * usize::from(bits);
        let len = total.div_ceil(8);
        let packed = bytes.get(..len)?;
        let mut reader = Bits { bytes: packed, at: 5 };
        let mut field = || {
            let raw = reader.take(bits);
            // Sign-extend from `bits` bits.
            if bits == 0 {
                0
            } else {
                (raw << (32 - u32::from(bits))).cast_signed() >> (32 - u32::from(bits))
            }
        };
        let (x_min, x_max, y_min, y_max) = (field(), field(), field(), field());
        let pad = u8::try_from(len * 8 - total).ok()?;
        let padding = u8::try_from(reader.take(pad)).ok()?;
        Some((Rect { bits, x_min, x_max, y_min, y_max, padding }, len))
    }

    /// The rectangle packed as it was read.
    fn to_bytes(self) -> Vec<u8> {
        let total = 5 + 4 * usize::from(self.bits);
        let mut writer = BitWriter::default();
        writer.put(u32::from(self.bits), 5);
        for field in [self.x_min, self.x_max, self.y_min, self.y_max] {
            let mask = if self.bits == 0 { 0 } else { u32::MAX >> (32 - u32::from(self.bits)) };
            writer.put(field.cast_unsigned() & mask, self.bits);
        }
        writer.put(u32::from(self.padding), u8::try_from(total.div_ceil(8) * 8 - total).unwrap_or(0));
        writer.bytes
    }
}

/// Bits read most significant first, as SWF packs them.
struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    /// The next `n` bits, up to 32, as an unsigned number.
    fn take(&mut self, n: u8) -> u32 {
        let mut value = 0u32;
        for _ in 0..n {
            let bit = (self.bytes[self.at / 8] >> (7 - self.at % 8)) & 1;
            value = (value << 1) | u32::from(bit);
            self.at += 1;
        }
        value
    }
}

/// Bits written most significant first.
#[derive(Default)]
struct BitWriter {
    bytes: Vec<u8>,
    at: usize,
}

impl BitWriter {
    /// Writes the low `n` bits of `value`.
    fn put(&mut self, value: u32, n: u8) {
        for i in (0..n).rev() {
            if self.at.is_multiple_of(8) {
                self.bytes.push(0);
            }
            let bit = u8::from((value >> i) & 1 == 1);
            let last = self.bytes.len() - 1;
            self.bytes[last] |= bit << (7 - self.at % 8);
            self.at += 1;
        }
    }
}

impl FileAttributes {
    /// The tag at the start of `tags`, where it is `FileAttributes` and its body is there whole.
    fn read(tags: &[u8]) -> Option<FileAttributes> {
        let tag_code_and_length = u16::from_le_bytes(tags.get(..2)?.try_into().ok()?);
        if tag_code_and_length >> 6 != FILE_ATTRIBUTES {
            return None;
        }
        let (long_length, len, body_at) = match tag_code_and_length & 0x3F {
            0x3F => {
                let long = u32::from_le_bytes(tags.get(2..6)?.try_into().ok()?);
                (Some(long), usize::try_from(long).ok()?, 6)
            }
            short => (None, usize::from(short), 2),
        };
        if len > MAX_ATTRIBUTES {
            return None;
        }
        let flags = tags.get(body_at..body_at + len)?.to_vec();
        Some(FileAttributes { tag_code_and_length, long_length, flags })
    }
}

impl SwfHeader {
    /// The stage's width and height in pixels, twenty twips to one and rounded down, for an
    /// uncompressed movie whose stage is no narrower or shorter than nothing.
    #[must_use]
    pub fn stage_size(&self) -> Option<(u64, u64)> {
        let rect = self.movie.as_ref()?.frame_size;
        let side =
            |min: i32, max: i32| u64::try_from(i64::from(max) - i64::from(min)).ok().map(|twips| twips / 20);
        side(rect.x_min, rect.x_max).zip(side(rect.y_min, rect.y_max))
    }

    /// The ActionScript virtual machine the movie needs: 2 where its first tag is
    /// `FileAttributes` with the ActionScript 3 flag set, and 1 for any other uncompressed movie.
    /// `None` for a compressed movie, whose tags the reader did not see, and for a
    /// `FileAttributes` tag with no body.
    #[must_use]
    pub fn avm(&self) -> Option<u8> {
        match &self.movie.as_ref()?.file_attributes {
            None => Some(1),
            Some(attributes) => {
                attributes.flags.first().map(|&flags| if flags & ACTION_SCRIPT_3 != 0 { 2 } else { 1 })
            }
        }
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::SwfHeader;
    use crate::headers::values::slug;

    /// The `flash` medium a SWF header describes, keys 8 to 11 as the page defines them.
    ///
    /// A compressed movie read as it is gives its version alone: its stage and its tags are
    /// compressed. A version of 0, and a side of the stage shorter than a pixel, are left out.
    impl From<&SwfHeader> for Medium {
        fn from(header: &SwfHeader) -> Medium {
            let mut medium = Medium::new(slug("flash"));
            if header.version > 0 {
                medium = medium.kind_key(8, header.version);
            }
            if let Some(avm) = header.avm() {
                medium = medium.kind_key(9, avm);
            }
            if let Some((width, height)) = header.stage_size() {
                if width > 0 {
                    medium = medium.kind_key(10, width);
                }
                if height > 0 {
                    medium = medium.kind_key(11, height);
                }
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// An uncompressed movie: this version, a stage of `width` by `height` pixels at 30 fps, and
    /// `tag` as its first tag.
    fn movie(version: u8, width: i32, height: i32, tag: &[u8]) -> Vec<u8> {
        let rect = Rect { bits: 16, x_min: 0, x_max: width * 20, y_min: 0, y_max: height * 20, padding: 0 };
        let mut file = b"FWS".to_vec();
        file.push(version);
        file.extend_from_slice(&0u32.to_le_bytes());
        file.extend(rect.to_bytes());
        file.extend_from_slice(&[0x00, 0x1E, 0x01, 0x00]);
        file.extend_from_slice(tag);
        file.extend_from_slice(&[0x00, 0x00]);
        let len = u32::try_from(file.len()).unwrap();
        file[4..8].copy_from_slice(&len.to_le_bytes());
        file
    }

    /// A `FileAttributes` tag in the short form, with these flags.
    fn file_attributes(flags: u8) -> Vec<u8> {
        let mut tag = ((FILE_ATTRIBUTES << 6) | 4).to_le_bytes().to_vec();
        tag.extend_from_slice(&[flags, 0, 0, 0]);
        tag
    }

    #[test]
    fn the_stage_and_the_actionscript_machine_are_read() {
        let as3: SwfHeader = read_back(&movie(10, 640, 480, &file_attributes(0x08)));
        assert_eq!((as3.version, as3.stage_size(), as3.avm()), (10, Some((640, 480)), Some(2)));
        let movie_ = as3.movie.as_ref().unwrap();
        assert_eq!((movie_.frame_rate, movie_.frame_count, movie_.frame_size.bits), (0x1E00, 1, 16));
        // FileAttributes without the flag, and a movie whose first tag is another.
        assert_eq!(read_back::<SwfHeader>(&movie(9, 550, 400, &file_attributes(0x01))).avm(), Some(1));
        let old: SwfHeader = read_back(&movie(6, 550, 400, &[0x40, 0x00]));
        assert_eq!((old.avm(), old.movie.unwrap().file_attributes), (Some(1), None));
    }

    #[test]
    fn a_long_record_header_and_odd_padding_are_kept() {
        let mut tag = ((FILE_ATTRIBUTES << 6) | 0x3F).to_le_bytes().to_vec();
        tag.extend_from_slice(&4u32.to_le_bytes());
        tag.extend_from_slice(&[0x08, 0, 0, 0]);
        let mut file = movie(9, 320, 240, &tag);
        // Bits past the rectangle's fields that are not zero: 5 + 4 * 16 is 69 bits, so 3 pad.
        file[8 + 8] |= 0x05;
        let header: SwfHeader = read_back(&file);
        let movie_ = header.movie.unwrap();
        assert_eq!((movie_.frame_size.padding, movie_.file_attributes.unwrap().long_length), (5, Some(4)));
    }

    #[test]
    fn a_negative_edge_is_read_as_one() {
        let rect = Rect { bits: 15, x_min: -200, x_max: 12_600, y_min: 20, y_max: 9_620, padding: 0 };
        let (read, len) = Rect::read(&rect.to_bytes()).unwrap();
        assert_eq!((read, len), (rect, 9));
    }

    #[test]
    fn a_compressed_movie_gives_its_first_eight_bytes() {
        let mut file = b"CWS\x0A\x00\x10\x00\x00".to_vec();
        file.extend_from_slice(&[0x78, 0x9C, 0x01, 0x02]);
        let header: SwfHeader = read_back(&file);
        assert_eq!(
            (header.version, header.file_length, header.stage_size(), header.avm()),
            (10, 0x1000, None, None)
        );
        assert_eq!(header.movie, None);
        assert_eq!(read_back::<SwfHeader>(b"ZWS\x0D\x00\x10\x00\x00").signature, *b"ZWS");
    }

    #[test]
    fn what_is_not_a_swf_header_is_not_read() {
        assert_eq!(SwfHeader::read(b"FLV\x01\x05\x00\x00\x00\x09"), None);
        assert_eq!(SwfHeader::read(b"FWS\x0A"), None, "too short");
        // An uncompressed movie that stops inside its rectangle.
        assert_eq!(SwfHeader::read(b"FWS\x0A\x20\x00\x00\x00\x80\x00"), None);
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<SwfHeader>(2000, |noise: &mut Noise| {
            let len = 8 + usize::from(noise.byte() % 64);
            let mut file = noise.bytes(len);
            file[0] = b"FFFCZ"[usize::from(noise.byte() % 5)];
            file[1..3].copy_from_slice(b"WS");
            // Some of them with FileAttributes first, short or long.
            if len > 8 && file[0] == b'F' {
                let bits = file[8] >> 3;
                let at = 8 + (5 + 4 * usize::from(bits)).div_ceil(8) + 4;
                if at + 6 <= len && noise.byte() & 1 == 0 {
                    let short = noise.byte() & 7;
                    let code = (FILE_ATTRIBUTES << 6) | if short == 7 { 0x3F } else { u16::from(short) };
                    file[at..at + 2].copy_from_slice(&code.to_le_bytes());
                    if short == 7 {
                        file[at + 2..at + 6].copy_from_slice(&u32::from(noise.byte() % 8).to_le_bytes());
                    }
                }
            }
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{file_attributes, movie};
        use crate::headers::flash::SwfHeader;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(file: &[u8]) -> Medium {
            let medium = Medium::from(&read_back::<SwfHeader>(file));
            conforms(&medium);
            medium
        }

        #[test]
        fn the_pages_example() {
            let expected = Medium::new(slug("flash"))
                .kind_key(8, 10u64)
                .kind_key(9, 2u64)
                .kind_key(10, 640u64)
                .kind_key(11, 480u64);
            assert_eq!(medium(&movie(10, 640, 480, &file_attributes(0x08))), expected);
        }

        #[test]
        fn a_compressed_movie_gives_its_version_alone() {
            let expected = Medium::new(slug("flash")).kind_key(8, 9u64);
            assert_eq!(medium(b"CWS\x09\x00\x10\x00\x00\x78\x9C"), expected);
        }

        #[test]
        fn a_stage_of_no_size_is_left_out() {
            let expected = Medium::new(slug("flash")).kind_key(8, 5u64).kind_key(9, 1u64);
            assert_eq!(medium(&movie(5, 0, 0, &[])), expected);
        }
    }
}
