//! Cell widths and truncation, ported from `bin/tmux-agents-list.awk`.
//!
//! The awk runs under `LC_ALL=C` and decodes UTF-8 by hand: the lead byte
//! alone decides the sequence length, continuation bytes are not checked, and
//! bytes past the end of the string read as 0. These helpers reproduce that
//! byte for byte, including for malformed input, rather than what a Unicode
//! library would report.

/// Cells one decoded code point occupies: 0 for controls and combining marks,
/// 2 for East Asian wide and emoji, 1 otherwise. `cp` may be negative or out
/// of range after decoding malformed bytes, as in the awk.
pub fn charwidth(cp: i64) -> i64 {
    if cp < 32
        || (127..160).contains(&cp)
        || (768..=879).contains(&cp)
        || (6832..=6911).contains(&cp)
        || (7616..=7679).contains(&cp)
        || (8203..=8207).contains(&cp)
        || (8234..=8238).contains(&cp)
        || (8294..=8297).contains(&cp)
        || (8400..=8447).contains(&cp)
        || (65024..=65039).contains(&cp)
        || (65056..=65071).contains(&cp)
        || (917760..=917999).contains(&cp)
    {
        return 0;
    }
    let wide = cp >= 4352
        && (cp <= 4447
            || cp == 8986
            || cp == 8987
            || cp == 9001
            || cp == 9002
            || (9193..=9196).contains(&cp)
            || cp == 9200
            || cp == 9203
            || (9725..=9726).contains(&cp)
            || (9748..=9749).contains(&cp)
            || (9800..=9811).contains(&cp)
            || cp == 9855
            || cp == 9875
            || cp == 9889
            || (9898..=9899).contains(&cp)
            || (9917..=9918).contains(&cp)
            || (9924..=9925).contains(&cp)
            || cp == 9934
            || cp == 9940
            || cp == 9962
            || (9970..=9971).contains(&cp)
            || cp == 9973
            || cp == 9978
            || cp == 9981
            || cp == 9989
            || (9994..=9995).contains(&cp)
            || cp == 10024
            || cp == 10060
            || cp == 10062
            || (10067..=10069).contains(&cp)
            || cp == 10071
            || (10133..=10135).contains(&cp)
            || cp == 10160
            || cp == 10175
            || (11035..=11036).contains(&cp)
            || cp == 11088
            || cp == 11093
            || ((11904..=42191).contains(&cp) && cp != 12351)
            || (44032..=55203).contains(&cp)
            || (63744..=64255).contains(&cp)
            || (65040..=65049).contains(&cp)
            || (65072..=65135).contains(&cp)
            || (65281..=65376).contains(&cp)
            || (65504..=65510).contains(&cp)
            || (127744..=129791).contains(&cp)
            || (131072..=262141).contains(&cp));
    if wide {
        2
    } else {
        1
    }
}

/// The awk `decode`: returns `(cells, bytes)` for the sequence at `at`.
/// `bytes` comes from the lead byte only and may run past the end of `s`.
pub fn decode(s: &[u8], at: usize) -> (i64, usize) {
    let byte = |i: usize| s.get(i).copied().map_or(0, i64::from);
    let b = byte(at);
    let (bytes, mut cp) = if b >= 240 {
        (4, b - 240)
    } else if b >= 224 {
        (3, b - 224)
    } else if b >= 192 {
        (2, b - 192)
    } else {
        (1, b)
    };
    for j in 1..bytes {
        cp = cp * 64 + byte(at + j) - 128;
    }
    (charwidth(cp), bytes)
}

/// Iterates `(start, end, cells)` per decoded sequence; `end` is clipped to
/// the string, as `substr` clips.
fn chars(s: &[u8]) -> impl Iterator<Item = (usize, usize, i64)> + '_ {
    let mut at = 0;
    std::iter::from_fn(move || {
        if at >= s.len() {
            return None;
        }
        let (w, bytes) = decode(s, at);
        let start = at;
        at += bytes;
        Some((start, at.min(s.len()), w))
    })
}

pub fn cells(s: &[u8]) -> i64 {
    chars(s).map(|(_, _, w)| w).sum()
}

/// Leading sequences that fit in `limit` cells. A zero limit still keeps
/// leading zero-width sequences; a negative one keeps nothing.
pub fn head(s: &[u8], limit: i64) -> Vec<u8> {
    let mut out = Vec::new();
    let mut used = 0;
    for (start, end, w) in chars(s) {
        if used + w > limit {
            break;
        }
        out.extend_from_slice(&s[start..end]);
        used += w;
    }
    out
}

/// Trailing sequences after skipping all but `limit` cells.
pub fn tail(s: &[u8], limit: i64) -> Vec<u8> {
    let mut skip = cells(s) - limit;
    let mut out = Vec::new();
    for (start, end, w) in chars(s) {
        if skip <= 0 {
            out.extend_from_slice(&s[start..end]);
        }
        skip -= w;
    }
    out
}

pub fn fit(s: &[u8], limit: i64) -> Vec<u8> {
    if cells(s) <= limit {
        return s.to_vec();
    }
    let mut out = head(s, limit - 1);
    out.extend_from_slice("…".as_bytes());
    out
}

pub fn compact(s: &[u8]) -> Vec<u8> {
    if cells(s) <= 26 {
        return s.to_vec();
    }
    let mut out = head(s, 11);
    out.extend_from_slice("…".as_bytes());
    out.extend(tail(s, 14));
    out
}

/// `s sprintf("%*s", width-cells(s), "")`. A negative field width
/// left-justifies in printf, so an overlong string still gains the
/// difference in spaces.
pub fn padded(s: &[u8], width: i64) -> Vec<u8> {
    let pad = (width - cells(s)).unsigned_abs() as usize;
    let mut out = s.to_vec();
    out.resize(s.len() + pad, b' ');
    out
}

/// `kind-proj-rest` becomes `kind·rest`, where `kind` is everything before
/// the first `-`.
pub fn localname(s: &[u8], proj: &[u8]) -> Vec<u8> {
    let kind = s.split(|&b| b == b'-').next().unwrap_or_default();
    let mut prefix = kind.to_vec();
    prefix.push(b'-');
    prefix.extend_from_slice(proj);
    prefix.push(b'-');
    match s.strip_prefix(prefix.as_slice()) {
        Some(rest) => {
            let mut out = kind.to_vec();
            out.extend_from_slice("·".as_bytes());
            out.extend_from_slice(rest);
            out
        }
        None => s.to_vec(),
    }
}

/// Drops carriage returns, turns tabs into spaces and breaks lines longer
/// than `width` cells. Existing newlines reset the count.
pub fn wrapped(s: &[u8], width: i64) -> Vec<u8> {
    let s: Vec<u8> = s
        .iter()
        .filter(|&&b| b != b'\r')
        .map(|&b| if b == b'\t' { b' ' } else { b })
        .collect();
    let mut out = Vec::new();
    let mut used = 0;
    for (start, end, w) in chars(&s) {
        let ch = &s[start..end];
        if ch == b"\n" {
            out.push(b'\n');
            used = 0;
            continue;
        }
        if used + w > width && used > 0 {
            out.push(b'\n');
            used = 0;
        }
        out.extend_from_slice(ch);
        used += w;
    }
    out
}

/// Exactly three wrapped lines, the third cut with `…` when more follow.
pub fn preview_lines(s: &[u8], width: i64) -> Vec<u8> {
    let text = wrapped(s, width);
    // awk's split gives no fields for an empty string.
    let lines: Vec<&[u8]> = if text.is_empty() {
        Vec::new()
    } else {
        text.split(|&b| b == b'\n').collect()
    };
    let mut out = Vec::new();
    for j in 0..3 {
        if j > 0 {
            out.push(b'\n');
        }
        let line = lines.get(j).copied().unwrap_or_default();
        if j == 2 && lines.len() > 3 {
            out.extend(head(line, width - 1));
            out.extend_from_slice("…".as_bytes());
        } else {
            out.extend_from_slice(line);
        }
    }
    out
}

/// The awk `waiting_report`: appends live waits to a row's report.
pub fn waiting_report(state: &[u8], livewaiting: &[u8], report: &[u8]) -> Vec<u8> {
    if livewaiting.is_empty() {
        return report.to_vec();
    }
    let mut out = if report.is_empty() || report == b"-" {
        if state == b"needs_you" {
            b"needs you".to_vec()
        } else {
            state.to_vec()
        }
    } else {
        report.to_vec()
    };
    out.extend_from_slice(" · waiting on ".as_bytes());
    out.extend_from_slice(livewaiting);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf8(cp: u32) -> Vec<u8> {
        char::from_u32(cp).unwrap().to_string().into_bytes()
    }

    #[test]
    fn charwidth_zero_ranges() {
        for (lo, hi) in [
            (-200, 31),
            (127, 159),
            (768, 879),
            (6832, 6911),
            (7616, 7679),
            (8203, 8207),
            (8234, 8238),
            (8294, 8297),
            (8400, 8447),
            (65024, 65039),
            (65056, 65071),
            (917760, 917999),
        ] {
            assert_eq!(charwidth(lo), 0, "{lo}");
            assert_eq!(charwidth(hi), 0, "{hi}");
        }
        for cp in [32, 126, 160, 767, 880, 6831, 6912, 7615, 7680, 8202, 8208] {
            assert_eq!(charwidth(cp), 1, "{cp}");
        }
        for cp in [8233, 8239, 8293, 8298, 8399, 8448, 65023, 917759, 918000] {
            assert_eq!(charwidth(cp), 1, "{cp}");
        }
    }

    #[test]
    fn charwidth_wide_ranges() {
        let ranges: &[(i64, i64)] = &[
            (4352, 4447),
            (8986, 8987),
            (9001, 9002),
            (9193, 9196),
            (9200, 9200),
            (9203, 9203),
            (9725, 9726),
            (9748, 9749),
            (9800, 9811),
            (9855, 9855),
            (9875, 9875),
            (9889, 9889),
            (9898, 9899),
            (9917, 9918),
            (9924, 9925),
            (9934, 9934),
            (9940, 9940),
            (9962, 9962),
            (9970, 9971),
            (9973, 9973),
            (9978, 9978),
            (9981, 9981),
            (9989, 9989),
            (9994, 9995),
            (10024, 10024),
            (10060, 10060),
            (10062, 10062),
            (10067, 10069),
            (10071, 10071),
            (10133, 10135),
            (10160, 10160),
            (10175, 10175),
            (11035, 11036),
            (11088, 11088),
            (11093, 11093),
            (11904, 12350),
            (12352, 42191),
            (44032, 55203),
            (63744, 64255),
            (65040, 65049),
            (65072, 65135),
            (65281, 65376),
            (65504, 65510),
            (127744, 129791),
            (131072, 262141),
        ];
        for &(lo, hi) in ranges {
            assert_eq!(charwidth(lo), 2, "{lo}");
            assert_eq!(charwidth(hi), 2, "{hi}");
            assert_ne!(charwidth(lo - 1), 2, "below {lo}");
            assert_ne!(charwidth(hi + 1), 2, "above {hi}");
        }
        // The one hole inside the CJK block; the zero ranges win over wide.
        assert_eq!(charwidth(12351), 1);
        assert_eq!(charwidth(65039), 0);
        assert_eq!(charwidth(65071), 0);
        assert_eq!(charwidth(65050), 1);
        assert_eq!(charwidth(65024), 0);
        assert_eq!(charwidth(65056), 0);
    }

    #[test]
    fn decode_reads_lead_byte_lengths() {
        assert_eq!(decode(b"a", 0), (1, 1));
        assert_eq!(decode(&utf8(0xe9), 0), (1, 2));
        assert_eq!(decode(&utf8(0x4e2d), 0), (2, 3));
        assert_eq!(decode(&utf8(0x1f600), 0), (2, 4));
        assert_eq!(decode(&utf8(0x301), 0), (0, 2));
        // A stray continuation byte is its own value: 0x80..0x9f are
        // controls, 0xa0..0xbf are one cell.
        assert_eq!(decode(b"\x80", 0), (0, 1));
        assert_eq!(decode(b"\xa0", 0), (1, 1));
        // 0xf8..0xff still read as four-byte leads.
        assert_eq!(decode(b"\xffabc", 0).1, 4);
        // A sequence cut by the end reads the missing bytes as 0, which
        // subtracts 128 per byte: e4 alone decodes to 8064, one cell.
        assert_eq!(decode(b"\xe4", 0), (1, 3));
        // Continuations are unchecked: e4 41 41 decodes to U+3001, wide.
        assert_eq!(decode(b"\xe4AA", 0), (2, 3));
        assert_eq!(decode(b"\xe4\xb8A", 0), (2, 3));
    }

    #[test]
    fn cells_on_wide_combining_and_invalid() {
        assert_eq!(cells(b""), 0);
        assert_eq!(cells("abc".as_bytes()), 3);
        assert_eq!(cells("中文".as_bytes()), 4);
        assert_eq!(cells("e\u{301}".as_bytes()), 1);
        assert_eq!(cells("🙂x".as_bytes()), 3);
        assert_eq!(cells(b"\xe4"), 1);
        // The lead swallows the next two bytes whatever they are.
        assert_eq!(cells(b"\xe4ab"), 2);
        assert_eq!(cells(b"\xe4abc"), 3);
    }

    #[test]
    fn head_and_tail() {
        let s = "ab中cd".as_bytes();
        assert_eq!(head(s, 3), b"ab");
        assert_eq!(head(s, 4), "ab中".as_bytes());
        assert_eq!(head(s, 0), b"");
        assert_eq!(head("\u{301}x".as_bytes(), 0), "\u{301}".as_bytes());
        assert_eq!(head("\u{301}x".as_bytes(), -1), b"");
        assert_eq!(tail(s, 2), b"cd");
        assert_eq!(tail(s, 3), b"cd");
        assert_eq!(tail(s, 4), "中cd".as_bytes());
        assert_eq!(tail(s, 10), s);
        // Zero-width marks right after the cut stay with the tail.
        assert_eq!(tail("ab\u{301}c".as_bytes(), 1), "\u{301}c".as_bytes());
        // Invalid sequences are copied as their clipped bytes.
        assert_eq!(head(b"a\xe4", 5), b"a\xe4");
        assert_eq!(tail(b"\xe4zz", 0), b"");
    }

    #[test]
    fn fit_compact_padded() {
        assert_eq!(fit(b"abcdef", 6), b"abcdef");
        assert_eq!(fit(b"abcdef", 4), "abc…".as_bytes());
        assert_eq!(fit("中中中".as_bytes(), 4), "中…".as_bytes());
        assert_eq!(fit(b"abc", 0), "…".as_bytes());
        let short = b"abcdefghijklmnopqrstuvwxyz";
        assert_eq!(compact(short), short);
        let long = b"seimu-jyaruga-map-audit-and-more";
        assert_eq!(compact(long), "seimu-jyaru…audit-and-more".as_bytes());
        assert_eq!(padded(b"ab", 5), b"ab   ");
        assert_eq!(padded("中".as_bytes(), 3), "中 ".as_bytes());
        assert_eq!(padded(b"abcd", 2), b"abcd  ");
    }

    #[test]
    fn localname_strips_project() {
        assert_eq!(
            localname(b"claude-proj-main", b"proj"),
            "claude·main".as_bytes()
        );
        assert_eq!(
            localname(b"claude-other-main", b"proj"),
            b"claude-other-main"
        );
        assert_eq!(localname(b"claude", b"proj"), b"claude");
        assert_eq!(localname(b"claude-proj-", b"proj"), "claude·".as_bytes());
    }

    #[test]
    fn wrapping_and_preview_lines() {
        assert_eq!(wrapped(b"a\tb\r\ncd", 10), b"a b\ncd");
        assert_eq!(wrapped(b"abcdef", 4), b"abcd\nef");
        assert_eq!(wrapped("a中".as_bytes(), 2), "a\n中".as_bytes());
        // A wide character wider than the width still takes a line alone.
        assert_eq!(wrapped("中中".as_bytes(), 1), "中\n中".as_bytes());
        assert_eq!(preview_lines(b"", 10), b"\n\n");
        assert_eq!(preview_lines(b"one", 10), b"one\n\n");
        assert_eq!(preview_lines(b"1\n2\n3", 10), b"1\n2\n3");
        assert_eq!(
            preview_lines(b"1\n2\n3456789\n4", 5),
            "1\n2\n3456…".as_bytes()
        );
        assert_eq!(
            preview_lines(b"abcdefghijkl", 4),
            "abcd\nefgh\nijkl".as_bytes()
        );
        assert_eq!(
            preview_lines(b"abcdefghijklm", 4),
            "abcd\nefgh\nijk…".as_bytes()
        );
    }

    #[test]
    fn waiting_reports() {
        assert_eq!(waiting_report(b"idle", b"", b"-"), b"-");
        assert_eq!(
            waiting_report(b"needs_you", b"w1, w2", b"-"),
            "needs you · waiting on w1, w2".as_bytes()
        );
        assert_eq!(
            waiting_report(b"idle", b"w1", b""),
            "idle · waiting on w1".as_bytes()
        );
        assert_eq!(
            waiting_report(b"idle", b"w1", b"busy"),
            "busy · waiting on w1".as_bytes()
        );
    }
}
