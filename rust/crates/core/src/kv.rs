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
