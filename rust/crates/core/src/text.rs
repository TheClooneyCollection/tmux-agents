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

/// `'VALUE'` for the shell, each `'` as `'\''`.
pub fn quoted(value: &[u8]) -> Vec<u8> {
    let mut out = vec![b'\''];
    for &b in value {
        match b {
            b'\'' => out.extend_from_slice(b"'\\''"),
            _ => out.push(b),
        }
    }
    out.push(b'\'');
    out
}

/// VALUE bare when every byte is shell safe, else [`quoted`].
pub fn quote(value: &[u8]) -> Vec<u8> {
    let safe = |b: &u8| b.is_ascii_alphanumeric() || b"_~./=:-".contains(b);
    match !value.is_empty() && value.iter().all(safe) {
        true => value.to_vec(),
        false => quoted(value),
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
    assert_eq!(quote(b"o'h"), b"'o'\\''h'");
    assert_eq!(quote(b""), b"''");
    assert_eq!(quote(b"a_b~./=:-"), b"a_b~./=:-");
    assert_eq!(quoted(b"a"), b"'a'");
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

/// `column -t -s TAB`: tab separated cells padded to each column's display
/// width plus two spaces. Empty lines go; the last cell is not padded.
pub fn table(text: &str) -> String {
    let rows: Vec<Vec<&str>> = text
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| l.split('\t').collect())
        .collect();
    let cells = |s: &str| crate::list::width::cells(s.as_bytes()) as usize;
    let mut widths = Vec::new();
    for row in &rows {
        widths.resize(widths.len().max(row.len()), 0);
        for (w, cell) in widths.iter_mut().zip(row) {
            *w = (*w).max(cells(cell));
        }
    }
    let mut out = String::new();
    for row in rows {
        let last = row.iter().rposition(|c| !c.is_empty()).unwrap_or(0);
        for (i, (cell, w)) in row.iter().zip(&widths).take(last + 1).enumerate() {
            out.push_str(cell);
            if i < last {
                out.extend(std::iter::repeat_n(' ', w + 2 - cells(cell)));
            }
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_pads_display_width_like_column() {
        assert_eq!(table(""), "");
        assert_eq!(
            table("a\tbb\tc\nlonger\tx\tyy\n\ne\n"),
            "a       bb  c\nlonger  x   yy\ne\n"
        );
        assert_eq!(table("é\tbb\n日本\tx\n"), "é     bb\n日本  x\n");
        assert_eq!(table("a\t\tc\nbb\tx\t\n"), "a      c\nbb  x\n");
    }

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
