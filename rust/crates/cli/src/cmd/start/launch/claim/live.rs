//! The production [`Claimer`] on the shared host: the launcher's tmux
//! calls and host library.
use super::super::host;
use super::super::shell::{argv, is_tty, tty, Ctx};
use super::display;
use std::ffi::{OsStr, OsString};
use ta_tmux::ports::{Claimer, Code};

pub type Live<'a> = crate::adapters::live::Live<'a, &'a Ctx>;

fn os(s: &str) -> &OsStr {
    OsStr::new(s)
}

impl Claimer for Live<'_> {
    fn self_pane(&mut self) -> Code<String> {
        host::self_pane(self.x).map(|p| p.to_string_lossy().into_owned())
    }
    fn must_display(&self, pane: &str, format: &str, quiet: bool) -> Code<OsString> {
        display(self.x, os(pane), format, quiet)
    }
    fn stdin_tty(&self) -> Option<OsString> {
        is_tty(0).then(tty)
    }
    fn var(&self, key: &str) -> Option<OsString> {
        self.x.var(key)
    }
    fn detect(&self, pane: &str) -> i32 {
        host::detect(os(pane))
    }
    fn owners(&self, id: &OsStr) -> Code<OsString> {
        let mut filter = OsString::from("#{==:#{@agent_id},");
        filter.push(id);
        filter.push("}");
        let args = argv("list-panes -a -F #{pane_id} -f", &[&filter]);
        self.x.must(&args, false)
    }
    fn if_shell(&mut self, pane: &str, guard: &str, action: &OsStr) -> Code<()> {
        let args = argv("if-shell -F -t", &[os(pane), os(guard), action]);
        self.x.must(&args, false).map(drop)
    }
    fn claim_id(&mut self, pane: &str, id: &OsStr) -> bool {
        host::claim_id(os(pane), id)
    }
}
