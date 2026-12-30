//! Project rows are Unix bytes. The caller supplies filesystem observations and
//! owns locking, publication, and delivery of diagnostics.
mod edit;
mod parse;

pub use edit::edit;
pub use parse::{parse_projects, words};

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
