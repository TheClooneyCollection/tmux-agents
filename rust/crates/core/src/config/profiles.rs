//! Profile definitions are raw Unix bytes, including the agent arguments.
use super::projects::{Bytes, Error};

pub const ROLES: [&[u8]; 7] = [
    b"main",
    b"designer",
    b"interface",
    b"worker",
    b"reviewer",
    b"runner",
    b"researcher",
];

pub fn canonical(role: &[u8]) -> &[u8] {
    if role == b"secondary" {
        b"interface"
    } else {
        role
    }
}

pub fn valid(name: &[u8]) -> bool {
    name.first().is_some_and(u8::is_ascii_alphanumeric)
        && name
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(c))
}

pub fn error(message: &[u8], code: u8) -> Error {
    Error {
        code,
        stderr: [b"chain-profile: ", message, b"\n"].concat(),
    }
}

/// A profile in the 4.0 format, one JSON object of role to
/// `{"agent","args"}`, as the TSV rows [`rows`] checks. Other bytes come
/// back as they are.
pub fn old_rows(raw: Bytes) -> Bytes {
    if raw.trim_ascii_start().first() != Some(&b'{') {
        return raw;
    }
    let Ok(serde_json::Value::Object(map)) = serde_json::from_slice(&raw) else {
        return raw;
    };
    let mut out = Bytes::new();
    for (role, row) in map {
        let field = |k: &str| row.get(k).and_then(serde_json::Value::as_str).unwrap_or("");
        out.extend(format!("{role}\t{}\t{}\n", field("agent"), field("args")).as_bytes());
    }
    out
}

pub fn rows(data: &[u8]) -> Result<Bytes, Error> {
    let fail = |msg: &[u8]| error(msg, 255);
    if data.iter().any(|c| matches!(c,0..=8|11..=31|127)) {
        return Err(fail(b"control byte in definition"));
    }
    let mut slots = [None; ROLES.len()];
    let text = data.strip_suffix(b"\n").unwrap_or(data);
    for line in text.split(|&c| c == b'\n').filter(|_| !text.is_empty()) {
        let mut fields = line.split(|&c| c == b'\t');
        let (Some(role), Some(agent), Some(args), None) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            return Err(fail(b"each row needs exactly three tab-separated fields"));
        };
        let role = canonical(role);
        let Some(index) = ROLES.iter().position(|&r| r == role) else {
            return Err(fail(&[b"unknown role '", role, b"'"].concat()));
        };
        if slots[index].is_some() {
            return Err(fail(&[b"duplicate role '", role, b"'"].concat()));
        }
        if agent.is_empty() {
            return Err(fail(&[b"empty agent for ", role].concat()));
        }
        slots[index] = Some((agent, if args == b"none" { b"" } else { args }));
    }
    let mut out = Bytes::new();
    for (role, slot) in ROLES.into_iter().zip(slots) {
        let Some((agent, args)) = slot else {
            return Err(fail(&[b"missing role '", role, b"'"].concat()));
        };
        out.extend([role, b"\t", agent, b"\t", args, b"\n"].concat());
    }
    Ok(out)
}

#[cfg(test)]
const PROFILE_JSON: &[u8] =
    br#"{"designer":{"agent":"claude","args":""},"interface":{"agent":"codex","args":"-m x"},"main":{"agent":"claude","args":"--a"},"researcher":{"agent":"claude","args":""},"reviewer":{"agent":"codex","args":""},"runner":{"agent":"codex","args":""},"worker":{"agent":"codex","args":""}}"#;

#[test]
fn profile_in_the_new_format_reads_as_rows() {
    let json = PROFILE_JSON;
    let rows = rows(&old_rows(json.to_vec())).unwrap();
    assert!(rows.starts_with(b"main\tclaude\t--a\ndesigner\tclaude\t\ninterface\tcodex\t-m x\n"));
    assert_eq!(old_rows(b"main\tx\t\n".to_vec()), b"main\tx\t\n");
}

#[test]
fn profile() {
    let data: Bytes = ROLES
        .iter()
        .flat_map(|&r| [r, b"\tcodex\t\xff\n"].concat())
        .collect();
    let mut alias: Bytes = ROLES
        .iter()
        .map(|&r| if r == b"interface" { b"secondary" } else { r })
        .flat_map(|r| [r, b"\tcodex\t\xff\n"].concat())
        .collect();
    assert_eq!(rows(&alias).unwrap(), data);
    alias.extend(b"secondary\tcodex\tnone\n");
    assert_eq!(
        rows(&alias).unwrap_err().stderr,
        b"chain-profile: duplicate role 'interface'\n"
    );
}
