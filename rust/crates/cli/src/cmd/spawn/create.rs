//! `bin/tmux-spawn` for a new agent: pane creation, the launch gate,
//! splits, `--for`, members, mission tagging and the helper limit warning.
//!
//! `--run` (the child side inside the new pane) and `--list-closed` decline
//! and stay in bash. Stateful `lib.sh` helpers without a Rust port run
//! through [`shell::Shell`], as the script calls them.

pub(super) mod caller;
mod finish;
mod pane;
mod profile;
pub(super) mod shell;
mod task;

use super::parse::{check_sub_exit, parse, separator_warning, Args, Exit, Stdin, USAGE};
use crate::cmd::ask_parse::{read_message_file, read_message_stdin, stdin_has_data};
use crate::units::Outcome;
use std::borrow::Cow;
use std::env;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::os::unix::ffi::OsStringExt;
use std::path::Path;
use std::process::{Command, ExitCode};
use ta_core::codex_homes::home_for;
use ta_core::launch::{agent_executable, full_agent_kind};
use ta_core::names::name_kind_for;
use ta_tmux::cmd::Tmux;

/// An exit status; any message was already printed.
pub type Fail = u8;

pub(super) fn die<T>(text: impl std::fmt::Display) -> Result<T, Fail> {
    eprintln!("tmux-spawn: {text}");
    Err(1)
}

pub(super) fn lossy(value: &OsStr) -> Cow<'_, str> {
    value.to_string_lossy()
}

/// `${NAME:-}` from this process's environment.
pub(super) fn env_text(name: &str) -> String {
    env::var_os(name).map_or_else(String::new, |v| lossy(&v).into_owned())
}

fn executable_file(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `c` is a valid NUL-terminated path.
    path.is_file() && unsafe { libc::access(c.as_ptr(), libc::X_OK) } == 0
}

/// `name_kind_for AGENT` under the accounts map `homes`.
fn kind_for(agent: &OsStr, homes: &OsStr) -> Option<String> {
    let bin = env::var_os("TMUX_SPAWN_BIN");
    let path = env::var_os("PATH").unwrap_or_default();
    let profile = |k: &str| home_for(homes, k.as_ref()).is_some();
    let exe =
        |k: &str| agent_executable(k.as_ref(), bin.as_deref(), &path, executable_file).is_some();
    name_kind_for(&lossy(agent), profile, exe)
}

pub(super) fn known(agent: &OsStr, homes: &OsStr) -> bool {
    kind_for(agent, homes).is_some()
}

/// A child command's status as `set -e` sees it.
pub(super) fn status(cmd: &mut Command) -> Result<(), Fail> {
    let _ = io::stdout().flush();
    match cmd.status().map_err(|_| 127u8)?.code() {
        Some(0) => Ok(()),
        code => Err(code.map_or(1, |c| c as u8)),
    }
}

/// Invocations this port leaves to bash.
fn declines(args: &[OsString]) -> bool {
    if args.first().is_some_and(|a| a == "--run") {
        return true;
    }
    let options = args.iter().take_while(|a| *a != "--");
    options.into_iter().any(|a| a == "--list-closed")
}

pub fn run(args: &[OsString]) -> Outcome {
    if declines(args) {
        return None;
    }
    let tmux = Tmux::from_env().ok()?;
    let code = spawn(&tmux, args).err().unwrap_or(0);
    let _ = io::stdout().flush();
    Some(ExitCode::from(code))
}

/// Parsing, or the exit it ends in.
pub(super) fn parsed(args: &[OsString], homes: &OsStr) -> Result<Args, Fail> {
    let read = |p: &OsStr| read_message_file(Path::new(p));
    match parse(args, |a| known(a, homes), read) {
        Ok(a) => Ok(a),
        Err(Exit::Help) => {
            print!("{USAGE}");
            Err(0)
        }
        Err(Exit::Usage) => {
            eprint!("{USAGE}");
            Err(1)
        }
        Err(Exit::Die(text)) => die(text),
        Err(Exit::Status(code)) => Err(code),
        Err(Exit::Input(e)) => {
            eprint!("{}", e.message("tmux-spawn"));
            Err(e.status)
        }
    }
}

/// Task text from stdin, or the conflict with positional text.
fn read_stdin(a: &mut Args) -> Result<(), Fail> {
    // SAFETY: isatty has no preconditions.
    if unsafe { libc::isatty(0) } == 1 {
        return Ok(());
    }
    match a.stdin {
        Stdin::Ignore => Ok(()),
        Stdin::RejectData if stdin_has_data() => {
            die("stdin conflicts with positional task text; supply the task using only one source")
        }
        Stdin::RejectData => Ok(()),
        Stdin::Read => {
            let hint = "supply positional text or --message-file, or close stdin";
            match read_message_stdin(hint) {
                Ok(text) => {
                    a.task = OsString::from_vec(text);
                    Ok(())
                }
                Err(e) => {
                    eprint!("{}", e.message("tmux-spawn"));
                    Err(e.status)
                }
            }
        }
    }
}

const INIT: &str = "require_tmux\nensure_agent_ids\nmigrate_turn_state";

fn spawn(tmux: &Tmux, args: &[OsString]) -> Result<(), Fail> {
    let mut sh = shell::Shell::new();
    let pre = sh.prelude()?;
    let mut a = match parsed(args, &sh.homes) {
        Err(0) => return Ok(()),
        other => other?,
    };
    read_stdin(&mut a)?;
    if let Some(warning) = separator_warning(&a) {
        eprintln!("{warning}");
    }
    check_sub_exit(&pre.sub_exit).or_else(die)?;
    sh.call(INIT, &[])?;
    let c = caller::resolve(tmux, sh.bin(), &mut a, &pre.max_depth)?;
    let p = caller::panes(tmux, &lossy(&a.from));
    let ch = profile::choose(&p, &sh, &c, &mut a)?;
    let mut plan = pane::plan(tmux, &sh, &mut a, &c, &ch, &pre.name_format)?;
    pane::record(&sh, &a, &c, &ch, &plan)?;
    let sub_exit = lossy(&pre.sub_exit).into_owned();
    let (pane_id, gate) = pane::open(tmux, &sh, &a, &c, &ch, &plan, &sub_exit)?;
    plan.pane = pane_id.clone();
    // The exit trap: a failed initialization must not leave a pane waiting.
    let adopted = pane::adopt(tmux, &sh, &a, &c, &ch, &plan, sub_exit == "shell")
        .and_then(|()| ta_tmux::spawn::release(tmux, &gate));
    if let Err(code) = adopted {
        ta_tmux::spawn::kill(tmux, &pane_id);
        return Err(code);
    }
    finish::helper_limit(tmux, &sh, &a, &c, &plan);
    let full = full_agent_kind(&ch.agent, &ch.homes);
    finish::report(&sh, &a, &c, &ch, &plan, full)
}
