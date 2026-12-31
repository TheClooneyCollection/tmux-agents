//! The production [`Opener`]: the pane library over tmux.
use super::query;
use crate::cmd::peers::Adapter;
use ta_tmux::{
    cmd::Tmux,
    panes::{Env, Error, Panes, Result},
    ports::Opener,
};

pub struct Live<'a> {
    t: &'a Tmux,
    p: Panes<'a, Adapter>,
}

impl<'a> Live<'a> {
    pub fn new(t: &'a Tmux, host: Adapter, from: &str) -> Self {
        let env = Env::from_env(host.0, from);
        let p = Panes::new(t, host, env);
        Self { t, p }
    }
}

impl Opener for Live<'_> {
    fn require_trusted(&self) -> Result<()> {
        self.p.require_trusted_pane("")
    }
    fn require(&self) -> Result<()> {
        self.t.require_tmux().map_err(Error::Die)
    }
    fn ensure_ids(&mut self) -> Result<()> {
        crate::cmd::peers::native::ensure_ids(self.t).map_err(|_| Error::Fail)
    }
    fn identify(&mut self) -> Result<String> {
        self.p.self_pane("")
    }
    fn find(&self, name: &str) -> String {
        self.p.find_pane(name)
    }
    fn require_agent(&self, pane: &str) -> Result<()> {
        self.p.require_agent_pane(pane)
    }
    fn display(&self, pane: &str, format: &str) -> Result<String> {
        query(self.t, &["display-message", "-p", "-t", pane, format])
    }
    fn clients(&self) -> Result<String> {
        let format = "#{client_name}\t#{session_id}\t#{client_activity}";
        query(self.t, &["list-clients", "-F", format])
    }
    fn prefix(&self) -> String {
        let mut settings = ta_tmux::options::settings(Some(self.t));
        let key = "@tmux_agents_session_prefix";
        let prefix = ta_tmux::options::get(&mut settings, "TMUX_AGENTS_PREFIX", key, "agents");
        prefix.to_string_lossy().into_owned()
    }
    fn viewer(&self) -> Vec<String> {
        let argv = crate::self_exe::self_argv("tmux-agents");
        argv.iter()
            .map(|w| w.to_string_lossy().into_owned())
            .collect()
    }
    fn tmux(&mut self, args: &[&str]) -> Result<()> {
        query(self.t, args).map(drop)
    }
    fn out(&mut self, text: &str) {
        println!("{text}");
    }
}
