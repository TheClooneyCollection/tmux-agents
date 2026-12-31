//! The production [`Mission`]: the calling pane, `$PWD`'s mission
//! directory, tmux settings and panes, `tmux-ask` and stdout.
use super::{dispatch, limit, mission_directory, now, registration, PENDING};
use std::collections::HashMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicI32;
use ta_core::mission::cli::{Args, Result};
use ta_tmux::{
    cmd::Tmux,
    panes::{self, Env, Panes},
    ports::Mission,
};

pub struct Live;

impl Mission for Live {
    fn caller(&mut self) -> panes::Result<String> {
        let host = crate::adapters::Native("tmux-agents-mission");
        let env = Env::from_env("tmux-agents-mission", "");
        // Without TMUX the pane is never trusted, so bash stops at the
        // first check before running tmux.
        let tmux = Tmux::from_env_or_plain();
        let mut p = Panes::new(&tmux, host, env);
        p.require_trusted_pane("")?;
        tmux.require_tmux().map_err(panes::Error::Die)?;
        let pane = p.self_pane("")?;
        let from = p.pane_name(&pane);
        if from.is_empty() {
            let text = "this pane has no name; pass --from ME";
            return Err(panes::Error::Die(text.into()));
        }
        Ok(from)
    }
    fn directory(&self) -> io::Result<PathBuf> {
        mission_directory(None)
    }
    fn now(&self) -> String {
        now().unwrap_or_default()
    }
    fn limit(&self) -> String {
        limit()
    }
    fn registration(&self) -> HashMap<String, String> {
        registration()
    }
    fn agent_id(&self) -> String {
        std::env::var("TMUX_AGENTS_ID").unwrap_or_default()
    }
    fn notify(&mut self, author: &str, mode: &str, peer: &str, text: &str) -> io::Result<bool> {
        let mut ask = crate::self_exe::self_exe("tmux-ask");
        ask.args(["--from", author, mode, peer, text]);
        let status = ask.env("TMUX_ASK_SKIP_AUTO_LOG", "1").status();
        status.map(|s| s.success())
    }
    fn text(&mut self, a: &Args) -> Result<String> {
        dispatch::text(a)
    }
    fn send(&mut self, dir: &Path, a: &Args, author: &str, body: &str) -> Result<()> {
        dispatch::send(dir, &PENDING, a, author, body)
    }
    fn out(&mut self, bytes: &[u8]) -> io::Result<()> {
        io::stdout().write_all(bytes)
    }
    fn pending(&self) -> &AtomicI32 {
        &PENDING
    }
}
