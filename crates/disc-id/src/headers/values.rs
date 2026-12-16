//! The rules every kind's values follow, from the Media page's "Values", shared by every disc's
//! header.
//!
//! `rom-id` keeps the same rules for the cartridges, private to it, so this is a copy of them, with
//! the character sets and the dates the discs need beside them. Text is decoded from the header's
//! character set and loses the padding at its end. A code keeps every character the header gives
//! it. A set of slugs is an array of each once, in ascending order of their UTF-8 bytes, and an
//! empty one is left out.
//!
//! A header type's own text accessors read only the characters Shift JIS writes in one byte, which
//! needs no table. With the `medium` feature, [`decoded`] reads Shift JIS whole, for the
//! conversions alone, so the feature never changes what an accessor gives. The two agree on every
//! character of one byte.

/// `bytes` without the run of `padding` bytes at their end.
pub(crate) fn unpadded<'a>(bytes: &'a [u8], padding: &[u8]) -> &'a [u8] {
    let end = bytes.iter().rposition(|byte| !padding.contains(byte)).map_or(0, |last| last + 1);
    &bytes[..end]
}

/// `bytes` up to their first NUL, as a C string ends, or all of them where there is none.
pub(crate) fn until_nul(bytes: &[u8]) -> &[u8] {
    bytes.iter().position(|&byte| byte == 0).map_or(bytes, |end| &bytes[..end])
}

/// Printable ASCII, $20 to $7E, as text. `None` for no bytes at all, and for any byte outside
/// that range, which is a character the header's set does not have.
pub(crate) fn ascii(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() || !bytes.iter().all(|byte| (0x20..=0x7E).contains(byte)) {
        return None;
    }
    Some(bytes.iter().map(|&byte| char::from(byte)).collect())
}

/// The characters of Shift JIS that take one byte, as text: ASCII and halfwidth katakana. `None`
/// for no bytes at all, and for any other byte, which includes the first byte of every character
/// that takes two.
///
/// A title half read is worse than one left out, so a title with a kanji in it is `None` here,
/// with the `medium` feature or without it; the medium decodes it whole with [`decoded`]. $5C and
/// $7E are a backslash and a tilde, as the WHATWG's Shift_JIS, which `encoding_rs` follows, reads
/// them.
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
/// For the conversions alone: an accessor reads the characters of one byte, with [`shift_jis`],
/// and gives the same with the `medium` feature as without it. For Shift JIS, this gives what
/// [`shift_jis`] gives wherever that gives anything.
#[cfg(feature = "medium")]
pub(crate) fn decoded(encoding: &'static encoding_rs::Encoding, bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    let text = encoding.decode_without_bom_handling_and_without_replacement(bytes)?;
    let private = |c: char| matches!(c, '\u{E000}'..='\u{F8FF}');
    (!text.chars().any(|c| c.is_control() || private(c))).then(|| text.into_owned())
}

/// Windows-1252 as text. `None` for no bytes at all, for a control character, and for the five
/// bytes the code page leaves undefined.
pub(crate) fn windows_1252(bytes: &[u8]) -> Option<String> {
    /// $80 to $9F, where Windows-1252 differs from Latin-1. `None` where it defines nothing.
    const HIGH: [Option<char>; 32] = [
        Some('€'),
        None,
        Some('‚'),
        Some('ƒ'),
        Some('„'),
        Some('…'),
        Some('†'),
        Some('‡'),
        Some('ˆ'),
        Some('‰'),
        Some('Š'),
        Some('‹'),
        Some('Œ'),
        None,
        Some('Ž'),
        None,
        None,
        Some('‘'),
        Some('’'),
        Some('“'),
        Some('”'),
        Some('•'),
        Some('–'),
        Some('—'),
        Some('˜'),
        Some('™'),
        Some('š'),
        Some('›'),
        Some('œ'),
        None,
        Some('ž'),
        Some('Ÿ'),
    ];
    if bytes.is_empty() {
        return None;
    }
    bytes
        .iter()
        .map(|&byte| match byte {
            0x20..=0x7E | 0xA0..=0xFF => Some(char::from(byte)),
            0x80..=0x9F => HIGH[usize::from(byte - 0x80)],
            _ => None,
        })
        .collect()
}

/// A code of capital letters and digits, every character kept. `None` where any byte is something
/// else, or there are none.
pub(crate) fn code(bytes: &[u8]) -> Option<String> {
    let alphanumeric = |byte: &u8| byte.is_ascii_uppercase() || byte.is_ascii_digit();
    (!bytes.is_empty() && bytes.iter().all(alphanumeric))
        .then(|| bytes.iter().map(|&b| char::from(b)).collect())
}

/// A number written in ASCII digits, every byte a digit. `None` for anything else, or nothing.
pub(crate) fn digits(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() || bytes.len() > 9 || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(bytes.iter().fold(0, |n, &digit| n * 10 + u32::from(digit - b'0')))
}

/// A date written `YYYYMMDD`, as the format writes a full date: `"1994-09-12"`. `None` where any
/// byte is not a digit, or the day is not one that month has.
pub(crate) fn date(bytes: [u8; 8]) -> Option<String> {
    let year = digits(&bytes[..4])?;
    let month = digits(&bytes[4..6])?;
    let day = digits(&bytes[6..])?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (1..=days).contains(&day).then(|| format!("{year:04}-{month:02}-{day:02}"))
}

/// A number of discs and the disc's place among them, written `n/m`, as `(n, m)`. `None` unless
/// both are whole numbers and the disc's place is within the set.
pub(crate) fn disc_of(bytes: &[u8]) -> Option<(u32, u32)> {
    let slash = bytes.iter().position(|&byte| byte == b'/')?;
    let disc = digits(&bytes[..slash])?;
    let discs = digits(&bytes[slash + 1..])?;
    (1..=discs).contains(&disc).then_some((disc, discs))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padding_comes_off_the_end_only() {
        assert_eq!(unpadded(b"NIGHTS\0\0 \0", b"\0 "), b"NIGHTS");
        assert_eq!(unpadded(b" A B ", b" "), b" A B");
        assert_eq!(unpadded(b"\0\0", b"\0"), b"");
        assert_eq!(until_nul(b"MELEE\0junk"), b"MELEE");
        assert_eq!(until_nul(b"MELEE"), b"MELEE");
    }

    #[test]
    fn text_is_refused_where_the_set_has_no_character_for_a_byte() {
        assert_eq!(ascii(b"BURNING RANGERS").as_deref(), Some("BURNING RANGERS"));
        assert_eq!(ascii(b"BURNING\x01RANGERS"), None);
        assert_eq!(ascii(b""), None);
        // Halfwidth katakana, and a backslash where JIS X 0201 has a yen sign.
        assert_eq!(shift_jis(b"\xCE\xDF\xB9\xC3\xB5\x5C").as_deref(), Some("ﾎﾟｹﾃｵ\\"));
        // The first byte of a kanji, which this cannot read.
        assert_eq!(shift_jis(b"\x93\xFA\x96\x7B"), None);
        assert_eq!(windows_1252(b"Pok\xE9mon \x80").as_deref(), Some("Pokémon €"));
        assert_eq!(windows_1252(b"\x81"), None, "undefined in the code page");
        assert_eq!(windows_1252(b"\x0A"), None, "a control character");
    }

    #[cfg(feature = "medium")]
    #[test]
    fn shift_jis_is_decoded_whole_or_not_at_all() {
        use encoding_rs::SHIFT_JIS;

        // "日本" and "テスト", in Shift JIS, between ASCII and katakana.
        let text = b"A\x93\xFA\x96\x7B \x83\x65\x83\x58\x83\x67\xB1";
        assert_eq!(decoded(SHIFT_JIS, text).as_deref(), Some("A日本 テストｱ"));
        assert_eq!(decoded(SHIFT_JIS, b"AB\x93"), None, "a lead byte cut off");
        assert_eq!(decoded(SHIFT_JIS, b"\x93\x20"), None, "a trail byte out of range");
        assert_eq!(decoded(SHIFT_JIS, b"A\x0AB"), None, "a control character");
        assert_eq!(decoded(SHIFT_JIS, b"\xF0\x40"), None, "a user-defined character");
        // Every character of one byte reads as `shift_jis` reads it, alone or between others.
        for byte in 0..=u8::MAX {
            for bytes in [&[byte][..], &[b'A', byte, b'Z'][..]] {
                if let Some(text) = shift_jis(bytes) {
                    assert_eq!(decoded(SHIFT_JIS, bytes), Some(text), "{bytes:02X?}");
                }
            }
        }
    }

    #[test]
    fn a_code_keeps_every_character_or_none() {
        assert_eq!(code(b"GALE").as_deref(), Some("GALE"));
        assert_eq!(code(b"GA E"), None);
        assert_eq!(code(b"ga"), None);
    }

    #[test]
    fn a_date_is_a_real_one_or_none() {
        assert_eq!(date(*b"19940912").as_deref(), Some("1994-09-12"));
        assert_eq!(date(*b"20000229").as_deref(), Some("2000-02-29"));
        assert_eq!(date(*b"19990229"), None, "1999 was no leap year");
        assert_eq!(date(*b"19941301"), None);
        assert_eq!(date(*b"1994091 "), None);
        assert_eq!(date(*b"00000000"), None);
    }

    #[test]
    fn a_disc_is_counted_within_its_set() {
        assert_eq!(disc_of(b"2/3"), Some((2, 3)));
        assert_eq!(disc_of(b"12/12"), Some((12, 12)));
        assert_eq!(disc_of(b"3/2"), None);
        assert_eq!(disc_of(b"0/1"), None);
        assert_eq!(disc_of(b"1/ "), None);
    }

    #[cfg(feature = "medium")]
    #[test]
    fn a_set_of_slugs_is_sorted_by_its_bytes_and_empty_is_none() {
        assert_eq!(slug_set(["usa", "europe", "usa"]), Some(vec!["europe", "usa"].into()));
        assert_eq!(slug_set([]), None);
    }
}
