//! Mission records can contain non-UTF8 briefs. Only LF separates lines.
pub fn lines_of(raw: &[u8]) -> impl Iterator<Item = &[u8]> {
    raw.split_inclusive(|&b| b == b'\n')
        .map(|line| line.strip_suffix(b"\n").unwrap_or(line))
}

pub type Field<'a> = (&'a [u8], &'a [u8]);

/// Like Python dict, keep the first position and the last value.
pub fn fields(raw: &[u8]) -> Vec<Field<'_>> {
    let mut result: Vec<Field> = Vec::new();
    for line in lines_of(raw) {
        if let Some(i) = line.iter().position(|&b| b == b'=') {
            let (key, value) = (&line[..i], &line[i + 1..]);
            if let Some(entry) = result.iter_mut().find(|entry| entry.0 == key) {
                entry.1 = value;
            } else {
                result.push((key, value));
            }
        }
    }
    result
}

pub type Owned = Vec<(Vec<u8>, Vec<u8>)>;

/// A record in the 4.0 format, one JSON object: strings as they are, null
/// as empty, other values as their JSON text. None for any other bytes.
pub fn json_fields(raw: &[u8]) -> Option<Owned> {
    if raw.trim_ascii_start().first() != Some(&b'{') {
        return None;
    }
    let serde_json::Value::Object(map) = serde_json::from_slice(raw).ok()? else {
        return None;
    };
    let text = |v: serde_json::Value| match v {
        serde_json::Value::String(s) => s.into_bytes(),
        serde_json::Value::Null => Vec::new(),
        other => other.to_string().into_bytes(),
    };
    Some(
        map.into_iter()
            .map(|(k, v)| (k.into_bytes(), text(v)))
            .collect(),
    )
}

/// A record that is one JSON object as `key=value` lines, an array value
/// one line per item, so byte parsers and editors keep working. Other
/// bytes come back as they are.
pub fn old_lines(raw: Vec<u8>) -> Vec<u8> {
    if raw.trim_ascii_start().first() != Some(&b'{') {
        return raw;
    }
    let Ok(serde_json::Value::Object(map)) = serde_json::from_slice(&raw) else {
        return raw;
    };
    let mut out = Vec::new();
    for (key, value) in map {
        let values = match value {
            serde_json::Value::Array(items) => items,
            other => vec![other],
        };
        for value in values {
            out.extend(format!("{key}={}\n", text(value)).as_bytes());
        }
    }
    out
}

fn text(value: serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s,
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// A record in either format, so readers load what S8b's migrate writes.
pub fn any_fields(raw: &[u8]) -> Owned {
    json_fields(raw).unwrap_or_else(|| {
        fields(raw)
            .into_iter()
            .map(|(k, v)| (k.to_vec(), v.to_vec()))
            .collect()
    })
}

/// Preserve untouched lines verbatim, append edits at their last position.
pub fn write(raw: &[u8], edits: &[Field]) -> Vec<u8> {
    let mut out = Vec::new();
    for line in lines_of(raw) {
        let key = line.split(|&b| b == b'=').next().unwrap();
        if !edits.iter().any(|edit| edit.0 == key) {
            out.extend_from_slice(line);
            out.push(b'\n');
        }
    }
    for (i, &(key, value)) in edits.iter().enumerate() {
        if !edits[i + 1..].iter().any(|edit| edit.0 == key) {
            out.extend_from_slice(key);
            out.push(b'=');
            out.extend_from_slice(value);
            out.push(b'\n');
        }
    }
    if out.is_empty() {
        out.push(b'\n');
    }
    out
}

#[test]
fn records_in_either_format() {
    let owned = |pairs: &[(&str, &str)]| -> Owned {
        pairs
            .iter()
            .map(|(k, v)| (k.as_bytes().to_vec(), v.as_bytes().to_vec()))
            .collect()
    };
    let json = br#" {"name":"a=b","n":3,"pid":null,"kind":"claude"}"#;
    assert_eq!(
        any_fields(json),
        owned(&[("kind", "claude"), ("n", "3"), ("name", "a=b"), ("pid", "")])
    );
    assert_eq!(
        any_fields(b"name=x\nkind=y\n"),
        owned(&[("name", "x"), ("kind", "y")])
    );
    assert_eq!(any_fields(b"{oops=1\n"), owned(&[("{oops", "1")]));
    assert_eq!(json_fields(b"[1]"), None);
}

#[test]
fn mission_fields_and_write() {
    let raw = b"b=1\nweird\nother==x\r\nb=2\n\n";
    let expected: &[Field] = &[(b"b", b"2"), (b"other", b"=x\r")];
    assert_eq!(fields(raw), expected);
    assert_eq!(
        write(raw, &[(b"b", b"3"), (b"a", b""), (b"b", b"4")]),
        b"weird\nother==x\r\n\na=\nb=4\n"
    );
    assert_eq!(write(b"x=\xff", &[]), b"x=\xff\n");
    assert_eq!(write(b"", &[]), b"\n");
}
