//! Builds the files a Wii writes, for the tests of both crates that read them.
//!
//! The exports people share are their uploaders', so none is vendored. What one looks like is stated
//! here instead, sealed under the key every Wii shares, and `wii_corpus` runs the reader against the
//! real ones where they lie.

// Each test crate that takes this in uses some of it.
#![allow(dead_code)]

use aes::Aes128;
use aes::cipher::{BlockCipherEncrypt as _, KeyInit as _};
use md5::{Digest as _, Md5};

const KEY: [u8; 16] =
    [0xAB, 0x01, 0xB9, 0xD8, 0xE1, 0x62, 0x2B, 0x08, 0xAF, 0xBA, 0xD8, 0x4D, 0xBF, 0xC2, 0xA5, 0x5D];
const HEADER_IV: [u8; 16] =
    [0x21, 0x67, 0x12, 0xE6, 0xAA, 0x1F, 0x68, 0x9F, 0x95, 0xC5, 0xA2, 0x23, 0x24, 0xDC, 0x6A, 0x98];
const MD5_BLANK: [u8; 16] =
    [0x0E, 0x65, 0x37, 0x81, 0x99, 0xBE, 0x45, 0x17, 0xAB, 0x06, 0xEC, 0x22, 0x45, 0x1A, 0x57, 0x93];

/// A disc game's title, Super Mario Galaxy's, and a download's, Super Metroid's.
pub const DISC: u64 = 0x0001_0000_524D_4745;
pub const DOWNLOAD: u64 = 0x0001_0001_4A41_5645;

/// One record of an export: a file (type 1) or a directory (type 2).
pub struct Record<'a> {
    pub name: &'a str,
    pub kind: u8,
    pub permissions: u8,
    pub attributes: u8,
    pub data: &'a [u8],
}

pub fn file<'a>(name: &'a str, data: &'a [u8]) -> Record<'a> {
    Record { name, kind: 1, permissions: 0x3C, attributes: 0, data }
}

pub fn directory(name: &str) -> Record<'_> {
    Record { name, kind: 2, permissions: 0x3C, attributes: 0, data: &[] }
}

fn seal(iv: [u8; 16], bytes: &mut [u8]) {
    let cipher = Aes128::new(&KEY.into());
    let mut previous = iv;
    for block in bytes.as_chunks_mut::<16>().0 {
        for (byte, before) in block.iter_mut().zip(previous) {
            *byte ^= before;
        }
        let mut sealed = (*block).into();
        cipher.encrypt_block(&mut sealed);
        *block = sealed.into();
        previous = *block;
    }
}

/// A `banner.bin` with one icon frame, listing the save by these two lines. The banner is all one
/// colour and the icon another: opaque red and opaque blue.
pub fn banner(title: &str, subtitle: &str) -> Vec<u8> {
    let mut out = vec![0u8; 0x72A0];
    out[..4].copy_from_slice(b"WIBN");
    for (at, line) in [(0x20, title), (0x60, subtitle)] {
        for (nth, unit) in line.encode_utf16().enumerate() {
            out[at + nth * 2..at + nth * 2 + 2].copy_from_slice(&unit.to_be_bytes());
        }
    }
    for (range, pixel) in [(0xA0..0x60A0, 0xFC00u16), (0x60A0..0x72A0, 0x801F)] {
        for pair in out[range].as_chunks_mut::<2>().0 {
            *pair = pixel.to_be_bytes();
        }
    }
    out
}

/// The `data.bin` a console exports: the header holding `banner`, the plain header, the records,
/// and room for the certificates, which nothing here reads.
pub fn export(title_id: u64, banner: &[u8], records: &[Record<'_>]) -> Vec<u8> {
    let mut header = vec![0u8; 0xF0C0];
    header[..8].copy_from_slice(&title_id.to_be_bytes());
    header[0x08..0x0C].copy_from_slice(&u32::try_from(banner.len()).unwrap().to_be_bytes());
    header[0x0C] = 0x34;
    header[0x0E..0x1E].copy_from_slice(&MD5_BLANK);
    header[0x20..0x20 + banner.len()].copy_from_slice(banner);
    let md5 = Md5::digest(&header);
    header[0x0E..0x1E].copy_from_slice(&md5);
    seal(HEADER_IV, &mut header);

    let mut files = Vec::new();
    for (nth, record) in records.iter().enumerate() {
        let iv = [u8::try_from(nth).unwrap() + 1; 16];
        let mut head = vec![0u8; 0x80];
        head[..4].copy_from_slice(&0x03AD_F17Eu32.to_be_bytes());
        head[0x04..0x08].copy_from_slice(&u32::try_from(record.data.len()).unwrap().to_be_bytes());
        head[0x08..0x0B].copy_from_slice(&[record.permissions, record.attributes, record.kind]);
        head[0x0B..0x0B + record.name.len()].copy_from_slice(record.name.as_bytes());
        head[0x50..0x60].copy_from_slice(&iv);
        files.extend(head);
        let mut data = record.data.to_vec();
        // Padding a reader that cuts the file to its size never sees.
        data.resize(data.len().next_multiple_of(0x40), 0xEE);
        seal(iv, &mut data);
        files.extend(data);
    }

    let mut backup = vec![0u8; 0x80];
    let total = u32::try_from(0x80 + files.len() + 0x340).unwrap();
    backup[..8].copy_from_slice(&[0, 0, 0, 0x70, b'B', b'k', 0, 1]);
    backup[0x0C..0x10].copy_from_slice(&u32::try_from(records.len()).unwrap().to_be_bytes());
    backup[0x10..0x14].copy_from_slice(&u32::try_from(files.len()).unwrap().to_be_bytes());
    backup[0x1C..0x20].copy_from_slice(&total.to_be_bytes());
    backup[0x60..0x68].copy_from_slice(&title_id.to_be_bytes());

    [header, backup, files, vec![0u8; 0x340]].concat()
}

/// One record of Dolphin's `fst.bin`: a name, how many records it holds, whether it is a file, and
/// the owner's, the group's and everyone else's access.
pub fn fst_record(name: &str, children: u32, is_file: bool, modes: [u8; 3], attribute: u8) -> [u8; 32] {
    let mut out = [0u8; 32];
    out[..name.len()].copy_from_slice(name.as_bytes());
    out[12..16].copy_from_slice(&0x1000u32.to_be_bytes());
    out[16..18].copy_from_slice(&1u16.to_be_bytes());
    out[18] = u8::from(is_file);
    out[19..22].copy_from_slice(&modes);
    out[22] = attribute;
    out[28..32].copy_from_slice(&children.to_be_bytes());
    out
}

/// The `fst.bin` of a NAND holding Super Mario Galaxy's save: `banner.bin`, `a:b.dat` with an
/// attribute, and an empty directory `replay`, beside a `sys` directory of the console's own.
pub fn fst() -> Vec<u8> {
    let open = [3, 3, 0];
    [
        fst_record("/", 2, false, [0, 1, 1], 0),
        fst_record("sys", 1, false, open, 0),
        fst_record("uid.sys", 0, true, open, 0),
        fst_record("title", 1, false, [3, 3, 1], 0),
        fst_record("00010000", 1, false, [3, 3, 1], 0),
        fst_record("524d4745", 2, false, [3, 3, 1], 0),
        fst_record("content", 0, false, open, 0),
        fst_record("data", 3, false, [3, 0, 0], 0),
        fst_record("banner.bin", 0, true, [3, 1, 0], 0),
        fst_record("a:b.dat", 0, true, open, 1),
        fst_record("replay", 0, false, open, 0),
    ]
    .concat()
}
