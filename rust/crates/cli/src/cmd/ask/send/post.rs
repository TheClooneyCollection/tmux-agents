//! The message after the receiver is known: summary and pointer, the mission
//! tag and log, retained bodies, notes, publication and the first delivery
//! attempt (`bin/tmux-ask` from `unset TMUX_ASK_MCP_ID` to the end).

use super::locked::P;
use super::{call, die, feed, Req, R};
use crate::fallback::bin_dir;
use crate::turn_state::{self, Event};
use std::{
    env,
    ffi::OsStr,
    os::unix::ffi::OsStrExt,
    path::Path,
    process::{Command, ExitCode},
};
use ta_core::ids::valid_agent_id;
use ta_store::{identity, notes, paths::Paths};
use ta_tmux::cmd::Tmux;
use ta_tmux::deliver::{self as pane, lib};

/// Who sends to whom: `self`, `me`, `from_id`, `peer`, `to_id`, `to_name`.
#[derive(Default)]
pub(super) struct Route {
    pub pane: String,
    pub me: String,
    pub from_id: String,
    pub peer: String,
    pub to_id: String,
    pub to_name: String,
}

const FIRST_LINE: &str = r"s/[\r\n].*//s; s/\t/ /g; $_=substr($_,0,240)";
const REPORT: &str = r#"print JSON::PP->new->encode({report=>$ARGV[0],summary=>$ARGV[1],time=>0+$ARGV[2],expires=>$ARGV[2]+604800,source=>"report"})"#;

pub(super) fn finish(mut req: Req, p: &P, r: Route) -> R<ExitCode> {
    env::remove_var("TMUX_ASK_MCP_ID");
    // A legacy positional summary leaves the original in full_message.
    if !req.summary.is_empty() {
        if !req.file_given {
            req.full = req.msg.clone();
        }
        req.msg = req.summary.clone();
    }
    let mut report = req.msg.clone();
    req.msg.extend_from_slice(&req.pointer);
    // Only explicit missions add delivery labels.
    if !req.explicit.is_empty() && req.kind != "note" && req.pointer.is_empty() {
        tag(&mut req);
        report = req.msg.clone();
    }
    if !req.mission.is_empty() {
        log(&req, &r.me, &report)?;
    }
    if !req.pointer.is_empty() {
        let mut cmd = lib(&bin_dir(), r#"store_message "$1" "$2""#);
        call(cmd.arg(OsStr::from_bytes(&req.full)).arg(&req.id))?;
    }
    if req.kind == "note" {
        return note(&req, &r);
    }
    let file = publish(&req, &r)?;
    let bin = bin_dir();
    let queued = !pane::attempt(&bin, &r.peer, &file, false);
    if queued && !pane::start(&bin, &r.peer, Path::new(&file)) {
        eprintln!("delivery worker could not start; message retained at {file}");
    }
    let label = p.label(&r.peer);
    match queued {
        true => println!("queued {} to {label}: the user is typing or scrolling there; it will be delivered once they stop", req.kind),
        false => println!("sent {} to {label}", req.kind),
    }
    Ok(ExitCode::SUCCESS)
}

/// `[MISSION TITLE] ` unless the body already starts with the mission tag.
fn tag(req: &mut Req) {
    let m = &req.mission;
    let tagged = ["]", " ", "\t", "\n"]
        .iter()
        .any(|end| req.msg.starts_with(format!("[{m}{end}").as_bytes()));
    if tagged {
        return;
    }
    let titles: Vec<&str> = req
        .record
        .split('\n')
        .filter_map(|line| line.strip_prefix("title="))
        .collect();
    let title = titles.join("\n");
    let mut msg = format!("[{m} {}] ", title.trim_end_matches('\n')).into_bytes();
    msg.extend_from_slice(&req.msg);
    req.msg = msg;
}

/// The mission log entry: the first line, or a report pointer record.
fn log(req: &Req, me: &str, report: &[u8]) -> R<()> {
    let mut first = Command::new("perl");
    first.args(["-CSDA", "-0777", "-pe", FIRST_LINE]);
    let mut text = feed(&mut first, report, true)?;
    if !req.pointer.is_empty() {
        let mut json = Command::new("perl");
        let now = pane::now().to_string();
        json.args(["-CSDA", "-MJSON::PP", "-e", REPORT, &req.id, &text, &now]);
        text = super::capture(&mut json)?;
    }
    let what = if req.kind == "note" {
        "note"
    } else {
        "message"
    };
    let mut cmd = Command::new(bin_dir().join("tmux-agents-mission"));
    cmd.args([
        "log",
        "--from",
        me,
        "--kind",
        &req.log_kind,
        "--",
        &req.mission,
        &text,
    ]);
    if call(&mut cmd).is_err() {
        die(format!(
            "cannot log mission '{}'; {what} was not saved",
            req.mission
        ))?
    }
    Ok(())
}

/// `notes_write` then `notes_start_digest`; Perl decoded the bytes as UTF-8.
fn note(req: &Req, r: &Route) -> R<ExitCode> {
    let text = String::from_utf8_lossy(&req.msg);
    let new = notes::NewNote {
        from_id: &r.from_id,
        from_name: &r.me,
        message_id: &req.id,
        at: None,
        text: &text,
    };
    notes::write(&Paths::from_env(), &r.to_id, &new).map_err(crate::cmd::notes::failed)?;
    crate::cmd::notes::start_digest(&bin_dir(), &r.to_id);
    let peer = if r.peer.is_empty() { "closed" } else { &r.peer };
    println!("noted to {} ({peer})", r.to_name);
    Ok(ExitCode::SUCCESS)
}

/// `publish`: metadata before the body. Only Claude has a distinct reply
/// template, so requests carry the receiver's adapter kind.
pub(super) fn publish(req: &Req, r: &Route) -> R<String> {
    let (mut flags, mut adapter) = ("", String::new());
    if req.kind == "request" {
        if req.any {
            flags = "--any ";
        }
        if valid_agent_id(&r.to_id) {
            let dir = Paths::from_env().sessions_dir();
            let kind = identity::record_get(&dir, &r.to_id, b"kind").unwrap_or_default();
            adapter = String::from_utf8_lossy(&kind).into_owned();
        }
    }
    let queued_at = pane::now().to_string();
    let mut cmd = lib(&bin_dir(), r#"agents_core publish "$(mailbox_root)" "$@""#);
    cmd.args([
        &r.from_id, &r.to_id, &r.pane, &r.me, &r.peer, &r.to_name, &req.kind,
    ]);
    cmd.args([&queued_at, &req.id, flags, &adapter]);
    feed(&mut cmd, &req.msg, true)
}

pub(super) fn deliver(peer: &str, file: &str, kind: &str) {
    let bin = bin_dir();
    if !pane::attempt(&bin, peer, file, false) && !pane::start(&bin, peer, Path::new(file)) {
        eprintln!("{kind} retained at {file}");
    }
}

/// A digest never enters the queue. The two inner entry points resume
/// with the pane lock or both locks already held, respectively.
pub(super) fn digest(tmux: &Tmux, mode: &str, args: &[&str]) -> R<()> {
    if mode == "--notes-digest" && args.len() != 4 {
        return die("invalid notes digest");
    }
    let &[peer, receiver, text, cutoff, ..] = args else {
        return Err(ExitCode::FAILURE);
    };
    let bin = bin_dir();
    let cfg = pane::settings(&bin).ok_or(ExitCode::FAILURE)?;
    let _pane = if mode == "--notes-digest" {
        call(&mut lib(&bin, "require_tmux"))?;
        let number = peer.strip_prefix('%').unwrap_or(peer);
        let path = Path::new(&cfg.queue).join(format!(".pane-{number}.lock"));
        Some(ta_store::lock::with_lock(&path, false).map_err(|e| {
            if e.kind() == std::io::ErrorKind::WouldBlock {
                ExitCode::from(75)
            } else {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        })?)
    } else {
        None
    };
    let _turn = if mode != "--notes-digest-locked" {
        let path = Paths::from_env()
            .sessions_dir()
            .join(format!(".turn-{peer}.lock"));
        Some(ta_store::lock::locked(&path, true).map_err(|e| {
            eprintln!("{e}");
            ExitCode::from(255)
        })?)
    } else {
        None
    };
    let id = paste_digest(tmux, &cfg, peer, receiver, text)?;
    finish_digest(tmux, peer, receiver, cutoff, &id)
}

fn finish_digest(tmux: &Tmux, peer: &str, receiver: &str, cutoff: &str, id: &str) -> R<()> {
    let marked = notes::mark_read(&Paths::from_env(), receiver, cutoff);
    marked.map_err(crate::cmd::notes::failed)?;
    let now = pane::now().to_string();
    call(tmux.command().args([
        "set-option",
        "-p",
        "-t",
        peer,
        "@notes_digest_at",
        &now,
        ";",
        "set-option",
        "-p",
        "-t",
        peer,
        "@notes_digest_sent_at",
        &now,
    ]))?;
    // The caller holds the turn lock: `_turn_event "$1" delivered notice "$2"`.
    let delivered = Event::parse(&["delivered", "notice", id]).ok_or(ExitCode::FAILURE)?;
    turn_state::unlocked_strict(peer, &delivered).map_err(ExitCode::from)
}

fn ready(tmux: &Tmux, peer: &str, receiver: &str, idle: f64) -> bool {
    let display = |fmt| {
        pane::text(
            tmux.command()
                .args(["display-message", "-p", "-t", peer, fmt]),
        )
    };
    display("#{@agent_id}") == receiver
        && display("#{pane_dead}") == "0"
        && pane::option(peer, "@tracked") == "1"
        && pane::option(peer, "@shell") != "1"
        && matches!(pane::option(peer, "@state").as_str(), "idle" | "done")
        && ["@perm_since", "@asking", "@explicit_needs_you"]
            .iter()
            .all(|key| pane::option(peer, key).is_empty())
        && !pane::in_mode(peer)
        && !pane::typing(peer, idle)
}

fn paste_digest(
    tmux: &Tmux,
    cfg: &pane::Settings,
    peer: &str,
    receiver: &str,
    text: &str,
) -> R<String> {
    let check = || ready(tmux, peer, receiver, cfg.idle);
    if !check() {
        return Err(ExitCode::FAILURE);
    }
    let id = ta_core::ids::new_message_id().map_err(|_| ExitCode::FAILURE)?;
    let script = r#"notice_body tmux-agents "$1" "$(pane_name "$2")" "$3""#;
    let body = super::capture(lib(&bin_dir(), script).args([text, peer, &id]))?;
    let buf = format!("tmux-notes-digest-{}", std::process::id());
    feed(
        tmux.command().args(["load-buffer", "-b", &buf, "-"]),
        body.as_bytes(),
        false,
    )
    .map_err(|_| ExitCode::FAILURE)?;
    if !check() {
        call(tmux.command().args(["delete-buffer", "-b", &buf]))?;
        return Err(ExitCode::FAILURE);
    }
    call(
        tmux.command()
            .args(["paste-buffer", "-p", "-d", "-b", &buf, "-t", peer]),
    )
    .map_err(|_| ExitCode::FAILURE)?;
    call(Command::new("sleep").arg(&cfg.delay))?;
    if !check() {
        return Err(ExitCode::FAILURE);
    }
    call(tmux.command().args(["send-keys", "-t", peer, "Enter"])).map_err(|_| ExitCode::FAILURE)?;
    Ok(id)
}
