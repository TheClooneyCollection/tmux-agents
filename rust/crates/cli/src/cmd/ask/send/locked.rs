//! `--system-notice`: a notice from tmux-rename or tmux-agents, published
//! and delivered under the identity lock the caller holds.

use super::live::{get, import, panes};
use super::post::{self, Route};
use super::{die, pe, Req, R};
use std::process::ExitCode;
use ta_tmux::{cmd::Tmux, panes};

pub(super) fn notice(tmux: &Tmux, args: &[&str]) -> R<()> {
    import();
    let (target, text, sender) = match args {
        [target, text] | [target, text, ""] => (*target, *text, "tmux-rename"),
        [target, text, sender @ ("tmux-rename" | "tmux-agents")] => (*target, *text, *sender),
        [_, _, _] => return die("invalid system notice sender"),
        _ => return die("invalid system notice"),
    };
    pe(tmux.require_tmux().map_err(panes::Error::Die))?;
    let p = panes(tmux, "");
    let peer = pe(p.resolve_pane(target))?;
    let to_name = get(&p, target, "@agent")?;
    pe(p.require_agent_pane(&peer))?;
    let route = Route {
        to_id: get(&p, &peer, "@agent_id")?,
        peer,
        to_name,
        me: sender.into(),
        ..Route::default()
    };
    let req = Req {
        kind: "notice".into(),
        id: ta_core::ids::new_message_id().map_err(|_| ExitCode::FAILURE)?,
        msg: text.as_bytes().to_vec(),
        ..Req::default()
    };
    let file = post::publish(&req, &route)?;
    post::deliver(&route.peer, &file, "notice");
    Ok(())
}
