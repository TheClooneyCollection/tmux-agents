//! JSON string encoding for Codex `-c` values and `codex_mcp_pins`.

use std::ffi::{OsStr, OsString};

/// Python's `sys.argv` decoding, UTF-8 with `surrogateescape`, as UTF-16
/// code units so that lone escapes survive.
fn surrogate_escaped(value: &[u8]) -> Vec<u16> {
    let mut units = Vec::with_capacity(value.len());
    let mut rest = value;
    loop {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                units.extend(s.encode_utf16());
                return units;
            }
            Err(e) => {
                let (good, bad) = rest.split_at(e.valid_up_to());
                units.extend(std::str::from_utf8(good).unwrap_or("").encode_utf16());
                let n = e.error_len().unwrap_or(bad.len());
                units.extend(bad[..n].iter().map(|&b| 0xdc00 | u16::from(b)));
                rest = &bad[n..];
            }
        }
    }
}

/// `json.dumps(str)`, `ensure_ascii=True`.
pub(super) fn json_ascii(value: &[u8], out: &mut String) {
    out.push('"');
    for unit in surrogate_escaped(value) {
        match unit {
            0x22 => out.push_str("\\\""),
            0x5c => out.push_str("\\\\"),
            0x0a => out.push_str("\\n"),
            0x0d => out.push_str("\\r"),
            0x09 => out.push_str("\\t"),
            0x08 => out.push_str("\\b"),
            0x0c => out.push_str("\\f"),
            0x20..=0x7e => out.push(char::from(unit as u8)),
            _ => out.push_str(&format!("\\u{unit:04x}")),
        }
    }
    out.push('"');
}

/// `json.dumps(str, ensure_ascii=False).replace(chr(127), r"\u007f")`,
/// printed to a strict UTF-8 stdout: invalid UTF-8 is `None`.
pub(super) fn json_utf8(value: &OsStr) -> Option<String> {
    let value = value.to_str()?;
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            c if c < ' ' || c == '\x7f' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    Some(out)
}

/// `grep -Eq '^[[:space:]]*\[mcp_servers\.tmux-agents\][[:space:]]*(#.*)?$'`.
fn has_mcp_table(config: &[u8]) -> bool {
    let space = |b: &u8| matches!(b, b' ' | b'\t' | b'\x0b' | b'\x0c' | b'\r');
    config.split(|&b| b == b'\n').any(|line| {
        let start = line.iter().take_while(|b| space(b)).count();
        let Some(rest) = line[start..].strip_prefix(b"[mcp_servers.tmux-agents]") else {
            return false;
        };
        let rest = &rest[rest.iter().take_while(|b| space(b)).count()..];
        rest.is_empty() || rest[0] == b'#'
    })
}

/// `codex_mcp_pins ID`: the `-c` arguments that pin the tmux-agents MCP
/// server's environment. `config` holds `${CODEX_HOME:-$HOME/.codex}/config.toml`
/// (`None` when it is not a readable regular file). `None` for `tmux` or
/// `pane` is an unset variable, which fails under `set -u`, as does a value
/// that is not UTF-8.
pub fn codex_mcp_pins(
    config: Option<&[u8]>,
    tmux: Option<&OsStr>,
    pane: Option<&OsStr>,
    id: &OsStr,
) -> Option<Vec<OsString>> {
    if !config.is_some_and(has_mcp_table) {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    for (key, raw) in [
        ("TMUX", tmux?),
        ("TMUX_PANE", pane?),
        ("TMUX_AGENTS_ID", id),
    ] {
        out.push("-c".into());
        let value = json_utf8(raw)?;
        out.push(format!("mcp_servers.tmux-agents.env.{key}={value}").into());
    }
    Some(out)
}
