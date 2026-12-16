//! Solarus: a quest's `quest.dat`, and the
//! [`solarus`](https://docs.1retro.com/specifications/media/solarus/) medium it describes.
//!
//! A Solarus quest keeps its properties in `quest.dat`, at the root of its `data/` folder or its
//! `data.solarus` archive. It is a UTF-8 file in Lua syntax, one call of `quest` with a table:
//! `quest{ solarus_version = "1.6", write_dir = "my_quest", ... }`. The engine runs it as Lua.
//! This reads it with a small parser that takes the syntax such a file uses, and nothing else:
//! strings in either quotes or long brackets, numbers, booleans, `nil`, and tables of those.
//!
//! The Solarus documentation's
//! [quest properties file](https://doxygen.solarus-games.org/latest/quest_properties_file.html)
//! defines the properties, and the engine's `QuestProperties.cpp` reads them.

use super::HeaderReader;

/// How deep tables may nest before a file is taken for something else.
const MAX_DEPTH: usize = 16;

/// A `quest.dat`: its bytes as they were, and the properties its table gives.
///
/// ```
/// use rom_id::headers::{HeaderReader, solarus::QuestDat};
///
/// let quest = QuestDat::read(b"quest{\n  solarus_version = \"1.6\",\n  write_dir = \"my_quest\",\n}\n").unwrap();
/// assert_eq!((quest.text("solarus_version"), quest.text("write_dir")), (Some("1.6"), Some("my_quest")));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestDat {
    /// The file, every byte as it was read.
    pub file: Vec<u8>,
    /// The named fields of the table passed to `quest`, in the file's order. Lua keeps the last of
    /// two fields of one name, and so does [`get`](QuestDat::get).
    pub properties: Vec<(String, LuaValue)>,
}

/// A value in a `quest.dat`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LuaValue {
    /// A string, as the bytes its escapes make. Lua's strings are bytes, which a quest's are
    /// meant to be in UTF-8.
    String(Vec<u8>),
    /// A number, as the file writes it.
    Number(String),
    /// `true` or `false`.
    Boolean(bool),
    /// `nil`.
    Nil,
    /// A table: its fields in order, each with its name, or `None` for a positional one.
    Table(Vec<(Option<String>, LuaValue)>),
}

impl HeaderReader for QuestDat {
    /// Reads a `quest.dat`, which the caller takes out of the quest's folder or archive.
    ///
    /// The file has to be one call of `quest` with a table, `quest{...}` or `quest({...})`, and
    /// nothing else but spaces and comments.
    fn read(file: &[u8]) -> Option<Self> {
        let mut parser = Parser { src: file, at: 0 };
        parser.skip();
        if parser.identifier()? != "quest" {
            return None;
        }
        parser.skip();
        let paren = parser.eat(b'(');
        parser.skip();
        let LuaValue::Table(fields) = parser.table(0)? else { return None };
        parser.skip();
        if paren && !parser.eat(b')') {
            return None;
        }
        parser.skip();
        parser.eat(b';');
        parser.skip();
        if parser.at != file.len() {
            return None;
        }
        let properties = fields.into_iter().filter_map(|(name, value)| Some((name?, value))).collect();
        Some(QuestDat { file: file.to_vec(), properties })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        self.file.clone()
    }
}

impl QuestDat {
    /// The value of the property `name`: the last the table gives it, as Lua keeps.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&LuaValue> {
        self.properties.iter().rev().find(|(key, _)| key == name).map(|(_, value)| value)
    }

    /// The property `name` as text: a string in UTF-8. `None` where it is anything else.
    #[must_use]
    pub fn text(&self, name: &str) -> Option<&str> {
        match self.get(name)? {
            LuaValue::String(bytes) => std::str::from_utf8(bytes).ok(),
            _ => None,
        }
    }

    /// `release_date` as a date: `YYYY-MM-DD` as the documentation writes it, or the year and
    /// month of one, or `YYYYMMDD`, which the quest editor writes. `None` for anything else.
    #[must_use]
    pub fn release_date(&self) -> Option<String> {
        let date = self.text("release_date")?;
        let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
        let (year, month, day) = match date.len() {
            4 => (date, None, None),
            7 if date.as_bytes()[4] == b'-' => (&date[..4], Some(&date[5..]), None),
            10 if date.as_bytes()[4] == b'-' && date.as_bytes()[7] == b'-' => {
                (&date[..4], Some(&date[5..7]), Some(&date[8..]))
            }
            8 if digits(date) => (&date[..4], Some(&date[4..6]), Some(&date[6..])),
            _ => return None,
        };
        let in_range = |part: Option<&str>, range: std::ops::RangeInclusive<u8>| {
            part.is_none_or(|part| {
                part.len() == 2 && digits(part) && part.parse().is_ok_and(|n| range.contains(&n))
            })
        };
        if !digits(year) || !in_range(month, 1..=12) || !in_range(day, 1..=31) {
            return None;
        }
        Some([Some(year), month, day].into_iter().flatten().collect::<Vec<_>>().join("-"))
    }

    /// `normal_quest_size` as a width and a height in pixels, from its `"320x240"`. `None` where
    /// the quest does not give it, or gives something else, or a side of 0.
    #[must_use]
    pub fn normal_quest_size(&self) -> Option<(u64, u64)> {
        let (width, height) = self.text("normal_quest_size")?.split_once('x')?;
        let side = |side: &str| {
            side.bytes()
                .all(|byte| byte.is_ascii_digit())
                .then(|| side.parse::<u64>().ok())
                .flatten()
                .filter(|&n| n > 0)
        };
        side(width).zip(side(height))
    }

    /// `solarus_version`, where it is a major and minor version, and perhaps a patch, in digits.
    #[must_use]
    pub fn solarus_version(&self) -> Option<&str> {
        let version = self.text("solarus_version")?;
        let parts: Vec<&str> = version.split('.').collect();
        let digits = |part: &&str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
        ((2..=3).contains(&parts.len()) && parts.iter().all(digits)).then_some(version)
    }
}

/// A Lua reader for what a `quest.dat` holds, over its bytes.
struct Parser<'a> {
    src: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.src.get(self.at).copied()
    }

    /// Steps over `byte` where it is next.
    fn eat(&mut self, byte: u8) -> bool {
        let next = self.peek() == Some(byte);
        if next {
            self.at += 1;
        }
        next
    }

    /// Steps over spaces and comments: `--` to the end of the line, or a long comment `--[[ ]]`.
    fn skip(&mut self) {
        loop {
            while self.peek().is_some_and(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | 0x0B | 0x0C)) {
                self.at += 1;
            }
            if !self.src[self.at..].starts_with(b"--") {
                return;
            }
            self.at += 2;
            if let Some(close) = self.long_bracket() {
                self.at = find(self.src, &close, self.at).map_or(self.src.len(), |end| end + close.len());
            } else {
                self.at = find(self.src, b"\n", self.at).map_or(self.src.len(), |end| end + 1);
            }
        }
    }

    /// Steps over a long bracket's opening, `[[` or `[==[`, where one is next, and gives the
    /// bracket that closes it.
    fn long_bracket(&mut self) -> Option<Vec<u8>> {
        let rest = &self.src[self.at..];
        let level = rest.get(1..)?.iter().take_while(|&&byte| byte == b'=').count();
        if rest.first() != Some(&b'[') || rest.get(1 + level) != Some(&b'[') {
            return None;
        }
        self.at += level + 2;
        Some([b"]".as_slice(), &vec![b'='; level], b"]"].concat())
    }

    /// An identifier: a letter or `_`, then letters, digits and `_`.
    fn identifier(&mut self) -> Option<String> {
        let start = self.at;
        if !self.peek().is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_') {
            return None;
        }
        while self.peek().is_some_and(|byte| byte.is_ascii_alphanumeric() || byte == b'_') {
            self.at += 1;
        }
        Some(String::from_utf8_lossy(&self.src[start..self.at]).into_owned())
    }

    /// A table constructor, `{` fields `}`.
    fn table(&mut self, depth: usize) -> Option<LuaValue> {
        if depth > MAX_DEPTH || !self.eat(b'{') {
            return None;
        }
        let mut fields = Vec::new();
        loop {
            self.skip();
            if self.eat(b'}') {
                return Some(LuaValue::Table(fields));
            }
            fields.push(self.field(depth)?);
            self.skip();
            if !self.eat(b',') && !self.eat(b';') {
                self.skip();
                return self.eat(b'}').then_some(LuaValue::Table(fields));
            }
        }
    }

    /// One field of a table: `name = value`, `["name"] = value`, or a value on its own.
    fn field(&mut self, depth: usize) -> Option<(Option<String>, LuaValue)> {
        let start = self.at;
        let name = if self.peek() == Some(b'[')
            && self.src.get(self.at + 1).is_some_and(|&b| b == b'"' || b == b'\'')
        {
            self.at += 1;
            self.skip();
            let LuaValue::String(name) = self.value(depth)? else { return None };
            self.skip();
            if !self.eat(b']') {
                return None;
            }
            Some(String::from_utf8(name).ok()?)
        } else {
            self.identifier().filter(|name| !matches!(name.as_str(), "true" | "false" | "nil"))
        };
        if let Some(name) = name {
            self.skip();
            if self.peek() == Some(b'=') && self.src.get(self.at + 1) != Some(&b'=') {
                self.at += 1;
                self.skip();
                return Some((Some(name), self.value(depth)?));
            }
            // A name not followed by `=` is a variable, which this does not read.
            return None;
        }
        self.at = start;
        Some((None, self.value(depth)?))
    }

    /// A value: a string, a number, `true`, `false`, `nil` or a table.
    fn value(&mut self, depth: usize) -> Option<LuaValue> {
        match self.peek()? {
            b'"' | b'\'' => self.short_string().map(LuaValue::String),
            b'[' => {
                let close = self.long_bracket()?;
                // A newline right after the opening bracket is not part of the string.
                if self.src[self.at..].starts_with(b"\r\n") || self.src[self.at..].starts_with(b"\n\r") {
                    self.at += 2;
                } else if matches!(self.peek(), Some(b'\n' | b'\r')) {
                    self.at += 1;
                }
                let end = find(self.src, &close, self.at)?;
                let text = self.src[self.at..end].to_vec();
                self.at = end + close.len();
                Some(LuaValue::String(text))
            }
            b'{' => self.table(depth + 1),
            b'-' | b'.' | b'0'..=b'9' => self.number().map(LuaValue::Number),
            _ => match self.identifier()?.as_str() {
                "true" => Some(LuaValue::Boolean(true)),
                "false" => Some(LuaValue::Boolean(false)),
                "nil" => Some(LuaValue::Nil),
                _ => None,
            },
        }
    }

    /// A number, with a minus sign before it, as its text.
    fn number(&mut self) -> Option<String> {
        let start = self.at;
        self.eat(b'-');
        let digits_from = self.at;
        while let Some(byte) = self.peek() {
            let exponent_sign = matches!(byte, b'+' | b'-')
                && self.at > digits_from
                && matches!(self.src[self.at - 1], b'e' | b'E' | b'p' | b'P')
                && !self.src[digits_from..].starts_with(b"0x");
            if byte.is_ascii_alphanumeric() || byte == b'.' || exponent_sign {
                self.at += 1;
            } else {
                break;
            }
        }
        let text = std::str::from_utf8(&self.src[start..self.at]).ok()?;
        let body = &text[digits_from - start..];
        let decimal = body.parse::<f64>().is_ok() && body.bytes().any(|byte| byte.is_ascii_digit());
        let hex = body.len() > 2
            && (body.starts_with("0x") || body.starts_with("0X"))
            && body[2..].bytes().all(|byte| byte.is_ascii_hexdigit());
        (decimal || hex).then(|| text.to_owned())
    }

    /// A string in quotes, with Lua's escapes, as its bytes.
    fn short_string(&mut self) -> Option<Vec<u8>> {
        let quote = self.peek()?;
        self.at += 1;
        let mut out = Vec::new();
        loop {
            let byte = self.peek()?;
            self.at += 1;
            match byte {
                _ if byte == quote => return Some(out),
                b'\n' | b'\r' => return None,
                b'\\' => self.escape(&mut out)?,
                _ => out.push(byte),
            }
        }
    }

    /// What follows a `\` in a string, into `out`.
    fn escape(&mut self, out: &mut Vec<u8>) -> Option<()> {
        let byte = self.peek()?;
        self.at += 1;
        match byte {
            b'a' => out.push(0x07),
            b'b' => out.push(0x08),
            b'f' => out.push(0x0C),
            b'n' | b'\n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'v' => out.push(0x0B),
            b'\\' | b'"' | b'\'' => out.push(byte),
            b'\r' => {
                self.eat(b'\n');
                out.push(b'\n');
            }
            b'z' => {
                while self.peek().is_some_and(|byte| byte.is_ascii_whitespace()) {
                    self.at += 1;
                }
            }
            b'x' => {
                let hex = std::str::from_utf8(self.src.get(self.at..self.at + 2)?).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                self.at += 2;
            }
            b'u' => {
                if !self.eat(b'{') {
                    return None;
                }
                let end = find(self.src, b"}", self.at)?;
                let code =
                    u32::from_str_radix(std::str::from_utf8(&self.src[self.at..end]).ok()?, 16).ok()?;
                let mut buf = [0u8; 4];
                out.extend_from_slice(char::from_u32(code)?.encode_utf8(&mut buf).as_bytes());
                self.at = end + 1;
            }
            b'0'..=b'9' => {
                let mut value = u32::from(byte - b'0');
                for _ in 0..2 {
                    match self.peek() {
                        Some(digit @ b'0'..=b'9') => {
                            value = value * 10 + u32::from(digit - b'0');
                            self.at += 1;
                        }
                        _ => break,
                    }
                }
                out.push(u8::try_from(value).ok()?);
            }
            _ => return None,
        }
        Some(())
    }
}

/// Where `needle` next starts in `src`, at or after `from`.
fn find(src: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    src.get(from..)?.windows(needle.len()).position(|window| window == needle).map(|at| at + from)
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::QuestDat;
    use crate::headers::values::slug;

    /// The `solarus` medium a `quest.dat` describes, keys 8 to 16 as the page defines them.
    ///
    /// Each is the property the page names. A property the file leaves empty or out is left out.
    /// The engine's defaults are the engine's, not the file's: `normal_quest_size`'s `"320x240"`,
    /// and `title_bar` for a missing `title`. A `release_date` that is no date, a
    /// `solarus_version` that is no version and a `normal_quest_size` that is no size are left out.
    impl From<&QuestDat> for Medium {
        fn from(quest: &QuestDat) -> Medium {
            let mut medium = Medium::new(slug("solarus"));
            let texts = [
                (8, quest.text("title")),
                (9, quest.text("author")),
                (10, quest.text("quest_version")),
                (12, quest.text("short_description")),
                (13, quest.text("write_dir")),
                (14, quest.solarus_version()),
            ];
            for (key, text) in texts {
                if let Some(text) = text.filter(|text| !text.is_empty()) {
                    medium = medium.kind_key(key, text);
                }
            }
            if let Some(date) = quest.release_date() {
                medium = medium.kind_key(11, date);
            }
            if let Some((width, height)) = quest.normal_quest_size() {
                medium = medium.kind_key(15, width).kind_key(16, height);
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// The page's example, as the quest editor writes a `quest.dat`.
    const EXAMPLE: &[u8] = br#"-- Properties of the quest.
quest{
  solarus_version = "1.6",
  write_dir = "example_quest",
  title = "Example Quest",
  short_description = "",
  long_description = [[
Travel the world.
And save it.]],
  author = "A. Developer",
  quest_version = "1.0.0",
  release_date = "2020-04-01",
  website = "",
  normal_quest_size = "320x240",
  min_quest_size = "320x240",
  max_quest_size = "320x240",
  languages = { "en", "fr" },
  min_players = 1,
  dynamic_timestep = true,
  target_fps = 60,
}

"#;

    #[test]
    fn every_property_is_read_and_the_file_kept() {
        let quest: QuestDat = read_back(EXAMPLE);
        assert_eq!(
            (quest.text("title"), quest.text("write_dir")),
            (Some("Example Quest"), Some("example_quest"))
        );
        assert_eq!(quest.text("long_description"), Some("Travel the world.\nAnd save it."));
        assert_eq!(quest.get("min_players"), Some(&LuaValue::Number("1".into())));
        assert_eq!(quest.get("dynamic_timestep"), Some(&LuaValue::Boolean(true)));
        let languages = LuaValue::Table(vec![
            (None, LuaValue::String(b"en".to_vec())),
            (None, LuaValue::String(b"fr".to_vec())),
        ]);
        assert_eq!(quest.get("languages"), Some(&languages));
        assert_eq!(
            (quest.release_date().as_deref(), quest.normal_quest_size()),
            (Some("2020-04-01"), Some((320, 240)))
        );
    }

    #[test]
    fn lua_syntax_beyond_the_editors_is_read() {
        let quest: QuestDat = read_back(
            b"--[==[ a long\ncomment ]==] quest({ ['title'] = 'It\\'s \\x41\\u{e9}\\65';\n\
              write_dir = \"a\\z\n    b\", solarus_version = \"1.5\" -- trailing\n , x = -0x1F, y = 1.5e-3 });\n",
        );
        assert_eq!((quest.text("title"), quest.text("write_dir")), (Some("It's A\u{e9}A"), Some("ab")));
        assert_eq!(quest.get("x"), Some(&LuaValue::Number("-0x1F".into())));
        assert_eq!(quest.get("y"), Some(&LuaValue::Number("1.5e-3".into())));
        // Lua keeps the last of two fields of one name.
        assert_eq!(read_back::<QuestDat>(b"quest{ title = \"a\", title = \"b\" }").text("title"), Some("b"));
    }

    #[test]
    fn a_release_date_in_either_form_is_a_date() {
        let date = |text: &str| {
            read_back::<QuestDat>(format!("quest{{release_date=\"{text}\"}}").as_bytes()).release_date()
        };
        assert_eq!(date("20180816").as_deref(), Some("2018-08-16"));
        assert_eq!(date("2018-08").as_deref(), Some("2018-08"));
        assert_eq!(date("2018").as_deref(), Some("2018"));
        assert_eq!(date("2018-13-01"), None);
        assert_eq!(date("16/08/2018"), None);
        assert_eq!(date(""), None);
    }

    #[test]
    fn what_is_not_a_quest_dat_is_not_read() {
        assert_eq!(QuestDat::read(b"sprite{ id = \"hero\" }"), None, "another call");
        assert_eq!(QuestDat::read(b"quest{ title = \"a\" } print(1)"), None, "more after it");
        assert_eq!(QuestDat::read(b"quest{ title = name }"), None, "a variable");
        assert_eq!(QuestDat::read(b"quest{ title = \"a\" .. \"b\" }"), None, "an expression");
        assert_eq!(QuestDat::read(b"quest{ title = \"unclosed }"), None, "a string with no end");
        assert_eq!(QuestDat::read(b"quest{ title = \"a\""), None, "a table with no end");
        let deep = format!("quest{{ x = {}{} }}", "{".repeat(40), "}".repeat(40));
        assert_eq!(QuestDat::read(deep.as_bytes()), None, "tables nested too deep");
    }

    #[test]
    fn any_file_read_gives_its_bytes_back() {
        let keys = ["title", "author", "write_dir", "solarus_version", "release_date", "normal_quest_size"];
        round_trips::<QuestDat>(500, |noise: &mut Noise| {
            let mut file = b"quest{\n".to_vec();
            for _ in 0..noise.byte() % 8 {
                file.extend_from_slice(keys[usize::from(noise.byte()) % keys.len()].as_bytes());
                file.extend_from_slice(b" = \"");
                let len = noise.byte() % 24;
                file.extend(
                    (0..len).map(|_| b' ' + noise.byte() % 95).filter(|&byte| byte != b'"' && byte != b'\\'),
                );
                file.extend_from_slice(b"\",\n");
            }
            file.extend_from_slice(b"}\n");
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::EXAMPLE;
        use crate::headers::solarus::QuestDat;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(file: &[u8]) -> Medium {
            let medium = Medium::from(&read_back::<QuestDat>(file));
            conforms(&medium);
            medium
        }

        #[test]
        fn the_pages_example() {
            let expected = Medium::new(slug("solarus"))
                .kind_key(8, "Example Quest")
                .kind_key(9, "A. Developer")
                .kind_key(10, "1.0.0")
                .kind_key(11, "2020-04-01")
                .kind_key(13, "example_quest")
                .kind_key(14, "1.6")
                .kind_key(15, 320u64)
                .kind_key(16, 240u64);
            assert_eq!(medium(EXAMPLE), expected);
        }

        #[test]
        fn what_the_file_leaves_out_or_misstates_is_left_out() {
            let old = medium(
                b"quest{ solarus_version = \"1.x\", title_bar = \"Old Quest\", normal_quest_size = \"big\" }",
            );
            assert_eq!(old, Medium::new(slug("solarus")));
            let patch = medium(b"quest{ solarus_version = \"1.6.4\", release_date = \"20200401\" }");
            assert_eq!(patch, Medium::new(slug("solarus")).kind_key(11, "2020-04-01").kind_key(14, "1.6.4"));
        }
    }
}
