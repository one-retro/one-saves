//! Excerpts: the few bytes of a ROM a save state points at and does not hold.
//!
//! A core reads some of what it shows straight from the ROM, and its state keeps no copy. A SNES's
//! HDMA tables are the case this was made for: the state keeps each channel's registers, which
//! point at a table that is often in the ROM. A consumer with the state and no ROM cannot draw the
//! screen without them, so the Universal Saves Format carries them in `excerpt` parts. See the
//! [specification](https://docs.1retro.com/specifications/states/#rom-excerpts).
//!
//! A producer collects the bytes the core read, each a [`Read`], and [`excerpts`] turns them into
//! the runs the format asks for: joined where they continue each other, split where the bus stops
//! being consecutive, ordered, cut where the ROM ends, and no more than [`LIMIT`] bytes in all.
//! [`snes::hdma`] is the producer for a SNES's HDMA.
//!
//! The bytes are the game's own, which is why a producer carries only what the state points at,
//! and a consumer never writes them out as a ROM.

use std::collections::BTreeSet;

pub mod snes;

/// The most bytes a state's excerpts may hold between them.
///
/// Eight HDMA channels reading an indirect table and its data on every one of 240 lines come to
/// 13,440, so that is the largest case known.
pub const LIMIT: u64 = 16_384;

/// One byte a core read from the ROM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Read {
    /// Where the byte sits in the ROM, counted from 0, in the form a catalog hashes it: no dumper's
    /// header, and an N64 ROM big-endian. It may lie past the ROM's end.
    pub offset: u64,
    /// Where the core read it on its CPU's bus, where that alone says which byte of the ROM it is.
    pub address: Option<u64>,
}

/// One run of a ROM's bytes, as an `excerpt` part carries it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Excerpt {
    /// Where the first byte sits in the ROM.
    pub offset: u64,
    /// Where the core read the first byte, on its CPU's bus. Byte `i` was read at `address + i`.
    pub address: Option<u64>,
    /// The bytes, as far as the ROM holds them: none at all for a run past its end.
    pub bytes: Vec<u8>,
    /// How many bytes the run asked for, where the ROM ended before that many.
    pub requested: Option<u64>,
}

/// Why no excerpts came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The bus addresses do not say which byte of the ROM they read, since a chip on the cartridge
    /// switches which part of the ROM a bank shows. A SNES with an SA-1, an S-DD1 or an SPC7110 is
    /// one.
    Unmapped,
    /// The excerpts would hold this many bytes between them, more than [`LIMIT`].
    ///
    /// It is refused rather than cut down. A cut would leave a consumer a screen with pieces
    /// missing and no way to tell, and which pieces to drop is no producer's to choose. No real
    /// state comes near the limit, so reaching it means the registers are not what a core keeps.
    TooLarge(u64),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Unmapped => f.write_str(
                "the cartridge switches its ROM's banks, so an address does not say which byte it reads",
            ),
            Error::TooLarge(bytes) => {
                write!(f, "the excerpts hold {bytes} bytes, past the {LIMIT} a state may carry")
            }
        }
    }
}

impl std::error::Error for Error {}

/// The excerpts of `rom` that hold the bytes `reads` names, as the format asks for them.
///
/// - Each byte is carried once, however often it was read.
/// - Two runs join where the second starts inside the first or right after it. Two runs with
///   addresses also need their addresses as far apart as their offsets, so a run splits where the
///   bus stops being consecutive, and two mirrors of one part of the ROM stay apart.
/// - A state's excerpts all carry an address or none does. So where any read has no address, no
///   excerpt gets one: every read is placed by its offset alone, and mirrors become one run.
/// - Where the ROM ends inside a run, the run holds what is there, and `requested` says how long
///   it is.
/// - They are in ascending order of `offset`, then of `address`.
///
/// `rom` is the ROM in the form a catalog hashes it, as [`Read::offset`] counts it.
///
/// ```
/// use rom_id::excerpt::{Read, excerpts};
///
/// let rom: Vec<u8> = (0..=255).collect();
/// // A LoROM bank ends at $00:FFFF, and the next starts at $01:8000: one run of the ROM, two on
/// // the bus.
/// let reads = [(0xFE, 0x00_FFFE), (0xFF, 0x00_FFFF), (0x100, 0x01_8000)]
///     .map(|(offset, address)| Read { offset, address: Some(address) });
/// let runs = excerpts(&rom, reads).unwrap();
/// assert_eq!(runs.len(), 2);
/// assert_eq!((runs[0].bytes.as_slice(), runs[0].requested), (&[0xFE, 0xFF][..], None));
/// assert_eq!((runs[1].bytes.len(), runs[1].requested), (0, Some(1)), "past the ROM's end");
/// ```
pub fn excerpts(rom: &[u8], reads: impl IntoIterator<Item = Read>) -> Result<Vec<Excerpt>, Error> {
    let mut unaddressed = BTreeSet::new();
    // Keyed by the distance from offset to address, which a run keeps all along.
    let mut addressed = BTreeSet::new();
    for read in reads {
        match read.address {
            None => {
                unaddressed.insert(read.offset);
            }
            Some(address) => {
                addressed.insert((i128::from(address) - i128::from(read.offset), read.offset));
            }
        }
    }
    // A run with an address and a run without could continue each other and not be joined, so
    // one read with no address puts every read by its offset alone.
    if !unaddressed.is_empty() {
        unaddressed.extend(addressed.iter().map(|&(_, offset)| offset));
        addressed.clear();
    }

    let mut out: Vec<Excerpt> = runs(unaddressed.into_iter().map(|offset| (None, offset)))
        .into_iter()
        .chain(runs(addressed.into_iter().map(|(distance, offset)| (Some(distance), offset))))
        .map(|(distance, offset, len)| {
            let start = usize::try_from(offset).unwrap_or(usize::MAX).min(rom.len());
            let end = usize::try_from(offset.saturating_add(len)).unwrap_or(usize::MAX).min(rom.len());
            let bytes = rom[start..end].to_vec();
            let address = distance.map(|distance| {
                u64::try_from(i128::from(offset) + distance)
                    .expect("an address read on a bus is no negative number")
            });
            let requested = (bytes.len() as u64) < len;
            Excerpt { offset, address, bytes, requested: requested.then_some(len) }
        })
        .collect();
    out.sort_by_key(|excerpt| (excerpt.offset, excerpt.address));

    let held: u64 = out.iter().map(|excerpt| excerpt.bytes.len() as u64).sum();
    if held > LIMIT {
        return Err(Error::TooLarge(held));
    }
    Ok(out)
}

/// The runs of consecutive offsets in `reads`, sorted by key and then offset, that share a key:
/// each its key, its first offset and its length.
fn runs<K: PartialEq + Copy>(reads: impl IntoIterator<Item = (K, u64)>) -> Vec<(K, u64, u64)> {
    let mut runs: Vec<(K, u64, u64)> = Vec::new();
    for (key, offset) in reads {
        match runs.last_mut() {
            Some((last, start, len)) if *last == key && *start + *len == offset => *len += 1,
            _ => runs.push((key, offset, 1)),
        }
    }
    runs
}

#[cfg(feature = "medium")]
impl Excerpt {
    /// The `excerpt` part that carries this run, as part `id` of a state.
    #[must_use]
    pub fn to_part(&self, id: u64) -> one_saves::Part {
        one_saves::Part::excerpt(id, self.offset, self.bytes.clone())
            .address(self.address)
            .requested(self.requested)
    }
}

/// The `excerpt` parts that carry `excerpts`, numbered from `first_id`, in the order the format
/// keeps them, which is the order [`excerpts`] gives.
#[cfg(feature = "medium")]
#[must_use]
pub fn parts(excerpts: &[Excerpt], first_id: u64) -> Vec<one_saves::Part> {
    excerpts.iter().zip(first_id..).map(|(excerpt, id)| excerpt.to_part(id)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(offset: u64, address: u64) -> Read {
        Read { offset, address: Some(address) }
    }

    fn by_offset(offset: u64) -> Read {
        Read { offset, address: None }
    }

    #[test]
    fn reads_that_continue_or_overlap_are_one_run() {
        let rom = [1, 2, 3, 4, 5, 6, 7, 8];
        let runs = excerpts(&rom, [at(2, 0x8002), at(3, 0x8003), at(3, 0x8003), at(4, 0x8004)]).unwrap();
        assert_eq!(
            runs,
            [Excerpt { offset: 2, address: Some(0x8002), bytes: vec![3, 4, 5], requested: None }]
        );
    }

    #[test]
    fn mirrors_stay_apart_and_sort_by_address() {
        let rom = [0; 16];
        let runs =
            excerpts(&rom, [at(0, 0x80_8000), at(1, 0x80_8001), at(0, 0x00_8000), at(1, 0x00_8001)]).unwrap();
        let places: Vec<_> = runs.iter().map(|run| (run.offset, run.address, run.bytes.len())).collect();
        assert_eq!(places, [(0, Some(0x00_8000), 2), (0, Some(0x80_8000), 2)]);
    }

    #[test]
    fn one_read_with_no_address_leaves_every_excerpt_without_one() {
        let rom = [0; 16];
        let reads =
            [at(2, 0x8002), by_offset(4), at(3, 0x10_8003), at(5, 0x8005), at(6, 0x8006), at(9, 0x8009)];
        let runs = excerpts(&rom, reads).unwrap();
        let places: Vec<_> = runs.iter().map(|run| (run.offset, run.address, run.bytes.len())).collect();
        assert_eq!(places, [(2, None, 5), (9, None, 1)]);
    }

    #[test]
    fn what_comes_out_is_what_the_format_takes() {
        // Reads that overlap, continue, mirror and run past the end, with and without addresses.
        let rom: Vec<u8> = (0..=255).collect();
        let mut noise = 0x9E37_79B9_7F4A_7C15_u64;
        for _ in 0..200 {
            let reads: Vec<Read> = (0..64)
                .map(|_| {
                    noise ^= noise << 13;
                    noise ^= noise >> 7;
                    noise ^= noise << 17;
                    let offset = 200 + noise % 80;
                    let address = match noise >> 60 {
                        0 => None,
                        mirror => Some(offset + (mirror % 3) * 0x1_0000),
                    };
                    Read { offset, address }
                })
                .collect();
            let runs = excerpts(&rom, reads.iter().copied()).unwrap();
            for read in &reads {
                let holds = |run: &&Excerpt| {
                    let len = run.requested.unwrap_or(run.bytes.len() as u64);
                    (run.offset..run.offset + len).contains(&read.offset)
                        && (run.address.is_none()
                            || run.address.map(|a| a - run.offset) == read.address.map(|a| a - read.offset))
                };
                assert!(runs.iter().any(|run| holds(&run)), "{read:?} is in no run of {runs:?}");
            }
            for pair in runs.windows(2) {
                assert!((pair[0].offset, pair[0].address) < (pair[1].offset, pair[1].address));
                let end = pair[0].offset + pair[0].requested.unwrap_or(pair[0].bytes.len() as u64);
                let apart = match (pair[0].address, pair[1].address) {
                    (Some(a), Some(b)) => a - pair[0].offset != b - pair[1].offset,
                    _ => false,
                };
                assert!(apart || end < pair[1].offset, "{:?} meets {:?}", pair[0], pair[1]);
            }
        }
    }

    #[test]
    fn the_rom_ending_inside_a_run_is_requested() {
        // The corpus's case: 16 bytes of 64, then none of 32.
        let rom = vec![0xAA; 0x10_0000];
        let reads =
            (0x0F_FFF0..0x10_0030).chain(0x10_0100..0x10_0120).map(|offset| at(offset, offset + 0x80_0000));
        let runs = excerpts(&rom, reads).unwrap();
        let shapes: Vec<_> = runs.iter().map(|run| (run.offset, run.bytes.len(), run.requested)).collect();
        assert_eq!(shapes, [(0x0F_FFF0, 16, Some(64)), (0x10_0100, 0, Some(32))]);
    }

    #[test]
    fn more_than_the_limit_is_refused_not_cut() {
        let rom = vec![0; 0x10_0000];
        assert_eq!(excerpts(&rom, (0..LIMIT).map(by_offset)).map(|runs| runs.len()), Ok(1));
        assert_eq!(excerpts(&rom, (0..=LIMIT).map(by_offset)), Err(Error::TooLarge(LIMIT + 1)));
        // What lies past the ROM's end is asked for, not held, and does not count.
        assert!(excerpts(&rom[..16], (0..=LIMIT).map(by_offset)).is_ok());
    }
}
