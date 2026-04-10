//! Hex encoding/decoding utilities for 20-byte SHA-1 OIDs.
//!
//! Git object identifiers are 20-byte SHA-1 hashes. They are stored as raw
//! bytes in pack files and tree entries, but displayed and referenced as
//! 40-character lowercase hex strings. These helpers convert between the two
//! representations.

/// Convert a 40-character hex string to a 20-byte OID.
///
/// Returns `None` if the input is not exactly 40 valid hex characters.
pub fn hex_to_bytes(hex: &str) -> Option<[u8; 20]> {
    if hex.len() != 40 {
        return None;
    }
    let mut result = [0u8; 20];
    for (i, byte) in result.iter_mut().enumerate() {
        let hi = hex_digit(hex.as_bytes()[i * 2])?;
        let lo = hex_digit(hex.as_bytes()[i * 2 + 1])?;
        *byte = (hi << 4) | lo;
    }
    Some(result)
}

/// Convert a 20-byte OID to a 40-character lowercase hex string.
pub fn bytes_to_hex(bytes: &[u8; 20]) -> String {
    let mut s = String::with_capacity(40);
    for &b in bytes {
        s.push(HEX_CHARS[(b >> 4) as usize]);
        s.push(HEX_CHARS[(b & 0x0f) as usize]);
    }
    s
}

/// Hex digit lookup table for encoding.
const HEX_CHARS: [char; 16] = [
    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'a', 'b', 'c', 'd', 'e', 'f',
];

/// Decode a single ASCII hex digit to its numeric value (0-15).
fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let bytes: [u8; 20] = [
            0xde, 0xad, 0xbe, 0xef, 0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef, 0x00, 0x11,
            0x22, 0x33, 0x44, 0x55, 0x66, 0x77,
        ];
        let hex = bytes_to_hex(&bytes);
        assert_eq!(hex, "deadbeef0123456789abcdef0011223344556677");
        let decoded = hex_to_bytes(&hex).unwrap();
        assert_eq!(decoded, bytes);
    }

    #[test]
    fn hex_to_bytes_wrong_length() {
        assert!(hex_to_bytes("abcd").is_none());
    }

    #[test]
    fn hex_to_bytes_invalid_char() {
        assert!(hex_to_bytes("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz").is_none());
    }
}
