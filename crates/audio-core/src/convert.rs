//! Sample format conversion and gain.
//!
//! The I2S output always uses 32-bit slots, MSB-aligned (64·fs bit clock),
//! so the PCM5102A sees the same frame format for 16- and 24-bit input.
//! A 16-bit sample `s` becomes `s << 16`; a 24-bit sample `s << 8`. The
//! low bits are zero, so at unity gain the slot carries exactly the input
//! bits (NFR-Q-1, bit-perfect).
//!
//! Samples are handled as `i32` in the slot domain (full-scale = i32 range).

/// Unity gain in Q16 (1.0 = 65536).
pub const UNITY: u32 = 1 << 16;

/// Little-endian 16-bit USB sample bytes to a 32-bit slot sample.
pub fn s16le_to_slot(b0: u8, b1: u8) -> i32 {
    let v: u32 = ((b1 as u32) << 24) | ((b0 as u32) << 16);
    v as i32
}

/// Little-endian 24-bit (3-byte) USB sample bytes to a 32-bit slot sample.
pub fn s24le_to_slot(b0: u8, b1: u8, b2: u8) -> i32 {
    let v: u32 = ((b2 as u32) << 24) | ((b1 as u32) << 16) | ((b0 as u32) << 8);
    v as i32
}

/// The bytes a 16-bit sample occupies in a slot (inverse of `s16le_to_slot`).
pub fn slot_to_s16le(s: i32) -> (u8, u8) {
    let v = s as u32;
    (((v >> 16) & 0xff) as u8, ((v >> 24) & 0xff) as u8)
}

/// The bytes a 24-bit sample occupies in a slot (inverse of `s24le_to_slot`).
pub fn slot_to_s24le(s: i32) -> (u8, u8, u8) {
    let v = s as u32;
    (((v >> 8) & 0xff) as u8, ((v >> 16) & 0xff) as u8, ((v >> 24) & 0xff) as u8)
}

/// Native 16-bit sample (e.g. SBC decoder output) to a slot sample.
pub fn i16_to_slot(s: i16) -> i32 {
    (s as i32) * 65536
}

/// Apply a Q16 gain (0..=UNITY). At `UNITY` and above the sample is
/// returned unchanged (bit-perfect path); below it the product is
/// truncated toward negative infinity and cannot overflow.
pub fn apply_gain(s: i32, gain: u32) -> i32 {
    if gain >= UNITY {
        s
    } else {
        let p: i64 = (s as i64) * (gain as i64);
        (p >> 16) as i32
    }
}

/// Combine two Q16 gains (e.g. host volume and mute ramp). Result <= UNITY.
pub fn mul_gain(a: u32, b: u32) -> u32 {
    let a1 = if a > UNITY { UNITY } else { a };
    let b1 = if b > UNITY { UNITY } else { b };
    let p: u64 = (a1 as u64) * (b1 as u64);
    (p >> 16) as u32
}

/// Gain for step `pos` of a linear ramp of `len` steps (0 → 0, len → UNITY).
/// Used by the mute stage so that starting and ending a mute does not click
/// (FR-MUTE-4); the mute itself is all-zero samples (FR-MUTE-7).
pub fn ramp_gain(pos: u32, len: u32) -> u32 {
    if len == 0 || pos >= len {
        UNITY
    } else {
        let p: u64 = (pos as u64) * (UNITY as u64);
        (p / (len as u64)) as u32
    }
}

/// UAC1 volume (1/256 dB, signed) to a Q16 gain. 0 dB or more → UNITY,
/// `min_db256` or less → 0. Between, a table of 1 dB steps with linear
/// interpolation inside the step (no floats).
pub fn uac_volume_to_gain(vol_db256: i16, min_db256: i16) -> u32 {
    if vol_db256 >= 0 {
        return UNITY;
    }
    if vol_db256 <= min_db256 {
        return 0;
    }
    // -vol in 1/256 dB: whole dB and fraction.
    let att: u32 = (-(vol_db256 as i32)) as u32;
    let db = att / 256;
    let frac = att % 256;
    if db >= 96 {
        return 0;
    }
    let g0 = DB_TABLE[db as usize] as u32;
    let g1 = DB_TABLE[(db + 1) as usize] as u32;
    // g0 >= g1; interpolate.
    g0 - ((g0 - g1) * frac) / 256
}

/// Q16 gain for 0, -1, ..., -96 dB: round(65536 * 10^(-k/20)).
pub const DB_TABLE: [u16; 97] = [
    65535, 58409, 52057, 46396, 41350, 36854, 32846, 29274, 26090, 23253, 20724, 18471, 16462, 14672,
    13076, 11654, 10387, 9257, 8250, 7353, 6554, 5841, 5206, 4640, 4135, 3685, 3285, 2927, 2609, 2325,
    2072, 1847, 1646, 1467, 1308, 1165, 1039, 926, 825, 735, 655, 584, 521, 464, 414, 369, 328, 293,
    261, 233, 207, 185, 165, 147, 131, 117, 104, 93, 83, 74, 66, 58, 52, 46, 41, 37, 33, 29, 26, 23,
    21, 18, 16, 15, 13, 12, 10, 9, 8, 7, 7, 6, 5, 5, 4, 4, 3, 3, 3, 2, 2, 2, 2, 1, 1, 1, 1,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_table_matches_formula() {
        for (k, &g) in DB_TABLE.iter().enumerate() {
            let exact = (65536.0 * 10f64.powf(-(k as f64) / 20.0)).round().min(65535.0) as u16;
            assert_eq!(g, exact, "k={k}");
        }
    }

    proptest::proptest! {
        #[test]
        fn s16_roundtrip(b0: u8, b1: u8) {
            proptest::prop_assert_eq!(slot_to_s16le(apply_gain(s16le_to_slot(b0, b1), UNITY)), (b0, b1));
            proptest::prop_assert_eq!(s16le_to_slot(b0, b1), i16_to_slot(i16::from_le_bytes([b0, b1])));
        }

        #[test]
        fn s24_roundtrip(b0: u8, b1: u8, b2: u8) {
            proptest::prop_assert_eq!(slot_to_s24le(apply_gain(s24le_to_slot(b0, b1, b2), UNITY)), (b0, b1, b2));
        }

        #[test]
        fn gain_bounded(s: i32, g in 0u32..=UNITY) {
            let o = apply_gain(s, g) as i64;
            proptest::prop_assert!(o.abs() <= (s as i64).abs());
        }

        #[test]
        fn volume_monotonic(a: i16, b: i16) {
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            proptest::prop_assert!(uac_volume_to_gain(lo, -96 * 256) <= uac_volume_to_gain(hi, -96 * 256));
        }
    }
}
