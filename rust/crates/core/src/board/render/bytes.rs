//! Byte helpers the board renderer shares.

pub(super) fn spaces(n: i64) -> Vec<u8> {
    vec![b' '; n.max(0) as usize]
}

pub(super) fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}
