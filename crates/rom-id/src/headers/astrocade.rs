//! Bally Astrocade: the menu header at $2000 the BIOS lists a cartridge by, the title it points
//! at, and the [`astrocade`](https://docs.1retro.com/specifications/media/astrocade/) medium the
//! title describes.
//!
//! A cartridge the BIOS lists in its menu starts at $2000 with $55, then three little-endian
//! addresses: the menu entry that comes next, the title, and where the game starts. The title is
//! text ended by a NUL, wherever the pointer puts it. A cartridge whose first byte is not $55
//! starts on its own and has no title. A dump starts at $2000.
//!
//! [8bitworkshop's Astrocade presets](https://github.com/sehugg/8bitworkshop/tree/master/presets/astrocade)
//! show the layout.

use super::HeaderReader;

/// The byte that makes a cartridge a menued one.
const SENTINEL: u8 = 0x55;
/// The address a dump's first byte sits at.
const BASE: u16 = 0x2000;
/// The menu header's length.
const LEN: usize = 7;
/// The most bytes of title read before its NUL.
const MAX_TITLE: usize = 64;

/// A menued cartridge's header at $2000.
///
/// Byte 0 is always $55, so it is not kept: [`read`](HeaderReader::read) takes nothing else and
/// [`to_bytes`](HeaderReader::to_bytes) writes it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AstrocadeMenu {
    /// $2001: the next menu entry, the BIOS's own list as a rule.
    pub link: u16,
    /// $2003: where the title is.
    pub title: u16,
    /// $2005: where the game starts.
    pub start: u16,
}

impl HeaderReader for AstrocadeMenu {
    /// Reads the menu header at the start of a cartridge dump. It has to start with $55, and point
    /// at a title in the dump.
    fn read(file: &[u8]) -> Option<Self> {
        let b = file.get(..LEN)?;
        if b[0] != SENTINEL {
            return None;
        }
        let word = |at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
        let menu = AstrocadeMenu { link: word(1), title: word(3), start: word(5) };
        menu.title_offset().filter(|&at| at < file.len()).map(|_| menu)
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = vec![SENTINEL];
        for word in [self.link, self.title, self.start] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes
    }
}

impl AstrocadeMenu {
    /// Where in the dump the title is, or `None` where it points below the cartridge.
    #[must_use]
    pub fn title_offset(&self) -> Option<usize> {
        self.title.checked_sub(BASE).map(usize::from)
    }
}

/// A menued cartridge's title, which the menu header points at.
///
/// ```
/// use rom_id::headers::{HeaderReader, astrocade::AstrocadeTitle};
///
/// let mut rom = vec![0u8; 0x1000];
/// rom[..7].copy_from_slice(&[0x55, 0x18, 0x02, 0x07, 0x20, 0x15, 0x20]);
/// rom[7..21].copy_from_slice(b"SPACE MISSION\0");
/// let title = AstrocadeTitle::read(&rom).unwrap();
/// assert_eq!((title.address, title.text.as_slice()), (0x2007, &b"SPACE MISSION"[..]));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AstrocadeTitle {
    /// Where the title sat, as the menu header gives it. Not part of the title.
    pub address: u16,
    /// The title, without the NUL that ends it.
    pub text: Vec<u8>,
}

impl HeaderReader for AstrocadeTitle {
    /// Reads the title the menu header points at. It has to end with a NUL within 64 bytes.
    fn read(file: &[u8]) -> Option<Self> {
        let menu = AstrocadeMenu::read(file)?;
        let at = menu.title_offset()?;
        let rest = &file[at..];
        let end = rest.iter().take(MAX_TITLE + 1).position(|&byte| byte == 0)?;
        Some(AstrocadeTitle { address: menu.title, text: rest[..end].to_vec() })
    }

    fn offset(&self) -> u64 {
        u64::from(self.address - BASE)
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = self.text.clone();
        bytes.push(0);
        bytes
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::AstrocadeTitle;
    use crate::headers::values::{ascii, slug, unpadded};

    /// The `astrocade` medium a menued cartridge's title describes: `title`, where it is printable
    /// ASCII. An Astrocade cartridge keeps no save, so `save` is empty.
    impl From<&AstrocadeTitle> for Medium {
        fn from(title: &AstrocadeTitle) -> Medium {
            let medium = Medium::new(slug("astrocade")).save(vec![]);
            match ascii(unpadded(&title.text, b" ")) {
                Some(text) => medium.kind_key(8, text),
                None => medium,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A 4 KiB menued cartridge whose title is `title`, at `$2000 + at`.
    pub(crate) fn rom(at: u16, title: &[u8]) -> Vec<u8> {
        let mut rom = vec![0xC9u8; 0x1000];
        rom[0] = SENTINEL;
        rom[1..3].copy_from_slice(&0x0218u16.to_le_bytes());
        rom[3..5].copy_from_slice(&(BASE + at).to_le_bytes());
        rom[5..7].copy_from_slice(&0x2100u16.to_le_bytes());
        let at = usize::from(at);
        rom[at..at + title.len()].copy_from_slice(title);
        rom[at + title.len()] = 0;
        rom
    }

    #[test]
    fn a_menu_header_and_its_title_read() {
        let file = rom(7, b"HELLO, WORLDS!");
        let menu: AstrocadeMenu = read_back(&file);
        assert_eq!(menu, AstrocadeMenu { link: 0x0218, title: 0x2007, start: 0x2100 });
        let title: AstrocadeTitle = read_back(&file);
        assert_eq!((title.address, title.text.as_slice()), (0x2007, &b"HELLO, WORLDS!"[..]));
        // A title elsewhere in the cartridge.
        assert_eq!(read_back::<AstrocadeTitle>(&rom(0x800, b"GORF")).address, 0x2800);
    }

    #[test]
    fn what_is_not_a_menued_cartridge_is_not_read() {
        let mut autostart = rom(7, b"X");
        autostart[0] = 0xC3;
        assert_eq!(AstrocadeMenu::read(&autostart), None, "a cartridge that starts on its own");
        assert_eq!(AstrocadeTitle::read(&autostart), None);
        let mut below = rom(7, b"X");
        below[4] = 0x10;
        assert_eq!(AstrocadeMenu::read(&below), None, "a title in the BIOS");
        let mut past = rom(7, b"X");
        past[4] = 0x30;
        assert_eq!(AstrocadeMenu::read(&past), None, "a title past the dump");
        let unended = rom(7, &[b'A'; 65]);
        assert_eq!(AstrocadeTitle::read(&unended), None, "a title with no NUL in reach");
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<AstrocadeMenu>(500, |noise: &mut Noise| {
            let mut file = noise.bytes(0x1000);
            file[0] = SENTINEL;
            file[4] = 0x20 | (noise.byte() & 0x0F);
            file
        });
        round_trips::<AstrocadeTitle>(500, |noise: &mut Noise| {
            let mut file = noise.bytes(0x1000);
            file[0] = SENTINEL;
            file[4] = 0x20 | (noise.byte() & 0x0F);
            let at = usize::from(u16::from_le_bytes([file[3], file[4]]) - BASE);
            let end = (at + usize::from(noise.byte() % 65)).min(file.len() - 1);
            file[end] = 0;
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::rom;
        use crate::headers::astrocade::AstrocadeTitle;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(file: &[u8]) -> Medium {
            let title: AstrocadeTitle = read_back(file);
            let medium = Medium::from(&title);
            conforms(&medium);
            medium
        }

        #[test]
        fn a_menued_cartridge_gives_the_pages_example() {
            let expected = Medium::new(slug("astrocade")).save(vec![]).kind_key(8, "SPACE MISSION");
            assert_eq!(medium(&rom(7, b"SPACE MISSION")), expected);
        }

        #[test]
        fn a_title_of_no_text_is_left_out() {
            let bare = Medium::new(slug("astrocade")).save(vec![]);
            assert_eq!(medium(&rom(7, b"")), bare);
            assert_eq!(medium(&rom(7, b"\x01\x02")), bare);
        }
    }
}
