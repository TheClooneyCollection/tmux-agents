//! What `build_agent_command` reads and writes, against the launcher state.
use super::shell::{argv, Ctx};
use std::{
    ffi::{OsStr, OsString},
    os::unix::fs::PermissionsExt,
    path::Path,
};
use ta_core::launch::LaunchHost;

pub struct Host<'a>(pub &'a Ctx);

impl LaunchHost for Host<'_> {
    fn env(&self, key: &str) -> Option<OsString> {
        self.0.var(key)
    }
    fn is_executable_file(&self, path: &Path) -> bool {
        path.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    fn sub_auto(&mut self) -> OsString {
        let body = "settings_get v TMUX_AGENTS_SUB_AUTO @tmux_agents_sub_auto on; printf %s \"$v\"";
        self.0.lib_line(body, &[]).unwrap_or_default()
    }
    fn pane_agent_id(&mut self, pane: &OsStr) -> Option<OsString> {
        let (ok, id) = self.0.tmux(
            &argv("display-message -p -t", &[pane, OsStr::new("#{@agent_id}")]),
            true,
        );
        ok.then_some(id)
    }
    fn record_set(&mut self, id: &str, key: &str, value: &str) -> bool {
        let args = [id, key, value].map(OsStr::new);
        self.0.lib(r#"record_set "$@""#, &args).is_ok()
    }
    fn read_file(&mut self, path: &Path) -> Option<Vec<u8>> {
        path.is_file().then(|| std::fs::read(path).ok()).flatten()
    }
    fn set_launch_hooks(&mut self, pane: &OsStr) -> bool {
        let args = argv(
            "set-option -p -t",
            &[pane, OsStr::new("@launch_hooks"), OsStr::new("1")],
        );
        self.0.tmux(&args, false).0
    }
}
