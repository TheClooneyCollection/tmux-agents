//! The session record writes of the create and resume paths, and the
//! `--here` shell check, in Rust: the `RECORD`, `SET` and `FINISH` blocks
//! `bin/tmux-spawn` ran, and `verify_resume_shell` with its in-place
//! `pane_command`. Each stops where bash's `set -e` exits, with the status
//! and stderr the failing step had.

use super::super::shell::Shell;
use super::super::{die, Fail};
use super::{must, pane_command, sessions_dir, Real};
use crate::adapters::{record_set, registry_sync};
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::process::ExitCode;
use ta_store::identity;
use ta_tmux::cmd::Tmux;

/// `record_set ID KEY VALUE` under `set -e`.
fn put(id: &str, key: &str, value: &[u8]) -> Result<(), Fail> {
    record_set(id, key.as_bytes(), value)
}

/// `$(ensure_agent_id PANE)`: the pane's ID, or empty where bash's command
/// substitution failed; the failure does not stop the caller.
fn ensure_id(tmux: &Tmux, pane: &str) -> Vec<u8> {
    let found =
        identity::ensure_agent_id(&mut Real(tmux), &sessions_dir(), pane.as_bytes(), "", false);
    match found {
        Ok(id) => id.map(String::into_bytes).unwrap_or_default(),
        Err(e) => {
            eprintln!("{e}");
            Vec::new()
        }
    }
}

/// The new agent's record: each `KEY VALUE` pair in order, with `parent`
/// as the owner's ID.
pub fn record(tmux: &Tmux, id: &str, owner: &str, rows: &[(&str, OsString)]) -> Result<(), Fail> {
    for (key, value) in rows {
        match *key {
            "parent" => put(id, key, &ensure_id(tmux, owner))?,
            _ => put(id, key, value.as_bytes())?,
        }
    }
    Ok(())
}

/// `record_set ID KEY VALUE` for each pair, in order.
pub fn set(id: &str, rows: &[(&str, &OsStr)]) -> Result<(), Fail> {
    rows.iter()
        .try_for_each(|(key, value)| put(id, key, value.as_bytes()))
}

fn status(code: ExitCode) -> Result<(), Fail> {
    match code == ExitCode::SUCCESS {
        true => Ok(()),
        false => Err(1),
    }
}

/// `agent_restore_work PANE ID`.
fn restore_work(sh: &Shell, pane: &str, id: &str) -> Result<(), Fail> {
    let argv: Vec<OsString> = [pane, "restore", id, ""].map(OsString::from).into();
    match crate::trace::call("work", || crate::cmd::work::run(&argv)) {
        Some(code) => status(code),
        None => sh
            .call(
                r#"agent_restore_work "$1" "$2""#,
                &[pane.as_ref(), id.as_ref()],
            )
            .map(drop),
    }
}

/// `remove_word PANE OPTION WORD`.
fn remove_word(tmux: &Tmux, pane: &str, option: &str, word: &str) -> Result<(), Fail> {
    let cur = must(tmux, &["show-options", "-pqv", "-t", pane, option], true)?;
    let rest: Vec<&str> = cur.split_whitespace().filter(|w| *w != word).collect();
    if rest.is_empty() {
        let _ = must(tmux, &["set-option", "-pu", "-t", pane, option], true);
        return Ok(());
    }
    let joined = rest.join(" ");
    must(
        tmux,
        &["set-option", "-p", "-t", pane, option, &joined],
        false,
    )
    .map(drop)
}

/// A reopened agent's work state, registry row and record. `parent` is the
/// live owner pane, if any; `here` is an in-place resume.
pub fn finish(
    tmux: &Tmux,
    sh: &Shell,
    pane: &str,
    id: &str,
    name: &str,
    parent: &str,
    here: bool,
) -> Result<(), Fail> {
    restore_work(sh, pane, id)?;
    registry_sync()?;
    put(id, "name", name.as_bytes())?;
    put(id, "closed", b"")?;
    if !parent.is_empty() {
        remove_word(tmux, parent, "@closed", id)?;
        put(id, "parent", &ensure_id(tmux, parent))?;
        let parent_name = identity::pane_name(&mut Real(tmux), parent.as_bytes());
        put(id, "parent_name", &parent_name)?;
    } else if here {
        put(id, "parent", b"")?;
        put(id, "parent_name", b"")?;
    }
    Ok(())
}

/// `pane_alive PANE`.
fn pane_alive(tmux: &Tmux, pane: &str) -> bool {
    let panes = must(tmux, &["list-panes", "-a", "-F", "#{pane_id}"], false);
    panes.unwrap_or_default().lines().any(|p| p == pane)
}

fn option(tmux: &Tmux, pane: &str, key: &str) -> Result<String, Fail> {
    must(tmux, &["show-options", "-pqv", "-t", pane, key], false)
}

/// `${path##*/}` then `${name#-}`.
fn shell_base(path: &str) -> &str {
    let base = path.rsplit('/').next().unwrap_or("");
    base.strip_prefix('-').unwrap_or(base)
}

/// A pane's foreground command and its default shell agree, or both are
/// one of `sh`, `bash` and `dash`.
fn same_shell(expected: &str, current: &str) -> bool {
    let family = ["sh", "bash", "dash"];
    match !expected.is_empty() && current == expected {
        true => true,
        false => expected != current && family.contains(&expected) && family.contains(&current),
    }
}

/// `verify_resume_shell PANE`: only a live interactive shell with no agent
/// identity can host an in-place resume. This binary in the foreground,
/// `self_name`, reads as `bash`.
pub fn verify_resume_shell(tmux: &Tmux, pane: &str, self_name: &OsStr) -> Result<(), Fail> {
    if !pane_alive(tmux, pane) {
        return die(format!("pane '{pane}' is not live"));
    }
    let show = ["display-message", "-p", "-t", pane, "#{@agent_id}"];
    let agent_id = must(tmux, &show, true)?;
    let tracked = option(tmux, pane, "@tracked")?;
    let state = option(tmux, pane, "@state")?;
    let marker = option(tmux, pane, "@resume_shell")?;
    let shell_name = option(tmux, pane, "@shell")?;
    let agent = must(
        tmux,
        &["display-message", "-p", "-t", pane, "#{@agent}"],
        true,
    )?;
    if !(agent_id.is_empty() && tracked != "1" && state.is_empty()) {
        return die(format!(
            "pane '{pane}' still has agent state; --here requires a plain shell"
        ));
    }
    if shell_name != "1" && marker != "1" && !agent.is_empty() {
        return die(format!(
            "pane '{pane}' is not a plain shell; --here requires an interactive shell"
        ));
    }
    let shell = must(
        tmux,
        &["display-message", "-p", "-t", pane, "#{default-shell}"],
        false,
    )?;
    let mut current = pane_command(tmux, pane)?;
    if current.as_bytes() == self_name.as_bytes() {
        current = "bash".to_owned();
    }
    let (expected, current) = (shell_base(&shell), shell_base(&current));
    if same_shell(expected, current) {
        return Ok(());
    }
    let tail = "not its interactive shell; --here requires a plain shell";
    die(format!("pane '{pane}' is running '{current}', {tail}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_names_drop_the_path_and_login_dash() {
        assert_eq!(shell_base("/bin/zsh"), "zsh");
        assert_eq!(shell_base("-zsh"), "zsh");
        assert_eq!(shell_base(""), "");
    }

    #[test]
    fn the_sh_family_counts_as_one_shell() {
        assert!(same_shell("zsh", "zsh"));
        assert!(same_shell("bash", "sh"));
        assert!(same_shell("dash", "bash"));
        assert!(!same_shell("zsh", "bash"));
        assert!(!same_shell("", ""));
        assert!(!same_shell("", "bash"));
    }
}
