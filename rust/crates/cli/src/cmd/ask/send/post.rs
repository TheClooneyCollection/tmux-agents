//! The message after the receiver is known: summary and pointer, the mission
//! tag and log, retained bodies, notes, publication and the first delivery
//! attempt (`bin/tmux-ask` from `unset TMUX_ASK_MCP_ID` to the end).

use super::locked::P;
use super::{call, die, feed, Req, R};
use crate::fallback::bin_dir;
use std::{
    env,
    ffi::OsStr,
    os::unix::ffi::OsStrExt,
    path::Path,
    process::{Command, ExitCode},
};
use ta_core::ids::valid_agent_id;
use ta_store::{identity, paths::Paths};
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

fn note(req: &Req, r: &Route) -> R<ExitCode> {
    let script = r#". "$here/notes-lib.sh"; notes_write "$@"; notes_start_digest "$1""#;
    let mut cmd = lib(&bin_dir(), script);
    cmd.args([&r.to_id, &r.from_id, &r.me, &req.id]);
    call(cmd.arg(OsStr::from_bytes(&req.msg)))?;
    let peer = if r.peer.is_empty() { "closed" } else { &r.peer };
    println!("noted to {} ({peer})", r.to_name);
    Ok(ExitCode::SUCCESS)
}

/// `publish`: metadata before the body. Only Claude has a distinct reply
/// template, so requests carry the receiver's adapter kind.
fn publish(req: &Req, r: &Route) -> R<String> {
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
