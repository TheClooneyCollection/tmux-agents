//! `finish_split`, the exit trap of a pane that returns to a shell: close
//! the identity this launch still owns, restore a resumed shell's labels,
//! then hand the pane back to its shell.

use super::host::pane_agent_id;
use super::{env, set_option, Child, Run};
use crate::cmd::spawn::create::{caller, Fail};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use ta_core::ids::valid_agent_id;
use ta_core::launch::full_agent_kind;
use ta_store::identity::record_get;
use ta_store::paths::Paths;
use ta_tmux::cmd::Tmux;

fn record(id: &OsStr, key: &[u8]) -> OsString {
    let dir = Paths::from_env().sessions_dir();
    let value = record_get(&dir, &id.to_string_lossy(), key).unwrap_or_default();
    OsStr::from_bytes(&value).to_owned()
}

/// `pane_alive PANE`.
fn pane_alive(tmux: &Tmux, pane: &OsStr) -> bool {
    let out = tmux.run(&["list-panes", "-a", "-F", "#{pane_id}"]);
    let out = out.map(|o| o.stdout).unwrap_or_default();
    out.split(|&b| b == b'\n')
        .any(|line| line == pane.as_bytes())
}

/// The shell labels `--here` found on the pane before it resumed.
fn relabel(tmux: &Tmux, pane: &OsStr, r: &Run) -> Result<(), Fail> {
    set_option(tmux, pane, "@shell", "1")?;
    if !r.name.is_empty() {
        set_option(tmux, pane, "@agent", &r.name)?;
    }
    if !r.parent.is_empty() && pane_alive(tmux, &r.parent) {
        set_option(tmux, pane, "@parent", &r.parent)?;
    }
    if !r.member.is_empty() {
        set_option(tmux, pane, "@member", &r.member)?;
    }
    set_option(tmux, pane, "@tracked", "0")
}

/// The identity is still this launch's: close it and print the hint.
fn close(c: &Child, pane: &OsStr) -> Result<(), Fail> {
    let id = &c.run.id;
    let (kind, sid) = (record(id, b"kind"), record(id, b"id"));
    let mut panes = caller::panes(c.tmux, "");
    caller::lift(panes.clear_agent(&pane.to_string_lossy(), false))?;
    set_option(c.tmux, pane, "@resume_shell", "1")?;
    if c.resume_here && c.run.return_shell == "1" {
        relabel(c.tmux, pane, &c.run)?;
    }
    if full_agent_kind(&kind, &c.sh.homes) && !sid.is_empty() {
        let id = id.to_string_lossy();
        if valid_agent_id(&id) {
            println!("Resume this sub agent with: tmux-spawn --resume-id {id} --here");
        }
    }
    Ok(())
}

/// `finish_split`: `status` is the exit the trap ran on. A resumed pane
/// ends with it; a new split becomes its shell.
pub fn finish(c: &Child, pane: &OsStr, shell: &OsStr, status: u8) -> u8 {
    if pane_agent_id(c.tmux, pane).as_ref() == Some(&c.run.id) {
        if let Err(code) = close(c, pane) {
            return code;
        }
    }
    env::apply(&c.snapshot);
    if c.resume_here {
        return status;
    }
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let err = std::process::Command::new(shell).exec();
    eprintln!("tmux-spawn: exec: {}: {err}", shell.to_string_lossy());
    match err.kind() {
        std::io::ErrorKind::NotFound => 127,
        _ => 126,
    }
}
