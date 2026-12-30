//! The saves that are signed for the card they are on.
//!
//! F-Zero GX and the Phantasy Star Online games write a signature worked out from the card's header
//! into their system file, with a checksum over it, and refuse the file on any other card. So a
//! writer that moves one signs it again for the card it is writing, as Dolphin does on every copy.
//! One already signed for that card comes out unchanged.

use crate::BLOCK;

/// How much of a card's header its signature is worked out from: the serial, when it was formatted,
/// and the clock bias, language and video mode of the console that did it.
const SIGNED: usize = 32;

/// F-Zero GX's system file, by the name on the card and the only length it comes in.
const F_ZERO: (&[u8], usize) = (b"f_zero.dat", 4 * BLOCK);

/// Phantasy Star Online's system files, by the name on the card and how far past the signature the
/// checksum runs: Episode III's covers sixteen bytes more than Episode I & II's.
const PSO: [(&[u8], usize); 2] = [(b"PSO_SYSTEM", 4), (b"PSO3_SYSTEM", 20)];

/// Where Phantasy Star Online keeps its checksum, which covers what follows it.
const PSO_CHECKSUM: usize = BLOCK + 0x48;
/// And its signature.
const PSO_SIGNATURE: usize = BLOCK + 0x158;

/// Signs a save for the card whose header block is `header`, where it is one that is signed.
///
/// `name` is the save's name up to its first NUL. Any other save is left alone, and so is one of
/// these too short to hold what it should.
pub(crate) fn sign(name: &[u8], data: &mut [u8], header: &[u8]) {
    let (first, second) = signature(header);
    if name == F_ZERO.0 && data.len() == F_ZERO.1 {
        // Four halves in four places, and none of them in order.
        for (at, half) in [
            (BLOCK + 0x60, &first[2..]),
            (BLOCK + 0x66, &first[..2]),
            (BLOCK + 0x200, &second[2..]),
            (3 * BLOCK + 0x1580, &second[..2]),
        ] {
            data[at..at + 2].copy_from_slice(half);
        }
        let checksum = crc16(&data[2..]);
        data[..2].copy_from_slice(&checksum.to_be_bytes());
    } else if let Some((_, tail)) = PSO.iter().find(|(system, _)| *system == name)
        && data.len() >= 2 * BLOCK
    {
        data[PSO_SIGNATURE..PSO_SIGNATURE + 4].copy_from_slice(&first);
        data[PSO_SIGNATURE + 4..PSO_SIGNATURE + 8].copy_from_slice(&second);
        let checksum = pso_crc32(&data[PSO_CHECKSUM + 4..PSO_SIGNATURE + 8 + tail]);
        data[PSO_CHECKSUM..PSO_CHECKSUM + 4].copy_from_slice(&checksum.to_be_bytes());
    }
}

/// The two words a header signs with: its first 32 bytes, every other word folded together.
fn signature(header: &[u8]) -> ([u8; 4], [u8; 4]) {
    let mut words = [[0u8; 4]; 2];
    for (index, byte) in header[..SIGNED].iter().enumerate() {
        words[index / 4 % 2][index % 4] ^= byte;
    }
    (words[0], words[1])
}

/// The CRC-16 F-Zero GX checks its file with: the reflected CCITT polynomial, inverted both ends.
fn crc16(bytes: &[u8]) -> u16 {
    !bytes.iter().fold(0xFFFF, |crc, &byte| {
        (0..8).fold(crc ^ u16::from(byte), |crc, _| if crc & 1 == 1 { crc >> 1 ^ 0x8408 } else { crc >> 1 })
    })
}

/// The CRC-32 Phantasy Star Online checks its file with: the usual one, begun at the checksum's own
/// four bytes counted as zeros, which is where it stands after them.
fn pso_crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(0xDEBB_20E3, |crc, &byte| {
        (0..8).fold(
            crc ^ u32::from(byte),
            |crc, _| if crc & 1 == 1 { crc >> 1 ^ 0xEDB8_8320 } else { crc >> 1 },
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::serial;

    /// The header Dolphin gave the card F-Zero GX made its file on: formatted in slot A at this
    /// moment, 234 seconds before the save, on a console with no clock bias and in English.
    fn dolphins_header() -> Vec<u8> {
        let formatted = 840_552_461u64;
        let mut header = vec![0u8; SIGNED];
        header[..12].copy_from_slice(&serial(formatted, *b"DOLPHINSLOTA"));
        header[12..20].copy_from_slice(&formatted.to_be_bytes());
        header
    }

    /// The signature is the one in the file F-Zero GX wrote under Dolphin, which is in this
    /// repository as `8P-GFZE-f_zero.dat.gci`: the game's own working, not another reader's.
    #[test]
    fn a_card_signs_as_f_zero_gx_signed_for_it() {
        assert_eq!(signature(&dolphins_header()), ([0x57, 0x4F, 0x9C, 0x15], [0x63, 0x12, 0xC1, 0xB6]));

        let mut data = vec![0u8; 4 * BLOCK];
        sign(b"f_zero.dat", &mut data, &dolphins_header());
        assert_eq!(data[BLOCK + 0x60..BLOCK + 0x68], [0x9C, 0x15, 0, 0, 0, 0, 0x57, 0x4F]);
        assert_eq!(data[BLOCK + 0x200..BLOCK + 0x202], [0xC1, 0xB6]);
        assert_eq!(data[3 * BLOCK + 0x1580..3 * BLOCK + 0x1582], [0x63, 0x12]);

        let once = data.clone();
        sign(b"f_zero.dat", &mut data, &dolphins_header());
        assert_eq!(data, once, "one signed for the card already is left as it was");
    }

    #[test]
    fn phantasy_star_online_is_signed_where_dolphin_signs_it() {
        for (name, end) in [(&b"PSO_SYSTEM"[..], 0x164), (b"PSO3_SYSTEM", 0x174)] {
            let mut data = vec![0x5Au8; 3 * BLOCK];
            sign(name, &mut data, &dolphins_header());
            let block = &data[BLOCK..2 * BLOCK];
            assert_eq!(block[0x158..0x160], [0x57, 0x4F, 0x9C, 0x15, 0x63, 0x12, 0xC1, 0xB6]);
            assert_eq!(block[0x48..0x4C], pso_crc32(&block[0x4C..end]).to_be_bytes());
            let untouched = |range: std::ops::Range<usize>| data[range].iter().all(|&byte| byte == 0x5A);
            assert!(untouched(0..BLOCK + 0x48) && untouched(BLOCK + 0x4C..BLOCK + 0x158));
            assert!(untouched(BLOCK + 0x160..3 * BLOCK));
        }
    }

    #[test]
    fn the_checksums_are_the_ones_they_say_they_are() {
        assert_eq!(crc16(b"123456789"), 0x906E, "CRC-16/X-25's check value");
        assert_eq!(pso_crc32(b""), 0x2144_DF1C, "CRC-32 of four zero bytes");
    }

    #[test]
    fn every_other_save_is_left_alone() {
        for (name, len) in [
            (&b"super_mario_sunshine"[..], 4 * BLOCK),
            (b"f_zero.dat", 3 * BLOCK),
            (b"PSO_SYSTEM", BLOCK),
            (b"PSO_CHARACTER", 2 * BLOCK),
        ] {
            let mut data = vec![7u8; len];
            sign(name, &mut data, &dolphins_header());
            assert!(data.iter().all(|&byte| byte == 7), "{}", String::from_utf8_lossy(name));
        }
    }
}
