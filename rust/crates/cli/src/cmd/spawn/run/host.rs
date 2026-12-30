//! What `build_agent_command` reads and writes from inside the new pane:
//! this process's environment, tmux and the `lib.sh` record helpers.

use super::super::create::shell::Shell;
use std::ffi::{OsStr, OsString};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use ta_core::launch::LaunchHost;
use ta_tmux::cmd::Tmux;

pub struct Host<'a> {
    pub tmux: &'a Tmux,
    pub sh: &'a Shell,
}

/// `$(...)`: the output without its trailing newlines.
pub fn trimmed(mut out: Vec<u8>) -> OsString {
    while out.last() == Some(&b'\n') {
        out.pop();
    }
    std::os::unix::ffi::OsStringExt::from_vec(out)
}

/// `pane_agent_id PANE`; `None` when tmux fails.
pub fn pane_agent_id(tmux: &Tmux, pane: &OsStr) -> Option<OsString> {
    let args = [
        OsStr::new("display-message"),
        OsStr::new("-p"),
        OsStr::new("-t"),
        pane,
        OsStr::new("#{@agent_id}"),
    ];
    let out = tmux.run(&args).ok()?;
    out.status.success().then(|| trimmed(out.stdout))
}

impl LaunchHost for Host<'_> {
    fn env(&self, key: &str) -> Option<OsString> {
        std::env::var_os(key)
    }
    fn is_executable_file(&self, path: &Path) -> bool {
        path.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    fn sub_auto(&mut self) -> OsString {
        let body = "settings_get v TMUX_AGENTS_SUB_AUTO @tmux_agents_sub_auto on; printf %s \"$v\"";
        let out = self.sh.raw(body, &[]).unwrap_or_default();
        std::os::unix::ffi::OsStringExt::from_vec(out)
    }
    fn pane_agent_id(&mut self, pane: &OsStr) -> Option<OsString> {
        pane_agent_id(self.tmux, pane)
    }
    fn record_set(&mut self, id: &str, key: &str, value: &str) -> bool {
        crate::adapters::record_set(id, key.as_bytes(), value.as_bytes()).is_ok()
    }
    fn read_file(&mut self, path: &Path) -> Option<Vec<u8>> {
        path.is_file().then(|| std::fs::read(path).ok()).flatten()
    }
    fn set_launch_hooks(&mut self, pane: &OsStr) -> bool {
        super::set_option(self.tmux, pane, "@launch_hooks", "1").is_ok()
    }
}
