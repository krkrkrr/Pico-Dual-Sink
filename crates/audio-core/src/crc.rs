//! CRC-32 (IEEE 802.3, reflected, polynomial 0xEDB88320), as used by zlib.
//!
//! Used by the checksum tap (FR-OBS-A3) so that the host can compare
//! against `zlib.crc32` of the PCM it sent (NFR-Q-1, T12).

/// Reflected CRC-32 polynomial.
pub const POLY: u32 = 0xEDB8_8320;

/// Feed one byte into a raw (not inverted) CRC register.
pub fn update_byte(reg: u32, byte: u8) -> u32 {
    let mut c = reg ^ (byte as u32);
    let mut k: u32 = 0;
    while k < 8 {
        if c & 1 == 1 {
            c = (c >> 1) ^ POLY;
        } else {
            c >>= 1;
        }
        k += 1;
    }
    c
}

/// Feed a slice into a raw CRC register.
pub fn update(reg: u32, data: &[u8]) -> u32 {
    let mut c = reg;
    let mut i: usize = 0;
    while i < data.len() {
        c = update_byte(c, data[i]);
        i += 1;
    }
    c
}

/// CRC-32 of a whole buffer, identical to `zlib.crc32(data)`.
pub fn crc32(data: &[u8]) -> u32 {
    update(0xFFFF_FFFF, data) ^ 0xFFFF_FFFF
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_vectors() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b"The quick brown fox jumps over the lazy dog"), 0x414F_A339);
    }

    proptest::proptest! {
        #[test]
        fn incremental_equals_whole(a: Vec<u8>, b: Vec<u8>) {
            let mut ab = a.clone();
            ab.extend_from_slice(&b);
            let inc = update(update(0xFFFF_FFFF, &a), &b) ^ 0xFFFF_FFFF;
            proptest::prop_assert_eq!(inc, crc32(&ab));
        }
    }
}
