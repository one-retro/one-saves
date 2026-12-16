//! ZX Spectrum Next programs: the 512-byte header a `.nex` file opens with, and the
//! [`zx-spectrum-next`](https://docs.1retro.com/specifications/media/zx-spectrum-next/) medium it
//! describes.
//!
//! A `.nex` file is a program and the banks it loads. Its header names nothing, but says what the
//! program needs: the RAM, and the oldest core it runs on. The rest says how the file loads, and is
//! kept and not carried.
//!
//! [The NEX file format page](https://wiki.specnext.dev/NEX_file_format) is the reference for every
//! field it describes, up to offset 141. A field of more than one byte is little-endian, as the
//! Z80's words are.

use super::HeaderReader;

/// The four bytes a `.nex` file opens with.
const MAGIC: &[u8; 4] = b"Next";
/// What every version of the format the page knows starts its version with.
const VERSION_1: &[u8; 3] = b"V1.";
/// The header's length.
const LEN: usize = 512;
/// Where the fields the page describes end, and the rest of the header starts.
const DESCRIBED: usize = 142;

/// A `.nex` file's header, all 512 bytes of it.
///
/// `Next` at offset 0 is not kept: [`read`](HeaderReader::read) takes nothing else and
/// [`to_bytes`](HeaderReader::to_bytes) writes it back.
///
/// ```
/// use rom_id::headers::{HeaderReader, nex::NexHeader};
///
/// let mut file = vec![0u8; 512];
/// file[..9].copy_from_slice(b"NextV1.2\x01");
/// file[135..138].copy_from_slice(&[3, 1, 10]);
/// let header = NexHeader::read(&file).unwrap();
/// assert_eq!((header.ram, header.core_text().as_deref()), (1, Some("3.1.10")));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NexHeader {
    /// Bytes 4 to 7: the format's version, `V1.0`, `V1.1` or `V1.2`.
    pub version: [u8; 4],
    /// Byte 8: the RAM the program needs: 0 for 768 KiB, 1 for 1792 KiB.
    pub ram: u8,
    /// Byte 9: how many 16 KiB banks the file loads.
    pub bank_count: u8,
    /// Byte 10: which loading screens the file holds, a bit each.
    pub loading_screens: u8,
    /// Byte 11: the border colour while it loads.
    pub border: u8,
    /// Bytes 12 and 13: the stack pointer.
    pub stack_pointer: u16,
    /// Bytes 14 and 15: where the program starts, and 0 for a file only loaded.
    pub program_counter: u16,
    /// Bytes 16 and 17: the number of extra files, which nothing uses.
    pub extra_files: u16,
    /// Bytes 18 to 129: a byte for each of banks 0 to 111, 1 where the file holds it.
    pub banks: [u8; 112],
    /// Byte 130: 1 for a loading bar on a Layer 2 screen.
    pub loading_bar: u8,
    /// Byte 131: the loading bar's colour.
    pub loading_bar_colour: u8,
    /// Byte 132: the frames to wait after each bank.
    pub loading_delay: u8,
    /// Byte 133: the frames to wait before the program starts.
    pub start_delay: u8,
    /// Byte 134: 1 to keep the Next's registers as they are, 0 to reset them.
    pub preserve_registers: u8,
    /// Bytes 135 to 137: the oldest core the program runs on: major, minor, sub.
    pub core: [u8; 3],
    /// Byte 138: the Timex HiRes screen's colour, or a Layer 2 screen's palette offset.
    pub hires_colour: u8,
    /// Byte 139: the bank mapped at $C000 when the program starts.
    pub entry_bank: u8,
    /// Bytes 140 and 141: whether the loader keeps the file open, and where it puts its handle.
    pub file_handle: u16,
    /// Bytes 142 to 511, which the format page does not describe.
    pub rest: [u8; LEN - DESCRIBED],
}

impl HeaderReader for NexHeader {
    /// Reads the header at the start of a `.nex` file.
    ///
    /// The file has to open with `Next`, and its version start with `V1.`, which every version
    /// the format page knows does. A later major version could move the fields.
    fn read(file: &[u8]) -> Option<Self> {
        let b: &[u8; LEN] = file.get(..LEN)?.try_into().ok()?;
        if b[..4] != MAGIC[..] || b[4..7] != VERSION_1[..] {
            return None;
        }
        let word = |at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
        Some(NexHeader {
            version: b[4..8].try_into().ok()?,
            ram: b[8],
            bank_count: b[9],
            loading_screens: b[10],
            border: b[11],
            stack_pointer: word(12),
            program_counter: word(14),
            extra_files: word(16),
            banks: b[18..130].try_into().ok()?,
            loading_bar: b[130],
            loading_bar_colour: b[131],
            loading_delay: b[132],
            start_delay: b[133],
            preserve_registers: b[134],
            core: b[135..138].try_into().ok()?,
            hires_colour: b[138],
            entry_bank: b[139],
            file_handle: word(140),
            rest: b[DESCRIBED..].try_into().ok()?,
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&self.version);
        bytes.extend_from_slice(&[self.ram, self.bank_count, self.loading_screens, self.border]);
        for word in [self.stack_pointer, self.program_counter, self.extra_files] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes.extend_from_slice(&self.banks);
        bytes.extend_from_slice(&[
            self.loading_bar,
            self.loading_bar_colour,
            self.loading_delay,
            self.start_delay,
            self.preserve_registers,
        ]);
        bytes.extend_from_slice(&self.core);
        bytes.extend_from_slice(&[self.hires_colour, self.entry_bank]);
        bytes.extend_from_slice(&self.file_handle.to_le_bytes());
        bytes.extend_from_slice(&self.rest);
        bytes
    }
}

impl NexHeader {
    /// The RAM the program needs, in bytes, by byte 8. `None` for a value the format does not
    /// define.
    #[must_use]
    pub fn ram_bytes(&self) -> Option<u64> {
        match self.ram {
            0 => Some(768 * 1024),
            1 => Some(1792 * 1024),
            _ => None,
        }
    }

    /// The oldest core the program runs on, as `major.minor.sub`. `None` for 0.0.0, which asks for
    /// no core at all.
    #[must_use]
    pub fn core_text(&self) -> Option<String> {
        let [major, minor, sub] = self.core;
        (self.core != [0; 3]).then(|| format!("{major}.{minor}.{sub}"))
    }
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::NexHeader;
    use crate::headers::values::slug;

    /// The `zx-spectrum-next` medium a `.nex` header describes, keys 8 and 9 as the page defines
    /// them.
    ///
    /// `ram` is left out for a byte 8 other than 0 or 1. `core` is left out for 0.0.0, which names
    /// no core: a loader takes any core for it. A `.nex` file holds no memory a save is kept in, so
    /// `save` and `clock` are absent, as the page says.
    impl From<&NexHeader> for Medium {
        fn from(header: &NexHeader) -> Medium {
            let mut medium = Medium::new(slug("zx-spectrum-next"));
            if let Some(ram) = header.ram_bytes() {
                medium = medium.kind_key(8, ram);
            }
            if let Some(core) = header.core_text() {
                medium = medium.kind_key(9, core);
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A V1.2 header for a program that needs this RAM and core, loads banks 5 and 2, and starts at
    /// $8000.
    fn nex(ram: u8, core: [u8; 3]) -> Vec<u8> {
        let mut file = vec![0u8; LEN + 2 * 16 * 1024];
        file[..8].copy_from_slice(b"NextV1.2");
        file[8..10].copy_from_slice(&[ram, 2]);
        file[12..16].copy_from_slice(&[0xFE, 0xFF, 0x00, 0x80]);
        file[18 + 2] = 1;
        file[18 + 5] = 1;
        file[135..138].copy_from_slice(&core);
        file[140] = 1;
        file
    }

    #[test]
    fn a_header_reads_its_fields() {
        let header: NexHeader = read_back(&nex(1, [3, 1, 10]));
        assert_eq!((&header.version, header.ram, header.bank_count), (b"V1.2", 1, 2));
        assert_eq!((header.stack_pointer, header.program_counter, header.file_handle), (0xFFFE, 0x8000, 1));
        assert_eq!(header.banks.iter().map(|&bank| u32::from(bank)).sum::<u32>(), 2);
        assert_eq!((header.ram_bytes(), header.core_text().as_deref()), (Some(1_835_008), Some("3.1.10")));
        assert_eq!(read_back::<NexHeader>(&nex(0, [0; 3])).core_text(), None);
        assert_eq!(read_back::<NexHeader>(&nex(2, [0; 3])).ram_bytes(), None);
    }

    #[test]
    fn what_is_not_a_nex_header_is_not_read() {
        let file = nex(0, [3, 0, 0]);
        assert_eq!(NexHeader::read(&file[..LEN - 1]), None, "too short");
        let mut v2 = file.clone();
        v2[4..8].copy_from_slice(b"V2.0");
        assert_eq!(NexHeader::read(&v2), None, "a version that could move the fields");
        let mut lower = file;
        lower[..4].copy_from_slice(b"next");
        assert_eq!(NexHeader::read(&lower), None);
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<NexHeader>(500, |noise: &mut Noise| {
            let mut file = MAGIC.to_vec();
            file.extend_from_slice(VERSION_1);
            let len = LEN - 7 + usize::from(noise.byte());
            file.extend(noise.bytes(len));
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::nex;
        use crate::headers::nex::NexHeader;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;

        fn medium(file: &[u8]) -> Medium {
            let header: NexHeader = read_back(file);
            let medium = Medium::from(&header);
            conforms(&medium);
            medium
        }

        #[test]
        fn a_program_gives_the_pages_example() {
            let expected =
                Medium::new(slug("zx-spectrum-next")).kind_key(8, 1_835_008u64).kind_key(9, "3.1.10");
            assert_eq!(medium(&nex(1, [3, 1, 10])), expected);
        }

        #[test]
        fn what_the_header_does_not_ask_for_is_left_out() {
            assert_eq!(
                medium(&nex(0, [0; 3])),
                Medium::new(slug("zx-spectrum-next")).kind_key(8, 786_432u64)
            );
            assert_eq!(medium(&nex(7, [255, 255, 255])).kind_keys.get(&8), None);
            assert_eq!(medium(&nex(7, [255, 255, 255])).kind_keys.get(&9), Some(&"255.255.255".into()));
        }
    }
}
