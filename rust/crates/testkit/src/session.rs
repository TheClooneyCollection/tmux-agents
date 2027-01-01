use std::{cell::RefCell, collections::BTreeMap};
use ta_tmux::{
    panes::{Error, Result},
    ports::{Output, Tmux},
};
#[derive(Default)]
pub struct Pane {
    pub name: String,
    pub id: String,
    pub command: String,
    pub location: String,
    pub shell: bool,
    pub parent: String,
}
#[derive(Default)]
pub struct Session {
    pub caller: String,
    pub trusted: bool,
    pub panes: BTreeMap<String, Pane>,
    pub peers: Vec<String>,
    pub closed: BTreeMap<String, String>,
    pub wrapper: Option<String>,
    pub capture: Output,
    pub calls: RefCell<Vec<Vec<String>>>,
}
impl Session {
    pub fn add(&mut self, pane: &str, name: &str) -> &mut Pane {
        let item = self.panes.entry(pane.into()).or_default();
        item.name = name.into();
        item
    }
    fn record(&self, args: &[&str]) {
        self.calls
            .borrow_mut()
            .push(args.iter().map(|s| s.to_string()).collect())
    }
}
impl Tmux for Session {
    fn require(&self) -> Result<()> {
        self.record(&["list-sessions"]);
        Ok(())
    }
    fn refresh(&mut self) -> Result<()> {
        self.record(&["refresh"]);
        Ok(())
    }
    fn identify(&mut self, mode: &str) -> Result<String> {
        self.record(&["identify", mode]);
        Ok(self.caller.clone())
    }
    fn trusted(&self) -> bool {
        self.trusted
    }
    fn require_trusted(&self) -> Result<()> {
        self.trusted.then_some(()).ok_or(Error::Fail)
    }
    fn name(&self, p: &str) -> String {
        self.panes[p].name.clone()
    }
    fn auto_name(&mut self, p: &str) -> Result<String> {
        self.add(p, "auto");
        Ok("auto".into())
    }
    fn id(&self, p: &str) -> String {
        self.panes[p].id.clone()
    }
    fn command(&self, p: &str) -> String {
        self.panes[p].command.clone()
    }
    fn location(&self, p: &str) -> String {
        self.panes[p].location.clone()
    }
    fn peers(&mut self, _: &str) -> Vec<String> {
        self.peers.clone()
    }
    fn closed(&self, _: &str) -> String {
        self.closed.keys().cloned().collect::<Vec<_>>().join(" ")
    }
    fn name_by_id(&mut self, id: &str) -> String {
        self.closed[id].clone()
    }
    fn wrapper_peers(&self, pane: &str, sender: &str, ids: bool, only_me: bool) -> Result<String> {
        let flag = |b: bool| if b { "1" } else { "0" };
        self.record(&[pane, sender, flag(ids), flag(only_me)]);
        self.wrapper.clone().ok_or(Error::Fail)
    }
    fn wrapped(&self, _: &str) -> bool {
        self.wrapper.is_some()
    }
    fn find(&self, target: &str) -> Result<String> {
        if target.starts_with('%') {
            return self
                .panes
                .contains_key(target)
                .then(|| target.into())
                .ok_or(Error::Fail);
        }
        Ok(self
            .panes
            .iter()
            .find(|(_, p)| p.name == target)
            .map(|(k, _)| k.clone())
            .unwrap_or_default())
    }
    fn shell(&self, p: &str) -> bool {
        self.panes[p].shell
    }
    fn require_agent(&self, p: &str) -> Result<()> {
        (!self.shell(p)).then_some(()).ok_or(Error::Fail)
    }
    fn descendant(&self, child: &str, parent: &str) -> bool {
        self.panes[child].parent == parent
    }
    fn resolve_peer(&mut self, _: &str, target: &str) -> Result<String> {
        let found = self.find(target)?;
        self.peers
            .contains(&found)
            .then_some(found)
            .ok_or(Error::Fail)
    }
    fn capture(&self, args: &[&str]) -> Result<Output> {
        self.record(args);
        Ok(self.capture.clone())
    }
}
