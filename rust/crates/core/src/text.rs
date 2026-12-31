/// Board display cleaning includes DEL but leaves C1 controls alone.
pub fn clean(value: &str) -> String {
    value.replace(|c: char| c.is_ascii_control(), " ")
}

pub fn number(value: &str) -> u64 {
    if value.bytes().all(|b| b.is_ascii_digit()) {
        value.parse().unwrap_or_default()
    } else {
        0
    }
}

pub fn quote(value: &str) -> String {
    if !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_~./=:-".contains(&b))
    {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

#[test]
fn board_and_config() {
    assert_eq!(
        clean("é🦀\t\n\r\x08\x0c\0\x1b\x7f\u{85}\"\\"),
        "é🦀        \u{85}\"\\"
    );
    assert_eq!(number("0012"), 12);
    assert_eq!(number("+12"), 0);
    assert_eq!(quote("o'h"), "'o'\\''h'");
    assert_eq!(quote(""), "''");
    assert_eq!(quote("a_b~./=:-"), "a_b~./=:-");
}

/// `tail -n N`: the last `n` lines, an unterminated last line included.
pub fn last_lines(data: &[u8], n: usize) -> &[u8] {
    if n == 0 {
        return &[];
    }
    let body = data.strip_suffix(b"\n").unwrap_or(data);
    let mut breaks = body.iter().enumerate().filter(|(_, &b)| b == b'\n');
    match breaks.nth_back(n - 1) {
        Some((i, _)) => &data[i + 1..],
        None => data,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_lines_match_tail_n() {
        let data = b"a\nb\nc\n";
        assert_eq!(last_lines(data, 0), b"");
        assert_eq!(last_lines(data, 1), b"c\n");
        assert_eq!(last_lines(data, 2), b"b\nc\n");
        assert_eq!(last_lines(data, 9), data);
        assert_eq!(last_lines(b"a\nb", 1), b"b");
        assert_eq!(last_lines(b"\n\n", 1), b"\n");
        assert_eq!(last_lines(b"", 3), b"");
    }
}
