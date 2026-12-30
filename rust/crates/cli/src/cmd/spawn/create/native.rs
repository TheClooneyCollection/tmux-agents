//! The `lib.sh` helpers the spawn create and resume paths called through
//! [`Shell`], in Rust: `require_tmux`, `ensure_agent_ids`,
//! `migrate_turn_state`, `agents_session_for`, `pane_project`,
//! `pane_command`, `new_agent_id`, `ensure_agent_id PANE ID` and the
//! `--here` shell check. Each keeps the bash statement's `set -e` exit,
//! its `die` text and its stderr.
//!
//! `agent_set_state` runs the Rust `work` unit in this process, and the
//! lib.sh function through [`Shell`] only when the unit declines.

mod records;

pub use records::{finish, record, set};

use super::shell::Shell;
use super::{die, env_text, Fail};
use crate::adapters::{sessions_dir, Real};
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::process::{Command, Stdio};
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

/// `migrate_turn_state`; each settled pane is `agent_set_state PANE STATE`.
fn migrate_turn_state(tmux: &Tmux, sh: &Shell) -> Result<(), Fail> {
    let mut set_state = |pane: &[u8], state: &str| set_state(sh, pane, state);
    let dir = sessions_dir();
    identity::migrate_turn_state(&mut Real(tmux), &dir, &mut set_state).map_err(|e| failed(&e))
}

/// `agent_set_state PANE STATE`, whose status the migration ignores.
fn set_state(sh: &Shell, pane: &[u8], state: &str) {
    let pane = OsStr::from_bytes(pane);
    let argv: Vec<OsString> = vec![pane.into(), "state".into(), state.into(), "".into()];
    if crate::trace::call("work", || crate::cmd::work::run(&argv)).is_none() {
        let _ = sh.call(r#"agent_set_state "$1" "$2""#, &[pane, state.as_ref()]);
    }
}

/// `require_tmux`, `ensure_agent_ids`, `migrate_turn_state`.
pub fn init(tmux: &Tmux, sh: &Shell) -> Result<(), Fail> {
    require_tmux(tmux)?;
    let dir = sessions_dir();
    identity::ensure_agent_ids(&mut Real(tmux), &dir, None).map_err(|e| failed(&e))?;
    migrate_turn_state(tmux, sh)
}

/// `--here`: `require_tmux`, this pane must be a plain interactive shell,
/// then `migrate_turn_state`. This binary in the pane's foreground reads
/// as `bash`, the interpreter bash saw there.
pub fn init_here(tmux: &Tmux, sh: &Shell, self_name: &OsStr) -> Result<(), Fail> {
    require_tmux(tmux)?;
    let pane = env_text("TMUX_PANE");
    if pane.is_empty() {
        return die("--here requires a live tmux shell pane");
    }
    records::verify_resume_shell(tmux, &pane, self_name)?;
    migrate_turn_state(tmux, sh)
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

/// `settings_get AGENTS_PREFIX TMUX_AGENTS_PREFIX ... agents`.
fn prefix(tmux: &Tmux) -> String {
    let mut settings = ta_tmux::options::settings(Some(tmux));
    let key = "@tmux_agents_session_prefix";
    let value = ta_tmux::options::get(&mut settings, "TMUX_AGENTS_PREFIX", key, "agents");
    value.to_string_lossy().into_owned()
}

/// `basename PATH`.
fn basename(path: &[u8]) -> &[u8] {
    let end = path.len() - path.iter().rev().take_while(|&&b| b == b'/').count();
    if end == 0 {
        return if path.is_empty() { b"" } else { b"/" };
    }
    let path = &path[..end];
    let start = path.iter().rposition(|&b| b == b'/').map_or(0, |i| i + 1);
    &path[start..]
}

/// `tr -c 'A-Za-z0-9_-' '-'`, byte by byte.
fn session_safe(name: &[u8]) -> String {
    let keep = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    let safe = name.iter().map(|&b| if keep(b) { b as char } else { '-' });
    safe.collect()
}

/// `git -C DIR rev-parse --show-toplevel 2>/dev/null`, else `DIR`.
fn git_root(dir: &OsStr) -> Vec<u8> {
    let mut git = Command::new("git");
    git.arg("-C")
        .arg(dir)
        .args(["rev-parse", "--show-toplevel"]);
    let out = git.stdin(Stdio::null()).stderr(Stdio::null()).output();
    match out {
        Ok(mut o) if o.status.success() => {
            while o.stdout.last() == Some(&b'\n') {
                o.stdout.pop();
            }
            o.stdout
        }
        _ => dir.as_bytes().to_vec(),
    }
}

fn session_with(prefix: &str, dir: &OsStr) -> String {
    let root = git_root(dir);
    let home = std::env::var_os("HOME").unwrap_or_default();
    if root == home.as_bytes() {
        return format!("{prefix}-home");
    }
    format!("{prefix}-{}", session_safe(basename(&root)))
}

/// `agents_session_for DIR`: the hidden agents session for a project.
pub fn agents_session_for(tmux: &Tmux, dir: &OsStr) -> String {
    session_with(&prefix(tmux), dir)
}

/// `pane_project PANE`: a hidden sub agent's project from its session,
/// any other pane's from its directory; `None` where bash's `set -e` exits.
pub fn pane_project(tmux: &Tmux, pane: &str) -> Option<String> {
    let prefix = prefix(tmux);
    let session = must(
        tmux,
        &["display-message", "-p", "-t", pane, "#{session_name}"],
        false,
    );
    let session = session.ok()?;
    let p = match session.starts_with(&format!("{prefix}-")) {
        true => session,
        false => {
            let path = ["display-message", "-p", "-t", pane, "#{pane_current_path}"];
            let dir = must(tmux, &path, false).unwrap_or_default();
            session_with(&prefix, dir.as_ref())
        }
    };
    let project = p.strip_prefix(&format!("{prefix}-")).unwrap_or(&p);
    Some(project.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basename_follows_the_utility() {
        assert_eq!(basename(b"/a/b"), b"b");
        assert_eq!(basename(b"/a/b//"), b"b");
        assert_eq!(basename(b"b"), b"b");
        assert_eq!(basename(b"///"), b"/");
        assert_eq!(basename(b""), b"");
    }

    #[test]
    fn session_names_replace_unsafe_bytes() {
        assert_eq!(session_safe(b"my.proj:x y"), "my-proj-x-y");
        assert_eq!(session_safe(b"A_b-9"), "A_b-9");
        assert_eq!(session_safe(b"/"), "-");
    }

    #[test]
    fn a_failed_git_root_is_the_directory() {
        let dir = std::env::temp_dir().join("ta-no-such-dir-for-session");
        assert_eq!(git_root(dir.as_os_str()), dir.as_os_str().as_bytes());
        assert_eq!(
            session_with("agents", dir.as_os_str()),
            "agents-ta-no-such-dir-for-session"
        );
    }

    #[test]
    fn perl_failures_exit_with_errno() {
        let e = io::Error::from_raw_os_error(2);
        assert_eq!(failed(&e), 2);
        assert_eq!(failed(&io::Error::other("x")), 255);
    }
}
