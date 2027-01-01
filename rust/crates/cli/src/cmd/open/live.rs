//! The production [`Opener`] on the shared host.
use crate::adapters::live::{query, Live};
use ta_tmux::{panes::Result, ports::Opener};

impl Opener for Live<'_> {
    fn clients(&self) -> Result<String> {
        let format = "#{client_name}\t#{session_id}\t#{client_activity}";
        query(self.p.tmux, &["list-clients", "-F", format])
    }
}
