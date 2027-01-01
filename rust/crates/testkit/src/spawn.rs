//! `tmux-spawn`'s part of the fake world: mission exit statuses.
use crate::World;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use ta_tmux::{
    panes::Result,
    ports::{Host, Spawner},
};

#[derive(Default)]
pub struct SpawnState {
    /// `mission show` statuses; unknown missions exit 1.
    pub missions: BTreeMap<String, u8>,
}
pub type SpawnWorld = World<SpawnState>;

impl SpawnWorld {
    pub fn depth(&mut self, id: &str, depth: &str) {
        self.field(id, "depth", depth);
    }
}

impl Spawner for SpawnWorld {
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
        self.log(format!("set_name {pane} {name}"));
        self.set(pane, "@agent", name);
        Ok(())
    }
    fn mission(&self, _: &str, id: &OsStr) -> u8 {
        let id = id.to_string_lossy();
        self.missions.get(id.as_ref()).copied().unwrap_or(1)
    }
}
