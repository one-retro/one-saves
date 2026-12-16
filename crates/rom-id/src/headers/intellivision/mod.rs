//! Intellivision: the universal data block at $5000 and the title record it points at, a `.cfg`
//! file's variables, a `.rom` file's metadata tags, and the
//! [`intellivision`](https://docs.1retro.com/specifications/media/intellivision/) medium they
//! describe together.
//!
//! The Intellivision's words are 16 bits wide, and a dump keeps each one as two bytes,
//! big-endian. A `.bin` file is the words alone. jzIntv puts its first $2000 words at $5000, the
//! next $1000 at $D000, and the $1000 after them at $F000, unless a `.cfg` file beside it maps them
//! otherwise. A `.rom` file says where its words go itself: a short header, segments of words each
//! with its address range and a CRC, and tables of what the cartridge enables. Metadata tags can
//! follow.
//!
//! The three sources each have a type of their own:
//!
//! - [`Udb`] is the universal data block, the header the console's EXEC reads at $5000, and
//!   [`IntvTitle`] is the record of a year and a title its word at $500A points at.
//! - [`IntvCfg`] is a `.cfg` file, which the caller reads beside a `.bin` and passes in whole.
//! - [`IntvTags`] is the list of tags at the end of a `.rom` file.
//!
//! With the `medium` feature, `Sources` gathers whichever of them a dump has, and converts to a
//! medium.
//!
//! [jzIntv](https://github.com/FujiNetWIFI/jzintv) is the reference: its `src/icart/icartrom.c` for
//! the `.rom` layout, its `doc/rom_fmt/id_tag.txt` for the tags, its `doc/utilities/as1600.txt`
//! for the `.cfg` variables, and its `src/jzintv.c` for how it reads the title.

mod cfg;
mod tags;
mod udb;

pub use cfg::{CfgValue, CfgVar, IntvCfg};
pub use tags::{IntvTags, Tag};
pub use udb::{IntvTitle, Udb};

/// The CRC-16 a `.rom` file protects its segments, tables and tags with: CCITT's polynomial $1021,
/// from $FFFF, most significant bit first.
fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0xFFFF, |crc, &byte| {
        let mut crc = crc ^ u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 == 0 { crc << 1 } else { crc << 1 ^ 0x1021 };
        }
        crc
    })
}

/// Where the words of a dump sit: for each range of addresses, its first address, its end, and
/// the file offset of its first word.
struct Spans {
    spans: Vec<(u32, u32, usize)>,
    /// In a `.rom` file, where the tags start: right after the enable tables.
    tags_at: Option<usize>,
}

/// jzIntv's map for a `.bin` file without a `.cfg`: file words $0000 to $1FFF at $5000, $2000 to
/// $2FFF at $D000, and $3000 to $3FFF at $F000.
const BIN_MAP: [(u32, u32, usize); 3] =
    [(0x5000, 0x7000, 0), (0xD000, 0xE000, 0x4000), (0xF000, 0x1_0000, 0x6000)];

impl Spans {
    /// The spans of `file`: a `.rom` file's segments, where its header, segment CRCs and table CRC
    /// check out, and jzIntv's map for a `.bin` file otherwise.
    fn of(file: &[u8]) -> Spans {
        Spans::of_rom(file).unwrap_or(Spans { spans: BIN_MAP.to_vec(), tags_at: None })
    }

    /// A `.rom` file's segments, as jzIntv's `icartrom_decode` walks them.
    fn of_rom(file: &[u8]) -> Option<Spans> {
        let [first, count, check] = *file.get(..3)? else { return None };
        if (first != 0xA8 && first & !0x20 != 0x41) || count ^ check != 0xFF {
            return None;
        }
        let mut spans = Vec::new();
        let mut at = 3;
        for _ in 0..count {
            let low = u32::from(*file.get(at)?) << 8;
            let end = (u32::from(*file.get(at + 1)?) << 8) + 0x100;
            let words = end.checked_sub(low)? as usize;
            let crc_at = at + 2 + 2 * words;
            let stored = u16::from_be_bytes([*file.get(crc_at)?, *file.get(crc_at + 1)?]);
            if crc16(&file[at..crc_at]) != stored {
                return None;
            }
            spans.push((low, end, at + 2));
            at = crc_at + 2;
        }
        let tables = file.get(at..at + 50)?;
        if crc16(&tables[..48]) != u16::from_be_bytes([tables[48], tables[49]]) {
            return None;
        }
        Some(Spans { spans, tags_at: Some(at + 50) })
    }

    /// The file offset of the word at `address`, and how many words from it on are in the same
    /// span and in the file.
    fn find(&self, file: &[u8], address: u32) -> Option<(usize, usize)> {
        let &(low, end, start) = self.spans.iter().find(|&&(low, end, _)| (low..end).contains(&address))?;
        let at = start + 2 * (address - low) as usize;
        let words = ((end - address) as usize).min(file.len().saturating_sub(at) / 2);
        (words > 0).then_some((at, words))
    }
}

/// The 16-bit words in `bytes`, big-endian.
fn words(bytes: &[u8]) -> impl Iterator<Item = u16> + '_ {
    bytes.as_chunks::<2>().0.iter().map(|&pair| u16::from_be_bytes(pair))
}

#[cfg(feature = "medium")]
pub use medium::Sources;

#[cfg(feature = "medium")]
mod medium {
    use one_saves::{Medium, Memory, MemoryType};

    use super::{IntvCfg, IntvTags, IntvTitle};
    use crate::headers::values::{ascii, slug, slug_set, unpadded};

    /// The bytes in a sector of JLP flash.
    const SECTOR: u64 = 1536;
    /// The most sectors jzIntv takes from a `.cfg` file.
    const MAX_SECTORS: i64 = 682;
    /// The sectors a JLP board with flash has where nothing says how many.
    const DEFAULT_SECTORS: u64 = 4;

    /// The sources an `intellivision` medium is read from, whichever a dump has: the title record,
    /// a `.bin` file's `.cfg`, and a `.rom` file's tags.
    ///
    /// ```
    /// # use rom_id::headers::intellivision::{IntvCfg, Sources};
    /// # use rom_id::headers::HeaderReader;
    /// let cfg = IntvCfg::read(b"[vars]\njlp = 1\n").unwrap();
    /// let medium = one_saves::Medium::from(Sources { cfg: Some(&cfg), ..Sources::default() });
    /// assert_eq!(medium.save, Some(vec![]));
    /// ```
    #[derive(Debug, Clone, Copy, Default)]
    pub struct Sources<'a> {
        /// The year and title the universal data block points at.
        pub title: Option<&'a IntvTitle>,
        /// The `.cfg` file beside a `.bin` file.
        pub cfg: Option<&'a IntvCfg>,
        /// The tags at the end of a `.rom` file.
        pub tags: Option<&'a IntvTags>,
    }

    /// What a game makes of a piece of hardware.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Level {
        Incompatible,
        DontCare,
        Supports,
        Requires,
    }

    impl Level {
        /// A `.cfg` compatibility value, which jzIntv holds to 0 to 3.
        fn of_cfg(value: i64) -> Level {
            match value.clamp(0, 3) {
                0 => Level::Incompatible,
                1 => Level::DontCare,
                2 => Level::Supports,
                _ => Level::Requires,
            }
        }

        /// A tag's two bits.
        fn of_tag(bits: u8) -> Level {
            match bits & 0x03 {
                0 => Level::DontCare,
                1 => Level::Supports,
                2 => Level::Requires,
                _ => Level::Incompatible,
            }
        }
    }

    /// A piece of hardware, and where the sources say what a game makes of it.
    struct Hardware {
        /// Its slug.
        slug: &'static str,
        /// A `.cfg` file's shorthand variable: its name, and what 0 and any other value mean.
        shorthand: Option<(&'static str, Level, Level)>,
        /// A `.cfg` file's `_compat` variable.
        compat: &'static str,
        /// The compatibility tag's byte, and the shift to its two bits.
        bits: (usize, u8),
    }

    /// The hardware the page lists, in its order.
    const HARDWARE: [Hardware; 5] = [
        Hardware {
            slug: "ecs",
            shorthand: Some(("ecs", Level::DontCare, Level::Requires)),
            compat: "ecs_compat",
            bits: (0, 6),
        },
        Hardware {
            slug: "intellivoice",
            shorthand: Some(("voice", Level::DontCare, Level::Supports)),
            compat: "voice_compat",
            bits: (0, 2),
        },
        Hardware {
            slug: "intellivision-2",
            shorthand: Some(("intv2", Level::Incompatible, Level::DontCare)),
            compat: "intv2_compat",
            bits: (1, 0),
        },
        Hardware { slug: "keyboard-component", shorthand: None, compat: "kc_compat", bits: (0, 0) },
        Hardware { slug: "tutorvision", shorthand: None, compat: "tv_compat", bits: (1, 2) },
    ];

    /// The `intellivision` medium its sources describe.
    ///
    /// `title` and `year` come from the title record: the title where every character is printable
    /// ASCII, without the spaces at its end. The rest comes from the `.cfg` file's variables where
    /// it has them, and from the compatibility tag otherwise. Of a `.cfg` file's variables, the
    /// first of a name wins, and a `_compat` one wins over its shorthand, as in jzIntv.
    ///
    /// Where there is a `.cfg` file or tags, what they leave unsaid takes jzIntv's defaults: no
    /// preference about any hardware, no LTO Flash! mapper, and no JLP board. So `lto_mapper` is
    /// written either way, except from tags alone without the compatibility tag's byte 3, which
    /// is what holds it. `save` is a JLP board's flash, at `jlp_flash` sectors or 4 where nothing
    /// gives the number, and empty for any other cartridge. Where `jlp_flash` is 0 on a board the
    /// `jlp` value gives flash, jzIntv turns the flash off, and `save` is left out. With neither a
    /// `.cfg` file nor tags, only `title` and `year` are written.
    impl From<Sources<'_>> for Medium {
        fn from(sources: Sources<'_>) -> Medium {
            let mut medium = Medium::new(slug("intellivision"));
            if let Some(title) = sources.title {
                if let Some(text) = title.text_ascii().and_then(|text| ascii(unpadded(text.as_bytes(), b" ")))
                {
                    medium = medium.kind_key(8, text);
                }
                medium = medium.kind_key(9, title.year_text());
            }
            let known = sources.cfg.is_some() || sources.tags.is_some();
            if !known {
                return medium;
            }
            let compat = sources.tags.and_then(IntvTags::compatibility);
            let levels = HARDWARE.map(|hardware| {
                let from_cfg = sources.cfg.and_then(|cfg| {
                    let compat = cfg.int(hardware.compat).map(Level::of_cfg);
                    let short = hardware.shorthand.and_then(|(name, zero, other)| {
                        cfg.int(name).map(|value| if value == 0 { zero } else { other })
                    });
                    compat.or(short)
                });
                let (byte, shift) = hardware.bits;
                let from_tag =
                    compat.and_then(|body| body.get(byte)).map(|&bits| Level::of_tag(bits >> shift));
                (hardware.slug, from_cfg.or(from_tag).unwrap_or(Level::DontCare))
            });
            for (key, level) in [(10, Level::Requires), (11, Level::Supports), (12, Level::Incompatible)] {
                let set = levels.iter().filter(|(_, l)| *l == level).map(|(hardware, _)| *hardware);
                if let Some(set) = slug_set(set) {
                    medium = medium.kind_key(key, set);
                }
            }
            let byte3 = compat.and_then(|body| body.get(3)).copied();
            let lto = sources.cfg.and_then(|cfg| cfg.int("lto_mapper")).map(|value| value.clamp(0, 3) != 0);
            let lto = lto.or(byte3.map(|byte| byte & 0x20 != 0));
            if let Some(lto) = lto.or(sources.cfg.map(|_| false)) {
                medium = medium.kind_key(13, lto);
            }
            let jlp =
                sources.cfg.and_then(|cfg| cfg.int("jlp_accel").or(cfg.int("jlp"))).map(|v| v.clamp(0, 3));
            let jlp = jlp.or(byte3.map(|byte| i64::from(byte >> 6))).unwrap_or(0);
            let sectors = sources
                .cfg
                .and_then(|cfg| cfg.int("jlp_flash").or(cfg.int("jlpflash")))
                .map(|v| v.clamp(0, MAX_SECTORS).unsigned_abs());
            let sectors = sectors.or(compat.and_then(|body| {
                let low = *body.get(4)?;
                Some(u64::from(body[3] & 0x03) << 8 | u64::from(low))
            }));
            let boards = ["accelerators", "flash", "accelerators-and-flash"];
            if let Some(&value) = usize::try_from(jlp - 1).ok().and_then(|n| boards.get(n)) {
                medium = medium.kind_key(14, value);
            }
            match (jlp >= 2, sectors.unwrap_or(DEFAULT_SECTORS)) {
                (false, _) => medium.save(vec![]),
                (true, 0) => medium,
                (true, sectors) => medium.memory(Memory::new(MemoryType::Flash, sectors * SECTOR)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_crc_is_ccitts_from_ffff() {
        assert_eq!(crc16(b"123456789"), 0x29B1);
        assert_eq!(crc16(b""), 0xFFFF);
    }

    /// A `.rom` file: a segment at `page` of these words, its CRC, enable tables, and `tags` after.
    pub(super) fn rom(page: u8, words: &[u16], tags: &[u8]) -> Vec<u8> {
        let pages = u8::try_from(words.len().div_ceil(256)).unwrap();
        let mut file = vec![0xA8, 1, 0xFE];
        let segment = file.len();
        file.extend_from_slice(&[page, page + pages - 1]);
        let mut padded = words.to_vec();
        padded.resize(256 * usize::from(pages), 0);
        file.extend(padded.iter().flat_map(|word| word.to_be_bytes()));
        let crc = crc16(&file[segment..]);
        file.extend_from_slice(&crc.to_be_bytes());
        let tables = [0x11u8; 48];
        file.extend_from_slice(&tables);
        file.extend_from_slice(&crc16(&tables).to_be_bytes());
        file.extend_from_slice(tags);
        file
    }

    /// A `.bin` file of these words at $5000.
    pub(super) fn bin(words: &[u16]) -> Vec<u8> {
        words.iter().flat_map(|word| word.to_be_bytes()).collect()
    }

    /// A universal data block that points at a title at `title`, and the words of a record there
    /// for this year less 1900 and this text, at $5014 on.
    pub(super) fn cartridge(title: u16, year: u16, text: &[u8]) -> Vec<u16> {
        let [high, low] = title.to_be_bytes();
        let mut words = vec![0x00, 0x51, 0x00, 0x52, 0x80, 0x51, 0x00, 0x00, 0x00, 0x00];
        words.extend_from_slice(&[u16::from(low), u16::from(high), 0x00C1, 0, 0, 1, 2, 3, 4, 5]);
        words.resize(usize::from(title - 0x5000), 0x0002);
        words.push(year);
        words.extend(text.iter().map(|&c| u16::from(c)));
        words.push(0);
        if words.len() < 0x200 {
            words.resize(0x200, 0x0004);
        }
        words
    }

    #[test]
    fn a_rom_files_segments_say_where_its_words_are() {
        let file = rom(0x50, &cartridge(0x5014, 83, b"SNAFU"), &[]);
        let spans = Spans::of(&file);
        assert_eq!(spans.spans, vec![(0x5000, 0x5200, 5)]);
        assert_eq!(spans.find(&file, 0x500A), Some((5 + 20, 0x200 - 0x0A)));
        assert_eq!(spans.find(&file, 0x5200), None);
        assert_eq!(spans.tags_at, Some(file.len()));
        // A broken CRC makes it no `.rom` file, so it reads as a `.bin`.
        let mut broken = file.clone();
        broken[40] ^= 1;
        assert_eq!(Spans::of(&broken).tags_at, None);
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::{Medium, Memory, MemoryType};

        use super::super::tags::tests::tag;
        use super::{bin, cartridge, rom};
        use crate::headers::HeaderReader;
        use crate::headers::intellivision::{IntvCfg, IntvTags, IntvTitle, Sources};
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(sources: Sources<'_>) -> Medium {
            let medium = Medium::from(sources);
            conforms(&medium);
            medium
        }

        fn cfg(text: &str) -> IntvCfg {
            read_back(text.as_bytes())
        }

        #[test]
        fn a_jlp_homebrew_gives_the_pages_example() {
            let title: IntvTitle = read_back(&bin(&cartridge(0x5014, 119, b"Example Quest  ")));
            let cfg = cfg(
                "[mapping]\n$0000 - $1FFF = $5000\n[vars]\nname = \"Example Quest\"\necs = 1\nvoice = 1\njlp = 3\n",
            );
            let expected = Medium::new(slug("intellivision"))
                .memory(Memory::new(MemoryType::Flash, 6144))
                .kind_key(8, "Example Quest")
                .kind_key(9, "2019")
                .kind_key(10, vec!["ecs"])
                .kind_key(11, vec!["intellivoice"])
                .kind_key(13, false)
                .kind_key(14, "accelerators-and-flash");
            assert_eq!(medium(Sources { title: Some(&title), cfg: Some(&cfg), tags: None }), expected);
        }

        #[test]
        fn a_rom_files_tags_give_the_same() {
            let compat = tag(1, 0x06, &[0b1000_0100, 0x00, 0x00, 0b1100_0000, 0x04]);
            let file = rom(0x50, &cartridge(0x5014, 119, b"Example Quest"), &compat);
            let title: IntvTitle = read_back(&file);
            let tags: IntvTags = read_back(&file);
            let expected = Medium::new(slug("intellivision"))
                .memory(Memory::new(MemoryType::Flash, 6144))
                .kind_key(8, "Example Quest")
                .kind_key(9, "2019")
                .kind_key(10, vec!["ecs"])
                .kind_key(11, vec!["intellivoice"])
                .kind_key(13, false)
                .kind_key(14, "accelerators-and-flash");
            assert_eq!(medium(Sources { title: Some(&title), cfg: None, tags: Some(&tags) }), expected);
        }

        #[test]
        fn a_title_alone_says_nothing_of_the_hardware_or_the_save() {
            let title: IntvTitle = read_back(&bin(&cartridge(0x5014, 80, b"ASTROSMASH")));
            let expected = Medium::new(slug("intellivision")).kind_key(8, "ASTROSMASH").kind_key(9, "1980");
            assert_eq!(medium(Sources { title: Some(&title), ..Sources::default() }), expected);
            // A title in characters outside printable ASCII gives the year alone.
            let odd: IntvTitle = read_back(&bin(&cartridge(0x5014, 80, b"ASTRO\x7FSMASH")));
            assert_eq!(medium(Sources { title: Some(&odd), ..Sources::default() }).kind_keys.get(&8), None);
        }

        #[test]
        fn compat_variables_win_and_the_defaults_fill_in() {
            let cfg = cfg("[vars]\necs = 1\necs_compat = 2\nintv2 = 0\ntv_compat = 3\nkc_compat = 9\n");
            let expected = Medium::new(slug("intellivision"))
                .save(vec![])
                .kind_key(10, vec!["keyboard-component", "tutorvision"])
                .kind_key(11, vec!["ecs"])
                .kind_key(12, vec!["intellivision-2"])
                .kind_key(13, false);
            assert_eq!(medium(Sources { cfg: Some(&cfg), ..Sources::default() }), expected);
        }

        #[test]
        fn the_jlp_board_decides_the_save() {
            let save = |text: &str| medium(Sources { cfg: Some(&cfg(text)), ..Sources::default() }).save;
            assert_eq!(save("[vars]\njlp = 1\n"), Some(vec![]));
            assert_eq!(
                save("[vars]\njlp = 2\njlp_flash = 10\n"),
                Some(vec![Memory::new(MemoryType::Flash, 15_360)])
            );
            assert_eq!(save("[vars]\njlp = 2\njlpflash = 10\njlp_flash = 2\n").unwrap()[0].size, 3072);
            assert_eq!(save("[vars]\njlp_accel = 3\njlp_flash = 0\n"), None, "flash turned off");
            let accelerators = medium(Sources {
                cfg: Some(&cfg("[vars]\njlp = 1\nlto_mapper = 1\n")),
                ..Sources::default()
            });
            assert_eq!(accelerators.kind_keys.get(&14), Some(&"accelerators".into()));
            assert_eq!(accelerators.kind_keys.get(&13), Some(&true.into()));
        }

        #[test]
        fn the_cfg_wins_over_the_tags_and_tags_without_byte_3_give_no_lto() {
            let compat = tag(1, 0x06, &[0b1100_0000, 0x00, 0x00]);
            let file = rom(0x50, &[0x00; 16], &compat);
            let tags = IntvTags::read(&file).unwrap();
            let alone = medium(Sources { tags: Some(&tags), ..Sources::default() });
            assert_eq!(alone, Medium::new(slug("intellivision")).save(vec![]).kind_key(12, vec!["ecs"]));
            let cfg = cfg("[vars]\necs_compat = 3\n");
            let both = medium(Sources { cfg: Some(&cfg), tags: Some(&tags), ..Sources::default() });
            assert_eq!(both.kind_keys.get(&10), Some(&vec!["ecs"].into()));
            assert_eq!(both.kind_keys.get(&12), None);
        }
    }
}
