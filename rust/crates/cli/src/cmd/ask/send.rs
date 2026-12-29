//! The public send path of `bin/tmux-ask` (from `usage` to the end): input,
//! the recipient preflight and direct sends. The locked receiver lookup is
//! in [`locked`], the message, mission tag and publication in [`post`].

mod locked;
mod post;
mod shell;
mod usage;

use shell::{call, capture, die, fail, feed, pe, status, trim};

use crate::cmd::ask_parse::{read_message_file, read_message_stdin, stdin_has_data};
use crate::{fallback::bin_dir, units::Outcome};
use std::{
    env,
    ffi::{OsStr, OsString},
    io::IsTerminal,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::Path,
    process::{Command, ExitCode, Stdio},
};
use ta_core::message::{ask_token, parse_ask, Ask};
use ta_core::names::{is_target, valid_name};
use ta_store::{identity, paths::Paths};
use ta_tmux::{cmd::Tmux, deliver::lib};

const INTERNAL: [&str; 5] = [
    "--mcp-deliver",
    "--system-notice",
    "--notes-digest",
    "--notes-digest-turn",
    "--notes-digest-locked",
];
const HINT: &str = "supply positional text or --message-file, or close stdin";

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
    // Without a tmux socket the bash path would reach the default server.
    let tmux = Tmux::from_env().ok();
    if req.is_some() && tmux.is_none() && !direct() {
        return None;
    }
    if !python3() {
        return Some(status(die(
            "Python 3.9+ is required (python3 not found on PATH)",
        )));
    }
    for note in notes {
        eprintln!("{note}");
    }
    Some(match (parsed, req) {
        (Ok(Ask::Help), _) => usage(true),
        (Ok(Ask::Usage), _) => usage(false),
        (_, Some(req)) => send(req, tmux.as_ref()).unwrap_or_else(|code| code),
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
        true => print!("{}", usage::USAGE),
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

fn send(mut req: Req, tmux: Option<&Tmux>) -> R<ExitCode> {
    if !req.mission.is_empty() {
        let from = if req.from.is_empty() {
            "tmux-ask"
        } else {
            &req.from
        };
        req.record = mission_show(from, &req.mission).or_else(|_| {
            die(format!(
                "cannot read mission '{}'; message was not saved",
                req.mission
            ))
        })?;
    }
    input(&mut req, tmux)?;
    match tmux {
        Some(tmux) if !direct() => locked::send(req, tmux),
        _ => {
            let from = req.from.clone();
            send_direct(&req, &from)
        }
    }
}

fn input(req: &mut Req, tmux: Option<&Tmux>) -> R<()> {
    if req.file_given {
        let path = Path::new(OsStr::from_bytes(&req.file));
        req.full = read_message_file(path).map_err(fail)?;
        if req.full.is_empty() {
            die("empty message")?
        }
        if !req.positional {
            req.msg = req.full.clone();
        }
    } else if req.positional {
        if stdin_has_data() {
            die("stdin conflicts with positional message text; supply the message using only one source")?
        }
    } else {
        if !req.target.is_empty() {
            recipient(req, tmux)?;
        }
        if std::io::stdin().is_terminal() {
            missing_message(req, "no message (pass it as arguments or on stdin)")?
        }
        req.msg = read_message_stdin(HINT).map_err(fail)?;
    }
    if req.msg.is_empty() {
        missing_message(req, "empty message")?
    }
    Ok(())
}

/// Validate a named recipient before reading a pipe that may never close.
fn recipient(req: &Req, tmux: Option<&Tmux>) -> R<()> {
    let t = &req.target;
    if t.chars().count() > 256 || (!valid_name(t) && !is_target(t)) {
        if req.reply {
            missing_message(req, "missing recipient")?
        }
        die("missing recipient: supply a known agent name before the message")?
    }
    let Some(tmux) = tmux.filter(|_| !direct()) else {
        return Ok(());
    };
    let p = locked::panes(tmux, &req.from);
    if is_target(t) {
        let out = tmux
            .command()
            .args(["display-message", "-p", "-t", t, "#{pane_id}"])
            .stderr(Stdio::null())
            .output();
        let out = out.ok().filter(|o| o.status.success());
        let candidate = out.map(|o| trim(&o.stdout)).unwrap_or_default();
        if candidate.is_empty() || !p.pane_alive(&candidate) {
            die(format!("missing recipient: no known pane '{t}'"))?
        }
    } else if p.find_pane(t).is_empty()
        && identity::record_ids_by_name(&Paths::from_env().sessions_dir(), t.as_bytes()).is_empty()
        && !direct_target(t)
    {
        die(format!("missing recipient: no known agent named '{t}'"))?
    }
    Ok(())
}

fn missing_message(req: &Req, text: &str) -> R<()> {
    if req.reply && !req.target.is_empty() && !req.positional {
        die(r#"reply body missing; use --reply -- "text" or --reply NAME "text""#)?
    }
    die(text)
}

/// Hand the body to the MCP unit, as `agents_module mcp --ask`.
pub(super) fn send_direct(req: &Req, from: &str) -> R<ExitCode> {
    if req.target.is_empty() {
        die("use --reply NAME")?
    }
    if !req.summary.is_empty() || !req.explicit.is_empty() {
        die("direct delivery does not support --summary or --mission")?
    }
    let mut cmd = lib(&bin_dir(), r#"agents_module mcp --ask "$@""#);
    cmd.args([from, &req.target, &req.kind]);
    Ok(status(feed(&mut cmd, &req.msg, false).map(|_| ())))
}

/// `direct_send`: an MCP wrapper, or a named agent outside tmux.
fn direct() -> bool {
    let var = |k| env::var_os(k).is_some_and(|v| !v.is_empty());
    var("TMUX_AGENTS_SOCK") || (!var("TMUX") && var("TMUX_AGENTS_NAME"))
}

/// `agents_core direct-target REGISTRY NAME`.
pub(super) fn direct_target(name: &str) -> bool {
    let script = r#"m="$(mailbox_root)"; agents_core direct-target "${m%/mailbox}/registry" "$1""#;
    let mut cmd = lib(&bin_dir(), script);
    cmd.arg(name).stdin(Stdio::null());
    cmd.status().is_ok_and(|s| s.success())
}

/// `require_python3`: `command -v python3`.
fn python3() -> bool {
    let path = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&path).any(|dir| {
        let file = dir.join("python3").into_os_string().into_vec();
        let Ok(c) = std::ffi::CString::new(file) else {
            return false;
        };
        // SAFETY: c is a valid NUL-terminated path for the duration of the call.
        unsafe { libc::access(c.as_ptr(), libc::X_OK) == 0 }
    })
}

/// `"$here/tmux-agents-mission" show --from FROM --log 0 -- MISSION`.
pub(super) fn mission_show(from: &str, mission: &str) -> R<String> {
    let mut cmd = Command::new(bin_dir().join("tmux-agents-mission"));
    cmd.args(["show", "--from", from, "--log", "0", "--", mission]);
    capture(&mut cmd)
}

/// Internal sends share the identity lock with their delivery attempts.
fn internal(args: &[OsString]) -> Outcome {
    let tmux = Tmux::from_env().ok()?;
    let args = args
        .iter()
        .map(|s| s.to_str())
        .collect::<Option<Vec<_>>>()?;
    Some(status(internal_locked(&tmux, &args)))
}

fn internal_locked(tmux: &Tmux, args: &[&str]) -> R<()> {
    let _guard = if env::var("TMUX_ASK_IDENTITY_LOCKED").as_deref() != Ok("1") {
        call(&mut lib(&bin_dir(), "ensure_agent_ids; migrate_turn_state"))?;
        let file = identity::identity_lock(ta_store::lock::Mode::Shared).map_err(|e| {
            eprintln!("{e}");
            ExitCode::FAILURE
        })?;
        env::set_var("TMUX_ASK_IDENTITY_LOCKED", "1");
        Some(file)
    } else {
        None
    };
    match args {
        ["--system-notice", rest @ ..] => locked::notice(tmux, rest),
        ["--mcp-deliver", peer, file, ..] => {
            call(&mut lib(&bin_dir(), "require_tmux"))?;
            post::deliver(peer, file, "message");
            Ok(())
        }
        ["--mcp-deliver", ..] => Err(ExitCode::FAILURE),
        [mode, rest @ ..] => post::digest(tmux, mode, rest),
        _ => unreachable!(),
    }
}
