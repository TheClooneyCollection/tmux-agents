//! Hook payload parsing as the Perl helpers read it: tmux-ask headers,
//! top-level JSON and Perl stringification.

use super::PromptKind;
use crate::json::{self, Value};

/// A tmux-ask header: `[KIND from A to B via tmux-ask]`, with an optional
/// ` · m` plus 12 hex digits token before the `]` (the new form).
pub(super) struct Header<'a> {
    pub(super) kind: &'a str,
    pub(super) from: &'a str,
    pub(super) to: &'a str,
    pub(super) token: Option<&'a str>,
    pub(super) len: usize,
}

/// Perl `\S+`: a run of characters up to the first whitespace.
pub(super) fn name(s: &str) -> Option<(&str, &str)> {
    let end = s.find(char::is_whitespace).unwrap_or(s.len());
    (end > 0).then(|| s.split_at(end))
}

pub(super) fn header(s: &str) -> Option<Header<'_>> {
    let rest = s.strip_prefix('[')?;
    let kind = ["request", "reply", "notice"]
        .into_iter()
        .find(|k| rest.starts_with(k))?;
    let rest = rest[kind.len()..].strip_prefix(" from ")?;
    let (from, rest) = name(rest)?;
    let (to, rest) = name(rest.strip_prefix(" to ")?)?;
    let rest = rest.strip_prefix(" via tmux-ask")?;
    let tagged = rest.strip_prefix(" \u{b7} m").and_then(|t| {
        let hex = t.get(..12)?;
        let ok = hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        let after = t[12..].strip_prefix(']')?;
        // The token includes its leading `m`.
        ok.then(|| (&rest[" \u{b7} ".len()..rest.len() - after.len() - 1], after))
    });
    let (token, rest) = match tagged {
        Some((token, after)) => (Some(token), after),
        None => (None, rest.strip_prefix(']')?),
    };
    Some(Header {
        kind,
        from,
        to,
        token,
        len: s.len() - rest.len(),
    })
}

/// Every header in `s`, leftmost first. Matches cannot overlap: a name holds
/// no space, so a `[` inside a header never starts another.
pub(super) fn headers(s: &str) -> impl Iterator<Item = Header<'_>> {
    s.match_indices('[').filter_map(|(i, _)| header(&s[i..]))
}

/// Perl's view of the top-level hook payload: `eval { decode_json } || {}`.
/// None when Perl dies on it (an array or `true` is not a hash). Other
/// scalars read as an empty hash.
pub(super) fn top(input: &[u8]) -> Option<json::Map<String, Value>> {
    match std::str::from_utf8(input).ok().and_then(json::parse) {
        Some(Value::Object(fields)) => Some(fields),
        Some(Value::Array(_) | Value::Bool(true)) => None,
        _ => Some(json::Map::new()),
    }
}

pub(super) fn get<'a>(fields: &'a json::Map<String, Value>, key: &str) -> Option<&'a Value> {
    fields.get(key)
}

/// Perl stringification of a decoded value, `// ""` for undef. Reference
/// addresses are not reproducible; they only need to be non-empty.
pub(super) fn perl_str(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::Bool(b)) => if *b { "1" } else { "0" }.into(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(n)) => n.clone(),
        Some(Value::Array(_)) => "ARRAY(0x0)".into(),
        Some(Value::Object(_)) => "HASH(0x0)".into(),
    }
}

/// Perl `print` of a character string without an output layer: Latin-1 when
/// every character fits a byte, UTF-8 otherwise.
pub(super) fn perl_bytes(s: &str) -> Vec<u8> {
    if s.chars().any(|c| c as u32 > 0xff) {
        s.as_bytes().to_vec()
    } else {
        s.chars().map(|c| c as u8).collect()
    }
}

/// Unwrap `<pasted_content id="X">...</pasted_content id="X">` spanning the
/// whole prompt.
pub(super) fn unwrap_pasted(p: &str) -> Option<&str> {
    let rest = p.strip_prefix("<pasted_content id=\"")?;
    let id = &rest[..rest.find('"')?];
    if id.is_empty() || id.contains(['\r', '\n']) {
        return None;
    }
    let body = rest[id.len()..].strip_prefix("\">")?;
    body.strip_suffix(&format!("</pasted_content id=\"{id}\">"))
}

/// Complete protocol messages only. Text outside matching markers belongs
/// to the user, including after a wrapper.
pub(super) fn classify(prompt: &str) -> PromptKind {
    let mut p = prompt.trim();
    if let Some(body) = unwrap_pasted(p) {
        p = body;
    }
    p = p.trim();
    if p.is_empty() {
        return PromptKind::Local;
    }
    let mut kind = PromptKind::Notice;
    while !p.is_empty() {
        let Some(h) = header(p) else {
            return PromptKind::Local;
        };
        let rest = &p[h.len..];
        let Some(rest) = rest
            .strip_prefix("\r\n")
            .or_else(|| rest.strip_prefix('\n'))
        else {
            return PromptKind::Local;
        };
        let end = format!("[end of {} from {} to {}]", h.kind, h.from, h.to);
        let Some(at) = rest.find(&end) else {
            return PromptKind::Local;
        };
        if h.kind != "notice" {
            kind = PromptKind::Message;
        }
        p = rest[at + end.len()..].trim_start();
    }
    kind
}

pub(super) fn is_uuid(s: &str) -> bool {
    let groups: Vec<&str> = s.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(g, n)| g.len() == n && g.bytes().all(|b| b.is_ascii_hexdigit()))
}
