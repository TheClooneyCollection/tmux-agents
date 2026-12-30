use crate::protocol::{object, s};
use std::{
    env, fs,
    path::{Path, PathBuf},
};
use ta_core::{ids, json::Value as V};
use ta_store::{
    atomic, lock,
    paths::Paths,
    registry::{self as reg, get, put, Map, Panes, Probe, Records, Snap},
};

const REGISTER_HINT: &str =
    "for a separate MCP client, unset TMUX_AGENTS_NAME TMUX_PANE and restart before register";
pub type Result<T> = std::result::Result<T, ToolError>;
#[derive(Debug)]
pub struct ToolError(pub V);
impl ToolError {
    pub fn new(code: &str, message: &str, hint: &str) -> Self {
        Self(object(&[
            ("code", s(code)),
            ("message", s(message)),
            ("hint", s(hint)),
        ]))
    }
    pub fn invalid(message: &str) -> Self {
        Self::new(
            "invalid_arguments",
            message,
            "Check the tool input schema and project directory.",
        )
    }
    pub fn refused(message: &str) -> Self {
        Self::new(
            "refused",
            message,
            "Check the caller, target and command options.",
        )
    }
    pub fn disconnected(message: &str) -> Self {
        Self::new("not_connected", message, "Connect the agents first.")
    }
    pub fn busy(message: &str) -> Self {
        Self::new("busy", message, "Retry after the writer finishes.")
    }
}
pub fn field<'a>(record: &'a Map, key: &str) -> &'a str {
    match get(record, key) {
        Some(V::String(v)) => v,
        _ => "",
    }
}
pub fn unique<'a>(mut records: impl Iterator<Item = &'a Map>) -> Result<&'a Map> {
    let first = records.next();
    if let Some(r) = first {
        if records.next().is_none() {
            return Ok(r);
        }
    }
    Err(ToolError::new(
        if first.is_some() {
            "ambiguous_identity"
        } else {
            "not_found"
        },
        "missing or ambiguous live agent",
        "Check the live agent name.",
    ))
}
pub fn identity(record: &Map) -> V {
    V::Object(
        ["agent_id", "name", "address", "peers"]
            .into_iter()
            .map(|k| (k.into(), get(record, k).cloned().unwrap_or(V::Null)))
            .collect(),
    )
}

pub struct Server<P> {
    pub root: PathBuf,
    /// The test stub directory ([`ta_core::exe::stub_dir`] in production).
    pub stubs: Option<PathBuf>,
    pub pane: Option<String>,
    pub name: Option<String>,
    pub bound: Option<String>,
    pub cli_sender: String,
    pub panes: P,
    pub structured: bool,
    pub dispatch: bool,
}
impl<P: Panes> Server<P> {
    pub fn new(panes: P, cli_sender: String) -> Self {
        Self {
            root: Paths::from_env().state_root(),
            stubs: ta_core::exe::stub_dir(),
            pane: env::var("TMUX_PANE").ok(),
            name: env::var("TMUX_AGENTS_NAME").ok(),
            bound: None,
            cli_sender,
            panes,
            structured: true,
            dispatch: env::var("TMUX_AGENTS_MCP_DISPATCH").as_deref() == Ok("1"),
        }
    }

    pub fn snapshot(&mut self) -> Result<Records> {
        let check = self.pane.as_ref().filter(|_| self.cli_sender.is_empty());
        let mut records = vec![];
        let tmux = env::var("TMUX").unwrap_or_default();
        if !tmux.is_empty() && !tmux.starts_with(',') {
            let snap = Snap {
                held: true,
                ..Snap::default()
            };
            match reg::snapshot(&self.root.join("registry"), &mut self.panes, &snap) {
                Ok((_, rows)) => records = rows,
                Err(reg::Error::Io(_) | reg::Error::Tmux(_)) if check.is_some() => (),
                Err(e) => return Err(e.into()),
            }
        }
        if let Some(pane) = check {
            let current = records.iter().find(|(p, _)| p == pane).map(|(_, r)| r);
            let id = current.map_or("", |r| field(r, "agent_id"));
            if id.is_empty()
                || env::var("TMUX_AGENTS_ID").as_deref() != Ok(id)
                || self.bound.as_ref().is_some_and(|b| b != id)
            {
                return Err(ToolError::new(
                    "untrusted_pane",
                    "untrusted pane",
                    &format!(
                        "Check [mcp_servers.tmux-agents] in the active Codex config.toml or \
                         Claude ID forwarding, then relaunch with tmux-agents start claude|codex \
                         in a fresh pane; {REGISTER_HINT}"
                    ),
                ));
            }
            if current.is_none_or(|r| field(r, "name").is_empty()) {
                return Err(ToolError::new(
                    "unnamed_pane",
                    "This pane has no registered agent name.",
                    "Quit the wrapper and run tmux-agents start codex from the pane shell.",
                ));
            }
        }
        Ok(records)
    }

    fn matches(&self, r: &Map) -> bool {
        let name = field(r, "name");
        if name.is_empty()
            || self
                .bound
                .as_ref()
                .is_some_and(|b| b != field(r, "agent_id"))
            || self.name.as_ref().is_some_and(|n| n != name)
        {
            return false;
        }
        let addr = field(r, "address");
        if let Some(p) = &self.pane {
            return addr == format!("tmux:{p}");
        }
        self.name.is_none()
            || addr == format!("unix:{}", env::var("TMUX_AGENTS_SOCK").unwrap_or_default())
    }

    pub fn resolve(&mut self, live: &[Map], anonymous: bool) -> Result<Option<Map>> {
        if self.pane.is_none() && self.name.is_none() && self.bound.is_none() {
            return if anonymous {
                Ok(None)
            } else {
                Err(ToolError::new(
                    "register_first",
                    "register first",
                    "Call register with a free name.",
                ))
            };
        }
        let me = unique(live.iter().filter(|r| self.matches(r))).map_err(|_| {
            ToolError::new(
                "ambiguous_identity",
                &format!("missing or ambiguous live agent, {REGISTER_HINT}"),
                REGISTER_HINT,
            )
        })?;
        self.bound = Some(field(me, "agent_id").into());
        Ok(Some(me.clone()))
    }

    fn register(&mut self, dir: &Path, panes: &Records, name: &str) -> Result<V> {
        if self.bound.is_some() {
            return Err(ToolError::refused("already registered, use whoami"));
        }
        if self.pane.is_some() || self.name.is_some() {
            return Err(ToolError::refused(&format!(
                "identity already supplied, {REGISTER_HINT}"
            )));
        }
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._~-".contains(&b))
        {
            return Err(ToolError::invalid("invalid agent name"));
        }
        let live = reg::registrations(dir, panes, &Probe::system())?;
        if live.iter().any(|r| field(r, "name") == name) {
            return Err(ToolError::refused("name already live"));
        }
        let mut peers = vec![];
        for peer in env::var("TMUX_AGENTS_MCP_PEERS")
            .unwrap_or_default()
            .split_whitespace()
        {
            let r = unique(live.iter().filter(|r| field(r, "name") == peer)).map_err(|_| {
                ToolError::refused(&format!("missing or ambiguous configured peer: {peer}"))
            })?;
            peers.push(s(field(r, "agent_id")));
        }
        let id = match previous(dir, name)? {
            Some(id) => id,
            None => format!("a{}", ids::random_hex12()?),
        };
        let record = registration(&id, name, peers)?;
        atomic::replace(
            &dir.join(format!("{id}.json")),
            reg::dumps(&record).as_bytes(),
            None,
            None,
        )
        .map_err(reg::Error::from)?;
        self.bound = Some(id);
        Ok(identity(&record))
    }

    pub fn base_call(&mut self, method: &str, args: &Map) -> Result<V> {
        let dir = self.root.join("registry");
        let guard = lock::locked(&dir.join(".lock"), true)?;
        let panes = self.snapshot()?;
        if method == "register" {
            return self.register(&dir, &panes, field(args, "name"));
        }
        let live = reg::registrations(&dir, &panes, &Probe::system())?;
        let mut me = self.resolve(&live, false)?.unwrap();
        match method {
            "whoami" => Ok(identity(&me)),
            "inbox" => crate::mail::inbox(&self.root, &mut me, args),
            "send" => {
                let delivery =
                    crate::mail::send(&self.root, self.stubs.as_deref(), &mut me, &live, args)?;
                drop(guard);
                delivery.finish(field(args, "text"))
            }
            _ => Err(ToolError::invalid("invalid tool arguments")),
        }
    }
}

fn previous(dir: &Path, name: &str) -> Result<Option<String>> {
    let mut previous = None;
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let Some(stem) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".json"))
            .filter(|id| ids::valid_agent_id(id))
        else {
            continue;
        };
        let r = reg::read_record(&path)?;
        let addr = field(&r, "address");
        if (addr.starts_with("unix:") || addr == format!("mailbox:{stem}"))
            && field(&r, "name") == name
            && !get(&r, "alive").is_some_and(reg::truthy)
        {
            previous = Some(field(&r, "agent_id").into());
        }
    }
    Ok(previous)
}

fn registration(id: &str, name: &str, peers: Vec<V>) -> Result<Map> {
    let mut r = Map::new();
    for (key, value) in [
        ("agent_id", s(id)),
        ("address", s(&format!("mailbox:{id}"))),
        ("alive", V::Bool(true)),
        ("name", s(name)),
        ("peers", V::Array(peers)),
        ("pid", V::Number(std::process::id().to_string())),
        ("kind", s("mcp")),
        ("cwd", s(&env::current_dir()?.to_string_lossy())),
        ("session", s("")),
        ("role", s("")),
        ("mission", s("")),
        ("parent", s("")),
        ("member", s("")),
        ("state", s("idle")),
    ] {
        put(&mut r, key, value)
    }
    Ok(r)
}
