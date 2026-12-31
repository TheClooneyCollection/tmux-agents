//! An in-memory `tmux-spawn` caller world: panes with options, peers,
//! identity records and mission exit statuses.
use std::collections::BTreeMap;
use std::ffi::OsStr;
use ta_tmux::{
    panes::{Error, Result},
    ports::Spawner,
};

#[derive(Default)]
pub struct SpawnPane {
    /// `@agent`, `@agent_id`, `@parent`, `@member` and the like.
    pub options: BTreeMap<String, String>,
    pub shell: bool,
    pub peers: Vec<String>,
    pub path: String,
}

#[derive(Default)]
pub struct SpawnWorld {
    pub caller: String,
    pub panes: BTreeMap<String, SpawnPane>,
    /// Identity records by agent ID.
    pub records: BTreeMap<String, BTreeMap<String, String>>,
    /// `mission show` statuses; unknown missions exit 1.
    pub missions: BTreeMap<String, u8>,
    pub calls: Vec<String>,
}

impl SpawnWorld {
    pub fn agent(&mut self, pane: &str, name: &str, id: &str) -> &mut SpawnPane {
        self.set(pane, "@agent", name);
        self.set(pane, "@agent_id", id);
        self.panes.get_mut(pane).unwrap()
    }
    pub fn set(&mut self, pane: &str, key: &str, value: &str) {
        let item = self.panes.entry(pane.into()).or_default();
        item.options.insert(key.into(), value.into());
    }
    pub fn connect(&mut self, a: &str, b: &str) {
        self.panes.entry(a.into()).or_default().peers.push(b.into());
        self.panes.entry(b.into()).or_default().peers.push(a.into());
    }
    pub fn depth(&mut self, id: &str, depth: &str) {
        let rec = self.records.entry(id.into()).or_default();
        rec.insert("depth".into(), depth.into());
    }
}

fn die<T>(text: String) -> Result<T> {
    Err(Error::Die(text))
}

impl Spawner for SpawnWorld {
    fn identify(&mut self) -> Result<String> {
        Ok(self.caller.clone())
    }
    fn require_agent(&self, pane: &str) -> Result<()> {
        match self.panes.get(pane).is_some_and(|p| p.shell) {
            true => die(format!("{pane} is a shell pane")),
            false => Ok(()),
        }
    }
    fn find(&self, name: &str) -> String {
        let hit = self
            .panes
            .iter()
            .find(|(_, p)| p.options.get("@agent").is_some_and(|n| n == name));
        hit.map(|(k, _)| k.clone()).unwrap_or_default()
    }
    fn resolve(&self, target: &str) -> Result<String> {
        if self.panes.contains_key(target) {
            return Ok(target.into());
        }
        match self.find(target) {
            found if found.is_empty() => die(format!("no pane named or targeted by '{target}'")),
            found => Ok(found),
        }
    }
    fn resolve_peer(&mut self, pane: &str, target: &str) -> Result<String> {
        let found = self.find(target);
        let found = if found.is_empty() {
            target.to_owned()
        } else {
            found
        };
        match self.panes[pane].peers.contains(&found) || found == pane {
            true => Ok(found),
            false => die(format!("'{target}' is not connected")),
        }
    }
    fn name(&self, pane: &str) -> String {
        self.option(pane, "@agent")
    }
    fn agent_id(&self, pane: &str) -> String {
        self.option(pane, "@agent_id")
    }
    fn option(&self, pane: &str, key: &str) -> String {
        let item = self.panes.get(pane);
        item.and_then(|p| p.options.get(key))
            .cloned()
            .unwrap_or_default()
    }
    fn record(&self, id: &str, key: &str) -> Result<String> {
        let rec = self.records.get(id).ok_or(Error::Fail)?;
        Ok(rec.get(key).cloned().unwrap_or_default())
    }
    fn name_kind(&mut self, _: &str) -> String {
        "claude".into()
    }
    fn path(&self, pane: &str) -> Option<String> {
        self.panes.get(pane).map(|p| p.path.clone())
    }
    fn names(&self) -> Vec<String> {
        self.panes.keys().map(|p| self.name(p)).collect()
    }
    fn set_name(&mut self, pane: &str, name: &str) -> Result<()> {
        self.calls.push(format!("set_name {pane} {name}"));
        self.set(pane, "@agent", name);
        Ok(())
    }
    fn mission(&self, me: &str, id: &OsStr) -> u8 {
        let id = id.to_string_lossy();
        let _ = me;
        self.missions.get(id.as_ref()).copied().unwrap_or(1)
    }
}
