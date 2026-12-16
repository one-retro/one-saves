//! Where a header reader's bytes come from: the whole file, or the windows of it a [`Probe`] was
//! given.
//!
//! # Bounded reads
//!
//! A header reader takes the bytes its header sits in, `&[u8]`. Identification has to work on a
//! file it never holds whole: a caller hands [`Probe`] the few windows it asks for, and a
//! multi-GiB image costs no more to identify than a small one. Most headers sit at a fixed place,
//! but a few readers look further, at places that depend on the file:
//!
//! - the SNES reader looks at the instruction the reset vector points at, anywhere in the bank,
//!   to tell where the header sits;
//! - the Game Boy reader looks for an MMM01's menu in the last 32 KiB, and an MBC1M's second
//!   game at $40100;
//! - the NES, Game Boy, GBA and SNES readers take the file's length;
//! - the Master System reader follows an SDSC header's pointers to its strings;
//! - the 64DD reader tries the next block where the first holds no system record.
//!
//! So the readers identification uses read through [`Source`]: a length, and `len` bytes at an
//! offset where they can be had. `[u8]` is one, which is all `HeaderReader::read` passes, so it
//! stays a thin wrapper. [`View`] is the other: the windows a probe was given, which answers a
//! lookup from them and notes each lookup inside the file it cannot answer.
//!
//! [`Probe::windows`] first lists the fixed windows every header this crate identifies can sit
//! in, which settle nearly every file in one round. After a caller supplies them, it runs every
//! identification parser over a view of what it holds, and lists the lookups they missed. A
//! caller reads those and asks again, until the list is empty. Then the readers have seen the
//! same bytes they would have in the whole file, so the answer is the one
//! [`identify_bytes`](crate::identify_bytes) gives.
//!
//! The other ways were weighed and set aside. A list of windows each reader declares would repeat
//! the reader's logic. Where the SNES reader looks depends on the reset vector it read, so the
//! list would hold a second copy of that rule, free to drift from the first. A view that records
//! misses makes the reader's own lookups the list. Reading every reader's furthest reach up front
//! would mean the SNES bank's 32 KiB and a 64DD disk's eight system blocks on every probe.
//!
//! # What identification does not read
//!
//! Some readers go on past the header into the data behind it. The GBA reader scans the whole ROM
//! for its libraries' ID strings, the CRT reader walks every CHIP packet, and the FDS reader counts
//! the sides one after another. Those would cost a read of the whole file, or a round for each
//! packet or side. Of what they find, identification would use only a GMod3's flash and a GBA's
//! save chip and clock. It leaves those out, and reads these headers alone. A caller holding the
//! file calls `HeaderReader::read` for the rest, or [`gba_save`].
//!
//! The readers' own lookups are bounded too. A SNES reader looks at one byte past its header, an
//! SDSC string is read in pieces that double, and a 64DD reader checks a block's first record
//! before it reads the block. And a probe stops asking after [`MAX_ROUNDS`] rounds, so no file can
//! keep it asking.
//!
//! [`gba_save`]: crate::gba_save
//!
//! [`Probe`]: crate::Probe
//! [`Probe::windows`]: crate::Probe::windows

use std::cell::RefCell;
use std::ops::Range;

/// The most rounds a probe asks for. The first holds the fixed windows, which settle nearly every
/// file. A SNES ROM whose reset vector points past them takes a second, an SDSC header's strings
/// a second or more, and a 64DD development disk a third.
pub(crate) const MAX_ROUNDS: u32 = 16;

/// A file a header is read from, as far as it can be: its length, and its bytes at an offset.
///
/// A lookup answers `None` where the bytes run past the end of the file, as slicing a `[u8]` does,
/// and on a probe's view also where they were not read. A reader treats either as the header not
/// being there, so a reader reads the same through either.
pub(crate) trait Source {
    /// The file's length in bytes.
    fn size(&self) -> u64;

    /// `len` bytes from `at`, where the file has them and they were read.
    fn bytes(&self, at: u64, len: usize) -> Option<&[u8]>;

    /// The byte at `at`.
    fn byte(&self, at: u64) -> Option<u8> {
        self.bytes(at, 1).map(|bytes| bytes[0])
    }

    /// `N` bytes from `at`.
    fn array<const N: usize>(&self, at: u64) -> Option<&[u8; N]> {
        self.bytes(at, N)?.try_into().ok()
    }

    /// Whether the file holds `prefix` at `at`.
    fn holds(&self, at: u64, prefix: &[u8]) -> bool {
        self.bytes(at, prefix.len()) == Some(prefix)
    }

    /// Up to `max` bytes from `at`, fewer where the file ends first: what a reader scans for the
    /// byte that ends a string.
    fn up_to(&self, at: u64, max: usize) -> Option<&[u8]> {
        let left = usize::try_from(self.size().checked_sub(at)?).unwrap_or(usize::MAX);
        self.bytes(at, max.min(left))
    }
}

impl Source for [u8] {
    fn size(&self) -> u64 {
        self.len() as u64
    }

    fn bytes(&self, at: u64, len: usize) -> Option<&[u8]> {
        slice(self, at, len)
    }
}

/// `len` bytes of `bytes` from `at`, when it has them.
pub(crate) fn slice(bytes: &[u8], at: u64, len: usize) -> Option<&[u8]> {
    let at = usize::try_from(at).ok()?;
    bytes.get(at..at.checked_add(len)?)
}

/// A file from `skip` bytes on: a SNES ROM behind the copier's header in front of it.
pub(crate) struct Skip<'a, S: Source + ?Sized> {
    /// The whole file.
    pub(crate) file: &'a S,
    /// How many of its bytes come first.
    pub(crate) skip: u64,
}

impl<S: Source + ?Sized> Source for Skip<'_, S> {
    fn size(&self) -> u64 {
        self.file.size().saturating_sub(self.skip)
    }

    fn bytes(&self, at: u64, len: usize) -> Option<&[u8]> {
        self.file.bytes(self.skip.checked_add(at)?, len)
    }
}

/// Bytes at known offsets of a file whose length is known: the whole file, or the windows a
/// [`Probe`](crate::Probe) was given. What every identification parser reads through, so the two
/// paths cannot disagree.
#[derive(Debug, Clone, Copy)]
pub(crate) struct View<'a> {
    /// The file's length.
    pub(crate) len: u64,
    /// The whole file, where the caller holds it.
    pub(crate) whole: Option<&'a [u8]>,
    /// The windows read, each at its offset, sorted and apart.
    pub(crate) reads: &'a [(u64, Vec<u8>)],
    /// Where to note each lookup inside the file the windows could not answer, for a probe
    /// finding out what to ask for next.
    pub(crate) missed: Option<&'a RefCell<Vec<Range<u64>>>>,
}

impl<'a> View<'a> {
    /// The whole of `rom`.
    pub(crate) fn whole(rom: &'a [u8]) -> Self {
        View { len: rom.len() as u64, whole: Some(rom), reads: &[], missed: None }
    }
}

impl Source for View<'_> {
    fn size(&self) -> u64 {
        self.len
    }

    fn bytes(&self, at: u64, len: usize) -> Option<&[u8]> {
        if let Some(rom) = self.whole {
            return slice(rom, at, len);
        }
        let end = at.checked_add(len as u64)?;
        if end > self.len {
            return None;
        }
        if len == 0 {
            return Some(&[]);
        }
        let found = self.reads.iter().find_map(|(start, bytes)| slice(bytes, at.checked_sub(*start)?, len));
        if found.is_none()
            && let Some(missed) = self.missed
        {
            missed.borrow_mut().push(at..end);
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lookup_past_the_end_is_none_and_not_a_miss() {
        let missed = RefCell::new(Vec::new());
        let reads = [(0x10, vec![1, 2, 3, 4])];
        let view = View { len: 0x100, whole: None, reads: &reads, missed: Some(&missed) };
        assert_eq!(view.bytes(0x11, 2), Some(&[2, 3][..]));
        assert_eq!(view.bytes(0x12, 4), None, "half of it was read");
        assert_eq!(view.bytes(0xFF, 2), None, "past the end");
        assert_eq!(view.bytes(0x50, 0), Some(&[][..]));
        assert_eq!(missed.into_inner(), vec![0x12..0x16]);
    }

    #[test]
    fn up_to_stops_at_the_end_of_the_file() {
        let file = [1u8, 2, 3];
        assert_eq!(file[..].up_to(1, 10), Some(&[2, 3][..]));
        assert_eq!(file[..].up_to(3, 10), Some(&[][..]));
        assert_eq!(file[..].up_to(4, 10), None);
        let skipped = Skip { file: &file[..], skip: 1 };
        assert_eq!((skipped.size(), skipped.bytes(0, 2)), (2, Some(&[2, 3][..])));
    }
}
