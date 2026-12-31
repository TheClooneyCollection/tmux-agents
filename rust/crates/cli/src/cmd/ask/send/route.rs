//! The send path's decisions over ports (`bin/tmux-ask` from `usage` to
//! `resolve_peer`): input sources, the recipient preflight and the receiver
//! under the identity lock. [`super::send`] carries out the [`Plan`].

use super::post::Route;
use super::Req;
use crate::cmd::ask_parse::InputError;
use std::process::ExitCode;
use ta_core::ids::valid_agent_id;
use ta_core::names::{is_target, valid_name};
use ta_tmux::{
    panes,
    ports::{Ask, Environment},
};

const HINT: &str = "supply positional text or --message-file, or close stdin";
const NO_NAME: &str = "this pane has no name; run tmux-connect first, or pass --from <your name>";

/// A stop: what reaches stderr, then the exit status.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Halt {
    pub text: String,
    pub code: u8,
}
impl Halt {
    pub(super) fn die(message: impl std::fmt::Display) -> Self {
        Self {
            text: format!("tmux-ask: {message}\n"),
            code: 1,
        }
    }
    pub(super) fn emit(self) -> ExitCode {
        eprint!("{}", self.text);
        ExitCode::from(self.code)
    }
}
impl From<panes::Error> for Halt {
    fn from(e: panes::Error) -> Self {
        match e {
            panes::Error::Die(m) => Self::die(m),
            panes::Error::Fail => Self {
                text: String::new(),
                code: 1,
            },
        }
    }
}
impl From<InputError> for Halt {
    fn from(e: InputError) -> Self {
        Self {
            text: e.message("tmux-ask"),
            code: e.status,
        }
    }
}

type H<T> = Result<T, Halt>;

fn die<T>(message: impl std::fmt::Display) -> H<T> {
    Err(Halt::die(message))
}

/// Where the message goes once routing is done.
#[derive(Debug)]
pub(super) enum Plan {
    /// `send_direct` as `from`; `pane` becomes `TMUX_PANE` first.
    Direct {
        from: String,
        pane: Option<String>,
    },
    Post(Route),
}

/// The message body's sources: `--message-file`, then stdin.
pub(super) trait Source {
    fn file(&self, path: &[u8]) -> Result<Vec<u8>, InputError>;
    /// Stdin has bytes waiting (`stdin_has_data`).
    fn piped(&self) -> bool;
    fn tty(&self) -> bool;
    fn stdin(&self, hint: &str) -> Result<Vec<u8>, InputError>;
}

fn var(env: &dyn Environment, name: &str) -> String {
    env.var(name)
        .map(|v| v.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `direct_send`: an MCP wrapper, or a named agent outside tmux.
pub(super) fn direct(env: &dyn Environment) -> bool {
    let set = |k| !var(env, k).is_empty();
    set("TMUX_AGENTS_SOCK") || (!set("TMUX") && set("TMUX_AGENTS_NAME"))
}

fn unreadable(mission: &str) -> Halt {
    Halt::die(format!(
        "cannot read mission '{mission}'; message was not saved"
    ))
}

pub(super) fn route(
    req: &mut Req,
    ask: &mut dyn Ask,
    env: &dyn Environment,
    src: &dyn Source,
) -> H<Plan> {
    if !req.mission.is_empty() {
        let from = match req.from.is_empty() {
            true => "tmux-ask".to_owned(),
            false => req.from.clone(),
        };
        req.record = (ask.mission(&from, &req.mission)).ok_or_else(|| unreadable(&req.mission))?;
    }
    input(req, ask, env, src)?;
    if direct(env) {
        let from = req.from.clone();
        return direct_plan(req, from, None);
    }
    locked(req, ask, env)
}

/// `send_direct`'s refusals; the MCP unit itself runs in the caller.
fn direct_plan(req: &Req, from: String, pane: Option<String>) -> H<Plan> {
    if req.target.is_empty() {
        die("use --reply NAME")?
    }
    if !req.summary.is_empty() || !req.explicit.is_empty() {
        die("direct delivery does not support --summary or --mission")?
    }
    Ok(Plan::Direct { from, pane })
}

fn input(req: &mut Req, ask: &dyn Ask, env: &dyn Environment, src: &dyn Source) -> H<()> {
    if req.file_given {
        req.full = src.file(&req.file)?;
        if req.full.is_empty() {
            die("empty message")?
        }
        if !req.positional {
            req.msg = req.full.clone();
        }
    } else if req.positional {
        if src.piped() {
            die("stdin conflicts with positional message text; supply the message using only one source")?
        }
    } else {
        if !req.target.is_empty() {
            recipient(req, ask, env)?;
        }
        if src.tty() {
            missing_message(req, "no message (pass it as arguments or on stdin)")?
        }
        req.msg = src.stdin(HINT)?;
    }
    if req.msg.is_empty() {
        missing_message(req, "empty message")?
    }
    Ok(())
}

/// Validate a named recipient before reading a pipe that may never close.
fn recipient(req: &Req, ask: &dyn Ask, env: &dyn Environment) -> H<()> {
    let t = &req.target;
    if t.chars().count() > 256 || (!valid_name(t) && !is_target(t)) {
        if req.reply {
            missing_message(req, "missing recipient")?
        }
        die("missing recipient: supply a known agent name before the message")?
    }
    if direct(env) {
        return Ok(());
    }
    if is_target(t) {
        let candidate = ask.target(t);
        if candidate.is_empty() || !ask.alive(&candidate) {
            die(format!("missing recipient: no known pane '{t}'"))?
        }
    } else if ask.find(t).is_empty() && ask.record_ids(t).is_empty() && !ask.direct_target(t) {
        die(format!("missing recipient: no known agent named '{t}'"))?
    }
    Ok(())
}

fn missing_message(req: &Req, text: &str) -> H<()> {
    if req.reply && !req.target.is_empty() && !req.positional {
        die(r#"reply body missing; use --reply -- "text" or --reply NAME "text""#)?
    }
    die(text)
}

/// The sender and receiver under the shared identity lock.
fn locked(req: &mut Req, ask: &mut dyn Ask, env: &dyn Environment) -> H<Plan> {
    ask.require()?;
    let me = ask.identify()?;
    ask.require_agent(&me)?;
    if var(env, "TMUX_ASK_IDENTITY_LOCKED") != "1" {
        prepare(ask, &me, &req.kind)?;
    }
    ask.snapshot()?;
    // Names may have changed while acquiring the lock.
    let pane = ask.identify()?;
    ask.require_agent(&pane)?;
    if req.target.is_empty() {
        req.target = requester(ask, &pane)?;
    }
    // Check named shells before peer filtering hides stale connections.
    let named = ask.find(&req.target);
    if !named.is_empty() {
        ask.require_agent(&named)?;
    }
    let me = ask.get(&pane, "@agent")?;
    let outside = named.is_empty() && !is_target(&req.target);
    if outside && !me.is_empty() && !var(env, "TMUX").is_empty() && ask.direct_target(&req.target) {
        return direct_plan(req, me, Some(pane));
    }
    let me = match me.is_empty() {
        true => name(ask, &pane)?,
        false => me,
    };
    let mut route = Route {
        pane,
        me,
        ..Route::default()
    };
    sender(req, ask, env, &mut route)?;
    match req.kind == "note" && outside {
        true => closed(req, ask, &mut route)?,
        false => live(req, ask, &mut route)?,
    }
    Ok(Plan::Post(route))
}

/// Identity migration, the sender's name, then the lock.
fn prepare(ask: &mut dyn Ask, me: &str, kind: &str) -> H<()> {
    ask.ensure_ids()?;
    if ask.name(me).is_empty() {
        if !ask.trusted() {
            die(NO_NAME)?
        }
        ask.auto_name(me)?;
    }
    Ok(ask.lock(me, kind != "note")?)
}

/// A nameless reply goes to the latest delivered requester.
fn requester(ask: &dyn Ask, pane: &str) -> H<String> {
    let requester = ask.get(pane, "@last_requester")?;
    if requester.is_empty() {
        die("no remembered requester; use --reply NAME")?
    }
    let target = ask.by_id(&requester).ok_or(panes::Error::Fail)?;
    if target.is_empty() {
        die("latest requester is unavailable; use --reply NAME")?
    }
    Ok(target)
}

fn name(ask: &mut dyn Ask, pane: &str) -> H<String> {
    if !ask.trusted() {
        die(NO_NAME)?
    }
    ask.auto_name(pane).map_err(|e| {
        let mut halt = Halt::from(e);
        halt.text += &Halt::die(format!("couldn't give pane {pane} a name")).text;
        halt
    })
}

/// The mission from membership, checked readable, and the sender's ID.
fn sender(req: &mut Req, ask: &dyn Ask, env: &dyn Environment, r: &mut Route) -> H<()> {
    let skip = env.var("TMUX_ASK_SKIP_AUTO_LOG").is_some_and(|v| v == "1");
    if req.mission.is_empty() && !skip {
        req.mission = ask.get(&r.pane, "@mission")?;
        if !req.mission.is_empty() && ask.mission(&r.me, &req.mission).is_none() {
            Err(unreadable(&req.mission))?
        }
    }
    r.from_id = ask.get(&r.pane, "@agent_id")?;
    Ok(())
}

/// A note to a closed agent, by name or agent ID.
fn closed(req: &Req, ask: &dyn Ask, r: &mut Route) -> H<()> {
    let t = &req.target;
    let mut ids = ask.record_ids(t);
    if valid_agent_id(t) && ask.has_record(t) {
        ids = vec![t.clone()];
    }
    match ids.len() {
        0 => die(format!("no agent named '{t}'"))?,
        1 => {}
        _ => die(format!("ambiguous closed agent '{t}'; use its agent ID"))?,
    }
    r.to_id = ids.remove(0);
    r.to_name = ask.record(&r.to_id, "name");
    let live = ask.by_id(&r.to_id).unwrap_or_default();
    if !live.is_empty() || ask.record(&r.to_id, "closed").is_empty() {
        die(format!("agent '{t}' has no live pane or closed record"))?
    }
    if r.to_id == r.from_id {
        die("that's you")?
    }
    let closed = format!(" {} ", ask.closed(&r.pane));
    let authorized = closed.contains(&format!(" {} ", r.to_id))
        || ask.record(&r.to_id, "parent") == r.from_id
        || ask.record(&r.from_id, "parent") == r.to_id;
    if !req.any && !authorized {
        die(format!(
            "'{t}' is not connected; use --any for an unrelated closed agent"
        ))?
    }
    Ok(())
}

/// A live receiver: any named pane with `--any`, else a connected peer.
fn live(req: &Req, ask: &mut dyn Ask, r: &mut Route) -> H<()> {
    let t = &req.target;
    if req.any {
        r.peer = ask.resolve(t)?;
        ask.require_agent(&r.peer)?;
        if r.peer == r.pane {
            die("that's you")?
        }
        if ask.get(&r.peer, "@agent")?.is_empty() {
            die(format!(
                "pane {} has no name, so it couldn't reply; name it with tmux-connect first",
                r.peer
            ))?
        }
    } else {
        if is_target(t) {
            let candidate = ask.resolve(t)?;
            ask.require_agent(&candidate)?;
        }
        r.peer = ask.resolve_peer(&r.pane, t)?;
    }
    r.to_id = ask.get(&r.peer, "@agent_id")?;
    r.to_name = ask.get(&r.peer, "@agent")?;
    Ok(())
}
