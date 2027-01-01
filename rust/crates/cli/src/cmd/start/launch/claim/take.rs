//! Taking over the current pane over [`Claimer`]: lines 374 to 404 find
//! the pane, its name and a wrapper's pin; lines 461 to 480 claim it.
//! Refusals come back as [`Stop`] values.
use super::super::super::plan;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use ta_tmux::{panes::Error, ports::Claimer};

/// A refusal: a `tmux-agents-start:` message, or a bare exit status.
#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    Die(String),
    Code(u8),
}
impl From<u8> for Stop {
    fn from(code: u8) -> Self {
        Self::Code(code)
    }
}
impl From<Error> for Stop {
    fn from(e: Error) -> Self {
        match e {
            Error::Die(text) => Self::Die(text),
            Error::Fail => Self::Code(1),
        }
    }
}

pub type R<T> = Result<T, Stop>;

fn die<T>(text: impl Into<String>) -> R<T> {
    Err(Stop::Die(text.into()))
}

fn cannot_claim<T>(pane: &str) -> R<T> {
    die(format!(
        "cannot claim agent identity for pane {pane}; run start from a fresh pane"
    ))
}

/// The pane outside a chain, its existing name and a wrapper's pinned ID.
pub struct Found {
    pub pane: String,
    pub existing: OsString,
    pub wrapper_id: OsString,
}

/// Lines 381 to 397: a wrapper's pinned ID may be claimed only from its own
/// idle terminal.
fn wrapper(c: &dyn Claimer, pane: &str) -> R<OsString> {
    let id = c.must_display(pane, "#{@agent_id}", true)?;
    if id.is_empty() {
        return Ok(id);
    }
    let pin = c.option(pane, "@codex_wrapper_id");
    let pane_tty = c
        .must_display(pane, "#{pane_tty}", false)
        .unwrap_or_default();
    let own = c.stdin_tty().is_some_and(|t| t == pane_tty);
    let nested = ["CODEX_THREAD_ID", "CLAUDECODE", "TMUX_AGENTS_ID"]
        .iter()
        .any(|k| c.var(k).is_some_and(|v| !v.is_empty()));
    let detect = || c.detect(pane);
    plan::check_wrapper(pane, id.as_bytes(), pin.as_bytes(), own, nested, detect).or_else(die)?;
    Ok(id)
}

/// Lines 374 to 404 outside a chain: a named pane must be taken from its
/// own terminal; an unnamed one may carry a wrapper's pin.
pub fn locate(c: &mut dyn Claimer) -> R<Found> {
    let pane = c.self_pane()?;
    let existing = c.must_display(&pane, "#{@agent}", true)?;
    if existing.is_empty() {
        let wrapper_id = wrapper(c, &pane)?;
        return Ok(Found {
            pane,
            existing,
            wrapper_id,
        });
    }
    let pane_tty = c.must_display(&pane, "#{pane_tty}", false)?;
    let stdin = c.stdin_tty();
    let own = stdin.is_some_and(|t| plan::owns_terminal(t.as_bytes(), pane_tty.as_bytes()));
    plan::check_named(&existing.to_string_lossy(), own).or_else(die)?;
    let wrapper_id = OsString::new();
    Ok(Found {
        pane,
        existing,
        wrapper_id,
    })
}

/// Lines 461 to 467: claim the clean chain pane in one server-side step.
fn take_current(c: &mut dyn Claimer, pane: &str, id: &OsStr, format: &str) -> R<()> {
    let guard = format!("#{{==:{format},}}");
    let mut action = OsString::from(format!("set-option -p -t {pane} @agent_id "));
    action.push(id);
    c.if_shell(pane, &guard, &action)?;
    if id != c.agent_id(pane).as_str() {
        return die("pane was claimed during chain startup; use --new-window");
    }
    // `ensure_agent_ids; migrate_turn_state` under `set -e`.
    c.ensure_ids().and_then(|()| c.migrate()).map_err(|_| 1u8)?;
    Ok(())
}

/// Rotate a wrapper's pin to the new ID when only this pane holds it and
/// no record claims it.
fn rotate(c: &mut dyn Claimer, pane: &str, wrapper_id: &OsStr, id: &OsStr) -> R<()> {
    let owners = c.owners(wrapper_id)?;
    let record = c.has_record(&wrapper_id.to_string_lossy());
    let (w, i) = (wrapper_id.to_string_lossy(), id.to_string_lossy());
    if let Some(guard) = plan::rotation_guard(pane, &w, &owners.to_string_lossy(), record) {
        let action = format!(
            "set-option -p -t {pane} @agent_id {i} ; set-option -pu -t {pane} @codex_wrapper_id"
        );
        c.if_shell(pane, &guard, OsStr::new(&action))?;
    }
    if id != c.agent_id(pane).as_str() {
        return cannot_claim(pane);
    }
    Ok(())
}

/// Lines 461 to 480: claim a clean pane or rotate a wrapper pin, then the
/// identity. `current` is the chain terminal's identity format.
pub fn take(
    c: &mut dyn Claimer,
    pane: &str,
    id: &OsStr,
    wrapper_id: &OsStr,
    current: Option<&str>,
) -> R<()> {
    if let Some(format) = current {
        take_current(c, pane, id, format)?;
    } else if !wrapper_id.is_empty() {
        rotate(c, pane, wrapper_id, id)?;
    }
    if !c.claim_id(pane, id) {
        return cannot_claim(pane);
    }
    Ok(())
}
