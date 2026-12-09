//! COBS (Consistent Overhead Byte Stuffing) for the binary tap (CDC#2).
//!
//! `encode` writes the COBS form of `src` into `dst` (without the 0x00
//! frame delimiter, which the caller appends). The output contains no zero
//! byte, so a 0x00 always marks a frame boundary and a host can resync
//! after dropped data (FR-OBS-A5).

/// Worst-case encoded length for `n` input bytes.
pub fn max_encoded_len(n: usize) -> usize {
    n + n / 254 + 1
}

/// Encode `src` into `dst`. Returns the encoded length, or 0 if `dst` is too
/// small (`dst.len() < max_encoded_len(src.len())`); nothing is assumed
/// about `dst` contents then.
pub fn encode(src: &[u8], dst: &mut [u8]) -> usize {
    if dst.len() < max_encoded_len(src.len()) {
        return 0;
    }
    // `code_at`: where the current block's length byte goes.
    let mut code_at: usize = 0;
    let mut code: u8 = 1;
    let mut out: usize = 1;
    let mut i: usize = 0;
    while i < src.len() {
        let b = src[i];
        if b == 0 {
            dst[code_at] = code;
            code_at = out;
            out += 1;
            code = 1;
        } else {
            dst[out] = b;
            out += 1;
            code += 1;
            if code == 0xFF {
                dst[code_at] = code;
                code_at = out;
                out += 1;
                code = 1;
            }
        }
        i += 1;
    }
    dst[code_at] = code;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(src: &[u8]) -> Option<Vec<u8>> {
        let mut out = vec![];
        let mut i = 0;
        while i < src.len() {
            let code = src[i] as usize;
            if code == 0 {
                return None;
            }
            i += 1;
            for _ in 1..code {
                out.push(*src.get(i)?);
                i += 1;
            }
            if code < 0xFF && i < src.len() {
                out.push(0);
            }
        }
        Some(out)
    }

    #[test]
    fn vectors() {
        let mut d = [0u8; 16];
        let n = encode(&[0x11, 0x22, 0x00, 0x33], &mut d);
        assert_eq!(&d[..n], &[0x03, 0x11, 0x22, 0x02, 0x33]);
        let n = encode(&[0x00], &mut d);
        assert_eq!(&d[..n], &[0x01, 0x01]);
        let n = encode(&[], &mut d);
        assert_eq!(&d[..n], &[0x01]);
    }

    proptest::proptest! {
        #[test]
        fn roundtrip(src in proptest::collection::vec(proptest::num::u8::ANY, 0..800)) {
            let mut d = vec![0u8; max_encoded_len(src.len())];
            let n = encode(&src, &mut d);
            proptest::prop_assert!(n > 0);
            proptest::prop_assert!(!d[..n].contains(&0));
            proptest::prop_assert_eq!(decode(&d[..n]).unwrap(), src);
        }
    }
}
