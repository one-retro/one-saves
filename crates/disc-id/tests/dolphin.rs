//! One disc, in each of the smaller images Dolphin keeps one in.
//!
//! The disc is made here: a Triforce game's, as far as identification looks at one, with text, zeros
//! and the padding a GameCube disc is filled up with. So the same bytes and the same ID have to come
//! out of every format it is put in.
//!
//! The images under `tests/data` were made from it by nodtool 2.0.0-alpha.9, so they are laid out by
//! a tool people use rather than by this crate's idea of it:
//!
//! ```console
//! DISC_ID_FIXTURE=dir cargo test -p disc-id --features dolphin --test dolphin -- --ignored
//! cd dir
//! for method in bzip2:9 lzma:9 lzma2:9 zstd:19; do
//!     nodtool convert -c $method disc.iso dolphin-${method%:*}.rvz
//! done
//! for method in lzma:9 lzma2:9; do
//!     nodtool convert -c $method disc.iso dolphin-${method%:*}.wia
//! done
//! nodtool convert disc.iso dolphin.gcz
//! ```
//!
//! A CISO of it would be megabytes, since nodtool's blocks are, and nodtool writes no WIA that leaves
//! out zeros, so the test makes those two. Nor does it finish a WIA compressed with bzip2, which is
//! read as the RVZ that is.

use std::io::Cursor;

const LEN: usize = 0x41_0000;
const TABLE: usize = 0x9000;
const TEXT: usize = 0x1_0000;
const PADDING: std::ops::Range<usize> = 0x1_7D04..0x1_9A00;
const BOOT_ID: usize = 0x20_0800;

/// The disc.
fn disc() -> Vec<u8> {
    let mut disc = vec![0; LEN];
    let mut put = |at: usize, bytes: &[u8]| disc[at..at + bytes.len()].copy_from_slice(bytes);

    put(0, b"GFZJ8P");
    put(0x1C, &0xC233_9F3Du32.to_be_bytes());
    put(0x20, b"A DISC MADE FOR A TEST");
    let mut table = Vec::new();
    for (word, at, len) in [(1 << 24, 0, 3), (0, TEXT, PADDING.start - TEXT), (9, BOOT_ID, 480)] {
        for word in [word, u32::try_from(at).unwrap(), u32::try_from(len).unwrap()] {
            table.extend(word.to_be_bytes());
        }
    }
    table.extend(b"text.bin\0boot.id\0");
    // Where the program is, which nodtool looks at, and the file table and its length.
    for (at, word) in [(0x420, 0x2440), (0x424, TABLE), (0x428, table.len()), (0x42C, table.len())] {
        put(at, &u32::try_from(word).unwrap().to_be_bytes());
    }
    put(TABLE, &table);

    let text: String = (0..).map(|line| format!("Line {line} of a file.\n")).take(2000).collect();
    put(TEXT, &text.as_bytes()[..PADDING.start - TEXT]);
    put(BOOT_ID, b"BTID");
    put(BOOT_ID + 0x30, b"SBGG");
    put(BOOT_ID + 0x38, &[0x0E]);
    put(BOOT_ID + 0x60, b"SEGA CORPORATION");
    let sectors = PADDING.start / 0x8000..PADDING.end.div_ceil(0x8000);
    let padding: Vec<u8> = sectors.flat_map(|sector| sector_of_padding(sector.try_into().unwrap())).collect();
    disc[PADDING].copy_from_slice(&padding[PADDING.start % 0x8000..][..PADDING.len()]);
    disc
}

/// What a GameCube disc of this ID is filled up with in this sector. Nothing like how the crate does
/// it: the seed comes from the disc's ID here, and out of the image there.
fn sector_of_padding(sector: u32) -> Vec<u8> {
    let id = *b"GFZJ";
    let seed = u32::from_be_bytes([id[2], id[1], id[3].wrapping_add(id[2]), id[0].wrapping_add(id[1])]);
    let mut n = seed.wrapping_mul(0x0260_BCD5) ^ sector.wrapping_mul(0x1EF2_9123);
    let mut words: Vec<u32> = (0..17)
        .map(|_| {
            (0..32).fold(0, |word, _| {
                n = n.wrapping_mul(0x5D58_8B65).wrapping_add(1);
                (word >> 1) | (n & 0x8000_0000)
            })
        })
        .collect();
    words[16] ^= (words[0] >> 9) ^ (words[16] << 23);
    while words.len() < 521 {
        let i = words.len();
        words.push((words[i - 17] << 23) ^ (words[i - 16] >> 9) ^ words[i - 1]);
    }
    // One long run of the generator, of which the first four turns are thrown away.
    while words.len() < 521 * 5 + 0x2000 {
        let i = words.len();
        words.push(words[i - 521] ^ words[i - 32]);
    }
    let out = words[521 * 4..].iter().take(0x2000);
    out.flat_map(|word| [word >> 24, word >> 18, word >> 8, *word].map(|byte| byte.to_le_bytes()[0]))
        .collect()
}

/// Every image in `tests/data`, and the two made here.
fn images() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("bzip2.rvz", include_bytes!("data/dolphin-bzip2.rvz").to_vec()),
        ("lzma.rvz", include_bytes!("data/dolphin-lzma.rvz").to_vec()),
        ("lzma2.rvz", include_bytes!("data/dolphin-lzma2.rvz").to_vec()),
        ("zstd.rvz", include_bytes!("data/dolphin-zstd.rvz").to_vec()),
        ("lzma.wia", include_bytes!("data/dolphin-lzma.wia").to_vec()),
        ("lzma2.wia", include_bytes!("data/dolphin-lzma2.wia").to_vec()),
        ("purge.wia", purged(&disc())),
        ("gcz", include_bytes!("data/dolphin.gcz").to_vec()),
        ("ciso", ciso(&disc())),
    ]
}

/// The disc as a CISO of 32 KiB blocks, cut where the last block's bytes end.
fn ciso(disc: &[u8]) -> Vec<u8> {
    const BLOCK: usize = 0x8000;
    let mut image = [b"CISO", &0x8000u32.to_le_bytes()[..]].concat();
    let used = |block: &[u8]| block.iter().any(|&byte| byte != 0);
    image.extend(disc.chunks(BLOCK).map(|block| u8::from(used(block))));
    image.resize(0x8000, 0);
    disc.chunks(BLOCK).filter(|block| used(block)).for_each(|block| image.extend(block));
    let end = image.iter().rposition(|&byte| byte != 0).unwrap() + 1;
    image.truncate(end);
    image
}

/// The disc as a WIA that leaves out its zeros and compresses nothing.
fn purged(disc: &[u8]) -> Vec<u8> {
    const CHUNK: usize = 2 << 20;
    // Runs of bytes with fewer than eight zeros in a row in them, then what stands for the SHA-1.
    let store = |bytes: &[u8]| {
        let mut out = Vec::new();
        let mut at = 0;
        while let Some(skip) = bytes[at..].iter().position(|&byte| byte != 0) {
            at += skip;
            let run = bytes[at..].windows(8).position(|eight| eight == [0; 8]).unwrap_or(bytes.len() - at);
            out.extend(u32::try_from(at).unwrap().to_be_bytes());
            out.extend(u32::try_from(run).unwrap().to_be_bytes());
            out.extend(&bytes[at..at + run]);
            at += run;
        }
        out.extend([0xAA; 20]);
        out
    };
    let mut image = vec![0; 0x200];
    let mut append = |bytes: &[u8]| {
        let (at, stored) = (image.len(), store(bytes));
        image.extend(&stored);
        image.resize(image.len().next_multiple_of(4), 0);
        (u32::try_from(at).unwrap(), u32::try_from(stored.len()).unwrap())
    };
    let mut groups = Vec::new();
    for chunk in disc.chunks(CHUNK) {
        let (at, size) = append(chunk);
        // A chunk of nothing but zeros is not stored at all.
        let size = if chunk.iter().all(|&byte| byte == 0) { 0 } else { size };
        groups.extend([(at / 4).to_be_bytes(), size.to_be_bytes()].concat());
    }
    let count = u32::try_from(groups.len() / 8).unwrap();
    let mut raw = [0x80u64.to_be_bytes(), (disc.len() as u64 - 0x80).to_be_bytes()].concat();
    raw.extend([0u32.to_be_bytes(), count.to_be_bytes()].concat());
    let (raw, groups) = (append(&raw), append(&groups));

    let mut put = |at: usize, bytes: &[u8]| image[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, b"WIA\x01");
    put(0x24, &(disc.len() as u64).to_be_bytes());
    put(0x58, &disc[..0x80]);
    let words =
        [(0x04, 0x0100_0000), (0x08, 0x0009_0000), (0x0C, 0xDC), (0x48, 1), (0x4C, 1), (0x54, 2 << 20)];
    let tables =
        [(0xFC, 1), (0x104, raw.0), (0x108, raw.1), (0x10C, count), (0x114, groups.0), (0x118, groups.1)];
    for (at, word) in words.into_iter().chain(tables) {
        put(at, &word.to_be_bytes());
    }
    image
}

/// Write the disc the images under `tests/data` were made from.
#[test]
#[ignore = "writes the disc the committed images were made from"]
fn write_the_disc() {
    let dir = std::env::var_os("DISC_ID_FIXTURE").expect("DISC_ID_FIXTURE names the folder to write to");
    std::fs::write(std::path::Path::new(&dir).join("disc.iso"), disc()).unwrap();
}

fn identified(image: &[u8]) -> Option<(&'static str, Option<String>)> {
    let id = disc_id::identify_seekable(Cursor::new(image)).unwrap()?;
    Some((id.system.slug, id.serial))
}

#[cfg(feature = "dolphin")]
mod with_the_feature {
    use std::io::{ErrorKind, Read, Seek, SeekFrom};

    use disc_id::dolphin::Image;

    use super::*;

    fn open(image: &[u8]) -> Image<Cursor<&[u8]>> {
        Image::open(Cursor::new(image)).unwrap().expect("one of the formats")
    }

    #[test]
    fn every_image_gives_the_disc_back() {
        let disc = disc();
        for (name, image) in images() {
            let mut opened = open(&image);
            // A CISO does not say where the disc ended, only which blocks it has.
            let end = usize::try_from(opened.len()).unwrap();
            assert!(end == disc.len() || (name == "ciso" && end < disc.len()), "{name}: {end:#x}");
            assert!(disc[end..].iter().all(|&byte| byte == 0), "{name}");
            let mut bytes = Vec::new();
            opened.read_to_end(&mut bytes).unwrap();
            assert!(bytes == disc[..end], "{name}");
        }
    }

    #[test]
    fn every_image_is_identified_as_its_disc_is() {
        let expected = Some(("mame", Some("GGGE6E".to_owned())));
        assert_eq!(identified(&disc()), expected);
        for (name, image) in images() {
            assert_eq!(identified(&image), expected, "{name}");
            // And where it is partway into a file, as every reader here takes one.
            let mut inside = Cursor::new([&[0xFF; 777][..], &image].concat());
            inside.set_position(777);
            let id = disc_id::identify_seekable(inside).unwrap().unwrap();
            assert_eq!(id.serial.as_deref(), Some("GGGE6E"), "{name}");
        }
    }

    #[test]
    fn a_gamecube_disc_in_one_stays_a_gamecubes() {
        let mut disc = disc();
        disc[BOOT_ID] = 0;
        let expected = Some(("gc", Some("GFZJ8P".to_owned())));
        for image in [purged(&disc), ciso(&disc)] {
            assert_eq!(identified(&image), expected);
        }
    }

    #[test]
    fn a_disc_is_read_from_anywhere_in_it() {
        let disc = disc();
        for (name, image) in images() {
            let mut opened = open(&image);
            // Backwards, across blocks, and into the padding partway through a sector.
            for at in
                [BOOT_ID - 9, 0x1F_FFF0, PADDING.end - 40, 0x1_7FFE, PADDING.start + 3, TEXT + 5, 0x7F, 0]
            {
                let mut bytes = [0; 64];
                opened.seek(SeekFrom::Start(at as u64)).unwrap();
                opened.read_exact(&mut bytes).unwrap();
                assert_eq!(bytes, disc[at..at + 64], "{name} at {at:#x}");
            }
            assert_eq!(opened.seek(SeekFrom::End(0)).unwrap(), opened.len());
            assert_eq!(opened.read(&mut [0; 4]).unwrap(), 0);
            assert_eq!(opened.seek(SeekFrom::Start(u64::MAX)).unwrap(), u64::MAX);
            assert_eq!(opened.read(&mut [0; 4]).unwrap(), 0);
            opened.rewind().unwrap();
            assert_eq!(opened.seek(SeekFrom::Current(-1)).unwrap_err().kind(), ErrorKind::InvalidInput);
        }
    }

    #[cfg(feature = "disc-data")]
    #[test]
    fn a_disc_has_one_fingerprint_whatever_it_is_kept_in() {
        let expected = disc_id::disc_data::image(Cursor::new(disc())).unwrap();
        assert!(expected.is_some());
        for (name, image) in images() {
            assert_eq!(disc_id::disc_data::image(open(&image)).unwrap(), expected, "{name}");
        }
    }

    #[cfg(feature = "redump")]
    #[test]
    fn a_disc_has_one_redump_hash_whatever_it_is_kept_in() {
        let expected = disc_id::redump::image(Cursor::new(disc())).unwrap();
        assert!(expected.is_some());
        for (name, image) in images().into_iter().filter(|(name, _)| *name != "ciso") {
            assert_eq!(disc_id::redump::image(open(&image)).unwrap(), expected, "{name}");
        }
    }

    #[test]
    fn what_is_none_of_them_is_not_opened() {
        let mut psp = [b"CISO", &0x18u32.to_le_bytes()[..], &0x10_0000u64.to_le_bytes()].concat();
        psp.resize(0x9000, 3);
        for file in [disc(), psp, b"CISO".to_vec(), b"RVZ\x01".to_vec(), Vec::new()] {
            assert!(Image::open(Cursor::new(file)).unwrap().is_none());
        }
    }

    /// The error opening `image`, or reading it through.
    fn wrong(image: &[u8]) -> Option<ErrorKind> {
        let opened = Image::open(Cursor::new(image));
        let read = opened.and_then(|disc| match disc {
            // As far as the disc goes, whatever length the image claims.
            Some(disc) => std::io::copy(&mut disc.take(2 * LEN as u64), &mut std::io::sink()),
            None => Ok(0),
        });
        read.err().map(|why| why.kind())
    }

    #[test]
    fn a_wii_disc_is_refused_and_still_identified() {
        let mut image = include_bytes!("data/dolphin-zstd.rvz").to_vec();
        image[0x4B] = 2;
        image[0x58 + 0x18..0x58 + 0x1C].copy_from_slice(&0x5D1C_9EA3u32.to_be_bytes());
        image[0x58 + 0x1C..0x58 + 0x20].fill(0);
        assert_eq!(wrong(&image), Some(ErrorKind::Unsupported));
        assert_eq!(identified(&image), Some(("wii", Some("GFZJ8P".to_owned()))));
    }

    #[test]
    fn a_damaged_image_is_an_error_and_falls_back_to_its_header() {
        for (name, image) in images() {
            let half = &image[..image.len() / 2];
            assert_eq!(wrong(half), Some(ErrorKind::InvalidData), "{name}");
            if name.ends_with("rvz") || name.ends_with("wia") {
                // The tables are gone, and the disc's first bytes are still in the header.
                let head = identified(&image[..0x120]);
                assert_eq!(head, Some(("gc", Some("GFZJ8P".to_owned()))), "{name}");
            }
        }
    }

    /// An RVZ that compresses nothing, of a disc this long in blocks of 128 KiB: its stretches, each a
    /// start, a length, a first group and how many, and its groups, each packed if it says so.
    fn rvz(len: u64, stretches: &[(u64, u64, u32, u32)], groups: &[(&[u8], bool)]) -> Vec<u8> {
        let mut image = vec![0; 0x200];
        let mut append = |bytes: &[u8]| {
            let at = u32::try_from(image.len()).unwrap();
            image.extend(bytes);
            image.resize(image.len().next_multiple_of(4), 0);
            (at, u32::try_from(bytes.len()).unwrap())
        };
        let mut table = Vec::new();
        for &(bytes, packed) in groups {
            let (at, size) = append(bytes);
            for word in [at / 4, size, if packed { size } else { 0 }] {
                table.extend(word.to_be_bytes());
            }
        }
        let mut raw = Vec::new();
        for &(start, size, first, count) in stretches {
            raw.extend([start.to_be_bytes(), size.to_be_bytes()].concat());
            raw.extend([first.to_be_bytes(), count.to_be_bytes()].concat());
        }
        let (raw, table) = (append(&raw), append(&table));
        let counts = [stretches.len(), groups.len()].map(|count| u32::try_from(count).unwrap());
        image[..4].copy_from_slice(b"RVZ\x01");
        image[0x24..0x2C].copy_from_slice(&len.to_be_bytes());
        image[0x58..0xD8].copy_from_slice(&disc()[..0x80]);
        let header = [(0x04, 0x0100_0000), (0x08, 0x0003_0000), (0x48, 1), (0x54, 0x2_0000)];
        let tables = [(0xFC, counts[0]), (0x104, raw.0), (0x108, raw.1)];
        let groups = [(0x10C, counts[1]), (0x114, table.0), (0x118, table.1)];
        for (at, word) in header.into_iter().chain(tables).chain(groups) {
            image[at..at + 4].copy_from_slice(&word.to_be_bytes());
        }
        image
    }

    #[test]
    fn a_block_of_padding_seeds_is_refused() {
        // Runs of `run` bytes, each with its seed, and what is left of the block as it is.
        let block = |runs: usize, run: usize| {
            let mut packed = Vec::new();
            for _ in 0..runs {
                packed.extend((0x8000_0000 | u32::try_from(run).unwrap()).to_be_bytes());
                packed.extend([7; 68]);
            }
            let rest = 0x2_0000 - runs * run;
            packed.extend(u32::try_from(rest).unwrap().to_be_bytes());
            packed.resize(packed.len() + rest, 1);
            rvz(0x2_0000, &[(0x80, 0x1_FF80, 0, 1)], &[(&packed, true)])
        };
        // 128 to a sector is far more than a disc has, and is read.
        assert_eq!(wrong(&block(512, 72)), None);
        assert_eq!(wrong(&block(514, 72)), Some(ErrorKind::InvalidData));
        assert_eq!(wrong(&block(1000, 0)), Some(ErrorKind::InvalidData));
    }

    #[test]
    fn a_disc_longer_than_any_is_refused() {
        // A Wii's largest disc, and one that a file of nothing but a header says is a petabyte.
        let largest = 8_511_160_320;
        let opened = |image: &[u8]| Image::open(Cursor::new(image)).map(|disc| disc.map(|disc| disc.len()));
        let rvz = |len: u64| rvz(len, &[(0x80, len - 0x80, 0, 1)], &[(&[], false)]);
        assert_eq!(opened(&rvz(largest)).unwrap(), Some(largest));
        assert_eq!(opened(&rvz(1 << 50)).unwrap_err().kind(), ErrorKind::InvalidData);

        let gcz = |len: u64, block: u32| {
            let count = u32::try_from(len.div_ceil(block.into())).unwrap();
            let mut image = [&[0x01, 0xC0, 0x0B, 0xB1, 0, 0, 0, 0][..], &[0; 8], &len.to_le_bytes()].concat();
            image.extend([block.to_le_bytes(), count.to_le_bytes()].concat());
            image.resize(32 + count as usize * 12, 0);
            image
        };
        assert_eq!(opened(&gcz(largest, 0x8000)).unwrap(), Some(largest));
        assert_eq!(opened(&gcz(1 << 40, 1 << 27)).unwrap_err().kind(), ErrorKind::InvalidData);

        // A CISO of 128 MiB blocks, all of them in use, would be a disc of 4 TB.
        let mut ciso = [b"CISO", &(1u32 << 27).to_le_bytes()[..]].concat();
        ciso.resize(0x8000, 1);
        assert_eq!(opened(&ciso).unwrap(), None);
    }

    #[test]
    fn a_disc_stored_in_stretches_is_read_and_one_that_overlaps_is_refused() {
        let (ones, twos) = (vec![1; 0x2_0000], vec![2; 0x2_0000]);
        let groups = [(&ones[..], false), (&twos[..], false)];
        // In any order, and with an empty one among them, as Dolphin takes them.
        let (first, second) = ((0x80, 0x1_FF80, 0, 1), (0x2_0000, 0x2_0000, 1, 1));
        let image = rvz(0x4_0000, &[second, (0x100, 0, 0, 1), first], &groups);
        let mut bytes = Vec::new();
        open(&image).read_to_end(&mut bytes).unwrap();
        assert_eq!((bytes.len(), &bytes[..6]), (0x4_0000, &b"GFZJ8P"[..]));
        assert!(bytes[0x80..0x2_0000] == ones[0x80..] && bytes[0x2_0000..] == twos[..]);

        let twice = rvz(0x4_0000, &[first, (0x1_FFFF, 0x2_0001, 1, 2)], &groups);
        assert_eq!(wrong(&twice), Some(ErrorKind::InvalidData));
        let gap = rvz(0x4_0000, &[(0x80, 0xFF80, 0, 1), second], &groups);
        assert_eq!(wrong(&gap), Some(ErrorKind::InvalidData));
    }

    /// Whatever a header is made to say, it is read or refused, and nothing panics or runs away.
    #[test]
    fn no_header_is_taken_on_trust() {
        std::thread::scope(|threads| {
            for (name, image) in images() {
                threads.spawn(move || {
                    let wia = name.ends_with("rvz") || name.ends_with("wia");
                    // The SHA-1s and the disc's own first bytes, which nothing here goes by.
                    let unread = |at| {
                        wia && [0x10..0x24, 0x34..0x48, 0x60..0xD8, 0xE0..0xFC]
                            .iter()
                            .any(|r| r.contains(&at))
                    };
                    let header = if name == "ciso" { 0x40 } else { 0x140 };
                    for at in (0..header).filter(|&at| !unread(at)) {
                        for flip in [0x01, 0x80, 0xFF] {
                            let mut bad = image.clone();
                            bad[at] ^= flip;
                            let kind = sampled(&bad).err().map(|why| why.kind());
                            assert!(
                                matches!(kind, None | Some(ErrorKind::InvalidData | ErrorKind::Unsupported)),
                                "{name} at {at:#x}: {kind:?}"
                            );
                        }
                    }
                });
            }
        });
    }

    /// Identify the disc in an image, and read a little of it from its first block and its last.
    fn sampled(image: &[u8]) -> std::io::Result<()> {
        disc_id::identify_seekable(Cursor::new(image))?;
        let Some(mut disc) = Image::open(Cursor::new(image))? else { return Ok(()) };
        for at in [PADDING.start as u64, disc.len().saturating_sub(16)] {
            disc.seek(SeekFrom::Start(at))?;
            disc.by_ref().take(16).read_to_end(&mut Vec::new())?;
        }
        Ok(())
    }
}

/// Without the feature, an RVZ or a WIA still says what the start of its disc's header does, and the
/// other two say nothing.
#[cfg(not(feature = "dolphin"))]
#[test]
fn without_the_feature_only_the_disc_header_is_read() {
    for (name, image) in images() {
        let header = name.ends_with("rvz") || name.ends_with("wia");
        assert_eq!(identified(&image), header.then(|| ("gc", Some("GFZJ8P".to_owned()))), "{name}");
    }
}
