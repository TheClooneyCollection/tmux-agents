use super::arguments::messaging as cli;
use super::peers::Adapter;
use crate::units::Outcome;
use std::ffi::OsString;
use ta_tmux::{
    cmd::Tmux,
    panes::{Env, Error, Panes, Result},
};
const HOST: Adapter = Adapter("tmux-disconnect");
const USAGE: &str = "usage: tmux-disconnect [name] [--from PANE]

Unlinks this pane from name, or from every peer if no name is given.";

pub fn run(args: &[OsString]) -> Outcome {
    if args.iter().any(|a| a.to_str().is_none()) {
        return None;
    }
    let m = match cli::parse(cli::disconnect().override_help(USAGE), args) {
        Ok(m) => m,
        Err(code) => return Some(code),
    };
    let from = cli::last(&m, "from");
    let target = cli::last(&m, "TARGET");
    let tmux = Tmux::from_env_or_plain();
    let mut panes = Panes::new(&tmux, HOST, Env::from_env(HOST.0, from));
    HOST.finish(disconnect(&mut panes, target))
}
fn disconnect(p: &mut Panes<Adapter>, target: &str) -> Result<()> {
    p.tmux.require_tmux().map_err(Error::Die)?;
    crate::adapters::native::ensure_ids(p.tmux).map_err(|()| Error::Fail)?;
    let pane = p.self_pane("")?;
    let peers = if target.is_empty() {
        p.get_peers(&pane)
    } else {
        vec![p.resolve_peer(&pane, target)?]
    };
    if peers.is_empty() {
        println!("no connections");
        return Ok(());
    }
    for peer in peers {
        p.remove_peer(&pane, &peer)?;
        p.remove_peer(&peer, &pane)?;
        println!("disconnected {} -/- {}", p.label(&pane), p.label(&peer));
    }
    p.refresh_labels(true)
}
