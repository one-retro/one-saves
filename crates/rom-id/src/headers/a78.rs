//! Atari 7800: the A78 header a dump puts in front of the ROM, and the
//! [`atari-7800`](https://docs.1retro.com/specifications/media/atari-7800/) medium it describes.
//!
//! A 7800 cartridge carries only the signature an NTSC console checks, and nothing about its board.
//! A dump records the board in 128 bytes in front of the ROM, `ATARI7800` among them. Versions
//! before 4 pack the bank switching, the RAM at $4000 and the sound chips into the bits of bytes 53
//! and 54. Version 4 gives the mapper, its option and the sound chips bytes of their own, and asks
//! a reader to take those where it has them. Fields of more than one byte are big-endian.
//!
//! [8bitdev's A78 page](https://7800.8bitdev.org/index.php/A78_Header_Specification) is the
//! reference for every field.

use super::HeaderReader;
use super::values::{ascii, unpadded};
use crate::Save;
use crate::source::Source;

/// The text at byte 1 every A78 header carries.
const MAGIC: &[u8; 9] = b"ATARI7800";
/// The header's length.
const LEN: usize = 128;

/// An A78 header, all 128 bytes of it.
///
/// Bytes 1 to 9 are always `ATARI7800`, so they are not kept: [`read`](HeaderReader::read) takes
/// nothing else and [`to_bytes`](HeaderReader::to_bytes) writes them back.
///
/// ```
/// use rom_id::headers::{HeaderReader, a78::A78};
///
/// // A version 4 header for a SuperGame board with 16 KiB of RAM at $4000.
/// let mut file = vec![0u8; 128 + 0x2_0000];
/// file[..10].copy_from_slice(b"\x04ATARI7800");
/// file[64..66].copy_from_slice(&[1, 1]);
/// let a78 = A78::read(&file).unwrap();
/// assert_eq!((a78.version, a78.mapper, a78.mapper_options), (4, 1, 1));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct A78 {
    /// Byte 0: the header's version.
    pub version: u8,
    /// Bytes 10 to 16: what follows `ATARI7800` in its 16-byte field, NULs as a rule.
    pub magic_padding: [u8; 7],
    /// Bytes 17 to 48: the title, which whoever made the header typed, NUL-padded.
    pub title: [u8; 32],
    /// Bytes 49 to 52: the ROM's size without the header.
    pub rom_size: u32,
    /// Bytes 53 and 54: the cartridge type, one bit for each thing on the board. Version 4
    /// deprecates it for bytes 64 to 67.
    pub cart_type: u16,
    /// Bytes 55 and 56: the controllers in ports 1 and 2.
    pub controllers: [u8; 2],
    /// Byte 57: PAL (bit 0), composite video (bit 1), and made for both televisions (bit 2).
    pub tv: u8,
    /// Byte 58: the High Score Cartridge (bit 0) and a SaveKey or an AtariVox (bit 1).
    pub save_device: u8,
    /// Bytes 59 to 62: reserved, though some headers give byte 62 interrupt bits.
    pub reserved: [u8; 4],
    /// Byte 63: the slot passthrough device, the XM module (bit 0).
    pub passthrough: u8,
    /// Byte 64, from version 4: the mapper.
    pub mapper: u8,
    /// Byte 65, from version 4: banksets (bit 7), and what sits at $4000 (bits 0 to 2).
    pub mapper_options: u8,
    /// Bytes 66 and 67, from version 4: the sound chips.
    pub audio: u16,
    /// Bytes 68 and 69, from version 4: which chips raise interrupts.
    pub interrupt: u16,
    /// Bytes 70 to 99: reserved.
    pub reserved_v4: [u8; 30],
    /// Bytes 100 to 127: the end marker, `ACTUAL CART DATA STARTS HERE` as a rule.
    pub end_marker: [u8; 28],
}

impl HeaderReader for A78 {
    /// Reads the header at the start of a `.a78` file, which `ATARI7800` at byte 1 marks.
    fn read(file: &[u8]) -> Option<Self> {
        A78::read_from(file)
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.push(self.version);
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&self.magic_padding);
        bytes.extend_from_slice(&self.title);
        bytes.extend_from_slice(&self.rom_size.to_be_bytes());
        bytes.extend_from_slice(&self.cart_type.to_be_bytes());
        bytes.extend_from_slice(&self.controllers);
        bytes.extend_from_slice(&[self.tv, self.save_device]);
        bytes.extend_from_slice(&self.reserved);
        bytes.extend_from_slice(&[self.passthrough, self.mapper, self.mapper_options]);
        bytes.extend_from_slice(&self.audio.to_be_bytes());
        bytes.extend_from_slice(&self.interrupt.to_be_bytes());
        bytes.extend_from_slice(&self.reserved_v4);
        bytes.extend_from_slice(&self.end_marker);
        bytes
    }
}

impl A78 {
    /// The header's length, which the ROM follows.
    pub(crate) const LEN: usize = LEN;

    /// The header at the start of `file`, as [`read`](HeaderReader::read) gives it: what the
    /// crate's identification reads too.
    pub(crate) fn read_from<S: Source + ?Sized>(file: &S) -> Option<Self> {
        let b = file.bytes(0, LEN)?;
        if b[1..10] != MAGIC[..] {
            return None;
        }
        Some(A78 {
            version: b[0],
            magic_padding: b[10..17].try_into().ok()?,
            title: b[17..49].try_into().ok()?,
            rom_size: u32::from_be_bytes(b[49..53].try_into().ok()?),
            cart_type: u16::from_be_bytes([b[53], b[54]]),
            controllers: [b[55], b[56]],
            tv: b[57],
            save_device: b[58],
            reserved: b[59..63].try_into().ok()?,
            passthrough: b[63],
            mapper: b[64],
            mapper_options: b[65],
            audio: u16::from_be_bytes([b[66], b[67]]),
            interrupt: u16::from_be_bytes([b[68], b[69]]),
            reserved_v4: b[70..100].try_into().ok()?,
            end_marker: b[100..128].try_into().ok()?,
        })
    }

    /// The title, bytes 17 to 48, without the $00 and spaces that pad it. `None` where that leaves
    /// nothing or a byte that is not printable ASCII.
    #[must_use]
    pub fn title_text(&self) -> Option<String> {
        ascii(unpadded(&self.title, b"\0 "))
    }

    /// The memory the cartridge keeps its saves in: none, as the atari-7800 page has it. A game
    /// saves to a High Score Cartridge or a SaveKey, which byte 58 names.
    #[must_use]
    pub fn save(&self) -> Option<Vec<Save>> {
        Some(vec![])
    }

    /// Whether the header is version 4 or later, whose bytes 64 to 67 take the place of bytes 53
    /// and 54.
    #[must_use]
    pub fn is_v4(&self) -> bool {
        self.version >= 4
    }

    /// Whether bit `n` of the cartridge type, bytes 53 and 54 read as one number, is set.
    #[must_use]
    pub fn cart_bit(&self, n: u8) -> bool {
        self.cart_type & 1 << n != 0
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::A78;
    use crate::headers::values::{memories, slug, slug_set};

    /// The mappers, by byte 64.
    const MAPPERS: [&str; 5] = ["linear", "supergame", "activision", "absolute", "souper"];

    /// What sits at $4000, by the low three bits of byte 65, from 1.
    const OPTIONS: [&str; 6] = ["ram-16k", "exram-a8", "exram-m2", "exrom", "exfix", "exram-x2"];

    /// The controllers, by bytes 55 and 56.
    const CONTROLLERS: [&str; 13] = [
        "none",
        "joystick",
        "lightgun",
        "paddle",
        "trakball",
        "2600-joystick",
        "2600-driving",
        "2600-keypad",
        "st-mouse",
        "amiga-mouse",
        "savekey",
        "snes2atari",
        "mega7800",
    ];

    /// The `atari-7800` medium an A78 header describes, keys 8 to 15 as the page defines them.
    ///
    /// A version 4 header gives `mapper`, `option`, `banksets` and `audio` from bytes 64 to 67. An
    /// older one gives them from the bits of bytes 53 and 54, all but `option`, which the page says
    /// not to take from those bits. `mapper` is left out where byte 64 holds a value the page does
    /// not list or the older bits name two mappers. `option` is left out where byte 65 gives 0 or
    /// 7, and where it gives EXROM, EXFIX or EXRAM/X2 on a board other than SuperGame, which the
    /// page says only SuperGame has. `audio` is left out where bits 0 to 2 of byte 67 are 6 or 7,
    /// which name no POKEY, and so is `controllers` where either byte is past the list.
    ///
    /// A 7800 cartridge keeps no save of its own, so `save` is empty: a game saves to a High Score
    /// Cartridge or a SaveKey, which `save_devices` names.
    impl From<&A78> for Medium {
        fn from(a78: &A78) -> Medium {
            let mut medium = Medium::new(slug("atari-7800")).save(memories(a78.save()));
            let mapper = mapper(a78);
            if let Some(mapper) = mapper {
                medium = medium.kind_key(8, mapper);
            }
            if a78.is_v4() {
                let option = match (mapper, a78.mapper_options & 0x07) {
                    (_, n @ 1..=3) | (Some("supergame"), n @ 4..=6) => Some(OPTIONS[usize::from(n - 1)]),
                    _ => None,
                };
                if let Some(option) = option {
                    medium = medium.kind_key(9, option);
                }
            }
            let banksets = if a78.is_v4() { a78.mapper_options & 0x80 != 0 } else { a78.cart_bit(13) };
            medium = medium.kind_key(10, banksets);
            if let Some(audio) = audio(a78).and_then(slug_set) {
                medium = medium.kind_key(11, audio);
            }
            let tv = match a78.tv {
                tv if tv & 0x04 != 0 => "multiple",
                tv if tv & 0x01 != 0 => "pal",
                _ => "ntsc",
            };
            medium = medium.kind_key(12, tv);
            let [one, two] = a78.controllers.map(|byte| CONTROLLERS.get(usize::from(byte)).copied());
            if let (Some(one), Some(two)) = (one, two) {
                medium = medium.kind_key(13, vec![one, two]);
            }
            let devices = [("hsc", a78.save_device & 0x01 != 0), ("savekey", a78.save_device & 0x02 != 0)];
            if let Some(devices) =
                slug_set(devices.into_iter().filter(|(_, has)| *has).map(|(device, _)| device))
            {
                medium = medium.kind_key(14, devices);
            }
            medium.kind_key(15, a78.passthrough & 0x01 != 0)
        }
    }

    /// The bank switching: byte 64 from version 4, and otherwise the one of the older bits 1, 8, 9
    /// and 12 that is set, or none for linear.
    fn mapper(a78: &A78) -> Option<&'static str> {
        if a78.is_v4() {
            return MAPPERS.get(usize::from(a78.mapper)).copied();
        }
        let set: Vec<&str> = [(1, "supergame"), (8, "activision"), (9, "absolute"), (12, "souper")]
            .into_iter()
            .filter(|&(bit, _)| a78.cart_bit(bit))
            .map(|(_, mapper)| mapper)
            .collect();
        match set[..] {
            [] => Some("linear"),
            [mapper] => Some(mapper),
            _ => None,
        }
    }

    /// The sound chips beside the console's own, or `None` where bytes 66 and 67 name a POKEY the
    /// list does not have.
    fn audio(a78: &A78) -> Option<Vec<&'static str>> {
        let mut chips = Vec::new();
        if a78.is_v4() {
            let pokeys: &[&str] = match a78.audio & 0x07 {
                0 => &[],
                1 => &["pokey-440"],
                2 => &["pokey-450"],
                3 => &["pokey-440", "pokey-450"],
                4 => &["pokey-800"],
                5 => &["pokey-4000"],
                _ => return None,
            };
            chips.extend_from_slice(pokeys);
            for (bit, chip) in [(3, "ym2151"), (4, "covox"), (5, "adpcm")] {
                if a78.audio & 1 << bit != 0 {
                    chips.push(chip);
                }
            }
        } else {
            for (bit, chip) in
                [(0, "pokey-4000"), (10, "pokey-440"), (6, "pokey-450"), (15, "pokey-800"), (11, "ym2151")]
            {
                if a78.cart_bit(bit) {
                    chips.push(chip);
                }
            }
        }
        Some(chips)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// An `.a78` file of this version, with 32 KiB of ROM behind the header.
    pub(crate) fn file(version: u8, edit: impl FnOnce(&mut [u8])) -> Vec<u8> {
        let mut file = vec![0u8; LEN + 0x8000];
        file[0] = version;
        file[1..10].copy_from_slice(MAGIC);
        file[17..25].copy_from_slice(b"Commando");
        file[49..53].copy_from_slice(&0x8000u32.to_be_bytes());
        file[100..128].copy_from_slice(b"ACTUAL CART DATA STARTS HERE");
        edit(&mut file[..LEN]);
        file
    }

    #[test]
    fn an_a78_header_reads_its_fields() {
        let header: A78 = read_back(&file(3, |h| {
            h[53..55].copy_from_slice(&0x0003u16.to_be_bytes());
            h[55..57].copy_from_slice(&[1, 1]);
            h[58] = 0x01;
        }));
        assert_eq!((header.version, header.rom_size, header.cart_type), (3, 0x8000, 0x0003));
        assert_eq!((header.controllers, header.save_device), ([1, 1], 0x01));
        assert_eq!(&header.title[..8], b"Commando");
        assert_eq!(&header.end_marker, b"ACTUAL CART DATA STARTS HERE");
        assert!(!header.is_v4());
    }

    #[test]
    fn what_is_not_an_a78_header_is_not_read() {
        assert_eq!(A78::read(&file(4, |_| {})[..127]), None, "too short");
        assert_eq!(A78::read(&file(4, |h| h[5] = b'X')), None);
        assert_eq!(A78::read(&vec![0u8; 0x8000]), None);
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<A78>(500, |noise: &mut Noise| {
            let rom = usize::from(noise.byte());
            let mut file = noise.bytes(LEN + rom);
            file[1..10].copy_from_slice(MAGIC);
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::file;
        use crate::headers::a78::A78;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(file: &[u8]) -> Medium {
            let header: A78 = read_back(file);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn a_version_4_supergame_board_gives_the_pages_example() {
            let bytes = file(4, |h| {
                h[55..57].copy_from_slice(&[1, 1]);
                h[58] = 0x01;
                h[64..68].copy_from_slice(&[1, 1, 0, 2]);
            });
            let expected = Medium::new(slug("atari-7800"))
                .save(vec![])
                .kind_key(8, "supergame")
                .kind_key(9, "ram-16k")
                .kind_key(10, false)
                .kind_key(11, vec!["pokey-450"])
                .kind_key(12, "ntsc")
                .kind_key(13, vec!["joystick", "joystick"])
                .kind_key(14, vec!["hsc"])
                .kind_key(15, false);
            assert_eq!(medium(&bytes), expected);
        }

        #[test]
        fn an_older_header_gives_the_board_from_its_bits_and_no_option() {
            // SuperGame with RAM at $4000 and POKEYs at $4000 and $450, banksets, two SaveKeys, XM.
            let bytes = file(3, |h| {
                h[53..55].copy_from_slice(&(1u16 << 13 | 1 << 6 | 1 << 2 | 1 << 1 | 1).to_be_bytes());
                h[55..57].copy_from_slice(&[10, 2]);
                h[57] = 0x01;
                h[58] = 0x03;
                h[63] = 0x01;
            });
            let expected = Medium::new(slug("atari-7800"))
                .save(vec![])
                .kind_key(8, "supergame")
                .kind_key(10, true)
                .kind_key(11, vec!["pokey-4000", "pokey-450"])
                .kind_key(12, "pal")
                .kind_key(13, vec!["savekey", "lightgun"])
                .kind_key(14, vec!["hsc", "savekey"])
                .kind_key(15, true);
            assert_eq!(medium(&bytes), expected);
            // Activision's bit is 8, though MAME's comments say 0.
            let activision = medium(&file(2, |h| h[53..55].copy_from_slice(&0x0100u16.to_be_bytes())));
            assert_eq!(activision.kind_keys.get(&8), Some(&"activision".into()));
            assert_eq!(activision.kind_keys.get(&11), None, "no chips beside the console's");
            // Two mappers at once is no mapper.
            let both = medium(&file(3, |h| h[53..55].copy_from_slice(&0x0302u16.to_be_bytes())));
            assert_eq!(both.kind_keys.get(&8), None);
        }

        #[test]
        fn version_4_fields_win_and_odd_values_are_left_out() {
            // The older bits say Activision; byte 64 says Souper, with 16 KiB of RAM at $4000.
            let bytes = file(4, |h| {
                h[53..55].copy_from_slice(&0x0100u16.to_be_bytes());
                h[64..68].copy_from_slice(&[4, 0x81, 0, 0x3B]);
                h[57] = 0x05;
            });
            let souper = medium(&bytes);
            assert_eq!(souper.kind_keys.get(&8), Some(&"souper".into()));
            assert_eq!(souper.kind_keys.get(&9), Some(&"ram-16k".into()));
            assert_eq!(souper.kind_keys.get(&10), Some(&true.into()));
            assert_eq!(
                souper.kind_keys.get(&11),
                Some(&vec!["adpcm", "covox", "pokey-440", "pokey-450", "ym2151"].into())
            );
            assert_eq!(souper.kind_keys.get(&12), Some(&"multiple".into()));
            // EXROM on a linear board, a mapper past the list, a POKEY of 6, a controller of 13.
            let odd = medium(&file(4, |h| {
                h[64..68].copy_from_slice(&[0, 4, 0, 6]);
                h[55..57].copy_from_slice(&[1, 13]);
            }));
            assert_eq!(odd.kind_keys.get(&8), Some(&"linear".into()));
            for key in [9, 11, 13] {
                assert_eq!(odd.kind_keys.get(&key), None, "key {key}");
            }
            assert_eq!(medium(&file(4, |h| h[64] = 5)).kind_keys.get(&8), None);
        }
    }
}
