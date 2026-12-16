//! TIC-80: a `.tic` cartridge's chunks and the metadata tags in its code, and the
//! [`tic-80`](https://docs.1retro.com/specifications/media/tic-80/) medium they describe.
//!
//! A `.tic` file is a run of chunks, each a 4-byte header and a body: tiles, sprites, the map,
//! sound, the code and so on. The header's first byte holds the chunk's type in its low 5 bits
//! and its bank in the high 3, then come the body's length, 16 bits little-endian, and a byte
//! TIC-80 writes as 0. A code or binary chunk of length 0 holds 64 KiB. The code is the code
//! chunks' bodies joined, the highest bank first, up to its first NUL.
//!
//! A cartridge keeps no metadata in a chunk of its own. It keeps tags in comments in its code,
//! such as `-- title: Example Game`, each in the comment syntax of the cartridge's language. The
//! language is the one a `LANG` chunk names, or the one whose `script` tag names it, or Lua.
//!
//! TIC-80's `cart.c` is the reference for the chunks, and `tic_tool_metatag` in its `tools.c` for
//! the tags. This reads a tag the way TIC-80 does. The tag is the first place in the code where
//! its comment, a space, its name and a colon appear, wherever that is. Its value is the rest of
//! that line.

use super::HeaderReader;

/// A chunk of code.
const CHUNK_CODE: u8 = 5;
/// A chunk of code compressed with zlib, which TIC-80 wrote before version 0.80.
const CHUNK_CODE_ZIP: u8 = 16;
/// A chunk of binary, WebAssembly, code.
const CHUNK_BINARY: u8 = 19;
/// The chunk that names the cartridge's language.
const CHUNK_LANG: u8 = 20;
/// The largest chunk type.
const CHUNK_LAST: u8 = CHUNK_LANG;
/// What a code or binary chunk of length 0 holds.
const BANK_SIZE: usize = 0x1_0000;

/// A language TIC-80 runs a cartridge's code in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language {
    /// Its id, which a `LANG` chunk holds.
    pub id: u8,
    /// Its name, which a `script` tag gives.
    pub name: &'static str,
    /// What starts a comment in it, and so a tag.
    pub comment: &'static str,
}

/// The languages TIC-80 runs, ordered by name as TIC-80 orders them to find one by its `script`
/// tag.
pub const LANGUAGES: [Language; 15] = [
    Language { id: 14, name: "fennel", comment: ";" },
    Language { id: 22, name: "forth", comment: "\\" },
    Language { id: 0x66, name: "gravity", comment: "//" },
    Language { id: 18, name: "janet", comment: "#" },
    Language { id: 12, name: "js", comment: "//" },
    Language { id: 10, name: "lua", comment: "--" },
    Language { id: 0x55, name: "miniscript", comment: "//" },
    Language { id: 13, name: "moon", comment: "--" },
    Language { id: 20, name: "python", comment: "#" },
    Language { id: 11, name: "ruby", comment: "#" },
    Language { id: 19, name: "scheme", comment: ";;" },
    Language { id: 15, name: "squirrel", comment: "//" },
    Language { id: 17, name: "wasm", comment: "--" },
    Language { id: 16, name: "wren", comment: "//" },
    Language { id: 21, name: "yue", comment: "--" },
];

/// Lua, the language of a cartridge that names none.
const LUA: Language = LANGUAGES[5];

/// A `.tic` cartridge: its bytes as they were, and the chunks they hold.
///
/// ```
/// use rom_id::headers::{HeaderReader, tic80::TicCart};
///
/// let code = b"-- title: Example Game\n-- saveid: example-game\nfunction TIC() end\n";
/// let mut tic = vec![5, code.len() as u8, 0, 0];
/// tic.extend_from_slice(code);
/// let cart = TicCart::read(&tic).unwrap();
/// assert_eq!(cart.tag("title").as_deref(), Some("Example Game"));
/// assert_eq!(cart.saveid().as_deref(), Some("example-game"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicCart {
    /// The file, every byte as it was read.
    pub file: Vec<u8>,
    /// Its chunks, in the file's order.
    pub chunks: Vec<TicChunk>,
}

/// A chunk's header, and where it sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TicChunk {
    /// Where the chunk's header starts in the file. Not part of the header.
    pub offset: usize,
    /// The chunk's type: the low 5 bits of the header's first byte.
    pub kind: u8,
    /// The chunk's bank: the high 3 bits of that byte.
    pub bank: u8,
    /// The body's length as the header holds it: 0 for 64 KiB in a code or binary chunk.
    pub size: u16,
    /// The header's last byte, which TIC-80 writes as 0.
    pub reserved: u8,
}

impl TicChunk {
    /// How many bytes the body holds.
    #[must_use]
    pub fn len(&self) -> usize {
        if self.size == 0 && matches!(self.kind, CHUNK_CODE | CHUNK_BINARY) {
            BANK_SIZE
        } else {
            usize::from(self.size)
        }
    }

    /// Whether the body is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Where the body sits in the file.
    #[must_use]
    pub fn body(&self) -> std::ops::Range<usize> {
        self.offset + 4..self.offset + 4 + self.len()
    }
}

impl HeaderReader for TicCart {
    /// Reads a `.tic` file. For a cartridge in a PNG picture, `.tic.png`, the caller passes the
    /// `.tic` bytes the picture holds, after inflating them. TIC-80 keeps them zlib-compressed in a
    /// `caRt` chunk of the PNG, or in its pixels' low bits.
    ///
    /// The file has to be chunks from start to end, each of a type TIC-80 defines, and one of them
    /// has to hold code.
    fn read(file: &[u8]) -> Option<Self> {
        let mut chunks = Vec::new();
        let mut at = 0;
        while at < file.len() {
            let header = file.get(at..at + 4)?;
            let chunk = TicChunk {
                offset: at,
                kind: header[0] & 0x1F,
                bank: header[0] >> 5,
                size: u16::from_le_bytes([header[1], header[2]]),
                reserved: header[3],
            };
            if chunk.kind > CHUNK_LAST || chunk.body().end > file.len() {
                return None;
            }
            at = chunk.body().end;
            chunks.push(chunk);
        }
        let coded = chunks.iter().any(|chunk| matches!(chunk.kind, CHUNK_CODE | CHUNK_CODE_ZIP));
        coded.then(|| TicCart { file: file.to_vec(), chunks })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        self.file.clone()
    }
}

impl TicCart {
    /// The cartridge's code, as TIC-80 loads it: each bank's last code chunk, the highest bank
    /// first, up to the first NUL. `None` for a cartridge whose code is compressed, which TIC-80
    /// reads in place of the code chunks.
    #[must_use]
    pub fn code(&self) -> Option<Vec<u8>> {
        if self.chunks.iter().any(|chunk| chunk.kind == CHUNK_CODE_ZIP && !chunk.is_empty()) {
            return None;
        }
        let mut banks: [Option<&TicChunk>; 8] = [None; 8];
        for chunk in self.chunks.iter().filter(|chunk| chunk.kind == CHUNK_CODE) {
            banks[usize::from(chunk.bank)] = Some(chunk);
        }
        let mut code: Vec<u8> =
            banks.iter().rev().flatten().flat_map(|chunk| &self.file[chunk.body()]).copied().collect();
        if let Some(end) = code.iter().position(|&byte| byte == 0) {
            code.truncate(end);
        }
        Some(code)
    }

    /// The id the last `LANG` chunk holds, where there is one with a body.
    #[must_use]
    pub fn language_id(&self) -> Option<u8> {
        let lang = self.chunks.iter().rev().find(|chunk| chunk.kind == CHUNK_LANG && !chunk.is_empty())?;
        Some(self.file[lang.body().start])
    }

    /// The cartridge's language, as TIC-80 picks it: the first, by name, whose id the `LANG`
    /// chunk holds or whose `script` tag names it, or Lua.
    #[must_use]
    pub fn language(&self) -> Language {
        let code = self.code().unwrap_or_default();
        let id = self.language_id();
        LANGUAGES
            .into_iter()
            .find(|language| {
                Some(language.id) == id
                    || metatag(&code, "script", Some(language.comment)) == Some(language.name.as_bytes())
            })
            .unwrap_or(LUA)
    }

    /// The text of the tag `tag`, in the language's comment syntax. `None` where the code has no
    /// such tag, or it is empty or not UTF-8, or the code is compressed.
    #[must_use]
    pub fn tag(&self, tag: &str) -> Option<String> {
        self.text_of(tag, Some(self.language().comment))
    }

    /// The `saveid` tag. TIC-80 looks for `saveid:` alone, with no comment before it, so this
    /// does too.
    #[must_use]
    pub fn saveid(&self) -> Option<String> {
        self.text_of("saveid", None)
    }

    /// A tag's text, where it is UTF-8 and not empty.
    fn text_of(&self, tag: &str, comment: Option<&str>) -> Option<String> {
        let code = self.code()?;
        String::from_utf8(metatag(&code, tag, comment)?.to_vec()).ok().filter(|text| !text.is_empty())
    }
}

/// A tag's value, as `tic_tool_metatag` finds it. It starts after the first place `code` holds
/// the comment, a space, the tag and a colon, or the tag and a colon where there is no comment. It
/// runs to the next line feed, without the spaces around it. `None` where there is no such place,
/// or no line feed after it, which TIC-80 also takes for no tag.
fn metatag<'a>(code: &'a [u8], tag: &str, comment: Option<&str>) -> Option<&'a [u8]> {
    let needle = match comment {
        Some(comment) => format!("{comment} {tag}:"),
        None => format!("{tag}:"),
    };
    let start = code.windows(needle.len()).position(|window| window == needle.as_bytes())? + needle.len();
    let end = start + code[start..].iter().position(|&byte| byte == b'\n')?;
    let space = |byte: &u8| matches!(byte, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r');
    let value = &code[start..end];
    let first = value.iter().position(|byte| !space(byte)).unwrap_or(value.len());
    let last = value.iter().rposition(|byte| !space(byte)).map_or(first, |last| last + 1);
    Some(&value[first..last])
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::TicCart;
    use crate::headers::values::slug;

    /// The `tic-80` medium a cartridge describes, keys 8 to 12 from the `title`, `author`,
    /// `desc`, `version` and `saveid` tags. A tag the cartridge lacks or leaves empty is left
    /// out, and so is every tag of a cartridge whose code is compressed.
    impl From<&TicCart> for Medium {
        fn from(cart: &TicCart) -> Medium {
            let mut medium = Medium::new(slug("tic-80"));
            let tags = [
                (8, cart.tag("title")),
                (9, cart.tag("author")),
                (10, cart.tag("desc")),
                (11, cart.tag("version")),
                (12, cart.saveid()),
            ];
            for (key, text) in tags {
                if let Some(text) = text {
                    medium = medium.kind_key(key, text.as_str());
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

    /// A chunk of type `kind` in bank `bank`, holding `body`.
    fn chunk(kind: u8, bank: u8, body: &[u8]) -> Vec<u8> {
        let size = u16::try_from(body.len() % BANK_SIZE).unwrap();
        let mut bytes = vec![kind | (bank << 5)];
        bytes.extend_from_slice(&size.to_le_bytes());
        bytes.push(0);
        bytes.extend_from_slice(body);
        bytes
    }

    /// A cartridge as TIC-80 saves one: a default palette, some tiles, then `code` in bank 0.
    fn cart(code: &[u8]) -> Vec<u8> {
        [chunk(17, 0, &[]), chunk(1, 0, &[0x11; 32]), chunk(CHUNK_CODE, 0, code)].concat()
    }

    /// The page's example, in Lua.
    const EXAMPLE: &[u8] =
        b"-- title:   Example Game\r\n-- author:  A. Developer\n-- desc: \n-- script: lua\n\
        -- version: 1.2\n-- saveid:  example-game\n\nfunction TIC()\n cls(13)\nend\n";

    #[test]
    fn a_cartridges_tags_are_read_from_its_code() {
        let cart: TicCart = read_back(&cart(EXAMPLE));
        assert_eq!(cart.chunks.len(), 3);
        assert_eq!(cart.language(), LUA);
        assert_eq!(
            (cart.tag("title").as_deref(), cart.tag("author").as_deref()),
            (Some("Example Game"), Some("A. Developer"))
        );
        assert_eq!((cart.tag("desc"), cart.tag("version").as_deref()), (None, Some("1.2")));
        assert_eq!(cart.saveid().as_deref(), Some("example-game"));
        assert_eq!(cart.tag("site"), None);
    }

    #[test]
    fn code_in_several_banks_is_joined_highest_first() {
        let big = [b"-- title: Big\n".as_slice(), &vec![b' '; BANK_SIZE - 14]].concat();
        let file = [chunk(CHUNK_CODE, 1, &big), chunk(CHUNK_CODE, 0, b"\n-- author: Tail\n\0junk")].concat();
        let cart: TicCart = read_back(&file);
        assert_eq!(cart.chunks[0].size, 0, "a full bank's length is written as 0");
        assert_eq!(cart.code().map(|code| code.len()), Some(BANK_SIZE + 17));
        assert_eq!(
            (cart.tag("title").as_deref(), cart.tag("author").as_deref()),
            (Some("Big"), Some("Tail"))
        );
    }

    #[test]
    fn the_language_comes_from_a_lang_chunk_or_a_script_tag() {
        let js = b"// title: In JS\n// script: js\n";
        assert_eq!(read_back::<TicCart>(&cart(js)).tag("title").as_deref(), Some("In JS"));
        let by_id = [cart(b"# title: In Python\n"), chunk(CHUNK_LANG, 0, &[20])].concat();
        let by_id: TicCart = read_back(&by_id);
        assert_eq!((by_id.language().name, by_id.tag("title").as_deref()), ("python", Some("In Python")));
        // Fennel looks for `; script:`, which a Scheme cartridge's `;; script:` holds too.
        assert_eq!(read_back::<TicCart>(&cart(b";; script: scheme\n")).language().name, "scheme");
        // A tag in another language's comments is not the cartridge's.
        assert_eq!(read_back::<TicCart>(&cart(b"# title: Not Lua\n")).tag("title"), None);
    }

    #[test]
    fn a_tag_reads_as_tic_80_reads_it() {
        // The first place the tag appears, even in a string, and only with a line feed after it.
        let cart: TicCart = read_back(&cart(b"print(\"-- title: Here\")\n-- title: There\n-- author: Last"));
        assert_eq!((cart.tag("title").as_deref(), cart.tag("author")), (Some("Here\")"), None));
        // `saveid:` needs no comment before it.
        assert_eq!(
            read_back::<TicCart>(&self::cart(b"local saveid: = 1\n")).saveid().as_deref(),
            Some("= 1")
        );
    }

    #[test]
    fn compressed_code_gives_no_tags() {
        let file =
            [chunk(CHUNK_CODE_ZIP, 0, &[0x78, 0x9C, 0x03, 0x00]), chunk(CHUNK_CODE, 0, EXAMPLE)].concat();
        let cart: TicCart = read_back(&file);
        assert_eq!((cart.code(), cart.tag("title"), cart.language()), (None, None, LUA));
    }

    #[test]
    fn what_is_not_a_cartridge_is_not_read() {
        assert_eq!(TicCart::read(&chunk(1, 0, &[0; 32])), None, "no code");
        assert_eq!(TicCart::read(&[cart(EXAMPLE), vec![0, 0]].concat()), None, "bytes after the last chunk");
        assert_eq!(TicCart::read(&cart(EXAMPLE)[..20]), None, "a chunk cut short");
        assert_eq!(
            TicCart::read(&[chunk(21, 0, &[]), cart(EXAMPLE)].concat()),
            None,
            "a type TIC-80 does not define"
        );
        assert_eq!(TicCart::read(b"\x89PNG\r\n\x1a\n"), None, "a picture");
        assert_eq!(TicCart::read(&[]), None, "nothing");
    }

    #[test]
    fn any_cartridge_read_gives_its_bytes_back() {
        round_trips::<TicCart>(500, |noise: &mut Noise| {
            let mut file = Vec::new();
            for _ in 0..noise.byte() % 4 {
                let len = usize::from(noise.byte());
                file.extend(chunk(noise.byte() % 21, noise.byte() % 8, &noise.bytes(len)));
            }
            let len = usize::from(noise.byte());
            let code = noise.bytes(len);
            file.extend(chunk(CHUNK_CODE, noise.byte() % 8, &code));
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{EXAMPLE, cart};
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::tic80::TicCart;
        use crate::headers::values::slug;

        fn medium(file: &[u8]) -> Medium {
            let medium = Medium::from(&read_back::<TicCart>(file));
            conforms(&medium);
            medium
        }

        #[test]
        fn the_pages_example() {
            let expected = Medium::new(slug("tic-80"))
                .kind_key(8, "Example Game")
                .kind_key(9, "A. Developer")
                .kind_key(11, "1.2")
                .kind_key(12, "example-game");
            assert_eq!(medium(&cart(EXAMPLE)), expected);
        }

        #[test]
        fn a_cartridge_without_tags_gives_the_kind_alone() {
            assert_eq!(medium(&cart(b"function TIC() end\n")), Medium::new(slug("tic-80")));
            assert_eq!(medium(&cart(b"-- title: \xFF\xFE\n")), Medium::new(slug("tic-80")));
        }
    }
}
