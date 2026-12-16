//! Just enough XML 1.0 for the files the headers read, and no more: a MAME RPK's `layout.xml`
//! ([`ti99::RpkLayout`](super::ti99::RpkLayout)) and a Wii U title's `meta.xml`
//! ([`wii_u::WiiUMeta`](super::wii_u::WiiUMeta)). The crate has no XML library, so this reads a
//! document's elements, their attributes and their text, and refuses whatever else XML allows.
//!
//! It takes:
//!
//! - UTF-8 text, with a byte order mark or none, then an XML declaration or none.
//! - Whitespace and comments around the root element. A comment may not hold `--`.
//! - Elements whose names are an ASCII letter, `_` or `:`, then ASCII letters, digits, `_`, `:`,
//!   `-` and `.`, with each attribute given once, its value quoted, and whitespace between them.
//! - In each element, either elements, with whitespace and comments between them, or text alone.
//! - In text and in attribute values, the five named entities and references to characters by
//!   number, and line ends, which become `\n`.
//!
//! It refuses a DOCTYPE, CDATA, a processing instruction other than the declaration at the start,
//! an entity the document defines, a reference to $00, text beside an element or a comment in one
//! element, an element nested more than [`DEPTH`] deep, and anything after the root but
//! whitespace and comments. A caller checks the rest itself: which element is the root, and how
//! deep its own file nests.

/// How deep elements may nest, the root counted as 1. A `layout.xml` nests four deep and a
/// `meta.xml` two, and the limit keeps a hostile file from building a tree too deep to drop.
pub(crate) const DEPTH: usize = 32;

/// An element: its name, its attributes in the file's order, and what it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Element {
    pub(crate) name: String,
    pub(crate) attributes: Vec<(String, String)>,
    pub(crate) content: Content,
}

/// What an element holds, which is elements or text, never both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Content {
    /// Elements, in the file's order, with whitespace and comments between them, and at least one
    /// of either: an element holding a comment alone holds no elements.
    Elements(Vec<Element>),
    /// Text with a character in it that is not whitespace as written, or a reference: its
    /// characters, decoded.
    Text(String),
    /// Whitespace as written, or nothing, as `<a/>` and `<a></a>` hold: its characters, line ends
    /// made `\n`.
    Space(String),
}

impl Element {
    /// The value of the attribute named `name`.
    pub(crate) fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }

    /// The elements the element holds, none where it holds text.
    pub(crate) fn children(&self) -> &[Element] {
        match &self.content {
            Content::Elements(children) => children,
            Content::Text(_) | Content::Space(_) => &[],
        }
    }

    /// The first element named `name` that the element holds.
    pub(crate) fn child(&self, name: &str) -> Option<&Element> {
        self.children().iter().find(|child| child.name == name)
    }
}

/// The root element of `text`, or `None` where `text` is not a document this reads.
pub(crate) fn parse(text: &str) -> Option<Element> {
    let mut xml = Reader { text, at: 0 };
    xml.skip("\u{FEFF}");
    if xml.rest().starts_with("<?xml") && xml.rest()[5..].starts_with(is_space) {
        xml.at += xml.rest().find("?>")? + 2;
    }
    xml.misc()?;
    let root = xml.element()?;
    xml.misc()?;
    xml.rest().is_empty().then_some(root)
}

/// XML's whitespace: a space, a tab, a carriage return or a line feed.
fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

/// An element whose end tag is still to come.
struct Open {
    name: String,
    attributes: Vec<(String, String)>,
    children: Vec<Element>,
    /// Its text so far, decoded.
    text: String,
    /// Whether its text so far is whitespace as written.
    blank: bool,
    /// Whether it has held an element or a comment.
    markup: bool,
}

impl Open {
    /// The element, once its end tag is read. `None` where it holds text beside an element or a
    /// comment.
    fn close(self) -> Option<Element> {
        let content = match (self.markup, self.blank) {
            (true, true) => Content::Elements(self.children),
            (true, false) => return None,
            (false, true) => Content::Space(self.text),
            (false, false) => Content::Text(self.text),
        };
        Some(Element { name: self.name, attributes: self.attributes, content })
    }
}

/// A reader of a document's text from `at`.
struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl Reader<'_> {
    fn rest(&self) -> &str {
        &self.text[self.at..]
    }

    /// Takes `prefix` where it is next.
    fn skip(&mut self, prefix: &str) -> bool {
        let here = self.rest().starts_with(prefix);
        if here {
            self.at += prefix.len();
        }
        here
    }

    /// Takes any whitespace next, and says whether there was some.
    fn whitespace(&mut self) -> bool {
        let rest = self.rest();
        let len = rest.len() - rest.trim_start_matches(is_space).len();
        self.at += len;
        len > 0
    }

    /// Whitespace and comments.
    fn misc(&mut self) -> Option<()> {
        loop {
            self.whitespace();
            if !self.rest().starts_with("<!--") {
                return Some(());
            }
            self.comment()?;
        }
    }

    /// A comment, from its `<!--`. `None` for one with no end, or with `--` inside it.
    fn comment(&mut self) -> Option<()> {
        self.skip("<!--").then_some(())?;
        let end = self.rest().find("--")?;
        if !self.rest()[end..].starts_with("-->") {
            return None;
        }
        self.at += end + 3;
        Some(())
    }

    /// A name: an ASCII letter, `_` or `:`, then ASCII letters, digits, `_`, `:`, `-` and `.`.
    fn name(&mut self) -> Option<String> {
        let rest = self.rest();
        if !rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == ':') {
            return None;
        }
        let len = rest.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '-' | '.')))?;
        let name = rest[..len].to_owned();
        self.at += len;
        Some(name)
    }

    /// A start tag, from its `<`: the element it opens, and whether the tag closes it too.
    fn start_tag(&mut self) -> Option<(Open, bool)> {
        if !self.skip("<") {
            return None;
        }
        let name = self.name()?;
        let mut attributes: Vec<(String, String)> = Vec::new();
        loop {
            let spaced = self.whitespace();
            let empty = self.skip("/>");
            if empty || self.skip(">") {
                let open = Open {
                    name,
                    attributes,
                    children: Vec::new(),
                    text: String::new(),
                    blank: true,
                    markup: false,
                };
                return Some((open, empty));
            }
            if !spaced {
                return None;
            }
            let key = self.name()?;
            self.whitespace();
            if !self.skip("=") || attributes.iter().any(|(other, _)| *other == key) {
                return None;
            }
            self.whitespace();
            let quote = self.rest().chars().next().filter(|&c| c == '"' || c == '\'')?;
            self.at += 1;
            let len = self.rest().find(quote)?;
            let value = decode(&self.rest()[..len])?;
            self.at += len + 1;
            attributes.push((key, value));
        }
    }

    /// An end tag after its `</`, which has to close `name`.
    fn end_tag(&mut self, name: &str) -> Option<()> {
        if !self.skip(name) {
            return None;
        }
        self.whitespace();
        self.skip(">").then_some(())
    }

    /// An element, from its start tag to its end tag, and every element inside it. It keeps a
    /// stack of the elements still open rather than calling itself, so no file is deep enough to
    /// exhaust the stack while it is read.
    fn element(&mut self) -> Option<Element> {
        let (root, empty) = self.start_tag()?;
        if empty {
            return root.close();
        }
        let mut open = vec![root];
        loop {
            let len = self.rest().find('<')?;
            let raw = &self.rest()[..len];
            let current = open.last_mut()?;
            current.blank &= raw.chars().all(is_space);
            current.text.push_str(&decode(raw)?);
            self.at += len;
            if self.rest().starts_with("<!--") {
                self.comment()?;
                open.last_mut()?.markup = true;
            } else if self.skip("</") {
                let element = open.pop()?;
                self.end_tag(&element.name)?;
                let element = element.close()?;
                match open.last_mut() {
                    Some(parent) => {
                        parent.children.push(element);
                        parent.markup = true;
                    }
                    None => return Some(element),
                }
            } else {
                if open.len() >= DEPTH {
                    return None;
                }
                let (child, empty) = self.start_tag()?;
                let parent = open.last_mut()?;
                parent.markup = true;
                if empty {
                    parent.children.push(child.close()?);
                } else {
                    open.push(child);
                }
            }
        }
    }
}

/// Text as XML reads it: `&lt;`, `&gt;`, `&amp;`, `&quot;`, `&apos;` and references to characters
/// by number decoded, and `\r\n` and `\r` made `\n`. `None` for a `<`, an `&` that starts no such
/// reference, or a reference to $00 or to no character at all.
fn decode(raw: &str) -> Option<String> {
    if raw.contains('<') {
        return None;
    }
    let mut text = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        text.push_str(&rest[..amp]);
        let end = rest[amp..].find(';')? + amp;
        let decoded = match &rest[amp + 1..end] {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "quot" => '"',
            "apos" => '\'',
            reference => {
                let number = reference.strip_prefix('#')?;
                let code = match number.strip_prefix('x') {
                    Some(hex) if !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()) => {
                        u32::from_str_radix(hex, 16).ok()?
                    }
                    None if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) => {
                        number.parse().ok()?
                    }
                    _ => return None,
                };
                char::from_u32(code).filter(|&c| c != '\0')?
            }
        };
        text.push(decoded);
        rest = &rest[end + 1..];
    }
    text.push_str(rest);
    Some(text.replace("\r\n", "\n").replace('\r', "\n"))
}

#[cfg(test)]
mod tests {
    use super::{Content, DEPTH, parse};

    #[test]
    fn elements_nest_and_attributes_and_text_decode() {
        let root = parse(
            "\u{FEFF}<?xml version='1.0'?><!-- a comment --><a x='1 &amp; 2' y=\"&#x41;&#66;\">\n  <b/><!-- - -->\n  <c >x &lt; y\r\nz</c ></a>\n",
        )
        .unwrap();
        assert_eq!(root.name, "a");
        assert_eq!((root.attribute("x"), root.attribute("y")), (Some("1 & 2"), Some("AB")));
        let names: Vec<&str> = root.children().iter().map(|child| child.name.as_str()).collect();
        assert_eq!(names, ["b", "c"]);
        assert_eq!(root.child("b").unwrap().content, Content::Space(String::new()));
        assert_eq!(root.child("c").unwrap().content, Content::Text("x < y\nz".into()));
    }

    #[test]
    fn whitespace_a_reference_and_a_comment_are_told_apart() {
        let content = |xml: &str| parse(xml).unwrap().content;
        assert_eq!(content("<a> \r\n</a>"), Content::Space(" \n".into()));
        assert_eq!(content("<a>&#32;</a>"), Content::Text(" ".into()));
        assert_eq!(content("<a> <!-- c --> </a>"), Content::Elements(vec![]));
    }

    #[test]
    fn what_xml_allows_and_this_does_not_read_is_refused() {
        for bad in [
            "",
            "<a>",
            "<a><b></a></b>",
            "<a/><b/>",
            "text<a/>",
            "<a/>text",
            " <?xml version='1.0'?><a/>",
            "<a><?pi?></a>",
            "<!DOCTYPE a><a/>",
            "<a><![CDATA[x]]></a>",
            "<a>x<b/></a>",
            "<a><b/>x</a>",
            "<a>x<!-- c --></a>",
            "<a x=1/>",
            "<a x='1'y='2'/>",
            "<a x='1' x='2'/>",
            "<a x='<'/>",
            "<a>&nbsp;</a>",
            "<a>&#0;</a>",
            "<a>&#x+41;</a>",
            "<a><!-- a -- b --></a>",
            "<1a/>",
            "<a/>\0",
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn nesting_stops_at_the_depth() {
        let nested = |depth: usize| format!("{}{}", "<a>".repeat(depth), "</a>".repeat(depth));
        assert!(parse(&nested(DEPTH)).is_some());
        assert_eq!(parse(&nested(DEPTH + 1)), None);
        assert_eq!(parse(&format!("{}<a/>{}", "<a>".repeat(DEPTH), "</a>".repeat(DEPTH))), None);
        // Deep enough to exhaust the stack, were it read or dropped by recursion.
        assert_eq!(parse(&nested(1_000_000)), None);
    }
}
