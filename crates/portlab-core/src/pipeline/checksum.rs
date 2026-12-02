//! Checksums appended to outgoing payloads and verified by decoders.
//!
//! All CRCs are table-driven; the tables are built at compile time.

use crate::types::Checksum;

/// Bytes to append for `kind` computed over `data` (empty for `Checksum::None`).
/// Byte order per variant is documented on [`Checksum`].
pub fn compute(kind: Checksum, data: &[u8]) -> Vec<u8> {
    match kind {
        Checksum::None => Vec::new(),
        Checksum::Crc16Modbus => crc16_modbus(data).to_le_bytes().to_vec(),
        Checksum::Crc16Ccitt => crc16_ccitt_false(data).to_be_bytes().to_vec(),
        Checksum::Crc32 => crc32(data).to_le_bytes().to_vec(),
        Checksum::Xor8 => vec![xor8(data)],
        Checksum::Sum8 => vec![sum8(data)],
        Checksum::Lrc => vec![lrc(data)],
    }
}

/// Number of bytes [`compute`] appends for `kind`.
pub fn len(kind: Checksum) -> usize {
    match kind {
        Checksum::None => 0,
        Checksum::Crc16Modbus | Checksum::Crc16Ccitt => 2,
        Checksum::Crc32 => 4,
        Checksum::Xor8 | Checksum::Sum8 | Checksum::Lrc => 1,
    }
}

/// Reflected CRC-16 table, polynomial 0xA001 (0x8005 reflected).
const CRC16_MODBUS_TABLE: [u16; 256] = {
    let mut table = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u16;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xA001
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

/// MSB-first CRC-16 table, polynomial 0x1021.
const CRC16_CCITT_TABLE: [u16; 256] = {
    let mut table = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = (i as u16) << 8;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

/// Reflected CRC-32 table, polynomial 0xEDB88320 (0x04C11DB7 reflected).
const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

/// CRC-16/MODBUS: poly 0x8005 (reflected), init 0xFFFF, no final XOR.
/// Check value for `"123456789"` is `0x4B37`.
pub fn crc16_modbus(data: &[u8]) -> u16 {
    data.iter().fold(0xFFFF_u16, |crc, &b| {
        (crc >> 8) ^ CRC16_MODBUS_TABLE[((crc ^ b as u16) & 0xFF) as usize]
    })
}

/// CRC-16/CCITT-FALSE (a.k.a. CRC-16/IBM-3740): poly 0x1021, init 0xFFFF,
/// not reflected, no final XOR. Check value for `"123456789"` is `0x29B1`.
pub fn crc16_ccitt_false(data: &[u8]) -> u16 {
    data.iter().fold(0xFFFF_u16, |crc, &b| {
        (crc << 8) ^ CRC16_CCITT_TABLE[(((crc >> 8) ^ b as u16) & 0xFF) as usize]
    })
}

/// CRC-32 (IEEE 802.3, zlib, PNG): poly 0x04C11DB7 (reflected), init and final
/// XOR 0xFFFFFFFF. Check value for `"123456789"` is `0xCBF43926`.
pub fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(0xFFFF_FFFF_u32, |crc, &b| {
        (crc >> 8) ^ CRC32_TABLE[((crc ^ b as u32) & 0xFF) as usize]
    })
}

/// XOR of all bytes.
pub fn xor8(data: &[u8]) -> u8 {
    data.iter().fold(0, |acc, &b| acc ^ b)
}

/// Sum of all bytes modulo 256.
pub fn sum8(data: &[u8]) -> u8 {
    data.iter().fold(0u8, |acc, &b| acc.wrapping_add(b))
}

/// Modbus ASCII LRC: two's complement of the 8-bit sum, so that
/// `sum8(data) + lrc(data) == 0 (mod 256)`.
pub fn lrc(data: &[u8]) -> u8 {
    sum8(data).wrapping_neg()
}

/// Verify a frame whose last bytes are a checksum of `kind`. Used by decoders.
///
/// Returns `false` when the frame is too short to contain the checksum.
/// `Checksum::None` always verifies.
pub fn verify(kind: Checksum, frame: &[u8]) -> bool {
    let n = len(kind);
    if frame.len() < n {
        return false;
    }
    let (body, tail) = frame.split_at(frame.len() - n);
    compute(kind, body) == tail
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHECK: &[u8] = b"123456789";

    #[test]
    fn standard_check_values() {
        assert_eq!(crc16_modbus(CHECK), 0x4B37);
        assert_eq!(crc16_ccitt_false(CHECK), 0x29B1);
        assert_eq!(crc32(CHECK), 0xCBF4_3926);
    }

    #[test]
    fn empty_input() {
        assert_eq!(crc16_modbus(&[]), 0xFFFF);
        assert_eq!(crc16_ccitt_false(&[]), 0xFFFF);
        assert_eq!(crc32(&[]), 0);
        assert_eq!(xor8(&[]), 0);
        assert_eq!(sum8(&[]), 0);
        assert_eq!(lrc(&[]), 0);
        for kind in ALL {
            assert_eq!(compute(kind, &[]).len(), len(kind));
        }
    }

    #[test]
    fn modbus_rtu_frames() {
        // Read holding registers, slave 1, addr 0, count 2 → CRC C4 0B (low byte first).
        let req = [0x01, 0x03, 0x00, 0x00, 0x00, 0x02];
        assert_eq!(compute(Checksum::Crc16Modbus, &req), vec![0xC4, 0x0B]);
        // Read coils, slave 1, addr 0, count 1 → FD CA.
        assert_eq!(
            compute(Checksum::Crc16Modbus, &[0x01, 0x01, 0x00, 0x00, 0x00, 0x01]),
            vec![0xFD, 0xCA]
        );
        // Response round-trip.
        let mut resp = vec![0x01, 0x03, 0x04, 0x00, 0x0A, 0x00, 0x0B];
        resp.extend(compute(Checksum::Crc16Modbus, &resp));
        assert!(verify(Checksum::Crc16Modbus, &resp));
    }

    #[test]
    fn byte_order() {
        assert_eq!(compute(Checksum::Crc16Ccitt, CHECK), vec![0x29, 0xB1]);
        assert_eq!(compute(Checksum::Crc16Modbus, CHECK), vec![0x37, 0x4B]);
        assert_eq!(
            compute(Checksum::Crc32, CHECK),
            vec![0x26, 0x39, 0xF4, 0xCB]
        );
    }

    #[test]
    fn simple_checksums() {
        assert_eq!(xor8(&[0x01, 0x02, 0x04]), 0x07);
        assert_eq!(xor8(&[0xFF, 0xFF]), 0x00);
        assert_eq!(sum8(&[0xFF, 0x02]), 0x01);
        assert_eq!(
            sum8(CHECK),
            (b"123456789".iter().map(|&b| b as u32).sum::<u32>() & 0xFF) as u8
        );
        // Modbus ASCII example ":010300000002FA": LRC of 01 03 00 00 00 02 is 0xFA.
        assert_eq!(lrc(&[0x01, 0x03, 0x00, 0x00, 0x00, 0x02]), 0xFA);
        // NMEA: "$GPGLL,5300.97914,N,00259.98174,E,125926,A*28" — XOR between '$' and '*'.
        assert_eq!(xor8(b"GPGLL,5300.97914,N,00259.98174,E,125926,A"), 0x28);
        // LRC property: sum of data and LRC is zero.
        assert_eq!(sum8(CHECK).wrapping_add(lrc(CHECK)), 0);
    }

    const ALL: [Checksum; 7] = [
        Checksum::None,
        Checksum::Crc16Modbus,
        Checksum::Crc16Ccitt,
        Checksum::Crc32,
        Checksum::Xor8,
        Checksum::Sum8,
        Checksum::Lrc,
    ];

    #[test]
    fn verify_round_trip_and_corruption() {
        for kind in ALL {
            let mut f = b"hello world".to_vec();
            f.extend(compute(kind, &f));
            assert!(verify(kind, &f), "{kind:?}");
            if kind != Checksum::None {
                f[0] ^= 0x01;
                assert!(!verify(kind, &f), "{kind:?} should detect corruption");
            }
        }
    }

    #[test]
    fn verify_short_frames() {
        assert!(verify(Checksum::None, &[]));
        assert!(!verify(Checksum::Crc16Modbus, &[0x01]));
        assert!(!verify(Checksum::Crc32, &[0x01, 0x02, 0x03]));
        assert!(!verify(Checksum::Xor8, &[]));
        // A lone checksum over empty body.
        assert!(verify(Checksum::Xor8, &[0x00]));
        assert!(verify(Checksum::Crc16Modbus, &[0xFF, 0xFF]));
    }

    /// Bitwise reference implementations to cross-check the tables.
    fn crc16_modbus_bitwise(data: &[u8]) -> u16 {
        let mut crc = 0xFFFFu16;
        for &b in data {
            crc ^= b as u16;
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xA001
                } else {
                    crc >> 1
                };
            }
        }
        crc
    }
    fn crc16_ccitt_bitwise(data: &[u8]) -> u16 {
        let mut crc = 0xFFFFu16;
        for &b in data {
            crc ^= (b as u16) << 8;
            for _ in 0..8 {
                crc = if crc & 0x8000 != 0 {
                    (crc << 1) ^ 0x1021
                } else {
                    crc << 1
                };
            }
        }
        crc
    }
    fn crc32_bitwise(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    #[test]
    fn tables_match_bitwise() {
        let mut seed = 0x1234_5678u32;
        for n in 0..200 {
            let data: Vec<u8> = (0..n)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    seed as u8
                })
                .collect();
            assert_eq!(crc16_modbus(&data), crc16_modbus_bitwise(&data));
            assert_eq!(crc16_ccitt_false(&data), crc16_ccitt_bitwise(&data));
            assert_eq!(crc32(&data), crc32_bitwise(&data));
        }
    }
}
