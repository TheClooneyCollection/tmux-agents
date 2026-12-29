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
