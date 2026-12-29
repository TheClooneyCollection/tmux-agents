//! Only LF delimits lines. Keep unrelated fields byte-exact.
pub use crate::kv::lines_of as lines;
pub fn field<'a>(raw: &'a [u8], key: &str) -> &'a [u8] {
    lines(raw)
        .filter_map(|l| l.strip_prefix(key.as_bytes())?.strip_prefix(b"="))
        .last()
        .unwrap_or_default()
}
pub fn positive(s: &str) -> bool {
    !s.is_empty() && !s.starts_with('0') && s.bytes().all(|b| b.is_ascii_digit())
}
pub fn id(s: &str) -> Option<(&str, &str)> {
    let s = s.strip_prefix('M')?;
    let (a, b) = match s.split_once('-') {
        Some((a, b)) if positive(b) => (a, b),
        Some(_) => return None,
        None => (s, ""),
    };
    positive(a).then_some((a, b))
}
pub fn member(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let mut cols = line.split(|b| *b == b'\t');
    if !matches!(cols.nth(2)?, b"progress" | b"spawn") {
        return None;
    }
    let body = cols.next()?.strip_prefix(b"spawned ")?.strip_suffix(b")")?;
    let i = body.iter().position(|b| *b == b' ')?;
    let role = body[i + 1..].strip_prefix(b"(")?;
    (i > 0 && !role.is_empty() && !role.iter().any(|c| b" ()".contains(c)))
        .then_some((&body[..i], role))
}
pub fn helpers(log: &[u8]) -> usize {
    lines(log)
        .filter_map(member)
        .filter(|(_, r)| *r != b"interface")
        .count()
}

pub type Edits = Vec<(String, String)>;
pub fn edited(raw: &[u8], edits: &Edits) -> Vec<u8> {
    let values: Vec<_> = edits
        .iter()
        .map(|(k, v)| (k.as_bytes(), encode(v)))
        .collect();
    let fields: Vec<_> = values.iter().map(|(k, v)| (*k, v.as_slice())).collect();
    crate::kv::write(raw, &fields)
}
pub fn document(raw: &[u8], root: &str, path: &str) -> Vec<u8> {
    let obsolete = [
        format!("doc={path}"),
        format!("doc-root=repo:{path}"),
        format!("doc-root=worktree:{path}"),
    ];
    let mut out = Vec::new();
    for line in lines(raw) {
        if !obsolete.iter().any(|v| v.as_bytes() == line) {
            out.extend(line);
            out.push(b'\n');
        }
    }
    if !root.is_empty() {
        out.extend(format!("doc={path}\ndoc-root={root}:{path}\n").as_bytes());
    }
    out
}

/// Reversible equivalent of Python's surrogateescape for mission text. NUL
/// cannot occur in argv. Double literal NULs found in files before escaping.
pub fn decode(raw: &[u8]) -> String {
    let mut out = String::new();
    for part in raw.utf8_chunks() {
        out.push_str(&part.valid().replace('\0', "\0\0"));
        for &byte in part.invalid() {
            out.push('\0');
            out.push(char::from(byte));
        }
    }
    out
}
pub fn encode(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch == '\0' {
            out.push(chars.next().unwrap_or_default() as u8)
        } else {
            out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes())
        }
    }
    out
}

/// Compare decimal suffixes without imposing a machine integer width.
#[derive(Default)]
pub struct Sequence(String);
impl Sequence {
    pub fn reserve(&mut self, s: &str) {
        let n = s.trim_start_matches('0');
        if n.bytes().all(|b| b.is_ascii_digit()) && (n.len(), n) > (self.0.len(), self.0.as_str()) {
            self.0 = n.into()
        }
    }
    pub fn successor(self) -> String {
        let mut digits = self.0.into_bytes();
        for d in digits.iter_mut().rev() {
            if *d < b'9' {
                *d += 1;
                return String::from_utf8(digits).unwrap();
            }
            *d = b'0';
        }
        digits.insert(0, b'1');
        String::from_utf8(digits).unwrap()
    }
}
#[test]
fn literal_bytes_and_decimal_suffixes() {
    let raw = b"bad\xff\xe2\x9a\0\t\x85\n";
    assert_eq!(encode(&decode(raw)), raw);
    let mut ids = Sequence::default();
    ids.reserve("00099");
    ids.reserve("10");
    ids.reserve("3a0");
    assert_eq!(ids.successor(), "100");
}
