//! The production [`Ask`] and [`Source`]: tmux, the registry, the identity
//! records and the shared identity lock, which later children see as held.

use super::route::Source;
use super::{direct_target, mission_show};
use crate::cmd::ask::deliver::host;
use crate::cmd::ask_parse::{read_message_file, read_message_stdin, stdin_has_data, InputError};
use crate::cmd::peers::Adapter;
use std::{
    env,
    ffi::{OsStr, OsString},
    fs::File,
    io::IsTerminal,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Stdio,
};
use ta_core::ids::valid_agent_id;
use ta_store::{identity, paths::Paths};
use ta_tmux::{
    cmd::Tmux,
    deliver as pane,
    panes::{Env, Error, Panes, Result},
    ports::{Ask, Environment},
};

pub(super) type P<'a> = Panes<'a, Adapter>;
const HOST: Adapter = Adapter("tmux-ask");

pub(super) fn panes<'a>(tmux: &'a Tmux, from: &str) -> P<'a> {
    Panes::new(tmux, HOST, Env::from_env("tmux-ask", from))
}

/// The panes view plus the identity lock, held until drop like bash's FD 9.
pub(super) struct Live<'a> {
    pub p: P<'a>,
    lock: Option<File>,
}
impl<'a> Live<'a> {
    pub(super) fn new(tmux: &'a Tmux, from: &str) -> Self {
        Self {
            p: panes(tmux, from),
            lock: None,
        }
    }
}

/// Host helpers print their own errors.
fn quiet<T, E>(r: std::result::Result<T, E>) -> Result<T> {
    r.map_err(|_| Error::Fail)
}

fn sessions() -> PathBuf {
    Paths::from_env().sessions_dir()
}

/// `mailbox_import "$(message_queue_dir)" "$(mailbox_root)" start_deliverer`.
pub(super) fn import() {
    let cfg = pane::settings();
    host::import(&cfg.queue, &cfg.root, "", "");
}

impl Ask for Live<'_> {
    fn require(&self) -> Result<()> {
        self.p.tmux.require_tmux().map_err(Error::Die)
    }
    fn identify(&mut self) -> Result<String> {
        self.p.self_pane("")
    }
    fn require_agent(&self, pane: &str) -> Result<()> {
        self.p.require_agent_pane(pane)
    }
    fn name(&self, pane: &str) -> String {
        self.p.pane_name(pane)
    }
    fn trusted(&self) -> bool {
        self.p.trusted_pane()
    }
    fn auto_name(&mut self, pane: &str) -> Result<String> {
        self.p.auto_name(pane, false)
    }
    fn find(&self, name: &str) -> String {
        self.p.find_pane(name)
    }
    fn resolve(&self, target: &str) -> Result<String> {
        self.p.resolve_pane(target)
    }
    fn resolve_peer(&mut self, pane: &str, target: &str) -> Result<String> {
        self.p.resolve_peer(pane, target)
    }
    fn closed(&self, pane: &str) -> String {
        self.p.closed_names(pane)
    }
    fn alive(&self, pane: &str) -> bool {
        self.p.pane_alive(pane)
    }
    fn target(&self, target: &str) -> String {
        let out = (self.p.tmux.command())
            .args(["display-message", "-p", "-t", target, "#{pane_id}"])
            .stderr(Stdio::null())
            .output();
        let out = out.ok().filter(|o| o.status.success());
        out.map(|o| super::shell::trim(&o.stdout))
            .unwrap_or_default()
    }
    fn by_id(&self, id: &str) -> Option<String> {
        find_pane_by_id(self.p.tmux, id)
    }
    fn get(&self, pane: &str, key: &str) -> Result<String> {
        quiet(get(&self.p, pane, key))
    }
    fn ensure_ids(&mut self) -> Result<()> {
        quiet(host::ensure_ids())
    }
    fn lock(&mut self, pane: &str, import_legacy: bool) -> Result<()> {
        quiet(host::ensure_id(pane))?;
        if import_legacy {
            import();
        }
        self.lock = Some(quiet(host::identity_lock())?);
        env::set_var("TMUX_ASK_IDENTITY_LOCKED", "1");
        Ok(())
    }
    fn snapshot(&mut self) -> Result<()> {
        let root = host::registry_root();
        self.p.snapshot = Some(quiet(host::core_text(&["ask".as_ref(), root.as_os_str()]))?);
        Ok(())
    }
    fn mission(&self, from: &str, id: &str) -> Option<String> {
        mission_show(from, id).ok()
    }
    fn direct_target(&self, name: &str) -> bool {
        direct_target(name)
    }
    fn record_ids(&self, name: &str) -> Vec<String> {
        identity::record_ids_by_name(&sessions(), name.as_bytes())
    }
    fn has_record(&self, id: &str) -> bool {
        sessions().join(id).is_file()
    }
    fn record(&self, id: &str, key: &str) -> String {
        let value = identity::record_get(&sessions(), id, key.as_bytes()).unwrap_or_default();
        String::from_utf8_lossy(&value).into_owned()
    }
}

/// `agent_get PANE KEY`: the ask snapshot first, then the registry.
pub(super) fn get(p: &P, pane: &str, key: &str) -> super::R<String> {
    let keys = [
        "@agent_id",
        "@agent",
        "@mission",
        "@last_requester",
        "@peers",
    ];
    let index = keys.iter().position(|k| *k == key);
    let snapshot = p.snapshot.as_deref().filter(|s| !s.is_empty());
    if let (Some(snapshot), Some(index)) = (snapshot, index) {
        for line in snapshot.split('\n') {
            let fields: Vec<&str> = line.splitn(6, '|').collect();
            if fields[0] == pane {
                return Ok(fields.get(index + 1).copied().unwrap_or_default().into());
            }
        }
    }
    host::agent_get(pane, key)
}

/// `find_pane_by_id`: `None` for an invalid ID, as its `return 1`.
fn find_pane_by_id(tmux: &Tmux, id: &str) -> Option<String> {
    if !valid_agent_id(id) {
        return None;
    }
    let out = tmux
        .run(&["list-panes", "-a", "-F", "#{pane_id} #{@agent_id}"])
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let found = text.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        let pane = words.next()?;
        (words.next() == Some(id)).then(|| pane.to_owned())
    });
    Some(found.unwrap_or_default())
}

/// The process environment and stdin.
pub(super) struct System;
impl Environment for System {
    fn var(&self, name: &str) -> Option<OsString> {
        env::var_os(name)
    }
}
impl Source for System {
    fn file(&self, path: &[u8]) -> std::result::Result<Vec<u8>, InputError> {
        read_message_file(Path::new(OsStr::from_bytes(path)))
    }
    fn piped(&self) -> bool {
        stdin_has_data()
    }
    fn tty(&self) -> bool {
        std::io::stdin().is_terminal()
    }
    fn stdin(&self, hint: &str) -> std::result::Result<Vec<u8>, InputError> {
        read_message_stdin(hint)
    }
}
