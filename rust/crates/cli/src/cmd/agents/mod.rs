pub mod chip;
mod cli;
pub mod picker;

use crate::units::Outcome;
use std::ffi::OsString;

pub fn run(args: &[OsString]) -> Outcome {
    let mode = args.first().and_then(|s| s.to_str());
    match mode {
        None
        | Some(
            "--client" | "--select" | "--scope" | "--mode" | "--initial-list" | "--list" | "--view"
            | "--preview-loop" | "--preview-info" | "--command-info" | "--closed-info"
            | "--dismiss" | "--toggle" | "--toggle-scope",
        ) => picker::run(args),
        _ => chip::run(args),
    }
}

/// Whether `tmux-agents WORD` is a user subcommand (`board`, `resume`, ...).
pub fn is_selector(word: &str) -> bool {
    cli::is_selector(word)
}

fn unknown_argument(key: &str) -> ta_tmux::panes::Error {
    ta_tmux::panes::Error::Die(format!(
        "unknown argument: {key} (try tmux-agents status; run tmux-agents --help)"
    ))
}
