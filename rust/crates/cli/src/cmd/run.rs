//! `tmux-agents run AGENT [ARGS...]` (`bin/tmux-agents-run` `__main__`):
//! the pty wrapper with mailbox injection, snapshots and streams.

use crate::adapters::native::Live;
use crate::units::Outcome;
use std::{env, ffi::OsString, process::ExitCode};
use ta_term::{
    inject::{Inject, Timing},
    pty,
};
use ta_tmux::cmd::Tmux;

pub(super) const EXPERIMENTAL: &str =
    "Experimental: tested with stub agents; behaviour may change.";

pub fn command() -> clap::Command {
    let opaque = |name: &'static str| {
        clap::Arg::new(name)
            .allow_hyphen_values(true)
            .value_parser(clap::value_parser!(OsString))
    };
    clap::Command::new("run")
        .about("Run an agent (experimental)")
        .after_help(EXPERIMENTAL)
        .arg(opaque("AGENT").required(true).help("Agent command to run"))
        .arg(
            opaque("ARGS")
                .num_args(0..)
                .trailing_var_arg(true)
                .help("Passed to the agent unchanged"),
        )
}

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
    // Only the first word is ours: the agent owns the rest, --help included.
    let head = &args[..args.len().min(1)];
    let bin = command().bin_name("tmux-agents run");
    if let Err(code) = super::arguments::parse(bin, head) {
        return Some(super::arguments::usage_status(code));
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
