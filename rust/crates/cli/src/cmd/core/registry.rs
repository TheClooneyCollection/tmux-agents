//! Registry actions of `tmux_agents_core.py` `main`: `registry_cli` (`set`,
//! `unset`, `get`, `list`, `board`, `json`, `sweep`, `ask` and any other
//! action, which only reconciles), `names`, `wrapped`, `direct-target` and
//! `wrapper-peers`. Output is buffered and handed back to the caller.

use std::{
    env,
    path::{Path, PathBuf},
};
use ta_core::json::{self, Style, Value};
use ta_store::paths::Paths;
use ta_store::registry::{
    self as reg, clean, get, py_str, string, Error, Map, Panes, Probe, Records, Result, Row, Snap,
};
use ta_tmux::{cmd::Tmux, snapshot};

mod peers;
use peers::{wrapped, wrapper_peers};

/// The pane side through `ta-tmux`, against the server in `TMUX`.
pub(crate) struct Live(pub(crate) Option<Tmux>);

impl Live {
    fn tmux(&self) -> Result<&Tmux> {
        // Python runs plain `tmux`; without TMUX that is the default server.
        self.0.as_ref().ok_or(Error::Decline)
    }
}

fn tmux_error(error: std::io::Error) -> Error {
    Error::Tmux(error.to_string())
}

impl Panes for Live {
    fn rows(&mut self, projection: &str, pane: &str) -> Result<Vec<Row>> {
        let rows = snapshot::pane_rows(self.tmux()?, projection, pane).map_err(tmux_error)?;
        rows.into_iter()
            .map(|row| {
                let mut live = Map::new();
                for (key, _) in reg::fields() {
                    let raw = row.live.get(key).cloned().unwrap_or_default();
                    let value = String::from_utf8(raw).map_err(|_| Error::Decline)?;
                    live.push((key.to_owned(), Value::String(value)));
                }
                let view = String::from_utf8(row.view).map_err(|_| Error::Decline)?;
                Ok(Row {
                    pane: row.id,
                    live,
                    view,
                })
            })
            .collect()
    }

    fn set(
        &mut self,
        target: &str,
        changes: &[String],
        unset: bool,
    ) -> Result<Vec<(String, String)>> {
        let changes: Vec<&str> = changes.iter().map(String::as_str).collect();
        let updated =
            snapshot::set_options(self.tmux()?, target, &changes, unset).map_err(tmux_error)?;
        Ok(updated
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect())
    }
}

fn tmux_set() -> bool {
    env::var_os("TMUX").is_some_and(|v| !v.is_empty())
}

fn state_registry() -> PathBuf {
    Paths::from_env().state_root().join("registry")
}

/// Lines Python would print, joined by `print`'s default separator.
#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
    fn line(&mut self, fields: &[&str], sep: &str) {
        self.0.extend(fields.join(sep).as_bytes());
        self.0.push(b'\n');
    }
}

enum Done {
    Exit(u8),
    /// `sys.exit(message)`.
    Fail(String),
}

/// One registry action in process: its stdout and exit status, `None` when
/// the arguments are not a valid call. Failure messages go to stderr.
pub(crate) fn exec(args: &[&str]) -> Option<(Vec<u8>, u8)> {
    let args: Vec<String> = args.iter().map(|&a| a.to_owned()).collect();
    let (action, rest) = args.split_first()?;
    if !accepts(action, rest) {
        return None;
    }
    let mut live = Live(Some(Tmux::from_env_or_plain()));
    let mut out = Out::default();
    let done = match action.as_str() {
        "names" => registry_cli(&state_registry(), action, &[], &mut live, &mut out),
        "wrapped" | "direct-target" => wrapped(action, rest),
        "wrapper-peers" => wrapper_peers(rest, &mut live, &mut out),
        _ => registry_cli(Path::new(&rest[0]), action, &rest[1..], &mut live, &mut out),
    };
    let code = match done {
        Ok(Done::Exit(code)) => code,
        Ok(Done::Fail(message)) => fail(&message),
        Err(Error::Decline) => return None,
        Err(Error::Tmux(message)) => fail(message.trim_end_matches('\n')),
        Err(Error::Io(error)) => fail(&format!("tmux-agents: {error}")),
    };
    Some((out.0, code))
}

fn fail(message: &str) -> u8 {
    eprintln!("{message}");
    1
}

/// Argument shapes Python handles without raising before any work.
fn accepts(action: &str, rest: &[String]) -> bool {
    match action {
        "names" => true,
        "wrapped" | "direct-target" => rest.len() >= 2,
        "wrapper-peers" => {
            rest.len() == 4 && (!rest[0].is_empty() || env::var_os("TMUX_AGENTS_SOCK").is_some())
        }
        "set" | "unset" => {
            rest.len() >= 2 && reg::valid_changes(&rest[1], &rest[2..], action == "unset")
        }
        "get" | "list" | "board" => rest.len() >= 2,
        _ => !rest.is_empty(),
    }
}

fn registry_cli(
    root: &Path,
    action: &str,
    args: &[String],
    live: &mut Live,
    out: &mut Out,
) -> Result<Done> {
    let probe = Probe::system();
    if action == "set" || action == "unset" {
        let snap = Snap {
            target: &args[0],
            changes: &args[1..],
            unset: action == "unset",
            ..Snap::default()
        };
        reg::snapshot(root, live, &snap)?;
        return Ok(Done::Exit(0));
    }
    let projection = if action == "list" || action == "board" {
        args[0].as_str()
    } else {
        ""
    };
    let (rows, records) = if action == "get" {
        let links = args[1..]
            .iter()
            .any(|k| ["@parent", "@peers", "parent", "peers"].contains(&k.as_str()));
        let snap = Snap {
            read: &args[0],
            links,
            ..Snap::default()
        };
        reg::snapshot(root, live, &snap)?
    } else if !projection.is_empty() {
        for view in reg::projected_rows(root, action, projection, live, &probe, tmux_set())? {
            out.line(&view.iter().map(String::as_str).collect::<Vec<_>>(), "\t");
        }
        return Ok(Done::Exit(0));
    } else {
        reg::registry_rows(root, action, projection, live, &probe, tmux_set())?
    };
    print_records(action, args, &rows, &records, out)
}

/// The output of `names`, `json`, `get`, `sweep` and `ask` from a snapshot.
fn print_records(
    action: &str,
    args: &[String],
    rows: &[Row],
    records: &Records,
    out: &mut Out,
) -> Result<Done> {
    if action == "names" {
        for (_, r) in records {
            let name = py_str(get(r, "name").ok_or(Error::Decline)?)?;
            let kind = py_str(get(r, "kind").ok_or(Error::Decline)?)?;
            out.line(&[&name, &kind, &clean(string(r, "cwd")?)], "\t");
        }
        return Ok(Done::Exit(0));
    }
    if action == "json" {
        let list = records.iter().map(|(_, r)| Value::Object(r.clone()));
        out.line(
            &[&json::dumps(&Value::Array(list.collect()), Style::Default)],
            "",
        );
    }
    for row in rows {
        if action == "get" && row.pane == args[0] {
            let mut fields = Vec::new();
            for key in &args[1..] {
                let value = get(&row.live, reg::key_of(key));
                fields.push(value.map_or(Ok(String::new()), py_str)?);
            }
            out.line(&fields.iter().map(String::as_str).collect::<Vec<_>>(), "\t");
            return Ok(Done::Exit(0));
        } else if action == "sweep" {
            out.line(&[&row.pane], "");
        } else if action == "ask" {
            let mut fields = vec![row.pane.as_str()];
            for key in ["agent_id", "name", "mission", "last_requester", "peers"] {
                fields.push(string(&row.live, key)?);
            }
            out.line(&fields, "|");
        }
    }
    Ok(Done::Exit(0))
}
