//! `tmux-agents-project-sync`: the session hook and launcher callback that
//! saves a main-sequence owner's live windows. Never discovers a user's server.
use super::main_sequence::{capture, loose, os, status, Run};
use crate::{fallback, units::Outcome};
use std::{
    ffi::OsString,
    os::unix::ffi::OsStrExt,
    process::{Command, ExitCode},
};
use ta_core::projects;
use ta_store::paths::Paths;

fn tmux() -> Command {
    Command::new("tmux")
}

fn show(flags: &str, target: &[u8], key: &str) -> Command {
    let mut cmd = tmux();
    cmd.args(["show-option", flags, "-t"])
        .arg(os(target))
        .arg(key);
    cmd
}

fn set(target: &[u8], key: &str, value: &[u8]) -> Run {
    status(
        tmux()
            .args(["set-option", "-w", "-t"])
            .arg(os(target))
            .arg(key)
            .arg(os(value)),
    )
}

/// `--pane PANE [ID]`: adopt a main pane's identity. `None` exits quietly.
fn pane(pane: &[u8], sid: Option<&[u8]>) -> Run<Option<Vec<u8>>> {
    let owner = capture(&mut show("-wqv", pane, "@main_sequence_owner"))?;
    if owner.is_empty() {
        return Ok(None);
    }
    if projects::trim(&loose(&mut show("-pqv", pane, "@role"), true)) != b"main" {
        return Ok(None);
    }
    set(pane, "@main_sequence_pane", pane)?;
    set(pane, "@main_sequence_shell", b"0")?;
    if let Some(sid) = sid.filter(|s| !s.is_empty()) {
        set(pane, "@main_sequence_resume", sid)?;
    }
    Ok(Some(owner))
}

fn reads(target: &[u8], stderr: bool) -> bool {
    !projects::trim(&loose(
        &mut show("-qv", target, "@main_sequence_read"),
        stderr,
    ))
    .is_empty()
}

/// `--hook SESSION`: the owner of a session in a main-sequence group.
fn hook(sid: &[u8]) -> Option<Vec<u8>> {
    if sid.is_empty() {
        return None;
    }
    if reads(sid, false) {
        return Some(sid.to_vec());
    }
    let mut cmd = tmux();
    cmd.args(["display", "-p", "-t"])
        .arg(os(sid))
        .arg("#{session_group}");
    let group = loose(&mut cmd, false);
    let group = projects::trim(&group);
    if group.is_empty() {
        return None;
    }
    let listing = loose(
        tmux().args(["list-sessions", "-F", "#{session_id}|#{session_group}"]),
        true,
    );
    let owner = projects::lines(&listing)
        .map(|line| projects::fields(line, 2))
        .filter(|f| f[1] == group)
        .find(|f| reads(f[0], true))
        .map(|f| f[0].to_vec());
    owner
}

fn sync(owner: &[u8]) -> Run {
    if projects::trim(&loose(&mut show("-qv", owner, "@main_sequence_busy"), true)) == b"1" {
        return Ok(());
    }
    let read = capture(&mut show("-qv", owner, "@main_sequence_read"))?;
    let write = capture(&mut show("-qv", owner, "@main_sequence_write"))?;
    if read.is_empty() || write.is_empty() {
        return Ok(());
    }
    let mut cmd = Command::new(fallback::bin_dir().join("tmux-agents-project-config"));
    cmd.arg("live")
        .arg(os(&read))
        .arg(os(&write))
        .arg(os(owner));
    status(cmd.arg(Paths::from_env().sessions_dir()))
}

fn main(args: &[OsString]) -> Option<Run> {
    let arg = |i: usize| args.get(i).map(|a| a.as_bytes());
    let owner = match arg(0)? {
        b"--pane" => match pane(arg(1)?, arg(2)) {
            Ok(Some(owner)) => owner,
            Ok(None) => return Some(Ok(())),
            Err(code) => return Some(Err(code)),
        },
        b"--hook" => match hook(arg(1).unwrap_or_default()) {
            Some(owner) => owner,
            None => return Some(Ok(())),
        },
        owner => owner.to_vec(),
    };
    Some(sync(&owner))
}

/// No argument, or `--pane` without a pane, is an unbound-variable error
/// in bash: decline so it reports its own message.
pub fn run(args: &[OsString]) -> Outcome {
    main(args).map(|result| match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => ExitCode::from(code),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unbound_arguments_decline() {
        assert!(run(&[]).is_none());
        assert!(run(&["--pane".into()]).is_none());
    }
}
