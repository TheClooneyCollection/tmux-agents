//! Settings lookup: `settings_load`, `option_get` and `settings_get`.
//!
//! Precedence is environment, then the `@tmux_agents_*` global option, then
//! the default. Options come from one `tmux show-options -g` snapshot per
//! process, loaded lazily on the first read, so a path that reads no setting
//! starts no tmux process. The snapshot is decoded as data, never evaluated.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

const PREFIX: &[u8] = b"@tmux_agents_";

/// Perl `\s` on byte strings: space, \t, \n, \v, \f, \r.
fn space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// One `show-options -g` line: `^(@tmux_agents_\S+)\s+(.*)$`.
fn line(raw: &[u8]) -> Option<(&[u8], &[u8])> {
    let key_len = raw.iter().position(|&b| space(b)).unwrap_or(raw.len());
    if !raw.starts_with(PREFIX) || key_len == PREFIX.len() || key_len == raw.len() {
        return None;
    }
    let rest = &raw[key_len..];
    let start = rest.iter().position(|&b| !space(b)).unwrap_or(rest.len());
    let value = &rest[start..];
    Some((&raw[..key_len], value.strip_suffix(b"\n").unwrap_or(value)))
}

/// tmux quoting: `''` is empty, outer double quotes go, then backslash
/// escapes (`\ooo` octal, `\n`, `\r`, `\t`, any other character itself).
fn unquote(value: &[u8]) -> Vec<u8> {
    if value == b"''" {
        return Vec::new();
    }
    let value = match value {
        [b'"', inner @ .., b'"'] => inner,
        _ => value,
    };
    let mut out = Vec::with_capacity(value.len());
    let mut i = 0;
    while i < value.len() {
        if value[i] != b'\\' || i + 1 == value.len() {
            out.push(value[i]);
            i += 1;
            continue;
        }
        let octal = value
            .get(i + 1..i + 4)
            .filter(|d| d.iter().all(|b| (b'0'..=b'7').contains(b)));
        if let Some(digits) = octal {
            let code = digits.iter().fold(0u32, |n, d| n * 8 + u32::from(d - b'0'));
            match u8::try_from(code) {
                Ok(byte) => out.push(byte),
                // Perl prints a wide character as its UTF-8 bytes.
                Err(_) => out.extend(char::from_u32(code).unwrap().to_string().bytes()),
            }
            i += 4;
            continue;
        }
        out.push(match value[i + 1] {
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            other => other,
        });
        i += 2;
    }
    out
}

/// Decode `tmux show-options -g` output into `@tmux_agents_*` pairs, in order.
pub fn decode(raw: &[u8]) -> Vec<(OsString, OsString)> {
    raw.split_inclusive(|&b| b == b'\n')
        .filter_map(line)
        .map(|(key, value)| {
            (
                OsString::from_vec(key.to_vec()),
                OsString::from_vec(unquote(value)),
            )
        })
        .collect()
}

/// The per-process option cache. `load` returns raw `show-options -g` output.
pub struct Settings<L> {
    load: L,
    snapshot: Option<Vec<(OsString, OsString)>>,
}

impl<L: FnMut() -> Vec<u8>> Settings<L> {
    pub fn new(load: L) -> Self {
        Self {
            load,
            snapshot: None,
        }
    }

    /// `settings_invalidate`: the next read takes a fresh snapshot.
    pub fn invalidate(&mut self) {
        self.snapshot = None;
    }

    /// `option_get`: the option's value, or `default` when unset or empty.
    pub fn option(&mut self, key: &str, default: &str) -> OsString {
        let load = &mut self.load;
        let snapshot = self.snapshot.get_or_insert_with(|| decode(&load()));
        match snapshot.iter().find(|(k, _)| k == key) {
            Some((_, value)) if !value.is_empty() => value.clone(),
            _ => default.into(),
        }
    }

    /// `settings_get`: a non-empty `env` value wins, then `option`.
    /// `env` is the value of the setting's environment variable, if any.
    pub fn get(&mut self, env: Option<&OsStr>, key: &str, default: &str) -> OsString {
        match env {
            Some(value) if !value.is_empty() => value.to_owned(),
            _ => self.option(key, default),
        }
    }
}

/// `$(...)` output of `tmux show-environment -g NAME`: the value when the
/// variable is set and non-empty.
pub fn global_environment(raw: &[u8], name: &str) -> Option<OsString> {
    let mut end = raw.len();
    while end > 0 && raw[end - 1] == b'\n' {
        end -= 1;
    }
    let value = raw[..end]
        .strip_prefix(name.as_bytes())?
        .strip_prefix(b"=")?;
    (!value.is_empty()).then(|| OsStr::from_bytes(value).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// The double-quoted form tmux prints for values with specials.
    fn quote(value: &str) -> String {
        let mut out = String::from("\"");
        for c in value.chars() {
            match c {
                '\n' => out.push_str("\\n"),
                '\t' => out.push_str("\\t"),
                '"' | '\\' | '$' => {
                    out.push('\\');
                    out.push(c);
                }
                _ => out.push(c),
            }
        }
        out.push('"');
        out
    }

    fn snapshot(rows: &[(&str, &str)]) -> Vec<u8> {
        let mut out = b"status on\n".to_vec();
        for (key, value) in rows {
            out.extend(format!("@tmux_agents_{key} {}\n", quote(value)).bytes());
        }
        out
    }

    type Mapping = (
        &'static str,
        Option<&'static str>,
        &'static str,
        &'static str,
    );

    const MAP: &[Mapping] = &[
        (
            "chain_main",
            Some("TMUX_AGENTS_CHAIN_MAIN"),
            "claude",
            "codex",
        ),
        (
            "chain_secondary",
            Some("TMUX_AGENTS_CHAIN_SECONDARY"),
            "claude",
            "codex",
        ),
        (
            "chain_worker",
            Some("TMUX_AGENTS_CHAIN_WORKER"),
            "codex",
            "claude",
        ),
        (
            "name_format",
            Some("TMUX_AGENTS_NAME_FORMAT"),
            "prefixed",
            "exact",
        ),
        ("max_depth", Some("TMUX_AGENTS_MAX_DEPTH"), "2", "4"),
        (
            "codex_homes",
            Some("TMUX_AGENTS_CODEX_HOMES"),
            "",
            "work=/tmp/home",
        ),
        (
            "session_prefix",
            Some("TMUX_AGENTS_PREFIX"),
            "agents",
            "helpers",
        ),
        ("resume_days", Some("TMUX_AGENTS_RESUME_DAYS"), "7", "3"),
        (
            "preview_secs",
            Some("TMUX_AGENTS_PREVIEW_SECS"),
            "0.5",
            "0.25",
        ),
        ("blink_secs", Some("TMUX_AGENTS_BLINK_SECS"), "60", "120"),
        ("chip_fps", None, "10", "1"),
        ("ask_idle_secs", Some("TMUX_ASK_IDLE_SECS"), "8", "2"),
        (
            "ask_copy_idle_secs",
            Some("TMUX_ASK_COPY_IDLE_SECS"),
            "300",
            "0",
        ),
        ("ask_queue_secs", Some("TMUX_ASK_QUEUE_SECS"), "1800", "4"),
        (
            "ask_enter_delay",
            Some("TMUX_ASK_ENTER_DELAY"),
            "0.5",
            "0.01",
        ),
        (
            "connect_highlight",
            Some("TMUX_CONNECT_HIGHLIGHT"),
            "bg=colour24",
            "bg=colour27",
        ),
    ];

    fn read(raw: Vec<u8>, env: Option<&str>, key: &str, default: &str) -> OsString {
        let mut settings = Settings::new(move || raw.clone());
        settings.get(env.map(OsStr::new), &format!("@tmux_agents_{key}"), default)
    }

    // settings.sh: "<key> default", "<key> option", "<key> environment wins"
    // and "<key> empty option falls back" for every public mapping.

    #[test]
    fn settings_key_default() {
        for &(key, _, default, _) in MAP {
            assert_eq!(read(snapshot(&[]), None, key, default), default, "{key}");
        }
    }

    #[test]
    fn settings_key_option() {
        for &(key, _, default, sample) in MAP {
            let raw = snapshot(&[(key, sample)]);
            assert_eq!(read(raw, None, key, default), sample, "{key}");
        }
    }

    #[test]
    fn settings_key_environment_wins() {
        for &(key, env, default, sample) in MAP {
            if env.is_some() {
                let raw = snapshot(&[(key, sample)]);
                assert_eq!(read(raw, Some("override"), key, default), "override");
            }
        }
    }

    #[test]
    fn settings_key_empty_option_falls_back() {
        for &(key, _, default, _) in MAP {
            let raw = format!("@tmux_agents_{key} ''\n").into_bytes();
            assert_eq!(read(raw, None, key, default), default, "{key}");
            let raw = format!("@tmux_agents_{key} \"\"\n").into_bytes();
            assert_eq!(read(raw, None, key, default), default, "{key}");
        }
    }

    #[test]
    fn settings_precedence_environment_option_default() {
        let raw = snapshot(&[("blink_secs", "120")]);
        assert_eq!(read(raw.clone(), Some("5"), "blink_secs", "60"), "5");
        // An empty environment value does not hide the option.
        assert_eq!(read(raw.clone(), Some(""), "blink_secs", "60"), "120");
        assert_eq!(read(raw, None, "blink_secs", "60"), "120");
        assert_eq!(read(snapshot(&[]), Some(""), "blink_secs", "60"), "60");
    }

    #[test]
    fn settings_quoted_values_decoded_as_data() {
        let tricky = "one=\"two words\" literal=$(touch NEVER) slash=\\\nnext\tline";
        let raw = snapshot(&[("codex_homes", tricky)]);
        assert_eq!(read(raw, None, "codex_homes", ""), tricky);
        // Octal escapes, unknown escapes and a trailing lone backslash.
        let raw = b"@tmux_agents_x a\\033b\\qc\\12x\\".to_vec();
        assert_eq!(read(raw, None, "x", "").as_bytes(), b"a\x1bbqc12x\\");
        let raw = b"@tmux_agents_x \\400\n".to_vec();
        assert_eq!(read(raw, None, "x", ""), "\u{100}");
        // Unquoted values keep inner and trailing spaces; a lone quote stays.
        let raw = b"@tmux_agents_x  a b \n@tmux_agents_y \"\n".to_vec();
        assert_eq!(read(raw.clone(), None, "x", ""), "a b ");
        assert_eq!(read(raw, None, "y", ""), "\"");
    }

    #[test]
    fn settings_ignores_foreign_and_malformed_lines() {
        let raw = b"@other_x 1\n @tmux_agents_x 2\n@tmux_agents_ 3\n@tmux_agents_y\n@tmux_agents_z\t\t9\r\n@tmux_agents_w";
        let rows = decode(raw);
        // A key followed only by its newline is an empty value.
        assert_eq!(
            rows,
            vec![
                ("@tmux_agents_y".into(), OsString::new()),
                ("@tmux_agents_z".into(), "9\r".into()),
            ]
        );
    }

    #[test]
    fn settings_multiple_reads_use_one_option_snapshot() {
        let calls = Cell::new(0);
        let mut settings = Settings::new(|| {
            calls.set(calls.get() + 1);
            snapshot(&[("codex_homes", "a=b")])
        });
        assert_eq!(calls.get(), 0, "loaded lazily");
        let first = settings.get(None, "@tmux_agents_codex_homes", "");
        let second = settings.get(None, "@tmux_agents_codex_homes", "");
        settings.option("@tmux_agents_blink_secs", "60");
        assert_eq!(first, second);
        assert_eq!(calls.get(), 1);
        settings.invalidate();
        settings.option("@tmux_agents_blink_secs", "60");
        assert_eq!(calls.get(), 2);
        // The environment answers without a snapshot.
        let mut env_only = Settings::new(|| -> Vec<u8> { unreachable!() });
        assert_eq!(
            env_only.get(Some(OsStr::new("x")), "@tmux_agents_a", ""),
            "x"
        );
    }

    #[test]
    fn settings_global_environment() {
        let name = "TMUX_AGENTS_CODEX_HOMES";
        assert_eq!(
            global_environment(b"TMUX_AGENTS_CODEX_HOMES=a=b c=d\n", name),
            Some("a=b c=d".into())
        );
        assert_eq!(
            global_environment(b"TMUX_AGENTS_CODEX_HOMES=\n", name),
            None
        );
        assert_eq!(
            global_environment(b"-TMUX_AGENTS_CODEX_HOMES\n", name),
            None
        );
        assert_eq!(global_environment(b"", name), None);
    }
}
