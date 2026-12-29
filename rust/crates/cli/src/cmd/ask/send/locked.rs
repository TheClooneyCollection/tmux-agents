//! The sender and receiver under the shared identity lock: `bin/tmux-ask`
//! from `require_tmux` through `resolve_peer`.

use super::post::{self, Route};
use super::{capture, die, direct_target, mission_show, pe, send_direct, Req, R};
use crate::cmd::peers::Adapter;
use crate::fallback::bin_dir;
use std::{env, fs::File, fs::OpenOptions, path::Path, process::ExitCode};
use ta_core::ids::valid_agent_id;
use ta_core::names::is_target;
use ta_store::{identity, lock, paths, paths::Paths};
use ta_tmux::{
    cmd::Tmux,
    deliver::{self as pane, lib},
    panes::{self, Env, Panes},
};

pub(super) type P<'a> = Panes<'a, Adapter>;
const HOST: Adapter = Adapter("tmux-ask");
const NO_NAME: &str = "this pane has no name; run tmux-connect first, or pass --from <your name>";

pub(super) fn panes<'a>(tmux: &'a Tmux, from: &str) -> P<'a> {
    Panes::new(tmux, HOST, Env::from_env("tmux-ask", from))
}

pub(super) fn send(mut req: Req, tmux: &Tmux) -> R<ExitCode> {
    let mut p = panes(tmux, &req.from);
    pe(tmux.require_tmux().map_err(panes::Error::Die))?;
    let me = pe(p.self_pane(""))?;
    pe(p.require_agent_pane(&me))?;
    // Held until exit, like bash's FD 9.
    let _lock = match env::var("TMUX_ASK_IDENTITY_LOCKED").as_deref() {
        Ok("1") => None,
        _ => Some(prepare(&mut p, &me, &req.kind)?),
    };
    p.snapshot = Some(capture(&mut lib(&bin_dir(), "registry ask"))?);
    // Names may have changed while acquiring the lock.
    let pane = pe(p.self_pane(""))?;
    pe(p.require_agent_pane(&pane))?;
    if req.target.is_empty() {
        req.target = requester(&p, &pane)?;
    }
    // Check named shells before peer filtering hides stale connections.
    let named = p.find_pane(&req.target);
    if !named.is_empty() {
        pe(p.require_agent_pane(&named))?;
    }
    let me = get(&p, &pane, "@agent")?;
    let tmux_set = env::var_os("TMUX").is_some_and(|v| !v.is_empty());
    if named.is_empty()
        && !me.is_empty()
        && !is_target(&req.target)
        && tmux_set
        && direct_target(&req.target)
    {
        env::set_var("TMUX_PANE", &pane);
        return send_direct(&req, &me);
    }
    let me = match me.is_empty() {
        true => name(&mut p, &pane)?,
        false => me,
    };
    let mut route = Route {
        pane,
        me,
        ..Route::default()
    };
    sender(&mut req, &p, &mut route)?;
    match req.kind == "note" && named.is_empty() && !is_target(&req.target) {
        true => closed(&req, &p, &mut route)?,
        false => live(&req, &mut p, &mut route)?,
    }
    post::finish(req, &p, route)
}

/// A nameless reply goes to the latest delivered requester.
fn requester(p: &P, pane: &str) -> R<String> {
    let requester = get(p, pane, "@last_requester")?;
    if requester.is_empty() {
        die("no remembered requester; use --reply NAME")?
    }
    let target = find_pane_by_id(p.tmux, &requester).ok_or(ExitCode::FAILURE)?;
    if target.is_empty() {
        die("latest requester is unavailable; use --reply NAME")?
    }
    Ok(target)
}

/// Identity migration, the sender's name and ID, legacy imports and the
/// shared identity lock, which later children see as held.
fn prepare(p: &mut P, me: &str, kind: &str) -> R<File> {
    let bin = bin_dir();
    super::call(&mut lib(&bin, "ensure_agent_ids; migrate_turn_state"))?;
    if p.pane_name(me).is_empty() {
        if !p.trusted_pane() {
            die(NO_NAME)?
        }
        pe(p.auto_name(me, false))?;
    }
    super::call(lib(&bin, r#"ensure_agent_id "$1" >/dev/null"#).arg(me))?;
    if kind != "note" {
        import(&bin);
    }
    let path = paths::identity_lock();
    let file = OpenOptions::new().create(true).append(true).open(&path);
    let file = file.or_else(|e| die(format!("{}: {e}", path.display())))?;
    if let Err(e) = lock::identity_lock_fd(&file, &path, lock::Mode::Shared) {
        eprintln!("{e}");
        return Err(ExitCode::FAILURE);
    }
    env::set_var("TMUX_ASK_IDENTITY_LOCKED", "1");
    Ok(file)
}

/// `mailbox_import "$QUEUE_DIR" "$MAILBOX" start_deliverer`.
fn import(bin: &Path) {
    let script = r#"restart() { printf '%s\t%s\n' "$1" "$2"; }; mailbox_import "$(message_queue_dir)" "$(mailbox_root)" restart"#;
    for line in pane::text(&mut lib(bin, script)).lines() {
        if let Some((peer, path)) = line.split_once('\t') {
            if !pane::start(bin, peer, Path::new(path)) {
                eprintln!("notice retained at {path}");
            }
        }
    }
}

fn name(p: &mut P, pane: &str) -> R<String> {
    if !p.trusted_pane() {
        die(NO_NAME)?
    }
    p.auto_name(pane, false).or_else(|e| {
        let _ = pe::<()>(Err(e));
        die(format!("couldn't give pane {pane} a name"))
    })
}

/// The mission from membership, checked readable, and the sender's ID.
fn sender(req: &mut Req, p: &P, r: &mut Route) -> R<()> {
    let skip = env::var("TMUX_ASK_SKIP_AUTO_LOG").unwrap_or_else(|_| "0".into());
    if req.mission.is_empty() && skip != "1" {
        req.mission = get(p, &r.pane, "@mission")?;
        if !req.mission.is_empty() && mission_show(&r.me, &req.mission).is_err() {
            die(format!(
                "cannot read mission '{}'; message was not saved",
                req.mission
            ))?
        }
    }
    r.from_id = get(p, &r.pane, "@agent_id")?;
    Ok(())
}

/// A note to a closed agent, by name or agent ID.
fn closed(req: &Req, p: &P, r: &mut Route) -> R<()> {
    let t = &req.target;
    let dir = Paths::from_env().sessions_dir();
    let mut ids = identity::record_ids_by_name(&dir, t.as_bytes());
    if valid_agent_id(t) && dir.join(t).is_file() {
        ids = vec![t.clone()];
    }
    match ids.len() {
        0 => die(format!("no agent named '{t}'"))?,
        1 => {}
        _ => die(format!("ambiguous closed agent '{t}'; use its agent ID"))?,
    }
    let rec = |id: &str, key: &[u8]| {
        let value = identity::record_get(&dir, id, key).unwrap_or_default();
        String::from_utf8_lossy(&value).into_owned()
    };
    r.to_id = ids.remove(0);
    r.to_name = rec(&r.to_id, b"name");
    let live = find_pane_by_id(p.tmux, &r.to_id).unwrap_or_default();
    if !live.is_empty() || rec(&r.to_id, b"closed").is_empty() {
        die(format!("agent '{t}' has no live pane or closed record"))?
    }
    if r.to_id == r.from_id {
        die("that's you")?
    }
    let closed = format!(" {} ", p.closed_names(&r.pane));
    let authorized = closed.contains(&format!(" {} ", r.to_id))
        || rec(&r.to_id, b"parent") == r.from_id
        || rec(&r.from_id, b"parent") == r.to_id;
    if !req.any && !authorized {
        die(format!(
            "'{t}' is not connected; use --any for an unrelated closed agent"
        ))?
    }
    Ok(())
}

/// A live receiver: any named pane with `--any`, else a connected peer.
fn live(req: &Req, p: &mut P, r: &mut Route) -> R<()> {
    let t = &req.target;
    if req.any {
        r.peer = pe(p.resolve_pane(t))?;
        pe(p.require_agent_pane(&r.peer))?;
        if r.peer == r.pane {
            die("that's you")?
        }
        if get(p, &r.peer, "@agent")?.is_empty() {
            die(format!(
                "pane {} has no name, so it couldn't reply; name it with tmux-connect first",
                r.peer
            ))?
        }
    } else {
        if is_target(t) {
            let candidate = pe(p.resolve_pane(t))?;
            pe(p.require_agent_pane(&candidate))?;
        }
        r.peer = pe(p.resolve_peer(&r.pane, t))?;
    }
    r.to_id = get(p, &r.peer, "@agent_id")?;
    r.to_name = get(p, &r.peer, "@agent")?;
    Ok(())
}

/// `agent_get PANE KEY`: the ask snapshot first, then the registry.
pub(super) fn get(p: &P, pane: &str, key: &str) -> R<String> {
    let keys = [
        "@agent_id",
        "@agent",
        "@mission",
        "@last_requester",
        "@peers",
    ];
    let index = keys.iter().position(|k| *k == key);
    let snapshot = p.snapshot.as_deref().filter(|s| !s.is_empty());
    if let (Some(snapshot), Some(index)) = (snapshot, index) {
        for line in snapshot.split('\n') {
            let fields: Vec<&str> = line.splitn(6, '|').collect();
            if fields[0] == pane {
                return Ok(fields.get(index + 1).copied().unwrap_or_default().into());
            }
        }
    }
    capture(lib(&bin_dir(), r#"agent_get "$@""#).args([pane, key]))
}

/// `find_pane_by_id`: `None` for an invalid ID, as its `return 1`.
fn find_pane_by_id(tmux: &Tmux, id: &str) -> Option<String> {
    if !valid_agent_id(id) {
        return None;
    }
    let out = tmux
        .run(&["list-panes", "-a", "-F", "#{pane_id} #{@agent_id}"])
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let found = text.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        let pane = words.next()?;
        (words.next() == Some(id)).then(|| pane.to_owned())
    });
    Some(found.unwrap_or_default())
}

pub(super) fn notice(tmux: &Tmux, args: &[&str]) -> R<()> {
    import(&bin_dir());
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
