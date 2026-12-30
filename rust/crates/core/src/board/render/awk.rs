//! awk value comparisons and byte helpers the board renderer shares.

use crate::list::timefmt::{looks_numeric, number};

/// awk `==` between two values that may be unset or numeric strings.
pub(super) fn awk_eq(a: Option<&[u8]>, b: Option<&[u8]>) -> bool {
    match (a, b) {
        (None, None) => true,
        (None, Some(s)) | (Some(s), None) => {
            if looks_numeric(s) {
                number(s) == 0.0
            } else {
                s.is_empty()
            }
        }
        (Some(a), Some(b)) => {
            if looks_numeric(a) && looks_numeric(b) {
                number(a) == number(b)
            } else {
                a == b
            }
        }
    }
}

/// awk `>=` between two fields.
pub(super) fn awk_ge(a: &[u8], b: &[u8]) -> bool {
    if looks_numeric(a) && looks_numeric(b) {
        number(a) >= number(b)
    } else {
        a >= b
    }
}

/// awk `index(hay, needle) != 0`.
pub(super) fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// `"|" id "|"`, the awk's visited-list entry.
pub(super) fn bar(id: &[u8]) -> Vec<u8> {
    [b"|", id, b"|"].concat()
}

pub(super) fn spaces(n: i64) -> Vec<u8> {
    vec![b' '; n.max(0) as usize]
}

pub(super) fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}
