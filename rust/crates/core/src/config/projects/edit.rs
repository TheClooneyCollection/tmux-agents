//! Project config edits: add, save, set and unset.
use super::parse::{assignment, space};
use super::{render, short, Bytes, Error, Paths, Project};

fn newline(t: &[u8]) -> bool {
    t.contains(&b'\r') || t.contains(&b'\n')
}
const NEWLINE: &[u8] = b"project fields cannot contain newlines";

fn add(args: &[Bytes], rows: &[Project], end: usize) -> Result<(usize, Bytes), Error> {
    let Some(dir) = args.first().filter(|d| !d.is_empty()) else {
        return Err(Error::usage(
            b"usage: main-sequence add DIR [name=NAME] [shell] [command=CMD] [resume=ID] [--at N]",
        ));
    };
    let mut tokens = vec![dir.clone()];
    let mut at = None;
    let mut fields = args[1..].iter();
    while let Some(field) = fields.next() {
        if field == b"--at" {
            at = Some(
                fields
                    .next()
                    .ok_or_else(|| Error::usage(b"--at requires a position"))?,
            );
        } else if matches!(field.as_slice(), b"shell" | b"role=main")
            || assignment(field, b"name=")
            || assignment(field, b"resume=")
            || assignment(field, b"command=")
        {
            tokens.push(field.clone());
        } else {
            return Err(Error::usage(
                &[b"unknown project field '".as_slice(), field, b"'"].concat(),
            ));
        }
    }
    if tokens.iter().any(|t| newline(t)) {
        return Err(Error::usage(NEWLINE));
    }
    let mut position = end;
    if let Some(raw) = at {
        let n = std::str::from_utf8(raw)
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|&n| n > 0 && n <= rows.len() + 1 && n.to_string().as_bytes() == raw)
            .ok_or_else(|| {
                Error::usage(
                    format!(
                        "--at must be a project position from 1 to {}",
                        rows.len() + 1
                    )
                    .as_bytes(),
                )
            })?;
        if let Some(row) = rows.get(n - 1) {
            position = row.line
        }
    }
    Ok((position, render(&tokens, b"")))
}

/// `add` or `save`: inserts a line; none for a duplicate save.
fn insert(
    mode: &[u8],
    lines: &mut Vec<Bytes>,
    rows: &[Project],
    args: &[Bytes],
    paths: &Paths<'_>,
) -> Result<Option<Bytes>, Error> {
    let (position, text) = if mode == b"save" {
        let dir = paths.canonical(args.first().map_or(b".", Vec::as_slice));
        if rows.iter().any(|r| r.directory == dir) {
            return Ok(None);
        }
        (
            lines.len(),
            render(&[short(&dir, &paths.canonical(paths.home))], b""),
        )
    } else {
        add(args, rows, lines.len())?
    };
    if position > 0 && !lines[position - 1].ends_with(b"\n") {
        lines[position - 1].push(b'\n')
    }
    lines.insert(position, text);
    Ok(Some(if mode == b"add" {
        lines[position].clone()
    } else {
        vec![]
    }))
}

/// The one row a selector names, by directory or name.
fn select<'a>(
    rows: &'a [Project],
    lines: &[Bytes],
    selector: &[u8],
    dir: &[u8],
) -> Result<&'a Project, Error> {
    let matches = rows
        .iter()
        .filter(|r| r.directory == dir || r.name == selector)
        .collect::<Vec<_>>();
    match matches.as_slice() {
        [] => Err(Error {
            code: 1,
            stderr: [b"no project matches '".as_slice(), selector, b"'\n"].concat(),
        }),
        [row] => Ok(row),
        _ => {
            let mut stderr = [
                b"ambiguous project '".as_slice(),
                selector,
                b"'; choose a unique name:\n",
            ]
            .concat();
            for r in matches {
                stderr.extend(format!("  line {}: ", r.line + 1).as_bytes());
                let line = &lines[r.line];
                stderr.extend_from_slice(line.strip_suffix(b"\n").unwrap_or(line));
                stderr.push(b'\n');
            }
            Err(Error { code: 1, stderr })
        }
    }
}

/// Rewrites a row's line with `field` set or its key removed.
fn rewrite(lines: &mut [Bytes], row: &Project, field: &[u8], set: bool) -> Bytes {
    let prefix = if field.starts_with(b"command") {
        b"command=".as_slice()
    } else {
        b"resume="
    };
    let mut tokens = row
        .tokens
        .iter()
        .enumerate()
        .filter(|(i, t)| *i == 0 || !t.starts_with(prefix))
        .map(|(_, t)| t.clone())
        .collect::<Vec<_>>();
    if set {
        tokens.push(field.to_vec())
    }
    let line = &mut lines[row.line];
    line.truncate(line.iter().take_while(|&&b| space(b)).count());
    line.extend(render(&tokens, &row.comment));
    line.clone()
}

/// None means a duplicate save, so the caller must skip publication.
/// Otherwise the returned bytes go to stdout, including the final newline.
pub fn edit(
    mode: &[u8],
    lines: &mut Vec<Bytes>,
    rows: &[Project],
    args: &[Bytes],
    paths: &Paths<'_>,
) -> Result<Option<Bytes>, Error> {
    if matches!(mode, b"add" | b"save") {
        return insert(mode, lines, rows, args, paths);
    }
    if !matches!(mode, b"set" | b"unset") {
        return Err(Error::usage(
            &[b"unknown project config operation '".as_slice(), mode, b"'"].concat(),
        ));
    }
    let usage = || {
        Error::usage(b"usage: main-sequence set DIR|NAME resume=ID|command=CMD | unset DIR|NAME resume|command")
    };
    let [selector, field] = args else {
        return Err(usage());
    };
    let set = mode == b"set";
    let valid = if set {
        assignment(field, b"command=") || assignment(field, b"resume=")
    } else {
        matches!(field.as_slice(), b"command" | b"resume")
    };
    if !valid {
        return Err(usage());
    }
    if field.starts_with(b"command=") && newline(field) {
        return Err(Error::usage(NEWLINE));
    }
    let dir = paths.canonical(selector);
    let row = select(rows, lines, selector, &dir)?;
    Ok(Some(rewrite(lines, row, field, set)))
}
