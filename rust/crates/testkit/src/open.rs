//! `tmux-agents open`'s part of the fake world: the clients.
use crate::World;
use ta_tmux::{panes::Result, ports::Opener};

#[derive(Default)]
pub struct OpenState {
    /// `list-clients` rows.
    pub clients: String,
}
pub type OpenWorld = World<OpenState>;

impl Opener for OpenWorld {
    fn clients(&self) -> Result<String> {
        Ok(self.clients.clone())
    }
}
