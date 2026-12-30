//! Project launcher data rules shared by `main-sequence` and `project-sync`:
//! tmux shell quoting, `read`-style field splitting of tmux listings, the
//! configured record groups, window slot choice and the board port check.

/// Hook names `projects_hooks` installs, in order.
pub const HOOKS: [&str; 6] = [
    "window-linked",
    "window-unlinked",
    "window-renamed",
    "session-window-changed",
    "client-session-changed",
    "after-new-window",
];

/// `projects_quote`: each value in single quotes, followed by one space.
pub fn quote<V: AsRef<[u8]>>(values: &[V]) -> Vec<u8> {
    let mut out = Vec::new();
    for value in values {
        out.push(b'\'');
        for &byte in value.as_ref() {
            if byte == b'\'' {
                out.extend_from_slice(b"'\\''");
            } else {
                out.push(byte);
            }
        }
        out.extend_from_slice(b"' ");
    }
    out
}

/// `$(...)`: output without its trailing newlines.
pub fn trim(out: &[u8]) -> &[u8] {
    let end = out.iter().rposition(|&b| b != b'\n').map_or(0, |i| i + 1);
    &out[..end]
}

/// The lines a `while read` loop sees: only newline-terminated ones.
pub fn lines(out: &[u8]) -> impl Iterator<Item = &[u8]> {
    out.split_inclusive(|&b| b == b'\n')
        .filter_map(|line| line.strip_suffix(b"\n"))
}

/// `IFS='|' read -r` into `count` variables. The last one takes the rest,
/// minus one trailing `|` when that is the only delimiter left.
pub fn fields(line: &[u8], count: usize) -> Vec<&[u8]> {
    let mut out = Vec::with_capacity(count);
    let mut rest = line;
    while out.len() + 1 < count {
        match rest.iter().position(|&b| b == b'|') {
            Some(i) => {
                out.push(&rest[..i]);
                rest = &rest[i + 1..];
            }
            None => {
                out.push(rest);
                rest = b"";
            }
        }
    }
    if let Some((last, head)) = rest.split_last() {
        if *last == b'|' && !head.contains(&b'|') {
            rest = head;
        }
    }
    out.push(rest);
    out
}

/// The existing session for `session`: the first one in its group, else the
/// session with that exact name. Input is `id|name|group` lines.
pub fn existing_session(listing: &[u8], session: &[u8]) -> Option<Vec<u8>> {
    let mut base: &[u8] = b"";
    for line in lines(listing) {
        let f = fields(line, 3);
        if f[2] == session {
            if !f[0].is_empty() {
                return Some(f[0].to_vec());
            }
            break;
        }
        if f[1] == session {
            base = f[0];
        }
    }
    (!base.is_empty()).then(|| base.to_vec())
}

/// A session name tmux targets unambiguously: nonempty, no colon or dot.
pub fn valid_session(name: &[u8]) -> bool {
    !name.is_empty() && !name.iter().any(|&b| b == b':' || b == b'.')
}

/// One configured project: dir, name, shell, resume, command, named.
pub type Record = [Vec<u8>; 6];

/// Complete groups of six NUL-terminated fields from `project-config records`.
pub fn records(data: &[u8]) -> Vec<Record> {
    let fields: Vec<&[u8]> = data.split_inclusive(|&b| b == 0).collect();
    fields
        .as_chunks::<6>()
        .0
        .iter()
        .filter(|group| group[5].ends_with(&[0]))
        .map(|group| std::array::from_fn(|i| group[i][..group[i].len() - 1].to_vec()))
        .collect()
}

/// Where a project window goes, from `index|name` lines: `None` when a
/// window already has the name, else `index`, or after the highest index
/// when `index` is taken. The bootstrap window at 999999 is ignored.
pub fn slot(listing: &[u8], name: &[u8], index: i64, bootstrap: bool) -> Option<i64> {
    let (mut occupied, mut max) = (false, -1);
    let own = index.to_string();
    for line in lines(listing) {
        let f = fields(line, 2);
        if bootstrap && f[0] == b"999999" {
            continue;
        }
        if f[1] == name {
            return None;
        }
        occupied |= f[0] == own.as_bytes();
        if f[0] != b"999999" {
            let value = std::str::from_utf8(f[0])
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            max = max.max(value);
        }
    }
    Some(if occupied { max + 1 } else { index })
}

/// `^[0-9]+$` and at most 65535.
pub fn valid_port(port: &[u8]) -> bool {
    !port.is_empty()
        && port.iter().all(u8::is_ascii_digit)
        && port
            .iter()
            .try_fold(0u32, |n, &b| {
                let n = n * 10 + u32::from(b - b'0');
                (n <= 65535).then_some(n)
            })
            .is_some()
}

/// The hook body for one session: `run-shell -b` of the sync command.
pub fn hook(command: &[u8]) -> Vec<u8> {
    let mut inner = command.to_vec();
    inner.extend_from_slice(b"'#{session_id}' >/dev/null 2>&1");
    let mut out = b"run-shell -b ".to_vec();
    out.extend(quote(&[inner]));
    out
}

/// The `/bin/sh -c` body of a main window: wait for the layout gate, run
/// the quoted launcher, then leave the default shell.
pub fn main_command(gate: &[u8], launcher: &[u8], shell: &[u8]) -> Vec<u8> {
    let mut out = b"tmux wait-for '".to_vec();
    out.extend_from_slice(gate);
    out.extend_from_slice(b"'; ");
    out.extend_from_slice(launcher);
    out.extend_from_slice(b"; exec ");
    out.extend(quote(&[shell]));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_matches_projects_quote() {
        assert_eq!(quote(&["a b", "it's"]), b"'a b' 'it'\\''s' ".to_vec());
        assert_eq!(quote::<&str>(&[]), b"".to_vec());
        assert_eq!(
            hook(b"'env' "),
            b"run-shell -b ''\\''env'\\'' '\\''#{session_id}'\\'' >/dev/null 2>&1' ".to_vec()
        );
        assert_eq!(
            main_command(b"g", b"'x' ", b"/bin/sh"),
            b"tmux wait-for 'g'; 'x' ; exec '/bin/sh' ".to_vec()
        );
    }

    #[test]
    fn read_splitting() {
        assert_eq!(fields(b"1|n|", 2), [&b"1"[..], b"n"]);
        assert_eq!(fields(b"1|n|x|", 2), [&b"1"[..], b"n|x|"]);
        assert_eq!(fields(b"1|", 2), [&b"1"[..], b""]);
        assert_eq!(fields(b"a|b|c|", 3), [&b"a"[..], b"b", b"c"]);
        assert_eq!(fields(b"a|b", 3), [&b"a"[..], b"b", b""]);
        assert_eq!(fields(b"a", 3), [&b"a"[..], b"", b""]);
        assert_eq!(lines(b"a\nb").collect::<Vec<_>>(), [b"a"]);
        assert_eq!(trim(b"x\n\n"), b"x");
    }

    #[test]
    fn sessions() {
        let list = b"$0|main|\n$1|other|main\n$2|main-1|main\n";
        assert_eq!(existing_session(list, b"main"), Some(b"$1".to_vec()));
        assert_eq!(
            existing_session(b"$0|main|\n", b"main"),
            Some(b"$0".to_vec())
        );
        assert_eq!(
            existing_session(b"$0|main|\n|x|main\n", b"main"),
            Some(b"$0".to_vec())
        );
        assert_eq!(existing_session(b"$0|x|\n", b"main"), None);
        assert!(valid_session(b"main") && !valid_session(b"") && !valid_session(b"a.b"));
        assert!(!valid_session(b"a:b"));
    }

    #[test]
    fn record_groups() {
        let got = records(b"d\0n\x001\0\0c\x000\0partial\0");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0][0], b"d");
        assert_eq!(got[0][2], b"1");
        assert_eq!(got[0][3], b"");
        assert!(records(b"a\0b\0c\0d\0e\0f").is_empty());
    }

    #[test]
    fn slots() {
        assert_eq!(slot(b"0|a\n1|b\n", b"b", 2, false), None);
        assert_eq!(slot(b"0|a\n3|b\n", b"c", 1, false), Some(1));
        assert_eq!(slot(b"0|a\n3|b\n", b"c", 3, false), Some(4));
        assert_eq!(slot(b"999999|c\n", b"c", 0, true), Some(0));
        assert_eq!(slot(b"999999|x\n0|y\n", b"c", 0, false), Some(1));
    }

    #[test]
    fn ports() {
        for ok in ["0", "8765", "65535", "000080"] {
            assert!(valid_port(ok.as_bytes()), "{ok}");
        }
        for bad in ["", "65536", "-1", "1a", "99999999999999999999"] {
            assert!(!valid_port(bad.as_bytes()), "{bad}");
        }
    }
}
