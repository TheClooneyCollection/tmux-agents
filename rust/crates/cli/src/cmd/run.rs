//! `tmux-agents run AGENT [ARGS...]` (`bin/tmux-agents-run` `__main__`):
//! the pty wrapper with mailbox injection, snapshots and streams.

use super::core::registry::Live;
use crate::units::Outcome;
use std::{cell::Cell, env, ffi::OsString, process::ExitCode};
use ta_store::registry::Error as RegError;
use ta_term::{
    inject::{Inject, Timing},
    pty::{self, Error},
};
use ta_tmux::cmd::Tmux;

const USAGE: &str = "usage: tmux-agents run AGENT [ARGS...]\n\
Experimental: tested with stub agents; behaviour may change.";

/// `float(os.getenv(name) or default)`. `None` for spellings Rust parses
/// differently from Python and values a deadline cannot hold: Python runs.
fn seconds(name: &str, default: f64) -> Option<f64> {
    let Some(raw) = env::var_os(name).filter(|v| !v.is_empty()) else {
        return Some(default);
    };
    let raw = raw.to_str()?;
    let lower = raw.to_ascii_lowercase();
    if lower.contains("inf") || lower.contains("nan") {
        return None;
    }
    raw.parse::<f64>().ok().filter(|v| v.abs() < 1e9)
}

pub fn run(args: &[OsString]) -> Outcome {
    let first = args.first().map(|a| a.to_str());
    if matches!(first, None | Some(Some("-h" | "--help"))) {
        println!("{USAGE}");
        return Some(ExitCode::from(if first.is_none() { 2 } else { 0 }));
    }
    let timing = Timing {
        idle: seconds("TMUX_ASK_IDLE_SECS", 8.)?,
        delay: seconds("TMUX_ASK_ENTER_DELAY", 0.5)?,
    };
    let started = Cell::new(false);
    let mut live = Live(Tmux::from_env().ok());
    let result = pty::run(args, Some(&mut live), |root, registration| {
        started.set(true);
        Inject::new(root, registration, timing)
    });
    match result {
        Ok(code) => Some(ExitCode::from(code as u8)),
        // Nothing ran yet, so Python can take the whole invocation.
        Err(Error::Registry(RegError::Decline)) if !started.get() => None,
        Err(e) => {
            eprintln!("tmux-agents run: {e}");
            Some(ExitCode::from(1))
        }
    }
}
