//! Project config lines: shell-style words and project rows.
use super::{Bytes, Paths, Project};

pub(super) fn space(b: u8) -> bool {
    b.is_ascii_whitespace() || b == 11
}

pub(super) fn assignment(field: &[u8], prefix: &[u8]) -> bool {
    field.starts_with(prefix) && field.len() > prefix.len()
}

/// The `#` comment starting at `i`, without its line ending.
fn comment_at(line: &[u8], i: usize) -> Bytes {
    let end = line[i..].split(|&c| c == b'\n').next().unwrap();
    if line.ends_with(b"\r\n") {
        &end[..end.len() - 1]
    } else {
        end
    }
    .to_vec()
}

pub fn words(line: &[u8], location: &[u8]) -> Result<(Vec<Bytes>, Bytes), Bytes> {
    let malformed = || [location, b": malformed quoting; config unchanged\n"].concat();
    let mut tokens = Vec::new();
    let mut token = Bytes::new();
    let mut active = false;
    let mut delimiter = None;
    let mut comment = Bytes::new();
    let mut chars = line.iter().copied().enumerate();
    while let Some((i, b)) = chars.next() {
        if delimiter == Some(b) {
            delimiter = None;
            continue;
        }
        if delimiter.is_none() {
            if b == b'#' {
                comment = comment_at(line, i);
                break;
            }
            if space(b) {
                if active {
                    tokens.push(std::mem::take(&mut token));
                    active = false
                }
                continue;
            }
            active = true;
            if matches!(b, b'\'' | b'"') {
                delimiter = Some(b);
                continue;
            }
        }
        if b == b'\\' && delimiter != Some(b'\'') {
            let (_, escaped) = chars
                .next()
                .filter(|&(_, c)| c != b'\n')
                .ok_or_else(malformed)?;
            token.push(escaped);
        } else {
            token.push(b)
        }
    }
    if delimiter.is_some() {
        return Err(malformed());
    }
    if active {
        tokens.push(token)
    }
    Ok((tokens, comment))
}

fn native(command: &[u8]) -> Option<&[u8]> {
    if command.first().is_some_and(|&b| space(b)) {
        return None;
    }
    let parts = command
        .split(|&b| space(b))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    match parts.as_slice() {
        [b"claude" | b"codex"] => Some(b""),
        [b"claude", b"--resume", id] | [b"codex", b"resume", id]
            if id.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'-') =>
        {
            Some(id)
        }
        _ => None,
    }
}

/// Applies a row's fields after the directory; unknown ones warn.
fn apply_fields(row: &mut Project, loc: &[u8], stderr: &mut Bytes) {
    for field in &row.tokens[1..] {
        match field.as_slice() {
            f if assignment(f, b"name=") => {
                row.name = f[5..].to_vec();
                row.named = true
            }
            b"shell" => row.shell = true,
            b"role=main" => (),
            f if f.starts_with(b"command=") => {
                row.shell = true;
                row.command = f[8..].to_vec()
            }
            f if f.starts_with(b"resume=") => row.resume = f[7..].to_vec(),
            f => stderr.extend([loc, b": unknown field '", f, b"'; ignored\n"].concat()),
        }
    }
}

/// A plain `claude`/`codex` command becomes a main row with its resume ID.
fn normalize_native(row: &mut Project) {
    let Some(id) = native(&row.command) else {
        return;
    };
    if row.resume.is_empty() {
        row.resume = id.to_vec()
    }
    row.command.clear();
    row.shell = false;
    row.tokens.retain(|t| {
        !matches!(t.as_slice(), b"shell" | b"role=main")
            && !t.starts_with(b"command=")
            && !t.starts_with(b"resume=")
    });
    row.tokens.push(b"role=main".to_vec());
    if !row.resume.is_empty() {
        row.tokens
            .push([b"resume=".as_slice(), &row.resume].concat())
    }
}

/// On failure the diagnostic follows any earlier warnings in stderr.
pub fn parse_projects(
    lines: &[Bytes],
    source: &[u8],
    paths: &Paths<'_>,
    stderr: &mut Bytes,
) -> Result<Vec<Project>, u8> {
    let mut rows = Vec::new();
    for (line, text) in lines.iter().enumerate() {
        let loc = [source, format!(":{}", line + 1).as_bytes()].concat();
        let (tokens, comment) = words(text, &loc).map_err(|err| {
            stderr.extend(err);
            255u8
        })?;
        let Some(first) = tokens.first() else {
            continue;
        };
        let directory = paths.canonical(first);
        let name = directory
            .rsplit(|&b| b == b'/')
            .find(|s| !s.is_empty())
            .unwrap_or(b"root")
            .to_vec();
        let mut row = Project {
            directory,
            name,
            shell: false,
            named: false,
            command: vec![],
            resume: vec![],
            line,
            tokens,
            comment,
        };
        apply_fields(&mut row, &loc, stderr);
        normalize_native(&mut row);
        rows.push(row);
    }
    Ok(rows)
}
