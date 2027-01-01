//! `tmux-notes`: read quiet notes for the calling agent without a prompt.
use super::arguments::messaging as cli;
use crate::units::Outcome;
use clap::builder::TypedValueParser;
use std::{
    ffi::{OsStr, OsString},
    process::{ExitCode, Stdio},
};
use ta_store::notes;
use ta_tmux::{
    cmd::Tmux,
    panes::Error,
    ports::{Code, Notes},
};

mod live;
#[cfg(test)]
mod tests;

const USAGE: &str =
    "usage: tmux-notes [--from ME] [--all] [--since 10m|2h] [--keep-unread] [--count]";

pub fn run(args: &[OsString]) -> Outcome {
    let tmux = Tmux::from_env_or_plain();
    main(&mut live::Live::new(&tmux, live::PROGRAM, "", ()), args)
}

fn main(r: &mut dyn Notes, args: &[OsString]) -> Outcome {
    if args.len() == 1 && args[0] == "--count" {
        let count = fast_count(r);
        let _ = r.out(format!("{count}\n").as_bytes());
        return Some(ExitCode::SUCCESS);
    }
    slow(r, args).unwrap_or_else(Some)
}

#[derive(Default)]
struct Options {
    from: OsString,
    all: bool,
    keep: bool,
    count: bool,
    after: String,
}

/// The statusline path trusts its pane: one tmux query, then file names only.
fn fast_count(r: &dyn Notes) -> usize {
    let raw = r.pane_id().unwrap_or_default();
    let id = raw.strip_suffix(b"\n").unwrap_or(&raw);
    let hex = |b: &u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    if id.len() != 13 || id[0] != b'a' || !id[1..].iter().all(hex) {
        return 0;
    }
    let id = String::from_utf8_lossy(id).into_owned();
    notes::fast_count(&notes::notes_dir(&r.paths()).join(id))
}

fn since(duration: &OsStr, now: f64) -> Result<String, &'static str> {
    let invalid = || "invalid --since duration";
    let text = duration.to_str().ok_or_else(invalid)?;
    let cut = text.char_indices().last().map_or(0, |(i, _)| i);
    let amount = &text[..cut];
    if amount.is_empty() || !amount.bytes().all(|b| b.is_ascii_digit()) || amount.len() > 8 {
        return Err(invalid());
    }
    let scale = match &text[cut..] {
        "m" => 60,
        "h" => 3600,
        _ => return Err(invalid()),
    };
    let amount: i64 = amount.parse().map_err(|_| invalid())?;
    Ok((now as i64 - amount * scale).to_string())
}

fn parse(args: &[OsString], now: f64) -> Result<Options, ExitCode> {
    let cmd = cli::notes().override_help(USAGE).mut_arg("since", |a| {
        a.value_parser(clap::builder::OsStringValueParser::new().try_map(move |s| since(&s, now)))
    });
    let m = cli::parse(cmd, args)?;
    let o = Options {
        from: m.get_one::<OsString>("from").cloned().unwrap_or_default(),
        all: m.get_flag("all"),
        keep: m.get_flag("keep-unread"),
        count: m.get_flag("count"),
        after: m
            .get_many::<String>("since")
            .and_then(|mut v| v.next_back())
            .cloned()
            .unwrap_or_else(|| "0".into()),
    };
    Ok(o)
}

/// A notes store failure: its message, then the shell helper's status.
pub(crate) fn failed(error: notes::Error) -> ExitCode {
    if let Some(message) = error.message() {
        eprintln!("{message}");
    }
    ExitCode::from(error.status())
}

fn refused(r: &mut dyn Notes, error: notes::Error) -> ExitCode {
    if let Some(message) = error.message() {
        r.err(&format!("{message}\n"));
    }
    ExitCode::from(error.status())
}

/// With a non-UTF-8 `--from` the shell entry point decides (`Ok(None)`).
fn slow(r: &mut dyn Notes, args: &[OsString]) -> Result<Outcome, ExitCode> {
    let o = parse(args, r.now())?;
    let Some(from) = o.from.to_str() else {
        return Ok(None);
    };
    let id = identity(r, from).map_err(ExitCode::from)?;
    // Count always means unread and never advances the read cursor.
    if o.count {
        let dir = notes::prepare(&r.paths(), &id).map_err(|e| refused(r, e))?;
        let inbox = notes::Inbox::open(dir).map_err(|e| refused(r, e))?;
        let count = inbox.select(&o.after, false).len();
        let _ = r.out(format!("{count}\n").as_bytes());
        return Ok(Some(ExitCode::SUCCESS));
    }
    let result = read_with(r, &id, &o.after, o.all, o.keep);
    result.map_err(|e| refused(r, e))?;
    Ok(Some(ExitCode::SUCCESS))
}

/// A refused identity step: a message names the command, status 1.
fn die(r: &mut dyn Notes, e: Error) -> u8 {
    if let Error::Die(m) = e {
        r.err(&format!("{}: {m}\n", live::PROGRAM));
    }
    1
}

/// `require_tmux`, `ensure_agent_ids`, `self_pane`, `require_agent_pane`
/// and `ensure_agent_id` as FROM: the caller's ID.
fn identity(r: &mut dyn Notes, from: &str) -> Code<String> {
    r.act_as(from);
    r.require().map_err(|e| die(r, e))?;
    r.ensure_ids()?;
    let pane = r.identify().map_err(|e| die(r, e))?;
    r.require_agent(&pane).map_err(|e| die(r, e))?;
    r.claim(&pane)
}

/// `_notes_store read`: print the selection, then mark exactly it read.
pub(crate) fn read(id: &str, after: &str, all: bool, keep: bool) -> notes::Result<()> {
    let tmux = Tmux::from_env_or_plain();
    let mut live = live::Live::new(&tmux, live::PROGRAM, "", ());
    read_with(&mut live, id, after, all, keep)
}

fn read_with(r: &mut dyn Notes, id: &str, after: &str, all: bool, keep: bool) -> notes::Result<()> {
    let dir = notes::prepare(&r.paths(), id)?;
    let mut inbox = notes::Inbox::open(dir)?;
    let selected = inbox.select(after, all);
    // Only mark the exact successfully printed snapshot, never later arrivals.
    let printed = r.out(notes::listing(&selected).as_bytes());
    printed.map_err(|e| notes::died("notes output", e))?;
    match selected.last().filter(|_| !keep) {
        Some(last) => inbox.advance(&last.id.to_string()),
        None => Ok(()),
    }
}

/// `notes_start_digest`: start the receiver's idle observer after a publish.
/// The observer is this binary's `notes-digest` unit, quiet as the shell
/// helper ran it.
pub fn start_digest(receiver: &str) {
    if crate::cmd::notes_digest::find_pane(receiver).is_empty() {
        return;
    }
    let _ = ta_core::exe::own("tmux-agents-notes-digest.sh")
        .args(["--start", receiver])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
