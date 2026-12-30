//! Request helpers: the Host check and form decoding.

pub(super) fn allowed(host: &str, port: u16) -> bool {
    let host = host.to_ascii_lowercase();
    if host == format!("localhost:{port}") || host == format!("127.0.0.1:{port}") {
        return true;
    }
    let valid = |p: &str| (1..=5).contains(&p.len()) && p.bytes().all(|c| c.is_ascii_digit());
    let name = match host.split_once(':') {
        None => host.as_str(),
        Some((name, p)) if valid(p) => name,
        _ => return false,
    };
    name.strip_suffix(".ts.net").is_some_and(|prefix| {
        prefix.split('.').all(|s| {
            (1..=63).contains(&s.len())
                && !s.starts_with('-')
                && !s.ends_with('-')
                && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    })
}

pub(super) fn decode(s: &str) -> String {
    let mut bytes = s.as_bytes();
    let mut out = Vec::new();
    while let Some((&c, rest)) = bytes.split_first() {
        bytes = rest;
        match (c, rest) {
            (b'%', [a, b, tail @ ..]) if a.is_ascii_hexdigit() && b.is_ascii_hexdigit() => {
                out.push(u8::from_str_radix(std::str::from_utf8(&rest[..2]).unwrap(), 16).unwrap());
                bytes = tail;
            }
            (b'+', _) => out.push(b' '),
            _ => out.push(c),
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
