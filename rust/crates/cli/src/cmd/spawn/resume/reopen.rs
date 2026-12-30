//! The reopened agent's record: arguments, profile, accounts, directory,
//! parent and its unique live name, saved before any pane exists.

use super::super::create::caller::{lift, panes, record, P};
use super::super::create::shell::Shell;
use super::super::create::{die, env_text, known, lossy, Fail};
use super::super::parse::{encode_agent_args, inherited_agent, Args, Legacy};
use super::pick::pane_by_id;
use std::env;
use std::ffi::{OsStr, OsString};
use std::path::Path;
use ta_core::codex_homes::profile_for_home;
use ta_core::ids::valid_agent_id;
use ta_core::launch::full_agent_kind;
use ta_core::names::unique_name;
use ta_tmux::cmd::Tmux;

/// The closed agent as it will be reopened.
pub struct Target {
    pub id: String,
    pub name: String,
    pub kind: OsString,
    pub sid: String,
    pub dir: String,
    pub depth: String,
    pub member: bool,
    /// The encoded agent arguments the child starts with.
    pub args: String,
    pub homes: OsString,
    /// The live parent pane, or empty.
    pub parent: String,
}

/// The record's facts and the explicit choices that replace them.
fn load(sh: &Shell, a: &Args, id: &str) -> Result<Target, Fail> {
    let get = |key| record(id, key);
    let mut t = Target {
        id: id.to_owned(),
        member: get("member")? == "1",
        args: match a.agent_args_given {
            true => encode_agent_args(&a.agent_args),
            false => get("cli_args")?,
        },
        name: get("name")?,
        kind: a.agent.clone(),
        sid: get("id")?,
        dir: String::new(),
        depth: String::new(),
        homes: sh.homes.clone(),
        parent: String::new(),
    };
    if t.kind.is_empty() {
        t.kind = get("kind")?.into();
    }
    let known = get("chain_launch_codex_homes_known")? == "1";
    if a.agent.is_empty() && (known || !get("chain_launch_revision")?.is_empty()) {
        t.homes = get("chain_launch_codex_homes")?.into();
    }
    if !t.kind.is_empty() {
        adapter(&t)?;
    }
    (t.dir, t.depth) = (get("dir")?, get("depth")?);
    if t.sid.is_empty() {
        return die(format!("can't reopen '{}': its session id was never recorded (Codex records it when its first turn ends)", t.name));
    }
    if !Path::new(&t.dir).is_dir() {
        return die(format!(
            "can't reopen '{}': its directory {} is gone",
            t.name, t.dir
        ));
    }
    Ok(t)
}

fn adapter(t: &Target) -> Result<(), Fail> {
    match full_agent_kind(&t.kind, &t.homes) {
        true => Ok(()),
        false => die(format!(
            "cannot resume '{}': no conversation adapter for '{}'",
            t.name,
            lossy(&t.kind)
        )),
    }
}

/// The recorded parent if it is live, else `--parent` or the caller,
/// except in place. An explicit caller is validated either way.
fn parent(p: &mut P, tmux: &Tmux, a: &Args, id: &str) -> Result<String, Fail> {
    if !a.from.is_empty() {
        let caller = lift(p.self_pane(""))?;
        lift(p.require_agent_pane(&caller))?;
    }
    let saved = record(id, "parent")?;
    let mut parent = match saved.is_empty() {
        true => String::new(),
        false => pane_by_id(tmux, &saved),
    };
    if parent.is_empty() && !a.here {
        if !a.parent.is_empty() {
            parent = p.find_pane(&lossy(&a.parent));
        } else if !a.from.is_empty() || !env_text("TMUX_PANE").is_empty() {
            parent = lift(p.self_pane(""))?;
        }
    }
    if !parent.is_empty() {
        lift(p.require_agent_pane(&parent))?;
    }
    Ok(parent)
}

/// `inherited_agent PARENT` for an old record without a kind.
fn inherited(p: &P, sh: &Shell, t: &Target) -> Result<OsString, Fail> {
    let pane = t.parent.as_str();
    let id = match pane.is_empty() {
        true => String::new(),
        false => p.pane_agent_id(pane),
    };
    let recorded = match valid_agent_id(&id) {
        true => record(&id, "kind")?,
        false => String::new(),
    };
    let profile = |home: &OsStr| profile_for_home(&t.homes, home).map(OsStr::to_owned);
    let command = || match pane.is_empty() {
        true => None,
        false => sh.call(r#"pane_command "$1""#, &[pane.as_ref()]).ok(),
    };
    let command = || command().map(OsString::from);
    let known = |agent: &OsStr| known(agent, &t.homes);
    inherited_agent(
        recorded.into(),
        |k: &str| env::var_os(k),
        profile,
        command,
        known,
    )
    .or_else(die)
}

const SET: &str = r#"id="$1"; shift
while [ "$#" -gt 0 ]; do record_set "$id" "$1" "$2"; shift 2; done"#;

/// `record_set ID KEY VALUE` for each pair, in order.
fn set(sh: &Shell, id: &str, rows: &[(&str, &OsStr)]) -> Result<(), Fail> {
    let mut args: Vec<&OsStr> = vec![id.as_ref()];
    for (key, value) in rows {
        args.extend([OsStr::new(key), value]);
    }
    sh.call(SET, &args).map(|_| ())
}

const ROOT: &str = r#"chain_profile_find_root "$1" || die 'could not resolve resumed owner chain root'
printf '%s\0%s' "$chain_profile_root" "$chain_profile_blob""#;

/// A resumed cross-chain delegate keeps its future role source separately
/// from its historical launch account: under the same owner root without
/// a profile, its legacy snapshot becomes the chain overrides again.
fn legacy(sh: &Shell, t: &Target) -> Result<(), Fail> {
    let root = record(&t.id, "chain_legacy_inherited")?;
    if root.is_empty() || t.parent.is_empty() {
        return Ok(());
    }
    let out = sh.raw(ROOT, &[t.parent.as_ref()])?;
    let mut fields = out.splitn(2, |&b| b == 0);
    let (found, blob) = (fields.next().unwrap_or_default(), fields.next());
    if found != root.as_bytes() || !blob.unwrap_or_default().is_empty() {
        return Ok(());
    }
    let snapshot = record(&root, "chain_legacy")?;
    if snapshot.is_empty() {
        return Ok(());
    }
    let legacy = Legacy::decode(snapshot.as_bytes()).or_else(die)?;
    for (key, value) in legacy.env() {
        env::set_var(key, value);
    }
    Ok(())
}

/// Reopen record `id`: settle its profile, name and arguments, then open it.
pub fn reopen(tmux: &Tmux, sh: &mut Shell, a: &Args, id: &str, sub_exit: &str) -> Result<(), Fail> {
    let mut t = load(sh, a, id)?;
    sh.homes = t.homes.clone();
    let mut p = panes(tmux, &lossy(&a.from));
    t.parent = parent(&mut p, tmux, a, id)?;
    if t.kind.is_empty() {
        t.kind = inherited(&p, sh, &t)?;
    }
    adapter(&t)?;
    let rows: [(&str, &OsStr); 3] = [
        ("kind", &t.kind),
        ("chain_launch_codex_homes", &t.homes),
        ("chain_launch_codex_homes_known", "1".as_ref()),
    ];
    set(sh, id, &rows)?;
    legacy(sh, &t)?;
    t.name = unique_name(&t.name, |n| !p.find_pane(n).is_empty());
    if a.agent_args_given {
        let rows: [(&str, &OsStr); 2] = [
            ("cli_args", t.args.as_ref()),
            ("cli_args_known", "1".as_ref()),
        ];
        set(sh, id, &rows)?;
    }
    super::launch::open(tmux, sh, &mut p, a, &t, sub_exit)
}
