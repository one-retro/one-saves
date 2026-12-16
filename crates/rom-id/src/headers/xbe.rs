//! Xbox: the certificate in `default.xbe`, and the
//! [`xbox`](https://docs.1retro.com/specifications/media/xbox/) medium it describes.
//!
//! An Xbox disc starts its game from `default.xbe`. The executable's image header, at its start,
//! gives the address it loads at and the address of its certificate. The certificate describes
//! the release: the title id, the title, the regions it plays in, the disc's number and the
//! version. It sits among the headers, which load at the base address, so its offset in the file
//! is its address less the base. All of it is little-endian.
//!
//! The file is one of its own on the disc. The caller takes it out.
//!
//! [Cxbx-Reloaded's `Xbe.h`](https://github.com/Cxbx-Reloaded/Cxbx-Reloaded/blob/master/src/common/xbe/Xbe.h)
//! is the reference for every field, and [xboxdevwiki](https://xboxdevwiki.net/Xbe) for the image
//! header.

use super::HeaderReader;

/// The four bytes an XBE opens with.
const MAGIC: &[u8; 4] = b"XBEH";
/// Where the image header gives the base address.
const BASE_ADDRESS: usize = 0x104;
/// Where the image header gives the size of the headers.
const SIZE_OF_HEADERS: usize = 0x108;
/// Where the image header gives the certificate's address.
const CERTIFICATE_ADDRESS: usize = 0x118;
/// The certificate's fields that every XBE has, up to and including the signature key. The
/// alternate signature keys, and the fields later XDKs added after them, come after.
const FIXED: usize = 0xD0;

/// The certificate in an XBE.
///
/// ```
/// use rom_id::headers::{HeaderReader, xbe::XbeCertificate};
///
/// // An image header that loads at $10000 and puts the certificate at $10180.
/// let mut xbe = vec![0u8; 0x400];
/// xbe[..4].copy_from_slice(b"XBEH");
/// xbe[0x104..0x108].copy_from_slice(&0x1_0000u32.to_le_bytes());
/// xbe[0x108..0x10C].copy_from_slice(&0x400u32.to_le_bytes());
/// xbe[0x118..0x11C].copy_from_slice(&0x1_0180u32.to_le_bytes());
/// xbe[0x180..0x184].copy_from_slice(&0x1D0u32.to_le_bytes());
/// xbe[0x188..0x18C].copy_from_slice(&0x4541_0017u32.to_le_bytes());
/// let certificate = XbeCertificate::read(&xbe).unwrap();
/// assert_eq!((certificate.offset, certificate.title_id), (0x180, 0x4541_0017));
/// assert_eq!(certificate.title_id_text(), Some("EA-023".to_string()));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XbeCertificate {
    /// Where the certificate sat in the file: its address less the base address, both from the
    /// image header. Not a field of the certificate.
    pub offset: u64,
    /// $000: the certificate's size in bytes, which says how many of the later fields it has.
    pub size: u32,
    /// $004: when it was made, in seconds since 1970.
    pub time_date: u32,
    /// $008: the title id: two letters naming the publisher in its high 16 bits, and the game's
    /// number in its low 16.
    pub title_id: u32,
    /// $00C: the title, 40 characters of UTF-16, padded with NULs.
    pub title_name: [u16; 40],
    /// $05C: the other title ids whose saves and content the game may read, 0 where unused.
    pub alternate_title_ids: [u32; 16],
    /// $09C: the media the game may run from.
    pub allowed_media: u32,
    /// $0A0: the regions the game plays in, a bit each.
    pub game_region: u32,
    /// $0A4: the game's ratings.
    pub game_ratings: u32,
    /// $0A8: the disc's number.
    pub disc_number: u32,
    /// $0AC: the version.
    pub version: u32,
    /// $0B0: the LAN key, which System Link uses.
    pub lan_key: [u8; 16],
    /// $0C0: the signature key, from which the key that signs a save is derived.
    pub signature_key: [u8; 16],
    /// $0D0 to the end [`size`](XbeCertificate::size) gives: the sixteen alternate signature keys,
    /// and in later XDKs the original certificate size, the online service id, the security flags
    /// and a code encryption key. How many of them there are goes by the XDK, so they are kept as
    /// bytes.
    pub rest: Vec<u8>,
}

impl HeaderReader for XbeCertificate {
    /// Reads the certificate out of an XBE: the magic has to be there, and the certificate, as
    /// long as its size says and at least as long as every XBE's, inside the headers and the file.
    fn read(file: &[u8]) -> Option<Self> {
        if file.get(..4)? != MAGIC {
            return None;
        }
        let base = le32(file, BASE_ADDRESS)?;
        let headers = usize::try_from(le32(file, SIZE_OF_HEADERS)?).ok()?;
        let at = usize::try_from(le32(file, CERTIFICATE_ADDRESS)?.checked_sub(base)?).ok()?;
        let size = le32(file, at)?;
        let len = usize::try_from(size).ok()?;
        let end = at.checked_add(len)?;
        if len < FIXED || end > headers.min(file.len()) {
            return None;
        }
        let c = &file[at..end];
        let words = |from: usize| c[from..].as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w));
        let mut title_name = [0u16; 40];
        for (unit, pair) in title_name.iter_mut().zip(c[0x0C..0x5C].as_chunks::<2>().0) {
            *unit = u16::from_le_bytes(*pair);
        }
        let mut alternate_title_ids = [0u32; 16];
        for (id, word) in alternate_title_ids.iter_mut().zip(words(0x5C)) {
            *id = word;
        }
        Some(XbeCertificate {
            offset: at as u64,
            size,
            time_date: le32(c, 0x04)?,
            title_id: le32(c, 0x08)?,
            title_name,
            alternate_title_ids,
            allowed_media: le32(c, 0x9C)?,
            game_region: le32(c, 0xA0)?,
            game_ratings: le32(c, 0xA4)?,
            disc_number: le32(c, 0xA8)?,
            version: le32(c, 0xAC)?,
            lan_key: c[0xB0..0xC0].try_into().ok()?,
            signature_key: c[0xC0..0xD0].try_into().ok()?,
            rest: c[FIXED..].to_vec(),
        })
    }

    fn offset(&self) -> u64 {
        self.offset
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(FIXED + self.rest.len());
        for word in [self.size, self.time_date, self.title_id] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        for unit in self.title_name {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        for word in self.alternate_title_ids.iter().chain(&[
            self.allowed_media,
            self.game_region,
            self.game_ratings,
            self.disc_number,
            self.version,
        ]) {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes.extend_from_slice(&self.lan_key);
        bytes.extend_from_slice(&self.signature_key);
        bytes.extend_from_slice(&self.rest);
        bytes
    }
}

impl XbeCertificate {
    /// The title as text: UTF-16 up to its first NUL. `None` where that is nothing, or is not
    /// UTF-16.
    #[must_use]
    pub fn title(&self) -> Option<String> {
        let end = self.title_name.iter().position(|&unit| unit == 0).unwrap_or(self.title_name.len());
        String::from_utf16(&self.title_name[..end]).ok().filter(|title| !title.is_empty())
    }

    /// The title id as the Xbox shows it: the publisher's two letters, a hyphen, and the game's
    /// number in three decimal digits or more, as in `EA-023`. `None` where the high bytes are
    /// not two capital letters or digits.
    #[must_use]
    pub fn title_id_text(&self) -> Option<String> {
        let [a, b, high, low] = self.title_id.to_be_bytes();
        let letter = |byte: u8| byte.is_ascii_uppercase() || byte.is_ascii_digit();
        (letter(a) && letter(b))
            .then(|| format!("{}{}-{:03}", char::from(a), char::from(b), u16::from_be_bytes([high, low])))
    }
}

/// A little-endian 32-bit number at `at`, where `bytes` reach that far.
fn le32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;

    use super::XbeCertificate;
    use crate::headers::values::{slug, slug_set};

    /// The game region's bits, as the `xbox` page names them.
    const REGIONS: [(u32, &str); 4] = [
        (0x0000_0001, "north-america"),
        (0x0000_0002, "japan"),
        (0x0000_0004, "rest-of-world"),
        (0x8000_0000, "manufacturing"),
    ];

    /// The `xbox` medium a certificate describes, keys 8 to 13 as the page defines them.
    ///
    /// `title_id` is left out where it is 0, which is no title. `version` and `disc_number` are the
    /// numbers the certificate holds. `alternate_title_ids` leaves out the unused zeros, and is
    /// left out where every one is. A disc keeps no save and has no clock, so `save` and `clock`
    /// are absent.
    impl From<&XbeCertificate> for Medium {
        fn from(certificate: &XbeCertificate) -> Medium {
            let mut medium = Medium::new(slug("xbox"));
            if certificate.title_id != 0 {
                medium = medium.kind_key(8, certificate.title_id);
            }
            if let Some(title) = certificate.title() {
                medium = medium.kind_key(9, title);
            }
            medium = medium.kind_key(10, certificate.version).kind_key(11, certificate.disc_number);
            let regions = REGIONS.iter().filter(|(bit, _)| certificate.game_region & bit != 0);
            if let Some(regions) = slug_set(regions.map(|&(_, region)| region)) {
                medium = medium.kind_key(12, regions);
            }
            let alternates: Vec<u32> =
                certificate.alternate_title_ids.iter().copied().filter(|&id| id != 0).collect();
            if !alternates.is_empty() {
                medium = medium.kind_key(13, alternates);
            }
            medium
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headers::testing::{Noise, read_back, round_trips};

    /// An XBE with an image header that loads at $10000, and a certificate of `size` bytes at
    /// `at`, with this title id, title, regions and alternate title ids.
    pub(super) fn xbe(
        at: usize,
        size: u32,
        title_id: u32,
        title: &str,
        region: u32,
        alternates: &[u32],
    ) -> Vec<u8> {
        let mut file = vec![0u8; at + size as usize + 0x40];
        file[..4].copy_from_slice(MAGIC);
        file[BASE_ADDRESS..BASE_ADDRESS + 4].copy_from_slice(&0x1_0000u32.to_le_bytes());
        let headers = u32::try_from(file.len()).unwrap();
        file[SIZE_OF_HEADERS..SIZE_OF_HEADERS + 4].copy_from_slice(&headers.to_le_bytes());
        let address = 0x1_0000 + u32::try_from(at).unwrap();
        file[CERTIFICATE_ADDRESS..CERTIFICATE_ADDRESS + 4].copy_from_slice(&address.to_le_bytes());
        let c = &mut file[at..];
        c[..4].copy_from_slice(&size.to_le_bytes());
        c[4..8].copy_from_slice(&0x3C00_0000u32.to_le_bytes());
        c[8..12].copy_from_slice(&title_id.to_le_bytes());
        for (n, unit) in title.encode_utf16().enumerate() {
            c[0x0C + 2 * n..0x0E + 2 * n].copy_from_slice(&unit.to_le_bytes());
        }
        for (n, id) in alternates.iter().enumerate() {
            c[0x5C + 4 * n..0x60 + 4 * n].copy_from_slice(&id.to_le_bytes());
        }
        c[0xA0..0xA4].copy_from_slice(&region.to_le_bytes());
        c[0xA8..0xAC].copy_from_slice(&1u32.to_le_bytes());
        c[0xB0..0xD0].copy_from_slice(&[0x5A; 32]);
        file
    }

    #[test]
    fn the_certificate_is_where_its_address_says() {
        let file = xbe(0x178, 0x1EC, 0x4541_0017, "Example Title", 0x05, &[0x4541_0018]);
        let certificate: XbeCertificate = read_back(&file);
        assert_eq!((certificate.offset, certificate.size), (0x178, 0x1EC));
        assert_eq!(certificate.title().as_deref(), Some("Example Title"));
        assert_eq!(certificate.title_id_text().as_deref(), Some("EA-023"));
        assert_eq!(certificate.alternate_title_ids[..2], [0x4541_0018, 0]);
        assert_eq!(certificate.rest.len(), 0x1EC - 0xD0);
        assert_eq!(certificate.disc_number, 1);
    }

    #[test]
    fn an_early_certificate_ends_where_its_size_says() {
        let certificate: XbeCertificate = read_back(&xbe(0x180, 0x1D0, 0x4D53_0004, "Halo", 0x07, &[]));
        assert_eq!(certificate.rest.len(), 0x100, "the alternate signature keys and no more");
        assert_eq!(certificate.title_id_text().as_deref(), Some("MS-004"));
    }

    #[test]
    fn what_is_not_an_xbe_certificate_is_not_read() {
        let file = xbe(0x180, 0x1D0, 0x4541_0017, "Example Title", 0x05, &[]);
        let mut magic = file.clone();
        magic[3] = b'X';
        assert_eq!(XbeCertificate::read(&magic), None);
        // A certificate shorter than every XBE's, or longer than the headers.
        let mut short = file.clone();
        short[0x180..0x184].copy_from_slice(&0xCFu32.to_le_bytes());
        assert_eq!(XbeCertificate::read(&short), None);
        let mut long = file.clone();
        long[0x108..0x10C].copy_from_slice(&0x300u32.to_le_bytes());
        assert_eq!(XbeCertificate::read(&long), None);
        // An address below the base, and a file cut inside the certificate.
        let mut below = file.clone();
        below[0x118..0x11C].copy_from_slice(&0x180u32.to_le_bytes());
        assert_eq!(XbeCertificate::read(&below), None);
        assert_eq!(XbeCertificate::read(&file[..0x300]), None);
    }

    #[test]
    fn any_certificate_read_gives_its_bytes_back() {
        round_trips::<XbeCertificate>(1000, |noise: &mut Noise| {
            let at = 0x178 + usize::from(noise.byte()) * 4;
            let size = [0xD0, 0x1D0, 0x1EC, 0x200][usize::from(noise.byte() & 3)];
            let len = at + size + usize::from(noise.byte());
            let mut file = noise.bytes(len);
            file[..4].copy_from_slice(MAGIC);
            let base = u32::from(noise.byte()) << 16;
            file[BASE_ADDRESS..BASE_ADDRESS + 4].copy_from_slice(&base.to_le_bytes());
            let headers = u32::try_from(file.len()).unwrap();
            file[SIZE_OF_HEADERS..SIZE_OF_HEADERS + 4].copy_from_slice(&headers.to_le_bytes());
            let address = base + u32::try_from(at).unwrap();
            file[CERTIFICATE_ADDRESS..CERTIFICATE_ADDRESS + 4].copy_from_slice(&address.to_le_bytes());
            file[at..at + 4].copy_from_slice(&u32::try_from(size).unwrap().to_le_bytes());
            file
        });
    }

    #[cfg(feature = "medium")]
    mod medium {
        use one_saves::Medium;

        use super::xbe;
        use crate::headers::testing::{conforms, read_back};
        use crate::headers::values::slug;
        use crate::headers::xbe::XbeCertificate;

        fn medium(file: &[u8]) -> Medium {
            let certificate: XbeCertificate = read_back(file);
            let medium = Medium::from(&certificate);
            conforms(&medium);
            medium
        }

        #[test]
        fn a_certificate_gives_the_pages_example() {
            let file = xbe(0x180, 0x1D0, 0x4541_0017, "Example Title", 0x05, &[]);
            let expected = Medium::new(slug("xbox"))
                .kind_key(8, 1_161_887_767u64)
                .kind_key(9, "Example Title")
                .kind_key(10, 0u64)
                .kind_key(11, 1u64)
                .kind_key(12, vec!["north-america", "rest-of-world"]);
            assert_eq!(medium(&file), expected);
        }

        #[test]
        fn alternate_title_ids_keep_their_order_without_the_zeros() {
            let file = xbe(0x180, 0x1EC, 0x4D53_0004, "", 0x8000_0007, &[0x4D53_0009, 0, 0x4D53_0002]);
            let medium = medium(&file);
            assert_eq!(medium.kind_keys.get(&9), None, "a title of NULs is no title");
            assert_eq!(medium.kind_keys.get(&13), Some(&vec![0x4D53_0009u32, 0x4D53_0002].into()));
            let regions = vec!["japan", "manufacturing", "north-america", "rest-of-world"];
            assert_eq!(medium.kind_keys.get(&12), Some(&regions.into()));
        }
    }
}
