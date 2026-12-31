//! In-memory session records and live panes for `tmux-spawn --resume`.
use std::collections::BTreeMap;
use ta_tmux::ports::{Closed, Code};

#[derive(Default)]
pub struct ClosedWorld {
    /// Records by agent ID; a record without a map entry is unreadable.
    pub records: BTreeMap<String, BTreeMap<String, String>>,
    /// Live panes: pane id to `(@agent_id, @agent)`.
    pub panes: BTreeMap<String, (String, String)>,
    pub out: String,
    pub err: String,
}

impl ClosedWorld {
    /// A closed sub agent's record.
    pub fn record(&mut self, id: &str, fields: &[(&str, &str)]) {
        let map = fields.iter().map(|(k, v)| (k.to_string(), v.to_string()));
        self.records.insert(id.into(), map.collect());
    }
}

impl Closed for ClosedWorld {
    fn pane_by_id(&self, id: &str) -> String {
        let hit = self.panes.iter().find(|(_, (aid, _))| aid == id);
        hit.map(|(pane, _)| pane.clone()).unwrap_or_default()
    }
    fn label(&self, pane: &str) -> String {
        self.panes
            .get(pane)
            .map(|(_, name)| name.clone())
            .unwrap_or_default()
    }
    fn record(&self, id: &str, key: &str) -> Code<String> {
        let rec = self.records.get(id).ok_or(1u8)?;
        Ok(rec.get(key).cloned().unwrap_or_default())
    }
    fn has_record(&self, id: &str) -> bool {
        self.records.contains_key(id)
    }
    fn ids_by_name(&self, name: &str) -> Vec<String> {
        let named = |(_, r): &(&String, &BTreeMap<String, String>)| {
            r.get("name").is_some_and(|n| n == name)
        };
        self.records
            .iter()
            .filter(named)
            .map(|(id, _)| id.clone())
            .collect()
    }
    fn ids(&self) -> Vec<String> {
        self.records.keys().cloned().collect()
    }
    fn out(&mut self, text: &str) {
        self.out.push_str(text);
    }
    fn err(&mut self, text: &str) {
        self.err.push_str(text);
    }
}
