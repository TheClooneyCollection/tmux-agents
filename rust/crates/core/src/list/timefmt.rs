//! Number and time formatting, ported from `bin/tmux-agents-list.awk`.
//!
//! Values follow awk arithmetic: doubles, `int()` truncation, and fields that
//! look numeric comparing as numbers.

/// The awk `numeric`: one or more ASCII digits and nothing else.
pub fn numeric(s: &[u8]) -> bool {
    !s.is_empty() && s.iter().all(u8::is_ascii_digit)
}

/// Length of the longest decimal number prefix of `s`: an optional sign,
/// digits with an optional fraction, and an optional exponent.
fn number_prefix(s: &[u8]) -> usize {
    let digits = |from: usize| s[from..].iter().take_while(|b| b.is_ascii_digit()).count();
    let mut at = usize::from(matches!(s.first(), Some(b'+' | b'-')));
    let int = digits(at);
    at += int;
    let mut frac = 0;
    if s.get(at) == Some(&b'.') {
        frac = digits(at + 1);
        if int + frac > 0 {
            at += 1 + frac;
        }
    }
    if int + frac == 0 {
        return 0;
    }
    if matches!(s.get(at), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(s.get(at + 1), Some(b'+' | b'-')));
        let exp = digits(at + 1 + sign);
        if exp > 0 {
            at += 1 + sign + exp;
        }
    }
    at
}

fn is_blank(b: &u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'\x0b' | b'\x0c')
}

/// String to number as awk converts it: leading blanks, then the longest
/// number prefix, 0 when there is none.
pub fn number(s: &[u8]) -> f64 {
    let start = s.iter().take_while(|b| is_blank(b)).count();
    let s = &s[start..];
    let len = number_prefix(s);
    std::str::from_utf8(&s[..len])
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(0.0)
}

/// Whether a field is a numeric string (POSIX strnum): blanks, a number,
/// blanks, and nothing else. Such fields compare numerically.
pub fn looks_numeric(s: &[u8]) -> bool {
    let start = s.iter().take_while(|b| is_blank(b)).count();
    let rest = &s[start..];
    let len = number_prefix(rest);
    len > 0 && rest[len..].iter().all(is_blank)
}

/// A field compared with the constant 1, as in `$11==1`.
pub fn field_is_one(s: &[u8]) -> bool {
    looks_numeric(s) && number(s) == 1.0
}

/// An awk number printed as a string, for the integral values used here.
pub fn int_string(n: f64) -> String {
    (n.trunc() as i64).to_string()
}

/// `elapsed`: the largest whole unit only.
pub fn elapsed(n: f64) -> String {
    let n = n.max(0.0);
    if n < 60.0 {
        format!("{}s", int_string(n))
    } else if n < 3600.0 {
        format!("{}m", int_string(n / 60.0))
    } else if n < 86400.0 {
        format!("{}h", int_string(n / 3600.0))
    } else {
        format!("{}d", int_string(n / 86400.0))
    }
}

/// `duration`: like `elapsed`, plus the next unit from an hour up.
pub fn duration(n: f64) -> String {
    let n = n.max(0.0);
    if n < 60.0 {
        return format!("{}s", int_string(n));
    }
    if n < 3600.0 {
        return format!("{}m", int_string(n / 60.0));
    }
    let (big, unit, small, small_unit) = if n < 86400.0 {
        (n / 3600.0, "h", (n % 3600.0 / 60.0).trunc(), "m")
    } else {
        (n / 86400.0, "d", (n % 86400.0 / 3600.0).trunc(), "h")
    };
    let mut out = format!("{}{unit}", int_string(big));
    if small != 0.0 {
        out.push_str(&format!("{}{small_unit}", int_string(small)));
    }
    out
}

/// `timecell`: age since `since` and worked time, each only when numeric.
pub fn timecell(now: f64, since: &[u8], work: &[u8]) -> String {
    let mut out = String::new();
    if numeric(since) {
        out.push_str(&elapsed(now - number(since)));
    }
    if numeric(work) {
        if numeric(since) {
            out.push_str(" · ");
        }
        out.push_str("worked ");
        out.push_str(&duration(number(work)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_is_digits_only() {
        assert!(numeric(b"0"));
        assert!(numeric(b"0123"));
        assert!(!numeric(b""));
        assert!(!numeric(b"-"));
        assert!(!numeric(b"1.5"));
        assert!(!numeric(b" 1"));
    }

    #[test]
    fn numbers_convert_like_awk() {
        assert_eq!(number(b""), 0.0);
        assert_eq!(number(b"12abc"), 12.0);
        assert_eq!(number(b"  7"), 7.0);
        assert_eq!(number(b"1.5e2x"), 150.0);
        assert_eq!(number(b"1e"), 1.0);
        assert_eq!(number(b"-3"), -3.0);
        assert_eq!(number(b".5"), 0.5);
        assert_eq!(number(b"."), 0.0);
        assert_eq!(number(b"abc"), 0.0);
    }

    #[test]
    fn fields_equal_one() {
        for yes in [&b"1"[..], b"01", b"1.0", b" 1 ", b"+1", b"1e0", b"0.1e1"] {
            assert!(field_is_one(yes), "{yes:?}");
        }
        for no in [&b""[..], b"0", b"2", b"1x", b"x1", b"-", b"one", b"1 2"] {
            assert!(!field_is_one(no), "{no:?}");
        }
    }

    #[test]
    fn elapsed_units() {
        assert_eq!(elapsed(-5.0), "0s");
        assert_eq!(elapsed(0.0), "0s");
        assert_eq!(elapsed(59.9), "59s");
        assert_eq!(elapsed(60.0), "1m");
        assert_eq!(elapsed(3599.0), "59m");
        assert_eq!(elapsed(3600.0), "1h");
        assert_eq!(elapsed(86399.0), "23h");
        assert_eq!(elapsed(86400.0), "1d");
        assert_eq!(elapsed(864000.0), "10d");
    }

    #[test]
    fn duration_units() {
        assert_eq!(duration(-1.0), "0s");
        assert_eq!(duration(42.0), "42s");
        assert_eq!(duration(60.0), "1m");
        assert_eq!(duration(3599.0), "59m");
        assert_eq!(duration(3600.0), "1h");
        assert_eq!(duration(3660.0), "1h1m");
        assert_eq!(duration(7199.0), "1h59m");
        assert_eq!(duration(86400.0), "1d");
        assert_eq!(duration(90000.0), "1d1h");
        assert_eq!(duration(86400.0 + 3599.0), "1d");
    }

    #[test]
    fn timecells() {
        assert_eq!(timecell(100.0, b"40", b"-"), "1m");
        assert_eq!(timecell(100.0, b"-", b"3660"), "worked 1h1m");
        assert_eq!(timecell(100.0, b"40", b"5"), "1m · worked 5s");
        assert_eq!(timecell(100.0, b"200", b""), "0s");
        assert_eq!(timecell(100.0, b"", b""), "");
    }
}
