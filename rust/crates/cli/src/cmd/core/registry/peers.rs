//! `wrapped`, `direct-target` and `wrapper-peers`.
use super::{state_registry, tmux_set, Done, Live, Out};
use std::{env, ops::ControlFlow, path::PathBuf};
use ta_core::json::Value;
use ta_store::registry::{
    self as reg, clean, get, py_str, string, Error, Map, Probe, Records, Result, Snap,
};

/// `message_target`.
fn message_target(record: &Map, target: &str) -> Result<bool> {
    let name = get(record, "name").ok_or(Error::Decline)?;
    let address = get(record, "address").ok_or(Error::Decline)?;
    let address_match = *address == Value::String(format!("mailbox:{target}"));
    Ok(*name == Value::String(target.to_owned()) || address_match)
}

/// `wrapped` and `direct-target`: exit 0 when a live registration matches.
pub(super) fn wrapped(action: &str, args: &[String]) -> Result<Done> {
    let root = if args[0].is_empty() {
        state_registry()
    } else {
        PathBuf::from(&args[0])
    };
    let _guard = ta_store::lock::locked(&root.join(".lock"), true)?;
    for r in reg::registrations(&root, &Records::new(), &Probe::system())? {
        if action == "direct-target" && message_target(&r, &args[1])? {
            return Ok(Done::Exit(0));
        }
        if action == "wrapped" {
            let address = get(&r, "address").ok_or(Error::Decline)?;
            let unix = matches!(address, Value::String(a) if a.starts_with("unix:"));
            if !matches!(address, Value::String(_)) {
                return Err(Error::Decline);
            }
            if unix && get(&r, "name").ok_or(Error::Decline)? == &Value::String(args[1].clone()) {
                return Ok(Done::Exit(0));
            }
        }
    }
    Ok(Done::Exit(1))
}

/// `peer['peers']` membership: a list holds items, a string substrings.
fn linked(peers: Option<&Value>, aid: &Value) -> Result<bool> {
    match (peers.ok_or(Error::Decline)?, aid) {
        (Value::Array(items), _) => {
            if items
                .iter()
                .any(|i| matches!(i, Value::Array(_) | Value::Object(_)))
            {
                return Err(Error::Decline);
            }
            Ok(items.iter().any(|i| reg::py_eq(i, aid)))
        }
        (Value::String(s), Value::String(id)) => Ok(s.contains(id.as_str())),
        _ => Err(Error::Decline),
    }
}

/// The live pane records (only inside tmux) and registrations, read under
/// the registry lock.
fn load(live: &mut Live) -> Result<(Records, Vec<Map>)> {
    let root = state_registry();
    let _guard = ta_store::lock::locked(&root.join(".lock"), true)?;
    let panes = if tmux_set() {
        let snap = Snap {
            held: true,
            ..Snap::default()
        };
        reg::snapshot(&root, live, &snap)?.1
    } else {
        Records::new()
    };
    let registered = reg::registrations(&root, &panes, &Probe::system())?;
    Ok((panes, registered))
}

/// The direct wrapper's own registration from `TMUX_AGENTS_SOCK` and
/// `TMUX_AGENTS_NAME`, after printing its `you:` line.
fn direct_me(
    registered: &[Map],
    sender: &str,
    ids: &str,
    only_me: &str,
    out: &mut Out,
) -> Result<ControlFlow<Done, Map>> {
    let sock = env::var("TMUX_AGENTS_SOCK").map_err(|_| Error::Decline)?;
    let address = Value::String(format!("unix:{sock}"));
    let name = env::var_os("TMUX_AGENTS_NAME")
        .map(|n| n.into_string().map_err(|_| Error::Decline))
        .transpose()?;
    let name = name.map_or(Value::Null, Value::String);
    let mut found = None;
    for r in registered {
        let a = get(r, "address").ok_or(Error::Decline)?;
        if *a == address && *get(r, "name").ok_or(Error::Decline)? == name {
            found = Some(r.clone());
            break;
        }
    }
    let Some(me) = found else {
        return Ok(ControlFlow::Break(Done::Fail(
            "invalid wrapper identity".into(),
        )));
    };
    let own = get(&me, "name").ok_or(Error::Decline)?;
    if !sender.is_empty() && *own != Value::String(sender.to_owned()) {
        return Ok(ControlFlow::Break(Done::Fail(
            "invalid wrapper identity".into(),
        )));
    }
    let me_name = py_str(get(&me, "name").ok_or(Error::Decline)?)?;
    if only_me == "1" {
        out.line(&[&me_name], "");
        return Ok(ControlFlow::Break(Done::Exit(0)));
    }
    let mut you = format!("you: {me_name} (direct)");
    if ids == "1" {
        you.push_str(" ID ");
        you.push_str(&py_str(get(&me, "agent_id").ok_or(Error::Decline)?)?);
    }
    out.line(&[&you], "");
    Ok(ControlFlow::Continue(me))
}

/// `wrapper_peers(pane, sender, ids, only_me)`.
pub(super) fn wrapper_peers(args: &[String], live: &mut Live, out: &mut Out) -> Result<Done> {
    let (pane, sender, ids, only_me) = (&args[0], &args[1], &args[2], &args[3]);
    let (panes, registered) = load(live)?;
    let me = if !pane.is_empty() {
        match panes.iter().find(|(p, _)| p == pane) {
            Some((_, me)) => me.clone(),
            None => return Ok(Done::Exit(0)),
        }
    } else {
        match direct_me(&registered, sender, ids, only_me, out)? {
            ControlFlow::Continue(me) => me,
            ControlFlow::Break(done) => return Ok(done),
        }
    };
    let me_id = get(&me, "agent_id").ok_or(Error::Decline)?.clone();
    for peer in &registered {
        let address = string(peer, "address")?;
        if !pane.is_empty() && !address.starts_with("unix:") {
            continue;
        }
        let peer_id = get(peer, "agent_id").ok_or(Error::Decline)?;
        if !linked(get(peer, "peers"), &me_id)? && !linked(get(&me, "peers"), peer_id)? {
            continue;
        }
        let target = address.strip_prefix("tmux:").unwrap_or("-");
        let mut fields = Vec::new();
        if ids == "1" {
            fields.push(py_str(peer_id)?);
        }
        fields.push(py_str(get(peer, "name").ok_or(Error::Decline)?)?);
        fields.push(target.to_owned());
        fields.push(clean(string(peer, "kind")?));
        fields.push(address.split(':').next().unwrap().to_owned());
        out.line(&fields.iter().map(String::as_str).collect::<Vec<_>>(), "\t");
    }
    Ok(Done::Exit(0))
}
