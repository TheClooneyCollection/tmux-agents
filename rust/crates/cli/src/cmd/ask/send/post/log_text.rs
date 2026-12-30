//! The mission log text of a send, as the Perl one-liners in `bin/tmux-ask`
//! built it: the first line, and the report pointer record.

/// `perl -CSDA -0777 -pe 's/[\r\n].*//s; s/\t/ /g; $_=substr($_,0,240)'`.
pub(super) fn first_line(report: &[u8]) -> String {
    let text = String::from_utf8_lossy(report);
    let line = text.split(['\r', '\n']).next().unwrap_or_default();
    line.replace('\t', " ").chars().take(240).collect()
}

/// A string as `JSON::PP` encodes it: no `/` escape, other control
/// characters as lowercase `\u00xx`, the rest verbatim.
fn string(value: &str, out: &mut String) {
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x0c' => out.push_str("\\f"),
            '\x08' => out.push_str("\\b"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// `JSON::PP->new->encode({report, summary, time, expires, source})`, the
/// pointer to a retained report, kept for a week.
pub(super) fn pointer_record(id: &str, summary: &str, now: i64) -> String {
    let mut out = String::from("{\"report\":");
    string(id, &mut out);
    out.push_str(",\"summary\":");
    string(summary, &mut out);
    let expires = now + 604_800;
    out.push_str(&format!(
        ",\"time\":{now},\"expires\":{expires},\"source\":\"report\"}}"
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_line_stops_at_any_line_break() {
        assert_eq!(first_line(b"a\tb\r\nnext"), "a b");
        assert_eq!(first_line(b""), "");
        let long = "\u{e9}".repeat(300);
        assert_eq!(first_line(long.as_bytes()).chars().count(), 240);
    }

    #[test]
    fn pointer_records_escape_as_json_pp() {
        let got = pointer_record("m1", "a\"b\\c/d\u{1}\u{e9}", 10);
        let want = "{\"report\":\"m1\",\"summary\":\"a\\\"b\\\\c/d\\u0001\u{e9}\",\"time\":10,\"expires\":604810,\"source\":\"report\"}";
        assert_eq!(got, want);
    }
}
