//! `tmux-ask`'s part of the fake world: closed peers, readable missions
//! and agents outside tmux.
use crate::World;
use std::collections::{BTreeMap, BTreeSet};
use ta_tmux::{panes::Result, ports::Ask};

#[derive(Default)]
pub struct AskState {
    /// Closed peer IDs per pane, as `closed_names`.
    pub closed: BTreeMap<String, String>,
    pub missions: BTreeMap<String, String>,
    pub direct: BTreeSet<String>,
}
pub type AskWorld = World<AskState>;

impl AskWorld {
    pub fn closed_record(&mut self, id: &str, name: &str, parent: &str) {
        let fields = [("name", name), ("closed", "1"), ("parent", parent)];
        let rec = fields.map(|(k, v)| (k.to_owned(), v.to_owned()));
        self.records.insert(id.into(), rec.into_iter().collect());
    }
}

impl Ask for AskWorld {
    fn auto_name(&mut self, pane: &str) -> Result<String> {
        self.log(format!("auto_name {pane}"));
        self.set(pane, "@agent", "auto");
        Ok("auto".into())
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
        let mut panes = self.panes.iter();
        let hit = panes.find(|(_, p)| p.options.get("@agent_id").is_some_and(|v| v == id));
        Some(hit.map(|(k, _)| k.clone()).unwrap_or_default())
    }
    fn get(&self, pane: &str, key: &str) -> Result<String> {
        Ok(ta_tmux::ports::Host::option(self, pane, key))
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
        let named = (self.records.iter()).filter(|(_, r)| r.get("name").is_some_and(|n| n == name));
        named.map(|(id, _)| id.clone()).collect()
    }
}
