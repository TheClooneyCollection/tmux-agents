//! `tmux-agents run AGENT [ARGS...]` (`bin/tmux-agents-run` `__main__`):
//! the pty wrapper with mailbox injection, snapshots and streams.

use super::core::registry::Live;
use crate::units::Outcome;
use std::{env, ffi::OsString, process::ExitCode};
use ta_term::{
    inject::{Inject, Timing},
    pty,
};
use ta_tmux::cmd::Tmux;

const USAGE: &str = "usage: tmux-agents run AGENT [ARGS...]\n\
Experimental: tested with stub agents; behaviour may change.";

fn seconds(name: &str, default: f64) -> Result<f64, String> {
    let Some(raw) = env::var_os(name).filter(|v| !v.is_empty()) else {
        return Ok(default);
    };
    parse_seconds(&raw).ok_or_else(|| format!("invalid {name}"))
}

fn parse_seconds(raw: &std::ffi::OsStr) -> Option<f64> {
    raw.to_str()?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.abs() < 1e9)
}

fn timing() -> Result<Timing, String> {
    Ok(Timing {
        idle: seconds("TMUX_ASK_IDLE_SECS", 8.)?,
        delay: seconds("TMUX_ASK_ENTER_DELAY", 0.5)?,
    })
}

#[test]
fn delays_fit_a_deadline() {
    for raw in ["inf", "nan", "1e9", "bad"] {
        assert_eq!(parse_seconds(raw.as_ref()), None);
    }
    assert_eq!(parse_seconds(" .25 ".as_ref()), Some(0.25));
}

pub fn run(args: &[OsString]) -> Outcome {
    let first = args.first().map(|a| a.to_str());
    if matches!(first, None | Some(Some("-h" | "--help"))) {
        println!("{USAGE}");
        return Some(ExitCode::from(if first.is_none() { 2 } else { 0 }));
    }
    let timing = match timing() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("tmux-agents run: {e}");
            return Some(ExitCode::from(2));
        }
    };
    let mut live = Live(Some(Tmux::from_env_or_plain()));
    let result = pty::run(args, Some(&mut live), |root, registration| {
        Inject::new(root, registration, timing)
    });
    match result {
        Ok(code) => Some(ExitCode::from(code as u8)),
        Err(e) => {
            eprintln!("tmux-agents run: {e}");
            Some(ExitCode::from(1))
        }
    }
}
