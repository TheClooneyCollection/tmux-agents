//! Standard padded base64, as Perl's `MIME::Base64` writes it.

/// The standard alphabet.
pub const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `encode_base64(DATA, "")`: padded, no line breaks.
pub fn encode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len().div_ceil(3) * 4);
    for part in data.chunks(3) {
        let mut buf = [0; 4];
        buf[1..=part.len()].copy_from_slice(part);
        let n = u32::from_be_bytes(buf);
        for i in 0..4 {
            let digit = ALPHABET[((n >> (18 - i * 6)) & 63) as usize];
            out.push(if i > part.len() { b'=' } else { digit });
        }
    }
    out
}

/// `decode_base64` of text with at most two `=` of padding and only
/// alphabet digits before it, else `None`. Whole bytes only: a short tail
/// is dropped.
pub fn decode(text: &[u8]) -> Option<Vec<u8>> {
    let body = text
        .strip_suffix(b"==")
        .or_else(|| text.strip_suffix(b"="))
        .unwrap_or(text);
    let (mut out, mut acc, mut bits) = (Vec::new(), 0u32, 0);
    for c in body {
        let digit = ALPHABET.iter().position(|d| d == c)? as u32;
        acc = (acc << 6 | digit) & 0xffff;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

#[test]
fn round_trip_and_strictness() {
    assert_eq!(encode(b""), b"");
    assert_eq!(encode(b"A"), b"QQ==");
    assert_eq!(encode(b"AB"), b"QUI=");
    assert_eq!(encode(b"ABC"), b"QUJD");
    assert_eq!(decode(b"QQ==").unwrap(), b"A");
    assert_eq!(decode(b"QUI").unwrap(), b"AB");
    assert_eq!(decode(b"QUJDRA").unwrap(), b"ABCD");
    assert_eq!(decode(b"Q").unwrap(), b"");
    assert_eq!(decode(b"Q Q="), None);
    assert_eq!(decode(b"QQ==="), None);
}
