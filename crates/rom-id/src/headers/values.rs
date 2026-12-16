//! The rules every kind's values follow, from the Media page's "Values", shared by every family.
//!
//! Text is decoded from the header's character set and loses the padding at its end. A code keeps
//! every character the header gives it. A set of slugs is an array of each once, in ascending
//! order of their UTF-8 bytes, and an empty one is left out.
//!
//! A header type's own text accessors read only the characters a set writes in one byte, which
//! needs no table. With the `medium` feature, [`decoded`] reads the sets with two-byte characters
//! whole, Shift JIS and GBK, for the conversions alone, so the feature never changes what an
//! accessor gives. Where a set has both, the two agree on every character of one byte.

/// `bytes` without the run of `padding` bytes at their end.
pub(crate) fn unpadded<'a>(bytes: &'a [u8], padding: &[u8]) -> &'a [u8] {
    let end = bytes.iter().rposition(|byte| !padding.contains(byte)).map_or(0, |last| last + 1);
    &bytes[..end]
}

/// Printable ASCII, $20 to $7E, as text. `None` for no bytes at all, and for any byte outside
/// that range, which is a character the header's set does not have.
pub(crate) fn ascii(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() || !bytes.iter().all(|byte| (0x20..=0x7E).contains(byte)) {
        return None;
    }
    Some(bytes.iter().map(|&byte| char::from(byte)).collect())
}

/// JIS X 0201 as text: ASCII, except $5C as a yen sign, and $A1 to $DF as halfwidth katakana.
/// `None` for no bytes at all, and for any byte the set leaves undefined.
///
/// $7E stays a tilde. JIS X 0201 makes it an overline, but the headers that use the set, a SNES's
/// among them, mix it with plain ASCII, and the pages that name the set single out only the yen.
pub(crate) fn jis_x_0201(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    bytes
        .iter()
        .map(|&byte| match byte {
            0x5C => Some('¥'),
            0x20..=0x7E => Some(char::from(byte)),
            // U+FF61 to U+FF9F, in the order JIS X 0201 puts them.
            0xA1..=0xDF => char::from_u32(0xFF61 + u32::from(byte - 0xA1)),
            _ => None,
        })
        .collect()
}

/// The characters of Shift JIS that take one byte, as text: ASCII and halfwidth katakana. `None`
/// for no bytes at all, and for any other byte, which includes the first byte of every character
/// that takes two.
///
/// $5C and $7E are a backslash and a tilde, as the WHATWG's Shift_JIS reads them, and so as
/// [`decoded`] reads them. JIS X 0201 makes them a yen sign and an overline, but no page that
/// names Shift JIS says to.
pub(crate) fn shift_jis(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    bytes
        .iter()
        .map(|&byte| match byte {
            0x20..=0x7E => Some(char::from(byte)),
            // U+FF61 to U+FF9F, in the order JIS X 0201 puts them.
            0xA1..=0xDF => char::from_u32(0xFF61 + u32::from(byte - 0xA1)),
            _ => None,
        })
        .collect()
}

/// Text in `encoding`, two-byte characters and all, as `encoding_rs`, which follows the WHATWG,
/// decodes it. `None` for no bytes at all, for a sequence the encoding does not define, such as a
/// lead byte with no trail byte after it, and for a control character or a character of the
/// Private Use Area, which a set's user-defined rows decode to. Never a replacement character.
///
/// For the conversions alone: an accessor reads the characters of one byte, with [`shift_jis`]
/// or [`ascii`], and gives the same with the `medium` feature as without it. For Shift JIS, this
/// gives what [`shift_jis`] gives wherever that gives anything.
#[cfg(feature = "medium")]
pub(crate) fn decoded(encoding: &'static encoding_rs::Encoding, bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    let text = encoding.decode_without_bom_handling_and_without_replacement(bytes)?;
    let private = |c: char| matches!(c, '\u{E000}'..='\u{F8FF}');
    (!text.chars().any(|c| c.is_control() || private(c))).then(|| text.into_owned())
}

/// A code of capital letters and digits, every character kept. `None` where any byte is something
/// else, or there are none.
pub(crate) fn code(bytes: &[u8]) -> Option<String> {
    let alphanumeric = |byte: &u8| byte.is_ascii_uppercase() || byte.is_ascii_digit();
    (!bytes.is_empty() && bytes.iter().all(alphanumeric))
        .then(|| bytes.iter().map(|&b| char::from(b)).collect())
}

/// One of the slugs a kind's page lists.
#[cfg(feature = "medium")]
pub(crate) fn slug(text: &'static str) -> one_saves::Slug {
    one_saves::Slug::parse(text).expect("a slug a kind's page lists")
}

/// A set of slugs, as the format writes one: each once, in ascending order of its UTF-8 bytes, and
/// `None` for an empty set, which is left out.
#[cfg(feature = "medium")]
pub(crate) fn slug_set(slugs: impl IntoIterator<Item = &'static str>) -> Option<one_saves::dcbor::CBOR> {
    let mut slugs: Vec<&str> = slugs.into_iter().collect();
    slugs.sort_unstable_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    slugs.dedup();
    (!slugs.is_empty()).then(|| slugs.into())
}

/// A chip as a `medium`'s `save` lists it. `None` for one whose size the header does not state,
/// which the medium cannot list.
#[cfg(feature = "medium")]
pub(crate) fn memory(save: crate::Save) -> Option<one_saves::Memory> {
    use crate::SaveKind;
    use one_saves::{Memory, MemoryType};
    let memory_type = match save.kind {
        SaveKind::Sram => MemoryType::Sram,
        SaveKind::Eeprom => MemoryType::Eeprom,
        SaveKind::Flash => MemoryType::Flash,
        SaveKind::Nand => MemoryType::Nand,
    };
    let mut memory = Memory::new(memory_type, u64::from(save.size?));
    if let Some(part) = save.part {
        memory = memory.part(part);
    }
    if let Some(width) = save.width {
        memory = memory.width(width);
    }
    Some(memory)
}

/// A header type's save as a `medium`'s `save`: each chip, or `None` where the header does not say
/// or a chip's size is not stated.
#[cfg(feature = "medium")]
pub(crate) fn memories(save: Option<Vec<crate::Save>>) -> Option<Vec<one_saves::Memory>> {
    save?.into_iter().map(memory).collect()
}

/// A clock chip's slug, as a `medium`'s `clock` names it.
#[cfg(feature = "medium")]
pub(crate) fn clock(chip: crate::Clock) -> one_saves::Slug {
    one_saves::Slug::parse(chip.slug()).expect("a clock's slug")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padding_comes_off_the_end_only() {
        assert_eq!(unpadded(b"ZELDA\0\0 \0", b"\0 "), b"ZELDA");
        assert_eq!(unpadded(b" A B ", b" "), b" A B");
        assert_eq!(unpadded(b"\0\0", b"\0"), b"");
    }

    #[test]
    fn text_is_refused_where_the_set_has_no_character_for_a_byte() {
        assert_eq!(ascii(b"TETRIS").as_deref(), Some("TETRIS"));
        assert_eq!(ascii(b"TE\x01TRIS"), None);
        assert_eq!(ascii(b""), None);
        // Halfwidth katakana, and the yen sign where ASCII has a backslash.
        assert_eq!(jis_x_0201(b"\xCE\xDF\xB9\xC3\xB5\x5C").as_deref(), Some("ﾎﾟｹﾃｵ¥"));
        assert_eq!(jis_x_0201(b"\xE0"), None);
    }

    #[test]
    fn shift_jis_reads_its_characters_of_one_byte_and_no_other() {
        // Halfwidth katakana, and a backslash and a tilde where JIS X 0201 has a yen sign and an
        // overline.
        assert_eq!(shift_jis(b"\xCE\xDF\xB9\xC3\xB5\x5C\x7E").as_deref(), Some("ﾎﾟｹﾃｵ\\~"));
        // The first byte of a kanji, which takes a table.
        assert_eq!(shift_jis(b"\x93\xFA\x96\x7B"), None);
        assert_eq!(shift_jis(b""), None);
    }

    #[cfg(feature = "medium")]
    #[test]
    fn two_byte_text_is_decoded_whole_or_not_at_all() {
        use encoding_rs::{GBK, SHIFT_JIS};

        // "日本", "テスト" and a full-width "Ａ", in Shift JIS, between ASCII and katakana.
        let text = b"A\x93\xFA\x96\x7B \x83\x65\x83\x58\x83\x67\x82\x60\xB1";
        assert_eq!(decoded(SHIFT_JIS, text).as_deref(), Some("A日本 テストＡｱ"));
        // A trail byte of $5C is half a character, not a backslash: "ソ".
        assert_eq!(decoded(SHIFT_JIS, b"\x83\x5C\x5C").as_deref(), Some("ソ\\"));
        // "中文", in GB2312, which GBK takes in.
        assert_eq!(decoded(GBK, b"\xD6\xD0\xCE\xC4").as_deref(), Some("中文"));
        // A lead byte cut off, a trail byte out of range, and bytes no character has.
        assert_eq!(decoded(SHIFT_JIS, b"AB\x93"), None);
        assert_eq!(decoded(SHIFT_JIS, b"\x93\x20"), None);
        assert_eq!(decoded(SHIFT_JIS, b"\xA0"), None);
        assert_eq!(decoded(GBK, b"\xD6"), None);
        assert_eq!(decoded(GBK, b"\xFF"), None);
        // Control characters, and the user-defined rows that decode to the Private Use Area.
        assert_eq!(decoded(SHIFT_JIS, b"A\x0AB"), None);
        assert_eq!(decoded(SHIFT_JIS, b"\x80"), None);
        assert_eq!(decoded(SHIFT_JIS, b"\xF0\x40"), None);
        assert_eq!(decoded(GBK, b"\xAA\xA1"), None);
        assert_eq!(decoded(SHIFT_JIS, b""), None);
    }

    #[cfg(feature = "medium")]
    #[test]
    fn shift_jis_decoded_whole_agrees_with_its_characters_of_one_byte() {
        // Every byte alone, and each between two others, so a character of one byte reads the
        // same in a field's accessor as in its medium.
        for byte in 0..=u8::MAX {
            for bytes in [&[byte][..], &[b'A', byte, b'Z'][..]] {
                if let Some(text) = shift_jis(bytes) {
                    assert_eq!(decoded(encoding_rs::SHIFT_JIS, bytes), Some(text), "{bytes:02X?}");
                }
            }
        }
    }

    #[test]
    fn a_code_keeps_every_character_or_none() {
        assert_eq!(code(b"BYTE").as_deref(), Some("BYTE"));
        assert_eq!(code(b"MW  "), None);
        assert_eq!(code(b"by"), None);
    }

    #[cfg(feature = "medium")]
    #[test]
    fn a_set_of_slugs_is_sorted_by_its_bytes_and_empty_is_none() {
        assert_eq!(
            slug_set(["rumble", "accelerometer", "rumble"]),
            Some(vec!["accelerometer", "rumble"].into())
        );
        assert_eq!(slug_set([]), None);
    }
}
