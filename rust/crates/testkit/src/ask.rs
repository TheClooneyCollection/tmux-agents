//! An in-memory `tmux-ask` world: panes with options, peers, identity
//! records, readable missions and agents outside tmux.
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};
use ta_tmux::{
    panes::{Error, Result},
    ports::Ask,
};

#[derive(Default)]
pub struct AskPane {
    /// `@agent`, `@agent_id`, `@mission`, `@last_requester` and the like.
    pub options: BTreeMap<String, String>,
    pub shell: bool,
    /// Panes this one is connected to.
    pub peers: Vec<String>,
}

#[derive(Default)]
pub struct AskWorld {
    pub caller: String,
    pub trusted: bool,
    pub panes: BTreeMap<String, AskPane>,
    /// Closed peer IDs per pane, as `closed_names`.
    pub closed: BTreeMap<String, String>,
    pub records: BTreeMap<String, BTreeMap<String, String>>,
    pub missions: BTreeMap<String, String>,
    pub direct: BTreeSet<String>,
    pub calls: RefCell<Vec<String>>,
}

impl AskWorld {
    /// A connected agent pane with a name and ID.
    pub fn agent(&mut self, pane: &str, name: &str, id: &str) -> &mut AskPane {
        let item = self.panes.entry(pane.into()).or_default();
        item.options.insert("@agent".into(), name.into());
        item.options.insert("@agent_id".into(), id.into());
        item
    }
    pub fn set(&mut self, pane: &str, key: &str, value: &str) {
        let item = self.panes.entry(pane.into()).or_default();
        item.options.insert(key.into(), value.into());
    }
    pub fn connect(&mut self, a: &str, b: &str) {
        self.panes.entry(a.into()).or_default().peers.push(b.into());
        self.panes.entry(b.into()).or_default().peers.push(a.into());
    }
    pub fn closed_record(&mut self, id: &str, name: &str, parent: &str) {
        let fields = [("name", name), ("closed", "1"), ("parent", parent)];
        let rec = fields.map(|(k, v)| (k.to_owned(), v.to_owned()));
        self.records.insert(id.into(), rec.into_iter().collect());
    }
    fn log(&self, call: impl Into<String>) {
        self.calls.borrow_mut().push(call.into());
    }
    fn option(&self, pane: &str, key: &str) -> String {
        let item = self.panes.get(pane);
        item.and_then(|p| p.options.get(key))
            .cloned()
            .unwrap_or_default()
    }
    fn die<T>(message: String) -> Result<T> {
        Err(Error::Die(message))
    }
}

impl Ask for AskWorld {
    fn require(&self) -> Result<()> {
        Ok(())
    }
    fn identify(&mut self) -> Result<String> {
        Ok(self.caller.clone())
    }
    fn require_agent(&self, pane: &str) -> Result<()> {
        match self.panes.get(pane).is_some_and(|p| p.shell) {
            true => Self::die(format!("{pane} is a shell pane")),
            false => Ok(()),
        }
    }
    fn name(&self, pane: &str) -> String {
        self.option(pane, "@agent")
    }
    fn trusted(&self) -> bool {
        self.trusted
    }
    fn auto_name(&mut self, pane: &str) -> Result<String> {
        self.log(format!("auto_name {pane}"));
        self.set(pane, "@agent", "auto");
        Ok("auto".into())
    }
    fn find(&self, name: &str) -> String {
        let hit = self
            .panes
            .iter()
            .find(|(_, p)| p.options.get("@agent").is_some_and(|n| n == name));
        hit.map(|(k, _)| k.clone()).unwrap_or_default()
    }
    fn resolve(&self, target: &str) -> Result<String> {
        match self.panes.contains_key(target) {
            true => Ok(target.into()),
            false => match self.find(target) {
                found if found.is_empty() => Self::die(format!("no agent named '{target}'")),
                found => Ok(found),
            },
        }
    }
    fn resolve_peer(&mut self, pane: &str, target: &str) -> Result<String> {
        let found = self.resolve(target)?;
        match self.panes[pane].peers.contains(&found) {
            true => Ok(found),
            false => Self::die(format!("'{target}' is not connected")),
        }
    }
    fn closed(&self, pane: &str) -> String {
        self.closed.get(pane).cloned().unwrap_or_default()
    }
    fn alive(&self, pane: &str) -> bool {
        self.panes.contains_key(pane)
    }
    fn target(&self, target: &str) -> String {
        match self.panes.contains_key(target) {
            true => target.into(),
            false => String::new(),
        }
    }
    fn by_id(&self, id: &str) -> Option<String> {
        if !ta_core::ids::valid_agent_id(id) {
            return None;
        }
        let hit = self
            .panes
            .iter()
            .find(|(_, p)| p.options.get("@agent_id").is_some_and(|v| v == id));
        Some(hit.map(|(k, _)| k.clone()).unwrap_or_default())
    }
    fn get(&self, pane: &str, key: &str) -> Result<String> {
        Ok(self.option(pane, key))
    }
    fn ensure_ids(&mut self) -> Result<()> {
        self.log("ensure_ids");
        Ok(())
    }
    fn lock(&mut self, pane: &str, import: bool) -> Result<()> {
        self.log(format!("lock {pane} import={import}"));
        Ok(())
    }
    fn snapshot(&mut self) -> Result<()> {
        self.log("snapshot");
        Ok(())
    }
    fn mission(&self, from: &str, id: &str) -> Option<String> {
        self.log(format!("mission {from} {id}"));
        self.missions.get(id).cloned()
    }
    fn direct_target(&self, name: &str) -> bool {
        self.direct.contains(name)
    }
    fn record_ids(&self, name: &str) -> Vec<String> {
        let named = self
            .records
            .iter()
            .filter(|(_, r)| r.get("name").is_some_and(|n| n == name));
        named.map(|(id, _)| id.clone()).collect()
    }
    fn has_record(&self, id: &str) -> bool {
        self.records.contains_key(id)
    }
    fn record(&self, id: &str, key: &str) -> String {
        let rec = self.records.get(id);
        rec.and_then(|r| r.get(key)).cloned().unwrap_or_default()
    }
}
