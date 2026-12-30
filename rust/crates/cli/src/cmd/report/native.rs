//! The lib.sh helpers `tmux-agent-report` itself calls, in Rust (M151
//! T97g3): its tmux option reads and writes, `ensure_agent_ids`,
//! `migrate_turn_state`, the target pane lookup, `require_agent_pane`,
//! `pane_name`, `agent_save_work`, `agent_set`, the `agent_set_wait` and
//! `agent_set_state` transitions, `turn_progress` and the `--needs-you`
//! body. Each keeps the bash statement's `set -e` exit status and its
//! stderr. Work transitions and turn events go through [`turn_state`].

use super::{fail, Result};
use crate::adapters::{self, sessions_dir, Real};
use crate::cmd::peers::Adapter;
use crate::fallback::bin_dir;
use crate::turn_state::{self, Event};
use std::io::{self, Write};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};
use ta_core::launch::{warn_launch_hooks, warn_missing_role};
use ta_store::identity;
use ta_tmux::cmd::Tmux;
use ta_tmux::panes::{Env, Error, Panes};

const PROGRAM: &str = "tmux-agent-report";

static TMUX: OnceLock<Tmux> = OnceLock::new();

/// Remember the server in `TMUX`; `false` when there is none, so the
/// command stays in bash, which runs plain `tmux` against the default one.
pub(super) fn init() -> bool {
    Tmux::from_env().map(|t| drop(TMUX.set(t))).is_ok()
}

fn tmux() -> Result<&'static Tmux> {
    TMUX.get().ok_or(1)
}

/// `$(tmux ARGS)` under `set -e`: stdout without trailing newlines, or
/// tmux's exit status. `quiet` is `2>/dev/null`.
fn run(args: &[&str], quiet: bool) -> Result<String> {
    let mut cmd = tmux()?.command();
    let err = if quiet {
        Stdio::null()
    } else {
        Stdio::inherit()
    };
    let out = cmd.args(args).stdin(Stdio::null()).stderr(err).output();
    let out = out.map_err(|_| 127u8)?;
    match out.status.code() {
        Some(0) => Ok(String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_owned()),
        code => Err(code.map_or(1, |c| c as u8)),
    }
}

/// `tmux show-options -pqv -t PANE @KEY`.
pub(super) fn get(pane: &str, key: &str) -> Result<String> {
    run(
        &["show-options", "-pqv", "-t", pane, &format!("@{key}")],
        false,
    )
}

/// `tmux set-option -p -t PANE @tracked 1`.
pub(super) fn track(pane: &str) -> Result<()> {
    run(&["set-option", "-p", "-t", pane, "@tracked", "1"], false).map(drop)
}

/// A failed identity step: its message, then its exit status.
fn failed(e: &io::Error) -> u8 {
    eprintln!("{e}");
    e.raw_os_error().map_or(255, |c| c as u8)
}

/// `ensure_agent_ids`.
pub(super) fn ensure_ids() -> Result<()> {
    let dir = sessions_dir();
    identity::ensure_agent_ids(&mut Real(tmux()?), &dir, None).map_err(|e| failed(&e))
}

/// `migrate_turn_state`; each settled pane is `agent_set_state PANE STATE`,
/// whose status the migration ignores.
pub(super) fn migrate_turn_state() -> Result<()> {
    let mut set_state = |pane: &[u8], state: &str| {
        let _ = work(&String::from_utf8_lossy(pane), "state", state);
    };
    let dir = sessions_dir();
    identity::migrate_turn_state(&mut Real(tmux()?), &dir, &mut set_state).map_err(|e| failed(&e))
}

/// `FROM_PANE=FROM; require_tmux`, then `PANE` when it is alive (empty
/// when it is not) or `self_pane`.
pub(super) fn target(from: &str, pane: &str) -> Result<String> {
    let tmux = tmux()?;
    tmux.require_tmux().map_err(|m| fail(&m))?;
    let mut panes = Panes::new(tmux, Adapter(PROGRAM), Env::from_env(PROGRAM, from));
    if !pane.is_empty() {
        let alive = panes.pane_alive(pane);
        return Ok(if alive {
            pane.to_owned()
        } else {
            String::new()
        });
    }
    panes.self_pane("").map_err(|e| match e {
        Error::Die(m) => fail(&m),
        _ => 1,
    })
}

/// `require_agent_pane PANE; pane_name PANE`.
pub(super) fn agent_name(pane: &str) -> Result<String> {
    let shell = run(&["show-options", "-pqv", "-t", pane, "@shell"], true);
    let name = || run(&["display-message", "-p", "-t", pane, "#{@agent}"], true);
    if shell.unwrap_or_default() == "1" {
        let name = name().unwrap_or_default();
        let who = if name.is_empty() { pane } else { &name };
        return Err(fail(&format!("{who} is a shell, not an agent")));
    }
    name()
}

/// `agent_save_work PANE`.
pub(super) fn save_work(pane: &str) -> Result<()> {
    adapters::save_work(pane)
}

/// `agent_set PANE @activity TEXT`.
pub(super) fn set_activity(pane: &str, text: &str) -> Result<()> {
    adapters::agent_set(pane, &["@activity", text])
}

/// `_agent_work PANE ACTION VALUE ""`: `agent_set_wait` and
/// `agent_set_state`.
fn work(pane: &str, action: &str, value: &str) -> Result<()> {
    turn_state::work(pane, action, value, "")
}

/// `agent_set_wait PANE perm VALUE`; `now` is `$(date +%s)`.
pub(super) fn set_perm(pane: &str, now: bool) -> Result<()> {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH);
    let value = match now {
        true => secs.map_or(0, |d| d.as_secs()).to_string(),
        false => String::new(),
    };
    work(pane, "perm", &value)
}

/// `agent_set_state PANE working`.
pub(super) fn set_working(pane: &str) -> Result<()> {
    work(pane, "state", "working")
}

/// `turn_progress PANE`.
pub(super) fn progress(pane: &str) -> Result<()> {
    turn_state::event(pane, &Event::Progress)
}

/// The `--needs-you` body: the launch hook and role warnings on stderr,
/// `turn_needs_you PANE TEXT`, then the chip layout, whose failure is
/// ignored.
pub(super) fn needs_you(pane: &str, text: &str) -> Result<()> {
    let name = run(&["display-message", "-p", "-t", pane, "#{@agent}"], true)?;
    let role = run(&["show-option", "-pqv", "-t", pane, "@role"], false)?;
    let hooks = run(&["show-option", "-pqv", "-t", pane, "@launch_hooks"], false);
    let mut warning = warn_launch_hooks("1", &hooks.unwrap_or_default(), name.as_bytes(), &role);
    warning.extend(warn_missing_role("1", &role, name.as_bytes()));
    let _ = io::stderr().write_all(&warning);
    turn_state::event(pane, &Event::Attention(text))?;
    let mut chip = Command::new(bin_dir().join("tmux-agents"));
    chip.args(["--chip-layout", "on"]);
    let _ = chip.stdout(Stdio::null()).stderr(Stdio::null()).status();
    Ok(())
}
