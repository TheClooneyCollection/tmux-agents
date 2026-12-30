//! Bash and zsh history files read into NUL-separated, newest-first rows.

use super::Options;
use std::{collections::HashSet, env, fs, path::PathBuf};

fn digits(s: &[u8]) -> bool {
    !s.is_empty() && s.iter().all(u8::is_ascii_digit)
}
fn timestamp(s: &[u8]) -> bool {
    s.strip_prefix(b"#").is_some_and(digits)
}
pub(super) fn read_rows(o: &Options, bash: bool) -> Vec<u8> {
    let path = o
        .file
        .clone()
        .or_else(|| env::var_os("HISTFILE").map(PathBuf::from))
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(if bash {
                ".bash_history"
            } else {
                ".zsh_history"
            })
        });
    if !path.is_file() {
        return vec![];
    }
    let raw = fs::read(path).unwrap_or_default();
    let mut lines: Vec<_> = raw.split(|&b| b == b'\n').collect();
    if lines.last() == Some(&&b""[..]) {
        lines.pop();
    }
    let rows: Vec<Vec<u8>> = if !bash {
        zsh(lines)
    } else if lines.iter().any(|l| timestamp(l)) {
        lines
            .split(|l| timestamp(l))
            .filter(|g| !g.is_empty())
            .map(|g| g.join(&b'\n'))
            .collect()
    } else {
        lines.into_iter().map(Vec::from).collect()
    };
    let mut seen = HashSet::new();
    let mut result = vec![];
    for row in rows.iter().rev() {
        if valid(row) && seen.insert(row) {
            result.extend(row);
            result.push(0);
        }
    }
    result
}
pub(super) fn valid(s: &[u8]) -> bool {
    !s.contains(&0) && s.iter().any(|b| !b.is_ascii_whitespace() && *b != 11)
}
fn zsh(lines: Vec<&[u8]>) -> Vec<Vec<u8>> {
    let mut rows = vec![];
    let mut current = vec![];
    for mut line in lines {
        if current.is_empty() {
            if let Some(rest) = line.strip_prefix(b": ") {
                if let Some(end) = rest.iter().position(|&b| b == b';') {
                    let mut fields = rest[..end].split(|&b| b == b':');
                    if fields.next().is_some_and(digits)
                        && fields.next().is_some_and(digits)
                        && fields.next().is_none()
                    {
                        line = &rest[end + 1..];
                    }
                }
            }
        }
        if let Some(chunk) = line.strip_suffix(b"\\") {
            current.extend(chunk);
            current.push(b'\n');
        } else {
            current.extend(line);
            rows.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        rows.push(current)
    }
    rows.into_iter()
        .map(|row| {
            let mut bytes = row.into_iter();
            let mut out = vec![];
            while let Some(b) = bytes.next() {
                out.push(if b == 0x83 {
                    bytes.next().map_or(b, |v| v ^ 32)
                } else {
                    b
                });
            }
            out
        })
        .collect()
}
