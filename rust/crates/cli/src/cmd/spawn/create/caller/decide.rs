//! The caller's decisions over [`Spawner`]: `bin/tmux-spawn` lines 655
//! to 724, with every refusal returned as a [`Stop`].

use super::super::super::parse::{check_depth, with_preamble, Args};
use super::Caller;
use std::ffi::OsString;
use ta_core::ids::valid_agent_id;
use ta_core::names::{is_target, suggest_name};
use ta_tmux::panes::Error;
use ta_tmux::ports::{Environment, Spawner};

/// A refusal: a `tmux-spawn:` message, or a bare exit status.
#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    Die(String),
    Code(u8),
}
impl From<Error> for Stop {
    fn from(e: Error) -> Self {
        match e {
            Error::Die(text) => Self::Die(text),
            Error::Fail => Self::Code(1),
        }
    }
}

type R<T> = Result<T, Stop>;

fn die<T>(text: impl Into<String>) -> R<T> {
    Err(Stop::Die(text.into()))
}

fn var(env: &dyn Environment, name: &str) -> String {
    env.var(name)
        .map(|v| v.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn pane_id(text: &str) -> bool {
    let digits = text.strip_prefix('%').unwrap_or("");
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// The calling pane and the split target, both agent panes.
fn locate(s: &mut dyn Spawner, a: &Args) -> R<(String, String)> {
    let me = s.identify()?;
    s.require_agent(&me)?;
    let target = a.split_target.to_string_lossy();
    if target.is_empty() {
        return Ok((me, String::new()));
    }
    if !pane_id(&target) && s.find(&target).is_empty() {
        return die(format!(
            "--split needs an existing agent name or pane id: '{target}'"
        ));
    }
    let split = s.resolve(&target)?;
    s.require_agent(&split)?;
    Ok((me, split))
}

/// Stale ids and pre-upgrade markers restrict depth; `--from` must not
/// switch a pinned caller to a shallower record.
fn depth(s: &dyn Spawner, env: &dyn Environment, me: &str) -> R<String> {
    let pin = var(env, "TMUX_AGENTS_PINNED") + &var(env, "TMUX_AGENTS_ID");
    if !pin.is_empty() && me != var(env, "TMUX_PANE") {
        return die("--from does not match the pinned pane");
    }
    let id = s.agent_id(me);
    let mut depth = match valid_agent_id(&id) {
        true => s.record(&id, "depth")?,
        false => String::new(),
    };
    if depth.is_empty() && !s.option(me, "@parent").is_empty() && !pin.is_empty() {
        return die("cannot verify pinned sub agent depth");
    }
    if depth.is_empty() {
        depth = var(env, "TMUX_AGENTS_DEPTH");
    }
    if depth.is_empty() {
        depth = "0".into();
    }
    Ok(depth)
}

/// The caller's name, giving an unnamed caller one so replies reach it.
fn own_name(s: &mut dyn Spawner, env: &dyn Environment, pane: &str) -> R<String> {
    let me = s.name(pane);
    if !me.is_empty() {
        return Ok(me);
    }
    let kind = s.name_kind(pane);
    let path = s.path(pane).ok_or(Stop::Code(1))?;
    let me = suggest_name(&kind, &path, &var(env, "HOME"), &s.names());
    s.set_name(pane, &me)?;
    Ok(me)
}

/// `--for OWNER`: an agent connected to the caller, never the caller.
fn owner(s: &mut dyn Spawner, me: &str, name: &str) -> R<(String, String)> {
    let mut owner = s.find(name);
    if is_target(name) {
        owner = s.resolve(name)?;
    }
    if !owner.is_empty() {
        s.require_agent(&owner)?;
    }
    let owner = s.resolve_peer(me, name)?;
    s.require_agent(&owner)?;
    if owner == me {
        return die("--for names you; spawn without it");
    }
    Ok((owner.clone(), s.name(&owner)))
}

/// Everything about the caller, in bash order. The interface preamble and
/// the `--for` brief rewrite `a.task`.
pub fn resolve(s: &mut dyn Spawner, env: &dyn Environment, a: &mut Args, max: &str) -> R<Caller> {
    let (pane, split) = locate(s, a)?;
    let depth = depth(s, env, &pane)?;
    let me = own_name(s, env, &pane)?;
    if !a.mission.is_empty() {
        match s.mission(&me, &a.mission) {
            0 => {}
            code => return Err(Stop::Code(code)),
        }
    }
    let top = s.option(&pane, "@parent").is_empty() && s.option(&pane, "@member") != "1";
    if a.member && !top {
        return die(format!(
            "only a top-level agent can spawn members; {me} is a sub agent/member"
        ));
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
        let name = a.for_name.to_string_lossy().into_owned();
        (c.owner, c.owner_name) = owner(s, &c.pane, &name)?;
        c.brief = std::mem::take(&mut a.task);
    }
    Ok(c)
}
