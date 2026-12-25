//! Shared constant-time comparison and hexadecimal encoding helpers.

use subtle::ConstantTimeEq;

const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";

/// Compares two byte slices in constant time with respect to their contents.
///
/// Returns `false` when the slices have different lengths, matching `subtle::ConstantTimeEq`
/// slice semantics without short-circuiting on the first differing byte for equal-length inputs.
#[inline]
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    bool::from(a.ct_eq(b))
}

/// Encodes `bytes` as lowercase hexadecimal without intermediate per-byte formatting allocations.
pub fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX_LOWER[(b >> 4) as usize] as char);
        out.push(HEX_LOWER[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{constant_time_eq, hex_encode};

    #[test]
    fn constant_time_eq_handles_equal_mismatch_empty_and_lengths() {
        assert!(constant_time_eq(b"", b""));
        assert!(constant_time_eq(b"aether-secret", b"aether-secret"));
        assert!(!constant_time_eq(b"aether-secret", b"aether-secreT"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
        assert!(!constant_time_eq(b"abcd", b"abc"));
        assert!(!constant_time_eq(b"", b"\0"));
        let mut padded = b"token".to_vec();
        padded.extend(std::iter::repeat_n(0u8, 64));
        assert!(!constant_time_eq(b"token", &padded));
    }

    #[test]
    fn hex_encode_outputs_lowercase_two_chars_per_byte() {
        assert_eq!(hex_encode(&[]), "");
        assert_eq!(
            hex_encode(&[0x00, 0x0f, 0x10, 0xab, 0xcd, 0xef, 0xff]),
            "000f10abcdef ff".replace(' ', "")
        );
    }
}
