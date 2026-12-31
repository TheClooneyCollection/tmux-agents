//! The production [`Claimer`]: the launcher's tmux calls and host library.
use super::super::host;
use super::super::shell::{argv, is_tty, tty, Ctx};
use super::{agent_id, display};
use std::ffi::{OsStr, OsString};
use ta_store::paths::Paths;
use ta_tmux::ports::{Claimer, Code};

pub struct Live<'a>(pub &'a Ctx);

fn os(s: &str) -> &OsStr {
    OsStr::new(s)
}

impl Claimer for Live<'_> {
    fn self_pane(&mut self) -> Code<String> {
        host::self_pane(self.0).map(|p| p.to_string_lossy().into_owned())
    }
    fn display(&self, pane: &str, format: &str, quiet: bool) -> Code<OsString> {
        display(self.0, os(pane), format, quiet)
    }
    fn option(&self, pane: &str, key: &str) -> OsString {
        self.0
            .tmux(&argv("show -pqv -t", &[os(pane), os(key)]), false)
            .1
    }
    fn agent_id(&self, pane: &str) -> OsString {
        agent_id(self.0, os(pane))
    }
    fn stdin_tty(&self) -> Option<OsString> {
        is_tty(0).then(tty)
    }
    fn var(&self, key: &str) -> Option<OsString> {
        self.0.var(key)
    }
    fn detect(&self, pane: &str) -> i32 {
        host::detect(os(pane))
    }
    fn owners(&self, id: &OsStr) -> Code<OsString> {
        let mut filter = OsString::from("#{==:#{@agent_id},");
        filter.push(id);
        filter.push("}");
        let args = argv("list-panes -a -F #{pane_id} -f", &[&filter]);
        self.0.must(&args, false)
    }
    fn has_record(&self, id: &OsStr) -> bool {
        Paths::from_env().sessions_dir().join(id).exists()
    }
    fn if_shell(&mut self, pane: &str, guard: &str, action: &OsStr) -> Code<()> {
        let args = argv("if-shell -F -t", &[os(pane), os(guard), action]);
        self.0.must(&args, false).map(drop)
    }
    fn migrate(&mut self) -> Code<()> {
        host::migrate()
    }
    fn claim_id(&mut self, pane: &str, id: &OsStr) -> bool {
        host::claim_id(os(pane), id)
    }
}
