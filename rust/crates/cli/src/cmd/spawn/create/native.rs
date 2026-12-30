//! The `lib.sh` helpers the spawn create and resume paths called through
//! [`Shell`], in Rust: `require_tmux`, `ensure_agent_ids`,
//! `migrate_turn_state`, `agents_session_for`, `pane_project`,
//! `pane_command`, `new_agent_id`, `ensure_agent_id PANE ID` and the
//! `--here` shell check. Each keeps the bash statement's `set -e` exit,
//! its `die` text and its stderr.
//!
//! `agent_set_state` runs the Rust `work` unit in this process; the chain
//! lookups live in [`chain`].

mod chain;
mod records;

pub use chain::{find_root, lookup, resolve_role};
pub use records::{finish, record, set};

use super::shell::Shell;
use super::{die, env_text, Fail};
use crate::adapters::{project, sessions_dir, Real};
use std::ffi::{OsStr, OsString};
use std::io;
use std::process::Stdio;
use ta_store::identity;
use ta_tmux::cmd::Tmux;

/// A failed Perl step: its message, then its exit status.
fn failed(e: &io::Error) -> Fail {
    eprintln!("{e}");
    e.raw_os_error().map_or(255, |c| c as u8)
}

/// `require_tmux`.
pub fn require_tmux(tmux: &Tmux) -> Result<(), Fail> {
    tmux.require_tmux().or_else(die)
}

/// `migrate_turn_state`; each settled pane is `agent_set_state PANE STATE`,
/// whose status the migration ignores.
fn migrate_turn_state(tmux: &Tmux) -> Result<(), Fail> {
    let mut set_state = |pane: &[u8], state: &str| {
        let _ = work(&String::from_utf8_lossy(pane), "state", state);
    };
    let dir = sessions_dir();
    identity::migrate_turn_state(&mut Real(tmux), &dir, &mut set_state).map_err(|e| failed(&e))
}

/// `_agent_work PANE OP VALUE` with no extra word: `agent_set_state`,
/// `agent_start_work` and `agent_restore_work`.
pub fn work(pane: &str, op: &str, value: &str) -> Result<(), Fail> {
    crate::turn_state::work(pane, op, value, "")
}

/// `require_tmux`, `ensure_agent_ids`, `migrate_turn_state`.
pub fn init(tmux: &Tmux, _sh: &Shell) -> Result<(), Fail> {
    require_tmux(tmux)?;
    let dir = sessions_dir();
    identity::ensure_agent_ids(&mut Real(tmux), &dir, None).map_err(|e| failed(&e))?;
    migrate_turn_state(tmux)
}

/// `--here`: `require_tmux`, this pane must be a plain interactive shell,
/// then `migrate_turn_state`. This binary in the pane's foreground reads
/// as `bash`, the interpreter bash saw there.
pub fn init_here(tmux: &Tmux, _sh: &Shell, self_names: &[OsString]) -> Result<(), Fail> {
    require_tmux(tmux)?;
    let pane = env_text("TMUX_PANE");
    if pane.is_empty() {
        return die("--here requires a live tmux shell pane");
    }
    records::verify_resume_shell(tmux, &pane, self_names)?;
    migrate_turn_state(tmux)
}

/// `$(tmux ARGS)` under `set -e`: stdout without trailing newlines, or
/// tmux's exit status.
fn must(tmux: &Tmux, args: &[&str], quiet: bool) -> Result<String, Fail> {
    let err = match quiet {
        true => Stdio::null(),
        false => Stdio::inherit(),
    };
    let mut cmd = tmux.command();
    let out = cmd.args(args).stdin(Stdio::null()).stderr(err).output();
    let out = out.map_err(|_| 127u8)?;
    match out.status.code() {
        Some(0) => Ok(trim(&out.stdout)),
        code => Err(code.map_or(1, |c| c as u8)),
    }
}

fn trim(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.trim_end_matches('\n').to_owned()
}

/// `pane_command PANE`: the pane's foreground command, quietly.
pub fn pane_command(tmux: &Tmux, pane: &str) -> Result<String, Fail> {
    let args = [
        "display-message",
        "-p",
        "-t",
        pane,
        "#{pane_current_command}",
    ];
    must(tmux, &args, true)
}

/// `new_agent_id`: an ID with no session record and no live pane.
pub fn new_agent_id(tmux: &Tmux) -> Result<String, Fail> {
    identity::new_agent_id(&mut Real(tmux), &sessions_dir()).map_err(|_| 1u8)
}

/// `ensure_agent_id PANE ID >/dev/null`: bind `pane` to `id`, which must
/// not be another identity's or live elsewhere; status 1 when refused.
pub fn bind(tmux: &Tmux, pane: &str, id: &str) -> Result<(), Fail> {
    let dir = sessions_dir();
    match identity::ensure_agent_id(&mut Real(tmux), &dir, pane.as_bytes(), id, false) {
        Ok(Some(_)) => Ok(()),
        Ok(None) => Err(1),
        Err(e) => Err(failed(&e)),
    }
}

/// `agents_session_for DIR`: the hidden agents session for a project.
pub fn agents_session_for(tmux: &Tmux, dir: &OsStr) -> String {
    project::session_with(&project::prefix(tmux), dir)
}

/// `pane_project PANE`: a hidden sub agent's project from its session,
/// any other pane's from its directory; `None` where bash's `set -e` exits.
pub fn pane_project(tmux: &Tmux, pane: &str) -> Option<String> {
    let prefix = project::prefix(tmux);
    let session = must(
        tmux,
        &["display-message", "-p", "-t", pane, "#{session_name}"],
        false,
    );
    let path = || {
        let path = ["display-message", "-p", "-t", pane, "#{pane_current_path}"];
        must(tmux, &path, false).unwrap_or_default()
    };
    Some(project::project(&prefix, session.ok()?, path).0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perl_failures_exit_with_errno() {
        let e = io::Error::from_raw_os_error(2);
        assert_eq!(failed(&e), 2);
        assert_eq!(failed(&io::Error::other("x")), 255);
    }
}
