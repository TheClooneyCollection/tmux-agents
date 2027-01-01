//! The new agent's task file, session id and launch gate name.

use super::super::parse::{quote_command, Args};
use super::caller::Caller;
use super::pane::Plan;
use super::{env_text, lossy, Fail};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use ta_core::message::{message_body, Envelope, Formats};

/// `uuidgen`, lowercased: a random version 4 UUID.
pub fn uuid() -> String {
    ta_core::ids::random_uuid().expect("read /dev/urandom")
}

/// `mktemp "${TMPDIR:-/tmp}/tmux-spawn.XXXXXX"`.
pub fn temp_file() -> Result<PathBuf, Fail> {
    let dir = env_text("TMPDIR");
    let dir = if dir.is_empty() {
        "/tmp".to_string()
    } else {
        dir
    };
    let made = tempfile::Builder::new()
        .prefix("tmux-spawn.")
        .tempfile_in(&dir)
        .and_then(|file| file.keep().map_err(|e| e.error));
    made.map(|(_, path)| path).map_err(|_| {
        eprintln!("mktemp: failed to create file via template '{dir}/tmux-spawn.XXXXXX'");
        1
    })
}

/// The request the child reads as its first prompt, with the progress ask.
pub fn write_task(a: &Args, c: &Caller, name: &str, p: &Plan, agent: &OsStr) -> Result<(), Fail> {
    let mut task = a.task.as_bytes().to_vec();
    task.extend_from_slice(
        format!(
            "\n\n(Progress: when you start, and at each major step, run \
             tmux-agent-report --from {name} \"<what you're doing, a few words>\". \
             It shows in the user's status bar.)"
        )
        .as_bytes(),
    );
    let formats = Formats::parse(ta_core::message::MESSAGES.as_bytes());
    let envelope = Envelope {
        kind: "request",
        sender: c.me.as_bytes(),
        receiver: name.as_bytes(),
        token: &p.message,
        flags: b"",
        adapter: &lossy(agent),
    };
    let body = message_body(&formats, &task, &envelope).map_err(|_| 1u8)?;
    fs::write(&p.file, body).map_err(|_| 1u8)
}

/// `tmux-agents-spawn-$$-$RANDOM-$RANDOM`: what the child waits on.
pub fn gate() -> String {
    let pid = std::process::id();
    format!(
        "tmux-agents-spawn-{pid}-{}-{}",
        ta_core::ids::random15(),
        ta_core::ids::random15()
    )
}

/// The child's command line: `tmux-spawn --run` with everything it needs.
pub fn run_command(agent: &OsStr, p: &Plan, gate: &str) -> OsString {
    let here = crate::self_exe::self_argv("tmux-spawn");
    let empty: &OsStr = "".as_ref();
    let mut words: Vec<&OsStr> = here.iter().map(OsString::as_os_str).collect();
    words.extend([
        "--run".as_ref(),
        agent,
        p.file.as_os_str(),
        p.sid.as_ref(),
        "new".as_ref(),
        p.id.as_ref(),
        p.message.as_ref(),
        gate.as_ref(),
        empty,
        empty,
        empty,
        empty,
        p.args.as_ref(),
    ]);
    quote_command(&words)
}
