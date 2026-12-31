//! The 4.0 mission formats read back as the old bytes, so every parser
//! keeps working until S8b switches the writers. A record that is one JSON
//! object becomes `key=value` lines, an array value one line per item; a
//! log or task line that is a JSON array of strings becomes its TSV row.
//! Anything else stays as it is, so a file of mixed lines reads too.
use serde_json::Value;
use std::path::Path;

/// The bytes of a record, log or task file, chosen by its extension.
pub fn by_name(path: &Path, raw: Vec<u8>) -> Vec<u8> {
    match path.extension().and_then(|e| e.to_str()) {
        Some("mission") => record(raw),
        Some("log" | "tasks") => rows(raw),
        _ => raw,
    }
}

pub fn record(raw: Vec<u8>) -> Vec<u8> {
    if raw.trim_ascii_start().first() != Some(&b'{') {
        return raw;
    }
    let Ok(Value::Object(map)) = serde_json::from_slice(&raw) else {
        return raw;
    };
    let mut out = Vec::new();
    for (key, value) in map {
        let values = match value {
            Value::Array(items) => items,
            other => vec![other],
        };
        for value in values {
            out.extend(format!("{key}={}\n", text(value)).as_bytes());
        }
    }
    out
}

pub fn rows(raw: Vec<u8>) -> Vec<u8> {
    if !raw
        .split(|&b| b == b'\n')
        .any(|line| line.first() == Some(&b'['))
    {
        return raw;
    }
    let mut out = Vec::with_capacity(raw.len());
    for line in raw.split_inclusive(|&b| b == b'\n') {
        let (body, end) = line.strip_suffix(b"\n").map_or((line, ""), |b| (b, "\n"));
        match row(body) {
            Some(columns) => out.extend(format!("{}{end}", columns.join("\t")).as_bytes()),
            None => out.extend(line),
        }
    }
    out
}

fn row(line: &[u8]) -> Option<Vec<String>> {
    if line.first() != Some(&b'[') {
        return None;
    }
    let Ok(Value::Array(items)) = serde_json::from_slice(line) else {
        return None;
    };
    items
        .into_iter()
        .map(|v| v.as_str().map(str::to_owned))
        .collect()
}

fn text(value: Value) -> String {
    match value {
        Value::String(s) => s,
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_and_rows_read_back_as_the_old_bytes() {
        let json = br#"{"doc":["a.md","b.md"],"id":"M1","n":2}"#.to_vec();
        assert_eq!(record(json), b"doc=a.md\ndoc=b.md\nid=M1\nn=2\n");
        assert_eq!(record(b"id=M1\n".to_vec()), b"id=M1\n");
        assert_eq!(record(b"{broken\n".to_vec()), b"{broken\n");
        let mixed = b"[\"1\",\"me\",\"note\",\"text\"]\n2\tme\tdone\tok\n[1]\n".to_vec();
        assert_eq!(rows(mixed), b"1\tme\tnote\ttext\n2\tme\tdone\tok\n[1]\n");
        assert_eq!(rows(b"[\"x\"]".to_vec()), b"x");
        let path = Path::new("/m/M1.tasks");
        assert_eq!(
            by_name(path, b"[\"T1\",\"open\"]\n".to_vec()),
            b"T1\topen\n"
        );
    }
}
