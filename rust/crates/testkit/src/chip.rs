//! The status chip's part of the fake world: settings, the clock and the
//! `list-panes` rows.
use crate::World;
use std::collections::HashMap;
use ta_tmux::{
    panes::{Error, Result},
    ports::Chip,
};

pub struct ChipState {
    /// Settings by option name; unset ones answer their default.
    pub settings: HashMap<String, String>,
    pub now: u64,
    pub spin: String,
    /// `list-panes` rows, one per line; `None` fails the listing.
    pub rows: Option<String>,
}
pub type ChipWorld = World<ChipState>;

impl Default for ChipState {
    fn default() -> Self {
        Self {
            settings: HashMap::new(),
            now: 1000,
            spin: "SPIN".into(),
            rows: Some(String::new()),
        }
    }
}

impl ChipWorld {
    /// A chip world with these `list-panes` rows, `None` failing.
    pub fn chip(rows: Option<String>) -> Self {
        let x = ChipState {
            rows,
            ..ChipState::default()
        };
        World {
            viewer: vec!["/bin/tmux-agents".into()],
            x,
            ..World::default()
        }
    }
}

impl Chip for ChipWorld {
    fn setting(&mut self, _env: &str, option: &str, default: &str) -> String {
        let value = self.settings.get(option).cloned();
        value.unwrap_or_else(|| default.into())
    }
    fn now(&self) -> u64 {
        self.x.now
    }
    fn spin(&self) -> String {
        self.spin.clone()
    }
    fn panes(&mut self, _format: &str) -> Result<Vec<u8>> {
        let rows = self.rows.clone().ok_or(Error::Fail);
        rows.map(String::into_bytes)
    }
}
