//! TI-99/4A cartridges: the standard header at the start of a cartridge's ROM or first GROM, the
//! `layout.xml` of a MAME RPK, and the [`ti-99-4a`](https://docs.1retro.com/specifications/media/ti-99-4a/)
//! medium they describe together.
//!
//! The console's menu lists the programs every standard header points at. [`Ti99Header`] reads the
//! header and follows its program list for the names. A dump in MAME's RPK format, a ZIP file,
//! names the board and the RAM on it in a `layout.xml`, which [`RpkLayout`] reads. They are two
//! files, and `Sources` puts what a caller has of them together into one medium.
//!
//! Thierry Nouspikel's [Tech Pages](https://unige.ch/medecine/nouspikel/ti99/headers.htm) describe
//! the header, and the [TIPI](https://github.com/jedimatt42/tipi/blob/master/hardware/dsr/header.a99)
//! card's header source names its last fields. A field of more than one byte is big-endian. MAME's
//! `rpk.cpp` is the reference for the layout.

use std::collections::BTreeSet;

use super::HeaderReader;
use super::values::{ascii, unpadded};

mod rpk;

pub use rpk::{RpkLayout, RpkResource, RpkSocket};

/// The byte a standard header starts with.
const FLAG: u8 = 0xAA;
/// The header's length.
const LEN: usize = 16;
/// Where a cartridge's ROM and its first GROM start, in the CPU's and the GROMs' address space:
/// the address the file's first byte has.
const BASE: u16 = 0x6000;
/// A program list entry's length before its name.
const ENTRY: usize = 5;

/// A standard header, >x000 to >x00F, and the program list it points at.
///
/// The >AA at >x000 is not kept: [`read`](HeaderReader::read) takes nothing else and
/// [`to_bytes`](HeaderReader::to_bytes) writes it back.
///
/// ```
/// use rom_id::headers::{HeaderReader, ti99::Ti99Header};
///
/// // A ROM cartridge with one program, its entry at >6010.
/// let mut rom = vec![0u8; 0x2000];
/// rom[..8].copy_from_slice(&[0xAA, 0x01, 0x01, 0x00, 0x00, 0x00, 0x60, 0x10]);
/// rom[0x10..0x1C].copy_from_slice(b"\x00\x00\x60\x30\x07PARSECS");
/// let header = Ti99Header::read(&rom).unwrap();
/// assert_eq!(header.program_names(), Some(vec!["PARSECS".to_owned()]));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ti99Header {
    /// \>x001: the header's version.
    pub version: u8,
    /// \>x002: the number of programs, which few headers fill in.
    pub program_count: u8,
    /// \>x003: not used.
    pub unused: u8,
    /// \>x004: the list of routines the console runs at power-up, which a cartridge's ROM cannot
    /// have.
    pub power_up_list: u16,
    /// \>x006: the list of programs the console's menu offers.
    pub program_list: u16,
    /// \>x008: the list of device service routines.
    pub dsr_list: u16,
    /// \>x00A: the list of subprograms BASIC can `CALL`.
    pub subprogram_list: u16,
    /// \>x00C: the list of interrupt routines, which the console looks for in a peripheral card's
    /// ROM alone.
    pub interrupt_list: u16,
    /// \>x00E: a word no source documents.
    pub reserved: u16,
    /// The program list's entries, in the order its links give. Not part of the header's bytes:
    /// each sits where the link before it points, and [`Ti99Program::to_bytes`] gives it back.
    pub programs: Vec<Ti99Program>,
    /// Whether the program list ended with a link of >0000, rather than a link out of the file
    /// or back into the list. Not a field of the header.
    pub program_list_ends: bool,
}

/// An entry of a standard header's program list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ti99Program {
    /// Where the entry started in the file. Not a field of the entry.
    pub offset: u64,
    /// +0: the next entry's address, or >0000 for the last.
    pub link: u16,
    /// +2: where the program starts.
    pub address: u16,
    /// +5: the name the menu shows, as long as the byte at +4 says.
    pub name: Vec<u8>,
}

impl Ti99Program {
    /// The entry, exactly as it was read.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let len = u8::try_from(self.name.len()).expect("a name's length fits its byte");
        let mut bytes = Vec::with_capacity(ENTRY + self.name.len());
        bytes.extend_from_slice(&self.link.to_be_bytes());
        bytes.extend_from_slice(&self.address.to_be_bytes());
        bytes.push(len);
        bytes.extend_from_slice(&self.name);
        bytes
    }
}

impl HeaderReader for Ti99Header {
    /// Reads the standard header at the start of a cartridge's ROM or first GROM, the bytes from
    /// address >6000 on, and follows its program list through them. In an RPK, that is the file a
    /// `rom_socket` or a `grom_socket` uses, which the caller takes out of the ZIP file.
    ///
    /// The console checks only the >AA, and so does this. One byte is a weak check: a caller that
    /// does not already know the file is a TI-99/4A cartridge's should not take the header's word
    /// for it. A link is an address from >6000 on, and the walk stops at one that points out of the
    /// file or back at an entry it has read.
    fn read(file: &[u8]) -> Option<Self> {
        let b: &[u8; LEN] = file.get(..LEN)?.try_into().ok()?;
        if b[0] != FLAG {
            return None;
        }
        let word = |at: usize| u16::from_be_bytes([b[at], b[at + 1]]);
        let (programs, program_list_ends) = programs(file, word(6));
        Some(Ti99Header {
            version: b[1],
            program_count: b[2],
            unused: b[3],
            power_up_list: word(4),
            program_list: word(6),
            dsr_list: word(8),
            subprogram_list: word(10),
            interrupt_list: word(12),
            reserved: word(14),
            programs,
            program_list_ends,
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LEN);
        bytes.extend_from_slice(&[FLAG, self.version, self.program_count, self.unused]);
        for word in [
            self.power_up_list,
            self.program_list,
            self.dsr_list,
            self.subprogram_list,
            self.interrupt_list,
            self.reserved,
        ] {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
        bytes
    }
}

/// The program list from `first` on, and whether it ended with a link of >0000.
fn programs(file: &[u8], first: u16) -> (Vec<Ti99Program>, bool) {
    let mut programs = Vec::new();
    let mut seen = BTreeSet::new();
    let mut link = first;
    while link != 0 {
        let Some(at) = link.checked_sub(BASE).map(usize::from) else { return (programs, false) };
        let Some(entry) = file.get(at..at + ENTRY) else { return (programs, false) };
        let Some(name) = file.get(at + ENTRY..at + ENTRY + usize::from(entry[4])) else {
            return (programs, false);
        };
        if !seen.insert(at) {
            return (programs, false);
        }
        let next = u16::from_be_bytes([entry[0], entry[1]]);
        programs.push(Ti99Program {
            offset: at as u64,
            link: next,
            address: u16::from_be_bytes([entry[2], entry[3]]),
            name: name.to_vec(),
        });
        link = next;
    }
    (programs, true)
}

impl Ti99Header {
    /// The program list's names as text, in the list's order, without the spaces and NULs that pad
    /// them. `None` where the list does not end with a link of >0000, is empty, or has a name that
    /// is empty or not printable ASCII: a list that is not whole is not the menu the console shows.
    #[must_use]
    pub fn program_names(&self) -> Option<Vec<String>> {
        if !self.program_list_ends || self.programs.is_empty() {
            return None;
        }
        self.programs.iter().map(|program| ascii(unpadded(&program.name, b" \0"))).collect()
    }
}

/// What a caller has of a TI-99/4A cartridge, for the medium it describes: the standard header of
/// its ROM or first GROM, and, for a dump in an RPK, its `layout.xml`.
#[cfg(feature = "medium")]
#[derive(Debug, Clone, Copy, Default)]
pub struct Sources<'a> {
    /// The standard header, which gives the program names.
    pub header: Option<&'a Ti99Header>,
    /// The RPK's layout, which gives the board and the RAM a battery keeps.
    pub layout: Option<&'a RpkLayout>,
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::{Medium, Memory, MemoryType};

    use super::{RpkLayout, Sources, Ti99Header};
    use crate::headers::values::slug;

    /// The longest board name the page's schema takes.
    const PCB_MAX: usize = 32;

    /// The `ti-99-4a` medium a cartridge's header and its RPK layout describe, keys 8 and 9 as the
    /// page defines them.
    ///
    /// `programs` is the header's, where its program list is whole: see
    /// [`program_names`](Ti99Header::program_names). `pcb` is the layout's `<pcb type>`, where it
    /// is a name the page's schema takes.
    ///
    /// `save` comes from the layout alone: each socket that uses RAM marked `persistent` is an
    /// `sram` entry of the RAM's length, in the sockets' order. The page says an MBX cartridge's
    /// RAM is not kept, so an `mbx` board's save is `[]`, whatever its layout marks. `save` is
    /// left out where there is no layout, and where the layout is one MAME would refuse: no board,
    /// a socket using a resource it does not have, or a length it cannot read.
    impl From<Sources<'_>> for Medium {
        fn from(sources: Sources<'_>) -> Medium {
            let mut medium = Medium::new(slug("ti-99-4a"));
            if let Some(names) = sources.header.and_then(Ti99Header::program_names) {
                medium = medium.kind_key(8, names);
            }
            if let Some(layout) = sources.layout {
                let pcb = layout.pcb.as_deref().filter(|pcb| {
                    (1..=PCB_MAX).contains(&pcb.len())
                        && pcb.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
                });
                if let Some(pcb) = pcb {
                    medium = medium.kind_key(9, pcb);
                }
                medium = medium.save(save(layout));
            }
            medium
        }
    }

    /// The medium a standard header describes alone, with no RPK layout: `programs` only.
    impl From<&Ti99Header> for Medium {
        fn from(header: &Ti99Header) -> Medium {
            Medium::from(Sources { header: Some(header), layout: None })
        }
    }

    /// The RAM a battery keeps on the board, from the layout's sockets.
    fn save(layout: &RpkLayout) -> Option<Vec<Memory>> {
        let pcb = layout.pcb.as_deref()?;
        let mut chips = Vec::new();
        for socket in &layout.sockets {
            let uses = socket.uses.as_deref()?;
            let resource = layout.resources.iter().find(|resource| resource.id.as_deref() == Some(uses))?;
            if resource.element == "ram" && resource.ram_type.as_deref() == Some("persistent") {
                let size = resource.length_bytes().filter(|&size| size > 0)?;
                chips.push(Memory::new(MemoryType::Sram, size));
            }
        }
        if pcb == "mbx" {
            chips.clear();
        }
        Some(chips)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// An 8 KiB ROM with a standard header whose program list starts at `first`, and an entry at
    /// each of `entries`' addresses: its link and its name.
    fn rom(first: u16, entries: &[(u16, u16, &[u8])]) -> Vec<u8> {
        let mut rom = vec![0u8; 0x2000];
        rom[..8].copy_from_slice(&[FLAG, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        rom[6..8].copy_from_slice(&first.to_be_bytes());
        for &(at, link, name) in entries {
            let at = usize::from(at - BASE);
            rom[at..at + 2].copy_from_slice(&link.to_be_bytes());
            rom[at + 2..at + 4].copy_from_slice(&0x6100u16.to_be_bytes());
            rom[at + 4] = u8::try_from(name.len()).unwrap();
            rom[at + 5..at + 5 + name.len()].copy_from_slice(name);
        }
        rom
    }

    /// Every entry's bytes are the bytes at its offset.
    #[track_caller]
    fn programs_read_back(file: &[u8], header: &Ti99Header) {
        for program in &header.programs {
            let at = usize::try_from(program.offset).unwrap();
            assert_eq!(&file[at..at + program.to_bytes().len()], &program.to_bytes()[..]);
        }
    }

    #[test]
    fn a_header_follows_its_program_list() {
        let file = rom(0x6010, &[(0x6010, 0x6030, b"TI EXTENDED BASIC"), (0x6030, 0, b"TI BASIC  ")]);
        let header: Ti99Header = read_back(&file);
        assert_eq!((header.version, header.program_list, header.program_list_ends), (1, 0x6010, true));
        assert_eq!(header.programs.iter().map(|program| program.offset).collect::<Vec<_>>(), [0x10, 0x30]);
        programs_read_back(&file, &header);
        assert_eq!(header.program_names(), Some(vec!["TI EXTENDED BASIC".to_owned(), "TI BASIC".to_owned()]));
    }

    #[test]
    fn a_list_that_leaves_the_file_or_loops_is_not_whole() {
        let out = rom(0x6010, &[(0x6010, 0x9000, b"FIRST")]);
        let header: Ti99Header = read_back(&out);
        assert_eq!(
            (header.programs.len(), header.program_list_ends, header.program_names()),
            (1, false, None)
        );
        let looped = rom(0x6010, &[(0x6010, 0x6030, b"FIRST"), (0x6030, 0x6010, b"SECOND")]);
        let header: Ti99Header = read_back(&looped);
        assert_eq!((header.programs.len(), header.program_list_ends), (2, false));
        programs_read_back(&looped, &header);
        let below = rom(0x2000, &[]);
        assert!(!read_back::<Ti99Header>(&below).program_list_ends, "a link below >6000");
    }

    #[test]
    fn a_header_with_no_programs_lists_none() {
        let header: Ti99Header = read_back(&rom(0, &[]));
        assert_eq!(
            (header.programs.len(), header.program_list_ends, header.program_names()),
            (0, true, None)
        );
        let unprintable = rom(0x6010, &[(0x6010, 0, b"\x01\x02")]);
        assert_eq!(read_back::<Ti99Header>(&unprintable).program_names(), None);
    }

    #[test]
    fn what_is_not_a_standard_header_is_not_read() {
        assert_eq!(Ti99Header::read(&rom(0, &[])[..15]), None, "too short");
        let mut file = rom(0, &[]);
        file[0] = 0xAB;
        assert_eq!(Ti99Header::read(&file), None);
    }

    #[test]
    fn any_header_read_gives_its_bytes_back() {
        round_trips::<Ti99Header>(1000, |noise: &mut Noise| {
            let len = 0x400 + usize::from(noise.byte());
            let mut file = noise.bytes(len);
            file[0] = FLAG;
            // A list of a few entries, each linking to the next, the last to >0000.
            let mut at = 0x10 + usize::from(noise.byte() & 0x0F);
            file[6..8].copy_from_slice(&u16::try_from(at).unwrap().wrapping_add(BASE).to_be_bytes());
            for _ in 0..noise.byte() & 3 {
                let next = at + 5 + usize::from(file[at + 4]) + usize::from(noise.byte() & 7);
                file[at..at + 2]
                    .copy_from_slice(&u16::try_from(next).unwrap().wrapping_add(BASE).to_be_bytes());
                at = next;
            }
            file[at..at + 2].copy_from_slice(&[0, 0]);
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::{Medium, Memory, MemoryType};

        use super::rom;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::ti99::{RpkLayout, Sources, Ti99Header};
        use crate::headers::values::slug;

        fn medium(sources: Sources<'_>) -> Medium {
            let medium = Medium::from(sources);
            conforms(&medium);
            medium
        }

        /// A layout with this board, a GROM socket, and RAM in a `ram_socket` of this length and
        /// type where there is one.
        fn layout(pcb: &str, ram: Option<(&str, &str)>) -> Vec<u8> {
            let ram_resource = ram.map_or(String::new(), |(length, kind)| {
                format!(r#"<ram id="ram" length="{length}" type="{kind}" file="ram.nv"/>"#)
            });
            let ram_socket = if ram.is_some() { r#"<socket id="ram_socket" uses="ram"/>"# } else { "" };
            format!(
                r#"<?xml version="1.0" encoding="utf-8"?>
<romset version="1.0">
  <resources>
    <rom id="gromimage" file="g.bin"/>
    {ram_resource}
  </resources>
  <configuration>
    <pcb type="{pcb}">
      <socket id="grom_socket" uses="gromimage"/>
      {ram_socket}
    </pcb>
  </configuration>
</romset>
"#
            )
            .into_bytes()
        }

        #[test]
        fn the_mini_memory_gives_the_pages_example() {
            let layout: RpkLayout = read_back(&layout("minimem", Some(("4096", "persistent"))));
            let expected = Medium::new(slug("ti-99-4a"))
                .memory(Memory::new(MemoryType::Sram, 4096))
                .kind_key(9, "minimem");
            assert_eq!(medium(Sources { header: None, layout: Some(&layout) }), expected);
        }

        #[test]
        fn a_header_and_a_layout_together_give_both() {
            let header: Ti99Header = read_back(&rom(0x6010, &[(0x6010, 0, b"TI EXTENDED BASIC")]));
            let layout: RpkLayout = read_back(&layout("paged", None));
            let both = medium(Sources { header: Some(&header), layout: Some(&layout) });
            let expected = Medium::new(slug("ti-99-4a"))
                .save(vec![])
                .kind_key(8, vec!["TI EXTENDED BASIC"])
                .kind_key(9, "paged");
            assert_eq!(both, expected);
            // A header alone says nothing of the board or its save.
            let alone = Medium::from(&header);
            conforms(&alone);
            assert_eq!(alone, Medium::new(slug("ti-99-4a")).kind_key(8, vec!["TI EXTENDED BASIC"]));
        }

        #[test]
        fn ram_a_battery_does_not_keep_is_no_save() {
            let super_space: RpkLayout = read_back(&layout("super", Some(("32k", "persistent"))));
            let save = medium(Sources { header: None, layout: Some(&super_space) }).save;
            assert_eq!(save, Some(vec![Memory::new(MemoryType::Sram, 32_768)]));
            let volatile: RpkLayout = read_back(&layout("super", Some(("32k", "volatile"))));
            assert_eq!(medium(Sources { header: None, layout: Some(&volatile) }).save, Some(vec![]));
            // The page says an MBX cartridge's RAM is not kept.
            let mbx: RpkLayout = read_back(&layout("mbx", Some(("1024", "persistent"))));
            assert_eq!(medium(Sources { header: None, layout: Some(&mbx) }).save, Some(vec![]));
        }

        #[test]
        fn a_layout_mame_would_refuse_says_nothing_of_its_save() {
            let unreadable: RpkLayout = read_back(&layout("minimem", Some(("4 KiB", "persistent"))));
            assert_eq!(medium(Sources { header: None, layout: Some(&unreadable) }).save, None);
            let mut missing = layout("minimem", Some(("4096", "persistent")));
            let at = missing.windows(10).position(|window| window == b"uses=\"ram\"").unwrap();
            missing[at + 6..at + 9].copy_from_slice(b"xyz");
            let missing: RpkLayout = read_back(&missing);
            assert_eq!(medium(Sources { header: None, layout: Some(&missing) }).save, None);
            // A board name the schema does not take is left out, and the save still reads.
            let odd: RpkLayout = read_back(&layout("Paged", None));
            let odd = medium(Sources { header: None, layout: Some(&odd) });
            assert_eq!((odd.kind_keys.get(&9), odd.save), (None, Some(vec![])));
        }
    }
}
