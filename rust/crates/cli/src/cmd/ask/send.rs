//! The public send path of `bin/tmux-ask` (from `usage` to the end): input,
//! the recipient preflight and direct sends. The locked receiver lookup is
//! in [`locked`], the message, mission tag and publication in [`post`].

mod live;
mod locked;
mod post;
mod route;
mod shell;
#[cfg(test)]
mod tests;
mod usage;

use live::Stdin;
use route::Plan;
use shell::{call, capture, die, feed, pe, status};

use super::deliver::host;
use crate::cmd::ask::parse::{parse_ask, Ask};
use crate::units::Outcome;
use std::{env, ffi::OsString, os::unix::ffi::OsStrExt, process::ExitCode};
use ta_core::message::ask_token;
use ta_tmux::cmd::Tmux;

const INTERNAL: [&str; 5] = [
    "--mcp-deliver",
    "--system-notice",
    "--notes-digest",
    "--notes-digest-turn",
    "--notes-digest-locked",
];

/// `Err` is the final exit status, after any message was printed.
pub(super) type R<T> = Result<T, ExitCode>;

/// The parsed request plus what the send path derives from it.
#[derive(Default)]
pub(super) struct Req {
    pub target: String,
    pub from: String,
    pub mission: String,
    pub kind: String,
    pub log_kind: String,
    pub reply: bool,
    pub any: bool,
    pub file_given: bool,
    pub file: Vec<u8>,
    pub summary: Vec<u8>,
    pub positional: bool,
    pub msg: Vec<u8>,
    pub id: String,
    pub pointer: Vec<u8>,
    /// `explicit_mission`: `--mission`, before membership fills `mission`.
    pub explicit: String,
    /// `mission_record`: the preflight `show` output.
    pub record: String,
    /// `full_message`: the retained body behind a summary.
    pub full: Vec<u8>,
}

pub fn run(args: &[OsString]) -> Outcome {
    // Help and bare usage remain available even on a machine missing Python.
    match args.first().map(|a| a.as_bytes()) {
        None => return Some(usage(false)),
        Some(b"-h" | b"--help") => return Some(usage(true)),
        Some(first) if INTERNAL.iter().any(|m| m.as_bytes() == first) => return internal(args),
        Some(_) => {}
    }
    let bytes: Vec<&[u8]> = args.iter().map(|a| a.as_bytes()).collect();
    let candidate = env::var("TMUX_ASK_MCP_ID").ok();
    let mut notes = Vec::new();
    let token = || ask_token(candidate.as_deref());
    let parsed = parse_ask(&bytes, |n| notes.push(n.to_owned()), token);
    let req = match &parsed {
        Ok(Ask::Send(fields)) => Some(request(fields)?),
        _ => None,
    };
    // Without `TMUX` bash's plain `tmux` reaches the default server.
    let tmux = Tmux::from_env_or_plain();
    for note in notes {
        eprintln!("{note}");
    }
    Some(match (parsed, req) {
        (Ok(Ask::Help), _) => usage(true),
        (Ok(Ask::Usage), _) => usage(false),
        (Ok(Ask::Version(line)), _) => {
            out!("{line}");
            ExitCode::SUCCESS
        }
        (_, Some(req)) => send(req, &tmux).unwrap_or_else(|code| code),
        (Err(error), _) => {
            eprintln!("tmux-ask: {error}");
            ExitCode::FAILURE
        }
        _ => ExitCode::FAILURE,
    })
}

/// `usage` on stdout with status 0, or on stderr with status 1.
fn usage(help: bool) -> ExitCode {
    match help {
        true => out!("{}", usage::USAGE),
        false => eprint!("{}", usage::USAGE),
    }
    ExitCode::from(u8::from(!help))
}

/// The fourteen parser fields; `None` (decline) for non-UTF-8 names.
fn request(f: &[Vec<u8>]) -> Option<Req> {
    let s = |i: usize| String::from_utf8(f[i].clone()).ok();
    let mut req = Req {
        target: s(0)?,
        from: s(1)?,
        mission: s(2)?,
        kind: s(3)?,
        log_kind: s(4)?,
        reply: f[5] == b"1",
        any: f[6] == b"1",
        file_given: f[7] == b"1",
        file: f[8].clone(),
        summary: f[9].clone(),
        positional: f[10] == b"1",
        msg: f[11].clone(),
        id: s(12)?,
        pointer: f[13].clone(),
        ..Req::default()
    };
    req.explicit = req.mission.clone();
    Some(req)
}

fn send(mut req: Req, tmux: &Tmux) -> R<ExitCode> {
    let mut live = live::new(tmux, &req.from);
    match route::route(&mut req, &mut live, &crate::adapters::ports::System, &Stdin) {
        Err(halt) => Err(halt.emit()),
        Ok(Plan::Direct { from, pane }) => {
            if let Some(pane) = pane {
                env::set_var("TMUX_PANE", pane);
            }
            send_direct(&req, &from)
        }
        Ok(Plan::Post(route)) => post::finish(req, &live.p, route),
    }
}

/// Hand the body to the MCP tools in process, as `mcp --ask` did.
fn send_direct(req: &Req, from: &str) -> R<ExitCode> {
    Ok(crate::cmd::mcp::send(
        from,
        &req.target,
        &req.kind,
        &req.msg,
    ))
}

/// `agents_core direct-target REGISTRY NAME`.
pub(super) fn direct_target(name: &str) -> bool {
    let root = host::registry_root();
    host::listed(ta_store::registry::peers::direct_target(&root, name)).unwrap_or(false)
}

/// `"$here/tmux-agents-mission" show --from FROM --log 0 -- MISSION`.
pub(super) fn mission_show(from: &str, mission: &str) -> R<String> {
    let mut cmd = crate::self_exe::self_exe("tmux-agents-mission");
    cmd.args(["show", "--from", from, "--log", "0", "--", mission]);
    capture(&mut cmd)
}

/// Internal sends share the identity lock with their delivery attempts.
fn internal(args: &[OsString]) -> Outcome {
    let tmux = Tmux::from_env_or_plain();
    let args = args
        .iter()
        .map(|s| s.to_str())
        .collect::<Option<Vec<_>>>()?;
    Some(status(internal_locked(&tmux, &args)))
}

fn internal_locked(tmux: &Tmux, args: &[&str]) -> R<()> {
    let _guard = if env::var("TMUX_ASK_IDENTITY_LOCKED").as_deref() != Ok("1") {
        host::ensure_ids()?;
        let file = host::identity_lock()?;
        env::set_var("TMUX_ASK_IDENTITY_LOCKED", "1");
        Some(file)
    } else {
        None
    };
    match args {
        ["--system-notice", rest @ ..] => locked::notice(tmux, rest),
        ["--mcp-deliver", peer, file, ..] => {
            host::require_tmux()?;
            post::deliver(peer, file, "message");
            Ok(())
        }
        ["--mcp-deliver", ..] => Err(ExitCode::FAILURE),
        [mode, rest @ ..] => post::digest(tmux, mode, rest),
        _ => unreachable!(),
    }
}
