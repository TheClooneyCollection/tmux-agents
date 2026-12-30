//! Active chain profile data (M151 T97e1): the rows a saved profile selects,
//! role overrides, and the frozen blob `tmux-agents-chain-profile.sh` encodes
//! as base64 JSON (`_chain_profile_encode`, `chain_profile_decode`).
//! Errors are the message after `chain profile: `.
use super::profiles::ROLES;
use crate::json::{self, Value};
use std::{fs::File, io::Read};

pub type Bytes = Vec<u8>;

/// One role: agent, arguments and where the agent came from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub agent: Bytes,
    pub args: Bytes,
    pub source: Bytes,
}

/// A selected profile, rows in [`ROLES`] order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Active {
    pub blob: Bytes,
    pub name: Bytes,
    pub revision: Bytes,
    pub codex_homes: Bytes,
    pub rows: [Row; 7],
}

fn role(i: usize) -> &'static [u8] {
    ROLES[i]
}

/// `_chain_profile_rows`: seven canonical `role\tagent\targs` rows, `none`
/// read as empty. Returns the agent and arguments of each role.
pub fn rows(data: &[u8]) -> Result<[(Bytes, Bytes); 7], Bytes> {
    if data.iter().any(|c| matches!(c, 0..=8 | 11..=31 | 127)) {
        return Err(b"control byte in definition".to_vec());
    }
    let mut lines: Vec<&[u8]> = data.split(|&b| b == b'\n').collect();
    if lines.last() == Some(&&b""[..]) {
        lines.pop();
    }
    if lines.len() != 7 {
        return Err(b"expected seven canonical rows".to_vec());
    }
    let mut out: [(Bytes, Bytes); 7] = Default::default();
    for (i, line) in lines.into_iter().enumerate() {
        let r: Vec<_> = line.split(|&b| b == b'\t').collect();
        if r.len() != 3
            || r[0] != role(i)
            || r[1].is_empty()
            || r[1].iter().any(u8::is_ascii_whitespace)
        {
            return Err([b"invalid ", role(i), b" row"].concat());
        }
        let args = if r[2] == b"none" { b"" } else { r[2] };
        out[i] = (r[1].to_vec(), args.to_vec());
    }
    Ok(out)
}

/// The `name_kind_for` loop of `chain_profile_validate_rows`.
pub fn check_agents(
    rows: &[(Bytes, Bytes); 7],
    mut known: impl FnMut(&[u8]) -> bool,
) -> Result<(), Bytes> {
    for (i, (agent, _)) in rows.iter().enumerate() {
        if !known(agent) {
            return Err([b"unknown ", role(i), b" agent '", agent, b"'"].concat());
        }
    }
    Ok(())
}

/// `config profile select` output with `$(...)` trailing newlines removed,
/// split as `chain_profile_select` does: the name, then the rows text with
/// the newline `printf '%s\n'` adds. `None` when nothing is selected.
pub fn split_selection(selection: &[u8]) -> Option<(Bytes, Bytes)> {
    let end = selection.iter().rposition(|&b| b != b'\n')? + 1;
    let selection = &selection[..end];
    let name = selection.split(|&b| b == b'\n').next().unwrap_or_default();
    let rows = match selection.iter().position(|&b| b == b'\n') {
        Some(at) => &selection[at + 1..],
        None => selection,
    };
    Some((name.to_vec(), [rows, b"\n"].concat()))
}

impl Active {
    /// The rows of a selected profile, each sourced `profile:NAME`.
    pub fn from_rows(name: &[u8], rows: [(Bytes, Bytes); 7], codex_homes: &[u8]) -> Self {
        let source = [b"profile:", name].concat();
        Self {
            name: name.to_vec(),
            codex_homes: codex_homes.to_vec(),
            rows: rows.map(|(agent, args)| Row {
                agent,
                args,
                source: source.clone(),
            }),
            ..Self::default()
        }
    }

    /// `chain_profile_apply_overrides`: an empty override leaves the role.
    /// `warn` gets each stderr line a changed agent prints.
    pub fn apply_overrides(
        &mut self,
        overrides: &[Bytes; 7],
        mut known: impl FnMut(&[u8]) -> bool,
        mut warn: impl FnMut(&[u8]),
    ) -> Result<(), Bytes> {
        for (i, (row, over)) in self.rows.iter_mut().zip(overrides).enumerate() {
            if over.is_empty() {
                continue;
            }
            if !known(over) {
                return Err([b"unknown ", role(i), b" agent '", over, b"'"].concat());
            }
            if *over != row.agent {
                warn(
                    &[
                        b"chain profile: ",
                        role(i),
                        b" override changes agent; clearing role args\n",
                    ]
                    .concat(),
                );
                row.args.clear();
            }
            row.agent.clone_from(over);
            row.source = b"explicit".to_vec();
        }
        Ok(())
    }

    /// `_chain_profile_encode`: bytes travel as Latin-1 characters.
    pub fn encode(&self) -> Bytes {
        let text = |b: &[u8]| Value::String(b.iter().map(|&c| char::from(c)).collect());
        let rows = self.rows.iter().enumerate().map(|(i, r)| {
            Value::Array(vec![
                text(role(i)),
                text(&r.agent),
                text(&r.args),
                text(&r.source),
            ])
        });
        let value = Value::Object(vec![
            ("version".into(), Value::Number("1".into())),
            ("name".into(), text(&self.name)),
            ("revision".into(), text(&self.revision)),
            ("codex_homes".into(), text(&self.codex_homes)),
            ("rows".into(), Value::Array(rows.collect())),
        ]);
        base64_encode(json::dumps(&value, json::Style::Compact).as_bytes())
    }

    /// `chain_profile_select` after the catalog lookup and validation:
    /// a fresh revision, then the blob, checked by decoding it.
    pub fn freeze(mut self, random: [u8; 16]) -> Result<Self, Bytes> {
        self.revision = random
            .iter()
            .flat_map(|b| format!("{b:02x}").into_bytes())
            .collect();
        decode(&self.encode())
    }
}

/// The 16 random bytes behind a revision.
pub fn random() -> Result<[u8; 16], Bytes> {
    let mut bytes = [0; 16];
    let mut file = File::open("/dev/urandom").map_err(|e| e.to_string().into_bytes())?;
    file.read_exact(&mut bytes)
        .map_err(|_| b"short random read".to_vec())?;
    Ok(bytes)
}

fn base64_encode(data: &[u8]) -> Bytes {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Bytes::new();
    for part in data.chunks(3) {
        let mut buf = [0; 4];
        buf[1..=part.len()].copy_from_slice(part);
        let n = u32::from_be_bytes(buf);
        for i in 0..4 {
            out.push(if i > part.len() {
                b'='
            } else {
                TABLE[((n >> (18 - i * 6)) & 63) as usize]
            });
        }
    }
    out
}

/// `MIME::Base64::decode_base64` after the strict pattern check: whole
/// bytes only, a short tail dropped.
fn base64_decode(body: &[u8]) -> Option<Bytes> {
    let digit = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let (mut out, mut acc, mut bits) = (Bytes::new(), 0u32, 0);
    for &c in body {
        acc = (acc << 6 | u32::from(digit(c)?)) & 0xffff;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// `scalar_text`: a defined non-reference with no control character.
/// Numbers keep their JSON text.
fn scalar_text(value: &Value) -> Option<&str> {
    let text = match value {
        Value::String(s) | Value::Number(s) => s.as_str(),
        _ => return None,
    };
    (!text.chars().any(|c| c < ' ' || c == '\x7f')).then_some(text)
}

/// Perl's numeric value of `$p->{version} // 0`, compared with 1.
fn version_one(value: Option<&Value>) -> bool {
    let text = match value {
        Some(Value::Bool(b)) => return *b,
        Some(Value::Number(s) | Value::String(s)) => {
            s.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c'])
        }
        _ => return false,
    };
    let numeric = |t: &str| {
        t.parse::<f64>().is_ok()
            && !t.ends_with(|c: char| c.is_ascii_alphabetic() && c != 'e' && c != 'E')
    };
    let end = (1..=text.len())
        .rev()
        .find(|&n| text.is_char_boundary(n) && numeric(&text[..n]))
        .unwrap_or(0);
    text[..end].parse::<f64>() == Ok(1.0)
}

/// Perl `print` of decoded strings: Latin-1 bytes, or UTF-8 for the whole
/// print once any character is wider.
fn printed<const N: usize>(texts: [&str; N]) -> [Bytes; N] {
    let wide = texts.iter().any(|t| t.chars().any(|c| u32::from(c) > 255));
    texts.map(|t| {
        if wide {
            t.as_bytes().to_vec()
        } else {
            t.chars().map(|c| u32::from(c) as u8).collect()
        }
    })
}

fn field<'a>(fields: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// `chain_profile_decode`.
pub fn decode(blob: &[u8]) -> Result<Active, Bytes> {
    let body = blob
        .strip_suffix(b"==")
        .or_else(|| blob.strip_suffix(b"="))
        .unwrap_or(blob);
    if body.is_empty()
        || !body
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || b"+/".contains(c))
    {
        return Err(b"invalid active encoding".to_vec());
    }
    let invalid = || b"invalid active snapshot".to_vec();
    let json = base64_decode(body).ok_or_else(invalid)?;
    let value = std::str::from_utf8(&json)
        .ok()
        .and_then(json::parse)
        .ok_or_else(invalid)?;
    let Value::Object(p) = &value else {
        return Err(invalid());
    };
    let text = |key| field(p, key).and_then(scalar_text);
    let (Some(name), Some(revision), Some(homes), Some(Value::Array(rows))) = (
        text("name"),
        text("revision"),
        text("codex_homes"),
        field(p, "rows"),
    ) else {
        return Err(invalid());
    };
    let name_ok = name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    if !version_one(field(p, "version")) || !name_ok || revision.is_empty() || rows.len() != 7 {
        return Err(invalid());
    }
    let [name_b, revision_b, homes_b] = printed([name, revision, homes]);
    let mut active = Active {
        blob: blob.to_vec(),
        name: name_b,
        revision: revision_b,
        codex_homes: homes_b,
        ..Active::default()
    };
    for (i, row) in rows.iter().enumerate() {
        active.rows[i] = decode_row(i, row, name)?;
    }
    Ok(active)
}

fn decode_row(i: usize, row: &Value, name: &str) -> Result<Row, Bytes> {
    let fields = match row {
        Value::Array(r) if r.len() == 4 => r.iter().map(scalar_text).collect::<Option<Vec<_>>>(),
        _ => None,
    };
    let Some(&[r0, agent, args, source]) = fields.as_deref() else {
        return Err([b"invalid ", role(i), b" snapshot row"].concat());
    };
    let profile = format!("profile:{name}");
    if r0.as_bytes() != role(i)
        || agent.is_empty()
        || agent.chars().any(char::is_whitespace)
        || (source != "explicit" && source != profile)
    {
        return Err([b"invalid ", role(i), b" snapshot values"].concat());
    }
    let [_, agent, args, source] = printed([r0, agent, args, source]);
    Ok(Row {
        agent,
        args,
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines() -> Bytes {
        ROLES
            .iter()
            .flat_map(|r| [r, &b"\tcodex\tnone\n"[..]].concat())
            .collect()
    }

    fn active() -> Active {
        let mut rows = rows(&lines()).unwrap();
        rows[0].1 = b"--model opus \xff".to_vec();
        Active::from_rows(b"alpha", rows, b"/h\xe9")
    }

    #[test]
    fn rows_read_none_as_empty_and_reject_bad_rows() {
        let got = rows(&lines()).unwrap();
        assert_eq!(got[3], (b"codex".to_vec(), Vec::new()));
        assert_eq!(
            rows(b"main\tx\ty\n").unwrap_err(),
            b"expected seven canonical rows"
        );
        assert_eq!(rows(b"\x01").unwrap_err(), b"control byte in definition");
        let text = String::from_utf8(lines()).unwrap();
        let bad = text.replacen("worker\tcodex", "worker\tco dex", 1);
        assert_eq!(rows(bad.as_bytes()).unwrap_err(), b"invalid worker row");
        assert!(rows(format!("{text}\n").as_bytes()).is_err());
        let err = check_agents(&got, |a| a != b"codex").unwrap_err();
        assert_eq!(err, b"unknown main agent 'codex'");
    }

    #[test]
    fn selection_splits_name_and_rows() {
        assert_eq!(split_selection(b"\n\n"), None);
        assert_eq!(
            split_selection(b"a\nr1\nr2\n\n"),
            Some((b"a".to_vec(), b"r1\nr2\n".to_vec()))
        );
        assert_eq!(
            split_selection(b"a"),
            Some((b"a".to_vec(), b"a\n".to_vec()))
        );
    }

    #[test]
    fn overrides_clear_args_when_the_agent_changes() {
        let mut a = active();
        let mut over: [Bytes; 7] = Default::default();
        over[0] = b"claude".to_vec();
        over[1] = b"codex".to_vec();
        let mut warned = Vec::new();
        a.apply_overrides(&over, |_| true, |l| warned.extend_from_slice(l))
            .unwrap();
        assert_eq!(
            warned,
            b"chain profile: main override changes agent; clearing role args\n"
        );
        assert!(a.rows[0].args.is_empty());
        assert_eq!(a.rows[1].args, b"");
        assert_eq!(a.rows[1].source, b"explicit");
        assert_eq!(
            a.apply_overrides(&over, |_| false, |_| {}).unwrap_err(),
            b"unknown main agent 'claude'"
        );
    }

    #[test]
    fn freeze_round_trips_bytes() {
        let frozen = active().freeze([0xab; 16]).unwrap();
        assert_eq!(frozen.revision, b"ab".repeat(16));
        assert_eq!(frozen.rows[0].args, b"--model opus \xff");
        assert_eq!(frozen.codex_homes, b"/h\xe9");
        assert_eq!(frozen.rows[6].source, b"profile:alpha");
        assert_eq!(decode(&frozen.blob).unwrap(), frozen);
    }

    fn doc(version: &str, first: &str) -> Bytes {
        let rest: String = ROLES[1..]
            .iter()
            .map(|r| format!(r#",["{}","x","","profile:p"]"#, String::from_utf8_lossy(r)))
            .collect();
        let json = format!(
            r#"{{"version":{version},"name":"p","revision":7,"codex_homes":"","rows":[{first}{rest}]}}"#
        );
        base64_encode(json.as_bytes())
    }

    #[test]
    fn decode_rejects_like_perl() {
        assert_eq!(decode(b"").unwrap_err(), b"invalid active encoding");
        assert_eq!(decode(b"QQ=x").unwrap_err(), b"invalid active encoding");
        assert_eq!(decode(b"Q").unwrap_err(), b"invalid active snapshot");
        let main = r#"["main","c","","explicit"]"#;
        assert_eq!(decode(&doc("1", main)).unwrap().revision, b"7");
        assert!(decode(&doc(r#"" 1.0x""#, main)).is_ok());
        assert!(decode(&doc("true", main)).is_ok());
        assert!(decode(&doc("2", main)).is_err());
        let space = r#"["main","a\u00a0","","explicit"]"#;
        assert_eq!(
            decode(&doc("1", space)).unwrap_err(),
            b"invalid main snapshot values"
        );
        assert_eq!(
            decode(&doc("1", "[1]")).unwrap_err(),
            b"invalid main snapshot row"
        );
        let wide = decode(&doc("1", r#"["main","c","\u00e9\u2603","explicit"]"#)).unwrap();
        assert_eq!(wide.rows[0].args, "é☃".as_bytes());
    }

    #[test]
    fn base64_drops_a_short_tail() {
        assert_eq!(base64_decode(b"QUI").unwrap(), b"AB");
        assert_eq!(base64_decode(b"QUJDRA").unwrap(), b"ABCD");
        assert_eq!(base64_decode(b"Q").unwrap(), b"");
    }
}
