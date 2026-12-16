//! iQue Player: a game's content metadata, its CMD, and the
//! [`ique-player`](https://docs.1retro.com/specifications/media/ique-player/) medium it describes.
//!
//! An iQue Player game is an encrypted N64 ROM on the console's card, with a ticket beside it. The
//! ticket opens with the CMD, which is signed and not encrypted. Its first part says which save
//! chips and Controller Paks the console's secure kernel emulates for the game, and holds the
//! game's title and ISBN. Its second part holds the content ID, keys and signature. [`IqueCmd`]
//! reads both, out of a `.cmd` file or a ticket. The game's own N64 header needs the game
//! decrypted, and [`N64Header`] reads it then. [`Sources`] puts the two together.
//!
//! [iquebrew](https://iquebrew.org/index.php?title=CMD) is the reference for every field, all
//! big-endian. Where the title ends and the ISBN starts is
//! [rom-properties'](https://github.com/GerbilSoft/rom-properties/blob/master/src/libromdata/Console/iQuePlayer.cpp)
//! reading, which iquebrew does not give.

use super::HeaderReader;
use super::n64::N64Header;
use super::values::ascii;

/// The CMD's length: the content description to $27FF, then the metadata head to $29AB.
const LEN: usize = 0x29AC;
/// Where the metadata head starts.
const HEAD: usize = 0x2800;
/// Where the content description's variable part starts: the two images, then the title and ISBN.
const DESCRIPTION: usize = 0x48;
/// The three characters every game's content description has at $40.
const CAM: &[u8; 3] = b"CAM";
/// What Dongwu Senlin ends its title with, rather than a $00.
const UTF8_BOM: &[u8; 3] = b"\xEF\xBB\xBF";

/// An iQue Player game's content metadata, the CMD, all $29AC bytes of it.
///
/// $40 to $42 hold `CAM` in every game's CMD, which is what the reader checks, so they are not
/// kept: [`to_bytes`](HeaderReader::to_bytes) writes them back.
///
/// ```
/// use rom_id::headers::{HeaderReader, ique_player::IqueCmd};
///
/// // Super Mario 64's: a 4 Kbit EEPROM, and its content ID.
/// let mut cmd = vec![0u8; 0x29AC];
/// cmd[0x00..0x08].copy_from_slice(&[0x80, 0x7C, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00]);
/// cmd[0x40..0x43].copy_from_slice(b"CAM");
/// cmd[0x2898..0x289C].copy_from_slice(&1_101_104u32.to_be_bytes());
/// let mario = IqueCmd::read(&cmd).unwrap();
/// assert_eq!((mario.eeprom_size, mario.content_id), (0x200, 1_101_104));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IqueCmd {
    /// $00: where in RAM the EEPROM is emulated, or 0 for none.
    pub eeprom_address: u32,
    /// $04: the EEPROM's size, $200 or $800, or 0 for none.
    pub eeprom_size: u32,
    /// $08: where in RAM the flash is emulated, or 0 for none.
    pub flash_address: u32,
    /// $0C: the flash's size, $20000, or 0 for none.
    pub flash_size: u32,
    /// $10: where in RAM the SRAM is emulated, or 0 for none.
    pub sram_address: u32,
    /// $14: the SRAM's size, $8000, or 0 for none.
    pub sram_size: u32,
    /// $18: where in RAM the Controller Pak in each port is emulated, or 0 for none.
    pub controller_pak_addresses: [u32; 4],
    /// $28: a Controller Pak's size, $8000 where the game has one.
    pub controller_pak_size: u32,
    /// $2C: probably libultra's `osRomBase`.
    pub os_rom_base: u32,
    /// $30: probably libultra's `osTvType`.
    pub os_tv_type: u32,
    /// $34: probably libultra's `osMemSize`.
    pub os_mem_size: u32,
    /// $38: unknown, perhaps two more of libultra's boot parameters.
    pub unknown_38: [u8; 8],
    /// $43: perhaps how many `.u0x` files the game keeps.
    pub u0x_files: u8,
    /// $44: the compressed thumbnail's length.
    pub thumb_image_len: u16,
    /// $46: the compressed title image's length.
    pub title_image_len: u16,
    /// $48 to $27FF: the thumbnail, the title image, then the title and the ISBN, and what pads
    /// them: see [`title_text`](IqueCmd::title_text) and [`isbn`](IqueCmd::isbn).
    pub description: Vec<u8>,
    /// $2800: unused.
    pub unused_padding: u32,
    /// $2804: the certificate authority's revocation list version.
    pub ca_crl_version: u32,
    /// $2808: the content protection revocation list version.
    pub cp_crl_version: u32,
    /// $280C: the game's size in bytes.
    pub size: u32,
    /// $2810: flags, bit 0 set for a system app.
    pub desc_flags: u32,
    /// $2814: the IV the title key was encrypted with under the common key.
    pub common_cmd_iv: [u8; 16],
    /// $2824: the SHA-1 of the game, decrypted.
    pub hash: [u8; 20],
    /// $2838: the IV the game was encrypted with.
    pub iv: [u8; 16],
    /// $2848: flags, bit 1 to re-encrypt the game when it first starts.
    pub exec_flags: u32,
    /// $284C: which hardware the game may reach, a bit for each.
    pub hw_access_rights: u32,
    /// $2850: which secure kernel calls the game may make, a bit for each.
    pub secure_kernel_rights: u32,
    /// $2854: the one console the game runs on, or 0 for any.
    pub bbid: u32,
    /// $2858: the certificate that signed the CMD.
    pub issuer: [u8; 64],
    /// $2898: the content ID, seven decimal digits.
    pub content_id: u32,
    /// $289C: the title key, encrypted.
    pub key: [u8; 16],
    /// $28AC: the RSA-2048 signature over the head.
    pub signature: Vec<u8>,
}

impl HeaderReader for IqueCmd {
    /// Reads the CMD at the start of a `.cmd` file or a ticket, whose CMD comes first. It is not
    /// encrypted, so no key is needed. `CAM` has to be at $40, as it is in every game's CMD; a
    /// system app's CMD has no content description, and is not read.
    fn read(file: &[u8]) -> Option<Self> {
        let c = file.get(..LEN)?;
        if &c[0x40..0x43] != CAM {
            return None;
        }
        let word = |at: usize| u32::from_be_bytes([c[at], c[at + 1], c[at + 2], c[at + 3]]);
        Some(IqueCmd {
            eeprom_address: word(0x00),
            eeprom_size: word(0x04),
            flash_address: word(0x08),
            flash_size: word(0x0C),
            sram_address: word(0x10),
            sram_size: word(0x14),
            controller_pak_addresses: [word(0x18), word(0x1C), word(0x20), word(0x24)],
            controller_pak_size: word(0x28),
            os_rom_base: word(0x2C),
            os_tv_type: word(0x30),
            os_mem_size: word(0x34),
            unknown_38: c[0x38..0x40].try_into().ok()?,
            u0x_files: c[0x43],
            thumb_image_len: u16::from_be_bytes([c[0x44], c[0x45]]),
            title_image_len: u16::from_be_bytes([c[0x46], c[0x47]]),
            description: c[DESCRIPTION..HEAD].to_vec(),
            unused_padding: word(HEAD),
            ca_crl_version: word(0x2804),
            cp_crl_version: word(0x2808),
            size: word(0x280C),
            desc_flags: word(0x2810),
            common_cmd_iv: c[0x2814..0x2824].try_into().ok()?,
            hash: c[0x2824..0x2838].try_into().ok()?,
            iv: c[0x2838..0x2848].try_into().ok()?,
            exec_flags: word(0x2848),
            hw_access_rights: word(0x284C),
            secure_kernel_rights: word(0x2850),
            bbid: word(0x2854),
            issuer: c[0x2858..0x2898].try_into().ok()?,
            content_id: word(0x2898),
            key: c[0x289C..0x28AC].try_into().ok()?,
            signature: c[0x28AC..LEN].to_vec(),
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        for word in [
            self.eeprom_address,
            self.eeprom_size,
            self.flash_address,
            self.flash_size,
            self.sram_address,
            self.sram_size,
        ]
        .into_iter()
        .chain(self.controller_pak_addresses)
        .chain([self.controller_pak_size, self.os_rom_base, self.os_tv_type, self.os_mem_size])
        {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        bytes.extend_from_slice(&self.unknown_38);
        bytes.extend_from_slice(CAM);
        bytes.push(self.u0x_files);
        bytes.extend_from_slice(&self.thumb_image_len.to_be_bytes());
        bytes.extend_from_slice(&self.title_image_len.to_be_bytes());
        bytes.extend_from_slice(&self.description);
        for word in
            [self.unused_padding, self.ca_crl_version, self.cp_crl_version, self.size, self.desc_flags]
        {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        bytes.extend_from_slice(&self.common_cmd_iv);
        bytes.extend_from_slice(&self.hash);
        bytes.extend_from_slice(&self.iv);
        for word in [self.exec_flags, self.hw_access_rights, self.secure_kernel_rights, self.bbid] {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        bytes.extend_from_slice(&self.issuer);
        bytes.extend_from_slice(&self.content_id.to_be_bytes());
        bytes.extend_from_slice(&self.key);
        bytes.extend_from_slice(&self.signature);
        bytes
    }
}

impl IqueCmd {
    /// The title's bytes and the ISBN's, after the two images: the title up to a $00, or up to the
    /// UTF-8 byte order mark Dongwu Senlin puts there instead, and the ISBN up to the next $00.
    /// `None` where the images run past the description or nothing ends the title.
    fn title_and_isbn(&self) -> Option<(&[u8], &[u8])> {
        let images = usize::from(self.thumb_image_len) + usize::from(self.title_image_len);
        let text = self.description.get(images..)?;
        let nul = text.iter().position(|&byte| byte == 0);
        let bom = text.windows(UTF8_BOM.len()).position(|window| window == UTF8_BOM);
        let (end, next) = match (nul, bom) {
            (Some(nul), Some(bom)) if bom < nul => (bom, bom + UTF8_BOM.len()),
            (Some(nul), _) => (nul, nul + 1),
            (None, Some(bom)) => (bom, bom + UTF8_BOM.len()),
            (None, None) => return None,
        };
        let rest = &text[next..];
        let isbn = &rest[..rest.iter().position(|&byte| byte == 0).unwrap_or(rest.len())];
        Some((&text[..end], isbn))
    }

    /// The title, where it is printable ASCII. A title in GB2312, as almost every game's is, is
    /// `None` here, with the feature or without it. The medium decodes it whole.
    #[must_use]
    pub fn title_text(&self) -> Option<String> {
        ascii(self.title_and_isbn()?.0)
    }

    /// The ISBN, ASCII, where the CMD gives one.
    #[must_use]
    pub fn isbn(&self) -> Option<String> {
        ascii(self.title_and_isbn()?.1)
    }

    /// The ports, from 1 to 4, the CMD gives a Controller Pak.
    #[must_use]
    pub fn controller_paks(&self) -> Vec<u8> {
        (1..).zip(self.controller_pak_addresses).filter(|&(_, at)| at != 0).map(|(port, _)| port).collect()
    }
}

/// What an iQue Player game's medium is read from: the CMD, and the N64 header at the start of the
/// game, which only a caller that decrypted the game has.
#[derive(Debug, Clone, Copy)]
pub struct Sources<'a> {
    /// The game's content metadata.
    pub cmd: &'a IqueCmd,
    /// The N64 header at the start of the decrypted game.
    pub game: Option<&'a N64Header>,
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::{Medium, Memory, MemoryType};

    use super::{IqueCmd, N64Header, Sources};
    use crate::headers::values::{decoded, slug};

    /// The `ique-player` medium a game's CMD and its N64 header describe, keys 8 to 12 as the page
    /// defines them.
    ///
    /// `title` is GB2312, decoded whole as GBK, which takes it in, up to where the page ends it.
    /// It is left out where its bytes are not well-formed, and `game_code` where the game's header
    /// is not given. `save` lists the chips the CMD asks for,
    /// EEPROM, then flash, then SRAM. It is left out where a size is none the page lists. The
    /// iQue has no cartridge clock, and the page gives `clock` no source.
    impl From<Sources<'_>> for Medium {
        fn from(sources: Sources<'_>) -> Medium {
            let cmd = sources.cmd;
            let mut medium = Medium::new(slug("ique-player"));
            if (1_000_000..=9_999_999).contains(&cmd.content_id) {
                medium = medium.kind_key(8, cmd.content_id);
            }
            if let Some(title) = cmd.title_and_isbn().and_then(|(title, _)| decoded(encoding_rs::GBK, title))
            {
                medium = medium.kind_key(9, title);
            }
            if let Some(isbn) = cmd.isbn() {
                medium = medium.kind_key(10, isbn);
            }
            if let Some(game_code) = sources.game.and_then(N64Header::game_code) {
                medium = medium.kind_key(11, game_code);
            }
            let paks = cmd.controller_paks();
            if !paks.is_empty() {
                medium = medium.kind_key(12, paks);
            }
            medium.save(save(cmd))
        }
    }

    /// The chips the CMD asks for, in its order, or `None` where one's size is not an N64 chip's.
    fn save(cmd: &IqueCmd) -> Option<Vec<Memory>> {
        let mut chips = Vec::new();
        for (memory_type, size, sizes) in [
            (MemoryType::Eeprom, cmd.eeprom_size, &[0x200, 0x800][..]),
            (MemoryType::Flash, cmd.flash_size, &[0x2_0000]),
            (MemoryType::Sram, cmd.sram_size, &[0x8000]),
        ] {
            match size {
                0 => {}
                size if sizes.contains(&size) => chips.push(Memory::new(memory_type, u64::from(size))),
                _ => return None,
            }
        }
        Some(chips)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A CMD asking for these save sizes, with two images of these lengths, then `text`, and this
    /// content ID.
    fn cmd(eeprom: u32, flash: u32, sram: u32, images: (u16, u16), text: &[u8], content_id: u32) -> Vec<u8> {
        let mut cmd = vec![0u8; LEN];
        for (at, size) in [(0x00, eeprom), (0x08, flash), (0x10, sram)] {
            if size > 0 {
                cmd[at..at + 4].copy_from_slice(&0x807C_0000u32.to_be_bytes());
                cmd[at + 4..at + 8].copy_from_slice(&size.to_be_bytes());
            }
        }
        cmd[0x2C..0x38].copy_from_slice(&[0xB0, 0, 0, 0, 0, 0, 0, 1, 0, 0x40, 0, 0]);
        cmd[0x40..0x43].copy_from_slice(CAM);
        cmd[0x44..0x46].copy_from_slice(&images.0.to_be_bytes());
        cmd[0x46..0x48].copy_from_slice(&images.1.to_be_bytes());
        let at = DESCRIPTION + usize::from(images.0) + usize::from(images.1);
        cmd[DESCRIPTION..at].fill(0x78);
        cmd[at..at + text.len()].copy_from_slice(text);
        cmd[0x280C..0x2810].copy_from_slice(&0x0080_0000u32.to_be_bytes());
        cmd[0x2858..0x2868].copy_from_slice(b"Root-CA00000001-");
        cmd[0x2898..0x289C].copy_from_slice(&content_id.to_be_bytes());
        cmd
    }

    #[test]
    fn a_cmd_reads_its_save_chips_title_and_isbn() {
        let bytes = cmd(0x200, 0, 0, (0x400, 0x300), b"MARIO 64\0ISBN 7-900000-00-0\0", 1_101_104);
        let header: IqueCmd = read_back(&bytes);
        assert_eq!((header.eeprom_size, header.flash_size, header.sram_size), (0x200, 0, 0));
        assert_eq!((header.content_id, header.size), (1_101_104, 0x0080_0000));
        assert_eq!(header.title_text().as_deref(), Some("MARIO 64"));
        assert_eq!(header.isbn().as_deref(), Some("ISBN 7-900000-00-0"));
        assert_eq!(header.controller_paks(), []);
    }

    #[test]
    fn a_ticket_starts_with_its_cmd() {
        let mut ticket = cmd(0, 0x2_0000, 0, (0x100, 0x100), b"\0", 1_201_103);
        ticket.extend(vec![0x5A; 0x2B4C - LEN]);
        let header: IqueCmd = read_back(&ticket);
        assert_eq!((header.flash_size, header.to_bytes().len()), (0x2_0000, LEN));
    }

    #[test]
    fn a_gb2312_title_is_kept_and_not_decoded() {
        // A title in GB2312, ended by the byte order mark Dongwu Senlin uses, then its ISBN.
        let text = b"\xC9\xF1\xD3\xCE\xEF\xBB\xBFISBN 7-900000-01-9\0";
        let header: IqueCmd = read_back(&cmd(0, 0x2_0000, 0, (0x200, 0x200), text, 1_501_105));
        assert_eq!(header.title_and_isbn().map(|(title, _)| title), Some(&b"\xC9\xF1\xD3\xCE"[..]));
        assert_eq!((header.title_text(), header.isbn().as_deref()), (None, Some("ISBN 7-900000-01-9")));
    }

    #[test]
    fn controller_paks_are_numbered_by_port() {
        let mut bytes = cmd(0, 0, 0x8000, (0, 0), b"\0", 1_301_101);
        bytes[0x18..0x1C].copy_from_slice(&0x8030_0000u32.to_be_bytes());
        bytes[0x24..0x28].copy_from_slice(&0x8030_8000u32.to_be_bytes());
        bytes[0x28..0x2C].copy_from_slice(&0x8000u32.to_be_bytes());
        assert_eq!(read_back::<IqueCmd>(&bytes).controller_paks(), [1, 4]);
    }

    #[test]
    fn what_is_not_a_games_cmd_is_not_read() {
        let mut bytes = cmd(0x200, 0, 0, (0, 0), b"\0", 1_101_104);
        assert_eq!(IqueCmd::read(&bytes[..LEN - 1]), None, "too short");
        bytes[0x40..0x43].copy_from_slice(b"\0\0\0");
        assert_eq!(IqueCmd::read(&bytes), None, "a system app's CMD, with no content description");
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<IqueCmd>(200, |noise: &mut Noise| {
            let len = if noise.byte() & 1 == 0 { LEN } else { 0x2B4C };
            let mut file = noise.bytes(len);
            file[0x40..0x43].copy_from_slice(CAM);
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::{Medium, Memory, MemoryType};

        use super::cmd;
        use crate::headers::HeaderReader;
        use crate::headers::ique_player::{IqueCmd, Sources};
        use crate::headers::n64::N64Header;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(cmd: &IqueCmd, game: Option<&N64Header>) -> Medium {
            let medium = Medium::from(Sources { cmd, game });
            conforms(&medium);
            medium
        }

        #[test]
        fn super_mario_64_gives_the_pages_example() {
            // No title and no ISBN, as the page's example has.
            let header = read_back(&cmd(0x200, 0, 0, (0x400, 0x300), b"\0\0", 1_101_104));
            let expected = Medium::new(slug("ique-player"))
                .memory(Memory::new(MemoryType::Eeprom, 512))
                .kind_key(8, 1_101_104u64);
            assert_eq!(medium(&header, None), expected);
        }

        #[test]
        fn a_title_in_gb2312_is_decoded_whole() {
            // "中文", built here, ended by a $00, then an ISBN.
            let header =
                read_back(&cmd(0, 0x2_0000, 0, (0x10, 0x10), b"\xD6\xD0\xCE\xC4\0ISBN 7-1\0", 1_101_104));
            let decoded = medium(&header, None);
            assert_eq!(header.title_text(), None, "the accessor reads ASCII alone");
            assert_eq!(decoded.kind_keys.get(&9), Some(&"中文".into()));
            assert_eq!(decoded.kind_keys.get(&10), Some(&"ISBN 7-1".into()));
            // Ended by the byte order mark instead, as Dongwu Senlin's is, and mixed with ASCII.
            let header = read_back(&cmd(0, 0x2_0000, 0, (0, 0), b"N64 \xD6\xD0\xEF\xBB\xBF\0", 1_101_104));
            assert_eq!(medium(&header, None).kind_keys.get(&9), Some(&"N64 中".into()));
            // A lead byte with no trail byte leaves the title out.
            let header = read_back(&cmd(0, 0x2_0000, 0, (0, 0), b"\xD6\xD0\xCE\0", 1_101_104));
            assert_eq!(medium(&header, None).kind_keys.get(&9), None);
        }

        #[test]
        fn the_decrypted_games_header_gives_the_game_code() {
            let header = read_back(&cmd(0x800, 0, 0x8000, (0x10, 0x10), b"GAME\0ISBN 7-1\0", 1_101_104));
            let mut game = vec![0u8; 0x40];
            game[..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
            game[0x3B..0x3F].copy_from_slice(b"NSMC");
            let game = N64Header::read(&game).unwrap();
            let expected = Medium::new(slug("ique-player"))
                .memory(Memory::new(MemoryType::Eeprom, 2048))
                .memory(Memory::new(MemoryType::Sram, 32_768))
                .kind_key(8, 1_101_104u64)
                .kind_key(9, "GAME")
                .kind_key(10, "ISBN 7-1")
                .kind_key(11, "NSMC");
            assert_eq!(medium(&header, Some(&game)), expected);
        }

        #[test]
        fn controller_paks_and_no_chips_give_an_empty_save() {
            let mut bytes = cmd(0, 0, 0, (0, 0), b"\0", 1_301_101);
            bytes[0x1C..0x20].copy_from_slice(&0x8030_0000u32.to_be_bytes());
            let paks = medium(&read_back(&bytes), None);
            assert_eq!((paks.save, paks.kind_keys.get(&12)), (Some(vec![]), Some(&vec![2u64].into())));
        }

        #[test]
        fn a_size_no_n64_chip_has_says_nothing_of_the_save() {
            let odd = medium(&read_back(&cmd(0x400, 0, 0, (0, 0), b"\0", 99)), None);
            assert_eq!(odd.save, None);
            assert_eq!(odd.kind_keys.get(&8), None, "a content ID of fewer than seven digits");
        }
    }
}
