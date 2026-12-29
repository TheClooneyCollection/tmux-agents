//! Project rows are Unix bytes. The caller supplies filesystem observations and
//! owns locking, publication, and delivery of diagnostics.
pub type Bytes = Vec<u8>;

pub struct Paths<'a> {
    pub home: &'a [u8],
    pub is_dir: &'a dyn Fn(&[u8]) -> bool,
    /// Non-strict realpath, allowing a missing final component.
    pub realpath: &'a dyn Fn(&[u8]) -> Bytes,
}

impl Paths<'_> {
    pub fn canonical(&self, path: &[u8]) -> Bytes {
        let expanded;
        let path = if path == b"~" || path.starts_with(b"~/") {
            expanded = [self.home, &path[1..]].concat();
            &expanded[..]
        } else {
            path
        };
        let parent = match path.iter().rposition(|&b| b == b'/') {
            None => b".",
            Some(i) => &path[..=i],
        };
        if (self.is_dir)(parent) {
            (self.realpath)(path)
        } else {
            path.to_vec()
        }
    }
}

pub fn short(path: &[u8], home: &[u8]) -> Bytes {
    match path.strip_prefix(home) {
        Some(rest) if rest.is_empty() || rest.starts_with(b"/") => [b"~".as_slice(), rest].concat(),
        _ => path.to_vec(),
    }
}

pub fn quote(value: &[u8]) -> Bytes {
    if !value.is_empty()
        && value
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b"_~./=:-".contains(b))
    {
        return value.to_vec();
    }
    let mut out = vec![b'\''];
    for &b in value {
        if b == b'\'' {
            out.extend_from_slice(br"'\''")
        } else {
            out.push(b)
        }
    }
    out.push(b'\'');
    out
}

pub fn render(tokens: &[Bytes], comment: &[u8]) -> Bytes {
    let mut out = tokens
        .iter()
        .map(|t| quote(t))
        .collect::<Vec<_>>()
        .join(&b' ');
    if !comment.is_empty() {
        out.push(b' ');
        out.extend_from_slice(comment)
    }
    out.push(b'\n');
    out
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Project {
    pub directory: Bytes,
    pub name: Bytes,
    pub shell: bool,
    pub resume: Bytes,
    pub command: Bytes,
    pub named: bool,
    pub line: usize,
    pub tokens: Vec<Bytes>,
    pub comment: Bytes,
}

impl Project {
    pub fn key(&self) -> Bytes {
        [&self.directory[..], b"\0", &self.name].concat()
    }
    pub fn record(&self) -> Bytes {
        let flag = |v| if v { b"1" } else { b"0" };
        [
            &self.key()[..],
            b"\0",
            flag(self.shell),
            b"\0",
            &self.resume,
            b"\0",
            &self.command,
            b"\0",
            flag(self.named),
            b"\0",
        ]
        .concat()
    }
}

fn space(b: u8) -> bool {
    b.is_ascii_whitespace() || b == 11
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
                let end = line[i..].split(|&c| c == b'\n').next().unwrap();
                comment = if line.ends_with(b"\r\n") {
                    &end[..end.len() - 1]
                } else {
                    end
                }
                .to_vec();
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
                f => stderr.extend([&loc[..], b": unknown field '", f, b"'; ignored\n"].concat()),
            }
        }
        if let Some(id) = native(&row.command) {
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
        rows.push(row);
    }
    Ok(rows)
}

#[derive(Debug, PartialEq, Eq)]
pub struct Error {
    pub code: u8,
    pub stderr: Bytes,
}
impl Error {
    fn usage(message: &[u8]) -> Self {
        Self {
            code: 255,
            stderr: [message, b"\n"].concat(),
        }
    }
    /// Only edit and list usage errors inherit ENOENT from a missing source.
    pub fn for_source(mut self, exists: bool) -> Self {
        if !exists && self.code == 255 {
            self.code = 2
        }
        self
    }
}

fn assignment(field: &[u8], prefix: &[u8]) -> bool {
    field.starts_with(prefix) && field.len() > prefix.len()
}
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
        return Ok(Some(if mode == b"add" {
            lines[position].clone()
        } else {
            vec![]
        }));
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
    let matches = rows
        .iter()
        .filter(|r| r.directory == dir || r.name == *selector)
        .collect::<Vec<_>>();
    let row = match matches.as_slice() {
        [] => {
            return Err(Error {
                code: 1,
                stderr: [b"no project matches '".as_slice(), selector, b"'\n"].concat(),
            })
        }
        [row] => row,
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
            return Err(Error { code: 1, stderr });
        }
    };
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
        tokens.push(field.clone())
    }
    let line = &mut lines[row.line];
    line.truncate(line.iter().take_while(|&&b| space(b)).count());
    line.extend(render(&tokens, &row.comment));
    Ok(Some(line.clone()))
}

pub fn split_lines(original: &[u8]) -> Vec<Bytes> {
    original
        .split_inclusive(|&b| b == b'\n')
        .map(<[u8]>::to_vec)
        .collect()
}

pub fn list(lines: &[Bytes], args: &[Bytes], exists: bool) -> Result<Bytes, Error> {
    if args.is_empty() {
        Ok(lines.concat())
    } else {
        Err(Error::usage(b"usage: main-sequence list").for_source(exists))
    }
}

pub fn records(rows: &[Project]) -> Bytes {
    rows.iter().flat_map(Project::record).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> Paths<'static> {
        Paths {
            home: b"/home/test",
            is_dir: &|p| p != b"/home/test/missing/",
            realpath: &|p| match p {
                b"." => b"/home/test".to_vec(),
                p if p.starts_with(b"/") => p.to_vec(),
                p => [b"/home/test/".as_slice(), p].concat(),
            },
        }
    }
    fn fields(values: &[&[u8]]) -> Vec<Bytes> {
        values.iter().map(|v| v.to_vec()).collect()
    }
    fn parse(lines: &[Bytes]) -> Vec<Project> {
        parse_projects(lines, b"p", &paths(), &mut vec![]).unwrap()
    }

    #[test]
    fn raw_project_bytes() {
        let data = b"x name=caf\xff unknown\xfe\n";
        let mut lines = split_lines(data);
        let mut stderr = vec![];
        let rows = parse_projects(&lines, b"p", &paths(), &mut stderr).unwrap();
        assert_eq!(records(&rows), b"/home/test/x\0caf\xff\x000\0\0\x001\0");
        assert_eq!(stderr, b"p:1: unknown field 'unknown\xfe'; ignored\n");
        assert_eq!(list(&lines, &[], true).unwrap(), data);
        let out = edit(
            b"set",
            &mut lines,
            &rows,
            &fields(&[b"caf\xff", b"resume=id"]),
            &paths(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(out, b"x 'name=caf\xff' 'unknown\xfe' resume=id\n");
        assert_eq!(lines.concat(), out);
    }

    #[test]
    fn ambiguous_final_line() {
        let mut lines = split_lines(b"x name=a\ny name=a");
        let rows = parse(&lines);
        for (mode, field) in [
            (b"set".as_slice(), b"resume=id".as_slice()),
            (b"unset", b"resume"),
        ] {
            let err = edit(mode, &mut lines, &rows, &fields(&[b"a", field]), &paths()).unwrap_err();
            assert_eq!(err.code, 1);
            assert_eq!(err.stderr,b"ambiguous project 'a'; choose a unique name:\n  line 1: x name=a\n  line 2: y name=a\n");
        }
    }

    #[test]
    fn save_without_directory() {
        let mut lines = vec![];
        assert_eq!(
            edit(b"save", &mut lines, &[], &[], &paths()),
            Ok(Some(vec![]))
        );
        assert_eq!(lines.concat(), b"~\n");
        let rows = parse(&lines);
        assert_eq!(edit(b"save", &mut lines, &rows, &[], &paths()), Ok(None));
    }

    #[test]
    fn project_records() {
        let rows = parse(&fields(&[
            b"# projects\n",
            br##""~/two words" 'name=one # two' role=main resume=abc # keep"##,
            br#"~ 'command=printf "a b"' resume=ignored"#,
            b"/ shell",
        ]));
        assert_eq!(rows[0].comment, b"# keep");
        assert_eq!(records(&rows),b"/home/test/two words\0one # two\x000\0abc\0\x001\0/home/test\0test\x001\0ignored\0printf \"a b\"\x000\0/\0root\x001\0\0\x000\0");
    }

    #[test]
    fn literal_words() {
        let tokens = fields(&[
            b"it's",
            b"name=two words",
            b"command=$(touch nope) #",
            br"a\b",
            b"",
        ]);
        assert_eq!(words(&render(&tokens, b""), b"p"), Ok((tokens, vec![])));
        assert_eq!(
            words(br##"a\ b "c\q" name=\#x#comment"##, b"p"),
            Ok((fields(&[b"a b", b"cq", b"name=#x"]), b"#comment".to_vec()))
        );
    }

    #[test]
    fn native_resume() {
        for command in ["claude --resume x-y", "codex resume x-y"] {
            let rows = parse(&split_lines(
                format!("~ shell command=\"{command}\"\n~ command=\"{command}\" resume=explicit")
                    .as_bytes(),
            ));
            assert_eq!(rows[0].tokens, fields(&[b"~", b"role=main", b"resume=x-y"]));
            assert!(!rows[1].shell && rows[1].command.is_empty());
            assert_eq!(rows[1].resume, b"explicit");
        }
        let rows = parse(&split_lines(br#"~ command="codex resume x --flag""#));
        assert!(rows[0].shell);
        assert_eq!(rows[0].command, b"codex resume x --flag");
    }

    #[test]
    fn invalid_lines() {
        let mut stderr = vec![];
        assert_eq!(
            parse_projects(
                &split_lines(b"~ role=worker name=\n~ \"name=bad"),
                b"p",
                &paths(),
                &mut stderr
            ),
            Err(255)
        );
        assert_eq!(stderr,b"p:1: unknown field 'role=worker'; ignored\np:1: unknown field 'name='; ignored\np:2: malformed quoting; config unchanged\n");
    }

    #[test]
    fn missing_directory_with_trailing_slash() {
        let rows = parse(&split_lines(b"~/missing/"));
        assert_eq!(rows[0].directory, b"/home/test/missing/");
        assert_eq!(rows[0].name, b"missing");
    }

    #[test]
    fn edit_preserves_indent_and_comment() {
        let mut lines = split_lines(b"# header\n \tx name=a resume=old# keep\r\n");
        let rows = parse(&lines);
        edit(
            b"set",
            &mut lines,
            &rows,
            &fields(&[b"a", b"command=$(echo hi)"]),
            &paths(),
        )
        .unwrap();
        assert_eq!(
            lines[1],
            b" \tx name=a resume=old 'command=$(echo hi)' # keep\n"
        );
        let rows = parse(&lines);
        edit(
            b"unset",
            &mut lines,
            &rows,
            &fields(&[b"a", b"resume"]),
            &paths(),
        )
        .unwrap();
        assert_eq!(
            lines.concat(),
            b"# header\n \tx name=a 'command=$(echo hi)' # keep\n"
        );
    }

    #[test]
    fn add_at_project_position() {
        let mut lines = split_lines(b"x\n# header\ny");
        let rows = parse(&lines);
        for n in [b"02".as_slice(), b"999", b"+1"] {
            let err = edit(
                b"add",
                &mut lines,
                &rows,
                &fields(&[b"a", b"--at", n]),
                &paths(),
            )
            .unwrap_err();
            assert_eq!(err.for_source(false).code, 2);
        }
        edit(
            b"add",
            &mut lines,
            &rows,
            &fields(&[b"a b", b"--at", b"2"]),
            &paths(),
        )
        .unwrap();
        let rows = parse(&lines);
        edit(b"add", &mut lines, &rows, &fields(&[b"z"]), &paths()).unwrap();
        assert_eq!(lines.concat(), b"x\n# header\n'a b'\ny\nz\n");
    }
}
