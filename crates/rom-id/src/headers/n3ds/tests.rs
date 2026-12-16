use super::*;
use crate::headers::HeaderReader;
use crate::headers::testing::{Noise, read_back, round_trips};

/// Where the test card images put their first partition: $4000, as a real card does.
const PARTITION: usize = 0x4000;

/// An NCCH of $1000 bytes: this product code, program ID and content platform, declaring an
/// ExHeader of $400 bytes, and marked decrypted where `plain`.
fn ncch(product_code: &[u8], program_id: u64, platform: u8, plain: bool) -> Vec<u8> {
    let mut ncch = vec![0u8; 0x1000];
    ncch[0x100..0x104].copy_from_slice(b"NCCH");
    ncch[0x104..0x108].copy_from_slice(&8u32.to_le_bytes());
    ncch[0x108..0x110].copy_from_slice(&program_id.to_le_bytes());
    ncch[0x110..0x112].copy_from_slice(b"01");
    ncch[0x112..0x114].copy_from_slice(&2u16.to_le_bytes());
    ncch[0x118..0x120].copy_from_slice(&program_id.to_le_bytes());
    ncch[0x150..0x150 + product_code.len()].copy_from_slice(product_code);
    ncch[0x180..0x184].copy_from_slice(&0x400u32.to_le_bytes());
    ncch[0x18C] = platform;
    // Data and executable: a CXI.
    ncch[0x18D] = 0x03;
    if plain {
        ncch[0x18F] = 0x04;
    }
    ncch
}

/// Fills in the ExHeader of an NCCH from [`ncch`]: this save data size, extdata ID, other
/// attributes, and what it asks of a New 3DS at $20C and $20D.
fn exheader(ncch: &mut [u8], save: u64, extdata: u64, attributes: u8, new_3ds: [u8; 2]) {
    let program_id: [u8; 8] = ncch[0x118..0x120].try_into().unwrap();
    let ex = &mut ncch[0x200..0xA00];
    ex[..6].copy_from_slice(b"Puzzle");
    ex[0x1C0..0x1C8].copy_from_slice(&save.to_le_bytes());
    ex[0x200..0x208].copy_from_slice(&program_id);
    ex[0x20C..0x20E].copy_from_slice(&new_3ds);
    ex[0x230..0x238].copy_from_slice(&extdata.to_le_bytes());
    ex[0x24F] = attributes;
}

/// A card image: an NCSD header and its card info, with `ncch` as the first partition at $4000,
/// this kind of card at $18D and save device at $18B, and this title version and card revision.
fn card(ncch: &[u8], media_type: u8, device: u8, version: u16, revision: u16) -> Vec<u8> {
    let mut image = vec![0u8; PARTITION];
    image[0x100..0x104].copy_from_slice(b"NCSD");
    let units = |bytes: usize| u32::try_from(bytes / 0x200).unwrap().to_le_bytes();
    image[0x104..0x108].copy_from_slice(&units(PARTITION + ncch.len()));
    image[0x108..0x110].copy_from_slice(&ncch[0x108..0x110]);
    image[0x120..0x124].copy_from_slice(&units(PARTITION));
    image[0x124..0x128].copy_from_slice(&units(ncch.len()));
    image[0x188 + 3] = device;
    image[0x188 + 4] = 1;
    image[0x188 + 5] = media_type;
    image[0x190..0x198].copy_from_slice(&ncch[0x108..0x110]);
    let writable: u32 = if media_type == 2 { 0x0010_0000 } else { u32::MAX };
    image[0x200..0x204].copy_from_slice(&writable.to_le_bytes());
    image[0x300..0x308].copy_from_slice(&u64::try_from(PARTITION + ncch.len()).unwrap().to_le_bytes());
    image[0x310..0x312].copy_from_slice(&version.to_le_bytes());
    image[0x312..0x314].copy_from_slice(&revision.to_le_bytes());
    image.extend_from_slice(ncch);
    image
}

/// An SMDH with these short titles and publishers by slot, region lockout and flags.
fn smdh(titles: &[(usize, &str, &str)], regions: u32, flags: u32) -> Vec<u8> {
    let mut smdh = vec![0u8; 0x36C0];
    smdh[..4].copy_from_slice(b"SMDH");
    for &(slot, name, publisher) in titles {
        let at = 8 + slot * 0x200;
        for (field, text) in [(at, name), (at + 0x180, publisher)] {
            let units: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            smdh[field..field + units.len()].copy_from_slice(&units);
        }
    }
    smdh[0x2018..0x201C].copy_from_slice(&regions.to_le_bytes());
    smdh[0x2028..0x202C].copy_from_slice(&flags.to_le_bytes());
    smdh
}

#[test]
fn a_card_image_reads_its_ncsd_and_card_info() {
    let image = card(&ncch(b"CTR-P-APZE", 0x0004_0000_0012_3400, 1, false), 1, 1, 0x0410, 2);
    let ncsd: NcsdHeader = read_back(&image);
    assert_eq!(ncsd.to_bytes().len(), 0x1000);
    assert_eq!(
        (ncsd.card(), ncsd.card_device(), ncsd.media_unit()),
        (Some(CardKind::Card1), Some(1), Some(0x200))
    );
    assert_eq!(ncsd.partitions[0], NcsdPartition { offset: 0x20, size: 8 });
    assert_eq!(ncsd.media_id, 0x0004_0000_0012_3400);
    let info = &ncsd.card_info;
    assert_eq!((info.writable_address, info.title_version, info.card_revision), (u32::MAX, 0x0410, 2));
    // A build from SDK 2 gives its save device at $18F instead.
    let mut old = image.clone();
    old[0x18B] = 0;
    old[0x18F] = 2;
    assert_eq!(read_back::<NcsdHeader>(&old).card_device(), Some(2));
}

#[test]
fn an_ncch_reads_on_its_own_and_as_a_cards_first_partition() {
    let content = ncch(b"CTR-P-APZE", 0x0004_0000_0012_3400, 1, false);
    let alone: NcchHeader = read_back(&content);
    assert_eq!((alone.location, alone.offset()), (NcchLocation::Own, 0));
    assert_eq!(alone.product_code_text().as_deref(), Some("CTR-P-APZE"));
    assert_eq!((alone.maker_text().as_deref(), alone.program_id), (Some("01"), 0x0004_0000_0012_3400));
    assert_eq!((alone.ncch_version, alone.content_platform(), alone.is_decrypted()), (2, 1, false));

    let image = card(&content, 1, 1, 0, 0);
    let first: NcchHeader = read_back(&image);
    assert_eq!(first.location, NcchLocation::Card { offset: 0x4000 });
    assert_eq!(first.to_bytes(), alone.to_bytes());
}

#[test]
fn an_exheader_reads_only_where_the_ncch_says_it_is_decrypted() {
    let mut content = ncch(b"CTR-P-APZE", 0x0004_0000_0012_3400, 1, true);
    exheader(&mut content, 0x8_0000, 0x0000_1234, 0, [0x03, 0x01]);
    let ex: ExHeader = read_back(&content);
    assert_eq!((ex.offset(), ex.to_bytes().len()), (0x200, 0x800));
    assert_eq!((ex.title, ex.save_data_size, ex.extdata()), (*b"Puzzle\0\0", 0x8_0000, Some(0x1234)));
    assert!(ex.asks_more_of_a_new_3ds());
    let in_card: ExHeader = read_back(&card(&content, 1, 1, 0, 0));
    assert_eq!((in_card.location, in_card.offset()), (NcchLocation::Card { offset: 0x4000 }, 0x4200));

    // Encrypted, as most dumps are.
    content[0x18F] = 0;
    assert_eq!(ExHeader::read(&content), None);
    // Decrypted, and no ExHeader declared.
    content[0x18F] = 0x04;
    content[0x180..0x184].copy_from_slice(&0u32.to_le_bytes());
    assert_eq!(ExHeader::read(&content), None);
}

#[test]
fn extended_save_data_access_takes_the_extdata_id_for_save_ids() {
    let mut content = ncch(b"CTR-P-APZE", 1, 1, true);
    exheader(&mut content, 0, 0x0000_1234, 0x02, [0, 0]);
    let ex: ExHeader = read_back(&content);
    assert_eq!((ex.extdata(), ex.asks_more_of_a_new_3ds()), (None, false));
}

#[test]
fn an_smdh_reads_its_titles_in_utf16() {
    let bytes = smdh(&[(0, "ピクロス", "任天堂"), (1, "Picross", "Nintendo")], 0x02, 0x1000);
    let icon: Smdh = read_back(&bytes);
    assert_eq!(icon.titles[0].short_text().as_deref(), Some("ピクロス"));
    assert_eq!(icon.titles[1].publisher_text().as_deref(), Some("Nintendo"));
    assert_eq!((icon.titles[2].short_text(), icon.titles[1].long_text()), (None, None));
    assert_eq!((icon.region_lockout, icon.flags), (0x02, 0x1000));
    // A surrogate without its pair is not text.
    let mut broken = bytes.clone();
    broken[8..10].copy_from_slice(&0xD800u16.to_le_bytes());
    assert_eq!(read_back::<Smdh>(&broken).titles[0].short_text(), None);
}

#[test]
fn what_is_not_a_3ds_header_is_not_read() {
    let content = ncch(b"CTR-P-APZE", 1, 1, true);
    let image = card(&content, 1, 1, 0, 0);
    assert_eq!(NcsdHeader::read(&content), None, "an NCCH is no NCSD");
    assert_eq!(NcsdHeader::read(&image[..0xFFF]), None, "too short for the card info");
    let mut no_partition = image.clone();
    no_partition[0x4100] = b'X';
    assert_eq!(NcchHeader::read(&no_partition), None, "no NCCH where the partition table points");
    let mut far = image.clone();
    far[0x120..0x124].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(NcchHeader::read(&far), None, "a partition past the end of the file");
    assert_eq!(NcchHeader::read(&content[..0x1FF]), None, "too short");
    let icon = smdh(&[], 0, 0);
    assert_eq!(Smdh::read(&icon[..0x36BF]), None, "too short");
    assert_eq!(Smdh::read(&content), None, "no SMDH magic");
}

#[test]
fn any_header_read_gives_its_bytes_back() {
    round_trips::<NcsdHeader>(300, |noise: &mut Noise| {
        let mut file = noise.bytes(0x1000);
        file[0x100..0x104].copy_from_slice(b"NCSD");
        file
    });
    round_trips::<NcchHeader>(300, |noise: &mut Noise| {
        let mut file = noise.bytes(PARTITION + 0x200);
        if noise.byte() & 1 == 0 {
            file[0x100..0x104].copy_from_slice(b"NCCH");
        } else {
            file[0x100..0x104].copy_from_slice(b"NCSD");
            file[0x120..0x124].copy_from_slice(&0x20u32.to_le_bytes());
            file[0x18E] = 0;
            file[PARTITION + 0x100..PARTITION + 0x104].copy_from_slice(b"NCCH");
        }
        file
    });
    round_trips::<ExHeader>(300, |noise: &mut Noise| {
        let mut file = noise.bytes(0xA00);
        file[0x100..0x104].copy_from_slice(b"NCCH");
        file[0x180..0x184].copy_from_slice(&0x400u32.to_le_bytes());
        file[0x18F] |= 0x04;
        file
    });
    round_trips::<Smdh>(100, |noise: &mut Noise| {
        let mut file = noise.bytes(0x36C0);
        file[..4].copy_from_slice(b"SMDH");
        file
    });
}

#[cfg(feature = "medium")]
mod medium {
    use one_saves::Medium;
    use one_saves::dcbor::Map;

    use super::{card, exheader, ncch, smdh};
    use crate::headers::n3ds::{ExHeader, NcchHeader, NcsdHeader, Smdh, Sources};
    use crate::headers::testing::{conforms, read_back};
    use crate::headers::values::slug;

    /// The medium of whichever headers `image` and `icon` hold.
    fn medium(image: &[u8], icon: Option<&[u8]>) -> Medium {
        let ncch: NcchHeader = read_back(image);
        let ncsd = <NcsdHeader as crate::headers::HeaderReader>::read(image);
        let ex = <ExHeader as crate::headers::HeaderReader>::read(image);
        let smdh = icon.map(read_back::<Smdh>);
        let sources = Sources {
            ncsd: ncsd.as_ref(),
            exheader: ex.as_ref(),
            smdh: smdh.as_ref(),
            ..Sources::new(&ncch)
        };
        let medium = Medium::from(sources);
        conforms(&medium);
        medium
    }

    fn map(entries: &[(&str, &str)]) -> Map {
        let mut map = Map::new();
        for &(key, value) in entries {
            map.insert(key, value);
        }
        map
    }

    #[test]
    fn a_decrypted_card_gives_every_key_its_headers_hold() {
        let mut content = ncch(b"CTR-P-APZE", 0x0004_0000_0012_3400, 1, true);
        exheader(&mut content, 0x8_0000, 0x0000_1234, 0, [0, 0]);
        let image = card(&content, 1, 1, 0x0410, 2);
        let icon = smdh(&[(0, "ピクロス", "任天堂"), (1, "Picross", "Nintendo")], 0x02, 0);
        let expected = Medium::new(slug("3ds"))
            .kind_key(8, "CTR-P-APZE")
            .kind_key(9, 0x0004_0000_0012_3400u64)
            .kind_key(10, "01")
            .kind_key(11, 0x0410u64)
            .kind_key(12, 2u64)
            .kind_key(13, map(&[("ja", "ピクロス"), ("en", "Picross")]))
            .kind_key(14, map(&[("ja", "任天堂"), ("en", "Nintendo")]))
            .kind_key(15, vec!["usa"])
            .kind_key(16, "card1")
            .kind_key(17, 0x8_0000u64)
            .kind_key(18, 0x1234u64);
        // A card1 card with a NOR flash chip, whose size no header gives.
        assert_eq!(medium(&image, Some(&icon)), expected);
    }

    #[test]
    fn an_encrypted_card_gives_what_its_plain_headers_hold() {
        let image = card(&ncch(b"CTR-P-APZE", 0x0004_0000_0012_3400, 1, false), 1, 2, 0, 0);
        let expected = Medium::new(slug("3ds"))
            .save(vec![])
            .kind_key(8, "CTR-P-APZE")
            .kind_key(9, 0x0004_0000_0012_3400u64)
            .kind_key(10, "01")
            .kind_key(11, 0u64)
            .kind_key(12, 0u64)
            .kind_key(16, "card1");
        // No save device on a card1 card is an empty save, and with no ExHeader, nothing says
        // whether the game asks more of a New 3DS.
        assert_eq!(medium(&image, None), expected);
    }

    #[test]
    fn a_card2_card_says_nothing_of_its_save_and_an_eshop_title_has_no_card() {
        let content = ncch(b"CTR-P-EGDJ", 0x0004_0000_0008_6200, 1, false);
        let card2 = medium(&card(&content, 2, 2, 0, 0), None);
        assert_eq!((card2.save, card2.kind_keys.get(&16)), (None, Some(&"card2".into())));
        let eshop = medium(&content, None);
        assert_eq!(eshop.save, None);
        for key in [11, 12, 16] {
            assert_eq!(eshop.kind_keys.get(&key), None, "key {key} is the card's");
        }
    }

    #[test]
    fn a_new_3ds_title_is_exclusive_where_every_sign_says_so() {
        let mut content = ncch(b"KTR-P-CB7E", 0x0004_0000_000F_7000, 2, true);
        exheader(&mut content, 0x8_0000, 0, 0, [0x03, 0x02]);
        let icon = smdh(&[(1, "Xenoblade", "Nintendo")], 0x02, 0x1000);
        assert_eq!(medium(&content, Some(&icon)).kind_keys.get(&19), Some(&"exclusive".into()));
        // The SMDH's flag missing is a sign that disagrees.
        let unflagged = smdh(&[(1, "Xenoblade", "Nintendo")], 0x02, 0);
        assert_eq!(medium(&content, Some(&unflagged)).kind_keys.get(&19), None);
        // Without the SMDH, the two signs there are agree.
        assert_eq!(medium(&content, None).kind_keys.get(&19), Some(&"exclusive".into()));
    }

    #[test]
    fn a_title_for_both_is_enhanced_where_it_asks_a_new_3ds_for_more() {
        let new_3ds = |asks: [u8; 2]| {
            let mut content = ncch(b"CTR-P-BXXE", 1, 1, true);
            exheader(&mut content, 0, 0, 0, asks);
            medium(&content, None).kind_keys.get(&19).cloned()
        };
        assert_eq!(new_3ds([0x02, 0]), Some("enhanced".into()), "the faster clock");
        assert_eq!(new_3ds([0x01, 0]), Some("enhanced".into()), "the L2 cache");
        assert_eq!(new_3ds([0, 0x01]), Some("enhanced".into()), "more memory");
        assert_eq!(new_3ds([0, 0]), None);
    }

    #[test]
    fn a_product_code_of_another_form_is_left_out() {
        let content = ncch(b"HOMEBREW", 0x0004_0000_0FF3_FF00, 1, false);
        let homebrew = medium(&content, None);
        assert_eq!(homebrew.kind_keys.get(&8), None);
        assert_eq!(homebrew.kind_keys.get(&9), Some(&0x0004_0000_0FF3_FF00u64.into()));
        assert_eq!(homebrew.kind_keys.get(&19), None, "no sign of a New 3DS, and no ExHeader");
    }
}
