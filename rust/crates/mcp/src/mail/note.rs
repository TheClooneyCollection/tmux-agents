//! The MCP send adapters: a note publishes in this process, other kinds
//! run `tmux-ask`.
use crate::identity::{Result, ToolError};
use std::{
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use ta_store::{notes, paths::Paths};

/// A note publishes in this process; other kinds run their adapter.
pub(super) enum Action {
    Run(Command),
    Note {
        bin: PathBuf,
        to_id: String,
        from_id: String,
        from_name: String,
    },
}

pub(super) fn run(mut cmd: Command, text: &str) -> Result<()> {
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::null()).spawn()?;
    let result = child.stdin.take().unwrap().write_all(text.as_bytes());
    let status = child.wait()?;
    if !status.success() {
        return Err(failed(&format!("{cmd:?}"), status.code().unwrap_or(-1)));
    }
    if let Err(e) = result {
        if e.kind() != std::io::ErrorKind::BrokenPipe {
            return Err(e.into());
        }
    }
    Ok(())
}

fn failed(command: &str, status: i32) -> ToolError {
    ToolError::refused(&format!(
        "Command '{command}' returned non-zero exit status {status}."
    ))
}

/// `notes_write "$2" "$3" "$4" "$5" "$(cat)"; notes_start_digest "$2"`: the
/// substitution drops NUL bytes and trailing newlines.
pub(super) fn note(
    bin: &Path,
    to_id: &str,
    from_id: &str,
    name: &str,
    id: &str,
    text: &str,
) -> Result<()> {
    let text = text.replace('\0', "");
    let new = notes::NewNote {
        from_id,
        from_name: name,
        message_id: id,
        at: None,
        text: text.trim_end_matches('\n'),
    };
    if let Err(e) = notes::write(&Paths::from_env(), to_id, &new) {
        if let Some(message) = e.message() {
            eprintln!("{message}");
        }
        return Err(failed("notes_write", i32::from(e.status())));
    }
    let script = bin.join("tmux-agents-notes-digest.sh");
    let executable = script
        .metadata()
        .is_ok_and(|m| m.permissions().mode() & 0o111 != 0);
    if let (true, Ok(exe)) = (executable, std::env::current_exe()) {
        let _ = Command::new(exe)
            .args(["notes-digest", "--start", to_id])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    Ok(())
}
