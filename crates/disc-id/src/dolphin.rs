//! Reading a disc out of the smaller images Dolphin keeps one in: RVZ, WIA, GCZ and CISO.
//!
//! Each cuts the disc into blocks and stores them apart, so the disc's bytes cannot be looked at
//! where they lie. [`Image`] gives them back, through [`Read`] and [`Seek`], decompressing only the
//! blocks that are asked for. That is why this is behind a feature: it brings four decompressors,
//! for Zstandard, LZMA, bzip2 and zlib, all of them pure Rust.
//!
//! | Format | What it does with a block                                                          |
//! | ------ | ---------------------------------------------------------------------------------- |
//! | RVZ    | Compresses it by one of four methods, with the disc's padding kept as its seed     |
//! | WIA    | Compresses it by one of three methods, or leaves out its zeros                     |
//! | GCZ    | Compresses it with zlib                                                            |
//! | CISO   | Leaves it out where it is empty, and compresses nothing                            |
//!
//! A Wii disc in a GCZ or a CISO is read as any other. One in a WIA or an RVZ is refused: those keep
//! its partitions decrypted and without their hashes, and giving the disc's own bytes back means
//! hashing and encrypting them again.
//!
//! The checksums the formats keep are not checked. What a decompressor finds wrong is an error of
//! [`InvalidData`](io::ErrorKind::InvalidData), and so is a size or an offset that cannot be true.
//!
//! WIA and RVZ are described in [Dolphin's documents][wia]. GCZ and CISO are read as Dolphin reads
//! them.
//!
//! [wia]: https://github.com/dolphin-emu/dolphin/blob/master/docs/WiaAndRvz.md

use std::io::{self, Read, Seek, SeekFrom};

use crate::{DiscId, WIA_DISC_HEAD, WIA_DISC_HEAD_LEN, nintendo, triforce};

/// The first bytes of a GCZ, `0xB10BC001` in little endian.
const GCZ_MAGIC: &[u8] = &[0x01, 0xC0, 0x0B, 0xB1];
/// The first bytes of a CISO. A PSP's compressed images open with them too, and are told apart by
/// what follows.
const CISO_MAGIC: &[u8] = b"CISO";
/// The length of a CISO's header, and so where its blocks start.
const CISO_HEADER: usize = 0x8000;

/// The largest block read, which is the largest wit writes; it writes 40 MiB unless told otherwise,
/// and Dolphin 128 KiB. A block is held in memory whole, so what a header claims is not taken on
/// trust.
const MAX_BLOCK: u32 = 200 << 20;
/// The most blocks an image may have: 8.5 GB of a Wii's largest disc at 16 KiB a block is half of it.
/// It bounds the tables, which are read whole.
const MAX_BLOCKS: u32 = 1 << 20;
/// The longest disc an image may hold. A Wii's largest is 8.5 GB, so nothing real is refused, and a
/// file of a few kilobytes cannot claim a disc of terabytes for a caller to read through.
const MAX_DISC: u64 = 16 << 30;
/// The fewest bytes of a block for each run of padding in it, on average. Starting a run is slow
/// beside writing it out, so a block of nothing but starts would take seconds. This allows 128 in a
/// sector, and the most in any disc it was tried on is 3, in Mario Kart: Double Dash!!
const PADDING_RUN: usize = 256;
/// The most stretches of raw data a WIA or an RVZ may have. A GameCube disc is one.
const MAX_STRETCHES: u32 = 1 << 12;

/// The sector the formats align to, and the one a disc's padding starts afresh at.
const SECTOR: u64 = 0x8000;

/// A disc, read out of the RVZ, WIA, GCZ or CISO that holds it.
///
/// It reads and seeks as the plain image would, so it goes wherever one does: to
/// [`identify_seekable`](crate::identify_seekable), which opens one by itself, or to
/// `disc_data::image` and `redump::image`, which then give what they give for the disc's `.iso`.
///
/// ```no_run
/// use disc_id::dolphin::Image;
///
/// let file = std::fs::File::open("game.rvz")?;
/// if let Some(mut disc) = Image::open(file)? {
///     std::io::copy(&mut disc, &mut std::fs::File::create("game.iso")?)?;
/// }
/// # Ok::<(), std::io::Error>(())
/// ```
#[derive(Debug)]
pub struct Image<F> {
    file: File<F>,
    format: Format,
    /// The disc's length.
    len: u64,
    /// Where on the disc the next read starts.
    at: u64,
    /// The block held, and where on the disc it starts.
    held: Option<(u64, Vec<u8>)>,
}

/// The file an image is in.
#[derive(Debug)]
struct File<F> {
    file: F,
    /// Where the image starts in it.
    base: u64,
}

/// Where each format keeps its blocks.
#[derive(Debug)]
enum Format {
    Wia(Wia),
    Gcz {
        block: u32,
        /// Where the first block is.
        data: u64,
        /// Where each block starts from there, its top bit set where it is not compressed, and
        /// where the last one ends.
        starts: Vec<u64>,
    },
    Ciso {
        block: u32,
        /// Which of the stored blocks each of the disc's is, or `None` for an empty one.
        map: Vec<Option<u16>>,
    },
}

/// A WIA or an RVZ.
#[derive(Debug)]
struct Wia {
    chunk: u32,
    method: Method,
    /// The disc's first bytes, which the header has and the blocks need not.
    head: Vec<u8>,
    stretches: Vec<Stretch>,
    groups: Vec<Group>,
}

/// A stretch of the disc that is stored as it is, in groups of a chunk each.
#[derive(Debug)]
struct Stretch {
    /// Where its first group starts: at a sector, which can be before the stretch does.
    start: u64,
    end: u64,
    first: usize,
    count: u64,
}

/// One stored chunk.
#[derive(Debug)]
struct Group {
    at: u64,
    size: u32,
    /// Whether it is compressed by the image's method.
    compressed: bool,
    /// How long it is once decompressed and with its padding still packed, or 0 where none is.
    packed: u32,
}

/// How a WIA or an RVZ compresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Method {
    None,
    /// Everything but the zeros.
    Purge,
    Bzip2,
    Lzma {
        props: u8,
        dictionary: u32,
    },
    Lzma2 {
        dictionary: u32,
    },
    Zstd,
}

impl<F: Read + Seek> Image<F> {
    /// Open the image that starts where `file` stands, or `None` where it is in none of these
    /// formats.
    ///
    /// # Errors
    ///
    /// [`InvalidData`](io::ErrorKind::InvalidData) for a damaged image,
    /// [`Unsupported`](io::ErrorKind::Unsupported) for a Wii disc in a WIA or an RVZ and for a
    /// version this does not read, and any error reading `file`.
    pub fn open(mut file: F) -> io::Result<Option<Self>> {
        let base = file.stream_position()?;
        let mut head = Vec::new();
        file.by_ref().take(CISO_HEADER as u64).read_to_end(&mut head)?;
        if !is_image(&head) {
            return Ok(None);
        }
        let mut file = File { file, base };
        let (format, len) = match &head[..4] {
            GCZ_MAGIC => file.gcz(&head)?,
            CISO_MAGIC => ciso(&head)?,
            _ => file.wia(&head)?,
        };
        Ok(Some(Image { file, format, len, at: 0, held: None }))
    }

    /// The disc's length in bytes.
    ///
    /// For a CISO, up to the end of the last block it stores: the format does not say how long the
    /// disc was.
    #[must_use]
    pub fn len(&self) -> u64 {
        self.len
    }

    /// Whether the disc is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The block that byte `at` of the disc is in, and where on the disc the block starts.
    fn block(&mut self, at: u64) -> io::Result<(u64, Vec<u8>)> {
        // Where the block that is `size` long starts, its index, and how much of it is on the disc.
        let place = |size: u32, end: u64| {
            let (index, size) = (at / u64::from(size), u64::from(size));
            (index * size, whole(index), whole(size.min(end - index * size)))
        };
        match &self.format {
            Format::Ciso { block, map } => {
                let (block, last) = (*block, map.iter().flatten().max().copied());
                let (start, index, len) = place(block, self.len);
                let Some(stored) = map[index] else { return Ok((start, vec![0; len])) };
                let from = CISO_HEADER as u64 + u64::from(stored) * u64::from(block);
                let mut bytes = self.file.stored_upto(from, len as u64)?;
                // The disc can end partway into the last block, and the file with it.
                if bytes.len() < len && Some(stored) != last {
                    return Err(damaged("is cut short"));
                }
                bytes.resize(len, 0);
                Ok((start, bytes))
            }
            Format::Gcz { block, data, starts } => {
                const PLAIN: u64 = 1 << 63;
                let (start, index, len) = place(*block, self.len);
                let (from, to) = (starts[index], starts[index + 1] & !PLAIN);
                let size = to.checked_sub(from & !PLAIN).ok_or_else(|| damaged("has blocks out of order"))?;
                let size = plausible(size, *block as usize)?;
                let from_file = data.checked_add(from & !PLAIN);
                let stored =
                    self.file.stored(from_file.ok_or_else(|| damaged("points past any file"))?, size)?;
                let bytes = if from & PLAIN != 0 {
                    exactly(stored, len)?
                } else {
                    drain(flate2::read::ZlibDecoder::new(&stored[..]), len)?
                };
                Ok((start, bytes))
            }
            Format::Wia(wia) => {
                let nowhere = || damaged("leaves out some of the disc");
                // They are in order, so the first to end after here is the one it can be in.
                let stretch = wia.stretches.partition_point(|stretch| stretch.end <= at);
                let stretch = wia.stretches.get(stretch).filter(|found| found.start <= at);
                let stretch = stretch.ok_or_else(nowhere)?;
                let (chunk, method) = (u64::from(wia.chunk), wia.method);
                let index = (at - stretch.start) / chunk;
                if index >= stretch.count {
                    return Err(nowhere());
                }
                let start = stretch.start + index * chunk;
                let len = whole(chunk.min(stretch.end - start));
                let group = stretch.first.checked_add(whole(index)).and_then(|group| wia.groups.get(group));
                let &Group { at, size, compressed, packed } = group.ok_or_else(nowhere)?;
                let mut bytes = if size == 0 {
                    vec![0; len]
                } else {
                    let stored = self.file.stored(at, plausible(size.into(), len)?)?;
                    let method = if compressed { method } else { Method::None };
                    if packed == 0 {
                        method.decompress(stored, len)?
                    } else {
                        let packed = whole(plausible(packed.into(), len)?);
                        unpack(&method.decompress(stored, packed)?, len)?
                    }
                };
                if start == 0 {
                    let known = wia.head.len().min(len);
                    bytes[..known].copy_from_slice(&wia.head[..known]);
                }
                Ok((start, bytes))
            }
        }
    }
}

impl<F: Read + Seek> File<F> {
    /// Bytes stored in the file at `at`, all of them.
    fn stored(&mut self, at: u64, len: u64) -> io::Result<Vec<u8>> {
        let bytes = self.stored_upto(at, len)?;
        if bytes.len() as u64 == len { Ok(bytes) } else { Err(damaged("is cut short")) }
    }

    /// Bytes stored in the file at `at`, or as many as there are.
    fn stored_upto(&mut self, at: u64, len: u64) -> io::Result<Vec<u8>> {
        let at = self.base.checked_add(at).ok_or_else(|| damaged("points past any file"))?;
        self.file.seek(SeekFrom::Start(at))?;
        // Grown as it is read, since the length is the image's say.
        let mut bytes = Vec::new();
        self.file.by_ref().take(len).read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    fn gcz(&mut self, head: &[u8]) -> io::Result<(Format, u64)> {
        let (stored, len) = (le64(head, 8)?, le64(head, 16)?);
        let (block, count) = (le32(head, 24)?, le32(head, 28)?);
        if block == 0 || block > MAX_BLOCK || count > MAX_BLOCKS || len.div_ceil(block.into()) != count.into()
        {
            return Err(damaged("has sizes that do not agree"));
        }
        let table = self.stored(32, u64::from(count) * 8)?;
        let mut starts: Vec<u64> = table.as_chunks().0.iter().map(|at| u64::from_le_bytes(*at)).collect();
        starts.push(stored);
        // The blocks come after their offsets and their checksums.
        Ok((Format::Gcz { block, data: 32 + u64::from(count) * 12, starts }, on_a_disc(len)?))
    }

    fn wia(&mut self, head: &[u8]) -> io::Result<(Format, u64)> {
        /// The header's length, without what it says for a compressor.
        const HEADER: usize = 0x48 + 0xD5;

        let rvz = head.starts_with(b"RVZ");
        let (version, compatible) = (be32(head, 0x04)?, be32(head, 0x08)?);
        // What Dolphin reads: version 1.00, back to the first one each format was stable at.
        if compatible > 0x0100_0000 || version < if rvz { 0x0003_0000 } else { 0x0008_0000 } {
            return Err(unsupported("is of a version this does not read"));
        }
        let len = on_a_disc(be64(head, 0x24)?)?;
        if be32(head, 0x48)? != 1 || be32(head, 0xD8)? != 0 {
            return Err(unsupported("holds a disc other than a GameCube's, which this does not rebuild"));
        }
        let props = head.get(HEADER..HEADER + 5).ok_or_else(|| damaged("is cut short"))?;
        let method = match be32(head, 0x4C)? {
            0 => Method::None,
            1 if !rvz => Method::Purge,
            2 => Method::Bzip2,
            3 => Method::Lzma { props: props[0], dictionary: le32(props, 1)? },
            // Two sizes for each power of two, from 4 KiB on, and one less than 4 GiB at the end.
            4 if props[0] < 40 => {
                Method::Lzma2 { dictionary: (2 | u32::from(props[0] & 1)) << (props[0] / 2 + 11) }
            }
            4 if props[0] == 40 => Method::Lzma2 { dictionary: u32::MAX },
            5 if rvz => Method::Zstd,
            _ => return Err(unsupported("is compressed by a method this does not know")),
        };
        let chunk = be32(head, 0x54)?;
        if chunk == 0 || !u64::from(chunk).is_multiple_of(SECTOR) || chunk > MAX_BLOCK {
            return Err(damaged("has blocks of a size no image has"));
        }

        let count = be32(head, 0xFC)?;
        if count > MAX_STRETCHES {
            return Err(damaged("has more stretches of data than a disc"));
        }
        let table = self.table(method, be64(head, 0x100)?, be32(head, 0x108)?, count, 24)?;
        let stretch = |entry: &[u8; 24]| {
            let (start, size) = (be64(entry, 0)?, be64(entry, 8)?);
            let end = start.checked_add(size).ok_or_else(|| damaged("has data past any disc"))?;
            Ok(Stretch { start, end, first: be32(entry, 16)? as usize, count: be32(entry, 20)?.into() })
        };
        let mut stretches = table.as_chunks().0.iter().map(stretch).collect::<io::Result<Vec<Stretch>>>()?;
        stretches.retain(|stretch| stretch.start < stretch.end);
        stretches.sort_by_key(|stretch| stretch.start);
        // Dolphin refuses these too. Each would have a block of its own decompressed for the few bytes
        // it adds to the one before.
        if stretches.windows(2).any(|pair| pair[1].start < pair[0].end) {
            return Err(damaged("has the same part of the disc twice"));
        }
        // The first starts after the bytes the header has, and is stored from the sector it is in.
        for stretch in &mut stretches {
            stretch.start -= stretch.start % SECTOR;
        }

        let count = be32(head, 0x10C)?;
        if count > MAX_BLOCKS {
            return Err(damaged("has more blocks than a disc"));
        }
        let entry = if rvz { 12 } else { 8 };
        let table = self.table(method, be64(head, 0x110)?, be32(head, 0x118)?, count, entry)?;
        let group = |entry: &[u8]| {
            let (at, size) = (u64::from(be32(entry, 0)?) * 4, be32(entry, 4)?);
            Ok(if rvz {
                let (size, compressed) = (size & 0x7FFF_FFFF, size >> 31 == 1);
                Group { at, size, compressed, packed: be32(entry, 8)? }
            } else {
                Group { at, size, compressed: true, packed: 0 }
            })
        };
        let groups = table.chunks_exact(entry as usize).map(group).collect::<io::Result<_>>()?;

        let head = head[WIA_DISC_HEAD..WIA_DISC_HEAD + WIA_DISC_HEAD_LEN].to_vec();
        Ok((Format::Wia(Wia { chunk, method, head, stretches, groups }), len))
    }

    /// One of a WIA's tables, which are compressed as its data is.
    fn table(&mut self, method: Method, at: u64, size: u32, count: u32, entry: u32) -> io::Result<Vec<u8>> {
        let len = count as usize * entry as usize;
        if len == 0 {
            return Ok(Vec::new());
        }
        let stored = self.stored(at, plausible(size.into(), len)?)?;
        method.decompress(stored, len)
    }
}

impl<F: Read + Seek> Read for Image<F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.at >= self.len {
            return Ok(0);
        }
        let holds = |held: &(u64, Vec<u8>), at: u64| at >= held.0 && at - held.0 < held.1.len() as u64;
        if !self.held.as_ref().is_some_and(|held| holds(held, self.at)) {
            self.held = Some(self.block(self.at)?);
        }
        let Some((start, block)) = &self.held else { return Ok(0) };
        let rest = &block[whole(self.at - start)..];
        let left = whole(self.len - self.at);
        let read = buf.len().min(rest.len()).min(left);
        buf[..read].copy_from_slice(&rest[..read]);
        self.at += read as u64;
        Ok(read)
    }
}

impl<F: Read + Seek> Seek for Image<F> {
    /// Past the end is allowed, as it is in a file, and a read there gives nothing.
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
            SeekFrom::End(by) => self.len.checked_add_signed(by),
        };
        self.at =
            at.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "a seek to before the disc"))?;
        Ok(self.at)
    }
}

/// Whether these are the first bytes of an image this reads.
fn is_image(head: &[u8]) -> bool {
    crate::wia_disc_head(head).is_some()
        || (head.starts_with(GCZ_MAGIC) && head.len() >= 32)
        || (head.starts_with(CISO_MAGIC) && ciso(head).is_ok())
}

/// Identify the disc in one of these images, given the file's first bytes, or `None` where this
/// cannot say: the file is not one of them, or is one this cannot read.
pub(crate) fn identify<F: Read + Seek>(mut file: F, base: u64, head: &[u8]) -> io::Result<Option<DiscId>> {
    if !is_image(head) {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(base))?;
    let id = Image::open(file).and_then(|image| {
        let Some(mut disc) = image else { return Ok(None) };
        // Through where the disc's header says its file table is.
        let mut front = Vec::new();
        disc.by_ref().take(0x440).read_to_end(&mut front)?;
        let Some(id) = nintendo(&front) else { return Ok(None) };
        Ok(Some(triforce::identify(disc, 0, &front)?.unwrap_or(id)))
    });
    match id {
        // The caller still has what the front of the file says, which is more than an error does.
        Err(why) if matches!(why.kind(), io::ErrorKind::InvalidData | io::ErrorKind::Unsupported) => Ok(None),
        id => id,
    }
}

fn ciso(head: &[u8]) -> io::Result<(Format, u64)> {
    let block = le32(head, 4)?;
    let map = head.get(8..CISO_HEADER).ok_or_else(|| damaged("is cut short"))?;
    // A PSP's has its header's length here, and offsets where this has a map.
    if !block.is_power_of_two()
        || u64::from(block) < SECTOR
        || block > MAX_BLOCK
        || map.iter().any(|&b| b > 1)
    {
        return Err(damaged("has a map no disc has"));
    }
    let used = map.iter().rposition(|&used| used == 1).map_or(0, |last| last + 1);
    let mut stored = 0u16..;
    let map = map[..used].iter().map(|&used| if used == 1 { stored.next() } else { None }).collect();
    Ok((Format::Ciso { block, map }, on_a_disc(used as u64 * u64::from(block))?))
}

impl Method {
    /// The `len` bytes that `stored` holds.
    fn decompress(self, stored: Vec<u8>, len: usize) -> io::Result<Vec<u8>> {
        // A dictionary reaches no further back than the first byte, so one longer than what comes
        // out is memory for nothing, and the header may ask for 4 GiB of it.
        let window = |dictionary: u32| dictionary.min(u32::try_from(len).unwrap_or(u32::MAX)).max(4096);
        let from = &stored[..];
        match self {
            Method::None => exactly(stored, len),
            Method::Purge => purged(from, len),
            Method::Bzip2 => drain(bzip2::read::BzDecoder::new(from), len),
            Method::Lzma { props, dictionary } => {
                // The length is left unsaid, since `drain` stops there whether or not the stream
                // marks its end.
                let reader =
                    lzma_rust2::LzmaReader::new_with_props(from, u64::MAX, props, window(dictionary), None);
                drain(reader.map_err(|_| damaged("has data that does not decompress"))?, len)
            }
            Method::Lzma2 { dictionary } => {
                drain(lzma_rust2::Lzma2Reader::new(from, window(dictionary), None), len)
            }
            Method::Zstd => {
                let reader = ruzstd::decoding::StreamingDecoder::new(from);
                drain(reader.map_err(|_| damaged("has data that does not decompress"))?, len)
            }
        }
    }
}

/// The first `len` bytes out of a decompressor. There can be more: the last block of a disc is
/// sometimes filled up to a whole one.
fn drain(reader: impl Read, len: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(len);
    // It reads from memory, so whatever goes wrong is wrong with the image.
    let read = reader.take(len as u64).read_to_end(&mut bytes);
    if read.is_ok_and(|read| read == len) {
        Ok(bytes)
    } else {
        Err(damaged("has data that does not decompress"))
    }
}

/// The first `len` of bytes stored as they are.
fn exactly(mut stored: Vec<u8>, len: usize) -> io::Result<Vec<u8>> {
    if stored.len() < len {
        return Err(damaged("has a block that is too short"));
    }
    stored.truncate(len);
    Ok(stored)
}

/// What WIA's own method stores: runs of bytes, each with where it goes, and zeros between them. A
/// SHA-1 follows the last.
fn purged(stored: &[u8], len: usize) -> io::Result<Vec<u8>> {
    let mut runs = stored.len().checked_sub(20).map(|end| &stored[..end]).ok_or_else(misplaced)?;
    let mut bytes = vec![0; len];
    while !runs.is_empty() {
        let (at, size) = (be32(runs, 0)? as usize, be32(runs, 4)? as usize);
        let run = size.checked_add(8).and_then(|end| runs.get(8..end)).ok_or_else(misplaced)?;
        let to = at.checked_add(size).and_then(|end| bytes.get_mut(at..end)).ok_or_else(misplaced)?;
        to.copy_from_slice(run);
        runs = &runs[8 + size..];
    }
    Ok(bytes)
}

/// Undo RVZ's packing: runs of bytes as they are, and runs of the disc's padding, each kept as the
/// seed it is made from.
fn unpack(packed: &[u8], len: usize) -> io::Result<Vec<u8>> {
    const PADDING: u32 = 1 << 31;
    let mut packed = packed;
    let mut bytes = Vec::with_capacity(len);
    let mut runs = len / PADDING_RUN + 1;
    while !packed.is_empty() {
        let size = be32(packed, 0)?;
        packed = &packed[4..];
        let run = (size & !PADDING) as usize;
        if run > len - bytes.len() {
            return Err(misplaced());
        }
        let taken = if size & PADDING == 0 { run } else { Padding::SEED };
        let from = packed.get(..taken).ok_or_else(misplaced)?;
        if size & PADDING == 0 {
            bytes.extend_from_slice(from);
        } else {
            runs = runs.checked_sub(1).ok_or_else(|| damaged("has more padding than a disc"))?;
            // A block starts at a sector, so where this is in the block is where it is in a sector.
            Padding::new(from, bytes.len() % whole(SECTOR)).write(&mut bytes, run);
        }
        packed = &packed[taken..];
    }
    if bytes.len() == len { Ok(bytes) } else { Err(misplaced()) }
}

/// What fills the unused parts of a GameCube or Wii disc: the output of a lagged Fibonacci
/// generator, started afresh at every sector.
struct Padding {
    words: [u32; Self::WORDS],
    /// The next byte, from the start of `words`.
    at: usize,
}

impl Padding {
    const WORDS: usize = 521;
    /// The bytes of a seed.
    const SEED: usize = 68;

    /// The padding of a sector from `seed`, from byte `skip` of the sector on.
    fn new(seed: &[u8], skip: usize) -> Self {
        let mut words = [0u32; Self::WORDS];
        for (word, bytes) in words.iter_mut().zip(seed.as_chunks().0) {
            *word = u32::from_be_bytes(*bytes);
        }
        for i in Self::SEED / 4..Self::WORDS {
            words[i] = (words[i - 17] << 23) ^ (words[i - 16] >> 9) ^ words[i - 1];
        }
        let mut padding = Padding { words, at: skip % (Self::WORDS * 4) };
        for _ in 0..4 + skip / (Self::WORDS * 4) {
            padding.step();
        }
        padding
    }

    /// Move on to the next `WORDS` words.
    fn step(&mut self) {
        for i in 0..32 {
            self.words[i] ^= self.words[i + Self::WORDS - 32];
        }
        for i in 32..Self::WORDS {
            self.words[i] ^= self.words[i - 32];
        }
    }

    /// Add `count` bytes of it to `out`.
    fn write(mut self, out: &mut Vec<u8>, count: usize) {
        for _ in 0..count {
            if self.at == Self::WORDS * 4 {
                self.step();
                self.at = 0;
            }
            // The second byte is 18 bits down rather than 16. That is how the discs are.
            let shift = [24, 18, 8, 0][self.at % 4];
            out.push((self.words[self.at / 4] >> shift).to_le_bytes()[0]);
            self.at += 1;
        }
    }
}

/// The length of a disc, where it is one a disc can have.
fn on_a_disc(len: u64) -> io::Result<u64> {
    if len <= MAX_DISC { Ok(len) } else { Err(damaged("is of a disc longer than any")) }
}

/// `size`, where it is one that `len` bytes could be stored in. No method makes them much longer.
fn plausible(size: u64, len: usize) -> io::Result<u64> {
    if size <= len as u64 * 2 + 0x1_0000 { Ok(size) } else { Err(damaged("has a block that is too long")) }
}

/// A size or an index as this machine counts. Each is held under a limit above before it is used, and
/// none of those is near what 32 bits hold.
fn whole(size: u64) -> usize {
    usize::try_from(size).unwrap_or(usize::MAX)
}

fn damaged(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("the disc image {what}"))
}

fn misplaced() -> io::Error {
    damaged("has data that does not fit its block")
}

fn unsupported(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, format!("the disc image {what}"))
}

/// `N` bytes at `at`.
fn array<const N: usize>(bytes: &[u8], at: usize) -> io::Result<[u8; N]> {
    let bytes = at.checked_add(N).and_then(|end| bytes.get(at..end)).and_then(|bytes| bytes.try_into().ok());
    bytes.ok_or_else(|| damaged("is cut short"))
}

fn be32(bytes: &[u8], at: usize) -> io::Result<u32> {
    array(bytes, at).map(u32::from_be_bytes)
}

fn be64(bytes: &[u8], at: usize) -> io::Result<u64> {
    array(bytes, at).map(u64::from_be_bytes)
}

fn le32(bytes: &[u8], at: usize) -> io::Result<u32> {
    array(bytes, at).map(u32::from_le_bytes)
}

fn le64(bytes: &[u8], at: usize) -> io::Result<u64> {
    array(bytes, at).map(u64::from_le_bytes)
}
