//! A MAME RPK's `layout.xml`: the board a TI-99/4A cartridge is built on, and what each of its
//! sockets holds.
//!
//! An RPK is a ZIP file of the cartridge's dumps and a `layout.xml` that names the board, in a
//! `<pcb type>`, and maps each of its sockets to a ROM file or to RAM. RAM a battery keeps is marked
//! `type="persistent"`. MAME's `rpk.cpp` reads it, and this reads what it reads. The crate has no
//! XML library, and a layout needs only elements and their attributes, so `headers::xml`, the small
//! and strict reader the Wii U's `meta.xml` is read with too, reads those.

use crate::headers::{HeaderReader, xml};

/// The root element a layout has.
const ROMSET: &str = "romset";

/// An RPK's `layout.xml`, its bytes as they were and the parts of it MAME reads.
///
/// ```
/// use rom_id::headers::{HeaderReader, ti99::RpkLayout};
///
/// let xml = br#"<romset><resources><rom id="g" file="g.bin"/></resources>
/// <configuration><pcb type="standard"><socket id="grom_socket" uses="g"/></pcb></configuration></romset>"#;
/// let layout = RpkLayout::read(xml).unwrap();
/// assert_eq!(layout.pcb.as_deref(), Some("standard"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpkLayout {
    /// The file's bytes, every one of them, which [`to_bytes`](HeaderReader::to_bytes) gives
    /// back. The fields after it are read from them.
    pub xml: Vec<u8>,
    /// `<romset><configuration><pcb type>`: the board, by MAME's name for it.
    pub pcb: Option<String>,
    /// `<romset><resources>`'s children, in the file's order: the ROM files and the RAM.
    pub resources: Vec<RpkResource>,
    /// The `<pcb>`'s `<socket>` children, in the file's order.
    pub sockets: Vec<RpkSocket>,
}

/// A resource a layout lists: a ROM file or RAM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpkResource {
    /// The element's name: `rom` or `ram`.
    pub element: String,
    /// `id`: the name a socket uses it by.
    pub id: Option<String>,
    /// `file`: a ROM's file in the ZIP file, or the file MAME keeps persistent RAM in.
    pub file: Option<String>,
    /// `length`: RAM's length, in bytes or with a `k` or `m` after it.
    pub length: Option<String>,
    /// `type`: `persistent` for RAM a battery keeps, and `volatile` or nothing for the rest.
    pub ram_type: Option<String>,
}

/// A socket on a layout's board: its name, and the resource it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpkSocket {
    /// `id`: the socket, such as `rom_socket`, `grom_socket` or `ram_socket`.
    pub id: Option<String>,
    /// `uses`: the `id` of the resource in it.
    pub uses: Option<String>,
}

impl RpkResource {
    /// RAM's length in bytes, read as MAME reads it: a number, and a `k` or an `m`, in either
    /// case, for KiB or MiB. `None` where there is no length, or MAME could not read it.
    #[must_use]
    pub fn length_bytes(&self) -> Option<u64> {
        let length = self.length.as_deref()?.trim_start();
        let digits = length.find(|c: char| !c.is_ascii_digit()).unwrap_or(length.len());
        let number: u64 = length[..digits].parse().ok()?;
        let unit = match &length[digits..] {
            "" => 1,
            "k" | "K" => 1024,
            "m" | "M" => 1024 * 1024,
            _ => return None,
        };
        number.checked_mul(unit)
    }
}

impl HeaderReader for RpkLayout {
    /// Reads an RPK's `layout.xml`, which the caller takes out of the ZIP file.
    ///
    /// The file has to be UTF-8 and XML as far as `headers::xml` reads it, with a `<romset>` at its
    /// root. That reader is strict: a DOCTYPE, CDATA, text beside an element, or a name or an
    /// attribute XML does not allow is refused. The rest MAME requires, a board and its sockets,
    /// is read where it is there.
    fn read(file: &[u8]) -> Option<Self> {
        let root = xml::parse(std::str::from_utf8(file).ok()?)?;
        if root.name != ROMSET {
            return None;
        }
        let attribute = |element: &xml::Element, name: &str| element.attribute(name).map(str::to_owned);
        let resources = root
            .child("resources")
            .map(|resources| {
                resources
                    .children()
                    .iter()
                    .map(|resource| RpkResource {
                        element: resource.name.clone(),
                        id: attribute(resource, "id"),
                        file: attribute(resource, "file"),
                        length: attribute(resource, "length"),
                        ram_type: attribute(resource, "type"),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let pcb = root.child("configuration").and_then(|configuration| configuration.child("pcb"));
        let sockets = pcb
            .map(|pcb| {
                pcb.children()
                    .iter()
                    .filter(|socket| socket.name == "socket")
                    .map(|socket| RpkSocket { id: attribute(socket, "id"), uses: attribute(socket, "uses") })
                    .collect()
            })
            .unwrap_or_default();
        Some(RpkLayout {
            xml: file.to_vec(),
            pcb: pcb.and_then(|pcb| attribute(pcb, "type")),
            resources,
            sockets,
        })
    }

    fn offset(&self) -> u64 {
        0
    }

    fn to_bytes(&self) -> Vec<u8> {
        self.xml.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// A layout for the Mini Memory's board, written by hand.
    const MINI_MEMORY: &[u8] = br#"<?xml version="1.0" encoding="utf-8"?>
<romset version="1.0">
   <resources>
      <rom id="gromimage" file="grom.bin"/>
      <rom id="romimage" file="rom.bin"/>
      <ram id="ram" file="minimem.nv" length="4k" type="persistent"/>
   </resources>
   <configuration>
      <pcb type="minimem">
         <socket id="grom_socket" uses="gromimage"/>
         <socket id="rom_socket" uses="romimage"/>
         <socket id="ram_socket" uses="ram"/>
      </pcb>
   </configuration>
</romset>
"#;

    #[test]
    fn a_layout_reads_its_board_resources_and_sockets() {
        let layout: RpkLayout = read_back(MINI_MEMORY);
        assert_eq!(layout.pcb.as_deref(), Some("minimem"));
        assert_eq!(layout.resources.len(), 3);
        let ram = &layout.resources[2];
        assert_eq!(
            (ram.element.as_str(), ram.id.as_deref(), ram.ram_type.as_deref()),
            ("ram", Some("ram"), Some("persistent"))
        );
        assert_eq!(ram.length_bytes(), Some(4096));
        let sockets: Vec<_> = layout.sockets.iter().map(|socket| socket.id.as_deref().unwrap()).collect();
        assert_eq!(sockets, ["grom_socket", "rom_socket", "ram_socket"]);
    }

    #[test]
    fn a_length_reads_as_mame_reads_it() {
        let length = |text: &str| {
            RpkResource {
                element: "ram".into(),
                id: None,
                file: None,
                length: Some(text.into()),
                ram_type: None,
            }
            .length_bytes()
        };
        assert_eq!(length("32768"), Some(32_768));
        assert_eq!((length("32K"), length("1m")), (Some(32_768), Some(1 << 20)));
        assert_eq!(length("4 KiB"), None);
        assert_eq!(length("x"), None);
    }

    #[test]
    fn what_is_not_a_layout_is_not_read() {
        assert_eq!(RpkLayout::read(b"<layout><pcb type='standard'/></layout>"), None, "no romset");
        assert_eq!(RpkLayout::read(b"<romset><resources></romset>"), None, "not well-formed");
        assert_eq!(RpkLayout::read(b"PK\x03\x04"), None, "the ZIP file, not its layout");
        assert_eq!(RpkLayout::read(b"<romset>\xFF</romset>"), None, "not UTF-8");
        // What the shared reader refuses, as the Wii U's `meta.xml` reader always did.
        assert_eq!(RpkLayout::read(b"<!DOCTYPE romset><romset/>"), None, "a DOCTYPE");
        assert_eq!(
            RpkLayout::read(b"<romset><resources/>text<configuration/></romset>"),
            None,
            "text beside elements"
        );
        assert_eq!(
            RpkLayout::read(b"<romset><pcb type='a' type='b'/></romset>"),
            None,
            "an attribute given twice"
        );
        assert_eq!(RpkLayout::read(b"<romset/>\0"), None, "a NUL after the root");
    }

    #[test]
    fn any_layout_read_gives_its_bytes_back() {
        round_trips::<RpkLayout>(500, |noise: &mut Noise| {
            let quote = if noise.byte() & 1 == 0 { '"' } else { '\'' };
            let pcb = ["standard", "paged378", "minimem", "mbx", "super"][usize::from(noise.byte()) % 5];
            let length = noise.next() % 65_536;
            let space = " ".repeat(usize::from(noise.byte() & 3));
            let comment = if noise.byte() & 1 == 0 { "<!-- made by hand -->" } else { "" };
            format!(
                "<romset{space}>{comment}<resources><ram id={quote}r{quote} length={quote}{length}{quote}/></resources>\
                 <configuration><pcb type={quote}{pcb}{quote}><socket id={quote}ram_socket{quote} uses={quote}r{quote}/>\
                 </pcb></configuration></romset>"
            )
            .into_bytes()
        });
    }
}
