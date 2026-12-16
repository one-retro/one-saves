//! PICO-8: a cartridge, its title and author comments and the ids it saves under, and the
//! [`pico-8`](https://docs.1retro.com/specifications/media/pico-8/) medium it describes.
//!
//! A PICO-8 cartridge has no header. By convention the first two lines of its code are comments
//! that give its title and author, which PICO-8 draws on the cartridge's label. Its saves are kept
//! under the id its code passes to `cartdata()`. So the "header" here is the cartridge itself: its
//! bytes are kept as they were, and [`crate::pico8`] finds the ids in them.
//!
//! This reads a `.p8`, PICO-8's text cartridge, and a `.p8c`, a program the P8 core for the
//! MiSTer compiled, which keeps no source and so no comments, only the ids. A cartridge in a
//! picture, `.p8.png`, is read with the `pico8-png` feature for its ids alone: the code it keeps
//! compressed is decoded by [`crate::pico8`] for its own use, and gives no comments here.
//!
//! The [PICO-8 manual](https://www.lexaloffle.com/dl/docs/pico-8_manual.html) describes the
//! `.p8` format, the label's comments and `cartdata()`.

#![cfg(feature = "pico8")]

use super::HeaderReader;
use crate::pico8;

/// What a `.p8` file opens with.
const P8_MAGIC: &[u8] = b"pico-8 cartridge";

/// A PICO-8 cartridge: its bytes as they were, and what its code says about its saves.
///
/// ```
/// use rom_id::headers::{HeaderReader, pico8::Pico8Cart};
///
/// let p8 = b"pico-8 cartridge // http://www.pico-8.com\nversion 41\n__lua__\n-- example game\n-- by a. developer\ncartdata(\"example_highscores\")\n";
/// let cart = Pico8Cart::read(p8).unwrap();
/// assert_eq!((cart.title().as_deref(), cart.author().as_deref()), (Some("example game"), Some("by a. developer")));
/// assert_eq!(cart.saves.ids, ["example_highscores"]);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pico8Cart {
    /// The file, every byte as it was read.
    pub file: Vec<u8>,
    /// The ids the code passes to `cartdata()` and the carts it names to `load()`, as
    /// [`crate::pico8::read`] finds them.
    pub saves: pico8::Cart,
}

impl HeaderReader for Pico8Cart {
    /// Reads a `.p8`, a `.p8c`, or with the `pico8-png` feature a `.p8.png`. The bytes say which
    /// it is, as [`crate::pico8::read`] tells them apart.
    fn read(file: &[u8]) -> Option<Self> {
        let saves = pico8::read(file).ok()?;
        Some(Pico8Cart { file: file.to_vec(), saves })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        self.file.clone()
    }
}

impl Pico8Cart {
    /// Whether the cartridge is a `.p8`, whose code is text in the file.
    #[must_use]
    pub fn is_text(&self) -> bool {
        self.file.starts_with(P8_MAGIC)
    }

    /// The first line of the code, where it is a `--` comment: the text after the `--`, without
    /// the spaces around it. `None` for a `.p8c` or a `.p8.png`, whose comments this does not
    /// read, and where the line is no comment, or an empty one, or not UTF-8.
    #[must_use]
    pub fn title(&self) -> Option<String> {
        self.comment_line(0)
    }

    /// The second line of the code, read as [`title`](Self::title) reads the first, and only
    /// where the first gives a title: a cartridge that follows the convention.
    #[must_use]
    pub fn author(&self) -> Option<String> {
        self.title().and(self.comment_line(1))
    }

    /// The id the code passes to `cartdata()`, where it passes exactly one and it is one the
    /// page allows: 1 to 64 of `a`-`z`, `0`-`9`, `_` and `-`, which are the ids PICO-8 saves
    /// under, as [`pico8::is_cartdata_id`] checks them.
    #[must_use]
    pub fn cartdata(&self) -> Option<&str> {
        let [id] = self.saves.ids.as_slice() else { return None };
        pico8::is_cartdata_id(id).then_some(id.as_str())
    }

    /// Line `index` of a `.p8`'s code, as a comment's text.
    fn comment_line(&self, index: usize) -> Option<String> {
        if !self.is_text() {
            return None;
        }
        let code = lua_section(&self.file);
        let line = code.split(|&byte| byte == b'\n').nth(index)?;
        let text = std::str::from_utf8(line.strip_prefix(b"--")?).ok()?.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }
}

/// A `.p8`'s code: every line between `__lua__` and the next section, as `crate::pico8` reads it.
fn lua_section(cart: &[u8]) -> Vec<u8> {
    let mut out: Vec<&[u8]> = Vec::new();
    let mut inside = false;
    for line in cart.split(|&byte| byte == b'\n') {
        let tag = line.trim_ascii();
        if tag.len() > 4 && tag.starts_with(b"__") && tag.ends_with(b"__") {
            inside = tag == b"__lua__";
            continue;
        }
        if inside {
            out.push(line.strip_suffix(b"\r").unwrap_or(line));
        }
    }
    out.join(&b'\n')
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::Pico8Cart;
    use crate::headers::values::slug;

    /// The `pico-8` medium a cartridge describes: its title and author where its first two lines
    /// follow the convention, and its `cartdata()` id where the code passes exactly one the page
    /// allows. A cartridge that asks for several ids, or for one only its running code computes,
    /// leaves the key out.
    impl From<&Pico8Cart> for Medium {
        fn from(cart: &Pico8Cart) -> Medium {
            let mut medium = Medium::new(slug("pico-8"));
            if let Some(title) = cart.title() {
                medium = medium.kind_key(8, title);
            }
            if let Some(author) = cart.author() {
                medium = medium.kind_key(9, author);
            }
            if let Some(id) = cart.cartdata() {
                medium = medium.kind_key(10, id);
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A `.p8` with `code` as its Lua.
    fn p8(code: &str) -> Vec<u8> {
        format!(
            "pico-8 cartridge // http://www.pico-8.com\r\nversion 41\r\n__lua__\r\n{code}\r\n__gfx__\r\n0000\r\n__label__\r\n0000\r\n"
        )
        .into_bytes()
    }

    /// The page's example.
    const EXAMPLE: &str =
        "-- example game\n-- by a. developer\ncartdata(\"example_highscores\")\nfunction _draw() cls() end";

    #[test]
    fn a_p8_gives_its_comments_and_its_id() {
        let cart: Pico8Cart = read_back(&p8(EXAMPLE));
        assert_eq!(
            (cart.title().as_deref(), cart.author().as_deref()),
            (Some("example game"), Some("by a. developer"))
        );
        assert_eq!(cart.cartdata(), Some("example_highscores"));
    }

    #[test]
    fn a_cartridge_off_the_convention_gives_no_title_or_author() {
        let cart: Pico8Cart = read_back(&p8("x = 1\n-- by nobody"));
        assert_eq!((cart.title(), cart.author()), (None, None));
        let cart: Pico8Cart = read_back(&p8("-- a title alone\nx = 1"));
        assert_eq!((cart.title().as_deref(), cart.author()), (Some("a title alone"), None));
        let cart: Pico8Cart = read_back(&p8("--\n-- by nobody"));
        assert_eq!((cart.title(), cart.author()), (None, None), "an empty comment is no title");
    }

    #[test]
    fn only_one_id_the_page_allows_is_the_cartdata() {
        assert_eq!(read_back::<Pico8Cart>(&p8("cartdata(\"a\") cartdata(\"b\")")).cartdata(), None);
        assert_eq!(read_back::<Pico8Cart>(&p8("cartdata(\"with-dash\")")).cartdata(), Some("with-dash"));
        assert_eq!(read_back::<Pico8Cart>(&p8("cartdata(\"With_Caps\")")).cartdata(), None);
        assert_eq!(
            read_back::<Pico8Cart>(&p8(&format!("cartdata(\"{}\")", "a".repeat(65)))).cartdata(),
            None
        );
        assert_eq!(read_back::<Pico8Cart>(&p8("cartdata(stat(6))")).cartdata(), None);
    }

    #[test]
    fn what_is_not_a_cartridge_is_not_read() {
        assert_eq!(Pico8Cart::read(b"-- example game\ncartdata(\"x\")\n"), None, "Lua alone");
        assert_eq!(Pico8Cart::read(b"PICO-8 CARTRIDGE"), None, "the wrong case");
    }

    #[test]
    fn any_cartridge_read_gives_its_bytes_back() {
        round_trips::<Pico8Cart>(300, |noise: &mut Noise| {
            let len = usize::from(noise.byte());
            let code: String = (0..len).map(|_| char::from(b' ' + noise.byte() % 95)).collect();
            p8(&code)
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{EXAMPLE, p8};
        use crate::headers::pico8::Pico8Cart;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(file: &[u8]) -> Medium {
            let medium = Medium::from(&read_back::<Pico8Cart>(file));
            conforms(&medium);
            medium
        }

        #[test]
        fn the_pages_example() {
            let expected = Medium::new(slug("pico-8"))
                .kind_key(8, "example game")
                .kind_key(9, "by a. developer")
                .kind_key(10, "example_highscores");
            assert_eq!(medium(&p8(EXAMPLE)), expected);
        }

        #[test]
        fn a_hyphenated_id_is_one_the_schema_takes() {
            let medium = medium(&p8("-- dash game\ncartdata(\"my-game_v2\")"));
            assert_eq!(medium.kind_keys.get(&10), Some(&"my-game_v2".into()));
        }

        #[test]
        fn a_cartridge_with_nothing_to_say_gives_the_kind_alone() {
            assert_eq!(medium(&p8("function _draw() cls() end")), Medium::new(slug("pico-8")));
        }
    }
}
