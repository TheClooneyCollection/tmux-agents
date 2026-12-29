//! Main sequence config operations. The CLI supplies ta-tmux and session storage.
use super::projects::{quote, render, short, Bytes, Error, Paths, Project};
use crate::{
    ids::valid_agent_id,
    json::{self, Style, Value},
};
use std::collections::{BTreeMap, HashMap};

pub trait Backend {
    /// Raw stdout or positive exit status (255 for signal termination).
    fn tmux(&mut self, args: &[&[u8]]) -> Result<Bytes, u8>;
    fn record(&self, agent: &str) -> Option<Bytes>;
}

fn error(msg: &[u8]) -> Error {
    Error {
        code: 255,
        stderr: [msg, b"\n"].concat(),
    }
}
fn run(io: &mut impl Backend, args: &[&[u8]], message: &str) -> Result<Bytes, Error> {
    let mut out = io.tmux(args).map_err(|code| Error {
        code,
        ..error(message.as_bytes())
    })?;
    if out.last() == Some(&b'\n') {
        out.pop();
    }
    Ok(out)
}

// Preserve non-UTF8 Unix bytes across the String-based JSON codec. Escape
// literal private-use markers too so valid filenames round trip unchanged.
fn text(bytes: &[u8]) -> String {
    let mut s = String::new();
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            if c == '\u{e000}' {
                s.push(c);
            }
            s.push(c);
        }
        for &b in chunk.invalid() {
            s.push('\u{e000}');
            s.push(char::from(b));
        }
    }
    s
}
fn encode(v: Value) -> Bytes {
    let s = json::dumps(&v, Style::Compact);
    let mut chars = s.chars().peekable();
    let mut out = vec![];
    while let Some(c) = chars.next() {
        if c == '\u{e000}' {
            match chars.peek() {
                Some('\u{e000}') => {
                    chars.next();
                }
                Some('\u{80}'..='\u{ff}') => {
                    out.push(chars.next().unwrap() as u8);
                    continue;
                }
                _ => {}
            }
        }
        out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
    }
    out
}

const OWNER: &str = "@main_sequence_owner";
const PANE: &str = "@main_sequence_pane";
const SHELL: &str = "@main_sequence_shell";
const COMMAND: &str = "@main_sequence_command";
const RESUME: &str = "@main_sequence_resume";
const SEEN: &[u8] = b"@main_sequence_seen";
type Pane = HashMap<&'static str, Bytes>;

fn windows(io: &mut impl Backend, session: &[u8], diff: bool) -> Result<Vec<Vec<Pane>>, Error> {
    let mut fields = vec![
        "window_id",
        "window_index",
        "window_name",
        "pane_id",
        "pane_current_path",
        "@role",
        "@agent_id",
    ];
    let message = if diff {
        fields.extend([PANE, COMMAND, "pane_dead"]);
        "main-sequence diff: cannot read panes"
    } else {
        fields.extend([OWNER, PANE, SHELL, COMMAND, RESUME]);
        "tmux snapshot failed; config unchanged"
    };
    let fmt = fields
        .iter()
        .map(|k| format!("#{{{k}}}"))
        .collect::<Vec<_>>()
        .join("\t");
    let output = run(
        io,
        &[b"list-panes", b"-s", b"-t", session, b"-F", fmt.as_bytes()],
        message,
    )?;
    let mut groups: Vec<Vec<Pane>> = vec![];
    let mut indices = HashMap::new();
    if !output.is_empty() {
        for line in output.split(|&b| b == b'\n') {
            let values: Vec<_> = line.split(|&b| b == b'\t').collect();
            if values.len() != fields.len() {
                if diff {
                    return Err(error(b"main-sequence diff: invalid pane fields"));
                }
                let hex: String = line.iter().map(|b| format!("{b:02x}")).collect();
                return Err(error(
                    format!(
                        "invalid live window fields ({}, {hex}); config unchanged",
                        values.len()
                    )
                    .as_bytes(),
                ));
            }
            let i = *indices.entry(values[0]).or_insert_with(|| {
                groups.push(vec![]);
                groups.len() - 1
            });
            groups[i].push(
                fields
                    .iter()
                    .copied()
                    .zip(values.into_iter().map(<[u8]>::to_vec))
                    .collect(),
            );
        }
    }
    Ok(groups)
}
fn representative(panes: &[Pane], diff: bool) -> (&Pane, usize) {
    let mut mains = panes.iter().filter(|p| {
        p["@role"] == b"main" && (!diff || (!p["@agent_id"].is_empty() && p["pane_dead"] != b"1"))
    });
    if let Some(p) = mains.next() {
        return (p, 1 + mains.count());
    }
    (
        panes
            .iter()
            .find(|p| p["pane_id"] == p[PANE])
            .unwrap_or(&panes[0]),
        0,
    )
}
#[derive(Default)]
struct Conversation {
    record: bool,
    id: Bytes,
    turns: Bytes,
}
fn conversation(io: &impl Backend, p: &Pane, keep_empty: bool) -> Conversation {
    let mut rec = Conversation::default();
    if let Some(data) = std::str::from_utf8(&p["@agent_id"])
        .ok()
        .filter(|id| valid_agent_id(id))
        .and_then(|id| io.record(id))
    {
        rec.record = true;
        for line in data.split(|&b| b == b'\n') {
            let Some(i) = line.iter().position(|&b| b == b'=') else {
                continue;
            };
            let v = &line[i + 1..];
            if keep_empty || !v.is_empty() {
                match &line[..i] {
                    b"id" => rec.id = v.to_vec(),
                    b"turns" => rec.turns = v.to_vec(),
                    _ => {}
                }
            }
        }
    }
    rec
}
fn fallback<'a>(s: &'a [u8], other: &'a [u8]) -> &'a [u8] {
    if s.is_empty() {
        other
    } else {
        s
    }
}
fn set(
    io: &mut impl Backend,
    window: &[u8],
    p: &Pane,
    key: &str,
    value: &[u8],
) -> Result<(), Error> {
    if p[key] != value {
        run(
            io,
            &[b"set-option", b"-w", b"-t", window, key.as_bytes(), value],
            "window disappeared during snapshot; config unchanged",
        )?;
    }
    Ok(())
}

pub fn snapshot(
    io: &mut impl Backend,
    paths: &Paths<'_>,
    lines: &[Bytes],
    rows: &[Project],
    session: &[u8],
) -> Result<Vec<Bytes>, Error> {
    let groups = windows(io, session, false)?;
    if groups.is_empty() {
        return Err(error(b"empty live snapshot; config unchanged"));
    }
    let history = run(
        io,
        &[b"show-option", b"-qv", b"-t", session, SEEN],
        "session history unavailable; config unchanged",
    )?;
    let Some(Value::Object(entries)) = json::parse(&text(fallback(&history, b"{}"))) else {
        return Err(error(b"invalid session history; config unchanged"));
    };
    let mut seen: BTreeMap<_, _> = entries.into_iter().collect();
    let mut keys = vec![];
    let mut live = HashMap::new();
    let mut by_id = HashMap::new();
    for panes in groups {
        let window = &panes[0]["window_id"];
        set(io, window, &panes[0], OWNER, session)?;
        let (p, mains) = representative(&panes, false);
        let dir = paths.canonical(&p["pane_current_path"]);
        let name = &p["window_name"];
        let key = [dir.as_slice(), b"\0", name].concat();
        let old = rows.iter().find(|r| r.directory == dir && r.name == *name);
        let shell = if mains > 0 {
            b"0"
        } else {
            fallback(
                &p[SHELL],
                if old.is_none_or(|r| r.shell) {
                    b"1"
                } else {
                    b"0"
                },
            )
        };
        let plain = shell != b"0";
        let command = if plain {
            fallback(&p[COMMAND], old.map_or(&[], |r| r.command.as_slice()))
        } else {
            b""
        };
        let rec = if plain {
            Conversation::default()
        } else {
            conversation(io, p, false)
        };
        let resume = if plain {
            b"".as_slice()
        } else {
            fallback(
                &rec.id,
                fallback(&p[RESUME], old.map_or(&[], |r| r.resume.as_slice())),
            )
        };
        for (k, v) in [
            (COMMAND, command),
            (PANE, &p["pane_id"]),
            (RESUME, resume),
            (SHELL, shell),
        ] {
            set(io, window, p, k, v)?;
        }
        let mut tokens = vec![
            short(&dir, paths.home),
            [b"name=".as_slice(), name].concat(),
        ];
        if plain {
            tokens.push(if command.is_empty() {
                b"shell".to_vec()
            } else {
                [b"command=".as_slice(), command].concat()
            });
        } else {
            tokens.push(b"role=main".to_vec());
            if !resume.is_empty() {
                tokens.push([b"resume=".as_slice(), resume].concat());
            }
        }
        if tokens.iter().flatten().any(|b| b"\r\n\t".contains(b)) {
            return Err(error(b"project fields cannot contain control characters"));
        }
        let key = text(&key);
        seen.insert(key.clone(), string(window));
        by_id.insert(text(window), key.clone());
        keys.push(key.clone());
        live.insert(
            key,
            render(&tokens, old.map_or(&[], |r| r.comment.as_slice())),
        );
    }
    let mut saved: Vec<_> = lines
        .iter()
        .filter(|line| {
            matches!(
                line.iter().find(|&&b| !b" \t\r\n\x0b\x0c".contains(&b)),
                None | Some(b'#')
            )
        })
        .cloned()
        .collect();
    // Pending projects follow the preceding surviving window across renames.
    let mut pending: HashMap<String, Vec<Bytes>> = HashMap::new();
    let mut anchor = String::new();
    for row in rows {
        let key = text(&row.key());
        if live.contains_key(&key) {
            anchor = key;
        } else if let Some(id) = seen.get(&key).filter(|v| truthy(v)) {
            if let Value::String(id) = id {
                if let Some(k) = by_id.get(id) {
                    anchor = k.clone();
                }
            }
        } else {
            let line = &lines[row.line];
            pending
                .entry(anchor.clone())
                .or_default()
                .push([line.strip_suffix(b"\n").unwrap_or(line), b"\n"].concat());
        }
    }
    saved.extend(pending.remove("").unwrap_or_default());
    for key in keys {
        saved.push(live[&key].clone());
        if let Some(lines) = pending.get(&key) {
            saved.extend_from_slice(lines);
        }
    }
    let updated = encode(Value::Object(seen.into_iter().collect()));
    if updated != history {
        run(
            io,
            &[b"set-option", b"-t", session, SEEN, &updated],
            "cannot retain session history; config unchanged",
        )?;
    }
    Ok(saved)
}
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.parse::<f64>() != Ok(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

struct Window {
    name: Bytes,
    dir: Bytes,
    index: usize,
    position: usize,
    mains: usize,
    rec: Conversation,
    command: Bytes,
}

fn live_windows(
    io: &mut impl Backend,
    paths: &Paths<'_>,
    group: &[u8],
) -> Result<Vec<Window>, Error> {
    let sessions = run(
        io,
        &[
            b"list-sessions",
            b"-F",
            b"#{session_id}|#{session_name}|#{session_group}",
        ],
        "main-sequence diff: cannot read sessions",
    )?;
    let mut base = b"".as_slice();
    let mut member = base;
    for line in sessions.split(|&b| b == b'\n') {
        let mut fields = line.split(|&b| b == b'|');
        let id = fields.next().unwrap();
        if fields.next().unwrap_or_default() == group {
            base = id;
        }
        if fields.next().unwrap_or_default() == group && member.is_empty() {
            member = id;
        }
    }
    let session = fallback(base, member);
    if session.is_empty() {
        return Err(error(
            &[
                b"main-sequence diff: no live session group '".as_slice(),
                group,
                b"'",
            ]
            .concat(),
        ));
    }
    let mut live = vec![];
    let index = |p: &Pane| {
        std::str::from_utf8(&p["window_index"])
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .ok_or_else(|| error(b"main-sequence diff: invalid pane fields"))
    };
    for panes in windows(io, session, true)? {
        let (p, mains) = representative(&panes, true);
        live.push(Window {
            name: p["window_name"].clone(),
            dir: paths.canonical(&p["pane_current_path"]),
            index: index(p)?,
            position: index(&panes[0])?,
            mains,
            rec: if mains > 0 {
                conversation(io, p, true)
            } else {
                Conversation::default()
            },
            command: p[COMMAND].clone(),
        });
    }
    live.sort_by_key(|w| w.position);
    for (i, w) in live.iter_mut().enumerate() {
        w.position = i + 1;
    }
    Ok(live)
}

fn string(s: &[u8]) -> Value {
    Value::String(text(s))
}
fn number(n: usize) -> Value {
    Value::Number(n.to_string())
}
fn object<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::Object(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}
fn strings(items: &[Bytes]) -> Value {
    Value::Array(items.iter().map(|s| string(s)).collect())
}

struct Difference<'a> {
    name: &'a [u8],
    directory: &'a [u8],
    config: Option<(usize, &'a Project)>,
    live: Option<&'a Window>,
    issues: Vec<Bytes>,
    notes: Vec<Bytes>,
    hint: Option<Bytes>,
}
impl Difference<'_> {
    fn json(&self) -> Value {
        let config = self.config.map_or(Value::Null, |(_, c)| {
            object([
                ("name", string(&c.name)),
                ("dir", string(&c.directory)),
                ("shell", number(c.shell as usize)),
                ("command", string(&c.command)),
                ("resume", string(&c.resume)),
            ])
        });
        let live = self.live.map_or(Value::Null, |w| {
            object([
                ("name", string(&w.name)),
                ("dir", string(&w.dir)),
                ("index", number(w.index)),
                ("position", number(w.position)),
                ("main_count", number(w.mains)),
                ("resume", string(&w.rec.id)),
                ("turns", string(&w.rec.turns)),
                ("record", number(w.rec.record as usize)),
                ("command", string(&w.command)),
            ])
        });
        object([
            ("name", string(self.name)),
            ("directory", string(self.directory)),
            (
                "config_position",
                self.config.map_or(Value::Null, |(i, _)| number(i)),
            ),
            ("index", self.live.map_or(Value::Null, |w| number(w.index))),
            ("live", live),
            ("config", config),
            ("match", Value::Bool(self.issues.is_empty())),
            ("issues", strings(&self.issues)),
            ("notes", strings(&self.notes)),
            (
                "hint",
                self.hint.as_ref().map_or(Value::Null, |h| string(h)),
            ),
        ])
    }
}
fn mismatch(field: &[u8], config: &[u8], live: &[u8]) -> Bytes {
    [field, b": config ", config, b", live ", live].concat()
}
fn compare<'a>(
    c: &'a Project,
    position: usize,
    live: Option<&'a Window>,
    home: &[u8],
) -> Difference<'a> {
    let mut d = Difference {
        name: &c.name,
        directory: &c.directory,
        config: Some((position, c)),
        live,
        issues: vec![],
        notes: vec![],
        hint: None,
    };
    let Some(w) = live else {
        d.issues.push(b"missing live window".to_vec());
        return d;
    };
    if position != w.position {
        d.issues
            .push(format!("order: config {position}, live {}", w.position).into_bytes());
    }
    if c.name != w.name {
        d.issues.push(mismatch(b"name", &c.name, &w.name));
    }
    if c.directory != w.dir {
        d.issues.push(mismatch(
            b"directory",
            &short(&c.directory, home),
            &short(&w.dir, home),
        ));
    }
    if c.shell {
        d.notes.push(if c.command.is_empty() {
            b"shell".to_vec()
        } else {
            [b"command=".as_slice(), &c.command].concat()
        });
        if !c.resume.is_empty() {
            d.notes.push(b"resume ignored (plain window)".to_vec());
        }
        if w.mains > 0 {
            d.issues
                .push(b"role: config plain window, live main".to_vec());
        }
        if c.command != w.command {
            d.issues.push(mismatch(
                b"command",
                fallback(&c.command, b"none"),
                fallback(&w.command, b"unknown"),
            ));
        }
    } else {
        if w.mains == 0 {
            d.issues
                .push(b"role=main missing (shell/command window)".to_vec());
        }
        if w.mains > 1 {
            d.issues.push(b"multiple live main agents".to_vec());
        }
        let id = &w.rec.id;
        if id.is_empty() || c.resume != *id {
            let unknown: &[u8] = if w.mains == 0 {
                b"unknown (no main)"
            } else if !w.rec.record {
                b"unknown (no record)"
            } else if w.rec.turns == b"0" {
                b"unknown (no turn yet)"
            } else {
                b"unknown (record has no id)"
            };
            d.issues.push(mismatch(
                b"resume",
                fallback(&c.resume, b"none"),
                fallback(id, unknown),
            ));
            if !id.is_empty() {
                d.hint = Some(
                    [
                        b"tmux-agents main-sequence set ".as_slice(),
                        &quote(&c.name),
                        b" resume=",
                        &quote(id),
                    ]
                    .concat(),
                );
            }
        } else {
            d.notes.push(b"resume ok".to_vec());
        }
    }
    d
}
fn differences<'a>(rows: &'a [Project], live: &'a [Window], home: &[u8]) -> Vec<Difference<'a>> {
    let mut remaining: Vec<_> = live.iter().collect();
    let mut results = vec![];
    for (i, c) in rows.iter().enumerate() {
        let found = remaining.iter().position(|w| w.name == c.name).or_else(|| {
            let mut same = remaining
                .iter()
                .enumerate()
                .filter(|(_, w)| w.dir == c.directory);
            let (idx, w) = same.next()?;
            (same.next().is_none() && !rows.iter().any(|r| r.name == w.name)).then_some(idx)
        });
        results.push(compare(
            c,
            i + 1,
            found.map(|idx| remaining.remove(idx)),
            home,
        ));
    }
    for w in remaining {
        results.push(Difference {
            name: &w.name,
            directory: &w.dir,
            config: None,
            live: Some(w),
            issues: vec![b"not in config".to_vec()],
            notes: vec![],
            hint: None,
        });
    }
    results.sort_by_key(|d| d.live.map_or(1_000_000_000_000u64, |w| w.index as u64));
    results
}

/// Return exit status and stdout. Inspection never writes options or config.
pub fn diff(
    io: &mut impl Backend,
    paths: &Paths<'_>,
    rows: &[Project],
    source: &[u8],
    group: &[u8],
    json_output: bool,
) -> Result<(u8, Bytes), Error> {
    let windows = live_windows(io, paths, group)?;
    let results = differences(rows, &windows, paths.home);
    let matches = results.iter().filter(|d| d.issues.is_empty()).count();
    let different = results.len() - matches;
    let mut out = vec![];
    if json_output {
        out = encode(object([
            ("session", string(group)),
            ("config", string(source)),
            (
                "rows",
                Value::Array(results.iter().map(Difference::json).collect()),
            ),
            ("match", number(matches)),
            ("differ", number(different)),
        ]));
        out.push(b'\n');
    } else {
        let dirs: Vec<_> = results
            .iter()
            .map(|d| short(d.directory, paths.home))
            .collect();
        let nw = results
            .iter()
            .map(|d| d.name.len())
            .max()
            .unwrap_or_default();
        let dw = dirs.iter().map(Vec::len).max().unwrap_or_default();
        for (d, dir) in results.into_iter().zip(dirs) {
            let mark = if d.issues.is_empty() { "✓" } else { "✗" };
            let index = d
                .live
                .map_or_else(|| "-".to_owned(), |w| w.index.to_string());
            out.extend(format!("{mark} {index:>3} ").as_bytes());
            for (field, width) in [(d.name, nw), (&dir, dw)] {
                out.extend_from_slice(field);
                out.resize(out.len() + width - field.len() + 2, b' ');
            }
            let mut messages = d.issues;
            messages.extend(d.notes);
            if let Some(h) = d.hint {
                messages.push([b"fix: ".as_slice(), &h].concat());
            }
            out.extend(messages.join(b"; ".as_slice()));
            out.push(b'\n');
        }
        out.extend(format!("{matches} match, {different} differ\n").as_bytes());
    }
    Ok((u8::from(different != 0), out))
}

#[cfg(test)]
mod tests {
    use super::super::projects::{parse_projects, split_lines};
    use super::*;
    const PATHS: Paths<'static> = Paths {
        home: b"/home",
        is_dir: &|_| false,
        realpath: &|p| p.to_vec(),
    };
    #[derive(Default)]
    struct Stub {
        panes: &'static [u8],
        history: Bytes,
        record: Option<Bytes>,
        writes: Vec<Vec<Bytes>>,
    }
    impl Backend for Stub {
        fn tmux(&mut self, args: &[&[u8]]) -> Result<Bytes, u8> {
            Ok(match args[0] {
                b"list-sessions" => b"$9|client|compare\n".to_vec(),
                b"list-panes" => {
                    assert_eq!(args[3], b"$9");
                    self.panes.to_vec()
                }
                b"show-option" => self.history.clone(),
                b"set-option" => {
                    self.writes.push(args.iter().map(|v| v.to_vec()).collect());
                    if args[3] == SEEN {
                        self.history = args[4].to_vec();
                    }
                    vec![]
                }
                _ => panic!(),
            })
        }
        fn record(&self, id: &str) -> Option<Bytes> {
            assert_eq!(id, "a0123456789ab");
            self.record.clone()
        }
    }
    fn projects(lines: &[Bytes]) -> Vec<Project> {
        parse_projects(lines, b"config", &PATHS, &mut vec![]).unwrap()
    }
    fn save(io: &mut Stub, input: &[u8]) -> Result<Bytes, Error> {
        let lines = split_lines(input);
        snapshot(io, &PATHS, &lines, &projects(&lines), b"$9").map(|lines| lines.concat())
    }
    #[test]
    fn malformed_snapshot_and_absent_group_fail_closed() {
        let mut io = Stub::default();
        assert_eq!(
            save(&mut io, b"").unwrap_err().stderr,
            b"empty live snapshot; config unchanged\n"
        );
        io.panes = b"a\tb\n";
        assert_eq!(
            save(&mut io, b"").unwrap_err().stderr,
            b"invalid live window fields (2, 610962); config unchanged\n"
        );
        assert_eq!(
            diff(&mut io, &PATHS, &[], b"cfg", b"absent", false)
                .unwrap_err()
                .stderr,
            b"main-sequence diff: no live session group 'absent'\n"
        );
        assert!(io.writes.is_empty());
    }

    #[test]
    fn session_history_preserves_unix_bytes_and_quoted_command() {
        let mut io = Stub {
            panes: b"@2\t1\tplain\t%2\t/t\xff\t\t\t$9\t%2\t1\techo hi\t\n",
            ..Stub::default()
        };
        let saved = save(&mut io, b"").unwrap();
        assert_eq!(saved, b"'/t\xff' name=plain 'command=echo hi'\n");
        assert_eq!(io.history, b"{\"/t\xff\\u0000plain\":\"@2\"}");
        io.writes.clear();
        assert_eq!(save(&mut io, &saved).unwrap(), saved);
        assert!(io.writes.is_empty());
    }

    #[test]
    fn main_only_selection_clear_rename_and_pending_after_swap() {
        let mut io=Stub{
            panes:b"@2\t0\tplain\t%2\t/tmp\t\t\t$9\t%2\t1\t\t\n@1\t1\trenamed\t%3\t/board\t\t\t\t\t\t\t\n@1\t1\trenamed\t%1\t/home\tmain\ta0123456789ab\t\t\t\t\told\n",
            history:br#"{"/home\u0000home":"@1","/closed\u0000closed":"@4"}"#.to_vec(),
            record:Some(b"id=new\nid=\n".to_vec()),..Stub::default()
        };
        assert_eq!(save(&mut io,b"# note\n~ name=home resume=old\n/future shell\n/closed shell\n/tmp name=plain shell # keep").unwrap(),b"# note\n/tmp name=plain shell # keep\n~ name=renamed role=main resume=new\n/future shell\n");
        assert_eq!(
            io.writes
                .iter()
                .map(|v| v[v.len() - 2].as_slice())
                .collect::<Vec<_>>(),
            [
                OWNER.as_bytes(),
                PANE.as_bytes(),
                RESUME.as_bytes(),
                SHELL.as_bytes(),
                SEEN
            ]
        );
    }
    #[test]
    fn adopted_returned_shell_keeps_conversation_and_unchanged_snapshot_is_noop() {
        let mut io=Stub{panes:b"@1\t0\tadopted\t%2\t/board\t\t\t$9\t%1\t0\t\tnew\n@1\t0\tadopted\t%1\t/home\t\t\t$9\t%1\t0\t\tnew\n",..Stub::default()};
        let saved = save(&mut io, b"").unwrap();
        assert_eq!(saved, b"~ name=adopted role=main resume=new\n");
        io.writes.clear();
        assert_eq!(save(&mut io, &saved).unwrap(), saved);
        assert!(io.writes.is_empty());
        io.history = b"[]".to_vec();
        assert_eq!(
            save(&mut io, &saved).unwrap_err().stderr,
            b"invalid session history; config unchanged\n"
        );
    }
    fn inspect(io: &mut Stub, config: &[u8], json: bool) -> (u8, String) {
        let (status, out) = diff(
            io,
            &PATHS,
            &projects(&split_lines(config)),
            b"cfg",
            b"compare",
            json,
        )
        .unwrap();
        assert!(io.writes.is_empty());
        (status, String::from_utf8(out).unwrap())
    }
    const MAIN: &[u8] = b"@1\t0\thome\t%1\t/home\tmain\ta0123456789ab\t\t\t0\n";
    #[test]
    fn read_only_group_fallback_sparse_indices_plain_windows_and_json() {
        let mut io=Stub{panes:b"@3\t10\tcommand\t%3\t/tmp\t\t\t\techo hello\t0\n@2\t8\tplain\t%2\t/tmp\t\t\t\t\t0\n@1\t0\thome\t%1\t/home\tmain\ta0123456789ab\t\t\t0\n",record:Some(b"id=new".to_vec()),..Stub::default()};
        let config=b"~ name=home resume=new\n/tmp name=plain shell\n/tmp name=command 'command=echo hello'\n";
        assert_eq!(inspect(&mut io,config,false),(0,"✓   0 home     ~     resume ok\n✓   8 plain    /tmp  shell\n✓  10 command  /tmp  command=echo hello\n3 match, 0 differ\n".into()));
        let (_, out) = inspect(&mut io, config, true);
        assert!(out.starts_with(r#"{"config":"cfg","differ":0,"match":3,"rows":["#));
        assert!(out.contains(
            r#""index":0,"main_count":1,"name":"home","position":1,"record":1,"resume":"new""#
        ));
        assert!(json::parse(&out).is_some());
    }
    #[test]
    fn no_first_turn_missing_record_changed_id_and_rename() {
        let mut io = Stub {
            panes: MAIN,
            ..Stub::default()
        };
        for (data, expected) in [
            (None, "unknown (no record)"),
            (Some("turns=0"), "unknown (no turn yet)"),
            (Some("turns=1"), "unknown (record has no id)"),
            (
                Some("id=abc"),
                "fix: tmux-agents main-sequence set old resume=abc",
            ),
        ] {
            io.record = data.map(|s| s.as_bytes().to_vec());
            let (code, out) = inspect(&mut io, b"~ name=old role=main", false);
            assert_eq!(code, 1);
            assert!(
                out.contains("name: config old, live home") && out.contains(expected),
                "{out}"
            );
        }
    }
    #[test]
    fn order_directory_missing_extra_dead_main_and_command_drift() {
        let mut io=Stub{panes:b"@1\t0\talpha\t%1\t/home\tmain\ta0123456789ab\t\t\t1\n@2\t1\textra\t%2\t/tmp\t\t\t\t\t0\n@3\t2\tcommand\t%3\t/tmp\t\t\t\t\t0\n",..Stub::default()};
        let (code, out) = inspect(
            &mut io,
            b"/missing shell\n/alpha role=main\n/tmp name=command command=test",
            true,
        );
        assert_eq!(code, 1);
        for issue in [
            "order: config 2, live 1",
            "directory: config /alpha, live ~",
            "role=main missing (shell/command window)",
            "missing live window",
            "not in config",
            "command: config test, live unknown",
        ] {
            assert!(out.contains(issue), "{out}");
        }
    }
}
