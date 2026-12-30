//! Main sequence config operations. The CLI supplies ta-tmux and session storage.
use super::projects::{Bytes, Error};
use crate::{
    ids::valid_agent_id,
    json::{self, Style, Value},
};
use std::collections::HashMap;

mod compare;
mod diff;
mod snapshot;
pub use diff::diff;
pub use snapshot::snapshot;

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

/// The pane fields to list and the error message for a failed listing.
fn pane_fields(diff: bool) -> (Vec<&'static str>, &'static str) {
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
    (fields, message)
}
fn invalid_fields(line: &[u8], count: usize, diff: bool) -> Error {
    if diff {
        return error(b"main-sequence diff: invalid pane fields");
    }
    let hex: String = line.iter().map(|b| format!("{b:02x}")).collect();
    error(format!("invalid live window fields ({count}, {hex}); config unchanged").as_bytes())
}
fn windows(io: &mut impl Backend, session: &[u8], diff: bool) -> Result<Vec<Vec<Pane>>, Error> {
    let (fields, message) = pane_fields(diff);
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
    if output.is_empty() {
        return Ok(groups);
    }
    for line in output.split(|&b| b == b'\n') {
        let values: Vec<_> = line.split(|&b| b == b'\t').collect();
        if values.len() != fields.len() {
            return Err(invalid_fields(line, values.len(), diff));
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

#[cfg(test)]
mod tests {
    use super::super::projects::{parse_projects, split_lines, Paths, Project};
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
