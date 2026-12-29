//! Who is spawning: the calling pane, the split target, the depth it
//! counts from, its own name and, with `--for`, the owner the new agent
//! belongs to. `bin/tmux-spawn` lines 655 to 724.

use super::super::parse::{check_depth, with_preamble, Args};
use super::{die, env_text, lossy, Fail};
use crate::cmd::peers::Adapter;
use std::ffi::OsString;
use std::process::{Command, Stdio};
use ta_core::ids::valid_agent_id;
use ta_core::names::{is_target, suggest_name};
use ta_store::{identity::record_get, paths::Paths};
use ta_tmux::cmd::Tmux;
use ta_tmux::panes::{Env, Error, Host, Panes};
use ta_tmux::spawn::{display, show};

pub type P<'a> = Panes<'a, Adapter>;

pub struct Caller {
    pub pane: String,
    pub split: String,
    pub depth: String,
    pub me: String,
    pub owner: String,
    pub owner_name: String,
    pub brief: OsString,
}

pub fn panes<'a>(tmux: &'a Tmux, from: &str) -> P<'a> {
    Panes::new(
        tmux,
        Adapter("tmux-spawn"),
        Env::from_env("tmux-spawn", from),
    )
}

pub fn lift<T>(result: ta_tmux::panes::Result<T>) -> Result<T, Fail> {
    match result {
        Ok(value) => Ok(value),
        Err(Error::Die(text)) => die(text),
        Err(Error::Fail) => Err(1),
    }
}

/// `record_get ID KEY` for a pane's own identity; an invalid id fails, as
/// `$(record_get ...)` does under `set -e`.
pub fn record(id: &str, key: &str) -> Result<String, Fail> {
    let dir = Paths::from_env().sessions_dir();
    let value = record_get(&dir, id, key.as_bytes()).ok_or(1u8)?;
    Ok(String::from_utf8_lossy(&value).into_owned())
}

fn pane_id(text: &str) -> bool {
    let digits = text.strip_prefix('%').unwrap_or("");
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// The calling pane and the split target, both agent panes.
fn locate(p: &mut P, a: &Args) -> Result<(String, String), Fail> {
    let me = lift(p.self_pane(""))?;
    lift(p.require_agent_pane(&me))?;
    let target = lossy(&a.split_target);
    if target.is_empty() {
        return Ok((me, String::new()));
    }
    if !pane_id(&target) && p.find_pane(&target).is_empty() {
        return die(format!(
            "--split needs an existing agent name or pane id: '{target}'"
        ));
    }
    let split = lift(p.resolve_pane(&target))?;
    lift(p.require_agent_pane(&split))?;
    Ok((me, split))
}

/// Stale ids and pre-upgrade markers restrict depth; `--from` must not
/// switch a pinned caller to a shallower record.
fn depth(p: &P, tmux: &Tmux, me: &str) -> Result<String, Fail> {
    let pin = env_text("TMUX_AGENTS_PINNED") + &env_text("TMUX_AGENTS_ID");
    if !pin.is_empty() && me != env_text("TMUX_PANE") {
        return die("--from does not match the pinned pane");
    }
    let id = p.pane_agent_id(me);
    let mut depth = match valid_agent_id(&id) {
        true => record(&id, "depth")?,
        false => String::new(),
    };
    if depth.is_empty() && !show(tmux, me, "@parent").is_empty() && !pin.is_empty() {
        return die("cannot verify pinned sub agent depth");
    }
    if depth.is_empty() {
        depth = env_text("TMUX_AGENTS_DEPTH");
    }
    if depth.is_empty() {
        depth = "0".into();
    }
    Ok(depth)
}

/// The caller's name, giving an unnamed caller one so replies reach it.
fn own_name(p: &mut P, tmux: &Tmux, pane: &str) -> Result<String, Fail> {
    let me = p.pane_name(pane);
    if !me.is_empty() {
        return Ok(me);
    }
    let kind = p.host.name_kind(pane);
    let path = display(tmux, pane, "#{pane_current_path}").ok_or(1u8)?;
    let taken = p.query_names();
    let me = suggest_name(&kind, &path, &env_text("HOME"), &taken);
    lift(p.set_name(pane, &me))?;
    Ok(me)
}

/// `tmux-agents mission show --from ME ID >/dev/null`.
fn check_mission(bin: &std::path::Path, me: &str, mission: &OsString) -> Result<(), Fail> {
    let mut cmd = Command::new(bin.join("tmux-agents"));
    cmd.args(["mission", "show", "--from", me]).arg(mission);
    let status = cmd.stdout(Stdio::null()).status().map_err(|_| 127u8)?;
    match status.code() {
        Some(0) => Ok(()),
        code => Err(code.map_or(1, |c| c as u8)),
    }
}

/// Membership is for top-level callers only, whatever `--for` says.
fn check_member(tmux: &Tmux, pane: &str, me: &str) -> Result<(), Fail> {
    let top = show(tmux, pane, "@parent").is_empty() && show(tmux, pane, "@member") != "1";
    match top {
        true => Ok(()),
        false => die(format!(
            "only a top-level agent can spawn members; {me} is a sub agent/member"
        )),
    }
}

/// `--for OWNER`: an agent connected to the caller, never the caller.
fn owner(p: &mut P, me: &str, name: &str) -> Result<(String, String), Fail> {
    let mut owner = p.find_pane(name);
    if is_target(name) {
        owner = lift(p.resolve_pane(name))?;
    }
    if !owner.is_empty() {
        lift(p.require_agent_pane(&owner))?;
    }
    let owner = lift(p.resolve_peer(me, name))?;
    lift(p.require_agent_pane(&owner))?;
    if owner == me {
        return die("--for names you; spawn without it");
    }
    let label = p.pane_name(&owner);
    Ok((owner, label))
}

/// Everything about the caller, in bash order. The interface preamble and
/// the `--for` brief rewrite `a.task`.
pub fn resolve(
    tmux: &Tmux,
    bin: &std::path::Path,
    a: &mut Args,
    max: &str,
) -> Result<Caller, Fail> {
    let mut p = panes(tmux, &lossy(&a.from));
    let (pane, split) = locate(&mut p, a)?;
    let depth = depth(&p, tmux, &pane)?;
    let me = own_name(&mut p, tmux, &pane)?;
    if !a.mission.is_empty() {
        check_mission(bin, &me, &a.mission)?;
    }
    if a.member {
        check_member(tmux, &pane, &me)?;
    }
    check_depth(&depth, max).or_else(die)?;
    a.task = with_preamble(&a.role, &a.mission, &a.task);
    let mut c = Caller {
        owner: pane.clone(),
        owner_name: me.clone(),
        pane,
        split,
        depth,
        me,
        brief: OsString::new(),
    };
    if !a.for_name.is_empty() {
        (c.owner, c.owner_name) = owner(&mut p, &c.pane, &lossy(&a.for_name))?;
        c.brief = std::mem::take(&mut a.task);
    }
    Ok(c)
}

/// `list-panes -a -F '#{@agent}'` for numbering new names.
trait Names {
    fn query_names(&self) -> Vec<String>;
}

impl Names for P<'_> {
    fn query_names(&self) -> Vec<String> {
        let out = self.tmux.run(&["list-panes", "-a", "-F", "#{@agent}"]);
        let out = out.map(|o| o.stdout).unwrap_or_default();
        let text = String::from_utf8_lossy(&out);
        text.lines().map(str::to_owned).collect()
    }
}
