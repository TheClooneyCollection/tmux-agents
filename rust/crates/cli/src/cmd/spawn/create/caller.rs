//! Who is spawning: the calling pane, the split target, the depth it
//! counts from, its own name and, with `--for`, the owner the new agent
//! belongs to. `bin/tmux-spawn` lines 655 to 724.

mod decide;
#[cfg(test)]
mod tests;

use super::super::parse::Args;
use super::{die, lossy, Fail};
use crate::cmd::peers::Adapter;
use decide::Stop;
use std::ffi::{OsStr, OsString};
use std::process::Stdio;
use ta_store::{identity::record_get, paths::Paths};
use ta_tmux::cmd::Tmux;
use ta_tmux::panes::{Env, Error, Host, Panes};
use ta_tmux::ports::Spawner;
use ta_tmux::spawn::{display, show};

pub type P<'a> = Panes<'a, Adapter>;

pub struct Caller {
    pub pane: String,
    pub split: String,
    pub depth: String,
    pub me: String,
    pub owner: String,
    pub owner_name: String,
    pub brief: OsString,
}

pub fn panes<'a>(tmux: &'a Tmux, from: &str) -> P<'a> {
    Panes::new(
        tmux,
        Adapter("tmux-spawn"),
        Env::from_env("tmux-spawn", from),
    )
}

pub fn lift<T>(result: ta_tmux::panes::Result<T>) -> Result<T, Fail> {
    match result {
        Ok(value) => Ok(value),
        Err(Error::Die(text)) => die(text),
        Err(Error::Fail) => Err(1),
    }
}

/// `record_get ID KEY` for a pane's own identity; an invalid id fails, as
/// `$(record_get ...)` does under `set -e`.
pub fn record(id: &str, key: &str) -> Result<String, Fail> {
    let dir = Paths::from_env().sessions_dir();
    let value = record_get(&dir, id, key.as_bytes()).ok_or(1u8)?;
    Ok(String::from_utf8_lossy(&value).into_owned())
}

/// The production [`Spawner`]: tmux, the registry and the mission CLI.
struct Live<'a, 'b>(&'b mut P<'a>);

impl Spawner for Live<'_, '_> {
    fn identify(&mut self) -> ta_tmux::panes::Result<String> {
        self.0.self_pane("")
    }
    fn require_agent(&self, pane: &str) -> ta_tmux::panes::Result<()> {
        self.0.require_agent_pane(pane)
    }
    fn find(&self, name: &str) -> String {
        self.0.find_pane(name)
    }
    fn resolve(&self, target: &str) -> ta_tmux::panes::Result<String> {
        self.0.resolve_pane(target)
    }
    fn resolve_peer(&mut self, pane: &str, target: &str) -> ta_tmux::panes::Result<String> {
        self.0.resolve_peer(pane, target)
    }
    fn name(&self, pane: &str) -> String {
        self.0.pane_name(pane)
    }
    fn agent_id(&self, pane: &str) -> String {
        self.0.pane_agent_id(pane)
    }
    fn option(&self, pane: &str, key: &str) -> String {
        show(self.0.tmux, pane, key)
    }
    fn record(&self, id: &str, key: &str) -> ta_tmux::panes::Result<String> {
        record(id, key).map_err(|_| Error::Fail)
    }
    fn name_kind(&mut self, pane: &str) -> String {
        self.0.host.name_kind(pane)
    }
    fn path(&self, pane: &str) -> Option<String> {
        display(self.0.tmux, pane, "#{pane_current_path}")
    }
    fn names(&self) -> Vec<String> {
        let out = self.0.tmux.run(&["list-panes", "-a", "-F", "#{@agent}"]);
        let out = out.map(|o| o.stdout).unwrap_or_default();
        let text = String::from_utf8_lossy(&out);
        text.lines().map(str::to_owned).collect()
    }
    fn set_name(&mut self, pane: &str, name: &str) -> ta_tmux::panes::Result<()> {
        self.0.set_name(pane, name)
    }
    /// `tmux-agents mission show --from ME ID >/dev/null`.
    fn mission(&self, me: &str, id: &OsStr) -> u8 {
        let mut cmd = crate::self_exe::self_exe("tmux-agents");
        cmd.args(["mission", "show", "--from", me]).arg(id);
        match cmd.stdout(Stdio::null()).status() {
            Ok(status) => status.code().map_or(1, |c| c as u8),
            Err(_) => 127,
        }
    }
}

/// Everything about the caller, in bash order; refusals are printed here.
pub fn resolve(tmux: &Tmux, a: &mut Args, max: &str) -> Result<Caller, Fail> {
    let mut p = panes(tmux, &lossy(&a.from));
    let env = crate::adapters::ports::ProcessEnv;
    match decide::resolve(&mut Live(&mut p), &env, a, max) {
        Ok(c) => Ok(c),
        Err(Stop::Die(text)) => die(text),
        Err(Stop::Code(code)) => Err(code),
    }
}
