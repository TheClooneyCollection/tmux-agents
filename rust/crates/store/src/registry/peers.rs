//! Direct registrations: `wrapped`, `direct_target` and `wrapper_peers`.
use super::calls::private_umask;
use super::{
    clean, get, registrations, scalar, snapshot, string, Error, Map, Panes, Probe, Records, Result,
    Snap,
};
use crate::lock;
use std::path::Path;
use ta_core::json::Value;

fn text(value: &str) -> Value {
    Value::String(value.to_owned())
}

/// The live registrations, read under the registry lock.
fn registered(root: &Path) -> Result<Vec<Map>> {
    let _guard = lock::locked(&root.join(".lock"), true)?;
    registrations(root, &Records::new(), &Probe::system())
}

/// A direct wrapper on a socket is registered as `name`.
pub fn wrapped(root: &Path, name: &str) -> Result<bool> {
    for r in private_umask(|| registered(root))? {
        let address = get(&r, "address").ok_or(Error::Decline)?;
        let Value::String(address) = address else {
            return Err(Error::Decline);
        };
        if address.starts_with("unix:") && get(&r, "name").ok_or(Error::Decline)? == &text(name) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Some registration is named `target` or has its mailbox address.
pub fn direct_target(root: &Path, target: &str) -> Result<bool> {
    for r in private_umask(|| registered(root))? {
        let name = get(&r, "name").ok_or(Error::Decline)?;
        let address = get(&r, "address").ok_or(Error::Decline)?;
        if *name == text(target) || *address == text(&format!("mailbox:{target}")) {
            return Ok(true);
        }
    }
    Ok(false)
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
            Ok(items.iter().any(|i| i == aid))
        }
        (Value::String(s), Value::String(id)) => Ok(s.contains(id.as_str())),
        _ => Err(Error::Decline),
    }
}

/// The live pane records (only when `tmux` is set) and registrations, read
/// under the registry lock.
fn load(root: &Path, panes: &mut dyn Panes, tmux: bool) -> Result<(Records, Vec<Map>)> {
    let _guard = lock::locked(&root.join(".lock"), true)?;
    let records = match tmux {
        true => {
            let snap = Snap {
                held: true,
                ..Snap::default()
            };
            snapshot(root, panes, &snap)?.1
        }
        false => Records::new(),
    };
    let registered = registrations(root, &records, &Probe::system())?;
    Ok((records, registered))
}

/// Who asks for peers: a pane, or a direct wrapper by socket and name.
pub enum Asker<'a> {
    Pane(&'a str),
    Direct {
        sock: &'a str,
        name: Option<&'a str>,
        sender: &'a str,
    },
}

/// What [`wrapper_peers`] found.
pub enum Peers {
    /// The pane has no record.
    Unknown,
    /// No registration matches the direct wrapper.
    Invalid,
    /// The asker's record and its linked peers.
    Found(Map, Vec<Map>),
}

/// The direct wrapper's own registration.
fn direct(registered: &[Map], sock: &str, name: Option<&str>, sender: &str) -> Result<Option<Map>> {
    let address = text(&format!("unix:{sock}"));
    let name = name.map_or(Value::Null, text);
    for r in registered {
        let a = get(r, "address").ok_or(Error::Decline)?;
        if *a == address && *get(r, "name").ok_or(Error::Decline)? == name {
            let own = get(r, "name").ok_or(Error::Decline)?;
            let other = !sender.is_empty() && *own != text(sender);
            return Ok((!other).then(|| r.clone()));
        }
    }
    Ok(None)
}

/// The registrations linked to `asker` either way. A pane sees only
/// direct (`unix:`) peers.
pub fn wrapper_peers(root: &Path, panes: &mut dyn Panes, asker: &Asker) -> Result<Peers> {
    let tmux = std::env::var_os("TMUX").is_some_and(|v| !v.is_empty());
    let (records, registered) = private_umask(|| load(root, panes, tmux))?;
    let me = match asker {
        Asker::Pane(pane) => match records.into_iter().find(|(p, _)| p == pane) {
            Some((_, me)) => me,
            None => return Ok(Peers::Unknown),
        },
        Asker::Direct { sock, name, sender } => match direct(&registered, sock, *name, sender)? {
            Some(me) => me,
            None => return Ok(Peers::Invalid),
        },
    };
    let me_id = get(&me, "agent_id").ok_or(Error::Decline)?.clone();
    let mut found = Vec::new();
    for peer in registered {
        let unix = string(&peer, "address")?.starts_with("unix:");
        if matches!(asker, Asker::Pane(_)) && !unix {
            continue;
        }
        let peer_id = get(&peer, "agent_id").ok_or(Error::Decline)?;
        if linked(get(&peer, "peers"), &me_id)? || linked(get(&me, "peers"), peer_id)? {
            found.push(peer);
        }
    }
    Ok(Peers::Found(me, found))
}

/// One `wrapper_peers` output line: `[ID\t]NAME\tTARGET\tKIND\tSCHEME`.
pub fn peer_line(peer: &Map, ids: bool) -> Result<String> {
    let address = string(peer, "address")?;
    let mut fields = Vec::new();
    if ids {
        fields.push(scalar(get(peer, "agent_id").ok_or(Error::Decline)?)?);
    }
    fields.push(scalar(get(peer, "name").ok_or(Error::Decline)?)?);
    fields.push(address.strip_prefix("tmux:").unwrap_or("-").to_owned());
    fields.push(clean(string(peer, "kind")?));
    fields.push(address.split(':').next().unwrap_or("").to_owned());
    Ok(fields.join("\t"))
}
