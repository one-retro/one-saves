//! Paths: where a part's bytes sat, the name they go by as a file, and the names an archive keeps.
//!
//! Since 0.13 a path is a list of segments rather than text joined by `/`. Each segment is carried
//! whole, so nothing inside one separates anything, and no name has to be escaped to fit. A
//! segment holds neither `/` nor `\`, and is never empty, `.` or `..`, so joining the segments with
//! either separator gives the names the path holds and no others, and a path never climbs out of
//! the folder a consumer writes it into.

use core::fmt;
use core::str::FromStr;

/// Why a list of segments is not a path.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PathError {
    /// The path held no segment. A path that would name nothing is left out instead.
    Empty,
    /// A segment was empty.
    EmptySegment,
    /// A segment was `.` or `..`, which would name the folder a path starts in or climb out of it.
    DotSegment,
    /// A segment held `/` or `\`, which a consumer's filesystem would read as a separator.
    Separator(char),
    /// A segment ran past 255 bytes, the most a filesystem keeps for one name.
    SegmentTooLong(usize),
    /// The segments ran past 512 bytes together.
    TooLong(usize),
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PathError::Empty => f.write_str("holds no segment; a path that names nothing is left out"),
            PathError::EmptySegment => f.write_str("holds an empty segment"),
            PathError::DotSegment => f.write_str("holds a `.` or `..` segment"),
            PathError::Separator(separator) => write!(f, "holds a segment with `{separator}` in it"),
            PathError::SegmentTooLong(len) => {
                write!(
                    f,
                    "holds a segment of {len} bytes, past the {} a segment takes",
                    Path::MAX_SEGMENT_LEN
                )
            }
            PathError::TooLong(len) => {
                write!(f, "runs {len} bytes, past the {}-byte cap", Path::MAX_LEN)
            }
        }
    }
}

impl core::error::Error for PathError {}

/// A path: a list of segments, outermost first.
///
/// `["BWNETCNF", "icon.sys"]` is the file `icon.sys` in the directory `BWNETCNF`, and
/// `["BASLUS-00594"]` is a name alone. A path always holds a segment, and every one is checked when
/// it is built, so a `Path` is never one the format refuses.
///
/// Two paths compare segment by segment, each by its UTF-8 bytes, and a path that runs out first
/// sorts first: `["a"]`, then `["a", "b"]`, then `["ab"]`. That is the order the format keeps a
/// list keyed by path in, and the one [`Ord`] gives.
///
/// ```
/// use one_saves::Path;
///
/// let path = Path::parse("BWNETCNF/icon.sys").unwrap();
/// assert_eq!(path.segments(), ["BWNETCNF", "icon.sys"]);
/// assert_eq!(path.file_name(), "icon.sys");
/// assert_eq!(path.to_string(), "BWNETCNF/icon.sys");
///
/// assert!(Path::parse("../bios.bin").is_err());
/// assert!(Path::new(["a\\b"]).is_err());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Path {
    segments: Vec<String>,
}

impl Path {
    /// The most bytes one segment may run.
    pub const MAX_SEGMENT_LEN: usize = 255;

    /// The most bytes a path's segments may run together.
    ///
    /// Bytes rather than characters, since that is what a consumer sizing the head region has to
    /// budget for.
    pub const MAX_LEN: usize = 512;

    /// A path of these segments, outermost first.
    ///
    /// # Errors
    ///
    /// When there is no segment, when one is empty, `.` or `..`, holds `/` or `\`, or runs past 255
    /// bytes, or when they run past 512 bytes together.
    pub fn new<I, S>(segments: I) -> Result<Self, PathError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let segments: Vec<String> = segments.into_iter().map(Into::into).collect();
        Self::check(&segments)?;
        Ok(Path { segments })
    }

    /// A path of one segment: a name alone.
    ///
    /// # Errors
    ///
    /// As [`new`](Path::new) does for that one segment.
    pub fn name(segment: impl Into<String>) -> Result<Self, PathError> {
        Path::new([segment.into()])
    }

    /// A path written with `/` between its segments, as [`Display`](fmt::Display) writes one.
    ///
    /// A segment holds no `/`, so the text splits one way only. A `/` at either end, or two
    /// together, leaves an empty segment, which no path holds.
    ///
    /// # Errors
    ///
    /// As [`new`](Path::new) does for the segments the text splits into.
    pub fn parse(text: &str) -> Result<Self, PathError> {
        if text.is_empty() {
            return Err(PathError::Empty);
        }
        Path::new(text.split('/'))
    }

    /// Checks a list of segments without building a path of them.
    ///
    /// # Errors
    ///
    /// As [`new`](Path::new).
    pub fn check<S: AsRef<str>>(segments: &[S]) -> Result<(), PathError> {
        if segments.is_empty() {
            return Err(PathError::Empty);
        }
        let mut total = 0usize;
        for segment in segments {
            let segment = segment.as_ref();
            check_segment(segment)?;
            total += segment.len();
        }
        if total > Self::MAX_LEN {
            return Err(PathError::TooLong(total));
        }
        Ok(())
    }

    /// The segments, outermost first. Never empty.
    #[must_use]
    pub fn segments(&self) -> &[String] {
        &self.segments
    }

    /// The last segment: the name of what the path names, without the directories around it.
    #[must_use]
    pub fn file_name(&self) -> &str {
        // A path holds a segment, always.
        self.segments.last().map_or("", String::as_str)
    }

    /// The path of the directory this one sits in, or `None` for a name alone.
    #[must_use]
    pub fn parent(&self) -> Option<Path> {
        match self.segments.split_last() {
            Some((_, parent)) if !parent.is_empty() => Some(Path { segments: parent.to_vec() }),
            _ => None,
        }
    }

    /// This path with one segment more at its end.
    ///
    /// # Errors
    ///
    /// When the segment is not one a path holds, or the path would run past 512 bytes.
    pub fn join(&self, segment: impl Into<String>) -> Result<Path, PathError> {
        let mut segments = self.segments.clone();
        segments.push(segment.into());
        Path::new(segments)
    }

    /// How many bytes the segments run together, which is what the 512-byte cap counts.
    #[must_use]
    pub fn len(&self) -> usize {
        self.segments.iter().map(String::len).sum()
    }

    /// Always false: a path holds a segment. Here so [`len`](Path::len) has its usual companion.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }
}

/// Checks one segment: not empty, `.` or `..`, no `/` or `\`, and at most 255 bytes.
fn check_segment(segment: &str) -> Result<(), PathError> {
    if segment.is_empty() {
        return Err(PathError::EmptySegment);
    }
    if matches!(segment, "." | "..") {
        return Err(PathError::DotSegment);
    }
    if let Some(separator) = segment.chars().find(|&character| matches!(character, '/' | '\\')) {
        return Err(PathError::Separator(separator));
    }
    if segment.len() > Path::MAX_SEGMENT_LEN {
        return Err(PathError::SegmentTooLong(segment.len()));
    }
    Ok(())
}

impl fmt::Display for Path {
    /// The segments joined by `/`, which none of them holds.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, segment) in self.segments.iter().enumerate() {
            if index > 0 {
                f.write_str("/")?;
            }
            f.write_str(segment)?;
        }
        Ok(())
    }
}

impl FromStr for Path {
    type Err = PathError;

    /// As [`Path::parse`].
    fn from_str(text: &str) -> Result<Self, PathError> {
        Path::parse(text)
    }
}

impl TryFrom<&str> for Path {
    type Error = PathError;

    /// As [`Path::parse`].
    fn try_from(text: &str) -> Result<Self, PathError> {
        Path::parse(text)
    }
}

impl AsRef<[String]> for Path {
    fn as_ref(&self) -> &[String] {
        &self.segments
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_holds_a_segment_and_every_one_is_a_name() {
        assert_eq!(Path::new(Vec::<String>::new()), Err(PathError::Empty));
        assert_eq!(Path::parse(""), Err(PathError::Empty));
        assert_eq!(Path::new([""]), Err(PathError::EmptySegment));
        assert_eq!(Path::parse("/a"), Err(PathError::EmptySegment));
        assert_eq!(Path::parse("a//b"), Err(PathError::EmptySegment));
        assert_eq!(Path::parse("a/"), Err(PathError::EmptySegment));
        assert_eq!(Path::new(["."]), Err(PathError::DotSegment));
        assert_eq!(Path::parse("a/../b"), Err(PathError::DotSegment));
        assert_eq!(Path::new(["a/b"]), Err(PathError::Separator('/')));
        assert_eq!(Path::new(["a\\b"]), Err(PathError::Separator('\\')));
        // A dot that is not the whole segment is a name like any other.
        Path::new([".hidden", "..x", "a.b."]).unwrap();
    }

    #[test]
    fn a_segment_runs_255_bytes_and_a_path_512() {
        Path::new(["a".repeat(255)]).unwrap();
        assert_eq!(Path::new(["a".repeat(256)]), Err(PathError::SegmentTooLong(256)));
        Path::new(["a".repeat(255), "b".repeat(255), "c".repeat(2)]).unwrap();
        assert_eq!(
            Path::new(["a".repeat(255), "b".repeat(255), "c".repeat(3)]),
            Err(PathError::TooLong(513))
        );
        // Bytes, not characters.
        assert_eq!(Path::new(["é".repeat(128)]), Err(PathError::SegmentTooLong(256)));
    }

    #[test]
    fn a_path_that_runs_out_first_sorts_first() {
        let path = |text: &str| Path::parse(text).unwrap();
        let mut paths = vec![path("ab"), path("a/b"), path("a"), path("B")];
        paths.sort();
        assert_eq!(paths, [path("B"), path("a"), path("a/b"), path("ab")]);
    }

    #[test]
    fn a_path_knows_its_name_and_where_it_sits() {
        let path = Path::parse("BWNETCNF/icon.sys").unwrap();
        assert_eq!(path.file_name(), "icon.sys");
        assert_eq!(path.parent(), Some(Path::name("BWNETCNF").unwrap()));
        assert_eq!(Path::name("BASLUS-00594").unwrap().parent(), None);
        assert_eq!(path.parent().unwrap().join("icon.sys").unwrap(), path);
        assert_eq!(path.len(), 16);
        assert_eq!(path.to_string().parse::<Path>().unwrap(), path);
    }
}
