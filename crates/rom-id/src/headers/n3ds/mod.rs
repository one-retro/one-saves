//! Nintendo 3DS: a card image's NCSD header and card info, its first partition's NCCH header, the
//! ExHeader after that, and the SMDH icon file, and the
//! [`3ds`](https://docs.1retro.com/specifications/media/3ds/) medium they describe. The module is
//! `n3ds` because a Rust name cannot start with a digit.
//!
//! A card image opens with an [`NcsdHeader`], which describes the card, and its card info after
//! it. Its first partition is an NCCH, the game itself, whose [`NcchHeader`] names the title. A
//! title from the eShop is that NCCH alone. The two headers are plain. The [`ExHeader`] after the
//! NCCH header, and the [`Smdh`], a file in the NCCH's ExeFS, are encrypted with keys the console
//! holds, so their readers take bytes a tool has already decrypted. This crate holds no key.
//!
//! The headers sit in different places, and some of them may be missing, so the medium comes from
//! a `Sources` that names each one there is.
//!
//! Every field is little-endian. 3dbrew is the reference for the
//! [NCSD](https://www.3dbrew.org/wiki/NCSD), the [NCCH](https://www.3dbrew.org/wiki/NCCH), the
//! [ExHeader](https://www.3dbrew.org/wiki/NCCH/Extended_Header) and the
//! [SMDH](https://www.3dbrew.org/wiki/SMDH). GodMode9's, Citra's and makerom's structures settle
//! where 3dbrew leaves a run of bytes unsplit.

mod exheader;
#[cfg(feature = "medium")]
mod medium;
mod ncch;
mod ncsd;
mod smdh;
#[cfg(test)]
mod tests;

pub use exheader::{CodeSegment, ExHeader};
#[cfg(feature = "medium")]
pub use medium::Sources;
pub use ncch::{NcchHeader, NcchLocation, NcchRegion};
pub use ncsd::{CardInfo, CardKind, NcsdHeader, NcsdPartition};
pub use smdh::{Smdh, SmdhTitle};

/// Where an NCSD's and an NCCH's four-byte magic sits, after the RSA signature.
const MAGIC_AT: usize = 0x100;

/// The media unit an NCSD measures in, `$200 << n`. 3dbrew gives it as a u32, so `None` for an
/// `n` past what one holds.
fn media_unit(n: u8) -> Option<u64> {
    (n <= 22).then(|| 0x200 << n)
}

/// A header's bytes, taken from the front one field at a time, little-endian.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    /// The next `N` bytes. The reader checks the header's length before it takes any.
    fn bytes<const N: usize>(&mut self) -> [u8; N] {
        let bytes: &'a [u8] = self.0;
        let (field, rest) = bytes.split_first_chunk::<N>().expect("the reader checked the header's length");
        self.0 = rest;
        *field
    }

    fn u8(&mut self) -> u8 {
        self.bytes::<1>()[0]
    }

    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.bytes())
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.bytes())
    }

    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.bytes())
    }

    fn u16s<const N: usize>(&mut self) -> [u16; N] {
        std::array::from_fn(|_| self.u16())
    }

    fn u64s<const N: usize>(&mut self) -> [u64; N] {
        std::array::from_fn(|_| self.u64())
    }
}

/// A header's bytes, put back one field at a time, little-endian.
struct Out(Vec<u8>);

impl Out {
    fn bytes(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.extend_from_slice(bytes);
        self
    }

    fn u16(&mut self, value: u16) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    fn u32(&mut self, value: u32) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    fn u64(&mut self, value: u64) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    fn u16s(&mut self, values: &[u16]) -> &mut Self {
        values.iter().fold(self, |out, &value| out.u16(value))
    }

    fn u64s(&mut self, values: &[u64]) -> &mut Self {
        values.iter().fold(self, |out, &value| out.u64(value))
    }
}
