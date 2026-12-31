//! Numbers in tmux option text, and ages and durations in whole seconds.

/// One or more ASCII digits and nothing else.
pub fn numeric(s: &[u8]) -> bool {
    !s.is_empty() && s.iter().all(u8::is_ascii_digit)
}

/// A finite decimal number, surrounding blanks allowed.
fn parse(s: &[u8]) -> Option<f64> {
    let n: f64 = std::str::from_utf8(s).ok()?.trim().parse().ok()?;
    n.is_finite().then_some(n)
}

/// A number field: its decimal value, 0 when it holds none.
pub fn number(s: &[u8]) -> f64 {
    parse(s).unwrap_or(0.0)
}

/// Whether a field holds a number, compared as one rather than as text.
pub fn looks_numeric(s: &[u8]) -> bool {
    parse(s).is_some()
}

/// A flag field holding the number 1.
pub fn field_is_one(s: &[u8]) -> bool {
    parse(s) == Some(1.0)
}

/// The largest whole unit of `secs` seconds only.
pub fn age(secs: i64) -> String {
    let n = secs.max(0);
    match n {
        0..60 => format!("{n}s"),
        60..3600 => format!("{}m", n / 60),
        3600..86400 => format!("{}h", n / 3600),
        _ => format!("{}d", n / 86400),
    }
}

/// Like [`age`], plus the next unit from an hour up.
pub fn span(secs: i64) -> String {
    let n = secs.max(0);
    if n < 3600 {
        return age(n);
    }
    let (big, unit, small, small_unit) = if n < 86400 {
        (n / 3600, "h", n % 3600 / 60, "m")
    } else {
        (n / 86400, "d", n % 86400 / 3600, "h")
    };
    if small == 0 {
        format!("{big}{unit}")
    } else {
        format!("{big}{unit}{small}{small_unit}")
    }
}

/// [`age`] of a seconds value given as a number.
pub fn elapsed(n: f64) -> String {
    age(n as i64)
}

/// [`span`] of a seconds value given as a number.
pub fn duration(n: f64) -> String {
    span(n as i64)
}

/// The list's time cell: age since `since` and the time worked, each shown
/// only when known.
pub fn cell(now: i64, since: Option<i64>, work: Option<i64>) -> String {
    let age = since.map(|since| age(now - since));
    let work = work.map(|work| format!("worked {}", span(work)));
    age.into_iter().chain(work).collect::<Vec<_>>().join(" · ")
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
    fn numbers_are_whole_fields() {
        assert_eq!(number(b""), 0.0);
        assert_eq!(number(b"12abc"), 0.0);
        assert_eq!(number(b"  7"), 7.0);
        assert_eq!(number(b"1.5e2"), 150.0);
        assert_eq!(number(b"-3"), -3.0);
        assert_eq!(number(b".5"), 0.5);
        assert_eq!(number(b"."), 0.0);
        assert_eq!(number(b"inf"), 0.0);
        assert!(looks_numeric(b" 7 ") && !looks_numeric(b"7x") && !looks_numeric(b"-"));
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
    fn cells() {
        assert_eq!(cell(100, Some(40), None), "1m");
        assert_eq!(cell(100, None, Some(3660)), "worked 1h1m");
        assert_eq!(cell(100, Some(40), Some(5)), "1m · worked 5s");
        assert_eq!(cell(100, Some(200), None), "0s");
        assert_eq!(cell(100, None, None), "");
    }
}
