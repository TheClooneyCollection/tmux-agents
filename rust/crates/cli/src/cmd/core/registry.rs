//! Registry actions of `tmux_agents_core.py` `main`: `registry_cli` (`set`,
//! `unset`, `get`, `list`, `board`, `json`, `sweep`, `ask` and any other
//! action, which only reconciles), `names`, `wrapped`, `direct-target` and
//! `wrapper-peers`. Output is buffered so a decline reaches Python with
//! nothing printed.

use crate::units::Outcome;
use std::{
    env,
    ffi::OsString,
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
};
use ta_core::json::{self, Style, Value};
use ta_store::paths::Paths;
use ta_store::registry::{
    self as reg, clean, get, py_str, string, Error, Map, Panes, Probe, Records, Result, Row, Snap,
};
use ta_tmux::{cmd::Tmux, snapshot};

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

pub fn run(args: &[OsString]) -> Outcome {
    let args: Vec<String> = args
        .iter()
        .map(|a| a.to_str().map(str::to_owned))
        .collect::<Option<_>>()?;
    let (action, rest) = args.split_first()?;
    if !accepts(action, rest) {
        return None;
    }
    // SAFETY: umask has no preconditions; Python's main sets the same mask.
    unsafe { libc::umask(0o077) };
    let mut live = Live(Tmux::from_env().ok());
    let mut out = Out::default();
    let done = match action.as_str() {
        "names" => registry_cli(&state_registry(), action, &[], &mut live, &mut out),
        "wrapped" | "direct-target" => wrapped(action, rest),
        "wrapper-peers" => wrapper_peers(rest, &mut live, &mut out),
        _ => registry_cli(Path::new(&rest[0]), action, &rest[1..], &mut live, &mut out),
    };
    let done = match done {
        Ok(done) => done,
        Err(Error::Decline) => return None,
        Err(Error::Tmux(message)) => Done::Fail(message.trim_end_matches('\n').to_owned()),
        Err(Error::Io(error)) => Done::Fail(format!("tmux-agents: {error}")),
    };
    let mut stdout = std::io::stdout().lock();
    if stdout
        .write_all(&out.0)
        .and_then(|()| stdout.flush())
        .is_err()
    {
        return Some(ExitCode::from(1));
    }
    Some(match done {
        Done::Exit(code) => ExitCode::from(code),
        Done::Fail(message) => {
            eprintln!("{message}");
            ExitCode::from(1)
        }
    })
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
    if action == "names" {
        for (_, r) in &records {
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
    for row in &rows {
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

/// `message_target`.
fn message_target(record: &Map, target: &str) -> Result<bool> {
    let name = get(record, "name").ok_or(Error::Decline)?;
    let address = get(record, "address").ok_or(Error::Decline)?;
    let address_match = *address == Value::String(format!("mailbox:{target}"));
    Ok(*name == Value::String(target.to_owned()) || address_match)
}

/// `wrapped` and `direct-target`: exit 0 when a live registration matches.
fn wrapped(action: &str, args: &[String]) -> Result<Done> {
    let root = if args[0].is_empty() {
        state_registry()
    } else {
        PathBuf::from(&args[0])
    };
    let _guard = ta_store::lock::locked(&root.join(".lock"), true)?;
    for r in reg::registrations(&root, &Records::new(), &Probe::system())? {
        if action == "direct-target" && message_target(&r, &args[1])? {
            return Ok(Done::Exit(0));
        }
        if action == "wrapped" {
            let address = get(&r, "address").ok_or(Error::Decline)?;
            let unix = matches!(address, Value::String(a) if a.starts_with("unix:"));
            if !matches!(address, Value::String(_)) {
                return Err(Error::Decline);
            }
            if unix && get(&r, "name").ok_or(Error::Decline)? == &Value::String(args[1].clone()) {
                return Ok(Done::Exit(0));
            }
        }
    }
    Ok(Done::Exit(1))
}

/// `peer['peers']` membership: a list holds items, a string substrings.
fn linked(peers: Option<&Value>, aid: &Value) -> Result<bool> {
    match (peers.ok_or(Error::Decline)?, aid) {
        (Value::Array(items), _) => {
            if items
                .iter()
                .any(|i| matches!(i, Value::Array(_) | Value::Object(_)))
            {
                return Err(Error::Decline);
            }
            Ok(items.iter().any(|i| reg::py_eq(i, aid)))
        }
        (Value::String(s), Value::String(id)) => Ok(s.contains(id.as_str())),
        _ => Err(Error::Decline),
    }
}

/// `wrapper_peers(pane, sender, ids, only_me)`.
fn wrapper_peers(args: &[String], live: &mut Live, out: &mut Out) -> Result<Done> {
    let (pane, sender, ids, only_me) = (&args[0], &args[1], &args[2], &args[3]);
    let root = state_registry();
    let (panes, registered) = {
        let _guard = ta_store::lock::locked(&root.join(".lock"), true)?;
        let panes = if tmux_set() {
            let snap = Snap {
                held: true,
                ..Snap::default()
            };
            reg::snapshot(&root, live, &snap)?.1
        } else {
            Records::new()
        };
        let registered = reg::registrations(&root, &panes, &Probe::system())?;
        (panes, registered)
    };
    let me = if !pane.is_empty() {
        match panes.iter().find(|(p, _)| p == pane) {
            Some((_, me)) => me.clone(),
            None => return Ok(Done::Exit(0)),
        }
    } else {
        let sock = env::var("TMUX_AGENTS_SOCK").map_err(|_| Error::Decline)?;
        let address = Value::String(format!("unix:{sock}"));
        let name = env::var_os("TMUX_AGENTS_NAME")
            .map(|n| n.into_string().map_err(|_| Error::Decline))
            .transpose()?;
        let name = name.map_or(Value::Null, Value::String);
        let mut found = None;
        for r in &registered {
            let a = get(r, "address").ok_or(Error::Decline)?;
            if *a == address && *get(r, "name").ok_or(Error::Decline)? == name {
                found = Some(r.clone());
                break;
            }
        }
        let Some(me) = found else {
            return Ok(Done::Fail("invalid wrapper identity".into()));
        };
        let own = get(&me, "name").ok_or(Error::Decline)?;
        if !sender.is_empty() && *own != Value::String(sender.clone()) {
            return Ok(Done::Fail("invalid wrapper identity".into()));
        }
        let me_name = py_str(get(&me, "name").ok_or(Error::Decline)?)?;
        if only_me == "1" {
            out.line(&[&me_name], "");
            return Ok(Done::Exit(0));
        }
        let mut you = format!("you: {me_name} (direct)");
        if ids == "1" {
            you.push_str(" ID ");
            you.push_str(&py_str(get(&me, "agent_id").ok_or(Error::Decline)?)?);
        }
        out.line(&[&you], "");
        me
    };
    let me_id = get(&me, "agent_id").ok_or(Error::Decline)?.clone();
    for peer in &registered {
        let address = string(peer, "address")?;
        if !pane.is_empty() && !address.starts_with("unix:") {
            continue;
        }
        let peer_id = get(peer, "agent_id").ok_or(Error::Decline)?;
        if !linked(get(peer, "peers"), &me_id)? && !linked(get(&me, "peers"), peer_id)? {
            continue;
        }
        let target = address.strip_prefix("tmux:").unwrap_or("-");
        let mut fields = Vec::new();
        if ids == "1" {
            fields.push(py_str(peer_id)?);
        }
        fields.push(py_str(get(peer, "name").ok_or(Error::Decline)?)?);
        fields.push(target.to_owned());
        fields.push(clean(string(peer, "kind")?));
        fields.push(address.split(':').next().unwrap().to_owned());
        out.line(&fields.iter().map(String::as_str).collect::<Vec<_>>(), "\t");
    }
    Ok(Done::Exit(0))
}
