//! Adventure Game Studio: the start of a game's main data, and the
//! [`ags`](https://docs.1retro.com/specifications/media/ags/) medium it describes.
//!
//! An AGS game keeps its settings in its main data file, `game28.dta`, or `ac2game.dta` before
//! AGS 3.0. The file opens with the signature `Adventure Creator Game File v2`. Then come the data
//! format's version, the AGS version that built the game, and the game's base settings. The base
//! settings were once a C struct written out whole, so they hold its padding. A game of AGS 3.0
//! and later follows them with its GUID and where it keeps its saves. Everything is little-endian.
//!
//! The data file is seldom on its own. The editor packs it with the game's other files into a
//! CLIB library, and appends that to the engine's Windows executable or writes it as a `.ags`
//! file. A library stores its files as they are, so the main data sits in it whole, signature
//! first. This finds it by that signature, not by the library's index: the index hides its file
//! names with a scheme this crate does not carry.
//!
//! The engine's `main_game_file.cpp` and `gamesetupstructbase.cpp`, of AGS 3.6, are the reference
//! for the layout, and `multifilelib.cpp` for the library's trailer.

use super::HeaderReader;
use super::values::ascii;

/// What the main data opens with.
const SIGNATURE: &[u8; 30] = b"Adventure Creator Game File v2";
/// What a library appended to an executable ends with.
const CLIB_TAIL: &[u8; 12] = b"CLIB\x01\x02\x03\x04SIGE";
/// The first data version the engine reads, AGS 2.50's.
const VERSION_250: i32 = 18;
/// The data version from which the AGS version that built a game follows the signature.
const VERSION_230: i32 = 12;
/// The last data version of AGS 2.x, after which the GUID and the save settings follow.
const VERSION_272: i32 = 32;
/// The data version from which a game of a custom resolution gives its size.
const VERSION_330: i32 = 43;
/// The data version from which a list of capabilities follows the AGS version.
const VERSION_341: i32 = 48;
/// The last data version of the numbering AGS used before 3.6.
const VERSION_350: i32 = 50;
/// The first data version of AGS 3.6, numbered after the AGS version.
const VERSION_360: i32 = 3_060_000;
/// The data version from which a name longer than its field is kept whole in an extension.
const VERSION_361: i32 = 3_060_100;
/// AGS 4's first data version, whose settings are laid out differently.
const VERSION_400: i32 = 4_000_000;
/// The option that says how the game's text is encoded: 65001 for UTF-8.
const OPT_GAMETEXTENCODING: usize = 49;
/// The option that letterboxes a game of a legacy resolution.
const OPT_LETTERBOX: usize = 13;
/// The resolution type of a game whose size the data gives.
const RESOLUTION_CUSTOM: i32 = 8;
/// The longest AGS version or capability string read, to refuse what is not one.
const MAX_STRING: usize = 1024;
/// The most capabilities read.
const MAX_CAPABILITIES: usize = 1024;
/// The most places the signature is tried at. An executable holds the engine's own copy and the
/// data's, and each try can read a megabyte of capabilities, so a file with more is refused.
const MAX_SIGNATURES: usize = 16;

/// The start of a game's main data: everything up to and including where it keeps its saves.
///
/// The signature is always `Adventure Creator Game File v2`, so it is not kept:
/// [`read`](HeaderReader::read) takes nothing else and [`to_bytes`](HeaderReader::to_bytes)
/// writes it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgsGame {
    /// Where the data starts in the bytes read: 0 for a data file, and further on for one in a
    /// library. Not part of the data.
    pub offset: u64,
    /// The data format's version: 18 to 50 up to AGS 3.5, and the AGS version as a number from
    /// 3.6, such as 3060200 for 3.6.2.
    pub data_version: i32,
    /// The AGS version that built the game, such as `3.6.0.48`: a 32-bit length and the bytes,
    /// from data version 12.
    pub compiled_with: Option<Vec<u8>>,
    /// The engine capabilities the game needs, each a length and the bytes, from AGS 3.4.1.
    pub capabilities: Option<Vec<Vec<u8>>>,
    /// The game's name: 50 bytes, up to a NUL.
    pub game_name: [u8; 50],
    /// Two bytes of padding after the name.
    pub name_padding: [u8; 2],
    /// The game's options, 100 numbers: see `OPT_*` in AGS's `gamestructdefines.h`.
    pub options: [i32; 100],
    /// Which palette entries the game uses.
    pub palette_uses: [u8; 256],
    /// The default palette: 256 entries of red, green, blue and a filler byte.
    pub default_palette: [u8; 1024],
    /// How many views the game has.
    pub view_count: i32,
    /// How many characters.
    pub character_count: i32,
    /// The player character's number.
    pub player_character: i32,
    /// The highest score.
    pub total_score: i32,
    /// How many inventory items.
    pub inventory_count: i16,
    /// Two bytes of padding.
    pub inventory_padding: [u8; 2],
    /// How many dialogs.
    pub dialog_count: i32,
    /// How many dialog messages.
    pub dialog_message_count: i32,
    /// How many fonts.
    pub font_count: i32,
    /// The colour depth, in bytes per pixel: 1, 2 or 4.
    pub color_depth: i32,
    /// The window the game targets.
    pub target_window: i32,
    /// The sprite of the bullet before a dialog option.
    pub dialog_bullet: i32,
    /// The colour of the inventory cursor's hot dot.
    pub hot_dot: u16,
    /// The colour of the hot dot's outline.
    pub hot_dot_outer: u16,
    /// A number the editor chose at random for the game.
    pub unique_id: i32,
    /// How many GUIs.
    pub gui_count: i32,
    /// How many mouse cursors.
    pub cursor_count: i32,
    /// The resolution type: 1 for 320 by 200 up to 7 for 1280 by 720, and 8 for a size of the
    /// game's own.
    pub resolution_type: i32,
    /// The width and the height, where the resolution type is 8 and the data version 43 or later.
    pub custom_size: Option<(i32, i32)>,
    /// The frame a character's mouth rests on in lip sync.
    pub default_lipsync_frame: i32,
    /// The sprite of the inventory cursor's hot dot.
    pub inventory_hot_dot_sprite: i32,
    /// Sixteen numbers kept for later.
    pub reserved: [i32; 16],
    /// Once a pointer to the messages, and where the data's extensions start from AGS 3.6.
    pub extension_offset: i32,
    /// Whether each of the 500 global messages is in the data.
    pub has_messages: [i32; 500],
    /// Whether the data holds a text parser's dictionary.
    pub has_words_dict: i32,
    /// Once a pointer to the global script.
    pub global_script: i32,
    /// Once a pointer to the characters.
    pub characters: i32,
    /// Whether the data holds a compiled script.
    pub has_cc_script: i32,
    /// The GUID and the save settings, after data version 32, AGS 2.72.
    pub save_settings: Option<AgsSaveSettings>,
}

/// What a game of AGS 3.0 and later keeps after its base settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgsSaveSettings {
    /// The game's GUID: 40 bytes, up to a NUL.
    pub guid: [u8; 40],
    /// The extension of a save's file name: 20 bytes, up to a NUL.
    pub save_extension: [u8; 20],
    /// The folder the engine keeps saves in: 50 bytes, up to a NUL.
    pub save_folder: [u8; 50],
}

/// A reader of little-endian numbers and byte runs.
struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn take(&mut self, len: usize) -> Option<&[u8]> {
        let bytes = self.bytes.get(self.at..self.at.checked_add(len)?)?;
        self.at += len;
        Some(bytes)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn i32(&mut self) -> Option<i32> {
        self.array().map(i32::from_le_bytes)
    }

    fn i16(&mut self) -> Option<i16> {
        self.array().map(i16::from_le_bytes)
    }

    fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    fn i32s<const N: usize>(&mut self) -> Option<[i32; N]> {
        let mut values = [0; N];
        for value in &mut values {
            *value = self.i32()?;
        }
        Some(values)
    }

    /// A string as AGS writes one: a 32-bit length, then the bytes.
    fn string(&mut self) -> Option<Vec<u8>> {
        let len = usize::try_from(self.i32()?).ok().filter(|&len| len <= MAX_STRING)?;
        self.take(len).map(<[u8]>::to_vec)
    }
}

impl HeaderReader for AgsGame {
    /// Reads a game's main data: a `game28.dta` or `ac2game.dta` on its own, or one inside a
    /// library, a `.ags` file or the Windows executable the library is appended to. In a library,
    /// the data is the first place after the library's start where the signature opens data
    /// this reads, which skips the engine's own copy of the signature in an executable.
    ///
    /// The data version has to be one of AGS 2.50 to 3.6.x. AGS 4 lays its settings out
    /// differently, and is not read.
    fn read(file: &[u8]) -> Option<Self> {
        let start = library_start(file).unwrap_or(0);
        let mut from = start;
        for _ in 0..MAX_SIGNATURES {
            let found = find(file, SIGNATURE, from)?;
            if let Some(game) = read_at(file, found) {
                return Some(game);
            }
            from = found + 1;
        }
        None
    }

    fn offset(&self) -> u64 {
        self.offset
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut out = SIGNATURE.to_vec();
        let i32s = |out: &mut Vec<u8>, values: &[i32]| {
            for value in values {
                out.extend_from_slice(&value.to_le_bytes());
            }
        };
        let string = |out: &mut Vec<u8>, bytes: &[u8]| {
            i32s(out, &[i32::try_from(bytes.len()).expect("a string read is short")]);
            out.extend_from_slice(bytes);
        };
        i32s(&mut out, &[self.data_version]);
        if let Some(compiled_with) = &self.compiled_with {
            string(&mut out, compiled_with);
        }
        if let Some(capabilities) = &self.capabilities {
            i32s(&mut out, &[i32::try_from(capabilities.len()).expect("a list read is short")]);
            for capability in capabilities {
                string(&mut out, capability);
            }
        }
        out.extend_from_slice(&self.game_name);
        out.extend_from_slice(&self.name_padding);
        i32s(&mut out, &self.options);
        out.extend_from_slice(&self.palette_uses);
        out.extend_from_slice(&self.default_palette);
        i32s(&mut out, &[self.view_count, self.character_count, self.player_character, self.total_score]);
        out.extend_from_slice(&self.inventory_count.to_le_bytes());
        out.extend_from_slice(&self.inventory_padding);
        i32s(
            &mut out,
            &[
                self.dialog_count,
                self.dialog_message_count,
                self.font_count,
                self.color_depth,
                self.target_window,
                self.dialog_bullet,
            ],
        );
        out.extend_from_slice(&self.hot_dot.to_le_bytes());
        out.extend_from_slice(&self.hot_dot_outer.to_le_bytes());
        i32s(&mut out, &[self.unique_id, self.gui_count, self.cursor_count, self.resolution_type]);
        if let Some((width, height)) = self.custom_size {
            i32s(&mut out, &[width, height]);
        }
        i32s(&mut out, &[self.default_lipsync_frame, self.inventory_hot_dot_sprite]);
        i32s(&mut out, &self.reserved);
        i32s(&mut out, &[self.extension_offset]);
        i32s(&mut out, &self.has_messages);
        i32s(&mut out, &[self.has_words_dict, self.global_script, self.characters, self.has_cc_script]);
        if let Some(save) = &self.save_settings {
            out.extend_from_slice(&save.guid);
            out.extend_from_slice(&save.save_extension);
            out.extend_from_slice(&save.save_folder);
        }
        out
    }
}

/// Where a library appended to an executable starts, from the 32-bit or 64-bit offset its
/// trailer gives, as the engine finds it.
fn library_start(file: &[u8]) -> Option<usize> {
    let tail = file.len().checked_sub(CLIB_TAIL.len())?;
    if &file[tail..] != CLIB_TAIL {
        return None;
    }
    let wide = file.get(tail.checked_sub(8)?..tail)?;
    let offset64 = u64::from_le_bytes(wide.try_into().ok()?);
    let offset32 = u64::from(u32::from_le_bytes(wide[4..].try_into().ok()?));
    [offset64, offset32]
        .into_iter()
        .filter_map(|offset| usize::try_from(offset).ok())
        .find(|&offset| offset > 0 && offset < tail && file[offset..].starts_with(b"CLIB"))
}

/// Where `needle` next starts in `haystack`, at or after `from`.
fn find(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    haystack.get(from..)?.windows(needle.len()).position(|window| window == needle).map(|at| at + from)
}

/// The data whose signature starts at `at`, where it is data this reads.
fn read_at(file: &[u8], at: usize) -> Option<AgsGame> {
    let mut c = Cursor { bytes: file, at: at + SIGNATURE.len() };
    let data_version = c.i32()?;
    let supported = (VERSION_250..=VERSION_350).contains(&data_version)
        || (VERSION_360..VERSION_400).contains(&data_version);
    if !supported {
        return None;
    }
    let compiled_with = if data_version >= VERSION_230 { Some(c.string()?) } else { None };
    let capabilities = if data_version >= VERSION_341 {
        let count = usize::try_from(c.i32()?).ok().filter(|&count| count <= MAX_CAPABILITIES)?;
        Some((0..count).map(|_| c.string()).collect::<Option<Vec<_>>>()?)
    } else {
        None
    };
    let game_name = c.array()?;
    let name_padding = c.array()?;
    let options = c.i32s()?;
    let palette_uses = c.array()?;
    let default_palette = c.array()?;
    let [view_count, character_count, player_character, total_score] = c.i32s()?;
    let inventory_count = c.i16()?;
    let inventory_padding = c.array()?;
    let [dialog_count, dialog_message_count, font_count, color_depth, target_window, dialog_bullet] =
        c.i32s()?;
    let hot_dot = c.u16()?;
    let hot_dot_outer = c.u16()?;
    let [unique_id, gui_count, cursor_count, resolution_type] = c.i32s()?;
    let custom_size = if resolution_type == RESOLUTION_CUSTOM && data_version >= VERSION_330 {
        Some((c.i32()?, c.i32()?))
    } else {
        None
    };
    let [default_lipsync_frame, inventory_hot_dot_sprite] = c.i32s()?;
    let reserved = c.i32s()?;
    let extension_offset = c.i32()?;
    let has_messages = c.i32s()?;
    let [has_words_dict, global_script, characters, has_cc_script] = c.i32s()?;
    let save_settings = if data_version > VERSION_272 {
        Some(AgsSaveSettings { guid: c.array()?, save_extension: c.array()?, save_folder: c.array()? })
    } else {
        None
    };
    Some(AgsGame {
        offset: u64::try_from(at).ok()?,
        data_version,
        compiled_with,
        capabilities,
        game_name,
        name_padding,
        options,
        palette_uses,
        default_palette,
        view_count,
        character_count,
        player_character,
        total_score,
        inventory_count,
        inventory_padding,
        dialog_count,
        dialog_message_count,
        font_count,
        color_depth,
        target_window,
        dialog_bullet,
        hot_dot,
        hot_dot_outer,
        unique_id,
        gui_count,
        cursor_count,
        resolution_type,
        custom_size,
        default_lipsync_frame,
        inventory_hot_dot_sprite,
        reserved,
        extension_offset,
        has_messages,
        has_words_dict,
        global_script,
        characters,
        has_cc_script,
        save_settings,
    })
}

impl AgsGame {
    /// Whether the game's text is UTF-8. Otherwise it is in a Windows code page the data does not
    /// name, and only its ASCII text can be read.
    #[must_use]
    pub fn is_utf8(&self) -> bool {
        self.options[OPT_GAMETEXTENCODING] == 65001
    }

    /// The text of a fixed field, up to its first NUL: UTF-8 for a game that says its text is,
    /// and printable ASCII otherwise. `None` where it is empty or neither.
    ///
    /// From AGS 3.6.1 a name longer than its field fills the field with no NUL and is kept whole
    /// in an extension further on, which this does not read; such a field is `None` too.
    fn field_text(&self, field: &[u8]) -> Option<String> {
        let end = field.iter().position(|&byte| byte == 0);
        if end.is_none() && self.data_version >= VERSION_361 {
            return None;
        }
        self.text(&field[..end.unwrap_or(field.len())])
    }

    fn text(&self, bytes: &[u8]) -> Option<String> {
        if self.is_utf8() {
            std::str::from_utf8(bytes).ok().filter(|text| !text.is_empty()).map(str::to_owned)
        } else {
            ascii(bytes)
        }
    }

    /// The game's name.
    #[must_use]
    pub fn title(&self) -> Option<String> {
        self.field_text(&self.game_name)
    }

    /// The AGS version that built the game, where it is printable ASCII.
    #[must_use]
    pub fn engine(&self) -> Option<String> {
        ascii(self.compiled_with.as_deref()?)
    }

    /// The game's GUID.
    #[must_use]
    pub fn guid(&self) -> Option<String> {
        self.field_text(&self.save_settings.as_ref()?.guid)
    }

    /// The folder the engine keeps saves in.
    #[must_use]
    pub fn save_folder(&self) -> Option<String> {
        self.field_text(&self.save_settings.as_ref()?.save_folder)
    }

    /// The extension of a save's file name.
    #[must_use]
    pub fn save_extension(&self) -> Option<String> {
        self.field_text(&self.save_settings.as_ref()?.save_extension)
    }

    /// The game's width and height in pixels, as the engine sets them from the resolution type:
    /// a legacy type letterboxed where the game asks for it, or the size the data gives.
    #[must_use]
    pub fn size(&self) -> Option<(u64, u64)> {
        let letterbox = self.options[OPT_LETTERBOX] != 0;
        let (width, height) = match self.resolution_type {
            0 | 1 if letterbox => (320, 240),
            0 | 1 => (320, 200),
            2 => (320, 240),
            3 if letterbox => (640, 480),
            3 => (640, 400),
            4 => (640, 480),
            5 => (800, 600),
            6 => (1024, 768),
            7 => (1280, 720),
            _ => {
                let (width, height) = self.custom_size?;
                (u64::try_from(width).ok()?, u64::try_from(height).ok()?)
            }
        };
        (width > 0 && height > 0).then_some((width, height))
    }

    /// The colour depth in bits per pixel: 8, 16 or 32.
    #[must_use]
    pub fn bits_per_pixel(&self) -> Option<u64> {
        match self.color_depth {
            1 => Some(8),
            2 => Some(16),
            4 => Some(32),
            _ => None,
        }
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::AgsGame;
    use crate::headers::values::slug;

    /// The `ags` medium a game's main data describes, keys 8 to 16 as the page defines them.
    ///
    /// A text the data leaves empty is left out. So is a text that is not ASCII in a code page the
    /// data does not name, and a name AGS 3.6.1 keeps whole only in an extension. A game of AGS
    /// 2.x has no GUID and no save settings.
    impl From<&AgsGame> for Medium {
        fn from(game: &AgsGame) -> Medium {
            let mut medium = Medium::new(slug("ags"));
            if let Some(title) = game.title() {
                medium = medium.kind_key(8, title);
            }
            medium = medium.kind_key(9, i64::from(game.unique_id));
            let texts = [
                (10, game.guid()),
                (11, game.engine()),
                (12, game.save_folder()),
                (13, game.save_extension()),
            ];
            for (key, text) in texts {
                if let Some(text) = text {
                    medium = medium.kind_key(key, text);
                }
            }
            if let Some((width, height)) = game.size() {
                medium = medium.kind_key(14, width).kind_key(15, height);
            }
            if let Some(bits) = game.bits_per_pixel() {
                medium = medium.kind_key(16, bits);
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// What a game's main data holds, to build one from.
    struct Game<'a> {
        version: i32,
        engine: &'a [u8],
        name: &'a [u8],
        options: &'a [(usize, i32)],
        depth: i32,
        unique_id: i32,
        resolution: i32,
        size: (i32, i32),
        guid: &'a [u8],
        extension: &'a [u8],
        folder: &'a [u8],
    }

    /// The page's example.
    const EXAMPLE: Game<'static> = Game {
        version: VERSION_360,
        engine: b"3.6.0.48",
        name: b"Example Game",
        options: &[],
        depth: 4,
        unique_id: 1_234_567,
        resolution: 1,
        size: (0, 0),
        guid: b"{01234567-89AB-CDEF-0123-456789ABCDEF}",
        extension: b"",
        folder: b"Example Game",
    };

    /// A fixed field of `len` bytes holding `text`, NUL-padded.
    fn field(text: &[u8], len: usize) -> Vec<u8> {
        let mut bytes = text.to_vec();
        bytes.resize(len, 0);
        bytes
    }

    /// A game's main data, as the editor writes it, then the start of what follows.
    fn data(game: &Game<'_>) -> Vec<u8> {
        let mut out = SIGNATURE.to_vec();
        let int = |out: &mut Vec<u8>, value: i32| out.extend_from_slice(&value.to_le_bytes());
        int(&mut out, game.version);
        if game.version >= VERSION_230 {
            int(&mut out, i32::try_from(game.engine.len()).unwrap());
            out.extend_from_slice(game.engine);
        }
        if game.version >= VERSION_341 {
            int(&mut out, 1);
            int(&mut out, 6);
            out.extend_from_slice(b"plugin");
        }
        out.extend(field(game.name, 52));
        let mut options = [0; 100];
        for &(option, value) in game.options {
            options[option] = value;
        }
        for value in options {
            int(&mut out, value);
        }
        out.extend([1u8; 256]);
        out.extend((0..1024).map(|i| u8::try_from(i % 64).unwrap()));
        for value in [3, 2, 0, 100] {
            int(&mut out, value);
        }
        out.extend_from_slice(&[5, 0, 0, 0]);
        for value in [4, 12, 3, game.depth, 0, 7] {
            int(&mut out, value);
        }
        out.extend_from_slice(&[0x0F, 0x00, 0x07, 0x00]);
        for value in [game.unique_id, 6, 8, game.resolution] {
            int(&mut out, value);
        }
        if game.resolution == RESOLUTION_CUSTOM && game.version >= VERSION_330 {
            int(&mut out, game.size.0);
            int(&mut out, game.size.1);
        }
        [0, 0].into_iter().chain([0; 16]).chain([0]).for_each(|value| int(&mut out, value));
        (0..500).for_each(|i| int(&mut out, i32::from(i == 3)));
        for value in [0, 0x0012_3456, 0x0065_4321, 1] {
            int(&mut out, value);
        }
        if game.version > VERSION_272 {
            out.extend(field(game.guid, 40));
            out.extend(field(game.extension, 20));
            out.extend(field(game.folder, 50));
        }
        out.extend_from_slice(b"\x03\x00\x00\x00then the fonts");
        out
    }

    /// A Windows executable with `library` appended and the trailer that points at it.
    fn executable(library: &[u8]) -> Vec<u8> {
        let mut file = b"MZ\x90\x00".to_vec();
        file.resize(0x400, 0);
        // The engine's own copy of the signature, which opens no data.
        file.extend_from_slice(SIGNATURE);
        file.extend_from_slice(b"\0\0CLIB\x1a\0");
        file.resize(0x800, 0xCC);
        let start = file.len();
        file.extend_from_slice(b"CLIB\x1a\x15\x00");
        file.extend_from_slice(&[0x5A; 64]);
        file.extend_from_slice(library);
        file.extend_from_slice(&u32::try_from(start).unwrap().to_le_bytes());
        file.extend_from_slice(CLIB_TAIL);
        file
    }

    #[test]
    fn a_data_file_gives_its_settings() {
        let game: AgsGame = read_back(&data(&EXAMPLE));
        assert_eq!(
            (game.offset, game.data_version, game.engine().as_deref()),
            (0, VERSION_360, Some("3.6.0.48"))
        );
        assert_eq!(game.capabilities, Some(vec![b"plugin".to_vec()]));
        assert_eq!((game.title().as_deref(), game.unique_id), (Some("Example Game"), 1_234_567));
        assert_eq!(game.guid().as_deref(), Some("{01234567-89AB-CDEF-0123-456789ABCDEF}"));
        assert_eq!((game.save_folder().as_deref(), game.save_extension()), (Some("Example Game"), None));
        assert_eq!((game.size(), game.bits_per_pixel()), (Some((320, 200)), Some(32)));
        assert_eq!((game.has_messages[3], game.characters), (1, 0x0065_4321));
    }

    #[test]
    fn data_in_an_executable_is_found_past_the_engines_signature() {
        let file = executable(&data(&EXAMPLE));
        let game: AgsGame = read_back(&file);
        assert_eq!(game.offset, 0x800 + 7 + 64);
        assert_eq!(game.title().as_deref(), Some("Example Game"));
    }

    #[test]
    fn the_size_follows_the_resolution_type() {
        let size = |resolution, options: &[(usize, i32)], version| {
            read_back::<AgsGame>(&data(&Game { resolution, options, version, size: (1920, 1080), ..EXAMPLE }))
                .size()
        };
        assert_eq!(size(1, &[(OPT_LETTERBOX, 1)], VERSION_360), Some((320, 240)));
        assert_eq!(size(3, &[], VERSION_360), Some((640, 400)));
        assert_eq!(size(7, &[], VERSION_360), Some((1280, 720)));
        assert_eq!(size(8, &[], VERSION_360), Some((1920, 1080)));
        assert_eq!(size(8, &[], 42), None, "a custom size before 3.3.0");
        assert_eq!(size(-1, &[], VERSION_360), None);
    }

    #[test]
    fn text_is_read_in_the_encoding_the_game_names() {
        let latin = read_back::<AgsGame>(&data(&Game { name: b"Caf\xE9", ..EXAMPLE }));
        assert_eq!(latin.title(), None, "a code page the data does not name");
        let utf8 =
            Game { name: "Caf\u{e9}".as_bytes(), options: &[(OPT_GAMETEXTENCODING, 65001)], ..EXAMPLE };
        assert_eq!(read_back::<AgsGame>(&data(&utf8)).title().as_deref(), Some("Caf\u{e9}"));
        let long = [b'A'; 50];
        let full = Game { name: &long, version: VERSION_361, ..EXAMPLE };
        assert_eq!(read_back::<AgsGame>(&data(&full)).title(), None, "a name kept whole elsewhere");
        let old = Game { name: &long, version: VERSION_350, ..EXAMPLE };
        assert_eq!(read_back::<AgsGame>(&data(&old)).title().map(|title| title.len()), Some(50));
    }

    #[test]
    fn an_ags_2_game_has_no_save_settings() {
        let game: AgsGame = read_back(&data(&Game { version: VERSION_272, ..EXAMPLE }));
        assert_eq!(
            (game.capabilities.as_ref(), game.save_settings.as_ref(), game.guid()),
            (None, None, None)
        );
        assert_eq!(game.engine().as_deref(), Some("3.6.0.48"));
    }

    #[test]
    fn what_is_not_data_this_reads_is_not_read() {
        assert_eq!(AgsGame::read(&data(&Game { version: 4_000_005, ..EXAMPLE })), None, "AGS 4");
        assert_eq!(AgsGame::read(&data(&Game { version: 17, ..EXAMPLE })), None, "before 2.50");
        assert_eq!(AgsGame::read(&data(&EXAMPLE)[..3000]), None, "cut short");
        assert_eq!(AgsGame::read(&executable(b"no data")), None, "a library without it");
        assert_eq!(AgsGame::read(b"Adventure Creator Game File v1"), None);
    }

    #[test]
    fn the_signature_is_tried_at_a_bounded_number_of_places() {
        let decoys = |count| {
            let mut file = SIGNATURE.repeat(count);
            file.extend(data(&EXAMPLE));
            file
        };
        assert!(AgsGame::read(&decoys(MAX_SIGNATURES - 1)).is_some());
        assert_eq!(AgsGame::read(&decoys(MAX_SIGNATURES)), None);
    }

    #[test]
    fn any_data_read_gives_its_bytes_back() {
        round_trips::<AgsGame>(200, |noise: &mut Noise| {
            let versions = [20, 32, 42, 43, 48, 50, VERSION_360, 3_060_212];
            let version = versions[usize::from(noise.byte()) % versions.len()];
            let len = usize::from(noise.byte() % 51);
            let name = noise.bytes(len);
            let resolution = i32::from(noise.byte() % 10) - 1;
            let mut file = data(&Game {
                version,
                name: &name,
                resolution,
                unique_id: i32::from(noise.byte()),
                ..EXAMPLE
            });
            for _ in 0..8 {
                let at = SIGNATURE.len() + 40 + usize::from(noise.byte()) * 14;
                file[at] = noise.byte();
            }
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::{EXAMPLE, Game, VERSION_272, data};
        use crate::headers::ags::AgsGame;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(file: &[u8]) -> Medium {
            let medium = Medium::from(&read_back::<AgsGame>(file));
            conforms(&medium);
            medium
        }

        #[test]
        fn the_pages_example() {
            let expected = Medium::new(slug("ags"))
                .kind_key(8, "Example Game")
                .kind_key(9, 1_234_567i64)
                .kind_key(10, "{01234567-89AB-CDEF-0123-456789ABCDEF}")
                .kind_key(11, "3.6.0.48")
                .kind_key(12, "Example Game")
                .kind_key(14, 320u64)
                .kind_key(15, 200u64)
                .kind_key(16, 32u64);
            assert_eq!(medium(&data(&EXAMPLE)), expected);
        }

        #[test]
        fn an_old_game_gives_what_it_has() {
            let old = Game { version: VERSION_272, unique_id: -5, depth: 3, resolution: -1, ..EXAMPLE };
            let expected = Medium::new(slug("ags"))
                .kind_key(8, "Example Game")
                .kind_key(9, -5i64)
                .kind_key(11, "3.6.0.48");
            assert_eq!(medium(&data(&old)), expected);
        }
    }
}
