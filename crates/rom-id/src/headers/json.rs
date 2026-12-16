//! JSON as RFC 8259 writes it, and nothing looser, for the files the headers read: a PS5 disc's
//! `bd/param.json` ([`ps5::Ps5Param`](super::ps5::Ps5Param)) and an Arduboy package's `info.json`
//! ([`arduboy::ArduboyInfo`](super::arduboy::ArduboyInfo)). The crate has no JSON library, so
//! this is a small parser of its own.
//!
//! It refuses whatever RFC 8259 does not allow: a byte order mark, a comma after the last member,
//! a number with a leading zero, a control character in a string, a `\u` escape of half a
//! surrogate pair, bytes that are not UTF-8. It also refuses a name given twice in one object, and
//! arrays and objects nested more than [`DEPTH`] deep.

/// How deep arrays and objects may nest, the outermost counted as 1. `bd/param.json` nests three
/// deep and `info.json` two, and the limit keeps a hostile file from exhausting the stack.
pub(crate) const DEPTH: usize = 32;

/// A JSON value, as RFC 8259 defines one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Json {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A number, as the file spells it, since JSON does not say how large or how precise one is.
    Number(String),
    /// A string, its escapes decoded.
    String(String),
    /// An array.
    Array(Vec<Json>),
    /// An object, its members in the file's order. No name is given twice.
    Object(Vec<(String, Json)>),
}

impl Json {
    /// The text of a string.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        if let Json::String(text) = self { Some(text) } else { None }
    }

    /// A number that is a whole one, with no sign, fraction or exponent, and fits 64 bits.
    #[must_use]
    pub fn as_u64(&self) -> Option<u64> {
        let Json::Number(number) = self else { return None };
        number.bytes().all(|byte| byte.is_ascii_digit()).then(|| number.parse().ok()).flatten()
    }

    /// The member of an object named `name`.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Json> {
        let Json::Object(members) = self else { return None };
        member(members, name)
    }
}

/// The member of `members` named `name`.
pub(crate) fn member<'a>(members: &'a [(String, Json)], name: &str) -> Option<&'a Json> {
    members.iter().find(|(key, _)| key == name).map(|(_, value)| value)
}

/// A document that is one value, with nothing but whitespace around it.
pub(crate) fn parse(bytes: &[u8]) -> Option<Json> {
    let (value, end) = parse_prefix(bytes)?;
    let mut parser = Parser { bytes, at: end };
    parser.whitespace();
    (parser.at == bytes.len()).then_some(value)
}

/// The value at the start of `bytes`, after any whitespace, and where it ends: the caller says
/// what may follow it.
pub(crate) fn parse_prefix(bytes: &[u8]) -> Option<(Json, usize)> {
    let mut parser = Parser { bytes, at: 0 };
    let value = parser.value(0)?;
    Some((value, parser.at))
}

/// A JSON parser over bytes, which reads one value at a time from `at`.
struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.at += 1;
        Some(byte)
    }

    /// Takes `byte` where it is next, after any whitespace.
    fn eat(&mut self, byte: u8) -> bool {
        self.whitespace();
        let here = self.peek() == Some(byte);
        if here {
            self.at += 1;
        }
        here
    }

    /// Skips the four bytes RFC 8259 counts as whitespace.
    fn whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    /// Takes `word` where it is next.
    fn word(&mut self, word: &[u8]) -> Option<()> {
        let end = self.at.checked_add(word.len())?;
        (self.bytes.get(self.at..end)? == word).then(|| self.at = end)
    }

    /// A value, after any whitespace, inside `depth` arrays and objects.
    fn value(&mut self, depth: usize) -> Option<Json> {
        self.whitespace();
        Some(match self.peek()? {
            b'{' if depth < DEPTH => {
                self.at += 1;
                let mut members: Vec<(String, Json)> = Vec::new();
                if !self.eat(b'}') {
                    loop {
                        self.whitespace();
                        let name = self.string()?;
                        if !self.eat(b':') || members.iter().any(|(key, _)| *key == name) {
                            return None;
                        }
                        members.push((name, self.value(depth + 1)?));
                        if self.eat(b'}') {
                            break;
                        }
                        if !self.eat(b',') {
                            return None;
                        }
                    }
                }
                Json::Object(members)
            }
            b'[' if depth < DEPTH => {
                self.at += 1;
                let mut items = Vec::new();
                if !self.eat(b']') {
                    loop {
                        items.push(self.value(depth + 1)?);
                        if self.eat(b']') {
                            break;
                        }
                        if !self.eat(b',') {
                            return None;
                        }
                    }
                }
                Json::Array(items)
            }
            b'"' => Json::String(self.string()?),
            b't' => self.word(b"true").map(|()| Json::Bool(true))?,
            b'f' => self.word(b"false").map(|()| Json::Bool(false))?,
            b'n' => self.word(b"null").map(|()| Json::Null)?,
            b'-' | b'0'..=b'9' => Json::Number(self.number()?),
            _ => return None,
        })
    }

    /// A string, from its opening quote. Its bytes have to be UTF-8, with no control character
    /// left unescaped, and a `\u` escape of a surrogate has to be one of a pair.
    fn string(&mut self) -> Option<String> {
        if self.next()? != b'"' {
            return None;
        }
        let mut text = Vec::new();
        loop {
            match self.next()? {
                b'"' => break,
                b'\\' => {
                    let decoded = match self.next()? {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{C}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => self.unicode_escape()?,
                        _ => return None,
                    };
                    text.extend_from_slice(decoded.encode_utf8(&mut [0; 4]).as_bytes());
                }
                0x00..=0x1F => return None,
                byte => text.push(byte),
            }
        }
        String::from_utf8(text).ok()
    }

    /// The character a `\u` escape gives, after the `u`, and after the second escape where the
    /// first is a high surrogate. A low surrogate on its own is no character.
    fn unicode_escape(&mut self) -> Option<char> {
        let high = self.hex4()?;
        match high {
            0xD800..=0xDBFF => {
                self.word(b"\\u")?;
                let low = self.hex4()?;
                if !(0xDC00..=0xDFFF).contains(&low) {
                    return None;
                }
                char::from_u32(0x1_0000 + ((high - 0xD800) << 10) + (low - 0xDC00))
            }
            _ => char::from_u32(high),
        }
    }

    /// Four hexadecimal digits.
    fn hex4(&mut self) -> Option<u32> {
        let digits = self.bytes.get(self.at..self.at.checked_add(4)?)?;
        self.at += 4;
        digits.iter().try_fold(0, |value, &digit| Some(value << 4 | char::from(digit).to_digit(16)?))
    }

    /// A number as RFC 8259 spells one: a minus sign or none, an integer with no leading zero, a
    /// fraction or none, and an exponent or none.
    fn number(&mut self) -> Option<String> {
        let start = self.at;
        let digits = |parser: &mut Self| {
            let from = parser.at;
            while parser.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                parser.at += 1;
            }
            parser.at > from
        };
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        if self.peek() == Some(b'0') {
            self.at += 1;
        } else if !digits(self) {
            return None;
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            if !digits(self) {
                return None;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if !digits(self) {
                return None;
            }
        }
        String::from_utf8(self.bytes[start..self.at].to_vec()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::{DEPTH, Json, parse, parse_prefix};

    #[test]
    fn values_and_escapes_read_as_rfc_8259_writes_them() {
        let value =
            parse(br#" {"a": [1, -0.5e+3, true, false, null], "s": "Caf\u00e9 \ud83c\udfae \"x\"\/"} "#)
                .unwrap();
        let a = value.get("a").unwrap();
        assert_eq!(
            a,
            &Json::Array(vec![
                Json::Number("1".into()),
                Json::Number("-0.5e+3".into()),
                Json::Bool(true),
                Json::Bool(false),
                Json::Null
            ])
        );
        assert_eq!(value.get("s").and_then(Json::as_str), Some("Caf\u{e9} \u{1F3AE} \"x\"/"));
        assert_eq!(
            (Json::Number("42".into()).as_u64(), Json::Number("-1".into()).as_u64()),
            (Some(42), None)
        );
    }

    #[test]
    fn a_prefix_ends_where_its_value_does() {
        assert_eq!(parse_prefix(b"  {} \0\0"), Some((Json::Object(vec![]), 4)));
        assert_eq!(parse(b"{} \0"), None, "a whole document has nothing after it but whitespace");
    }

    #[test]
    fn what_rfc_8259_does_not_allow_is_refused() {
        for bad in [
            &b""[..],
            b"{,}",
            b"{\"a\": 1,}",
            b"[1,]",
            b"{\"a\": 1, \"a\": 2}",
            b"[01]",
            b"[1.]",
            b"[.5]",
            b"[1e]",
            b"[+1]",
            b"[\"tab\there\"]",
            b"[\"\\ud800\"]",
            b"[\"\\udc00\"]",
            b"[\"\\u00g0\"]",
            b"[\"\\x41\"]",
            b"[\"\xFF\"]",
            b"\xEF\xBB\xBF{}",
            b"{\"a\" 1}",
            b"[tru]",
            b"[] []",
        ] {
            assert_eq!(parse(bad), None, "{}", String::from_utf8_lossy(bad));
        }
    }

    #[test]
    fn nesting_stops_at_the_depth() {
        let nested = |depth: usize| format!("{}{}", "[".repeat(depth), "]".repeat(depth));
        assert!(parse(nested(DEPTH).as_bytes()).is_some());
        assert_eq!(parse(nested(DEPTH + 1).as_bytes()), None);
    }
}
