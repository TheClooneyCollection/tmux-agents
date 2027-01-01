//! `tmux-spawn --resume`'s part of the fake world: live panes by
//! `@agent_id` and the records by name.
use crate::World;
use ta_tmux::ports::{Closed, Host};

impl<X> Closed for World<X> {
    fn pane_by_id(&self, id: &str) -> String {
        let mut panes = self.panes.iter();
        let hit = panes.find(|(_, p)| p.options.get("@agent_id").is_some_and(|a| a == id));
        hit.map(|(pane, _)| pane.clone()).unwrap_or_default()
    }
    fn ids_by_name(&self, name: &str) -> Vec<String> {
        let ids = self.records.keys();
        let named = ids.filter(|id| self.record(id, "name").is_some_and(|n| n == name));
        named.cloned().collect()
    }
    fn ids(&self) -> Vec<String> {
        self.records.keys().cloned().collect()
    }
}
