//! Shell semantics for the send path: `die`, `set -e` statuses and
//! `$(...)` captures.

use super::R;
use crate::cmd::ask_parse::InputError;

use std::{
    fmt::Display,
    io::Write,
    process::{Command, ExitCode, Stdio},
};
use ta_tmux::panes;

pub(crate) fn die<T>(message: impl Display) -> R<T> {
    eprintln!("tmux-ask: {message}");
    Err(ExitCode::FAILURE)
}

pub(crate) fn pe<T>(result: panes::Result<T>) -> R<T> {
    result.or_else(|e| match e {
        panes::Error::Die(m) => die(m),
        panes::Error::Fail => Err(ExitCode::FAILURE),
    })
}

pub(crate) fn fail(e: InputError) -> ExitCode {
    eprint!("{}", e.message("tmux-ask"));
    ExitCode::from(e.status)
}

pub(crate) fn status(result: R<()>) -> ExitCode {
    result.err().unwrap_or(ExitCode::SUCCESS)
}

pub(crate) fn trim(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.trim_end_matches('\n').to_owned()
}

fn exit(code: Option<i32>) -> ExitCode {
    ExitCode::from(code.map_or(1, |c| c as u8))
}

/// A command under `set -e`: a failure ends the send with its status.
pub(crate) fn call(cmd: &mut Command) -> R<()> {
    let status = cmd.status().map_err(|_| ExitCode::FAILURE)?;
    match status.success() {
        true => Ok(()),
        false => Err(exit(status.code())),
    }
}

/// `$(command)`: stdout without trailing newlines; a failure is its status.
pub(crate) fn capture(cmd: &mut Command) -> R<String> {
    let out = cmd.stderr(Stdio::inherit()).output();
    let out = out.map_err(|_| ExitCode::FAILURE)?;
    match out.status.success() {
        true => Ok(trim(&out.stdout)),
        false => Err(exit(out.status.code())),
    }
}

/// `printf '%s' BODY | command`; stdout is captured when `quiet`.
pub(crate) fn feed(cmd: &mut Command, body: &[u8], quiet: bool) -> R<String> {
    cmd.stdin(Stdio::piped()).stderr(Stdio::inherit());
    if quiet {
        cmd.stdout(Stdio::piped());
    }
    let mut child = cmd.spawn().map_err(|_| ExitCode::FAILURE)?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(body);
    }
    let out = child.wait_with_output().map_err(|_| ExitCode::FAILURE)?;
    match out.status.success() {
        true => Ok(trim(&out.stdout)),
        false => Err(exit(out.status.code())),
    }
}
