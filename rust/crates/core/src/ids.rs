//! Agent, message and command IDs (`bin/lib.sh` `valid_agent_id`,
//! `new_agent_id`, `new_message_id`, `valid_command_id`;
//! `bin/tmux_agents_ask.py` `message_id`).
//!
//! An ID is one lowercase letter followed by twelve lowercase hex digits,
//! thirteen characters in all. New IDs read six bytes from `/dev/urandom`
//! directly, like `od -An -N6 -tx1 /dev/urandom`.

use std::fs::File;
use std::io::{self, Read};

/// Length of every ID: the prefix letter plus twelve hex digits.
pub const ID_LEN: usize = 13;

/// True for `<prefix>` followed by exactly twelve characters of `0-9a-f`.
fn valid_prefixed(id: &str, prefix: u8) -> bool {
    let bytes = id.as_bytes();
    bytes.len() == ID_LEN
        && bytes[0] == prefix
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
}

/// `valid_agent_id`: `a` and twelve lowercase hex digits.
pub fn valid_agent_id(id: &str) -> bool {
    valid_prefixed(id, b'a')
}

/// `valid_command_id`: `c` and twelve lowercase hex digits.
pub fn valid_command_id(id: &str) -> bool {
    valid_prefixed(id, b'c')
}

/// The message token rule in `message_id`: `m` and twelve lowercase hex digits.
pub fn valid_message_id(id: &str) -> bool {
    valid_prefixed(id, b'm')
}

/// `N` bytes of the OS random source.
pub fn random_bytes<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0u8; N];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// `$RANDOM`: 0 to 32767, or 0 without a random source.
pub fn random15() -> u16 {
    random_bytes().map_or(0, u16::from_ne_bytes) & 0x7fff
}

/// Twelve lowercase hex digits from six bytes of the OS random source.
pub fn random_hex12() -> io::Result<String> {
    Ok(hex(&random_bytes::<6>()?))
}

/// `uuidgen`: a random (version 4) UUID in lowercase.
pub fn random_uuid() -> io::Result<String> {
    let mut b: [u8; 16] = random_bytes()?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = hex(&b);
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    ))
}

/// The `[[:xdigit:]]` 8-4-4-4-12 shape of a UUID, either case.
pub fn is_uuid(s: &[u8]) -> bool {
    s.len() == 36
        && s.iter().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => *c == b'-',
            _ => c.is_ascii_hexdigit(),
        })
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(DIGITS[usize::from(b >> 4)] as char);
        out.push(DIGITS[usize::from(b & 0x0f)] as char);
    }
    out
}

/// `new_message_id`: a fresh `m` token. Paste tokens are independent of
/// retained message files and agent identity, so nothing is checked.
pub fn new_message_id() -> io::Result<String> {
    Ok(format!("m{}", random_hex12()?))
}

/// `message_id`: keep a valid candidate token, otherwise make a new one.
pub fn message_id(candidate: &str) -> io::Result<String> {
    if valid_message_id(candidate) {
        Ok(candidate.to_string())
    } else {
        new_message_id()
    }
}

/// `new_agent_id`: draw `a` IDs until one is not taken. `taken` answers
/// whether a session record or a live pane already holds the ID; the caller
/// looks those up.
pub fn new_agent_id(taken: impl Fn(&str) -> bool) -> io::Result<String> {
    new_agent_id_from(taken, random_hex12)
}

fn new_agent_id_from(
    taken: impl Fn(&str) -> bool,
    mut random: impl FnMut() -> io::Result<String>,
) -> io::Result<String> {
    loop {
        let aid = format!("a{}", random()?);
        if !valid_agent_id(&aid) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "random source gave a malformed agent ID",
            ));
        }
        if !taken(&aid) {
            return Ok(aid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn random_uuids_are_lowercase_version_4() {
        let (a, b) = (random_uuid().unwrap(), random_uuid().unwrap());
        assert_ne!(a, b);
        let parts: Vec<_> = a.split('-').map(str::len).collect();
        assert_eq!(parts, [8, 4, 4, 4, 12]);
        assert!(a
            .bytes()
            .all(|c| c == b'-' || c.is_ascii_digit() || (b'a'..=b'f').contains(&c)));
        assert_eq!(&a[14..15], "4");
        assert!("89ab".contains(&a[19..20]));
    }

    #[test]
    fn agent_id_rules() {
        assert!(valid_agent_id("a0123456789ab"));
        assert!(valid_agent_id("affffffffffff"));
        assert!(!valid_agent_id(""));
        assert!(!valid_agent_id("a0123456789a"));
        assert!(!valid_agent_id("a0123456789abc"));
        assert!(!valid_agent_id("b0123456789ab"));
        assert!(!valid_agent_id("a0123456789aB"));
        assert!(!valid_agent_id("a0123456789ag"));
        assert!(!valid_agent_id("m0123456789ab"));
    }

    #[test]
    fn command_id_rules() {
        assert!(valid_command_id("c0123456789ab"));
        assert!(!valid_command_id("a0123456789ab"));
        assert!(!valid_command_id("c0123456789a"));
        assert!(!valid_command_id("c0123456789aZ"));
        assert!(!valid_command_id(""));
    }

    #[test]
    fn message_id_keeps_a_valid_candidate() {
        assert_eq!(message_id("m0123456789ab").unwrap(), "m0123456789ab");
    }

    #[test]
    fn message_id_replaces_an_invalid_candidate() {
        for bad in [
            "",
            "m0123",
            "a0123456789ab",
            "m0123456789aB",
            "m0123456789abc",
        ] {
            let id = message_id(bad).unwrap();
            assert!(valid_message_id(&id), "{bad} gave {id}");
            assert_ne!(id, bad);
        }
    }

    #[test]
    fn new_ids_are_well_formed() {
        assert!(valid_message_id(&new_message_id().unwrap()));
        assert!(valid_agent_id(&new_agent_id(|_| false).unwrap()));
        assert_eq!(random_hex12().unwrap().len(), 12);
    }

    #[test]
    fn hex_is_lowercase_and_two_digits_per_byte() {
        assert_eq!(hex(&[0x00, 0x0f, 0xa0, 0xff, 0x12, 0x3b]), "000fa0ff123b");
    }

    // names.sh: "connect a live peer reusing a closed name" draws fresh IDs
    // with new_agent_id, which must skip IDs already taken.
    #[test]
    fn names_connect_a_live_peer_reusing_a_closed_name_gets_a_fresh_id() {
        let draws = RefCell::new(vec!["000000000002", "000000000001"]);
        let aid = new_agent_id_from(
            |id| id == "a000000000001",
            || Ok(draws.borrow_mut().pop().unwrap().to_string()),
        )
        .unwrap();
        assert_eq!(aid, "a000000000002");
    }

    #[test]
    fn new_agent_id_fails_on_a_malformed_draw() {
        let err = new_agent_id_from(|_| false, || Ok("xyz".to_string())).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }
}
