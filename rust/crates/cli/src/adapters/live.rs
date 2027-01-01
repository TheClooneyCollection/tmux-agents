//! The one production [`Host`] and [`Console`]: the pane library over the
//! caller's tmux server, the identity records and the process's streams.
//! `X` is what a command keeps beside it, such as `tmux-ask`'s lock.

use super::Native;
use super::{sessions_dir, Real};
use std::io;
use ta_store::identity;
use ta_tmux::{
    cmd::Tmux,
    panes::{Env, Error, Panes, Result},
    ports::{Code, Console, Host},
};

pub(crate) struct Live<'a, X = ()> {
    pub p: Panes<'a, Native>,
    pub x: X,
}

impl<'a, X> Live<'a, X> {
    /// PROGRAM's view of the server, acting as `from` when it is set.
    pub(crate) fn new(tmux: &'a Tmux, program: &'static str, from: &str, x: X) -> Self {
        let env = Env::from_env(program, from);
        let p = Panes::new(tmux, Native(program), env);
        Self { p, x }
    }
}

/// An identity step's failure: its message, then its status.
fn failed(e: &io::Error) -> u8 {
    eprintln!("{e}");
    e.raw_os_error().map_or(255, |c| c as u8)
}

/// `$(tmux ARGS)`, tmux's stderr on ours.
pub(crate) fn query(t: &Tmux, args: &[&str]) -> Result<String> {
    let mut cmd = t.command();
    let out = cmd
        .args(args)
        .stderr(std::process::Stdio::inherit())
        .output();
    let out = out.map_err(|_| Error::Fail)?;
    if !out.status.success() {
        return Err(Error::Fail);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text.trim_end_matches('\n').into())
}

impl<X> Host for Live<'_, X> {
    fn require(&self) -> Result<()> {
        self.p.tmux.require_tmux().map_err(Error::Die)
    }
    fn trusted(&self) -> bool {
        self.p.trusted_pane()
    }
    fn require_trusted(&self) -> Result<()> {
        self.p.require_trusted_pane("")
    }
    fn identify(&mut self) -> Result<String> {
        self.p.self_pane("")
    }
    fn require_agent(&self, pane: &str) -> Result<()> {
        self.p.require_agent_pane(pane)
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
    fn name(&self, pane: &str) -> String {
        self.p.pane_name(pane)
    }
    fn agent_id(&self, pane: &str) -> String {
        self.p.pane_agent_id(pane)
    }
    fn option(&self, pane: &str, key: &str) -> String {
        ta_tmux::spawn::show(self.p.tmux, pane, key)
    }
    fn record(&self, id: &str, key: &str) -> Option<String> {
        let value = identity::record_get(&sessions_dir(), id, key.as_bytes())?;
        Some(String::from_utf8_lossy(&value).into_owned())
    }
    fn has_record(&self, id: &str) -> bool {
        sessions_dir().join(id).is_file()
    }
    fn ensure_ids(&mut self) -> Code<()> {
        let mut tmux = Real(self.p.tmux);
        identity::ensure_agent_ids(&mut tmux, &sessions_dir(), None).map_err(|e| failed(&e))
    }
    /// Each settled pane is `agent_set_state PANE STATE`, whose status the
    /// migration ignores.
    fn migrate(&mut self) -> Code<()> {
        let mut set_state = |pane: &[u8], state: &str| {
            let pane = String::from_utf8_lossy(pane);
            let _ = crate::turn_state::work(&pane, "state", state, "");
        };
        let mut tmux = Real(self.p.tmux);
        identity::migrate_turn_state(&mut tmux, &sessions_dir(), &mut set_state)
            .map_err(|e| failed(&e))
    }
    fn tmux(&mut self, args: &[&str]) -> Result<String> {
        query(self.p.tmux, args)
    }
    fn display(&self, pane: &str, format: &str) -> Result<String> {
        query(self.p.tmux, &["display-message", "-p", "-t", pane, format])
    }
    fn viewer(&self) -> Vec<String> {
        let argv = crate::self_exe::self_argv("tmux-agents");
        let words = argv.iter().map(|w| w.to_string_lossy().into_owned());
        words.collect()
    }
    fn prefix(&self) -> String {
        let mut settings = ta_tmux::options::settings(Some(self.p.tmux));
        let key = "@tmux_agents_session_prefix";
        let prefix = ta_tmux::options::get(&mut settings, "TMUX_AGENTS_PREFIX", key, "agents");
        prefix.to_string_lossy().into_owned()
    }
}

impl<X> Console for Live<'_, X> {
    fn out(&mut self, bytes: &[u8]) -> io::Result<()> {
        crate::out::write(bytes)
    }
    fn err(&mut self, text: &str) {
        eprint!("{text}");
    }
}
